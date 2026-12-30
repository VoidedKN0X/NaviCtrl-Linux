// SPDX-License-Identifier: GPL-3.0-only
//! Album, artist and playlist pages (AlbumScreen.kt, ListScreens.kt, DetailCommon.kt): the artwork,
//! title and details, favourite, download and menu buttons, Play and Shuffle, and the songs.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::calls::StarKind;
use crate::api::models::{Album, Artist, ArtistInfo, Playlist, Song};
use crate::data::{accounts, downloads, stars};
use crate::i18n::{f, t};
use crate::ui::list::{Row, RowList, bottom_space};
use crate::ui::rows::{self, Action, SongCtx};
use crate::ui::window::Window;
use crate::ui::{fmt, images, widgets};

/// A square action button in the header row; `active` fills it with the accent.
fn square(icon: &str, tip: &str, active: bool, on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["round-action"]).build();
    if active {
        b.add_css_class("active");
    }
    b.connect_clicked(move |_| on());
    b
}

/// The top of album, artist and playlist pages.
fn hero_header(art: Option<String>, icon: &str, title: &str, subtitle: Option<(&str, Option<Rc<dyn Fn()>>)>, meta: &str, actions: Vec<gtk::Widget>) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    col.set_margin_start(18);
    col.set_margin_end(18);
    col.set_margin_top(8);
    let (a, set) = images::art_slot(-1, icon, "hero-art");
    set(art.as_deref());
    let frame = gtk::AspectFrame::builder().ratio(1.0).obey_child(false).child(&a).halign(gtk::Align::Center).build();
    frame.set_size_request(260, 260);
    let clamp = adw::Clamp::builder().maximum_size(320).child(&frame).build();
    col.append(&clamp);
    let t = gtk::Label::builder().label(title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(if gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 120_000) { 6 } else { 3 }).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-1"]).margin_top(20).build();
    col.append(&t);
    if let Some((s, on)) = subtitle.filter(|(s, _)| !s.is_empty()) {
        match on {
            Some(f) => {
                let l = gtk::Label::builder().label(s).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).build();
                let b = gtk::Button::builder().child(&l).tooltip_text(s).css_classes(["flat", "hero-link"]).halign(gtk::Align::Start).build();
                b.connect_clicked(move |_| f());
                col.append(&b);
            }
            None => col.append(&gtk::Label::builder().label(s).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["dim-label", "title-4"]).build()),
        }
    }
    if !meta.is_empty() {
        col.append(&gtk::Label::builder().label(meta.to_uppercase()).xalign(0.0).wrap(true).css_classes(["mono", "dim-label", "caption"]).build());
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.set_margin_top(12);
    row.set_margin_bottom(4);
    for a in actions {
        row.append(&a);
    }
    col.append(&row);
    col.upcast()
}

fn detail_page(title: &str, tag: &str, content: &gtk::Stack) -> adw::NavigationPage {
    let header = adw::HeaderBar::new();
    header.set_show_title(false);
    header.add_css_class("detail-header");
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(content));
    adw::NavigationPage::builder().title(title).tag(tag).child(&tv).build()
}

/// A page whose content is built on the main loop from data fetched on Tokio.
fn loader_page<T: Send + 'static, F, Fut>(win: &Window, title: &str, tag: &str, fetch: F, build: impl Fn(&Window, T) -> gtk::Widget + 'static) -> adw::NavigationPage
where
    F: Fn() -> Fut + 'static,
    Fut: std::future::Future<Output = anyhow::Result<T>> + Send + 'static,
{
    let w = win.clone();
    let loader = widgets::Loader::new(fetch, move |v| build(&w, v));
    detail_page(title, tag, &loader.stack)
}

fn star_button(kind: StarKind, id: &str, from_server: bool) -> gtk::Button {
    let id = id.to_string();
    let b = gtk::Button::builder().css_classes(["round-action"]).build();
    let fill = {
        let (b, id) = (b.clone(), id.clone());
        move || {
            let on = stars::is_starred(&id, from_server);
            b.set_icon_name(if on { "emote-love-symbolic" } else { "heart-outline-symbolic" });
            b.set_tooltip_text(Some(if on { t("Remove from favourites") } else { t("Add to favourites") }));
            if on { b.add_css_class("active") } else { b.remove_css_class("active") }
        }
    };
    fill();
    let f2 = fill.clone();
    stars::watch(&b, move || f2());
    b.connect_clicked(move |_| stars::set(kind, &id, !stars::is_starred(&id, from_server)));
    b
}

