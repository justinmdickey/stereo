//! Synced lyrics: the LRC parser, current-line lookup, the source fallback chain and the on-disk cache. Everything
//! here is pure or takes its I/O through [`Fetch`], so it is unit tested; the HTTP side is `lyrics_api.rs`, the
//! widget is `ui/lyrics.rs`. The rules are written down in `docs/design.md` ("Lyrics (shared)").

use std::future::Future;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where a text came from; "LRCLIB" is credited in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Server,
    Lrclib,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// Start in milliseconds on the song's timeline (offset already applied); `None` in plain lyrics.
    pub start_ms: Option<u64>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    pub synced: bool,
    pub instrumental: bool,
    pub origin: Origin,
    /// The LRC `[length:]` tag: after it nothing is current any more.
    pub length_ms: Option<u64>,
}

impl Lyrics {
    pub fn instrumental(origin: Origin) -> Lyrics {
        Lyrics { lines: Vec::new(), synced: false, instrumental: true, origin, length_ms: None }
    }

    /// Something to show: lines with text, or the instrumental flag.
    pub fn is_usable(&self) -> bool {
        self.instrumental || self.lines.iter().any(|l| !l.text.trim().is_empty())
    }
}

// ---------------------------------------------------------------- LRC

/// `mm:ss`, `mm:ss.f`, `mm:ss.ff`, `mm:ss.fff` (also `:` before the fraction) to milliseconds. Minutes may exceed 59.
/// A fraction is a decimal fraction: `.5` is 500 ms, `.05` is 50 ms.
fn parse_stamp(s: &str) -> Option<u64> {
    let (min, rest) = s.split_once(':')?;
    let (sec, frac) = match rest.find(['.', ':']) {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if !digits(min) || !digits(sec) {
        return None;
    }
    let ms = match frac {
        None => 0,
        Some(f) if digits(f) => {
            let f: String = f.chars().take(3).collect();
            f.parse::<u64>().ok()? * 10u64.pow(3 - f.len() as u32)
        }
        Some(_) => return None,
    };
    Some((min.parse::<u64>().ok()? * 60 + sec.parse::<u64>().ok()?) * 1000 + ms)
}

/// Drops enhanced-LRC word tags (`<00:12.50>`) from a line's text.
fn strip_word_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        let tail = &rest[i..];
        match tail.find('>') {
            Some(j) if parse_stamp(&tail[1..j]).is_some() => {
                out.push_str(&rest[..i]);
                rest = &tail[j + 1..];
            }
            _ => {
                out.push_str(&rest[..i + 1]);
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub struct Lrc {
    pub lines: Vec<Line>,
    pub length_ms: Option<u64>,
}

/// Parses LRC text. Several leading stamps (`[00:12.00][01:30.50]text`) make one line each; `[offset:+500]` makes
/// lines appear 500 ms sooner (start = stamp - offset, never below 0); `[length:mm:ss]` is kept; the other tags
/// (`ar`, `ti`, `al`, `by`, ...) are dropped; lines without a stamp are dropped; empty text is kept (an instrumental
/// gap); output is sorted by time, equal times keep file order. `lines` is empty when the text has no stamps at all
/// (plain lyrics).
pub fn parse_lrc(input: &str) -> Lrc {
    let mut stamped: Vec<(u64, String)> = Vec::new();
    let mut offset_ms: i64 = 0;
    let mut length_ms = None;
    for raw in input.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw.trim_start();
        let mut stamps = Vec::new();
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            if let Some(ms) = parse_stamp(tag) {
                stamps.push(ms);
            } else if let Some((k, v)) = tag.split_once(':') {
                match k.trim().to_ascii_lowercase().as_str() {
                    "offset" => offset_ms = v.trim().trim_start_matches('+').parse().unwrap_or(0),
                    "length" => length_ms = parse_stamp(v.trim()),
                    _ => {}
                }
            } else {
                break;
            }
            rest = rest[end + 1..].trim_start();
        }
        if stamps.is_empty() {
            continue;
        }
        let text = strip_word_tags(rest);
        for s in stamps {
            stamped.push((s, text.clone()));
        }
    }
    stamped.sort_by_key(|(s, _)| *s); // stable
    let lines = stamped
        .into_iter()
        .map(|(s, text)| Line { start_ms: Some((s as i64 - offset_ms).max(0) as u64), text })
        .collect();
    Lrc { lines, length_ms }
}

/// Plain text to lines (CRLF safe, trailing blank lines dropped, inner blank lines kept as paragraph gaps).
pub fn plain_lines(text: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = text.trim_start_matches('\u{feff}').lines().map(|l| Line { start_ms: None, text: l.trim_end().to_string() }).collect();
    while lines.last().is_some_and(|l| l.text.is_empty()) {
        lines.pop();
    }
    while lines.first().is_some_and(|l| l.text.is_empty()) {
        lines.remove(0);
    }
    lines
}

/// LRC text if it has stamps, otherwise plain text.
pub fn from_text(text: &str, origin: Origin) -> Lyrics {
    let lrc = parse_lrc(text);
    if !lrc.lines.is_empty() {
        return Lyrics { lines: lrc.lines, synced: true, instrumental: false, origin, length_ms: lrc.length_ms };
    }
    Lyrics { lines: plain_lines(text), synced: false, instrumental: false, origin, length_ms: None }
}

/// The line that is current at `pos_ms`: the last one that has started. `None` before the first line, and once the
/// `[length]` has passed. Not meaningful for plain lyrics.
pub fn current_line(lyrics: &Lyrics, pos_ms: u64) -> Option<usize> {
    if !lyrics.synced {
        return None;
    }
    if lyrics.length_ms.is_some_and(|l| pos_ms >= l) {
        return None;
    }
    let n = lyrics.lines.partition_point(|l| l.start_ms.is_some_and(|s| s <= pos_ms));
    n.checked_sub(1)
}

/// The line to highlight and centre for `current`: itself, or the nearest earlier line that has text (a blank
/// synced line is a gap, not something to light up).
pub fn display_index(lyrics: &Lyrics, current: Option<usize>) -> Option<usize> {
    (0..=current?).rev().find(|&i| !lyrics.lines[i].text.trim().is_empty())
}

// ---------------------------------------------------------------- sources

/// A server's structured lyrics (OpenSubsonic `structuredLyrics` entry).
#[derive(Debug, Clone, PartialEq)]
pub struct Structured {
    pub synced: bool,
    /// Milliseconds; positive means the lines appear sooner (same sign as the LRC tag).
    pub offset_ms: i64,
    pub lines: Vec<(Option<u64>, String)>,
}

/// One LRCLIB record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LrcRecord {
    pub track_name: String,
    pub duration: Option<f64>,
    pub instrumental: bool,
    pub plain: Option<String>,
    pub synced: Option<String>,
}

