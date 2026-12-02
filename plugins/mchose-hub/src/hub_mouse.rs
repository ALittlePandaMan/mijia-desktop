use mijia_peripheral_sdk::{
    Direction, Next, Operation, Request, Step, Transcript, IDENTIFY_CONTROL,
};

const FEATURE_PROBE: &str = "hub-feature-mouse";
const INPUT_PROBE: &str = "hub-input-mouse";
const RATES: [u16; 6] = [125, 500, 1000, 2000, 4000, 8000];
const INPUT_LOD_3955: [u8; 5] = [7, 9, 12, 14, 17];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protocol {
    Feature,
    Input,
}

struct Mouse {
    id: &'static str,
    pid: u16,
    max_dpi: u16,
    protocol: Protocol,
}

const fn mouse(id: &'static str, pid: u16, max_dpi: u16, protocol: Protocol) -> Mouse {
    Mouse {
        id,
        pid,
        max_dpi,
        protocol,
    }
}

use Protocol::{Feature, Input};

// The mouse PID in the response identifies the paired hardware, even when
// several devices use the same USB receiver PID.
const MODELS: &[Mouse] = &[
    mouse("m7", 0x0020, 26000, Feature),
    mouse("m7-pro", 0x0030, 26000, Feature),
    mouse("m7-ultra", 0x0031, 42000, Feature),
    mouse("l7", 0x00c0, 26000, Feature),
    mouse("l7-pro", 0x00b0, 26000, Feature),
    mouse("l7-pro-plus", 0x4015, 26000, Feature),
    mouse("l7-ultra", 0x00b1, 42000, Feature),
    mouse("l7-ultra-plus", 0x4016, 42000, Feature),
    mouse("a7", 0x0070, 26000, Feature),
    mouse("a7-pro", 0x0010, 26000, Feature),
    mouse("a7-ultra", 0x0011, 42000, Feature),
    mouse("a7-ultra-re", 0x4110, 42000, Feature),
    mouse("a7-v2-pro", 0x4018, 26000, Feature),
    mouse("a7-v2-pro-plus", 0x4023, 26000, Feature),
    mouse("a7-v2-ultra", 0x4019, 42000, Feature),
    mouse("a7-v2-ultra-plus", 0x4021, 42000, Feature),
    mouse("a7x-ultra", 0x4011, 42000, Feature),
    mouse("k7-ultra", 0x4150, 42000, Feature),
    mouse("a5-v3", 0x4022, 26000, Feature),
    mouse("g3-ultra", 0x4762, 26000, Feature),
    mouse("a5-ultra", 0x2b67, 26000, Feature),
    mouse("a5-v2-ultra", 0x1101, 26000, Feature),
    mouse("ax5-v2-old", 0x00a1, 42000, Feature),
    mouse("ax5-v2-new", 0x4010, 42000, Feature),
    mouse("a5-v3-pro", 0x4035, 26000, Input),
    mouse("a5-v3-ultra", 0x4042, 50000, Input),
    mouse("a5-v3-ultra-plus", 0x4026, 42000, Input),
    mouse("a5-v3-ultra-plus-3955", 0x4034, 50000, Input),
    mouse("a7-v3", 0x4030, 26000, Input),
    mouse("a7-v3-pro", 0x4031, 42000, Input),
    mouse("a7-v3-pro-plus", 0x4032, 42000, Input),
    mouse("a7-v3-ultra", 0x403d, 50000, Input),
    mouse("a7-v3-ultra-plus", 0x4033, 50000, Input),
    mouse("a7-v3-x", 0x403a, 50000, Input),
    mouse("a7-magnetic", 0x403f, 50000, Input),
    mouse("k7-v2-pro", 0x403b, 26000, Input),
    mouse("k7-v2-pro-plus", 0x4027, 42000, Input),
    mouse("k7-v2-ultra", 0x403c, 50000, Input),
    mouse("k7-v2-ultra-plus", 0x4028, 50000, Input),
    mouse("k5-v2", 0x4040, 42000, Input),
    mouse("k5-pro", 0x4037, 26000, Input),
    mouse("k5-ultra", 0x4038, 50000, Input),
    mouse("r7-ultra", 0x4036, 50000, Input),
    mouse("v7", 0x402a, 26000, Input),
    mouse("v7-pro", 0x403e, 42000, Input),
    mouse("g3-v3", 0x4029, 18000, Input),
    mouse("g3-s", 0x4041, 18000, Input),
];

fn feature_query(io: &mut Transcript, id: u8, command: u8, length: usize) -> Next<Vec<u8>> {
    let mut report = vec![0xff; length];
    report[0] = id;
    report[1] = !command;
    io.send(Direction::SetFeature, report)?;
    for _ in 0..=6 {
        let reply = io.receive(Direction::GetFeature, id, length)?;
        if reply[1] == !command {
            return Ok(reply[2..].iter().map(|byte| !byte).collect());
        }
    }
    Err(Step::Unavailable)
}

fn input_frame(command: u16, data: &[u8]) -> Vec<u8> {
    let mut report = vec![0; 64];
    let [low, high] = command.to_le_bytes();
    report[..8].copy_from_slice(&[0x4d, 1, 1, data.len() as u8, low, high, 0, 0]);
    let end = 8 + data.len();
    report[8..end].copy_from_slice(data);
    report[end] = report[2..end].iter().fold(0, |sum, byte| sum ^ byte);
    report
}

fn input_query<'a>(io: &mut Transcript<'a>, command: u16, data: &[u8]) -> Next<&'a [u8]> {
    io.send(Direction::Output, input_frame(command, data))?;
    for _ in 0..=6 {
        let reply = io.receive(Direction::Input, 0x4d, 64)?;
        if reply[4..6] != command.to_le_bytes() {
            continue;
        }
        let end = 8 + usize::from(reply[3]);
        if end >= reply.len()
            || reply[1..3] != [1, 1]
            || reply[6..8] != [0, 0]
            || reply[2..=end].iter().fold(0, |sum, byte| sum ^ byte) != 0
        {
            return Err(Step::Unavailable);
        }
        return Ok(&reply[8..end]);
    }
    Err(Step::Unavailable)
}

