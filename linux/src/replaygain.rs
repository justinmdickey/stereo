//! ReplayGain ("steady loudness"): which gain a song plays at. Pure rules, no GStreamer element; the player applies the
//! result to a `volume` element. The shared rules (modes, source priority, preamp, clipping) live in docs/design.md
//! under "ReplayGain (shared)"; keep the two in step.

use serde::{Deserialize, Serialize};

/// Lowest and highest preamp the setting offers, in dB.
pub const PREAMP_MIN: f64 = -6.0;
pub const PREAMP_MAX: f64 = 6.0;
/// Whatever the sources say, the applied gain stays inside this (dB).
const GAIN_MIN: f64 = -60.0;
const GAIN_MAX: f64 = 20.0;

/// The OpenSubsonic `replayGain` object of a song. Gains in dB, peaks linear (1.0 = full scale).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplayGain {
    pub track_gain: Option<f64>,
    pub album_gain: Option<f64>,
    pub track_peak: Option<f64>,
    pub album_peak: Option<f64>,
    /// Added to the track or album gain (Opus output gain).
    pub base_gain: Option<f64>,
    /// Used only when the song has neither a track nor an album gain.
    pub fallback_gain: Option<f64>,
}

/// The same values as read from the tags of the stream itself (GStreamer `REPLAYGAIN_*` tags).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TagGain {
    pub track_gain: Option<f64>,
    pub album_gain: Option<f64>,
    pub track_peak: Option<f64>,
    pub album_peak: Option<f64>,
}

