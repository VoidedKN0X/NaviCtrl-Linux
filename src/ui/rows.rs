// SPDX-License-Identifier: GPL-3.0-only
//! Songs, albums, artists and playlists in lists, and their menus (MusicRows.kt, Sheets.kt): play
//! next, add to queue, start a mix, add to playlist, favourite, download, share a link, go to the
//! album or artist; for albums and playlists also play, shuffle, rename and delete.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::api::calls::StarKind;
use crate::api::models::{Album, Artist, Playlist, Song};
use crate::data::{accounts, downloads, stars};
use crate::i18n::{f, t};
use crate::ui::{fmt, images, widgets};
use crate::ui::window::Window;

/// One entry of a menu.
#[derive(Clone)]
pub struct Action {
    pub icon: &'static str,
    pub label: String,
    pub run: Rc<dyn Fn()>,
}

impl Action {
    pub fn new(icon: &'static str, label: &str, run: impl Fn() + 'static) -> Self {
        Self { icon, label: label.to_string(), run: Rc::new(run) }
    }
}

// ---------------------------------------------------------------- playlists changed

thread_local! {
    static PLAYLIST_WATCHERS: RefCell<Vec<(glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

/// Calls `f` after any playlist change made in the app (lists and pages already open reload).
pub fn watch_playlists(owner: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    // The owner keeps `f` (it goes with the owner's screen, release.rs); the list only a weak reference.
    let f: Rc<dyn Fn()> = Rc::new(f);
    let f = crate::ui::release::tie(owner, f);
    PLAYLIST_WATCHERS.with(|w| w.borrow_mut().push((weak, f)));
}

pub fn playlists_changed() {
    let list: Vec<_> = PLAYLIST_WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f();
    }
}

fn client_or_toast(win: &Window) -> Option<crate::api::Client> {
    match accounts::require() {
        Ok(c) => Some(c),
        Err(e) => {
            win.toast(&crate::ui::util::humanize(&e));
            None
        }
    }
}

/// True for a server account: share links are made by the server, so music on this phone has none.
pub fn can_share() -> bool {
    accounts::active().is_some_and(|s| !s.account.is_local())
}

/// Makes a public link on the server and copies it (the Linux stand-in for Android's share sheet).
pub fn share_link(win: &Window, ids: Vec<String>, title: String) {
    let Some(c) = client_or_toast(win) else { return };
    if ids.is_empty() {
        return;
    }
    win.toast(t("Making a link…"));
    let w = win.clone();
    widgets::spawn(win, async move { c.create_share(&ids, &title).await }, move |share| send_link(&w, &share.url));
}

/// Copies a share link, marked so clipboard managers keep it out of their history.
pub fn send_link(win: &Window, url: &str) {
    let provider = gtk::gdk::ContentProvider::new_union(&[
        gtk::gdk::ContentProvider::for_bytes("text/plain;charset=utf-8", &glib::Bytes::from(url.as_bytes())),
        gtk::gdk::ContentProvider::for_bytes("x-kde-passwordManagerHint", &glib::Bytes::from(b"secret".as_slice())),
    ]);
    let _ = win.widget().clipboard().set_content(Some(&provider));
    win.toast(t("Link copied"));
}

/// Makes `w` call `f` on a long press or a right click (the menu).
pub fn on_long_press(w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    // (A press that takes the focus brings what is half in sight wholly into it, and that move ends the long press. The
    // focus comes with the menu, or with the tap: on_tap.)
    w.set_focus_on_click(false);
    let f = Rc::new(f);
    let lp = gtk::GestureLongPress::new();
    lp.set_propagation_phase(gtk::PropagationPhase::Capture);
    let f2 = f.clone();
    lp.connect_pressed(move |g, _, _| {
        crate::haptic::haptic(crate::app_id(), crate::haptic::FIRM);
        g.set_state(gtk::EventSequenceState::Claimed);
        if let Some(w) = g.widget() {
            w.grab_focus();
        }
        f2();
    });
    w.add_controller(lp);
    let rc = gtk::GestureClick::builder().button(3).build();
    rc.connect_released(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        f();
    });
    w.add_controller(rc);
}

/// What a tap on a button with a menu does; the button has the focus from then on.
pub fn on_tap(b: &gtk::Button, f: impl Fn() + 'static) {
    b.connect_clicked(move |b| {
        b.grab_focus();
        f();
    });
}

// ---------------------------------------------------------------- the menu sheet

