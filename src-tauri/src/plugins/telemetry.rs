use mijia_plugin_contract::automation::{Metric, Sample};
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Cache {
    values: BTreeMap<Metric, (Instant, Option<Sample>)>,
    #[cfg(windows)]
    cpu: Option<(Instant, [u64; 3])>,
}

pub(super) fn snapshot(metrics: &[Metric]) -> BTreeMap<Metric, Sample> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    // Another endpoint can share the cached sample on its next turn instead of
    // waiting on a driver call while holding its own hardware queue.
    let Some(mut cache) = CACHE.get_or_init(Mutex::default).try_lock().ok() else {
        return BTreeMap::new();
    };
    let now = Instant::now();
    let needs_sample = |metric| {
        metrics.contains(&metric)
            && cache.values.get(&metric).is_none_or(|(sampled, _)| {
                now.saturating_duration_since(*sampled) >= SAMPLE_INTERVAL
            })
    };
    let gpu_metrics = [Metric::GpuTemperature, Metric::GpuUtilization, Metric::GpuPower, Metric::GpuFanSpeed];
    let requested = gpu_metrics.map(needs_sample);
    if requested.iter().any(|needed| *needed) {
        let readings = platform_gpu(requested);
        for ((metric, requested), value) in gpu_metrics.into_iter().zip(requested).zip(readings) {
            if requested {
                cache.values.insert(
                    metric,
                    (
                        Instant::now(),
                        value.map(|(value, source)| make_sample(metric, value, source)),
                    ),
                );
            }
        }
    }
    for &metric in metrics
        .iter()
        .filter(|m| matches!(m, Metric::CpuTemperature | Metric::CpuUtilization | Metric::MemoryUtilization))
    {
        if cache
            .values
            .get(&metric)
            .is_none_or(|(sampled, _)| now.saturating_duration_since(*sampled) >= SAMPLE_INTERVAL)
        {
            let value = platform_cpu(metric, &mut cache);
            cache.values.insert(
                metric,
                (
                    Instant::now(),
                    value.map(|(value, source)| make_sample(metric, value, source)),
                ),
            );
        }
    }
    metrics
        .iter()
        .filter_map(|metric| {
            let (time, sample) = cache.values.get(metric)?;
            (time.elapsed() <= 3 * SAMPLE_INTERVAL).then_some((*metric, sample.as_ref()?.clone()))
        })
        .collect()
}

fn make_sample(metric: Metric, value: i32, source: &'static str) -> Sample {
    let unit = match metric {
        Metric::CpuTemperature | Metric::GpuTemperature => "°C",
        Metric::CpuUtilization | Metric::GpuUtilization | Metric::MemoryUtilization | Metric::GpuFanSpeed => "%",
        Metric::GpuPower => "W",
    };
    Sample {
        value,
        sampled_at: chrono::Utc::now().timestamp_millis(),
        unit,
        source,
    }
}

#[cfg(windows)]
pub(super) use native::{computer_identity, wmi_integer};

