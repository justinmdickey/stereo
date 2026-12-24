//! Requests: the Search section "Not in your library", the artist preview page, the add dialog, the Requests page,
//! the Home row and the ready alerts. Contract and wording: docs/design.md, "Requests (shared)"; the logic is in
//! `crate::requests` (pure, tested).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gio, glib};

use super::widgets::*;
use super::App;
use crate::art;
use crate::discover;
use crate::player::{Source, Track};
use crate::radio_api::RadioApi;
use crate::requests::{self as rq, Have, Monitor, Status, Tab};
use crate::rt;

fn api_for(app: &Rc<App>) -> RadioApi {
    RadioApi::new(&app.config.borrow().radio_url(), app.client())
}

// ---------------------------------------------------------------- can the server request?

thread_local! {
    static CAN: Cell<Option<(bool, Instant)>> = const { Cell::new(None) };
}

/// Discover's page said whether Lidarr is set up (it asks the server anyway); remember it.
pub fn set_can(v: bool) {
    CAN.with(|c| c.set(Some((v, Instant::now()))));
}

/// `canRequest` from the server (cached for ten minutes), handed to `done` on the main loop. Not signed in or an
/// unreachable server counts as "no": Requests stays hidden.
pub fn can_request(app: &Rc<App>, done: impl FnOnce(bool) + 'static) {
    if let Some((v, at)) = CAN.with(|c| c.get()) {
        if at.elapsed() < Duration::from_secs(600) {
            return done(v);
        }
    }
    if app.client.borrow().is_none() {
        return done(false);
    }
    let app = app.clone();
    glib::spawn_future_local(async move {
        let api = api_for(&app);
        let v = rt::net(async move { api.discover(false).await }).await.map(|p| p.can_request).unwrap_or(false);
        set_can(v);
        done(v);
    });
}

// ---------------------------------------------------------------- small widgets

fn letter_label(name: &str, side: i32, round: bool) -> gtk::Label {
    let first = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect::<String>()).unwrap_or_else(|| "?".into());
    let l = gtk::Label::new(Some(&first));
    l.add_css_class("dc-letter");
    l.add_css_class(&format!("dc-tint{}", discover::tint_index(name)));
    if round {
        l.add_css_class("dc-round");
    }
    l.set_size_request(side, side);
    let attrs = gtk::pango::AttrList::new();
    attrs.insert(gtk::pango::AttrSize::new_size_absolute((side as f64 * 0.38 * gtk::pango::SCALE as f64) as i32));
    l.set_attributes(Some(&attrs));
    l
}

/// A square (or round) thumbnail: the picture when there is one and it loads, otherwise the tinted letter.
fn thumb(app: &Rc<App>, url: Option<&str>, name: &str, side: i32, round: bool) -> gtk::Widget {
    let letter = letter_label(name, side, round);
    let Some(url) = url.map(str::to_string) else { return letter.upcast() };
    let pic = art::cover_flex();
    pic.set_hexpand(true);
    let frame = art::square_frame(&pic, 0);
    frame.set_size_request(side, side);
    if round {
        pic.add_css_class("dc-photo");
        frame.add_css_class("dc-photo");
    }
    frame.set_hexpand(false);
    pic.set_hexpand(false);
    let stack = gtk::Stack::new();
    stack.set_hexpand(false);
    stack.set_size_request(side, side);
    stack.set_halign(gtk::Align::Start);
    stack.set_valign(gtk::Align::Center);
    stack.add_named(&frame, Some("pic"));
    stack.add_named(&letter, Some("letter"));
    stack.set_visible_child_name("letter");
    let (weak, client) = (stack.downgrade(), app.client());
    glib::spawn_future_local(async move {
        let tex = art::url_texture(&client, &url).await;
        let Some(stack) = weak.upgrade() else { return };
        if let Some(t) = tex {
            art::show_texture(&pic, &t, (side * 2) as u32);
            stack.set_visible_child_name("pic");
        }
    });
    stack.upcast()
}

fn pill(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("rq-pill");
    l.add_css_class(class);
    l.set_valign(gtk::Align::Center);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l.set_max_width_chars(28);
    l
}

fn plus_button(tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name("list-add-symbolic");
    b.add_css_class("tile-request");
    b.set_valign(gtk::Align::Center);
    b.set_tooltip_text(Some(tip));
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}

fn spinner_row(text: &str) -> gtk::Box {
    let b = hbox(10);
    b.set_margin_start(24);
    b.set_margin_top(14);
    b.set_margin_bottom(14);
    b.append(&gtk::Spinner::builder().spinning(true).build());
    b.append(&label(text, &["dim"]));
    b
}

// ---------------------------------------------------------------- Search: "Not in your library"

/// Holds the section under the library results. One slot per Search page: a new query empties it, an answer for an
/// older query is dropped (`Latest`), and a query under two characters never asks the server.
#[derive(Clone)]
pub struct SearchSlot {
    pub slot: gtk::Box,
    latest: Rc<Cell<rq::Latest>>,
    /// The "No results" status the page shows when the library had no hits; hidden while the section has results.
    empty: Rc<RefCell<Option<gtk::Widget>>>,
}

impl SearchSlot {
    pub fn new() -> SearchSlot {
        let slot = vbox(0);
        slot.set_visible(false);
        SearchSlot { slot, latest: Rc::new(Cell::new(rq::Latest::default())), empty: Rc::new(RefCell::new(None)) }
    }

    fn clear(&self) {
        while let Some(c) = self.slot.first_child() {
            self.slot.remove(&c);
        }
        self.slot.set_visible(false);
        if let Some(e) = self.empty.borrow().as_ref() {
            e.set_visible(true);
        }
    }

    /// The page's "No results" status for the current library answer (None when the library had hits).
    pub fn set_empty(&self, w: Option<gtk::Widget>) {
        *self.empty.borrow_mut() = w;
    }

