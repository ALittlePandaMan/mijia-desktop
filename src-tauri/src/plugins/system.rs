use super::{
    device::{offline, Transport},
    package::{Direction, Operation},
    AppError, Result,
};
pub(super) use mijia_plugin_contract::system::Identity;
use mijia_plugin_contract::system::{Channel, InlineRule, System, WmiClass};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeSet, time::Instant};
use tokio_util::sync::CancellationToken;

#[cfg(windows)]
mod session;
#[cfg(windows)]
use mijia_hardware_broker::{
    gpu,
    protocol::{Grant, Target},
};
#[cfg(not(windows))]
type Target = ();

pub(super) fn broker_targets(system: &System, identity: &Identity) -> Vec<Target> {
    #[cfg(windows)]
    {
        if !system.matches(identity) {
            return Vec::new();
        }
        system
            .channels
            .iter()
            .filter_map(|(id, channel)| {
                let rule = system.operations.get(id).filter(|r| r.matches(channel))?;
                if rule.uses_wmi_broker() && rule.valid() {
                    return Some(Target::Wmi {
                        channel: id.clone(),
                    });
                }
                if channel.operation != Operation::Write {
                    return None;
                }
                gpu_target(rule, identity)
            })
            .take(64)
            .collect()
    }
    #[cfg(not(windows))]
    {
        let _ = (system, identity);
        Vec::new()
    }
}

#[cfg(windows)]
fn gpu_target(rule: &InlineRule, identity: &Identity) -> Option<Target> {
    let device = rule.gpu_device(&identity.gpu_devices)?.clone();
    match rule {
        InlineRule::GpuPower { control, .. } => Some(Target::Power {
            device,
            control: *control,
        }),
        InlineRule::GpuFan { control, fan, .. } => Some(Target::Fan {
            device,
            fan: *fan,
            control: *control,
        }),
        _ => None,
    }
}

pub(super) async fn connect_broker(
    targets: Vec<Target>,
    digest: String,
    model: String,
    package: Vec<u8>,
    cancel: &CancellationToken,
) -> Result<Broker> {
    #[cfg(windows)]
    {
        Broker::connect(
            Grant {
                targets,
                digest,
                model,
            },
            package,
            cancel,
        )
        .await
    }
    #[cfg(not(windows))]
    {
        let _ = (targets, digest, model, package, cancel);
        Err(operating_system())
    }
}

#[cfg(windows)]
pub(super) use session::Broker;
#[cfg(not(windows))]
pub(super) type Broker = ();

pub(super) fn revoke(broker: Option<Broker>) {
    #[cfg(windows)]
    if let Some(broker) = broker {
        broker.revoke();
    }
    #[cfg(not(windows))]
    let _ = broker;
}

fn denied() -> AppError {
    AppError::new("pluginSystemDenied", "系统硬件操作超出声明范围。", false)
}

fn operating_system() -> AppError {
    AppError::new("pluginSystemUnavailable", "当前系统操作暂不可用。", false)
}

fn host_reading(control: &super::package::Control) -> bool {
    #[cfg(target_os = "macos")]
    {
        use mijia_plugin_contract::automation::{HostInfo::*, Metric::*};
        matches!(control.metric, Some(CpuUtilization | MemoryUtilization | GpuUtilization))
            || matches!(control.host_info, Some(CpuName | CpuSpecs | MotherboardName
                | MemorySummary | GpuSummary | OsVersion | BatterySummary))
    }
    #[cfg(not(target_os = "macos"))]
    control.is_host_reading()
}

#[cfg(target_os = "macos")]
pub(super) fn supports_monitoring(model: &super::package::Model) -> bool {
    model.controls.iter().any(host_reading)
}

#[derive(Serialize)]
pub(super) struct ControlAccess {
    read: BTreeSet<String>,
    write: BTreeSet<String>,
    authorize: BTreeSet<String>,
}

impl ControlAccess {
    pub(super) fn for_model(
        profile: &System,
        model: &super::package::Model,
        identity: &Identity,
    ) -> Self {
        let mut access = Self {
            read: model
                .controls
                .iter()
                .filter(|control| host_reading(control))
                .map(|control| control.id.clone())
                .collect(),
            write: BTreeSet::new(),
            authorize: BTreeSet::new(),
        };
        // Only read-only host observations are portable. Never advertise Windows
        // broker, display, WMI or GPU control channels for a matching Mac.
        if cfg!(target_os = "macos") {
            return access;
        }
        for (id, channel) in &profile.channels {
            let Some(rule) = profile
                .operations
                .get(id)
                .filter(|rule| rule.matches(channel) && rule.valid())
            else {
                continue;
            };
            if (rule.needs_gpu() && rule.gpu_device(&identity.gpu_devices).is_none())
                || (rule.uses_wmi_broker() && !profile.matches(identity))
            {
                continue;
            }
            if channel.operation == Operation::Write
                && (rule.broker_write() || matches!(rule, InlineRule::WmiMethod { .. }))
            {
                access.authorize.insert(channel.control.clone());
            }
            match channel.operation {
                Operation::Read => access.read.insert(channel.control.clone()),
                Operation::Write => access.write.insert(channel.control.clone()),
            };
        }
        access
    }
}

