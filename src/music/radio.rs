// SPDX-License-Identifier: GPL-3.0-only
//! Internet radio (Radio.kt). A station is an address on the server's list; the phone plays it straight
//! from the broadcaster. Nothing of your account goes along: stations use a connection of their own,
//! without the sign-in.

use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Result, anyhow};

use crate::api::models::{RadioStation, Song};

/// Biggest playlist file (.m3u, .pls) that is read to find the stream in it.
const MAX_PLAYLIST: usize = 64 * 1024;

/// Addresses that lead to a small text file with the real stream address in it.
fn is_playlist_file(u: &url::Url) -> bool {
    let p = u.path().to_lowercase();
    p.ends_with(".m3u") || p.ends_with(".pls") || p.ends_with(".m3u8")
}

/// What a playlist file holds.
#[derive(Debug, PartialEq)]
enum Found {
    Stream(String),
    /// HLS: the file itself is what the player opens.
    Hls,
    Nothing,
}

fn stream_in(playlist: &str) -> Found {
    if playlist.contains("#EXT-X-") {
        return Found::Hls;
    }
    for line in playlist.lines() {
        let l = line.trim().trim_start_matches('\u{feff}');
        // .pls: "File1=http://…"; .m3u: the address on a line of its own.
        let at = match l.split_once('=') {
            Some((k, v)) if k.len() >= 4 && k.is_char_boundary(4) && k[..4].eq_ignore_ascii_case("file") => v.trim(),
            _ => l,
        };
        if web(at).is_some() {
            return Found::Stream(at.to_string());
        }
    }
    Found::Nothing
}

/// `s` as a web address, if it is one.
fn web(s: &str) -> Option<url::Url> {
    url::Url::parse(s.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| reqwest::Client::builder().referer(false).connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(20)).user_agent(format!("NaviCtrl/{} (Linux)", crate::api::VERSION)).build().expect("http client"))
}

/// The address to play for `station`: its own, or the one inside its playlist file. None: nothing
/// NaviCtrl can play.
pub async fn resolve(station: &RadioStation) -> Result<Option<String>> {
    let Some(u) = web(&station.stream_url) else { return Ok(None) };
    if !is_playlist_file(&u) {
        return Ok(Some(u.to_string()));
    }
    let mut r = http().get(u.clone()).send().await?;
    if !r.status().is_success() {
        return Err(anyhow!("HTTP {}", r.status().as_u16()));
    }
    let mut body = vec![];
    while body.len() < MAX_PLAYLIST {
        let Some(c) = r.chunk().await? else { break };
        body.extend_from_slice(&c);
    }
    body.truncate(MAX_PLAYLIST);
    Ok(match stream_in(&String::from_utf8_lossy(&body)) {
        Found::Stream(s) => Some(s),
        Found::Hls => Some(u.to_string()),
        Found::Nothing => None,
    })
}

/// The station's server, as the lists show it.
pub fn host(station: &RadioStation) -> String {
    web(&station.stream_url).and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default()
}

/// What to call it: its name, else its server.
pub fn name(station: &RadioStation) -> String {
    if station.name.trim().is_empty() { host(station) } else { station.name.trim().to_string() }
}

pub fn not_encrypted(station: &RadioStation) -> bool {
    web(&station.stream_url).is_some_and(|u| u.scheme() == "http")
}

/// The station as the queue's one item, playing `url`.
pub fn song(station: &RadioStation, url: String) -> Song {
    Song { id: format!("{}{}", Song::RADIO_PREFIX, station.id), title: name(station), radio_url: Some(url), ..Default::default() }
}

/// What a station says is on now ("Artist - Title"), fit for one line; None when it says nothing.
pub fn on_air(line: &str) -> Option<String> {
    let one: String = line.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().take(200).collect();
    one.chars().any(char::is_alphanumeric).then_some(one)
}

/// Stations are never saved or sent to the server: the queue without them, at the song you were at
/// (from its start when a station was playing).
pub fn without(queue: Vec<Song>, index: usize, position_ms: i64) -> (Vec<Song>, usize, i64) {
    if !queue.iter().any(Song::is_radio) {
        return (queue, index, position_ms);
    }
    let at_radio = queue.get(index).is_none_or(Song::is_radio);
    let before = queue.iter().take(index).filter(|s| !s.is_radio()).count();
    let songs: Vec<Song> = queue.into_iter().filter(|s| !s.is_radio()).collect();
    let index = before.min(songs.len().saturating_sub(1));
    (songs, index, if at_radio { 0 } else { position_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn station(url: &str) -> RadioStation {
        RadioStation { id: "7".into(), name: "Radio Example".into(), stream_url: url.into() }
    }

    #[test]
    fn playlists() {
        assert_eq!(stream_in("[playlist]\r\nNumberOfEntries=1\r\nFile1=http://radio.example.org:8000/live\r\nTitle1=x"), Found::Stream("http://radio.example.org:8000/live".into()));
        assert_eq!(stream_in("\u{feff}#EXTM3U\n#EXTINF:-1,Radio\nhttps://radio.example.org/live?a=1"), Found::Stream("https://radio.example.org/live?a=1".into()));
        assert_eq!(stream_in("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlow.m3u8"), Found::Hls);
        assert_eq!(stream_in("<html>nothing</html>"), Found::Nothing);
        assert_eq!(stream_in("File1=file:///etc/passwd"), Found::Nothing);
    }

    #[test]
    fn stations() {
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        assert_eq!(rt.block_on(resolve(&station(" https://radio.example.org/live "))).unwrap(), Some("https://radio.example.org/live".into()));
        assert_eq!(rt.block_on(resolve(&station("file:///home/alice/x.mp3"))).unwrap(), None);
        assert!(not_encrypted(&station("http://radio.example.org/")) && !not_encrypted(&station("https://radio.example.org/")));
        let unnamed = RadioStation { name: " ".into(), ..station("http://radio.example.org:8000/live") };
        assert_eq!(name(&unnamed), "radio.example.org");
        assert!(song(&unnamed, String::new()).is_radio());
    }

    #[test]
    fn now_on_air() {
        assert_eq!(on_air(" The Placeholders -\n Tin Roof\0"), Some("The Placeholders - Tin Roof".into()));
        assert_eq!(on_air(" - "), None);
    }

    #[test]
    fn never_saved() {
        let s = |id: &str| Song { id: id.into(), ..Default::default() };
        let r = song(&station("http://radio.example.org/"), String::new());
        let ids = |q: &[Song]| q.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        let (q, i, p) = without(vec![s("a"), s("b")], 1, 5000);
        assert_eq!((ids(&q), i, p), (vec!["a".to_string(), "b".into()], 1, 5000));
        assert!(without(vec![r.clone()], 0, 5000).0.is_empty());
        let (q, i, p) = without(vec![r.clone(), s("a"), s("b")], 2, 5000);
        assert_eq!((ids(&q), i, p), (vec!["a".to_string(), "b".into()], 1, 5000));
        assert_eq!(without(vec![r, s("a")], 0, 5000).2, 0);
    }
}
