use crate::g87::{
    apply_performance, find_keyboard, wired_keyboard, Control, Keyboard, PERFORMANCE,
};
use mijia_peripheral_sdk::{Direction, Next, Request, Step, Transcript};

const REPORT_LENGTH: usize = 520;
const DATA_START: usize = 8;
const READ_IDENTITY: u8 = 0x82;
const READ_PERFORMANCE: u8 = 0x84;
const WRITE_PERFORMANCE: u8 = 0x04;
const READ_BATTERY: u8 = 0x87;

fn frame(id: u8, command: u8, address: u8, length: usize, data: &[u8]) -> Vec<u8> {
    let [low, high] = (length as u16).to_le_bytes();
    let mut bytes = vec![0; REPORT_LENGTH];
    bytes[..DATA_START].copy_from_slice(&[id, command, address, 0, 1, 0, low, high]);
    bytes[DATA_START..DATA_START + data.len()].copy_from_slice(data);
    bytes
}

fn read<'a>(
    io: &mut Transcript<'a>,
    id: u8,
    command: u8,
    address: u8,
    length: usize,
) -> Next<&'a [u8]> {
    io.send(
        Direction::SetFeature,
        frame(id, command, address, length, &[]),
    )?;
    let reply = io.receive(Direction::GetFeature, id, REPORT_LENGTH)?;
    // The command is echoed. The rest of the response header is firmware-dependent.
    if reply[1] != command {
        return Err(Step::Unavailable);
    }
    Ok(&reply[DATA_START..DATA_START + length])
}

fn identify(io: &mut Transcript<'_>, report: u8) -> Next<Option<Keyboard>> {
    let fingerprint = read(io, report, READ_IDENTITY, 1, 6)?;
    Ok(find_keyboard(fingerprint).filter(|model| model.wire_report_id() == report))
}

pub fn supports(model: &str) -> bool {
    wired_keyboard(model).is_some()
}

pub fn probe(request: &Request) -> Next<Step> {
    let report = match request.model_id.as_str() {
        "legacy-keyboard-usb-06" => 6,
        "legacy-keyboard-usb-09" => 9,
        _ => return Err(Step::Unavailable),
    };
    let model = identify(&mut Transcript::new(request), report)?;
    Ok(Step::value(
        model.map_or_else(|| "unknown".into(), Keyboard::wired_id),
    ))
}

pub fn run(request: &Request) -> Next<Step> {
    let model = wired_keyboard(&request.model_id).ok_or(Step::Unavailable)?;
    let control = Control::from_id(&request.control_id)?;
    if !control.available_for(model, &request.operation) {
        return Err(Step::Unavailable);
    }

    let report = model.wire_report_id();
    let mut io = Transcript::new(request);
    let confirm_identity = identify(&mut io, report)?
        .filter(|identity| identity.wired_id() == request.model_id)
        .ok_or(Step::Unavailable)?;
    if matches!(control, Control::Connection) {
        return Ok(Step::value("在线"));
    }
    if matches!(control, Control::FixedPollingRate) {
        return Ok(Step::value(1000));
    }
    if matches!(control, Control::Battery) {
        let bytes = read(&mut io, report, READ_BATTERY, 0, 2)?;
        return match bytes[0] {
            level @ 0..=100 => Ok(Step::value(level)),
            _ => Err(Step::Unavailable),
        };
    }

    let mut profile = read(&mut io, report, READ_PERFORMANCE, 0, PERFORMANCE)?.to_vec();
    if let Some(reading) = apply_performance(control, request, &mut profile, confirm_identity)? {
        return Ok(reading);
    }
    // Feature SET completion acknowledges submission. The host confirms by reading again.
    io.send(
        Direction::SetFeature,
        frame(report, WRITE_PERFORMANCE, 0, PERFORMANCE, &profile),
    )?;
    Ok(Step::Submitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mijia_peripheral_sdk::Operation;

    fn request(model: &str, control: &str, operation: Operation) -> Request {
        Request {
            model_id: model.into(),
            control_id: control.into(),
            operation,
            value: None,
            hid_product_id: None,
            sequence_seed: 0,
            replies: Vec::new(),
        }
    }

    #[test]
    fn extracts_normal_and_extended_wire_identities() {
        for (report, probe_id, model, fingerprint) in [
            (
                6,
                "legacy-keyboard-usb-06",
                "k99-v2-usb",
                [3, 0, 0, 0, 1, 0xdf],
            ),
            (
                9,
                "legacy-keyboard-usb-09",
                "g98-pro-usb",
                [10, 0, 0, 0, 0, 3],
            ),
        ] {
            let mut input = request(probe_id, "identify", Operation::Read);
            assert!(
                matches!(probe(&input), Err(Step::Exchange { direction: Direction::SetFeature, id, length: 520, data })
                if id == report && data[..8] == [report, 0x82, 1, 0, 1, 0, 6, 0] && data[8..].iter().all(|byte| *byte == 0))
            );
            input.replies = vec![vec![], frame(report, 0x82, 1, 6, &fingerprint)];
            assert!(matches!(probe(&input), Ok(Step::Value { value, .. }) if value == model));

            let mut rate = request(model, "polling-rate-reading", Operation::Read);
            rate.replies.clone_from(&input.replies);
            if report == 9 {
                assert!(matches!(run(&rate), Ok(Step::Value { value, .. }) if value == 1000));
            } else {
                assert!(matches!(run(&rate), Err(Step::Unavailable)));
            }
            input.replies[1][8] = 0xff;
            assert!(matches!(probe(&input), Ok(Step::Value { value, .. }) if value == "unknown"));
        }
    }

    #[test]
    fn writes_only_the_requested_wire_performance_field_and_reads_it_back() {
        let fingerprint = [3, 0, 0, 0, 1, 0xdf];
        let mut profile = [0x77; PERFORMANCE];
        profile[1] = 3;
        let mut operation = request("k99-v2-usb", "polling-rate", Operation::Write);
        operation.value = Some(500.into());
        operation.replies = vec![
            vec![],
            frame(6, 0x82, 1, 6, &fingerprint),
            vec![],
            frame(6, 0x84, 0, PERFORMANCE, &profile),
        ];
        let Err(Step::Exchange {
            direction: Direction::SetFeature,
            data,
            ..
        }) = run(&operation)
        else {
            panic!("expected a Feature SET request");
        };
        assert_eq!(&data[..8], &[6, 4, 0, 0, 1, 0, 128, 0]);
        profile[1] = 2;
        assert_eq!(&data[8..8 + PERFORMANCE], &profile);
        assert!(data[8 + PERFORMANCE..].iter().all(|byte| *byte == 0));
        operation.replies.push(vec![]);
        assert!(matches!(run(&operation), Ok(Step::Submitted)));

        operation.replies.truncate(4);
        operation.replies[3] = frame(6, 0x84, 0, PERFORMANCE, &profile);
        operation.operation = Operation::Read;
        assert!(matches!(run(&operation), Ok(Step::Value { value, .. }) if value == 500));
        operation.replies[3][1] = 0x87;
        assert!(matches!(run(&operation), Err(Step::Unavailable)));

        operation.model_id = "k99-usb".into();
        operation.operation = Operation::Write;
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
    }
}
