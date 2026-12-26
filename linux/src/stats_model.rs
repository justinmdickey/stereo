//! Stats page logic without any GTK: ranges and their names, number formatting, the offline cache, the "not synced yet"
//! overlay, and which state the page is in. Everything here is unit-tested.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::stats_api::{civil_from_days, days_from_civil, Bundle, Coverage, Deck, PlayEvent, Reply, Summary, WrappedList};

// ---------------------------------------------------------------- dates

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i64);

impl Day {
    pub fn ymd(y: i32, m: u32, d: u32) -> Day {
        Day(days_from_civil(y as i64, m, d))
    }
    pub fn parse(s: &str) -> Option<Day> {
        let s = s.get(..10)?;
        let mut it = s.split('-');
        let (y, m, d) = (it.next()?.parse::<i32>().ok()?, it.next()?.parse::<u32>().ok()?, it.next()?.parse::<u32>().ok()?);
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        Some(Day::ymd(y, m, d))
    }
    pub fn parts(self) -> (i32, u32, u32) {
        let (y, m, d) = civil_from_days(self.0);
        (y as i32, m, d)
    }
    pub fn iso(self) -> String {
        let (y, m, d) = self.parts();
        format!("{y:04}-{m:02}-{d:02}")
    }
    /// 0 = Monday.
    pub fn weekday(self) -> u32 {
        (self.0 + 3).rem_euclid(7) as u32
    }
    pub fn plus(self, n: i64) -> Day {
        Day(self.0 + n)
    }
}

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

pub fn month_days(y: i32, m: u32) -> u32 {
    let next = if m == 12 { Day::ymd(y + 1, 1, 1) } else { Day::ymd(y, m + 1, 1) };
    (next.0 - Day::ymd(y, m, 1).0) as u32
}

/// "Nov 8"
pub fn short_date(d: Day) -> String {
    let (_, m, dd) = d.parts();
    format!("{} {dd}", MONTHS_SHORT[m as usize - 1])
}

/// "Dec 5, 2026"
pub fn long_date(d: Day) -> String {
    let (y, _, _) = d.parts();
    format!("{}, {y}", short_date(d))
}

/// The latest play before 5 am, in the same words on Stats, on the Wrapped card and in the Android app: "2:14 AM, Nov 3".
pub fn latest_night(time: &str, day: &str) -> String {
    match Day::parse(day) {
        Some(d) => format!("{time}, {}", short_date(d)),
        None => time.to_string(),
    }
}

/// The dates printed under the chip row: "Nov 8 to Dec 7, 2026"; across a year boundary both carry their year.
pub fn date_span(from: &str, to: &str) -> String {
    let (Some(a), Some(b)) = (Day::parse(from), Day::parse(to)) else { return String::new() };
    if a == b {
        return long_date(a);
    }
    if a.parts().0 == b.parts().0 {
        format!("{} to {}", short_date(a), long_date(b))
    } else {
        format!("{} to {}", long_date(a), long_date(b))
    }
}

// ---------------------------------------------------------------- ranges

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Range {
    Week,
    Month,
    SixMonths,
    Ytd,
    All,
    Year(i32),
    MonthOf(i32, u32),
    Custom(Day, Day),
}

impl Range {
    /// The `range=` value the service takes (a custom range also needs `from` and `to`).
    pub fn key(&self) -> String {
        match self {
            Range::Week => "7d".into(),
            Range::Month => "30d".into(),
            Range::SixMonths => "6m".into(),
            Range::Ytd => "ytd".into(),
            Range::All => "all".into(),
            Range::Year(y) => format!("{y}"),
            Range::MonthOf(y, m) => format!("{y}-{m:02}"),
            Range::Custom(..) => "custom".into(),
        }
    }

    /// What is remembered per device (a custom range keeps its dates).
    pub fn stored(&self) -> String {
        match self {
            Range::Custom(a, b) => format!("custom:{}:{}", a.iso(), b.iso()),
            r => r.key(),
        }
    }

    pub fn from_stored(s: &str) -> Option<Range> {
        match s {
            "7d" => Some(Range::Week),
            "30d" => Some(Range::Month),
            "6m" => Some(Range::SixMonths),
            "ytd" => Some(Range::Ytd),
            "all" => Some(Range::All),
            _ => {
                if let Some(rest) = s.strip_prefix("custom:") {
                    let (a, b) = rest.split_once(':')?;
                    let (a, b) = (Day::parse(a)?, Day::parse(b)?);
                    return (a <= b).then_some(Range::Custom(a, b));
                }
                if s.len() == 4 {
                    return s.parse::<i32>().ok().map(Range::Year);
                }
                if s.len() == 7 && s.as_bytes()[4] == b'-' {
                    let (y, m) = (s[..4].parse::<i32>().ok()?, s[5..].parse::<u32>().ok()?);
                    return (1..=12).contains(&m).then_some(Range::MonthOf(y, m));
                }
                None
            }
        }
    }

