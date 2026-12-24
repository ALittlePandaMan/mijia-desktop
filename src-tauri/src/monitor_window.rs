//! Native aspect-ratio tracking for the monitor wall and frameless camera views.
// Match --desktop-title-height in desktop-frame.css.
pub(crate) const TITLE_HEIGHT: f64 = 40.;
pub(crate) const MIN_WIDTH: f64 = 1080.;
pub(crate) const DETACHED_MIN_WIDTH: f64 = 640.;

pub(crate) fn logical_height(width: f64) -> f64 {
    TITLE_HEIGHT + (width * 9. / 16.).max(1.)
}

pub(crate) fn maximum_logical_width(work_width: f64, work_height: f64) -> f64 {
    work_width.min((work_height - TITLE_HEIGHT) * 16. / 9.).max(1.)
}

#[cfg(any(windows, test))]
pub(crate) fn title_height_pixels(scale: f64) -> i32 {
    (TITLE_HEIGHT * scale).round() as i32
}

#[cfg(any(windows, test))]
fn client_height(width: i32, title_height: i32) -> i32 {
    title_height + (f64::from(width) * 9. / 16.).round().max(1.) as i32
}

#[cfg(any(windows, test))]
fn track_width(label: &str, work_width: i32, work_height: i32, scale: f64) -> (i32, i32) {
    let content_height = work_height - title_height_pixels(scale);
    let maximum = work_width.min((f64::from(content_height) * 16. / 9.).floor() as i32).max(1);
    let logical = if crate::detached_monitor::DetachedMonitor::is_label(label) {
        DETACHED_MIN_WIDTH
    } else {
        MIN_WIDTH
    };
    let minimum = ((logical * scale).ceil() as i32).clamp(1, maximum);
    (minimum, maximum)
}

pub(crate) fn mini_limits(w: i32, h: i32, scale: f64, ratio: f64) -> (i32,i32) {
    let max = w.min((h as f64 * ratio).floor() as i32).max(1);
    let min = ((320f64.max(180. * ratio) * scale).ceil() as i32).clamp(1,max);
    (min,max)
}

#[cfg(windows)]
mod platform {
    use std::cell::Cell;
    use windows_sys::Win32::{
        Foundation::*,
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    };
    const KEY: &[u16] = &[
        77, 105, 106, 105, 97, 77, 111, 110, 105, 116, 111, 114, 65, 115, 112, 101, 99, 116, 0,
    ];
    struct Policy {
        mini: Cell<Option<f64>>,
        dragging: Cell<bool>,
        enabled: Cell<bool>,
        placement: Cell<WINDOWPLACEMENT>,
        previous: Cell<WNDPROC>,
        label: String,
    }
    unsafe fn scale(hwnd: HWND) -> f64 { f64::from(GetDpiForWindow(hwnd).max(96)) / 96. }

    unsafe fn monitor(rect: &RECT) -> Option<MONITORINFO> {
        let handle = MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        (!handle.is_null() && GetMonitorInfoW(handle, &mut info) != 0).then_some(info)
    }

    unsafe fn border(hwnd: HWND, rect: &RECT) -> (i32, i32) {
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        ((rect.right - rect.left - client.right).max(0), (rect.bottom - rect.top - client.bottom).max(0))
    }

    fn height(width:i32,title:i32,ratio:Option<f64>)->i32 {
        ratio.map_or_else(||super::client_height(width,title), |r| (width as f64 / r).round() as i32)
    }
    unsafe fn limits(label: &str, ratio:Option<f64>, hwnd: HWND, rect: &RECT, border: (i32, i32)) -> Option<(i32, i32)> {
        let work = monitor(rect)?.rcWork;
        if let Some(r) = ratio { return Some(super::mini_limits(work.right-work.left-border.0,work.bottom-work.top-border.1,scale(hwnd),r)); }
        Some(super::track_width(label, work.right - work.left - border.0, work.bottom - work.top - border.1, scale(hwnd)))
    }

