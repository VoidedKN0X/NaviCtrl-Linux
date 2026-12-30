// SPDX-License-Identifier: GPL-3.0-only
//! Keys kept in the keyring (gnome-keyring through org.freedesktop.secrets), the Linux
//! stand-in for the Android Keystore: the credentials key that encrypts the saved sign-ins
//! (KeystoreCrypto.kt), the data key for the download list and offline positions
//! (DataKeyStore.kt), and the app lock's pepper and fingerprint keys (LockVault.kt).
//! Each is 32 random bytes, made the first time and never replaced.

use super::guard::Secret;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit};
use base64::Engine;
use rand::RngCore;

static CACHE: Mutex<Option<HashMap<&'static str, [u8; 32]>>> = Mutex::new(None);

pub const CREDENTIALS: &str = "credentials-key";
pub const DATA: &str = "data-key";
pub const LOCK_PEPPER: &str = "lock-pepper";
pub const LOCK_BIOMETRIC: &str = "lock-biometric";

fn label(kind: &str) -> String {
    format!("NaviCtrl {kind}")
}

/// The keyring item of this app with that kind, through the series' one keyring function. None: the
/// keyring didn't answer within 15 seconds (a prompt nobody sees, a stuck service) or refused.
async fn keyring(kind: &str, what: Secret) -> Option<Option<Vec<u8>>> {
    keyring_within(WAIT, kind, what).await
}

const WAIT: std::time::Duration = std::time::Duration::from_secs(15);

async fn keyring_within(wait: std::time::Duration, kind: &str, what: Secret) -> Option<Option<Vec<u8>>> {
    tokio::time::timeout(wait, super::guard::keyring(crate::app_id(), kind, what)).await.ok()?.ok()
}

/// Runs `fut` to completion from any thread (the GTK main thread or a Tokio worker).
fn block<T: Send + 'static>(fut: impl std::future::Future<Output = T> + Send + 'static) -> T {
    // Always a runtime of its own: every worker of the shared one may be waiting for this very answer, and with none left
    // to look after its connections and timers it would never come.
    let run = move || tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime").block_on(fut);
    if tokio::runtime::Handle::try_current().is_ok() { std::thread::spawn(run).join().expect("keyring thread") } else { run() }
}

static GETTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The key `kind`, made (and stored) the first time when `create`. None when the keyring can't be used.
pub fn get(kind: &'static str, create: bool) -> Option<[u8; 32]> {
    find(kind, create).ok().flatten()
}

/// Like [get], but a keyring that didn't answer (Err) isn't the same as one that has no such key (None).
pub fn find(kind: &'static str, create: bool) -> Result<Option<[u8; 32]>, ()> {
    // (Off the main thread as long as the keyring's own question may stay up: its password may be typed late.)
    let (wait, until) = if on_main() { (WAIT, Some(Instant::now() + WAIT)) } else { (10 * WAIT, None) };
    look_up(kind, create, wait, until)
}

