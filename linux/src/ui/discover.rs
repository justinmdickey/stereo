//! Discover: the Home entry row and the page of shelves (cards with Listen and Request).
//! Contract and wording: docs/design.md, "Discover (shared)". Same flow and words as the Android app.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::widgets::*;
use super::{selection, shelf};
use super::App;
use crate::art;
use crate::discover::{self, Item, Kind, Page};
use crate::radio_api::RadioApi;
use crate::rt;

/// Home's entry row: title, one line, chevron. Sits right after "Made for you".
pub fn home_row(app: &Rc<App>) -> gtk::Widget {
    let col = vbox(0);
    super::shell::page_margin(&col);
    col.set_margin_top(24);
    let card = gtk::Button::new();
    card.add_css_class("week-card");
    card.add_css_class("flat");
    card.add_css_class("discover-entry");
    card.set_tooltip_text(Some("Discover"));
    let row = hbox(12);
    let left = vbox(3);
    left.set_hexpand(true);
    left.append(&label("Discover", &["card-title"]));
    let sub = label("New artists and albums, picked from what you play", &["dim"]);
    sub.set_wrap(true);
    left.append(&sub);
    row.append(&left);
    let chev = gtk::Image::from_icon_name("go-next-symbolic");
    chev.add_css_class("dim");
    chev.set_valign(gtk::Align::Center);
    row.append(&chev);
    card.set_child(Some(&row));
    let app = app.clone();
    card.connect_clicked(move |_| open(&app));
    col.append(&card);
    col.upcast()
}

/// Push the Discover page (breadcrumb: Home > Discover).
pub fn open(app: &Rc<App>) {
    app.push(&page(app));
}

/// What the page shows right now.
struct State {
    page: Option<Page>,
    /// Bumped by every load; an answer for an older load is dropped.
    job: Cell<u32>,
}

