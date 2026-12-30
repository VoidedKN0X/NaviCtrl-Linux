// SPDX-License-Identifier: GPL-3.0-only
//! Internet radio (StationsScreen.kt): the stations on your server's list; tap one to listen.

use adw::prelude::*;

use crate::api::models::{RadioStation, Song};
use crate::data::accounts;
use crate::i18n::t;
use crate::music::{self, radio};
use crate::ui::list::{Row, RowList, under_bars};
use crate::ui::rows::SongCtx;
use crate::ui::widgets;
use crate::ui::window::Window;

pub const ICON: &str = "navi-radio-symbolic";

fn station_row(s: &RadioStation) -> gtk::Widget {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    r.add_css_class("playlist-row");
    let icon = gtk::Image::builder().icon_name(ICON).pixel_size(22).valign(gtk::Align::Center).css_classes(["station-art"]).build();
    icon.set_size_request(48, 48);
    r.append(&icon);
    let tx = gtk::Box::new(gtk::Orientation::Vertical, 2);
    tx.set_valign(gtk::Align::Center);
    tx.set_hexpand(true);
    tx.set_margin_end(18);
    let name = gtk::Label::builder().label(radio::name(s)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["song-title"]).build();
    tx.append(&name);
    let host = radio::host(s);
    let sub = if radio::not_encrypted(s) { format!("{host}  ·  {}", t("not encrypted")) } else { host };
    // (It wraps: cut in the middle, "not encrypted" read as "encrypted" in large text.)
    tx.append(&gtk::Label::builder().label(sub).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label", "caption"]).build());
    r.append(&tx);
    let b = gtk::Button::builder().css_classes(["list-button"]).child(&r).build();
    let s2 = s.clone();
    b.connect_clicked(move |_| music::play_station(s2.clone()));
    // The one playing stands out.
    let id = format!("{}{}", Song::RADIO_PREFIX, s.id);
    let mark = move |now: &music::State| {
        let on = now.current.as_ref().is_some_and(|c| c.id == id);
        if on == name.has_css_class("accent-text") {
            return;
        }
        for w in [name.upcast_ref::<gtk::Widget>(), icon.upcast_ref()] {
            if on { w.add_css_class("accent-text") } else { w.remove_css_class("accent-text") }
        }
        icon.set_icon_name(Some(if on { "audio-volume-high-symbolic" } else { ICON }));
    };
    mark(&music::state());
    music::watch(&b, mark);
    b.upcast()
}

pub fn open(win: &Window) {
    let w = win.clone();
    let loader = widgets::Loader::new(
        || async {
            let c = accounts::require()?;
            c.radio_stations().await
        },
        move |list: Vec<RadioStation>| {
            if list.is_empty() {
                return widgets::empty(ICON, t("No radio stations yet"), Some(t("Stations are added on the server: in Navidrome, an administrator does that under Radios."))).upcast();
            }
            let mut rows: Vec<Row> = list.iter().map(|s| Row::Widget(station_row(s))).collect();
            let note = gtk::Label::builder()
                .label(t("These are the stations on your server's list. Listening goes straight from this phone to the station, which sees your phone's internet address. Your sign-in is never sent."))
                .xalign(0.0)
                .wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar)
                .margin_start(20)
                .margin_end(20)
                .margin_top(16)
                .css_classes(["dim-label", "caption"])
                .build();
            rows.push(Row::Widget(note.upcast()));
            rows.push(Row::Widget(under_bars()));
            RowList::new(&w, rows, vec![], SongCtx::default(), None).scroller.clone().upcast()
        },
    );
    let (page, _) = widgets::page(t("Radio"), &loader.stack);
    win.push(&page);
}
