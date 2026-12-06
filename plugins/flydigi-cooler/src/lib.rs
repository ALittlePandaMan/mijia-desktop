use mijia_peripheral_sdk::{
    export_adapter, export_tick, ConfiguredRequest, Next, Operation, Step, TickRequest, TickTarget,
    Transcript,
};

mod lights;
mod thermal;

fn frame(command: u8, data: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x5a, 0xa5, command, data.len() as u8 + 2];
    frame.extend_from_slice(data);
    frame.push(frame[2..].iter().copied().fold(0u8, u8::wrapping_add));
    frame
}

fn device_variant(input: &mut Transcript<'_>) -> Next<&'static str> {
    input.gatt("variant-query", frame(0x09, &[]), false)?;
    let reply = input.gatt("variant-reply", vec![], true)?;
    match payload(reply, 0x09) {
        Some([0xff, ..]) => Ok("标准版"),
        Some([0x02, ..]) => Ok("EVA"),
        _ => Err(Step::Unavailable),
    }
}

fn pulse<'a>(input: &mut Transcript<'a>) -> Next<&'a [u8]> {
    payload(input.gatt("pulse", vec![], false)?, 0xef)
        .and_then(|bytes| bytes.get(..7))
        .ok_or(Step::Unavailable)
}

// Heartbeat byte 0 contains the input supply class in bits 5–6.
fn supply_cap(data: &[u8]) -> Option<u16> {
    match (data[0] >> 5) & 3 {
        1 => Some(2700),
        2 => Some(3300),
        3 => Some(4000),
        _ => None,
    }
}

const GEARS: [[u16; 3]; 4] = [
    [1300, 1700, 1900],
    [2100, 2400, 2700],
    [2800, 3000, 3300],
    [3500, 3700, 4000],
];

fn exit_smart(io: &mut Transcript<'_>, live: &[u8]) -> Next<()> {
    if smart(live) {
        let stopped = exchange(io, "smart-stop", 0x24, &[])?;
        if stopped.first().is_none_or(|status| *status == 3) {
            return Err(Step::Unavailable);
        }
    }
    Ok(())
}

fn gear(data: &[u8]) -> u8 {
    ((data[0] >> 1) & 3) + 1
}
fn smart(data: &[u8]) -> bool {
    data[1] & 1 != 0
}
fn running(data: &[u8]) -> bool {
    data[0] & 1 == 0
}

fn exchange<'a>(io: &mut Transcript<'a>, id: &str, code: u8, data: &[u8]) -> Next<&'a [u8]> {
    io.gatt(&format!("{id}-send"), frame(code, data), false)?;
    let reply = io.gatt(&format!("{id}-reply"), vec![], true)?;
    payload(reply, code).ok_or(Step::Unavailable)
}

fn ack(io: &mut Transcript<'_>, id: &str, code: u8, data: &[u8]) -> Next<()> {
    if exchange(io, id, code, data)?
        .first()
        .is_some_and(|status| *status != 0)
    {
        Ok(())
    } else {
        Err(Step::Unavailable)
    }
}

fn actual(data: &[u8]) -> u16 {
    u16::from_le_bytes([data[3], data[4]])
}

fn target(data: &[u8]) -> u16 {
    u16::from_le_bytes([data[5], data[6]])
}

fn payload(frame: &[u8], command: u8) -> Option<&[u8]> {
    let &[0x5a, 0xa5, reply, length, ..] = frame else {
        return None;
    };
    let checksum_index = usize::from(length) + 2;
    if reply != command || checksum_index < 4 || frame.len() != checksum_index + 1 {
        return None;
    }
    let checksum = frame[2..checksum_index]
        .iter()
        .copied()
        .fold(0u8, u8::wrapping_add);
    (frame[checksum_index] == checksum).then(|| &frame[4..checksum_index])
}