type Sensor = Option<(i32, &'static str)>;

#[cfg(not(windows))]
fn platform_cpu(_: Metric, _: &mut Cache) -> Sensor {
    None
}
#[cfg(not(windows))]
fn platform_gpu(_: [bool; 4]) -> [Sensor; 4] {
    [None; 4]
}

#[cfg(windows)]
fn platform_cpu(metric: Metric, cache: &mut Cache) -> Sensor {
    use windows::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    if metric == Metric::MemoryUtilization {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut memory = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        return (unsafe { GlobalMemoryStatusEx(&mut memory) } != 0 && memory.dwMemoryLoad <= 100)
            .then_some((memory.dwMemoryLoad as i32, "windowsMemoryStatus"));
    }
    if metric == Metric::CpuTemperature {
        return native::cpu_temperature().map(|value| (value, "acpiCpuThermalZone"));
    }
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let convert =
        |value: FILETIME| (u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime);
    let current = [idle, kernel, user].map(convert);
    let (last, previous) = cache.cpu.replace((Instant::now(), current))?;
    if last.elapsed() > Duration::from_secs(5) {
        return None;
    }
    utilization(previous, current).map(|value| (value, "windowsSystemTimes"))
}

#[cfg(any(windows, test))]
fn utilization(previous: [u64; 3], current: [u64; 3]) -> Option<i32> {
    let idle = current[0].checked_sub(previous[0])?;
    let kernel = current[1].checked_sub(previous[1])?;
    let user = current[2].checked_sub(previous[2])?;
    let total = u128::from(kernel) + u128::from(user);
    let busy = total.checked_sub(u128::from(idle))?;
    (100 * busy + total / 2)
        .checked_div(total)
        .map(|percent| percent as i32)
}

#[cfg(windows)]
fn platform_gpu([temperature, utilization, power, fan]: [bool; 4]) -> [Sensor; 4] {
    let win_usage = utilization.then(native::gpu_utilization).flatten();
    let gpu = [temperature, utilization && win_usage.is_none(), power, fan];
    let [temp, usage, watts, percent] = if gpu.iter().any(|v| *v) {
        native::nvml(gpu).unwrap_or_default()
    } else {
        [None; 4]
    };
    let amd = temperature.then(native::amd_temperature).flatten();
    let heat = [temp.map(|v| (v, "nvml")), amd.map(|v| (v, "amdAdl"))]
        .into_iter().flatten().max_by_key(|(v, _)| *v);
    [
        heat,
        win_usage.map(|v| (v, "windowsGpuEngines")).or_else(|| usage.map(|v| (v, "nvml"))),
        watts.map(|v| (v, "nvml")),
        percent.map(|v| (v, "nvml")),
    ]
}

#[cfg(windows)]
mod native {
    use std::{
        collections::HashMap,
        ffi::c_void,
        sync::{Mutex, OnceLock},
        time::{Duration, Instant},
    };
    use windows::{
        core::{s, w, PCWSTR},
        Win32::{
            Foundation::{FreeLibrary, HMODULE},
            System::{
                LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
                Performance::{
                    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
                    PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W,
                    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
                },
                Variant::{VariantToString, VariantToUInt32},
                Wmi::WBEM_S_FALSE,
            },
        },
    };

    use mijia_hardware_broker::wmi::{connect, next, property};

    pub(in crate::plugins) fn computer_identity(
        classes: std::collections::BTreeSet<mijia_plugin_contract::system::WmiClass>,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Option<mijia_plugin_contract::system::Identity> {
        mijia_hardware_broker::wmi::computer_identity(&classes, || cancel.is_cancelled())
    }

    pub(in crate::plugins) fn wmi_integer(
        namespace: &str,
        class: &str,
        field: &str,
    ) -> Option<i32> {
        let connection = connect(namespace)?;
        let rows = connection.select(&format!("SELECT {field} FROM {class}"))?;
        let row = next(&rows, 500)?;
        // A timeout or provider error cannot prove that the class has just one instance.
        let mut remaining = [None];
        let mut returned = 0;
        let status = unsafe { rows.Next(150, &mut remaining, &mut returned) };
        if status.0 != WBEM_S_FALSE.0 || returned != 0 {
            return None;
        }
        let wide = windows::core::HSTRING::from(field);
        property(&row, PCWSTR(wide.as_ptr()), |value| unsafe {
            windows::Win32::System::Variant::VariantToInt32(value).ok()
        })
    }

    pub(super) fn cpu_temperature() -> Option<i32> {
        unsafe {
            let connection = connect("ROOT\\WMI")?;
            let rows = connection.select(
                "SELECT InstanceName, CurrentTemperature FROM MSAcpi_ThermalZoneTemperature",
            )?;
            let limit = Instant::now() + Duration::from_millis(350);
            let mut warmest = None;
            for _ in 0..24 {
                let Some(timeout) = limit.checked_duration_since(Instant::now()) else {
                    break;
                };
                let timeout = timeout.as_millis() as i32;
                let mut result = [None];
                let mut returned = 0;
                if rows.Next(timeout, &mut result, &mut returned).is_err() || returned != 1 {
                    break;
                }
                let object = result[0].as_ref()?;
                let Some(name) = property(object, w!("InstanceName"), |value| {
                    let mut buffer = [0u16; 256];
                    VariantToString(value, &mut buffer).ok()?;
                    let len = buffer.iter().position(|&char| char == 0)?;
                    Some(String::from_utf16_lossy(&buffer[..len]).to_ascii_uppercase())
                }) else {
                    continue;
                };
                if !name
                    .split(|char: char| !char.is_ascii_alphanumeric())
                    .any(|field| {
                        field == "CPU"
                            || field.strip_prefix("CPU").is_some_and(|n| {
                                !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
                            })
                    })
                {
                    continue;
                }
                let Some(value) = property(object, w!("CurrentTemperature"), |value| {
                    VariantToUInt32(value).ok()
                }) else {
                    continue;
                };
                let celsius = ((i64::from(value) - 2732) / 10) as i32;
                if (0..=115).contains(&celsius) {
                    warmest = Some(warmest.map_or(celsius, |previous: i32| previous.max(celsius)));
                }
            }
            warmest
        }
    }

    struct Library(HMODULE);
    impl Drop for Library {
        fn drop(&mut self) {
            let _ = unsafe { FreeLibrary(self.0) };
        }
    }

    pub(super) fn nvml(
        [wants_temperature, wants_utilization, wants_power, wants_fan]: [bool; 4],
    ) -> Option<[Option<i32>; 4]> {
        #[repr(C)]
        struct Utilization {
            gpu: u32,
            memory: u32,
        }
        unsafe {
            let lib =
                Library(LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?);
            macro_rules! lookup {
                ($name:literal, $signature:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(
                        GetProcAddress(lib.0, s!($name))?,
                    )
                };
            }
            let init = lookup!("nvmlInit_v2", unsafe extern "C" fn() -> i32);
            let shutdown = lookup!("nvmlShutdown", unsafe extern "C" fn() -> i32);
            let count = lookup!(
                "nvmlDeviceGetCount_v2",
                unsafe extern "C" fn(*mut u32) -> i32
            );
            let handle = lookup!(
                "nvmlDeviceGetHandleByIndex_v2",
                unsafe extern "C" fn(u32, *mut *mut c_void) -> i32
            );
            macro_rules! optional {
                ($name:literal, $signature:ty) => {
                    GetProcAddress(lib.0, s!($name)).map(|ptr| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(ptr)
                    })
                };
            }
            type DeviceReading = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
            let power = optional!("nvmlDeviceGetPowerUsage", DeviceReading);
            let fan = optional!("nvmlDeviceGetFanSpeed", DeviceReading);
            let temperature = optional!(
                "nvmlDeviceGetTemperature",
                unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32
            );
            let usage = optional!(
                "nvmlDeviceGetUtilizationRates",
                unsafe extern "C" fn(*mut c_void, *mut Utilization) -> i32
            );
            if init() != 0 {
                return None;
            }
            let mut number = 0;
            let mut max_temperature = None;
            let mut max_usage = None;
            let mut max_power = None;
            let mut max_fan = None;
            if count(&mut number) == 0 {
                for index in 0..number.min(16) {
                    let mut device = std::ptr::null_mut();
                    if handle(index, &mut device) != 0 || device.is_null() {
                        continue;
                    }
                    let mut result = 0;
                    if wants_temperature
                        && temperature.is_some_and(|read| read(device, 0, &mut result) == 0)
                        && result <= 115
                    {
                        max_temperature =
                            Some(max_temperature.map_or(result, |v: u32| v.max(result)));
                    }
                    let mut util = Utilization { gpu: 0, memory: 0 };
                    if wants_utilization && usage.is_some_and(|read| read(device, &mut util) == 0) && util.gpu <= 100 {
                        max_usage = Some(max_usage.map_or(util.gpu, |v: u32| v.max(util.gpu)));
                    }
                    if wants_power && power.is_some_and(|read| read(device, &mut result) == 0)
                        && result <= 2_000_000
                    {
                        max_power = std::cmp::max(max_power, Some((result + 500) / 1000));
                    }
                    if wants_fan && fan.is_some_and(|read| read(device, &mut result) == 0)
                        && result <= 200
                    {
                        max_fan = std::cmp::max(max_fan, Some(result));
                    }
                }
            }
            shutdown();
            Some([max_temperature, max_usage, max_power, max_fan].map(|value| value.map(|v| v as i32)))
        }
    }

    pub(super) fn amd_temperature() -> Option<i32> {
        #[repr(C)]
        #[derive(Clone)]
        struct Adapter {
            size: i32,
            index: i32,
            udid: [u8; 256],
            bus: i32,
            device: i32,
            function: i32,
            vendor: i32,
            name: [u8; 256],
            display: [u8; 256],
            present: i32,
            exists: i32,
            driver: [u8; 256],
            driver_ext: [u8; 256],
            pnp: [u8; 256],
            os_display: i32,
        }
        #[repr(C)]
        struct Temperature {
            size: i32,
            millidegrees: i32,
        }
        type Context = *mut c_void;

        unsafe extern "system" fn allocate(size: i32) -> *mut c_void {
            unsafe extern "C" {
                fn malloc(size: usize) -> *mut c_void;
            }
            if !(1..=4 * 1024 * 1024).contains(&size) {
                return std::ptr::null_mut();
            }
            unsafe { malloc(size as usize) }
        }

        unsafe {
            let lib = Library(
                LoadLibraryExW(w!("atiadlxx.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?,
            );
            macro_rules! lookup {
                ($name:literal, $signature:ty) => {
                    GetProcAddress(lib.0, s!($name)).map(|call| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(
                            call,
                        )
                    })
                };
            }
            let create = lookup!(
                "ADL2_Main_Control_Create",
                unsafe extern "C" fn(
                    unsafe extern "system" fn(i32) -> *mut c_void,
                    i32,
                    *mut Context,
                ) -> i32
            )?;
            let destroy = lookup!(
                "ADL2_Main_Control_Destroy",
                unsafe extern "C" fn(Context) -> i32
            )?;
            let count = lookup!(
                "ADL2_Adapter_NumberOfAdapters_Get",
                unsafe extern "C" fn(Context, *mut i32) -> i32
            )?;
            let adapters = lookup!(
                "ADL2_Adapter_AdapterInfo_Get",
                unsafe extern "C" fn(Context, *mut Adapter, i32) -> i32
            )?;
            let od5 = lookup!(
                "ADL2_Overdrive5_Temperature_Get",
                unsafe extern "C" fn(Context, i32, i32, *mut Temperature) -> i32
            );
            let od6 = lookup!(
                "ADL2_Overdrive6_Temperature_Get",
                unsafe extern "C" fn(Context, i32, *mut i32) -> i32
            );
            let mut context = std::ptr::null_mut();
            if create(allocate, 1, &mut context) != 0 || context.is_null() {
                return None;
            }
            let read = || {
                let mut number = 0;
                if count(context, &mut number) != 0 || !(1..=64).contains(&number) {
                    return None;
                }
                let empty = Adapter {
                    size: std::mem::size_of::<Adapter>() as i32,
                    ..std::mem::zeroed()
                };
                let mut info = vec![empty; number as usize];
                if adapters(
                    context,
                    info.as_mut_ptr(),
                    (number as usize * std::mem::size_of::<Adapter>()) as i32,
                ) != 0
                {
                    return None;
                }
                info.iter()
                    .filter(|item| item.present != 0)
                    .filter_map(|adapter| {
                        let mut result = Temperature {
                            size: std::mem::size_of::<Temperature>() as i32,
                            millidegrees: 0,
                        };
                        let available = od6.is_some_and(|read| {
                            read(context, adapter.index, &mut result.millidegrees) == 0
                        }) || od5
                            .is_some_and(|read| read(context, adapter.index, 0, &mut result) == 0);
                        (available && (0..=115000).contains(&result.millidegrees))
                            .then_some(result.millidegrees / 1000)
                    })
                    .max()
            };
            let temperature = read();
            destroy(context);
            temperature
        }
    }

    pub(super) fn gpu_utilization() -> Option<i32> {
        // The two PDH samples live in one bounded call. No poller or counter remains open.
        static SAMPLER: OnceLock<Mutex<()>> = OnceLock::new();
        let _lock = SAMPLER.get_or_init(Mutex::default).try_lock().ok()?;
        struct Query(PDH_HQUERY);
        impl Drop for Query {
            fn drop(&mut self) {
                unsafe { PdhCloseQuery(self.0) };
            }
        }
        unsafe {
            let mut handle = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) != 0 {
                return None;
            }
            let query = Query(handle);
            let mut counter = PDH_HCOUNTER::default();
            if PdhAddEnglishCounterW(
                query.0,
                w!(r"\GPU Engine(*)\Utilization Percentage"),
                0,
                &mut counter,
            ) != 0
                || PdhCollectQueryData(query.0) != 0
            {
                return None;
            }
            std::thread::sleep(Duration::from_millis(120));
            if PdhCollectQueryData(query.0) != 0 {
                return None;
            }
            let mut bytes = 0;
            let mut count = 0;
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
            if bytes == 0 || bytes > 512 * 1024 {
                return None;
            }
            let mut data = vec![0usize; (bytes as usize).div_ceil(std::mem::size_of::<usize>())];
            let ptr = data.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(ptr),
            ) != 0
                || count as usize
                    > bytes as usize / std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()
            {
                return None;
            }
            let mut engines = HashMap::new();
            for item in std::slice::from_raw_parts(ptr, count as usize) {
                if item.szName.is_null() || item.FmtValue.CStatus > 1 {
                    continue;
                }
                let value = item.FmtValue.Anonymous.doubleValue;
                if !value.is_finite() || !(0.0..=100.0).contains(&value) {
                    continue;
                }
                let name = item.szName.to_string().ok()?;
                if let Some((_, engine)) = name.split_once("_luid_") {
                    *engines.entry(engine.to_owned()).or_insert(0.0) += value;
                }
            }
            engines
                .into_values()
                .reduce(f64::max)
                .map(|value| value.min(100.0).round() as i32)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn usage_excludes_idle_inside_kernel_time_and_handles_counter_reset() {
        assert_eq!(super::utilization([20, 30, 5], [25, 38, 7]), Some(50));
        assert_eq!(super::utilization([20, 30, 5], [20, 30, 5]), None);
        assert_eq!(super::utilization([20, 30, 5], [0, 0, 0]), None);
    }
}
