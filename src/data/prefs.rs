// SPDX-License-Identifier: GPL-3.0-only
//! The app's settings (AppSettings.kt): a JSON file in ~/.config/navictrl. Not secret: the
//! sign-ins live in accounts.rs, the lock's keys in lock.rs.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::i18n::t;

/// One band of the parametric equalizer: where (`hz`), how much (`gain_tenths`, tenths of a dB) and
/// how wide (`q_hundredths`, hundredths of Q: higher is narrower).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeqBand {
    pub kind: PeqType,
    pub hz: i32,
    pub gain_tenths: i32,
    pub q_hundredths: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PeqType {
    Peak,
    LowShelf,
    HighShelf,
}

impl PeqType {
    pub const ALL: [PeqType; 3] = [PeqType::Peak, PeqType::LowShelf, PeqType::HighShelf];
    fn code(self) -> &'static str {
        match self {
            PeqType::Peak => "P",
            PeqType::LowShelf => "L",
            PeqType::HighShelf => "H",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            PeqType::Peak => t("Peak"),
            PeqType::LowShelf => t("Low shelf"),
            PeqType::HighShelf => t("High shelf"),
        }
    }
}

pub const PEQ_MIN_HZ: i32 = 20;
pub const PEQ_MAX_HZ: i32 = 20_000;
pub const PEQ_MAX_GAIN_TENTHS: i32 = 150;
pub const PEQ_MIN_Q: i32 = 20;
pub const PEQ_MAX_Q: i32 = 1000;
pub const PEQ_MAX_BANDS: usize = 10;
pub const PEQ_MIN_PREAMP_TENTHS: i32 = -150;

impl Default for PeqBand {
    fn default() -> Self {
        Self { kind: PeqType::Peak, hz: 1000, gain_tenths: 0, q_hundredths: 100 }
    }
}

impl PeqBand {
    /// The same band with every value inside what the equalizer accepts.
    pub fn clean(self) -> Self {
        Self { kind: self.kind, hz: self.hz.clamp(PEQ_MIN_HZ, PEQ_MAX_HZ), gain_tenths: self.gain_tenths.clamp(-PEQ_MAX_GAIN_TENTHS, PEQ_MAX_GAIN_TENTHS), q_hundredths: self.q_hundredths.clamp(PEQ_MIN_Q, PEQ_MAX_Q) }
    }

    /// Bands as one line of text (the settings file's form, the same as Android's): "P,1000,30,100;L,80,45,70".
    pub fn encode(bands: &[PeqBand]) -> String {
        bands.iter().take(PEQ_MAX_BANDS).map(|b| format!("{},{},{},{}", b.kind.code(), b.hz, b.gain_tenths, b.q_hundredths)).collect::<Vec<_>>().join(";")
    }

