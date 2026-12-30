// SPDX-License-Identifier: GPL-3.0-only
//! "Music on this phone" (LocalServer.kt): a Navidrome look-alike that answers inside the app, so
//! every screen works with the songs stored on the phone. Requests for it never reach the network.
//!
//! The songs are the audio files in your Music folder (XDG_MUSIC_DIR, ~/Music); their tags are read
//! with GStreamer's discoverer, and what was read is kept in ~/.cache/navictrl so only new or changed
//! files are read again (Android gets this from its media library). Favourites, ratings, play counts
//! and playlists are kept in a small file encrypted at rest with the app's data key. Playback reads
//! the files directly.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::api_err;
use super::models::*;
use crate::data::sealed::{Key, Read, Sealed};
use crate::i18n::t;

/// Never resolved: `.invalid` can't exist on the internet.
pub const HOST: &str = "this-phone.navictrl.invalid";
pub const BASE_URL: &str = "http://this-phone.navictrl.invalid";
pub const USER: &str = "this-phone";
pub const PASSWORD: &str = "local";
pub const COVER_SCHEME: &str = "navictrl-local:cover/";

const AUDIO: [&str; 12] = ["mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "wav", "wma", "ape", "wv", "mka"];

pub fn is_local(base_url: &str) -> bool {
    url::Url::parse(base_url).ok().and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case(HOST))).unwrap_or(false)
}

pub fn cover_url(id: &str, size: u32) -> String {
    format!("{COVER_SCHEME}{id}/{size}")
}

/// The Music folder (NAVICTRL_MUSIC_DIR overrides it, for testing with sample files).
pub fn music_dir() -> PathBuf {
    if let Ok(d) = crate::hook!("NAVICTRL_MUSIC_DIR") {
        return PathBuf::from(d);
    }
    gtk::glib::user_special_dir(gtk::glib::UserDirectory::Music).unwrap_or_else(|| gtk::glib::home_dir().join("Music"))
}

// ---------------------------------------------------------------- the library

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Track {
    path: String,
    mtime: i64,
    size: i64,
    id: String,
    title: String,
    album: Option<String>,
    artist: Option<String>,
    album_artist: Option<String>,
    track: Option<i64>,
    disc: Option<i64>,
    year: Option<i64>,
    genre: Option<String>,
    duration_ms: i64,
    bitrate: Option<i64>,
    suffix: Option<String>,
    added_sec: i64,
}

impl Track {
    fn album_name(&self) -> String {
        self.album.clone().unwrap_or_else(|| t("Unknown album").to_string())
    }
    fn artist_name(&self) -> String {
        self.artist.clone().unwrap_or_else(|| t("Unknown artist").to_string())
    }
    fn album_id(&self) -> String {
        let dir = Path::new(&self.path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let who = self.album_artist.clone().map(|a| a.to_lowercase()).unwrap_or(dir);
        format!("al{}", &super::sha256_hex(&format!("{}|{who}", self.album.clone().unwrap_or_default().to_lowercase()))[..12])
    }
    fn artist_id(&self) -> String {
        format!("ar{}", &super::sha256_hex(&self.artist_name().to_lowercase())[..12])
    }
}

#[derive(Default)]
struct Library {
    tracks: Vec<Track>,
    walked: Option<Instant>,
}

static LIB: Mutex<Library> = Mutex::new(Library { tracks: Vec::new(), walked: None });

fn index_file() -> PathBuf {
    gtk::glib::user_cache_dir().join("navictrl").join("local-index.json")
}

fn mtime_of(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn walk(dir: &Path, out: &mut Vec<(PathBuf, std::fs::Metadata)>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(m) = std::fs::metadata(&p) else { continue };
        if m.is_dir() {
            walk(&p, out, depth + 1);
        } else if m.is_file() {
            let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            if AUDIO.contains(&ext.as_str()) {
                out.push((p, m));
            }
        }
    }
}

fn tag_str(tags: &gst::TagList, f: impl Fn(&gst::TagList) -> Option<String>) -> Option<String> {
    f(tags).map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s != "<unknown>")
}