fn page(app: &Rc<App>) -> adw::NavigationPage {
    let root = vbox(0);
    let head = hbox(8);
    super::shell::page_margin(&head);
    head.set_margin_top(18);
    head.set_margin_bottom(6);
    let title = label("Discover", &["title-1", "page-title"]);
    title.set_hexpand(true);
    head.append(&title);
    let requests = gtk::Button::with_label("Requests");
    requests.add_css_class("line-btn");
    requests.set_valign(gtk::Align::Center);
    requests.set_visible(false);
    requests.set_tooltip_text(Some("What you asked for, and where it is"));
    {
        let app = app.clone();
        requests.connect_clicked(move |_| super::requests_page::open(&app));
    }
    head.append(&requests);
    let refresh = icon_button("view-refresh-symbolic", "Refresh");
    refresh.set_valign(gtk::Align::Center);
    head.append(&refresh);
    root.append(&head);

    let stack = gtk::Stack::builder().vexpand(true).hexpand(true).hhomogeneous(false).transition_type(gtk::StackTransitionType::None).build();
    let wait = vbox(12);
    wait.set_valign(gtk::Align::Center);
    wait.set_halign(gtk::Align::Center);
    wait.append(&gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build());
    let wait_text = label(discover::LOADING, &["dim"]);
    wait.append(&wait_text);
    stack.add_named(&wait, Some("loading"));
    stack.add_named(&empty_status("folder-music-symbolic", "Nothing to suggest yet", discover::EMPTY.trim_start_matches("Nothing to suggest yet. ")), Some("empty"));
    let err = adw::StatusPage::builder().icon_name("dialog-warning-symbolic").title(discover::LOAD_FAILED).vexpand(true).build();
    let retry = gtk::Button::with_label("Try again");
    retry.set_halign(gtk::Align::Center);
    retry.add_css_class("pill");
    err.set_child(Some(&retry));
    stack.add_named(&err, Some("error"));
    root.append(&stack);

    let state = Rc::new(RefCell::new(State { page: None, job: Cell::new(0) }));
    super::requests_page::can_request(app, {
        let requests = requests.clone();
        move |can| requests.set_visible(can)
    });
    let load: Rc<dyn Fn(bool)> = {
        let (app, stack, refresh, state, wait_text, requests) = (app.clone(), stack.clone(), refresh.clone(), state.clone(), wait_text.clone(), requests.clone());
        Rc::new(move |force: bool| {
            wait_text.set_text(if force { discover::REFRESHING } else { discover::LOADING });
            let n = state.borrow().job.get() + 1;
            state.borrow().job.set(n);
            let had = state.borrow().page.is_some();
            // A refresh shows the spinner too: the answer is a different set, not the same page again.
            if !had || force {
                stack.set_visible_child_name("loading");
            }
            refresh.set_sensitive(false);
            let (app, stack, refresh, state, requests) = (app.clone(), stack.clone(), refresh.clone(), state.clone(), requests.clone());
            glib::spawn_future_local(async move {
                let api = RadioApi::new(&app.config.borrow().radio_url(), app.client());
                let res = rt::net(async move { api.discover(force).await }).await;
                if state.borrow().job.get() != n {
                    return;
                }
                refresh.set_sensitive(true);
                match res {
                    Ok(p) => {
                        super::requests_page::set_can(p.can_request);
                        requests.set_visible(p.can_request);
                        if p.is_empty() {
                            state.borrow_mut().page = Some(p);
                            stack.set_visible_child_name("empty");
                            return;
                        }
                        if let Some(old) = stack.child_by_name("content") {
                            stack.remove(&old);
                        }
                        let shared = Rc::new(RefCell::new(p.clone()));
                        stack.add_named(&shelves(&app, shared), Some("content"));
                        state.borrow_mut().page = Some(p);
                        stack.set_visible_child_name("content");
                    }
                    Err(_) => {
                        app.toast(discover::LOAD_FAILED);
                        // Shelves already shown are kept on a failed refresh; a first load gets the inline retry.
                        if state.borrow().page.as_ref().is_some_and(|p| !p.is_empty()) {
                            stack.set_visible_child_name("content");
                        } else {
                            stack.set_visible_child_name("error");
                        }
                    }
                }
            });
        })
    };
    {
        let load = load.clone();
        refresh.connect_clicked(move |_| load(true));
    }
    {
        let load = load.clone();
        retry.connect_clicked(move |_| load(false));
    }
    load(false);
    nav_page("Discover", &root)
}

fn shelves(app: &Rc<App>, page: Rc<RefCell<Page>>) -> gtk::Widget {
    let col = vbox(0);
    col.set_margin_bottom(24);
    let can = page.borrow().can_request;
    for sh in page.borrow().shelves.clone() {
        let tiles = sh.items.iter().map(|it| tile(app, it, can, page.clone())).collect();
        col.append(&shelf::section(&sh.title, sh.subtitle().as_deref(), None, tiles, 2));
    }
    // Undo for "Not interested": the Hidden list (also reachable when everything was hidden).
    let hidden = gtk::Button::with_label(&hidden_label(page.borrow().hidden_count));
    hidden.add_css_class("line-btn");
    hidden.set_halign(gtk::Align::Start);
    hidden.set_margin_top(12);
    super::shell::page_margin(&hidden);
    hidden.set_tooltip_text(Some("Hidden suggestions"));
    let app2 = app.clone();
    hidden.connect_clicked(move |_| app2.push(&hidden_page(&app2)));
    col.append(&hidden);
    scrolled(&col).upcast()
}

fn hidden_label(n: u32) -> String {
    if n == 0 { "Hidden suggestions".into() } else { format!("Hidden suggestions ({n})") }
}