    /// Reads [encode]'s text back; anything that isn't a band is left out, values brought into range.
    pub fn decode(text: &str) -> Vec<PeqBand> {
        text.split(';')
            .filter_map(|part| {
                let f: Vec<&str> = part.trim().split(',').collect();
                if f.len() != 4 {
                    return None;
                }
                let kind = PeqType::ALL.into_iter().find(|k| k.code() == f[0])?;
                Some(PeqBand { kind, hz: f[1].parse().ok()?, gain_tenths: f[2].parse().ok()?, q_hundredths: f[3].parse().ok()? }.clean())
            })
            .take(PEQ_MAX_BANDS)
            .collect()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// kbps on Wi-Fi; 0 = original files.
    pub wifi_bitrate: u32,
    pub mobile_bitrate: u32,
    /// "MP3", "OPUS" or "AAC": the format for lower quality.
    pub format: String,
    /// kbps for downloads; 0 = original files.
    pub download_bitrate: u32,
    pub download_wifi_only: bool,
    pub download_format: String,
    /// MB downloads may take up; 0 = no limit.
    pub download_limit_mb: u32,
    /// The Songs tab only shows downloaded songs.
    pub downloaded_only: bool,
    /// Look for lyrics on LRCLIB when the server has none.
    pub lyrics_online: bool,
    /// MB of streamed music kept on the phone; 0 = off. Takes effect after a restart.
    pub cache_mb: u32,
    pub scrobble: bool,
    /// "SYSTEM", "LIGHT", "DARK" or "BLACK".
    pub theme: String,
    /// The phone's accent colour instead of NaviCtrl's orange (Android: colour from wallpaper).
    pub dynamic_color: bool,
    pub reduce_transparency: bool,
    /// "TITLE", "DATE_ADDED", "ARTIST" or "ALBUM".
    pub song_sort: String,
    pub song_sort_ascending: bool,
    /// Kept for settings files (Android has no album list screen using it either).
    pub album_sort: String,
    pub album_grid: bool,
    /// "IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1" or "RESTART".
    pub lock_timeout: String,
    /// Kept for settings and backups from Android; nothing on Phosh can hide a window from screenshots.
    pub hide_screenshots: bool,
    pub hide_recents: bool,
    /// Save the play queue on the server and offer to continue one saved by another device.
    pub queue_sync: bool,
    pub gapless: bool,
    /// Seconds the end of a song fades out (and the next fades in); 0 = off.
    pub crossfade_sec: u32,
    /// "OFF", "TRACK" or "ALBUM".
    pub replay_gain: String,
    /// dB added to the ReplayGain value, -15..15.
    pub replay_gain_preamp: i32,
    pub prevent_clipping: bool,
    pub peq_enabled: bool,
    /// Tenths of a dB taken off before the bands, 0 down to -150.
    pub peq_preamp: i32,
    /// The parametric bands, in [PeqBand::encode]'s text form.
    pub peq_bands: String,
    /// On mobile data, fetch the whole next song into the playback cache while one plays.
    pub preload_mobile: bool,
    pub eq_enabled: bool,
    /// Index of a built-in preset; -1 = your own band levels in `eq_bands`.
    pub eq_preset: i32,
    /// Band levels in millibels. Empty = flat.
    pub eq_bands: Vec<i32>,
    /// Bass boost strength, 0 (off) to 1000.
    pub bass_boost: i32,
    /// "Run in the background": music and downloads go on with the window closed, and unfinished
    /// downloads continue at login (Android's media service and WorkManager).
    pub background: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            background: true,
            wifi_bitrate: 0,
            mobile_bitrate: 320,
            format: "MP3".into(),
            download_bitrate: 0,
            download_wifi_only: true,
            download_format: "MP3".into(),
            download_limit_mb: 0,
            downloaded_only: false,
            // Off until you turn it on: a lookup tells LRCLIB which song this phone plays.
            lyrics_online: false,
            cache_mb: 1024,
            scrobble: true,
            theme: "SYSTEM".into(),
            dynamic_color: true,
            reduce_transparency: false,
            song_sort: "TITLE".into(),
            song_sort_ascending: true,
            album_sort: "NAME".into(),
            album_grid: true,
            lock_timeout: "IMMEDIATELY".into(),
            hide_screenshots: false,
            hide_recents: false,
            queue_sync: true,
            gapless: true,
            crossfade_sec: 0,
            replay_gain: "OFF".into(),
            replay_gain_preamp: 0,
            prevent_clipping: true,
            peq_enabled: false,
            peq_preamp: 0,
            peq_bands: String::new(),
            preload_mobile: false,
            eq_enabled: false,
            eq_preset: -1,
            eq_bands: vec![],
            bass_boost: 0,
        }
    }
}

pub const FORMATS: [&str; 3] = ["MP3", "OPUS", "AAC"];

pub fn format_label(f: &str) -> &'static str {
    match f {
        "OPUS" => "Opus",
        "AAC" => "AAC",
        _ => "MP3",
    }
}

pub fn format_param(f: &str) -> &'static str {
    match f {
        "OPUS" => "opus",
        "AAC" => "aac",
        _ => "mp3",
    }
}

impl Prefs {
    /// Seconds away before the app lock asks again; None = only after a restart.
    pub fn lock_timeout_secs(&self) -> Option<i64> {
        match self.lock_timeout.as_str() {
            "MINUTE_1" => Some(60),
            "MINUTES_5" => Some(300),
            "MINUTES_15" => Some(900),
            "HOUR_1" => Some(3600),
            "RESTART" => None,
            _ => Some(0),
        }
    }

