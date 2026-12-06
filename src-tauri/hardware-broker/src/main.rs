#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
use mijia_hardware_broker::{
    gpu, peer,
    protocol::{self, Fan, Recovery, Target},
};
#[cfg(windows)]
mod recovery;

#[cfg(windows)]
struct FanSession {
    watchdog: Option<recovery::Watchdog>,
    active: std::collections::BTreeSet<Fan>,
}

#[cfg(windows)]
impl FanSession {
    async fn write(&mut self, fan: Fan, speed: Option<i32>) -> std::io::Result<bool> {
        if self.watchdog.is_none() {
            self.watchdog = Some(recovery::Watchdog::start()?);
        }
        let watchdog = self.watchdog.as_mut().unwrap();
        if !self.active.contains(&fan) {
            if !watchdog.command(Recovery::Arm { fan: fan.clone() }).await? {
                return Ok(false);
            }
            self.active.insert(fan.clone());
        }
        let target = fan.clone();
        let accepted =
            execute(move || gpu::fan_write(&target.device, target.fan, speed).is_some()).await?;
        if !accepted {
            self.restore(fan).await?;
        }
        Ok(accepted)
    }

    async fn restore(&mut self, fan: Fan) -> std::io::Result<bool> {
        if !self.active.contains(&fan) {
            return Ok(
                execute(move || gpu::fan_manual(&fan.device, fan.fan) == Some(false)).await?,
            );
        }
        let verified = self
            .watchdog
            .as_mut()
            .unwrap()
            .command(Recovery::Restore { fan: fan.clone() })
            .await?;
        if verified {
            self.active.remove(&fan);
            Ok(true)
        } else {
            Err(std::io::Error::other("GPU automatic fan recovery failed"))
        }
    }

