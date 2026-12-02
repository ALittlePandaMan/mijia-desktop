use mijia_peripheral_sdk::{Direction, Next, Operation, Request, Step, Transcript};

const LENGTH: usize = 65;
const RATES: [i64; 4] = [125, 250, 500, 1000];
const STATUS: [u8; 2] = [0x55, 0xed];
const VERSION: [u8; 2] = [0x55, 0x03];
const BATTERY: [u8; 8] = [0x55, 0x30, 0xa5, 0x0b, 0x2e, 1, 1, 1];
const PROFILE: [u8; 8] = [0x55, 0x0e, 0xa5, 0x0b, 0x30, 1, 1, 1];
const SUBMIT: [u8; 8] = [0x55, 0x0f, 0xae, 0x0a, 0x30, 1, 1, 1];

struct Model {
    wireless: bool,
    max_dpi: i64,
    sensor_tuning: bool,
    rotation: bool,
}

fn model(id: &str) -> Option<Model> {
    let family = id
        .strip_suffix("-usb")
        .or_else(|| id.strip_suffix("-24g"))?;
    let max_dpi = match family {
        "g3-a" | "g3-v2" | "g7" | "a7e" | "a7e-pro" => 12000,
        "g3-v2-pro" | "g7-pro" => 26000,
        _ => return None,
    };
    Some(Model {
        wireless: id.ends_with("-24g"),
        max_dpi,
        sensor_tuning: family != "g3-v2",
        rotation: matches!(family, "g3-v2-pro" | "g7-pro"),
    })
}

pub fn supports(id: &str) -> bool {
    model(id).is_some()
}

fn exchange<'a>(io: &mut Transcript<'a>, data: &[u8]) -> Next<&'a [u8]> {
    let mut frame = vec![0; LENGTH];
    frame[1..=data.len()].copy_from_slice(data);
    io.send(Direction::Output, frame)?;
    for _ in 0..=6 {
        let reply = io.receive(Direction::Input, 0, LENGTH)?;
        if reply[1..3] == [0xaa, data[1]] {
            return Ok(&reply[1..]);
        }
    }
    Err(Step::Unavailable)
}

pub fn run(request: &Request) -> Next<Step> {
    let model = model(&request.model_id).ok_or(Step::Unavailable)?;
    let mut io = Transcript::new(request);
    let mut wireless = model.wireless;
    if model.wireless {
        let status = exchange(&mut io, &STATUS)?;
        match status[8] {
            0 => {}
            1 if request.control_id == "connection" && request.operation == Operation::Read => {
                return Ok(Step::value("离线"));
            }
            2 => wireless = false,
            _ => return Err(Step::Unavailable),
        }
    }
    match (request.control_id.as_str(), request.operation) {
        ("connection", Operation::Read) => {
            exchange(&mut io, &BATTERY)?;
            return Ok(Step::value("在线"));
        }
        ("battery", Operation::Read) => {
            let level = exchange(&mut io, &BATTERY)?[8];
            return (level <= 100)
                .then(|| Step::value(level))
                .ok_or(Step::Unavailable);
        }
        _ => {}
    }

    let control = request.control_id.as_str();
    if control == "sensor-angle" {
        if !model.rotation {
            return Err(Step::Unavailable);
        }
        let firmware = exchange(&mut io, &VERSION)?;
        if !firmware[23..26].iter().all(u8::is_ascii_digit) || &firmware[23..26] < b"235".as_slice()
        {
            return Err(Step::Unavailable);
        }
    }

    let profile = exchange(&mut io, &PROFILE)?;
    let count = profile[11];
    let stage = profile[12];
    if !(1..=6).contains(&count) || !(1..=count).contains(&stage) {
        return Err(Step::Unavailable);
    }
    let mut data = [0; 64];
    data[..8].copy_from_slice(&SUBMIT);
    data[10..25].copy_from_slice(&profile[10..25]);
    data[48..54].copy_from_slice(&profile[48..54]);
    data[55] = profile[55];

    let value = request.value.as_ref();
    let target = value.and_then(|value| value.as_i64());
    let write = request.operation == Operation::Write;
    let result = match control {
        "dpi-stage" => {
            if !write {
                return Ok(Step::Value {
                    value: stage.into(),
                    options: Some((1..=i32::from(count)).collect()),
                });
            }
            setting_byte(&mut data[12], target, 1, i64::from(count), write)?
        }
        "dpi-stage-count" => {
            if write {
                if count == 6 || target != Some(i64::from(count + 1)) {
                    return Err(Step::Unavailable);
                }
                let source = dpi_offset(stage);
                data.copy_within(source..source + 2, dpi_offset(count + 1));
                data[11] += 1;
            }
            Step::value(count)
        }
        "dpi-stage-remove" if write && count > 1 && target == Some(i64::from(stage)) => {
            let next = dpi_offset(stage) + 2;
            if stage < count {
                data.copy_within(next..dpi_offset(count) + 2, dpi_offset(stage));
            }
            data[11] -= 1;
            data[12] = stage.min(count - 1);
            Step::value(stage)
        }
        "dpi" => dpi_setting(&mut data, stage, model.max_dpi, target, write)?,
        "polling-rate" if wireless => {
            let rate = RATES
                .get(usize::from(
                    data[10].checked_sub(1).ok_or(Step::Unavailable)?,
                ))
                .ok_or(Step::Unavailable)?;
            if write {
                data[10] = RATES
                    .iter()
                    .position(|rate| Some(*rate) == target)
                    .ok_or(Step::Unavailable)? as u8
                    + 1;
            }
            Step::Value {
                value: (*rate).into(),
                options: Some(RATES.iter().map(|rate| *rate as i32).collect()),
            }
        }
        "polling-rate" if !write => Step::Value {
            value: 1000.into(),
            options: Some(vec![1000]),
        },
        "debounce" => setting_byte(&mut data[51], target, 0, 20, write)?,
        "sensor-sleep-time" => setting_byte(&mut data[52], target, 0, 100, write)?,
        "scroll-direction" => setting_byte(&mut data[48], target, 0, 1, write)?,
        "lod" if model.sensor_tuning => setting_byte(&mut data[49], target, 1, 2, write)?,
        "angle-snapping" if model.sensor_tuning => {
            toggle(&mut data[50], 1, value.and_then(|v| v.as_bool()), write)?
        }
        "ripple-control" if model.sensor_tuning => {
            toggle(&mut data[50], 16, value.and_then(|v| v.as_bool()), write)?
        }
        "motion-sync" if model.sensor_tuning => {
            toggle(&mut data[50], 32, value.and_then(|v| v.as_bool()), write)?
        }
        "high-speed-mode" if model.sensor_tuning => {
            toggle(&mut data[53], 1, value.and_then(|v| v.as_bool()), write)?
        }
        "sensor-angle" => {
            let mut encoded = i64::from(data[55] as i8);
            if !(-30..=30).contains(&encoded) {
                return Err(Step::Unavailable);
            }
            if write {
                encoded = target
                    .filter(|angle| (-30..=30).contains(angle))
                    .ok_or(Step::Unavailable)?;
                data[55] = encoded as i8 as u8;
            }
            Step::value(encoded)
        }
        _ => {
            let index = control
                .strip_prefix("dpi-stage-")
                .and_then(|suffix| suffix.parse::<u8>().ok())
                .filter(|index| (1..=count).contains(index))
                .ok_or(Step::Unavailable)?;
            dpi_setting(&mut data, index, model.max_dpi, target, write)?
        }
    };
    if !write {
        return Ok(result);
    }

    let active = data[12];
    dpi_setting(&mut data, active, model.max_dpi, None, false)?;
    exchange(&mut io, &data)?;
    Ok(Step::Submitted)
}