    pub fn peq(&self) -> Vec<PeqBand> {
        PeqBand::decode(&self.peq_bands)
    }

    pub fn song_sort(&self) -> crate::api::models::SongSort {
        crate::api::models::SongSort::from_name(&self.song_sort).unwrap_or_default()
    }

    /// Values brought into range after reading (a file edited by hand, an older version).
    fn sanitize(mut self) -> Self {
        self.crossfade_sec = self.crossfade_sec.min(12);
        self.replay_gain_preamp = self.replay_gain_preamp.clamp(-15, 15);
        self.peq_preamp = self.peq_preamp.clamp(PEQ_MIN_PREAMP_TENTHS, 0);
        self.bass_boost = self.bass_boost.clamp(0, 1000);
        if !FORMATS.contains(&self.format.as_str()) {
            self.format = "MP3".into();
        }
        if !FORMATS.contains(&self.download_format.as_str()) {
            self.download_format = "MP3".into();
        }
        self
    }
}

/// ~/.config/navictrl: settings, accounts, the lock.
pub fn dir() -> PathBuf {
    gtk::glib::user_config_dir().join("navictrl")
}

/// ~/.local/share/navictrl: downloads, the saved queue, music on this phone's extras.
pub fn data_dir() -> PathBuf {
    gtk::glib::user_data_dir().join("navictrl")
}

pub fn path() -> PathBuf {
    dir().join("settings.json")
}

/// The settings as they are now, one copy for all threads: a thread with an old copy of its own would go on with what was
/// changed long ago.
static CACHE: Mutex<Option<Prefs>> = Mutex::new(None);
/// One change at a time.
static CHANGING: Mutex<()> = Mutex::new(());

fn cache() -> MutexGuard<'static, Option<Prefs>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn(&Prefs)>)>> = const { RefCell::new(Vec::new()) };
}

/// The settings (any thread may call it).
pub fn load() -> Prefs {
    if let Some(p) = cache().clone() {
        return p;
    }
    let p = read_fresh();
    // (Changed while it was read: that counts.)
    cache().get_or_insert(p).clone()
}

/// Reads the file again, without the cache (from Tokio threads).
pub fn read_fresh() -> Prefs {
    crate::intact::load::<Prefs>(&path()).sanitize()
}

fn write(p: &Prefs) {
    crate::saved::json(p, |b| crate::intact::write(&path(), b));
    *cache() = Some(p.clone());
}

fn tell_watchers(p: &Prefs) {
    let list: Vec<_> = WATCHERS
        .try_with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
            w.iter().filter_map(|(_, f)| f.upgrade()).collect()
        })
        .unwrap_or_default();
    for f in list {
        f(p);
    }
    crate::music::settings_changed(p);
}

/// Changes the settings with `f` and saves them.
pub fn update(f: impl FnOnce(&mut Prefs)) -> Prefs {
    let one = CHANGING.lock();
    let mut p = load();
    f(&mut p);
    write(&p);
    // (Before the watchers: they may change something themselves.)
    drop(one);
    tell_watchers(&p);
    p
}

/// Calls `f` after every change while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn(&Prefs) + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    // The owner keeps `f` (it goes with the owner's screen, release.rs); the list only a weak reference.
    let f: std::rc::Rc<dyn Fn(&Prefs)> = std::rc::Rc::new(f);
    let f = crate::ui::release::tie(owner, f);
    WATCHERS.with(|w| w.borrow_mut().push((weak, f)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peq_round_trip() {
        let b = vec![PeqBand { kind: PeqType::LowShelf, hz: 80, gain_tenths: 45, q_hundredths: 70 }, PeqBand::default()];
        let s = PeqBand::encode(&b);
        assert_eq!(s, "L,80,45,70;P,1000,0,100");
        assert_eq!(PeqBand::decode(&s), b);
        assert_eq!(PeqBand::decode("X,1,2,3;P,5,999,1"), vec![PeqBand { kind: PeqType::Peak, hz: 20, gain_tenths: 150, q_hundredths: 20 }]);
    }
}