/// Reads one file's tags and length.
#[allow(deprecated)]
fn read_track(d: &gst_pbutils::Discoverer, path: &Path, m: &std::fs::Metadata) -> Option<Track> {
    let uri = gtk::glib::filename_to_uri(path, None).ok()?;
    let info = d.discover_uri(&uri).ok()?;
    let tags = info.tags();
    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut tr = Track {
        path: path.to_string_lossy().to_string(),
        mtime: mtime_of(m),
        size: m.len() as i64,
        id: super::sha256_hex(&path.to_string_lossy())[..16].to_string(),
        title: name,
        duration_ms: info.duration().map(|d| d.mseconds() as i64).unwrap_or(0),
        suffix: path.extension().map(|x| x.to_string_lossy().to_lowercase()).filter(|x| x.len() <= 5),
        added_sec: mtime_of(m),
        ..Default::default()
    };
    if let Some(a) = info.audio_streams().first() {
        let br = a.bitrate();
        if br > 0 {
            tr.bitrate = Some(br as i64 / 1000);
        }
    }
    if let Some(tags) = tags {
        if let Some(v) = tag_str(&tags, |t| t.get::<gst::tags::Title>().map(|v| v.get().to_string())) {
            tr.title = v;
        }
        tr.album = tag_str(&tags, |t| t.get::<gst::tags::Album>().map(|v| v.get().to_string()));
        tr.artist = tag_str(&tags, |t| t.get::<gst::tags::Artist>().map(|v| v.get().to_string()));
        tr.album_artist = tag_str(&tags, |t| t.get::<gst::tags::AlbumArtist>().map(|v| v.get().to_string()));
        tr.genre = tag_str(&tags, |t| t.get::<gst::tags::Genre>().map(|v| v.get().to_string()));
        tr.track = tags.get::<gst::tags::TrackNumber>().map(|v| v.get() as i64).filter(|n| *n > 0);
        tr.disc = tags.get::<gst::tags::AlbumVolumeNumber>().map(|v| v.get() as i64).filter(|n| *n > 0);
        tr.year = tags
            .get::<gst::tags::DateTime>()
            .map(|v| v.get().year() as i64)
            .or_else(|| tags.get::<gst::tags::Date>().map(|v| v.get().year() as i64))
            .filter(|y| *y > 0);
        if tr.bitrate.is_none() {
            tr.bitrate = tags.get::<gst::tags::Bitrate>().map(|v| v.get() as i64 / 1000).filter(|b| *b > 0);
        }
    }
    Some(tr)
}

/// The songs, read again from the folder at most once a minute (only new or changed files are opened).
fn tracks() -> Vec<Track> {
    let mut lib = LIB.lock().unwrap_or_else(|e| e.into_inner());
    if lib.walked.is_some_and(|w| w.elapsed() < Duration::from_secs(60)) {
        return lib.tracks.clone();
    }
    if lib.walked.is_none() && lib.tracks.is_empty() {
        lib.tracks = std::fs::read(index_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    }
    let mut files = vec![];
    walk(&music_dir(), &mut files, 0);
    let known: HashMap<String, Track> = lib.tracks.drain(..).map(|t| (t.path.clone(), t)).collect();
    let mut discoverer: Option<gst_pbutils::Discoverer> = None;
    let mut out = Vec::with_capacity(files.len());
    let mut changed = files.len() != known.len();
    for (p, m) in files {
        let key = p.to_string_lossy().to_string();
        if let Some(k) = known.get(&key).filter(|k| k.mtime == mtime_of(&m) && k.size == m.len() as i64) {
            out.push(k.clone());
            continue;
        }
        changed = true;
        if discoverer.is_none() {
            let _ = gst::init();
            discoverer = gst_pbutils::Discoverer::new(gst::ClockTime::from_seconds(5)).ok();
        }
        let Some(d) = discoverer.as_ref() else { break };
        if let Some(mut tr) = read_track(d, &p, &m) {
            if let Some(old) = known.get(&key) {
                tr.added_sec = old.added_sec;
            }
            out.push(tr);
        }
    }
    lib.tracks = out;
    lib.walked = Some(Instant::now());
    if changed {
        let f = index_file();
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(j) = serde_json::to_vec(&lib.tracks) {
            let tmp = f.with_extension("tmp");
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(&tmp, &f);
            }
        }
    }
    lib.tracks.clone()
}

/// Reads the folder again on the next request ("Scan for new music").
fn rescan() {
    LIB.lock().unwrap_or_else(|e| e.into_inner()).walked = None;
}

/// The file of a song, from what was read already (never walks the folder: safe on the main thread).
pub fn known_path(song_id: &str) -> Option<PathBuf> {
    let lib = LIB.lock().ok()?;
    lib.tracks.iter().find(|t| t.id == song_id).map(|t| PathBuf::from(&t.path))
}

/// The file of a song on this phone.
pub fn file_path(song_id: &str) -> Option<PathBuf> {
    tracks().into_iter().find(|t| t.id == song_id).map(|t| PathBuf::from(t.path))
}

