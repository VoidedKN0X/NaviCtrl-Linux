// SPDX-License-Identifier: GPL-3.0-only
//! A scrolling page of rows that only builds what's on screen (Compose's LazyColumn): headers and
//! other widgets, disc headings and song rows. Song rows are recycled, so a list of tens of
//! thousands of songs scrolls as smoothly as a short one; a song not loaded yet shows as a
//! placeholder row and asks for its page.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::api::models::Song;
use crate::i18n::f;
use crate::ui::rows::{SongCtx, SongRow};
use crate::ui::window::Window;

#[derive(Clone)]
pub enum Row {
    Widget(gtk::Widget),
    /// The song at this index of the list's songs.
    Song(usize),
    Disc(i64),
}

pub struct RowList {
    pub scroller: gtk::ScrolledWindow,
    store: gio::ListStore,
    songs: Rc<RefCell<Vec<Option<Song>>>>,
    /// Song index → position in the list.
    positions: RefCell<Vec<u32>>,
}

impl RowList {
    /// `need` is called for a song row shown before its song is known (the Songs tab's pages).
    pub fn new(win: &Window, rows: Vec<Row>, songs: Vec<Option<Song>>, ctx: SongCtx, need: Option<Rc<dyn Fn(usize)>>) -> Rc<Self> {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let songs = Rc::new(RefCell::new(songs));
        let ctx = Rc::new(ctx);
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 0);
            item.set_child(Some(&cell));
        });
        {
            let (w, ctx, songs, need) = (win.clone(), ctx.clone(), songs.clone(), need.clone());
            factory.connect_bind(move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().unwrap();
                let Some(cell) = item.child().and_downcast::<gtk::Box>() else { return };
                let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() else { return };
                let row = obj.borrow::<Row>().clone();
                while let Some(c) = cell.first_child() {
                    cell.remove(&c);
                }
                match row {
                    Row::Widget(widget) => {
                        if let Some(p) = widget.parent() {
                            if let Some(b) = p.downcast_ref::<gtk::Box>() {
                                b.remove(&widget);
                            } else {
                                widget.unparent();
                            }
                        }
                        cell.append(&widget);
                        item.set_activatable(false);
                        item.set_selectable(false);
                    }
                    Row::Disc(n) => {
                        let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                        b.add_css_class("disc-header");
                        b.append(&gtk::Box::builder().css_classes(["status-dot", "on"]).valign(gtk::Align::Center).build());
                        b.append(&crate::ui::widgets::label(&f("Disc {a0}", &[("a0", &n)])));
                        cell.append(&b);
                        item.set_activatable(false);
                        item.set_selectable(false);
                    }
                    Row::Song(i) => {
                        let sr: Rc<SongRow> = match unsafe { item.data::<Rc<SongRow>>("song-row") } {
                            Some(p) => unsafe { p.as_ref() }.clone(),
                            None => {
                                let r = Rc::new(SongRow::new(&w, ctx.clone()));
                                unsafe { item.set_data("song-row", r.clone()) };
                                r
                            }
                        };
                        let song = songs.borrow().get(i).cloned().flatten();
                        if song.is_none() {
                            if let Some(n) = &need {
                                n(i);
                            }
                        }
                        sr.set(song.map(|s| (s, i)));
                        cell.append(&sr.root);
                        item.set_activatable(false);
                        item.set_selectable(false);
                    }
                }
            });
        }
        factory.connect_unbind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            if let Some(cell) = item.child().and_downcast::<gtk::Box>() {
                while let Some(c) = cell.first_child() {
                    cell.remove(&c);
                }
            }
        });
        let model = gtk::NoSelection::new(Some(store.clone()));
        let view = gtk::ListView::builder().model(&model).factory(&factory).single_click_activate(false).css_classes(["row-list"]).build();
        {
            let (store, ctx, songs) = (store.clone(), ctx.clone(), songs.clone());
            view.connect_activate(move |_, pos| {
                let Some(obj) = store.item(pos).and_downcast::<glib::BoxedAnyObject>() else { return };
                if let Row::Song(i) = *obj.borrow::<Row>() {
                    if songs.borrow().get(i).is_some_and(|s| s.is_some()) {
                        (ctx.on_play)(i);
                    }
                }
            });
        }
        let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&view).build();
        let me = Rc::new(Self { scroller, store, songs, positions: RefCell::new(vec![]) });
        me.set_rows(rows);
        me
    }

    /// Replaces every row.
    pub fn set_rows(&self, rows: Vec<Row>) {
        let mut positions = vec![u32::MAX; self.songs.borrow().len()];
        let objs: Vec<glib::BoxedAnyObject> = rows
            .into_iter()
            .enumerate()
            .map(|(p, r)| {
                if let Row::Song(i) = r {
                    if i < positions.len() {
                        positions[i] = p as u32;
                    }
                }
                glib::BoxedAnyObject::new(r)
            })
            .collect();
        self.positions.replace(positions);
        self.store.splice(0, self.store.n_items(), &objs);
    }

    /// Fills in songs that arrived (a page of the Songs tab), refreshing their rows.
    pub fn set_songs(&self, start: usize, songs: Vec<Song>) {
        let n = songs.len();
        {
            let mut all = self.songs.borrow_mut();
            for (k, s) in songs.into_iter().enumerate() {
                if let Some(slot) = all.get_mut(start + k) {
                    *slot = Some(s);
                }
            }
        }
        let pos = self.positions.borrow();
        let first = pos.get(start).copied().unwrap_or(u32::MAX);
        if first != u32::MAX && n > 0 {
            let last = pos.get(start + n - 1).copied().unwrap_or(first);
            let count = last - first + 1;
            self.store.items_changed(first, count, count);
        }
    }

    /// Lets go of songs far from the screen (they load again when scrolled back to).
    pub fn forget_songs(&self, start: usize, count: usize) {
        let mut all = self.songs.borrow_mut();
        for i in start..(start + count).min(all.len()) {
            all[i] = None;
        }
    }

    pub fn song(&self, i: usize) -> Option<Song> {
        self.songs.borrow().get(i).cloned().flatten()
    }

}

/// An empty row at the end of a pushed screen's list.
pub fn bottom_space(px: i32) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_size_request(-1, px);
    b.upcast()
}

/// An empty row as tall as the floating tab bar and mini player, so the last row can scroll above them.
pub fn under_bars() -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_size_request(-1, crate::ui::widgets::bars_height());
    let (weak, playing) = (b.downgrade(), std::cell::Cell::new(false));
    crate::music::watch(&b, move |s| {
        if s.has_media() != playing.replace(s.has_media())
            && let Some(b) = weak.upgrade()
        {
            b.set_size_request(-1, crate::ui::widgets::bars_height());
        }
    });
    b.upcast()
}