/// The Hidden list: everything marked "Not interested", each with "Show again".
fn hidden_page(app: &Rc<App>) -> adw::NavigationPage {
    let root = vbox(0);
    let head = hbox(8);
    super::shell::page_margin(&head);
    head.set_margin_top(18);
    head.set_margin_bottom(6);
    head.append(&label("Hidden suggestions", &["title-1", "page-title"]));
    root.append(&head);
    let intro = label("Artists and albums you marked Not interested. Show again puts them back in the pool.", &["dim"]);
    intro.set_wrap(true);
    super::shell::page_margin(&intro);
    root.append(&intro);
    let list = vbox(0);
    super::shell::page_margin(&list);
    list.set_margin_top(12);
    let note = label("Nothing is hidden.", &["dim"]);
    note.set_visible(false);
    list.append(&note);
    root.append(&scrolled(&list));
    let (app2, list2, note2) = (app.clone(), list.clone(), note.clone());
    glib::spawn_future_local(async move {
        let api = RadioApi::new(&app2.config.borrow().radio_url(), app2.client());
        match rt::net(async move { api.discover_hidden().await }).await {
            Ok(items) => {
                note2.set_visible(items.is_empty());
                for h in items {
                    list2.append(&hidden_row(&app2, h));
                }
            }
            Err(_) => {
                note2.set_text(discover::LOAD_FAILED);
                note2.set_visible(true);
            }
        }
    });
    nav_page("Hidden suggestions", &root)
}

fn hidden_row(app: &Rc<App>, h: discover::Hidden) -> gtk::Widget {
    let row = hbox(12);
    row.set_margin_top(6);
    row.set_margin_bottom(6);
    let (title, kind) = h.line();
    let text = vbox(0);
    text.set_hexpand(true);
    text.append(&label(&title, &["card-title"]));
    text.append(&label(&kind, &["dim", "caption"]));
    row.append(&text);
    let undo = gtk::Button::with_label("Show again");
    undo.set_valign(gtk::Align::Center);
    undo.update_property(&[gtk::accessible::Property::Label(&format!("Show {title} again"))]);
    undo.set_tooltip_text(Some(&format!("Show {title} again")));
    let (app, row2) = (app.clone(), row.clone());
    undo.connect_clicked(move |b| {
        b.set_sensitive(false);
        let (app, row, b, h) = (app.clone(), row2.clone(), b.clone(), h.clone());
        glib::spawn_future_local(async move {
            let api = RadioApi::new(&app.config.borrow().radio_url(), app.client());
            let h2 = h.clone();
            match rt::net(async move { api.discover_unhide(&h2).await }).await {
                Ok(()) => {
                    row.set_visible(false);
                    app.toast(&format!("{} will show up again", h.name));
                }
                Err(_) => {
                    b.set_sensitive(true);
                    app.toast(discover::HIDE_FAILED);
                }
            }
        });
    });
    row.append(&undo);
    row.upcast()
}

fn letter_size(label: &gtk::Label, side: i32) {
    let l = gtk::pango::AttrList::new();
    l.insert(gtk::pango::AttrSize::new_size_absolute((side as f64 * 0.38 * gtk::pango::SCALE as f64) as i32));
    label.set_attributes(Some(&l));
}

