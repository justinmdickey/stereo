//! The player bar: the controls (docs/design.md, Roles). Two forms in one stack.
//!
//! Full (Wide, Medium, Compact): one 80 px card on two rows shared by three clusters. Row A is 32 px, row B 24 px, a
//! 4 px gap between; the 56 px cover spans both rows at the far left.
//!
//! |       | left              | centre (max 560)           | right                   |
//! |-------|-------------------|----------------------------|-------------------------|
//! | row A | title, favourite  | shuffle prev play next rpt | mini player, panel      |
//! | row B | artist            | elapsed, seek bar, total   | mute button, volume     |
//!
//! Compact (Narrow, Phone): the Android mini player: 56 px, cover, title over artist, previous (Narrow only), play,
//! next, and a 2 px progress line along the bottom. Tapping it opens the panel.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use super::layout::{self, Class};
use super::widgets::*;
use super::{shell, transport, App};
use crate::art;
use crate::player::Event;

pub struct Bar {
    pub widget: gtk::Stack,
    volume: gtk::DrawingArea,
    centre: gtk::Box,
    /// The panel button in the full bar; its state mirrors whether the panel is shown.
    pub panel_btn: gtk::ToggleButton,
    compact_prev: gtk::Button,
    /// Mobile view: the mini player only exists while something is loaded, as on Android.
    mobile: Rc<Cell<bool>>,
    has_media: Rc<Cell<bool>>,
}

impl Bar {
    /// Pick the form and the widths for `class` in a window `window` px wide.
    pub fn layout(&self, class: Class, window: i32) {
        self.widget.set_visible_child_name(if class.compact_bar() { "compact" } else { "full" });
        self.mobile.set(class.compact_bar());
        sync_visible(&self.widget, &self.mobile, &self.has_media);
        self.compact_prev.set_visible(class == Class::Narrow);
        self.volume.set_size_request(class.bar_volume(), -1);
        self.centre.set_size_request(layout::bar_centre_width(window), -1);
    }
}

fn sync_visible(widget: &gtk::Stack, mobile: &Cell<bool>, has_media: &Cell<bool>) {
    widget.set_visible(!mobile.get() || has_media.get());
}

fn card() -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("player-bar");
    card.set_overflow(gtk::Overflow::Hidden);
    card.set_margin_start(8);
    card.set_margin_end(8);
    card.set_margin_top(4);
    card.set_margin_bottom(4);
    card.set_focusable(true);
    card
}

/// Title, artist and cover shown in both forms; each form hands over its own widgets.
struct Identity {
    cover: gtk::Picture,
    title: gtk::Label,
    artist: gtk::Label,
    star: Option<gtk::Button>,
    progress: Option<gtk::ProgressBar>,
}

fn follow_player(app: &Rc<App>, anchor: &impl IsA<gtk::Widget>, id: Identity, cover_px: u32) {
    let last_cover = Rc::new(RefCell::new(String::new()));
    let app2 = app.clone();
    let update = move |e: Event| {
        if let (Some(pg), true) = (&id.progress, matches!(e, Event::Position | Event::Track)) {
            let (pos, dur) = (app2.player.position_ms(), app2.player.duration_ms());
            pg.set_fraction(if dur > 0 { (pos as f64 / dur as f64).clamp(0.0, 1.0) } else { 0.0 });
        }
        if !matches!(e, Event::Track | Event::Queue | Event::Starred) {
            return;
        }
        match app2.player.current() {
            Some(t) => {
                id.title.set_text(&t.title);
                id.artist.set_text(&t.artist);
                if let Some(star) = &id.star {
                    set_heart(star, app2.is_starred(&t));
                    star.set_sensitive(!t.is_dj());
                }
                if matches!(e, Event::Starred) {
                    return;
                }
                match (app2.client.borrow().as_ref(), t.is_dj()) {
                    (Some(c), false) => art::load_tracked(&id.cover, c, t.cover_art.as_deref(), cover_px, &last_cover),
                    _ => art::show_placeholder(&id.cover),
                }
            }
            None => {
                id.title.set_text("Nothing playing");
                id.artist.set_text("");
                if let Some(star) = &id.star {
                    star.set_sensitive(false);
                }
                art::show_placeholder(&id.cover);
            }
        }
    };
    update(Event::Track);
    app.player.connect_weak(anchor, move |_, e| update(e));
}

fn row(height: i32) -> gtk::Box {
    let r = hbox(8);
    r.set_size_request(-1, height);
    r.set_valign(gtk::Align::Center);
    r
}

