// SPDX-License-Identifier: GPL-3.0-only
//! Songs saved for offline listening (Downloads.kt).
//!
//! - The list (every song's title, artist and album) is encrypted at rest with the app's data key;
//!   the music files are ordinary files, named by a hash (never by title or by the server's id),
//!   in ~/.local/share/navictrl/music/<account>.
//! - One download at a time, original or converted on the server (MP3, Opus or AAC at the bitrate
//!   you pick), with Wi-Fi only and a space limit. A dropped connection keeps the part already
//!   saved and carries on from there (up to 8 tries, waiting longer each time).
//! - While anything is unfinished, an XDG autostart entry starts `navictrl --background` at login,
//!   the stand-in for Android's WorkManager picking them up after a restart. With the app lock on,
//!   they wait until you unlock.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::api::Client;
use crate::api::models::Song;
use crate::data::network::{self, Net};
use crate::data::sealed::{Key, Read, Sealed};
use crate::data::{accounts, keys, lock, prefs};
use crate::i18n::{f, t};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum Status {
    #[default]
    Queued,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    pub song: Song,
    pub account_key: String,
    pub status: Status,
    /// 0..1, only shown (never read back after a restart).
    #[serde(skip)]
    pub progress: f64,
    /// The file's path.
    pub file: Option<String>,
    pub bytes: i64,
    pub error: Option<String>,
}

struct State {
    entries: Vec<Entry>,
    loaded: bool,
    index: Sealed,
    current: Option<(String, String, tokio::task::AbortHandle)>,
    clients: HashMap<String, Client>,
    attempts: HashMap<(String, String), (u32, Instant)>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static WAKE: OnceLock<tokio::sync::Notify> = OnceLock::new();
static EVENTS: OnceLock<async_channel::Sender<Event>> = OnceLock::new();

enum Event {
    Changed,
    Idle,
}

const MAX_ATTEMPTS: u32 = 8;
const MB: i64 = 1024 * 1024;

pub fn root() -> PathBuf {
    prefs::data_dir().join("music")
}

fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| Mutex::new(State { entries: vec![], loaded: false, index: Sealed::new(prefs::data_dir().join("downloads.json")), current: None, clients: HashMap::new(), attempts: HashMap::new() }))
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = state().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

pub fn wake() {
    WAKE.get_or_init(tokio::sync::Notify::new).notify_one();
}

fn emit(e: Event) {
    if let Some(tx) = EVENTS.get() {
        let _ = tx.try_send(e);
    }
}

fn save_index(s: &State) {
    // Never over a list that wasn't read yet.
    if !s.loaded {
        return;
    }
    if let Ok(j) = serde_json::to_vec(&s.entries) {
        s.index.write(&j);
    }
}

/// `key`: what the keyring said ([keys::DATA]). Asked before the list is locked, or the window would wait along.
fn load(s: &mut State, key: &Key) {
    match s.index.read(key) {
        Read::Ok(b) => {
            let saved: Vec<Entry> = s.index.parse(&b);
            // Anything interrupted mid-download is queued again.
            s.entries = saved
                .into_iter()
                .filter(|e| !e.song.id.is_empty())
                .map(|mut e| {
                    if e.status == Status::Running {
                        e.status = Status::Queued;
                    }
                    e
                })
                .collect();
        }
        Read::Missing | Read::Unreadable => s.entries.clear(),
    }
    s.loaded = true;
}

type Watcher = (gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>);

thread_local! {
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
}

