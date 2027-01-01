//! L3 Native Sidecar Runtime (Architecture Plan Sections 3.2, 4.5, 5.3, 7.1 & ADR-03/04).
//!
//! Enforces:
//! - Target-arch resolution (`runtime.executable["<os>-<arch>"]`) + companion library hashing
//! - Anti-symlink / anti-reparse-point locked validation + real-time SHA-256 verification
//!   (any 1-byte tamper -> `DIGEST_MISMATCH`)
//! - Shadow Copy staging under `<data_dir>/.shadow/<pluginId>/<runUuid>/` for linked dev folders
//!   (zero Windows `.exe`/`.dll` file locks during live rebuilds) + startup orphan sweep
//! - Windows zero-race Job Object custody (`CREATE_SUSPENDED` -> `AssignProcessToJobObject` with
//!   `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` -> `ResumeThread`) and Unix `process_group(0)` (`SIGTERM`
//!   -> `SIGKILL`) guaranteeing zero orphan grandchild processes
//! - 8-byte fixed-header mixed binary framing over stdin/stdout:
//!   - `0x01`: JSON-RPC 2.0 control plane (<= 1 MiB)
//!   - `0x02`: Raw Binary Stream `[channel_id: u32 LE][seq: u32 LE][raw_bytes]` (<= 4 MiB, zero Base64)
//!   - `0x03`: Shared Memory Ring Buffer Descriptor (`Local\MijiaPluginShm.<pluginId>.<ringId>`)
//! - Optional `hardwareRecoveryHook: true` graceful `lifecycle.beforeStop` (2,000ms bounded timeout)
//! - Honest `sidecarBlockedBySecuritySoftware` error mapping for Defender / AV (`225` / `5`)
use super::{
    assets::is_reparse_or_symlink,
    backend::{BackendError, PluginBackend},
    manifest::{
        check_platform_compatibility, is_safe_relative_path, CapabilityKey, HostPlatform,
        PluginManifestV3, RuntimeSpec, SidecarBinary, SidecarElevation, TargetPlatform,
    },
    protocol::{
        decode_frame_header, encode_frame, BinaryStreamPayload, CausalContext,
        DeviceCapabilityDescriptor, FrameError, FrameHeader, FrameType, JsonRpcError, JsonRpcId,
        JsonRpcNotification, JsonRpcRequest, JsonRpcResponse, PluginV3ErrorCode,
        PublishStatePayload, ServiceHandleState, ShmRingDescriptor, BINARY_FRAME_HEADER_LEN,
        JSONRPC_VERSION,
    },
    runtime_js::{
        resolve_allowed_services, resolve_mijia_manifest_flags, BlockActionPayload,
        CardActionPayload, DeltaSink, FaultSink,
    },
    scope::{
        now_ms, CircuitBreaker, DualRateLimiter, EffectScope, LogRing, PluginLogEntry,
        PluginRuntimeStatus, ScopeSnapshot, INBOUND_EVENT_CAPACITY,
    },
    service_seam::ServiceInvokeRequest,
    state_registry::DeviceStateRegistry,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicI64, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::Duration,
};
#[cfg(any(not(windows), test))]
use std::time::Instant;
use tokio::sync::{mpsc, oneshot};

pub const SIDECAR_INIT_TIMEOUT_MS: u64 = 5_000;
pub const SIDECAR_RPC_TIMEOUT_MS: u64 = 5_000;
pub const SIDECAR_BEFORE_STOP_TIMEOUT_MS: u64 = 2_000;
pub const SIDECAR_BINARY_QUEUE_CAPACITY: usize = 256;

/// Optional callback invoked for every validated & rate-limit-admitted `0x02` binary stream frame.
pub type BinaryFrameSink = Arc<dyn Fn(&BinaryStreamPayload) + Send + Sync + 'static>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

impl SidecarError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            blocked_path: None,
            sha256: None,
        }
    }

    pub fn digest_mismatch(message: impl Into<String>) -> Self {
        Self::new("DIGEST_MISMATCH", message)
    }

    pub fn blocked_by_security_software(path: &Path, sha256: &str) -> Self {
        let display = path.to_string_lossy().into_owned();
        Self {
            code: "sidecarBlockedBySecuritySoftware".into(),
            message: format!(
                "安全软件或系统策略拦截了 L3 原生插件进程启动（路径：{display}，SHA-256：{sha256}）。请核实来源后在安全软件中手动决定是否放行。"
            ),
            blocked_path: Some(display),
            sha256: Some(sha256.to_owned()),
        }
    }
}

/// Maps Windows Defender / AV / policy launch errors (`ERROR_VIRUS_INFECTED = 225`,
/// `ERROR_ACCESS_DENIED = 5`) into `sidecarBlockedBySecuritySoftware` with path & SHA-256.
pub fn classify_sidecar_spawn_error(
    raw_os_error: Option<i32>,
    exe_path: &Path,
    sha256: &str,
) -> SidecarError {
    match raw_os_error {
        Some(225) | Some(5) => SidecarError::blocked_by_security_software(exe_path, sha256),
        Some(code) => SidecarError::new(
            "pluginStartFailed",
            format!("无法启动 L3 原生插件进程（系统错误码 {code}）。"),
        ),
        None => SidecarError::new("pluginStartFailed", "无法启动 L3 原生插件进程。"),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryStreamChannelStats {
    pub channel_id: u32,
    pub frames_received: u64,
    pub bytes_received: u64,
    pub last_seq: Option<u32>,
    pub out_of_order_count: u64,
    pub dropped_frames: u64,
    pub rate_limited_frames: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarSecurityInfo {
    pub executable_path: String,
    pub executable_sha256: String,
    pub library_count: usize,
    pub approval_digest: String,
    pub approved: bool,
    pub needs_reapproval: bool,
    pub elevation: SidecarElevation,
    pub hardware_recovery_hook: bool,
}

#[derive(Clone, Default)]
pub struct SidecarSpawnOptions {
    pub use_shadow_copy: bool,
    pub data_dir: PathBuf,
    pub extra_env: Vec<(String, String)>,
    pub binary_sink: Option<BinaryFrameSink>,
}

/// Resolves the target-platform executable spec from a Sidecar manifest.
pub fn resolve_sidecar_binary(
    manifest: &PluginManifestV3,
    target: TargetPlatform,
) -> Result<(&SidecarBinary, SidecarElevation, bool), SidecarError> {
    match &manifest.runtime {
        RuntimeSpec::Sidecar {
            executable,
            elevation,
            hardware_recovery_hook,
        } => {
            let bin = executable.get(&target).ok_or_else(|| {
                SidecarError::new(
                    "pluginUnsupportedPlatform",
                    format!("该 L3 插件缺少当前架构（{}）的可执行文件。", target.as_str()),
                )
            })?;
            Ok((bin, *elevation, *hardware_recovery_hook))
        }
        RuntimeSpec::Js { .. } => Err(SidecarError::new(
            "INVALID_PARAMS",
            "目标插件不是 Sidecar 运行时。",
        )),
    }
}

/// Computes the deterministic SHA-256 approval digest for an L3 Sidecar plugin on `target`.
/// Equals `executable.sha256` directly when no companion libraries are declared, or a sorted
/// composite SHA-256 covering the executable and every companion library when libraries exist.
pub fn compute_sidecar_approval_digest(
    manifest: &PluginManifestV3,
    target: TargetPlatform,
) -> Option<String> {
    let (bin, _, _) = resolve_sidecar_binary(manifest, target).ok()?;
    if bin.libraries.is_empty() {
        return Some(bin.sha256.clone());
    }
    let mut libs: Vec<(&str, &str)> = bin
        .libraries
        .iter()
        .map(|l| (l.path.as_str(), l.sha256.as_str()))
        .collect();
    libs.sort_unstable();
    let mut hasher = Sha256::new();
    hasher.update(b"mijia-sidecar-v3\0");
    hasher.update(bin.path.as_bytes());
    hasher.update(b"=");
    hasher.update(bin.sha256.as_bytes());
    hasher.update(b"\n");
    for (path, sha) in libs {
        hasher.update(path.as_bytes());
        hasher.update(b"=");
        hasher.update(sha.as_bytes());
        hasher.update(b"\n");
    }
    Some(format!("{:x}", hasher.finalize()))
}

pub fn build_sidecar_security_info(
    manifest: &PluginManifestV3,
    target: TargetPlatform,
    approved_sha256: Option<&str>,
) -> Option<SidecarSecurityInfo> {
    let (bin, elevation, hardware_recovery_hook) = resolve_sidecar_binary(manifest, target).ok()?;
    let approval_digest = compute_sidecar_approval_digest(manifest, target)?;
    let approved = approved_sha256.is_some_and(|saved| saved.eq_ignore_ascii_case(&approval_digest));
    let needs_reapproval = approved_sha256.is_some() && !approved;
    Some(SidecarSecurityInfo {
        executable_path: bin.path.clone(),
        executable_sha256: bin.sha256.clone(),
        library_count: bin.libraries.len(),
        approval_digest,
        approved,
        needs_reapproval,
        elevation,
        hardware_recovery_hook,
    })
}

/// Validates every component under `root` against symlinks/reparse points and canonical escape,
/// opens the regular file with shared-read access, and verifies its live SHA-256 digest.
pub fn verify_locked_file_sha256(
    root: &Path,
    rel_path: &str,
    expected_sha256: &str,
) -> Result<(PathBuf, String), SidecarError> {
    if !is_safe_relative_path(rel_path) {
        return Err(SidecarError::digest_mismatch(format!(
            "不安全的 Sidecar 相对路径：{rel_path}"
        )));
    }
    let root_meta = fs::symlink_metadata(root)
        .map_err(|_| SidecarError::digest_mismatch("无法读取 Sidecar 插件根目录元数据。"))?;
    if is_reparse_or_symlink(&root_meta) || !root_meta.is_dir() {
        return Err(SidecarError::digest_mismatch(
            "Sidecar 插件根目录禁止使用符号链接或重解析点。",
        ));
    }

    let mut current = root.to_path_buf();
    for seg in Path::new(rel_path).components() {
        match seg {
            Component::CurDir => continue,
            Component::Normal(part) => {
                current.push(part);
                let meta = fs::symlink_metadata(&current).map_err(|_| {
                    SidecarError::digest_mismatch(format!("Sidecar 文件不存在：{rel_path}"))
                })?;
                if is_reparse_or_symlink(&meta) {
                    return Err(SidecarError::digest_mismatch(format!(
                        "禁止在 Sidecar 路径中使用符号链接或重解析点：{rel_path}"
                    )));
                }
            }
            _ => {
                return Err(SidecarError::digest_mismatch(format!(
                    "非法的 Sidecar 路径组件：{rel_path}"
                )));
            }
        }
    }

    let canonical_root = fs::canonicalize(root)
        .map_err(|_| SidecarError::digest_mismatch("无法规范化 Sidecar 插件根目录。"))?;
    let canonical_file = fs::canonicalize(&current)
        .map_err(|_| SidecarError::digest_mismatch(format!("Sidecar 文件不存在：{rel_path}")))?;
    if !canonical_file.starts_with(&canonical_root) {
        return Err(SidecarError::digest_mismatch(format!(
            "Sidecar 文件路径越界：{rel_path}"
        )));
    }

    let mut file = open_locked_regular_file(&canonical_file)?;
    let actual_sha = hash_open_file(&mut file)?;
    if !actual_sha.eq_ignore_ascii_case(expected_sha256) {
        return Err(SidecarError::digest_mismatch(format!(
            "Sidecar 文件 SHA-256 校验失败（{rel_path}）：期望 {expected_sha256}，实际 {actual_sha}"
        )));
    }
    Ok((canonical_file, actual_sha))
}

/// Validates executable and every declared companion library in `plugin_root`.
pub fn verify_sidecar_package_digests(
    plugin_root: &Path,
    bin: &SidecarBinary,
) -> Result<(PathBuf, Vec<(String, PathBuf)>), SidecarError> {
    let (exe_path, _) = verify_locked_file_sha256(plugin_root, &bin.path, &bin.sha256)?;
    let mut libs = Vec::with_capacity(bin.libraries.len());
    for lib in &bin.libraries {
        let (lib_path, _) = verify_locked_file_sha256(plugin_root, &lib.path, &lib.sha256)?;
        libs.push((lib.path.clone(), lib_path));
    }
    Ok((exe_path, libs))
}

fn open_locked_regular_file(path: &Path) -> Result<File, SidecarError> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|_| {
                SidecarError::digest_mismatch(format!("无法以只读锁定方式打开文件：{}", path.display()))
            })?;
        let meta = file
            .metadata()
            .map_err(|_| SidecarError::digest_mismatch("无法读取锁定文件元数据。"))?;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 || !meta.is_file() {
            return Err(SidecarError::digest_mismatch(
                "禁止加载符号链接、重解析点或非普通文件。",
            ));
        }
        Ok(file)
    }
    #[cfg(not(windows))]
    {
        let meta = fs::symlink_metadata(path)
            .map_err(|_| SidecarError::digest_mismatch("无法读取 Sidecar 文件元数据。"))?;
        if is_reparse_or_symlink(&meta) || !meta.is_file() {
            return Err(SidecarError::digest_mismatch(
                "禁止加载符号链接或非普通文件。",
            ));
        }
        File::open(path)
            .map_err(|_| SidecarError::digest_mismatch(format!("无法打开文件：{}", path.display())))
    }
}

