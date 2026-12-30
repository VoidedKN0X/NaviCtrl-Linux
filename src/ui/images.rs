// SPDX-License-Identifier: GPL-3.0-only
//! Artwork, always through your own server (an artist picture elsewhere comes through the server's
//! own artwork address) or from the files on this phone. Kept in memory and in
//! ~/.cache/navictrl/images (named by a hash, not by title).

use std::cell::RefCell;
use std::collections::HashMap;

use adw::prelude::*;
use gtk::{gdk, glib};
use sha2::Digest;

use crate::rt;

thread_local! {
    static MEMORY: RefCell<HashMap<String, gdk::Texture>> = RefCell::new(HashMap::new());
    static ORDER: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// At most this many pictures, and at most [MEMORY_BYTES] of them decoded, kept in memory.
const MEMORY_MAX: usize = 400;
const MEMORY_BYTES: usize = 64 << 20;

thread_local! {
    static MEMORY_USED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn size_of(t: &gdk::Texture) -> usize {
    t.width().max(0) as usize * t.height().max(0) as usize * 4
}

fn cache_dir() -> std::path::PathBuf {
    glib::user_cache_dir().join("navictrl").join("images")
}

fn cache_file(url: &str) -> std::path::PathBuf {
    // Keyed without the sign-in parameters, which change every session.
    cache_dir().join(hex::encode(sha2::Sha256::digest(crate::api::auth_free_key(url).as_bytes())))
}

/// Whole or not at all: a picture that was cut off (a full phone, or the app ended) would be shown like that for days.
fn keep(file: &std::path::Path, bytes: &[u8]) {
    static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    // (Before the first one: what an app that was ended in the middle left behind.)
    static LEFT: std::sync::Once = std::sync::Once::new();
    LEFT.call_once(|| clear_left(file.parent()));
    let beside = file.with_extension(format!("part{}", NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    if std::fs::write(&beside, bytes).and_then(|()| std::fs::rename(&beside, file)).is_err() {
        let _ = std::fs::remove_file(&beside);
    }
}

fn clear_left(dir: Option<&std::path::Path>) {
    for f in dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        if f.path().extension().and_then(|x| x.to_str()).is_some_and(|x| x.starts_with("part")) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

fn remember(url: &str, tex: &gdk::Texture) {
    if let Some(old) = MEMORY.with(|m| m.borrow_mut().insert(url.to_string(), tex.clone())) {
        MEMORY_USED.with(|u| u.set(u.get().saturating_sub(size_of(&old))));
        ORDER.with(|o| o.borrow_mut().retain(|u| u != url));
    }
    MEMORY_USED.with(|u| u.set(u.get() + size_of(tex)));
    ORDER.with(|o| {
        let mut o = o.borrow_mut();
        o.push(url.to_string());
        // The oldest go first, by count and by decoded size (a long list of big covers).
        while o.len() > 1 && (o.len() > MEMORY_MAX || MEMORY_USED.with(|u| u.get()) > MEMORY_BYTES) {
            let old = o.remove(0);
            if let Some(t) = MEMORY.with(|m| m.borrow_mut().remove(&old)) {
                MEMORY_USED.with(|u| u.set(u.get().saturating_sub(size_of(&t))));
            }
        }
    });
}

async fn fetch(url: String) -> Option<Vec<u8>> {
    if let Some(spec) = url.strip_prefix(crate::api::local::COVER_SCHEME) {
        let spec = spec.to_string();
        return tokio::task::spawn_blocking(move || crate::api::local::cover_bytes(&spec).ok()).await.ok().flatten();
    }
    // A few pictures at a time, so a long list doesn't hold up everything else on a slow connection.
    static SLOTS: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let _slot = SLOTS.get_or_init(|| tokio::sync::Semaphore::new(6)).acquire().await.ok()?;
    let parsed = url::Url::parse(&url).ok()?;
    if !crate::api::cleartext_allowed(&parsed) {
        return None;
    }
    let r = crate::api::http().get(&url).send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    Some(r.bytes().await.ok()?.to_vec())
}

/// The picture at `url` (artwork on your server, or on this phone), from memory, the disk cache or the source.
pub async fn texture(url: String) -> Option<gdk::Texture> {
    if let Some(t) = MEMORY.with(|m| m.borrow().get(&url).cloned()) {
        return Some(t);
    }
    let file = cache_file(&url);
    let u2 = url.clone();
    let bytes = rt::run(async move {
        // A month at most.
        if let Ok(meta) = std::fs::metadata(&file) {
            if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() < 30 * 86_400) {
                if let Ok(b) = std::fs::read(&file) {
                    return Some(b);
                }
            }
        }
        let b = fetch(u2).await?;
        let _ = std::fs::create_dir_all(cache_dir());
        keep(&file, &b);
        Some(b)
    })
    .await?;
    if !crate::picsize::sent_opens(&bytes) {
        return None;
    }
    let tex = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()?;
    remember(&url, &tex);
    Some(tex)
}

/// Loads `url` into `pic` (keeps whatever is there when it can't be loaded). A picture reused for
/// another item before this one arrives isn't overwritten.
pub fn load(pic: &gtk::Picture, url: &str) {
    unsafe { pic.set_data("navictrl-url", url.to_string()) };
    if let Some(t) = MEMORY.with(|m| m.borrow().get(url).cloned()) {
        pic.set_paintable(Some(&t));
        return;
    }
    let weak = pic.downgrade();
    let url = url.to_string();
    // (Only when it comes near the screen, and still wanted then.)
    let (w2, u2) = (pic.downgrade(), url.clone());
    let wanted = move || w2.upgrade().is_some_and(|p| unsafe { p.data::<String>("navictrl-url").is_some_and(|u| *u.as_ref() == u2) });
    crate::ui::near::when_near(pic, wanted, move || {
        rt::spawn_local(async move {
            let Some(tex) = texture(url.clone()).await else {
                if let Some(p) = weak.upgrade() {
                    p.add_css_class("art-failed");
                }
                return;
            };
            if let Some(p) = weak.upgrade() {
                let current = unsafe { p.data::<String>("navictrl-url").map(|u| u.as_ref().clone()) };
                if current.as_deref() == Some(url.as_str()) {
                    p.set_paintable(Some(&tex));
                }
            }
        });
    });
}

/// Artwork of a fixed size: the picture over a plain placeholder with the item's name (ArtImage).
pub fn art(url: Option<&str>, width: i32, height: i32, placeholder: Option<&str>, css: &str) -> gtk::Overlay {
    let o = gtk::Overlay::builder().css_classes(["art", css]).overflow(gtk::Overflow::Hidden).build();
    if width > 0 || height > 0 {
        o.set_size_request(width, height);
        // The placeholder fills the picture, not the row or card it stands in. (Nor is it as high as a row with large text.)
        o.set_hexpand(false);
        o.set_vexpand(false);
        o.set_valign(gtk::Align::Center);
    }
    let ph = gtk::Box::builder().css_classes(["art-placeholder"]).hexpand(true).vexpand(true).build();
    match placeholder {
        Some(icon) if icon.starts_with("icon:") => {
            ph.append(&gtk::Image::builder().icon_name(&icon[5..]).pixel_size((width.min(height) / 3).clamp(16, 96)).css_classes(["dim-label"]).hexpand(true).valign(gtk::Align::Center).build());
        }
        Some(text) if !text.is_empty() => {
            let l = gtk::Label::builder().label(text).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).css_classes(["art-placeholder-text"]).hexpand(true).valign(gtk::Align::Center).build();
            l.set_max_width_chars(12);
            ph.append(&l);
        }
        _ => {
            let i = gtk::Image::builder().icon_name("audio-x-generic-symbolic").pixel_size(24).css_classes(["dim-label"]).hexpand(true).valign(gtk::Align::Center).build();
            ph.append(&i);
        }
    }
    o.set_child(Some(&ph));
    if let Some(u) = url {
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).hexpand(true).vexpand(true).build();
        load(&pic, u);
        o.add_overlay(&pic);
    }
    o
}

/// A square picture that can be pointed at another address later (recycled list rows, the player).
/// `size` <= 0 fills the space given.
pub fn art_slot(size: i32, icon: &str, css: &str) -> (gtk::Overlay, std::rc::Rc<dyn Fn(Option<&str>)>) {
    let o = gtk::Overlay::builder().css_classes(["art", css]).overflow(gtk::Overflow::Hidden).build();
    if size > 0 {
        o.set_size_request(size, size);
        o.set_hexpand(false);
        o.set_vexpand(false);
        o.set_valign(gtk::Align::Center);
    }
    let ph = gtk::Box::builder().css_classes(["art-placeholder"]).hexpand(true).vexpand(true).build();
    ph.append(&gtk::Image::builder().icon_name(icon).pixel_size(if size > 0 { (size / 3).clamp(16, 96) } else { 64 }).css_classes(["dim-label"]).hexpand(true).valign(gtk::Align::Center).build());
    o.set_child(Some(&ph));
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).hexpand(true).vexpand(true).build();
    o.add_overlay(&pic);
    let last: std::rc::Rc<RefCell<Option<String>>> = std::rc::Rc::new(RefCell::new(None));
    let set: std::rc::Rc<dyn Fn(Option<&str>)> = std::rc::Rc::new(move |url: Option<&str>| {
        if last.borrow().as_deref() == url {
            return;
        }
        last.replace(url.map(str::to_string));
        pic.set_paintable(gdk::Paintable::NONE);
        unsafe { pic.set_data("navictrl-url", String::new()) };
        if let Some(u) = url {
            load(&pic, u);
        }
    });
    (o, set)
}

/// Clears the disk and memory cache (signing out, Forgot PIN).
pub fn clear_cache() {
    let _ = std::fs::remove_dir_all(cache_dir());
    let _ = MEMORY.try_with(|m| m.borrow_mut().clear());
    let _ = ORDER.try_with(|o| o.borrow_mut().clear());
    let _ = MEMORY_USED.try_with(|u| u.set(0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_pictures_go_whole_ones_stay() {
        let d = std::env::temp_dir().join(format!("navictrl-images-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for n in ["aa", "bb.part0", "cc.part12"] {
            std::fs::write(d.join(n), "x").unwrap();
        }
        clear_left(Some(&d));
        assert!(d.join("aa").exists() && !d.join("bb.part0").exists() && !d.join("cc.part12").exists());
        keep(&d.join("dd"), b"whole");
        assert_eq!(std::fs::read(d.join("dd")).unwrap(), b"whole");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
