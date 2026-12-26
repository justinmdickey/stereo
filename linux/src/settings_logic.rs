//! Preferences logic with no GTK in it: the section order, server status words, the error lines of the Server screen and the
//! two cheap checks behind "Connect". The same words and order as Android's Settings (docs/design.md, "Settings (both apps)").

use std::future::Future;
use std::time::Duration;

use crate::api;
use crate::config::Config;

/// The sections of Preferences, in the suite's fixed order. Android also has Downloads (between Playback and Notifications):
/// the desktop app has no downloads.
pub const SECTIONS: [&str; 7] = ["Servers", "Playback", "Notifications", "Stats", "Appearance", "About", "Update"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Connected,
    CantConnect,
    NotSet,
    Checking,
}

impl Status {
    /// Connected · Can't connect · Not set · Checking…
    pub fn line(self) -> &'static str {
        match self {
            Status::Connected => "Connected",
            Status::CantConnect => "Can't connect",
            Status::NotSet => "Not set",
            Status::Checking => "Checking…",
        }
    }
}

/// "https://" is added when the address has no scheme; a trailing slash is dropped. `None` when it is not a usable http(s) address.
pub fn normalize_address(input: &str) -> Option<String> {
    let t = input.trim().trim_end_matches('/');
    if t.is_empty() {
        return None;
    }
    let full = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    let u = url::Url::parse(&full).ok()?;
    (matches!(u.scheme(), "http" | "https") && u.host().is_some()).then_some(full)
}

/// The host of an address, without the scheme: the second line of a Server row.
pub fn host_of(url: &str) -> String {
    url.split_once("://").map(|(_, h)| h).unwrap_or(url).trim_end_matches('/').to_string()
}

/// What the Servers section shows, read from the saved settings every time the page is shown, so it never keeps an old value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ServerRows {
    /// Second line of the Navidrome row: "host · user".
    pub navidrome: String,
    /// Second line of the Radio row: the host.
    pub radio: String,
    /// The AI model choice reads Custom only while a complete custom endpoint is in use.
    pub ai_custom: bool,
}

pub fn server_rows(server: &str, user: &str, c: &Config) -> ServerRows {
    let set = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());
    ServerRows {
        navidrome: if server.is_empty() { "Not set".into() } else { format!("{} · {user}", host_of(server)) },
        radio: if c.has_radio() { host_of(&c.radio_url()) } else { "Not set".into() },
        ai_custom: c.ai_custom && set(&c.ai_base_url) && set(&c.ai_model),
    }
}

/// The status a Server screen opens with: a saved server is being checked, never "Connected" before it answered.
pub fn opening_status(is_set: bool) -> Status {
    if is_set {
        Status::Checking
    } else {
        Status::NotSet
    }
}

/// A secret field starts empty (the saved one is never put into it). Empty on Connect means "keep the saved one".
pub fn secret_in_use(typed: &str, saved: &str) -> String {
    let typed = typed.trim();
    if typed.is_empty() { saved } else { typed }.to_string()
}

pub const UNREACHABLE: &str = "Can't reach the server. Check the address.";
pub const BAD_ADDRESS: &str = "Check the address.";

pub fn not_this_product(name: &str) -> String {
    format!("That address isn't a {name} server.")
}

/// Navidrome's answer to a failed ping, as one sentence that says what to do.
pub fn describe_api(e: &api::Error) -> String {
    match e {
        api::Error::Api { code: 40 | 41, .. } => "Wrong username or password.".into(),
        api::Error::Api { .. } | api::Error::Parse(_) | api::Error::SpotifyIncluded => not_this_product("Navidrome"),
        api::Error::Http(m) if m.contains("HTTP 401") || m.contains("HTTP 403") => "Wrong username or password.".into(),
        api::Error::Http(m) if m.starts_with("HTTP ") => not_this_product("Navidrome"),
        api::Error::Http(m) => describe_transport(m),
    }
}

fn describe_transport(m: &str) -> String {
    let l = m.to_lowercase();
    if l.contains("certificate") || l.contains("tls") || l.contains("ssl") {
        "Secure connection failed.".into()
    } else {
        UNREACHABLE.into()
    }
}

/// Connect: run `check` with what is typed and run `save` only when it passed. A failed check saves nothing.
pub async fn connect_then_save(check: impl Future<Output = Result<(), String>>, save: impl Future<Output = ()>) -> Result<(), String> {
    check.await?;
    save.await;
    Ok(())
}

fn quick(http: &reqwest::Client, url: &str) -> reqwest::RequestBuilder {
    http.get(url).timeout(Duration::from_secs(5))
}

/// The radio server answers `GET /healthz` with `{"ok": true}` and needs no sign-in.
pub async fn check_radio(http: &reqwest::Client, raw: &str) -> Result<(), String> {
    let base = normalize_address(raw).ok_or_else(|| BAD_ADDRESS.to_string())?;
    let resp = quick(http, &format!("{base}/healthz")).send().await.map_err(|e| describe_transport(&e.without_url().to_string()))?;
    if !resp.status().is_success() {
        return Err(not_this_product("Radio"));
    }
    let v: serde_json::Value = resp.json().await.map_err(|_| not_this_product("Radio"))?;
    if v["ok"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err(not_this_product("Radio"))
    }
}