fn hash_open_file(file: &mut File) -> Result<String, SidecarError> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|_| SidecarError::digest_mismatch("读取 Sidecar 文件计算 SHA-256 失败。"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

// ============================================================================
// Shadow Copy Staging & Startup Orphan Cleanup (Section 4.5)
// ============================================================================

pub fn shadow_root(data_dir: &Path) -> PathBuf {
    data_dir.join(".shadow")
}

/// Removes any leftover `<data_dir>/.shadow/<pluginId>/<runUuid>/` directories left behind
/// after a previous host crash or abnormal exit. Returns the number of cleaned directories.
pub fn cleanup_orphan_shadow_dirs(data_dir: &Path) -> usize {
    let root = shadow_root(data_dir);
    let Ok(meta) = fs::symlink_metadata(&root) else {
        return 0;
    };
    if is_reparse_or_symlink(&meta) || !meta.is_dir() {
        return 0;
    }
    let mut cleaned = 0usize;
    let Ok(plugin_dirs) = fs::read_dir(&root) else {
        return 0;
    };
    for entry in plugin_dirs.flatten() {
        let p = entry.path();
        if let Ok(m) = fs::symlink_metadata(&p) {
            if is_reparse_or_symlink(&m) {
                continue;
            }
            if m.is_dir() {
                if let Ok(runs) = fs::read_dir(&p) {
                    for run in runs.flatten() {
                        let rp = run.path();
                        if fs::symlink_metadata(&rp)
                            .is_ok_and(|rm| !is_reparse_or_symlink(&rm) && rm.is_dir())
                            && fs::remove_dir_all(&rp).is_ok()
                        {
                            cleaned += 1;
                        }
                    }
                }
                let _ = fs::remove_dir(&p);
            }
        }
    }
    cleaned
}

fn stage_shadow_copy(
    data_dir: &Path,
    plugin_id: &str,
    plugin_root: &Path,
    bin: &SidecarBinary,
) -> Result<(PathBuf, PathBuf), SidecarError> {
    // 1. Verify source files (zero symlinks, exact SHA-256 match) before copying.
    let (src_exe, src_libs) = verify_sidecar_package_digests(plugin_root, bin)?;

    // 2. Stage into `<data_dir>/.shadow/<pluginId>/<runUuid>/` preserving relative paths.
    let run_dir = shadow_root(data_dir)
        .join(plugin_id)
        .join(uuid::Uuid::new_v4().simple().to_string());
    fs::create_dir_all(&run_dir)
        .map_err(|e| SidecarError::new("pluginStorage", format!("无法创建 Shadow Copy 目录：{e}")))?;

    let copy_one = |src: &Path, rel: &str| -> Result<PathBuf, SidecarError> {
        let dest = run_dir.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                SidecarError::new("pluginStorage", format!("无法创建 Shadow Copy 子目录：{e}"))
            })?;
        }
        fs::copy(src, &dest).map_err(|e| {
            SidecarError::new("pluginStorage", format!("复制 Shadow Copy 文件失败（{rel}）：{e}"))
        })?;
        Ok(dest)
    };

    let stage_res = (|| -> Result<PathBuf, SidecarError> {
        let staged_exe = copy_one(&src_exe, &bin.path)?;
        for (rel, src_lib) in &src_libs {
            let _ = copy_one(src_lib, rel)?;
        }
        // 3. Re-verify SHA-256 directly on the staged shadow files (zero TOCTOU).
        let _ = verify_sidecar_package_digests(&run_dir, bin)?;
        Ok(staged_exe)
    })();

    match stage_res {
        Ok(staged_exe) => Ok((run_dir, staged_exe)),
        Err(err) => {
            let _ = fs::remove_dir_all(&run_dir);
            Err(err)
        }
    }
}

fn remove_shadow_run_dir(run_dir: &Path) {
    // Windows image-section teardown and first-run Defender scans on newly built dev binaries
    // can briefly hold a read handle for ~0.5-1.5s after TerminateJobObject returns.
    // Returns immediately on attempt 0 when unlocked; retries up to 3,000ms otherwise.
    for attempt in 0..60 {
        match fs::remove_dir_all(run_dir) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(_) if attempt < 59 => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break,
        }
    }
    if let Some(parent) = run_dir.parent() {
        let _ = fs::remove_dir(parent);
    }
}

// ============================================================================
// OS Process Custody (Windows Job Object / Unix Process Group)
// ============================================================================

struct SpawnedProcess {
    pid: u32,
    stdin: File,
    stdout: File,
    stderr: File,
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
    #[cfg(windows)]
    process: std::os::windows::io::OwnedHandle,
    #[cfg(unix)]
    child: std::process::Child,
}

#[cfg(windows)]
impl SpawnedProcess {
    fn spawn(
        exe_path: &Path,
        work_dir: &Path,
        sha256: &str,
        env_overrides: &[(String, String)],
    ) -> Result<Self, SidecarError> {
        use std::os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        };
        use std::ptr;
        use windows_sys::Win32::{
            Foundation::{
                CloseHandle, GetLastError, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT,
                INVALID_HANDLE_VALUE,
            },
            Security::SECURITY_ATTRIBUTES,
            System::{
                JobObjects::{
                    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                },
                Pipes::CreatePipe,
                Threading::{
                    CreateProcessW, ResumeThread, TerminateProcess, CREATE_NO_WINDOW,
                    CREATE_SUSPENDED, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
                },
            },
        };

        const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;

        fn to_wide(s: &std::ffi::OsStr) -> Vec<u16> {
            s.encode_wide().chain([0]).collect()
        }

        // 1. Create dedicated Job Object with KILL_ON_JOB_CLOSE.
        let job_raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if job_raw.is_null() || job_raw == INVALID_HANDLE_VALUE {
            return Err(SidecarError::new(
                "pluginStartFailed",
                "无法创建 Windows Job Object 以托管 L3 原生插件进程树。",
            ));
        }
        let job = unsafe { OwnedHandle::from_raw_handle(job_raw) };
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(SidecarError::new(
                "pluginStartFailed",
                "配置 Windows Job Object (KILL_ON_JOB_CLOSE) 失败。",
            ));
        }

        // 2. Create 3 anonymous stdio pipes; disable inheritance on parent ends.
        let make_pipe = |parent_is_write: bool| -> Result<(OwnedHandle, OwnedHandle), SidecarError> {
            let mut sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: ptr::null_mut(),
                bInheritHandle: 1,
            };
            let (mut r, mut w): (HANDLE, HANDLE) = (ptr::null_mut(), ptr::null_mut());
            if unsafe { CreatePipe(&mut r, &mut w, &mut sa, 0) } == 0 {
                return Err(SidecarError::new("pluginStartFailed", "创建 Sidecar 通信管道失败。"));
            }
            let r_owned = unsafe { OwnedHandle::from_raw_handle(r) };
            let w_owned = unsafe { OwnedHandle::from_raw_handle(w) };
            let parent_handle = if parent_is_write {
                w_owned.as_raw_handle()
            } else {
                r_owned.as_raw_handle()
            };
            if unsafe { SetHandleInformation(parent_handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
                return Err(SidecarError::new("pluginStartFailed", "设置管道继承属性失败。"));
            }
            Ok((r_owned, w_owned))
        };

        let (stdin_r, stdin_w) = make_pipe(true)?;
        let (stdout_r, stdout_w) = make_pipe(false)?;
        let (stderr_r, stderr_w) = make_pipe(false)?;

        // 3. Build Unicode environment block (inheriting parent env + explicit overrides).
        let mut env_map: BTreeMap<String, (String, String)> = BTreeMap::new();
        for (k, v) in std::env::vars() {
            env_map.insert(k.to_ascii_uppercase(), (k, v));
        }
        for (k, v) in env_overrides {
            env_map.insert(k.to_ascii_uppercase(), (k.clone(), v.clone()));
        }
        let mut env_block: Vec<u16> = Vec::new();
        for (_, (k, v)) in env_map {
            env_block.extend(k.encode_utf16());
            env_block.push(b'=' as u16);
            env_block.extend(v.encode_utf16());
            env_block.push(0);
        }
        env_block.push(0);

        let app_wide = to_wide(exe_path.as_os_str());
        let mut cmd_wide: Vec<u16> = format!("\"{}\"", exe_path.display())
            .encode_utf16()
            .chain([0])
            .collect();
        let cwd_wide = to_wide(work_dir.as_os_str());

        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdInput = stdin_r.as_raw_handle();
        si.hStdOutput = stdout_w.as_raw_handle();
        si.hStdError = stderr_w.as_raw_handle();
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };

        // 4. Spawn SUSPENDED so Job Object binding completes before line 1 of child execution!
        let created = unsafe {
            CreateProcessW(
                app_wide.as_ptr(),
                cmd_wide.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                1,
                CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                env_block.as_ptr().cast(),
                cwd_wide.as_ptr(),
                &si,
                &mut pi,
            )
        };
        // Drop child pipe ends in parent immediately regardless of CreateProcessW outcome.
        drop(stdin_r);
        drop(stdout_w);
        drop(stderr_w);

        if created == 0 {
            let code = unsafe { GetLastError() } as i32;
            return Err(classify_sidecar_spawn_error(Some(code), exe_path, sha256));
        }

        let process = unsafe { OwnedHandle::from_raw_handle(pi.hProcess) };
        let thread_raw = pi.hThread;
        let assigned = unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) };
        if assigned == 0 {
            unsafe {
                let _ = TerminateProcess(process.as_raw_handle(), 1);
                let _ = CloseHandle(thread_raw);
            }
            return Err(SidecarError::new(
                "pluginStartFailed",
                "无法将 L3 原生插件绑定到 Windows Job Object。",
            ));
        }
        unsafe {
            let _ = ResumeThread(thread_raw);
            let _ = CloseHandle(thread_raw);
        }

        Ok(Self {
            pid: pi.dwProcessId,
            stdin: File::from(stdin_w),
            stdout: File::from(stdout_r),
            stderr: File::from(stderr_r),
            job,
            process,
        })
    }
}

#[cfg(unix)]
impl SpawnedProcess {
    fn spawn(
        exe_path: &Path,
        work_dir: &Path,
        sha256: &str,
        env_overrides: &[(String, String)],
    ) -> Result<Self, SidecarError> {
        use std::os::unix::{
            io::{FromRawFd, IntoRawFd},
            process::CommandExt,
        };
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(exe_path);
        cmd.current_dir(work_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        for (k, v) in env_overrides {
            cmd.env(k, v);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| classify_sidecar_spawn_error(e.raw_os_error(), exe_path, sha256))?;
        let pid = child.id();
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| SidecarError::new("pluginStartFailed", "无法打开 Sidecar stdin。"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| SidecarError::new("pluginStartFailed", "无法打开 Sidecar stdout。"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| SidecarError::new("pluginStartFailed", "无法打开 Sidecar stderr。"))?;
        Ok(Self {
            pid,
            stdin: unsafe { File::from_raw_fd(stdin.into_raw_fd()) },
            stdout: unsafe { File::from_raw_fd(stdout.into_raw_fd()) },
            stderr: unsafe { File::from_raw_fd(stderr.into_raw_fd()) },
            child,
        })
    }
}

// Unix descendants may outlive the leader and keep an inherited descriptor
// open. Never depend solely on EOF to wake a worker during teardown.
#[cfg(unix)]
struct CancelPipe(File, tokio_util::sync::CancellationToken);

#[cfg(unix)]
impl CancelPipe {
    fn new(file: File, cancel: tokio_util::sync::CancellationToken) -> Result<Self, SidecarError> {
        use std::os::fd::AsRawFd;
        let fd = file.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(SidecarError::new("pluginStartFailed", "无法配置 Sidecar 管道。"));
        }
        Ok(Self(file, cancel))
    }

    fn transfer(&mut self, events: libc::c_short, mut op: impl FnMut(&mut File) -> io::Result<usize>) -> io::Result<usize> {
        use std::os::fd::AsRawFd;
        let mut fd = libc::pollfd { fd: self.0.as_raw_fd(), events, revents: 0 };
        while !self.1.is_cancelled() {
            match op(&mut self.0) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if unsafe { libc::poll(&mut fd, 1, 100) } < 0 {
                        let e = io::Error::last_os_error();
                        if e.kind() != io::ErrorKind::Interrupted { return Err(e); }
                    }
                }
                other => return other,
            }
        }
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

#[cfg(unix)]
impl Read for CancelPipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.transfer(libc::POLLIN, |pipe| pipe.read(buf))
    }
}

#[cfg(unix)]
impl Write for CancelPipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.transfer(libc::POLLOUT, |pipe| pipe.write(buf))
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

struct ProcessCustody {
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    #[cfg(windows)]
    process: Option<std::os::windows::io::OwnedHandle>,
    #[cfg(unix)]
    child: Option<std::process::Child>,
    #[cfg_attr(windows, allow(dead_code))]
    pid: u32,
}

impl ProcessCustody {
    fn wait_exit(&mut self, timeout_ms: u32) -> bool {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::{
                Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject,
            };
            self.process.as_ref().is_none_or(|p| unsafe {
                WaitForSingleObject(p.as_raw_handle(), timeout_ms) == WAIT_OBJECT_0
            })
        }
        #[cfg(unix)]
        {
            let Some(child) = self.child.as_mut() else {
                return true;
            };
            let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => return true,
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    _ => return false,
                }
            }
        }
    }

    fn terminate_tree(&mut self) {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::JobObjects::TerminateJobObject;
            if let Some(job) = self.job.as_ref() {
                unsafe {
                    let _ = TerminateJobObject(job.as_raw_handle(), 1);
                }
            }
            let _ = self.wait_exit(2_000);
            self.job = None;
            self.process = None;
        }
        #[cfg(unix)]
        {
            if let Some(mut child) = self.child.take() {
                let group = -(self.pid as i32);
                // A successful wait on the leader says nothing about inherited pipes.
                unsafe { libc::kill(group, libc::SIGTERM); }
                let end = Instant::now() + Duration::from_millis(500);
                loop {
                    let _ = child.try_wait();
                    if unsafe { libc::kill(group, 0) } < 0
                        && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
                        break;
                    }
                    if Instant::now() >= end {
                        unsafe { libc::kill(group, libc::SIGKILL); }
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                let _ = child.wait();
            }
        }
    }
}

impl Drop for ProcessCustody {
    fn drop(&mut self) {
        self.terminate_tree();
    }
}

// ============================================================================
// Sidecar Handle & Async Control/Binary Engine
// ============================================================================

#[derive(Debug)]
enum IncomingFrame {
    Control(Vec<u8>),
    Shm(Vec<u8>),
    Closed(Option<String>),
}

