//! Playback engine: queue, GStreamer `playbin3` (gapless via `about-to-finish`), scrobbling,
//! queue persistence. Single-threaded: lives on the GLib main context. The only code that runs
//! on a GStreamer thread is the `about-to-finish` closure, which just swaps in a URI that the
//! main thread prepared in advance.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gst::prelude::*;
use gtk::glib;
use serde::{Deserialize, Serialize};
use rand::seq::SliceRandom;

use crate::api::{Client, Song};
use crate::buffer::{self, Buffer};
use crate::config::{self, SavedEntry, SavedQueue};
use crate::listen::{self, ListenState};
use crate::quality::{self, StreamQuality};
use crate::radio_api::RadioApi;
use crate::replaygain::{self, ReplayGain, TagGain};
use crate::rt;
use crate::sync;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub artist_id: Option<String>,
    pub cover_art: Option<String>,
    pub duration: Option<u32>,
    pub starred: bool,
    /// Container/codec as the server reports it ("flac", "mp3") and its bit rate in kbit/s.
    pub suffix: Option<String>,
    pub bit_rate: Option<u32>,
    /// Sampling rate in Hz.
    pub sampling_rate: Option<u32>,
    pub year: Option<u32>,
    pub play_count: u32,
    /// Radio DJ segment: path of its audio on the radio backend. DJ tracks are never scrobbled.
    pub dj_audio: Option<String>,
    /// Mix pages only: why the song is in the mix ("never played"); shown after the artist, never saved.
    pub why: Option<String>,
    /// ReplayGain values the server sent for this song.
    pub replay_gain: Option<ReplayGain>,
}

impl Track {
    pub fn from_song(s: &Song) -> Track {
        Track {
            id: s.id.clone(),
            title: s.title.clone().unwrap_or_else(|| "Unknown title".into()),
            artist: s.artist.clone().unwrap_or_default(),
            album: s.album.clone(),
            album_id: s.album_id.clone(),
            artist_id: s.artist_id.clone(),
            // Navidrome accepts the song id for cover art when `coverArt` is missing.
            cover_art: s.cover_art.clone().filter(|c| !c.is_empty()).or_else(|| Some(s.id.clone())),
            duration: s.duration,
            starred: s.starred.is_some(),
            suffix: s.suffix.clone().filter(|x| !x.is_empty()),
            bit_rate: s.bit_rate.filter(|b| *b > 0),
            sampling_rate: s.sampling_rate.filter(|r| *r > 0),
            year: s.year.filter(|y| *y > 0),
            play_count: s.play_count.unwrap_or(0),
            dj_audio: None,
            why: None,
            replay_gain: s.replay_gain,
        }
    }

    pub fn is_dj(&self) -> bool {
        self.dj_audio.is_some() || self.id.starts_with("dj:")
    }

    fn to_saved(&self) -> SavedEntry {
        SavedEntry {
            id: self.id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_id: self.album_id.clone(),
            artist_id: self.artist_id.clone(),
            cover_art: self.cover_art.clone(),
            duration: self.duration,
            starred: self.starred,
            suffix: self.suffix.clone(),
            bit_rate: self.bit_rate,
            sampling_rate: self.sampling_rate,
            year: self.year,
            replay_gain: self.replay_gain,
        }
    }

    fn from_saved(e: &SavedEntry) -> Track {
        Track {
            id: e.id.clone(),
            title: e.title.clone(),
            artist: e.artist.clone(),
            album: e.album.clone(),
            album_id: e.album_id.clone(),
            artist_id: e.artist_id.clone(),
            cover_art: e.cover_art.clone(),
            duration: e.duration,
            starred: e.starred,
            suffix: e.suffix.clone(),
            bit_rate: e.bit_rate,
            sampling_rate: e.sampling_rate,
            year: e.year,
            play_count: 0,
            dj_audio: None,
            why: None,
            replay_gain: e.replay_gain,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Off,
    All,
    One,
}

impl Repeat {
    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
    fn to_u8(self) -> u8 {
        match self {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        }
    }
    fn from_u8(n: u8) -> Repeat {
        match n {
            1 => Repeat::All,
            2 => Repeat::One,
            _ => Repeat::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Current track changed (or the queue was replaced).
    Track,
    /// Upcoming tracks changed.
    Queue,
    State,
    Position,
    Modes,
    Volume,
    Starred,
    /// The sleep timer's "end of song" fired: playback paused.
    Sleep,
    Error,
}

/// Where the queue was started from: the "PLAYING FROM ..." header on Now Playing (mirrors Android's `PlaySource`).
/// `Other` (library lists, a mixed selection, old saved queues) shows the current song's album, like Android's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    #[default]
    Other,
    Album { id: String, name: String },
    Artist { id: String, name: String },
    Playlist { id: String, name: String },
    /// A generated mix (Rediscover, Daily Mix 1, ...).
    Mix { id: String, name: String },
    /// A live radio station; its queue is not saved or restored.
    Radio { name: String },
    Search,
}

/// Where tapping the "PLAYING FROM" name goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromTarget {
    Album(String),
    Artist(String),
    Playlist(String),
    Mix(String),
}

/// The header text: `(label, name, target)`. Wording is Android's (`NowPlayingScreen`): "Playing from album" etc.,
/// upper-cased, with the name below (empty for search).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayingFrom {
    pub label: String,
    pub name: String,
    pub target: Option<FromTarget>,
}

impl Source {
    pub fn is_radio(&self) -> bool {
        matches!(self, Source::Radio { .. })
    }

    /// `current` supplies the album for `Other`.
    pub fn playing_from(&self, current: Option<&Track>) -> PlayingFrom {
        let pf = |label: &str, name: &str, target: Option<FromTarget>| PlayingFrom { label: label.into(), name: name.into(), target };
        match self {
            Source::Playlist { id, name } => pf("PLAYING FROM PLAYLIST", name, Some(FromTarget::Playlist(id.clone()))),
            Source::Mix { id, name } => pf("PLAYING FROM MIX", name, Some(FromTarget::Mix(id.clone()))),
            Source::Radio { name } => pf("PLAYING FROM RADIO", name, None),
            Source::Artist { id, name } => pf("PLAYING FROM ARTIST", name, Some(FromTarget::Artist(id.clone()))),
            Source::Search => pf("PLAYING FROM SEARCH", "", None),
            Source::Album { id, name } => pf("PLAYING FROM ALBUM", name, Some(FromTarget::Album(id.clone()))),
            Source::Other => match current {
                Some(t) if t.album.as_deref().is_some_and(|a| !a.is_empty()) => {
                    pf("PLAYING FROM ALBUM", t.album.as_deref().unwrap_or(""), t.album_id.clone().map(FromTarget::Album))
                }
                _ => pf("NOW PLAYING", "", None),
            },
        }
    }
}

/// What `enqueue` / `play_next` did, so the caller can say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enqueued {
    Queued,
    /// The queue was empty, so playback started.
    Started,
    /// A radio queue is the DJ's order and refuses additions.
    Radio,
}

/// Toast text for an enqueue (shared wording with Android's `QueueOps.message`).
pub fn enqueue_message(r: Enqueued, count: usize, next: bool) -> String {
    match r {
        Enqueued::Radio => "Can't queue onto the radio".into(),
        Enqueued::Started if count == 1 => "Playing".into(),
        Enqueued::Started => format!("Playing {count} songs"),
        Enqueued::Queued => match (next, count) {
            (true, 1) => "Playing next".into(),
            (true, n) => format!("{n} songs play next"),
            (false, 1) => "Added to queue".into(),
            (false, n) => format!("Added {n} songs to queue"),
        },
    }
}

// ---------------------------------------------------------------- pure helpers (unit-tested)

/// Index that plays after `idx`, or `None` at the end with repeat off.
pub fn next_index(len: usize, idx: usize, repeat: Repeat) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match repeat {
        Repeat::One => Some(idx),
        Repeat::All => Some((idx + 1) % len),
        Repeat::Off => (idx + 1 < len).then_some(idx + 1),
    }
}

/// Index a "previous" press goes to (never wraps unless repeat-all).
pub fn prev_index(len: usize, idx: usize, repeat: Repeat) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if idx > 0 {
        Some(idx - 1)
    } else if repeat == Repeat::All {
        Some(len - 1)
    } else {
        None
    }
}

/// What a "previous" press does: restart the current song, or go to the song at this index.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum PrevAction {
    Restart,
    Goto(usize),
}

/// Past this many ms into a song, "previous" restarts it instead of going back.
pub const PREV_RESTART_MS: u64 = 3000;

pub fn prev_action(position_ms: u64, len: usize, idx: Option<usize>, repeat: Repeat) -> PrevAction {
    if position_ms > PREV_RESTART_MS {
        return PrevAction::Restart;
    }
    match idx.and_then(|i| prev_index(len, i, repeat)) {
        Some(p) => PrevAction::Goto(p),
        None => PrevAction::Restart,
    }
}

/// Where the entry at `idx` ends up after the entry at `from` is moved to `to`.
pub fn restored_position(len: usize, idx: usize) -> usize {
    idx.min(len)
}

/// Where the current index lands after a song is put back at `at` (a song at or before the current one pushes it down).
pub fn index_after_insert(current: Option<usize>, at: usize) -> Option<usize> {
    current.map(|i| if at <= i { i + 1 } else { i })
}

pub fn shifted_index(idx: usize, from: usize, to: usize) -> usize {
    if idx == from {
        to
    } else if from < idx && idx <= to {
        idx - 1
    } else if to <= idx && idx < from {
        idx + 1
    } else {
        idx
    }
}

/// Decides when a track counts as played: once past `threshold` of its length, or when it ends
/// without having got there. One scrobble per play.
pub struct ScrobbleTracker {
    threshold: f64,
    current: Option<String>,
    fired: bool,
}

