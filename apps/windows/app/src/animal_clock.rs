//! The one app-wide burn-animal clock (spec "Shared phase"): every 5h ring draws the same
//! [`ClockFrame`], so all cards share one phase and a card that becomes eligible joins it.
//!
//! A 12 fps task redraws the windows only while it shows something: Show burn-rate animals on,
//! a window open, and some row's 5h ring eligible. Each tick re-checks, so it stops after the
//! last ring's 600 s lapse without a refresh. A tick redraws only when what the rings draw
//! changes ([`ClockFrame::drawn`]): nothing during the percent-only part of the cycle.

use std::time::Duration;

use claude_dashboard_core::animal_display::{AnimalDisplayPhase, FRAME_RATE};
use gpui::App;

use crate::app::with;
use crate::{animal_assets, model};

/// What every 5h ring draws at one instant. Pure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockFrame {
    /// `animal_assets::monotonic_now()`, compared with each row's `animal-expires-at`.
    pub clock: f64,
    /// The phase samples an animal frame (5.5 s to 10 s of the 10 s cycle).
    pub sampled: bool,
    pub percent_opacity: f32,
    pub animal_opacity: f32,
    /// Top-left sheet pixel of the frame's cell (`animal_assets::cell_origin`).
    pub clip_x: i32,
    pub clip_y: i32,
}

impl ClockFrame {
    /// The stopped clock: percentage fully visible, no animal.
    pub const IDLE: ClockFrame = ClockFrame {
        clock: 0.0,
        sampled: false,
        percent_opacity: 1.0,
        animal_opacity: 0.0,
        clip_x: 0,
        clip_y: 0,
    };

    /// What the rings draw from this frame: while no animal frame is sampled every ring shows
    /// only its percent whatever the clock, so the clock is dropped and the frame is
    /// [`ClockFrame::IDLE`]. Two frames with equal `drawn()` render the same.
    pub fn drawn(self) -> Self {
        if self.sampled { self } else { ClockFrame::IDLE }
    }

    /// The frame at `clock` monotonic seconds for a cycle that started at `origin`; the phase
    /// is `clock - origin` modulo 10 s (core). `clock` itself is kept for the expiry compare.
    pub fn at(clock: f64, origin: f64) -> Self {
        let p = AnimalDisplayPhase::at(clock - origin);
        let (sampled, (clip_x, clip_y)) = match p.frame_index {
            Some(i) => (true, animal_assets::cell_origin(i)),
            None => (false, (0, 0)),
        };
        ClockFrame {
            clock,
            sampled,
            percent_opacity: p.percentage_opacity as f32,
            animal_opacity: p.animal_opacity as f32,
            clip_x,
            clip_y,
        }
    }
}

/// Whether the tick must run at `clock`: the setting on, a window visible, and one 5h window
/// `(has asset, expires at)` eligible (the contract keeps a ring eligible at exactly 600 s).
/// Pure.
pub fn needs_tick(show: bool, visible: bool, windows: impl IntoIterator<Item = (bool, f64)>, clock: f64) -> bool {
    show && visible && windows.into_iter().any(|(has_asset, expires)| has_asset && clock <= expires)
}

/// The cycle origin after a window is about to show at `now`: a fresh open (nothing shown
/// before) restarts the cycle so it starts on the percentage; a second window joins it. Pure.
pub fn origin_on_show(shown_before: bool, origin: f64, now: f64) -> f64 {
    if shown_before { origin } else { now }
}

/// The frame to write after `last` was written, or `None` when the rings would draw the same.
/// Pure.
pub fn to_publish(last: Option<ClockFrame>, next: ClockFrame) -> Option<ClockFrame> {
    let next = next.drawn();
    (last != Some(next)).then_some(next)
}

