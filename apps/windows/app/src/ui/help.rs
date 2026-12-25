//! Tools > Help (macOS `HelpView`, `HelpBlocks`): search, the topic grid and one card per topic.

use claude_dashboard_core::format::local_offset_at;
use gpui::{div, prelude::*, px, AnyElement, ClipboardItem, Div, FontWeight, HighlightStyle, Hsla, SharedString, StyledText};

use super::dashboard::content_width;
use super::gauge::{gauge, GaugeOpts};
use super::kit::{capsule, hline, icon, tile, Btn};
use super::root::{pane_header, scroller};
use super::theme::{th, usage, MONO};
use crate::app::{dash, go, with, Dash, Pane};
use crate::help::{self, Block, Callout, Tint, Topic, Visual, TOPICS};

fn color(t: Tint) -> Hsla {
    let c = th();
    match t {
        Tint::Accent => c.accent,
        Tint::Secondary => c.secondary,
        Tint::Blue => c.blue,
        Tint::Brown => c.brown,
        Tint::Cyan => c.cyan,
        Tint::Gray => c.gray,
        Tint::Green => c.green,
        Tint::Indigo => c.indigo,
        Tint::Mint => c.mint,
        Tint::Orange => c.orange,
        Tint::Pink => c.pink,
        Tint::Purple => c.purple,
        Tint::Red => c.red,
        Tint::Teal => c.teal,
    }
}

/// Opens Help on `topic`, with the search cleared so its card shows.
pub fn open(cx: &mut gpui::App, topic: &'static str) {
    go(cx, Pane::Help);
    let input = with(cx, |d, _| {
        d.ui.help_focus = Some(topic);
        d.ui.help_input.clone()
    });
    input.update(cx, |i, cx| i.set_text("", cx));
    jump(cx, topic);
}

