// SPDX-License-Identifier: GPL-3.0-only
//! The mini player and the Now playing screen with its lyrics, Up next and sleep timer
//! (NowPlaying.kt, RemoteQueueDialog.kt).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::{Offer, Repeat, State};
use crate::api::models::{Lyrics, LyricsSource};
use crate::data::{accounts, prefs, stars};
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::rows::{self, Action};
use crate::ui::window::Window;
use crate::ui::{fmt, images, widgets};

thread_local! {
    static MINI: RefCell<Option<gtk::Widget>> = const { RefCell::new(None) };
}

fn icon_button(icon: &str, tooltip: &str, css: &[&str], on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).valign(gtk::Align::Center).build();
    for c in css {
        b.add_css_class(c);
    }
    b.connect_clicked(move |_| on());
    b
}

fn play_icon(playing: bool) -> &'static str {
    if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" }
}

fn play_label(playing: bool) -> &'static str {
    if playing { t("Pause") } else { t("Play") }
}

/// The mini player: a floating card while music is loaded (one widget for the whole app). Tap it for Now playing.
pub fn mini_player(_win: &Window) -> gtk::Widget {
    if let Some(w) = MINI.with(|m| m.borrow().clone()) {
        return w;
    }
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("mini-player");
    card.connect_map(|_| crate::ui::window::mini_shown(true));
    card.connect_unmap(|_| crate::ui::window::mini_shown(false));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_margin_start(8);
    row.set_margin_end(8);
    row.set_margin_top(8);
    row.set_margin_bottom(6);
    let (art, set_art) = images::art_slot(44, "audio-x-generic-symbolic", "mini-art");
    row.append(&art);
    let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
    texts.set_hexpand(true);
    texts.set_valign(gtk::Align::Center);
    let title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build();
    let artist = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).build();
    texts.append(&title);
    texts.append(&artist);
    row.append(&texts);
    let spinner = adw::Spinner::builder().visible(false).valign(gtk::Align::Center).build();
    spinner.set_size_request(44, 20);
    row.append(&spinner);
    let play = icon_button("media-playback-start-symbolic", t("Play"), &["mini-play"], super::toggle);
    row.append(&play);
    let next = icon_button("media-skip-forward-symbolic", t("Next song"), &["flat"], super::next);
    row.append(&next);
    card.append(&row);
    let bar = gtk::ProgressBar::builder().css_classes(["mini-progress"]).margin_start(18).margin_end(18).margin_bottom(4).build();
    card.append(&bar);
    let click = gtk::GestureClick::new();
    click.connect_released(|g, _, x, y| {
        if let Some(w) = g.widget() {
            if let Some(hit) = w.pick(x, y, gtk::PickFlags::DEFAULT) {
                if hit.ancestor(gtk::Button::static_type()).is_some() {
                    return;
                }
            }
        }
        if let Some(win) = Window::current() {
            open_now_playing(&win);
        }
    });
    card.add_controller(click);
    let fill = {
        let (card, title, artist, play, next, bar, spinner) = (card.clone(), title.clone(), artist.clone(), play.clone(), next.clone(), bar.clone(), spinner.clone());
        move |s: &State| {
            card.set_visible(s.has_media());
            let Some(song) = &s.current else { return };
            title.set_label(&song.title);
            artist.set_label(song.artist.as_deref().unwrap_or(if song.is_radio() { t("Live") } else { "" }));
            // A station has no next song and no progress.
            next.set_visible(!song.is_radio() || s.queue.len() > 1);
            bar.set_visible(!song.is_radio());
            play.set_icon_name(play_icon(s.playing));
            play.set_tooltip_text(Some(play_label(s.playing)));
            let loading = s.buffering;
            play.set_visible(!loading);
            spinner.set_visible(loading);
            bar.set_fraction(if s.duration_ms > 0 { (s.position_ms as f64 / s.duration_ms as f64).clamp(0.0, 1.0) } else { 0.0 });
            set_art(super::art_url(song, 300).as_deref());
        }
    };
    fill(&super::state());
    super::watch(&card, fill);
    let w: gtk::Widget = card.upcast();
    MINI.with(|m| m.replace(Some(w.clone())));
    w
}

/// "Pausing: x min left" / "After this song", or None without a timer.
fn sleep_label(s: &State) -> Option<String> {
    if s.sleep_end_of_track {
        return Some(t("After this song").into());
    }
    let at = s.sleep_at_ms?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let min = ((at - now) / 60_000).max(0) + 1;
    Some(f("{a0} min left", &[("a0", &min)]))
}

fn panel_button(icon: &str, label: &str) -> (gtk::Button, adw::ButtonContent) {
    let b = gtk::Button::builder().css_classes(["panel-button"]).build();
    let c = adw::ButtonContent::builder().icon_name(icon).label(label).can_shrink(true).build();
    b.set_child(Some(&c));
    b.set_hexpand(true);
    (b, c)
}

/// How high the mini player is (it grows with the text).
pub fn mini_height() -> i32 {
    MINI.with(|m| m.borrow().clone()).map_or(0, |w| w.measure(gtk::Orientation::Vertical, -1).1)
}