    /// Week, Month, Year and All time are the four chips; everything else is "picked" (the calendar chip turns accent).
    pub fn is_picked(&self) -> bool {
        !matches!(self, Range::Week | Range::Month | Range::Ytd | Range::All)
    }

    /// Name for the calendar chip when picked: "Nov 2026", "2024", "Nov 8 to Nov 20", "6 months".
    pub fn picked_name(&self) -> String {
        match self {
            Range::Year(y) => format!("{y}"),
            Range::MonthOf(y, m) => format!("{} {y}", MONTHS_SHORT[*m as usize - 1]),
            Range::SixMonths => "6 months".into(),
            Range::Custom(a, b) => {
                if a.parts().0 == b.parts().0 {
                    format!("{} to {}", short_date(*a), short_date(*b))
                } else {
                    format!("{} to {}", long_date(*a), long_date(*b))
                }
            }
            Range::Week => "Week".into(),
            Range::Month => "Month".into(),
            Range::Ytd => "Year".into(),
            Range::All => "All time".into(),
        }
    }

    /// "Nothing from November yet": the range as a phrase.
    pub fn phrase(&self, today: Day) -> String {
        match self {
            Range::Week => "the last 7 days".into(),
            Range::Month => "the last 30 days".into(),
            Range::SixMonths => "the last 6 months".into(),
            Range::Ytd => "this year".into(),
            Range::All => "all time".into(),
            Range::Year(y) => format!("{y}"),
            Range::MonthOf(y, m) => {
                if *y == today.parts().0 {
                    MONTHS[*m as usize - 1].to_string()
                } else {
                    format!("{} {y}", MONTHS[*m as usize - 1])
                }
            }
            Range::Custom(a, b) => date_span(&a.iso(), &b.iso()),
        }
    }

    /// First and last local day of the ranges the unsynced overlay covers (7d, 30d, a month, a year, ytd, all).
    /// `first` is the first play day for "all".
    pub fn bounds(&self, today: Day, first: Option<Day>) -> Option<(Day, Day)> {
        let (ty, tm, _) = today.parts();
        match self {
            Range::Week => Some((today.plus(-6), today)),
            Range::Month => Some((today.plus(-29), today)),
            Range::Ytd => Some((Day::ymd(ty, 1, 1), today)),
            Range::All => Some((first.unwrap_or(today), today)),
            Range::Year(y) if *y == ty => Some((Day::ymd(*y, 1, 1), Day::ymd(*y, 12, 31))),
            Range::MonthOf(y, m) if *y == ty && *m == tm => Some((Day::ymd(*y, *m, 1), Day::ymd(*y, *m, month_days(*y, *m)))),
            _ => None,
        }
    }

    /// A finished calendar month: the "Monthly recap" button shows on its page.
    pub fn is_finished_month(&self, today: Day) -> Option<(i32, u32)> {
        match self {
            Range::MonthOf(y, m) if (*y, *m) < (today.parts().0, today.parts().1) => Some((*y, *m)),
            _ => None,
        }
    }
}

/// "previous 30 days" for the comparison line, from the range's own length.
pub fn previous_period_words(from: &str, to: &str) -> String {
    match (Day::parse(from), Day::parse(to)) {
        (Some(a), Some(b)) => {
            let n = b.0 - a.0 + 1;
            if n == 1 {
                "previous day".into()
            } else {
                format!("previous {n} days")
            }
        }
        _ => "previous period".into(),
    }
}

// ---------------------------------------------------------------- picker

/// A year or month with no data (before the first play day, or after today) is disabled.
pub fn year_enabled(y: i32, first: Option<Day>, today: Day) -> bool {
    match first {
        Some(f) => y >= f.parts().0 && y <= today.parts().0,
        None => false,
    }
}

pub fn month_enabled(y: i32, m: u32, first: Option<Day>, today: Day) -> bool {
    let Some(f) = first else { return false };
    let (fy, fm, _) = f.parts();
    let (ty, tm, _) = today.parts();
    (y, m) >= (fy, fm) && (y, m) <= (ty, tm)
}

pub fn history_starts_line(first: Option<Day>) -> Option<String> {
    first.map(|d| format!("History starts {}", long_date(d)))
}

// ---------------------------------------------------------------- numbers

