//! Verified macOS `.app.tar.gz` bundle replacement.
//!
//! Uses `tauri-plugin-updater`'s atomic APFS bundle swap (with AppleScript
//! elevation fallback when `/Applications` requires admin privileges), while
//! rejecting read-only / AppTranslocation launches with a clear message.
use super::{issue, Result};
#[cfg(any(target_os = "macos", test))]
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

#[cfg(any(target_os = "macos", test))]
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

#[cfg(any(target_os = "macos", test))]
pub(super) fn bundle_root(executable: &Path) -> Option<PathBuf> {
    let macos_dir = executable.parent()?;
    let contents_dir = macos_dir.parent()?;
    let root = contents_dir.parent()?;
    (macos_dir.file_name() == Some(OsStr::new("MacOS"))
        && contents_dir.file_name() == Some(OsStr::new("Contents"))
        && root.extension() == Some(OsStr::new("app")))
    .then(|| root.to_path_buf())
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn is_app_bundle(executable: &Path) -> bool {
    bundle_root(executable).is_some()
}

#[cfg(any(target_os = "macos", test))]
fn is_translocated(bundle: &Path) -> bool {
    bundle
        .components()
        .any(|part| part.as_os_str() == OsStr::new("AppTranslocation"))
}

#[cfg(any(target_os = "macos", test))]
fn validate_location(executable: &Path) -> Result<PathBuf> {
    let root = bundle_root(executable)
        .ok_or_else(|| issue("请从应用程序包运行后再进行应用内更新。"))?;
    if is_translocated(&root) {
        return Err(issue("请先将应用移至「应用程序」目录后再更新。"));
    }
    Ok(root)
}

#[cfg(any(target_os = "macos", test))]
fn map_install_error(error: &tauri_plugin_updater::Error) -> crate::error::AppError {
    use std::io::ErrorKind;
    use tauri_plugin_updater::Error;
    match error {
        Error::TempDirNotOnSameMountPoint => {
            issue("请先将应用移至「应用程序」目录后再更新。")
        }
        Error::Io(io) if io.kind() == ErrorKind::PermissionDenied => {
            issue("未获得管理员授权或无权替换应用，请重试。")
        }
        Error::Io(io) if io.kind() == ErrorKind::ReadOnlyFilesystem => {
            issue("当前磁盘只读，请先将应用移至「应用程序」目录后再更新。")
        }
        Error::PreviousAppNotRestored(_) => {
            issue("更新替换中断，原应用已保留备份，请从发布页手动安装。")
        }
        Error::InvalidUpdaterFormat | Error::BinaryNotFoundInArchive => {
            issue("更新包格式无效，已阻止安装。")
        }
        _ => issue("应用替换失败，请重试或从发布页手动更新。"),
    }
}

pub(super) fn install(update: &tauri_plugin_updater::Update, bytes: &[u8]) -> Result<()> {
    update
        .verify(bytes)
        .map_err(|_| issue("更新包签名校验失败，已阻止安装。"))?;
    if super::package_kind() != "app" || !update.download_url.path().ends_with(".app.tar.gz") {
        return Err(issue("当前安装类型与更新包不匹配。"));
    }
    #[cfg(target_os = "macos")]
    {
        if !bytes.starts_with(&GZIP_MAGIC) {
            return Err(issue("更新包不是有效的 macOS 应用归档。"));
        }
        let executable = std::env::current_exe()
            .map_err(|_| issue("无法定位当前应用路径，请从发布页手动更新。"))?;
        let _ = validate_location(&executable)?;
        update.install(bytes).map_err(|e| map_install_error(&e))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = bytes;
        Err(issue("当前平台不支持 macOS 应用更新。"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_bundle_and_translocation_checks_accept_applications_and_reject_temp_mounts() {
        let installed = Path::new("/Applications/米家Desktop.app/Contents/MacOS/mijia-desktop");
        assert!(is_app_bundle(installed));
        assert_eq!(
            validate_location(installed).unwrap(),
            Path::new("/Applications/米家Desktop.app")
        );

        let translocated = Path::new(
            "/private/var/folders/ab/cd/T/AppTranslocation/1234/d/米家Desktop.app/Contents/MacOS/mijia-desktop",
        );
        assert!(is_app_bundle(translocated));
        assert!(validate_location(translocated)
            .unwrap_err()
            .message
            .contains("应用程序"));

        let loose = Path::new("/usr/local/bin/mijia-desktop");
        assert!(!is_app_bundle(loose));
        assert!(validate_location(loose).is_err());

        let non_app = Path::new("/Applications/米家Desktop/Contents/MacOS/mijia-desktop");
        assert!(!is_app_bundle(non_app));
    }

    #[test]
    fn install_errors_map_to_actionable_chinese_messages() {
        use tauri_plugin_updater::Error;
        assert!(map_install_error(&Error::TempDirNotOnSameMountPoint)
            .message
            .contains("应用程序"));
        assert!(
            map_install_error(&Error::Io(std::io::Error::from(
                std::io::ErrorKind::PermissionDenied
            )))
            .message
            .contains("管理员授权")
        );
        assert!(
            map_install_error(&Error::Io(std::io::Error::from(
                std::io::ErrorKind::ReadOnlyFilesystem
            )))
            .message
            .contains("只读")
        );
        assert!(map_install_error(&Error::PreviousAppNotRestored(PathBuf::from("/tmp/old.app")))
            .message
            .contains("备份"));
        assert!(map_install_error(&Error::InvalidUpdaterFormat)
            .message
            .contains("格式无效"));
        assert_eq!(GZIP_MAGIC, [0x1f, 0x8b]);
    }
}
