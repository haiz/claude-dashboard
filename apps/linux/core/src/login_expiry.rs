//! How close a saved Claude Code login is to its `refreshTokenExpiresAt` (port of macOS
//! `LoginExpiry`). That deadline is fixed per sign-in, so the app can warn days ahead.
//!
//! ```text
//! state(Some(now + 3.0 * 86_400.0), now)   // Expiring(3)
//! text(LoginExpiryState::Expiring(3))      // Some("Login expires in 3 days")
//! ```

pub const WARNING_WINDOW_S: f64 = 7.0 * 86_400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginExpiryState {
    Ok,
    /// Within `WARNING_WINDOW_S`; whole days left, floored (0: under a day).
    Expiring(i64),
    /// At or past the deadline: the switcher reports `LoginExpired`.
    Expired,
}

/// `Ok` for no deadline or one more than `WARNING_WINDOW_S` away. Unix seconds.
pub fn state(deadline: Option<f64>, now: f64) -> LoginExpiryState {
    let Some(remaining) = deadline.map(|d| d - now) else { return LoginExpiryState::Ok };
    if remaining <= 0.0 {
        LoginExpiryState::Expired
    } else if remaining > WARNING_WINDOW_S {
        LoginExpiryState::Ok
    } else {
        LoginExpiryState::Expiring((remaining / 86_400.0).floor() as i64)
    }
}

/// Short label; `None` for `Ok`.
pub fn text(s: LoginExpiryState) -> Option<String> {
    match s {
        LoginExpiryState::Ok => None,
        LoginExpiryState::Expired => Some("Login expired".into()),
        LoginExpiryState::Expiring(days) => Some(format!("Login expires in {}", day_phrase(days))),
    }
}

/// "less than a day", "1 day", "3 days".
pub fn day_phrase(days: i64) -> String {
    match days {
        ..=0 => "less than a day".into(),
        1 => "1 day".into(),
        n => format!("{n} days"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_800_000_000.0;
    const DAY: f64 = 86_400.0;

    #[test]
    fn states() {
        for (deadline, expected) in [
            (None, LoginExpiryState::Ok),
            (Some(NOW + 7.0 * DAY + 1.0), LoginExpiryState::Ok),
            (Some(NOW + 7.0 * DAY), LoginExpiryState::Expiring(7)),
            (Some(NOW + 2.9 * DAY), LoginExpiryState::Expiring(2)),
            (Some(NOW + 3.0 * 3600.0), LoginExpiryState::Expiring(0)),
            (Some(NOW), LoginExpiryState::Expired),
            (Some(NOW - DAY), LoginExpiryState::Expired),
        ] {
            assert_eq!(state(deadline, NOW), expected, "{deadline:?}");
        }
    }

    #[test]
    fn texts() {
        assert_eq!(text(LoginExpiryState::Expiring(0)).as_deref(), Some("Login expires in less than a day"));
        assert_eq!(text(LoginExpiryState::Expiring(1)).as_deref(), Some("Login expires in 1 day"));
        assert_eq!(text(LoginExpiryState::Expiring(3)).as_deref(), Some("Login expires in 3 days"));
        assert_eq!(text(LoginExpiryState::Expired).as_deref(), Some("Login expired"));
        assert_eq!(text(LoginExpiryState::Ok), None);
    }
}
