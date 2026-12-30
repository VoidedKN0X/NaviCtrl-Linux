// SPDX-License-Identifier: GPL-3.0-only
//! The You page behind your profile picture (YouScreen.kt): who you're signed in as, Downloads,
//! your server (share links, scan for new music), Settings, servers and accounts, sign out and
//! About. Also the Downloads, Servers and accounts and Share links pages (SettingsScreens.kt,
//! SharesScreen.kt), and "Can't open your saved data" (AppRoot.kt UnreadableData).

use std::rc::Rc;

use adw::prelude::*;

use crate::api::models::Share;
use crate::data::{accounts, downloads, prefs};
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::list::{Row, RowList, bottom_space};
use crate::ui::rows::{self, Action, SongCtx};
use crate::ui::window::Window;
use crate::ui::{fmt, widgets};

const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const REPO_URL: &str = "https://github.com/VoidedKN0X/NaviCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/NaviCtrl-Linux/issues";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

fn initials_square(name: &str) -> gtk::Widget {
    let b = gtk::Box::builder().css_classes(["you-avatar"]).valign(gtk::Align::Center).build();
    b.set_size_request(68, 68);
    // A 68 px square: the centred label must not make it take the row's spare width.
    b.set_hexpand(false);
    b.set_halign(gtk::Align::Start);
    b.append(&gtk::Label::builder().label(fmt::initials(name)).css_classes(["title-2"]).hexpand(true).build());
    b.upcast()
}

