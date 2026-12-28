//! L1 user-mode display refresh rate & DDC/CI brightness/input-source primitives
//! (ADR-05: always executes directly inside the main user-mode process — zero UAC, zero Session 0).
use crate::error::{AppError, Result};
use crate::plugin_v3::transports::{
    DisplayBrightnessInfo, DisplayInputSourceInfo, DisplayMonitorInfo,
};
use serde_json::Value;

fn operating_system() -> AppError {
    AppError::new("pluginSystemUnavailable", "当前系统不支持显示器控制。", false)
}

#[cfg(windows)]
fn denied(msg: &str) -> AppError {
    AppError::new("pluginSystemDenied", msg, false)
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

pub fn list_monitors() -> Result<Vec<DisplayMonitorInfo>> {
    #[cfg(windows)]
    {
        native::list_monitors()
    }
    #[cfg(not(windows))]
    {
        Err(operating_system())
    }
}

pub fn get_brightness(monitor_id: &str) -> Result<DisplayBrightnessInfo> {
    #[cfg(windows)]
    {
        native::get_brightness(monitor_id)
    }
    #[cfg(not(windows))]
    {
        let _ = monitor_id;
        Err(operating_system())
    }
}

pub fn set_brightness(monitor_id: &str, value: u32) -> Result<()> {
    #[cfg(windows)]
    {
        native::set_brightness(monitor_id, value)
    }
    #[cfg(not(windows))]
    {
        let _ = (monitor_id, value);
        Err(operating_system())
    }
}

pub fn get_input_source(monitor_id: &str) -> Result<DisplayInputSourceInfo> {
    #[cfg(windows)]
    {
        native::get_input_source(monitor_id)
    }
    #[cfg(not(windows))]
    {
        let _ = monitor_id;
        Err(operating_system())
    }
}

pub fn set_input_source(monitor_id: &str, code: u32) -> Result<()> {
    #[cfg(windows)]
    {
        native::set_input_source(monitor_id, code)
    }
    #[cfg(not(windows))]
    {
        let _ = (monitor_id, code);
        Err(operating_system())
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::ptr;
    use windows::Win32::{
        Devices::Display::{
            DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
            GetPhysicalMonitorsFromHMONITOR, GetVCPFeatureAndVCPFeatureReply, SetMonitorBrightness,
            SetVCPFeature, MC_VCP_CODE_TYPE, PHYSICAL_MONITOR,
        },
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW},
    };
    use windows_sys::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplaySettingsW, CDS_TEST, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
        DM_DISPLAYFREQUENCY, ENUM_CURRENT_SETTINGS,
    };

    const VCP_INPUT_SOURCE: u8 = 0x60;
    const MONITORINFOF_PRIMARY_FLAG: u32 = 1;

    fn display_mode(index: u32) -> Option<DEVMODEW> {
        let mut mode = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        (unsafe { EnumDisplaySettingsW(ptr::null(), index, &mut mode) } != 0).then_some(mode)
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
        let hz = u32::try_from(rate).map_err(|_| denied("目标显示器刷新率不在支持列表中。"))?;
        if !rates(&mode).contains(&hz) {
            return Err(denied("目标显示器刷新率不在支持列表中。"));
        }
        mode.dmFields = DM_DISPLAYFREQUENCY;
        mode.dmDisplayFrequency = hz;
        let set = |flags| unsafe {
            ChangeDisplaySettingsExW(ptr::null(), &mode, ptr::null_mut(), flags, ptr::null())
        };
        if set(CDS_TEST) != DISP_CHANGE_SUCCESSFUL || set(0) != DISP_CHANGE_SUCCESSFUL {
            return Err(operating_system());
        }
        Ok(Value::Null)
    }

    struct PhysicalMonitors(Vec<PHYSICAL_MONITOR>);

    impl PhysicalMonitors {
        fn open(hmon: HMONITOR) -> Option<Self> {
            let mut count = 0u32;
            if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) }.is_err()
                || count == 0
                || count > 16
            {
                return None;
            }
            let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
            if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, &mut list) }.is_err() {
                return None;
            }
            Some(Self(list))
        }
    }

    impl Drop for PhysicalMonitors {
        fn drop(&mut self) {
            if !self.0.is_empty() {
                let _ = unsafe { DestroyPhysicalMonitors(&self.0) };
            }
        }
    }

    struct EnumeratedMonitor {
        hmon: HMONITOR,
        id: String,
        primary: bool,
    }

    fn enumerate_hmonitors() -> Vec<EnumeratedMonitor> {
        unsafe extern "system" fn callback(
            hmon: HMONITOR,
            _hdc: HDC,
            _rect: *mut RECT,
            data: LPARAM,
        ) -> windows::core::BOOL {
            let out = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
            out.push(hmon);
            windows::core::BOOL(1)
        }
        let mut raw = Vec::<HMONITOR>::new();
        let _ = unsafe {
            EnumDisplayMonitors(
                None,
                None,
                Some(callback),
                LPARAM((&mut raw as *mut Vec<HMONITOR>) as isize),
            )
        };
        raw.into_iter()
            .enumerate()
            .map(|(idx, hmon)| {
                let mut info = MONITORINFOEXW::default();
                info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
                let ok = unsafe {
                    GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut MONITORINFO).as_bool()
                };
                let (id, primary) = if ok {
                    let end = info
                        .szDevice
                        .iter()
                        .position(|c| *c == 0)
                        .unwrap_or(info.szDevice.len());
                    let dev = String::from_utf16_lossy(&info.szDevice[..end]);
                    let clean: String = dev
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                        .collect();
                    let id = if clean.is_empty() {
                        format!("display-{}", idx + 1)
                    } else {
                        format!("display-{}", clean.to_ascii_lowercase())
                    };
                    (id, (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0)
                } else {
                    (format!("display-{}", idx + 1), idx == 0)
                };
                EnumeratedMonitor { hmon, id, primary }
            })
            .collect()
    }

    fn monitor_desc(pm: &PHYSICAL_MONITOR, fallback: &str) -> String {
        let desc = pm.szPhysicalMonitorDescription;
        let end = desc.iter().position(|c| *c == 0).unwrap_or(desc.len());
        let text = String::from_utf16_lossy(&desc[..end]).trim().to_owned();
        if text.is_empty() {
            fallback.to_owned()
        } else {
            text
        }
    }

    fn read_pm_brightness(pm: &PHYSICAL_MONITOR) -> Option<DisplayBrightnessInfo> {
        let (mut min, mut current, mut max) = (0u32, 0u32, 0u32);
        let ok = unsafe { GetMonitorBrightness(pm.hPhysicalMonitor, &mut min, &mut current, &mut max) };
        (ok != 0 && max >= min && current >= min && current <= max).then_some(DisplayBrightnessInfo {
            current,
            min,
            max,
        })
    }

    fn read_pm_input_source(pm: &PHYSICAL_MONITOR) -> Option<DisplayInputSourceInfo> {
        let mut code_type = MC_VCP_CODE_TYPE::default();
        let (mut current, mut max) = (0u32, 0u32);
        let ok = unsafe {
            GetVCPFeatureAndVCPFeatureReply(
                pm.hPhysicalMonitor,
                VCP_INPUT_SOURCE,
                Some(&mut code_type),
                &mut current,
                Some(&mut max),
            )
        };
        (ok != 0).then_some(DisplayInputSourceInfo {
            current: current & 0xFF,
            supported: vec![0x0F, 0x10, 0x11, 0x12, 0x1B],
        })
    }

    fn find_monitor(monitor_id: &str) -> Result<(EnumeratedMonitor, PhysicalMonitors)> {
        let list = enumerate_hmonitors();
        let target = list
            .into_iter()
            .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
            .ok_or_else(|| AppError::invalid("未找到指定的物理显示器。"))?;
        let pms = PhysicalMonitors::open(target.hmon)
            .ok_or_else(|| denied("目标显示器未响应 DDC/CI 通道。"))?;
        Ok((target, pms))
    }

    pub(super) fn list_monitors() -> Result<Vec<DisplayMonitorInfo>> {
        let mut out = Vec::new();
        for mon in enumerate_hmonitors() {
            if let Some(pms) = PhysicalMonitors::open(mon.hmon) {
                if let Some(first) = pms.0.first() {
                    let brightness = read_pm_brightness(first);
                    let input_source = read_pm_input_source(first);
                    out.push(DisplayMonitorInfo {
                        id: mon.id.clone(),
                        name: monitor_desc(first, &mon.id),
                        primary: mon.primary,
                        supports_brightness: brightness.is_some(),
                        brightness,
                        input_source,
                    });
                    continue;
                }
            }
            out.push(DisplayMonitorInfo {
                id: mon.id.clone(),
                name: mon.id,
                primary: mon.primary,
                supports_brightness: false,
                brightness: None,
                input_source: None,
            });
        }
        Ok(out)
    }

    pub(super) fn get_brightness(monitor_id: &str) -> Result<DisplayBrightnessInfo> {
        let (_mon, pms) = find_monitor(monitor_id)?;
        let first = pms
            .0
            .first()
            .ok_or_else(|| denied("目标显示器不支持 DDC/CI 亮度读取。"))?;
        read_pm_brightness(first).ok_or_else(|| denied("目标显示器不支持 DDC/CI 亮度读取。"))
    }

    pub(super) fn set_brightness(monitor_id: &str, value: u32) -> Result<()> {
        let (_mon, pms) = find_monitor(monitor_id)?;
        let first = pms
            .0
            .first()
            .ok_or_else(|| denied("目标显示器不支持 DDC/CI 亮度调节。"))?;
        let bounds =
            read_pm_brightness(first).ok_or_else(|| denied("无法读取目标显示器亮度范围。"))?;
        if value < bounds.min || value > bounds.max {
            return Err(denied("目标亮度值超出显示器允许范围。"));
        }
        let ok = unsafe { SetMonitorBrightness(first.hPhysicalMonitor, value) };
        if ok == 0 {
            return Err(operating_system());
        }
        Ok(())
    }

    pub(super) fn get_input_source(monitor_id: &str) -> Result<DisplayInputSourceInfo> {
        let (_mon, pms) = find_monitor(monitor_id)?;
        let first = pms
            .0
            .first()
            .ok_or_else(|| denied("目标显示器不支持 DDC/CI 输入源查询。"))?;
        read_pm_input_source(first).ok_or_else(|| denied("目标显示器不支持 DDC/CI 输入源查询。"))
    }

    pub(super) fn set_input_source(monitor_id: &str, code: u32) -> Result<()> {
        if code > 0xFF {
            return Err(denied("无效的 DDC/CI 输入源编码。"));
        }
        let (_mon, pms) = find_monitor(monitor_id)?;
        let first = pms
            .0
            .first()
            .ok_or_else(|| denied("目标显示器不支持 DDC/CI 输入源切换。"))?;
        let ok = unsafe { SetVCPFeature(first.hPhysicalMonitor, VCP_INPUT_SOURCE, code) };
        if ok == 0 {
            return Err(operating_system());
        }
        Ok(())
    }
}
