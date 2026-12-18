//! "Buffer ahead": while a song plays, the next few songs of the queue are fetched into a bounded disk cache, so
//! playback goes on if the connection drops. Same decisions as the Android app (docs/design.md, "Buffer ahead").
//!
//! A buffered song is one file, named after the song and what is actually played (the raw file, or Opus at a rate).
//! The player plays that file instead of the stream when it is there. Files are written as `.part` and renamed when the
//! whole stream arrived, so a half copy is never played. The cache is capped ([`MAX_BYTES`]) and trimmed oldest-use-first,
//! never touching the songs that are playing or wanted. Everything with logic in it is pure and unit-tested; the worker
//! at the bottom runs on the network runtime, one fetch at a time.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tokio::sync::watch;

use crate::player::{next_index, Repeat};
use crate::quality::StreamQuality;

/// The choices in Preferences (0 = Off) and the default.
pub const CHOICES: [u32; 4] = [0, 3, 5, 10];
pub const DEFAULT_COUNT: u32 = 5;
/// The cache never holds more than this once a fetch finishes.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;

pub fn label(count: u32) -> String {
    if count == 0 {
        "Off".into()
    } else {
        format!("{count} songs")
    }
}

pub fn dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join("stereo").join("buffer")
}

/// File name of a song's buffered copy: the song plus what is played, so a change of quality never serves the wrong bytes.
pub fn file_name(id: &str, transcoded: bool, q: StreamQuality) -> String {
    let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    match (transcoded, q.kbps()) {
        (true, Some(k)) => format!("{safe}.opus{k}"),
        _ => format!("{safe}.raw"),
    }
}

/// The indexes of the next `count` songs after `idx` in play order (the queue is already in play order, shuffled or not),
/// never the current one, never twice.
pub fn upcoming(len: usize, idx: usize, repeat: Repeat, count: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = idx;
    while out.len() < count {
        match next_index(len, at, repeat) {
            Some(n) if n != idx && !out.contains(&n) => {
                out.push(n);
                at = n;
            }
            _ => break,
        }
    }
    out
}

/// Mobile data / metered connections need the preference; no network at all never buffers.
pub fn allowed(available: bool, metered: bool, mobile_data: bool) -> bool {
    available && (mobile_data || !metered)
}

#[derive(Debug, Clone, PartialEq)]
pub struct CacheFile {
    pub name: String,
    pub bytes: u64,
    pub used: SystemTime,
}

/// Which files to delete to get under `cap`: least recently used first, never one in `keep`.
pub fn eviction(files: &[CacheFile], keep: &HashSet<String>, cap: u64) -> Vec<String> {
    let mut total: u64 = files.iter().map(|f| f.bytes).sum();
    let mut order: Vec<&CacheFile> = files.iter().filter(|f| !keep.contains(&f.name)).collect();
    order.sort_by_key(|f| f.used);
    let mut out = Vec::new();
    for f in order {
        if total <= cap {
            break;
        }
        total -= f.bytes;
        out.push(f.name.clone());
    }
    out
}

/// The buffered file for a song, if the whole of it is there. Using it counts as use for the LRU order.
pub fn cached_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let p = dir.join(name);
    if !p.is_file() {
        return None;
    }
    if let Ok(f) = fs::OpenOptions::new().write(true).open(&p) {
        let _ = f.set_modified(SystemTime::now());
    }
    Some(p)
}

fn scan(dir: &Path) -> Vec<CacheFile> {
    let Ok(rd) = fs::read_dir(dir) else { return vec![] };
    rd.filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let md = e.metadata().ok()?;
            (md.is_file() && !name.ends_with(".part")).then(|| CacheFile { name, bytes: md.len(), used: md.modified().unwrap_or(SystemTime::UNIX_EPOCH) })
        })
        .collect()
}

/// Deletes what [`eviction`] picks, and leftover `.part` files that no fetch is writing.
pub fn trim(dir: &Path, keep: &HashSet<String>, cap: u64) {
    for name in eviction(&scan(dir), keep, cap) {
        let _ = fs::remove_file(dir.join(name));
    }
}

fn clear_parts(dir: &Path) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().ends_with(".part") {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// One song to fetch: its stream URL and the file name it is stored under.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub url: String,
    pub name: String,
}

/// What the worker should be doing: fetch `fetch` in order, then trim to `cap` keeping `keep`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub fetch: Vec<Want>,
    pub keep: HashSet<String>,
    pub cap: u64,
}

/// Handle to the background fetcher. Sending a new plan drops the fetch in progress and starts on the new list.
pub struct Buffer {
    tx: watch::Sender<Plan>,
}

