//! Only project allowlisted metadata. Never serialize a panel, error or context.
use super::*;
use observations::Sample;
use std::{collections::HashSet, sync::OnceLock};

pub(super) fn rules() -> &'static Value {
    static RULES: OnceLock<Value> = OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../website/feedback/feedback-vocabulary.json"
        ))
        .expect("feedback vocabulary")
    })
}
pub(super) fn known<'a>(key: &str, s: &'a str) -> Option<&'a str> {
    static INDEX: OnceLock<HashMap<&'static str, HashSet<&'static str>>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        rules()
            .as_object()
            .unwrap()
            .iter()
            .filter_map(|(k, v)| {
                Some((
                    k.as_str(),
                    v.as_array()?.iter().filter_map(Value::as_str).collect(),
                ))
            })
            .collect()
    });
    index.get(key)?.contains(s).then_some(s)
}
// Scan inside vendor suffixes too. Keep in sync with snapshot_v2.PRIVATE.
fn embedded_address(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes
        .windows(12)
        .any(|w| w.iter().all(u8::is_ascii_hexdigit))
        || [2, 4].into_iter().any(|group| {
            bytes.windows(12 + 12 / group - 1).any(|w| {
                w.iter().enumerate().all(|(i, b)| {
                    if i % (group + 1) == group {
                        matches!(b, b'.' | b'_' | b'-' | b':')
                    } else {
                        b.is_ascii_hexdigit()
                    }
                })
            })
        })
}
fn safe(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    !embedded_address(s)
        && !lower
            .as_bytes()
            .windows(9)
            .any(|c| c.iter().all(u8::is_ascii_digit))
        && !["token", "password", "cookie", "signature", "secret", "ssid"]
            .iter()
            .any(|w| lower.contains(w))
        && !lower
            .split(['.', ':', '_', '-'])
            .any(|w| matches!(w, "did" | "uid" | "mac" | "imei" | "ip" | "key"))
}
fn segment(s: &str, limit: usize) -> bool {
    !s.is_empty()
        && s.len() <= limit
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
pub(super) fn public_model(s: &str) -> bool {
    if s.len() > 98 || !safe(s) {
        return false;
    }
    let parts: Vec<_> = s.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| segment(p, 32))
        && parts[1].bytes().any(|c| c.is_ascii_alphabetic())
}
fn number(s: &str) -> bool {
    (1..=6).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit())
}
pub(super) fn firmware(s: &str) -> bool {
    if !s.is_ascii() || s.len() > 36 {
        return false;
    }
    let s = s.strip_prefix('v').unwrap_or(s);
    let (base, build) = s.split_once('_').map_or((s, None), |(a, b)| (a, Some(b)));
    let parts: Vec<_> = base.split('.').collect();
    if !parts.iter().all(|p| number(p)) {
        return false;
    }
    match build {
        Some(b) => parts.len() == 3 && b.split('.').count() <= 2 && b.split('.').all(number),
        None => {
            parts.len() == 3
                || parts.len() == 4
                    && parts
                        .iter()
                        .any(|p| p.parse::<u32>().is_ok_and(|n| n > 255))
        }
    }
}
pub(super) fn public_urn(s: &str, kind: &str) -> bool {
    if s.len() > 180 || !safe(s) {
        return false;
    }
    let parts: Vec<_> = s.split(':').collect();
    let hex = |x: &str| x.len() == 8 && x.bytes().all(|b| b.is_ascii_hexdigit());
    matches!(parts.len(), 7 | 8)
        && parts[..2] == ["urn", "miot-spec-v2"]
        && parts[2] == kind
        && known(kind, parts[3]).is_some()
        && hex(parts[4])
        && rules()["standardCodes"][kind][parts[3]]
            .as_array()
            .is_some_and(|codes| {
                codes.iter().any(|code| {
                    code.as_str()
                        .is_some_and(|c| c.eq_ignore_ascii_case(parts[4]))
                })
            })
        && segment(parts[5], 64)
        && number(parts[6])
        && parts.get(7).is_none_or(|x| hex(x))
}
fn iid(id: u32) -> bool {
    (1..=65535).contains(&id)
}
fn definition<'a>(parent: Option<&'a Value>, list: &str, id: u32) -> Option<&'a Value> {
    let mut matches = parent?[list].as_array()?.iter().filter(|x| x["iid"] == id);
    let value = matches.next()?;
    matches.next().is_none().then_some(value)
}
fn member(
    raw: Option<&Value>,
    kind: &str,
    id: u32,
    name: &str,
    role: Option<&str>,
    service: Option<&str>,
) -> Value {
    let standard = raw
        .and_then(|x| x["type"].as_str())
        .is_some_and(|u| public_urn(u, kind) && u.split(':').nth(3) == Some(name));
    let mut out = json!({"id":id,"name":known(kind,name),"vendorExtension":!standard});
    if let Some(service) = service {
        if !out["name"].is_null() && role.is_some_and(|s| s == format!("{service}.{name}")) {
            out["role"] = json!(role);
        }
    }
    out
}
pub(super) fn camera_eligible(d: &Device, typ: Option<&str>) -> bool {
    matches!(
        typ.and_then(|s| s.split(':').nth(3)),
        Some("camera" | "video-doorbell" | "doorbell")
    ) || d.model.contains(".camera.")
        || d.model.contains(".cateye.")
}

