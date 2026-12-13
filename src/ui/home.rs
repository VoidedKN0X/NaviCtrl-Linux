// SPDX-License-Identifier: GPL-3.0-only
//! Songs, Favourites, Playlists and Search on the floating tab bar, the mini player above it, and
//! the top bar with your profile picture (AppRoot.kt, CtrlTopBar).

use adw::prelude::*;

use crate::data::accounts;
use crate::i18n::t;
use crate::ui::window::Window;

/// "Alex" → "AL", "Jane Doe" → "JD".
fn initials(name: &str) -> String {
    crate::ui::fmt::initials(name)
}

/// Your initials, top right on every main screen; opens You (downloads, settings, accounts).
pub fn profile_button(win: &Window) -> gtk::Widget {
    let b = gtk::Button::builder().tooltip_text(t("You")).css_classes(["square-button", "profile-button"]).valign(gtk::Align::Center).build();
    let fill = {
        let b = b.clone();
        move || {
            let name = accounts::active().map(|s| s.account.username).unwrap_or_default();
            b.set_child(Some(&gtk::Label::builder().label(initials(&name)).css_classes(["profile-initials"]).build()));
        }
    };
    fill();
    accounts::watch(&b, fill);
    let w = win.clone();
    b.connect_clicked(move |_| crate::ui::you::open(&w));
    b.upcast()
}

/// A tab's header: the NaviCtrl wordmark, the tab's own actions and your profile picture.
pub fn top_bar(win: &Window, actions: Vec<gtk::Widget>) -> adw::HeaderBar {
    let h = adw::HeaderBar::new();
    h.set_show_title(false);
    h.pack_start(&gtk::Label::builder().label("NaviCtrl").css_classes(["ctrl-wordmark"]).build());
    h.pack_end(&profile_button(win));
    for a in actions.into_iter().rev() {
        h.pack_end(&a);
    }
    h
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = adw::ViewStack::new();
    let tabs: [(&str, &str, &str); 4] = [
        ("songs", t("Songs"), "folder-music-symbolic"),
        ("favourites", t("Favourites"), "emote-love-symbolic"),
        ("playlists", t("Playlists"), "view-list-bullet-symbolic"),
        ("search", t("Search"), "system-search-symbolic"),
    ];
    let mut headers = vec![];
    for (name, title, icon) in tabs {
        let (content, actions): (gtk::Widget, Vec<gtk::Widget>) = match name {
            "songs" => crate::ui::songs::tab(win),
            "favourites" => (crate::ui::favourites::tab(win), vec![]),
            "playlists" => crate::ui::playlists::tab(win),
            _ => (crate::ui::search::tab(win), vec![]),
        };
        let h = top_bar(win, actions);
        let tv = adw::ToolbarView::new();
        tv.add_top_bar(&h);
        tv.set_content(Some(&content));
        stack.add_titled_with_icon(&tv, Some(name), title, icon);
        headers.push(h);
    }
    let switcher = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Narrow).build();
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.append(&switcher);
    // The mini player sits just above the tab bar (it moves to the bottom of pushed screens).
    let bottom = gtk::Box::new(gtk::Orientation::Vertical, 8);
    bottom.set_valign(gtk::Align::End);
    let mini_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    mini_slot.add_css_class("mini-slot-home");
    bottom.append(&mini_slot);
    bottom.append(&bar);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    overlay.add_overlay(&bottom);
    // Tablets and foldables: the tabs move to the header, the floating bar goes.
    let wide = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MinWidth, 700.0, adw::LengthUnit::Sp));
    wide.add_setter(&bar, "visible", Some(&false.to_value()));
    for h in &headers {
        let top = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).visible(false).build();
        h.set_title_widget(Some(&top));
        h.set_show_title(true);
        wide.add_setter(&top, "visible", Some(&true.to_value()));
    }
    win.widget().add_breakpoint(wide);
    win.set_tabs(Some(stack.clone()));
    win.set_home_mini_slot(&mini_slot);
    // For checking screens on a device: NAVICTRL_TAB=search, NAVICTRL_PAGE=you|settings|album/<id>|…
    if let Ok(t) = std::env::var("NAVICTRL_TAB") {
        stack.set_visible_child_name(&t);
    }
    if let Ok(p) = std::env::var("NAVICTRL_PAGE") {
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
            for target in p.split(',') {
                crate::ui::open_target(&w, target);
            }
        });
    }
    adw::NavigationPage::builder().title("NaviCtrl").tag("home").child(&overlay).build()
}
