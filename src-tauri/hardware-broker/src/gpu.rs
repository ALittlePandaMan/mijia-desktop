use serde::{Deserialize, Serialize};

pub use crate::types::{
    GpuDevice, GpuFanControl, GpuMetric, GpuPowerControl as Control, GpuVendor, Pci,
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bounds {
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub current: i32,
}

impl Bounds {
    pub fn valid(self, control: Control) -> bool {
        let (floor, ceiling) = match control {
            Control::PowerLimitWatts => (1, 2000),
            Control::PowerOffsetPercent => (-100, 100),
        };
        self.min >= floor
            && self.max <= ceiling
            && self.step > 0
            && self.step <= self.max.saturating_sub(self.min).max(1)
            && self.accepts(self.current)
    }

    pub fn accepts(self, value: i32) -> bool {
        self.step > 0
            && (self.min..=self.max).contains(&value)
            && (i64::from(value) - i64::from(self.min)) % i64::from(self.step) == 0
    }
}

fn parse_pci_location(location: &str) -> Option<Pci> {
    let values = location
        .split(|ch: char| !ch.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let (domain, bus, device, function) = match values.as_slice() {
        [bus, device, function] => (0, *bus, *device, *function),
        [domain, bus, device, function] => (*domain, *bus, *device, *function),
        _ => return None,
    };
    let pci = Pci {
        domain,
        bus: bus.try_into().ok()?,
        device: device.try_into().ok()?,
        function: function.try_into().ok()?,
    };
    pci.valid().then_some(pci)
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        ffi::{c_void, CString},
        ptr::null_mut,
    };
    use windows_sys::Win32::{
        Foundation::FreeLibrary,
        System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
    };

    struct Library(windows_sys::Win32::Foundation::HMODULE);

    impl Library {
        fn open(name: &str) -> Option<Self> {
            let name = name.encode_utf16().chain([0]).collect::<Vec<_>>();
            let module =
                unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            (!module.is_null()).then_some(Self(module))
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }

    macro_rules! proc {
        ($lib:ident, $symbol:expr, $ty:ty) => {{
            let address = GetProcAddress($lib.0, $symbol.as_ptr())?;
            std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(address)
        }};
    }

    type NvDevice = *mut c_void;

    fn driver_text(bytes: &[u8]) -> Option<String> {
        let value = std::str::from_utf8(bytes.split(|byte| *byte == 0).next()?).ok()?;
        (!value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_graphic() || byte == b' '))
        .then(|| value.to_owned())
    }

    fn nvml<T>(call: impl FnOnce(&Library) -> Option<T>) -> Option<T> {
        let lib = Library::open("nvml.dll")?;
        unsafe {
            let init = proc!(lib, b"nvmlInit_v2\0", unsafe extern "C" fn() -> i32);
            let done = proc!(lib, b"nvmlShutdown\0", unsafe extern "C" fn() -> i32);
            if init() != 0 {
                return None;
            }
            let result = call(&lib);
            done();
            result
        }
    }

    fn nv_identity(lib: &Library, device: NvDevice) -> Option<GpuDevice> {
        #[repr(C)]
        #[derive(Default)]
        struct PciInfo {
            legacy: [u8; 16],
            domain: u32,
            bus: u32,
            device: u32,
            device_id: u32,
            subsystem_id: u32,
            address: [u8; 32],
        }

        let mut pci = PciInfo::default();
        let mut uuid = [0u8; 96];
        unsafe {
            let address = proc!(
                lib,
                b"nvmlDeviceGetPciInfo_v3\0",
                unsafe extern "C" fn(NvDevice, *mut PciInfo) -> i32
            );
            let identity = proc!(
                lib,
                b"nvmlDeviceGetUUID\0",
                unsafe extern "C" fn(NvDevice, *mut u8, u32) -> i32
            );
            if address(device, &mut pci) != 0
                || identity(device, uuid.as_mut_ptr(), uuid.len() as u32) != 0
            {
                return None;
            }
        }
        let function = driver_text(&pci.address)?
            .rsplit_once('.')?
            .1
            .parse()
            .ok()?;
        let adapter = GpuDevice {
            pci: Pci {
                domain: pci.domain,
                bus: pci.bus.try_into().ok()?,
                device: pci.device.try_into().ok()?,
                function,
            },
            vendor: GpuVendor::Nvidia,
            instance: driver_text(&uuid)?,
        };
        adapter.valid().then_some(adapter)
    }

    fn nv_inventory() -> Option<Vec<GpuDevice>> {
        nvml(|lib| unsafe {
            let count = proc!(
                lib,
                b"nvmlDeviceGetCount_v2\0",
                unsafe extern "C" fn(*mut u32) -> i32
            );
            let open = proc!(
                lib,
                b"nvmlDeviceGetHandleByIndex_v2\0",
                unsafe extern "C" fn(u32, *mut NvDevice) -> i32
            );
            let mut size = 0;
            if count(&mut size) != 0 || size > 64 {
                return None;
            }
            Some(
                (0..size)
                    .filter_map(|index| {
                        let mut device = null_mut();
                        if open(index, &mut device) != 0 || device.is_null() {
                            return None;
                        }
                        nv_identity(lib, device)
                    })
                    .collect(),
            )
        })
    }

    fn nv_device<T>(
        expected: &GpuDevice,
        call: impl FnOnce(&Library, NvDevice) -> Option<T>,
    ) -> Option<T> {
        nvml(|lib| unsafe {
            let open = proc!(
                lib,
                b"nvmlDeviceGetHandleByPciBusId_v2\0",
                unsafe extern "C" fn(*const i8, *mut NvDevice) -> i32
            );
            let pci = expected.pci;
            let bus = CString::new(format!(
                "{:08x}:{:02x}:{:02x}.{}",
                pci.domain, pci.bus, pci.device, pci.function
            ))
            .ok()?;
            let mut device = null_mut();
            if open(bus.as_ptr(), &mut device) != 0
                || device.is_null()
                || nv_identity(lib, device).as_ref() != Some(expected)
            {
                return None;
            }
            call(lib, device)
        })
    }

    fn nvidia(pci: &GpuDevice, target: Option<i32>) -> Option<Bounds> {
        nv_device(pci, |lib, device| unsafe {
            let constraints = proc!(
                lib,
                b"nvmlDeviceGetPowerManagementLimitConstraints\0",
                unsafe extern "C" fn(NvDevice, *mut u32, *mut u32) -> i32
            );
            let current = proc!(
                lib,
                b"nvmlDeviceGetPowerManagementLimit\0",
                unsafe extern "C" fn(NvDevice, *mut u32) -> i32
            );
            let (mut min, mut max, mut now) = (0, 0, 0);
            if constraints(device, &mut min, &mut max) != 0 || current(device, &mut now) != 0 {
                return None;
            }
            let bounds = Bounds {
                min: i32::try_from(min.div_ceil(1000)).ok()?,
                max: i32::try_from(max / 1000).ok()?,
                step: 1,
                current: i32::try_from(now / 1000).ok()?,
            };
            if !bounds.valid(Control::PowerLimitWatts) {
                return None;
            }
            if let Some(target) = target {
                let target = u32::try_from(target).ok()?.checked_mul(1000)?;
                if !(min..=max).contains(&target) {
                    return None;
                }
                let write = proc!(
                    lib,
                    b"nvmlDeviceSetPowerManagementLimit\0",
                    unsafe extern "C" fn(NvDevice, u32) -> i32
                );
                if write(device, target) != 0 {
                    return None;
                }
            }
            Some(bounds)
        })
    }

    fn nv_sensor(pci: &GpuDevice, metric: GpuMetric, fan: u8) -> Option<i32> {
        nv_device(pci, |lib, device| unsafe {
            type Indexed = unsafe extern "C" fn(NvDevice, u32, *mut u32) -> i32;
            let mut value = 0u32;
            let status = match metric {
                GpuMetric::Temperature => {
                    proc!(lib, b"nvmlDeviceGetTemperature\0", Indexed)(device, 0, &mut value)
                }
                GpuMetric::FanPercent => proc!(lib, b"nvmlDeviceGetFanSpeed_v2\0", Indexed)(
                    device,
                    fan.into(),
                    &mut value,
                ),
                GpuMetric::PowerWatts => proc!(
                    lib,
                    b"nvmlDeviceGetPowerUsage\0",
                    unsafe extern "C" fn(NvDevice, *mut u32) -> i32
                )(device, &mut value),
                GpuMetric::FanRpm => {
                    #[repr(C)]
                    struct FanSpeed {
                        version: u32,
                        fan: u32,
                        speed: u32,
                    }
                    let mut speed = FanSpeed {
                        version: (1 << 24) | std::mem::size_of::<FanSpeed>() as u32,
                        fan: fan.into(),
                        speed: 0,
                    };
                    let status = proc!(
                        lib,
                        b"nvmlDeviceGetFanSpeedRPM\0",
                        unsafe extern "C" fn(NvDevice, *mut FanSpeed) -> i32
                    )(device, &mut speed);
                    value = speed.speed;
                    status
                }
            };
            if status != 0 {
                return None;
            }
            if metric == GpuMetric::PowerWatts {
                value = value.div_ceil(1000);
            }
            i32::try_from(value).ok()
        })
    }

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

    type Adl = *mut c_void;
    unsafe extern "C" fn allocate(size: i32) -> *mut c_void {
        unsafe extern "C" {
            fn malloc(size: usize) -> *mut c_void;
        }
        if !(1..=4 * 1024 * 1024).contains(&size) {
            return null_mut();
        }
        unsafe { malloc(size as usize) }
    }

    fn adl<T>(call: impl FnOnce(&Library, Adl, &[Adapter]) -> Option<T>) -> Option<T> {
        let lib = Library::open("atiadlxx.dll")?;
        unsafe {
            let create = proc!(
                lib,
                b"ADL2_Main_Control_Create\0",
                unsafe extern "C" fn(
                    unsafe extern "C" fn(i32) -> *mut c_void,
                    i32,
                    *mut Adl,
                ) -> i32
            );
            let done = proc!(
                lib,
                b"ADL2_Main_Control_Destroy\0",
                unsafe extern "C" fn(Adl) -> i32
            );
            let count = proc!(
                lib,
                b"ADL2_Adapter_NumberOfAdapters_Get\0",
                unsafe extern "C" fn(Adl, *mut i32) -> i32
            );
            let info = proc!(
                lib,
                b"ADL2_Adapter_AdapterInfo_Get\0",
                unsafe extern "C" fn(Adl, *mut Adapter, i32) -> i32
            );
            let mut context = null_mut();
            if create(allocate, 1, &mut context) != 0 || context.is_null() {
                return None;
            }
            let result = (|| {
                let mut number = 0;
                if count(context, &mut number) != 0 || !(1..=64).contains(&number) {
                    return None;
                }
                let size = std::mem::size_of::<Adapter>() as i32;
                let mut adapters = vec![
                    Adapter {
                        size,
                        ..std::mem::zeroed()
                    };
                    number as usize
                ];
                if info(context, adapters.as_mut_ptr(), number * size) != 0 {
                    return None;
                }
                call(&lib, context, &adapters)
            })();
            done(context);
            result
        }
    }

    fn windows_pci(instance: &str) -> Option<Pci> {
        use windows_sys::Win32::Devices::{
            DeviceAndDriverInstallation::{
                CM_Get_DevNode_PropertyW, CM_Locate_DevNodeW, CR_SUCCESS,
            },
            Properties::{DEVPKEY_Device_LocationInfo, DEVPROP_TYPE_STRING},
        };
        let id = super::super::peer::wide(instance);
        let mut node = 0;
        let mut buffer = [0u16; 256];
        let mut size = std::mem::size_of_val(&buffer) as u32;
        let mut kind = 0;
        if unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), 0) } != CR_SUCCESS
            || unsafe {
                CM_Get_DevNode_PropertyW(
                    node,
                    &DEVPKEY_Device_LocationInfo,
                    &mut kind,
                    buffer.as_mut_ptr().cast(),
                    &mut size,
                    0,
                )
            } != CR_SUCCESS
            || kind != DEVPROP_TYPE_STRING
        {
            return None;
        }
        let end = buffer.iter().position(|unit| *unit == 0)?;
        let location = String::from_utf16(&buffer[..end]).ok()?;
        parse_pci_location(&location)
    }

    fn adl_identity(adapter: &Adapter) -> Option<GpuDevice> {
        if adapter.present == 0 {
            return None;
        }
        let pnp = driver_text(&adapter.pnp)?;
        if !pnp.to_ascii_uppercase().starts_with(r"PCI\VEN_1002&") {
            return None;
        }
        let pci = windows_pci(&pnp)?;
        if (adapter.bus, adapter.device, adapter.function)
            != (pci.bus.into(), pci.device.into(), pci.function.into())
        {
            return None;
        }
        let identity = GpuDevice {
            pci,
            vendor: GpuVendor::Amd,
            instance: pnp,
        };
        identity.valid().then_some(identity)
    }

    fn adl_device<T>(
        expected: &GpuDevice,
        call: impl FnOnce(&Library, Adl, i32) -> Option<T>,
    ) -> Option<T> {
        adl(|lib, context, adapters| {
            let mut selected = adapters.iter().filter_map(|adapter| {
                let identity = adl_identity(adapter)?;
                (identity.pci == expected.pci).then_some((identity, adapter.index))
            });
            let (identity, index) = selected.next()?;
            if &identity != expected || selected.any(|(other, n)| other != identity || n != index) {
                return None;
            }
            call(lib, context, index)
        })
    }

    pub fn inventory() -> Vec<GpuDevice> {
        let mut devices = nv_inventory().unwrap_or_default();
        devices.extend(
            adl(|_, _, adapters| {
                Some(adapters.iter().filter_map(adl_identity).collect::<Vec<_>>())
            })
            .unwrap_or_default(),
        );
        devices.sort_unstable();
        devices.dedup();
        devices
    }

    fn amd(pci: &GpuDevice, target: Option<i32>) -> Option<Bounds> {
        adl_device(pci, |lib, context, index| unsafe {
            let caps = proc!(
                lib,
                b"ADL2_Overdrive6_PowerControl_Caps\0",
                unsafe extern "C" fn(Adl, i32, *mut i32) -> i32
            );
            let range = proc!(
                lib,
                b"ADL2_Overdrive6_PowerControlInfo_Get\0",
                unsafe extern "C" fn(Adl, i32, *mut i32) -> i32
            );
            let current = proc!(
                lib,
                b"ADL2_Overdrive6_PowerControl_Get\0",
                unsafe extern "C" fn(Adl, i32, *mut i32, *mut i32) -> i32
            );
            let (mut supported, mut now, mut default) = (0, 0, 0);
            let mut info = [0; 5];
            if caps(context, index, &mut supported) != 0
                || supported != 1
                || range(context, index, info.as_mut_ptr()) != 0
                || current(context, index, &mut now, &mut default) != 0
            {
                return None;
            }
            let bounds = Bounds {
                min: info[0],
                max: info[1],
                step: info[2],
                current: now,
            };
            if !bounds.valid(Control::PowerOffsetPercent) {
                return None;
            }
            if let Some(target) = target {
                if !bounds.accepts(target) {
                    return None;
                }
                let write = proc!(
                    lib,
                    b"ADL2_Overdrive6_PowerControl_Set\0",
                    unsafe extern "C" fn(Adl, i32, i32) -> i32
                );
                if write(context, index, target) != 0 {
                    return None;
                }
            }
            Some(bounds)
        })
    }

    fn adl_sensor(pci: &GpuDevice, metric: GpuMetric, fan: u8) -> Option<i32> {
        if fan != 0 {
            return None;
        }
        adl_device(pci, |lib, context, index| unsafe {
            match metric {
                GpuMetric::Temperature => {
                    let mut milli = 0;
                    let read = proc!(
                        lib,
                        b"ADL2_Overdrive6_Temperature_Get\0",
                        unsafe extern "C" fn(Adl, i32, *mut i32) -> i32
                    );
                    (read(context, index, &mut milli) == 0).then_some(milli / 1000)
                }
                GpuMetric::FanPercent | GpuMetric::FanRpm => {
                    #[repr(C)]
                    struct FanSpeed {
                        size: i32,
                        kind: i32,
                        speed: i32,
                        flags: i32,
                    }
                    let mut speed = FanSpeed {
                        size: std::mem::size_of::<FanSpeed>() as i32,
                        kind: if metric == GpuMetric::FanPercent {
                            1
                        } else {
                            2
                        },
                        speed: 0,
                        flags: 0,
                    };
                    let read = proc!(
                        lib,
                        b"ADL2_Overdrive5_FanSpeed_Get\0",
                        unsafe extern "C" fn(Adl, i32, i32, *mut FanSpeed) -> i32
                    );
                    (read(context, index, 0, &mut speed) == 0).then_some(speed.speed)
                }
                GpuMetric::PowerWatts => None,
            }
        })
    }

    #[repr(C)]
    #[derive(Default)]
    struct AdlFanInfo {
        kind: i32,
        percent: i32,
        rpm: i32,
        extension: [i32; 2],
    }

    fn adl_fan_info(lib: &Library, context: Adl, index: i32) -> Option<AdlFanInfo> {
        let mut value = AdlFanInfo::default();
        unsafe {
            let read = proc!(
                lib,
                b"ADL2_Overdrive6_FanSpeed_Get\0",
                unsafe extern "C" fn(Adl, i32, *mut AdlFanInfo) -> i32
            );
            (read(context, index, &mut value) == 0).then_some(value)
        }
    }

    #[derive(Clone, Copy)]
    struct FanStatus {
        count: u8,
        manual: bool,
        bounds: Bounds,
    }

    fn nv_fan(expected: &GpuDevice, fan: u8, set: Option<i32>) -> Option<FanStatus> {
        nv_device(expected, |lib, device| unsafe {
            type Read = unsafe extern "C" fn(NvDevice, u32, *mut u32) -> i32;
            let number = proc!(
                lib,
                b"nvmlDeviceGetNumFans\0",
                unsafe extern "C" fn(NvDevice, *mut u32) -> i32
            );
            let policy = proc!(lib, b"nvmlDeviceGetFanControlPolicy_v2\0", Read);
            let target = proc!(lib, b"nvmlDeviceGetTargetFanSpeed\0", Read);
            let limit = proc!(
                lib,
                b"nvmlDeviceGetMinMaxFanSpeed\0",
                unsafe extern "C" fn(NvDevice, *mut u32, *mut u32) -> i32
            );
            let write = proc!(
                lib,
                b"nvmlDeviceSetFanSpeed_v2\0",
                unsafe extern "C" fn(NvDevice, u32, u32) -> i32
            );
            let _restore = proc!(
                lib,
                b"nvmlDeviceSetDefaultFanSpeed_v2\0",
                unsafe extern "C" fn(NvDevice, u32) -> i32
            );
            let fan = u32::from(fan);
            let (mut count, mut mode, mut min, mut max, mut current) = (0, 0, 0, 0, 0);
            if number(device, &mut count) != 0
                || fan >= count
                || policy(device, fan, &mut mode) != 0
                || mode > 1
                || target(device, fan, &mut current) != 0
                || limit(device, &mut min, &mut max) != 0
            {
                return None;
            }
            let bounds = fan_bounds(
                min.try_into().ok()?,
                max.try_into().ok()?,
                current.try_into().ok()?,
            )?;
            if let Some(speed) = set {
                if !bounds.accepts(speed) || write(device, fan, speed.try_into().ok()?) != 0 {
                    return None;
                }
            }
            Some(FanStatus {
                // Broker protocol and plugin API accept fan indices 0 through 15.
                count: count.min(16) as u8,
                manual: mode == 1,
                bounds,
            })
        })
    }

    fn adl_fan(expected: &GpuDevice, fan: u8, set: Option<i32>) -> Option<FanStatus> {
        if fan != 0 {
            return None;
        }
        adl_device(expected, |lib, context, index| unsafe {
            let caps = proc!(
                lib,
                b"ADL2_Overdrive6_ThermalController_Caps\0",
                unsafe extern "C" fn(Adl, i32, *mut i32) -> i32
            );
            let write = proc!(
                lib,
                b"ADL2_Overdrive6_FanSpeed_Set\0",
                unsafe extern "C" fn(Adl, i32, *mut i32) -> i32
            );
            let _restore = proc!(
                lib,
                b"ADL2_Overdrive6_FanSpeed_Reset\0",
                unsafe extern "C" fn(Adl, i32) -> i32
            );
            let mut info = [0; 7];
            const PERCENT_CONTROL: i32 = 0x303;
            if caps(context, index, info.as_mut_ptr()) != 0
                || info[0] & PERCENT_CONTROL != PERCENT_CONTROL
            {
                return None;
            }
            let current = adl_fan_info(lib, context, index)?;
            if current.kind & 1 == 0 {
                return None;
            }
            let bounds = fan_bounds(info[1], info[2], current.percent)?;
            if let Some(speed) = set {
                let mut request = [1, speed, 0, 0];
                if !bounds.accepts(speed) || write(context, index, request.as_mut_ptr()) != 0 {
                    return None;
                }
            }
            Some(FanStatus {
                count: 1,
                manual: current.kind & 0x100 != 0,
                bounds,
            })
        })
    }

    fn fan_bounds(min: i32, max: i32, current: i32) -> Option<Bounds> {
        let bounds = Bounds {
            min: min.max(1),
            max: max.min(100),
            step: 1,
            current,
        };
        (min >= 0 && bounds.min <= bounds.max && (0..=200).contains(&current)).then_some(bounds)
    }

    fn fan_status(device: &GpuDevice, fan: u8, set: Option<i32>) -> Option<FanStatus> {
        match device.vendor {
            GpuVendor::Nvidia => nv_fan(device, fan, set),
            GpuVendor::Amd => adl_fan(device, fan, set),
            GpuVendor::Any => None,
        }
    }

    // The v3 inventory has one bounds field, representing fan zero. Writes
    // still re-read and validate the selected channel through fan_status.
    pub fn fan_inventory(device: &GpuDevice) -> Option<(u8, Bounds, bool)> {
        let status = fan_status(device, 0, None)?;
        Some((status.count, status.bounds, status.manual))
    }

    pub fn fan_read(
        device: &GpuDevice,
        fan: u8,
        control: GpuFanControl,
    ) -> Option<serde_json::Value> {
        let status = fan_status(device, fan, None)?;
        match control {
            GpuFanControl::FanMode => Some(serde_json::Value::from(i32::from(status.manual))),
            GpuFanControl::FanTargetPercent => serde_json::to_value(status.bounds).ok(),
        }
    }

    pub fn fan_manual(device: &GpuDevice, fan: u8) -> Option<bool> {
        match device.vendor {
            GpuVendor::Nvidia => nv_device(device, |lib, handle| unsafe {
                let read = proc!(
                    lib,
                    b"nvmlDeviceGetFanControlPolicy_v2\0",
                    unsafe extern "C" fn(NvDevice, u32, *mut u32) -> i32
                );
                let mut policy = 0;
                (read(handle, fan.into(), &mut policy) == 0 && policy <= 1).then_some(policy == 1)
            }),
            GpuVendor::Amd if fan == 0 => adl_device(device, |lib, context, index| {
                Some(adl_fan_info(lib, context, index)?.kind & 0x100 != 0)
            }),
            _ => None,
        }
    }

    pub fn cooling_available(device: &GpuDevice) -> bool {
        // Let the driver's own thermal curve take over at high temperature or loss of telemetry.
        read(device, GpuMetric::Temperature, 0)
            .is_some_and(|temperature| (1..85).contains(&temperature))
    }

    pub fn fan_write(device: &GpuDevice, fan: u8, speed: Option<i32>) -> Option<()> {
        if !cooling_available(device) {
            return None;
        }
        let speed = match speed {
            Some(speed) => speed,
            None => {
                let range = fan_status(device, fan, None)?.bounds;
                range.current.clamp(range.min, range.max)
            }
        };
        fan_status(device, fan, Some(speed))?;
        Some(())
    }

    pub fn fan_restore(device: &GpuDevice, fan: u8) -> bool {
        if fan_manual(device, fan) == Some(false) {
            return true;
        }
        let reset = match device.vendor {
            GpuVendor::Nvidia => nv_device(device, |lib, handle| unsafe {
                let reset = proc!(
                    lib,
                    b"nvmlDeviceSetDefaultFanSpeed_v2\0",
                    unsafe extern "C" fn(NvDevice, u32) -> i32
                );
                (reset(handle, fan.into()) == 0).then_some(())
            }),
            GpuVendor::Amd if fan == 0 => adl_device(device, |lib, context, index| unsafe {
                let reset = proc!(
                    lib,
                    b"ADL2_Overdrive6_FanSpeed_Reset\0",
                    unsafe extern "C" fn(Adl, i32) -> i32
                );
                (reset(context, index) == 0).then_some(())
            }),
            _ => None,
        };
        reset.is_some() && fan_manual(device, fan) == Some(false)
    }

    pub fn read(pci: &GpuDevice, metric: GpuMetric, fan: u8) -> Option<i32> {
        if !pci.valid() || fan > 15 {
            return None;
        }
        let value = match pci.vendor {
            GpuVendor::Nvidia => nv_sensor(pci, metric, fan),
            GpuVendor::Amd => adl_sensor(pci, metric, fan),
            GpuVendor::Any => None,
        }?;
        let range = match metric {
            GpuMetric::Temperature => 0..=125,
            GpuMetric::FanPercent => 0..=200,
            GpuMetric::FanRpm => 0..=30000,
            GpuMetric::PowerWatts => 0..=2000,
        };
        range.contains(&value).then_some(value)
    }

    pub fn power(control: Control, pci: &GpuDevice, target: Option<i32>) -> Option<Bounds> {
        if !pci.valid() || pci.vendor != control.vendor() {
            return None;
        }
        match control {
            Control::PowerLimitWatts => nvidia(pci, target),
            Control::PowerOffsetPercent => amd(pci, target),
        }
    }
}

