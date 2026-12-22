// SPDX-License-Identifier: GPL-3.0-only
//! Star ratings changed in this session. Lists loaded earlier still carry the server's old value,
//! so every row and sheet reads through here (as the hearts do through stars.rs).

use std::cell::RefCell;
use std::collections::HashMap;

use crate::ui::window::Window;

thread_local! {
    static OVERRIDES: RefCell<HashMap<String, i64>> = RefCell::new(HashMap::new());
}

/// The rating `id` has now (0 = none), given what the server said when it was loaded.
pub fn of(id: &str, from_server: Option<i64>) -> i64 {
    OVERRIDES.with(|o| o.borrow().get(id).copied()).unwrap_or(from_server.unwrap_or(0)).clamp(0, 5)
}

/// What a tap on star `star` means when the song has `now` stars: that many stars, or no rating
/// when it is the one already given.
pub fn after_tap(now: i64, star: i64) -> i64 {
    if now == star { 0 } else { star.clamp(1, 5) }
}

/// Rates on the server; shown at once, put back if the server says no.
pub fn set(id: &str, rating: i64) {
    let Some(client) = crate::data::accounts::client() else { return };
    let before = OVERRIDES.with(|o| o.borrow_mut().insert(id.to_string(), rating));
    super::stars::notify();
    let id2 = id.to_string();
    crate::rt::spawn_local(async move {
        let i3 = id2.clone();
        let r = crate::rt::run(async move { client.set_rating(&i3, rating).await }).await;
        if let Err(e) = r {
            OVERRIDES.with(|o| {
                let mut o = o.borrow_mut();
                match before {
                    Some(b) => o.insert(id2.clone(), b),
                    None => o.remove(&id2),
                };
            });
            super::stars::notify();
            if let Some(w) = Window::current() {
                w.toast(&crate::ui::util::humanize(&e));
            }
        }
    });
}

/// A new account: its ratings come fresh from its server.
pub fn clear() {
    OVERRIDES.with(|o| o.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_rates_and_the_same_star_again_clears() {
        assert_eq!(after_tap(0, 4), 4);
        assert_eq!(after_tap(4, 2), 2);
        assert_eq!(after_tap(4, 4), 0);
        assert_eq!(after_tap(0, 9), 5);
    }

    #[test]
    fn the_server_value_counts_until_it_is_changed_here() {
        assert_eq!(of("r-a", None), 0);
        assert_eq!(of("r-a", Some(3)), 3);
        assert_eq!(of("r-a", Some(12)), 5);
        OVERRIDES.with(|o| o.borrow_mut().insert("r-b".into(), 0));
        assert_eq!(of("r-b", Some(5)), 0);
        clear();
        assert_eq!(of("r-b", Some(5)), 5);
    }
}
