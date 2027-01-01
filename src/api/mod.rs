// SPDX-License-Identifier: GPL-3.0-only
//! Talks to a Navidrome server (SubsonicClient.kt). Almost everything goes through the Subsonic API
//! with token auth (md5 of password + salt). API calls get a fresh salt every time; artwork and
//! stream addresses use a salt that lives as long as this client (one app session), so they stay
//! stable on screen, and the caches key them without the auth parameters ([auth_free_key]). The
//! all-songs list uses Navidrome's own API, which can sort.
//!
//! "Music on this phone" is a client too: its requests never reach the network, they are answered
//! by [local] from the music files on the phone.

pub mod calls;
pub mod local;
pub mod lyrics;
pub mod models;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::Result;
use md5::Digest;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::i18n::{f, t};
use models::{NativeLogin, NativeSong, Song, SongSort};

pub const API_VERSION: &str = "1.16.1";
pub const CLIENT_NAME: &str = "NaviCtrl";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// An answer from the server that is an error: a Subsonic error code (40 wrong password, 70 not
/// found…) or an HTTP status, with a message for people.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub code: i64,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ApiError {}

pub fn api_err<T>(code: i64, message: impl Into<String>) -> Result<T> {
    Err(ApiError { code, message: message.into() }.into())
}

fn same_origin(a: &url::Url, b: &url::Url) -> bool {
    a.scheme() == b.scheme() && a.host_str().map(str::to_lowercase) == b.host_str().map(str::to_lowercase) && a.port_or_known_default() == b.port_or_known_default()
}

/// The shared HTTP client: 15 s to connect, 60 s to read. A redirect never goes to another server
/// (the sign-in is in the address) and never from https down to http (RedirectGuard.kt).
pub fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .referer(false)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .user_agent(format!("NaviCtrl/{VERSION} (Linux)"))
            .redirect(reqwest::redirect::Policy::custom(|a| {
                let same = a.previous().first().is_some_and(|p| same_origin(p, a.url()));
                if !same || a.previous().len() > 8 {
                    a.stop()
                } else {
                    a.follow()
                }
            }))
            .build()
            .expect("http client")
    })
}

/// Origins (scheme://host:port) you agreed to use over plain HTTP during this run.
static CLEARTEXT_APPROVED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn origin_of(u: &url::Url) -> String {
    format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or("").to_lowercase(), u.port_or_known_default().unwrap_or(0))
}

/// Lets the sign-in flow reach an http:// server you typed or confirmed (CleartextPolicy.kt).
pub fn approve_cleartext(server_url: &str) {
    if let Ok(u) = url::Url::parse(&normalize_base_url(server_url)) {
        CLEARTEXT_APPROVED.lock().unwrap().get_or_insert_with(HashSet::new).insert(origin_of(&u));
    }
}

/// Plain HTTP only to a server you chose: a saved http:// account, or one approved while signing in.
pub fn cleartext_allowed(u: &url::Url) -> bool {
    if u.scheme() != "http" {
        return true;
    }
    if local::is_local(u.as_str()) {
        return true;
    }
    let o = origin_of(u);
    if CLEARTEXT_APPROVED.lock().unwrap().as_ref().is_some_and(|s| s.contains(&o)) {
        return true;
    }
    crate::data::accounts::list().iter().any(|a| url::Url::parse(&a.server_url).map(|x| origin_of(&x) == o).unwrap_or(false))
}

/// "music.example.com" → "https://music.example.com"; a pasted web UI link (/app, /app/#, /rest) is
/// cut back to the server's root.
pub fn normalize_base_url(raw: &str) -> String {
    let mut s = raw.trim().trim_end_matches('/').to_string();
    let lower = s.to_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        s = format!("https://{s}");
    }
    for suffix in ["/app/#", "/app", "/rest"] {
        if s.to_lowercase().ends_with(suffix) {
            s.truncate(s.len() - suffix.len());
        }
    }
    s.trim_end_matches('/').to_string()
}

pub fn md5_hex(s: &str) -> String {
    hex::encode(md5::Md5::digest(s.as_bytes()))
}

pub fn sha256_hex(s: &str) -> String {
    hex::encode(sha2::Sha256::digest(s.as_bytes()))
}