impl ScrobbleTracker {
    pub fn new() -> Self {
        ScrobbleTracker { threshold: 0.5, current: None, fired: false }
    }

    pub fn on_progress(&mut self, id: &str, pos_ms: u64, dur_ms: u64) -> Option<String> {
        if self.current.as_deref() != Some(id) {
            self.current = Some(id.to_string());
            self.fired = false;
        }
        if self.fired || dur_ms == 0 || (pos_ms as f64) < dur_ms as f64 * self.threshold {
            return None;
        }
        self.fired = true;
        Some(id.to_string())
    }

    pub fn on_ended(&mut self, id: &str) -> Option<String> {
        if self.current.as_deref() != Some(id) {
            self.current = Some(id.to_string());
            self.fired = false;
        }
        if self.fired {
            return None;
        }
        self.fired = true;
        Some(id.to_string())
    }

    pub fn reset(&mut self) {
        self.current = None;
        self.fired = false;
    }
}

impl Default for ScrobbleTracker {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------- player

struct State {
    client: Option<Client>,
    radio: Option<RadioApi>,
    queue: Vec<Track>,
    /// Unshuffled order, so turning shuffle off restores it.
    original: Vec<Track>,
    index: Option<usize>,
    shuffle: bool,
    repeat: Repeat,
    /// What the user wants (play vs pause); the pipeline follows.
    playing: bool,
    /// A URI is loaded in the pipeline.
    loaded: bool,
    position_ms: u64,
    duration_ms: u64,
    pending_seek: Option<u64>,
    buffering: bool,
    tracker: ScrobbleTracker,
    source: Source,
    last_error: Option<String>,
    /// Title of the song that failed, for the toast.
    last_error_title: Option<String>,
    err_streak: u32,
    ticks: u32,
    volume: f64,
    /// Streaming quality; applies to every stream opened from now on.
    quality: StreamQuality,
    /// "Buffer ahead": songs fetched in advance (0 = Off), and whether a metered connection may be used.
    buffer_ahead: u32,
    buffer_mobile: bool,
    /// The current song plays from its buffered file, not a stream.
    cached: bool,
    /// The current stream is a server-side transcode (no length, no byte ranges): seeking reloads it with `timeOffset`.
    transcoded: bool,
    /// Where the current transcoded stream starts (ms into the song); the pipeline position is relative to it.
    offset_ms: u64,
    /// A seek in a transcoded stream waiting for its short debounce before the stream is reloaded.
    pending_reload: Option<u64>,
    /// This device has played or changed something: only then does it write the queue to the server (a restored
    /// queue must not overwrite another device's newer one before the resume check has run).
    user_active: bool,
    sync_dirty: bool,
    /// Sleep timer "end of song": pause when the current song ends.
    stop_after_song: bool,
    last_pushed: String,
    /// The listen in progress (one stats event per listen, see `listen.rs`) and the time of the last tick.
    listen: Option<ListenState>,
    last_tick: Option<std::time::Instant>,
    /// Why the current listen ends if a new song starts: next/prev set "skipped", anything else is "replaced".
    end_hint: Option<&'static str>,
    /// ReplayGain settings, and the gain tags read from the stream that is playing (used when the server sent none).
    rg: replaygain::Settings,
    stream_tags: Option<TagGain>,
}

type TransitionCb = Box<dyn Fn(Option<(String, f64)>)>;

pub struct Player {
    playbin: gst::Element,
    s: RefCell<State>,
    #[allow(clippy::type_complexity)]
    listeners: RefCell<Vec<Rc<dyn Fn(Event) -> bool>>>,
    on_transition: RefCell<Option<TransitionCb>>,
    next_uri: Arc<Mutex<Option<String>>>,
    gapless_pending: Arc<AtomicBool>,
    bus_guard: RefCell<Option<gst::bus::BusWatchGuard>>,
    weak: RefCell<Weak<Player>>,
    reload_timer: RefCell<Option<glib::SourceId>>,
    sync_timer: RefCell<Option<glib::SourceId>>,
    /// The ReplayGain `volume` element in the playbin's audio filter slot (None if the plugin is missing).
    vol: Option<gst::Element>,
    /// Linear gain of the song the pipeline glides into (gapless); the filter picks it up at the stream change.
    gain_next: Arc<Mutex<Option<f64>>>,
    gain_log: bool,
    /// The background fetcher of "Buffer ahead"; made when the setting is first applied.
    buffer: RefCell<Option<Buffer>>,
}

impl Player {
    pub fn new() -> Rc<Player> {
        let playbin = gst::ElementFactory::make("playbin3")
            .build()
            .or_else(|_| gst::ElementFactory::make("playbin").build())
            .expect("GStreamer playbin is required (install gst-plugins-base)");
        // Test hook: STEREO_AUDIO_SINK=fakesink plays "silently" (used for headless CI on a real desktop box).
        if std::env::var("STEREO_AUDIO_SINK").as_deref() == Ok("fakesink") {
            if let Ok(sink) = gst::ElementFactory::make("fakesink").property("sync", true).build() {
                playbin.set_property("audio-sink", &sink);
            }
        }
        let next_uri: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let gapless_pending = Arc::new(AtomicBool::new(false));
        let gain_next: Arc<Mutex<Option<f64>>> = Arc::new(Mutex::new(None));
        // ReplayGain: a `volume` element ahead of the sink (the user's volume stays on the playbin). Gapless playback
        // glides from one song into the next inside the pipeline, so the new song's gain is applied by a probe when its
        // stream starts at the filter, on the streaming thread, not later from the main loop.
        let vol = gst::ElementFactory::make("volume").name("replaygain").build().ok();
        if let Some(v) = &vol {
            playbin.set_property("audio-filter", v);
            if let Some(pad) = v.static_pad("sink") {
                let (weak, gapless, next) = (v.downgrade(), gapless_pending.clone(), gain_next.clone());
                pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
                    if let Some(gst::PadProbeData::Event(ev)) = &info.data {
                        if ev.type_() == gst::EventType::StreamStart && gapless.load(Ordering::SeqCst) {
                            if let (Some(v), Some(g)) = (weak.upgrade(), next.lock().ok().and_then(|g| *g)) {
                                v.set_property("volume", g);
                            }
                        }
                    }
                    gst::PadProbeReturn::Ok
                });
            }
        }
        {
            let next_uri = next_uri.clone();
            let gapless = gapless_pending.clone();
            // Runs on a streaming thread: only swap in the URI the main thread prepared.
            playbin.connect("about-to-finish", false, move |args| {
                if let Some(uri) = next_uri.lock().ok().and_then(|mut g| g.take()) {
                    if let Ok(pb) = args[0].get::<gst::Element>() {
                        pb.set_property("uri", &uri);
                        gapless.store(true, Ordering::SeqCst);
                    }
                }
                None
            });
        }
        let p = Rc::new(Player {
            playbin,
            s: RefCell::new(State {
                client: None,
                radio: None,
                queue: vec![],
                original: vec![],
                index: None,
                shuffle: false,
                repeat: Repeat::Off,
                playing: false,
                loaded: false,
                position_ms: 0,
                duration_ms: 0,
                pending_seek: None,
                buffering: false,
                tracker: ScrobbleTracker::new(),
                source: Source::default(),
                last_error: None,
                last_error_title: None,
                err_streak: 0,
                ticks: 0,
                volume: 1.0,
                quality: StreamQuality::Original,
                buffer_ahead: 0,
                buffer_mobile: false,
                cached: false,
                transcoded: false,
                offset_ms: 0,
                pending_reload: None,
                user_active: false,
                sync_dirty: false,
                stop_after_song: false,
                last_pushed: String::new(),
                listen: None,
                last_tick: None,
                end_hint: None,
                rg: replaygain::Settings::default(),
                stream_tags: None,
            }),
            vol,
            gain_next,
            gain_log: std::env::var("STEREO_LOG_GAIN").is_ok(),
            buffer: RefCell::new(None),
            listeners: RefCell::new(vec![]),
            on_transition: RefCell::new(None),
            next_uri,
            gapless_pending,
            bus_guard: RefCell::new(None),
            weak: RefCell::new(Weak::new()),
            reload_timer: RefCell::new(None),
            sync_timer: RefCell::new(None),
        });
        *p.weak.borrow_mut() = Rc::downgrade(&p);
        p.install_bus_watch();
        let weak = Rc::downgrade(&p);
        glib::timeout_add_local(Duration::from_millis(500), move || {
            match weak.upgrade() {
                Some(p) => {
                    p.tick();
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            }
        });
        p
    }

    // ------------------------------------------------------------ wiring