/// A bottom sheet with a header (artwork, title, details) and a list of actions.
pub fn sheet(win: &Window, art: Option<String>, icon: &str, title: &str, subtitle: &str, actions: Vec<Action>) -> adw::Dialog {
    sheet_with(win, art, icon, title, subtitle, None, actions)
}

/// The five stars of a song's sheet: tap one to rate, tap the rating it has to take it away. The
/// sheet stays open; the server hears at once (ratings.rs).
fn rating_row(song: &Song) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    row.set_margin_start(16);
    row.set_margin_end(16);
    row.set_margin_bottom(6);
    row.update_property(&[gtk::accessible::Property::Label(t("Rating"))]);
    let stars: Vec<gtk::Button> = (1..=5).map(|_| gtk::Button::builder().css_classes(["flat", "circular", "rating-star"]).build()).collect();
    let (id, from_server) = (song.id.clone(), song.user_rating);
    let show: Rc<dyn Fn()> = {
        let (stars, id) = (stars.clone(), id.clone());
        Rc::new(move || {
            let now = crate::data::ratings::of(&id, from_server);
            for (i, b) in stars.iter().enumerate() {
                let n = i as i64 + 1;
                b.set_icon_name(if n <= now { "starred-symbolic" } else { "non-starred-symbolic" });
                if n <= now { b.add_css_class("accent-text") } else { b.remove_css_class("accent-text") }
                let label = if n == now { t("Remove the rating").to_string() } else { f("Rate {a0} of 5", &[("a0", &n)]) };
                b.set_tooltip_text(Some(&label));
                b.update_property(&[gtk::accessible::Property::Label(&label)]);
            }
        })
    };
    show();
    for (i, b) in stars.iter().enumerate() {
        let (id, show) = (id.clone(), show.clone());
        b.connect_clicked(move |_| {
            let now = crate::data::ratings::of(&id, from_server);
            crate::data::ratings::set(&id, crate::data::ratings::after_tap(now, i as i64 + 1));
            show();
        });
        row.append(b);
    }
    // Put back when the server says no.
    let s2 = show.clone();
    stars::watch(&row, move || s2());
    row.upcast()
}