/// Reads the list and starts the queue. Call once on the main thread at start-up.
pub fn start() {
    if EVENTS.get().is_some() {
        return;
    }
    let (tx, rx) = async_channel::unbounded::<Event>();
    if EVENTS.set(tx).is_err() {
        return;
    }
    gtk::glib::MainContext::default().spawn_local(async move {
        while let Ok(ev) = rx.recv().await {
            if let Event::Idle = ev {
                if !busy() {
                    accounts::media_stopped();
                }
            }
            set_autostart(busy());
            changed();
        }
    });
    crate::rt::rt().spawn(async {
        tokio::task::spawn_blocking(|| {
            // (Asked first, so that nobody waits for the list as long as for the keyring.)
            let key = if index().exists() { keys::find(keys::DATA, false) } else { Ok(None) };
            with(|s| load(s, &key));
        })
        .await
        .ok();
        emit(Event::Changed);
        worker().await;
    });
}

/// Calls `f` on the main loop after every change while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    // The owner keeps `f` (it goes with the owner's screen, release.rs); the list only a weak reference.
    let f: Rc<dyn Fn()> = Rc::new(f);
    let f = crate::ui::release::tie(owner, f);
    WATCHERS.with(|w| w.borrow_mut().push((weak, f)));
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

/// Starts NaviCtrl at login while downloads are unfinished.
pub fn set_autostart(on: bool) {
    let on = on && crate::data::prefs::load().background;
    let dir = gtk::glib::user_config_dir().join("autostart");
    let file = dir.join("com.vknxworks.NaviCtrl.desktop");
    if !on {
        let _ = std::fs::remove_file(file);
        return;
    }
    // Written again every time, so a stale entry (an old path) is fixed.
    let exe = crate::exe_path();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        file,
        format!("[Desktop Entry]\nType=Application\nName=NaviCtrl (downloads)\nComment=Finishes your downloads\nExec={exe} --background\nIcon=com.vknxworks.NaviCtrl\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n"),
    );
}

// ---------------------------------------------------------------- the list

/// Downloads of the account in use.
pub fn for_active() -> Vec<Entry> {
    let key = accounts::active_key();
    with(|s| s.entries.iter().filter(|e| Some(&e.account_key) == key.as_ref()).cloned().collect())
}

/// The list is encrypted and can't be opened (the key is gone or changed, or the file is damaged), or it wasn't read
/// yet: what is downloaded or removed then would get lost.
pub fn unreadable() -> bool {
    with(|s| s.index.unreadable || !s.loaded)
}

/// Where the list is, and whether it was read already.
pub fn index() -> PathBuf {
    prefs::data_dir().join("downloads.json")
}

pub fn loaded() -> bool {
    with(|s| s.loaded)
}

/// What the keyring didn't answer for is read or saved again: this list, and what "Music on this phone" keeps.
/// True: it still doesn't.
fn again() -> bool {
    let waits = || with(|s| s.index.silent || s.index.unsaved());
    if !waits() && !crate::api::local::waits() {
        return false;
    }
    let key = keys::find(keys::DATA, false);
    if key.is_err() {
        return true;
    }
    with(|s| {
        if s.index.silent {
            load(s, &key);
        } else if s.index.unsaved() {
            save_index(s);
        }
    });
    let local = crate::api::local::again();
    emit(Event::Changed);
    local | waits()
}

/// [unreadable] only because the keyring doesn't answer: it is read again by itself, and there is nothing to start
/// empty for.
pub fn silent() -> bool {
    with(|s| s.index.silent || !s.loaded)
}

/// "Try again": reads the list once more. The keyring may show its password question again.
pub async fn retry_unreadable() {
    crate::data::guard::ask_again();
    let _ = tokio::task::spawn_blocking(|| {
        let key = keys::find(keys::DATA, false);
        with(|s| load(s, &key))
    })
    .await;
    emit(Event::Changed);
    wake();
}

/// "Start empty": the list that can't be opened is kept aside and the list starts empty.
pub async fn start_empty() {
    let _ = tokio::task::spawn_blocking(|| {
        // (What the keyring says now counts, not what it said when the button was drawn.)
        let key = keys::find(keys::DATA, false);
        with(|s| {
            load(s, &key);
            if s.index.unreadable && !s.index.silent {
                s.index.set_aside();
                load(s, &key);
            }
        })
    })
    .await;
    emit(Event::Changed);
}

