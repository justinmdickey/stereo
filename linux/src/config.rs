//! Persistent state: config (XDG config dir), password (system keyring), queue (XDG data dir).
//! Nothing here ever writes a password or a token to disk.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::radio_api;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub server: String,
    pub user: String,
    pub radio_url: Option<String>,
    /// Last radio station per account key (`server|user`).
    pub stations: HashMap<String, String>,
    /// Player volume, 0..=1 on the slider (the player applies a cubic curve).
    pub volume: Option<f64>,
    /// Playlist ids pinned to the sidebar, per account key. `None` = never chosen (show the first few).
    pub pinned: HashMap<String, Vec<String>>,
    /// Width (sp) of the navigation sidebar, set by dragging its edge.
    pub nav_width: Option<f64>,
    /// Width (sp) of the now-playing panel, set by dragging its edge.
    pub panel_width: Option<f64>,
    /// The now-playing panel's tab under the song info: "queue" (the Queue tab, default) or "lyrics".
    pub panel_tab: Option<String>,
    /// Wide window: the docked now-playing panel is shown (default true). Other size classes never save this.
    pub panel_open: Option<bool>,
    /// Wide and Medium: the nav is folded to the 64 px rail (the sidebar button toggles it).
    pub nav_rail: Option<bool>,
    /// Streaming quality (Preferences). Original = the untouched file.
    pub stream_quality: crate::quality::StreamQuality,
    /// "Buffer ahead" (Preferences > Playback): songs of the queue fetched in advance. `None` = never chosen = 5; 0 = Off.
    pub buffer_ahead: Option<u32>,
    /// "Buffer on mobile data": also buffer on a metered connection. Default off.
    pub buffer_mobile: bool,
    /// The last other-device play queue the user answered (resumed or dismissed), so it is not offered twice.
    pub handled_queue: Option<String>,
    /// The Stats range picked on this device ("30d", "2026-11", "custom:2026-11-08:2026-12-07").
    pub stats_range: Option<String>,
    /// "Include Spotify history" (Preferences > Stats). `None` = never touched = on.
    pub stats_spotify: Option<bool>,
    /// The account whose stats service can leave the Spotify history out; the setting only shows, and only works, there.
    pub stats_switch_for: Option<String>,
    /// ReplayGain (steady loudness): mode, preamp, clipping prevention. Default Off, 0 dB, clipping prevention on.
    pub replay_gain: crate::replaygain::Settings,
    /// Settings migration level for ReplayGain: below 1, the mode is forced to Off once (12-2026: feature off by default).
    pub rg_version: u32,
    /// AI playlist endpoint: false = the Stereo radio server's own model (Default), true = Custom (below).
    /// The API key is in the keyring, never here.
    pub ai_custom: bool,
    /// Library view mode per page ("artists", "albums", "genres" -> "grid" | "list" | "map").
    pub library_view: HashMap<String, String>,
    pub ai_base_url: Option<String>,
    pub ai_model: Option<String>,
    /// "Notify when requests are ready" (Preferences). `None` = never chosen = on.
    pub notify_requests: Option<bool>,
    /// The radio server's `now` of the last successful requests poll, per account key (`requests::alerts`).
    pub requests_last_alert: HashMap<String, i64>,
    /// Accent swatch name (Preferences > Appearance). `None` = never chosen = Gold.
    pub accent: Option<String>,
    /// When GitHub was last asked for a newer version (Unix seconds); 0 = look again on the next start.
    pub update_checked: i64,
    /// Theme name (Preferences > Appearance): System, Light or Dark. `None` or an unknown name = Dark.
    pub theme: Option<String>,
}

impl Config {
    pub fn buffer_count(&self) -> u32 {
        self.buffer_ahead.filter(|n| crate::buffer::CHOICES.contains(n)).unwrap_or(crate::buffer::DEFAULT_COUNT)
    }

    pub fn includes_spotify(&self) -> bool {
        self.stats_spotify.unwrap_or(true)
    }

