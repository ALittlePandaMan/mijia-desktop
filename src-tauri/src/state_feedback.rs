//! The only path from a local device to the feedback service. Never serialize
//! Device, DevicePanel, cloud errors, or user-provided metadata directly.
use super::*;
use serde_json::json;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const ENDPOINT: &str = "https://mijia.panda626.site/api/feedback/v1/reports";

pub(super) struct Preview {
    id: String,
    device: Device,
    snapshot: Value,
    cancel: CancellationToken,
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn main_only(window: &tauri::WebviewWindow) -> Result<()> {
    if window.label() != "main" {
        return Err(AppError::stale());
    }
    Ok(())
}

fn same_device(inner: &Inner, device: &Device) -> bool {
    inner.devices.iter().any(|d| {
        d.did == device.did
            && d.control_did() == device.control_did()
            && d.model == device.model
            && d.owner_id == device.owner_id
            && d.spec_type == device.spec_type
            && d.shared_read_only == device.shared_read_only
            && d.control_service_id == device.control_service_id
    })
}

fn public_model(name: &str) -> bool {
    let segments: Vec<_> = name.split('.').collect();
    segments.len() == 3
        && !name
            .as_bytes()
            .windows(9)
            .any(|s| s.iter().all(u8::is_ascii_digit))
        && name.len() <= 80
        && segments.iter().all(|s| {
            !s.is_empty()
                && s.len() < 32
                && s.bytes().any(|b| b.is_ascii_alphabetic())
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        })
}

fn firmware(name: &str) -> bool {
    let (base, suffix) = name.split_once('_').unwrap_or((name, "0"));
    let digits = |s: &str| !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit());
    base.split('.').count() == 3 && base.split('.').all(digits) && digits(suffix)
}

