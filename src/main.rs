// SPDX-License-Identifier: GPL-3.0-only
//! NaviCtrl for Linux phones: a full music player for your Navidrome server, on GTK4/libadwaita.

mod api;
mod data;
mod i18n;
mod music;
mod rt;
mod theme;
mod ui;

use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::gio;

/// Started with --background (at login, to pick up unfinished downloads): no window.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

/// NaviCtrl is on screen (or its window is open).
static FOREGROUND: AtomicBool = AtomicBool::new(false);

pub const APP_ID: &str = "com.vknxworks.NaviCtrl";

pub fn set_foreground(on: bool) {
    FOREGROUND.store(on, Ordering::SeqCst);
}

pub fn is_foreground() -> bool {
    FOREGROUND.load(Ordering::SeqCst)
}

/// Music or downloads keep NaviCtrl running with the window closed (Android's media service and WorkManager).
pub fn background_busy() -> bool {
    music::is_running() || data::downloads::busy()
}

fn main() -> gtk::glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("NAVICTRL_LOG").unwrap_or_else(|_| "warn,navictrl=info".into()))
        .init();
    let _ = rt::rt();
    let _ = gst::init();
    gio::resources_register_include!("navictrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        let p = data::prefs::load();
        // For checking screens on a device: NAVICTRL_THEME=light|dark|black overrides the setting.
        let theme = std::env::var("NAVICTRL_THEME").unwrap_or(p.theme.to_lowercase());
        theme::init("/com/vknxworks/NaviCtrl", &theme);
        theme::set_options(p.dynamic_color, p.reduce_transparency);
        // The playback cache's size is read at start, as on Android.
        music::cache::init(p.cache_mb);
        music::dsp::apply(&p);
        // Music or downloads keep the sign-in in memory while the app is locked; the download list
        // is read and unfinished downloads continue (also at login, --background).
        data::accounts::set_media_busy(background_busy);
        data::downloads::start();
        let quit = gio::SimpleAction::new("quit", None);
        let a = app.clone();
        quit.connect_activate(move |_, _| a.quit());
        app.add_action(&quit);
        let open = gio::SimpleAction::new("open", Some(gtk::glib::VariantTy::STRING));
        let a = app.clone();
        open.connect_activate(move |_, v| {
            if let Some(target) = v.and_then(|v| v.str().map(str::to_owned)) {
                activate(&a, true);
                if let Some(w) = ui::window::Window::current() {
                    ui::open_target(&w, &target);
                }
            }
        });
        app.add_action(&open);
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().map(|a| a.to_string_lossy().to_string()).collect();
        let background = args.iter().any(|a| a == "--background");
        activate(app, !background && !BACKGROUND.swap(false, Ordering::SeqCst));
        0.into()
    });
    app.connect_activate(|app| activate(app, !BACKGROUND.swap(false, Ordering::SeqCst)));
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--background") {
        args.remove(i);
        BACKGROUND.store(true, Ordering::SeqCst);
    }
    app.run_with_args(&args)
}

fn activate(app: &adw::Application, show: bool) {
    if let Some(w) = ui::window::Window::current() {
        if show {
            w.present();
        }
        return;
    }
    let win = ui::window::Window::new(app);
    // Stay alive while the window is hidden (music, downloads); quits when nothing keeps it.
    std::mem::forget(app.hold());
    win.start();
    if show {
        win.present();
    }
    let a = app.clone();
    gtk::glib::timeout_add_seconds_local(20, move || {
        let visible = ui::window::Window::current().is_some_and(|w| w.widget().is_visible());
        if !visible && !background_busy() {
            a.quit();
            return gtk::glib::ControlFlow::Break;
        }
        gtk::glib::ControlFlow::Continue
    });
}
