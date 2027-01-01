// SPDX-License-Identifier: GPL-3.0-only
//! Settings (SettingsScreens.kt, EqualizerScreen.kt, BackupSection.kt): look, privacy and the app
//! lock, playback (gapless, crossfade, ReplayGain), the equalizers, play queue sync, streaming,
//! downloads, lyrics, listening history and settings export and import.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::{backup, lock, prefs};
use crate::data::prefs::{PEQ_MAX_BANDS, PEQ_MAX_GAIN_TENTHS, PEQ_MAX_HZ, PEQ_MAX_Q, PEQ_MIN_HZ, PEQ_MIN_PREAMP_TENTHS, PEQ_MIN_Q, PeqBand, PeqType};
use crate::i18n::{f, p, t};
use crate::music::dsp;
use crate::rt;
use crate::ui::fmt;
use crate::ui::lock::Request;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

fn kbps(v: u32) -> String {
    f("{a0} kbps", &[("a0", &v)])
}

fn quality() -> Vec<(u32, String)> {
    let mut v = vec![(0u32, t("Original files").to_string())];
    v.extend([320u32, 256, 192, 128, 96].iter().map(|k| (*k, kbps(*k))));
    v
}

fn formats() -> Vec<(String, String)> {
    prefs::FORMATS.iter().map(|x| (x.to_string(), prefs::format_label(x).to_string())).collect()
}

fn mb(v: u32) -> String {
    f("{a0} MB", &[("a0", &v)])
}

fn gb(v: u32) -> String {
    f("{a0} GB", &[("a0", &v)])
}

pub fn lock_timeouts() -> Vec<(String, String)> {
    vec![
        ("IMMEDIATELY".into(), t("As soon as you leave the app").into()),
        ("MINUTE_1".into(), t("After 1 minute away").into()),
        ("MINUTES_5".into(), t("After 5 minutes away").into()),
        ("MINUTES_15".into(), t("After 15 minutes away").into()),
        ("HOUR_1".into(), t("After 1 hour away").into()),
        ("RESTART".into(), t("Only when the app restarts").into()),
    ]
}

pub fn open(win: &Window) {
    let body = widgets::column();
    let (page, _) = widgets::page(t("Settings"), &widgets::scroll(&body));
    fill(win, &body);
    let (w, b) = (win.clone(), body.clone());
    // Back from the PIN or equalizer pages: show the current state.
    let first = Cell::new(true);
    page.connect_showing(move |_| {
        if !first.replace(false) {
            fill(&w, &b);
        }
    });
    win.push(&page);
}

fn refill_later(win: &Window, body: &gtk::Box) {
    let (w, b) = (win.clone(), body.clone());
    glib::idle_add_local_once(move || fill(&w, &b));
}

