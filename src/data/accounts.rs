// SPDX-License-Identifier: GPL-3.0-only
//! Saved Navidrome accounts and the one in use (SessionManager.kt).
//!
//! Navidrome's music API needs the password itself to sign every request, so it's kept: encrypted
//! with a key in the keyring and, with the app lock on, sealed with the lock's key too, so it can
//! only be read while NaviCtrl is unlocked. Music and downloads that are running keep the sign-in
//! in memory while the app is locked, so they carry on.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use serde::{Deserialize, Serialize};

use crate::api::{Client, local};
use crate::data::{keys, lock};
use crate::i18n::{f, t};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Account {
    pub server_url: String,
    pub username: String,
    /// The password, encrypted (keyring key; with the lock on, sealed with the lock's key inside).
    pub password_enc: String,
    pub server_version: Option<String>,
    pub is_admin: bool,
}

impl Account {
    pub fn key(&self) -> String {
        format!("{}|{}", self.server_url, self.username)
    }
    /// "Music on this phone" instead of a Navidrome server.
    pub fn is_local(&self) -> bool {
        local::is_local(&self.server_url)
    }
    pub fn server_name(&self) -> String {
        if self.is_local() {
            return t("Music on this phone").into();
        }
        url::Url::parse(&self.server_url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| self.server_url.clone())
    }
    /// The address to show: the server's, or "On this phone".
    pub fn display_url(&self) -> String {
        if self.is_local() { t("On this phone").into() } else { self.server_url.clone() }
    }
    /// Nothing leaves the phone for the local library, so it never counts as unencrypted.
    pub fn is_encrypted(&self) -> bool {
        self.is_local() || self.server_url.to_lowercase().starts_with("https://")
    }
}

#[derive(Clone, Debug)]
pub struct Session {
    pub account: Account,
    pub client: Client,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    accounts: Vec<Account>,
    active: Option<String>,
}

#[derive(Default)]
struct State {
    stored: Stored,
    active: Option<Session>,
    loaded: bool,
    /// The app is locked (only with the app lock on).
    locked: bool,
    /// Why the saved account isn't in use, to be said on the sign-in page.
    unread: Option<&'static str>,
    /// That is because the keyring didn't answer.
    silent: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Set by the app: music or downloads are running. They keep the session in memory while locked.
static MEDIA_BUSY: Mutex<Option<fn() -> bool>> = Mutex::new(None);

thread_local! {
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

pub fn path() -> std::path::PathBuf {
    crate::data::prefs::dir().join("accounts.json")
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(State::default);
    if !s.loaded {
        s.stored = crate::intact::load(&path());
        // (Of a damaged row there may be too little left to be an account.)
        s.stored.accounts.retain(|a| !a.username.is_empty() && !a.server_url.is_empty());
        s.loaded = true;
    }
    f(s)
}

fn persist_to(path: &std::path::Path, st: &Stored) -> bool {
    serde_json::to_vec_pretty(st).is_ok_and(|j| crate::intact::write(path, &j).is_ok())
}

fn persist(st: &Stored) -> bool {
    persist_to(&path(), st)
}

pub fn set_media_busy(f: fn() -> bool) {
    *MEDIA_BUSY.lock().unwrap() = Some(f);
}

fn media_busy() -> bool {
    MEDIA_BUSY.lock().unwrap().map(|f| f()).unwrap_or(false)
}

/// Calls `f` (on the main loop) whenever the account in use changes, while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    // The owner keeps `f` (it goes with the owner's screen, release.rs); the list only a weak reference.
    let f: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(f);
    let f = crate::ui::release::tie(owner, f);
    WATCHERS.with(|w| w.borrow_mut().push((weak, f)));
}

/// Tells the screens the account changed. Main thread only.
pub fn changed() {
    let list: Vec<_> = WATCHERS
        .try_with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
            w.iter().filter_map(|(_, f)| f.upgrade()).collect()
        })
        .unwrap_or_default();
    for f in list {
        f();
    }
}

pub fn list() -> Vec<Account> {
    with(|s| s.stored.accounts.clone())
}

/// The account in use, with its client. None before signing in, and while locked (unless media
/// still needs it).
pub fn active() -> Option<Session> {
    with(|s| s.active.clone())
}

pub fn active_key() -> Option<String> {
    active().map(|s| s.account.key())
}

pub fn client() -> Option<Client> {
    active().map(|s| s.client)
}

