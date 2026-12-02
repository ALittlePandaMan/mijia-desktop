use mijia_peripheral_sdk::{Direction, Next, Operation, Request, Step, Transcript};

const REPORT: u8 = 0x13;
const LENGTH: usize = 20;
const FRAGMENT: usize = 14;
const MAX_UNRELATED_REPORTS: usize = 8;
pub(super) const PERFORMANCE: usize = 128;
#[cfg(test)]
const IDENTITY: [u8; 6] = [3, 0, 0, 0, 2, 0x1c];
const RATES: [i32; 3] = [250, 500, 1000];
const RATE: usize = 1;
const LATENCY_SWITCH: usize = 3;
const LIGHT_TYPE: usize = 9;
#[cfg(test)]
const LIGHT_MODE: usize = 10;
const WIN_LOCK: usize = 15;
const SLEEP_TIME: usize = 24;
const OS_MODE: usize = 27;
const FIRST_BRIGHTNESS: usize = 58;
const REGULAR_MODES: [u8; 15] = [0, 1, 2, 3, 4, 5, 7, 8, 10, 11, 12, 13, 15, 16, 17];
const CUSTOM_MODE: u8 = 21;

#[derive(Clone, Copy)]
enum Layout {
    Standard,
    MacFirst,
    Extended,
}

#[derive(Clone, Copy)]
pub(super) struct Keyboard {
    id: &'static str,
    fingerprint: [u8; 6],
    layout: Layout,
}

// Identity and field layouts come from keyboardPwds and commandConfig in M HUB.
const KEYBOARDS: [Keyboard; 18] = [
    keyboard("g87-24g", 3, 0x021c, Layout::Standard),
    keyboard("g87-v2-24g", 10, 0x0034, Layout::Extended),
    keyboard("k99-24g", 3, 0x0077, Layout::MacFirst),
    keyboard("k99-v2-24g", 3, 0x01df, Layout::Standard),
    keyboard("g98-24g", 3, 0x0132, Layout::Standard),
    keyboard("g98-pro-24g", 10, 0x0003, Layout::Extended),
    keyboard("g98-v2-24g", 10, 0x0018, Layout::Extended),
    keyboard("ut98-24g", 10, 0x002b, Layout::Extended),
    keyboard("x75-24g", 3, 0x00d6, Layout::Standard),
    keyboard("x75-v2-24g", 3, 0x01c6, Layout::MacFirst),
    keyboard("g75-pro-24g", 3, 0x0115, Layout::Standard),
    keyboard("g75-v2-24g", 3, 0x0335, Layout::Standard),
    keyboard("z75-24g", 10, 0x0001, Layout::Extended),
    keyboard("z75s-24g", 10, 0x0009, Layout::Extended),
    keyboard("kx75-24g", 3, 0x01c7, Layout::Standard),
    keyboard("gx87-24g", 3, 0x0174, Layout::Standard),
    keyboard("gx87-v2-24g", 3, 0x01ed, Layout::Standard),
    keyboard("k87-24g", 3, 0x0135, Layout::MacFirst),
];

const fn keyboard(id: &'static str, family: u8, fingerprint: u16, layout: Layout) -> Keyboard {
    let [high, low] = fingerprint.to_be_bytes();
    Keyboard {
        id,
        fingerprint: [family, 0, 0, 0, high, low],
        layout,
    }
}

impl Layout {
    fn extended(self) -> bool {
        matches!(self, Self::Extended)
    }
    fn light_type(self) -> usize {
        if self.extended() {
            32
        } else {
            LIGHT_TYPE
        }
    }
    fn light_mode(self) -> usize {
        self.light_type() + 1
    }
    fn win_lock(self) -> usize {
        if self.extended() {
            11
        } else {
            WIN_LOCK
        }
    }
    fn sleep(self) -> usize {
        if self.extended() {
            9
        } else {
            SLEEP_TIME
        }
    }
    fn os_mode(self) -> usize {
        match self {
            Self::Standard => OS_MODE,
            Self::MacFirst => 0,
            Self::Extended => 4,
        }
    }
}

