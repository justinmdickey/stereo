//! Stereo FM: an endless station from the stereo-radio backend, driven with the caller's
//! Navidrome token auth exactly as the Android Radio tab does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::glib;
use serde_json::Value;

use super::widgets::*;
use super::App;
use crate::api::Client;
use crate::config;
use crate::player::{Event, Source, Track};
use crate::radio_api::{self, NextResponse, RadioApi, RadioItem, SeedKind};
use crate::rt;

pub const STATION_NAME: &str = "Stereo FM";

#[derive(Default, Clone)]
pub struct RadioState {
    pub active: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub vibe: Option<String>,
    /// "The Killers Radio" while an artist, album or playlist station is on air (None for Stereo FM).
    pub title: Option<String>,
    pub rules: Option<Value>,
    /// song id -> why the station picked it
    pub reasons: HashMap<String, String>,
    /// "dj:<id>" -> the DJ's line
    pub dj_texts: HashMap<String, String>,
    /// (from listener, text)
    pub chat: Vec<(bool, String)>,
}

pub struct RadioSession {
    app: Weak<App>,
    state: RefCell<RadioState>,
    station: RefCell<Option<String>>,
    fetching: RefCell<bool>,
    listeners: RefCell<Vec<Rc<dyn Fn() -> bool>>>,
}

pub const NOTHING_TO_PLAY: &str = "Nothing to build a radio from";

/// The toast for a failed "Start radio": a 404 (empty source) is quiet, an unreachable server is the usual
/// radio-offline line, anything else says what the server answered.
pub fn seed_error_message(e: &crate::api::Error) -> String {
    if radio_api::is_not_found(e) {
        NOTHING_TO_PLAY.to_string()
    } else {
        format!("Couldn't start radio: {e}")
    }
}

/// Map a radio item to a queue track. DJ breaks get a `dj:` id so they are never scrobbled.
pub fn item_to_track(item: &RadioItem) -> Option<Track> {
    if item.is_dj() {
        let audio = item.audio_url.clone()?;
        return Some(Track {
            id: format!("dj:{}", item.id),
            title: "DJ break".into(),
            artist: STATION_NAME.into(),
            dj_audio: Some(audio),
            ..Default::default()
        });
    }
    Some(Track {
        id: item.id.clone(),
        title: item.title.clone().unwrap_or_default(),
        artist: item.artist.clone().unwrap_or_default(),
        album: item.album.clone(),
        cover_art: item.cover_art.clone().or_else(|| Some(item.id.clone())),
        duration: item.duration_sec,
        ..Default::default()
    })
}

/// Non-DJ song ids up to and including `current`, most recent first, capped at `limit`
/// (the server seeds from the head of the list).
pub fn recently_played(queue: &[Track], current: usize, limit: usize) -> Vec<String> {
    queue
        .iter()
        .take(current + 1)
        .rev()
        .filter(|t| !t.is_dj())
        .map(|t| t.id.clone())
        .take(limit)
        .collect()
}

impl RadioSession {
    pub fn new(app: &Rc<App>) -> Rc<RadioSession> {
        let s = Rc::new(RadioSession {
            app: Rc::downgrade(app),
            state: RefCell::new(RadioState::default()),
            station: RefCell::new(None),
            fetching: RefCell::new(false),
            listeners: RefCell::new(vec![]),
        });
        let weak = Rc::downgrade(&s);
        app.player.set_transition_hook(move |prev| {
            if let Some(s) = weak.upgrade() {
                s.on_transition(prev);
            }
        });
        s
    }

    pub fn state(&self) -> RadioState {
        self.state.borrow().clone()
    }

    pub fn connect_weak<W: glib::object::ObjectType>(&self, w: &W, f: impl Fn(&W) + 'static) {
        let weak = w.downgrade();
        self.listeners.borrow_mut().push(Rc::new(move || match weak.upgrade() {
            Some(w) => {
                f(&w);
                true
            }
            None => false,
        }));
    }

    fn changed(&self) {
        let ls: Vec<_> = self.listeners.borrow().clone();
        let mut dead = vec![];
        for l in &ls {
            if !l() {
                dead.push(l.clone());
            }
        }
        if !dead.is_empty() {
            self.listeners.borrow_mut().retain(|l| !dead.iter().any(|d| Rc::ptr_eq(d, l)));
        }
    }

    fn api(&self, app: &App) -> Option<RadioApi> {
        let client = app.client.borrow().clone()?;
        Some(RadioApi::new(&app.config.borrow().radio_url(), client))
    }