fn project(v: &Value, rule: &Value) -> Option<Value> {
    if let Some(list) = rule.as_array() {
        return list.contains(v).then(|| v.clone());
    }
    if let Some(limit) = rule.as_u64() {
        return v.as_u64().filter(|n| *n <= limit).map(Value::from);
    }
    match rule.as_str()? {
        "bool" => v.as_bool().map(Value::from),
        "code" => v
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .map(Value::from),
        "mode" => project(v, &rules()["mode"]),
        "lengths" => v
            .as_array()
            .filter(|a| a.len() == 5 && a.iter().all(|n| n.as_u64().is_some_and(|n| n <= 65535)))
            .map(|_| v.clone()),
        "timeline" => Some(Value::Array(
            v.as_array()?
                .iter()
                .take(5)
                .filter_map(|e| project(e, &json!("timing")))
                .filter(|e| e.get("stage").is_some() && e.get("ms").is_some())
                .collect(),
        )),
        branch => {
            let fields = rules()[if branch == "prior" { "camera" } else { branch }].as_object()?;
            let data = v.as_object()?;
            let mut out = serde_json::Map::new();
            for (key, rule) in fields {
                if branch == "prior"
                    && matches!(
                        key.as_str(),
                        "priorError"
                            | "playback"
                            | "secondaryPlayback"
                            | "timeline"
                            | "mediaProfile"
                            | "sdProfile"
                            | "batteryWake"
                    )
                {
                    continue;
                }
                if let Some(value) = data.get(key).and_then(|item| project(item, rule)) {
                    out.insert(key.clone(), value);
                }
            }
            Some(Value::Object(out))
        }
    }
}
pub(super) fn camera_summary(input: &Value) -> Value {
    project(input, &json!("camera")).unwrap_or_else(|| json!({}))
}
pub(super) fn age(seconds: u64) -> &'static str {
    match seconds {
        0..=59 => "fresh",
        60..=300 => "recent",
        _ => "stale",
    }
}
#[derive(Default)]
pub(super) struct Context {
    pub(super) live: bool,
    pub(super) sample: Sample,
    pub(super) region: Option<String>,
    pub(super) shared: Option<bool>,
    pub(super) virtual_shared: Option<bool>,
    pub(super) age: Option<u64>,
}
impl Context {
    pub(super) fn from_inner(inner: &Inner, d: &Device, home: &str, live: bool) -> Self {
        let home = inner.homes.iter().find(|h| h.id == home);
        Self {
            live,
            sample: inner.diagnostics.get(d),
            region: inner
                .cloud
                .as_ref()
                .map(|c| c.credentials.region.clone())
                .filter(|r| auth::validate_region(r).is_ok()),
            shared: home.map(|h| h.shared),
            virtual_shared: home.map(Home::is_shared_devices),
            age: inner
                .panel_updated_at
                .get(&d.did)
                .and_then(|at| epoch_secs().checked_sub(*at)),
        }
    }
}
fn did_kind(d: &Device) -> &'static str {
    if d.group_members.is_some() || d.did.starts_with("group.") {
        "group"
    } else if d.did.starts_with("blt.") {
        "blt"
    } else if d.did.starts_with("miwifi.") {
        "miwifi"
    } else if d.did.starts_with("ir.") {
        "ir"
    } else {
        "standard"
    }
}