fn fill(win: &Window, body: &gtk::Box) {
    let scroll_to = body.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>().map(|s| s.vadjustment().value());
    while let Some(c) = body.first_child() {
        body.remove(&c);
        crate::ui::release::removed(&c);
    }
    let s = prefs::load();

    let g = Group::new(Some(t("Appearance")));
    let themes = vec![("SYSTEM".to_string(), t("Follow system").to_string()), ("LIGHT".into(), t("Light").into()), ("DARK".into(), t("Dark").into()), ("BLACK".into(), t("Pure black").into())];
    g.add(&widgets::choice_row(win, t("Theme"), Some("preferences-desktop-appearance-symbolic"), themes, s.theme.clone(), |v| {
        prefs::update(|p| p.theme = v.clone());
        crate::theme::apply(&v.to_lowercase());
    }));
    g.add(&widgets::switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), None, s.dynamic_color, |on| {
        let p = prefs::update(|p| p.dynamic_color = on);
        crate::theme::set_options(p.dynamic_color, p.reduce_transparency);
    }));
    g.add(&widgets::switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), None, s.reduce_transparency, |on| {
        let p = prefs::update(|p| p.reduce_transparency = on);
        crate::theme::set_options(p.dynamic_color, p.reduce_transparency);
    }));
    body.append(&g.root);

    body.append(&privacy_group(win, &s).root);

    // Playback: gapless, crossfade, ReplayGain and the equalizer.
    let g = Group::new(Some(t("Playback"))).with_footer(t("ReplayGain uses the loudness values your server reads from the music files (OpenSubsonic). Songs without them play as they are."));
    g.add(&widgets::switch_row(t("Gapless playback"), Some(t("Loads the next song ahead so it follows without a pause. Crossfade is skipped between songs that run on from the same album.")), Some("view-continuous-symbolic"), s.gapless, |v| {
        prefs::update(|p| p.gapless = v);
    }));
    let mut cf = vec![(0u32, t("Off").to_string())];
    cf.extend([1u32, 2, 3, 4, 5, 6, 8, 10, 12].iter().map(|x| (*x, p("{n} second", "{n} seconds", *x as i64, &[]))));
    g.add(&widgets::choice_row(win, t("Crossfade"), Some("media-playlist-shuffle-symbolic"), cf, s.crossfade_sec, |v| {
        prefs::update(|p| p.crossfade_sec = v);
    }));
    let rg = vec![("OFF".to_string(), t("Off").to_string()), ("TRACK".into(), t("Track: every song equally loud").into()), ("ALBUM".into(), t("Album: keeps the loudness differences within an album").into())];
    let (w, b) = (win.clone(), body.clone());
    g.add(&widgets::choice_row(win, t("ReplayGain"), Some("audio-volume-high-symbolic"), rg, s.replay_gain.clone(), move |v| {
        prefs::update(|p| p.replay_gain = v);
        refill_later(&w, &b);
    }));
    if s.replay_gain != "OFF" {
        let pre: Vec<(i32, String)> = [-6, -3, 0, 3, 6, 9, 12].iter().map(|x| (*x, f("{a0} dB", &[("a0", &if *x > 0 { format!("+{x}") } else { x.to_string() })]))).collect();
        g.add(&widgets::choice_row(win, t("Preamp"), Some("multimedia-volume-control-symbolic"), pre, s.replay_gain_preamp, |v| {
            prefs::update(|p| p.replay_gain_preamp = v);
        }));
        g.add(&widgets::switch_row(t("Prevent clipping"), Some(t("Never raises a song so far that its loudest moment would distort")), Some("audio-volume-overamplified-symbolic"), s.prevent_clipping, |v| {
            prefs::update(|p| p.prevent_clipping = v);
        }));
    }
    let w = win.clone();
    g.add(&widgets::nav_row(t("Equalizer"), Some(if s.eq_enabled || s.peq_enabled { t("On") } else { t("Off") }), Some("multimedia-equalizer-symbolic"), move || open_equalizer(&w)));
    body.append(&g.root);

    let g = Group::new(Some(t("Other devices"))).with_footer(t("Uses your server's saved play queue, the same one other Subsonic apps and devices use. It's only stored on your own server."));
    g.add(&widgets::switch_row(t("Sync the play queue"), Some(t("Saves your queue, song and position on your server, and offers to continue a queue saved by another device")), Some("network-transmit-receive-symbolic"), s.queue_sync, |v| {
        prefs::update(|p| p.queue_sync = v);
    }));
    g.add(&widgets::nav_row(t("Resume from another device"), Some(t("Look for the queue saved on your server now")), Some("computer-symbolic"), crate::music::resume_from_other_device));
    body.append(&g.root);

    let g = Group::new(Some(t("Streaming"))).with_footer(t("Lower quality is converted on your server, so it needs a transcoder set up in Navidrome (it has one by default)."));
    g.add(&widgets::choice_row(win, t("Quality on Wi-Fi"), None, quality(), s.wifi_bitrate, |v| {
        prefs::update(|p| p.wifi_bitrate = v);
    }));
    g.add(&widgets::choice_row(win, t("Quality on mobile data"), None, quality(), s.mobile_bitrate, |v| {
        prefs::update(|p| p.mobile_bitrate = v);
    }));
    g.add(&widgets::choice_row(win, t("Format for lower quality"), None, formats(), s.format.clone(), |v| {
        prefs::update(|p| p.format = v);
    }));
    let mut cache = vec![(0u32, t("Off").to_string()), (512, mb(512))];
    cache.extend([1u32, 2, 4, 8].iter().map(|x| (x * 1024, gb(*x))));
    let (w, b) = (win.clone(), body.clone());
    g.add(&widgets::choice_row(win, t("Keep played music on the phone"), None, cache, s.cache_mb, move |v| {
        prefs::update(|p| p.cache_mb = v);
        refill_later(&w, &b);
    }));
    g.add(&widgets::switch_row(t("Load the next song ahead on mobile data"), Some(if s.cache_mb > 0 { t("While a song plays on mobile data, the whole next song is fetched and kept on the phone, so music carries on where reception drops. Uses mobile data for songs you may skip.") } else { t("Needs Keep played music on the phone: choose a size above and restart NaviCtrl") }), None, s.preload_mobile, |v| {
        prefs::update(|p| p.preload_mobile = v);
    }));
    body.append(&g.root);
    body.append(&gtk::Label::builder().label(t("A change to the cache size applies the next time the app starts.")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["group-footer"]).build());

    let g = Group::new(None);
    let bg_sub = |on: bool| if on { t("Music and downloads go on with the window closed, and unfinished downloads continue after you sign in to the phone") } else { t("Off: NaviCtrl quits when you close it, stopping music and pausing downloads until you open it") };
    let bg = widgets::switch_row(t("Run in the background"), Some(bg_sub(s.background)), Some("system-run-symbolic"), s.background, |on| {
        prefs::update(|p| p.background = on);
        crate::data::downloads::set_autostart(on && crate::data::downloads::busy());
    });
    {
        let r = bg.clone();
        bg.connect_active_notify(move |row| r.set_subtitle(&gtk::glib::markup_escape_text(bg_sub(row.is_active()))));
    }
    g.add(&bg);
    body.append(&g.root);

    let g = Group::new(Some(t("Downloads"))).with_footer(t("Downloads that lose their connection carry on where they stopped once the phone is back online."));
    let (w, b) = (win.clone(), body.clone());
    g.add(&widgets::choice_row(win, t("Download quality"), None, quality(), s.download_bitrate, move |v| {
        prefs::update(|p| p.download_bitrate = v);
        refill_later(&w, &b);
    }));
    if s.download_bitrate > 0 {
        g.add(&widgets::choice_row(win, t("Download format"), None, formats(), s.download_format.clone(), |v| {
            prefs::update(|p| p.download_format = v);
        }));
    }
    let mut lim = vec![(0u32, t("No limit").to_string())];
    lim.extend([1u32, 2, 4, 8, 16, 32, 64].iter().map(|x| (x * 1024, gb(*x))));
    if !lim.iter().any(|(v, _)| *v == s.download_limit_mb) {
        lim.push((s.download_limit_mb, mb(s.download_limit_mb)));
    }
    g.add(&widgets::choice_row(win, t("Space for downloads"), None, lim, s.download_limit_mb, |v| {
        prefs::update(|p| p.download_limit_mb = v);
    }));
    g.add(&widgets::switch_row(t("Download on Wi-Fi only"), None, None, s.download_wifi_only, |v| {
        prefs::update(|p| p.download_wifi_only = v);
    }));
    body.append(&g.root);

    let g = Group::new(Some(t("Lyrics"))).with_footer(t("Only the song's title, artist, album and length are sent to lrclib.net, a free, open lyrics database. Nothing about you or your server. Lyrics are kept on the phone, so each song is looked up once. Never used for music on this phone."));
    g.add(&widgets::switch_row(t("Find lyrics online (LRCLIB)"), Some(t("When your server has no lyrics for a song, look them up on lrclib.net")), Some("format-text-plaintext-symbolic"), s.lyrics_online, |v| {
        prefs::update(|p| p.lyrics_online = v);
    }));
    body.append(&g.root);

    let g = Group::new(Some(t("Listening history"))).with_footer(t("Navidrome passes plays on to Last.fm or ListenBrainz if you've linked them there."));
    g.add(&widgets::switch_row(t("Report what I play"), Some(t("Updates play counts, recently played and scrobbles")), None, s.scrobble, |v| {
        prefs::update(|p| p.scrobble = v);
    }));
    body.append(&g.root);

    body.append(&backup_group(win, body));
    if let Some(v) = scroll_to {
        let b = body.clone();
        glib::idle_add_local_once(move || {
            if let Some(sc) = b.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>() {
                sc.vadjustment().set_value(v);
            }
        });
    }
}

