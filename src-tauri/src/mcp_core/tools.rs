//! Fixed tool contracts: device inventory never enters tool discovery.
use rmcp::model::Tool;
use serde_json::{json, Value};
use std::sync::OnceLock;
pub fn require_known_tool(name:&str)->std::result::Result<(),rmcp::ErrorData> {
    if definitions().iter().any(|tool|tool.name==name){Ok(())}
    else{Err(rmcp::ErrorData::invalid_params("Unknown tool",None))}
}
pub fn require_first_page(cursor:Option<&str>)->std::result::Result<(),rmcp::ErrorData> {
    if cursor.is_some(){Err(rmcp::ErrorData::invalid_params("此列表没有后续页。",None))}else{Ok(())}
}
pub fn definitions() -> Vec<Tool> {
    static TOOLS: OnceLock<Vec<Tool>> = OnceLock::new();
    TOOLS.get_or_init(||{
 let id=json!({"type":"string","format":"uuid"});
 let home=json!({"type":"string","minLength":1,"maxLength":256,"description":"已选家庭真实ID。simple 不明确时省略，complex 多家庭选一个。"});
 let cursor=json!({"type":"string","maxLength":200});
    let mut defs: Vec<Tool> = vec![
 ("skills_manage","仅按需读指南。省略 skillId 只列索引，指定时附家庭上下文。",json!({"action":{"type":"string","enum":["readIndex"]},"skillId":{"type":"string","enum":["device-collaboration"]}}),vec!["action"],true),
 ("tools_search","仅缺少工具定义时搜索，支持关键词或 select:工具名。",json!({"query":{"type":"string","minLength":1,"maxLength":2000}}),vec!["query"],true),
 ("get_status","仅排查 MCP 登录和授权，家庭数无缓存时为 null。",json!({}),vec![],true),
 ("miot_list_devices","仅清单、数量、房间、在线概览。缓存5分钟，控制前后勿调用。",json!({"home_id":home.clone(),"cursor":cursor.clone()}),vec![],true),
 ("miot_ask_assistant","米家控制和读数直接调用一次，无需预查。仅明确独立的普通动作分配不同 UUID 同轮并行。按 reply 简答即停，失败或未知不重发。",json!({
    "query":{"type":"string","minLength":1,"maxLength":2000,"description":"用户原句。整组、关联、顺序、条件、场景均不拆分。"},
    "complexity":{"type":"string","enum":["simple","complex"],"description":"即时控制和读数用 simple，条件、场景、自动化、知识、排障和事件用 complex。"},
    "requestId":id.clone(),"home_id":home
 }),vec!["query","complexity","requestId"],false),
 ("get_assistant_task","仅 next=poll 时传原 requestId 等结果。pageIfNeeded 仅按需读截断页。stop 即结束。",json!({
    "requestId":id.clone(),"afterRevision":{"type":"integer","minimum":0},
    "waitMs":{"type":"integer","minimum":0,"maximum":5000,"default":5000},
    "details":{"type":"boolean","description":"仅必要答案被截断时开启。"},"cursor":cursor
 }),vec!["requestId"],true),
 ("cancel_assistant_task","按原 UUID 停止等待，尽力取消云端会话，已执行动作不撤销。",json!({"requestId":id}),vec!["requestId"],false),
 ].into_iter().map(|(name,description,properties,required,read)|serde_json::from_value(json!({"name":name,"description":description,"inputSchema":{"type":"object","additionalProperties":false,"properties":properties,"required":required},"annotations":{"readOnlyHint":read,"destructiveHint":name=="miot_ask_assistant","openWorldHint":true,"idempotentHint":name!="miot_ask_assistant"}})).expect("fixed tools" )).collect();
    for pdef in crate::plugin_v3::mcp_contract::plugin_mcp_tool_definitions() {
        defs.push(
            serde_json::from_value(json!({
                "name": pdef.name,
                "description": pdef.description,
                "inputSchema": pdef.input_schema,
                "annotations": {
                    "readOnlyHint": pdef.read_only_hint,
                    "destructiveHint": pdef.destructive_hint,
                    "openWorldHint": true,
                    "idempotentHint": pdef.idempotent_hint
                }
            }))
            .expect("fixed plugin MCP tool"),
        );
    }
    defs
 }).clone()
}

