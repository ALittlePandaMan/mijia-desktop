use std::time::Instant;
use windows::{
    core::{w, BSTR, PCWSTR},
    Win32::System::{
        Com::{
            CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize,
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
        },
        Variant::{VariantClear, VariantToString, VariantToUInt32, VARIANT},
        Wmi::{
            IWbemLocator, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
            WBEM_S_FALSE,
        },
    },
};
struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub fn property<T>(
    object: &windows::Win32::System::Wmi::IWbemClassObject,
    name: PCWSTR,
    convert: impl FnOnce(&VARIANT) -> Option<T>,
) -> Option<T> {
    let mut value = VARIANT::default();
    unsafe {
        object.Get(name, 0, &mut value, None, None).ok()?;
        let result = convert(&value);
        let _ = VariantClear(&mut value);
        result
    }
}

pub struct Connection {
    services: windows::Win32::System::Wmi::IWbemServices,
    _com: Com,
}

pub fn connect(namespace: &str) -> Option<Connection> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let com = Com;
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let empty = BSTR::new();
        let services = locator
            .ConnectServer(
                &BSTR::from(namespace),
                &empty,
                &empty,
                &empty,
                128,
                &empty,
                None,
            )
            .ok()?;
        CoSetProxyBlanket(
            &services,
            10,
            0,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
        .ok()?;
        Some(Connection {
            services,
            _com: com,
        })
    }
}

impl Connection {
    pub fn select(&self, query: &str) -> Option<windows::Win32::System::Wmi::IEnumWbemClassObject> {
        unsafe {
            self.services
                .ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from(query),
                    WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                    None,
                )
                .ok()
        }
    }
}

pub fn next(
    rows: &windows::Win32::System::Wmi::IEnumWbemClassObject,
    timeout: i32,
) -> Option<windows::Win32::System::Wmi::IWbemClassObject> {
    let mut result = [None];
    let mut returned = 0;
    unsafe { rows.Next(timeout, &mut result, &mut returned) }
        .ok()
        .ok()?;
    if returned != 1 {
        return None;
    }
    result[0].take()
}

pub fn as_text(value: &VARIANT) -> Option<String> {
    let mut buffer = [0u16; 256];
    unsafe {
        VariantToString(value, &mut buffer).ok()?;
    }
    let len = buffer.iter().position(|&char| char == 0)?;
    let text = String::from_utf16_lossy(&buffer[..len]);
    (!text.trim().is_empty()).then(|| text.trim().to_owned())
}

fn scalar_variant(value: u32, cim_type: i32) -> Option<VARIANT> {
    use windows::Win32::System::{
        Variant::VT_UI1,
        Wmi::{CIM_BOOLEAN, CIM_SINT32, CIM_UINT32, CIM_UINT8},
    };

    if cim_type == CIM_UINT8.0 {
        let mut variant = VARIANT::default();
        let byte = u8::try_from(value).ok()?;
        // The owning VARIANT is zero-initialized; the tag matches its byte member.
        let raw = unsafe { &mut *variant.Anonymous.Anonymous };
        raw.vt = VT_UI1;
        raw.Anonymous.bVal = byte;
        return Some(variant);
    }
    if cim_type == CIM_UINT32.0 {
        // WMI stores CIM_UINT32 in a VT_I4 VARIANT without changing its bits.
        return Some(i32::from_ne_bytes(value.to_ne_bytes()).into());
    }
    if cim_type == CIM_SINT32.0 {
        return Some(i32::try_from(value).ok()?.into());
    }
    if cim_type == CIM_BOOLEAN.0 {
        return match value {
            0 => Some(false.into()),
            1 => Some(true.into()),
            _ => None,
        };
    }
    None
}

fn status_succeeded(value: &VARIANT) -> Option<bool> {
    use windows::Win32::System::Variant::{VariantToBoolean, VT_BOOL};
    unsafe {
        if value.Anonymous.Anonymous.vt == VT_BOOL {
            return VariantToBoolean(value).ok().map(|value| value.as_bool());
        }
        VariantToUInt32(value).ok().map(|value| value == 0)
    }
}

pub fn method(
    class: &str,
    method: &str,
    arguments: &[(&str, mijia_plugin_contract::system::WmiValue)],
    output: Option<&str>,
    status: Option<&str>,
    deadline: Instant,
) -> Option<serde_json::Value> {
    invoke_method(class, method, arguments, output, &Default::default(), status, deadline)
}

