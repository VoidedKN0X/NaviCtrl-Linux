// SPDX-License-Identifier: GPL-3.0-only
//! Lyrics (LrcParser.kt, LyricsResolver.kt, Lrclib.kt, LyricsRepository.kt): from the cache on the
//! phone, else your server, else LRCLIB (when "Find lyrics online" is on, never for music on this
//! phone). Every answer, "none found" too, is cached per account and song, so a song is looked up once.
//!
//! LRCLIB only ever gets the song's title, artist, album and length, with a User-Agent naming
//! NaviCtrl as LRCLIB asks: never your server's address, your name or anything else. Its answers are
//! untrusted: size-capped, and anything that doesn't parse is skipped.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::models::{LyricLine, Lyrics, LyricsSource, Song, StructuredLyrics};
use crate::data::sealed::{Read, Sealed};

const MAX_CHARS: usize = 256 * 1024;
pub const MAX_LINES: usize = 5_000;
pub const MAX_LINE_CHARS: usize = 1_000;
const MAX_STAMPS_PER_LINE: usize = 64;
/// Ten hours: anything later is a broken timestamp.
const MAX_MS: i64 = 10 * 60 * 60 * 1000;
/// "No lyrics found" is trusted for a week.
pub const NONE_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_ENTRIES: usize = 2_000;
const MAX_BODY: usize = 2 * 1024 * 1024;

/// What one source answered.
#[derive(Clone, Debug, PartialEq)]
pub enum Lookup {
    Found(Lyrics),
    /// The source answered: it has no lyrics for this song.
    None,
}

/// A cached answer for one song: lyrics, or "none found" (which expires).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cached {
    pub lyrics: Option<Lyrics>,
    /// When this was looked up, ms since 1970.
    pub at: i64,
    /// LRCLIB was asked too.
    pub asked_online: bool,
}

// ---------------------------------------------------------------- LRC

/// One "[mm:ss.xx]" at the start of `s`: (ms or None when out of range, length).
fn stamp_at(s: &str) -> Option<(Option<i64>, usize)> {
    let b = s.as_bytes();
    if b.first() != Some(&b'[') {
        return None;
    }
    let mut i = 1;
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() && i - start < 4 {
        i += 1;
    }
    if i == start || b.get(i) != Some(&b':') {
        return None;
    }
    let min: i64 = s[start..i].parse().ok()?;
    i += 1;
    let s2 = i;
    while i < b.len() && b[i].is_ascii_digit() && i - s2 < 2 {
        i += 1;
    }
    if i == s2 {
        return None;
    }
    let sec: i64 = s[s2..i].parse().ok()?;
    let mut frac_ms = 0i64;
    if matches!(b.get(i), Some(b'.') | Some(b':')) {
        i += 1;
        let s3 = i;
        while i < b.len() && b[i].is_ascii_digit() && i - s3 < 3 {
            i += 1;
        }
        if i == s3 {
            return None;
        }
        let frac = &s[s3..i];
        let v: i64 = frac.parse().ok()?;
        frac_ms = match frac.len() {
            1 => v * 100,
            2 => v * 10,
            _ => v,
        };
    }
    if b.get(i) != Some(&b']') {
        return None;
    }
    let ms = (min * 60 + sec) * 1000 + frac_ms;
    let valid = sec <= 59 && ms <= MAX_MS;
    Some((if valid { Some(ms) } else { None }, i + 1))
}

/// Word timings ("<00:12.30>") out, spaces collapsed, capped.
fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    let word_stamp = |s: &str| -> Option<usize> {
        let end = s.find('>')?;
        let candidate = format!("[{}]", &s[1..end]);
        match stamp_at(&candidate) {
            Some((_, n)) if n == candidate.len() => Some(end + 1),
            _ => None,
        }
    };
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        match word_stamp(tail) {
            Some(n) => rest = &tail[n..],
            None => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    let joined = out.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(MAX_LINE_CHARS).collect()
}

const TAGS: [&str; 14] = ["ar", "ti", "al", "au", "by", "re", "ve", "tool", "length", "offset", "la", "lang", "id", "#"];