    pub fn spotify_switch_offered(&self, account: &str) -> bool {
        self.stats_switch_for.as_deref() == Some(account)
    }

    /// Show only what Stereo counted itself.
    pub fn stats_own_only(&self, account: &str) -> bool {
        !self.includes_spotify() && self.spotify_switch_offered(account)
    }

    pub fn notifies_requests(&self) -> bool {
        self.notify_requests.unwrap_or(true)
    }

    /// `STEREO_RADIO_URL` overrides it (tests, screenshots against the mock); never set in normal use.
    pub fn radio_url(&self) -> String {
        if let Some(u) = std::env::var("STEREO_RADIO_URL").ok().filter(|s| !s.trim().is_empty()) {
            return u;
        }
        self.radio_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(radio_api::DEFAULT_URL)
            .to_string()
    }

    /// A radio server is set; without one the Radio section, Discover, Requests and AI playlists are hidden.
    pub fn has_radio(&self) -> bool {
        !self.radio_url().trim().is_empty()
    }
}

pub fn config_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("stereo").join("config.json")
}

pub fn queue_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("stereo").join("queue.json")
}

/// Plays not yet reported to the server (see `plays.rs`).
pub fn plays_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("stereo").join("plays.json")
}

pub fn cache_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join("stereo").join("covers")
}

pub fn load_config() -> Config {
    load_config_from(&config_path())
}

pub fn load_config_from(path: &Path) -> Config {
    let mut cfg: Config = fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    // One-time migration: steady loudness is off by default now, including for installs that saved Track or Album.
    // The version flag keeps a later choice to turn it back on.
    if cfg.rg_version < 1 {
        cfg.replay_gain.mode = crate::replaygain::Mode::Off;
        cfg.rg_version = 1;
        if path.exists() {
            write_atomic(path, &serde_json::to_vec_pretty(&cfg).unwrap_or_default());
        }
    }
    cfg
}

pub fn save_config(cfg: &Config) {
    write_atomic(&config_path(), &serde_json::to_vec_pretty(cfg).unwrap_or_default());
}

/// Temp file + rename, so a kill mid-write never leaves a broken file.
pub fn write_atomic(path: &Path, data: &[u8]) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, data).is_ok() && fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        let _ = fs::rename(&tmp, path);
    }
}

// ---------------------------------------------------------------- queue

/// What was playing: ids and display metadata only. Stream/cover URLs carry a token, so they
/// are rebuilt from the ids with the signed-in client on restore.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedQueue {
    pub account: String,
    pub entries: Vec<SavedEntry>,
    pub index: usize,
    pub position_ms: u64,
    pub shuffle: bool,
    pub repeat: u8,
    pub source: String,
    /// Where the queue was started from ("Playing from"); old files have none and restore as `Other`.
    #[serde(deserialize_with = "lenient_source")]
    pub from: crate::player::Source,
}

fn lenient_source<'de, D: serde::Deserializer<'de>>(d: D) -> Result<crate::player::Source, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedEntry {
    pub replay_gain: Option<crate::replaygain::ReplayGain>,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub artist_id: Option<String>,
    pub cover_art: Option<String>,
    pub duration: Option<u32>,
    pub starred: bool,
    pub suffix: Option<String>,
    pub bit_rate: Option<u32>,
    pub sampling_rate: Option<u32>,
    pub year: Option<u32>,
}

pub fn load_queue(account: &str) -> Option<SavedQueue> {
    load_queue_from(&queue_path(), account)
}

pub fn load_queue_from(path: &Path, account: &str) -> Option<SavedQueue> {
    let q: SavedQueue = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    (q.account == account && !q.entries.is_empty()).then_some(q)
}

pub fn save_queue(q: &SavedQueue) {
    write_atomic(&queue_path(), &serde_json::to_vec(q).unwrap_or_default());
}

pub fn clear_queue() {
    let _ = fs::remove_file(queue_path());
}

// ---------------------------------------------------------------- keyring