fn invoke_method(
    class: &str,
    method: &str,
    arguments: &[(&str, mijia_plugin_contract::system::WmiValue)],
    output: Option<&str>,
    outputs: &std::collections::BTreeMap<String, String>,
    status: Option<&str>,
    deadline: Instant,
) -> Option<serde_json::Value> {
    use mijia_plugin_contract::system::WmiValue;
    use windows::Win32::System::Wmi::{
        IWbemCallResult, CIM_FLAG_ARRAY, CIM_UINT8, WBEM_GENERIC_FLAG_TYPE,
        WBEM_S_NO_ERROR,
    };
    use windows::Win32::System::{
        Ole::{
            SafeArrayAccessData, SafeArrayCreateVector, SafeArrayDestroy, SafeArrayUnaccessData,
        },
        Variant::{VT_ARRAY, VT_UI1},
    };
    let time_left = || {
        let milliseconds = deadline.checked_duration_since(Instant::now())?.as_millis();
        (milliseconds > 0).then_some(milliseconds.min(750) as i32)
    };
    let connection = connect("ROOT\\WMI")?;
    let mut descriptor = None;
    unsafe {
        connection
            .services
            .GetObject(
                &BSTR::from(class),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut descriptor),
                None,
            )
            .ok()?;
    }
    let descriptor = descriptor?;
    let has_active = unsafe {
        let mut cim_type = 0;
        descriptor
            .Get(
                w!("Active"),
                0,
                std::ptr::null_mut(),
                Some(&mut cim_type),
                None,
            )
            .is_ok()
            && cim_type == windows::Win32::System::Wmi::CIM_BOOLEAN.0
    };
    let query = if has_active {
        format!("SELECT * FROM {class} WHERE Active = TRUE")
    } else {
        format!("SELECT * FROM {class}")
    };
    let rows = connection.select(&query)?;
    let instance = next(&rows, time_left()?)?;
    let mut remaining = [None];
    let mut returned = 0;
    let end = unsafe { rows.Next(time_left()?, &mut remaining, &mut returned) };
    if end.0 != WBEM_S_FALSE.0 || returned != 0 {
        return None;
    }
    // The object path is resolved from the admitted local class. The caller provides no path.
    let relative = property(&instance, w!("__RELPATH"), as_text)?;
    if !relative.split('.').next()?.eq_ignore_ascii_case(class) {
        return None;
    }
    let method_name = windows::core::HSTRING::from(method);
    let mut input = None;
    let mut output_schema = None;
    unsafe {
        descriptor
            .GetMethod(
                PCWSTR(method_name.as_ptr()),
                0,
                &mut input,
                &mut output_schema,
            )
            .ok()?;
    }
    let input = match input {
        Some(signature) => {
            let instance = unsafe { signature.SpawnInstance(0).ok()? };
            for (name, value) in arguments {
                let name = windows::core::HSTRING::from(*name);
                let name = PCWSTR(name.as_ptr());
                let mut cim_type = 0;
                unsafe {
                    signature
                        .Get(name, 0, std::ptr::null_mut(), Some(&mut cim_type), None)
                        .ok()?;
                }
                match value {
                    WmiValue::Scalar(value) => {
                        let variant = scalar_variant(*value, cim_type)?;
                        unsafe {
                            instance.Put(name, 0, &variant, cim_type).ok()?;
                        }
                    }
                    WmiValue::Bytes(bytes) if cim_type == (CIM_FLAG_ARRAY.0 | CIM_UINT8.0) => unsafe {
                        let array = SafeArrayCreateVector(VT_UI1, 0, bytes.len() as u32);
                        if array.is_null() {
                            return None;
                        }
                        let mut pointer = std::ptr::null_mut();
                        if SafeArrayAccessData(array, &mut pointer).is_err() {
                            let _ = SafeArrayDestroy(array);
                            return None;
                        }
                        std::ptr::copy_nonoverlapping(
                            bytes.as_ptr(),
                            pointer.cast::<u8>(),
                            bytes.len(),
                        );
                        if SafeArrayUnaccessData(array).is_err() {
                            let _ = SafeArrayDestroy(array);
                            return None;
                        }
                        let mut variant = VARIANT::default();
                        let raw = &mut *variant.Anonymous.Anonymous;
                        raw.vt = VT_ARRAY | VT_UI1;
                        raw.Anonymous.parray = array;
                        let result = instance.Put(name, 0, &variant, cim_type);
                        let _ = VariantClear(&mut variant);
                        result.ok()?;
                    },
                    _ => return None,
                }
            }
            Some(instance)
        }
        None if arguments.is_empty() => None,
        None => return None,
    };
    time_left()?;
    let mut call: Option<IWbemCallResult> = None;
    unsafe {
        connection
            .services
            .ExecMethod(
                &BSTR::from(relative),
                &BSTR::from(method),
                WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
                input.as_ref(),
                None,
                Some(&mut call),
            )
            .ok()?;
    }
    let call = call?;
    if unsafe { call.GetCallStatus(time_left()?).ok()? } != WBEM_S_NO_ERROR.0 {
        return None;
    }
    if output.is_none() && outputs.is_empty() && status.is_none() {
        return Some(serde_json::Value::Null);
    }
    let response = unsafe { call.GetResultObject(time_left()?).ok()? };
    let read = |field: &str| {
        let name = windows::core::HSTRING::from(field);
        property(&response, PCWSTR(name.as_ptr()), unsigned_output)
    };
    if let Some(field) = status {
        let name = windows::core::HSTRING::from(field);
        if !property(&response, PCWSTR(name.as_ptr()), status_succeeded)? {
            return None;
        }
    }
    if !outputs.is_empty() {
        return outputs.iter()
            .map(|(key, field)| Some((key.clone(), Value::from(read(field)?))))
            .collect::<Option<serde_json::Map<String, Value>>>()
            .map(Value::Object);
    }
    match output {
        Some(field) => read(field).map(serde_json::Value::from),
        None => Some(serde_json::Value::Null),
    }
}