/// The local file of a song fully downloaded for the account in use.
pub fn completed_file(id: &str) -> Option<PathBuf> {
    let key = accounts::active_key()?;
    let file = with(|s| s.entries.iter().find(|e| e.song.id == id && e.account_key == key && e.status == Status::Done).and_then(|e| e.file.clone()))?;
    let p = PathBuf::from(file);
    (p.exists() && is_inside(&root(), &p)).then_some(p)
}

/// Ids of finished downloads of the account in use (the small "offline" marks).
pub fn completed_ids() -> std::collections::HashSet<String> {
    let key = accounts::active_key();
    with(|s| s.entries.iter().filter(|e| Some(&e.account_key) == key.as_ref() && e.status == Status::Done).map(|e| e.song.id.clone()).collect())
}

/// Something is queued or downloading, for any account.
pub fn busy() -> bool {
    with(|s| s.entries.iter().any(|e| matches!(e.status, Status::Queued | Status::Running)))
}

/// Bytes of finished downloads of the account in use.
pub fn used_bytes() -> i64 {
    for_active().iter().filter(|e| e.status == Status::Done).map(|e| e.bytes).sum()
}

/// Bytes of finished downloads of every account (what the space limit counts).
pub fn used_bytes_all() -> i64 {
    with(|s| s.entries.iter().filter(|e| e.status == Status::Done).map(|e| e.bytes).sum())
}

fn toast(text: &str) {
    if let Some(w) = crate::ui::window::Window::current() {
        w.toast(text);
    }
}

/// Queues `songs` for the account in use.
pub fn enqueue(songs: &[Song]) {
    if unreadable() {
        toast(t("Your download list can't be opened, so nothing new can be downloaded. Open Downloads to see what you can do."));
        return;
    }
    let Some(session) = accounts::active() else { return };
    let key = session.account.key();
    let mut seen = std::collections::HashSet::new();
    let fresh: Vec<Song> = with(|s| songs.iter().filter(|x| seen.insert(x.id.clone())).filter(|x| !s.entries.iter().any(|e| e.song.id == x.id && e.account_key == key && e.status != Status::Failed)).cloned().collect());
    if fresh.is_empty() {
        return;
    }
    with(|s| {
        s.clients.insert(key.clone(), session.client.clone());
        s.entries.retain(|e| !(e.account_key == key && fresh.iter().any(|x| x.id == e.song.id)));
        for x in &fresh {
            s.attempts.remove(&(key.clone(), x.id.clone()));
            s.entries.push(Entry { song: x.clone(), account_key: key.clone(), ..Default::default() });
        }
        save_index(s);
    });
    set_autostart(true);
    emit(Event::Changed);
    wake();
}

pub fn retry(id: &str) {
    if let Some(e) = for_active().into_iter().find(|e| e.song.id == id) {
        enqueue(&[e.song]);
    }
}

fn account_dir(key: &str) -> PathBuf {
    root().join(&crate::api::md5_hex(key)[..12])
}

fn base_name(id: &str) -> String {
    crate::api::sha256_hex(id)[..32].to_string()
}

