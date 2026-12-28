//! L1 user-mode display refresh rate read/write primitive (ADR-05: always in main process).
use crate::error::{AppError, Result};
use serde_json::Value;

fn operating_system() -> AppError {
    AppError::new("pluginSystemUnavailable", "当前系统不支持显示器刷新率控制。", false)
}

#[cfg(windows)]
fn denied() -> AppError {
    AppError::new("pluginSystemDenied", "目标显示器刷新率不在支持列表中。", false)
}

pub fn read_display_rates() -> Result<Value> {
    #[cfg(windows)]
    {
        native::read_display()
    }
    #[cfg(not(windows))]
    {
        Err(operating_system())
    }
}

pub fn set_display_rate(rate: i32) -> Result<Value> {
    #[cfg(windows)]
    {
        native::set_display(rate)
    }
    #[cfg(not(windows))]
    {
        let _ = rate;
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
        Ok(serde_json::json!({
            "current": mode.dmDisplayFrequency,
            "rates": rates(&mode),
        }))
    }

    pub(super) fn set_display(rate: i32) -> Result<Value> {
        let mut mode = display_mode(ENUM_CURRENT_SETTINGS).ok_or_else(operating_system)?;
        let hz = u32::try_from(rate).map_err(|_| denied())?;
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
}