/// The client, or an error to show ("Not signed in", "Unlock NaviCtrl first").
pub fn require() -> anyhow::Result<Client> {
    if let Some(c) = client() {
        return Ok(c);
    }
    if lock::enabled() && !lock::is_open() {
        return Err(crate::ui::util::Locked.into());
    }
    crate::ui::util::fail(t("Not signed in"))
}

/// The password of `acc`, or None while it's sealed and the app is locked.
fn password_of(acc: &Account) -> Option<String> {
    let plain = keys::decrypt_secret(&acc.password_enc);
    if plain.is_empty() {
        return None;
    }
    if !lock::is_sealed(&plain) {
        return Some(plain);
    }
    lock::open(&plain)
}

/// The app lock is being turned off: nothing may be sealed with it any more, as its key goes in a moment.
static LEAVING: AtomicBool = AtomicBool::new(false);

/// [LEAVING] for as long as this lives.
pub struct Leaving;

impl Drop for Leaving {
    fn drop(&mut self) {
        LEAVING.store(false, SeqCst);
    }
}

/// Every password stored without the lock, which is being turned off; a sign-in that is saved while this lives is too.
/// Main thread, as every sign-in is saved there. Still on after it: [seal_unsealed].
pub fn leave_lock() -> Leaving {
    LEAVING.store(true, SeqCst);
    let leaving = Leaving;
    reencrypt(false);
    leaving
}

/// Whether a password saved now is sealed.
fn seal_now() -> bool {
    lock::enabled() && !LEAVING.load(SeqCst)
}

/// Encrypts a password for saving: with the keyring key, and with the lock's key when it's on.
fn store_password(password: &str, seal: bool) -> anyhow::Result<String> {
    let inner = if seal { lock::seal(password).ok_or_else(|| crate::ui::util::Message(t("Unlock NaviCtrl first.").into()))? } else { password.to_string() };
    keys::encrypt_secret(&inner)
}

/// A client for `acc`, or None while its password is sealed. The session in use is reused, so
/// music and downloads keep working while locked.
pub fn client_for(acc: &Account) -> Option<Client> {
    if let Some(s) = with(|s| s.active.clone()).filter(|s| s.account.key() == acc.key()) {
        return Some(s.client);
    }
    let password = password_of(acc)?;
    Some(Client::new(&acc.server_url, &acc.username, &password))
}

/// Opens the saved account in use (at start and after unlocking). Main thread.
pub fn activate_saved() {
    let (list, active_key) = with(|s| (s.stored.accounts.clone(), s.stored.active.clone()));
    let acc = list.iter().find(|a| Some(a.key()) == active_key).or(list.first()).cloned();
    match acc {
        Some(a) => activate(&a, None),
        None => with(|s| s.active = None),
    }
}

/// Why nobody is signed in although an account is saved: its password can't be read.
pub fn why_signed_out() -> Option<&'static str> {
    with(|s| s.unread.filter(|_| s.active.is_none()))
}

/// The saved sign-in once more, after a keyring that didn't answer. True: something has changed, so the page is made anew.
/// `still`: the page that asked is still there and nobody is signing in on it.
/// `asked`: you asked for it, so the keyring may show its password question again.
pub async fn try_again(asked: bool, still: impl Fn() -> bool) -> bool {
    if asked {
        crate::data::guard::ask_again();
    }
    // (Off the main thread: it can take its time. The key is kept, so that nothing is asked below.)
    let answers = gtk::gio::spawn_blocking(|| keys::find(keys::CREDENTIALS, false).is_ok()).await.unwrap_or(false);
    // (Locked meanwhile, the unlock does it; signed in meanwhile, that stays.)
    if !answers || (lock::enabled() && !lock::is_open()) || active().is_some() || !still() {
        return false;
    }
    activate_saved();
    true
}

/// The address and user name of the saved account whose password can't be read any more, to sign in to anew.
pub fn unreadable() -> Option<(String, String)> {
    with(|s| {
        s.unread.filter(|_| s.active.is_none() && !s.silent)?;
        let saved = &s.stored;
        let a = saved.accounts.iter().find(|a| Some(a.key()) == saved.active).or(saved.accounts.first())?;
        Some((a.server_url.clone(), a.username.clone()))
    })
}

/// It was the keyring that didn't answer: asking it again can help.
pub fn can_try_again() -> bool {
    with(|s| s.active.is_none() && s.silent)
}