/// The cover: a rounded square for an album with an image, otherwise (and when the image fails) a tinted letter,
/// round for an artist and a rounded square for an album, so a missing image looks chosen. Returns the widget and
/// its resizer.
fn cover(app: &Rc<App>, it: &Item) -> (gtk::Widget, Box<dyn Fn(i32)>) {
    let letter = gtk::Label::new(Some(&it.letter()));
    letter.add_css_class("dc-letter");
    letter.add_css_class(&format!("dc-tint{}", discover::tint_index(&it.name)));
    if it.kind == Kind::Artist {
        letter.add_css_class("dc-round");
    }
    let url = if it.kind == Kind::Album { it.cover_url.clone() } else if it.kind == Kind::Artist { it.image_url.clone() } else { None };
    let Some(url) = url else {
        let l2 = letter.clone();
        return (letter.upcast(), Box::new(move |s| {
            l2.set_size_request(s, s);
            letter_size(&l2, s);
        }));
    };
    let pic = art::cover_flex();
    pic.set_hexpand(true);
    let frame = art::square_frame(&pic, 0);
    if it.kind == Kind::Artist {
        pic.add_css_class("dc-photo");
        frame.add_css_class("dc-photo");
    }
    let stack = gtk::Stack::new();
    stack.add_named(&frame, Some("pic"));
    stack.add_named(&letter, Some("letter"));
    stack.set_visible_child_name("pic");
    let (weak, client) = (stack.downgrade(), app.client());
    glib::spawn_future_local(async move {
        let tex = art::url_texture(&client, &url).await;
        let Some(stack) = weak.upgrade() else { return };
        match tex {
            Some(t) => art::show_texture(&pic, &t, 480),
            None => stack.set_visible_child_name("letter"),
        }
    });
    (stack.upcast(), Box::new(move |s| {
        frame.set_size_request(s, s);
        letter.set_size_request(s, s);
        letter_size(&letter, s);
    }))
}

/// One shelf tile. Click = Listen (when the item has a link); the Request icon sits on the cover's corner; the
/// right-click or long-press menu has both. Only what differs per tile is written under the title (artist - year).
fn tile(app: &Rc<App>, it: &Item, can_request: bool, page: Rc<RefCell<Page>>) -> gtk::Widget {
    let (cv, resize) = cover(app, it);
    let sub = it.subtitle();
    let mut tip = it.name.clone();
    if let Some(s) = &sub {
        tip = format!("{tip}\n{s}");
    }
    if it.kind == Kind::Song && !it.reason.trim().is_empty() {
        tip = format!("{tip}\n{}", it.reason.trim());
    }
    let listen = it.listen_url.clone();
    let on_click: Option<Box<dyn Fn()>> = listen.clone().map(|url| -> Box<dyn Fn()> {
        Box::new(move || {
            let _ = gtk::gio::AppInfo::launch_default_for_uri(&url, None::<&gtk::gio::AppLaunchContext>);
        })
    });
    if listen.is_some() {
        tip = format!("{tip}\nClick to listen");
    }
    let (root, _) = shelf::tile(cv, resize, Some(&it.name), sub.as_deref(), &tip, on_click);
    let ctl = it.can_request(can_request).then(|| request_button(app, it, page.clone()));
    if let Some(c) = &ctl {
        let b = &c.btn;
        b.set_halign(gtk::Align::End);
        b.set_valign(gtk::Align::Start);
        b.set_margin_end(16);
        b.set_margin_top(16);
        root.add_overlay(b);
    }
    let it = it.clone();
    let items_for = {
        let (app, it, ctl, page, root) = (app.clone(), it.clone(), ctl.clone(), page.clone(), root.clone());
        Rc::new(move || {
            let mut items: Vec<(String, Rc<dyn Fn()>)> = Vec::new();
            if let Some(url) = it.listen_url.clone() {
                items.push(("Listen".into(), Rc::new(move || {
                    let _ = gtk::gio::AppInfo::launch_default_for_uri(&url, None::<&gtk::gio::AppLaunchContext>);
                })));
            }
            if let Some(c) = &ctl {
                let c = c.clone();
                match c.state.get() {
                    Req::Idle => items.push(("Request".into(), Rc::new(move || c.run()))),
                    Req::Done => items.push(("Requested".into(), Rc::new(|| {}))),
                    Req::Busy => {}
                }
            }
            if it.kind != Kind::Song {
                let (app, it, page, root) = (app.clone(), it.clone(), page.clone(), root.clone());
                items.push((discover::NOT_INTERESTED.into(), Rc::new(move || hide(&app, &it, &page, &root))));
            }
            items
        })
    };
    // Right-click, and a small "..." on the cover's top-left corner (the same menu).
    {
        let items_for = items_for.clone();
        selection::context_menu(&root, move || items_for());
    }
    if it.kind != Kind::Song {
        let more = more_button();
        more.add_css_class("tile-more");
        more.set_halign(gtk::Align::Start);
        more.set_valign(gtk::Align::Start);
        more.set_margin_start(16);
        more.set_margin_top(16);
        more.set_tooltip_text(Some(&format!("More options for {}", it.name)));
        more.update_property(&[gtk::accessible::Property::Label(&format!("More options for {}", it.name))]);
        more.set_create_popup_func(move |mb| mb.set_popover(Some(&menu_popover(items_for()))));
        root.add_overlay(&more);
    }
    root.upcast()
}

