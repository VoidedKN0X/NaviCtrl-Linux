// SPDX-License-Identifier: GPL-3.0-only
//! The Subsonic endpoints NaviCtrl uses (SubsonicApi.kt).

use std::collections::HashSet;

use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;

use super::models::*;
use super::{ApiError, Client, Params, api_err};
use crate::api::lyrics::{self, Lookup};
use crate::i18n::t;

#[derive(Deserialize, Default)]
#[serde(default)]
struct SongList {
    song: Vec<Song>,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RadioList {
    internet_radio_station: Vec<RadioStation>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct PlaylistList {
    playlist: Vec<Playlist>,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct LyricsList {
    structured_lyrics: Vec<StructuredLyrics>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct LegacyLyrics {
    value: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct ShareList {
    share: Vec<Share>,
}
/// Server facts read while signing in.
#[derive(Clone, Debug, Default)]
pub struct ServerInfo {
    pub kind: Option<String>,
    pub server_version: Option<String>,
}

fn code_of(e: &anyhow::Error) -> Option<i64> {
    e.downcast_ref::<ApiError>().map(|a| a.code)
}

fn s(v: impl ToString) -> String {
    v.to_string()
}

impl Client {
    pub async fn ping(&self) -> Result<ServerInfo> {
        let r = self.call("ping", vec![]).await?;
        Ok(ServerInfo {
            kind: r.get("type").and_then(Value::as_str).map(str::to_string),
            server_version: r.get("serverVersion").and_then(Value::as_str).map(str::to_string),
        })
    }

    pub async fn user(&self) -> Result<SubsonicUser> {
        self.get("getUser", "user", vec![("username", self.username.clone())]).await
    }

    pub async fn album(&self, id: &str) -> Result<Album> {
        self.get("getAlbum", "album", vec![("id", s(id))]).await
    }

    pub async fn artist(&self, id: &str) -> Result<Artist> {
        self.get("getArtist", "artist", vec![("id", s(id))]).await
    }

    pub async fn artist_info(&self, id: &str) -> Result<ArtistInfo> {
        self.get("getArtistInfo2", "artistInfo2", vec![("id", s(id)), ("count", s(12))]).await
    }

    pub async fn top_songs(&self, artist_name: &str, count: usize) -> Result<Vec<Song>> {
        Ok(self.get::<SongList>("getTopSongs", "topSongs", vec![("artist", s(artist_name)), ("count", s(count))]).await?.song)
    }

    pub async fn similar_songs(&self, id: &str, count: usize) -> Result<Vec<Song>> {
        Ok(self.get::<SongList>("getSimilarSongs2", "similarSongs2", vec![("id", s(id)), ("count", s(count))]).await?.song)
    }

    pub async fn song(&self, id: &str) -> Result<Song> {
        self.get("getSong", "song", vec![("id", s(id))]).await
    }

    pub async fn random_songs(&self, size: usize) -> Result<Vec<Song>> {
        Ok(self.get::<SongList>("getRandomSongs", "randomSongs", vec![("size", s(size))]).await?.song)
    }

    pub async fn playlists(&self) -> Result<Vec<Playlist>> {
        Ok(self.get::<PlaylistList>("getPlaylists", "playlists", vec![]).await?.playlist)
    }

    /// The internet radio stations set up on the server, by name.
    pub async fn radio_stations(&self) -> Result<Vec<RadioStation>> {
        let mut l = self.get::<RadioList>("getInternetRadioStations", "internetRadioStations", vec![]).await?.internet_radio_station;
        l.retain(|s| !s.stream_url.trim().is_empty());
        l.sort_by_key(|s| s.name.to_lowercase());
        Ok(l)
    }

    pub async fn playlist(&self, id: &str) -> Result<Playlist> {
        self.get("getPlaylist", "playlist", vec![("id", s(id))]).await
    }

    pub async fn create_playlist(&self, name: &str, song_ids: &[String]) -> Result<Playlist> {
        let mut p: Params = vec![("name", s(name))];
        p.extend(song_ids.iter().map(|i| ("songId", i.clone())));
        self.get("createPlaylist", "playlist", p).await
    }

    pub async fn update_playlist(&self, id: &str, name: Option<&str>, add: &[String], remove_indexes: &[usize]) -> Result<()> {
        let mut p: Params = vec![("playlistId", s(id))];
        if let Some(n) = name {
            p.push(("name", s(n)));
        }
        p.extend(add.iter().map(|i| ("songIdToAdd", i.clone())));
        p.extend(remove_indexes.iter().map(|i| ("songIndexToRemove", s(i))));
        self.call("updatePlaylist", p).await.map(|_| ())
    }

    pub async fn delete_playlist(&self, id: &str) -> Result<()> {
        self.call("deletePlaylist", vec![("id", s(id))]).await.map(|_| ())
    }

    pub async fn starred(&self) -> Result<Starred> {
        self.get("getStarred2", "starred2", vec![]).await
    }

    /// Favourite (or not) a song, album or artist.
    pub async fn set_star(&self, kind: StarKind, id: &str, starred: bool) -> Result<()> {
        self.call(if starred { "star" } else { "unstar" }, vec![(kind.param(), s(id))]).await.map(|_| ())
    }

    /// A song's rating: 1 to 5 stars, 0 takes the rating away.
    pub async fn set_rating(&self, id: &str, rating: i64) -> Result<()> {
        self.call("setRating", vec![("id", s(id)), ("rating", rating.clamp(0, 5).to_string())]).await.map(|_| ())
    }

    pub async fn search(&self, query: &str) -> Result<SearchResult> {
        self.get("search3", "searchResult3", vec![("query", s(query)), ("artistCount", s(10)), ("albumCount", s(20)), ("songCount", s(40))]).await
    }

    pub async fn scrobble(&self, id: &str, submission: bool) -> Result<()> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        self.call("scrobble", vec![("id", s(id)), ("submission", s(submission)), ("time", s(now))]).await.map(|_| ())
    }

    /// The server's lyrics for `song`: OpenSubsonic getLyricsBySongId (structured, synced) when the
    /// server offers songLyrics, otherwise the classic getLyrics by artist and title (plain text,
    /// which some servers fill with LRC; read as synced then).
    pub async fn server_lyrics(&self, song: &Song) -> Result<Lookup> {
        if self.extensions().await.contains("songLyrics") {
            let l: LyricsList = self.get("getLyricsBySongId", "lyricsList", vec![("id", song.id.clone())]).await?;
            return Ok(lyrics::from_structured(&l.structured_lyrics).map(Lookup::Found).unwrap_or(Lookup::None));
        }
        let Some(artist) = song.artist.clone().filter(|a| !a.trim().is_empty()) else { return Ok(Lookup::None) };
        let plain = match self.get::<LegacyLyrics>("getLyrics", "lyrics", vec![("artist", artist), ("title", song.title.clone())]).await {
            Ok(l) => l.value,
            Err(e) if code_of(&e) == Some(70) => None,
            Err(e) => return Err(e),
        };
        Ok(lyrics::parse_lrc(plain.as_deref(), LyricsSource::Server).map(Lookup::Found).unwrap_or(Lookup::None))
    }

    /// The play queue saved on the server, or None when there is none.
    pub async fn play_queue(&self) -> Result<Option<PlayQueue>> {
        let r = match self.call("getPlayQueue", vec![]).await {
            Ok(r) => r,
            Err(e) if code_of(&e) == Some(70) => return Ok(None),
            Err(e) => return Err(e),
        };
        let Some(el) = r.get("playQueue").filter(|v| v.is_object()) else { return Ok(None) };
        let q: PlayQueue = serde_json::from_value(el.clone())?;
        Ok(if q.entry.is_empty() { None } else { Some(q) })
    }

    /// Saves the play queue on the server. With formPost the songs go in the body, so long queues
    /// fit; otherwise a shorter window around the current song goes in the address. Returns how
    /// many songs were sent. `client` names this phone.
    pub async fn save_play_queue(&self, ids: &[String], current_index: usize, position_ms: i64, client: &str) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let form = self.supports_form_post().await;
        let (before, max) = if form { (200, 1000) } else { (20, 150) };
        let last = ids.len() - 1;
        let from = current_index.saturating_sub(before).min(last);
        let window: Vec<String> = ids.iter().skip(from).take(max).cloned().collect();
        let current = ids[current_index.min(last)].clone();
        let mut p: Params = window.iter().map(|i| ("id", i.clone())).collect();
        p.push(("current", current));
        p.push(("position", s(position_ms.max(0))));
        if form {
            self.call_form("savePlayQueue", p, client).await?;
        } else {
            self.call_as("savePlayQueue", p, client).await?;
        }
        Ok(window.len())
    }

    async fn supports_form_post(&self) -> bool {
        if let Some(v) = self.form_post() {
            return v;
        }
        let v = self.extensions().await.contains("formPost");
        self.set_form_post(v);
        v
    }

    /// The OpenSubsonic extensions the server offers. Asked once per sign-in; empty on plain
    /// Subsonic servers (network trouble isn't remembered).
    pub async fn extensions(&self) -> HashSet<String> {
        if let Some(e) = self.shared_extensions() {
            return e;
        }
        match self.call("getOpenSubsonicExtensions", vec![]).await {
            Ok(r) => {
                let names: HashSet<String> = r.get("openSubsonicExtensions").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.get("name").and_then(Value::as_str).map(str::to_string)).collect()).unwrap_or_default();
                self.set_extensions(names.clone());
                names
            }
            Err(e) if e.downcast_ref::<ApiError>().is_some() => {
                self.set_extensions(HashSet::new());
                HashSet::new()
            }
            Err(_) => HashSet::new(),
        }
    }

    /// Every share link you can see. Navidrome answers 501 when EnableSharing is off.
    pub async fn shares(&self) -> Result<Vec<Share>> {
        sharing(self.get::<ShareList>("getShares", "shares", vec![]).await).map(|l| l.share)
    }

    /// Makes a public link to the albums, playlists or songs in `ids` (one kind). The server sets the expiry.
    pub async fn create_share(&self, ids: &[String], description: &str) -> Result<Share> {
        let mut p: Params = ids.iter().map(|i| ("id", i.clone())).collect();
        if !description.trim().is_empty() {
            p.push(("description", s(description)));
        }
        let l = sharing(self.get::<ShareList>("createShare", "shares", p).await)?;
        match l.share.into_iter().next() {
            Some(sh) if !sh.url.is_empty() => Ok(sh),
            _ => api_err(0, t("The server didn't return a link")),
        }
    }

    pub async fn delete_share(&self, id: &str) -> Result<()> {
        sharing(self.call("deleteShare", vec![("id", s(id))]).await).map(|_| ())
    }

    pub async fn scan_status(&self) -> Result<ScanStatus> {
        self.get("getScanStatus", "scanStatus", vec![]).await
    }

    pub async fn start_scan(&self) -> Result<ScanStatus> {
        self.get("startScan", "scanStatus", vec![]).await
    }
}

fn sharing<T>(r: Result<T>) -> Result<T> {
    match r {
        Err(e) if code_of(&e) == Some(501) => api_err(501, t("Sharing is turned off on your server. Turn on EnableSharing in Navidrome's settings to use share links.")),
        x => x,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarKind {
    Song,
    Album,
    Artist,
}

impl StarKind {
    fn param(self) -> &'static str {
        match self {
            StarKind::Song => "id",
            StarKind::Album => "albumId",
            StarKind::Artist => "artistId",
        }
    }
}

/// Rough plain text from the HTML biographies Last.fm provides.
pub fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    // Links (with their text) go: Last.fm ends every biography with "Read more on Last.fm".
    while let Some(i) = rest.find("<a ") {
        out.push_str(&rest[..i]);
        match rest[i..].find("</a>") {
            Some(j) => rest = &rest[i + j + 4..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    let mut plain = String::with_capacity(out.len());
    let mut in_tag = false;
    for c in out.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => plain.push(c),
            _ => {}
        }
    }
    plain.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").trim().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn strips() {
        assert_eq!(super::strip_html("A <b>band</b>. <a href=\"x\">Read more on Last.fm</a>"), "A band.");
    }
}

