//! Presentation only. Resolve names after pairing events, without changing rule IDs.
use super::{iid, list, urn, Signal};
use serde_json::Value;
use std::collections::BTreeMap;

fn text<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or_default().trim()
}

// Some compact copies of the published specs omit service descriptions. Never
// infer the role of a service from its number across models or spec versions.
fn known_part(model: &str, typ: &str, signal: &Signal) -> &'static str {
    match (model, typ, signal.siid, signal.iid) {
        ("midjd.fridge.f01", "urn:miot-spec-v2:device:fridge:0000A00F:midjd-f01:1", zone, 1) => {
            match zone {
                3 => "冷藏室",
                4 => "冷冻室",
                6 => "母婴室",
                _ => "",
            }
        }
        (
            "xiaomi.vacuum.d103cn",
            "urn:miot-spec-v2:device:vacuum:0000A006:xiaomi-d103cn:1",
            brush,
            2,
        ) => match brush {
            9 => "主刷",
            10 => "边刷",
            _ => "",
        },
        (
            "xiaomi.waterpuri.lx32",
            "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-lx32:1"
            | "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-lx32:2",
            filter,
            1,
        ) => match filter {
            3 => "复合滤芯",
            5 => "RO滤芯",
            _ => "",
        },
        _ => "",
    }
}

fn chamber(note: &str, description: &str) -> &'static str {
    match (note, description) {
        ("冷藏室", _) | (_, "Refrigerating Chamber") => "冷藏室",
        ("冷冻室", _) | (_, "Freezing Chamber") => "冷冻室",
        ("微冰鲜", _) => "微冰鲜室",
        ("变温舱", _) | (_, "Change Cabin") => "变温舱",
        ("变温室" | "变温" | "三档变温", _) | (_, "Change Chamber") => "变温室",
        ("母婴室", _) | (_, "Maternal-infant Chamber") => "母婴室",
        _ => "冰箱温区",
    }
}

fn brush(note: &str, description: &str, property: &str) -> &'static str {
    match (note, description, property) {
        ("主刷", _, _) | (_, "Main Cleaning Brush" | "Main Brush", _) | (_, _, "主刷剩余寿命") => {
            "主刷"
        }
        ("边刷", _, _) | (_, "Side Cleaning Brush" | "Side Brush", _) | (_, _, "边刷剩余寿命") => {
            "边刷"
        }
        ("滚刷", _, _) | (_, _, "滚刷剩余寿命") => "滚刷",
        ("抹布" | "拖布使用时间", _, _) => "拖布",
        ("传感器" | "传感器使用时间" | "传感器寿命", _, _) => "传感器维护周期",
        ("洗地过滤海绵", _, _) => "洗地过滤海绵",
        ("主刷罩刮条", _, _) => "主刷罩刮条",
        ("部件", _, _) => "清洁部件",
        _ => "清扫刷",
    }
}

