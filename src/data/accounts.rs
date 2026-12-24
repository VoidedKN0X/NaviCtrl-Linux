// SPDX-License-Identifier: GPL-3.0-only
//! Saved Navidrome accounts and the one in use (SessionManager.kt).
//!
//! Navidrome's music API needs the password itself to sign every request, so it's kept: encrypted
//! with a key in the keyring and, with the app lock on, sealed with the lock's key too, so it can
//! only be read while NaviCtrl is unlocked. Music and downloads that are running keep the sign-in
//! in memory while the app is locked, so they carry on.

use std::cell::RefCell;
use std::sync::Mutex;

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

#[derive(Default, Serialize, Deserialize)]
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
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Set by the app: music or downloads are running. They keep the session in memory while locked.
static MEDIA_BUSY: Mutex<Option<fn() -> bool>> = Mutex::new(None);

thread_local! {
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

fn path() -> std::path::PathBuf {
    crate::data::prefs::dir().join("accounts.json")
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(State::default);
    if !s.loaded {
        s.stored = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        s.loaded = true;
    }
    f(s)
}

fn persist(st: &Stored) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(j) = serde_json::to_vec_pretty(st) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, j).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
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

fn activate(acc: &Account, client: Option<Client>) {
    let password = if client.is_some() { None } else { password_of(acc) };
    let c = client.or_else(|| password.map(|p| Client::new(&acc.server_url, &acc.username, &p)));
    with(|s| s.active = c.map(|c| Session { account: acc.clone(), client: c }));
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
            let account = Account { server_url: client.base_url.clone(), username: username.clone(), password_enc: store_password(&password, lock::enabled())?, server_version: info.server_version, is_admin: admin };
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
    let account = Account { server_url: client.base_url.clone(), username: local::USER.into(), password_enc: store_password(local::PASSWORD, lock::enabled())?, server_version: None, is_admin: false };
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

/// Forgets the account `key` and what was kept for it apart from downloads: its songs in the
/// playback cache, artwork, lyrics and its saved queue.
pub fn sign_out(key: &str) {
    let next = with(|s| {
        s.stored.accounts.retain(|a| a.key() != key);
        let was_active = s.active.as_ref().is_some_and(|x| x.account.key() == key);
        let next = if was_active { s.stored.accounts.first().cloned() } else { s.active.as_ref().map(|x| x.account.clone()) };
        s.stored.active = next.as_ref().map(|a| a.key());
        persist(&s.stored);
        if was_active {
            s.active = None;
        }
        next
    });
    if let Some(n) = next {
        if active().is_none() {
            activate(&n, None);
        }
    }
    crate::music::cache::forget_account(key);
    crate::music::forget_saved_queue(key);
    crate::api::lyrics::forget_account(key);
    crate::ui::images::clear_cache();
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
    if !lock::enabled() || !lock::is_open() {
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
    let saved: Stored = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    saved.accounts.iter().any(|a| lock::needs_key(&keys::decrypt_secret(&a.password_enc)))
}

/// The lock was turned on (`seal`) or is being turned off: every password re-encrypted.
pub fn reencrypt(seal: bool) {
    let updated: Vec<Account> = list()
        .into_iter()
        .map(|mut a| {
            if let Some(pw) = password_of(&a) {
                if let Ok(e) = store_password(&pw, seal) {
                    a.password_enc = e;
                }
            }
            a
        })
        .collect();
    with(|s| {
        s.stored.accounts = updated;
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