impl Keyboard {
    pub(super) fn wire_report_id(self) -> u8 {
        if self.layout.extended() {
            9
        } else {
            6
        }
    }

    pub(super) fn wired_id(self) -> String {
        format!("{}-usb", self.id.trim_end_matches("-24g"))
    }

    fn mac_code(self) -> u8 {
        if self.layout.extended()
            || matches!(self.id, "k99-24g" | "k99-v2-24g" | "x75-v2-24g" | "k87-24g")
        {
            1
        } else {
            2
        }
    }

    fn regular_mode(self, mode: u8) -> bool {
        match mode {
            6 => self.id == "g75-v2-24g",
            13 => !self.layout.extended(),
            14 => self.layout.extended(),
            _ => REGULAR_MODES.contains(&mode),
        }
    }

    fn custom_mode(self) -> u8 {
        if self.layout.extended() {
            19
        } else {
            CUSTOM_MODE
        }
    }

    fn speed_bounds(self) -> std::ops::RangeInclusive<u8> {
        if self.layout.extended() {
            0..=5
        } else {
            1..=4
        }
    }

    fn latency_offset(self) -> usize {
        if self.layout.extended() {
            2
        } else {
            LATENCY_SWITCH
        }
    }
}

pub fn supports(model: &str) -> bool {
    KEYBOARDS.iter().any(|keyboard| keyboard.id == model)
}

pub(super) fn find_keyboard(fingerprint: &[u8]) -> Option<Keyboard> {
    KEYBOARDS
        .iter()
        .copied()
        .find(|model| fingerprint.starts_with(&model.fingerprint))
}

pub(super) fn wired_keyboard(id: &str) -> Option<Keyboard> {
    let id = id.strip_suffix("-usb")?;
    KEYBOARDS
        .iter()
        .copied()
        .find(|model| model.id.strip_suffix("-24g") == Some(id))
}

fn identify(io: &mut Transcript) -> Next<Option<Keyboard>> {
    let fingerprint = read(io, 5, 2)?;
    Ok(find_keyboard(&fingerprint))
}

pub fn probe(request: &Request) -> Next<Step> {
    let model = identify(&mut Transcript::new(request))?;
    Ok(Step::value(model.map_or("unknown", |model| model.id)))
}

#[derive(Clone, Copy)]
pub(super) enum Control {
    PollingRate,
    FixedPollingRate,
    Brightness,
    Speed,
    MultiColor,
    Effect,
    Sleep,
    WinLock,
    OsMode,
    Battery,
    TopSpeed,
    Connection,
}

impl Control {
    pub(super) fn from_id(id: &str) -> Next<Self> {
        match id {
            "polling-rate" => Ok(Self::PollingRate),
            "polling-rate-reading" => Ok(Self::FixedPollingRate),
            "backlight-brightness" => Ok(Self::Brightness),
            "lighting-speed" => Ok(Self::Speed),
            "lighting-multicolor" => Ok(Self::MultiColor),
            "lighting-mode" => Ok(Self::Effect),
            "sleep-time" => Ok(Self::Sleep),
            "win-lock" => Ok(Self::WinLock),
            "os-mode" => Ok(Self::OsMode),
            "battery" => Ok(Self::Battery),
            "top-speed" => Ok(Self::TopSpeed),
            "connection" => Ok(Self::Connection),
            _ => Err(Step::Unavailable),
        }
    }

    pub(super) fn available_for(self, model: Keyboard, operation: &Operation) -> bool {
        match self {
            Self::PollingRate => !model.layout.extended(),
            Self::FixedPollingRate => model.layout.extended() && *operation == Operation::Read,
            Self::Battery | Self::Connection => *operation == Operation::Read,
            Self::MultiColor => model.id == "g87-24g",
            _ => true,
        }
    }
}