pub fn open(win: &Window) {
    let Some(session) = accounts::active() else { return };
    let acc = session.account.clone();
    let c = session.client.clone();
    let body = widgets::column();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    head.set_margin_start(18);
    head.set_margin_end(18);
    head.set_margin_top(12);
    head.set_margin_bottom(4);
    head.append(&initials_square(&acc.username));
    let tx = gtk::Box::new(gtk::Orientation::Vertical, 4);
    tx.set_valign(gtk::Align::Center);
    tx.set_hexpand(true);
    tx.append(&gtk::Label::builder().label(&acc.username).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-3"]).build());
    tx.append(&gtk::Label::builder().label(acc.display_url()).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label", "caption"]).build());
    let sub = [Some(acc.server_name()), acc.server_version.as_deref().map(|v| f("Navidrome {a0}", &[("a0", &v.split(' ').next().unwrap_or(v))]))].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    if !sub.is_empty() {
        tx.append(&gtk::Label::builder().label(sub).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label", "caption"]).build());
    }
    head.append(&tx);
    body.append(&head);

    let g = widgets::Group::new(None);
    let w = win.clone();
    let dl_row = widgets::nav_row(t("Downloads"), None, Some("folder-download-symbolic"), move || open_downloads(&w));
    let fill_dl = {
        let r = dl_row.clone();
        move || {
            let ready = downloads::for_active().iter().filter(|e| e.status == downloads::Status::Done).count() as i64;
            let text = if downloads::unreadable() {
                t("Can't be opened: tap to see why").to_string()
            } else if ready == 0 {
                t("Keep music on this phone for offline listening").to_string()
            } else {
                p("{n} song, {a1}", "{n} songs, {a1}", ready, &[("a1", &fmt::bytes(downloads::used_bytes()))])
            };
            r.set_subtitle(&gtk::glib::markup_escape_text(&text));
        }
    };
    fill_dl();
    downloads::watch(&dl_row, fill_dl);
    g.add(&dl_row);
    body.append(&g.root);

    let server = widgets::Group::new(Some(t("Server")));
    let addr_row = widgets::row(&acc.display_url(), if acc.is_encrypted() { None } else { Some(t("Not encrypted (HTTP)")) }, Some("network-server-symbolic"));
    server.add(&addr_row);
    if !acc.is_local() {
        let w = win.clone();
        server.add(&widgets::nav_row(t("Share links"), Some(t("Public links you made to albums, playlists and songs")), Some("send-to-symbolic"), move || open_shares(&w)));
    }
    let scan_row = widgets::button_row(t("Scan for new music"), Some(t("Picks up files added since the last scan")), Some("view-refresh-symbolic"), || {});
    let spinner = adw::Spinner::builder().visible(false).build();
    scan_row.add_suffix(&spinner);
    scan_row.set_visible(acc.is_admin);
    server.add(&scan_row);
    body.append(&server.root);
    // The scan status, and the admin flag in case your role changed on the server.
    let refresh_status: Rc<dyn Fn()> = {
        let (c, server, addr_row, scan_row, spinner, enc) = (c.clone(), server.clone(), addr_row.clone(), scan_row.clone(), spinner.clone(), acc.is_encrypted());
        Rc::new(move || {
            let c = c.clone();
            let (server, addr_row, scan_row, spinner) = (server.clone(), addr_row.clone(), scan_row.clone(), spinner.clone());
            rt::spawn_local(async move {
                let (status, user) = rt::run(async move { (c.scan_status().await, c.user().await) }).await;
                if let Ok(u) = user {
                    accounts::update_admin_flag(u.admin_role);
                    scan_row.set_visible(u.admin_role);
                }
                if let Ok(s) = status {
                    let mut parts = vec![];
                    if !enc {
                        parts.push(t("Not encrypted (HTTP)").to_string());
                    }
                    parts.push(p("{a0} file in the library", "{a0} files in the library", s.count, &[("a0", &fmt::count(s.count))]));
                    addr_row.set_subtitle(&gtk::glib::markup_escape_text(&parts.join("  ·  ")));
                    spinner.set_visible(s.scanning);
                    server.set_footer(fmt::date(s.last_scan.as_deref()).map(|d| f("Last scanned {a0}", &[("a0", &d)])).as_deref());
                    if s.scanning {
                        scan_row.set_subtitle(t("Scanning…"));
                    }
                }
            });
        })
    };
    refresh_status();
    {
        let (w, c, r, spinner) = (win.clone(), c.clone(), refresh_status.clone(), spinner.clone());
        scan_row.connect_activated(move |row| {
            spinner.set_visible(true);
            row.set_subtitle(t("Scanning…"));
            let (c, r, w2, row) = (c.clone(), r.clone(), w.clone(), row.clone());
            rt::spawn_local(async move {
                let res = rt::run(async move { c.start_scan().await }).await;
                match res {
                    Ok(_) => w2.toast(t("Scan started")),
                    Err(e) => w2.toast(&crate::ui::util::humanize(&e)),
                }
                row.set_subtitle(t("Picks up files added since the last scan"));
                r();
            });
        });
    }

    let g = widgets::Group::new(None);
    let w = win.clone();
    g.add(&widgets::nav_row(t("Settings"), None, Some("emblem-system-symbolic"), move || crate::ui::settings::open(&w)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Servers and accounts"), None, Some("system-switch-user-symbolic"), move || accounts_page(&w)));
    let (w, a2) = (win.clone(), acc.clone());
    let out = widgets::button_row(t("Sign out"), None, Some("system-log-out-symbolic"), move || sign_out(&w, &a2));
    out.add_css_class("destructive-row");
    g.add(&out);
    body.append(&g.root);

    let about = widgets::Group::new(Some(t("About")));
    let w = win.clone();
    about.add(&widgets::nav_row(t("Report a bug"), Some(t("Found a problem or have an idea? Open an issue on GitHub")), Some("dialog-warning-symbolic"), move || widgets::open_url(&w, ISSUES_URL)));
    let w = win.clone();
    about.add(&widgets::nav_row(t("Source code"), Some(t("github.com/VoidedKN0X/NaviCtrl-Linux")), Some("text-x-generic-symbolic"), move || widgets::open_url(&w, REPO_URL)));
    let w = win.clone();
    about.add(&widgets::nav_row(t("Licence"), Some(t("GNU General Public License v3.0")), Some("x-office-document-symbolic"), move || widgets::open_url(&w, LICENCE_URL)));
    body.append(&about.root);
    let w = win.clone();
    let support = widgets::cta(t("Support NaviCtrl"), Some("emote-love-symbolic"), move |_| widgets::open_url(&w, SPONSOR_URL));
    support.set_margin_start(18);
    support.set_margin_end(18);
    support.set_margin_top(18);
    body.append(&support);
    body.append(&gtk::Label::builder().label(t("NaviCtrl is free and open source. Sponsor development on GitHub")).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).css_classes(["dim-label", "caption"]).margin_start(18).margin_end(18).margin_top(8).build());
    body.append(&gtk::Label::builder().label(t("GOOGLE-FREE · TELEMETRY-FREE · ARM64")).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).css_classes(["lock-brand"]).margin_top(20).build());
    body.append(&gtk::Label::builder().label(f("NaviCtrl {a0} · VKNXWorks", &[("a0", &crate::api::VERSION)]).to_uppercase()).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).css_classes(["mono", "dim-label", "caption"]).margin_top(6).margin_bottom(16).build());
    let (page, _) = widgets::page(t("You"), &widgets::scroll(&body));
    win.push(&page);
}

fn sign_out(win: &Window, acc: &accounts::Account) {
    let (w, key) = (win.clone(), acc.key());
    widgets::confirm(win, &f("Sign out of {a0}?", &[("a0", &acc.server_name())]), Some(t("Downloads for this account stay on the phone until you remove them.")), t("Sign out"), true, move || {
        crate::music::reset();
        if !accounts::sign_out(&key) {
            w.toast(t("Still signed in: this couldn't be saved. Is this phone's storage full?"));
            return;
        }
        w.show_main();
    });
}

/// Servers and accounts: switch, sign out of one, or add another.
pub fn accounts_page(win: &Window) {
    let body = widgets::column();
    let g = widgets::Group::new(None).with_footer(t("Tap an account to switch to it. Playback stops when you switch."));
    let active = accounts::active_key();
    for a in accounts::list() {
        let is_active = Some(a.key()) == active;
        let sub = if a.is_encrypted() { a.display_url() } else { f("{a0}  ·  Not encrypted (HTTP)", &[("a0", &a.server_url)]) };
        let r = widgets::row(&a.username, Some(&sub), None);
        if is_active {
            r.add_suffix(&gtk::Label::builder().label(t("Active").to_uppercase()).css_classes(["ctrl-label", "accent-text"]).build());
            r.add_suffix(&widgets::dot("on"));
        } else {
            r.set_activatable(true);
            let (w, key) = (win.clone(), a.key());
            r.connect_activated(move |_| {
                crate::music::reset();
                accounts::switch_to(&key);
                w.show_main();
            });
        }
        let out = gtk::Button::builder().icon_name("system-log-out-symbolic").tooltip_text(t("Sign out of this account")).css_classes(["flat"]).valign(gtk::Align::Center).build();
        let (w, a2) = (win.clone(), a.clone());
        out.connect_clicked(move |_| {
            let (w2, key, was_active) = (w.clone(), a2.key(), is_active);
            widgets::confirm(&w, &f("Sign out of {a0}?", &[("a0", &a2.server_name())]), Some(t("You can sign in again any time.")), t("Sign out"), true, move || {
                if was_active {
                    crate::music::reset();
                }
                if !accounts::sign_out(&key) {
                    w2.toast(t("Still signed in: this couldn't be saved. Is this phone's storage full?"));
                    return;
                }
                w2.show_main();
            });
        });
        r.add_suffix(&out);
        g.add(&r);
    }
    body.append(&g.root);
    let g2 = widgets::Group::new(None);
    let w = win.clone();
    g2.add(&widgets::nav_row(t("Add a server or account"), None, Some("list-add-symbolic"), move || crate::ui::signin::open_add(&w)));
    body.append(&g2.root);
    let (page, _) = widgets::page(t("Servers and accounts"), &widgets::scroll(&body));
    win.push(&page);
}

// ---------------------------------------------------------------- downloads

pub fn open_downloads(win: &Window) {
    let stack = gtk::Stack::builder().vhomogeneous(false).vexpand(true).build();
    let (page, header) = widgets::page(t("Downloads"), &stack);
    let remove_all = if gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 110_000) {
        // (In large text the word left the title two letters a line.)
        gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(t("Remove all")).css_classes(["square-button"]).valign(gtk::Align::Center).build()
    } else {
        gtk::Button::builder().label(t("Remove all")).css_classes(["flat", "accent-text"]).build()
    };
    header.pack_end(&remove_all);
    let w = win.clone();
    remove_all.connect_clicked(move |_| {
        widgets::confirm(&w, t("Remove all downloads?"), Some(&f("Frees {a0} on this phone.", &[("a0", &fmt::bytes(downloads::used_bytes()))])), t("Remove"), true, downloads::remove_all);
    });
    let fill = {
        let (w, stack, remove_all) = (win.clone(), stack.clone(), remove_all.clone());
        move || {
            let mine = downloads::for_active();
            remove_all.set_visible(!mine.is_empty() && !downloads::unreadable());
            let view: gtk::Widget = if downloads::unreadable() {
                unreadable_view(&w)
            } else if mine.is_empty() {
                widgets::empty("folder-download-symbolic", t("No downloads"), Some(t("Download songs, albums or playlists from their menus to listen without a connection."))).upcast()
            } else {
                downloads_list(&w, mine)
            };
            // The list scrolls where it was when only progress changed.
            let adj = stack.child_by_name("content").and_downcast::<gtk::ScrolledWindow>().map(|s| s.vadjustment().value());
            if let Some(c) = stack.child_by_name("content") {
                stack.remove(&c);
            }
            stack.add_named(&view, Some("content"));
            if let (Some(v), Some(sc)) = (adj, view.downcast_ref::<gtk::ScrolledWindow>()) {
                let sc = sc.clone();
                gtk::glib::idle_add_local_once(move || sc.vadjustment().set_value(v));
            }
        }
    };
    fill();
    downloads::watch(&stack, fill);
    win.push(&page);
}

fn downloads_list(win: &Window, mine: Vec<downloads::Entry>) -> gtk::Widget {
    let done: Vec<_> = mine.iter().filter(|e| e.status == downloads::Status::Done).cloned().collect();
    let pending: Vec<_> = mine.iter().filter(|e| e.status != downloads::Status::Done).cloned().collect();
    let mut rows: Vec<Row> = vec![];
    let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
    head.set_margin_start(18);
    head.set_margin_end(18);
    head.append(&widgets::label(&p("{n} song  ·  {a1}", "{n} songs  ·  {a1}", done.len() as i64, &[("a1", &fmt::bytes(downloads::used_bytes()))])));
    let limit = prefs::load().download_limit_mb as i64;
    if limit > 0 {
        let used = downloads::used_bytes_all();
        head.append(&widgets::label(&f("{a0} of {a1} used", &[("a0", &fmt::bytes(used)), ("a1", &fmt::bytes(limit * 1024 * 1024))])));
        head.append(&widgets::progress(used as f64 / (limit * 1024 * 1024) as f64, ""));
    }
    rows.push(Row::Widget(head.upcast()));
    if !pending.is_empty() {
        let l = widgets::label(t("In progress"));
        l.set_margin_start(18);
        l.set_margin_top(20);
        l.set_margin_bottom(8);
        rows.push(Row::Widget(l.upcast()));
        let wifi_only = prefs::load().download_wifi_only;
        for e in pending {
            let r = gtk::Box::new(gtk::Orientation::Horizontal, 14);
            r.add_css_class("download-row");
            // (Not expanding: what is in it does, and that made the badge a third of the row.)
            let badge = gtk::Box::builder().css_classes(["download-badge"]).hexpand(false).valign(gtk::Align::Center).build();
            badge.set_size_request(40, 40);
            match e.status {
                downloads::Status::Failed => badge.append(&gtk::Image::builder().icon_name("dialog-error-symbolic").css_classes(["error-text"]).hexpand(true).tooltip_text(t("Failed")).build()),
                downloads::Status::Running => badge.append(&gtk::Label::builder().label(format!("{}%", (e.progress * 100.0) as i64)).css_classes(["mono", "caption", "accent-text"]).hexpand(true).build()),
                _ => badge.append(&adw::Spinner::builder().hexpand(true).build()),
            }
            r.append(&badge);
            let tx = gtk::Box::new(gtk::Orientation::Vertical, 4);
            tx.set_hexpand(true);
            tx.set_valign(gtk::Align::Center);
            tx.append(&gtk::Label::builder().label(&e.song.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).build());
            let status = match e.status {
                downloads::Status::Failed => e.error.clone().unwrap_or_else(|| t("Failed").into()),
                downloads::Status::Running => format!("{}%", (e.progress * 100.0) as i64),
                _ => if wifi_only { t("Waiting for Wi-Fi").into() } else { t("Waiting").into() },
            };
            tx.append(&gtk::Label::builder().label(status).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(4).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "caption", if e.status == downloads::Status::Failed { "error-text" } else { "dim-label" }]).build());
            if e.status == downloads::Status::Running {
                tx.append(&widgets::progress(e.progress, "accent"));
            }
            r.append(&tx);
            if e.status == downloads::Status::Failed {
                let id = e.song.id.clone();
                let b = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t("Retry")).css_classes(["flat"]).valign(gtk::Align::Center).build();
                b.connect_clicked(move |_| downloads::retry(&id));
                r.append(&b);
            }
            let id = e.song.id.clone();
            let b = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(t("Cancel")).css_classes(["flat"]).valign(gtk::Align::Center).build();
            b.connect_clicked(move |_| downloads::remove(&[id.clone()]));
            r.append(&b);
            rows.push(Row::Widget(r.upcast()));
        }
    }
    let songs: Vec<_> = done.into_iter().map(|e| e.song).collect();
    if !songs.is_empty() {
        let l = widgets::label(t("On this phone"));
        l.set_margin_start(18);
        l.set_margin_top(20);
        l.set_margin_bottom(4);
        rows.push(Row::Widget(l.upcast()));
        let (a, b) = (songs.clone(), songs.clone());
        rows.push(Row::Widget(rows::play_shuffle(move || crate::music::play(a.clone(), 0), move || crate::music::shuffle(b.clone())).upcast()));
        rows.extend((0..songs.len()).map(Row::Song));
    }
    rows.push(Row::Widget(bottom_space(90)));
    let s2 = songs.clone();
    let ctx = SongCtx { on_play: Rc::new(move |i| crate::music::play(s2.clone(), i)), ..Default::default() };
    RowList::new(win, rows, songs.into_iter().map(Some).collect(), ctx, None).scroller.clone().upcast()
}

