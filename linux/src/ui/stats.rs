//! The Stats page (docs/design.md, "Stats and Wrapped: desktop"): your listening from the stats service, shown from the
//! offline bundle at once and refreshed behind it. The range chips live in the shared header from 720 px up (like the
//! Library tabs) and in the page below that; the picker is a popover there and a bottom sheet here.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::layout::Class;
use super::stats_charts as ch;
use super::tokens as tok;
use super::widgets::*;
use super::{shell, stats_top, wrapped, App};
use crate::stats_api::*;
use crate::stats_model::*;
use crate::{art, config, plays, rt};

// ---------------------------------------------------------------- shared state

thread_local! {
    static RANGE: RefCell<Option<Range>> = const { RefCell::new(None) };
    /// Summaries fetched live (custom ranges, years and months the bundle lacks), by stored range key; emptied when the setting changes.
    static LIVE: RefCell<HashMap<String, Summary>> = RefCell::new(HashMap::new());
    static OFFLINE: Cell<bool> = const { Cell::new(false) };
    /// Called when the numbers to show changed ("Include Spotify history"); one that answers false is dropped.
    static WATCHERS: RefCell<Vec<Rc<dyn Fn() -> bool>>> = const { RefCell::new(Vec::new()) };
}

/// Only what Stereo counted itself is shown, not the Spotify history.
pub fn own_only(app: &Rc<App>) -> bool {
    app.config.borrow().stats_own_only(&app.client().account_key())
}

/// The stats as the setting is right now.
pub fn source(app: &Rc<App>) -> Stats {
    app.client().stats(own_only(app))
}

/// Changes something about the setting; when that changes the numbers, everything that shows them starts over.
fn change_setting(app: &Rc<App>, change: impl FnOnce(&mut config::Config)) {
    let was = own_only(app);
    {
        let mut c = app.config.borrow_mut();
        change(&mut c);
        config::save_config(&c);
    }
    if own_only(app) == was {
        return;
    }
    LIVE.with(|l| l.borrow_mut().clear());
    wrapped::close_current();
    if let Some(sh) = app.shell() {
        // Lists and items opened from Stats would keep the old numbers: back to the page itself, which draws again.
        let tags: Vec<_> = sh.content_nav.navigation_stack().iter::<adw::NavigationPage>().flatten().filter_map(|p| p.tag()).collect();
        if tags.iter().any(|t| t == "stats") && tags.iter().any(|t| t.starts_with("stats-")) {
            sh.content_nav.pop_to_tag("stats");
        }
        sh.forward.borrow_mut().clear();
        (sh.refresh)();
    }
    let all = WATCHERS.with(|w| w.borrow().clone());
    let alive: Vec<_> = all.into_iter().filter(|f| f()).collect();
    WATCHERS.with(|w| *w.borrow_mut() = alive);
}

pub fn set_spotify(app: &Rc<App>, include: bool) {
    change_setting(app, |c| c.stats_spotify = Some(include));
}

/// What the service said about the setting. The choice itself is kept, for when the service can do it again.
fn set_offered(app: &Rc<App>, offered: bool) {
    let account = app.client().account_key();
    if app.config.borrow().spotify_switch_offered(&account) != offered {
        change_setting(app, |c| c.stats_switch_for = offered.then_some(account));
    }
}

/// Looks at an answer from the service for what it says about the setting.
pub fn notice<T>(app: &Rc<App>, res: &crate::api::Result<T>) {
    if matches!(res, Err(crate::api::Error::SpotifyIncluded)) {
        set_offered(app, false);
    }
}

pub fn notice_coverage(app: &Rc<App>, c: &Coverage) {
    set_offered(app, c.spotify_switch && c.spotify == "imported");
}

pub fn today() -> Day {
    if let Some(d) = std::env::var("STEREO_TODAY").ok().and_then(|s| Day::parse(&s)) {
        return d;
    }
    let d = glib::DateTime::now_local().expect("local time");
    Day::ymd(d.year(), d.month() as u32, d.day_of_month() as u32)
}

pub fn now_secs() -> i64 {
    glib::real_time() / 1_000_000
}

pub fn range_get(app: &Rc<App>) -> Range {
    RANGE.with(|r| {
        *r.borrow_mut().get_or_insert_with(|| app.config.borrow().stats_range.as_deref().and_then(Range::from_stored).unwrap_or(Range::Month))
    })
}

pub fn set_range(app: &Rc<App>, r: Range) {
    RANGE.with(|c| *c.borrow_mut() = Some(r));
    let mut c = app.config.borrow_mut();
    c.stats_range = Some(r.stored());
    config::save_config(&c);
}

pub fn set_online(online: bool) {
    OFFLINE.with(|o| o.set(!online));
}

pub fn is_offline() -> bool {
    OFFLINE.with(|o| o.get())
}

pub fn load_cache(app: &Rc<App>) -> StatsCache {
    StatsCache::load(&cache_path(own_only(app)), &app.client().account_key())
}

fn live_get(r: &Range) -> Option<Summary> {
    LIVE.with(|l| l.borrow().get(&r.stored()).cloned())
}

/// The summary to show for `r`: the bundle's, else one fetched live.
pub fn summary_for(bundle: Option<&Bundle>, r: &Range) -> Option<Summary> {
    if !matches!(r, Range::Custom(..)) {
        if let Some(s) = bundle.and_then(|b| b.ranges.get(&r.key())) {
            return Some(s.clone());
        }
    }
    live_get(r)
}

fn first_day(cov: Option<&Coverage>) -> Option<Day> {
    cov.and_then(|c| c.first_play_day.as_deref()).and_then(Day::parse)
}

// ---------------------------------------------------------------- small widgets

pub fn heading(text: &str) -> gtk::Label {
    label(text, &["stat-h"])
}

pub fn area(h: i32, draw: impl Fn(&gtk::cairo::Context, f64, f64) + 'static) -> gtk::DrawingArea {
    let a = gtk::DrawingArea::new();
    a.set_content_height(h);
    a.set_hexpand(true);
    a.set_draw_func(move |_, cr, w, h| draw(cr, w as f64, h as f64));
    a
}

fn caption(text: &str) -> gtk::Label {
    let l = label(text, &["stat-sub"]);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l
}

fn pill_button(text: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.add_css_class("pill");
    b
}

/// Avatar or cover for a row.
fn thumb(app: &Rc<App>, kind: &str, it: &Item) -> gtk::Widget {
    match kind {
        "artists" | "genres" => {
            let a = adw::Avatar::new(48, Some(&it.display()), true);
            if kind == "artists" {
                art::load_avatar(&a, &app.client(), it.nd_artist_id.as_deref(), 96, &Rc::new(RefCell::new(String::new())));
            }
            a.upcast()
        }
        _ => {
            let pic = art::cover(48);
            pic.add_css_class("thumb");
            let id = it.nd_album_id.as_deref().or(it.nd_song_id.as_deref());
            art::load_into(&pic, &app.client(), id, 96);
            pic.upcast()
        }
    }
}

fn sub_line(kind: &str, it: &Item) -> String {
    match kind {
        "songs" | "albums" => it.artist.clone().unwrap_or_default(),
        "genres" => format!("{}% of plays", (it.share * 100.0).round() as i64),
        _ => String::new(),
    }
}

/// What a tap opens in the library; `None` = not in the library.
fn opener(app: &Rc<App>, kind: &str, it: &Item) -> Option<Box<dyn Fn()>> {
    let app = app.clone();
    match kind {
        "artists" => it.nd_artist_id.clone().filter(|_| it.in_library).map(|id| Box::new(move || app.go_artist(&id)) as Box<dyn Fn()>),
        "albums" | "songs" => it.nd_album_id.clone().filter(|_| it.in_library).map(|id| Box::new(move || app.go_album(&id)) as Box<dyn Fn()>),
        "genres" => it.name.clone().map(|n| Box::new(move || app.go_genre(&n)) as Box<dyn Fn()>),
        _ => None,
    }
}