fn frame(command: u8, count: u8, sequence: u8, bytes: &[u8]) -> Vec<u8> {
    let mut result = vec![0; LENGTH];
    result[..5].copy_from_slice(&[REPORT, command, count, sequence, bytes.len() as u8]);
    result[5..5 + bytes.len()].copy_from_slice(bytes);
    result[LENGTH - 1] = result[..LENGTH - 1]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    result
}
fn receive<'a>(
    io: &mut Transcript<'a>,
    command: u8,
    sequence: u8,
    unrelated: &mut usize,
) -> Next<&'a [u8]> {
    loop {
        let reply = io.receive(Direction::Input, REPORT, LENGTH)?;
        if reply[1] == command && reply[3] == sequence {
            return Ok(reply);
        }
        *unrelated += 1;
        if *unrelated > MAX_UNRELATED_REPORTS {
            return Err(Step::Unavailable);
        }
    }
}

fn read(io: &mut Transcript, command: u8, max_fragments: usize) -> Next<Vec<u8>> {
    io.send(Direction::Output, frame(command, 1, 0, &[]))?;
    let mut bytes = Vec::new();
    let mut total = 0;
    let mut unrelated = 0;
    for sequence in 0..max_fragments {
        let reply = receive(io, command, sequence as u8, &mut unrelated)?;
        if sequence == 0 {
            total = usize::from(reply[2]);
        }
        if usize::from(reply[2]) != total || total == 0 || total > max_fragments {
            return Err(Step::Unavailable);
        }
        bytes.extend_from_slice(&reply[5..LENGTH - 1]);
        if sequence + 1 == total {
            return Ok(bytes);
        }
    }
    Err(Step::Unavailable)
}
fn effect(profile: &[u8], model: Keyboard) -> Next<u8> {
    match (
        profile[model.layout.light_type()],
        profile[model.layout.light_mode()],
    ) {
        (0, mode) if model.regular_mode(mode) => Ok(mode),
        (1, mode) if mode == model.custom_mode() => Ok(mode),
        _ => Err(Step::Unavailable),
    }
}

fn light_field(profile: &[u8], control: Control, model: Keyboard) -> Next<usize> {
    let mode = effect(profile, model)?;
    if mode == model.custom_mode() {
        return Err(Step::Unavailable);
    }
    let offset = match control {
        Control::Brightness if !matches!(mode, 0 | 15 | 17) => 0,
        Control::Speed if !matches!(mode, 0 | 1 | 15 | 17) => 1,
        Control::MultiColor if matches!(mode, 1 | 2 | 4 | 5 | 7 | 8 | 10 | 11 | 12 | 13) => 1,
        _ => return Err(Step::Unavailable),
    };
    // Effect slots 6 and 9 are reserved. The reserved pair after mode 15
    // keeps mode 16 at the same index as the earlier adjustable effects.
    let start = if model.layout.extended() {
        85
    } else {
        FIRST_BRIGHTNESS
    };
    Ok(start + 2 * (usize::from(mode) - 1) + offset)
}