fn allowed_reading(p: &Property, service: &str, v: &Value, has_meter: bool) -> bool {
    if p.format == "string"
        || !p.access.iter().any(|a| a == "read")
        || spec::validate_value(p, v).is_err()
    {
        return false;
    }
    if has_meter {
        return v.as_f64().is_some_and(|n| (0.0..1e8).contains(&n));
    }
    if !rules()["readingPairs"][service]
        .as_array()
        .is_some_and(|names| names.iter().any(|n| n == &p.name))
    {
        return false;
    }
    let unit = p.unit.as_deref().unwrap_or("none");
    if !rules()["readingUnits"][&p.name]
        .as_array()
        .is_some_and(|units| units.iter().any(|u| u == unit))
    {
        return false;
    }
    let rule = &rules()["readings"][&p.name];
    match rule.as_str() {
        Some("bool") => v.is_boolean(),
        Some("level") if p.value_list.is_none() => v.as_u64().is_some_and(|n| n <= 100),
        Some("enum" | "level") => {
            p.value_list.is_some() && v.as_i64().is_some_and(|n| n.unsigned_abs() <= 65535)
        }
        _ => rule.as_array().is_some_and(|bounds| {
            v.as_f64().is_some_and(|n| {
                n >= bounds[0].as_f64().unwrap() && n <= bounds[1].as_f64().unwrap()
            })
        }),
    }
}
fn bounded(n: &f64) -> bool {
    n.is_finite() && n.abs() <= 1e12
}
struct Projection<'a> {
    panel: &'a DevicePanel,
    sample: &'a Sample,
    live: bool,
    sensitive: bool,
    truncated: bool,
}
impl Projection<'_> {
    fn property(
        &mut self,
        service: &Service,
        p: &Property,
        raw: Option<&Value>,
        owner: Option<&str>,
        standard: bool,
    ) -> Value {
        let binding = self.panel.capabilities.as_ref().and_then(|c| {
            c.properties
                .iter()
                .find(|b| b.siid == service.siid && b.piid == p.piid)
        });
        let mut out = member(
            raw,
            "property",
            p.piid,
            &p.name,
            binding.map(|b| b.role.as_str()),
            owner,
        );
        let standard = standard && out["vendorExtension"] == false;
        out["format"] = json!(if spec::supported_format(&p.format) {
            &p.format
        } else {
            "unknown"
        });
        out["supported"] = json!(p.unsupported_reason.is_none());
        out["unit"] = json!(p.unit.as_deref().and_then(|s| known("unit", s)));
        out["range"] = json!(p
            .value_range
            .as_ref()
            .filter(|r| r.len() == 3 && r.iter().all(bounded)));
        out["access"] = json!(["read", "write", "notify"]
            .into_iter()
            .filter(|s| p.access.iter().any(|a| a == s))
            .collect::<Vec<_>>());
        if let Some(b) = binding.filter(|b| {
            matches!(
                b.kind.as_str(),
                "power" | "toggle" | "enum" | "range" | "command" | "reading"
            )
        }) {
            out["binding"] = json!(b.kind);
        }
        let mut choices = Vec::new();
        for c in p.value_list.iter().flatten() {
            if choices.len() == 128 {
                self.truncated = true;
                break;
            }
            let Some(n) = c.value.as_i64().filter(|v| v.unsigned_abs() <= 65535) else {
                continue;
            };
            let mut choice = json!({"value":n});
            if standard && c.description.len() <= 32 {
                let label = c.description.trim().to_ascii_lowercase().replace(' ', "-");
                if known("choice", &label).is_some() {
                    choice["name"] = json!(label);
                }
            }
            choices.push(choice);
        }
        out["choices"] = Value::Array(choices);
        if !p.access.iter().any(|a| a == "read") {
            return out;
        }
        let observed = self
            .sample
            .reads
            .get(&(service.siid, p.piid))
            .filter(|r| self.live || r.failed);
        let failed = observed.is_some_and(|r| r.failed);
        let fallback = self.live && p.last_reported.is_some();
        let code = p
            .code
            .filter(|n| {
                !failed
                    && self.live
                    && *n != 0
                    && (*n != -1 || observed.is_some_and(|r| r.actual_minus_one))
            })
            .and_then(|n| i32::try_from(n).ok());
        let direct = !failed && self.live && p.code == Some(0);
        let state = if direct && p.value.is_some() {
            observations::value_state(p, p.value.as_ref().unwrap())
        } else {
            observed.and_then(|r| r.invalid).unwrap_or("null")
        };
        let status = if fallback && (!direct || p.value.is_none()) {
            "reportedFallback"
        } else if direct {
            "ok"
        } else if code.is_some() || observed.is_some() {
            "error"
        } else {
            "unread"
        };
        out["readStatus"] = json!(status);
        out["valueState"] = json!(state);
        out["hasReportedFallback"] = json!(fallback);
        if let Some(code) = code {
            out["code"] = json!(code);
        }
        let meter = crate::energy::meter::display(self.panel, p);
        let exact =
            meter.is_some() && crate::energy::meter::verified_binding(self.panel, service, p);
        if let Some(Some(m)) = meter.filter(|_| {
            (standard || exact)
                && public_model(&self.panel.model)
                && out["name"].is_string()
                && owner.is_some()
                && self
                    .panel
                    .spec_type
                    .as_deref()
                    .is_some_and(|u| public_urn(u, "device"))
        }) {
            out["meter"] = json!({"divisor":m.divisor,"unit":m.unit});
        }
        if direct
            && state == "present"
            && !self.sensitive
            && (standard || exact)
            && p.unsupported_reason.is_none()
            && self.panel.unsupported_reason.is_none()
            && p.siid == service.siid
            && observed.and_then(|r| r.direct.as_ref()).is_some_and(|v| {
                p.value
                    .as_ref()
                    .is_some_and(|current| *v == crate::mcp_core::fingerprint(current))
            })
            && p.value_list
                .as_ref()
                .is_none_or(|_| p.value.as_ref().is_some_and(|v| v.as_i64().is_some()))
            && p.value_range.as_ref().is_none_or(|range| {
                p.value
                    .as_ref()
                    .and_then(Value::as_f64)
                    .is_some_and(|n| range.len() == 3 && n >= range[0] && n <= range[1])
            })
            && p.value_range
                .as_ref()
                .is_none_or(|r| r.len() == 3 && r.iter().all(bounded) && r[2] >= 1e-12)
            && p.value_list
                .as_ref()
                .is_none_or(|l| l.len() == out["choices"].as_array().unwrap().len())
        {
            if let Some(v) = p
                .value
                .as_ref()
                .filter(|v| allowed_reading(p, &service.name, v, out.get("meter").is_some()))
            {
                out["cachedValue"] = v.clone();
            }
        }
        out
    }
}