/// [sheet] with a widget of its own between the header and the actions.
pub fn sheet_with(win: &Window, art: Option<String>, icon: &str, title: &str, subtitle: &str, top: Option<gtk::Widget>, actions: Vec<Action>) -> adw::Dialog {
    let d = adw::Dialog::builder().content_width(440).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(12);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    head.set_margin_start(24);
    head.set_margin_end(24);
    head.set_margin_top(18);
    head.set_margin_bottom(10);
    let (a, set) = images::art_slot(56, icon, "sheet-art");
    set(art.as_deref());
    head.append(&a);
    let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
    texts.set_valign(gtk::Align::Center);
    texts.set_hexpand(true);
    texts.append(&gtk::Label::builder().label(title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
    if !subtitle.is_empty() {
        texts.append(&gtk::Label::builder().label(subtitle).xalign(0.0).wrap(true).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label", "caption"]).build());
    }
    head.append(&texts);
    body.append(&head);
    if let Some(top) = top {
        body.append(&top);
    }
    for a in actions {
        let b = gtk::Button::builder().css_classes(["sheet-action"]).build();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 20);
        row.append(&gtk::Image::builder().icon_name(a.icon).css_classes(["dim-label"]).build());
        row.append(&gtk::Label::builder().label(&a.label).xalign(0.0).hexpand(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).build());
        b.set_child(Some(&row));
        let (d2, run) = (d.clone(), a.run.clone());
        b.connect_clicked(move |_| {
            d2.close();
            run();
        });
        body.append(&b);
    }
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(640).child(&body).build();
    d.set_child(Some(&sc));
    d.present(Some(win.widget()));
    d
}

/// Format, bitrate and length: "FLAC  ·  1011 kbps  ·  3:42".
pub fn tech_line(s: &Song) -> String {
    let mut parts = vec![];
    if let Some(x) = &s.suffix {
        parts.push(x.to_uppercase());
    }
    if let Some(b) = s.bit_rate.filter(|b| *b > 0) {
        parts.push(f("{a0} kbps", &[("a0", &b)]));
    }
    if let Some(d) = s.duration.filter(|d| *d > 0) {
        parts.push(fmt::clock(d * 1000));
    }
    parts.join("  ·  ")
}

/// A song's menu; `extra` adds entries at the end (Now playing, a playlist page).
pub fn song_sheet(win: &Window, song: &Song, extra: Vec<Action>) {
    let starred = stars::is_starred(&song.id, song.starred.is_some());
    let offline = downloads::completed_ids().contains(&song.id);
    let art = accounts::client().and_then(|c| c.cover_art_url(song.cover_art.as_deref(), 160));
    let s = song.clone();
    let w = win.clone();
    let mut a = vec![
        Action::new("media-playlist-consecutive-symbolic", t("Play next"), { let s = s.clone(); move || crate::music::play_next(vec![s.clone()]) }),
        Action::new("view-list-symbolic", t("Add to queue"), { let s = s.clone(); move || crate::music::enqueue(vec![s.clone()]) }),
        Action::new("starred-symbolic", t("Start a mix from this song"), { let s = s.clone(); move || crate::music::start_mix(s.clone()) }),
        Action::new("list-add-symbolic", t("Add to playlist"), { let (s, w) = (s.clone(), w.clone()); move || add_to_playlist(&w, vec![s.clone()]) }),
        Action::new(if starred { "emote-love-symbolic" } else { "heart-outline-symbolic" }, if starred { t("Remove from favourites") } else { t("Add to favourites") }, { let id = s.id.clone(); move || stars::set(StarKind::Song, &id, !starred) }),
    ];
    if offline {
        a.push(Action::new("user-trash-symbolic", t("Remove download"), { let id = s.id.clone(); move || downloads::remove(&[id.clone()]) }));
    } else {
        a.push(Action::new("folder-download-symbolic", t("Download"), { let s = s.clone(); move || downloads::enqueue(&[s.clone()]) }));
    }
    if can_share() {
        let title = [Some(s.title.clone()), s.artist.clone()].into_iter().flatten().collect::<Vec<_>>().join(" - ");
        a.push(Action::new("send-to-symbolic", t("Share a link"), { let (w, id) = (w.clone(), s.id.clone()); move || share_link(&w, vec![id.clone()], title.clone()) }));
    }
    if let Some(al) = s.album_id.clone().filter(|x| !x.is_empty()) {
        a.push(Action::new("media-optical-cd-audio-symbolic", t("Go to album"), { let w = w.clone(); move || crate::ui::detail::open_album(&w, &al) }));
    }
    if let Some(ar) = s.artist_id.clone().filter(|x| !x.is_empty()) {
        a.push(Action::new("avatar-default-symbolic", t("Go to artist"), { let w = w.clone(); move || crate::ui::detail::open_artist(&w, &ar) }));
    }
    a.extend(extra);
    let sub = [s.subtitle(true), tech_line(&s)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
    sheet_with(win, art, "audio-x-generic-symbolic", &s.title, &sub, Some(rating_row(&s)), a);
}

/// An album's menu. Album lists don't include tracks, so they're fetched when an action needs them.
pub fn album_sheet(win: &Window, album: &Album) {
    let starred = stars::is_starred(&album.id, album.starred.is_some());
    let art = accounts::client().and_then(|c| c.cover_art_url(album.cover_art.as_deref(), 160));
    let al = album.clone();
    let w = win.clone();
    let with_songs = {
        let (al, w) = (al.clone(), w.clone());
        move |then: Rc<dyn Fn(Vec<Song>)>| {
            if !al.song.is_empty() {
                then(al.song.clone());
                return;
            }
            let Some(c) = client_or_toast(&w) else { return };
            let id = al.id.clone();
            widgets::spawn(&w, async move { Ok(c.album(&id).await?.song) }, move |songs| then(songs));
        }
    };
    let ws = Rc::new(with_songs);
    let act = |icon: &'static str, label: &str, then: Rc<dyn Fn(Vec<Song>)>| {
        let ws = ws.clone();
        Action::new(icon, label, move || ws(then.clone()))
    };
    let mut a = vec![
        act("media-playback-start-symbolic", t("Play"), Rc::new(|s| crate::music::play(s, 0))),
        act("media-playlist-shuffle-symbolic", t("Shuffle"), Rc::new(crate::music::shuffle)),
        act("media-playlist-consecutive-symbolic", t("Play next"), Rc::new(crate::music::play_next)),
        act("view-list-symbolic", t("Add to queue"), Rc::new(crate::music::enqueue)),
        act("list-add-symbolic", t("Add to playlist"), { let w = w.clone(); Rc::new(move |s| add_to_playlist(&w, s)) }),
        Action::new(if starred { "emote-love-symbolic" } else { "heart-outline-symbolic" }, if starred { t("Remove from favourites") } else { t("Add to favourites") }, { let id = al.id.clone(); move || stars::set(StarKind::Album, &id, !starred) }),
        act("folder-download-symbolic", t("Download album"), Rc::new(|s| downloads::enqueue(&s))),
    ];
    if can_share() {
        let title = [Some(al.name.clone()), al.artist.clone()].into_iter().flatten().collect::<Vec<_>>().join(" - ");
        a.push(Action::new("send-to-symbolic", t("Share a link"), { let (w, id) = (w.clone(), al.id.clone()); move || share_link(&w, vec![id.clone()], title.clone()) }));
    }
    if let Some(ar) = al.artist_id.clone().filter(|x| !x.is_empty()) {
        a.push(Action::new("avatar-default-symbolic", t("Go to artist"), { let w = w.clone(); move || crate::ui::detail::open_artist(&w, &ar) }));
    }
    let sub = [al.artist.clone(), al.year.map(|y| y.to_string())].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    sheet(win, art, "media-optical-cd-audio-symbolic", &al.name, &sub, a);
}

/// A playlist's menu in the Playlists tab: play it without opening it, or rename or delete it if it's yours.
pub fn playlist_sheet(win: &Window, pl: &Playlist) {
    let Some(c) = accounts::client() else { return };
    let mine = pl.owned_by(&c.username);
    let art = c.cover_art_url(pl.cover_art.as_deref(), 160);
    let w = win.clone();
    let p2 = pl.clone();
    let ws: Rc<dyn Fn(Rc<dyn Fn(Vec<Song>)>)> = {
        let (w, p2, c) = (w.clone(), p2.clone(), c.clone());
        Rc::new(move |then: Rc<dyn Fn(Vec<Song>)>| {
            let (c, id, name, w2) = (c.clone(), p2.id.clone(), p2.name.clone(), w.clone());
            widgets::spawn(&w, async move { Ok(c.playlist(&id).await?.entry) }, move |songs| {
                if songs.is_empty() {
                    w2.toast(&f("{a0} is empty", &[("a0", &name)]));
                } else {
                    then(songs);
                }
            });
        })
    };
    let act = |icon: &'static str, label: &str, then: Rc<dyn Fn(Vec<Song>)>| {
        let ws = ws.clone();
        Action::new(icon, label, move || ws(then.clone()))
    };
    let mut a = vec![
        act("media-playback-start-symbolic", t("Play"), Rc::new(|s| crate::music::play(s, 0))),
        act("media-playlist-shuffle-symbolic", t("Shuffle"), Rc::new(crate::music::shuffle)),
        act("media-playlist-consecutive-symbolic", t("Play next"), Rc::new(crate::music::play_next)),
        act("view-list-symbolic", t("Add to queue"), Rc::new(crate::music::enqueue)),
    ];
    if can_share() {
        a.push(Action::new("send-to-symbolic", t("Share a link"), { let (w, id, name) = (w.clone(), p2.id.clone(), p2.name.clone()); move || share_link(&w, vec![id.clone()], name.clone()) }));
    }
    if mine {
        a.push(Action::new("document-edit-symbolic", t("Rename"), { let (w, p2) = (w.clone(), p2.clone()); move || rename_playlist(&w, &p2) }));
        a.push(Action::new("user-trash-symbolic", t("Delete playlist"), { let (w, p2) = (w.clone(), p2.clone()); move || delete_playlist(&w, &p2, || {}) }));
    }
    let sub = [Some(fmt::songs(pl.song_count)), fmt::length(pl.duration)].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    sheet(win, art, "view-list-bullet-symbolic", &pl.name, &sub, a);
}

pub fn rename_playlist(win: &Window, pl: &Playlist) {
    let (w, id) = (win.clone(), pl.id.clone());
    widgets::prompt(win, t("Rename playlist"), None, &pl.name, t("Name"), t("Save"), gtk::InputPurpose::FreeForm, move |name| {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let Some(c) = client_or_toast(&w) else { return };
        let id = id.clone();
        widgets::act(&w, async move { c.update_playlist(&id, Some(&name), &[], &[]).await }, "", playlists_changed);
    });
}

pub fn delete_playlist(win: &Window, pl: &Playlist, after: impl Fn() + 'static) {
    let (w, id, name) = (win.clone(), pl.id.clone(), pl.name.clone());
    let after = Rc::new(after);
    widgets::confirm(win, &f("Delete \"{a0}\"?", &[("a0", &pl.name)]), Some(t("The songs stay in your library.")), t("Delete"), true, move || {
        let Some(c) = client_or_toast(&w) else { return };
        let (id, after) = (id.clone(), after.clone());
        widgets::act(&w, async move { c.delete_playlist(&id).await }, &f("Deleted {a0}", &[("a0", &name)]), move || {
            playlists_changed();
            after();
        });
    });
}

/// Pick a playlist to add songs to (your own, not smart or synced ones), or make a new one.
pub fn add_to_playlist(win: &Window, songs: Vec<Song>) {
    let Some(c) = client_or_toast(win) else { return };
    let label = if songs.len() == 1 { format!("\"{}\"", songs[0].title) } else { fmt::songs(songs.len() as i64) };
    let d = adw::Dialog::builder().title(f("Add {a0} to", &[("a0", &label)])).content_width(440).content_height(520).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let ids: Vec<String> = songs.iter().map(|s| s.id.clone()).collect();
    let new_b = gtk::Button::builder().css_classes(["sheet-action"]).build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 20);
    row.append(&gtk::Image::from_icon_name("list-add-symbolic"));
    row.append(&gtk::Label::builder().label(t("New playlist")).xalign(0.0).build());
    new_b.set_child(Some(&row));
    {
        let (w, d, ids) = (win.clone(), d.clone(), ids.clone());
        new_b.connect_clicked(move |_| {
            d.close();
            let (w2, ids) = (w.clone(), ids.clone());
            widgets::prompt(&w, t("New playlist"), None, "", t("Name"), t("Create"), gtk::InputPurpose::FreeForm, move |name| {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return;
                }
                let Some(c) = client_or_toast(&w2) else { return };
                let (ids, n2) = (ids.clone(), name.clone());
                widgets::act(&w2, async move { c.create_playlist(&n2, &ids).await.map(|_| ()) }, &f("Created {a0}", &[("a0", &name)]), playlists_changed);
            });
        });
    }
    body.append(&new_b);
    let w = win.clone();
    let (d2, ids2, user) = (d.clone(), ids.clone(), c.username.clone());
    let loader = widgets::Loader::new(
        move || {
            let c = c.clone();
            async move { c.playlists().await }
        },
        move |lists: Vec<Playlist>| {
            let lb = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["navigation-sidebar"]).build();
            for pl in lists.into_iter().filter(|p| p.songs_editable_by(&user)) {
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 14);
                r.set_margin_start(12);
                r.set_margin_top(6);
                r.set_margin_bottom(6);
                let (a, set) = images::art_slot(44, "view-list-bullet-symbolic", "track-thumb");
                set(accounts::client().and_then(|c| c.cover_art_url(pl.cover_art.as_deref(), 160)).as_deref());
                r.append(&a);
                let tx = gtk::Box::new(gtk::Orientation::Vertical, 2);
                tx.set_valign(gtk::Align::Center);
                tx.append(&gtk::Label::builder().label(&pl.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).build());
                tx.append(&gtk::Label::builder().label(fmt::songs(pl.song_count)).xalign(0.0).css_classes(["mono", "dim-label", "caption"]).build());
                r.append(&tx);
                let row = gtk::ListBoxRow::builder().child(&r).activatable(true).build();
                let (w, d, ids, id, name) = (w.clone(), d2.clone(), ids2.clone(), pl.id.clone(), pl.name.clone());
                let g = gtk::GestureClick::new();
                g.connect_released(move |_, _, _, _| {
                    d.close();
                    let Some(c) = client_or_toast(&w) else { return };
                    let (ids, id) = (ids.clone(), id.clone());
                    widgets::act(&w, async move { c.update_playlist(&id, None, &ids, &[]).await }, &f("Added to {a0}", &[("a0", &name)]), playlists_changed);
                });
                row.add_controller(g);
                lb.append(&row);
            }
            lb.upcast()
        },
    );
    body.append(&loader.stack);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&body).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&widgets::sheet_bar(&f("Add {a0} to", &[("a0", &label)])));
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}

