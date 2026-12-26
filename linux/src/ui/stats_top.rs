//! Top-list detail pages (one per kind: artists, songs, albums, genres) and the item page (one artist, album or song).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::stats::{self, area, heading, item_row, RowOpts};
use super::stats_charts as ch;
use super::tokens as tok;
use super::widgets::*;
use super::App;
use crate::stats_api::*;
use crate::stats_model::*;
use crate::{config, rt};

const PAGE: u32 = 50;

fn kind_title(kind: &str) -> &'static str {
    match kind {
        "artists" => "Top artists",
        "songs" => "Top songs",
        "albums" => "Top albums",
        _ => "Top genres",
    }
}

struct Top {
    app: Rc<App>,
    kind: &'static str,
    range: Range,
    items: RefCell<Vec<Item>>,
    has_previous: Cell<bool>,
    by_time: Cell<bool>,
    more: Cell<bool>,
    busy: Cell<bool>,
    list: gtk::Box,
    more_btn: gtk::Button,
    status: gtk::Label,
    sort: adw::ToggleGroup,
    syncing: Cell<bool>,
}

impl Top {
    fn bounds(&self) -> (Option<String>, Option<String>) {
        match self.range {
            Range::Custom(a, b) => (Some(a.iso()), Some(b.iso())),
            _ => (None, None),
        }
    }

    fn draw(&self) {
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c);
        }
        let items = self.items.borrow();
        let by_time = self.by_time.get();
        let val = |i: &Item| if by_time { i.ms } else { i.plays };
        let first = items.first().map(val).unwrap_or(0.0);
        for (i, it) in items.iter().enumerate() {
            let change = if by_time { None } else { rank_change(it.rank.or(Some(i as i64 + 1)), it.previous_rank, self.has_previous.get()) };
            self.list.append(&item_row(&self.app, self.kind, it, RowOpts { rank: it.rank.map(|r| r as usize).unwrap_or(i + 1), first: Some(first), by_time, change }));
        }
        self.more_btn.set_visible(self.more.get());
        self.status.set_visible(items.is_empty());
        self.status.set_text(if stats::is_offline() { "This list needs a connection." } else { "Nothing in this range." });
    }

    /// First page of the current sort: the bundle's top 50 for "Plays", else the service.
    fn load_first(self: &Rc<Self>) {
        if !self.by_time.get() {
            let cache = stats::load_cache(&self.app);
            let bundle = cache.parsed();
            if let Some(s) = stats::summary_for(bundle.as_ref(), &self.range) {
                if let Some(t) = &s.top50 {
                    let items = match self.kind {
                        "artists" => t.artists.clone(),
                        "songs" => t.songs.clone(),
                        "albums" => t.albums.clone(),
                        _ => t.genres.clone(),
                    };
                    if !items.is_empty() {
                        self.has_previous.set(s.deltas.is_some());
                        self.more.set(items.len() as u32 >= PAGE);
                        *self.items.borrow_mut() = items;
                        self.draw();
                        return;
                    }
                }
            }
        }
        self.items.borrow_mut().clear();
        self.fetch(0);
    }

    fn fetch(self: &Rc<Self>, offset: u32) {
        if self.busy.replace(true) {
            return;
        }
        self.status.set_text("Loading...");
        self.status.set_visible(self.items.borrow().is_empty());
        let (src, kind, key, (from, to)) = (stats::source(&self.app), self.kind, self.range.key(), self.bounds());
        let sort = if self.by_time.get() { "time" } else { "plays" };
        let this = self.clone();
        glib::spawn_future_local(async move {
            let res = rt::net(async move { src.top(kind, &key, from.as_deref(), to.as_deref(), sort, PAGE, offset).await }).await;
            stats::notice(&this.app, &res);
            this.busy.set(false);
            match res {
                Ok(p) => {
                    stats_online();
                    this.has_previous.set(p.has_previous);
                    this.more.set(p.items.len() as u32 >= PAGE && (offset + p.items.len() as u32) < p.total.max(0) as u32);
                    this.items.borrow_mut().extend(p.items);
                }
                Err(_) => {
                    stats_offline();
                    this.more.set(false);
                    if offset > 0 {
                        this.app.toast("Couldn't load more. Check the connection.");
                    }
                }
            }
            this.draw();
        });
    }
}

