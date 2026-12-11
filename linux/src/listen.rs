//! One listen = one stats event (docs/stats-design.md 2.4). Pure pieces only: the player owns the clock and calls these.

use crate::api::CLIENT_ID;
use crate::player::Track;
use crate::stats_api::{iso_utc, new_uuid, EventContext, PlayEvent, Snapshot};

/// The running total is written to the outbox about this often while a song plays.
pub const WRITE_EVERY_MS: u64 = 15_000;
/// A listen counts as a play at 30 s, or when a shorter song has played through (the server decides; the app only
/// uses this for the "not synced yet" overlay).
pub const COUNTED_MS: u64 = 30_000;

/// What the player keeps while a song is playing.
#[derive(Debug, Clone)]
pub struct ListenState {
    pub ev_id: String,
    pub track_id: String,
    pub ms_played: u64,
    pub last_written_ms: u64,
}

impl ListenState {
    pub fn new(ev_id: String, track_id: String) -> ListenState {
        ListenState { ev_id, track_id, ms_played: 0, last_written_ms: 0 }
    }

    /// Adds playing time; true when the total should be written to the outbox now.
    pub fn advance(&mut self, delta_ms: u64) -> bool {
        self.ms_played += delta_ms;
        if self.ms_played >= self.last_written_ms + WRITE_EVERY_MS {
            self.last_written_ms = self.ms_played;
            true
        } else {
            false
        }
    }
}

/// `ms_played` of a finished listen counts as a play.
pub fn is_counted(ms_played: u64, duration_ms: Option<u64>) -> bool {
    let need = match duration_ms {
        Some(d) if d > 0 && d < COUNTED_MS => d,
        _ => COUNTED_MS,
    };
    ms_played >= need
}

/// The event for a song that just started. `utc_offset_secs` is the device's offset at that moment (east positive).
pub fn build_event(track: &Track, started_secs: i64, utc_offset_secs: i64, shuffle: bool, radio: bool) -> PlayEvent {
    let duration_ms = track.duration.filter(|d| *d > 0).map(|d| d as u64 * 1000);
    PlayEvent {
        id: new_uuid(),
        track_id: track.id.clone(),
        started_at: iso_utc(started_secs),
        tz_offset_min: tz_offset_minutes(utc_offset_secs),
        ms_played: 0,
        duration_ms,
        end_reason: None,
        context: radio.then(|| EventContext { kind: "radio".into(), id: None, name: None }),
        shuffle: Some(shuffle),
        // The desktop app has no downloads: a listen is never "offline" in the sense of the spec.
        offline: Some(false),
        client: CLIENT_ID.to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        snapshot: Some(Snapshot {
            title: Some(track.title.clone()).filter(|s| !s.is_empty()),
            artist: Some(track.artist.clone()).filter(|s| !s.is_empty()),
            artists: if track.artist.is_empty() { vec![] } else { vec![track.artist.clone()] },
            album: track.album.clone(),
            album_artist: None,
            album_id: track.album_id.clone(),
            artist_id: track.artist_id.clone(),
            year: track.year,
            genres: vec![],
            duration_ms,
        }),
    }
}

/// Seconds east of UTC to whole minutes (a half-hour zone is 330, Newfoundland -210).
pub fn tz_offset_minutes(utc_offset_secs: i64) -> i32 {
    (utc_offset_secs / 60) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        Track {
            id: "5BVr3AP7".into(),
            title: "Bottom Of Your Boots".into(),
            artist: "Ella Langley".into(),
            album: Some("Dandelion".into()),
            album_id: Some("al-1".into()),
            artist_id: Some("ar-1".into()),
            duration: Some(199),
            year: Some(2026),
            ..Default::default()
        }
    }

    #[test]
    fn event_json_has_the_documented_shape() {
        let ev = build_event(&track(), 1_796_679_972, -5 * 3600, true, false);
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["track_id"], "5BVr3AP7");
        assert_eq!(v["tz_offset_min"], -300);
        assert_eq!(v["ms_played"], 0);
        assert_eq!(v["duration_ms"], 199_000);
        assert_eq!(v["client"], "Stereo Desktop");
        assert_eq!(v["shuffle"], true);
        assert_eq!(v["offline"], false);
        assert!(v.get("end_reason").is_none() && v.get("context").is_none(), "unknown = omitted");
        assert!(v["started_at"].as_str().unwrap().ends_with('Z') && v["started_at"].as_str().unwrap().len() == 20);
        assert_eq!(v["snapshot"]["title"], "Bottom Of Your Boots");
        assert_eq!(v["snapshot"]["artists"][0], "Ella Langley");
        assert_eq!(v["snapshot"]["duration_ms"], 199_000);
        assert!(v["snapshot"].get("genres").is_none());
        assert_eq!(v["id"].as_str().unwrap().len(), 36);
    }

    #[test]
    fn tz_offsets_negative_positive_and_half_hour() {
        assert_eq!(tz_offset_minutes(-5 * 3600), -300);
        assert_eq!(tz_offset_minutes(2 * 3600), 120);
        assert_eq!(tz_offset_minutes(5 * 3600 + 1800), 330); // India
        assert_eq!(tz_offset_minutes(-(3 * 3600 + 1800)), -210); // Newfoundland
        assert_eq!(tz_offset_minutes(0), 0);
        let ev = build_event(&track(), 0, 5 * 3600 + 1800, false, true);
        assert_eq!(serde_json::to_value(&ev).unwrap()["tz_offset_min"], 330);
        let ev = build_event(&track(), 0, -(3 * 3600 + 1800), false, true);
        assert_eq!(serde_json::to_value(&ev).unwrap()["tz_offset_min"], -210);
    }

    #[test]
    fn radio_songs_carry_the_radio_context() {
        let ev = build_event(&track(), 0, 0, false, true);
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["context"]["type"], "radio");
        assert_eq!(v["shuffle"], false);
    }

    #[test]
    fn running_total_is_written_every_15_seconds() {
        let mut l = ListenState::new("e".into(), "t".into());
        let mut writes = 0;
        for _ in 0..70 {
            if l.advance(500) {
                writes += 1;
            }
        }
        assert_eq!(l.ms_played, 35_000);
        assert_eq!(writes, 2);
    }

    #[test]
    fn counted_rule_is_30_seconds_or_the_whole_short_track() {
        assert!(!is_counted(29_999, Some(200_000)));
        assert!(is_counted(30_000, Some(200_000)));
        assert!(is_counted(12_000, Some(12_000)), "a 12 s track played through");
        assert!(!is_counted(11_000, Some(12_000)));
        assert!(!is_counted(20_000, None));
    }
}
