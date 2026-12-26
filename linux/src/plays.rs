//! The durable outbox of plays. One stored row per listen carries two independent deliveries (docs/stats-design.md 2.4):
//!
//! * the **scrobble** (Subsonic `scrobble` with `time=`, ms since the epoch), due once the song passes 50 % or ends, so
//!   "Jump back in" and the mixes see offline listening and the history lands on the right day;
//! * the **stats event** (`POST /stereo-stats/v1/plays`), written when the song starts, updated about every 15 s and at
//!   the end, so a killed app still leaves a play (`end_reason: app_closed` on the next launch).
//!
//! Each delivery has its own done flag; a row is deleted only when both are done. Retried on start, after each song, every
//! 5 minutes and when the network comes back. A scrobble is dropped only on a definitive "no" (HTTP 4xx other than
//! 401/408/429, or an API error other than a login problem); a stats batch keeps everything on transport failure, 5xx,
//! 401, 404 (server not there) and so on, and drops a whole batch only on 400/413/422. Capped at 2000 rows (the oldest go
//! first). Mirrors Android's `PendingPlays`.

use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::api::{Client, Error, Result};
use crate::config;
use crate::stats_api::{BatchReply, PlayEvent};

pub const CAP: usize = 2000;
/// The service takes at most this many events per request.
pub const BATCH: usize = 200;
/// A listen shorter than this is not an event at all.
pub const MIN_EVENT_MS: u64 = 2000;

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Play {
    /// The song id.
    pub id: String,
    /// The scrobble's time: when it was played, ms since the epoch.
    pub time: i64,
    /// Which signed-in account it belongs to (`Client::account_key`); never sent to another account's server.
    pub account: String,
    /// The scrobble is owed (the song passed 50 % or ended). Rows from before 0.11 were all owed.
    #[serde(default = "yes")]
    pub scrobble_due: bool,
    #[serde(default)]
    pub scrobble_done: bool,
    /// The stats event for this listen, if any (none for rows from before 0.11 and for listens under 2 s).
    #[serde(default)]
    pub ev: Option<PlayEvent>,
    /// True when there is no event to send or it has been delivered.
    #[serde(default = "yes")]
    pub stats_done: bool,
    /// The listen is still running in this process (its event is not sent until it ends).
    #[serde(default)]
    pub live: bool,
}

impl Play {
    /// A scrobble-only play (what 0.10 stored).
    pub fn scrobble_only(id: &str, time: i64, account: &str) -> Play {
        Play { id: id.into(), time, account: account.into(), scrobble_due: true, scrobble_done: false, ev: None, stats_done: true, live: false }
    }

    /// A listen that just started: the event is live, nothing is owed yet.
    pub fn listening(ev: PlayEvent, account: &str, time: i64) -> Play {
        Play { id: ev.track_id.clone(), time, account: account.into(), scrobble_due: false, scrobble_done: false, ev: Some(ev), stats_done: false, live: true }
    }

    fn key(&self) -> String {
        match &self.ev {
            Some(e) => e.id.clone(),
            None => format!("{}@{}", self.id, self.time),
        }
    }

    fn scrobble_pending(&self) -> bool {
        self.scrobble_due && !self.scrobble_done
    }

    fn stats_pending(&self) -> bool {
        self.ev.is_some() && !self.stats_done && !self.live
    }

    /// Both deliveries are settled and the listen has ended.
    fn complete(&self) -> bool {
        !self.live && (!self.scrobble_due || self.scrobble_done) && (self.ev.is_none() || self.stats_done)
    }
}

#[derive(Debug, Default)]
pub struct Pending {
    path: PathBuf,
    items: Vec<Play>,
    /// Rows being sent right now (so a timer flush and an after-song flush never send one twice). Not persisted.
    busy: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Transient (network, 5xx, login problem): keep it and try later.
    Retry,
    /// The server answered "no" for good: drop it.
    Drop,
}