    /// A new query text (trimmed). Cancels whatever was pending.
    pub fn query(&self, app: &Rc<App>, q: &str) {
        let mut l = self.latest.get();
        let my = l.bump();
        self.latest.set(l);
        self.clear();
        let Some(q) = rq::search_query(q) else { return };
        let (this, app) = (self.clone(), app.clone());
        glib::timeout_add_local_once(Duration::from_millis(rq::DEBOUNCE_MS), move || {
            if !this.latest.get().is_current(my) {
                return;
            }
            let app2 = app.clone();
            can_request(&app2, move |can| {
                if !can || !this.latest.get().is_current(my) {
                    return;
                }
                glib::spawn_future_local(async move {
                    let api = api_for(&app);
                    let q2 = q.clone();
                    let res = rt::net(async move { api.requests_search(&q2).await }).await;
                    if !this.latest.get().is_current(my) {
                        return;
                    }
                    this.clear();
                    match res {
                        Ok(s) if s.is_empty() => {}
                        Ok(s) => {
                            if let Some(e) = this.empty.borrow().as_ref() {
                                e.set_visible(false);
                            }
                            this.show(&app, &section(&app, Some(s)))
                        }
                        Err(_) => this.show(&app, &section(&app, None)),
                    }
                });
            });
        });
    }

    fn show(&self, _app: &Rc<App>, w: &gtk::Widget) {
        self.slot.append(w);
        self.slot.set_visible(true);
    }
}

fn section(app: &Rc<App>, found: Option<rq::Search>) -> gtk::Widget {
    let col = vbox(0);
    col.set_margin_bottom(12);
    let head = label(rq::SECTION, &["section-title"]);
    head.set_margin_start(24);
    head.set_margin_top(18);
    head.set_margin_bottom(6);
    col.append(&head);
    match found {
        None => {
            let l = label(rq::SEARCH_FAILED, &["dim"]);
            l.set_margin_start(24);
            l.set_margin_end(24);
            l.set_wrap(true);
            col.append(&l);
        }
        Some(s) => {
            if let Some(m) = &s.message {
                let l = label(m, &["dim", "caption"]);
                l.set_margin_start(24);
                l.set_margin_end(24);
                l.set_wrap(true);
                col.append(&l);
            }
            let list = row_group();
            list.set_margin_start(12);
            list.set_margin_end(12);
            for a in &s.artists {
                list.append(&artist_row(app, a));
            }
            for a in &s.albums {
                list.append(&album_row(app, a));
            }
            col.append(&list);
        }
    }
    let foot = hbox(6);
    foot.set_margin_start(24);
    foot.set_margin_end(24);
    foot.set_margin_top(8);
    foot.append(&label(rq::FOOTNOTE, &["dim", "caption"]));
    let go = gtk::Button::with_label("Requests");
    go.add_css_class("line-btn");
    go.set_tooltip_text(Some("See what you asked for"));
    let app2 = app.clone();
    go.connect_clicked(move |_| open(&app2));
    foot.append(&go);
    col.append(&foot);
    col.upcast()
}

/// A result row: the whole left side opens (artist page, or the add dialog for an album), the right side is the
/// "Requested" pill or the + button.
fn result_row(app: &Rc<App>, cover: gtk::Widget, title: &str, line: &str, have: Have, tip: &str, open: impl Fn() + 'static, add: impl Fn() + 'static) -> gtk::Widget {
    let row = hbox(8);
    let left = gtk::Button::new();
    left.add_css_class("flat");
    left.add_css_class("rq-row-btn");
    left.set_hexpand(true);
    left.set_tooltip_text(Some(tip));
    let inner = hbox(12);
    inner.append(&cover);
    let text = vbox(1);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    text.append(&ellipsized(title, &["card-title"]));
    text.append(&ellipsized(line, &["dim", "caption"]));
    inner.append(&text);
    left.set_child(Some(&inner));
    left.connect_clicked(move |_| open());
    row.append(&left);
    let _ = app;
    if have == Have::Requested {
        row.append(&pill("Requested", "rq-plain"));
    } else {
        let b = plus_button(&format!("Add {title}"));
        b.connect_clicked(move |_| add());
        row.append(&b);
    }
    row.set_margin_end(8);
    row.upcast()
}

fn artist_row(app: &Rc<App>, a: &rq::ArtistHit) -> gtk::Widget {
    let (app1, app2) = (app.clone(), app.clone());
    let (a1, a2) = (a.clone(), a.clone());
    result_row(
        app,
        thumb(app, a.image_url.as_deref(), &a.name, 48, true),
        &a.name,
        &a.line(),
        a.state,
        &format!("Open {}", a.name),
        move || app1.push(&preview_page(&app1, &a1.mbid, &a1.name)),
        move || add_dialog(&app2, AddFor::artist(&a2.mbid, &a2.name), None),
    )
}

fn album_row(app: &Rc<App>, a: &rq::AlbumHit) -> gtk::Widget {
    let (app1, app2) = (app.clone(), app.clone());
    let (a1, a2) = (a.clone(), a.clone());
    let open_artist = move || {
        if a1.artist_mbid.is_empty() {
            add_dialog(&app1, AddFor::album(&a1), None);
        } else {
            app1.push(&preview_page(&app1, &a1.artist_mbid, &a1.artist));
        }
    };
    result_row(
        app,
        thumb(app, a.cover_url.as_deref(), &a.title, 48, false),
        &a.title,
        &a.line(),
        a.state,
        &format!("Open {}", a.title),
        open_artist,
        move || add_dialog(&app2, AddFor::album(&a2), None),
    )
}

// ---------------------------------------------------------------- the artist preview page