/// The Now playing screen.
pub fn open_now_playing(win: &Window) {
    if win.nav().visible_page().and_then(|p| p.tag()).as_deref() == Some("now-playing") {
        return;
    }
    if let Some(p) = win.nav().find_page("now-playing") {
        win.nav().pop_to_page(&p);
        return;
    }
    let stack = gtk::Stack::new();
    stack.add_named(&widgets::empty("audio-x-generic-symbolic", t("Nothing playing"), Some(t("Play a song, an album or a playlist and it shows up here."))), Some("empty"));
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(16);
    let clamp = adw::Clamp::builder().maximum_size(440).child(&body).build();
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    stack.add_named(&sc, Some("player"));

    let header = adw::HeaderBar::new();
    header.set_show_back_button(false);
    header.set_show_end_title_buttons(false);
    let w2 = win.clone();
    header.pack_start(&icon_button("go-down-symbolic", t("Close"), &["square-button"], move || w2.pop()));
    let w2 = win.clone();
    // A song's menu (rating, playlists, download) says nothing about a station: only stopping it does.
    let w4 = win.clone();
    let stop = icon_button("media-playback-stop-symbolic", t("Stop the radio"), &["square-button"], move || {
        super::stop();
        w4.pop();
    });
    header.pack_end(&stop);
    let more = icon_button("view-more-symbolic", t("More"), &["square-button"], move || {
        let Some(song) = super::state().current else { return };
        let w3 = w2.clone();
        let extra = vec![
            Action::new("computer-symbolic", t("Resume from another device"), super::resume_from_other_device),
            Action::new("media-playback-stop-symbolic", t("Stop and clear the queue"), move || {
                super::stop();
                w3.pop();
            }),
        ];
        rows::song_sheet(&w2, &song, extra);
    });
    header.pack_end(&more);
    let from = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let from_label = widgets::label(t("Playing from"));
    from_label.set_ellipsize(gtk::pango::EllipsizeMode::None);
    from_label.set_wrap(true);
    from_label.set_justify(gtk::Justification::Center);
    from_label.set_xalign(0.5);
    from.append(&from_label);
    let album = gtk::Button::builder().css_classes(["flat", "np-album-button"]).build();
    let album_l = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(24).css_classes(["ctrl-label", "np-album"]).build();
    album.set_child(Some(&album_l));
    let w2 = win.clone();
    album.connect_clicked(move |_| {
        if let Some(id) = super::state().current.and_then(|s| s.album_id).filter(|x| !x.is_empty()) {
            crate::ui::detail::open_album(&w2, &id);
        }
    });
    from.append(&album);
    header.set_title_widget(Some(&from));

    let (art, set_art) = images::art_slot(-1, "audio-x-generic-symbolic", "np-art");
    let aspect = gtk::AspectFrame::builder().ratio(1.0).obey_child(false).child(&art).margin_top(12).build();
    art.set_hexpand(true);
    art.set_vexpand(true);
    // Easter egg: tap the artwork 7 times and it turns into a spinning record.
    let taps: Rc<RefCell<Vec<i64>>> = Rc::new(RefCell::new(vec![]));
    let vinyl = Rc::new(Cell::new(false));
    let hole = gtk::Box::builder().css_classes(["vinyl-hole"]).halign(gtk::Align::Center).valign(gtk::Align::Center).visible(false).can_target(false).build();
    hole.set_size_request(34, 34);
    art.add_overlay(&hole);
    let art_click = gtk::GestureClick::new();
    {
        let (w2, taps, vinyl, art, hole) = (win.clone(), taps.clone(), vinyl.clone(), art.clone(), hole.clone());
        let tapped = super::finger::taps(&art_click);
        art_click.connect_released(move |_, _, x, y| {
            if !tapped(x, y) {
                return;
            }
            let now = glib::monotonic_time() / 1000;
            let mut tp = taps.borrow_mut();
            tp.retain(|x| now - *x < 600 * 7);
            tp.push(now);
            let quick = tp.len() >= 2 && tp.windows(2).all(|p| p[1] - p[0] < 600);
            if tp.len() >= 7 && quick {
                tp.clear();
                let on = !vinyl.get();
                vinyl.set(on);
                if on {
                    art.add_css_class("vinyl");
                    if super::state().playing {
                        art.add_css_class("spinning");
                    }
                    crate::ui::egg::fire(t("Now spinning on vinyl 💿"));
                } else {
                    art.remove_css_class("vinyl");
                    art.remove_css_class("spinning");
                }
                hole.set_visible(on);
                return;
            }
            if tp.len() == 1 {
                // A single tap opens the album (as on Android), unless more taps follow.
                let (w3, taps2) = (w2.clone(), taps.clone());
                glib::timeout_add_local_once(std::time::Duration::from_millis(650), move || {
                    if taps2.borrow().len() == 1 {
                        taps2.borrow_mut().clear();
                        if let Some(id) = super::state().current.and_then(|s| s.album_id).filter(|x| !x.is_empty()) {
                            crate::ui::detail::open_album(&w3, &id);
                        }
                    }
                });
            }
        });
    }
    art.add_controller(art_click);
    body.append(&aspect);
    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    title_row.set_margin_top(24);
    let tcol = gtk::Box::new(gtk::Orientation::Vertical, 4);
    tcol.set_hexpand(true);
    let title = gtk::Label::builder().xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-1"]).build();
    let artist = gtk::Button::builder().css_classes(["flat", "np-artist"]).halign(gtk::Align::Start).build();
    let artist_l = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label"]).build();
    artist.set_child(Some(&artist_l));
    let w2 = win.clone();
    artist.connect_clicked(move |_| {
        if let Some(id) = super::state().current.and_then(|s| s.artist_id).filter(|x| !x.is_empty()) {
            crate::ui::detail::open_artist(&w2, &id);
        }
    });
    tcol.append(&title);
    tcol.append(&artist);
    title_row.append(&tcol);
    let heart = gtk::Button::builder().css_classes(["flat", "np-heart"]).valign(gtk::Align::End).build();
    heart.connect_clicked(|_| {
        if let Some(s) = super::state().current {
            let on = stars::is_starred(&s.id, s.starred.is_some());
            stars::set(crate::api::calls::StarKind::Song, &s.id, !on);
        }
    });
    title_row.append(&heart);
    body.append(&title_row);
    let scale = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).draw_value(false).margin_top(14).css_classes(["np-seek"]).build();
    scale.set_range(0.0, 1.0);
    body.append(&scale);
    let times = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let pos = gtk::Label::builder().xalign(0.0).hexpand(true).css_classes(["mono", "dim-label", "caption"]).build();
    let dur = gtk::Label::builder().xalign(1.0).css_classes(["mono", "dim-label", "caption"]).build();
    times.append(&pos);
    times.append(&dur);
    body.append(&times);
    // In place of the seek bar while a station plays: it is live, there is nothing to seek in.
    let live = gtk::Label::builder().label(t("Live")).xalign(0.0).css_classes(["mono", "accent-text"]).margin_top(20).visible(false).build();
    body.append(&live);
    // Dragging the bar: the time follows, the seek happens when you let go (a short pause).
    let scrub: Rc<Cell<Option<i64>>> = Rc::new(Cell::new(None));
    let scrub_gen = Rc::new(Cell::new(0u32));
    {
        let (scrub, generation, pos) = (scrub.clone(), scrub_gen.clone(), pos.clone());
        scale.connect_change_value(move |_, _, v| {
            let ms = v.max(0.0) as i64;
            scrub.set(Some(ms));
            pos.set_label(&fmt::clock(ms));
            let n = generation.get().wrapping_add(1);
            generation.set(n);
            let (scrub, generation) = (scrub.clone(), generation.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
                if generation.get() == n {
                    if let Some(ms) = scrub.take() {
                        super::seek_to(ms);
                    }
                }
            });
            glib::Propagation::Proceed
        });
    }

    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    controls.set_margin_top(20);
    let shuffle = icon_button("media-playlist-shuffle-symbolic", t("Shuffle"), &["flat", "np-toggle"], super::toggle_shuffle);
    let prev = icon_button("media-skip-backward-symbolic", t("Previous"), &["np-side"], super::previous);
    let play_box = gtk::Overlay::new();
    let play = icon_button("media-playback-start-symbolic", t("Play"), &["np-play"], super::toggle);
    let play_spin = adw::Spinner::builder().visible(false).halign(gtk::Align::Center).valign(gtk::Align::Center).can_target(false).css_classes(["np-spinner"]).build();
    play_spin.set_size_request(32, 32);
    play_box.set_child(Some(&play));
    play_box.add_overlay(&play_spin);
    let next = icon_button("media-skip-forward-symbolic", t("Next"), &["np-side"], super::next);
    let repeat = icon_button("media-playlist-repeat-symbolic", t("Repeat"), &["flat", "np-toggle"], super::cycle_repeat);
    let items: [&gtk::Widget; 5] = [shuffle.upcast_ref(), prev.upcast_ref(), play_box.upcast_ref(), next.upcast_ref(), repeat.upcast_ref()];
    for (i, b) in items.into_iter().enumerate() {
        b.set_hexpand(true);
        b.set_halign(match i {
            0 => gtk::Align::Start,
            4 => gtk::Align::End,
            _ => gtk::Align::Center,
        });
        controls.append(b);
    }
    body.append(&controls);
    // Each as wide as its label, centred, 8 apart (Android's Row with spacedBy(8.dp, CenterHorizontally)):
    // equal thirds cut "Als Nächstes" and "Songtext" short.
    let panels = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    panels.set_halign(gtk::Align::Center);
    panels.set_margin_top(28);
    let (lyr, lyr_c) = panel_button("format-text-plaintext-symbolic", t("Lyrics"));
    let (upn, upn_c) = panel_button("view-list-symbolic", t("Up next"));
    let (slp, slp_c) = panel_button("weather-clear-night-symbolic", t("Sleep"));
    for b in [&lyr, &upn, &slp] {
        b.set_hexpand(false);
    }
    // Where the three don't fit whole beside each other (German at 360 px), they go without their
    // icons rather than cut a label short; with large text below each other. Looked at again when the
    // window gets another width and when the sleep button says how long it still is.
    let fit_panels = {
        let (p, contents) = (panels.downgrade(), [lyr_c.downgrade(), upn_c.downgrade(), slp_c.downgrade()]);
        Rc::new(move |width: i32| {
            let Some(p) = p.upgrade() else { return };
            let icons = |on: bool| {
                for c in contents.iter().filter_map(|c| c.upgrade()) {
                    // AdwButtonContent: a box with the icon, then the label.
                    if let Some(icon) = c.first_child().and_then(|b| b.first_child()).filter(|w| w.is::<gtk::Image>()) {
                        icon.set_visible(on);
                    }
                }
            };
            let fits = |p: &gtk::Box| p.measure(gtk::Orientation::Horizontal, -1).1 <= width - 40;
            p.set_orientation(gtk::Orientation::Horizontal);
            p.set_halign(gtk::Align::Center);
            icons(true);
            if !fits(&p) {
                icons(false);
                if !fits(&p) {
                    p.set_orientation(gtk::Orientation::Vertical);
                    p.set_halign(gtk::Align::Fill);
                }
            }
        })
    };
    // (The one beside the player on a wide screen says the same.)
    let (s_b, s_c) = panel_button("weather-clear-night-symbolic", t("Sleep"));
    s_b.set_hexpand(false);
    let room = Rc::new(Cell::new(0));
    let (fp, r) = (fit_panels.clone(), room.clone());
    crate::ui::fit::when_sized(&panels, move |_, width| {
        r.set(width);
        fp(width);
    });
    let w2 = win.clone();
    lyr.connect_clicked(move |_| lyrics_sheet(&w2));
    let w2 = win.clone();
    upn.connect_clicked(move |_| queue_sheet(&w2));
    let w2 = win.clone();
    slp.connect_clicked(move |_| sleep_sheet(&w2));
    panels.append(&lyr);
    panels.append(&upn);
    panels.append(&slp);
    body.append(&panels);

    let fill = {
        let (from_label, art) = (from_label.clone(), art.clone());
        let (stop, more, live, times, album, lyr, prev, next) = (stop.clone(), more.clone(), live.clone(), times.clone(), album.clone(), lyr.clone(), prev.clone(), next.clone());
        let (stack, album_l, title, artist_l, scale, pos, dur, shuffle, play, play_spin, repeat, scrub, heart, slp, slp_c, s_b) =
            (stack.clone(), album_l.clone(), title.clone(), artist_l.clone(), scale.clone(), pos.clone(), dur.clone(), shuffle.clone(), play.clone(), play_spin.clone(), repeat.clone(), scrub.clone(), heart.clone(), slp.clone(), slp_c.clone(), s_b.clone());
        move |s: &State| {
            stack.set_visible_child_name(if s.has_media() { "player" } else { "empty" });
            // Nothing plays: no "playing from", menu or stop above an empty page.
            from.set_visible(s.current.is_some());
            let Some(song) = &s.current else {
                more.set_visible(false);
                stop.set_visible(false);
                return;
            };
            let radio = song.is_radio();
            // A station on its own: nothing to skip to, shuffle or repeat.
            let alone = radio && s.queue.len() < 2;
            for w in [stop.upcast_ref::<gtk::Widget>(), live.upcast_ref()] {
                w.set_visible(radio);
            }
            for w in [more.upcast_ref::<gtk::Widget>(), heart.upcast_ref(), scale.upcast_ref(), times.upcast_ref(), album.upcast_ref(), lyr.upcast_ref()] {
                w.set_visible(!radio);
            }
            for w in [&shuffle, &prev, &next, &repeat] {
                w.set_visible(!alone);
            }
            let from = [song.album.clone().filter(|a| !a.is_empty()), song.suffix.clone().map(|x| x.to_uppercase())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            album_l.set_label(&from.to_uppercase());
            from_label.set_label(&if radio { t("Radio station") } else if s.endless { t("Endless queue") } else { t("Playing from") }.to_uppercase());
            // The record spins while music plays.
            if art.has_css_class("vinyl") && s.playing { art.add_css_class("spinning") } else { art.remove_css_class("spinning") }
            title.set_label(&song.title);
            let who = [song.artist.clone().filter(|a| !a.is_empty()), song.album.clone().filter(|a| !a.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" — ");
            artist_l.set_label(&who);
            set_art(super::art_url(song, 1200).as_deref());
            scale.set_range(0.0, s.duration_ms.max(1) as f64);
            if scrub.get().is_none() {
                scale.set_value(s.position_ms as f64);
                pos.set_label(&fmt::clock(s.position_ms));
            }
            dur.set_label(&fmt::clock(s.duration_ms));
            play.set_icon_name(play_icon(s.playing));
            play.set_tooltip_text(Some(play_label(s.playing)));
            let loading = s.buffering && !s.playing;
            play_spin.set_visible(loading);
            play.set_opacity(if loading { 0.0 } else { 1.0 });
            if s.shuffle { shuffle.add_css_class("np-on") } else { shuffle.remove_css_class("np-on") }
            repeat.set_icon_name(if s.repeat == Repeat::One { "media-playlist-repeat-song-symbolic" } else { "media-playlist-repeat-symbolic" });
            if s.repeat != Repeat::Off { repeat.add_css_class("np-on") } else { repeat.remove_css_class("np-on") }
            let starred = stars::is_starred(&song.id, song.starred.is_some());
            heart.set_icon_name(if starred { "emote-love-symbolic" } else { "heart-outline-symbolic" });
            heart.set_tooltip_text(Some(if starred { t("Remove from favourites") } else { t("Add to favourites") }));
            if starred { heart.add_css_class("np-on") } else { heart.remove_css_class("np-on") }
            let left = sleep_label(s);
            for b in [&slp, &s_b] {
                if left.is_some() { b.add_css_class("selected") } else { b.remove_css_class("selected") }
            }
            let l = left.unwrap_or_else(|| t("Sleep").to_string());
            if slp_c.label() != l {
                slp_c.set_label(&l);
                s_c.set_label(&l);
                if room.get() > 0 {
                    fit_panels(room.get());
                }
            }
        }
    };
    fill(&super::state());
    let f2 = fill.clone();
    super::watch(&stack, fill);
    stars::watch(&stack, move || f2(&super::state()));
    // "x min left" counts down by itself.
    let st = stack.clone();
    glib::timeout_add_seconds_local(15, move || {
        if st.root().is_none() {
            return glib::ControlFlow::Break;
        }
        super::notify_soon();
        glib::ControlFlow::Continue
    });

    // Wide screens (tablets, landscape): Up next and Lyrics beside the player instead of in a sheet.
    let side = gtk::Box::new(gtk::Orientation::Vertical, 8);
    side.set_hexpand(true);
    side.set_visible(false);
    let side_stack = gtk::Stack::builder().vhomogeneous(false).vexpand(true).build();
    let side_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    side_buttons.set_margin_start(16);
    side_buttons.set_margin_top(8);
    let (q_b, _) = panel_button("view-list-symbolic", t("Up next"));
    let (l_b, _) = panel_button("format-text-plaintext-symbolic", t("Lyrics"));
    q_b.set_hexpand(false);
    l_b.set_hexpand(false);
    let w3 = win.clone();
    s_b.connect_clicked(move |_| sleep_sheet(&w3));
    side_buttons.append(&q_b);
    side_buttons.append(&l_b);
    side_buttons.append(&s_b);
    side.append(&side_buttons);
    side.append(&side_stack);
    let show_side = {
        let (side_stack, q_b, l_b) = (side_stack.clone(), q_b.clone(), l_b.clone());
        Rc::new(move |which: &str| {
            if let Some(old) = side_stack.child_by_name("panel") {
                side_stack.remove(&old);
            }
            let radio = super::on_radio();
            l_b.set_visible(!radio);
            let which = if radio { "queue" } else { which };
            let w = if which == "lyrics" { lyrics_panel() } else { Some(queue_panel()) };
            if let Some(w) = w {
                side_stack.add_named(&w, Some("panel"));
            }
            if which == "lyrics" { l_b.add_css_class("selected"); q_b.remove_css_class("selected") } else { q_b.add_css_class("selected"); l_b.remove_css_class("selected") }
        })
    };
    let sq = show_side.clone();
    q_b.connect_clicked(move |_| sq("queue"));
    let sl = show_side.clone();
    l_b.connect_clicked(move |_| sl("lyrics"));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    stack.set_hexpand(true);
    row.append(&stack);
    row.append(&side);
    let bin = adw::BreakpointBin::builder().width_request(360).height_request(140).child(&row).build();
    let wide = adw::Breakpoint::new(adw::BreakpointCondition::parse("min-width: 700sp and min-aspect-ratio: 4/3").unwrap_or_else(|_| adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MinWidth, 700.0, adw::LengthUnit::Sp)));
    // The phone on its side: less space between the parts too, so that the buttons are there without scrolling.
    let low = adw::Breakpoint::new(adw::BreakpointCondition::parse("min-width: 700sp and min-aspect-ratio: 4/3 and max-height: 420px").unwrap_or_else(|_| adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxHeight, 420.0, adw::LengthUnit::Px)));
    for (w, prop, space) in [(aspect.upcast_ref::<gtk::Widget>(), "margin-top", 0), (title_row.upcast_ref(), "margin-top", 8), (scale.upcast_ref(), "margin-top", 2), (controls.upcast_ref(), "margin-top", 6), (body.upcast_ref(), "margin-bottom", 8)] {
        low.add_setter(w, prop, Some(&space.to_value()));
    }
    // (Only one of the two holds at a time, the last that fits.)
    for b in [wide, low] {
        b.add_setter(&side, "visible", Some(&true.to_value()));
        b.add_setter(&panels, "visible", Some(&false.to_value()));
        let ss = show_side.clone();
        b.connect_apply(move |_| ss("queue"));
        bin.add_breakpoint(b);
    }
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&bin));
    let page = adw::NavigationPage::builder().title(t("Now playing")).tag("now-playing").child(&tv).build();
    win.push(&page);
}

