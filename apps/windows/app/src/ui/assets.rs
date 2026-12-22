//! Embedded icons (Lucide, ISC), fonts (Inter and JetBrains Mono, OFL) and burn-animal sheets.

use std::borrow::Cow;

use gpui::{App, AssetSource, SharedString};

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

pub fn bytes(path: &str) -> Option<&'static [u8]> {
    FILES.iter().find(|(p, _)| *p == path).map(|(_, b)| *b)
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(FILES.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

pub fn load_fonts(cx: &App) {
    let fonts = FILES.iter().filter(|(p, _)| p.starts_with("fonts/")).map(|(_, b)| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("fonts: {e}");
    }
}

#[cfg(test)]
mod tests {
    /// Every `icon("name", ..)` / `.icon("name")` / `tile("name", ..)` in the UI sources has a file.
    #[test]
    fn every_named_icon_is_embedded() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
        let mut seen = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.ends_with("assets.rs") {
                continue; // the pattern itself
            }
            let src = std::fs::read_to_string(path).unwrap();
            for call in ["icon(\"", "tile(\""] {
                for part in src.split(call).skip(1) {
                    let name = part.split('"').next().unwrap();
                    if name.is_empty() || name.contains(['{', ',', ' ', '\\']) {
                        continue;
                    }
                    assert!(super::bytes(&format!("icons/{name}.svg")).is_some(), "missing icon {name}");
                    seen += 1;
                }
            }
        }
        assert!(seen > 10);
    }
}
