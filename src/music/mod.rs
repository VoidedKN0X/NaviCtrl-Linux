// SPDX-License-Identifier: GPL-3.0-only
//! Music (MusicController.kt, MusicService.kt): background playback with a queue, endless queues
//! (Shuffle all, the Songs tab), shuffle and repeat, the sleep timer, gapless playback, crossfade,
//! ReplayGain, both equalizers, scrobbling, the saved queue and play queue sync between devices,
//! and media controls for Phosh's lock screen, quick settings and Bluetooth through MPRIS.
//!
//! One GStreamer playbin (audio only) plays the queue; the next song is handed over just before the
//! current one ends, so albums play without gaps. Songs come from a download, the file itself
//! (music on this phone) or a stream through the playback cache. Music keeps its own copy of the
//! sign-in, so it carries on while NaviCtrl is locked.

pub mod cache;
pub mod dsp;
mod hand;
mod place;
mod finger;
mod mpris;
pub mod radio;
mod ui;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use gst::prelude::*;
use gtk::glib;
use serde::{Deserialize, Serialize};

use crate::api::Client;
use crate::api::models::{PlayQueue, RadioStation, Song, SongSort};
use crate::data::sealed::{Read, Sealed};
use crate::data::{accounts, downloads, network, prefs};
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::window::Window;
use hand::Hand;

pub use ui::{mini_height, mini_player, open_now_playing, open_panel};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// One song in the queue.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Unique in this queue (the same song can be in it twice).
    pub key: u64,
    pub song: Song,
}

/// What the screens show (MusicState).
#[derive(Clone, Debug, Default)]
pub struct State {
    pub current: Option<Song>,
    pub playing: bool,
    pub buffering: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub queue: Vec<Entry>,
    pub index: usize,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// The queue tops itself up (Shuffle all, the Songs tab).
    pub endless: bool,
    /// When the sleep timer pauses (ms since 1970).
    pub sleep_at_ms: Option<i64>,
    pub sleep_end_of_track: bool,
    pub volume: i32,
    pub muted: bool,
}

impl State {
    pub fn has_media(&self) -> bool {
        self.current.is_some()
    }
    /// A radio station plays: live, nothing to seek in, no lyrics or rating.
    pub fn on_radio(&self) -> bool {
        self.current.as_ref().is_some_and(Song::is_radio)
    }
    pub fn item_id(&self) -> Option<String> {
        self.current.as_ref().map(|s| s.id.clone())
    }
}

/// Where more songs come from when the queue runs low.
#[derive(Clone)]
enum More {
    Random,
    SongList { sort: SongSort, asc: bool, next: usize, total: usize },
}

struct Music {
    playbin: gst::Element,
    /// Tells playbin what to do (never from here: it can hang).
    hand: Hand,
    _bus: gst::bus::BusWatchGuard,
    queue: Vec<Entry>,
    /// The order before shuffling, to go back to.
    original: Option<Vec<Entry>>,
    index: usize,
    repeat: Repeat,
    client: Client,
    account_key: String,
    /// Wanted: playing (vs paused).
    playing: bool,
    buffering: bool,
    ended: bool,
    more: Option<More>,
    extending: bool,
    tick: Option<glib::SourceId>,
    // Scrobbling of the current song.
    scrobble_id: Option<String>,
    listened_ms: i64,
    submitted: bool,
    // Loudness: ReplayGain (linear) and whether the song fades in.
    rg_gain: f32,
    fade_in: bool,
    /// Position to go to once the song is loaded (a restored queue).
    pending_seek: Option<i64>,
    preload: Option<(String, tokio::task::AbortHandle)>,
    /// When it was paused (a station is tuned in again after a while).
    paused_at: i64,
    /// Songs that couldn't be played one after the other: the first one's place in the queue, and how many.
    failed: Option<(usize, u32)>,
}

impl Music {
    fn current(&self) -> Option<&Song> {
        self.queue.get(self.index).map(|e| &e.song)
    }
    /// What comes after the current item. A station on its own has nothing after it, also on repeat.
    fn after(&self, repeat: Repeat) -> Option<usize> {
        if self.queue.len() == 1 && self.queue[0].song.is_radio() {
            return None;
        }
        next_index(self.index, self.queue.len(), repeat)
    }
}

/// A radio station is what plays (or is paused).
pub fn on_radio() -> bool {
    with(|m| m.current().is_some_and(Song::is_radio)).unwrap_or(false)
}

type Watcher = (glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn(&State)>);

thread_local! {
    static M: RefCell<Option<Music>> = const { RefCell::new(None) };
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
    static SLEEP: RefCell<Option<(i64, glib::SourceId)>> = const { RefCell::new(None) };
    static PAUSE_AFTER_TRACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SAVE_SOON: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static SYNC: RefCell<Sync> = RefCell::new(Sync::default());
}

/// Play queue sync between devices (savePlayQueue / getPlayQueue).
#[derive(Default)]
struct Sync {
    /// Something was played or changed in this app session, so the server's copy should follow.
    touched: bool,
    /// The server's queue was checked (and any offer answered); until then this phone doesn't overwrite it.
    checked_for: Option<String>,
    start_check_for: Option<String>,
    last_synced: Option<(Vec<String>, usize, i64)>,
    offer: Option<Offer>,
}

/// A queue saved on the server by another device or app that differs from what's here.
#[derive(Clone, Debug)]
pub struct Offer {
    pub account_key: String,
    pub queue: PlayQueue,
    pub index: usize,
    pub current: Song,
}

/// Music is loaded and not finished (playing, or paused with a queue).
static RUNNING: AtomicBool = AtomicBool::new(false);
/// The next song's address, handed to playbin just before the current one ends.
static NEXT_URI: Mutex<Option<String>> = Mutex::new(None);
/// playbin moved on to NEXT_URI by itself.
static ADVANCED: AtomicBool = AtomicBool::new(false);
static KEYS: AtomicU64 = AtomicU64::new(1);

const PERIODIC_SAVE_MS: i64 = 5 * 60_000;
/// A station paused for longer than this is tuned in again when you go on.
const RADIO_STALE_MS: i64 = 5_000;
/// After this many songs in a row that can't be played it stops instead of trying the next.
const FAILS: u32 = 3;

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn toast(text: &str) {
    if let Some(w) = Window::current() {
        w.toast(text);
    }
}

fn with<T>(f: impl FnOnce(&mut Music) -> T) -> Option<T> {
    M.with(|m| m.borrow_mut().as_mut().map(f))
}

fn set_running(on: bool) {
    let was = RUNNING.swap(on, Ordering::SeqCst);
    if was && !on {
        // With the app locked, the sign-in was only kept in memory for playback.
        accounts::media_stopped();
    }
}

