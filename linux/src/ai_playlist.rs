//! AI playlists: the request and response of `POST /v1/playlists/draft` and the editable draft.
//! Pure (no GTK, no I/O) so it is unit-tested; the screens are in `ui/aiplaylist.rs`.
//! The custom endpoint's API key lives in the keyring (see `config`) and never appears in a `Debug` print.

use std::fmt;

use serde::Deserialize;
use serde_json::{json, Value};

/// How long the playlist should be. The server clamps to 1..=100 songs / 5..=600 minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    Songs(u32),
    Minutes(u32),
}

impl Length {
    /// The four choices on the prompt screen.
    pub const CHOICES: [Length; 4] = [Length::Songs(25), Length::Songs(50), Length::Minutes(60), Length::Minutes(120)];

    pub fn label(self) -> String {
        match self {
            Length::Songs(n) => format!("{n} songs"),
            Length::Minutes(m) if m % 60 == 0 => format!("{} h", m / 60),
            Length::Minutes(m) => format!("{m} min"),
        }
    }

    fn json(self) -> Value {
        match self {
            Length::Songs(n) => json!({ "songs": n }),
            Length::Minutes(m) => json!({ "minutes": m }),
        }
    }
}

/// A custom OpenAI-compatible endpoint, sent with one request only.
#[derive(Clone, PartialEq)]
pub struct LlmEndpoint {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

impl LlmEndpoint {
    /// Complete = every field filled in.
    pub fn is_complete(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty() && !self.api_key.trim().is_empty()
    }
}

impl fmt::Debug for LlmEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlmEndpoint")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DraftRequest {
    pub prompt: String,
    pub length: Length,
    pub seed_song_id: Option<String>,
    pub exclude_ids: Vec<String>,
    pub llm: Option<LlmEndpoint>,
}