/// Removes these songs' downloads (and half-finished parts) for the account in use.
pub fn remove(ids: &[String]) {
    if unreadable() {
        return;
    }
    let Some(key) = accounts::active_key() else { return };
    with(|s| {
        if let Some((k, id, h)) = &s.current {
            if *k == key && ids.contains(id) {
                h.abort();
            }
        }
        let gone: Vec<Entry> = s.entries.iter().filter(|e| e.account_key == key && ids.contains(&e.song.id)).cloned().collect();
        for e in gone {
            if let Some(p) = e.file.as_ref().map(PathBuf::from).filter(|p| is_inside(&root(), p)) {
                let _ = std::fs::remove_file(p);
            }
        }
        let dir = account_dir(&key);
        let names: Vec<String> = ids.iter().map(|i| format!("{}.", base_name(i))).collect();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for f in rd.flatten() {
                let n = f.file_name().to_string_lossy().to_string();
                if n.ends_with(".part") && names.iter().any(|x| n.starts_with(x)) {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        s.entries.retain(|e| !(e.account_key == key && ids.contains(&e.song.id)));
        save_index(s);
    });
    emit(Event::Changed);
}

pub fn remove_all() {
    let ids: Vec<String> = for_active().into_iter().map(|e| e.song.id).collect();
    remove(&ids);
}

/// True when `file` is strictly inside `dir`.
pub fn is_inside(dir: &Path, file: &Path) -> bool {
    match (dir.canonicalize(), file.canonicalize()) {
        (Ok(d), Ok(f)) => f.starts_with(&d) && f != d,
        _ => false,
    }
}

/// A file extension safe to use; anything unexpected becomes "audio".
pub fn safe_extension(raw: Option<&str>) -> String {
    raw.map(|r| r.trim().to_lowercase()).filter(|r| !r.is_empty() && r.len() <= 5 && r.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or_else(|| "audio".into())
}

/// Part-file tag for a quality: "orig", or bitrate and format ("192mp3").
pub fn part_tag(kbps: u32, format: &str) -> String {
    if kbps == 0 { "orig".into() } else { format!("{kbps}{}", safe_extension(Some(format))) }
}

/// True when the server continued where the part ends (206 with a Content-Range from `have`).
pub fn resume_accepted(code: u16, content_range: Option<&str>, have: i64) -> bool {
    if code != 206 {
        return false;
    }
    let Some(cr) = content_range else { return false };
    let Some(rest) = cr.trim().strip_prefix("bytes") else { return false };
    let start = rest.trim().split('-').next().and_then(|x| x.trim().parse::<i64>().ok());
    start == Some(have)
}

/// Size to expect: the file's size for originals, bitrate × length for conversions, 0 when unknown.
pub fn expected_bytes(song: &Song, kbps: u32) -> i64 {
    if kbps == 0 {
        song.size.unwrap_or(0)
    } else {
        song.duration.map(|d| kbps as i64 * 1000 / 8 * d).unwrap_or(0)
    }
}

/// True when `expected` bytes don't fit next to `used` under `limit` (0 = no limit).
pub fn exceeds_limit(used: i64, expected: i64, limit: i64) -> bool {
    limit > 0 && used + expected > limit
}

fn format_limit(mb: u32) -> String {
    if mb >= 1024 && mb % 1024 == 0 { f("{a0} GB", &[("a0", &(mb / 1024))]) } else { f("{a0} MB", &[("a0", &mb)]) }
}

// ---------------------------------------------------------------- the queue

fn client_for_key(key: &str) -> Option<Client> {
    if let Some(c) = with(|s| s.clients.get(key).cloned()) {
        return Some(c);
    }
    let acc = accounts::list().into_iter().find(|a| a.key() == key)?;
    let c = accounts::client_for(&acc)?;
    with(|s| s.clients.insert(key.to_string(), c.clone()));
    Some(c)
}

fn set(key: &str, id: &str, persist: bool, f: impl FnOnce(&mut Entry)) {
    with(|s| {
        if let Some(e) = s.entries.iter_mut().find(|e| e.song.id == id && e.account_key == key) {
            f(e);
            if persist {
                save_index(s);
            }
        }
    });
}

fn fail(e: &Entry, msg: String) {
    set(&e.account_key, &e.song.id, true, |x| {
        x.status = Status::Failed;
        x.error = Some(msg);
    });
    emit(Event::Changed);
}

async fn worker() {
    let notify = WAKE.get_or_init(tokio::sync::Notify::new);
    let mut was_busy = false;
    loop {
        let waits = tokio::task::spawn_blocking(again).await.unwrap_or(false);
        let next = with(|s| {
            if !s.loaded || s.index.unreadable {
                return None;
            }
            let now = Instant::now();
            s.entries.iter().find(|e| e.status == Status::Queued && s.attempts.get(&(e.account_key.clone(), e.song.id.clone())).is_none_or(|(_, at)| *at <= now)).cloned()
        });
        let any_queued = busy();
        if let Some(entry) = next {
            was_busy = true;
            let wifi_only = prefs::read_fresh().download_wifi_only;
            let net = tokio::task::spawn_blocking(network::state).await.unwrap_or(Net::Unmetered);
            let local = crate::api::local::is_local(entry.account_key.split('|').next().unwrap_or(""));
            let blocked = !local && (net == Net::Offline || (wifi_only && net == Net::Metered));
            if !blocked {
                if !accounts::list().iter().any(|a| a.key() == entry.account_key) {
                    fail(&entry, t("Sign in to this server to download").into());
                    continue;
                }
                match client_for_key(&entry.account_key) {
                    // NaviCtrl restarted with the app lock on: the password stays sealed until you unlock.
                    None if lock::enabled() && !lock::is_open() => {}
                    None => {
                        fail(&entry, t("Sign in to this server to download").into());
                        continue;
                    }
                    Some(client) => {
                        run_one(entry, client).await;
                        continue;
                    }
                }
            }
        } else if was_busy && !any_queued {
            was_busy = false;
            with(|s| s.clients.clear());
            emit(Event::Idle);
        }
        let _ = tokio::time::timeout(Duration::from_secs(if waits { 5 } else if any_queued { 20 } else { 120 }), notify.notified()).await;
    }
}

enum Outcome {
    Fail(String),
    Retry(String),
}

async fn run_one(entry: Entry, client: Client) {
    let (key, id) = (entry.account_key.clone(), entry.song.id.clone());
    set(&key, &id, true, |e| {
        e.status = Status::Running;
        e.error = None;
        e.progress = 0.0;
    });
    emit(Event::Changed);
    let e2 = entry.clone();
    let task = tokio::spawn(async move { fetch(&e2, &client).await });
    with(|s| s.current = Some((key.clone(), id.clone(), task.abort_handle())));
    let r = task.await;
    with(|s| s.current = None);
    match r {
        Err(_) => {}
        Ok(Ok(())) => {
            with(|s| s.attempts.remove(&(key.clone(), id.clone())));
        }
        Ok(Err(Outcome::Fail(msg))) => fail(&entry, msg),
        Ok(Err(Outcome::Retry(msg))) => {
            let tries = with(|s| {
                let a = s.attempts.entry((key.clone(), id.clone())).or_insert((0, Instant::now()));
                a.0 += 1;
                a.1 = Instant::now() + Duration::from_secs(15 * (1u64 << a.0.min(5)));
                a.0
            });
            if tries >= MAX_ATTEMPTS {
                fail(&entry, msg);
            } else {
                set(&key, &id, true, |e| {
                    e.status = Status::Queued;
                    e.error = None;
                });
            }
        }
    }
    emit(Event::Changed);
}

async fn fetch(entry: &Entry, client: &Client) -> Result<(), Outcome> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let song = &entry.song;
    let (key, id) = (entry.account_key.as_str(), song.id.as_str());
    // The settings as stored: a download may start the app cold, before anything else read them.
    let p = prefs::read_fresh();
    let local = client.is_local();
    let kbps = if local { 0 } else { p.download_bitrate };
    let format = prefs::format_param(&p.download_format);
    let ext = safe_extension(if kbps > 0 { Some(format) } else { song.suffix.as_deref() });
    let dir = account_dir(key);
    let _ = std::fs::create_dir_all(&dir);
    let name = base_name(id);
    let target = dir.join(format!("{name}.{ext}"));
    // The part names the quality, so a part saved at another quality is never continued.
    let part = dir.join(format!("{name}.{}.part", part_tag(kbps, format)));
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for f in rd.flatten() {
            let n = f.file_name().to_string_lossy().to_string();
            if n.starts_with(&format!("{name}.")) && n.ends_with(".part") && f.path() != part {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    let limit = p.download_limit_mb as i64 * MB;
    let others = used_bytes_all();
    let limit_msg = || f("Not enough room: downloads may use {a0} (Settings > Downloads)", &[("a0", &format_limit(p.download_limit_mb))]);
    if exceeds_limit(others, expected_bytes(song, kbps), limit) {
        return Err(Outcome::Fail(limit_msg()));
    }
    let save_failed = || Outcome::Fail(t("Invalid file name").into());
    if local {
        // Music on this phone: the file is copied as it is.
        let src = crate::api::local::file_path(id).ok_or_else(|| Outcome::Fail(t("Not found").into()))?;
        let (s2, p2) = (src.clone(), part.clone());
        tokio::task::spawn_blocking(move || std::fs::copy(s2, p2)).await.map_err(|_| save_failed())?.map_err(|_| save_failed())?;
    } else {
        let url = if kbps > 0 { client.stream_url(id, kbps, format) } else { client.download_url(id) };
        let mut have = std::fs::metadata(&part).map(|m| m.len() as i64).unwrap_or(0);
        let mut req = crate::api::http().get(&url);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let resp = req.send().await.map_err(|e| Outcome::Retry(crate::ui::util::humanize(&e.into())))?;
        let code = resp.status().as_u16();
        if code == 416 {
            let _ = std::fs::remove_file(&part);
            return Err(Outcome::Retry(f("Server error {a0}", &[("a0", &code)])));
        }
        if !resp.status().is_success() {
            return Err(Outcome::Fail(f("Server error {a0}", &[("a0", &code)])));
        }
        let append = have > 0 && resume_accepted(code, resp.headers().get("Content-Range").and_then(|h| h.to_str().ok()), have);
        if !append {
            have = 0;
        }
        let total = resp.content_length().map(|l| l as i64 + have).filter(|l| *l > 0).or(if kbps == 0 { song.size } else { None }).unwrap_or(-1);
        let mut file = tokio::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(&part).await.map_err(|_| save_failed())?;
        let mut read = have;
        let mut last = 0i64;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| Outcome::Retry(crate::ui::util::humanize(&e.into())))?;
            file.write_all(&chunk).await.map_err(|_| save_failed())?;
            read += chunk.len() as i64;
            if limit > 0 && others + read > limit {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(Outcome::Fail(limit_msg()));
            }
            if read - last > 256 * 1024 {
                last = read;
                let pr = if total > 0 { (read as f64 / total as f64).clamp(0.0, 1.0) } else { 0.0 };
                set(key, id, false, |e| e.progress = pr);
                emit(Event::Changed);
            }
        }
        file.flush().await.map_err(|_| save_failed())?;
    }
    if std::fs::rename(&part, &target).is_err() {
        return Err(save_failed());
    }
    let size = std::fs::metadata(&target).map(|m| m.len() as i64).unwrap_or(0);
    let path = target.to_string_lossy().to_string();
    set(key, id, true, |e| {
        e.status = Status::Done;
        e.progress = 1.0;
        e.file = Some(path);
        e.bytes = size;
        e.error = None;
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(safe_extension(Some("FLAC")), "flac");
        assert_eq!(safe_extension(Some("../x")), "audio");
        assert_eq!(part_tag(192, "mp3"), "192mp3");
        assert!(resume_accepted(206, Some("bytes 100-199/200"), 100));
        assert!(!resume_accepted(200, Some("bytes 100-199/200"), 100));
        let s = Song { duration: Some(100), size: Some(5000), ..Default::default() };
        assert_eq!(expected_bytes(&s, 0), 5000);
        assert_eq!(expected_bytes(&s, 128), 1_600_000);
        assert!(exceeds_limit(10, 5, 12));
        assert!(!exceeds_limit(10, 5, 0));
    }
}
