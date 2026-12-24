use super::{operating_system, AppError, Result};
use mijia_hardware_broker::{
    peer,
    protocol::{self, Grant, Request, Target},
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::windows::named_pipe::{NamedPipeServer, ServerOptions},
    sync::Mutex,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{LocalFree, ERROR_CANCELLED},
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES,
    },
    System::{Pipes::GetNamedPipeClientProcessId, Threading::GetProcessId},
    UI::{
        Shell::{
            ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
            SHELLEXECUTEINFOW,
        },
        WindowsAndMessaging::SW_HIDE,
    },
};

#[derive(Clone)]
pub(in crate::plugins) struct Broker {
    client: Arc<Mutex<Client>>,
    close: CancellationToken,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.closed.cancel();
    }
}

struct Client {
    closed: CancellationToken,
    pipe: Option<NamedPipeServer>,
    _process: OwnedHandle,
    sequence: u32,
}

fn server(id: Uuid) -> io::Result<NamedPipeServer> {
    let sddl = peer::wide("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)");
    let mut descriptor = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let pipe = unsafe {
        ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .max_instances(1)
            .create_with_security_attributes_raw(
                protocol::pipe_name(id),
                std::ptr::from_mut(&mut attributes).cast(),
            )
    };
    unsafe {
        LocalFree(descriptor);
    }
    pipe
}

fn launch(id: Uuid) -> Result<OwnedHandle> {
    let executable = std::env::current_exe()
        .map_err(|_| operating_system())?
        .with_file_name("mijia-hardware-broker.exe");
    let mut locked = peer::open_locked(&executable).map_err(|_| operating_system())?;
    let file = locked.last_mut().ok_or_else(operating_system)?;
    let mut hash = Sha256::new();
    if file.metadata().map_err(|_| operating_system())?.len() > 32 * 1024 * 1024 {
        return Err(operating_system());
    }
    let mut bytes = [0; 8192];
    loop {
        let count = file.read(&mut bytes).map_err(|_| operating_system())?;
        if count == 0 {
            break;
        }
        hash.update(&bytes[..count]);
    }
    // Packaging and older portable updaters look for the complete ASCII digest
    // in the PE. Keep it addressable even when LLVM vectorizes comparisons.
    static EXPECTED: &str = env!("MIJIA_BROKER_BUILD_SHA256");
    if format!("{:x}", hash.finalize()) != std::hint::black_box(EXPECTED) {
        return Err(AppError::new(
            "pluginBrokerIntegrity",
            "硬件控制组件校验失败。",
            false,
        ));
    }
    let directory = peer::wide(executable.parent().ok_or_else(operating_system)?);
    let executable = peer::wide(executable);
    let verb = peer::wide("runas");
    let args = peer::wide(format!("{id} {}", std::process::id()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb.as_ptr(),
        lpFile: executable.as_ptr(),
        lpParameters: args.as_ptr(),
        lpDirectory: directory.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut info) } == 0 || info.hProcess.is_null() {
        if io::Error::last_os_error().raw_os_error() == Some(ERROR_CANCELLED as i32) {
            return Err(AppError::new(
                "hardwarePermission",
                "已取消 Windows 硬件控制授权。",
                false,
            ));
        }
        return Err(operating_system());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(info.hProcess) })
}

impl Broker {
    pub async fn connect(
        grant: Grant,
        package: Vec<u8>,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let id = Uuid::new_v4();
        let mut pipe = server(id).map_err(|_| operating_system())?;
        let process = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(operating_system()),
            result = tokio::task::spawn_blocking(move || launch(id)) => result.map_err(|_| operating_system())??,
        };
        let expected = unsafe { GetProcessId(process.as_raw_handle()) };
        let handshake = async {
            pipe.connect().await?;
            let mut peer_pid = 0;
            if expected == 0
                || unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut peer_pid) } == 0
                || peer_pid != expected
                || !peer::same_interactive_session(peer_pid)
            {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            protocol::write(&mut pipe, &grant).await?;
            protocol::write_package(&mut pipe, &package).await?;
            let reply: protocol::Reply = protocol::read(&mut pipe).await?;
            if reply.sequence != 0 || !reply.accepted {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok::<_, io::Error>(())
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(operating_system()),
            result = tokio::time::timeout(Duration::from_secs(8), handshake) =>
                result.map_err(|_| operating_system())?.map_err(|_| operating_system())?,
        }
        let close = cancel.child_token();
        let client = Arc::new(Mutex::new(Client {
            closed: close.clone(),
            pipe: Some(pipe),
            _process: process,
            sequence: 0,
        }));
        let closing = close.clone();
        let client_ref = Arc::downgrade(&client);
        tokio::spawn(async move {
            closing.cancelled().await;
            if let Some(client) = client_ref.upgrade() {
                client.lock().await.pipe.take();
            }
        });
        Ok(Self { client, close })
    }

    pub fn revoke(&self) {
        self.close.cancel();
    }

    pub fn same_session(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.client, &other.client)
    }

    pub async fn call(
        &self,
        target: Target,
        value: serde_json::Value,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<serde_json::Value> {
        let mut client = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(operating_system()),
            _ = self.close.cancelled() => return Err(operating_system()),
            client = self.client.lock() => client,
        };
        let needs_authorization = || {
            AppError::new(
                "pluginHardwareAuthorization",
                "需要重新授权硬件控制。",
                false,
            )
        };
        let mut pipe = client.pipe.take().ok_or_else(needs_authorization)?;
        client.sequence = client
            .sequence
            .checked_add(1)
            .ok_or_else(operating_system)?;
        let sequence = client.sequence;
        let exchange = async {
            protocol::write(
                &mut pipe,
                &Request {
                    sequence,
                    target,
                    value,
                },
            )
            .await?;
            protocol::read::<protocol::Reply>(&mut pipe).await
        };
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(operating_system()),
            _ = self.close.cancelled() => return Err(operating_system()),
            result = tokio::time::timeout_at(deadline.into(), exchange) =>
                result.map_err(|_| needs_authorization())?.map_err(|_| needs_authorization())?,
        };
        if result.sequence != sequence {
            return Err(needs_authorization());
        }
        client.pipe = Some(pipe);
        result
            .accepted
            .then(|| result.value.unwrap_or(serde_json::Value::Null))
            .ok_or_else(operating_system)
    }

    pub async fn set(
        &self,
        target: Target,
        value: serde_json::Value,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.call(target, value, deadline, cancel).await.map(|_| ())
    }
}