/// Privacy and security: the shared Ctrl series app lock.
fn privacy_group(win: &Window, s: &prefs::Prefs) -> Group {
    let lock_on = lock::enabled();
    let g = Group::new(Some(t("Privacy and security")));
    if lock_on {
        g.set_footer(Some(t("Music that's already playing and downloads in progress carry on while NaviCtrl is locked, with their controls in the notification and on the lock screen. They keep the sign-in they need in memory until they stop; anything new needs an unlock.")));
    }
    let w = win.clone();
    g.add(&widgets::switch_row(
        t("App lock"),
        Some(t("Ask for an app PIN (and optionally your fingerprint) when opening NaviCtrl. While locked, your server password stays encrypted with the PIN.")),
        Some("system-lock-screen-symbolic"),
        lock_on,
        move |on| {
            if on == lock::enabled() {
                return;
            }
            crate::ui::lock::pin_request(&w, if on { Request::Enable } else { Request::Disable }, || {});
        },
    ));
    if lock_on {
        let w = win.clone();
        g.add(&widgets::nav_row(t("Change app PIN"), Some(&f("At least {a0} digits, separate from your phone's PIN", &[("a0", &lock::PIN_MIN)])), Some("dialog-password-symbolic"), move || {
            crate::ui::lock::pin_request(&w, Request::Change, || {});
        }));
        let fp = widgets::switch_row(
            t("Unlock with fingerprint"),
            Some(t("Your fingerprint, checked by the phone itself. The PIN is still needed after a restart and every 72 hours.")),
            Some("auth-fingerprint-symbolic"),
            lock::biometric_enabled(),
            |_| {},
        );
        let w = win.clone();
        let fp2 = fp.clone();
        // Turning it on needs the PIN first, then a fingerprint match.
        fp.connect_active_notify(move |r| {
            if r.is_active() == lock::biometric_enabled() {
                return;
            }
            if !r.is_active() {
                lock::disable_biometric();
                return;
            }
            let (w, fp2) = (w.clone(), fp2.clone());
            rt::spawn_local(async move {
                if !crate::data::fprint::available().await {
                    w.toast(t("Set up a fingerprint on this phone first"));
                    fp2.set_active(false);
                    return;
                }
                let w2 = w.clone();
                crate::ui::lock::pin_request(&w, Request::Fingerprint, move || {
                    let (w, at) = (w2.clone(), lock::locks());
                    w.toast(t("Confirm your fingerprint"));
                    rt::spawn_local(async move {
                        let ok = crate::ui::lock::turn_on_finger(&w, at).await;
                        if !ok && lock::locks() == at {
                            w.toast(t("Couldn't set up fingerprint unlock"));
                        }
                        // (Settings was built again when the PIN page closed: this once more, with the switch as it is.)
                        if let Some(p) = w.nav().visible_page() {
                            p.emit_by_name::<()>("showing", &[]);
                        }
                    });
                });
            });
        });
        // Left without the PIN: the switch shows the real state again.
        fp.connect_map(|r| r.set_active(lock::biometric_enabled()));
        g.add(&fp);
        g.add(&widgets::choice_row(win, t("Lock again"), Some("preferences-system-time-symbolic"), lock_timeouts(), s.lock_timeout.clone(), |v| {
            prefs::update(|p| p.lock_timeout = v);
        }));
    }
    g
}

