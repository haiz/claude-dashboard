use std::fmt::Write as _;

fn main() {
    // The release workflow exports the tag's commit date (yyyy-MM-dd); local builds get "".
    println!("cargo:rerun-if-env-changed=CLAUDE_DASHBOARD_RELEASE_DATE");
    let date = std::env::var("CLAUDE_DASHBOARD_RELEASE_DATE").unwrap_or_default();
    println!("cargo:rustc-env=CLAUDE_DASHBOARD_RELEASE_DATE={}", date.trim());
    embed_assets();
    embed_icon();
}

/// Links `app-icon.rc` into the exe: the window, taskbar, Explorer and shortcut icon.
/// Does nothing when the target is not Windows.
fn embed_icon() {
    println!("cargo:rerun-if-changed=app-icon.rc");
    println!("cargo:rerun-if-changed=ui/assets/app-icon.ico");
    embed_resource::compile("app-icon.rc", embed_resource::NONE).manifest_required().unwrap();
}

/// Writes `$OUT_DIR/assets.rs`: every icon, font and sprite sheet under `ui/assets` as
/// `("icons/refresh.svg", include_bytes!(...))`, read by `ui::assets`.
fn embed_assets() {
    let root = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("ui/assets");
    let mut out = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (dir, ext) in [("icons", "svg"), ("fonts", "ttf"), ("burn-animals", "png")] {
        println!("cargo:rerun-if-changed=ui/assets/{dir}");
        let mut files: Vec<_> = std::fs::read_dir(root.join(dir))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == ext))
            .collect();
        files.sort();
        for p in files {
            let name = p.file_name().unwrap().to_str().unwrap();
            writeln!(out, "    ({:?}, include_bytes!({:?})),", format!("{dir}/{name}"), p.to_str().unwrap()).unwrap();
        }
    }
    writeln!(out, "    (\"app-icon.png\", include_bytes!({:?})),", root.join("app-icon.png").to_str().unwrap()).unwrap();
    println!("cargo:rerun-if-changed=ui/assets/app-icon.png");
    out.push_str("];\n");
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("assets.rs");
    std::fs::write(dest, out).unwrap();
}
