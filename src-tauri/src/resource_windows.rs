//! Conservative, bounded occlusion inspection. Hooks only signal the worker.
use super::*;
use std::sync::{OnceLock, Weak};
use windows::{
    core::BOOL,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
};
static WATCH: OnceLock<Weak<Resources>> = OnceLock::new();
static THREAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(true);
static WATCH_READY: AtomicBool = AtomicBool::new(false);
pub fn set_watch_active(active: bool) {
    ACTIVE.store(active, Ordering::Release);
}
pub fn watch_ready() -> bool {
    WATCH_READY.load(Ordering::Acquire)
}
struct Window {
    hwnd: isize,
    opaque: Option<PixelRect>,
}
pub struct Scene {
    windows: Vec<Window>,
    locked: bool,
    valid: bool,
}
fn is_shell_backdrop(h: HWND) -> bool {
    const WORKER_W: &[u16] = &[b'W' as u16, b'o' as u16, b'r' as u16, b'k' as u16, b'e' as u16, b'r' as u16, b'W' as u16];
    const PROGMAN: &[u16] = &[b'P' as u16, b'r' as u16, b'o' as u16, b'g' as u16, b'm' as u16, b'a' as u16, b'n' as u16];
    const DEF_VIEW: &[u16] = &[b'S' as u16, b'H' as u16, b'E' as u16, b'L' as u16, b'L' as u16, b'D' as u16, b'L' as u16, b'L' as u16, b'_' as u16, b'D' as u16, b'e' as u16, b'f' as u16, b'V' as u16, b'i' as u16, b'e' as u16, b'w' as u16];
    const TRAY: &[u16] = &[b'S' as u16, b'h' as u16, b'e' as u16, b'l' as u16, b'l' as u16, b'_' as u16, b'T' as u16, b'r' as u16, b'a' as u16, b'y' as u16, b'W' as u16, b'n' as u16, b'd' as u16];
    const SECONDARY_TRAY: &[u16] = &[b'S' as u16, b'h' as u16, b'e' as u16, b'l' as u16, b'l' as u16, b'_' as u16, b'S' as u16, b'e' as u16, b'c' as u16, b'o' as u16, b'n' as u16, b'd' as u16, b'a' as u16, b'r' as u16, b'y' as u16, b'T' as u16, b'r' as u16, b'a' as u16, b'y' as u16, b'W' as u16, b'n' as u16, b'd' as u16];
    let mut b = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut b) };
    if n <= 0 {
        return false;
    }
    matches!(
        &b[..n as usize],
        WORKER_W | PROGMAN | DEF_VIEW | TRAY | SECONDARY_TRAY
    )
}
fn rectangle(r: RECT) -> PixelRect {
    PixelRect {
        x: r.left as f64,
        y: r.top as f64,
        width: (r.right - r.left) as f64,
        height: (r.bottom - r.top) as f64,
    }
}
fn bounds(h: HWND) -> Option<PixelRect> {
    let mut r = RECT::default();
    unsafe {
        GetWindowRect(h, &mut r).ok()?;
    }
    Some(rectangle(r))
}
impl Scene {
    pub fn unknown() -> Self {
        Self {
            windows: vec![],
            locked: false,
            valid: false,
        }
    }
    pub fn capture() -> Self {
        Self::capture_for(&[])
    }
    pub fn target(window: &WebviewWindow) -> Option<PixelRect> {
        window.hwnd().ok().and_then(bounds)
    }
    pub fn capture_for(targets: &[PixelRect]) -> Self {
        struct Capture<'a> {
            windows: Vec<Window>,
            targets: &'a [PixelRect],
        }
        unsafe extern "system" fn visit(h: HWND, p: LPARAM) -> BOOL {
            let capture = &mut *(p.0 as *mut Capture<'_>);
            let list = &mut capture.windows;
            if list.len() >= 512 {
                return BOOL(0);
            };
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                return BOOL(1);
            };
            // Preserve Z order and the main HWND marker, but avoid DWM/region
            // work for windows that cannot cover any application content.
            let rect = bounds(h);
            if !capture.targets.is_empty()
                && rect.is_none_or(|r| !capture.targets.iter().any(|t| r.intersection(t).is_some()))
            {
                list.push(Window {
                    hwnd: h.0 as isize,
                    opaque: None,
                });
                return BOOL(1);
            }
            if is_shell_backdrop(h) {
                return BOOL(1);
            };
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4).is_ok()
                && cloaked != 0
            {
                return BOOL(1);
            };
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let region = CreateRectRgn(0, 0, 0, 0);
            let region_valid = !region.0.is_null();
            let custom = GetWindowRgn(h, region);
            let _ = DeleteObject(region.into());
            let opaque = if ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize == 0
                && region_valid
                && custom == GDI_REGION_TYPE(0)
            {
                rect.map(|r| PixelRect {
                    x: r.x + 2.,
                    y: r.y + 2.,
                    width: (r.width - 4.).max(0.),
                    height: (r.height - 4.).max(0.),
                })
            } else {
                None
            };
            list.push(Window {
                hwnd: h.0 as isize,
                opaque,
            });
            BOOL(1)
        }
        let mut capture = Capture {
            windows: vec![],
            targets,
        };
        let valid =
            unsafe { EnumWindows(Some(visit), LPARAM(&mut capture as *mut _ as isize)).is_ok() };
        Self {
            windows: capture.windows,
            locked: !crate::app_runtime::desktop_unlocked(),
            valid,
        }
    }
    pub(super) fn locked(&self) -> bool {
        self.locked
    }

    // WorkerW children are below all normal top-level windows. Collect the
    // occluders once per display instead of querying the HWND for each card.
    pub(super) fn widget_visibility(
        &self,
        rects: &[(String, PixelRect)],
        dragging: bool,
        hovered: Option<&str>,
        window: &WebviewWindow,
    ) -> (bool, Vec<String>) {
        let shown = window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false);
        self.widget_regions(rects, dragging, hovered, shown)
    }

    fn widget_regions(
        &self,
        rects: &[(String, PixelRect)],
        dragging: bool,
        hovered: Option<&str>,
        shown: bool,
    ) -> (bool, Vec<String>) {
        if self.locked || !shown {
            return (false, vec![]);
        }
        let covers: Vec<_> = self.windows.iter().filter_map(|w| w.opaque).collect();
        // A gesture needs a surface for the mirror and grid hints, but does
        // not establish that unrelated cameras on this display are exposed.
        let mut ids: Vec<_> = rects.iter()
            .filter(|(id, rect)| hovered == Some(id.as_str()) || !self.valid
                || crate::resource_policy::exposed(*rect, &covers))
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort_unstable();
        (dragging || hovered.is_some() || !ids.is_empty(), ids)
    }

    pub fn visible(&self, window: &WebviewWindow) -> bool {
        if self.locked {
            return false;
        };
        if !window.is_visible().unwrap_or(true) || window.is_minimized().unwrap_or(false) {
            return false;
        };
        if !self.valid {
            return true;
        };
        let Ok(h) = window.hwnd() else { return true };
        let own = h.0 as isize;
        let covers: Vec<_> = self
            .windows
            .iter()
            .take_while(|w| w.hwnd != own)
            .filter_map(|w| w.opaque)
            .collect();
        if !self.windows.iter().any(|w| w.hwnd == own) {
            return true;
        }
        bounds(h).is_none_or(|r| crate::resource_policy::exposed(r, &covers))
    }
    pub fn diagnostics(&self, window: &WebviewWindow) -> serde_json::Value {
        let own = window.hwnd().ok().map(|h| h.0 as isize);
        let covers = self
            .windows
            .iter()
            .take_while(|w| Some(w.hwnd) != own)
            .filter(|w| w.opaque.is_some())
            .count();
        serde_json::json!({"valid":self.valid,"locked":self.locked,"ownFound":self.windows.iter().any(|w|Some(w.hwnd)==own),"opaqueRegionCountAbove":covers})
    }
}
unsafe extern "system" fn event(
    _: HWINEVENTHOOK,
    kind: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != 0 || child != 0 {
        return;
    };
    if !ACTIVE.load(Ordering::Acquire) && kind != EVENT_SYSTEM_DESKTOPSWITCH {
        if hwnd.0.is_null() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != std::process::id() {
            return;
        }
    }
    if let Some(w) = WATCH.get().and_then(Weak::upgrade) {
        w.changed.notify_one();
    }
}
pub fn events(resources: Weak<Resources>) {
    let _ = WATCH.set(resources);
    std::thread::Builder::new()
        .name("resource-events".into())
        .spawn(|| unsafe {
            let Some(resources) = WATCH.get().and_then(Weak::upgrade) else {
                return;
            };
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            THREAD.store(
                windows_sys::Win32::System::Threading::GetCurrentThreadId(),
                Ordering::Release,
            );
            if resources.stopped.load(Ordering::Acquire) {
                THREAD.store(0, Ordering::Release);
                return;
            }
            let hooks = [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
                (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
                (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
                (EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH),
            ]
            .map(|(a, b)| SetWinEventHook(a, b, None, Some(event), 0, 0, WINEVENT_OUTOFCONTEXT));
            WATCH_READY.store(hooks.iter().all(|hook| !hook.is_invalid()), Ordering::Release);
            resources.wake_hint();
            drop(resources);
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            for h in hooks {
                if !h.is_invalid() {
                    let _ = UnhookWinEvent(h);
                }
            }
            WATCH_READY.store(false, Ordering::Release);
            THREAD.store(0, Ordering::Release);
            if let Some(resources) = WATCH.get().and_then(Weak::upgrade) {
                resources.wake_hint();
            }
        })
        .ok();
}
pub fn stop() {
    let id = THREAD.load(Ordering::Acquire);
    if id != 0 {
        unsafe {
            let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workerw_coverage_is_per_card_and_lock_overrides_input() {
        let rect = |x| PixelRect { x, y: 0., width: 120., height: 96. };
        let cards = [("a".into(), rect(-120.)), ("b".into(), rect(0.))];
        let mut scene = Scene { valid: true, locked: false, windows: vec![] };
        let cover = |x| Window { hwnd: 1, opaque: Some(rect(x)) };
        scene.windows.push(cover(-120.));
        assert_eq!(scene.widget_regions(&cards, false, None, true), (true, vec!["b".into()]));
        scene.windows.push(cover(0.));
        assert_eq!(scene.widget_regions(&cards, false, None, true), (false, vec![]));
        assert_eq!(scene.widget_regions(&cards, false, Some("a"), true).1, ["a"]);
        assert_eq!(scene.widget_regions(&cards, true, None, true), (true, vec![]));
        scene.locked = true;
        assert_eq!(scene.widget_regions(&cards, true, Some("a"), true), (false, vec![]));
        scene.locked = false;
        scene.windows.clear();
        assert_eq!(scene.widget_regions(&cards, false, None, true).1, ["a", "b"]);
        assert_eq!(scene.widget_regions(&cards, false, None, false), (false, vec![]));
    }
}
