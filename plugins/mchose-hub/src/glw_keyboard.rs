use super::cz_keyboard::{adjustable_speed, rate_code, rate_from_code, Family, STANDARD_RATES};
use mijia_peripheral_sdk::{Direction, Next, Operation, Request, Step, Transcript};

const LENGTH: usize = 65;
const PROFILE_SIZE: usize = 64;
const CHUNK_SIZE: usize = 56;
const READ_INFO: u8 = 3;
const READ_BASE: u8 = 4;
const READ_PROFILE: u8 = 5;
const SET_PROFILE: u8 = 6;

const MODELS: &[&str] = &[
    "g75-v2-8k-usb",
    "g75-v2-8k-24g",
    "g87-v2-8k-usb",
    "g87-v2-8k-24g",
    "k99-v3-usb",
    "k99-v3-24g",
    "k87s-usb",
    "k87s-24g",
    "ace-60-usb",
    "ace-60-pro-usb",
    "ace-60-pro-iso-fr-usb",
    "ace-60-pro-nordic-usb",
    "ace-60x-usb",
    "ace-60x-esports-usb",
    "ace-68-air-2-usb",
    "ace-68-air-esports-usb",
    "ace-68-air-competitive-usb",
    "ace-68-gt-usb",
    "ace-68-usb",
    "ace-68-competitive-usb",
    "ace-68-pro-usb",
    "ace-68-turbo-16k-usb",
    "ace-68-turbo-8k-usb",
    "ace-68-v2-competitive-usb",
    "ace-75-16k-usb",
    "ace-75-usb",
    "god-60-usb",
    "gt-75-usb",
    "jet-75-usb",
    "jet-75-esports-usb",
    "jet-75-competitive-usb",
    "mix-87-usb",
    "mix-87-competitive-usb",
    "zero-75x-usb",
];

pub fn supports(model: &str) -> bool {
    MODELS.contains(&model)
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte))
}

fn exchange<'a>(
    io: &mut Transcript<'a>,
    command: u8,
    offset: u16,
    size: usize,
    payload: &[u8],
) -> Next<&'a [u8]> {
    let [low, high] = offset.to_le_bytes();
    let mut frame = vec![0; LENGTH];
    frame[1..9].copy_from_slice(&[0x55, command, 0, 0, size as u8, low, high, 0]);
    let end = 9 + payload.len();
    frame[9..end].copy_from_slice(payload);
    frame[4] = checksum(&frame[5..end]);
    io.send(Direction::Output, frame)?;
    for _ in 0..=4 {
        let reply = io.receive(Direction::Input, 0, LENGTH)?;
        if reply[1..3] != [0xaa, command] || reply[6..8] != [low, high] {
            continue;
        }
        let length = usize::from(reply[5]);
        if reply[3] != 0 || length > size || checksum(&reply[5..9 + length]) != reply[4] {
            return Err(Step::Unavailable);
        }
        return Ok(&reply[9..9 + length]);
    }
    Err(Step::Unavailable)
}

fn active_profile(io: &mut Transcript<'_>) -> Next<u8> {
    let base = exchange(io, READ_BASE, 0, CHUNK_SIZE, &[])?;
    let [selected, count, order @ ..] = base else {
        return Err(Step::Unavailable);
    };
    if *selected >= 4 {
        return Err(Step::Unavailable);
    }
    if let Some(order) = order.get(..4) {
        let mut ordered = [order[0], order[1], order[2], order[3]];
        ordered.sort_unstable();
        if ordered == [0, 1, 2, 3] {
            if !(1..=4).contains(count) || selected >= count {
                return Err(Step::Unavailable);
            }
            return Ok(order[usize::from(*selected)]);
        }
    }
    Ok(*selected)
}