// ---------------------------------------------------------------- one song in a list

/// What a list does with its songs.
pub struct SongCtx {
    /// Tap: play from this index.
    pub on_play: Rc<dyn Fn(usize)>,
    /// Extra menu entries for a song (remove from this playlist).
    pub extra: Option<Rc<dyn Fn(&Song, usize) -> Vec<Action>>>,
    /// Track numbers instead of artwork (album pages).
    pub numbered: bool,
    pub show_album: bool,
}

impl Default for SongCtx {
    fn default() -> Self {
        Self { on_play: Rc::new(|_| {}), extra: None, numbered: false, show_album: true }
    }
}

/// A recyclable song row: artwork (or the track number), title, downloaded and favourite marks,
/// artist and album, length on album pages, and the menu. The song playing is highlighted.
pub struct SongRow {
    pub root: gtk::Box,
    bound: Rc<RefCell<Option<(Song, usize)>>>,
    fill: Rc<dyn Fn()>,
}

impl SongRow {
    pub fn new(win: &Window, ctx: Rc<SongCtx>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        root.add_css_class("song-row");
        let lead = gtk::Overlay::new();
        let (art, set_art) = images::art_slot(48, "audio-x-generic-symbolic", "track-thumb");
        let number = gtk::Label::builder().css_classes(["mono", "dim-label"]).width_chars(3).xalign(0.0).build();
        let eq = gtk::Image::builder().icon_name("audio-volume-high-symbolic").css_classes(["accent-text"]).visible(false).build();
        if ctx.numbered {
            lead.set_child(Some(&number));
            lead.add_overlay(&eq);
            eq.set_halign(gtk::Align::Start);
        } else {
            lead.set_child(Some(&art));
            let shade = gtk::Box::builder().css_classes(["playing-shade"]).build();
            shade.append(&gtk::Image::builder().icon_name("audio-volume-high-symbolic").css_classes(["accent-text"]).hexpand(true).build());
            lead.add_overlay(&eq);
            eq.set_halign(gtk::Align::Center);
        }
        lead.set_valign(gtk::Align::Center);
        root.append(&lead);
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
        texts.set_hexpand(true);
        texts.set_valign(gtk::Align::Center);
        let title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["song-title"]).build();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let dl = gtk::Image::builder().icon_name("folder-download-symbolic").pixel_size(12).css_classes(["accent-text"]).visible(false).tooltip_text(t("Downloaded")).build();
        let heart = gtk::Image::builder().icon_name("emote-love-symbolic").pixel_size(12).css_classes(["accent-text"]).visible(false).tooltip_text(t("Favourite")).build();
        let sub = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).hexpand(true).build();
        // The song's rating, when it has one: a small star and the number.
        let rated = gtk::Box::new(gtk::Orientation::Horizontal, 1);
        rated.set_visible(false);
        rated.add_css_class("accent-text");
        rated.append(&gtk::Image::builder().icon_name("starred-symbolic").pixel_size(12).build());
        let rated_n = gtk::Label::builder().css_classes(["caption", "mono"]).build();
        rated.append(&rated_n);
        line.append(&dl);
        line.append(&heart);
        line.append(&rated);
        line.append(&sub);
        texts.append(&title);
        texts.append(&line);
        root.append(&texts);
        let dur = gtk::Label::builder().css_classes(["mono", "dim-label", "caption"]).visible(false).build();
        root.append(&dur);
        // focus_on_click off: with the focus the list brings a row that is half in sight up under the finger, and the tap was lost
        let menu = gtk::Button::builder().icon_name("view-more-symbolic").tooltip_text(crate::i18n::t("More")).css_classes(["flat"]).focus_on_click(false).valign(gtk::Align::Center).build();
        root.append(&menu);
        let bound: Rc<RefCell<Option<(Song, usize)>>> = Rc::new(RefCell::new(None));
        let fill: Rc<dyn Fn()> = {
            let (bound, ctx) = (bound.clone(), ctx.clone());
            let (title, sub, dl, heart, dur, number, eq, menu, root) = (title.clone(), sub.clone(), dl.clone(), heart.clone(), dur.clone(), number.clone(), eq.clone(), menu.clone(), root.clone());
            let (rated, rated_n) = (rated.clone(), rated_n.clone());
            Rc::new(move || {
                let b = bound.borrow();
                let Some((s, _)) = b.as_ref() else {
                    root.add_css_class("placeholder-row");
                    title.set_label("");
                    sub.set_label("");
                    set_art(None);
                    dl.set_visible(false);
                    heart.set_visible(false);
                    rated.set_visible(false);
                    dur.set_visible(false);
                    eq.set_visible(false);
                    menu.set_visible(false);
                    return;
                };
                root.remove_css_class("placeholder-row");
                menu.set_visible(true);
                menu.set_tooltip_text(Some(&f("More for {a0}", &[("a0", &s.title)])));
                title.set_label(&s.title);
                let line = s.subtitle(ctx.show_album);
                sub.set_label(if line.is_empty() { t("Unknown artist") } else { &line });
                set_art(crate::music::art_url(s, 160).as_deref());
                number.set_label(&format!("{:02}", s.track.unwrap_or(0)));
                dur.set_visible(ctx.numbered && s.duration.is_some_and(|d| d > 0));
                dur.set_label(&fmt::clock(s.duration.unwrap_or(0) * 1000));
                dl.set_visible(downloads::completed_ids().contains(&s.id));
                heart.set_visible(stars::is_starred(&s.id, s.starred.is_some()));
                let stars_now = crate::data::ratings::of(&s.id, s.user_rating);
                rated.set_visible(stars_now > 0);
                rated_n.set_label(&stars_now.to_string());
                rated.set_tooltip_text(Some(&f("Rated {a0} of 5", &[("a0", &stars_now)])));
                let playing = crate::music::current_id().as_deref() == Some(s.id.as_str());
                eq.set_visible(playing);
                number.set_opacity(if playing { 0.0 } else { 1.0 });
                if playing { title.add_css_class("accent-text") } else { title.remove_css_class("accent-text") }
            })
        };
        // The marks follow the music, the hearts and the downloads.
        {
            let (f2, last) = (fill.clone(), Rc::new(RefCell::new(None::<String>)));
            crate::music::watch(&root, move |s| {
                let id = s.item_id();
                if *last.borrow() != id {
                    last.replace(id);
                    f2();
                }
            });
            let f2 = fill.clone();
            stars::watch(&root, move || f2());
            let f2 = fill.clone();
            downloads::watch(&root, move || f2());
        }
        let open_menu: Rc<dyn Fn()> = {
            let (bound, ctx, w) = (bound.clone(), ctx.clone(), win.clone());
            Rc::new(move || {
                let Some((s, i)) = bound.borrow().clone() else { return };
                let extra = ctx.extra.as_ref().map(|e| e(&s, i)).unwrap_or_default();
                song_sheet(&w, &s, extra);
            })
        };
        let om = open_menu.clone();
        menu.connect_clicked(move |_| om());
        // Tap: play from here (not when the menu button was tapped).
        let click = gtk::GestureClick::new();
        {
            let (bound, ctx) = (bound.clone(), ctx.clone());
            click.connect_released(move |g, n, x, y| {
                if n != 1 {
                    return;
                }
                if let Some(w) = g.widget() {
                    if w.pick(x, y, gtk::PickFlags::DEFAULT).is_some_and(|hit| hit.ancestor(gtk::Button::static_type()).is_some()) {
                        return;
                    }
                }
                let i = bound.borrow().as_ref().map(|(_, i)| *i);
                if let Some(i) = i {
                    (ctx.on_play)(i);
                }
            });
        }
        root.add_controller(click);
        let om = open_menu.clone();
        on_long_press(&root, move || om());
        Self { root, bound, fill }
    }

    pub fn set(&self, song: Option<(Song, usize)>) {
        self.bound.replace(song);
        (self.fill)();
    }
}