fn add_members(
    out: &mut Value,
    panel: &DevicePanel,
    sample: &Sample,
    raw: Option<&Value>,
    sensitive: bool,
    live: bool,
) {
    let mut projection = Projection {
        panel,
        sample,
        sensitive,
        live,
        truncated: false,
    };
    let mut services = Vec::new();
    let mut count = 0;
    // Allocate the budget per field: an oversized extension cannot displace a later bound control.
    let mut pending = Vec::new();
    let mut seen = HashSet::new();
    for s in panel.services.iter().filter(|s| iid(s.siid)) {
        if !seen.insert(s.siid) {
            projection.truncated = true;
            continue;
        }
        let mut ids_seen = HashSet::new();
        let source = definition(raw, "services", s.siid);
        let mut service = member(source, "service", s.siid, &s.name, None, None);
        let owner = known("service", &s.name);
        let standard = service["vendorExtension"] == false;
        service["properties"] = json!([]);
        service["events"] = json!([]);
        service["actions"] = json!([]);
        let si = services.len();
        services.push(service);
        let start = pending.len();
        for p in s.properties.iter().filter(|p| iid(p.piid)) {
            if !ids_seen.insert(("property", p.piid)) {
                projection.truncated = true;
                continue;
            }
            let v = projection.property(
                s,
                p,
                definition(source, "properties", p.piid),
                owner,
                standard,
            );
            let priority = if v.get("role").is_some()
                || v.get("code").is_some()
                || v.get("meter").is_some()
                || matches!(
                    v["valueState"].as_str(),
                    Some("typeMismatch" | "outOfRange")
                )
                || v["readStatus"] == "error"
            {
                0
            } else if v["vendorExtension"] == false {
                1
            } else {
                2
            };
            pending.push((priority, si, "properties", v));
        }
        let ids = |a: &[u32]| {
            a.iter()
                .copied()
                .filter(|&n| iid(n))
                .take(64)
                .collect::<Vec<_>>()
        };
        for a in s.actions.iter().filter(|a| iid(a.aiid)) {
            if !ids_seen.insert(("action", a.aiid)) {
                projection.truncated = true;
                continue;
            }
            let role = panel.capabilities.as_ref().and_then(|c| {
                c.actions
                    .iter()
                    .find(|b| b.siid == s.siid && b.aiid == a.aiid)
            });
            let mut v = member(
                definition(source, "actions", a.aiid),
                "action",
                a.aiid,
                &a.name,
                role.map(|b| b.role.as_str()),
                owner,
            );
            v["inputs"] = json!(ids(&a.inputs));
            v["outputs"] = json!(ids(&a.out));
            v["supported"] = json!(a.unsupported_reason.is_none());
            projection.truncated |= a.inputs.len() > 64 || a.out.len() > 64;
            pending.push((
                if role.is_some() {
                    0
                } else if v["vendorExtension"] == false {
                    1
                } else {
                    2
                },
                si,
                "actions",
                v,
            ));
        }
        for e in s.events.iter().filter(|e| iid(e.eiid)) {
            if !ids_seen.insert(("event", e.eiid)) {
                projection.truncated = true;
                continue;
            }
            let role = panel.capabilities.as_ref().and_then(|c| {
                c.events
                    .iter()
                    .find(|b| b.siid == s.siid && b.eiid == e.eiid)
            });
            let mut v = member(
                definition(source, "events", e.eiid),
                "event",
                e.eiid,
                &e.name,
                role.map(|b| b.role.as_str()),
                owner,
            );
            v["arguments"] = json!(ids(&e.arguments));
            projection.truncated |= e.arguments.len() > 64;
            pending.push((
                if role.is_some() {
                    0
                } else if v["vendorExtension"] == false {
                    1
                } else {
                    2
                },
                si,
                "events",
                v,
            ));
        }
        if start == pending.len() {
            pending.push((2, si, "", Value::Null));
        }
    }
    pending.sort_by_key(|(priority, _, _, _)| *priority);
    let mut selected = HashSet::new();
    let mut bytes = out.to_string().len();
    let mut labels = vec![];
    for (_, si, key, mut item) in pending {
        let fresh = !selected.contains(&si);
        if fresh && selected.len() >= 128 || !key.is_empty() && count >= 1024 {
            projection.truncated = true;
            continue;
        }
        let mut names = Vec::new();
        if let Some(choices) = item.get_mut("choices").and_then(Value::as_array_mut) {
            for (i, c) in choices.iter_mut().enumerate() {
                if let Some(n) = c.as_object_mut().unwrap().remove("name") {
                    names.push((i, n));
                }
            }
        }
        let cost = if fresh {
            services[si].to_string().len() + 1
        } else {
            0
        } + item.to_string().len()
            + 1;
        if bytes + cost > 500_000 {
            projection.truncated = true;
            continue;
        }
        bytes += cost;
        selected.insert(si);
        if key.is_empty() {
            continue;
        }
        let list = services[si][key].as_array_mut().unwrap();
        if !names.is_empty() {
            labels.push((si, list.len(), names));
        }
        list.push(item);
        count += 1;
    }
    for (si, index, names) in labels {
        for (i, n) in names {
            let cost = n.to_string().len() + 8;
            if bytes + cost > 500_000 {
                projection.truncated = true;
                break;
            }
            services[si]["properties"][index]["choices"][i]["name"] = n;
            bytes += cost;
        }
    }
    out["services"] = Value::Array(
        services
            .into_iter()
            .enumerate()
            .filter_map(|(i, v)| selected.contains(&i).then_some(v))
            .collect(),
    );
    out["truncated"] = json!(projection.truncated);
    if out.to_string().len() > 512_000 {
        out["services"] = json!([]);
        out["truncated"] = json!(true);
    }
}