    fn account(app: &App) -> String {
        app.client.borrow().as_ref().map(Client::account_key).unwrap_or_default()
    }

    pub fn saved_station(&self) -> bool {
        self.app.upgrade().map(|a| a.config.borrow().stations.contains_key(&Self::account(&a))).unwrap_or(false)
    }

    fn apply_meta(&self, resp: &NextResponse) {
        let mut st = self.state.borrow_mut();
        for it in &resp.items {
            if let Some(r) = &it.reason {
                st.reasons.insert(it.id.clone(), r.clone());
            }
            if it.is_dj() {
                if let Some(t) = &it.text {
                    st.dj_texts.insert(format!("dj:{}", it.id), t.clone());
                }
            }
        }
    }

    /// `fresh`: a new station from `vibe` (blank = the station picks from your favourites);
    /// otherwise the saved station is picked back up when it still exists.
    pub fn start(self: &Rc<Self>, vibe: Option<String>, fresh: bool) {
        let Some(app) = self.app.upgrade() else { return };
        let Some(api) = self.api(&app) else { return };
        {
            let mut st = self.state.borrow_mut();
            st.loading = true;
            st.error = None;
        }
        self.changed();
        let me = self.clone();
        let account = Self::account(&app);
        let saved = if fresh { None } else { app.config.borrow().stations.get(&account).cloned() };
        glib::spawn_future_local(async move {
            let api2 = api.clone();
            let vibe2 = vibe.clone();
            let res = rt::net(async move {
                let resumed = match &saved {
                    Some(id) => api2.station(id).await.ok().flatten(),
                    None => None,
                };
                let (id, state) = match resumed {
                    Some(s) => (s.station_id.clone(), Some(s)),
                    None => {
                        let c = api2.create_station(vibe2.as_deref()).await?;
                        (c.station_id, None)
                    }
                };
                let next = api2.next(&id, 5, &[]).await?;
                let state = match state {
                    Some(s) => Some(s),
                    None => api2.station(&id).await.ok().flatten(),
                };
                Ok::<_, crate::api::Error>((id, next, state, saved.is_some()))
            })
            .await;
            let Some(app) = me.app.upgrade() else { return };
            match res {
                Ok((id, next, st, resumed)) => {
                    me.apply_meta(&next);
                    let tracks: Vec<Track> = next.items.iter().filter_map(item_to_track).collect();
                    if tracks.is_empty() {
                        let mut s = me.state.borrow_mut();
                        s.loading = false;
                        s.error = Some("The station returned no tracks".into());
                        drop(s);
                        return me.changed();
                    }
                    {
                        let mut c = app.config.borrow_mut();
                        c.stations.insert(Self::account(&app), id.clone());
                        config::save_config(&c);
                    }
                    *me.station.borrow_mut() = Some(id);
                    app.player.set_radio_api(Some(api));
                    app.player.play_tracks(tracks, 0, Source::Radio { name: STATION_NAME.to_string() });
                    let mut s = me.state.borrow_mut();
                    s.active = true;
                    s.loading = false;
                    s.error = None;
                    s.title = None;
                    s.vibe = st.as_ref().and_then(|x| x.vibe.clone()).or(vibe);
                    s.rules = st.and_then(|x| x.rules);
                    if !resumed {
                        s.chat.clear();
                    }
                    drop(s);
                    me.changed();
                }
                Err(e) => {
                    let mut s = me.state.borrow_mut();
                    s.loading = false;
                    s.error = Some(e.to_string());
                    drop(s);
                    me.changed();
                }
            }
        });
    }