/// "Can't open your saved data": nothing was deleted; try again, or start empty (keeping it aside).
/// While the keyring only doesn't answer nothing is known about it: then there is no "Start empty".
pub fn unreadable_view(win: &Window) -> gtk::Widget {
    let silent = downloads::silent() || crate::api::local::silent();
    let w = win.clone();
    let s = widgets::empty_with_button(
        "system-lock-screen-symbolic",
        if silent { t("Waiting for the keyring") } else { t("Can't open your saved data") },
        Some(if silent {
            t("This phone's keyring isn't answering, and it keeps the key to the list of your downloads, and the favourites and playlists of music on this phone. Nothing is lost: NaviCtrl goes on by itself when the keyring answers.")
        } else {
            t("The list of your downloads, and the favourites and playlists of music on this phone, are stored encrypted on this phone, and the key that opens them is missing from the phone's secure storage or no longer matches. Nothing has been deleted or changed. Try again first; restarting the phone can help too.")
        }),
        t("Try again"),
        move || {
            let w2 = w.clone();
            rt::spawn_local(async move {
                rt::run(async {
                    tokio::task::spawn_blocking(crate::api::local::reload_state).await.ok();
                    downloads::retry_unreadable().await;
                })
                .await;
                w2.show_main();
            });
        },
    );
    if silent {
        return s.upcast();
    }
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&s);
    let empty = gtk::Button::builder().label(t("Start empty")).css_classes(["flat", "dim-label"]).halign(gtk::Align::Center).margin_bottom(16).build();
    let w = win.clone();
    empty.connect_clicked(move |_| {
        let w2 = w.clone();
        widgets::confirm(&w, t("Start empty?"), Some(t("Only do this if trying again doesn't help. What can't be opened is kept aside on this phone, not deleted, but NaviCtrl won't show it: the download list starts empty, and music on this phone starts without its favourites, ratings, play counts and playlists. Downloaded songs stay on the phone without being listed: download a song again to get it back in the list, or delete NaviCtrl's music folder (~/.local/share/navictrl/music) to free the space. Nothing changes on your server.")), t("Start empty"), true, move || {
            let w3 = w2.clone();
            rt::spawn_local(async move {
                rt::run(async {
                    tokio::task::spawn_blocking(crate::api::local::set_state_aside).await.ok();
                    downloads::start_empty().await;
                })
                .await;
                w3.show_main();
            });
        });
    });
    col.append(&empty);
    col.upcast()
}

