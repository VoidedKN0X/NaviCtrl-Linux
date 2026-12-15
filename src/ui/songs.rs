// SPDX-License-Identifier: GPL-3.0-only
//! The Songs tab (SongsScreen.kt): your whole library, A to Z or by date added, artist or album,
//! fetched a page at a time as it scrolls into view so even very large libraries open instantly,
//! with Shuffle all and Play in the hero card, a letter bubble while scrolling, and "Downloaded only".

use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::api::models::{Song, SongSort};
use crate::data::{accounts, downloads, prefs};
use crate::i18n::{p, t};
use crate::rt;
use crate::ui::list::{Row, RowList, bottom_space};
use crate::ui::rows::SongCtx;
use crate::ui::window::Window;
use crate::ui::{fmt, widgets};

const PAGE: usize = 200;
/// Pages kept in memory at once (6,000 songs); the ones furthest from where the list is go first.
const KEPT_PAGES: usize = 30;

/// Which loaded pages to let go so at most `keep` stay: the furthest from `around`.
pub fn pages_to_evict(loaded: &[usize], around: usize, keep: usize) -> Vec<usize> {
    if loaded.len() <= keep {
        return vec![];
    }
    let mut v = loaded.to_vec();
    v.sort_by(|a, b| b.abs_diff(around).cmp(&a.abs_diff(around)).then(a.cmp(b)));
    v.truncate(loaded.len() - keep);
    v
}

fn sort_description(sort: SongSort, asc: bool) -> &'static str {
    match (sort, asc) {
        (SongSort::Title, true) => t("A to Z"),
        (SongSort::Title, false) => t("Z to A"),
        (SongSort::DateAdded, true) => t("oldest added first"),
        (SongSort::DateAdded, false) => t("newest added first"),
        (SongSort::Artist, true) => t("by artist, A to Z"),
        (SongSort::Artist, false) => t("by artist, Z to A"),
        (SongSort::Album, true) => t("by album, A to Z"),
        (SongSort::Album, false) => t("by album, Z to A"),
    }
}

/// Sorts downloaded songs on the phone like the server sorts the full list.
pub fn sort_downloaded(mut songs: Vec<Song>, sort: SongSort, asc: bool) -> Vec<Song> {
    let low = |s: &Option<String>| s.clone().unwrap_or_default().to_lowercase();
    let in_album = |s: &Song| (s.disc_number.unwrap_or(0), s.track.unwrap_or(0));
    match sort {
        SongSort::Title => songs.sort_by_key(|s| s.title.to_lowercase()),
        SongSort::Artist => songs.sort_by(|a, b| (low(&a.artist), low(&a.album), in_album(a)).cmp(&(low(&b.artist), low(&b.album), in_album(b)))),
        SongSort::Album => songs.sort_by(|a, b| (low(&a.album), in_album(a)).cmp(&(low(&b.album), in_album(b)))),
        SongSort::DateAdded => songs.sort_by_key(|s| fmt::iso_to_epoch_ms(s.created.as_deref()).unwrap_or(0)),
    }
    if !asc {
        songs.reverse();
    }
    songs
}

fn scroll_label(s: &Song, sort: SongSort) -> String {
    match sort {
        SongSort::Title => fmt::sort_letter(Some(&s.title)),
        SongSort::Artist => fmt::sort_letter(s.artist.as_deref()),
        SongSort::Album => fmt::sort_letter(s.album.as_deref()),
        SongSort::DateAdded => fmt::parse_iso(s.created.as_deref().unwrap_or("")).and_then(|d| d.to_local().ok()).map(|d| crate::i18n::format_date(&d, "%b %Y")).map(|x| x.to_string()).unwrap_or_else(|| "…".into()),
    }
}

/// The hero card: how many songs, in which order, and the two ways to start them.
fn hero(label: &str, total: usize, sort: SongSort, asc: bool, primary: (&str, Box<dyn Fn()>), secondary: Box<dyn Fn()>) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 14);
    card.add_css_class("ctrl-card");
    card.add_css_class("hero-card");
    card.set_margin_start(20);
    card.set_margin_end(20);
    card.set_margin_bottom(16);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let l = widgets::label(label);
    l.set_hexpand(true);
    top.append(&l);
    let sl = widgets::label(sort_description(sort, asc));
    sl.set_ellipsize(gtk::pango::EllipsizeMode::None);
    top.append(&sl);
    card.append(&top);
    let big = gtk::Label::builder().label(fmt::count(total as i64)).xalign(0.0).css_classes(["big-number"]).build();
    big.update_property(&[gtk::accessible::Property::Label(&p("{a0} song, {a1}", "{a0} songs, {a1}", total as i64, &[("a0", &fmt::count(total as i64)), ("a1", &sort_description(sort, asc))]))]);
    card.append(&big);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let main = gtk::Button::builder().css_classes(["hero-main"]).hexpand(true).build();
    // Both can shrink (ellipsized) when long names in large text don't fit the card.
    main.set_child(Some(&adw::ButtonContent::builder().icon_name("media-playlist-shuffle-symbolic").label(primary.0).can_shrink(true).build()));
    let f1 = primary.1;
    main.connect_clicked(move |_| f1());
    let play = gtk::Button::builder().css_classes(["hero-outline"]).build();
    play.set_child(Some(&adw::ButtonContent::builder().icon_name("media-playback-start-symbolic").label(t("Play")).can_shrink(true).build()));
    play.connect_clicked(move |_| secondary());
    row.append(&main);
    row.append(&play);
    card.append(&row);
    card.upcast()
}