// ---------------------------------------------------------------- what NaviCtrl keeps for it

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LocalPlaylist {
    id: String,
    name: String,
    comment: Option<String>,
    songs: Vec<String>,
    created: i64,
    changed: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct State {
    starred: HashMap<String, i64>,
    ratings: HashMap<String, i64>,
    plays: HashMap<String, i64>,
    last_played: HashMap<String, i64>,
    playlists: Vec<LocalPlaylist>,
    next_playlist: i64,
}

struct Store {
    file: Sealed,
    state: Option<State>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

pub fn state_file() -> PathBuf {
    crate::data::prefs::data_dir().join("local_library.json")
}

fn with_store<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| Store { file: Sealed::new(state_file()), state: None });
    f(s)
}

/// What the keyring says about the key of the file. None: not asked, for the file was read already. Asked before
/// [STORE] is locked, or the window would wait along. (That the state is there can't end in "the key is gone": it is
/// only ever dropped and read again under one lock, and None is never taken for an answer.)
fn key() -> Option<Key> {
    if with_store(|s| s.read()) { None } else { Some(Sealed::ask(&state_file())) }
}

impl Store {
    /// The file was read. Not while the keyring didn't answer: its next answer counts at once.
    fn read(&self) -> bool {
        self.state.is_some() && !self.file.silent
    }
}

fn load(s: &mut Store, key: &Option<Key>) -> State {
    if let Some(st) = &s.state
        && (s.read() || key.is_none())
    {
        return st.clone();
    }
    let st = match s.file.read(key.as_ref().unwrap_or(&Err(()))) {
        Read::Ok(b) => s.file.parse(&b),
        _ => State::default(),
    };
    s.state = Some(st.clone());
    st
}

fn state() -> State {
    let key = key();
    with_store(|s| load(s, &key))
}

/// Changes what is kept here. An error when it couldn't be saved: then nothing is changed, for what looks done must
/// not be gone after the next start.
fn change(f: impl FnOnce(&mut State)) -> Result<()> {
    let key = key();
    // Never over a file that couldn't be opened, nor a new key for it.
    let refused = |s: &Store| api_err(0, if s.file.silent { no_answer() } else { t("Can't open your saved data") });
    with_store(|s| {
        load(s, &key);
        if s.file.unreadable { refused(s) } else { Ok(()) }
    })?;
    let to_write = Sealed::ask_to_write();
    with_store(|s| {
        let before = load(s, &key);
        if s.file.unreadable {
            return refused(s);
        }
        let mut st = before;
        f(&mut st);
        if s.file.write_by(&serde_json::to_vec(&st)?, &to_write) {
            s.state = Some(st);
            return Ok(());
        }
        api_err(0, if to_write.is_err() { no_answer() } else { t("This couldn't be saved. Is this phone's storage full?") })
    })
}

fn no_answer() -> &'static str {
    t("This phone's keyring didn't answer, so this couldn't be saved. Try again.")
}

/// The saved favourites, ratings, play counts and playlists can't be opened.
pub fn unreadable() -> bool {
    let key = key();
    with_store(|s| {
        load(s, &key);
        s.file.unreadable
    })
}

/// [unreadable] only because the keyring doesn't answer.
pub fn silent() -> bool {
    with_store(|s| s.file.silent)
}

/// "Try again": reads the file once more. The keyring may show its password question again.
pub fn reload_state() {
    crate::data::guard::ask_again();
    let key = Some(Sealed::ask(&state_file()));
    with_store(|s| {
        s.state = None;
        load(s, &key);
    });
}

/// The keyring didn't answer when this file was read or written: once more. True: it still doesn't.
pub fn again() -> bool {
    let key = Some(Sealed::ask(&state_file()));
    with_store(|s| {
        if s.file.silent {
            s.state = None;
            load(s, &key);
        } else if s.file.unsaved()
            && let Some(Ok(j)) = s.state.as_ref().map(serde_json::to_vec)
        {
            s.file.write(&j);
        }
        s.file.silent || s.file.unsaved()
    })
}

/// One of the two is so.
pub fn waits() -> bool {
    with_store(|s| s.file.silent || s.file.unsaved())
}

/// "Start empty": the file that can't be opened is kept aside, the library starts without its extras.
pub fn set_state_aside() {
    let key = Some(Sealed::ask(&state_file()));
    with_store(|s| {
        s.state = None;
        load(s, &key);
        if s.file.unreadable && !s.file.silent && s.file.set_aside() {
            s.state = None;
        }
    });
}

// ---------------------------------------------------------------- the model

