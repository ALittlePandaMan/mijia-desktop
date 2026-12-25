//! A verified portable package is applied by a copy of the running executable.
//! The helper waits for graceful shutdown, rolls back failed replacements, and
//! never touches the per-user account store or user media folders.
use super::{cache_directory, issue, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{Cursor, Read, Write},
    path::{Component, Path, PathBuf},
    process::Command,
    time::Duration,
};
use tauri_plugin_updater::Update;

#[cfg(windows)]
mod handoff;

#[derive(Serialize, Deserialize)]
struct Job {
    parent: u32,
    directory: PathBuf,
    version: String,
    signature: String,
    previous_sha256: String,
    restart: bool,
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn storage(_: impl std::fmt::Display) -> crate::error::AppError {
    issue("无法写入更新文件，请确认程序目录可写后重试。")
}
pub(super) fn safe_directory(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        return Err(issue("更新目录无效。"));
    }
    for parent in path.ancestors() {
        if fs::symlink_metadata(parent)
            .map_err(storage)?
            .file_type()
            .is_symlink()
        {
            return Err(issue("更新目录不能包含符号链接。"));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if fs::symlink_metadata(parent)
                .map_err(storage)?
                .file_attributes()
                & 0x400
                != 0
            {
                return Err(issue("更新目录不能包含重解析点。"));
            }
        }
    }
    Ok(())
}
pub fn launch(update: &Update, bytes: &[u8], restart: bool) -> Result<()> {
    update
        .verify(bytes)
        .map_err(|_| issue("更新包签名校验失败，已阻止安装。"))?;
    let executable = std::env::current_exe().map_err(storage)?;
    let directory = executable
        .parent()
        .ok_or_else(|| issue("程序目录无效。"))?
        .to_owned();
    if executable.file_name() != Some(std::ffi::OsStr::new("mijia-desktop.exe")) {
        return Err(issue("请使用原文件名 mijia-desktop.exe 运行便携版后再更新。"));
    }
    preflight(&directory, bytes)?;
    let cache = cache_directory()?;
    fs::create_dir_all(&cache).map_err(storage)?;
    safe_directory(&cache)?;
    let folder = cache.join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&folder).map_err(storage)?;
    let result = (|| {
        fs::write(folder.join("package.zip"), bytes).map_err(storage)?;
        fs::copy(&executable, folder.join("helper.exe")).map_err(storage)?;
        let job = Job {
            parent: std::process::id(),
            directory,
            version: update.version.clone(),
            signature: update.signature.clone(),
            previous_sha256: sha(&fs::read(&executable).map_err(storage)?),
            restart,
        };
        verify(bytes, &job)?;
        fs::write(
            folder.join("job.json"),
            serde_json::to_vec(&job).map_err(storage)?,
        )
        .map_err(storage)?;
        let mut helper = Command::new(folder.join("helper.exe"));
        helper
            .arg("--apply-portable-update")
            .arg(folder.join("job.json"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            helper.creation_flags(0x08000000);
        }
        #[cfg(windows)]
        { handoff::launch(&mut helper, &folder) }
        #[cfg(not(windows))]
        { Err(issue("当前平台不支持便携更新。")) }
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&folder);
    }
    result
}
fn verify(bytes: &[u8], job: &Job) -> Result<()> {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).map_err(storage)?;
    let key = config["plugins"]["updater"]["pubkey"]
        .as_str()
        .ok_or_else(|| issue("更新公钥缺失。"))?;
    let decoded_key = STANDARD.decode(key).map_err(storage)?;
    let decoded_sig = STANDARD.decode(&job.signature).map_err(storage)?;
    let public_key =
        minisign_verify::PublicKey::decode(std::str::from_utf8(&decoded_key).map_err(storage)?)
            .map_err(storage)?;
    let signature =
        minisign_verify::Signature::decode(std::str::from_utf8(&decoded_sig).map_err(storage)?)
            .map_err(storage)?;
    public_key
        .verify(bytes, &signature, true)
        .map_err(|_| issue("更新包签名校验失败，已阻止安装。"))?;
    let signed = signature
        .trusted_comment()
        .split('\t')
        .find_map(|f| f.strip_prefix("version:"));
    let signed = signed.and_then(|v| semver::Version::parse(v.trim_start_matches('v')).ok());
    let announced = semver::Version::parse(job.version.trim_start_matches('v')).map_err(storage)?;
    if signed.as_ref() != Some(&announced)
        || announced <= semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
    {
        return Err(issue("更新包签名版本不匹配，已阻止安装。"));
    }
    Ok(())
}
fn payload_path(name: &str) -> Result<PathBuf> {
    let name = name.trim_end_matches('/');
    if name.is_empty()
        || name.contains(['\\', ':'])
        || name
            .split('/')
            .any(|p| p.is_empty() || p.ends_with(['.', ' ']))
    {
        return Err(issue("更新包包含无效路径。"));
    }
    let path = PathBuf::from(name);
    if !path.components().all(|p| matches!(p, Component::Normal(_))) {
        return Err(issue("更新包包含越界路径。"));
    }
    let first = name.split('/').next().unwrap();
    if !matches!(
        first,
        "mijia-desktop.exe"
            | "mijia-hardware-broker.exe"
            | ".mijia-desktop-portable"
            | "LICENSE"
            | "README.md"
            | "CHANGELOG.md"
            | "docs"
            | "licenses"
            | "media-decoder"
    ) || (name.contains('/') && !matches!(first, "docs" | "licenses" | "media-decoder"))
    {
        return Err(issue("更新包包含非应用文件。"));
    }
    if first=="media-decoder"&&name.contains('/')&&!matches!(name.strip_prefix("media-decoder/").unwrap(),
        "mijia-media-decoder.exe"|"avcodec-63.dll"|"avformat-63.dll"|"avutil-61.dll"|"swscale-10.dll"|"swresample-7.dll"|"COPYING.LGPLv2.1"|"ffmpeg-source.tar.xz"|"build-decoder.sh"|"media-decoder.json"|"manifest.json"){
        return Err(issue("更新包包含非应用解码文件。"));
    }
    Ok(path)
}
fn extract(bytes: &[u8], stage: &Path) -> Result<Vec<PathBuf>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(storage)?;
    if zip.len() > 20000 {
        return Err(issue("更新包文件数量超出限制。"));
    }
    let mut files = Vec::new();
    let mut names = HashSet::new();
    let mut size = 0u64;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(storage)?;
        let name = entry.name().map_err(storage)?.into_owned();
        let relative = payload_path(&name)?;
        if !names.insert(name.trim_end_matches('/').to_ascii_lowercase()) || entry.is_symlink() {
            return Err(issue("更新包包含重复文件或符号链接。"));
        }
        let path = stage.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&path).map_err(storage)?;
            continue;
        }
        size = size
            .checked_add(entry.size())
            .ok_or_else(|| issue("更新包大小无效。"))?;
        if size > 512 * 1024 * 1024 {
            return Err(issue("更新包解压大小超出限制。"));
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(storage)?;
        let mut file = fs::File::create(&path).map_err(storage)?;
        let expected = entry.size();
        let count =
            std::io::copy(&mut entry.by_ref().take(expected + 1), &mut file).map_err(storage)?;
        if count != expected {
            return Err(issue("更新包文件长度无效。"));
        }
        file.flush().map_err(storage)?;
        files.push(relative);
    }
    if !files.iter().any(|p| p == Path::new("mijia-desktop.exe"))
        || !files
            .iter()
            .any(|p| p == Path::new(".mijia-desktop-portable"))
    {
        return Err(issue("便携更新包不完整。"));
    }
    let binary = fs::read(stage.join("mijia-desktop.exe")).map_err(storage)?;
    if !is_native_windows_pe(&binary) {
        return Err(issue("更新程序架构无效。"));
    }
    if files.iter().any(|p| p == Path::new("mijia-hardware-broker.exe")) {
        let broker_path = stage.join("mijia-hardware-broker.exe");
        if fs::metadata(&broker_path).map_err(storage)?.len() > 32 * 1024 * 1024 {
            return Err(issue("硬件控制组件大小无效。"));
        }
        let broker = fs::read(&broker_path).map_err(storage)?;
        if !valid_broker(&binary, &broker) {
            return Err(issue("硬件控制组件与更新程序不匹配。"));
        }
    }
    verify_decoder_payload(stage,&files)?;
    // Commit the executable last; rollback all replaced files if any rename fails.
    files.sort_by_key(|p| p == Path::new("mijia-desktop.exe"));
    Ok(files)
}
const PE_MACHINE: u16 = if cfg!(target_arch = "aarch64") { 0xAA64 } else { 0x8664 };

