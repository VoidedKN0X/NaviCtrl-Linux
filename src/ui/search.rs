// SPDX-License-Identifier: GPL-3.0-only
//! The Search tab (SearchScreen.kt): songs, albums and artists as you type.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::accounts;
use crate::i18n::t;
use crate::rt;
use crate::ui::list::{Row, RowList, under_bars};
use crate::ui::rows::{self, SongCtx};
use crate::ui::widgets;
use crate::ui::window::Window;

pub fn tab(win: &Window) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.append(&widgets::tab_title(win, t("Search")));
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Songs, albums, artists")).css_classes(["search-field"]).margin_start(18).margin_end(18).search_delay(300).build();
    crate::ui::hint::fits(&entry);
    crate::ui::widgets::said_as(&entry, t("Songs, albums, artists"));
    outer.append(&entry);
    let busy = gtk::ProgressBar::builder().css_classes(["ctrl-progress", "accent"]).margin_start(34).margin_end(34).margin_top(4).visible(false).build();
    outer.append(&busy);
    let stack = gtk::Stack::builder().vhomogeneous(false).vexpand(true).build();
    outer.append(&stack);
    let set = {
        let stack = stack.clone();
        move |w: gtk::Widget| {
            if let Some(c) = stack.child_by_name("content") {
                stack.remove(&c);
            }
            stack.add_named(&w, Some("content"));
            stack.set_visible_child_name("content");
        }
    };
    set(widgets::above_bars(widgets::empty("system-search-symbolic", t("Search your library"), Some(t("Find any song, album or artist on your server.")))).upcast());
    let generation = Rc::new(Cell::new(0u64));
    let pulse: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
    let w = win.clone();
    entry.connect_search_changed(move |e| {
        let q = e.text().trim().to_string();
        let n = generation.get() + 1;
        generation.set(n);
        if q.is_empty() {
            busy.set_visible(false);
            // A pulsed bar keeps animating (and the frame clock running) even hidden.
            busy.set_fraction(0.0);
            set(widgets::above_bars(widgets::empty("system-search-symbolic", t("Search your library"), Some(t("Find any song, album or artist on your server.")))).upcast());
            return;
        }
        let Some(c) = accounts::client() else { return };
        let (generation, set, busy, w, pulse) = (generation.clone(), set.clone(), busy.clone(), w.clone(), pulse.clone());
        busy.set_visible(true);
        if let Some(id) = pulse.take() {
            id.remove();
        }
        let b2 = busy.clone();
        pulse.set(Some(glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
            b2.pulse();
            glib::ControlFlow::Continue
        })));
        rt::spawn_local(async move {
            let r = rt::run(async move { c.search(&q).await }).await;
            if generation.get() != n {
                return;
            }
            busy.set_visible(false);
            // A pulsed bar keeps animating (and the frame clock running) even hidden.
            busy.set_fraction(0.0);
            if let Some(id) = pulse.take() {
                id.remove();
            }
            match r {
                Err(e) => set(widgets::above_bars(widgets::empty("edit-find-symbolic", t("Search failed"), Some(&crate::ui::util::humanize(&e)))).upcast()),
                Ok(r) if r.song.is_empty() && r.album.is_empty() && r.artist.is_empty() => set(widgets::above_bars(widgets::empty("edit-find-symbolic", t("Nothing found"), Some(t("Try fewer or different words.")))).upcast()),
                Ok(r) => {
                    let mut rows = vec![];
                    if !r.artist.is_empty() {
                        rows.push(Row::Widget(rows::section(t("Artists")).upcast()));
                        rows.push(Row::Widget(rows::card_row(r.artist.iter().map(|a| rows::artist_tile(&w, a, 96)).collect()).upcast()));
                    }
                    if !r.album.is_empty() {
                        rows.push(Row::Widget(rows::section(t("Albums")).upcast()));
                        rows.push(Row::Widget(rows::card_row(r.album.iter().map(|a| rows::album_card(&w, a, 140)).collect()).upcast()));
                    }
                    if !r.song.is_empty() {
                        rows.push(Row::Widget(rows::section(t("Songs")).upcast()));
                        rows.extend((0..r.song.len()).map(Row::Song));
                    }
                    rows.push(Row::Widget(under_bars()));
                    let songs = r.song.clone();
                    let ctx = SongCtx { on_play: Rc::new(move |i| crate::music::play(songs.clone(), i)), ..Default::default() };
                    let list = RowList::new(&w, rows, r.song.into_iter().map(Some).collect(), ctx, None);
                    set(list.scroller.clone().upcast());
                }
            }
        });
    });
    // For checking the screen on a device: NAVICTRL_SEARCH="words" searches straight away.
    if let Ok(q) = crate::hook!("NAVICTRL_SEARCH") {
        entry.set_text(&q);
    }
    outer.upcast()
}
