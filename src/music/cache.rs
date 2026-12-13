// SPDX-License-Identifier: GPL-3.0-only
//! "Keep played music on the phone" (the playback cache in AppContainer.kt and MusicService.kt).
//!
//! Streamed songs go through a small relay on 127.0.0.1 that keeps a copy of every song played to
//! the end in ~/.cache/navictrl/media, so replays and skips back don't hit the network. The cache
//! has the size you chose (oldest songs go first) and is keyed per account and quality, so one
//! account's songs never play for another and go when you sign out. The relay only answers
//! addresses under a random secret path, so other programs on the phone can't use it.
//!
//! "Load the next song ahead on mobile data" fetches the whole next song into the same cache.
//! The size is read when NaviCtrl starts, as on Android.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use futures_util::StreamExt;
use rand::RngCore;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct Relay {
    port: u16,
    secret: String,
}

static RELAY: OnceLock<Option<Relay>> = OnceLock::new();
/// Cache file name → the server address it comes from.
static SOURCES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
/// MB, read once at start (0 = off).
static LIMIT_MB: OnceLock<u32> = OnceLock::new();
/// Songs being written now (file names), so two requests don't write the same file.
static WRITING: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);

pub fn dir() -> PathBuf {
    gtk::glib::user_cache_dir().join("navictrl").join("media")
}

/// Reads the size from the settings; call once at start.
pub fn init(limit_mb: u32) {
    let _ = LIMIT_MB.set(limit_mb);
}

fn limit_mb() -> u32 {
    *LIMIT_MB.get().unwrap_or(&0)
}

pub fn enabled() -> bool {
    limit_mb() > 0
}

/// The short, stable tag of an account in file names, so accounts never share cached songs.
fn tag(account_key: &str) -> String {
    crate::api::md5_hex(account_key)[..12].to_string()
}

/// The cache file name of a song at a quality ("raw" or "192mp3").
pub fn name_for(account_key: &str, song_id: &str, quality: &str) -> String {
    format!("{}-{}", tag(account_key), &crate::api::sha256_hex(&format!("{song_id}:{quality}"))[..40])
}

fn relay() -> Option<&'static Relay> {
    RELAY
        .get_or_init(|| {
            let l = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
            l.set_nonblocking(true).ok()?;
            let port = l.local_addr().ok()?.port();
            let mut b = [0u8; 16];
            rand::thread_rng().fill_bytes(&mut b);
            let secret = hex::encode(b);
            let s2 = secret.clone();
            crate::rt::rt().spawn(async move {
                let Ok(listener) = TcpListener::from_std(l) else { return };
                loop {
                    let Ok((sock, _)) = listener.accept().await else { continue };
                    let s = s2.clone();
                    tokio::spawn(async move {
                        let _ = serve(sock, &s).await;
                    });
                }
            });
            Some(Relay { port, secret })
        })
        .as_ref()
}

/// What GStreamer should open for a streamed song: the cached file when it's complete, else the
/// relay (which fills the cache), or the server's address when the cache is off.
pub fn uri_for(stream_url: &str, account_key: &str, song_id: &str, quality: &str) -> String {
    if !enabled() {
        return stream_url.to_string();
    }
    let name = name_for(account_key, song_id, quality);
    let file = dir().join(&name);
    if file.is_file() {
        touch(&file);
        if let Ok(u) = gtk::glib::filename_to_uri(&file, None) {
            return u.to_string();
        }
    }
    let Some(r) = relay() else { return stream_url.to_string() };
    SOURCES.lock().unwrap().get_or_insert_with(HashMap::new).insert(name.clone(), stream_url.to_string());
    format!("http://127.0.0.1:{}/{}/{name}", r.port, r.secret)
}

fn touch(file: &PathBuf) {
    if let Ok(f) = std::fs::File::options().append(true).open(file) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
}

fn start_writing(name: &str) -> bool {
    WRITING.lock().unwrap().get_or_insert_with(Default::default).insert(name.to_string())
}

fn stop_writing(name: &str) {
    if let Some(w) = WRITING.lock().unwrap().as_mut() {
        w.remove(name);
    }
}

/// Keeps the cache within its size: the songs used longest ago go first.
fn trim() {
    let limit = limit_mb() as u64 * 1024 * 1024;
    let Ok(rd) = std::fs::read_dir(dir()) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().ends_with(".part"))
        .filter_map(|e| e.metadata().ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path())))
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, p) in files {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// Signing out: that account's cached songs go (and songs cached without an account tag).
pub fn forget_account(account_key: &str) {
    let prefix = format!("{}-", tag(account_key));
    if let Ok(rd) = std::fs::read_dir(dir()) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// "Forgot PIN?": the whole cache goes.
pub fn clear() {
    let _ = std::fs::remove_dir_all(dir());
}

fn parse_range(v: &str) -> Option<(u64, Option<u64>)> {
    let r = v.trim().strip_prefix("bytes=")?;
    let (a, b) = r.split_once('-')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()))
}