/// Reads LRC ("[01:02.34]words") and plain text: synced lyrics when a line has a timestamp, plain
/// otherwise, None without words. Several stamps per line, 1 to 3 digit fractions, "[offset:±ms]",
/// metadata tags (dropped) and word timings (removed) are understood.
pub fn parse_lrc(raw: Option<&str>, source: LyricsSource) -> Option<Lyrics> {
    let raw = raw?;
    if raw.trim().is_empty() {
        return None;
    }
    let text: String = raw.chars().take(MAX_CHARS).collect();
    let text = text.trim_start_matches('\u{FEFF}');
    let mut offset = 0i64;
    let mut timed: Vec<(i64, String)> = vec![];
    let mut plain: Vec<String> = vec![];
    for line in text.lines() {
        if timed.len() >= MAX_LINES && plain.len() >= MAX_LINES {
            break;
        }
        let line = line.trim_end_matches('\r');
        // Leading stamps (spaces allowed between them).
        let mut stamps: Vec<Option<i64>> = vec![];
        let mut pos = 0;
        loop {
            let rest = &line[pos..];
            let lead = rest.len() - rest.trim_start().len();
            match stamp_at(rest.trim_start()) {
                Some((ms, n)) => {
                    stamps.push(ms);
                    pos += lead + n;
                }
                None => break,
            }
        }
        if !stamps.is_empty() {
            let words = clean(&line[pos..]);
            for ms in stamps.into_iter().take(MAX_STAMPS_PER_LINE).flatten() {
                if timed.len() < MAX_LINES {
                    timed.push((ms, words.clone()));
                }
            }
            continue;
        }
        let tl = line.trim();
        if tl.starts_with('[') && tl.ends_with(']') {
            if let Some((name, value)) = tl[1..tl.len() - 1].split_once(':') {
                let n = name.to_lowercase();
                if TAGS.contains(&n.as_str()) {
                    if n == "offset" {
                        offset = value.trim().trim_start_matches('+').parse::<i64>().unwrap_or(0).clamp(-MAX_MS, MAX_MS);
                    }
                    continue;
                }
            }
        }
        if plain.len() < MAX_LINES {
            plain.push(clean(line));
        }
    }
    if !timed.is_empty() {
        let mut lines: Vec<LyricLine> = timed.into_iter().map(|(ms, v)| LyricLine { start: Some((ms - offset).clamp(0, MAX_MS)), value: v }).collect();
        // Stable: lines with the same time keep their order.
        lines.sort_by_key(|l| l.start);
        if lines.iter().all(|l| l.value.trim().is_empty()) {
            return None;
        }
        return Some(Lyrics { synced: true, lines, source, instrumental: false });
    }
    while plain.first().is_some_and(|l| l.trim().is_empty()) {
        plain.remove(0);
    }
    while plain.last().is_some_and(|l| l.trim().is_empty()) {
        plain.pop();
    }
    if plain.is_empty() {
        return None;
    }
    Some(Lyrics { synced: false, lines: plain.into_iter().map(|v| LyricLine { start: None, value: v }).collect(), source, instrumental: false })
}

/// The server's structured lyrics: synced first, offset applied, lines sorted by time.
pub fn from_structured(list: &[StructuredLyrics]) -> Option<Lyrics> {
    let has_words = |s: &&StructuredLyrics| s.line.iter().any(|l| !l.value.trim().is_empty());
    let best = list.iter().find(|s| s.synced && has_words(s)).or_else(|| list.iter().find(has_words))?;
    let mut lines: Vec<LyricLine> = best
        .line
        .iter()
        .take(MAX_LINES)
        .map(|l| LyricLine { start: if best.synced { Some((l.start.unwrap_or(0) - best.offset).max(0)) } else { None }, value: l.value.chars().take(MAX_LINE_CHARS).collect() })
        .collect();
    if best.synced {
        lines.sort_by_key(|l| l.start);
    }
    Some(Lyrics { synced: best.synced, lines, source: LyricsSource::Server, instrumental: false })
}

/// The line being sung at `position_ms`: the last that has started, or -1 before the first.
pub fn current_index(lines: &[LyricLine], position_ms: i64) -> i64 {
    lines.iter().rposition(|l| l.start.unwrap_or(i64::MAX) <= position_ms).map(|i| i as i64).unwrap_or(-1)
}

// ---------------------------------------------------------------- resolving

/// True when `cached` can be shown without asking again.
pub fn cache_valid(cached: Option<&Cached>, now: i64, online: bool) -> bool {
    let Some(c) = cached else { return false };
    if c.lyrics.is_some() {
        return true;
    }
    if online && !c.asked_online {
        return false;
    }
    (0..NONE_TTL_MS).contains(&(now - c.at))
}

