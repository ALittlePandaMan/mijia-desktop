//! Single source of truth `DeviceStateRegistry` + `PluginCardDelta(revision)` ring buffer.
//!
//! Guarantees zero drift between home cards, pinned desktop widgets, detail views, and MCP reads:
//! a single atomic lock bump updates `properties`, derives `PluginCardSnapshot` via authoritative
//! Rust `derive_card_subtitle`, increments `revision`, and appends to the 256-entry delta history.
use super::protocol::{
    derive_card_subtitle, format_card_property_value, is_valid_device_id, CardConnectionState,
    CardLargePresentationBinding, CardLargePresentationKind, CardOp, CardRenderOverride,
    DeviceCapabilityDescriptor, DevicePropertySchema, PluginCardDelta, PluginCardPatch,
    PluginCardSnapshot, PluginLargeCardState, PluginLargeReadingItem, PluginV3ErrorCode,
    PropertyValueType, PublishStatePayload, MAX_CARD_DELTA_HISTORY,
};
use crate::widget_layout::PLUGIN_CARD_PREFIX;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::RwLock,
};

pub fn format_plugin_card_id(plugin_id: &str, device_id: &str) -> String {
    format!("{PLUGIN_CARD_PREFIX}{plugin_id}:{device_id}")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRuntimeView {
    pub card_id: String,
    pub plugin_id: String,
    pub device_id: String,
    pub descriptor: DeviceCapabilityDescriptor,
    pub connection: CardConnectionState,
    pub properties: BTreeMap<String, Value>,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<PluginCardSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardSyncResponse {
    pub reset: bool,
    pub revision: u64,
    pub deltas: Vec<PluginCardDelta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards: Option<Vec<PluginCardSnapshot>>,
}

struct DeviceRecord {
    plugin_id: String,
    device_id: String,
    descriptor: DeviceCapabilityDescriptor,
    connection: CardConnectionState,
    properties: BTreeMap<String, Value>,
    card_override: Option<CardRenderOverride>,
    snapshot: Option<PluginCardSnapshot>,
    revision: u64,
}

#[derive(Default)]
struct RegistryInner {
    revision: u64,
    plugin_epochs: BTreeMap<String, u64>,
    devices: BTreeMap<String, DeviceRecord>,
    history: VecDeque<PluginCardDelta>,
}

impl RegistryInner {
    fn next_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    fn record_delta(&mut self, delta: PluginCardDelta) -> PluginCardDelta {
        if self.history.len() >= MAX_CARD_DELTA_HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(delta.clone());
        delta
    }
}

#[derive(Default)]
pub struct DeviceStateRegistry {
    inner: RwLock<RegistryInner>,
}

impl DeviceStateRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current_revision(&self) -> u64 {
        self.inner.read().unwrap().revision
    }

    pub fn set_plugin_reload_epoch(&self, plugin_id: &str, reload_epoch: u64) {
        self.inner
            .write()
            .unwrap()
            .plugin_epochs
            .insert(plugin_id.to_owned(), reload_epoch);
    }

    pub fn register_device(
        &self,
        plugin_id: &str,
        descriptor: DeviceCapabilityDescriptor,
    ) -> Result<Option<PluginCardDelta>, PluginV3ErrorCode> {
        if !is_valid_device_id(&descriptor.device_id) || descriptor.name.trim().is_empty() {
            return Err(PluginV3ErrorCode::InvalidParams);
        }
        let card_id = format_plugin_card_id(plugin_id, &descriptor.device_id);
        let mut inner = self.inner.write().unwrap();
        let revision = inner.next_revision();
        let reload_epoch = inner.plugin_epochs.get(plugin_id).copied().unwrap_or(0);
        let properties = BTreeMap::new();
        let connection = CardConnectionState::Reading;
        let snapshot = build_snapshot(
            &card_id,
            plugin_id,
            &descriptor,
            connection,
            &properties,
            None,
            reload_epoch,
            revision,
        );
        let delta = snapshot.clone().map(|card| {
            inner.record_delta(PluginCardDelta {
                from_revision: Some(revision),
                revision,
                plugin_id: plugin_id.to_owned(),
                ops: vec![CardOp::Upsert { card }],
            })
        });
        inner.devices.insert(
            card_id,
            DeviceRecord {
                plugin_id: plugin_id.to_owned(),
                device_id: descriptor.device_id.clone(),
                descriptor,
                connection,
                properties,
                card_override: None,
                snapshot,
                revision,
            },
        );
        Ok(delta)
    }

    pub fn publish_state(
        &self,
        plugin_id: &str,
        device_id: &str,
        payload: PublishStatePayload,
    ) -> Result<Option<PluginCardDelta>, PluginV3ErrorCode> {
        let card_id = format_plugin_card_id(plugin_id, device_id);
        let mut inner = self.inner.write().unwrap();

        // Validate every property against the registered schema before mutating state.
        {
            let record = inner
                .devices
                .get(&card_id)
                .ok_or(PluginV3ErrorCode::DeviceNotFound)?;
            if record.plugin_id != plugin_id {
                return Err(PluginV3ErrorCode::PermissionDenied);
            }
            if let Some(props) = &payload.properties {
                for (key, val) in props {
                    let schema = record
                        .descriptor
                        .properties
                        .get(key)
                        .ok_or(PluginV3ErrorCode::InvalidParams)?;
                    if !value_matches_schema(val, schema) {
                        return Err(PluginV3ErrorCode::InvalidParams);
                    }
                }
            }
        }

        let revision = inner.next_revision();
        let reload_epoch = inner.plugin_epochs.get(plugin_id).copied().unwrap_or(0);
        let (prev_snapshot, next_snapshot) = {
            let record = inner
                .devices
                .get_mut(&card_id)
                .ok_or(PluginV3ErrorCode::DeviceNotFound)?;
            if let Some(conn) = payload.connection {
                record.connection = conn;
            }
            if let Some(props) = payload.properties {
                for (key, val) in props {
                    record.properties.insert(key, val);
                }
            }
            if let Some(override_patch) = payload.card_override {
                let target = record.card_override.get_or_insert_with(Default::default);
                if override_patch.name.is_some() {
                    target.name = override_patch.name;
                }
                if override_patch.artwork.is_some() {
                    target.artwork = override_patch.artwork;
                }
                if override_patch.subtitle.is_some() {
                    target.subtitle = override_patch.subtitle;
                }
                if override_patch.active.is_some() {
                    target.active = override_patch.active;
                }
            }
            record.revision = revision;
            let prev = record.snapshot.clone();
            let next = build_snapshot(
                &card_id,
                plugin_id,
                &record.descriptor,
                record.connection,
                &record.properties,
                record.card_override.as_ref(),
                reload_epoch,
                revision,
            );
            record.snapshot = next.clone();
            (prev, next)
        };

        let Some(next) = next_snapshot else {
            return Ok(None);
        };
        let op = match prev_snapshot {
            Some(prev) => diff_snapshot(&prev, &next),
            None => Some(CardOp::Upsert { card: next }),
        };
        Ok(op.map(|op| {
            inner.record_delta(PluginCardDelta {
                from_revision: Some(revision),
                revision,
                plugin_id: plugin_id.to_owned(),
                ops: vec![op],
            })
        }))
    }

    pub fn remove_device(&self, plugin_id: &str, device_id: &str) -> Option<PluginCardDelta> {
        let card_id = format_plugin_card_id(plugin_id, device_id);
        let mut inner = self.inner.write().unwrap();
        let removed = inner.devices.remove(&card_id)?;
        removed.snapshot?;
        let revision = inner.next_revision();
        Some(inner.record_delta(PluginCardDelta {
            from_revision: Some(revision),
            revision,
            plugin_id: plugin_id.to_owned(),
            ops: vec![CardOp::Remove { card_id }],
        }))
    }

    pub fn remove_plugin(&self, plugin_id: &str) -> Option<PluginCardDelta> {
        let mut inner = self.inner.write().unwrap();
        let to_remove: Vec<String> = inner
            .devices
            .iter()
            .filter(|(_, rec)| rec.plugin_id == plugin_id)
            .map(|(card_id, _)| card_id.clone())
            .collect();
        if to_remove.is_empty() {
            return None;
        }
        let mut ops = Vec::new();
        for card_id in to_remove {
            if let Some(rec) = inner.devices.remove(&card_id) {
                if rec.snapshot.is_some() {
                    ops.push(CardOp::Remove { card_id });
                }
            }
        }
        if ops.is_empty() {
            return None;
        }
        let revision = inner.next_revision();
        Some(inner.record_delta(PluginCardDelta {
            from_revision: Some(revision),
            revision,
            plugin_id: plugin_id.to_owned(),
            ops,
        }))
    }

    pub fn all_cards(&self) -> Vec<PluginCardSnapshot> {
        self.inner
            .read()
            .unwrap()
            .devices
            .values()
            .filter_map(|rec| rec.snapshot.clone())
            .collect()
    }

    pub fn card_snapshot(&self, card_id: &str) -> Option<PluginCardSnapshot> {
        self.inner
            .read()
            .unwrap()
            .devices
            .get(card_id)
            .and_then(|rec| rec.snapshot.clone())
    }

    pub fn device_view(&self, card_id: &str) -> Option<DeviceRuntimeView> {
        self.inner
            .read()
            .unwrap()
            .devices
            .get(card_id)
            .map(|rec| DeviceRuntimeView {
                card_id: card_id.to_owned(),
                plugin_id: rec.plugin_id.clone(),
                device_id: rec.device_id.clone(),
                descriptor: rec.descriptor.clone(),
                connection: rec.connection,
                properties: rec.properties.clone(),
                revision: rec.revision,
                snapshot: rec.snapshot.clone(),
            })
    }

    pub fn list_devices(&self, plugin_id: Option<&str>) -> Vec<DeviceRuntimeView> {
        self.inner
            .read()
            .unwrap()
            .devices
            .iter()
            .filter(|(_, rec)| plugin_id.is_none_or(|id| rec.plugin_id == id))
            .map(|(card_id, rec)| DeviceRuntimeView {
                card_id: card_id.clone(),
                plugin_id: rec.plugin_id.clone(),
                device_id: rec.device_id.clone(),
                descriptor: rec.descriptor.clone(),
                connection: rec.connection,
                properties: rec.properties.clone(),
                revision: rec.revision,
                snapshot: rec.snapshot.clone(),
            })
            .collect()
    }

    /// 30-second sleep / cold-boot self-healing delta sync (Architecture Plan Section 6.1).
    pub fn sync_since(&self, last_revision: u64) -> CardSyncResponse {
        let inner = self.inner.read().unwrap();
        if last_revision == inner.revision {
            return CardSyncResponse {
                reset: false,
                revision: inner.revision,
                deltas: Vec::new(),
                cards: None,
            };
        }
        let earliest_covered = inner
            .history
            .front()
            .map(|d| d.revision.saturating_sub(1));
        if last_revision > 0
            && last_revision < inner.revision
            && earliest_covered.is_some_and(|earliest| last_revision >= earliest)
        {
            let deltas: Vec<PluginCardDelta> = inner
                .history
                .iter()
                .filter(|d| d.revision > last_revision)
                .cloned()
                .collect();
            return CardSyncResponse {
                reset: false,
                revision: inner.revision,
                deltas,
                cards: None,
            };
        }
        let cards = inner
            .devices
            .values()
            .filter_map(|rec| rec.snapshot.clone())
            .collect();
        CardSyncResponse {
            reset: true,
            revision: inner.revision,
            deltas: Vec::new(),
            cards: Some(cards),
        }
    }
}

fn value_matches_schema(value: &Value, schema: &DevicePropertySchema) -> bool {
    if value.is_null() {
        return true;
    }
    match schema.value_type {
        PropertyValueType::Boolean => value.is_boolean(),
        PropertyValueType::String => value.is_string(),
        PropertyValueType::Array => value.is_array(),
        PropertyValueType::Integer => {
            let Some(n) = value.as_i64().map(|v| v as f64).or_else(|| value.as_u64().map(|v| v as f64)) else {
                return false;
            };
            within_range(n, schema.min, schema.max)
        }
        PropertyValueType::Number => {
            let Some(n) = value.as_f64().filter(|v| v.is_finite()) else {
                return false;
            };
            within_range(n, schema.min, schema.max)
        }
        PropertyValueType::Enum => match &schema.enum_values {
            Some(opts) => opts.iter().any(|opt| &opt.value == value),
            None => value.is_string() || value.is_number(),
        },
    }
}

fn within_range(value: f64, min: Option<f64>, max: Option<f64>) -> bool {
    min.is_none_or(|lo| value >= lo) && max.is_none_or(|hi| value <= hi)
}

fn build_snapshot(
    card_id: &str,
    plugin_id: &str,
    descriptor: &DeviceCapabilityDescriptor,
    connection: CardConnectionState,
    properties: &BTreeMap<String, Value>,
    card_override: Option<&CardRenderOverride>,
    reload_epoch: u64,
    revision: u64,
) -> Option<PluginCardSnapshot> {
    let binding = descriptor.card.as_ref()?;
    let resolved_connection = binding
        .connection_prop
        .as_deref()
        .and_then(|key| properties.get(key))
        .and_then(|v| match v {
            Value::Bool(true) => Some(CardConnectionState::Connected),
            Value::Bool(false) => Some(CardConnectionState::Disconnected),
            Value::String(s) => match s.as_str() {
                "connected" => Some(CardConnectionState::Connected),
                "disconnected" => Some(CardConnectionState::Disconnected),
                "reading" => Some(CardConnectionState::Reading),
                _ => None,
            },
            _ => None,
        })
        .unwrap_or(connection);

    let subtitle = card_override
        .and_then(|o| o.subtitle.clone())
        .unwrap_or_else(|| {
            if resolved_connection == CardConnectionState::Disconnected {
                "设备未连接".to_owned()
            } else if resolved_connection == CardConnectionState::Reading && properties.is_empty() {
                "正在读取".to_owned()
            } else {
                derive_card_subtitle(&binding.subtitle, properties, &descriptor.properties)
            }
        });

    let active = card_override
        .and_then(|o| o.active)
        .unwrap_or_else(|| {
            if resolved_connection != CardConnectionState::Connected {
                return false;
            }
            binding
                .active_prop
                .as_deref()
                .and_then(|key| properties.get(key))
                .and_then(|v| match v {
                    Value::Bool(b) => Some(*b),
                    Value::Number(n) => Some(n.as_f64().is_some_and(|x| x > 0.0)),
                    _ => None,
                })
                .unwrap_or(true)
        });

    let large_state = binding
        .large_presentation
        .as_ref()
        .and_then(|lp| build_large_state(lp, properties, &descriptor.properties));

    // Preserve literal and enum formatting without exposing the device's raw
    // property map. Opaque plugin subtitle overrides are never interpolated.
    use super::protocol::{CardShortcutKind, CardTextPart};
    let power = binding.shortcut.as_ref().filter(|sc| sc.kind == CardShortcutKind::Power)
        .and_then(|sc| sc.prop.as_deref()).filter(|prop| Some(*prop) == binding.active_prop.as_deref());
    let numeric = binding.large_presentation.as_ref()
        .filter(|lp| lp.kind != CardLargePresentationKind::Readings)
        .and_then(|lp| lp.prop.as_deref());
    let projection_parts = if (power.is_none() && numeric.is_none())
        || card_override.is_some_and(|o| o.subtitle.is_some()) {
        vec![]
    } else {
        binding.subtitle.iter().map(|part| match part {
            CardTextPart::Prop { prop, .. }
                if Some(prop.as_str()) == power || Some(prop.as_str()) == numeric => part.clone(),
            _ => CardTextPart::Literal {
                literal: derive_card_subtitle(std::slice::from_ref(part), properties, &descriptor.properties),
            },
        }).collect()
    };
    Some(PluginCardSnapshot {
        card_id: card_id.to_owned(),
        plugin_id: plugin_id.to_owned(),
        device_id: descriptor.device_id.clone(),
        name: card_override
            .and_then(|o| o.name.clone())
            .unwrap_or_else(|| descriptor.name.clone()),
        category: descriptor.category,
        artwork: card_override
            .and_then(|o| o.artwork.clone())
            .or_else(|| binding.artwork.clone()),
        connection: resolved_connection,
        subtitle,
        projection_parts,
        active,
        shortcut: binding.shortcut.clone(),
        large_presentation: binding.large_presentation.clone(),
        large_state,
        reload_epoch,
        revision,
    })
}

fn build_large_state(
    binding: &CardLargePresentationBinding,
    properties: &BTreeMap<String, Value>,
    schemas: &BTreeMap<String, DevicePropertySchema>,
) -> Option<PluginLargeCardState> {
    match binding.kind {
        CardLargePresentationKind::Readings => {
            let keys = binding.reading_props.as_ref()?;
            if keys.len() < 2 {
                return None;
            }
            let readings = keys
                .iter()
                .map(|key| {
                    let schema = schemas.get(key);
                    let raw = properties.get(key);
                    let formatted = format_card_property_value(raw, schema, None, None);
                    let is_missing = raw.is_none_or(Value::is_null);
                    let text = if is_missing {
                        formatted
                    } else if let Some(unit) = schema.and_then(|s| s.unit.as_deref()) {
                        let trimmed = unit.trim();
                        if trimmed.is_empty() {
                            formatted
                        } else if trimmed == "%" || trimmed == "°C" || trimmed == "°" {
                            format!("{formatted}{trimmed}")
                        } else {
                            format!("{formatted} {trimmed}")
                        }
                    } else {
                        formatted
                    };
                    PluginLargeReadingItem {
                        id: key.clone(),
                        label: schema
                            .map(|s| s.label.clone())
                            .unwrap_or_else(|| key.clone()),
                        text,
                    }
                })
                .collect();
            Some(PluginLargeCardState {
                readings: Some(readings),
                ..Default::default()
            })
        }
        CardLargePresentationKind::Slider
        | CardLargePresentationKind::Stepper
        | CardLargePresentationKind::Brightness
        | CardLargePresentationKind::Curtain => {
            let schema = binding.prop.as_deref().and_then(|k| schemas.get(k));
            let value = binding
                .prop
                .as_deref()
                .and_then(|k| properties.get(k))
                .filter(|v| !v.is_null())
                .cloned();
            let dynamic_min = binding
                .min_prop
                .as_deref()
                .and_then(|k| properties.get(k))
                .and_then(|v| v.as_f64().filter(|n| n.is_finite()));
            let dynamic_max = binding
                .max_prop
                .as_deref()
                .and_then(|k| properties.get(k))
                .and_then(|v| v.as_f64().filter(|n| n.is_finite()));
            Some(PluginLargeCardState {
                value,
                min: dynamic_min
                    .or(binding.min)
                    .or_else(|| schema.and_then(|s| s.min)),
                max: dynamic_max
                    .or(binding.max)
                    .or_else(|| schema.and_then(|s| s.max)),
                step: binding.step.or_else(|| schema.and_then(|s| s.step)),
                unit: binding
                    .unit
                    .clone()
                    .or_else(|| schema.and_then(|s| s.unit.clone())),
                readings: None,
            })
        }
    }
}

fn diff_snapshot(prev: &PluginCardSnapshot, next: &PluginCardSnapshot) -> Option<CardOp> {
    if prev.projection_parts != next.projection_parts {
        return Some(CardOp::Upsert { card: next.clone() });
    }
    let mut patch = PluginCardPatch {
        card_id: next.card_id.clone(),
        ..Default::default()
    };
    let mut changed = false;
    if prev.name != next.name {
        patch.name = Some(next.name.clone());
        changed = true;
    }
    if prev.artwork != next.artwork {
        patch.artwork = Some(next.artwork.clone());
        changed = true;
    }
    if prev.connection != next.connection {
        patch.connection = Some(next.connection);
        changed = true;
    }
    if prev.subtitle != next.subtitle {
        patch.subtitle = Some(next.subtitle.clone());
        changed = true;
    }
    if prev.active != next.active {
        patch.active = Some(next.active);
        changed = true;
    }
    if prev.shortcut != next.shortcut {
        patch.shortcut = Some(next.shortcut.clone());
        changed = true;
    }
    if prev.large_presentation != next.large_presentation {
        patch.large_presentation = Some(next.large_presentation.clone());
        changed = true;
    }
    if prev.large_state != next.large_state {
        patch.large_state = Some(next.large_state.clone());
        changed = true;
    }
    if prev.reload_epoch != next.reload_epoch {
        patch.reload_epoch = Some(next.reload_epoch);
        changed = true;
    }
    changed.then_some(CardOp::Patch { patch })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_v3::protocol::{
        CardTemplateBinding, CardTextPart, DeviceCategory, EnumOption, RiskTier,
    };
    use serde_json::json;

    fn sample_descriptor() -> DeviceCapabilityDescriptor {
        let mut properties = BTreeMap::new();
        properties.insert(
            "mode".into(),
            DevicePropertySchema {
                label: "档位".into(),
                value_type: PropertyValueType::Enum,
                unit: None,
                min: None,
                max: None,
                step: None,
                enum_values: Some(vec![
                    EnumOption {
                        value: json!(1),
                        label: "静音".into(),
                    },
                    EnumOption {
                        value: json!(2),
                        label: "强劲".into(),
                    },
                ]),
                readable: true,
                writable: true,
                risk_tier: None,
            },
        );
        properties.insert(
            "rpm".into(),
            DevicePropertySchema {
                label: "转速".into(),
                value_type: PropertyValueType::Integer,
                unit: Some("rpm".into()),
                min: Some(0.0),
                max: Some(5000.0),
                step: Some(50.0),
                enum_values: None,
                readable: true,
                writable: false,
                risk_tier: None,
            },
        );
        DeviceCapabilityDescriptor {
            device_id: "bs2-pro".into(),
            name: "飞智 BS2 Pro".into(),
            category: DeviceCategory::Cooler,
            risk_tier: RiskTier::L1,
            properties,
            actions: BTreeMap::new(),
            card: Some(CardTemplateBinding {
                artwork: Some("assets/bs2-pro.webp".into()),
                connection_prop: None,
                subtitle: vec![
                    CardTextPart::Literal {
                        literal: "已连接".into(),
                    },
                    CardTextPart::Prop {
                        prop: "mode".into(),
                        prefix: None,
                        suffix: None,
                        fallback: None,
                        decimals: None,
                    },
                    CardTextPart::Prop {
                        prop: "rpm".into(),
                        prefix: None,
                        suffix: Some(" rpm".into()),
                        fallback: None,
                        decimals: None,
                    },
                ],
                active_prop: Some("rpm".into()),
                shortcut: None,
                large_presentation: None,
            }),
        }
    }

    #[test]
    fn atomic_publish_validates_schema_derives_card_and_heals_gaps() {
        let reg = DeviceStateRegistry::new();
        let d1 = reg
            .register_device("flydigi.bs2-pro", sample_descriptor())
            .unwrap()
            .unwrap();
        assert_eq!(d1.revision, 1);

        // Out-of-range rpm must be rejected without mutating state.
        let mut bad = BTreeMap::new();
        bad.insert("rpm".into(), json!(99999));
        assert_eq!(
            reg.publish_state(
                "flydigi.bs2-pro",
                "bs2-pro",
                PublishStatePayload {
                    connection: Some(CardConnectionState::Connected),
                    properties: Some(bad),
                    card_override: None,
                },
            ),
            Err(PluginV3ErrorCode::InvalidParams)
        );

        let mut ok = BTreeMap::new();
        ok.insert("mode".into(), json!(2));
        ok.insert("rpm".into(), json!(2400));
        let d2 = reg
            .publish_state(
                "flydigi.bs2-pro",
                "bs2-pro",
                PublishStatePayload {
                    connection: Some(CardConnectionState::Connected),
                    properties: Some(ok),
                    card_override: None,
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(d2.revision, 2);
        let card = reg
            .card_snapshot("@plugin:flydigi.bs2-pro:bs2-pro")
            .unwrap();
        assert_eq!(card.subtitle, "已连接 | 强劲 | 2400 rpm");
        assert!(card.active);

        // Incremental sync from revision 1 returns only delta 2.
        let inc = reg.sync_since(1);
        assert!(!inc.reset);
        assert_eq!(inc.deltas.len(), 1);
        assert_eq!(inc.deltas[0].revision, 2);

        // Cold sync from revision 0 triggers full snapshot reset.
        let full = reg.sync_since(0);
        assert!(full.reset);
        assert_eq!(full.cards.unwrap().len(), 1);

        // Removing plugin emits Remove op and cleans up registry.
        let removed = reg.remove_plugin("flydigi.bs2-pro").unwrap();
        assert!(matches!(removed.ops[0], CardOp::Remove { .. }));
        assert!(reg.all_cards().is_empty());
    }

    #[test]
    fn large_presentation_dynamic_max_prop_tracks_supply_cap_and_patches() {
        let reg = DeviceStateRegistry::new();
        let mut desc = sample_descriptor();
        desc.properties.insert(
            "supplyCap".into(),
            DevicePropertySchema {
                label: "供电上限".into(),
                value_type: PropertyValueType::Integer,
                unit: Some("rpm".into()),
                min: Some(0.0),
                max: Some(4000.0),
                step: None,
                enum_values: None,
                readable: true,
                writable: false,
                risk_tier: None,
            },
        );
        desc.card.as_mut().unwrap().large_presentation = Some(CardLargePresentationBinding {
            kind: CardLargePresentationKind::Slider,
            prop: Some("rpm".into()),
            action: Some("setTargetRpm".into()),
            label: Some("目标转速".into()),
            unit: Some(" rpm".into()),
            min: Some(1300.0),
            max: Some(4000.0),
            min_prop: None,
            max_prop: Some("supplyCap".into()),
            step: Some(50.0),
            reading_props: None,
        });

        reg.register_device("flydigi.bs2-pro", desc).unwrap();
        let initial = reg
            .card_snapshot("@plugin:flydigi.bs2-pro:bs2-pro")
            .unwrap();
        // Before supplyCap is reported, falls back to binding.max (4000).
        assert_eq!(initial.large_state.as_ref().unwrap().max, Some(4000.0));

        // 5V supply -> dynamic max becomes 2700.
        let mut props = BTreeMap::new();
        props.insert("rpm".into(), json!(2100));
        props.insert("supplyCap".into(), json!(2700));
        let delta = reg
            .publish_state(
                "flydigi.bs2-pro",
                "bs2-pro",
                PublishStatePayload {
                    connection: Some(CardConnectionState::Connected),
                    properties: Some(props),
                    card_override: None,
                },
            )
            .unwrap()
            .unwrap();
        let snap5v = reg
            .card_snapshot("@plugin:flydigi.bs2-pro:bs2-pro")
            .unwrap();
        assert_eq!(snap5v.large_state.as_ref().unwrap().max, Some(2700.0));
        let wire = serde_json::to_value(&snap5v).unwrap();
        let parts = wire["projectionParts"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        assert!(parts[0]["literal"].is_string());
        assert!(parts[1]["literal"].is_string());
        assert_eq!(parts[2]["prop"], "rpm");
        assert!(matches!(&delta.ops[0], CardOp::Patch { patch } if patch.large_state.is_some()));

        // 9V supply -> dynamic max updates to 3300.
        let mut props9v = BTreeMap::new();
        props9v.insert("supplyCap".into(), json!(3300));
        reg.publish_state(
            "flydigi.bs2-pro",
            "bs2-pro",
            PublishStatePayload {
                connection: None,
                properties: Some(props9v),
                card_override: None,
            },
        )
        .unwrap();
        let snap9v = reg
            .card_snapshot("@plugin:flydigi.bs2-pro:bs2-pro")
            .unwrap();
        assert_eq!(snap9v.large_state.as_ref().unwrap().max, Some(3300.0));
    }
}