// ---------------------------------------------------------------- albums and artists

/// A square album card for horizontal rows: artwork, name, artist and year. Long-press for its menu.
pub fn album_card(win: &Window, album: &Album, width: i32) -> gtk::Widget {
    let b = gtk::Button::builder().css_classes(["card-button"]).build();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.set_size_request(width, -1);
    let url = accounts::client().and_then(|c| c.cover_art_url(album.cover_art.as_deref(), 300));
    col.append(&images::art(url.as_deref(), width, width, Some(&album.name), "album-art"));
    col.append(&gtk::Label::builder().label(&album.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(1).css_classes(["card-title"]).build());
    let sub = [album.artist.clone(), album.year.map(|y| y.to_string())].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    col.append(&gtk::Label::builder().label(sub).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(1).css_classes(["card-subtitle"]).build());
    b.set_child(Some(&col));
    let (w, id) = (win.clone(), album.id.clone());
    on_tap(&b, move || crate::ui::detail::open_album(&w, &id));
    let (w, a) = (win.clone(), album.clone());
    on_long_press(&b, move || album_sheet(&w, &a));
    b.upcast()
}

/// An album as a list row (favourites).
pub fn album_row(win: &Window, album: &Album) -> gtk::Widget {
    let b = gtk::Button::builder().css_classes(["list-button"]).build();
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    let url = accounts::client().and_then(|c| c.cover_art_url(album.cover_art.as_deref(), 160));
    r.append(&images::art(url.as_deref(), 56, 56, Some("icon:media-optical-cd-audio-symbolic"), "track-thumb"));
    let tx = gtk::Box::new(gtk::Orientation::Vertical, 2);
    tx.set_valign(gtk::Align::Center);
    tx.append(&gtk::Label::builder().label(&album.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["song-title"]).build());
    let sub = [album.artist.clone(), album.year.map(|y| y.to_string()), Some(fmt::songs(album.song_count))].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    tx.append(&gtk::Label::builder().label(sub).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).build());
    r.append(&tx);
    b.set_child(Some(&r));
    let (w, id) = (win.clone(), album.id.clone());
    on_tap(&b, move || crate::ui::detail::open_album(&w, &id));
    let (w, a) = (win.clone(), album.clone());
    on_long_press(&b, move || album_sheet(&w, &a));
    b.upcast()
}