fn run(config: &ConfiguredRequest) -> Next<Step> {
    let request = &config.request;
    if !matches!(request.model_id.as_str(), "bs1" | "bs2-pro") {
        return Ok(Step::Unavailable);
    }
    let id = request.control_id.as_str();
    let mut io = Transcript::new(request);
    if request.operation == Operation::Write {
        if request.model_id != "bs2-pro" || device_variant(&mut io)? != "标准版" {
            return Ok(Step::Unavailable);
        }
        if id == "rgb-apply" {
            if !matches!(exchange(&mut io, "rgb-status", 0x45, &[])?.first(), Some(1)) {
                return Ok(Step::Unavailable);
            }
            return lights::apply(&mut io, &config.configuration);
        }
        let value = request.value.as_ref().ok_or(Step::Unavailable)?;
        if id == "smart-light-level" {
            let level = value
                .as_u64()
                .filter(|level| *level <= 4)
                .ok_or(Step::Unavailable)? as u8;
            if !matches!(exchange(&mut io, "rgb-status", 0x45, &[])?.first(), Some(1)) {
                return Ok(Step::Unavailable);
            }
            if level != 0 && !smart(pulse(&mut io)?) {
                return Ok(Step::Unavailable);
            }
            ack(&mut io, "smart-light", 0x44, &[level])?;
            return Ok(Step::Submitted);
        }
        if id == "rgb-enabled" {
            let enabled = value.as_bool().ok_or(Step::Unavailable)?;
            // A zero reply can mean the light is now off. The separate status read confirms it.
            exchange(&mut io, "rgb-toggle", 0x46, &[u8::from(enabled)])?;
            return Ok(Step::Submitted);
        }
        let live = pulse(&mut io)?;
        match id {
            "fan-target" => {
                if !running(live) || actual(live) == 0 {
                    return Ok(Step::Unavailable);
                }
                let cap = supply_cap(live).ok_or(Step::Unavailable)?;
                let rpm = value
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .filter(|rpm| (1300..=cap).contains(rpm))
                    .ok_or(Step::Unavailable)?;
                if !smart(live) {
                    if !matches!(exchange(&mut io, "smart-start", 0x23, &[])?, [1 | 3, ..]) {
                        return Ok(Step::Unavailable);
                    }
                }
                ack(&mut io, "fan", 0x21, &rpm.to_le_bytes())?;
                return Ok(Step::Submitted);
            }
            "cooling-mode" => match value.as_u64() {
                Some(0) => exit_smart(&mut io, live)?,
                Some(1) if running(live) && actual(live) > 0 && supply_cap(live).is_some() => {
                    if !smart(live) && !matches!(exchange(&mut io, "smart-start", 0x23, &[])?, [1 | 3, ..]) {
                        return Ok(Step::Unavailable);
                    }
                }
                _ => return Ok(Step::Unavailable),
            },
            "manual-gear" => {
                let level = value
                    .as_u64()
                    .filter(|level| (1..=4).contains(level))
                    .ok_or(Step::Unavailable)? as u8;
                let cap = supply_cap(live).ok_or(Step::Unavailable)?;
                if level
                    > if cap == 2700 {
                        2
                    } else if cap == 3300 {
                        3
                    } else {
                        4
                    }
                {
                    return Ok(Step::Unavailable);
                }
                exit_smart(&mut io, live)?;
                ack(&mut io, "gear", 0x08, &[level])?;
                return Ok(Step::Submitted);
            }
            "gear-speed" => {
                let cap = supply_cap(live).ok_or(Step::Unavailable)?;
                let level = gear(live);
                let rpm = value
                    .as_u64()
                    .and_then(|rpm| u16::try_from(rpm).ok())
                    .filter(|rpm| *rpm <= cap && GEARS[usize::from(level - 1)].contains(rpm))
                    .ok_or(Step::Unavailable)?;
                exit_smart(&mut io, live)?;
                let [low, high] = rpm.to_le_bytes();
                ack(&mut io, "gear-speed", 0x26, &[level - 1, low, high])?;
                return Ok(Step::Submitted);
            }
            "auto-start" => {
                let active = value.as_bool().ok_or(Step::Unavailable)?;
                ack(&mut io, "auto-start", 0x0c, &[if active { 1 } else { 2 }])?;
                return Ok(Step::Submitted);
            }
            "smart-stop-mode" => {
                let mode = value
                    .as_u64()
                    .filter(|mode| *mode <= 2)
                    .ok_or(Step::Unavailable)? as u8;
                ack(&mut io, "smart-stop-mode", 0x0d, &[mode])?;
                return Ok(Step::Submitted);
            }
            "gear-light" => {
                let active = value.as_bool().ok_or(Step::Unavailable)?;
                ack(&mut io, "gear-light", 0x48, &[u8::from(active)])?;
                return Ok(Step::Submitted);
            }
            _ => return Ok(Step::Unavailable),
        }
    }
    if id == "supply-voltage" && request.model_id == "bs2-pro" {
        return Ok(match exchange(&mut io, "supply", 0x07, &[])?.first() {
            Some(1) => Step::value(5), Some(2) => Step::value(9), Some(3) => Step::value(20),
            _ => Step::Unavailable,
        });
    }
    if id == "variant" && request.model_id == "bs2-pro" {
        return Ok(Step::value(device_variant(&mut io)?));
    }
    if id == "rgb-enabled" {
        if device_variant(&mut io)? != "标准版" {
            return Ok(Step::Unavailable);
        }
        let reply = exchange(&mut io, "rgb-status", 0x45, &[])?;
        return Ok(match reply.first() {
            Some(0) => Step::value(false),
            Some(1) => Step::value(true),
            _ => Step::Unavailable,
        });
    }

    let live = pulse(&mut io)?;
    Ok(match id {
        "connection" => Step::value(true),
        "actual-rpm" => Step::value(actual(live)),
        "cooling-mode" => Step::value(u8::from(smart(live))),
        "cooling-smart" => Step::value(smart(live)),
        "target-rpm" => Step::value(target(live)),
        "fan-target" if (1300..=4000).contains(&target(live)) && target(live) % 50 == 0 => {
            Step::value(target(live))
        }
        "supply-cap" => Step::value(supply_cap(live).ok_or(Step::Unavailable)?),
        "auto-start" => Step::value(live[1] & 2 != 0),
        "smart-stop-mode" if ((live[1] >> 2) & 3) <= 2 => Step::value((live[1] >> 2) & 3),
        "gear-light" => Step::value(live[2] & 1 != 0),
        "gear-speed" if GEARS.iter().flatten().any(|speed| *speed == target(live)) => {
            let cap = supply_cap(live).ok_or(Step::Unavailable)?;
            let options = GEARS[usize::from(gear(live) - 1)]
                .into_iter()
                .filter(|rpm| *rpm <= cap)
                .map(i32::from)
                .collect();
            Step::Value {
                value: target(live).into(),
                options: Some(options),
            }
        }
        "manual-gear" => {
            let cap = supply_cap(live).ok_or(Step::Unavailable)?;
            let allowed = if cap == 2700 {
                2
            } else if cap == 3300 {
                3
            } else {
                4
            };
            Step::Value {
                value: gear(live).into(),
                options: Some((1..=allowed).collect()),
            }
        }
        _ => Step::Unavailable,
    })
}

