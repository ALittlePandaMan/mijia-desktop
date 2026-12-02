use mijia_peripheral_sdk::{
    Direction, Next, Operation, Request, Step, Transcript, IDENTIFY_CONTROL,
};

const REPORT_ID: u8 = 3;
const LENGTH: usize = 64;
const MODEL_UUID: u64 = 9_895_604_650_004;
const UUID: &[u8] = &[0x50, 0, 2, 0x4f, 0x80];
const BASICS: &[u8] = &[0x50, 0, 2, 0x4f, 0x81];
const WIRELESS_ONLINE: &[u8] = &[0x50, 0, 1, 0x47];

const USB: &str = "g7-max-usb";
const RECEIVER: &str = "g7-max-24g";
const USB_PROBE: &str = "g7-max-usb-identify";
const RECEIVER_PROBE: &str = "g7-max-24g-identify";

pub fn supports(id: &str) -> bool {
    matches!(id, USB | RECEIVER | USB_PROBE | RECEIVER_PROBE)
}

// The driver's WebHID view sends the checksum before the remaining 62 payload
// bytes. Its Feature reply view includes the report ID at byte zero.
fn query<'a>(
    io: &mut Transcript<'a>,
    command: &[u8],
    stale: impl Fn(&[u8]) -> bool,
) -> Next<&'a [u8]> {
    let mut report = vec![0; LENGTH];
    report[0] = REPORT_ID;
    report[1] = command.iter().copied().fold(0, u8::wrapping_add);
    report[2..2 + command.len()].copy_from_slice(command);
    io.send(Direction::SetFeature, report)?;
    for _ in 0..=6 {
        let reply = io.receive(Direction::GetFeature, REPORT_ID, LENGTH)?;
        if reply[4] == command[2] && !stale(reply) {
            return Ok(reply);
        }
    }
    Err(Step::Unavailable)
}

fn uuid(reply: &[u8]) -> u64 {
    reply[8..14]
        .iter()
        .fold(0, |id, &byte| id << 8 | u64::from(byte))
}

pub fn run(request: &Request) -> Next<Step> {
    if request.operation != Operation::Read {
        return Err(Step::Unavailable);
    }
    let mut io = Transcript::new(request);
    let model = match (request.control_id.as_str(), request.model_id.as_str()) {
        (IDENTIFY_CONTROL, USB_PROBE) => USB,
        (IDENTIFY_CONTROL, RECEIVER_PROBE) => RECEIVER,
        ("connection" | "battery", model @ (USB | RECEIVER)) => model,
        _ => return Err(Step::Unavailable),
    };
    let identified = uuid(query(&mut io, UUID, |_| false)?) == MODEL_UUID;
    if request.control_id == IDENTIFY_CONTROL {
        return Ok(Step::value(if identified { model } else { "unknown" }));
    }
    if !identified {
        return Err(Step::Unavailable);
    }

    let online = if model == RECEIVER {
        match query(&mut io, WIRELESS_ONLINE, |_| false)?[6] {
            0 => false,
            1 => true,
            _ => return Err(Step::Unavailable),
        }
    } else {
        true
    };
    if request.control_id == "connection" {
        return Ok(Step::value(if online { "在线" } else { "离线" }));
    }
    if !online {
        return Err(Step::Unavailable);
    }

    // UUID and BASICS use the same echoed length. A delayed UUID reply
    // cannot provide a live battery reading.
    let reply = query(&mut io, BASICS, |reply| uuid(reply) == MODEL_UUID)?;
    let battery = reply[6] & 0x7f;
    (battery <= 100)
        .then(|| Step::value(battery))
        .ok_or(Step::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(echo: u8, value: u8) -> Vec<u8> {
        let mut frame = vec![0; LENGTH];
        frame[0] = REPORT_ID;
        frame[4] = echo;
        frame[6] = value;
        frame
    }

    fn identity_reply() -> Vec<u8> {
        let mut frame = reply(2, 0);
        frame[8..14].copy_from_slice(&MODEL_UUID.to_be_bytes()[2..]);
        frame
    }

    fn request(model: &str, control: &str, replies: Vec<Vec<u8>>) -> Request {
        Request {
            model_id: model.into(),
            control_id: control.into(),
            operation: Operation::Read,
            value: None,
            hid_product_id: None,
            sequence_seed: 0,
            replies,
        }
    }

    #[test]
    fn identifies_model_using_fixed_vendor_uuid_and_read_only_feature_rules() {
        for (probe, model) in [(USB_PROBE, USB), (RECEIVER_PROBE, RECEIVER)] {
            assert!(supports(probe) && supports(model));
            let mut request = request(probe, IDENTIFY_CONTROL, vec![]);
            assert!(
                matches!(run(&request), Err(Step::Exchange { direction: Direction::SetFeature, id: 3, length: 64, data })
                if data[..7] == [3, 0x21, 0x50, 0, 2, 0x4f, 0x80] && data[7..].iter().all(|&byte| byte == 0))
            );
            request.replies = vec![vec![], identity_reply()];
            assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == model));
            request.replies[1][13] ^= 1;
            assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == "unknown"));
            request.operation = Operation::Write;
            assert!(matches!(run(&request), Err(Step::Unavailable)));
        }
    }

    #[test]
    fn checks_online_and_waits_for_the_battery_reply_without_replaying() {
        let mut request = request(RECEIVER, "battery", vec![vec![], identity_reply()]);
        assert!(
            matches!(run(&request), Err(Step::Exchange { direction: Direction::SetFeature, data, .. })
            if data[..6] == [3, 0x98, 0x50, 0, 1, 0x47])
        );
        request.replies.extend([vec![], reply(1, 1)]);
        assert!(
            matches!(run(&request), Err(Step::Exchange { direction: Direction::SetFeature, data, .. })
            if data[..7] == [3, 0x22, 0x50, 0, 2, 0x4f, 0x81])
        );
        request.replies.extend([vec![], identity_reply()]);
        assert!(matches!(
            run(&request),
            Err(Step::Exchange {
                direction: Direction::GetFeature,
                ..
            })
        ));
        request.replies.push(reply(2, 0x80 | 46));
        assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == 46));
        request.replies[3][6] = 0;
        assert!(matches!(run(&request), Err(Step::Unavailable)));
        request.control_id = "connection".into();
        assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == "离线"));
    }
}