/// Scrolls to a topic's card: item 0 of the list is the grid.
fn jump(cx: &mut gpui::App, topic: &str) {
    if let Some(i) = TOPICS.iter().position(|t| t.id == topic) {
        with(cx, |d, _| d.ui.help_scroll.scroll_to_top_of_item(i + 1));
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Text { text: String, bold: bool, code: bool },
    Icon(String),
}

/// Inline Markdown (`**bold**`, `\`code\``) and `{sym:name}` to pieces.
fn parse(s: &str) -> Vec<Piece> {
    let (mut out, mut cur, mut bold, mut code) = (Vec::new(), String::new(), false, false);
    let mut rest = s;
    let push = |out: &mut Vec<Piece>, cur: &mut String, bold, code| {
        if !cur.is_empty() {
            out.push(Piece::Text { text: std::mem::take(cur), bold, code });
        }
    };
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("**").filter(|_| !code) {
            push(&mut out, &mut cur, bold, code);
            bold = !bold;
            rest = r;
        } else if let Some(r) = rest.strip_prefix('`') {
            push(&mut out, &mut cur, bold, code);
            code = !code;
            rest = r;
        } else if let Some((name, r)) = rest.strip_prefix("{sym:").and_then(|r| r.split_once('}')) {
            push(&mut out, &mut cur, bold, code);
            out.push(Piece::Icon(name.to_string()));
            rest = r;
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            cur.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    push(&mut out, &mut cur, bold, code);
    out
}

fn mark() -> Hsla {
    th().yellow.opacity(0.45)
}

/// One run of styled text with the search terms marked.
fn styled(pieces: &[Piece], terms: &[String]) -> StyledText {
    let (mut text, mut spans, mut fonts) = (String::new(), Vec::new(), Vec::new());
    for p in pieces {
        let Piece::Text { text: s, bold, code } = p else { continue };
        let from = text.len();
        text.push_str(s);
        spans.push((from..text.len(), *bold));
        if *code {
            fonts.push((from..text.len(), SharedString::from(MONO)));
        }
    }
    // Char ranges from the search, as byte ranges.
    let at: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    let marks: Vec<_> = help::highlights(&text, terms).into_iter().map(|r| at[r.start]..at[r.end]).collect();
    // Highlights may not overlap: cut the text at every edge.
    // A font override applies only to runs that lie wholly inside it, so its edges cut too.
    let mut cuts: Vec<usize> = spans.iter().map(|s| &s.0).chain(&marks).flat_map(|r| [r.start, r.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let runs: Vec<_> = cuts
        .windows(2)
        .map(|w| {
            let bold = spans.iter().any(|(r, b)| *b && r.contains(&w[0]));
            let marked = marks.iter().any(|r| r.contains(&w[0]));
            let style = HighlightStyle {
                font_weight: bold.then_some(FontWeight::BOLD),
                background_color: marked.then(mark),
                ..Default::default()
            };
            (w[0]..w[1], style)
        })
        .collect();
    StyledText::new(text).with_highlights(runs).with_font_family_overrides(fonts)
}

/// A wrapping paragraph. Text with inline icons is laid out word by word.
fn para(s: &str, terms: &[String]) -> AnyElement {
    let pieces = parse(s);
    if !pieces.iter().any(|p| matches!(p, Piece::Icon(_))) {
        return div().min_w_0().line_height(px(18.)).child(styled(&pieces, terms)).into_any_element();
    }
    let mut row = div().min_w_0().flex().flex_wrap().items_center().line_height(px(18.));
    let mut word: Vec<Piece> = Vec::new();
    let flush = |row: Div, word: &mut Vec<Piece>| {
        if word.is_empty() {
            return row;
        }
        let w = std::mem::take(word);
        row.child(div().whitespace_nowrap().child(styled(&w, terms)))
    };
    for p in pieces {
        match p {
            Piece::Icon(name) => {
                row = flush(row, &mut word);
                row = row.child(icon(&name, 13., th().text));
            }
            Piece::Text { text, bold, code } => {
                for w in text.split_inclusive(' ') {
                    word.push(Piece::Text { text: w.to_string(), bold, code });
                    if w.ends_with(' ') {
                        row = flush(row, &mut word);
                    }
                }
            }
        }
    }
    flush(row, &mut word).into_any_element()
}

fn visual(v: &Visual) -> AnyElement {
    match v {
        Visual::Symbol(name, c) => icon(name, 15., color(*c)).into_any_element(),
        Visual::Badge(text, c) => capsule(*text, th().text, color(*c).opacity(0.15)).font_family(MONO).into_any_element(),
        Visual::Dot(c) => div().size(px(8.)).rounded_full().bg(color(*c)).into_any_element(),
        Visual::UsageGradient => div()
            .flex()
            .w(px(40.))
            .h(px(8.))
            .rounded_full()
            .overflow_hidden()
            .child(ramp(0., 50.))
            .child(ramp(50., 100.))
            .into_any_element(),
        Visual::FullResetBadge => super::gauge::reset_badge(1, false, false, "Full reset", false).into_any_element(),
    }
}

fn ramp(a: f64, b: f64) -> Div {
    div().flex_1().h_full().bg(gpui::linear_gradient(
        90.,
        gpui::linear_color_stop(usage(a), 0.),
        gpui::linear_color_stop(usage(b), 1.),
    ))
}

const BURN_LEVELS: [(&str, &str); 6] = [
    ("\u{1f40c}", "over 5h"),
    ("\u{1f422}", "3-5h"),
    ("\u{1f407}", "1.5-3h"),
    ("\u{1f40e}", "30m-1.5h"),
    ("\u{1f406}", "under 30m"),
    ("\u{1f680}", "5%/min for 3 min, or 10%/min"),
];

fn demo_ring() -> Div {
    let now = crate::app::unix_now();
    let w = crate::model::UiWindow {
        present: true,
        percent: 62.,
        color: claude_dashboard_core::colors::usage_color(62.),
        reset_label: crate::ping::clock(now + 8_100., local_offset_at(now + 8_100.)),
        countdown: "2:15".into(),
        countdown_color: claude_dashboard_core::colors::countdown_color(8_100., 18_000.),
        remaining: Some(8_100.),
        total: 18_000.,
        ..Default::default()
    };
    gauge(&w, GaugeOpts { id: "help-demo".into(), label: "5h", compact: false, on: None, hovered: None, frame: crate::animal_clock::ClockFrame::IDLE })
}

fn block(b: &Block, i: usize, terms: &[String]) -> AnyElement {
    let t = th();
    match b {
        Block::Text(s) => para(s, terms),
        Block::Subheading(s) => div()
            .pt(px(2.))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.secondary)
            .child(para(s, terms))
            .into_any_element(),
        Block::Steps(steps, c) => div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(steps.iter().enumerate().map(|(n, s)| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(18.))
                            .flex_none()
                            .rounded_full()
                            .bg(color(*c))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(gpui::white())
                            .child(format!("{}", n + 1)),
                    )
                    .child(div().flex_1().min_w_0().child(para(s, terms)))
            }))
            .into_any_element(),
        Block::Row(s, v) => div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().w(px(44.)).flex_none().flex().justify_center().child(visual(v)))
            .child(div().flex_1().min_w_0().child(para(s, terms)))
            .into_any_element(),
        Block::Callout(kind, s) => {
            let (name, c) = match kind {
                Callout::Tip => ("bulb", t.yellow),
                Callout::Note => ("info", t.blue),
                Callout::Warning => ("warn", t.orange),
            };
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(c.opacity(0.1))
                .text_size(px(12.))
                .child(div().pt(px(2.)).child(icon(name, 13., c)))
                .child(div().flex_1().min_w_0().child(para(s, terms)))
                .into_any_element()
        }
        Block::Faq(q, a) => div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().pt(px(2.)).child(icon("help", 14., t.secondary)))
                    .child(div().flex_1().min_w_0().child(para(q, terms))),
            )
            .child(div().pl(px(22.)).text_size(px(12.)).text_color(t.secondary).child(para(a, terms)))
            .into_any_element(),
        Block::Code(code) => {
            let copied = dash_copied() == Some(*code);
            let code = *code;
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(t.primary.opacity(0.05))
                .child(div().flex_1().min_w_0().font_family(MONO).text_size(px(12.)).line_height(px(17.)).children(
                    code.lines().map(|l| {
                        styled(&[Piece::Text { text: if l.is_empty() { " ".into() } else { l.to_string() }, bold: false, code: false }], terms)
                    }),
                ))
                .child(
                    Btn::new(("copy", i), if copied { "Copied" } else { "Copy" })
                        .icon(if copied { "check" } else { "copy" })
                        .small()
                        .tip("Copy to the clipboard")
                        .click(move |_, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                            COPIED.with(|c| c.set(Some(code)));
                            with(cx, |_, _| ());
                        }),
                )
                .into_any_element()
        }
        Block::RingDemo(lines) => div()
            .flex()
            .items_center()
            .gap(px(20.))
            .child(demo_ring().flex_none())
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(8.)).children(lines.iter().map(|l| para(l, terms))))
            .into_any_element(),
        Block::BurnRateScale => div()
            .flex()
            .gap(px(6.))
            .children(BURN_LEVELS.iter().map(|(animal, range)| {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(2.))
                    .py(px(6.))
                    .px(px(4.))
                    .rounded(px(8.))
                    .bg(t.primary.opacity(0.04))
                    .child(div().text_size(px(17.)).line_height(px(24.)).child(*animal))
                    .child(div().text_size(px(10.)).line_height(px(13.)).text_center().text_color(t.secondary).child(*range))
            }))
            .into_any_element(),
    }
}