/// Scrobble deliveries.
pub fn classify(e: &Error) -> Verdict {
    match e {
        Error::Http(m) => match m.strip_prefix("HTTP ").and_then(|c| c.trim().parse::<u16>().ok()) {
            Some(401 | 408 | 429) => Verdict::Retry,
            Some(c) if (400..500).contains(&c) => Verdict::Drop,
            _ => Verdict::Retry,
        },
        // 40 wrong credentials, 41 token problem: fixing the login makes it work again.
        Error::Api { code: 40 | 41 | 42 | 43 | 44, .. } => Verdict::Retry,
        Error::Api { .. } => Verdict::Drop,
        Error::Parse(_) | Error::SpotifyIncluded => Verdict::Retry,
    }
}

/// Stats batches: keep on everything but a body the service cannot ever take (400, 413, 422). 404 means the service
/// is not there (yet) and 401 is a login problem: both keep.
pub fn classify_stats(e: &Error) -> Verdict {
    match e {
        Error::Http(m) => match m.strip_prefix("HTTP ").and_then(|c| c.trim().parse::<u16>().ok()) {
            Some(400 | 413 | 422) => Verdict::Drop,
            _ => Verdict::Retry,
        },
        _ => Verdict::Retry,
    }
}

impl Pending {
    pub fn load(path: &Path) -> Pending {
        let items = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Vec<Play>>(&b).ok()).unwrap_or_default();
        Pending { path: path.to_path_buf(), items, busy: HashSet::new() }
    }

    /// Start-up: a listen still marked live belonged to a process that died. Close it as `app_closed` with the last
    /// `ms_played` written; one under 2 s is no event.
    pub fn recover_live(&mut self) {
        let mut changed = false;
        for p in self.items.iter_mut().filter(|p| p.live) {
            p.live = false;
            if let Some(ev) = p.ev.as_mut() {
                if ev.end_reason.is_none() {
                    ev.end_reason = Some("app_closed".into());
                }
                if ev.ms_played < MIN_EVENT_MS {
                    p.ev = None;
                    p.stats_done = true;
                }
            }
            changed = true;
        }
        if changed {
            self.gc();
            self.save();
        }
    }

    fn save(&self) {
        if self.items.is_empty() {
            let _ = std::fs::remove_file(&self.path);
        } else if let Ok(json) = serde_json::to_vec(&self.items) {
            config::write_atomic(&self.path, &json);
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    fn gc(&mut self) {
        self.items.retain(|p| !p.complete());
    }

    /// Adds a play (unless that listen or (account, id, time) is already queued), dropping the oldest beyond [`CAP`].
    pub fn push(&mut self, p: Play) {
        let key = p.key();
        if self.items.iter().any(|q| q.key() == key && q.account == p.account) {
            return;
        }
        self.items.push(p);
        if self.items.len() > CAP {
            let extra = self.items.len() - CAP;
            self.items.drain(..extra);
        }
        self.save();
    }

    fn find(&mut self, ev_id: &str) -> Option<&mut Play> {
        self.items.iter_mut().find(|p| p.ev.as_ref().is_some_and(|e| e.id == ev_id))
    }

    /// The listen's running total, written about every 15 s.
    pub fn update_live(&mut self, ev_id: &str, ms_played: u64) {
        if let Some(p) = self.find(ev_id) {
            if let Some(e) = p.ev.as_mut() {
                e.ms_played = ms_played;
            }
            self.save();
        }
    }

    /// The listen ended. Under 2 s it is no event; otherwise it becomes sendable.
    pub fn end_listen(&mut self, ev_id: &str, ms_played: u64, reason: &str) {
        if let Some(p) = self.find(ev_id) {
            p.live = false;
            if ms_played < MIN_EVENT_MS {
                p.ev = None;
                p.stats_done = true;
            } else if let Some(e) = p.ev.as_mut() {
                e.ms_played = ms_played;
                e.end_reason = Some(reason.to_string());
            }
        }
        self.gc();
        self.save();
    }

    /// The scrobble is owed now, at `time`. Without a row for the listen (it was capped away, or there is no event) a
    /// scrobble-only row is added.
    pub fn scrobble_due(&mut self, ev_id: Option<&str>, song: &str, time: i64, account: &str) {
        if let Some(p) = ev_id.and_then(|id| self.find(id)) {
            p.scrobble_due = true;
            p.time = time;
            self.save();
        } else {
            self.push(Play::scrobble_only(song, time, account));
        }
    }

    fn claim_scrobble(&mut self, account: &str) -> Option<Play> {
        let p = self.items.iter().find(|p| p.account == account && p.scrobble_pending() && !self.busy.contains(&p.key()))?.clone();
        self.busy.insert(p.key());
        Some(p)
    }

    fn settle_scrobble(&mut self, key: &str) {
        self.busy.remove(key);
        if let Some(p) = self.items.iter_mut().find(|p| p.key() == key) {
            p.scrobble_done = true;
        }
        self.gc();
        self.save();
    }

    fn claim_stats(&mut self, account: &str) -> Vec<PlayEvent> {
        let evs: Vec<PlayEvent> = self
            .items
            .iter()
            .filter(|p| p.account == account && p.stats_pending() && !self.busy.contains(&p.key()))
            .filter_map(|p| p.ev.clone())
            .take(BATCH)
            .collect();
        for e in &evs {
            self.busy.insert(e.id.clone());
        }
        evs
    }

    fn settle_stats(&mut self, sent: &[PlayEvent], done: &HashSet<String>) {
        for e in sent {
            self.busy.remove(&e.id);
            if done.contains(&e.id) {
                if let Some(p) = self.find(&e.id) {
                    p.stats_done = true;
                }
            }
        }
        self.gc();
        self.save();
    }

    fn release(&mut self, key: &str) {
        self.busy.remove(key);
    }
}

/// Sends the owed scrobbles of `account` oldest first through `send`; stops at the first transient failure.
/// Returns how many were sent or dropped.
pub async fn flush_scrobbles_with<F, Fut>(pending: &Mutex<Pending>, account: &str, send: F) -> usize
where
    F: Fn(Play) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let mut done = 0;
    loop {
        let Some(p) = pending.lock().unwrap().claim_scrobble(account) else { break };
        match send(p.clone()).await {
            Ok(()) => {}
            Err(e) if classify(&e) == Verdict::Drop => {}
            Err(_) => {
                pending.lock().unwrap().release(&p.key());
                break;
            }
        }
        pending.lock().unwrap().settle_scrobble(&p.key());
        done += 1;
    }
    done
}

