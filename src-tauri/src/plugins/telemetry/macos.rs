//! Read-only host data. Never run shell commands, open a driver or request elevation.
use super::{HostInfo, Metric, Readings, Sample, IDLE};
use core_foundation::{
    base::{CFAllocatorRef, CFType, CFTypeRef, TCFType},
    dictionary::{CFDictionary, CFMutableDictionaryRef},
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use mijia_plugin_contract::{package::label, system::Identity};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{c_char, CStr},
    mem::{offset_of, size_of},
    ptr,
    sync::LazyLock,
    time::{Duration, Instant},
};

// One Mach send right for the lifetime of this process, shared by all samples.
static HOST: LazyLock<libc::host_t> = LazyLock::new(|| unsafe { libc::mach_host_self() });

fn sysctl(name: &CStr) -> Option<Vec<u8>> {
    let mut buffer = vec![0u8; 256];
    let mut size = buffer.len();
    // All names below are fixed public properties. No new value is supplied.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    if status != 0 || size == 0 || size > buffer.len() {
        return None;
    }
    buffer.truncate(size);
    Some(buffer)
}

fn text(name: &CStr) -> Option<String> {
    let bytes = sysctl(name)?;
    let value = CStr::from_bytes_until_nul(&bytes)
        .ok()?
        .to_str()
        .ok()?
        .trim();
    label(value, 128).then(|| value.to_owned())
}

fn number(name: &CStr) -> Option<u64> {
    let bytes = sysctl(name)?;
    match bytes.len() {
        4 => Some(u32::from_ne_bytes(bytes.try_into().ok()?) as u64),
        8 => Some(u64::from_ne_bytes(bytes.try_into().ok()?)),
        _ => None,
    }
}

fn percent(part: u64, total: u64) -> Option<i32> {
    if total == 0 || part > total {
        return None;
    }
    Some(((part as u128 * 100 + total as u128 / 2) / total as u128) as i32)
}

fn ticks() -> Option<[u32; 4]> {
    let mut counts = [0u32; 4];
    let mut len = libc::HOST_CPU_LOAD_INFO_COUNT;
    // HOST_CPU_LOAD_INFO writes four natural_t counters, measured in ticks.
    let status = unsafe {
        libc::host_statistics(
            *HOST,
            libc::HOST_CPU_LOAD_INFO,
            counts.as_mut_ptr().cast(),
            &mut len,
        )
    };
    (status == libc::KERN_SUCCESS && len == counts.len() as u32).then_some(counts)
}

fn utilization(before: [u32; 4], after: [u32; 4]) -> Option<i32> {
    let mut total = 0;
    let mut busy = 0;
    for (index, (new, old)) in after.into_iter().zip(before).enumerate() {
        let delta = u64::from(new.checked_sub(old)?);
        total += delta;
        if index != libc::CPU_STATE_IDLE as usize {
            busy += delta;
        }
    }
    percent(busy, total)
}

#[derive(Default)]
pub(super) struct Cache {
    cpu: Option<(Instant, [u32; 4])>,
}

fn cpu(cache: &mut Cache) -> Option<i32> {
    // The first read also needs an interval. Only the dedicated collector waits.
    let before = match cache.cpu.take() {
        Some((time, counts)) if time.elapsed() < IDLE => counts,
        _ => {
            let first = ticks()?;
            std::thread::sleep(Duration::from_millis(100));
            first
        }
    };
    let after = ticks()?;
    cache.cpu = Some((Instant::now(), after));
    utilization(before, after)
}

fn memory() -> Option<i32> {
    // Zero-initialize newer trailing fields that an older kernel may omit.
    let mut stats: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut len = libc::HOST_VM_INFO64_COUNT;
    let status = unsafe {
        libc::host_statistics64(
            *HOST,
            libc::HOST_VM_INFO64,
            ptr::addr_of_mut!(stats).cast(),
            &mut len,
        )
    };
    if status != libc::KERN_SUCCESS
        || (len as usize) * size_of::<libc::integer_t>()
            < offset_of!(libc::vm_statistics64, internal_page_count) + size_of::<u32>()
    {
        return None;
    }
    // Anonymous (excluding purgeable) + wired + physical compressor pages.
    // Do not count the file cache or the uncompressed size of compressed pages.
    let pages = u64::from(
        stats
            .internal_page_count
            .saturating_sub(stats.purgeable_count),
    ) + u64::from(stats.wire_count)
        + u64::from(stats.compressor_page_count);
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_size <= 0 {
        return None;
    }
    percent(pages.checked_mul(page_size as u64)?, number(c"hw.memsize")?)
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingService(port: u32, matching: CFMutableDictionaryRef) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> CFTypeRef;
    fn IOObjectRelease(object: u32) -> i32;
}

struct Service(u32);
impl Service {
    fn find(name: &CStr) -> Option<Self> {
        let query = unsafe { IOServiceMatching(name.as_ptr()) };
        if query.is_null() {
            return None;
        }
        // IOKit consumes the matching dictionary even if no service matches.
        let service = unsafe { IOServiceGetMatchingService(0, query) };
        (service != 0).then(|| Self(service))
    }

    fn property(&self, name: &str) -> Option<CFType> {
        let key = CFString::new(name);
        let property = unsafe {
            IORegistryEntryCreateCFProperty(self.0, key.as_concrete_TypeRef(), ptr::null(), 0)
        };
        (!property.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(property) })
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            IOObjectRelease(self.0);
        }
    }
}