struct OutboundFrame {
    frame_type: FrameType,
    flags: u16,
    payload: Vec<u8>,
}

struct SidecarShared {
    plugin_id: String,
    active_capabilities: Vec<CapabilityKey>,
    allowed_service_provides: Vec<String>,
    allowed_service_uses: Vec<String>,
    mijia_flags: (bool, bool, bool),
    scope: EffectScope,
    logs: LogRing,
    status: Mutex<PluginRuntimeStatus>,
    limiter: Mutex<DualRateLimiter>,
    breaker: Mutex<CircuitBreaker>,
    next_rpc_id: AtomicI64,
    pending_rpcs: Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>,
    binary_stats: Mutex<BTreeMap<u32, BinaryStreamChannelStats>>,
    shm_rings: Mutex<Vec<ShmRingDescriptor>>,
    backend: Arc<dyn PluginBackend>,
    registry: Arc<DeviceStateRegistry>,
    delta_sink: DeltaSink,
    fault_sink: FaultSink,
    out_tx: mpsc::Sender<OutboundFrame>,
    custody: Mutex<ProcessCustody>,
}

impl SidecarShared {
    fn has_cap(&self, cap: CapabilityKey) -> bool {
        self.active_capabilities.contains(&cap)
    }

    async fn call_sidecar_rpc(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        if self.scope.is_cancelled() {
            return Err("Sidecar 运行时已停止或熔断。".into());
        }
        let id = self.next_rpc_id.fetch_add(1, Ordering::Relaxed);
        let req = JsonRpcRequest {
            jsonrpc: JSONRPC_VERSION.into(),
            id: JsonRpcId::Number(id),
            method: method.into(),
            params: Some(params),
        };
        let payload = serde_json::to_vec(&req).map_err(|e| format!("JSON-RPC 编码失败：{e}"))?;
        let (tx, rx) = oneshot::channel();
        self.pending_rpcs.lock().unwrap().insert(id, tx);

        if self
            .out_tx
            .try_send(OutboundFrame {
                frame_type: FrameType::ControlJson,
                flags: 0,
                payload,
            })
            .is_err()
        {
            self.pending_rpcs.lock().unwrap().remove(&id);
            return Err("Sidecar 管道已关闭。".into());
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("Sidecar 进程在响应前退出。".into()),
            Err(_) => {
                self.pending_rpcs.lock().unwrap().remove(&id);
                Err(format!("Sidecar 调用 '{method}' 超时。"))
            }
        }
    }

    fn send_notification_nonblocking(&self, method: &str, params: Value) {
        let notif = JsonRpcNotification {
            jsonrpc: JSONRPC_VERSION.into(),
            method: method.into(),
            params: Some(params),
        };
        if let Ok(payload) = serde_json::to_vec(&notif) {
            let _ = self.out_tx.try_send(OutboundFrame {
                frame_type: FrameType::ControlJson,
                flags: 0,
                payload,
            });
        }
    }

    fn fail_pending_all(&self, reason: &str) {
        let mut pending = self.pending_rpcs.lock().unwrap();
        for (_, tx) in pending.drain() {
            let _ = tx.send(Err(reason.to_owned()));
        }
    }

    async fn trip_circuit(self: &Arc<Self>, code: PluginV3ErrorCode, reason: impl Into<String>) {
        let reason = reason.into();
        let should_emit = {
            let mut st = self.status.lock().unwrap();
            if matches!(*st, PluginRuntimeStatus::Faulted { .. }) {
                false
            } else {
                *st = PluginRuntimeStatus::Faulted {
                    code,
                    reason: reason.clone(),
                    at_ms: now_ms(),
                };
                true
            }
        };
        if should_emit {
            self.logs
                .push("error", &format!("Sidecar 触发熔断（{code:?}）：{reason}"), None);
            let _ = self.scope.dispose();
            self.fail_pending_all(&reason);
            let shared_for_kill = self.clone();
            let _ = tokio::task::spawn_blocking(move || {
                shared_for_kill.custody.lock().unwrap().terminate_tree();
            })
            .await;
            self.backend.file_close_all_for_plugin(&self.plugin_id).await;
            self.backend
                .hardware_release_all_for_plugin(&self.plugin_id)
                .await;
            self.backend.net_close_all_for_plugin(&self.plugin_id).await;
            self.backend.hid_close_all_for_plugin(&self.plugin_id).await;
            self.backend
                .serial_close_all_for_plugin(&self.plugin_id)
                .await;
            self.backend.service_seam().unregister_plugin(&self.plugin_id);
            if let Some(delta) = self.registry.remove_plugin(&self.plugin_id) {
                (self.delta_sink)(delta);
            }
            let st = self.status.lock().unwrap().clone();
            (self.fault_sink)(self.plugin_id.clone(), st);
        }
    }
}

pub struct SidecarPluginHandle {
    plugin_id: String,
    pid: u32,
    hardware_recovery_hook: bool,
    shadow_dir: Option<PathBuf>,
    shared: Arc<SidecarShared>,
    control_task: Option<tokio::task::JoinHandle<()>>,
    binary_task: Option<tokio::task::JoinHandle<()>>,
    reader_thread: Option<JoinHandle<()>>,
    writer_thread: Option<JoinHandle<()>>,
    stderr_thread: Option<JoinHandle<()>>,
}

impl SidecarPluginHandle {
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn shadow_dir(&self) -> Option<&Path> {
        self.shadow_dir.as_deref()
    }

    pub fn status(&self) -> PluginRuntimeStatus {
        self.shared.status.lock().unwrap().clone()
    }

    pub fn logs(&self) -> Vec<PluginLogEntry> {
        self.shared.logs.snapshot()
    }

    pub fn scope_snapshot(&self) -> ScopeSnapshot {
        self.shared.scope.snapshot()
    }

    pub fn register_file_handle(&self, handle_id: String) -> bool {
        self.shared.scope.register_file_handle(handle_id)
    }

    pub fn binary_stats(&self) -> BTreeMap<u32, BinaryStreamChannelStats> {
        self.shared.binary_stats.lock().unwrap().clone()
    }

    pub fn shm_rings(&self) -> Vec<ShmRingDescriptor> {
        self.shared.shm_rings.lock().unwrap().clone()
    }

    pub async fn send_binary_frame(
        &self,
        channel_id: u32,
        seq: u32,
        data: Vec<u8>,
    ) -> Result<(), String> {
        let payload = BinaryStreamPayload {
            channel_id,
            seq,
            data,
        }
        .encode();
        self.shared
            .out_tx
            .send(OutboundFrame {
                frame_type: FrameType::BinaryStream,
                flags: 0,
                payload,
            })
            .await
            .map_err(|_| "Sidecar 通道已关闭。".to_owned())
    }

    async fn call_sidecar(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        self.shared.call_sidecar_rpc(method, params, timeout).await
    }

    pub async fn dispatch_card_action(&self, payload: CardActionPayload) -> Result<(), String> {
        let params = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        let _ = self
            .call_sidecar(
                "card.action",
                params,
                Duration::from_millis(SIDECAR_RPC_TIMEOUT_MS),
            )
            .await?;
        Ok(())
    }

    pub async fn render_detail(&self, device_id: String) -> Result<Value, String> {
        self.call_sidecar(
            "detail.render",
            json!({ "deviceId": device_id }),
            Duration::from_millis(SIDECAR_RPC_TIMEOUT_MS),
        )
        .await
    }

    pub async fn dispatch_block_action(&self, payload: BlockActionPayload) -> Result<(), String> {
        let params = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        let _ = self
            .call_sidecar(
                "block.action",
                params,
                Duration::from_millis(SIDECAR_RPC_TIMEOUT_MS),
            )
            .await?;
        Ok(())
    }

    /// Gracefully stops the Sidecar:
    /// 1. If `hardwareRecoveryHook: true`, sends `lifecycle.beforeStop` and waits up to 2,000ms.
    /// 2. Terminates Windows Job Object / Unix process group (100% zero orphan grandchildren).
    /// 3. Joins I/O threads, disposes `EffectScope`, closes backend handles, removes shadow dir.
    pub async fn shutdown(mut self) -> ScopeSnapshot {
        let mut graceful_ack = false;
        if self.hardware_recovery_hook && !self.shared.scope.is_cancelled() {
            let res = self
                .call_sidecar(
                    "lifecycle.beforeStop",
                    json!({ "reason": "hostStop" }),
                    Duration::from_millis(SIDECAR_BEFORE_STOP_TIMEOUT_MS),
                )
                .await;
            graceful_ack = res.is_ok();
            if let Err(err) = res {
                self.shared.logs.push(
                    "warn",
                    &format!("lifecycle.beforeStop 未在 2,000ms 内完成，准备强制回收进程树：{err}"),
                    None,
                );
            }
        }

        self.shared.scope.token().cancel();
        self.shared.fail_pending_all("Sidecar 正在关闭。");
        {
            let mut st = self.shared.status.lock().unwrap();
            if !matches!(*st, PluginRuntimeStatus::Faulted { .. }) {
                *st = PluginRuntimeStatus::Stopped;
            }
        }

        // Wait briefly for voluntary exit after `beforeStop` ack, then ALWAYS terminate the
        // entire Job Object / process group so zero grandchild processes or inherited pipe handles survive!
        let shared_for_kill = self.shared.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let mut custody = shared_for_kill.custody.lock().unwrap();
            if graceful_ack {
                let _ = custody.wait_exit(200);
            }
            custody.terminate_tree();
        })
        .await;

        if let Some(t) = self.control_task.take() {
            t.abort();
        }
        if let Some(t) = self.binary_task.take() {
            t.abort();
        }

        let reader = self.reader_thread.take();
        let writer = self.writer_thread.take();
        let stderr = self.stderr_thread.take();
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(h) = reader {
                let _ = h.join();
            }
            if let Some(h) = stderr {
                let _ = h.join();
            }
            drop(writer);
        })
        .await;

        let _ = self
            .shared
            .backend
            .file_close_all_for_plugin(&self.plugin_id)
            .await;
        let _ = self
            .shared
            .backend
            .hardware_release_all_for_plugin(&self.plugin_id)
            .await;
        let _ = self
            .shared
            .backend
            .net_close_all_for_plugin(&self.plugin_id)
            .await;
        let _ = self
            .shared
            .backend
            .hid_close_all_for_plugin(&self.plugin_id)
            .await;
        let _ = self
            .shared
            .backend
            .serial_close_all_for_plugin(&self.plugin_id)
            .await;
        self.shared
            .backend
            .service_seam()
            .unregister_plugin(&self.plugin_id);
        if let Some(delta) = self.shared.registry.remove_plugin(&self.plugin_id) {
            (self.shared.delta_sink)(delta);
        }
        let snap = self.shared.scope.dispose();

        if let Some(run_dir) = self.shadow_dir.take() {
            let _ = tokio::task::spawn_blocking(move || remove_shadow_run_dir(&run_dir)).await;
        }
        snap
    }
}