fn mouse_by_identity(protocol: Protocol, data: &[u8]) -> Option<&'static Mouse> {
    let vendor = u16::from_le_bytes(data.get(..2)?.try_into().ok()?);
    let pid = u16::from_le_bytes(data.get(2..4)?.try_into().ok()?);
    let known_vendor = match protocol {
        Feature => match pid {
            0x4762 => vendor == 0x0bda,
            _ => matches!(vendor, 0x3837 | 0x5253 | 0x41e4),
        },
        Input => vendor == 0x3837,
    };
    known_vendor.then_some(())?;
    MODELS
        .iter()
        .find(|mouse| mouse.protocol == protocol && mouse.pid == pid)
}

struct Identity {
    mouse: Option<&'static Mouse>,
    online: bool,
    battery: u8,
    wireless: bool,
}

fn identity(io: &mut Transcript, protocol: Protocol) -> Next<Identity> {
    let (mouse, online, battery, wireless) = match protocol {
        Feature => {
            let info = feature_query(io, 0x11, 0x06, 21)?;
            let mode = info[8] >> 5;
            let online = mode == 0 || mode == 1 && info[8] & 0x10 != 0;
            let mut mouse = mouse_by_identity(Feature, &info);
            if mouse.is_none() && mode == 1 {
                let paired = feature_query(io, 0x11, 0x03, 21)?;
                if paired[0] != 0 {
                    mouse = mouse_by_identity(Feature, &paired[1..]);
                }
            }
            (mouse, online, info[9], mode == 1)
        }
        Input => {
            let info = input_query(io, 0x0900, &[])?;
            if info.len() < 14 {
                return Err(Step::Unavailable);
            }
            (
                mouse_by_identity(Input, info),
                matches!(info[10], 1 | 2),
                info[12],
                info[10] == 2,
            )
        }
    };
    Ok(Identity {
        mouse,
        online,
        battery,
        wireless,
    })
}

pub fn dispatch(request: &Request) -> Next<Step> {
    if request.operation == Operation::Write
        && (matches!(
            request.control_id.as_str(),
            "connection" | "battery" | IDENTIFY_CONTROL
        ) || request.control_id.ends_with("-reading"))
    {
        return Err(Step::Unavailable);
    }
    let mut io = Transcript::new(request);
    if request.control_id == IDENTIFY_CONTROL && request.operation == Operation::Read {
        let protocol = match request.model_id.as_str() {
            FEATURE_PROBE => Feature,
            INPUT_PROBE => Input,
            _ => return Err(Step::Unavailable),
        };
        let found = identity(&mut io, protocol)?;
        return Ok(Step::value(found.mouse.map_or("unknown", |mouse| mouse.id)));
    }
    let model = MODELS
        .iter()
        .find(|model| model.id == request.model_id)
        .ok_or(Step::Unavailable)?;
    let found = identity(&mut io, model.protocol)?;
    if !found.mouse.is_some_and(|mouse| mouse.id == model.id) {
        return Err(Step::Unavailable);
    }
    if request.control_id == "connection" && request.operation == Operation::Read {
        return Ok(Step::value(if found.online { "在线" } else { "离线" }));
    }
    if !found.online {
        return Err(Step::Unavailable);
    }
    if request.control_id == "battery"
        && request.operation == Operation::Read
        && found.battery <= 100
    {
        return Ok(Step::value(found.battery));
    }
    match model.protocol {
        Input => input_control(&mut io, request, model, found.wireless),
        Feature => feature_control(&mut io, request, model, found.wireless),
    }
}

fn feature_control(
    io: &mut Transcript,
    request: &Request,
    model: &Mouse,
    wireless: bool,
) -> Next<Step> {
    let profile = feature_query(io, 0x12, 0x67, 65)?;
    let slot = if wireless { 2 } else { 1 };
    let active = profile[slot];
    let stage = usize::from(active & 15);
    if !(1..=6).contains(&profile[16]) || stage >= usize::from(profile[16]) {
        return Err(Step::Unavailable);
    }
    let control = request.control_id.as_str();
    let scope = format!(
        "{}-{}-{}",
        model.id,
        if wireless { "radio" } else { "usb" },
        profile[0]
    );
    if matches!(
        control,
        "dpi-stage" | "dpi-stage-count" | "dpi-stage-remove"
    ) || input_dpi_slot(control).is_some()
    {
        return feature_dpi(io, request, model, &profile, stage, slot)
            .map(|result| result.in_scope(scope));
    }
    match (control, request.operation) {
        ("dpi", _) => feature_dpi(io, request, model, &profile, stage, slot),
        ("debounce" | "sensor-sleep-time" | "sensor-sleep-enabled", _) => {
            feature_power_setting(io, request, &profile).map(|result| result.in_scope(scope))
        }
        ("polling-rate", operation) => {
            let rate = *RATES
                .get(usize::from(active >> 4))
                .ok_or(Step::Unavailable)?;
            let available = feature_rates(model, request.hid_product_id);
            if operation == Operation::Read {
                return Ok(Step::Value {
                    value: rate.into(),
                    options: Some(available.iter().copied().map(i32::from).collect()),
                }
                .in_scope(scope));
            }
            let target = request
                .value
                .as_ref()
                .and_then(|value| value.as_u64())
                .ok_or(Step::Unavailable)?;
            let index = available
                .iter()
                .position(|&rate| u64::from(rate) == target)
                .ok_or(Step::Unavailable)? as u8;
            let [usb, radio] = if wireless { [0, index] } else { [index, 0] };
            let mut report = vec![0xff; 21];
            report[..4].copy_from_slice(&[0x11, !0x41, !usb, !radio]);
            io.send(Direction::SetFeature, report)?;
            // SetFeature returns once the USB transfer is submitted. The host
            // confirms with a separate GET of the current profile.
            Ok(Step::Submitted.in_scope(scope))
        }
        _ => Err(Step::Unavailable),
    }
}

