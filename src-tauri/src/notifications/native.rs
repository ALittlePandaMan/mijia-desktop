//! Windows-only surfaces. All system mutations stay behind Platform.
use super::settings::Selection;
use mijia_hardware_broker::peer::wide;
use std::{
    collections::HashMap,
    io,
    path::Path,
    ptr::{null, null_mut},
    sync::atomic::{AtomicIsize, Ordering},
    time::{Duration, Instant},
};
use windows::{
    core::HSTRING,
    Data::Xml::Dom::XmlDocument,
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    UI::Notifications::{ToastNotification, ToastNotificationManager},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Registry::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub trait Platform {
    fn register(&self, background: bool, enabled: bool) -> io::Result<()>;
    fn send(&self, xml: &str) -> io::Result<()>;
}
pub struct Windows;

// windows-rs caches agile activation factories across sends. Keep the MTA
// alive on the worker's entry thread even when Tokio retires a blocking thread.
// Each sending thread also needs its own balanced WinRT initialization.
pub(super) struct Apartment(std::marker::PhantomData<*mut ()>);
impl Apartment {
    pub(super) fn enter() -> io::Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map_err(|_| io::Error::other("notification runtime"))?;
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

fn with_toast(
    xml: &str,
    send: impl FnOnce(&ToastNotification) -> windows::core::Result<()>,
) -> io::Result<()> {
    let _thread = Apartment::enter()?;
    let notify = || -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        send(&toast)
    };
    notify().map_err(|_| io::Error::other("notification"))
}

#[test]
fn toast_factories_survive_replacing_the_sending_thread() {
    let _worker = Apartment::enter().unwrap();
    for _ in 0..8 {
        std::thread::spawn(|| {
            let xml = r#"<toast><visual><binding template="ToastGeneric"><text>Offline</text></binding></visual></toast>"#;
            // Exercise the real factory cache without creating a notifier or showing a banner.
            with_toast(xml, |_| Ok(())).unwrap();
        })
        .join()
        .unwrap();
    }
}

fn identity() -> (&'static str, &'static str) {
    if cfg!(debug_assertions) {
        ("io.mijiadesktop.client.Debug", "mijia-notice-debug")
    } else if crate::app_update::package_kind() == "installer" {
        ("io.mijiadesktop.client", "mijia-notice")
    } else {
        ("io.mijiadesktop.client.Portable", "mijia-notice-portable")
    }
}
fn registry(key: &str, name: &str, value: Option<&str>) -> io::Result<()> {
    let kind = if name == "IconUri" {
        REG_EXPAND_SZ
    } else {
        REG_SZ
    };
    unsafe {
        let key = wide(key);
        let name = wide(name);
        let status = if let Some(value) = value {
            let data = wide(value);
            let mut handle = null_mut();
            let e = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut handle,
                null_mut(),
            );
            if e != 0 {
                return Err(io::Error::from_raw_os_error(e as i32));
            }
            let code = RegSetValueExW(
                handle,
                name.as_ptr(),
                0,
                kind,
                data.as_ptr().cast(),
                (2 * data.len()) as u32,
            );
            RegCloseKey(handle);
            code
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr())
        };
        if status == 0 || value.is_none() && status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    }
}
// The notification header is resolved by the shell from the AUMID. IconUri
// needs an image file that remains available after the executable exits.
fn register_icon(
    dir: &Path,
    mut write: impl FnMut(&str, &str, Option<&str>) -> io::Result<()>,
) -> io::Result<()> {
    const PNG: &[u8] = include_bytes!("../../icons/128x128.png");
    let id = identity().0;
    let icon = dir.join(format!("notification-{id}.png"));
    let current = std::fs::symlink_metadata(&icon)
        .is_ok_and(|m| m.is_file() && m.len() == PNG.len() as u64)
        && std::fs::read(&icon).is_ok_and(|bytes| bytes == PNG);
    if !current {
        crate::app_settings::atomic_write(&icon, PNG)
            .map_err(|_| io::Error::other("notification icon"))?;
    }
    let path = format!(r"Software\Classes\AppUserModelId\{id}");
    let image = icon.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    write(&path, "DisplayName", Some("米家 Desktop"))?;
    write(&path, "IconUri", Some(image))?;
    write(&path, "IconBackgroundColor", Some("transparent"))
}

pub(super) fn refresh_icon() -> io::Result<()> {
    let dir = crate::app_settings::directory().map_err(|_| io::ErrorKind::NotFound)?;
    register_icon(&dir, registry)
}