/// What the lookup knows about the song.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    pub song_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
}

/// A step that failed for a reason that may pass (offline, timeout, 5xx): the answer is then "unknown", not "none".
#[derive(Debug, Clone, PartialEq)]
pub struct Transient(pub String);

/// The network side of the chain. Implementations map "the server has no such thing" (API error, 404, unsupported)
/// to `Ok(empty)`, and only real transport failures to `Err`.
pub trait Fetch {
    /// Does the server advertise `songLyrics` in `getOpenSubsonicExtensions`?
    fn has_song_lyrics(&self) -> impl Future<Output = bool> + Send;
    fn structured(&self, song_id: &str) -> impl Future<Output = Result<Vec<Structured>, Transient>> + Send;
    fn legacy(&self, artist: &str, title: &str) -> impl Future<Output = Result<Option<String>, Transient>> + Send;
    fn lrclib_get(&self, q: &Query) -> impl Future<Output = Result<Option<LrcRecord>, Transient>> + Send;
    fn lrclib_search(&self, q: &Query) -> impl Future<Output = Result<Vec<LrcRecord>, Transient>> + Send;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Found(Lyrics),
    /// Every source answered and none has lyrics. Cached, retried after [`NONE_TTL_SECS`].
    NotFound,
    /// Nothing found and some source could not be asked. Never cached.
    Failed(String),
}

