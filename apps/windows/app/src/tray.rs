//! System-tray icon: a ring filled to the menu-bar row's 5h utilization (colour and arc
//! both from `core`), plus the left-click / context-menu wiring.

use claude_dashboard_core::colors::usage_color;
use claude_dashboard_core::geometry::{progress_arc, ring_center, ring_radius};
use tiny_skia::{FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};

pub const ICON_SIZE: u32 = 32;
const LINE_WIDTH: f64 = 6.0;
/// Polyline resolution for the arc (tiny-skia has no SVG-style arc command).
const ARC_STEPS_PER_TURN: f64 = 96.0;

/// Straight (non-premultiplied) RGBA8 image, as `tray_icon::Icon::from_rgba` wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

fn new_pixmap() -> Pixmap {
    Pixmap::new(ICON_SIZE, ICON_SIZE).expect("non-zero icon size")
}

fn paint(rgba: (u8, u8, u8, u8)) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    paint.set_color_rgba8(rgba.0, rgba.1, rgba.2, rgba.3);
    paint
}

/// A round-capped arc of radius `r` around the icon's centre.
fn stroke_arc(pixmap: &mut Pixmap, r: f64, width: f64, start: f64, end: f64, rgba: (u8, u8, u8, u8)) {
    let c = ring_center(ICON_SIZE as f64);
    let steps = (((end - start).abs() / std::f64::consts::TAU) * ARC_STEPS_PER_TURN)
        .ceil()
        .max(1.0) as u32;
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let a = start + (end - start) * (i as f64 / steps as f64);
        let (x, y) = ((c + r * a.cos()) as f32, (c + r * a.sin()) as f32);
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    let Some(path) = pb.finish() else { return };
    let stroke = Stroke { width: width as f32, line_cap: LineCap::Round, ..Stroke::default() };
    pixmap.stroke_path(&path, &paint(rgba), &stroke, Transform::identity(), None);
}

/// Straight RGBA, as `RgbaImage` holds it.
fn to_image(pixmap: &Pixmap) -> RgbaImage {
    let mut data = Vec::with_capacity((ICON_SIZE * ICON_SIZE * 4) as usize);
    for p in pixmap.pixels() {
        let d = p.demultiply();
        data.extend_from_slice(&[d.red(), d.green(), d.blue(), d.alpha()]);
    }
    RgbaImage { width: ICON_SIZE, height: ICON_SIZE, data }
}

/// Two red arrows chasing each other: the tray's account expired, or its last three refreshes
/// failed (macOS `renderSyncError`).
pub fn render_sync_failing_icon() -> RgbaImage {
    const RED: (u8, u8, u8, u8) = (255, 59, 48, 255);
    const RADIUS: f64 = 11.0;
    let mut pixmap = new_pixmap();
    let c = ring_center(ICON_SIZE as f64);
    let at = |r: f64, a: f64| ((c + r * a.cos()) as f32, (c + r * a.sin()) as f32);
    for start in [0.0, std::f64::consts::PI] {
        let end = start + 1.9;
        stroke_arc(&mut pixmap, RADIUS, 4.0, start, end, RED);
        let mut head = PathBuilder::new();
        for (i, (r, a)) in [(RADIUS - 6.0, end), (RADIUS + 5.0, end), (RADIUS, end + 0.7)].into_iter().enumerate() {
            let (x, y) = at(r, a);
            if i == 0 {
                head.move_to(x, y);
            } else {
                head.line_to(x, y);
            }
        }
        head.close();
        if let Some(path) = head.finish() {
            pixmap.fill_path(&path, &paint(RED), FillRule::Winding, Transform::identity(), None);
        }
    }
    to_image(&pixmap)
}

/// Ring gauge filled to `peak_utilization` (percent), coloured by
/// `core::colors::usage_color`, over a faint full-circle track.
pub fn render_tray_icon(peak_utilization: f64) -> RgbaImage {
    let mut pixmap = new_pixmap();
    let r = ring_radius(ICON_SIZE as f64, LINE_WIDTH);
    // Track: full ring in neutral grey (visible on light and dark taskbars).
    stroke_arc(&mut pixmap, r, LINE_WIDTH, 0.0, std::f64::consts::TAU * 0.999, (140, 140, 140, 110));
    let (start, end) = progress_arc(peak_utilization);
    if end > start {
        let c = usage_color(peak_utilization);
        let ch = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        stroke_arc(&mut pixmap, r, LINE_WIDTH, start, end, (ch(c.r), ch(c.g), ch(c.b), 255));
    }
    to_image(&pixmap)
}

/// What the tray does; every callback may run on any thread (the caller
/// marshals to the UI thread with `ui::post::post`).
pub struct TrayActions {
    /// Left click; receives the tray icon rect in physical screen pixels.
    pub toggle_popover: Box<dyn Fn(crate::popover::Rect) + Send + Sync>,
    pub open_dashboard: Box<dyn Fn() + Send + Sync>,
    pub refresh: Box<dyn Fn() + Send + Sync>,
    pub quit: Box<dyn Fn() + Send + Sync>,
}

thread_local! {
    static TRAY: std::cell::RefCell<Option<tray_icon::TrayIcon>> = const { std::cell::RefCell::new(None) };
}