/// Asks the server, then (when it has none and `online` is given) LRCLIB. A source that fails
/// counts as unknown: nothing is cached then. When every source asked fails, the first error is
/// returned. Returns the lyrics and what to cache.
pub async fn resolve<S, O>(now: i64, server: S, online: Option<O>) -> Result<(Option<Lyrics>, Option<Cached>)>
where
    S: std::future::Future<Output = Result<Lookup>>,
    O: std::future::Future<Output = Result<Lookup>>,
{
    let mut failure: Option<anyhow::Error> = None;
    let from_server = match server.await {
        Ok(l) => Some(l),
        Err(e) => {
            failure = Some(e);
            None
        }
    };
    if let Some(Lookup::Found(l)) = from_server.clone() {
        return Ok((Some(l.clone()), Some(Cached { lyrics: Some(l), at: now, asked_online: false })));
    }
    let Some(online) = online else {
        if let Some(e) = failure {
            return Err(e);
        }
        return Ok((None, Some(Cached { lyrics: None, at: now, asked_online: false })));
    };
    let from_online = match online.await {
        Ok(l) => Some(l),
        Err(e) => {
            if failure.is_none() {
                failure = Some(e);
            }
            None
        }
    };
    if let Some(Lookup::Found(l)) = from_online.clone() {
        return Ok((Some(l.clone()), Some(Cached { lyrics: Some(l), at: now, asked_online: true })));
    }
    if let Some(e) = failure {
        if from_server.is_none() && from_online.is_none() {
            return Err(e);
        }
        return Ok((None, None));
    }
    Ok((None, Some(Cached { lyrics: None, at: now, asked_online: true })))
}

// ---------------------------------------------------------------- LRCLIB

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LrclibRecord {
    pub id: i64,
    pub track_name: Option<String>,
    pub artist_name: Option<String>,
    pub album_name: Option<String>,
    /// Seconds.
    pub duration: Option<f64>,
    pub instrumental: bool,
    pub plain_lyrics: Option<String>,
    pub synced_lyrics: Option<String>,
}

pub const LRCLIB: &str = "https://lrclib.net/";

/// Only the phone's built-in certificate authorities (webpki roots compiled in), never ones
/// someone installed; always HTTPS; no redirects.
fn lrclib_http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            // (No Referer: after a redirect it would give the full address here to the other server.)
            .referer(false)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(format!("NaviCtrl/{} (https://github.com/VoidedKN0X/NaviCtrl)", super::VERSION))
            .build()
            .expect("lrclib client")
    })
}

pub fn get_url(base: &str, song: &Song) -> Option<String> {
    let title = song.title.trim();
    let artist = song.artist.as_deref().map(str::trim).filter(|a| !a.is_empty())?;
    if title.is_empty() {
        return None;
    }
    let mut u = url::Url::parse(base).ok()?.join("api/get").ok()?;
    {
        let mut q = u.query_pairs_mut();
        q.append_pair("track_name", title).append_pair("artist_name", artist);
        if let Some(a) = song.album.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            q.append_pair("album_name", a);
        }
        if let Some(d) = song.duration.filter(|d| (1..=3600).contains(d)) {
            q.append_pair("duration", &d.to_string());
        }
    }
    Some(u.to_string())
}

pub fn search_url(base: &str, song: &Song) -> Option<String> {
    let title = song.title.trim();
    let artist = song.artist.as_deref().map(str::trim).filter(|a| !a.is_empty())?;
    if title.is_empty() {
        return None;
    }
    let mut u = url::Url::parse(base).ok()?.join("api/search").ok()?;
    u.query_pairs_mut().append_pair("track_name", title).append_pair("artist_name", artist);
    Some(u.to_string())
}

/// The best search result: within a few seconds of the song's length, synced before plain, then closest.
pub fn pick_best(results: &[LrclibRecord], song: &Song) -> Option<LrclibRecord> {
    let dur = song.duration.filter(|d| *d > 0).map(|d| d as f64);
    let has = |s: &Option<String>| s.as_deref().is_some_and(|x| !x.trim().is_empty());
    let mut list: Vec<&LrclibRecord> = results
        .iter()
        .filter(|r| r.instrumental || has(&r.synced_lyrics) || has(&r.plain_lyrics))
        .filter(|r| match (dur, r.duration) {
            (Some(d), Some(rd)) => (rd - d).abs() <= 3.0,
            _ => true,
        })
        .collect();
    let rank = |r: &LrclibRecord| if r.instrumental { 2 } else if has(&r.synced_lyrics) { 0 } else { 1 };
    let diff = |r: &LrclibRecord| match (dur, r.duration) {
        (Some(d), Some(rd)) => (rd - d).abs(),
        _ => 0.0,
    };
    list.sort_by(|a, b| rank(a).cmp(&rank(b)).then(diff(a).partial_cmp(&diff(b)).unwrap_or(std::cmp::Ordering::Equal)));
    list.first().map(|r| (*r).clone())
}