fn activate(acc: &Account, client: Option<Client>) {
    let (mut unread, mut silent) = (None, false);
    let c = client.or_else(|| {
        // (Asked once and not for long: the window isn't there yet. The sign-in page asks on.)
        let password = match keys::find_within(keys::CREDENTIALS, false, std::time::Duration::from_secs(2)) {
            Err(()) if !acc.password_enc.is_empty() => {
                unread = Some(t("This phone's keyring doesn't answer, so the saved sign-in can't be read now. Try again in a moment."));
                silent = true;
                None
            }
            _ => password_of(acc),
        };
        if password.is_none() && unread.is_none() && !acc.password_enc.is_empty() && !(lock::enabled() && !lock::is_open()) {
            unread = Some(t("This sign-in can't be read any more. Sign in again."));
        }
        password.map(|p| Client::new(&acc.server_url, &acc.username, &p))
    });
    with(|s| {
        (s.unread, s.silent) = (unread, silent);
        s.active = c.map(|c| Session { account: acc.clone(), client: c });
    });
}

/// An address typed without a scheme couldn't be reached over HTTPS: the screen asks whether to
/// try plain HTTP, and signs in again with `http_url`.
#[derive(Debug)]
pub struct HttpFallbackNeeded {
    pub http_url: String,
}
impl std::fmt::Display for HttpFallbackNeeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t("Couldn't connect securely (HTTPS). The server may only support plain HTTP."))
    }
}
impl std::error::Error for HttpFallbackNeeded {}

/// Checks the address and sign-in, then saves and switches to the account. An address without a
/// scheme is tried over HTTPS only; a connection failure (not a certificate problem) asks before
/// plain HTTP. An http:// address is used as typed (the sign-in screen warns about it).
pub async fn sign_in(address: String, username: String, password: String) -> anyhow::Result<Account> {
    let raw = address.trim().to_string();
    let lower = raw.to_lowercase();
    let explicit = lower.starts_with("http://") || lower.starts_with("https://");
    let target = if explicit { raw.clone() } else { format!("https://{raw}") };
    // A new server over plain HTTP only on your own network or VPN.
    if crate::nethost::public_plain_http(&target) {
        anyhow::bail!("{}", crate::i18n::t(crate::nethost::REFUSED));
    }
    let username = username.trim().to_string();
    let client = Client::new(&target, &username, &password);
    crate::api::approve_cleartext(&client.base_url);
    let c2 = client.clone();
    let result = crate::rt::run(async move {
        let info = c2.ping().await?;
        if let Some(kind) = info.kind.as_deref().filter(|k| !k.eq_ignore_ascii_case("navidrome")) {
            return crate::ui::util::fail(f("This is a {a0} server. NaviCtrl works with Navidrome.", &[("a0", &kind)]));
        }
        // Navidrome's own API powers the sortable song list; signing in to it also says whether you're an admin.
        let admin = match c2.native_login().await {
            Ok(l) => l.is_admin,
            Err(_) => c2.user().await.map(|u| u.admin_role).unwrap_or(false),
        };
        Ok((info, admin))
    })
    .await;
    match result {
        Ok((info, admin)) => {
            let account = Account { server_url: client.base_url.clone(), username: username.clone(), password_enc: store_password(&password, seal_now())?, server_version: info.server_version, is_admin: admin };
            save_and_activate(account.clone(), client);
            Ok(account)
        }
        Err(e) => {
            if e.downcast_ref::<crate::api::ApiError>().is_some() || e.downcast_ref::<crate::ui::util::Message>().is_some() || explicit {
                return Err(e);
            }
            if crate::ui::util::is_tls_problem(&e) {
                return crate::ui::util::fail(f("Secure connection failed: {a0}. If your server only supports plain HTTP, type http:// in front of the address.", &[("a0", &t("certificate problem"))]));
            }
            // Plain HTTP is only offered for an address on your own network or VPN.
            if crate::ui::util::is_connect_problem(&e) && !crate::nethost::public_plain_http(&format!("http://{raw}")) {
                return Err(HttpFallbackNeeded { http_url: format!("http://{raw}") }.into());
            }
            Err(e)
        }
    }
}

fn save_and_activate(account: Account, client: Client) {
    with(|s| {
        s.stored.accounts.retain(|a| a.key() != account.key());
        s.stored.accounts.push(account.clone());
        s.stored.active = Some(account.key());
        persist(&s.stored);
    });
    activate(&account, Some(client));
}

