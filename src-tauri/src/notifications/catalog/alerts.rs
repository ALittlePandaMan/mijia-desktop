//! Standard MIoT notifications. Keep device category and both URN codes
//! in the match: some published test products include unrelated services.
use super::{
    camera::Route,
    iid, list, standard_code, urn,
    vendor::{signal, unique},
    Kind, Signal,
};
use serde_json::Value;

pub(super) fn supported(model: &str, typ: &str, s: &str, siid: u32, i: u32, e: &Value) -> bool {
    if e["comment"].as_str().is_some_and(|s| s.contains("不支持")) {
        return false;
    }
    if s != "video-doorbell" || siid != 7 {
        return true;
    }
    let revision = typ.split(':').nth(6);
    !matches!(
        (model, revision, i),
        (
            "loock.lock.fcl201" | "loock.lock.fvl202" | "loock.lock.v2203",
            Some("1"),
            2 | 4
        ) | ("loock.lock.t2pv1", Some("1" | "2"), 2)
            | ("loock.lock.r2", Some("1"), 2)
    )
}

fn field(s: &Value, id: &Value, name: &str, code: &str) -> bool {
    id.as_u64()
        .and_then(|i| u32::try_from(i).ok())
        .and_then(|i| unique(s, "properties", i))
        .is_some_and(|p| urn(p, "property") == Some(name) && standard_code(p, code))
}