fn entry(song: Song) -> Entry {
    Entry { key: KEYS.fetch_add(1, Ordering::SeqCst), song }
}

/// How this phone signs the queues it saves, so other devices can say where a queue came from.
pub fn device_name() -> String {
    let model = std::fs::read_to_string("/sys/firmware/devicetree/base/model")
        .or_else(|_| std::fs::read_to_string("/sys/devices/virtual/dmi/id/product_name"))
        .map(|s| s.trim_matches(|c: char| c.is_whitespace() || c == '\0').to_string())
        .unwrap_or_default();
    let model = if model.is_empty() { "Linux".to_string() } else { model.chars().take(40).collect() };
    format!("{} ({model})", crate::api::CLIENT_NAME)
}

// ---------------------------------------------------------------- the pipeline

fn new_playbin() -> Option<gst::Element> {
    // Set up with the first song, not before the app's first window (16 ms on the phone).
    gst::init().ok()?;
    let pb = gst::ElementFactory::make("playbin").name("navictrl-music").build().ok()?;
    // Audio only: no video window, no subtitles.
    let _ = pb.set_property_from_str("flags", "audio+soft-volume");
    if let Some(filter) = dsp::filter_bin() {
        pb.set_property("audio-filter", &filter);
    }
    pb.connect("source-setup", false, |args| {
        let src = args[1].get::<gst::Element>().ok()?;
        crate::direct::source(&src);
        if src.find_property("user-agent").is_some() {
            src.set_property("user-agent", format!("NaviCtrl/{} (Linux)", crate::api::VERSION));
        }
        None
    });
    // Gapless: the next song goes in just before this one ends.
    pb.connect("about-to-finish", false, |args| {
        let pb = args[0].get::<gst::Element>().ok()?;
        if let Some(u) = NEXT_URI.lock().ok().and_then(|mut n| n.take()) {
            pb.set_property("uri", &u);
            ADVANCED.store(true, Ordering::SeqCst);
        }
        None
    });
    Some(pb)
}

/// Makes the player for the account in use (when music first starts).
fn ensure() -> bool {
    if M.with(|m| m.borrow().is_some()) {
        return true;
    }
    let Some(session) = accounts::active() else {
        toast(t("Not signed in"));
        return false;
    };
    let Some(pb) = new_playbin() else {
        toast(t("Something went wrong"));
        return false;
    };
    let Some(hand) = Hand::new(&pb) else {
        toast(t("Something went wrong"));
        return false;
    };
    let bus = pb.bus().expect("bus");
    let Ok(guard) = bus.add_watch_local(|_, msg| {
        on_message(msg);
        glib::ControlFlow::Continue
    }) else {
        return false;
    };
    dsp::apply(&prefs::load());
    M.with(|m| {
        m.replace(Some(Music {
            playbin: pb,
            hand,
            _bus: guard,
            queue: vec![],
            original: None,
            index: 0,
            repeat: Repeat::Off,
            client: session.client,
            account_key: session.account.key(),
            playing: false,
            buffering: false,
            ended: false,
            more: None,
            extending: false,
            tick: None,
            scrobble_id: None,
            listened_ms: 0,
            submitted: false,
            rg_gain: 1.0,
            fade_in: false,
            pending_seek: None,
            preload: None,
            paused_at: 0,
            failed: None,
        }))
    });
    mpris::start();
    true
}

fn on_message(msg: &gst::Message) {
    use gst::MessageView;
    let ours = M.with(|x| x.borrow().as_ref().is_some_and(|mm| msg.src().is_some_and(|s| s == mm.playbin.upcast_ref::<gst::Object>())));
    // About the song before, which playbin still has.
    if with(|m| m.hand.between()).unwrap_or(false) && !matches!(msg.view(), MessageView::StateChanged(_)) {
        return;
    }
    match msg.view() {
        MessageView::StreamStart(_) => {
            let auto = ADVANCED.swap(false, Ordering::SeqCst);
            if auto {
                let prev = with(|m| m.queue.get(m.index).cloned()).flatten();
                with(|m| {
                    m.hand.follows();
                    if let Some(n) = next_index(m.index, m.queue.len(), m.repeat) {
                        m.index = n;
                    }
                });
                // Crossfade: a song that follows on its own fades in, unless it carries on the same album gaplessly.
                let p = prefs::load();
                let cur = with(|m| m.queue.get(m.index).cloned()).flatten();
                let fade = p.crossfade_sec > 0 && !(p.gapless && matches!((&prev, &cur), (Some(a), Some(b)) if continues_album(&a.song, &b.song)));
                with(|m| m.fade_in = fade);
            }
            track_started();
        }
        MessageView::AsyncDone(_) if ours => {
            // (It plays.)
            with(|m| m.failed = None);
            if let Some(ms) = with(|m| m.pending_seek.take()).flatten() {
                with(|m| {
                    m.hand.seek(ms);
                });
            }
            notify();
        }
        MessageView::Eos(_) => {
            // Without gapless (or after "at the end of this song"): the next song from here.
            let next = with(|m| m.after(m.repeat)).flatten();
            let pause = PAUSE_AFTER_TRACK.with(|p| p.replace(false));
            match next {
                Some(i) => {
                    load(i, !pause);
                    // Crossfade: the song that follows on its own fades in.
                    if !pause && prefs::load().crossfade_sec > 0 {
                        with(|m| m.fade_in = true);
                    }
                }
                None => {
                    with(|m| {
                        m.ended = true;
                        m.playing = false;
                        m.hand.set_state(gst::State::Paused);
                    });
                    set_running(false);
                    save_soon();
                    notify();
                }
            }
        }
        MessageView::Buffering(b) => {
            let pct = b.percent();
            tracing::debug!("music: buffering {pct}%");
            with(|m| {
                // Pause only when the buffer runs (nearly) dry, and carry on once it's full again,
                // so a small dip doesn't stutter.
                if pct < 100 && (m.buffering || pct < 10) {
                    if !m.buffering && m.playing {
                        m.hand.set_state(gst::State::Paused);
                    }
                    m.buffering = true;
                } else {
                    m.buffering = false;
                    if m.playing {
                        m.hand.set_state(gst::State::Playing);
                    }
                }
            });
            notify();
        }
        MessageView::StateChanged(s) if ours => {
            tracing::debug!("music: state {:?} -> {:?}", s.old(), s.current());
            if s.current() == gst::State::Playing || s.old() == gst::State::Playing {
                notify();
            }
        }
        MessageView::Tag(t) => {
            // What a station says is on now, in its stream. It becomes the second line everywhere.
            let Some(line) = t.tags().get::<gst::tags::Title>().map(|v| radio::on_air(v.get())) else { return };
            let new = with(|m| {
                let i = m.index;
                let Some(s) = m.queue.get_mut(i).map(|e| &mut e.song).filter(|s| s.is_radio()) else { return false };
                let new = s.artist != line;
                s.artist = line;
                new
            });
            if new == Some(true) {
                notify();
            }
        }
        MessageView::Error(e) => {
            tracing::warn!("music: {}", crate::api::redact(&e.error().to_string()));
            toast(t("Couldn't load this"));
            // Skip a song that can't be played; stop at the end of the queue.
            let cur = with(|m| m.index).unwrap_or(0);
            let next = with(|m| m.after(if m.repeat == Repeat::One { Repeat::Off } else { m.repeat })).flatten();
            // (It was about the song that would have followed.)
            let ahead = ADVANCED.swap(false, Ordering::SeqCst);
            let (first, n) = with(|m| {
                let (first, n) = m.failed.unwrap_or((next.filter(|_| ahead).unwrap_or(cur), 0));
                m.failed = Some((first, n + 1));
                (first, n + 1)
            })
            .unwrap_or((cur, 1));
            match next {
                // One after the other: it isn't the songs, it's the server or the connection. Without this the whole
                // queue ran by in a few seconds.
                Some(i) if i != cur && n < FAILS => load(i, true),
                _ => {
                    with(|m| {
                        m.failed = None;
                        // Playing goes on where it stopped.
                        m.index = first.min(m.queue.len().saturating_sub(1));
                        m.playing = false;
                        m.ended = true;
                        m.hand.set_state(gst::State::Ready);
                    });
                    set_running(false);
                    notify();
                }
            }
        }
        _ => {}
    }
}