    /// "Start radio" from an artist, album or playlist (menus). Replaces the queue with the station's first songs and
    /// labels it with the server's title. Failures are toasts: nothing to play (404) is quiet, an unreachable server
    /// says so. The saved Stereo FM station is left alone, so "Resume last station" still means that one.
    pub fn start_seeded(self: &Rc<Self>, kind: SeedKind, id: String) {
        let Some(app) = self.app.upgrade() else { return };
        let Some(api) = self.api(&app) else { return };
        let me = self.clone();
        app.toast("Starting radio…");
        glib::spawn_future_local(async move {
            let api2 = api.clone();
            let res = rt::net(async move {
                let c = api2.create_seeded_station(kind, &id).await?;
                let next = api2.next(&c.station_id, 5, &[]).await?;
                Ok::<_, crate::api::Error>((c, next))
            })
            .await;
            let Some(app) = me.app.upgrade() else { return };
            match res {
                Ok((c, next)) => {
                    me.apply_meta(&next);
                    let tracks: Vec<Track> = next.items.iter().filter_map(item_to_track).collect();
                    if tracks.is_empty() {
                        return app.toast(NOTHING_TO_PLAY);
                    }
                    let title = c.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| STATION_NAME.to_string());
                    // Off air while the queue is swapped, so the old station's last song is not reported
                    // as skipped to the new one by the transition hook.
                    me.state.borrow_mut().active = false;
                    *me.station.borrow_mut() = Some(c.station_id);
                    app.player.set_radio_api(Some(api));
                    app.player.play_tracks(tracks, 0, Source::Radio { name: title.clone() });
                    {
                        let mut s = me.state.borrow_mut();
                        s.active = true;
                        s.loading = false;
                        s.error = None;
                        s.title = Some(title);
                        s.vibe = None;
                        s.rules = None;
                        s.chat.clear();
                    }
                    me.changed();
                }
                Err(e) => app.toast(&seed_error_message(&e)),
            }
        });
    }

    pub fn stop(&self) {
        self.state.borrow_mut().active = false;
        self.changed();
    }

    pub fn call_in(self: &Rc<Self>, text: String) {
        let Some(app) = self.app.upgrade() else { return };
        let (Some(api), Some(station)) = (self.api(&app), self.station.borrow().clone()) else { return };
        self.state.borrow_mut().chat.push((true, text.clone()));
        self.changed();
        let now_id = {
            let q = app.player.queue();
            app.player.index().and_then(|i| q.iter().take(i + 1).rev().find(|t| !t.is_dj()).map(|t| t.id.clone()))
        };
        let recent = {
            let q = app.player.queue();
            recently_played(&q, app.player.index().unwrap_or(0), 20)
        };
        let me = self.clone();
        glib::spawn_future_local(async move {
            let res = rt::net(async move {
                let reply = api.call_in(&station, &text, now_id.as_deref()).await?;
                let next = api.next(&station, 5, &recent).await?;
                Ok::<_, crate::api::Error>((reply, next))
            })
            .await;
            let Some(app) = me.app.upgrade() else { return };
            match res {
                Ok((reply, next)) => {
                    {
                        let mut s = me.state.borrow_mut();
                        s.chat.push((false, reply.reply));
                        if reply.vibe.is_some() {
                            s.vibe = reply.vibe;
                        }
                        s.rules = reply.rules;
                    }
                    me.apply_meta(&next);
                    app.player.replace_upcoming(next.items.iter().filter_map(item_to_track).collect());
                }
                Err(e) => me.state.borrow_mut().chat.push((false, format!("Couldn't reach the station: {e}"))),
            }
            me.changed();
        });
    }

    fn on_transition(self: &Rc<Self>, prev: Option<(String, f64)>) {
        let Some(app) = self.app.upgrade() else { return };
        let active = self.state.borrow().active;
        if !active {
            return;
        }
        if !app.player.source().is_radio() {
            // The user played something else: the station is no longer on air.
            self.state.borrow_mut().active = false;
            return self.changed();
        }
        let (Some(api), Some(station)) = (self.api(&app), self.station.borrow().clone()) else { return };
        if let Some((id, frac)) = prev.filter(|(id, _)| !id.starts_with("dj:")) {
            let (api, station) = (api.clone(), station.clone());
            rt::spawn_bg(async move {
                let _ = api.feedback(&station, &id, if frac >= 0.5 { "played" } else { "skipped" }).await;
            });
        }
        let idx = app.player.index().unwrap_or(0);
        if radio_api::should_fetch_more(app.player.queue_len(), idx) && !*self.fetching.borrow() {
            *self.fetching.borrow_mut() = true;
            let recent = recently_played(&app.player.queue(), idx, 20);
            let me = self.clone();
            glib::spawn_future_local(async move {
                let res = rt::net(async move { api.next(&station, 5, &recent).await }).await;
                *me.fetching.borrow_mut() = false;
                if let (Ok(next), Some(app)) = (res, me.app.upgrade()) {
                    me.apply_meta(&next);
                    app.player.append_quiet(next.items.iter().filter_map(item_to_track).collect());
                    me.changed();
                }
            });
        }
    }
}

// ---------------------------------------------------------------- page

