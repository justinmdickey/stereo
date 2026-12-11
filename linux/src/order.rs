//! Pure ordering rules for "play / queue a whole artist" and the bulk Favourite toggle. No GTK, so they are unit-tested.

use crate::api::{Album, Song};
use crate::player::Track;

/// An artist's albums in play order: oldest year first, undated albums last, ties by name (case-insensitive).
/// The same order as Android's `SongIds.playOrder`.
pub fn artist_album_order(albums: &[Album]) -> Vec<&Album> {
    let mut v: Vec<&Album> = albums.iter().collect();
    v.sort_by_cached_key(|a| (a.year.filter(|y| *y > 0).unwrap_or(u32::MAX), a.name.to_lowercase()));
    v
}

/// An album's songs in disc, then track order. Songs without a disc number count as disc 1, without a track number
/// as last; the sort is stable, so the server's order breaks any remaining tie.
pub fn album_song_order(songs: &[Song]) -> Vec<&Song> {
    let mut v: Vec<&Song> = songs.iter().collect();
    v.sort_by_key(|s| (s.disc_number.filter(|d| *d > 0).unwrap_or(1), s.track.filter(|t| *t > 0).unwrap_or(u32::MAX)));
    v
}

/// The playable tracks of one fully fetched album, in disc/track order, filling in what the song rows leave out.
pub fn album_tracks(album: &Album) -> Vec<Track> {
    album_song_order(&album.song)
        .into_iter()
        .map(|s| {
            let mut t = Track::from_song(s);
            t.album_id = t.album_id.or_else(|| Some(album.id.clone()));
            t.album = t.album.or_else(|| Some(album.name.clone()));
            if t.artist.is_empty() {
                t.artist = album.artist.clone().unwrap_or_default();
            }
            t
        })
        .collect()
}

/// Every track of an artist: albums (fully fetched, in any order) by year, oldest first, then disc/track order.
pub fn artist_tracks(albums: &[Album]) -> Vec<Track> {
    artist_album_order(albums).into_iter().flat_map(album_tracks).collect()
}

/// What a Favourite action does to a mixed selection: favourite everything, unless it all is one already.
pub fn should_star(current: &[bool]) -> bool {
    current.iter().any(|on| !on)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(id: &str, name: &str, year: Option<u32>, songs: Vec<Song>) -> Album {
        Album { id: id.into(), name: name.into(), year, song: songs, ..Default::default() }
    }

    fn song(id: &str, disc: Option<u32>, track: Option<u32>) -> Song {
        Song { id: id.into(), disc_number: disc, track, ..Default::default() }
    }

    #[test]
    fn albums_go_oldest_first_undated_last_ties_by_name() {
        let albums = vec![
            album("c", "Zeta", Some(2001), vec![]),
            album("u", "Undated", None, vec![]),
            album("a", "Alpha", Some(1999), vec![]),
            album("b", "beta", Some(2001), vec![]),
            album("z", "Zero year", Some(0), vec![]),
        ];
        let ids: Vec<&str> = artist_album_order(&albums).iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c", "u", "z"]);
    }

    #[test]
    fn songs_go_by_disc_then_track() {
        let songs = vec![song("d2t1", Some(2), Some(1)), song("d1t2", Some(1), Some(2)), song("d1t1", Some(1), Some(1)), song("nodisc3", None, Some(3)), song("notrack", Some(1), None)];
        let ids: Vec<&str> = album_song_order(&songs).iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["d1t1", "d1t2", "nodisc3", "notrack", "d2t1"]);
    }

    #[test]
    fn whole_artist_is_albums_by_year_then_tracks_in_order() {
        let albums = vec![
            album("new", "New", Some(2020), vec![song("n2", Some(1), Some(2)), song("n1", Some(1), Some(1))]),
            album("old", "Old", Some(1990), vec![song("o2", Some(2), Some(1)), song("o1", Some(1), Some(9))]),
        ];
        let ids: Vec<String> = artist_tracks(&albums).into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["o1", "o2", "n1", "n2"]);
    }

    #[test]
    fn album_tracks_inherit_album_and_artist() {
        let mut a = album("al", "Album", Some(2000), vec![song("s", None, Some(1))]);
        a.artist = Some("Band".into());
        let t = &album_tracks(&a)[0];
        assert_eq!((t.album_id.as_deref(), t.album.as_deref(), t.artist.as_str()), (Some("al"), Some("Album"), "Band"));
    }

    #[test]
    fn favourite_stars_all_unless_all_are_starred() {
        assert!(should_star(&[true, false]));
        assert!(should_star(&[false]));
        assert!(!should_star(&[true, true]));
        assert!(!should_star(&[]));
    }
}
