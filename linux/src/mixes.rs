//! Mixes: the port of Android's `MixRecipes` + `MixRepository` (same recipes, same ids, names, descriptions and
//! colours). Plain functions over songs the repository already fetched; everything that looks random is seeded, so
//! the same day gives the same mix. "Played" data is Navidrome's per-user `playCount` / `played`.
//!
//! One difference from Android, on purpose: the shuffle is a SplitMix64 Fisher-Yates, not Kotlin's `Random`, so a
//! given day's mix has the same *shape* on both apps (recipes, sources, sizes) but not the same songs.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::api::{Album, Client, Error, Result, Song};
use crate::daily_genres::{self, DailyPick};
use crate::genre_clean::Store;

pub const MAX: usize = 50;
/// Most raw tags one genre mix asks Navidrome for.
const MAX_TAGS: usize = 4;
const DAY_MS: i64 = 86_400_000;
/// "Not played in a while" for Rediscover.
pub const STALE_DAYS: i64 = 183;

/// A song in a generated mix, with the one-line reason it is there ("★ starred", "last played 14 months ago").
#[derive(Debug, Clone, PartialEq)]
pub struct MixSong {
    pub song: Song,
    pub why: String,
}

/// A cover colour pair as 0xRRGGBB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swatch {
    pub bg: u32,
    pub fg: u32,
}

/// The mockups' tile colours (Android `Swatches.palette`).
pub const PALETTE: [Swatch; 10] = [
    Swatch { bg: 0x1E2A38, fg: 0x3A5270 },
    Swatch { bg: 0x3A2F14, fg: 0x7A6224 },
    Swatch { bg: 0x3B2A1E, fg: 0x7A5232 },
    Swatch { bg: 0x2A1616, fg: 0x5E2C2C },
    Swatch { bg: 0x2B1A33, fg: 0x5A3470 },
    Swatch { bg: 0x1F2B12, fg: 0x3E5A1E },
    Swatch { bg: 0x2E2410, fg: 0x5C4818 },
    Swatch { bg: 0x14262A, fg: 0x285058 },
    Swatch { bg: 0x331A14, fg: 0x6E3424 },
    Swatch { bg: 0x1C1C2E, fg: 0x383862 },
];

/// Kotlin's `String.hashCode()` (UTF-16 code units, 31x + c, wrapping i32), so a key maps to the same colours as on Android.
pub fn java_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

pub fn swatch_for_key(key: &str) -> Swatch {
    PALETTE[((java_hash(&key.to_lowercase()) & i32::MAX) as usize) % PALETTE.len()]
}

/// Seed for one mix on one day. `regen` bumps with every "New mix" (Android `MixRecipes.seed`).
pub fn seed(epoch_day: i64, mix_id: &str, regen: u32) -> u64 {
    (epoch_day.wrapping_mul(1_000_003) as u64)
        .wrapping_add(((java_hash(mix_id) as u32) as u64).wrapping_mul(31))
        .wrapping_add((regen as u64).wrapping_mul(7_919))
}

/// SplitMix64: tiny, seedable, good enough to shuffle a playlist.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

pub fn shuffled<T>(mut v: Vec<T>, seed: u64) -> Vec<T> {
    let mut rng = Rng::new(seed);
    for i in (1..v.len()).rev() {
        v.swap(i, rng.below(i + 1));
    }
    v
}

fn pick<T>(v: Vec<T>, n: usize, seed: u64) -> Vec<T> {
    shuffled(v, seed).into_iter().take(n).collect()
}

fn distinct_by_id(songs: &[Song]) -> Vec<Song> {
    let mut seen = HashSet::new();
    songs.iter().filter(|s| seen.insert(s.id.clone())).cloned().collect()
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Navidrome sends a zero time ("0001-01-01...") for "never"; that and garbage are `None`.
pub fn parse_millis(iso: Option<&str>) -> Option<i64> {
    let s = iso?;
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let (y, m, day): (i64, i64, i64) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return None;
    }
    // time: hh:mm:ss[.fraction](Z | +hh:mm | -hh:mm)
    let split = time.find(|c| c == 'Z' || c == '+' || c == '-').unwrap_or(time.len());
    let (clock, zone) = time.split_at(split);
    let mut t = clock.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let mi: i64 = t.next()?.parse().ok()?;
    let sec_part = t.next().unwrap_or("0");
    let (sec, frac) = sec_part.split_once('.').unwrap_or((sec_part, "0"));
    let sec: i64 = sec.parse().ok()?;
    let ms: i64 = format!("{frac:0<3}")[..3].parse().ok()?;
    let offset_min = match zone {
        "" | "Z" => 0,
        z => {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let (oh, om) = z[1..].split_once(':')?;
            sign * (oh.parse::<i64>().ok()? * 60 + om.parse::<i64>().ok()?)
        }
    };
    let total = days_from_civil(y, m, day) * DAY_MS + ((h * 60 + mi - offset_min) * 60 + sec) * 1000 + ms;
    (total > 0).then_some(total)
}