/// A custom AI endpoint is OpenAI-compatible: `GET {address}/models`, the key as a bearer token when there is one.
pub async fn check_ai(http: &reqwest::Client, raw: &str, key: &str) -> Result<(), String> {
    let base = normalize_address(raw).ok_or_else(|| BAD_ADDRESS.to_string())?;
    let mut rb = quick(http, &format!("{base}/models"));
    if !key.is_empty() {
        rb = rb.bearer_auth(key);
    }
    let resp = rb.send().await.map_err(|e| describe_transport(&e.without_url().to_string()))?;
    match resp.status().as_u16() {
        401 | 403 => Err("That key was refused.".into()),
        s if !(200..300).contains(&s) => Err(not_this_product("model")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn block_on<F: Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    /// One-shot HTTP server on a free local port answering every request with `status` and `body`.
    fn mock(status: &'static str, body: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().take(2) {
                let mut s = s.unwrap();
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn sections_keep_the_suite_order() {
        assert_eq!(SECTIONS, ["Servers", "Playback", "Notifications", "Stats", "Appearance", "About", "Update"]);
    }

    #[test]
    fn addresses_get_https_and_lose_the_trailing_slash() {
        assert_eq!(normalize_address("music.example.com/").as_deref(), Some("https://music.example.com"));
        assert_eq!(normalize_address(" http://192.0.2.5:4533 ").as_deref(), Some("http://192.0.2.5:4533"));
        assert_eq!(normalize_address("ftp://x.example"), None);
        assert_eq!(normalize_address("  "), None);
        assert_eq!(host_of("https://music.example.com"), "music.example.com");
    }

    #[test]
    fn server_rows_follow_the_saved_settings() {
        let mut c = Config { radio_url: Some("https://radio.example.com/".into()), ..Default::default() };
        let r = server_rows("https://music.example.com", "alex", &c);
        assert_eq!((r.navidrome.as_str(), r.radio.as_str(), r.ai_custom), ("music.example.com · alex", "radio.example.com", false));
        c.radio_url = Some("https://other.example.com".into());
        assert_eq!(server_rows("", "", &c).radio, "other.example.com");
        assert_eq!(server_rows("", "", &c).navidrome, "Not set");
    }

    #[test]
    fn ai_model_reads_custom_only_with_a_complete_endpoint_in_use() {
        let mut c = Config { ai_custom: true, ..Default::default() };
        assert!(!server_rows("", "", &c).ai_custom, "nothing saved");
        c.ai_base_url = Some("https://ai.example.com/v1".into());
        assert!(!server_rows("", "", &c).ai_custom, "no model yet");
        c.ai_model = Some("some-model".into());
        assert!(server_rows("", "", &c).ai_custom);
        c.ai_custom = false;
        assert!(!server_rows("", "", &c).ai_custom, "Default is in use");
    }

    #[test]
    fn a_server_screen_never_opens_as_connected() {
        assert_eq!(opening_status(true), Status::Checking);
        assert_eq!(opening_status(false), Status::NotSet);
    }

    #[test]
    fn an_empty_secret_keeps_the_saved_one() {
        assert_eq!(secret_in_use(" ", "saved"), "saved");
        assert_eq!(secret_in_use(" typed ", "saved"), "typed");
        assert_eq!(secret_in_use("", ""), "");
    }

    #[test]
    fn status_words() {
        assert_eq!(Status::CantConnect.line(), "Can't connect");
        assert_eq!(Status::Checking.line(), "Checking…");
    }

    #[test]
    fn connect_saves_only_after_a_passing_check() {
        let saved = AtomicBool::new(false);
        let r = block_on(connect_then_save(async { Err("Can't reach the server. Check the address.".to_string()) }, async { saved.store(true, Ordering::SeqCst) }));
        assert_eq!(r.unwrap_err(), UNREACHABLE);
        assert!(!saved.load(Ordering::SeqCst), "a failed check must not save");
        let r = block_on(connect_then_save(async { Ok(()) }, async { saved.store(true, Ordering::SeqCst) }));
        assert!(r.is_ok());
        assert!(saved.load(Ordering::SeqCst));
    }

    #[test]
    fn radio_check_reads_healthz() {
        let http = reqwest::Client::new();
        assert!(block_on(check_radio(&http, &mock("200 OK", r#"{"ok": true}"#))).is_ok());
        assert_eq!(block_on(check_radio(&http, &mock("404 Not Found", "{}"))).unwrap_err(), "That address isn't a Radio server.");
        assert_eq!(block_on(check_radio(&http, &mock("200 OK", "<html>"))).unwrap_err(), "That address isn't a Radio server.");
    }

    #[test]
    fn nothing_listening_reads_as_unreachable() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        assert_eq!(block_on(check_radio(&reqwest::Client::new(), &format!("http://{addr}"))).unwrap_err(), UNREACHABLE);
    }

    #[test]
    fn ai_check_reports_a_refused_key() {
        let http = reqwest::Client::new();
        assert_eq!(block_on(check_ai(&http, &mock("401 Unauthorized", "{}"), "bad")).unwrap_err(), "That key was refused.");
        assert!(block_on(check_ai(&http, &mock("200 OK", r#"{"data":[]}"#), "")).is_ok());
    }

    #[test]
    fn navidrome_errors_are_one_sentence() {
        assert_eq!(describe_api(&api::Error::Api { code: 40, message: "x".into() }), "Wrong username or password.");
        assert_eq!(describe_api(&api::Error::Http("HTTP 401".into())), "Wrong username or password.");
        assert_eq!(describe_api(&api::Error::Parse("x".into())), "That address isn't a Navidrome server.");
        assert_eq!(describe_api(&api::Error::Http("Could not connect to the server".into())), UNREACHABLE);
    }
}
