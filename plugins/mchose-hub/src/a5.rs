use mijia_peripheral_sdk::{Direction, Next, Operation, Request, Step, Transcript};

const REPORT: u8 = 8;
const LENGTH: usize = 17;
const RATES: [(i32, u8); 6] = [
    (125, 8),
    (250, 4),
    (500, 2),
    (1000, 1),
    (2000, 16),
    (4000, 32),
];

const MAX_DPI_STAGES: u8 = 6;
const DPI_STAGE_COUNT: u16 = 0x02;
const DPI_STAGE: u16 = 0x04;
const DPI_LIGHT_MODE: u16 = 0x4c;
const DPI_LIGHT_BRIGHTNESS: u16 = 0x4e;
const DPI_LIGHT_SPEED: u16 = 0x50;
const DPI_LIGHT_ENABLED: u16 = 0x52;
const SENSOR_SLEEP_ENABLED: u16 = 0xb5;
const SENSOR_SLEEP_TIME: u16 = 0xb7;
const SENSOR_MODE: u16 = 0xb9;
const READ_BATTERY: u8 = 0x04;
const SET_LONG_RANGE: u8 = 0x16;
const GET_LONG_RANGE: u8 = 0x17;
const SLEEP_TICKS: [u8; 10] = [3, 6, 30, 60, 90, 120, 150, 180, 210, 240];
const DPI_BRIGHTNESS_VALUES: [u8; 10] = [16, 30, 60, 90, 128, 150, 180, 210, 230, 255];

fn checksum(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .fold(0x55u8, |checksum, byte| checksum.wrapping_sub(*byte))
}
fn frame(command: u8, address: u16, count: u8, payload: &[u8]) -> Vec<u8> {
    let [hi, lo] = address.to_be_bytes();
    let mut frame = vec![
        REPORT, command, 0, hi, lo, count, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    frame[6..6 + payload.len()].copy_from_slice(payload);
    frame[16] = checksum(&frame[..16]);
    frame
}
fn exchange<'a>(io: &mut Transcript<'a>, request: Vec<u8>) -> Next<&'a [u8]> {
    let command = request[1];
    let exact_echo = (command == 7).then(|| request.clone());
    io.send(Direction::Output, request)?;
    for _ in 0..=8 {
        let reply = io.receive(Direction::Input, REPORT, LENGTH)?;
        if checksum(reply) != 0 {
            return Err(Step::Unavailable);
        }
        if reply[1] == 0x0a {
            continue;
        }
        if reply[1] != command
            || exact_echo
                .as_ref()
                .is_some_and(|expected| reply != expected)
        {
            return Err(Step::Unavailable);
        }
        return Ok(reply);
    }
    Err(Step::Unavailable)
}
fn read<'a>(io: &mut Transcript<'a>, address: u16, count: u8) -> Next<&'a [u8]> {
    let reply = exchange(io, frame(8, address, count, &[]))?;
    if reply[5] != count || reply[3..5] != address.to_be_bytes() {
        return Err(Step::Unavailable);
    }
    Ok(&reply[6..6 + usize::from(count)])
}
fn write(io: &mut Transcript, address: u16, bytes: &[u8]) -> Next<()> {
    exchange(io, frame(7, address, bytes.len() as u8, bytes))?;
    Ok(())
}

fn command_reply<'a>(
    io: &mut Transcript<'a>,
    command: u8,
    outgoing: &[u8],
    count: u8,
) -> Next<&'a [u8]> {
    let reply = exchange(io, frame(command, 0, outgoing.len() as u8, outgoing))?;
    if reply[2..5] != [0, 0, 0] || reply[5] != count {
        return Err(Step::Unavailable);
    }
    Ok(&reply[6..6 + usize::from(count)])
}

// Single-byte EEPROM fields are stored as separate value/checksum pairs.
// The 1.0.0.4 USB library's parser and compare-update path use these same records.
fn read_byte(io: &mut Transcript, address: u16) -> Next<u8> {
    let bytes = read(io, address, 2)?;
    if checksum(bytes) != 0 {
        return Err(Step::Unavailable);
    }
    Ok(bytes[0])
}

fn write_byte(io: &mut Transcript, address: u16, value: u8) -> Next<()> {
    write(io, address, &[value, checksum(&[value])])
}

fn number(request: &Request) -> Next<i64> {
    request
        .value
        .as_ref()
        .and_then(|value| value.as_i64())
        .ok_or(Step::Unavailable)
}

fn number_in(request: &Request, bounds: std::ops::RangeInclusive<u8>) -> Next<u8> {
    let value = u8::try_from(number(request)?).map_err(|_| Step::Unavailable)?;
    if !bounds.contains(&value) {
        return Err(Step::Unavailable);
    }
    Ok(value)
}

