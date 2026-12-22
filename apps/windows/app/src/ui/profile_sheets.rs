//! The sheets of the profile screens (macOS `AddProfileSheet`, `AddAccountsSheet`) and the
//! wizard's "Add to profiles" list.

use std::collections::BTreeSet;

use gpui::{div, prelude::*, px, AnyElement, Div, FontWeight, SharedString};

use super::kit::{avatar, caption, checkbox, modal, sheet, Btn};
use super::theme::{avatar_tint, th};
use crate::app::Dash;
use crate::{profile_actions as actions, profiles, wizard};

pub fn layers(d: &Dash) -> Vec<AnyElement> {
    [add_profile(d), add_accounts(d)].into_iter().flatten().collect()
}

fn add_profile(d: &Dash) -> Option<AnyElement> {
    let s = d.profiles.adding.as_ref()?;
    let t = th();
    let field = |name: &'static str, control: Div| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().w(px(52.)).flex_none().text_right().child(name))
            .child(control.flex_1().min_w_0())
    };
    let folder = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().min_w_0().child(d.ui.path_input.clone()))
        .child(
            Btn::new("browse", "Browse\u{2026}")
                .tip("Choose a folder for this profile's Claude Code settings")
                .click(|_, cx| actions::browse(cx)),
        );
    Some(modal(
        sheet(460.)
            .p(px(20.))
            .gap(px(14.))
            .child(div().text_size(px(15.)).line_height(px(20.)).font_weight(FontWeight::BOLD).child("Add Profile"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field("Name", div().child(d.ui.name_input.clone())))
                    .child(field("Folder", folder)),
            )
            .child(
                caption("Claude Code keeps this profile's login and settings in the folder. It is created when missing and never deleted by this app.")
                    .text_size(px(10.)),
            )
            .children(s.error.map(|e| caption(e).text_size(px(10.)).text_color(t.red)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(Btn::new("cancel", "Cancel").tip("Close without adding a profile").click(|_, cx| actions::close_add(cx)))
                    .child(Btn::new("save", "Save").prominent().tip("Create the profile").click(|_, cx| actions::save_add(cx))),
            ),
    ))
}

fn add_accounts(d: &Dash) -> Option<AnyElement> {
    let (profile_id, ticked) = d.profiles.adding_accounts.as_ref()?;
    let profile = profiles::get().store().profile(profile_id)?;
    let list = d.addable_accounts(&profile).into_iter().map(|row| {
        let r = d.ui_row(row);
        let id = r.id.clone();
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(checkbox(SharedString::from(format!("add-{}", r.id)), "", ticked.contains(&r.id), true, move |_, _, cx| {
                actions::tick_account(cx, &id)
            }))
            .child({
                let id = r.id.clone();
                div()
                    .id(SharedString::from(format!("add-name-{}", r.id)))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(avatar(&r.initial, avatar_tint(r.avatar), 20.))
                    .child(div().min_w_0().truncate().child(if r.email.is_empty() { r.name.clone() } else { r.email.clone() }))
                    .on_click(move |_, _, cx| actions::tick_account(cx, &id))
            })
    });
    Some(modal(
        sheet(380.)
            .p(px(20.))
            .gap(px(12.))
            .child(div().font_weight(FontWeight::BOLD).child("Add accounts to this profile"))
            .child(
                div()
                    .id("add-accounts-list")
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(list.map(|r| r.flex_none()).collect::<Vec<_>>()),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Btn::new("cancel", "Cancel").tip("Close without adding accounts").click(|_, cx| actions::close_add_accounts(cx)),
                    )
                    .child(
                        Btn::new("add-ticked", "Add")
                            .prominent()
                            .disabled(ticked.is_empty())
                            .tip("Add the ticked accounts to this profile")
                            .click(|_, cx| actions::add_ticked_accounts(cx)),
                    ),
            ),
    ))
}

/// Which profiles the wizard's new accounts join; only with two or more profiles.
pub fn checklist(ticked: &BTreeSet<String>) -> Option<Div> {
    let all = profiles::get().store().profiles();
    if all.len() < 2 {
        return None;
    }
    Some(
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_size(px(11.)).line_height(px(14.)).font_weight(FontWeight::BOLD).child("Add to profiles"))
            .child(div().id("profile-ticks").max_h(px(72.)).overflow_y_scroll().flex().flex_col().gap(px(2.)).children(
                all.into_iter().map(|p| {
                    let id = p.id.clone();
                    checkbox(SharedString::from(format!("into-{}", p.id)), p.name, ticked.contains(&p.id), true, move |_, _, cx| {
                        wizard::tick_profile(cx, &id)
                    })
                    .flex_none()
                }),
            ))
            .child(caption("With none ticked, new accounts join Default.").text_size(px(10.))),
    )
}
