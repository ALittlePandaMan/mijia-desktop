//! Bounded Windows diagnostics. The worker returns only optional verdicts.
use super::lan::Interface as LanInterface;
use crate::error::CameraNetworkHealth;
use std::{
    net::Ipv4Addr,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::Interface,
    Win32::{
        NetworkManagement::WindowsFirewall::*,
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_APARTMENTTHREADED,
            },
            Ole::IEnumVARIANT,
            Variant::{VariantClear, VARIANT, VT_DISPATCH, VT_EMPTY, VT_NULL},
        },
    },
};
use windows_sys::Win32::NetworkManagement::IpHelper::SendARP;

const BUDGET: Duration = Duration::from_millis(500);
static BUSY: AtomicBool = AtomicBool::new(false);

trait Reader {
    fn arp(&self, target: Ipv4Addr, source: Ipv4Addr) -> Option<bool>;
    fn firewall(&self, stop_at: Instant) -> CameraNetworkHealth;
}

fn collect(
    reader: impl Reader,
    host: Ipv4Addr,
    local: Option<Ipv4Addr>,
    deadline: Instant,
    mut publish: impl FnMut(CameraNetworkHealth),
) {
    // Reserve at least 150ms for SendARP so large Windows Firewall rule tables
    // cannot starve LAN ARP reachability checks.
    let fw_deadline = deadline
        .checked_sub(Duration::from_millis(150))
        .unwrap_or(deadline);
    let mut health = reader.firewall(fw_deadline);
    publish(health.clone());
    if let Some(source) = local.filter(|_| Instant::now() < deadline) {
        health.arp_reachable = reader.arp(host, source);
        publish(health);
    }
}

pub(super) fn probe(
    host: Ipv4Addr,
    interface: Option<LanInterface>,
    stop: &AtomicBool,
) -> CameraNetworkHealth {
    if stop.load(Ordering::Acquire) || BUSY.swap(true, Ordering::AcqRel) {
        return CameraNetworkHealth::default();
    }
    let deadline = Instant::now() + BUDGET;
    let (tx, rx) = mpsc::sync_channel(2);
    let result = std::thread::Builder::new()
        .name("camera-network-health".into())
        .spawn(move || {
            struct Release;
            impl Drop for Release {
                fn drop(&mut self) {
                    BUSY.store(false, Ordering::Release);
                }
            }
            let _release = Release;
            collect(
                WindowsReader,
                host,
                interface.map(|entry| entry.source),
                deadline,
                |health| {
                    let _ = tx.send(health);
                },
            );
        });
    if result.is_err() {
        BUSY.store(false, Ordering::Release);
        return CameraNetworkHealth::default();
    }
    let mut latest = CameraNetworkHealth::default();
    while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(25));
        match rx.recv_timeout(wait) {
            Ok(health) => latest = health,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    if stop.load(Ordering::Acquire) {
        CameraNetworkHealth::default()
    } else {
        latest
    }
}

struct WindowsReader;

impl Reader for WindowsReader {
    fn arp(&self, target: Ipv4Addr, source: Ipv4Addr) -> Option<bool> {
        let mut address = [0u32; 2];
        let mut length = 6u32;
        let result = unsafe {
            SendARP(
                u32::from_ne_bytes(target.octets()),
                u32::from_ne_bytes(source.octets()),
                address.as_mut_ptr().cast(),
                &mut length,
            )
        };
        match result {
            0 if length == 6 => Some(true),
            // ERROR_BAD_NET_NAME / ERROR_NOT_FOUND: no neighbor was found.
            67 | 1168 => Some(false),
            _ => None,
        }
    }

    fn firewall(&self, stop_at: Instant) -> CameraNetworkHealth {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return CameraNetworkHealth::default();
        }
        let _apartment = Apartment;
        read_firewall(stop_at).unwrap_or_default()
    }
}

fn unanimous(values: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let mut values = values;
    let first = values.next()??;
    values.all(|value| value == Some(first)).then_some(first)
}