fn play_count(s: &Song) -> u32 {
    s.play_count.unwrap_or(0)
}

fn unplayed(s: &Song) -> bool {
    play_count(s) == 0
}

fn last_played(s: &Song) -> Option<i64> {
    parse_millis(s.played.as_deref())
}

/// "last played 3 weeks ago", "... 14 months ago", "... 2 years ago".
pub fn played_ago(now_ms: i64, played_ms: i64) -> String {
    let days = ((now_ms - played_ms) / DAY_MS).max(0);
    let months = days / 30;
    let text = if days < 1 {
        "today".to_string()
    } else if days < 14 {
        format!("{days} days ago")
    } else if days < 60 {
        format!("{} weeks ago", days / 7)
    } else if months < 24 {
        format!("{months} months ago")
    } else {
        format!("{} years ago", days / 365)
    };
    format!("last played {text}")
}

pub fn plays(n: u32) -> String {
    if n == 1 { "1 play".into() } else { format!("{n} plays") }
}

fn starred_why(n: u32) -> String {
    if n > 0 { format!("★ starred, {}", plays(n)) } else { "★ starred".into() }
}

/// Rediscover: favourites, plus songs from the albums you play most that you have not played for six months or more.
pub fn rediscover(starred: &[Song], frequent_songs: &[Song], now_ms: i64, seed: u64) -> Vec<MixSong> {
    let mut out: Vec<MixSong> = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    for s in starred {
        if ids.insert(s.id.clone()) {
            out.push(MixSong { song: s.clone(), why: starred_why(play_count(s)) });
        }
    }
    for s in frequent_songs {
        if ids.contains(&s.id) {
            continue;
        }
        let n = play_count(s);
        let last = last_played(s);
        let stale = last.map(|l| now_ms - l >= STALE_DAYS * DAY_MS).unwrap_or(false);
        // Well-played but no timestamp at all also counts as gone quiet.
        if n > 0 && (stale || (last.is_none() && n >= 3)) {
            ids.insert(s.id.clone());
            let why = match last {
                Some(l) => played_ago(now_ms, l),
                None => format!("{}, then nothing", plays(n)),
            };
            out.push(MixSong { song: s.clone(), why });
        }
    }
    pick(out, MAX, seed)
}

fn never_played(songs: &[Song], seed: u64) -> Vec<MixSong> {
    let v: Vec<Song> = distinct_by_id(songs).into_iter().filter(unplayed).collect();
    pick(v, MAX, seed).into_iter().map(|song| MixSong { song, why: "never played".into() }).collect()
}

/// Deep cuts: songs nobody played yet, from the albums of artists you play a lot.
pub fn deep_cuts(artist_songs: &[Song], seed: u64) -> Vec<MixSong> {
    never_played(artist_songs, seed)
}

/// New to you: songs on the newest albums that you have not played.
pub fn new_to_you(newest_songs: &[Song], seed: u64) -> Vec<MixSong> {
    never_played(newest_songs, seed)
}

/// On repeat: the most played songs of the albums you play now, most plays first. Ties break by the seed.
pub fn on_repeat(songs: &[Song], seed: u64, max: usize) -> Vec<MixSong> {
    let v: Vec<Song> = distinct_by_id(songs).into_iter().filter(|s| play_count(s) > 0).collect();
    let mut v = shuffled(v, seed);
    v.sort_by_key(|s| std::cmp::Reverse(play_count(s))); // stable: ties keep the seeded order
    v.into_iter().take(max).map(|s| MixSong { why: plays(play_count(&s)), song: s }).collect()
}

fn why_for(s: &Song, fallback: String) -> String {
    let n = play_count(s);
    if s.starred.is_some() {
        "★ starred".into()
    } else if n > 0 {
        plays(n)
    } else {
        fallback
    }
}

/// Time machine: songs from albums of `year`.
pub fn time_machine(songs: &[Song], year: u32, seed: u64) -> Vec<MixSong> {
    pick(distinct_by_id(songs), MAX, seed).into_iter().map(|s| MixSong { why: why_for(&s, format!("from {year}")), song: s }).collect()
}