fn next_index(index: usize, len: usize, repeat: Repeat) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match repeat {
        Repeat::One => Some(index),
        _ if index + 1 < len => Some(index + 1),
        Repeat::All => Some(0),
        Repeat::Off => None,
    }
}

/// `b` is the next song of `a`'s album (by track and disc number when the songs have them).
fn continues_album(a: &Song, b: &Song) -> bool {
    let (Some(x), Some(y)) = (a.album_id.as_deref().filter(|s| !s.is_empty()), b.album_id.as_deref()) else { return false };
    if x != y {
        return false;
    }
    let (Some(ta), Some(tb)) = (a.track, b.track) else { return true };
    let (da, db) = (a.disc_number.unwrap_or(1), b.disc_number.unwrap_or(1));
    (db == da && tb == ta + 1) || (db == da + 1 && tb == 1)
}

/// What GStreamer opens for `song`: a download, the file on this phone, or a stream (through the cache).
fn uri_for(client: &Client, account_key: &str, song: &Song) -> String {
    // A station: straight from the broadcaster, never through the cache (a live stream has no end to keep).
    if let Some(u) = &song.radio_url {
        return u.clone();
    }
    if let Some(p) = downloads::completed_file(&song.id) {
        return glib::filename_to_uri(&p, None).map(|u| u.to_string()).unwrap_or_default();
    }
    if client.is_local() {
        return crate::api::local::known_path(&song.id).and_then(|p| glib::filename_to_uri(&p, None).ok()).map(|u| u.to_string()).unwrap_or_default();
    }
    let p = prefs::load();
    let kbps = if network::state() == network::Net::Metered { p.mobile_bitrate } else { p.wifi_bitrate };
    let format = prefs::format_param(&p.format);
    let url = client.stream_url(&song.id, kbps, format);
    let quality = if kbps > 0 { format!("{kbps}{format}") } else { "raw".into() };
    cache::uri_for(&url, account_key, &song.id, &quality)
}

/// What playbin gets after the current song (gapless), from the queue, index and repeat mode.
fn update_next() {
    let gapless = prefs::load().gapless;
    let pause = PAUSE_AFTER_TRACK.with(|p| p.get());
    let next = with(|m| m.after(m.repeat).and_then(|i| m.queue.get(i)).map(|e| (m.client.clone(), m.account_key.clone(), e.song.clone()))).flatten();
    *NEXT_URI.lock().unwrap() = if gapless && !pause { next.map(|(c, k, s)| uri_for(&c, &k, &s)) } else { None };
}

/// Plays the queue's song at `index` from the start.
fn load(index: usize, play: bool) {
    load_at(index, play, 0);
}

fn load_at(index: usize, play: bool, position_ms: i64) {
    let target = with(|m| m.queue.get(index).map(|e| (m.client.clone(), m.account_key.clone(), e.song.clone()))).flatten();
    let Some((client, key, song)) = target else { return };
    let uri = uri_for(&client, &key, &song);
    tracing::debug!("music: load {} via {}", song.id, uri.split(':').next().unwrap_or(""));
    with(|m| {
        m.index = index;
        m.ended = false;
        m.playing = play;
        m.buffering = false;
        m.fade_in = false;
        m.pending_seek = if position_ms > 0 { Some(position_ms) } else { None };
        m.hand.load(uri, if play { gst::State::Playing } else { gst::State::Paused });
    });
    ADVANCED.store(false, Ordering::SeqCst);
    set_running(true);
    update_next();
    start_tick();
    maybe_extend();
    save_soon();
    notify();
}

/// A new song started: "now playing" for the server, its loudness, and the queue topped up.
fn track_started() {
    let cur = with(|m| m.queue.get(m.index).map(|e| e.song.clone())).flatten();
    with(|m| {
        m.scrobble_id = cur.as_ref().filter(|s| !s.is_radio()).map(|s| s.id.clone());
        m.listened_ms = 0;
        m.submitted = false;
    });
    if let Some(s) = cur.as_ref().filter(|s| !s.is_radio()) {
        scrobble(&s.id, false);
    }
    update_gain();
    update_next();
    maybe_extend();
    save_soon();
    notify();
}

fn scrobble(id: &str, submission: bool) {
    let Some(client) = with(|m| m.client.clone()) else { return };
    let id = id.to_string();
    rt::rt().spawn(async move {
        // The stored setting: music can start before anything else read it.
        if !prefs::read_fresh().scrobble {
            return;
        }
        let _ = client.scrobble(&id, submission).await;
    });
}

