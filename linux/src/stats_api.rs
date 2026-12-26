//! Client for the stereo-stats service (docs/stats-design.md): play events out, summaries, top lists, the offline
//! bundle, coverage and Wrapped decks in. The base URL is `<server>/stereo-stats`; every request carries the same
//! `u`/`t`/`s` params the Subsonic calls do. JSON shapes follow `stats/stereo_stats/{app,stats,wrapped}.py` exactly.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::api::{describe, Client, Error, Result};

pub const BASE_PATH: &str = "stereo-stats";

// ---------------------------------------------------------------- play events (outgoing)

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EventContext {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One listen, exactly the JSON the service takes (design 2.4).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayEvent {
    pub id: String,
    pub track_id: String,
    /// Device clock, UTC, "2026-12-07T21:46:12Z".
    pub started_at: String,
    /// Device UTC offset in minutes at that moment, east positive.
    pub tz_offset_min: i32,
    pub ms_played: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// finished | skipped | replaced | stopped | error | app_closed. `None` while the listen is still running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<EventContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shuffle: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline: Option<bool>,
    pub client: String,
    pub app_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
}

/// `{accepted, duplicate, dropped, rejected: [{id, reason}]}`. Every id in it is done.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct BatchReply {
    pub accepted: Vec<String>,
    pub duplicate: Vec<String>,
    pub dropped: Vec<String>,
    pub rejected: Vec<Value>,
}

impl BatchReply {
    /// All ids the server is finished with (accepted, duplicate, dropped, rejected).
    pub fn done_ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self.accepted.iter().chain(&self.duplicate).chain(&self.dropped).cloned().collect();
        for r in &self.rejected {
            match r {
                Value::String(s) => v.push(s.clone()),
                Value::Object(o) => {
                    if let Some(Value::String(s)) = o.get("id") {
                        v.push(s.clone());
                    }
                }
                _ => {}
            }
        }
        v
    }
}

