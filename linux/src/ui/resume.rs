//! Cross-device resume: ask the server what another device was playing and offer to pick it up.
//! Never autoplays and never replaces a queue that is playing without a tap.

use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;

use super::App;
use crate::api::PlayQueue;
use crate::player::Track;
use crate::{rt, sync};

/// After this long away, regaining focus asks the server again.
const RECHECK_AFTER: Duration = Duration::from_secs(5 * 60);

/// Once after sign-in: with nothing local the other device's queue is loaded paused straight away,
/// otherwise it is offered in a toast.
pub fn check_on_start(app: &Rc<App>, restored: bool) {
    check(app, !restored && app.player.queue_len() == 0);
}

/// Window focus handling: push the spot when focus is lost, ask again when it returns after a while.
pub fn watch_focus(app: &Rc<App>) {
    let left = Rc::new(std::cell::Cell::new(None::<Instant>));
    let app = app.clone();
    app.window.clone().connect_is_active_notify(move |w| {
        if w.is_active() {
            if app.client.borrow().is_some() && left.get().is_some_and(|t| t.elapsed() >= RECHECK_AFTER) {
                check(&app, false);
            }
            left.set(None);
        } else {
            left.set(Some(Instant::now()));
            app.player.flush_server();
        }
    });
}

fn check(app: &Rc<App>, load_directly: bool) {
    let Some(client) = app.client.borrow().clone() else { return };
    let app = app.clone();
    glib::spawn_future_local(async move {
        let Ok(Some(q)) = rt::net(async move { client.get_play_queue().await }).await else { return };
        // Signed out meanwhile?
        if app.client.borrow().is_none() {
            return;
        }
        let key = sync::handled_key(&q);
        let handled = app.config.borrow().handled_queue.as_deref() == Some(key.as_str());
        let local = app.player.current();
        let local_pos = app.player.position_ms();
        if !sync::should_offer(&q, sync::CLIENT_NAME, handled, local.as_ref().map(|t| t.id.as_str()), local_pos) {
            return;
        }
        if load_directly {
            mark_handled(&app, &key);
            load(&app, &q);
        } else {
            offer(&app, q, key);
        }
    });
}

fn mark_handled(app: &Rc<App>, key: &str) {
    let mut c = app.config.borrow_mut();
    c.handled_queue = Some(key.to_string());
    crate::config::save_config(&c);
}

fn load(app: &Rc<App>, q: &PlayQueue) {
    let tracks: Vec<Track> = q.entries.iter().map(Track::from_song).collect();
    let idx = q.current.as_ref().and_then(|c| q.entries.iter().position(|s| &s.id == c)).unwrap_or(0);
    app.player.load_paused(tracks, idx, q.position_ms);
}

fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The toast text: "Continue from Stereo Android: Song · 1:23".
pub fn offer_text(q: &PlayQueue) -> String {
    let from = q.changed_by.as_deref().unwrap_or("another device");
    let title = q.current.as_ref().and_then(|c| q.entries.iter().find(|s| &s.id == c)).or(q.entries.first()).and_then(|s| s.title.clone()).unwrap_or_default();
    format!("Continue from {from}: {title} \u{b7} {}", clock(q.position_ms))
}

fn offer(app: &Rc<App>, q: PlayQueue, key: String) {
    let toast = adw::Toast::new(&offer_text(&q));
    toast.set_button_label(Some("Resume"));
    // No expiry: the offer stays until it is answered (Resume) or closed, like Android's banner.
    toast.set_timeout(0);
    let tapped = Rc::new(std::cell::Cell::new(false));
    {
        let (app, key, tapped) = (app.clone(), key.clone(), tapped.clone());
        toast.connect_button_clicked(move |_| {
            tapped.set(true);
            mark_handled(&app, &key);
            load(&app, &q);
        });
    }
    {
        // Dismissed or timed out: do not offer the same state again.
        let app = app.clone();
        toast.connect_dismissed(move |_| mark_handled(&app, &key));
    }
    app.toasts.add_toast(toast);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Song;

    #[test]
    fn offer_text_names_the_device_song_and_spot() {
        let song = Song { id: "a".into(), title: Some("Weightless".into()), ..Default::default() };
        let q = PlayQueue { entries: vec![song], current: Some("a".into()), position_ms: 83_400, changed_by: Some("Stereo Android".into()), ..Default::default() };
        assert_eq!(offer_text(&q), "Continue from Stereo Android: Weightless \u{b7} 1:23");
    }
}