pub(super) struct Native(pub System, pub Option<Broker>, pub Identity);

impl Transport for Native {
    fn is_system(&self) -> bool {
        true
    }

    fn exchange(
        &mut self,
        _: Direction,
        _: u8,
        _: usize,
        _: &[u8],
        _: Instant,
        _: &CancellationToken,
    ) -> Result<Vec<u8>> {
        Err(denied())
    }

    fn system(
        &mut self,
        name: &str,
        binding: &Channel,
        value: &Value,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<Value> {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            return Err(offline());
        }
        let rule = self
            .0
            .operations
            .get(name)
            .filter(|rule| rule.matches(binding))
            .ok_or_else(denied)?;
        match rule {
            #[cfg(windows)]
            InlineRule::ReadGpu { metric, fan, .. } => {
                let adapter = rule
                    .gpu_device(&self.2.gpu_devices)
                    .ok_or_else(operating_system)?;
                gpu::read(adapter, *metric, *fan)
                    .map(Value::from)
                    .ok_or_else(operating_system)
            }
            #[cfg(windows)]
            InlineRule::GpuPower { .. } | InlineRule::GpuFan { .. } => {
                let target = gpu_target(rule, &self.2).ok_or_else(operating_system)?;
                match binding.operation {
                    Operation::Read => match &target {
                        Target::Power { device, control } => gpu::power(*control, device, None)
                            .and_then(|bounds| serde_json::to_value(bounds).ok())
                            .ok_or_else(operating_system),
                        Target::Fan {
                            device,
                            fan,
                            control,
                        } => gpu::fan_read(device, *fan, *control).ok_or_else(operating_system),
                        Target::Wmi { .. } => Err(denied()),
                    },
                    Operation::Write => {
                        let target_value = value
                            .as_i64()
                            .and_then(|n| i32::try_from(n).ok())
                            .ok_or_else(denied)?;
                        let broker = self.1.as_ref().ok_or_else(|| {
                            AppError::new(
                                "pluginHardwareAuthorization",
                                "需要重新授权硬件控制。",
                                false,
                            )
                        })?;
                        let handle = tokio::runtime::Handle::try_current()
                            .map_err(|_| operating_system())?;
                        handle.block_on(Box::pin(broker.set(
                            target,
                            Value::from(target_value),
                            deadline,
                            cancel,
                        )))?;
                        Ok(Value::Null)
                    }
                }
            }
            #[cfg(not(windows))]
            InlineRule::GpuPower { .. }
            | InlineRule::GpuFan { .. }
            | InlineRule::ReadGpu { .. } => Err(operating_system()),
            InlineRule::ReadDisplayRates => native::read_display(),
            InlineRule::SetDisplayRate { rates } => {
                let rate = value
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .filter(|rate| rates.contains(rate))
                    .ok_or_else(denied)?;
                native::set_display(rate)
            }
            InlineRule::ReadWmiInteger {
                namespace,
                class,
                property,
                filter: None,
            } => native::read_integer(namespace.name(), class, property)
                .map(Value::from)
                .ok_or_else(operating_system),
            #[cfg(windows)]
            InlineRule::ReadWmiInteger { filter: Some(_), .. } |
            InlineRule::WmiMethod { .. } => {
                if !self.0.matches(&self.2) || !rule.valid() {
                    return Err(operating_system());
                }
                if !mijia_hardware_broker::wmi::parameters_match(rule, value) {
                    return Err(denied());
                }
                if binding.operation == Operation::Read {
                    if let Some(broker) = self.1.as_ref() {
                        let runtime = tokio::runtime::Handle::try_current()
                            .map_err(|_| operating_system())?;
                        return runtime.block_on(Box::pin(broker.call(
                            Target::Wmi {
                                channel: name.to_owned(),
                            },
                            value.clone(),
                            deadline,
                            cancel,
                        )));
                    }
                    return mijia_hardware_broker::wmi::run(rule, value, deadline)
                        .ok_or_else(operating_system);
                }
                let broker = self.1.as_ref().ok_or_else(|| {
                    AppError::new(
                        "pluginHardwareAuthorization",
                        "需要重新授权硬件控制。",
                        false,
                    )
                })?;
                let runtime =
                    tokio::runtime::Handle::try_current().map_err(|_| operating_system())?;
                runtime.block_on(Box::pin(broker.set(
                    Target::Wmi {
                        channel: name.to_owned(),
                    },
                    value.clone(),
                    deadline,
                    cancel,
                )))?;
                Ok(Value::Null)
            }
            #[cfg(not(windows))]
            InlineRule::WmiMethod { .. } | InlineRule::ReadWmiInteger { filter: Some(_), .. } => Err(operating_system()),
            #[cfg(windows)]
            InlineRule::DeviceIoctl { .. } => {
                if !self.0.matches(&self.2) {
                    return Err(operating_system());
                }
                native::run_ioctl(rule, value, deadline)
            }
            #[cfg(not(windows))]
            InlineRule::DeviceIoctl { .. } => Err(operating_system()),
        }
    }
}