fn byte_control(
    io: &mut Transcript,
    request: &Request,
    address: u16,
    bounds: std::ops::RangeInclusive<u8>,
) -> Next<Step> {
    let current = read_byte(io, address)?;
    if !bounds.contains(&current) {
        return Err(Step::Unavailable);
    }
    if request.operation == Operation::Read {
        return Ok(Step::value(current));
    }
    let target = number_in(request, bounds)?;
    write_byte(io, address, target)?;
    Ok(Step::Submitted)
}

fn switch_control(io: &mut Transcript, request: &Request, address: u16) -> Next<Step> {
    let current = read_byte(io, address)? != 0;
    if request.operation == Operation::Read {
        return Ok(Step::value(current));
    }
    let target = request
        .value
        .as_ref()
        .and_then(|value| value.as_bool())
        .ok_or(Step::Unavailable)?;
    write_byte(io, address, u8::from(target))?;
    Ok(Step::Submitted)
}

fn battery(io: &mut Transcript) -> Next<Step> {
    // The 1K receiver counts the level and charge flag. Some replies also
    // include the voltage in their declared count, always at the same offsets.
    let reply = exchange(io, frame(READ_BATTERY, 0, 0, &[]))?;
    if reply[2..5] != [0, 0, 0] || !matches!(reply[5], 2 | 4) {
        return Err(Step::Unavailable);
    }
    let level = reply[6];
    if level > 100 {
        return Err(Step::Unavailable);
    }
    Ok(Step::value(level))
}

fn long_range(io: &mut Transcript, request: &Request) -> Next<Step> {
    let current = command_reply(io, GET_LONG_RANGE, &[], 10)?[0];
    if current > 1 {
        return Err(Step::Unavailable);
    }
    if request.operation == Operation::Read {
        return Ok(Step::value(current == 1));
    }
    let target = request
        .value
        .as_ref()
        .and_then(|value| value.as_bool())
        .ok_or(Step::Unavailable)?;
    let mut outgoing = [0; 10];
    outgoing[0] = u8::from(target);
    let reply = exchange(io, frame(SET_LONG_RANGE, 0, 10, &outgoing))?;
    if reply[2..5] != [0, 0, 0] || !(1..=10).contains(&reply[5]) || reply[6] != outgoing[0] {
        return Err(Step::Unavailable);
    }
    Ok(Step::Submitted)
}

fn dpi(bytes: &[u8]) -> Next<i32> {
    if !matches!(bytes[2] & 0x33, 0 | 0x11)
        || bytes[0] != bytes[1]
        || bytes[2] >> 6 != (bytes[2] >> 2) & 3
        || checksum(bytes) != 0
    {
        return Err(Step::Unavailable);
    }
    let code = i32::from(bytes[0]) | (i32::from(bytes[2] >> 6) << 8);
    Ok((code + 1) * if bytes[2] & 0x11 == 0 { 50 } else { 100 })
}
fn encode_dpi(dpi: i64) -> Next<[u8; 4]> {
    let step = match dpi {
        50..=26000 if dpi % 50 == 0 => 50,
        26100..=32000 if dpi % 100 == 0 => 100,
        _ => return Err(Step::Unavailable),
    };
    let code = (dpi / step - 1) as u16;
    let lo = code as u8;
    let hi = (code >> 8) as u8;
    let extension = (hi << 6) | (hi << 2) | if step == 100 { 0x11 } else { 0 };
    Ok([lo, lo, extension, checksum(&[lo, lo, extension])])
}

fn stage_count(io: &mut Transcript) -> Next<u8> {
    let count = read_byte(io, DPI_STAGE_COUNT)?;
    if !(1..=MAX_DPI_STAGES).contains(&count) {
        return Err(Step::Unavailable);
    }
    Ok(count)
}

fn change_stage_count(io: &mut Transcript, request: &Request) -> Next<Step> {
    let count = stage_count(io)?;
    if request.operation == Operation::Read {
        return Ok(Step::value(count));
    }
    let target = number_in(request, 1..=MAX_DPI_STAGES)?;
    let current = read_byte(io, DPI_STAGE)?;
    if count.abs_diff(target) != 1 || current >= count {
        return Err(Step::Unavailable);
    }

    if target > count {
        // Initialize the hidden slot before exposing it so a lost connection
        // cannot expose a partially written setting.
        let dpi_record = read(io, dpi_address(current), 4)?;
        dpi(dpi_record)?;
        let color = dpi_color(io, current)?;
        write(io, dpi_address(count), dpi_record)?;
        write(io, dpi_color_address(count), color)?;
    } else if current >= target {
        let fallback = target - 1;
        dpi(read(io, dpi_address(fallback), 4)?)?;
        dpi_color(io, fallback)?;
        write_byte(io, DPI_STAGE, fallback)?;
    }
    // The removed preset stays in EEPROM but is no longer an active stage.
    write_byte(io, DPI_STAGE_COUNT, target)?;
    Ok(Step::Submitted)
}

