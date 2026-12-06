use mijia_peripheral_sdk::{export_adapter, Next, Operation, Request, Step, Transcript};
use serde_json::Value;

fn run(request: &Request) -> Next<Step> {
    if !matches!(request.model_id.as_str(), "nvidia" | "amd") {
        return Ok(Step::Unavailable);
    }
    let id = request.control_id.as_str();
    let mut wire = Transcript::new(request);
    match request.operation {
        Operation::Read => {
            let value = wire.system(&format!("{id}-read"), Value::Null)?;
            let value = match id {
                "minimum" => value.get("min").cloned(),
                "maximum" => value.get("max").cloned(),
                "target" => {
                    let value = value
                        .get("current")
                        .and_then(Value::as_i64)
                        .ok_or(Step::Unavailable)?;
                    (1..=100).contains(&value).then(|| value.into())
                }
                _ => Some(value),
            };
            Ok(Step::value(value.ok_or(Step::Unavailable)?))
        }
        Operation::Write if matches!(id, "fan-mode" | "target") => {
            let value = request.value.clone().ok_or(Step::Unavailable)?;
            wire.system(&format!("{id}-write"), value)?;
            Ok(Step::Submitted)
        }
        Operation::Write => Ok(Step::Unavailable),
    }
}

fn adapt(request: &Request) -> Step {
    run(request).unwrap_or_else(|next| next)
}

export_adapter!(adapt);
