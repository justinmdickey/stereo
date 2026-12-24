//! The Lyrics view of Now Playing. Synced lyrics scroll smoothly so the current line stays at 30% of the height, lit
//! (earlier lines dimmer, coming ones in between), a click on a line seeks there, and scrolling by hand pauses the following for a few seconds.
//! Plain lyrics just scroll. The rules are in `docs/design.md` ("Lyrics (shared)"); the logic in `lyrics.rs`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;

use super::widgets::*;
use super::App;
use crate::lyrics::{self, Lyrics, Origin, Outcome, Query};
use crate::lyrics_api::ApiFetch;
use crate::player::Event;
use crate::rt;

/// How long manual scrolling keeps the view where the user put it.
const FOLLOW_PAUSE: Duration = Duration::from_secs(8);
const SCROLL_MS: u32 = 450;
/// The current line's top sits at this share of the list height; the rest is room to scroll.
const ANCHOR: f64 = 0.30;
/// A lookup that answers inside this time never shows the spinner (cache hits).
const SPINNER_DELAY_MS: u64 = 300;

struct Inner {
    app: Rc<App>,
    root: gtk::Box,
    full: bool,
    stack: gtk::Stack,
    status: adw::StatusPage,
    retry: gtk::Button,
    scroller: gtk::ScrolledWindow,
    list: gtk::Box,
    fade_top: gtk::Box,
    pill: gtk::Revealer,
    pill_content: adw::ButtonContent,
    credit: gtk::Label,
    labels: RefCell<Vec<gtk::Label>>,
    lyrics: RefCell<Option<Lyrics>>,
    /// Index of the lit line (a line with text), if any.
    lit: Cell<Option<usize>>,
    loaded_for: RefCell<Option<String>>,
    gen: Cell<u64>,
    active: Cell<bool>,
    paused_until: Cell<Option<Instant>>,
    resume_src: RefCell<Option<glib::SourceId>>,
    spinner_src: RefCell<Option<glib::SourceId>>,
    /// Our own scrolling (animation steps), as opposed to the user's.
    programmatic: Cell<bool>,
    /// Layout changes move the adjustment too; those are not the user either.
    ignore_until: Cell<Instant>,
    anim: RefCell<Option<adw::TimedAnimation>>,
}

#[derive(Clone)]
pub struct LyricsView(Rc<Inner>);

impl LyricsView {
    pub fn widget(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }
}