fn remove_stage(io: &mut Transcript, request: &Request) -> Next<Step> {
    let count = stage_count(io)?;
    let selected = read_byte(io, DPI_STAGE)?;
    let target = number_in(request, 1..=count)? - 1;
    if count < 2 || selected != target {
        return Err(Step::Unavailable);
    }

    let remaining = count - 1;
    // Read and validate all surviving presets before overwriting any slot.
    let mut shift = Vec::new();
    for index in target + 1..count {
        let record = read(io, dpi_address(index), 4)?;
        dpi(record)?;
        shift.push((index - 1, record, dpi_color(io, index)?));
    }
    if target == remaining {
        let fallback = remaining - 1;
        dpi(read(io, dpi_address(fallback), 4)?)?;
        dpi_color(io, fallback)?;
        write_byte(io, DPI_STAGE, fallback)?;
    }
    for (index, record, color) in shift {
        write(io, dpi_address(index), record)?;
        write(io, dpi_color_address(index), color)?;
    }
    write_byte(io, DPI_STAGE_COUNT, remaining)?;
    Ok(Step::Submitted)
}

fn active_stage(io: &mut Transcript, request: &Request) -> Next<Step> {
    let count = stage_count(io)?;
    let current = read_byte(io, DPI_STAGE)?;
    if current >= count {
        return Err(Step::Unavailable);
    }
    if request.operation == Operation::Read {
        return Ok(Step::Value {
            value: (current + 1).into(),
            options: Some((1..=i32::from(count)).collect()),
        });
    }
    let target = number_in(request, 1..=count)? - 1;
    dpi(read(io, dpi_address(target), 4)?)?;
    write_byte(io, DPI_STAGE, target)?;
    Ok(Step::Submitted)
}

fn dpi_address(index: u8) -> u16 {
    12 + u16::from(index) * 4
}

fn dpi_color_address(index: u8) -> u16 {
    0x2c + u16::from(index) * 4
}

fn dpi_color<'a>(io: &mut Transcript<'a>, index: u8) -> Next<&'a [u8]> {
    let color = read(io, dpi_color_address(index), 4)?;
    if checksum(color) != 0 {
        return Err(Step::Unavailable);
    }
    Ok(color)
}

fn dpi_control(io: &mut Transcript, request: &Request, index: u8) -> Next<Step> {
    let address = dpi_address(index);
    let current = dpi(read(io, address, 4)?)?;
    if request.operation == Operation::Read {
        return Ok(Step::value(current));
    }
    write(io, address, &encode_dpi(number(request)?)?)?;
    Ok(Step::Submitted)
}

fn sleep_time(io: &mut Transcript, request: &Request) -> Next<Step> {
    let current = read_byte(io, SENSOR_SLEEP_TIME)?;
    if !SLEEP_TICKS.contains(&current) {
        return Err(Step::Unavailable);
    }
    if request.operation == Operation::Read {
        return Ok(Step::value(u16::from(current) * 10));
    }
    let target_seconds = number(request)?;
    let target = SLEEP_TICKS
        .into_iter()
        .find(|ticks| i64::from(*ticks) * 10 == target_seconds)
        .ok_or(Step::Unavailable)?;
    if read_byte(io, SENSOR_SLEEP_ENABLED)? == 0 {
        return Err(Step::Unavailable);
    }
    write_byte(io, SENSOR_SLEEP_TIME, target)?;
    Ok(Step::Submitted)
}

fn lamp_mode(io: &mut Transcript, request: &Request) -> Next<Step> {
    let enabled = read_byte(io, DPI_LIGHT_ENABLED)? != 0;
    if request.operation == Operation::Read && !enabled {
        return Ok(Step::value(0));
    }
    if request.operation == Operation::Write && number(request)? == 0 {
        write_byte(io, DPI_LIGHT_ENABLED, 0)?;
        return Ok(Step::Submitted);
    }
    let current = read_byte(io, DPI_LIGHT_MODE)?;
    if request.operation == Operation::Read {
        return match current {
            1 | 2 => Ok(Step::value(current)),
            _ => Err(Step::Unavailable),
        };
    }
    let target = number_in(request, 1..=2)?;
    if enabled || current != target {
        write_byte(io, DPI_LIGHT_MODE, target)?;
    }
    if !enabled {
        write_byte(io, DPI_LIGHT_ENABLED, 1)?;
    }
    Ok(Step::Submitted)
}

