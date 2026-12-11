//! Requests: ask for music the library lacks (search, artist preview, add, status list, retry, dismiss) through the
//! radio server's `/v1/requests/*`, which is the only thing that talks to Lidarr, plus the ready alerts.
//! Pure (no GTK, no I/O) so it is unit-tested; the pages are in `ui/requests.rs`.
//! Contract and wording: docs/design.md, "Requests (shared)". Same words as the Android app.

use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

pub const SECTION: &str = "Not in your library";
pub const FOOTNOTE: &str = "Results from MusicBrainz via Lidarr.";
pub const SEARCH_FAILED: &str = "Couldn't reach Lidarr right now. Your library results are still shown.";
pub const ADD_QUESTION: &str = "What should Stereo get?";
pub const MORE_OPTIONS: &str = "More options";
pub const DEFAULTS_LINE: &str = "Quality and folder: using your Lidarr defaults";
pub const NOT_SET_UP: &str = "Lidarr isn't set up on the server";
pub const REFUSED: &str = "Lidarr couldn't take that request";
pub const SEND_FAILED: &str = "Couldn't send the request";
pub const LIST_FOOTER: &str = "Not found items are retried by Lidarr on its own; Retry searches again now.";
pub const EMPTY: &str = "Nothing requested yet. Search for an artist and tap + to add it.";
pub const LOAD_FAILED: &str = "Couldn't load Requests";
pub const HOME_SUB: &str = "What you asked for, and where it is";
pub const NOTIFY_TITLE: &str = "Notify when requests are ready";
pub const NOTIFY_SUB: &str = "A notification when something you asked for can be played.";
/// The Requests page refreshes itself this often while it is open and anything is active.
pub const REFRESH_SECS: u32 = 10;
/// Ready alerts: how often the running app asks.
pub const POLL_SECS: u32 = 180;
/// Typing is debounced this long; a shorter query never asks the server.
pub const DEBOUNCE_MS: u64 = 400;
pub const MIN_QUERY: usize = 2;

fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// The server's row id is a number; a string is accepted too.
fn id_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s,
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

// ---------------------------------------------------------------- debounce

/// Which query is current: every keystroke takes a new number, and an answer (or a timer) holding an older one is dropped.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Latest(u32);

impl Latest {
    pub fn bump(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(1);
        self.0
    }
    pub fn is_current(&self, n: u32) -> bool {
        self.0 == n
    }
}

/// The query the server is asked about: trimmed, and only when it has at least two characters.
pub fn search_query(q: &str) -> Option<String> {
    let q = q.trim();
    (q.chars().count() >= MIN_QUERY).then(|| q.to_string())
}

// ---------------------------------------------------------------- search and preview

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Have {
    /// Navidrome or Lidarr has it: the library section above already shows it.
    Library,
    Requested,
    #[default]
    None,
}

impl Have {
    fn from_str(s: &str) -> Have {
        match s {
            "library" => Have::Library,
            "requested" => Have::Requested,
            _ => Have::None,
        }
    }
}

fn have<'de, D: Deserializer<'de>>(d: D) -> Result<Have, D::Error> {
    Ok(Have::from_str(&Option::<String>::deserialize(d)?.unwrap_or_default()))
}