/// Synced lyrics when the record has them, otherwise plain ones; instrumental songs marked.
pub fn record_lyrics(rec: Option<&LrclibRecord>) -> Option<Lyrics> {
    let rec = rec?;
    if let Some(l) = parse_lrc(rec.synced_lyrics.as_deref(), LyricsSource::Lrclib).filter(|l| l.synced) {
        return Some(l);
    }
    if let Some(mut l) = parse_lrc(rec.plain_lyrics.as_deref(), LyricsSource::Lrclib) {
        l.synced = false;
        for line in l.lines.iter_mut() {
            line.start = None;
        }
        return Some(l);
    }
    if rec.instrumental {
        return Some(Lyrics { synced: false, lines: vec![], source: LyricsSource::Lrclib, instrumental: true });
    }
    None
}

/// The body of a successful answer, None for 404. Other errors fail, so nothing is cached for them.
async fn fetch(u: &str) -> Result<Option<String>> {
    use futures_util::StreamExt;
    let resp = lrclib_http().get(u).header("Accept", "application/json").send().await?;
    if resp.status().as_u16() == 404 {
        return Ok(None);
    }
    if !resp.status().is_success() {
        anyhow::bail!("LRCLIB {}", resp.status().as_u16());
    }
    if resp.content_length().is_some_and(|l| l as usize > MAX_BODY) {
        anyhow::bail!("LRCLIB answer too big");
    }
    let mut body = Vec::new();
    let mut s = resp.bytes_stream();
    while let Some(chunk) = s.next().await {
        body.extend_from_slice(&chunk?);
        if body.len() > MAX_BODY {
            anyhow::bail!("LRCLIB answer too big");
        }
    }
    Ok(Some(String::from_utf8_lossy(&body).to_string()))
}

/// Lyrics for `song` from LRCLIB, or Lookup::None. Network trouble fails.
pub async fn lrclib_find(song: &Song) -> Result<Lookup> {
    let base = crate::hook!("NAVICTRL_LRCLIB").unwrap_or_else(|_| LRCLIB.to_string());
    if let Some(u) = get_url(&base, song) {
        if let Some(body) = fetch(&u).await? {
            let rec: Option<LrclibRecord> = serde_json::from_str(&body).ok();
            if let Some(l) = record_lyrics(rec.as_ref()) {
                return Ok(Lookup::Found(l));
            }
        }
    }
    let Some(u) = search_url(&base, song) else { return Ok(Lookup::None) };
    let list: Vec<LrclibRecord> = fetch(&u).await?.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default();
    Ok(record_lyrics(pick_best(&list, song).as_ref()).map(Lookup::Found).unwrap_or(Lookup::None))
}

// ---------------------------------------------------------------- the cache on the phone

static LOCK: Mutex<u32> = Mutex::new(0);

fn root() -> PathBuf {
    gtk::glib::user_cache_dir().join("navictrl").join("lyrics")
}

fn account_dir(account_key: &str) -> String {
    super::md5_hex(account_key)[..12].to_string()
}

fn file_for(account_key: &str, song_id: &str) -> PathBuf {
    // Song ids come from the server: hashed, never used as a file name directly.
    root().join(account_dir(account_key)).join(format!("{}.json", &super::sha256_hex(song_id)[..32]))
}

fn read_cached(file: &PathBuf) -> Option<Cached> {
    if std::fs::metadata(file).map(|m| m.len() > 1024 * 1024).unwrap_or(true) {
        return None;
    }
    let mut s = Sealed::new(file.clone());
    match s.read_asking() {
        Read::Ok(b) => serde_json::from_slice(&b).ok(),
        Read::Unreadable if s.silent => None,
        // Only a cache: an entry that can't be opened goes, and the song is looked up again.
        Read::Unreadable => {
            let _ = std::fs::remove_file(file);
            None
        }
        Read::Missing => None,
    }
}

fn write_cached(file: &PathBuf, c: &Cached) {
    let Ok(mut n) = LOCK.lock() else { return };
    if let Ok(j) = serde_json::to_vec(c) {
        Sealed::new(file.clone()).write(&j);
    }
    *n += 1;
    if *n % 50 == 1 {
        trim();
    }
}