pub fn preview_page(app: &Rc<App>, mbid: &str, name: &str) -> adw::NavigationPage {
    let root = vbox(0);
    let stack = gtk::Stack::builder().vexpand(true).hexpand(true).transition_type(gtk::StackTransitionType::None).build();
    let wait = vbox(12);
    wait.set_valign(gtk::Align::Center);
    wait.set_halign(gtk::Align::Center);
    wait.append(&gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build());
    wait.append(&label("Loading...", &["dim"]));
    stack.add_named(&wait, Some("loading"));
    let err = adw::StatusPage::builder().icon_name("dialog-warning-symbolic").title("Couldn't load this artist").vexpand(true).build();
    let retry = gtk::Button::with_label("Try again");
    retry.set_halign(gtk::Align::Center);
    retry.add_css_class("pill");
    err.set_child(Some(&retry));
    stack.add_named(&err, Some("error"));
    root.append(&stack);

    let load: Rc<dyn Fn()> = {
        let (app, stack, mbid) = (app.clone(), stack.clone(), mbid.to_string());
        Rc::new(move || {
            stack.set_visible_child_name("loading");
            let (app, stack, mbid) = (app.clone(), stack.clone(), mbid.clone());
            glib::spawn_future_local(async move {
                let api = api_for(&app);
                let m = mbid.clone();
                match rt::net(async move { api.requests_artist(&m).await }).await {
                    Ok(p) => {
                        if let Some(old) = stack.child_by_name("content") {
                            stack.remove(&old);
                        }
                        let state = Rc::new(RefCell::new(p));
                        let holder = adw::Bin::new();
                        render_preview(&app, &state, &holder);
                        stack.add_named(&holder, Some("content"));
                        stack.set_visible_child_name("content");
                    }
                    Err(_) => stack.set_visible_child_name("error"),
                }
            });
        })
    };
    {
        let load = load.clone();
        retry.connect_clicked(move |_| load());
    }
    load();
    nav_page(name, &root)
}

