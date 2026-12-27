// SPDX-License-Identifier: GPL-3.0-only
//! The Ctrl easter egg (EasterEgg.kt, EggKind.Note): a short line of text in a soft accent pill at the
//! top of the screen that pops in, stays 2.2 s and fades out, e.g. when the artwork turns into a record.

use adw::prelude::*;
use gtk::glib;

use crate::ui::window::Window;

/// Shows `text` in a bubble at the top. It never changes anything.
pub fn fire(text: &str) {
    let Some(win) = Window::current() else { return };
    crate::haptic(crate::haptic::FIRM);
    let bubble = gtk::Label::builder().label(text).css_classes(["egg"]).halign(gtk::Align::Center).valign(gtk::Align::Start).margin_top(18).margin_start(24).margin_end(24).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).can_target(false).build();
    win.overlay().add_overlay(&bubble);
    let start = glib::monotonic_time();
    glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
        let s = (glib::monotonic_time() - start) as f64 / 1_000_000.0;
        bubble.set_opacity(if s < 0.15 { s / 0.15 } else if s > 2.2 { (2.7 - s).max(0.0) / 0.5 } else { 1.0 });
        if s > 2.7 {
            if let Some(o) = bubble.parent().and_downcast::<gtk::Overlay>() {
                o.remove_overlay(&bubble);
            }
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}
