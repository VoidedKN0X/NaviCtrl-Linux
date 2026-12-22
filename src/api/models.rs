// SPDX-License-Identifier: GPL-3.0-only
//! What the server sends (Models.kt). Lenient: servers add fields over time and leave others out,
//! and a number that comes as text is still read.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::i18n::t;

/// A number that may come as a number or as text; anything else is None.
fn de_opt_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    })
}

fn de_i64<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(de_opt_i64(d)?.unwrap_or(0))
}

fn de_opt_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        _ => None,
    })
}

fn de_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Bool(b) => b,
        Value::String(s) => s == "true",
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    })
}

fn de_opt_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    })
}

fn de_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(de_opt_string(d)?.unwrap_or_default())
}

/// A list that may be missing, null, or (some servers) a single object.
fn de_list<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => a.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(),
        v @ Value::Object(_) => serde_json::from_value(v).ok().into_iter().collect(),
        _ => vec![],
    })
}

/// OpenSubsonic ReplayGain values: gains in dB, peaks linear. Every field is optional.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplayGain {
    #[serde(deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub track_gain: Option<f64>,
    #[serde(deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub album_gain: Option<f64>,
    #[serde(deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub track_peak: Option<f64>,
    #[serde(deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub album_peak: Option<f64>,
    #[serde(deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub base_gain: Option<f64>,
    /// Gain the server suggests for files without ReplayGain tags.
    #[serde(deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub fallback_gain: Option<f64>,
}

impl ReplayGain {
    pub fn is_empty(&self) -> bool {
        self.track_gain.is_none() && self.album_gain.is_none() && self.fallback_gain.is_none()
    }
}

/// A track. Shared by the API, the queue, downloads and the saved queue.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Song {
    #[serde(deserialize_with = "de_string")]
    pub id: String,
    #[serde(deserialize_with = "de_string")]
    pub title: String,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub album_id: Option<String>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub artist_id: Option<String>,
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub track: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub disc_number: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub year: Option<i64>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub cover_art: Option<String>,
    /// Seconds.
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub duration: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub bit_rate: Option<i64>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    #[serde(deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub starred: Option<String>,
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub user_rating: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub play_count: Option<i64>,
    #[serde(deserialize_with = "de_bool")]
    pub is_dir: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_gain: Option<ReplayGain>,
    /// A radio station's stream address (such an item is never saved or sent to the server).
    #[serde(skip)]
    pub radio_url: Option<String>,
}

/// An internet radio station your server knows. Listening goes straight to the station.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RadioStation {
    #[serde(deserialize_with = "de_string")]
    pub id: String,
    #[serde(deserialize_with = "de_string")]
    pub name: String,
    #[serde(deserialize_with = "de_string")]
    pub stream_url: String,
}

impl Song {
    pub const RADIO_PREFIX: &str = "radio:";

    /// A radio station in the queue: live, so no length, no rating, no lyrics.
    pub fn is_radio(&self) -> bool {
        self.id.starts_with(Self::RADIO_PREFIX)
    }

    /// "Artist · Album" (or just the artist).
    pub fn subtitle(&self, show_album: bool) -> String {
        let mut parts: Vec<&str> = vec![];
        if let Some(a) = self.artist.as_deref().filter(|s| !s.is_empty()) {
            parts.push(a);
        }
        if show_album {
            if let Some(a) = self.album.as_deref().filter(|s| !s.is_empty()) {
                parts.push(a);
            }
        }
        parts.join("  ·  ")
    }
}