// Human-readable names are optional. Keep the numeric shape for unknown vendor
// extensions without copying arbitrary strings from device descriptions.
fn label(s: &str) -> Option<&str> {
    matches!(
        s,
        "battery"
            | "battery-level"
            | "environment"
            | "temperature"
            | "relative-humidity"
            | "humidity"
            | "power-consumption"
            | "electric-power"
            | "total-power"
            | "current"
            | "voltage"
            | "power"
            | "on"
            | "brightness"
            | "light"
            | "fan"
            | "fan-level"
            | "mode"
            | "air-conditioner"
            | "target-temperature"
            | "color-temperature"
            | "camera"
            | "camera-control"
            | "switch"
            | "outlet"
            | "device-information"
            | "router"
            | "motor-control"
            | "curtain"
            | "air-purifier"
            | "indicator-light"
            | "fault"
            | "status"
            | "illumination"
            | "physical-controls-locked"
            | "electric-current"
            | "electric-voltage"
    )
    .then_some(s)
}
fn unit(s: &str) -> Option<&str> {
    matches!(
        s,
        "watt"
            | "milliwatt"
            | "kilowatt"
            | "kwh"
            | "watt-hour"
            | "kilowatt-hour"
            | "volt"
            | "millivolt"
            | "ampere"
            | "milliampere"
            | "percentage"
            | "celsius"
            | "kelvin"
            | "lux"
            | "seconds"
            | "minutes"
            | "W"
            | "A"
            | "V"
            | "kWh"
            | "Wh"
            | "%"
            | "°C"
            | "K"
            | "mA"
            | "mV"
            | "mW"
            | "none"
    )
    .then_some(s)
}
fn property(panel: &DevicePanel, service: &Service, p: &Property) -> Value {
    let mut out = json!({
        "id":p.piid,"name":label(&p.name),
        "format":match p.format.as_str() {
            "bool"|"uint8"|"uint16"|"uint32"|"uint64"|"int"|"int8"|"int16"|"int32"|"int64"|"float"|"string"=>&p.format,
            _=>"unknown"
        },
        "access":p.access.iter().filter(|v| matches!(v.as_str(),"read"|"write"|"notify")).take(3).collect::<Vec<_>>(),
        "unit":p.unit.as_deref().and_then(unit),
        "range":p.value_range.as_ref().filter(|r|r.len()==3 && r.iter().all(|n|n.is_finite() && n.abs()<=1e12)),
        "choices":p.value_list.iter().flatten().filter_map(|item|item.value.as_i64())
            .filter(|x|x.unsigned_abs()<=65535).take(128).collect::<Vec<_>>(),
        "supported":p.unsupported_reason.is_none()
    });
    if let Some(binding) = panel.capabilities.as_ref().and_then(|c| {
        c.properties
            .iter()
            .find(|b| b.siid == service.siid && b.piid == p.piid)
    }) {
        if matches!(
            binding.kind.as_str(),
            "power" | "toggle" | "enum" | "range" | "command" | "reading"
        ) {
            out["binding"] = json!(binding.kind);
        }
    }
    if p.unsupported_reason.is_some()
        || panel.unsupported_reason.is_some()
        || p.siid != service.siid
        || !p.access.iter().any(|a| a == "read")
        || p.access.iter().any(|a| a == "write")
    {
        return out;
    }
    let meter = crate::energy::meter::display(panel, p);
    let max = match meter {
        Some(Some(m)) if m.divisor > 0. && m.divisor.is_finite() && unit(m.unit).is_some() => {
            out["meter"] = json!({"divisor":m.divisor,"unit":m.unit});
            1e9
        }
        None if matches!(
            (service.name.as_str(), p.name.as_str(), p.unit.as_deref()),
            ("battery", "battery-level", Some("percentage"))
                | ("environment", "relative-humidity", Some("percentage"))
        ) =>
        {
            100.
        }
        None if matches!(
            (service.name.as_str(), p.name.as_str(), p.unit.as_deref()),
            ("environment", "temperature", Some("celsius"))
        ) =>
        {
            100.
        }
        _ => return out,
    };
    if let Some(code) = p.code.filter(|n| *n != 0 && i32::try_from(*n).is_ok()) {
        out["code"] = json!(code);
    }
    if let Some(value) = p.value.as_ref().and_then(Value::as_f64).filter(|n| {
        p.code == Some(0)
            && n.is_finite()
            && *n <= max
            && *n >= if p.name == "temperature" { -80. } else { 0. }
            && p.value_range
                .as_ref()
                .is_none_or(|r| r.len() == 3 && *n >= r[0] && *n <= r[1])
    }) {
        out["cachedReading"] = json!(value);
    }
    out
}

fn camera_summary(camera: &Value) -> Value {
    let mut v = json!({});
    for (key, allowed) in [
        (
            "decoder",
            &["system", "software", "opening", "failed", "keyframe"][..],
        ),
        ("codec", &["h264", "hevc"][..]),
        ("route", &["lan", "relay", "punch", "cloud"][..]),
        (
            "stage",
            &[
                "description",
                "power",
                "inventory",
                "negotiation",
                "transport",
                "auth",
                "media",
                "cloudPlaylist",
                "decode",
                "vendor",
                "protocol",
            ][..],
        ),
        ("transport", &["tcp", "udp", "https"][..]),
    ] {
        if let Some(s) = camera[key].as_str().filter(|s| allowed.contains(s)) {
            v[key] = json!(s);
        }
    }
    for key in [
        "protocol",
        "businessCode",
        "queueDrops",
        "reassemblyDrops",
        "decodeFailures",
    ] {
        if let Some(n) = camera[key].as_i64().filter(|n| i32::try_from(*n).is_ok()) {
            v[key] = json!(n);
        }
    }
    v
}

