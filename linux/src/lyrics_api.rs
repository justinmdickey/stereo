//! The HTTP side of the lyrics chain: the Navidrome endpoints through [`Client`] and LRCLIB through its HTTP client.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;

use crate::api::{Client, Error};
use crate::lyrics::{Fetch, LrcRecord, Query, Structured, Transient};

pub const LRCLIB_USER_AGENT: &str = "Stereo (https://github.com/justinmdickey/stereo)";
const LRCLIB_DEFAULT: &str = "https://lrclib.net";

/// `STEREO_LRCLIB_URL` points the lookups at a fake (tests, screenshots); never set in normal use.
pub fn lrclib_base() -> String {
    std::env::var("STEREO_LRCLIB_URL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| LRCLIB_DEFAULT.to_string()).trim_end_matches('/').to_string()
}

pub struct ApiFetch {
    pub client: Client,
    pub lrclib: String,
}

impl ApiFetch {
    pub fn new(client: Client) -> ApiFetch {
        ApiFetch { client, lrclib: lrclib_base() }
    }
}

/// "The server doesn't have that" (API error, 4xx) is an answer; anything else is a failure that may pass.
fn classify<T: Default>(r: Result<T, Error>) -> Result<T, Transient> {
    match r {
        Ok(v) => Ok(v),
        Err(Error::Api { .. }) | Err(Error::Parse(_)) => Ok(T::default()),
        Err(Error::Http(m)) if m.starts_with("HTTP 4") => Ok(T::default()),
        Err(e) => Err(Transient(e.to_string())),
    }
}

fn ext_cache() -> &'static Mutex<HashMap<String, bool>> {
    static C: std::sync::OnceLock<Mutex<HashMap<String, bool>>> = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawRecord {
    track_name: String,
    name: String,
    duration: Option<f64>,
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl From<RawRecord> for LrcRecord {
    fn from(r: RawRecord) -> LrcRecord {
        LrcRecord {
            track_name: if r.track_name.is_empty() { r.name } else { r.track_name },
            duration: r.duration,
            instrumental: r.instrumental,
            plain: r.plain_lyrics,
            synced: r.synced_lyrics,
        }
    }
}

pub fn parse_structured(v: &serde_json::Value) -> Structured {
    let synced = v["synced"].as_bool().unwrap_or(false);
    let lines = v["line"]
        .as_array()
        .map(|a| a.iter().map(|l| (l["start"].as_u64().or_else(|| l["start"].as_f64().map(|f| f.max(0.0) as u64)), l["value"].as_str().unwrap_or("").to_string())).collect())
        .unwrap_or_default();
    Structured { synced, offset_ms: v["offset"].as_i64().unwrap_or(0), lines }
}

impl ApiFetch {
    async fn lrclib(&self, path: &str, q: &Query, with_album: bool) -> Result<Option<serde_json::Value>, Transient> {
        let mut params = vec![("track_name", q.title.clone()), ("artist_name", q.artist.clone())];
        if with_album {
            if let Some(a) = q.album.clone().filter(|a| !a.is_empty()) {
                params.push(("album_name", a));
            }
            if let Some(d) = q.duration_secs {
                params.push(("duration", d.to_string()));
            }
        }
        let mut url = url::Url::parse(&format!("{}{path}", self.lrclib)).map_err(|e| Transient(e.to_string()))?;
        url.query_pairs_mut().extend_pairs(params.iter().map(|(k, v)| (*k, v.as_str())));
        let resp = self
            .client
            .http()
            .get(url)
            .header("User-Agent", LRCLIB_USER_AGENT)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| Transient(e.without_url().to_string()))?;
        let status = resp.status();
        if status.as_u16() == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(Transient(format!("LRCLIB HTTP {}", status.as_u16())));
        }
        resp.json().await.map(Some).map_err(|e| Transient(e.without_url().to_string()))
    }
}

impl Fetch for ApiFetch {
    async fn has_song_lyrics(&self) -> bool {
        let key = self.client.server().to_string();
        if let Some(b) = ext_cache().lock().unwrap().get(&key) {
            return *b;
        }
        match self.client.open_subsonic_extensions().await {
            Ok(list) => {
                let has = list.iter().any(|n| n == "songLyrics");
                ext_cache().lock().unwrap().insert(key, has);
                has
            }
            Err(Error::Api { .. }) | Err(Error::Parse(_)) => {
                ext_cache().lock().unwrap().insert(key, false);
                false
            }
            // Unreachable right now: try again next time, and let the legacy call report the outage.
            Err(_) => false,
        }
    }

    async fn structured(&self, song_id: &str) -> Result<Vec<Structured>, Transient> {
        let list: Vec<serde_json::Value> = classify(self.client.lyrics_by_song_id(song_id).await)?;
        Ok(list.iter().map(parse_structured).collect())
    }

    async fn legacy(&self, artist: &str, title: &str) -> Result<Option<String>, Transient> {
        classify(self.client.lyrics_legacy(artist, title).await)
    }

    async fn lrclib_get(&self, q: &Query) -> Result<Option<LrcRecord>, Transient> {
        let Some(v) = self.lrclib("/api/get", q, true).await? else { return Ok(None) };
        Ok(serde_json::from_value::<RawRecord>(v).ok().map(Into::into))
    }

    async fn lrclib_search(&self, q: &Query) -> Result<Vec<LrcRecord>, Transient> {
        let Some(v) = self.lrclib("/api/search", q, false).await? else { return Ok(vec![]) };
        Ok(serde_json::from_value::<Vec<RawRecord>>(v).unwrap_or_default().into_iter().map(Into::into).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn structured_json_parses() {
        let s = parse_structured(&json!({"synced": true, "offset": -100, "line": [{"start": 0, "value": "a"}, {"start": 2500, "value": "b"}]}));
        assert!(s.synced);
        assert_eq!(s.offset_ms, -100);
        assert_eq!(s.lines, vec![(Some(0), "a".to_string()), (Some(2500), "b".to_string())]);
        let p = parse_structured(&json!({"synced": false, "line": [{"value": "x"}]}));
        assert_eq!(p.lines, vec![(None, "x".to_string())]);
    }

    #[test]
    fn lrclib_record_json_parses() {
        let r: LrcRecord = serde_json::from_value::<RawRecord>(
            json!({"id": 1, "trackName": "Mr. Brightside", "duration": 222.0, "instrumental": false, "plainLyrics": "a", "syncedLyrics": null}),
        )
        .unwrap()
        .into();
        assert_eq!(r.track_name, "Mr. Brightside");
        assert_eq!(r.plain.as_deref(), Some("a"));
        assert_eq!(r.synced, None);
    }

    #[test]
    fn classify_separates_none_from_outage() {
        assert_eq!(classify::<Option<String>>(Err(Error::Api { code: 70, message: "x".into() })), Ok(None));
        assert_eq!(classify::<Option<String>>(Err(Error::Http("HTTP 404".into()))), Ok(None));
        assert!(classify::<Option<String>>(Err(Error::Http("HTTP 502".into()))).is_err());
        assert!(classify::<Option<String>>(Err(Error::Http("The server took too long to answer".into()))).is_err());
    }
}
