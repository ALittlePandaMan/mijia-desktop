//! Windows system suspend/resume power-epoch signals shared by telemetry and Phase 3A Watchdog.
use std::sync::LazyLock;
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub epoch: u64,
    pub suspended: bool,
    pub since: i64,
}

static POWER: LazyLock<watch::Sender<PowerState>> =
    LazyLock::new(|| watch::channel(PowerState::default()).0);

pub fn power_state() -> PowerState {
    *POWER.borrow()
}

#[allow(dead_code)]
pub fn power_epoch() -> u64 {
    power_state().epoch
}

#[cfg(windows)]
pub struct PowerSignals(usize);

#[cfg(windows)]
impl PowerSignals {
    pub fn register() -> Option<Self> {
        use std::{ffi::c_void, ptr::null_mut};
        use windows_sys::Win32::{
            System::Power::{
                PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
            },
            UI::WindowsAndMessaging::{
                DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND,
                PBT_APMSUSPEND,
            },
        };
        unsafe extern "system" fn transition(
            _: *const c_void,
            event: u32,
            _: *const c_void,
        ) -> u32 {
            let suspended = match event {
                PBT_APMSUSPEND => true,
                PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => false,
                _ => return 0,
            };
            POWER.send_if_modified(|power| {
                if power.suspended == suspended {
                    return false;
                }
                *power = PowerState {
                    epoch: power.epoch.wrapping_add(1),
                    suspended,
                    since: chrono::Utc::now().timestamp_millis(),
                };
                true
            });
            0
        }
        let mut callback = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(transition),
            Context: null_mut(),
        };
        let mut handle = null_mut();
        (unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                (&mut callback as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast(),
                &mut handle,
            )
        } == 0)
            .then_some(Self(handle as usize))
    }
}

#[cfg(windows)]
impl Drop for PowerSignals {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::Power::PowerUnregisterSuspendResumeNotification(
                self.0 as _,
            );
        }
    }
}