fn full(app: &Rc<App>) -> (gtk::Box, gtk::DrawingArea, gtk::Box, gtk::ToggleButton) {
    let card = card();
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    bar.set_margin_start(8);
    bar.set_margin_end(8);
    bar.set_margin_top(6);
    bar.set_margin_bottom(6);

    // ---- left: cover over both rows, then title (+ favourite) over artist
    let left = hbox(12);
    left.set_hexpand(true);
    left.set_size_request(layout::BAR_SIDE_MIN, -1);
    left.set_cursor_from_name(Some("pointer"));
    let cover = art::cover(56);
    cover.add_css_class("mini-cover");
    cover.set_valign(gtk::Align::Center);
    left.append(&cover);
    let text = vbox(4);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    let (a, b) = (row(32), row(24));
    a.set_spacing(4);
    let title = ellipsized("", &["bar-title"]);
    title.set_width_chars(1);
    title.set_valign(gtk::Align::Center);
    a.append(&title);
    let star = heart_button("Favourite");
    star.add_css_class("bar-btn");
    star.set_valign(gtk::Align::Center);
    {
        let app = app.clone();
        star.connect_clicked(move |_| {
            if let Some(t) = app.player.current().filter(|t| !t.is_dj()) {
                app.set_starred(&t.id, !app.is_starred(&t));
            }
        });
    }
    a.append(&star);
    let artist = ellipsized("", &["bar-artist"]);
    artist.set_width_chars(1);
    artist.set_hexpand(true);
    b.append(&artist);
    text.append(&a);
    text.append(&b);
    left.append(&text);
    // Click the cover/title area to open the panel (buttons claim their own presses).
    let click = gtk::GestureClick::new();
    {
        let app = app.clone();
        click.connect_released(move |_, _, _, _| shell::open_panel(&app));
    }
    cover.add_controller(click);

    // ---- centre: transport over seek
    let centre = vbox(4);
    centre.set_valign(gtk::Align::Center);
    centre.set_size_request(layout::BAR_CENTRE_MIN, -1);
    let (a, b) = (row(32), row(24));
    let buttons = transport::buttons(app, transport::Kind::Bar);
    buttons.row.set_hexpand(true);
    a.append(&buttons.row);
    let seek = transport::seek_row(app, false);
    seek.set_hexpand(true);
    b.append(&seek);
    centre.append(&a);
    centre.append(&b);

    // ---- right: mini player + panel over mute + volume
    let right = vbox(4);
    right.set_hexpand(true);
    right.set_valign(gtk::Align::Center);
    right.set_size_request(layout::BAR_SIDE_MIN, -1);
    let (a, b) = (row(32), row(24));
    a.set_halign(gtk::Align::End);
    let mini = icon_button("view-restore-symbolic", "Open the mini player (Ctrl+M)");
    mini.add_css_class("bar-btn");
    mini.set_action_name(Some("app.mini-player"));
    mini.set_valign(gtk::Align::Center);
    let panel_btn = gtk::ToggleButton::new();
    panel_btn.set_icon_name("sidebar-show-right-symbolic");
    panel_btn.set_tooltip_text(Some("Now playing panel"));
    panel_btn.add_css_class("flat");
    panel_btn.add_css_class("bar-btn");
    panel_btn.set_valign(gtk::Align::Center);
    {
        let app = app.clone();
        panel_btn.connect_clicked(move |_| shell::toggle_panel(&app));
    }
    a.append(&mini);
    a.append(&panel_btn);
    let vol = transport::volume(app);
    vol.row.set_halign(gtk::Align::End);
    b.append(&vol.row);
    right.append(&a);
    right.append(&b);

    // Equal side clusters, so the centre is truly centred; the centre's width is set per window width.
    let group = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    group.add_widget(&left);
    group.add_widget(&right);
    bar.append(&left);
    bar.append(&centre);
    bar.append(&right);
    card.append(&bar);

    follow_player(app, &card, Identity { cover, title, artist, star: Some(star), progress: None }, 160);
    (card, vol.slider, centre, panel_btn)
}

fn compact(app: &Rc<App>) -> (gtk::Box, gtk::Button) {
    let card = card();
    let line = hbox(10);
    line.set_margin_start(8);
    line.set_margin_end(4);
    line.set_margin_top(7);
    line.set_margin_bottom(7);
    let tap = hbox(10);
    tap.set_hexpand(true);
    let cover = art::cover(44);
    cover.add_css_class("mini-cover");
    tap.append(&cover);
    let text = vbox(0);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    let title = ellipsized("", &["bar-title"]);
    title.set_width_chars(1);
    let artist = ellipsized("", &["bar-artist"]);
    artist.set_width_chars(1);
    text.append(&title);
    text.append(&artist);
    tap.append(&text);
    let click = gtk::GestureClick::new();
    {
        let app = app.clone();
        click.connect_released(move |_, _, _, _| shell::open_panel(&app));
    }
    tap.add_controller(click);
    line.append(&tap);
    let buttons = transport::buttons(app, transport::Kind::Compact);
    line.append(&buttons.row);
    card.append(&line);
    let progress = gtk::ProgressBar::new();
    card.append(&progress);
    follow_player(app, &card, Identity { cover, title, artist, star: None, progress: Some(progress) }, 96);
    (card, buttons.prev)
}

pub fn build(app: &Rc<App>) -> Bar {
    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::None);
    stack.set_vhomogeneous(false);
    stack.set_hhomogeneous(false);
    let (full, volume, centre, panel_btn) = full(app);
    let (compact, compact_prev) = compact(app);
    stack.add_named(&full, Some("full"));
    stack.add_named(&compact, Some("compact"));
    let (mobile, has_media) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
    {
        let (w, m, h, app2) = (stack.downgrade(), mobile.clone(), has_media.clone(), app.clone());
        let update = move || {
            h.set(app2.player.current().is_some());
            if let Some(w) = w.upgrade() {
                sync_visible(&w, &m, &h);
            }
        };
        update();
        app.player.connect_weak(&stack, move |_, e| {
            if matches!(e, Event::Track | Event::Queue) {
                update();
            }
        });
    }
    Bar { widget: stack, volume, centre, panel_btn, compact_prev, mobile, has_media }
}
