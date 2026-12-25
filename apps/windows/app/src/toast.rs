//! Windows toast notifications whose click is handled while the app runs.
//!
//! ```text
//! toast::show("reset-1", "Use the free reset on a@x.com", "Use it before Dec 25, 12:59.", || open_page());
//! toast::remove("reset-1");
//! ```
//!
//! gpui posts toasts too, but only under a process-wide app id, which would give the window a
//! second taskbar button beside an icon the user already pinned. Here the id goes with each call.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};

use windows::core::{Interface, Result, HSTRING};
use windows::Data::Xml::Dom::IXmlNodeSerializer;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastTemplateType};

/// Also in `wix/main.wxs`, which removes its registration on uninstall.
const APP_ID: &str = "ClaudeDashboard";
const GROUP: &str = "claude-dashboard";

/// The toasts not removed yet, by tag: a dropped one loses its click handler.
static SHOWN: LazyLock<Mutex<HashMap<String, ToastNotification>>> = LazyLock::new(Default::default);

fn shown() -> MutexGuard<'static, HashMap<String, ToastNotification>> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Posts a toast, replacing the one with the same `tag` (at most 64 characters). `on_click` runs
/// on a system thread. Returns at once; a failure (notifications off, say) is only logged.
pub fn show(tag: String, title: String, body: String, on_click: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(e) = post(&tag, &title, &body, on_click) {
            eprintln!("notification {tag}: {e}");
        }
    });
}

/// Takes a toast off the screen and out of the notification centre.
pub fn remove(tag: String) {
    std::thread::spawn(move || {
        if shown().remove(&tag).is_some() {
            if let Err(e) = ToastNotificationManager::History()
                .and_then(|h| h.RemoveGroupedTagWithId(&tag.as_str().into(), &GROUP.into(), &APP_ID.into()))
            {
                eprintln!("notification {tag} not removed: {e}");
            }
        }
    });
}

/// Removes every toast of this run: nothing handles their click once the app is gone.
pub fn clear() {
    if !std::mem::take(&mut *shown()).is_empty() {
        let _ = ToastNotificationManager::History().and_then(|h| h.ClearWithId(&APP_ID.into()));
    }
}

fn post(tag: &str, title: &str, body: &str, on_click: impl Fn() + Send + 'static) -> Result<()> {
    register();
    let xml = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
    let lines = xml.GetElementsByTagName(&"text".into())?;
    for (i, text) in [title, body].into_iter().enumerate() {
        lines.Item(i as u32)?.cast::<IXmlNodeSerializer>()?.SetInnerText(&HSTRING::from(text))?;
    }
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    toast.SetTag(&tag.into())?;
    toast.SetGroup(&GROUP.into())?;
    toast.Activated(&TypedEventHandler::new(move |_, _| {
        on_click();
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&APP_ID.into())?.Show(&toast)?;
    shown().insert(tag.to_string(), toast);
    Ok(())
}

/// Windows drops the toasts of an app id it does not know; this names it.
fn register() {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (key, name, value) =
        (wide(&format!("Software\\Classes\\AppUserModelId\\{APP_ID}")), wide("DisplayName"), wide("Claude Dashboard"));
    let rc = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32)
    };
    if rc != 0 {
        eprintln!("notifications: app id not registered ({rc})");
    }
}

#[cfg(test)]
mod tests {
    /// Run by hand: posts a real toast, then takes it back.
    #[test]
    #[ignore]
    fn a_toast_is_listed_until_it_is_removed() {
        use super::*;
        let listed = || {
            let all = ToastNotificationManager::History().unwrap().GetHistoryWithId(&APP_ID.into()).unwrap();
            all.Size().unwrap()
        };
        post("test-toast", "Use the free reset on a@x.com", "Use it before Dec 25, 12:59 & <more>.", || ()).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!(listed(), 1);
        remove("test-toast".into());
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!(listed(), 0);
    }
}