fn iso(ms: i64) -> String {
    gtk::glib::DateTime::from_unix_utc(ms / 1000).ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default()
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn sort_key(s: &str) -> String {
    let l = s.to_lowercase();
    l.strip_prefix("the ").unwrap_or(&l).trim().to_string()
}

fn song_of(t: &Track, s: &State) -> Song {
    Song {
        id: t.id.clone(),
        title: t.title.clone(),
        album: Some(t.album_name()),
        album_id: Some(t.album_id()),
        artist: Some(t.artist_name()),
        artist_id: Some(t.artist_id()),
        track: t.track,
        disc_number: t.disc,
        year: t.year,
        genre: t.genre.clone(),
        cover_art: Some(format!("mf-{}", t.id)),
        duration: Some(t.duration_ms / 1000),
        bit_rate: t.bitrate,
        suffix: t.suffix.clone(),
        size: Some(t.size),
        created: Some(iso(t.added_sec * 1000)),
        starred: s.starred.get(&t.id).map(|v| iso(*v)),
        user_rating: s.ratings.get(&t.id).copied(),
        play_count: Some(*s.plays.get(&t.id).unwrap_or(&0)),
        ..Default::default()
    }
}

fn album_of(id: &str, list: &[Track], s: &State, with_songs: bool) -> Option<Album> {
    let mut songs: Vec<&Track> = list.iter().filter(|t| t.album_id() == id).collect();
    if songs.is_empty() {
        return None;
    }
    songs.sort_by(|a, b| (a.disc.unwrap_or(0), a.track.unwrap_or(0), a.title.to_lowercase()).cmp(&(b.disc.unwrap_or(0), b.track.unwrap_or(0), b.title.to_lowercase())));
    let first = songs[0];
    let mut artists: Vec<String> = songs.iter().map(|t| t.artist_name()).collect();
    artists.dedup();
    let artist_name = first.album_artist.clone().or_else(|| if artists.len() == 1 { artists.first().cloned() } else { None }).unwrap_or_else(|| first.artist_name());
    let artist_track = songs.iter().find(|t| t.artist_name() == artist_name).copied().unwrap_or(first);
    let mut genres: HashMap<String, usize> = HashMap::new();
    for t in &songs {
        if let Some(g) = &t.genre {
            *genres.entry(g.clone()).or_default() += 1;
        }
    }
    Some(Album {
        id: id.to_string(),
        name: first.album_name(),
        artist: Some(artist_name),
        artist_id: Some(artist_track.artist_id()),
        cover_art: Some(format!("mf-{}", first.id)),
        song_count: songs.len() as i64,
        duration: songs.iter().map(|t| t.duration_ms).sum::<i64>() / 1000,
        year: songs.iter().filter_map(|t| t.year).max(),
        genre: genres.into_iter().max_by_key(|(_, n)| *n).map(|(g, _)| g),
        created: Some(iso(songs.iter().map(|t| t.added_sec).min().unwrap_or(0) * 1000)),
        starred: s.starred.get(id).map(|v| iso(*v)),
        play_count: Some(songs.iter().map(|t| *s.plays.get(&t.id).unwrap_or(&0)).sum()),
        user_rating: s.ratings.get(id).copied(),
        song: if with_songs { songs.iter().map(|t| song_of(t, s)).collect() } else { vec![] },
    })
}

fn albums(list: &[Track], s: &State) -> Vec<Album> {
    let mut seen = std::collections::HashSet::new();
    list.iter().map(|t| t.album_id()).filter(|id| seen.insert(id.clone())).filter_map(|id| album_of(&id, list, s, false)).collect()
}

fn artist_of(id: &str, list: &[Track], s: &State, with_albums: bool) -> Option<Artist> {
    let songs: Vec<&Track> = list.iter().filter(|t| t.artist_id() == id).collect();
    let first = songs.first()?;
    let mut seen = std::collections::HashSet::new();
    let mut albums: Vec<Album> = songs.iter().map(|t| t.album_id()).filter(|a| seen.insert(a.clone())).filter_map(|a| album_of(&a, list, s, false)).collect();
    albums.sort_by(|a, b| (a.year.unwrap_or(0), a.name.to_lowercase()).cmp(&(b.year.unwrap_or(0), b.name.to_lowercase())));
    Some(Artist {
        id: id.to_string(),
        name: first.artist_name(),
        cover_art: albums.first().and_then(|a| a.cover_art.clone()).or(Some(format!("mf-{}", first.id))),
        album_count: albums.len() as i64,
        starred: s.starred.get(id).map(|v| iso(*v)),
        artist_image_url: None,
        album: if with_albums { albums } else { vec![] },
    })
}

fn artists(list: &[Track], s: &State) -> Vec<Artist> {
    let mut seen = std::collections::HashSet::new();
    let mut v: Vec<Artist> = list.iter().map(|t| t.artist_id()).filter(|a| seen.insert(a.clone())).filter_map(|a| artist_of(&a, list, s, false)).collect();
    v.sort_by_key(|a| sort_key(&a.name));
    v
}

fn playlist_of(p: &LocalPlaylist, list: &[Track], s: &State, with_songs: bool) -> Playlist {
    let by_id: HashMap<&str, &Track> = list.iter().map(|t| (t.id.as_str(), t)).collect();
    let songs: Vec<&Track> = p.songs.iter().filter_map(|id| by_id.get(id.as_str()).copied()).collect();
    Playlist {
        id: p.id.clone(),
        name: p.name.clone(),
        comment: p.comment.clone(),
        owner: Some(USER.into()),
        song_count: songs.len() as i64,
        duration: songs.iter().map(|t| t.duration_ms).sum::<i64>() / 1000,
        created: Some(iso(p.created)),
        changed: Some(iso(p.changed)),
        cover_art: songs.first().map(|t| format!("mf-{}", t.id)),
        entry: if with_songs { songs.iter().map(|t| song_of(t, s)).collect() } else { vec![] },
        ..Default::default()
    }
}

// ---------------------------------------------------------------- answering requests

fn q<'a>(p: &'a [(String, String)], k: &str) -> Option<&'a str> {
    p.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