/// "4 h 22 min"; under an hour "42 min"; whole hours "4 h".
pub fn fmt_duration_ms(ms: f64) -> String {
    let total_min = (ms.max(0.0) / 60_000.0).round() as i64;
    let (h, m) = (total_min / 60, total_min % 60);
    match (h, m) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

pub fn fmt_minutes(minutes: f64) -> String {
    fmt_duration_ms(minutes * 60_000.0)
}

/// "1 play", "12 plays", "1,204 plays".
pub fn fmt_plays(plays: f64) -> String {
    let n = plays.round() as i64;
    let digits = n.abs().to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{}{grouped} {}", if n < 0 { "-" } else { "" }, if n == 1 { "play" } else { "plays" })
}

pub fn group(n: f64) -> String {
    let t = fmt_plays(n);
    t.rsplit_once(' ').map(|x| x.0.to_string()).unwrap_or(t)
}

/// The line under the hero number. `None` when there is nothing to compare.
pub fn comparison_line(delta_ms: Option<(f64, Option<f64>)>, from: &str, to: &str) -> Option<String> {
    let (change, pct) = delta_ms?;
    let words = previous_period_words(from, to);
    if change.abs() < 30_000.0 {
        return Some(format!("Same as the {words}"));
    }
    let sign = if change > 0.0 { "+" } else { "-" };
    let amount = fmt_duration_ms(change.abs());
    match pct {
        Some(p) if change.abs() >= 30_000.0 => Some(format!("{sign}{amount} ({sign}{}%) vs {words}", p.abs().round() as i64)),
        _ => Some(format!("{sign}{amount} vs {words}")),
    }
}

/// "Updated 2 h ago"; "just now" under a minute; " · offline" when the service could not be reached.
pub fn updated_line(now_secs: i64, generated_at: i64, offline: bool) -> String {
    let age = (now_secs - generated_at).max(0);
    let when = if age < 60 {
        "Updated just now".to_string()
    } else if age < 3600 {
        format!("Updated {} min ago", age / 60)
    } else if age < 86_400 {
        format!("Updated {} h ago", age / 3600)
    } else {
        let d = age / 86_400;
        format!("Updated {d} {} ago", if d == 1 { "day" } else { "days" })
    };
    if offline {
        format!("{when} · offline")
    } else {
        when
    }
}

pub fn unsynced_line(n: usize) -> Option<String> {
    (n > 0).then(|| format!("{n} {} not synced yet", if n == 1 { "play" } else { "plays" }))
}

// ---------------------------------------------------------------- rank change

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RankChange {
    New,
    Same,
    Up(i64),
    Down(i64),
}

/// `None` when the previous period has no data at all (nothing to compare against).
pub fn rank_change(rank: Option<i64>, previous: Option<i64>, has_previous: bool) -> Option<RankChange> {
    if !has_previous {
        return None;
    }
    let (r, p) = (rank?, previous);
    Some(match p {
        None => RankChange::New,
        Some(p) if p == r => RankChange::Same,
        Some(p) if p > r => RankChange::Up(p - r),
        Some(p) => RankChange::Down(r - p),
    })
}

pub fn rank_change_text(c: RankChange) -> String {
    match c {
        RankChange::New => "New".into(),
        RankChange::Same => "\u{2013} Same".into(),
        RankChange::Up(n) => format!("\u{2191} Up {n}"),
        RankChange::Down(n) => format!("\u{2193} Down {n}"),
    }
}

/// Bar width as a share of the first row's value.
pub fn bar_fraction(value: f64, first: f64) -> f64 {
    if first <= 0.0 {
        0.0
    } else {
        (value / first).clamp(0.0, 1.0)
    }
}

// ---------------------------------------------------------------- activity labels

/// Axis label under bar `i` of `n`. Day series: weekday initials up to 7 bars, else the day of month every 7th bar;
/// week series: "Nov 3" every few bars; month series: the month's first letter, "Nov" on the January/last ones.
pub fn activity_label(gran: &str, key: &str, i: usize, n: usize) -> Option<String> {
    let d = Day::parse(key)?;
    match gran {
        "day" if n <= 7 => Some(["M", "T", "W", "T", "F", "S", "S"][d.weekday() as usize].to_string()),
        "day" => (i % 7 == 0 || i == n - 1 && i % 7 >= 4).then(|| short_date(d)),
        "week" => (i % 4 == 0).then(|| short_date(d)),
        _ => {
            let m = d.parts().1;
            if n <= 12 {
                Some(MONTHS_SHORT[m as usize - 1].chars().next().unwrap().to_string())
            } else {
                (m == 1 || i == 0).then(|| format!("{}", d.parts().0))
            }
        }
    }
}

/// Month keys ("2026-11") come as "yyyy-mm" in month series; the day parser needs a day.
pub fn normalize_bucket_key(key: &str) -> String {
    if key.len() == 7 {
        format!("{key}-01")
    } else {
        key.to_string()
    }
}

// ---------------------------------------------------------------- unsynced overlay

/// Added to a cached summary's plays and minutes: the plays still in the outbox.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Overlay {
    pub plays: f64,
    pub ms: f64,
    /// How many outbox events fell in the range (they show as "N plays not synced yet").
    pub events: usize,
}

/// Local day of an event: its UTC `started_at` shifted by its own `tz_offset_min`.
pub fn event_local_day(ev: &PlayEvent) -> Option<Day> {
    let s = &ev.started_at;
    let day = Day::parse(s)?;
    let (h, m, sec) = (s.get(11..13)?.parse::<i64>().ok()?, s.get(14..16)?.parse::<i64>().ok()?, s.get(17..19)?.parse::<i64>().ok()?);
    let secs = day.0 * 86_400 + h * 3600 + m * 60 + sec + ev.tz_offset_min as i64 * 60;
    Some(Day(secs.div_euclid(86_400)))
}