// ---------------------------------------------------------------- export and import

fn now_iso() -> String {
    glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default()
}

fn backup_group(win: &Window, body: &gtk::Box) -> gtk::Widget {
    let g = Group::new(Some(t("Export and import"))).with_footer(t("The file holds NaviCtrl's settings: quality, downloads, playback, both equalizers, lyrics, listening history, look and sort order. It has no accounts, server addresses or passwords, and nothing of the app lock, Lock again, Hide in screenshots or Hide in recent apps: an import leaves those as they are."));
    let w = win.clone();
    g.add(&widgets::button_row(t("Export settings"), Some(t("Save them as a file, for example in Downloads or a cloud folder")), Some("document-save-symbolic"), move || export(&w)));
    let (w, b) = (win.clone(), body.clone());
    g.add(&widgets::button_row(t("Import settings"), Some(t("Load a settings file saved before")), Some("document-open-symbolic"), move || import(&w, &b)));
    g.root.upcast()
}

pub fn export(win: &Window) {
    let d = gtk::FileDialog::builder().modal(true).build();
    let date = glib::DateTime::now_local().ok().and_then(|d| d.format("%Y-%m-%d").ok()).map(|s| s.to_string()).unwrap_or_default();
    d.set_initial_name(Some(&format!("navictrl-settings-{date}.json")));
    crate::ui::lock::expect_return();
    let w = win.clone();
    d.save(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let ok = file.path().is_some_and(|path| crate::data::save_as::write(&path, backup::export(&prefs::load(), &now_iso()).as_bytes()).is_ok());
        w.toast(if ok { t("Settings saved") } else { t("Couldn't save the file") });
    });
}

pub fn import(win: &Window, body: &gtk::Box) {
    let filter = gtk::FileFilter::new();
    filter.add_mime_type("application/json");
    filter.add_pattern("*.json");
    filter.set_name(Some("JSON"));
    let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let d = gtk::FileDialog::builder().modal(true).filters(&filters).build();
    crate::ui::lock::expect_return();
    let (w, body) = (win.clone(), body.clone());
    d.open(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let Some(path) = file.path() else {
            w.toast(t("Couldn't read the file"));
            return;
        };
        if std::fs::metadata(&path).map(|m| m.len() as usize > backup::MAX_BYTES).unwrap_or(false) {
            w.toast(t("That isn't a NaviCtrl settings file"));
            return;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            w.toast(t("Couldn't read the file"));
            return;
        };
        confirm_import(&w, &body, &text);
    });
}

fn confirm_import(win: &Window, body: &gtk::Box, text: &str) {
    match backup::parse(text) {
        Err(backup::BackupError::TooNew) => win.toast(t("This file is from a newer NaviCtrl. Update the app first.")),
        Err(backup::BackupError::NotValid) => win.toast(t("That isn't a NaviCtrl settings file")),
        Ok(b) => {
            let created = b.created_at.clone().map(|c| c.chars().take(10).collect::<String>()).unwrap_or_else(|| "?".into());
            let msg = f(
                "Settings saved on {a0} with NaviCtrl {a1} replace the ones here: streaming and download quality, the size of the played-music cache, playback (gapless, crossfade, ReplayGain), both equalizers with their bands, lyrics lookup, listening history, queue sync, theme and sort order.\n\nYour accounts, passwords, downloads, the app lock and the privacy switches are not in the file and stay as they are. A different cache size takes effect after a restart.",
                &[("a0", &created), ("a1", &b.app_version.clone().unwrap_or_else(|| "?".into()))],
            );
            let (w, body) = (win.clone(), body.clone());
            widgets::confirm(win, t("Import these settings?"), Some(&msg), t("Import"), false, move || {
                let next = backup::apply(&prefs::load(), &b.settings);
                prefs::update(|p| *p = next.clone());
                crate::theme::apply(&next.theme.to_lowercase());
                crate::theme::set_options(next.dynamic_color, next.reduce_transparency);
                w.toast(t("Settings imported"));
                fill(&w, &body);
            });
        }
    }
}

// ---------------------------------------------------------------- equalizer

fn hz_label(hz: i32) -> String {
    if hz >= 1000 {
        let k = hz as f64 / 1000.0;
        if k >= 10.0 || k.fract() == 0.0 { format!("{} kHz", k as i32) } else { fmt::decimal(&format!("{k:.1} kHz")) }
    } else {
        format!("{hz} Hz")
    }
}

