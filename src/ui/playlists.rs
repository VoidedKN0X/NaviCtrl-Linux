// SPDX-License-Identifier: GPL-3.0-only
//! The Playlists tab (PlaylistsScreen.kt): your playlists and the ones others shared on your
//! server, with a button to make a new one.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::models::Playlist;
use crate::data::accounts;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::list::{Row, RowList, under_bars};
use crate::ui::rows::{self, SongCtx};
use crate::ui::window::Window;
use crate::ui::{fmt, images, widgets};

/// One playlist: cover, name, song count and length, and who made it when it isn't yours.
fn playlist_row(win: &Window, pl: &Playlist, user: &str) -> gtk::Widget {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    r.add_css_class("playlist-row");
    let url = accounts::client().and_then(|c| c.cover_art_url(pl.cover_art.as_deref(), 160));
    r.append(&images::art(url.as_deref(), 56, 56, Some("icon:view-list-bullet-symbolic"), "track-thumb"));
    let tx = gtk::Box::new(gtk::Orientation::Vertical, 2);
    tx.set_valign(gtk::Align::Center);
    tx.set_hexpand(true);
    tx.append(&gtk::Label::builder().label(&pl.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["song-title"]).build());
    let mut parts = vec![fmt::songs(pl.song_count)];
    if let Some(l) = fmt::length(pl.duration) {
        parts.push(l);
    }
    if !pl.owned_by(user) {
        if let Some(o) = &pl.owner {
            parts.push(f("by {a0}", &[("a0", o)]));
        }
    }
    tx.append(&gtk::Label::builder().label(parts.join("  ·  ")).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label", "caption"]).build());
    r.append(&tx);
    let more = gtk::Button::builder().icon_name("view-more-symbolic").tooltip_text(f("More for {a0}", &[("a0", &pl.name)])).css_classes(["flat"]).focus_on_click(false).valign(gtk::Align::Center).build();
    let (w, p2) = (win.clone(), pl.clone());
    more.connect_clicked(move |_| rows::playlist_sheet(&w, &p2));
    r.append(&more);
    let b = gtk::Button::builder().css_classes(["list-button"]).child(&r).build();
    // A button takes the tap on its way in, so before the button inside it: its turn comes after.
    for c in b.observe_controllers().iter::<gtk::glib::Object>().flatten() {
        if let Ok(g) = c.downcast::<gtk::GestureClick>() {
            g.set_propagation_phase(gtk::PropagationPhase::Bubble);
        }
    }
    let (w, id) = (win.clone(), pl.id.clone());
    rows::on_tap(&b, move || crate::ui::detail::open_playlist(&w, &id));
    let (w, p2) = (win.clone(), pl.clone());
    rows::on_long_press(&b, move || rows::playlist_sheet(&w, &p2));
    b.upcast()
}

pub fn new_playlist(win: &Window) {
    let w = win.clone();
    widgets::prompt(win, t("New playlist"), None, "", t("Name"), t("Create"), gtk::InputPurpose::FreeForm, move |name| {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let Ok(c) = accounts::require() else { return };
        let n2 = name.clone();
        widgets::act(&w, async move { c.create_playlist(&n2, &[]).await.map(|_| ()) }, &f("Created {a0}", &[("a0", &name)]), rows::playlists_changed);
    });
}

pub fn tab(win: &Window) -> (gtk::Widget, Vec<gtk::Widget>) {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.append(&widgets::tab_title(win, t("Playlists")));
    let stack = gtk::Stack::builder().vhomogeneous(false).vexpand(true).transition_type(gtk::StackTransitionType::Crossfade).build();
    outer.append(&stack);
    let load: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));
    let l: Rc<dyn Fn(bool)> = {
        let (w, stack, me) = (win.clone(), stack.clone(), load.clone());
        Rc::new(move |quiet: bool| {
            if accounts::active().is_some_and(|s| s.account.is_local()) && crate::api::local::unreadable() {
                if let Some(c) = stack.child_by_name("content") {
                    stack.remove(&c);
                }
                stack.add_named(&crate::ui::you::unreadable_view(&w), Some("content"));
                stack.set_visible_child_name("content");
                return;
            }
            let Some(c) = accounts::client() else { return };
            if !quiet || stack.child_by_name("content").is_none() {
                if stack.child_by_name("loading").is_none() {
                    stack.add_named(&widgets::loading(), Some("loading"));
                }
                stack.set_visible_child_name("loading");
            }
            let user = c.username.clone();
            let (w, stack, me) = (w.clone(), stack.clone(), me.clone());
            rt::spawn_local(async move {
                let r = rt::run(async move { c.playlists().await }).await;
                if let Some(old) = stack.child_by_name("content") {
                    stack.remove(&old);
                }
                let retry = me.borrow().clone();
                let view: gtk::Widget = match r {
                    Err(e) => widgets::above_bars(widgets::error_view(&e, move || {
                        if let Some(r) = &retry {
                            r(false)
                        }
                    }))
                    .upcast(),
                    Ok(lists) if lists.is_empty() => {
                        let w2 = w.clone();
                        widgets::above_bars(widgets::empty_with_button("view-list-bullet-symbolic", t("No playlists yet"), Some(t("Make one here, or use Add to playlist in any song's menu.")), t("New playlist"), move || new_playlist(&w2))).upcast()
                    }
                    Ok(lists) => {
                        let count = widgets::label(&p("{n} playlist", "{n} playlists", lists.len() as i64, &[]));
                        count.set_margin_start(18);
                        count.set_margin_bottom(8);
                        let mut rows = vec![Row::Widget(count.upcast())];
                        rows.extend(lists.iter().map(|pl| Row::Widget(playlist_row(&w, pl, &user))));
                        rows.push(Row::Widget(under_bars()));
                        let list = RowList::new(&w, rows, vec![], SongCtx::default(), None);
                        if let Some(r) = me.borrow().clone() {
                            crate::ui::pull::on_pull(&list.scroller, move || r(true));
                        }
                        list.scroller.clone().upcast()
                    }
                };
                stack.add_named(&view, Some("content"));
                stack.set_visible_child_name("content");
            });
        })
    };
    load.replace(Some(l.clone()));
    // The load closure holds itself (through `load`): let go when the screen goes.
    {
        let load = load.clone();
        crate::ui::release::on_close(&stack, move || drop(load.take()));
    }
    l(false);
    {
        let l2 = l.clone();
        rows::watch_playlists(&stack, move || l2(true));
        let l2 = l.clone();
        accounts::watch(&stack, move || l2(false));
    }
    let add = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(t("New playlist")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    add.connect_clicked(move |_| new_playlist(&w));
    // The stations are on the server's list; music on this phone has none.
    let radio = gtk::Button::builder().icon_name(crate::ui::stations::ICON).tooltip_text(t("Radio")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    radio.connect_clicked(move |_| crate::ui::stations::open(&w));
    let r2 = radio.clone();
    let fill = move || r2.set_visible(!accounts::active().is_some_and(|s| s.account.is_local()));
    fill();
    accounts::watch(&stack, fill);
    (outer.upcast(), vec![radio.upcast(), add.upcast()])
}
