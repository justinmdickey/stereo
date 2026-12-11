//! Streaming quality (shared decision with the Android app, see docs/design.md): Original asks the server for
//! the raw file, the others ask Navidrome to transcode to Opus at that bit rate. Pure functions, unit-tested.

use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamQuality {
    #[default]
    Original,
    High,
    Normal,
    Low,
}

impl StreamQuality {
    pub const ALL: [StreamQuality; 4] = [StreamQuality::Original, StreamQuality::High, StreamQuality::Normal, StreamQuality::Low];

    pub fn kbps(self) -> Option<u32> {
        match self {
            StreamQuality::Original => None,
            StreamQuality::High => Some(192),
            StreamQuality::Normal => Some(128),
            StreamQuality::Low => Some(64),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StreamQuality::Original => "Original",
            StreamQuality::High => "High",
            StreamQuality::Normal => "Normal",
            StreamQuality::Low => "Low",
        }
    }

    /// "Original (no transcoding)", "High (Opus 192 kbps)".
    pub fn description(self) -> String {
        match self.kbps() {
            None => "Original (no transcoding)".into(),
            Some(k) => format!("{} (Opus {k} kbps)", self.label()),
        }
    }
}

const LOSSLESS: [&str; 12] = ["flac", "wav", "wave", "alac", "aiff", "aif", "ape", "wv", "dsf", "dff", "tta", "shn"];

/// Transcode only when it saves bandwidth: lossless sources always, lossy ones only above the target rate.
pub fn will_transcode(suffix: Option<&str>, bit_rate: Option<u32>, q: StreamQuality) -> bool {
    let Some(target) = q.kbps() else { return false };
    let sfx = suffix.unwrap_or("").to_lowercase();
    if LOSSLESS.contains(&sfx.as_str()) {
        return true;
    }
    matches!(bit_rate, Some(b) if b > target)
}

/// `url` (a plain `/rest/stream?id=...` URL) with the quality parameters added: `format=raw` for the original,
/// `format=opus&maxBitRate=N` (plus `timeOffset=S` after a seek) when transcoding. A URL that already names a
/// format is left alone.
pub fn apply(url: &str, transcode: bool, q: StreamQuality, offset_secs: u32) -> String {
    let Ok(mut u) = Url::parse(url) else { return url.to_string() };
    if u.query_pairs().any(|(k, _)| k == "format") {
        return url.to_string();
    }
    {
        let mut p = u.query_pairs_mut();
        match (transcode, q.kbps()) {
            (true, Some(k)) => {
                p.append_pair("format", "opus").append_pair("maxBitRate", &k.to_string());
                if offset_secs > 0 {
                    p.append_pair("timeOffset", &offset_secs.to_string());
                }
            }
            _ => {
                p.append_pair("format", "raw");
            }
        }
    }
    u.to_string()
}

/// The now-playing format line. `original` is the file's own line ("FLAC · 1,012 kbps"); when the server is
/// transcoding it says so honestly: "Opus · 128 kbps (from FLAC)".
pub fn describe(original: Option<String>, transcoding: Option<StreamQuality>, suffix: Option<&str>) -> Option<String> {
    let Some(k) = transcoding.and_then(StreamQuality::kbps) else { return original };
    let from = suffix.map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty());
    Some(match from {
        Some(f) => format!("Opus · {k} kbps (from {f})"),
        None => format!("Opus · {k} kbps"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::collections::HashMap;

    const BASE: &str = "http://nd:4533/rest/stream?u=a&t=b&s=c&v=1.16.1&c=Stereo+Desktop&f=json&id=so-1";

    fn q(url: &str) -> HashMap<String, String> {
        Url::parse(url).unwrap().query_pairs().into_owned().collect()
    }

    #[test]
    fn original_is_raw_and_levels_map_to_opus_rates() {
        assert_eq!(q(&apply(BASE, false, StreamQuality::Original, 0))["format"], "raw");
        for (lvl, rate) in [(StreamQuality::High, "192"), (StreamQuality::Normal, "128"), (StreamQuality::Low, "64")] {
            let m = q(&apply(BASE, true, lvl, 0));
            assert_eq!(m["format"], "opus");
            assert_eq!(m["maxBitRate"], rate);
            assert_eq!(m["id"], "so-1");
            assert!(!m.contains_key("timeOffset"));
        }
    }

    #[test]
    fn seek_offset_only_when_transcoding() {
        assert_eq!(q(&apply(BASE, true, StreamQuality::Normal, 134))["timeOffset"], "134");
        assert!(!q(&apply(BASE, false, StreamQuality::Original, 134)).contains_key("timeOffset"));
    }

    #[test]
    fn small_lossy_files_are_not_reencoded() {
        assert!(will_transcode(Some("flac"), Some(871), StreamQuality::Normal));
        assert!(will_transcode(Some("FLAC"), None, StreamQuality::Low));
        assert!(will_transcode(Some("mp3"), Some(320), StreamQuality::Normal));
        assert!(!will_transcode(Some("mp3"), Some(128), StreamQuality::Normal));
        assert!(!will_transcode(Some("opus"), Some(96), StreamQuality::Normal));
        assert!(!will_transcode(Some("mp3"), None, StreamQuality::Normal));
        assert!(!will_transcode(Some("flac"), Some(900), StreamQuality::Original));
    }

    #[test]
    fn a_url_that_names_a_format_is_left_alone() {
        let u = format!("{BASE}&format=raw");
        assert_eq!(apply(&u, true, StreamQuality::Low, 0), u);
    }

    #[test]
    fn format_line_is_honest() {
        assert_eq!(describe(Some("FLAC · 1,012 kbps".into()), None, Some("flac")).as_deref(), Some("FLAC · 1,012 kbps"));
        assert_eq!(describe(Some("FLAC · 1,012 kbps".into()), Some(StreamQuality::Normal), Some("flac")).as_deref(), Some("Opus · 128 kbps (from FLAC)"));
        assert_eq!(describe(None, Some(StreamQuality::Low), None).as_deref(), Some("Opus · 64 kbps"));
        assert_eq!(describe(None, None, None), None);
    }

    #[test]
    fn config_value_roundtrips_and_defaults_to_original() {
        assert_eq!(StreamQuality::default(), StreamQuality::Original);
        assert_eq!(serde_json::to_string(&StreamQuality::Normal).unwrap(), "\"normal\"");
        assert_eq!(serde_json::from_str::<StreamQuality>("\"low\"").unwrap(), StreamQuality::Low);
    }
}
