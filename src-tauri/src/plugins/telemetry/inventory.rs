use mijia_hardware_broker::wmi::{connect, next, property};
use mijia_plugin_contract::{
    automation::{HostInfo, Metric},
    package::label,
};
use std::{
    collections::BTreeMap,
    ptr,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{
        Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE},
        System::{Variant::VariantToString, Wmi::IWbemClassObject},
    },
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    System::{
        Ioctl::{
            StorageAdapterTemperatureProperty, StorageDeviceProperty,
            StorageDeviceTemperatureProperty, IOCTL_STORAGE_QUERY_PROPERTY,
        },
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
        SystemInformation::{
            GetPhysicallyInstalledSystemMemory, GetSystemFirmwareTable, GlobalMemoryStatusEx,
            MEMORYSTATUSEX,
        },
        IO::DeviceIoControl,
    },
};

fn safe_text(value: &str) -> Option<String> {
    let text = value.trim();
    let lower = text.to_ascii_lowercase();
    let identifier = text
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']'))
        .any(|piece| {
            let pieces = piece.split('-').map(str::len).collect::<Vec<_>>();
            let mac = piece.split(['-', ':']).count() == 6
                && piece.split(['-', ':']).all(|part| {
                    part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_hexdigit())
                });
            (pieces == [8, 4, 4, 4, 12]
                && piece
                    .bytes()
                    .all(|byte| byte == b'-' || byte.is_ascii_hexdigit()))
                || mac
        });
    (label(text, 128)
        && !identifier
        && !text.contains(['\\', '/', '@'])
        && !text.contains(":/")
        && !matches!(
            lower.as_str(),
            "unknown"
                | "none"
                | "default string"
                | "system product name"
                | "to be filled by o.e.m."
        ))
    .then(|| text.to_owned())
}