struct Pager {
    sort: SongSort,
    asc: bool,
    list: Option<Rc<RowList>>,
    loaded: BTreeSet<usize>,
    in_flight: HashSet<usize>,
    last_wanted: usize,
    generation: u64,
}

fn load_page(win: &Window, pager: &Rc<RefCell<Pager>>, page: usize) {
    let (sort, asc, generation_now) = {
        let mut pg = pager.borrow_mut();
        if pg.loaded.contains(&page) || pg.in_flight.contains(&page) {
            return;
        }
        pg.in_flight.insert(page);
        (pg.sort, pg.asc, pg.generation)
    };
    let Some(c) = accounts::client() else { return };
    let (pager, _w) = (pager.clone(), win.clone());
    rt::spawn_local(async move {
        let r = rt::run(async move { c.songs_page(page * PAGE, PAGE, sort, asc).await }).await;
        let mut pg = pager.borrow_mut();
        pg.in_flight.remove(&page);
        if pg.generation != generation_now {
            return;
        }
        if let Ok((songs, _)) = r {
            pg.loaded.insert(page);
            if let Some(l) = pg.list.clone() {
                let around = pg.last_wanted;
                let loaded: Vec<usize> = pg.loaded.iter().copied().collect();
                for old in pages_to_evict(&loaded, around, KEPT_PAGES) {
                    pg.loaded.remove(&old);
                    l.forget_songs(old * PAGE, PAGE);
                }
                drop(pg);
                l.set_songs(page * PAGE, songs);
            }
        }
    });
}

