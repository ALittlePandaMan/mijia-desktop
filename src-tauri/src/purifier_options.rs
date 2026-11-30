//! Published guards for persistent filter flushing settings.
use crate::{
    models::{Device, DevicePanel},
    purifier,
};
use serde_json::Value;

pub fn flushing_supported(device: &Device) -> Option<bool> {
    if device.model != purifier::MODEL || device.split_route.is_some() {
        return None;
    }
    let last = device.plugin_version.as_deref()?.rsplit('.').next()?;
    if last.is_empty() || !last.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(last.parse::<u64>().ok()? > 9)
}

pub fn can_handle(panel: &DevicePanel) -> bool {
    panel
        .services
        .iter()
        .filter(|s| s.siid == 4)
        .flat_map(|s| &s.properties)
        .any(|p| {
            p.siid == 4
                && p.piid == 2
                && p.name == "tds-out"
                && p.code == Some(0)
                && p.unsupported_reason.is_none()
                && p.value.as_ref().and_then(Value::as_f64).is_some()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn context() -> (Device, DevicePanel) {
        let p: DevicePanel =
            serde_json::from_str(include_str!("fixtures/purifier-panel.json")).unwrap();
        let mut d:Device=serde_json::from_value(json!({"did":p.did,"model":p.model,"name":"fixture","online":true,"roomId":"","roomName":""})).unwrap();
        d.plugin_version = Some("1.1.3.0017".into());
        (d, p)
    }
    #[test]
    fn capability_uses_last_version_segment_and_exact_model() {
        let (mut d, _) = context();
        assert_eq!(flushing_supported(&d), Some(true));
        for (v, r) in [
            ("1.1.3", Some(false)),
            ("1.1.3.0009", Some(false)),
            ("1.1.3.0010", Some(true)),
            ("1.1.3.bad", None),
            ("1.1.3.", None),
        ] {
            d.plugin_version = Some(v.into());
            assert_eq!(flushing_supported(&d), r);
        }
        d.model = "other".into();
        assert_eq!(flushing_supported(&d), None);
    }
    #[test]
    fn flushing_is_a_persistent_bool_without_an_invented_instant_action() {
        let (_, mut p) = context();
        assert!(purifier::validate_setting(&p, 2, 7, &json!(false)).is_ok());
        assert!(purifier::validate_setting(&p, 2, 7, &json!(1)).is_err());
        p.services[0]
            .properties
            .iter_mut()
            .find(|v| v.piid == 2)
            .unwrap()
            .value = Some(json!(2));
        assert!(purifier::validate_setting(&p, 2, 7, &json!(false)).is_ok());
        p.services[0]
            .properties
            .iter_mut()
            .find(|v| v.piid == 7)
            .unwrap()
            .value = Some(json!(1));
        assert!(purifier::validate_setting(&p, 2, 7, &json!(false)).is_err());
    }
}