pub(super) fn identity(
    classes: BTreeSet<WmiClass>,
    cancel: &CancellationToken,
) -> Option<Identity> {
    native::identity(classes, cancel)
}

#[cfg(not(windows))]
mod native {
    use super::*;
    #[cfg(target_os = "macos")]
    pub(super) fn identity(_: BTreeSet<WmiClass>, cancel: &CancellationToken) -> Option<Identity> {
        if cancel.is_cancelled() { return None; }
        crate::plugins::telemetry::computer_identity()
    }
    #[cfg(not(target_os = "macos"))]
    pub(super) fn identity(_: BTreeSet<WmiClass>, _: &CancellationToken) -> Option<Identity> {
        None
    }
    pub(super) fn read_integer(_: &str, _: &str, _: &str) -> Option<i32> {
        None
    }
    pub(super) fn read_display() -> Result<Value> {
        Err(operating_system())
    }
    pub(super) fn set_display(_: i32) -> Result<Value> {
        Err(operating_system())
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplaySettingsW, CDS_TEST, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
        DM_DISPLAYFREQUENCY, ENUM_CURRENT_SETTINGS,
    };

    pub(super) fn identity(
        classes: BTreeSet<WmiClass>,
        cancel: &CancellationToken,
    ) -> Option<Identity> {
        let mut identity = crate::plugins::telemetry::computer_identity(classes, cancel)?;
        if !identity.gpu_vendors.is_empty() && !cancel.is_cancelled() {
            identity.gpu_devices = gpu::inventory();
        }
        (!cancel.is_cancelled()).then_some(identity)
    }

    pub(super) fn read_integer(namespace: &str, class: &str, property: &str) -> Option<i32> {
        crate::plugins::telemetry::wmi_integer(namespace, class, property)
    }

    fn display_mode(index: u32) -> Option<DEVMODEW> {
        let mut mode = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        (unsafe { EnumDisplaySettingsW(std::ptr::null(), index, &mut mode) } != 0).then_some(mode)
    }

    fn rates(current: &DEVMODEW) -> Vec<u32> {
        let mut rates = (0..512)
            .map_while(display_mode)
            .filter(|mode| {
                mode.dmPelsWidth == current.dmPelsWidth
                    && mode.dmPelsHeight == current.dmPelsHeight
                    && mode.dmBitsPerPel == current.dmBitsPerPel
                    && (24..=1000).contains(&mode.dmDisplayFrequency)
            })
            .map(|mode| mode.dmDisplayFrequency)
            .collect::<Vec<_>>();
        rates.sort_unstable();
        rates.dedup();
        rates
    }

    pub(super) fn read_display() -> Result<Value> {
        let mode = display_mode(ENUM_CURRENT_SETTINGS).ok_or_else(operating_system)?;
        Ok(serde_json::json!({"current":mode.dmDisplayFrequency,"rates":rates(&mode)}))
    }

    pub(super) fn set_display(rate: i32) -> Result<Value> {
        let mut mode = display_mode(ENUM_CURRENT_SETTINGS).ok_or_else(operating_system)?;
        let hz = rate as u32;
        if !rates(&mode).contains(&hz) {
            return Err(denied());
        }
        mode.dmFields = DM_DISPLAYFREQUENCY;
        mode.dmDisplayFrequency = hz;
        let set = |flags| unsafe {
            ChangeDisplaySettingsExW(
                std::ptr::null(),
                &mode,
                std::ptr::null_mut(),
                flags,
                std::ptr::null(),
            )
        };
        if set(CDS_TEST) != DISP_CHANGE_SUCCESSFUL || set(0) != DISP_CHANGE_SUCCESSFUL {
            return Err(operating_system());
        }
        Ok(Value::Null)
    }