/// Validates platform & SHA-256 digests, stages Shadow Copy if linked, spawns OS-custodied
/// L3 Sidecar process, and completes `lifecycle.init` handshake over 8-byte framed `0x01` JSON-RPC.
pub async fn spawn_sidecar_plugin(
    manifest: PluginManifestV3,
    plugin_root: PathBuf,
    platform: HostPlatform,
    backend: Arc<dyn PluginBackend>,
    registry: Arc<DeviceStateRegistry>,
    delta_sink: DeltaSink,
    fault_sink: FaultSink,
    options: SidecarSpawnOptions,
) -> Result<SidecarPluginHandle, SidecarError> {
    let report = check_platform_compatibility(&manifest, &platform).map_err(|err| {
        SidecarError::new(
            err.code,
            format!("当前平台（{}）不兼容该 L3 插件。", platform.target.as_str()),
        )
    })?;
    let (bin, elevation, hardware_recovery_hook) =
        resolve_sidecar_binary(&manifest, platform.target)?;
    if elevation == SidecarElevation::Admin {
        return Err(SidecarError::new(
            "PERMISSION_DENIED",
            "需要管理员提权的 L3 原生插件必须通过显式提权通道启动，当前版本仅支持普通用户权限 Sidecar。",
        ));
    }

    let plugin_id = manifest.id.clone();
    let expected_sha = bin.sha256.clone();

    // Validate digests and optionally stage Shadow Copy off the async executor thread.
    let stage_root = plugin_root.clone();
    let stage_bin = bin.clone();
    let stage_data_dir = options.data_dir.clone();
    let stage_plugin_id = plugin_id.clone();
    let use_shadow = options.use_shadow_copy;

    let (shadow_dir, launch_dir, exe_path) = tokio::task::spawn_blocking(move || {
        if use_shadow {
            let (run_dir, staged_exe) =
                stage_shadow_copy(&stage_data_dir, &stage_plugin_id, &stage_root, &stage_bin)?;
            Ok::<_, SidecarError>((Some(run_dir.clone()), run_dir, staged_exe))
        } else {
            let (verified_exe, _) = verify_sidecar_package_digests(&stage_root, &stage_bin)?;
            Ok::<_, SidecarError>((None, stage_root, verified_exe))
        }
    })
    .await
    .map_err(|_| SidecarError::new("pluginStartFailed", "Sidecar 预检任务异常。"))??;

    // Assemble environment variables.
    let mut env_overrides = vec![
        ("MIJIA_PLUGIN_ID".to_owned(), plugin_id.clone()),
        ("MIJIA_PLUGIN_VERSION".to_owned(), manifest.version.clone()),
        ("MIJIA_PLUGIN_HOST_VERSION".to_owned(), platform.host_version.clone()),
        ("MIJIA_PLUGIN_TARGET".to_owned(), platform.target.as_str().to_owned()),
        ("MIJIA_PLUGIN_PROTOCOL".to_owned(), "v3-framed".to_owned()),
    ];
    env_overrides.extend(options.extra_env);

    // Spawn OS process inside Job Object / process group.
    let spawn_exe = exe_path.clone();
    let spawn_cwd = launch_dir.clone();
    let spawn_sha = expected_sha.clone();
    let spawned = tokio::task::spawn_blocking(move || {
        SpawnedProcess::spawn(&spawn_exe, &spawn_cwd, &spawn_sha, &env_overrides)
    })
    .await
    .map_err(|_| SidecarError::new("pluginStartFailed", "Sidecar 拉起线程异常。"))?;

    let spawned = match spawned {
        Ok(proc) => proc,
        Err(err) => {
            if let Some(run_dir) = shadow_dir {
                let _ = tokio::task::spawn_blocking(move || remove_shadow_run_dir(&run_dir)).await;
            }
            return Err(err);
        }
    };

    let pid = spawned.pid;
    let stdin_file = spawned.stdin;
    let stdout_file = spawned.stdout;
    let stderr_file = spawned.stderr;
    let custody = ProcessCustody {
        #[cfg(windows)]
        job: Some(spawned.job),
        #[cfg(windows)]
        process: Some(spawned.process),
        #[cfg(unix)]
        child: Some(spawned.child),
        pid,
    };

    let (out_tx, mut out_rx) = mpsc::channel::<OutboundFrame>(INBOUND_EVENT_CAPACITY);
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<IncomingFrame>(INBOUND_EVENT_CAPACITY);
    let (bin_tx, bin_rx) = mpsc::channel::<BinaryStreamPayload>(SIDECAR_BINARY_QUEUE_CAPACITY);

    let (allowed_service_provides, allowed_service_uses) = resolve_allowed_services(&manifest);
    let mijia_flags = resolve_mijia_manifest_flags(&manifest);
    let shared = Arc::new(SidecarShared {
        plugin_id: plugin_id.clone(),
        active_capabilities: report.active_capabilities.clone(),
        allowed_service_provides,
        allowed_service_uses,
        mijia_flags,
        scope: EffectScope::new(plugin_id.clone()),
        logs: LogRing::default(),
        status: Mutex::new(PluginRuntimeStatus::Running),
        limiter: Mutex::new(DualRateLimiter::default()),
        breaker: Mutex::new(CircuitBreaker::default()),
        next_rpc_id: AtomicI64::new(1),
        pending_rpcs: Mutex::new(HashMap::new()),
        binary_stats: Mutex::new(BTreeMap::new()),
        shm_rings: Mutex::new(Vec::new()),
        backend,
        registry,
        delta_sink,
        fault_sink,
        out_tx,
        custody: Mutex::new(custody),
    });

    #[cfg(unix)]
    let (stdin_file, stdout_file, stderr_file) = (
        CancelPipe::new(stdin_file, shared.scope.token())?,
        CancelPipe::new(stdout_file, shared.scope.token())?,
        CancelPipe::new(stderr_file, shared.scope.token())?,
    );

    // Writer thread: encodes 8-byte fixed header + payload directly onto Sidecar stdin.
    let writer_logs = shared.logs.clone();
    let writer_thread = std::thread::Builder::new()
        .name(format!("plugin-sc-tx-{plugin_id}"))
        .spawn(move || {
            let mut writer = io::BufWriter::new(stdin_file);
            while let Some(frame) = out_rx.blocking_recv() {
                match encode_frame(frame.frame_type, frame.flags, &frame.payload) {
                    Ok(bytes) => {
                        if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        writer_logs.push(
                            "warn",
                            &format!("跳过超限出站帧：{err:?}"),
                            None,
                        );
                    }
                }
            }
        })
        .map_err(|_| SidecarError::new("pluginStartFailed", "无法创建 Sidecar 写入线程。"))?;

    // Stderr capture thread -> structured LogRing.
    let stderr_logs = shared.logs.clone();
    let stderr_thread = std::thread::Builder::new()
        .name(format!("plugin-sc-err-{plugin_id}"))
        .spawn(move || {
            let reader = BufReader::new(stderr_file);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    stderr_logs.push("warn", trimmed, None);
                }
            }
        })
        .map_err(|_| SidecarError::new("pluginStartFailed", "无法创建 Sidecar 日志采集线程。"))?;

    // Reader thread: reads 8-byte fixed header frames off Sidecar stdout and demuxes
    // `0x01` (control), `0x02` (raw binary stream), `0x03` (SHM descriptor) without blocking control!
    let reader_shared = shared.clone();
    let reader_thread = std::thread::Builder::new()
        .name(format!("plugin-sc-rx-{plugin_id}"))
        .spawn(move || {
            let mut reader = BufReader::with_capacity(64 * 1024, stdout_file);
            let mut hdr_buf = [0u8; BINARY_FRAME_HEADER_LEN];
            loop {
                if let Err(err) = reader.read_exact(&mut hdr_buf) {
                    let msg = (err.kind() != io::ErrorKind::UnexpectedEof)
                        .then(|| format!("读取 Sidecar 帧头失败：{err}"));
                    let _ = ctrl_tx.blocking_send(IncomingFrame::Closed(msg));
                    break;
                }
                let header: FrameHeader = match decode_frame_header(&hdr_buf) {
                    Ok(h) => h,
                    Err(err) => {
                        let _ = ctrl_tx.blocking_send(IncomingFrame::Closed(Some(format!(
                            "非法 Sidecar 二进制帧头：{err:?}"
                        ))));
                        break;
                    }
                };
                let mut body = vec![0u8; header.payload_len as usize];
                if let Err(err) = reader.read_exact(&mut body) {
                    let _ = ctrl_tx.blocking_send(IncomingFrame::Closed(Some(format!(
                        "读取 Sidecar 帧载荷失败：{err}"
                    ))));
                    break;
                }
                match header.frame_type {
                    FrameType::ControlJson => {
                        if ctrl_tx.blocking_send(IncomingFrame::Control(body)).is_err() {
                            break;
                        }
                    }
                    FrameType::BinaryStream => match BinaryStreamPayload::decode(&body) {
                        Ok(stream_frame) => {
                            let ch_id = stream_frame.channel_id;
                            let allowed = reader_shared.limiter.lock().unwrap().take_binary().is_ok();
                            if !allowed {
                                let mut stats = reader_shared.binary_stats.lock().unwrap();
                                let entry = stats.entry(ch_id).or_insert_with(|| {
                                    BinaryStreamChannelStats {
                                        channel_id: ch_id,
                                        ..Default::default()
                                    }
                                });
                                entry.rate_limited_frames += 1;
                                let tripped = reader_shared.breaker.lock().unwrap().record_rate_limit();
                                if tripped {
                                    let _ = ctrl_tx.blocking_send(IncomingFrame::Closed(Some(
                                        "二进制数据面触发限流熔断。".into(),
                                    )));
                                    break;
                                }
                                continue;
                            }
                            if bin_tx.try_send(stream_frame).is_err() {
                                reader_shared.scope.record_dropped_event();
                                let mut stats = reader_shared.binary_stats.lock().unwrap();
                                let entry = stats.entry(ch_id).or_insert_with(|| {
                                    BinaryStreamChannelStats {
                                        channel_id: ch_id,
                                        ..Default::default()
                                    }
                                });
                                entry.dropped_frames += 1;
                            }
                        }
                        Err(FrameError::MalformedBinaryStream) | Err(_) => {
                            reader_shared.logs.push("warn", "收到格式错误的 0x02 二进制流帧。", None);
                        }
                    },
                    FrameType::ShmDescriptor => {
                        if ctrl_tx.blocking_send(IncomingFrame::Shm(body)).is_err() {
                            break;
                        }
                    }
                }
            }
        })
        .map_err(|_| SidecarError::new("pluginStartFailed", "无法创建 Sidecar 读取线程。"))?;

    // Binary stream consumer task: tracks monotonic seq, byte totals, and invokes optional sink.
    let bin_shared = shared.clone();
    let binary_sink = options.binary_sink;
    let binary_task = tokio::spawn(async move {
        let mut rx = bin_rx;
        while let Some(frame) = rx.recv().await {
            {
                let mut stats = bin_shared.binary_stats.lock().unwrap();
                let entry = stats
                    .entry(frame.channel_id)
                    .or_insert_with(|| BinaryStreamChannelStats {
                        channel_id: frame.channel_id,
                        ..Default::default()
                    });
                if let Some(prev) = entry.last_seq {
                    if frame.seq != prev.wrapping_add(1) {
                        entry.out_of_order_count += 1;
                    }
                }
                entry.frames_received += 1;
                entry.bytes_received = entry.bytes_received.saturating_add(frame.data.len() as u64);
                entry.last_seq = Some(frame.seq);
            }
            if let Some(sink) = binary_sink.as_ref() {
                sink(&frame);
            }
        }
    });

    // Control-plane JSON-RPC 2.0 & `0x03` SHM descriptor dispatch task.
    let ctrl_shared = shared.clone();
    let control_task = tokio::spawn(async move {
        run_control_loop(ctrl_shared, ctrl_rx).await;
    });

    let handle = SidecarPluginHandle {
        plugin_id: plugin_id.clone(),
        pid,
        hardware_recovery_hook,
        shadow_dir,
        shared,
        control_task: Some(control_task),
        binary_task: Some(binary_task),
        reader_thread: Some(reader_thread),
        writer_thread: Some(writer_thread),
        stderr_thread: Some(stderr_thread),
    };

    // Perform mandatory `lifecycle.init` handshake.
    let init_params = json!({
        "pluginId": manifest.id,
        "version": manifest.version,
        "platform": platform,
        "activeCapabilities": report.active_capabilities,
        "hardwareRecoveryHook": hardware_recovery_hook,
    });
    if let Err(err) = handle
        .call_sidecar(
            "lifecycle.init",
            init_params,
            Duration::from_millis(SIDECAR_INIT_TIMEOUT_MS),
        )
        .await
    {
        let _ = handle.shutdown().await;
        return Err(SidecarError::new(
            "pluginStartFailed",
            format!("L3 Sidecar lifecycle.init 握手失败：{err}"),
        ));
    }

    Ok(handle)
}

async fn run_control_loop(shared: Arc<SidecarShared>, mut rx: mpsc::Receiver<IncomingFrame>) {
    while let Some(frame) = rx.recv().await {
        match frame {
            IncomingFrame::Control(bytes) => {
                let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
                    shared.logs.push("warn", "收到无效 UTF-8/JSON 的 0x01 控制帧。", None);
                    continue;
                };
                // Distinguish JSON-RPC Response (has `id` + `result`/`error`, no `method`)
                // vs Request (has `id` + `method`) vs Notification (has `method`, no `id`).
                if val.get("method").is_none() && val.get("id").is_some() {
                    if let Ok(resp) = serde_json::from_value::<JsonRpcResponse>(val) {
                        if let JsonRpcId::Number(num_id) = resp.id {
                            if let Some(tx) = shared.pending_rpcs.lock().unwrap().remove(&num_id) {
                                let res = match resp.error {
                                    Some(err) => Err(err.message),
                                    None => Ok(resp.result.unwrap_or(Value::Null)),
                                };
                                let _ = tx.send(res);
                            }
                        }
                    }
                    continue;
                }

                let method = match val.get("method").and_then(Value::as_str) {
                    Some(m) => m.to_owned(),
                    None => continue,
                };
                let id_opt = val
                    .get("id")
                    .and_then(|v| serde_json::from_value::<JsonRpcId>(v.clone()).ok());
                let params = val.get("params").cloned().unwrap_or(Value::Null);

                // Layer 3 control-plane rate limiting + Layer 4 in-flight permit.
                if shared.limiter.lock().unwrap().take_control().is_err() {
                    let tripped = shared.breaker.lock().unwrap().record_rate_limit();
                    if let Some(id) = id_opt {
                        send_rpc_error(
                            &shared.out_tx,
                            id,
                            -32029,
                            Some(PluginV3ErrorCode::RateLimited),
                            "控制面 RPC 频率超出限制。",
                        )
                        .await;
                    }
                    if tripped {
                        shared
                            .trip_circuit(
                                PluginV3ErrorCode::CircuitOpen,
                                "10 秒内触发限流超过 20 次，Sidecar 已自动熔断。",
                            )
                            .await;
                        break;
                    }
                    continue;
                }

                let permit = match shared.scope.try_acquire_inflight() {
                    Ok(p) => p,
                    Err(code) => {
                        if let Some(id) = id_opt {
                            send_rpc_error(
                                &shared.out_tx,
                                id,
                                -32030,
                                Some(code),
                                "并发在途 RPC 已达上限（32）。",
                            )
                            .await;
                        }
                        continue;
                    }
                };

                let task_shared = shared.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let result = dispatch_sidecar_host_rpc(&task_shared, &method, params).await;
                    if let Some(id) = id_opt {
                        match result {
                            Ok(val) => send_rpc_result(&task_shared.out_tx, id, val).await,
                            Err((code, msg)) => {
                                send_rpc_error(&task_shared.out_tx, id, -32000, code, &msg).await
                            }
                        }
                    }
                });
            }
            IncomingFrame::Shm(bytes) => match serde_json::from_slice::<ShmRingDescriptor>(&bytes) {
                Ok(desc) => match desc.validate(&shared.plugin_id) {
                    Ok(()) => {
                        shared.logs.push(
                            "info",
                            &format!(
                                "已验证共享内存环形缓冲区描述符：{} ({} bytes)",
                                desc.mapping_name, desc.capacity_bytes
                            ),
                            None,
                        );
                        let mut rings = shared.shm_rings.lock().unwrap();
                        if !rings.iter().any(|r| r.ring_id == desc.ring_id) && rings.len() < 8 {
                            rings.push(desc);
                        }
                    }
                    Err(code) => {
                        shared.logs.push(
                            "error",
                            &format!(
                                "拒绝非法的 0x03 共享内存描述符（{code:?}）：{}",
                                desc.mapping_name
                            ),
                            None,
                        );
                    }
                },
                Err(err) => {
                    shared.logs.push(
                        "warn",
                        &format!("无法解析 0x03 共享内存描述符：{err}"),
                        None,
                    );
                }
            },
            IncomingFrame::Closed(err_msg) => {
                let already_stopped = matches!(
                    *shared.status.lock().unwrap(),
                    PluginRuntimeStatus::Stopped | PluginRuntimeStatus::Faulted { .. }
                );
                if !already_stopped {
                    let reason = err_msg.unwrap_or_else(|| "Sidecar 进程意外退出。".into());
                    shared
                        .trip_circuit(PluginV3ErrorCode::CircuitOpen, reason)
                        .await;
                }
                break;
            }
        }
    }
}