fn render_preview(app: &Rc<App>, state: &Rc<RefCell<rq::Preview>>, holder: &adw::Bin) {
    let p = state.borrow().clone();
    let col = vbox(0);
    col.set_margin_bottom(24);

    let head = hbox(16);
    super::shell::page_margin(&head);
    head.set_margin_top(18);
    head.set_margin_bottom(8);
    let img = thumb(app, p.artist.image_url.as_deref(), &p.artist.name, 96, true);
    img.set_valign(gtk::Align::Start);
    head.append(&img);
    let info = vbox(4);
    info.set_hexpand(true);
    info.set_valign(gtk::Align::Center);
    let title = label(&p.artist.name, &["title-1", "page-title"]);
    title.set_wrap(true);
    info.append(&title);
    let sub = [p.artist.hint.trim(), p.artist.kind.trim()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>();
    let sub = if sub.len() == 2 && sub[0].to_lowercase().contains(&sub[1].to_lowercase()) { sub[..1].to_vec() } else { sub };
    if !sub.is_empty() {
        let l = label(&sub.join(" · "), &["dim"]);
        l.set_wrap(true);
        info.append(&l);
    }
    // The primary button: Add artist, or the "Requested" pill once it is.
    let action = hbox(0);
    action.set_margin_top(8);
    if p.artist.state == Have::Requested {
        action.append(&pill("Requested", "rq-plain"));
    } else if p.artist.state == Have::None {
        let add = gtk::Button::with_label("Add artist");
        add.add_css_class("suggested-action");
        add.add_css_class("pill");
        let (app2, state2, holder2) = (app.clone(), state.clone(), holder.clone());
        add.connect_clicked(move |_| {
            let (state, holder, app) = (state2.clone(), holder2.clone(), app2.clone());
            let ctx = AddFor::artist(&state.borrow().artist.mbid, &state.borrow().artist.name).with_albums(state.borrow().albums.clone());
            add_dialog(&app2, ctx, Some(Rc::new(move |album: Option<String>| {
                state.borrow_mut().mark_requested(album.as_deref());
                render_preview(&app, &state, &holder);
            })));
        });
        action.append(&add);
    }
    info.append(&action);
    head.append(&info);
    col.append(&head);

    if let Some(m) = &p.message {
        let l = label(m, &["dim", "caption"]);
        super::shell::page_margin(&l);
        l.set_wrap(true);
        col.append(&l);
    }
    if !p.overview.trim().is_empty() {
        col.append(&overview(&p.overview));
    }
    for (name, albums) in p.sections() {
        let h = label(name, &["section-title"]);
        super::shell::page_margin(&h);
        h.set_margin_top(18);
        h.set_margin_bottom(6);
        col.append(&h);
        let list = row_group();
        list.set_margin_start(12);
        list.set_margin_end(12);
        for a in albums {
            list.append(&preview_album_row(app, state, holder, a));
        }
        col.append(&list);
    }
    if p.albums.is_empty() {
        let l = label("No releases listed for this artist.", &["dim"]);
        super::shell::page_margin(&l);
        l.set_margin_top(12);
        col.append(&l);
    }
    holder.set_child(Some(&scrolled(&col)));
}

/// Four lines, expandable.
fn overview(text: &str) -> gtk::Widget {
    let col = vbox(2);
    super::shell::page_margin(&col);
    col.set_margin_top(8);
    let l = label(text.trim(), &[]);
    l.set_wrap(true);
    l.set_lines(4);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    col.append(&l);
    // Short texts have nothing to expand.
    if text.trim().chars().count() > 240 {
        let more = gtk::Button::with_label("More");
        more.add_css_class("line-btn");
        more.set_halign(gtk::Align::Start);
        let (l2, open) = (l.clone(), Cell::new(false));
        more.connect_clicked(move |b| {
            open.set(!open.get());
            l2.set_lines(if open.get() { -1 } else { 4 });
            l2.set_ellipsize(if open.get() { gtk::pango::EllipsizeMode::None } else { gtk::pango::EllipsizeMode::End });
            b.set_label(if open.get() { "Less" } else { "More" });
        });
        col.append(&more);
    }
    col.upcast()
}

fn preview_album_row(app: &Rc<App>, state: &Rc<RefCell<rq::Preview>>, holder: &adw::Bin, a: &rq::PreviewAlbum) -> gtk::Widget {
    let row = hbox(12);
    row.set_margin_top(8);
    row.set_margin_bottom(8);
    row.set_margin_start(14);
    row.set_margin_end(14);
    row.append(&thumb(app, a.cover_url.as_deref(), &a.title, 44, false));
    let text = vbox(1);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    text.append(&ellipsized(&a.title, &["card-title"]));
    if let Some(y) = a.year.filter(|y| *y > 0) {
        text.append(&label(&y.to_string(), &["dim", "caption"]));
    }
    row.append(&text);
    match a.state {
        Have::Library => row.append(&pill("In library", "rq-ready")),
        Have::Requested => row.append(&pill("Requested", "rq-plain")),
        Have::None => {
            let b = plus_button(&format!("Add {}", a.title));
            let (app2, state2, holder2, a2) = (app.clone(), state.clone(), holder.clone(), a.clone());
            b.connect_clicked(move |_| {
                let (state, holder, app, mbid) = (state2.clone(), holder2.clone(), app2.clone(), a2.mbid.clone());
                let ctx = AddFor::artist(&state.borrow().artist.mbid, &state.borrow().artist.name)
                    .with_albums(state.borrow().albums.clone())
                    .just((a2.mbid.clone(), a2.title.clone()));
                add_dialog(&app2, ctx, Some(Rc::new(move |_| {
                    state.borrow_mut().mark_requested(Some(&mbid));
                    render_preview(&app, &state, &holder);
                })));
            });
            row.append(&b);
        }
    }
    row.upcast()
}

// ---------------------------------------------------------------- the add dialog

/// What the dialog adds for: an artist (optionally with one album pre-selected: "Just this album"), or a search album.
#[derive(Clone)]
pub struct AddFor {
    artist_mbid: String,
    artist: String,
    /// The albums the "Pick albums" checklist offers; fetched when missing.
    albums: Option<Vec<rq::PreviewAlbum>>,
    /// (mbid, title) when opened from an album.
    just: Option<(String, String)>,
    /// Set for a search album hit: it goes to `POST /album` (it may have no artist to attach to).
    album_hit: Option<rq::AlbumHit>,
}

impl AddFor {
    pub fn artist(mbid: &str, name: &str) -> AddFor {
        AddFor { artist_mbid: mbid.into(), artist: name.into(), albums: None, just: None, album_hit: None }
    }
    pub fn album(a: &rq::AlbumHit) -> AddFor {
        AddFor { artist_mbid: a.artist_mbid.clone(), artist: a.artist.clone(), albums: None, just: Some((a.mbid.clone(), a.title.clone())), album_hit: Some(a.clone()) }
    }
    fn with_albums(mut self, a: Vec<rq::PreviewAlbum>) -> AddFor {
        self.albums = Some(a);
        self
    }
    fn just(mut self, j: (String, String)) -> AddFor {
        self.just = Some(j);
        self
    }
}

/// `done(Some(album mbid))` after a successful add of one album, `done(None)` after an artist add.
pub fn add_dialog(app: &Rc<App>, ctx: AddFor, done: Option<Rc<dyn Fn(Option<String>)>>) {
    let dlg = adw::Dialog::new();
    dlg.set_title(&format!("Add {}", if ctx.artist.is_empty() { "music" } else { &ctx.artist }));
    dlg.set_content_width(460);
    dlg.set_follows_content_size(true);

    let col = vbox(10);
    col.set_margin_top(16);
    col.set_margin_bottom(16);
    col.set_margin_start(20);
    col.set_margin_end(20);
    col.append(&label(rq::ADD_QUESTION, &["heading"]));

    let from_album = ctx.just.is_some();
    let just_title = ctx.just.as_ref().map(|j| j.1.clone()).unwrap_or_default();
    let choice = Rc::new(Cell::new(Monitor::default_for(from_album)));
    // The artist add choices need an artist to attach to.
    let can_artist = !ctx.artist_mbid.is_empty();
    let first: RefCell<Option<gtk::CheckButton>> = RefCell::new(None);
    let checklist = vbox(2);
    checklist.add_css_class("rq-checklist");
    checklist.set_margin_start(28);
    checklist.set_visible(false);
    let picked: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let add_btn = gtk::Button::with_label(choice.get().button());
    add_btn.add_css_class("suggested-action");
    let pick_albums: Rc<RefCell<Option<Vec<rq::PreviewAlbum>>>> = Rc::new(RefCell::new(ctx.albums.clone()));

    let refresh_btn: Rc<dyn Fn()> = {
        let (choice, picked, add_btn) = (choice.clone(), picked.clone(), add_btn.clone());
        Rc::new(move || {
            add_btn.set_label(choice.get().button());
            add_btn.set_sensitive(rq::can_submit(choice.get(), picked.borrow().len()));
        })
    };

    let fill_checklist: Rc<dyn Fn()> = {
        let (checklist, pick_albums, picked, refresh_btn) = (checklist.clone(), pick_albums.clone(), picked.clone(), refresh_btn.clone());
        Rc::new(move || {
            while let Some(c) = checklist.first_child() {
                checklist.remove(&c);
            }
            let albums = pick_albums.borrow().clone();
            match albums {
                None => checklist.append(&spinner_row("Loading the list...")),
                Some(list) => {
                    let avail: Vec<_> = list.into_iter().filter(|a| a.state == Have::None).collect();
                    if avail.is_empty() {
                        checklist.append(&label("Nothing left to pick.", &["dim"]));
                    }
                    for a in avail {
                        let text = match a.year.filter(|y| *y > 0) {
                            Some(y) => format!("{} ({y})", a.title),
                            None => a.title.clone(),
                        };
                        let cb = gtk::CheckButton::with_label(&text);
                        let (picked, refresh_btn) = (picked.clone(), refresh_btn.clone());
                        let key = (a.mbid.clone(), a.title.clone());
                        cb.connect_toggled(move |b| {
                            let mut p = picked.borrow_mut();
                            p.retain(|x| x.0 != key.0);
                            if b.is_active() {
                                p.push(key.clone());
                            }
                            drop(p);
                            refresh_btn();
                        });
                        checklist.append(&cb);
                    }
                }
            }
        })
    };

    for m in Monitor::choices(from_album).into_iter().filter(|m| can_artist || *m == Monitor::Album) {
        let rb = gtk::CheckButton::new();
        let leader = first.borrow().clone();
        match leader {
            Some(f) => rb.set_group(Some(&f)),
            None => *first.borrow_mut() = Some(rb.clone()),
        }
        rb.set_active(m == choice.get());
        let item = vbox(1);
        item.append(&label(m.title(), &["card-title"]));
        item.append(&label(&m.subtitle(&just_title), &["dim", "caption"]));
        rb.set_child(Some(&item));
        let (choice, checklist_c, fill, refresh_btn, pick_albums, ctx2, app2) = (choice.clone(), checklist.clone(), fill_checklist.clone(), refresh_btn.clone(), pick_albums.clone(), ctx.clone(), app.clone());
        rb.connect_toggled(move |b| {
            if !b.is_active() {
                return;
            }
            choice.set(m);
            checklist_c.set_visible(m == Monitor::Pick);
            if m == Monitor::Pick {
                fill();
                if pick_albums.borrow().is_none() {
                    let (app, pick_albums, fill, mbid) = (app2.clone(), pick_albums.clone(), fill.clone(), ctx2.artist_mbid.clone());
                    glib::spawn_future_local(async move {
                        let api = api_for(&app);
                        let r = rt::net(async move { api.requests_artist(&mbid).await }).await;
                        *pick_albums.borrow_mut() = Some(r.map(|p| p.albums).unwrap_or_default());
                        fill();
                    });
                }
            }
            refresh_btn();
        });
        col.append(&rb);
        if m == Monitor::Pick {
            col.append(&checklist);
        }
    }

    // More options: collapsed, "using your Lidarr defaults"; the pickers come from /options.
    let chosen: Rc<RefCell<rq::Chosen>> = Rc::new(RefCell::new(rq::Chosen::default()));
    let opts_list = gtk::ListBox::new();
    opts_list.add_css_class("boxed-list");
    opts_list.set_selection_mode(gtk::SelectionMode::None);
    opts_list.set_margin_top(6);
    let expander = adw::ExpanderRow::builder().title(rq::MORE_OPTIONS).subtitle(rq::DEFAULTS_LINE).build();
    opts_list.append(&expander);
    let loading = adw::ActionRow::builder().title("Loading...").build();
    expander.add_row(&loading);
    {
        let (app, expander, loading, chosen) = (app.clone(), expander.clone(), loading.clone(), chosen.clone());
        glib::spawn_future_local(async move {
            let api = api_for(&app);
            let r = rt::net(async move { api.requests_options().await }).await;
            expander.remove(&loading);
            let Ok(o) = r else {
                expander.add_row(&adw::ActionRow::builder().title("Couldn't load the options").build());
                return;
            };
            let (fi, qi, mi) = o.default_indexes();
            let combo = |title: &str, names: Vec<String>, at: usize| {
                let c = adw::ComboRow::builder().title(title).model(&gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>())).build();
                c.set_selected(at as u32);
                expander.add_row(&c);
                c
            };
            let folders = combo("Folder", o.root_folders.iter().map(|f| if f.name.is_empty() { f.path.clone() } else { f.name.clone() }).collect(), fi);
            let quality = combo("Quality", o.quality_profiles.iter().map(|p| p.name.clone()).collect(), qi);
            let meta = combo("Metadata", o.metadata_profiles.iter().map(|p| p.name.clone()).collect(), mi);
            // Only what the user changed is sent; the rest stays Lidarr's default.
            let o = Rc::new(o);
            {
                let (chosen, o) = (chosen.clone(), o.clone());
                folders.connect_selected_notify(move |c| {
                    if (c.selected() as usize) != fi {
                        chosen.borrow_mut().root_folder_path = o.root_folders.get(c.selected() as usize).map(|f| f.path.clone());
                    } else {
                        chosen.borrow_mut().root_folder_path = None;
                    }
                });
            }
            {
                let (chosen, o) = (chosen.clone(), o.clone());
                quality.connect_selected_notify(move |c| {
                    chosen.borrow_mut().quality_profile_id = if (c.selected() as usize) != qi { o.quality_profiles.get(c.selected() as usize).map(|p| p.id) } else { None };
                });
            }
            {
                let (chosen, o) = (chosen.clone(), o.clone());
                meta.connect_selected_notify(move |c| {
                    chosen.borrow_mut().metadata_profile_id = if (c.selected() as usize) != mi { o.metadata_profiles.get(c.selected() as usize).map(|p| p.id) } else { None };
                });
            }
        });
    }
    col.append(&opts_list);

    let buttons = hbox(8);
    buttons.set_halign(gtk::Align::End);
    buttons.set_margin_top(10);
    let cancel = gtk::Button::with_label("Cancel");
    {
        let dlg = dlg.clone();
        cancel.connect_clicked(move |_| {
            dlg.close();
        });
    }
    buttons.append(&cancel);
    buttons.append(&add_btn);
    col.append(&buttons);

    {
        let (app, dlg, choice, picked, chosen, ctx, add_btn, cancel) = (app.clone(), dlg.clone(), choice.clone(), picked.clone(), chosen.clone(), ctx.clone(), add_btn.clone(), cancel.clone());
        add_btn.clone().connect_clicked(move |b| {
            let monitor = choice.get();
            let opts = chosen.borrow().clone();
            let (body, is_album) = match (&ctx.album_hit, monitor) {
                (Some(h), Monitor::Album) => (rq::album_body(&h.mbid, &h.title, &h.artist, &h.artist_mbid, &opts), true),
                _ => {
                    let sel: Vec<(String, String)> = match monitor {
                        Monitor::Pick => picked.borrow().clone(),
                        Monitor::Album => ctx.just.iter().cloned().collect(),
                        _ => vec![],
                    };
                    (rq::artist_body(&ctx.artist_mbid, &ctx.artist, monitor, &sel, &opts), false)
                }
            };
            b.set_sensitive(false);
            cancel.set_sensitive(false);
            b.set_child(Some(&gtk::Spinner::builder().spinning(true).build()));
            let name = match (&ctx.just, monitor) {
                (Some((_, t)), Monitor::Album) => t.clone(),
                _ => ctx.artist.clone(),
            };
            let one = ctx.just.as_ref().filter(|_| monitor == Monitor::Album).map(|j| j.0.clone());
            let (app, dlg, b, cancel, done) = (app.clone(), dlg.clone(), b.clone(), cancel.clone(), done.clone());
            glib::spawn_future_local(async move {
                let api = api_for(&app);
                let res = rt::net(async move { if is_album { api.requests_add_album(&body).await } else { api.requests_add_artist(&body).await } }).await;
                match res {
                    Ok(()) => {
                        dlg.close();
                        app.toast(&rq::requested_toast(&name));
                        if let Some(d) = done {
                            d(one);
                        }
                    }
                    Err(e) => {
                        b.set_child(None::<&gtk::Widget>);
                        b.set_label(monitor.button());
                        b.set_sensitive(true);
                        cancel.set_sensitive(true);
                        app.toast(rq::request_error(&e.to_string()));
                    }
                }
            });
        });
    }

    dlg.set_child(Some(&scrolled_dialog(&col)));
    refresh_btn();
    dlg.present(Some(&app.window));
}

