use mijia_peripheral_sdk::{export_adapter, ToolRequest};
use serde_json::Value;

pub fn greet(request:&ToolRequest)->Value {
    if request.action!="greet"{return Value::Null;}
    let text=|key:&str|request.settings.get(key).and_then(Value::as_str).unwrap_or_default();
    Value::String(format!("你好，{}{}", text("name"), text("punctuation")))
}
export_adapter!(greet,dispatch_tool);
