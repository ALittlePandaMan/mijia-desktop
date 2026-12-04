use super::{
    invalid,
    package::{identifier, label, Manifest},
    Result,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Extensions {
    pub permissions: BTreeSet<Permission>,
    pub settings: Vec<Setting>,
    pub actions: Vec<Action>,
    pub icon: Option<String>,
    pub views: BTreeMap<String, DeviceView>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    Hid,
    BluetoothStatus,
    Https,
    HomeRead,
    HomeWrite,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub id: String,
    pub label: String,
    #[serde(flatten)]
    pub spec: Field,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Field {
    Toggle {
        default: bool,
    },
    Number {
        default: i32,
        min: i32,
        max: i32,
        step: u32,
    },
    Choice {
        default: String,
        options: Vec<String>,
    },
    Text {
        default: String,
    },
    Secret {},
}
impl Field {
    pub fn default_value(&self) -> Value {
        match self {
            Self::Toggle { default } => (*default).into(),
            Self::Number { default, .. } => (*default).into(),
            Self::Choice { default, .. } | Self::Text { default } => default.clone().into(),
            Self::Secret {} => Value::Null,
        }
    }
    pub fn accepts(&self, value: &Value) -> bool {
        match self {
            Self::Toggle { .. } => value.is_boolean(),
            Self::Number { min, max, step, .. } => value.as_i64().is_some_and(|n| {
                n >= i64::from(*min)
                    && n <= i64::from(*max)
                    && *step > 0
                    && (n - i64::from(*min)) % i64::from(*step) == 0
            }),
            Self::Choice { options, .. } => value.as_str().is_some_and(|s| {
                !options.is_empty()
                    && options.len() <= 32
                    && options.iter().all(|v| label(v, 72))
                    && options.iter().collect::<BTreeSet<_>>().len() == options.len()
                    && options.iter().any(|v| v == s)
            }),
            Self::Text { .. } => value
                .as_str()
                .is_some_and(|s| s.len() <= 512 && !s.chars().any(char::is_control)),
            Self::Secret {} => value.is_null(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(flatten)]
    pub operation: ActionKind,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ActionKind {
    Local {},
    Http {
        url: String,
        method: Method,
        #[serde(default)]
        bearer: Option<String>,
    },
    HomeRead {},
    HomeWrite {
        value: Value,
    },
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum Method {
    GET,
    POST,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceView {
    pub image: Option<String>,
    pub connection: Option<String>,
    pub online: Option<Value>,
    pub battery: Option<String>,
    pub summary: Vec<String>,
    pub readiness: Option<String>,
    pub sections: Vec<Section>,
    pub rules: BTreeMap<String, Rule>,
    pub stages: Option<Stages>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stages {
    pub active: String,
    pub count: Option<String>,
    pub remove: Option<String>,
    pub slots: Vec<String>,
    pub value: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    pub source: String,
    pub allowed: Vec<Value>,
    #[serde(default)]
    pub scoped: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Section {
    pub title: Option<String>,
    pub items: Vec<Widget>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Widget {
    pub kind: WidgetKind,
    pub controls: Vec<String>,
    pub scale: Option<f64>,
    pub suffix: Option<String>,
    pub quick_step: Option<u32>,
    pub minimum: Option<i32>,
    pub off_label: Option<String>,
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
    #[serde(default)]
    pub omit: Vec<i32>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetKind {
    Control,
    Range,
    Brightness,
    Discrete,
    Choices,
    Switches,
    Rate,
    Stages,
    Stepper,
    Sleep,
    Hidden,
}

pub fn asset_path(path: &str) -> bool {
    path.strip_prefix("assets/")
        .and_then(|s| s.rsplit_once('.'))
        .is_some_and(|(name, ext)| {
            identifier(name) && !name.contains('.') && matches!(ext, "webp" | "png")
        })
}
impl Extensions {
    pub fn assets(&self) -> BTreeSet<&str> {
        self.icon
            .as_deref()
            .into_iter()
            .chain(self.views.values().filter_map(|v| v.image.as_deref()))
            .collect()
    }
    pub fn validate(&self, m: &Manifest) -> Result<()> {
        if self.assets().iter().any(|s| !asset_path(s)) || self.assets().len() > 192 {
            return Err(invalid("extensions 的图片路径无效。"));
        }
        let needs = |p| self.permissions.contains(&p);
        if (!m.devices.is_empty() && !needs(Permission::Hid))
            || (m.devices.iter().any(|d| !d.bluetooth_names.is_empty())
                && !needs(Permission::BluetoothStatus))
        {
            return Err(invalid("extensions.permissions 缺少设备权限。"));
        }
        if self.settings.len() > 32
            || self.actions.len() > 32
            || (m.devices.is_empty() && self.settings.is_empty() && self.actions.is_empty())
        {
            return Err(invalid("extensions 的配置或操作数量无效。"));
        }
        let mut keys = BTreeSet::new();
        for (i, s) in self.settings.iter().enumerate() {
            if !identifier(&s.id)
                || !keys.insert(&s.id)
                || !label(&s.label, 72)
                || !s.spec.accepts(&s.spec.default_value())
            {
                return Err(invalid(&format!(
                    "extensions.settings[{i}] 的字段或默认值无效。"
                )));
            }
        }
        keys.clear();
        for (i, a) in self.actions.iter().enumerate() {
            let allowed = match &a.operation {
                ActionKind::Local {} => true,
                ActionKind::HomeRead {} => needs(Permission::HomeRead),
                ActionKind::HomeWrite { value } => {
                    needs(Permission::HomeWrite)
                        && (value.is_boolean()
                            || value.is_number()
                            || value.as_str().is_some_and(|s| label(s, 128)))
                }
                ActionKind::Http { url, bearer, .. } => {
                    needs(Permission::Https)
                        && url.len() <= 1024
                        && url::Url::parse(url).is_ok_and(|u| {
                            u.scheme() == "https"
                                && u.username().is_empty()
                                && u.password().is_none()
                                && u.fragment().is_none()
                                && matches!(u.host(), Some(url::Host::Domain(_)))
                        })
                        && bearer.as_ref().is_none_or(|id| {
                            self.settings
                                .iter()
                                .any(|s| s.id == *id && matches!(s.spec, Field::Secret {}))
                        })
                }
            };
            if !allowed || !identifier(&a.id) || !keys.insert(&a.id) || !label(&a.label, 72) {
                return Err(invalid(&format!(
                    "extensions.actions[{i}] 的操作或权限无效。"
                )));
            }
        }
        for (model, view) in &self.views {
            let Some(d) = m.devices.iter().find(|d| d.id == *model) else {
                return Err(invalid("extensions.views 引用了未知型号。"));
            };
            let known = |key: &String| d.controls.iter().any(|c| c.id == *key);
            let invalid_view = || invalid(&format!("extensions.views.{model} 的控件绑定无效。"));
            if !view
                .summary
                .iter()
                .chain(&view.battery)
                .chain(&view.connection)
                .chain(&view.readiness)
                .all(known)
                || view.connection.is_some() != view.online.is_some()
                || view.summary.len() > 32
                || view.sections.len() > 32
            {
                return Err(invalid_view());
            }
            for (key, rule) in &view.rules {
                if !known(key)
                    || !known(&rule.source)
                    || rule.allowed.is_empty()
                    || rule.allowed.len() > 32
                {
                    return Err(invalid_view());
                }
                let source = d.controls.iter().find(|c| c.id == rule.source).unwrap();
                if !rule.allowed.iter().all(|v| source.accepts(v)) {
                    return Err(invalid_view());
                }
                let mut seen = BTreeSet::new();
                let mut next = key;
                while let Some(r) = view.rules.get(next) {
                    if !seen.insert(next) {
                        return Err(invalid_view());
                    }
                    next = &r.source;
                }
            }
            if let Some(s) = &view.stages {
                if s.slots.is_empty()
                    || s.slots.len() > 32
                    || !s
                        .slots
                        .iter()
                        .chain([&s.active, &s.value])
                        .chain(&s.remove)
                        .chain(&s.count)
                        .all(known)
                {
                    return Err(invalid_view());
                }
            }
            let mut used = BTreeSet::new();
            for section in &view.sections {
                if section.title.as_ref().is_some_and(|s| !label(s, 72)) || section.items.len() > 32
                {
                    return Err(invalid_view());
                }
                for w in &section.items {
                    use super::package::Kind;
                    let kinds = w
                        .controls
                        .iter()
                        .filter_map(|id| d.controls.iter().find(|c| &c.id == id).map(|c| c.kind))
                        .collect::<Vec<_>>();
                    let valid_kind = match w.kind {
                        WidgetKind::Control => kinds.len() == 1,
                        WidgetKind::Rate | WidgetKind::Choices => kinds == [Kind::Enum],
                        WidgetKind::Stages => {
                            kinds == [Kind::Enum]
                                && view
                                    .stages
                                    .as_ref()
                                    .is_some_and(|s| w.controls.first() == Some(&s.active))
                        }
                        WidgetKind::Stepper => kinds == [Kind::Range],
                        WidgetKind::Sleep => matches!(
                            kinds.as_slice(),
                            [Kind::Enum | Kind::Range] | [Kind::Enum | Kind::Range, Kind::Switch]
                        ),
                        WidgetKind::Range | WidgetKind::Brightness | WidgetKind::Discrete => {
                            matches!(kinds.as_slice(), [Kind::Range | Kind::Enum])
                        }
                        WidgetKind::Switches => kinds.iter().all(|k| *k == Kind::Switch),
                        WidgetKind::Hidden => true,
                    };
                    if !valid_kind
                        || w.controls.is_empty()
                        || !w.controls.iter().all(|k| known(k) && used.insert(k))
                        || w.scale
                            .is_some_and(|s| !s.is_finite() || s <= 0.0 || s > 10000.0)
                        || w.quick_step == Some(0)
                        || w.suffix.as_ref().is_some_and(|s| s.len() > 32)
                        || w.off_label.as_ref().is_some_and(|s| !label(s, 72))
                        || w.icons.len() > 32
                        || w.icons.values().any(|s| !identifier(s))
                        || w.omit.len() > 32
                    {
                        return Err(invalid_view());
                    }
                }
            }
        }
        Ok(())
    }
}

/// Serde flattens the tagged field into its enclosing object. Check the original keys
/// so ignored fields cannot imply a permission that the runtime does not implement.
pub(super) fn validate_members(ext: &Value) -> Result<()> {
    for group in ["settings", "actions"] {
        for (index, item) in ext[group].as_array().into_iter().flatten().enumerate() {
            let extras: &[&str] = match (group, item["kind"].as_str()) {
                ("settings", Some("text" | "toggle")) => &["default"],
                ("settings", Some("choice")) => &["default", "options"],
                ("settings", Some("number")) => &["min", "max", "step", "default"],
                ("actions", Some("http")) => &["url", "method", "bearer"],
                ("actions", Some("homeWrite")) => &["value"],
                _ => &[],
            };
            if item.as_object().is_none_or(|obj| {
                obj.keys().any(|k| {
                    !["kind", "id", "label"].contains(&k.as_str()) && !extras.contains(&k.as_str())
                })
            }) {
                return Err(invalid(&format!(
                    "extensions.{group}[{index}] 包含未声明的字段。"
                )));
            }
        }
    }
    Ok(())
}