pub fn page(app: &Rc<App>) -> adw::NavigationPage {
    let holder = adw::Bin::new();
    holder.set_vexpand(true);
    let rebuild = {
        let (app, holder) = (app.clone(), holder.clone());
        Rc::new(move || {
            let Some(radio) = app.radio.borrow().clone() else { return };
            holder.set_child(Some(&render(&app, &radio)));
        })
    };
    rebuild();
    if let Some(radio) = app.radio.borrow().clone() {
        let r = rebuild.clone();
        radio.connect_weak(&holder, move |_| r());
    }
    // The upcoming list follows the queue.
    {
        let r = rebuild.clone();
        let app2 = app.clone();
        app.player.connect_weak(&holder, move |_, e| {
            if matches!(e, Event::Track | Event::Queue) && app2.radio.borrow().as_ref().map(|r| r.state().active).unwrap_or(false) {
                r();
            }
        });
    }
    nav_page("Radio", &holder)
}

fn render(app: &Rc<App>, radio: &Rc<RadioSession>) -> gtk::Widget {
    let st = radio.state();
    if st.active {
        render_on_air(app, radio, &st)
    } else {
        render_start(app, radio, &st)
    }
}

fn render_start(_app: &Rc<App>, radio: &Rc<RadioSession>, st: &RadioState) -> gtk::Widget {
    let col = vbox(12);
    col.set_margin_top(32);
    col.set_margin_bottom(32);
    col.set_margin_start(20);
    col.set_margin_end(20);
    let icon = gtk::Image::from_icon_name("network-wireless-symbolic");
    icon.set_pixel_size(64);
    icon.add_css_class("accent");
    col.append(&icon);
    let t = label(STATION_NAME, &["title-1"]);
    t.set_halign(gtk::Align::Center);
    col.append(&t);
    let d = label("An endless station built from your library. Tell it the vibe.", &["dim"]);
    d.set_halign(gtk::Align::Center);
    d.set_wrap(true);
    col.append(&d);
    let entry = gtk::Entry::builder().placeholder_text("An artist, a genre, or a mood").activates_default(false).build();
    entry.set_margin_top(12);
    col.append(&entry);
    let go = gtk::Button::with_label(if st.loading { "Starting…" } else { "Start new station" });
    go.add_css_class("pill");
    go.add_css_class("suggested-action");
    go.set_sensitive(!st.loading);
    {
        let (radio, entry) = (radio.clone(), entry.clone());
        go.connect_clicked(move |_| radio.start(Some(entry.text().to_string()), true));
    }
    {
        let (radio, entry) = (radio.clone(), entry.clone());
        entry.connect_activate(move |e| radio.start(Some(e.text().to_string()), true));
    }
    col.append(&go);
    if radio.saved_station() {
        let resume = gtk::Button::with_label("Resume last station");
        resume.add_css_class("pill");
        resume.set_sensitive(!st.loading);
        let radio = radio.clone();
        resume.connect_clicked(move |_| radio.start(None, false));
        col.append(&resume);
    }
    if let Some(e) = &st.error {
        let l = label(&format!("Couldn't start the station: {e}"), &["error"]);
        l.set_wrap(true);
        col.append(&l);
    }
    // A start prompt, centred on purpose: a readable form width rather than a stretched entry.
    col.set_valign(gtk::Align::Center);
    col.set_margin_start(16);
    col.set_margin_end(16);
    // up to 420 px wide, narrower (never wider than the window) when the window is
    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(420);
    clamp.set_tightening_threshold(420);
    clamp.set_valign(gtk::Align::Center);
    clamp.set_child(Some(&col));
    clamp.upcast()
}