fn bios_date(value: &str) -> Option<String> {
    let mut fields = value.trim().split(['/', '-']);
    let month: u32 = fields.next()?.parse().ok()?;
    let day: u32 = fields.next()?.parse().ok()?;
    let year: u32 = fields.next()?.parse().ok()?;
    let year = if year < 100 { 2000 + year } else { year };
    (fields.next().is_none()
        && (1990..=2099).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day))
    .then(|| format!("{year:04}-{month:02}-{day:02}"))
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        data.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn firmware() -> Option<Vec<u8>> {
    let provider = u32::from_be_bytes(*b"RSMB");
    let size = unsafe { GetSystemFirmwareTable(provider, 0, ptr::null_mut(), 0) };
    if !(8..=1_048_576).contains(&size) {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    (unsafe { GetSystemFirmwareTable(provider, 0, bytes.as_mut_ptr().cast(), size) } == size)
        .then_some(bytes)
}

#[derive(Default)]
struct FirmwareInfo {
    board: Option<String>,
    system: Option<String>,
    bios: Option<String>,
    cpu: Option<String>,
    socket: Option<String>,
    modules: Vec<(u64, &'static str, u32)>,
}

fn firmware_fields(raw: &[u8]) -> FirmwareInfo {
    let mut info = FirmwareInfo::default();
    let Some(mut data) = u32_at(raw, 4).and_then(|len| raw.get(8..8 + len as usize)) else {
        return info;
    };
    while data.len() >= 6 {
        let tag = data[0];
        let length = usize::from(data[1]);
        if length < 4 || length > data.len() || tag == 127 {
            break;
        }
        let fields = &data[..length];
        let strings = &data[length..];
        let Some(end) = strings.windows(2).position(|pair| pair == [0, 0]) else {
            break;
        };
        let raw_text = |offset: usize| {
            let i = usize::from(*fields.get(offset)?).checked_sub(1)?;
            let bytes = strings[..end].split(|byte| *byte == 0).nth(i)?;
            std::str::from_utf8(bytes).ok()
        };
        let text = |offset| raw_text(offset).and_then(safe_text);
        let pair = |left, right| join([text(left), text(right)], " ");
        match tag {
            0 => info.bios = join([text(5), raw_text(8).and_then(bios_date)], " "),
            1 => info.system = pair(4, 5),
            2 => info.board = pair(4, 5),
            4 => {
                info.cpu = info.cpu.take().or_else(|| text(16));
                info.socket = info.socket.take().or_else(|| text(4));
            }
            17 if info.modules.len() < 64 => {
                let mb = match u16_at(fields, 12).unwrap_or(0) {
                    0 | 0xffff => 0,
                    0x7fff => u32_at(fields, 28).unwrap_or(0) & 0x7fff_ffff,
                    value if value & 0x8000 != 0 => u32::from(value & 0x7fff).div_ceil(1024),
                    value => u32::from(value),
                };
                let kind = match fields.get(18).copied() {
                    Some(0x18) => "DDR3",
                    Some(0x1a) => "DDR4",
                    Some(0x1e) => "LPDDR4",
                    Some(0x22) => "DDR5",
                    Some(0x23) => "LPDDR5",
                    _ => "",
                };
                let speed = match u16_at(fields, 32).unwrap_or(0) {
                    0 => u32::from(
                        u16_at(fields, 21)
                            .filter(|speed| *speed != 0xffff)
                            .unwrap_or(0),
                    ),
                    0xffff => u32_at(fields, 88).unwrap_or(0) & 0x7fff_ffff,
                    value => u32::from(value),
                };
                if (1..=16_777_216).contains(&mb) {
                    info.modules.push((u64::from(mb), kind, speed));
                }
            }
            _ => (),
        }
        data = &strings[end + 2..];
    }
    info
}

fn join(values: impl IntoIterator<Item = Option<String>>, separator: &str) -> Option<String> {
    let mut output = String::new();
    for value in values.into_iter().flatten() {
        let next = output.chars().count()
            + value.chars().count()
            + if output.is_empty() {
                0
            } else {
                separator.chars().count()
            };
        if next > 128 {
            continue;
        }
        if !output.is_empty() {
            output.push_str(separator);
        }
        output.push_str(&value);
    }
    label(&output, 128).then_some(output)
}

fn reg(key: &str, name: &str) -> Option<String> {
    let key = HSTRING::from(key);
    let name = HSTRING::from(name);
    let mut buffer = [0u16; 256];
    let mut size = size_of_val(&buffer) as u32;
    (unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    } == 0)
        .then_some(())?;
    let end = buffer.iter().position(|&ch| ch == 0)?;
    safe_text(&String::from_utf16_lossy(&buffer[..end]))
}

fn value(object: &IWbemClassObject, name: &str) -> Option<String> {
    let name = HSTRING::from(name);
    property(object, PCWSTR(name.as_ptr()), |v| unsafe {
        let mut buffer = [0u16; 256];
        VariantToString(v, &mut buffer).ok()?;
        let end = buffer.iter().position(|&ch| ch == 0)?;
        safe_text(&String::from_utf16_lossy(&buffer[..end]))
    })
}

fn processor_topology() -> Option<(u32, u32)> {
    use windows_sys::Win32::System::{
        SystemInformation::{GetLogicalProcessorInformationEx, RelationProcessorCore},
        Threading::{GetActiveProcessorCount, ALL_PROCESSOR_GROUPS},
    };
    let mut size = 0;
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, ptr::null_mut(), &mut size) };
    if !(8..=1024 * 1024).contains(&size) {
        return None;
    }
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    if unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    } == 0
        || size as usize > buffer.len() * size_of::<u64>()
    {
        return None;
    }
    let mut records =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size as usize) };
    let mut cores = 0;
    while !records.is_empty() {
        if u32_at(records, 0)? != 0 {
            return None;
        }
        let length = u32_at(records, 4)? as usize;
        if length < 8 {
            return None;
        }
        records = records.get(length..)?;
        cores += 1;
    }
    let threads = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    (cores > 0 && threads >= cores).then_some((cores, threads))
}