    async fn monitor(&mut self) -> std::io::Result<()> {
        for fan in self.active.clone() {
            let target = fan.clone();
            let needs_restore = execute(move || !gpu::cooling_available(&target.device)).await?;
            if needs_restore {
                self.restore(fan).await?;
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
async fn execute<T: Send + 'static>(
    operation: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<T> {
    tokio::time::timeout(
        std::time::Duration::from_secs(4),
        tokio::task::spawn_blocking(operation),
    )
    .await?
    .map_err(std::io::Error::other)
}

#[cfg(windows)]
async fn serve(id: uuid::Uuid, pid: u32) -> std::io::Result<()> {
    use std::{io, os::windows::io::AsRawHandle, time::Duration};
    use tokio::net::windows::named_pipe::ClientOptions;
    use windows_sys::Win32::{
        Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT},
        System::Pipes::GetNamedPipeServerProcessId,
    };

    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    let mut wire = ClientOptions::new()
        .security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
        .open(protocol::pipe_name(id))?;
    let mut server = 0;
    if unsafe { GetNamedPipeServerProcessId(wire.as_raw_handle(), &mut server) } == 0
        || server != pid
    {
        return Err(denied());
    }
    let (_parent, _files) = peer::verified_parent(pid, "mijia-desktop.exe")?;
    let (grant, bytes) = tokio::time::timeout(Duration::from_secs(8), async {
        let grant: protocol::Grant = protocol::read(&mut wire).await?;
        let bytes = protocol::read_package(&mut wire).await?;
        Ok::<_, io::Error>((grant, bytes))
    })
    .await??;
    let mut display_change = grant
        .targets
        .iter()
        .any(|target| target.device().is_some())
        .then(peer::DisplayChanges::register)
        .transpose()?;
    let (grant, rules) = execute(move || admit(grant, &bytes))
        .await?
        .ok_or_else(denied)?;
    protocol::write(
        &mut wire,
        &protocol::Reply {
            sequence: 0,
            accepted: true,
            value: None,
        },
    )
    .await?;
    let mut sequence = 0u32;
    let mut fans = FanSession {
        watchdog: None,
        active: Default::default(),
    };
    let mut monitor = tokio::time::interval(Duration::from_secs(2));
    monitor.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let result = async {
        loop {
            let request = {
                let packet = tokio::time::timeout(
                    Duration::from_secs(120),
                    protocol::read::<protocol::Request>(&mut wire),
                );
                tokio::pin!(packet);
                loop {
                    tokio::select! {
                        biased;
                        _ = async {
                            match display_change.as_mut() {
                                Some(changes) => changes.wait().await,
                                None => std::future::pending::<()>().await,
                            }
                        } => return Err(denied()),
                        _ = monitor.tick() => fans.monitor().await?,
                        request = &mut packet => break request??,
                    }
                }
            };
            sequence = sequence.checked_add(1).ok_or_else(denied)?;
            if request.sequence != sequence
                || !grant.contains(&request.target)
                || display_change
                    .as_ref()
                    .is_some_and(peer::DisplayChanges::changed)
            {
                return Err(denied());
            }
            let numeric = request
                .value
                .as_i64()
                .and_then(|value| i32::try_from(value).ok());
            let (accepted, reply_value) = match request.target {
                Target::Power { device, control } => {
                    let ok = if let Some(value) = numeric {
                        execute(move || gpu::power(control, &device, Some(value)).is_some()).await?
                    } else {
                        false
                    };
                    (ok, None)
                }
                Target::Fan {
                    device,
                    fan,
                    control,
                } => {
                    use gpu::GpuFanControl::*;
                    let fan = Fan { device, fan };
                    let ok = match (control, numeric) {
                        (FanMode, Some(0)) => fans.restore(fan).await?,
                        (FanMode, Some(1)) => fans.write(fan, None).await?,
                        (FanTargetPercent, Some(value))
                            if (1..=100).contains(&value) && fans.active.contains(&fan) =>
                        {
                            fans.write(fan, Some(value)).await?
                        }
                        _ => false,
                    };
                    (ok, None)
                }
                Target::Wmi { channel } => {
                    let rule = rules.get(&channel).ok_or_else(denied)?.clone();
                    let out = execute(move || {
                        mijia_hardware_broker::wmi::run(
                            &rule,
                            &request.value,
                            std::time::Instant::now() + Duration::from_secs(3),
                        )
                    })
                    .await?;
                    (out.is_some(), out)
                }
            };
            protocol::write(
                &mut wire,
                &protocol::Reply {
                    sequence,
                    accepted,
                    value: reply_value,
                },
            )
            .await?;
        }
    }
    .await;
    if let Some(watchdog) = fans.watchdog {
        watchdog.finish().await?;
    }
    result
}

#[cfg(windows)]
fn admit(
    grant: protocol::Grant,
    bytes: &[u8],
) -> Option<(
    Vec<Target>,
    std::collections::BTreeMap<String, mijia_plugin_contract::system::InlineRule>,
)> {
    use mijia_hardware_broker::wmi;
    let inventory = if grant.targets.iter().any(|target| target.device().is_some()) {
        gpu::inventory()
    } else {
        Vec::new()
    };
    let package_decoded = mijia_plugin_contract::package::Package::decode(bytes, None).ok()?;
    let classes = package_decoded
        .manifest
        .devices
        .iter()
        .find(|model| model.id == grant.model)
        .and_then(|model| model.system.as_ref())
        .map(|system| {
            system
                .selectors
                .iter()
                .flat_map(|selector| &selector.required_wmi_classes)
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
        })
        .unwrap_or_default();
    let machine = grant
        .targets
        .iter()
        .any(|target| matches!(target, Target::Wmi { .. }))
        .then(|| wmi::computer_identity(&classes, || false))
        .flatten();
    authorize(grant, bytes, &inventory, machine.as_ref())
}

#[cfg(windows)]
fn authorize(
    grant: protocol::Grant,
    bytes: &[u8],
    inventory: &[gpu::GpuDevice],
    machine: Option<&mijia_plugin_contract::system::Identity>,
) -> Option<(
    Vec<Target>,
    std::collections::BTreeMap<String, mijia_plugin_contract::system::InlineRule>,
)> {
    use mijia_plugin_contract::{
        package::{Operation, Package},
        system::InlineRule,
    };
    use sha2::{Digest, Sha256};
    if !(1..=64).contains(&grant.targets.len())
        || grant.digest != format!("{:x}", Sha256::digest(bytes))
        || grant.targets.iter().any(|target| !target.valid())
    {
        return None;
    }
    let package = Package::decode(bytes, None).ok()?;
    let system = package
        .manifest
        .devices
        .iter()
        .find(|model| model.id == grant.model)?
        .system
        .as_ref()?;
    let mut wmi_rules = std::collections::BTreeMap::new();
    let approved_wmi = machine.is_some_and(|identity| system.matches(identity));
    for target in &grant.targets {
        let matched = system.operations.iter().any(|(id, rule)| {
            let Some(channel) = system.channels.get(id).filter(|channel| rule.matches(channel))
            else {
                return false;
            };
            match (rule, target) {
                (
                    InlineRule::GpuPower { control, .. },
                    Target::Power {
                        device,
                        control: requested,
                    },
                ) => {
                    channel.operation == Operation::Write
                        && control == requested
                        && rule.gpu_device(inventory) == Some(device)
                }
                (
                    InlineRule::GpuFan { control, fan, .. },
                    Target::Fan {
                        device,
                        control: requested,
                        fan: requested_fan,
                    },
                ) => {
                    channel.operation == Operation::Write
                        && fan == requested_fan
                        && control == requested
                        && rule.gpu_device(inventory) == Some(device)
                }
                (InlineRule::WmiMethod { .. }, Target::Wmi { channel: target_id }) => {
                    if approved_wmi && id == target_id && rule.valid() {
                        wmi_rules.insert(id.clone(), rule.clone());
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        });
        if !matched {
            return None;
        }
    }
    Some((grant.targets, wmi_rules))
}

#[cfg(windows)]
fn entry() -> Option<()> {
    use windows_sys::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return None;
    }
    let mut args = std::env::args().skip(1);
    let mode = args.next()?;
    let pid = args.next()?.parse::<u32>().ok()?;
    if args.next().is_some() {
        return None;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let result = if mode == "--restore" {
        runtime.block_on(recovery::serve(pid))
    } else {
        runtime.block_on(serve(uuid::Uuid::parse_str(&mode).ok()?, pid))
    };
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    result.ok()
}

fn main() {
    #[cfg(windows)]
    if entry().is_some() {
        return;
    }
    std::process::exit(2);
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    use mijia_plugin_contract::system::{GpuDevice, GpuFanControl, GpuVendor, Identity, Pci};
    use sha2::{Digest, Sha256};

    fn package(environment: &str) -> Vec<u8> {
        std::fs::read(std::env::var_os(environment).expect("fixture path")).expect("fixture ZIP")
    }

    fn grant(bytes: &[u8], model: &str, targets: Vec<Target>) -> protocol::Grant {
        protocol::Grant {
            digest: format!("{:x}", Sha256::digest(bytes)),
            model: model.into(),
            targets,
        }
    }

    #[test]
    #[ignore = "requires the packaged GPU example"]
    fn gpu_zip_authorizes_only_the_resolved_device_on_each_board() {
        let bytes = package("MIJIA_TEST_GPU_PACKAGE");
        for bus in [1, 3, 7] {
            let device = GpuDevice {
                pci: Pci {
                    domain: 1,
                    bus,
                    device: 0,
                    function: 0,
                },
                vendor: GpuVendor::Nvidia,
                instance: "GPU-original".into(),
            };
            let other = GpuDevice {
                pci: Pci {
                    bus: 15,
                    ..device.pci
                },
                instance: "GPU-other".into(),
                ..device.clone()
            };
            let target = Target::Fan {
                device: device.clone(),
                fan: 0,
                control: GpuFanControl::FanMode,
            };
            let authorize_target = |inventory: &[GpuDevice]| {
                authorize(
                    grant(&bytes, "nvidia", vec![target.clone()]),
                    &bytes,
                    inventory,
                    None,
                )
            };
            assert!(authorize_target(&[other.clone(), device.clone()]).is_some());
            let replaced = GpuDevice {
                instance: "GPU-replacement".into(),
                ..device.clone()
            };
            assert!(authorize_target(&[other, replaced]).is_none());
            let mut bad_digest = grant(&bytes, "nvidia", vec![target]);
            bad_digest.digest.push('0');
            assert!(authorize(bad_digest, &bytes, &[device], None).is_none());
        }
    }

    #[test]
    #[ignore = "requires the packaged native Legion example"]
    fn legion_zip_only_authorizes_declared_wmi_channels_on_matching_machine() {
        let bytes = package("MIJIA_TEST_LEGION_NATIVE_PACKAGE");
        // Device discovery runs before UAC and may be unable to query Lenovo WMI instances.
        let machine = Identity {
            manufacturer: "LENOVO".into(),
            model: "82JU".into(),
            version: "Lenovo Legion R7000P2021H".into(),
            ..Default::default()
        };
        let authorize_method = |channel: &str, machine: &Identity| {
            authorize(
                grant(
                    &bytes,
                    "legion-zone-native",
                    vec![Target::Wmi {
                        channel: channel.into(),
                    }],
                ),
                &bytes,
                &[],
                Some(machine),
            )
        };
        for channel in [
            "power-mode-read",
            "power-mode-write",
            "gpu-mode-write",
            "overdrive-write",
            "touchpad-write",
        ] {
            assert!(authorize_method(channel, &machine).is_some(), "{channel}");
        }
        for channel in ["spl-write", "fan-curve-write", "battery-care-write", "undeclared-channel"] {
            assert!(authorize_method(channel, &machine).is_none(), "{channel}");
        }
        for other in [
            Identity::default(),
            Identity { model: "83DE0009CD".into(), ..machine.clone() },
            Identity { manufacturer: "Other manufacturer".into(), ..machine.clone() },
        ] {
            assert!(authorize_method("power-mode-write", &other).is_none());
        }
    }
}