/// Counts the outbox events in `range`: counted ones add a play, every one adds its minutes. Only the ranges whose
/// bounds include today (7d, 30d, the current month and year, ytd, all) take an overlay.
pub fn overlay(range: &Range, events: &[PlayEvent], today: Day, first: Option<Day>) -> Overlay {
    let Some((a, b)) = range.bounds(today, first) else { return Overlay::default() };
    let mut o = Overlay::default();
    for ev in events {
        let Some(d) = event_local_day(ev) else { continue };
        // "all" starts at the first play day, but an unsynced play may be older than the server's first day.
        let from = if matches!(range, Range::All) { Day(i64::MIN) } else { a };
        if d < from || d > b {
            continue;
        }
        o.events += 1;
        o.ms += ev.ms_played as f64;
        if crate::listen::is_counted(ev.ms_played, ev.duration_ms) {
            o.plays += 1.0;
        }
    }
    o
}

// ---------------------------------------------------------------- page state

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageState {
    /// No plays at all: "Play something and your stats start here."
    NoPlays,
    /// Fewer than 7 days of history.
    Early,
    /// The range is entirely before the history starts: "Nothing from November yet".
    BeforeHistory,
    /// History exists but the range is quiet.
    Quiet,
    Normal,
}

pub fn page_state(cov: Option<&Coverage>, s: &Summary) -> PageState {
    let has_history = s.history_starts.is_some() || cov.is_some_and(|c| c.first_play_day.is_some());
    if !has_history && cov.is_some_and(|c| c.first_play_day.is_none()) || (!has_history && s.empty) {
        return PageState::NoPlays;
    }
    if s.empty {
        let hs = s.history_starts.as_deref().or(cov.and_then(|c| c.first_play_day.as_deref())).and_then(Day::parse);
        let (from, to) = (Day::parse(&s.from), Day::parse(&s.to));
        return match (hs, from, to) {
            (Some(h), _, Some(t)) if t < h => PageState::BeforeHistory,
            _ => PageState::Quiet,
        };
    }
    if s.early {
        PageState::Early
    } else {
        PageState::Normal
    }
}

/// The note under the chips while history is young, and the import state line.
pub fn import_state_line(cov: Option<&Coverage>, own_only: bool) -> String {
    match cov {
        _ if own_only => "Spotify history: off".into(),
        Some(c) if c.spotify == "imported" => match c.spotify_last_run {
            Some(t) => format!("Spotify history: imported {}", long_date(Day((t as i64).div_euclid(86_400)))),
            None => "Spotify history: imported".into(),
        },
        _ => "Spotify history: waiting for the export".into(),
    }
}

fn imported(cov: Option<&Coverage>) -> bool {
    cov.is_some_and(|c| c.spotify == "imported")
}

/// Under "Your history starts on ...". Nothing when the history is the imported one: its start was not Stereo's.
pub fn early_line(cov: Option<&Coverage>, own_only: bool) -> Option<&'static str> {
    if own_only {
        Some("Stereo started counting then.")
    } else if imported(cov) {
        None
    } else {
        Some("Stereo counts what you play from that day. Older listening comes from the Spotify history, once it is imported.")
    }
}

/// Why a range before `day`, the first one with a play, is empty.
pub fn before_history_line(cov: Option<&Coverage>, own_only: bool, day: &str) -> String {
    if own_only {
        format!("Stereo started counting on {day}.")
    } else if imported(cov) {
        format!("Your history starts on {day}.")
    } else {
        format!("Stereo counts from {day}. Older listening comes from the Spotify history.")
    }
}

/// The last line of the page: who counted.
pub fn source_line(cov: Option<&Coverage>, own_only: bool) -> String {
    match cov {
        None => String::new(),
        Some(_) if own_only => "Counted by Stereo. Your Spotify history is off.".into(),
        Some(_) if imported(cov) => "Counted by Stereo since its history starts. Older listening comes from your Spotify history.".into(),
        Some(_) => "Counted by Stereo. Your Spotify history is not imported yet.".into(),
    }
}

/// Seconds until a failed refresh is tried again: after 20 s, 1 min and 5 min, while the failure can pass (no answer, or a 5xx).
pub fn retry_wait(failures: usize, e: &crate::api::Error) -> Option<u32> {
    let can_pass = matches!(e, crate::api::Error::Http(m) if !m.starts_with("HTTP 4"));
    [20, 60, 300].get(failures).copied().filter(|_| can_pass)
}

/// "Your 2026 Wrapped is ready" from Dec 1 to Jan 15 when that year's deck is ready.
pub fn wrapped_banner(today: Day, list: Option<&WrappedList>) -> Option<(i32, String)> {
    let (y, m, d) = today.parts();
    let year = match (m, d) {
        (12, _) => y,
        (1, d) if d <= 15 => y - 1,
        _ => return None,
    };
    let ready = list?.years.iter().any(|w| w.year == year as i64 && w.ready);
    ready.then(|| (year, format!("Your {year} Wrapped is ready")))
}