fn current(control: Control, profile: &[u8], model: Keyboard) -> Next<Step> {
    let layout = model.layout;
    let value = match control {
        Control::PollingRate => {
            let index = usize::from(profile[RATE]).checked_sub(1);
            return index
                .and_then(|index| RATES.get(index))
                .map(|rate| Step::Value {
                    value: (*rate).into(),
                    options: Some(RATES.to_vec()),
                })
                .ok_or(Step::Unavailable);
        }
        Control::Brightness => {
            let raw = profile[light_field(profile, control, model)?];
            match (model.id, layout.extended(), raw) {
                ("g75-pro-24g", _, level @ 1..=9) => level,
                (_, true, 4) => 100,
                (_, true, level) if (5..=20).contains(&level) && level % 5 == 0 => level * 5,
                (_, false, level @ 1..=4) => level * 25,
                _ => return Err(Step::Unavailable),
            }
        }
        Control::Speed => {
            let level = profile[light_field(profile, control, model)?] >> 4;
            if !model.speed_bounds().contains(&level) {
                return Err(Step::Unavailable);
            }
            level
        }
        Control::MultiColor => {
            return match profile[light_field(profile, control, model)?] & 0x0f {
                mode @ (0 | 7) => Ok(Step::value(mode == 7)),
                _ => Err(Step::Unavailable),
            };
        }
        Control::Effect => effect(profile, model)?,
        Control::Sleep => match profile[layout.sleep()] {
            ticks @ 0..=40 => ticks,
            _ => return Err(Step::Unavailable),
        },
        Control::WinLock => {
            return match profile[layout.win_lock()] {
                value @ 0..=1 => Ok(Step::value(value == 1)),
                _ => Err(Step::Unavailable),
            };
        }
        Control::OsMode => match profile[layout.os_mode()] {
            0 => 0,
            code if code == model.mac_code() => 2,
            _ => return Err(Step::Unavailable),
        },
        Control::TopSpeed => {
            let latency = profile[model.latency_offset()];
            return Ok(Step::value(if model.id == "z75-24g" {
                latency != 3
            } else {
                latency == 0
            }));
        }
        Control::Battery | Control::Connection | Control::FixedPollingRate => {
            return Err(Step::Unavailable);
        }
    };
    Ok(Step::value(value))
}

fn update(control: Control, request: &Request, profile: &mut [u8], model: Keyboard) -> Next<()> {
    let layout = model.layout;
    let target = request.value.as_ref().ok_or(Step::Unavailable)?;
    if matches!(control, Control::WinLock) {
        if profile[layout.os_mode()] != 0 {
            return Err(Step::Unavailable);
        }
        profile[layout.win_lock()] = u8::from(target.as_bool().ok_or(Step::Unavailable)?);
        return Ok(());
    }
    if matches!(control, Control::TopSpeed | Control::MultiColor) {
        let enabled = target.as_bool().ok_or(Step::Unavailable)?;
        if matches!(control, Control::TopSpeed) {
            if model.id == "z75-24g" {
                let (latency, mode) = if enabled { (1, 3) } else { (3, 10) };
                profile[model.latency_offset()] = latency;
                profile[3] = mode;
            } else {
                profile[model.latency_offset()] = if enabled { 0 } else { 2 };
            }
        } else {
            let index = light_field(profile, control, model)?;
            profile[index] = (profile[index] & 0xf0) | if enabled { 7 } else { 0 };
        }
        return Ok(());
    }
    let target = target.as_i64().ok_or(Step::Unavailable)?;
    match control {
        Control::PollingRate => {
            let code = RATES
                .iter()
                .position(|rate| i64::from(*rate) == target)
                .ok_or(Step::Unavailable)?;
            profile[RATE] = code as u8 + 1;
        }
        Control::Brightness => {
            let index = light_field(profile, control, model)?;
            let level = if model.id == "g75-pro-24g" && (1..=9).contains(&target) {
                target
            } else if model.id != "g75-pro-24g" && (25..=100).contains(&target) && target % 25 == 0
            {
                target / if layout.extended() { 5 } else { 25 }
            } else {
                return Err(Step::Unavailable);
            };
            profile[index] = level as u8;
        }
        Control::Speed
            if u8::try_from(target).is_ok_and(|level| model.speed_bounds().contains(&level)) =>
        {
            let index = light_field(profile, control, model)?;
            // The factory serializer puts speed first, in the high nibble.
            profile[index] = (profile[index] & 0x0f) | ((target as u8) << 4);
        }
        Control::Effect => {
            let mode = u8::try_from(target).map_err(|_| Step::Unavailable)?;
            if !model.regular_mode(mode) {
                return Err(Step::Unavailable);
            }
            profile[layout.light_type()] = 0;
            profile[layout.light_mode()] = mode;
        }
        Control::Sleep if (0..=40).contains(&target) => profile[layout.sleep()] = target as u8,
        Control::OsMode if matches!(target, 0 | 2) => {
            profile[layout.os_mode()] = if target == 2 { model.mac_code() } else { 0 };
            if target == 2 {
                profile[layout.win_lock()] = 0;
            }
        }
        _ => return Err(Step::Unavailable),
    }
    Ok(())
}

