//! Reusable widgets: cards, track lists, loading views.

use std::future::Future;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::App;
use crate::api::{self, Album, Client};
use crate::art;
use crate::player::Track;
use crate::rt;

pub fn fmt_time(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// 1284 -> "1,284".
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn fmt_long(secs: u64) -> String {
    let (h, m) = (secs / 3600, (secs / 60) % 60);
    if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{} min", m.max(1))
    }
}

pub fn splash_page() -> adw::NavigationPage {
    let spinner = gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    adw::NavigationPage::new(&spinner, "Stereo")
}

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_halign(gtk::Align::Start);
    l.set_xalign(0.0);
    for c in classes {
        l.add_css_class(c);
    }
    l
}

pub fn ellipsized(text: &str, classes: &[&str]) -> gtk::Label {
    let l = label(text, classes);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l
}

/// A navigation page. The window has one shared header bar, so pages carry no header of their own.
pub fn nav_page(title: &str, content: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    adw::NavigationPage::new(content, title)
}

/// The lifted group a few rows stand on (docs/design.md, "Groups"); long lists get the same look from the style sheet.
pub fn row_group() -> gtk::Box {
    let g = vbox(0);
    g.add_css_class("row-group");
    g.set_overflow(gtk::Overflow::Hidden);
    g
}

/// The mark of a row that opens a page.
pub fn chevron() -> gtk::Image {
    let i = gtk::Image::from_icon_name("go-next-symbolic");
    i.add_css_class("muted");
    i.set_valign(gtk::Align::Center);
    i
}

pub fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(child)
        .build()
}

pub fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

/// The favourite heart (the same drawing as Android's): outline when off, amber and filled when on. Drawn from
/// embedded SVGs, so it never depends on the icon theme.
pub fn heart_button(tooltip: &str) -> gtk::Button {
    let b = gtk::Button::new();
    b.add_css_class("flat");
    b.set_tooltip_text(Some(tooltip));
    let img = gtk::Image::new();
    img.set_pixel_size(20);
    b.set_child(Some(&img));
    set_heart(&b, false);
    b
}

pub fn set_heart(b: &gtk::Button, on: bool) {
    thread_local! {
        static HEARTS: [Option<gtk::gdk::Texture>; 2] = [
            gtk::gdk::Texture::from_bytes(&glib::Bytes::from_static(include_bytes!("../../assets/heart.svg"))).ok(),
            gtk::gdk::Texture::from_bytes(&glib::Bytes::from_static(include_bytes!("../../assets/heart-filled.svg"))).ok(),
        ];
    }
    if let Some(img) = b.child().and_downcast::<gtk::Image>() {
        HEARTS.with(|h| img.set_paintable(h[on as usize].as_ref()));
    }
}

pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tooltip));
    b.add_css_class("flat");
    b
}

/// Run `fetch` against the signed-in client and show a spinner, the rendered result, or an
/// error with Retry. The returned stack is the whole view.
pub fn loadable<T, Fut, F, R>(app: &Rc<App>, fetch: F, render: R) -> gtk::Stack
where
    T: Send + 'static,
    Fut: Future<Output = api::Result<T>> + Send + 'static,
    F: Fn(Client) -> Fut + 'static,
    R: Fn(T) -> gtk::Widget + 'static,
{
    let stack = gtk::Stack::builder().vexpand(true).hexpand(true).hhomogeneous(false).transition_type(gtk::StackTransitionType::None).build();
    let spinner = gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    stack.add_named(&spinner, Some("loading"));
    let error = adw::StatusPage::builder().icon_name("dialog-warning-symbolic").title("Couldn't load this").build();
    let retry = gtk::Button::with_label("Try again");
    retry.set_halign(gtk::Align::Center);
    retry.add_css_class("pill");
    error.set_child(Some(&retry));
    stack.add_named(&error, Some("error"));

    let fetch = Rc::new(fetch);
    let render = Rc::new(render);
    let app = app.clone();
    let weak_stack = stack.downgrade();
    let error_page = error.clone();
    let starter = {
        Rc::new(move || {
            let Some(stack) = weak_stack.upgrade() else { return };
            let Some(client) = app.client.borrow().clone() else { return };
            stack.set_visible_child_name("loading");
            let (fetch, render, error_page) = (fetch.clone(), render.clone(), error_page.clone());
            glib::spawn_future_local(async move {
                match rt::net(fetch(client)).await {
                    Ok(v) => {
                        let w = render(v);
                        if let Some(old) = stack.child_by_name("content") {
                            stack.remove(&old);
                        }
                        stack.add_named(&w, Some("content"));
                        stack.set_visible_child_name("content");
                    }
                    Err(e) => {
                        error_page.set_description(Some(&e.to_string()));
                        stack.set_visible_child_name("error");
                    }
                }
            });
        }) as Rc<dyn Fn()>
    };
    {
        let s = starter.clone();
        retry.connect_clicked(move |_| s());
    }
    starter();
    stack
}