async fn send_rpc_result(tx: &mpsc::Sender<OutboundFrame>, id: JsonRpcId, result: Value) {
    let resp = JsonRpcResponse {
        jsonrpc: JSONRPC_VERSION.into(),
        id,
        result: Some(result),
        error: None,
    };
    if let Ok(payload) = serde_json::to_vec(&resp) {
        let _ = tx
            .send(OutboundFrame {
                frame_type: FrameType::ControlJson,
                flags: 0,
                payload,
            })
            .await;
    }
}

async fn send_rpc_error(
    tx: &mpsc::Sender<OutboundFrame>,
    id: JsonRpcId,
    code: i32,
    error_code: Option<PluginV3ErrorCode>,
    message: &str,
) {
    let resp = JsonRpcResponse {
        jsonrpc: JSONRPC_VERSION.into(),
        id,
        result: None,
        error: Some(JsonRpcError {
            code,
            message: message.to_owned(),
            error_code,
            data: None,
        }),
    };
    if let Ok(payload) = serde_json::to_vec(&resp) {
        let _ = tx
            .send(OutboundFrame {
                frame_type: FrameType::ControlJson,
                flags: 0,
                payload,
            })
            .await;
    }
}

fn map_backend_err(err: BackendError) -> (Option<PluginV3ErrorCode>, String) {
    let code = match err.code.as_str() {
        "PERMISSION_DENIED" => Some(PluginV3ErrorCode::PermissionDenied),
        "INVALID_PARAMS" => Some(PluginV3ErrorCode::InvalidParams),
        "DEVICE_NOT_FOUND" => Some(PluginV3ErrorCode::DeviceNotFound),
        "RATE_LIMITED" => Some(PluginV3ErrorCode::RateLimited),
        "TOO_MANY_INFLIGHT" => Some(PluginV3ErrorCode::TooManyInflight),
        "BUS_CONTENTION" => Some(PluginV3ErrorCode::BusContention),
        "INVALID_SERVICE_NAMESPACE" => Some(PluginV3ErrorCode::InvalidServiceNamespace),
        "SERVICE_ALREADY_PROVIDED" => Some(PluginV3ErrorCode::ServiceAlreadyProvided),
        "SERVICE_SUSPENDED" => Some(PluginV3ErrorCode::ServiceSuspended),
        "SERVICE_CYCLE_DETECTED" => Some(PluginV3ErrorCode::ServiceCycleDetected),
        "CAUSAL_LOOP_DETECTED" => Some(PluginV3ErrorCode::CausalLoopDetected),
        "FORBIDDEN_HOST_PORT" => Some(PluginV3ErrorCode::ForbiddenHostPort),
        _ => None,
    };
    (code, format!("{}: {}", err.code, err.message))
}

async fn dispatch_sidecar_host_rpc(
    shared: &Arc<SidecarShared>,
    method: &str,
    params: Value,
) -> Result<Value, (Option<PluginV3ErrorCode>, String)> {
    let pid = &shared.plugin_id;
    match method {
        "log" => {
            let level = params.get("level").and_then(Value::as_str).unwrap_or("info");
            let message = params.get("message").and_then(Value::as_str).unwrap_or("");
            let fields = params.get("fields").cloned();
            shared.logs.push(level, message, fields);
            Ok(json!({ "ok": true }))
        }
        "devices.register" => {
            let desc: DeviceCapabilityDescriptor = serde_json::from_value(params).map_err(|e| {
                (
                    Some(PluginV3ErrorCode::InvalidParams),
                    format!("无效的设备描述符：{e}"),
                )
            })?;
            let dev_id = desc.device_id.clone();
            let card_id = format!(
                "{}{}:{}",
                crate::widget_layout::PLUGIN_CARD_PREFIX,
                pid,
                dev_id
            );
            let delta = shared
                .registry
                .register_device(pid, desc)
                .map_err(|code| (Some(code), format!("设备注册失败：{code:?}")))?;
            shared.scope.register_device(dev_id);
            if let Some(d) = delta {
                (shared.delta_sink)(d);
            }
            Ok(json!({ "cardId": card_id }))
        }
        "devices.publishState" => {
            let device_id = params
                .get("deviceId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 deviceId".into()))?;
            let state_val = params
                .get("state")
                .cloned()
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 state".into()))?;
            let payload: PublishStatePayload = serde_json::from_value(state_val).map_err(|e| {
                (
                    Some(PluginV3ErrorCode::InvalidParams),
                    format!("无效的 publishState 载荷：{e}"),
                )
            })?;
            let delta = shared
                .registry
                .publish_state(pid, device_id, payload)
                .map_err(|code| (Some(code), format!("状态发布失败：{code:?}")))?;
            if let Some(d) = delta {
                (shared.delta_sink)(d);
            }
            Ok(json!({ "ok": true }))
        }
        "devices.unregister" => {
            let device_id = params
                .get("deviceId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 deviceId".into()))?;
            shared.scope.unregister_device(device_id);
            if let Some(d) = shared.registry.remove_device(pid, device_id) {
                (shared.delta_sink)(d);
            }
            Ok(json!({ "ok": true }))
        }
        "storage.get" => {
            if !shared.has_cap(CapabilityKey::Storage) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 storage 权限。".into()));
            }
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 key".into()))?;
            let val = shared
                .backend
                .storage_get(pid, key)
                .await
                .map_err(map_backend_err)?;
            Ok(val.unwrap_or(Value::Null))
        }
        "storage.set" => {
            if !shared.has_cap(CapabilityKey::Storage) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 storage 权限。".into()));
            }
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 key".into()))?;
            let value = params.get("value").cloned().unwrap_or(Value::Null);
            shared
                .backend
                .storage_set(pid, key, value)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "storage.delete" => {
            if !shared.has_cap(CapabilityKey::Storage) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 storage 权限。".into()));
            }
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 key".into()))?;
            shared
                .backend
                .storage_delete(pid, key)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "storage.getSecret" => {
            if !shared.has_cap(CapabilityKey::Storage) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 storage 权限。".into()));
            }
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 key".into()))?;
            let val = shared
                .backend
                .storage_get_secret(pid, key)
                .await
                .map_err(map_backend_err)?;
            Ok(val.map(Value::String).unwrap_or(Value::Null))
        }
        "storage.setSecret" => {
            if !shared.has_cap(CapabilityKey::Storage) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 storage 权限。".into()));
            }
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 key".into()))?;
            let value = params
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少字符串 value".into()))?;
            shared
                .backend
                .storage_set_secret(pid, key, value.to_owned())
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "storage.deleteSecret" => {
            if !shared.has_cap(CapabilityKey::Storage) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 storage 权限。".into()));
            }
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 key".into()))?;
            shared
                .backend
                .storage_delete_secret(pid, key)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "telemetry.read" => {
            if !shared.has_cap(CapabilityKey::Telemetry) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 telemetry 权限。".into()));
            }
            let metrics: Vec<String> = params
                .get("metrics")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let readings = shared
                .backend
                .telemetry_read(pid, metrics)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(readings).map_err(|e| (None, e.to_string()))
        }
        "telemetry.hostInfo" => {
            if !shared.has_cap(CapabilityKey::Telemetry) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 telemetry 权限。".into()));
            }
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 key".into()))?;
            let info = shared
                .backend
                .telemetry_host_info(pid, key.to_owned())
                .await
                .map_err(map_backend_err)?;
            Ok(info.map(Value::String).unwrap_or(Value::Null))
        }
        "display.getRefreshRates" => {
            if !shared.has_cap(CapabilityKey::HardwareDisplay) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 hardware.display 权限。".into(),
                ));
            }
            let snap = shared
                .backend
                .display_get_refresh_rates(pid)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(snap).map_err(|e| (None, e.to_string()))
        }
        "display.listMonitors" => {
            if !shared.has_cap(CapabilityKey::HardwareDisplay) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 hardware.display 权限。".into(),
                ));
            }
            let mons = shared
                .backend
                .display_list_monitors(pid)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(mons).map_err(|e| (None, e.to_string()))
        }
        "display.setRefreshRate" => {
            if !shared.has_cap(CapabilityKey::HardwareDisplay) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 hardware.display 权限。".into(),
                ));
            }
            let hz = params
                .get("hz")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效 hz".into()))?;
            shared
                .backend
                .display_set_refresh_rate(pid, hz)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "display.getBrightness" => {
            if !shared.has_cap(CapabilityKey::HardwareDisplay) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 hardware.display 权限。".into(),
                ));
            }
            let monitor_id = params
                .get("monitorId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 monitorId".into()))?;
            let info = shared
                .backend
                .display_get_brightness(pid, monitor_id)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(info).map_err(|e| (None, e.to_string()))
        }
        "display.setBrightness" => {
            if !shared.has_cap(CapabilityKey::HardwareDisplay) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 hardware.display 权限。".into(),
                ));
            }
            let monitor_id = params
                .get("monitorId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 monitorId".into()))?;
            let value = params
                .get("value")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效亮度 value".into()))?;
            shared
                .backend
                .display_set_brightness(pid, monitor_id, value)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "display.getInputSource" => {
            if !shared.has_cap(CapabilityKey::HardwareDisplay) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 hardware.display 权限。".into(),
                ));
            }
            let monitor_id = params
                .get("monitorId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 monitorId".into()))?;
            let info = shared
                .backend
                .display_get_input_source(pid, monitor_id)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(info).map_err(|e| (None, e.to_string()))
        }
        "display.setInputSource" => {
            if !shared.has_cap(CapabilityKey::HardwareDisplay) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 hardware.display 权限。".into(),
                ));
            }
            let monitor_id = params
                .get("monitorId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 monitorId".into()))?;
            let code = params
                .get("code")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效输入源 code".into()))?;
            shared
                .backend
                .display_set_input_source(pid, monitor_id, code)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "hardware.status" => {
            if !(shared.has_cap(CapabilityKey::HardwareGpu)
                || shared.has_cap(CapabilityKey::HardwareFans)
                || shared.has_cap(CapabilityKey::HardwareWmi))
            {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 L2 硬件控制权限。".into(),
                ));
            }
            let status = shared
                .backend
                .hardware_status(pid)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(status).map_err(|e| (None, e.to_string()))
        }
        "hardware.listGpus" => {
            if !shared.has_cap(CapabilityKey::HardwareGpu) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 hardware.gpu 权限。".into(),
                ));
            }
            let gpus = shared
                .backend
                .hardware_list_gpus(pid)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(gpus).map_err(|e| (None, e.to_string()))
        }
        "hardware.acquireLease" => {
            let bus = params
                .get("bus")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 bus".into()))?;
            let physical_id = params
                .get("physicalId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 physicalId".into()))?;
            let required = match bus {
                "gpu" => CapabilityKey::HardwareGpu,
                "motherboard-pwm" | "fans" => CapabilityKey::HardwareFans,
                "wmi" | "ec" | "smbus" => CapabilityKey::HardwareWmi,
                _ => return Err((Some(PluginV3ErrorCode::InvalidParams), "不支持的 bus".into())),
            };
            if !shared.has_cap(required) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    format!("未声明 {bus} 对应硬件权限。"),
                ));
            }
            let receipt = shared
                .backend
                .hardware_acquire_lease(pid, bus, physical_id)
                .await
                .map_err(map_backend_err)?;
            shared.scope.register_hardware_lease(receipt.lease_id.clone());
            serde_json::to_value(receipt).map_err(|e| (None, e.to_string()))
        }
        "hardware.heartbeatLease" => {
            let lease_id = params
                .get("leaseId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 leaseId".into()))?;
            let epoch = shared
                .backend
                .hardware_heartbeat_lease(pid, lease_id)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "powerEpoch": epoch }))
        }
        "hardware.releaseLease" => {
            let lease_id = params
                .get("leaseId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 leaseId".into()))?;
            shared.scope.unregister_hardware_lease(lease_id);
            shared
                .backend
                .hardware_release_lease(pid, lease_id)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "hardware.setGpuPower" => {
            if !shared.has_cap(CapabilityKey::HardwareGpu) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 hardware.gpu 权限。".into()));
            }
            let lease_id = params
                .get("leaseId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 leaseId".into()))?;
            let watts = params
                .get("watts")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效 watts".into()))?;
            let out = shared
                .backend
                .hardware_set_gpu_power(pid, lease_id, watts)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(out).map_err(|e| (None, e.to_string()))
        }
        "hardware.setGpuTempLimit" => {
            if !shared.has_cap(CapabilityKey::HardwareGpu) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 hardware.gpu 权限。".into()));
            }
            let lease_id = params
                .get("leaseId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 leaseId".into()))?;
            let celsius = params
                .get("celsius")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效 celsius".into()))?;
            let out = shared
                .backend
                .hardware_set_gpu_temp_limit(pid, lease_id, celsius)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(out).map_err(|e| (None, e.to_string()))
        }
        "hardware.setGpuFan" => {
            if !shared.has_cap(CapabilityKey::HardwareGpu) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 hardware.gpu 权限。".into()));
            }
            let lease_id = params
                .get("leaseId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 leaseId".into()))?;
            let fan = params
                .get("fan")
                .and_then(Value::as_u64)
                .and_then(|v| u8::try_from(v).ok())
                .unwrap_or(0);
            let mode = params
                .get("mode")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 mode".into()))?;
            let percent = params
                .get("percent")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok());
            let out = shared
                .backend
                .hardware_set_gpu_fan(pid, lease_id, fan, mode, percent)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(out).map_err(|e| (None, e.to_string()))
        }
        "hardware.setMotherboardPwm" => {
            if !shared.has_cap(CapabilityKey::HardwareFans) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 hardware.fans 权限。".into()));
            }
            let lease_id = params
                .get("leaseId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 leaseId".into()))?;
            let chip_id = params
                .get("chipId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 chipId".into()))?;
            let channel = params
                .get("channel")
                .and_then(Value::as_u64)
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效 channel".into()))?;
            let percent = params
                .get("percent")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效 percent".into()))?;
            let out = shared
                .backend
                .hardware_set_motherboard_pwm(pid, lease_id, chip_id, channel, percent)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(out).map_err(|e| (None, e.to_string()))
        }
        "hardware.wmiWrite" => {
            if !shared.has_cap(CapabilityKey::HardwareWmi) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 hardware.wmi 权限。".into()));
            }
            let lease_id = params
                .get("leaseId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 leaseId".into()))?;
            let namespace = params
                .get("namespace")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 namespace".into()))?;
            let channel = params
                .get("channel")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 channel".into()))?;
            let value = params.get("value").cloned().unwrap_or(Value::Null);
            let out = shared
                .backend
                .hardware_wmi_write(pid, lease_id, namespace, channel, value)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(out).map_err(|e| (None, e.to_string()))
        }
        "files.readChunk" => {
            if !shared.has_cap(CapabilityKey::Files) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 files 权限。".into()));
            }
            let handle_id = params
                .get("handleId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 handleId".into()))?;
            let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0);
            let length = params
                .get("length")
                .and_then(Value::as_u64)
                .unwrap_or(64 * 1024) as usize;
            let bytes = shared
                .backend
                .file_read_chunk(pid, handle_id, offset, length)
                .await
                .map_err(map_backend_err)?;
            // Deliver chunk as a raw `0x02` binary stream frame on reserved channel 0xFFFF_FF01
            // AND return metadata in JSON-RPC reply (zero Base64!).
            static FILE_SEQ: AtomicU64 = AtomicU64::new(1);
            let seq = FILE_SEQ.fetch_add(1, Ordering::Relaxed) as u32;
            let len = bytes.len();
            let stream_payload = BinaryStreamPayload {
                channel_id: 0xFFFF_FF01,
                seq,
                data: bytes,
            }
            .encode();
            let _ = shared
                .out_tx
                .send(OutboundFrame {
                    frame_type: FrameType::BinaryStream,
                    flags: 0,
                    payload: stream_payload,
                })
                .await;
            Ok(json!({ "channelId": 0xFFFF_FF01u32, "seq": seq, "length": len }))
        }
        "files.close" => {
            if !shared.has_cap(CapabilityKey::Files) {
                return Err((Some(PluginV3ErrorCode::PermissionDenied), "未声明 files 权限。".into()));
            }
            let handle_id = params
                .get("handleId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 handleId".into()))?;
            shared.scope.unregister_file_handle(handle_id);
            shared
                .backend
                .file_close(pid, handle_id)
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "services.provide" => {
            if !shared.has_cap(CapabilityKey::Services) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 services 权限。".into(),
                ));
            }
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 name".into()))?;
            if !shared.allowed_service_provides.iter().any(|s| s == name) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "manifest.permissions.services.provide 未声明该服务。".into(),
                ));
            }
            let version = params
                .get("version")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 version".into()))?;
            let methods: Vec<String> = params
                .get("methods")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let weak_shared = Arc::downgrade(shared);
            let invoker = Arc::new(move |req: ServiceInvokeRequest| {
                let weak = weak_shared.clone();
                Box::pin(async move {
                    let Some(sh) = weak.upgrade() else {
                        return Err(BackendError::new("SERVICE_SUSPENDED", "Sidecar 服务提供方已停止。"));
                    };
                    sh.call_sidecar_rpc(
                        "services.invoke",
                        json!({
                            "serviceName": req.service_name,
                            "method": req.method,
                            "params": req.params,
                            "callerPluginId": req.caller_plugin_id,
                            "causal": req.causal,
                            "callStack": req.call_stack,
                        }),
                        Duration::from_millis(req.timeout_ms),
                    )
                    .await
                    .map_err(|e| BackendError::new("SERVICE_ERROR", e))
                }) as super::backend::BoxFuture<'static, Result<Value, BackendError>>
            });
            shared
                .backend
                .service_seam()
                .provide(pid, name, version, methods, invoker)
                .map_err(map_backend_err)?;
            shared.scope.register_service_provide(name.to_owned());
            Ok(json!({ "ok": true }))
        }
        "services.unprovide" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 name".into()))?;
            shared.scope.unregister_service_provide(name);
            shared.backend.service_seam().unprovide(pid, name);
            Ok(json!({ "ok": true }))
        }
        "services.use" => {
            if !shared.has_cap(CapabilityKey::Services) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 services 权限。".into(),
                ));
            }
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 name".into()))?;
            if !shared.allowed_service_uses.iter().any(|s| s == name) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "manifest.permissions.services.use 未声明该服务。".into(),
                ));
            }
            let version_req = params
                .get("versionReq")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 versionReq".into()))?;
            let weak_shared = Arc::downgrade(shared);
            let listener = Arc::new(
                move |handle_id: &str, state: ServiceHandleState, provider: Option<String>| {
                    if let Some(sh) = weak_shared.upgrade() {
                        let st = match state {
                            ServiceHandleState::Available => "available",
                            ServiceHandleState::Suspended => "suspended",
                        };
                        sh.send_notification_nonblocking(
                            "services.stateChanged",
                            json!({
                                "handleId": handle_id,
                                "state": st,
                                "providerPluginId": provider,
                            }),
                        );
                    }
                },
            );
            let receipt = shared
                .backend
                .service_seam()
                .use_service(pid, name, version_req, listener)
                .map_err(map_backend_err)?;
            shared.scope.register_service_use(receipt.handle_id.clone());
            serde_json::to_value(receipt).map_err(|e| (None, e.to_string()))
        }
        "services.call" => {
            if !shared.has_cap(CapabilityKey::Services) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 services 权限。".into(),
                ));
            }
            let handle_id = params
                .get("handleId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 handleId".into()))?;
            let method = params
                .get("method")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 method".into()))?;
            let call_params = params.get("params").cloned().unwrap_or(Value::Null);
            let timeout_ms = params.get("timeoutMs").and_then(Value::as_u64);
            let call_stack = params.get("callStack").and_then(Value::as_array).map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            });
            let causal = params
                .get("causal")
                .filter(|v| !v.is_null())
                .and_then(|v| serde_json::from_value::<CausalContext>(v.clone()).ok());
            shared
                .backend
                .service_seam()
                .call(pid, handle_id, method, call_params, timeout_ms, call_stack, causal)
                .await
                .map_err(map_backend_err)
        }
        "services.release" => {
            let handle_id = params
                .get("handleId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 handleId".into()))?;
            shared.scope.unregister_service_use(handle_id);
            shared.backend.service_seam().release_handle(pid, handle_id);
            Ok(json!({ "ok": true }))
        }
        "notify.send" => {
            if !shared.has_cap(CapabilityKey::Notify) {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "未声明 notify 权限。".into(),
                ));
            }
            let title = params
                .get("title")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 title".into()))?;
            let body = params
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("");
            shared
                .backend
                .notify_send(pid, title.to_owned(), body.to_owned())
                .await
                .map_err(map_backend_err)?;
            Ok(json!({ "ok": true }))
        }
        "mijia.readProperties" => {
            if !shared.has_cap(CapabilityKey::Mijia) || !shared.mijia_flags.0 {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "插件未声明 mijia.read 权限。".into(),
                ));
            }
            let home_id = params
                .get("homeId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 homeId".into()))?;
            let requests: Vec<super::mijia_bridge::MijiaPropertyReadRequest> =
                serde_json::from_value(params.get("requests").cloned().unwrap_or(Value::Null))
                    .map_err(|_| (Some(PluginV3ErrorCode::InvalidParams), "requests 格式无效".into()))?;
            let rows = shared
                .backend
                .mijia_read_properties(pid, home_id, requests)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(rows).map_err(|e| (None, e.to_string()))
        }
        "mijia.setProperty" => {
            if !shared.has_cap(CapabilityKey::Mijia) || !shared.mijia_flags.1 {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "插件未声明 mijia.write 权限。".into(),
                ));
            }
            let home_id = params
                .get("homeId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 homeId".into()))?;
            let did = params
                .get("did")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 did".into()))?;
            let siid = params
                .get("siid")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效 siid".into()))?;
            let piid = params
                .get("piid")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少有效 piid".into()))?;
            let value = params.get("value").cloned().unwrap_or(Value::Null);
            let causal = params
                .get("causal")
                .filter(|v| !v.is_null())
                .and_then(|v| serde_json::from_value::<CausalContext>(v.clone()).ok());
            let causal = shared.backend.service_seam().enforce_monotonic_causal(pid, causal);
            let out = shared
                .backend
                .mijia_set_property(pid, home_id, did, siid, piid, value, causal)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(out).map_err(|e| (None, e.to_string()))
        }
        "mijia.runScene" => {
            if !shared.has_cap(CapabilityKey::Mijia) || !shared.mijia_flags.2 {
                return Err((
                    Some(PluginV3ErrorCode::PermissionDenied),
                    "插件未声明 mijia.scenes 权限。".into(),
                ));
            }
            let home_id = params
                .get("homeId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 homeId".into()))?;
            let scene_id = params
                .get("sceneId")
                .and_then(Value::as_str)
                .ok_or_else(|| (Some(PluginV3ErrorCode::InvalidParams), "缺少 sceneId".into()))?;
            let causal = params
                .get("causal")
                .filter(|v| !v.is_null())
                .and_then(|v| serde_json::from_value::<CausalContext>(v.clone()).ok());
            let causal = shared.backend.service_seam().enforce_monotonic_causal(pid, causal);
            let out = shared
                .backend
                .mijia_run_scene(pid, home_id, scene_id, causal)
                .await
                .map_err(map_backend_err)?;
            serde_json::to_value(out).map_err(|e| (None, e.to_string()))
        }
        _ => Err((
            Some(PluginV3ErrorCode::InvalidParams),
            format!("不支持的宿主方法：{method}"),
        )),
    }
}