fn qs(p: &[(String, String)], k: &str) -> Vec<String> {
    p.iter().filter(|(n, _)| n == k).map(|(_, v)| v.clone()).collect()
}

fn qi(p: &[(String, String)], k: &str, def: i64) -> i64 {
    q(p, k).and_then(|v| v.parse().ok()).unwrap_or(def)
}

fn ok(key: Option<&str>, value: Option<Value>) -> Result<Value> {
    let mut r = json!({ "status": "ok", "version": super::API_VERSION, "type": "navictrl-local", "openSubsonic": true });
    if let (Some(k), Some(v)) = (key, value) {
        r[k] = v;
    }
    Ok(r)
}

fn v<T: Serialize>(x: &T) -> Value {
    serde_json::to_value(x).unwrap_or(Value::Null)
}

fn shuffled<T>(mut x: Vec<T>) -> Vec<T> {
    use rand::seq::SliceRandom;
    x.shuffle(&mut rand::thread_rng());
    x
}

/// Answers a Subsonic request from the files on the phone: the inner "subsonic-response".
pub fn rest(endpoint: &str, p: &[(String, String)]) -> Result<Value> {
    let endpoint = endpoint.trim_end_matches(".view");
    let list = tracks();
    let s = state();
    let songs = |key: &str, v: Vec<Song>| ok(Some(key), Some(json!({ "song": v })));
    match endpoint {
        "ping" | "savePlayQueue" => ok(None, None),
        "getUser" => ok(Some("user"), Some(json!({ "username": USER, "adminRole": false }))),
        "getOpenSubsonicExtensions" => ok(Some("openSubsonicExtensions"), Some(json!([]))),
        "getScanStatus" | "startScan" => {
            let count = if endpoint == "startScan" {
                rescan();
                tracks().len()
            } else {
                list.len()
            };
            ok(Some("scanStatus"), Some(json!({ "scanning": false, "count": count })))
        }
        "getArtists" => {
            let mut index: std::collections::BTreeMap<String, Vec<Artist>> = Default::default();
            for a in artists(&list, &s) {
                let ch = sort_key(&a.name).chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "#".into());
                let k = if ch.chars().all(char::is_alphabetic) { ch } else { "#".into() };
                index.entry(k).or_default().push(a);
            }
            let idx: Vec<Value> = index.into_iter().map(|(k, v2)| json!({ "name": k, "artist": v(&v2) })).collect();
            ok(Some("artists"), Some(json!({ "index": idx })))
        }
        "getArtist" => match artist_of(q(p, "id").unwrap_or(""), &list, &s, true) {
            Some(a) => ok(Some("artist"), Some(v(&a))),
            None => api_err(70, t("Not found")),
        },
        "getArtistInfo2" => ok(Some("artistInfo2"), Some(json!({}))),
        "getAlbum" => match album_of(q(p, "id").unwrap_or(""), &list, &s, true) {
            Some(a) => ok(Some("album"), Some(v(&a))),
            None => api_err(70, t("Not found")),
        },
        "getSong" => match list.iter().find(|t| Some(t.id.as_str()) == q(p, "id")) {
            Some(tr) => ok(Some("song"), Some(v(&song_of(tr, &s)))),
            None => api_err(70, t("Not found")),
        },
        "getTopSongs" => {
            let name = q(p, "artist").unwrap_or("").to_lowercase();
            let mut v2: Vec<&Track> = list.iter().filter(|tr| tr.artist_name().to_lowercase() == name || tr.album_artist.as_deref().is_some_and(|a| a.to_lowercase() == name)).collect();
            v2.sort_by_key(|tr| -s.plays.get(&tr.id).copied().unwrap_or(0));
            songs("topSongs", v2.into_iter().take(qi(p, "count", 20) as usize).map(|tr| song_of(tr, &s)).collect())
        }
        "getSimilarSongs2" => {
            let id = q(p, "id").unwrap_or("");
            let seed = list.iter().find(|tr| tr.artist_id() == id || tr.id == id).cloned();
            let pool: Vec<&Track> = list.iter().filter(|tr| seed.as_ref().is_none_or(|sd| tr.artist_id() == sd.artist_id() || (sd.genre.is_some() && tr.genre == sd.genre))).collect();
            songs("similarSongs2", shuffled(pool).into_iter().take(qi(p, "count", 50) as usize).map(|tr| song_of(tr, &s)).collect())
        }
        "getRandomSongs" => {
            let g = q(p, "genre").map(str::to_lowercase);
            let pool: Vec<&Track> = list.iter().filter(|tr| g.as_ref().is_none_or(|g| tr.genre.as_deref().map(str::to_lowercase).as_ref() == Some(g))).collect();
            songs("randomSongs", shuffled(pool).into_iter().take(qi(p, "size", 100).clamp(1, 500) as usize).map(|tr| song_of(tr, &s)).collect())
        }
        "getAlbumList2" => {
            let mut all = albums(&list, &s);
            match q(p, "type").unwrap_or("") {
                "alphabeticalByArtist" => all.sort_by(|a, b| (sort_key(a.artist.as_deref().unwrap_or("")), sort_key(&a.name)).cmp(&(sort_key(b.artist.as_deref().unwrap_or("")), sort_key(&b.name)))),
                "newest" => all.sort_by(|a, b| b.created.cmp(&a.created)),
                "recent" => {
                    let last = |a: &Album| list.iter().filter(|tr| tr.album_id() == a.id).filter_map(|tr| s.last_played.get(&tr.id).copied()).max();
                    all.retain(|a| last(a).is_some());
                    all.sort_by_key(|a| -last(a).unwrap_or(0));
                }
                "frequent" => {
                    all.retain(|a| a.play_count.unwrap_or(0) > 0);
                    all.sort_by_key(|a| -a.play_count.unwrap_or(0));
                }
                "random" => all = shuffled(all),
                "starred" => all.retain(|a| a.starred.is_some()),
                _ => all.sort_by_key(|a| sort_key(&a.name)),
            }
            let page: Vec<Album> = all.into_iter().skip(qi(p, "offset", 0).max(0) as usize).take(qi(p, "size", 50).clamp(1, 500) as usize).collect();
            ok(Some("albumList2"), Some(json!({ "album": v(&page) })))
        }
        "search3" => {
            let query = q(p, "query").unwrap_or("").trim().trim_matches('"').to_lowercase();
            let hit = |x: Option<&str>| x.is_some_and(|x| query.is_empty() || x.to_lowercase().contains(&query));
            let r = SearchResult {
                artist: artists(&list, &s).into_iter().filter(|a| hit(Some(&a.name))).take(qi(p, "artistCount", 20) as usize).collect(),
                album: albums(&list, &s).into_iter().filter(|a| hit(Some(&a.name)) || hit(a.artist.as_deref())).take(qi(p, "albumCount", 20) as usize).collect(),
                song: list
                    .iter()
                    .filter(|tr| hit(Some(&tr.title)) || hit(tr.artist.as_deref()) || hit(tr.album.as_deref()))
                    .skip(qi(p, "songOffset", 0).max(0) as usize)
                    .take(qi(p, "songCount", 40) as usize)
                    .map(|tr| song_of(tr, &s))
                    .collect(),
            };
            ok(Some("searchResult3"), Some(v(&r)))
        }
        "getStarred2" | "getStarred" => {
            let mut starred_songs: Vec<&Track> = list.iter().filter(|tr| s.starred.contains_key(&tr.id)).collect();
            starred_songs.sort_by_key(|tr| -s.starred.get(&tr.id).copied().unwrap_or(0));
            let r = Starred {
                artist: artists(&list, &s).into_iter().filter(|a| a.starred.is_some()).collect(),
                album: albums(&list, &s).into_iter().filter(|a| a.starred.is_some()).collect(),
                song: starred_songs.into_iter().map(|tr| song_of(tr, &s)).collect(),
            };
            ok(Some(if endpoint == "getStarred2" { "starred2" } else { "starred" }), Some(v(&r)))
        }
        "star" | "unstar" => {
            let ids: Vec<String> = [qs(p, "id"), qs(p, "albumId"), qs(p, "artistId")].concat();
            let now = now_ms();
            change(|st| {
                for id in ids {
                    if endpoint == "star" {
                        st.starred.insert(id, now);
                    } else {
                        st.starred.remove(&id);
                    }
                }
            })?;
            ok(None, None)
        }
        "setRating" => {
            let id = q(p, "id").unwrap_or("").to_string();
            let r = qi(p, "rating", 0).clamp(0, 5);
            change(|st| {
                if r == 0 {
                    st.ratings.remove(&id);
                } else {
                    st.ratings.insert(id, r);
                }
            })?;
            ok(None, None)
        }
        "scrobble" => {
            if q(p, "submission") != Some("false") {
                let ids = qs(p, "id");
                let now = now_ms();
                // (Only a count: not worth a message.)
                let _ = change(|st| {
                    for id in ids {
                        *st.plays.entry(id.clone()).or_default() += 1;
                        st.last_played.insert(id, now);
                    }
                });
            }
            ok(None, None)
        }
        "getPlaylists" => {
            let v2: Vec<Playlist> = s.playlists.iter().map(|pl| playlist_of(pl, &list, &s, false)).collect();
            ok(Some("playlists"), Some(json!({ "playlist": v(&v2) })))
        }
        "getPlaylist" => match s.playlists.iter().find(|pl| Some(pl.id.as_str()) == q(p, "id")) {
            Some(pl) => ok(Some("playlist"), Some(v(&playlist_of(pl, &list, &s, true)))),
            None => api_err(70, t("Not found")),
        },
        "createPlaylist" => {
            let now = now_ms();
            let existing = q(p, "playlistId").map(str::to_string);
            let song_ids = qs(p, "songId");
            let name = q(p, "name").unwrap_or("").chars().take(200).collect::<String>();
            let mut made: Option<LocalPlaylist> = None;
            change(|st| {
                if let Some(id) = &existing {
                    for pl in st.playlists.iter_mut() {
                        if &pl.id == id {
                            pl.songs = song_ids.clone();
                            pl.changed = now;
                            made = Some(pl.clone());
                        }
                    }
                } else {
                    let n = st.next_playlist.max(1);
                    let pl = LocalPlaylist { id: format!("pl{n}"), name: if name.trim().is_empty() { "Playlist".into() } else { name.clone() }, comment: None, songs: song_ids.clone(), created: now, changed: now };
                    made = Some(pl.clone());
                    st.playlists.push(pl);
                    st.next_playlist = n + 1;
                }
            })?;
            match made {
                Some(pl) => ok(Some("playlist"), Some(v(&playlist_of(&pl, &list, &state(), true)))),
                None => api_err(70, t("Not found")),
            }
        }
        "updatePlaylist" => {
            let id = q(p, "playlistId").unwrap_or("").to_string();
            let remove: std::collections::HashSet<usize> = qs(p, "songIndexToRemove").iter().filter_map(|x| x.parse().ok()).collect();
            let add = qs(p, "songIdToAdd");
            let name = q(p, "name").map(|n| n.chars().take(200).collect::<String>()).filter(|n| !n.trim().is_empty());
            let comment = q(p, "comment").map(str::to_string);
            let now = now_ms();
            change(|st| {
                for pl in st.playlists.iter_mut().filter(|pl| pl.id == id) {
                    if let Some(n) = &name {
                        pl.name = n.clone();
                    }
                    if comment.is_some() {
                        pl.comment = comment.clone();
                    }
                    pl.songs = pl.songs.iter().enumerate().filter(|(i, _)| !remove.contains(i)).map(|(_, s)| s.clone()).chain(add.iter().cloned()).collect();
                    pl.changed = now;
                }
            })?;
            ok(None, None)
        }
        "deletePlaylist" => {
            let id = q(p, "id").unwrap_or("").to_string();
            change(|st| st.playlists.retain(|pl| pl.id != id))?;
            ok(None, None)
        }
        "getLyricsBySongId" => ok(Some("lyricsList"), Some(json!({ "structuredLyrics": [] }))),
        "getLyrics" => ok(Some("lyrics"), Some(json!({}))),
        "getPlayQueue" => api_err(70, "no play queue"),
        _ => ok(None, None),
    }
}

