//! The plugin's install() cleans up Tauri before ShellExecuteW and exits
//! immediately on acceptance. Leave shutdown to Runtime so failed launches
//! keep the current windows, automation, recordings and retry package intact.
use super::{cache_directory, issue, portable::safe_directory, Result};
use std::{fs, io::Write, path::Path};

fn stage(dir: &Path, bytes: &[u8], run: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if !bytes.starts_with(b"MZ") {
        return Err(issue("更新包不是 Windows 安装程序。"));
    }
    fs::create_dir_all(dir).map_err(|_| issue("无法创建更新目录。"))?;
    safe_directory(dir)?;
    let path = dir.join(format!("setup-{}.exe", uuid::Uuid::new_v4()));
    let mut file = fs::File::create_new(&path).map_err(|_| issue("无法创建安装文件。"))?;
    let saved = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = saved.map_err(|_| issue("无法写入安装文件，请检查可用空间。"))
        .and_then(|_| run(&path));
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

// ShellExecuteW returns a legacy SE_ERR_* code. Its value 32 means a
// missing DLL, whereas GetLastError uses 32 for a sharing violation.
#[cfg(any(windows, test))]
fn accepted(shell: isize, last_error: u32) -> Result<()> {
    match (shell, last_error) {
        (33.., _) => Ok(()),
        (_, 1223) => Err(issue("已取消安装授权。")),
        (26, _) | (_, 32) => Err(issue("更新文件被占用，请稍后重试。")),
        (5, _) | (_, 5) => Err(issue("安装授权被拒绝，请重试。")),
        (32, _) => Err(issue("安装程序缺少所需的系统组件。")),
        _ => Err(issue("更新安装未启动，请重试。")),
    }
}

pub(super) fn launch(update: &tauri_plugin_updater::Update, bytes: &[u8], restart: bool) -> Result<()> {
    update.verify(bytes).map_err(|_| issue("更新包签名校验失败，已阻止安装。"))?;
    if super::package_kind() != "installer" || !update.download_url.path().ends_with("-setup.exe") {
        return Err(issue("当前安装类型与更新包不匹配。"));
    }
    stage(&cache_directory()?, bytes, |path| {
        #[cfg(windows)]
        {
            use std::{os::windows::ffi::OsStrExt, ptr::null};
            use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOW};
            let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            // Keep NSIS quiet update/restart flags, never forward process arguments.
            let args = if restart { windows_sys::w!("/S /UPDATE /R") } else { windows_sys::w!("/S /UPDATE") };
            use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
            let (shell, last_error) = unsafe {
                SetLastError(0);
                let code = ShellExecuteW(std::ptr::null_mut(), windows_sys::w!("open"),
                    file.as_ptr(), args, null(), SW_SHOW) as isize;
                (code, GetLastError())
            };
            accepted(shell, last_error)
        }
        #[cfg(not(windows))]
        { let _ = (path, restart); Err(issue("当前平台不支持安装程序更新。")) }
    })
}

#[cfg(windows)]
pub(super) fn cleanup() {
    let Ok(dir) = cache_directory() else { return };
    if safe_directory(&dir).is_err() { return; }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|s| s.strip_prefix("setup-"))
            .and_then(|s| s.strip_suffix(".exe")) else { continue };
        if uuid::Uuid::parse_str(id).is_ok() && entry.file_type().is_ok_and(|t| t.is_file())
            && entry.metadata().ok().and_then(|m| m.modified().ok())
                .and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 86400) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[test]
fn handoff_requires_shell_acceptance_and_cleans_up_only_failed_attempts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap();
    assert!(stage(&path, b"PK", |_| panic!("wrong format")).is_err());
    for (shell, last_error, message) in [
        (0, 0, "未启动"), (5, 1223, "取消"), (5, 5, "拒绝"),
        (26, 0, "被占用"), (0, 32, "被占用"), (32, 0, "缺少"),
    ] {
        let error = stage(&path, b"MZfixture", |p| {
            assert_eq!(fs::read(p).unwrap(), b"MZfixture");
            accepted(shell, last_error)
        }).unwrap_err();
        assert!(error.message.contains(message));
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
    }
    stage(&path, b"MZfixture", |_| accepted(33, 1223)).unwrap();
    assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
}