fn web(u: Option<String>) -> Option<String> {
    u.filter(|u| crate::discover::web_url(u))
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ArtistHit {
    #[serde(deserialize_with = "nullable")]
    pub mbid: String,
    #[serde(deserialize_with = "nullable")]
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub disambiguation: String,
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub kind: String,
    #[serde(deserialize_with = "nullable")]
    pub hint: String,
    #[serde(rename = "imageUrl")]
    pub image_url: Option<String>,
    #[serde(deserialize_with = "have")]
    pub state: Have,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct AlbumHit {
    #[serde(deserialize_with = "nullable")]
    pub mbid: String,
    #[serde(deserialize_with = "nullable")]
    pub title: String,
    #[serde(deserialize_with = "nullable")]
    pub artist: String,
    #[serde(rename = "artistMbid", deserialize_with = "nullable")]
    pub artist_mbid: String,
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub kind: String,
    pub year: Option<i64>,
    #[serde(rename = "coverUrl")]
    pub cover_url: Option<String>,
    #[serde(deserialize_with = "have")]
    pub state: Have,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Search {
    #[serde(deserialize_with = "nullable")]
    pub artists: Vec<ArtistHit>,
    #[serde(deserialize_with = "nullable")]
    pub albums: Vec<AlbumHit>,
    #[serde(rename = "lidarrOk", deserialize_with = "nullable")]
    pub lidarr_ok: bool,
    #[serde(deserialize_with = "nullable")]
    pub message: Option<String>,
}

impl Search {
    pub fn parse(body: &str) -> Result<Search, String> {
        let mut s: Search = serde_json::from_str(body).map_err(|e| e.to_string())?;
        // Library results are already in the section above; image links are http(s) only.
        s.artists.retain(|a| a.state != Have::Library && !a.mbid.is_empty() && !a.name.is_empty());
        s.albums.retain(|a| a.state != Have::Library && !a.mbid.is_empty() && !a.title.is_empty());
        for a in &mut s.artists {
            a.image_url = web(a.image_url.take());
        }
        for a in &mut s.albums {
            a.cover_url = web(a.cover_url.take());
        }
        s.message = s.message.filter(|m| !m.trim().is_empty());
        Ok(s)
    }

    /// "Nothing found: the section is simply absent" (a server message alone still shows).
    pub fn is_empty(&self) -> bool {
        self.artists.is_empty() && self.albums.is_empty() && self.message.is_none()
    }
}

impl ArtistHit {
    /// Second line of an artist row: `Artist · <hint>`, or the type when the server had no hint.
    pub fn line(&self) -> String {
        let extra = if !self.hint.trim().is_empty() { self.hint.trim() } else { self.kind.trim() };
        if extra.is_empty() { "Artist".into() } else { format!("Artist · {extra}") }
    }
}

impl AlbumHit {
    /// `Album · <artist> · <year>`; parts the server did not give are left out.
    pub fn line(&self) -> String {
        let mut s = String::from("Album");
        if !self.artist.trim().is_empty() {
            s = format!("{s} · {}", self.artist.trim());
        }
        if let Some(y) = self.year.filter(|y| *y > 0) {
            s = format!("{s} · {y}");
        }
        s
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct PreviewAlbum {
    #[serde(deserialize_with = "nullable")]
    pub mbid: String,
    #[serde(deserialize_with = "nullable")]
    pub title: String,
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub kind: String,
    pub year: Option<i64>,
    #[serde(rename = "coverUrl")]
    pub cover_url: Option<String>,
    #[serde(deserialize_with = "have")]
    pub state: Have,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Preview {
    #[serde(flatten)]
    pub artist: ArtistHit,
    #[serde(deserialize_with = "nullable")]
    pub overview: String,
    #[serde(deserialize_with = "nullable")]
    pub message: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub albums: Vec<PreviewAlbum>,
}

impl Preview {
    pub fn parse(body: &str) -> Result<Preview, String> {
        let mut p: Preview = serde_json::from_str(body).map_err(|e| e.to_string())?;
        p.artist.image_url = web(p.artist.image_url.take());
        p.albums.retain(|a| !a.mbid.is_empty() && !a.title.is_empty());
        for a in &mut p.albums {
            a.cover_url = web(a.cover_url.take());
        }
        p.message = p.message.filter(|m| !m.trim().is_empty());
        Ok(p)
    }

    /// The sections "Albums", "Episodes"... as the design words them: Albums, EPs, Singles; a section with no items is
    /// absent. Order inside a section is the server's (newest first). An unknown type counts as an album.
    pub fn sections(&self) -> Vec<(&'static str, Vec<&PreviewAlbum>)> {
        let pick = |f: fn(&str) -> bool| self.albums.iter().filter(|a| f(&a.kind.to_lowercase())).collect::<Vec<_>>();
        let ep = pick(|k| k == "ep");
        let single = pick(|k| k == "single");
        let album = pick(|k| k != "ep" && k != "single");
        [("Albums", album), ("EPs", ep), ("Singles", single)].into_iter().filter(|(_, v)| !v.is_empty()).collect()
    }

    /// Mark one album (or all) requested after an add, so the page flips without another fetch.
    pub fn mark_requested(&mut self, album_mbid: Option<&str>) {
        match album_mbid {
            Some(m) => self.albums.iter_mut().filter(|a| a.mbid == m).for_each(|a| a.state = Have::Requested),
            None => {
                self.artist.state = Have::Requested;
                self.albums.iter_mut().filter(|a| a.state == Have::None).for_each(|a| a.state = Have::Requested);
            }
        }
    }
}

// ---------------------------------------------------------------- options and the add sheet

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Folder {
    #[serde(deserialize_with = "nullable")]
    pub path: String,
    #[serde(deserialize_with = "nullable")]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Profile {
    pub id: i64,
    #[serde(deserialize_with = "nullable")]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Defaults {
    #[serde(rename = "rootFolderPath")]
    pub root_folder_path: Option<String>,
    #[serde(rename = "qualityProfileId")]
    pub quality_profile_id: Option<i64>,
    #[serde(rename = "metadataProfileId")]
    pub metadata_profile_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Options {
    #[serde(rename = "rootFolders", deserialize_with = "nullable")]
    pub root_folders: Vec<Folder>,
    #[serde(rename = "qualityProfiles", deserialize_with = "nullable")]
    pub quality_profiles: Vec<Profile>,
    #[serde(rename = "metadataProfiles", deserialize_with = "nullable")]
    pub metadata_profiles: Vec<Profile>,
    pub defaults: Defaults,
}

impl Options {
    pub fn parse(body: &str) -> Result<Options, String> {
        serde_json::from_str(body).map_err(|e| e.to_string())
    }

    /// Index of the default folder / quality / metadata profile in each list (0 when unknown).
    pub fn default_indexes(&self) -> (usize, usize, usize) {
        let f = self.root_folders.iter().position(|f| Some(&f.path) == self.defaults.root_folder_path.as_ref()).unwrap_or(0);
        let q = self.quality_profiles.iter().position(|p| Some(p.id) == self.defaults.quality_profile_id).unwrap_or(0);
        let m = self.metadata_profiles.iter().position(|p| Some(p.id) == self.defaults.metadata_profile_id).unwrap_or(0);
        (f, q, m)
    }
}

/// The add sheet's four choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Monitor {
    All,
    New,
    Album,
    Pick,
}

impl Monitor {
    pub fn as_str(self) -> &'static str {
        match self {
            Monitor::All => "all",
            Monitor::New => "new",
            Monitor::Album => "album",
            Monitor::Pick => "pick",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Monitor::All => "All albums",
            Monitor::New => "Only new releases",
            Monitor::Album => "Just this album",
            Monitor::Pick => "Pick albums",
        }
    }

    /// The line under the title; "Just this album" says which album.
    pub fn subtitle(self, album_title: &str) -> String {
        match self {
            Monitor::All => "Everything they have released".into(),
            Monitor::New => "Nothing old, grab future albums".into(),
            Monitor::Album => format!("{album_title} only"),
            Monitor::Pick => "Choose from the list".into(),
        }
    }

    /// The options shown: "Just this album" only when the sheet was opened from an album.
    pub fn choices(from_album: bool) -> Vec<Monitor> {
        let mut v = vec![Monitor::All, Monitor::New];
        if from_album {
            v.push(Monitor::Album);
        }
        v.push(Monitor::Pick);
        v
    }

    pub fn default_for(from_album: bool) -> Monitor {
        if from_album { Monitor::Album } else { Monitor::All }
    }

    /// "Add and search" for everything except Only new releases, which has nothing to search for.
    pub fn button(self) -> &'static str {
        if self == Monitor::New { "Add" } else { "Add and search" }
    }
}

/// What the user chose under More options (`None` fields = the server's Lidarr defaults).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chosen {
    pub root_folder_path: Option<String>,
    pub quality_profile_id: Option<i64>,
    pub metadata_profile_id: Option<i64>,
}

impl Chosen {
    fn json(&self) -> Option<Value> {
        let mut o = serde_json::Map::new();
        if let Some(p) = &self.root_folder_path {
            o.insert("rootFolderPath".into(), json!(p));
        }
        if let Some(q) = self.quality_profile_id {
            o.insert("qualityProfileId".into(), json!(q));
        }
        if let Some(m) = self.metadata_profile_id {
            o.insert("metadataProfileId".into(), json!(m));
        }
        (!o.is_empty()).then(|| Value::Object(o))
    }
}

/// `POST /v1/requests/artist`. `picked` is sent for Pick albums (and for Just this album, as the one album).
pub fn artist_body(mbid: &str, name: &str, monitor: Monitor, picked: &[(String, String)], opts: &Chosen) -> Value {
    let mut b = json!({ "mbid": mbid, "name": name, "monitor": monitor.as_str() });
    let albums: Vec<Value> = if matches!(monitor, Monitor::Pick | Monitor::Album) {
        picked.iter().map(|(m, t)| json!({ "mbid": m, "title": t })).collect()
    } else {
        vec![]
    };
    b["albums"] = Value::Array(albums);
    if let Some(o) = opts.json() {
        b["options"] = o;
    }
    b
}

/// `POST /v1/requests/album`.
pub fn album_body(mbid: &str, title: &str, artist: &str, artist_mbid: &str, opts: &Chosen) -> Value {
    let mut b = json!({ "mbid": mbid, "title": title, "artist": artist });
    if !artist_mbid.is_empty() {
        b["artistMbid"] = json!(artist_mbid);
    }
    if let Some(o) = opts.json() {
        b["options"] = o;
    }
    b
}

/// "Pick albums" with nothing ticked has nothing to send.
pub fn can_submit(monitor: Monitor, picked: usize) -> bool {
    monitor != Monitor::Pick || picked > 0
}

/// The toast for a failed add: 503 not set up, 502 refused, anything else a plain failure. Takes the error text
/// `RadioApi` makes ("Radio station: HTTP 503").
pub fn request_error(err: &str) -> &'static str {
    if err.contains("503") {
        NOT_SET_UP
    } else if err.contains("502") {
        REFUSED
    } else {
        SEND_FAILED
    }
}

pub fn requested_toast(name: &str) -> String {
    format!("Requested: {name}")
}

// ---------------------------------------------------------------- the list

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Searching,
    Downloading,
    Importing,
    Ready,
    NotFound,
    Failed,
    Watching,
}

impl Status {
    fn from_str(s: &str) -> Status {
        match s {
            "downloading" => Status::Downloading,
            "importing" => Status::Importing,
            "ready" => Status::Ready,
            "notfound" => Status::NotFound,
            "failed" => Status::Failed,
            "watching" => Status::Watching,
            _ => Status::Searching,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Status::Searching | Status::Downloading | Status::Importing | Status::Watching)
    }

    pub fn is_problem(self) -> bool {
        matches!(self, Status::NotFound | Status::Failed)
    }

    /// The pill's look: accent while downloading (with its bar), green-ish when ready, warm for problems, plain else.
    pub fn pill_class(self) -> &'static str {
        match self {
            Status::Downloading => "rq-accent",
            Status::Ready => "rq-ready",
            Status::NotFound | Status::Failed => "rq-warm",
            _ => "rq-plain",
        }
    }
}