thread_local! {
    /// The snippet last copied, for its button's "Copied".
    static COPIED: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

fn dash_copied() -> Option<&'static str> {
    COPIED.with(|c| c.get())
}

fn card(topic: &Topic, blocks: &[&Block], terms: &[String]) -> Div {
    let t = th();
    let line = |s: &str| styled(&[Piece::Text { text: s.to_string(), bold: false, code: false }], terms);
    div()
        .flex_none()
        .p(px(16.))
        .rounded(px(12.))
        .bg(t.card)
        .border_1()
        .border_color(t.primary.opacity(0.06))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div().flex().items_center().gap(px(10.)).child(tile(topic.icon, color(topic.tint), 30.)).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(div().font_weight(FontWeight::BOLD).child(line(topic.title)))
                    .child(div().text_size(px(12.)).text_color(t.secondary).child(line(topic.subtitle))),
            ),
        )
        .child(hline())
        .children(blocks.iter().enumerate().map(|(i, b)| block(b, i, terms)))
}

fn chip(topic: &'static Topic) -> impl IntoElement {
    div()
        .id(topic.id)
        .px(px(8.))
        .py(px(6.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .bg(th().primary.opacity(0.04))
        .hover(|s| s.bg(th().primary.opacity(0.10)))
        .child(tile(topic.icon, color(topic.tint), 20.))
        .child(div().min_w_0().truncate().child(topic.title))
        .tooltip(super::kit::tip(format!("Jump to {}", topic.title)))
        .on_click(move |_, _, cx| jump(cx, topic.id))
}

pub fn pane(d: &Dash, window: &gpui::Window, cx: &gpui::App) -> AnyElement {
    let t = th();
    let query = d.ui.help_input.read(cx).text().to_string();
    let terms = help::terms(&query);
    let results = help::search(&query);
    let field = div()
        .id("help-search")
        .w(px(240.))
        .occlude()
        .child(d.ui.help_input.clone())
        .tooltip(super::kit::tip("Search every Help topic (Ctrl+F)"));
    let first = if terms.is_empty() {
        // macOS `GridItem(.adaptive(minimum: 170), spacing: 8)`.
        let cols = ((content_width(d, window) + 8.) / 178.).floor().clamp(1., 14.) as u16;
        div().flex_none().grid().grid_cols(cols).gap(px(8.)).children(TOPICS.iter().map(chip))
    } else if results.is_empty() {
        div()
            .flex_none()
            .pt(px(40.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(icon("search", 26., t.tertiary))
            .child(div().font_weight(FontWeight::BOLD).child(format!("No results for \u{201c}{}\u{201d}", query.trim())))
            .child(div().text_color(t.secondary).child("Try fewer or other words."))
    } else {
        div().flex_none().h(px(0.)).mb(px(-16.))
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(pane_header("Help", vec![field.into_any_element()]))
        .child(
            scroller("help", &d.ui.help_scroll)
                .px(px(20.))
                .pb(px(20.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(first)
                .children(results.iter().map(|r| card(r.0, &r.1, &terms))),
        )
        .into_any_element()
}

/// Ctrl+F on the Help pane.
pub fn focus_search(window: &mut gpui::Window, cx: &mut gpui::App) {
    use gpui::Focusable;
    let d = dash();
    let d = d.read(cx);
    if d.pane == Pane::Help {
        let h = d.ui.help_input.read(cx).focus_handle(cx);
        window.focus(&h, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_parses_bold_code_and_icons() {
        let text = |s: &str, bold, code| Piece::Text { text: s.into(), bold, code };
        assert_eq!(
            parse("tick {sym:bolt} on **a card** or `x`"),
            vec![text("tick ", false, false), Piece::Icon("bolt".into()), text(" on ", false, false), text("a card", true, false), text(" or ", false, false), text("x", false, true)]
        );
    }

    #[test]
    fn every_help_icon_is_embedded() {
        let has = |n: &str| super::super::assets::bytes(&format!("icons/{n}.svg")).is_some();
        for t in TOPICS {
            assert!(has(t.icon), "{}", t.icon);
            for b in t.blocks {
                let texts: Vec<&str> = match b {
                    Block::Text(s) | Block::Subheading(s) | Block::Callout(_, s) => vec![s],
                    Block::Row(s, v) => {
                        if let Visual::Symbol(n, _) = v {
                            assert!(has(n), "{n}");
                        }
                        vec![s]
                    }
                    Block::Steps(s, _) | Block::RingDemo(s) => s.to_vec(),
                    Block::Faq(q, a) => vec![q, a],
                    _ => vec![],
                };
                for p in texts.iter().flat_map(|s| parse(s)) {
                    if let Piece::Icon(n) = p {
                        assert!(has(&n), "{n}");
                    }
                }
            }
        }
    }
}
