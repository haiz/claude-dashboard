//! The Switch flow's rules and texts (macOS `DashboardViewModel` Claude Code Switch section):
//! when to ask first and what to say.

pub const CONFIRM_TITLE: &str = "Switch Claude Code?";
pub const MESSAGE_TITLE: &str = "Claude Code";
pub const WAITING_TITLE: &str = "Finish signing in";

/// Names the profile that opened, so the user finds its window and signs in as the right account.
pub fn waiting_text(place: &str, email: &str) -> String {
    format!("Claude Dashboard opened {place}. Sign in there as {email} and click Authorize to finish.")
}

/// The browser sign-in takes focus and the flyout hides on focus loss, taking its prompt
/// with it: when neither window is showing, a prompt opens the main window.
pub fn needs_main_window(flyout_visible: bool, main_visible: bool) -> bool {
    !flyout_visible && !main_visible
}

/// True while the active account still has quota left (5h under 95% and 7d under 99%): a
/// switch then asks first (macOS `hasQuotaLeft`).
pub fn needs_confirm(active_usage: Option<(f64, f64)>) -> bool {
    active_usage.is_some_and(|(five, seven)| five < 95.0 && seven < 99.0)
}

pub fn confirm_message(active_name: &str, five: f64, seven: f64, target_name: &str) -> String {
    format!(
        "{active_name} still has quota left (5h {}%, 7d {}%). Switch Claude Code to {target_name} anyway?",
        five as i64, seven as i64
    )
}

pub fn resync_first_message(name: &str) -> String {
    format!("Re-sync {name} first so the dashboard knows its Browser profile.")
}

pub const PICK_TITLE: &str = "Choose a Browser profile";

/// Above the picker's profiles, for an account whose own profile is not known.
pub fn pick_text(email: &str) -> String {
    format!("Which Browser profile is signed in to claude.ai as {email}? Click it to open Claude's sign-in page there.")
}

pub const NO_BROWSER_PROFILE: &str = "No Chrome, Edge or Brave profile was found on this PC to sign in with.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_opens_main_window_only_when_nothing_shows() {
        assert!(needs_main_window(false, false));
        assert!(!needs_main_window(true, false));
        assert!(!needs_main_window(false, true));
    }

    #[test]
    fn confirm_only_with_quota_left() {
        assert!(needs_confirm(Some((94.0, 98.0))));
        assert!(!needs_confirm(Some((95.0, 10.0))));
        assert!(!needs_confirm(Some((10.0, 99.0))));
        assert!(!needs_confirm(None));
    }

    #[test]
    fn confirm_message_matches_macos() {
        assert_eq!(
            confirm_message("a@x.com", 42.7, 80.2, "b@x.com"),
            "a@x.com still has quota left (5h 42%, 7d 80%). Switch Claude Code to b@x.com anyway?"
        );
    }

    #[test]
    fn resync_first_message_matches_macos() {
        assert_eq!(resync_first_message("a@x.com"), "Re-sync a@x.com first so the dashboard knows its Browser profile.");
    }

    #[test]
    fn sign_in_texts_name_the_profile_and_the_account() {
        let text = waiting_text("Google Chrome profile \"Work\"", "a@x.com");
        assert!(text.contains("opened Google Chrome profile \"Work\". Sign in there as a@x.com"), "{text}");
        assert!(pick_text("a@x.com").contains("as a@x.com?"));
    }
}
