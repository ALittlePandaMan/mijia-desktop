use mijia_peripheral_sdk::{export_adapter, Direction, Next, Operation, Request, Step, Transcript};

fn run(request: &Request) -> Next<Step> {
    if request.model_id != "demo" || request.control_id != "led" {
        return Ok(Step::Unavailable);
    }
    let mut io = Transcript::new(request);
    match request.operation {
        Operation::Read => {
            let report = io.receive(Direction::GetFeature, 1, 2)?;
            match report[1] {
                0 => Ok(Step::value(false)),
                1 => Ok(Step::value(true)),
                _ => Ok(Step::Unavailable),
            }
        }
        Operation::Write => {
            let value = request
                .value
                .as_ref()
                .and_then(|v| v.as_bool())
                .ok_or(Step::Unavailable)?;
            io.send(Direction::SetFeature, vec![1, u8::from(value)])?;
            Ok(Step::Submitted)
        }
    }
}

pub fn adapt(request: &Request) -> Step {
    run(request).unwrap_or_else(|next| next)
}
export_adapter!(adapt);
