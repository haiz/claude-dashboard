//! The built exe must carry the app icon under resource id 1, the id gpui loads.
#![cfg(windows)]

use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{FindResourceW, LoadLibraryExW, LOAD_LIBRARY_AS_DATAFILE};

const APP_ICON_ID: usize = 1;
const RT_GROUP_ICON: usize = 14;

#[test]
fn exe_has_the_app_icon() {
    let exe: Vec<u16> = std::ffi::OsStr::new(env!("CARGO_BIN_EXE_claude-dashboard")).encode_wide().chain([0]).collect();
    unsafe {
        let module = LoadLibraryExW(exe.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_AS_DATAFILE);
        assert!(!module.is_null(), "cannot open the built exe");
        let icon = FindResourceW(module, APP_ICON_ID as *const u16, RT_GROUP_ICON as *const u16);
        FreeLibrary(module);
        assert!(!icon.is_null(), "no icon resource with id 1");
    }
}