fn write_profile(io: &mut Transcript, profile: &[u8]) -> Next<Step> {
    let chunks = profile.chunks(FRAGMENT);
    let total = chunks.len() as u8;
    let mut unrelated = 0;
    for (seq, bytes) in chunks.enumerate() {
        io.send(Direction::Output, frame(4, total, seq as u8, bytes))?;
        receive(io, 4, seq as u8, &mut unrelated)?;
    }
    Ok(Step::Submitted)
}

pub fn run(request: &Request) -> Next<Step> {
    let control = Control::from_id(&request.control_id)?;
    let mut io = Transcript::new(request);
    let model = identify(&mut io)?
        .filter(|model| model.id == request.model_id)
        .ok_or(Step::Unavailable)?;
    if !control.available_for(model, &request.operation) {
        return Err(Step::Unavailable);
    }
    if matches!(control, Control::Connection) {
        return Ok(Step::value("在线"));
    }
    if matches!(control, Control::FixedPollingRate) {
        return Ok(Step::value(1000));
    }
    if matches!(control, Control::Battery) {
        let bytes = read(&mut io, 0x4a, 1)?;
        return match bytes[0] {
            level @ 0..=100 => Ok(Step::value(level)),
            _ => Err(Step::Unavailable),
        };
    }
    let mut profile = read(&mut io, 0x44, PERFORMANCE.div_ceil(FRAGMENT))?;
    if profile.len() < PERFORMANCE {
        return Err(Step::Unavailable);
    }
    profile.truncate(PERFORMANCE);
    if let Some(reading) = apply_performance(control, request, &mut profile, model)? {
        return Ok(reading);
    }
    write_profile(&mut io, &profile)
}