/// A genre mix: random songs of the genre blended with songs from your frequent albums in it. Your songs go in first.
pub fn genre_mix(genre: &str, random: &[Song], frequent_in_genre: &[Song], seed: u64, max: usize) -> Vec<MixSong> {
    let mine = distinct_by_id(frequent_in_genre);
    let mine_ids: HashSet<String> = mine.iter().map(|s| s.id.clone()).collect();
    // Keep roughly 40% from the user's own albums so a mix is familiar but not a replay of the same eight songs.
    let own_part = pick(mine.clone(), max * 2 / 5, seed);
    let own_ids: HashSet<String> = own_part.iter().map(|s| s.id.clone()).collect();
    let mut rest: Vec<Song> = random.iter().filter(|s| !own_ids.contains(&s.id)).cloned().collect();
    rest.extend(mine.iter().filter(|s| !own_ids.contains(&s.id)).cloned());
    let rest = distinct_by_id(&rest);
    let n = max.saturating_sub(own_part.len());
    let mut picked = own_part;
    picked.extend(pick(rest, n, seed.wrapping_add(1)));
    shuffled(picked, seed.wrapping_add(2))
        .into_iter()
        .map(|s| {
            let fallback = if mine_ids.contains(&s.id) { "from your albums".to_string() } else { s.genre.clone().unwrap_or_else(|| genre.to_string()) };
            MixSong { why: why_for(&s, fallback), song: s }
        })
        .collect()
}

/// The `n` genres of your most played albums, most albums first, ties A-Z.
#[allow(dead_code)]
pub fn top_genres(albums: &[Album], n: usize) -> Vec<String> {
    let mut counts: HashMap<String, (usize, String)> = HashMap::new();
    for g in albums.iter().filter_map(|a| a.genre.as_deref()).map(str::trim).filter(|g| !g.is_empty()) {
        let e = counts.entry(g.to_lowercase()).or_insert((0, g.to_string()));
        e.0 += 1;
        e.1 = g.to_string(); // last spelling wins, like Android's associateBy
    }
    let mut v: Vec<(String, (usize, String))> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(&b.0)));
    v.into_iter().take(n).map(|(_, (_, display))| display).collect()
}

/// The year for Time machine: one of the years of your frequent albums, picked by the seed (a common year is likelier).
pub fn pick_year(albums: &[Album], seed: u64) -> Option<u32> {
    let years: Vec<u32> = albums.iter().filter_map(|a| a.year).filter(|y| *y > 1900).collect();
    if years.is_empty() {
        None
    } else {
        Some(years[Rng::new(seed).below(years.len())])
    }
}

/// "48 min", "3 h 12 min" (rounded to the nearest minute, Android `MixRecipes.duration`).
pub fn duration(total_sec: u32) -> String {
    let m = (total_sec + 30) / 60;
    if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") }
}

// ---------------------------------------------------------------- catalogue

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixIcon {
    Rediscover,
    DeepCuts,
    New,
    Repeat,
    Time,
    Genre,
}

impl MixIcon {
    /// Android `StereoIcons` path data for the same icon.
    pub fn path(self) -> &'static str {
        match self {
            MixIcon::Rediscover => "M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5",
            MixIcon::DeepCuts => "M12 3v12M8 11l4 4 4-4M5 21h14",
            MixIcon::New | MixIcon::Genre => "M12 3l2.5 5.5L20 9l-4 4 1 6-5-3-5 3 1-6-4-4 5.5-.5z",
            MixIcon::Repeat => "M17 2l4 4-4 4M3 11V9a3 3 0 0 1 3-3h15M7 22l-4-4 4-4M21 13v2a3 3 0 0 1-3 3H3",
            MixIcon::Time => "M12 7v5l3 2M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18z",
        }
    }
}

/// What a mix tile needs, known without fetching the mix's songs. `number` is set for Daily Mixes, `tag` is their genre.
#[derive(Debug, Clone, PartialEq)]
pub struct MixInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub swatch: Swatch,
    pub icon: Option<MixIcon>,
    pub number: Option<u32>,
    pub tag: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Mix {
    pub info: MixInfo,
    pub songs: Vec<MixSong>,
}

impl Mix {
    pub fn duration_sec(&self) -> u32 {
        self.songs.iter().map(|s| s.song.duration.unwrap_or(0)).sum()
    }
}