/// `compact`: the in-panel tab. The song is already shown around it, so the view has no title/artist head in either
/// form; `compact` only picks the type size and the gap height. The view loads and follows only while it is on screen
/// (mapped), so a hidden panel or the other tab costs nothing.
pub fn build(app: &Rc<App>, compact: bool) -> LyricsView {
    let root = vbox(0);
    root.add_css_class("lyrics-view");
    if !compact {
        root.add_css_class("lyrics-full");
    }
    root.set_vexpand(true);

    let list = vbox(0);
    list.add_css_class("lyrics-list");
    list.set_margin_end(2);
    list.set_margin_start(-8);
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&list).build();
    scroller.add_css_class("lyrics-scroll");
    if compact {
        scroller.set_min_content_height(232);
    }
    // soft edges: the lines fade into the background over 32 px at the top and 48 px at the bottom
    let fade_top = gtk::Box::new(gtk::Orientation::Vertical, 0);
    fade_top.add_css_class("lyrics-fade-top");
    fade_top.set_valign(gtk::Align::Start);
    fade_top.set_height_request(32);
    fade_top.set_can_target(false);
    let fade_bottom = gtk::Box::new(gtk::Orientation::Vertical, 0);
    fade_bottom.add_css_class("lyrics-fade-bottom");
    fade_bottom.set_valign(gtk::Align::End);
    fade_bottom.set_height_request(48);
    fade_bottom.set_can_target(false);
    // the "Current line" pill, shown while the user has scrolled away
    let pill_content = adw::ButtonContent::new();
    pill_content.set_icon_name("go-up-symbolic");
    pill_content.set_label("Current line");
    let pill_btn = gtk::Button::new();
    pill_btn.set_child(Some(&pill_content));
    pill_btn.add_css_class("lyrics-resume");
    let pill = gtk::Revealer::new();
    pill.set_child(Some(&pill_btn));
    pill.set_transition_type(gtk::RevealerTransitionType::Crossfade);
    pill.set_transition_duration(180);
    pill.set_halign(gtk::Align::Center);
    pill.set_valign(gtk::Align::End);
    pill.set_margin_bottom(14);
    pill.set_reveal_child(false);
    pill.set_can_target(false);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&scroller));
    overlay.add_overlay(&fade_top);
    overlay.add_overlay(&fade_bottom);
    overlay.add_overlay(&pill);
    overlay.set_vexpand(true);

    let retry = gtk::Button::with_label("Try again");
    retry.add_css_class("line-btn");
    retry.add_css_class("accent");
    retry.set_halign(gtk::Align::Center);
    let status = adw::StatusPage::new();
    status.add_css_class("compact");
    status.add_css_class("lyrics-status");
    status.set_vexpand(true);
    status.set_child(Some(&retry));
    let spinner = adw::Spinner::new();
    spinner.set_width_request(24);
    spinner.set_height_request(24);
    spinner.set_halign(gtk::Align::Center);
    spinner.set_valign(gtk::Align::Center);
    let stack = gtk::Stack::new();
    stack.set_vexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(180);
    stack.add_named(&gtk::Box::new(gtk::Orientation::Vertical, 0), Some("blank"));
    stack.add_named(&spinner, Some("loading"));
    stack.add_named(&overlay, Some("lines"));
    stack.add_named(&status, Some("status"));
    stack.set_visible_child_name("blank");
    root.append(&stack);

    let credit = label("Lyrics from LRCLIB", &["muted", "caption", "lyrics-credit"]);
    credit.set_margin_top(6);
    credit.set_margin_bottom(4);
    credit.set_visible(false);
    root.append(&credit);

    let inner = Rc::new(Inner {
        app: app.clone(),
        root,
        full: !compact,
        stack,
        status,
        retry: retry.clone(),
        scroller,
        list,
        fade_top,
        pill: pill.clone(),
        pill_content,
        credit,
        labels: RefCell::new(Vec::new()),
        lyrics: RefCell::new(None),
        lit: Cell::new(None),
        loaded_for: RefCell::new(None),
        gen: Cell::new(0),
        active: Cell::new(false),
        paused_until: Cell::new(None),
        resume_src: RefCell::new(None),
        spinner_src: RefCell::new(None),
        programmatic: Cell::new(false),
        ignore_until: Cell::new(Instant::now()),
        anim: RefCell::new(None),
    });

    {
        let me = inner.clone();
        retry.connect_clicked(move |_| {
            *me.loaded_for.borrow_mut() = None;
            load(&me);
        });
        let me = inner.clone();
        pill_btn.connect_clicked(move |_| resume_following(&me, true));
    }

    // The user took the scroll bar, wheel or finger: stop following for a while.
    {
        let me = inner.clone();
        let adj = inner.scroller.vadjustment();
        adj.connect_value_changed(move |_| {
            if me.programmatic.get() || Instant::now() < me.ignore_until.get() || !me.is_synced() {
                return;
            }
            me.paused_until.set(Some(Instant::now() + FOLLOW_PAUSE));
            if let Some(a) = me.anim.borrow().as_ref() {
                a.pause();
            }
            me.pill.set_reveal_child(true);
            me.pill.set_can_target(true);
            update_pill_direction(&me);
            let me2 = me.clone();
            let src = glib::timeout_add_local_once(FOLLOW_PAUSE + Duration::from_millis(50), move || {
                me2.resume_src.borrow_mut().take();
                resume_following(&me2, true);
            });
            if let Some(old) = me.resume_src.borrow_mut().replace(src) {
                old.remove();
            }
        });
        let (me_a, me_b) = (inner.clone(), inner.clone());
        adj.connect_upper_notify(move |_| me_a.ignore_until.set(Instant::now() + Duration::from_millis(250)));
        adj.connect_page_size_notify(move |a| {
            me_b.ignore_until.set(Instant::now() + Duration::from_millis(250));
            // 30% of the height above the first line and 70% below the last, so every line can reach the anchor
            set_air(&me_b, a.page_size());
        });
    }

    {
        let me = inner.clone();
        app.player.connect_weak(&inner.root, move |_, e| match e {
            Event::Track | Event::Queue => {
                if me.active.get() {
                    load(&me);
                }
            }
            Event::Position | Event::State => {
                if me.active.get() {
                    sync_now(&me, false);
                }
            }
            _ => {}
        });
    }
    {
        let me = inner.clone();
        inner.root.connect_map(move |_| {
            me.active.set(true);
            load(&me);
            // the list has no size until it is laid out
            let me2 = me.clone();
            glib::idle_add_local_once(move || sync_now(&me2, true));
        });
        let me = inner.clone();
        inner.root.connect_unmap(move |_| me.active.set(false));
    }
    LyricsView(inner)
}