fn scrolled_dialog(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let s = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(620).child(child).build();
    s
}

// ---------------------------------------------------------------- the Requests page

pub fn open(app: &Rc<App>) {
    app.push(&page(app));
}

struct View {
    list: Option<rq::List>,
    tab: Tab,
    first: bool,
    /// Bumped by every load; an answer for an older load is dropped.
    job: u32,
}

pub fn page(app: &Rc<App>) -> adw::NavigationPage {
    let root = vbox(0);
    let head = hbox(8);
    super::shell::page_margin(&head);
    head.set_margin_top(18);
    head.set_margin_bottom(6);
    let title = label("Requests", &["title-1", "page-title"]);
    title.set_hexpand(true);
    head.append(&title);
    let refresh = icon_button("view-refresh-symbolic", "Refresh");
    refresh.set_valign(gtk::Align::Center);
    head.append(&refresh);
    root.append(&head);

    let banner = label("", &["dim", "caption"]);
    banner.set_wrap(true);
    super::shell::page_margin(&banner);
    banner.set_visible(false);
    root.append(&banner);

    // The filter chips.
    let chips = hbox(6);
    super::shell::page_margin(&chips);
    chips.set_margin_top(6);
    chips.set_margin_bottom(8);
    let mut chip_btns: Vec<(Tab, gtk::ToggleButton)> = Vec::new();
    for t in Tab::ALL {
        let b = gtk::ToggleButton::with_label(t.title());
        b.add_css_class("rq-chip");
        if let Some((_, first)) = chip_btns.first() {
            b.set_group(Some(first));
        }
        chip_btns.push((t, b.clone()));
        chips.append(&b);
    }
    root.append(&chips);

    let stack = gtk::Stack::builder().vexpand(true).hexpand(true).transition_type(gtk::StackTransitionType::None).build();
    let wait = vbox(12);
    wait.set_valign(gtk::Align::Center);
    wait.set_halign(gtk::Align::Center);
    wait.append(&gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build());
    wait.append(&label("Loading...", &["dim"]));
    stack.add_named(&wait, Some("loading"));
    stack.add_named(&empty_status("folder-music-symbolic", "Nothing requested yet", rq::EMPTY.trim_start_matches("Nothing requested yet. ")), Some("empty"));
    let err = adw::StatusPage::builder().icon_name("dialog-warning-symbolic").title(rq::LOAD_FAILED).vexpand(true).build();
    let retry = gtk::Button::with_label("Try again");
    retry.set_halign(gtk::Align::Center);
    retry.add_css_class("pill");
    err.set_child(Some(&retry));
    stack.add_named(&err, Some("error"));
    let body = adw::Bin::new();
    stack.add_named(&body, Some("content"));
    root.append(&stack);
    chips.set_visible(false);

    let view = Rc::new(RefCell::new(View { list: None, tab: Tab::Active, first: true, job: 0 }));

    // Repaint the list for the current tab from `view.list`.
    let paint: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let load: Rc<dyn Fn(bool)> = {
        let (app, view, stack, banner, chips, paint, refresh) = (app.clone(), view.clone(), stack.clone(), banner.clone(), chips.clone(), paint.clone(), refresh.clone());
        Rc::new(move |quiet: bool| {
            let n = {
                let mut v = view.borrow_mut();
                v.job += 1;
                v.job
            };
            if !quiet && view.borrow().list.is_none() {
                stack.set_visible_child_name("loading");
            }
            refresh.set_sensitive(false);
            let (app, view, stack, banner, chips, paint, refresh) = (app.clone(), view.clone(), stack.clone(), banner.clone(), chips.clone(), paint.clone(), refresh.clone());
            glib::spawn_future_local(async move {
                let api = api_for(&app);
                let res = rt::net(async move { api.requests_list().await }).await;
                if view.borrow().job != n {
                    return;
                }
                refresh.set_sensitive(true);
                match res {
                    Ok(l) => {
                        banner.set_text(l.message.as_deref().unwrap_or(""));
                        banner.set_visible(l.message.is_some());
                        chips.set_visible(!l.items.is_empty());
                        {
                            let mut v = view.borrow_mut();
                            if v.first {
                                v.tab = Tab::first_for(&l);
                                v.first = false;
                            }
                            v.list = Some(l);
                        }
                        if let Some(p) = paint.borrow().clone() {
                            p();
                        }
                    }
                    Err(_) => {
                        if view.borrow().list.is_none() {
                            stack.set_visible_child_name("error");
                        } else {
                            app.toast(rq::LOAD_FAILED);
                        }
                    }
                }
            });
        })
    };

    {
        let (app, view, stack, body, chip_btns2, load2, paint_cell) = (app.clone(), view.clone(), stack.clone(), body.clone(), chip_btns.clone(), load.clone(), paint.clone());
        let p: Rc<dyn Fn()> = Rc::new(move || {
            let (list, tab) = {
                let v = view.borrow();
                (v.list.clone(), v.tab)
            };
            let Some(list) = list else { return };
            for (t, b) in &chip_btns2 {
                if *t == tab && !b.is_active() {
                    b.set_active(true);
                }
            }
            if list.items.is_empty() {
                stack.set_visible_child_name("empty");
                return;
            }
            body.set_child(Some(&list_view(&app, &list, tab, &load2)));
            stack.set_visible_child_name("content");
        });
        *paint_cell.borrow_mut() = Some(p);
    }
    for (t, b) in &chip_btns {
        let (view, paint, t) = (view.clone(), paint.clone(), *t);
        b.connect_toggled(move |b| {
            if !b.is_active() || view.borrow().tab == t {
                return;
            }
            view.borrow_mut().tab = t;
            if let Some(p) = paint.borrow().clone() {
                p();
            }
        });
    }
    {
        let load = load.clone();
        refresh.connect_clicked(move |_| load(false));
    }
    {
        let load = load.clone();
        retry.connect_clicked(move |_| load(false));
    }
    // Every 10 s while this page is on screen and anything is active.
    {
        let (weak, view, load) = (root.downgrade(), view.clone(), load.clone());
        glib::timeout_add_seconds_local(rq::REFRESH_SECS, move || {
            let Some(root) = weak.upgrade() else { return glib::ControlFlow::Break };
            if root.is_mapped() && view.borrow().list.as_ref().is_some_and(|l| l.any_active()) {
                load(true);
            }
            glib::ControlFlow::Continue
        });
    }
    load(false);
    nav_page("Requests", &root)
}