/// Adds (or switches to) "Music on this phone".
pub fn sign_in_local() -> anyhow::Result<Account> {
    if let Some(existing) = list().into_iter().find(|a| a.is_local()) {
        switch_to(&existing.key());
        return Ok(existing);
    }
    let client = Client::new(local::BASE_URL, local::USER, local::PASSWORD);
    let account = Account { server_url: client.base_url.clone(), username: local::USER.into(), password_enc: store_password(local::PASSWORD, seal_now())?, server_version: None, is_admin: false };
    save_and_activate(account.clone(), client);
    Ok(account)
}

pub fn switch_to(key: &str) {
    let acc = with(|s| {
        let a = s.stored.accounts.iter().find(|a| a.key() == key).cloned();
        if a.is_some() {
            s.stored.active = Some(key.to_string());
            persist(&s.stored);
        }
        a
    });
    if let Some(a) = acc {
        activate(&a, None);
    }
}

/// The list without the account `key`, only when that gets on disk; else false, and `st` is as it was.
/// `in_use`: the account in use; when that is the one that goes, the first that is left comes after it.
fn take_out(path: &std::path::Path, st: &mut Stored, key: &str, in_use: Option<&str>) -> bool {
    let mut next = st.clone();
    next.accounts.retain(|a| a.key() != key);
    next.active = if in_use == Some(key) { next.accounts.first().map(|a| a.key()) } else { in_use.map(str::to_string) };
    // (The last one takes what was kept of a damaged list along.)
    if next.accounts.is_empty() && !super::kept_copies::delete(path) {
        return false;
    }
    let ok = persist_to(path, &next);
    if ok {
        *st = next;
    }
    ok
}

/// Forgets the account `key` and what was kept for it apart from downloads: its songs in the
/// playback cache, artwork, lyrics and its saved queue. False: it isn't on disk (full), so nothing
/// changed and the account is still signed in.
pub fn sign_out(key: &str) -> bool {
    let gone = with(|s| {
        let in_use = s.active.as_ref().map(|x| x.account.key());
        if !take_out(&path(), &mut s.stored, key, in_use.as_deref()) {
            return None;
        }
        if in_use.as_deref() == Some(key) {
            s.active = None;
        }
        Some(s.stored.accounts.iter().find(|a| Some(a.key()) == s.stored.active).cloned())
    });
    let Some(next) = gone else { return false };
    if let Some(n) = next {
        if active().is_none() {
            activate(&n, None);
        }
    }
    crate::music::cache::forget_account(key);
    crate::music::forget_saved_queue(key);
    crate::api::lyrics::forget_account(key);
    crate::ui::images::clear_cache();
    true
}

pub fn update_admin_flag(is_admin: bool) {
    with(|s| {
        let Some(cur) = s.active.as_mut() else { return };
        if cur.account.is_admin == is_admin {
            return;
        }
        cur.account.is_admin = is_admin;
        let key = cur.account.key();
        for a in s.stored.accounts.iter_mut() {
            if a.key() == key {
                a.is_admin = is_admin;
            }
        }
        persist(&s.stored);
    });
}

// ---------------------------------------------------------------- the app lock

/// With the lock on and open, seals any password still only keyring-encrypted.
pub fn seal_unsealed() {
    if !seal_now() || !lock::is_open() {
        return;
    }
    with(|s| {
        let mut changed = false;
        for a in s.stored.accounts.iter_mut() {
            let plain = keys::decrypt_secret(&a.password_enc);
            if plain.is_empty() || lock::is_sealed(&plain) {
                continue;
            }
            if let Some(sealed) = lock::seal(&plain) {
                if let Ok(e) = keys::encrypt_secret(&sealed) {
                    a.password_enc = e;
                    changed = true;
                }
            }
        }
        if changed {
            persist(&s.stored);
            if let Some(cur) = s.active.as_mut() {
                if let Some(a) = s.stored.accounts.iter().find(|a| a.key() == cur.account.key()) {
                    cur.account = a.clone();
                }
            }
        }
    });
}

/// Whether a saved password (as it is on disk) can still only be read with the lock's key.
pub fn needs_lock() -> bool {
    let saved: Stored = crate::intact::load(&path());
    saved.accounts.iter().any(|a| lock::needs_key(&keys::decrypt_secret(&a.password_enc)))
}

/// The passwords encrypted anew, only for what is still there: an account you signed out of meanwhile stays gone,
/// and one you signed in to anew keeps its new password.
fn put_again(st: &mut Stored, updated: Vec<(Account, String)>) {
    for (was, e) in updated {
        if let Some(a) = st.accounts.iter_mut().find(|a| a.key() == was.key() && a.password_enc == was.password_enc) {
            a.password_enc = e;
        }
    }
}

