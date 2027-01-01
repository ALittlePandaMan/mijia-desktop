//! Verified Linux DEB/RPM package installation.
//!
//! `tauri-plugin-updater` already verified the minisign signature (including
//! the signed version) before this module runs. Installing directly lets us:
//! - pass `--nosignature` to `rpm -U` so RPM 6 accepts official packages
//!   without a separate OpenPGP key while still verifying header/payload digests;
//! - stop immediately when the user cancels `pkexec` (exit 126) or when the
//!   package manager reports an error, instead of prompting a second time;
//! - fall back once to a graphical `sudo` prompt only if `pkexec` is unavailable.
use super::{issue, Result};
#[cfg(any(target_os = "linux", test))]
use std::{
    fs,
    io::Write,
    path::PathBuf,
};
#[cfg(any(target_os = "linux", all(unix, test)))]
use std::{
    ffi::OsString,
    path::Path,
    process::{Command, Stdio},
};
#[cfg(any(target_os = "linux", test))]
use zeroize::Zeroizing;

#[cfg(any(target_os = "linux", test))]
const DEB_MAGIC: &[u8] = b"!<arch>\n";
#[cfg(any(target_os = "linux", test))]
const RPM_MAGIC: [u8; 4] = [0xed, 0xab, 0xee, 0xdb];
#[cfg(any(target_os = "linux", test))]
const PKEXEC_DISMISSED: i32 = 126;
#[cfg(any(target_os = "linux", test))]
const PKEXEC_UNAVAILABLE: i32 = 127;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PackageFormat {
    Deb,
    Rpm,
}

impl PackageFormat {
    pub(super) fn from_kind(kind: &str) -> Option<Self> {
        match kind {
            "deb" => Some(Self::Deb),
            "rpm" => Some(Self::Rpm),
            _ => None,
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Deb => ".deb",
            Self::Rpm => ".rpm",
        }
    }

    #[cfg(any(target_os = "linux", test))]
    fn extension(self) -> &'static str {
        match self {
            Self::Deb => "deb",
            Self::Rpm => "rpm",
        }
    }

    #[cfg(any(target_os = "linux", test))]
    fn validate_magic(self, bytes: &[u8]) -> Result<()> {
        match self {
            Self::Deb if bytes.starts_with(DEB_MAGIC) => Ok(()),
            Self::Deb => Err(issue("更新包不是有效的 DEB 安装包。")),
            Self::Rpm if bytes.starts_with(&RPM_MAGIC) => Ok(()),
            Self::Rpm => Err(issue("更新包不是有效的 RPM 安装包。")),
        }
    }

    #[cfg(any(target_os = "linux", test))]
    fn install_args(self) -> &'static [&'static str] {
        match self {
            Self::Deb => &["-i", "--"],
            Self::Rpm => &["-U", "--nosignature", "--"],
        }
    }
}

#[cfg(any(target_os = "linux", test))]
struct StagedPackage {
    dir: PathBuf,
    file: PathBuf,
}