pub struct RowOpts {
    pub rank: usize,
    /// Value of the first row (bar = value / this). `None` = no bar.
    pub first: Option<f64>,
    pub by_time: bool,
    pub change: Option<RankChange>,
}

/// One ranked row: rank number, thumb, name and sub line, proportion bar, plays and time on the right.
pub fn item_row(app: &Rc<App>, kind: &'static str, it: &Item, o: RowOpts) -> gtk::Widget {
    let row = hbox(12);
    row.add_css_class("stat-row");
    let rank = label(&o.rank.to_string(), &["stat-rank", "stat-num"]);
    rank.set_width_chars(2);
    rank.set_xalign(1.0);
    rank.set_valign(gtk::Align::Center);
    row.append(&rank);
    let th = thumb(app, kind, it);
    th.set_valign(gtk::Align::Center);
    row.append(&th);
    let mid = vbox(2);
    mid.set_hexpand(true);
    mid.set_valign(gtk::Align::Center);
    let name = ellipsized(&it.display(), &["stat-name"]);
    name.set_width_chars(1);
    name.set_hexpand(true);
    mid.append(&name);
    let opens = opener(app, kind, it);
    let sub = if opens.is_none() { "Not in library".to_string() } else { sub_line(kind, it) };
    if !sub.is_empty() {
        let s = ellipsized(&sub, &["stat-sub"]);
        s.set_width_chars(1);
        mid.append(&s);
    }
    if let Some(first) = o.first {
        let v = if o.by_time { it.ms } else { it.plays };
        let f = bar_fraction(v, first);
        let b = area(4, move |cr, w, h| ch::bar(cr, w, h, f, tok::accent()));
        b.set_margin_top(2);
        mid.append(&b);
    }
    row.append(&mid);
    let right = vbox(2);
    right.set_valign(gtk::Align::Center);
    right.set_halign(gtk::Align::End);
    let plays_l = label(&fmt_plays(it.plays), &["stat-num"]);
    plays_l.set_halign(gtk::Align::End);
    plays_l.set_xalign(1.0);
    right.append(&plays_l);
    let time_l = label(&fmt_duration_ms(it.ms), &["stat-sub", "stat-num"]);
    time_l.set_halign(gtk::Align::End);
    time_l.set_xalign(1.0);
    right.append(&time_l);
    if let Some(c) = o.change {
        let cl = label(&rank_change_text(c), &["stat-sub", "stat-change"]);
        cl.set_halign(gtk::Align::End);
        cl.set_xalign(1.0);
        right.append(&cl);
    }
    row.append(&right);

    let item_kind = match kind {
        "artists" => Some("artist"),
        "albums" => Some("album"),
        "songs" => Some("song"),
        _ => None,
    };
    let btn = gtk::Button::new();
    btn.set_child(Some(&row));
    btn.add_css_class("flat");
    btn.add_css_class("stat-row-btn");
    btn.set_tooltip_text(Some(if item_kind.is_some() { "Open (right-click for its stats)" } else { "Open" }));
    // Every row keeps the chevron's room, so the bars of a list line up.
    let go = chevron();
    go.set_opacity(if opens.is_some() { 1.0 } else { 0.0 });
    row.append(&go);
    match opens {
        Some(f) => {
            btn.connect_clicked(move |_| f());
        }
        None => btn.set_can_focus(false),
    }
    // Right-click or press and hold: that item's own page (first play, plays by month, rank history).
    if let (Some(k), Some(id)) = (item_kind, it.id) {
        let open_item = {
            let (app, name) = (app.clone(), it.display());
            move || app.push(&stats_top::item_page(&app, k, id, &name))
        };
        let click = gtk::GestureClick::new();
        click.set_button(3);
        let f = open_item.clone();
        click.connect_pressed(move |g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
            f();
        });
        btn.add_controller(click);
        let hold = gtk::GestureLongPress::new();
        hold.set_touch_only(false);
        hold.connect_pressed(move |g, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
            open_item();
        });
        btn.add_controller(hold);
    }
    btn.upcast()
}

// ---------------------------------------------------------------- the chips and the picker

struct Chips {
    widget: gtk::Box,
    group: adw::ToggleGroup,
    cal_pop: gtk::MenuButton,
    cal_btn: gtk::Button,
    cal_names: Vec<gtk::Label>,
    pill: gtk::Button,
    syncing: Cell<bool>,
}

const QUICK: [Range; 4] = [Range::Week, Range::Month, Range::Ytd, Range::All];

fn cal_content() -> (gtk::Box, gtk::Label) {
    let b = hbox(6);
    let icon = gtk::Image::from_icon_name("x-office-calendar-symbolic");
    b.append(&icon);
    let l = gtk::Label::new(None);
    l.set_visible(false);
    b.append(&l);
    (b, l)
}

struct Page {
    app: Rc<App>,
    root: gtk::Box,
    mobile_head: gtk::Box,
    body: gtk::Box,
    chips: Chips,
    cache: RefCell<StatsCache>,
    bundle: RefCell<Option<Rc<Bundle>>>,
    loading: Cell<bool>,
    /// Counts the refreshes, so an older one knows it was replaced.
    syncs: Cell<u32>,
    cols: Cell<u32>,
    sections: RefCell<Vec<(gtk::Widget, f64)>>,
    feature: RefCell<Option<(gtk::Box, Vec<gtk::Widget>)>>,
    grid: RefCell<Option<gtk::Box>>,
    tail: RefCell<Option<gtk::Box>>,
    nav_page: RefCell<Option<glib::WeakRef<adw::NavigationPage>>>,
}

impl Page {
    fn mobile(&self) -> bool {
        shell::current_class().compact_bar()
    }

    fn is_open(&self) -> bool {
        self.nav_page.borrow().as_ref().and_then(|w| w.upgrade()).is_some_and(|p| p.parent().is_some())
    }

    fn coverage(&self) -> Option<Coverage> {
        self.cache.borrow().coverage.clone()
    }

    fn set_range(self: &Rc<Self>, r: Range) {
        set_range(&self.app, r);
        self.sync_chips();
        self.render();
        self.fetch_live_if_needed();
    }

    fn sync_chips(&self) {
        let r = range_get(&self.app);
        self.chips.syncing.set(true);
        let idx = QUICK.iter().position(|q| *q == r).map(|i| i as u32).unwrap_or(u32::MAX);
        self.chips.group.set_active(idx);
        for l in &self.chips.cal_names {
            let picked = r.is_picked();
            l.set_visible(picked);
            if picked {
                l.set_text(&r.picked_name());
            }
        }
        for w in [self.chips.cal_pop.upcast_ref::<gtk::Widget>(), self.chips.cal_btn.upcast_ref()] {
            if r.is_picked() {
                w.add_css_class("picked");
            } else {
                w.remove_css_class("picked");
            }
        }
        let year = wrapped_pill_year(today(), self.cache.borrow().wrapped_list.as_ref());
        match year {
            Some(y) => {
                self.chips.pill.set_label(&format!("{y} Wrapped"));
                self.chips.pill.set_visible(true);
            }
            None => self.chips.pill.set_visible(false),
        }
        self.chips.syncing.set(false);
    }