/// From a server's list, the best entry: synced before plain, then the first. Entries without text are skipped.
pub fn pick_structured(list: &[Structured]) -> Option<Lyrics> {
    let usable = |s: &&Structured| s.lines.iter().any(|(_, t)| !t.trim().is_empty());
    let best = list.iter().filter(usable).find(|s| s.synced).or_else(|| list.iter().find(usable))?;
    let synced = best.synced && best.lines.iter().all(|(s, _)| s.is_some());
    let mut lines: Vec<Line> = best
        .lines
        .iter()
        .map(|(s, t)| Line { start_ms: if synced { s.map(|s| (s as i64 - best.offset_ms).max(0) as u64) } else { None }, text: t.trim_end().to_string() })
        .collect();
    if synced {
        lines.sort_by_key(|l| l.start_ms); // stable
    }
    Some(Lyrics { lines, synced, instrumental: false, origin: Origin::Server, length_ms: None })
}

/// An LRCLIB record to lyrics: instrumental flag first, then synced, then plain.
pub fn from_record(r: &LrcRecord) -> Option<Lyrics> {
    if r.instrumental {
        return Some(Lyrics::instrumental(Origin::Lrclib));
    }
    for text in [r.synced.as_deref(), r.plain.as_deref()].into_iter().flatten() {
        let l = from_text(text, Origin::Lrclib);
        if l.is_usable() {
            return Some(l);
        }
    }
    None
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// The best search hit for the song: the title must match (ignoring case and punctuation), the duration must be
/// within 5 s when both are known; synced beats plain, then the closer duration wins.
pub fn best_search_hit(q: &Query, hits: &[LrcRecord]) -> Option<Lyrics> {
    let want = norm(&q.title);
    let mut cands: Vec<(bool, f64, Lyrics)> = hits
        .iter()
        .filter(|h| norm(&h.track_name) == want)
        .filter_map(|h| {
            let gap = match (q.duration_secs, h.duration) {
                (Some(a), Some(b)) => (a as f64 - b).abs(),
                _ => 0.0,
            };
            if gap > 5.0 {
                return None;
            }
            let l = from_record(h)?;
            Some((!l.synced && !l.instrumental, gap, l))
        })
        .collect();
    cands.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    cands.into_iter().next().map(|c| c.2)
}

/// The chain: the server's structured lyrics (only when it advertises `songLyrics`), then the legacy `getLyrics`,
/// then LRCLIB `get`, then LRCLIB `search`. The first source with usable lyrics wins; within a source synced beats
/// plain. A transient failure of one step moves on to the next; if nothing is found and any step failed, the
/// answer is `Failed`, not `NotFound`.
pub async fn resolve<F: Fetch>(f: &F, q: &Query) -> Outcome {
    let mut failure: Option<String> = None;
    if f.has_song_lyrics().await {
        match f.structured(&q.song_id).await {
            Ok(list) => {
                if let Some(l) = pick_structured(&list) {
                    return Outcome::Found(l);
                }
            }
            Err(Transient(e)) => failure = Some(e),
        }
    }
    match f.legacy(&q.artist, &q.title).await {
        Ok(Some(text)) => {
            let l = from_text(&text, Origin::Server);
            if l.is_usable() {
                return Outcome::Found(l);
            }
        }
        Ok(None) => {}
        Err(Transient(e)) => failure = Some(e),
    }
    match f.lrclib_get(q).await {
        Ok(Some(r)) => {
            if let Some(l) = from_record(&r) {
                return Outcome::Found(l);
            }
        }
        Ok(None) => {}
        Err(Transient(e)) => failure = Some(e),
    }
    match f.lrclib_search(q).await {
        Ok(hits) => {
            if let Some(l) = best_search_hit(q, &hits) {
                return Outcome::Found(l);
            }
        }
        Err(Transient(e)) => failure = Some(e),
    }
    match failure {
        Some(e) => Outcome::Failed(e),
        None => Outcome::NotFound,
    }
}

// ---------------------------------------------------------------- cache

/// "None found" is asked again after this long; found lyrics are refreshed after [`FOUND_TTL_SECS`].
pub const NONE_TTL_SECS: u64 = 7 * 86_400;
pub const FOUND_TTL_SECS: u64 = 30 * 86_400;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CacheEntry {
    /// Unix seconds.
    pub at: u64,
    pub lyrics: Option<Lyrics>,
}

impl CacheEntry {
    pub fn is_fresh(&self, now: u64) -> bool {
        let ttl = if self.lyrics.is_some() { FOUND_TTL_SECS } else { NONE_TTL_SECS };
        now.saturating_sub(self.at) < ttl
    }
}

pub fn cache_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join("stereo").join("lyrics")
}