async fn serve(mut sock: TcpStream, secret: &str) -> anyhow::Result<()> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let head_end = loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        if buf.len() > 16 * 1024 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let range = lines.find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("range")).map(|(_, v)| v.trim().to_string()));
    let name = path.strip_prefix(&format!("/{secret}/")).unwrap_or("").to_string();
    let source = SOURCES.lock().unwrap().as_ref().and_then(|m| m.get(&name).cloned());
    if (method != "GET" && method != "HEAD") || name.is_empty() || name.contains('/') || source.is_none() {
        sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;
        return Ok(());
    }
    let file = dir().join(&name);
    let range = range.as_deref().and_then(parse_range);
    if file.is_file() {
        return serve_file(sock, &file, range, method == "HEAD").await;
    }
    let source = source.unwrap_or_default();
    let mut req = crate::api::http().get(&source);
    if let Some((a, b)) = range {
        req = req.header("Range", match b {
            Some(b) => format!("bytes={a}-{b}"),
            None => format!("bytes={a}-"),
        });
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(_) => {
            sock.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;
            return Ok(());
        }
    };
    let status = resp.status();
    let mut out = format!("HTTP/1.1 {} {}\r\nConnection: close\r\n", status.as_u16(), status.canonical_reason().unwrap_or(""));
    for h in ["content-type", "content-length", "content-range", "accept-ranges"] {
        if let Some(v) = resp.headers().get(h).and_then(|v| v.to_str().ok()) {
            out.push_str(&format!("{h}: {v}\r\n"));
        }
    }
    out.push_str("\r\n");
    sock.write_all(out.as_bytes()).await?;
    if method == "HEAD" {
        return Ok(());
    }
    // The whole song from the start is kept; a part (after a seek) is only passed on.
    let whole = status.as_u16() == 200 && range.is_none_or(|(a, b)| a == 0 && b.is_none());
    let expected = resp.content_length();
    let mut part = None;
    if whole && start_writing(&name) {
        let _ = std::fs::create_dir_all(dir());
        let p = dir().join(format!("{name}.part"));
        if let Ok(f) = tokio::fs::File::create(&p).await {
            part = Some((f, p, 0u64));
        } else {
            stop_writing(&name);
        }
    }
    let mut stream = resp.bytes_stream();
    let mut ok = true;
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else {
            ok = false;
            break;
        };
        if let Some((f, _, n)) = part.as_mut() {
            if f.write_all(&chunk).await.is_err() {
                ok = false;
            }
            *n += chunk.len() as u64;
        }
        if sock.write_all(&chunk).await.is_err() {
            // The player let go (a seek, a skip): stop here.
            ok = false;
            break;
        }
    }
    if let Some((mut f, p, n)) = part {
        let _ = f.flush().await;
        drop(f);
        let complete = ok && expected.is_none_or(|e| e == n) && n > 0;
        if complete && std::fs::rename(&p, &file).is_ok() {
            let _ = tokio::task::spawn_blocking(trim).await;
        } else {
            let _ = std::fs::remove_file(&p);
        }
        stop_writing(&name);
    }
    Ok(())
}

async fn serve_file(mut sock: TcpStream, file: &PathBuf, range: Option<(u64, Option<u64>)>, head_only: bool) -> anyhow::Result<()> {
    let mut f = tokio::fs::File::open(file).await?;
    let total = f.metadata().await?.len();
    let (from, to) = match range {
        Some((a, b)) => (a.min(total.saturating_sub(1)), b.unwrap_or(total.saturating_sub(1)).min(total.saturating_sub(1))),
        None => (0, total.saturating_sub(1)),
    };
    let len = if total == 0 { 0 } else { to.saturating_sub(from) + 1 };
    let head = if range.is_some() {
        format!("HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nContent-Range: bytes {from}-{to}/{total}\r\nConnection: close\r\n\r\n")
    } else {
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n")
    };
    sock.write_all(head.as_bytes()).await?;
    if head_only {
        return Ok(());
    }
    f.seek(std::io::SeekFrom::Start(from)).await?;
    let mut left = len;
    let mut buf = vec![0u8; 64 * 1024];
    while left > 0 {
        let n = f.read(&mut buf[..(left.min(64 * 1024)) as usize]).await?;
        if n == 0 {
            break;
        }
        sock.write_all(&buf[..n]).await?;
        left -= n as u64;
    }
    Ok(())
}

/// Fetches a whole song into the cache (the next song, on mobile data). Returns when it's there,
/// failed, or was stopped (the task is aborted).
pub async fn preload(stream_url: String, name: String) {
    let file = dir().join(&name);
    if file.is_file() || !start_writing(&name) {
        return;
    }
    let _ = std::fs::create_dir_all(dir());
    let part = dir().join(format!("{name}.part"));
    let guard = PartGuard(part.clone(), name.clone());
    let result: anyhow::Result<()> = async {
        let resp = crate::api::http().get(&stream_url).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("status");
        }
        let expected = resp.content_length();
        let mut f = tokio::fs::File::create(&part).await?;
        let mut n = 0u64;
        let mut s = resp.bytes_stream();
        while let Some(c) = s.next().await {
            let c = c?;
            f.write_all(&c).await?;
            n += c.len() as u64;
        }
        f.flush().await?;
        if expected.is_some_and(|e| e != n) || n == 0 {
            anyhow::bail!("short");
        }
        std::fs::rename(&part, &file)?;
        Ok(())
    }
    .await;
    drop(guard);
    if result.is_ok() {
        let _ = tokio::task::spawn_blocking(trim).await;
    }
}

/// Removes a half-written part and frees its name when a preload ends or is stopped.
struct PartGuard(PathBuf, String);
impl Drop for PartGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        stop_writing(&self.1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ranges() {
        assert_eq!(super::parse_range("bytes=0-"), Some((0, None)));
        assert_eq!(super::parse_range("bytes=10-20"), Some((10, Some(20))));
        assert_eq!(super::parse_range("items=1-2"), None);
    }
}