/// The year the header pill offers (while a year is ready and current, or just ended).
pub fn wrapped_pill_year(today: Day, list: Option<&WrappedList>) -> Option<i32> {
    wrapped_banner(today, list).map(|b| b.0).or_else(|| {
        let l = list?;
        l.years.iter().rev().find(|w| w.current && w.ready).map(|w| w.year as i32)
    })
}

// ---------------------------------------------------------------- the offline cache

/// `stats-bundle.json`: the last bundle body (it has an `etag`), when it was fetched and last checked, plus the
/// coverage, the Wrapped listing and viewed decks (so they open offline).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StatsCache {
    /// Account key; a cache from another account is ignored.
    pub account: String,
    pub bundle: Option<Value>,
    pub fetched_at: i64,
    pub checked_at: i64,
    pub coverage: Option<Coverage>,
    pub coverage_at: i64,
    pub wrapped_list: Option<WrappedList>,
    pub decks: HashMap<String, Deck>,
}

/// One file with the Spotify history and one without, so the numbers of one setting never show under the other.
pub fn cache_path(own_only: bool) -> PathBuf {
    let name = if own_only { "stats-bundle-own.json" } else { "stats-bundle.json" };
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("stereo").join(name)
}

impl StatsCache {
    pub fn load(path: &Path, account: &str) -> StatsCache {
        let c: StatsCache = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if c.account == account {
            c
        } else {
            StatsCache { account: account.to_string(), ..Default::default() }
        }
    }

    pub fn save(&self, path: &Path) {
        if let Ok(json) = serde_json::to_vec(self) {
            crate::config::write_atomic(path, &json);
        }
    }

    pub fn etag(&self) -> Option<String> {
        self.bundle.as_ref()?.get("etag")?.as_str().map(str::to_string)
    }

    /// The parsed bundle (cheap enough to do once per page open).
    pub fn parsed(&self) -> Option<Bundle> {
        serde_json::from_value(self.bundle.clone()?).ok()
    }

    /// Applies the answer of `GET bundle?have=<etag>`: 304 keeps the body and bumps the "checked" time; 200 replaces it.
    pub fn apply(&mut self, reply: Reply<(String, Bundle)>, now: i64) {
        match reply {
            Reply::NotModified => self.checked_at = now,
            Reply::Fresh((body, _)) => {
                self.bundle = serde_json::from_str(&body).ok();
                self.fetched_at = now;
                self.checked_at = now;
            }
        }
    }