    fn allowed_dos_device_target(device_name: &str) -> bool {
        use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
        let query: Vec<u16> = device_name.encode_utf16().chain([0]).collect();
        let mut target = vec![0u16; 2048];
        let len = unsafe { QueryDosDeviceW(query.as_ptr(), target.as_mut_ptr(), target.len() as u32) }
            as usize;
        if len == 0 || len >= target.len() {
            return false;
        }
        let end = target[..len].iter().position(|&ch| ch == 0).unwrap_or(len);
        let resolved = String::from_utf16_lossy(&target[..end]).to_ascii_lowercase();
        resolved.starts_with(r"\device\")
            && ![
                r"\device\harddisk",
                r"\device\volume",
                r"\device\cdrom",
                r"\device\floppy",
                r"\device\tape",
                r"\device\ramdisk",
                r"\device\mountpoint",
                r"\device\tcp",
                r"\device\udp",
                r"\device\rawip",
                r"\device\ip",
                r"\device\afd",
                r"\device\ndis",
                r"\device\namedpipe",
                r"\device\mailslot",
                r"\device\mup",
                r"\device\lanman",
            ]
            .iter()
            .any(|forbidden| resolved.starts_with(forbidden))
    }

    pub(super) fn run_ioctl(rule: &InlineRule, value: &Value, deadline: Instant) -> Result<Value> {
        use std::{
            os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
            ptr::{null, null_mut},
        };
        use windows_sys::Win32::{
            Foundation::{
                ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
            },
            Storage::FileSystem::{
                CreateFileW, GetFileType, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED,
                FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK, FILE_TYPE_PIPE, OPEN_EXISTING,
            },
            System::{
                Threading::CreateEventW,
                IO::{CancelIoEx, DeviceIoControl, GetOverlappedResultEx, OVERLAPPED},
            },
        };
        const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002d_1080;
        let InlineRule::DeviceIoctl {
            device_name,
            operation,
            code,
            input,
            output_bytes,
            write,
            read,
        } = rule
        else {
            return Err(denied());
        };
        if !rule.valid() {
            return Err(denied());
        }
        let payload = match (operation, write) {
            (Operation::Read, None) if value.is_null() => input.clone(),
            (Operation::Write, Some(spec)) => spec.encode_into(input, value).ok_or_else(denied)?,
            _ => return Err(denied()),
        };
        if !allowed_dos_device_target(device_name) {
            return Err(operating_system());
        }
        let path: Vec<u16> = format!(r"\\.\{device_name}")
            .encode_utf16()
            .chain([0])
            .collect();
        let access = if *operation == Operation::Read {
            GENERIC_READ
        } else {
            GENERIC_READ | GENERIC_WRITE
        };
        let raw = unsafe {
            CreateFileW(
                path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(operating_system());
        }
        let device = unsafe { OwnedHandle::from_raw_handle(raw) };
        let file_type = unsafe { GetFileType(device.as_raw_handle()) };
        if matches!(file_type, FILE_TYPE_DISK | FILE_TYPE_PIPE) {
            return Err(denied());
        }
        let mut storage_check = [0u8; 16];
        let mut storage_bytes = 0u32;
        if unsafe {
            DeviceIoControl(
                device.as_raw_handle(),
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                null(),
                0,
                storage_check.as_mut_ptr().cast(),
                storage_check.len() as u32,
                &mut storage_bytes,
                null_mut(),
            )
        } != 0
        {
            return Err(denied());
        }
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(operating_system());
        }
        let event = unsafe { OwnedHandle::from_raw_handle(event) };
        let mut overlapped = OVERLAPPED {
            hEvent: event.as_raw_handle(),
            ..Default::default()
        };
        let mut output = vec![0u8; *output_bytes];
        let mut returned = 0u32;
        let timeout = deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| remaining.as_millis() > 0)
            .ok_or_else(operating_system)?;
        let ok = unsafe {
            DeviceIoControl(
                device.as_raw_handle(),
                *code,
                if payload.is_empty() {
                    null()
                } else {
                    payload.as_ptr().cast()
                },
                payload.len() as u32,
                if output.is_empty() {
                    null_mut()
                } else {
                    output.as_mut_ptr().cast()
                },
                output.len() as u32,
                null_mut(),
                &mut overlapped,
            )
        };
        if ok == 0
            && std::io::Error::last_os_error().raw_os_error() != Some(ERROR_IO_PENDING as i32)
        {
            return Err(operating_system());
        }
        let done = unsafe {
            GetOverlappedResultEx(
                device.as_raw_handle(),
                &overlapped,
                &mut returned,
                timeout.as_millis().min(2500) as u32,
                0,
            )
        };
        if done == 0 {
            let _ = unsafe { CancelIoEx(device.as_raw_handle(), &overlapped) };
            let _ = unsafe {
                GetOverlappedResultEx(device.as_raw_handle(), &overlapped, &mut returned, 250, 0)
            };
            return Err(operating_system());
        }
        if *operation == Operation::Read {
            if (returned as usize) < output.len() {
                return Err(operating_system());
            }
            return read
                .as_ref()
                .and_then(|spec| spec.decode(&output[..returned as usize]))
                .ok_or_else(operating_system);
        }
        Ok(Value::Null)
    }
}
