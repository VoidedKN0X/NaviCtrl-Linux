// SPDX-License-Identifier: GPL-3.0-only
//! Sign in to a Navidrome server, or use the music on this phone (SignInScreen.kt).

use adw::prelude::*;

use crate::data::accounts;
use crate::i18n::t;
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

/// The sign-in screen; `adding` puts a back button on it (another server or account).
pub fn page(win: &Window, adding: bool) -> adw::NavigationPage {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 14);
    col.set_margin_start(24);
    col.set_margin_end(24);
    col.set_margin_top(16);
    col.set_margin_bottom(24);
    if !adding {
        col.append(&gtk::Label::builder().label("NaviCtrl").xalign(0.0).css_classes(["ctrl-wordmark"]).build());
    }
    col.append(&gtk::Label::builder().label("VKNXWORKS · CTRL").xalign(0.0).css_classes(["lock-brand"]).margin_top(12).build());
    col.append(&gtk::Label::builder().label(if adding { t("Add a server") } else { "NaviCtrl" }).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["display-title"]).build());
    col.append(&gtk::Label::builder().label(t("Sign in to your Navidrome server with the address you'd open in a browser.")).xalign(0.0).wrap(true).css_classes(["dim-label"]).build());
    let busy = adw::Spinner::builder().visible(false).halign(gtk::Align::Center).build();
    let mut retry = None;
    if let Some(why) = accounts::why_signed_out().filter(|_| !adding) {
        col.append(&gtk::Label::builder().label(why).xalign(0.0).wrap(true).css_classes(["error-text"]).build());
        if accounts::can_try_again() {
            let again = gtk::Button::builder().label(t("Try again")).css_classes(["secondary-button"]).build();
            let (w, signing) = (win.clone(), busy.clone());
            again.connect_clicked(move |b| {
                b.set_sensitive(false);
                let (b, w, signing) = (b.clone(), w.clone(), signing.clone());
                rt::spawn_local(async move {
                    if accounts::try_again(true, || b.is_mapped() && !signing.is_visible()).await {
                        w.show_main();
                    }
                    b.set_sensitive(true);
                });
            });
            col.append(&again);
            retry = Some(again);
        }
    }
    let fields = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_top(8).build();
    let address = adw::EntryRow::builder().title(t("Server address")).input_purpose(gtk::InputPurpose::Url).build();
    crate::ui::hint::fits(&address);
    address.set_input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::LOWERCASE);
    let user = adw::EntryRow::builder().title(t("Username")).build();
    crate::ui::hint::fits(&user);
    user.set_input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::LOWERCASE);
    let pass = adw::PasswordEntryRow::builder().title(t("Password")).build();
    crate::ui::hint::fits(&pass);
    fields.append(&address);
    fields.append(&user);
    fields.append(&pass);
    // It goes on by itself when the keyring answers, unless you are filling in the page.
    if let Some(again) = retry {
        let (again, busy, w) = (again.downgrade(), busy.downgrade(), win.clone());
        let typed = [address.upcast_ref::<gtk::Editable>().downgrade(), user.upcast_ref::<gtk::Editable>().downgrade(), pass.upcast_ref::<gtk::Editable>().downgrade()];
        rt::spawn_local(async move {
            let mut pause = 3;
            loop {
                gtk::glib::timeout_future_seconds(pause).await;
                if again.upgrade().is_none() {
                    return;
                }
                let still = || {
                    again.upgrade().is_some_and(|b| b.is_mapped()) && busy.upgrade().is_some_and(|b| !b.is_visible()) && typed.iter().all(|e| e.upgrade().is_some_and(|e| e.text().is_empty()))
                };
                if accounts::try_again(false, still).await {
                    w.show_main();
                    return;
                }
                pause = (pause * 2).min(30);
            }
        });
    }
    col.append(&fields);
    let hint = gtk::Label::builder().label("music.example.com").xalign(0.0).css_classes(["mono", "dim-label", "caption"]).margin_start(12).build();
    col.append(&hint);
    let warn = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    warn.add_css_class("ctrl-card");
    warn.append(&gtk::Image::builder().icon_name("security-low-symbolic").css_classes(["error-text"]).build());
    warn.append(&gtk::Label::builder().label(t("Not encrypted (HTTP). Your password and music are sent in the clear. Fine on your home network, risky anywhere else.")).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).hexpand(true).css_classes(["caption", "dim-label"]).build());
    warn.set_visible(false);
    col.append(&warn);
    let error = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["error-text"]).visible(false).build();
    col.append(&error);
    busy.set_size_request(28, 28);
    col.append(&busy);
    let go = widgets::cta(t("Sign in"), None, |_| {});
    go.set_sensitive(false);
    col.append(&go);
    col.append(&gtk::Label::builder().label(t("Your password is stored encrypted on this phone and is only sent to your server.")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["dim-label", "caption"]).build());
    let no = widgets::label(t("NO SERVER?"));
    no.set_margin_top(8);
    col.append(&no);
    let local = gtk::Button::builder().css_classes(["secondary-button"]).build();
    // (A label that may take two lines: in German at large text one line is wider than the screen.)
    let inner = gtk::Box::builder().spacing(8).halign(gtk::Align::Center).build();
    inner.append(&gtk::Image::from_icon_name("phone-symbolic"));
    inner.append(&gtk::Label::builder().label(t("Use music on this phone")).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).justify(gtk::Justification::Center).build());
    local.set_child(Some(&inner));
    col.append(&local);
    col.append(&gtk::Label::builder().label(t("Plays the songs stored on this phone, with favourites, playlists and search, without a Navidrome server. You can add a server later in Settings.")).xalign(0.0).wrap(true).css_classes(["dim-label", "caption"]).build());

    let check = {
        let (address, user, pass, go, warn) = (address.clone(), user.clone(), pass.clone(), go.clone(), warn.clone());
        move || {
            go.set_sensitive(!address.text().trim().is_empty() && !user.text().trim().is_empty() && !pass.text().is_empty());
            warn.set_visible(address.text().trim().to_lowercase().starts_with("http://"));
        }
    };
    for e in [address.upcast_ref::<gtk::Editable>(), user.upcast_ref(), pass.upcast_ref()] {
        let c = check.clone();
        e.connect_changed(move |_| c());
    }
    // Only the password is missing: the rest stands there already.
    if let Some((url, name)) = accounts::unreadable().filter(|_| !adding) {
        address.set_text(&url);
        user.set_text(&name);
    }
    let attempt: std::rc::Rc<dyn Fn(String)> = {
        let (w, user, pass, error, busy, go, local, address) = (win.clone(), user.clone(), pass.clone(), error.clone(), busy.clone(), go.clone(), local.clone(), address.clone());
        std::rc::Rc::new(move |target: String| {
            error.set_visible(false);
            busy.set_visible(true);
            go.set_visible(false);
            local.set_sensitive(false);
            let (u, p) = (user.text().to_string(), pass.text().to_string());
            let (w, error, busy, go, local, address) = (w.clone(), error.clone(), busy.clone(), go.clone(), local.clone(), address.clone());
            rt::spawn_local(async move {
                let r = accounts::sign_in(target, u.clone(), p.clone()).await;
                busy.set_visible(false);
                go.set_visible(true);
                local.set_sensitive(true);
                match r {
                    Ok(_) => w.show_main(),
                    Err(e) => {
                        if let Some(fb) = e.downcast_ref::<accounts::HttpFallbackNeeded>() {
                            // HTTPS couldn't be reached: ask before sending the password unencrypted.
                            let http = fb.http_url.clone();
                            let (w2, error2, address2) = (w.clone(), error.clone(), address.clone());
                            let d = adw::AlertDialog::new(Some(t("Use an unencrypted connection?")), Some(t("NaviCtrl couldn't connect to this server over HTTPS. It can try plain HTTP instead, but then your password and music are sent unencrypted and anyone on the network can read them. Only do this on a network you trust.")));
                            d.add_responses(&[("cancel", t("Cancel")), ("http", t("Use HTTP"))]);
                            d.set_response_appearance("http", adw::ResponseAppearance::Destructive);
                            d.set_close_response("cancel");
                            let (busy, go, local) = (busy.clone(), go.clone(), local.clone());
                            d.connect_response(None, move |_, r| {
                                if r == "http" {
                                    address2.set_text(&http);
                                    error2.set_visible(false);
                                    busy.set_visible(true);
                                    go.set_visible(false);
                                    local.set_sensitive(false);
                                    let (w3, error3, busy, go, local, http, u, p) = (w2.clone(), error2.clone(), busy.clone(), go.clone(), local.clone(), http.clone(), u.clone(), p.clone());
                                    rt::spawn_local(async move {
                                        let r = accounts::sign_in(http, u, p).await;
                                        busy.set_visible(false);
                                        go.set_visible(true);
                                        local.set_sensitive(true);
                                        match r {
                                            Ok(_) => w3.show_main(),
                                            Err(e) => {
                                                error3.set_label(&crate::ui::util::humanize(&e));
                                                error3.set_visible(true);
                                            }
                                        }
                                    });
                                } else {
                                    error2.set_label(t("Couldn't connect securely (HTTPS)"));
                                    error2.set_visible(true);
                                }
                            });
                            d.present(Some(w.widget()));
                        } else {
                            error.set_label(&crate::ui::util::humanize(&e));
                            error.set_visible(true);
                        }
                    }
                }
            });
        })
    };
    {
        let (a, addr) = (attempt.clone(), address.clone());
        go.connect_clicked(move |_| a(addr.text().trim().to_string()));
        let (a, address, go2) = (attempt.clone(), address.clone(), go.clone());
        pass.connect_entry_activated(move |_| {
            if go2.is_sensitive() {
                a(address.text().trim().to_string());
            }
        });
    }
    let (w, error) = (win.clone(), error.clone());
    local.connect_clicked(move |_| match accounts::sign_in_local() {
        Ok(_) => w.show_main(),
        Err(e) => {
            error.set_label(&crate::ui::util::humanize(&e));
            error.set_visible(true);
        }
    });
    let clamp = adw::Clamp::builder().maximum_size(460).child(&col).build();
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    let tv = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_title(false);
    tv.add_top_bar(&header);
    tv.set_content(Some(&sc));
    adw::NavigationPage::builder().title(if adding { t("Add a server") } else { "NaviCtrl" }).tag("signin").child(&tv).build()
}

/// "Add a server or account".
pub fn open_add(win: &Window) {
    win.push(&page(win, true));
}