    /// The day the bundle was last refreshed in the background (at most once a day).
    pub fn background_due(&self, now: i64) -> bool {
        self.bundle.is_none() || now - self.checked_at >= 86_400
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Day {
        Day::parse(s).unwrap()
    }

    #[test]
    fn latest_night_reads_like_android() {
        assert_eq!(latest_night("2:14 AM", "2026-11-03"), "2:14 AM, Nov 3");
        assert_eq!(latest_night("2:14 AM", ""), "2:14 AM");
    }

    #[test]
    fn labels_and_picked_names() {
        assert_eq!(Range::Week.key(), "7d");
        assert_eq!(Range::Month.key(), "30d");
        assert_eq!(Range::Ytd.key(), "ytd");
        assert_eq!(Range::All.key(), "all");
        assert_eq!(Range::MonthOf(2026, 11).key(), "2026-11");
        assert_eq!(Range::MonthOf(2026, 11).picked_name(), "Nov 2026");
        assert_eq!(Range::Year(2024).picked_name(), "2024");
        assert_eq!(Range::Custom(d("2026-11-08"), d("2026-11-20")).picked_name(), "Nov 8 to Nov 20");
        assert_eq!(Range::Custom(d("2025-12-30"), d("2026-01-03")).picked_name(), "Dec 30, 2025 to Jan 3, 2026");
        assert!(!Range::Week.is_picked() && !Range::Ytd.is_picked() && Range::MonthOf(2026, 11).is_picked() && Range::Year(2025).is_picked());
        assert_eq!(Range::MonthOf(2026, 11).phrase(d("2026-12-07")), "November");
        assert_eq!(Range::MonthOf(2025, 11).phrase(d("2026-12-07")), "November 2025");
        for r in [Range::Week, Range::Month, Range::SixMonths, Range::Ytd, Range::All, Range::Year(2025), Range::MonthOf(2026, 3), Range::Custom(d("2026-01-01"), d("2026-02-01"))] {
            assert_eq!(Range::from_stored(&r.stored()), Some(r));
        }
        assert_eq!(Range::from_stored("bogus"), None);
        assert_eq!(Range::from_stored("2026-13"), None);
    }

    #[test]
    fn exact_dates_under_the_chips() {
        assert_eq!(date_span("2026-11-08", "2026-12-07"), "Nov 8 to Dec 7, 2026");
        assert_eq!(date_span("2025-12-20", "2026-01-03"), "Dec 20, 2025 to Jan 3, 2026");
        assert_eq!(date_span("2026-12-07", "2026-12-07"), "Dec 7, 2026");
    }

    #[test]
    fn duration_format() {
        assert_eq!(fmt_duration_ms(4.0 * 3_600_000.0 + 22.0 * 60_000.0), "4 h 22 min");
        assert_eq!(fmt_duration_ms(42.0 * 60_000.0), "42 min");
        assert_eq!(fmt_duration_ms(0.0), "0 min");
        assert_eq!(fmt_duration_ms(2.0 * 3_600_000.0), "2 h");
        assert_eq!(fmt_duration_ms(59.6 * 60_000.0), "1 h");
        assert_eq!(fmt_minutes(262.0), "4 h 22 min");
        assert_eq!(fmt_plays(1.0), "1 play");
        assert_eq!(fmt_plays(80.0), "80 plays");
        assert_eq!(fmt_plays(1204.0), "1,204 plays");
    }

    #[test]
    fn previous_period_wording_and_comparison() {
        assert_eq!(previous_period_words("2026-11-08", "2026-12-07"), "previous 30 days");
        assert_eq!(previous_period_words("2026-12-01", "2026-12-07"), "previous 7 days");
        assert_eq!(previous_period_words("2026-12-07", "2026-12-07"), "previous day");
        let up = comparison_line(Some((72.0 * 60_000.0, None)), "2026-11-08", "2026-12-07").unwrap();
        assert_eq!(up, "+1 h 12 min vs previous 30 days");
        let down = comparison_line(Some((-72.0 * 60_000.0, Some(-18.4))), "2026-11-08", "2026-12-07").unwrap();
        assert_eq!(down, "-1 h 12 min (-18%) vs previous 30 days");
        assert_eq!(comparison_line(None, "2026-11-08", "2026-12-07"), None);
        assert_eq!(comparison_line(Some((0.0, Some(0.0))), "2026-12-01", "2026-12-07").unwrap(), "Same as the previous 7 days");
    }

    #[test]
    fn disabled_years_and_months() {
        let first = Some(d("2026-12-05"));
        let today = d("2026-12-07");
        assert!(year_enabled(2026, first, today) && !year_enabled(2025, first, today) && !year_enabled(2027, first, today));
        assert!(month_enabled(2026, 12, first, today));
        assert!(!month_enabled(2026, 11, first, today), "before the history");
        assert!(!month_enabled(2027, 1, first, today), "after today");
        let first = Some(d("2019-03-10"));
        assert!(month_enabled(2019, 3, first, today) && !month_enabled(2019, 2, first, today) && month_enabled(2025, 7, first, today));
        assert!(!month_enabled(2026, 12, None, today));
        assert_eq!(history_starts_line(Some(d("2026-12-05"))).unwrap(), "History starts Dec 5, 2026");
    }

    #[test]
    fn updated_line_wording() {
        assert_eq!(updated_line(1000, 990, false), "Updated just now");
        assert_eq!(updated_line(10_000, 10_000 - 7200, false), "Updated 2 h ago");
        assert_eq!(updated_line(10_000, 10_000 - 7200, true), "Updated 2 h ago · offline");
        assert_eq!(updated_line(100_000, 100_000 - 300, false), "Updated 5 min ago");
        assert_eq!(unsynced_line(0), None);
        assert_eq!(unsynced_line(3).unwrap(), "3 plays not synced yet");
        assert_eq!(unsynced_line(1).unwrap(), "1 play not synced yet");
    }

    #[test]
    fn rank_change_in_words() {
        assert_eq!(rank_change(Some(1), None, true), Some(RankChange::New));
        assert_eq!(rank_change(Some(1), None, false), None, "no previous period at all");
        assert_eq!(rank_change(Some(3), Some(3), true), Some(RankChange::Same));
        assert_eq!(rank_change(Some(1), Some(3), true), Some(RankChange::Up(2)));
        assert_eq!(rank_change(Some(5), Some(2), true), Some(RankChange::Down(3)));
        assert_eq!(rank_change_text(RankChange::Up(2)), "\u{2191} Up 2");
        assert_eq!(rank_change_text(RankChange::Down(3)), "\u{2193} Down 3");
        assert_eq!(rank_change_text(RankChange::New), "New");
        assert_eq!(bar_fraction(5.0, 10.0), 0.5);
        assert_eq!(bar_fraction(5.0, 0.0), 0.0);
    }

    fn ev(started: &str, tz: i32, ms: u64, dur: Option<u64>) -> PlayEvent {
        PlayEvent { id: started.into(), track_id: "t".into(), started_at: started.into(), tz_offset_min: tz, ms_played: ms, duration_ms: dur, client: "c".into(), app_version: "v".into(), ..Default::default() }
    }

    #[test]
    fn overlay_counts_plays_and_minutes_in_range() {
        let today = d("2026-12-07");
        let events = vec![
            ev("2026-12-07T10:00:00Z", 0, 200_000, Some(200_000)), // counted
            ev("2026-12-07T10:05:00Z", 0, 10_000, Some(200_000)),  // a skip: minutes only
            ev("2026-12-06T23:30:00Z", 120, 90_000, Some(200_000)), // local day is the 7th (+2 h)
            ev("2026-11-01T10:00:00Z", 0, 60_000, Some(200_000)),  // outside 7d and 30d? (Nov 1 is 36 days back)
        ];
        let w = overlay(&Range::Week, &events, today, None);
        assert_eq!((w.plays, w.ms, w.events), (2.0, 300_000.0, 3));
        let m = overlay(&Range::Month, &events, today, None);
        assert_eq!(m.events, 3);
        let this_month = overlay(&Range::MonthOf(2026, 12), &events, today, None);
        assert_eq!(this_month.plays, 2.0);
        let ytd = overlay(&Range::Ytd, &events, today, None);
        assert_eq!(ytd.events, 4);
        let all = overlay(&Range::All, &events, today, Some(d("2026-12-05")));
        assert_eq!(all.events, 4, "an unsynced play older than the server's first day still counts");
        // other ranges take no overlay
        assert_eq!(overlay(&Range::MonthOf(2026, 11), &events, today, None), Overlay::default());
        assert_eq!(overlay(&Range::Year(2025), &events, today, None), Overlay::default());
        assert_eq!(overlay(&Range::Custom(d("2026-12-01"), d("2026-12-07")), &events, today, None), Overlay::default());
        assert!(overlay(&Range::Year(2026), &events, today, None).events == 4);
    }

    #[test]
    fn local_day_uses_the_events_own_offset() {
        assert_eq!(event_local_day(&ev("2026-12-07T23:30:00Z", 120, 1, None)).unwrap().iso(), "2026-12-08");
        assert_eq!(event_local_day(&ev("2026-12-07T01:30:00Z", -300, 1, None)).unwrap().iso(), "2026-12-06");
        assert_eq!(event_local_day(&ev("2026-12-07T01:30:00Z", -210, 1, None)).unwrap().iso(), "2026-12-06");
    }

    fn summary(empty: bool, early: bool, history: Option<&str>, from: &str, to: &str) -> Summary {
        Summary { empty, early, history_starts: history.map(Into::into), from: from.into(), to: to.into(), ..Default::default() }
    }

    #[test]
    fn page_states() {
        let cov = Coverage { first_play_day: Some("2026-12-05".into()), ..Default::default() };
        assert_eq!(page_state(Some(&cov), &summary(false, true, Some("2026-12-05"), "2026-12-01", "2026-12-07")), PageState::Early);
        assert_eq!(page_state(Some(&cov), &summary(false, false, Some("2026-12-05"), "2026-12-01", "2026-12-07")), PageState::Normal);
        assert_eq!(page_state(Some(&cov), &summary(true, true, Some("2026-12-05"), "2026-11-01", "2026-11-30")), PageState::BeforeHistory);
        assert_eq!(page_state(Some(&cov), &summary(true, false, Some("2026-01-05"), "2026-11-01", "2026-11-30")), PageState::Quiet);
        let none = Coverage::default();
        assert_eq!(page_state(Some(&none), &summary(true, true, None, "2026-12-01", "2026-12-07")), PageState::NoPlays);
        assert_eq!(page_state(None, &summary(true, true, None, "2026-12-01", "2026-12-07")), PageState::NoPlays);
    }

    #[test]
    fn wrapped_banner_window() {
        let list = WrappedList { years: vec![crate::stats_api::WrappedYear { year: 2026, ready: true, current: true, ..Default::default() }], ..Default::default() };
        assert_eq!(wrapped_banner(d("2026-12-01"), Some(&list)).unwrap().1, "Your 2026 Wrapped is ready");
        assert_eq!(wrapped_banner(d("2027-01-15"), Some(&list)).unwrap().0, 2026);
        assert!(wrapped_banner(d("2027-01-16"), Some(&list)).is_none());
        assert!(wrapped_banner(d("2026-11-30"), Some(&list)).is_none());
        assert!(wrapped_banner(d("2026-12-10"), None).is_none());
        assert_eq!(wrapped_pill_year(d("2026-12-10"), Some(&list)), Some(2026));
    }

    #[test]
    fn finished_month_gets_a_recap() {
        let today = d("2026-12-07");
        assert_eq!(Range::MonthOf(2026, 11).is_finished_month(today), Some((2026, 11)));
        assert_eq!(Range::MonthOf(2026, 12).is_finished_month(today), None);
        assert_eq!(Range::Week.is_finished_month(today), None);
    }

    #[test]
    fn activity_labels_by_granularity() {
        assert_eq!(activity_label("day", "2026-12-07", 6, 7).unwrap(), "M"); // 2026-12-07 is a Monday
        assert_eq!(activity_label("day", "2026-12-08", 0, 7).unwrap(), "T");
        assert_eq!(activity_label("day", "2026-11-08", 0, 30).unwrap(), "Nov 8");
        assert_eq!(activity_label("day", "2026-11-09", 1, 30), None);
        assert_eq!(activity_label("week", "2026-11-02", 0, 26).unwrap(), "Nov 2");
        assert_eq!(activity_label("month", &normalize_bucket_key("2026-11"), 10, 12).unwrap(), "N");
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stereo-statscache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("stats-bundle.json")
    }

    fn bundle_body(etag: &str, generated: i64) -> String {
        format!(r#"{{"etag":"{etag}","generated_at":{generated},"ranges":{{"30d":{{"range":"30d","from":"2026-11-08","to":"2026-12-07","totals":{{"ms":3600000,"plays":12}}}}}}}}"#)
    }

    #[test]
    fn bundle_cache_replaces_on_200_and_keeps_on_304() {
        let path = tmp("bundle");
        let mut c = StatsCache::load(&path, "srv|me");
        assert!(c.etag().is_none() && c.parsed().is_none() && c.background_due(100));
        let body = bundle_body("abc123", 1000);
        let parsed: Bundle = serde_json::from_str(&body).unwrap();
        c.apply(Reply::Fresh((body, parsed)), 2000);
        c.save(&path);
        // reloaded from disk: the same etag is offered back as `have`
        let mut c = StatsCache::load(&path, "srv|me");
        assert_eq!(c.etag().as_deref(), Some("abc123"));
        assert_eq!((c.fetched_at, c.checked_at), (2000, 2000));
        assert_eq!(c.parsed().unwrap().ranges["30d"].totals.plays, 12.0);
        // 304: the body stays, "checked" moves
        c.apply(Reply::NotModified, 9000);
        assert_eq!((c.etag().as_deref(), c.fetched_at, c.checked_at), (Some("abc123"), 2000, 9000));
        assert!(!c.background_due(9000 + 3600) && c.background_due(9000 + 86_400));
        // a new body replaces it
        let body = bundle_body("def456", 9500);
        let parsed: Bundle = serde_json::from_str(&body).unwrap();
        c.apply(Reply::Fresh((body, parsed)), 9600);
        assert_eq!(c.etag().as_deref(), Some("def456"));
        // another account never sees it
        assert!(StatsCache::load(&path, "srv|other").etag().is_none());
    }

    #[test]
    fn cache_holds_coverage_wrapped_and_decks() {
        let path = tmp("misc");
        let mut c = StatsCache::load(&path, "a");
        c.coverage = Some(Coverage { first_play_day: Some("2026-12-05".into()), ..Default::default() });
        c.wrapped_list = Some(WrappedList { current_year_ready: true, ..Default::default() });
        c.decks.insert("2026".into(), Deck { period: "2026".into(), ready: true, ..Default::default() });
        c.save(&path);
        let c = StatsCache::load(&path, "a");
        assert!(c.coverage.is_some() && c.wrapped_list.unwrap().current_year_ready && c.decks["2026"].ready);
    }

    #[test]
    fn import_state_line_wording() {
        assert_eq!(import_state_line(None, false), "Spotify history: waiting for the export");
        let c = Coverage { spotify: "imported".into(), spotify_last_run: Some(1_796_679_972.0), ..Default::default() };
        assert_eq!(import_state_line(Some(&c), false), "Spotify history: imported Dec 7, 2026");
        assert_eq!(import_state_line(Some(&c), true), "Spotify history: off");
    }

    #[test]
    fn lines_about_the_spotify_history_are_true_with_and_without_it() {
        let none = Coverage { spotify: "none".into(), ..Default::default() };
        let c = Coverage { spotify: "imported".into(), ..Default::default() };
        assert_eq!(source_line(Some(&c), true), "Counted by Stereo. Your Spotify history is off.");
        assert!(source_line(Some(&c), false).contains("comes from your Spotify history"));
        assert!(source_line(Some(&none), false).contains("not imported yet"));
        assert_eq!(before_history_line(Some(&c), true, "Dec 5, 2026"), "Stereo started counting on Dec 5, 2026.");
        assert_eq!(before_history_line(Some(&c), false, "Aug 15, 2013"), "Your history starts on Aug 15, 2013.");
        assert!(before_history_line(None, false, "Dec 5, 2026").ends_with("Older listening comes from the Spotify history."));
        assert_eq!(early_line(Some(&c), true), Some("Stereo started counting then."));
        assert_eq!(early_line(Some(&c), false), None);
    }

    #[test]
    fn a_failed_refresh_is_tried_again_soon_while_it_can_help() {
        use crate::api::Error;
        let timeout = Error::Http("The server took too long to answer".into());
        assert_eq!((0..4).map(|n| retry_wait(n, &timeout)).collect::<Vec<_>>(), [Some(20), Some(60), Some(300), None]);
        assert_eq!(retry_wait(0, &Error::Http("HTTP 503".into())), Some(20));
        assert_eq!(retry_wait(0, &Error::Http("HTTP 401".into())), None);
        assert_eq!(retry_wait(0, &Error::SpotifyIncluded), None);
    }

    #[test]
    fn the_setting_works_only_where_the_service_offers_it() {
        let mut c = crate::config::Config::default();
        assert!(c.includes_spotify() && !c.stats_own_only("a"));
        c.stats_spotify = Some(false);
        assert!(!c.stats_own_only("a"), "not offered");
        c.stats_switch_for = Some("a".into());
        assert!(c.stats_own_only("a") && !c.stats_own_only("b"));
        assert_ne!(cache_path(true), cache_path(false));
    }
}