fn gpu() -> Option<i32> {
    let stats = Service::find(c"IOAccelerator")?
        .property("PerformanceStatistics")?
        .downcast_into::<CFDictionary>()?;
    let key = CFString::new("Device Utilization %");
    let value = stats.find(key.as_CFTypeRef())?;
    // The entry is borrowed from the dictionary, which is still alive.
    let value = unsafe { CFType::wrap_under_get_rule(*value) };
    value.downcast_into::<CFNumber>()?.to_i32()
}

fn battery() -> Option<String> {
    let service = Service::find(c"AppleSmartBattery")?;
    let capacity = |key| {
        u64::try_from(
            service
                .property(key)?
                .downcast_into::<CFNumber>()?
                .to_i64()?,
        )
        .ok()
    };
    let level = percent(capacity("CurrentCapacity")?, capacity("MaxCapacity")?)?;
    Some(format!("{level}%"))
}

pub(in crate::plugins) fn computer_identity() -> Option<Identity> {
    Some(Identity {
        manufacturer: "Apple Inc.".into(),
        family: "Mac".into(),
        model: text(c"hw.model")?,
        ..Identity::default()
    })
}

pub(super) fn read() -> BTreeMap<HostInfo, String> {
    use HostInfo::*;
    let specs = number(c"hw.physicalcpu")
        .zip(number(c"hw.logicalcpu"))
        .map(|(cores, threads)| format!("{cores} 核 / {threads} 线程"));
    let gpu_name = Service::find(c"IOAccelerator")
        .and_then(|service| service.property("model"))
        .and_then(|name| name.downcast_into::<CFString>())
        .map(|name| name.to_string());
    [
        (CpuName, text(c"machdep.cpu.brand_string")),
        (CpuSpecs, specs),
        (MotherboardName, text(c"hw.model")),
        (
            MemorySummary,
            number(c"hw.memsize").map(|bytes| format!("{} GiB", bytes >> 30)),
        ),
        (GpuSummary, gpu_name),
        (
            OsVersion,
            text(c"kern.osproductversion").map(|version| format!("macOS {version}")),
        ),
        (BatterySummary, battery()),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value.filter(|v| label(v, 128))?)))
    .collect()
}

pub(super) fn collect(metrics: &BTreeSet<Metric>, cache: &mut Cache) -> Readings {
    metrics
        .iter()
        .filter_map(|&metric| {
            let (value, source) = match metric {
                Metric::CpuUtilization => (cpu(cache)?, "machCpuLoad"),
                Metric::MemoryUtilization => (memory()?, "machVmStatistics"),
                Metric::GpuUtilization => (gpu()?, "ioAccelerator"),
                _ => return None,
            };
            metric.accepts(value).then(|| {
                (
                    metric,
                    Sample {
                        value,
                        source,
                        unit: metric.unit(),
                        sampled_at: chrono::Utc::now().timestamp_millis(),
                    },
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_nice_reset_and_empty_intervals() {
        assert_eq!(utilization([1; 4], [4, 2, 6, 2]), Some(50));
        assert_eq!(utilization([0; 4], [0, 0, 10, 0]), Some(0));
        assert_eq!(utilization([0; 4], [2, 4, 0, 1]), Some(100));
        assert_eq!(utilization([1; 4], [1; 4]), None);
        assert_eq!(utilization([1; 4], [2, 0, 3, 4]), None);
        assert_eq!(percent(2, 1), None);
        assert_eq!(percent(0, 0), None);
    }

    #[tokio::test]
    async fn plugin_lease_and_status_menu_share_fresh_readings() {
        let cancel = tokio_util::sync::CancellationToken::new();
        let lease = super::super::Lease::new(
            &[Metric::CpuUtilization, Metric::MemoryUtilization],
            &cancel,
        );
        lease.wait_for_first(&cancel).await;
        let values = lease.snapshot();
        assert!(values.contains_key(&Metric::CpuUtilization));
        assert!(values.contains_key(&Metric::MemoryUtilization));
        let title = crate::plugins::menu_bar_usage().unwrap();
        assert!(title.contains("CPU ") && title.contains("内存 "));
        assert!(!title.contains("温度"));
        assert!(super::super::detail_host_info(HostInfo::OsVersion, &cancel)
            .await
            .unwrap()
            .starts_with("macOS "));
        cancel.cancel();
    }

    #[test]
    fn native_metrics_are_bounded_and_missing_sensors_stay_absent() {
        let samples = collect(&Metric::ALL.into_iter().collect(), &mut Cache::default());
        assert!(samples.contains_key(&Metric::CpuUtilization));
        assert!(samples.contains_key(&Metric::MemoryUtilization));
        assert!(samples
            .iter()
            .all(|(metric, value)| metric.accepts(value.value) && value.unit == "%"));
        assert!(!samples.contains_key(&Metric::CpuTemperature));
        assert!(!samples.contains_key(&Metric::GpuFanRpm));
        let specs = read();
        assert!(
            specs.contains_key(&HostInfo::OsVersion)
                && specs.contains_key(&HostInfo::MemorySummary)
        );
        assert!(computer_identity().unwrap().wmi_classes.is_empty());
    }
}
