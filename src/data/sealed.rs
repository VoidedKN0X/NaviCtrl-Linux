// SPDX-License-Identifier: GPL-3.0-only
//! A small file encrypted at rest with the app's data key (SealedStore.kt, SealedFile.kt,
//! DataKeyStore.kt): the download list and the offline positions. The key lives in the keyring.
//!
//! A file that can't be opened (the key is gone or changed, or the file is damaged) is never
//! written over: it's "unreadable" until it opens again or is set aside on purpose.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

use crate::data::keys;

const MAGIC: &[u8] = b"NCSEALED1\n";

/// How long a read or a write here waits for the keyring: it may be the main thread that asks.
const WAIT: Duration = Duration::from_secs(2);

pub struct Sealed {
    pub path: PathBuf,
    pub unreadable: bool,
    /// Unreadable only because the keyring didn't answer: read again after a while.
    pub silent: bool,
    /// The newest state isn't in the file yet (the keyring didn't answer, or the disk is full).
    unsaved: AtomicBool,
}

pub type Key = Result<Option<[u8; 32]>, ()>;

/// What reading found.
pub enum Read {
    /// No file yet.
    Missing,
    Ok(Vec<u8>),
    /// There is a file, but it can't be opened.
    Unreadable,
}

impl Sealed {
    pub fn new(path: PathBuf) -> Self {
        Self { path, unreadable: false, silent: false, unsaved: AtomicBool::new(false) }
    }

    /// The keyring's answer for the key of the file at `path`, for [read]. Not asked while there is no file.
    pub fn ask(path: &std::path::Path) -> Key {
        if path.exists() { keys::find_within(keys::DATA, false, WAIT) } else { Ok(None) }
    }

    /// [ask] and [read] together, where nobody waits.
    pub fn read_asking(&mut self) -> Read {
        let key = Self::ask(&self.path);
        self.read(&key)
    }

    /// `key`: the keyring's answer. Asked by the caller, before taking a lock the window may wait for.
    pub fn read(&mut self, key: &Key) -> Read {
        self.silent = false;
        let bytes = match crate::intact::bytes(&self.path) {
            Ok(Some(b)) => b,
            Ok(None) => {
                self.unreadable = false;
                return Read::Missing;
            }
            // (It is there, but can't be read now.)
            Err(_) => {
                self.unreadable = true;
                return Read::Unreadable;
            }
        };
        let r = if let Some(body) = bytes.strip_prefix(MAGIC) {
            match key.map(|k| k.and_then(|k| keys::open(&k, body))) {
                Ok(Some(p)) => Read::Ok(p),
                Ok(None) => Read::Unreadable,
                Err(()) => {
                    self.silent = true;
                    Read::Unreadable
                }
            }
        } else if bytes.first() == Some(&b'[') || bytes.first() == Some(&b'{') {
            // From an older version, which wrote plain JSON when the keyring didn't answer. The next write seals it.
            Read::Ok(bytes)
        } else {
            Read::Unreadable
        };
        self.unreadable = matches!(r, Read::Unreadable);
        r
    }

    /// The last write didn't get on disk: to be done again.
    pub fn unsaved(&self) -> bool {
        self.unsaved.load(SeqCst)
    }

    /// Writes `plain`, encrypted. Nothing is written while unreadable, nor without a key: never unencrypted.
    pub fn write(&self, plain: &[u8]) -> bool {
        self.write_with(plain, Self::ask_to_write)
    }

    /// The keyring's answer for [write_by]; the key is made when there is none yet. Not while a file can't be opened.
    pub fn ask_to_write() -> Key {
        keys::find_within(keys::DATA, true, WAIT)
    }

    /// [write] with the keyring's answer, asked by the caller before taking a lock the window may wait for.
    pub fn write_by(&self, plain: &[u8], key: &Key) -> bool {
        self.write_with(plain, || *key)
    }

    fn write_with(&self, plain: &[u8], key: impl FnOnce() -> Key) -> bool {
        if self.unreadable {
            return false;
        }
        let ok = key().ok().flatten().is_some_and(|k| crate::intact::write(&self.path, &[MAGIC, &keys::seal(&k, plain)].concat()).is_ok());
        self.unsaved.store(!ok, SeqCst);
        ok
    }

    /// What [read] gave, as far as it is good; a copy of a damaged file is kept first.
    pub fn parse<T: serde::de::DeserializeOwned + serde::Serialize + Default>(&self, plain: &[u8]) -> T {
        crate::intact::parse(&self.path, plain).0
    }

    /// "Start empty": the file that can't be opened is renamed to `<name>.unreadable`, not deleted.
    pub fn set_aside(&mut self) -> bool {
        // An earlier one stays.
        let base = self.path.clone().into_os_string();
        let aside = (1..).map(|n| {
            let mut a = base.clone();
            a.push(if n == 1 { ".unreadable".to_string() } else { format!(".unreadable-{n}") });
            PathBuf::from(a)
        }).find(|a| !a.exists()).unwrap_or_default();
        if !self.path.exists() || std::fs::rename(&self.path, aside).is_ok() {
            self.unreadable = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_keyring_never_makes_plain_text() {
        let d = std::env::temp_dir().join(format!("navictrl-sealed-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("downloads.json");
        let k = [7u8; 32];
        let (yes, silent, gone) = (|| Ok(Some(k)), || Err(()), || Ok(None));
        let mut s = Sealed::new(p.clone());
        // No file yet, and no answer: there is still none.
        assert!(!s.write_with(b"[1]", silent) && s.unsaved() && !p.exists());
        assert!(!s.write_with(b"[1]", gone) && s.unsaved() && !p.exists());
        assert!(s.write_with(b"[1]", yes) && !s.unsaved());
        let sealed = std::fs::read(&p).unwrap();
        assert!(sealed.starts_with(MAGIC));
        // What is there stays, byte for byte, and is written when it answers.
        assert!(!s.write_with(b"[1,2]", silent) && s.unsaved());
        assert_eq!(std::fs::read(&p).unwrap(), sealed);
        assert!(s.write_with(b"[1,2]", yes) && !s.unsaved());
        assert!(matches!(s.read(&yes()), Read::Ok(b) if b == b"[1,2]"));
        // No answer when reading: silent, and nothing is written over it.
        assert!(matches!(s.read(&silent()), Read::Unreadable) && s.unreadable && s.silent);
        assert!(!s.write_with(b"[]", yes));
        assert!(matches!(s.read(&gone()), Read::Unreadable) && s.unreadable && !s.silent);
        // A key that is there but doesn't fit.
        assert!(matches!(s.read(&Ok(Some([8; 32]))), Read::Unreadable) && s.unreadable && !s.silent);
        assert!(matches!(s.read(&yes()), Read::Ok(b) if b == b"[1,2]") && !s.unreadable && !s.silent);
        // Plain text from an older version is read, stays as it is without an answer, and is sealed with one.
        std::fs::write(&p, "[3]").unwrap();
        assert!(matches!(s.read(&silent()), Read::Ok(b) if b == b"[3]"));
        assert!(!s.write_with(b"[3,4]", silent) && std::fs::read(&p).unwrap() == b"[3]");
        assert!(s.write_with(b"[3,4]", yes) && std::fs::read(&p).unwrap().starts_with(MAGIC));
        let _ = std::fs::remove_dir_all(&d);
    }
}