    unsafe fn fit_window(label: &str, hwnd: HWND, entering: bool, ratio:Option<f64>) {
        if IsZoomed(hwnd) != 0 || IsIconic(hwnd) != 0 { return; }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect) == 0 { return; }
        let Some(info) = monitor(&rect) else { return };
        let screen = info.rcMonitor;
        if (rect.left, rect.top, rect.right, rect.bottom) == (screen.left, screen.top, screen.right, screen.bottom) { return; }
        let work = info.rcWork;
        let (border_w, border_h) = border(hwnd, &rect);
        let scale = scale(hwnd);
        let title_height = if ratio.is_some(){0}else{super::title_height_pixels(scale)};
        let Some((min,max)) = limits(label,ratio,hwnd,&rect,(border_w,border_h)) else { return };
        let current_width = rect.right - rect.left - border_w;
        let current_height = rect.bottom - rect.top - border_h;
        let width = if entering {
            current_width.min((f64::from(current_height - title_height) * ratio.unwrap_or(16. / 9.)).round() as i32)
        } else {
            current_width
        }.clamp(min, max);
        let height = height(width, title_height, ratio);
        if !entering && width == current_width && height == current_height && (ratio.is_none() || (rect.left>=work.left && rect.right<=work.right && rect.top>=work.top && rect.bottom<=work.bottom)) { return; }
        let (width, height) = (width + border_w, height + border_h);
        SetWindowPos(hwnd, std::ptr::null_mut(),
            rect.left.clamp(work.left, (work.right - width).max(work.left)),
            rect.top.clamp(work.top, (work.bottom - height).max(work.top)),
            width, height, SWP_NOZORDER | SWP_NOACTIVATE);
    }

    unsafe extern "system" fn hook(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        let data = GetPropW(hwnd, KEY.as_ptr());
        if data.is_null() {
            return DefWindowProcW(hwnd, msg, w, l);
        }
        let policy = &*(data as *const Policy);
        let previous = policy.previous.get();
        if msg == WM_NCDESTROY {
            RemovePropW(hwnd, KEY.as_ptr());
            let result = CallWindowProcW(previous, hwnd, msg, w, l);
            drop(Box::from_raw(data as *mut Policy));
            return result;
        }
        if !policy.enabled.get() {
            return CallWindowProcW(previous, hwnd, msg, w, l);
        }
        let ratio = policy.mini.get();
        if msg == WM_ENTERSIZEMOVE { policy.dragging.set(true); }
        if msg == WM_EXITSIZEMOVE { policy.dragging.set(false); }
        if matches!(msg, WM_DPICHANGED | WM_EXITSIZEMOVE | WM_DISPLAYCHANGE) {
            // A direct contact owns the placement across the DPI transition.
            let moving = crate::touch_window::active(&policy.label);
            let result = CallWindowProcW(previous, hwnd, msg, w, l);
            if !moving && IsWindow(hwnd) != 0 {
                fit_window(&policy.label, hwnd, false, ratio);
            }
            return result;
        }
        if msg == WM_GETMINMAXINFO && l != 0 {
            let result = CallWindowProcW(previous, hwnd, msg, w, l);
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect) != 0 {
                let (border_w, border_h) = border(hwnd, &rect);
                if let Some((min, max)) = limits(&policy.label, ratio, hwnd, &rect, (border_w, border_h)) {
                    let track = &mut *(l as *mut MINMAXINFO);
                    let title_height = if ratio.is_some(){0}else{super::title_height_pixels(scale(hwnd))};
                    track.ptMinTrackSize = POINT { x: min + border_w, y: height(min, title_height, ratio) + border_h };
                    track.ptMaxTrackSize = POINT { x: max + border_w, y: height(max, title_height, ratio) + border_h };
                }
            }
            return result;
        }
        if msg == WM_SIZING && l != 0 {
            let r = &mut *(l as *mut RECT);
            let mut outer = RECT::default();
            GetWindowRect(hwnd, &mut outer);
            let (border_w, border_h) = border(hwnd, &outer);
            let Some((min, max)) = limits(&policy.label, ratio, hwnd, r, (border_w, border_h)) else {
                return CallWindowProcW(previous, hwnd, msg, w, l);
            };
            let vertical = w as u32 == WMSZ_TOP || w as u32 == WMSZ_BOTTOM;
            let title_height = if ratio.is_some(){0}else{super::title_height_pixels(scale(hwnd))};
            let width = if vertical {
                (f64::from(r.bottom - r.top - border_h - title_height) * ratio.unwrap_or(16. / 9.)).round() as i32
            } else {
                r.right - r.left - border_w
            }.clamp(min, max);
            let height = height(width, title_height, ratio);
            if matches!(w as u32, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
                r.left = r.right - width - border_w;
            } else {
                r.right = r.left + width + border_w;
            }
            if matches!(w as u32, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
                r.top = r.bottom - height - border_h;
            } else {
                r.bottom = r.top + height + border_h;
            }
            return 1;
        }
        CallWindowProcW(previous, hwnd, msg, w, l)
    }
    pub(crate) unsafe fn finish_touch(hwnd: HWND) {
        let data = GetPropW(hwnd, KEY.as_ptr());
        if !data.is_null() {
            let policy = &*(data as *const Policy);
            if policy.enabled.get() {
                fit_window(&policy.label, hwnd, false, policy.mini.get());
            }
        }
    }
    pub fn apply(window: &tauri::WebviewWindow, enabled: bool, mini: Option<f64>) -> Result<(), String> {
        unsafe {
            let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as HWND;
            let mut data = GetPropW(hwnd, KEY.as_ptr());
            if data.is_null() {
                let state = Box::new(Policy {
                    enabled: Cell::new(false), mini: Cell::new(None), dragging: Cell::new(false),
                    placement: Cell::new(std::mem::zeroed()),
                    previous: Cell::new(None),
                    label: window.label().to_owned(),
                });
                data = Box::into_raw(state) as *mut std::ffi::c_void;
                if SetPropW(hwnd, KEY.as_ptr(), data) == 0 {
                    drop(Box::from_raw(data as *mut Policy));
                    return Err("window property".into());
                }
                let previous = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, hook as *const () as isize);
                if previous == 0 {
                    RemovePropW(hwnd, KEY.as_ptr());
                    drop(Box::from_raw(data as *mut Policy));
                    return Err("window hook".into());
                }
                (&*(data as *const Policy))
                    .previous
                    .set(Some(std::mem::transmute::<
                        isize,
                        unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
                    >(previous)));
            }
            let policy = &*(data as *const Policy);
            if mini.is_some() {
                policy.mini.set(mini);
                policy.enabled.set(enabled);
                if enabled && !policy.dragging.get() && !crate::touch_window::active(window.label()) && !window.is_fullscreen().unwrap_or(false) {
                    fit_window(&policy.label, hwnd,false,mini);
                }
                return Ok(());
            }
            if policy.enabled.get() == enabled {
                return Ok(());
            }
            if enabled {
                let mut placement = policy.placement.get();
                placement.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
                if GetWindowPlacement(hwnd, &mut placement) == 0 {
                    return Err("window placement".into());
                }
                policy.placement.set(placement);
                window
                    .set_min_size(None::<tauri::LogicalSize<f64>>)
                    .map_err(|e| e.to_string())?;
                policy.enabled.set(true);
                if !window.is_fullscreen().unwrap_or(false) {
                    fit_window(&policy.label, hwnd, true, None);
                }
            } else {
                policy.enabled.set(false);
                let _ = window.set_fullscreen(false);
                window
                    .set_min_size(Some(tauri::LogicalSize::new(480., 420.)))
                    .map_err(|e| e.to_string())?;
                SetWindowPlacement(hwnd, &policy.placement.get());
            }
            Ok(())
        }
    }
}
// Tauri provides portable enter/leave geometry. Wayland may control window placement.
#[cfg(not(windows))]
mod platform {
    use std::sync::Mutex;
    use tauri::{PhysicalPosition, PhysicalSize};
    use super::{logical_height, maximum_logical_width, MIN_WIDTH, TITLE_HEIGHT};
    struct Saved {
        position: Option<PhysicalPosition<i32>>,
        size: PhysicalSize<u32>,
        maximized: bool,
        fullscreen: bool,
    }
    static SAVED: Mutex<Option<Saved>> = Mutex::new(None);
    pub fn apply(window: &tauri::WebviewWindow, enabled: bool) -> Result<(), String> {
        // The detached window already owns its builder limits and must not overwrite main's saved bounds.
        if crate::detached_monitor::DetachedMonitor::is_label(window.label()) { return Ok(()); }
        let mut saved = SAVED.lock().map_err(|_| "window state".to_string())?;
        if enabled {
            if saved.is_some() {
                return Ok(());
            }
            let state = Saved {
                position: window.outer_position().ok(),
                size: window.inner_size().map_err(|e| e.to_string())?,
                maximized: window.is_maximized().map_err(|e| e.to_string())?,
                fullscreen: window.is_fullscreen().map_err(|e| e.to_string())?,
            };
            let minimum_width = window.current_monitor().ok().flatten().map_or(MIN_WIDTH, |monitor| {
                let work = monitor.work_area().size;
                let scale = monitor.scale_factor();
                MIN_WIDTH.min(maximum_logical_width(f64::from(work.width) / scale, f64::from(work.height) / scale))
            });
            window
                .set_min_size(Some(tauri::LogicalSize::new(minimum_width, logical_height(minimum_width))))
                .map_err(|e| e.to_string())?;
            if !state.maximized && !state.fullscreen {
                let scale = window.scale_factor().map_err(|e| e.to_string())?;
                let title_height = (TITLE_HEIGHT * scale).round();
                let width = (state.size.width as f64)
                    .min((state.size.height as f64 - title_height) * 16. / 9.)
                    .max(minimum_width * scale)
                    .round() as u32;
                window
                    .set_size(PhysicalSize::new(
                        width,
                        ((width as f64 * 9. / 16.).round() + title_height) as u32,
                    ))
                    .map_err(|e| e.to_string())?;
            }
            *saved = Some(state);
        } else if let Some(state) = saved.take() {
            window.set_fullscreen(false).map_err(|e| e.to_string())?;
            window
                .set_min_size(Some(tauri::LogicalSize::new(480., 420.)))
                .map_err(|e| e.to_string())?;
            if state.maximized {
                window.maximize().map_err(|e| e.to_string())?;
            } else {
                window.unmaximize().map_err(|e| e.to_string())?;
                window.set_size(state.size).map_err(|e| e.to_string())?;
                // Some Wayland compositors reject client positioning; size still restores.
                if let Some(position) = state.position {
                    let _ = window.set_position(position);
                }
            }
            if state.fullscreen {
                window.set_fullscreen(true).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}
#[cfg(windows)]
pub(crate) use platform::finish_touch;

pub async fn set(window: &tauri::WebviewWindow, enabled: bool) -> Result<(), String> {
    constrain(window, enabled, None).await
}

pub async fn constrain(window: &tauri::WebviewWindow, enabled:bool, mini:Option<f64>) -> Result<(),String> {
    let (send, receive) = tokio::sync::oneshot::channel();
    let w = window.clone();
    window
        .run_on_main_thread(move || {
            #[cfg(windows)]
            let result = platform::apply(&w, enabled, mini);
            #[cfg(not(windows))]
            let result = if mini.is_none() { platform::apply(&w,enabled) } else { Ok(()) };
            let _ = send.send(result);
        })
        .map_err(|e| e.to_string())?;
    receive.await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    #[test]
    fn monitor_track_fits_compact_high_dpi_work_area() {
        assert_eq!(super::track_width("monitor-1", 1920, 1040, 1.), (640, 1777));
        assert_eq!(super::track_width("monitor-2", 1920, 1040, 1.5), (960, 1742));
        assert_eq!(super::track_width("main", 1366, 688, 2.), (1080, 1080));
        assert_eq!(super::track_width("main", 1920, 1040, 1.5), (1620, 1742));
        assert_eq!(super::track_width("main", 1440, 900, 1.25), (1350, 1440));
        assert_eq!(super::track_width("main", 1920, 1040, 1.), (1080, 1777));
        assert_eq!(super::client_height(1680, super::title_height_pixels(1.5)), 1005);
    }
}
