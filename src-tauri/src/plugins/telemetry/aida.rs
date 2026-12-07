use mijia_plugin_contract::automation::Metric;
use std::{collections::BTreeMap, ffi::c_void, ptr};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::Memory::{
        MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ,
        MEMORY_BASIC_INFORMATION,
    },
};

const LIMIT: usize = 64 * 1024;

fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let after = text.split_once(&format!("<{name}>"))?.1;
    let value = after.split_once(&format!("</{name}>"))?.0;
    (!value.contains(['<', '>']) && value.len() <= 128).then_some(value.trim())
}

fn adapter_sensor(id: &str, prefix: &str, suffix: &str) -> bool {
    id.strip_prefix(prefix)
        .and_then(|rest| rest.strip_suffix(suffix))
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=12).contains(&number))
}

fn readings(input: &[u8]) -> BTreeMap<Metric, i32> {
    use Metric::*;
    let mut output = BTreeMap::new();
    let Some(end) = input
        .iter()
        .position(|byte| *byte == 0)
        .filter(|end| *end < LIMIT)
    else {
        return output;
    };
    // IDs and numeric values are ASCII. The producer may encode display labels in the system code page.
    let text = String::from_utf8_lossy(&input[..end]);
    for (start, _) in text.match_indices('<') {
        let Some((tag, rest)) = text[start + 1..].split_once('>') else {
            break;
        };
        if !matches!(
            tag,
            "temp" | "fan" | "pwr" | "power" | "clk" | "clock" | "util" | "sys"
        ) {
            continue;
        }
        let close = format!("</{tag}>");
        let Some((row, _)) = rest.split_once(&close) else {
            continue;
        };
        if row.len() > 512
            || !row.starts_with("<id>")
            || !row.ends_with("</value>")
            || row.matches('<').count() != 6
            || row.matches('>').count() != 6
        {
            continue;
        }
        let Some(id) = field(row, "id") else {
            continue;
        };
        let name = field(row, "label").unwrap_or_default().to_ascii_lowercase();
        let Some(value) = field(row, "value")
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite())
        else {
            continue;
        };
        let metric = match (tag, id, name.as_str()) {
            ("temp", "TCPUPKG" | "TCPU", _) => CpuTemperature,
            ("temp", _, "cpu package" | "cpu (tctl/tdie)") => CpuTemperature,
            ("temp", id, _)
                if adapter_sensor(id, "TGPU", "") || adapter_sensor(id, "TGPU", "DIO") =>
            {
                GpuTemperature
            }
            ("temp", id, _) if adapter_sensor(id, "TGPU", "HOT") => GpuHotspotTemperature,
            ("temp", _, "gpu diode" | "gpu temperature") => GpuTemperature,
            ("temp", _, "gpu hotspot" | "gpu hot spot") => GpuHotspotTemperature,
            ("temp", id, _) if id.starts_with("THDD") || id.starts_with("TSSD") => DiskTemperature,
            ("fan", "FCPU", _) | ("fan", _, "cpu" | "cpu fan") => CpuFanSpeed,
            ("fan", "FSYS" | "FCHA", _) => SystemFanSpeed,
            ("fan", id, _)
                if id
                    .strip_prefix("FCHA")
                    .is_some_and(|index| index.parse::<u8>().is_ok()) =>
            {
                SystemFanSpeed
            }
            ("fan", _, "chassis" | "system" | "case fan") => SystemFanSpeed,
            ("fan", _, "gpu" | "gpu fan") => GpuFanRpm,
            ("pwr", "PCPUPKG", _) => CpuPower,
            ("pwr", id, _) if adapter_sensor(id, "PGPU", "") => GpuPower,
            ("sys", "SCPUCLK", _) => CpuFrequency,
            ("sys", "SCPUUTI", _) => CpuUtilization,
            ("sys", "SMEMUTI", _) => MemoryUtilization,
            ("sys", id, _) if adapter_sensor(id, "SGPU", "CLK") => GpuFrequency,
            ("sys", id, _) if adapter_sensor(id, "SGPU", "UTI") => GpuUtilization,
            ("pwr" | "power", _, "cpu package" | "cpu package power") => CpuPower,
            ("pwr" | "power", _, "gpu power" | "gpu board power") => GpuPower,
            ("clk" | "clock", _, "cpu clock") => CpuFrequency,
            ("clk" | "clock", _, "gpu clock" | "gpu core clock") => GpuFrequency,
            ("util", _, "cpu usage" | "total cpu usage") => CpuUtilization,
            ("util", _, "gpu utilization" | "gpu usage") => GpuUtilization,
            ("util", _, "memory utilization") => MemoryUtilization,
            _ => continue,
        };
        let value = value.round() as i32;
        if metric.accepts(value) {
            output
                .entry(metric)
                .and_modify(|old: &mut i32| *old = (*old).max(value))
                .or_insert(value);
        }
    }
    output
}

pub(super) fn read() -> BTreeMap<Metric, i32> {
    let name: Vec<_> = "AIDA64_SensorValues\0".encode_utf16().collect();
    unsafe {
        let handle = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
        if handle.is_null() {
            return BTreeMap::new();
        }
        let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        CloseHandle(handle);
        if view.Value.is_null() {
            return BTreeMap::new();
        }
        let mut info = MEMORY_BASIC_INFORMATION::default();
        let result =
            if VirtualQuery(view.Value, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) != 0 {
                let len = info.RegionSize.min(LIMIT);
                // The other process owns the pages. Copy with volatile reads before parsing.
                let address = view.Value.cast::<u8>();
                let mut snapshot = Vec::new();
                for index in 0..len {
                    let byte = ptr::read_volatile(address.add(index));
                    snapshot.push(byte);
                    if byte == 0 {
                        break;
                    }
                }
                readings(&snapshot)
            } else {
                BTreeMap::new()
            };
        UnmapViewOfFile(
            windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                Value: view.Value as *mut c_void,
            },
        );
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_complete_bounded_records_and_keeps_stopped_fans() {
        let data = b"<temp><id>TCPU</id><label>CPU</label><value>63.2</value></temp><fan><id>FCPU</id><label>CPU</label><value>0</value></fan><temp><id>THDD1</id><label>Disk</label><value>900</value></temp><temp><id>TCPU</id><label>CPU</label><value>999</value>\0";
        assert_eq!(
            readings(data),
            BTreeMap::from([(Metric::CpuTemperature, 63), (Metric::CpuFanSpeed, 0)])
        );
        assert!(readings(&data[..data.len() - 1]).is_empty());
        let documented = b"<sys><id>SCPUCLK</id><label></label><value>4075</value></sys><sys><id>SGPU2CLK</id><label></label><value>1830</value></sys><pwr><id>PGPU2TDPP</id><label></label><value>74</value></pwr>\0";
        assert_eq!(
            readings(documented),
            BTreeMap::from([(Metric::CpuFrequency, 4075), (Metric::GpuFrequency, 1830)])
        );
    }
}