/// ReplayGain for the current song, as a gain in the player's own filters.
fn update_gain() {
    let p = prefs::load();
    let song = with(|m| m.queue.get(m.index).map(|e| e.song.clone())).flatten();
    let mut db: Option<f64> = None;
    if p.replay_gain != "OFF" {
        if let Some(rg) = song.as_ref().and_then(|s| s.replay_gain.clone()) {
            let album = p.replay_gain == "ALBUM";
            let gain = if album { rg.album_gain.or(rg.track_gain) } else { rg.track_gain.or(rg.album_gain) };
            let peak = if album { rg.album_peak.or(rg.track_peak) } else { rg.track_peak.or(rg.album_peak) };
            // Songs without ReplayGain keep their own loudness, unless the server suggests a fallback gain.
            db = gain.or(rg.fallback_gain).map(|g| g + p.replay_gain_preamp as f64);
            if let (Some(d), true, Some(pk)) = (db, p.prevent_clipping, peak.filter(|x| *x > 0.0)) {
                db = Some(d.min(-20.0 * pk.log10()));
            }
        }
    }
    let d = db.unwrap_or(0.0).clamp(-30.0, 15.0);
    with(|m| m.rg_gain = 10f64.powf(d / 20.0) as f32);
    apply_volume();
}

/// Crossfade: 1 normally, down to 0 over the last seconds of a song and back up at the next.
fn fade_factor() -> f32 {
    let p = prefs::load();
    let fade_ms = p.crossfade_sec as i64 * 1000;
    if fade_ms <= 0 {
        with(|m| m.fade_in = false);
        return 1.0;
    }
    let pos = position_ms();
    let dur = duration_ms();
    let mut f = 1.0f32;
    let into_next = with(|m| {
        if m.repeat == Repeat::One {
            return false;
        }
        let Some(n) = next_index(m.index, m.queue.len(), m.repeat) else { return false };
        let (Some(a), Some(b)) = (m.queue.get(m.index), m.queue.get(n)) else { return false };
        !(p.gapless && continues_album(&a.song, &b.song))
    })
    .unwrap_or(false);
    if dur > fade_ms * 2 && into_next {
        let remaining = dur - pos;
        if remaining < fade_ms {
            f = (remaining as f32 / fade_ms as f32).clamp(0.0, 1.0);
        }
    }
    if with(|m| m.fade_in).unwrap_or(false) {
        if pos >= fade_ms {
            with(|m| m.fade_in = false);
        } else {
            f = f.min((pos as f32 / fade_ms as f32).clamp(0.0, 1.0));
        }
    }
    f
}

fn apply_volume() {
    let rg = with(|m| m.rg_gain).unwrap_or(1.0);
    dsp::set_gain(rg * fade_factor());
}

/// The current play position in milliseconds. (Never asked of the player here: a sound service that hangs would hold
/// the whole app.)
pub fn position_ms() -> i64 {
    with(|m| m.hand.place.position(m.playing && !m.buffering && !m.ended)).flatten().unwrap_or(0)
}

fn duration_ms() -> i64 {
    with(|m| {
        // (Live: what GStreamer guesses from the bit rate means nothing.)
        if m.current().is_some_and(Song::is_radio) {
            return None;
        }
        m.hand
            .place
            .duration()
            .or_else(|| m.queue.get(m.index).and_then(|e| e.song.duration).map(|s| s * 1000))
    })
    .flatten()
    .unwrap_or(0)
}

/// Twice a second while music is loaded: the position for the screens, the crossfade ramp,
/// listening time for scrobbles, the periodic save and the next song's preload.
fn start_tick() {
    if with(|m| m.tick.is_some()).unwrap_or(true) {
        return;
    }
    let last_second = Rc::new(std::cell::Cell::new(now_ms()));
    let last_notify = Rc::new(std::cell::Cell::new(now_ms()));
    let last_save = Rc::new(std::cell::Cell::new(now_ms()));
    let id = glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
        // Paused or stopped: no ticking (it woke the phone 10 times a second while paused);
        // playing again starts it again.
        if !RUNNING.load(Ordering::SeqCst) || M.with(|m| m.borrow().is_none()) || !with(|m| m.playing).unwrap_or(false) {
            with(|m| m.tick = None);
            return glib::ControlFlow::Break;
        }
        let playing = with(|m| m.playing && !m.ended && !m.buffering).unwrap_or(false);
        if playing {
            apply_volume();
            let now = now_ms();
            // The position for the screens twice a second, only while NaviCtrl is on screen.
            if now - last_notify.get() >= 500 && crate::is_foreground() {
                last_notify.set(now);
                notify();
            }
            if now - last_second.get() >= 1000 {
                last_second.set(now);
                // (Not while it waits for the first sound.)
                if position_ms() > 0 {
                    count_listening();
                }
                preload_next();
                if now - last_save.get() >= PERIODIC_SAVE_MS {
                    last_save.set(now);
                    save_soon();
                }
            }
        }
        glib::ControlFlow::Continue
    });
    with(|m| m.tick = Some(id));
}

/// Real listening time; submitted at half the song or four minutes.
fn count_listening() {
    let dur = duration_ms();
    let due = with(|m| {
        m.listened_ms += 1000;
        let id = m.scrobble_id.clone()?;
        if !m.submitted && dur > 30_000 && m.listened_ms >= (dur / 2).min(240_000) {
            m.submitted = true;
            return Some(id);
        }
        None
    })
    .flatten();
    if let Some(id) = due {
        scrobble(&id, true);
    }
}

/// "Load the next song ahead on mobile data": the whole next stream goes into the playback cache.
fn preload_next() {
    let p = prefs::load();
    let want = with(|m| {
        if !p.preload_mobile || !cache::enabled() || m.repeat == Repeat::One || m.client.is_local() {
            return None;
        }
        let n = next_index(m.index, m.queue.len(), m.repeat)?;
        let song = m.queue.get(n)?.song.clone();
        if song.is_radio() || downloads::completed_file(&song.id).is_some() {
            return None;
        }
        Some((m.client.clone(), m.account_key.clone(), song))
    })
    .flatten()
    .filter(|_| network::state() == network::Net::Metered);
    let Some((client, key, song)) = want else {
        if let Some((_, h)) = with(|m| m.preload.take()).flatten() {
            h.abort();
        }
        return;
    };
    let kbps = p.mobile_bitrate;
    let format = prefs::format_param(&p.format);
    let quality = if kbps > 0 { format!("{kbps}{format}") } else { "raw".into() };
    let name = cache::name_for(&key, &song.id, &quality);
    if with(|m| m.preload.as_ref().is_some_and(|(n, _)| *n == name)).unwrap_or(false) {
        return;
    }
    if let Some((_, h)) = with(|m| m.preload.take()).flatten() {
        h.abort();
    }
    let url = client.stream_url(&song.id, kbps, format);
    let h = rt::rt().spawn(cache::preload(url, name.clone()));
    with(|m| m.preload = Some((name, h.abort_handle())));
}

// ---------------------------------------------------------------- state for the screens