    /// Chips in the header (720 px and up) or in the page (below).
    fn place_chips(&self, class: Class) {
        let w = &self.chips.widget;
        let want_page = class.compact_bar();
        let Some(sh) = self.app.shell() else { return };
        let target: gtk::Box = if want_page { self.mobile_head.clone() } else { sh.stats_slot.clone() };
        if w.parent().as_ref() != Some(target.upcast_ref()) {
            if let Some(p) = w.parent().and_downcast::<gtk::Box>() {
                p.remove(w);
            }
            target.append(w);
        }
        self.mobile_head.set_visible(want_page);
        self.chips.cal_pop.set_visible(!want_page);
        self.chips.cal_btn.set_visible(want_page);
        self.chips.group.set_homogeneous(want_page);
        (sh.refresh)();
    }

    /// Data for the current range is missing from the bundle: ask the service.
    fn fetch_live_if_needed(self: &Rc<Self>) {
        let r = range_get(&self.app);
        let bundle = self.bundle.borrow().clone();
        if summary_for(bundle.as_deref(), &r).is_some() {
            return;
        }
        let src = source(&self.app);
        let own = src.own_only;
        let this = self.clone();
        self.loading.set(true);
        self.render();
        glib::spawn_future_local(async move {
            let (key, from, to) = match r {
                Range::Custom(a, b) => ("custom".to_string(), Some(a.iso()), Some(b.iso())),
                other => (other.key(), None, None),
            };
            let res = rt::net(async move { src.summary(&key, from.as_deref(), to.as_deref()).await }).await;
            notice(&this.app, &res);
            if own_only(&this.app) != own {
                return; // the setting changed meanwhile: the page has started over
            }
            this.loading.set(false);
            match res {
                Ok(s) => {
                    OFFLINE.with(|o| o.set(false));
                    LIVE.with(|l| l.borrow_mut().insert(r.stored(), s));
                }
                Err(_) => OFFLINE.with(|o| o.set(true)),
            }
            this.render();
        });
    }

    /// Starts over with the cache of the setting as it is now.
    fn reload(self: &Rc<Self>) {
        self.loading.set(false);
        let cache = load_cache(&self.app);
        *self.bundle.borrow_mut() = cache.parsed().map(Rc::new);
        *self.cache.borrow_mut() = cache;
        self.sync_chips();
        self.sync();
        self.render();
        self.fetch_live_if_needed();
    }

    /// Conditional bundle fetch, coverage and the Wrapped listing; then redraw. After a failure it is tried again soon.
    fn sync(self: &Rc<Self>) {
        self.syncs.set(self.syncs.get() + 1);
        self.sync_try(0);
    }

    fn sync_try(self: &Rc<Self>, failures: usize) {
        let src = source(&self.app);
        let (own, sync) = (src.own_only, self.syncs.get());
        let have = self.cache.borrow().etag();
        let this = self.clone();
        self.loading.set(this.bundle.borrow().is_none());
        glib::spawn_future_local(async move {
            let res = rt::net(async move {
                let b = src.bundle(have.as_deref()).await;
                let cov = src.coverage().await.ok();
                let wl = src.wrapped_list().await.ok();
                (b, cov, wl)
            })
            .await;
            let (b, cov, wl) = res;
            notice(&this.app, &b);
            if let Some(c) = &cov {
                notice_coverage(&this.app, c);
            }
            if own_only(&this.app) != own || this.syncs.get() != sync {
                return; // the setting changed or a newer refresh runs: this answer is not for what the page shows now
            }
            let again = b.as_ref().err().and_then(|e| retry_wait(failures, e));
            this.loading.set(false);
            let now = now_secs();
            {
                let mut c = this.cache.borrow_mut();
                match b {
                    Ok(reply) => {
                        OFFLINE.with(|o| o.set(false));
                        c.apply(reply, now);
                        *this.bundle.borrow_mut() = c.parsed().map(Rc::new);
                    }
                    Err(_) => OFFLINE.with(|o| o.set(true)),
                }
                if cov.is_some() {
                    c.coverage = cov;
                    c.coverage_at = now;
                }
                if wl.is_some() {
                    c.wrapped_list = wl;
                }
                if !is_offline() || c.bundle.is_some() {
                    c.save(&cache_path(own));
                }
            }
            this.sync_chips();
            this.render();
            this.fetch_live_if_needed();
            if let Some(wait) = again {
                glib::timeout_future_seconds(wait).await;
                if this.syncs.get() == sync && this.is_open() {
                    this.sync_try(failures + 1);
                }
            }
        });
    }

    fn render(self: &Rc<Self>) {
        while let Some(c) = self.body.first_child() {
            self.body.remove(&c);
        }
        self.sections.borrow_mut().clear();
        *self.feature.borrow_mut() = None;
        *self.grid.borrow_mut() = None;
        *self.tail.borrow_mut() = None;
        let app = &self.app;
        let r = range_get(app);
        let bundle = self.bundle.borrow().clone();
        let cov = self.coverage();
        let offline = is_offline();
        let mobile = self.mobile();
        let t = today();
        let first = first_day(cov.as_ref());
        let account = app.client().account_key();
        let summary = summary_for(bundle.as_deref(), &r);

        if mobile {
            self.body.append(&label("Stats", &["stat-title"]));
        }
        // No plays at all: the title, one line, no chips.
        let no_plays = cov.as_ref().is_some_and(|c| c.first_play_day.is_none()) && summary.as_ref().is_none_or(|s| s.empty);
        self.chips.widget.set_visible(!no_plays);
        if no_plays {
            self.body.append(&caption("Play something and your stats start here."));
            return;
        }
        let Some(s) = summary else {
            if self.loading.get() {
                let sp = gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).halign(gtk::Align::Center).margin_top(48).build();
                self.body.append(&sp);
            } else if matches!(r, Range::Custom(..)) && offline && bundle.is_some() {
                self.body.append(&caption("Custom dates need a connection."));
                self.append_retry(false);
            } else if offline && bundle.is_none() {
                self.body.append(&label("Stats need a connection the first time.", &["stat-name"]));
                self.append_retry(true);
            } else if offline {
                self.body.append(&caption("This range needs a connection."));
                self.append_retry(false);
            } else {
                self.body.append(&caption("No stats for this range yet."));
            }
            return;
        };

        // dates, update line and the unsynced count
        let events = plays::unsynced_events(&account);
        let ov = overlay(&r, &events, t, first);
        self.body.append(&label(&date_span(&s.from, &s.to), &["stat-dates"]));
        let generated = if live_get(&r).is_some() && bundle.as_deref().is_none_or(|b| !b.ranges.contains_key(&r.key()) || matches!(r, Range::Custom(..))) {
            s.generated_at.max(now_secs())
        } else {
            self.cache.borrow().fetched_at.max(bundle.as_ref().map(|b| b.generated_at).unwrap_or(0))
        };
        let mut upd = updated_line(now_secs(), generated, offline);
        if let Some(u) = unsynced_line(ov.events) {
            upd = format!("{upd} \u{00b7} {u}");
        }
        self.body.append(&label(&upd, &["stat-sub"]));

