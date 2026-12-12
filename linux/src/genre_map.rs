//! Genre map: a graph of genres built client-side from the library (docs/design.md, "Genre map"). The Android app
//! (`GenreMap.kt`) runs the same algorithm with the same constants, so both draw the same picture.
//!
//! Genre tags are first merged when they only differ by case, spaces, hyphens, "&"/"and" or "alt"/"alternative"
//! (`genre_key`); the merged node carries the name of its biggest variant. Every merged genre is a node. Two genres overlap on albums (both tag an album) and on artists (an artist has albums in both);
//! the weight is the Jaccard of the pooled albums + artists. A strong edge needs 2 shared albums or 2 shared artists
//! and `MIN_JACCARD`; each node keeps its `PER_NODE` strongest. A node left without any edge is attached to its best
//! partner by a weak edge (any single shared album or artist). One still alone is then linked by knowledge instead:
//! its name contains another genre's name ("Chicago Blues" -> "Blues") or a built-in parent table (`genre_knowledge`)
//! names its parent genre (or, if that is not shown, a shown sibling). Tags are first read through the alias table
//! ("Alt. Rock", translations) and junk tags (URLs, "Other", digits) never become nodes. Knowledge edges are weak
//! (faint, a softer spring) and also tie small components to the main graph; genres nothing is known about stay
//! alone. Communities come from deterministic label propagation (they light up as a group); the layout is ONE
//! fixed-iteration Fruchterman-Reingold run from a seeded start (each family in its own sector) with every genre pulled
//! to its family's centroid, normalised to -1..1. Same input, same output.
//!
//! Semantic zoom: every genre belongs to a family (`family_of`: Rock, Electronic, ... Other; the table's parents walked
//! to a top-level genre, with an override map as the seam for the server's cleaned families). A `Family` is a bubble
//! at the centroid of its members, sized by song count, tied to other families by aggregated `FamEdge`s. Zoomed out
//! (`lod_level` 0) only the bubbles show; zooming into an area splits the families there into their major genres
//! (level 1, the song threshold `min_size` falls with zoom) and then every genre (level 2). `lod_targets` says what is
//! visible for a zoom and viewport; the views ease towards it (`ease`) so the change is a cross-fade, and place a
//! member between its family's centroid and its own position by how far the family has opened.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::genre_knowledge as gk;

pub const PER_NODE: usize = 3;
pub const MIN_JACCARD: f64 = 0.04;
pub const MIN_SHARED: u32 = 2;
const ITERATIONS: usize = 300;
/// Weight carried by a knowledge edge (name or parent link); library overlap edges are always heavier in practice.
pub const KNOW_W: f64 = 0.02;
/// Knowledge links added for a node that has no edge at all.
const KNOW_PER_NODE: usize = 2;
/// Spring strength of a weak edge in the layout (a strong one is `0.4 + w`).
const WEAK_SPRING: f64 = 0.22;
/// Community slots; communities ranked beyond this (and genres without one) share the last, "grey" slot.
pub const PALETTE_LEN: usize = 8;
/// Spring strength pulling a genre to its family's centroid in the layout.
const FAMILY_PULL: f64 = 1.2;
/// Extra repulsion between genres of different families, so the clusters keep apart.
const FAMILY_REPEL: f64 = 2.5;
/// Each family keeps its strongest `FAM_PER` links to other families.
pub const FAM_PER: usize = 3;
/// Zoom at which families start to split into their major genres (level 1) and at which every genre shows (level 2).
pub const Z_MAJOR: f64 = 1.7;
pub const Z_ALL: f64 = 3.8;
/// Hysteresis: a level is left only once the zoom is this fraction below the zoom that entered it.
pub const LOD_EXIT: f64 = 0.85;
/// Each open family always shows its biggest genres, whatever the threshold.
pub const ALWAYS_TOP: usize = 2;
/// Per-second rate of the cross-fade easing.
const EASE_RATE: f64 = 9.0;
/// Where a family-zoom ends up: never below `Z_MAJOR * FOCUS_MIN` (so it opens) nor above `Z_ALL * FOCUS_MAX`.
const FOCUS_MIN: f64 = 1.25;
const FOCUS_MAX: f64 = 0.9;
/// Screen-space radius (px / dp) within which the pointer reveals nearby genre names, at zoom 1.
pub const PROX_REACH: f64 = 120.0;

/// Family colours, by position in `genre_knowledge::FAMILIES`; the last slot is "Other" (grey).
pub const FAMILY_COLORS: [&str; 18] = [
    "#D9776A", "#6FB6C9", "#E9B949", "#B397DB", "#8B93A8", "#E0558C", "#E08FB0", "#93C47D", "#D6925C", "#5B7FD6", "#C46BD0", "#E3D8A3", "#4FB3A3", "#F0A050", "#7BC043", "#A0845C", "#9AA5B1", "#6B6B6B",
];
pub const OTHER: &str = "Other";

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub songs: u32,
    pub albums: u32,
    /// Layout position, -1..1.
    pub x: f64,
    pub y: f64,
    /// 0..1, the square root of the song count over the biggest node's.
    pub size: f64,
    /// Community rank (`PALETTE_LEN` = none): the community, which lights up as a group.
    pub color: usize,
    /// Index into `Graph::fams`.
    pub fam: usize,
    /// Position among its family's members, biggest first (0 = the biggest).
    pub rank: usize,
}

/// A family bubble: the genres that start from one top-level genre, at their centroid.
#[derive(Debug, Clone, PartialEq)]
pub struct Family {
    pub name: String,
    /// Index into `FAMILY_COLORS`.
    pub color: usize,
    /// Centroid of the members' layout positions.
    pub x: f64,
    pub y: f64,
    pub songs: u32,
    pub albums: u32,
    /// 0..1, the square root of the song count over the biggest family's.
    pub size: f64,
    /// Member node indexes, biggest first.
    pub members: Vec<usize>,
    /// Distance from the centroid to the furthest member (layout units).
    pub spread: f64,
}

/// Aggregated link between two families: `w` is the sum of the weights of the genre edges across them, `n` their count.
#[derive(Debug, Clone, PartialEq)]
pub struct FamEdge {
    pub a: usize,
    pub b: usize,
    pub w: f64,
    pub n: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub a: usize,
    pub b: usize,
    /// Pooled Jaccard 0..1.
    pub w: f64,
    /// A fallback link below the normal thresholds, drawn fainter.
    pub weak: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// Neighbour node indexes per node.
    pub adj: Vec<Vec<usize>>,
    /// The families that have members, in table order ("Other" last).
    pub fams: Vec<Family>,
    pub fam_edges: Vec<FamEdge>,
}

impl Graph {
    /// The nodes sharing node `i`'s community colour, as a mask. Grey nodes (loners, the tail) are not a group:
    /// for them it is the node and its neighbours.
    pub fn group(&self, i: usize) -> Vec<bool> {
        let c = self.nodes[i].color;
        if c < PALETTE_LEN {
            self.nodes.iter().map(|n| n.color == c).collect()
        } else {
            let mut m = vec![false; self.nodes.len()];
            m[i] = true;
            for &j in &self.adj[i] {
                m[j] = true;
            }
            m
        }
    }
}

/// A genre as the library lists it (`getGenres`).
#[derive(Debug, Clone)]
pub struct GenreIn {
    pub name: String,
    pub songs: u32,
    pub albums: u32,
}

/// One album as the map reads it: its artist id (empty if unknown) and its genre tags.
#[derive(Debug, Clone, Default)]
pub struct AlbumIn {
    pub artist: String,
    pub genres: Vec<String>,
}

/// Deterministic 32-bit LCG (the Kotlin side has the same), 0..1.
struct Lcg(u32);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f64 / 16777216.0
    }
}

/// The words of a genre tag: lower case, "&" read as "and", split on every non-alphanumeric, the word "and" dropped,
/// "alt" read as "alternative".
pub fn tokens(name: &str) -> Vec<String> {
    let lower = name.to_lowercase().replace('&', " and ");
    lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty() && *t != "and")
        .map(|t| if t == "alt" { "alternative".to_string() } else { t.to_string() })
        .collect()
}

/// The merge key of a genre tag: its words joined. "Hip-Hop", "hip hop" and "Hip Hop" agree; so do "Drum & Bass" and
/// "Drum and Bass".
pub fn genre_key(name: &str) -> String {
    let out = tokens(name).concat();
    if out.is_empty() {
        name.trim().to_lowercase()
    } else {
        out
    }
}

/// The built-in tables (`genre_knowledge`) keyed by `genre_key`.
struct Know {
    /// alias key -> canonical name
    alias: HashMap<String, &'static str>,
    /// child key -> parent keys, primary first
    parents: HashMap<String, Vec<String>>,
    /// every key that is a child or a parent
    known: HashSet<String>,
    junk: HashSet<String>,
    /// family start key -> index into `gk::FAMILIES`
    fam_root: HashMap<String, usize>,
}

fn know() -> &'static Know {
    static K: OnceLock<Know> = OnceLock::new();
    K.get_or_init(|| {
        let mut alias = HashMap::new();
        for (c, tags) in gk::ALIASES {
            for t in *tags {
                alias.insert(genre_key(t), *c);
            }
        }
        let mut parents = HashMap::new();
        let mut known = HashSet::new();
        for (c, ps) in gk::PARENTS {
            let k = genre_key(c);
            known.insert(k.clone());
            let v: Vec<String> = ps.iter().map(|p| genre_key(p)).collect();
            known.extend(v.iter().cloned());
            parents.insert(k, v);
        }
        let mut fam_root = HashMap::new();
        for (f, (_, roots)) in gk::FAMILIES.iter().enumerate() {
            for r in *roots {
                fam_root.entry(genre_key(r)).or_insert(f);
            }
        }
        Know { alias, parents, known, junk: gk::JUNK.iter().map(|t| genre_key(t)).collect(), fam_root }
    })
}

/// Tags that are not genres: no letters at all (digits, symbols), a URL or domain, "Other"/"Unknown"/"Genre" and the like.
pub fn is_junk(tag: &str) -> bool {
    let t = tag.trim().to_lowercase();
    if !t.chars().any(|c| c.is_alphabetic()) {
        return true;
    }
    if t.contains("http") || t.contains("www.") || t.contains("://") {
        return true;
    }
    if !t.contains(char::is_whitespace) {
        const TLDS: [&str; 14] = ["com", "net", "org", "ru", "info", "biz", "ua", "de", "cc", "tv", "io", "me", "xyz", "su"];
        if let Some((host, tld)) = t.rsplit_once('.') {
            if !host.is_empty() && TLDS.contains(&tld) {
                return true;
            }
        }
    }
    let k = genre_key(&t);
    know().junk.contains(&k) || gk::JUNK_PARTS.iter().any(|p| k.contains(&genre_key(p)))
}