impl TagGain {
    pub fn from_tags(t: &gst::TagListRef) -> TagGain {
        TagGain {
            track_gain: t.get::<gst::tags::TrackGain>().map(|v| v.get()),
            album_gain: t.get::<gst::tags::AlbumGain>().map(|v| v.get()),
            track_peak: t.get::<gst::tags::TrackPeak>().map(|v| v.get()),
            album_peak: t.get::<gst::tags::AlbumPeak>().map(|v| v.get()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.track_gain.is_none() && self.album_gain.is_none()
    }

    /// Tags arrive in pieces (a later tag list may carry only the peak): keep what was already seen.
    pub fn merge(self, newer: TagGain) -> TagGain {
        TagGain {
            track_gain: newer.track_gain.or(self.track_gain),
            album_gain: newer.album_gain.or(self.album_gain),
            track_peak: newer.track_peak.or(self.track_peak),
            album_peak: newer.album_peak.or(self.album_peak),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Off,
    Track,
    Album,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Off, Mode::Track, Mode::Album];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Off => "Off",
            Mode::Track => "Track",
            Mode::Album => "Album",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    /// -6..=+6 dB, added to a song's tagged gain.
    pub preamp_db: f64,
    /// Lower the gain of a song just enough that its peak does not pass full scale.
    pub prevent_clipping: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { mode: Mode::Off, preamp_db: 0.0, prevent_clipping: true }
    }
}

impl Settings {
    pub fn clamped(mut self) -> Settings {
        self.preamp_db = if self.preamp_db.is_finite() { self.preamp_db.clamp(PREAMP_MIN, PREAMP_MAX) } else { 0.0 };
        self
    }
}

/// Where the applied gain came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// ReplayGain off, or nothing known: unity.
    None,
    /// The server's `replayGain` object.
    Server,
    /// Tags read from the stream.
    Stream,
    /// The server's `fallbackGain`.
    Fallback,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Applied {
    pub db: f64,
    pub origin: Origin,
}

impl Applied {
    pub const UNITY: Applied = Applied { db: 0.0, origin: Origin::None };

    /// The linear factor for GStreamer's `volume` element (which accepts 0..=10).
    pub fn linear(&self) -> f64 {
        db_to_linear(self.db).clamp(0.0, 10.0)
    }
}

pub fn db_to_linear(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

fn good(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite())
}

fn good_peak(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite() && *x > 0.0)
}

/// `(gain, peak)` for the mode: album mode prefers the album values, track mode the track values; either falls back to
/// the other kind when its own gain is missing.
fn pick(use_album: bool, tg: Option<f64>, ag: Option<f64>, tp: Option<f64>, ap: Option<f64>) -> Option<(f64, Option<f64>)> {
    let (tg, ag, tp, ap) = (good(tg), good(ag), good_peak(tp), good_peak(ap));
    let track = tg.map(|g| (g, tp));
    let album = ag.map(|g| (g, ap));
    if use_album {
        album.or(track)
    } else {
        track.or(album)
    }
}

/// The gain a song plays at.
///
/// `album_in_order`: the song plays as part of its own album, in album order (what Album mode needs to use the album
/// gain; otherwise the track gain is used).
pub fn compute(settings: Settings, album_in_order: bool, server: Option<&ReplayGain>, tags: Option<&TagGain>) -> Applied {
    let st = settings.clamped();
    if st.mode == Mode::Off {
        return Applied::UNITY;
    }
    let use_album = st.mode == Mode::Album && album_in_order;
    let (found, origin) = if let Some(s) = server.and_then(|s| pick(use_album, s.track_gain, s.album_gain, s.track_peak, s.album_peak).map(|(g, p)| ((g + good(s.base_gain).unwrap_or(0.0), p), Origin::Server))) {
        (Some(s.0), s.1)
    } else if let Some(t) = tags.and_then(|t| pick(use_album, t.track_gain, t.album_gain, t.track_peak, t.album_peak)) {
        (Some(t), Origin::Stream)
    } else {
        (None, Origin::None)
    };
    match found {
        Some((gain, peak)) => {
            let mut db = gain + st.preamp_db;
            if st.prevent_clipping {
                if let Some(p) = peak {
                    // the loudest sample must stay at or under full scale
                    db = db.min(-20.0 * p.log10());
                }
            }
            Applied { db: db.clamp(GAIN_MIN, GAIN_MAX), origin }
        }
        // Untagged: the server's fallback gain as it is (no preamp, no peak to protect), otherwise unity.
        None => match good(server.and_then(|s| s.fallback_gain)) {
            Some(f) => Applied { db: f.clamp(GAIN_MIN, GAIN_MAX), origin: Origin::Fallback },
            None => Applied::UNITY,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> ReplayGain {
        ReplayGain { track_gain: Some(-6.5), album_gain: Some(-7.2), track_peak: Some(0.98), album_peak: Some(1.0), ..Default::default() }
    }
    fn st(mode: Mode, preamp: f64, clip: bool) -> Settings {
        Settings { mode, preamp_db: preamp, prevent_clipping: clip }
    }
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn defaults_are_off_zero_clipping_on() {
        let d = Settings::default();
        assert_eq!((d.mode, d.preamp_db, d.prevent_clipping), (Mode::Off, 0.0, true));
    }

    #[test]
    fn off_is_unity_whatever_the_song_says() {
        assert_eq!(compute(st(Mode::Off, 3.0, true), true, Some(&full()), None), Applied::UNITY);
    }

    #[test]
    fn track_mode_uses_track_gain_and_album_mode_album_gain_only_in_order() {
        let g = full();
        assert!(close(compute(st(Mode::Track, 0.0, true), true, Some(&g), None).db, -6.5));
        assert!(close(compute(st(Mode::Album, 0.0, true), true, Some(&g), None).db, -7.2));
        // album mode, but shuffled or from a mixed list: track gain
        assert!(close(compute(st(Mode::Album, 0.0, true), false, Some(&g), None).db, -6.5));
    }

    #[test]
    fn a_missing_kind_falls_back_to_the_other() {
        let only_album = ReplayGain { album_gain: Some(-8.0), ..Default::default() };
        assert!(close(compute(st(Mode::Track, 0.0, true), false, Some(&only_album), None).db, -8.0));
        let only_track = ReplayGain { track_gain: Some(-4.0), ..Default::default() };
        assert!(close(compute(st(Mode::Album, 0.0, true), true, Some(&only_track), None).db, -4.0));
    }

    #[test]
    fn preamp_is_added_and_clamped_to_six_db() {
        let g = ReplayGain { track_gain: Some(-10.0), ..Default::default() };
        assert!(close(compute(st(Mode::Track, 4.0, true), false, Some(&g), None).db, -6.0));
        assert!(close(compute(st(Mode::Track, 99.0, true), false, Some(&g), None).db, -4.0));
        assert!(close(compute(st(Mode::Track, -99.0, true), false, Some(&g), None).db, -16.0));
    }

    #[test]
    fn base_gain_is_added_to_the_server_gain() {
        let g = ReplayGain { track_gain: Some(-3.0), base_gain: Some(-2.0), ..Default::default() };
        assert!(close(compute(st(Mode::Track, 0.0, true), false, Some(&g), None).db, -5.0));
    }

    #[test]
    fn clipping_prevention_caps_the_gain_at_the_peak() {
        // +3 dB on a song peaking at 0.9 would reach 1.27: capped at -20*log10(0.9) = +0.915 dB
        let g = ReplayGain { track_gain: Some(3.0), track_peak: Some(0.9), ..Default::default() };
        let on = compute(st(Mode::Track, 0.0, true), false, Some(&g), None);
        assert!(close(on.db, -20.0 * 0.9f64.log10()));
        assert!(on.linear() * 0.9 <= 1.0 + 1e-9);
        // off: the full +3 dB
        assert!(close(compute(st(Mode::Track, 0.0, false), false, Some(&g), None).db, 3.0));
        // a gain that already leaves headroom is untouched
        assert!(close(compute(st(Mode::Track, 0.0, true), true, Some(&full()), None).db, -6.5));
        // a hot peak (1.2) limits even a cut-free gain of 0 dB... and the preamp counts toward it
        let hot = ReplayGain { track_gain: Some(-1.0), track_peak: Some(1.2), ..Default::default() };
        assert!(close(compute(st(Mode::Track, 6.0, true), false, Some(&hot), None).db, -20.0 * 1.2f64.log10()));
    }

    #[test]
    fn server_beats_stream_tags_beats_fallback_beats_unity() {
        let tags = TagGain { track_gain: Some(-9.0), track_peak: Some(0.5), ..Default::default() };
        let s = st(Mode::Track, 0.0, true);
        let server = ReplayGain { track_gain: Some(-6.5), ..Default::default() };
        let a = compute(s, false, Some(&server), Some(&tags));
        assert_eq!((a.origin, a.db), (Origin::Server, -6.5));
        // no server gain: the stream's tags, even when the server sent a fallbackGain
        let fb = ReplayGain { fallback_gain: Some(-4.0), ..Default::default() };
        let a = compute(s, false, Some(&fb), Some(&tags));
        assert_eq!((a.origin, a.db), (Origin::Stream, -9.0));
        // neither: fallbackGain as it is (no preamp)
        let a = compute(st(Mode::Track, 5.0, true), false, Some(&fb), None);
        assert_eq!((a.origin, a.db), (Origin::Fallback, -4.0));
        // nothing at all
        assert_eq!(compute(s, false, None, None), Applied::UNITY);
        assert_eq!(compute(s, false, Some(&ReplayGain::default()), Some(&TagGain::default())), Applied::UNITY);
    }

    #[test]
    fn linear_factor_and_junk_values() {
        assert!(close(Applied { db: -6.0, origin: Origin::Server }.linear(), 10f64.powf(-0.3)));
        assert!(Applied { db: 20.0, origin: Origin::Server }.linear() <= 10.0);
        let junk = ReplayGain { track_gain: Some(f64::NAN), track_peak: Some(-1.0), fallback_gain: Some(f64::INFINITY), ..Default::default() };
        assert_eq!(compute(Settings { mode: Mode::Track, ..Default::default() }, false, Some(&junk), None), Applied::UNITY);
        // a nonsense peak does not block the gain
        let bad_peak = ReplayGain { track_gain: Some(-2.0), track_peak: Some(0.0), ..Default::default() };
        assert!(close(compute(Settings { mode: Mode::Track, ..Default::default() }, false, Some(&bad_peak), None).db, -2.0));
    }

    #[test]
    fn reads_gstreamer_tags() {
        gst::init().unwrap();
        let mut l = gst::TagList::new();
        {
            let t = l.get_mut().unwrap();
            t.add::<gst::tags::TrackGain>(&-5.5, gst::TagMergeMode::Replace);
            t.add::<gst::tags::TrackPeak>(&0.97, gst::TagMergeMode::Replace);
            t.add::<gst::tags::AlbumGain>(&-6.0, gst::TagMergeMode::Replace);
        }
        let tg = TagGain::from_tags(&l);
        assert_eq!((tg.track_gain, tg.track_peak, tg.album_gain, tg.album_peak), (Some(-5.5), Some(0.97), Some(-6.0), None));
        assert!(!tg.is_empty() && TagGain::default().is_empty());
        let merged = tg.merge(TagGain { album_peak: Some(1.0), ..Default::default() });
        assert_eq!((merged.track_gain, merged.album_peak), (Some(-5.5), Some(1.0)));
        assert!(close(compute(Settings { mode: Mode::Track, ..Default::default() }, false, None, Some(&tg)).db, -5.5));
    }

    #[test]
    fn opensubsonic_json_parses() {
        let g: ReplayGain = serde_json::from_str(r#"{"trackGain":-6.5,"albumGain":-7.2,"trackPeak":0.98,"albumPeak":1,"baseGain":0,"fallbackGain":-4}"#).unwrap();
        assert_eq!((g.track_gain, g.album_peak, g.fallback_gain), (Some(-6.5), Some(1.0), Some(-4.0)));
    }
}