/// Sends the finished, unsent events of `account` in batches of up to 200 through `send`. Everything the reply names
/// (accepted, duplicate, dropped, rejected) is done; a failed request keeps the batch. Returns how many were settled.
pub async fn flush_stats_with<F, Fut>(pending: &Mutex<Pending>, account: &str, send: F) -> usize
where
    F: Fn(Vec<PlayEvent>) -> Fut,
    Fut: Future<Output = Result<BatchReply>>,
{
    let mut total = 0;
    loop {
        let batch = pending.lock().unwrap().claim_stats(account);
        if batch.is_empty() {
            break;
        }
        match send(batch.clone()).await {
            Ok(reply) => {
                let done: HashSet<String> = reply.done_ids().into_iter().collect();
                let n = batch.iter().filter(|e| done.contains(&e.id)).count();
                pending.lock().unwrap().settle_stats(&batch, &done);
                total += n;
                if n == 0 {
                    break; // an answer that names none of them: do not spin
                }
            }
            Err(e) if classify_stats(&e) == Verdict::Drop => {
                let all: HashSet<String> = batch.iter().map(|e| e.id.clone()).collect();
                pending.lock().unwrap().settle_stats(&batch, &all);
                total += batch.len();
            }
            Err(_) => {
                let all = HashSet::new();
                pending.lock().unwrap().settle_stats(&batch, &all);
                break;
            }
        }
    }
    total
}

fn store() -> &'static Mutex<Pending> {
    static S: OnceLock<Mutex<Pending>> = OnceLock::new();
    S.get_or_init(|| {
        let mut p = Pending::load(&config::plays_path());
        p.recover_live();
        Mutex::new(p)
    })
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ---------------------------------------------------------------- the player's side

