use mijia_hardware_broker::{
    gpu, peer,
    protocol::{self, Fan, Recovery},
};
use std::{
    collections::BTreeMap,
    io,
    os::windows::io::{FromRawHandle, OwnedHandle},
    process::Stdio,
    time::Duration,
};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS},
    System::Threading::CreateMutexW,
};

pub struct Watchdog {
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
}

impl Watchdog {
    pub fn start() -> io::Result<Self> {
        let executable = std::env::current_exe()?;
        let _locked = peer::open_locked(&executable)?;
        let mut child = Command::new(executable)
            .args(["--restore", &std::process::id().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(Self {
            child,
            input,
            output,
        })
    }

    pub async fn command(&mut self, command: Recovery) -> io::Result<bool> {
        tokio::time::timeout(Duration::from_secs(4), async {
            protocol::write(&mut self.input, &command).await?;
            protocol::read(&mut self.output).await
        })
        .await?
    }

    pub async fn finish(self) -> io::Result<()> {
        let Self {
            mut child,
            input,
            output: _,
        } = self;
        drop(input);
        let status = tokio::time::timeout(Duration::from_secs(8), child.wait()).await??;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other("GPU automatic fan recovery failed"))
        }
    }
}

fn claim(fan: &Fan) -> Option<OwnedHandle> {
    if !fan.device.valid() || fan.fan > 15 {
        return None;
    }
    let name = peer::wide(fan.name());
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    let already_claimed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if mutex.is_null() {
        return None;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(mutex) };
    if already_claimed || gpu::fan_manual(&fan.device, fan.fan) != Some(false) {
        return None;
    }
    Some(handle)
}

fn restore(fan: &Fan) -> bool {
    (0..3).any(|_| gpu::fan_restore(&fan.device, fan.fan))
}

async fn commands<T>(
    mut input: impl tokio::io::AsyncRead + Unpin,
    mut output: impl tokio::io::AsyncWrite + Unpin,
    owned: &mut BTreeMap<Fan, T>,
    claim: impl Fn(&Fan) -> Option<T>,
    restore: impl Fn(&Fan) -> bool,
) -> io::Result<()> {
    loop {
        let command = match protocol::read::<Recovery>(&mut input).await {
            Ok(command) => command,
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        };
        let accepted = match command {
            Recovery::Arm { fan } => {
                if owned.contains_key(&fan) {
                    true
                } else if owned.len() < 16 {
                    claim(&fan).map(|lease| owned.insert(fan, lease)).is_some()
                } else {
                    false
                }
            }
            Recovery::Restore { fan } => {
                if owned.contains_key(&fan) && restore(&fan) {
                    owned.remove(&fan);
                    true
                } else {
                    false
                }
            }
        };
        protocol::write(&mut output, &accepted).await?;
        tokio::io::AsyncWriteExt::flush(&mut output).await?;
    }
}

fn recover_remaining<T>(owned: BTreeMap<Fan, T>, restore: impl Fn(&Fan) -> bool) -> io::Result<()> {
    let mut recovered = true;
    for fan in owned.keys() {
        recovered &= restore(fan);
    }
    if recovered {
        Ok(())
    } else {
        Err(io::Error::other("GPU automatic fan recovery failed"))
    }
}

pub async fn serve(pid: u32) -> io::Result<()> {
    let (_parent, _files) = peer::verified_parent(pid, "mijia-hardware-broker.exe")?;
    let mut owned = BTreeMap::new();
    let result = commands(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut owned,
        claim,
        restore,
    )
    .await;
    recover_remaining(owned, restore)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use mijia_hardware_broker::gpu::{GpuDevice, GpuVendor, Pci};
    use std::cell::RefCell;

    fn fan(index: u8) -> Fan {
        Fan {
            device: GpuDevice {
                pci: Pci {
                    domain: 0,
                    bus: index,
                    device: 0,
                    function: 0,
                },
                vendor: GpuVendor::Nvidia,
                instance: format!("GPU-{index}"),
            },
            fan: 0,
        }
    }

    #[tokio::test]
    async fn broken_parent_pipe_only_recovers_armed_fans() {
        let (mut sender, receiver) = tokio::io::duplex(4096);
        let (reply, mut response) = tokio::io::duplex(128);
        let restored = RefCell::new(Vec::new());
        let restore = |fan: &Fan| {
            restored.borrow_mut().push(fan.clone());
            true
        };
        let request = async {
            for attempt in [
                Recovery::Arm { fan: fan(1) },
                Recovery::Arm { fan: fan(2) },
                Recovery::Restore { fan: fan(3) },
                Recovery::Restore { fan: fan(1) },
            ] {
                let expected =
                    !matches!(&attempt, Recovery::Restore { fan: target } if *target == fan(3));
                protocol::write(&mut sender, &attempt).await.unwrap();
                assert_eq!(
                    protocol::read::<bool>(&mut response).await.unwrap(),
                    expected
                );
            }
            // Simulates EOF after the authorizing Broker is killed.
            drop(sender);
        };
        let worker = async {
            let mut owned = BTreeMap::new();
            commands(receiver, reply, &mut owned, |_| Some(()), restore)
                .await
                .unwrap();
            recover_remaining(owned, restore).unwrap();
        };
        tokio::join!(request, worker);
        assert_eq!(restored.into_inner(), vec![fan(1), fan(2)]);
    }

    #[test]
    fn recovery_reports_driver_loss_without_skipping_other_fans() {
        let owned = BTreeMap::from([(fan(1), ()), (fan(2), ())]);
        let attempts = RefCell::new(Vec::new());
        assert!(recover_remaining(owned, |target| {
            attempts.borrow_mut().push(target.clone());
            target == &fan(2)
        })
        .is_err());
        assert_eq!(attempts.into_inner(), vec![fan(1), fan(2)]);
    }
}