fn status<'de, D: Deserializer<'de>>(d: D) -> Result<Status, D::Error> {
    Ok(Status::from_str(&Option::<String>::deserialize(d)?.unwrap_or_default()))
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ReqAlbum {
    #[serde(deserialize_with = "nullable")]
    pub mbid: String,
    #[serde(deserialize_with = "nullable")]
    pub title: String,
    #[serde(deserialize_with = "status")]
    pub status: Status,
    #[serde(deserialize_with = "nullable")]
    pub progress: i64,
    #[serde(rename = "navidromeId")]
    pub navidrome_id: Option<String>,
    #[serde(rename = "readyAt")]
    pub ready_at: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ReqItem {
    #[serde(deserialize_with = "id_string")]
    pub id: String,
    /// "artist" or "album".
    #[serde(deserialize_with = "nullable")]
    pub kind: String,
    #[serde(deserialize_with = "nullable")]
    pub mbid: String,
    #[serde(deserialize_with = "nullable")]
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub artist: String,
    #[serde(rename = "artistMbid", deserialize_with = "nullable")]
    pub artist_mbid: String,
    #[serde(deserialize_with = "status")]
    pub status: Status,
    #[serde(rename = "statusText", deserialize_with = "nullable")]
    pub status_text: String,
    #[serde(deserialize_with = "nullable")]
    pub progress: i64,
    #[serde(rename = "canRetry", deserialize_with = "nullable")]
    pub can_retry: bool,
    #[serde(rename = "requestedAt", deserialize_with = "nullable")]
    pub requested_at: i64,
    #[serde(rename = "readyAt")]
    pub ready_at: Option<i64>,
    #[serde(rename = "coverUrl")]
    pub cover_url: Option<String>,
    #[serde(rename = "albumId")]
    pub album_id: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub albums: Vec<ReqAlbum>,
    #[serde(rename = "albumCount", deserialize_with = "nullable")]
    pub album_count: i64,
    #[serde(rename = "readyCount", deserialize_with = "nullable")]
    pub ready_count: i64,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct List {
    #[serde(deserialize_with = "nullable")]
    pub now: i64,
    #[serde(rename = "lidarrOk", deserialize_with = "nullable")]
    pub lidarr_ok: bool,
    #[serde(deserialize_with = "nullable")]
    pub message: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub items: Vec<ReqItem>,
}

impl List {
    pub fn parse(body: &str) -> Result<List, String> {
        let mut l: List = serde_json::from_str(body).map_err(|e| e.to_string())?;
        for i in &mut l.items {
            i.cover_url = web(i.cover_url.take());
        }
        l.message = l.message.filter(|m| !m.trim().is_empty());
        // Newest first; the sort is stable, so equal times keep the server's order.
        l.items.sort_by(|a, b| b.requested_at.cmp(&a.requested_at));
        Ok(l)
    }

    /// Any item still moving: the page then refreshes itself every 10 s.
    pub fn any_active(&self) -> bool {
        self.items.iter().any(|i| i.status.is_active())
    }

    /// The Home row's trailing count: searching, downloading, importing (a watched artist waits for a release and is not "active" work).
    pub fn active_count(&self) -> usize {
        self.items.iter().filter(|i| i.status.is_active() && i.status != Status::Watching).count()
    }

    pub fn tab(&self, t: Tab) -> Vec<&ReqItem> {
        self.items.iter().filter(|i| t.matches(i.status)).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Active,
    Ready,
    Problems,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Active, Tab::Ready, Tab::Problems];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Active => "Active",
            Tab::Ready => "Ready",
            Tab::Problems => "Problems",
        }
    }

    pub fn matches(self, s: Status) -> bool {
        match self {
            Tab::Active => s.is_active(),
            Tab::Ready => s == Status::Ready,
            Tab::Problems => s.is_problem(),
        }
    }

    /// The tab a first load opens on: Active when anything is, else Ready, else Problems (Active when empty).
    pub fn first_for(list: &List) -> Tab {
        Tab::ALL.into_iter().find(|t| !list.tab(*t).is_empty()).unwrap_or(Tab::Active)
    }
}

impl ReqItem {
    pub fn is_artist(&self) -> bool {
        self.kind == "artist"
    }

    /// 0.0..=1.0 for the thin bar under a downloading pill; `None` for any other status.
    pub fn bar(&self) -> Option<f64> {
        (self.status == Status::Downloading).then(|| self.progress.clamp(0, 100) as f64 / 100.0)
    }

    /// Row subtitle: the artist for an album, the album count for an artist.
    pub fn subtitle(&self) -> String {
        if !self.is_artist() {
            return self.artist.clone();
        }
        match (self.album_count, self.ready_count) {
            (0, _) => "Artist".into(),
            (n, r) if r > 0 => format!("{r} of {n} {} ready", if n == 1 { "album" } else { "albums" }),
            (n, _) => format!("{n} {}", if n == 1 { "album" } else { "albums" }),
        }
    }

    /// The Navidrome album a tap opens: an album's own id, an artist's first ready album.
    pub fn open_album(&self) -> Option<&str> {
        self.album_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.albums.iter().find(|a| a.status == Status::Ready).and_then(|a| a.navidrome_id.as_deref()).filter(|s| !s.is_empty()))
    }
}