fn unsigned_output(value: &VARIANT) -> Option<u32> {
    use windows::Win32::System::Variant::{VT_BOOL, VariantToBoolean};
    unsafe {
        if value.Anonymous.Anonymous.vt == VT_BOOL {
            return VariantToBoolean(value).ok().map(|value| u32::from(value.as_bool()));
        }
        VariantToUInt32(value).ok()
    }
}

use mijia_plugin_contract::{
    package::Operation,
    system::{GpuVendor, Identity, InlineRule, MethodGuard, Namespace, WmiClass},
};
use serde_json::Value;
use std::{collections::BTreeSet, time::Duration};

pub fn computer_identity(
    classes: &BTreeSet<WmiClass>,
    cancelled: impl Fn() -> bool,
) -> Option<Identity> {
    if cancelled() {
        return None;
    }
    let cim = connect("ROOT\\CIMV2")?;
    let rows = cim.select("SELECT Manufacturer, Model, SystemFamily FROM Win32_ComputerSystem")?;
    let row = next(&rows, 500)?;
    let mut identity = Identity {
        manufacturer: property(&row, w!("Manufacturer"), as_text).unwrap_or_default(),
        model: property(&row, w!("Model"), as_text).unwrap_or_default(),
        family: property(&row, w!("SystemFamily"), as_text).unwrap_or_default(),
        ..Identity::default()
    };
    if let Some(product) = cim
        .select("SELECT Version FROM Win32_ComputerSystemProduct")
        .and_then(|rows| next(&rows, 250))
    {
        identity.version = property(&product, w!("Version"), as_text).unwrap_or_default();
    }
    if let Some(board) = cim
        .select("SELECT Manufacturer, Product FROM Win32_BaseBoard")
        .and_then(|rows| next(&rows, 250))
    {
        identity.board_manufacturer =
            property(&board, w!("Manufacturer"), as_text).unwrap_or_default();
        identity.board_product = property(&board, w!("Product"), as_text).unwrap_or_default();
    }
    if let Some(controllers) = cim.select("SELECT PNPDeviceID FROM Win32_VideoController") {
        for _ in 0..16 {
            if cancelled() {
                return None;
            }
            let Some(controller) = next(&controllers, 50) else {
                break;
            };
            let Some(id) = property(&controller, w!("PNPDeviceID"), as_text) else {
                continue;
            };
            let id = id.to_ascii_uppercase();
            if id.starts_with(r"PCI\VEN_10DE&") {
                identity.gpu_vendors.insert(GpuVendor::Nvidia);
            } else if id.starts_with(r"PCI\VEN_1002&") {
                identity.gpu_vendors.insert(GpuVendor::Amd);
            }
        }
    }
    let wmi = classes
        .iter()
        .any(|class| class.namespace == Namespace::Wmi)
        .then(|| connect("ROOT\\WMI"))
        .flatten();
    let deadline = Instant::now() + Duration::from_millis(500);
    for class in classes.iter().take(64) {
        if cancelled() || Instant::now() >= deadline {
            break;
        }
        let connection = match class.namespace {
            Namespace::Cimv2 => Some(&cim),
            Namespace::Wmi => wmi.as_ref(),
        };
        if class.valid()
            && connection.is_some_and(|connection| {
                connection
                    .select(&format!("SELECT __PATH FROM {}", class.class))
                    .and_then(|rows| next(&rows, 50))
                    .is_some()
            })
        {
            identity.wmi_classes.insert(class.clone());
        }
    }
    (!cancelled()).then_some(identity)
}