fn db_label(tenths: f64) -> String {
    f("{a0} dB", &[("a0", &fmt::decimal(&format!("{:+.1}", tenths / 10.0)))])
}

/// Saves a moment after the last change (sliders), so dragging doesn't write the file every step.
fn debounced_save(generation: &Rc<Cell<u32>>, apply: impl FnOnce(&mut prefs::Prefs) + 'static) {
    let n = generation.get().wrapping_add(1);
    generation.set(n);
    let g = generation.clone();
    let apply = RefCell::new(Some(apply));
    glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || {
        if g.get() == n {
            if let Some(a) = apply.take() {
                prefs::update(a);
            }
        }
    });
}

/// The equalizer with presets and bass boost, and the parametric equalizer.
pub fn open_equalizer(win: &Window) {
    let body = widgets::column();
    let (page, _) = widgets::page(t("Equalizer"), &widgets::scroll(&body));
    fill_eq(win, &body);
    win.push(&page);
}

fn fill_eq(win: &Window, body: &gtk::Box) {
    let scroll_to = body.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>().map(|s| s.vadjustment().value());
    while let Some(c) = body.first_child() {
        body.remove(&c);
    }
    let s = prefs::load();
    let refill = {
        let (w, b) = (win.clone(), body.clone());
        Rc::new(move || {
            let (w, b) = (w.clone(), b.clone());
            glib::idle_add_local_once(move || fill_eq(&w, &b));
        })
    };
    let g = Group::new(None).with_footer(t("The equalizer, its presets and bass boost are NaviCtrl's own filters inside the player, so they work the same on the speaker, headphones and Bluetooth."));
    let r = refill.clone();
    g.add(&widgets::switch_row(t("Use the equalizer"), Some(t("Changes are heard straight away, also on Bluetooth and in the car")), Some("multimedia-equalizer-symbolic"), s.eq_enabled, move |v| {
        prefs::update(|p| p.eq_enabled = v);
        r();
    }));
    body.append(&g.root);

    // Presets.
    let g = Group::new(Some(t("Presets")));
    let flow = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(8).row_spacing(8).margin_start(14).margin_end(14).margin_top(14).margin_bottom(14).homogeneous(false).css_classes(["filter-chips"]).build();
    let presets = dsp::presets();
    let mut chips: Vec<(i32, String)> = vec![(-1, t("Custom").to_string())];
    chips.extend(presets.iter().enumerate().map(|(i, (n, _))| (i as i32, n.to_string())));
    let mut first: Option<gtk::ToggleButton> = None;
    for (i, name) in chips {
        let tb = gtk::ToggleButton::builder().label(name).build();
        if let Some(fb) = &first {
            tb.set_group(Some(fb));
        } else {
            first = Some(tb.clone());
        }
        let selected = if i < 0 { !(0..presets.len() as i32).contains(&s.eq_preset) } else { s.eq_preset == i };
        tb.set_active(selected);
        let r = refill.clone();
        tb.connect_toggled(move |b| {
            if !b.is_active() {
                return;
            }
            prefs::update(|p| {
                if i < 0 {
                    // Custom starts from what's heard now, so picking it doesn't jump.
                    let ps = dsp::presets();
                    if p.eq_preset >= 0 && (p.eq_preset as usize) < ps.len() {
                        p.eq_bands = ps[p.eq_preset as usize].1.to_vec();
                    }
                    p.eq_preset = -1;
                } else {
                    p.eq_preset = i;
                }
            });
            r();
        });
        flow.insert(&tb, -1);
    }
    let fr = gtk::ListBoxRow::builder().activatable(false).child(&flow).build();
    g.add(&fr);
    body.append(&g.root);

    // Bands.
    let g = Group::new(Some(t("Bands")));
    let levels = dsp::eq_levels(&s);
    let generation = Rc::new(Cell::new(0u32));
    for (band, hz) in dsp::EQ_HZ.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_margin_start(16);
        row.set_margin_end(16);
        row.set_margin_top(4);
        row.set_margin_bottom(4);
        let l = widgets::label(&hz_label(*hz));
        l.set_width_chars(8);
        row.append(&l);
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, dsp::EQ_MIN as f64, dsp::EQ_MAX as f64, 50.0);
        scale.set_value(levels.get(band).copied().unwrap_or(0) as f64);
        scale.set_hexpand(true);
        scale.add_css_class("eq-scale");
        let val = gtk::Label::builder().label(f("{a0} dB", &[("a0", &fmt::decimal(&format!("{:+.1}", levels.get(band).copied().unwrap_or(0) as f64 / 100.0)))])).width_chars(9).xalign(1.0).css_classes(["mono", "dim-label", "caption"]).build();
        row.append(&scale);
        row.append(&val);
        let generation_now = generation.clone();
        let whole = |v: f64| (v / 50.0).round() as i32 * 50;
        scale.connect_value_changed(move |sc| val.set_label(&f("{a0} dB", &[("a0", &fmt::decimal(&format!("{:+.1}", whole(sc.value()) as f64 / 100.0)))])));
        // (The sound and the preset stay as they are while a finger is only on its way past.)
        crate::ui::slider::sends(&scale, move |v| {
            let v = whole(v);
            let mut now = prefs::load();
            let mut lv = dsp::eq_levels(&now);
            lv[band] = v;
            now.eq_preset = -1;
            now.eq_bands = lv.clone();
            dsp::preview(&now);
            debounced_save(&generation_now, move |p| {
                p.eq_preset = -1;
                p.eq_bands = lv;
            });
        });
        g.add(&gtk::ListBoxRow::builder().activatable(false).child(&row).build());
    }
    body.append(&g.root);

    // Bass boost.
    let g = Group::new(Some(t("Bass boost"))).with_footer(t("Only while the equalizer is on."));
    let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
    row.set_margin_start(16);
    row.set_margin_end(16);
    row.set_margin_top(10);
    row.set_margin_bottom(10);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    top.append(&gtk::Label::builder().label(t("Strength")).xalign(0.0).hexpand(true).build());
    let pct = |v: i32| if v < 1 { t("Off").to_string() } else { format!("{}%", v / 10) };
    let val = gtk::Label::builder().label(pct(s.bass_boost)).css_classes(["mono", "dim-label"]).build();
    top.append(&val);
    row.append(&top);
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1000.0, 10.0);
    scale.set_value(s.bass_boost as f64);
    let generation_now = generation.clone();
    scale.connect_value_changed(move |sc| val.set_label(&pct(sc.value().round() as i32)));
    crate::ui::slider::sends(&scale, move |v| {
        let v = v.round() as i32;
        let mut now = prefs::load();
        now.bass_boost = v;
        dsp::preview(&now);
        debounced_save(&generation_now, move |p| p.bass_boost = v);
    });
    row.append(&scale);
    g.add(&gtk::ListBoxRow::builder().activatable(false).child(&row).build());
    body.append(&g.root);

    body.append(&parametric(win, &s, refill.clone()).root);
    if let Some(v) = scroll_to {
        let b = body.clone();
        glib::idle_add_local_once(move || {
            if let Some(sc) = b.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>() {
                sc.vadjustment().set_value(v);
            }
        });
    }
}