/// What the map reads a tag as: `None` for junk, the canonical name for a known alias or translation, else the tag.
pub fn canonical(tag: &str) -> Option<String> {
    if is_junk(tag) {
        return None;
    }
    Some(know().alias.get(&genre_key(tag)).map(|c| c.to_string()).unwrap_or_else(|| tag.trim().to_string()))
}

/// Family names in drawing order: the table's, then "Other".
pub fn family_names() -> Vec<&'static str> {
    gk::FAMILIES.iter().map(|f| f.0).chain([OTHER]).collect()
}

/// The family a genre tag belongs to, as an index into `family_names()` ("Other" is the last). `overrides` (genre_key
/// of a name -> family name, as a server would send them) win over the table; a value that is not a family is Other.
/// Otherwise the genre's parents are walked (the primary first, as far as 8 steps) to the first genre that starts a
/// family; a name the table does not list is read through the longest known word run inside it ("Chicago Blues").
pub fn family_index(name: &str, overrides: &HashMap<String, String>) -> usize {
    let other = gk::FAMILIES.len();
    let canon = canonical(name).unwrap_or_else(|| name.to_string());
    let key = genre_key(&canon);
    if let Some(v) = overrides.get(&key) {
        return gk::FAMILIES.iter().position(|f| f.0.eq_ignore_ascii_case(v.trim())).unwrap_or(other);
    }
    family_walk(&key, &tokens(&canon), 0).unwrap_or(other)
}

/// `family_index` as a name (the seam the server's cleaned families will plug into).
#[allow(dead_code)]
pub fn family_of(name: &str, overrides: &HashMap<String, String>) -> &'static str {
    family_names()[family_index(name, overrides)]
}

fn family_walk(key: &str, toks: &[String], depth: usize) -> Option<usize> {
    let k = know();
    if let Some(&f) = k.fam_root.get(key) {
        return Some(f);
    }
    if depth >= 8 {
        return None;
    }
    let parents: Vec<String> = match k.parents.get(key) {
        Some(p) => p.clone(),
        None => parent_keys(key, toks),
    };
    parents.iter().find_map(|p| family_walk(p, &[], depth + 1))
}

/// Build the graph from every merged genre. `albums` is every album's artist and genre tags. `overrides` replaces the
/// built-in family of a genre (see `family_index`); pass an empty map for the table alone.
pub fn build(genres: &[GenreIn], albums: &[AlbumIn], overrides: &HashMap<String, String>) -> Graph {
    // merge tag variants; the node is named after its biggest variant (ties: the smaller name)
    let mut by_key: HashMap<String, Vec<&GenreIn>> = HashMap::new();
    for g in genres {
        if let Some(c) = canonical(&g.name) {
            by_key.entry(genre_key(&c)).or_default().push(g);
        }
    }
    let mut merged: Vec<(String, GenreIn)> = by_key
        .into_iter()
        .map(|(k, mut v)| {
            v.sort_by(|a, b| b.songs.cmp(&a.songs).then(a.name.cmp(&b.name)));
            let songs = v.iter().fold(0u32, |s, g| s.saturating_add(g.songs));
            let albums = v.iter().fold(0u32, |s, g| s.saturating_add(g.albums));
            (k, GenreIn { name: v[0].name.trim().to_string(), songs, albums })
        })
        .collect();
    merged.sort_by(|a, b| b.1.songs.cmp(&a.1.songs).then(a.1.name.cmp(&b.1.name)));
    let n = merged.len();
    if n == 0 {
        return Graph::default();
    }
    let index: HashMap<&str, usize> = merged.iter().enumerate().map(|(i, g)| (g.0.as_str(), i)).collect();
    let mut tag_node: HashMap<&str, Option<usize>> = HashMap::new();

    // overlap on albums (sa) and on artists (sr)
    let mut ca = vec![0u32; n];
    let mut cr = vec![0u32; n];
    let mut shared: HashMap<(usize, usize), (u32, u32)> = HashMap::new();
    let mut by_artist: HashMap<&str, Vec<usize>> = HashMap::new();
    for al in albums {
        let mut ids: Vec<usize> = al.genres.iter().filter_map(|g| *tag_node.entry(g.as_str()).or_insert_with(|| canonical(g).and_then(|c| index.get(genre_key(&c).as_str()).copied()))).collect();
        ids.sort_unstable();
        ids.dedup();
        for (p, &i) in ids.iter().enumerate() {
            ca[i] += 1;
            for &j in &ids[p + 1..] {
                shared.entry((i, j)).or_insert((0, 0)).0 += 1;
            }
        }
        if !al.artist.is_empty() {
            by_artist.entry(al.artist.as_str()).or_default().extend(ids);
        }
    }
    for ids in by_artist.values_mut() {
        ids.sort_unstable();
        ids.dedup();
        for (p, &i) in ids.iter().enumerate() {
            cr[i] += 1;
            for &j in &ids[p + 1..] {
                shared.entry((i, j)).or_insert((0, 0)).1 += 1;
            }
        }
    }
    let weight_of = |i: usize, j: usize, sa: u32, sr: u32| (sa + sr) as f64 / ((ca[i] + ca[j] - sa) + (cr[i] + cr[j] - sr)) as f64;

    // strong candidates per node, strongest first (ties: lower partner index); any overlap at all feeds `best_any`
    let mut cand: Vec<Vec<(f64, usize)>> = vec![Vec::new(); n];
    let mut best_any: Vec<Option<(f64, usize)>> = vec![None; n];
    let mut pairs: Vec<(&(usize, usize), &(u32, u32))> = shared.iter().collect();
    pairs.sort();
    for (&(i, j), &(sa, sr)) in pairs {
        let w = weight_of(i, j, sa, sr);
        for (x, y) in [(i, j), (j, i)] {
            if best_any[x].map(|b| w > b.0 + 1e-12).unwrap_or(true) {
                best_any[x] = Some((w, y));
            }
        }
        if sa < MIN_SHARED && sr < MIN_SHARED {
            continue;
        }
        if w < MIN_JACCARD {
            continue;
        }
        cand[i].push((w, j));
        cand[j].push((w, i));
    }
    let mut keep: Vec<(usize, usize)> = Vec::new();
    let mut weight: HashMap<(usize, usize), (f64, bool)> = HashMap::new();
    for (i, c) in cand.iter_mut().enumerate() {
        c.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then(a.1.cmp(&b.1)));
        for &(w, j) in c.iter().take(PER_NODE) {
            let key = (i.min(j), i.max(j));
            if weight.insert(key, (w, false)).is_none() {
                keep.push(key);
            }
        }
    }
    // every node with any overlap gets at least one edge: the weak fallback, in node order
    let mut degree = vec![0usize; n];
    for &(a, b) in &keep {
        degree[a] += 1;
        degree[b] += 1;
    }
    for i in 0..n {
        if degree[i] > 0 {
            continue;
        }
        if let Some((w, j)) = best_any[i] {
            let key = (i.min(j), i.max(j));
            weight.insert(key, (w, true));
            keep.push(key);
            degree[i] += 1;
            degree[j] += 1;
        }
    }
    add_knowledge_edges(&merged, &index, &mut keep, &mut weight, &mut degree);
    keep.sort_unstable();
    let edges: Vec<Edge> = keep.iter().map(|&(a, b)| Edge { a, b, w: weight[&(a, b)].0, weak: weight[&(a, b)].1 }).collect();

    let raw_fam: Vec<usize> = merged.iter().map(|g| family_index(&g.1.name, overrides)).collect();
    finish(&merged, edges, raw_fam)
}

/// A genre as the server cleaned it: its label, family and counts (`/v1/genres/clean`, `/v1/genres/graph`).
#[derive(Debug, Clone)]
pub struct CleanGenre {
    pub label: String,
    pub family: String,
    pub songs: u32,
    pub albums: u32,
}

/// Edges at or under this weight are drawn as the faint fallback links.
pub const CLEAN_WEAK: f64 = 0.15;

/// Build the graph from the server's cleaned genres and edges (`(a, b, w)` indexes into `genres`, w 0..1). The nodes are
/// the canonical genres; families come from the server through `family_index`'s overrides seam. Layout, communities and
/// the family bubbles are the same code as `build`, so the picture reads the same.
pub fn build_clean(genres: &[CleanGenre], edges: &[(usize, usize, f64)]) -> Graph {
    let mut order: Vec<usize> = (0..genres.len()).collect();
    order.sort_by(|&a, &b| genres[b].songs.cmp(&genres[a].songs).then(genres[a].label.cmp(&genres[b].label)));
    if order.is_empty() {
        return Graph::default();
    }
    let mut slot = vec![0usize; genres.len()];
    for (new, &old) in order.iter().enumerate() {
        slot[old] = new;
    }
    let mut overrides: HashMap<String, String> = HashMap::new();
    for g in genres {
        overrides.insert(genre_key(&g.label), g.family.clone());
        if let Some(c) = canonical(&g.label) {
            overrides.insert(genre_key(&c), g.family.clone());
        }
    }
    let merged: Vec<(String, GenreIn)> = order
        .iter()
        .map(|&i| (genre_key(&genres[i].label), GenreIn { name: genres[i].label.clone(), songs: genres[i].songs, albums: genres[i].albums }))
        .collect();
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    let mut es: Vec<Edge> = Vec::new();
    for &(a, b, w) in edges {
        if a >= genres.len() || b >= genres.len() || a == b {
            continue;
        }
        let (x, y) = (slot[a].min(slot[b]), slot[a].max(slot[b]));
        if seen.insert((x, y)) {
            es.push(Edge { a: x, b: y, w: w.clamp(0.0, 1.0), weak: w <= CLEAN_WEAK });
        }
    }
    es.sort_by(|p, q| (p.a, p.b).cmp(&(q.a, q.b)));
    let fam: Vec<usize> = merged.iter().map(|g| family_index(&g.1.name, &overrides)).collect();
    finish(&merged, es, fam)
}

