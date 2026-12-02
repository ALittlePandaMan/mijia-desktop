use super::cz_keyboard::{adjustable_speed, rate_code, rate_from_code, Family, STANDARD_RATES};
use mijia_peripheral_sdk::{Direction, Next, Operation, Request, Step, Transcript};

const REPORT_LENGTH: usize = 32;
const DEVICE_INFO: u16 = 0x0900;
const BATTERY: u16 = 0x0904;
const GET_PROFILE: u16 = 0x0205;
const SET_PROFILE: u16 = 0x030b;
const GET_LIGHT: u16 = 0x0200;
const SET_LIGHT: u16 = 0x0303;

const MODELS: &[(u16, [&str; 2])] = &[
    (0x2023, ["k87-v3-usb", "k87-v3-24g"]),
    (0x2025, ["g98-v3-usb", "g98-v3-24g"]),
    (0x2029, ["g87-v3-usb", "g87-v3-24g"]),
];

pub fn supports(model: &str) -> bool {
    MODELS.iter().any(|(_, ids)| ids.contains(&model))
}

struct Channel<'a> {
    io: Transcript<'a>,
    sequence: u8,
}

impl<'a> Channel<'a> {
    fn exchange(&mut self, command: u16, payload: &[u8]) -> Next<&'a [u8]> {
        let sequence = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        let [low, high] = command.to_le_bytes();
        let flags = if command == DEVICE_INFO { 1 } else { 3 };
        let mut frame = vec![0; REPORT_LENGTH];
        frame[..8].copy_from_slice(&[77, 1, flags, payload.len() as u8, low, high, 0, sequence]);
        let end = 8 + payload.len();
        frame[8..end].copy_from_slice(payload);
        frame[end] = xor(&frame[2..end]);
        self.io.send(Direction::Output, frame)?;
        for _ in 0..=4 {
            let reply = self.io.receive(Direction::Input, 77, REPORT_LENGTH)?;
            if reply[4..8] != [low, high, 0, sequence] {
                continue;
            }
            let end = 8 + usize::from(reply[3]);
            if end >= reply.len() || reply[1..3] != [1, flags] || xor(&reply[2..=end]) != 0 {
                return Err(Step::Unavailable);
            }
            return Ok(&reply[8..end]);
        }
        Err(Step::Unavailable)
    }

    fn submit(&mut self, command: u16, payload: &[u8]) -> Next<Step> {
        if self.exchange(command, payload)?.first() == Some(&0) {
            Ok(Step::Submitted)
        } else {
            Err(Step::Unavailable)
        }
    }
}

fn xor(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum ^ byte)
}

fn channel(request: &Request) -> Channel<'_> {
    Channel {
        io: Transcript::new(request),
        sequence: request.sequence_seed,
    }
}

fn identity(info: &[u8]) -> Option<&'static str> {
    if info.len() < 16 || info[..2] != [0x37, 0x38] {
        return None;
    }
    let pid = u16::from_le_bytes([info[2], info[3]]);
    let transport = usize::from(info[10].checked_sub(1)?);
    MODELS
        .iter()
        .find(|(id, _)| *id == pid)?
        .1
        .get(transport)
        .copied()
}

pub fn probe(request: &Request) -> Next<Step> {
    let info = channel(request).exchange(DEVICE_INFO, &[])?;
    if info == [0xff] {
        return Err(Step::Unavailable);
    }
    Ok(Step::value(identity(info).unwrap_or("unknown")))
}