const CURVE_DB: f64 = 18.0;

/// The parametric equalizer's curve from 20 Hz to 20 kHz, between -18 and +18 dB.
fn curve(bands: Rc<RefCell<(Vec<PeqBand>, i32)>>) -> gtk::Widget {
    let area = gtk::DrawingArea::builder().content_height(120).hexpand(true).build();
    area.set_draw_func(move |a, cr, w, h| {
        let (w, h) = (w as f64, h as f64);
        let color = a.color();
        let (bs, pre) = bands.borrow().clone();
        cr.set_source_rgba(color.red() as f64, color.green() as f64, color.blue() as f64, 0.18);
        cr.set_line_width(1.0);
        cr.move_to(0.0, h / 2.0);
        cr.line_to(w, h / 2.0);
        for hz in [100.0f64, 1000.0, 10_000.0] {
            let x = (hz / 20.0).ln() / 1000f64.ln() * w;
            cr.move_to(x, 0.0);
            cr.line_to(x, h);
        }
        let _ = cr.stroke();
        let sm = adw::StyleManager::default();
        let accent = if prefs::load().dynamic_color {
            sm.accent_color_rgba()
        } else if sm.is_dark() {
            gtk::gdk::RGBA::new(0.984, 0.573, 0.235, 1.0)
        } else {
            gtk::gdk::RGBA::new(0.761, 0.255, 0.047, 1.0)
        };
        cr.set_source_rgba(accent.red() as f64, accent.green() as f64, accent.blue() as f64, 1.0);
        cr.set_line_width(2.0);
        for i in 0..=96 {
            let hz = 20.0 * 1000f64.powf(i as f64 / 96.0);
            let db = dsp::response_db(&bs, pre, hz).clamp(-CURVE_DB, CURVE_DB);
            let (x, y) = (w * i as f64 / 96.0, h / 2.0 - db / CURVE_DB * (h / 2.0));
            if i == 0 { cr.move_to(x, y) } else { cr.line_to(x, y) }
        }
        let _ = cr.stroke();
    });
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.set_margin_start(16);
    col.set_margin_end(16);
    col.set_margin_top(10);
    col.set_margin_bottom(10);
    col.append(&area);
    let axis = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    axis.append(&gtk::Label::builder().label("20 Hz").xalign(0.0).hexpand(true).css_classes(["mono", "dim-label", "caption"]).build());
    axis.append(&gtk::Label::builder().label(format!("±{} dB", CURVE_DB as i32)).css_classes(["mono", "dim-label", "caption"]).build());
    axis.append(&gtk::Label::builder().label("20 kHz").xalign(1.0).hexpand(true).css_classes(["mono", "dim-label", "caption"]).build());
    col.append(&axis);
    col.upcast()
}

/// Slider positions (0..1) for the frequency and Q, on scales where every octave is as wide as the next.
fn hz_to_pos(hz: i32) -> f64 {
    ((hz.clamp(PEQ_MIN_HZ, PEQ_MAX_HZ) as f64) / 20.0).ln() / 1000f64.ln()
}