fn hottest(request: &TickRequest) -> Option<(usize, i32)> {
    ["cpuTemperature", "gpuTemperature"]
        .iter()
        .enumerate()
        .filter_map(|(i, id)| Some((i, request.telemetry.get(*id)?.value)))
        .filter(|(_, celsius)| (1..=125).contains(celsius))
        .max_by_key(|&(sensor, temperature)| (temperature, sensor))
}

fn temperature_light(request: &TickRequest) -> Option<TickTarget> {
    if request.readings.get("rgb-enabled")?.as_bool()? != true {
        return None;
    }
    let level = if !request.readings.get("cooling-smart")?.as_bool()? {
        0
    } else {
        let (sensor, degrees) = hottest(request)?;
        let (high, upper) = if sensor == 1 { (80, 76) } else { (90, 85) };
        if degrees >= high {
            4
        } else if degrees >= upper {
            3
        } else if degrees >= 60 {
            2
        } else {
            1
        }
    };
    Some(TickTarget {
        control_id: "smart-light-level".into(),
        value: level.into(),
    })
}

pub fn tick(request: &TickRequest) -> Option<TickTarget> {
    if request.model_id != "bs2-pro" {
        return None;
    }
    if request.task_id.as_deref() == Some("temperature-light") {
        return temperature_light(request);
    }
    if request.readings.get("variant")?.as_str()? != "标准版" {
        return None;
    }
    let cap = request.readings.get("supply-cap")?.as_i64()?;
    let band = match cap {
        2700 => 0,
        3300 => 1,
        4000 => 2,
        _ => return None,
    };
    let (sensor, temperature) = hottest(request)?;
    let mode = request.readings.get("thermal-mode")?.as_u64()?;
    let rpm_at = |degrees: i32| {
        let position = ((degrees - 30) / 10).clamp(0, 7) as usize;
        let rpm = if mode == 2 {
            request
                .readings
                .get("thermal-curve")?
                .as_array()?
                .get(position)?
                .as_i64()?
        } else {
            *thermal::PROFILES
                .get(mode as usize)?
                .get(band)?
                .get(sensor)?
                .get(position)?
        };
        Some((rpm / 50 * 50).clamp(1300, cap))
    };
    let rpm = rpm_at(temperature)?;
    if request.readings.get("actual-rpm")?.as_i64()? <= 0 {
        return None;
    }
    let current = request.readings.get("fan-target")?.as_i64()?;
    if rpm < current && current <= cap && rpm_at(temperature + 2)? >= current {
        return None;
    }
    Some(TickTarget {
        control_id: "fan-target".into(),
        value: rpm.into(),
    })
}