fn read_profile(io: &mut Transcript<'_>, offset: u16) -> Next<[u8; PROFILE_SIZE]> {
    let mut profile = [0; PROFILE_SIZE];
    for (index, chunk) in profile.chunks_mut(CHUNK_SIZE).enumerate() {
        let reply = exchange(
            io,
            READ_PROFILE,
            offset + (index * CHUNK_SIZE) as u16,
            chunk.len(),
            &[],
        )?;
        if reply.len() != chunk.len() {
            return Err(Step::Unavailable);
        }
        chunk.copy_from_slice(reply);
    }
    Ok(profile)
}

fn write_profile(io: &mut Transcript<'_>, offset: u16, profile: &[u8; PROFILE_SIZE]) -> Next<()> {
    // The driver overlaps the second chunk so it never writes past this profile.
    for start in [0, PROFILE_SIZE - CHUNK_SIZE] {
        let chunk = &profile[start..start + CHUNK_SIZE];
        let reply = exchange(io, SET_PROFILE, offset + start as u16, chunk.len(), chunk)?;
        if !reply.is_empty() && reply != chunk {
            return Err(Step::Unavailable);
        }
    }
    Ok(())
}

fn enhanced_rate(model: &str, io: &mut Transcript<'_>) -> Next<bool> {
    if !matches!(
        model,
        "ace-68-air-2-usb" | "ace-68-gt-usb" | "ace-68-turbo-16k-usb" | "ace-75-16k-usb"
    ) {
        return Ok(false);
    }
    let info = exchange(io, READ_INFO, 0, CHUNK_SIZE, &[])?;
    Ok(info.get(6).is_some_and(|flags| flags & 3 == 3))
}

fn rates(model: &str, enhanced: bool) -> &'static [i32] {
    if model == "ace-60-usb" {
        &[1000]
    } else if enhanced {
        &[1000, 2000, 4000, 8000, 16000]
    } else {
        &STANDARD_RATES
    }
}

fn lighting_mode(profile: &[u8; PROFILE_SIZE]) -> Next<u8> {
    if profile[8] == 255 || profile[9] == 0 {
        Ok(0)
    } else {
        Family::Glw.from_wire(profile[8])
    }
}

fn mac_mode(profile: &[u8; PROFILE_SIZE]) -> bool {
    profile[1] & 2 != 0
}

pub fn run(request: &Request) -> Next<Step> {
    if !supports(&request.model_id) {
        return Err(Step::Unavailable);
    }
    let mut io = Transcript::new(request);
    let active = active_profile(&mut io)?;
    let offset = u16::from(active) * PROFILE_SIZE as u16;
    let mut profile = read_profile(&mut io, offset)?;
    let control = request.control_id.as_str();

    if control == "polling-rate-reading"
        && request.operation == Operation::Read
        && request.model_id == "ace-60-usb"
    {
        return rate_from_code(profile[4] & 15, &[1000]).map(Step::value);
    }
    if control == "polling-rate" && request.model_id != "ace-60-usb" {
        let enhanced = enhanced_rate(&request.model_id, &mut io)?;
        let options = rates(&request.model_id, enhanced);
        let current = rate_from_code(profile[4] & 15, options)?;
        if request.operation == Operation::Read {
            return Ok(Step::Value {
                value: current.into(),
                options: Some(options.to_vec()),
            }
            .in_scope(format!("profile-{active}")));
        }
        let value = request.value.as_ref().and_then(|value| value.as_i64());
        // The main performance setting is reporteRate in byte 4 on either
        // interface. The dedicated radio field at byte 38 is independent.
        profile[4] = (profile[4] & 0xf0) | rate_code(value, options)?;
    } else if request.operation == Operation::Read {
        return read_control(control, &profile);
    } else {
        change_control(request, active, &mut profile)?;
    }

    write_profile(&mut io, offset, &profile)?;
    Ok(if control == "polling-rate" {
        Step::Submitted.in_scope(format!("profile-{active}"))
    } else {
        Step::Submitted
    })
}