// ---------------------------------------------------------------- share links

pub fn open_shares(win: &Window) {
    let Ok(c) = accounts::require() else { return };
    let w = win.clone();
    let loader = widgets::Loader::new(
        move || {
            let c = c.clone();
            async move { c.shares().await }
        },
        move |list: Vec<Share>| shares_list(&w, list),
    );
    let (page, _) = widgets::page(t("Share links"), &loader.stack);
    page.set_tag(Some("shares"));
    unsafe { page.set_data("loader", loader.clone()) };
    win.push(&page);
}

fn shares_list(win: &Window, list: Vec<Share>) -> gtk::Widget {
    if list.is_empty() {
        return widgets::empty("send-to-symbolic", t("No share links"), Some(t("Pick Share a link in the menu of a song, album or playlist. Anyone with the link can listen in a browser, without an account."))).upcast();
    }
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    for sh in list {
        let b = gtk::Button::builder().css_classes(["list-button"]).build();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
        col.append(&gtk::Label::builder().label(sh.title()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).build());
        col.append(&gtk::Label::builder().label(&sh.url).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label", "caption"]).build());
        let exp = fmt::iso_to_epoch_ms(sh.expires.as_deref());
        let expired = exp.is_some_and(|e| e < now);
        let expiry = match exp {
            None => t("No end date").to_string(),
            Some(_) if expired => f("Ended {a0}", &[("a0", &fmt::date(sh.expires.as_deref()).unwrap_or_default())]),
            Some(_) => f("Until {a0}", &[("a0", &fmt::date(sh.expires.as_deref()).unwrap_or_default())]),
        };
        let visits = p("{n} visit", "{n} visits", sh.visit_count, &[]);
        col.append(&gtk::Label::builder().label(format!("{expiry}  ·  {visits}")).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "caption", if expired { "error-text" } else { "dim-label" }]).build());
        b.set_child(Some(&col));
        let w = win.clone();
        b.connect_clicked(move |_| share_sheet(&w, &sh));
        body.append(&b);
    }
    widgets::scroll(&body).upcast()
}

