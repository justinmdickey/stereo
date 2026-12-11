//! Discover: shelves of artists, albums and songs the listener does not own yet, from the radio server's
//! `GET /v1/discover`, plus the request to Lidarr (`POST /v1/discover/request`).
//! Pure (no GTK, no I/O) so it is unit-tested; the page is in `ui/discover.rs`.
//! Contract and wording: docs/design.md, "Discover (shared)". Same words as the Android app.

use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

pub const LOADING: &str = "Finding music...";
pub const EMPTY: &str = "Nothing to suggest yet. Play some more music and check back.";
pub const LOAD_FAILED: &str = "Couldn't load Discover";
pub const REFRESHING: &str = "Finding something different...";
pub const NOT_INTERESTED: &str = "Not interested";
pub const HIDE_FAILED: &str = "Couldn't hide that";
/// Artist reasons that start like this are written under each artist (they differ per tile).
pub const BECAUSE: &str = "Because you like";

/// A `null` (or missing) string becomes "".
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Artist,
    Album,
    Song,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Artist => "artist",
            Kind::Album => "album",
            Kind::Song => "song",
        }
    }

    /// Unknown kinds count as artists (the most common shelf item).
    fn from_str(s: &str) -> Kind {
        match s {
            "album" => Kind::Album,
            "song" => Kind::Song,
            _ => Kind::Artist,
        }
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
struct RawItem {
    #[serde(deserialize_with = "nullable")]
    kind: String,
    #[serde(deserialize_with = "nullable")]
    name: String,
    #[serde(deserialize_with = "nullable")]
    artist: String,
    #[serde(deserialize_with = "nullable")]
    mbid: String,
    year: Option<i64>,
    #[serde(deserialize_with = "nullable")]
    reason: String,
    #[serde(rename = "coverUrl")]
    cover_url: Option<String>,
    #[serde(rename = "listenUrl")]
    listen_url: Option<String>,
    #[serde(rename = "imageUrl")]
    image_url: Option<String>,
    #[serde(deserialize_with = "nullable")]
    requested: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    pub artist: String,
    pub mbid: String,
    pub year: Option<u32>,
    pub reason: String,
    pub cover_url: Option<String>,
    pub listen_url: Option<String>,
    /// An artist's photo (Wikimedia Commons or a cover from the Cover Art Archive); the letter circle stands in without it.
    pub image_url: Option<String>,
    pub requested: bool,
}

impl From<RawItem> for Item {
    fn from(r: RawItem) -> Item {
        Item {
            kind: Kind::from_str(&r.kind),
            name: r.name,
            artist: r.artist,
            mbid: r.mbid,
            year: r.year.filter(|y| *y > 0).map(|y| y as u32),
            reason: r.reason,
            cover_url: r.cover_url.filter(|u| web_url(u)),
            listen_url: r.listen_url.filter(|u| web_url(u)),
            image_url: r.image_url.filter(|u| web_url(u)),
            requested: r.requested,
        }
    }
}

impl<'de> Deserialize<'de> for Item {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Item, D::Error> {
        RawItem::deserialize(d).map(Item::from)
    }
}

/// Only http(s) links are followed (a cover is fetched, a Listen link goes to the system browser).
pub fn web_url(u: &str) -> bool {
    let u = u.trim();
    u.starts_with("https://") || u.starts_with("http://")
}

impl Item {
    /// The Request button exists for artists and albums, and only when the server has Lidarr.
    pub fn can_request(&self, server_can: bool) -> bool {
        server_can && self.kind != Kind::Song
    }

    /// Second line of a card: albums `Artist · 2019` (just the artist without a year), songs the artist, artists the
    /// "Because you like X" reason (other reasons are said once under the shelf title).
    pub fn subtitle(&self) -> Option<String> {
        match self.kind {
            Kind::Artist => Some(self.reason.trim().to_string()).filter(|r| r.starts_with(BECAUSE)),
            Kind::Album | Kind::Song => {
                let artist = self.artist.trim();
                match (artist.is_empty(), self.year) {
                    (false, Some(y)) if self.kind == Kind::Album => Some(format!("{artist} · {y}")),
                    (false, _) => Some(artist.to_string()),
                    (true, Some(y)) if self.kind == Kind::Album => Some(y.to_string()),
                    _ => None,
                }
            }
        }
    }

    /// The first letter for the round placeholder, upper-cased ("?" when the name has none).
    pub fn letter(&self) -> String {
        self.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
    }
}

/// Number of tints the round placeholder can take (`.dc-tint0` .. in style.css).
pub const TINTS: u32 = 8;

/// Which tint a name gets: the same name always the same one (FNV-1a over the lower-cased name).
pub fn tint_index(name: &str) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in name.trim().to_lowercase().bytes() {
        h = (h ^ b as u32).wrapping_mul(0x01000193);
    }
    h % TINTS
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Shelf {
    #[serde(deserialize_with = "nullable")]
    pub id: String,
    #[serde(deserialize_with = "nullable")]
    pub title: String,
    #[serde(deserialize_with = "nullable")]
    pub kind: String,
    #[serde(deserialize_with = "nullable")]
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Page {
    #[serde(rename = "canRequest", deserialize_with = "nullable")]
    pub can_request: bool,
    #[serde(deserialize_with = "nullable")]
    pub shelves: Vec<Shelf>,
    /// How many items this listener has marked "Not interested" (the Hidden list's count).
    #[serde(rename = "hiddenCount", deserialize_with = "nullable")]
    pub hidden_count: u32,
}

impl Shelf {
    /// The shelf's one-line reason, shown once under its title instead of on every tile. Items that all give the
    /// same reason ("Fans of X also play them") share it; a "..., by Artist" reason is cut before the ", by", and
    /// "New from X" becomes "New from artists you play". `None` when the reasons differ for real.
    pub fn subtitle(&self) -> Option<String> {
        let mut seen: Option<String> = None;
        for it in &self.items {
            let r = it.reason.trim();
            if r.is_empty() {
                continue;
            }
            let n = match r.split_once(", by ") {
                Some((head, _)) => head.to_string(),
                None if r.starts_with(BECAUSE) => return None, // per-tile text
                None if r.starts_with("New from ") => "New from artists you play".to_string(),
                None => r.to_string(),
            };
            match &seen {
                None => seen = Some(n),
                Some(p) if *p == n => {}
                Some(_) => return None,
            }
        }
        seen
    }
}

impl Page {
    pub fn parse(body: &str) -> Result<Page, String> {
        let mut p: Page = serde_json::from_str(body).map_err(|e| e.to_string())?;
        p.shelves.retain(|s| !s.items.is_empty()); // a shelf with no items is absent
        Ok(p)
    }

    pub fn is_empty(&self) -> bool {
        self.shelves.iter().all(|s| s.items.is_empty())
    }

    /// An item the server says was requested stays requested; after a successful request every copy of the same
    /// artist or album (it can sit on two shelves) turns to "Requested". Returns how many items changed.
    pub fn mark_requested(&mut self, kind: Kind, mbid: &str) -> usize {
        let mut n = 0;
        if mbid.is_empty() {
            return 0;
        }
        for s in &mut self.shelves {
            for i in &mut s.items {
                if i.kind == kind && i.mbid == mbid && !i.requested {
                    i.requested = true;
                    n += 1;
                }
            }
        }
        n
    }
}

impl Page {
    /// Drop every copy of an item after "Not interested" (an album by an artist that was hidden goes too).
    /// Returns how many items were removed.
    pub fn remove(&mut self, kind: Kind, mbid: &str, name: &str) -> usize {
        let mut n = 0;
        for s in &mut self.shelves {
            let before = s.items.len();
            s.items.retain(|i| {
                let same = i.kind == kind && ((!mbid.is_empty() && i.mbid == mbid) || (mbid.is_empty() && i.name == name));
                let by_hidden_artist = kind == Kind::Artist && i.kind == Kind::Album && i.artist.eq_ignore_ascii_case(name);
                !(same || by_hidden_artist)
            });
            n += before - s.items.len();
        }
        self.shelves.retain(|s| !s.items.is_empty());
        n
    }
}

/// One entry of the Hidden list (`GET /v1/discover/hidden`).
#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Hidden {
    #[serde(deserialize_with = "nullable")]
    pub kind: String,
    #[serde(deserialize_with = "nullable")]
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub artist: String,
    #[serde(deserialize_with = "nullable")]
    pub mbid: String,
}

impl Hidden {
    /// "Artist" for an artist, "Album by X" for an album.
    pub fn line(&self) -> (String, String) {
        if self.kind == "album" && !self.artist.trim().is_empty() {
            (self.name.clone(), format!("Album by {}", self.artist.trim()))
        } else {
            (self.name.clone(), if self.kind == "album" { "Album".into() } else { "Artist".into() })
        }
    }

    pub fn body(&self) -> Value {
        hide_json(&self.kind, &self.name, &self.artist, &self.mbid)
    }
}

pub fn parse_hidden(body: &str) -> Result<Vec<Hidden>, String> {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct R {
        #[serde(deserialize_with = "nullable")]
        items: Vec<Hidden>,
    }
    serde_json::from_str::<R>(body).map(|r| r.items).map_err(|e| e.to_string())
}

fn hide_json(kind: &str, name: &str, artist: &str, mbid: &str) -> Value {
    let mut v = json!({ "kind": kind, "name": name });
    if !artist.trim().is_empty() && kind == "album" {
        v["artist"] = json!(artist);
    }
    if !mbid.is_empty() {
        v["mbid"] = json!(mbid);
    }
    v
}

/// `POST /v1/discover/hide` and `/unhide` body.
pub fn hide_body(item: &Item) -> Value {
    hide_json(item.kind.as_str(), &item.name, &item.artist, &item.mbid)
}

/// `POST /v1/discover/request` body.
pub fn request_body(item: &Item) -> Value {
    json!({ "kind": item.kind.as_str(), "mbid": item.mbid, "name": item.name })
}

/// The HTTP status inside a `RadioApi` error text ("Radio station: HTTP 502"), if it has one.
pub fn status_of(err: &str) -> Option<u16> {
    let rest = err.rsplit("HTTP ").next().filter(|_| err.contains("HTTP "))?;
    rest.trim().split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// The toast for a failed request.
pub fn request_error(err: &str) -> &'static str {
    match status_of(err) {
        Some(503) => "Lidarr isn't set up on the server",
        Some(502) => "Lidarr couldn't take that request",
        _ => "Couldn't send the request",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf_with(reasons: &[&str]) -> Shelf {
        Shelf { items: reasons.iter().map(|r| Item { reason: r.to_string(), ..Default::default() }).collect(), ..Default::default() }
    }

    #[test]
    fn shelf_subtitle_says_the_reason_once() {
        assert_eq!(shelf_with(&["Fans of A also play them", "Fans of A also play them"]).subtitle().as_deref(), Some("Fans of A also play them"));
        assert_eq!(shelf_with(&["Not in your library yet, by A", "Not in your library yet, by B"]).subtitle().as_deref(), Some("Not in your library yet"));
        assert_eq!(shelf_with(&["New from A", "New from B"]).subtitle().as_deref(), Some("New from artists you play"));
        assert_eq!(shelf_with(&["7 plays on X", "3 plays on X"]).subtitle(), None);
        assert_eq!(shelf_with(&["", ""]).subtitle(), None);
    }

    const BODY: &str = r#"{"canRequest":true,"shelves":[
      {"id":"because-1","title":"Because you play Velvet Lanterns","kind":"artist","items":[
        {"kind":"artist","name":"Copper Tide","artist":"Copper Tide","mbid":"m1","year":null,"reason":"Fans of Velvet Lanterns also play them",
         "coverUrl":null,"listenUrl":"https://listenbrainz.org/artist/m1/","requested":false}]},
      {"id":"empty","title":"Nothing","kind":"album","items":[]},
      {"id":"missing","title":"More from artists you have","kind":"album","items":[
        {"kind":"album","name":"Spare Parts","artist":"Quiet Engines","mbid":"m2","year":2019,"reason":"r","coverUrl":"https://coverartarchive.org/x.jpg","listenUrl":null,"requested":true}]},
      {"id":"wishlist","title":"Wishlist","kind":"song","items":[
        {"kind":"song","name":"Borrowed Time","artist":"Nobody Known","mbid":null,"year":null,"reason":null,"coverUrl":null,"listenUrl":"ftp://nope"}]}]}"#;

    #[test]
    fn parses_nulls_and_drops_empty_shelves() {
        let p = Page::parse(BODY).unwrap();
        assert!(p.can_request);
        assert_eq!(p.shelves.len(), 3);
        let a = &p.shelves[0].items[0];
        assert_eq!((a.kind, a.year, a.cover_url.as_deref()), (Kind::Artist, None, None));
        assert!(a.listen_url.is_some() && !a.requested);
        let al = &p.shelves[1].items[0];
        assert_eq!((al.year, al.requested), (Some(2019), true));
        assert!(al.listen_url.is_none() && al.cover_url.is_some());
        let s = &p.shelves[2].items[0];
        assert_eq!((s.mbid.as_str(), s.reason.as_str()), ("", ""));
        assert!(s.listen_url.is_none(), "non-http links are dropped");
    }

    #[test]
    fn empty_and_odd_bodies() {
        let p = Page::parse(r#"{"canRequest":false,"shelves":[]}"#).unwrap();
        assert!(p.is_empty() && !p.can_request);
        assert!(Page::parse("{}").unwrap().is_empty());
        assert!(Page::parse(r#"{"shelves":null,"canRequest":null}"#).unwrap().is_empty());
        assert!(Page::parse("not json").is_err());
    }

    #[test]
    fn can_request_rules() {
        let p = Page::parse(BODY).unwrap();
        let (artist, album, song) = (&p.shelves[0].items[0], &p.shelves[1].items[0], &p.shelves[2].items[0]);
        assert!(artist.can_request(true) && album.can_request(true));
        assert!(!song.can_request(true));
        assert!(!artist.can_request(false) && !album.can_request(false));
    }

    #[test]
    fn subtitle_and_letter() {
        let p = Page::parse(BODY).unwrap();
        assert_eq!(p.shelves[0].items[0].subtitle(), None);
        assert_eq!(p.shelves[1].items[0].subtitle().as_deref(), Some("Quiet Engines · 2019"));
        assert_eq!(p.shelves[2].items[0].subtitle().as_deref(), Some("Nobody Known"));
        let mut i = p.shelves[1].items[0].clone();
        i.year = None;
        assert_eq!(i.subtitle().as_deref(), Some("Quiet Engines"));
        i.name = "  (the) orchard".into();
        assert_eq!(i.letter(), "T");
        i.name = "...".into();
        assert_eq!(i.letter(), "?");
    }

    #[test]
    fn requested_updates_every_copy() {
        let mut p = Page::parse(BODY).unwrap();
        let mut dup = p.shelves[0].items[0].clone();
        dup.requested = false;
        p.shelves[1].items.push(dup); // same artist on a second shelf
        assert_eq!(p.mark_requested(Kind::Artist, "m1"), 2);
        assert_eq!(p.mark_requested(Kind::Artist, "m1"), 0);
        assert_eq!(p.mark_requested(Kind::Album, "m1"), 0, "kind must match");
        assert_eq!(p.mark_requested(Kind::Song, ""), 0, "songs have no mbid");
        assert!(p.shelves[0].items[0].requested);
    }

    #[test]
    fn request_body_fields() {
        let p = Page::parse(BODY).unwrap();
        assert_eq!(request_body(&p.shelves[1].items[0]), json!({"kind":"album","mbid":"m2","name":"Spare Parts"}));
    }

    #[test]
    fn artist_reason_is_the_tile_subtitle_and_not_the_shelf_one() {
        let it = |r: &str| Item { kind: Kind::Artist, reason: r.into(), ..Default::default() };
        assert_eq!(it("Because you like Velvet Lanterns").subtitle().as_deref(), Some("Because you like Velvet Lanterns"));
        assert_eq!(it("Fans of X also play them").subtitle(), None);
        let sh = Shelf { items: vec![it("Because you like A"), it("Because you like A")], ..Default::default() };
        assert_eq!(sh.subtitle(), None, "each tile carries its own reason");
    }

    #[test]
    fn new_fields_parse_and_old_pages_still_do() {
        let p = Page::parse(r#"{"canRequest":true,"hiddenCount":2,"shelves":[{"id":"artists","title":"T","kind":"artist","items":[
            {"kind":"artist","name":"A","mbid":"m1","imageUrl":"https://commons.example/a.jpg"},
            {"kind":"artist","name":"B","mbid":"m2","imageUrl":"ftp://nope"}]}]}"#).unwrap();
        assert_eq!(p.hidden_count, 2);
        assert_eq!(p.shelves[0].items[0].image_url.as_deref(), Some("https://commons.example/a.jpg"));
        assert!(p.shelves[0].items[1].image_url.is_none());
        assert_eq!(Page::parse(BODY).unwrap().hidden_count, 0);
    }

    #[test]
    fn hiding_removes_every_copy_and_empty_shelves() {
        let mut p = Page::parse(BODY).unwrap();
        assert_eq!(p.remove(Kind::Artist, "m1", "Copper Tide"), 1);
        assert_eq!(p.shelves.len(), 2, "the artist shelf had only that item");
        assert_eq!(p.remove(Kind::Album, "", "Spare Parts"), 1, "no mbid: by name");
        assert_eq!(p.remove(Kind::Album, "m2", "x"), 0);
        let mut q = Page::parse(BODY).unwrap();
        assert_eq!(q.remove(Kind::Artist, "zz", "Quiet Engines"), 1, "hiding an artist takes their albums off the page too");
    }

    #[test]
    fn hide_bodies_and_hidden_list() {
        let p = Page::parse(BODY).unwrap();
        assert_eq!(hide_body(&p.shelves[0].items[0]), json!({"kind":"artist","name":"Copper Tide","mbid":"m1"}));
        assert_eq!(hide_body(&p.shelves[1].items[0]), json!({"kind":"album","name":"Spare Parts","artist":"Quiet Engines","mbid":"m2"}));
        let h = parse_hidden(r#"{"items":[{"kind":"album","name":"Spare Parts","artist":"Quiet Engines","mbid":null,"hiddenAt":5},{"kind":"artist","name":"Low Meridian"}]}"#).unwrap();
        assert_eq!(h[0].line(), ("Spare Parts".to_string(), "Album by Quiet Engines".to_string()));
        assert_eq!(h[1].line().1, "Artist");
        assert_eq!(h[0].body(), json!({"kind":"album","name":"Spare Parts","artist":"Quiet Engines"}));
        assert!(parse_hidden("{}").unwrap().is_empty() && parse_hidden("nope").is_err());
    }

    #[test]
    fn error_mapping() {
        assert_eq!(status_of("Radio station: HTTP 503"), Some(503));
        assert_eq!(status_of("Could not reach the radio station"), None);
        assert_eq!(request_error("Radio station: HTTP 503"), "Lidarr isn't set up on the server");
        assert_eq!(request_error("Radio station: HTTP 502"), "Lidarr couldn't take that request");
        assert_eq!(request_error("Radio station: HTTP 500"), "Couldn't send the request");
        assert_eq!(request_error("Could not reach the radio station"), "Couldn't send the request");
    }

    #[test]
    fn tint_is_stable_and_in_range() {
        assert_eq!(tint_index("Copper Tide"), tint_index(" copper tide "));
        assert!((0..50).all(|i| tint_index(&format!("name {i}")) < TINTS));
        let distinct: std::collections::HashSet<_> = (0..50).map(|i| tint_index(&format!("name {i}"))).collect();
        assert!(distinct.len() > 3);
    }

    #[test]
    fn web_urls() {
        assert!(web_url("https://a.b/c") && web_url("http://a.b"));
        assert!(!web_url("file:///etc/passwd") && !web_url("") && !web_url("javascript:1"));
    }
}