/// Everything after the edges are known: communities, families, layout, sizes. `merged` is sorted by songs, `fam` is
/// the family index per node (into `family_names()`).
fn finish(merged: &[(String, GenreIn)], edges: Vec<Edge>, raw_fam: Vec<usize>) -> Graph {
    let n = merged.len();
    let mut adj = vec![Vec::new(); n];
    for e in &edges {
        adj[e.a].push(e.b);
        adj[e.b].push(e.a);
    }
    let songs: Vec<u32> = merged.iter().map(|g| g.1.songs).collect();
    let max_songs = songs.iter().copied().max().unwrap_or(1).max(1) as f64;
    let size: Vec<f64> = songs.iter().map(|&s| (s as f64 / max_songs).sqrt()).collect();
    let community = communities(n, &edges, &songs);
    // family per node (index into `family_names()`), then compact to the families that have members
    let names = family_names();
    let mut slot = vec![usize::MAX; names.len()];
    let mut used: Vec<usize> = raw_fam.clone();
    used.sort_unstable();
    used.dedup();
    for (k, &f) in used.iter().enumerate() {
        slot[f] = k;
    }
    let fam: Vec<usize> = raw_fam.iter().map(|&f| slot[f]).collect();
    let pos = layout(n, &edges, &size, &fam, used.len());

    // members of each family, biggest first (merged is already sorted by songs, then name)
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); used.len()];
    let mut rank = vec![0usize; n];
    for i in 0..n {
        rank[i] = members[fam[i]].len();
        members[fam[i]].push(i);
    }
    let max_fam_songs = members.iter().map(|m| m.iter().fold(0u64, |s, &i| s + songs[i] as u64)).max().unwrap_or(1).max(1) as f64;
    let fams: Vec<Family> = used
        .iter()
        .enumerate()
        .map(|(k, &f)| {
            let m = &members[k];
            let (cx, cy) = (m.iter().map(|&i| pos[i].0).sum::<f64>() / m.len() as f64, m.iter().map(|&i| pos[i].1).sum::<f64>() / m.len() as f64);
            let total = m.iter().fold(0u64, |s, &i| s + songs[i] as u64);
            Family {
                name: names[f].to_string(),
                color: f.min(FAMILY_COLORS.len() - 1),
                x: cx,
                y: cy,
                songs: total.min(u32::MAX as u64) as u32,
                albums: m.iter().fold(0u32, |s, &i| s.saturating_add(merged[i].1.albums)),
                size: (total as f64 / max_fam_songs).sqrt(),
                spread: m.iter().map(|&i| ((pos[i].0 - cx).powi(2) + (pos[i].1 - cy).powi(2)).sqrt()).fold(0.0, f64::max),
                members: m.clone(),
            }
        })
        .collect();
    let fam_edges = family_edges(&edges, &fam, fams.len());

    let nodes = (0..n)
        .map(|i| Node {
            name: merged[i].1.name.clone(),
            songs: merged[i].1.songs,
            albums: merged[i].1.albums,
            x: pos[i].0,
            y: pos[i].1,
            size: size[i],
            color: community[i].min(PALETTE_LEN),
            fam: fam[i],
            rank: rank[i],
        })
        .collect();
    Graph { nodes, edges, adj, fams, fam_edges }
}

/// Genre edges that cross families, summed per family pair; each family keeps its `FAM_PER` strongest.
fn family_edges(edges: &[Edge], fam: &[usize], nf: usize) -> Vec<FamEdge> {
    let mut sum: HashMap<(usize, usize), (f64, u32)> = HashMap::new();
    for e in edges {
        let (a, b) = (fam[e.a], fam[e.b]);
        if a != b {
            let t = sum.entry((a.min(b), a.max(b))).or_insert((0.0, 0));
            t.0 += e.w;
            t.1 += 1;
        }
    }
    let mut all: Vec<((usize, usize), (f64, u32))> = sum.into_iter().collect();
    all.sort_by(|x, y| y.1 .0.partial_cmp(&x.1 .0).unwrap().then(x.0.cmp(&y.0)));
    let mut kept = vec![0usize; nf];
    let mut out: Vec<FamEdge> = Vec::new();
    for ((a, b), (w, n)) in all {
        if kept[a] < FAM_PER || kept[b] < FAM_PER {
            kept[a] += 1;
            kept[b] += 1;
            out.push(FamEdge { a, b, w, n });
        }
    }
    out.sort_by_key(|e| (e.a, e.b));
    out
}

/// Knowledge links of node `i`, best first: the node whose whole name is the longest word run inside this one's name
/// ("Chicago Blues" -> "Blues"), then each parent genre from the table if shown, else the biggest shown sibling under
/// that parent. Never `i` itself; no duplicates.
struct Links<'a> {
    toks: Vec<Vec<String>>,
    index: &'a HashMap<&'a str, usize>,
    parents: Vec<Vec<String>>,
    siblings: HashMap<String, Vec<usize>>,
}

impl Links<'_> {
    fn name_link(&self, i: usize) -> Option<usize> {
        let t = &self.toks[i];
        for len in (1..t.len()).rev() {
            for s in (0..=t.len() - len).rev() {
                let k = t[s..s + len].concat();
                if k.chars().count() < 3 {
                    continue;
                }
                if let Some(&j) = self.index.get(k.as_str()) {
                    if j != i {
                        return Some(j);
                    }
                }
            }
        }
        None
    }

    fn of(&self, i: usize) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        out.extend(self.name_link(i));
        for p in &self.parents[i] {
            let target = match self.index.get(p.as_str()) {
                Some(&j) if j != i => Some(j),
                _ => self.siblings.get(p).and_then(|v| v.iter().copied().find(|&j| j != i)),
            };
            if let Some(j) = target {
                if !out.contains(&j) {
                    out.push(j);
                }
            }
        }
        out
    }
}

/// The parent keys of a genre: its table entry, or (for a name the table does not list, like "Chicago Blues") the
/// longest known word run inside it, rightmost first. Roots such as "Rock" have none.
fn parent_keys(key: &str, toks: &[String]) -> Vec<String> {
    let k = know();
    if let Some(p) = k.parents.get(key) {
        return p.iter().take(KNOW_PER_NODE).cloned().collect();
    }
    if k.known.contains(key) {
        return Vec::new();
    }
    for len in (1..toks.len()).rev() {
        for s in (0..=toks.len() - len).rev() {
            let sub = toks[s..s + len].concat();
            if sub.chars().count() >= 3 && k.known.contains(&sub) {
                return vec![sub];
            }
        }
    }
    Vec::new()
}

/// Weak knowledge edges for what overlap left alone, then one edge per small component towards the main graph.
fn add_knowledge_edges(merged: &[(String, GenreIn)], index: &HashMap<&str, usize>, keep: &mut Vec<(usize, usize)>, weight: &mut HashMap<(usize, usize), (f64, bool)>, degree: &mut [usize]) {
    let n = merged.len();
    let toks: Vec<Vec<String>> = merged.iter().map(|g| tokens(&canonical(&g.1.name).unwrap_or_else(|| g.1.name.clone()))).collect();
    let parents: Vec<Vec<String>> = (0..n).map(|i| parent_keys(&merged[i].0, &toks[i])).collect();
    let mut siblings: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, ps) in parents.iter().enumerate() {
        for p in ps {
            siblings.entry(p.clone()).or_default().push(i);
        }
    }
    let links = Links { toks, index, parents, siblings };
    let mut add = |i: usize, j: usize, keep: &mut Vec<(usize, usize)>, degree: &mut [usize]| {
        let key = (i.min(j), i.max(j));
        if weight.contains_key(&key) {
            return false;
        }
        weight.insert(key, (KNOW_W, true));
        keep.push(key);
        degree[i] += 1;
        degree[j] += 1;
        true
    };
    for i in 0..n {
        if degree[i] == 0 {
            for j in links.of(i).into_iter().take(KNOW_PER_NODE) {
                add(i, j, keep, degree);
            }
        }
    }
    // tie each component but the biggest to the rest through a knowledge link; repeat until nothing more connects
    loop {
        let mut uf: Vec<usize> = (0..n).collect();
        fn find(uf: &mut [usize], x: usize) -> usize {
            let mut r = x;
            while uf[r] != r {
                r = uf[r];
            }
            let mut c = x;
            while uf[c] != r {
                let nx = uf[c];
                uf[c] = r;
                c = nx;
            }
            r
        }
        for &(a, b) in keep.iter() {
            let (ra, rb) = (find(&mut uf, a), find(&mut uf, b));
            uf[ra.max(rb)] = ra.min(rb);
        }
        let root: Vec<usize> = (0..n).map(|i| find(&mut uf, i)).collect();
        let mut size: HashMap<usize, usize> = HashMap::new();
        for &r in &root {
            *size.entry(r).or_insert(0) += 1;
        }
        let main = size.iter().map(|(&r, &c)| (c, std::cmp::Reverse(r))).max().map(|(_, r)| r.0).unwrap_or(0);
        let mut comps: Vec<(usize, usize)> = size.iter().filter(|&(&r, &c)| r != main && c > 1).map(|(&r, &c)| (c, r)).collect();
        comps.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut done = false;
        for (_, r) in comps {
            // prefer a link into the main component, else into any other
            let mut best: Option<(bool, usize, usize)> = None;
            for u in (0..n).filter(|&u| root[u] == r) {
                for v in links.of(u) {
                    if root[v] != r {
                        let cand = (root[v] == main, u, v);
                        if best.map(|b| cand.0 && !b.0).unwrap_or(true) {
                            best = Some(cand);
                        }
                    }
                }
            }
            if let Some((_, u, v)) = best {
                done |= add(u, v, keep, degree);
                break; // components changed: recompute
            }
        }
        if !done {
            break;
        }
    }
}

