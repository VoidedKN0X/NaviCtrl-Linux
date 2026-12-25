// SPDX-License-Identifier: GPL-3.0-only
//! NaviCtrl for Linux phones: a full music player for your Navidrome server, on GTK4/libadwaita.

/// A test or debug hook from the environment (`NAVICTRL_PAGE`, …): only in builds with the
/// `testhooks` feature; release builds neither read nor contain them.
#[macro_export]
macro_rules! hook {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        let v = std::env::var($name);
        #[cfg(not(feature = "testhooks"))]
        let v: Result<String, std::env::VarError> = Err(std::env::VarError::NotPresent);
        v
    }};
}

mod api;
mod nethost;
mod data;
mod i18n;
mod intact;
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

/// NAVICTRL_TEST=1: a separate instance for testing (its own app ID and keyring items; point
/// XDG_CONFIG_HOME, XDG_DATA_HOME and XDG_CACHE_HOME at a temporary folder too). It never
/// touches the NaviCtrl you use or its accounts.
pub fn test_mode() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| hook!("NAVICTRL_TEST").is_ok())
}

/// The application ID (also the keyring items' "application" attribute).
pub fn app_id() -> &'static str {
    #[cfg(feature = "testhooks")]
    if test_mode() {
        return "com.vknxworks.NaviCtrl.Test";
    }
    APP_ID
}

/// The command that starts NaviCtrl at login: the installed ~/.local/bin/navictrl when it's there
/// (never "/path (deleted)", which /proc/self/exe gives while an update replaces the binary).
pub fn exe_path() -> String {
    let installed = gtk::glib::home_dir().join(".local/bin/navictrl");
    if installed.is_file() && !test_mode() {
        return installed.display().to_string();
    }
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "navictrl".into());
    exe.strip_suffix(" (deleted)").unwrap_or(&exe).to_string()
}

/// A light tick through feedbackd, like Android's haptic feedback (tab changes, switches).
pub fn haptic(event: &str) {
    let event = event.to_string();
    gio::bus_get(gio::BusType::Session, gio::Cancellable::NONE, move |bus| {
        let Ok(bus) = bus else { return };
        let hints = gtk::glib::VariantDict::new(None).end();
        bus.call(Some("org.sigxcpu.Feedback"), "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback", "TriggerFeedback", Some(&(app_id(), event.as_str(), hints, -1i32).to_variant()), None, gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE, |_| {});
    });
}

pub fn set_foreground(on: bool) {
    FOREGROUND.store(on, Ordering::SeqCst);
}

pub fn is_foreground() -> bool {
    FOREGROUND.load(Ordering::SeqCst)
}

/// Music or downloads keep NaviCtrl running with the window closed (Android's media service and
/// WorkManager), unless "Run in the background" is off.
pub fn background_busy() -> bool {
    data::prefs::load().background && (music::is_running() || data::downloads::busy())
}

/// How long a keyring (Secret Service) call may take before giving up, instead of hanging the
/// window when the keyring is locked and its prompt never shows.
pub const KEYRING_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// The keyring, opened and unlocked, or None after [KEYRING_WAIT].
pub async fn keyring_open() -> Option<oo7::Keyring> {
    let kr = tokio::time::timeout(KEYRING_WAIT, oo7::Keyring::new()).await.ok()?.ok()?;
    let _ = tokio::time::timeout(KEYRING_WAIT, kr.unlock()).await;
    Some(kr)
}

/// The app's own folders are private to you (0700), whatever the files in them were made with:
/// other accounts on the phone, and anything that copies folders by their mode, stay out.
fn private_folders() {
    use gtk::glib;
    use std::os::unix::fs::PermissionsExt;
    for d in [glib::user_config_dir(), glib::user_data_dir(), glib::user_cache_dir()] {
        let d = d.join("navictrl");
        if d.is_dir() {
            let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
        }
    }
}

fn main() -> gtk::glib::ExitCode {
    private_folders();
    tracing_subscriber::fmt()
        // Quiet by default: warnings and errors only (RUST_LOG=navictrl=debug for more).
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();
    data::guard::harden_process();
    let _ = rt::rt();
    // How the lock's file is, before anything is written.
    data::lock::init();
    // "Forgot PIN?": what it started is finished before anything shows.
    data::reset::finish();
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    gio::resources_register_include!("navictrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        let p = data::prefs::load();
        // For checking screens on a device: NAVICTRL_THEME=light|dark|black overrides the setting.
        let theme = hook!("NAVICTRL_THEME").unwrap_or(p.theme.to_lowercase());
        // Icons ship inside the binary, so the phone's icon theme needn't have them.
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display).add_resource_path("/com/vknxworks/NaviCtrl/icons");
        }
        #[cfg(feature = "testhooks")]
        ui::soak::font("NAVICTRL_TEST_FONT");
        theme::init("/com/vknxworks/NaviCtrl", &theme, p.dynamic_color, p.reduce_transparency);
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