// Only use public, recognized component names. Free-form spec comments can
// contain engineering notes and must never flow directly into a system toast.
fn filter<'a>(note: &'a str, description: &str, property: &'a str) -> &'a str {
    match property {
        "滤芯剩余寿命-高效" => return "高效滤芯",
        "滤芯剩余寿命-初效" => return "初效滤芯",
        _ => {}
    }
    let part = property
        .strip_suffix("剩余寿命")
        .or_else(|| property.strip_suffix("寿命"));
    for name in [note, part.unwrap_or_default()] {
        match name {
            "RO" | "滤芯RO" | "RO反渗透滤芯" => return "RO滤芯",
            "RO-200G反渗透滤芯" | "200G反渗透滤芯RO1" => return "200G RO滤芯",
            "RO-400G反渗透滤芯" | "RO400G反渗透滤芯" | "400G反渗透滤芯" => {
                return "400G RO滤芯"
            }
            "RO-600G反渗透滤芯" => return "600G RO滤芯",
            "RO-800G反渗透滤芯" | "RO800G反渗透滤芯" | "800G反渗透滤芯" | "800G反渗透滤芯RO2" => {
                return "800G RO滤芯"
            }
            "RO-200反渗透滤芯" => return "RO-200 滤芯",
            "RO-800反渗透滤芯" => return "RO-800 滤芯",
            "RO-1000G反渗透滤芯" => return "1000G RO滤芯",
            "RO-1200G反渗透滤芯" => return "1200G RO滤芯",
            "装修滤芯1" | "装修滤芯2" | "装修滤芯3" | "复合滤芯PPC4" => {
                return name
            }
            "抗菌除敏芯" => return "抗菌除敏滤芯",
            "高效除醛芯" => return "高效除醛滤芯",
            "多效净味芯" => return "多效净味滤芯",
            "PPC" | "复合滤芯PPC" => return "PPC复合滤芯",
            "pp棉滤芯" => return "PP棉滤芯",
            "滤芯MC" => return "MC滤芯",
            "5in1滤芯" | "5in1复合滤芯" => return "五合一滤芯",
            "滤芯1" => return "1 号滤芯",
            "滤芯2" => return "2 号滤芯",
            "RO滤芯" | "复合滤芯" | "PPC滤芯" | "PP棉滤芯" | "PPC复合滤芯" | "PCT复合滤芯"
            | "PCF复合滤芯" | "PCB复合滤芯" | "PCF滤芯" | "PCM滤芯" | "MC滤芯" | "GC滤芯"
            | "三合一滤芯" | "五合一滤芯" | "六合一滤芯" | "活性炭滤芯" | "纳米膜滤芯"
            | "第一级滤芯" | "第二级滤芯" | "第三级滤芯" | "初效滤芯" | "中效滤芯" | "高效滤芯"
            | "自洁滤芯" | "耐久滤芯" | "新风滤芯" | "加湿滤芯" | "净水滤芯" | "空气滤芯"
            | "IFD滤芯" | "MIFD滤芯" | "HEPA滤芯" | "HEPA滤网" | "碳素滤芯" | "碳素阵列"
            | "全效复合滤芯" | "碳素阵列滤芯" | "中效复合滤芯" | "甲醛滤芯" | "多效净味滤芯"
            | "高效除醛滤芯" | "抗菌除敏滤芯" | "左侧滤芯" | "右侧滤芯" | "驱蚊滤芯"
            | "物理滤材" | "生化滤材" | "物理滤芯" | "生化滤芯" | "尘盒滤网" | "干扫滤网"
            | "滤网" => return name,
            _ => {}
        }
    }
    match description {
        "Left Filter" => "左侧滤芯",
        "Right Filter" => "右侧滤芯",
        "RO Filter Service" => "RO滤芯",
        "Composite Filter Service" => "复合滤芯",
        "Three-in-one Filter Service" => "三合一滤芯",
        "Five-in-one Filter Service" => "五合一滤芯",
        "Medium Efficiency Filter" => "中效滤芯",
        "High Efficiency Filter" => "高效滤芯",
        "Fresh Air Filter" => "新风滤芯",
        _ => "滤芯",
    }
}