/// "Not interested": hide the artist or album for good, take the tile (and any copy) off the page.
fn hide(app: &Rc<App>, it: &Item, page: &Rc<RefCell<Page>>, tile: &gtk::Overlay) {
    let (app, it, page, tile) = (app.clone(), it.clone(), page.clone(), tile.clone());
    glib::spawn_future_local(async move {
        let api = RadioApi::new(&app.config.borrow().radio_url(), app.client());
        let item = it.clone();
        match rt::net(async move { api.discover_hide(&item).await }).await {
            Ok(()) => {
                page.borrow_mut().remove(it.kind, &it.mbid, &it.name);
                if let Some(cell) = tile.parent() {
                    cell.set_visible(false); // the FlowBox skips an invisible child, so the others close up
                }
                app.toast(&format!("Hidden: {}. Undo under Hidden suggestions.", it.name));
            }
            Err(_) => app.toast(discover::HIDE_FAILED),
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Req {
    Idle,
    Busy,
    Done,
}

/// The Request icon button on a cover corner and the one code path that sends the request (button and menu).
struct ReqCtl {
    btn: gtk::Button,
    state: Cell<Req>,
    app: Rc<App>,
    it: Item,
    page: Rc<RefCell<Page>>,
}

impl ReqCtl {
    fn paint(&self, s: Req) {
        self.state.set(s);
        let b = &self.btn;
        b.remove_css_class("done");
        match s {
            Req::Idle => {
                b.set_icon_name("list-add-symbolic");
                b.set_tooltip_text(Some(&format!("Request {}", self.it.name)));
            }
            Req::Busy => {
                b.set_child(Some(&gtk::Spinner::builder().spinning(true).width_request(14).height_request(14).build()));
                b.set_tooltip_text(Some("Requesting..."));
            }
            Req::Done => {
                b.set_icon_name("object-select-symbolic");
                b.add_css_class("done");
                b.set_tooltip_text(Some("Requested"));
            }
        }
        b.set_sensitive(s != Req::Busy);
    }

    fn run(self: &Rc<Self>) {
        if self.state.get() != Req::Idle {
            return;
        }
        self.paint(Req::Busy);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let api = RadioApi::new(&this.app.config.borrow().radio_url(), this.app.client());
            let item = this.it.clone();
            match rt::net(async move { api.discover_request(&item).await }).await {
                Ok(()) => {
                    this.page.borrow_mut().mark_requested(this.it.kind, &this.it.mbid);
                    this.paint(Req::Done);
                }
                Err(e) => {
                    this.paint(Req::Idle);
                    this.app.toast(discover::request_error(&e.to_string()));
                }
            }
        });
    }
}

fn request_button(app: &Rc<App>, it: &Item, page: Rc<RefCell<Page>>) -> Rc<ReqCtl> {
    let b = gtk::Button::new();
    b.add_css_class("tile-request");
    b.update_property(&[gtk::accessible::Property::Label(&format!("Request {}", it.name))]);
    let ctl = Rc::new(ReqCtl { btn: b.clone(), state: Cell::new(Req::Idle), app: app.clone(), it: it.clone(), page });
    ctl.paint(if it.requested { Req::Done } else { Req::Idle });
    let c = ctl.clone();
    b.connect_clicked(move |_| c.run());
    ctl
}