fn share_sheet(win: &Window, sh: &Share) {
    let (w, url) = (win.clone(), sh.url.clone());
    let mut a = vec![
        Action::new("send-to-symbolic", t("Share again"), { let (w, u) = (w.clone(), url.clone()); move || rows::send_link(&w, &u) }),
        Action::new("edit-copy-symbolic", t("Copy link"), { let (w, u) = (w.clone(), url.clone()); move || rows::send_link(&w, &u) }),
    ];
    let (w2, id, title) = (win.clone(), sh.id.clone(), sh.title());
    a.push(Action::new("user-trash-symbolic", t("Delete link"), move || {
        let (w3, id) = (w2.clone(), id.clone());
        widgets::confirm(&w2, t("Delete this link?"), Some(&f("The link to {a0} stops working for everyone who has it. This can't be undone. Your music stays where it is.", &[("a0", &title)])), t("Delete"), true, move || {
            let Ok(c) = accounts::require() else { return };
            let (id, w4) = (id.clone(), w3.clone());
            widgets::act(&w3, async move { c.delete_share(&id).await }, t("Link deleted"), move || {
                if let Some(p) = w4.nav().visible_page().filter(|p| p.tag().as_deref() == Some("shares")) {
                    if let Some(l) = unsafe { p.data::<Rc<widgets::Loader<Vec<Share>>>>("loader") } {
                        unsafe { l.as_ref() }.reload();
                    }
                }
            });
        });
    }));
    rows::sheet(win, None, "send-to-symbolic", &sh.title(), "", a);
}