fn attrs<'a>(server: &'a str, user: &'a str) -> HashMap<&'a str, &'a str> {
    HashMap::from([("application", "dev.dickey.Stereo"), ("server", server), ("user", user)])
}

/// Store the password in the Secret Service (GNOME Keyring, KWallet, …).
pub async fn store_password(server: &str, user: &str, password: &str) -> Result<(), String> {
    let kr = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
    kr.create_item(&format!("Stereo ({user}@{server})"), &attrs(server, user), password, true)
        .await
        .map_err(|e| e.to_string())
}

pub async fn load_password(server: &str, user: &str) -> Option<String> {
    let kr = oo7::Keyring::new().await.ok()?;
    let items = kr.search_items(&attrs(server, user)).await.ok()?;
    let item = items.first()?;
    let secret = item.secret().await.ok()?;
    secret.as_str().map(str::to_string)
}

pub async fn delete_password(server: &str, user: &str) {
    if let Ok(kr) = oo7::Keyring::new().await {
        let _ = kr.delete(&attrs(server, user)).await;
    }
}

/// The custom AI endpoint's API key, in the Secret Service next to the password.
fn ai_key_attrs() -> HashMap<&'static str, &'static str> {
    HashMap::from([("application", "dev.dickey.Stereo"), ("kind", "ai-playlist-api-key")])
}

pub async fn store_ai_key(key: &str) -> Result<(), String> {
    let kr = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
    kr.create_item("Stereo (AI playlist API key)", &ai_key_attrs(), key, true).await.map_err(|e| e.to_string())
}

pub async fn load_ai_key() -> Option<String> {
    let kr = oo7::Keyring::new().await.ok()?;
    let items = kr.search_items(&ai_key_attrs()).await.ok()?;
    let secret = items.first()?.secret().await.ok()?;
    secret.as_str().map(str::to_string).filter(|s| !s.is_empty())
}

