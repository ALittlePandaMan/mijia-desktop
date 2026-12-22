//! The worker owns the pipe and the MQTT socket. A persistent 'attach'
//! connection is a lease, independent of the short-lived control ports.
use super::{
    native::{self, Platform, Windows},
    File, Selection,
};
use crate::error::{AppError, Result};
use mijia_hardware_broker::peer::wide;
use serde::{Deserialize, Serialize};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions},
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    System::{Pipes::*, Threading::*},
};

const WAIT: Duration = Duration::from_secs(3);
fn invalid() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}
fn sid(process: HANDLE) -> io::Result<String> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(invalid());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut data = [0usize; 128];
        let mut used = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            std::mem::size_of_val(&data) as u32,
            &mut used,
        ) == 0
        {
            return Err(invalid());
        }
        let mut out = null_mut();
        if ConvertSidToStringSidW((*(data.as_ptr() as *const TOKEN_USER)).User.Sid, &mut out) == 0 {
            return Err(invalid());
        }
        let value = windows::core::PCWSTR(out)
            .to_string()
            .map_err(|_| invalid());
        LocalFree(out.cast());
        value
    }
}
fn user() -> io::Result<String> {
    sid(unsafe { GetCurrentProcess() })
}
#[cfg(test)]
fn namespace() -> io::Result<String> {
    Ok(format!("test-{}-{}", std::process::id(), user()?))
}
#[cfg(not(test))]
fn namespace() -> io::Result<String> {
    user()
}
fn pipe() -> io::Result<String> {
    Ok(format!(r"\\.\pipe\Mijia-Notifications-v1-{}", namespace()?))
}
pub fn acl(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}
fn secured<T>(create: impl FnOnce(&mut SECURITY_ATTRIBUTES) -> io::Result<T>) -> io::Result<T> {
    let mut descriptor = null_mut();
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(acl(&user()?)).as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(invalid());
        }
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let result = create(&mut attributes);
        LocalFree(descriptor);
        result
    }
}
pub fn exclusive(kind: &str) -> io::Result<OwnedHandle> {
    let name = wide(format!(
        r"Local\Mijia-Notifications-{kind}-{}",
        namespace()?
    ));
    secured(|a| unsafe {
        let h = CreateMutexW(a, 0, name.as_ptr());
        let err = GetLastError();
        if h.is_null() {
            return Err(invalid());
        }
        let handle = OwnedHandle::from_raw_handle(h);
        if err == ERROR_ALREADY_EXISTS {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(handle)
    })
}
pub fn worker_exists() -> bool {
    let Ok(user) = namespace() else { return true };
    let name = wide(format!(r"Local\Mijia-Notifications-worker-{user}"));
    unsafe {
        let h = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if h.is_null() {
            return GetLastError() != ERROR_FILE_NOT_FOUND;
        }
        CloseHandle(h);
        true
    }
}
fn server(first: bool) -> io::Result<NamedPipeServer> {
    let name = pipe()?;
    secured(|a| unsafe {
        ServerOptions::new()
            .reject_remote_clients(true)
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(name, std::ptr::from_mut(a).cast())
    })
}
fn peer(raw: HANDLE, client: bool, expected: Option<&std::path::Path>) -> io::Result<OwnedHandle> {
    unsafe {
        let mut pid = 0;
        let ok = if client {
            GetNamedPipeClientProcessId(raw, &mut pid)
        } else {
            GetNamedPipeServerProcessId(raw, &mut pid)
        };
        if ok == 0 || pid == 0 {
            return Err(invalid());
        }
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if handle.is_null() {
            return Err(invalid());
        }
        let process = OwnedHandle::from_raw_handle(handle);
        let mut buf = vec![0u16; 32768];
        let mut n = buf.len() as u32;
        if sid(handle)? != user()?
            || QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut n) == 0
            || expected.is_some_and(|path| {
                PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])) != path
            })
        {
            return Err(invalid());
        }
        Ok(process)
    }
}
#[derive(Serialize, Deserialize)]
pub enum Request {
    Attach,
    Reload,
    ChangeRoute,
    Rules,
    Stop,
    Status,
    Consume(String),
}
#[derive(Default, Serialize, Deserialize)]
pub struct Reply {
    pub status: String,
    pub selection: Option<Selection>,
    pub scope: String,
    pub revision: u64,
    pub retry: Option<u64>,
    pub withdrawn: bool,
}
pub struct Shared {
    // Sequence of the most recent unacknowledged delivery failure.
    pub delivery_failed: AtomicU64,
    pub(super) lifetimes: Mutex<super::delivery::RuleLifetimes>,
    pub status: Mutex<&'static str>,
    pub tokens: Mutex<native::Tokens>,
    pub cancel: CancellationToken,
    pub reload: tokio::sync::Notify,
    pub changes: tokio::sync::Notify,
    pub attached: AtomicBool,
    pub background: AtomicBool,
    pub directory: Mutex<Option<super::directory::Directory>>,
    pub backoff: Mutex<Option<Arc<crate::cloud_backoff::Gate>>>,
    pub scope: String,
    pub revision: std::sync::atomic::AtomicU64,
}
impl Shared {
    pub fn new(file: &File) -> Self {
        let mut lifetimes = super::delivery::RuleLifetimes::default();
        lifetimes.update(file);
        Self {
            lifetimes: Mutex::new(lifetimes),
            delivery_failed: AtomicU64::new(0),
            status: Mutex::new("connecting"),
            tokens: Default::default(),
            cancel: CancellationToken::new(),
            reload: Default::default(),
            changes: Default::default(),
            attached: AtomicBool::new(false),
            background: AtomicBool::new(file.current().is_some_and(|p| p.background)),
            directory: Default::default(),
            backoff: Default::default(),
            scope: file.active.clone(),
            revision: file.revision.into(),
        }
    }
    pub fn status(&self) -> &'static str {
        let state = *self.status.lock().unwrap();
        if self.delivery_failed.load(Ordering::Acquire) != 0
            && matches!(state, "connected" | "partial")
        {
            "deliveryFailed"
        } else {
            state
        }
    }
    pub fn state(&self, value: &'static str) {
        *self.status.lock().unwrap() = value
    }
}
async fn write<T: Serialize>(
    to: &mut (impl tokio::io::AsyncWrite + Unpin),
    data: &T,
) -> io::Result<()> {
    let bytes = serde_json::to_vec(data)?;
    to.write_u32(bytes.len() as u32).await?;
    to.write_all(&bytes).await
}
async fn read<T: serde::de::DeserializeOwned>(
    from: &mut (impl tokio::io::AsyncRead + Unpin),
    max: u32,
) -> io::Result<T> {
    let n = from.read_u32().await?;
    if n > max {
        return Err(invalid());
    }
    let mut data = vec![0; n as usize];
    from.read_exact(&mut data).await?;
    Ok(serde_json::from_slice(&data)?)
}
// The UI's lease (not its visibility) determines who owns the tray.
impl Shared {
    pub fn sync_tray(&self) {
        let visible = !self.attached.load(Ordering::Acquire)
            && self.background.load(Ordering::Acquire)
            && !self.cancel.is_cancelled();
        native::visible(visible);
        if visible && self.attached.load(Ordering::Acquire) {
            native::visible(false)
        }
    }
    fn lost_lease(&self) {
        self.attached.store(false, Ordering::Release);
        if !self.background.load(Ordering::Acquire) {
            self.cancel.cancel()
        } else {
            self.sync_tray()
        }
    }
}
// During a route change the pipe is a two-phase barrier. The worker
// acknowledges only after dropping the directory job and the old socket.
// EOF also releases it (e.g. if the main process dies during the save).
pub async fn route_barrier(mut pipe: NamedPipeServer) -> io::Result<()> {
    timeout(WAIT, write(&mut pipe, &Reply::default())).await??;
    // The OS closes the pipe on process exit. Do not reopen a stale route
    // on a timeout while credential storage is still committing the change.
    pipe.read_u8().await?;
    timeout(WAIT, async {
        let route = crate::network::reload_worker_route().map_err(|_| invalid())?;
        write(&mut pipe, &route).await
    })
    .await?
}

