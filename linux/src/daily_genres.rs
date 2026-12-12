//! Which genres the Daily Mixes are built on (docs/design.md, "Mixes"). Port of Android's `DailyGenres.kt`.
//!
//! Raw tags are first merged into groups: with the server's cleaned genres (`genre_clean::Store`) a tag is its
//! canonical genre; without them (server unreachable, cache empty) tags merge locally by words (case, "&"/"and",
//! hyphens) and a tag that contains another played tag as a whole word joins it ("punk rock" under "punk"). A group's
//! mix draws from all its member tags.
//!
//! Picking: up to `HISTORY_MAX` groups from the genres of your frequent albums (most albums first, ties A-Z), at most
//! `PER_FAMILY` per family. The rest, up to `MAX`, come from library genres you play less that have at least
//! `MIN_SONGS` songs, always from the family with the fewest mixes so far and chosen by the day's seed, so the choice
//! is stable for the day but changes tomorrow. A family the table does not know ("Other") never counts against the cap.

use std::collections::{HashMap, HashSet};

use crate::api::Genre;
use crate::genre_clean::Store;
use crate::genre_map::{self, OTHER};
use crate::mixes::shuffled;

pub const MAX: usize = 6;
pub const HISTORY_MAX: usize = 4;
pub const PER_FAMILY: usize = 2;
pub const MIN_SONGS: u32 = 40;

/// One Daily Mix: its label, the raw library tags to draw songs from (biggest first) and the family it counts under.
#[derive(Debug, Clone, PartialEq)]
pub struct DailyPick {
    pub label: String,
    pub tags: Vec<String>,
    pub family: String,
}

#[derive(Clone)]
struct Group {
    id: String,
    label: String,
    family: String,
    words: Option<Vec<String>>,
    weight: u32,
    songs: u32,
    /// lower-cased tag -> (shown spelling, songs), in first-seen order
    tags: Vec<(String, String, u32)>,
}

impl Group {
    fn new(id: &str, label: &str, family: &str, words: Option<Vec<String>>) -> Group {
        Group { id: id.into(), label: label.into(), family: family.into(), words, weight: 0, songs: 0, tags: Vec::new() }
    }
    fn add(&mut self, tag: &str, songs: u32) {
        let (t, k) = (tag.trim(), tag.trim().to_lowercase());
        match self.tags.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.2 = x.2.max(songs),
            None => self.tags.push((k, t.to_string(), songs)),
        }
    }
}

fn contains_run(words: &[String], run: &[String]) -> bool {
    !run.is_empty() && words.len() >= run.len() && words.windows(run.len()).any(|w| w == run)
}

