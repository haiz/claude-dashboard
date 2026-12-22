use claude_dashboard_core::config_dir::{canonical_in, keychain_service, slug, PathStyle};
use serde_json::Value;
use std::path::PathBuf;

fn fixture() -> Value {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent().unwrap()
        .parent().unwrap()
        .parent().unwrap()
        .join("contract").join("cases/profile-keychain-service.json");
    let text = std::fs::read_to_string(&root).unwrap_or_else(|e| panic!("read {root:?}: {e}"));
    serde_json::from_str(&text).unwrap()
}

fn cases<'a>(f: &'a Value, key: &str) -> &'a Vec<Value> {
    let list = f[key].as_array().unwrap();
    assert!(!list.is_empty(), "{key} is empty");
    list
}

#[test]
fn keychain_service_cases() {
    let f = fixture();
    for c in cases(&f, "service") {
        assert_eq!(keychain_service(c["configDir"].as_str()), c["expected"].as_str().unwrap(), "{c}");
    }
}

#[test]
fn canonical_cases() {
    let f = fixture();
    let home = f["home"].as_str().unwrap();
    for c in cases(&f, "canonical") {
        let got = canonical_in(PathStyle::Posix, c["raw"].as_str().unwrap(), home);
        assert_eq!(got.as_deref(), c["expected"].as_str(), "{c}");
    }
}

#[test]
fn slug_cases() {
    let f = fixture();
    for c in cases(&f, "slug") {
        assert_eq!(slug(c["name"].as_str().unwrap()), c["expected"].as_str().unwrap(), "{c}");
    }
}
