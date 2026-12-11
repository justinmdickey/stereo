//! The stereo-radio server's genre cleanup (`/v1/genres/*`) as the app uses it. Mirrors Android's `GenreClean.kt`.
//!
//! The server maps every raw library tag to canonical genres ("Hip-Hop", "Rap" and "hip hop" are all `hip hop`),
//! puts each canonical genre in a family and a parent tree, categorises every album, and sends the similarity edges for
//! the genre map. A `Store` holds the last good answers (kept on disk, so the Library is cleaned before the first
//! request returns) and merges the albums incrementally (`since=version`). Without a store (server unreachable, or
//! `ready:false` because it has not seen a credentialed request yet) the app keeps its old behaviour: raw tags plus the
//! generated `genre_knowledge`. Whether an album's genres came from its artist is internal (`a`); the UI never shows it.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::Genre;
use crate::genre_map::{self, CleanGenre};

/// How often the Library re-checks the server (seconds).
pub const REFRESH_SECS: u64 = 600;
/// A full album fetch instead of an increment, now and then, so a missed `removed` cannot linger (seconds).
pub const FULL_EVERY_SECS: i64 = 7 * 24 * 3600;
/// Page size for `/v1/genres/albums`.
pub const PAGE: usize = 2000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Canon {
    pub label: String,
    pub family: String,
    #[serde(default)]
    pub parents: Vec<String>,
    #[serde(default)]
    pub ancestors: Vec<String>,
    #[serde(default)]
    pub albums: u32,
    #[serde(default)]
    pub songs: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RawTag {
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub stage: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AlbumCats {
    pub g: Vec<String>,
    /// Some genres came from the artist. Internal only.
    #[serde(default)]
    pub a: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    /// Radio server + account: a cache from another one is never read.
    pub key: String,
    /// `version` of `/clean`; the cache is "keyed" by it.
    pub version: f64,
    pub raw: HashMap<String, RawTag>,
    pub canon: HashMap<String, Canon>,
    pub graph_version: f64,
    pub graph_nodes: Vec<String>,
    pub graph_edges: Vec<(usize, usize, f64)>,
    pub albums_version: f64,
    pub albums: HashMap<String, AlbumCats>,
    /// Unix seconds of the last full album fetch.
    pub full_at: i64,
    #[serde(skip)]
    raw_ci: HashMap<String, String>,
}

/// One row of the genre list: a canonical genre (or a raw tag the server could not place).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Canonical key, or the raw tag itself for an unplaced one.
    pub key: String,
    pub label: String,
    pub family: String,
    pub albums: u32,
    pub songs: u32,
    /// The raw library tags that map here (what Subsonic's `genre` parameter understands).
    pub tags: Vec<String>,
    /// True for an unplaced raw tag.
    pub raw: bool,
}

fn lc(s: &str) -> String {
    s.trim().to_lowercase()
}

fn as_f64(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

impl Store {
    pub fn new(key: &str) -> Store {
        Store { key: key.to_string(), ..Default::default() }
    }

    /// Usable for the Library: the server has built its genres.
    pub fn ready(&self) -> bool {
        !self.canon.is_empty() && self.version > 0.0
    }

    /// The map can use the server's graph.
    pub fn graph_ready(&self) -> bool {
        self.ready() && !self.graph_nodes.is_empty()
    }

    fn reindex(&mut self) {
        self.raw_ci = self.raw.keys().map(|k| (lc(k), k.clone())).collect();
    }

    /// Read a `/clean` answer; false when it is not ready (the store is left alone).
    pub fn apply_clean(&mut self, v: &Value) -> bool {
        if !v.get("ready").and_then(Value::as_bool).unwrap_or(false) {
            return false;
        }
        let mut raw = HashMap::new();
        if let Some(o) = v.get("raw").and_then(Value::as_object) {
            for (k, r) in o {
                raw.insert(k.clone(), RawTag { to: strings(r.get("to")).iter().map(|s| lc(s)).collect(), stage: r.get("stage").and_then(Value::as_str).unwrap_or("").to_string() });
            }
        }
        let mut canon = HashMap::new();
        if let Some(o) = v.get("canonical").and_then(Value::as_object) {
            for (k, c) in o {
                canon.insert(
                    lc(k),
                    Canon {
                        label: c.get("label").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(k).to_string(),
                        family: c.get("family").and_then(Value::as_str).unwrap_or(genre_map::OTHER).to_string(),
                        parents: strings(c.get("parents")).iter().map(|s| lc(s)).collect(),
                        ancestors: strings(c.get("ancestors")).iter().map(|s| lc(s)).collect(),
                        albums: as_f64(c, "albums") as u32,
                        songs: as_f64(c, "songs") as u32,
                    },
                );
            }
        }
        self.raw = raw;
        self.canon = canon;
        self.version = as_f64(v, "version");
        self.reindex();
        true
    }

    /// Read a `/graph` answer (node ids index the edges).
    pub fn apply_graph(&mut self, v: &Value) -> bool {
        let nodes: Vec<String> = v.get("nodes").and_then(Value::as_array).map(|a| a.iter().filter_map(|n| n.get("id").and_then(Value::as_str).map(lc)).collect()).unwrap_or_default();
        if nodes.is_empty() || v.get("ready").and_then(Value::as_bool) == Some(false) {
            return false;
        }
        let at: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
        let mut edges = Vec::new();
        if let Some(a) = v.get("edges").and_then(Value::as_array) {
            for e in a {
                let Some(e) = e.as_array() else { continue };
                let (Some(x), Some(y), Some(w)) = (e.first().and_then(Value::as_str), e.get(1).and_then(Value::as_str), e.get(2).and_then(Value::as_f64)) else { continue };
                if let (Some(&i), Some(&j)) = (at.get(lc(x).as_str()), at.get(lc(y).as_str())) {
                    edges.push((i, j, w));
                }
            }
        }
        self.graph_nodes = nodes;
        self.graph_edges = edges;
        self.graph_version = as_f64(v, "version");
        true
    }

    /// Merge an `/albums` page: a full answer replaces the table (`first` = the first page of it), an increment upserts
    /// and drops `removed`. Returns false when the answer is not ready.
    pub fn apply_albums(&mut self, v: &Value, first: bool) -> bool {
        if !v.get("ready").and_then(Value::as_bool).unwrap_or(false) {
            return false;
        }
        let full = v.get("full").and_then(Value::as_bool).unwrap_or(false);
        if full && first {
            self.albums.clear();
        }
        if let Some(o) = v.get("albums").and_then(Value::as_object) {
            for (id, a) in o {
                self.albums.insert(id.clone(), AlbumCats { g: strings(a.get("g")).iter().map(|s| lc(s)).collect(), a: as_f64(a, "a") > 0.0 });
            }
        }
        for id in strings(v.get("removed")) {
            self.albums.remove(&id);
        }
        self.albums_version = as_f64(v, "version");
        true
    }

    /// The canonical genres a raw tag was mapped to (exact tag first, then ignoring case). Empty = junk or unplaced.
    pub fn canon_of_raw(&self, tag: &str) -> Vec<&str> {
        let r = self.raw.get(tag).or_else(|| self.raw_ci.get(&lc(tag)).and_then(|k| self.raw.get(k)));
        r.map(|r| r.to.iter().map(String::as_str).filter(|k| self.canon.contains_key(*k)).collect()).unwrap_or_default()
    }

    /// The server called this tag junk (URLs, "Other", digits).
    fn server_junk(&self, tag: &str) -> bool {
        match self.raw.get(tag).or_else(|| self.raw_ci.get(&lc(tag)).and_then(|k| self.raw.get(k))) {
            Some(r) => r.stage == "junk" || r.stage == "llm_junk",
            None => false,
        }
    }

    /// The Library's genre list: the server's canonical genres that have albums, with the raw tags that map to each (from
    /// `raw_genres`, the library's `getGenres`), plus the raw tags the server has not placed. Biggest first.
    pub fn list(&self, raw_genres: &[Genre]) -> Vec<Entry> {
        let mut tags: HashMap<&str, Vec<(String, u32)>> = HashMap::new();
        let mut loose: Vec<Entry> = Vec::new();
        for g in raw_genres {
            let name = g.value.trim();
            if name.is_empty() {
                continue;
            }
            let to = self.canon_of_raw(name);
            if !to.is_empty() {
                for k in to {
                    tags.entry(k).or_default().push((name.to_string(), g.song_count));
                }
            } else if !self.server_junk(name) && !genre_map::is_junk(name) {
                loose.push(Entry { key: name.to_string(), label: name.to_string(), family: genre_map::OTHER.to_string(), albums: g.album_count, songs: g.song_count, tags: vec![name.to_string()], raw: true });
            }
        }
        let mut out: Vec<Entry> = self
            .canon
            .iter()
            .filter(|(_, c)| c.albums > 0)
            .map(|(k, c)| {
                let mut t = tags.remove(k.as_str()).unwrap_or_default();
                t.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                Entry { key: k.clone(), label: c.label.clone(), family: c.family.clone(), albums: c.albums, songs: c.songs, tags: t.into_iter().map(|x| x.0).collect(), raw: false }
            })
            .collect();
        // an unplaced raw tag that spells a canonical label is that genre, not a second entry
        let have: HashSet<String> = out.iter().map(|e| lc(&e.label)).collect();
        out.extend(loose.into_iter().filter(|e| !have.contains(&lc(&e.label))));
        out.sort_by(|a, b| b.songs.cmp(&a.songs).then(a.label.cmp(&b.label)));
        out
    }

    /// The canonical key a genre name stands for: a canonical key or label, or a raw tag the server mapped.
    pub fn resolve(&self, name: &str) -> Option<String> {
        let k = lc(name);
        if self.canon.contains_key(&k) {
            return Some(k);
        }
        if let Some((k, _)) = self.canon.iter().find(|(_, c)| lc(&c.label) == lc(name)) {
            return Some(k.clone());
        }
        self.canon_of_raw(name).first().map(|s| s.to_string())
    }

    /// `key` and every genre below it in the tree.
    pub fn with_descendants(&self, key: &str) -> HashSet<String> {
        let mut s: HashSet<String> = self.canon.iter().filter(|(_, c)| c.ancestors.iter().any(|a| a == key)).map(|(k, _)| k.clone()).collect();
        s.insert(key.to_string());
        s
    }

    /// Album ids in genre `key`; with `sub`, also those of its subgenres. An album in several of them counts once.
    pub fn album_ids(&self, key: &str, sub: bool) -> Vec<String> {
        let set = if sub { self.with_descendants(key) } else { HashSet::from([key.to_string()]) };
        let mut ids: Vec<String> = self.albums.iter().filter(|(_, a)| a.g.iter().any(|g| set.contains(g))).map(|(id, _)| id.clone()).collect();
        ids.sort();
        ids
    }

    /// The raw tags to ask Subsonic for songs of canonical genre `key` (and its subgenres with `sub`), biggest first.
    pub fn raw_tags(&self, key: &str, sub: bool) -> Vec<String> {
        let set = if sub { self.with_descendants(key) } else { HashSet::from([key.to_string()]) };
        let mut v: Vec<&String> = self.raw.iter().filter(|(_, r)| r.to.iter().any(|t| set.contains(t))).map(|(k, _)| k).collect();
        v.sort();
        v.into_iter().cloned().collect()
    }

    /// The map's input: canonical genres with albums, and the server's edges between them.
    pub fn map_input(&self) -> (Vec<CleanGenre>, Vec<(usize, usize, f64)>) {
        let mut at: HashMap<&str, usize> = HashMap::new();
        let mut genres = Vec::new();
        let mut remap = vec![usize::MAX; self.graph_nodes.len()];
        for (i, id) in self.graph_nodes.iter().enumerate() {
            let Some(c) = self.canon.get(id) else { continue };
            if c.albums == 0 {
                continue;
            }
            at.insert(id.as_str(), genres.len());
            remap[i] = genres.len();
            genres.push(CleanGenre { label: c.label.clone(), family: c.family.clone(), songs: c.songs, albums: c.albums });
        }
        let edges = self.graph_edges.iter().filter_map(|&(a, b, w)| match (remap.get(a), remap.get(b)) {
            (Some(&x), Some(&y)) if x != usize::MAX && y != usize::MAX => Some((x, y, w)),
            _ => None,
        });
        let edges = edges.collect();
        (genres, edges)
    }
}

/// What the genre list shows: the cleaned genres when the store is ready, otherwise the library's raw tags untouched (the
/// app never gets worse offline or against a server that has not built its genres yet). Biggest first.
pub fn view_list(store: Option<&Store>, raw: &[Genre]) -> Vec<Genre> {
    let mut v: Vec<Genre> = match store.filter(|s| s.ready()) {
        Some(s) => s.list(raw).into_iter().map(|e| Genre { value: e.label, song_count: e.songs, album_count: e.albums }).collect(),
        None => raw.to_vec(),
    };
    v.sort_by(|x, y| y.song_count.cmp(&x.song_count).then(x.value.cmp(&y.value)));
    v
}

/// Cache file for the store.
pub fn cache_path() -> std::path::PathBuf {
    dirs::cache_dir().unwrap_or_else(|| std::path::PathBuf::from("/tmp")).join("stereo").join("genres-clean.json")
}

pub fn load(path: &std::path::Path, key: &str) -> Option<Store> {
    let mut s: Store = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if s.key != key || !s.ready() {
        return None;
    }
    s.reindex();
    Some(s)
}

pub fn save(path: &std::path::Path, s: &Store) {
    if let Ok(b) = serde_json::to_vec(s) {
        crate::config::write_atomic(path, &b);
    }
}

/// What a refresh found.
#[derive(Debug)]
pub enum Refresh {
    /// Same version as the cache.
    Unchanged,
    /// A new store (its version differs).
    Updated(Store),
    /// The server has no genres yet (or answered garbage): keep what is cached.
    NotReady,
}

/// Fetch what changed since `old`. Cleans first (cheap), then the graph and the albums (since the cached albums'
/// version, or everything when there is none or the last full fetch is old).
pub async fn refresh(api: &crate::radio_api::RadioApi, old: Option<&Store>, key: &str, now: i64) -> crate::api::Result<Refresh> {
    let clean = api.genres_json("/v1/genres/clean", &[]).await?;
    let mut s = old.cloned().unwrap_or_else(|| Store::new(key));
    let was = s.version;
    if !s.apply_clean(&clean) {
        return Ok(Refresh::NotReady);
    }
    if old.is_some() && (s.version - was).abs() < 1e-9 && s.albums_version > 0.0 {
        return Ok(Refresh::Unchanged);
    }
    if let Ok(g) = api.genres_json("/v1/genres/graph", &[]).await {
        s.apply_graph(&g);
    }
    let full = old.is_none() || s.albums_version <= 0.0 || now - s.full_at > FULL_EVERY_SECS;
    let since = if full { None } else { Some(s.albums_version) };
    let mut offset = 0usize;
    let mut first = true;
    loop {
        let mut q: Vec<(&str, String)> = vec![("limit", PAGE.to_string()), ("offset", offset.to_string())];
        if let Some(v) = since {
            q.push(("since", format!("{v}")));
        }
        let page = api.genres_json("/v1/genres/albums", &q).await?;
        if !s.apply_albums(&page, first && full) {
            return Ok(Refresh::NotReady);
        }
        first = false;
        match page.get("next").and_then(Value::as_u64) {
            Some(n) if (n as usize) > offset => offset = n as usize,
            _ => break,
        }
    }
    if full {
        s.full_at = now;
    }
    s.key = key.to_string();
    Ok(Refresh::Updated(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn clean() -> Value {
        json!({"ready": true, "version": 100.0,
          "raw": {
            "Hip-Hop": {"to": ["hip hop"], "stage": "alias"}, "Rap": {"to": ["hip hop"], "stage": "alias"}, "hip hop": {"to": ["hip hop"], "stage": "exact"},
            "Chicago Blues": {"to": ["blues"], "stage": "token"}, "Blues": {"to": ["blues"], "stage": "exact"},
            "Delta Blues": {"to": ["delta blues"], "stage": "exact"},
            "www.example.invalid": {"to": [], "stage": "junk"}, "Zanthem": {"to": [], "stage": "unmapped"}},
          "canonical": {
            "hip hop": {"label": "Hip hop", "family": "Hip hop", "parents": [], "ancestors": [], "albums": 5, "songs": 50},
            "blues": {"label": "Blues", "family": "Blues", "parents": [], "ancestors": [], "albums": 3, "songs": 30},
            "delta blues": {"label": "Delta blues", "family": "Blues", "parents": ["blues"], "ancestors": ["blues"], "albums": 1, "songs": 9},
            "country blues": {"label": "Country blues", "family": "Blues", "parents": ["blues"], "ancestors": ["blues"], "albums": 0, "songs": 0}}})
    }
    fn g(v: &str, songs: u32, albums: u32) -> Genre {
        Genre { value: v.into(), song_count: songs, album_count: albums }
    }
    fn store() -> Store {
        let mut s = Store::new("k");
        assert!(s.apply_clean(&clean()));
        s.apply_graph(&json!({"version": 100.0, "nodes": [{"id": "hip hop", "family": "Hip hop", "albums": 5}, {"id": "blues", "family": "Blues", "albums": 3}, {"id": "delta blues", "family": "Blues", "albums": 1}, {"id": "country blues", "family": "Blues", "albums": 0}],
            "edges": [["blues", "delta blues", 0.9, 0.5, 1.0, 0.0], ["blues", "country blues", 0.8, 0.5, 1.0, 0.0], ["hip hop", "blues", 0.12, 0.1, 0.0, 0.3]]}));
        s.apply_albums(&json!({"ready": true, "version": 100.0, "full": true, "albums": {
            "al-1": {"g": ["hip hop"], "f": ["Hip hop"], "a": 0}, "al-2": {"g": ["blues", "hip hop"], "f": ["Blues", "Hip hop"], "a": 0},
            "al-3": {"g": ["delta blues"], "f": ["Blues"], "a": 1}, "al-4": {"g": ["blues"], "f": ["Blues"], "a": 0}}, "removed": []}), true);
        s
    }

    #[test]
    fn not_ready_changes_nothing() {
        let mut s = Store::new("k");
        assert!(!s.apply_clean(&json!({"ready": false, "status": {}})));
        assert!(!s.ready());
        assert!(!s.apply_albums(&json!({"ready": false}), true));
        assert!(!s.apply_graph(&json!({"ready": false, "nodes": [], "edges": []})));
    }

    #[test]
    fn raw_tags_merge_into_canonical_genres() {
        let s = store();
        let raw = vec![g("Hip-Hop", 30, 3), g("Rap", 15, 2), g("hip hop", 5, 1), g("Chicago Blues", 12, 1), g("Blues", 18, 2), g("Delta Blues", 9, 1), g("www.example.invalid", 9, 1), g("Zanthem", 4, 1), g("Other", 3, 1)];
        let l = s.list(&raw);
        let labels: Vec<&str> = l.iter().map(|e| e.label.as_str()).collect();
        // three spellings are one entry; junk and the empty-album ancestor are gone; the unplaced tag stays; "Other" is junk
        assert_eq!(labels, vec!["Hip hop", "Blues", "Delta blues", "Zanthem"]);
        assert_eq!(l[0].tags, vec!["Hip-Hop", "Rap", "hip hop"]);
        assert_eq!(l[0].albums, 5);
        assert_eq!(l[1].tags, vec!["Blues", "Chicago Blues"]);
        assert!(l[3].raw && l[3].tags == vec!["Zanthem"]);
        assert_eq!(l[0].family, "Hip hop");
    }

    #[test]
    fn falls_back_to_raw_tags_without_a_ready_store() {
        let raw = vec![g("rap", 5, 1), g("Hip-Hop", 30, 3), g("Other", 1, 1)];
        // no store, or a store the server has not filled: the raw list, only sorted
        for st in [None, Some(Store::new("k"))] {
            let l = view_list(st.as_ref(), &raw);
            assert_eq!(l.iter().map(|x| x.value.as_str()).collect::<Vec<_>>(), vec!["Hip-Hop", "rap", "Other"]);
        }
        // a ready store cleans the same list
        let l = view_list(Some(&store()), &raw);
        assert_eq!(l.iter().map(|x| x.value.as_str()).collect::<Vec<_>>(), vec!["Hip hop", "Blues", "Delta blues"], "the server's genres, not the three raw spellings");
        // and the map has no server graph to use
        assert!(!Store::new("k").graph_ready());
    }

    #[test]
    fn resolves_names() {
        let s = store();
        assert_eq!(s.resolve("Hip hop").as_deref(), Some("hip hop"));
        assert_eq!(s.resolve("rap").as_deref(), Some("hip hop"));
        assert_eq!(s.resolve("chicago blues").as_deref(), Some("blues"));
        assert_eq!(s.resolve("Zanthem"), None);
    }

    #[test]
    fn albums_with_subgenres_and_multi_membership() {
        let s = store();
        assert_eq!(s.album_ids("blues", false), vec!["al-2", "al-4"]);
        assert_eq!(s.album_ids("blues", true), vec!["al-2", "al-3", "al-4"]);
        assert_eq!(s.album_ids("hip hop", true), vec!["al-1", "al-2"]);
        // al-2 is in two genres and shows in both
        assert!(s.album_ids("hip hop", false).contains(&"al-2".to_string()) && s.album_ids("blues", false).contains(&"al-2".to_string()));
        assert_eq!(s.raw_tags("blues", true), vec!["Blues", "Chicago Blues", "Delta Blues"]);
    }

    #[test]
    fn incremental_albums_upsert_and_remove() {
        let mut s = store();
        s.apply_albums(&json!({"ready": true, "version": 200.0, "full": false, "albums": {"al-1": {"g": ["blues"], "f": ["Blues"], "a": 0}, "al-9": {"g": ["hip hop"], "f": [], "a": 0}}, "removed": ["al-4"]}), true);
        assert_eq!(s.albums_version, 200.0);
        assert_eq!(s.album_ids("blues", false), vec!["al-1", "al-2"]);
        assert!(s.album_ids("hip hop", false).contains(&"al-9".to_string()));
        assert!(!s.albums.contains_key("al-4"));
        // a full answer replaces everything
        s.apply_albums(&json!({"ready": true, "version": 300.0, "full": true, "albums": {"al-5": {"g": ["blues"], "f": [], "a": 0}}, "removed": []}), true);
        assert_eq!(s.albums.len(), 1);
    }

    #[test]
    fn paged_full_answer_keeps_earlier_pages() {
        let mut s = Store::new("k");
        s.apply_albums(&json!({"ready": true, "version": 1.0, "full": true, "albums": {"a": {"g": ["x"]}}, "next": 1}), true);
        s.apply_albums(&json!({"ready": true, "version": 1.0, "full": true, "albums": {"b": {"g": ["x"]}}}), false);
        assert_eq!(s.albums.len(), 2);
    }

    #[test]
    fn map_input_drops_empty_genres_and_their_edges() {
        let s = store();
        let (genres, edges) = s.map_input();
        assert_eq!(genres.len(), 3);
        assert!(genres.iter().all(|g| g.label != "Country blues"));
        assert_eq!(edges.len(), 2);
        assert!(edges.iter().all(|&(a, b, _)| a < 3 && b < 3));
    }

    #[test]
    fn cache_round_trip_and_key() {
        let s = store();
        let dir = std::env::temp_dir().join(format!("stereo-gc-{}", std::process::id()));
        let p = dir.join("c.json");
        save(&p, &s);
        let back = load(&p, "k").expect("loads");
        assert_eq!(back.version, 100.0);
        assert_eq!(back.albums.len(), 4);
        assert_eq!(back.canon_of_raw("RAP"), vec!["hip hop"], "case-insensitive index rebuilt");
        assert!(load(&p, "someone else").is_none());
        assert!(load(&dir.join("missing.json"), "k").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_graph_uses_server_families_and_edges() {
        let s = store();
        let (genres, edges) = s.map_input();
        let gr = genre_map::build_clean(&genres, &edges);
        assert_eq!(gr.nodes.len(), 3);
        let fam = |n: &str| gr.fams[gr.nodes.iter().find(|x| x.name == n).unwrap().fam].name.clone();
        assert_eq!(fam("Hip hop"), "Hip hop");
        assert_eq!(fam("Delta blues"), "Blues");
        let (b, d) = (gr.nodes.iter().position(|n| n.name == "Blues").unwrap(), gr.nodes.iter().position(|n| n.name == "Delta blues").unwrap());
        let e = gr.edges.iter().find(|e| (e.a, e.b) == (b.min(d), b.max(d))).expect("server edge kept");
        assert!((e.w - 0.9).abs() < 1e-9 && !e.weak);
        // the 0.12 hip hop - blues edge is the faint kind
        assert!(gr.edges.iter().any(|e| e.weak));
    }

    #[test]
    fn server_family_wins_over_the_built_in_table() {
        // the table would read "Dub step" as Electronic; the server says Reggae
        let genres = vec![CleanGenre { label: "Roots dub".into(), family: "Reggae".into(), songs: 10, albums: 2 }, CleanGenre { label: "Odd thing".into(), family: "Nonsense".into(), songs: 5, albums: 1 }];
        let gr = genre_map::build_clean(&genres, &[(0, 1, 0.5)]);
        let name = |l: &str| gr.fams[gr.nodes.iter().find(|n| n.name == l).unwrap().fam].name.clone();
        assert_eq!(name("Roots dub"), "Reggae");
        assert_eq!(name("Odd thing"), "Other");
    }

    /// A throwaway HTTP server: answers by path from `routes`, records every request target.
    fn serve(routes: Vec<(&'static str, String)>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut c) = conn else { break };
                let mut buf = [0u8; 4096];
                let n = c.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let target = req.split_whitespace().nth(1).unwrap_or("").to_string();
                log.lock().unwrap().push(target.clone());
                let path = target.split('?').next().unwrap_or("");
                let body = routes.iter().find(|r| r.0 == path).map(|r| r.1.clone()).unwrap_or_else(|| "{}".into());
                let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
            }
        });
        (base, seen)
    }

    fn page(version: f64, full: bool, albums: Value, next: Option<u64>) -> String {
        let mut v = json!({"ready": true, "version": version, "full": full, "albums": albums, "removed": []});
        if let Some(n) = next {
            v["next"] = json!(n);
        }
        v.to_string()
    }

    #[tokio::test]
    async fn refresh_sends_auth_pages_albums_and_goes_incremental() {
        let graph = json!({"version": 100.0, "nodes": [{"id": "blues", "family": "Blues", "albums": 3}], "edges": []}).to_string();
        let (base, seen) = serve(vec![
            ("/v1/genres/clean", clean().to_string()),
            ("/v1/genres/graph", graph),
            ("/v1/genres/albums", page(100.0, true, json!({"al-1": {"g": ["blues"], "f": ["Blues"], "a": 0}}), None)),
        ]);
        let api = crate::radio_api::RadioApi::new(&base, crate::api::Client::new("https://nd.example", "alice", "sesame"));
        let Refresh::Updated(s) = refresh(&api, None, "k", 1000).await.unwrap() else { panic!("first fetch updates") };
        assert!(s.ready() && s.graph_ready());
        assert_eq!(s.albums.len(), 1);
        assert_eq!(s.full_at, 1000);
        let reqs = seen.lock().unwrap().clone();
        // every call carries the Subsonic u/t/s, or the server would stay {"ready": false}
        assert!(reqs.iter().all(|r| r.contains("u=alice") && r.contains("&t=") && r.contains("&s=")), "{reqs:?}");
        assert!(!reqs.iter().any(|r| r.contains("since=")), "first fetch is full: {reqs:?}");
        // same version again: nothing to do and no album request
        let before = seen.lock().unwrap().len();
        assert!(matches!(refresh(&api, Some(&s), "k", 2000).await.unwrap(), Refresh::Unchanged));
        assert_eq!(seen.lock().unwrap().len(), before + 1, "only /clean was asked");
    }

    #[tokio::test]
    async fn refresh_with_a_new_version_asks_for_changes_since_the_cached_one() {
        let mut c = clean();
        c["version"] = json!(200.0);
        let (base, seen) = serve(vec![
            ("/v1/genres/clean", c.to_string()),
            ("/v1/genres/albums", page(200.0, false, json!({"al-9": {"g": ["blues"], "f": [], "a": 0}}), None)),
        ]);
        let api = crate::radio_api::RadioApi::new(&base, crate::api::Client::new("https://nd.example", "alice", "sesame"));
        let mut old = store();
        old.full_at = 1000;
        let Refresh::Updated(s) = refresh(&api, Some(&old), "k", 2000).await.unwrap() else { panic!("new version updates") };
        assert_eq!(s.version, 200.0);
        assert!(s.albums.contains_key("al-9") && s.albums.contains_key("al-1"), "increment merged into the old table");
        assert_eq!(s.full_at, 1000);
        assert!(seen.lock().unwrap().iter().any(|r| r.starts_with("/v1/genres/albums") && r.contains("since=100")));
        // an old full fetch is redone in full
        let (base, seen) = serve(vec![("/v1/genres/clean", c.to_string()), ("/v1/genres/albums", page(200.0, true, json!({"al-1": {"g": ["blues"], "f": [], "a": 0}}), None))]);
        let api = crate::radio_api::RadioApi::new(&base, crate::api::Client::new("https://nd.example", "alice", "sesame"));
        old.full_at = 1000;
        let Refresh::Updated(s) = refresh(&api, Some(&old), "k", 1000 + FULL_EVERY_SECS + 5).await.unwrap() else { panic!() };
        assert_eq!(s.albums.len(), 1);
        assert!(!seen.lock().unwrap().iter().any(|r| r.contains("since=")));
    }

    #[tokio::test]
    async fn refresh_not_ready_keeps_the_cache_and_a_dead_server_is_an_error() {
        let (base, _) = serve(vec![("/v1/genres/clean", json!({"ready": false}).to_string())]);
        let api = crate::radio_api::RadioApi::new(&base, crate::api::Client::new("https://nd.example", "alice", "sesame"));
        assert!(matches!(refresh(&api, Some(&store()), "k", 1).await.unwrap(), Refresh::NotReady));
        let dead = crate::radio_api::RadioApi::new("http://127.0.0.1:1", crate::api::Client::new("https://nd.example", "alice", "sesame"));
        assert!(refresh(&dead, Some(&store()), "k", 1).await.is_err());
    }
}