/// The rows of one tab, a footer, and the empty line of a tab with nothing in it.
fn list_view(app: &Rc<App>, list: &rq::List, tab: Tab, load: &Rc<dyn Fn(bool)>) -> gtk::Widget {
    let col = vbox(0);
    col.set_margin_bottom(24);
    let rows = list.tab(tab);
    let box_ = if rows.is_empty() { vbox(0) } else { row_group() };
    super::shell::page_margin(&box_);
    if rows.is_empty() {
        let l = label("Nothing here.", &["dim"]);
        l.set_margin_top(12);
        box_.append(&l);
    }
    for it in rows {
        box_.append(&request_row(app, it, load));
    }
    col.append(&box_);
    let foot = label(rq::LIST_FOOTER, &["dim", "caption"]);
    foot.set_wrap(true);
    super::shell::page_margin(&foot);
    foot.set_margin_top(14);
    col.append(&foot);
    scrolled(&col).upcast()
}

fn request_row(app: &Rc<App>, it: &rq::ReqItem, load: &Rc<dyn Fn(bool)>) -> gtk::Widget {
    let row = hbox(12);
    row.add_css_class("rq-row");
    let open_id = it.open_album().map(str::to_string);
    // The cover and the two lines are one button: a ready row opens its album.
    let main = gtk::Button::new();
    main.add_css_class("flat");
    main.add_css_class("rq-row-btn");
    main.set_hexpand(true);
    let inner = hbox(12);
    inner.append(&thumb(app, it.cover_url.as_deref(), &it.name, 48, it.is_artist()));
    let text = vbox(1);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    text.append(&ellipsized(&it.name, &["card-title"]));
    text.append(&ellipsized(&it.subtitle(), &["dim", "caption"]));
    inner.append(&text);
    main.set_child(Some(&inner));
    match &open_id {
        Some(id) => {
            main.set_tooltip_text(Some(&format!("Open {}", it.name)));
            let (app, id) = (app.clone(), id.clone());
            inner.append(&chevron());
            main.connect_clicked(move |_| app.go_album(&id));
        }
        None => main.set_focus_on_click(false),
    }
    row.append(&main);

    // The status pill, with the thin bar under it while downloading.
    let st = vbox(4);
    st.set_valign(gtk::Align::Center);
    st.set_halign(gtk::Align::End);
    st.append(&pill(&it.status_text, it.status.pill_class()));
    if let Some(f) = it.bar() {
        let bar = gtk::ProgressBar::new();
        bar.add_css_class("rq-bar");
        bar.set_fraction(f);
        st.append(&bar);
    }
    row.append(&st);

    if it.can_retry {
        let b = gtk::Button::with_label("Retry");
        b.set_valign(gtk::Align::Center);
        let (app, id, load) = (app.clone(), it.id.clone(), load.clone());
        b.connect_clicked(move |b| {
            b.set_sensitive(false);
            let (app, id, load, b) = (app.clone(), id.clone(), load.clone(), b.clone());
            glib::spawn_future_local(async move {
                let api = api_for(&app);
                match rt::net(async move { api.requests_retry(&id).await }).await {
                    Ok(()) => {
                        app.toast("Searching again");
                        load(true);
                    }
                    Err(_) => {
                        b.set_sensitive(true);
                        app.toast(rq::SEND_FAILED);
                    }
                }
            });
        });
        row.append(&b);
    }
    // The x and the right-click menu: Remove from list.
    let remove: Rc<dyn Fn()> = {
        let (app, id, load, name) = (app.clone(), it.id.clone(), load.clone(), it.name.clone());
        Rc::new(move || {
            let (app, id, load, name) = (app.clone(), id.clone(), load.clone(), name.clone());
            glib::spawn_future_local(async move {
                let api = api_for(&app);
                match rt::net(async move { api.requests_dismiss(&id).await }).await {
                    Ok(()) => {
                        app.toast(&format!("Removed {name} from the list"));
                        load(true);
                    }
                    Err(_) => app.toast("Couldn't remove that"),
                }
            });
        })
    };
    let x = icon_button("window-close-symbolic", "Remove from list");
    x.add_css_class("circular");
    x.set_valign(gtk::Align::Center);
    {
        let remove = remove.clone();
        x.connect_clicked(move |_| remove());
    }
    row.append(&x);
    {
        let remove = remove.clone();
        super::selection::context_menu(&row, move || vec![("Remove from list".to_string(), Rc::new({
            let remove = remove.clone();
            move || remove()
        }) as Rc<dyn Fn()>)]);
    }
    row.upcast()
}