/// A genre tag as a tile label: "hip hop" -> "Hip Hop". Words that already have capitals ("R&B", "DnB") are left alone.
pub fn genre_title(tag: &str) -> String {
    tag.split_whitespace()
        .map(|w| {
            if w == w.to_lowercase() {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl MixInfo {
    /// What a screen reader (and the tooltip) says for a mix tile: "Daily Mix 1, Country" for a Daily Mix, else the name.
    pub fn spoken_name(&self) -> String {
        match (self.number, self.tag.as_deref()) {
            (Some(_), Some(t)) if !t.trim().is_empty() => format!("{}, {}", self.name, genre_title(t)),
            _ => self.name.clone(),
        }
    }
}

/// Six Daily Mix colours (indexes into `PALETTE`); the first three are the original ones.
const DAILY_SWATCHES: [usize; 6] = [0, 6, 5, 4, 7, 8];

pub fn daily_info(n: u32, genre: &str) -> MixInfo {
    MixInfo {
        id: format!("daily{n}"),
        name: format!("Daily Mix {n}"),
        description: format!("Built around {genre}, from your library and what you play."),
        swatch: PALETTE[DAILY_SWATCHES[((n - 1) as usize) % DAILY_SWATCHES.len()]],
        icon: None,
        number: Some(n),
        tag: Some(genre.to_string()),
    }
}

pub fn genre_info(genre: &str) -> MixInfo {
    MixInfo {
        id: format!("genre:{genre}"),
        name: format!("{genre} mix"),
        description: format!("A blend of {genre} from your library, with some of your own favourites."),
        swatch: swatch_for_key(genre),
        icon: Some(MixIcon::Genre),
        number: None,
        tag: Some(genre.to_string()),
    }
}

/// A mix's name from its id alone, for the page title before the mix has loaded.
pub fn title_for_id(id: &str) -> String {
    if let Some(n) = id.strip_prefix("daily").and_then(|n| n.parse::<u32>().ok()) {
        return format!("Daily Mix {n}");
    }
    if let Some(g) = id.strip_prefix("genre:") {
        return format!("{g} mix");
    }
    smart_infos(None).into_iter().find(|i| i.id == id).map(|i| i.name).unwrap_or_else(|| "Mix".into())
}

pub fn smart_infos(year: Option<u32>) -> Vec<MixInfo> {
    let mk = |id: &str, name: String, desc: &str, bg, fg, icon| MixInfo {
        id: id.into(),
        name,
        description: desc.into(),
        swatch: Swatch { bg, fg },
        icon: Some(icon),
        number: None,
        tag: None,
    };
    vec![
        mk("rediscover", "Rediscover".into(), "Songs you starred or played a lot, then drifted away from.", 0x2E2410, 0x5C4818, MixIcon::Rediscover),
        mk("deepcuts", "Deep cuts".into(), "Never-played songs by artists you love.", 0x26182B, 0x4A2E52, MixIcon::DeepCuts),
        mk("newtoyou", "New to you".into(), "Recently added songs you have not played yet.", 0x14262A, 0x285058, MixIcon::New),
        mk("onrepeat", "On repeat".into(), "Your most played songs lately.", 0x2A1616, 0x5E2C2C, MixIcon::Repeat),
        mk("time", year.map(|y| format!("Time machine · {y}")).unwrap_or_else(|| "Time machine".into()), "What you were into back then.", 0x1C1C2E, 0x383862, MixIcon::Time),
    ]
}

// ---------------------------------------------------------------- repository

#[derive(Default)]
struct State {
    day: Option<i64>,
    owner: String,
    mixes: HashMap<String, Arc<Mix>>,
    regen: HashMap<String, u32>,
    album_songs: HashMap<String, Vec<Song>>,
    frequent: Option<Vec<Album>>,
    catalog: Option<Vec<MixInfo>>,
    daily: Option<Vec<DailyPick>>,
}

/// Builds the mixes and keeps them for the day (and the account), so a mix does not reshuffle every time it is
/// opened. Source data (the frequent album list, each album's songs) is fetched once and shared by all mixes; album
/// fetches run six at a time. "New mix" bumps the seed for that mix only.
fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State::default()))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Today as days since the epoch, in local time (so "today" turns over at the listener's midnight, like Android).
pub fn today(local_ymd: (i32, i32, i32)) -> i64 {
    days_from_civil(local_ymd.0 as i64, local_ymd.1 as i64, local_ymd.2 as i64)
}

fn check_fresh(day: i64, account: &str) {
    let mut st = state().lock().unwrap();
    if st.day != Some(day) || st.owner != account {
        *st = State { day: Some(day), owner: account.to_string(), ..State::default() };
    }
}

fn seed_for(id: &str) -> u64 {
    let st = state().lock().unwrap();
    seed(st.day.unwrap_or(0), id, st.regen.get(id).copied().unwrap_or(0))
}

async fn frequent(c: &Client) -> Result<Vec<Album>> {
    if let Some(f) = state().lock().unwrap().frequent.clone() {
        return Ok(f);
    }
    let f = c.get_album_list("frequent", 40, 0, None).await?;
    state().lock().unwrap().frequent = Some(f.clone());
    Ok(f)
}

/// Songs of the given albums (getAlbum each, cached, six at a time). An album that fails to load is skipped.
async fn songs_of(c: &Client, albums: &[Album]) -> Vec<Song> {
    let mut seen = HashSet::new();
    let albums: Vec<Album> = albums.iter().filter(|a| seen.insert(a.id.clone())).cloned().collect();
    let sem = Arc::new(tokio::sync::Semaphore::new(6));
    let mut set = tokio::task::JoinSet::new();
    for (i, a) in albums.iter().enumerate() {
        if let Some(s) = state().lock().unwrap().album_songs.get(&a.id).cloned() {
            set.spawn(async move { (i, s) });
            continue;
        }
        let (c, sem, id) = (c.clone(), sem.clone(), a.id.clone());
        set.spawn(async move {
            let _p = sem.acquire().await;
            match c.get_album(&id).await {
                Ok(al) => {
                    state().lock().unwrap().album_songs.insert(id, al.song.clone());
                    (i, al.song)
                }
                Err(_) => (i, Vec::new()),
            }
        });
    }
    let mut parts: Vec<(usize, Vec<Song>)> = Vec::new();
    while let Some(r) = set.join_next().await {
        if let Ok(p) = r {
            parts.push(p);
        }
    }
    parts.sort_by_key(|p| p.0);
    parts.into_iter().flat_map(|p| p.1).collect()
}

/// The day's Daily Mix genres, picked once (see `daily_genres`) so every mix and tile agrees.
async fn daily_picks(c: &Client, store: Option<&Store>) -> Result<Vec<DailyPick>> {
    if let Some(d) = state().lock().unwrap().daily.clone() {
        return Ok(d);
    }
    let history: Vec<String> = frequent(c).await?.iter().map(|a| a.genre.clone().unwrap_or_default()).collect();
    let library = c.get_genres().await.unwrap_or_default();
    let day = state().lock().unwrap().day.unwrap_or(0);
    let picks = daily_genres::pick(&history, &library, store, seed(day, "daily", 0), daily_genres::MAX);
    state().lock().unwrap().daily = Some(picks.clone());
    Ok(picks)
}

/// The tiles for Home and the Mixes page. Costs one album-list call (shared with building the mixes).
pub async fn catalog(c: &Client, day: i64, store: Option<Arc<Store>>) -> Result<Vec<MixInfo>> {
    check_fresh(day, &c.account_key());
    if let Some(l) = state().lock().unwrap().catalog.clone() {
        return Ok(l);
    }
    let picks = daily_picks(c, store.as_deref()).await?;
    let year = pick_year(&frequent(c).await?, seed_for("time"));
    let mut list: Vec<MixInfo> = picks.iter().enumerate().map(|(i, p)| daily_info(i as u32 + 1, &p.label)).collect();
    list.extend(smart_infos(year));
    state().lock().unwrap().catalog = Some(list.clone());
    Ok(list)
}

/// The song count of a mix already built today (the Mixes page shows it once a mix has been opened).
pub fn built_count(id: &str) -> Option<usize> {
    state().lock().unwrap().mixes.get(id).map(|m| m.songs.len())
}

pub async fn mix(c: &Client, day: i64, id: &str, store: Option<Arc<Store>>) -> Result<Arc<Mix>> {
    check_fresh(day, &c.account_key());
    if let Some(m) = state().lock().unwrap().mixes.get(id).cloned() {
        return Ok(m);
    }
    let built = Arc::new(build(c, id, store.as_deref()).await?);
    state().lock().unwrap().mixes.insert(id.to_string(), built.clone());
    Ok(built)
}

/// "New mix": the same recipe with a new seed.
pub fn regenerate(id: &str) {
    let mut st = state().lock().unwrap();
    *st.regen.entry(id.to_string()).or_insert(0) += 1;
    st.mixes.remove(id);
    st.catalog = None;
}

fn smart_info(id: &str, year: Option<u32>) -> MixInfo {
    smart_infos(year).into_iter().find(|i| i.id == id).expect("known smart mix")
}

async fn build(c: &Client, id: &str, store: Option<&Store>) -> Result<Mix> {
    let seed = seed_for(id);
    let freq = frequent(c).await?;
    match id {
        "rediscover" => {
            let starred = c.get_starred().await?.song;
            let songs = songs_of(c, &pick(freq, 12, seed)).await;
            Ok(Mix { info: smart_info(id, None), songs: rediscover(&starred, &songs, now_ms(), seed) })
        }
        "deepcuts" => {
            let mut artist_ids: Vec<String> = Vec::new();
            for a in freq.iter().filter_map(|a| a.artist_id.clone()) {
                if !artist_ids.contains(&a) {
                    artist_ids.push(a);
                }
            }
            artist_ids.truncate(6);
            let mut albums = Vec::new();
            for aid in artist_ids {
                if let Ok(a) = c.get_artist(&aid).await {
                    albums.extend(a.album);
                }
            }
            let songs = songs_of(c, &pick(albums, 10, seed)).await;
            Ok(Mix { info: smart_info(id, None), songs: deep_cuts(&songs, seed) })
        }
        "newtoyou" => {
            let newest = c.get_album_list("newest", 30, 0, None).await?;
            let songs = songs_of(c, &pick(newest, 12, seed)).await;
            Ok(Mix { info: smart_info(id, None), songs: new_to_you(&songs, seed) })
        }
        "onrepeat" => {
            let recent = c.get_album_list("recent", 20, 0, None).await?;
            let mut albums: Vec<Album> = freq.iter().take(10).cloned().collect();
            albums.extend(recent.into_iter().take(6));
            let songs = songs_of(c, &albums).await;
            Ok(Mix { info: smart_info(id, None), songs: on_repeat(&songs, seed, 40) })
        }
        "time" => {
            let year = pick_year(&freq, seed);
            let info = smart_info(id, year);
            let Some(year) = year else { return Ok(Mix { info, songs: Vec::new() }) };
            let albums = c.get_albums_by_year(30, year).await?;
            let songs = songs_of(c, &pick(albums, 10, seed)).await;
            Ok(Mix { info, songs: time_machine(&songs, year, seed) })
        }
        _ if id.starts_with("daily") => {
            let n: u32 = id.trim_start_matches("daily").parse().map_err(|_| Error::Parse("Unknown mix".into()))?;
            let picks = daily_picks(c, store).await?;
            let p = picks.get((n as usize).wrapping_sub(1)).cloned().ok_or_else(|| Error::Parse("Not enough genres yet".into()))?;
            genre_mix_for(c, daily_info(n, &p.label), &p.label, &p.tags, &freq, seed).await
        }
        _ if id.starts_with("genre:") => {
            let genre = id.trim_start_matches("genre:").to_string();
            genre_mix_for(c, genre_info(&genre), &genre, &[genre.clone()], &freq, seed).await
        }
        _ => Err(Error::Parse("Unknown mix".into())),
    }
}

/// A mix over every raw tag of a genre (`tags`, biggest first; at most `MAX_TAGS` are asked for).
async fn genre_mix_for(c: &Client, info: MixInfo, genre: &str, tags: &[String], freq: &[Album], seed: u64) -> Result<Mix> {
    let asked: Vec<String> = if tags.is_empty() { vec![genre.to_string()] } else { tags.iter().take(MAX_TAGS).cloned().collect() };
    let size = (60 / asked.len() as u32).max(20);
    let mut set = tokio::task::JoinSet::new();
    for (i, t) in asked.iter().enumerate() {
        let (c, t) = (c.clone(), t.clone());
        set.spawn(async move { (i, c.get_random_songs(size, Some(&t)).await.unwrap_or_default()) });
    }
    let mut parts: Vec<(usize, Vec<Song>)> = Vec::new();
    while let Some(r) = set.join_next().await {
        if let Ok(p) = r {
            parts.push(p);
        }
    }
    parts.sort_by_key(|p| p.0);
    let random = distinct_by_id(&parts.into_iter().flat_map(|p| p.1).collect::<Vec<_>>());
    let have: HashSet<String> = asked.iter().map(|t| t.to_lowercase()).collect();
    let in_genre: Vec<Album> = freq.iter().filter(|a| a.genre.as_deref().map(|g| have.contains(&g.trim().to_lowercase())).unwrap_or(false)).cloned().collect();
    let own = songs_of(c, &pick(in_genre, 4, seed)).await;
    // A genre with no songs at all is a failure, not an empty mix.
    if own.is_empty() && random.is_empty() {
        return Err(Error::Parse(format!("No songs found for {genre}")));
    }
    Ok(Mix { info, songs: genre_mix(genre, &random, &own, seed, 40) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000; // 2027-01-15

    fn song(id: &str, plays: u32) -> Song {
        Song { id: id.into(), play_count: Some(plays), ..Default::default() }
    }

    fn at(s: Song, iso: &str) -> Song {
        Song { played: Some(iso.into()), ..s }
    }

    fn ids(m: &[MixSong]) -> Vec<&str> {
        m.iter().map(|m| m.song.id.as_str()).collect()
    }

    #[test]
    fn java_hash_matches_kotlin() {
        assert_eq!(java_hash("hello"), 99162322);
        assert_eq!(java_hash(""), 0);
        assert_eq!(java_hash("Indie rock"), "Indie rock".chars().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)));
    }

    #[test]
    fn swatch_is_stable_and_case_blind() {
        assert_eq!(swatch_for_key("Emo"), swatch_for_key("emo"));
        assert!(PALETTE.contains(&swatch_for_key("Folk")));
    }

    #[test]
    fn seed_changes_with_day_id_and_regen() {
        let a = seed(20000, "daily1", 0);
        assert_eq!(a, seed(20000, "daily1", 0));
        assert_ne!(a, seed(20001, "daily1", 0));
        assert_ne!(a, seed(20000, "daily2", 0));
        assert_ne!(a, seed(20000, "daily1", 1));
    }

    #[test]
    fn shuffle_is_deterministic_and_a_permutation() {
        let v: Vec<u32> = (0..30).collect();
        let a = shuffled(v.clone(), 7);
        assert_eq!(a, shuffled(v.clone(), 7));
        assert_ne!(a, shuffled(v.clone(), 8));
        let mut s = a.clone();
        s.sort();
        assert_eq!(s, v);
    }

    #[test]
    fn parses_iso_times() {
        assert_eq!(parse_millis(Some("1970-01-02T00:00:00Z")), Some(86_400_000));
        assert_eq!(parse_millis(Some("2026-01-01T00:00:00.5Z")), Some(1_767_225_600_500));
        assert_eq!(parse_millis(Some("2026-01-01T02:00:00+02:00")), Some(1_767_225_600_000));
        assert_eq!(parse_millis(Some("0001-01-01T00:00:00Z")), None);
        assert_eq!(parse_millis(Some("garbage")), None);
        assert_eq!(parse_millis(None), None);
    }

    #[test]
    fn played_ago_wording() {
        let d = DAY_MS;
        assert_eq!(played_ago(NOW, NOW), "last played today");
        assert_eq!(played_ago(NOW, NOW - 5 * d), "last played 5 days ago");
        assert_eq!(played_ago(NOW, NOW - 21 * d), "last played 3 weeks ago");
        assert_eq!(played_ago(NOW, NOW - 430 * d), "last played 14 months ago");
        assert_eq!(played_ago(NOW, NOW - 800 * d), "last played 2 years ago");
    }

    #[test]
    fn rediscover_keeps_favourites_and_stale_songs() {
        let starred = vec![song("a", 4), song("b", 0)];
        let freq = vec![
            at(song("c", 9), "2025-01-01T00:00:00Z"), // stale
            at(song("d", 9), "2027-01-10T00:00:00Z"), // fresh: out
            song("e", 5),                              // plays but no timestamp: gone quiet
            song("f", 1),                              // one play, no timestamp: out
            song("a", 4),                              // already a favourite
        ];
        let r = rediscover(&starred, &freq, NOW, 1);
        let mut got = ids(&r);
        got.sort();
        assert_eq!(got, vec!["a", "b", "c", "e"]);
        let why = |id: &str| r.iter().find(|m| m.song.id == id).unwrap().why.clone();
        assert_eq!(why("a"), "★ starred, 4 plays");
        assert_eq!(why("b"), "★ starred");
        assert!(why("c").starts_with("last played "));
        assert_eq!(why("e"), "5 plays, then nothing");
    }

    #[test]
    fn deep_cuts_and_new_to_you_want_unplayed_unique_songs() {
        let songs = vec![song("a", 0), song("a", 0), song("b", 3), song("c", 0)];
        for r in [deep_cuts(&songs, 3), new_to_you(&songs, 3)] {
            let mut got = ids(&r);
            got.sort();
            assert_eq!(got, vec!["a", "c"]);
            assert!(r.iter().all(|m| m.why == "never played"));
        }
    }

    #[test]
    fn on_repeat_orders_by_plays_and_caps() {
        let songs: Vec<Song> = (1..=60).map(|i| song(&format!("s{i}"), i)).collect();
        let r = on_repeat(&songs, 5, 40);
        assert_eq!(r.len(), 40);
        assert_eq!(r[0].song.id, "s60");
        assert_eq!(r[0].why, "60 plays");
        assert!(r.windows(2).all(|w| play_count(&w[0].song) >= play_count(&w[1].song)));
        assert_eq!(on_repeat(&[song("x", 1)], 1, 40)[0].why, "1 play");
        assert!(on_repeat(&[song("x", 0)], 1, 40).is_empty());
    }

    #[test]
    fn time_machine_notes() {
        let mut fav = song("a", 0);
        fav.starred = Some("2026".into());
        let r = time_machine(&[fav, song("b", 2), song("c", 0)], 1999, 1);
        let why = |id: &str| r.iter().find(|m| m.song.id == id).unwrap().why.clone();
        assert_eq!(why("a"), "★ starred");
        assert_eq!(why("b"), "2 plays");
        assert_eq!(why("c"), "from 1999");
    }

    #[test]
    fn genre_mix_puts_own_songs_in_and_has_no_duplicates() {
        let mine: Vec<Song> = (0..20).map(|i| song(&format!("m{i}"), 0)).collect();
        let random: Vec<Song> = (0..60).map(|i| Song { genre: Some("Emo".into()), ..song(&format!("r{i}"), 0) }).collect();
        let r = genre_mix("Emo", &random, &mine, 9, 40);
        assert_eq!(r.len(), 40);
        let mut seen = HashSet::new();
        assert!(r.iter().all(|m| seen.insert(m.song.id.clone())));
        let own = r.iter().filter(|m| m.why == "from your albums").count();
        assert!(own >= 16, "{own} own songs");
        assert!(r.iter().any(|m| m.why == "Emo"));
    }

    #[test]
    fn top_genres_counts_albums_ties_a_to_z() {
        let al = |g: &str| Album { genre: Some(g.into()), ..Default::default() };
        let albums = vec![al("Rock"), al("rock"), al("Emo"), al("Folk"), al("Folk"), al("  ")];
        assert_eq!(top_genres(&albums, 3), vec!["Folk", "rock", "Emo"]);
        assert_eq!(top_genres(&albums, 1), vec!["Folk"]);
    }

    #[test]
    fn pick_year_ignores_junk() {
        let al = |y: u32| Album { year: Some(y), ..Default::default() };
        assert_eq!(pick_year(&[al(0), al(1800)], 1), None);
        assert_eq!(pick_year(&[al(2004)], 1), Some(2004));
    }

    #[test]
    fn durations() {
        assert_eq!(duration(48 * 60), "48 min");
        assert_eq!(duration(3 * 3600 + 12 * 60), "3 h 12 min");
        assert_eq!(duration(29), "0 min");
    }

    #[test]
    fn genre_titles_and_spoken_names() {
        assert_eq!(genre_title("hip hop"), "Hip Hop");
        assert_eq!(genre_title("  punk   rock "), "Punk Rock");
        assert_eq!(genre_title("R&B"), "R&B");
        let d = daily_info(1, "country");
        assert_eq!(d.spoken_name(), "Daily Mix 1, Country");
        assert_eq!(d.name, "Daily Mix 1");
        assert_eq!(smart_infos(None)[0].spoken_name(), smart_infos(None)[0].name);
    }

    #[test]
    fn titles_from_ids() {
        assert_eq!(title_for_id("daily3"), "Daily Mix 3");
        assert_eq!(title_for_id("genre:Emo"), "Emo mix");
        assert_eq!(title_for_id("time"), "Time machine");
        assert_eq!(title_for_id("nope"), "Mix");
    }

    #[test]
    fn catalogue_wording_matches_android() {
        let d = daily_info(2, "Emo");
        assert_eq!((d.id.as_str(), d.name.as_str()), ("daily2", "Daily Mix 2"));
        assert_eq!(d.description, "Built around Emo, from your library and what you play.");
        assert_eq!(d.swatch, PALETTE[6]);
        let s = smart_infos(Some(2004));
        assert_eq!(s.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), vec!["Rediscover", "Deep cuts", "New to you", "On repeat", "Time machine · 2004"]);
        assert_eq!(genre_info("Folk").name, "Folk mix");
    }
}