fn require_lamp_mode(io: &mut Transcript, mode: u8) -> Next<()> {
    if read_byte(io, DPI_LIGHT_ENABLED)? == 0 || read_byte(io, DPI_LIGHT_MODE)? != mode {
        return Err(Step::Unavailable);
    }
    Ok(())
}

fn lamp_brightness(io: &mut Transcript, request: &Request) -> Next<Step> {
    let raw = read_byte(io, DPI_LIGHT_BRIGHTNESS)?;
    // The old driver also decodes an existing 120-byte encoding as level 5.
    let current = DPI_BRIGHTNESS_VALUES
        .iter()
        .position(|byte| *byte == if raw == 120 { 128 } else { raw })
        .ok_or(Step::Unavailable)? as u8
        + 1;
    if request.operation == Operation::Read {
        return Ok(Step::value(current));
    }
    let target = number_in(request, 1..=10)?;
    require_lamp_mode(io, 1)?;
    write_byte(
        io,
        DPI_LIGHT_BRIGHTNESS,
        DPI_BRIGHTNESS_VALUES[usize::from(target - 1)],
    )?;
    Ok(Step::Submitted)
}
const WIRELESS_MODELS: [&str; 3] = ["a5-24g", "a5-pro-24g", "a5-pro-max-24g"];
const WIRED_MODELS: [&str; 3] = ["a5-usb", "a5-pro-usb", "a5-pro-max-usb"];

fn identify<'a>(io: &mut Transcript<'a>) -> Next<(&'static str, u8)> {
    let identity = exchange(io, frame(1, 0, 8, &[0x0a, 0x0b, 0x0c, 0x0d]))?;
    let models = if matches!(identity[12], 2 | 3) {
        &WIRED_MODELS
    } else {
        &WIRELESS_MODELS
    };
    let model = if identity[10] == 0x15 {
        identity[11]
            .checked_sub(1)
            .and_then(|index| models.get(usize::from(index)))
            .copied()
    } else {
        None
    };
    Ok((model.unwrap_or("unknown"), identity[12]))
}

pub fn probe(request: &Request) -> Next<Step> {
    let (model, _) = identify(&mut Transcript::new(request))?;
    Ok(Step::value(model))
}

pub fn supports(model: &str) -> bool {
    WIRELESS_MODELS.contains(&model) || WIRED_MODELS.contains(&model)
}