/// Every song, sorted and paged like Navidrome's own API: the JSON list and the total.
pub fn native_songs(p: &[(String, String)]) -> Result<(String, Option<usize>)> {
    let s = state();
    let mut list = tracks();
    let asc = q(p, "_order") != Some("DESC");
    match q(p, "_sort").unwrap_or("") {
        "createdAt" => list.sort_by_key(|tr| tr.added_sec),
        "artist" => list.sort_by(|a, b| (sort_key(&a.artist_name()), sort_key(&a.album_name()), a.disc.unwrap_or(0), a.track.unwrap_or(0)).cmp(&(sort_key(&b.artist_name()), sort_key(&b.album_name()), b.disc.unwrap_or(0), b.track.unwrap_or(0)))),
        "album" => list.sort_by(|a, b| (sort_key(&a.album_name()), a.disc.unwrap_or(0), a.track.unwrap_or(0)).cmp(&(sort_key(&b.album_name()), b.disc.unwrap_or(0), b.track.unwrap_or(0)))),
        _ => list.sort_by_key(|tr| sort_key(&tr.title)),
    }
    if !asc {
        list.reverse();
    }
    let total = list.len();
    let start = qi(p, "_start", 0).max(0) as usize;
    let end = (qi(p, "_end", start as i64 + 100).max(start as i64)) as usize;
    let page: Vec<Value> = list
        .iter()
        .skip(start)
        .take(end - start)
        .map(|tr| {
            json!({
                "id": tr.id, "title": tr.title, "album": tr.album_name(), "albumId": tr.album_id(), "artist": tr.artist_name(), "artistId": tr.artist_id(),
                "trackNumber": tr.track, "discNumber": tr.disc, "year": tr.year, "genre": tr.genre, "duration": tr.duration_ms as f64 / 1000.0,
                "bitRate": tr.bitrate, "suffix": tr.suffix, "size": tr.size, "createdAt": iso(tr.added_sec * 1000),
                "starred": s.starred.contains_key(&tr.id), "starredAt": s.starred.get(&tr.id).map(|x| iso(*x)), "rating": s.ratings.get(&tr.id),
                "playCount": s.plays.get(&tr.id).copied().unwrap_or(0),
            })
        })
        .collect();
    Ok((serde_json::to_string(&page)?, Some(total)))
}

