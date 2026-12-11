//! Client for the stereo-radio backend (Stereo FM). Mirrors the Android `RadioApi`:
//! every request URL carries the Navidrome `u`/`t`/`s` token params, and JSON bodies
//! that need them also include them as `"subsonic"`.

use serde::Deserialize;
use serde_json::{json, Value};
use url::Url;

use crate::api::{self, Client};

/// No default: the radio server is self-hosted and optional (see radio/README.md). Empty hides the radio features.
pub const DEFAULT_URL: &str = "";

/// Used when no radio server is set, so a stray call fails like an unreachable host instead of panicking
/// (`.invalid` never resolves, RFC 2606).
const UNSET_URL: &str = "http://radio-not-set.invalid";

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct CreateStationResponse {
    pub station_id: String,
    pub vibe: Option<String>,
    /// "<name> Radio" for an artist, album or playlist station; null for the older kinds.
    #[serde(default)]
    pub title: Option<String>,
}

/// What a station can be seeded from (the `seed.type` of `POST /v1/stations`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedKind {
    Artist,
    Album,
    Playlist,
}

impl SeedKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SeedKind::Artist => "artist",
            SeedKind::Album => "album",
            SeedKind::Playlist => "playlist",
        }
    }
}

/// True for the error `send` makes of a 404 (the seed has no songs, or does not exist).
pub fn is_not_found(e: &api::Error) -> bool {
    matches!(e, api::Error::Http(m) if m == "HTTP 404")
}

/// One playlist item: a Subsonic song, or a DJ segment streamed from `audio_url`.
#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct RadioItem {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    #[serde(rename = "coverArt")]
    pub cover_art: Option<String>,
    #[serde(rename = "durationSec")]
    pub duration_sec: Option<u32>,
    pub reason: Option<String>,
    pub text: Option<String>,
    pub audio_url: Option<String>,
}