// M HUB's mouseDiffConfig keys the rate table by mouse model and the
// OS collection PID. The response PID can identify a different, paired mouse.
fn feature_rates(model: &Mouse, product_id: Option<u16>) -> &'static [u16] {
    let count = match (model.id, product_id) {
        ("a5-ultra" | "a5-v2-ultra" | "g3-ultra", Some(0x100c)) | ("a5-v2-ultra", Some(0x1102)) => {
            5
        }
        (_, Some(0x100a | 0x1021)) => 3,
        ("a5-v3", Some(0x100b))
        | ("a7-v2-pro" | "a7-v2-pro-plus" | "a7-v2-ultra" | "a7-v2-ultra-plus", Some(0x100b))
        | ("a7x-ultra", Some(0x1009))
        | ("k7-ultra", Some(0x1001))
        | (_, Some(0x1020)) => 6,
        ("m7" | "l7" | "a7", _) => 3,
        (_, Some(pid)) if pid == model.pid => 6,
        _ => 3,
    };
    &RATES[..count]
}

fn feature_power_setting(io: &mut Transcript, request: &Request, profile: &[u8]) -> Next<Step> {
    let read = request.operation == Operation::Read;
    let target = request.value.as_ref();
    let number = target.and_then(|value| value.as_u64());
    let payload = match request.control_id.as_str() {
        "debounce" if profile[18] <= 20 => {
            if read {
                return Ok(Step::value(profile[18]));
            }
            vec![
                0x43,
                number
                    .filter(|&value| value <= 20)
                    .ok_or(Step::Unavailable)? as u8,
            ]
        }
        "sensor-sleep-time" | "sensor-sleep-enabled" if profile[19] <= 20 => {
            if read {
                return Ok(if request.control_id == "sensor-sleep-time" {
                    Step::value(profile[19])
                } else {
                    Step::value(profile[19] != 0)
                });
            }
            let time = if request.control_id == "sensor-sleep-time" {
                number
                    .filter(|&value| (1..=20).contains(&value))
                    .ok_or(Step::Unavailable)? as u8
            } else if target
                .and_then(|value| value.as_bool())
                .ok_or(Step::Unavailable)?
            {
                if profile[19] == 0 {
                    3
                } else {
                    profile[19]
                }
            } else {
                0
            };
            vec![0x0a, u8::from(time != 0), time]
        }
        _ => return Err(Step::Unavailable),
    };
    let mut report = vec![0xff; 21];
    report[0] = 0x11;
    for (index, byte) in payload.into_iter().enumerate() {
        report[index + 1] = !byte;
    }
    io.send(Direction::SetFeature, report)?;
    Ok(Step::Submitted)
}

fn feature_dpi(
    io: &mut Transcript,
    request: &Request,
    model: &Mouse,
    profile: &[u8],
    stage: usize,
    slot: usize,
) -> Next<Step> {
    let count = usize::from(profile[16]);
    let (x, y) = (&profile[4..16], &profile[51..63]);
    let usb_stage = profile[1] & 15;
    let radio_stage = profile[2] & 15;
    if usize::from(usb_stage) >= count || usize::from(radio_stage) >= count {
        return Err(Step::Unavailable);
    }
    let mut data = [0; 30];
    data[..4].copy_from_slice(&[0x40, usb_stage, radio_stage, profile[3]]);
    data[4..16].copy_from_slice(x);
    data[16..18].copy_from_slice(&[profile[16], 255]);
    data[18..].copy_from_slice(y);
    let read = request.operation == Operation::Read;
    let target = request.value.as_ref().and_then(|value| value.as_u64());
    match request.control_id.as_str() {
        "dpi-stage" if read => {
            return Ok(Step::Value {
                value: (stage + 1).into(),
                options: Some((1..=count as i32).collect()),
            })
        }
        "dpi-stage" => {
            let target = target
                .filter(|value| (1..=count as u64).contains(value))
                .ok_or(Step::Unavailable)?;
            data[slot] = (target - 1) as u8;
        }
        "dpi-stage-count" if read => return Ok(Step::value(count)),
        "dpi-stage-count" if count < 6 && target == Some(count as u64 + 1) => {
            for start in [4, 18] {
                let from = start + stage * 2;
                dpi_value(&data[from..], model)?;
                data.copy_within(from..from + 2, start + count * 2);
            }
            data[16] += 1;
        }
        "dpi-stage-remove" if !read && count > 1 && target == Some(stage as u64 + 1) => {
            for start in [4, 18] {
                let from = start + (stage + 1) * 2;
                data.copy_within(from..start + count * 2, from - 2);
            }
            for selected in &mut data[1..3] {
                if usize::from(*selected) > stage {
                    *selected -= 1;
                } else {
                    *selected = (*selected).min(count as u8 - 2);
                }
            }
            data[16] -= 1;
        }
        control => {
            if control.starts_with("dpi-stage-") && input_dpi_slot(control).is_none() {
                return Err(Step::Unavailable);
            }
            let stage = input_dpi_slot(control).unwrap_or(stage);
            if stage >= count {
                return Err(Step::Unavailable);
            }
            let offset = stage * 2;
            let current = dpi_value(&x[offset..], model)?;
            if x[offset..offset + 2] != y[offset..offset + 2] {
                return Err(Step::Unavailable);
            }
            if read {
                return Ok(Step::value(current));
            }
            let target = target
                .and_then(|value| u16::try_from(value).ok())
                .filter(|target| (200..=model.max_dpi).contains(target))
                .ok_or(Step::Unavailable)?;
            for start in [4, 18] {
                data[start + offset..start + offset + 2].copy_from_slice(&target.to_le_bytes());
            }
        }
    }
    let mut report = vec![255; 65];
    report[0] = 0x12;
    for (index, byte) in data.into_iter().enumerate() {
        report[index + 1] = !byte;
    }
    io.send(Direction::SetFeature, report)?;
    Ok(Step::Submitted)
}

fn dpi_value(data: &[u8], model: &Mouse) -> Next<u16> {
    let bytes = data.get(..2).ok_or(Step::Unavailable)?;
    let dpi = u16::from_le_bytes([bytes[0], bytes[1]]);
    (dpi >= 50 && dpi <= model.max_dpi)
        .then_some(dpi)
        .ok_or(Step::Unavailable)
}

