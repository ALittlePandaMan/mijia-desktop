#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
use mijia_hardware_broker::{
    gpu, peer,
    protocol::{self, Fan, Recovery, Target},
    wmi,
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
                        wmi::run(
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
    std::collections::BTreeMap<String, mijia_hardware_broker::types::InlineRule>,
)> {
    let inventory = if grant.targets.iter().any(|target| target.device().is_some()) {
        gpu::inventory()
    } else {
        Vec::new()
    };
    let manifest: mijia_hardware_broker::types::BrokerManifest =
        serde_json::from_slice(bytes).ok()?;
    let classes = manifest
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
    machine: Option<&mijia_hardware_broker::types::Identity>,
) -> Option<(
    Vec<Target>,
    std::collections::BTreeMap<String, mijia_hardware_broker::types::InlineRule>,
)> {
    use mijia_hardware_broker::types::BrokerManifest;
    use sha2::{Digest, Sha256};
    if !(1..=64).contains(&grant.targets.len())
        || grant.digest != format!("{:x}", Sha256::digest(bytes))
        || grant.targets.iter().any(|target| !target.valid())
    {
        return None;
    }
    let manifest: BrokerManifest = serde_json::from_slice(bytes).ok()?;
    let system = manifest
        .devices
        .iter()
        .find(|model| model.id == grant.model)?
        .system
        .as_ref()?;
    let wmi_rules = authorize_targets(system, &grant.targets, inventory, machine)?;
    Some((grant.targets, wmi_rules))
}

#[cfg(windows)]
fn authorize_targets(
    system: &mijia_hardware_broker::types::System,
    targets: &[Target],
    inventory: &[gpu::GpuDevice],
    machine: Option<&mijia_hardware_broker::types::Identity>,
) -> Option<std::collections::BTreeMap<String, mijia_hardware_broker::types::InlineRule>> {
    use mijia_hardware_broker::types::{InlineRule, Operation};
    let mut wmi_rules = std::collections::BTreeMap::new();
    let approved_wmi = machine.is_some_and(|identity| system.matches(identity));
    for target in targets {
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
                (_, Target::Wmi { channel: target_id }) if rule.uses_wmi_broker() => {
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
    Some(wmi_rules)
}

#[cfg(windows)]
fn entry() -> Option<()> {
    use mijia_hardware_broker::{protocol::v3::BrokerMode, recovery_v3, service};
    use std::path::PathBuf;
    use windows_sys::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return None;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--service" => service::run_windows_service().ok(),
        [flag] if flag == "--probe-session0" => {
            let report = service::probe_session0_drivers();
            if let Ok(text) = serde_json::to_string_pretty(&report) {
                println!("{text}");
            }
            Some(())
        }
        [flag, client_exe] if flag == "--install-service" => {
            service::install_service(&PathBuf::from(client_exe)).ok()
        }
        [flag] if flag == "--stop-service" => service::stop_service().ok(),
        [flag] if flag == "--remove-service" => service::remove_service().ok(),
        [flag, pid_str] if flag == "--restore-v3" => {
            let pid = pid_str.parse::<u32>().ok()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            let res = runtime.block_on(recovery_v3::serve_v3_watchdog(pid));
            runtime.shutdown_timeout(std::time::Duration::from_secs(1));
            res.ok()
        }
        [flag, id_str, pid_str] if flag == "--v3-session" || flag == "--interactive-worker" => {
            let id = uuid::Uuid::parse_str(id_str).ok()?;
            let pid = pid_str.parse::<u32>().ok()?;
            let mode = if flag == "--interactive-worker" {
                BrokerMode::InteractiveWorker
            } else {
                BrokerMode::Session
            };
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            let res = runtime.block_on(service::serve_v3_session(id, pid, mode));
            runtime.shutdown_timeout(std::time::Duration::from_secs(1));
            res.ok()
        }
        [mode, pid_str] => {
            let pid = pid_str.parse::<u32>().ok()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            let result = if mode == "--restore" {
                runtime.block_on(recovery::serve(pid))
            } else {
                runtime.block_on(serve(uuid::Uuid::parse_str(mode).ok()?, pid))
            };
            runtime.shutdown_timeout(std::time::Duration::from_secs(1));
            result.ok()
        }
        _ => None,
    }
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
    use mijia_hardware_broker::types::{GpuDevice, GpuFanControl, GpuVendor, Identity, Pci};
    use sha2::{Digest, Sha256};

    fn grant(bytes: &[u8], model: &str, targets: Vec<Target>) -> protocol::Grant {
        protocol::Grant {
            digest: format!("{:x}", Sha256::digest(bytes)),
            model: model.into(),
            targets,
        }
    }

    #[test]
    fn gpu_manifest_authorizes_only_the_resolved_device_on_each_board() {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "devices": [{
                "id": "nvidia",
                "system": {
                    "match": [{ "gpu": "nvidia" }],
                    "channels": {
                        "fan-mode": { "control": "fan", "capability": "gpu", "operation": "write" }
                    },
                    "operations": {
                        "fan-mode": { "kind": "gpuFan", "vendor": "nvidia", "control": "fanMode", "fan": 0 }
                    }
                }
            }]
        }))
        .unwrap();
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
    fn wmi_grants_require_a_matching_machine_and_declared_channel() {
        let system = serde_json::from_value(serde_json::json!({
            "manufacturer": "Fixture", "models": ["Notebook"],
            "channels": {
                "mode-read": {"control":"mode", "capability":"wmi", "operation":"read"},
                "mode-write": {"control":"mode", "capability":"wmi", "operation":"write"}
            },
            "operations": {
                "mode-read": {"kind":"wmiMethod", "class":"Fixture_Controller",
                    "method":"GetMode", "operation":"read", "output":"Value"},
                "mode-write": {"kind":"wmiMethod", "class":"Fixture_Controller",
                    "method":"SetMode", "operation":"write",
                    "arguments":{"Mode":{"kind":"integer", "min":0, "max":2, "step":1}}}
            }
        })).unwrap();
        let machine = Identity {
            manufacturer: "Fixture".into(),
            model: "Notebook".into(),
            ..Default::default()
        };
        let target = |name: &str| Target::Wmi { channel: name.into() };
        let allowed = [target("mode-read"), target("mode-write")];
        let rules = authorize_targets(&system, &allowed, &[], Some(&machine)).unwrap();
        assert_eq!(rules.len(), 2);
        let mixed = [target("mode-read"), target("unknown")];
        assert!(authorize_targets(&system, &mixed, &[], Some(&machine)).is_none());
        assert!(authorize_targets(&system, &allowed, &[], None).is_none());
        for other in [
            Identity { model: "Other".into(), ..machine.clone() },
            Identity { manufacturer: "Other".into(), ..machine.clone() },
        ] {
            assert!(authorize_targets(&system, &allowed, &[], Some(&other)).is_none());
        }
    }
}