/// The artwork of a song or album ("<id>/<size>"): the picture in the file, or a cover image next
/// to it, as PNG at about the size asked for.
#[allow(deprecated)]
pub fn cover_bytes(spec: &str) -> Result<Vec<u8>> {
    let (id, size) = spec.rsplit_once('/').unwrap_or((spec, "600"));
    let size: i32 = size.parse().unwrap_or(600).clamp(64, 1200);
    let list = tracks();
    let tr = if let Some(sid) = id.strip_prefix("mf-") {
        list.iter().find(|t| t.id == sid)
    } else if id.starts_with("al") {
        list.iter().find(|t| t.album_id() == id)
    } else {
        None
    };
    let Some(tr) = tr else { return api_err(404, t("Not found")) };
    let path = PathBuf::from(&tr.path);
    let mut raw: Option<Vec<u8>> = None;
    if let Ok(uri) = gtk::glib::filename_to_uri(&path, None) {
        let _ = gst::init();
        if let Ok(d) = gst_pbutils::Discoverer::new(gst::ClockTime::from_seconds(5)) {
            if let Ok(info) = d.discover_uri(&uri) {
                if let Some(tags) = info.tags() {
                    let sample = tags.get::<gst::tags::Image>().map(|s| s.get().clone()).or_else(|| tags.get::<gst::tags::PreviewImage>().map(|s| s.get().clone()));
                    if let Some(buf) = sample.as_ref().and_then(|s| s.buffer()) {
                        if let Ok(map) = buf.map_readable() {
                            raw = Some(map.as_slice().to_vec());
                        }
                    }
                }
            }
        }
    }
    if raw.is_none() {
        if let Some(dir) = path.parent() {
            for name in ["cover.jpg", "cover.png", "folder.jpg", "folder.png", "front.jpg", "Cover.jpg", "Folder.jpg", "album.jpg"] {
                if let Ok(b) = std::fs::read(dir.join(name)) {
                    raw = Some(b);
                    break;
                }
            }
        }
    }
    let Some(raw) = raw.filter(|b| crate::picsize::sent_opens(b)) else { return api_err(404, t("Not found")) };
    // Scaled down, so a thumbnail never holds a full-size picture in memory.
    use gtk::gdk_pixbuf::prelude::*;
    let loader = gtk::gdk_pixbuf::PixbufLoader::new();
    let _ = loader.write(&raw);
    let _ = loader.close();
    let Some(pb) = loader.pixbuf() else { return Ok(raw) };
    let (w, h) = (pb.width(), pb.height());
    let scale = (size as f64 / w.max(h) as f64).min(1.0);
    let scaled = if scale < 1.0 { pb.scale_simple(((w as f64 * scale) as i32).max(1), ((h as f64 * scale) as i32).max(1), gtk::gdk_pixbuf::InterpType::Bilinear).unwrap_or(pb) } else { pb };
    Ok(scaled.save_to_bufferv("png", &[]).map(|b| b.to_vec()).unwrap_or(raw))
}