/// `history`: one raw genre tag per frequent album (blank = none). `library`: the library's raw genres with song
/// counts. `store`: the cleaned genres, or `None`. Returns up to `max` picks.
pub fn pick(history: &[String], library: &[Genre], store: Option<&Store>, seed: u64, max: usize) -> Vec<DailyPick> {
    let clean = store.filter(|s| s.ready());
    // The group of a tag (a fresh, empty-counted copy; counts are kept by the callers).
    let base = |tag: &str| -> Option<Group> {
        let t = tag.trim();
        if t.is_empty() || genre_map::is_junk(t) {
            return None;
        }
        if let Some((s, key)) = clean.and_then(|s| s.resolve(t).map(|k| (s, k))) {
            let c = &s.canon[&key];
            return Some(Group::new(&format!("c:{key}"), &c.label, &c.family, None));
        }
        let mut words = genre_map::tokens(t);
        if words.is_empty() {
            words = vec![t.to_lowercase()];
        }
        Some(Group::new(&format!("t:{}", words.concat()), t, genre_map::family_of(t, &HashMap::new()), Some(words)))
    };

    // Played groups, in first-seen order.
    let mut played: Vec<Group> = Vec::new();
    for tag in history {
        if let Some(b) = base(tag) {
            let i = match played.iter().position(|g| g.id == b.id) {
                Some(i) => i,
                None => {
                    played.push(b);
                    played.len() - 1
                }
            };
            played[i].weight += 1;
            played[i].add(tag, 0);
        }
    }
    // A local group that contains another played local group as a whole-word run folds into it.
    let anchors: Vec<Group> = played.iter().filter(|g| g.words.is_some()).cloned().collect();
    let anchor_for = |words: &[String], own: &str| -> Option<String> {
        let mut c: Vec<&Group> = anchors
            .iter()
            .filter(|a| a.id != own && a.words.as_ref().map(|w| w.len() < words.len() && contains_run(words, w)).unwrap_or(false))
            .collect();
        c.sort_by(|a, b| b.weight.cmp(&a.weight).then(a.words.as_ref().unwrap().len().cmp(&b.words.as_ref().unwrap().len())).then(a.id.cmp(&b.id)));
        c.first().map(|g| g.id.clone())
    };
    let mut merged: Vec<Group> = Vec::new();
    for g in &played {
        let root_id = g.words.as_ref().and_then(|w| anchor_for(w, &g.id)).unwrap_or_else(|| g.id.clone());
        let i = match merged.iter().position(|m| m.id == root_id) {
            Some(i) => i,
            None => {
                let mut r = anchors.iter().find(|a| a.id == root_id).cloned().unwrap_or_else(|| g.clone());
                r.weight = 0;
                r.tags.clear();
                merged.push(r);
                merged.len() - 1
            }
        };
        merged[i].weight += g.weight;
        for (_, shown, n) in &g.tags {
            merged[i].add(shown, *n);
        }
    }
    // Library: sizes and member tags, folded the same way.
    let mut lib: Vec<Group> = Vec::new();
    for gen in library {
        let Some(g0) = base(&gen.value) else { continue };
        let id = g0.words.as_ref().and_then(|w| anchor_for(w, &g0.id)).unwrap_or_else(|| g0.id.clone());
        let i = match lib.iter().position(|g| g.id == id) {
            Some(i) => i,
            None => {
                let src = merged.iter().find(|m| m.id == id).or_else(|| anchors.iter().find(|a| a.id == id)).cloned().unwrap_or(g0);
                let mut r = src;
                r.weight = 0;
                r.songs = 0;
                r.tags.clear();
                lib.push(r);
                lib.len() - 1
            }
        };
        lib[i].songs += gen.song_count;
        lib[i].add(&gen.value, gen.song_count);
    }
    let members = |id: &str| -> Vec<String> {
        let mut all: Vec<(String, String, u32)> = Vec::new();
        for src in merged.iter().chain(lib.iter()).filter(|g| g.id == id) {
            for (k, shown, n) in &src.tags {
                match all.iter_mut().find(|x| &x.0 == k) {
                    Some(x) => x.2 = x.2.max(*n),
                    None => all.push((k.clone(), shown.clone(), *n)),
                }
            }
        }
        all.sort_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(&b.1)));
        all.into_iter().map(|x| x.1).collect()
    };

    let mut fam_count: HashMap<String, usize> = HashMap::new();
    let fam_key = |g: &Group| if g.family == OTHER { format!("other:{}", g.id) } else { g.family.clone() };
    let mut out: Vec<Group> = Vec::new();
    let take = |g: &Group, out: &mut Vec<Group>, fam_count: &mut HashMap<String, usize>| {
        out.push(g.clone());
        *fam_count.entry(fam_key(g)).or_insert(0) += 1;
    };

    let mut by_weight = merged.clone();
    by_weight.sort_by(|a, b| b.weight.cmp(&a.weight).then(a.label.to_lowercase().cmp(&b.label.to_lowercase())));
    for g in &by_weight {
        if out.len() < HISTORY_MAX.min(max) && fam_count.get(&fam_key(g)).copied().unwrap_or(0) < PER_FAMILY {
            take(g, &mut out, &mut fam_count);
        }
    }
    let used: HashSet<String> = merged.iter().map(|g| g.id.clone()).collect();
    let mut pool: Vec<Group> = lib.iter().filter(|g| !used.contains(&g.id) && g.songs >= MIN_SONGS).cloned().collect();
    pool.sort_by(|a, b| a.id.cmp(&b.id));
    let mut candidates = shuffled(pool, seed);
    while out.len() < max {
        let open: Vec<usize> = (0..candidates.len()).filter(|&i| fam_count.get(&fam_key(&candidates[i])).copied().unwrap_or(0) < PER_FAMILY).collect();
        let Some(least) = open.iter().map(|&i| fam_count.get(&fam_key(&candidates[i])).copied().unwrap_or(0)).min() else { break };
        let i = *open.iter().find(|&&i| fam_count.get(&fam_key(&candidates[i])).copied().unwrap_or(0) == least).unwrap();
        let g = candidates.remove(i);
        take(&g, &mut out, &mut fam_count);
    }
    // Still short (a thin library): the played groups the history cap held back, family cap permitting.
    for g in &by_weight {
        if out.len() < max && !out.iter().any(|o| o.id == g.id) && fam_count.get(&fam_key(g)).copied().unwrap_or(0) < PER_FAMILY {
            take(g, &mut out, &mut fam_count);
        }
    }
    out.iter().map(|g| DailyPick { label: g.label.clone(), tags: members(&g.id), family: g.family.clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genre_clean::{Canon, RawTag};

    fn lib(g: &[(&str, u32)]) -> Vec<Genre> {
        g.iter().map(|(n, s)| Genre { value: n.to_string(), song_count: *s, album_count: s / 10 }).collect()
    }
    fn hist(g: &[(&str, usize)]) -> Vec<String> {
        g.iter().flat_map(|(n, k)| std::iter::repeat(n.to_string()).take(*k)).collect()
    }
    /// A cleaned-genre store: each raw tag -> (canonical key, family); the label is the key with a capital.
    fn store(rows: &[(&str, &str, &str)]) -> Store {
        let mut s = Store::default();
        s.version = 1.0;
        for (tag, key, fam) in rows {
            let mut label = key.to_string();
            label[..1].make_ascii_uppercase();
            s.canon.insert(key.to_string(), Canon { label, family: fam.to_string(), albums: 1, songs: 1, ..Default::default() });
            s.raw.insert(tag.to_string(), RawTag { to: vec![key.to_string()], stage: String::new() });
        }
        s
    }
    fn labels(p: &[DailyPick]) -> Vec<&str> {
        p.iter().map(|x| x.label.as_str()).collect()
    }

    #[test]
    fn punk_and_punk_rock_become_one_mix_that_draws_from_both_tags() {
        let h: Vec<String> = ["Country", "punk", "punk rock", "Punk Rock", "punk"].iter().map(|s| s.to_string()).collect();
        let p = pick(&h, &lib(&[("Country", 500), ("punk", 300), ("punk rock", 200)]), None, 1, MAX);
        assert_eq!(p.len(), 2);
        let punk = p.iter().find(|x| x.label.eq_ignore_ascii_case("punk")).expect("punk mix");
        let mut t: Vec<String> = punk.tags.iter().map(|t| t.to_lowercase()).collect();
        t.sort();
        assert_eq!(t, vec!["punk", "punk rock"]);
    }

    #[test]
    fn case_ampersand_and_hyphens_do_not_make_a_second_mix() {
        let h: Vec<String> = ["Drum & Bass", "drum and bass", "Hip-Hop", "hip hop"].iter().map(|s| s.to_string()).collect();
        let p = pick(&h, &[], None, 1, MAX);
        assert_eq!(p.len(), 2);
    }

    #[test]
    fn a_cleaned_store_merges_raw_tags_to_one_canonical_genre() {
        let s = store(&[("Hip-Hop", "hip hop", "Hip-Hop"), ("Rap", "hip hop", "Hip-Hop"), ("Folk", "folk", "Folk")]);
        let h = hist(&[("Hip-Hop", 1), ("Rap", 1), ("Folk", 1)]);
        let p = pick(&h, &lib(&[("Hip-Hop", 100), ("Rap", 90), ("Folk", 80)]), Some(&s), 1, MAX);
        assert_eq!(labels(&p), vec!["Hip hop", "Folk"]);
        assert_eq!(p[0].tags.len(), 2);
    }

    #[test]
    fn at_most_two_per_family_from_history_then_library_genres_fill_the_rest() {
        let s = store(&[
            ("a", "a", "Rock"), ("b", "b", "Rock"), ("c", "c", "Rock"), ("d", "d", "Rock"),
            ("jazz", "jazz", "Jazz"), ("folk", "folk", "Folk"), ("trance", "trance", "Electronic"), ("tiny", "tiny", "Soul"),
        ]);
        let h = hist(&[("a", 9), ("b", 8), ("c", 7), ("d", 6), ("jazz", 2)]);
        let l = lib(&[("a", 90), ("b", 90), ("c", 90), ("d", 90), ("jazz", 90), ("folk", 60), ("trance", 45), ("tiny", 12)]);
        let p = pick(&h, &l, Some(&s), 7, MAX);
        // a, b (Rock is then full: c and d stay out), jazz, then folk and trance; tiny has too few songs
        assert_eq!(p.len(), 5);
        let mut per: HashMap<&str, usize> = HashMap::new();
        for x in &p {
            *per.entry(x.family.as_str()).or_default() += 1;
        }
        assert!(per.values().all(|n| *n <= PER_FAMILY));
        assert_eq!(&labels(&p)[..3], ["A", "B", "Jazz"]);
        assert!(labels(&p).contains(&"Folk") && labels(&p).contains(&"Trance"));
        assert!(!labels(&p).contains(&"Tiny") && !labels(&p).contains(&"C") && !labels(&p).contains(&"D"));
    }

    #[test]
    fn fill_prefers_a_family_with_no_mix_and_is_stable_for_the_day() {
        let s = store(&[("a", "a", "Rock"), ("b", "b", "Rock"), ("c", "c", "Rock"), ("jazz", "jazz", "Jazz"), ("soul", "soul", "Soul"), ("blues", "blues", "Blues")]);
        let l = lib(&[("a", 99), ("b", 99), ("c", 99), ("jazz", 99), ("soul", 99), ("blues", 99)]);
        let h = hist(&[("a", 1), ("b", 1)]);
        let first = pick(&h, &l, Some(&s), 42, MAX);
        assert_eq!(first, pick(&h, &l, Some(&s), 42, MAX));
        let mut got = labels(&first);
        got.sort();
        assert_eq!(got, vec!["A", "B", "Blues", "Jazz", "Soul"]);
    }

    #[test]
    fn empty_history_falls_back_to_the_library_and_junk_is_ignored() {
        let p = pick(&[], &lib(&[("Folk", 300), ("Jazz", 120), ("Tiny", 10)]), None, 3, MAX);
        let mut got = labels(&p);
        got.sort();
        assert_eq!(got, vec!["Folk", "Jazz"]);
        assert!(pick(&[], &[], None, 3, MAX).is_empty());
        let h: Vec<String> = ["Other", "12345", "Blues"].iter().map(|s| s.to_string()).collect();
        assert_eq!(labels(&pick(&h, &lib(&[("Other", 900)]), None, 1, MAX)), vec!["Blues"]);
    }

    #[test]
    fn six_daily_mixes_get_six_different_swatches() {
        let sw: Vec<_> = (1..=6).map(|n| crate::mixes::daily_info(n, "x").swatch).collect();
        for i in 0..6 {
            for j in i + 1..6 {
                assert_ne!(sw[i], sw[j]);
            }
        }
        assert_eq!(sw[0], crate::mixes::daily_info(7, "x").swatch);
    }
}