fn read_firewall(deadline: Instant) -> Option<CameraNetworkHealth> {
    // All COM objects and strings stay on this read-only STA worker.
    unsafe {
        let policy: INetFwPolicy2 =
            CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER).ok()?;
        let active = policy.CurrentProfileTypes().ok()?;
        let profiles = [
            NET_FW_PROFILE2_DOMAIN,
            NET_FW_PROFILE2_PRIVATE,
            NET_FW_PROFILE2_PUBLIC,
        ];
        let active_profiles = || {
            profiles
                .into_iter()
                .filter(|profile| active & profile.0 != 0)
        };
        let firewall_enabled = unanimous(active_profiles().map(|profile| {
            policy
                .get_FirewallEnabled(profile)
                .ok()
                .map(|enabled| enabled.as_bool())
        }));
        let outbound_default_blocked = unanimous(active_profiles().map(|profile| {
            policy
                .get_DefaultOutboundAction(profile)
                .ok()
                .map(|action| action == NET_FW_ACTION_BLOCK)
        }));
        let inbound_default_blocked = unanimous(active_profiles().map(|profile| {
            policy
                .get_DefaultInboundAction(profile)
                .ok()
                .map(|action| action == NET_FW_ACTION_BLOCK)
        }));
        let (firewall_block_rule, inbound_allow_rule) = match firewall_enabled {
            Some(true) => inspect_rules(&policy, active, deadline),
            Some(false) => (Some(false), None),
            None => (None, None),
        };
        Some(CameraNetworkHealth {
            firewall_enabled,
            outbound_default_blocked,
            inbound_default_blocked,
            inbound_allow_rule,
            firewall_block_rule,
            arp_reachable: None,
        })
    }
}

struct RuleValue(VARIANT);

impl Drop for RuleValue {
    fn drop(&mut self) {
        let _ = unsafe { VariantClear(&mut self.0) };
    }
}