pub(super) fn apply_performance(
    control: Control,
    request: &Request,
    profile: &mut [u8],
    model: Keyboard,
) -> Next<Option<Step>> {
    let reading = current(control, profile, model)?;
    if request.operation == Operation::Read {
        return Ok(Some(reading));
    }
    update(control, request, profile, model)?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> Request {
        Request {
            hid_product_id: None,
            sequence_seed: 0,
            model_id: "g87-24g".into(),
            control_id: "polling-rate".into(),
            operation: Operation::Write,
            value: Some(500.into()),
            replies: vec![vec![], frame(5, 1, 0, &IDENTITY)],
        }
    }

    fn profile_replies(profile: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
        std::iter::once(vec![]).chain(
            profile
                .chunks(FRAGMENT)
                .enumerate()
                .map(|(seq, bytes)| frame(0x44, 10, seq as u8, bytes)),
        )
    }

    #[test]
    fn identifies_legacy_keyboard_variants_and_round_trips_their_basic_settings() {
        for model in KEYBOARDS {
            let mut operation = request();
            operation.model_id = model.id.into();
            operation.control_id = "identify".into();
            operation.operation = Operation::Read;
            operation.replies[1] = frame(5, 1, 0, &model.fingerprint);
            assert!(
                matches!(probe(&operation), Ok(Step::Value { value, .. }) if value == model.id)
            );

            let (sleep, mac, win) = match model.id {
                "g87-v2-24g" | "g98-pro-24g" | "g98-v2-24g" | "ut98-24g" | "z75-24g"
                | "z75s-24g" => (9, 4, 11),
                "k99-24g" | "k87-24g" | "x75-v2-24g" => (24, 0, 15),
                _ => (24, 27, 15),
            };
            let mac_code = match model.id {
                "k99-24g" | "k99-v2-24g" | "x75-v2-24g" | "k87-24g" => 1,
                _ if sleep == 9 => 1,
                _ => 2,
            };
            let extended = sleep == 9;
            let (effect_type, effect, brightness, speed, latency) = if extended {
                (32, 33, 87, 88, 2)
            } else {
                (9, 10, 60, 61, 3)
            };
            let mut original = [0x37; PERFORMANCE];
            original[sleep] = 6;
            original[mac] = 0;
            original[win] = 0;
            original[effect_type] = 0;
            original[effect] = 2;
            original[brightness] = if extended { 15 } else { 3 };
            original[speed] = 0x37;
            original[latency] = 2;
            if !extended {
                original[1] = 3;
            }
            let mut changes = vec![
                ("sleep-time", Step::value(10), sleep, 10),
                ("os-mode", Step::value(2), mac, mac_code),
                ("win-lock", Step::value(true), win, 1),
                ("lighting-mode", Step::value(3), effect, 3),
                ("lighting-speed", Step::value(2), speed, 0x27),
            ];
            if !extended {
                changes.push(("polling-rate", Step::value(500), 1, 2));
            }
            if model.id != "z75-24g" {
                changes.push(("top-speed", Step::value(true), latency, 0));
            }
            let brightness_target = if model.id == "g75-pro-24g" { 8 } else { 50 };
            let raw_brightness = match (model.id, extended) {
                ("g75-pro-24g", _) => 8,
                (_, true) => 10,
                _ => 2,
            };
            changes.push((
                "backlight-brightness",
                Step::value(brightness_target),
                brightness,
                raw_brightness,
            ));
            for (control, target, offset, raw) in changes {
                let Step::Value { value: target, .. } = target else {
                    unreachable!()
                };
                operation.replies.truncate(2);
                operation.replies.extend(profile_replies(&original));
                operation.control_id = control.into();
                operation.operation = Operation::Write;
                operation.value = Some(target.clone());
                let mut updated = original;
                updated[offset] = raw;
                for (seq, bytes) in updated.chunks(FRAGMENT).enumerate() {
                    let packet = frame(4, 10, seq as u8, bytes);
                    assert!(
                        matches!(run(&operation), Err(Step::Exchange { data, .. }) if data == packet)
                    );
                    operation
                        .replies
                        .extend([vec![], frame(4, 10, seq as u8, &[])]);
                }
                assert!(matches!(run(&operation), Ok(Step::Submitted)));
                operation.replies.truncate(2);
                operation.replies.extend(profile_replies(&updated));
                operation.operation = Operation::Read;
                operation.value = None;
                assert!(
                    matches!(run(&operation), Ok(Step::Value { value, .. }) if value == target)
                );
            }
            operation.replies[1] = frame(5, 1, 0, &[1, 2, 3, 4, 5, 6]);
            assert!(
                matches!(probe(&operation), Ok(Step::Value { value, .. }) if value == "unknown")
            );
            assert!(matches!(run(&operation), Err(Step::Unavailable)));
        }
    }
    #[test]
    fn connection_requires_matching_model_without_reading_performance() {
        let mut operation = request();
        operation.control_id = "connection".into();
        operation.operation = Operation::Read;
        assert!(matches!(run(&operation), Ok(Step::Value { value, .. }) if value=="在线"));
        operation.replies[1][10] ^= 1;
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
    }
    #[test]
    fn skips_unsolicited_reports_and_bounds_the_wait() {
        let mut operation = request();
        operation.operation = Operation::Read;
        operation.replies.insert(1, frame(0x0a, 1, 0, &[]));
        operation.replies.insert(2, frame(5, 2, 1, &[]));
        operation.replies.push(vec![]);
        operation.replies.push(frame(0x0a, 1, 0, &[]));
        let mut baseline = [0; PERFORMANCE];
        baseline[1] = 3;
        operation.replies.extend(
            baseline
                .chunks(FRAGMENT)
                .enumerate()
                .map(|(sequence, bytes)| frame(0x44, 10, sequence as u8, bytes)),
        );
        assert!(
            matches!(run(&operation), Ok(Step::Value { value, .. }) if value.as_i64() == Some(1000))
        );
        operation.replies.splice(
            1..1,
            (0..MAX_UNRELATED_REPORTS).map(|_| frame(0x0a, 1, 0, &[])),
        );
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
    }

    #[test]
    fn rejects_aliasing_receiver_and_preserves_performance_fields() {
        let mut operation = request();
        operation.replies[1][10] ^= 1;
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
        let mut operation = request();
        let mut baseline = [0x45; PERFORMANCE];
        baseline[1] = 3;
        operation.replies.push(vec![]);
        operation.replies.extend(
            baseline
                .chunks(FRAGMENT)
                .enumerate()
                .map(|(seq, bytes)| frame(0x44, 10, seq as u8, bytes)),
        );
        baseline[1] = 2;
        for (seq, bytes) in baseline.chunks(FRAGMENT).enumerate() {
            assert!(
                matches!(run(&operation), Err(Step::Exchange { data, .. }) if data == frame(4, 10, seq as u8, bytes))
            );
            operation.replies.push(vec![]);
            if seq == 0 {
                operation.replies.push(frame(0x0a, 1, 0, &[]));
            } else if seq == 1 {
                operation.replies.push(frame(4, 10, 0, &[]));
            }
            operation.replies.push(frame(4, 10, seq as u8, &[]));
        }
        assert!(matches!(run(&operation), Ok(Step::Submitted)));
    }

    #[test]
    fn lighting_updates_are_scoped_to_the_selected_effect() {
        let mut profile = [0; PERFORMANCE];
        profile[LIGHT_MODE] = 2;
        profile[60..64].copy_from_slice(&[3, 0x27, 4, 0x10]);
        let mut operation = request();
        assert!(
            matches!(current(Control::Brightness,&profile, KEYBOARDS[0]), Ok(Step::Value{value,..}) if value==75)
        );
        operation.value = Some(4.into());
        update(Control::Speed, &operation, &mut profile, KEYBOARDS[0]).unwrap();
        assert_eq!(&profile[60..64], &[3, 0x47, 4, 0x10]);
        operation.value = Some(3.into());
        update(Control::Effect, &operation, &mut profile, KEYBOARDS[0]).unwrap();
        assert!(
            matches!(current(Control::Speed,&profile, KEYBOARDS[0]), Ok(Step::Value{value,..}) if value==1)
        );
        operation.value = Some(CUSTOM_MODE.into());
        assert!(update(Control::Effect, &operation, &mut profile, KEYBOARDS[0]).is_err());
        assert_eq!(profile[LIGHT_MODE], 3);
    }

    #[test]
    fn mac_mode_clears_and_guards_win_lock_and_sleep_accepts_zero() {
        let mut profile = [0; PERFORMANCE];
        profile[WIN_LOCK] = 1;
        let mut operation = request();
        operation.value = Some(2.into());
        update(Control::OsMode, &operation, &mut profile, KEYBOARDS[0]).unwrap();
        assert_eq!(profile[WIN_LOCK], 0);
        operation.value = Some(true.into());
        assert!(update(Control::WinLock, &operation, &mut profile, KEYBOARDS[0]).is_err());
        profile[SLEEP_TIME] = 2;
        operation.value = Some(0.into());
        update(Control::Sleep, &operation, &mut profile, KEYBOARDS[0]).unwrap();
        assert_eq!(profile[SLEEP_TIME], 0);
    }

    #[test]
    fn top_speed_uses_factory_latency_codes_without_changing_the_report_rate() {
        let mut profile = [0; PERFORMANCE];
        profile[RATE] = 3;
        profile[LATENCY_SWITCH] = 2;
        let mut operation = request();
        operation.value = Some(true.into());
        assert!(
            matches!(current(Control::TopSpeed, &profile, KEYBOARDS[0]), Ok(Step::Value { value, .. }) if value == false)
        );
        update(Control::TopSpeed, &operation, &mut profile, KEYBOARDS[0]).unwrap();
        assert_eq!(&profile[..5], &[0, 3, 0, 0, 0]);
        assert!(
            matches!(current(Control::TopSpeed, &profile, KEYBOARDS[0]), Ok(Step::Value { value, .. }) if value == true)
        );
        operation.value = Some(false.into());
        update(Control::TopSpeed, &operation, &mut profile, KEYBOARDS[0]).unwrap();
        assert_eq!(&profile[..5], &[0, 3, 0, 2, 0]);

        let z75 = KEYBOARDS
            .iter()
            .copied()
            .find(|model| model.id == "z75-24g")
            .unwrap();
        profile[..5].copy_from_slice(&[7, 8, 3, 10, 0]);
        for (target, bytes) in [(true, [7, 8, 1, 3, 0]), (false, [7, 8, 3, 10, 0])] {
            operation.value = Some(target.into());
            update(Control::TopSpeed, &operation, &mut profile, z75).unwrap();
            assert_eq!(profile[..5], bytes);
            assert!(
                matches!(current(Control::TopSpeed, &profile, z75), Ok(Step::Value { value, .. }) if value == target)
            );
        }
    }

    #[test]
    fn fixed_rate_requires_the_extended_fingerprint() {
        for keyboard in KEYBOARDS {
            let mut operation = request();
            operation.model_id = keyboard.id.into();
            operation.control_id = "polling-rate-reading".into();
            operation.operation = Operation::Read;
            operation.replies = vec![vec![], frame(5, 1, 0, &keyboard.fingerprint)];
            if keyboard.layout.extended() {
                assert!(matches!(run(&operation), Ok(Step::Value { value, .. }) if value == 1000));
            } else {
                assert!(matches!(run(&operation), Err(Step::Unavailable)));
            }
            operation.operation = Operation::Write;
            assert!(matches!(run(&operation), Err(Step::Unavailable)));
        }
    }

    #[test]
    fn multicolor_changes_only_the_low_nibble_and_rejects_fixed_color_effects() {
        let mut profile = [0; PERFORMANCE];
        profile[LIGHT_MODE] = 1;
        profile[58..62].copy_from_slice(&[3, 0x40, 2, 0x30]);
        let mut operation = request();
        operation.value = Some(true.into());
        update(Control::MultiColor, &operation, &mut profile, KEYBOARDS[0]).unwrap();
        assert_eq!(&profile[58..62], &[3, 0x47, 2, 0x30]);
        assert!(
            matches!(current(Control::MultiColor, &profile, KEYBOARDS[0]), Ok(Step::Value { value, .. }) if value == true)
        );
        assert!(current(Control::Speed, &profile, KEYBOARDS[0]).is_err());
        profile[LIGHT_MODE] = 3;
        assert!(current(Control::MultiColor, &profile, KEYBOARDS[0]).is_err());
        assert!(update(Control::MultiColor, &operation, &mut profile, KEYBOARDS[0]).is_err());
    }

    #[test]
    fn battery_query_requires_model_and_a_real_percentage() {
        let mut operation = request();
        operation.control_id = "battery".into();
        operation.operation = Operation::Read;
        operation.replies.extend([vec![], frame(0x4a, 1, 0, &[0])]);
        assert!(matches!(run(&operation),Ok(Step::Value{value,..}) if value==0));
        operation.replies[3] = frame(0x4a, 1, 0, &[101]);
        assert!(matches!(run(&operation), Err(Step::Unavailable)));
    }
}
