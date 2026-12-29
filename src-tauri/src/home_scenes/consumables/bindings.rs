use super::*;
use crate::models::Service;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum Kind {
    Battery,
    Filter,
    PhysicalFilter,
    BiochemicalFilter,
    Composite,
    Ro,
    Hepa,
    MainBrush,
    SideBrush,
    Brush,
    Roller,
    Mop,
    DustBag,
    Detergent,
    CottonFilter,
    HchoFilter,
    MosquitoFilter,
    FreshAirFilter,
    IfdFilter,
    Sterilizer,
    SilverIon,
    BrushHead,
    Scraper,
    LaundryDetergent,
    Softener,
    Rinse,
    DishLiquid,
    PreFilter,
    StaticFilter,
    OzoneFilter,
    PacFilter,
    CtoFilter,
    Sponge,
    DustFilter,
    DishSalt,
    SpecialDetergent,
    Foam,
    GarbageBag,
    CatLitter,
    Deodorant,
    Fragrance,
    Repellent,
    RepellentLiquid,
    Desiccant,
    Cartridge,
}
impl Kind {
    pub(super) fn filter(self) -> bool {
        matches!(
            self,
            Self::Filter
                | Self::PhysicalFilter
                | Self::BiochemicalFilter
                | Self::Composite
                | Self::Ro
                | Self::Hepa
                | Self::PreFilter
                | Self::StaticFilter
                | Self::OzoneFilter
                | Self::PacFilter
                | Self::CtoFilter
                | Self::DustFilter
                | Self::Sponge
                | Self::HchoFilter
                | Self::CottonFilter
                | Self::MosquitoFilter
                | Self::FreshAirFilter
                | Self::IfdFilter
        )
    }
    pub(super) fn label(self) -> &'static str {
        use Kind::*;
        match self {
            Battery => "电池",
            Filter => "滤芯",
            PhysicalFilter => "物理滤芯",
            BiochemicalFilter => "生化滤芯",
            Composite => "复合滤芯",
            Ro => "RO 滤芯",
            Hepa => "HEPA 滤网",
            MainBrush => "主刷",
            SideBrush => "边刷",
            Brush => "清洁刷",
            Roller => "滚刷",
            Mop => "拖布",
            DustBag => "尘袋",
            Detergent => "清洁液",
            CottonFilter => "过滤棉",
            HchoFilter => "除醛滤芯",
            MosquitoFilter => "驱蚊滤网",
            FreshAirFilter => "新风滤芯",
            IfdFilter => "IFD 滤芯",
            Sterilizer => "除菌模块",
            SilverIon => "银离子模块",
            BrushHead => "刷头",
            Scraper => "刮条",
            LaundryDetergent => "洗涤剂",
            Softener => "柔顺剂",
            Rinse => "漂洗剂",
            DishLiquid => "洗碗液",
            PreFilter => "初效滤网",
            StaticFilter => "静电除尘滤网",
            OzoneFilter => "除臭氧滤网",
            PacFilter => "PAC 滤芯",
            CtoFilter => "CTO 滤芯",
            Sponge => "过滤海绵",
            DustFilter => "尘盒滤网",
            DishSalt => "软化盐",
            SpecialDetergent => "专用剂",
            Foam => "泡沫液",
            GarbageBag => "垃圾袋",
            CatLitter => "猫砂",
            Deodorant => "除臭剂",
            Fragrance => "香液",
            Repellent => "防蚊片",
            RepellentLiquid => "蚊香液",
            Desiccant => "干燥剂",
            Cartridge => "墨盒",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub(super) enum Unit {
    Percent,
    Days,
    Hours,
    Minutes,
    Liters,
    State,
}
pub(super) struct Slot {
    pub kind: Kind,
    pub reading: Option<Reading>,
    pub fields: Vec<(Property, Unit)>,
    pub percent_gate: Option<(Property, Option<bool>)>,
    pub hide_unread: bool,
}

fn battery_state(label: &str) -> Option<Status> {
    match label.to_ascii_lowercase().as_str() {
        "fully" | "full" | "normal" | "normal-power" | "high" => Some(Status::Enough),
        "low" | "low-power" | "low battery" => Some(Status::Low),
        "exhausted" | "empty" => Some(Status::Empty),
        _ => None,
    }
}

fn supply_state(label: &str) -> Option<Status> {
    match label {
        "Low" | "Lack" => Some(Status::Low),
        "Normal" | "Sufficient" => Some(Status::Enough),
        _ => None,
    }
}

fn filter_screen_state(p: &Property, label: &str) -> Option<Status> {
    let has_clean = p
        .value_list
        .as_deref()
        .is_some_and(|list| list.iter().any(|row| row.description == "Clean"));
    match label {
        "Clean" => Some(Status::Enough),
        "Slightly Dirty And Blocked" => Some(Status::Low),
        "Dirty And Blocked" | "Blocking" => Some(Status::Empty),
        "Not Blocked" if !has_clean => Some(Status::Enough),
        _ => None,
    }
}

fn filter_screen_enum(p: &Property, raw: Option<&Value>) -> bool {
    let Some(labels) = &p.value_list else {
        return false;
    };
    let has_clean = labels.iter().any(|row| row.description == "Clean");
    let mut enough = false;
    let mut dirty = false;
    for (i, row) in labels.iter().enumerate() {
        if row.value.as_i64().is_none()
            || labels[..i]
                .iter()
                .any(|v| spec::values_equal(&v.value, &row.value))
        {
            return false;
        }
        let comment = raw
            .and_then(|v| v["value-list"].as_array())
            .and_then(|list| list.iter().find(|entry| entry["value"] == row.value))
            .and_then(|entry| entry["comment"].as_str())
            .or(row.localized_description.as_deref())
            .unwrap_or("")
            .trim();
        match row.description.as_str() {
            "Not Handled" if has_clean && matches!(comment, "" | "不处理") => {}
            "Not Blocked" if has_clean && matches!(comment, "" | "不处理") => {}
            "Not Blocked"
                if !has_clean && matches!(comment, "" | "未堵" | "正常" | "滤网干净") =>
            {
                enough = true
            }
            "Clean" if matches!(comment, "" | "Clean" | "滤网干净" | "干净" | "正常") => {
                enough = true
            }
            "Slightly Dirty And Blocked"
                if matches!(
                    comment,
                    "" | "Slightly Dirty And Blocked" | "滤网轻微脏堵" | "轻微脏堵"
                ) =>
            {
                dirty = true
            }
            "Dirty And Blocked" | "Blocking"
                if matches!(
                    comment,
                    "" | "Dirty And Blocked" | "Blocking" | "滤网脏堵" | "脏堵"
                ) =>
            {
                dirty = true
            }
            _ => return false,
        }
    }
    enough && dirty
}

// Code 1 can mean either Low or Normal, even within the same category.
// Reject ambiguous codes and translations that contradict the published enum.
fn supply_enum(p: &Property, raw: Option<&Value>) -> bool {
    let Some(labels) = &p.value_list else {
        return false;
    };
    let mut low = false;
    let mut enough = false;
    for (i, row) in labels.iter().enumerate() {
        if row.value.as_i64().is_none()
            || labels[..i]
                .iter()
                .any(|v| spec::values_equal(&v.value, &row.value))
        {
            return false;
        }
        let comment = raw
            .and_then(|v| v["value-list"].as_array())
            .and_then(|list| list.iter().find(|entry| entry["value"] == row.value))
            .and_then(|entry| entry["comment"].as_str())
            .or(row.localized_description.as_deref())
            .unwrap_or("")
            .trim();
        match supply_state(&row.description) {
            Some(Status::Low)
                if matches!(
                    comment,
                    "" | "Low" | "Lack" | "余量低" | "低" | "缺液" | "不足" | "缺盐"
                ) =>
            {
                low = true
            }
            Some(Status::Enough)
                if matches!(
                    comment,
                    "" | "Normal" | "Sufficient" | "余量正常" | "正常" | "不缺液" | "充足"
                ) =>
            {
                enough = true
            }
            None if row.description == "None" => (),
            _ => return false,
        }
    }
    low && enough
}

fn level_property(p: &Property) -> bool {
    matches!(
        p.name.as_str(),
        "detergent-left-level"
            | "rinse-left-level"
            | "fabric-softener-left-level"
            | "specialized-detergent-left-level"
            | "water-softener-left-level"
    )
}

pub(super) fn reading(
    p: &Property,
    unit: Unit,
    v: &Value,
    source: Source,
    updated_at: Option<u64>,
) -> Option<Reading> {
    spec::validate_value(p, v).ok()?;
    let (value, status) = if unit == Unit::State {
        let label = p
            .value_list
            .as_ref()?
            .iter()
            .find(|row| spec::values_equal(&row.value, v))?;
        let status = if level_property(p) {
            supply_state(&label.description)?
        } else if p.name == "filter-screen-status" {
            filter_screen_state(p, &label.description)?
        } else {
            battery_state(&label.description)?
        };
        (None, Some(status))
    } else {
        let n = v.as_f64()?;
        if n < 0. || !n.is_finite() || unit == Unit::Percent && n > 100. {
            return None;
        }
        (Some(n), None)
    };
    Some(Reading {
        value,
        status,
        unit,
        source,
        updated_at,
    })
}

const DISPOSABLE_BATTERY_CATEGORIES: &[&str] = &[
    "smoke-sensor",
    "motion-sensor",
    "occupancy-sensor",
    "magnet-sensor",
    "submersion-sensor",
    "illumination-sensor",
    "vibration-sensor",
    "pressure-sensor",
    "temperature-humidity-sensor",
    "remote-control",
    "safe-box",
    "clock",
    "mosquito-dispeller",
];

// Categories whose legacy Zigbee/BLE models often omit a MIoT battery service
// even though Xiaomi's household consumable API tracks their replaceable cell.
// Excludes occupancy-sensor because mains-powered radar units also omit battery.
const CLOUD_ONLY_DISPOSABLE_CATEGORIES: &[&str] = &[
    "smoke-sensor",
    "motion-sensor",
    "magnet-sensor",
    "submersion-sensor",
    "illumination-sensor",
    "vibration-sensor",
    "pressure-sensor",
    "temperature-humidity-sensor",
    "remote-control",
    "safe-box",
];

fn known_rechargeable_model(model: &str) -> bool {
    matches!(model, "trony.sensor_ht.lvws01")
}

fn is_battery_service(s: &Service) -> bool {
    matches!(
        s.name.as_str(),
        "battery" | "single-use-battery" | "ble-battery" | "battery-service"
    )
}

fn charge_field(p: &Property) -> bool {
    matches!(
        p.name.as_str(),
        "charging-state"
            | "charge-progress"
            | "charging-status"
            | "charge-state"
            | "battery-cycle-count"
            | "battery-health"
    ) || p.name.contains("charg")
}

fn raw_service<'a>(raw: Option<&'a Value>, siid: u32) -> Option<&'a Value> {
    raw?["services"]
        .as_array()?
        .iter()
        .find(|v| v["iid"] == siid)
}