fn normalize_rule_path(raw: &str) -> &str {
    let trimmed = raw.trim().trim_matches('"');
    trimmed
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| trimmed.strip_prefix(r"\\?\"))
        .unwrap_or(trimmed)
}

fn is_wildcard_interface_types(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.is_empty() || trimmed == "*" || trimmed.eq_ignore_ascii_case("all")
}

fn inspect_rules(
    policy: &INetFwPolicy2,
    active: i32,
    deadline: Instant,
) -> (Option<bool>, Option<bool>) {
    let Some(exe) = std::env::current_exe().ok() else {
        return (None, None);
    };
    let Some(exe) = exe.to_str().map(normalize_rule_path) else {
        return (None, None);
    };
    unsafe {
        let Ok(rules) = policy
            .Rules()
            .and_then(|r| r._NewEnum())
            .and_then(|e| e.cast::<IEnumVARIANT>())
        else {
            return (None, None);
        };
        let mut scoped_block = false;
        let mut scoped_allow = false;
        let mut blocked = false;
        let mut allowed_inbound = false;
        for _ in 0..2048 {
            if Instant::now() >= deadline {
                return (
                    blocked.then_some(true),
                    allowed_inbound.then_some(true),
                );
            }
            let mut value = RuleValue(VARIANT::default());
            let mut fetched = 0;
            if rules
                .Next(std::slice::from_mut(&mut value.0), &mut fetched)
                .ok()
                .is_err()
            {
                return (None, None);
            }
            if fetched == 0 {
                let block_verdict = if blocked {
                    Some(true)
                } else {
                    (!scoped_block).then_some(false)
                };
                let allow_verdict = if allowed_inbound {
                    Some(true)
                } else {
                    (!scoped_allow).then_some(false)
                };
                return (block_verdict, allow_verdict);
            }
            let entry = &value.0.Anonymous.Anonymous;
            if entry.vt != VT_DISPATCH {
                return (None, None);
            }
            let Some(rule) = entry
                .Anonymous
                .pdispVal
                .as_ref()
                .and_then(|d| d.cast::<INetFwRule>().ok())
            else {
                return (None, None);
            };
            let Ok(enabled) = rule.Enabled() else { continue };
            let Ok(action) = rule.Action() else { continue };
            let Ok(rule_profiles) = rule.Profiles() else { continue };
            if !enabled.as_bool() || (rule_profiles & active) == 0 {
                continue;
            }
            let is_block = action == NET_FW_ACTION_BLOCK;
            let is_allow = action == NET_FW_ACTION_ALLOW;
            if !is_block && !is_allow {
                continue;
            }
            let Ok(protocol) = rule.Protocol() else { continue };
            if !matches!(protocol, 17 | 256) {
                continue;
            }
            let Ok(direction) = rule.Direction() else { continue };
            let Ok(executable) = rule.ApplicationName() else { continue };
            let executable = executable.to_string();
            let executable = normalize_rule_path(&executable);
            if !executable.eq_ignore_ascii_case(exe) {
                if executable.contains('%') {
                    if is_block {
                        scoped_block = true;
                    } else if direction == NET_FW_RULE_DIR_IN {
                        scoped_allow = true;
                    }
                }
                continue;
            }
            let Ok(interfaces_raw) = rule.Interfaces() else { continue };
            let interfaces = RuleValue(interfaces_raw);
            let all_interfaces = matches!(interfaces.0.Anonymous.Anonymous.vt, VT_EMPTY | VT_NULL);
            let any = |value: windows::core::BSTR| value.is_empty() || value.to_string() == "*";
            let (Ok(iface_types), Ok(svc), Ok(local_ports), Ok(remote_ports), Ok(local_addrs), Ok(remote_addrs)) = (
                rule.InterfaceTypes(),
                rule.ServiceName(),
                rule.LocalPorts(),
                rule.RemotePorts(),
                rule.LocalAddresses(),
                rule.RemoteAddresses(),
            ) else {
                continue;
            };
            let covers_all = (rule_profiles & active) == active
                && all_interfaces
                && is_wildcard_interface_types(&iface_types.to_string())
                && svc.is_empty()
                && any(local_ports)
                && any(remote_ports)
                && any(local_addrs)
                && any(remote_addrs);
            if is_block {
                if covers_all {
                    blocked = true;
                } else {
                    scoped_block = true;
                }
            } else if is_allow && direction == NET_FW_RULE_DIR_IN {
                if covers_all {
                    allowed_inbound = true;
                } else {
                    scoped_allow = true;
                }
            }
        }
        (blocked.then_some(true), allowed_inbound.then_some(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn mixed_or_unavailable_profiles_do_not_produce_a_verdict() {
        assert_eq!(unanimous([Some(true), Some(false)].into_iter()), None);
        assert_eq!(unanimous([Some(true), None].into_iter()), None);
        assert_eq!(
            unanimous([Some(false), Some(false)].into_iter()),
            Some(false)
        );
    }

    #[test]
    fn only_a_selected_source_permits_arp_and_the_result_contains_no_addresses() {
        struct Mock<'a>(&'a Cell<u32>);
        impl Reader for Mock<'_> {
            fn arp(&self, _: Ipv4Addr, _: Ipv4Addr) -> Option<bool> {
                self.0.set(self.0.get() + 1);
                Some(false)
            }
            fn firewall(&self, _: Instant) -> CameraNetworkHealth {
                CameraNetworkHealth {
                    firewall_enabled: Some(true),
                    ..CameraNetworkHealth::default()
                }
            }
        }
        let calls = Cell::new(0);
        let target = Ipv4Addr::new(192, 168, 88, 20);
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut partial = Vec::new();
        collect(Mock(&calls), target, None, deadline, |health| {
            partial.push(health)
        });
        assert_eq!(partial.len(), 1);
        assert!(partial[0].arp_reachable.is_none());
        assert_eq!(calls.get(), 0);
        partial.clear();
        collect(
            Mock(&calls),
            target,
            Some(Ipv4Addr::new(192, 168, 88, 21)),
            deadline,
            |health| partial.push(health),
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(partial.len(), 2);
        assert!(partial[0].arp_reachable.is_none());
        assert_eq!(
            serde_json::to_value(&partial[1]).unwrap(),
            serde_json::json!({
                "arpReachable": false, "firewallEnabled": true,
            })
        );
    }

    #[test]
    fn firewall_helpers_handle_extended_paths_all_interface_types_and_arp_budget() {
        assert_eq!(
            normalize_rule_path(r"\\?\C:\Program Files\MijiaDesktop\mijia-desktop.exe"),
            r"C:\Program Files\MijiaDesktop\mijia-desktop.exe"
        );
        assert_eq!(
            normalize_rule_path(r#" "\\?\C:\app\mijia.exe" "#),
            r"C:\app\mijia.exe"
        );
        assert!(is_wildcard_interface_types("All"));
        assert!(is_wildcard_interface_types("all"));
        assert!(is_wildcard_interface_types("*"));
        assert!(is_wildcard_interface_types(""));
        assert!(!is_wildcard_interface_types("Wireless"));

        struct SlowFirewall<'a>(&'a Cell<bool>);
        impl Reader for SlowFirewall<'_> {
            fn arp(&self, _: Ipv4Addr, _: Ipv4Addr) -> Option<bool> {
                self.0.set(true);
                Some(true)
            }
            fn firewall(&self, stop_at: Instant) -> CameraNetworkHealth {
                // Respect the reserved sub-deadline so SendARP still gets budget.
                while Instant::now() < stop_at {
                    std::thread::sleep(Duration::from_millis(5));
                }
                CameraNetworkHealth {
                    firewall_enabled: Some(true),
                    ..CameraNetworkHealth::default()
                }
            }
        }
        let arp_ran = Cell::new(false);
        let mut results = Vec::new();
        collect(
            SlowFirewall(&arp_ran),
            Ipv4Addr::new(192, 168, 1, 20),
            Some(Ipv4Addr::new(192, 168, 1, 10)),
            Instant::now() + Duration::from_millis(250),
            |h| results.push(h),
        );
        assert!(arp_ran.get(), "SendARP must still execute after firewall sub-deadline");
        assert_eq!(results.last().and_then(|h| h.arp_reachable), Some(true));
    }
}