fn new_salt() -> String {
    use rand::RngCore;
    let mut b = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

/// A stable key for an artwork or stream address: the address without its auth parameters.
pub fn auth_free_key(u: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(u) else { return u.to_string() };
    let kept: Vec<(String, String)> = parsed.query_pairs().filter(|(k, _)| !matches!(k.as_ref(), "u" | "t" | "s" | "p")).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    parsed.query_pairs_mut().clear().extend_pairs(kept);
    parsed.to_string()
}

/// Hides passwords and tokens in text that may be shown or logged.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(['?', '&']) {
        out.push_str(&rest[..=i]);
        rest = &rest[i + 1..];
        for k in ["t=", "s=", "p=", "password=", "token="] {
            if rest.starts_with(k) {
                out.push_str(k);
                out.push_str("***");
                let end = rest.find(['&', ' ', '"', ')']).unwrap_or(rest.len());
                rest = &rest[end..];
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parameters of a request, in order; None values are left out.
pub type Params = Vec<(&'static str, String)>;

#[derive(Default)]
struct Shared {
    jwt: Option<String>,
    form_post: Option<bool>,
    extensions: Option<HashSet<String>>,
}

/// One server and one account. Cheap to clone; every clone shares the session state.
#[derive(Clone)]
pub struct Client {
    pub base_url: String,
    pub username: String,
    password: Arc<String>,
    media_salt: Arc<String>,
    media_token: Arc<String>,
    shared: Arc<Mutex<Shared>>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Client({}, {})", self.base_url, self.username)
    }
}

impl Client {
    pub fn new(base_url: &str, username: &str, password: &str) -> Self {
        let salt = new_salt();
        Self {
            base_url: normalize_base_url(base_url),
            username: username.to_string(),
            media_token: Arc::new(md5_hex(&format!("{password}{salt}"))),
            media_salt: Arc::new(salt),
            password: Arc::new(password.to_string()),
            shared: Arc::new(Mutex::new(Shared::default())),
        }
    }

    /// "Music on this phone".
    pub fn is_local(&self) -> bool {
        local::is_local(&self.base_url)
    }

    /// A /rest address with auth. `fresh` signs it with a new one-off salt; otherwise the session's
    /// media salt is used (artwork and streams).
    pub fn rest_url(&self, endpoint: &str, params: &[(&str, String)], fresh: bool, client: &str) -> String {
        let (salt, token) = if fresh {
            let s = new_salt();
            let tk = md5_hex(&format!("{}{s}", self.password));
            (s, tk)
        } else {
            (self.media_salt.to_string(), self.media_token.to_string())
        };
        let mut u = url::Url::parse(&format!("{}/rest/{endpoint}", self.base_url)).unwrap_or_else(|_| url::Url::parse("https://invalid.invalid/").unwrap());
        {
            let mut q = u.query_pairs_mut();
            q.append_pair("u", &self.username).append_pair("t", &token).append_pair("s", &salt).append_pair("v", API_VERSION).append_pair("c", client).append_pair("f", "json");
            for (k, v) in params {
                q.append_pair(k, v);
            }
        }
        u.to_string()
    }

    /// True when `u` points at this server (same scheme, host and port).
    pub fn is_own_server(&self, u: &str) -> bool {
        match (url::Url::parse(u), url::Url::parse(&self.base_url)) {
            (Ok(a), Ok(b)) => same_origin(&a, &b),
            _ => false,
        }
    }

    fn check_cleartext(&self, u: &str) -> Result<()> {
        if let Ok(parsed) = url::Url::parse(u) {
            if !cleartext_allowed(&parsed) {
                return crate::ui::util::fail(f("Blocked an unencrypted (HTTP) connection to {a0}", &[("a0", &parsed.host_str().unwrap_or(""))]));
            }
        }
        Ok(())
    }

    /// Calls an endpoint and returns the inner subsonic-response object.
    pub async fn call(&self, endpoint: &str, params: Params) -> Result<Value> {
        self.call_as(endpoint, params, CLIENT_NAME).await
    }

    /// Like [call], naming the app as `client` (the play queue names this phone).
    pub async fn call_as(&self, endpoint: &str, params: Params, client: &str) -> Result<Value> {
        if self.is_local() {
            let ep = endpoint.to_string();
            let p: Vec<(String, String)> = params.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            return tokio::task::spawn_blocking(move || local::rest(&ep, &p)).await?;
        }
        let u = self.rest_url(endpoint, &params, true, client);
        self.check_cleartext(&u)?;
        let resp = http().get(&u).send().await?;
        parse(resp).await
    }

    /// Like [call], with every parameter (auth too) in a form-encoded POST body (OpenSubsonic formPost).
    pub async fn call_form(&self, endpoint: &str, params: Params, client: &str) -> Result<Value> {
        if self.is_local() {
            return self.call_as(endpoint, params, client).await;
        }
        let salt = new_salt();
        let mut form: Vec<(String, String)> = vec![
            ("u".into(), self.username.clone()),
            ("t".into(), md5_hex(&format!("{}{salt}", self.password))),
            ("s".into(), salt),
            ("v".into(), API_VERSION.into()),
            ("c".into(), client.into()),
            ("f".into(), "json".into()),
        ];
        form.extend(params.into_iter().map(|(k, v)| (k.to_string(), v)));
        let u = format!("{}/rest/{endpoint}", self.base_url);
        self.check_cleartext(&u)?;
        let resp = http().post(&u).form(&form).send().await?;
        parse(resp).await
    }

    /// Calls `endpoint` and reads the value under `key` as T.
    pub async fn get<T: DeserializeOwned>(&self, endpoint: &str, key: &str, params: Params) -> Result<T> {
        let r = self.call(endpoint, params).await?;
        let v = r.get(key).cloned().unwrap_or(Value::Object(Default::default()));
        Ok(serde_json::from_value(v)?)
    }

    // ------------------------------------------------------------ Navidrome's own API

    /// Signs in to Navidrome's own API (JWT), which also says whether the account is an admin.
    pub async fn native_login(&self) -> Result<NativeLogin> {
        if self.is_local() {
            return Ok(NativeLogin { token: Some("local".into()), is_admin: false, name: Some(self.username.clone()) });
        }
        let u = format!("{}/auth/login", self.base_url);
        self.check_cleartext(&u)?;
        let body = serde_json::json!({ "username": self.username, "password": *self.password });
        // The password goes only to this address: never on through a redirect.
        let resp = http_no_redirect().post(&u).json(&body).send().await?;
        let code = resp.status().as_u16();
        if code == 401 {
            return api_err(401, t("Wrong username or password"));
        }
        if !resp.status().is_success() {
            return api_err(code as i64, f("Sign-in failed ({a0})", &[("a0", &code)]));
        }
        let login: NativeLogin = resp.json().await?;
        let Some(tk) = login.token.clone() else { return api_err(0, t("The server returned no session")) };
        self.shared.lock().unwrap().jwt = Some(tk);
        Ok(login)
    }

    async fn native_get(&self, path: &str, params: Params, retry: bool) -> Result<(String, Option<usize>)> {
        let jwt = self.shared.lock().unwrap().jwt.clone();
        let jwt = match jwt {
            Some(j) => j,
            None => self.native_login().await?.token.unwrap_or_default(),
        };
        let mut u = url::Url::parse(&format!("{}/{path}", self.base_url))?;
        u.query_pairs_mut().extend_pairs(params.iter().map(|(k, v)| (*k, v.as_str())));
        self.check_cleartext(u.as_str())?;
        let resp = http().get(u.as_str()).header("X-ND-Authorization", format!("Bearer {jwt}")).send().await?;
        if let Some(h) = resp.headers().get("X-ND-Authorization").and_then(|h| h.to_str().ok()) {
            let fresh = h.trim_start_matches("Bearer ").trim();
            if !fresh.is_empty() {
                self.shared.lock().unwrap().jwt = Some(fresh.to_string());
            }
        }
        let code = resp.status().as_u16();
        if code == 401 {
            if !retry {
                return api_err(401, t("The server refused the sign-in"));
            }
            self.shared.lock().unwrap().jwt = None;
            return Box::pin(self.native_get(path, params, false)).await;
        }
        if !resp.status().is_success() {
            return api_err(code as i64, f("Server error {a0}", &[("a0", &code)]));
        }
        let total = resp.headers().get("X-Total-Count").and_then(|h| h.to_str().ok()).and_then(|s| s.parse().ok());
        Ok((resp.text().await?, total))
    }

    /// One page of every song in the library, sorted on the server. Returns the songs and the total.
    pub async fn songs_page(&self, start: usize, count: usize, sort: SongSort, ascending: bool) -> Result<(Vec<Song>, usize)> {
        let params: Params = vec![("_start", start.to_string()), ("_end", (start + count).to_string()), ("_sort", sort.field().into()), ("_order", if ascending { "ASC" } else { "DESC" }.into())];
        let (body, total) = if self.is_local() {
            let p: Vec<(String, String)> = params.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            tokio::task::spawn_blocking(move || local::native_songs(&p)).await??
        } else {
            self.native_get("api/song", params, true).await?
        };
        let list: Vec<NativeSong> = serde_json::from_str(&body)?;
        let songs: Vec<Song> = list.into_iter().map(NativeSong::into_song).collect();
        let total = total.unwrap_or(start + songs.len());
        Ok((songs, total))
    }

    // ------------------------------------------------------------ addresses

    /// Artwork address. Sizes are rounded so the same picture isn't fetched at many sizes.
    pub fn cover_art_url(&self, cover: Option<&str>, size: u32) -> Option<String> {
        let c = cover.filter(|c| !c.is_empty())?;
        let bucket = match size {
            0..=160 => 160,
            161..=300 => 300,
            301..=600 => 600,
            _ => 1200,
        };
        if self.is_local() {
            return Some(local::cover_url(c, bucket));
        }
        Some(self.rest_url("getCoverArt", &[("id", c.to_string()), ("size", bucket.to_string())], false, CLIENT_NAME))
    }

    /// Stream address. `kbps` 0 is the original file; otherwise the server converts to `format`.
    pub fn stream_url(&self, id: &str, kbps: u32, format: &str) -> String {
        if kbps == 0 {
            self.rest_url("stream", &[("id", id.to_string()), ("format", "raw".into())], false, CLIENT_NAME)
        } else {
            self.rest_url("stream", &[("id", id.to_string()), ("maxBitRate", kbps.to_string()), ("format", format.to_string())], false, CLIENT_NAME)
        }
    }

    pub fn download_url(&self, id: &str) -> String {
        self.rest_url("download", &[("id", id.to_string())], false, CLIENT_NAME)
    }

    pub(crate) fn shared_extensions(&self) -> Option<HashSet<String>> {
        self.shared.lock().unwrap().extensions.clone()
    }
    pub(crate) fn set_extensions(&self, e: HashSet<String>) {
        self.shared.lock().unwrap().extensions = Some(e);
    }
    pub(crate) fn form_post(&self) -> Option<bool> {
        self.shared.lock().unwrap().form_post
    }
    pub(crate) fn set_form_post(&self, v: bool) {
        self.shared.lock().unwrap().form_post = Some(v);
    }
}

/// A client that never follows redirects: the password goes only to the address it was meant for.
fn http_no_redirect() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .referer(false)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .user_agent(format!("NaviCtrl/{VERSION} (Linux)"))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client")
    })
}