/// Label propagation (nodes visited biggest first, ties to the smaller label, 20 sweeps), then communities ranked by
/// total songs; the returned value is the rank. Genres with no edge are alone and get the grey slot.
fn communities(n: usize, edges: &[Edge], songs: &[u32]) -> Vec<usize> {
    let mut nb: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for e in edges {
        nb[e.a].push((e.b, e.w));
        nb[e.b].push((e.a, e.w));
    }
    let mut label: Vec<usize> = (0..n).collect();
    for _ in 0..20 {
        let mut changed = false;
        for i in 0..n {
            if nb[i].is_empty() {
                continue;
            }
            let mut tally: Vec<(usize, f64)> = Vec::new();
            for &(j, w) in &nb[i] {
                match tally.iter_mut().find(|t| t.0 == label[j]) {
                    Some(t) => t.1 += w,
                    None => tally.push((label[j], w)),
                }
            }
            let best = tally.iter().fold((usize::MAX, -1.0f64), |b, &(l, w)| if w > b.1 + 1e-12 || (w > b.1 - 1e-12 && l < b.0) { (l, w) } else { b });
            if best.0 != label[i] {
                label[i] = best.0;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut total: HashMap<usize, (u64, usize)> = HashMap::new();
    for i in 0..n {
        let e = total.entry(label[i]).or_insert((0, 0));
        e.0 += songs[i] as u64;
        e.1 += 1;
    }
    let mut ranked: Vec<(usize, u64, usize)> = total.into_iter().map(|(l, (s, c))| (l, s, c)).filter(|t| t.2 > 1).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let rank: HashMap<usize, usize> = ranked.iter().enumerate().map(|(r, t)| (t.0, r)).collect();
    (0..n).map(|i| rank.get(&label[i]).copied().unwrap_or(PALETTE_LEN)).collect()
}


/// Fruchterman-Reingold over every genre from a seeded start (each family in its own sector, biggest nearest the middle),
/// a fixed number of iterations with a cooling step. Besides the edge springs every genre is pulled to its family's
/// current centroid, so each family ends up as one cluster. Scaled so the furthest genre sits at radius 1.
fn layout(n: usize, edges: &[Edge], size: &[f64], fam: &[usize], nf: usize) -> Vec<(f64, f64)> {
    let ed: Vec<(usize, usize, f64)> = edges.iter().map(|e| (e.a, e.b, if e.weak { WEAK_SPRING } else { 0.4 + e.w })).collect();
    let mut p = force_layout(n, &ed, size, fam, nf);
    let far = p.iter().map(|q| (q.0 * q.0 + q.1 * q.1).sqrt()).fold(1e-6, f64::max);
    for q in p.iter_mut() {
        *q = (q.0 / far, q.1 / far);
    }
    p
}

fn force_layout(n: usize, edges: &[(usize, usize, f64)], size: &[f64], fam: &[usize], nf: usize) -> Vec<(f64, f64)> {
    let mut rng = Lcg(0x5EED_1234);
    let mut p: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let a = fam[i] as f64 * std::f64::consts::TAU / nf.max(1) as f64 + (rng.next() - 0.5) * 0.9;
            let r = ((i as f64 + 0.5) / n as f64).sqrt() * 0.8;
            (r * a.cos(), r * a.sin())
        })
        .collect();
    let k = (4.0 / n as f64).sqrt() * 0.9;
    for it in 0..ITERATIONS {
        let t = 0.12 * (1.0 - it as f64 / ITERATIONS as f64) + 0.002;
        let mut d = vec![(0.0f64, 0.0f64); n];
        for i in 0..n {
            for j in i + 1..n {
                let (dx, dy) = (p[i].0 - p[j].0, p[i].1 - p[j].1);
                let dist = (dx * dx + dy * dy).sqrt().max(1e-3);
                // the nodes' own radii (in layout units) widen the repulsion so big nodes keep their distance
                let min = k * 0.9 * (size[i] + size[j] + 0.5);
                let mut f = k * k / dist;
                if dist < min {
                    f += (min - dist) * 4.0 / dist * k;
                }
                if fam[i] != fam[j] {
                    f *= FAMILY_REPEL;
                }
                let (fx, fy) = (dx / dist * f, dy / dist * f);
                d[i].0 += fx;
                d[i].1 += fy;
                d[j].0 -= fx;
                d[j].1 -= fy;
            }
        }
        // every genre is drawn to the centroid of its family
        let mut cen = vec![(0.0f64, 0.0f64, 0usize); nf];
        for i in 0..n {
            cen[fam[i]].0 += p[i].0;
            cen[fam[i]].1 += p[i].1;
            cen[fam[i]].2 += 1;
        }
        for i in 0..n {
            let c = &cen[fam[i]];
            let (dx, dy) = (p[i].0 - c.0 / c.2 as f64, p[i].1 - c.1 / c.2 as f64);
            let dist = (dx * dx + dy * dy).sqrt().max(1e-3);
            let f = dist * dist / (k * 2.4) * FAMILY_PULL;
            d[i].0 -= dx / dist * f;
            d[i].1 -= dy / dist * f;
        }
        for &(a, b, w) in edges {
            let (dx, dy) = (p[a].0 - p[b].0, p[a].1 - p[b].1);
            let dist = (dx * dx + dy * dy).sqrt().max(1e-3);
            let f = dist * dist / (k * 2.4) * w;
            let (fx, fy) = (dx / dist * f, dy / dist * f);
            d[a].0 -= fx;
            d[a].1 -= fy;
            d[b].0 += fx;
            d[b].1 += fy;
        }
        for i in 0..n {
            // gravity keeps small clusters from drifting off
            d[i].0 -= p[i].0 * 3.0 * k;
            d[i].1 -= p[i].1 * 3.0 * k;
            let len = (d[i].0 * d[i].0 + d[i].1 * d[i].1).sqrt().max(1e-9);
            let step = len.min(t);
            p[i].0 += d[i].0 / len * step;
            p[i].1 += d[i].1 / len * step;
        }
    }
    p
}

/// The node under (x, y) in graph units, if any: `radius_of(node)` is its drawn radius in the same units.
pub fn hit(g: &Graph, x: f64, y: f64, radius_of: impl Fn(&Node) -> f64) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, nd) in g.nodes.iter().enumerate() {
        let d = ((nd.x - x).powi(2) + (nd.y - y).powi(2)).sqrt();
        if d <= radius_of(nd) && best.map(|b| d < b.1).unwrap_or(true) {
            best = Some((i, d));
        }
    }
    best.map(|b| b.0)
}


/// The detail level for a zoom, with hysteresis: 0 = family bubbles, 1 = major genres, 2 = every genre. A level is
/// entered at `Z_MAJOR` / `Z_ALL` and only left again once the zoom has dropped `LOD_EXIT` below that, so a view resting
/// on a boundary does not flicker. `prev` is the level shown before (0 at the start).
pub fn lod_level(zoom: f64, prev: usize) -> usize {
    let reach = |z: f64, level: usize| if prev >= level { zoom >= z * LOD_EXIT } else { zoom >= z };
    if !reach(Z_MAJOR, 1) {
        0
    } else if reach(Z_ALL, 2) {
        2
    } else {
        1
    }
}

/// Smallest `Node::size` a genre needs to show at level 1; it falls with the zoom (level 0 shows none, level 2 all).
pub fn min_size(level: usize, zoom: f64) -> f64 {
    match level {
        0 => f64::INFINITY,
        1 => (0.75 * (Z_MAJOR / zoom.max(Z_MAJOR)).powf(1.5)).max(0.12),
        _ => 0.0,
    }
}

/// The visible part of the map in graph units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl View {
    fn contains(&self, x: f64, y: f64, margin: f64) -> bool {
        let (mx, my) = ((self.x1 - self.x0) * margin, (self.y1 - self.y0) * margin);
        x >= self.x0 - mx && x <= self.x1 + mx && y >= self.y0 - my && y <= self.y1 + my
    }
}

/// What should be on screen for a level, zoom and viewport: `open[f]` = family f has split into its genres, `show[i]` =
/// genre i is drawn. Only families in view (their centroid or any member, with a margin) open; the rest stay bubbles.
/// Within an open family a genre shows if it is big enough for the zoom (`min_size`) or is one of its `ALWAYS_TOP` biggest.
#[derive(Debug, Clone, PartialEq)]
pub struct Targets {
    pub open: Vec<bool>,
    pub show: Vec<bool>,
}

pub fn lod_targets(g: &Graph, level: usize, zoom: f64, view: &View) -> Targets {
    let open: Vec<bool> = g.fams.iter().map(|f| level >= 1 && (view.contains(f.x, f.y, 0.2) || f.members.iter().any(|&i| view.contains(g.nodes[i].x, g.nodes[i].y, 0.2)))).collect();
    let thr = min_size(level, zoom);
    let show = g.nodes.iter().map(|n| open[n.fam] && (level >= 2 || n.size >= thr || n.rank < ALWAYS_TOP)).collect();
    Targets { open, show }
}

/// Where tapping family `f` should take the view: the zoom (graph centre `(f.x, f.y)`) at which its members fill the
/// view, kept between "just opened" and "short of every genre". The map is drawn with `base * zoom` px per unit and
/// `base = min(w, h) / 2 * 0.86`.
pub fn family_focus(g: &Graph, f: usize) -> f64 {
    let fam = &g.fams[f];
    (1.0 / (0.86 * (fam.spread + 0.12))).clamp(Z_MAJOR * FOCUS_MIN, Z_ALL * FOCUS_MAX)
}

/// One easing step of a cross-fade value towards `target` over `dt` seconds (exponential, snaps when close).
pub fn ease(cur: f64, target: f64, dt: f64) -> f64 {
    let next = cur + (target - cur) * (1.0 - (-dt.max(0.0) * EASE_RATE).exp());
    if (target - next).abs() < 0.01 {
        target
    } else {
        next
    }
}

/// Where a genre is drawn: between its family's centroid (`open` = 0, still a bubble) and its own layout position (1).
pub fn drawn_pos(g: &Graph, i: usize, open: f64) -> (f64, f64) {
    let (n, f) = (&g.nodes[i], &g.fams[g.nodes[i].fam]);
    (f.x * (1.0 - open) + n.x * open, f.y * (1.0 - open) + n.y * open)
}

/// Reach of the proximity labels in screen px at this zoom: 120 at zoom 1, growing with the square root of the zoom
/// (a zoomed-in group covers more screen), clamped to 90..180.
pub fn reach(zoom: f64) -> f64 {
    PROX_REACH * zoom.sqrt().clamp(0.75, 1.5)
}

