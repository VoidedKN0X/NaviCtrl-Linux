// SPDX-License-Identifier: GPL-3.0-only
//! Loading a picture only when it comes near the screen. A long list prepares around 200 rows and
//! cards beyond the ones you see, and each picture is a request, a decode and a texture.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

/// True when `w` is on screen or within one screen of it in every list it scrolls in: down the
/// page and sideways along its row.
fn near(w: &gtk::Widget) -> bool {
    let mut cur = w.parent();
    while let Some(p) = cur {
        if let Some(sw) = p.downcast_ref::<gtk::ScrolledWindow>() {
            let Some(b) = w.compute_bounds(sw) else { return false };
            let (vw, vh) = (sw.width() as f32, sw.height() as f32);
            if b.width() <= 0.0 || b.height() <= 0.0 || vw <= 0.0 || vh <= 0.0 {
                return false;
            }
            if b.y() >= 2.0 * vh || b.y() + b.height() <= -vh || b.x() >= 2.0 * vw || b.x() + b.width() <= -vw {
                return false;
            }
        }
        cur = p.parent();
    }
    true
}

struct Wait {
    run: Option<Box<dyn FnOnce()>>,
    scrolls: Vec<(gtk::Adjustment, glib::SignalHandlerId)>,
    map: Option<glib::SignalHandlerId>,
}

impl Wait {
    /// Stops watching the lists `w` scrolls in.
    fn unwatch(&mut self) {
        for (adj, id) in self.scrolls.drain(..) {
            adj.disconnect(id);
        }
    }
}

/// A card that is gone stops watching.
impl Drop for Wait {
    fn drop(&mut self) {
        self.unwatch();
    }
}

/// Runs `f` once, when `w` first comes on screen or within a screen of it (at once when it is in no
/// list). A card that never gets there never runs it, and neither does one for which `wanted` says no
/// by then (a row that shows something else now).
pub fn when_near(w: &impl IsA<gtk::Widget>, wanted: impl Fn() -> bool + 'static, f: impl FnOnce() + 'static) {
    let w: gtk::Widget = w.clone().upcast();
    let wait = Rc::new(RefCell::new(Wait { run: Some(Box::new(f)), scrolls: Vec::new(), map: None }));
    let weak = w.downgrade();
    let check: Rc<dyn Fn()> = {
        let wait = Rc::downgrade(&wait);
        Rc::new(move || {
            let (Some(w), Some(wait)) = (weak.upgrade(), wait.upgrade()) else { return };
            if wait.borrow().run.is_none() {
                return;
            }
            let still = wanted();
            if still && (!w.is_mapped() || !near(&w)) {
                return;
            }
            let (run, map) = {
                let mut s = wait.borrow_mut();
                s.unwatch();
                (s.run.take(), s.map.take())
            };
            if let Some(id) = map {
                w.disconnect(id);
            }
            if let (true, Some(run)) = (still, run) {
                run();
            }
        })
    };
    let on_map = {
        let wait = wait.clone();
        move |w: &gtk::Widget| {
            if wait.borrow().run.is_none() {
                return;
            }
            let mut s = wait.borrow_mut();
            // (Another list may show it now.)
            s.unwatch();
            let mut cur = w.parent();
            while let Some(p) = cur {
                if let Some(sw) = p.downcast_ref::<gtk::ScrolledWindow>() {
                    for adj in [sw.vadjustment(), sw.hadjustment()] {
                        let (c1, c2) = (check.clone(), check.clone());
                        let a = adj.connect_value_changed(move |_| c1());
                        let b = adj.connect_changed(move |_| c2());
                        s.scrolls.push((adj.clone(), a));
                        s.scrolls.push((adj, b));
                    }
                }
                cur = p.parent();
            }
            // After this round of layout, when the card has its place.
            let (c, c2) = (check.clone(), check.clone());
            glib::idle_add_local_once(move || c());
            glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || c2());
        }
    };
    if w.is_mapped() {
        on_map(&w);
    }
    let id = w.connect_map(on_map);
    wait.borrow_mut().map = Some(id);
}
