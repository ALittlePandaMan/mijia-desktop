//! Per-job, two-way Windows handshake. The helper cannot install after a
//! cancelled handoff, even if it finishes validation just as the timer fires.
use super::{issue, Result};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    process::Command,
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{
        CreateEventW, OpenEventW, OpenProcess, SetEvent, WaitForMultipleObjects,
        WaitForSingleObject, EVENT_MODIFY_STATE, PROCESS_SYNCHRONIZE, SYNCHRONIZATION_SYNCHRONIZE,
    },
};

fn owned(raw: HANDLE) -> Result<OwnedHandle> {
    if raw.is_null() {
        return Err(issue("无法建立更新助手连接。"));
    }
    // Only newly acquired kernel handles are passed here.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn event(folder: &Path, role: &str, create: bool) -> Result<OwnedHandle> {
    let id = folder
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .ok_or_else(|| issue("更新任务目录无效。"))?;
    let name: Vec<u16> = format!("Local\\MijiaDesktop-{id}-{role}\0")
        .encode_utf16()
        .collect();
    if create {
        let raw = unsafe { CreateEventW(null(), 1, 0, name.as_ptr()) };
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let handle = owned(raw)?;
        if exists {
            return Err(issue("更新任务已存在。"));
        }
        Ok(handle)
    } else {
        owned(unsafe {
            OpenEventW(
                EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
                0,
                name.as_ptr(),
            )
        })
    }
}

fn signal(event: &OwnedHandle) -> Result<()> {
    if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
        return Err(issue("更新助手确认失败。"));
    }
    Ok(())
}

pub(super) fn launch(command: &mut Command, folder: &Path) -> Result<()> {
    let ready = event(folder, "ready", true)?;
    let commit = event(folder, "commit", true)?;
    let mut child = command.spawn().map_err(super::storage)?;
    let result = authorize(child.as_raw_handle(), &ready, &commit, 30_000);
    if result.is_err() {
        // No commit was issued, so this helper cannot be replacing files.
        let _ = child.kill();
        unsafe { WaitForSingleObject(child.as_raw_handle(), 2_000) };
    }
    result
}

fn authorize(child: HANDLE, ready: &OwnedHandle, commit: &OwnedHandle, timeout: u32) -> Result<()> {
    // A terminated child wins if both handles are signalled.
    let handles = [child, ready.as_raw_handle()];
    let status = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout) };
    if status != WAIT_OBJECT_0 + 1 {
        return Err(issue("更新助手未能就绪，请重试。"));
    }
    signal(commit)
}

pub(super) struct Parent(OwnedHandle);

impl Parent {
    pub(super) fn accept(folder: &Path, pid: u32) -> Result<Self> {
        // Pin the live process identity before acknowledging the package.
        let parent = owned(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) })?;
        let ready = event(folder, "ready", false)?;
        let commit = event(folder, "commit", false)?;
        if unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) } != WAIT_TIMEOUT {
            return Err(issue("原程序已退出，已取消交接。"));
        }
        signal(&ready)?;
        if unsafe { WaitForSingleObject(commit.as_raw_handle(), 45_000) } != WAIT_OBJECT_0 {
            return Err(issue("原程序未确认更新，已取消交接。"));
        }
        Ok(Self(parent))
    }

    pub(super) fn wait(self) -> Result<()> {
        if unsafe { WaitForSingleObject(self.0.as_raw_handle(), 120_000) } != WAIT_OBJECT_0 {
            return Err(issue("无法确认原程序已退出，未替换文件。"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn an_executable_that_starts_but_exits_before_ready_does_not_authorize_shutdown() {
        let folder = PathBuf::from(uuid::Uuid::new_v4().to_string());
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.arg("--help").stdout(std::process::Stdio::null());
        assert!(launch(&mut child, &folder).is_err());
        assert!(event(&folder, "commit", false).is_err());
    }

    #[test]
    fn exit_timeout_and_late_ready_never_authorize_replacement() {
        let folder = PathBuf::from(uuid::Uuid::new_v4().to_string());
        let ready = event(&folder, "ready", true).unwrap();
        let commit = event(&folder, "commit", true).unwrap();
        let exit = event(&folder, "exit", true).unwrap();
        assert!(event(&folder, "ready", true).is_err());
        assert!(authorize(exit.as_raw_handle(), &ready, &commit, 0).is_err());
        signal(&ready).unwrap();
        signal(&exit).unwrap();
        assert!(authorize(exit.as_raw_handle(), &ready, &commit, 0).is_err());
        assert_eq!(
            unsafe { WaitForSingleObject(commit.as_raw_handle(), 0) },
            WAIT_TIMEOUT
        );
    }

    #[test]
    fn helper_must_hold_a_live_parent_and_receive_explicit_commit() {
        let folder = PathBuf::from(uuid::Uuid::new_v4().to_string());
        let ready = event(&folder, "ready", true).unwrap();
        let commit = event(&folder, "commit", true).unwrap();
        let exit = event(&folder, "exit", true).unwrap();
        assert!(Parent::accept(&folder, 0).is_err());
        assert!(authorize(exit.as_raw_handle(), &ready, &commit, 0).is_err());
        let helper = std::thread::spawn(move || Parent::accept(&folder, std::process::id()));
        authorize(exit.as_raw_handle(), &ready, &commit, 5_000).unwrap();
        let parent = helper.join().unwrap().unwrap();
        assert_eq!(
            unsafe { WaitForSingleObject(parent.0.as_raw_handle(), 0) },
            WAIT_TIMEOUT
        );
    }
}