pub fn run(request: &Request) -> Next<Step> {
    let mut io = Transcript::new(request);
    let status = exchange(&mut io, frame(3, 0, 0, &[]))?;
    if status[5] != 1 {
        return Err(Step::Unavailable);
    }
    let online = status[6] != 0;
    let (model, receiver_type) = identify(&mut io)?;
    if model != request.model_id {
        return Err(Step::Unavailable);
    }
    let rate_count = match receiver_type {
        0 | 2 => 4,
        4 => 5,
        1 | 3 => 6,
        _ => return Err(Step::Unavailable),
    }
    .min(if matches!(model, "a5-24g" | "a5-usb") {
        4
    } else {
        RATES.len()
    });
    if request.control_id == "connection" && request.operation == Operation::Read {
        return Ok(Step::value(if online { "在线" } else { "离线" }));
    }
    if !online {
        return Err(Step::Unavailable);
    }
    match (request.control_id.as_str(), request.operation) {
        ("polling-rate", operation) => {
            let rates = &RATES[..rate_count];
            if operation == Operation::Read {
                let reply = read(&mut io, 0, 1)?;
                let (rate, _) = rates
                    .iter()
                    .find(|(_, code)| *code == reply[0])
                    .ok_or(Step::Unavailable)?;
                return Ok(Step::Value {
                    value: (*rate).into(),
                    options: Some(rates.iter().map(|(rate, _)| *rate).collect()),
                });
            }
            let rate = request
                .value
                .as_ref()
                .and_then(|value| value.as_i64())
                .ok_or(Step::Unavailable)?;
            let (_, code) = rates
                .iter()
                .find(|(hz, _)| i64::from(*hz) == rate)
                .ok_or(Step::Unavailable)?;
            write(&mut io, 0, &[*code, checksum(&[*code])])?;
        }
        ("dpi", _) => {
            let stage = read(&mut io, DPI_STAGE, 1)?[0];
            if stage >= MAX_DPI_STAGES {
                return Err(Step::Unavailable);
            }
            return dpi_control(&mut io, request, stage);
        }
        ("dpi-stage-count", _) => return change_stage_count(&mut io, request),
        ("dpi-stage-remove", Operation::Write) => return remove_stage(&mut io, request),
        ("battery", Operation::Read) => return battery(&mut io),
        ("long-range", _) => return long_range(&mut io, request),
        ("dpi-stage", _) => return active_stage(&mut io, request),
        (id, _) if id.starts_with("dpi-stage-") => {
            let Some(index) = ["1", "2", "3", "4", "5", "6"]
                .iter()
                .position(|suffix| id.strip_prefix("dpi-stage-") == Some(*suffix))
            else {
                return Err(Step::Unavailable);
            };
            if index >= usize::from(stage_count(&mut io)?) {
                return Err(Step::Unavailable);
            }
            return dpi_control(&mut io, request, index as u8);
        }
        ("debounce", _) => return byte_control(&mut io, request, 0xa9, 0..=20),
        ("lod", _) => return byte_control(&mut io, request, 0x0a, 1..=2),
        ("motion-sync", _) => return switch_control(&mut io, request, 0xab),
        ("angle-snapping", _) => return switch_control(&mut io, request, 0xaf),
        ("ripple-control", _) => return switch_control(&mut io, request, 0xb1),
        ("sensor-sleep-enabled", _) => {
            return switch_control(&mut io, request, SENSOR_SLEEP_ENABLED)
        }
        ("sensor-sleep-time", _) => return sleep_time(&mut io, request),
        ("sensor-mode", operation) => {
            if operation == Operation::Write && !matches!(read_byte(&mut io, 0)?, 1 | 2 | 4 | 8) {
                return Err(Step::Unavailable);
            }
            return byte_control(&mut io, request, SENSOR_MODE, 0..=1);
        }
        ("dpi-light-mode", _) => return lamp_mode(&mut io, request),
        ("dpi-light-brightness", _) => return lamp_brightness(&mut io, request),
        ("dpi-light-speed", operation) => {
            if operation == Operation::Write {
                require_lamp_mode(&mut io, 2)?;
            }
            return byte_control(&mut io, request, DPI_LIGHT_SPEED, 1..=5);
        }
        _ => return Err(Step::Unavailable),
    }
    Ok(Step::Submitted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(control: &str, operation: Operation) -> Request {
        Request {
            hid_product_id: None,
            sequence_seed: 0,
            model_id: "a5-pro-max-24g".into(),
            control_id: control.into(),
            operation,
            value: None,
            replies: vec![
                vec![],
                frame(3, 0, 1, &[1]),
                vec![],
                frame(1, 0, 8, &[0, 0, 0, 0, 0x15, 3, 0]),
            ],
        }
    }

    fn read_record(request: &mut Request, address: u16, bytes: &[u8]) {
        request
            .replies
            .extend([vec![], frame(8, address, bytes.len() as u8, bytes)]);
    }

    fn read_byte_record(request: &mut Request, address: u16, raw: u8) {
        read_record(request, address, &[raw, checksum(&[raw])]);
    }

    fn assert_write(request: &Request, address: u16, bytes: &[u8]) {
        assert!(matches!(
            run(request),
            Err(Step::Exchange { direction: Direction::Output, data, .. })
            if data == frame(7, address, bytes.len() as u8, bytes)
        ));
    }

    fn acknowledge_write(request: &mut Request, address: u16, bytes: &[u8]) {
        request
            .replies
            .extend([vec![], frame(7, address, bytes.len() as u8, bytes)]);
    }

    #[test]
    fn receiver_selects_all_three_legacy_mice_and_checks_identity_before_writes() {
        for (index, model) in WIRELESS_MODELS.into_iter().enumerate() {
            let identity = frame(1, 0, 8, &[0, 0, 0, 0, 0x15, (index + 1) as u8, 0]);
            let mut operation = request("identify", Operation::Read);
            operation.replies = vec![vec![], identity.clone()];
            assert!(matches!(probe(&operation), Ok(Step::Value { value, .. }) if value == model));
            let mut operation = request("polling-rate", Operation::Write);
            operation.model_id = model.into();
            operation.value = Some(500.into());
            operation.replies[3] = identity;
            assert_write(&operation, 0, &[2, 0x53]);
            acknowledge_write(&mut operation, 0, &[2, 0x53]);
            assert!(matches!(run(&operation), Ok(Step::Submitted)));
            operation.operation = Operation::Read;
            operation.replies.truncate(4);
            read_record(&mut operation, 0, &[2]);
            assert!(matches!(run(&operation), Ok(Step::Value { value, .. }) if value == 500));
            operation.model_id = WIRELESS_MODELS[(index + 1) % WIRELESS_MODELS.len()].into();
            operation.operation = Operation::Write;
            assert!(matches!(run(&operation), Err(Step::Unavailable)));
        }
    }

    #[test]
    fn battery_reads_reported_percentage_and_rejects_malformed_report() {
        let mut operation = request("battery", Operation::Read);
        assert!(matches!(
            run(&operation),
            Err(Step::Exchange { direction: Direction::Output, data, .. })
            if data == frame(READ_BATTERY, 0, 0, &[])
        ));
        operation
            .replies
            .extend([vec![], frame(READ_BATTERY, 0, 4, &[0x22, 0, 0x0e, 0xae])]);
        assert!(matches!(
            run(&operation),
            Ok(Step::Value { value, .. }) if value == 34
        ));
        *operation.replies.last_mut().unwrap() = frame(READ_BATTERY, 0, 2, &[35, 0, 14, 174]);
        assert!(matches!(
            run(&operation),
            Ok(Step::Value { value, .. }) if value == 35
        ));
        *operation.replies.last_mut().unwrap() = frame(READ_BATTERY, 0, 4, &[0xff, 0, 0, 0]);
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
    }

    #[test]
    fn long_range_requires_baseline_and_checks_the_response_matches_the_target() {
        let mut operation = request("long-range", Operation::Write);
        operation.value = Some(true.into());
        operation
            .replies
            .extend([vec![], frame(GET_LONG_RANGE, 0, 10, &[0; 10])]);
        let mut outgoing = [0; 10];
        outgoing[0] = 1;
        assert!(matches!(
            run(&operation),
            Err(Step::Exchange { direction: Direction::Output, data, .. })
            if data == frame(SET_LONG_RANGE,0,10,&outgoing)
        ));
        operation
            .replies
            .extend([vec![], frame(SET_LONG_RANGE, 0, 1, &[0])]);
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
        *operation.replies.last_mut().unwrap() = frame(SET_LONG_RANGE, 0, 10, &outgoing);
        assert!(matches!(run(&operation), Ok(Step::Submitted)));
        let mut confirmation = request("long-range", Operation::Read);
        confirmation
            .replies
            .extend([vec![], frame(GET_LONG_RANGE, 0, 10, &outgoing)]);
        assert!(matches!(
            run(&confirmation),
            Ok(Step::Value { value, .. }) if value == true
        ));
    }

    #[test]
    fn appending_stage_exposes_count_only_after_the_new_slot_is_complete() {
        let mut operation = request("dpi-stage-count", Operation::Write);
        operation.value = Some(3.into());
        read_byte_record(&mut operation, DPI_STAGE_COUNT, 2);
        read_byte_record(&mut operation, DPI_STAGE, 1);
        let dpi = encode_dpi(2800).unwrap();
        let color = [0x00, 0xff, 0x00, 0x56];
        read_record(&mut operation, dpi_address(1), &dpi);
        read_record(&mut operation, dpi_color_address(1), &color);
        assert_write(&operation, dpi_address(2), &dpi);
        acknowledge_write(&mut operation, dpi_address(2), &dpi);
        assert_write(&operation, dpi_color_address(2), &color);
        acknowledge_write(&mut operation, dpi_color_address(2), &color);
        let count_record = [3, checksum(&[3])];
        assert_write(&operation, DPI_STAGE_COUNT, &count_record);
        acknowledge_write(&mut operation, DPI_STAGE_COUNT, &count_record);
        assert!(matches!(run(&operation), Ok(Step::Submitted)));
        let mut confirmation = request("dpi-stage-count", Operation::Read);
        read_byte_record(&mut confirmation, DPI_STAGE_COUNT, 3);
        assert!(matches!(
            run(&confirmation),
            Ok(Step::Value { value, .. }) if value == 3
        ));
        operation.value = Some(4.into());
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
    }

    #[test]
    fn removing_active_last_stage_selects_a_valid_fallback_before_shrinking() {
        let mut operation = request("dpi-stage-count", Operation::Write);
        operation.value = Some(1.into());
        read_byte_record(&mut operation, DPI_STAGE_COUNT, 2);
        read_byte_record(&mut operation, DPI_STAGE, 1);
        read_record(&mut operation, dpi_address(0), &encode_dpi(2500).unwrap());
        read_record(&mut operation, dpi_color_address(0), &[0xff, 0, 0, 0x56]);
        assert_write(&operation, DPI_STAGE, &[0, checksum(&[0])]);
        acknowledge_write(&mut operation, DPI_STAGE, &[0, checksum(&[0])]);
        assert_write(&operation, DPI_STAGE_COUNT, &[1, checksum(&[1])]);
        acknowledge_write(&mut operation, DPI_STAGE_COUNT, &[1, checksum(&[1])]);
        assert!(matches!(run(&operation), Ok(Step::Submitted)));
    }

    #[test]
    fn deleting_the_selected_middle_stage_keeps_successors_in_order_with_their_colors() {
        let mut operation = request("dpi-stage-remove", Operation::Write);
        operation.value = Some(2.into());
        read_byte_record(&mut operation, DPI_STAGE_COUNT, 4);
        read_byte_record(&mut operation, DPI_STAGE, 1);
        let third = encode_dpi(3200).unwrap();
        let fourth = encode_dpi(6400).unwrap();
        let third_color = [0x00, 0xff, 0x00, 0x56];
        let fourth_color = [0x00, 0x00, 0xff, 0x56];
        read_record(&mut operation, dpi_address(2), &third);
        read_record(&mut operation, dpi_color_address(2), &third_color);
        read_record(&mut operation, dpi_address(3), &fourth);
        read_record(&mut operation, dpi_color_address(3), &fourth_color);
        for (index, record, color) in [(1, third, third_color), (2, fourth, fourth_color)] {
            assert_write(&operation, dpi_address(index), &record);
            acknowledge_write(&mut operation, dpi_address(index), &record);
            assert_write(&operation, dpi_color_address(index), &color);
            acknowledge_write(&mut operation, dpi_color_address(index), &color);
        }
        assert_write(&operation, DPI_STAGE_COUNT, &[3, checksum(&[3])]);
        acknowledge_write(&mut operation, DPI_STAGE_COUNT, &[3, checksum(&[3])]);
        assert!(matches!(run(&operation), Ok(Step::Submitted)));
        operation.value = Some(3.into());
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
    }

    #[test]
    fn dpi_round_trips_both_steps_and_checks_record() {
        for (value, bytes) in [
            (1600, [0x1f, 0x1f, 0, 0x17]),
            (26000, [7, 7, 0x88, 0xbf]),
            (26100, [4, 4, 0x55, 0xf8]),
        ] {
            assert_eq!(encode_dpi(i64::from(value)).unwrap(), bytes);
            assert_eq!(dpi(&bytes).unwrap(), value);
        }
        assert!(encode_dpi(26050).is_err());
        assert!(dpi(&[0x1f, 0x1f, 0, 0]).is_err());
    }
    #[test]
    fn status_notification_does_not_confirm_online_or_a_setting() {
        let mut request = Request {
            hid_product_id: None,
            sequence_seed: 0,
            model_id: "a5-pro-max-24g".into(),
            control_id: "connection".into(),
            operation: Operation::Read,
            value: None,
            replies: vec![
                vec![],
                frame(0x0a, 0, 1, &[1]),
                frame(3, 0, 1, &[0]),
                vec![],
                frame(1, 0, 8, &[0, 0, 0, 0, 0x15, 3, 0]),
            ],
        };
        assert!(
            matches!(run(&request), Ok(Step::Value { value, .. }) if value.as_str() == Some("离线"))
        );
        request.control_id = "polling-rate".into();
        request.operation = Operation::Write;
        request.value = Some(500.into());
        assert!(matches!(run(&request), Err(Step::Unavailable)));
    }

    #[test]
    fn identity_and_rate_are_checked_before_write() {
        let mut request = Request {
            hid_product_id: None,
            sequence_seed: 0,
            model_id: "a5-pro-max-24g".into(),
            control_id: "polling-rate".into(),
            operation: Operation::Write,
            value: Some(4000.into()),
            replies: vec![
                vec![],
                frame(3, 0, 1, &[1]),
                vec![],
                frame(1, 0, 8, &[0, 0, 0, 0, 0x15, 3, 0]),
            ],
        };
        assert!(matches!(run(&request), Err(Step::Unavailable)));
        request.replies[3] = frame(1, 0, 8, &[0, 0, 0, 0, 0x15, 3, 1]);
        assert!(
            matches!(run(&request), Err(Step::Exchange { data, .. }) if data == frame(7, 0, 2, &[0x20, 0x35]))
        );
        request
            .replies
            .extend([vec![], frame(7, 0, 2, &[0x20, 0x35])]);
        assert!(matches!(run(&request), Ok(Step::Submitted)));
    }

    #[test]
    fn reports_and_applies_only_active_dpi_slots() {
        let mut selected = request("dpi-stage", Operation::Read);
        read_byte_record(&mut selected, DPI_STAGE_COUNT, 3);
        read_byte_record(&mut selected, DPI_STAGE, 2);
        assert!(
            matches!(run(&selected), Ok(Step::Value { value, options: Some(options) })
            if value.as_u64() == Some(3) && options == [1, 2, 3])
        );

        selected.operation = Operation::Write;
        selected.value = Some(4.into());
        assert!(matches!(run(&selected), Err(Step::Unavailable)));
        selected.value = Some(1.into());
        read_record(&mut selected, dpi_address(0), &encode_dpi(400).unwrap());
        assert_write(&selected, DPI_STAGE, &[0, 0x55]);

        let mut stage = request("dpi-stage-3", Operation::Write);
        stage.value = Some(1150.into());
        read_byte_record(&mut stage, DPI_STAGE_COUNT, 3);
        read_record(&mut stage, dpi_address(2), &encode_dpi(1600).unwrap());
        assert_write(&stage, dpi_address(2), &encode_dpi(1150).unwrap());
        stage.control_id = "dpi-stage-4".into();
        stage.replies.truncate(6);
        assert!(matches!(run(&stage), Err(Step::Unavailable)));
    }

    #[test]
    fn sensor_settings_validate_records_targets_and_interlocks() {
        let mut debounce = request("debounce", Operation::Write);
        debounce.value = Some(6.into());
        read_byte_record(&mut debounce, 0xa9, 8);
        assert_write(&debounce, 0xa9, &[6, 0x4f]);
        debounce.value = Some(21.into());
        assert!(matches!(run(&debounce), Err(Step::Unavailable)));
        debounce.operation = Operation::Read;
        debounce.replies[5] = frame(8, 0xa9, 2, &[8, 0]);
        assert!(matches!(run(&debounce), Err(Step::Unavailable)));

        let mut ripple = request("ripple-control", Operation::Write);
        ripple.value = Some(true.into());
        read_byte_record(&mut ripple, 0xb1, 0);
        assert_write(&ripple, 0xb1, &[1, 0x54]);

        let mut mode = request("sensor-mode", Operation::Write);
        mode.value = Some(1.into());
        read_byte_record(&mut mode, 0, 0x20);
        assert!(matches!(run(&mode), Err(Step::Unavailable)));

        let mut sleep = request("sensor-sleep-time", Operation::Write);
        sleep.value = Some(300.into());
        read_byte_record(&mut sleep, SENSOR_SLEEP_TIME, 6);
        read_byte_record(&mut sleep, SENSOR_SLEEP_ENABLED, 0);
        assert!(matches!(run(&sleep), Err(Step::Unavailable)));
        sleep.replies.truncate(6);
        read_byte_record(&mut sleep, SENSOR_SLEEP_ENABLED, 1);
        assert_write(&sleep, SENSOR_SLEEP_TIME, &[30, 0x37]);
    }

    #[test]
    fn dpi_lamp_mode_is_selected_before_enable_and_gates_lamp_writes() {
        let mut mode = request("dpi-light-mode", Operation::Write);
        mode.value = Some(2.into());
        read_byte_record(&mut mode, DPI_LIGHT_ENABLED, 0);
        read_byte_record(&mut mode, DPI_LIGHT_MODE, 1);
        assert_write(&mode, DPI_LIGHT_MODE, &[2, 0x53]);
        mode.replies
            .extend([vec![], frame(7, DPI_LIGHT_MODE, 2, &[2, 0x53])]);
        assert_write(&mode, DPI_LIGHT_ENABLED, &[1, 0x54]);

        let mut brightness = request("dpi-light-brightness", Operation::Write);
        brightness.value = Some(9.into());
        read_byte_record(&mut brightness, DPI_LIGHT_BRIGHTNESS, 128);
        read_byte_record(&mut brightness, DPI_LIGHT_ENABLED, 1);
        read_byte_record(&mut brightness, DPI_LIGHT_MODE, 2);
        assert!(matches!(run(&brightness), Err(Step::Unavailable)));
        brightness.replies.truncate(8);
        read_byte_record(&mut brightness, DPI_LIGHT_MODE, 1);
        assert_write(&brightness, DPI_LIGHT_BRIGHTNESS, &[230, 0x6f]);
    }
    #[test]
    fn wired_identity_distinguishes_the_three_models_from_wireless() {
        for (index, model) in WIRED_MODELS.iter().enumerate() {
            let mut reply = frame(1, 0, 8, &[10, 11, 12, 13, 0x15, index as u8 + 1, 2, 0]);
            reply[16] = checksum(&reply[..16]);
            let mut request = request("identify", Operation::Read);
            request.model_id = "a5-receiver".into();
            request.replies = vec![vec![], reply];
            assert!(matches!(probe(&request), Ok(Step::Value { value, .. }) if value == *model));
        }
    }
}