/// Download all, or remove the downloads when every song is on the phone.
fn download_button(songs: Vec<Song>) -> gtk::Button {
    let b = gtk::Button::builder().css_classes(["round-action"]).build();
    let ids: Vec<String> = songs.iter().map(|s| s.id.clone()).collect();
    let fill = {
        let (b, ids) = (b.clone(), ids.clone());
        move || {
            let done = downloads::completed_ids();
            let all = !ids.is_empty() && ids.iter().all(|i| done.contains(i));
            b.set_icon_name(if all { "object-select-symbolic" } else { "folder-download-symbolic" });
            b.set_tooltip_text(Some(if all { t("Remove download") } else { t("Download") }));
            if all { b.add_css_class("active") } else { b.remove_css_class("active") }
        }
    };
    fill();
    let f2 = fill.clone();
    downloads::watch(&b, move || f2());
    b.connect_clicked(move |_| {
        let done = downloads::completed_ids();
        if !ids.is_empty() && ids.iter().all(|i| done.contains(i)) {
            downloads::remove(&ids);
        } else {
            downloads::enqueue(&songs);
        }
    });
    b
}

// ---------------------------------------------------------------- album

pub fn open_album(win: &Window, id: &str) {
    let Ok(c) = accounts::require() else { return };
    let id = id.to_string();
    let page = loader_page(
        win,
        t("Album"),
        "album",
        move || {
            let (c, id) = (c.clone(), id.clone());
            async move { c.album(&id).await }
        },
        album_content,
    );
    win.push(&page);
}

fn album_content(win: &Window, album: Album) -> gtk::Widget {
    let songs = album.song.clone();
    let art = accounts::client().and_then(|c| c.cover_art_url(album.cover_art.as_deref(), 1200));
    let artist_link: Option<Rc<dyn Fn()>> = album.artist_id.clone().map(|aid| {
        let w = win.clone();
        Rc::new(move || open_artist(&w, &aid)) as Rc<dyn Fn()>
    });
    let meta = [album.year.map(|y| y.to_string()), album.genre.clone(), Some(fmt::songs(songs.len() as i64)), fmt::length(album.duration)].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    let (w, a2) = (win.clone(), album.clone());
    let actions: Vec<gtk::Widget> = vec![star_button(StarKind::Album, &album.id, album.starred.is_some()).upcast(), download_button(songs.clone()).upcast(), square("view-more-horizontal-symbolic", t("More"), false, move || rows::album_sheet(&w, &a2)).upcast()];
    let header = hero_header(art, "media-optical-cd-audio-symbolic", &album.name, album.artist.as_deref().map(|a| (a, artist_link)), &meta, actions);
    let (s1, s2, s3) = (songs.clone(), songs.clone(), songs.clone());
    let mut rows = vec![Row::Widget(header), Row::Widget(rows::play_shuffle(move || crate::music::play(s1.clone(), 0), move || crate::music::shuffle(s2.clone())).upcast())];
    let mut discs: Vec<i64> = songs.iter().filter_map(|s| s.disc_number).collect();
    discs.dedup();
    let multi = {
        let mut d = discs.clone();
        d.sort();
        d.dedup();
        d.len() > 1
    };
    let mut last: Option<i64> = None;
    for (i, s) in songs.iter().enumerate() {
        if multi && s.disc_number != last {
            last = s.disc_number;
            rows.push(Row::Disc(s.disc_number.unwrap_or(1)));
        }
        rows.push(Row::Song(i));
    }
    if let Some(created) = fmt::date(album.created.as_deref()) {
        let l = gtk::Label::builder().label(f("Added {a0}", &[("a0", &created)])).xalign(0.0).css_classes(["dim-label", "caption"]).margin_start(18).margin_top(16).margin_bottom(16).build();
        rows.push(Row::Widget(l.upcast()));
    }
    rows.push(Row::Widget(bottom_space(90)));
    let ctx = SongCtx { on_play: Rc::new(move |i| crate::music::play(s3.clone(), i)), numbered: true, show_album: false, ..Default::default() };
    RowList::new(win, rows, songs.into_iter().map(Some).collect(), ctx, None).scroller.clone().upcast()
}

