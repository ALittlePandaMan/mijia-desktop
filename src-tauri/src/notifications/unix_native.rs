//! macOS and Linux native notification delivery.
//!
//! Keeps notification text out of shell/AppleScript source code by passing
//! title and body strictly as argv items to OS notification facilities.
use super::settings::Selection;
use std::{
    collections::HashMap,
    io,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub trait Platform {
    fn register(&self, background: bool, enabled: bool) -> io::Result<()>;
    fn send(&self, payload: &str) -> io::Result<()>;
}

pub struct Unix;

#[derive(serde::Serialize, serde::Deserialize)]
struct Payload {
    title: String,
    body: String,
}

#[derive(Default)]
pub struct Tokens(HashMap<String, (Instant, Selection)>);

impl Tokens {
    pub fn take(&mut self, id: &str) -> Option<Selection> {
        let now = Instant::now();
        self.0
            .retain(|_, (at, _)| now.duration_since(*at) < Duration::from_secs(7 * 86400));
        self.0.remove(id).map(|(_, s)| s)
    }

    pub fn prepare(
        &mut self,
        selection: &Selection,
        name: &str,
        message: &str,
        private: bool,
    ) -> (String, String) {
        let now = Instant::now();
        self.0
            .retain(|_, (at, _)| now.duration_since(*at) < Duration::from_secs(7 * 86400));
        if self.0.len() >= 1024 {
            if let Some(oldest) = self
                .0
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
            {
                self.0.remove(&oldest);
            }
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let payload = if private {
            Payload {
                title: "米家 Desktop".into(),
                body: "收到一条设备通知".into(),
            }
        } else {
            Payload {
                title: name.into(),
                body: message.into(),
            }
        };
        let encoded = serde_json::to_string(&payload).unwrap_or_default();
        self.0.insert(id.clone(), (now, selection.clone()));
        (id, encoded)
    }
}

pub fn token(_uri: &str) -> Option<String> {
    None
}

impl Platform for Unix {
    fn register(&self, _background: bool, _enabled: bool) -> io::Result<()> {
        Ok(())
    }

    fn send(&self, encoded: &str) -> io::Result<()> {
        let payload: Payload =
            serde_json::from_str(encoded).map_err(|_| io::Error::other("notification payload"))?;
        send_native(&payload.title, &payload.body)
    }
}

#[cfg(target_os = "macos")]
fn send_native(title: &str, body: &str) -> io::Result<()> {
    let status = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
            "--",
            title,
            body,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("macos notification failed"))
    }
}

#[cfg(target_os = "linux")]
fn send_native(title: &str, body: &str) -> io::Result<()> {
    match Command::new("notify-send")
        .args(["--app-name=米家Desktop", "--", title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(status) if status.success() => return Ok(()),
        Ok(_) => return Err(io::Error::other("notify-send failed")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }

    let status = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.Notifications",
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
            "org.freedesktop.Notifications.Notify",
            "米家Desktop",
            "0",
            "",
            title,
            body,
            "[]",
            "{}",
            "5000",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("linux notification failed"))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn send_native(_title: &str, _body: &str) -> io::Result<()> {
    Err(io::Error::other("unsupported notification platform"))
}