pub(super) fn snapshot(
    d: &Device,
    panel: Option<&DevicePanel>,
    raw: Option<&Value>,
    cx: Context,
) -> Value {
    #[cfg(windows)]
    let build = Some(windows_version::OsVersion::current().build);
    #[cfg(not(windows))]
    let build: Option<u32> = None;
    let model = if public_model(&d.model) {
        &d.model
    } else {
        "unknown"
    };
    let typ = panel
        .and_then(|p| p.spec_type.as_deref())
        .or(d.spec_type.as_deref())
        .filter(|t| public_urn(t, "device"));
    let source = if panel.is_none() {
        "none"
    } else if cx.live {
        "live"
    } else {
        "specCache"
    };
    let mut out = json!({
        "schemaVersion":2,"version":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "model":model,"specType":typ,"region":cx.region,"firmware":d.firmware_version.as_deref().filter(|s|firmware(s)),
        "online":d.online,"build":build,"sharedReadOnly":d.shared_read_only,"individuallyShared":d.is_individually_shared(),
        "didKind":did_kind(d),
        "isSplitChannel":d.split_route.is_some(),"controlServiceId":d.control_service_id.filter(|&n|iid(n)),
        "groupMemberCount":d.group_members.as_ref().and_then(|v|u16::try_from(v.len()).ok()),
        "hasPartner":d.partner_id.as_deref().is_some_and(|s|!s.is_empty()),
        "panelSource":source,"panelAgeBucket":cx.age.filter(|_|cx.live).map(age).unwrap_or("none"),
        "uiTemplate":cx.sample.template,"largeCardLayout":cx.sample.layout,"recentErrors":cx.sample.errors(),
        "services":[],"truncated":false
    });
    if let Some(shared) = cx.shared {
        out["homeShared"] = json!(shared);
    }
    if let Some(virtual_shared) = cx.virtual_shared {
        out["virtualShared"] = json!(virtual_shared);
    }
    if d.unsupported_reason.is_some() {
        out["unsupportedKind"] = json!("device");
    } else if panel.is_some_and(|p| p.unsupported_reason.is_some()) {
        out["unsupportedKind"] = json!("panel");
    } else if d.shared_read_only {
        out["unsupportedKind"] = json!("readOnly");
    }
    if camera_eligible(d, typ)
        && (model != "unknown"
            || matches!(
                typ.and_then(|s| s.split(':').nth(3)),
                Some("camera" | "video-doorbell" | "doorbell")
            ))
    {
        use crate::camera::profiles;
        let mut camera = camera_summary(&cx.sample.camera);
        camera["mediaProfile"] =
            json!(profiles::media_for(&d.model, d.firmware_version.as_deref()).is_some());
        camera["sdProfile"] = json!(profiles::sd(&d.model).is_some());
        camera["batteryWake"] = json!(profiles::has_battery_wake(&d.model));
        out["camera"] = camera;
        if let Some(eligible) = d.camera_profile_eligible {
            out["cameraProfileEligible"] = json!(eligible);
        }
    }
    if let Some(p) = panel {
        let raw = raw.filter(|s| typ.is_some() && s["type"].as_str() == typ);
        let mut sensitive = typ.is_none()
            || model == "unknown"
            || [
                model.split('.').nth(1),
                typ.and_then(|s| s.split(':').nth(3)),
            ]
            .into_iter()
            .flatten()
            .any(|s| known("sensitiveCategories", &s.to_ascii_lowercase()).is_some());
        out["washerDrumsCount"] = json!(p.washer_drums.len().min(65535));
        out["hasPurifier"] = json!(p.purifier.is_some());
        out["hasDispenser"] = json!(p.dispenser.is_some());
        if let Some(c) = &p.capabilities {
            sensitive |= matches!(c.family.as_str(), "security" | "health")
                || c.category
                    .as_deref()
                    .is_some_and(|s| known("sensitiveCategories", s).is_some());
            out["capabilities"] = json!({"family":known("family",&c.family),"category":c.category.as_deref().and_then(|s|known("device",s)),
                "profile":if c.profile=="standard"{"standard"}else{"none"},"version":c.version,"readOnly":c.read_only,
                "standard":c.profile=="standard","properties":c.properties.len().min(65535),"actions":c.actions.len().min(65535),
                "events":c.events.len().min(65535),"privateFeatures":c.private_features.iter().filter_map(|f|known("feature",&f.feature)).take(64).collect::<Vec<_>>()});
        }
        add_members(&mut out, p, &cx.sample, raw, sensitive, cx.live);
    }
    out
}