pub fn state() -> State {
    let pos = position_ms();
    let dur = duration_ms();
    let sleep_at = SLEEP.with(|s| s.borrow().as_ref().map(|(at, _)| *at));
    let pause = PAUSE_AFTER_TRACK.with(|p| p.get());
    M.with(|m| {
        let m = m.borrow();
        let Some(m) = m.as_ref() else { return State { sleep_at_ms: sleep_at, sleep_end_of_track: pause, ..Default::default() } };
        State {
            current: m.queue.get(m.index).map(|e| e.song.clone()),
            playing: m.playing && !m.ended,
            buffering: m.buffering,
            position_ms: pos,
            duration_ms: dur,
            queue: m.queue.clone(),
            index: m.index,
            shuffle: m.original.is_some(),
            repeat: m.repeat,
            endless: m.more.is_some(),
            sleep_at_ms: sleep_at,
            sleep_end_of_track: pause,
            volume: m.hand.volume().0,
            muted: m.hand.volume().1,
        }
    })
}

/// Calls `f` after every change (and every second while playing) while `owner` is alive.
pub fn watch(owner: &impl IsA<gtk::Widget>, f: impl Fn(&State) + 'static) {
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    // The owner keeps `f` (it goes with the owner's screen, release.rs); the list only a weak reference.
    let f: Rc<dyn Fn(&State)> = Rc::new(f);
    let f = crate::ui::release::tie(owner, f);
    WATCHERS.with(|w| w.borrow_mut().push((weak, f)));
}

/// Tells the screens again (a countdown on screen moved on).
pub fn notify_soon() {
    notify();
}

fn notify() {
    let s = state();
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f(&s);
    }
    mpris::update(&s);
}

/// Artwork of a song in the queue, through the music's own sign-in (also while locked).
pub fn art_url(song: &Song, size: u32) -> Option<String> {
    with(|m| m.client.cover_art_url(song.cover_art.as_deref(), size)).flatten().or_else(|| accounts::client().and_then(|c| c.cover_art_url(song.cover_art.as_deref(), size)))
}

/// The id of the song playing, if any.
pub fn current_id() -> Option<String> {
    with(|m| m.queue.get(m.index).map(|e| e.song.id.clone())).flatten()
}

// ---------------------------------------------------------------- starting playback

fn shuffled<T>(mut v: Vec<T>) -> Vec<T> {
    use rand::seq::SliceRandom;
    v.shuffle(&mut rand::thread_rng());
    v
}

/// Replaces the queue and plays from `start`. `shuffle` mixes the songs first; `more` keeps it topped up.
fn start_queue(songs: Vec<Song>, start: usize, shuffle: bool, more: Option<More>) {
    if songs.is_empty() || !ensure() {
        return;
    }
    with(|m| {
        // A queue started now uses the sign-in in use now.
        if let Some(s) = accounts::active() {
            m.client = s.client;
            m.account_key = s.account.key();
        }
        let list: Vec<Entry> = songs.into_iter().map(entry).collect();
        if shuffle {
            m.original = Some(list.clone());
            m.queue = shuffled(list);
            m.index = 0;
        } else {
            m.original = None;
            m.index = start.min(list.len() - 1);
            m.queue = list;
        }
        m.more = more;
    });
    SYNC.with(|s| s.borrow_mut().touched = true);
    let i = with(|m| m.index).unwrap_or(0);
    load(i, true);
}

/// Fetches on Tokio, then runs `then` on the main loop; errors become a toast.
fn fetch<T: Send + 'static>(fut: impl std::future::Future<Output = anyhow::Result<T>> + Send + 'static, then: impl FnOnce(T) + 'static) {
    rt::spawn_local(async move {
        match rt::run(fut).await {
            Ok(v) => then(v),
            Err(e) => toast(&crate::ui::util::humanize(&e)),
        }
    });
}

/// Replaces the queue with `songs` and plays from `start`.
pub fn play(songs: Vec<Song>, start: usize) {
    start_queue(songs, start, false, None);
}

/// Tunes in to a radio station. The queue you were in is saved first, at its place: play again after
/// [stop] brings it back.
pub fn play_station(station: RadioStation) {
    let s2 = station.clone();
    fetch(async move { radio::resolve(&s2).await }, move |url| {
        let Some(url) = url else {
            toast(&f("NaviCtrl can't play {a0}: its address has no stream NaviCtrl knows.", &[("a0", &radio::name(&station))]));
            return;
        };
        if !ensure() {
            return;
        }
        save_now(true);
        with(|m| {
            m.queue = vec![entry(radio::song(&station, url))];
            m.original = None;
            m.index = 0;
            m.more = None;
        });
        load(0, true);
    });
}

/// Plays `songs` in random order.
pub fn shuffle(songs: Vec<Song>) {
    start_queue(songs, 0, true, None);
}

/// Plays the whole library in random order, topping up as it goes.
pub fn shuffle_all() {
    let Ok(client) = accounts::require() else { return toast(t("Not signed in")) };
    fetch(async move { client.random_songs(200).await }, |first| {
        if first.is_empty() {
            toast(t("Your library has no songs yet"));
        } else {
            start_queue(first, 0, false, Some(More::Random));
        }
    });
}

/// Plays the all-songs list from `index` in the chosen order, a page at a time.
pub fn play_song_list(sort: SongSort, asc: bool, index: usize) {
    let Ok(client) = accounts::require() else { return toast(t("Not signed in")) };
    fetch(async move { client.songs_page(index, 200, sort, asc).await }, move |(page, total)| {
        if page.is_empty() {
            return;
        }
        let next = index + page.len();
        start_queue(page, 0, false, Some(More::SongList { sort, asc, next, total }));
    });
}

/// A queue of songs like this one, from the server's similar-song data.
pub fn start_mix(song: Song) {
    let Ok(client) = accounts::require() else { return toast(t("Not signed in")) };
    let id = song.id.clone();
    fetch(async move { Ok(client.similar_songs(&id, 80).await.unwrap_or_default()) }, move |similar| {
        if similar.is_empty() {
            toast(t("No similar songs found. The server needs Last.fm for mixes."));
            return;
        }
        let mut q = vec![song.clone()];
        q.extend(similar.into_iter().filter(|s| s.id != song.id));
        start_queue(q, 0, false, None);
    });
}

/// Adds songs at the end of the queue (starts playing when nothing was loaded).
pub fn enqueue(songs: Vec<Song>) {
    insert(songs, false);
}

/// Adds songs right after the current one.
pub fn play_next(songs: Vec<Song>) {
    insert(songs, true);
}