fn sheet(win: &Window, title: &str, content: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let d = adw::Dialog::builder().title(title).content_width(440).content_height(560).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&widgets::sheet_bar(title));
    tv.set_content(Some(content));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
    d
}

/// The sleep timer: 5 to 90 minutes, at the end of this song, or off.
fn sleep_sheet(win: &Window) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(16);
    let d = sheet(win, t("Sleep timer"), &widgets::sheet_scroll(&body));
    let s = super::state();
    if let Some(l) = sleep_label(&s) {
        body.append(&gtk::Label::builder().label(f("Pausing: {a0}", &[("a0", &l)])).xalign(0.0).css_classes(["accent-text"]).margin_start(24).margin_bottom(8).build());
    }
    let option = |label: String, on: Box<dyn Fn()>| {
        let b = gtk::Button::builder().label(label).css_classes(["sheet-action"]).build();
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_xalign(0.0);
        }
        let d = d.clone();
        b.connect_clicked(move |_| {
            on();
            d.close();
        });
        b
    };
    for m in [5u32, 10, 15, 30, 45, 60, 90] {
        body.append(&option(p("{n} minute", "{n} minutes", m as i64, &[]), Box::new(move || super::sleep_in(m))));
    }
    if !s.on_radio() {
        body.append(&option(t("At the end of this song").into(), Box::new(super::sleep_at_end_of_track)));
    }
    if sleep_label(&s).is_some() {
        let b = option(t("Turn off").into(), Box::new(super::cancel_sleep));
        b.add_css_class("error-text");
        body.append(&b);
    }
}