pub async fn delete_ai_key() {
    if let Ok(kr) = oo7::Keyring::new().await {
        let _ = kr.delete(&ai_key_attrs()).await;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn replay_gain_is_off_by_default_and_old_saved_modes_migrate_once() {
        use crate::replaygain::Mode;
        assert_eq!(Config::default().replay_gain.mode, Mode::Off);
        let dir = std::env::temp_dir().join(format!("stereo-rg-mig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"replay_gain":{"mode":"album","preamp_db":1.5,"prevent_clipping":true}}"#).unwrap();
        let c = load_config_from(&path);
        assert_eq!((c.replay_gain.mode, c.replay_gain.preamp_db, c.rg_version), (Mode::Off, 1.5, 1));
        // the user turns it back on: the choice survives the next load
        let mut c = c;
        c.replay_gain.mode = Mode::Track;
        std::fs::write(&path, serde_json::to_vec(&c).unwrap()).unwrap();
        assert_eq!(load_config_from(&path).replay_gain.mode, Mode::Track);
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stereo-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn config_roundtrip_and_defaults() {
        let d = tmpdir("cfg");
        let p = d.join("config.json");
        assert_eq!(load_config_from(&p), Config { rg_version: 1, ..Default::default() });
        let mut c = Config { server: "http://x:4533".into(), user: "a".into(), rg_version: 1, ..Default::default() };
        c.stations.insert("k".into(), "st1".into());
        write_atomic(&p, &serde_json::to_vec(&c).unwrap());
        assert_eq!(load_config_from(&p), c);
        assert_eq!(c.radio_url(), radio_api::DEFAULT_URL);
        // The file never holds a password field.
        assert!(!fs::read_to_string(&p).unwrap().to_lowercase().contains("password"));
    }

    #[test]
    fn theme_choice_persists_and_unknown_is_dark() {
        use crate::theme::Mode;
        assert_eq!(Config::default().theme, None);
        assert_eq!(Mode::from_name(Config::default().theme.as_deref()), Mode::Dark);
        let dir = std::env::temp_dir().join(format!("stereo-theme-{}", std::process::id()));
        let p = dir.join("config.json");
        let _ = std::fs::create_dir_all(&dir);
        let c = Config { theme: Some("Light".into()), ..Default::default() };
        std::fs::write(&p, serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(Mode::from_name(load_config_from(&p).theme.as_deref()), Mode::Light);
        std::fs::write(&p, r#"{"theme":"Sepia"}"#).unwrap();
        assert_eq!(Mode::from_name(load_config_from(&p).theme.as_deref()), Mode::Dark);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn accent_choice_persists_and_defaults_to_gold() {
        let dir = std::env::temp_dir().join(format!("stereo-accent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        assert_eq!(Config::default().accent, None);
        assert_eq!(crate::accent::index_of(Config::default().accent.as_deref()), 0);
        let c = Config { accent: Some("Pink".into()), ..Default::default() };
        write_atomic(&p, &serde_json::to_vec(&c).unwrap());
        let back = load_config_from(&p);
        assert_eq!(back.accent.as_deref(), Some("Pink"));
        assert_eq!(crate::accent::SWATCHES[crate::accent::index_of(back.accent.as_deref())].1, "#E883B5");
        // an old config file without the field loads as Gold
        std::fs::write(&p, b"{\"server\":\"x\"}").unwrap();
        assert_eq!(crate::accent::index_of(load_config_from(&p).accent.as_deref()), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ai_settings_hold_no_key() {
        let c = Config { ai_custom: true, ai_base_url: Some("https://llm.example/v1".into()), ai_model: Some("m".into()), ..Default::default() };
        let json = serde_json::to_string(&c).unwrap().to_lowercase();
        assert!(json.contains("ai_base_url") && !json.contains("key"));
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), c);
        assert!(!Config::default().ai_custom);
    }

    #[test]
    fn queue_only_restores_for_same_account() {
        let d = tmpdir("q");
        let p = d.join("queue.json");
        let q = SavedQueue {
            account: "http://x|a".into(),
            entries: vec![SavedEntry { id: "s1".into(), title: "One".into(), ..Default::default() }],
            index: 0,
            position_ms: 1234,
            ..Default::default()
        };
        write_atomic(&p, &serde_json::to_vec(&q).unwrap());
        assert_eq!(load_queue_from(&p, "http://x|a"), Some(q));
        assert_eq!(load_queue_from(&p, "http://x|b"), None);
        fs::write(&p, "{broken").unwrap();
        assert_eq!(load_queue_from(&p, "http://x|a"), None);
        let json = serde_json::to_string(&SavedEntry::default()).unwrap();
        assert!(!json.contains("token") && !json.contains("http"));
    }

    /// Needs a running Secret Service: `dbus-run-session -- sh -c 'gnome-keyring-daemon --unlock
    /// --components=secrets <<< "" ; cargo test -- --ignored keyring'`.
    #[test]
    #[ignore]
    fn keyring_roundtrip() {
        let ctx = gtk::glib::MainContext::new();
        ctx.block_on(async {
            let (server, user) = ("http://stereo-test.invalid", "keyring-test");
            store_password(server, user, "s3cret-pw").await.expect("store");
            assert_eq!(load_password(server, user).await.as_deref(), Some("s3cret-pw"));
            store_password(server, user, "second").await.expect("replace");
            assert_eq!(load_password(server, user).await.as_deref(), Some("second"));
            delete_password(server, user).await;
            assert_eq!(load_password(server, user).await, None);
        });
    }

    /// Needs a Secret Service, like `keyring_roundtrip`: `cargo test -- --ignored ai_key`.
    #[test]
    #[ignore]
    fn ai_key_roundtrip() {
        let ctx = gtk::glib::MainContext::new();
        ctx.block_on(async {
            store_ai_key("sk-test-1").await.expect("store");
            assert_eq!(load_ai_key().await.as_deref(), Some("sk-test-1"));
            store_ai_key("sk-test-2").await.expect("replace");
            assert_eq!(load_ai_key().await.as_deref(), Some("sk-test-2"));
            delete_ai_key().await;
            assert_eq!(load_ai_key().await, None);
        });
    }
}