pub fn parameters_match(rule: &InlineRule, value: &Value) -> bool {
    if matches!(rule, InlineRule::ReadWmiInteger { .. }) {
        return rule.uses_wmi_broker() && rule.valid() && value.is_null();
    }
    let InlineRule::WmiMethod {
        operation,
        arguments,
        ..
    } = rule
    else {
        return false;
    };
    (*operation != Operation::Read || value.is_null())
        && arguments
            .values()
            .all(|argument| argument.encode(value).is_some())
}

pub fn run(rule: &InlineRule, value: &Value, deadline: Instant) -> Option<Value> {
    if let InlineRule::ReadWmiInteger { namespace, class, property: field, filter: Some(filter) } = rule {
        if !parameters_match(rule, value) {
            return None;
        }
        let time_left = || deadline.checked_duration_since(Instant::now())
            .map(|remaining| remaining.as_millis().min(500) as i32)
            .filter(|time| *time > 0);
        let connection = connect(namespace.name())?;
        let rows = connection.select(&format!(
            "SELECT {field} FROM {class} WHERE {} = {}", filter.property, filter.equals
        ))?;
        let row = next(&rows, time_left()?)?;
        let mut remaining = [None];
        let mut returned = 0;
        let end = unsafe { rows.Next(time_left()?, &mut remaining, &mut returned) };
        if end.0 != windows::Win32::System::Wmi::WBEM_S_FALSE.0 || returned != 0 {
            return None;
        }
        let field = windows::core::HSTRING::from(field);
        return property(&row, PCWSTR(field.as_ptr()), |raw| unsafe {
            VariantToUInt32(raw).ok().map(Value::from)
        });
    }
    let InlineRule::WmiMethod {
        class,
        method: name,
        arguments,
        output,
        outputs,
        status,
        guard,
        requires_ac,
        ac_required_values,
        supply_guard,
        ..
    } = rule
    else {
        return None;
    };
    if !rule.valid() || !parameters_match(rule, value) {
        return None;
    }
    let arguments = arguments
        .iter()
        .map(|(name, transform)| Some((name.as_str(), transform.encode(value)?)))
        .collect::<Option<Vec<_>>>()?;

    let check = |guard: &MethodGuard| {
        let arguments: Vec<_> = guard.arguments.iter()
            .map(|(name, value)| (name.as_str(), mijia_plugin_contract::system::WmiValue::Scalar(*value)))
            .collect();
        method(
            &guard.class,
            &guard.method,
            &arguments,
            Some(&guard.output),
            None,
            deadline,
        )
        .is_some_and(|live| guard.permits(&live, value))
    };
    if *requires_ac || value
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .is_some_and(|v| ac_required_values.contains(&v))
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut power = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut power) }.is_err()
            || power.ACLineStatus != 1
            || supply_guard.as_ref().is_some_and(|guard| !check(guard))
        {
            return None;
        }
    }
    if guard.as_ref().is_some_and(|guard| !check(guard)) {
        return None;
    }
    invoke_method(
        class,
        name,
        &arguments,
        output.as_deref(),
        outputs,
        status.as_deref(),
        deadline,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::{
        Variant::VT_UI1,
        Wmi::{CIM_BOOLEAN, CIM_SINT32, CIM_UINT32, CIM_UINT8},
    };

    #[test]
    fn encodes_only_values_admitted_by_the_wmi_scalar_type() {
        for n in [0, 3, 255] {
            let v = scalar_variant(n, CIM_UINT8.0).unwrap();
            let raw = unsafe { &*v.Anonymous.Anonymous };
            assert_eq!(raw.vt, VT_UI1);
            assert_eq!(unsafe { raw.Anonymous.bVal }, n as u8);
        }
        assert!(scalar_variant(256, CIM_UINT8.0).is_none());
        assert!(scalar_variant(u32::MAX, CIM_UINT32.0).is_some());
        assert!(scalar_variant(u32::MAX, CIM_SINT32.0).is_none());
        assert_eq!(unsigned_output(&scalar_variant(0, CIM_BOOLEAN.0).unwrap()), Some(0));
        assert_eq!(unsigned_output(&scalar_variant(1, CIM_BOOLEAN.0).unwrap()), Some(1));
        assert!(scalar_variant(2, CIM_BOOLEAN.0).is_none());
    }

    #[test]
    fn preserves_numeric_status_and_supports_boolean_status() {
        assert_eq!(status_succeeded(&VARIANT::from(0i32)), Some(true));
        assert_eq!(status_succeeded(&VARIANT::from(1i32)), Some(false));
        assert_eq!(status_succeeded(&VARIANT::from(false)), Some(false));
        assert_eq!(status_succeeded(&VARIANT::from(true)), Some(true));
    }
}