/// The song's lyrics: from the cache, your server or LRCLIB. Synced lyrics follow the music
/// (the line being sung stays a third of the way down unless you scrolled), tap a line to jump there.
fn lyrics_sheet(win: &Window) {
    if let Some(w) = lyrics_panel() {
        sheet(win, t("Lyrics"), &w);
    }
}

/// The lyrics panel (in a sheet on phones, beside the player on wide screens).
fn lyrics_panel() -> Option<gtk::Widget> {
    let song = super::state().current?;
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.set_margin_start(20);
    head.set_margin_end(8);
    let source = widgets::label("");
    source.set_hexpand(true);
    // (In large text the button beside it left only "FROM YOU…".)
    source.set_ellipsize(gtk::pango::EllipsizeMode::None);
    source.set_wrap(true);
    head.append(&source);
    let again = gtk::Button::builder().css_classes(["flat", "accent-text"]).visible(false).build();
    again.set_child(Some(&widgets::wraps(adw::ButtonContent::builder().icon_name("view-refresh-symbolic").label(t("Search again")).build())));
    head.append(&again);
    col.append(&head);
    let stack = gtk::Stack::builder().vhomogeneous(false).vexpand(true).build();
    col.append(&stack);
    let current_id = Rc::new(RefCell::new(String::new()));
    let load: Rc<dyn Fn(crate::api::models::Song, bool)> = {
        let (stack, source, again) = (stack.clone(), source.clone(), again.clone());
        Rc::new(move |song: crate::api::models::Song, refresh: bool| {
            if let Some(old) = stack.child_by_name("content") {
                stack.remove(&old);
            }
            // (A station isn't a song: nobody is asked for its words.)
            if song.is_radio() {
                stack.add_named(&widgets::empty(crate::ui::stations::ICON, t("Radio station"), None), Some("content"));
                again.set_visible(false);
                return;
            }
            stack.add_named(&widgets::empty("audio-x-generic-symbolic", t("Looking for lyrics"), None), Some("content"));
            source.set_label("");
            again.set_visible(false);
            let Some(session) = accounts::active() else { return };
            let (client, key) = (session.client.clone(), session.account.key());
            let online = prefs::load().lyrics_online;
            let local = client.is_local();
            let (stack, source, again) = (stack.clone(), source.clone(), again.clone());
            rt::spawn_local(async move {
                let s2 = song.clone();
                let r = rt::run(async move { crate::api::lyrics::lyrics(client, key, s2, refresh, online).await }).await;
                if let Some(old) = stack.child_by_name("content") {
                    stack.remove(&old);
                }
                again.set_visible(true);
                let w: gtk::Widget = match r {
                    Err(e) => widgets::error_view(&e, || {}).upcast(),
                    Ok(Some(l)) if l.instrumental => widgets::empty("audio-x-generic-symbolic", t("Instrumental"), Some(t("LRCLIB lists this song as having no words."))).upcast(),
                    Ok(Some(l)) if !l.lines.is_empty() => {
                        source.set_label(if l.source == LyricsSource::Lrclib { t("FROM LRCLIB.NET") } else { t("FROM YOUR SERVER") });
                        lyrics_view(l)
                    }
                    _ => widgets::empty(
                        "audio-x-generic-symbolic",
                        t("No lyrics for this song"),
                        Some(if online && !local { t("Neither your server nor LRCLIB has lyrics for this song. NaviCtrl looks again in a week, or tap Search again.") } else { t("Navidrome reads lyrics from the files' tags or from .lrc files next to them.") }),
                    )
                    .upcast(),
                };
                stack.add_named(&w, Some("content"));
            });
        })
    };
    current_id.replace(song.id.clone());
    load(song, false);
    {
        let (load, cur) = (load.clone(), current_id.clone());
        again.connect_clicked(move |_| {
            if let Some(s) = super::state().current {
                cur.replace(s.id.clone());
                load(s, true);
            }
        });
    }
    // Another song: its lyrics.
    super::watch(&stack, move |s: &State| {
        if let Some(song) = &s.current {
            if *current_id.borrow() != song.id {
                current_id.replace(song.id.clone());
                load(song.clone(), false);
            }
        }
    });
    Some(col.upcast())
}