/// Epoch seconds to "YYYY-MM-DDTHH:MM:SSZ".
pub fn iso_utc(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (Howard Hinnant's algorithm).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Days since 1970-01-01 of a civil date.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A random UUID v4 (the id that makes delivery idempotent).
pub fn new_uuid() -> String {
    use rand::Rng;
    let mut b: [u8; 16] = rand::rng().random();
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let h: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", h[0..4].concat(), h[4..6].concat(), h[6..8].concat(), h[8..10].concat(), h[10..16].concat())
}

// ---------------------------------------------------------------- responses (incoming)

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Totals {
    pub ms: f64,
    pub plays: f64,
    pub songs: f64,
    pub artists: f64,
    pub albums: f64,
    pub active_days: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Delta {
    pub previous: f64,
    pub change: f64,
    pub pct: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Deltas {
    pub ms: Delta,
    pub plays: Delta,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Bucket {
    pub key: String,
    pub minutes: f64,
    pub plays: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Activity {
    pub granularity: String,
    pub series: Vec<Bucket>,
}

/// One ranked row of any kind (songs, albums, artists, genres); the fields a kind does not have stay empty.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Item {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub variant: Option<String>,
    pub plays: f64,
    pub ms: f64,
    pub share: f64,
    pub rank: Option<i64>,
    pub previous_rank: Option<i64>,
    pub nd_song_id: Option<String>,
    pub nd_album_id: Option<String>,
    pub nd_artist_id: Option<String>,
    pub in_library: bool,
    pub first_day: Option<String>,
}

impl Item {
    /// The title shown: a song's `title`, otherwise `name`.
    pub fn display(&self) -> String {
        self.title.clone().or_else(|| self.name.clone()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct DecadeShare {
    pub decade: i64,
    pub plays: f64,
    pub share: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Decades {
    pub decades: Vec<DecadeShare>,
    pub top_year: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Clock {
    pub grid: Vec<Vec<f64>>,
    pub busiest_hour: Option<i64>,
    pub busiest_weekday: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Streaks {
    pub current: i64,
    pub longest: i64,
    pub longest_from: Option<String>,
    pub longest_to: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct DayMinutes {
    pub day: String,
    pub minutes: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct DayPlays {
    pub day: String,
    pub plays: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct LatestNight {
    pub day: String,
    pub time: String,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Replayed {
    pub day: String,
    pub title: String,
    pub artist: String,
    pub plays: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Records {
    pub biggest_day: Option<DayMinutes>,
    pub most_plays_day: Option<DayPlays>,
    pub latest_night: Option<LatestNight>,
    pub most_replayed: Option<Replayed>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct RepeatSong {
    pub id: Option<i64>,
    pub title: String,
    pub artist: String,
    pub plays: f64,
    pub nd_song_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct NewToYou {
    pub count: f64,
    pub artists: Vec<Item>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct SkippedSong {
    pub title: String,
    pub artist: String,
    pub skipped: f64,
    pub started: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Skips {
    pub started: f64,
    pub finished: f64,
    pub skipped: f64,
    pub finished_share: f64,
    pub most_skipped: Vec<SkippedSong>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct NamedShare {
    pub name: String,
    pub plays: f64,
    pub share: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct HowYouListen {
    pub plays: f64,
    pub context: Vec<NamedShare>,
    pub device: Vec<NamedShare>,
    pub shuffle_share: f64,
    pub offline_share: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Top50 {
    pub songs: Vec<Item>,
    pub artists: Vec<Item>,
    pub albums: Vec<Item>,
    pub genres: Vec<Item>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Summary {
    pub range: String,
    pub from: String,
    pub to: String,
    pub generated_at: i64,
    pub totals: Totals,
    pub empty: bool,
    pub history_starts: Option<String>,
    pub deltas: Option<Deltas>,
    pub activity: Activity,
    pub top_artists: Vec<Item>,
    pub top_songs: Vec<Item>,
    pub top_albums: Vec<Item>,
    pub top_genres: Vec<Item>,
    pub decades: Decades,
    pub early: bool,
    pub clock: Clock,
    pub streaks: Streaks,
    pub records: Records,
    pub on_repeat: Vec<RepeatSong>,
    pub new_to_you: Option<NewToYou>,
    pub skips: Option<Skips>,
    pub how_you_listen: Option<HowYouListen>,
    pub top50: Option<Top50>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Bundle {
    pub etag: String,
    pub generated_at: i64,
    #[serde(skip_serializing)]
    pub ranges: HashMap<String, Summary>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct TopPage {
    pub range: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub sort: Option<String>,
    pub has_previous: bool,
    pub total: i64,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Coverage {
    pub first_play_day: Option<String>,
    pub last_play_day: Option<String>,
    pub spotify: String,
    pub spotify_last_run: Option<f64>,
    /// The service understands `spotify=0` (it came with the setting).
    pub spotify_switch: bool,
    pub pending_rematch: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct WrappedYear {
    pub year: i64,
    pub minutes: f64,
    pub plays: f64,
    pub ready: bool,
    pub current: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct WrappedMonth {
    pub month: String,
    pub minutes: f64,
    pub plays: f64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct WrappedList {
    pub years: Vec<WrappedYear>,
    pub months: Vec<WrappedMonth>,
    pub current_year_ready: bool,
}

/// A Wrapped deck. The cards stay raw JSON (their shape depends on `type`); `wrapped_ui` reads what it draws.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Deck {
    pub period: String,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub ready: bool,
    pub cards: Vec<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ItemDetail {
    pub kind: String,
    pub name: String,
    pub first_play: Option<String>,
    pub last_play: Option<String>,
    pub plays_all_time: f64,
    pub ms_all_time: f64,
    pub by_month: Vec<ItemMonth>,
    pub top_songs: Vec<Item>,
    pub rank_history: Vec<RankYear>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ItemMonth {
    pub month: String,
    pub plays: f64,
    pub minutes: f64,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct RankYear {
    pub year: i64,
    pub rank: Option<i64>,
}

// ---------------------------------------------------------------- client

/// What a request to the stats service can end as, beyond an error.
#[derive(Debug)]
pub enum Reply<T> {
    Fresh(T),
    /// 304: the copy we hold is current.
    NotModified,
}

/// "off" on every answer that leaves out the Spotify history.
const SPOTIFY_HEADER: &str = "X-Stereo-Spotify";
/// The offline pack covers the whole history: a slow server may need much longer for it than for anything else.
const BUNDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Reads the stats, with or without the imported Spotify history ("Include Spotify history").
#[derive(Clone)]
pub struct Stats {
    client: Client,
    /// Only what Stereo counted itself.
    pub own_only: bool,
}

impl Client {
    pub fn stats(&self, own_only: bool) -> Stats {
        Stats { client: self.clone(), own_only }
    }

    /// `<server>/stereo-stats/<path>` with auth and `params`. `STEREO_STATS_URL` overrides the base (testing).
    pub fn stats_url(&self, path: &str, params: &[(&str, String)]) -> Url {
        let base = std::env::var("STEREO_STATS_URL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| self.server().to_string());
        let mut url = Url::parse(&crate::api::normalize_server(&base)).expect("server url validated at login");
        {
            let mut segs = url.path_segments_mut().expect("http(s) url");
            segs.pop_if_empty();
            if std::env::var("STEREO_STATS_URL").is_err() {
                segs.push(BASE_PATH);
            }
            for s in path.split('/').filter(|s| !s.is_empty()) {
                segs.push(s);
            }
        }
        {
            let mut q = url.query_pairs_mut();
            for (k, v) in self.auth_params() {
                q.append_pair(&k, &v);
            }
            for (k, v) in params {
                q.append_pair(k, v);
            }
        }
        url
    }

    /// `POST /v1/plays`: up to 200 events.
    pub async fn stats_post_plays(&self, events: &[PlayEvent]) -> Result<BatchReply> {
        let url = self.stats_url("v1/plays", &[]);
        let resp = self.http().post(url).json(&serde_json::json!({ "plays": events })).send().await.map_err(|e| Error::Http(describe(e)))?;
        if !resp.status().is_success() {
            return Err(Error::Http(format!("HTTP {}", resp.status().as_u16())));
        }
        let body = resp.text().await.map_err(|e| Error::Http(describe(e)))?;
        serde_json::from_str(&body).map_err(|e| Error::Parse(e.to_string()))
    }
}

impl Stats {
    fn request(&self, path: &str, params: &[(&str, String)]) -> reqwest::RequestBuilder {
        let mut params = params.to_vec();
        if self.own_only {
            params.push(("spotify", "0".into()));
        }
        self.client.http().get(self.client.stats_url(path, &params))
    }

    fn bundle_request(&self, params: &[(&str, String)]) -> reqwest::RequestBuilder {
        self.request("v1/stats/bundle", params).timeout(BUNDLE_TIMEOUT)
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<(u16, String)> {
        let resp = request.send().await.map_err(|e| Error::Http(describe(e)))?;
        let code = resp.status().as_u16();
        if code != 304 && !resp.status().is_success() {
            return Err(Error::Http(format!("HTTP {code}")));
        }
        if self.own_only && resp.headers().get(SPOTIFY_HEADER).is_none_or(|v| v != "off") {
            return Err(Error::SpotifyIncluded);
        }
        if code == 304 {
            return Ok((code, String::new()));
        }
        let body = resp.text().await.map_err(|e| Error::Http(describe(e)))?;
        Ok((code, body))
    }

    async fn json<T: serde::de::DeserializeOwned>(&self, path: &str, params: &[(&str, String)]) -> Result<T> {
        let (_, body) = self.send(self.request(path, params)).await?;
        serde_json::from_str(&body).map_err(|e| Error::Parse(e.to_string()))
    }

    /// The offline pack, as the raw body (it is cached to disk verbatim) with its parsed form. `have` is the etag we hold.
    pub async fn bundle(&self, have: Option<&str>) -> Result<Reply<(String, Bundle)>> {
        let mut p = Vec::new();
        if let Some(h) = have {
            p.push(("have", h.to_string()));
        }
        let (code, body) = self.send(self.bundle_request(&p)).await?;
        if code == 304 {
            return Ok(Reply::NotModified);
        }
        let b: Bundle = serde_json::from_str(&body).map_err(|e| Error::Parse(e.to_string()))?;
        Ok(Reply::Fresh((body, b)))
    }

    pub async fn summary(&self, range: &str, from: Option<&str>, to: Option<&str>) -> Result<Summary> {
        let mut p = vec![("range", range.to_string())];
        if let (Some(f), Some(t)) = (from, to) {
            p.push(("from", f.to_string()));
            p.push(("to", t.to_string()));
        }
        self.json("v1/stats/summary", &p).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn top(&self, kind: &str, range: &str, from: Option<&str>, to: Option<&str>, sort: &str, limit: u32, offset: u32) -> Result<TopPage> {
        let mut p = vec![("range", range.to_string()), ("sort", sort.to_string()), ("limit", limit.to_string()), ("offset", offset.to_string())];
        if let (Some(f), Some(t)) = (from, to) {
            p.push(("from", f.to_string()));
            p.push(("to", t.to_string()));
        }
        self.json(&format!("v1/stats/top/{kind}"), &p).await
    }

    pub async fn coverage(&self) -> Result<Coverage> {
        self.json("v1/stats/coverage", &[]).await
    }

    pub async fn item(&self, kind: &str, id: &str, range: &str) -> Result<ItemDetail> {
        self.json(&format!("v1/stats/item/{kind}/{id}"), &[("range", range.to_string())]).await
    }

    pub async fn wrapped_list(&self) -> Result<WrappedList> {
        self.json("v1/wrapped", &[]).await
    }

    pub async fn wrapped_deck(&self, period: &str) -> Result<Deck> {
        self.json(&format!("v1/wrapped/{period}"), &[]).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_and_civil_round_trip() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(1_796_679_972), "2026-12-07T21:46:12Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        for d in [-1000, 0, 59, 11_016, 20_000, 24_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
    }

    #[test]
    fn uuid_looks_like_v4() {
        let u = new_uuid();
        assert_eq!(u.len(), 36);
        assert_eq!(u.as_bytes()[14], b'4');
        assert!(matches!(u.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        assert_ne!(u, new_uuid());
    }

    #[test]
    fn stats_url_sits_under_the_server_and_carries_auth() {
        let c = Client::new("https://navidrome.example.org", "demo", "pw");
        let u = c.stats_url("v1/stats/top/artists", &[("range", "30d".into())]).to_string();
        assert!(u.starts_with("https://navidrome.example.org/stereo-stats/v1/stats/top/artists?u=demo&t="), "{u}");
        assert!(u.contains("&s=") && u.contains("range=30d"));
        let c2 = Client::new("http://host:4533/", "demo", "pw");
        assert!(c2.stats_url("v1/plays", &[]).as_str().starts_with("http://host:4533/stereo-stats/v1/plays?"));
    }

    /// Answers one request with `head` (status and headers) and `body`; returns the server's address and the request line.
    fn serve(head: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let t = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = c.read(&mut buf).unwrap();
            write!(c, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string()
        });
        (url, t)
    }

    fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    #[test]
    fn the_bundle_may_take_two_minutes() {
        let r = Client::new("https://music.example.com", "demo", "pw").stats(false).bundle_request(&[]).build().unwrap();
        assert_eq!(r.timeout(), Some(&std::time::Duration::from_secs(120)));
    }

    #[test]
    fn without_spotify_the_request_says_so_and_the_answer_must_too() {
        let (url, t) = serve("200 OK\r\nX-Stereo-Spotify: off", r#"{"first_play_day":"2026-12-05","spotify":"imported","spotify_switch":true}"#);
        let c = block_on(Client::new(&url, "demo", "pw").stats(true).coverage()).unwrap();
        assert!(c.spotify_switch);
        assert!(t.join().unwrap().contains("spotify=0"));
        // an older service ignores the parameter: its numbers are the mixed ones
        let (url, _t) = serve("200 OK", r#"{"etag":"e1","ranges":{}}"#);
        assert!(matches!(block_on(Client::new(&url, "demo", "pw").stats(true).bundle(None)), Err(Error::SpotifyIncluded)));
        let (url, _t) = serve("304 Not Modified", "");
        assert!(matches!(block_on(Client::new(&url, "demo", "pw").stats(true).bundle(Some("e1"))), Err(Error::SpotifyIncluded)));
        // with everything counted nothing changes for either
        let (url, t) = serve("200 OK", r#"{"etag":"e1","ranges":{}}"#);
        assert!(matches!(block_on(Client::new(&url, "demo", "pw").stats(false).bundle(None)), Ok(Reply::Fresh(_))));
        assert!(!t.join().unwrap().contains("spotify"));
    }

    #[test]
    fn batch_reply_done_ids_include_rejected() {
        let r: BatchReply = serde_json::from_str(r#"{"accepted":["a"],"duplicate":["b"],"dropped":["c"],"rejected":[{"id":"d","reason":"x"}]}"#).unwrap();
        assert_eq!(r.done_ids(), vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn summary_parses_server_shapes() {
        let s: Summary = serde_json::from_str(
            r#"{"range":"30d","from":"2026-11-08","to":"2026-12-07","generated_at":1796679972,
            "totals":{"ms":12345678,"plays":80,"songs":60,"artists":19,"albums":30,"active_days":4},"empty":false,
            "history_starts":"2026-12-05","deltas":null,"activity":{"granularity":"day","series":[{"key":"2026-12-05","minutes":30,"plays":8}]},
            "top_artists":[{"id":1,"name":"Ella Langley","plays":12,"ms":2000000,"nd_artist_id":"x","in_library":true,"rank":1,"previous_rank":null}],
            "top_genres":[{"name":"Country","plays":10.5,"ms":1,"share":0.4,"rank":1}],
            "decades":{"decades":[{"decade":2020,"plays":50,"share":0.6}],"top_year":2026},"early":true,
            "clock":{"grid":[[0,1],[2,3]],"busiest_hour":null,"busiest_weekday":null},
            "streaks":{"current":3,"longest":3,"longest_from":"2026-12-05","longest_to":"2026-12-07"},
            "records":{"biggest_day":{"day":"2026-12-06","minutes":120},"most_plays_day":null,"latest_night":null,"most_replayed":null},
            "on_repeat":[],"new_to_you":null,"skips":null,"how_you_listen":null,"variety":{"artists_per_100_plays":3}}"#,
        )
        .unwrap();
        assert_eq!(s.totals.plays, 80.0);
        assert!(s.deltas.is_none() && s.early && s.new_to_you.is_none());
        assert_eq!(s.top_artists[0].previous_rank, None);
        assert_eq!(s.top_genres[0].plays, 10.5);
        assert_eq!(s.records.biggest_day.as_ref().unwrap().minutes, 120.0);
    }
}