fn snapshot(device: &Device, panel: Option<&DevicePanel>, camera: &Value) -> Value {
    #[cfg(windows)]
    let build = Some(windows_version::OsVersion::current().build);
    #[cfg(not(windows))]
    let build: Option<u32> = None;
    let mut out = json!({
        "schemaVersion":1, "version":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"build":build,
        "model":if public_model(&device.model){&device.model}else{"unknown"},
        "online":device.online,
        "firmware":device.firmware_version.as_deref().filter(|s|firmware(s)),
        "services":[], "truncated":false
    });
    if device.model.contains(".camera.") {
        out["camera"] = camera_summary(camera);
    }
    if let Some(panel) = panel {
        if let Some(c) = &panel.capabilities {
            out["capabilities"] = json!({
                "version":c.version,"readOnly":c.read_only,
                "standard":c.profile=="standard",
                "properties":c.properties.len(),"actions":c.actions.len(),"events":c.events.len(),
                "privateFeatures":c.private_features.len()
            });
        }
        let mut remaining = 1024;
        let mut services = vec![];
        for s in &panel.services {
            let size = s.properties.len() + s.actions.len() + s.events.len();
            if services.len() >= 128 || size > remaining {
                out["truncated"] = json!(true);
                break;
            }
            remaining -= size;
            if s.properties
                .iter()
                .any(|p| p.value_list.as_ref().is_some_and(|l| l.len() > 128))
                || s.actions
                    .iter()
                    .any(|a| a.inputs.len() > 64 || a.out.len() > 64)
                || s.events.iter().any(|e| e.arguments.len() > 64)
            {
                out["truncated"] = json!(true);
            }
            let ids = |list: &[u32]| list.iter().copied().take(64).collect::<Vec<_>>();
            services.push(json!({"id":s.siid,"name":label(&s.name),
                "properties":s.properties.iter().map(|p|property(panel,s,p)).collect::<Vec<_>>(),
                "actions":s.actions.iter().map(|a|json!({"id":a.aiid,"inputs":ids(&a.inputs),"outputs":ids(&a.out),"supported":a.unsupported_reason.is_none()})).collect::<Vec<_>>(),
                "events":s.events.iter().map(|e|json!({"id":e.eiid,"arguments":ids(&e.arguments)})).collect::<Vec<_>>()
            }));
        }
        let mut budget = 460_000usize;
        for entry in services {
            let size = entry.to_string().len() + 1;
            if size > budget {
                out["truncated"] = json!(true);
                break;
            }
            budget -= size;
            out["services"].as_array_mut().unwrap().push(entry);
        }
    }
    out
}

#[tauri::command]
pub(crate) async fn preview_device_feedback(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    home_id: String,
    generation: u64,
    did: String,
    preview_id: String,
    camera: Option<Value>,
) -> Result<Value> {
    main_only(&window)?;
    if Uuid::parse_str(&preview_id).is_err() {
        return Err(AppError::stale());
    }
    let (device, cached) = {
        let mut inner = state.inner.lock().await;
        inner.check(&home_id, generation)?;
        let device = inner
            .devices
            .iter()
            .find(|d| d.did == did)
            .ok_or_else(AppError::stale)?;
        let device = device.clone();
        let cached = inner
            .panels
            .get(&did)
            .filter(|p| panel_context_matches(&device, p))
            .cloned();
        // Reserve before the asynchronous cache lookup. Closing or superseding
        // a draft also invalidates an in-flight lookup, not just a submission.
        inner.feedback = Some(Preview {
            id: preview_id.clone(),
            device: device.clone(),
            snapshot: Value::Null,
            cancel: CancellationToken::new(),
        });
        (device, cached)
    };
    let panel = match cached {
        Some(p) => Some(p),
        None => state.specs.cached_panel(&device).await,
    };
    let snapshot = snapshot(&device, panel.as_ref(), &camera.unwrap_or_default());
    let mut inner = state.inner.lock().await;
    inner.check(&home_id, generation)?;
    if !same_device(&inner, &device) {
        return Err(AppError::stale());
    }
    let entry = inner
        .feedback
        .as_mut()
        .filter(|p| p.id == preview_id)
        .ok_or_else(AppError::stale)?;
    entry.snapshot = snapshot.clone();
    Ok(snapshot)
}