fn lyrics_view(l: Lyrics) -> gtk::Widget {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.set_margin_start(24);
    list.set_margin_end(24);
    list.set_margin_top(12);
    list.set_margin_bottom(160);
    let mut labels = vec![];
    for line in &l.lines {
        let lab = gtk::Label::builder().label(if line.value.trim().is_empty() { "♪" } else { &line.value }).xalign(0.0).wrap(true).css_classes(["lyric"]).margin_top(8).margin_bottom(8).build();
        if l.synced {
            lab.add_css_class("lyric-dim");
            if let Some(start) = line.start {
                lab.set_tooltip_text(Some(t("Play from this line")));
                let g = gtk::GestureClick::new();
                g.connect_released(move |_, _, _, _| super::seek_to(start));
                lab.add_controller(g);
            }
        }
        list.append(&lab);
        labels.push(lab);
    }
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&list).build();
    if l.synced {
        let lines = l.lines.clone();
        let current = Rc::new(Cell::new(-2i64));
        // A scroll by hand: the lines don't move for a few seconds.
        let user_at = Rc::new(Cell::new(0i64));
        let drag = gtk::GestureDrag::new();
        let u2 = user_at.clone();
        drag.connect_drag_begin(move |_, _, _| u2.set(glib::monotonic_time()));
        sc.add_controller(drag);
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let u3 = user_at.clone();
        scroll.connect_scroll(move |_, _, _| {
            u3.set(glib::monotonic_time());
            glib::Propagation::Proceed
        });
        sc.add_controller(scroll);
        let sc2 = sc.clone();
        super::watch(&sc, move |s: &State| {
            let idx = crate::api::lyrics::current_index(&lines, s.position_ms);
            if idx == current.get() {
                return;
            }
            if let Some(old) = labels.get(current.get().max(0) as usize).filter(|_| current.get() >= 0) {
                old.remove_css_class("lyric-active");
                old.add_css_class("lyric-dim");
            }
            current.set(idx);
            if idx < 0 {
                return;
            }
            if let Some(now) = labels.get(idx as usize) {
                now.remove_css_class("lyric-dim");
                now.add_css_class("lyric-active");
                if glib::monotonic_time() - user_at.get() > 4_000_000 {
                    if let Some(p) = now.compute_point(&list, &gtk::graphene::Point::new(0.0, 0.0)) {
                        let adj = sc2.vadjustment();
                        adj.set_value((p.y() as f64 - adj.page_size() / 3.0).max(0.0));
                    }
                }
            }
        });
    }
    sc.upcast()
}

