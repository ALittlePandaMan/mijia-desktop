use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A host identity probe calls this control ID with the probe ID as model_id.
/// Return a declared model ID only after receiving a matching device reply.
pub const IDENTIFY_CONTROL: &str = "identify";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Operation {
    Read,
    Write,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub model_id: String,
    /// Product ID of the validated OS HID collection, which may identify the receiver.
    #[serde(default)]
    pub hid_product_id: Option<u16>,
    pub control_id: String,
    pub operation: Operation,
    /// Optional per-operation starting sequence supplied by the host.
    #[serde(default)]
    pub sequence_seed: u8,
    pub value: Option<Value>,
    pub replies: Vec<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    GetFeature,
    SetFeature,
    Input,
    Output,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Step {
    Exchange {
        direction: Direction,
        id: u8,
        length: usize,
        data: Vec<u8>,
    },
    Value {
        value: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        options: Option<Vec<i32>>,
    },
    /// A value bound to the device configuration that supplied it.
    ScopedValue {
        value: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        options: Option<Vec<i32>>,
        scope: String,
    },
    /// Confirm later with an independent read in the same scope.
    ScopedSubmitted {
        scope: String,
    },
    Submitted,
    Unavailable,
}

impl Step {
    pub fn value(value: impl Into<Value>) -> Self {
        Self::Value {
            value: value.into(),
            options: None,
        }
    }

    pub fn in_scope(self, scope: String) -> Self {
        match self {
            Self::Value { value, options } => Self::ScopedValue {
                value,
                options,
                scope,
            },
            Self::Submitted => Self::ScopedSubmitted { scope },
            other => other,
        }
    }
}

pub type Next<T> = Result<T, Step>;
pub struct Transcript<'a>(std::slice::Iter<'a, Vec<u8>>);
impl<'a> Transcript<'a> {
    pub fn new(request: &'a Request) -> Self {
        Self(request.replies.iter())
    }

    pub fn send(&mut self, direction: Direction, data: Vec<u8>) -> Next<()> {
        let Some(&id) = data.first() else {
            return Err(Step::Unavailable);
        };
        if !matches!(direction, Direction::SetFeature | Direction::Output) {
            return Err(Step::Unavailable);
        }
        match self.0.next() {
            Some(reply) if reply.is_empty() => Ok(()),
            Some(_) => Err(Step::Unavailable),
            None => Err(Step::Exchange {
                direction,
                id,
                length: data.len(),
                data,
            }),
        }
    }
    pub fn receive(&mut self, direction: Direction, id: u8, length: usize) -> Next<&'a [u8]> {
        if length == 0 || !matches!(direction, Direction::GetFeature | Direction::Input) {
            return Err(Step::Unavailable);
        }
        match self.0.next() {
            Some(reply) if reply.len() == length && reply.first() == Some(&id) => Ok(reply),
            Some(_) => Err(Step::Unavailable),
            None => Err(Step::Exchange {
                direction,
                id,
                length,
                data: Vec::new(),
            }),
        }
    }
}

// One fixed buffer is sufficient because the host calls one export at a time
// and fresh instances are isolated per operation.
#[macro_export]
macro_rules! export_adapter {
    ($handler:path) => { $crate::export_adapter!($handler,dispatch); };
    ($handler:path,$dispatch:ident) => {
        #[cfg(target_arch = "wasm32")]
        static mut PLUGIN_BUFFER: [u8; 32768] = [0; 32768];

        #[cfg(target_arch = "wasm32")]
        #[no_mangle]
        pub extern "C" fn plugin_buffer_v1() -> *mut u8 {
            std::ptr::addr_of_mut!(PLUGIN_BUFFER).cast()
        }

        #[cfg(target_arch = "wasm32")]
        #[no_mangle]
        pub extern "C" fn plugin_step_v1(length: usize) -> usize {
            if length > 32768 {
                return 0;
            }
            let exported = plugin_buffer_v1();
            // Host calls cannot be concurrent or reentrant. Deserialize before
            // replacing the input with the response.
            let input = unsafe { std::slice::from_raw_parts(exported, length) };
            let response = $crate::$dispatch(input, $handler);
            if response.len() > 32768 {
                return 0;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(response.as_ptr(), exported, response.len());
            }
            response.len()
        }
    };
}

pub fn dispatch(input: &[u8], handler: fn(&Request) -> Step) -> Vec<u8> {
    let step = serde_json::from_slice(input)
        .map(|request| handler(&request))
        .unwrap_or(Step::Unavailable);
    serde_json::to_vec(&step).unwrap_or_default()
}

/// An explicit settings-page action in an isolated, import-free guest.
#[derive(serde::Deserialize)]
pub struct ToolRequest {
    pub action: String,
    pub settings: std::collections::BTreeMap<String, Value>,
}
pub fn dispatch_tool(input:&[u8],handler:fn(&ToolRequest)->Value)->Vec<u8>{
    serde_json::from_slice(input).ok().and_then(|request|serde_json::to_vec(&handler(&request)).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_report_requests_without_panic() {
        let request: Request = serde_json::from_value(serde_json::json!({
            "modelId":"demo", "controlId":"status", "operation":"read", "replies":[[]]
        })).unwrap();
        let mut transcript = Transcript::new(&request);
        assert!(matches!(transcript.send(Direction::Output, Vec::new()), Err(Step::Unavailable)));
        assert!(matches!(transcript.receive(Direction::Input, 0, 0), Err(Step::Unavailable)));
        assert!(matches!(transcript.send(Direction::Input, vec![0]), Err(Step::Unavailable)));
        assert!(transcript.send(Direction::Output, vec![0]).is_ok());
    }
}