    /// Permanent listener.
    pub fn connect(&self, f: impl Fn(Event) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(move |e| {
            f(e);
            true
        }));
    }

    /// Listener tied to a widget's lifetime: dropped once the widget is gone.
    pub fn connect_weak<W: glib::object::ObjectType>(&self, widget: &W, f: impl Fn(&W, Event) + 'static) {
        let weak = widget.downgrade();
        self.listeners.borrow_mut().push(Rc::new(move |e| match weak.upgrade() {
            Some(w) => {
                f(&w, e);
                true
            }
            None => false,
        }));
    }

    fn emit(&self, e: Event) {
        let ls: Vec<_> = self.listeners.borrow().clone();
        let mut dead = Vec::new();
        for l in &ls {
            if !l(e) {
                dead.push(l.clone());
            }
        }
        if !dead.is_empty() {
            self.listeners.borrow_mut().retain(|l| !dead.iter().any(|d| Rc::ptr_eq(d, l)));
        }
    }

    /// Called with `(previous track id, fraction played)` whenever the current track changes.
    pub fn set_transition_hook(&self, f: impl Fn(Option<(String, f64)>) + 'static) {
        *self.on_transition.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_client(&self, client: Option<Client>) {
        self.s.borrow_mut().client = client;
        self.refresh_buffer();
    }

    pub fn set_radio_api(&self, api: Option<RadioApi>) {
        self.s.borrow_mut().radio = api;
    }

    fn install_bus_watch(self: &Rc<Self>) {
        let bus = self.playbin.bus().expect("pipeline has a bus");
        let weak = Rc::downgrade(self);
        let guard = bus
            .add_watch_local(move |_, msg| {
                if let Some(p) = weak.upgrade() {
                    p.on_bus_message(msg);
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            })
            .expect("bus watch");
        *self.bus_guard.borrow_mut() = Some(guard);
    }

    fn on_bus_message(&self, msg: &gst::Message) {
        use gst::MessageView as M;
        match msg.view() {
            M::StreamStart(_) => {
                self.s.borrow_mut().err_streak = 0;
                if self.gapless_pending.swap(false, Ordering::SeqCst) {
                    self.advance_gapless();
                }
            }
            M::Tag(t) => {
                // The stream's own ReplayGain tags (used only when the server sent no gain for the song).
                let tg = TagGain::from_tags(t.tags().as_ref());
                if (tg.track_gain.is_some() || tg.album_gain.is_some() || tg.track_peak.is_some() || tg.album_peak.is_some())
                    && !self.gapless_pending.load(Ordering::SeqCst)
                {
                    let changed = {
                        let mut s = self.s.borrow_mut();
                        let merged = s.stream_tags.unwrap_or_default().merge(tg);
                        let changed = s.stream_tags != Some(merged);
                        s.stream_tags = Some(merged);
                        changed
                    };
                    if changed {
                        self.apply_gain();
                    }
                }
            }
            M::Eos(_) => self.on_eos(),
            M::Error(err) => {
                let text = err.error().to_string();
                self.on_error(text);
            }
            M::AsyncDone(_) => {
                let seek = self.s.borrow_mut().pending_seek.take();
                if let Some(ms) = seek {
                    let _ = self.playbin.seek_simple(
                        gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                        gst::ClockTime::from_mseconds(ms),
                    );
                }
            }
            M::Buffering(b) => {
                let (loaded, playing) = {
                    let mut s = self.s.borrow_mut();
                    s.buffering = b.percent() < 100;
                    (s.loaded, s.playing)
                };
                if loaded {
                    // Hold the pipeline while the buffer refills; resume only if the user wants playback.
                    let _ = self.playbin.set_state(if b.percent() < 100 {
                        gst::State::Paused
                    } else if playing {
                        gst::State::Playing
                    } else {
                        gst::State::Paused
                    });
                }
            }
            M::DurationChanged(_) => {
                // A transcoded stream has no real length; the song's own duration is used instead.
                if let Some(d) = self.playbin.query_duration::<gst::ClockTime>() {
                    let mut s = self.s.borrow_mut();
                    if !s.transcoded {
                        s.duration_ms = d.mseconds();
                    }
                }
            }
            _ => {}
        }
    }

    fn on_error(&self, text: String) {
        self.listen_end("error");
        let skip = {
            let mut s = self.s.borrow_mut();
            s.last_error = Some(text);
            s.last_error_title = s.index.and_then(|i| s.queue.get(i)).map(|t| format!("“{}”", t.title));
            s.err_streak += 1;
            s.err_streak <= 2
        };
        // A bad file in the middle of an album: move on, but give up after a couple in a row.
        let next = {
            let s = self.s.borrow();
            s.index.and_then(|i| next_index(s.queue.len(), i, if s.repeat == Repeat::One { Repeat::Off } else { s.repeat }))
        };
        self.emit(Event::Error);
        match (skip, next) {
            (true, Some(n)) => self.set_current(n, true, None, false),
            _ => {
                let _ = self.playbin.set_state(gst::State::Ready);
                let mut s = self.s.borrow_mut();
                s.playing = false;
                s.loaded = false;
                drop(s);
                self.emit(Event::State);
            }
        }
    }

    fn on_eos(&self) {
        let (next, prev_id) = {
            let s = self.s.borrow();
            let next = s.index.and_then(|i| next_index(s.queue.len(), i, s.repeat));
            (next, s.index.and_then(|i| s.queue.get(i)).map(|t| t.id.clone()))
        };
        if let Some(id) = &prev_id {
            self.scrobble_end(id);
        }
        self.listen_end("finished");
        if std::mem::replace(&mut self.s.borrow_mut().stop_after_song, false) {
            // Sleep timer: the next song (if any) is loaded but waits, paused.
            match next {
                Some(n) => self.set_current(n, false, None, true),
                None => {
                    let _ = self.playbin.set_state(gst::State::Ready);
                    let mut s = self.s.borrow_mut();
                    s.playing = false;
                    s.loaded = false;
                    s.position_ms = 0;
                }
            }
            self.emit(Event::State);
            self.emit(Event::Position);
            self.emit(Event::Sleep);
            return;
        }
        match next {
            Some(n) => self.set_current(n, true, None, true),
            None => {
                let _ = self.playbin.set_state(gst::State::Ready);
                {
                    let mut s = self.s.borrow_mut();
                    s.playing = false;
                    s.loaded = false;
                    s.position_ms = 0;
                }
                self.emit(Event::State);
                self.emit(Event::Position);
            }
        }
    }

    /// The pipeline moved on to the URI prepared by `refresh_next_uri` without stopping.
    fn advance_gapless(&self) {
        let (prev, next) = {
            let s = self.s.borrow();
            let prev = s.index.and_then(|i| s.queue.get(i)).map(|t| t.id.clone());
            (prev, s.index.and_then(|i| next_index(s.queue.len(), i, s.repeat)))
        };
        let Some(next) = next else { return };
        if let Some(id) = &prev {
            self.scrobble_end(id);
        }
        self.listen_end("finished");
        {
            let mut s = self.s.borrow_mut();
            s.index = Some(next);
            s.position_ms = 0;
            s.duration_ms = 0;
            s.offset_ms = 0;
            let upcoming = s.queue.get(next).and_then(|t| Self::stream_for(&s, t, None));
            s.cached = upcoming.as_ref().is_some_and(|u| u.3);
            s.transcoded = upcoming.is_some_and(|u| u.1);
            s.tracker.reset();
            s.stream_tags = None;
        }
        self.apply_gain();
        self.after_track_change(prev.map(|id| (id, 1.0)));
        self.listen_start();
        if let Some(t) = self.current().filter(|t| !t.is_dj()) {
            self.now_playing(&t.id);
        }
    }

    // ------------------------------------------------------------ queries

    pub fn queue(&self) -> Vec<Track> {
        self.s.borrow().queue.clone()
    }

    pub fn queue_len(&self) -> usize {
        self.s.borrow().queue.len()
    }

    pub fn index(&self) -> Option<usize> {
        self.s.borrow().index
    }

    pub fn current(&self) -> Option<Track> {
        let s = self.s.borrow();
        s.index.and_then(|i| s.queue.get(i)).cloned()
    }

    pub fn state(&self) -> PlayState {
        let s = self.s.borrow();
        match (s.loaded, s.playing) {
            (false, _) => PlayState::Stopped,
            (true, true) => PlayState::Playing,
            (true, false) => PlayState::Paused,
        }
    }

    pub fn is_playing(&self) -> bool {
        self.state() == PlayState::Playing
    }

    pub fn shuffle(&self) -> bool {
        self.s.borrow().shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.s.borrow().repeat
    }

    pub fn source(&self) -> Source {
        self.s.borrow().source.clone()
    }

    pub fn position_ms(&self) -> u64 {
        self.s.borrow().position_ms
    }

    pub fn duration_ms(&self) -> u64 {
        let s = self.s.borrow();
        let song = s.index.and_then(|i| s.queue.get(i)).and_then(|t| t.duration).map(|d| d as u64 * 1000).filter(|d| *d > 0);
        if s.transcoded && song.is_some() {
            return song.unwrap_or(0);
        }
        if s.duration_ms > 0 {
            return s.duration_ms;
        }
        s.index.and_then(|i| s.queue.get(i)).and_then(|t| t.duration).map(|d| d as u64 * 1000).unwrap_or(0)
    }

    #[allow(dead_code)]
    pub fn last_error(&self) -> Option<String> {
        self.s.borrow().last_error.clone()
    }

    pub fn last_error_title(&self) -> Option<String> {
        self.s.borrow().last_error_title.clone()
    }

    pub fn has_next(&self) -> bool {
        let s = self.s.borrow();
        s.index.and_then(|i| next_index(s.queue.len(), i, s.repeat)).is_some()
    }

    pub fn has_prev(&self) -> bool {
        let s = self.s.borrow();
        !s.queue.is_empty() && s.index.is_some()
    }

    // ------------------------------------------------------------ commands

    /// Replace the queue and start playing at `start`. Shuffle is the listener's standing choice, so a clicked track
    /// starts where it is and the rest of the queue follows in shuffled order when shuffle is on.
    pub fn play_tracks(&self, tracks: Vec<Track>, start: usize, source: Source) {
        let shuffle = self.s.borrow().shuffle;
        self.start_queue(tracks, start, shuffle, source);
    }

    /// The big Play button: from the top, or from a random song when shuffle is on.
    pub fn play_all(&self, tracks: Vec<Track>, source: Source) {
        let shuffle = self.s.borrow().shuffle && !source.is_radio();
        let start = if shuffle && !tracks.is_empty() { rand::random_range(0..tracks.len()) } else { 0 };
        self.start_queue(tracks, start, shuffle, source);
    }

    /// The "Shuffle" button: turns shuffle on (it stays on) and starts on a random song.
    pub fn play_shuffled(&self, tracks: Vec<Track>, source: Source) {
        self.s.borrow_mut().shuffle = true;
        self.emit(Event::Modes);
        self.play_all(tracks, source);
    }

    fn start_queue(&self, tracks: Vec<Track>, start: usize, shuffle: bool, source: Source) {
        if tracks.is_empty() {
            return;
        }
        // A radio queue is in the DJ's order; the shuffle choice applies to the next album or playlist instead.
        let shuffle = shuffle && !source.is_radio();
        let start = start.min(tracks.len() - 1);
        {
            let mut s = self.s.borrow_mut();
            s.original = tracks.clone();
            s.source = source;
            s.queue = if shuffle {
                let first = tracks[start].clone();
                let mut rest: Vec<Track> = tracks.iter().enumerate().filter(|(i, _)| *i != start).map(|(_, t)| t.clone()).collect();
                rest.shuffle(&mut rand::rng());
                let mut q = vec![first];
                q.extend(rest);
                q
            } else {
                tracks
            };
        }
        let idx = if shuffle { 0 } else { start };
        self.set_current(idx, true, None, false);
        self.emit(Event::Modes);
        self.emit(Event::Queue);
    }

    /// Jump to queue position `idx` and play.
    pub fn jump_to(&self, idx: usize) {
        if idx < self.queue_len() {
            self.set_current(idx, true, None, false);
        }
    }

    fn set_current(&self, idx: usize, play: bool, seek_ms: Option<u64>, natural: bool) {
        if self.s.borrow().queue.get(idx).is_some() {
            // A listen still open here was cut short (a natural end closed it already).
            let reason = self.s.borrow_mut().end_hint.take().unwrap_or("replaced");
            self.listen_end(reason);
        }
        let (track, url, prev) = {
            let mut s = self.s.borrow_mut();
            let Some(track) = s.queue.get(idx).cloned() else { return };
            let prev = s.index.and_then(|i| s.queue.get(i)).map(|t| {
                let frac = if natural || s.duration_ms == 0 { if natural { 1.0 } else { 0.0 } } else { s.position_ms as f64 / s.duration_ms as f64 };
                (t.id.clone(), frac)
            });
            let (url, transcoded, offset, cached) = match Self::stream_for(&s, &track, seek_ms) {
                Some((u, t, o, c)) => (Some(u), t, o, c),
                None => (None, false, 0, false),
            };
            s.cached = cached;
            s.index = Some(idx);
            s.playing = play;
            s.loaded = url.is_some();
            s.position_ms = 0;
            s.duration_ms = 0;
            // A transcoded stream starts at the seek target itself (timeOffset); a raw one is seeked once it prerolls.
            s.pending_seek = if transcoded { None } else { seek_ms };
            s.transcoded = transcoded;
            s.offset_ms = offset;
            s.pending_reload = None;
            s.stream_tags = None;
            if play {
                s.user_active = true;
            }
            s.tracker.reset();
            (track, url, prev)
        };
        let Some(url) = url else {
            self.emit(Event::Track);
            return;
        };
        self.cancel_reload();
        self.gapless_pending.store(false, Ordering::SeqCst);
        let _ = self.playbin.set_state(gst::State::Ready);
        self.playbin.set_property("uri", &url);
        self.apply_gain();
        let _ = self.playbin.set_state(if play { gst::State::Playing } else { gst::State::Paused });
        self.after_track_change(if play || seek_ms.is_none() { prev } else { None });
        if play {
            self.listen_start();
        }
        if play && !track.is_dj() {
            self.now_playing(&track.id);
        }
    }

    fn after_track_change(&self, prev: Option<(String, f64)>) {
        self.sync_soon();
        self.refresh_next_uri();
        self.emit(Event::Track);
        self.emit(Event::State);
        self.emit(Event::Position);
        self.save_queue();
        if let Some(cb) = self.on_transition.borrow().as_ref() {
            cb(prev);
        }
    }

    /// Will the server transcode this track under the current quality?
    fn will_transcode(s: &State, t: &Track) -> bool {
        !t.is_dj() && quality::will_transcode(t.suffix.as_deref(), t.bit_rate, s.quality)
    }

    /// `(url, transcoded, offset_ms, cached)` for a track. A transcoded stream that should start part-way in carries
    /// `timeOffset` (whole seconds), and the returned offset is what that rounds to. A song whose whole stream is in the
    /// buffer plays from that file (`cached`), which seeks like any file, so it is not "transcoded" for seeking.
    fn stream_for(s: &State, t: &Track, start_ms: Option<u64>) -> Option<(String, bool, u64, bool)> {
        if let Some(path) = &t.dj_audio {
            return s.radio.as_ref().map(|r| (r.dj_audio_url(path), false, 0, false));
        }
        let c = s.client.as_ref()?;
        let transcode = Self::will_transcode(s, t);
        if let Some(p) = buffer::cached_path(&buffer::dir(), &buffer::file_name(&t.id, transcode, s.quality)) {
            if let Ok(uri) = glib::filename_to_uri(&p, None) {
                return Some((uri.to_string(), false, 0, true));
            }
        }
        let secs = if transcode { (start_ms.unwrap_or(0) / 1000) as u32 } else { 0 };
        Some((c.stream_url_q(&t.id, transcode, s.quality, secs), transcode, secs as u64 * 1000, false))
    }

    /// The ReplayGain this song plays at in the current state. Album mode uses the album gain only while the song plays
    /// as part of its own album, unshuffled.
    fn gain_for(s: &State, t: &Track, tags: Option<&TagGain>) -> replaygain::Applied {
        if t.is_dj() {
            return replaygain::Applied::UNITY;
        }
        let in_order = !s.shuffle && matches!(&s.source, Source::Album { id, .. } if t.album_id.as_deref() == Some(id.as_str()));
        replaygain::compute(s.rg, in_order, t.replay_gain.as_ref(), tags)
    }

    /// Set the filter's gain for the current song (also on a settings or shuffle change, or when stream tags arrive).
    fn apply_gain(&self) {
        let (a, id) = {
            let s = self.s.borrow();
            match s.index.and_then(|i| s.queue.get(i)) {
                Some(t) => (Self::gain_for(&s, t, s.stream_tags.as_ref()), t.id.clone()),
                None => (replaygain::Applied::UNITY, String::new()),
            }
        };
        if let Some(v) = &self.vol {
            v.set_property("volume", a.linear());
        }
        if self.gain_log {
            eprintln!("replaygain: song={id} origin={:?} gain={:+.2} dB volume={:.4}", a.origin, a.db, a.linear());
        }
    }

    /// The filter's current linear gain (tests and the debug log).
    pub fn gain_volume(&self) -> Option<f64> {
        self.vol.as_ref().map(|v| v.property::<f64>("volume"))
    }

    pub fn set_replay_gain(&self, rg: replaygain::Settings) {
        self.s.borrow_mut().rg = rg.clamped();
        self.apply_gain();
        self.refresh_next_uri();
    }

    fn url_for(s: &State, t: &Track) -> Option<String> {
        Self::stream_for(s, t, None).map(|(u, _, _, _)| u)
    }

    /// Applies to every stream opened from now on (the one playing keeps going as it is).
    pub fn set_quality(&self, q: StreamQuality) {
        self.s.borrow_mut().quality = q;
        self.refresh_next_uri();
    }

    /// `Some(quality)` while the current stream is a server-side transcode, for the honest format line.
    pub fn transcoding(&self) -> Option<StreamQuality> {
        let s = self.s.borrow();
        let playing_transcode = s.transcoded || (s.cached && s.index.and_then(|i| s.queue.get(i)).is_some_and(|t| Self::will_transcode(&s, t)));
        playing_transcode.then_some(s.quality)
    }

    fn cancel_reload(&self) {
        if let Some(id) = self.reload_timer.borrow_mut().take() {
            id.remove();
        }
        self.s.borrow_mut().pending_reload = None;
    }

    /// Prepare the URI the pipeline switches to when the current track ends (gapless).
    fn refresh_next_uri(&self) {
        let (uri, gain) = {
            let s = self.s.borrow();
            // Sleep timer "end of song": nothing is prepared after this song, so the pipeline can't glide into the next.
            let next = if s.stop_after_song { None } else { s.index.and_then(|i| next_index(s.queue.len(), i, s.repeat)).and_then(|n| s.queue.get(n)) };
            (next.and_then(|t| Self::url_for(&s, t)), next.map(|t| Self::gain_for(&s, t, None).linear()))
        };
        if let Ok(mut g) = self.next_uri.lock() {
            *g = uri;
        }
        if let Ok(mut g) = self.gain_next.lock() {
            *g = gain;
        }
        self.refresh_buffer();
    }

    /// "Buffer ahead" setting (Preferences): how many songs to fetch in advance (0 = Off) and whether a metered connection
    /// may be used. The first call starts the fetcher.
    pub fn set_buffer(self: &Rc<Self>, count: u32, mobile_data: bool) {
        {
            let mut s = self.s.borrow_mut();
            s.buffer_ahead = count;
            s.buffer_mobile = mobile_data;
        }
        use gtk::gio::prelude::NetworkMonitorExt;
        if self.buffer.borrow().is_none() {
            *self.buffer.borrow_mut() = Some(Buffer::new(buffer::dir()));
            // Leaving Wi-Fi or coming back online changes what may be buffered.
            let weak = Rc::downgrade(self);
            gtk::gio::NetworkMonitor::default().connect_network_changed(move |_, _| {
                if let Some(p) = weak.upgrade() {
                    p.refresh_buffer();
                }
            });
        }
        self.refresh_buffer();
    }

    /// Tells the fetcher what to have ready: the next few songs, in play order, while playing and the network allows it.
    fn refresh_buffer(&self) {
        use gtk::gio::prelude::NetworkMonitorExt;
        let guard = self.buffer.borrow();
        let Some(buf) = guard.as_ref() else { return };
        let monitor = gtk::gio::NetworkMonitor::default();
        let plan = {
            let s = self.s.borrow();
            let mut plan = buffer::Plan { cap: if s.buffer_ahead == 0 { 0 } else { buffer::MAX_BYTES }, ..Default::default() };
            let name_of = |t: &Track| buffer::file_name(&t.id, Self::will_transcode(&s, t), s.quality);
            if let Some(t) = s.index.and_then(|i| s.queue.get(i)) {
                plan.keep.insert(name_of(t));
            }
            let on = s.buffer_ahead > 0 && s.playing && buffer::allowed(monitor.is_network_available(), monitor.is_network_metered(), s.buffer_mobile);
            if let (true, Some(idx), Some(c)) = (on, s.index, s.client.as_ref()) {
                for i in buffer::upcoming(s.queue.len(), idx, s.repeat, s.buffer_ahead as usize) {
                    let t = &s.queue[i];
                    if t.is_dj() {
                        continue;
                    }
                    let transcode = Self::will_transcode(&s, t);
                    let name = name_of(t);
                    plan.keep.insert(name.clone());
                    plan.fetch.push(buffer::Want { url: c.stream_url_q(&t.id, transcode, s.quality, 0), name });
                }
            }
            plan
        };
        buf.set_plan(plan);
    }

    pub fn play(&self) {
        let (loaded, idx) = {
            let s = self.s.borrow();
            (s.loaded, s.index)
        };
        if loaded {
            self.s.borrow_mut().user_active = true;
            self.sync_soon();
            let was_playing = std::mem::replace(&mut self.s.borrow_mut().playing, true);
            let _ = self.playbin.set_state(gst::State::Playing);
            self.refresh_buffer();
            self.emit(Event::State);
            // Resuming (e.g. a restored queue) also tells the server what is on now.
            if !was_playing {
                if let Some(t) = self.current().filter(|t| !t.is_dj()) {
                    self.now_playing(&t.id);
                }
            }
        } else if let Some(i) = idx.or(if self.queue_len() > 0 { Some(0) } else { None }) {
            self.set_current(i, true, None, false);
        }
    }

    pub fn pause(&self) {
        if self.s.borrow().loaded {
            self.s.borrow_mut().playing = false;
            let _ = self.playbin.set_state(gst::State::Paused);
            self.refresh_buffer();
            self.emit(Event::State);
            self.save_queue();
            self.s.borrow_mut().user_active = true;
            self.sync_soon();
        }
    }

    pub fn toggle(&self) {
        if self.is_playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn stop(&self) {
        self.listen_end("stopped");
        let _ = self.playbin.set_state(gst::State::Ready);
        {
            let mut s = self.s.borrow_mut();
            s.playing = false;
            s.loaded = false;
            s.position_ms = 0;
        }
        self.refresh_buffer();
        self.emit(Event::State);
        self.emit(Event::Position);
    }

    pub fn next(&self) {
        let n = {
            let s = self.s.borrow();
            // A manual skip with repeat-one still moves on.
            let repeat = if s.repeat == Repeat::One { Repeat::All } else { s.repeat };
            s.index.and_then(|i| next_index(s.queue.len(), i, repeat))
        };
        if let Some(n) = n {
            self.s.borrow_mut().end_hint = Some("skipped");
            self.set_current(n, true, None, false);
        }
    }

    /// Previous always ends up playing, even from pause: it goes back, or restarts the song after the first 3 s.
    pub fn prev(&self) {
        let action = {
            let s = self.s.borrow();
            prev_action(self.position_ms(), s.queue.len(), s.index, s.repeat)
        };
        match action {
            PrevAction::Goto(p) => {
                self.s.borrow_mut().end_hint = Some("skipped");
                self.set_current(p, true, None, false)
            }
            PrevAction::Restart => {
                self.seek_ms(0);
                self.play();
            }
        }
    }

    pub fn seek_ms(&self, ms: u64) {
        if !self.s.borrow().loaded {
            return;
        }
        let dur = self.duration_ms();
        let ms = if dur > 0 { ms.min(dur.saturating_sub(100)) } else { ms };
        self.s.borrow_mut().user_active = true;
        if self.s.borrow().transcoded {
            // The stream can't be seeked: show the target now, reload with timeOffset once the scrubbing settles.
            {
                let mut s = self.s.borrow_mut();
                s.position_ms = ms;
                s.pending_reload = Some(ms);
            }
            self.emit(Event::Position);
            self.schedule_reload();
            self.sync_soon();
            return;
        }
        if self
            .playbin
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, gst::ClockTime::from_mseconds(ms))
            .is_ok()
        {
            self.s.borrow_mut().position_ms = ms;
            self.emit(Event::Position);
            self.sync_soon();
        }
    }

    fn schedule_reload(&self) {
        if let Some(id) = self.reload_timer.borrow_mut().take() {
            id.remove();
        }
        let weak = self.weak.borrow().clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if let Some(p) = weak.upgrade() {
                // The source has fired and is gone: forget its id so it is never removed twice.
                p.reload_timer.borrow_mut().take();
                p.reload_now();
            }
        });
        *self.reload_timer.borrow_mut() = Some(id);
    }

    /// Re-opens the current transcoded stream at the pending seek target.
    fn reload_now(&self) {
        let (url, playing) = {
            let mut s = self.s.borrow_mut();
            let Some(ms) = s.pending_reload.take() else { return };
            let Some(track) = s.index.and_then(|i| s.queue.get(i)).cloned() else { return };
            let Some((url, transcoded, offset, _)) = Self::stream_for(&s, &track, Some(ms)) else { return };
            s.transcoded = transcoded;
            s.offset_ms = offset;
            s.position_ms = offset;
            (url, s.playing)
        };
        self.gapless_pending.store(false, Ordering::SeqCst);
        let _ = self.playbin.set_state(gst::State::Ready);
        self.playbin.set_property("uri", &url);
        let _ = self.playbin.set_state(if playing { gst::State::Playing } else { gst::State::Paused });
        self.emit(Event::Position);
    }

    pub fn seek_fraction(&self, f: f64) {
        let dur = self.duration_ms();
        if dur > 0 {
            self.seek_ms((dur as f64 * f.clamp(0.0, 1.0)) as u64);
        }
    }

    pub fn set_shuffle(&self, on: bool) {
        {
            let mut s = self.s.borrow_mut();
            if s.shuffle == on {
                return;
            }
            s.shuffle = on;
            if s.source.is_radio() {
                // The DJ's order stays; the choice is kept for the next album or playlist.
                drop(s);
                self.emit(Event::Modes);
                return;
            }
            let cur = s.index.and_then(|i| s.queue.get(i)).cloned();
            if on {
                s.original = s.queue.clone();
                if let Some(i) = s.index {
                    let mut rest: Vec<Track> = s.queue.iter().skip(i + 1).cloned().collect();
                    rest.shuffle(&mut rand::rng());
                    s.queue.truncate(i + 1);
                    s.queue.extend(rest);
                }
            } else if let Some(cur) = cur {
                let orig = std::mem::take(&mut s.original);
                // Keep only what is still queued, in the original order.
                let kept: Vec<Track> = orig.into_iter().filter(|t| s.queue.iter().any(|q| q.id == t.id)).collect();
                s.index = kept.iter().position(|t| t.id == cur.id).or(s.index);
                s.queue = kept;
            }
        }
        self.apply_gain();
        self.refresh_next_uri();
        self.emit(Event::Modes);
        self.emit(Event::Queue);
        self.save_queue();
    }

    pub fn cycle_repeat(&self) {
        {
            let mut s = self.s.borrow_mut();
            s.repeat = s.repeat.next();
        }
        self.refresh_next_uri();
        self.emit(Event::Modes);
        self.save_queue();
    }

    pub fn set_repeat(&self, r: Repeat) {
        self.s.borrow_mut().repeat = r;
        self.refresh_next_uri();
        self.emit(Event::Modes);
        self.save_queue();
    }

    /// Insert right after the current track, in the given order. With an empty queue this starts playback; a radio
    /// queue refuses.
    pub fn play_next(&self, tracks: Vec<Track>) -> Enqueued {
        if self.queue_len() == 0 {
            self.play_tracks(tracks, 0, Source::Other);
            return Enqueued::Started;
        }
        if self.source().is_radio() {
            return Enqueued::Radio;
        }
        {
            let mut s = self.s.borrow_mut();
            let at = s.index.map(|i| i + 1).unwrap_or(0).min(s.queue.len());
            s.queue.splice(at..at, tracks.iter().cloned());
            s.original.extend(tracks);
        }
        self.after_queue_edit();
        Enqueued::Queued
    }

    /// Append to the queue. With an empty queue this starts playback (keeping the shuffle choice); a radio queue refuses.
    pub fn enqueue(&self, tracks: Vec<Track>) -> Enqueued {
        if self.queue_len() == 0 {
            self.play_tracks(tracks, 0, Source::Other);
            return Enqueued::Started;
        }
        if self.source().is_radio() {
            return Enqueued::Radio;
        }
        {
            let mut s = self.s.borrow_mut();
            s.queue.extend(tracks.iter().cloned());
            s.original.extend(tracks);
        }
        self.after_queue_edit();
        Enqueued::Queued
    }

    /// Radio: append the next batch without touching what plays now.
    pub fn append_quiet(&self, tracks: Vec<Track>) {
        {
            let mut s = self.s.borrow_mut();
            s.queue.extend(tracks.iter().cloned());
            s.original.extend(tracks);
        }
        self.after_queue_edit();
    }

    /// Radio call-in: replace everything after the current track.
    pub fn replace_upcoming(&self, tracks: Vec<Track>) {
        {
            let mut s = self.s.borrow_mut();
            let keep = s.index.map(|i| i + 1).unwrap_or(0).min(s.queue.len());
            s.queue.truncate(keep);
            s.queue.extend(tracks);
            s.original = s.queue.clone();
        }
        self.after_queue_edit();
    }

    /// Removes the entry at `idx` and returns it (for the "Removed <title>" Undo).
    pub fn remove_at(&self, idx: usize) -> Option<Track> {
        let (was_current, removed) = {
            let mut s = self.s.borrow_mut();
            if idx >= s.queue.len() {
                return None;
            }
            let t = s.queue.remove(idx);
            let removed = t.clone();
            if let Some(p) = s.original.iter().position(|o| o.id == t.id) {
                s.original.remove(p);
            }
            let was_current = match s.index {
                Some(i) if idx < i => {
                    s.index = Some(i - 1);
                    false
                }
                Some(i) => i == idx,
                None => false,
            };
            (was_current, removed)
        };
        if was_current {
            let len = self.queue_len();
            if len == 0 {
                self.clear();
                return Some(removed);
            }
            let playing = self.s.borrow().playing;
            self.set_current(idx.min(len - 1), playing, None, false);
        }
        self.after_queue_edit();
        Some(removed)
    }

    /// Undo for `remove_at`: puts the song back at its original position; what is playing keeps playing.
    pub fn restore_at(&self, idx: usize, track: Track) {
        if self.queue_len() == 0 {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            let at = restored_position(s.queue.len(), idx);
            s.index = index_after_insert(s.index, at);
            s.queue.insert(at, track.clone());
            s.original.push(track);
        }
        self.after_queue_edit();
    }

    /// Sleep timer, "end of song": pause when the current song ends instead of starting the next one.
    pub fn set_stop_after_song(&self, on: bool) {
        self.s.borrow_mut().stop_after_song = on;
        self.refresh_next_uri();
    }

    pub fn stop_after_song(&self) -> bool {
        self.s.borrow().stop_after_song
    }

    /// Drag-reorder: move the entry at `from` so it ends up at index `to`. The current track keeps playing.
    pub fn move_track(&self, from: usize, to: usize) {
        {
            let mut s = self.s.borrow_mut();
            let len = s.queue.len();
            if from >= len || to >= len || from == to {
                return;
            }
            let t = s.queue.remove(from);
            s.queue.insert(to, t);
            s.index = s.index.map(|i| shifted_index(i, from, to));
        }
        self.after_queue_edit();
    }

    /// Slider position 0..=1 (the pipeline gets a cubic curve, which sounds even).
    pub fn volume(&self) -> f64 {
        self.s.borrow().volume
    }

    pub fn set_volume(&self, v: f64) {
        let v = v.clamp(0.0, 1.0);
        self.s.borrow_mut().volume = v;
        self.playbin.set_property("volume", v * v * v);
        self.emit(Event::Volume);
    }

    /// Drops everything after the current song (it keeps playing) and returns what was dropped, for Undo.
    pub fn clear_upcoming(&self) -> Vec<Track> {
        let removed = {
            let mut s = self.s.borrow_mut();
            let keep = s.index.map(|i| i + 1).unwrap_or(0).min(s.queue.len());
            let removed = s.queue.split_off(keep);
            for t in &removed {
                if let Some(p) = s.original.iter().position(|o| o.id == t.id) {
                    s.original.remove(p);
                }
            }
            removed
        };
        if !removed.is_empty() {
            self.after_queue_edit();
        }
        removed
    }

    /// Undo for `clear_upcoming`: the dropped songs go back on the end of the queue.
    pub fn restore_upcoming(&self, tracks: Vec<Track>) {
        if tracks.is_empty() || self.queue_len() == 0 {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            s.queue.extend(tracks.iter().cloned());
            s.original.extend(tracks);
        }
        self.after_queue_edit();
    }

    pub fn clear(&self) {
        self.listen_end("stopped");
        let _ = self.playbin.set_state(gst::State::Null);
        {
            let mut s = self.s.borrow_mut();
            s.queue.clear();
            s.original.clear();
            s.index = None;
            s.playing = false;
            s.loaded = false;
            s.position_ms = 0;
            s.duration_ms = 0;
            s.source = Source::Other;
        }
        self.refresh_next_uri();
        config::clear_queue();
        self.emit(Event::Track);
        self.emit(Event::Queue);
        self.emit(Event::State);
        self.emit(Event::Position);
    }

    fn after_queue_edit(&self) {
        self.refresh_next_uri();
        self.emit(Event::Queue);
        self.save_queue();
        self.sync_soon();
    }

    pub fn set_starred(&self, id: &str, on: bool) {
        {
            let mut s = self.s.borrow_mut();
            let s = &mut *s;
            for t in s.queue.iter_mut().chain(s.original.iter_mut()) {
                if t.id == id {
                    t.starred = on;
                }
            }
        }
        self.emit(Event::Starred);
    }

    // ------------------------------------------------------------ scrobbling

    fn client_for_scrobble(&self, id: &str) -> Option<Client> {
        if id.starts_with("dj:") {
            return None;
        }
        self.s.borrow().client.clone()
    }

    fn scrobble(&self, id: &str, submission: bool) {
        if let Some(c) = self.client_for_scrobble(id) {
            let id = id.to_string();
            let ev_id = self.s.borrow().listen.as_ref().filter(|l| l.track_id == id).map(|l| l.ev_id.clone());
            rt::spawn_bg(async move {
                if submission {
                    // A finished play is kept and retried if it can't be reported now (offline, server down).
                    crate::plays::scrobble_due(&c, ev_id.as_deref(), &id).await;
                } else {
                    let _ = c.scrobble(&id, false).await;
                }
            });
        }
    }

    fn now_playing(&self, id: &str) {
        self.scrobble(id, false);
    }

    fn scrobble_end(&self, id: &str) {
        let fire = self.s.borrow_mut().tracker.on_ended(id);
        if let Some(id) = fire {
            self.scrobble(&id, true);
        }
    }

    // ------------------------------------------------------------ listens (stats events)

    /// A song began playing: its event goes into the outbox at once (live; it is sent when the listen ends).
    fn listen_start(&self) {
        let (track, client, shuffle, radio) = {
            let s = self.s.borrow();
            if s.listen.is_some() {
                return;
            }
            let Some(track) = s.index.and_then(|i| s.queue.get(i)).cloned() else { return };
            (track, s.client.clone(), s.shuffle, s.source.is_radio())
        };
        // Radio DJ breaks are never events.
        let Some(client) = client.filter(|_| !track.is_dj()) else { return };
        let now = glib::DateTime::now_local().ok();
        let (secs, off) = match &now {
            Some(d) => (d.to_unix(), d.utc_offset().as_seconds() / 1_000_000),
            None => (crate::plays::now_ms() / 1000, 0),
        };
        let ev = listen::build_event(&track, secs, off, shuffle, radio);
        let state = ListenState::new(ev.id.clone(), track.id.clone());
        crate::plays::listen_begin(&client.account_key(), ev);
        let mut s = self.s.borrow_mut();
        s.listen = Some(state);
        s.last_tick = Some(std::time::Instant::now());
    }

    /// Ends the listen in progress: the event gets its final `ms_played` and `reason` and is sent now if it can be.
    fn listen_end(&self, reason: &str) {
        let (l, client) = {
            let mut s = self.s.borrow_mut();
            s.last_tick = None;
            (s.listen.take(), s.client.clone())
        };
        let Some(l) = l else { return };
        crate::plays::listen_end(&l.ev_id, l.ms_played, reason);
        if let Some(c) = client {
            rt::spawn_bg(async move {
                crate::plays::flush(&c).await;
            });
        }
    }

    /// Called every tick: adds the time that really played (pauses excluded) and writes the total every ~15 s.
    fn listen_tick(&self, playing: bool) {
        if playing && self.s.borrow().listen.is_none() {
            // Playing without a start hook (a restored queue the user resumed): the listen begins now.
            self.listen_start();
        }
        let write = {
            let mut s = self.s.borrow_mut();
            let now = std::time::Instant::now();
            let last = s.last_tick.replace(now);
            if !playing {
                s.last_tick = None;
                return;
            }
            let delta = last.map(|t| now.duration_since(t).as_millis() as u64).unwrap_or(0);
            // A long gap is a suspended machine or a stalled main loop, not listening.
            let delta = if delta > 2000 { 0 } else { delta };
            match s.listen.as_mut() {
                Some(l) => {
                    if l.advance(delta) {
                        Some((l.ev_id.clone(), l.ms_played))
                    } else {
                        None
                    }
                }
                None => None,
            }
        };
        if let Some((id, ms)) = write {
            crate::plays::listen_update(&id, ms);
        }
    }

    // ------------------------------------------------------------ tick + persistence

    fn tick(&self) {
        let (loaded, playing) = {
            let s = self.s.borrow();
            (s.loaded, s.playing)
        };
        self.listen_tick(playing && loaded);
        if !loaded {
            return;
        }
        let pos = self.playbin.query_position::<gst::ClockTime>().map(|p| p.mseconds());
        let dur = self.playbin.query_duration::<gst::ClockTime>().map(|d| d.mseconds());
        let (fire, save, sync) = {
            let mut s = self.s.borrow_mut();
            // While a seek or preroll is pending, keep the last known position.
            if s.pending_seek.is_none() && s.pending_reload.is_none() {
                if let Some(p) = pos {
                    s.position_ms = p + s.offset_ms;
                }
            }
            if let (Some(d), false) = (dur, s.transcoded) {
                s.duration_ms = d;
            }
            let id = s.index.and_then(|i| s.queue.get(i)).map(|t| t.id.clone());
            let (pos, dur) = (s.position_ms, if s.duration_ms > 0 { s.duration_ms } else { 0 });
            let fire = match id {
                Some(id) if playing && !id.starts_with("dj:") => s.tracker.on_progress(&id, pos, dur),
                _ => None,
            };
            s.ticks += 1;
            (fire, playing && s.ticks % 20 == 0, s.ticks % 60 == 0 && (playing || s.sync_dirty))
        };
        if let Some(id) = fire {
            self.scrobble(&id, true);
        }
        if save {
            self.save_queue();
        }
        if sync {
            self.sync_now();
        }
        if playing {
            self.emit(Event::Position);
        }
    }

    pub fn save_queue(&self) {
        let s = self.s.borrow();
        let (Some(client), Some(idx)) = (s.client.as_ref(), s.index) else { return };
        // Radio queues are rebuilt from the station, not restored.
        let entries: Vec<SavedEntry> = s.queue.iter().filter(|t| !t.is_dj()).map(Track::to_saved).collect();
        if entries.is_empty() || s.source.is_radio() {
            return;
        }
        // Index shifts if DJ entries precede it (they never do outside radio, but stay safe).
        let index = s.queue.iter().take(idx).filter(|t| !t.is_dj()).count();
        config::save_queue(&SavedQueue {
            account: client.account_key(),
            entries,
            index,
            position_ms: s.position_ms,
            shuffle: s.shuffle,
            repeat: s.repeat.to_u8(),
            source: "queue".into(),
            from: s.source.clone(),
        });
    }

    /// Restore the saved queue, paused at the saved position (like Android 0.3.5).
    pub fn restore(&self, client: &Client) -> bool {
        let Some(q) = config::load_queue(&client.account_key()) else { return false };
        {
            let mut s = self.s.borrow_mut();
            s.client = Some(client.clone());
            s.queue = q.entries.iter().map(Track::from_saved).collect();
            s.original = s.queue.clone();
            s.shuffle = q.shuffle;
            s.repeat = Repeat::from_u8(q.repeat);
            s.source = q.from.clone();
        }
        let idx = q.index.min(self.queue_len().saturating_sub(1));
        self.set_current(idx, false, Some(q.position_ms), false);
        self.s.borrow_mut().position_ms = q.position_ms;
        self.emit(Event::Modes);
        self.emit(Event::Queue);
        self.emit(Event::Position);
        true
    }

    // ------------------------------------------------------------ play queue on the server (cross-device resume)

    /// Debounced: writes the queue to the server shortly after the last change. Nothing happens until this
    /// device has played or changed something itself.
    fn sync_soon(&self) {
        if !self.s.borrow().user_active {
            return;
        }
        if let Some(id) = self.sync_timer.borrow_mut().take() {
            id.remove();
        }
        let weak = self.weak.borrow().clone();
        let id = glib::timeout_add_local_once(Duration::from_secs(2), move || {
            if let Some(p) = weak.upgrade() {
                p.sync_timer.borrow_mut().take();
                p.sync_now();
            }
        });
        *self.sync_timer.borrow_mut() = Some(id);
    }

    /// The (ids, current id, position) worth saving, or `None` (radio, nothing queued, not active yet).
    fn sync_payload(&self) -> Option<(Client, Vec<String>, String, u64)> {
        let s = self.s.borrow();
        if !s.user_active || s.source.is_radio() {
            return None;
        }
        let client = s.client.clone()?;
        let cur = s.index.and_then(|i| s.queue.get(i)).filter(|t| !t.is_dj())?.id.clone();
        let ids: Vec<String> = s.queue.iter().filter(|t| !t.is_dj()).map(|t| t.id.clone()).collect();
        (!ids.is_empty()).then_some((client, ids, cur, s.position_ms))
    }

    /// Saves the queue to the server now. Never blocks playback; a failure leaves it dirty for the next retry.
    pub fn sync_now(&self) {
        let Some((client, ids, cur, pos)) = self.sync_payload() else { return };
        let signature = sync::signature(&ids, &cur, pos);
        {
            let s = self.s.borrow();
            if s.last_pushed == signature && !s.sync_dirty {
                return;
            }
        }
        let weak = self.weak.borrow().clone();
        glib::spawn_future_local(async move {
            let cur2 = cur.clone();
            let r = rt::net(async move { client.save_play_queue(&ids, Some(&cur2), pos).await }).await;
            if let Some(p) = weak.upgrade() {
                let mut s = p.s.borrow_mut();
                match r {
                    Ok(()) => {
                        s.last_pushed = signature;
                        s.sync_dirty = false;
                    }
                    Err(_) => s.sync_dirty = true, // silent; retried on a later tick
                }
            }
        });
    }

    /// The window lost focus: push the current spot now (best effort). Only when something changed since the last
    /// save, so an idle window never overwrites a newer queue another device saved.
    pub fn flush_server(&self) {
        if let Some(id) = self.sync_timer.borrow_mut().take() {
            id.remove();
        }
        self.sync_now();
    }

    /// Resume from another device: load its queue paused at its spot. Never autoplays.
    pub fn load_paused(&self, tracks: Vec<Track>, index: usize, position_ms: u64) {
        if tracks.is_empty() {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            // The resumed queue keeps the other device's order; the shuffle choice itself is left alone.
            s.original = tracks.clone();
            s.queue = tracks;
            s.source = Source::Other;
        }
        let idx = index.min(self.queue_len() - 1);
        self.set_current(idx, false, Some(position_ms), false);
        {
            let mut s = self.s.borrow_mut();
            s.position_ms = position_ms;
            s.user_active = true;
        }
        self.emit(Event::Modes);
        self.emit(Event::Queue);
        self.emit(Event::Position);
        self.sync_soon();
    }

    pub fn shutdown(&self) {
        self.listen_end("stopped");
        self.save_queue();
        // Window closing: a short blocking push so the spot reaches the server (best effort, 1.5 s at most).
        if let Some((client, ids, cur, pos)) = self.sync_payload() {
            let unchanged = {
                let s = self.s.borrow();
                s.last_pushed == sync::signature(&ids, &cur, pos) && !s.sync_dirty
            };
            if unchanged {
                let _ = self.playbin.set_state(gst::State::Null);
                return;
            }
            let _ = rt::block_with_timeout(async move { client.save_play_queue(&ids, Some(&cur), pos).await }, Duration::from_millis(1500));
        }
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn undo_puts_a_removed_song_back_where_it_was() {
        // queue a b c d e, current = c (2); removing b (1) then undoing returns it to 1 and c to 3
        assert_eq!(restored_position(4, 1), 1);
        assert_eq!(index_after_insert(Some(1), 1), Some(2));
        assert_eq!(index_after_insert(Some(1), 3), Some(1)); // a song put back after the current one leaves it alone
        assert_eq!(index_after_insert(Some(2), 2), Some(3));
        assert_eq!(index_after_insert(None, 0), None);
        // removing the last entry and undoing past the end clamps to the end
        assert_eq!(restored_position(3, 7), 3);
        // round trip over a real Vec
        let mut q = vec!["a", "b", "c", "d"];
        let cur = 2usize; // c
        let removed = q.remove(1); // b: current slides to 1
        let cur_after = cur - 1;
        let at = restored_position(q.len(), 1);
        q.insert(at, removed);
        assert_eq!(q, vec!["a", "b", "c", "d"]);
        assert_eq!(index_after_insert(Some(cur_after), at), Some(cur));
    }

    use super::*;

    #[test]
    fn next_and_prev_indexes() {
        assert_eq!(next_index(3, 0, Repeat::Off), Some(1));
        assert_eq!(next_index(3, 2, Repeat::Off), None);
        assert_eq!(next_index(3, 2, Repeat::All), Some(0));
        assert_eq!(next_index(3, 1, Repeat::One), Some(1));
        assert_eq!(next_index(0, 0, Repeat::All), None);
        assert_eq!(prev_index(3, 0, Repeat::Off), None);
        assert_eq!(prev_index(3, 0, Repeat::All), Some(2));
        assert_eq!(prev_index(3, 2, Repeat::Off), Some(1));
    }

    #[test]
    fn previous_goes_back_early_and_restarts_late() {
        assert_eq!(prev_action(1000, 3, Some(2), Repeat::Off), PrevAction::Goto(1));
        assert_eq!(prev_action(3000, 3, Some(2), Repeat::Off), PrevAction::Goto(1));
        assert_eq!(prev_action(3001, 3, Some(2), Repeat::Off), PrevAction::Restart);
        assert_eq!(prev_action(500, 3, Some(0), Repeat::Off), PrevAction::Restart);
        assert_eq!(prev_action(500, 3, Some(0), Repeat::All), PrevAction::Goto(2));
        assert_eq!(prev_action(500, 0, None, Repeat::Off), PrevAction::Restart);
    }

    #[test]
    fn enqueue_toasts_use_the_shared_wording() {
        assert_eq!(enqueue_message(Enqueued::Queued, 1, false), "Added to queue");
        assert_eq!(enqueue_message(Enqueued::Queued, 12, false), "Added 12 songs to queue");
        assert_eq!(enqueue_message(Enqueued::Queued, 1, true), "Playing next");
        assert_eq!(enqueue_message(Enqueued::Queued, 3, true), "3 songs play next");
        assert_eq!(enqueue_message(Enqueued::Started, 4, false), "Playing 4 songs");
        assert_eq!(enqueue_message(Enqueued::Radio, 1, false), "Can't queue onto the radio");
    }

    #[test]
    fn moving_a_queue_entry_keeps_the_current_index_on_the_same_track() {
        // queue [a b c d e], playing c (2)
        assert_eq!(shifted_index(2, 2, 4), 4); // drag c itself
        assert_eq!(shifted_index(2, 0, 3), 1); // a moved past c: c shifts left
        assert_eq!(shifted_index(2, 4, 0), 3); // e moved above c: c shifts right
        assert_eq!(shifted_index(2, 0, 1), 2); // a moved but not past c
        assert_eq!(shifted_index(2, 3, 4), 2);
    }

    #[test]
    fn scrobbles_once_at_half_or_at_end() {
        let mut t = ScrobbleTracker::new();
        assert_eq!(t.on_progress("a", 10_000, 100_000), None);
        assert_eq!(t.on_progress("a", 60_000, 100_000), Some("a".into()));
        assert_eq!(t.on_progress("a", 90_000, 100_000), None);
        assert_eq!(t.on_ended("a"), None);
        // A new play of the same id after reset scrobbles again.
        t.reset();
        assert_eq!(t.on_progress("a", 60_000, 100_000), Some("a".into()));
        // Short / unknown-duration track: only the end counts.
        assert_eq!(t.on_progress("b", 1_000, 0), None);
        assert_eq!(t.on_ended("b"), Some("b".into()));
        assert_eq!(t.on_ended("b"), None);
    }

    #[test]
    fn track_from_song_falls_back_to_song_id_for_art() {
        let s = Song { id: "s1".into(), title: Some("T".into()), ..Default::default() };
        let t = Track::from_song(&s);
        assert_eq!(t.cover_art.as_deref(), Some("s1"));
        assert!(!t.is_dj());
        assert!(Track { id: "dj:1".into(), ..Default::default() }.is_dj());
    }

    #[test]
    fn saved_entries_carry_no_urls() {
        let t = Track { id: "s1".into(), title: "T".into(), cover_art: Some("al-1".into()), ..Default::default() };
        let json = serde_json::to_string(&t.to_saved()).unwrap();
        assert!(!json.contains("http") && !json.contains("stream"));
        assert_eq!(Track::from_saved(&t.to_saved()).id, "s1");
    }

    #[test]
    fn playing_from_wording_matches_android() {
        let cur = Track { id: "s".into(), album: Some("Hot Fuss".into()), album_id: Some("al-1".into()), ..Default::default() };
        let pf = Source::Playlist { id: "pl-1".into(), name: "Road".into() }.playing_from(Some(&cur));
        assert_eq!((pf.label.as_str(), pf.name.as_str(), pf.target), ("PLAYING FROM PLAYLIST", "Road", Some(FromTarget::Playlist("pl-1".into()))));
        let pf = Source::Mix { id: "rediscover".into(), name: "Rediscover".into() }.playing_from(None);
        assert_eq!((pf.label.as_str(), pf.name.as_str()), ("PLAYING FROM MIX", "Rediscover"));
        let pf = Source::Radio { name: "Stereo FM".into() }.playing_from(Some(&cur));
        assert_eq!((pf.label.as_str(), pf.name.as_str(), pf.target), ("PLAYING FROM RADIO", "Stereo FM", None));
        let pf = Source::Artist { id: "ar-1".into(), name: "The Killers".into() }.playing_from(None);
        assert_eq!(pf.label, "PLAYING FROM ARTIST");
        let pf = Source::Search.playing_from(Some(&cur));
        assert_eq!((pf.label.as_str(), pf.name.as_str()), ("PLAYING FROM SEARCH", ""));
        // Other = Android's default: the current song's album
        let pf = Source::Other.playing_from(Some(&cur));
        assert_eq!((pf.label.as_str(), pf.name.as_str(), pf.target), ("PLAYING FROM ALBUM", "Hot Fuss", Some(FromTarget::Album("al-1".into()))));
        assert_eq!(Source::Other.playing_from(None).label, "NOW PLAYING");
        assert!(Source::Radio { name: String::new() }.is_radio() && !Source::Search.is_radio());
    }

    #[test]
    fn source_round_trips_and_old_saved_queues_restore_as_other() {
        let src = Source::Album { id: "al-2".into(), name: "Punisher".into() };
        let q = SavedQueue { account: "a".into(), from: src.clone(), ..Default::default() };
        let back: SavedQueue = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert_eq!(back.from, src);
        // a file from before 0.13 has no `from`; a garbled one must not lose the queue either
        let old: SavedQueue = serde_json::from_str(r#"{"account":"a","entries":[],"index":0,"source":"queue"}"#).unwrap();
        assert_eq!(old.from, Source::Other);
        let bad: SavedQueue = serde_json::from_str(r#"{"account":"a","from":{"kind":"nonsense"}}"#).unwrap();
        assert_eq!(bad.from, Source::Other);
    }

    /// A song as the mock server sends it, with its OpenSubsonic `replayGain` object.
    fn song(id: &str, album: &str, rg: &str) -> Track {
        let j = format!(r#"{{"id":"{id}","title":"T","albumId":"{album}","replayGain":{rg}}}"#);
        Track::from_song(&serde_json::from_str::<Song>(&j).unwrap())
    }

    fn near(a: Option<f64>, db: f64) -> bool {
        a.is_some_and(|v| (v - replaygain::db_to_linear(db)).abs() < 1e-6)
    }

    /// A Player acquires the global default main context (glib::timeout_add_local always uses it, and the bus watch
    /// uses the thread default), so two Player tests on parallel test threads panic ("already acquired by another
    /// thread"). Run them one at a time, each on its own thread-default context.
    fn on_own_context(f: impl FnOnce()) {
        static PLAYER_TESTS: Mutex<()> = Mutex::new(());
        let _one_at_a_time = PLAYER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        glib::MainContext::new().with_thread_default(f).expect("own main context");
    }

    #[test]
    fn the_volume_element_carries_the_songs_gain() {
        on_own_context(the_volume_element_carries_the_songs_gain_body);
    }

    fn the_volume_element_carries_the_songs_gain_body() {
        gst::init().unwrap();
        let p = Player::new();
        assert!(p.vol.is_some(), "the playbin audio filter is the ReplayGain volume element");
        assert!(near(p.gain_volume(), 0.0));
        p.set_replay_gain(replaygain::Settings { mode: replaygain::Mode::Track, ..Default::default() });
        let tracks = vec![
            song("a", "al-1", r#"{"trackGain":-6.5,"albumGain":-7.2,"trackPeak":0.98,"albumPeak":1.0}"#),
            song("b", "al-1", r#"{"trackGain":-0.5,"albumGain":-7.2,"trackPeak":1.2,"albumPeak":1.2}"#),
            song("c", "al-1", r#"{"fallbackGain":-4.0}"#),
            song("d", "al-1", "null"),
        ];
        {
            let mut s = p.s.borrow_mut();
            s.queue = tracks.clone();
            s.original = tracks;
            s.index = Some(0);
        }
        let at = |i: usize| {
            p.s.borrow_mut().index = Some(i);
            p.apply_gain();
            p.gain_volume()
        };
        // Track mode (the default): the track gain, capped by the peak (b: -0.5 dB would pass full scale at 1.2)
        assert!(near(at(0), -6.5));
        assert!(near(at(1), -20.0 * 1.2f64.log10()));
        assert!(near(at(2), -4.0), "fallbackGain");
        assert!(near(at(3), 0.0), "untagged");
        // preamp counts, and turning it all off puts unity back
        p.set_replay_gain(replaygain::Settings { mode: replaygain::Mode::Track, preamp_db: 2.0, ..Default::default() });
        assert!(near(at(0), -4.5));
        p.set_replay_gain(replaygain::Settings { mode: replaygain::Mode::Off, ..Default::default() });
        assert!(near(at(0), 0.0));
        // Album mode: the album gain only while the queue plays that album in order
        p.set_replay_gain(replaygain::Settings { mode: replaygain::Mode::Album, ..Default::default() });
        assert!(near(at(0), -6.5), "not started from the album: track gain");
        p.s.borrow_mut().source = Source::Album { id: "al-1".into(), name: "A".into() };
        assert!(near(at(0), -7.2));
        p.s.borrow_mut().shuffle = true;
        assert!(near(at(0), -6.5), "shuffled: track gain");
        // the song the pipeline glides into gets its own gain ready for the filter's stream-start probe
        p.s.borrow_mut().shuffle = false;
        p.s.borrow_mut().index = Some(0);
        p.refresh_next_uri();
        assert!((p.gain_next.lock().unwrap().unwrap() - replaygain::db_to_linear(-7.2)).abs() < 1e-6);
    }

    #[test]
    fn stream_tags_are_used_only_without_a_server_gain() {
        on_own_context(stream_tags_are_used_only_without_a_server_gain_body);
    }

    fn stream_tags_are_used_only_without_a_server_gain_body() {
        gst::init().unwrap();
        let p = Player::new();
        p.set_replay_gain(replaygain::Settings { mode: replaygain::Mode::Track, ..Default::default() });
        let tracks = vec![song("a", "al-1", r#"{"trackGain":-6.5}"#), song("b", "al-1", "null")];
        {
            let mut s = p.s.borrow_mut();
            s.queue = tracks.clone();
            s.original = tracks;
            s.index = Some(1);
            s.stream_tags = Some(TagGain { track_gain: Some(-8.0), ..Default::default() });
        }
        p.apply_gain();
        assert!(near(p.gain_volume(), -8.0), "no server gain: the tags");
        p.s.borrow_mut().index = Some(0);
        p.apply_gain();
        assert!(near(p.gain_volume(), -6.5), "server gain wins over tags");
    }
}