fn pos_to_hz(pos: f64) -> i32 {
    let hz = 20.0 * 1000f64.powf(pos.clamp(0.0, 1.0));
    let step = if hz < 100.0 { 1.0 } else if hz < 1000.0 { 10.0 } else { 100.0 };
    (((hz / step).round() * step) as i32).clamp(PEQ_MIN_HZ, PEQ_MAX_HZ)
}

fn q_to_pos(q: i32) -> f64 {
    ((q.clamp(PEQ_MIN_Q, PEQ_MAX_Q) as f64) / PEQ_MIN_Q as f64).ln() / (PEQ_MAX_Q as f64 / PEQ_MIN_Q as f64).ln()
}

fn pos_to_q(pos: f64) -> i32 {
    let q = PEQ_MIN_Q as f64 * (PEQ_MAX_Q as f64 / PEQ_MIN_Q as f64).powf(pos.clamp(0.0, 1.0));
    (((q / 5.0).round() * 5.0) as i32).clamp(PEQ_MIN_Q, PEQ_MAX_Q)
}

fn parametric(win: &Window, s: &prefs::Prefs, refill: Rc<dyn Fn()>) -> Group {
    let g = Group::new(Some(t("Parametric equalizer"))).with_footer(t("NaviCtrl's own filters inside the player, so they work the same on every phone and on any output. Up to 10 bands. Can be used together with the phone's equalizer above."));
    let r = refill.clone();
    g.add(&widgets::switch_row(t("Use the parametric equalizer"), Some(t("Your own bands, each with its own frequency, gain and width")), Some("preferences-other-symbolic"), s.peq_enabled, move |v| {
        prefs::update(|p| p.peq_enabled = v);
        r();
    }));
    let bands = s.peq();
    let shared = Rc::new(RefCell::new((bands.clone(), s.peq_preamp)));
    let area = curve(shared.clone());
    g.add(&gtk::ListBoxRow::builder().activatable(false).child(&area).build());
    // Preamp.
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.set_margin_start(16);
    col.set_margin_end(16);
    col.set_margin_top(10);
    col.set_margin_bottom(10);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    top.append(&gtk::Label::builder().label(t("Preamp")).xalign(0.0).hexpand(true).build());
    let val = gtk::Label::builder().label(db_label(s.peq_preamp as f64)).css_classes(["mono", "dim-label"]).build();
    top.append(&val);
    col.append(&top);
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, PEQ_MIN_PREAMP_TENTHS as f64, 0.0, 5.0);
    scale.set_value(s.peq_preamp as f64);
    col.append(&scale);
    let warn = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["error-text", "caption"]).build();
    let show_warn = {
        let (warn, shared) = (warn.clone(), shared.clone());
        move || {
            let (b, pre) = shared.borrow().clone();
            let peak = dsp::peak_db(&b, pre);
            warn.set_visible(peak > 0.05);
            warn.set_label(&f("The curve goes {a0} dB above 0. Loud passages can distort: lower the preamp by that much.", &[("a0", &fmt::decimal(&format!("{peak:.1}")))]));
        }
    };
    show_warn();
    col.append(&warn);
    let generation_now = Rc::new(Cell::new(0u32));
    {
        let (shared, area, show_warn, generation_now) = (shared.clone(), area.clone(), show_warn.clone(), generation_now.clone());
        let whole = |v: f64| ((v / 5.0).round() as i32) * 5;
        scale.connect_value_changed(move |sc| val.set_label(&db_label(whole(sc.value()) as f64)));
        crate::ui::slider::sends(&scale, move |v| {
            let v = whole(v);
            shared.borrow_mut().1 = v;
            area.queue_draw();
            if let Some(d) = area.first_child() {
                d.queue_draw();
            }
            show_warn();
            let mut now = prefs::load();
            now.peq_preamp = v;
            dsp::preview(&now);
            debounced_save(&generation_now, move |p| p.peq_preamp = v);
        });
    }
    g.add(&gtk::ListBoxRow::builder().activatable(false).child(&col).build());
    for (i, b) in bands.iter().enumerate() {
        let (w, r) = (win.clone(), refill.clone());
        g.add(&widgets::nav_row(&format!("{}  ·  {}", b.kind.label(), hz_label(b.hz)), Some(&f("{a0} dB  ·  Q {a1}", &[("a0", &fmt::decimal(&format!("{:+.1}", b.gain_tenths as f64 / 10.0))), ("a1", &fmt::decimal(&format!("{:.2}", b.q_hundredths as f64 / 100.0)))])), None, move || band_editor(&w, i, r.clone())));
    }
    if bands.len() < PEQ_MAX_BANDS {
        let (w, r) = (win.clone(), refill.clone());
        g.add(&widgets::button_row(t("Add a band"), None, Some("list-add-symbolic"), move || {
            let n = prefs::update(|p| {
                let mut b = p.peq();
                b.push(PeqBand::default());
                p.peq_bands = PeqBand::encode(&b);
            })
            .peq()
            .len();
            r();
            band_editor(&w, n - 1, r.clone());
        }));
    }
    g
}

