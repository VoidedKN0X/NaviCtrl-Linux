// SPDX-License-Identifier: GPL-3.0-only
pub mod fit;
pub mod calm;
pub mod inview;
pub mod room;
pub mod slider;
pub mod through;
pub mod title_slot;
pub mod unreadable;
pub mod detail;
pub mod egg;
pub mod favourites;
pub mod fmt;
pub mod home;
pub mod images;
pub mod near;
pub mod list;
pub mod cover;
pub mod lock;
pub mod playlists;
pub mod pull;
pub mod rows;
pub mod search;
pub mod settings;
pub mod signin;
pub mod songs;
pub mod stations;
pub mod util;
pub mod hint;
pub mod widgets;
pub mod window;
pub mod you;

use window::Window;

/// Opens what a notification, the MPRIS "Raise" or NAVICTRL_PAGE points at (for checking screens on a
/// device): a tab name, "album/<id>", "artist/<id>", "playlist/<id>", "stations", "you", "settings", "equalizer",
/// "accounts", "downloads", "shares", "signin", "now-playing", "panel/lyrics|queue|sleep",
/// "shuffle-all", "play-album/<id>", "menu-song/<id>", "app-lock", "backup-restore/<file>".
pub fn open_target(win: &Window, target: &str) {
    if lock::opens_later(target) {
        return;
    }
    let parts: Vec<&str> = target.splitn(2, '/').collect();
    let arg = parts.get(1).copied().unwrap_or("");
    match parts[0] {
        "songs" | "favourites" | "playlists" | "search" => win.select_tab(parts[0]),
        "album" if !arg.is_empty() => detail::open_album(win, arg),
        "artist" if !arg.is_empty() => detail::open_artist(win, arg),
        "playlist" if !arg.is_empty() => detail::open_playlist(win, arg),
        "you" => you::open(win),
        "stations" => stations::open(win),
        #[cfg(feature = "testhooks")]
        "toast" => win.toast("A message that is long enough to wrap over two lines"),
        // A message while the mini player shows: over the tabs ("toast-mini") and on a pushed screen.
        #[cfg(feature = "testhooks")]
        "toast-mini" | "toast-mini-page" => {
            crate::music::play_song_list(crate::api::models::SongSort::Title, true, 0);
            let (w, page) = (win.clone(), parts[0] == "toast-mini-page");
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(3500), move || {
                if page {
                    settings::open(&w);
                }
                for ms in [900, 6900] {
                    let w2 = w.clone();
                    gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || w2.toast("A message that is long enough to wrap over two lines"));
                }
            });
        }
        "settings" => settings::open(win),
        "equalizer" => settings::open_equalizer(win),
        "accounts" => you::accounts_page(win),
        "downloads" => you::open_downloads(win),
        "shares" => you::open_shares(win),
        "signin" => signin::open_add(win),
        "now-playing" => crate::music::open_now_playing(win),
        "panel" => crate::music::open_panel(win, arg),
        "shuffle-all" => crate::music::shuffle_all(),
        "resume" => crate::music::resume_from_other_device(),
        "play-songs" => crate::music::play_song_list(crate::api::models::SongSort::Title, true, arg.parse().unwrap_or(0)),
        "play-album" if !arg.is_empty() => {
            let Ok(c) = crate::data::accounts::require() else { return };
            let id = arg.to_string();
            widgets::spawn(win, async move { Ok(c.album(&id).await?.song) }, |s| crate::music::play(s, 0));
        }
        #[cfg(feature = "testhooks")]
        "download-album" if !arg.is_empty() => {
            let Ok(c) = crate::data::accounts::require() else { return };
            let id = arg.to_string();
            widgets::spawn(win, async move { Ok(c.album(&id).await?.song) }, |s| crate::data::downloads::enqueue(&s));
        }
        "menu-song" if !arg.is_empty() => {
            let Ok(c) = crate::data::accounts::require() else { return };
            let (id, w) = (arg.to_string(), win.clone());
            widgets::spawn(win, async move { c.song(&id).await }, move |s| rows::song_sheet(&w, &s, vec![]));
        }
        "sort" => win.select_tab("songs"),
        "app-lock" => lock::pin_request(win, lock::Request::Enable, || {}),
        "backup-export" => settings::export(win),
        _ => {}
    }
}
#[allow(dead_code)] // shared, identical in every Ctrl app
pub mod blurbar;
#[cfg(feature = "testhooks")]
pub mod frametest;
pub mod release;
#[cfg(feature = "testhooks")]
pub mod soak;
pub mod touchtext;