/// Synced lyrics get 30% of the height above and 70% below, so any line can sit at the anchor; plain lyrics start at
/// the top with a little padding.
fn set_air(me: &Inner, page: f64) {
    if me.is_synced() {
        me.list.set_margin_top((page * ANCHOR).round() as i32);
        me.list.set_margin_bottom((page * (1.0 - ANCHOR)).round() as i32);
    } else {
        me.list.set_margin_top(16);
        me.list.set_margin_bottom(8);
    }
}

impl Inner {
    fn is_synced(&self) -> bool {
        self.lyrics.borrow().as_ref().is_some_and(|l| l.synced)
    }
}

/// Following resumes: the pill goes, the view eases back to the current line.
fn resume_following(me: &Rc<Inner>, animate: bool) {
    end_pause(me);
    sync_now_at(me, animate);
}

fn end_pause(me: &Rc<Inner>) {
    if let Some(s) = me.resume_src.borrow_mut().take() {
        s.remove();
    }
    me.paused_until.set(None);
    me.pill.set_reveal_child(false);
    me.pill.set_can_target(false);
}

/// The pill's arrow points at the current line: up when it is above the anchor, down otherwise.
fn update_pill_direction(me: &Rc<Inner>) {
    let Some(i) = me.lit.get() else { return };
    let Some(top) = line_top(me, i) else { return };
    let anchor = me.scroller.vadjustment().value() + me.scroller.vadjustment().page_size() * ANCHOR;
    me.pill_content.set_icon_name(if top < anchor { "go-up-symbolic" } else { "go-down-symbolic" });
}

fn line_top(me: &Inner, i: usize) -> Option<f64> {
    let labels = me.labels.borrow();
    let b = labels.get(i)?.compute_bounds(&me.list)?;
    Some(b.y() as f64 + me.list.margin_top() as f64)
}

fn cancel_spinner(me: &Inner) {
    if let Some(s) = me.spinner_src.borrow_mut().take() {
        s.remove();
    }
}

/// Reset to an empty view (no spinner yet); the page the caller shows next replaces it.
fn clear_view(me: &Rc<Inner>) {
    cancel_spinner(me);
    if let Some(s) = me.resume_src.borrow_mut().take() {
        s.remove();
    }
    me.pill.set_reveal_child(false);
    me.pill.set_can_target(false);
    me.paused_until.set(None);
    me.credit.set_visible(false);
    me.labels.borrow_mut().clear();
    *me.lyrics.borrow_mut() = None;
    me.lit.set(None);
}

fn show_blank(me: &Rc<Inner>) {
    clear_view(me);
    me.stack.set_visible_child_name("blank");
}

/// An icon and one line (and "Try again" when asking again can help).
fn show_status(me: &Rc<Inner>, icon: &str, text: &str, retry: bool) {
    clear_view(me);
    me.status.set_icon_name(Some(icon));
    me.status.set_title(text);
    me.retry.set_visible(retry);
    me.stack.set_visible_child_name("status");
}