        let state = page_state(cov.as_ref(), &s);
        match state {
            PageState::NoPlays => {
                self.body.append(&caption("Play something and your stats start here."));
            }
            PageState::BeforeHistory => self.render_before_history(&s, cov.as_ref(), &r, t),
            PageState::Quiet => {
                self.body.append(&flat_strip());
                self.body.append(&caption("No listening in this range."));
                let b = pill_button("Show all time");
                b.set_halign(gtk::Align::Start);
                let this = self.clone();
                b.connect_clicked(move |_| this.set_range(Range::All));
                self.body.append(&b);
            }
            PageState::Early | PageState::Normal => self.render_stats(&s, cov.as_ref(), &r, state == PageState::Early, ov, t),
        }
        self.rebuild_grid();
    }

    fn append_retry(self: &Rc<Self>, first_time: bool) {
        let b = pill_button("Try again");
        b.set_halign(gtk::Align::Start);
        let this = self.clone();
        b.connect_clicked(move |_| {
            this.loading.set(first_time);
            this.sync();
        });
        self.body.append(&b);
    }

    fn render_before_history(self: &Rc<Self>, s: &Summary, cov: Option<&Coverage>, r: &Range, t: Day) {
        let hs = s.history_starts.as_deref().and_then(Day::parse).or_else(|| first_day(cov));
        self.body.append(&flat_strip());
        self.body.append(&label(&format!("Nothing from {} yet", r.phrase(t)), &["stat-h"]));
        let from = hs.map(long_date).unwrap_or_default();
        let own = own_only(&self.app);
        self.body.append(&caption(&before_history_line(cov, own, &from)));
        self.body.append(&caption(&import_state_line(cov, own)));
        let row = hbox(8);
        let all = pill_button("Show all time");
        let this = self.clone();
        all.connect_clicked(move |_| this.set_range(Range::All));
        row.append(&all);
        if let Some(h) = hs {
            let jump = pill_button(&format!("Jump to {}", short_date(h)));
            let this = self.clone();
            jump.connect_clicked(move |_| this.set_range(Range::Custom(h, today())));
            row.append(&jump);
        }
        row.set_halign(gtk::Align::Start);
        row.set_margin_top(8);
        self.body.append(&row);
    }

    fn render_stats(self: &Rc<Self>, s: &Summary, cov: Option<&Coverage>, r: &Range, early: bool, ov: Overlay, t: Day) {
        let app = self.app.clone();
        let wide_feature = Rc::new(Cell::new(false));
        let _ = &wide_feature;
        if early {
            let card = vbox(6);
            card.add_css_class("stat-card");
            let start = cov.and_then(|c| c.first_play_day.as_deref()).and_then(Day::parse).or_else(|| s.history_starts.as_deref().and_then(Day::parse));
            let title = start.map(|d| format!("Your history starts on {}", short_date(d))).unwrap_or_else(|| "Your history just started".into());
            card.append(&label(&title, &["stat-name"]));
            let own = own_only(&app);
            if let Some(l) = early_line(cov, own) {
                card.append(&caption(l));
            }
            card.append(&caption(&import_state_line(cov, own)));
            self.body.append(&card);
        }

        // hero
        let hero = vbox(4);
        let ms = s.totals.ms + ov.ms;
        let plays_n = s.totals.plays + ov.plays;
        hero.append(&label("Listening time", &["stat-sub"]));
        hero.append(&label(&fmt_duration_ms(ms), &["stat-hero", "stat-num"]));
        if !early {
            if let Some(d) = &s.deltas {
                let line = comparison_line(Some((d.ms.change, d.ms.pct)), &s.from, &s.to);
                if let Some(l) = line {
                    let c = if d.ms.change.abs() < 30_000.0 { tok::text_secondary() } else if d.ms.change > 0.0 { tok::accent() } else { tok::text_secondary() };
                    let lab = label(&l, &["stat-compare"]);
                    let _ = c;
                    hero.append(&lab);
                }
            }
        }
        let mut facts = vec![fmt_plays(plays_n), format!("{} artists", group(s.totals.artists))];
        if !early && s.streaks.current > 0 {
            facts.push(format!("{} day streak", s.streaks.current));
        }
        let f = label(&facts.join("  \u{00b7}  "), &["stat-sub", "stat-num"]);
        f.set_wrap(true);
        hero.append(&f);

        // the activity chart
        let act = vbox(8);
        act.append(&heading("Activity"));
        let n = s.activity.series.len();
        let vals: Vec<f64> = s.activity.series.iter().map(|b| b.minutes).collect();
        let labels: Vec<Option<String>> = s.activity.series.iter().enumerate().map(|(i, b)| activity_label(&s.activity.granularity, &normalize_bucket_key(&b.key), i, n)).collect();
        let a = area(150, move |cr, w, h| ch::activity(cr, w, h, &vals, &labels));
        a.set_tooltip_text(Some("Minutes listened, peak in gold"));
        act.append(&a);
        let feature = hbox(32);
        feature.set_homogeneous(false);
        *self.feature.borrow_mut() = Some((feature.clone(), vec![hero.clone().upcast(), act.clone().upcast()]));
        self.body.append(&feature);

        let mut secs: Vec<(gtk::Widget, f64)> = Vec::new();
        let top5 = |kind: &'static str, title: &str, items: &[Item], range: Range| -> Option<(gtk::Widget, f64)> {
            if items.is_empty() {
                return None;
            }
            let b = vbox(6);
            let head = hbox(8);
            let h = heading(title);
            h.set_hexpand(true);
            head.append(&h);
            let see = gtk::Button::with_label("See all");
            see.add_css_class("line-btn");
            see.set_valign(gtk::Align::Center);
            let a2 = app.clone();
            see.connect_clicked(move |_| a2.push(&stats_top::top_page(&a2, kind, range)));
            head.append(&see);
            b.append(&head);
            let first = items.first().map(|i| i.plays).unwrap_or(0.0);
            let has_prev = s.deltas.is_some();
            let rows = row_group();
            for (i, it) in items.iter().take(5).enumerate() {
                let change = rank_change(it.rank.or(Some(i as i64 + 1)), it.previous_rank, has_prev);
                rows.append(&item_row(&app, kind, it, RowOpts { rank: i + 1, first: Some(first), by_time: false, change }));
            }
            b.append(&rows);
            Some((b.upcast(), 40.0 + 56.0 * items.len().min(5) as f64))
        };
        let rr = *r;
        secs.extend(top5("artists", "Top artists", &s.top_artists, rr));
        secs.extend(top5("songs", "Top songs", &s.top_songs, rr));
        secs.extend(top5("albums", "Top albums", &s.top_albums, rr));

        if !s.top_genres.is_empty() {
            let b = vbox(8);
            let head = hbox(8);
            let h = heading("Top genres");
            h.set_hexpand(true);
            head.append(&h);
            let see = gtk::Button::with_label("See all");
            see.add_css_class("line-btn");
            see.set_valign(gtk::Align::Center);
            let (a2, rr) = (app.clone(), *r);
            see.connect_clicked(move |_| a2.push(&stats_top::top_page(&a2, "genres", rr)));
            head.append(&see);
            b.append(&head);
            let first = s.top_genres.first().map(|g| g.share).unwrap_or(0.0);
            let rows = row_group();
            for g in s.top_genres.iter().take(5) {
                let row = hbox(10);
                row.add_css_class("kv-row");
                let name = ellipsized(&g.display(), &["stat-name"]);
                name.set_width_chars(1);
                name.set_hexpand(true);
                let pct = label(&format!("{}%", (g.share * 100.0).round() as i64), &["stat-num", "stat-sub"]);
                let v = vbox(4);
                let top = hbox(8);
                top.append(&name);
                top.append(&pct);
                v.append(&top);
                let f = bar_fraction(g.share, first);
                v.append(&area(6, move |cr, w, h| ch::bar(cr, w, h, f, tok::accent())));
                v.set_hexpand(true);
                row.append(&v);
                rows.append(&row);
            }
            b.append(&rows);
            secs.push((b.upcast(), 60.0 + 44.0 * s.top_genres.len().min(5) as f64));
        }

        if !early {
            let has_clock = s.clock.grid.iter().flatten().any(|v| *v > 0.0);
            if has_clock {
                let b = vbox(8);
                b.append(&heading("Listening clock"));
                let grid = s.clock.grid.clone();
                let a = area(170, move |cr, w, h| ch::clock(cr, w, h, &grid));
                b.append(&a);
                let mut parts = Vec::new();
                if let Some(h) = s.clock.busiest_hour {
                    parts.push(format!("Busiest hour: {}", hour_name(h)));
                }
                if let Some(d) = s.clock.busiest_weekday {
                    if let Some(n) = WEEKDAYS.get(d as usize) {
                        parts.push(format!("busiest day: {n}"));
                    }
                }
                if !parts.is_empty() {
                    b.append(&caption(&parts.join(", ")));
                }
                secs.push((b.upcast(), 250.0));
            }
        }

        if !s.decades.decades.is_empty() {
            let b = vbox(8);
            b.append(&heading("Decades"));
            let first = s.decades.decades.iter().map(|d| d.share).fold(0.0, f64::max);
            for d in &s.decades.decades {
                let row = hbox(10);
                let l = label(&format!("{}s", d.decade), &["stat-num", "stat-sub"]);
                l.set_width_chars(6);
                row.append(&l);
                let f = bar_fraction(d.share, first);
                let bar = area(8, move |cr, w, h| ch::bar(cr, w, h, f, tok::accent()));
                bar.set_valign(gtk::Align::Center);
                row.append(&bar);
                let p = label(&format!("{}%", (d.share * 100.0).round() as i64), &["stat-num", "stat-sub"]);
                p.set_width_chars(4);
                p.set_xalign(1.0);
                row.append(&p);
                b.append(&row);
            }
            if let Some(y) = s.decades.top_year {
                b.append(&caption(&format!("Most played year: {y}")));
            }
            secs.push((b.upcast(), 60.0 + 30.0 * s.decades.decades.len() as f64));
        }

        if !early {
            // records and streaks
            let mut lines: Vec<(String, String)> = Vec::new();
            if s.streaks.current > 0 {
                lines.push(("Current streak".into(), format!("{} days", s.streaks.current)));
            }
            if s.streaks.longest > 0 {
                let span = match (&s.streaks.longest_from, &s.streaks.longest_to) {
                    (Some(a), Some(b)) => format!(" ({})", date_span(a, b)),
                    _ => String::new(),
                };
                lines.push(("Longest streak".into(), format!("{} days{span}", s.streaks.longest)));
            }
            if let Some(d) = &s.records.biggest_day {
                lines.push(("Biggest day".into(), format!("{}, {}", fmt_minutes(d.minutes), Day::parse(&d.day).map(short_date).unwrap_or_default())));
            }
            if let Some(d) = &s.records.most_plays_day {
                lines.push(("Most plays in a day".into(), format!("{}, {}", group(d.plays), Day::parse(&d.day).map(short_date).unwrap_or_default())));
            }
            if let Some(d) = &s.records.latest_night {
                lines.push(("Latest night".into(), latest_night(&d.time, &d.day)));
            }
            if let Some(d) = &s.records.most_replayed {
                lines.push(("Most replayed".into(), format!("{} by {}, {} plays in a day", d.title, d.artist, group(d.plays))));
            }
            if !lines.is_empty() {
                let b = vbox(8);
                b.append(&heading("Records and streaks"));
                let rows = row_group();
                for (k, v) in &lines {
                    rows.append(&kv_row(k, v));
                }
                b.append(&rows);
                secs.push((b.upcast(), 50.0 + 44.0 * lines.len() as f64));
            }
            if let Some(n) = s.new_to_you.as_ref().filter(|n| n.count > 0.0) {
                let b = vbox(6);
                b.append(&heading("New to you"));
                b.append(&caption(&format!("{} {} you had not played before", group(n.count), if n.count == 1.0 { "artist" } else { "artists" })));
                let rows = row_group();
                for (i, it) in n.artists.iter().take(5).enumerate() {
                    let mut row_item = it.clone();
                    row_item.ms = 0.0;
                    let w = item_row(&app, "artists", &row_item, RowOpts { rank: i + 1, first: None, by_time: false, change: None });
                    rows.append(&w);
                }
                b.append(&rows);
                secs.push((b.upcast(), 80.0 + 56.0 * n.artists.len().min(5) as f64));
            }
        }

        if !s.on_repeat.is_empty() {
            let b = vbox(6);
            b.append(&heading("On repeat"));
            b.append(&caption("Songs you keep coming back to"));
            let rows = row_group();
            for (i, it) in s.on_repeat.iter().take(5).enumerate() {
                let mut x = Item { id: it.id, title: Some(it.title.clone()), artist: Some(it.artist.clone()), plays: it.plays, nd_song_id: it.nd_song_id.clone(), in_library: it.nd_song_id.is_some(), ..Default::default() };
                x.nd_album_id = None;
                let row = repeat_row(&it.title, &it.artist, it.plays, i + 1);
                let _ = &x;
                rows.append(&row);
            }
            b.append(&rows);
            secs.push((b.upcast(), 80.0 + 48.0 * s.on_repeat.len().min(5) as f64));
        }

        if let Some(sk) = s.skips.as_ref().filter(|k| k.started > 0.0) {
            let b = vbox(6);
            b.append(&heading("Skips"));
            b.append(&label(&format!("You finished {}% of what you started", (sk.finished_share * 100.0).round() as i64), &["stat-name"]));
            b.append(&caption(&format!("{} started, {} finished, {} skipped", group(sk.started), group(sk.finished), group(sk.skipped))));
            let rows = row_group();
            for it in sk.most_skipped.iter().take(3) {
                rows.append(&kv_row(&format!("{} \u{2013} {}", it.title, it.artist), &format!("skipped {} of {}", group(it.skipped), group(it.started))));
            }
            rows.set_visible(!sk.most_skipped.is_empty());
            b.append(&rows);
            secs.push((b.upcast(), 90.0 + 40.0 * sk.most_skipped.len().min(3) as f64));
        }

        if let Some(h) = s.how_you_listen.as_ref().filter(|h| h.plays > 0.0) {
            let b = vbox(6);
            b.append(&heading("How you listen"));
            let rows = row_group();
            rows.append(&kv_row("Shuffle", &format!("{}% of plays", (h.shuffle_share * 100.0).round() as i64)));
            rows.append(&kv_row("Offline", &format!("{}% of plays", (h.offline_share * 100.0).round() as i64)));
            for d in h.device.iter().take(3) {
                rows.append(&kv_row(&d.name, &format!("{}%", (d.share * 100.0).round() as i64)));
            }
            for c in h.context.iter().take(3) {
                rows.append(&kv_row(&format!("From {}", c.name), &format!("{}%", (c.share * 100.0).round() as i64)));
            }
            b.append(&rows);
            secs.push((b.upcast(), 60.0 + 36.0 * (2 + h.device.len().min(3) + h.context.len().min(3)) as f64));
        }

        *self.sections.borrow_mut() = secs;

        // after the grid: Wrapped years (or the one early line), the monthly recap, the source line
        let tail = vbox(12);
        tail.set_margin_top(8);
        if early {
            tail.append(&caption("Streaks, trends and Wrapped appear once there is a week of listening."));
        } else {
            if let Some((y, m)) = r.is_finished_month(t) {
                let b = pill_button("Monthly recap");
                b.set_halign(gtk::Align::Start);
                let a2 = app.clone();
                b.connect_clicked(move |_| wrapped::open_period(&a2, &format!("{y}-{m:02}")));
                tail.append(&b);
            }
            let list = self.cache.borrow().wrapped_list.clone();
            if let Some(l) = list.filter(|l| l.years.iter().any(|y| y.ready || y.plays > 0.0)) {
                let b = vbox(8);
                b.append(&heading("Wrapped"));
                let flow = gtk::FlowBox::new();
                flow.set_selection_mode(gtk::SelectionMode::None);
                flow.set_max_children_per_line(6);
                flow.set_row_spacing(8);
                flow.set_column_spacing(8);
                for y in l.years.iter().rev().filter(|y| y.plays > 0.0) {
                    let btn = gtk::Button::new();
                    btn.add_css_class("wrapped-year");
                    let v = vbox(2);
                    v.append(&label(&y.year.to_string(), &["stat-name"]));
                    v.append(&label(&if y.ready { fmt_minutes(y.minutes) } else { "Not ready yet".into() }, &["stat-sub"]));
                    btn.set_child(Some(&v));
                    btn.set_sensitive(y.ready);
                    let (a2, yr) = (app.clone(), y.year);
                    btn.connect_clicked(move |_| wrapped::open_period(&a2, &yr.to_string()));
                    flow.append(&btn);
                }
                b.append(&flow);
                tail.append(&b);
            }
        }
        let src = source_line(cov, own_only(&app));
        if !src.is_empty() {
            tail.append(&caption(&src));
        }
        *self.tail.borrow_mut() = Some(tail.clone());
    }

    /// Lay the sections into 3, 2 or 1 columns by the page width (>= 1000, >= 740, else one).
    fn rebuild_grid(self: &Rc<Self>) {
        let w = self.root.width();
        let cols = if w >= 1000 { 3 } else if w >= 740 { 2 } else { 1 };
        self.cols.set(cols);
        if let Some((feature, kids)) = self.feature.borrow().as_ref() {
            for k in kids {
                if k.parent().is_some() {
                    feature.remove(k);
                }
            }
            feature.set_orientation(if cols >= 2 { gtk::Orientation::Horizontal } else { gtk::Orientation::Vertical });
            feature.set_spacing(if cols >= 2 { 32 } else { 20 });
            for (i, k) in kids.iter().enumerate() {
                k.set_hexpand(true);
                k.set_valign(gtk::Align::Start);
                if cols >= 2 && i == 0 {
                    k.set_size_request(260, -1);
                    k.set_hexpand(false);
                }
                feature.append(k);
            }
        }
        if let Some(g) = self.grid.borrow_mut().take() {
            self.body.remove(&g);
        }
        let secs = self.sections.borrow();
        if secs.is_empty() {
            return;
        }
        let grid = hbox(32);
        grid.set_homogeneous(true);
        grid.set_margin_top(12);
        let cols_boxes: Vec<gtk::Box> = (0..cols).map(|_| {
            let c = vbox(28);
            c.set_hexpand(true);
            c.set_valign(gtk::Align::Start);
            c
        }).collect();
        let mut heights = vec![0.0f64; cols as usize];
        for (wid, wt) in secs.iter() {
            if let Some(p) = wid.parent().and_downcast::<gtk::Box>() {
                p.remove(wid);
            }
            let i = heights.iter().enumerate().min_by(|a, b| a.1.partial_cmp(b.1).unwrap()).map(|x| x.0).unwrap_or(0);
            cols_boxes[i].append(wid);
            heights[i] += wt;
        }
        for c in &cols_boxes {
            grid.append(c);
        }
        self.body.append(&grid);
        if let Some(t) = self.tail.borrow().as_ref() {
            if let Some(p) = t.parent().and_downcast::<gtk::Box>() {
                p.remove(t);
            }
            self.body.append(t);
        }
        *self.grid.borrow_mut() = Some(grid);
    }
}

