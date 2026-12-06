use mijia_peripheral_sdk::{
    export_adapter, export_tick, Next, Operation, Request, Step, TickRequest, TickTarget,
    Transcript,
};
use serde_json::{json, Value};

fn rgb(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let bits = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([bits[1], bits[2], bits[3]])
}

fn color(value: &Value) -> Option<String> {
    let r = u8::try_from(value.get(0)?.as_u64()?).ok()?;
    let g = u8::try_from(value.get(1)?.as_u64()?).ok()?;
    let b = u8::try_from(value.get(2)?.as_u64()?).ok()?;
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

fn write_payload(id: &str, value: &Value) -> Option<Value> {
    Some(match id {
        "power" => json!({"on":value.as_bool()?}),
        "brightness" => json!({"bri":u8::try_from(value.as_u64()?).ok()?}),
        "color" => json!({"seg":[{"id":0,"col":[rgb(value.as_str()?)?]}]}),
        "palette" => {
            let colors = value.as_array()?;
            if colors.len() != 3 {
                return None;
            }
            let values = colors
                .iter()
                .map(|c| rgb(c.as_str()?))
                .collect::<Option<Vec<_>>>()?;
            json!({"seg":[{"id":0,"col":values}]})
        }
        _ => return None,
    })
}

fn read_value(id: &str, state: &Value) -> Option<Value> {
    Some(match id {
        "power" => Value::Bool(state["on"].as_bool()?),
        "brightness" => Value::from(state["bri"].as_u64()?),
        "color" | "palette" => {
            let segment = state["seg"]
                .as_array()?
                .iter()
                .find(|segment| segment["id"].as_u64() == Some(0))?;
            let colors = segment["col"].as_array()?;
            if id == "color" {
                Value::from(color(colors.first()?)?)
            } else {
                let colors = colors
                    .iter()
                    .take(3)
                    .map(color)
                    .collect::<Option<Vec<_>>>()?;
                if colors.len() != 3 {
                    return None;
                }
                json!(colors)
            }
        }
        _ => return None,
    })
}

fn next(request: &Request) -> Next<Step> {
    let id = request.control_id.as_str();
    let mut io = Transcript::new(request);
    if request.operation == Operation::Write {
        let payload = write_payload(id, request.value.as_ref().ok_or(Step::Unavailable)?)
            .ok_or(Step::Unavailable)?;
        io.local_http(
            &format!("{id}-write"),
            serde_json::to_vec(&payload).map_err(|_| Step::Unavailable)?,
        )?;
        Ok(Step::Submitted)
    } else {
        let data = io.local_http(&format!("{id}-read"), Vec::new())?;
        let state = serde_json::from_slice(data).map_err(|_| Step::Unavailable)?;
        Ok(Step::value(
            read_value(id, &state).ok_or(Step::Unavailable)?,
        ))
    }
}

fn handle(request: &Request) -> Step {
    next(request).unwrap_or_else(|step| step)
}

fn tick(request: &TickRequest) -> Option<TickTarget> {
    if request.task_id.as_deref() != Some("temperature-colors")
        || !request.readings.get("power")?.as_bool()?
    {
        return None;
    }
    let degrees = ["gpuTemperature", "cpuTemperature"]
        .into_iter()
        .filter_map(|metric| request.telemetry.get(metric))
        .filter(|sample| sample.unit == "°C")
        .map(|sample| sample.value)
        .max()?;
    let values = match degrees {
        ..=44 => ["#4488ff", "#2255aa", "#100040"],
        45..=69 => ["#ffaa22", "#663300", "#301100"],
        _ => ["#ff4422", "#aa0022", "#330000"],
    };
    Some(TickTarget {
        control_id: "palette".into(),
        value: json!(values),
    })
}

export_adapter!(handle);
export_tick!(tick);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperature_tick_uses_only_live_celsius_readings_while_the_light_is_on() {
        let request = |on, value, unit| {
            serde_json::from_value::<TickRequest>(json!({
                "modelId":"strip-1",
                "taskId":"temperature-colors",
                "readings":{"power":on},
                "telemetry":{"gpuTemperature":{"value":value,"sampledAt":10,"unit":unit,"source":"mock"}}
            })).unwrap()
        };
        assert!(tick(&request(false, 70, "°C")).is_none());
        assert!(tick(&request(true, 70, "%")).is_none());
        let target = tick(&request(true, 70, "°C")).unwrap();
        assert_eq!(target.control_id, "palette");
        assert_eq!(target.value, json!(["#ff4422", "#aa0022", "#330000"]));
    }

    #[test]
    fn palette_round_trip_keeps_order_and_black() {
        let state =
            json!({"on":true,"bri":70,"seg":[{"id":0,"col":[[17,34,51],[0,0,0],[85,170,255]]}]});
        let palette = read_value("palette", &state).unwrap();
        assert_eq!(palette, json!(["#112233", "#000000", "#55aaff"]));
        assert_eq!(
            write_payload("palette", &palette).unwrap()["seg"][0],
            state["seg"][0]
        );
    }
}