pub(super) fn standard(
    c: &str,
    svc: &Value,
    s: &str,
    e: &Value,
    n: &str,
) -> Option<(&'static str, Kind)> {
    let args = e["arguments"].as_array()?;
    let none = args.is_empty();
    let visual = matches!(
        c,
        "camera" | "door" | "video-doorbell" | "lock" | "intercom"
    );
    let single = |name: &str, code: &str, fmt: &str| {
        let [id] = args.as_slice() else {
            return false;
        };
        id.as_u64()
            .and_then(|i| u32::try_from(i).ok())
            .and_then(|i| unique(svc, "properties", i))
            .is_some_and(|p| {
                urn(p, "property") == Some(name) && standard_code(p, code) && p["format"] == fmt
            })
    };
    let car = visual && (none || single("illegal-parking-mode", "00000533", "uint8"));
    let (sc, ec, label) = match (s, n) {
        ("key-call", "key-call-start") if c == "camera" && none => {
            ("000078CB", "000050BE", "设备按键呼叫")
        }
        ("key-call", "phone-call-start") if c == "camera" && none => {
            ("000078CB", "000050BF", "设备电话呼叫")
        }
        ("door-lock-camera", "key-call-start") if matches!(c, "lock" | "door") && none => {
            ("00007930", "000050BE", "设备按键呼叫")
        }
        ("ai-detection", "car-entry") if car => ("000078C8", "000050EF", "车辆驶入"),
        ("ai-detection", "car-exit") if car => ("000078C8", "000050F0", "车辆驶出"),
        ("ai-detection", "illegal-parking") if visual && none => {
            ("000078C8", "000050F1", "检测到违规停车")
        }
        ("ai-detection", "people-approaching-non-motor") if visual && none => {
            ("000078C8", "000050F9", "有人靠近非机动车")
        }
        ("ai-detection", "warning-area-invasion")
            if visual && single("identity-id", "0000019D", "string") =>
        {
            ("000078C8", "000050FC", "警戒区域入侵")
        }
        ("ai-detection", "baby-fence-in")
            if visual && single("identity-id", "0000019D", "string") =>
        {
            ("000078C8", "000050FD", "宝宝进入围栏")
        }
        ("ai-detection", "baby-fence-out")
            if visual && single("identity-id", "0000019D", "string") =>
        {
            ("000078C8", "000050FE", "宝宝离开围栏")
        }
        ("ai-detection", "pet-fence-in") if visual && none => {
            ("000078C8", "00005107", "宠物进入围栏")
        }
        ("ai-detection", "pet-fence-out") if visual && none => {
            ("000078C8", "00005108", "宠物离开围栏")
        }
        ("router", "device-connect" | "device-disconnect")
            if c == s && single("connect-device-ids", "00000232", "string") =>
        {
            if n == "device-connect" {
                ("00007864", "00005060", "终端接入")
            } else {
                ("00007864", "00005061", "终端断开")
            }
        }
        ("ptc-bath-heater", "overtime") if c == "bath-heater" && none => {
            ("0000783B", "00005075", "浴霸运行超时")
        }
        ("ptc-bath-heater", "venting-overtime") if c == "bath-heater" && none => {
            ("0000783B", "00005077", "换气超时")
        }
        ("water-heater", "wash-overtime") if c == s && none => ("0000783E", "0000507C", "洗浴超时"),
        ("kitchen-stove", "working-remind") if c == "hood" && none => {
            ("00007869", "00005068", "灶具连续工作提醒")
        }
        ("hood", "working-remind") if c == s && none => {
            ("0000782B", "00005068", "油烟机连续工作提醒")
        }
        ("vacuum", "call-clean-complete") if c == s && none => {
            ("00007810", "00005041", "召唤清洁完成")
        }
        ("dishwasher", "preservation-complete") if c == s && none => {
            ("0000784D", "0000508F", "保鲜完成")
        }
        ("water-heater", "low-supplies-softener-closed") if c == s && none => {
            ("0000783E", "000050DA", "耗材不足，软水功能已关闭")
        }
        ("oven", "descaling-finished") if c == s && none => ("00007862", "0000510A", "除垢完成"),
        ("ai-detection", "someone-left") if visual => ("000078C8", "0000504B", "有人离开"),
        ("ai-detection", "goods-appeared") if visual => ("000078C8", "00005046", "有物品出现"),
        ("ai-detection", "goods-taken-away") if visual => ("000078C8", "00005047", "物品离开画面"),
        ("ai-detection", "pet-left") if visual => ("000078C8", "00005049", "宠物离开"),
        ("ai-detection", "fall-detected") if visual => ("000078C8", "0000507F", "检测到跌倒"),
        ("ai-detection", "crossed-the-line") if visual => ("000078C8", "00005094", "有人越线"),
        ("ai-detection", "package-appears") if visual => ("000078C8", "000050B2", "检测到包裹"),
        ("ai-detection", "person-approaching-car-detected") if visual => {
            ("000078C8", "000050E0", "有人靠近车辆")
        }
        ("ai-detection", "no-human-appear") if visual => ("000078C8", "000050E4", "无人移动"),
        ("ai-detection", "quilt-not-cover") if visual => ("000078C8", "00005105", "被子未盖好"),
        ("ai-detection", "non-motor-detected") if visual => {
            ("000078C8", "000050FA", "检测到非机动车")
        }
        ("ai-detection", "cough-detected") if visual => ("000078C8", "00005093", "检测到咳嗽声"),
        ("smart-care", "key-area-human") if visual => ("000078CC", "0000504F", "重点区域有人"),
        ("smart-care", "baby-woke-up") if visual => ("000078CC", "00005050", "宝宝醒来"),
        ("smart-care", "long-time-no-human") if visual => {
            ("000078CC", "00005051", "长时间无人出现")
        }
        ("virtual-fence", "people-fence-in") if visual => ("000078F2", "000050B6", "有人进入围栏"),
        ("virtual-fence", "people-fence-out") if visual => ("000078F2", "000050B7", "有人离开围栏"),
        ("fire-smoke", "fire-smoke-event") if c == "camera" => {
            ("0000791E", "000050D4", "检测到烟火")
        }
        ("door", "door-knocked") if matches!(c, "lock" | "door") => {
            ("00007856", "00005012", "有人敲门")
        }
        ("vacuum", "build-map-complete") if c == s && none => ("00007810", "0000503B", "建图完成"),
        ("hood", "clean-remind")
            if c == s
                && none
                && !matches!(e["comment"].as_str(), Some("计时结束提醒" | "离子净化结束")) =>
        {
            ("0000782B", "00005056", "清洁提醒")
        }
        ("oven", "clean-remind") if c == s && none => ("00007862", "00005056", "清洁提醒"),
        ("blade", "clean-remind") if c == "shaver" && none => {
            ("000078CF", "00005056", "刀头清洁提醒")
        }
        ("fabric-softener-management", "low-fabric-softener-level") if c == "washer" && none => {
            ("000078AB", "00005024", "柔顺剂不足")
        }
        ("air-conditioner", "filter-screen-dirty-clogged") if c == s && none => {
            ("0000780F", "000050B5", "滤网脏堵")
        }
        ("humidifier", "low-water-level") if none && c == s => ("00007818", "0000500A", "缺水"),
        ("diffuser", "low-water-level") if none && c == s => ("00007833", "0000500A", "缺水"),
        ("electric-steamer", "low-water-level") if none && c == s => {
            ("000078DD", "0000500A", "缺水")
        }
        ("mopping-machine", "low-water-level") if none && c == s => {
            ("00007878", "0000500A", "缺水")
        }
        ("teabar", "low-water-level") if none && c == s => ("00007942", "0000500A", "缺水"),
        ("flowerpot", "low-water-level") if none && c == s => ("00007888", "0000500A", "缺水"),
        ("ice-maker", "low-water-level") if none && c == "fridge" => {
            ("000078D4", "0000500A", "制冰机缺水")
        }
        ("food-management", "food-reminder")
            if c == "fridge"
                && args.len() == 1
                && field(svc, &args[0], "food-reminder-type", "0000052B") =>
        {
            ("00007935", "000050EE", "食材提醒")
        }
        ("router", "device-long-time-inactive")
            if c == s
                && args.len() == 2
                && field(svc, &args[0], "connect-device-ids", "00000232")
                && field(svc, &args[1], "device-inactive-time", "0000031B") =>
        {
            ("00007864", "00005092", "有终端长时间无活动")
        }
        ("switch-sensor", "low-battery") if c == "remote-control" && none => {
            ("00007828", "00005003", "设备报告低电量")
        }
        ("battery", "battery-run-out")
            if none
                && (visual
                    || matches!(
                        c,
                        "motion-sensor"
                            | "air-monitor"
                            | "remote-control"
                            | "mopping-machine"
                            | "night-light"
                    )) =>
        {
            ("00007805", "000050DF", "电池耗尽")
        }
        ("ai-detection", "lens-obstructed") if visual && none => {
            ("000078C8", "00005113", "镜头被遮挡")
        }
        ("ai-detection", "package-moving") if visual => ("000078C8", "000050B3", "包裹被移动"),
        ("air-purifier", "smoke-abnormal-alarm") if c == s && none => {
            ("00007811", "000050EB", "烟雾异常报警")
        }
        ("cat-toilet", "clean-complete") if c == "cat-litter-box" && none => {
            ("000078B3", "0000502F", "猫砂盆清理完成")
        }
        ("charging-pile", "charging-finished") if c == s => ("00007932", "000050E9", "充电完成"),
        ("fragrance-liquid-management", "low-fragrance-liquid-level")
            if c == "diffuser" && none =>
        {
            ("000078B7", "00005037", "香液不足")
        }
        ("dishwasher", "door-not-closed") if c == s && none => {
            ("0000784D", "00005006", "门长时间未关")
        }
        ("ice-maker", "clean-complete") if c == "fridge" && none => {
            ("000078D4", "0000502F", "制冰机清洁完成")
        }
        ("ice-maker", "ice-removal-reminder")
            if matches!(c, "fridge" | "water-dispenser") && none =>
        {
            ("000078D4", "00005109", "取冰提醒")
        }
        ("fruit-vegetable-purifier", "wash-end") if c == s && none => {
            ("00007872", "0000500B", "清洗完成")
        }
        ("juicer", "clean-complete") if c == s && none => ("0000785F", "0000502F", "清洁完成"),
        ("oven", "clean-complete") if c == s && none => ("00007862", "0000502F", "清洁完成"),
        ("oven", "sterilization-complete-remind") if c == s && none => {
            ("00007862", "0000506E", "杀菌完成")
        }
        ("pet-feeder", "food-out-complete") if c == s => ("00007847", "00005082", "出粮完成"),
        ("pet-feeder", "low-food-intake-remind") if c == s => {
            ("00007847", "0000508A", "宠物进食量偏低")
        }
        ("pressure-cooker", "cooking-finished") if c == s && none => {
            ("00007861", "0000501C", "烹饪完成")
        }
        ("sterilizer", "working-finished") if matches!(c, "sterilizer" | "teabar") => {
            ("00007896", "000050FF", "消毒完成")
        }
        ("vacuum-cleaner", "dust-arrest-complete") if c == s && none => {
            ("00007928", "0000503D", "集尘完成")
        }
        ("vacuum-cleaner", "clean-complete") if c == s => ("00007928", "0000502F", "清洁完成"),
        ("sterilization", "sterilization-complete-remind") if c == "water-heater" && none => {
            ("000078EF", "0000506E", "杀菌完成")
        }
        ("water-heater", "preheat-complete")
            if c == s && none && e["comment"] != "定时预约完成" =>
        {
            ("0000783E", "0000507A", "预热完成")
        }
        ("water-purifier", "auto-clean-complete") if c == s && none => {
            ("00007821", "000050BB", "自动冲洗完成")
        }
        _ => return None,
    };
    let kind = if s == "router" && n != "device-long-time-inactive" {
        Kind::Router
    } else if matches!(s, "ai-detection" | "smart-care" | "virtual-fence") {
        Kind::Camera
    } else {
        Kind::Event
    };
    (standard_code(svc, sc) && standard_code(e, ec)).then_some((label, kind))
}