fn is_native_windows_pe(binary: &[u8]) -> bool {
    let Some(offset) = binary.get(60..64) else { return false; };
    let pe = u32::from_le_bytes(offset.try_into().unwrap()) as usize;
    binary.starts_with(b"MZ")
        && binary.get(pe..pe.saturating_add(4)) == Some(b"PE\0\0")
        && binary.get(pe.saturating_add(4)..pe.saturating_add(6)) == Some(&PE_MACHINE.to_le_bytes())
}

fn valid_broker(binary: &[u8], broker: &[u8]) -> bool {
    if !is_native_windows_pe(broker) { return false; }
    let digest = sha(broker);
    binary.windows(digest.len()).any(|candidate| candidate == digest.as_bytes())
}
fn verify_decoder_payload(stage:&Path,files:&[PathBuf])->Result<()>{
    let members:Vec<_>=files.iter().filter(|p|p.starts_with("media-decoder")).collect();
    if members.is_empty(){return Ok(());}// Retain old all-absent package compatibility.
    if members.len()!=11{return Err(issue("更新包的视频组件不完整。"));}
    let root=stage.join("media-decoder");let manifest=root.join("manifest.json");
    if fs::metadata(&manifest).map_err(storage)?.len()>65536{return Err(issue("视频组件清单过大。"));}
    let bytes=fs::read(manifest).map_err(storage)?;let bytes=bytes.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(&bytes);
    let value:serde_json::Value=serde_json::from_slice(bytes).map_err(storage)?;
    let entries=value["files"].as_array().filter(|a|a.len()==10).ok_or_else(||issue("视频组件清单无效。"))?;
    let mut seen=HashSet::new();
    for entry in entries{
        let name=entry["file"].as_str().ok_or_else(||issue("视频组件清单无效。"))?;
        let relative=payload_path(&format!("media-decoder/{name}"))?;
        if name=="manifest.json"||!seen.insert(name)||!files.contains(&relative){return Err(issue("视频组件清单无效。"));}
        let path=stage.join(relative);if fs::metadata(&path).map_err(storage)?.len()>64*1024*1024{return Err(issue("视频组件大小无效。"));}
        let data=fs::read(path).map_err(storage)?;
        if entry["bytes"].as_u64()!=Some(data.len() as u64)||entry["sha256"].as_str()!=Some(sha(&data).as_str()){return Err(issue("视频组件校验失败。"));}
        if name.ends_with(".exe")||name.ends_with(".dll"){
            if !is_native_windows_pe(&data){return Err(issue("视频组件架构无效。"));}
        }
    }
    Ok(())
}
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    for attempt in 0..20 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt == 19 => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    }
    unreachable!()
}
// Extract to the same volume and check the actual destinations before shutdown.
// The helper independently verifies the package and rechecks paths after exit.
fn preflight(directory: &Path, bytes: &[u8]) -> Result<()> {
    safe_directory(directory)?;
    let stage = directory.join(format!(".mijia-preflight-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&stage).map_err(storage)?;
    let result = (|| {
        for relative in extract(bytes, &stage)? {
            let target = directory.join(relative);
            let ancestor = target.parent().and_then(|p| p.ancestors().find(|a| a.exists()))
                .ok_or_else(|| issue("更新目录不可用。"))?;
            safe_directory(ancestor)?;
            if !ancestor.is_dir() {
                return Err(issue("更新目录与已有文件冲突。"));
            }
            match fs::symlink_metadata(&target) {
                Ok(m) if m.is_file() && !m.permissions().readonly() => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                _ => return Err(issue("便携更新目标不可替换，请检查文件权限。")),
            }
        }
        Ok(())
    })();
    fs::remove_dir_all(&stage).map_err(storage)?;
    result
}

fn replace(job: &Job, bytes: &[u8]) -> Result<()> {
    safe_directory(&job.directory)?;
    let binary = job.directory.join("mijia-desktop.exe");
    if sha(&fs::read(&binary).map_err(storage)?) != job.previous_sha256 {
        return Err(issue("程序文件已变化，已取消旧更新。"));
    }
    let work = job
        .directory
        .join(format!(".mijia-update-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&work).map_err(storage)?;
    let stage = work.join("new");
    let backup = work.join("old");
    fs::create_dir(&stage).map_err(storage)?;
    fs::create_dir(&backup).map_err(storage)?;
    let mut committed: Vec<(PathBuf, bool)> = Vec::new();
    let result = (|| {
        let files = extract(bytes, &stage)?;
        for relative in files {
            let target = job.directory.join(&relative);
            let parent = target.parent().unwrap();
            // Check existing ancestors before creating directories, including junctions.
            let ancestor = parent
                .ancestors()
                .find(|p| p.exists())
                .ok_or_else(|| issue("目标目录无效。"))?;
            safe_directory(ancestor)?;
            fs::create_dir_all(parent).map_err(storage)?;
            safe_directory(parent)?;
            let had = target.exists();
            if had {
                if !fs::symlink_metadata(&target).map_err(storage)?.is_file() {
                    return Err(issue("更新目标不是普通文件。"));
                }
                let save = backup.join(&relative);
                fs::create_dir_all(save.parent().unwrap()).map_err(storage)?;
                rename(&target, &save).map_err(storage)?;
            }
            committed.push((relative.clone(), had));
            rename(&stage.join(&relative), &target).map_err(storage)?;
        }
        Ok(())
    })();
    if result.is_err() {
        let mut restored = true;
        for (relative, had) in committed.iter().rev() {
            let target = job.directory.join(relative);
            if target.exists() && fs::remove_file(&target).is_err() {
                restored = false;
                continue;
            }
            if *had && rename(&backup.join(relative), &target).is_err() {
                restored = false;
            }
        }
        if !restored {
            return Err(crate::error::AppError::new(
                "updateRollbackIncomplete",
                "更新未完成，旧文件保留在程序目录的 .mijia-update 文件夹中，请恢复后重试。", false,
            ));
        }
    }
    // Only this helper-created, verified child directory may be removed recursively.
    let _ = fs::remove_dir_all(&work);
    result
}

fn restart_after_rollback(job: &Job, error: &crate::error::AppError) -> bool {
    if error.kind == "updateRollbackIncomplete" || safe_directory(&job.directory).is_err() {
        return false;
    }
    let old = job.directory.join("mijia-desktop.exe");
    fs::symlink_metadata(&old).is_ok_and(|m| m.is_file())
        && fs::read(old).is_ok_and(|bytes| sha(&bytes) == job.previous_sha256)
}

fn finish_update(
    cache: &Path,
    job: &Job,
    applied: Result<()>,
    recovered: bool,
    restart: impl FnOnce() -> std::io::Result<()>,
) -> Result<()> {
    let path = cache.join("last-result.json");
    let record = |restart_failed: bool| {
        let summary = serde_json::json!({
            "success": applied.is_ok() && !restart_failed,
            "version": job.version,
            "installed": applied.is_ok(),
            "restartFailed": restart_failed,
        });
        let _ = crate::app_settings::atomic_write(&path, &serde_json::to_vec(&summary).unwrap());
    };
    // A restored executable may read the outcome as soon as it starts.
    if applied.is_err() {
        record(false);
    } else {
        let _ = fs::remove_file(&path);
    }
    if job.restart && (applied.is_ok() || recovered) && restart().is_err() {
        record(true);
        return Err(issue("无法重新启动米家 Desktop，请手动打开程序。"));
    }
    applied
}

#[cfg(windows)]
pub fn helper_argument() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--apply-portable-update")) {
        return None;
    }
    let result = (|| {
        let job_path = PathBuf::from(args.next().ok_or_else(|| issue("更新任务缺失。"))?);
        let folder = job_path
            .parent()
            .ok_or_else(|| issue("更新任务目录无效。"))?;
        let cache = cache_directory()?.canonicalize().map_err(storage)?;
        if job_path.file_name() != Some(std::ffi::OsStr::new("job.json"))
            || folder.parent().and_then(|p| p.canonicalize().ok()).as_ref() != Some(&cache)
            || folder
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| uuid::Uuid::parse_str(s).ok())
                .is_none()
            || std::env::current_exe()
                .map_err(storage)?
                .canonicalize()
                .map_err(storage)?
                != folder.join("helper.exe").canonicalize().map_err(storage)?
        {
            return Err(issue("更新任务来源无效。"));
        }
        safe_directory(folder)?;
        if fs::metadata(&job_path).map_err(storage)?.len() > 32768 {
            return Err(issue("更新任务过大。"));
        }
        let job: Job =
            serde_json::from_slice(&fs::read(&job_path).map_err(storage)?).map_err(storage)?;
        // A fallback restart may only launch the same binary as this helper.
        if sha(&fs::read(folder.join("helper.exe")).map_err(storage)?) != job.previous_sha256 {
            return Err(issue("更新助手与原程序不一致。"));
        }
        let package = folder.join("package.zip");
        if fs::metadata(&package).map_err(storage)?.len() > super::MAX_PACKAGE {
            return Err(issue("更新包过大。"));
        }
        let bytes = fs::read(&package).map_err(storage)?;
        verify(&bytes, &job)?;
        // Until the parent commits, it owns the receipt and error reporting.
        // Retain the verified bytes and process handle across shutdown.
        let parent = handoff::Parent::accept(folder, job.parent)?;
        let mut recovered = false;
        let applied = parent.wait().and_then(|()| {
            let replacement = replace(&job, &bytes);
            if let Err(error) = &replacement {
                recovered = restart_after_rollback(&job, error);
            }
            replacement
        });
        if applied.is_err() {
            super::result::clear_failed();
        }
        let _ = fs::remove_file(package);
        let _ = fs::remove_file(job_path);
        let mut restart_failed = false;
        let outcome = finish_update(&cache, &job, applied, recovered, || {
            let result = Command::new(job.directory.join("mijia-desktop.exe"))
                .current_dir(&job.directory)
                .spawn().map(|_| ());
            restart_failed = result.is_err();
            result
        });
        if restart_failed {
            // Persist the outcome before displaying a blocking notice. The
            // user may reopen the app while this dialog is still visible.
            use windows::core::w;
            use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    w!("无法自动重启，请在便携版目录中手动打开 mijia-desktop.exe。").as_ptr(),
                    w!("米家 Desktop").as_ptr(),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
        outcome
    })();
    Some(if result.is_ok() { 0 } else { 1 })
}
pub fn previous_failure() -> Option<String> {
    read_failure(&cache_directory().ok()?)
}
fn read_failure(cache: &Path) -> Option<String> {
    let path = cache.join("last-result.json");
    if fs::metadata(&path).ok()?.len() > 32768 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
    let _ = fs::remove_file(path);
    if value["restartFailed"] == true && value["installed"] == true {
        Some("便携版已更新，上次自动重启失败。".into())
    } else if value["success"] == false {
        Some("便携版更新未完成，请检查程序目录权限和文件占用后重试。".into())
    } else {
        None
    }
}

#[cfg(test)]mod decoder_payload_tests{
 use super::*;
 #[test]
 fn launch_failure_is_distinct_from_replacement_failure_and_is_reported_once() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&root).unwrap();
    let job = Job { parent: 0, directory: root.clone(), version: "1.0.1".into(),
        signature: String::new(), previous_sha256: sha(b"old"), restart: true };
    assert!(finish_update(&root, &job, Ok(()), false, || Err(std::io::ErrorKind::PermissionDenied.into())).is_err());
    assert!(read_failure(&root).unwrap().contains("自动重启失败"));
    assert!(read_failure(&root).is_none());
    assert!(finish_update(&root, &job, Err(issue("wait")), false, || panic!("unconfirmed exit")).is_err());
    assert!(read_failure(&root).unwrap().contains("未完成"));
    let mut restarted = false;
    assert!(finish_update(&root, &job, Err(issue("rollback")), true, || {
        restarted = true;
        assert!(read_failure(&root).unwrap().contains("未完成"));
        Ok(())
    }).is_err());
    assert!(restarted);
    finish_update(&root, &job, Ok(()), false, || Ok(())).unwrap();
    assert!(read_failure(&root).is_none());
    fs::remove_dir(root).unwrap();
 }
 #[test]
 fn portable_broker_is_flat_and_matches_the_new_client() {
  assert!(payload_path("mijia-hardware-broker.exe").is_ok());
  assert!(payload_path("mijia-hardware-broker.exe/example.dll").is_err());
  let mut broker=vec![0u8;128];
  broker[..2].copy_from_slice(b"MZ");
  broker[60]=64;
  broker[64..68].copy_from_slice(b"PE\0\0");broker[68..70].copy_from_slice(&PE_MACHINE.to_le_bytes());
  let digest=sha(&broker);
  assert!(valid_broker(digest.as_bytes(),&broker));
  broker[127]=1;
  assert!(!valid_broker(digest.as_bytes(),&broker));
 }
 #[test]fn decoder_updates_accept_only_fixed_members(){
  for file in ["mijia-media-decoder.exe","avcodec-63.dll","avformat-63.dll","avutil-61.dll","swscale-10.dll","swresample-7.dll","COPYING.LGPLv2.1","ffmpeg-source.tar.xz","build-decoder.sh","media-decoder.json","manifest.json"]{assert!(payload_path(&format!("media-decoder/{file}")).is_ok());}
  for path in ["media-decoder/evil.dll","media-decoder/nested/avcodec-63.dll","media-decoder/../mijia-desktop.exe","media-decoder/C:/file","media-decoder/avcodec-63.dll "]{assert!(payload_path(path).is_err(),"{path}");}
 }
 #[test]
 fn reject_foreign_pe() {
     let mut binary = pe();
     assert!(is_native_windows_pe(&binary));
     let other: u16 = if PE_MACHINE == 0x8664 { 0xAA64 } else { 0x8664 };
     binary[132..134].copy_from_slice(&other.to_le_bytes());
     assert!(!is_native_windows_pe(&binary));
 }
 fn pe()->Vec<u8>{let mut data=vec![0;256];data[..2].copy_from_slice(b"MZ");data[60..64].copy_from_slice(&128u32.to_le_bytes());data[128..132].copy_from_slice(b"PE\0\0");data[132..134].copy_from_slice(&PE_MACHINE.to_le_bytes());data}
 fn package(corrupt:bool)->Vec<u8>{
  let mut members=vec![("mijia-desktop.exe".to_owned(),pe()),(".mijia-desktop-portable".into(),b"1\n".to_vec())];let mut entries=Vec::new();
  for file in ["mijia-media-decoder.exe","avcodec-63.dll","avformat-63.dll","avutil-61.dll","swscale-10.dll","swresample-7.dll","COPYING.LGPLv2.1","ffmpeg-source.tar.xz","build-decoder.sh","media-decoder.json"]{
   let data=if file.ends_with(".exe")||file.ends_with(".dll"){pe()}else{b"offline test component".to_vec()};entries.push(serde_json::json!({"file":file,"bytes":data.len(),"sha256":sha(&data)}));members.push((format!("media-decoder/{file}"),data));
  }
  members.push(("media-decoder/manifest.json".into(),serde_json::to_vec(&serde_json::json!({"files":entries})).unwrap()));if corrupt{members[2].1[0]^=1;}
  let mut zip=zip::ZipWriter::new(Cursor::new(Vec::new()));for(name,data)in members{zip.start_file(name,zip::write::SimpleFileOptions::default()).unwrap();zip.write_all(&data).unwrap();}zip.finish().unwrap().into_inner()
 }
 #[test]fn portable_components_are_verified_before_any_replacement(){
  let root=std::env::temp_dir().join(format!("mijia-decoder-payload-{}",uuid::Uuid::new_v4()));fs::create_dir(&root).unwrap();
  let good=root.join("good");fs::create_dir(&good).unwrap();assert!(extract(&package(false),&good).is_ok());let bad=root.join("bad");fs::create_dir(&bad).unwrap();assert!(extract(&package(true),&bad).is_err());
  assert!(root.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn preflight_rejects_damaged_or_conflicting_packages_before_shutdown() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&root).unwrap();
    let binary = root.join("mijia-desktop.exe");
    fs::write(&binary, b"old").unwrap();
    assert!(preflight(&root, &package(false)).is_ok());
    assert!(preflight(&root, &package(true)).is_err());
    fs::create_dir(root.join(".mijia-desktop-portable")).unwrap();
    assert!(preflight(&root, &package(false)).is_err());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    let job = Job { parent: 0, directory: root.clone(), version: "1.0.1".into(),
        signature: String::new(), previous_sha256: sha(b"old"), restart: true };
    assert!(restart_after_rollback(&job, &issue("rollback")));
    assert!(!restart_after_rollback(&job, &crate::error::AppError::new("updateRollbackIncomplete", "", false)));
    fs::write(binary, b"changed").unwrap();
    assert!(!restart_after_rollback(&job, &issue("rollback")));
    fs::remove_dir_all(root).unwrap();
 }
 #[test]fn decoder_copy_failure_restores_components_and_preserves_old_executable(){
  let root=std::env::temp_dir().join(format!("mijia-decoder-rollback-{}",uuid::Uuid::new_v4()));fs::create_dir(&root).unwrap();fs::write(root.join("mijia-desktop.exe"),b"old executable").unwrap();fs::write(root.join(".mijia-desktop-portable"),b"old marker").unwrap();fs::create_dir_all(root.join("media-decoder/avcodec-63.dll")).unwrap();fs::write(root.join("media-decoder/mijia-media-decoder.exe"),b"old worker").unwrap();
  let job=Job{parent:0,directory:root.clone(),version:"1.0.1".into(),signature:String::new(),previous_sha256:sha(b"old executable"),restart:false};assert!(replace(&job,&package(false)).is_err());assert_eq!(fs::read(root.join("mijia-desktop.exe")).unwrap(),b"old executable");assert_eq!(fs::read(root.join("media-decoder/mijia-media-decoder.exe")).unwrap(),b"old worker");assert_eq!(fs::read(root.join(".mijia-desktop-portable")).unwrap(),b"old marker");
  assert!(root.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));fs::remove_dir_all(root).unwrap();
 }
}
