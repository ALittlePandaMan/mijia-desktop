mod a5;
mod by_wired;
mod cz_keyboard;
mod g3_v2;
mod g7_max;
mod g87;
mod glw_keyboard;
mod hub_mouse;
mod qhw_keyboard;

use mijia_peripheral_sdk::{export_adapter, Request, Step, IDENTIFY_CONTROL};

pub fn adapt(request: &Request) -> Step {
    let step = match (request.control_id.as_str(), request.model_id.as_str()) {
        (IDENTIFY_CONTROL, "a5-receiver") => a5::probe(request),
        (IDENTIFY_CONTROL, "legacy-keyboard-receiver") => g87::probe(request),
        (IDENTIFY_CONTROL, "legacy-keyboard-usb-06" | "legacy-keyboard-usb-09") => {
            by_wired::probe(request)
        }
        (_, model) if g3_v2::supports(model) => g3_v2::run(request),
        (_, model) if g7_max::supports(model) => g7_max::run(request),
        (IDENTIFY_CONTROL, "qhw-keyboard-receiver") => qhw_keyboard::probe(request),
        (_, model) if glw_keyboard::supports(model) => glw_keyboard::run(request),
        (_, model) if qhw_keyboard::supports(model) => qhw_keyboard::run(request),
        (_, model) if by_wired::supports(model) => by_wired::run(request),
        (_, model) if a5::supports(model) => a5::run(request),
        (_, model) if g87::supports(model) => g87::run(request),
        _ => hub_mouse::dispatch(request),
    };
    step.unwrap_or_else(|next| next)
}
export_adapter!(adapt);