/// Validate the fixed public schema before any lookup or cloud request. Native
/// parameter objects retain their existing typed adapter validation.
pub fn validate_arguments(name: &str, args: &Value) -> crate::error::Result<()> {
    fn validate(schema: &Value, value: &Value, path: &str) -> crate::error::Result<()> {
        let fail = |expected: &str| crate::error::AppError::invalid(&format!("{path}：{expected}"));
        let valid = match schema["type"].as_str() {
            Some("object") => value.is_object(),
            Some("array") => value.is_array(),
            Some("string") => value.is_string(),
            Some("integer") => value.as_u64().is_some() || value.as_i64().is_some(),
            Some("boolean") => value.is_boolean(),
            _ => true,
        };
        if !valid {
            return Err(fail(&format!("需要 {}", schema["type"])));
        }
        if let Some(choices) = schema["enum"].as_array() {
            if !choices.contains(value) {
                return Err(fail(&format!("合法值为 {}", schema["enum"])));
            }
        }
        if let Some(map) = value.as_object() {
            if let Some(required) = schema["required"].as_array() {
                for key in required {
                    if !map.contains_key(key.as_str().unwrap()) {
                        return Err(fail(&format!("缺少必填字段 {}", key)));
                    }
                }
            }
            for (key, value) in map {
                if let Some(field) = schema["properties"].get(key) {
                    validate(field, value, &format!("{path}.{key}"))?;
                } else if schema["additionalProperties"] == false {
                    return Err(fail(&format!("不支持字段 {key}")));
                }
            }
        }
        if let Some(text) = value.as_str() {
            if schema["minLength"]
                .as_u64()
                .is_some_and(|n| text.chars().count() < n as usize)
            {
                return Err(fail("字符串短于长度下限"));
            }
            if schema["maxLength"]
                .as_u64()
                .is_some_and(|n| text.chars().count() > n as usize)
            {
                return Err(fail("字符串超过长度上限"));
            }
            if schema["format"] == "uuid" && uuid::Uuid::parse_str(text).is_err() {
                return Err(fail("需要有效 UUID"));
            }
            if schema["pattern"]
                .as_str()
                .is_some_and(|p| p.starts_with("^@plugin:"))
            {
                let valid_card = text
                    .strip_prefix("@plugin:")
                    .and_then(|rest| rest.split_once(':'))
                    .is_some_and(|(pid, did)| {
                        crate::plugin_v3::manifest::is_valid_plugin_id(pid)
                            && crate::plugin_v3::protocol::is_valid_device_id(did)
                    });
                if !valid_card {
                    return Err(fail("需要有效的 @plugin:<pluginId>:<deviceId> 卡片 ID"));
                }
            }
        }
        if let Some(number) = value.as_f64() {
            if schema["minimum"].as_f64().is_some_and(|n| number < n)
                || schema["maximum"].as_f64().is_some_and(|n| number > n)
            {
                return Err(fail("数值超出 Schema 范围"));
            }
        }
        if let Some(items) = value.as_array() {
            if schema["minItems"]
                .as_u64()
                .is_some_and(|n| items.len() < n as usize)
                || schema["maxItems"]
                    .as_u64()
                    .is_some_and(|n| items.len() > n as usize)
            {
                return Err(fail("项目数超出 Schema 范围"));
            }
            for (i, item) in items.iter().enumerate() {
                if schema["uniqueItems"] == true && items[..i].contains(item) {
                    return Err(fail("项目必须唯一"));
                }
                validate(&schema["items"], item, &format!("{path}[{i}]"))?;
            }
        }
        Ok(())
    }
    let definition = definitions()
        .into_iter()
        .find(|t| t.name == name)
        .ok_or_else(|| crate::error::AppError::invalid("工具名不存在；请重新读取 tools/list。"))?;
    let schema = serde_json::to_value(definition).unwrap()["inputSchema"].clone();
    let mut normalized=args.clone();
    if name=="miot_ask_assistant" { if let Some(s)=args["query"].as_str(){ normalized["query"]=json!(s.trim()); } }
    validate(&schema, &normalized, "arguments")
}

/// Discovery never activates capabilities or changes permissions.
pub fn search(query:&str)->Value {
    let query=query.trim().to_lowercase();
    let exact=query.strip_prefix("select:").unwrap_or(&query).trim();
    let aliases=[
        ("skills_manage", &["skill","技能","使用说明","使用指南"][..]),
        ("tools_search", &["搜索工具","工具搜索","search","discover"][..]),
        ("get_status", &["登录","授权","连接状态","status","login","authorization"][..]),
        ("miot_list_devices", &["清单","列表","有哪些","数量","在线","离线","inventory","list devices","devices"][..]),
        ("miot_ask_assistant", &["开灯","关灯","空调","亮度","温度","控制","场景","自动化","故障","摄像头","能耗","固件","assistant","control","automation","scene","camera","troubleshoot"][..]),
        ("get_assistant_task", &["任务结果","任务进度","查询任务","poll","task result"][..]),
        ("cancel_assistant_task", &["取消","停止任务","cancel","stop task"][..]),
        ("plugin_list_devices", &["插件","插件设备","外设","散热器","显卡","plugin","peripheral","list"][..]),
        ("plugin_read_device", &["插件状态","读取插件","读数","plugin","read","state"][..]),
        ("plugin_control_device", &["控制插件","插件控制","调速","灯效","plugin","control","action"][..]),
    ];
    let mut matches=definitions().into_iter().filter_map(|tool|{
        let name=tool.name.as_ref();let exact_match=name==exact;
        if query.starts_with("select:") && !exact_match {return None;}
        let keywords=aliases.iter().find(|(n,_)|*n==name).unwrap().1;
        let score=if exact_match{1000}else{keywords.iter().filter(|word|query.contains(**word)).count()*10+usize::from(name.contains(&query))};
        (score>0).then_some((score,tool))
    }).collect::<Vec<_>>();
    matches.sort_by(|a,b|b.0.cmp(&a.0).then(a.1.name.cmp(&b.1.name)));
    json!({"registered":true,"activationRequired":false,"tools":matches.into_iter().take(5).map(|(_,t)|t).collect::<Vec<_>>()})
}