fn flat_strip() -> gtk::DrawingArea {
    area(48, |cr, w, h| {
        let vals = vec![0.0; 24];
        ch::activity(cr, w, h, &vals, &[]);
    })
}

fn hour_name(h: i64) -> String {
    match h {
        0 => "12 AM".into(),
        1..=11 => format!("{h} AM"),
        12 => "12 PM".into(),
        _ => format!("{} PM", h - 12),
    }
}

fn kv_row(k: &str, v: &str) -> gtk::Box {
    let row = hbox(12);
    row.add_css_class("kv-row");
    let kl = ellipsized(k, &["stat-key"]);
    kl.set_hexpand(true);
    kl.set_width_chars(1);
    row.append(&kl);
    let vl = label(v, &["stat-num"]);
    vl.set_wrap(true);
    vl.set_xalign(1.0);
    vl.set_halign(gtk::Align::End);
    vl.set_max_width_chars(34);
    row.append(&vl);
    row
}

fn repeat_row(title: &str, artist: &str, plays: f64, rank: usize) -> gtk::Box {
    let row = hbox(12);
    row.add_css_class("kv-row");
    row.add_css_class("stat-row");
    let r = label(&rank.to_string(), &["stat-rank", "stat-num"]);
    r.set_width_chars(2);
    r.set_xalign(1.0);
    row.append(&r);
    let mid = vbox(2);
    mid.set_hexpand(true);
    let t = ellipsized(title, &["stat-name"]);
    t.set_width_chars(1);
    mid.append(&t);
    let a = ellipsized(artist, &["stat-sub"]);
    a.set_width_chars(1);
    mid.append(&a);
    row.append(&mid);
    let p = label(&fmt_plays(plays), &["stat-num"]);
    row.append(&p);
    row
}

