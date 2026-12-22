//! Made-up account names for screenshots of a real dashboard (port of macOS `DemoNames`).
//! Display only: the stored accounts, the logs and the switchers never see the fakes.
//!
//! ```text
//! let names = is_enabled().then(|| table(&accounts));    // once per account-list change
//! names.as_ref().map_or(text.into(), |t| mask(text, t))  // every name or email drawn
//! ```

use std::collections::HashMap;

use crate::model::Account;

pub const VARIABLE: &str = "CLAUDE_DASHBOARD_DEMO_NAMES";
/// Stands in for an address that belongs to no current account (a deleted one in a log).
pub const UNKNOWN: &str = "account@acme.dev";
pub const FAKES: [&str; 12] = [
    "team.platform", "writers", "devops", "web.team", "api.team", "research", "design", "data.science", "support",
    "mobile", "infra", "qa",
];

/// `CLAUDE_DASHBOARD_DEMO_NAMES=1`, debug builds only.
pub fn is_enabled() -> bool {
    cfg!(debug_assertions) && std::env::var(VARIABLE).is_ok_and(|v| v == "1")
}

/// The fake for each real name, email and browser profile name, in account order.
pub fn table(accounts: &[Account]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (i, a) in accounts.iter().enumerate() {
        let user = FAKES.get(i).map_or_else(|| format!("account{}", i + 1), |f| f.to_string());
        let fake = format!("{user}@acme.dev");
        out.insert(a.name.clone(), fake.clone());
        if let Some(email) = &a.email {
            out.insert(email.clone(), fake);
        }
        if let Some(profile) = &a.chrome_profile_name {
            out.insert(profile.clone(), format!("Profile {}", i + 1));
        }
    }
    out
}

/// `text` as drawn: its fake when it is a known name, else the text with every address in it
/// replaced by its fake, or by `UNKNOWN` when no account has it.
pub fn mask(text: &str, table: &HashMap<String, String>) -> String {
    if let Some(fake) = table.get(text) {
        return fake.clone();
    }
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some((start, end)) = next_address(text, from) {
        out.push_str(&text[from..start]);
        let address = &text[start..end];
        out.push_str(match table.get(address) {
            Some(fake) => fake,
            None if address.ends_with("@acme.dev") => address,
            None => UNKNOWN,
        });
        from = end;
    }
    out.push_str(&text[from..]);
    out
}

/// The next match of `[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}` at or after `from`.
fn next_address(text: &str, from: usize) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let is_user = |c: u8| c.is_ascii_alphanumeric() || b"._%+-".contains(&c);
    let is_host = |c: u8| c.is_ascii_alphanumeric() || b".-".contains(&c);
    for at in (from..b.len()).filter(|&i| b[i] == b'@') {
        let start = (from..at).rev().take_while(|&i| is_user(b[i])).last().unwrap_or(at);
        let limit = (at + 1..b.len()).take_while(|&i| is_host(b[i])).last().map_or(at + 1, |i| i + 1);
        if start == at {
            continue;
        }
        // Greedy, like the pattern: the last dot in the host that two letters follow.
        let end = (at + 2..limit).rev().filter(|&i| b[i] == b'.').find_map(|dot| {
            let letters = (dot + 1..limit).take_while(|&i| b[i].is_ascii_alphabetic()).count();
            (letters >= 2).then_some(dot + 1 + letters)
        });
        if let Some(end) = end {
            return Some((start, end));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(name: &str, email: Option<&str>, profile: Option<&str>) -> Account {
        let mut a = Account::from_json_object(r#"{"id":"i","name":"n","chromeProfilePath":"","plan":"Pro","status":"active"}"#).unwrap();
        a.name = name.into();
        a.email = email.map(Into::into);
        a.chrome_profile_name = profile.map(Into::into);
        a
    }

    #[test]
    fn table_gives_each_account_a_fake_in_order() {
        let t = table(&[account("a@real.com", Some("a@real.com"), Some("Alice")), account("Work", Some("b@real.com"), None)]);
        assert_eq!(t["a@real.com"], "team.platform@acme.dev");
        assert_eq!(t["Alice"], "Profile 1");
        assert_eq!(t["Work"], "writers@acme.dev");
        assert_eq!(t["b@real.com"], "writers@acme.dev");
        let many: Vec<Account> = (0..=FAKES.len()).map(|i| account(&format!("u{i}@x.com"), None, None)).collect();
        assert_eq!(table(&many)["u12@x.com"], "account13@acme.dev");
    }

    #[test]
    fn mask_hides_every_address() {
        let t: HashMap<String, String> = [("a@real.com".to_string(), "devops@acme.dev".to_string())].into();
        for (text, expected) in [
            ("a@real.com", "devops@acme.dev"),
            ("gone@real.com", UNKNOWN),
            ("Unknown account", "Unknown account"),
            ("a@real.com: 5h 35%, then b.c@x.io's login", "devops@acme.dev: 5h 35%, then account@acme.dev's login"),
            ("to x@y.co.uk.", "to account@acme.dev."),
            ("é a@real.com, qa@acme.dev", "é devops@acme.dev, qa@acme.dev"),
            ("no @ at all, x@y, @z.com", "no @ at all, x@y, @z.com"),
            ("", ""),
        ] {
            assert_eq!(mask(text, &t), expected, "{text:?}");
        }
    }
}