// ---------------------------------------------------------------- Home row

/// Home's entry row, after Discover: shown only when the server can request, with the number of active ones.
pub fn home_row(app: &Rc<App>) -> gtk::Widget {
    let col = vbox(0);
    super::shell::page_margin(&col);
    col.set_margin_top(12);
    col.set_visible(false);
    let card = gtk::Button::new();
    card.add_css_class("week-card");
    card.add_css_class("flat");
    card.add_css_class("discover-entry");
    card.set_tooltip_text(Some("Requests"));
    let row = hbox(12);
    let left = vbox(3);
    left.set_hexpand(true);
    left.append(&label("Requests", &["card-title"]));
    let sub = label(rq::HOME_SUB, &["dim"]);
    sub.set_wrap(true);
    left.append(&sub);
    row.append(&left);
    let count = label("", &["dim"]);
    count.set_valign(gtk::Align::Center);
    count.set_visible(false);
    row.append(&count);
    let chev = gtk::Image::from_icon_name("go-next-symbolic");
    chev.add_css_class("dim");
    chev.set_valign(gtk::Align::Center);
    row.append(&chev);
    card.set_child(Some(&row));
    {
        let app = app.clone();
        card.connect_clicked(move |_| open(&app));
    }
    col.append(&card);
    {
        let (app2, col, count) = (app.clone(), col.clone(), count.clone());
        can_request(app, move |can| {
            if !can {
                return;
            }
            col.set_visible(true);
            glib::spawn_future_local(async move {
                let api = api_for(&app2);
                if let Ok(l) = rt::net(async move { api.requests_list().await }).await {
                    let n = l.active_count();
                    count.set_text(&format!("{n} active"));
                    count.set_visible(n > 0);
                }
            });
        });
    }
    col.upcast()
}

