//! Launch-at-startup via the per-user Run key (Windows). Task Manager > Startup apps switches an
//! entry off without removing it, in `StartupApproved\Run`; both are read, so the app's switch
//! follows that list.

/// The Run value data: the exe path wrapped in double quotes, so a path
/// containing spaces is a single argument.
pub fn startup_command(exe_path: &str) -> String {
    format!("\"{exe_path}\"")
}

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's own record per Run entry: a binary value whose first byte is odd when it is off.
#[cfg(windows)]
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
#[cfg(windows)]
const VALUE_NAME: &str = "ClaudeDashboard";

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Registers the entry and forgets that Task Manager had switched it off.
#[cfg(windows)]
fn enable_named(value_name: &str, exe_path: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let key = wide(RUN_KEY);
    let name = wide(value_name);
    let data = wide(&startup_command(exe_path));
    let cb = (data.len() * 2) as u32;
    // SAFETY: all pointers reference live NUL-terminated UTF-16 buffers; cb
    // is the byte length of `data` including the terminator.
    let rc = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            cb,
        )
    };
    if rc != 0 {
        return Err(format!("RegSetKeyValueW failed: {rc}"));
    }
    delete_value(APPROVED_KEY, value_name)
}

#[cfg(windows)]
fn disable_named(value_name: &str) -> Result<(), String> {
    delete_value(RUN_KEY, value_name)
}

/// Deletes a value under HKCU; absent is Ok.
#[cfg(windows)]
fn delete_value(key: &str, value_name: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};
    let key = wide(key);
    let name = wide(value_name);
    // SAFETY: both pointers reference live NUL-terminated UTF-16 buffers.
    let rc = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
    if rc == 0 || rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteKeyValueW failed: {rc}"))
    }
}

/// Reads the REG_SZ value, or None when absent/not a string.
#[cfg(windows)]
fn read_named(value_name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let key = wide(RUN_KEY);
    let name = wide(value_name);
    let mut buf = [0u16; 2048];
    let mut cb = std::mem::size_of_val(&buf) as u32;
    // SAFETY: buf is valid for cb bytes; pointers are NUL-terminated wide strings.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut cb,
        )
    };
    if rc != 0 {
        return None;
    }
    let units = (cb as usize / 2).min(buf.len());
    let s = &buf[..units];
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    Some(String::from_utf16_lossy(&s[..end]))
}

/// Whether Task Manager switched the entry off.
#[cfg(windows)]
fn is_switched_off(value_name: &str) -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
    let key = wide(APPROVED_KEY);
    let name = wide(value_name);
    let mut buf = [0u8; 64];
    let mut cb = buf.len() as u32;
    // SAFETY: buf is valid for cb bytes; pointers are NUL-terminated wide strings.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut cb,
        )
    };
    rc == 0 && cb > 0 && buf[0] & 1 == 1
}

#[cfg(windows)]
fn is_enabled_named(value_name: &str) -> bool {
    read_named(value_name).is_some() && !is_switched_off(value_name)
}

/// Register the app to launch at login.
#[cfg(windows)]
pub fn enable(exe_path: &str) -> Result<(), String> {
    enable_named(VALUE_NAME, exe_path)
}

/// Remove the launch-at-login entry (absent is Ok).
#[cfg(windows)]
pub fn disable() -> Result<(), String> {
    disable_named(VALUE_NAME)
}

/// Whether the app starts at login: the entry is present and Task Manager has not switched it off.
#[cfg(windows)]
pub fn is_enabled() -> bool {
    is_enabled_named(VALUE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_is_quoted() {
        assert_eq!(
            startup_command(r"C:\Program Files\x\claude-dashboard.exe"),
            "\"C:\\Program Files\\x\\claude-dashboard.exe\""
        );
    }

    #[cfg(windows)]
    #[test]
    fn startup_value_roundtrips() {
        let name = format!("ClaudeDashboardTest{}", std::process::id());
        let exe = r"C:\Program Files\x\claude-dashboard.exe";
        assert!(!is_enabled_named(&name));
        enable_named(&name, exe).unwrap();
        assert!(is_enabled_named(&name));
        assert_eq!(read_named(&name).unwrap(), startup_command(exe));
        disable_named(&name).unwrap();
        assert!(!is_enabled_named(&name));
        disable_named(&name).unwrap();
    }

    /// Writes what Task Manager does: `state` and the time it was switched off.
    #[cfg(windows)]
    fn task_manager_writes(value_name: &str, state: u8) {
        use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_BINARY};
        let (key, name) = (wide(APPROVED_KEY), wide(value_name));
        let data = [state, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        // SAFETY: the pointers reference live buffers; the length is `data`'s.
        let rc = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_BINARY, data.as_ptr().cast(), data.len() as u32)
        };
        assert_eq!(rc, 0);
    }

    #[cfg(windows)]
    #[test]
    fn the_switch_follows_task_manager_and_turning_it_on_wins() {
        let name = format!("ClaudeDashboardApprovedTest{}", std::process::id());
        enable_named(&name, r"C:\x\claude-dashboard.exe").unwrap();
        task_manager_writes(&name, 3);
        assert!(!is_enabled_named(&name), "switched off in Task Manager");
        task_manager_writes(&name, 2);
        assert!(is_enabled_named(&name), "and on again there");
        task_manager_writes(&name, 3);
        enable_named(&name, r"C:\x\claude-dashboard.exe").unwrap();
        assert!(is_enabled_named(&name), "switched on in the app");
        disable_named(&name).unwrap();
        delete_value(APPROVED_KEY, &name).unwrap();
        assert!(!is_enabled_named(&name));
    }
}