fn cpu() -> (Option<String>, Option<String>) {
    let connection = connect(r"ROOT\CIMV2");
    let rows = connection.as_ref().and_then(|connection| connection.select(
        "SELECT Name,NumberOfCores,NumberOfLogicalProcessors,MaxClockSpeed,Architecture FROM Win32_Processor"));
    let mut name = None;
    let mut cores = 0u32;
    let mut threads = 0u32;
    let mut mhz = 0u32;
    let mut architecture = None;
    for _ in 0..16 {
        let Some(row) = rows.as_ref().and_then(|rows| next(rows, 150)) else {
            break;
        };
        let number = |key: &str| value(&row, key)?.parse::<u32>().ok();
        name = name.or_else(|| value(&row, "Name"));
        cores = cores.saturating_add(number("NumberOfCores").unwrap_or(0));
        threads = threads.saturating_add(number("NumberOfLogicalProcessors").unwrap_or(0));
        mhz = mhz.max(number("MaxClockSpeed").unwrap_or(0));
        architecture = architecture.or_else(|| match number("Architecture") {
            Some(0) => Some("x86".to_owned()),
            Some(9) => Some("x64".to_owned()),
            Some(12) => Some("ARM64".to_owned()),
            _ => None,
        });
    }
    let (cores, threads) = processor_topology().unwrap_or((cores, threads));
    let specs = join(
        [
            (cores > 0 && threads >= cores).then(|| format!("{cores} 核 / {threads} 线程")),
            (1..=12000).contains(&mhz).then(|| format!("{mhz} MHz")),
            architecture,
        ],
        " · ",
    );
    (name, specs)
}

fn gib(bytes: u64) -> String {
    const GB: u64 = 1024 * 1024 * 1024;
    if bytes % GB == 0 {
        format!("{} GiB", bytes / GB)
    } else {
        format!("{:.1} GiB", bytes as f64 / GB as f64)
    }
}

fn memory(modules: &[(u64, &str, u32)]) -> Option<String> {
    let mut kb = 0u64;
    let installed = unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) } != 0 && kb > 0;
    let mut mb = if installed {
        kb / 1024
    } else {
        modules.iter().map(|module| module.0).sum()
    };
    if mb == 0 {
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut memory) } != 0 {
            mb = memory.ullTotalPhys / (1024 * 1024);
        }
    }
    let first = modules.first();
    let uniform = first.filter(|first| modules.iter().all(|module| module == *first));
    join(
        [
            (mb > 0).then(|| gib(mb.saturating_mul(1024 * 1024))),
            first
                .filter(|first| {
                    !first.1.is_empty() && modules.iter().all(|module| module.1 == first.1)
                })
                .map(|first| first.1.to_owned()),
            first
                .filter(|first| {
                    (1..=20000).contains(&first.2)
                        && modules.iter().all(|module| module.2 == first.2)
                })
                .map(|first| format!("{} MT/s", first.2)),
            uniform
                .map(|module| format!("({}×{})", modules.len(), gib(module.0 * 1024 * 1024)))
                .or_else(|| {
                    (!modules.is_empty()).then(|| format!("({} 个已用插槽)", modules.len()))
                }),
        ],
        " ",
    )
}

fn gpu_entry(name: &str, bytes: u64) -> Option<String> {
    join(
        [
            Some(safe_text(name)?),
            (bytes >= 1024 * 1024).then(|| gib(bytes)),
        ],
        " ",
    )
}

fn gpu() -> Option<String> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1().ok()? };
    join(
        (0..16)
            .map_while(|index| unsafe { factory.EnumAdapters1(index).ok() })
            .filter_map(|adapter| {
                let desc = unsafe { adapter.GetDesc1().ok()? };
                let name = String::from_utf16_lossy(
                    &desc.Description[..desc.Description.iter().position(|&c| c == 0)?],
                );
                ((desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) == 0
                    && !name.eq_ignore_ascii_case("Microsoft Basic Render Driver"))
                .then(|| gpu_entry(&name, desc.DedicatedVideoMemory as u64))
                .flatten()
            })
            .map(Some),
        " · ",
    )
}

type Disk = (u32, String, u64);