pub fn adapt(request: &ConfiguredRequest) -> Step {
    run(request).unwrap_or_else(|step| step)
}
export_adapter!(adapt, dispatch_configured);
export_tick!(tick);

#[cfg(test)]
mod tests {
    use super::*;

    fn request(control: &str, replies: Vec<Vec<u8>>) -> ConfiguredRequest {
        ConfiguredRequest {
            request: mijia_peripheral_sdk::Request {
                model_id: "bs2-pro".into(),
                hid_product_id: None,
                control_id: control.into(),
                operation: Operation::Read,
                sequence_seed: 0,
                value: None,
                replies,
            },
            configuration: Default::default(),
        }
    }

    #[test]
    fn decodes_pulse_and_rejects_corrupt_frames() {
        let mut frame = vec![0x5a, 0xa5, 0xef, 9, 0x61, 1, 0, 0, 0, 0x34, 8, 0x96];
        let result = adapt(&request("target-rpm", vec![frame.clone()]));
        assert!(matches!(result, Step::Value { value, .. } if value == 2100));
        frame[5] ^= 0xff;
        assert!(matches!(
            adapt(&request("target-rpm", vec![frame])),
            Step::Unavailable
        ));
    }

    #[test]
    fn acknowledges_rgb_shutdown_with_the_device_off_reply() {
        let mut write = request(
            "rgb-enabled",
            vec![vec![], frame(0x09, &[0xff]), vec![], frame(0x46, &[0])],
        );
        write.request.operation = Operation::Write;
        write.request.value = Some(false.into());
        assert!(matches!(adapt(&write), Step::Submitted));
    }

    #[test]
    fn light_bands_match_preview_and_only_use_current_samples() {
        let mut tick: TickRequest = serde_json::from_value(serde_json::json!({
            "modelId":"bs2-pro", "taskId":"temperature-light",
            "readings":{"rgb-enabled":true,"cooling-smart":true}, "telemetry":{}
        }))
        .unwrap();
        assert!(super::tick(&tick).is_none());
        for (cpu, gpu, expected) in [
            (59, 60, 2),
            (85, 80, 3),
            (80, 80, 4),
            (90, 0, 4),
            (60, 59, 2),
            (59, 0, 1),
        ] {
            for (id, value) in [("cpuTemperature", cpu), ("gpuTemperature", gpu)] {
                tick.telemetry.insert(
                    id.into(),
                    mijia_peripheral_sdk::TelemetrySample {
                        value,
                        sampled_at: 0,
                        unit: "°C".into(),
                        source: "mock".into(),
                    },
                );
            }
            assert_eq!(super::tick(&tick).unwrap().value, expected);
        }
        tick.telemetry.clear();
        tick.readings.insert("cooling-smart".into(), false.into());
        assert_eq!(super::tick(&tick).unwrap().value, 0);
        tick.readings.insert("rgb-enabled".into(), false.into());
        assert!(super::tick(&tick).is_none());
    }

    #[test]
    fn identifies_eva_and_accepts_no_write_controls() {
        let read = request("variant", vec![vec![], vec![0x5a, 0xa5, 9, 3, 2, 0x0e]]);
        assert!(matches!(adapt(&read), Step::Value { value, .. } if value == "EVA"));
        let mut write = request("fan-target", vec![vec![], vec![0x5a, 0xa5, 9, 3, 2, 0x0e]]);
        write.request.value = Some(2300.into());
        write.request.operation = Operation::Write;
        assert!(matches!(adapt(&write), Step::Unavailable));
    }
}