/// Fetch (cache first) the lyrics of the song that is playing now, once per song.
fn load(me: &Rc<Inner>) {
    let Some(t) = me.app.player.current() else {
        *me.loaded_for.borrow_mut() = None;
        return show_blank(me);
    };
    if me.loaded_for.borrow().as_deref() == Some(t.id.as_str()) {
        return;
    }
    me.gen.set(me.gen.get() + 1);
    let gen = me.gen.get();
    show_blank(me);
    *me.loaded_for.borrow_mut() = Some(t.id.clone());
    if t.is_dj() {
        return show_status(me, STATUS_ICON, "No lyrics found", false);
    }
    let Some(client) = me.app.client.borrow().clone() else { return };
    // an answer inside 300 ms (the cache) never flashes a spinner
    {
        let me2 = me.clone();
        let src = glib::timeout_add_local_once(Duration::from_millis(SPINNER_DELAY_MS), move || {
            me2.spinner_src.borrow_mut().take();
            if me2.gen.get() == gen {
                me2.stack.set_visible_child_name("loading");
            }
        });
        *me.spinner_src.borrow_mut() = Some(src);
    }
    let q = Query { song_id: t.id.clone(), title: t.title.clone(), artist: t.artist.clone(), album: t.album.clone(), duration_secs: t.duration };
    let path = lyrics::cache_path(&lyrics::cache_dir(), &client.account_key(), &t.id);
    let me = me.clone();
    glib::spawn_future_local(async move {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let out = rt::net(async move { lyrics::load(&ApiFetch::new(client), &q, &path, now).await }).await;
        if me.gen.get() != gen {
            return;
        }
        match out {
            Outcome::Found(l) if l.instrumental => {
                let credit = l.origin == Origin::Lrclib;
                show_status(&me, "audio-x-generic-symbolic", "Instrumental", false);
                me.credit.set_visible(credit);
            }
            Outcome::Found(l) => show_lyrics(&me, l),
            Outcome::NotFound => show_status(&me, STATUS_ICON, "No lyrics found", false),
            Outcome::Failed(_) => {
                // offline or the source is down: say so; Try again (or reopening the view) asks again
                *me.loaded_for.borrow_mut() = None;
                show_status(&me, STATUS_ICON, "Couldn\u{2019}t load lyrics", true);
            }
        }
    });
}

const STATUS_ICON: &str = "text-x-generic-symbolic";

fn show_lyrics(me: &Rc<Inner>, l: Lyrics) {
    clear_view(me);
    while let Some(c) = me.list.first_child() {
        me.list.remove(&c);
    }
    me.fade_top.set_visible(l.synced);
    if !l.synced {
        let hint = label("These lyrics aren\u{2019}t synced to the music", &["muted", "lyrics-hint"]);
        hint.set_margin_start(8);
        hint.set_margin_bottom(12);
        hint.set_wrap(true);
        hint.set_width_chars(1);
        hint.set_max_width_chars(1);
        hint.set_hexpand(true);
        me.list.append(&hint);
    }
    let mut labels = Vec::new();
    for (i, line) in l.lines.iter().enumerate() {
        let lab = gtk::Label::new(Some(&line.text));
        lab.add_css_class("lyric-line");
        lab.add_css_class(if l.synced { "lyric-next" } else { "lyric-plain" });
        lab.set_xalign(0.0);
        lab.set_wrap(true);
        lab.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        lab.set_width_chars(1);
        lab.set_max_width_chars(1);
        lab.set_hexpand(true);
        lab.set_halign(gtk::Align::Fill);
        if line.text.trim().is_empty() {
            lab.add_css_class("lyric-gap");
            lab.set_height_request(match (l.synced, me.full) {
                (false, _) => 20,
                (true, true) => 16,
                (true, false) => 10,
            });
        } else if let (true, Some(ms)) = (l.synced, line.start_ms) {
            lab.add_css_class("synced");
            lab.set_cursor_from_name(Some("pointer"));
            let click = gtk::GestureClick::new();
            let me2 = me.clone();
            click.connect_released(move |g, _, _, _| {
                g.set_state(gtk::EventSequenceState::Claimed);
                me2.app.player.seek_ms(ms);
                end_pause(&me2);
                me2.lit.set(None);
                // lights the clicked line at once; the next position tick agrees with it
                follow_index(&me2, Some(i), true);
            });
            lab.add_controller(click);
        }
        me.list.append(&lab);
        labels.push(lab);
    }
    me.credit.set_visible(l.origin == Origin::Lrclib);
    *me.labels.borrow_mut() = labels;
    *me.lyrics.borrow_mut() = Some(l);
    set_air(me, me.scroller.vadjustment().page_size());
    me.lit.set(None);
    me.scroller.vadjustment().set_value(0.0);
    me.stack.set_visible_child_name("lines");
    sync_now(me, true);
}