fn disks() -> Vec<Disk> {
    let Some(connection) = connect(r"ROOT\CIMV2") else {
        return Vec::new();
    };
    let Some(rows) = connection.select("SELECT Index,Model,Size FROM Win32_DiskDrive") else {
        return Vec::new();
    };
    (0..32)
        .map_while(|_| next(&rows, 120))
        .filter_map(|row| {
            Some((
                value(&row, "Index")?.parse().ok()?,
                value(&row, "Model")?,
                value(&row, "Size")?.parse().ok()?,
            ))
        })
        .collect()
}

struct DiskHandle(HANDLE);
impl Drop for DiskHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn disk_query(index: u32, property: i32) -> Option<Vec<u8>> {
    let name = HSTRING::from(format!(r"\\.\PhysicalDrive{index}"));
    let disk = unsafe {
        CreateFileW(
            name.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        )
    };
    if disk == INVALID_HANDLE_VALUE {
        return None;
    }
    let disk = DiskHandle(disk);
    // STORAGE_PROPERTY_QUERY, PropertyStandardQuery, and zeroed AdditionalParameters.
    let request = [property, 0, 0];
    let mut output = vec![0u8; 4096];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            disk.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            request.as_ptr().cast(),
            size_of_val(&request) as u32,
            output.as_mut_ptr().cast(),
            output.len() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 || returned as usize > output.len() {
        return None;
    }
    output.truncate(returned as usize);
    Some(output)
}

fn temperatures(bytes: &[u8]) -> Option<i32> {
    let limit = u32_at(bytes, 4)? as usize;
    let count = usize::from(u16_at(bytes, 12)?);
    let records = bytes.get(24..limit)?.get(..count.checked_mul(16)?)?;
    records
        .chunks_exact(16)
        .filter_map(|row| {
            let value = i32::from(i16::from_le_bytes(row[2..4].try_into().ok()?));
            Metric::DiskTemperature.accepts(value).then_some(value)
        })
        .max()
}

pub(super) fn disk_temperature() -> Option<i32> {
    type Indices = Option<(Instant, Vec<u32>)>;
    static DISKS: OnceLock<Mutex<Indices>> = OnceLock::new();
    let mut cache = DISKS.get_or_init(|| Mutex::new(None)).lock().ok()?;
    if cache
        .as_ref()
        .is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(30))
    {
        *cache = Some((
            Instant::now(),
            disks().into_iter().map(|disk| disk.0).collect(),
        ));
    }
    let indices = cache.as_ref()?.1.clone();
    drop(cache);
    indices
        .into_iter()
        .filter_map(|index| {
            [
                StorageDeviceTemperatureProperty,
                StorageAdapterTemperatureProperty,
            ]
            .into_iter()
            .find_map(|property| temperatures(&disk_query(index, property)?))
        })
        .max()
}

fn storage() -> Option<String> {
    join(
        disks().into_iter().map(|(index, model, bytes)| {
            let bus = disk_query(index, StorageDeviceProperty)
                .and_then(|desc| u32_at(&desc, 28))
                .and_then(|bus| match bus {
                    7 => Some("USB"),
                    11 => Some("SATA"),
                    17 => Some("NVMe"),
                    _ => None,
                });
            join(
                [
                    Some(model),
                    (bytes > 0).then(|| gib(bytes)),
                    bus.map(|bus| format!("({bus})")),
                ],
                " ",
            )
        }),
        " · ",
    )
}

fn os() -> Option<String> {
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = reg(key, "CurrentBuildNumber")?.parse::<u32>().ok()?;
    let name = if build >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    let desc = reg(key, "DisplayVersion").unwrap_or_default();
    Some(format!(
        "{name} {}(Build {build})",
        if desc.is_empty() {
            desc
        } else {
            format!("{desc} ")
        }
    ))
}