thread_local! {
    static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `monotonic_now()` when the 10 s cycle started (see [`before_show`]).
    static ORIGIN: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// The frame the rings draw now.
pub fn frame() -> ClockFrame {
    ClockFrame::at(animal_assets::monotonic_now(), ORIGIN.with(|o| o.get()))
}

fn needed(cx: &App, clock: f64) -> bool {
    let d = crate::app::dash().read(cx);
    let windows = d.rows.iter().map(|r| {
        let mut ui = model::to_ui_row(r, 0.0, true);
        model::set_animal_activity(&mut ui, d.last_changes.get(&r.account_id).copied());
        (!ui.five_hour.animal_asset.is_empty(), ui.five_hour.animal_expires_at)
    });
    needs_tick(d.show_animals, crate::ui::shell::any_open(), windows, clock)
}

/// Call just before opening the main window or the flyout: when neither is open yet, the 10 s
/// cycle restarts, so opening one starts on the percentage (6 s) before the animal.
pub fn before_show() {
    let shown = crate::ui::shell::any_open();
    ORIGIN.with(|o| o.set(origin_on_show(shown, o.get(), animal_assets::monotonic_now())));
}

/// Starts the one 12 fps task when a 5h ring needs it. Call after the rows, Show burn-rate
/// animals or a window's visibility changed. UI thread only.
pub fn sync(cx: &mut App) {
    if RUNNING.with(|r| r.get()) || !needed(cx, animal_assets::monotonic_now()) {
        return;
    }
    RUNNING.with(|r| r.set(true));
    cx.spawn(async move |cx| {
        let mut last = None;
        loop {
            cx.background_executor().timer(Duration::from_secs_f64(1.0 / FRAME_RATE)).await;
            let more = cx.update(|cx| {
                let on = needed(cx, animal_assets::monotonic_now());
                let next = if on { frame() } else { ClockFrame::IDLE };
                if let Some(f) = to_publish(last, next) {
                    last = Some(f);
                    with(cx, |_, _| ());
                }
                on
            });
            if !more {
                RUNNING.with(|r| r.set(false));
                return;
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_core_phase() {
        let pct = ClockFrame::at(3.0, 0.0);
        assert_eq!(pct, ClockFrame { clock: 3.0, ..ClockFrame::IDLE });
        // 5.75 s: half-way cross-fade, entering animal holds frame 0.
        let fade_in = ClockFrame::at(5.75, 0.0);
        assert!(fade_in.sampled && (fade_in.clip_x, fade_in.clip_y) == (0, 0));
        assert!((fade_in.percent_opacity - 0.5).abs() < 1e-6 && (fade_in.animal_opacity - 0.5).abs() < 1e-6);
        // 7.0 s: animal only, frame 12 = third row, first column.
        let animal = ClockFrame::at(7.0, 0.0);
        assert_eq!((animal.percent_opacity, animal.animal_opacity), (0.0, 1.0));
        assert_eq!((animal.clip_x, animal.clip_y), (0, 256));
        // 9.75 s: fading out on frame 21 = fourth row, fourth column.
        let fade_out = ClockFrame::at(9.75, 0.0);
        assert_eq!((fade_out.clip_x, fade_out.clip_y), (384, 384));
        assert!((fade_out.animal_opacity - 0.5).abs() < 1e-6);
        // The modulo boundary shows the percentage, no flash; later cycles repeat exactly.
        assert!(!ClockFrame::at(10.0, 0.0).sampled);
        assert_eq!(ClockFrame::at(127.0, 0.0).clip_y, animal.clip_y);
    }

    #[test]
    fn a_fresh_open_restarts_the_cycle_and_a_second_window_joins_it() {
        // Old origin 0: at 127 s the shared cycle is in the animal part.
        assert!(ClockFrame::at(127.0, 0.0).sampled);
        let origin = origin_on_show(false, 0.0, 127.0);
        assert_eq!(origin, 127.0, "nothing shown before: the cycle restarts");
        let opened = ClockFrame::at(127.0, origin);
        assert!(!opened.sampled, "a fresh open starts on the percentage");
        assert_eq!(opened.clock, 127.0, "the expiry compare keeps the monotonic clock");
        assert!(!ClockFrame::at(132.4, origin).sampled, "percentage until 5.5 s");
        assert_eq!(ClockFrame::at(134.0, origin).animal_opacity, 1.0, "animal from 6 s");
        assert_eq!(origin_on_show(true, origin, 140.0), origin, "a second window joins the cycle");
    }

    #[test]
    fn tick_runs_only_for_a_visible_eligible_ring_with_the_setting_on() {
        let live = [(false, 900.0), (true, 700.0)];
        assert!(needs_tick(true, true, live, 699.9));
        assert!(needs_tick(true, true, live, 700.0), "still eligible at exactly 600 s (contract)");
        assert!(!needs_tick(true, true, live, 700.1), "expired after 600 s past the change");
        assert!(!needs_tick(false, true, live, 100.0), "setting off");
        assert!(!needs_tick(true, false, live, 100.0), "no window visible");
        assert!(!needs_tick(true, true, [(false, 900.0)], 100.0), "no asset");
        assert!(!needs_tick(true, true, [(true, -1.0)], 0.0), "no change since launch");
        assert!(!needs_tick(true, true, [], 0.0));
    }

    #[test]
    fn percent_only_ticks_write_nothing_and_sampled_ticks_write_each_change() {
        // First write after a sync always happens.
        let first = to_publish(None, ClockFrame::at(1.0, 0.0)).expect("forced write");
        assert_eq!(first, ClockFrame::IDLE, "percent-only drops the clock");
        // The rest of the 5.5 s percent-only part writes nothing at 12 fps.
        let mut t = 1.0 + 1.0 / 12.0;
        while t < 5.5 {
            assert_eq!(to_publish(Some(first), ClockFrame::at(t, 0.0)), None, "t={t}");
            t += 1.0 / 12.0;
        }
        // Sampled ticks change opacity or frame (and the clock the expiry compares) each time.
        let fade = to_publish(Some(first), ClockFrame::at(5.6, 0.0)).expect("fade starts");
        assert!(fade.sampled && fade.clock > 5.5);
        let next = to_publish(Some(fade), ClockFrame::at(5.6 + 1.0 / 12.0, 0.0)).expect("next fade step");
        assert!(next.animal_opacity > fade.animal_opacity);
        // Back to the percent at the cycle end: one write of IDLE, then quiet again.
        assert_eq!(to_publish(Some(next), ClockFrame::at(10.0, 0.0)), Some(ClockFrame::IDLE));
        assert_eq!(to_publish(Some(ClockFrame::IDLE), ClockFrame::at(10.1, 0.0)), None);
    }
}