/// Up next: tap a song to play it, drag to reorder, × to remove; Clear empties what's after this song.
fn queue_sheet(win: &Window) {
    sheet(win, t("Up next"), &queue_panel());
}

/// The Up next panel (in a sheet on phones, beside the player on wide screens).
fn queue_panel() -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.set_margin_start(20);
    head.set_margin_end(8);
    let left = widgets::label("");
    left.set_hexpand(true);
    left.set_ellipsize(gtk::pango::EllipsizeMode::None);
    left.set_wrap(true);
    head.append(&left);
    let endless = gtk::Image::builder().icon_name("media-playlist-repeat-symbolic").tooltip_text(t("Endless")).css_classes(["accent-text"]).visible(false).build();
    head.append(&endless);
    let clear = gtk::Button::builder().css_classes(["flat", "accent-text"]).build();
    clear.set_child(Some(&adw::ButtonContent::builder().icon_name("edit-clear-all-symbolic").label(t("Clear")).build()));
    clear.connect_clicked(|_| super::clear_up_next());
    head.append(&clear);
    col.append(&head);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["queue-list"]).build();
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&list).build();
    col.append(&sc);
    list.connect_row_activated(|_, r| super::skip_to(r.index().max(0) as usize));
    let shown: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(vec![]));
    let shown_index = Rc::new(Cell::new(usize::MAX));
    let first = Rc::new(Cell::new(true));
    let fill = {
        let (list, sc) = (list.clone(), sc.clone());
        move |s: &State| {
            let n = s.queue.len().saturating_sub(s.index + 1);
            left.set_label(&if s.endless { f("{a0} queued, more on the way", &[("a0", &n)]) } else { p("{n} song", "{n} songs", n as i64, &[]) }.to_uppercase());
            endless.set_visible(s.endless);
            let keys: Vec<u64> = s.queue.iter().map(|e| e.key).collect();
            if *shown.borrow() == keys && shown_index.get() == s.index {
                return;
            }
            shown.replace(keys);
            shown_index.set(s.index);
            list.remove_all();
            for (i, e) in s.queue.iter().enumerate() {
                let current = i == s.index;
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                row.set_margin_start(4);
                row.set_margin_end(4);
                row.set_margin_top(6);
                row.set_margin_bottom(6);
                let handle = gtk::Image::builder().icon_name("list-drag-handle-symbolic").tooltip_text(t("Drag to reorder")).css_classes(["dim-label"]).build();
                handle.set_size_request(40, 40);
                row.append(&handle);
                let o = gtk::Overlay::new();
                let (art, set) = images::art_slot(44, "audio-x-generic-symbolic", "mini-art");
                set(super::art_url(&e.song, 160).as_deref());
                o.set_child(Some(&art));
                if current {
                    let shade = gtk::Box::builder().css_classes(["playing-shade"]).build();
                    shade.append(&gtk::Image::builder().icon_name("audio-volume-high-symbolic").tooltip_text(t("Playing")).css_classes(["accent-text"]).hexpand(true).build());
                    o.add_overlay(&shade);
                }
                row.append(&o);
                let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
                texts.set_hexpand(true);
                texts.set_valign(gtk::Align::Center);
                let tl = gtk::Label::builder().label(&e.song.title).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
                if current {
                    tl.add_css_class("accent-text");
                }
                texts.append(&tl);
                if let Some(a) = &e.song.artist {
                    texts.append(&gtk::Label::builder().label(a).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).build());
                }
                row.append(&texts);
                if !current {
                    row.append(&icon_button("window-close-symbolic", t("Remove from queue"), &["flat"], move || super::remove_at(i)));
                }
                let lr = gtk::ListBoxRow::builder().child(&row).activatable(true).build();
                if current {
                    lr.add_css_class("queue-current");
                }
                let drag = gtk::DragSource::builder().actions(gtk::gdk::DragAction::MOVE).build();
                drag.connect_prepare(move |_, _, _| Some(gtk::gdk::ContentProvider::for_value(&(i as u32).to_value())));
                handle.add_controller(drag);
                super::finger::moves(&handle, &lr, &sc, false, super::move_item);
                let drop = gtk::DropTarget::new(u32::static_type(), gtk::gdk::DragAction::MOVE);
                drop.connect_drop(move |_, v, _, _| {
                    if let Ok(from) = v.get::<u32>() {
                        let from = from as usize;
                        if from != i {
                            glib::idle_add_local_once(move || super::move_item(from, i));
                        }
                    }
                    true
                });
                lr.add_controller(drop);
                list.append(&lr);
            }
            if first.replace(false) {
                let (sc, idx, list) = (sc.clone(), s.index.saturating_sub(1), list.clone());
                glib::idle_add_local_once(move || {
                    if let Some(r) = list.row_at_index(idx as i32) {
                        if let Some(p) = r.compute_point(&list, &gtk::graphene::Point::new(0.0, 0.0)) {
                            sc.vadjustment().set_value(p.y() as f64);
                        }
                    }
                });
            }
        }
    };
    fill(&super::state());
    super::watch(&list, fill);
    col.upcast()
}