fn input_rates(model: &Mouse) -> &'static [u16] {
    if matches!(model.id, "v7" | "v7-pro" | "g3-v3" | "g3-s") {
        &RATES[..3]
    } else {
        &RATES
    }
}

fn rate_index(code: u8) -> Option<usize> {
    match code {
        0 => Some(0),
        1 => Some(1),
        2..=6 => Some(usize::from(code - 1)),
        _ => None,
    }
}

fn input_stage_table<'a>(io: &mut Transcript<'a>, profile: &[u8]) -> Next<(&'a [u8], usize)> {
    let dpi = input_query(io, 0x0003, &[profile[0], 0])?;
    let stage = usize::from(profile[1] & 15);
    if dpi.len() < 17
        || dpi[..2] != [profile[0], 0]
        || !(1..=6).contains(&dpi[2])
        || dpi[3] as usize != stage
        || stage >= usize::from(dpi[2])
        || dpi[4] > 1
    {
        return Err(Step::Unavailable);
    }
    Ok((dpi, stage))
}

fn submit_input(io: &mut Transcript, command: u16, data: &[u8]) -> Next<Step> {
    // M HUB waits for a frame with the matching write command. The payload
    // is opaque here. A later read in the same scope confirms the value.
    input_query(io, command, data)?;
    Ok(Step::Submitted)
}

fn input_dpi_slot(control: &str) -> Option<usize> {
    let stage = control.strip_prefix("dpi-stage-")?.parse::<usize>().ok()?;
    (1..=6).contains(&stage).then(|| stage - 1)
}

fn input_dpi_control(
    io: &mut Transcript,
    request: &Request,
    model: &Mouse,
    wireless: bool,
    profile: &[u8],
    slot: Option<usize>,
) -> Next<Step> {
    let (dpi, active) = input_stage_table(io, profile)?;
    let count = usize::from(dpi[2]);
    let stage = slot.unwrap_or(active);
    if stage >= count || dpi[4] != 0 {
        return Err(Step::Unavailable);
    }
    let bytes = &dpi[5 + stage * 2..];
    let current = dpi_value(bytes, model)?;
    check_input_baseline(io, model, wireless, profile)?;
    if request.operation == Operation::Read {
        return Ok(Step::value(current));
    }
    let target = request
        .value
        .as_ref()
        .and_then(|value| value.as_u64())
        .and_then(|value| u16::try_from(value).ok())
        .filter(|value| (200..=model.max_dpi).contains(value) && value % 50 == 0)
        .ok_or(Step::Unavailable)?;
    let [lo, hi] = target.to_le_bytes();
    submit_input(io, 0x0104, &[profile[0], stage as u8, 0, lo, hi])
}

fn input_dpi_count(
    io: &mut Transcript,
    request: &Request,
    model: &Mouse,
    wireless: bool,
    profile: &[u8],
) -> Next<Step> {
    let (dpi, active) = input_stage_table(io, profile)?;
    let count = dpi[2];
    check_input_baseline(io, model, wireless, profile)?;
    if request.operation == Operation::Read && request.control_id == "dpi-stage-count" {
        return Ok(Step::value(count));
    }
    if request.operation != Operation::Write || dpi[4] != 0 {
        return Err(Step::Unavailable);
    }
    let target = request.value.as_ref().and_then(|value| value.as_u64());
    let mut data = [0; 17];
    data[0] = profile[0];
    data[5..].copy_from_slice(&dpi[5..17]);
    match request.control_id.as_str() {
        "dpi-stage-count" if count < 6 && target == Some(u64::from(count + 1)) => {
            let from = 5 + active * 2;
            let to = 5 + usize::from(count) * 2;
            dpi_value(&data[from..], model)?;
            data.copy_within(from..from + 2, to);
            data[3] = count + 1;
            data[4] = active as u8;
        }
        "dpi-stage-remove" if count > 1 && target == Some(active as u64 + 1) => {
            let from = 5 + (active + 1) * 2;
            let end = 5 + usize::from(count) * 2;
            data.copy_within(from..end, from - 2);
            data[3] = count - 1;
            data[4] = (active as u8).min(count - 2);
        }
        _ => return Err(Step::Unavailable),
    }
    submit_input(io, 0x0103, &data)
}

fn input_lod_options(model: &Mouse) -> Option<&'static [u8]> {
    if matches!(
        model.id,
        "a5-v3-ultra"
            | "a5-v3-ultra-plus-3955"
            | "a7-v3-ultra"
            | "a7-v3-ultra-plus"
            | "a7-v3-x"
            | "a7-magnetic"
            | "k7-v2-ultra"
            | "k7-v2-ultra-plus"
            | "k5-ultra"
            | "r7-ultra"
    ) {
        Some(&INPUT_LOD_3955)
    } else if matches!(
        model.id,
        "a5-v3-pro" | "a7-v3" | "k7-v2-pro" | "k5-pro" | "v7" | "g3-v3" | "g3-s"
    ) {
        Some(&[10, 20])
    } else if matches!(
        model.id,
        "a5-v3-ultra-plus" | "a7-v3-pro" | "a7-v3-pro-plus" | "k7-v2-pro-plus" | "k5-v2" | "v7-pro"
    ) {
        Some(&[7, 10, 20])
    } else {
        None
    }
}

fn input_control(
    io: &mut Transcript,
    request: &Request,
    model: &Mouse,
    wireless: bool,
) -> Next<Step> {
    let profile = input_query(io, 0x0002, &[])?;
    if profile.len() < 9 || profile[0] > 2 {
        return Err(Step::Unavailable);
    }
    let mut scope = format!(
        "{}-{}-{}",
        model.id,
        if wireless { "radio" } else { "usb" },
        profile[0]
    );
    let control = request.control_id.as_str();
    if matches!(control, "dpi" | "dpi-reading") {
        scope.push_str(&format!("-{}", profile[1] & 15));
    }
    if let Some(stage) = input_dpi_slot(control) {
        return input_dpi_control(io, request, model, wireless, profile, Some(stage))
            .map(|result| result.in_scope(scope));
    }
    input_profile_control(io, request, model, wireless, profile)
        .map(|result| result.in_scope(scope))
}