fn render_on_air(app: &Rc<App>, radio: &Rc<RadioSession>, st: &RadioState) -> gtk::Widget {
    let col = vbox(10);
    col.set_margin_top(16);
    col.set_margin_bottom(24);
    col.set_margin_start(20);
    col.set_margin_end(20);

    let top = hbox(8);
    top.append(&label("ON AIR", &["on-air"]));
    let name = label(st.title.as_deref().unwrap_or(STATION_NAME), &["heading"]);
    name.set_hexpand(true);
    top.append(&name);
    let stop = gtk::Button::with_label("Leave station");
    stop.add_css_class("line-btn");
    {
        let radio = radio.clone();
        stop.connect_clicked(move |_| radio.stop());
    }
    top.append(&stop);
    col.append(&top);

    // vibe (an artist, album or playlist station has no vibe card: its title is the header)
    let vibe = vbox(4);
    vibe.add_css_class("card");
    vibe.set_margin_top(6);
    vibe.set_margin_bottom(4);
    let inner = vbox(4);
    inner.set_margin_top(12);
    inner.set_margin_bottom(12);
    inner.set_margin_start(14);
    inner.set_margin_end(14);
    inner.append(&label("TONIGHT'S VIBE", &["muted", "caption-heading"]));
    let v = label(st.vibe.as_deref().unwrap_or("Your favorites"), &["title-3"]);
    v.set_wrap(true);
    inner.append(&v);
    if let Some(rules) = &st.rules {
        for line in radio_api::describe_rules(rules) {
            let l = label(&line, &["dim", "caption"]);
            l.set_wrap(true);
            inner.append(&l);
        }
    }
    vibe.append(&inner);
    if st.title.is_none() {
        col.append(&vibe);
    }

    // now playing + coming up
    let queue = app.player.queue();
    let idx = app.player.index().unwrap_or(0);
    if let Some(cur) = queue.get(idx) {
        col.append(&label("NOW PLAYING", &["muted", "caption-heading"]));
        col.append(&label(&cur.title, &["heading"]));
        col.append(&label(&cur.artist, &["dim"]));
        let why = if cur.is_dj() { st.dj_texts.get(&cur.id) } else { st.reasons.get(&cur.id) };
        if let Some(w) = why {
            let l = label(w, &["dim", "caption"]);
            l.set_wrap(true);
            col.append(&l);
        }
    }
    let upcoming: Vec<Track> = queue.iter().skip(idx + 1).take(8).cloned().collect();
    if !upcoming.is_empty() {
        let h = label("COMING UP", &["muted", "caption-heading"]);
        h.set_margin_top(10);
        col.append(&h);
        for t in &upcoming {
            let row = vbox(0);
            row.append(&ellipsized(&if t.is_dj() { "DJ break".to_string() } else { format!("{} · {}", t.title, t.artist) }, &[]));
            let why = if t.is_dj() { st.dj_texts.get(&t.id) } else { st.reasons.get(&t.id) };
            if let Some(w) = why {
                row.append(&ellipsized(w, &["dim", "caption"]));
            }
            row.set_margin_bottom(4);
            col.append(&row);
        }
    }

    // chat
    if !st.chat.is_empty() {
        let h = label("ON THE LINE", &["muted", "caption-heading"]);
        h.set_margin_top(10);
        col.append(&h);
        for (me, text) in &st.chat {
            let l = label(text, &[if *me { "chat-me" } else { "chat-radio" }]);
            l.set_wrap(true);
            l.set_halign(if *me { gtk::Align::End } else { gtk::Align::Start });
            col.append(&l);
        }
    }
    let call = hbox(8);
    call.set_margin_top(10);
    let entry = gtk::Entry::builder().placeholder_text("Call in: “more upbeat”, “less like this”…").hexpand(true).build();
    let send = gtk::Button::with_label("Call in");
    send.add_css_class("suggested-action");
    let do_send = {
        let (radio, entry) = (radio.clone(), entry.clone());
        move || {
            let t = entry.text().trim().to_string();
            if !t.is_empty() {
                entry.set_text("");
                radio.call_in(t);
            }
        }
    };
    {
        let f = do_send.clone();
        send.connect_clicked(move |_| f());
    }
    entry.connect_activate(move |_| do_send());
    call.append(&entry);
    call.append(&send);
    col.append(&call);
    scrolled(&col).upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dj_items_map_with_prefix_and_never_without_audio() {
        let dj = RadioItem { kind: "dj".into(), id: "d1".into(), audio_url: Some("/v1/audio/d1.mp3".into()), ..Default::default() };
        let t = item_to_track(&dj).unwrap();
        assert_eq!(t.id, "dj:d1");
        assert!(t.is_dj());
        let silent = RadioItem { kind: "dj".into(), id: "d2".into(), ..Default::default() };
        assert!(item_to_track(&silent).is_none());
        let song = RadioItem { kind: "song".into(), id: "s1".into(), title: Some("T".into()), cover_art: Some("al-1".into()), ..Default::default() };
        let t = item_to_track(&song).unwrap();
        assert!(!t.is_dj());
        assert_eq!(t.cover_art.as_deref(), Some("al-1"));
    }

    #[test]
    fn seed_errors_are_quiet_or_say_why() {
        use crate::api::Error;
        assert_eq!(seed_error_message(&Error::Http("HTTP 404".into())), "Nothing to build a radio from");
        assert_eq!(seed_error_message(&Error::Http("Could not reach the radio station".into())), "Couldn't start radio: Could not reach the radio station");
    }

    #[test]
    fn recently_played_is_newest_first_without_dj() {
        let mk = |id: &str| Track { id: id.into(), ..Default::default() };
        let q = vec![mk("a"), mk("dj:1"), mk("b"), mk("c"), mk("d")];
        assert_eq!(recently_played(&q, 3, 20), vec!["c", "b", "a"]);
        assert_eq!(recently_played(&q, 3, 2), vec!["c", "b"]);
    }
}