// ---------------------------------------------------------------- ready alerts

/// One album that became playable since the last poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub album_id: String,
    pub title: String,
    pub artist: String,
}

impl Alert {
    pub fn notification_title(&self) -> String {
        format!("Ready: {}", self.title)
    }
    pub fn notification_body(&self) -> String {
        format!("{} is in your library.", self.artist)
    }
}

/// The albums to announce: every album whose `readyAt` is later than `last` (the server's `now` of the previous
/// successful poll). With no `last` (the first poll) nothing is announced; the caller only records `list.now`. Albums
/// without a Navidrome id cannot be opened and are skipped. Oldest first, and one album is never listed twice.
pub fn alerts(list: &List, last: Option<i64>) -> Vec<Alert> {
    let Some(last) = last else { return vec![] };
    let mut found: Vec<(i64, Alert)> = Vec::new();
    for it in &list.items {
        if it.is_artist() {
            for a in &it.albums {
                let (Some(at), Some(id)) = (a.ready_at, a.navidrome_id.as_deref().filter(|s| !s.is_empty())) else { continue };
                if a.status == Status::Ready && at > last {
                    found.push((at, Alert { album_id: id.into(), title: a.title.clone(), artist: it.name.clone() }));
                }
            }
        } else if let (Some(at), Some(id)) = (it.ready_at, it.album_id.as_deref().filter(|s| !s.is_empty())) {
            if it.status == Status::Ready && at > last {
                found.push((at, Alert { album_id: id.into(), title: it.name.clone(), artist: it.artist.clone() }));
            }
        }
    }
    found.sort_by_key(|(at, _)| *at);
    let mut out: Vec<Alert> = Vec::new();
    for (_, a) in found {
        if !out.iter().any(|o| o.album_id == a.album_id) {
            out.push(a);
        }
    }
    out
}

