// SPDX-License-Identifier: GPL-3.0-only
//! NaviCtrl's settings as a file you keep (SettingsBackup.kt), in the same format as the Android app,
//! so a file moves between the two: streaming and download quality, playback, both equalizers,
//! lyrics, listening history, the look and the sort order.
//!
//! Never in the file, and never changed by an import: accounts, server addresses and passwords, the
//! app lock and its PIN, "Lock again", "Hide in screenshots", "Hide in recent apps" and downloads.
//! "Find lyrics online" and "Report what I play" can be switched off by a file, never on.

use serde::{Deserialize, Serialize};

use crate::data::prefs::{FORMATS, PEQ_MIN_PREAMP_TENTHS, PeqBand, Prefs};

pub const FORMAT: &str = "navictrl-settings";
pub const VERSION: i32 = 1;
const BITRATES: [u32; 6] = [0, 96, 128, 192, 256, 320];
pub const MAX_BYTES: usize = 256 * 1024;

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Backup {
    pub format: String,
    pub version: i32,
    pub app_version: Option<String>,
    pub created_at: Option<String>,
    pub settings: Settings,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub wifi_bitrate: Option<u32>,
    pub mobile_bitrate: Option<u32>,
    pub format: Option<String>,
    pub cache_mb: Option<u32>,
    pub preload_mobile: Option<bool>,
    pub download_bitrate: Option<u32>,
    pub download_format: Option<String>,
    pub download_wifi_only: Option<bool>,
    pub download_limit_mb: Option<u32>,
    pub downloaded_only: Option<bool>,
    pub lyrics_online: Option<bool>,
    pub scrobble: Option<bool>,
    pub queue_sync: Option<bool>,
    pub theme: Option<String>,
    pub dynamic_color: Option<bool>,
    pub song_sort: Option<String>,
    pub song_sort_ascending: Option<bool>,
    pub album_sort: Option<String>,
    pub album_grid: Option<bool>,
    pub gapless: Option<bool>,
    pub crossfade_sec: Option<u32>,
    pub replay_gain: Option<String>,
    pub replay_gain_preamp: Option<i32>,
    pub prevent_clipping: Option<bool>,
    pub eq_enabled: Option<bool>,
    pub eq_preset: Option<i32>,
    pub eq_bands: Option<Vec<i32>>,
    pub bass_boost: Option<i32>,
    pub peq_enabled: Option<bool>,
    pub peq_preamp: Option<i32>,
    pub peq_bands: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum BackupError {
    NotValid,
    TooNew,
}

pub fn export(p: &Prefs, now: &str) -> String {
    let b = Backup {
        format: FORMAT.into(),
        version: VERSION,
        app_version: Some(crate::api::VERSION.into()),
        created_at: Some(now.into()),
        settings: Settings {
            wifi_bitrate: Some(p.wifi_bitrate),
            mobile_bitrate: Some(p.mobile_bitrate),
            format: Some(p.format.clone()),
            cache_mb: Some(p.cache_mb),
            preload_mobile: Some(p.preload_mobile),
            download_bitrate: Some(p.download_bitrate),
            download_format: Some(p.download_format.clone()),
            download_wifi_only: Some(p.download_wifi_only),
            download_limit_mb: Some(p.download_limit_mb),
            downloaded_only: Some(p.downloaded_only),
            lyrics_online: Some(p.lyrics_online),
            scrobble: Some(p.scrobble),
            queue_sync: Some(p.queue_sync),
            theme: Some(p.theme.clone()),
            dynamic_color: Some(p.dynamic_color),
            song_sort: Some(p.song_sort.clone()),
            song_sort_ascending: Some(p.song_sort_ascending),
            album_sort: Some(p.album_sort.clone()),
            album_grid: Some(p.album_grid),
            gapless: Some(p.gapless),
            crossfade_sec: Some(p.crossfade_sec),
            replay_gain: Some(p.replay_gain.clone()),
            replay_gain_preamp: Some(p.replay_gain_preamp),
            prevent_clipping: Some(p.prevent_clipping),
            eq_enabled: Some(p.eq_enabled),
            eq_preset: Some(p.eq_preset),
            eq_bands: Some(p.eq_bands.clone()),
            bass_boost: Some(p.bass_boost),
            peq_enabled: Some(p.peq_enabled),
            peq_preamp: Some(p.peq_preamp),
            peq_bands: Some(p.peq_bands.clone()),
        },
    };
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

pub fn parse(text: &str) -> Result<Backup, BackupError> {
    let b: Backup = serde_json::from_str(text).map_err(|_| BackupError::NotValid)?;
    if b.format != FORMAT {
        return Err(BackupError::NotValid);
    }
    if b.version > VERSION {
        return Err(BackupError::TooNew);
    }
    Ok(b)
}

fn one_of(v: Option<String>, allowed: &[&str], cur: &str) -> String {
    v.filter(|x| allowed.contains(&x.as_str())).unwrap_or_else(|| cur.to_string())
}

/// `cur` with what the file has. A value missing or outside what the settings offer leaves the
/// current one; the privacy settings are never touched.
pub fn apply(cur: &Prefs, s: &Settings) -> Prefs {
    let s = s.clone();
    let br = |v: Option<u32>, c: u32| v.filter(|x| BITRATES.contains(x)).unwrap_or(c);
    Prefs {
        background: cur.background,
        wifi_bitrate: br(s.wifi_bitrate, cur.wifi_bitrate),
        mobile_bitrate: br(s.mobile_bitrate, cur.mobile_bitrate),
        format: one_of(s.format, &FORMATS, &cur.format),
        cache_mb: s.cache_mb.filter(|x| *x <= 8192).unwrap_or(cur.cache_mb),
        preload_mobile: s.preload_mobile.unwrap_or(cur.preload_mobile),
        download_bitrate: br(s.download_bitrate, cur.download_bitrate),
        download_format: one_of(s.download_format, &FORMATS, &cur.download_format),
        download_wifi_only: s.download_wifi_only.unwrap_or(cur.download_wifi_only),
        download_limit_mb: s.download_limit_mb.filter(|x| *x <= 1024 * 1024).unwrap_or(cur.download_limit_mb),
        downloaded_only: s.downloaded_only.unwrap_or(cur.downloaded_only),
        lyrics_online: cur.lyrics_online && s.lyrics_online.unwrap_or(true),
        scrobble: cur.scrobble && s.scrobble.unwrap_or(true),
        queue_sync: s.queue_sync.unwrap_or(cur.queue_sync),
        theme: one_of(s.theme, &["SYSTEM", "DARK", "LIGHT", "BLACK"], &cur.theme),
        dynamic_color: s.dynamic_color.unwrap_or(cur.dynamic_color),
        song_sort: one_of(s.song_sort, &["TITLE", "DATE_ADDED", "ARTIST", "ALBUM"], &cur.song_sort),
        song_sort_ascending: s.song_sort_ascending.unwrap_or(cur.song_sort_ascending),
        album_sort: one_of(s.album_sort, &["NAME", "ARTIST", "NEWEST", "RECENT", "FREQUENT", "RANDOM", "STARRED"], &cur.album_sort),
        album_grid: s.album_grid.unwrap_or(cur.album_grid),
        gapless: s.gapless.unwrap_or(cur.gapless),
        crossfade_sec: s.crossfade_sec.filter(|x| *x <= 12).unwrap_or(cur.crossfade_sec),
        replay_gain: one_of(s.replay_gain, &["OFF", "TRACK", "ALBUM"], &cur.replay_gain),
        replay_gain_preamp: s.replay_gain_preamp.filter(|x| (-15..=15).contains(x)).unwrap_or(cur.replay_gain_preamp),
        prevent_clipping: s.prevent_clipping.unwrap_or(cur.prevent_clipping),
        eq_enabled: s.eq_enabled.unwrap_or(cur.eq_enabled),
        eq_preset: s.eq_preset.filter(|x| (-1..=100).contains(x)).unwrap_or(cur.eq_preset),
        eq_bands: s.eq_bands.filter(|b| b.len() <= 32).map(|b| b.into_iter().map(|x| x.clamp(-3000, 3000)).collect()).unwrap_or_else(|| cur.eq_bands.clone()),
        bass_boost: s.bass_boost.filter(|x| (0..=1000).contains(x)).unwrap_or(cur.bass_boost),
        peq_enabled: s.peq_enabled.unwrap_or(cur.peq_enabled),
        peq_preamp: s.peq_preamp.filter(|x| (PEQ_MIN_PREAMP_TENTHS..=0).contains(x)).unwrap_or(cur.peq_preamp),
        peq_bands: s.peq_bands.map(|b| PeqBand::encode(&PeqBand::decode(&b))).unwrap_or_else(|| cur.peq_bands.clone()),
        // Never from a file.
        lock_timeout: cur.lock_timeout.clone(),
        hide_screenshots: cur.hide_screenshots,
        hide_recents: cur.hide_recents,
        reduce_transparency: cur.reduce_transparency,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_privacy() {
        let mut p = Prefs { wifi_bitrate: 192, crossfade_sec: 4, scrobble: false, lyrics_online: true, ..Default::default() };
        p.peq_bands = "L,80,45,70".into();
        let text = export(&p, "2026-01-01T00:00:00Z");
        let b = parse(&text).unwrap();
        let mut cur = Prefs { lock_timeout: "HOUR_1".into(), ..Default::default() };
        cur.scrobble = true;
        let out = apply(&cur, &b.settings);
        assert_eq!(out.wifi_bitrate, 192);
        assert_eq!(out.crossfade_sec, 4);
        assert!(!out.scrobble);
        assert_eq!(out.lock_timeout, "HOUR_1");
        assert_eq!(out.peq_bands, "L,80,45,70");
        // A file can't switch scrobbling back on.
        let on = Settings { scrobble: Some(true), wifi_bitrate: Some(123), ..Default::default() };
        let out2 = apply(&Prefs { scrobble: false, ..Default::default() }, &on);
        assert!(!out2.scrobble);
        assert_eq!(out2.wifi_bitrate, 0);
        assert_eq!(parse("{\"format\":\"x\"}").err(), Some(BackupError::NotValid));
        assert_eq!(parse("{\"format\":\"navictrl-settings\",\"version\":9}").err(), Some(BackupError::TooNew));
    }
}
