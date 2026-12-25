//! Direct input stays captured by WebView2. Windows' caption drag loop only
//! follows the mouse and can eat the last pointer-up of a touch gesture.
use crate::{
    app_runtime::Runtime,
    camera_mini,
    error::{AppError, Result},
};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow};

#[derive(serde::Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Start,
    Move,
    End,
    Cancel,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Contact {
    phase: Phase,
    id: u32,
    seq: u32,
    // Screen coordinates are independent of the moving WebView's origin.
    x: f64,
    y: f64,
    client_x: f64,
    client_y: f64,
    scale: f64,
}

impl Contact {
    fn valid(self) -> bool {
        self.id != 0
            && (0.25..=10.).contains(&self.scale)
            && [self.x, self.y, self.client_x, self.client_y]
                .iter()
                .all(|v| v.abs() <= 1_000_000.)
    }
}

#[derive(Clone, Copy)]
struct Drag {
    contact: Contact,
    origin: (i32, i32),
    scale: f64,
    updated: Instant,
}

impl Drag {
    fn accepts(&self, point: Contact) -> bool {
        self.contact.id == point.id && point.seq > self.contact.seq
    }

    // Rebase to the current physical position on a monitor change. Absolute
    // screen coordinates in CSS pixels can have different origins across DPIs.
    fn position(&mut self, p: Contact, origin: (i32, i32), scale: f64) -> (i32, i32) {
        if scale != self.scale || p.scale != self.contact.scale {
            self.origin = origin;
            self.scale = scale;
            self.contact.x = p.x - (p.client_x - self.contact.client_x);
            self.contact.y = p.y - (p.client_y - self.contact.client_y);
            self.contact.scale = p.scale;
        }
        self.contact.seq = p.seq;
        self.updated = Instant::now();
        (
            self.origin
                .0
                .saturating_add(((p.x - self.contact.x) * self.scale).round() as i32),
            self.origin
                .1
                .saturating_add(((p.y - self.contact.y) * self.scale).round() as i32),
        )
    }
}

static MOVES: LazyLock<Mutex<HashMap<String, Drag>>> = LazyLock::new(Default::default);

pub(crate) fn active(label: &str) -> bool {
    MOVES
        .lock()
        .unwrap()
        .get(label)
        .is_some_and(|d| d.updated.elapsed() < Duration::from_secs(15))
}
pub(crate) fn forget(label: &str) {
    MOVES.lock().unwrap().remove(label);
}

#[cfg(windows)]
fn apply(window: &WebviewWindow, point: Contact) -> Result<bool> {
    use windows_sys::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    };
    let label = window.label();
    let rt = window.state::<Runtime>();
    if rt.is_exiting()
        || !(label == "main"
            || camera_mini::movable(label)
            || rt
                .detached_monitor
                .viewer(label)
                .is_ok_and(|view| view.movable()))
        || window.is_fullscreen().unwrap_or(true)
        || window.is_minimized().unwrap_or(true)
    {
        forget(label);
        return Err(AppError::stale());
    }
    let hwnd = window.hwnd().map_err(|_| AppError::stale())?.0 as HWND;
    // This entire function runs on the GUI thread. No lock may span SetWindowPos,
    // which dispatches synchronous move and DPI notifications to the application.
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r) == 0 {
            return Err(AppError::stale());
        }
        let dpi = || f64::from(GetDpiForWindow(hwnd).max(96)) / 96.;
        if point.phase == Phase::Start {
            let mut start = point;
            if IsZoomed(hwnd) != 0 {
                let fraction =
                    (point.client_x * dpi() / f64::from((r.right - r.left).max(1))).clamp(0., 1.);
                let anchor = (
                    r.left + (point.client_x * dpi()).round() as i32,
                    r.top + (point.client_y * dpi()).round() as i32,
                );
                ShowWindow(hwnd, SW_RESTORE);
                if GetWindowRect(hwnd, &mut r) == 0 {
                    return Err(AppError::stale());
                }
                start.client_x = fraction * f64::from(r.right - r.left) / dpi();
                r.left = anchor.0 - (start.client_x * dpi()).round() as i32;
                r.top = anchor.1 - (start.client_y * dpi()).round() as i32;
            }
            MOVES.lock().unwrap().insert(
                label.to_owned(),
                Drag {
                    contact: start,
                    origin: (r.left, r.top),
                    scale: dpi(),
                    updated: Instant::now(),
                },
            );
            return Ok(false);
        }
        let finish = matches!(point.phase, Phase::End | Phase::Cancel);
        let mut drag = MOVES
            .lock()
            .unwrap()
            .get(label)
            .copied()
            .filter(|d| d.accepts(point))
            .ok_or_else(AppError::stale)?;
        let (mut x, mut y) = if point.phase == Phase::Cancel {
            (r.left, r.top)
        } else {
            drag.position(point, (r.left, r.top), dpi())
        };
        let width = r.right - r.left;
        let height = r.bottom - r.top;
        let target = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(
            MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST),
            &mut info,
        ) != 0
        {
            let w = info.rcWork;
            // Keep the grip reachable, but allow crossing a monitor seam while moving.
            let visible = (48. * dpi()).round() as i32;
            x = x.clamp(
                w.left - width + visible,
                (w.right - visible).max(w.left - width + visible),
            );
            y = y.clamp(
                w.top - height + visible,
                (w.bottom - visible).max(w.top - height + visible),
            );
            if finish && !camera_mini::is_mini(label) {
                y = y.max(w.top);
            }
        }
        MOVES.lock().unwrap().insert(label.to_owned(), drag);
        if (x, y) != (r.left, r.top)
            && SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            ) == 0
        {
            forget(label);
            return Err(AppError::stale());
        }
        if finish {
            forget(label);
            crate::monitor_window::finish_touch(hwnd);
        }
        Ok(finish && camera_mini::is_mini(label))
    }
}