#[cfg(windows)]
pub use native::{
    cooling_available, fan_inventory, fan_manual, fan_read, fan_restore, fan_write, inventory, power, read,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_pci_location_supports_multiple_segments() {
        assert_eq!(
            parse_pci_location("PCI bus 7, device 0, function 1"),
            Some(Pci {
                domain: 0,
                bus: 7,
                device: 0,
                function: 1
            })
        );
        assert_eq!(
            parse_pci_location("PCI segment 3 bus 7, device 0, function 1"),
            Some(Pci {
                domain: 3,
                bus: 7,
                device: 0,
                function: 1
            })
        );
        assert!(parse_pci_location("PCI segment 3 bus 7, device 32, function 1").is_none());
        assert!(parse_pci_location("PCI 7, 0").is_none());
    }

    #[test]
    fn watts_and_offset_are_different_units_and_zero_is_a_valid_offset() {
        let offset = Bounds {
            min: -20,
            max: 20,
            step: 5,
            current: 0,
        };
        assert!(offset.valid(Control::PowerOffsetPercent));
        assert!(!offset.valid(Control::PowerLimitWatts));
        assert!(offset.accepts(-5));
        assert!(!offset.accepts(-6));
        let watts = Bounds {
            min: 60,
            max: 110,
            step: 1,
            current: 100,
        };
        assert!(watts.valid(Control::PowerLimitWatts));
        assert!(!watts.valid(Control::PowerOffsetPercent));
    }
}