/// A song started: its event is stored (live) at once.
pub fn listen_begin(account: &str, ev: PlayEvent) {
    let t = now_ms();
    store().lock().unwrap().push(Play::listening(ev, account, t));
}

pub fn listen_update(ev_id: &str, ms_played: u64) {
    store().lock().unwrap().update_live(ev_id, ms_played);
}

pub fn listen_end(ev_id: &str, ms_played: u64, reason: &str) {
    store().lock().unwrap().end_listen(ev_id, ms_played, reason);
}

/// The listen reached its scrobble point: the scrobble is owed now (the play time is "now", as it always was) and goes
/// out at once if it can.
pub async fn scrobble_due(c: &Client, ev_id: Option<&str>, song: &str) {
    let time = now_ms();
    store().lock().unwrap().scrobble_due(ev_id, song, time, &c.account_key());
    flush(c).await;
}

/// Sends what is owed for this account (start-up, after each song, every 5 minutes, when the network returns).
/// Returns how many deliveries were settled.
pub async fn flush(c: &Client) -> usize {
    let account = c.account_key();
    let a = flush_scrobbles_with(store(), &account, |p| {
        let c = c.clone();
        async move { c.scrobble_at(&p.id, p.time).await }
    })
    .await;
    let b = flush_stats_with(store(), &account, |batch| {
        let c = c.clone();
        async move { c.stats_post_plays(&batch).await }
    })
    .await;
    a + b
}