/// Keeps the cache bounded: the oldest entries go first.
fn trim() {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = vec![];
    if let Ok(dirs) = std::fs::read_dir(root()) {
        for d in dirs.flatten() {
            if let Ok(rd) = std::fs::read_dir(d.path()) {
                for f in rd.flatten() {
                    if let Ok(m) = f.metadata() {
                        files.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), f.path()));
                    }
                }
            }
        }
    }
    if files.len() <= MAX_ENTRIES {
        return;
    }
    files.sort();
    let extra = files.len() - MAX_ENTRIES;
    for (_, p) in files.into_iter().take(extra) {
        let _ = std::fs::remove_file(p);
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Lyrics for `song` of the account `account_key`; `refresh` ("Search again") skips the cache.
pub async fn lyrics(client: super::Client, account_key: String, song: Song, refresh: bool, online_setting: bool) -> Result<Option<Lyrics>> {
    let online = online_setting && !client.is_local();
    let file = file_for(&account_key, &song.id);
    let now = now_ms();
    if !refresh {
        let f2 = file.clone();
        let cached = tokio::task::spawn_blocking(move || read_cached(&f2)).await.ok().flatten();
        if cache_valid(cached.as_ref(), now, online) {
            return Ok(cached.and_then(|c| c.lyrics));
        }
    }
    let s2 = song.clone();
    let server = async move { client.server_lyrics(&s2).await };
    let online_fut = if online {
        let s3 = song.clone();
        Some(async move { lrclib_find(&s3).await })
    } else {
        None
    };
    let (lyrics, cache) = resolve(now, server, online_fut).await?;
    if let Some(c) = cache {
        let _ = tokio::task::spawn_blocking(move || write_cached(&file, &c)).await;
    }
    Ok(lyrics)
}

/// Signing out: that account's lyrics go.
pub fn forget_account(account_key: &str) {
    let _ = std::fs::remove_dir_all(root().join(account_dir(account_key)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_basic() {
        let l = parse_lrc(Some("[ar:X]\n[00:12.00][01:30.5]chorus <00:12.30>word\n[00:01.005]first\n"), LyricsSource::Server).unwrap();
        assert!(l.synced);
        assert_eq!(l.lines[0].start, Some(1005));
        assert_eq!(l.lines[1].value, "chorus word");
        assert_eq!(l.lines[2].start, Some(90500));
    }

    #[test]
    fn lrc_offset_and_plain() {
        let l = parse_lrc(Some("[offset:+500]\n[00:02.00]a"), LyricsSource::Server).unwrap();
        assert_eq!(l.lines[0].start, Some(1500));
        let p = parse_lrc(Some("\n[Chorus: Someone]\nhello\n\n"), LyricsSource::Server).unwrap();
        assert!(!p.synced);
        assert_eq!(p.lines.len(), 2);
        assert!(parse_lrc(Some("  "), LyricsSource::Server).is_none());
        assert!(parse_lrc(Some("[00:61.00]bad"), LyricsSource::Server).is_none());
    }

    #[test]
    fn cache_rules() {
        let none = Cached { lyrics: None, at: 0, asked_online: false };
        assert!(cache_valid(Some(&none), 1000, false));
        assert!(!cache_valid(Some(&none), 1000, true));
        assert!(!cache_valid(Some(&none), NONE_TTL_MS + 1, false));
    }

    #[test]
    fn best_pick() {
        let song = Song { title: "A".into(), artist: Some("B".into()), duration: Some(200), ..Default::default() };
        let recs = vec![
            LrclibRecord { id: 1, duration: Some(260.0), synced_lyrics: Some("[00:01.00]x".into()), ..Default::default() },
            LrclibRecord { id: 2, duration: Some(201.0), plain_lyrics: Some("y".into()), ..Default::default() },
            LrclibRecord { id: 3, duration: Some(199.0), synced_lyrics: Some("[00:01.00]z".into()), ..Default::default() },
        ];
        assert_eq!(pick_best(&recs, &song).unwrap().id, 3);
        assert!(get_url(LRCLIB, &song).unwrap().contains("duration=200"));
    }

    /// Asks the real LRCLIB (read-only): `cargo test -- --ignored lrclib_live`.
    #[test]
    #[ignore]
    fn lrclib_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let song = Song { title: "Bohemian Rhapsody".into(), artist: Some("Queen".into()), album: Some("A Night at the Opera".into()), duration: Some(355), ..Default::default() };
        match rt.block_on(lrclib_find(&song)).unwrap() {
            Lookup::Found(l) => {
                assert!(l.synced && l.lines.len() > 20);
                assert_eq!(l.source, LyricsSource::Lrclib);
            }
            Lookup::None => panic!("no lyrics"),
        }
    }

    #[test]
    fn current() {
        let lines = vec![LyricLine { start: Some(0), value: "a".into() }, LyricLine { start: Some(5000), value: "b".into() }];
        assert_eq!(current_index(&lines, 4999), 0);
        assert_eq!(current_index(&lines, 5000), 1);
    }
}