fn check_input_baseline(
    io: &mut Transcript,
    model: &Mouse,
    wireless: bool,
    baseline: &[u8],
) -> Next<()> {
    let active = input_query(io, 0x0002, &[])?;
    let device = identity(io, Input)?;
    if active != baseline
        || device.wireless != wireless
        || !device.online
        || !device.mouse.is_some_and(|paired| paired.id == model.id)
    {
        return Err(Step::Unavailable);
    }
    Ok(())
}

fn input_profile_control(
    io: &mut Transcript,
    request: &Request,
    model: &Mouse,
    wireless: bool,
    profile: &[u8],
) -> Next<Step> {
    let control = request.control_id.as_str();
    let target = request.value.as_ref();
    let number = target.and_then(|value| value.as_u64());
    let write = request.operation == Operation::Write;
    let mut data = [0; 19];
    let copied = profile.len().min(data.len());
    data[..copied].copy_from_slice(&profile[..copied]);
    match control {
        "dpi" | "dpi-reading" => {
            if control == "dpi-reading" && write {
                return Err(Step::Unavailable);
            }
            return input_dpi_control(io, request, model, wireless, profile, None);
        }
        "dpi-stage-count" | "dpi-stage-remove" => {
            return input_dpi_count(io, request, model, wireless, profile);
        }
        "polling-rate" | "polling-rate-reading" => {
            let rates = input_rates(model);
            let slot = if wireless { 2 } else { 1 };
            let current = rate_index(profile[slot] >> 4)
                .and_then(|index| rates.get(index))
                .ok_or(Step::Unavailable)?;
            if !write {
                if control == "polling-rate-reading" {
                    return Ok(Step::value(*current));
                }
                return Ok(Step::Value {
                    value: (*current).into(),
                    options: Some(rates.iter().copied().map(i32::from).collect()),
                });
            }
            if control == "polling-rate-reading" {
                return Err(Step::Unavailable);
            }
            let rate = rates
                .iter()
                .position(|&rate| Some(u64::from(rate)) == number)
                .ok_or(Step::Unavailable)? as u8;
            let encoded = if rate == 0 { 0 } else { rate + 1 };
            data[slot] = (data[slot] & 15) | (encoded << 4);
        }
        "dpi-stage" | "dpi-stage-reading" => {
            let (dpi, current) = input_stage_table(io, profile)?;
            if !write {
                check_input_baseline(io, model, wireless, profile)?;
                if control == "dpi-stage-reading" {
                    return Ok(Step::value(current + 1));
                }
                if dpi[4] != 0 {
                    return Err(Step::Unavailable);
                }
                return Ok(Step::Value {
                    value: (current + 1).into(),
                    options: Some((1..=i32::from(dpi[2])).collect()),
                });
            }
            if dpi[4] != 0 || control == "dpi-stage-reading" {
                return Err(Step::Unavailable);
            }
            let stage = number
                .filter(|&value| (1..=u64::from(dpi[2])).contains(&value))
                .ok_or(Step::Unavailable)? as u8
                - 1;
            for slot in &mut data[1..=2] {
                *slot = (*slot & 0xf0) | stage;
            }
        }
        "lod" => {
            let options = input_lod_options(model).ok_or(Step::Unavailable)?;
            let separate = options == INPUT_LOD_3955;
            let start = u8::from(options.len() == 2);
            let index = if separate {
                *input_query(io, 0x0009, &[profile[0]])?
                    .first()
                    .ok_or(Step::Unavailable)?
            } else {
                (profile[5] >> 5) & 3
            };
            let current = index
                .checked_sub(start)
                .and_then(|index| options.get(usize::from(index)))
                .ok_or(Step::Unavailable)?;
            if !write {
                check_input_baseline(io, model, wireless, profile)?;
                return Ok(Step::value(*current));
            }
            let target = options
                .iter()
                .position(|&option| number == Some(u64::from(option)))
                .ok_or(Step::Unavailable)? as u8
                + start;
            if separate {
                check_input_baseline(io, model, wireless, profile)?;
                return submit_input(io, 0x0109, &[profile[0], target]);
            }
            data[5] = (data[5] & !0x60) | (target << 5);
        }
        "sensor-sleep-time" | "sensor-sleep-enabled" if profile[3] <= 20 => {
            let enabled = profile[4] & 1 == 0 && profile[3] != 0;
            if !write {
                return Ok(if control == "sensor-sleep-time" {
                    Step::value(profile[3])
                } else {
                    Step::value(enabled)
                });
            }
            if control == "sensor-sleep-time" {
                data[3] = number
                    .filter(|&value| (1..=20).contains(&value))
                    .ok_or(Step::Unavailable)? as u8;
                data[4] &= !1;
            } else if target
                .and_then(|value| value.as_bool())
                .ok_or(Step::Unavailable)?
            {
                data[4] &= !1;
                if data[3] == 0 {
                    data[3] = 3;
                }
            } else {
                data[4] |= 1;
            }
        }
        "debounce-left" | "debounce-right" => {
            let index = if control == "debounce-left" { 7 } else { 8 };
            if !write {
                return (1..=20)
                    .contains(&profile[index])
                    .then(|| Step::value(profile[index]))
                    .ok_or(Step::Unavailable);
            }
            data[index] = number
                .filter(|&value| (1..=20).contains(&value))
                .ok_or(Step::Unavailable)? as u8;
        }
        "motion-sync" | "angle-snapping" | "ripple-control"
            if !matches!(model.id, "g3-v3" | "g3-s") =>
        {
            let bit = match control {
                "motion-sync" => 0x10,
                "angle-snapping" => 8,
                _ => 4,
            };
            if !write {
                return Ok(Step::value(profile[5] & bit != 0));
            }
            let enabled = target
                .and_then(|value| value.as_bool())
                .ok_or(Step::Unavailable)?;
            data[5] = (data[5] & !bit) | if enabled { bit } else { 0 };
        }
        _ => return Err(Step::Unavailable),
    }
    check_input_baseline(io, model, wireless, profile)?;
    submit_input(io, 0x0102, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feature_reply(id: u8, command: u8, payload: &[u8], length: usize) -> Vec<u8> {
        let mut reply = vec![255; length];
        reply[0] = id;
        reply[1] = 255 - command;
        for (index, &byte) in payload.iter().enumerate() {
            reply[index + 2] = 255 - byte;
        }
        reply
    }

    fn input_reply(command: u16, payload: &[u8]) -> Vec<u8> {
        let mut reply = vec![0; 64];
        reply[..8].copy_from_slice(&[
            77,
            1,
            1,
            payload.len() as u8,
            command as u8,
            (command >> 8) as u8,
            0,
            0,
        ]);
        reply[8..8 + payload.len()].copy_from_slice(payload);
        let mut checksum = 0;
        for &byte in &reply[2..8 + payload.len()] {
            checksum ^= byte;
        }
        reply[8 + payload.len()] = checksum;
        reply
    }

    #[test]
    fn feature_mice_probe_and_use_wireless_profile_for_read_write_and_read_back() {
        for mouse in MODELS.iter().filter(|model| model.protocol == Feature) {
            let [low, high] = mouse.pid.to_le_bytes();
            let [vid_lo, vid_hi] = if mouse.id == "g3-ultra" {
                [0xda, 0x0b]
            } else {
                [0x37, 0x38]
            };
            let info = [vid_lo, vid_hi, low, high, 5, 0, 0, 0, 0x30, 61, 0];
            let mut request = Request {
                hid_product_id: None,
                sequence_seed: 0,
                model_id: FEATURE_PROBE.into(),
                control_id: "identify".into(),
                operation: Operation::Read,
                value: None,
                replies: Vec::new(),
            };
            assert!(
                matches!(dispatch(&request), Err(Step::Exchange { data, .. })
                if data[..2] == [0x11, 0xf9] && data[2..] == [255; 19])
            );
            request
                .replies
                .extend([vec![], feature_reply(17, 6, &info, 21)]);
            assert!(
                matches!(dispatch(&request), Ok(Step::Value { value, .. }) if value == mouse.id)
            );

            request.model_id = mouse.id.into();
            request.control_id = "polling-rate".into();
            let mut profile = [0; 63];
            profile[1] = 0x00;
            profile[2] = 0x21;
            profile[6..8].copy_from_slice(&1600u16.to_le_bytes());
            profile[53..55].copy_from_slice(&1600u16.to_le_bytes());
            profile[16] = 2;
            request
                .replies
                .extend([vec![], feature_reply(18, 0x67, &profile, 65)]);
            assert!(
                matches!(dispatch(&request), Ok(Step::ScopedValue { value, .. }) if value == 1000)
            );
            request.control_id = "dpi".into();
            assert!(matches!(dispatch(&request), Ok(Step::Value { value, .. }) if value == 1600));
            request.operation = Operation::Write;
            request.value = Some(1800.into());
            assert!(
                matches!(dispatch(&request), Err(Step::Exchange { data, .. })
                if data[..5] == [0x12, 0xbf, 0xff, 0xfe, 0xff]
                    && data[7..9] == [0xf7,0xf8] && data[21..23] == [0xf7,0xf8])
            );
            request.replies.push(vec![]);
            assert!(matches!(dispatch(&request), Ok(Step::Submitted)));
            request.replies.truncate(3);
            profile[6..8].copy_from_slice(&1800u16.to_le_bytes());
            profile[53..55].copy_from_slice(&1800u16.to_le_bytes());
            request.replies.push(feature_reply(18, 0x67, &profile, 65));
            request.operation = Operation::Read;
            assert!(matches!(dispatch(&request), Ok(Step::Value { value, .. }) if value == 1800));

            request.control_id = "polling-rate".into();
            request.operation = Operation::Write;
            request.value = Some(500.into());
            assert!(
                matches!(dispatch(&request), Err(Step::Exchange { data, .. })
                if data[..4] == [0x11, 0xbe, 0xff, 0xfe] && data[4..] == [255; 17])
            );
            request.replies.push(vec![]);
            assert!(matches!(
                dispatch(&request),
                Ok(Step::ScopedSubmitted { .. })
            ));
            request.operation = Operation::Read;
            request.replies.truncate(3);
            profile[2] = 0x11;
            request.replies.push(feature_reply(18, 0x67, &profile, 65));
            assert!(
                matches!(dispatch(&request), Ok(Step::ScopedValue { value, .. }) if value == 500)
            );
            request.replies[1] = feature_reply(17, 6, &[0x37, 0x38, 0, 0], 21);
            assert!(matches!(dispatch(&request), Err(Step::Unavailable)));
        }
    }

    #[test]
    fn feature_rates_use_the_collection_pid_and_do_not_guess_from_the_active_rate() {
        let info = [0x37, 0x38, 0x20, 0, 5, 0, 0, 0, 0x30, 61, 0];
        let mut profile = [0; 63];
        profile[16] = 1;
        profile[2] = 0x20;
        let mut request = Request {
            model_id: "m7".into(),
            control_id: "polling-rate".into(),
            hid_product_id: None,
            sequence_seed: 0,
            operation: Operation::Read,
            value: None,
            replies: vec![
                vec![],
                feature_reply(17, 6, &info, 21),
                vec![],
                feature_reply(18, 0x67, &profile, 65),
            ],
        };
        for (pid, count) in [(0x1021, 3), (0x1020, 6)] {
            request.hid_product_id = Some(pid);
            request.operation = Operation::Read;
            assert!(
                matches!(dispatch(&request), Ok(Step::ScopedValue { value, options: Some(options), .. }) if value == 1000 && options == RATES[..count].iter().map(|rate| i32::from(*rate)).collect::<Vec<_>>())
            );
            request.operation = Operation::Write;
            request.value = Some(8000.into());
            if count == 3 {
                assert!(matches!(dispatch(&request), Err(Step::Unavailable)));
            } else {
                assert!(
                    matches!(dispatch(&request), Err(Step::Exchange { direction: Direction::SetFeature, data, .. }) if data[..4] == [0x11, 0xbe, 0xff, !5])
                );
            }
        }
    }

    #[test]
    fn input_mice_match_identity_and_read_dpi_rate_without_opening_write_commands() {
        for mouse in MODELS.iter().filter(|model| model.protocol == Input) {
            let [low, high] = mouse.pid.to_le_bytes();
            let mut request = Request {
                hid_product_id: None,
                sequence_seed: 0,
                model_id: INPUT_PROBE.into(),
                control_id: "identify".into(),
                operation: Operation::Read,
                value: None,
                replies: Vec::new(),
            };
            assert!(
                matches!(dispatch(&request), Err(Step::Exchange { data, .. })
                if data[..9] == [0x4d, 1, 1, 0, 0, 9, 0, 0, 8])
            );
            let info = [0x37, 0x38, low, high, 4, 0, 0, 0, 0, 0, 1, 0, 55, 0];
            request.replies.extend([vec![], input_reply(0x900, &info)]);
            assert!(
                matches!(dispatch(&request), Ok(Step::Value { value, .. }) if value == mouse.id)
            );

            request.model_id = mouse.id.into();
            request.control_id = "battery".into();
            assert!(matches!(dispatch(&request), Ok(Step::Value { value, .. }) if value == 55));
            request.control_id = "polling-rate-reading".into();
            request
                .replies
                .extend([vec![], input_reply(2, &[0, 0x31, 0, 0, 0, 0, 0, 0, 0])]);
            assert!(
                matches!(dispatch(&request), Ok(Step::ScopedValue { value, .. }) if value == 1000)
            );
            request.control_id = "dpi-reading".into();
            let mut dpi = [0; 17];
            dpi[..5].copy_from_slice(&[0, 0, 2, 1, 0]);
            dpi[7..9].copy_from_slice(&1600u16.to_le_bytes());
            request.replies.extend([
                vec![],
                input_reply(3, &dpi),
                vec![],
                input_reply(2, &[0, 0x31, 0, 0, 0, 0, 0, 0, 0]),
                vec![],
                input_reply(0x900, &info),
            ]);
            assert!(
                matches!(dispatch(&request), Ok(Step::ScopedValue { value, .. }) if value == 1600)
            );
            request.replies[5][8] ^= 1;
            assert!(matches!(dispatch(&request), Err(Step::Unavailable)));
            request.operation = Operation::Write;
            assert!(matches!(dispatch(&request), Err(Step::Unavailable)));
        }
    }
    #[test]
    fn input_mice_submit_dpi_and_performance_and_read_back_without_overwriting_other_bytes() {
        for model in MODELS.iter().filter(|model| model.protocol == Input) {
            let [low, high] = model.pid.to_le_bytes();
            let info = [0x37, 0x38, low, high, 3, 0, 0, 0, 0, 0, 2, 0, 55, 0];
            let mut profile = [
                0, 0x31, 0x31, 5, 0, 0x20, 0, 8, 6, 0x41, 0x52, 0x63, 0, 0, 0, 0, 0, 0, 0,
            ];
            let mut table = [0; 17];
            table[..5].copy_from_slice(&[0, 0, 3, 1, 0]);
            table[7..9].copy_from_slice(&1600u16.to_le_bytes());
            let request_for = |property: &str, operation, value, performance: &[u8], dpi: &[u8]| {
                let mut replies = vec![
                    vec![],
                    input_reply(0x900, &info),
                    vec![],
                    input_reply(2, performance),
                ];
                if property == "dpi" {
                    replies.extend([vec![], input_reply(3, dpi)]);
                }
                if property == "dpi" || operation == Operation::Write {
                    replies.extend([
                        vec![],
                        input_reply(2, performance),
                        vec![],
                        input_reply(0x900, &info),
                    ]);
                }
                Request {
                    model_id: model.id.into(),
                    control_id: property.into(),
                    hid_product_id: None,
                    sequence_seed: 0,
                    operation,
                    value,
                    replies,
                }
            };

            assert!(
                matches!(dispatch(&request_for("dpi", Operation::Read, None, &profile, &table)),
                Ok(Step::ScopedValue { value, .. }) if value == 1600)
            );
            let mut dpi = request_for("dpi", Operation::Write, Some(1800.into()), &profile, &table);
            assert!(matches!(dispatch(&dpi), Err(Step::Exchange { data, .. })
                if data == input_reply(0x104, &[0, 1, 0, 8, 7])));
            let mut refused = input_reply(0x104, &[]);
            refused[6] = 1;
            refused[8] ^= 1;
            dpi.replies.extend([vec![], refused]);
            assert!(matches!(dispatch(&dpi), Err(Step::Unavailable)));
            *dpi.replies.last_mut().unwrap() = input_reply(0x104, &[0, 1, 0, 8, 7]);
            assert!(matches!(dispatch(&dpi), Ok(Step::ScopedSubmitted { .. })));
            table[7..9].copy_from_slice(&1800u16.to_le_bytes());
            assert!(
                matches!(dispatch(&request_for("dpi", Operation::Read, None, &profile, &table)),
                Ok(Step::ScopedValue { value, .. }) if value == 1800)
            );
            let mut restore =
                request_for("dpi", Operation::Write, Some(1600.into()), &profile, &table);
            assert!(
                matches!(dispatch(&restore), Err(Step::Exchange { data, .. })
                if data == input_reply(0x104, &[0, 1, 0, 0x40, 6]))
            );
            restore.replies.extend([vec![], input_reply(0x104, &[])]);
            let Ok(Step::ScopedSubmitted { scope }) = dispatch(&restore) else {
                panic!("missing DPI receipt")
            };
            table[7..9].copy_from_slice(&1600u16.to_le_bytes());
            assert!(
                matches!(dispatch(&request_for("dpi", Operation::Read, None, &profile, &table)),
                Ok(Step::ScopedValue { value, scope: confirmed, .. }) if value == 1600 && confirmed == scope)
            );

            let mut rate = request_for(
                "polling-rate",
                Operation::Write,
                Some(500.into()),
                &profile,
                &table,
            );
            profile[2] = 0x21;
            assert!(matches!(dispatch(&rate), Err(Step::Exchange { data, .. })
                if data == input_reply(0x102, &profile)));
            rate.replies.extend([vec![], input_reply(0x102, &[])]);
            assert!(matches!(dispatch(&rate), Ok(Step::ScopedSubmitted { .. })));
            assert!(
                matches!(dispatch(&request_for("polling-rate", Operation::Read, None, &profile, &table)),
                Ok(Step::ScopedValue { value, .. }) if value == 500)
            );
        }
    }

    #[test]
    fn input_dpi_table_edits_and_lod_round_trip_with_opaque_receipts() {
        let model = MODELS
            .iter()
            .find(|model| model.id == "a5-v3-ultra")
            .unwrap();
        let info = [0x37, 0x38, 0x42, 0x40, 3, 0, 0, 0, 0, 0, 1, 0, 55, 0];
        let profile = [2, 0x31, 0x41, 5, 0, 0x20, 0, 8, 6];
        let mut table = [0; 17];
        table[..5].copy_from_slice(&[2, 0, 3, 1, 0]);
        for (slot, dpi) in [400u16, 800, 1600, 3200, 6400, 26000]
            .into_iter()
            .enumerate()
        {
            table[5 + slot * 2..7 + slot * 2].copy_from_slice(&dpi.to_le_bytes());
        }
        let request_for =
            |control: &str, value: Option<_>, command, bytes: &[u8], profile: &[u8]| Request {
                model_id: model.id.into(),
                control_id: control.into(),
                operation: if value.is_some() {
                    Operation::Write
                } else {
                    Operation::Read
                },
                value,
                hid_product_id: None,
                sequence_seed: 0,
                replies: vec![
                    vec![],
                    input_reply(0x0900, &info),
                    vec![],
                    input_reply(2, profile),
                    vec![],
                    input_reply(command, bytes),
                    vec![],
                    input_reply(2, profile),
                    vec![],
                    input_reply(0x0900, &info),
                ],
            };
        let mut delete = request_for("dpi-stage-remove", Some(2.into()), 3, &table, &profile);
        let mut expected = table;
        expected[..5].copy_from_slice(&[2, 0, 0, 2, 1]);
        expected.copy_within(9..11, 7);
        assert!(
            matches!(dispatch(&delete), Err(Step::Exchange { data, .. }) if data == input_reply(0x103, &expected))
        );
        delete
            .replies
            .extend([vec![], input_reply(0x103, &expected)]);
        assert!(
            matches!(dispatch(&delete), Ok(Step::ScopedSubmitted { scope }) if scope == "a5-v3-ultra-usb-2")
        );
        table[2] = 2;
        table[7..9].copy_from_slice(&1600u16.to_le_bytes());
        let count = request_for("dpi-stage-count", None, 3, &table, &profile);
        assert!(
            matches!(dispatch(&count), Ok(Step::ScopedValue { value, scope, .. }) if value == 2 && scope == "a5-v3-ultra-usb-2")
        );
        let add = request_for("dpi-stage-count", Some(3.into()), 3, &table, &profile);
        expected[3] = 3;
        assert!(
            matches!(dispatch(&add), Err(Step::Exchange { data, .. }) if data == input_reply(0x103, &expected))
        );
        table[4] = 1;
        let dual_axis = request_for("dpi-stage-remove", Some(2.into()), 3, &table, &profile);
        assert!(matches!(dispatch(&dual_axis), Err(Step::Unavailable)));

        for (original, target) in [(1u8, 4u8), (4, 1)] {
            let mut lod = request_for(
                "lod",
                Some(INPUT_LOD_3955[usize::from(target)].into()),
                9,
                &[original],
                &profile,
            );
            assert!(
                matches!(dispatch(&lod), Err(Step::Exchange { data, .. }) if data == input_reply(0x109, &[2, target]))
            );
            lod.replies.extend([vec![], input_reply(0x109, &[target])]);
            assert!(matches!(dispatch(&lod), Ok(Step::ScopedSubmitted { .. })));
            let read = request_for("lod", None, 9, &[target], &profile);
            assert!(
                matches!(dispatch(&read), Ok(Step::ScopedValue { value, .. }) if value == INPUT_LOD_3955[usize::from(target)])
            );
        }
    }
    #[test]
    fn input_mice_discard_configurations_that_change_mid_read_or_before_submission() {
        let info = [0x37, 0x38, 0x28, 0x40, 3, 0, 0, 0, 0, 0, 2, 0, 55, 0];
        let baseline = [0, 0x30, 0x30, 5, 0, 0x20, 0, 8, 6];
        let mut next = baseline;
        next[0] = 1;
        let mut table = [0; 17];
        table[2] = 2;
        table[5..7].copy_from_slice(&1600u16.to_le_bytes());
        let mut request = Request {
            model_id: "k7-v2-ultra-plus".into(),
            control_id: "dpi-reading".into(),
            operation: Operation::Read,
            value: None,
            hid_product_id: None,
            sequence_seed: 0,
            replies: vec![
                vec![],
                input_reply(0x900, &info),
                vec![],
                input_reply(2, &baseline),
                vec![],
                input_reply(3, &table),
                vec![],
                input_reply(2, &next),
                vec![],
                input_reply(0x900, &info),
            ],
        };
        assert!(matches!(dispatch(&request), Err(Step::Unavailable)));
        request.operation = Operation::Write;
        request.control_id = "debounce-right".into();
        request.value = Some(11.into());
        request.replies.drain(4..6);
        assert!(matches!(dispatch(&request), Err(Step::Unavailable)));
        request.replies[5] = input_reply(2, &baseline);
        let mut another_mouse = info;
        another_mouse[2] = 0x27;
        request.replies[7] = input_reply(0x900, &another_mouse);
        assert!(matches!(dispatch(&request), Err(Step::Unavailable)));
        request.replies[7] = input_reply(0x900, &info);
        assert!(
            matches!(dispatch(&request), Err(Step::Exchange { data, .. })
            if data[8..17] == [0,0x30,0x30,5,0,0x20,0,8,11])
        );
    }
}