/// One file per song and account (song ids are only unique per server).
pub fn cache_path(dir: &Path, account_key: &str, song_id: &str) -> PathBuf {
    dir.join(format!("{}.json", crate::api::md5_hex(&format!("{account_key}\n{song_id}"))))
}

pub fn read_cache(path: &Path) -> Option<CacheEntry> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn write_cache(path: &Path, e: &CacheEntry) {
    crate::config::write_atomic(path, &serde_json::to_vec(e).unwrap_or_default());
}

/// Cache first, then the chain. A fresh entry (found or "none") answers without any request. A stale one is
/// refreshed, and kept as the answer when the refresh fails (offline replay). A failed lookup is never cached.
pub async fn load<F: Fetch>(f: &F, q: &Query, path: &Path, now: u64) -> Outcome {
    let cached = read_cache(path);
    if let Some(e) = cached.as_ref().filter(|e| e.is_fresh(now)) {
        return as_outcome(e);
    }
    match resolve(f, q).await {
        Outcome::Found(l) => {
            write_cache(path, &CacheEntry { at: now, lyrics: Some(l.clone()) });
            Outcome::Found(l)
        }
        Outcome::NotFound => {
            write_cache(path, &CacheEntry { at: now, lyrics: None });
            Outcome::NotFound
        }
        Outcome::Failed(e) => match cached {
            Some(old) => as_outcome(&old),
            None => Outcome::Failed(e),
        },
    }
}