// A free-form identity-id is not a classification. Only declared enum
// choices get separate switches, checked again on receipt by the MQTT decoder.
pub(super) fn detections(s: &Value, e: &Value) -> Vec<Signal> {
    let (Some(siid), Some(i), [arg]) = (iid(s), iid(e), list(e, "arguments")) else {
        return vec![];
    };
    let Some(piid) = arg
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id > 0)
    else {
        return vec![];
    };
    if !standard_code(s, "000078C8")
        || !standard_code(e, "000050FB")
        || !field(s, arg, "event-type", "000004B3")
    {
        return vec![];
    }
    let Some(p) = unique(s, "properties", piid) else {
        return vec![];
    };
    if p["format"] != "uint8" {
        return vec![];
    }
    let mut out = vec![];
    for (code, desc, label) in [
        (1, "Quilt No Cover", "被子未盖好"),
        (3, "All People Leave", "所有人已离开检测区域"),
        (4, "Pet Fence In", "宠物进入围栏"),
        (5, "Pet Fence Out", "宠物离开围栏"),
        (6, "Baby Fence In", "宝宝进入围栏"),
        (7, "Baby Fence Out", "宝宝离开围栏"),
        (8, "Warning Area Invasion", "警戒区域入侵"),
    ] {
        let mut entries = list(p, "value-list")
            .iter()
            .filter(|r| r["value"] == code || r["description"] == desc);
        if let (Some(row), None) = (entries.next(), entries.next()) {
            if row["value"] == code && row["description"] == desc {
                let mut item = signal(siid, i, &format!("event.{code}"), label, Kind::Camera);
                item.event_routes.push(Route {
                    siid,
                    eiid: i,
                    filter: Some((piid, code)),
                });
                out.push(item)
            }
        }
    }
    out
}