/// Light the line for the playing position; put it at the anchor unless the user has scrolled away.
fn sync_now(me: &Rc<Inner>, jump: bool) {
    let guard = me.lyrics.borrow();
    let Some(l) = guard.as_ref().filter(|l| l.synced) else { return };
    let idx = lyrics::display_index(l, lyrics::current_line(l, me.app.player.position_ms()));
    drop(guard);
    follow_index(me, idx, !jump);
    if jump {
        // first paint: no animation from the top
        if let Some(i) = idx {
            let me2 = me.clone();
            glib::idle_add_local_once(move || scroll_to(&me2, i, false));
        }
    }
}

fn sync_now_at(me: &Rc<Inner>, animate: bool) {
    let idx = {
        let g = me.lyrics.borrow();
        let Some(l) = g.as_ref().filter(|l| l.synced) else { return };
        lyrics::display_index(l, lyrics::current_line(l, me.app.player.position_ms()))
    };
    me.lit.set(None); // force the scroll even when the line did not change
    follow_index(me, idx, animate);
}

fn follow_index(me: &Rc<Inner>, idx: Option<usize>, animate: bool) {
    if me.lit.get() == idx {
        return;
    }
    {
        let labels = me.labels.borrow();
        for (i, lab) in labels.iter().enumerate() {
            let state = match idx {
                Some(c) if i == c => "lyric-now",
                Some(c) if i < c => "lyric-past",
                _ => "lyric-next",
            };
            for s in ["lyric-now", "lyric-past", "lyric-next"] {
                if s == state {
                    lab.add_css_class(s);
                } else {
                    lab.remove_css_class(s);
                }
            }
        }
    }
    me.lit.set(idx);
    if me.paused_until.get().is_some_and(|t| Instant::now() < t) {
        update_pill_direction(me);
        return;
    }
    if let Some(i) = idx {
        scroll_to(me, i, animate);
    } else {
        scroll_value(me, 0.0, animate);
    }
}

fn scroll_to(me: &Rc<Inner>, i: usize, animate: bool) {
    let Some(top) = line_top(me, i) else { return };
    let target = top - (me.scroller.vadjustment().page_size() * ANCHOR).round();
    scroll_value(me, target, animate);
}

fn scroll_value(me: &Rc<Inner>, target: f64, animate: bool) {
    let adj = me.scroller.vadjustment();
    let max = (adj.upper() - adj.page_size()).max(0.0);
    let target = target.clamp(0.0, max);
    if let Some(a) = me.anim.borrow().as_ref() {
        a.pause();
    }
    if !animate || (adj.value() - target).abs() < 1.0 {
        me.programmatic.set(true);
        adj.set_value(target);
        me.programmatic.set(false);
        return;
    }
    let me2 = me.clone();
    let adj2 = adj.clone();
    let target_cb = adw::CallbackAnimationTarget::new(move |v| {
        me2.programmatic.set(true);
        adj2.set_value(v);
        me2.programmatic.set(false);
    });
    let anim = adw::TimedAnimation::new(&me.scroller, adj.value(), target, SCROLL_MS, target_cb);
    anim.set_easing(adw::Easing::EaseOutCubic);
    anim.play();
    *me.anim.borrow_mut() = Some(anim);
}