fn stats_online() {
    super::stats::set_online(true);
}
fn stats_offline() {
    super::stats::set_online(false);
}

pub fn top_page(app: &Rc<App>, kind: &'static str, range: Range) -> adw::NavigationPage {
    let col = vbox(10);
    let m = if super::shell::current_class().compact_bar() { 16 } else { 24 };
    col.set_margin_start(m);
    col.set_margin_end(m);
    col.set_margin_top(16);
    col.set_margin_bottom(28);
    let title = label(kind_title(kind), &["stat-title"]);
    col.append(&title);
    col.append(&label(&range_dates(&range), &["stat-dates"]));
    let sort = adw::ToggleGroup::new();
    sort.add(adw::Toggle::builder().name("plays").label("Plays").build());
    sort.add(adw::Toggle::builder().name("time").label("Time").build());
    sort.set_active_name(Some("plays"));
    sort.set_can_shrink(false);
    sort.set_halign(gtk::Align::Start);
    sort.add_css_class("library-tabs");
    sort.set_margin_top(4);
    col.append(&sort);
    let list = row_group();
    col.append(&list);
    let status = label("", &["stat-sub"]);
    col.append(&status);
    let more_btn = gtk::Button::with_label("Load more");
    more_btn.add_css_class("pill");
    more_btn.set_halign(gtk::Align::Center);
    more_btn.set_margin_top(8);
    col.append(&more_btn);
    let top = Rc::new(Top {
        app: app.clone(),
        kind,
        range,
        items: RefCell::new(Vec::new()),
        has_previous: Cell::new(false),
        by_time: Cell::new(false),
        more: Cell::new(false),
        busy: Cell::new(false),
        list,
        more_btn: more_btn.clone(),
        status,
        sort: sort.clone(),
        syncing: Cell::new(false),
    });
    // Time order and Load more need the service; offline the Time chip looks disabled.
    let apply_offline_look = {
        let sort = sort.clone();
        move || {
            if stats::is_offline() {
                sort.add_css_class("offline-chip");
            } else {
                sort.remove_css_class("offline-chip");
            }
        }
    };
    apply_offline_look();
    {
        let t = top.clone();
        sort.connect_active_notify(move |g| {
            if t.syncing.get() {
                return;
            }
            let time = g.active_name().as_deref() == Some("time");
            if time && stats::is_offline() {
                t.syncing.set(true);
                t.sort.set_active_name(Some("plays"));
                t.syncing.set(false);
                t.app.toast("Time order needs a connection");
                return;
            }
            t.by_time.set(time);
            t.load_first();
        });
        let t = top.clone();
        more_btn.connect_clicked(move |_| {
            if stats::is_offline() {
                t.app.toast("Loading more needs a connection");
                return;
            }
            let n = t.items.borrow().len() as u32;
            t.fetch(n);
        });
    }
    top.load_first();
    // Probe the service once, so the offline look and the toasts are right when the page was opened from the cache.
    {
        let (src, sort2) = (stats::source(app), sort.clone());
        glib::spawn_future_local(async move {
            let ok = rt::net(async move { src.coverage().await.is_ok() }).await;
            stats::set_online(ok);
            if ok {
                sort2.remove_css_class("offline-chip");
            } else {
                sort2.add_css_class("offline-chip");
            }
        });
    }
    let sc = scrolled(&col);
    let page = nav_page(kind_title(kind), &sc);
    page.set_tag(Some(&format!("stats-top-{kind}")));
    page
}