// ---------------------------------------------------------------- artist

pub fn open_artist(win: &Window, id: &str) {
    let Ok(c) = accounts::require() else { return };
    let id = id.to_string();
    let page = loader_page(
        win,
        t("Artist"),
        "artist",
        move || {
            let (c, id) = (c.clone(), id.clone());
            async move {
                let artist = c.artist(&id).await?;
                let info = c.artist_info(&id).await.unwrap_or_default();
                let top = c.top_songs(&artist.name, 20).await.unwrap_or_default();
                Ok((artist, info, top))
            }
        },
        |w, (a, i, top)| artist_content(w, a, i, top),
    );
    win.push(&page);
}

/// Every song by the artist, gathered album by album (for Shuffle).
async fn all_songs(c: crate::api::Client, albums: Vec<Album>) -> anyhow::Result<Vec<Song>> {
    let futs = albums.into_iter().map(|a| {
        let c = c.clone();
        async move { c.album(&a.id).await.map(|x| x.song).unwrap_or_default() }
    });
    Ok(futures_util::future::join_all(futs).await.into_iter().flatten().collect())
}

fn artist_content(win: &Window, artist: Artist, info: ArtistInfo, top: Vec<Song>) -> gtk::Widget {
    let Some(c) = accounts::client() else { return gtk::Box::new(gtk::Orientation::Vertical, 0).upcast() };
    let mut albums = artist.album.clone();
    albums.sort_by_key(|a| -a.year.unwrap_or(0));
    // An artist picture from the server is used only when it's on the server itself; otherwise
    // the picture comes through the server's own artwork address.
    let image = info.large_image_url.clone().filter(|u| !u.is_empty() && c.is_own_server(u)).or_else(|| c.cover_art_url(Some(&artist.cover_art.clone().unwrap_or_else(|| format!("ar-{}", artist.id))), 1200));
    let n = if artist.album_count > 0 { artist.album_count } else { albums.len() as i64 };
    let header = hero_header(image, "avatar-default-symbolic", &artist.name, None, &fmt::albums(n), vec![star_button(StarKind::Artist, &artist.id, artist.starred.is_some()).upcast()]);
    let mut rows = vec![Row::Widget(header)];
    let (w, al1, al2, top1, c1, c2) = (win.clone(), albums.clone(), albums.clone(), top.clone(), c.clone(), c.clone());
    let play = move || {
        if !top1.is_empty() {
            crate::music::play(top1.clone(), 0);
        } else {
            let (c, al) = (c1.clone(), al1.clone());
            widgets::spawn(&w, async move { all_songs(c, al).await }, |s| crate::music::play(s, 0));
        }
    };
    let w2 = win.clone();
    let shuffle = move || {
        let (c, al) = (c2.clone(), al2.clone());
        widgets::spawn(&w2, async move { all_songs(c, al).await }, crate::music::shuffle);
    };
    rows.push(Row::Widget(rows::play_shuffle(play, shuffle).upcast()));
    let shown = top.len().min(5);
    let mut song_rows: Vec<usize> = vec![];
    if !top.is_empty() {
        rows.push(Row::Widget(rows::section(t("Popular")).upcast()));
        for i in 0..shown {
            rows.push(Row::Song(i));
            song_rows.push(i);
        }
    }
    let extra_start = rows.len();
    let more_rows: Vec<Row> = (shown..top.len()).map(Row::Song).collect();
    let mut tail: Vec<Row> = vec![];
    if !albums.is_empty() {
        tail.push(Row::Widget(rows::section(t("Albums")).upcast()));
        tail.push(Row::Widget(rows::card_row(albums.iter().map(|a| rows::album_card(win, a, 150)).collect()).upcast()));
    }
    if !info.similar_artist.is_empty() {
        tail.push(Row::Widget(rows::section(t("Similar artists")).upcast()));
        tail.push(Row::Widget(rows::card_row(info.similar_artist.iter().map(|a| rows::artist_tile(win, a, 112)).collect()).upcast()));
    }
    let bio = info.biography.as_deref().map(crate::api::calls::strip_html).filter(|b| !b.is_empty());
    if let Some(bio) = bio {
        tail.push(Row::Widget(rows::section(t("About")).upcast()));
        let l = gtk::Label::builder().label(&bio).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(5).ellipsize(gtk::pango::EllipsizeMode::End).selectable(true).css_classes(["dim-label"]).margin_start(18).margin_end(18).build();
        let more = gtk::Button::builder().label(t("Read more")).css_classes(["flat"]).halign(gtk::Align::Start).margin_start(8).build();
        let (l2, open) = (l.clone(), Rc::new(Cell::new(false)));
        more.connect_clicked(move |b| {
            let o = !open.get();
            open.set(o);
            l2.set_lines(if o { -1 } else { 5 });
            l2.set_ellipsize(if o { gtk::pango::EllipsizeMode::None } else { gtk::pango::EllipsizeMode::End });
            b.set_label(if o { t("Show less") } else { t("Read more") });
        });
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bx.append(&l);
        bx.append(&more);
        tail.push(Row::Widget(bx.upcast()));
    }
    tail.push(Row::Widget(bottom_space(90)));
    let mut all_rows = rows.clone();
    let toggle_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if top.len() > 5 {
        all_rows.push(Row::Widget(toggle_slot.clone().upcast()));
    }
    all_rows.extend(tail.iter().cloned());
    let t2 = top.clone();
    let ctx = SongCtx { on_play: Rc::new(move |i| crate::music::play(t2.clone(), i)), ..Default::default() };
    let list = RowList::new(win, all_rows, top.iter().cloned().map(Some).collect(), ctx, None);
    if top.len() > 5 {
        // "Show all 20" / "Show less" for the popular songs.
        let b = gtk::Button::builder().label(f("Show all {a0}", &[("a0", &top.len())])).css_classes(["flat"]).halign(gtk::Align::Start).margin_start(8).build();
        toggle_slot.append(&b);
        let open = Rc::new(Cell::new(false));
        let (l2, n) = (list.clone(), top.len());
        b.connect_clicked(move |b| {
            let o = !open.get();
            open.set(o);
            b.set_label(&if o { t("Show less").to_string() } else { f("Show all {a0}", &[("a0", &n)]) });
            let mut r: Vec<Row> = rows.clone();
            if o {
                r.extend(more_rows.iter().cloned());
            }
            r.push(Row::Widget(toggle_slot.clone().upcast()));
            r.extend(tail.iter().cloned());
            let _ = extra_start;
            l2.set_rows(r);
        });
    }
    list.scroller.clone().upcast()
}