/// The turn for a lookup; another one may have it as long as the keyring says nothing. None: not before `until`.
fn turn(until: Option<Instant>) -> Option<MutexGuard<'static, ()>> {
    let Some(t) = until else { return Some(GETTING.lock().unwrap_or_else(|e| e.into_inner())) };
    loop {
        match GETTING.try_lock() {
            Ok(g) => return Some(g),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= t => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn cached(kind: &str) -> Option<[u8; 32]> {
    CACHE.lock().ok()?.as_ref()?.get(kind).copied()
}

/// For tests: the key `kind` without a keyring.
#[cfg(test)]
pub fn remember(kind: &'static str, key: [u8; 32]) {
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(kind, key);
}

fn on_main() -> bool {
    std::thread::current().name() == Some("main")
}

/// [find], giving up after `wait`, waiting for another lookup included: something else waits for the caller.
pub fn find_within(kind: &'static str, create: bool, wait: std::time::Duration) -> Result<Option<[u8; 32]>, ()> {
    look_up(kind, create, wait, Some(Instant::now() + wait))
}

/// `wait`: per question. `until`: for everything together.
fn look_up(kind: &'static str, create: bool, wait: Duration, until: Option<Instant>) -> Result<Option<[u8; 32]>, ()> {
    if let Some(k) = cached(kind) {
        return Ok(Some(k));
    }
    // One lookup at a time: two stores loading at once must not each make (and store) a key.
    let _one_at_a_time = turn(until).ok_or(())?;
    if let Some(k) = cached(kind) {
        return Ok(Some(k));
    }
    let look = async move {
        // A keyring that didn't answer is never taken for "no key yet": making a new key then would
        // replace the one everything on disk is sealed with. Nor is an item that isn't a key of ours.
        if let Some(s) = keyring_within(wait, kind, Secret::GetKey).await.ok_or(())? {
            let b = base64::engine::general_purpose::STANDARD.decode(&s).map_err(|_| ())?;
            return <[u8; 32]>::try_from(b.as_slice()).map(Some).map_err(|_| ());
        }
        if !create {
            return Ok(None);
        }
        let mut k = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut k);
        let v = base64::engine::general_purpose::STANDARD.encode(k);
        // Never in the place of one that is there, and only used once it reads back.
        keyring_within(wait, kind, Secret::PutNew { label: label(kind), value: v.clone().into_bytes() }).await.ok_or(())?;
        if keyring_within(wait, kind, Secret::GetKey).await.ok_or(())?.as_deref() != Some(v.as_bytes()) {
            return Err(());
        }
        Ok(Some(k))
    };
    let key = block(async move {
        match until {
            Some(t) => tokio::time::timeout(t.saturating_duration_since(Instant::now()), look).await.unwrap_or(Err(())),
            None => look.await,
        }
    })?;
    if let (Some(key), Ok(mut c)) = (key, CACHE.lock()) {
        c.get_or_insert_with(HashMap::new).insert(kind, key);
    }
    Ok(key)
}

/// Deletes the key `kind` (turning the app lock off, fingerprint unlock off).
pub fn delete(kind: &'static str) {
    if let Ok(mut c) = CACHE.lock() {
        if let Some(m) = c.as_mut() {
            m.remove(kind);
        }
    }
    block(async move {
        keyring(kind, Secret::Delete).await;
    });
}

/// AES-256-GCM with a random 12-byte nonce in front.
pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).expect("key length");
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let mut out = iv.to_vec();
    out.extend(cipher.encrypt(aes_gcm::Nonce::from_slice(&iv), plain).expect("encrypt"));
    out
}

pub fn open(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 12 + 16 {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(aes_gcm::Nonce::from_slice(&data[..12]), &data[12..]).ok()
}

pub fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// A saved secret, encrypted with the credentials key ("" stays "").
pub fn encrypt_secret(plain: &str) -> anyhow::Result<String> {
    super::guard::ask_again();
    if plain.is_empty() {
        return Ok(String::new());
    }
    let key = get(CREDENTIALS, true).ok_or_else(|| anyhow::anyhow!("{}", crate::i18n::t("Couldn't open the keyring to keep your sign-in safe.")))?;
    Ok(b64(&seal(&key, plain.as_bytes())))
}

/// The saved secret; "" when it can't be decrypted.
pub fn decrypt_secret(enc: &str) -> String {
    if enc.is_empty() {
        return String::new();
    }
    let Some(key) = get(CREDENTIALS, false) else { return String::new() };
    unb64(enc).and_then(|d| open(&key, &d)).and_then(|p| String::from_utf8(p).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_answer_comes_while_every_worker_waits() {
        use std::time::Duration;
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        for _ in 0..8 {
            let rx = rx.clone();
            crate::rt::rt().spawn(async move {
                let _ = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
            });
        }
        std::thread::sleep(Duration::from_millis(200));
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            done.send(super::block(async {
                tokio::time::sleep(Duration::from_millis(100)).await;
                1u8
            }))
        });
        let got = answer.recv_timeout(Duration::from_secs(5));
        drop(tx);
        assert_eq!(got, Ok(1));
    }

    #[test]
    fn waiting_for_another_lookup_ends() {
        let held = super::turn(None).unwrap();
        let t = std::time::Instant::now();
        let other = std::thread::spawn(move || super::turn(Some(t + std::time::Duration::from_millis(200))).is_none());
        assert!(other.join().unwrap());
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        drop(held);
        assert!(super::turn(Some(std::time::Instant::now() + std::time::Duration::from_secs(5))).is_some());
    }
}