fn dpi_offset(stage: u8) -> usize {
    13 + usize::from(stage - 1) * 2
}

fn dpi_setting(
    data: &mut [u8],
    stage: u8,
    max_dpi: i64,
    target: Option<i64>,
    write: bool,
) -> Next<Step> {
    let offset = dpi_offset(stage);
    let current = i64::from(u16::from_le_bytes([data[offset], data[offset + 1]]));
    if !(200..=max_dpi).contains(&current) {
        return Err(Step::Unavailable);
    }
    if write {
        let target = target
            .filter(|dpi| (200..=max_dpi).contains(dpi))
            .ok_or(Step::Unavailable)?;
        data[offset..offset + 2].copy_from_slice(&(target as u16).to_le_bytes());
    }
    Ok(Step::value(current))
}

fn setting_byte(byte: &mut u8, target: Option<i64>, min: i64, max: i64, write: bool) -> Next<Step> {
    let valid = min..=max;
    if !valid.contains(&i64::from(*byte)) {
        return Err(Step::Unavailable);
    }
    if write {
        *byte = target
            .filter(|value| valid.contains(value))
            .ok_or(Step::Unavailable)? as u8;
    }
    Ok(Step::value(*byte))
}

fn toggle(byte: &mut u8, mask: u8, target: Option<bool>, write: bool) -> Next<Step> {
    if write {
        let target = target.ok_or(Step::Unavailable)?;
        *byte = (*byte & !mask) | if target { mask } else { 0 };
    }
    Ok(Step::value(*byte & mask != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wireless_dpi_preserves_rate_and_other_settings_and_confirms_from_fresh_profile() {
        let mut status = vec![0; LENGTH];
        status[1..3].copy_from_slice(&[0xaa, 0xed]);
        let mut profile = vec![0; LENGTH];
        profile[1..3].copy_from_slice(&[0xaa, 0x0e]);
        profile[11..16].copy_from_slice(&[4, 2, 1, 0x40, 0x06]);
        profile[49..55].copy_from_slice(&[2, 1, 0x10, 8, 3, 0]);
        let mut request = Request {
            model_id: "g3-v2-24g".into(),
            control_id: "dpi".into(),
            operation: Operation::Read,
            value: None,
            hid_product_id: None,
            sequence_seed: 0,
            replies: vec![vec![], status, vec![], profile.clone()],
        };
        assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == 1600));
        request.operation = Operation::Write;
        request.value = Some(1800.into());
        assert!(matches!(run(&request), Err(Step::Exchange { data, .. })
            if data[..9] == [0,0x55,0x0f,0xae,0x0a,0x30,1,1,1]
                && data[11..16] == [4,2,1,0x08,0x07]
                && data[49..55] == [2,1,0x10,8,3,0]));
        let mut ack = vec![0; LENGTH];
        ack[1..3].copy_from_slice(&[0xaa, 0x0f]);
        request.replies.extend([vec![], ack]);
        assert!(matches!(run(&request), Ok(Step::Submitted)));
        request.operation = Operation::Read;
        request.replies.truncate(3);
        profile[14..16].copy_from_slice(&[0x08, 0x07]);
        request.replies.push(profile);
        assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == 1800));
    }
}