/// Proximity strength 0..1 for a node `d` px from the pointer (edge of the node to the pointer): full inside half the
/// reach, then a smooth fade to nothing at the reach.
pub fn prox_alpha(d: f64, reach: f64) -> f64 {
    let t = ((reach - d.max(0.0)) / (reach * 0.5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smallest `size` (0..1) that always gets a label at this zoom (more labels as you zoom in); collision avoidance in
/// `place_labels` decides which of them fit.
pub fn label_threshold(zoom: f64) -> f64 {
    0.42 / zoom.max(0.8).powf(1.5)
}

/// A label to place: the node's screen centre and radius, the label's size, and whether it must be drawn even if it
/// overlaps (the selection and its neighbours).
#[derive(Debug, Clone, Copy)]
pub struct LabelReq {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub w: f64,
    pub h: f64,
    pub force: bool,
}

/// Simple collision avoidance. `items` come in priority order (the caller sorts: forced first, then by song count).
/// Each label tries below, above, right, then left of its node and takes the first spot that does not overlap one
/// already placed; if none fits it is skipped (or, when forced, placed below). Returns each label's top-left corner.
pub fn place_labels(items: &[LabelReq]) -> Vec<Option<(f64, f64)>> {
    const PAD: f64 = 2.0;
    let mut placed: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        let spots = [
            (it.x - it.w / 2.0, it.y + it.r + 2.0),
            (it.x - it.w / 2.0, it.y - it.r - 2.0 - it.h),
            (it.x + it.r + 3.0, it.y - it.h / 2.0),
            (it.x - it.r - 3.0 - it.w, it.y - it.h / 2.0),
        ];
        let free = |s: &(f64, f64)| placed.iter().all(|p| s.0 + it.w + PAD <= p.0 || p.0 + p.2 + PAD <= s.0 || s.1 + it.h + PAD <= p.1 || p.1 + p.3 + PAD <= s.1);
        let spot = spots.iter().find(|s| free(s)).copied().or(if it.force { Some(spots[0]) } else { None });
        if let Some(s) = spot {
            placed.push((s.0, s.1, it.w, it.h));
        }
        out.push(spot);
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    fn no() -> HashMap<String, String> {
        HashMap::new()
    }
    fn gi(name: &str, songs: u32) -> GenreIn {
        GenreIn { name: name.into(), songs, albums: songs / 10 }
    }
    fn al(artist: &str, v: &[&str]) -> AlbumIn {
        AlbumIn { artist: artist.into(), genres: v.iter().map(|s| s.to_string()).collect() }
    }
    fn albums() -> (Vec<GenreIn>, Vec<AlbumIn>) {
        // two clusters: rock-ish (Rock, Indie, Punk) and electronic-ish (Techno, House, Ambient), one loner (Polka)
        let g = vec![gi("Rock", 500), gi("Indie", 300), gi("Punk", 200), gi("Techno", 400), gi("House", 250), gi("Ambient", 150), gi("Polka", 20)];
        let mut a: Vec<AlbumIn> = Vec::new();
        for _ in 0..6 {
            a.push(al("", &["Rock", "Indie"]));
            a.push(al("", &["Rock", "Punk"]));
            a.push(al("", &["Techno", "House"]));
            a.push(al("", &["House", "Ambient"]));
        }
        a.push(al("", &["Indie", "Punk"]));
        a.push(al("", &["Indie", "Punk"]));
        a.push(al("", &["Polka"]));
        a.push(al("", &["Rock", "Techno"])); // one bridge, below MIN_SHARED
        (g, a)
    }
    fn id(g: &Graph, n: &str) -> usize {
        g.nodes.iter().position(|x| x.name == n).unwrap()
    }
    fn dist(g: &Graph, a: &str, b: &str) -> f64 {
        let (a, b) = (&g.nodes[id(g, a)], &g.nodes[id(g, b)]);
        ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
    }

    #[test]
    fn jaccard_and_pruning() {
        let (g, a) = albums();
        let gr = build(&g, &a, &no());
        let (r, i, t) = (id(&gr, "Rock"), id(&gr, "Indie"), id(&gr, "Techno"));
        let e = gr.edges.iter().find(|e| (e.a, e.b) == (r.min(i), r.max(i))).expect("rock-indie");
        // Rock in 13 albums, Indie in 8, shared 6 -> 6 / (13 + 8 - 6)
        assert!((e.w - 6.0 / 15.0).abs() < 1e-9, "{}", e.w);
        assert!(!e.weak);
        // the single Rock-Techno bridge is below MIN_SHARED and both have stronger edges, so no weak link either
        assert!(!gr.edges.iter().any(|e| [e.a, e.b].contains(&r) && [e.a, e.b].contains(&t)));
        assert!(gr.adj[id(&gr, "Polka")].is_empty());
    }

    #[test]
    fn communities_split_and_rank_by_songs() {
        let (g, a) = albums();
        let gr = build(&g, &a, &no());
        let c = |n: &str| gr.nodes[id(&gr, n)].color;
        assert_eq!(c("Rock"), c("Indie"));
        assert_eq!(c("Rock"), c("Punk"));
        assert_eq!(c("Techno"), c("House"));
        assert_ne!(c("Rock"), c("Techno"));
        assert_eq!(c("Rock"), 0); // 1000 songs beats 800
        assert_eq!(c("Polka"), PALETTE_LEN);
    }

    /// Genres that overlap only weakly (one album, one artist) are attached; only zero-overlap genres stay alone.
    #[test]
    fn weak_links_connect_everything_that_overlaps() {
        let (mut g, mut a) = albums();
        for n in ["Zyxq", "Skiqq", "Shanx", "Yodx"] {
            g.push(gi(n, 30));
        }
        a.push(al("x1", &["Zyxq", "Rock"])); // one shared album with Rock
        a.push(al("x2", &["Skiqq"]));
        a.push(al("x2", &["Indie"])); // Skiqq and Indie share artist x2, no album
        a.push(al("x3", &["Shanx", "Yodx"])); // two genres that only meet each other, once
        a.push(al("", &["Polka"]));
        let gr = build(&g, &a, &no());
        let weak = |n: &str| gr.edges.iter().filter(|e| (e.a == id(&gr, n) || e.b == id(&gr, n)) && e.weak).count();
        for n in ["Zyxq", "Skiqq", "Shanx", "Yodx"] {
            assert!(!gr.adj[id(&gr, n)].is_empty(), "{n} is alone");
            assert_eq!(weak(n), 1, "{n}");
        }
        assert!(gr.adj[id(&gr, "Zyxq")].contains(&id(&gr, "Rock")));
        assert!(gr.adj[id(&gr, "Skiqq")].contains(&id(&gr, "Indie")));
        assert!(gr.adj[id(&gr, "Shanx")].contains(&id(&gr, "Yodx")));
        // zero overlap: Polka only
        let alone: Vec<&str> = gr.nodes.iter().enumerate().filter(|(i, _)| gr.adj[*i].is_empty()).map(|(_, n)| n.name.as_str()).collect();
        assert_eq!(alone, vec!["Polka"]);
        // the established links are not weak
        assert!(gr.edges.iter().filter(|e| gr.nodes[e.a].songs >= 150 && gr.nodes[e.b].songs >= 150).all(|e| !e.weak));
    }

    #[test]
    fn artist_overlap_links_genres_without_shared_albums() {
        let g = vec![gi("Folk", 100), gi("Bluegrass", 90), gi("Doom", 50)];
        let mut a = Vec::new();
        for k in 0..3 {
            // two artists each have a Folk album and a Bluegrass album: 0 shared albums, 2 shared artists
            a.push(al(&format!("ar{}", k % 2), &["Folk"]));
            a.push(al(&format!("ar{}", k % 2), &["Bluegrass"]));
        }
        a.push(al("ar9", &["Doom"]));
        let gr = build(&g, &a, &no());
        assert_eq!(gr.edges.len(), 1);
        assert!(!gr.edges[0].weak && gr.edges[0].w > 0.0);
        assert!(gr.adj[id(&gr, "Doom")].is_empty());
    }

    #[test]
    fn tag_variants_merge_and_keep_the_biggest_name() {
        assert_eq!(genre_key("Hip-Hop"), genre_key("hip hop"));
        assert_eq!(genre_key("Hip Hop"), genre_key("HIP-HOP"));
        assert_eq!(genre_key("Drum & Bass"), genre_key("Drum and Bass"));
        assert_eq!(genre_key("Alt rock"), genre_key("Alternative Rock"));
        assert_ne!(genre_key("Rock"), genre_key("Punk"));
        assert_eq!(genre_key("&"), "&");
        let g = vec![gi("Hip hop", 120), gi("Hip-Hop", 300), gi("hip hop", 20), gi("Soul", 100)];
        let a = vec![al("", &["Hip hop", "Soul"]), al("", &["Hip-Hop", "Soul"]), al("", &["hip hop", "Soul"])];
        let gr = build(&g, &a, &no());
        assert_eq!(gr.nodes.len(), 2);
        let h = &gr.nodes[0];
        assert_eq!(h.name, "Hip-Hop"); // most songs among the variants
        assert_eq!((h.songs, h.albums), (440, 12 + 30 + 2));
        // all three albums count for the merged node: Hip-Hop in 3, Soul in 3, shared 3, 3 artists unknown
        assert!((gr.edges[0].w - 1.0).abs() < 1e-9);
    }

    #[test]
    fn layout_is_deterministic_finite_and_separates() {
        let (g, a) = albums();
        let (g1, g2) = (build(&g, &a, &no()), build(&g, &a, &no()));
        assert_eq!(g1, g2);
        assert!(g1.nodes.iter().all(|n| n.x.is_finite() && n.y.is_finite() && n.x.abs() <= 1.0001 && n.y.abs() <= 1.0001));
        // genres of one cluster sit closer to each other than to the other cluster's, on average
        let rock = ["Rock", "Indie", "Punk"];
        let elec = ["Techno", "House", "Ambient"];
        let mean = |pairs: Vec<(&str, &str)>| pairs.iter().map(|p| dist(&g1, p.0, p.1)).sum::<f64>() / pairs.len() as f64;
        let within = mean(vec![("Rock", "Indie"), ("Rock", "Punk"), ("Indie", "Punk"), ("Techno", "House"), ("Techno", "Ambient"), ("House", "Ambient")]);
        let across = mean(rock.iter().flat_map(|r| elec.iter().map(move |e| (*r, *e))).collect());
        assert!(within < across, "{within} {across}");
    }

    #[test]
    fn scales_to_241_genres() {
        let g: Vec<GenreIn> = (0..241).map(|i| gi(&format!("g{i}"), 1000 - i)).collect();
        let a: Vec<AlbumIn> = (0..3000u32).map(|i| al(&format!("a{}", i % 97), &[&format!("g{}", i % 241), &format!("g{}", (i * 7 + i / 241) % 241), &format!("g{}", (i / 3) % 241)])).collect();
        let t = std::time::Instant::now();
        let all = build(&g, &a, &no());
        assert_eq!(all.nodes.len(), 241);
        assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
        assert_eq!(all.nodes[0].name, "g0");
        assert!(all.nodes.iter().all(|n| n.size > 0.0 && n.size <= 1.0));
        // all made-up names: one "Other" family holding everything
        assert_eq!(all.fams.len(), 1);
    }

    #[test]
    fn empty_and_hit_test() {
        assert!(build(&[], &[], &no()).nodes.is_empty());
        let (g, a) = albums();
        let gr = build(&g, &a, &no());
        let n = &gr.nodes[0];
        assert_eq!(hit(&gr, n.x, n.y, |_| 0.01), Some(0));
        assert_eq!(hit(&gr, 5.0, 5.0, |_| 0.01), None);
    }

    #[test]
    fn labels_avoid_each_other_and_forced_ones_stay() {
        let q = |x: f64, y: f64, force: bool| LabelReq { x, y, r: 8.0, w: 60.0, h: 16.0, force };
        let items = [q(100.0, 100.0, false), q(110.0, 100.0, false), q(100.0, 100.0, false), q(100.0, 100.0, true)];
        let out = place_labels(&items);
        assert_eq!(out[0], Some((70.0, 110.0))); // below
        assert!(out[1].is_some() && out[1] != out[0]); // offset to a free spot
        let rect = |o: Option<(f64, f64)>| o.map(|p| (p.0, p.1, p.0 + 60.0, p.1 + 16.0));
        let overlap = |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
        for i in 0..3 {
            for j in i + 1..3 {
                if let (Some(a), Some(b)) = (rect(out[i]), rect(out[j])) {
                    assert!(!overlap(a, b), "{i} {j}");
                }
            }
        }
        assert!(out[3].is_some()); // forced always lands
        assert!(prox_alpha(0.0, 120.0) == 1.0 && prox_alpha(120.0, 120.0) == 0.0 && prox_alpha(90.0, 120.0) > 0.0 && prox_alpha(90.0, 120.0) < 1.0);
        assert!(label_threshold(3.0) < label_threshold(1.0));
    }

    // --- knowledge links (Genre map 3) ---

    /// A connected base of big genres (each pair of neighbours shares 3 albums), then one-off genres, each on one album
    /// of its own artist that tags nothing else.
    fn lib(base: &[&str], oneoffs: &[&str]) -> (Vec<GenreIn>, Vec<AlbumIn>) {
        let mut g: Vec<GenreIn> = base.iter().enumerate().map(|(i, n)| gi(n, 900 - i as u32 * 40)).collect();
        let mut a = Vec::new();
        for i in 0..base.len() {
            for _ in 0..3 {
                a.push(al("", &[base[i], base[(i + 1) % base.len()]]));
            }
        }
        for (i, n) in oneoffs.iter().enumerate() {
            g.push(gi(n, 10 + i as u32));
            a.push(al(&format!("solo{i}"), &[n]));
        }
        (g, a)
    }
    fn linked(gr: &Graph, a: &str, b: &str) -> bool {
        gr.adj[id(gr, a)].contains(&id(gr, b))
    }
    fn weak_between(gr: &Graph, a: &str, b: &str) -> bool {
        let (x, y) = (id(gr, a).min(id(gr, b)), id(gr, a).max(id(gr, b)));
        gr.edges.iter().any(|e| (e.a, e.b) == (x, y) && e.weak)
    }

    #[test]
    fn name_tokens_link_to_the_longest_shown_genre() {
        let (g, a) = lib(&["Blues", "Trance", "Hip Hop", "Rock", "Hardcore", "Breakbeat"], &["Chicago Blues", "Progressive Trance", "Hardcore Hip Hop", "Gothic Rock", "Breakbeat Hardcore", "Quuxify"]);
        let gr = build(&g, &a, &no());
        assert!(linked(&gr, "Chicago Blues", "Blues") && weak_between(&gr, "Chicago Blues", "Blues"));
        assert!(linked(&gr, "Progressive Trance", "Trance"));
        assert!(linked(&gr, "Gothic Rock", "Rock"));
        // two shown genres inside the name: the longer one wins, "Hip Hop" over "Hardcore"
        assert!(linked(&gr, "Hardcore Hip Hop", "Hip Hop") && !linked(&gr, "Hardcore Hip Hop", "Hardcore"));
        // equally long: the rightmost word is the head ("Breakbeat Hardcore" is a hardcore, but Breakbeat comes from the table first)
        assert!(linked(&gr, "Breakbeat Hardcore", "Breakbeat") || linked(&gr, "Breakbeat Hardcore", "Hardcore"));
        let e = gr.edges.iter().find(|e| weak_between(&gr, &gr.nodes[e.a].name, &gr.nodes[e.b].name) && gr.nodes[e.a].name == "Blues").unwrap();
        assert_eq!(e.w, KNOW_W);
        assert!(gr.adj[id(&gr, "Quuxify")].is_empty(), "a made-up word has nothing to link to");
    }

    #[test]
    fn parent_table_links_to_a_shown_parent() {
        let (g, a) = lib(&["Electronic", "Country", "Hip Hop", "Rock", "Soul"], &["Dubstep", "Nashville Sound", "Chicago Drill", "Blue-Eyed Soul", "Oldies", "Nightcore"]);
        let gr = build(&g, &a, &no());
        assert!(linked(&gr, "Dubstep", "Electronic"));
        assert!(linked(&gr, "Nashville Sound", "Country"));
        assert!(linked(&gr, "Chicago Drill", "Hip Hop")); // drill -> hip hop through the name, table has it too
        assert!(linked(&gr, "Blue-Eyed Soul", "Soul"));
        assert!(linked(&gr, "Oldies", "Rock"));
        assert!(linked(&gr, "Nightcore", "Electronic")); // first parent
        assert!(gr.nodes.iter().enumerate().all(|(i, _)| !gr.adj[i].is_empty()));
    }

    #[test]
    fn absent_parent_falls_back_to_the_biggest_shown_sibling() {
        // "Electronic" is not on the map: Dubstep and Footwork hang off the biggest other electronic child, Techno
        let (g, a) = lib(&["Techno", "House", "Rock", "Indie"], &["Dubstep", "Footwork"]);
        let gr = build(&g, &a, &no());
        assert!(linked(&gr, "Dubstep", "Techno") && weak_between(&gr, "Dubstep", "Techno"));
        assert!(linked(&gr, "Footwork", "Techno"));
        // a genre the table does not list but whose last word is a known genre: "Delta Blues" -> siblings of Blues
        let (g, a) = lib(&["Rock", "Indie", "Punk"], &["Delta Blues", "Chicago Blues"]);
        let gr = build(&g, &a, &no());
        assert!(linked(&gr, "Chicago Blues", "Delta Blues") || linked(&gr, "Delta Blues", "Chicago Blues"));
    }

    #[test]
    fn library_overlap_beats_knowledge() {
        // Dubstep shares two albums with Rock: that strong edge exists, and no knowledge edge is added to Electronic
        let (mut g, mut a) = lib(&["Electronic", "Rock"], &[]);
        g.push(gi("Dubstep", 40));
        a.push(al("x", &["Dubstep", "Rock"]));
        a.push(al("y", &["Dubstep", "Rock"]));
        let gr = build(&g, &a, &no());
        assert!(linked(&gr, "Dubstep", "Rock") && !weak_between(&gr, "Dubstep", "Rock"));
        assert!(!linked(&gr, "Dubstep", "Electronic"));
    }

    #[test]
    fn a_small_component_is_tied_to_the_main_graph() {
        // Techno and Dubstep only meet each other (a pair); the table links Dubstep to Electronic in the main graph
        let (mut g, mut a) = lib(&["Electronic", "Rock", "Indie"], &[]);
        g.push(gi("Dubstep", 40));
        g.push(gi("Qwx", 30));
        a.push(al("z", &["Dubstep", "Qwx"]));
        let gr = build(&g, &a, &no());
        assert!(linked(&gr, "Dubstep", "Qwx"));
        assert!(linked(&gr, "Dubstep", "Electronic"));
        assert!(weak_between(&gr, "Dubstep", "Electronic"));
    }

    #[test]
    fn aliases_and_translations_merge_before_nodes_are_made() {
        let g = vec![gi("Alternative Rock", 100), gi("Alt. Rock", 60), gi("Electronic", 300), gi("Electronica", 90), gi("Hip hop", 200), gi("Hip-Hop/Rap", 80), gi("Alternatif et Indé", 20), gi("Альтернативная музыка", 15), gi("Alternative", 50)];
        let gr = build(&g, &[], &no());
        let names: Vec<&str> = gr.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(gr.nodes.len(), 5, "{names:?}"); // Electronic, Hip hop, Alt Rock, Alternative, Alternative / indie
        let n = |name: &str| gr.nodes[id(&gr, name)].songs;
        assert_eq!(n("Electronic"), 390);
        assert_eq!(n("Hip hop"), 280);
        assert_eq!(n("Alternative Rock"), 160);
        assert_eq!(n("Alternative"), 65); // the Russian tag
        assert_eq!(n("Alternatif et Indé"), 20); // "Alternative / indie", named after its only variant
        assert_eq!(canonical("Alt Rock").as_deref(), Some("Alternative Rock"));
        assert_eq!(canonical("Hip-Hop/Rap").as_deref(), Some("Hip hop"));
        assert_eq!(canonical("Электроника").as_deref(), Some("Electronic"));
        assert_eq!(canonical("  Jazz ").as_deref(), Some("Jazz"));
        // albums tagged with an alias count for the merged node
        let a = vec![al("a", &["Electronica", "Hip-Hop/Rap"]), al("b", &["Electronic", "Hip hop"]), al("c", &["Electronic", "Hip hop"])];
        let gr = build(&g, &a, &no());
        let e = gr.edges.iter().find(|e| !e.weak).expect("strong edge across aliases");
        assert!((e.w - 1.0).abs() < 1e-9);
    }

    #[test]
    fn junk_tags_never_become_nodes() {
        for j in ["www.mp3-ogg.ru", "Other", "other", "Unknown", "Genre", "", "  ", "2012", "1", "---", "http://example.org/x", "dj-site.com", "Should Be Public Domain", "Should Be Public D"] {
            assert!(is_junk(j), "{j:?} should be junk");
            assert_eq!(canonical(j), None);
        }
        for ok in ["Rock", "P.Funk", "Alt. Rock", "Drum & Bass", "90s Rock", "Oi!", "Альтернативная музыка", "Lo-Fi", "Otherworldly"] {
            assert!(!is_junk(ok), "{ok:?} is a genre");
        }
        let (mut g, mut a) = lib(&["Rock", "Indie", "Punk"], &[]);
        for (i, j) in ["www.mp3-ogg.ru", "Other", "Unknown", "", "2012", "Should Be Public Domain"].iter().enumerate() {
            g.push(gi(j, 500));
            a.push(al(&format!("j{i}"), &[j, "Rock"]));
        }
        let gr = build(&g, &a, &no());
        assert_eq!(gr.nodes.len(), 3);
        assert!(gr.nodes.iter().all(|n| !is_junk(&n.name)));
    }

    #[test]
    fn knowledge_edges_are_weak_and_the_layout_stays_spread() {
        let base = ["Rock", "Electronic", "Hip Hop", "Jazz", "Country", "Pop", "Metal", "Blues"];
        let ones = ["Gothic Rock", "Techno", "Dubstep", "Chicago Blues", "Nashville Sound", "Hardcore Hip Hop", "Dream Pop", "Doom Metal", "Bebop", "Trance", "Electro", "Footwork", "Chicago Drill", "Alt Country"];
        let (g, a) = lib(&base, &ones);
        let gr = build(&g, &a, &no());
        assert!(gr.adj.iter().all(|v| !v.is_empty()));
        assert!(gr.edges.iter().filter(|e| e.weak).count() >= ones.len());
        // the layout does not collapse: the mean pair distance among all nodes is not tiny, and nothing overlaps exactly
        let n = gr.nodes.len();
        let mut min = f64::MAX;
        let mut sum = 0.0;
        for i in 0..n {
            for j in i + 1..n {
                let d = ((gr.nodes[i].x - gr.nodes[j].x).powi(2) + (gr.nodes[i].y - gr.nodes[j].y).powi(2)).sqrt();
                min = min.min(d);
                sum += d;
            }
        }
        assert!(min > 0.005, "{min}");
        assert!(sum / (n * (n - 1) / 2) as f64 > 0.3, "{}", sum / (n * (n - 1) / 2) as f64);
    }

    // --- semantic zoom: families, aggregated edges, level of detail ---

    #[test]
    fn family_assignment_walks_parents_and_reads_names() {
        let f = |n: &str| family_of(n, &no());
        assert_eq!(f("Rock"), "Rock");
        assert_eq!(f("Techno"), "Electronic");
        assert_eq!(f("Hip-Hop/Rap"), "Hip hop"); // alias
        assert_eq!(f("Drill"), "Hip hop");
        assert_eq!(f("Ambient"), "Electronic"); // parents electronic, chill: the first wins
        assert_eq!(f("Pop Punk"), "Punk");
        assert_eq!(f("Gothic Rock"), "Rock"); // not in the table: the word "Rock"
        assert_eq!(f("Chicago Blues"), "Blues");
        assert_eq!(f("R&B"), "Soul/R&B");
        assert_eq!(f("Disco"), "Soul/R&B"); // soul first, funk second, both Soul/R&B
        assert_eq!(f("Audiobook"), "Spoken word"); // talk
        assert_eq!(f("Film Scores"), "Soundtrack");
        assert_eq!(f("Qwixotic"), "Other");
        assert_eq!(f("Christmas"), "Other"); // holiday has no family
        // the override map wins, matched by genre_key; an unknown family name becomes Other
        let mut o = no();
        o.insert(genre_key("Qwixotic"), "jazz".to_string());
        o.insert(genre_key("Techno"), "Basement".to_string());
        assert_eq!(family_of("Qwixotic", &o), "Jazz");
        assert_eq!(family_of("Techno", &o), "Other");
        assert_eq!(family_of("House", &o), "Electronic");
        assert_eq!(family_names().last(), Some(&"Other"));
        assert_eq!(family_names().len(), FAMILY_COLORS.len());
    }

    /// Three families: rock (Rock, Indie, Gothic Rock), electronic (Techno, House, Ambient) and jazz (Jazz, Bebop), plus a
    /// made-up word (Other). Rock-Techno are tied twice, Rock-Jazz once, Techno-Jazz not at all.
    fn zoom_lib() -> Graph {
        let g = vec![gi("Rock", 500), gi("Indie", 300), gi("Gothic Rock", 40), gi("Techno", 400), gi("House", 250), gi("Ambient", 150), gi("Jazz", 200), gi("Bebop", 60), gi("Qwixotic", 30)];
        let mut a = Vec::new();
        for _ in 0..5 {
            a.push(al("", &["Rock", "Indie"]));
            a.push(al("", &["Rock", "Gothic Rock"]));
            a.push(al("", &["Techno", "House"]));
            a.push(al("", &["House", "Ambient"]));
            a.push(al("", &["Jazz", "Bebop"]));
        }
        for _ in 0..3 {
            a.push(al("", &["Rock", "Techno"]));
        }
        a.push(al("", &["Rock", "Jazz"]));
        a.push(al("", &["Qwixotic", "Jazz"]));
        build(&g, &a, &no())
    }
    fn fid(g: &Graph, n: &str) -> usize {
        g.fams.iter().position(|f| f.name == n).unwrap()
    }

    #[test]
    fn families_hold_their_members_sized_by_songs() {
        let g = zoom_lib();
        let names: Vec<&str> = g.fams.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["Rock", "Electronic", "Jazz", "Other"]); // table order, Other last
        let rock = &g.fams[fid(&g, "Rock")];
        assert_eq!(rock.songs, 840);
        assert_eq!(rock.members.iter().map(|&i| g.nodes[i].name.as_str()).collect::<Vec<_>>(), vec!["Rock", "Indie", "Gothic Rock"]); // biggest first
        assert_eq!(g.nodes[id(&g, "Indie")].rank, 1);
        assert_eq!(g.fams[fid(&g, "Electronic")].songs, 800);
        // the biggest family has size 1, the others the square root of their share
        assert!((rock.size - 1.0).abs() < 1e-9);
        assert!((g.fams[fid(&g, "Jazz")].size - (260.0f64 / 840.0).sqrt()).abs() < 1e-9);
        assert!(g.nodes.iter().all(|n| g.fams[n.fam].members.contains(&id(&g, &n.name))));
        // palette identity: Rock is the first slot, Other the last
        assert_eq!(rock.color, 0);
        assert_eq!(g.fams[fid(&g, "Other")].color, FAMILY_COLORS.len() - 1);
    }

    #[test]
    fn family_edges_aggregate_genre_edges_across_families() {
        let g = zoom_lib();
        let (r, e, j) = (fid(&g, "Rock"), fid(&g, "Electronic"), fid(&g, "Jazz"));
        // recompute the sums from the genre edges
        let mut want: HashMap<(usize, usize), (f64, u32)> = HashMap::new();
        for ed in &g.edges {
            let (a, b) = (g.nodes[ed.a].fam, g.nodes[ed.b].fam);
            if a != b {
                let t = want.entry((a.min(b), a.max(b))).or_insert((0.0, 0));
                t.0 += ed.w;
                t.1 += 1;
            }
        }
        assert!(!g.fam_edges.is_empty());
        for fe in &g.fam_edges {
            assert!(fe.a < fe.b);
            let w = want[&(fe.a, fe.b)];
            assert!((fe.w - w.0).abs() < 1e-12 && fe.n == w.1, "{fe:?} {w:?}");
        }
        // the Rock-Techno album bridge is the strongest family link; nothing runs inside a family
        let rt = g.fam_edges.iter().find(|x| (x.a, x.b) == (r.min(e), r.max(e))).expect("rock-electronic");
        assert!(rt.w > 0.0 && rt.n >= 1);
        assert!(g.fam_edges.iter().all(|x| x.a != x.b));
        assert!(g.fam_edges.windows(2).all(|w| (w[0].a, w[0].b) < (w[1].a, w[1].b)));
        let _ = j;
    }

    #[test]
    fn family_edges_keep_each_familys_strongest() {
        // star: family 0 links to 1..=5; each family keeps its 3 strongest, an edge survives if either end keeps it
        let fam = [0usize, 1, 2, 3, 4, 5];
        let edges: Vec<Edge> = (1..=5).map(|k| Edge { a: 0, b: k, w: k as f64 / 10.0, weak: false }).collect();
        let fe = family_edges(&edges, &fam, 6);
        // the leaves have room, so every edge stays
        assert_eq!(fe.len(), 5);
        // a dense clique of 6: 15 pairs, each family keeps 3
        let mut clique = Vec::new();
        for a in 0..6 {
            for b in a + 1..6 {
                clique.push(Edge { a, b, w: 0.1 + (a * 6 + b) as f64 / 100.0, weak: false });
            }
        }
        let fe = family_edges(&clique, &fam, 6);
        assert!(fe.len() < 15 && fe.len() >= 9, "{}", fe.len());
        let mut deg = vec![0; 6];
        for x in &fe {
            deg[x.a] += 1;
            deg[x.b] += 1;
        }
        assert!(deg.iter().all(|&d| d >= FAM_PER));
    }

    #[test]
    fn family_bubble_sits_at_the_centroid_of_its_members() {
        let g = zoom_lib();
        for f in &g.fams {
            let n = f.members.len() as f64;
            let (cx, cy) = (f.members.iter().map(|&i| g.nodes[i].x).sum::<f64>() / n, f.members.iter().map(|&i| g.nodes[i].y).sum::<f64>() / n);
            assert!((f.x - cx).abs() < 1e-12 && (f.y - cy).abs() < 1e-12, "{}", f.name);
            let far = f.members.iter().map(|&i| ((g.nodes[i].x - cx).powi(2) + (g.nodes[i].y - cy).powi(2)).sqrt()).fold(0.0, f64::max);
            assert!((f.spread - far).abs() < 1e-12);
            // opening from 0 to 1 moves a member from the centroid to its own spot, linearly
            let i = f.members[0];
            assert_eq!(drawn_pos(&g, i, 0.0), (f.x, f.y));
            assert_eq!(drawn_pos(&g, i, 1.0), (g.nodes[i].x, g.nodes[i].y));
            let h = drawn_pos(&g, i, 0.5);
            assert!((h.0 - (f.x + g.nodes[i].x) / 2.0).abs() < 1e-12);
        }
    }

    #[test]
    fn families_cluster_in_the_one_layout() {
        // members sit much closer to their own centroid than the centroids sit to each other
        let (g, a) = digest_library();
        let gr = build(&g, &a, &no());
        assert!(gr.fams.len() >= 8);
        let own: Vec<f64> = gr.nodes.iter().filter(|n| gr.fams[n.fam].members.len() > 1).map(|n| ((n.x - gr.fams[n.fam].x).powi(2) + (n.y - gr.fams[n.fam].y).powi(2)).sqrt()).collect();
        let mut between = Vec::new();
        for (i, f) in gr.fams.iter().enumerate() {
            for h in &gr.fams[i + 1..] {
                between.push(((f.x - h.x).powi(2) + (f.y - h.y).powi(2)).sqrt());
            }
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        assert!(mean(&own) * 2.0 < mean(&between), "{} vs {}", mean(&own), mean(&between));
    }

    #[test]
    fn level_of_detail_rises_with_zoom_and_has_hysteresis() {
        assert_eq!(lod_level(1.0, 0), 0);
        assert_eq!(lod_level(Z_MAJOR - 0.01, 0), 0);
        assert_eq!(lod_level(Z_MAJOR, 0), 1);
        assert_eq!(lod_level(Z_ALL - 0.01, 1), 1);
        assert_eq!(lod_level(Z_ALL, 1), 2);
        assert_eq!(lod_level(10.0, 0), 2); // a jump from far out
        // zooming out: a level is kept until the zoom falls LOD_EXIT below its entry
        assert_eq!(lod_level(Z_MAJOR - 0.01, 1), 1);
        assert_eq!(lod_level(Z_MAJOR * LOD_EXIT + 0.01, 1), 1);
        assert_eq!(lod_level(Z_MAJOR * LOD_EXIT - 0.01, 1), 0);
        assert_eq!(lod_level(Z_ALL - 0.01, 2), 2);
        assert_eq!(lod_level(Z_ALL * LOD_EXIT - 0.01, 2), 1);
        // wobbling around a boundary never flips back and forth
        let mut level = 0;
        let mut flips = 0;
        for k in 0..200 {
            let z = Z_MAJOR + 0.04 * ((k as f64) * 0.9).sin(); // within +-0.04 of the entry zoom
            let next = lod_level(z, level);
            if next != level {
                flips += 1;
            }
            level = next;
        }
        assert!(flips <= 1, "{flips} flips");
        // the song threshold falls with zoom
        assert!(min_size(0, 5.0).is_infinite());
        assert!(min_size(1, Z_MAJOR) > min_size(1, 3.0) && min_size(1, 3.0) > min_size(1, Z_ALL));
        assert_eq!(min_size(2, 5.0), 0.0);
    }

    #[test]
    fn lod_targets_open_only_what_is_in_view_and_grow_with_zoom() {
        let g = zoom_lib();
        let all = View { x0: -1.1, y0: -1.1, x1: 1.1, y1: 1.1 };
        let t0 = lod_targets(&g, 0, 1.0, &all);
        assert!(t0.open.iter().all(|&o| !o) && t0.show.iter().all(|&s| !s), "level 0 is bubbles only");
        let t2 = lod_targets(&g, 2, 5.0, &all);
        assert!(t2.open.iter().all(|&o| o) && t2.show.iter().all(|&s| s), "level 2 shows every genre");
        // level 1: each open family keeps its two biggest; the rest need the size threshold
        let t1 = lod_targets(&g, 1, Z_MAJOR, &all);
        assert!(t1.open.iter().all(|&o| o));
        for f in &g.fams {
            for &i in f.members.iter().take(ALWAYS_TOP) {
                assert!(t1.show[i], "{}", g.nodes[i].name);
            }
        }
        assert!(!t1.show[id(&g, "Gothic Rock")], "a small third member waits for a deeper zoom");
        let shown = |t: &Targets| t.show.iter().filter(|&&s| s).count();
        assert!(shown(&lod_targets(&g, 1, Z_ALL - 0.01, &all)) >= shown(&t1));
        assert!(shown(&t2) >= shown(&lod_targets(&g, 1, Z_ALL - 0.01, &all)));
        // a view that holds only the Electronic family: the others stay collapsed
        let e = &g.fams[fid(&g, "Electronic")];
        let tiny = View { x0: e.x - 0.001, y0: e.y - 0.001, x1: e.x + 0.001, y1: e.y + 0.001 };
        let far = g.fams.iter().all(|f| f.name == "Electronic" || ((f.x - e.x).abs() > 0.2 || (f.y - e.y).abs() > 0.2));
        if far {
            let t = lod_targets(&g, 2, 8.0, &tiny);
            for (k, f) in g.fams.iter().enumerate() {
                assert_eq!(t.open[k], f.name == "Electronic", "{}", f.name);
            }
        }
        // a view away from everything opens nothing
        let away = View { x0: 50.0, y0: 50.0, x1: 51.0, y1: 51.0 };
        assert!(lod_targets(&g, 2, 8.0, &away).open.iter().all(|&o| !o));
    }

    #[test]
    fn family_focus_zoom_opens_the_family_and_easing_converges() {
        let g = zoom_lib();
        for k in 0..g.fams.len() {
            let z = family_focus(&g, k);
            assert!(z >= Z_MAJOR * FOCUS_MIN - 1e-9 && z <= Z_ALL * FOCUS_MAX + 1e-9);
            assert_eq!(lod_level(z, 0), 1, "tapping a family lands on the major level, not the deepest");
        }
        let mut x = 0.0;
        let mut prev = 0.0;
        for _ in 0..120 {
            x = ease(x, 1.0, 1.0 / 60.0);
            assert!(x >= prev && x <= 1.0);
            prev = x;
        }
        assert_eq!(x, 1.0);
        assert!(ease(0.0, 1.0, 0.016) > 0.0 && ease(0.0, 1.0, 0.016) < 0.5);
        assert_eq!(ease(0.3, 0.3, 1.0), 0.3);
    }

    #[test]
    fn semantic_zoom_graph_is_deterministic() {
        let (a, b) = (zoom_lib(), zoom_lib());
        assert_eq!(a, b);
        let (g, al) = digest_library();
        assert_eq!(build(&g, &al, &no()), build(&g, &al, &no()));
    }

    /// The same library on both platforms must give the same graph: this digest is asserted in `GenreMapTest.kt` too.
    fn digest_library() -> (Vec<GenreIn>, Vec<AlbumIn>) {
        let names = [
            "Rock", "Electronic", "Hip Hop", "Jazz", "Blues", "Country", "Pop", "Metal", "Soul", "Folk", "Gothic Rock", "Techno", "Dubstep", "Chicago Blues", "Nashville Sound", "Hardcore Hip Hop", "Progressive Trance", "Trance", "Alt. Rock",
            "Alternative Rock", "Electronica", "Hip-Hop/Rap", "Alternatif et Indé", "Альтернативная музыка", "Latin", "Ranchera", "Soundtrack", "Film Scores", "Musical Theatre", "Oldies", "Rock & Roll", "Lo-Fi", "Nightcore", "P.Funk", "Funk", "Blue-Eyed Soul",
            "Other", "www.mp3-ogg.ru", "Qwixotic", "2012", "Spoken Word", "Drill", "Footwork", "Breakbeat", "Breakbeat Hardcore",
        ];
        let g: Vec<GenreIn> = names.iter().enumerate().map(|(i, n)| gi(n, 900 - 17 * i as u32)).collect();
        let a: Vec<AlbumIn> = (0..150usize).map(|i| al(&format!("a{}", i % 23), &[names[i % names.len()], names[(i * 7 + 3) % names.len()]])).collect();
        (g, a)
    }
    fn digest(gr: &Graph) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut feed = |s: &str| {
            for b in s.bytes().chain([0u8]) {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        };
        for n in &gr.nodes {
            feed(&format!("{}|{}|{}|{}|{}", n.name, n.songs, n.color, gr.fams[n.fam].name, n.rank));
        }
        for f in &gr.fams {
            feed(&format!("{}|{}|{}|{}|{:?}", f.name, f.color, f.songs, f.albums, f.members));
        }
        for e in &gr.fam_edges {
            feed(&format!("{}-{}-{}-{:.9}", e.a, e.b, e.n, e.w));
        }
        for e in &gr.edges {
            feed(&format!("{}-{}-{}-{:.9}", e.a, e.b, e.weak, e.w));
        }
        h
    }

    #[test]
    fn graph_is_deterministic_and_matches_the_android_digest() {
        let (g, a) = digest_library();
        let (g1, g2) = (build(&g, &a, &no()), build(&g, &a, &no()));
        assert_eq!(g1, g2);
        assert_eq!(digest(&g1), DIGEST_ALL, "update DIGEST_ALL here and in GenreMapTest.kt");
    }
    const DIGEST_ALL: u64 = 18181090854506584707;

    /// The generated tables are what `linux/data/genre_knowledge.txt` says (run tools/gen_genre_knowledge.py).
    #[test]
    fn generated_tables_match_the_source_file() {
        let src = include_str!("../data/genre_knowledge.txt");
        let mut kids = 0;
        for l in src.lines().map(str::trim).filter(|l| l.starts_with("parent ")) {
            let (p, c) = l["parent ".len()..].split_once(" = ").unwrap();
            for k in c.split(',').map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty() && *k != p.trim().to_lowercase()) {
                kids += 1;
                let e = gk::PARENTS.iter().find(|e| e.0 == k).unwrap_or_else(|| panic!("{k} missing from the generated table"));
                assert!(e.1.contains(&p.trim().to_lowercase().as_str()), "{k} lost parent {p}");
            }
        }
        assert!(kids > 600 && gk::PARENTS.len() > 450);
        let aliases = src.lines().filter(|l| l.starts_with("alias ")).count();
        assert_eq!(aliases, gk::ALIASES.len());
    }

    /// `GMAP_JSON=<file> cargo test report -- --ignored --nocapture`: isolated counts for a library dumped from the mock
    /// (`{"genres": [{name, songs, albums}], "albums": [{artist, genres}]}`).
    #[test]
    #[ignore]
    fn report_isolated_counts() {
        let Ok(path) = std::env::var("GMAP_JSON") else { return };
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let g: Vec<GenreIn> = v["genres"].as_array().unwrap().iter().map(|x| GenreIn { name: x["name"].as_str().unwrap().into(), songs: x["songs"].as_u64().unwrap() as u32, albums: x["albums"].as_u64().unwrap() as u32 }).collect();
        let a: Vec<AlbumIn> = v["albums"].as_array().unwrap().iter().map(|x| AlbumIn { artist: x["artist"].as_str().unwrap().into(), genres: x["genres"].as_array().unwrap().iter().map(|s| s.as_str().unwrap().into()).collect() }).collect();
        for label in ["All"] {
            let gr = build(&g, &a, &no());
            let alone: Vec<&str> = gr.nodes.iter().enumerate().filter(|(i, _)| gr.adj[*i].is_empty()).map(|(_, n)| n.name.as_str()).collect();
            let weak = gr.edges.iter().filter(|e| e.weak).count();
            println!("{label}: {} nodes, {} edges ({weak} weak), {} isolated: {alone:?}", gr.nodes.len(), gr.edges.len(), alone.len());
        }
    }
}