pub(super) fn register_with(
    exe: &str,
    background: bool,
    enabled: bool,
    dir: &Path,
    mut registry: impl FnMut(&str, &str, Option<&str>) -> io::Result<()>,
) -> io::Result<()> {
    let (_, scheme) = identity();
    if enabled {
        register_icon(dir, &mut registry)?;
        let protocol = format!(r"Software\Classes\{scheme}");
        registry(&protocol, "", Some("URL:米家 Desktop"))?;
        registry(&protocol, "URL Protocol", Some(""))?;
        registry(
            &format!(r"{protocol}\shell\open\command"),
            "",
            Some(&format!("\"{exe}\" --notification-activation \"%1\"")),
        )?;
    }
    let cmd = format!("\"{exe}\" --notification-worker");
    registry(
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        "MiJiaDesktopNotifications",
        (background && enabled).then_some(cmd.as_str()),
    )
}
impl Platform for Windows {
    fn register(&self, background: bool, enabled: bool) -> io::Result<()> {
        let exe = std::env::current_exe()?;
        register_with(
            exe.to_str().ok_or(io::ErrorKind::InvalidInput)?,
            background,
            enabled,
            &crate::app_settings::directory().map_err(|_| io::ErrorKind::NotFound)?,
            registry,
        )
    }
    fn send(&self, xml: &str) -> io::Result<()> {
        with_toast(xml, |toast| {
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(identity().0))?
                .Show(toast)
        })
    }
}
pub fn token(arg: &str) -> Option<String> {
    let text = arg.strip_prefix(&format!("{}://open/", identity().1))?;
    (text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_owned())
}
#[derive(Default)]
pub struct Tokens(HashMap<String, (Instant, Selection)>);
impl Tokens {
    pub fn take(&mut self, id: &str) -> Option<Selection> {
        self.consume_at(id, Instant::now())
    }
    pub(super) fn consume_at(&mut self, id: &str, now: Instant) -> Option<Selection> {
        self.0
            .remove(id)
            .filter(|(t, _)| now.saturating_duration_since(*t) < Duration::from_secs(3600))
            .map(|(_, s)| s)
    }
    pub fn prepare(
        &mut self,
        selection: &Selection,
        name: &str,
        message: &str,
        private: bool,
    ) -> (String, String) {
        self.0
            .retain(|_, (t, _)| t.elapsed() < Duration::from_secs(3600));
        if self.0.len() >= 512 {
            if let Some(k) = self
                .0
                .iter()
                .min_by_key(|(_, v)| v.0)
                .map(|(k, _)| k.clone())
            {
                self.0.remove(&k);
            }
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let escape = |s: &str| {
            s.chars()
                .filter(|c| !c.is_control())
                .take(96)
                .collect::<String>()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let content = if private {
            "<text>收到一条设备通知</text>".to_owned()
        } else {
            format!(
                "<text>{}</text><text>{}</text>",
                escape(name),
                escape(message)
            )
        };
        let xml = format!(
            r#"<toast activationType="protocol" launch="{}://open/{id}"><visual><binding template="ToastGeneric">{content}</binding></visual></toast>"#,
            identity().1
        );
        self.0
            .insert(id.clone(), (Instant::now(), selection.clone()));
        (id, xml)
    }
}

const TRAY: u32 = WM_APP + 33;
const VISIBLE: u32 = WM_APP + 34;
static WINDOW: AtomicIsize = AtomicIsize::new(0);
pub fn visible(on: bool) {
    let window = WINDOW.load(Ordering::Acquire) as HWND;
    if !window.is_null() {
        unsafe {
            SendMessageTimeoutW(
                window,
                VISIBLE,
                on as usize,
                0,
                SMTO_ABORTIFHUNG,
                1000,
                null_mut(),
            );
        }
    }
}
unsafe fn icon(hwnd: HWND, on: bool) {
    let mut data = NOTIFYICONDATAW::default();
    data.cbSize = std::mem::size_of_val(&data) as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = TRAY;
    data.hIcon = LoadIconW(GetModuleHandleW(null()), 32512usize as _);
    if data.hIcon.is_null() {
        data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION)
    }
    let tip = wide("米家 Desktop");
    data.szTip[..tip.len()].copy_from_slice(&tip);
    Shell_NotifyIconW(if on { NIM_ADD } else { NIM_DELETE }, &data);
}
pub(super) fn closing(msg: u32, w: WPARAM) -> bool {
    msg == WM_CLOSE || msg == WM_ENDSESSION && w != 0
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        VISIBLE => icon(hwnd, w != 0),
        WM_QUERYENDSESSION => return 1,
        _ if closing(msg, w) => {
            DestroyWindow(hwnd);
        }
        WM_DESTROY => {
            icon(hwnd, false);
            PostQuitMessage(0)
        }
        TRAY => {
            let id = match l as u32 {
                WM_LBUTTONUP => 1,
                WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    for (i, label) in ["打开软件", "通知设置", "退出并停止通知"]
                        .iter()
                        .enumerate()
                    {
                        AppendMenuW(menu, MF_STRING, i + 1, wide(label).as_ptr());
                    }
                    let mut p = POINT::default();
                    GetCursorPos(&mut p);
                    SetForegroundWindow(hwnd);
                    let action = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        p.x,
                        p.y,
                        0,
                        hwnd,
                        null(),
                    );
                    DestroyMenu(menu);
                    action
                }
                _ => 0,
            };
            if id == 3 {
                let _ = super::coordinator::pause();
                DestroyWindow(hwnd);
            } else if id == 1 || id == 2 {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe)
                        .arg(if id == 2 {
                            "--notification-settings"
                        } else {
                            "--notification-open"
                        })
                        .spawn();
                }
            }
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}
pub fn window(cancel: tokio_util::sync::CancellationToken) -> io::Result<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let name = wide("MijiaNotificationsWorker");
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return;
        }
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            name.as_ptr(),
            name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return;
        }
        WINDOW.store(window as isize, Ordering::Release);
        let _ = tx.send(());
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        WINDOW.store(0, Ordering::Release);
        cancel.cancel()
    });
    rx.recv_timeout(Duration::from_secs(3))
        .map_err(|_| io::Error::other("worker"))
}