/// The Songs tab and its header buttons (Downloaded only, Sort).
pub fn tab(win: &Window) -> (gtk::Widget, Vec<gtk::Widget>) {
    let stack = gtk::Stack::builder().vexpand(true).transition_type(gtk::StackTransitionType::Crossfade).build();
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.append(&widgets::tab_title(t("Songs")));
    outer.append(&stack);
    let pager = Rc::new(RefCell::new(Pager { sort: SongSort::Title, asc: true, list: None, loaded: BTreeSet::new(), in_flight: HashSet::new(), last_wanted: 0, generation: 0 }));
    let build: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let b = {
        let (w, stack, pager, build_ref) = (win.clone(), stack.clone(), pager.clone(), build.clone());
        Rc::new(move || {
            let prefs = prefs::load();
            let (sort, asc) = (prefs.song_sort(), prefs.song_sort_ascending);
            for name in ["content", "message"] {
                if let Some(c) = stack.child_by_name(name) {
                    stack.remove(&c);
                }
            }
            if stack.child_by_name("loading").is_none() {
                stack.add_named(&widgets::loading(), Some("loading"));
            }
            stack.set_visible_child_name("loading");
            {
                let mut pg = pager.borrow_mut();
                pg.generation += 1;
                pg.sort = sort;
                pg.asc = asc;
                pg.list = None;
                pg.loaded.clear();
                pg.in_flight.clear();
            }
            if prefs.downloaded_only {
                show_downloaded(&w, &stack, sort, asc);
                return;
            }
            let Some(c) = accounts::client() else { return };
            let generation_now = pager.borrow().generation;
            let (w, stack, pager, rebuild) = (w.clone(), stack.clone(), pager.clone(), build_ref.borrow().clone());
            rt::spawn_local(async move {
                let r = rt::run(async move { c.songs_page(0, PAGE, sort, asc).await }).await;
                if pager.borrow().generation != generation_now {
                    return;
                }
                match r {
                    Err(e) => {
                        let rb = rebuild.clone();
                        let v = widgets::error_view(&e, move || {
                            if let Some(f) = &rb {
                                f()
                            }
                        });
                        stack.add_named(&v, Some("message"));
                        stack.set_visible_child_name("message");
                    }
                    Ok((_, 0)) => {
                        stack.add_named(&widgets::empty("folder-music-symbolic", t("No songs yet"), Some(t("Once Navidrome has scanned your music, every song shows up here."))), Some("message"));
                        stack.set_visible_child_name("message");
                    }
                    Ok((first, total)) => {
                        let mut songs: Vec<Option<Song>> = vec![None; total];
                        for (i, s) in first.into_iter().enumerate() {
                            if i < total {
                                songs[i] = Some(s);
                            }
                        }
                        let header = hero(t("Songs"), total, sort, asc, (t("Shuffle all"), Box::new(crate::music::shuffle_all)), Box::new(move || crate::music::play_song_list(sort, asc, 0)));
                        let mut rows = vec![Row::Widget(header)];
                        rows.extend((0..total).map(Row::Song));
                        rows.push(Row::Widget(bottom_space(widgets::BOTTOM_CLEARANCE + 70)));
                        let need: Rc<dyn Fn(usize)> = {
                            let (w, pager) = (w.clone(), pager.clone());
                            Rc::new(move |i: usize| {
                                pager.borrow_mut().last_wanted = i / PAGE;
                                let (w, pager) = (w.clone(), pager.clone());
                                // Not while the list is binding rows.
                                glib::idle_add_local_once(move || load_page(&w, &pager, i / PAGE));
                            })
                        };
                        let ctx = SongCtx { on_play: Rc::new(move |i| crate::music::play_song_list(sort, asc, i)), ..Default::default() };
                        let list = RowList::new(&w, rows, songs, ctx, Some(need));
                        pager.borrow_mut().loaded.insert(0);
                        pager.borrow_mut().list = Some(list.clone());
                        let view = with_bubble(&list, total, sort);
                        // Pull down at the top to refresh.
                        if let Some(rb) = rebuild.clone() {
                            list.scroller.connect_edge_overshot(move |_, pos| {
                                if pos == gtk::PositionType::Top {
                                    rb();
                                }
                            });
                        }
                        stack.add_named(&view, Some("content"));
                        stack.set_visible_child_name("content");
                    }
                }
            });
        })
    };
    build.replace(Some(b.clone()));
    // The build closure holds itself (through `build`): let go when the screen goes.
    {
        let build = build.clone();
        crate::ui::release::on_close(&stack, move || drop(build.take()));
    }
    b();
    // Another account, or the order or "Downloaded only" changed: the list starts again.
    {
        let b1 = b.clone();
        accounts::watch(&stack, move || b1());
        let b3 = b.clone();
        let last = Rc::new(RefCell::new((prefs::load().song_sort.clone(), prefs::load().song_sort_ascending, prefs::load().downloaded_only)));
        prefs::watch(&stack, move |p| {
            let now = (p.song_sort.clone(), p.song_sort_ascending, p.downloaded_only);
            if *last.borrow() != now {
                last.replace(now);
                b3();
            }
        });
        // Downloads finishing show up in "Downloaded only".
        let b2 = b.clone();
        downloads::watch(&stack, move || {
            if prefs::load().downloaded_only {
                b2();
            }
        });
    }
    let only = gtk::ToggleButton::builder().icon_name("folder-download-symbolic").tooltip_text(crate::i18n::t("Downloaded only")).css_classes(["square-button"]).valign(gtk::Align::Center).active(prefs::load().downloaded_only).build();
    let set_tip = |b: &gtk::ToggleButton| b.set_tooltip_text(Some(if b.is_active() { t("Show all songs") } else { t("Show downloaded songs only") }));
    set_tip(&only);
    {
        let o = only.clone();
        prefs::watch(&only, move |p| {
            if o.is_active() != p.downloaded_only {
                o.set_active(p.downloaded_only);
            }
        });
    }
    only.connect_toggled(move |b| {
        set_tip(b);
        let on = b.is_active();
        if prefs::load().downloaded_only != on {
            prefs::update(|p| p.downloaded_only = on);
        }
    });
    let sort_b = gtk::Button::builder().icon_name("view-sort-ascending-symbolic").tooltip_text(t("Sort songs")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    sort_b.connect_clicked(move |_| sort_sheet(&w));
    (outer.upcast(), vec![only.upcast(), sort_b.upcast()])
}

/// The letter (or month) of where the list is, in a bubble at the right while it scrolls.
fn with_bubble(list: &Rc<RowList>, total: usize, sort: SongSort) -> gtk::Widget {
    let o = gtk::Overlay::new();
    o.set_child(Some(&list.scroller));
    let bubble = gtk::Label::builder().css_classes(["scroll-bubble"]).halign(gtk::Align::End).valign(gtk::Align::Start).margin_end(28).visible(false).can_target(false).build();
    o.add_overlay(&bubble);
    if total < 60 {
        return o.upcast();
    }
    let adj = list.scroller.vadjustment();
    let hide_at = Rc::new(std::cell::Cell::new(0i64));
    let l2 = list.clone();
    adj.connect_value_changed(move |a| {
        let span = (a.upper() - a.page_size()).max(1.0);
        let frac = (a.value() / span).clamp(0.0, 1.0);
        let idx = ((frac * (total - 1) as f64).round() as usize).min(total - 1);
        let text = l2.song(idx).map(|s| scroll_label(&s, sort)).unwrap_or_else(|| "…".into());
        bubble.set_label(&text);
        bubble.set_margin_top((frac * (a.page_size() - 80.0).max(0.0)) as i32 + 8);
        bubble.set_visible(a.value() > 50.0);
        let now = glib::monotonic_time();
        hide_at.set(now);
        let (b, h) = (bubble.clone(), hide_at.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || {
            if h.get() == now {
                b.set_visible(false);
            }
        });
    });
    o.upcast()
}

/// "Downloaded only": the songs saved on the phone for this account, sorted the same way.
fn show_downloaded(win: &Window, stack: &gtk::Stack, sort: SongSort, asc: bool) {
    let view: gtk::Widget = if downloads::unreadable() {
        crate::ui::you::unreadable_view(win)
    } else {
        let songs = sort_downloaded(downloads::for_active().into_iter().filter(|e| e.status == downloads::Status::Done).map(|e| e.song).collect(), sort, asc);
        if songs.is_empty() {
            widgets::empty("folder-download-symbolic", t("No downloads"), Some(t("Download songs, albums or playlists from their menus to listen without a connection."))).upcast()
        } else {
            let n = songs.len();
            let (s1, s2) = (songs.clone(), songs.clone());
            let header = hero(t("Downloaded"), n, sort, asc, (t("Shuffle"), Box::new(move || crate::music::shuffle(s1.clone()))), Box::new(move || crate::music::play(s2.clone(), 0)));
            let mut rows = vec![Row::Widget(header)];
            rows.extend((0..n).map(Row::Song));
            rows.push(Row::Widget(bottom_space(widgets::BOTTOM_CLEARANCE + 70)));
            let s3 = songs.clone();
            let ctx = SongCtx { on_play: Rc::new(move |i| crate::music::play(s3.clone(), i)), ..Default::default() };
            let list = RowList::new(win, rows, songs.into_iter().map(Some).collect(), ctx, None);
            with_bubble(&list, n, sort)
        }
    };
    stack.add_named(&view, Some("content"));
    stack.set_visible_child_name("content");
}

/// Sort songs by title, date added, artist or album, A to Z or Z to A (newest or oldest first).
fn sort_sheet(win: &Window) {
    let d = adw::Dialog::builder().title(t("Sort songs by")).content_width(420).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(18);
    let p0 = prefs::load();
    let cur = p0.song_sort();
    for s in SongSort::ALL {
        let b = gtk::Button::builder().css_classes(["sheet-action"]).build();
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let l = gtk::Label::builder().label(s.label()).xalign(0.0).hexpand(true).build();
        r.append(&l);
        if s == cur {
            l.add_css_class("accent-text");
            r.append(&gtk::Image::builder().icon_name("object-select-symbolic").css_classes(["accent-text"]).tooltip_text(t("Selected")).build());
        }
        b.set_child(Some(&r));
        let d2 = d.clone();
        b.connect_clicked(move |_| {
            d2.close();
            // Date added reads best newest first; names read best A to Z.
            prefs::update(|p| {
                let asc = if p.song_sort() == s { p.song_sort_ascending } else { s != SongSort::DateAdded };
                p.song_sort = s.name().into();
                p.song_sort_ascending = asc;
            });
        });
        body.append(&b);
    }
    let order = widgets::label(t("Order"));
    order.set_margin_start(24);
    order.set_margin_top(16);
    order.set_margin_bottom(8);
    body.append(&order);
    let (first, second) = if cur == SongSort::DateAdded { (t("Newest first"), t("Oldest first")) } else { (t("A to Z"), t("Z to A")) };
    let first_asc = cur != SongSort::DateAdded;
    let d2 = d.clone();
    let chips = widgets::chips(vec![(first_asc, first.to_string()), (!first_asc, second.to_string())], Some(p0.song_sort_ascending), move |asc| {
        if prefs::load().song_sort_ascending != asc {
            prefs::update(|p| p.song_sort_ascending = asc);
        }
        d2.close();
    });
    chips.set_margin_start(10);
    body.append(&chips);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&body));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eviction() {
        assert!(pages_to_evict(&[0, 1, 2], 0, 5).is_empty());
        assert_eq!(pages_to_evict(&[0, 1, 2, 10, 11], 10, 3), vec![0, 1]);
    }

    #[test]
    fn downloaded_sort() {
        let a = Song { title: "b".into(), ..Default::default() };
        let b = Song { title: "A".into(), ..Default::default() };
        let out = sort_downloaded(vec![a, b], SongSort::Title, true);
        assert_eq!(out[0].title, "A");
    }
}