#[tauri::command]
pub(crate) async fn cancel_device_feedback(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    preview_id: String,
) -> Result<()> {
    main_only(&window)?;
    let mut inner = state.inner.lock().await;
    if inner.feedback.as_ref().is_some_and(|p| p.id == preview_id) {
        inner.feedback.take();
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn send_device_feedback(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    home_id: String,
    generation: u64,
    preview_id: String,
    request_id: String,
    category: String,
    description: String,
    images: Vec<String>,
) -> Result<String> {
    main_only(&window)?;
    if !matches!(
        category.as_str(),
        "connection" | "function" | "missing" | "other"
    ) || description.trim().is_empty()
        || description.chars().count() > 500
        || images.len() > 3
        || images
            .iter()
            .any(|s| s.len() > 2_800_000 || !s.starts_with("/9j/"))
        || Uuid::parse_str(&request_id).is_err()
    {
        return Err(AppError::invalid("请检查反馈内容。"));
    }
    let (snapshot, cancel) = {
        let inner = state.inner.lock().await;
        inner.check(&home_id, generation)?;
        let preview = inner
            .feedback
            .as_ref()
            .filter(|p| {
                p.id == preview_id && !p.snapshot.is_null() && same_device(&inner, &p.device)
            })
            .ok_or_else(AppError::stale)?;
        (preview.snapshot.clone(), preview.cancel.clone())
    };
    let submit = async {
        let http = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|_| failure())?;
        let mut response=http.post(ENDPOINT).json(&json!({
            "requestId":request_id,"category":category,"description":description,"images":images,"snapshot":snapshot
        })).send().await.map_err(|_|failure())?;
        match response.status().as_u16() {
            200 | 201 => (),
            422 | 400 => return Err(AppError::invalid("请检查描述、图片及隐私信息。")),
            429 => {
                return Err(AppError::new(
                    "rateLimit",
                    "提交过于频繁，请稍后再试。",
                    true,
                ))
            }
            _ => return Err(failure()),
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| failure())? {
            if body.len() + chunk.len() > 1024 {
                return Err(failure());
            }
            body.extend_from_slice(&chunk);
        }
        let result: Value = serde_json::from_slice(&body).map_err(|_| failure())?;
        let id = result["number"]
            .as_str()
            .filter(|s| s.len() == 12 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(failure)?;
        Ok(id.to_string())
    };
    tokio::select! {biased; _=cancel.cancelled()=>Err(AppError::stale()), result=submit=>result}
}

fn failure() -> AppError {
    AppError::new("feedbackUnavailable", "提交失败，请稍后重试。", true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_keeps_structure_and_zero_but_never_copies_private_values() {
        let device: Device=serde_json::from_value(json!({"did":"private","model":"test.camera.y2","roomId":"private","roomName":"private","online":true,"name":"private"})).unwrap();
        let panel:DevicePanel=serde_json::from_value(json!({"did":"private","model":"test.camera.y2","services":[{
            "siid":2,"name":"battery","description":"private","actions":[],"properties":[
                {"siid":2,"piid":1,"name":"battery-level","description":"private","value":0,"code":0,"unit":"percentage","access":["read"],"format":"uint8"},
                {"siid":2,"piid":2,"name":"private","description":"private","value":"private","unit":"private","access":["read"],"format":"string"}
            ]}]})).unwrap();
        let report = snapshot(
            &device,
            Some(&panel),
            &json!({"url":"private","codec":"hevc","route":"private","password":"private"}),
        );
        assert_eq!(report["services"][0]["properties"][0]["cachedReading"], 0.);
        assert_eq!(report["camera"], json!({"codec":"hevc"}));
        assert!(!report.to_string().contains("private"));
        assert!(!public_model("192.168.1.1"));
        assert!(!firmware("10.0.0.1"));
    }
}
