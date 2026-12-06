use super::{
    device::{cancelled, offline, Device, Transport},
    package::{is_standard_input, Direction, Selector},
    AppError, Result,
};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::{
        CM_Register_Notification, CM_Unregister_Notification, CM_NOTIFY_ACTION,
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL,
        CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0_0,
        CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS, HCMNOTIFICATION,
    },
    Devices::Display::GUID_DEVINTERFACE_DISPLAY_ADAPTER,
    Devices::HumanInterfaceDevice::{
        HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetPreparsedData, HidD_GetProductString,
        HidP_Feature, HidP_GetButtonCaps, HidP_GetCaps, HidP_GetLinkCollectionNodes,
        HidP_GetValueCaps, HidP_InitializeReportForID, HidP_Input, HidP_Output,
        GUID_DEVINTERFACE_HID, HIDD_ATTRIBUTES, HIDP_BUTTON_CAPS, HIDP_CAPS,
        HIDP_LINK_COLLECTION_NODE, HIDP_REPORT_TYPE, HIDP_VALUE_CAPS, PHIDP_PREPARSED_DATA,
    },
    Foundation::{
        CloseHandle, GetLastError, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    },
    System::{
        Threading::{CreateEventW, WaitForSingleObject},
        IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED},
    },
};

// hidclass.h: HID_OUT_CTL_CODE(100) and HID_IN_CTL_CODE(100).
const GET_FEATURE: u32 = 0x000b0192;
const SET_FEATURE: u32 = 0x000b0191;
const HIDP_STATUS_SUCCESS: i32 = 0x00110000;
const MAX_REPORT: usize = 1024;

pub(super) struct DeviceChanges {
    _registrations: Vec<Registration>,
    pub revision: watch::Receiver<u32>,
}

struct Registration {
    handle: usize,
    context: usize,
}

impl DeviceChanges {
    pub fn register() -> Option<Self> {
        // GUID_DEVINTERFACE_COMPORT is available even when no serial device is opened.
        let interfaces = [GUID_DEVINTERFACE_HID, windows_sys::core::GUID::from_u128(
            0x86e0d1e0_8089_11d0_9ce4_08003e301f73,
        ), GUID_DEVINTERFACE_DISPLAY_ADAPTER];
        let (sender, revision) = watch::channel(0);
        let registrations = interfaces.into_iter().filter_map(|class| {
            let context = Box::into_raw(Box::new(sender.clone()));
            let mut filter = CM_NOTIFY_FILTER {
                cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
                FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
                ..Default::default()
            };
            filter.u.DeviceInterface = CM_NOTIFY_FILTER_0_0 { ClassGuid: class };
            let mut handle = null_mut();
            let result = unsafe { CM_Register_Notification(
                &filter, context.cast(), Some(interface_changed), &mut handle,
            ) };
            if result != CR_SUCCESS {
                unsafe { drop(Box::from_raw(context)) };
                return None;
            }
            Some(Registration { handle: handle as usize, context: context as usize })
        }).collect::<Vec<_>>();
        (!registrations.is_empty()).then_some(Self { _registrations: registrations, revision })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // Unregister waits for pending callbacks. Retain the context if Windows rejects it.
        if unsafe { CM_Unregister_Notification(self.handle as HCMNOTIFICATION) } == CR_SUCCESS {
            unsafe { drop(Box::from_raw(self.context as *mut watch::Sender<u32>)) };
        }
    }
}

unsafe extern "system" fn interface_changed(
    _: HCMNOTIFICATION,
    context: *const c_void,
    action: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    if matches!(
        action,
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL | CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL
    ) {
        let changes = unsafe { &*context.cast::<watch::Sender<u32>>() };
        changes.send_modify(|revision| *revision = revision.wrapping_add(1));
    }
    0
}

