use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    System::Registry::{
        RegGetValueW, RegSetKeyValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ,
        RRF_RT_REG_SZ,
    },
};

const INSTALL: &str = r"Software\io.mijiadesktop.client\TelemetryInstall";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn read(root: HKEY, key: &str, value: &str) -> Option<OsString> {
    let key = wide(key);
    let value = wide(value);
    let mut buffer = [0u16; 512];
    let mut bytes = size_of_val(&buffer) as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS || bytes < 2 || bytes as usize > size_of_val(&buffer) {
        return None;
    }
    let used = bytes as usize / 2 - 1;
    (!buffer[..used].contains(&0)).then(|| OsString::from_wide(&buffer[..used]))
}

fn matches_old(entry: &str, legacy: &str) -> bool {
    entry.eq_ignore_ascii_case(&format!("{legacy} --autostart"))
        || entry.eq_ignore_ascii_case(&format!("\"{legacy}\" --autostart"))
}

pub(crate) fn migrate_default_autostart(app: &tauri::AppHandle) {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    if !read(HKEY_LOCAL_MACHINE, INSTALL, "Client").is_some_and(|registered| {
        registered
            .to_string_lossy()
            .eq_ignore_ascii_case(&executable.to_string_lossy())
    }) {
        return;
    }
    let name = &app.package_info().name;
    let Some(entry) = read(HKEY_CURRENT_USER, RUN, name) else {
        return;
    };
    let Some(local) = crate::platform_paths::local_data_dir() else {
        return;
    };
    let legacy = local.join(name).join("mijia-desktop.exe");
    if !matches_old(&entry.to_string_lossy(), &legacy.to_string_lossy()) {
        return;
    }
    let key = wide(RUN);
    let name = wide(name);
    let command = wide(&format!("\"{}\" --autostart", executable.display()));
    // Keep the existing StartupApproved value, including a Task Manager override.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            command.as_ptr().cast(),
            (command.len() * 2) as u32,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_moves_an_existing_launcher_with_the_exact_legacy_command() {
        let path = r"C:\Old Install\mijia-desktop.exe";
        assert!(matches_old(&format!("{path} --autostart"), path));
        assert!(matches_old(&format!("\"{path}\" --autostart"), path));
        assert!(!matches_old(&format!("{path}.cmd --autostart"), path));
        assert!(!matches_old(
            &format!("{path} --autostart --open-settings"),
            path
        ));
    }
}