// ---------------------------------------------------------------- the picker

fn picker_content(page: &Rc<Page>, close: Rc<dyn Fn()>) -> gtk::Widget {
    let cov = page.coverage();
    let first = first_day(cov.as_ref());
    let t = today();
    let cur = range_get(&page.app);
    let col = vbox(14);
    col.set_margin_top(14);
    col.set_margin_bottom(14);
    col.set_margin_start(16);
    col.set_margin_end(16);
    col.set_width_request(320);
    if let Some(l) = history_starts_line(first) {
        col.append(&label(&l, &["stat-sub"]));
    }
    let pick = {
        let (page, close) = (page.clone(), close.clone());
        Rc::new(move |r: Range| {
            close();
            page.set_range(r);
        })
    };
    // quick ranges
    col.append(&label("Quick ranges", &["stat-key"]));
    let quick = gtk::FlowBox::new();
    quick.set_selection_mode(gtk::SelectionMode::None);
    quick.set_max_children_per_line(3);
    quick.set_column_spacing(6);
    quick.set_row_spacing(6);
    for (name, r) in [("Last 7 days", Range::Week), ("Last 30 days", Range::Month), ("Last 6 months", Range::SixMonths), ("This year", Range::Ytd), ("All time", Range::All)] {
        let b = gtk::Button::with_label(name);
        b.add_css_class("pill");
        b.add_css_class("pick-btn");
        if cur == r {
            b.add_css_class("suggested-action");
        }
        let pick = pick.clone();
        b.connect_clicked(move |_| pick(r));
        quick.append(&b);
    }
    col.append(&quick);
    // years
    col.append(&label("Year", &["stat-key"]));
    let years = gtk::FlowBox::new();
    years.set_selection_mode(gtk::SelectionMode::None);
    years.set_max_children_per_line(5);
    years.set_column_spacing(6);
    years.set_row_spacing(6);
    let ty = t.parts().0;
    let fy = first.map(|f| f.parts().0).unwrap_or(ty);
    for y in (fy.min(ty)..=ty).rev().take(10) {
        let b = gtk::Button::with_label(&y.to_string());
        b.add_css_class("pill");
        b.add_css_class("pick-btn");
        b.set_sensitive(year_enabled(y, first, t));
        if cur == Range::Year(y) {
            b.add_css_class("suggested-action");
        }
        let pick = pick.clone();
        b.connect_clicked(move |_| pick(Range::Year(y)));
        years.append(&b);
    }
    col.append(&years);
    // months of one year
    let shown_year = Rc::new(Cell::new(match cur {
        Range::MonthOf(y, _) | Range::Year(y) => y,
        _ => ty,
    }));
    let head = hbox(6);
    let prev = icon_button("go-previous-symbolic", "Previous year");
    let next = icon_button("go-next-symbolic", "Next year");
    let ylabel = label(&shown_year.get().to_string(), &["stat-name", "stat-num"]);
    ylabel.set_hexpand(true);
    ylabel.set_xalign(0.5);
    ylabel.set_halign(gtk::Align::Fill);
    head.append(&prev);
    head.append(&ylabel);
    head.append(&next);
    col.append(&label("Month", &["stat-key"]));
    col.append(&head);
    let grid = gtk::Grid::new();
    grid.set_row_spacing(6);
    grid.set_column_spacing(6);
    grid.set_column_homogeneous(true);
    let month_btns: Vec<gtk::Button> = (1..=12u32)
        .map(|m| {
            let b = gtk::Button::with_label(MONTHS_SHORT[m as usize - 1]);
            b.add_css_class("pill");
            b.add_css_class("pick-btn");
            grid.attach(&b, ((m - 1) % 4) as i32, ((m - 1) / 4) as i32, 1, 1);
            b
        })
        .collect();
    let refresh_months = {
        let (shown_year, month_btns, ylabel, prev, next) = (shown_year.clone(), month_btns.clone(), ylabel.clone(), prev.clone(), next.clone());
        Rc::new(move || {
            let y = shown_year.get();
            ylabel.set_text(&y.to_string());
            prev.set_sensitive(first.is_some_and(|f| y > f.parts().0));
            next.set_sensitive(y < ty);
            for (i, b) in month_btns.iter().enumerate() {
                let m = i as u32 + 1;
                b.set_sensitive(month_enabled(y, m, first, t));
                if cur == Range::MonthOf(y, m) {
                    b.add_css_class("suggested-action");
                } else {
                    b.remove_css_class("suggested-action");
                }
            }
        })
    };
    for (i, b) in month_btns.iter().enumerate() {
        let (pick, shown_year) = (pick.clone(), shown_year.clone());
        b.connect_clicked(move |_| pick(Range::MonthOf(shown_year.get(), i as u32 + 1)));
    }
    {
        let (s, f) = (shown_year.clone(), refresh_months.clone());
        prev.connect_clicked(move |_| {
            s.set(s.get() - 1);
            f();
        });
        let (s, f) = (shown_year.clone(), refresh_months.clone());
        next.connect_clicked(move |_| {
            s.set(s.get() + 1);
            f();
        });
    }
    refresh_months();
    col.append(&grid);
    // From / To
    col.append(&label("Custom dates", &["stat-key"]));
    let (def_a, def_b) = cur.bounds(t, first).unwrap_or((t.plus(-29), t));
    let from = Rc::new(Cell::new(def_a.max(first.unwrap_or(def_a))));
    let to = Rc::new(Cell::new(def_b.min(t)));
    let row = hbox(8);
    let mk = |prefix: &'static str, cell: Rc<Cell<Day>>| -> gtk::MenuButton {
        let mb = gtk::MenuButton::new();
        mb.set_hexpand(true);
        let text = move |d: Day| format!("{prefix} {}", short_date_year(d));
        mb.set_label(&text(cell.get()));
        let cal = gtk::Calendar::new();
        let (y, m, d) = cell.get().parts();
        if let Ok(dt) = glib::DateTime::from_local(y, m as i32, d as i32, 0, 0, 0.0) {
            cal.select_day(&dt);
        }
        let (mb2, cell2) = (mb.clone(), cell.clone());
        cal.connect_day_selected(move |c| {
            let d = c.date();
            cell2.set(Day::ymd(d.year(), d.month() as u32, d.day_of_month() as u32));
            mb2.set_label(&text(cell2.get()));
        });
        let pop = gtk::Popover::new();
        pop.set_child(Some(&cal));
        mb.set_popover(Some(&pop));
        mb
    };
    row.append(&mk("From", from.clone()));
    row.append(&mk("To", to.clone()));
    col.append(&row);
    let apply = gtk::Button::with_label("Show these dates");
    apply.add_css_class("suggested-action");
    apply.add_css_class("pill");
    {
        let (pick, from, to, page) = (pick.clone(), from.clone(), to.clone(), page.clone());
        apply.connect_clicked(move |_| {
            let (mut a, b) = (from.get(), to.get().min(today()));
            if let Some(f) = first {
                a = a.max(f);
            }
            if a > b {
                page.app.toast("The first date has to come before the last");
                return;
            }
            pick(Range::Custom(a, b));
        });
    }
    col.append(&apply);
    col.upcast()
}