/// Reads a Subsonic answer: the inner "subsonic-response", or the error in plain words.
async fn parse(resp: reqwest::Response) -> Result<Value> {
    let code = resp.status().as_u16();
    let ok = resp.status().is_success();
    let body = resp.text().await.unwrap_or_default();
    parse_body(code, ok, &body)
}

pub fn parse_body(code: u16, ok: bool, body: &str) -> Result<Value> {
    if !ok && body.trim().is_empty() {
        return api_err(
            code as i64,
            match code {
                401 | 403 => t("The server refused the sign-in").to_string(),
                404 => t("No Navidrome server at this address").to_string(),
                _ => f("Server error {a0}", &[("a0", &code)]),
            },
        );
    }
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return if ok { api_err(0, t("This doesn't look like a Navidrome server")) } else { api_err(code as i64, f("Server error {a0}", &[("a0", &code)])) };
    };
    let Some(r) = root.get("subsonic-response").filter(|v| v.is_object()) else {
        return api_err(if ok { 0 } else { code as i64 }, t("This doesn't look like a Navidrome server"));
    };
    if r.get("status").and_then(Value::as_str) != Some("ok") {
        let err = r.get("error");
        let ecode = err.and_then(|e| e.get("code")).and_then(Value::as_i64).unwrap_or(0);
        let msg = err.and_then(|e| e.get("message")).and_then(Value::as_str).map(str::to_string);
        let text = match ecode {
            40 | 41 => t("Wrong username or password").to_string(),
            50 => t("Your account isn't allowed to do that").to_string(),
            70 => msg.unwrap_or_else(|| t("Not found").into()),
            _ => msg.unwrap_or_else(|| t("Server error").into()),
        };
        return api_err(ecode, text);
    }
    Ok(r.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        assert_eq!(normalize_base_url("music.example.com/"), "https://music.example.com");
        assert_eq!(normalize_base_url("http://h:4533/app/#"), "http://h:4533");
        assert_eq!(normalize_base_url("https://h/rest"), "https://h");
    }

    #[test]
    fn auth_free() {
        let k = auth_free_key("https://h/rest/getCoverArt?u=a&t=b&s=c&v=1&id=x&size=300");
        assert_eq!(k, "https://h/rest/getCoverArt?v=1&id=x&size=300");
    }

    #[test]
    fn redacts() {
        assert_eq!(redact("https://h/rest/x?u=a&t=abc&s=def&id=1"), "https://h/rest/x?u=a&t=***&s=***&id=1");
    }

    #[test]
    fn errors() {
        let e = parse_body(200, true, r#"{"subsonic-response":{"status":"failed","error":{"code":40,"message":"x"}}}"#).unwrap_err();
        assert_eq!(e.downcast_ref::<ApiError>().unwrap().code, 40);
        assert!(parse_body(200, true, "<html>").is_err());
        assert!(parse_body(200, true, r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#).is_ok());
    }
}