/// Opens the "lyrics", "queue" (Up next) or "sleep" panel of Now playing.
pub fn open_panel(win: &Window, which: &str) {
    match which {
        "lyrics" => lyrics_sheet(win),
        "sleep" => sleep_sheet(win),
        _ => queue_sheet(win),
    }
}

/// "Continue from another device?": the play queue saved on the server differs from the one here.
pub fn offer_dialog(win: &Window, o: Offer) {
    let q = &o.queue;
    let from = q.changed_by.clone().filter(|x| !x.trim().is_empty()).unwrap_or_else(|| t("another app").into());
    let when = fmt::parse_iso(q.changed.as_deref().unwrap_or("")).and_then(|d| d.to_local().ok()).map(|d| crate::i18n::format_date(&d, "%-d %b, %H:%M")).map(|s| s.to_string());
    let song = [Some(o.current.title.clone()), o.current.artist.clone().filter(|a| !a.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" — ");
    let at = format!("{}  ·  {}", f("At {a0}", &[("a0", &fmt::clock(q.position))]), p("{n} song", "{n} songs", q.entry.len() as i64, &[]));
    let saved = match when {
        Some(w) => f("Saved by {a0} on {a1}", &[("a0", &from), ("a1", &w)]),
        None => f("Saved by {a0}", &[("a0", &from)]),
    };
    let d = adw::AlertDialog::new(Some(t("Continue from another device?")), Some(&format!("{song}\n{at}\n\n{saved}")));
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.add_responses(&[("keep", t("Keep this queue")), ("continue", t("Continue here"))]);
    d.set_response_appearance("continue", adw::ResponseAppearance::Suggested);
    d.set_close_response("keep");
    d.connect_response(None, |_, r| {
        if r == "continue" {
            super::accept_offer();
        } else {
            super::decline_offer();
        }
    });
    d.present(Some(win.widget()));
}