impl Buffer {
    pub fn new(dir: PathBuf) -> Buffer {
        let (tx, rx) = watch::channel(Plan::default());
        let _ = fs::create_dir_all(&dir);
        clear_parts(&dir);
        let http = reqwest::Client::builder()
            .user_agent(concat!("stereo-linux/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .build()
            .expect("http client");
        crate::rt::spawn_bg(run(rx, http, dir));
        Buffer { tx }
    }

    pub fn set_plan(&self, plan: Plan) {
        self.tx.send_if_modified(|cur| {
            if *cur == plan {
                false
            } else {
                *cur = plan;
                true
            }
        });
    }
}

async fn run(mut rx: watch::Receiver<Plan>, http: reqwest::Client, dir: PathBuf) {
    loop {
        let plan = rx.borrow_and_update().clone();
        tokio::select! {
            _ = rx.changed() => continue, // dropping the future below ends the fetch in progress
            _ = work(&http, &dir, &plan) => {}
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

async fn work(http: &reqwest::Client, dir: &Path, plan: &Plan) {
    trim(dir, &plan.keep, plan.cap);
    for w in &plan.fetch {
        if dir.join(&w.name).is_file() {
            continue;
        }
        if !fetch(http, dir, w).await {
            return; // offline or server trouble: the next queue change tries again
        }
        trim(dir, &plan.keep, plan.cap);
    }
}

/// Fetches one song to `<name>.part` and renames it when it is complete. False on any failure (the part is removed).
pub async fn fetch(http: &reqwest::Client, dir: &Path, w: &Want) -> bool {
    let part = dir.join(format!("{}.part", w.name));
    let ok = fetch_to(http, &w.url, &part).await;
    if ok && fs::rename(&part, dir.join(&w.name)).is_ok() {
        return true;
    }
    let _ = fs::remove_file(&part);
    false
}

async fn fetch_to(http: &reqwest::Client, url: &str, part: &Path) -> bool {
    let Ok(mut resp) = http.get(url).send().await else { return false };
    if !resp.status().is_success() {
        return false;
    }
    // An API error comes back as 200 + JSON/XML; never keep that as music.
    let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    if ctype.contains("json") || ctype.contains("xml") || ctype.starts_with("text") {
        return false;
    }
    let expected = resp.content_length();
    let Ok(mut file) = fs::File::create(part) else { return false };
    let mut written: u64 = 0;
    loop {
        match resp.chunk().await {
            Ok(Some(c)) => {
                if file.write_all(&c).is_err() {
                    return false;
                }
                written += c.len() as u64;
            }
            Ok(None) => break,
            Err(_) => return false, // connection dropped part-way: a truncated stream is not kept
        }
    }
    drop(file);
    written > 0 && expected.map_or(true, |e| e == written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stereo-buffer-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_next_songs_in_order_without_the_current_or_repeats() {
        assert_eq!(upcoming(20, 2, Repeat::Off, 3), vec![3, 4, 5]);
        assert_eq!(upcoming(10, 7, Repeat::Off, 5), vec![8, 9], "the queue ends before N");
        assert!(upcoming(10, 9, Repeat::Off, 5).is_empty());
        assert!(upcoming(10, 0, Repeat::Off, 0).is_empty(), "Off");
        assert_eq!(upcoming(3, 0, Repeat::All, 10), vec![1, 2], "repeat all stops when it comes back to the current song");
        assert!(upcoming(5, 1, Repeat::One, 5).is_empty());
        assert!(upcoming(0, 0, Repeat::Off, 5).is_empty());
    }

    #[test]
    fn files_are_named_after_what_is_played() {
        assert_eq!(file_name("so-1", false, StreamQuality::Original), "so-1.raw");
        assert_eq!(file_name("so-1", true, StreamQuality::Normal), "so-1.opus128");
        assert_eq!(file_name("so-1", true, StreamQuality::Low), "so-1.opus64");
        assert_eq!(file_name("so-1", false, StreamQuality::Normal), "so-1.raw", "a small lossy file is not re-encoded");
        assert_eq!(file_name("../x/1", false, StreamQuality::Original), "___x_1.raw");
        assert_ne!(file_name("a", true, StreamQuality::Normal), file_name("a", true, StreamQuality::High));
    }

    #[test]
    fn metered_networks_need_the_setting() {
        assert!(allowed(true, false, false));
        assert!(!allowed(true, true, false));
        assert!(allowed(true, true, true));
        assert!(!allowed(false, false, true));
    }

    fn f(name: &str, bytes: u64, age: u64) -> CacheFile {
        CacheFile { name: name.into(), bytes, used: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 - age) }
    }

    #[test]
    fn eviction_drops_the_least_recently_used_and_spares_the_kept() {
        let files = vec![f("old", 40, 500), f("mid", 40, 300), f("new", 40, 10), f("playing", 40, 900)];
        let keep: HashSet<String> = ["playing".to_string()].into();
        assert_eq!(eviction(&files, &keep, 100), vec!["old".to_string(), "mid".to_string()]);
        assert!(eviction(&files, &keep, 160).is_empty(), "under the cap: nothing goes");
        assert_eq!(eviction(&files, &keep, 0), vec!["old".to_string(), "mid".to_string(), "new".to_string()], "everything but what is kept");
    }

    #[test]
    fn trim_removes_files_from_disk_and_leaves_parts_alone() {
        let d = tmp("trim");
        for (n, size) in [("a.raw", 10usize), ("b.raw", 10), ("c.raw", 10)] {
            fs::write(d.join(n), vec![0u8; size]).unwrap();
        }
        let old = SystemTime::now() - Duration::from_secs(1000);
        fs::OpenOptions::new().write(true).open(d.join("a.raw")).unwrap().set_modified(old).unwrap();
        fs::write(d.join("x.raw.part"), b"123456789012345").unwrap();
        trim(&d, &["c.raw".to_string()].into(), 20);
        assert!(!d.join("a.raw").exists(), "oldest goes");
        assert!(d.join("b.raw").exists() && d.join("c.raw").exists());
        assert!(d.join("x.raw.part").exists(), "a part may be mid-write");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn using_a_cached_file_makes_it_the_newest() {
        let d = tmp("touch");
        fs::write(d.join("a.raw"), b"1").unwrap();
        let old = SystemTime::now() - Duration::from_secs(5000);
        fs::OpenOptions::new().write(true).open(d.join("a.raw")).unwrap().set_modified(old).unwrap();
        assert!(cached_path(&d, "a.raw").is_some());
        assert!(fs::metadata(d.join("a.raw")).unwrap().modified().unwrap() > old + Duration::from_secs(4000));
        assert!(cached_path(&d, "missing.raw").is_none());
        let _ = fs::remove_dir_all(&d);
    }

    /// A one-song fake server: answers every request with `body` (or half of it, then hangs up, when `cut`).
    fn serve(body: Vec<u8>, cut: bool, hits: Arc<AtomicUsize>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                hits.fetch_add(1, Ordering::SeqCst);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: audio/flac\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let n = if cut { body.len() / 2 } else { body.len() };
                let _ = s.write_all(&body[..n]);
            }
        });
        format!("http://{addr}/rest/stream?id=so-1")
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder().build().unwrap()
    }

    #[tokio::test]
    async fn a_whole_song_is_kept_and_a_cut_one_is_not() {
        let d = tmp("fetch");
        let hits = Arc::new(AtomicUsize::new(0));
        let ok = Want { url: serve(vec![7u8; 100_000], false, hits.clone()), name: "so-1.raw".into() };
        assert!(fetch(&client(), &d, &ok).await);
        assert_eq!(fs::read(d.join("so-1.raw")).unwrap().len(), 100_000);
        assert!(!d.join("so-1.raw.part").exists());

        let cut = Want { url: serve(vec![7u8; 100_000], true, hits.clone()), name: "so-2.raw".into() };
        assert!(!fetch(&client(), &d, &cut).await, "a connection that drops part-way");
        assert!(!d.join("so-2.raw").exists() && !d.join("so-2.raw.part").exists(), "no half copy is left to be played");
        let _ = fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn the_worker_fetches_the_plan_once_and_not_what_is_already_there() {
        let d = tmp("worker");
        let hits = Arc::new(AtomicUsize::new(0));
        let url = serve(vec![1u8; 5_000], false, hits.clone());
        let (tx, rx) = watch::channel(Plan::default());
        tokio::spawn(run(rx, client(), d.clone()));
        let plan = Plan { fetch: vec![Want { url, name: "so-1.raw".into() }], keep: ["so-1.raw".to_string()].into(), cap: MAX_BYTES };
        tx.send(plan.clone()).unwrap();
        for _ in 0..100 {
            if d.join("so-1.raw").is_file() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(d.join("so-1.raw").is_file());
        // The same song asked for again (the queue changed elsewhere): not fetched again.
        let mut again = plan.clone();
        again.cap = MAX_BYTES - 1;
        tx.send(again).unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let _ = fs::remove_dir_all(&d);
    }
}
