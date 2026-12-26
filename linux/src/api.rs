//! OpenSubsonic client (JSON, token auth).
//!
//! Every request URL, including the `stream` and `getCoverArt` URLs handed to
//! GStreamer / the image loader, carries a fresh salt + token:
//! `u`, `t = md5(password + salt)`, `s`, `v = 1.16.1`, `c = Stereo Desktop`, `f = json`.

use std::fmt;
use std::sync::Arc;

use md5::{Digest, Md5};
use serde::Deserialize;
use url::Url;

pub const API_VERSION: &str = "1.16.1";
/// Sent as `c`; Navidrome reports it back as `changedBy` on the play queue, so each app has its own name.
pub const CLIENT_ID: &str = "Stereo Desktop";

#[derive(Debug, Clone)]
pub enum Error {
    /// Transport failure (DNS, connect, TLS, timeout) or a non-2xx status.
    Http(String),
    /// The server answered with `status != "ok"`.
    Api { code: i64, message: String },
    /// The body was not what the API promises.
    Parse(String),
    /// Stats were asked for without the Spotify history, and the service (an older one) put it in anyway.
    SpotifyIncluded,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Http(m) => write!(f, "{m}"),
            Error::Api { code: 40, .. } => write!(f, "Wrong username or password"),
            Error::Api { code, message } => write!(f, "Server error {code}: {message}"),
            Error::Parse(m) => write!(f, "Unexpected reply: {m}"),
            Error::SpotifyIncluded => write!(f, "The stats service can't leave out the Spotify history"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

// ---------------------------------------------------------------- models

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Artist {
    pub id: String,
    pub name: String,
    pub album_count: Option<u32>,
    pub cover_art: Option<String>,
    pub music_brainz_id: Option<String>,
    /// Timestamp string when the artist is a favourite.
    pub starred: Option<String>,
    /// Only filled by `getArtist`.
    pub album: Vec<Album>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Song {
    pub id: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub artist_id: Option<String>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub track: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration: Option<u32>,
    pub cover_art: Option<String>,
    pub suffix: Option<String>,
    /// Bit rate in kbit/s as the server reports it.
    pub bit_rate: Option<u32>,
    /// Sampling rate in Hz.
    pub sampling_rate: Option<u32>,
    pub play_count: Option<u32>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    /// Timestamp string when the song is a favourite, absent otherwise.
    pub starred: Option<String>,
    /// When the signed-in user last played it (ISO 8601; Navidrome sends a zero time for "never").
    pub played: Option<String>,
    /// OpenSubsonic `replayGain` (Navidrome sends it for tagged songs).
    pub replay_gain: Option<crate::replaygain::ReplayGain>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct ItemGenre {
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Album {
    pub id: String,
    /// Navidrome sends `name`; some servers send `title`.
    #[serde(alias = "title")]
    pub name: String,
    pub artist: Option<String>,
    pub artist_id: Option<String>,
    pub cover_art: Option<String>,
    pub song_count: Option<u32>,
    pub duration: Option<u32>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    /// OpenSubsonic `genres`: every genre tag of the album (the Genre map reads these).
    pub genres: Vec<ItemGenre>,
    /// Timestamp string when the album is a favourite.
    pub starred: Option<String>,
    pub song: Vec<Song>,
}

impl Album {
    /// What the Genre map reads of an album: its artist id and genre tags (a single-genre server falls back to `genre`).
    pub fn genre_in(&self) -> crate::genre_map::AlbumIn {
        let mut g: Vec<String> = self.genres.iter().map(|g| g.name.clone()).filter(|g| !g.trim().is_empty()).collect();
        if g.is_empty() {
            g.extend(self.genre.clone().filter(|g| !g.trim().is_empty()));
        }
        crate::genre_map::AlbumIn { artist: self.artist_id.clone().unwrap_or_default(), genres: g }
    }

    /// Navidrome list responses can omit `coverArt`; `getCoverArt` accepts the album id itself.
    pub fn art_id(&self) -> &str {
        self.cover_art.as_deref().filter(|s| !s.is_empty()).unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Genre {
    pub value: String,
    pub song_count: u32,
    pub album_count: u32,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct SearchResult {
    pub artist: Vec<Artist>,
    pub album: Vec<Album>,
    pub song: Vec<Song>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub comment: Option<String>,
    pub owner: Option<String>,
    pub song_count: Option<u32>,
    pub duration: Option<u32>,
    pub cover_art: Option<String>,
    pub entry: Vec<Song>,
}

/// The server-side play queue (savePlayQueue / getPlayQueue): what another device was playing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayQueue {
    pub entries: Vec<Song>,
    pub current: Option<String>,
    pub position_ms: u64,
    /// When the server last saved it and which client did (the `c` name, e.g. "Stereo Android").
    pub changed: Option<String>,
    pub changed_by: Option<String>,
}

/// `playQueue` from getPlayQueue; `None` for a missing or empty queue. `current` may arrive as a string or a number.
pub fn parse_play_queue(v: &serde_json::Value) -> Option<PlayQueue> {
    let entries: Vec<Song> = v.get("entry")?.as_array()?.iter().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect();
    if entries.is_empty() {
        return None;
    }
    let text = |k: &str| match v.get(k) {
        Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    };
    Some(PlayQueue {
        entries,
        current: text("current"),
        position_ms: v.get("position").and_then(|p| p.as_f64()).map(|p| p.max(0.0) as u64).unwrap_or(0),
        changed: text("changed"),
        changed_by: text("changedBy"),
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ArtistIndex {
    artist: Vec<Artist>,
}

// ---------------------------------------------------------------- client

pub fn md5_hex(input: &str) -> String {
    let digest = Md5::digest(input.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Token-auth query parameters for one request.
pub fn token_params(user: &str, password: &str, salt: &str) -> [(String, String); 3] {
    [
        ("u".into(), user.into()),
        ("t".into(), md5_hex(&format!("{password}{salt}"))),
        ("s".into(), salt.into()),
    ]
}

pub fn random_salt() -> String {
    use rand::distr::Alphanumeric;
    use rand::Rng;
    rand::rng().sample_iter(&Alphanumeric).take(12).map(char::from).collect()
}

struct Inner {
    server: String,
    user: String,
    password: String,
    http: reqwest::Client,
}

/// Cheap to clone (shared state behind an `Arc`).
#[derive(Clone)]
pub struct Client(Arc<Inner>);

impl Client {
    pub fn new(server: &str, user: &str, password: &str) -> Client {
        let http = reqwest::Client::builder()
            .user_agent(concat!("stereo-linux/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("http client");
        Client(Arc::new(Inner {
            server: normalize_server(server),
            user: user.trim().to_string(),
            password: password.to_string(),
            http,
        }))
    }

    pub fn server(&self) -> &str {
        &self.0.server
    }

    pub fn user(&self) -> &str {
        &self.0.user
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.0.http
    }

    /// Fresh `u`/`t`/`s` for one request (also used for the radio backend).
    pub fn auth_params(&self) -> [(String, String); 3] {
        token_params(&self.0.user, &self.0.password, &random_salt())
    }

    pub fn auth_params_with_salt(&self, salt: &str) -> [(String, String); 3] {
        token_params(&self.0.user, &self.0.password, salt)
    }

    /// `account key`: queue and station state are only restored for the account that made them.
    pub fn account_key(&self) -> String {
        format!("{}|{}", self.0.server, self.0.user)
    }

    /// Full authenticated URL for `/rest/<method>` with extra query params.
    pub fn url(&self, method: &str, params: &[(&str, String)]) -> Url {
        self.url_with_salt(method, params, &random_salt())
    }

    pub fn url_with_salt(&self, method: &str, params: &[(&str, String)], salt: &str) -> Url {
        let mut url = Url::parse(&self.0.server).expect("server url validated at login");
        url.path_segments_mut()
            .expect("http(s) url")
            .pop_if_empty()
            .push("rest")
            .push(method);
        {
            let mut q = url.query_pairs_mut();
            for (k, v) in token_params(&self.0.user, &self.0.password, salt) {
                q.append_pair(&k, &v);
            }
            q.append_pair("v", API_VERSION);
            q.append_pair("c", CLIENT_ID);
            q.append_pair("f", "json");
            for (k, v) in params {
                q.append_pair(k, v);
            }
        }
        url
    }

    /// Stream URL for direct playback (no request is made).
    pub fn stream_url(&self, id: &str) -> String {
        self.url("stream", &[("id", id.to_string())]).to_string()
    }

    /// Stream URL for the chosen quality. `transcode` comes from [`crate::quality::will_transcode`]; `offset_secs`
    /// starts a transcoded stream part-way in (Navidrome's `timeOffset`), which is how seeking works there.
    pub fn stream_url_q(&self, id: &str, transcode: bool, q: crate::quality::StreamQuality, offset_secs: u32) -> String {
        crate::quality::apply(&self.stream_url(id), transcode, q, offset_secs)
    }

    pub fn cover_art_url(&self, id: &str, size: Option<u32>) -> Url {
        let mut p = vec![("id", id.to_string())];
        if let Some(s) = size {
            p.push(("size", s.to_string()));
        }
        self.url("getCoverArt", &p)
    }

    async fn call(&self, method: &str, params: &[(&str, String)]) -> Result<serde_json::Value> {
        let url = self.url(method, params);
        let resp = self.0.http.get(url).send().await.map_err(|e| Error::Http(describe(e)))?;
        if !resp.status().is_success() {
            return Err(Error::Http(format!("HTTP {}", resp.status().as_u16())));
        }
        let body = resp.text().await.map_err(|e| Error::Http(describe(e)))?;
        parse_envelope(&body)
    }

    pub async fn ping(&self) -> Result<()> {
        self.call("ping", &[]).await.map(|_| ())
    }

    /// Names of the OpenSubsonic extensions the server advertises (`getOpenSubsonicExtensions`).
    pub async fn open_subsonic_extensions(&self) -> Result<Vec<String>> {
        let v = self.call("getOpenSubsonicExtensions", &[]).await?;
        Ok(v["openSubsonicExtensions"].as_array().map(|a| a.iter().filter_map(|e| e["name"].as_str().map(String::from)).collect()).unwrap_or_default())
    }

    /// `getLyricsBySongId`: the `structuredLyrics` array (empty when the song has none).
    pub async fn lyrics_by_song_id(&self, id: &str) -> Result<Vec<serde_json::Value>> {
        let v = self.call("getLyricsBySongId", &[("id", id.into())]).await?;
        Ok(v["lyricsList"]["structuredLyrics"].as_array().cloned().unwrap_or_default())
    }

    /// Legacy `getLyrics`: the plain text, if any.
    pub async fn lyrics_legacy(&self, artist: &str, title: &str) -> Result<Option<String>> {
        let v = self.call("getLyrics", &[("artist", artist.into()), ("title", title.into())]).await?;
        Ok(v["lyrics"]["value"].as_str().map(str::to_string).filter(|s| !s.trim().is_empty()))
    }

    pub async fn get_artists(&self) -> Result<Vec<Artist>> {
        let v = self.call("getArtists", &[]).await?;
        let mut out = Vec::new();
        for idx in as_list::<ArtistIndex>(&v["artists"]["index"])? {
            out.extend(idx.artist);
        }
        Ok(out)
    }

    pub async fn get_artist(&self, id: &str) -> Result<Artist> {
        let v = self.call("getArtist", &[("id", id.into())]).await?;
        parse(&v["artist"])
    }

    pub async fn get_album(&self, id: &str) -> Result<Album> {
        let v = self.call("getAlbum", &[("id", id.into())]).await?;
        parse(&v["album"])
    }

    /// `kind`: newest, recent, frequent, starred, random, alphabeticalByName, byGenre (needs `genre`) …
    pub async fn get_album_list(&self, kind: &str, size: u32, offset: u32, genre: Option<&str>) -> Result<Vec<Album>> {
        let mut p = vec![("type", kind.to_string()), ("size", size.to_string())];
        if offset > 0 {
            p.push(("offset", offset.to_string()));
        }
        if let Some(g) = genre {
            p.push(("genre", g.to_string()));
        }
        let v = self.call("getAlbumList2", &p).await?;
        as_list(&v["albumList2"]["album"])
    }

    /// Every album of the library (pages of 500). The Genre map and the cleaned genre pages read their ids, artists and tags.
    pub async fn get_all_albums(&self) -> Result<Vec<Album>> {
        const PAGE: u32 = 500;
        let mut out = Vec::new();
        for page in 0..60u32 {
            let albums = self.get_album_list("alphabeticalByName", PAGE, page * PAGE, None).await?;
            let n = albums.len() as u32;
            out.extend(albums);
            if n < PAGE {
                break;
            }
        }
        Ok(out)
    }

    /// Albums released in `year` (`type=byYear`).
    pub async fn get_albums_by_year(&self, size: u32, year: u32) -> Result<Vec<Album>> {
        let p = vec![("type", "byYear".to_string()), ("size", size.to_string()), ("fromYear", year.to_string()), ("toYear", year.to_string())];
        let v = self.call("getAlbumList2", &p).await?;
        as_list(&v["albumList2"]["album"])
    }

    pub async fn get_genres(&self) -> Result<Vec<Genre>> {
        let v = self.call("getGenres", &[]).await?;
        as_list(&v["genres"]["genre"])
    }

    pub async fn get_random_songs(&self, size: u32, genre: Option<&str>) -> Result<Vec<Song>> {
        let mut p = vec![("size", size.to_string())];
        if let Some(g) = genre {
            p.push(("genre", g.to_string()));
        }
        let v = self.call("getRandomSongs", &p).await?;
        as_list(&v["randomSongs"]["song"])
    }

    pub async fn get_starred(&self) -> Result<SearchResult> {
        let v = self.call("getStarred2", &[]).await?;
        Ok(parse(&v["starred2"]).unwrap_or_default())
    }

    /// A page of songs for the Songs tab: Navidrome answers an empty `search3` query with the whole
    /// library, ordered by title.
    pub async fn get_songs(&self, count: u32, offset: u32) -> Result<Vec<Song>> {
        let v = self
            .call(
                "search3",
                &[
                    ("query", "".into()),
                    ("artistCount", "0".into()),
                    ("albumCount", "0".into()),
                    ("songCount", count.to_string()),
                    ("songOffset", offset.to_string()),
                ],
            )
            .await?;
        Ok(parse::<SearchResult>(&v["searchResult3"]).unwrap_or_default().song)
    }

    pub async fn search(&self, query: &str) -> Result<SearchResult> {
        let v = self
            .call(
                "search3",
                &[
                    ("query", query.into()),
                    ("artistCount", "6".into()),
                    ("albumCount", "12".into()),
                    ("songCount", "30".into()),
                ],
            )
            .await?;
        Ok(parse(&v["searchResult3"]).unwrap_or_default())
    }

    pub async fn get_playlists(&self) -> Result<Vec<Playlist>> {
        let v = self.call("getPlaylists", &[]).await?;
        as_list(&v["playlists"]["playlist"])
    }

    pub async fn get_playlist(&self, id: &str) -> Result<Playlist> {
        let v = self.call("getPlaylist", &[("id", id.into())]).await?;
        parse(&v["playlist"])
    }

    pub async fn create_playlist(&self, name: &str, song_ids: &[String]) -> Result<Option<Playlist>> {
        let mut p = vec![("name", name.to_string())];
        p.extend(song_ids.iter().map(|id| ("songId", id.clone())));
        let v = self.call("createPlaylist", &p).await?;
        Ok(parse(&v["playlist"]).ok())
    }

    pub async fn add_to_playlist(&self, id: &str, song_ids: &[String]) -> Result<()> {
        let mut p = vec![("playlistId", id.to_string())];
        p.extend(song_ids.iter().map(|s| ("songIdToAdd", s.clone())));
        self.call("updatePlaylist", &p).await.map(|_| ())
    }

    #[allow(dead_code)] // client surface; covered by the live test
    pub async fn remove_from_playlist(&self, id: &str, index: usize) -> Result<()> {
        self.call("updatePlaylist", &[("playlistId", id.into()), ("songIndexToRemove", index.to_string())])
            .await
            .map(|_| ())
    }

    pub async fn delete_playlist(&self, id: &str) -> Result<()> {
        self.call("deletePlaylist", &[("id", id.into())]).await.map(|_| ())
    }

    pub async fn star(&self, id: &str, on: bool) -> Result<()> {
        self.call(if on { "star" } else { "unstar" }, &[("id", id.into())]).await.map(|_| ())
    }

    pub async fn star_album(&self, id: &str, on: bool) -> Result<()> {
        self.call(if on { "star" } else { "unstar" }, &[("albumId", id.into())]).await.map(|_| ())
    }

    pub async fn star_artist(&self, id: &str, on: bool) -> Result<()> {
        self.call(if on { "star" } else { "unstar" }, &[("artistId", id.into())]).await.map(|_| ())
    }

    /// Saves the play queue so another device can pick it up. A form POST, because a long queue overflows a GET URL;
    /// at most [`crate::sync::MAX_IDS`] ids, centred on the current song.
    pub async fn save_play_queue(&self, ids: &[String], current: Option<&str>, position_ms: u64) -> Result<()> {
        let ids = crate::sync::window_around(ids, current, crate::sync::MAX_IDS);
        let body = {
            let mut form = url::form_urlencoded::Serializer::new(String::new());
            for id in &ids {
                form.append_pair("id", id);
            }
            if let Some(c) = current.filter(|c| ids.iter().any(|i| i == c)) {
                form.append_pair("current", c);
            }
            form.append_pair("position", &position_ms.to_string());
            form.finish()
        };
        let resp = self
            .0
            .http
            .post(self.url("savePlayQueue", &[]))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|e| Error::Http(describe(e)))?;
        if !resp.status().is_success() {
            return Err(Error::Http(format!("HTTP {}", resp.status().as_u16())));
        }
        let body = resp.text().await.map_err(|e| Error::Http(describe(e)))?;
        parse_envelope(&body).map(|_| ())
    }

    /// The saved play queue, or `None` when the server has none.
    pub async fn get_play_queue(&self) -> Result<Option<PlayQueue>> {
        Ok(parse_play_queue(&self.call("getPlayQueue", &[]).await?["playQueue"]))
    }

    /// The URL of a play report: `submission=true` with the time it was played (ms since the epoch).
    pub fn scrobble_url(&self, id: &str, time_ms: i64) -> Url {
        self.url("scrobble", &[("id", id.into()), ("submission", "true".into()), ("time", time_ms.to_string())])
    }

    /// Reports a finished play at the time it happened (so a retried, offline play lands on the right day).
    pub async fn scrobble_at(&self, id: &str, time_ms: i64) -> Result<()> {
        let resp = self.0.http.get(self.scrobble_url(id, time_ms)).send().await.map_err(|e| Error::Http(describe(e)))?;
        if !resp.status().is_success() {
            return Err(Error::Http(format!("HTTP {}", resp.status().as_u16())));
        }
        let body = resp.text().await.map_err(|e| Error::Http(describe(e)))?;
        parse_envelope(&body).map(|_| ())
    }

    /// `submission = true`: the track counts as played. `false`: "now playing" only.
    pub async fn scrobble(&self, id: &str, submission: bool) -> Result<()> {
        self.call("scrobble", &[("id", id.into()), ("submission", submission.to_string())])
            .await
            .map(|_| ())
    }
}

// ---------------------------------------------------------------- helpers

/// Accept `http://host:4533`, `host:4533` (assume http) and trailing slashes.
pub fn normalize_server(input: &str) -> String {
    let s = input.trim().trim_end_matches('/');
    if s.starts_with("http://") || s.starts_with("https://") {
        s.to_string()
    } else {
        format!("http://{s}")
    }
}

pub(crate) fn describe(e: reqwest::Error) -> String {
    if e.is_connect() {
        "Could not connect to the server".into()
    } else if e.is_timeout() {
        "The server took too long to answer".into()
    } else {
        // Strip the URL: it carries the auth token.
        e.without_url().to_string()
    }
}

/// Unwrap `subsonic-response`, turning `status != ok` into [`Error::Api`].
pub fn parse_envelope(body: &str) -> Result<serde_json::Value> {
    let root: serde_json::Value = serde_json::from_str(body).map_err(|e| Error::Parse(e.to_string()))?;
    let resp = root
        .get("subsonic-response")
        .ok_or_else(|| Error::Parse("missing subsonic-response (is this a Subsonic server?)".into()))?;
    if resp["status"].as_str() != Some("ok") {
        let code = resp["error"]["code"].as_i64().unwrap_or(-1);
        let message = resp["error"]["message"].as_str().unwrap_or("unknown error").to_string();
        return Err(Error::Api { code, message });
    }
    Ok(resp.clone())
}

fn parse<T: for<'de> Deserialize<'de>>(v: &serde_json::Value) -> Result<T> {
    serde_json::from_value(v.clone()).map_err(|e| Error::Parse(e.to_string()))
}

/// A missing key means "empty list", as Navidrome omits empty arrays.
fn as_list<T: for<'de> Deserialize<'de>>(v: &serde_json::Value) -> Result<Vec<T>> {
    if v.is_null() {
        return Ok(Vec::new());
    }
    parse(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::collections::HashMap;

    fn client() -> Client {
        Client::new("https://music.example/", "alice", "sesame")
    }

    /// Live check against a throwaway Navidrome: `STEREO_LIVE_SERVER/USER/PASSWORD`, run with `--ignored`.
    #[test]
    #[ignore]
    fn live_server_roundtrip() {
        let (Ok(server), Ok(user), Ok(pw)) = (
            std::env::var("STEREO_LIVE_SERVER"),
            std::env::var("STEREO_LIVE_USER"),
            std::env::var("STEREO_LIVE_PASSWORD"),
        ) else {
            return;
        };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let c = Client::new(&server, &user, &pw);
            c.ping().await.expect("ping");
            let artists = c.get_artists().await.expect("artists");
            assert!(!artists.is_empty());
            let found = c.search("Pure").await.expect("search");
            assert!(!found.album.is_empty(), "search finds the album");
            let al = c.get_album(&found.album[0].id).await.expect("album");
            let ids: Vec<String> = al.song.iter().map(|s| s.id.clone()).collect();
            assert!(ids.len() >= 2);
            // playlist create + add + read + remove + delete
            let pl = c.create_playlist("stereo-linux-test", &ids[..1]).await.expect("create").expect("playlist back");
            c.add_to_playlist(&pl.id, &ids[1..2]).await.expect("add");
            let got = c.get_playlist(&pl.id).await.expect("get");
            assert_eq!(got.entry.len(), 2);
            assert!(c.get_playlists().await.unwrap().iter().any(|p| p.id == pl.id));
            c.remove_from_playlist(&pl.id, 0).await.expect("remove");
            assert_eq!(c.get_playlist(&pl.id).await.unwrap().entry.len(), 1);
            c.delete_playlist(&pl.id).await.expect("delete");
            // star / unstar
            c.star(&ids[0], true).await.expect("star");
            assert!(c.get_starred().await.unwrap().song.iter().any(|s| s.id == ids[0]));
            c.star(&ids[0], false).await.expect("unstar");
            assert!(!c.get_starred().await.unwrap().song.iter().any(|s| s.id == ids[0]));
            // streaming URL carries auth and serves audio
            let url = c.stream_url(&ids[0]);
            let r = reqwest::get(&url).await.expect("stream");
            assert!(r.status().is_success());
            assert!(r.bytes().await.unwrap().len() > 1000);
        });
    }

    #[test]
    fn md5_known_vector() {
        // From the Subsonic API docs: password "sesame", salt "c19b2d".
        assert_eq!(md5_hex("sesamec19b2d"), "26719a1196d2a940705a59634eb18eab");
    }

    #[test]
    fn url_carries_token_auth() {
        let url = client().url_with_salt("ping", &[], "c19b2d");
        assert_eq!(url.path(), "/rest/ping");
        let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["u"], "alice");
        assert_eq!(q["s"], "c19b2d");
        assert_eq!(q["t"], "26719a1196d2a940705a59634eb18eab");
        assert_eq!(q["v"], API_VERSION);
        assert_eq!(q["c"], "Stereo Desktop");
        assert_eq!(q["f"], "json");
        assert!(!url.as_str().contains("sesame"), "password must never appear in a URL");
    }

    #[test]
    fn stream_and_cover_urls_are_authenticated() {
        let c = client();
        for url in [c.stream_url("song-1"), c.cover_art_url("al-1", Some(300)).to_string()] {
            let url = Url::parse(&url).unwrap();
            let keys: Vec<String> = url.query_pairs().map(|(k, _)| k.into_owned()).collect();
            for k in ["u", "t", "s", "v", "c"] {
                assert!(keys.contains(&k.to_string()), "{url} lacks {k}");
            }
        }
        let url = Url::parse(&c.stream_url("a b&c")).unwrap();
        let id = url.query_pairs().find(|(k, _)| k == "id").unwrap().1.into_owned();
        assert_eq!(id, "a b&c");
        let cover = c.cover_art_url("al-1", Some(300));
        assert!(cover.path().ends_with("/rest/getCoverArt"));
        assert!(cover.query_pairs().any(|(k, v)| k == "size" && v == "300"));
    }

    #[test]
    fn salt_changes_every_time() {
        let c = client();
        assert_ne!(c.auth_params()[2].1, c.auth_params()[2].1);
        assert_eq!(random_salt().len(), 12);
    }

    #[test]
    fn server_normalisation() {
        assert_eq!(normalize_server("music.lan:4533/"), "http://music.lan:4533");
        assert_eq!(normalize_server(" https://m.example/sub/ "), "https://m.example/sub");
        let c = Client::new("https://m.example/sub/", "u", "p");
        assert_eq!(c.url_with_salt("ping", &[], "x").path(), "/sub/rest/ping");
    }

    #[test]
    fn envelope_ok_and_error() {
        let ok = r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#;
        assert!(parse_envelope(ok).is_ok());
        let bad = r#"{"subsonic-response":{"status":"failed","error":{"code":40,"message":"Wrong username or password"}}}"#;
        match parse_envelope(bad) {
            Err(Error::Api { code: 40, message }) => assert!(message.contains("Wrong")),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse_envelope("<html>"), Err(Error::Parse(_))));
        assert!(matches!(parse_envelope("{}"), Err(Error::Parse(_))));
    }

    const ARTISTS: &str = r#"{"subsonic-response":{"status":"ok","artists":{"ignoredArticles":"The","index":[
        {"name":"A","artist":[{"id":"ar1","name":"Aphex","albumCount":3,"coverArt":"ar-ar1"}]},
        {"name":"B","artist":[{"id":"ar2","name":"Bonobo"},{"id":"ar3","name":"Boards","albumCount":1}]}]}}}"#;

    #[test]
    fn parses_artist_index() {
        let v = parse_envelope(ARTISTS).unwrap();
        let mut out = Vec::new();
        for idx in as_list::<ArtistIndex>(&v["artists"]["index"]).unwrap() {
            out.extend(idx.artist);
        }
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].album_count, Some(3));
        assert_eq!(out[1].album_count, None);
    }

    #[test]
    fn parses_album_with_songs_and_missing_cover() {
        let body = r#"{"subsonic-response":{"status":"ok","album":{"id":"al1","name":"Selected","artist":"Aphex",
          "artistId":"ar1","songCount":2,"duration":300,"year":1994,"song":[
          {"id":"s1","title":"One","track":1,"duration":150,"suffix":"flac","starred":"2024-01-01T00:00:00Z","unknownField":1},
          {"id":"s2","title":"Two","track":2,"duration":150,"coverArt":"mf-s2"}]}}}"#;
        let v = parse_envelope(body).unwrap();
        let album: Album = parse(&v["album"]).unwrap();
        assert_eq!(album.song.len(), 2);
        assert_eq!(album.art_id(), "al1"); // falls back to the album id
        assert!(album.song[0].starred.is_some());
        assert_eq!(album.song[1].cover_art.as_deref(), Some("mf-s2"));
    }

    #[test]
    fn empty_lists_are_empty() {
        let v = parse_envelope(r#"{"subsonic-response":{"status":"ok","albumList2":{}}}"#).unwrap();
        let l: Vec<Album> = as_list(&v["albumList2"]["album"]).unwrap();
        assert!(l.is_empty());
    }

    #[test]
    fn parses_playlist_and_search() {
        let v = parse_envelope(
            r#"{"subsonic-response":{"status":"ok","playlist":{"id":"p1","name":"Mix","songCount":1,
            "entry":[{"id":"s1","title":"One"}]},"searchResult3":{"artist":[{"id":"a","name":"X"}],"song":[{"id":"s9"}]}}}"#,
        )
        .unwrap();
        let p: Playlist = parse(&v["playlist"]).unwrap();
        assert_eq!(p.entry[0].id, "s1");
        let r: SearchResult = parse(&v["searchResult3"]).unwrap();
        assert_eq!((r.artist.len(), r.album.len(), r.song.len()), (1, 0, 1));
    }

    #[test]
    fn parses_play_queue() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"entry":[{"id":"s1","title":"One"},{"id":"s2","title":"Two","suffix":"flac","bitRate":871}],
                "current":"s2","position":134000,"username":"u","changed":"2026-12-07T10:00:00.1Z","changedBy":"Stereo Android"}"#,
        )
        .unwrap();
        let q = parse_play_queue(&v).unwrap();
        assert_eq!(q.entries.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s1", "s2"]);
        assert_eq!(q.entries[1].bit_rate, Some(871));
        assert_eq!(q.current.as_deref(), Some("s2"));
        assert_eq!(q.position_ms, 134_000);
        assert_eq!(q.changed_by.as_deref(), Some("Stereo Android"));
        // numeric current, no position
        let v: serde_json::Value = serde_json::from_str(r#"{"entry":[{"id":"7"}],"current":7}"#).unwrap();
        let q = parse_play_queue(&v).unwrap();
        assert_eq!((q.current.as_deref(), q.position_ms, q.changed_by), (Some("7"), 0, None));
        // empty / missing
        assert_eq!(parse_play_queue(&serde_json::json!({})), None);
        assert_eq!(parse_play_queue(&serde_json::json!({"entry": []})), None);
        assert_eq!(parse_play_queue(&serde_json::Value::Null), None);
    }

    #[test]
    fn quality_stream_urls_stay_authenticated() {
        use crate::quality::StreamQuality;
        let c = client();
        let u = Url::parse(&c.stream_url_q("so-1", true, StreamQuality::Normal, 90)).unwrap();
        let m: HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!((m["format"].as_str(), m["maxBitRate"].as_str(), m["timeOffset"].as_str()), ("opus", "128", "90"));
        for k in ["u", "t", "s", "v", "c", "id"] {
            assert!(m.contains_key(k), "lacks {k}");
        }
        assert_eq!(m["c"], "Stereo Desktop");
    }
}