fn insert(songs: Vec<Song>, next: bool) {
    if songs.is_empty() || !ensure() {
        return;
    }
    SYNC.with(|s| s.borrow_mut().touched = true);
    let n = songs.len() as i64;
    let was_empty = with(|m| m.queue.is_empty()).unwrap_or(true);
    if was_empty {
        start_queue(songs, 0, false, None);
        if !next {
            toast(&p("Added to queue", "Added {n} songs to queue", n, &[]));
        }
        return;
    }
    with(|m| {
        let new: Vec<Entry> = songs.into_iter().map(entry).collect();
        let at = if next { (m.index + 1).min(m.queue.len()) } else { m.queue.len() };
        for (k, e) in new.iter().enumerate() {
            m.queue.insert(at + k, e.clone());
        }
        if let Some(o) = m.original.as_mut() {
            o.extend(new);
        }
        if m.ended {
            m.ended = false;
        }
    });
    toast(&if next { p("Plays next", "{n} songs play next", n, &[]) } else { p("Added to queue", "Added {n} songs to queue", n, &[]) });
    update_next();
    save_soon();
    notify();
}

// ---------------------------------------------------------------- the interface the app uses

/// Music is loaded (playing, or paused with a queue).
pub fn is_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// Stops and clears the queue (the mini player goes) and forgets the saved queue.
pub fn stop() {
    // Stopping a station leaves the queue from before it for next time.
    let radio = on_radio();
    clear_player();
    if let Some(key) = accounts::active_key().filter(|_| !radio) {
        forget_saved_queue(&key);
    }
}

fn clear_player() {
    cancel_sleep();
    let m = M.with(|m| m.borrow_mut().take());
    if let Some(m) = m {
        // (The player's thread silences it: the hand goes with [m].)
        m.hand.set_state(gst::State::Null);
        if let Some(id) = m.tick {
            id.remove();
        }
        if let Some((_, h)) = m.preload {
            h.abort();
        }
    }
    *NEXT_URI.lock().unwrap() = None;
    set_running(false);
    notify();
    mpris::stop();
}

/// The account changed (switched, signed out): the old queue can't play on the new one.
pub fn reset() {
    SYNC.with(|s| *s.borrow_mut() = Sync::default());
    clear_player();
}

pub fn set_playing(playing: bool) {
    if M.with(|m| m.borrow().is_none()) {
        if playing {
            restore_queue(true);
        }
        return;
    }
    let Some(ended) = with(|m| m.ended) else { return };
    if playing && ended {
        let i = with(|m| m.index).unwrap_or(0);
        load(i, true);
        return;
    }
    // Back to a station after a pause: what is on now, not what was on when you paused.
    if playing && on_radio() && with(|m| !m.playing && now_ms() - m.paused_at > RADIO_STALE_MS).unwrap_or(false) {
        let i = with(|m| m.index).unwrap_or(0);
        load(i, true);
        return;
    }
    with(|m| {
        if m.playing && !playing {
            m.paused_at = now_ms();
        }
        m.playing = playing;
        if !m.buffering || !playing {
            m.hand.set_state(if playing { gst::State::Playing } else { gst::State::Paused });
        }
    });
    if playing {
        SYNC.with(|s| s.borrow_mut().touched = true);
        set_running(true);
        start_tick();
    } else {
        save_soon();
    }
    notify();
}

pub fn toggle() {
    match with(|m| m.playing && !m.ended) {
        Some(p) => set_playing(!p),
        None => set_playing(true),
    }
}

pub fn seek_to(ms: i64) {
    if on_radio() {
        return;
    }
    let ok = with(|m| m.hand.seek(ms));
    if ok.is_some() {
        with(|m| m.fade_in = false);
        notify();
        mpris::seeked(ms.max(0));
    }
}

pub fn next() {
    let n = with(|m| {
        if m.index + 1 < m.queue.len() {
            Some(m.index + 1)
        } else if m.repeat != Repeat::Off && !m.queue.is_empty() {
            Some(0)
        } else {
            None
        }
    })
    .flatten();
    if let Some(i) = n {
        let playing = with(|m| m.playing || m.ended).unwrap_or(true);
        load(i, playing);
    }
}

pub fn previous() {
    if position_ms() > 3000 {
        seek_to(0);
        return;
    }
    let p = with(|m| if m.index > 0 { Some(m.index - 1) } else if m.repeat == Repeat::All && !m.queue.is_empty() { Some(m.queue.len() - 1) } else { None }).flatten();
    match p {
        Some(i) => {
            let playing = with(|m| m.playing).unwrap_or(true);
            load(i, playing);
        }
        None => seek_to(0),
    }
}

/// Plays the queue's song at `index`.
pub fn skip_to(index: usize) {
    load(index, true);
}

/// Removes the queue's song at `index` (not the one playing).
pub fn remove_at(index: usize) {
    with(|m| {
        if index >= m.queue.len() || index == m.index {
            return;
        }
        let e = m.queue.remove(index);
        if index < m.index {
            m.index -= 1;
        }
        if let Some(o) = m.original.as_mut() {
            o.retain(|x| x.key != e.key);
        }
    });
    SYNC.with(|s| s.borrow_mut().touched = true);
    update_next();
    save_soon();
    notify();
}

/// Moves a song in the queue.
pub fn move_item(from: usize, to: usize) {
    with(|m| {
        if from >= m.queue.len() || to >= m.queue.len() || from == to {
            return;
        }
        let current = m.queue[m.index].key;
        let e = m.queue.remove(from);
        m.queue.insert(to, e);
        m.index = m.queue.iter().position(|x| x.key == current).unwrap_or(0);
    });
    SYNC.with(|s| s.borrow_mut().touched = true);
    update_next();
    save_soon();
    notify();
}

/// Clears everything after the current song (and stops topping up).
pub fn clear_up_next() {
    with(|m| {
        m.queue.truncate(m.index + 1);
        if let Some(o) = m.original.as_mut() {
            let keep: Vec<u64> = m.queue.iter().map(|e| e.key).collect();
            o.retain(|e| keep.contains(&e.key));
        }
        m.more = None;
    });
    update_next();
    save_soon();
    notify();
}

/// Shuffle reorders the songs still to come, so the queue shows what's next; off puts the order back.
pub fn set_shuffle(on: bool) {
    with(|m| {
        if on == m.original.is_some() || m.queue.is_empty() {
            return;
        }
        let current = m.queue[m.index].clone();
        if on {
            m.original = Some(m.queue.clone());
            let rest: Vec<Entry> = m.queue.iter().filter(|e| e.key != current.key).cloned().collect();
            let mut q = vec![current];
            q.extend(shuffled(rest));
            m.queue = q;
            m.index = 0;
        } else if let Some(o) = m.original.take() {
            // Songs added since keep their place at the end.
            let mut q: Vec<Entry> = o.into_iter().filter(|e| m.queue.iter().any(|x| x.key == e.key)).collect();
            for e in &m.queue {
                if !q.iter().any(|x| x.key == e.key) {
                    q.push(e.clone());
                }
            }
            m.index = q.iter().position(|e| e.key == current.key).unwrap_or(0);
            m.queue = q;
        }
    });
    update_next();
    notify();
}