fn short_date_year(d: Day) -> String {
    long_date(d)
}

fn open_picker_sheet(page: &Rc<Page>) {
    let dlg = adw::Dialog::builder().title("Pick a range").presentation_mode(adw::DialogPresentationMode::BottomSheet).build();
    let d2 = dlg.clone();
    let content = picker_content(page, Rc::new(move || {
        d2.close();
    }));
    let scroller = scrolled(&content);
    scroller.set_propagate_natural_height(true);
    scroller.set_max_content_height(560);
    dlg.set_child(Some(&scroller));
    dlg.present(Some(&page.app.window));
}

// ---------------------------------------------------------------- building the page

fn build_chips(app: &Rc<App>) -> (Chips, Rc<RefCell<Option<Rc<Page>>>>) {
    let slot: Rc<RefCell<Option<Rc<Page>>>> = Rc::new(RefCell::new(None));
    let widget = hbox(8);
    widget.add_css_class("stat-chips");
    let group = adw::ToggleGroup::new();
    for (name, label) in [("7d", "Week"), ("30d", "Month"), ("ytd", "Year"), ("all", "All time")] {
        group.add(adw::Toggle::builder().name(name).label(label).build());
    }
    group.set_can_shrink(false);
    group.add_css_class("library-tabs");
    widget.append(&group);

    let (c1, l1) = cal_content();
    let cal_pop = gtk::MenuButton::new();
    cal_pop.set_child(Some(&c1));
    cal_pop.add_css_class("cal-chip");
    cal_pop.set_tooltip_text(Some("Pick a month, year or dates"));
    let (c2, l2) = cal_content();
    let cal_btn = gtk::Button::new();
    cal_btn.set_child(Some(&c2));
    cal_btn.add_css_class("cal-chip");
    cal_btn.set_tooltip_text(Some("Pick a month, year or dates"));
    widget.append(&cal_pop);
    widget.append(&cal_btn);
    let pill = gtk::Button::with_label("Wrapped");
    pill.add_css_class("wrapped-pill");
    pill.set_visible(false);
    widget.append(&pill);

    {
        let (slot, app) = (slot.clone(), app.clone());
        pill.connect_clicked(move |_| {
            let l = load_cache(&app).wrapped_list;
            if let Some(y) = wrapped_pill_year(today(), l.as_ref()) {
                wrapped::open_period(&app, &y.to_string());
            }
            let _ = &slot;
        });
    }
    (Chips { widget, group, cal_pop, cal_btn, cal_names: vec![l1, l2], pill, syncing: Cell::new(false) }, slot)
}

/// Opens the Stats page on the content stack.
pub fn open(app: &Rc<App>) {
    app.push(&page(app));
}