fn as_outcome(e: &CacheEntry) -> Outcome {
    match &e.lyrics {
        Some(l) => Outcome::Found(l.clone()),
        None => Outcome::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::sync::Mutex;

    fn l(ms: u64, t: &str) -> Line {
        Line { start_ms: Some(ms), text: t.into() }
    }

    #[test]
    fn stamps_parse() {
        assert_eq!(parse_stamp("00:12.34"), Some(12_340));
        assert_eq!(parse_stamp("00:12.5"), Some(12_500));
        assert_eq!(parse_stamp("00:12.05"), Some(12_050));
        assert_eq!(parse_stamp("01:02.003"), Some(62_003));
        assert_eq!(parse_stamp("01:02:25"), Some(62_250));
        assert_eq!(parse_stamp("100:00"), Some(6_000_000));
        assert_eq!(parse_stamp("01:02.12345"), Some(62_123));
        assert_eq!(parse_stamp("ar:Someone"), None);
        assert_eq!(parse_stamp("00:1x"), None);
    }

    #[test]
    fn lrc_multiple_stamps_make_a_line_each_sorted() {
        let r = parse_lrc("[ti:Song]\n[ar:Band]\n[00:20.00]second\n[00:05.00][00:30.50]chorus\n");
        assert_eq!(r.lines, vec![l(5000, "chorus"), l(20_000, "second"), l(30_500, "chorus")]);
    }

    #[test]
    fn lrc_offset_shifts_and_clamps() {
        let r = parse_lrc("[offset:+500]\n[00:00.30]a\n[00:02.00]b");
        assert_eq!(r.lines, vec![l(0, "a"), l(1500, "b")]);
        let r = parse_lrc("[offset:-250]\n[00:02.00]b");
        assert_eq!(r.lines, vec![l(2250, "b")]);
    }

    #[test]
    fn lrc_length_tag_and_word_tags_and_blank_gaps() {
        let r = parse_lrc("\u{feff}[length: 3:30]\r\n[00:01.00]<00:01.00>Hel<00:01.40>lo  there\r\n[00:03.00]\r\nno stamp here\r\n[00:05.00]x < y > z");
        assert_eq!(r.length_ms, Some(210_000));
        assert_eq!(r.lines, vec![l(1000, "Hello there"), l(3000, ""), l(5000, "x < y > z")]);
    }

    #[test]
    fn lrc_equal_stamps_keep_file_order_and_plain_text_has_no_lines() {
        let r = parse_lrc("[00:01.00]a\n[00:01.00]b");
        assert_eq!(r.lines, vec![l(1000, "a"), l(1000, "b")]);
        assert!(parse_lrc("just words\nmore words").lines.is_empty());
        let p = from_text("one\r\n\r\ntwo\r\n\r\n", Origin::Server);
        assert!(!p.synced);
        assert_eq!(p.lines.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), vec!["one", "", "two"]);
    }

    #[test]
    fn current_line_lookup() {
        let ly = from_text("[00:05.00]a\n[00:10.00]b\n[00:10.00]c\n[00:20.00]d\n[length:0:30]", Origin::Server);
        assert_eq!(current_line(&ly, 0), None);
        assert_eq!(current_line(&ly, 4999), None);
        assert_eq!(current_line(&ly, 5000), Some(0));
        assert_eq!(current_line(&ly, 9999), Some(0));
        assert_eq!(current_line(&ly, 10_000), Some(2));
        assert_eq!(current_line(&ly, 29_999), Some(3));
        assert_eq!(current_line(&ly, 30_000), None);
        assert_eq!(current_line(&from_text("plain", Origin::Server), 5000), None);
    }

    #[test]
    fn display_index_skips_blank_gaps() {
        let ly = from_text("[00:01.00]a\n[00:05.00]\n[00:09.00]b", Origin::Server);
        assert_eq!(display_index(&ly, None), None);
        assert_eq!(display_index(&ly, Some(0)), Some(0));
        assert_eq!(display_index(&ly, Some(1)), Some(0));
        assert_eq!(display_index(&ly, Some(2)), Some(2));
        let lead = from_text("[00:01.00]\n[00:05.00]b", Origin::Server);
        assert_eq!(display_index(&lead, Some(0)), None);
    }

    #[test]
    fn server_structured_prefers_synced_and_applies_offset() {
        let list = vec![
            Structured { synced: false, offset_ms: 0, lines: vec![(None, "plain".into())] },
            Structured { synced: true, offset_ms: 100, lines: vec![(Some(2000), "b".into()), (Some(50), "a".into())] },
        ];
        let got = pick_structured(&list).unwrap();
        assert!(got.synced);
        assert_eq!(got.lines, vec![l(0, "a"), l(1900, "b")]);
        let only_plain = pick_structured(&list[..1]).unwrap();
        assert!(!only_plain.synced);
        assert_eq!(pick_structured(&[Structured { synced: true, offset_ms: 0, lines: vec![(Some(1), " ".into())] }]), None);
        // "synced" with a missing start is plain
        let odd = pick_structured(&[Structured { synced: true, offset_ms: 0, lines: vec![(None, "x".into())] }]).unwrap();
        assert!(!odd.synced);
    }

    fn q() -> Query {
        Query { song_id: "so-1".into(), title: "Mr. Brightside".into(), artist: "The Killers".into(), album: Some("Hot Fuss".into()), duration_secs: Some(222) }
    }

    fn rec(name: &str, dur: f64, synced: Option<&str>, plain: Option<&str>) -> LrcRecord {
        LrcRecord { track_name: name.into(), duration: Some(dur), instrumental: false, plain: plain.map(Into::into), synced: synced.map(Into::into) }
    }

    #[test]
    fn record_instrumental_then_synced_then_plain() {
        let mut r = rec("x", 1.0, Some("[00:01.00]hi"), Some("hi"));
        assert!(from_record(&r).unwrap().synced);
        r.synced = Some("".into());
        assert!(!from_record(&r).unwrap().synced);
        r.plain = None;
        assert_eq!(from_record(&r), None);
        r.instrumental = true;
        assert!(from_record(&r).unwrap().instrumental);
    }

    #[test]
    fn search_hit_needs_title_and_duration_and_prefers_synced() {
        let hits = vec![
            rec("Mr Brightside (Live)", 222.0, Some("[00:01.00]live"), None),
            rec("Mr. Brightside", 300.0, Some("[00:01.00]far"), None),
            rec("mr brightside", 223.0, None, Some("plain")),
            rec("Mr. Brightside", 225.0, Some("[00:01.00]synced"), None),
        ];
        let got = best_search_hit(&q(), &hits).unwrap();
        assert!(got.synced);
        assert_eq!(got.lines[0].text, "synced");
        assert!(!best_search_hit(&q(), &hits[2..3]).unwrap().synced);
        assert_eq!(best_search_hit(&q(), &hits[..2]), None);
    }

    /// Scripted answers, and a log of which steps ran.
    struct Fake {
        song_lyrics: bool,
        structured: Result<Vec<Structured>, Transient>,
        legacy: Result<Option<String>, Transient>,
        get: Result<Option<LrcRecord>, Transient>,
        search: Result<Vec<LrcRecord>, Transient>,
        log: Mutex<Vec<&'static str>>,
    }

    impl Fake {
        fn empty() -> Fake {
            Fake { song_lyrics: true, structured: Ok(vec![]), legacy: Ok(None), get: Ok(None), search: Ok(vec![]), log: Mutex::new(vec![]) }
        }
        fn log(&self) -> Vec<&'static str> {
            self.log.lock().unwrap().clone()
        }
        fn note(&self, s: &'static str) {
            self.log.lock().unwrap().push(s);
        }
    }

    impl Fetch for Fake {
        async fn has_song_lyrics(&self) -> bool {
            self.note("ext");
            self.song_lyrics
        }
        async fn structured(&self, _: &str) -> Result<Vec<Structured>, Transient> {
            self.note("structured");
            self.structured.clone()
        }
        async fn legacy(&self, _: &str, _: &str) -> Result<Option<String>, Transient> {
            self.note("legacy");
            self.legacy.clone()
        }
        async fn lrclib_get(&self, _: &Query) -> Result<Option<LrcRecord>, Transient> {
            self.note("get");
            self.get.clone()
        }
        async fn lrclib_search(&self, _: &Query) -> Result<Vec<LrcRecord>, Transient> {
            self.note("search");
            self.search.clone()
        }
    }

    fn run<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    #[test]
    fn chain_server_first_and_stops() {
        let mut f = Fake::empty();
        f.structured = Ok(vec![Structured { synced: true, offset_ms: 0, lines: vec![(Some(0), "hi".into())] }]);
        let got = run(resolve(&f, &q()));
        assert!(matches!(&got, Outcome::Found(x) if x.origin == Origin::Server && x.synced));
        assert_eq!(f.log(), vec!["ext", "structured"]);
    }

    #[test]
    fn chain_skips_structured_without_the_extension() {
        let mut f = Fake::empty();
        f.song_lyrics = false;
        f.legacy = Ok(Some("[00:01.00]old\n[00:02.00]school".into()));
        let got = run(resolve(&f, &q()));
        assert!(matches!(&got, Outcome::Found(x) if x.synced && x.origin == Origin::Server));
        assert_eq!(f.log(), vec!["ext", "legacy"]);
    }

    #[test]
    fn chain_falls_through_to_lrclib_get_then_search() {
        let mut f = Fake::empty();
        f.get = Ok(Some(rec("Mr. Brightside", 222.0, Some("[00:01.00]hi"), None)));
        let got = run(resolve(&f, &q()));
        assert!(matches!(&got, Outcome::Found(x) if x.origin == Origin::Lrclib));
        assert_eq!(f.log(), vec!["ext", "structured", "legacy", "get"]);

        let mut f = Fake::empty();
        f.search = Ok(vec![rec("Mr. Brightside", 223.0, None, Some("words"))]);
        let got = run(resolve(&f, &q()));
        assert!(matches!(&got, Outcome::Found(x) if !x.synced && x.origin == Origin::Lrclib));
        assert_eq!(f.log(), vec!["ext", "structured", "legacy", "get", "search"]);
    }

    #[test]
    fn chain_respects_instrumental_and_empty_records() {
        let mut f = Fake::empty();
        f.get = Ok(Some(LrcRecord { track_name: "x".into(), instrumental: true, ..Default::default() }));
        assert!(matches!(run(resolve(&f, &q())), Outcome::Found(x) if x.instrumental));
        // a record with neither text nor the flag is a miss, and search runs
        let mut f = Fake::empty();
        f.get = Ok(Some(rec("x", 1.0, None, None)));
        assert_eq!(run(resolve(&f, &q())), Outcome::NotFound);
        assert_eq!(f.log().last(), Some(&"search"));
    }

    #[test]
    fn chain_none_vs_failed() {
        assert_eq!(run(resolve(&Fake::empty(), &q())), Outcome::NotFound);
        let mut f = Fake::empty();
        f.get = Err(Transient("offline".into()));
        assert_eq!(run(resolve(&f, &q())), Outcome::Failed("offline".into()));
        // a failing step does not stop later sources from finding something
        let mut f = Fake::empty();
        f.structured = Err(Transient("boom".into()));
        f.legacy = Ok(Some("words".into()));
        assert!(matches!(run(resolve(&f, &q())), Outcome::Found(_)));
    }

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("stereo-lyrics-test-{}-{}", std::process::id(), rand::random::<u32>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn cache_ttls() {
        let found = CacheEntry { at: 1000, lyrics: Some(Lyrics::instrumental(Origin::Server)) };
        assert!(found.is_fresh(1000 + FOUND_TTL_SECS - 1));
        assert!(!found.is_fresh(1000 + FOUND_TTL_SECS));
        let none = CacheEntry { at: 1000, lyrics: None };
        assert!(none.is_fresh(1000 + NONE_TTL_SECS - 1));
        assert!(!none.is_fresh(1000 + NONE_TTL_SECS));
    }

    #[test]
    fn cache_keys_differ_by_account_and_song() {
        let d = Path::new("/x");
        assert_ne!(cache_path(d, "a|u", "so-1"), cache_path(d, "b|u", "so-1"));
        assert_ne!(cache_path(d, "a|u", "so-1"), cache_path(d, "a|u", "so-2"));
        assert_eq!(cache_path(d, "a|u", "so-1"), cache_path(d, "a|u", "so-1"));
    }

    #[test]
    fn load_caches_found_and_none_and_replays_offline() {
        let dir = tmp();
        let path = cache_path(&dir, "acct", "so-1");
        let mut f = Fake::empty();
        f.legacy = Ok(Some("[00:01.00]hello".into()));
        let first = run(load(&f, &q(), &path, 5000));
        assert!(matches!(first, Outcome::Found(_)));
        // offline later: a fresh entry answers without any request
        let offline = Fake { structured: Err(Transient("x".into())), ..Fake::empty() };
        let again = run(load(&offline, &q(), &path, 6000));
        assert_eq!(again, first);
        assert!(offline.log().is_empty());
        // stale and offline: the old lyrics still show
        let mut off2 = Fake::empty();
        off2.get = Err(Transient("down".into()));
        let stale2 = run(load(&off2, &q(), &path, 5000 + FOUND_TTL_SECS + 1));
        assert_eq!(stale2, first);

        let path2 = cache_path(&dir, "acct", "so-2");
        let nothing = Fake::empty();
        assert_eq!(run(load(&nothing, &q(), &path2, 100)), Outcome::NotFound);
        let n = nothing.log().len();
        assert_eq!(run(load(&nothing, &q(), &path2, 100 + 86_400)), Outcome::NotFound);
        assert_eq!(nothing.log().len(), n, "none is cached for days");
        assert_eq!(run(load(&nothing, &q(), &path2, 100 + NONE_TTL_SECS)), Outcome::NotFound);
        assert!(nothing.log().len() > n, "and asked again after the retry delay");

        // a failure is not cached
        let path3 = cache_path(&dir, "acct", "so-3");
        let mut bad = Fake::empty();
        bad.get = Err(Transient("down".into()));
        assert!(matches!(run(load(&bad, &q(), &path3, 1)), Outcome::Failed(_)));
        assert!(read_cache(&path3).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
