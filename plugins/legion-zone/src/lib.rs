use mijia_peripheral_sdk::{export_adapter, Next, Operation, Request, Step, Transcript};
use serde_json::Value;

const RATES: &[i32] = &[48, 50, 60, 75, 90, 100, 120, 144, 165, 240, 300, 360];

fn run(request: &Request) -> Next<Step> {
    let native = match request.model_id.as_str() {
        "legion-zone-native" => true,
        "legion-zone-fixture" => false,
        _ => return Ok(Step::Unavailable),
    };
    let id = request.control_id.as_str();
    let mut io = Transcript::new(request);
    match request.operation {
        Operation::Read => {
            let value = io.system(&format!("{id}-read"), Value::Null)?;
            if native && id == "power-mode" {
                let mode = match value.as_u64() {
                    Some(raw @ 1..=3) => raw - 1,
                    Some(255) => 3,
                    _ => return Ok(Step::Unavailable),
                };
                let support = io
                    .system("power-mode-bits", Value::Null)?
                    .as_u64()
                    .ok_or(Step::Unavailable)?;
                let options = [0, 1, 2, 16]
                    .into_iter()
                    .enumerate()
                    .filter(|(_, bit)| support & (1 << bit) != 0)
                    .map(|(index, _)| index as i32)
                    .collect::<Vec<_>>();
                if !options.contains(&(mode as i32)) {
                    return Ok(Step::Unavailable);
                }
                return Ok(Step::Value {
                    value: mode.into(),
                    options: Some(options),
                });
            }
            if native && matches!(id, "overdrive" | "touchpad") {
                // The touchpad method reports its lock state.
                return match value.as_u64() {
                    Some(raw @ 0..=1) => Ok(Step::value(raw == u64::from(id == "overdrive"))),
                    _ => Ok(Step::Unavailable),
                };
            }
            if id != "refresh-rate" {
                return Ok(Step::value(value));
            }
            let current = value
                .get("current")
                .and_then(Value::as_i64)
                .ok_or(Step::Unavailable)?;
            let reported = value
                .get("rates")
                .and_then(Value::as_array)
                .ok_or(Step::Unavailable)?;
            if !RATES.iter().any(|hz| i64::from(*hz) == current) {
                return Ok(Step::Unavailable);
            }
            Ok(Step::Value {
                value: Value::from(current),
                options: Some(
                    RATES
                        .iter()
                        .copied()
                        .filter(|hz| reported.contains(&Value::from(*hz)))
                        .collect(),
                ),
            })
        }
        Operation::Write => {
            let value = request.value.clone().ok_or(Step::Unavailable)?;
            if io.system(&format!("{id}-write"), value)?.is_null() {
                Ok(Step::Submitted)
            } else {
                Ok(Step::Unavailable)
            }
        }
    }
}

pub fn adapt(request: &Request) -> Step {
    run(request).unwrap_or_else(|next| next)
}
export_adapter!(adapt);

#[cfg(test)]
mod tests {
    use super::*;

    fn read(control: &str, replies: &[&str]) -> Step {
        adapt(&Request {
            model_id: "legion-zone-native".into(),
            hid_product_id: None,
            control_id: control.into(),
            operation: Operation::Read,
            sequence_seed: 0,
            value: None,
            replies: replies
                .iter()
                .map(|reply| reply.as_bytes().to_vec())
                .collect(),
        })
    }

    #[test]
    fn enumerates_only_firmware_reported_power_modes() {
        assert!(matches!(
            read("power-mode", &["255", "65543"]),
            Step::Value { value, options: Some(options) }
                if value == 3 && options == [0, 1, 2, 3]
        ));
        assert!(matches!(
            read("power-mode", &["255", "7"]),
            Step::Unavailable
        ));
        assert!(matches!(
            read("power-mode", &["224", "65543"]),
            Step::Unavailable
        ));
    }

    #[test]
    fn decodes_touchpad_lock_and_overdrive_as_distinct_switches() {
        for (control, on) in [("touchpad", "0"), ("overdrive", "1")] {
            assert!(matches!(read(control, &[on]), Step::Value { value, .. } if value == true));
            assert!(matches!(read(control, &["2"]), Step::Unavailable));
        }
    }
}