/// The value to store after a poll: the server's own clock, never ours (the two can differ).
pub fn next_last_alert(list: &List) -> Option<i64> {
    (list.now > 0).then_some(list.now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = r#"{"artists":[
        {"mbid":"a1","name":"Harbour Static","disambiguation":"band","type":"Group","hint":"indie rock band from Leeds · since 2014","imageUrl":"https://img.example/a.jpg","state":"none"},
        {"mbid":"a2","name":"Owned Band","hint":"","state":"library"},
        {"mbid":"a3","name":"Velvet Orchard","hint":null,"type":"Person","imageUrl":"javascript:x","state":"requested"}],
      "albums":[{"mbid":"b1","title":"Salt Lines","artist":"Harbour Static","artistMbid":"a1","type":"Album","year":2019,"coverUrl":"http://c.example/1.jpg","state":"none"},
                {"mbid":"b2","title":"Have It","artist":"X","state":"library"},
                {"mbid":"b3","title":"No Year","artist":"","state":null}],
      "lidarrOk":false,"message":"Lidarr's metadata server is down"}"#;

    #[test]
    fn search_drops_library_and_bad_links() {
        let s = Search::parse(SEARCH).unwrap();
        assert_eq!(s.artists.len(), 2);
        assert_eq!(s.albums.len(), 2);
        assert_eq!(s.artists[1].image_url, None);
        assert_eq!(s.artists[1].state, Have::Requested);
        assert!(!s.lidarr_ok);
        assert_eq!(s.message.as_deref(), Some("Lidarr's metadata server is down"));
        assert!(!s.is_empty());
    }

    #[test]
    fn row_lines() {
        let s = Search::parse(SEARCH).unwrap();
        assert_eq!(s.artists[0].line(), "Artist · indie rock band from Leeds · since 2014");
        assert_eq!(s.artists[1].line(), "Artist · Person");
        assert_eq!(s.albums[0].line(), "Album · Harbour Static · 2019");
        assert_eq!(s.albums[1].line(), "Album");
    }

    #[test]
    fn empty_search_is_absent() {
        let s = Search::parse(r#"{"artists":[],"albums":[],"lidarrOk":true,"message":null}"#).unwrap();
        assert!(s.is_empty());
        assert!(Search::parse("nope").is_err());
        assert!(Search::parse("{}").unwrap().is_empty());
    }

    #[test]
    fn preview_sections() {
        let p = Preview::parse(r#"{"mbid":"a1","name":"Harbour Static","hint":"band","overview":"Wrote songs.","message":null,
          "albums":[{"mbid":"1","title":"New One","type":"Album","year":2023,"state":"none"},
                    {"mbid":"2","title":"Tiny","type":"EP","year":2021,"state":"requested"},
                    {"mbid":"3","title":"One Off","type":"Single","year":2020,"state":"library"},
                    {"mbid":"4","title":"Old","type":"Album","year":2010,"state":"none"},
                    {"mbid":"5","title":"Odd","type":"Broadcast","year":2009,"state":"none"}]}"#).unwrap();
        assert_eq!(p.artist.name, "Harbour Static");
        let s = p.sections();
        assert_eq!(s.iter().map(|(t, v)| (*t, v.len())).collect::<Vec<_>>(), vec![("Albums", 3), ("EPs", 1), ("Singles", 1)]);
        let only_ep = Preview::parse(r#"{"mbid":"a","name":"N","albums":[{"mbid":"1","title":"T","type":"EP"}]}"#).unwrap();
        assert_eq!(only_ep.sections().len(), 1);
        assert_eq!(only_ep.sections()[0].0, "EPs");
    }

    #[test]
    fn preview_marks_requested() {
        let mut p = Preview::parse(r#"{"mbid":"a","name":"N","albums":[{"mbid":"1","title":"A","type":"Album","state":"none"},{"mbid":"2","title":"B","type":"Album","state":"library"}]}"#).unwrap();
        p.mark_requested(Some("1"));
        assert_eq!(p.albums[0].state, Have::Requested);
        let mut q = p.clone();
        q.albums[0].state = Have::None;
        q.mark_requested(None);
        assert_eq!(q.artist.state, Have::Requested);
        assert_eq!(q.albums[0].state, Have::Requested);
        assert_eq!(q.albums[1].state, Have::Library);
    }

    #[test]
    fn options_and_defaults() {
        let o = Options::parse(r#"{"rootFolders":[{"path":"/m/a","name":"A"},{"path":"/m/b","name":"B"}],
          "qualityProfiles":[{"id":1,"name":"Any"},{"id":4,"name":"Lossless"}],"metadataProfiles":[{"id":2,"name":"Std"}],
          "defaults":{"rootFolderPath":"/m/b","qualityProfileId":4,"metadataProfileId":null}}"#).unwrap();
        assert_eq!(o.default_indexes(), (1, 1, 0));
        assert_eq!(Options::parse("{}").unwrap().default_indexes(), (0, 0, 0));
    }

    #[test]
    fn monitor_choices_and_words() {
        assert_eq!(Monitor::choices(false), vec![Monitor::All, Monitor::New, Monitor::Pick]);
        assert_eq!(Monitor::choices(true), vec![Monitor::All, Monitor::New, Monitor::Album, Monitor::Pick]);
        assert_eq!(Monitor::default_for(true), Monitor::Album);
        assert_eq!(Monitor::default_for(false), Monitor::All);
        assert_eq!(Monitor::Album.subtitle("Salt Lines"), "Salt Lines only");
        assert_eq!(Monitor::New.subtitle(""), "Nothing old, grab future albums");
        assert_eq!(Monitor::New.button(), "Add");
        assert_eq!(Monitor::All.button(), "Add and search");
        assert!(!can_submit(Monitor::Pick, 0));
        assert!(can_submit(Monitor::Pick, 1) && can_submit(Monitor::All, 0));
    }

    #[test]
    fn request_bodies() {
        let none = Chosen::default();
        let b = artist_body("a1", "Harbour Static", Monitor::All, &[("x".into(), "T".into())], &none);
        assert_eq!(b, json!({"mbid":"a1","name":"Harbour Static","monitor":"all","albums":[]}));
        let b = artist_body("a1", "H", Monitor::Pick, &[("b1".into(), "Salt Lines".into()), ("b2".into(), "Two".into())], &none);
        assert_eq!(b["albums"].as_array().unwrap().len(), 2);
        assert_eq!(b["albums"][0], json!({"mbid":"b1","title":"Salt Lines"}));
        assert!(b.get("options").is_none());
        let opts = Chosen { root_folder_path: Some("/m/b".into()), quality_profile_id: Some(4), metadata_profile_id: None };
        let b = artist_body("a1", "H", Monitor::New, &[], &opts);
        assert_eq!(b["options"], json!({"rootFolderPath":"/m/b","qualityProfileId":4}));
        let b = album_body("b1", "Salt Lines", "Harbour Static", "a1", &none);
        assert_eq!(b, json!({"mbid":"b1","title":"Salt Lines","artist":"Harbour Static","artistMbid":"a1"}));
        assert!(album_body("b1", "T", "A", "", &none).get("artistMbid").is_none());
    }

    #[test]
    fn error_words() {
        assert_eq!(request_error("Radio station: HTTP 503"), NOT_SET_UP);
        assert_eq!(request_error("Radio station: HTTP 502"), REFUSED);
        assert_eq!(request_error("Radio station: HTTP 422"), SEND_FAILED);
        assert_eq!(request_error("Could not reach the radio station"), SEND_FAILED);
        assert_eq!(requested_toast("Salt Lines"), "Requested: Salt Lines");
    }

    #[test]
    fn debounce_drops_old_answers() {
        let mut l = Latest::default();
        let a = l.bump();
        let b = l.bump();
        assert!(!l.is_current(a));
        assert!(l.is_current(b));
        assert_eq!(search_query("  a "), None);
        assert_eq!(search_query("ab"), Some("ab".into()));
        assert_eq!(search_query("  Ünï "), Some("Ünï".into()));
        assert_eq!(search_query(""), None);
        assert_eq!(DEBOUNCE_MS, 400);
    }

    const LIST: &str = r#"{"now":1000,"lidarrOk":true,"message":"Lidarr is not answering","items":[
      {"id":1,"kind":"album","mbid":"m1","name":"Salt Lines","artist":"Harbour Static","status":"downloading","statusText":"Downloading 42%","progress":42,"canRetry":false,"requestedAt":100,"coverUrl":"https://c.example/1.jpg"},
      {"id":"2","kind":"album","mbid":"m2","name":"Paper Lanterns","artist":"Velvet Orchard","status":"searching","statusText":"Searching","requestedAt":300},
      {"id":"3","kind":"album","mbid":"m3","name":"Quiet Engines","artist":"The Quiet Meridian","status":"notfound","statusText":"Not found","canRetry":true,"requestedAt":200},
      {"id":"4","kind":"album","mbid":"m4","name":"Glass Meadow","artist":"Harbourmaster","status":"ready","statusText":"Ready","requestedAt":50,"readyAt":990,"albumId":"al-9"},
      {"id":"5","kind":"artist","mbid":"m5","name":"Hollow Radio","status":"ready","statusText":"2 of 3 ready","requestedAt":40,"readyAt":1000,"albumId":"al-1","albumCount":3,"readyCount":2,
       "albums":[{"mbid":"x1","title":"One","status":"ready","navidromeId":"al-1","readyAt":900},{"mbid":"x2","title":"Two","status":"ready","navidromeId":"al-2","readyAt":1000},{"mbid":"x3","title":"Three","status":"searching"}]},
      {"id":"6","kind":"artist","mbid":"m6","name":"Slow Birds","status":"watching","statusText":"Watching","requestedAt":10}]}"#;

    #[test]
    fn list_orders_newest_first_and_filters() {
        let l = List::parse(LIST).unwrap();
        assert_eq!(l.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["2", "3", "1", "4", "5", "6"]);
        assert_eq!(l.message.as_deref(), Some("Lidarr is not answering"));
        assert_eq!(l.tab(Tab::Active).iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["2", "1", "6"]);
        assert_eq!(l.tab(Tab::Ready).len(), 2);
        assert_eq!(l.tab(Tab::Problems).len(), 1);
        assert!(l.any_active());
        assert_eq!(l.active_count(), 2);
        assert_eq!(Tab::first_for(&l), Tab::Active);
        let only_ready = List::parse(r#"{"items":[{"id":"1","status":"ready"}]}"#).unwrap();
        assert_eq!(Tab::first_for(&only_ready), Tab::Ready);
        assert_eq!(Tab::first_for(&List::default()), Tab::Active);
        assert!(!only_ready.any_active());
    }

    #[test]
    fn pills_and_bars() {
        let l = List::parse(LIST).unwrap();
        let by = |id: &str| l.items.iter().find(|i| i.id == id).unwrap();
        assert_eq!(by("1").status.pill_class(), "rq-accent");
        assert_eq!(by("1").bar(), Some(0.42));
        assert_eq!(by("4").status.pill_class(), "rq-ready");
        assert_eq!(by("4").bar(), None);
        assert_eq!(by("3").status.pill_class(), "rq-warm");
        assert!(by("3").can_retry);
        assert_eq!(by("2").status.pill_class(), "rq-plain");
        assert_eq!(Status::Failed.pill_class(), "rq-warm");
        assert_eq!(Status::from_str("something new"), Status::Searching);
        let weird = List::parse(r#"{"items":[{"id":"1","status":"downloading","progress":250}]}"#).unwrap();
        assert_eq!(weird.items[0].bar(), Some(1.0));
    }

    #[test]
    fn row_subtitle_and_open_target() {
        let l = List::parse(LIST).unwrap();
        let by = |id: &str| l.items.iter().find(|i| i.id == id).unwrap();
        assert_eq!(by("1").subtitle(), "Harbour Static");
        assert_eq!(by("5").subtitle(), "2 of 3 albums ready");
        assert_eq!(by("6").subtitle(), "Artist");
        assert_eq!(by("4").open_album(), Some("al-9"));
        assert_eq!(by("1").open_album(), None);
        // An artist with no top-level id opens its first ready album.
        let mut a = by("5").clone();
        a.album_id = None;
        assert_eq!(a.open_album(), Some("al-1"));
    }

    #[test]
    fn alerts_by_ready_at() {
        let l = List::parse(LIST).unwrap();
        // First poll: only records.
        assert!(alerts(&l, None).is_empty());
        assert_eq!(next_last_alert(&l), Some(1000));
        let a = alerts(&l, Some(950));
        assert_eq!(a.iter().map(|x| x.album_id.as_str()).collect::<Vec<_>>(), vec!["al-9", "al-2"]);
        assert_eq!(a[0].notification_title(), "Ready: Glass Meadow");
        assert_eq!(a[0].notification_body(), "Harbourmaster is in your library.");
        assert_eq!(a[1].artist, "Hollow Radio");
        // `readyAt` equal to the stored time was announced already.
        assert!(alerts(&l, Some(1000)).is_empty());
        assert_eq!(alerts(&l, Some(0)).len(), 3);
    }

    #[test]
    fn alerts_skip_unplayable_and_duplicates() {
        let l = List::parse(r#"{"now":5,"items":[
          {"id":"1","kind":"album","name":"A","artist":"X","status":"ready","readyAt":4},
          {"id":"2","kind":"album","name":"B","artist":"X","status":"ready","readyAt":4,"albumId":"al-1"},
          {"id":"3","kind":"artist","name":"X","status":"ready","readyAt":4,"albums":[{"title":"B","status":"ready","navidromeId":"al-1","readyAt":4}]}]}"#).unwrap();
        let a = alerts(&l, Some(1));
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].album_id, "al-1");
        assert_eq!(next_last_alert(&List::default()), None);
    }
}