/// Rows of this account still waiting for the stats service (finished or running), for the "not synced yet" overlay.
pub fn unsynced_events(account: &str) -> Vec<PlayEvent> {
    store().lock().unwrap().items.iter().filter(|p| p.account == account && p.ev.is_some() && !p.stats_done).filter_map(|p| p.ev.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stereo-plays-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("plays.json")
    }

    fn play(id: &str, time: i64) -> Play {
        Play::scrobble_only(id, time, "acct")
    }

    fn event(id: &str, ms: u64) -> PlayEvent {
        PlayEvent {
            id: id.into(),
            track_id: format!("song-{id}"),
            started_at: "2026-12-07T21:46:12Z".into(),
            tz_offset_min: -300,
            ms_played: ms,
            duration_ms: Some(200_000),
            end_reason: None,
            client: "Stereo Desktop".into(),
            app_version: "0.11.0".into(),
            ..Default::default()
        }
    }

    /// A finished listen of `ms` with the scrobble owed iff `scrobble`.
    fn finished(p: &mut Pending, id: &str, ms: u64, scrobble: bool) {
        p.push(Play::listening(event(id, 0), "acct", 1000));
        p.end_listen(id, ms, "finished");
        if scrobble {
            p.scrobble_due(Some(id), &format!("song-{id}"), 5000, "acct");
        }
    }

    fn ok(accepted: &[&str]) -> Result<BatchReply> {
        Ok(BatchReply { accepted: accepted.iter().map(|s| s.to_string()).collect(), ..Default::default() })
    }

    #[test]
    fn classifies_errors() {
        assert_eq!(classify(&Error::Http("connection refused".into())), Verdict::Retry);
        assert_eq!(classify(&Error::Http("HTTP 503".into())), Verdict::Retry);
        assert_eq!(classify(&Error::Http("HTTP 404".into())), Verdict::Drop);
        assert_eq!(classify(&Error::Http("HTTP 401".into())), Verdict::Retry);
        assert_eq!(classify(&Error::Http("HTTP 429".into())), Verdict::Retry);
        assert_eq!(classify(&Error::Api { code: 70, message: "not found".into() }), Verdict::Drop);
        assert_eq!(classify(&Error::Api { code: 40, message: "bad login".into() }), Verdict::Retry);
        // stats: a missing service (404) and the login problems keep
        for keep in ["HTTP 404", "HTTP 401", "HTTP 408", "HTTP 429", "HTTP 500", "HTTP 503", "Could not connect to the server"] {
            assert_eq!(classify_stats(&Error::Http(keep.into())), Verdict::Retry, "{keep}");
        }
        assert_eq!(classify_stats(&Error::Http("HTTP 422".into())), Verdict::Drop);
    }

    #[test]
    fn dedups_caps_and_persists() {
        let path = tmp("cap");
        let mut p = Pending::load(&path);
        p.push(play("a", 1));
        p.push(play("a", 1));
        p.push(play("a", 2));
        assert_eq!(p.len(), 2);
        for i in 0..(CAP as i64 + 10) {
            p.push(play("b", 100 + i));
        }
        assert_eq!(p.len(), CAP);
        let again = Pending::load(&path);
        assert_eq!(again.len(), CAP);
        // the oldest went first
        assert!(!again.items.iter().any(|x| x.id == "a"));
    }

    #[test]
    fn old_rows_from_0_10_still_load_as_owed_scrobbles() {
        let path = tmp("old");
        std::fs::write(&path, br#"[{"id":"so-1","time":1700000000123,"account":"acct"}]"#).unwrap();
        let p = Pending::load(&path);
        assert_eq!(p.len(), 1);
        let row = &p.items[0];
        assert!(row.scrobble_pending() && !row.stats_pending() && !row.live && row.ev.is_none());
    }

    #[tokio::test]
    async fn the_original_play_time_survives_disk_and_a_failed_retry() {
        let path = tmp("time");
        let c = Client::new("http://127.0.0.1:1", "demo", "demo");
        let acct = c.account_key();
        let mut p = Pending::load(&path);
        p.push(Play::scrobble_only("so-1-1", 1_700_000_000_123, &acct));
        p.push(Play::scrobble_only("so-1-2", 1_700_000_999_456, &acct));
        drop(p);

        // A new run: reloaded from disk.
        let pending = Mutex::new(Pending::load(&path));
        let calls = Arc::new(AtomicUsize::new(0));
        let urls = Arc::new(Mutex::new(Vec::<String>::new()));
        let send = |c: Client, calls: Arc<AtomicUsize>, urls: Arc<Mutex<Vec<String>>>, fail_first: bool| {
            move |p: Play| {
                let (c, calls, urls) = (c.clone(), calls.clone(), urls.clone());
                async move {
                    urls.lock().unwrap().push(c.scrobble_url(&p.id, p.time).to_string());
                    if fail_first && calls.fetch_add(1, Ordering::SeqCst) == 0 {
                        Err(Error::Http("connection refused".into()))
                    } else {
                        Ok(())
                    }
                }
            }
        };
        // Offline: the first attempt fails, nothing is lost.
        assert_eq!(flush_scrobbles_with(&pending, &acct, send(c.clone(), calls.clone(), urls.clone(), true)).await, 0);
        assert_eq!(pending.lock().unwrap().len(), 2);
        // Back online: both go out, oldest first, with their own timestamps.
        assert_eq!(flush_scrobbles_with(&pending, &acct, send(c.clone(), calls.clone(), urls.clone(), false)).await, 2);
        assert_eq!(pending.lock().unwrap().len(), 0);
        assert!(!path.exists(), "an empty queue leaves no file");
        let urls = urls.lock().unwrap();
        assert_eq!(urls.len(), 3);
        assert!(urls[0].contains("time=1700000000123") && urls[0].contains("id=so-1-1") && urls[0].contains("submission=true"));
        assert!(urls[1].contains("time=1700000000123"), "the retry carries the original time: {}", urls[1]);
        assert!(urls[2].contains("time=1700000999456") && urls[2].contains("id=so-1-2"));
    }

    #[tokio::test]
    async fn other_accounts_stay_queued_and_4xx_is_dropped() {
        let path = tmp("acct");
        let pending = Mutex::new(Pending::load(&path));
        pending.lock().unwrap().push(Play::scrobble_only("x", 5, "other"));
        pending.lock().unwrap().push(play("gone", 6));
        let n = flush_scrobbles_with(&pending, "acct", |_| async { Err(Error::Http("HTTP 404".into())) }).await;
        assert_eq!(n, 1);
        assert_eq!(pending.lock().unwrap().len(), 1);
        assert_eq!(pending.lock().unwrap().claim_scrobble("other").unwrap().id, "x");
    }

    #[tokio::test]
    async fn stats_offline_keeps_then_online_sends_once_and_accepted_removes() {
        let path = tmp("stats-retry");
        let pending = Mutex::new(Pending::load(&path));
        finished(&mut pending.lock().unwrap(), "e1", 187_000, false);
        finished(&mut pending.lock().unwrap(), "e2", 20_000, false);
        let sent = Arc::new(Mutex::new(Vec::<usize>::new()));
        // offline: transport failure keeps both, on disk too
        let s = sent.clone();
        let n = flush_stats_with(&pending, "acct", move |b| {
            s.lock().unwrap().push(b.len());
            async { Err(Error::Http("Could not connect to the server".into())) }
        })
        .await;
        assert_eq!(n, 0);
        assert_eq!(Pending::load(&path).len(), 2);
        // 5xx, 401 and 404 keep as well
        for code in ["HTTP 503", "HTTP 401", "HTTP 404"] {
            let n = flush_stats_with(&pending, "acct", move |_| async move { Err(Error::Http(code.into())) }).await;
            assert_eq!(n, 0);
        }
        assert_eq!(pending.lock().unwrap().len(), 2);
        // back online: one batch of two, accepted, gone
        let s = sent.clone();
        let n = flush_stats_with(&pending, "acct", move |b| {
            s.lock().unwrap().push(b.len());
            let ids: Vec<String> = b.iter().map(|e| e.id.clone()).collect();
            async move { Ok(BatchReply { accepted: ids, ..Default::default() }) }
        })
        .await;
        assert_eq!(n, 2);
        assert_eq!(pending.lock().unwrap().len(), 0);
        assert_eq!(*sent.lock().unwrap(), vec![2, 2], "sent once online");
        // nothing left to send
        assert_eq!(flush_stats_with(&pending, "acct", |_| async { ok(&[]) }).await, 0);
    }

    #[tokio::test]
    async fn duplicate_dropped_and_rejected_are_all_done() {
        let pending = Mutex::new(Pending::load(&tmp("stats-done")));
        for id in ["a", "b", "c", "d", "e"] {
            finished(&mut pending.lock().unwrap(), id, 40_000, false);
        }
        let reply: Result<BatchReply> = Ok(serde_json::from_str(r#"{"accepted":["a"],"duplicate":["b"],"dropped":["c"],"rejected":[{"id":"d","reason":"unknown track and no snapshot"}]}"#).unwrap());
        let reply = Mutex::new(Some(reply));
        let n = flush_stats_with(&pending, "acct", |_| {
            let r = reply.lock().unwrap().take().unwrap_or_else(|| ok(&[]));
            async move { r }
        })
        .await;
        assert_eq!(n, 4);
        // "e" was not named by the reply: it stays for the next try
        assert_eq!(pending.lock().unwrap().len(), 1);
        assert_eq!(pending.lock().unwrap().items[0].ev.as_ref().unwrap().id, "e");
    }

    #[tokio::test]
    async fn the_two_deliveries_are_independent() {
        let path = tmp("flags");
        let pending = Mutex::new(Pending::load(&path));
        // one listen past 50 %: both owed
        finished(&mut pending.lock().unwrap(), "x", 150_000, true);
        // one skipped at 20 %: stats only, no scrobble
        finished(&mut pending.lock().unwrap(), "y", 40_000, false);
        assert_eq!(pending.lock().unwrap().len(), 2);

        // stats go out, the scrobble is still failing: x stays (scrobble pending), y is gone
        let n = flush_stats_with(&pending, "acct", |b| {
            let ids: Vec<String> = b.iter().map(|e| e.id.clone()).collect();
            async move { Ok(BatchReply { accepted: ids, ..Default::default() }) }
        })
        .await;
        assert_eq!(n, 2);
        let m = flush_scrobbles_with(&pending, "acct", |_| async { Err(Error::Http("HTTP 503".into())) }).await;
        assert_eq!(m, 0);
        {
            let p = pending.lock().unwrap();
            assert_eq!(p.len(), 1);
            assert_eq!(p.items[0].ev.as_ref().unwrap().id, "x");
            assert!(p.items[0].stats_done && !p.items[0].scrobble_done);
        }
        // the scrobble finally succeeds, with the time it was owed at: the row goes
        let seen = Arc::new(Mutex::new(Vec::<(String, i64)>::new()));
        let s = seen.clone();
        let m = flush_scrobbles_with(&pending, "acct", move |p| {
            s.lock().unwrap().push((p.id.clone(), p.time));
            async { Ok(()) }
        })
        .await;
        assert_eq!(m, 1);
        assert_eq!(*seen.lock().unwrap(), vec![("song-x".to_string(), 5000)]);
        assert_eq!(pending.lock().unwrap().len(), 0);
        assert!(!path.exists());

        // the other way round: the scrobble is delivered, the stats service is down: the row stays
        finished(&mut pending.lock().unwrap(), "z", 150_000, true);
        assert_eq!(flush_scrobbles_with(&pending, "acct", |_| async { Ok(()) }).await, 1);
        assert_eq!(flush_stats_with(&pending, "acct", |_| async { Err(Error::Http("HTTP 404".into())) }).await, 0);
        let p = pending.lock().unwrap();
        assert_eq!(p.len(), 1);
        assert!(p.items[0].scrobble_done && !p.items[0].stats_done);
    }

    #[tokio::test]
    async fn a_running_listen_is_not_sent_and_a_killed_app_leaves_app_closed() {
        let path = tmp("live");
        let pending = Mutex::new(Pending::load(&path));
        pending.lock().unwrap().push(Play::listening(event("r", 0), "acct", 1));
        pending.lock().unwrap().update_live("r", 61_000);
        // still running: nothing to send
        assert_eq!(flush_stats_with(&pending, "acct", |_| async { ok(&["r"]) }).await, 0);
        drop(pending);
        // the next launch
        let mut again = Pending::load(&path);
        assert!(again.items[0].live);
        again.recover_live();
        let ev = again.items[0].ev.as_ref().unwrap();
        assert_eq!(ev.end_reason.as_deref(), Some("app_closed"));
        assert_eq!(ev.ms_played, 61_000);
        let again = Mutex::new(again);
        assert_eq!(flush_stats_with(&again, "acct", |_| async { ok(&["r"]) }).await, 1);
        assert_eq!(again.lock().unwrap().len(), 0);
    }

    #[test]
    fn a_listen_under_two_seconds_is_no_event() {
        let mut p = Pending::load(&tmp("short"));
        p.push(Play::listening(event("s", 0), "acct", 1));
        p.end_listen("s", 1999, "skipped");
        assert_eq!(p.len(), 0);
        p.push(Play::listening(event("t", 0), "acct", 1));
        p.end_listen("t", 2000, "skipped");
        assert_eq!(p.len(), 1);
        assert!(p.items[0].stats_pending());
    }

    #[tokio::test]
    async fn batches_are_at_most_200() {
        let pending = Mutex::new(Pending::load(&tmp("batch")));
        for i in 0..450 {
            finished(&mut pending.lock().unwrap(), &format!("e{i}"), 31_000, false);
        }
        let sizes = Arc::new(Mutex::new(Vec::<usize>::new()));
        let s = sizes.clone();
        let n = flush_stats_with(&pending, "acct", move |b| {
            s.lock().unwrap().push(b.len());
            let ids: Vec<String> = b.iter().map(|e| e.id.clone()).collect();
            async move { Ok(BatchReply { accepted: ids, ..Default::default() }) }
        })
        .await;
        assert_eq!(n, 450);
        assert_eq!(*sizes.lock().unwrap(), vec![200, 200, 50]);
    }
}