/// The lock was turned on (`seal`) or is being turned off: every password re-encrypted.
pub fn reencrypt(seal: bool) {
    let updated: Vec<(Account, String)> = list().into_iter().filter_map(|a| store_password(&password_of(&a)?, seal).ok().map(|e| (a, e))).collect();
    with(|s| {
        put_again(&mut s.stored, updated);
        persist(&s.stored);
        if let Some(cur) = s.active.as_mut() {
            if let Some(a) = s.stored.accounts.iter().find(|a| a.key() == cur.account.key()) {
                cur.account = a.clone();
            }
        }
    });
}

/// Locked: forget the session and its password until the next unlock, unless media still needs it.
pub fn on_locked() {
    if !lock::enabled() {
        return;
    }
    with(|s| s.locked = true);
    if !media_busy() {
        with(|s| s.active = None);
    }
}

/// Music or downloads stopped: while locked, nothing needs the session any more.
pub fn media_stopped() {
    if with(|s| s.locked) && lock::enabled() && !media_busy() {
        with(|s| s.active = None);
    }
}

/// Unlocked: decrypt the password and open the session again.
pub fn on_unlocked() {
    with(|s| s.locked = false);
    seal_unsealed();
    if active().is_none() {
        activate_saved();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_out_meanwhile_stays_gone() {
        let account = |u: &str, enc: &str| Account { username: u.into(), server_url: "https://example.org".into(), password_enc: enc.into(), ..Default::default() };
        // Encrypted anew: alice, bob and carol; meanwhile bob signed out and carol signed in with another password.
        let updated = ["alice", "bob", "carol"].map(|u| (account(u, "old"), "new".to_string())).to_vec();
        let mut st = Stored { accounts: vec![account("alice", "old"), account("carol", "other")], ..Default::default() };
        put_again(&mut st, updated);
        let left: Vec<_> = st.accounts.iter().map(|a| (a.username.as_str(), a.password_enc.as_str())).collect();
        assert_eq!(left, [("alice", "new"), ("carol", "other")]);
    }

    /// Turning the lock off: a password stored meanwhile isn't left behind sealed with a key that goes.
    #[test]
    fn a_password_saved_while_the_lock_goes_off_stays_readable() {
        let _one = lock::ONE.lock().unwrap_or_else(|e| e.into_inner());
        keys::remember(keys::CREDENTIALS, [3; 32]);
        lock::on_with([5; 32]);
        let sealed = |e: &str| lock::is_sealed(&keys::decrypt_secret(e));
        let save = || store_password("first", seal_now()).unwrap();
        assert!(sealed(&save()));
        LEAVING.store(true, SeqCst);
        let leaving = Leaving;
        let e = save();
        assert!(!sealed(&e) && lock::enabled());
        // It stays on: sealed again.
        drop(leaving);
        assert!(sealed(&save()));
        assert!(lock::off_now() && !sealed(&save()));
        assert_eq!(keys::decrypt_secret(&e), "first");
    }

    /// (The build machine is root, whom a folder without write permission doesn't stop: only this thread isn't.)
    #[test]
    fn an_account_that_can_not_be_removed_stays() {
        use std::os::unix::fs::PermissionsExt;
        unsafe extern "C" {
            fn setfsuid(uid: u32) -> i32;
        }
        unsafe { setfsuid(65534) };
        let d = std::env::temp_dir().join(format!("navictrl-accounts-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("accounts.json");
        let account = |u: &str| Account { username: u.into(), server_url: "https://example.org".into(), ..Default::default() };
        let mut st = Stored { accounts: vec![account("alice"), account("bob")], ..Default::default() };
        let alice = st.accounts[0].key();
        st.active = Some(alice.clone());
        assert!(persist_to(&p, &st));
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o500)).unwrap();
        assert!(std::fs::write(d.join("x"), "x").is_err(), "nothing can be written here");
        let on_disk = || crate::intact::load::<Stored>(&p);
        assert!(!take_out(&p, &mut st, &alice, Some(&alice)));
        assert_eq!((st.accounts.len(), on_disk().accounts.len()), (2, 2), "here and on disk");
        assert_eq!(st.active.as_ref(), Some(&alice));
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(take_out(&p, &mut st, &alice, Some(&alice)));
        assert_eq!((st.accounts.len(), on_disk().accounts.len()), (1, 1));
        assert_eq!(on_disk().active, Some(st.accounts[0].key()), "the next account is in use");
        let _ = std::fs::remove_dir_all(&d);
    }
}