impl DraftRequest {
    /// The JSON body; `subsonic` is the `{u, t, s}` block.
    pub fn body(&self, subsonic: Value) -> Value {
        let mut b = json!({ "length": self.length.json(), "subsonic": subsonic });
        if !self.prompt.trim().is_empty() {
            b["prompt"] = json!(self.prompt.trim());
        }
        if let Some(id) = &self.seed_song_id {
            b["seed"] = json!({ "song_id": id });
        }
        if !self.exclude_ids.is_empty() {
            b["exclude_ids"] = json!(self.exclude_ids);
        }
        if let Some(l) = self.llm.as_ref().filter(|l| l.is_complete()) {
            b["llm"] = json!({ "base_url": l.base_url.trim(), "model": l.model.trim(), "api_key": l.api_key.trim() });
        }
        b
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct DraftSong {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    #[serde(rename = "coverArt")]
    pub cover_art: Option<String>,
    #[serde(rename = "durationSec")]
    pub duration_sec: Option<u32>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Draft {
    pub title: String,
    /// "llm" or "fallback".
    pub source: String,
    pub warning: Option<String>,
    #[serde(rename = "totalSec")]
    pub total_sec: u32,
    pub songs: Vec<DraftSong>,
}

impl Draft {
    /// Remove the song at `i`; false when out of range.
    pub fn remove(&mut self, i: usize) -> bool {
        if i < self.songs.len() {
            self.songs.remove(i);
            true
        } else {
            false
        }
    }

    pub fn move_up(&mut self, i: usize) -> bool {
        if i == 0 || i >= self.songs.len() {
            return false;
        }
        self.songs.swap(i - 1, i);
        true
    }

    pub fn move_down(&mut self, i: usize) -> bool {
        if i + 1 >= self.songs.len() {
            return false;
        }
        self.songs.swap(i, i + 1);
        true
    }

    pub fn ids(&self) -> Vec<String> {
        self.songs.iter().map(|s| s.id.clone()).collect()
    }

    /// Length of what is left after edits (the server's `totalSec` goes stale as songs are removed).
    pub fn duration_sec(&self) -> u32 {
        self.songs.iter().filter_map(|s| s.duration_sec).sum()
    }

    /// "24 songs, 1 h 32 min".
    pub fn summary(&self) -> String {
        let n = self.songs.len();
        let noun = if n == 1 { "song" } else { "songs" };
        let secs = self.duration_sec();
        if secs == 0 {
            return format!("{n} {noun}");
        }
        let (h, m) = (secs / 3600, (secs / 60) % 60);
        if h > 0 {
            format!("{n} {noun}, {h} h {m} min")
        } else {
            format!("{n} {noun}, {} min", m.max(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, secs: u32) -> DraftSong {
        DraftSong { id: id.into(), title: format!("Song {id}"), artist: "Made Up".into(), duration_sec: Some(secs), ..Default::default() }
    }

    fn draft() -> Draft {
        Draft { title: "T".into(), songs: vec![song("a", 200), song("b", 300), song("c", 100)], ..Default::default() }
    }

    #[test]
    fn body_has_prompt_length_seed_exclude_and_subsonic() {
        let req = DraftRequest {
            prompt: "  upbeat indie  ".into(),
            length: Length::Minutes(90),
            seed_song_id: Some("s1".into()),
            exclude_ids: vec!["x".into()],
            llm: None,
        };
        let b = req.body(json!({ "u": "a", "t": "b", "s": "c" }));
        assert_eq!(b["prompt"], "upbeat indie");
        assert_eq!(b["length"], json!({ "minutes": 90 }));
        assert_eq!(b["seed"], json!({ "song_id": "s1" }));
        assert_eq!(b["exclude_ids"], json!(["x"]));
        assert_eq!(b["subsonic"]["u"], "a");
        assert!(b.get("llm").is_none());
    }

    #[test]
    fn minimal_body_omits_optional_fields() {
        let req = DraftRequest { prompt: "".into(), length: Length::Songs(25), seed_song_id: Some("s1".into()), exclude_ids: vec![], llm: None };
        let b = req.body(json!({}));
        assert!(b.get("prompt").is_none() && b.get("exclude_ids").is_none());
        assert_eq!(b["length"], json!({ "songs": 25 }));
    }

    #[test]
    fn llm_block_only_when_complete() {
        let mut l = LlmEndpoint { base_url: "https://llm.example/v1".into(), model: "m".into(), api_key: "".into() };
        let mk = |l: &LlmEndpoint| DraftRequest { prompt: "p".into(), length: Length::Songs(25), seed_song_id: None, exclude_ids: vec![], llm: Some(l.clone()) }.body(json!({}));
        assert!(mk(&l).get("llm").is_none());
        l.api_key = "k-123".into();
        assert_eq!(mk(&l)["llm"], json!({ "base_url": "https://llm.example/v1", "model": "m", "api_key": "k-123" }));
    }

    #[test]
    fn api_key_never_in_debug() {
        let l = LlmEndpoint { base_url: "u".into(), model: "m".into(), api_key: "super-secret-key".into() };
        let req = DraftRequest { prompt: "p".into(), length: Length::Songs(25), seed_song_id: None, exclude_ids: vec![], llm: Some(l.clone()) };
        assert!(!format!("{l:?}").contains("super-secret-key"));
        assert!(!format!("{req:?}").contains("super-secret-key"));
    }

    #[test]
    fn parses_response() {
        let d: Draft = serde_json::from_str(
            r#"{"title":"Road Trip","source":"fallback","warning":"The model failed.","totalSec":5400,
                "songs":[{"id":"s1","title":"One","artist":"X","album":"Y","coverArt":"al-1","durationSec":201,"reason":"bright"},
                         {"id":"s2","title":"Two","artist":"Z"}]}"#,
        )
        .unwrap();
        assert_eq!(d.title, "Road Trip");
        assert_eq!(d.source, "fallback");
        assert_eq!(d.warning.as_deref(), Some("The model failed."));
        assert_eq!(d.songs.len(), 2);
        assert_eq!(d.songs[0].cover_art.as_deref(), Some("al-1"));
        assert_eq!(d.songs[1].reason, None);
    }

    #[test]
    fn remove_and_reorder() {
        let mut d = draft();
        assert!(d.move_down(0));
        assert_eq!(d.ids(), ["b", "a", "c"]);
        assert!(d.move_up(2));
        assert_eq!(d.ids(), ["b", "c", "a"]);
        assert!(!d.move_up(0) && !d.move_down(2) && !d.move_up(9));
        assert!(d.remove(1));
        assert_eq!(d.ids(), ["b", "a"]);
        assert!(!d.remove(5));
    }

    #[test]
    fn summary_follows_edits() {
        let mut d = Draft { songs: (0..24).map(|i| song(&i.to_string(), 230)).collect(), ..Default::default() };
        assert_eq!(d.summary(), "24 songs, 1 h 32 min");
        d.songs.truncate(1);
        assert_eq!(d.summary(), "1 song, 3 min");
        assert_eq!(Draft::default().summary(), "0 songs");
    }

    #[test]
    fn length_labels() {
        let l: Vec<String> = Length::CHOICES.iter().map(|l| l.label()).collect();
        assert_eq!(l, ["25 songs", "50 songs", "1 h", "2 h"]);
    }
}
