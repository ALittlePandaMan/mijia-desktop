//! Safe HID device enumeration excluding standard keyboard/mouse input collections.
use crate::error::Result;
#[cfg(windows)]
use crate::error::AppError;
use crate::plugin_v3::transports::HidDeviceSummary;

/// Standard keyboard and mouse collections are never exposed to plugins.
pub fn is_standard_input(usage_page: u16, usage: u16) -> bool {
    usage_page == 0x07 || (usage_page == 0x01 && matches!(usage, 0x02 | 0x06 | 0x07))
}

pub fn supports_collection(vendor_id: u16, product_id: u16, usage_page: u16, usage: u16) -> bool {
    static STANDARD_PAGES: std::sync::LazyLock<Vec<u16>> = std::sync::LazyLock::new(|| {
        serde_json::from_slice(include_bytes!("hid-usage-pages.json"))
            .expect("assigned HID usage pages")
    });
    vendor_id != 0
        && product_id != 0
        && !is_standard_input(usage_page, usage)
        && (usage_page >= 0xff00 || STANDARD_PAGES.contains(&usage_page))
}

pub fn enumerate() -> Result<Vec<HidDeviceSummary>> {
    #[cfg(windows)]
    {
        let api = hidapi::HidApi::new()
            .map_err(|_| AppError::new("offline", "未检测到可用的 HID 设备接口。", true))?;
        Ok(api
            .device_list()
            .filter_map(|item| {
                let vendor_id = item.vendor_id();
                let product_id = item.product_id();
                let usage_page = item.usage_page();
                let usage = item.usage();
                if !supports_collection(vendor_id, product_id, usage_page, usage) {
                    return None;
                }
                Some(HidDeviceSummary {
                    path: item.path().to_str().ok()?.to_owned(),
                    vendor_id,
                    product_id,
                    usage_page,
                    usage,
                    product_name: item.product_string().map(str::to_owned),
                })
            })
            .collect())
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_standard_keyboard_and_mouse_hid_collections() {
        assert!(is_standard_input(0x07, 0x00));
        assert!(is_standard_input(0x01, 0x02));
        assert!(is_standard_input(0x01, 0x06));
        assert!(is_standard_input(0x01, 0x07));
        assert!(!supports_collection(0x1234, 0x5678, 0x07, 0x00));
        assert!(!supports_collection(0x1234, 0x5678, 0x01, 0x02));
        assert!(supports_collection(0x1234, 0x5678, 0xff00, 0x01));
    }
}
