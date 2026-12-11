//! Cross-device resume rules (shared decisions with the Android app): which part of a long queue goes to the
//! server, and when another device's queue is worth offering. Pure, unit-tested.

use crate::api::PlayQueue;

/// The client name sent as `c`; the server reports it back as `changedBy` on the play queue.
pub const CLIENT_NAME: &str = crate::api::CLIENT_ID;
/// Most ids sent in one savePlayQueue.
pub const MAX_IDS: usize = 500;

/// At most `max` ids, with the current song kept inside the window (a fifth of it before, the rest after).
pub fn window_around(ids: &[String], current: Option<&str>, max: usize) -> Vec<String> {
    if ids.len() <= max {
        return ids.to_vec();
    }
    let at = current.and_then(|c| ids.iter().position(|i| i == c)).unwrap_or(0);
    let start = at.saturating_sub(max / 5).min(ids.len() - max);
    ids[start..start + max].to_vec()
}

/// What was last pushed, to skip a save when nothing changed: a hash of the whole id list (so reorders and
/// removals count, not just the length), the current song, and the position in 5 s steps (the same as the
/// "already where this device is" tolerance). Shared decision with Android.
pub fn signature(ids: &[String], current: &str, pos_ms: u64) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    ids.hash(&mut h);
    format!("{:x}|{}|{}", h.finish(), current, pos_ms / 5_000)
}

/// Offer it when a different client saved it last (the server's history is linear: had this device saved after
/// that client, `changedBy` would be this one), the user has not already answered for this very state, and it is
/// not just where this device already is.
pub fn should_offer(q: &PlayQueue, own_client: &str, already_handled: bool, local_id: Option<&str>, local_pos_ms: u64) -> bool {
    if q.entries.is_empty() || already_handled || q.changed_by.as_deref() == Some(own_client) {
        return false;
    }
    if local_id.is_some() && local_id == q.current.as_deref() && local_pos_ms.abs_diff(q.position_ms) < 5_000 {
        return false;
    }
    true
}

/// Identifies one server-side queue state, so a dismissed or resumed one is not offered again.
pub fn handled_key(q: &PlayQueue) -> String {
    format!(
        "{}|{}|{}|{}",
        q.changed.as_deref().unwrap_or(""),
        q.changed_by.as_deref().unwrap_or(""),
        q.current.as_deref().unwrap_or(""),
        q.position_ms
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Song;
    use pretty_assertions::assert_eq;

    fn pq(by: Option<&str>) -> PlayQueue {
        PlayQueue {
            entries: vec![Song { id: "s1".into(), ..Default::default() }, Song { id: "s2".into(), ..Default::default() }],
            current: Some("s2".into()),
            position_ms: 134_000,
            changed: Some("2026-12-07T10:00:00Z".into()),
            changed_by: by.map(str::to_string),
        }
    }

    #[test]
    fn long_queues_are_cut_around_the_current_song() {
        let ids: Vec<String> = (0..2000).map(|i| format!("s{i}")).collect();
        let w = window_around(&ids, Some("s1500"), 500);
        assert_eq!(w.len(), 500);
        assert_eq!(w, ids[1400..1900].to_vec());
        assert_eq!(window_around(&ids, Some("s3"), 500), ids[..500].to_vec());
        assert_eq!(window_around(&ids, Some("s1999"), 500), ids[1500..].to_vec());
        assert_eq!(window_around(&ids[..2], Some("s1"), 500), ids[..2].to_vec());
    }

    #[test]
    fn another_clients_queue_is_offered_ours_is_not() {
        assert!(should_offer(&pq(Some("Stereo Android")), CLIENT_NAME, false, None, 0));
        assert!(!should_offer(&pq(Some(CLIENT_NAME)), CLIENT_NAME, false, None, 0));
        assert!(!should_offer(&pq(Some("Stereo Android")), CLIENT_NAME, true, None, 0));
        assert!(!should_offer(&PlayQueue { entries: vec![], ..pq(Some("x")) }, CLIENT_NAME, false, None, 0));
    }

    #[test]
    fn already_at_that_spot_is_not_offered() {
        assert!(!should_offer(&pq(Some("Stereo Android")), CLIENT_NAME, false, Some("s2"), 133_000));
        assert!(should_offer(&pq(Some("Stereo Android")), CLIENT_NAME, false, Some("s2"), 10_000));
    }

    #[test]
    fn signature_sees_reorders_and_coarse_position() {
        let a: Vec<String> = ["s1", "s2", "s3"].iter().map(|s| s.to_string()).collect();
        let b: Vec<String> = ["s1", "s3", "s2"].iter().map(|s| s.to_string()).collect();
        assert!(signature(&a, "s1", 0) != signature(&b, "s1", 0));
        assert_eq!(signature(&a, "s1", 1_000), signature(&a, "s1", 4_999));
        assert!(signature(&a, "s1", 1_000) != signature(&a, "s1", 5_000));
        assert!(signature(&a, "s1", 0) != signature(&a, "s2", 0));
    }

    #[test]
    fn handled_key_changes_with_the_state() {
        let a = pq(Some("Stereo Android"));
        let mut b = a.clone();
        b.position_ms += 1;
        assert!(handled_key(&a) != handled_key(&b));
    }
}
