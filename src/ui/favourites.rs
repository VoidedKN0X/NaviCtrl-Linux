// SPDX-License-Identifier: GPL-3.0-only
//! The Favourites tab (ListScreens.kt FavouritesScreen): your favourite songs, albums and artists.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::api::models::Starred;
use crate::data::{accounts, stars};
use crate::i18n::t;
use crate::rt;
use crate::ui::list::{Row, RowList, bottom_space};
use crate::ui::rows::{self, SongCtx};
use crate::ui::widgets;
use crate::ui::window::Window;

fn nothing(body: &str) -> gtk::Widget {
    widgets::empty("emote-love-symbolic", t("Nothing here yet"), Some(body)).upcast()
}

pub fn tab(win: &Window) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.append(&widgets::tab_title(win, t("Favourites")));
    let which = Rc::new(Cell::new(0u8));
    let stack = gtk::Stack::builder().vhomogeneous(false).vexpand(true).transition_type(gtk::StackTransitionType::Crossfade).build();
    let data: Rc<RefCell<Option<Starred>>> = Rc::new(RefCell::new(None));
    let show: Rc<dyn Fn()> = {
        let (w, stack, data, which) = (win.clone(), stack.clone(), data.clone(), which.clone());
        Rc::new(move || {
            let Some(s) = data.borrow().clone() else { return };
            if let Some(c) = stack.child_by_name("content") {
                stack.remove(&c);
            }
            let view: gtk::Widget = match which.get() {
                0 if s.song.is_empty() => nothing(t("Tap the heart on any song to keep it here.")),
                0 => {
                    let songs = s.song.clone();
                    let (a, b, c) = (songs.clone(), songs.clone(), songs.clone());
                    let mut rows = vec![Row::Widget(rows::play_shuffle(move || crate::music::play(a.clone(), 0), move || crate::music::shuffle(b.clone())).upcast())];
                    rows.extend((0..songs.len()).map(Row::Song));
                    rows.push(Row::Widget(bottom_space(widgets::BOTTOM_CLEARANCE + 70)));
                    let ctx = SongCtx { on_play: Rc::new(move |i| crate::music::play(c.clone(), i)), ..Default::default() };
                    RowList::new(&w, rows, songs.into_iter().map(Some).collect(), ctx, None).scroller.clone().upcast()
                }
                1 if s.album.is_empty() => nothing(t("Favourite albums show up here.")),
                2 if s.artist.is_empty() => nothing(t("Favourite artists show up here.")),
                n => {
                    let mut rows: Vec<Row> = if n == 1 { s.album.iter().map(|a| Row::Widget(rows::album_row(&w, a))).collect() } else { s.artist.iter().map(|a| Row::Widget(rows::artist_row(&w, a))).collect() };
                    rows.push(Row::Widget(bottom_space(widgets::BOTTOM_CLEARANCE + 70)));
                    RowList::new(&w, rows, vec![], SongCtx::default(), None).scroller.clone().upcast()
                }
            };
            stack.add_named(&view, Some("content"));
            stack.set_visible_child_name("content");
        })
    };
    let me: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));
    let load: Rc<dyn Fn(bool)> = {
        let (w, stack, data, show, me) = (win.clone(), stack.clone(), data.clone(), show.clone(), me.clone());
        Rc::new(move |quiet: bool| {
            // Music on this phone keeps its favourites in a file that may not open.
            if accounts::active().is_some_and(|s| s.account.is_local()) && crate::api::local::unreadable() {
                if let Some(c) = stack.child_by_name("content") {
                    stack.remove(&c);
                }
                stack.add_named(&crate::ui::you::unreadable_view(&w), Some("content"));
                stack.set_visible_child_name("content");
                return;
            }
            let Some(c) = accounts::client() else { return };
            if !quiet || data.borrow().is_none() {
                if stack.child_by_name("loading").is_none() {
                    stack.add_named(&widgets::loading(), Some("loading"));
                }
                stack.set_visible_child_name("loading");
            }
            let (stack, data, show, retry) = (stack.clone(), data.clone(), show.clone(), me.borrow().clone());
            rt::spawn_local(async move {
                match rt::run(async move { c.starred().await }).await {
                    Ok(s) => {
                        data.replace(Some(s));
                        show();
                    }
                    Err(e) => {
                        if let Some(c) = stack.child_by_name("content") {
                            stack.remove(&c);
                        }
                        stack.add_named(
                            &widgets::error_view(&e, move || {
                                if let Some(r) = &retry {
                                    r(false)
                                }
                            }),
                            Some("content"),
                        );
                        stack.set_visible_child_name("content");
                    }
                }
            });
        })
    };
    let chips = {
        let (which, show) = (which.clone(), show.clone());
        widgets::chips(vec![(0u8, t("Songs").to_string()), (1, t("Albums").to_string()), (2, t("Artists").to_string())], Some(0), move |v| {
            which.set(v);
            show();
        })
    };
    outer.append(&chips);
    outer.append(&stack);
    me.replace(Some(load.clone()));
    // The load closure holds itself (through `me`): let go when the screen goes.
    {
        let me = me.clone();
        crate::ui::release::on_close(&stack, move || drop(me.take()));
    }
    load(false);
    // Hearts changed anywhere (including here) refresh the list, a moment later.
    {
        let l = load.clone();
        let pending = Rc::new(Cell::new(false));
        stars::watch(&stack, move || {
            if pending.replace(true) {
                return;
            }
            let (l, p) = (l.clone(), pending.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                p.set(false);
                l(true);
            });
        });
        let l = load.clone();
        accounts::watch(&stack, move || l(false));
    }
    outer.upcast()
}