// ---------------------------------------------------------------- playlist

pub fn open_playlist(win: &Window, id: &str) {
    let Ok(c) = accounts::require() else { return };
    let id = id.to_string();
    let w = win.clone();
    let loader = widgets::Loader::new(
        move || {
            let (c, id) = (c.clone(), id.clone());
            async move { c.playlist(&id).await }
        },
        move |p: Playlist| playlist_content(&w, p),
    );
    let page = detail_page(t("Playlist"), "playlist", &loader.stack);
    // Songs added or removed elsewhere in the app show up here too.
    let l2 = loader.clone();
    rows::watch_playlists(&loader.stack, move || l2.reload());
    win.push(&page);
}

fn playlist_content(win: &Window, p: Playlist) -> gtk::Widget {
    let Some(c) = accounts::client() else { return gtk::Box::new(gtk::Orientation::Vertical, 0).upcast() };
    let songs = p.entry.clone();
    let mine = p.owned_by(&c.username);
    let editable = p.songs_editable_by(&c.username);
    let art = c.cover_art_url(p.cover_art.as_deref(), 1200);
    let mut meta = vec![fmt::songs(songs.len() as i64)];
    if let Some(l) = fmt::length(p.duration) {
        meta.push(l);
    }
    if !mine {
        if let Some(o) = &p.owner {
            meta.push(f("by {a0}", &[("a0", o)]));
        }
    }
    let (w, p2, s0) = (win.clone(), p.clone(), songs.clone());
    let menu = square("view-more-horizontal-symbolic", t("More"), false, move || {
        let mut a = vec![
            Action::new("media-playlist-consecutive-symbolic", t("Play next"), { let s = s0.clone(); move || crate::music::play_next(s.clone()) }),
            Action::new("view-list-symbolic", t("Add to queue"), { let s = s0.clone(); move || crate::music::enqueue(s.clone()) }),
        ];
        if rows::can_share() {
            a.push(Action::new("send-to-symbolic", t("Share a link"), { let (w, id, n) = (w.clone(), p2.id.clone(), p2.name.clone()); move || rows::share_link(&w, vec![id.clone()], n.clone()) }));
        }
        if mine {
            a.push(Action::new("document-edit-symbolic", t("Rename"), { let (w, p2) = (w.clone(), p2.clone()); move || rows::rename_playlist(&w, &p2) }));
            a.push(Action::new("user-trash-symbolic", t("Delete playlist"), {
                let (w, p2) = (w.clone(), p2.clone());
                move || {
                    let w2 = w.clone();
                    rows::delete_playlist(&w, &p2, move || {
                        if w2.nav().visible_page().and_then(|x| x.tag()).as_deref() == Some("playlist") {
                            w2.pop();
                        }
                    })
                }
            }));
        }
        rows::sheet(&w, None, "view-list-bullet-symbolic", &p2.name, "", a);
    });
    let header = hero_header(art, "view-list-bullet-symbolic", &p.name, p.comment.as_deref().map(|c| (c, None)), &meta.join("  ·  "), vec![download_button(songs.clone()).upcast(), menu.upcast()]);
    let mut rows = vec![Row::Widget(header)];
    if songs.is_empty() {
        rows.push(Row::Widget(widgets::empty("audio-x-generic-symbolic", t("This playlist is empty"), if editable { Some(t("Add songs from their menu, using Add to playlist.")) } else { None }).upcast()));
    } else {
        let (s1, s2) = (songs.clone(), songs.clone());
        rows.push(Row::Widget(rows::play_shuffle(move || crate::music::play(s1.clone(), 0), move || crate::music::shuffle(s2.clone())).upcast()));
        rows.extend((0..songs.len()).map(Row::Song));
    }
    rows.push(Row::Widget(bottom_space(90)));
    let s3 = songs.clone();
    let (w, pid, pname) = (win.clone(), p.id.clone(), p.name.clone());
    let extra: Option<Rc<dyn Fn(&Song, usize) -> Vec<Action>>> = if editable {
        Some(Rc::new(move |s: &Song, i: usize| {
            let (w, pid, pname, sid) = (w.clone(), pid.clone(), pname.clone(), s.id.clone());
            vec![Action::new("list-remove-symbolic", t("Remove from this playlist"), move || {
                let Ok(c) = accounts::require() else { return };
                let (pid, sid) = (pid.clone(), sid.clone());
                // The server removes by position: check it against the playlist as it is now.
                widgets::act(
                    &w,
                    async move {
                        let now = c.playlist(&pid).await?.entry;
                        let at = if now.get(i).is_some_and(|x| x.id == sid) { Some(i) } else { now.iter().position(|x| x.id == sid) };
                        if let Some(at) = at {
                            c.update_playlist(&pid, None, &[], &[at]).await?;
                        }
                        Ok(())
                    },
                    &f("Removed from {a0}", &[("a0", &pname)]),
                    rows::playlists_changed,
                );
            })]
        }))
    } else {
        None
    };
    let ctx = SongCtx { on_play: Rc::new(move |i| crate::music::play(s3.clone(), i)), extra, ..Default::default() };
    RowList::new(win, rows, songs.into_iter().map(Some).collect(), ctx, None).scroller.clone().upcast()
}