pub fn page(app: &Rc<App>) -> adw::NavigationPage {
    let (chips, _slot) = build_chips(app);
    let body = vbox(10);
    body.add_css_class("stats-body");
    let mobile_head = hbox(8);
    mobile_head.set_margin_start(16);
    mobile_head.set_margin_end(16);
    mobile_head.set_margin_top(4);
    let root = vbox(0);
    // The chips are wider than a phone: they scroll sideways instead of widening the page.
    let head_scroll = gtk::ScrolledWindow::new();
    head_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    head_scroll.set_child(Some(&mobile_head));
    root.append(&head_scroll);
    let scroller = scrolled(&body);
    root.append(&scroller);
    let cache = load_cache(app);
    let bundle = cache.parsed().map(Rc::new);
    let page = Rc::new(Page {
        app: app.clone(),
        root: root.clone(),
        mobile_head,
        body: body.clone(),
        chips,
        cache: RefCell::new(cache),
        bundle: RefCell::new(bundle),
        loading: Cell::new(false),
        syncs: Cell::new(0),
        cols: Cell::new(0),
        sections: RefCell::new(Vec::new()),
        feature: RefCell::new(None),
        grid: RefCell::new(None),
        tail: RefCell::new(None),
        nav_page: RefCell::new(None),
    });
    // margins follow the class
    let p2 = page.clone();
    shell::watch_class(move |class| {
        if p2.root.root().is_none() && p2.root.parent().is_none() && Rc::strong_count(&p2) <= 1 {
            return false;
        }
        let m = if class.compact_bar() { 16 } else { 24 };
        p2.body.set_margin_start(m);
        p2.body.set_margin_end(m);
        p2.body.set_margin_top(if class.compact_bar() { 8 } else { 18 });
        p2.body.set_margin_bottom(28);
        p2.place_chips(class);
        true
    });
    // range chips
    {
        let p = page.clone();
        page.chips.group.connect_active_notify(move |g| {
            if p.chips.syncing.get() {
                return;
            }
            if let Some(r) = QUICK.get(g.active() as usize) {
                p.set_range(*r);
            }
        });
        let p = page.clone();
        page.chips.cal_btn.connect_clicked(move |_| open_picker_sheet(&p));
        let p = page.clone();
        page.chips.cal_pop.set_create_popup_func(move |mb| {
            let pop = gtk::Popover::new();
            let p2 = p.clone();
            let pop2 = pop.clone();
            pop.set_child(Some(&picker_content(&p2, Rc::new(move || pop2.popdown()))));
            mb.set_popover(Some(&pop));
        });
    }
    // columns follow the page width
    {
        let p = page.clone();
        root.add_tick_callback(move |w, _| {
            let width = w.width();
            let want = if width >= 1000 { 3 } else if width >= 740 { 2 } else { 1 };
            if width > 0 && p.cols.get() != want && !p.sections.borrow().is_empty() {
                p.rebuild_grid();
            }
            glib::ControlFlow::Continue
        });
    }
    let np = nav_page("Stats", &root);
    np.set_tag(Some("stats"));
    *page.nav_page.borrow_mut() = Some(np.downgrade());
    page.sync_chips();
    page.render();
    page.fetch_live_if_needed();
    page.sync();
    let weak = Rc::downgrade(&page);
    WATCHERS.with(|w| {
        w.borrow_mut().push(Rc::new(move || {
            let Some(p) = weak.upgrade().filter(|p| p.is_open()) else { return false };
            p.reload();
            true
        }))
    });
    np
}

// ---------------------------------------------------------------- Home

/// The "Your week" card (and the Wrapped line) for the top of Home. Hidden until the cached bundle has one counted play.
pub fn fill_home_slot(app: &Rc<App>, slot: &gtk::Box) {
    let fill = {
        let (app, slot) = (app.clone(), slot.clone());
        Rc::new(move || {
            while let Some(c) = slot.first_child() {
                slot.remove(&c);
            }
            let cache = load_cache(&app);
            if let Some(w) = week_card(&app, &cache) {
                slot.append(&w);
            }
        })
    };
    fill();
    refresh_home(app, fill.clone(), 0);
    let (app, slot) = (app.clone(), slot.downgrade());
    WATCHERS.with(|w| {
        w.borrow_mut().push(Rc::new(move || {
            if slot.upgrade().is_none_or(|s| s.root().is_none()) {
                return false;
            }
            fill();
            refresh_home(&app, fill.clone(), 0);
            true
        }))
    });
}

/// Refreshes the bundle in the background, at most once a day; tried again soon when that fails.
fn refresh_home(app: &Rc<App>, fill: Rc<dyn Fn()>, failures: usize) {
    let cache = load_cache(app);
    if !cache.background_due(now_secs()) {
        return;
    }
    let (app, src, have) = (app.clone(), source(app), cache.etag());
    let own = src.own_only;
    glib::spawn_future_local(async move {
        let (b, wl) = rt::net(async move {
            let b = src.bundle(have.as_deref()).await;
            let wl = src.wrapped_list().await.ok();
            (b, wl)
        })
        .await;
        notice(&app, &b);
        if app.client.borrow().is_none() || own_only(&app) != own {
            return;
        }
        match b {
            Ok(reply) => {
                let mut c = load_cache(&app);
                c.apply(reply, now_secs());
                if wl.is_some() {
                    c.wrapped_list = wl;
                }
                c.save(&cache_path(own));
                fill();
            }
            Err(e) => {
                let Some(wait) = retry_wait(failures, &e) else { return };
                glib::timeout_future_seconds(wait).await;
                if app.client.borrow().is_some() && own_only(&app) == own {
                    refresh_home(&app, fill, failures + 1);
                }
            }
        }
    });
}

fn week_card(app: &Rc<App>, cache: &StatsCache) -> Option<gtk::Widget> {
    let bundle = cache.parsed()?;
    let all = bundle.ranges.get("all")?;
    if all.totals.plays < 1.0 {
        return None;
    }
    let week = bundle.ranges.get("7d")?;
    let col = vbox(8);
    shell::page_margin(&col);
    col.set_margin_top(12);
    let card = gtk::Button::new();
    card.add_css_class("week-card");
    card.add_css_class("flat");
    let row = hbox(16);
    let left = vbox(3);
    left.set_hexpand(true);
    left.append(&label("Your week", &["stat-sub"]));
    let ms = week.totals.ms + {
        let account = app.client().account_key();
        overlay(&Range::Week, &plays::unsynced_events(&account), today(), None).ms
    };
    left.append(&label(&fmt_duration_ms(ms), &["week-time", "stat-num"]));
    if let Some(a) = week.top_artists.first() {
        let l = ellipsized(&format!("Most played: {}", a.display()), &["stat-sub"]);
        l.set_width_chars(1);
        left.append(&l);
    }
    row.append(&left);
    let vals: Vec<f64> = week.activity.series.iter().map(|b| b.minutes).collect();
    let labels: Vec<Option<String>> = week.activity.series.iter().enumerate().map(|(i, b)| activity_label(&week.activity.granularity, &normalize_bucket_key(&b.key), i, week.activity.series.len())).collect();
    let bars = area(64, move |cr, w, h| ch::activity(cr, w, h, &vals, &labels));
    bars.set_hexpand(false);
    bars.set_size_request(150, 64);
    bars.set_valign(gtk::Align::Center);
    row.append(&bars);
    {
        // The activity bars need 150 px; a narrow window has no room beside the numbers.
        let bars = bars.downgrade();
        shell::watch_class(move |c| match bars.upgrade() {
            Some(b) => {
                b.set_visible(c > super::layout::Class::Phone);
                true
            }
            None => false,
        });
    }
    card.set_child(Some(&row));
    let a2 = app.clone();
    card.connect_clicked(move |_| open(&a2));
    col.append(&card);
    if let Some((year, line)) = wrapped_banner(today(), cache.wrapped_list.as_ref()) {
        let b = gtk::Button::with_label(&line);
        b.add_css_class("line-btn");
        b.add_css_class("wrapped-banner");
        b.set_halign(gtk::Align::Start);
        let a2 = app.clone();
        b.connect_clicked(move |_| wrapped::open_period(&a2, &year.to_string()));
        col.append(&b);
    }
    Some(col.upcast())
}

// ---------------------------------------------------------------- the header icon (mobile)

/// Android's bar-chart glyph, for the icon beside the main menu on Home.
pub fn chart_icon() -> gtk::Image {
    let img = gtk::Image::new();
    img.set_pixel_size(24);
    img.set_paintable(super::tabbar::icon("M5 21V11M12 21V4M19 21V14", tok::text()).as_ref());
    img
}
