//! macOS 26 colours (dark values checked against docs/screenshot) and text sizes. `th()` is the current palette; `set_dark` flips it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

use claude_dashboard_core::colors::Rgb;
use gpui::{hsla, rgb, Hsla};

pub const FONT: &str = "Inter";
pub const MONO: &str = "JetBrains Mono";

pub struct Theme {
    pub window: Hsla,
    pub sidebar: Hsla,
    pub popover: Hsla,
    /// Primary text (macOS `labelColor`), and the base of every `primary.opacity(x)` fill.
    pub text: Hsla,
    pub primary: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
    pub card: Hsla,
    pub box_border: Hsla,
    pub border: Hsla,
    pub separator: Hsla,
    pub button: Hsla,
    pub button_hover: Hsla,
    pub button_active: Hsla,
    pub button_border: Hsla,
    pub field: Hsla,
    pub menu: Hsla,
    pub sheet: Hsla,
    pub accent: Hsla,
    pub red: Hsla,
    pub orange: Hsla,
    pub yellow: Hsla,
    pub green: Hsla,
    pub mint: Hsla,
    pub teal: Hsla,
    pub cyan: Hsla,
    pub blue: Hsla,
    pub indigo: Hsla,
    pub purple: Hsla,
    pub pink: Hsla,
    pub brown: Hsla,
    pub gray: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn white(a: f32) -> Hsla {
    hsla(0., 0., 1., a)
}

fn black(a: f32) -> Hsla {
    hsla(0., 0., 0., a)
}

static DARK: LazyLock<Theme> = LazyLock::new(|| Theme {
    window: c(0x212020),
    sidebar: c(0x282625),
    popover: c(0x202020),
    text: white(0.85),
    primary: white(1.),
    secondary: white(0.55),
    tertiary: white(0.25),
    card: white(0.03),
    box_border: white(0.10),
    border: white(0.14),
    separator: white(0.10),
    button: white(0.085),
    button_hover: white(0.15),
    button_active: white(0.21),
    button_border: white(0.),
    field: white(0.06),
    menu: c(0x2d2c2c),
    sheet: c(0x2a2929),
    accent: c(0x0070ff),
    red: c(0xff4245),
    orange: c(0xff9230),
    yellow: c(0xffd600),
    green: c(0x30d158),
    mint: c(0x00dac3),
    teal: c(0x00d2e0),
    cyan: c(0x3cd3fe),
    blue: c(0x0091ff),
    indigo: c(0x6b5dff),
    purple: c(0xdb34f2),
    pink: c(0xff375f),
    brown: c(0xb78a66),
    gray: c(0x8e8e93),
});

static LIGHT: LazyLock<Theme> = LazyLock::new(|| Theme {
    window: c(0xf5f4f4),
    sidebar: c(0xe9e8e7),
    popover: c(0xf6f6f6),
    text: black(0.85),
    primary: black(1.),
    secondary: black(0.5),
    tertiary: black(0.26),
    card: black(0.035),
    box_border: black(0.09),
    border: black(0.16),
    separator: black(0.10),
    button: c(0xffffff),
    button_hover: c(0xefefef),
    button_active: c(0xe2e2e2),
    button_border: black(0.12),
    field: c(0xffffff),
    menu: c(0xf7f7f7),
    sheet: c(0xf2f2f2),
    accent: c(0x0070ff),
    red: c(0xff383c),
    orange: c(0xff8d28),
    yellow: c(0xffcc00),
    green: c(0x34c759),
    mint: c(0x00c8b3),
    teal: c(0x00c3d0),
    cyan: c(0x00c0e8),
    blue: c(0x0088ff),
    indigo: c(0x6155f5),
    purple: c(0xcb30e0),
    pink: c(0xff2d55),
    brown: c(0xac7f5e),
    gray: c(0x8e8e93),
});

static IS_DARK: AtomicBool = AtomicBool::new(true);

pub fn set_dark(dark: bool) {
    IS_DARK.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    IS_DARK.load(Ordering::Relaxed)
}

pub fn th() -> &'static Theme {
    if is_dark() { &DARK } else { &LIGHT }
}

/// A `core::colors` colour.
pub fn col(c: Rgb) -> Hsla {
    let ch = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgb(ch(c.r) << 16 | ch(c.g) << 8 | ch(c.b)).into()
}

/// macOS `AccountAvatar.palette`.
pub fn avatar_tint(index: usize) -> Hsla {
    let t = th();
    [t.blue, t.orange, t.green, t.pink, t.teal, t.indigo, t.red, t.mint, t.purple, t.brown, t.cyan, t.yellow][index % 12]
}

pub fn usage(utilization: f64) -> Hsla {
    col(claude_dashboard_core::colors::usage_color(utilization))
}

/// The countdown ring's blue (macOS `LimitResetBadge.normalColor`).
pub fn countdown_blue() -> Hsla {
    c(0x4a90d9)
}

/// SwiftUI `Color.gradient`: slightly lighter at the top.
pub fn gradient(base: Hsla) -> gpui::Background {
    let top = Hsla { l: base.l + (1. - base.l) * 0.18, ..base };
    gpui::linear_gradient(180., gpui::linear_color_stop(top, 0.), gpui::linear_color_stop(base, 1.))
}