/// Keeps the tray icon alive; dropping it removes the icon from the tray.
pub struct TrayHandle(());

impl Drop for TrayHandle {
    fn drop(&mut self) {
        TRAY.with(|t| t.borrow_mut().take());
    }
}

fn to_icon(img: &RgbaImage) -> Option<tray_icon::Icon> {
    tray_icon::Icon::from_rgba(img.data.clone(), img.width, img.height).ok()
}

thread_local! {
    /// What the tray currently shows (value, tooltip, sync failing), so an unchanged label is not
    /// redrawn.
    static SHOWN: std::cell::RefCell<Option<(Option<u32>, String, bool)>> = const { std::cell::RefCell::new(None) };
}

/// Quantised key for a utilization: the ring and tooltip only show whole percents.
fn key(utilization: Option<f64>) -> Option<u32> {
    utilization.map(|u| u.round().max(0.0) as u32)
}

/// Redraw the tray ring and tooltip for the menu-bar row (`None` = no usage yet), or the red
/// sync mark while its refreshes fail (`sync_failing`).
/// Does nothing when nothing shown changed. Must run on the
/// thread that called `install_tray` (the UI thread).
pub fn update_label(utilization: Option<f64>, tooltip: &str, sync_failing: bool) {
    let now = (key(utilization), tooltip.to_string(), sync_failing);
    if SHOWN.with(|s| s.borrow().as_ref() == Some(&now)) {
        return;
    }
    TRAY.with(|t| {
        let image = if sync_failing { render_sync_failing_icon() } else { render_tray_icon(utilization.unwrap_or(0.0)) };
        let icon = to_icon(&image);
        if let (Some(tray), Some(icon)) = (t.borrow().as_ref(), icon) {
            let _ = tray.set_icon(Some(icon));
            let _ = tray.set_tooltip(Some(tooltip));
            SHOWN.with(|s| *s.borrow_mut() = Some(now));
        }
    });
}

/// Install the tray icon (call on the UI thread, before the event loop runs).
/// Left click toggles the popover; right click opens Open Dashboard /
/// Refresh / Quit.
pub fn install_tray(utilization: Option<f64>, tooltip: &str, actions: TrayActions) -> Result<TrayHandle, String> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let open = MenuItem::with_id("open", "Open Dashboard", true, None);
    let refresh = MenuItem::with_id("refresh", "Refresh", true, None);
    let quit = MenuItem::with_id("quit", "Quit", true, None);
    let menu = Menu::new();
    menu.append_items(&[&open, &refresh, &quit]).map_err(|e| e.to_string())?;

    let icon = to_icon(&render_tray_icon(utilization.unwrap_or(0.0))).ok_or("bad tray icon")?;
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(tooltip)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| e.to_string())?;
    TRAY.with(|t| *t.borrow_mut() = Some(tray));
    SHOWN.with(|s| *s.borrow_mut() = Some((key(utilization), tooltip.to_string(), false)));

    let toggle = actions.toggle_popover;
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            rect,
            ..
        } = e
        {
            toggle(crate::popover::Rect {
                x: rect.position.x.round() as i32,
                y: rect.position.y.round() as i32,
                width: rect.size.width as i32,
                height: rect.size.height as i32,
            });
        }
    }));
    let (open_cb, refresh_cb, quit_cb) = (actions.open_dashboard, actions.refresh, actions.quit);
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| match e.id.0.as_str() {
        "open" => open_cb(),
        "refresh" => refresh_cb(),
        "quit" => quit_cb(),
        _ => {}
    }));
    Ok(TrayHandle(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_is_deterministic_and_non_empty() {
        let a = render_tray_icon(42.0);
        let b = render_tray_icon(42.0);
        assert_eq!(a, b);
        assert_eq!((a.width, a.height), (ICON_SIZE, ICON_SIZE));
        assert_eq!(a.data.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert!(a.data.chunks(4).any(|p| p[3] > 0), "fully transparent");
    }

    #[test]
    fn the_sync_failing_mark_is_red_and_stays_inside_the_icon() {
        let img = render_sync_failing_icon();
        assert_ne!(img, render_tray_icon(0.0));
        let px = |x: u32, y: u32| &img.data[((y * ICON_SIZE + x) * 4) as usize..][..4];
        assert!(img.data.chunks(4).filter(|p| p[3] == 255).all(|p| p[0] > 200 && p[1] < 90 && p[2] < 90));
        assert!(img.data.chunks(4).filter(|p| p[3] == 255).count() > 100, "visible at tray size");
        assert_eq!(px(ICON_SIZE / 2, ICON_SIZE / 2)[3], 0, "an open middle");
        let edge = |i: u32| [px(i, 0)[3], px(i, ICON_SIZE - 1)[3], px(0, i)[3], px(ICON_SIZE - 1, i)[3]];
        assert!((0..ICON_SIZE).all(|i| edge(i) == [0; 4]), "clipped");
    }

    #[test]
    fn peak_zero_and_hundred_differ() {
        assert_ne!(render_tray_icon(0.0), render_tray_icon(100.0));
        assert_ne!(render_tray_icon(30.0), render_tray_icon(80.0));
    }
}