pub fn toggle_shuffle() {
    let on = with(|m| m.original.is_some()).unwrap_or(false);
    set_shuffle(!on);
}

pub fn set_repeat(r: Repeat) {
    with(|m| m.repeat = r);
    update_next();
    notify();
}

/// Off → all → one → off.
pub fn cycle_repeat() {
    let r = with(|m| m.repeat).unwrap_or(Repeat::Off);
    set_repeat(match r {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    });
}

/// 0..=100 (the MPRIS volume).
pub fn set_volume(v: i32) {
    with(|m| m.hand.set_volume((v.clamp(0, 100) as f64) / 100.0));
    notify();
}

// ---------------------------------------------------------------- sleep timer

pub fn sleep_in(minutes: u32) {
    cancel_sleep();
    let at = now_ms() + minutes as i64 * 60_000;
    let id = glib::timeout_add_local_once(std::time::Duration::from_secs(minutes as u64 * 60), || {
        SLEEP.with(|s| s.borrow_mut().take());
        set_playing(false);
        notify();
    });
    SLEEP.with(|s| s.replace(Some((at, id))));
    notify();
}

pub fn sleep_at_end_of_track() {
    cancel_sleep();
    PAUSE_AFTER_TRACK.with(|p| p.set(true));
    update_next();
    notify();
}

pub fn cancel_sleep() {
    if let Some((_, id)) = SLEEP.with(|s| s.borrow_mut().take()) {
        id.remove();
    }
    PAUSE_AFTER_TRACK.with(|p| p.set(false));
    if M.with(|m| m.borrow().is_some()) {
        update_next();
    }
    notify();
}

// ---------------------------------------------------------------- endless queues

fn maybe_extend() {
    let more = with(|m| if m.extending || m.queue.len().saturating_sub(m.index) > 5 { None } else { m.more.clone().map(|x| (x, m.client.clone(), m.queue.iter().map(|e| e.song.id.clone()).collect::<std::collections::HashSet<_>>())) }).flatten();
    let Some((more, client, have)) = more else { return };
    with(|m| m.extending = true);
    rt::spawn_local(async move {
        let r = rt::run(async move {
            match more {
                More::Random => Ok::<_, anyhow::Error>((client.random_songs(150).await?.into_iter().filter(|s| !have.contains(&s.id)).collect::<Vec<_>>(), None)),
                More::SongList { sort, asc, next, total } => {
                    if next >= total {
                        return Ok((vec![], None));
                    }
                    let (page, _) = client.songs_page(next, 200, sort, asc).await?;
                    let n = page.len();
                    Ok((page, Some(next + n)))
                }
            }
        })
        .await;
        with(|m| {
            m.extending = false;
            match r {
                Ok((songs, next)) => {
                    if songs.is_empty() {
                        m.more = None;
                    } else {
                        let new: Vec<Entry> = songs.into_iter().map(entry).collect();
                        if let Some(o) = m.original.as_mut() {
                            o.extend(new.clone());
                        }
                        m.queue.extend(new);
                        if let (Some(More::SongList { next: nx, .. }), Some(n)) = (m.more.as_mut(), next) {
                            *nx = n;
                        }
                    }
                }
                Err(_) => {}
            }
        });
        update_next();
        notify();
    });
}

// ---------------------------------------------------------------- the saved queue

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct SavedQueue {
    account_key: String,
    songs: Vec<Song>,
    index: usize,
    position_ms: i64,
}

fn queue_file() -> std::path::PathBuf {
    prefs::data_dir().join("queue.json")
}

fn read_saved() -> Option<SavedQueue> {
    match Sealed::new(queue_file()).read_asking() {
        Read::Ok(b) => serde_json::from_slice(&b).ok(),
        _ => None,
    }
}

/// Deletes the saved queue when it belongs to `account_key` (signing out).
pub fn forget_saved_queue(account_key: &str) {
    match read_saved() {
        Some(q) if q.account_key != account_key => {}
        _ => {
            let _ = std::fs::remove_file(queue_file());
        }
    }
}

/// Saves the queue on the phone and (with sync on) on the server, a moment after a change.
fn save_soon() {
    if let Some(id) = SAVE_SOON.with(|s| s.borrow_mut().take()) {
        id.remove();
    }
    let id = glib::timeout_add_local_once(std::time::Duration::from_millis(1500), || {
        SAVE_SOON.with(|s| s.borrow_mut().take());
        save_now(true);
    });
    SAVE_SOON.with(|s| s.replace(Some(id)));
}

/// Saves straight away; `local` also writes the copy on the phone.
fn save_now(local: bool) {
    let Some((key, songs, index, client)) = with(|m| (m.account_key.clone(), m.queue.iter().map(|e| e.song.clone()).collect::<Vec<_>>(), m.index, m.client.clone())) else { return };
    if songs.is_empty() {
        return;
    }
    let (songs, index, pos) = radio::without(songs, index, position_ms().max(0));
    if songs.is_empty() {
        return;
    }
    let ids: Vec<String> = songs.iter().map(|s| s.id.clone()).collect();
    if local {
        // A window around the current song keeps very long endless queues small on disk.
        let from = index.saturating_sub(500);
        let kept: Vec<Song> = songs.iter().skip(from).take(2000).cloned().collect();
        let saved = SavedQueue { account_key: key.clone(), index: (index - from).min(kept.len().saturating_sub(1)), songs: kept, position_ms: pos };
        rt::rt().spawn_blocking(move || {
            if let Ok(j) = serde_json::to_vec(&saved) {
                Sealed::new(queue_file()).write(&j);
            }
        });
    }
    sync_to_server(key, client, ids, index, pos);
}

/// NaviCtrl goes to the background: the server's copy gets the position now.
pub fn save_on_leave() {
    if M.with(|m| m.borrow().is_some()) {
        save_now(false);
    }
}