fn artist_art(a: &Artist, size: u32) -> Option<String> {
    let cover = a.cover_art.clone().unwrap_or_else(|| format!("ar-{}", a.id));
    accounts::client().and_then(|c| c.cover_art_url(Some(&cover), size))
}

/// An artist as a list row (favourites).
pub fn artist_row(win: &Window, a: &Artist) -> gtk::Widget {
    let b = gtk::Button::builder().css_classes(["list-button"]).build();
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    r.append(&images::art(artist_art(a, 160).as_deref(), 52, 52, Some("icon:avatar-default-symbolic"), "artist-thumb"));
    let tx = gtk::Box::new(gtk::Orientation::Vertical, 2);
    tx.set_valign(gtk::Align::Center);
    tx.append(&gtk::Label::builder().label(&a.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["song-title"]).build());
    if a.album_count > 0 {
        tx.append(&gtk::Label::builder().label(fmt::albums(a.album_count)).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    }
    r.append(&tx);
    b.set_child(Some(&r));
    let (w, id) = (win.clone(), a.id.clone());
    b.connect_clicked(move |_| crate::ui::detail::open_artist(&w, &id));
    b.upcast()
}

/// An artist tile for horizontal rows.
pub fn artist_tile(win: &Window, a: &Artist, size: i32) -> gtk::Widget {
    let b = gtk::Button::builder().css_classes(["card-button"]).build();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.set_size_request(size, -1);
    col.append(&images::art(artist_art(a, 300).as_deref(), size, size, Some("icon:avatar-default-symbolic"), "album-art"));
    col.append(&gtk::Label::builder().label(&a.name).justify(gtk::Justification::Center).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(1).css_classes(["card-title"]).build());
    b.set_child(Some(&col));
    let (w, id) = (win.clone(), a.id.clone());
    b.connect_clicked(move |_| crate::ui::detail::open_artist(&w, &id));
    b.upcast()
}

/// A horizontal row of cards.
pub fn card_row(cards: Vec<gtk::Widget>) -> gtk::ScrolledWindow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.set_margin_start(18);
    b.set_margin_end(18);
    for c in cards {
        b.append(&c);
    }
    gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&b).build()
}

/// Section heading inside scrolling pages.
pub fn section(title: &str) -> gtk::Label {
    gtk::Label::builder().label(title).xalign(0.0).css_classes(["section-title"]).margin_start(18).margin_end(18).margin_top(24).margin_bottom(8).build()
}

/// Play and Shuffle side by side, at the top of song lists.
pub fn play_shuffle(on_play: impl Fn() + 'static, on_shuffle: impl Fn() + 'static) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.set_homogeneous(true);
    b.set_margin_start(18);
    b.set_margin_end(18);
    b.set_margin_top(8);
    b.set_margin_bottom(8);
    let play = widgets::cta(t("Play"), Some("media-playback-start-symbolic"), move |_| on_play());
    let shuffle = gtk::Button::builder().css_classes(["secondary-button"]).build();
    shuffle.set_child(Some(&widgets::wraps(adw::ButtonContent::builder().icon_name("media-playlist-shuffle-symbolic").label(t("Shuffle")).build())));
    shuffle.connect_clicked(move |_| on_shuffle());
    b.append(&play);
    b.append(&shuffle);
    widgets::fit_row(&b, 36);
    b
}