pub fn run(request: &Request) -> Next<Step> {
    let mut io = channel(request);
    let info = io.exchange(DEVICE_INFO, &[])?;
    let control = request.control_id.as_str();
    if control == "connection" && request.operation == Operation::Read {
        return if identity(info) == Some(request.model_id.as_str()) {
            Ok(Step::value("在线"))
        } else if info == [0xff] || info.get(10) == Some(&0) {
            Ok(Step::value("离线"))
        } else {
            Err(Step::Unavailable)
        };
    }
    if identity(info) != Some(request.model_id.as_str()) {
        return Err(Step::Unavailable);
    }
    if control == "battery" && request.operation == Operation::Read {
        let value = io
            .exchange(BATTERY, &[])?
            .get(1)
            .copied()
            .ok_or(Step::Unavailable)?;
        return (value <= 100)
            .then(|| Step::value(value))
            .ok_or(Step::Unavailable);
    }

    let index = info[14] & 3;
    let count = (info[14] >> 2) & 7;
    if !(1..=4).contains(&count) || index >= count {
        return Err(Step::Unavailable);
    }
    let profile_id = (info[15] >> (2 * index)) & 3;
    let reply = io.exchange(GET_PROFILE, &[profile_id])?;
    let mut profile: [u8; 11] = reply.try_into().map_err(|_| Step::Unavailable)?;
    if profile[0] != profile_id {
        return Err(Step::Unavailable);
    }
    let write = request.operation == Operation::Write;
    let value = request.value.as_ref();
    let number = value
        .and_then(|target| target.as_u64())
        .and_then(|target| u8::try_from(target).ok());
    let rate_scope = || format!("profile-{profile_id}");
    let mac = profile[3] == 1;
    let lit = profile[9] & 0x10 != 0;
    match (control, write) {
        ("polling-rate", false) => {
            return Ok(Step::Value {
                value: rate_from_code(profile[10], &STANDARD_RATES)?.into(),
                options: Some(STANDARD_RATES.to_vec()),
            }
            .in_scope(rate_scope()));
        }
        ("polling-rate", true) => {
            rate_from_code(profile[10], &STANDARD_RATES)?;
            profile[10] = rate_code(value.and_then(|target| target.as_i64()), &STANDARD_RATES)?;
        }
        ("os-mode", false) if profile[3] <= 1 => return Ok(Step::value(if mac { 2 } else { 0 })),
        ("os-mode", true) => {
            profile[3] = match number {
                Some(0) => 0,
                Some(2) => 1,
                _ => return Err(Step::Unavailable),
            };
            if profile[3] == 1 {
                profile[8] = 0;
            }
        }
        ("win-lock", false) if profile[8] <= 1 => return Ok(Step::value(!mac && profile[8] == 1)),
        ("win-lock", true) if !mac => {
            profile[8] = u8::from(
                value
                    .and_then(|target| target.as_bool())
                    .ok_or(Step::Unavailable)?,
            )
        }
        ("sleep-time", false) if profile[2] <= 120 => {
            return Ok(Step::value(if profile[1] & 2 != 0 {
                0
            } else {
                profile[2]
            }));
        }
        ("sleep-time", true) => match number {
            Some(0) => profile[1] |= 2,
            Some(time @ 2..=120) if time % 2 == 0 => {
                profile[1] &= !2;
                profile[2] = time;
            }
            _ => return Err(Step::Unavailable),
        },
        ("lighting-mode", false) => {
            return Ok(Step::value(if lit {
                Family::Qhw.from_wire(profile[4])?
            } else {
                0
            }));
        }
        ("lighting-mode", true) => {
            let mode = number.ok_or(Step::Unavailable)?;
            if mode == 0 {
                profile[9] &= !0x10;
            } else {
                profile[4] = Family::Qhw.to_wire(mode)?;
                profile[9] |= 0x10;
            }
        }
        ("backlight-brightness" | "lighting-speed", _) if lit => {
            let mode = Family::Qhw.from_wire(profile[4])?;
            let brightness = control == "backlight-brightness";
            let field = if brightness { 1 } else { 2 };
            let range = if brightness { 0..=100 } else { 0..=4 };
            if !brightness && !adjustable_speed(mode) {
                return Err(Step::Unavailable);
            }
            let band = 32 | profile_id;
            let mut light: [u8; 8] = io
                .exchange(GET_LIGHT, &[band, profile[4], 1])?
                .try_into()
                .map_err(|_| Step::Unavailable)?;
            if !write {
                let value = light[field];
                if !range.contains(&value) {
                    return Err(Step::Unavailable);
                }
                return Ok(Step::value(if brightness { value } else { 5 - value }));
            }
            light[field] = match (brightness, number) {
                (true, Some(value @ 0..=100)) => value,
                (false, Some(value @ 1..=5)) => 5 - value,
                _ => return Err(Step::Unavailable),
            };
            let mut payload = [0; 10];
            payload[..2].copy_from_slice(&[band, profile[4]]);
            payload[2..].copy_from_slice(&light);
            return io.submit(SET_LIGHT, &payload);
        }
        _ => return Err(Step::Unavailable),
    }
    let submitted = io.submit(SET_PROFILE, &profile)?;
    Ok(if control == "polling-rate" {
        submitted.in_scope(rate_scope())
    } else {
        submitted
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(command: u16, sequence: u8, payload: &[u8]) -> Vec<u8> {
        let [low, high] = command.to_le_bytes();
        let mut data = vec![0; REPORT_LENGTH];
        data[..8].copy_from_slice(&[
            77,
            1,
            if command == DEVICE_INFO { 1 } else { 3 },
            payload.len() as u8,
            low,
            high,
            0,
            sequence,
        ]);
        data[8..8 + payload.len()].copy_from_slice(payload);
        data[8 + payload.len()] = xor(&data[2..8 + payload.len()]);
        data
    }

    #[test]
    fn matches_each_transport_and_rejects_stale_and_failed_writes() {
        for (pid, bindings) in MODELS {
            for (transport, model) in bindings.iter().enumerate() {
                let [low, high] = pid.to_le_bytes();
                let mut info = [0; 20];
                info[..4].copy_from_slice(&[0x37, 0x38, low, high]);
                info[10] = transport as u8 + 1;
                info[14] = 4;
                info[15] = 0xe4;
                let initial = [0, 4, 10, 0, 5, 17, 19, 2, 0, 0x70, 4];
                let identify = Request {
                    model_id: "qhw-keyboard-receiver".into(),
                    control_id: "identify".into(),
                    operation: Operation::Read,
                    value: None,
                    hid_product_id: None,
                    sequence_seed: 201,
                    replies: vec![vec![], frame(DEVICE_INFO, 201, &info)],
                };
                assert!(
                    matches!(probe(&identify), Ok(Step::Value { value, .. }) if value == *model)
                );
                let mut request = Request {
                    model_id: (*model).into(),
                    control_id: "win-lock".into(),
                    operation: Operation::Read,
                    value: None,
                    hid_product_id: None,
                    sequence_seed: 201,
                    replies: vec![
                        vec![],
                        frame(DEVICE_INFO, 201, &info),
                        vec![],
                        frame(GET_PROFILE, 202, &initial),
                    ],
                };
                assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == false));
                request.operation = Operation::Write;
                request.value = Some(true.into());
                let mut adjusted = initial;
                adjusted[8] = 1;
                assert!(matches!(run(&request), Err(Step::Exchange { data, .. })
                    if data == frame(SET_PROFILE, 203, &adjusted)));
                request
                    .replies
                    .extend([vec![], frame(SET_PROFILE, 203, &[1])]);
                assert!(matches!(run(&request), Err(Step::Unavailable)));
                request.replies.truncate(5);
                request
                    .replies
                    .extend([frame(SET_PROFILE, 204, &[0]), frame(SET_PROFILE, 203, &[0])]);
                assert!(matches!(run(&request), Ok(Step::Submitted)));
                request.replies.truncate(3);
                request.replies.push(frame(GET_PROFILE, 202, &adjusted));
                request.operation = Operation::Read;
                assert!(matches!(run(&request), Ok(Step::Value { value, .. }) if value == true));
                request.operation = Operation::Write;
                request.value = Some(false.into());
                assert!(matches!(run(&request), Err(Step::Exchange { data, .. })
                    if data == frame(SET_PROFILE, 203, &initial)));
            }
        }
    }
}