fn sync_to_server(key: String, client: Client, ids: Vec<String>, index: usize, pos: i64) {
    if !prefs::load().queue_sync {
        return;
    }
    let allowed = SYNC.with(|s| {
        let mut s = s.borrow_mut();
        if !s.touched || ids.is_empty() {
            return false;
        }
        // The check at start failed (offline): what you've started playing here since wins.
        if s.checked_for.as_ref() != Some(&key) && s.offer.is_none() && s.start_check_for.as_ref() == Some(&key) {
            s.checked_for = Some(key.clone());
        }
        if s.checked_for.as_ref() != Some(&key) || s.offer.is_some() {
            return false;
        }
        let now = (ids.clone(), index, pos / 5000);
        if s.last_synced.as_ref() == Some(&now) {
            return false;
        }
        true
    });
    if !allowed || accounts::active_key().as_ref() != Some(&key) {
        return;
    }
    let device = device_name();
    let snapshot = (ids.clone(), index, pos / 5000);
    rt::spawn_local(async move {
        let r = rt::run(async move { client.save_play_queue(&ids, index, pos, &device).await }).await;
        if r.is_ok() {
            SYNC.with(|s| s.borrow_mut().last_synced = Some(snapshot));
        }
    });
}

/// Brings back the last queue (paused, at the same place) after a restart.
fn restore_queue(autoplay: bool) {
    let Some(session) = accounts::active() else { return };
    let key = session.account.key();
    rt::spawn_local(async move {
        let saved = rt::run(async move { tokio::task::spawn_blocking(read_saved).await.ok().flatten() }).await;
        let Some(saved) = saved.filter(|q| q.account_key == key && !q.songs.is_empty()) else { return };
        if M.with(|m| m.borrow().as_ref().is_some_and(|m| !m.queue.is_empty())) || !ensure() {
            return;
        }
        let index = saved.index.min(saved.songs.len() - 1);
        with(|m| {
            m.queue = saved.songs.into_iter().map(entry).collect();
            m.index = index;
            m.original = None;
            m.more = None;
        });
        load_at(index, autoplay, saved.position_ms);
    });
}

/// At start (and after switching accounts): the last queue, paused, and once per account and app
/// start a look at the server for a queue saved by another device.
pub fn connect() {
    if M.with(|m| m.borrow().is_none()) {
        restore_queue(false);
    }
    let Some(key) = accounts::active_key() else { return };
    let first = SYNC.with(|s| {
        let mut s = s.borrow_mut();
        if s.start_check_for.as_ref() == Some(&key) {
            return false;
        }
        s.start_check_for = Some(key.clone());
        true
    });
    if first {
        if prefs::load().queue_sync {
            check_remote(false);
        } else {
            SYNC.with(|s| s.borrow_mut().checked_for = Some(key));
        }
    }
}

/// Looks at the queue saved on the server. When it differs from the one here (and, unless
/// `manual`, wasn't saved by this phone), it's offered.
fn check_remote(manual: bool) {
    let Some(session) = accounts::active() else { return };
    let key = session.account.key();
    let client = session.client.clone();
    rt::spawn_local(async move {
        let r = rt::run(async move { client.play_queue().await }).await;
        let remote = match r {
            Ok(q) => q,
            Err(e) => {
                if manual {
                    toast(&crate::ui::util::humanize(&e));
                }
                // Offline or the server is down: look again later, and don't overwrite its queue meanwhile.
                return;
            }
        };
        if accounts::active_key().as_ref() != Some(&key) {
            return;
        }
        let local_id = current_id();
        let local_pos = position_ms();
        let has_queue = M.with(|m| m.borrow().as_ref().is_some_and(|m| !m.queue.is_empty()));
        let offer = remote.and_then(|q| {
            let idx = q.entry.iter().position(|e| Some(&e.id) == q.current.as_ref()).unwrap_or(0);
            let current = q.entry.get(idx)?.clone();
            let same_place = local_id.as_ref() == Some(&current.id) && (local_pos - q.position).abs() < 15_000;
            let ours = q.changed_by.as_deref() == Some(device_name().as_str());
            if same_place || (ours && !manual && has_queue) {
                return None;
            }
            Some(Offer { account_key: key.clone(), queue: q, index: idx, current })
        });
        let found = offer.is_some();
        SYNC.with(|s| {
            let mut s = s.borrow_mut();
            s.offer = offer.clone();
            if offer.is_none() {
                s.checked_for = Some(key.clone());
            }
        });
        if let Some(o) = offer {
            if let Some(w) = Window::current() {
                ui::offer_dialog(&w, o);
            }
        } else if manual && !found {
            toast(t("No other queue on your server"));
        }
    });
}

/// "Resume from another device": checks the server now, even with sync off.
pub fn resume_from_other_device() {
    check_remote(true);
}

/// Continue the offered queue here, at the same song and position.
pub fn accept_offer() {
    let Some(o) = SYNC.with(|s| {
        let mut s = s.borrow_mut();
        let o = s.offer.take();
        if let Some(x) = &o {
            s.checked_for = Some(x.account_key.clone());
            s.touched = true;
        }
        o
    }) else {
        return;
    };
    if accounts::active_key().as_ref() != Some(&o.account_key) || !ensure() {
        return;
    }
    with(|m| {
        if let Some(s) = accounts::active() {
            m.client = s.client;
            m.account_key = s.account.key();
        }
        m.queue = o.queue.entry.iter().cloned().map(entry).collect();
        m.index = o.index.min(m.queue.len().saturating_sub(1));
        m.original = None;
        m.more = None;
    });
    load_at(o.index, true, o.queue.position.max(0));
}

/// Keep this phone's queue; it goes to the server the next time it changes.
pub fn decline_offer() {
    SYNC.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(o) = s.offer.take() {
            s.checked_for = Some(o.account_key);
        }
    });
}

/// The settings changed: the filters, ReplayGain and gapless follow at once.
pub fn settings_changed(p: &prefs::Prefs) {
    dsp::apply(p);
    if M.with(|m| m.borrow().is_some()) {
        update_gain();
        update_next();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_runs_on() {
        let a = Song { album_id: Some("x".into()), track: Some(3), disc_number: Some(1), ..Default::default() };
        let b = Song { album_id: Some("x".into()), track: Some(4), disc_number: Some(1), ..Default::default() };
        let c = Song { album_id: Some("x".into()), track: Some(1), disc_number: Some(2), ..Default::default() };
        let d = Song { album_id: Some("y".into()), track: Some(4), ..Default::default() };
        assert!(continues_album(&a, &b));
        assert!(continues_album(&b, &c));
        assert!(continues_album(&a, &c));
        let e = Song { album_id: Some("x".into()), track: Some(2), disc_number: Some(2), ..Default::default() };
        assert!(!continues_album(&a, &e));
        assert!(!continues_album(&a, &d));
        assert_eq!(next_index(2, 3, Repeat::Off), None);
        assert_eq!(next_index(2, 3, Repeat::All), Some(0));
        assert_eq!(next_index(1, 3, Repeat::One), Some(1));
    }
}