fn range_dates(r: &Range) -> String {
    let t = stats::today();
    let first = None;
    match r.bounds(t, first) {
        Some((a, b)) if !matches!(r, Range::All) => date_span(&a.iso(), &b.iso()),
        _ => match r {
            Range::Year(y) => format!("Jan 1 to Dec 31, {y}"),
            Range::MonthOf(y, m) => date_span(&Day::ymd(*y, *m, 1).iso(), &Day::ymd(*y, *m, month_days(*y, *m)).iso()),
            Range::Custom(a, b) => date_span(&a.iso(), &b.iso()),
            Range::SixMonths => date_span(&t.plus(-182).iso(), &t.iso()),
            _ => "All time".into(),
        },
    }
}

// ---------------------------------------------------------------- one item

pub fn item_page(app: &Rc<App>, kind: &'static str, id: i64, name: &str) -> adw::NavigationPage {
    let (a, a2) = (app.clone(), app.clone());
    let id = id.to_string();
    let view = loadable(
        app,
        move |_| {
            let (src, id) = (stats::source(&a2), id.clone());
            async move { src.item(kind, &id, "all").await }
        },
        move |d| render_item(&a, kind, d),
    );
    let page = nav_page(name, &view);
    page.set_tag(Some("stats-item"));
    page
}

fn render_item(app: &Rc<App>, kind: &'static str, d: ItemDetail) -> gtk::Widget {
    let col = vbox(14);
    let m = if super::shell::current_class().compact_bar() { 16 } else { 24 };
    col.set_margin_start(m);
    col.set_margin_end(m);
    col.set_margin_top(16);
    col.set_margin_bottom(28);
    col.append(&label(&d.name, &["stat-title"]));
    let mut life = Vec::new();
    if let Some(f) = d.first_play.as_deref().and_then(Day::parse) {
        life.push(format!("First played {}", long_date(f)));
    }
    if let Some(l) = d.last_play.as_deref().and_then(Day::parse) {
        life.push(format!("last played {}", long_date(l)));
    }
    if !life.is_empty() {
        let l = label(&life.join(", "), &["stat-sub"]);
        l.set_wrap(true);
        col.append(&l);
    }
    col.append(&label(&fmt_duration_ms(d.ms_all_time), &["stat-hero", "stat-num"]));
    col.append(&label(&format!("{} all time", fmt_plays(d.plays_all_time)), &["stat-sub"]));
    if !d.by_month.is_empty() {
        col.append(&heading("Minutes by month"));
        let vals: Vec<f64> = d.by_month.iter().map(|m| m.minutes).collect();
        let n = vals.len();
        let labels: Vec<Option<String>> = d.by_month.iter().enumerate().map(|(i, m)| activity_label("month", &normalize_bucket_key(&m.month), i, n)).collect();
        col.append(&area(130, move |cr, w, h| ch::activity(cr, w, h, &vals, &labels)));
    }
    if !d.top_songs.is_empty() {
        col.append(&heading("Top songs"));
        let first = d.top_songs.first().map(|s| s.plays).unwrap_or(0.0);
        for (i, s) in d.top_songs.iter().enumerate() {
            let mut s = s.clone();
            s.in_library = s.nd_song_id.is_some();
            col.append(&item_row(app, "songs", &s, RowOpts { rank: i + 1, first: Some(first), by_time: false, change: None }));
        }
    }
    let ranked: Vec<&RankYear> = d.rank_history.iter().filter(|r| r.rank.is_some()).collect();
    if !ranked.is_empty() {
        col.append(&heading(&format!("Rank by year ({})", match kind { "song" => "songs", "album" => "albums", _ => "artists" })));
        for r in ranked {
            let row = hbox(12);
            let y = label(&r.year.to_string(), &["stat-num", "stat-key"]);
            y.set_hexpand(true);
            row.append(&y);
            row.append(&label(&format!("#{}", r.rank.unwrap_or(0)), &["stat-num"]));
            col.append(&row);
        }
    }
    let _ = (tok::accent(), config::config_path);
    scrolled(&col).upcast()
}