pub fn empty_status(icon: &str, title: &str, desc: &str) -> adw::StatusPage {
    adw::StatusPage::builder().icon_name(icon).title(title).description(desc).vexpand(true).build()
}

// ---------------------------------------------------------------- cards

/// A tile for an album on Home: square cover, title (two lines), "artist · year". Click opens the album.
pub fn album_tile(app: &Rc<App>, album: &Album) -> gtk::Widget {
    let pic = art::cover_flex();
    pic.set_hexpand(true);
    art::load_into(&pic, &app.client(), Some(album.art_id()), 480);
    let frame = art::square_frame(&pic, 0);
    let mut sub = Vec::new();
    if let Some(a) = &album.artist {
        sub.push(a.clone());
    }
    if let Some(y) = album.year.filter(|y| *y > 0) {
        sub.push(y.to_string());
    }
    let sub = sub.join(" · ");
    let tip = if sub.is_empty() { album.name.clone() } else { format!("{}\n{}", album.name, sub) };
    let (a2, id) = (app.clone(), album.id.clone());
    let f2 = frame.clone();
    let (root, _) = super::shelf::tile(frame.upcast(), move |s| f2.set_size_request(s, s), Some(&album.name), Some(&sub), &tip, Some(Box::new(move || a2.go_album(&id))));
    let (app, album) = (app.clone(), album.clone());
    super::selection::context_menu(&root, move || super::selection::album_menu_items(&app, &album));
    root.upcast()
}

/// "Section title" + a wrapping grid of album tiles (one row until "Show more").
pub fn album_row(app: &Rc<App>, title: &str, albums: &[Album]) -> gtk::Box {
    let tiles = albums.iter().map(|a| album_tile(app, a)).collect();
    super::shelf::section(title, None, None, tiles, 1)
}

// ---------------------------------------------------------------- menus

/// A popover of flat text buttons; each runs its action and closes the popover.
pub fn menu_popover(items: Vec<(String, Rc<dyn Fn()>)>) -> gtk::Popover {
    let pop = gtk::Popover::new();
    let col = vbox(0);
    for (text, f) in items {
        let b = gtk::Button::with_label(&text);
        b.add_css_class("flat");
        if let Some(l) = b.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
            l.set_halign(gtk::Align::Start);
        }
        let pop2 = pop.clone();
        b.connect_clicked(move |_| {
            pop2.popdown();
            f();
        });
        col.append(&b);
    }
    pop.set_child(Some(&col));
    pop
}

/// A small circular "…" menu button (hover menus, table rows).
pub fn more_button() -> gtk::MenuButton {
    let mb = gtk::MenuButton::builder().icon_name("view-more-symbolic").valign(gtk::Align::Center).build();
    mb.add_css_class("flat");
    mb.set_tooltip_text(Some("More"));
    mb
}

/// "Play next" / "Add to queue" for songs, with the shared toast wording (and the radio refusal).
pub fn enqueue_tracks(app: &Rc<App>, tracks: Vec<Track>, next: bool) {
    let n = tracks.len();
    if n == 0 {
        return;
    }
    let r = if next { app.player.play_next(tracks) } else { app.player.enqueue(tracks) };
    app.toast(&crate::player::enqueue_message(r, n, next));
}

/// The menu items for a track: queue actions, favourite, jump to album/artist, playlists.
pub fn track_menu_items(app: &Rc<App>, t: &Track) -> Vec<(String, Rc<dyn Fn()>)> {
    let mut items: Vec<(String, Rc<dyn Fn()>)> = Vec::new();
    {
        let (a, t) = (app.clone(), t.clone());
        items.push(("Play next".into(), Rc::new(move || enqueue_tracks(&a, vec![t.clone()], true))));
    }
    {
        let (a, t) = (app.clone(), t.clone());
        items.push(("Add to queue".into(), Rc::new(move || enqueue_tracks(&a, vec![t.clone()], false))));
    }
    {
        let (a, id) = (app.clone(), t.id.clone());
        items.push(("Add to playlist…".into(), Rc::new(move || super::playlists::add_to_playlist_dialog(&a, vec![id.clone()]))));
    }
    {
        let (a, id, on) = (app.clone(), t.id.clone(), app.is_starred(t));
        items.push((if on { "Remove from favorites" } else { "Add to favorites" }.into(), Rc::new(move || a.set_starred(&id, !on))));
    }
    if let Some(id) = t.album_id.clone() {
        let a = app.clone();
        items.push(("Go to album".into(), Rc::new(move || a.go_album(&id))));
    }
    if let Some(id) = t.artist_id.clone() {
        let a = app.clone();
        items.push(("Go to artist".into(), Rc::new(move || a.go_artist(&id))));
    }
    items
}