fn read_control(control: &str, profile: &[u8; PROFILE_SIZE]) -> Next<Step> {
    let battery = profile[32] & 0x7f;
    Ok(match control {
        "connection" => Step::value("在线"),
        "battery" if battery <= 100 => Step::value(battery),
        "lighting-mode" => Step::value(lighting_mode(profile)?),
        "backlight-brightness" if profile[9] <= 100 => Step::value(profile[9]),
        "lighting-speed" if profile[10] <= 4 => Step::value(5 - profile[10]),
        "sleep-time" if profile[36] == 1 => Step::value(0),
        "sleep-time" if profile[36] == 0 && (1..=120).contains(&profile[35]) => {
            Step::value(profile[35])
        }
        "os-mode" => Step::value(if mac_mode(profile) { 2 } else { 0 }),
        "win-lock" => Step::value(!mac_mode(profile) && profile[6] & 1 != 0),
        "key-chatter-optimization" => Step::value(profile[7] >> 5 != 0),
        "rt-stability" => Step::value(profile[7] & 2 != 0),
        "dynamic-calibration" => Step::value(profile[7] & 4 != 0),
        _ => return Err(Step::Unavailable),
    })
}

fn change_control(request: &Request, active: u8, profile: &mut [u8; PROFILE_SIZE]) -> Next<()> {
    let value = request.value.as_ref().ok_or(Step::Unavailable)?;
    let number = value.as_u64().and_then(|value| u8::try_from(value).ok());
    let switch = value.as_bool();
    match (request.control_id.as_str(), number, switch) {
        ("lighting-mode", Some(0), _) => profile[9] = 0,
        ("lighting-mode", Some(mode), _) => {
            profile[8] = Family::Glw.to_wire(mode)?;
            if profile[9] == 0 {
                profile[9] = 100;
            }
        }
        ("backlight-brightness", Some(brightness @ 1..=100), _) if lighting_mode(profile)? != 0 => {
            profile[9] = brightness;
        }
        ("lighting-speed", Some(speed @ 1..=5), _)
            if lighting_mode(profile)? != 0 && adjustable_speed(lighting_mode(profile)?) =>
        {
            profile[10] = 5 - speed;
        }
        ("sleep-time", Some(0), _) => profile[36] = 1,
        ("sleep-time", Some(time @ 2..=120), _) if time % 2 == 0 => {
            profile[35] = time;
            profile[36] = 0;
        }
        ("os-mode", Some(mode @ (0 | 2)), _) => {
            profile[1] = (profile[1] & 0xf0) | (active * 4 + mode);
            if mode == 2 {
                profile[6] &= !1;
            }
        }
        ("win-lock", _, Some(enabled)) if !mac_mode(profile) => {
            profile[6] = (profile[6] & !1) | u8::from(enabled);
        }
        ("key-chatter-optimization", _, Some(enabled)) => {
            profile[7] = (profile[7] & 0x1f) | if enabled { 0xe0 } else { 0 };
        }
        ("rt-stability", _, Some(enabled)) => {
            profile[7] = (profile[7] & !2) | (u8::from(enabled) << 1);
        }
        ("dynamic-calibration", _, Some(enabled)) => {
            profile[7] = (profile[7] & !4) | (u8::from(enabled) << 2);
        }
        _ => return Err(Step::Unavailable),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(command: u8, offset: u16, payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![0; 65];
        let [low, high] = offset.to_le_bytes();
        frame[1..9].copy_from_slice(&[0xaa, command, 0, 0, payload.len() as u8, low, high, 0]);
        frame[9..9 + payload.len()].copy_from_slice(payload);
        frame[4] = checksum(&frame[5..9 + payload.len()]);
        frame
    }

    #[test]
    fn every_binding_reads_a_profile_then_changes_only_lighting_speed() {
        for model in MODELS {
            let mut profile = [0x36; 64];
            profile[8..11].copy_from_slice(&[4, 60, 3]);
            let fixture = |bytes: &[u8]| {
                vec![
                    vec![],
                    reply(4, 0, &[1, 3, 0, 1, 2, 3]),
                    vec![],
                    reply(5, 64, &bytes[..56]),
                    vec![],
                    reply(5, 120, &bytes[56..]),
                ]
            };
            let mut request = Request {
                model_id: (*model).into(),
                control_id: "lighting-speed".into(),
                hid_product_id: None,
                sequence_seed: 0,
                operation: Operation::Read,
                value: None,
                replies: fixture(&profile),
            };
            assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == 2));
            request.operation = Operation::Write;
            request.value = Some(4.into());
            profile[10] = 1;
            assert!(matches!(run(&request), Err(Step::Exchange { data, .. })
                if data[1..4] == [0x55,6,0] && data[9..] == profile[..56]));
            request
                .replies
                .extend([vec![], reply(6, 64, &[]), vec![], reply(6, 72, &[])]);
            assert!(matches!(run(&request), Ok(Step::Submitted)));
            request.operation = Operation::Read;
            request.replies = fixture(&profile);
            assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == 4));
        }
    }
    #[test]
    fn normal_polling_rate_uses_the_same_field_on_usb_and_radio() {
        for model in ["k99-v3-usb", "k99-v3-24g"] {
            let mut profile = [0x36; 64];
            profile[4] = 0xa4;
            profile[38] = 2;
            let fixture = |bytes: &[u8]| {
                vec![
                    vec![],
                    reply(4, 0, &[1, 3, 0, 1, 2, 3]),
                    vec![],
                    reply(5, 64, &bytes[..56]),
                    vec![],
                    reply(5, 120, &bytes[56..]),
                ]
            };
            let mut request = Request {
                model_id: model.into(),
                control_id: "polling-rate".into(),
                hid_product_id: None,
                sequence_seed: 0,
                operation: Operation::Read,
                value: None,
                replies: fixture(&profile),
            };
            assert!(
                matches!(run(&request), Ok(Step::ScopedValue { value, scope, .. })
                if value == 1000 && scope == "profile-1")
            );
            request.operation = Operation::Write;
            request.value = Some(8000.into());
            profile[4] = 0xa1;
            assert!(matches!(run(&request), Err(Step::Exchange { data, .. })
                if data[1..4] == [0x55,6,0] && data[9..] == profile[..56]));
            request
                .replies
                .extend([vec![], reply(6, 64, &[]), vec![], reply(6, 72, &[])]);
            assert!(
                matches!(run(&request), Ok(Step::ScopedSubmitted { scope }) if scope == "profile-1")
            );
            request.operation = Operation::Read;
            request.replies = fixture(&profile);
            assert!(matches!(run(&request), Ok(Step::ScopedValue { value, .. }) if value == 8000));

            request.model_id = "ace-60-usb".into();
            request.control_id = "polling-rate-reading".into();
            profile[4] = 4;
            request.replies = fixture(&profile);
            assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == 1000));
            request.operation = Operation::Write;
            assert!(matches!(run(&request), Err(Step::Unavailable)));
        }
    }

    #[test]
    fn enhanced_rate_requires_both_firmware_and_usb_mode_flags() {
        let mut profile = [0; 64];
        profile[4] = 4;
        for flags in 0..=3 {
            let mut info = [0; 7];
            info[6] = flags;
            let request = Request {
                model_id: "ace-68-turbo-16k-usb".into(),
                control_id: "polling-rate".into(),
                hid_product_id: None,
                sequence_seed: 0,
                operation: Operation::Read,
                value: None,
                replies: vec![
                    vec![],
                    reply(4, 0, &[0, 1, 0, 1, 2, 3]),
                    vec![],
                    reply(5, 0, &profile[..56]),
                    vec![],
                    reply(5, 56, &profile[56..]),
                    vec![],
                    reply(3, 0, &info),
                ],
            };
            assert!(
                matches!(run(&request), Ok(Step::ScopedValue { options:Some(values), .. })
                if values.contains(&16000) == (flags == 3))
            );
        }
    }
}
