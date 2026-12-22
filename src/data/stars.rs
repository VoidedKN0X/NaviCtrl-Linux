// SPDX-License-Identifier: GPL-3.0-only
//! Favourites changed in this session (Stars.kt). Lists loaded earlier still carry the server's old
//! value, so every heart reads through here and stays in step across screens.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::api::calls::StarKind;
use crate::ui::window::Window;

type Watcher = (gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>);

thread_local! {
    static OVERRIDES: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
}

/// Whether `id` is a favourite now, given what the server said when it was loaded.
pub fn is_starred(id: &str, from_server: bool) -> bool {
    OVERRIDES.with(|o| o.borrow().get(id).copied()).unwrap_or(from_server)
}

/// Calls `f` after every change while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    // The owner keeps `f` (it goes with the owner's screen, release.rs); the list only a weak reference.
    let f: Rc<dyn Fn()> = Rc::new(f);
    let f = crate::ui::release::tie(owner, f);
    WATCHERS.with(|w| w.borrow_mut().push((weak, f)));
}

/// Something else the rows show next to the heart changed (a rating): the same watchers hear it.
pub fn notify() {
    changed();
}

fn changed() {
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f();
    }
}

/// Favourites (or not) on the server; shown at once, put back if the server says no.
pub fn set(kind: StarKind, id: &str, starred: bool) {
    let Some(client) = crate::data::accounts::client() else { return };
    let before = OVERRIDES.with(|o| o.borrow_mut().insert(id.to_string(), starred));
    changed();
    let id2 = id.to_string();
    crate::rt::spawn_local(async move {
        let i3 = id2.clone();
        let r = crate::rt::run(async move { client.set_star(kind, &i3, starred).await }).await;
        if let Err(e) = r {
            OVERRIDES.with(|o| {
                let mut o = o.borrow_mut();
                match before {
                    Some(b) => o.insert(id2.clone(), b),
                    None => o.remove(&id2),
                };
            });
            changed();
            if let Some(w) = Window::current() {
                w.toast(&crate::ui::util::humanize(&e));
            }
        }
    });
}

/// A new account: its favourites come fresh from its server.
pub fn clear() {
    OVERRIDES.with(|o| o.borrow_mut().clear());
    changed();
}