pub async fn save_route<T>(save: impl FnOnce() -> Result<T>) -> Result<T> {
    // Also exclude a worker being started independently by Windows.
    let idle = exclusive("worker");
    match idle {
        Ok(_lock) => return save(),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(failure()),
    }
    let (_, mut pipe, _) = send(
        Request::ChangeRoute,
        std::env::current_exe().map_err(crate::app_settings::storage)?,
    )
    .await
    .map_err(|_| failure())?;
    let saved = save();
    let ack = timeout(WAIT, async {
        pipe.write_u8(1).await?;
        read::<String>(&mut pipe, 128).await
    })
    .await;
    let result = saved?;
    if !matches!(ack, Ok(Ok(ref version)) if crate::network::route().is_ok_and(|r| &super::hash(r)==version))
    {
        return Err(AppError::new(
            "notificationRoute",
            "网络设置已保存，通知连接未确认",
            true,
        ));
    }
    Ok(result)
}
async fn handle(
    mut conn: NamedPipeServer,
    s: Arc<Shared>,
    routes: tokio::sync::mpsc::Sender<NamedPipeServer>,
) -> io::Result<()> {
    let req: Request = timeout(WAIT, read(&mut conn, 256)).await??;
    // An upgraded executable may have moved. Same-SID peers at a different
    // path may only request termination; never return account data to them.
    let exe = std::env::current_exe()?;
    let process = peer(
        conn.as_raw_handle(),
        true,
        (!matches!(req, Request::Stop)).then_some(exe.as_path()),
    )?;
    let mut reply = Reply {
        status: s.status().to_string(),
        scope: s.scope.clone(),
        revision: s.revision.load(Ordering::Acquire),
        ..Default::default()
    };
    if let Some(e) = s.backoff.lock().unwrap().as_ref().and_then(|g| g.pause()) {
        reply.retry = e.retry_after_seconds;
        reply.withdrawn = e.kind == "clientWithdrawn"
    }
    match req {
        Request::Stop => {
            let _ = write(&mut conn, &Reply::default()).await;
            s.cancel.cancel();
            return Ok(());
        }
        Request::ChangeRoute => {
            routes.try_send(conn).map_err(|_| invalid())?;
            return Ok(());
        }
        Request::Reload => s.reload.notify_one(),
        Request::Consume(token) => reply.selection = s.tokens.lock().unwrap().take(&token),
        Request::Status => {}
        Request::Rules => {
            let f = File::load().map_err(|_| invalid())?;
            if !f.owned() || f.active != s.scope {
                return Err(invalid());
            }
            s.background.store(
                f.current().ok_or_else(invalid)?.background,
                Ordering::Release,
            );
            if f.revision != reply.revision {
                s.lifetimes.lock().unwrap().update(&f);
                s.changes.notify_one()
            }
        }
        Request::Attach => {
            if s.attached.swap(true, Ordering::AcqRel) {
                return Err(invalid());
            }
            native::visible(false);
            if write(&mut conn, &reply).await.is_ok() {
                let (tx, rx) = tokio::sync::oneshot::channel();
                std::thread::spawn(move || {
                    while !tx.is_closed()
                        && unsafe { WaitForSingleObject(process.as_raw_handle(), 500) }
                            == WAIT_TIMEOUT
                    {}
                    let _ = tx.send(());
                });
                tokio::select! {_=rx=>{},_=conn.read_u8()=>{},_=s.cancel.cancelled()=>return Ok(())}
            }
            s.lost_lease();
            return Ok(());
        }
    }
    timeout(WAIT, write(&mut conn, &reply)).await?
}
pub async fn serve(
    s: Arc<Shared>,
    routes: tokio::sync::mpsc::Sender<NamedPipeServer>,
) -> io::Result<()> {
    let mut listener = server(true)?;
    loop {
        listener.connect().await?;
        let conn = listener;
        listener = server(false)?;
        tokio::spawn(handle(conn, s.clone(), routes.clone()));
    }
}
async fn send(req: Request, owner: PathBuf) -> io::Result<(Reply, NamedPipeClient, OwnedHandle)> {
    timeout(WAIT, async {
        let mut conn = ClientOptions::new().open(pipe()?)?;
        let process = peer(conn.as_raw_handle(), false, Some(&owner))?;
        write(&mut conn, &req).await?;
        let reply = read(&mut conn, 16 * 1024).await?;
        Ok((reply, conn, process))
    })
    .await?
}
pub async fn query(req: Request) -> io::Result<Reply> {
    Ok(send(req, std::env::current_exe()?).await?.0)
}
fn failure() -> AppError {
    AppError::new("notifications", "无法连接通知进程，请重试", true)
}
static LEASE: AtomicBool = AtomicBool::new(false);
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub async fn stop(owner: PathBuf) -> Result<()> {
    if owner.as_os_str().is_empty() {
        return Ok(());
    }
    for _ in 0..30 {
        match send(Request::Stop, owner.clone()).await {
            Ok((_, _, p)) => {
                let ok = tokio::task::spawn_blocking(move || unsafe {
                    WaitForSingleObject(p.as_raw_handle(), 4000) == WAIT_OBJECT_0
                })
                .await
                .unwrap_or(false);
                if !ok {
                    return Err(failure());
                }
                return Ok(());
            }
            Err(_) if !worker_exists() => return Ok(()),
            Err(_) => sleep(Duration::from_millis(100)).await,
        }
    }
    Err(failure())
}
pub async fn ensure() -> Result<()> {
    let _guard = SERIAL.lock().await;
    let f = File::load()?;
    let Some(p) = f.current().filter(|_| f.owned()) else {
        return Ok(());
    };
    if LEASE.load(Ordering::Acquire) && query(Request::Rules).await.is_ok() {
        return Ok(());
    }
    Windows
        .register(p.background, true)
        .map_err(crate::app_settings::storage)?;
    let owner = f.owner;
    let mut spawned = false;
    for _ in 0..60 {
        if !spawned && !worker_exists() {
            std::process::Command::new(&owner)
                .args(["--notification-worker", "--attached"])
                .spawn()
                .map_err(|_| failure())?;
            spawned = true;
        }
        if let Ok((reply, mut conn, _)) = send(Request::Attach, owner.clone()).await {
            if reply.scope != f.active {
                return Err(failure());
            }
            LEASE.store(true, Ordering::Release);
            tokio::spawn(async move {
                let _ = conn.read_u8().await;
                LEASE.store(false, Ordering::Release);
            });
            if reply.revision != f.revision {
                query(Request::Rules).await.map_err(|_| failure())?;
            }
            return Ok(());
        }
        sleep(Duration::from_millis(75)).await
    }
    Err(failure())
}
pub fn pause() -> Result<()> {
    let _lock = exclusive("settings").map_err(crate::app_settings::storage)?;
    let mut f = File::load()?;
    if !f.owned() {
        return Err(AppError::stale());
    }
    f.paused = true;
    Windows
        .register(false, false)
        .map_err(crate::app_settings::storage)?;
    f.save(&File::path()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    // The test pipe and mutex names include this test process id. No worker
    // executable, application directory, notification, or registry access.
    #[tokio::test]
    async fn private_pipe_double_start_crash_handoff_and_update() {
        assert_eq!(acl("S-1-5-21-1"), "D:P(A;;GA;;;S-1-5-21-1)");
        let _instance = exclusive("worker").unwrap();
        assert!(worker_exists());
        assert!(exclusive("worker").is_err());
        for bg in [true, false] {
            let s = Arc::new(Shared::new(&File::default()));
            s.background.store(bg, Ordering::Release);
            let (tx, mut routes) = tokio::sync::mpsc::channel(1);
            let server_task = tokio::spawn(serve(s.clone(), tx));
            tokio::task::yield_now().await;
            assert!(server(true).is_err());
            let owner = std::env::current_exe().unwrap();
            let (_, lease, _) = send(Request::Attach, owner.clone()).await.unwrap();
            assert!(s.attached.load(Ordering::Acquire));
            assert!(send(Request::Attach, owner.clone()).await.is_err());
            assert!(!s.cancel.is_cancelled());
            let mut switched = false;
            let (saved, confirmed) = tokio::join!(
                save_route(|| {
                    switched = true;
                    Ok(())
                }),
                async { route_barrier(routes.recv().await.unwrap()).await }
            );
            assert!(switched && saved.is_ok() && confirmed.is_ok());
            let mut committed = false;
            let (failed, _) = tokio::join!(
                save_route(|| {
                    committed = true;
                    Ok(())
                }),
                async { drop(routes.recv().await.unwrap()) }
            );
            assert!(
                !committed && failed.is_err(),
                "cannot save with an unpaused worker"
            );
            let (failed, _) = tokio::join!(save_route(|| Ok(())), async {
                let mut pipe = routes.recv().await.unwrap();
                write(&mut pipe, &Reply::default()).await.unwrap();
                pipe.read_u8().await.unwrap();
                write(&mut pipe, &"outdated").await.unwrap();
            });
            assert_eq!(failed.unwrap_err().kind, "notificationRoute");
            drop(lease);
            timeout(WAIT, async {
                while s.attached.load(Ordering::Acquire) {
                    tokio::task::yield_now().await
                }
            })
            .await
            .unwrap();
            assert_eq!(s.cancel.is_cancelled(), !bg);
            if bg {
                query(Request::Stop).await.unwrap();
                timeout(WAIT, s.cancel.cancelled()).await.unwrap();
            }
            server_task.abort();
            let _ = server_task.await;
        }
    }
}