fn name(model: &str, typ: &str, service: &Value, signal: &Signal) -> Option<String> {
    let kind = urn(service, "service")?;
    let description = text(service, "description");
    let mut note = text(service, "comment");
    if note.is_empty()
        && matches!(
            description,
            "" | "Fridge Chamber" | "Brush Cleaner" | "Filter"
        )
    {
        note = known_part(model, typ, signal);
    }
    let label = signal.label.as_str();
    let prop = || {
        list(service, "properties")
            .iter()
            .find(|p| iid(p) == Some(signal.iid))
    };
    if kind == "fridge-chamber" {
        let zone = chamber(note, description);
        if zone == "微冰鲜室" && label == "温度" {
            let position = match text(prop()?, "comment") {
                "微冰室顶部温度" => "顶部",
                "微冰室底部温度" => "底部",
                "微冰室底后部温度" => "底部后侧",
                _ => "",
            };
            return Some(format!("{zone}{position}{label}"));
        }
        return Some(format!("{zone}{label}"));
    }
    if label == "耗材余量" || label == "拖布余量" {
        let p = prop()?;
        let comment = text(p, "comment");
        let part = match urn(p, "property")? {
            "main-brush-life-level" => "主刷",
            "side-brush-life-level" => "边刷",
            "brush-life-level" => brush(note, description, comment),
            "filter-life-level" => filter(note, description, comment),
            "repellent-left-level" if note == "防蚊片" => "防蚊片",
            "repellent-left-level" => "驱蚊剂",
            "mop-life-level"
                if model == "roidmi.vacuum.sdj60"
                    && signal.siid == 15
                    && note == "尘盒滤网"
                    && comment.starts_with("滤芯剩余") =>
            {
                "尘盒滤网"
            }
            "mop-life-level" => "拖布",
            _ => return None,
        };
        return Some(format!("{part}余量"));
    }
    let prefix = match (kind, note, description) {
        ("battery", _, _) if label == "电池异常" => return None,
        ("battery", _, _) if label == "电池耗尽" => return None,
        ("battery", _, _)
            if model == "midr.camera.bw400p"
                && signal.siid == 10
                && matches!(signal.iid, 1 | 2) =>
        {
            return Some(format!("电量低于 {}%", signal.iid * 5))
        }
        ("airer", _, _) if signal.id.contains(".fault.") => match text(prop()?, "comment") {
            "杆1故障" => "晾杆1",
            "杆2故障" => "晾杆2",
            _ => return None,
        },
        (
            "battery",
            "猫眼电池" | "锂电池" | "干电池" | "充电电池" | "副锂电池" | "上电池" | "下电池"
            | "主电池" | "副电池" | "备用电池" | "辅电池",
            _,
        ) => {
            return Some(format!(
                "{note}{}",
                if label == "低电量" {
                    "电量"
                } else {
                    "电量不足"
                }
            ));
        }
        ("washer", _, "Upper Drum") => "上筒",
        ("washer", _, "Lower Drum") => "下筒",
        ("washer", _, "Left Drum") => "左筒",
        ("washer", _, "Right Drum") => "右筒",
        ("air-fryer", "上锅" | "下锅" | "上腔" | "下腔", _) => note,
        ("detergent-management", "漂洗剂管理", _) => return Some("漂洗剂不足".into()),
        ("detergent-management", "洗碗液管理" | "洗碗液暂代", _) => {
            return Some("洗碗液不足".into())
        }
        ("ai-detection" | "virtual-fence" | "fire-smoke", "球机-仅双摄适用", _) => "球机",
        ("ai-detection" | "virtual-fence" | "fire-smoke", "枪机-仅双摄适用", _) => "枪机",
        ("video-doorbell", _, _) if label == "有人按响门铃" => {
            return Some("有人按响可视门铃".into())
        }
        ("doorbell", "门铃-wifi" | "WIFI门铃", _) | ("doorbell", _, "WiFi-doorbell") => {
            return Some("有人按响 Wi-Fi 门铃".into())
        }
        ("motion-sensor", "移动检测传感器-楼上", _) => "楼上",
        ("motion-sensor", "移动检测传感器-楼下", _) => "楼下",
        ("occupancy-sensor", "传感器整体状态" | "全局", _) => "整个检测区域",
        ("occupancy-sensor", _, "Partition Occupancy Sensor") => {
            let number = note
                .strip_prefix("区段")
                .or_else(|| note.strip_prefix("A-"))
                .or_else(|| note.strip_prefix("B-"))?;
            if !number.is_empty() && number.len() <= 2 && number.bytes().all(|b| b.is_ascii_digit())
            {
                return Some(format!("区域{}{label}", note.trim_start_matches("区段")));
            }
            return None;
        }
        ("power-consumption", _, _) => match text(prop()?, "comment") {
            "电功率16A" => "16A 插座",
            "电功率10A" => "10A 插座",
            "总功率，单位：1W" => "总",
            _ => return None,
        },
        ("environment", _, _) if label == "温度" && text(prop()?, "comment") == "室外温度" => {
            "室外"
        }
        _ => return None,
    };
    let label = if kind == "airer" {
        label.trim_start_matches("晾衣架")
    } else {
        label
    };
    Some(format!("{prefix}{label}"))
}

pub(super) fn apply(
    model: &str,
    typ: &str,
    services: &BTreeMap<u32, &Value>,
    signals: &mut [Signal],
) {
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (index, signal) in signals.iter_mut().enumerate() {
        if let Some(label) = name(model, typ, services[&signal.siid], signal) {
            signal.label = label;
        }
        groups.entry(signal.label.clone()).or_default().push(index);
    }
    // Indistinguishable channels keep separate rules. Number by numeric ID,
    // independent of wire ordering or lexicographic sorting of persisted IDs.
    for group in groups.values_mut().filter(|g| g.len() > 1) {
        group.sort_by_key(|&i| (signals[i].siid, signals[i].iid));
        for (index, &i) in group.iter().enumerate() {
            signals[i]
                .label
                .push_str(&format!("（第 {} 项）", index + 1));
        }
    }
}