/// The play queue saved on the server (getPlayQueue), shared between the user's devices and apps.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayQueue {
    #[serde(deserialize_with = "de_opt_string")]
    pub current: Option<String>,
    /// Milliseconds into the current song.
    #[serde(deserialize_with = "de_i64")]
    pub position: i64,
    #[serde(deserialize_with = "de_opt_string")]
    pub username: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub changed: Option<String>,
    /// The app (Subsonic client name) that saved it.
    #[serde(deserialize_with = "de_opt_string")]
    pub changed_by: Option<String>,
    #[serde(deserialize_with = "de_list")]
    pub entry: Vec<Song>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Album {
    #[serde(deserialize_with = "de_string")]
    pub id: String,
    #[serde(deserialize_with = "de_string")]
    pub name: String,
    #[serde(deserialize_with = "de_opt_string")]
    pub artist: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub artist_id: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub cover_art: Option<String>,
    #[serde(deserialize_with = "de_i64")]
    pub song_count: i64,
    #[serde(deserialize_with = "de_i64")]
    pub duration: i64,
    #[serde(deserialize_with = "de_opt_i64")]
    pub year: Option<i64>,
    #[serde(deserialize_with = "de_opt_string")]
    pub genre: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub created: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub starred: Option<String>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub play_count: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub user_rating: Option<i64>,
    #[serde(deserialize_with = "de_list")]
    pub song: Vec<Song>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Artist {
    #[serde(deserialize_with = "de_string")]
    pub id: String,
    #[serde(deserialize_with = "de_string")]
    pub name: String,
    #[serde(deserialize_with = "de_opt_string")]
    pub cover_art: Option<String>,
    #[serde(deserialize_with = "de_i64")]
    pub album_count: i64,
    #[serde(deserialize_with = "de_opt_string")]
    pub starred: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub artist_image_url: Option<String>,
    #[serde(deserialize_with = "de_list")]
    pub album: Vec<Album>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistInfo {
    #[serde(deserialize_with = "de_opt_string")]
    pub biography: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub large_image_url: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub medium_image_url: Option<String>,
    #[serde(deserialize_with = "de_list")]
    pub similar_artist: Vec<Artist>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Playlist {
    #[serde(deserialize_with = "de_string")]
    pub id: String,
    #[serde(deserialize_with = "de_string")]
    pub name: String,
    #[serde(deserialize_with = "de_opt_string")]
    pub comment: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub owner: Option<String>,
    #[serde(deserialize_with = "de_bool")]
    pub public: bool,
    #[serde(deserialize_with = "de_i64")]
    pub song_count: i64,
    #[serde(deserialize_with = "de_i64")]
    pub duration: i64,
    #[serde(deserialize_with = "de_opt_string")]
    pub created: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub changed: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub cover_art: Option<String>,
    /// OpenSubsonic: songs can't be added or removed (smart or synced playlist, or someone else's).
    #[serde(deserialize_with = "de_bool")]
    pub readonly: bool,
    #[serde(deserialize_with = "de_list")]
    pub entry: Vec<Song>,
}

impl Playlist {
    /// Yours to rename or delete. Servers that leave the owner out only return your own to edit.
    pub fn owned_by(&self, username: &str) -> bool {
        self.owner.as_deref().is_none_or(|o| o.eq_ignore_ascii_case(username))
    }
    /// Yours, and songs can be added and removed.
    pub fn songs_editable_by(&self, username: &str) -> bool {
        self.owned_by(username) && !self.readonly
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchResult {
    #[serde(deserialize_with = "de_list")]
    pub artist: Vec<Artist>,
    #[serde(deserialize_with = "de_list")]
    pub album: Vec<Album>,
    #[serde(deserialize_with = "de_list")]
    pub song: Vec<Song>,
}

pub type Starred = SearchResult;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LyricLine {
    #[serde(deserialize_with = "de_opt_i64", skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    #[serde(deserialize_with = "de_string")]
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StructuredLyrics {
    #[serde(deserialize_with = "de_opt_string")]
    pub lang: Option<String>,
    #[serde(deserialize_with = "de_bool")]
    pub synced: bool,
    #[serde(deserialize_with = "de_i64")]
    pub offset: i64,
    #[serde(deserialize_with = "de_list")]
    pub line: Vec<LyricLine>,
}

/// Where a song's lyrics came from.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum LyricsSource {
    #[default]
    Server,
    Lrclib,
}

/// Lyrics ready to show: lines with an optional start in ms, sorted by time when synced.
/// `instrumental` marks a song LRCLIB knows has no words.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Lyrics {
    pub synced: bool,
    pub lines: Vec<LyricLine>,
    pub source: LyricsSource,
    pub instrumental: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScanStatus {
    #[serde(deserialize_with = "de_bool")]
    pub scanning: bool,
    #[serde(deserialize_with = "de_i64")]
    pub count: i64,
    #[serde(deserialize_with = "de_i64")]
    pub folder_count: i64,
    #[serde(deserialize_with = "de_opt_string")]
    pub last_scan: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubsonicUser {
    #[serde(deserialize_with = "de_string")]
    pub username: String,
    #[serde(deserialize_with = "de_bool")]
    pub admin_role: bool,
}

/// A song as Navidrome's own API returns it (the sortable all-songs list).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NativeSong {
    #[serde(deserialize_with = "de_string")]
    pub id: String,
    #[serde(deserialize_with = "de_string")]
    pub title: String,
    #[serde(deserialize_with = "de_opt_string")]
    pub album: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub album_id: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub artist: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub artist_id: Option<String>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub track_number: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub disc_number: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub year: Option<i64>,
    #[serde(deserialize_with = "de_opt_string")]
    pub genre: Option<String>,
    #[serde(deserialize_with = "de_opt_f64")]
    pub duration: Option<f64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub bit_rate: Option<i64>,
    #[serde(deserialize_with = "de_opt_string")]
    pub suffix: Option<String>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub size: Option<i64>,
    #[serde(deserialize_with = "de_opt_string")]
    pub created_at: Option<String>,
    #[serde(deserialize_with = "de_bool")]
    pub starred: bool,
    #[serde(deserialize_with = "de_opt_string")]
    pub starred_at: Option<String>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub rating: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub play_count: Option<i64>,
    #[serde(deserialize_with = "de_opt_f64")]
    pub rg_track_gain: Option<f64>,
    #[serde(deserialize_with = "de_opt_f64")]
    pub rg_album_gain: Option<f64>,
    #[serde(deserialize_with = "de_opt_f64")]
    pub rg_track_peak: Option<f64>,
    #[serde(deserialize_with = "de_opt_f64")]
    pub rg_album_peak: Option<f64>,
}

impl NativeSong {
    pub fn into_song(self) -> Song {
        let rg = ReplayGain { track_gain: self.rg_track_gain, album_gain: self.rg_album_gain, track_peak: self.rg_track_peak, album_peak: self.rg_album_peak, ..Default::default() };
        Song {
            cover_art: Some(format!("mf-{}", self.id)),
            id: self.id,
            title: self.title,
            album: self.album,
            album_id: self.album_id,
            artist: self.artist,
            artist_id: self.artist_id,
            track: self.track_number,
            disc_number: self.disc_number,
            year: self.year.filter(|y| *y > 0),
            genre: self.genre,
            duration: self.duration.map(|d| d as i64),
            bit_rate: self.bit_rate,
            suffix: self.suffix,
            size: self.size,
            created: self.created_at,
            starred: if self.starred { Some(self.starred_at.unwrap_or_else(|| "1".into())) } else { None },
            user_rating: self.rating,
            play_count: self.play_count,
            replay_gain: if rg.is_empty() { None } else { Some(rg) },
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NativeLogin {
    #[serde(deserialize_with = "de_opt_string")]
    pub token: Option<String>,
    #[serde(deserialize_with = "de_bool")]
    pub is_admin: bool,
    #[serde(deserialize_with = "de_opt_string")]
    pub name: Option<String>,
}

/// The order of the Songs tab (Navidrome's sort fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SongSort {
    #[default]
    Title,
    DateAdded,
    Artist,
    Album,
}

impl SongSort {
    pub const ALL: [SongSort; 4] = [SongSort::Title, SongSort::DateAdded, SongSort::Artist, SongSort::Album];
    pub fn field(self) -> &'static str {
        match self {
            SongSort::Title => "title",
            SongSort::DateAdded => "createdAt",
            SongSort::Artist => "artist",
            SongSort::Album => "album",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            SongSort::Title => t("Title"),
            SongSort::DateAdded => t("Date added"),
            SongSort::Artist => t("Artist"),
            SongSort::Album => t("Album"),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            SongSort::Title => "TITLE",
            SongSort::DateAdded => "DATE_ADDED",
            SongSort::Artist => "ARTIST",
            SongSort::Album => "ALBUM",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.name() == s)
    }
}

/// A public link to an album, playlist or song (Subsonic share), made on the server.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Share {
    #[serde(deserialize_with = "de_string")]
    pub id: String,
    /// The public address anyone can open in a browser.
    #[serde(deserialize_with = "de_string")]
    pub url: String,
    #[serde(deserialize_with = "de_opt_string")]
    pub description: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub username: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub created: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub expires: Option<String>,
    #[serde(deserialize_with = "de_opt_string")]
    pub last_visited: Option<String>,
    #[serde(deserialize_with = "de_i64")]
    pub visit_count: i64,
    #[serde(deserialize_with = "de_list")]
    pub entry: Vec<Song>,
}

impl Share {
    pub fn title(&self) -> String {
        self.description.clone().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| self.url.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenient_song() {
        let s: Song = serde_json::from_str(r#"{"id":12,"title":"A","track":"3","duration":201.6,"isDir":false,"replayGain":{"trackGain":-6.5,"trackPeak":0.9}}"#).unwrap();
        assert_eq!(s.id, "12");
        assert_eq!(s.track, Some(3));
        assert_eq!(s.duration, Some(201));
        assert_eq!(s.replay_gain.unwrap().track_gain, Some(-6.5));
    }

    #[test]
    fn single_object_list() {
        let p: Playlist = serde_json::from_str(r#"{"id":"p","entry":{"id":"1","title":"x"}}"#).unwrap();
        assert_eq!(p.entry.len(), 1);
    }
}