#[cfg(any(target_os = "linux", test))]
impl Drop for StagedPackage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(any(target_os = "linux", test))]
fn stage_package(
    base_dirs: &[PathBuf],
    format: PackageFormat,
    bytes: &[u8],
) -> Result<StagedPackage> {
    format.validate_magic(bytes)?;
    for base in base_dirs {
        if !base.is_absolute() || fs::create_dir_all(base).is_err() {
            continue;
        }
        let dir = base.join(format!("mijia-desktop-update-{}", uuid::Uuid::new_v4()));
        #[cfg(unix)]
        let created = {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&dir)
        };
        #[cfg(not(unix))]
        let created = fs::create_dir(&dir);
        if created.is_err() {
            continue;
        }
        let file = dir.join(format!("package.{}", format.extension()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let written = options.open(&file).and_then(|mut handle| {
            handle.write_all(bytes)?;
            handle.sync_all()
        });
        if written.is_ok() {
            return Ok(StagedPackage { dir, file });
        }
        let _ = fs::remove_dir_all(&dir);
    }
    Err(issue("无法写入临时更新安装包，请检查磁盘空间后重试。"))
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PkexecOutcome {
    Installed,
    Cancelled,
    FallbackToSudo,
    Failed,
}

#[cfg(any(target_os = "linux", test))]
fn classify_pkexec_status(code: Option<i32>, success: bool) -> PkexecOutcome {
    if success {
        PkexecOutcome::Installed
    } else if code == Some(PKEXEC_DISMISSED) {
        PkexecOutcome::Cancelled
    } else if code == Some(PKEXEC_UNAVAILABLE) {
        PkexecOutcome::FallbackToSudo
    } else {
        PkexecOutcome::Failed
    }
}

#[cfg(any(target_os = "linux", all(unix, test)))]
struct InstallTools {
    pkexec: OsString,
    dpkg: OsString,
    rpm: OsString,
    zenity: OsString,
    kdialog: OsString,
    sudo: OsString,
}

#[cfg(any(target_os = "linux", all(unix, test)))]
impl Default for InstallTools {
    fn default() -> Self {
        Self {
            pkexec: "/usr/bin/pkexec".into(),
            dpkg: "/usr/bin/dpkg".into(),
            rpm: "/usr/bin/rpm".into(),
            zenity: "/usr/bin/zenity".into(),
            kdialog: "/usr/bin/kdialog".into(),
            sudo: "/usr/bin/sudo".into(),
        }
    }
}

#[cfg(any(target_os = "linux", all(unix, test)))]
impl InstallTools {
    fn manager(&self, format: PackageFormat) -> &OsString {
        match format {
            PackageFormat::Deb => &self.dpkg,
            PackageFormat::Rpm => &self.rpm,
        }
    }
}

#[cfg(any(target_os = "linux", all(unix, test)))]
fn install_file(format: PackageFormat, package_path: &Path, tools: &InstallTools) -> Result<()> {
    let manager = tools.manager(format);
    let args = format.install_args();
    match Command::new(&tools.pkexec)
        .arg(manager)
        .args(args)
        .arg(package_path)
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) => match classify_pkexec_status(output.status.code(), output.status.success()) {
            PkexecOutcome::Installed => return Ok(()),
            PkexecOutcome::Cancelled => return Err(issue("已取消管理员授权。")),
            PkexecOutcome::Failed => {
                return Err(issue("安装包更新失败，请检查系统依赖或从发布页手动更新。"));
            }
            PkexecOutcome::FallbackToSudo => {}
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(issue("无法启动系统授权程序，请从发布页手动更新。")),
    }

    let password = prompt_sudo_password(tools)?;
    run_sudo_install(format, package_path, password, tools)
}

#[cfg(any(target_os = "linux", all(unix, test)))]
fn prompt_sudo_password(tools: &InstallTools) -> Result<Zeroizing<Vec<u8>>> {
    match Command::new(&tools.zenity)
        .args([
            "--password",
            "--title=管理员授权",
            "--text=请输入管理员密码以安装米家 Desktop 更新：",
        ])
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) => return parse_password_output(output.status.success(), output.stdout),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(issue("无法打开密码授权弹窗，请从发布页手动更新。")),
    }

    match Command::new(&tools.kdialog)
        .args(["--password", "请输入管理员密码以安装米家 Desktop 更新："])
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) => parse_password_output(output.status.success(), output.stdout),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(issue("未找到系统授权组件，请从发布页手动更新。"))
        }
        Err(_) => Err(issue("无法打开密码授权弹窗，请从发布页手动更新。")),
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_password_output(success: bool, stdout: Vec<u8>) -> Result<Zeroizing<Vec<u8>>> {
    // Move the original dialog output into the guard, including on cancellation.
    let mut password = Zeroizing::new(stdout);
    if !success {
        return Err(issue("已取消管理员授权。"));
    }
    if password.last() == Some(&b'\n') {
        password.pop();
        if password.last() == Some(&b'\r') {
            password.pop();
        }
    }
    if password.is_empty() || password.iter().any(|b| matches!(b, b'\r' | b'\n' | 0)) {
        return Err(issue("已取消管理员授权。"));
    }
    Ok(password)
}