#[tauri::command]
pub(crate) async fn touch_window_move(window: WebviewWindow, point: Contact) -> Result<()> {
    if !point.valid() {
        return Err(AppError::stale());
    }
    #[cfg(windows)]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let w = window.clone();
        window
            .run_on_main_thread(move || {
                let _ = tx.send(apply(&w, point));
            })
            .map_err(|_| AppError::stale())?;
        if rx.await.map_err(|_| AppError::stale())?? {
            camera_mini::moved(&window);
        }
    }
    #[cfg(not(windows))]
    if point.phase == Phase::Start {
        window.start_dragging().map_err(|_| AppError::stale())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn start() -> Contact {
        Contact {
            phase: Phase::Start,
            id: 1,
            seq: 0,
            x: 300.,
            y: 200.,
            client_x: 90.,
            client_y: 30.,
            scale: 1.,
        }
    }
    #[test]
    fn drag_uses_one_anchor_even_as_origin_moves() {
        for scale in [1., 1.25, 1.5, 2.] {
            let mut drag = Drag {
                contact: Contact { scale, ..start() },
                origin: (-1200, 100),
                scale,
                updated: Instant::now(),
            };
            for i in [1, 5, 2, 0] {
                let d = f64::from(i * 20);
                let p = Contact {
                    phase: Phase::Move,
                    x: 300. + d,
                    y: 200. - d,
                    scale,
                    ..start()
                };
                assert_eq!(
                    drag.position(p, (-936, 182), scale),
                    (-1200 + (scale * d) as i32, 100 - (scale * d) as i32)
                );
            }
        }
    }
    #[test]
    fn transition_rebases_and_rejects_stale_moves() {
        let mut d = Drag {
            contact: start(),
            origin: (0, 0),
            scale: 1.,
            updated: Instant::now(),
        };
        let next = Contact {
            phase: Phase::Move,
            x: -1020.,
            y: 600.,
            scale: 1.5,
            seq: 1,
            ..start()
        };
        assert!(d.accepts(next));
        assert_eq!(d.position(next, (-62, 130), 1.5), (-62, 130));
        assert!(!d.accepts(next));
        assert!(!d.accepts(Contact {
            id: 2,
            seq: 2,
            ..next
        }));
        assert_eq!(
            d.position(
                Contact {
                    x: -1000.,
                    seq: 2,
                    ..next
                },
                (-62, 130),
                1.5
            ),
            (-32, 130)
        );
        assert!(!Contact {
            x: f64::NAN,
            ..next
        }
        .valid());
        assert!(!Contact { scale: 0., ..next }.valid());
    }
}