fn rechargeable_text(description: &str, comment: &str) -> bool {
    let lower = description.to_ascii_lowercase();
    comment.contains("充电")
        || comment.contains("锂")
        || comment.contains("猫眼")
        || comment.contains("太阳能")
        || comment.contains("光伏")
        || lower.contains("lithium")
        || lower.contains("recharge")
        || lower.contains("charge")
}

fn service_is_rechargeable(s: &Service, raw_svc: Option<&Value>) -> bool {
    let comment = raw_svc
        .and_then(|v| v["comment"].as_str())
        .unwrap_or_default();
    if rechargeable_text(&s.description, comment) {
        return true;
    }
    if s.properties.iter().any(charge_field)
        || s.actions.iter().any(|a| a.name.contains("charg"))
        || s.events.iter().any(|e| e.name.contains("charg"))
    {
        return true;
    }
    raw_svc
        .and_then(|v| v["properties"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|p| p["comment"].as_str())
        .any(|c| c.contains("充电状态") || c.contains("充电进度") || c.contains("充电电池"))
}

fn device_has_external_charge_signal(panel: &DevicePanel, raw: Option<&Value>) -> bool {
    panel
        .services
        .iter()
        .filter(|s| !is_battery_service(s))
        .any(|s| {
            let raw_svc = raw_service(raw, s.siid);
            s.properties.iter().any(charge_field)
                || s.actions.iter().any(|a| a.name.contains("charg"))
                || s.events.iter().any(|e| e.name.contains("charg"))
                || raw_svc
                    .and_then(|v| v["properties"].as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p["comment"].as_str())
                    .any(|c| c.contains("充电状态") || c.contains("充电进度"))
        })
}

fn explicit_disposable_service(s: &Service, raw_svc: Option<&Value>) -> bool {
    let comment = raw_svc
        .and_then(|v| v["comment"].as_str())
        .unwrap_or_default()
        .trim();
    if s.description.eq_ignore_ascii_case("Dry Battery") {
        return true;
    }
    if comment.contains("干电池")
        || comment.contains("纽扣电池")
        || comment.contains("一次性电池")
    {
        return true;
    }
    // Some published BLE remotes declare single-use-battery but label the
    // service as rechargeable in Chinese comments. Require a non-empty verified
    // comment (already cleared by service_is_rechargeable) before trusting it.
    s.name == "single-use-battery" && !comment.is_empty()
}

fn lock_dry_battery_bank(panel: &DevicePanel, current: &Service, raw: Option<&Value>) -> bool {
    let has_video = panel
        .services
        .iter()
        .any(|s| matches!(s.name.as_str(), "video-doorbell" | "p2p-stream"));
    let has_other_rechargeable_bank = panel
        .services
        .iter()
        .filter(|s| s.siid != current.siid && is_battery_service(s))
        .any(|s| service_is_rechargeable(s, raw_service(raw, s.siid)));
    has_other_rechargeable_bank || !has_video
}

fn battery(
    d: &Device,
    panel: &DevicePanel,
    s: &Service,
    p: &Property,
    raw: Option<&Value>,
    raw_svc: Option<&Value>,
    category: &str,
) -> bool {
    if known_rechargeable_model(&d.model)
        || service_is_rechargeable(s, raw_svc)
        || device_has_external_charge_signal(panel, raw)
    {
        return false;
    }
    if p.name == "battery-level" && cgllc_cell(d, panel, s, p) {
        return true;
    }
    if explicit_disposable_service(s, raw_svc) {
        return true;
    }
    // Without the raw spec we cannot verify Chinese service comments such as
    // "充电电池" or "猫眼电池" that distinguish rechargeable variants within
    // otherwise disposable categories.
    if raw_svc.is_none() {
        return false;
    }
    if category == "lock" {
        return lock_dry_battery_bank(panel, s, raw);
    }
    DISPOSABLE_BATTERY_CATEGORIES.contains(&category)
}

pub(super) fn allows_cloud_battery(
    d: &Device,
    panel: &DevicePanel,
    raw: Option<&Value>,
) -> bool {
    if !eligible(d)
        || panel.route_did.is_some()
        || panel.did != d.did
        || panel.model != d.model
        || panel.unsupported_reason.is_some()
        || (d.spec_type.is_some() && d.spec_type != panel.spec_type)
        || known_rechargeable_model(&d.model)
    {
        return false;
    }
    let Some(spec_type) = panel.spec_type.as_deref().and_then(|t| {
        t.strip_prefix("urn:miot-spec-v2:device:")
            .or_else(|| t.strip_prefix("urn:miot-spec-v3:device:"))
    }) else {
        return false;
    };
    let category = spec_type.split(':').next().unwrap_or_default();
    let raw = raw.filter(|r| r["type"].as_str() == panel.spec_type.as_deref());
    if raw.is_none() || device_has_external_charge_signal(panel, raw) {
        return false;
    }
    let battery_services: Vec<_> = panel
        .services
        .iter()
        .filter(|s| is_battery_service(s))
        .collect();
    if battery_services.is_empty() {
        return CLOUD_ONLY_DISPOSABLE_CATEGORIES.contains(&category);
    }
    battery_services.iter().any(|s| {
        let raw_svc = raw_service(raw, s.siid);
        if service_is_rechargeable(s, raw_svc) {
            return false;
        }
        if explicit_disposable_service(s, raw_svc) {
            return true;
        }
        if category == "lock" {
            return lock_dry_battery_bank(panel, s, raw);
        }
        DISPOSABLE_BATTERY_CATEGORIES.contains(&category)
    })
}

// Only the verified disposable-cell variants. Two older revisions put
// battery-level on the sensor itself instead of a battery service.
fn cgllc_cell(d: &Device, panel: &DevicePanel, s: &Service, p: &Property) -> bool {
    let Some(model) = d.model.strip_prefix("cgllc.sensor_ht.") else {
        return false;
    };
    let address = match model {
        "cgdk3" | "cgg3" => ("battery", 3, 1003),
        "dk2" | "qpg1" => ("temperature-humidity-sensor", 2, 3),
        _ => return false,
    };
    (s.name.as_str(), s.siid, p.piid) == address
        && p.format == "uint8"
        && panel.spec_type.as_ref().is_some_and(|t| {
            t == &format!(
                "urn:miot-spec-v2:device:temperature-humidity-sensor:0000A00A:cgllc-{model}:1"
            )
        })
}

fn binding(
    d: &Device,
    panel: &DevicePanel,
    s: &Service,
    p: &Property,
    raw_doc: Option<&Value>,
    raw_svc: Option<&Value>,
    raw: Option<&Value>,
    service_comment: &str,
    category: &str,
) -> Option<(Kind, Unit)> {
    use Kind::*;
    use Unit::*;
    let comment = raw
        .and_then(|v| v["comment"].as_str())
        .unwrap_or_default()
        .trim();
    let cleaner = matches!(category, "vacuum" | "vacuum-cleaner" | "mopping-machine");
    // Two published MIoT specs erroneously tag read-only remaining levels with "write"
    // (e.g. zimi.mosq.v2 battery-level, xiaomi.diffuser.xwcztx fragrance-liquid-left-level).
    // Consumables only ever perform datasource=3 cache reads, never writes.
    let allow_writable_level = matches!(
        (category, s.name.as_str(), p.name.as_str()),
        ("mosquito-dispeller", "battery", "battery-level")
            | (
                "diffuser",
                "fragrance-liquid-management",
                "fragrance-liquid-left-level"
            )
    );
    if p.unsupported_reason.is_some()
        || !p.access.iter().any(|v| v == "read")
        || (p.access.iter().any(|v| v == "write") && !allow_writable_level)
        || !matches!(
            p.format.as_str(),
            "int8" | "int16" | "int32" | "uint8" | "uint16" | "uint32" | "float" | "double"
        )
        || comment.contains("耗时")
        || comment.contains("是否")
        || comment.contains("已用")
    {
        return None;
    }
    let mut remaining = false;
    let kind = match (s.name.as_str(), p.name.as_str()) {
        ("temperature-humidity-sensor", "battery-level")
            if cgllc_cell(d, panel, s, p)
                && !service_comment.contains("充电")
                && !s.properties.iter().any(charge_field) =>
        {
            Battery
        }
        ("battery" | "single-use-battery", "battery-level" | "battery-state")
        | ("ble-battery", "ble-battery-level")
            if battery(d, panel, s, p, raw_doc, raw_svc, category) =>
        {
            Battery
        }
        ("filter", "filter-life-level" | "filter-left-time" | "filter-left-flow") => {
            remaining = p.name != "filter-life-level";
            match (s.description.as_str(), service_comment.trim()) {
                ("RO Filter Service", _) | (_, "RO滤芯" | "RO反渗透滤芯") => Ro,
                (_, "物理滤芯" | "物理过滤滤芯") => PhysicalFilter,
                (_, "生化滤芯" | "生化过滤滤芯") => BiochemicalFilter,
                (_, "复合滤芯" | "PPC复合滤芯") => Composite,
                (_, "HEPA滤芯" | "HEPA滤网") => Hepa,
                ("Mosquito Repellent Filter", _) | (_, "驱蚊滤芯" | "驱蚊滤网") => {
                    MosquitoFilter
                }
                ("Formaldehyde Removal Filter", _)
                | (_, "除醛滤网" | "除醛滤芯" | "除醛除异味健康滤网" | "除醛健康滤网") => {
                    HchoFilter
                }
                ("Fresh Air Filter", _) | (_, "新风滤芯") => FreshAirFilter,
                ("Ifd Electrostatic Filter", _)
                | (
                    _,
                    "IFD滤芯" | "ifd滤芯" | "ifd静电滤芯" | "MIFD滤芯" | "MIFD健康滤网",
                ) => IfdFilter,
                (_, "尘盒滤网" | "尘盒滤芯") => DustFilter,
                _ => Filter,
            }
        }
        ("air-conditioner", "filter-screen-status") if category == "air-conditioner" => Filter,
        ("custom-service", "hchofilter-lifelevel")
            if d.model == "zhimi.airp.ja2"
                && s.siid == 9
                && p.piid == 8
                && panel.spec_type.as_deref()
                    == Some("urn:miot-spec-v2:device:air-purifier:0000A007:zhimi-ja2:1") =>
        {
            HchoFilter
        }
        ("custom", "cartridge-life")
            if category == "water-dispenser"
                && s.siid == 3
                && p.piid == 2
                && matches!(d.model.as_str(), "yimilx.ysj.ip300p" | "yimilx.ysj.ip600")
                && comment == "滤芯寿命" =>
        {
            Filter
        }
        ("filter-life" | "air-fresh-more", "filter-life")
            if category == "air-conditioner"
                && s.siid == 15
                && p.piid == 1
                && matches!(
                    d.model.as_str(),
                    "xiaomi.aircondition.c19"
                        | "xiaomi.aircondition.mt0"
                        | "xiaomi.aircondition.mt6"
                )
                && service_comment == "新风自定义"
                && comment == "滤芯寿命" =>
        {
            Filter
        }
        ("syn", "filter-life")
            if category == "air-purifier"
                && s.siid == 6
                && p.piid == 2
                && matches!(d.model.as_str(), "nwt.airp.kj02" | "nwt.airp.lusair")
                && comment == "滤芯寿命" =>
        {
            Filter
        }
        ("filter", _)
            if category == "water-purifier"
                && d.model == "roswan.waterpuri.lte01"
                && s.siid == 6 =>
        {
            match (p.piid, p.name.as_str(), comment) {
                (3, "filter-pac", "PAC滤芯剩余寿命") => PacFilter,
                (4, "filter-ro", "RO滤芯剩余寿命") => Ro,
                (5, "filter-cto", "CTO滤芯剩余寿命") => CtoFilter,
                _ => return None,
            }
        }
        ("viomi-air-purifier", _)
            if category == "air-purifier"
                && s.siid == 7
                && matches!(
                    d.model.as_str(),
                    "viomi.airp.v3" | "viomi.airpurifier.v1" | "viomi.airpurifier.v2"
                ) =>
        {
            remaining = p.name.ends_with("-time");
            match (p.piid, p.name.as_str()) {
                (1, "strainer-a-life") | (2, "strainer-a-time")
                    if comment.starts_with("复合滤网剩余寿命") =>
                {
                    Composite
                }
                (1, "strainer-a-life") | (2, "strainer-a-time")
                    if comment.starts_with("初效过滤网剩余寿命") =>
                {
                    PreFilter
                }
                (3, "strainer-b-life") | (4, "strainer-b-time")
                    if comment.starts_with("静电除尘滤网剩余寿命") =>
                {
                    StaticFilter
                }
                (5, "strainer-c-life") | (6, "strainer-c-time")
                    if comment.starts_with("除臭氧滤网剩余寿命") =>
                {
                    OzoneFilter
                }
                (7, "strainer-d-life") if comment.starts_with("复合HEPA剩余寿命") => Hepa,
                _ => return None,
            }
        }
        ("mosquito-repellent", "mosquito-life")
            if category == "air-conditioner" && comment == "驱蚊滤网剩余" =>
        {
            MosquitoFilter
        }
        ("custom-service", "hchofilter-left-time")
            if d.model == "zhimi.airp.ja2"
                && s.siid == 9
                && p.piid == 10
                && p.unit.as_deref() == Some("days")
                && panel.spec_type.as_deref()
                    == Some("urn:miot-spec-v2:device:air-purifier:0000A007:zhimi-ja2:1") =>
        {
            HchoFilter
        }
        ("detergent-management", "detergent-left-level") if category == "washer" => {
            LaundryDetergent
        }
        ("fabric-softener-management", "fabric-softener-left-level") if category == "washer" => {
            Softener
        }
        ("water-softener-management", "water-softener-left-level")
            if category == "dishwasher"
                || (category == "water-heater"
                    && d.model == "xiaomi.waterheater.ym20"
                    && (s.siid, p.piid) == (5, 1)
                    && service_comment == "软水盐管理") =>
        {
            DishSalt
        }
        ("specialized-detergent-management", "specialized-detergent-left-level")
            if category == "washer" =>
        {
            SpecialDetergent
        }
        ("detergent-management", "detergent-left-level")
            if category == "toilet" && service_comment.contains("泡沫液") =>
        {
            Foam
        }
        ("garbage-bag", "garbage-bag-left-level") if category == "garbage-can" => GarbageBag,
        ("cat-litter", "cat-litter-left-level") if category == "cat-litter-box" => CatLitter,
        ("deodorant", "deodorant-left-level" | "deodorant-left-time")
            if category == "cat-litter-box" =>
        {
            remaining = p.name == "deodorant-left-time";
            Deodorant
        }
        ("fragrance-liquid-management", "fragrance-liquid-left-level")
            if category == "diffuser" =>
        {
            Fragrance
        }
        ("repellent", "repellent-left-level") if category == "mosquito-dispeller" => {
            if service_comment.contains("蚊香液") || comment.contains("蚊香液") {
                RepellentLiquid
            } else {
                Repellent
            }
        }
        ("repellent-liquid", "liquid-left")
            if category == "mosquito-dispeller"
                && (service_comment.contains("蚊香液") || comment.contains("蚊香液")) =>
        {
            RepellentLiquid
        }
        ("desiccant", "desiccant-left-level" | "desiccant-left-time")
            if category == "pet-feeder" =>
        {
            remaining = p.name == "desiccant-left-time";
            Desiccant
        }
        ("filter-cotton", "cotton-left-time") if category == "pet-drinking-fountain" => {
            remaining = true;
            CottonFilter
        }
        ("cartridge", "cartridge-left-level") if category == "printer" => Cartridge,
        ("rinse-management", "rinse-left-level") if category == "dishwasher" => Rinse,
        ("detergent-management", "detergent-left-level") if category == "dishwasher" => {
            match service_comment.trim() {
                "漂洗剂管理" => Rinse,
                "洗碗液管理" | "洗碗液暂代" => DishLiquid,
                _ => Detergent,
            }
        }
        ("brush-head", "brush-head-left-level")
            if matches!(category, "mopping-machine" | "toothbrush") =>
        {
            BrushHead
        }
        ("scraper-management", "scraper-left-level") if category == "mopping-machine" => Scraper,
        ("sterilizer-module", "sterilizer-module-life-level" | "sterilizer-module-left-time")
            if category == "vacuum" =>
        {
            Sterilizer
        }
        ("silver-ion", "silverion-life-level" | "silverion-life-time") if category == "vacuum" => {
            remaining = p.name == "silverion-life-time";
            SilverIon
        }
        ("cotton-filter", "cotton-filter-life-level" | "cotton-filter-left-time")
            if category == "vacuum-cleaner" =>
        {
            CottonFilter
        }
        _ if !cleaner => return None,
        ("brush-cleaner" | "side-brush-cleaner", "brush-life-level" | "brush-left-time") => {
            remaining = p.name.ends_with("-time");
            match (s.name.as_str(), s.description.as_str(), service_comment) {
                ("side-brush-cleaner", _, _)
                | (_, "Side Cleaning Brush" | "Side Brush", _)
                | (_, _, "边刷") => SideBrush,
                (_, "Main Cleaning Brush" | "Main Brush", _) | (_, _, "主刷") => MainBrush,
                (_, _, "滚刷") => Roller,
                _ if comment.starts_with("滚刷") => Roller,
                (_, _, "洗地过滤海绵") if comment.starts_with("洗地过滤海绵剩余") => {
                    Sponge
                }
                (_, _, "主刷罩刮条") if comment.starts_with("主刷罩刮条剩余") => {
                    Scraper
                }
                (_, _, t) if t.contains("传感器") || t.contains("海绵") || t.contains("刮条") => {
                    return None
                }
                _ => Brush,
            }
        }
        ("mop", "mop-life-level" | "mop-left-time")
            if s.siid == 15
                && d.model == "roidmi.vacuum.sdj60"
                && service_comment == "尘盒滤网"
                && comment.starts_with("滤芯剩余") =>
        {
            DustFilter
        }
        ("mop", "mop-life-time")
            if comment == "拖布剩余时间" && p.unit.as_deref() == Some("minutes") =>
        {
            remaining = true;
            Mop
        }
        ("mop", "mop-life-level" | "mop-left-time") if !comment.contains("滤芯") => Mop,
        ("dust-bag", "dust-bag-life-level" | "dust-bag-left-time") => DustBag,
        ("roller", "roller-life-level" | "roller-left-time") => Roller,
        ("detergent-management", "detergent-left-level" | "detergent-left-time") => Detergent,
        ("sweep", _) if s.siid == 7 => vendor(p, comment)?,
        ("viomi-vacuum", _) if s.siid == 4 => vendor(p, comment)?,
        _ => return None,
    };
    if let Some(labels) = &p.value_list {
        if level_property(p) {
            // This model reverses the Chinese and English meanings on S8.
            // Missing raw comments must not accidentally enable it.
            if d.model == "qmdq88.dishwasher.p116" && s.siid == 8 && p.piid == 1 {
                return None;
            }
            return supply_enum(p, raw).then_some((kind, State));
        }
        if p.name == "filter-screen-status" {
            return filter_screen_enum(p, raw).then_some((kind, State));
        }
        return (kind == Battery
            && labels
                .iter()
                .any(|v| battery_state(&v.description) == Some(Status::Low))
            && labels
                .iter()
                .all(|v| battery_state(&v.description).is_some()))
        .then_some((kind, State));
    }
    let range = p.value_range.as_deref()?;
    let [lo, hi, step] = range else { return None };
    if *lo > *hi || *step <= 0. {
        return None;
    }
    let unit = if let Some(rule) = crate::reading_units::correction(panel, p) {
        // The same exact-address correction or quarantine as the detail page.
        if p.name != "filter-left-time" || rule.symbol != "天" || rule.factor != 1. {
            return None;
        }
        Days
    } else if remaining || p.name.ends_with("-left-time") || p.name.ends_with("-hours") {
        match p.unit.as_deref()? {
            "hour" | "hours" => Hours,
            "days" => Days,
            "minutes" => Minutes,
            "L" if p.name == "filter-left-flow" => Liters,
            _ => return None,
        }
    } else {
        if !matches!(p.unit.as_deref(), Some("percentage" | "percent" | "%"))
            || *lo > 0.
            || !(100.0..=101.0).contains(hi)
        {
            return None;
        }
        Percent
    };
    Some((kind, unit))
}

fn vendor(p: &Property, comment: &str) -> Option<Kind> {
    match (p.piid, p.name.as_str(), comment.trim()) {
        (9, "side-brush-hours", "边刷剩余寿命小时") => Some(Kind::SideBrush),
        (11, "main-brush-hours", "主刷剩余寿命小时") => Some(Kind::MainBrush),
        (13, "hypa-hours", "海帕剩余寿命小时") => Some(Kind::Hepa),
        (15, "mop-hours", "拖布剩余寿命小时") => Some(Kind::Mop),
        (8, "side-brush-life", "边刷剩余寿命百分比") => Some(Kind::SideBrush),
        (10, "main-brush-life", "主刷剩余寿命百分比") => Some(Kind::MainBrush),
        (12, "hypa-life", "海帕剩余寿命百分比") => Some(Kind::Hepa),
        (14, "mop-life", "拖布剩余寿命百分比") => Some(Kind::Mop),
        _ => None,
    }
}

pub(super) fn compile(
    d: &Device,
    panel: &DevicePanel,
    raw: Option<&Value>,
    at: Option<u64>,
) -> Vec<Slot> {
    let mut slots = vec![];
    let mut vendor_slots = vec![];
    if !eligible(d)
        || panel.route_did.is_some()
        || panel.did != d.did
        || panel.model != d.model
        || panel.unsupported_reason.is_some()
        || d.spec_type.is_some() && d.spec_type != panel.spec_type
        || d.model.starts_with("roborock.vacuum.")
    {
        return slots;
    }
    let Some(spec_type) = panel.spec_type.as_deref().and_then(|t| {
        t.strip_prefix("urn:miot-spec-v2:device:")
            .or_else(|| t.strip_prefix("urn:miot-spec-v3:device:"))
    }) else {
        return slots;
    };
    let category = spec_type.split(':').next().unwrap_or_default();
    let raw = raw.filter(|r| r["type"].as_str() == panel.spec_type.as_deref());
    for s in &panel.services {
        if s.siid == 0 || panel.services.iter().filter(|x| x.siid == s.siid).count() != 1 {
            continue;
        }
        let service = raw.and_then(|r| {
            r["services"]
                .as_array()?
                .iter()
                .find(|v| v["iid"] == s.siid)
        });
        let service_label = service
            .and_then(|v| v["comment"].as_str())
            .unwrap_or_default();
        let mut fields = vec![];
        for p in &s.properties {
            if p.siid != s.siid
                || p.piid == 0
                || s.properties.iter().filter(|x| x.piid == p.piid).count() != 1
            {
                continue;
            }
            let raw_property = service.and_then(|v| {
                v["properties"]
                    .as_array()?
                    .iter()
                    .find(|x| x["iid"] == p.piid)
            });
            if let Some((kind, unit)) =
                binding(d, panel, s, p, raw, service, raw_property, service_label, category)
            {
                // Respect purifier::refresh's trust check: require anti-fake == false
                // before trusting lx32 percentages, reading anti-fake from cache on cold start.
                let mut percent_gate = None;
                if d.model == crate::purifier::MODEL && kind.filter() && unit == Unit::Percent {
                    let Some(gate) = s
                        .properties
                        .iter()
                        .find(|x| x.name == "anti-fake" && x.access.iter().any(|a| a == "read"))
                    else {
                        continue;
                    };
                    let state = gate
                        .value
                        .as_ref()
                        .filter(|_| gate.code == Some(0))
                        .and_then(Value::as_bool);
                    if state == Some(true) {
                        continue;
                    }
                    percent_gate = Some((gate.clone(), state));
                }
                // Several purifiers publish multiple cartridges in one service.
                // Only pair alternate units by the same explicit cartridge name.
                let pair = raw_property
                    .and_then(|v| v["comment"].as_str())
                    .filter(|_| s.name == "filter")
                    .map(|label| label.trim().replace("剩余时间", "剩余寿命"))
                    .filter(|label| label.contains("剩余寿命"));
                fields.push((kind, unit, p, pair, percent_gate))
            }
        }
        let slots = if matches!(s.name.as_str(), "sweep" | "viomi-vacuum") {
            &mut vendor_slots
        } else {
            &mut slots
        };
        // Secondary units describe the same slot only when unambiguous.
        fields.sort_by_key(|(kind, unit, p, _, _)| (kind.label(), *unit, p.piid));
        let start = slots.len();
        let mut primary = Vec::new();
        for (kind, unit, p, pair, percent_gate) in &fields {
            let (kind, unit, p) = (*kind, *unit, *p);
            let first = fields.iter().find(|v| v.0 == kind).unwrap().1;
            let index = if unit == first {
                slots.push(Slot {
                    kind,
                    fields: vec![],
                    reading: None,
                    percent_gate: percent_gate.clone(),
                    hide_unread: p.name == "filter-screen-status",
                });
                primary.push((kind, pair));
                slots.len() - 1
            } else {
                let unique = fields
                    .iter()
                    .filter(|v| v.0 == kind && (v.1 == first || v.1 == unit))
                    .count()
                    == 2;
                let matches = |k: Kind, key: &Option<String>| {
                    k == kind && (unique || pair.is_some() && key == pair)
                };
                if fields
                    .iter()
                    .filter(|v| v.1 == unit && matches(v.0, &v.3))
                    .count()
                    != 1
                {
                    continue;
                }
                let mut indices = primary
                    .iter()
                    .enumerate()
                    .filter(|(_, (k, key))| matches(*k, key));
                let Some((offset, _)) = indices.next() else {
                    continue;
                };
                if indices.next().is_some() {
                    continue;
                }
                start + offset
            };
            let slot = &mut slots[index];
            if slot.percent_gate.is_none() && percent_gate.is_some() {
                slot.percent_gate = percent_gate.clone();
            }
            if p.name != "filter-screen-status" {
                slot.hide_unread = false;
            }
            slot.fields.push((p.clone(), unit));
            let percent_allowed = unit != Unit::Percent
                || slot
                    .percent_gate
                    .as_ref()
                    .is_none_or(|(_, state)| *state == Some(false));
            if percent_allowed {
                if let Some(r) = p
                    .value
                    .as_ref()
                    .filter(|_| p.code == Some(0))
                    .and_then(|v| reading(p, unit, v, Source::Previous, at))
                {
                    slot.merge(r);
                }
                if let Some(v) = &p.last_reported {
                    if let Some(r) = reading(p, unit, &v.value, Source::Reported, v.updated_at) {
                        slot.merge(r)
                    }
                }
            }
        }
    }
    // Some cleaners publish both MIoT services and the vendor sweep
    // mirror. Prefer the standard slot regardless of service order.
    for slot in vendor_slots {
        if !slots
            .iter()
            .any(|s| s.kind == slot.kind || s.kind.filter() && slot.kind.filter())
        {
            slots.push(slot);
        }
    }
    slots
}