#[cfg(any(target_os = "linux", all(unix, test)))]
fn run_sudo_install(
    format: PackageFormat,
    package_path: &Path,
    password: Zeroizing<Vec<u8>>,
    tools: &InstallTools,
) -> Result<()> {
    let mut child = Command::new(&tools.sudo)
        .args(["-S", "-k", "--"])
        .arg(tools.manager(format))
        .args(format.install_args())
        .arg(package_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| issue("无法启动 sudo，请从发布页手动更新。"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&password).and_then(|()| stdin.write_all(b"\n"));
    }
    drop(password);
    let output = child
        .wait_with_output()
        .map_err(|_| issue("安装包更新未完成，请重试。"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(issue("管理员授权失败或安装包更新失败，请重试。"))
    }
}

pub(super) fn install(
    update: &tauri_plugin_updater::Update,
    bytes: &[u8],
    kind: &str,
) -> Result<()> {
    update
        .verify(bytes)
        .map_err(|_| issue("更新包签名校验失败，已阻止安装。"))?;
    let format = PackageFormat::from_kind(kind)
        .ok_or_else(|| issue("当前安装方式不支持 Linux 安装包更新。"))?;
    if super::package_kind() != kind || !update.download_url.path().ends_with(format.suffix()) {
        return Err(issue("当前安装类型与更新包不匹配。"));
    }
    #[cfg(target_os = "linux")]
    {
        let mut bases = vec![std::env::temp_dir()];
        if let Ok(cache) = super::cache_directory() {
            bases.push(cache);
        }
        let staged = stage_package(&bases, format, bytes)?;
        install_file(format, &staged.file, &InstallTools::default())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (bytes, format);
        Err(issue("当前平台不支持 Linux 安装包更新。"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deb_and_rpm_magic_and_arguments_are_strictly_checked() {
        assert_eq!(PackageFormat::from_kind("deb"), Some(PackageFormat::Deb));
        assert_eq!(PackageFormat::from_kind("rpm"), Some(PackageFormat::Rpm));
        assert_eq!(PackageFormat::from_kind("appimage"), None);

        assert!(PackageFormat::Deb.validate_magic(b"!<arch>\ndebian-binary").is_ok());
        assert!(PackageFormat::Deb.validate_magic(&RPM_MAGIC).is_err());
        assert!(PackageFormat::Rpm.validate_magic(&[0xed, 0xab, 0xee, 0xdb, 3, 0]).is_ok());
        assert!(PackageFormat::Rpm.validate_magic(b"!<arch>\n").is_err());

        assert_eq!(PackageFormat::Deb.install_args(), &["-i", "--"]);
        assert_eq!(
            PackageFormat::Rpm.install_args(),
            &["-U", "--nosignature", "--"]
        );
    }

    #[test]
    fn pkexec_exit_codes_separate_cancel_fallback_and_manager_failure() {
        assert_eq!(classify_pkexec_status(Some(0), true), PkexecOutcome::Installed);
        assert_eq!(
            classify_pkexec_status(Some(PKEXEC_DISMISSED), false),
            PkexecOutcome::Cancelled
        );
        assert_eq!(
            classify_pkexec_status(Some(PKEXEC_UNAVAILABLE), false),
            PkexecOutcome::FallbackToSudo
        );
        assert_eq!(classify_pkexec_status(Some(1), false), PkexecOutcome::Failed);
        assert_eq!(classify_pkexec_status(None, false), PkexecOutcome::Failed);
    }

    #[test]
    fn prompt_keeps_the_original_buffer_and_rejects_multiple_lines() {
        let buffer = b" secret \r\n".to_vec();
        let ptr = buffer.as_ptr();
        let password = parse_password_output(true, buffer).unwrap();
        assert_eq!(password.as_ptr(), ptr);
        assert_eq!(password.as_slice(), b" secret ");
        assert!(parse_password_output(false, b"secret\n".to_vec()).is_err());
        for line in ["\n", "a\nb\n", "a\rb", "a\0b"] {
            assert!(parse_password_output(true, line.as_bytes().to_vec()).is_err());
        }
    }

    #[test]
    fn staging_writes_verified_bytes_and_cleans_up_on_drop() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let deb = b"!<arch>\nfixture-deb";
        let staged_dir;
        {
            let staged = stage_package(&[base.clone()], PackageFormat::Deb, deb).unwrap();
            staged_dir = staged.dir.clone();
            assert!(staged.file.ends_with("package.deb"));
            assert_eq!(fs::read(&staged.file).unwrap(), deb);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                for path in [&staged.file, &staged.dir] {
                    assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
                }
            }
        }
        assert!(!staged_dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn unix_install_honors_pkexec_cancel_and_falls_back_once_when_unavailable() {
        let tools = InstallTools::default();
        for tool in [tools.pkexec, tools.sudo, tools.zenity, tools.kdialog, tools.dpkg, tools.rpm] {
            assert_eq!(Path::new(&tool).parent(), Some(Path::new("/usr/bin")));
        }
        use std::os::unix::fs::PermissionsExt;
        fn script(dir: &Path, name: &str, body: &str) -> OsString {
            let path = dir.join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path.into_os_string()
        }

        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("package.rpm");
        fs::write(&pkg, &[0xed, 0xab, 0xee, 0xdb, 0, 0]).unwrap();

        // 1. User cancel (126) must not prompt zenity/kdialog or run sudo.
        let marker = dir.path().join("should-not-run");
        let cancel_tools = InstallTools {
            pkexec: script(dir.path(), "pkexec-cancel", "exit 126"),
            dpkg: "dpkg".into(),
            rpm: "rpm".into(),
            zenity: script(
                dir.path(),
                "zenity-cancel",
                &format!("touch '{}'; exit 0", marker.display()),
            ),
            kdialog: script(
                dir.path(),
                "kdialog-cancel",
                &format!("touch '{}'; exit 0", marker.display()),
            ),
            sudo: script(
                dir.path(),
                "sudo-cancel",
                &format!("touch '{}'; exit 0", marker.display()),
            ),
        };
        let err = install_file(PackageFormat::Rpm, &pkg, &cancel_tools).unwrap_err();
        assert!(err.message.contains("取消"));
        assert!(!marker.exists());

        // 2. Missing/unavailable pkexec (127) falls back once to zenity + sudo -S -k.
        let log = dir.path().join("sudo.log");
        let fallback_tools = InstallTools {
            pkexec: script(dir.path(), "pkexec-127", "exit 127"),
            dpkg: "dpkg".into(),
            rpm: "rpm".into(),
            zenity: script(dir.path(), "zenity-ok", "printf 'pass123\\n'"),
            kdialog: script(dir.path(), "kdialog-unused", "exit 1"),
            sudo: script(
                dir.path(),
                "sudo-ok",
                &format!(
                    "read -r pw\nprintf '%s\\n%s\\n' \"$*\" \"$pw\" > '{}'",
                    log.display()
                ),
            ),
        };
        install_file(PackageFormat::Rpm, &pkg, &fallback_tools).unwrap();
        let logged = fs::read_to_string(&log).unwrap();
        let mut lines = logged.lines();
        let args = lines.next().unwrap();
        assert!(args.starts_with("-S -k -- rpm -U --nosignature -- "));
        assert!(args.ends_with("package.rpm"));
        assert_eq!(lines.next(), Some("pass123"));
    }
}