/// Helper for sending JSON-RPC notifications (unused warning suppression / extensibility).
#[allow(dead_code)]
pub fn encode_notification_frame(method: &str, params: Option<Value>) -> Result<Vec<u8>, FrameError> {
    let notif = JsonRpcNotification {
        jsonrpc: JSONRPC_VERSION.into(),
        method: method.into(),
        params,
    };
    let body = serde_json::to_vec(&notif).map_err(|_| FrameError::MalformedBinaryStream)?;
    encode_frame(FrameType::ControlJson, 0, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_v3::manifest::{
        PackageKind, PermissionsSpec, PlatformSelector, SidecarLibrary,
    };

    #[cfg(unix)]
    #[test]
    fn teardown_after_leader_exit_closes_pipes_held_by_term_ignoring_child() {
        use std::{os::unix::process::CommandExt, process::{Command, Stdio}};
        let mut leader = Command::new("sh")
            .args(["-c", "trap '' TERM; sleep 10 & echo ready"])
            .process_group(0).stdout(Stdio::piped()).spawn().unwrap();
        let mut out = BufReader::new(leader.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "ready");
        let mut group = ProcessCustody { pid: leader.id(), child: Some(leader) };
        assert!(group.wait_exit(1000));
        let start = Instant::now();
        group.terminate_tree();
        assert_eq!(out.read(&mut [0]).unwrap(), 0);
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn classifies_windows_defender_and_access_denied_into_security_software_error() {
        let exe = Path::new("bin/helper.exe");
        let sha = "a".repeat(64);
        let virus = classify_sidecar_spawn_error(Some(225), exe, &sha);
        assert_eq!(virus.code, "sidecarBlockedBySecuritySoftware");
        assert_eq!(virus.blocked_path.as_deref(), Some("bin/helper.exe"));
        assert_eq!(virus.sha256.as_deref(), Some(sha.as_str()));

        let denied = classify_sidecar_spawn_error(Some(5), exe, &sha);
        assert_eq!(denied.code, "sidecarBlockedBySecuritySoftware");
        assert_eq!(denied.sha256.as_deref(), Some(sha.as_str()));

        let other = classify_sidecar_spawn_error(Some(2), exe, &sha);
        assert_eq!(other.code, "pluginStartFailed");
    }

    #[test]
    fn digest_verification_rejects_single_byte_tamper_on_exe_or_companion_dll() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("bin")).unwrap();
        let exe_bytes = b"MZ-fake-sidecar-exe-payload-v1";
        let dll_bytes = b"MZ-fake-companion-dll-payload-v1";
        fs::write(dir.path().join("bin/app.exe"), exe_bytes).unwrap();
        fs::write(dir.path().join("bin/helper.dll"), dll_bytes).unwrap();

        let exe_sha = format!("{:x}", Sha256::digest(exe_bytes));
        let dll_sha = format!("{:x}", Sha256::digest(dll_bytes));
        let bin = SidecarBinary {
            path: "bin/app.exe".into(),
            sha256: exe_sha,
            libraries: vec![SidecarLibrary {
                path: "bin/helper.dll".into(),
                sha256: dll_sha,
            }],
        };
        assert!(verify_sidecar_package_digests(dir.path(), &bin).is_ok());

        // Tamper 1 byte in companion DLL -> MUST reject with DIGEST_MISMATCH!
        let mut tampered_dll = dll_bytes.to_vec();
        tampered_dll[0] ^= 0x01;
        fs::write(dir.path().join("bin/helper.dll"), tampered_dll).unwrap();
        let err = verify_sidecar_package_digests(dir.path(), &bin).unwrap_err();
        assert_eq!(err.code, "DIGEST_MISMATCH");

        // Restore DLL, tamper 1 byte in executable -> MUST reject with DIGEST_MISMATCH!
        fs::write(dir.path().join("bin/helper.dll"), dll_bytes).unwrap();
        let mut tampered_exe = exe_bytes.to_vec();
        tampered_exe[0] ^= 0x01;
        fs::write(dir.path().join("bin/app.exe"), tampered_exe).unwrap();
        let err2 = verify_sidecar_package_digests(dir.path(), &bin).unwrap_err();
        assert_eq!(err2.code, "DIGEST_MISMATCH");
    }

    #[test]
    fn cleanup_orphan_shadow_dirs_sweeps_leftovers_from_previous_crashes() {
        let data = tempfile::tempdir().unwrap();
        let orphan1 = shadow_root(data.path()).join("demo.sidecar").join("run-aaa");
        let orphan2 = shadow_root(data.path()).join("demo.sidecar").join("run-bbb");
        fs::create_dir_all(&orphan1).unwrap();
        fs::create_dir_all(&orphan2).unwrap();
        fs::write(orphan1.join("stale.exe"), b"stale").unwrap();
        fs::write(orphan2.join("stale.exe"), b"stale").unwrap();

        let cleaned = cleanup_orphan_shadow_dirs(data.path());
        assert_eq!(cleaned, 2);
        assert!(!orphan1.exists());
        assert!(!orphan2.exists());
    }

    #[test]
    fn approval_digest_changes_when_either_exe_or_companion_library_changes() {
        let mut bins = BTreeMap::new();
        bins.insert(
            TargetPlatform::WindowsX64,
            SidecarBinary {
                path: "bin/app.exe".into(),
                sha256: "a".repeat(64),
                libraries: vec![SidecarLibrary {
                    path: "bin/dep.dll".into(),
                    sha256: "b".repeat(64),
                }],
            },
        );
        let mut m = PluginManifestV3 {
            api_version: 3,
            id: "demo.sidecar".into(),
            name: "Demo".into(),
            version: "1.0.0".into(),
            description: None,
            author: None,
            homepage: None,
            license: None,
            min_host: "0.1.10".into(),
            icon: None,
            platforms: vec![PlatformSelector::WindowsX64],
            runtime: RuntimeSpec::Sidecar {
                executable: bins,
                elevation: SidecarElevation::User,
                hardware_recovery_hook: true,
            },
            permissions: PermissionsSpec::default(),
            optional_permissions: PermissionsSpec::default(),
        };
        let d1 = compute_sidecar_approval_digest(&m, TargetPlatform::WindowsX64).unwrap();
        if let RuntimeSpec::Sidecar { executable, .. } = &mut m.runtime {
            executable.get_mut(&TargetPlatform::WindowsX64).unwrap().libraries[0].sha256 =
                "c".repeat(64);
        }
        let d2 = compute_sidecar_approval_digest(&m, TargetPlatform::WindowsX64).unwrap();
        assert_ne!(d1, d2);

        let info = build_sidecar_security_info(&m, TargetPlatform::WindowsX64, Some(&d1)).unwrap();
        assert!(!info.approved);
        assert!(info.needs_reapproval);
        let _ = PackageKind::Installer;
    }

    #[cfg(windows)]
    mod phase3b_live_sidecar_stress_tests {
        use super::*;
        use crate::plugin_v3::{
            backend::MockPluginBackend,
            manifest::PackageKind,
            protocol::BlockNode,
            store::read_manifest_from_dir,
            PluginV3Host,
        };
        use std::sync::atomic::AtomicUsize;

        fn ensure_compiled_sidecar_exe() -> &'static PathBuf {
            static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
            BUILT.get_or_init(|| {
                let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap()
                    .join("plugins")
                    .join("sidecar-rgb-screen-v3");
                let status = std::process::Command::new("cargo")
                    .args(["build", "--release", "--offline"])
                    .current_dir(&crate_dir)
                    .status()
                    .expect("cargo build benchmark sidecar");
                assert!(status.success(), "building benchmark sidecar failed");
                let exe = crate_dir
                    .join("target")
                    .join("release")
                    .join("mijia-sidecar-rgb-screen.exe");
                assert!(exe.is_file(), "compiled sidecar binary missing");
                exe
            })
        }

        /// Stages a clean temporary plugin directory containing the freshly built benchmark
        /// sidecar executable and pinned SHA-256 (zero compiled `.exe` committed to Git).
        fn stage_benchmark_sidecar_plugin() -> tempfile::TempDir {
            let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join("plugins")
                .join("sidecar-rgb-screen-v3");
            let built_exe = ensure_compiled_sidecar_exe();
            let tmp = tempfile::tempdir().unwrap();
            fs::create_dir_all(tmp.path().join("bin")).unwrap();
            fs::create_dir_all(tmp.path().join("assets")).unwrap();
            let dst_exe = tmp
                .path()
                .join("bin")
                .join("mijia-sidecar-rgb-screen-windows-x64.exe");
            fs::copy(built_exe, &dst_exe).unwrap();
            fs::copy(
                src_dir.join("assets").join("rgb-screen.png"),
                tmp.path().join("assets").join("rgb-screen.png"),
            )
            .unwrap();
            let sha = format!("{:x}", Sha256::digest(fs::read(&dst_exe).unwrap()));
            let mut manifest_val: Value =
                serde_json::from_str(&fs::read_to_string(src_dir.join("plugin.json")).unwrap())
                    .unwrap();
            manifest_val["runtime"]["executable"]["windows-x64"]["sha256"] = Value::String(sha);
            fs::write(
                tmp.path().join("plugin.json"),
                serde_json::to_string_pretty(&manifest_val).unwrap(),
            )
            .unwrap();
            tmp
        }

        fn is_windows_process_alive(pid: u32) -> bool {
            use windows_sys::Win32::{
                Foundation::{CloseHandle, WAIT_TIMEOUT},
                Storage::FileSystem::SYNCHRONIZE,
                System::Threading::{OpenProcess, WaitForSingleObject},
            };
            let h = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
            if h.is_null() {
                return false;
            }
            let alive = unsafe { WaitForSingleObject(h, 0) } == WAIT_TIMEOUT;
            unsafe {
                CloseHandle(h);
            }
            alive
        }

        #[test]
        fn locked_verification_rejects_ntfs_junction_in_sidecar_path() {
            let base = std::env::temp_dir().join(format!(
                "mijia-sc-junction-{}",
                uuid::Uuid::new_v4().simple()
            ));
            let real_bin = base.join("real_bin");
            let plugin_root = base.join("plugin");
            let link_bin = plugin_root.join("bin");
            fs::create_dir_all(&real_bin).unwrap();
            fs::create_dir_all(&plugin_root).unwrap();
            let payload = b"sidecar-payload-bytes";
            fs::write(real_bin.join("app.exe"), payload).unwrap();
            let sha = format!("{:x}", Sha256::digest(payload));

            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link_bin.to_string_lossy(),
                    &real_bin.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J failed");

            let err = verify_locked_file_sha256(&plugin_root, "bin/app.exe", &sha).unwrap_err();
            assert_eq!(err.code, "DIGEST_MISMATCH");

            let _ = std::process::Command::new("cmd")
                .args(["/C", "rmdir", &link_bin.to_string_lossy()])
                .status();
            let _ = fs::remove_dir_all(&base);
        }

        #[tokio::test]
        async fn sidecar_60hz_binary_stream_zero_loss_nonblocking_control_and_shm_validation() {
            let staged_plugin = stage_benchmark_sidecar_plugin();
            let plugin_dir = staged_plugin.path().to_path_buf();
            let manifest = read_manifest_from_dir(&plugin_dir).unwrap();
            let data_dir = tempfile::tempdir().unwrap();
            let host_platform =
                HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
            let backend = Arc::new(MockPluginBackend::from_fixture(Default::default()));
            let registry = Arc::new(DeviceStateRegistry::new());
            let deltas = Arc::new(Mutex::new(Vec::new()));
            let delta_sink = {
                let d = deltas.clone();
                Arc::new(move |delta| d.lock().unwrap().push(delta))
            };

            let received_seqs = Arc::new(Mutex::new(Vec::<u32>::new()));
            let bad_payloads = Arc::new(AtomicUsize::new(0));
            let sink: BinaryFrameSink = {
                let seqs = received_seqs.clone();
                let bad = bad_payloads.clone();
                Arc::new(move |frame: &BinaryStreamPayload| {
                    if frame.channel_id == 1 {
                        seqs.lock().unwrap().push(frame.seq);
                        // Verify raw zero-Base64 deterministic RGB565 payload bytes!
                        let seed = (frame.seq & 0xFF) as u8;
                        let ok = frame.data.len() == 4096
                            && frame.data[0] == seed
                            && frame.data[4095] == seed.wrapping_add(255);
                        if !ok {
                            bad.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                })
            };

            let handle = spawn_sidecar_plugin(
                manifest,
                plugin_dir,
                host_platform,
                backend,
                registry.clone(),
                delta_sink,
                Arc::new(|_, _| {}),
                SidecarSpawnOptions {
                    use_shadow_copy: true,
                    data_dir: data_dir.path().to_path_buf(),
                    extra_env: vec![
                        ("MIJIA_SIDECAR_TEST_STREAM_FRAMES".into(), "120".into()),
                        ("MIJIA_SIDECAR_TEST_STREAM_INTERVAL_MS".into(), "16".into()),
                        ("MIJIA_SIDECAR_TEST_FRAME_BYTES".into(), "4096".into()),
                    ],
                    binary_sink: Some(sink),
                },
            )
            .await
            .expect("benchmark sidecar must start cleanly");

            // Concurrently while 120 frames stream at 60Hz over `0x02`, exercise control plane `0x01` + `0x03`!
            let detail_raw = handle.render_detail("rgb-screen-main".into()).await.unwrap();
            let blocks: Vec<BlockNode> = serde_json::from_value(detail_raw).unwrap();
            assert!(blocks.len() >= 7);

            handle
                .dispatch_card_action(CardActionPayload {
                    device_id: "rgb-screen-main".into(),
                    action: "setBrightness".into(),
                    value: Some(json!(65)),
                })
                .await
                .unwrap();
            handle
                .dispatch_block_action(BlockActionPayload {
                    device_id: "rgb-screen-main".into(),
                    block_id: "rgb-mode".into(),
                    action: "setMode".into(),
                    value: Some(json!("screen")),
                    file_handle: None,
                })
                .await
                .unwrap();
            // Valid `0x03` Local\ SHM descriptor accepted; invalid Global\ SHM descriptor rejected!
            handle
                .dispatch_block_action(BlockActionPayload {
                    device_id: "rgb-screen-main".into(),
                    block_id: "stream-stats".into(),
                    action: "announceShm".into(),
                    value: None,
                    file_handle: None,
                })
                .await
                .unwrap();
            handle
                .dispatch_block_action(BlockActionPayload {
                    device_id: "rgb-screen-main".into(),
                    block_id: "stream-stats".into(),
                    action: "announceInvalidShm".into(),
                    value: None,
                    file_handle: None,
                })
                .await
                .unwrap();

            // Wait until all 120 60Hz frames finish arriving (2s nominal + buffer).
            let deadline = Instant::now() + Duration::from_secs(6);
            while Instant::now() < deadline {
                let count = handle
                    .binary_stats()
                    .get(&1)
                    .map(|s| s.frames_received)
                    .unwrap_or(0);
                if count >= 120 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }

            let stats = handle.binary_stats();
            let ch1 = stats.get(&1).expect("channel 1 stats present");
            assert_eq!(ch1.frames_received, 120);
            assert_eq!(ch1.bytes_received, 120 * 4096);
            assert_eq!(ch1.last_seq, Some(120));
            assert_eq!(ch1.out_of_order_count, 0);
            assert_eq!(ch1.dropped_frames, 0);
            assert_eq!(ch1.rate_limited_frames, 0);
            assert_eq!(bad_payloads.load(Ordering::Relaxed), 0);
            let seqs = received_seqs.lock().unwrap().clone();
            assert_eq!(seqs, (1u32..=120).collect::<Vec<_>>());

            // Verify card snapshot reflected live control updates while streaming!
            let card = registry
                .card_snapshot("@plugin:mijia.sidecar-rgb-screen:rgb-screen-main")
                .expect("sidecar device card registered");
            assert_eq!(card.subtitle, "副屏动画 | 60 fps | 亮度 65%");

            // Verify 0x03 SHM validation kept ONLY valid Local\ ring and rejected Global\.
            let rings = handle.shm_rings();
            assert_eq!(rings.len(), 1);
            assert_eq!(
                rings[0].mapping_name,
                r"Local\MijiaPluginShm.mijia.sidecar-rgb-screen.framebuf"
            );

            let shadow_path = handle.shadow_dir().unwrap().to_path_buf();
            assert!(shadow_path.is_dir());

            let final_scope = handle.shutdown().await;
            assert!(final_scope.is_zero_leaks());
            assert!(!shadow_path.exists(), "shadow dir must be removed on shutdown");
            assert!(registry.all_cards().is_empty());
        }

        #[tokio::test]
        async fn shadow_copy_allows_live_overwrite_and_host_enforces_l3_approval_and_orphan_sweep() {
            let data_dir = tempfile::tempdir().unwrap();
            // Pre-seed an orphan `.shadow/` directory simulating a previous crash.
            let orphan_dir = shadow_root(data_dir.path())
                .join("stale.sidecar")
                .join("crashed-run-001");
            fs::create_dir_all(&orphan_dir).unwrap();
            fs::write(orphan_dir.join("old.exe"), b"stale").unwrap();

            let host_platform =
                HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
            let backend = Arc::new(MockPluginBackend::from_fixture(Default::default()));
            let host = Arc::new(
                PluginV3Host::new(host_platform, data_dir.path().to_path_buf(), backend).unwrap(),
            );
            // Host startup MUST automatically sweep orphan `.shadow/` directories!
            assert!(!orphan_dir.exists());

            // Copy benchmark sidecar into a mutable temp linked folder.
            let src_dir = stage_benchmark_sidecar_plugin();
            let exe_rel = "bin/mijia-sidecar-rgb-screen-windows-x64.exe";
            let dst_exe = src_dir.path().join(exe_rel);

            let v1_sha = format!("{:x}", Sha256::digest(fs::read(&dst_exe).unwrap()));
            let plugin_id = "mijia.sidecar-rgb-screen";

            // 1. Linking an L3 Sidecar MUST default to `enabled = false` and `approved = false`.
            let linked = host
                .link_directory(src_dir.path().to_path_buf())
                .await
                .unwrap();
            assert!(!linked.enabled);
            assert_eq!(linked.status, PluginRuntimeStatus::Stopped);
            let sc = linked.sidecar.expect("sidecar security metadata present");
            assert!(!sc.approved);
            assert_eq!(sc.approval_digest, v1_sha);

            // 2. Enabling or starting BEFORE high-risk confirmation MUST fail with PERMISSION_DENIED.
            assert_eq!(
                host.set_enabled(plugin_id, true).await.unwrap_err().kind,
                "PERMISSION_DENIED"
            );
            assert_eq!(
                host.start_plugin(plugin_id).await.unwrap_err().kind,
                "PERMISSION_DENIED"
            );

            // 3. Typing wrong pluginId in approval MUST fail with PERMISSION_DENIED.
            assert_eq!(
                host.approve_sidecar(plugin_id, "wrong.id", &v1_sha)
                    .await
                    .unwrap_err()
                    .kind,
                "PERMISSION_DENIED"
            );

            // 4. Exact pluginId + matching SHA-256 approves and starts Sidecar v1 via Shadow Copy!
            let approved = host
                .approve_sidecar(plugin_id, plugin_id, &v1_sha)
                .await
                .unwrap();
            assert!(approved.enabled);
            assert_eq!(approved.status, PluginRuntimeStatus::Running);
            assert!(approved.sidecar.as_ref().unwrap().approved);

            // 5. WHILE v1 IS RUNNING: overwrite the source binary directly (ZERO Windows file lock!).
            // Appending trailing PE overlay bytes produces a valid executable with a brand-new SHA-256.
            let mut v2_bytes = fs::read(&dst_exe).unwrap();
            v2_bytes.extend_from_slice(b"MIJIA_SHADOW_RELOAD_V2_OVERLAY");
            fs::write(&dst_exe, &v2_bytes)
                .expect("Source exe MUST NOT be file-locked on Windows while Shadow Copy runs");
            let v2_sha = format!("{:x}", Sha256::digest(&v2_bytes));
            assert_ne!(v1_sha, v2_sha);

            let manifest_v1_text = fs::read_to_string(src_dir.path().join("plugin.json")).unwrap();
            let manifest_v2_text = manifest_v1_text.replace(&v1_sha, &v2_sha);
            fs::write(src_dir.path().join("plugin.json"), manifest_v2_text).unwrap();

            // 6. Reloading after SHA-256 changed MUST revoke old approval & require re-confirmation!
            let reload_err = host.reload_plugin(plugin_id).await.unwrap_err();
            assert_eq!(reload_err.kind, "PERMISSION_DENIED");

            // 7. Re-approving with v2's SHA-256 starts v2 cleanly in a new shadow dir!
            let v2_summary = host
                .approve_sidecar(plugin_id, plugin_id, &v2_sha)
                .await
                .unwrap();
            assert!(v2_summary.enabled);
            assert_eq!(v2_summary.status, PluginRuntimeStatus::Running);
            let blocks = host
                .render_detail("@plugin:mijia.sidecar-rgb-screen:rgb-screen-main")
                .await
                .unwrap();
            assert!(blocks.len() >= 7);

            // 8. Host shutdown terminates Sidecar and leaves ZERO `.shadow/` subdirectories!
            host.shutdown().await;
            let plugin_shadow = shadow_root(data_dir.path()).join(plugin_id);
            let leftover: Vec<PathBuf> = fs::read_dir(&plugin_shadow)
                .ok()
                .map(|it| it.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            assert!(
                !plugin_shadow.exists(),
                "zero residual shadow directories expected after shutdown; leftover={leftover:?}"
            );
        }

        #[tokio::test]
        async fn job_object_kills_grandchild_tree_and_enforces_2s_before_stop_timeout() {
            let staged_plugin = stage_benchmark_sidecar_plugin();
            let plugin_dir = staged_plugin.path().to_path_buf();
            let manifest = read_manifest_from_dir(&plugin_dir).unwrap();
            let data_dir = tempfile::tempdir().unwrap();
            let host_platform =
                HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");

            // Part A: Normal shutdown with grandchild spawned -> Job Object kills entire tree!
            let handle = spawn_sidecar_plugin(
                manifest.clone(),
                plugin_dir.clone(),
                host_platform.clone(),
                Arc::new(MockPluginBackend::from_fixture(Default::default())),
                Arc::new(DeviceStateRegistry::new()),
                Arc::new(|_| {}),
                Arc::new(|_, _| {}),
                SidecarSpawnOptions {
                    use_shadow_copy: true,
                    data_dir: data_dir.path().to_path_buf(),
                    extra_env: vec![("MIJIA_SIDECAR_TEST_SPAWN_CHILD".into(), "1".into())],
                    binary_sink: None,
                },
            )
            .await
            .unwrap();

            // Wait briefly for grandchild PID log line.
            let mut grandchild_pid = None;
            let wait_deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < wait_deadline {
                grandchild_pid = handle.logs().into_iter().find_map(|entry| {
                    entry
                        .message
                        .strip_prefix("spawned_child_pid:")
                        .and_then(|s| s.parse::<u32>().ok())
                });
                if grandchild_pid.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let child_pid = grandchild_pid.expect("sidecar must report spawned grandchild PID");
            let sidecar_pid = handle.pid();
            assert!(is_windows_process_alive(sidecar_pid));
            assert!(is_windows_process_alive(child_pid));

            let scope_a = handle.shutdown().await;
            assert!(scope_a.is_zero_leaks());
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(
                !is_windows_process_alive(sidecar_pid),
                "sidecar process must exit cleanly"
            );
            assert!(
                !is_windows_process_alive(child_pid),
                "Job Object MUST terminate spawned grandchild process (zero orphans!)"
            );

            // Part B: Hanging `lifecycle.beforeStop` MUST time out at 2,000ms and force-kill tree!
            let hang_handle = spawn_sidecar_plugin(
                manifest,
                plugin_dir,
                host_platform,
                Arc::new(MockPluginBackend::from_fixture(Default::default())),
                Arc::new(DeviceStateRegistry::new()),
                Arc::new(|_| {}),
                Arc::new(|_, _| {}),
                SidecarSpawnOptions {
                    use_shadow_copy: true,
                    data_dir: data_dir.path().to_path_buf(),
                    extra_env: vec![
                        ("MIJIA_SIDECAR_TEST_SPAWN_CHILD".into(), "1".into()),
                        ("MIJIA_SIDECAR_TEST_HANG_STOP".into(), "1".into()),
                    ],
                    binary_sink: None,
                },
            )
            .await
            .unwrap();

            let mut hang_child_pid = None;
            let wait_deadline2 = Instant::now() + Duration::from_secs(2);
            while Instant::now() < wait_deadline2 {
                hang_child_pid = hang_handle.logs().into_iter().find_map(|entry| {
                    entry
                        .message
                        .strip_prefix("spawned_child_pid:")
                        .and_then(|s| s.parse::<u32>().ok())
                });
                if hang_child_pid.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let hang_child = hang_child_pid.expect("hanging sidecar must report grandchild PID");
            let hang_pid = hang_handle.pid();
            let shadow_path = hang_handle.shadow_dir().unwrap().to_path_buf();

            let t0 = Instant::now();
            let scope_b = hang_handle.shutdown().await;
            let elapsed = t0.elapsed();
            assert!(
                elapsed >= Duration::from_millis(1_800) && elapsed < Duration::from_secs(5),
                "beforeStop timeout must enforce 2,000ms ceiling (actual: {elapsed:?})"
            );
            assert!(scope_b.is_zero_leaks());
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(!is_windows_process_alive(hang_pid));
            assert!(!is_windows_process_alive(hang_child));
            assert!(!shadow_path.exists());
        }

        #[tokio::test]
        async fn sidecar_unexpected_crash_trips_circuit_and_releases_file_handles_and_hardware_leases() {
            let staged_plugin = stage_benchmark_sidecar_plugin();
            let plugin_dir = staged_plugin.path().to_path_buf();
            let manifest = read_manifest_from_dir(&plugin_dir).unwrap();
            let plugin_id = manifest.id.clone();
            let data_dir = tempfile::tempdir().unwrap();
            let host_platform =
                HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
            let backend = Arc::new(MockPluginBackend::from_fixture(Default::default()));
            let registry = Arc::new(DeviceStateRegistry::new());
            let faulted_seen = Arc::new(Mutex::new(false));
            let fs_clone = faulted_seen.clone();

            let handle = spawn_sidecar_plugin(
                manifest,
                plugin_dir,
                host_platform,
                backend.clone(),
                registry.clone(),
                Arc::new(|_| {}),
                Arc::new(move |_, status| {
                    if matches!(status, PluginRuntimeStatus::Faulted { .. }) {
                        *fs_clone.lock().unwrap() = true;
                    }
                }),
                SidecarSpawnOptions {
                    use_shadow_copy: true,
                    data_dir: data_dir.path().to_path_buf(),
                    extra_env: Vec::new(),
                    binary_sink: None,
                },
            )
            .await
            .unwrap();

            // Pre-allocate BOTH a scoped file handle AND an L2 hardware lease owned by this Sidecar.
            let sample_file = data_dir.path().join("wallpaper.png");
            fs::write(&sample_file, b"\x89PNG\r\n\x1a\n1234").unwrap();
            let fh = backend
                .file_open_scoped(&plugin_id, &sample_file, &[".png".into()], 1024)
                .unwrap();
            assert!(handle.register_file_handle(fh.handle_id));
            let lease = backend
                .hardware_acquire_lease(&plugin_id, "gpu", "pci:0000:01:00.0:GPU-CRASH-TEST")
                .await
                .unwrap();
            assert!(handle.shared.scope.register_hardware_lease(lease.lease_id));
            assert_eq!(backend.active_file_handle_count(&plugin_id), 1);
            assert_eq!(backend.active_hardware_lease_count_for_plugin(&plugin_id), 1);

            // Trigger unexpected process crash!
            let _ = handle
                .dispatch_block_action(BlockActionPayload {
                    device_id: "rgb-screen-main".into(),
                    block_id: "stream-stats".into(),
                    action: "crashNow".into(),
                    value: None,
                    file_handle: None,
                })
                .await;

            // Async `trip_circuit` MUST transition status to Faulted AND zero out backend handles/leases!
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if *faulted_seen.lock().unwrap()
                    && backend.active_file_handle_count(&plugin_id) == 0
                    && backend.active_hardware_lease_count_for_plugin(&plugin_id) == 0
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(*faulted_seen.lock().unwrap(), "crash must trip circuit");
            assert!(matches!(handle.status(), PluginRuntimeStatus::Faulted { .. }));
            assert_eq!(
                backend.active_file_handle_count(&plugin_id),
                0,
                "trip_circuit must close all backend file handles"
            );
            assert_eq!(
                backend.active_hardware_lease_count_for_plugin(&plugin_id),
                0,
                "trip_circuit must release all backend hardware leases"
            );
            assert!(handle.scope_snapshot().is_zero_leaks());
            assert!(registry.all_cards().is_empty());

            let _ = handle.shutdown().await;
        }

        #[tokio::test]
        async fn sidecar_mijia_granular_flags_block_write_and_scene_for_read_only_sidecar() {
            let (out_tx, _out_rx) = mpsc::channel(4);
            let backend: Arc<dyn PluginBackend> =
                Arc::new(MockPluginBackend::from_fixture(Default::default()));
            backend.mijia_bridge().sync_account_scope(Some("acct:sc")).await;
            let shared = Arc::new(SidecarShared {
                plugin_id: "demo.sc.readonly".into(),
                active_capabilities: vec![CapabilityKey::Mijia],
                allowed_service_provides: Vec::new(),
                allowed_service_uses: Vec::new(),
                mijia_flags: (true, false, false), // read-only!
                scope: EffectScope::new("demo.sc.readonly"),
                logs: LogRing::default(),
                status: Mutex::new(PluginRuntimeStatus::Running),
                limiter: Mutex::new(DualRateLimiter::default()),
                breaker: Mutex::new(CircuitBreaker::default()),
                next_rpc_id: AtomicI64::new(1),
                pending_rpcs: Mutex::new(HashMap::new()),
                binary_stats: Mutex::new(BTreeMap::new()),
                shm_rings: Mutex::new(Vec::new()),
                backend,
                registry: Arc::new(DeviceStateRegistry::new()),
                delta_sink: Arc::new(|_| {}),
                fault_sink: Arc::new(|_, _| {}),
                out_tx,
                custody: Mutex::new(ProcessCustody {
                    #[cfg(windows)]
                    job: None,
                    #[cfg(windows)]
                    process: None,
                    #[cfg(unix)]
                    child: None,
                    pid: 0,
                }),
            });

            // Read is permitted!
            let read_res = dispatch_sidecar_host_rpc(
                &shared,
                "mijia.readProperties",
                json!({
                    "homeId": "home-1",
                    "requests": [{ "did": "d1", "siid": 2, "piid": 1 }]
                }),
            )
            .await;
            assert!(read_res.is_ok(), "mijia.readProperties should succeed: {read_res:?}");

            // Write and scene MUST be blocked with PermissionDenied!
            let write_err = dispatch_sidecar_host_rpc(
                &shared,
                "mijia.setProperty",
                json!({
                    "homeId": "home-1",
                    "did": "d1",
                    "siid": 2,
                    "piid": 1,
                    "value": true
                }),
            )
            .await
            .unwrap_err();
            assert_eq!(write_err.0, Some(PluginV3ErrorCode::PermissionDenied));

            let scene_err = dispatch_sidecar_host_rpc(
                &shared,
                "mijia.runScene",
                json!({
                    "homeId": "home-1",
                    "sceneId": "scene-1"
                }),
            )
            .await
            .unwrap_err();
            assert_eq!(scene_err.0, Some(PluginV3ErrorCode::PermissionDenied));
        }
    }
}
