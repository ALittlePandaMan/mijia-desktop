use mijia_plugin_contract::automation::Metric;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    ffi::c_void,
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE},
    Security::{
        Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT},
        IsWellKnownSid, WinBuiltinAdministratorsSid, WinLocalSystemSid, OWNER_SECURITY_INFORMATION,
    },
    Storage::FileSystem::{
        CreateFileW, ReadFile, OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    },
    System::{
        Pipes::{GetNamedPipeServerProcessId, PeekNamedPipe},
        Services::{
            CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
            SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
            SERVICE_STATUS_PROCESS,
        },
    },
};

const LIMIT: usize = 8192;
const TIMEOUT: Duration = Duration::from_millis(180);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Message {
    version: u8,
    sampled_at: i64,
    values: BTreeMap<Metric, Reading>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reading {
    value: i32,
    source: String,
}

pub(super) type Readings = BTreeMap<Metric, (i32, &'static str, i64)>;

fn decode(bytes: &[u8], now: i64) -> Option<Readings> {
    if bytes.len() > LIMIT {
        return None;
    }
    let message: Message = serde_json::from_slice(bytes).ok()?;
    if message.version != 1 || !(0..=3000).contains(&now.checked_sub(message.sampled_at)?) {
        return None;
    }
    Some(
        message
            .values
            .into_iter()
            .filter_map(|(metric, reading)| {
                use Metric::*;
                let source = match (reading.source.as_str(), metric) {
                    ("lhm", _) => "libreHardwareMonitor",
                    ("lenovoWmi", CpuFanSpeed | SystemFanSpeed) => "lenovoWmi",
                    ("asusWmi", CpuFanSpeed | SystemFanSpeed) => "asusWmi",
                    _ => return None,
                };
                metric
                    .accepts(reading.value)
                    .then_some((metric, (reading.value, source, message.sampled_at)))
            })
            .collect(),
    )
}

struct File(HANDLE);
impl Drop for File {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn service_pid() -> Option<u32> {
    struct ScHandle(windows_sys::Win32::System::Services::SC_HANDLE);
    impl Drop for ScHandle {
        fn drop(&mut self) {
            unsafe { CloseServiceHandle(self.0) };
        }
    }
    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return None;
    }
    let scm = ScHandle(scm);
    let name = wide("MijiaDesktopTelemetry");
    let service = unsafe { OpenServiceW(scm.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
    if service.is_null() {
        return None;
    }
    let service = ScHandle(service);
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    let ok = unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
            std::mem::size_of_val(&status) as u32,
            &mut needed,
        )
    };
    (ok != 0 && status.dwCurrentState == SERVICE_RUNNING && status.dwProcessId != 0)
        .then_some(status.dwProcessId)
}

fn approved_owner(owner: windows_sys::Win32::Security::PSID) -> bool {
    !owner.is_null()
        && unsafe {
            IsWellKnownSid(owner, WinLocalSystemSid) != 0
                || IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0
        }
}

fn trusted_owner(pipe: HANDLE) -> bool {
    let mut descriptor = ptr::null_mut();
    let mut owner: *mut c_void = ptr::null_mut();
    let status = unsafe {
        GetSecurityInfo(
            pipe,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    let trusted = status == 0 && approved_owner(owner);
    if !descriptor.is_null() {
        unsafe { LocalFree(descriptor.cast()) };
    }
    trusted
}

pub(super) fn read() -> (bool, Readings) {
    let Some(pid) = service_pid() else { return (false, Readings::new()); };
    (true, read_from(pid).unwrap_or_default())
}

fn read_from(pid: u32) -> Option<Readings> {
    let name = wide(r"\\.\pipe\io.mijiadesktop.telemetry.v1");
    let file = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ,
            0,
            ptr::null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            ptr::null_mut(),
        )
    };
    if file == INVALID_HANDLE_VALUE {
        return None;
    }
    let file = File(file);
    let mut peer = 0;
    if unsafe { GetNamedPipeServerProcessId(file.0, &mut peer) } == 0
        || peer != pid
        || !trusted_owner(file.0)
        || service_pid() != Some(peer)
    {
        return None;
    }

    let deadline = Instant::now() + TIMEOUT;
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 1024];
    while Instant::now() < deadline {
        let mut available = 0;
        if unsafe {
            PeekNamedPipe(
                file.0,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut available,
                ptr::null_mut(),
            )
        } == 0
        {
            return None;
        }
        if available == 0 {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let len = (available as usize).min(chunk.len());
        let mut count = 0;
        if unsafe {
            ReadFile(
                file.0,
                chunk.as_mut_ptr(),
                len as u32,
                &mut count,
                ptr::null_mut(),
            )
        } == 0
        {
            return None;
        }
        let input = &chunk[..count as usize];
        if let Some(end) = input.iter().position(|byte| *byte == b'\n') {
            bytes.extend_from_slice(&input[..end]);
            return decode(&bytes, chrono::Utc::now().timestamp_millis());
        }
        bytes.extend_from_slice(input);
        if bytes.len() >= LIMIT {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_administrator_or_local_system_pipe_owners() {
        use windows_sys::Win32::Security::{CreateWellKnownSid, WinWorldSid};
        for (sid_type, allowed) in [
            (WinWorldSid, false),
            (WinLocalSystemSid, true),
            (WinBuiltinAdministratorsSid, true),
        ] {
            let mut storage = [0_u64; 16];
            let sid = storage.as_mut_ptr().cast();
            let mut length = size_of_val(&storage) as u32;
            assert_ne!(
                unsafe { CreateWellKnownSid(sid_type, ptr::null_mut(), sid, &mut length) },
                0
            );
            assert_eq!(approved_owner(sid), allowed);
        }
        assert!(!approved_owner(ptr::null_mut()));
    }

    #[test]
    fn checks_invalid_old_future_and_out_of_range_frames() {
        let frame = br#"{"version":1,"sampledAt":4000,"values":{"cpuFanSpeed":{"value":0,"source":"lenovoWmi"},"cpuTemperature":{"value":999,"source":"lhm"},"gpuPower":{"value":20,"source":"unknown"}}}"#;
        let data = decode(frame, 5000).unwrap();
        assert_eq!(
            data,
            BTreeMap::from([(Metric::CpuFanSpeed, (0, "lenovoWmi", 4000))])
        );
        assert!(decode(frame, 7001).is_none());
        assert!(decode(frame, 3999).is_none());
        assert!(decode(&[0; LIMIT + 1], 5000).is_none());
        assert!(decode(&frame[..80], 5000).is_none());
    }
}
