//! Mini player: a separate small square window (the main window hides while it is open) (art as the background, dark gradient, title, artist,
//! prev / play / next, thin progress line). Dragged by its content; one button returns to the full layout.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::widgets::*;
use super::{transport, App};
use crate::art;
use crate::player::Event;

pub const SIZE: i32 = 360;

fn build(app: &Rc<App>) -> gtk::Widget {
    let overlay = gtk::Overlay::new();
    overlay.add_css_class("mini-view");
    overlay.set_size_request(SIZE, SIZE);

    let pic = art::cover_flex();
    pic.set_hexpand(true);
    pic.set_vexpand(true);
    pic.add_css_class("mini-art");
    // Square frame: the picture's own height-for-width would stretch a non-square cover and the window with it.
    overlay.set_child(Some(&art::square_frame(&pic, 100)));

    let scrim = gtk::Box::new(gtk::Orientation::Vertical, 0);
    scrim.add_css_class("mini-scrim");
    scrim.set_can_target(false);
    overlay.add_overlay(&scrim);

    let col = vbox(0);
    col.set_valign(gtk::Align::End);
    col.set_margin_start(18);
    col.set_margin_end(18);
    col.set_margin_bottom(12);
    let title = ellipsized("Nothing playing", &["mini-big-title"]);
    title.set_width_chars(1);
    let artist = ellipsized("", &["mini-big-artist"]);
    artist.set_width_chars(1);
    col.append(&title);
    col.append(&artist);
    let buttons = hbox(8);
    buttons.set_halign(gtk::Align::Center);
    buttons.set_margin_top(6);
    let prev = gtk::Button::from_icon_name("media-skip-backward-symbolic");
    let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
    let next = gtk::Button::from_icon_name("media-skip-forward-symbolic");
    prev.set_tooltip_text(Some("Previous"));
    next.set_tooltip_text(Some("Next"));
    play.set_tooltip_text(Some("Play / pause"));
    for b in [&prev, &play, &next] {
        b.add_css_class("flat");
        b.add_css_class("circular");
        b.add_css_class("mini-btn");
        buttons.append(b);
    }
    play.add_css_class("mini-play");
    col.append(&buttons);
    let progress = gtk::ProgressBar::new();
    progress.add_css_class("mini-progress");
    progress.set_margin_top(8);
    col.append(&progress);
    overlay.add_overlay(&col);

    let expand = gtk::Button::from_icon_name("view-restore-symbolic");
    expand.add_css_class("circular");
    expand.add_css_class("osd");
    expand.set_halign(gtk::Align::End);
    expand.set_valign(gtk::Align::Start);
    expand.set_margin_top(8);
    expand.set_margin_end(8);
    expand.set_tooltip_text(Some("Show the main window"));
    {
        let app = app.clone();
        expand.connect_clicked(move |_| {
            app.window.set_visible(true);
            app.window.present();
        });
    }
    overlay.add_overlay(&expand);

    let p = app.player.clone();
    {
        let p = p.clone();
        prev.connect_clicked(move |_| p.prev());
    }
    {
        let p = p.clone();
        next.connect_clicked(move |_| p.next());
    }
    {
        let p = p.clone();
        play.connect_clicked(move |_| p.toggle());
    }

    let last = Rc::new(RefCell::new(String::new()));
    let app2 = app.clone();
    let (pic2, title2, artist2, play2, progress2, prev2, next2) = (pic.clone(), title.clone(), artist.clone(), play.clone(), progress.clone(), prev.clone(), next.clone());
    let update = move |e: Event| {
        let p = &app2.player;
        if matches!(e, Event::Position | Event::Track) {
            let (pos, dur) = (p.position_ms(), p.duration_ms());
            progress2.set_fraction(if dur > 0 { (pos as f64 / dur as f64).clamp(0.0, 1.0) } else { 0.0 });
        }
        if matches!(e, Event::Track | Event::Queue) {
            prev2.set_sensitive(p.has_prev());
            next2.set_sensitive(p.has_next());
            match p.current() {
                Some(t) => {
                    title2.set_text(&t.title);
                    artist2.set_text(&t.artist);
                    match (app2.client.borrow().as_ref(), t.is_dj()) {
                        (Some(c), false) => art::load_tracked(&pic2, c, t.cover_art.as_deref(), 720, &last),
                        _ => {
                            last.borrow_mut().clear();
                            art::show_placeholder(&pic2);
                        }
                    }
                }
                None => {
                    title2.set_text("Nothing playing");
                    artist2.set_text("");
                    art::show_placeholder(&pic2);
                }
            }
        }
        if matches!(e, Event::State | Event::Track) {
            play2.set_icon_name(transport::play_icon(p.state()));
        }
    };
    for e in [Event::Track, Event::State, Event::Position] {
        update(e);
    }
    app.player.connect_weak(&overlay, move |_, e| update(e));

    let handle = gtk::WindowHandle::new();
    handle.set_child(Some(&overlay));
    handle.upcast()
}

thread_local! {
    static MINI: RefCell<Option<adw::Window>> = const { RefCell::new(None) };
}

/// Open the mini window next to the main one (or raise it if it is already open). Both share `app.player`.
pub fn open(app: &Rc<App>) {
    if let Some(w) = window() {
        w.present();
        return;
    }
    let win = adw::Window::builder().title("Stereo").resizable(false).default_width(SIZE).default_height(SIZE).content(&build(app)).build();
    win.set_application(app.window.application().as_ref());
    win.add_css_class("mini-window");
    {
        let app = app.clone();
        win.connect_close_request(move |_| {
            MINI.with(|m| m.borrow_mut().take());
            // The main window was closed while the mini player was up: that was the last window, so end the app.
            if !app.window.is_visible() {
                app.player.shutdown();
                app.window.destroy();
            }
            glib::Propagation::Proceed
        });
    }
    MINI.with(|m| *m.borrow_mut() = Some(win.clone()));
    win.present();
}

/// The mini window while it is open (the screenshot driver captures it as well).
pub fn window() -> Option<adw::Window> {
    MINI.with(|m| m.borrow().clone())
}
