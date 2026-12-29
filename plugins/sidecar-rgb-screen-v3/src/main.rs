//! Benchmark L3 Native Sidecar Plugin for Mijia Desktop Plugin API v3 (Phase 3B).
//!
//! Pure Rust `std`-only binary (zero external crates, zero real hardware writes):
//! - Speaks the frozen 8-byte fixed header protocol (`0x4D` magic) over stdin/stdout:
//!   - `0x01`: UTF-8 JSON-RPC 2.0 control plane
//!   - `0x02`: Raw Binary Stream (`[channel_id: u32 LE][seq: u32 LE][raw_bytes]`, zero Base64)
//!   - `0x03`: Shared Memory Ring Buffer Descriptor (`Local\MijiaPluginShm.<pluginId>.<ringId>`)
//! - Simulates a liquid-cooler LCD & RGB controller using standard `ui-kit` blocks.
//! - Supports `hardwareRecoveryHook` (`lifecycle.beforeStop`) graceful restore.
use std::{
    env,
    io::{self, BufReader, BufWriter, Read, Write},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

const MAGIC: u8 = 0x4D;
const FRAME_CONTROL: u8 = 0x01;
const FRAME_BINARY: u8 = 0x02;
const FRAME_SHM: u8 = 0x03;
const DEVICE_ID: &str = "rgb-screen-main";

struct SidecarState {
    plugin_id: String,
    mode: String,
    brightness: i64,
    fps: u32,
    frames_sent: u64,
    wallpaper: String,
    version_tag: String,
}

type SharedOut = Arc<Mutex<BufWriter<io::Stdout>>>;

fn write_frame(out: &SharedOut, frame_type: u8, flags: u16, payload: &[u8]) -> io::Result<()> {
    let mut w = out.lock().unwrap();
    let mut hdr = [0u8; 8];
    hdr[0] = MAGIC;
    hdr[1] = frame_type;
    hdr[2..4].copy_from_slice(&flags.to_le_bytes());
    hdr[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    w.write_all(&hdr)?;
    w.write_all(payload)?;
    w.flush()
}

fn send_json_frame(out: &SharedOut, json_text: &str) -> io::Result<()> {
    write_frame(out, FRAME_CONTROL, 0, json_text.as_bytes())
}

fn send_binary_frame(out: &SharedOut, channel_id: u32, seq: u32, data: &[u8]) -> io::Result<()> {
    let mut payload = Vec::with_capacity(8 + data.len());
    payload.extend_from_slice(&channel_id.to_le_bytes());
    payload.extend_from_slice(&seq.to_le_bytes());
    payload.extend_from_slice(data);
    write_frame(out, FRAME_BINARY, 0, &payload)
}

fn send_shm_frame(out: &SharedOut, json_text: &str) -> io::Result<()> {
    write_frame(out, FRAME_SHM, 0, json_text.as_bytes())
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

fn extract_json_string(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let idx = text.find(&needle)?;
    let rest = &text[idx + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    if !after.starts_with('"') {
        return None;
    }
    let mut chars = after[1..].chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(esc) = chars.next() {
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            }
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
        }
    }
    None
}

fn extract_json_i64(text: &str, key: &str) -> Option<i64> {
    let needle = format!("\"{key}\"");
    let idx = text.find(&needle)?;
    let rest = &text[idx + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let end = after
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(after.len());
    if end == 0 {
        return None;
    }
    after[..end].parse::<i64>().ok()
}

fn send_log(out: &SharedOut, level: &str, message: &str) {
    let msg = format!(
        "{{\"jsonrpc\":\"2.0\",\"method\":\"log\",\"params\":{{\"level\":\"{}\",\"message\":\"{}\"}}}}",
        escape_json(level),
        escape_json(message)
    );
    let _ = send_json_frame(out, &msg);
}

fn register_device(out: &SharedOut) {
    let rpc = r#"{"jsonrpc":"2.0","method":"devices.register","params":{"deviceId":"rgb-screen-main","name":"水冷副屏与灯效 (Sidecar)","category":"pc-hardware","riskTier":"L3","properties":{"mode":{"label":"灯效模式","valueType":"enum","enumValues":[{"value":"rainbow","label":"流光幻彩"},{"value":"static","label":"单色常亮"},{"value":"screen","label":"副屏动画"}],"readable":true,"writable":true,"riskTier":"L3"},"brightness":{"label":"副屏亮度","valueType":"integer","unit":"%","min":0,"max":100,"step":5,"readable":true,"writable":true,"riskTier":"L3"},"fps":{"label":"推流帧率","valueType":"integer","unit":"fps","min":0,"max":120,"step":1,"readable":true,"writable":false},"framesSent":{"label":"已推帧数","valueType":"integer","readable":true,"writable":false}},"actions":{"setBrightness":{"label":"调节亮度","description":"调整副屏与 RGB 亮度","inputSchema":{"type":"object","additionalProperties":false,"properties":{"value":{"type":"integer"}},"required":["value"]},"riskTier":"L3","idempotent":true}},"card":{"artwork":"assets/rgb-screen.png","subtitle":[{"prop":"mode"},{"prop":"fps","suffix":" fps"},{"prop":"brightness","prefix":"亮度 ","suffix":"%"}],"largePresentation":{"kind":"slider","prop":"brightness","action":"setBrightness","label":"副屏亮度","unit":"%","min":0,"max":100,"step":5}}}}"#;
    let _ = send_json_frame(out, rpc);
}

fn publish_state(out: &SharedOut, state: &SidecarState) {
    let rpc = format!(
        "{{\"jsonrpc\":\"2.0\",\"method\":\"devices.publishState\",\"params\":{{\"deviceId\":\"{DEVICE_ID}\",\"state\":{{\"connection\":\"connected\",\"properties\":{{\"mode\":\"{}\",\"brightness\":{},\"fps\":{},\"framesSent\":{}}}}}}}}}",
        escape_json(&state.mode),
        state.brightness,
        state.fps,
        state.frames_sent
    );
    let _ = send_json_frame(out, &rpc);
}

fn render_detail_json(state: &SidecarState) -> String {
    let mode_label = match state.mode.as_str() {
        "static" => "单色常亮",
        "screen" => "副屏动画",
        _ => "流光幻彩",
    };
    format!(
        "[{{\"type\":\"header\",\"blockId\":\"sidecar-header\",\"title\":\"水冷副屏与灯效 (Sidecar)\",\"subtitle\":\"L3 原生 8B 二进制数据面 · v{}\",\"artwork\":\"assets/rgb-screen.png\",\"connection\":{{\"label\":\"已连接\",\"online\":true,\"transport\":\"L3 Sidecar\"}},\"metrics\":[{{\"label\":\"推流帧率\",\"value\":\"{} fps\"}},{{\"label\":\"已推帧数\",\"value\":\"{}\"}}],\"status\":[{{\"label\":\"模式\",\"value\":\"{}\",\"icon\":\"sparkles\"}},{{\"label\":\"亮度\",\"value\":\"{}%\",\"icon\":\"sun\"}}]}},{{\"type\":\"banner\",\"blockId\":\"sidecar-boundary\",\"tone\":\"info\",\"title\":\"L3 原生侧车运行边界\",\"message\":\"运行于独立原生进程（受 Job Object 托管），已声明 hardwareRecoveryHook；不享有 L2 防烧卡看门狗兜底。\"}},{{\"type\":\"section\",\"blockId\":\"sec-controls\",\"title\":\"副屏与 RGB 控制\"}},{{\"type\":\"mode-card\",\"blockId\":\"rgb-mode\",\"title\":\"灯效模式\",\"selected\":\"{}\",\"options\":[{{\"value\":\"rainbow\",\"label\":\"流光幻彩\",\"icon\":\"sparkles\"}},{{\"value\":\"static\",\"label\":\"单色常亮\",\"icon\":\"palette\"}},{{\"value\":\"screen\",\"label\":\"副屏动画\",\"icon\":\"gauge\"}}],\"action\":\"setMode\"}},{{\"type\":\"brightness\",\"blockId\":\"rgb-brightness\",\"title\":\"副屏亮度\",\"value\":{},\"min\":0,\"max\":100,\"step\":5,\"action\":\"setBrightness\"}},{{\"type\":\"file-picker\",\"blockId\":\"screen-wallpaper\",\"title\":\"副屏静态壁纸\",\"description\":\"支持 PNG / JPG / WebP，最大 16 MiB\",\"accept\":[\".png\",\".jpg\",\".webp\"],\"maxBytes\":16777216,\"selectedName\":\"{}\",\"action\":\"setWallpaper\"}},{{\"type\":\"readings\",\"blockId\":\"stream-stats\",\"title\":\"数据面统计\",\"items\":[{{\"id\":\"fps\",\"label\":\"目标帧率\",\"value\":\"{}\",\"unit\":\"fps\"}},{{\"id\":\"frames\",\"label\":\"累计 0x02 帧数\",\"value\":\"{}\"}},{{\"id\":\"ver\",\"label\":\"构建标识\",\"value\":\"{}\"}}]}}]",
        escape_json(&state.version_tag),
        state.fps,
        state.frames_sent,
        mode_label,
        state.brightness,
        escape_json(&state.mode),
        state.brightness,
        escape_json(&state.wallpaper),
        state.fps,
        state.frames_sent,
        escape_json(&state.version_tag)
    )
}

fn spawn_binary_stream(
    out: SharedOut,
    stop_flag: Arc<AtomicBool>,
    seq_counter: Arc<AtomicU32>,
    sent_counter: Arc<AtomicU64>,
    count: u32,
    frame_bytes: usize,
    interval_ms: u64,
) {
    thread::spawn(move || {
        let mut buf = vec![0u8; frame_bytes];
        for i in 0..count {
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            let seq = seq_counter.fetch_add(1, Ordering::Relaxed);
            // Deterministic raw RGB565-like payload (zero Base64!).
            let seed = (seq & 0xFF) as u8;
            for (idx, b) in buf.iter_mut().enumerate() {
                *b = seed.wrapping_add((idx & 0xFF) as u8);
            }
            if send_binary_frame(&out, 1, seq, &buf).is_err() {
                break;
            }
            sent_counter.fetch_add(1, Ordering::Relaxed);
            if interval_ms > 0 && i + 1 < count {
                thread::sleep(Duration::from_millis(interval_ms));
            }
        }
    });
}

fn main() {
    // Helper mode for Job Object grandchild-tree termination verification (offline test only).
    if env::args().any(|a| a == "--sleep-child") {
        thread::sleep(Duration::from_secs(60));
        return;
    }

    let plugin_id = env::var("MIJIA_PLUGIN_ID").unwrap_or_else(|_| "mijia.sidecar-rgb-screen".into());
    let version_tag = env::var("MIJIA_SIDECAR_TEST_VERSION").unwrap_or_else(|_| "1.0.0".into());

    let out: SharedOut = Arc::new(Mutex::new(BufWriter::with_capacity(64 * 1024, io::stdout())));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let seq_counter = Arc::new(AtomicU32::new(1));
    let sent_counter = Arc::new(AtomicU64::new(0));
    let mut state = SidecarState {
        plugin_id: plugin_id.clone(),
        mode: "rainbow".into(),
        brightness: 80,
        fps: 60,
        frames_sent: 0,
        wallpaper: "默认动画".into(),
        version_tag,
    };

    let mut reader = BufReader::with_capacity(64 * 1024, io::stdin());
    let mut hdr = [0u8; 8];
    let mut _grandchild: Option<std::process::Child> = None;

    loop {
        if reader.read_exact(&mut hdr).is_err() {
            break;
        }
        if hdr[0] != MAGIC {
            break;
        }
        let frame_type = hdr[1];
        let len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
        if len > 4 * 1024 * 1024 {
            break;
        }
        let mut body = vec![0u8; len];
        if reader.read_exact(&mut body).is_err() {
            break;
        }

        if frame_type != FRAME_CONTROL {
            continue;
        }
        let Ok(text) = std::str::from_utf8(&body) else {
            continue;
        };
        let Some(method) = extract_json_string(text, "method") else {
            continue;
        };
        let id = extract_json_i64(text, "id");

        match method.as_str() {
            "lifecycle.init" => {
                if env::var("MIJIA_SIDECAR_TEST_SPAWN_CHILD").as_deref() == Ok("1") {
                    if let Ok(exe) = env::current_exe() {
                        if let Ok(child) = Command::new(exe)
                            .arg("--sleep-child")
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                        {
                            send_log(&out, "info", &format!("spawned_child_pid:{}", child.id()));
                            _grandchild = Some(child);
                        }
                    }
                }

                register_device(&out);
                publish_state(&out, &state);

                if let Ok(raw_count) = env::var("MIJIA_SIDECAR_TEST_STREAM_FRAMES") {
                    if let Ok(count) = raw_count.parse::<u32>() {
                        if count > 0 {
                            let interval = env::var("MIJIA_SIDECAR_TEST_STREAM_INTERVAL_MS")
                                .ok()
                                .and_then(|s| s.parse::<u64>().ok())
                                .unwrap_or(16);
                            let frame_bytes = env::var("MIJIA_SIDECAR_TEST_FRAME_BYTES")
                                .ok()
                                .and_then(|s| s.parse::<usize>().ok())
                                .unwrap_or(4096);
                            spawn_binary_stream(
                                out.clone(),
                                stop_flag.clone(),
                                seq_counter.clone(),
                                sent_counter.clone(),
                                count,
                                frame_bytes,
                                interval,
                            );
                        }
                    }
                }

                if let Some(req_id) = id {
                    let resp = format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{req_id},\"result\":{{\"ok\":true,\"version\":\"{}\"}}}}",
                        escape_json(&state.version_tag)
                    );
                    let _ = send_json_frame(&out, &resp);
                }
            }
            "detail.render" => {
                state.frames_sent = sent_counter.load(Ordering::Relaxed);
                let blocks = render_detail_json(&state);
                if let Some(req_id) = id {
                    let resp = format!("{{\"jsonrpc\":\"2.0\",\"id\":{req_id},\"result\":{blocks}}}");
                    let _ = send_json_frame(&out, &resp);
                }
            }
            "card.action" | "block.action" => {
                let action = extract_json_string(text, "action").unwrap_or_default();
                match action.as_str() {
                    "setMode" => {
                        if let Some(m) = extract_json_string(text, "value") {
                            state.mode = m;
                            state.frames_sent = sent_counter.load(Ordering::Relaxed);
                            publish_state(&out, &state);
                        }
                    }
                    "setBrightness" => {
                        if let Some(v) = extract_json_i64(text, "value") {
                            state.brightness = v.clamp(0, 100);
                            state.frames_sent = sent_counter.load(Ordering::Relaxed);
                            publish_state(&out, &state);
                        }
                    }
                    "setWallpaper" => {
                        if let Some(name) = extract_json_string(text, "name") {
                            state.wallpaper = name;
                        }
                        if let Some(handle_id) = extract_json_string(text, "handleId") {
                            let read_req = format!(
                                "{{\"jsonrpc\":\"2.0\",\"method\":\"files.readChunk\",\"params\":{{\"handleId\":\"{}\",\"offset\":0,\"length\":4096}}}}",
                                escape_json(&handle_id)
                            );
                            let _ = send_json_frame(&out, &read_req);
                            let close_req = format!(
                                "{{\"jsonrpc\":\"2.0\",\"method\":\"files.close\",\"params\":{{\"handleId\":\"{}\"}}}}",
                                escape_json(&handle_id)
                            );
                            let _ = send_json_frame(&out, &close_req);
                        }
                    }
                    "streamBurst" => {
                        let count = extract_json_i64(text, "value").unwrap_or(120).clamp(1, 200) as u32;
                        spawn_binary_stream(
                            out.clone(),
                            stop_flag.clone(),
                            seq_counter.clone(),
                            sent_counter.clone(),
                            count,
                            4096,
                            16,
                        );
                    }
                    "announceShm" => {
                        let desc = format!(
                            "{{\"pluginId\":\"{}\",\"ringId\":\"framebuf\",\"mappingName\":\"Local\\\\MijiaPluginShm.{}.framebuf\",\"capacityBytes\":1048576,\"slotBytes\":65536}}",
                            escape_json(&state.plugin_id),
                            escape_json(&state.plugin_id)
                        );
                        let _ = send_shm_frame(&out, &desc);
                    }
                    "announceInvalidShm" => {
                        let bad = format!(
                            "{{\"pluginId\":\"{}\",\"ringId\":\"evil\",\"mappingName\":\"Global\\\\MijiaPluginShm.{}.evil\",\"capacityBytes\":1048576,\"slotBytes\":65536}}",
                            escape_json(&state.plugin_id),
                            escape_json(&state.plugin_id)
                        );
                        let _ = send_shm_frame(&out, &bad);
                    }
                    "crashNow" => {
                        std::process::exit(99);
                    }
                    _ => {}
                }
                if let Some(req_id) = id {
                    let resp = format!("{{\"jsonrpc\":\"2.0\",\"id\":{req_id},\"result\":{{\"ok\":true}}}}");
                    let _ = send_json_frame(&out, &resp);
                }
            }
            "lifecycle.beforeStop" => {
                if env::var("MIJIA_SIDECAR_TEST_HANG_STOP").as_deref() == Ok("1") {
                    // Intentionally hang to verify host 2,000ms timeout + Job Object force-kill!
                    thread::sleep(Duration::from_secs(30));
                    continue;
                }
                stop_flag.store(true, Ordering::Release);
                send_log(
                    &out,
                    "info",
                    "hardwareRecoveryHook: restored simulated RGB/screen state before exit",
                );
                if let Some(req_id) = id {
                    let resp = format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{req_id},\"result\":{{\"ok\":true,\"restored\":true}}}}"
                    );
                    let _ = send_json_frame(&out, &resp);
                }
                break;
            }
            _ => {
                if let Some(req_id) = id {
                    let resp = format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{req_id},\"error\":{{\"code\":-32601,\"message\":\"Unknown method\"}}}}"
                    );
                    let _ = send_json_frame(&out, &resp);
                }
            }
        }
    }
    stop_flag.store(true, Ordering::Release);
}