/// One band: its shape, frequency, gain and width, or remove it.
fn band_editor(win: &Window, index: usize, refill: Rc<dyn Fn()>) {
    let Some(band) = prefs::load().peq().get(index).copied() else { return };
    let current = Rc::new(Cell::new(band));
    let d = adw::Dialog::builder().title(f("Band {a0}", &[("a0", &(index + 1))])).content_width(440).build();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    col.set_margin_start(24);
    col.set_margin_end(24);
    col.set_margin_bottom(18);
    let generation_now = Rc::new(Cell::new(0u32));
    let save: Rc<dyn Fn(PeqBand)> = {
        let generation_now = generation_now.clone();
        Rc::new(move |b: PeqBand| {
            let mut now = prefs::load();
            let mut list = now.peq();
            if let Some(x) = list.get_mut(index) {
                *x = b.clean();
            }
            now.peq_bands = PeqBand::encode(&list);
            dsp::preview(&now);
            let text = now.peq_bands.clone();
            debounced_save(&generation_now, move |p| p.peq_bands = text);
        })
    };
    let kinds = widgets::chips(PeqType::ALL.iter().map(|k| (*k, k.label().to_string())).collect(), Some(band.kind), {
        let (cur, save) = (current.clone(), save.clone());
        move |k| {
            let mut b = cur.get();
            b.kind = k;
            cur.set(b);
            save(b);
        }
    });
    col.append(&kinds);
    // (`band_at`: the band with the slider at that place, and how it is called.)
    let slider = |label: &str, value: String, pos: f64, band_at: Rc<dyn Fn(f64) -> (PeqBand, String)>| {
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        top.append(&gtk::Label::builder().label(label).xalign(0.0).hexpand(true).build());
        let v = gtk::Label::builder().label(value).css_classes(["mono", "dim-label"]).build();
        top.append(&v);
        let sc = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.001);
        sc.set_value(pos);
        let (cur, save, at) = (current.clone(), save.clone(), band_at.clone());
        sc.connect_value_changed(move |s| v.set_label(&at(s.value()).1));
        crate::ui::slider::sends(&sc, move |pos| {
            let b = band_at(pos).0;
            cur.set(b);
            save(b);
        });
        let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
        b.append(&top);
        b.append(&sc);
        b
    };
    let max = PEQ_MAX_GAIN_TENTHS as f64;
    col.append(&slider(t("Frequency"), hz_label(band.hz), hz_to_pos(band.hz), {
        let cur = current.clone();
        Rc::new(move |pos| {
            let mut b = cur.get();
            b.hz = pos_to_hz(pos);
            (b, hz_label(b.hz))
        })
    }));
    col.append(&slider(t("Gain"), db_label(band.gain_tenths as f64), (band.gain_tenths as f64 + max) / (2.0 * max), {
        let cur = current.clone();
        Rc::new(move |pos| {
            let mut b = cur.get();
            b.gain_tenths = (((pos * 2.0 * max - max) / 5.0).round() as i32) * 5;
            (b, db_label(b.gain_tenths as f64))
        })
    }));
    col.append(&slider(t("Width"), fmt::decimal(&format!("Q {:.2}", band.q_hundredths as f64 / 100.0)), q_to_pos(band.q_hundredths), {
        let cur = current.clone();
        Rc::new(move |pos| {
            let mut b = cur.get();
            b.q_hundredths = pos_to_q(pos);
            (b, fmt::decimal(&format!("Q {:.2}", b.q_hundredths as f64 / 100.0)))
        })
    }));
    col.append(&gtk::Label::builder().label(t("A higher Q is narrower. For a shelf, Q sets how steep the step is (0.71 is the usual).")).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    let remove = gtk::Button::builder().label(t("Remove this band")).css_classes(["flat", "error-text"]).halign(gtk::Align::Start).build();
    let (d2, r2) = (d.clone(), refill.clone());
    remove.connect_clicked(move |_| {
        prefs::update(|p| {
            let mut b = p.peq();
            if index < b.len() {
                b.remove(index);
            }
            p.peq_bands = PeqBand::encode(&b);
        });
        d2.close();
        r2();
    });
    col.append(&remove);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&widgets::sheet_bar(&f("Band {a0}", &[("a0", &(index + 1))])));
    tv.set_content(Some(&widgets::sheet_scroll(&col)));
    d.set_child(Some(&tv));
    let (r3, g3) = (refill.clone(), generation_now.clone());
    d.connect_closed(move |_| {
        // Whatever is still waiting to be saved, now.
        let _ = g3;
        let r = r3.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || r());
    });
    d.present(Some(win.widget()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_scales() {
        assert_eq!(pos_to_hz(hz_to_pos(1000)), 1000);
        assert_eq!(pos_to_hz(0.0), 20);
        assert_eq!(pos_to_q(q_to_pos(100)), 100);
        assert_eq!(hz_label(14_000), "14 kHz");
        assert_eq!(hz_label(1500), "1.5 kHz");
    }
}