fn battery() -> Option<String> {
    let mut state = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut state) } == 0
        || state.BatteryFlag & 128 != 0 && state.BatteryFlag != 255
    {
        return None;
    }
    let power = match state.ACLineStatus {
        0 => Some("电池供电".to_owned()),
        1 => Some("外接电源".to_owned()),
        _ => None,
    };
    let level = (state.BatteryLifePercent <= 100).then(|| format!("{}%", state.BatteryLifePercent));
    let health = (|| {
        let connection = connect(r"ROOT\WMI")?;
        let sum = |query: &str, field: &str| {
            let rows = connection.select(query)?;
            let values: Vec<u64> = (0..16)
                .map_while(|_| next(&rows, 120))
                .filter_map(|row| value(&row, field)?.parse::<u64>().ok())
                .filter(|number| (1..=1_000_000).contains(number))
                .collect();
            (!values.is_empty()).then_some((values.len(), values.iter().sum::<u64>()))
        };
        let (design_count, design) = sum(
            "SELECT DesignedCapacity FROM BatteryStaticData WHERE Active=TRUE",
            "DesignedCapacity",
        )?;
        let (full_count, full) = sum(
            "SELECT FullChargedCapacity FROM BatteryFullChargedCapacity WHERE Active=TRUE",
            "FullChargedCapacity",
        )?;
        (design_count == full_count && full * 100 / design <= 150)
            .then(|| format!("设计 {design} mWh · 健康度 {}%", full * 100 / design))
    })();
    join([level, power, health], " · ")
}

pub(super) fn read() -> BTreeMap<HostInfo, String> {
    let firmware = firmware()
        .map(|raw| firmware_fields(&raw))
        .unwrap_or_default();
    let (name, specs) = cpu();
    let bios_key = r"HARDWARE\DESCRIPTION\System\BIOS";
    [
        (HostInfo::CpuName, name.or(firmware.cpu)),
        (HostInfo::CpuSpecs, join([specs, firmware.socket], " · ")),
        (
            HostInfo::MotherboardName,
            firmware.board.or(firmware.system).or_else(|| {
                join(
                    [
                        reg(bios_key, "BaseBoardManufacturer"),
                        reg(bios_key, "BaseBoardProduct"),
                    ],
                    " ",
                )
            }),
        ),
        (
            HostInfo::BiosVersion,
            firmware.bios.or_else(|| {
                join(
                    [
                        reg(bios_key, "BIOSVersion"),
                        reg(bios_key, "BIOSReleaseDate"),
                    ],
                    " ",
                )
            }),
        ),
        (HostInfo::MemorySummary, memory(&firmware.modules)),
        (HostInfo::GpuSummary, gpu()),
        (HostInfo::StorageSummary, storage()),
        (HostInfo::OsVersion, os()),
        (HostInfo::BatterySummary, battery()),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value.filter(|text| label(text, 128))?)))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphics_capacity_keeps_more_than_four_gib() {
        for capacity in [6, 8, 16] {
            assert_eq!(
                gpu_entry("GPU", capacity * 1024 * 1024 * 1024),
                Some(format!("GPU {capacity} GiB"))
            );
        }
    }

    #[test]
    fn firmware_reads_only_allowlisted_fields_and_checks_record_bounds() {
        let mut table = vec![2, 8, 0, 0, 1, 2, 0, 3];
        table.extend(b"Vendor\0Model\0private-board-serial\0\0");
        let mut bytes = vec![0; 8];
        bytes[4..8].copy_from_slice(&(table.len() as u32).to_le_bytes());
        bytes.extend(table);
        assert_eq!(
            firmware_fields(&bytes).board.as_deref(),
            Some("Vendor Model")
        );
        assert!(firmware_fields(&bytes[..bytes.len() - 1]).board.is_none());
        for value in [
            r"C:\Account",
            "c7a36359-d0d1-4cbf-86ba-6a8b7684f299",
            "00-11-22-AA-BB-CC",
        ] {
            assert!(safe_text(value).is_none());
        }
    }

    #[test]
    fn bounds_storage_temperature_descriptors() {
        let mut bytes = vec![0; 40];
        bytes[4] = 40;
        bytes[12] = 1;
        bytes[26] = 40;
        assert_eq!(temperatures(&bytes), Some(40));
        bytes[12] = 2;
        assert!(temperatures(&bytes).is_none());
    }
}