pub(super) fn enumerate() -> Result<Vec<Device>> {
    let api = hidapi::HidApi::new().map_err(|_| offline())?;
    Ok(api
        .device_list()
        .filter_map(|item| {
            let selector = Selector {
                vendor_id: item.vendor_id(),
                product_id: item.product_id(),
                usage_page: item.usage_page(),
                usage: item.usage(),
                product_name: item.product_string().map(str::to_owned),
            };
            if !selector.supports_collection() {
                return None;
            }
            Some(Device {
                path: item.path().to_str().ok()?.to_owned(),
                selector,
            })
        })
        .collect())
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct Preparsed(PHIDP_PREPARSED_DATA);
impl Drop for Preparsed {
    fn drop(&mut self) {
        unsafe {
            HidD_FreePreparsedData(self.0);
        }
    }
}

pub(super) struct Native {
    handle: Handle,
    product_id: u16,
    caps: HIDP_CAPS,
    descriptor: Preparsed,
    protected_input: [bool; 256],
    protected_feature: [bool; 256],
}
impl Native {
    pub fn open(device: &Device, send_allowed: bool) -> Result<Self> {
        if !device.selector.supports_collection() {
            return Err(offline());
        }
        let path: Vec<u16> = device.path.encode_utf16().chain([0]).collect();
        let access = GENERIC_READ | if send_allowed { GENERIC_WRITE } else { 0 };
        let raw = unsafe {
            CreateFileW(
                path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(offline());
        }
        let handle = Handle(raw);
        let mut attributes = HIDD_ATTRIBUTES {
            Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        if !unsafe { HidD_GetAttributes(raw, &mut attributes) } {
            return Err(offline());
        }
        let mut info = 0;
        if !unsafe { HidD_GetPreparsedData(raw, &mut info) } {
            return Err(offline());
        }
        let descriptor = Preparsed(info);
        let mut caps = HIDP_CAPS::default();
        let status = unsafe { HidP_GetCaps(descriptor.0, &mut caps) };
        if status != HIDP_STATUS_SUCCESS
            || device.selector
                != (Selector {
                    vendor_id: attributes.VendorID,
                    product_id: attributes.ProductID,
                    usage_page: caps.UsagePage,
                    usage: caps.Usage,
                    product_name: device
                        .selector
                        .product_name
                        .as_ref()
                        .and_then(|_| product_name(raw)),
                })
        {
            return Err(offline());
        }
        let mut node_count = u32::from(caps.NumberLinkCollectionNodes);
        let mut nodes = vec![HIDP_LINK_COLLECTION_NODE::default(); node_count as usize];
        if node_count > 0 {
            let status = unsafe {
                HidP_GetLinkCollectionNodes(nodes.as_mut_ptr(), &mut node_count, descriptor.0)
            };
            if status != HIDP_STATUS_SUCCESS || node_count as usize > nodes.len() {
                return Err(offline());
            }
            nodes.truncate(node_count as usize);
        }
        let protected_input = protected_reports(
            HidP_Input,
            &descriptor,
            &nodes,
            caps.NumberInputButtonCaps,
            caps.NumberInputValueCaps,
        )?;
        let protected_feature = protected_reports(
            HidP_Feature,
            &descriptor,
            &nodes,
            caps.NumberFeatureButtonCaps,
            caps.NumberFeatureValueCaps,
        )?;
        Ok(Self {
            handle,
            product_id: attributes.ProductID,
            caps,
            descriptor,
            protected_input,
            protected_feature,
        })
    }
}
fn protected_report_field(page: u16, mut link: u16, nodes: &[HIDP_LINK_COLLECTION_NODE]) -> bool {
    if page == 0x07 {
        return true;
    }
    // The top-level collection was screened before opening the handle.
    for _ in 0..nodes.len() {
        if link == 0 {
            return false;
        }
        let Some(node) = nodes.get(usize::from(link)) else {
            return true;
        };
        if is_standard_input(node.LinkUsagePage, node.LinkUsage) {
            return true;
        }
        link = node.Parent;
    }
    link != 0
}

fn protected_reports(
    report_type: HIDP_REPORT_TYPE,
    descriptor: &Preparsed,
    nodes: &[HIDP_LINK_COLLECTION_NODE],
    mut button_count: u16,
    mut value_count: u16,
) -> Result<[bool; 256]> {
    let mut buttons = vec![HIDP_BUTTON_CAPS::default(); usize::from(button_count)];
    let mut values = vec![HIDP_VALUE_CAPS::default(); usize::from(value_count)];
    if button_count > 0
        && (unsafe {
            HidP_GetButtonCaps(
                report_type,
                buttons.as_mut_ptr(),
                &mut button_count,
                descriptor.0,
            )
        } != HIDP_STATUS_SUCCESS
            || usize::from(button_count) > buttons.len())
    {
        return Err(offline());
    }
    if value_count > 0
        && (unsafe {
            HidP_GetValueCaps(
                report_type,
                values.as_mut_ptr(),
                &mut value_count,
                descriptor.0,
            )
        } != HIDP_STATUS_SUCCESS
            || usize::from(value_count) > values.len())
    {
        return Err(offline());
    }
    let fields = buttons[..usize::from(button_count)]
        .iter()
        .map(|caps| (caps.ReportID, caps.UsagePage, caps.LinkCollection))
        .chain(
            values[..usize::from(value_count)]
                .iter()
                .map(|caps| (caps.ReportID, caps.UsagePage, caps.LinkCollection)),
        );
    let mut denied = [false; 256];
    for (id, page, link) in fields {
        denied[usize::from(id)] |= protected_report_field(page, link, nodes);
    }
    Ok(denied)
}

fn product_name(handle: HANDLE) -> Option<String> {
    let mut buffer = [0u16; 127];
    if !unsafe {
        HidD_GetProductString(
            handle,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
        )
    } {
        return None;
    }
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16(&buffer[..end]).ok()
}

impl Transport for Native {
    fn hid_product_id(&self) -> Option<u16> {
        Some(self.product_id)
    }

    fn exchange(
        &mut self,
        direction: Direction,
        id: u8,
        length: usize,
        data: &[u8],
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        let index = usize::from(id);
        if (direction == Direction::Input && self.protected_input[index])
            || (direction == Direction::GetFeature && self.protected_feature[index])
        {
            return Err(offline());
        }
        let (report_type, capacity) = match direction {
            Direction::Input => (HidP_Input, self.caps.InputReportByteLength),
            Direction::Output => (HidP_Output, self.caps.OutputReportByteLength),
            _ => (HidP_Feature, self.caps.FeatureReportByteLength),
        };
        let capacity = usize::from(capacity);
        if !(length..=MAX_REPORT).contains(&capacity) {
            return Err(offline());
        }
        let mut buffer = vec![0; capacity];
        let supported = unsafe {
            HidP_InitializeReportForID(
                report_type,
                id,
                self.descriptor.0,
                buffer.as_mut_ptr(),
                capacity as u32,
            )
        };
        if supported != HIDP_STATUS_SUCCESS {
            return Err(offline());
        }
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(offline());
        }
        let event = Handle(event);
        let mut transfer = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };
        buffer.fill(0);
        buffer[0] = id;
        if direction.sends() {
            buffer[..length].copy_from_slice(data);
        }
        let mut count = 0;
        let file = self.handle.0;
        let received = unsafe {
            match direction {
                Direction::Input => ReadFile(
                    file,
                    buffer.as_mut_ptr(),
                    capacity as u32,
                    &mut count,
                    &mut transfer,
                ),
                Direction::Output => WriteFile(
                    file,
                    buffer.as_ptr(),
                    capacity as u32,
                    &mut count,
                    &mut transfer,
                ),
                Direction::GetFeature => DeviceIoControl(
                    file,
                    GET_FEATURE,
                    buffer.as_ptr().cast(),
                    capacity as u32,
                    buffer.as_mut_ptr().cast(),
                    capacity as u32,
                    &mut count,
                    &mut transfer,
                ),
                Direction::SetFeature => DeviceIoControl(
                    file,
                    SET_FEATURE,
                    buffer.as_ptr().cast(),
                    capacity as u32,
                    null_mut(),
                    0,
                    &mut count,
                    &mut transfer,
                ),
            }
        };
        if received == 0 {
            if unsafe { GetLastError() } != ERROR_IO_PENDING {
                return Err(offline());
            }
            let limit = match direction {
                Direction::Input => Duration::from_millis(2200),
                _ => Duration::from_millis(800),
            };
            let report_deadline = deadline.min(Instant::now() + limit);
            loop {
                let time = Instant::now();
                let aborted = cancel.is_cancelled() || time >= report_deadline;
                let status = if aborted {
                    WAIT_TIMEOUT
                } else {
                    unsafe {
                        WaitForSingleObject(
                            event.0,
                            report_deadline
                                .duration_since(time)
                                .as_millis()
                                .clamp(1, 20) as u32,
                        )
                    }
                };
                if status == WAIT_OBJECT_0 {
                    if unsafe { GetOverlappedResult(file, &transfer, &mut count, 0) } == 0 {
                        return Err(offline());
                    }
                    break;
                }
                if aborted || status != WAIT_TIMEOUT {
                    unsafe {
                        CancelIoEx(file, &transfer);
                        // The kernel still owns the buffer until cancellation completes.
                        GetOverlappedResult(file, &transfer, &mut count, 1);
                    }
                    if cancel.is_cancelled() {
                        return Err(cancelled());
                    }
                    return Err(AppError::new("timeout", "外设报文超时。", true));
                }
            }
        }
        if direction.sends() {
            if direction == Direction::Output && count as usize != capacity {
                return Err(offline());
            }
            return Ok(Vec::new());
        }
        let available = count as usize + usize::from(direction == Direction::GetFeature && id == 0);
        if available < length || buffer.first() != Some(&id) {
            return Err(offline());
        }
        buffer.truncate(length);
        Ok(buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_reports_are_separate_from_standard_input_fields() {
        let nodes = [
            HIDP_LINK_COLLECTION_NODE {
                LinkUsagePage: 1,
                LinkUsage: 5,
                ..Default::default()
            },
            HIDP_LINK_COLLECTION_NODE {
                LinkUsagePage: 1,
                LinkUsage: 2,
                ..Default::default()
            },
            HIDP_LINK_COLLECTION_NODE {
                LinkUsagePage: 9,
                LinkUsage: 1,
                Parent: 1,
                ..Default::default()
            },
            HIDP_LINK_COLLECTION_NODE {
                LinkUsagePage: 9,
                LinkUsage: 1,
                ..Default::default()
            },
        ];
        assert!(protected_report_field(9, 2, &nodes));
        assert!(protected_report_field(7, 0, &nodes));
        assert!(!protected_report_field(9, 3, &nodes));
        assert!(protected_report_field(9, 9, &nodes));
    }
}