impl RadioItem {
    pub fn is_dj(&self) -> bool {
        self.kind == "dj"
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct NextResponse {
    #[serde(default)]
    pub items: Vec<RadioItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StationState {
    pub station_id: String,
    pub vibe: Option<String>,
    pub rules: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CallinResponse {
    pub reply: String,
    pub vibe: Option<String>,
    pub rules: Option<Value>,
}

#[derive(Clone)]
pub struct RadioApi {
    base: String,
    nav: Client,
}

impl RadioApi {
    pub fn new(base: &str, nav: Client) -> RadioApi {
        let base = if base.trim().is_empty() { UNSET_URL } else { base };
        RadioApi { base: api::normalize_server(base), nav }
    }

    pub fn url(&self, path: &str) -> Url {
        self.url_with_salt(path, &api::random_salt())
    }

    pub fn url_with_salt(&self, path: &str, salt: &str) -> Url {
        let sep = if path.starts_with('/') { "" } else { "/" };
        let mut url = Url::parse(&format!("{}{sep}{path}", self.base)).expect("radio url");
        {
            let mut q = url.query_pairs_mut();
            for (k, v) in self.nav.auth_params_with_salt(salt) {
                q.append_pair(&k, &v);
            }
        }
        url
    }

    /// The `"subsonic"` object for JSON bodies: `{u, t, s}`.
    pub fn auth_json(&self) -> Value {
        let [(_, u), (_, t), (_, s)] = self.nav.auth_params();
        json!({ "u": u, "t": t, "s": s })
    }

    /// Direct stream URL for a DJ item, auth included. `audio_url` is the relative path from the API
    /// (or already absolute).
    pub fn dj_audio_url(&self, audio_url: &str) -> String {
        if audio_url.starts_with("http://") || audio_url.starts_with("https://") {
            if let Ok(mut u) = Url::parse(audio_url) {
                for (k, v) in self.nav.auth_params() {
                    u.query_pairs_mut().append_pair(&k, &v);
                }
                return u.to_string();
            }
        }
        self.url(audio_url).to_string()
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> api::Result<reqwest::Response> {
        let resp = req.send().await.map_err(|e| api::Error::Http(if e.is_connect() {
            "Could not reach the radio station".to_string()
        } else {
            e.without_url().to_string()
        }))?;
        if resp.status().as_u16() == 404 {
            return Err(api::Error::Http("HTTP 404".into()));
        }
        if !resp.status().is_success() {
            return Err(api::Error::Http(format!("Radio station: HTTP {}", resp.status().as_u16())));
        }
        Ok(resp)
    }

    async fn post_json<T: for<'de> Deserialize<'de>>(&self, path: &str, body: Value) -> api::Result<T> {
        let resp = self.send(self.nav.http().post(self.url(path)).json(&body)).await?;
        resp.json().await.map_err(|e| api::Error::Parse(e.to_string()))
    }

    pub async fn create_station(&self, vibe: Option<&str>) -> api::Result<CreateStationResponse> {
        let mut body = json!({ "subsonic": self.auth_json() });
        if let Some(v) = vibe.filter(|v| !v.trim().is_empty()) {
            body["vibe"] = json!(v.trim());
        }
        self.post_json("/v1/stations", body).await
    }

    /// A station from an artist, album or playlist (`seed` wins over any vibe). 404 = nothing to play.
    pub async fn create_seeded_station(&self, kind: SeedKind, id: &str) -> api::Result<CreateStationResponse> {
        let body = json!({ "seed": { "type": kind.as_str(), "id": id }, "subsonic": self.auth_json() });
        self.post_json("/v1/stations", body).await
    }

    pub async fn next(&self, station: &str, count: u32, recently_played: &[String]) -> api::Result<NextResponse> {
        let body = json!({ "count": count, "recently_played": recently_played, "subsonic": self.auth_json() });
        self.post_json(&format!("/v1/stations/{station}/next"), body).await
    }

    /// `now_playing_id` is the song the listener means by "this".
    pub async fn call_in(&self, station: &str, text: &str, now_playing_id: Option<&str>) -> api::Result<CallinResponse> {
        let mut body = json!({ "text": text, "subsonic": self.auth_json() });
        if let Some(id) = now_playing_id {
            body["now_playing_id"] = json!(id);
        }
        self.post_json(&format!("/v1/stations/{station}/callin"), body).await
    }

    /// `action`: played, skipped, liked or disliked. The server answers 204.
    pub async fn feedback(&self, station: &str, song_id: &str, action: &str) -> api::Result<()> {
        let body = json!({ "song_id": song_id, "action": action, "subsonic": self.auth_json() });
        self.send(self.nav.http().post(self.url(&format!("/v1/stations/{station}/feedback"))).json(&body))
            .await
            .map(|_| ())
    }

    /// `POST /v1/playlists/draft`: a draft of library songs for a prompt. Building can take a minute (the model
    /// works through tools), so this request waits longer than the others. The custom endpoint's key rides in the
    /// body only; errors never include the body.
    pub async fn draft(&self, req: &crate::ai_playlist::DraftRequest) -> api::Result<crate::ai_playlist::Draft> {
        let body = req.body(self.auth_json());
        let rb = self.nav.http().post(self.url("/v1/playlists/draft")).timeout(std::time::Duration::from_secs(150)).json(&body);
        let resp = self.send(rb).await?;
        resp.json().await.map_err(|e| api::Error::Parse(e.to_string()))
    }

    /// `GET /v1/discover`: shelves of music to find. `refresh` skips the server's 3 h page cache.
    pub async fn discover(&self, refresh: bool) -> api::Result<crate::discover::Page> {
        let mut url = self.url("/v1/discover");
        if refresh {
            url.query_pairs_mut().append_pair("refresh", "true");
        }
        let body = self.send(self.nav.http().get(url)).await?.text().await.map_err(|e| api::Error::Http(e.without_url().to_string()))?;
        crate::discover::Page::parse(&body).map_err(api::Error::Parse)
    }

    /// `POST /v1/discover/request`: ask Lidarr for an artist or album. 503 = no Lidarr, 502 = Lidarr refused
    /// (see `discover::request_error`).
    pub async fn discover_request(&self, item: &crate::discover::Item) -> api::Result<()> {
        let rb = self.nav.http().post(self.url("/v1/discover/request")).json(&crate::discover::request_body(item));
        self.send(rb).await.map(|_| ())
    }

    /// `POST /v1/discover/hide`: "Not interested" in an artist or album, for good until `discover_unhide`.
    pub async fn discover_hide(&self, item: &crate::discover::Item) -> api::Result<()> {
        let rb = self.nav.http().post(self.url("/v1/discover/hide")).json(&crate::discover::hide_body(item));
        self.send(rb).await.map(|_| ())
    }

    /// `POST /v1/discover/unhide`: show a hidden artist or album again.
    pub async fn discover_unhide(&self, h: &crate::discover::Hidden) -> api::Result<()> {
        let rb = self.nav.http().post(self.url("/v1/discover/unhide")).json(&h.body());
        self.send(rb).await.map(|_| ())
    }

    /// `GET /v1/discover/hidden`: everything marked "Not interested", newest first.
    pub async fn discover_hidden(&self) -> api::Result<Vec<crate::discover::Hidden>> {
        let body = self.send(self.nav.http().get(self.url("/v1/discover/hidden"))).await?.text().await.map_err(|e| api::Error::Http(e.without_url().to_string()))?;
        crate::discover::parse_hidden(&body).map_err(api::Error::Parse)
    }

    /// `GET /v1/requests/search?q=`: artists and albums Lidarr's metadata knows (MusicBrainz), with what you already have.
    pub async fn requests_search(&self, q: &str) -> api::Result<crate::requests::Search> {
        let mut url = self.url("/v1/requests/search");
        url.query_pairs_mut().append_pair("q", q);
        let body = self.send(self.nav.http().get(url)).await?.text().await.map_err(|e| api::Error::Http(e.without_url().to_string()))?;
        crate::requests::Search::parse(&body).map_err(api::Error::Parse)
    }

    /// `GET /v1/requests/artist/{mbid}`: the artist page before adding.
    pub async fn requests_artist(&self, mbid: &str) -> api::Result<crate::requests::Preview> {
        let body = self.send(self.nav.http().get(self.url(&format!("/v1/requests/artist/{mbid}")))).await?.text().await.map_err(|e| api::Error::Http(e.without_url().to_string()))?;
        crate::requests::Preview::parse(&body).map_err(api::Error::Parse)
    }

    /// `GET /v1/requests/options`: Lidarr's folders and profiles, with its defaults.
    pub async fn requests_options(&self) -> api::Result<crate::requests::Options> {
        let body = self.send(self.nav.http().get(self.url("/v1/requests/options"))).await?.text().await.map_err(|e| api::Error::Http(e.without_url().to_string()))?;
        crate::requests::Options::parse(&body).map_err(api::Error::Parse)
    }

    /// `POST /v1/requests/artist` (body from `requests::artist_body`). 503 = no Lidarr, 502 = Lidarr refused.
    pub async fn requests_add_artist(&self, body: &Value) -> api::Result<()> {
        self.send(self.nav.http().post(self.url("/v1/requests/artist")).json(body)).await.map(|_| ())
    }

    /// `POST /v1/requests/album` (body from `requests::album_body`).
    pub async fn requests_add_album(&self, body: &Value) -> api::Result<()> {
        self.send(self.nav.http().post(self.url("/v1/requests/album")).json(body)).await.map(|_| ())
    }

    /// `GET /v1/requests`: everything asked for, with where it is.
    pub async fn requests_list(&self) -> api::Result<crate::requests::List> {
        let body = self.send(self.nav.http().get(self.url("/v1/requests"))).await?.text().await.map_err(|e| api::Error::Http(e.without_url().to_string()))?;
        crate::requests::List::parse(&body).map_err(api::Error::Parse)
    }

    /// `POST /v1/requests/{id}/retry`: search again now.
    pub async fn requests_retry(&self, id: &str) -> api::Result<()> {
        self.send(self.nav.http().post(self.url(&format!("/v1/requests/{id}/retry")))).await.map(|_| ())
    }

    /// `POST /v1/requests/{id}/dismiss`: off the list only; Lidarr is untouched.
    pub async fn requests_dismiss(&self, id: &str) -> api::Result<()> {
        self.send(self.nav.http().post(self.url(&format!("/v1/requests/{id}/dismiss")))).await.map(|_| ())
    }

    /// A GET of a genre-cleanup endpoint (`/v1/genres/...`) as JSON. The `u`/`t`/`s` auth rides on every call: the
    /// server only reads the library from a credentialed request.
    pub async fn genres_json(&self, path: &str, extra: &[(&str, String)]) -> api::Result<Value> {
        let mut url = self.url(path);
        for (k, v) in extra {
            url.query_pairs_mut().append_pair(k, v);
        }
        let resp = self.send(self.nav.http().get(url).timeout(std::time::Duration::from_secs(60))).await?;
        resp.json().await.map_err(|e| api::Error::Parse(e.to_string()))
    }

    /// The station's state, or `None` when it no longer exists (404).
    pub async fn station(&self, station: &str) -> api::Result<Option<StationState>> {
        match self.send(self.nav.http().get(self.url(&format!("/v1/stations/{station}")))).await {
            Ok(r) => Ok(Some(r.json().await.map_err(|e| api::Error::Parse(e.to_string()))?)),
            Err(api::Error::Http(m)) if m == "HTTP 404" => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// Human line for a station's `rules` object: the artists, genres and moods it understood.
pub fn describe_rules(rules: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(obj) = rules.as_object() {
        for (k, v) in obj {
            let items: Vec<String> = match v {
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                Value::String(s) if !s.is_empty() => vec![s.clone()],
                _ => vec![],
            };
            if !items.is_empty() {
                out.push(format!("{}: {}", k.replace('_', " "), items.join(", ")));
            }
        }
    }
    out
}

/// True when the queue runs out soon enough that radio should fetch the next batch
/// (fewer than 3 upcoming tracks).
pub fn should_fetch_more(queue_len: usize, current_index: usize) -> bool {
    queue_len.saturating_sub(current_index + 1) <= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn api() -> RadioApi {
        RadioApi::new("radio.example:8410/", Client::new("https://nd.example", "alice", "sesame"))
    }

    #[test]
    fn urls_carry_subsonic_auth() {
        let u = api().url_with_salt("/v1/stations", "c19b2d");
        assert_eq!(u.as_str().split('?').next().unwrap(), "http://radio.example:8410/v1/stations");
        let q: HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["u"], "alice");
        assert_eq!(q["s"], "c19b2d");
        assert_eq!(q["t"], "26719a1196d2a940705a59634eb18eab");
    }

    #[test]
    fn auth_json_has_u_t_s_only() {
        let j = api().auth_json();
        let o = j.as_object().unwrap();
        assert_eq!(o.len(), 3);
        assert_eq!(o["u"], "alice");
        assert_eq!(o["t"].as_str().unwrap().len(), 32);
        assert!(!j.to_string().contains("sesame"));
    }

    #[test]
    fn dj_audio_url_is_authenticated() {
        let u = Url::parse(&api().dj_audio_url("/v1/audio/abc.mp3")).unwrap();
        assert_eq!(u.path(), "/v1/audio/abc.mp3");
        assert!(u.query_pairs().any(|(k, _)| k == "t"));
    }

    #[test]
    fn parses_next_with_dj_item() {
        let body = r#"{"items":[
            {"type":"song","id":"s1","title":"One","artist":"X","album":"Y","coverArt":"al-1","durationSec":200,"reason":"you like X"},
            {"type":"dj","id":"d1","text":"That was X.","audio_url":"/v1/audio/d1.mp3"},
            {"type":"dj","id":"d2","text":"tts failed"}]}"#;
        let n: NextResponse = serde_json::from_str(body).unwrap();
        assert_eq!(n.items.len(), 3);
        assert!(!n.items[0].is_dj());
        assert_eq!(n.items[0].reason.as_deref(), Some("you like X"));
        assert!(n.items[1].is_dj() && n.items[1].audio_url.is_some());
        assert!(n.items[2].audio_url.is_none());
    }

    #[test]
    fn parses_station_and_callin() {
        let s: StationState = serde_json::from_str(r#"{"station_id":"st1","vibe":"late night","rules":{"artists":["Bonobo"],"avoid_genres":[]}}"#).unwrap();
        assert_eq!(s.station_id, "st1");
        let lines = describe_rules(s.rules.as_ref().unwrap());
        assert_eq!(lines, vec!["artists: Bonobo".to_string()]);
        let c: CallinResponse = serde_json::from_str(r#"{"reply":"Sure.","vibe":"mellow","rules":{}}"#).unwrap();
        assert_eq!(c.reply, "Sure.");
    }

    #[test]
    fn parses_seeded_station_and_legacy() {
        let c: CreateStationResponse = serde_json::from_str(r#"{"station_id":"ab12","vibe":null,"title":"The Killers Radio","source":{"type":"artist","id":"ar-1","name":"The Killers","home_artists":["The Killers"],"song_count":38}}"#).unwrap();
        assert_eq!(c.title.as_deref(), Some("The Killers Radio"));
        let old: CreateStationResponse = serde_json::from_str(r#"{"station_id":"x","vibe":"late","title":null,"source":null}"#).unwrap();
        assert_eq!(old.title, None);
        let older: CreateStationResponse = serde_json::from_str(r#"{"station_id":"x","vibe":null}"#).unwrap();
        assert_eq!(older.title, None);
        assert_eq!(SeedKind::Playlist.as_str(), "playlist");
        assert!(is_not_found(&api::Error::Http("HTTP 404".into())));
        assert!(!is_not_found(&api::Error::Http("Could not reach the radio station".into())));
    }

    #[test]
    fn fetch_more_threshold() {
        assert!(should_fetch_more(5, 2));
        assert!(!should_fetch_more(10, 2));
        assert!(should_fetch_more(1, 0));
    }
}