// ---------------------------------------------------------------- ready alerts

fn account(app: &App) -> String {
    app.client.borrow().as_ref().map(crate::api::Client::account_key).unwrap_or_default()
}

/// One poll: announce what became ready since the last one, then store the server's clock.
async fn poll_once(app: &Rc<App>) {
    if !app.config.borrow().notifies_requests() || app.client.borrow().is_none() {
        return;
    }
    let api = api_for(app);
    let Ok(list) = rt::net(async move { api.requests_list().await }).await else { return };
    let key = account(app);
    let last = app.config.borrow().requests_last_alert.get(&key).copied();
    let gapp = app.window.application();
    for a in rq::alerts(&list, last) {
        let n = gio::Notification::new(&a.notification_title());
        n.set_body(Some(&a.notification_body()));
        let id = glib::Variant::from(a.album_id.as_str());
        n.set_default_action_and_target_value("app.open-album", Some(&id));
        n.add_button_with_target_value("Play", "app.play-album", Some(&id));
        if let Some(g) = &gapp {
            g.send_notification(Some(&format!("request-{}", a.album_id)), &n);
        }
    }
    if let Some(now) = rq::next_last_alert(&list) {
        let mut c = app.config.borrow_mut();
        if c.requests_last_alert.get(&key) != Some(&now) {
            c.requests_last_alert.insert(key, now);
            crate::config::save_config(&c);
        }
    }
}

/// Every 3 minutes while the app runs (and once shortly after sign-in). A server without Lidarr answers an error:
/// nothing happens, nothing is stored.
pub fn start_poller(app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    let w2 = weak.clone();
    glib::timeout_add_seconds_local_once(8, move || {
        if let Some(app) = w2.upgrade() {
            glib::spawn_future_local(async move { poll_once(&app).await });
        }
    });
    glib::timeout_add_seconds_local(rq::POLL_SECS, move || {
        let Some(app) = weak.upgrade() else { return glib::ControlFlow::Break };
        glib::spawn_future_local(async move { poll_once(&app).await });
        glib::ControlFlow::Continue
    });
}

/// `app.open-album` (the notification's default action) and `app.play-album` (its Play button), both with the Navidrome
/// album id as a string.
pub fn install_actions(app: &Rc<App>, gapp: &adw::Application) {
    let open = gio::SimpleAction::new("open-album", Some(glib::VariantTy::STRING));
    {
        let app = app.clone();
        open.connect_activate(move |_, v| {
            let Some(id) = v.and_then(|v| v.get::<String>()) else { return };
            app.window.present();
            if app.shell().is_some() {
                app.go_album(&id);
            }
        });
    }
    gapp.add_action(&open);
    let play = gio::SimpleAction::new("play-album", Some(glib::VariantTy::STRING));
    {
        let app = app.clone();
        play.connect_activate(move |_, v| {
            let Some(id) = v.and_then(|v| v.get::<String>()) else { return };
            if app.client.borrow().is_none() {
                return;
            }
            let app = app.clone();
            glib::spawn_future_local(async move {
                let c = app.client();
                let id2 = id.clone();
                if let Ok(al) = rt::net(async move { c.get_album(&id2).await }).await {
                    let tracks: Vec<Track> = al.song.iter().map(Track::from_song).collect();
                    if !tracks.is_empty() {
                        app.player.play_tracks(tracks, 0, Source::Album { id: al.id.clone(), name: al.name.clone() });
                    }
                }
            });
        });
    }
    gapp.add_action(&play);
}
