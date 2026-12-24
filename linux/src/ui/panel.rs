//! The now-playing panel: the context. In its context form (Wide, Medium, Compact) the cover, album and year, the format
//! line and Up next, with no controls (the bar has them). Under 720 px it takes its player form, a full-window screen
//! that copies Android's Now Playing: collapse chevron, "Playing from", big square cover, title and artist with the
//! heart, seek bar, transport with the white play circle, then (desktop only) volume and a compact Up next list.

use super::sleep;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

use super::lists::{self, live_factory};
use super::widgets::*;
use super::{layout, transport, App};
use crate::art;
use crate::player::{Event, FromTarget, Track};

/// "FLAC · 44.1 kHz · 1,012 kbps" (the same line as Android); any part may be missing, and with none there is no line.
pub fn format_line(suffix: Option<&str>, sampling_rate: Option<u32>, bit_rate: Option<u32>) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(c) = suffix.map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty()) {
        parts.push(c);
    }
    if let Some(hz) = sampling_rate.filter(|r| *r > 0) {
        parts.push(if hz % 1000 == 0 { format!("{} kHz", hz / 1000) } else { format!("{:.1} kHz", hz as f64 / 1000.0) });
    }
    if let Some(b) = bit_rate.filter(|b| *b > 0) {
        let s = b.to_string();
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        parts.push(format!("{out} kbps"));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[derive(Clone)]
struct RowParts {
    pic: gtk::Picture,
    title: gtk::Label,
    artist: gtk::Label,
    time: gtk::Label,
    root: gtk::Box,
    pos: Rc<Cell<u32>>,
    want: Rc<RefCell<String>>,
}

fn queue_view(app: &Rc<App>, model: &gtk::gio::ListStore) -> gtk::ListView {
    let factory = live_factory::<Track, RowParts>(
        app,
        &[Event::Track, Event::State],
        {
            let app = app.clone();
            move |state| {
                let root = hbox(10);
                root.add_css_class("queue-row");
                let pic = art::cover(lists::THUMB);
                pic.add_css_class("thumb");
                root.append(&pic);
                let col = vbox(1);
                col.set_hexpand(true);
                col.set_valign(gtk::Align::Center);
                let title = ellipsized("", &["track-title"]);
                title.set_width_chars(1);
                let artist = ellipsized("", &["dim", "caption"]);
                artist.set_width_chars(1);
                col.append(&title);
                col.append(&artist);
                root.append(&col);
                let time = label("", &["time"]);
                time.set_valign(gtk::Align::Center);
                // A fixed right-aligned tabular column, so the durations line up inside the padding.
                time.set_width_chars(5);
                time.set_xalign(1.0);
                root.append(&time);
                let remove = icon_button("window-close-symbolic", "Remove from queue");
                remove.add_css_class("queue-remove");
                remove.set_valign(gtk::Align::Center);
                root.append(&remove);
                let handle = gtk::Image::from_icon_name("list-drag-handle-symbolic");
                handle.add_css_class("queue-handle");
                handle.set_valign(gtk::Align::Center);
                root.append(&handle);

                let pos = Rc::new(Cell::new(0u32));
                {
                    let (app, pos) = (app.clone(), pos.clone());
                    remove.connect_clicked(move |_| app.remove_from_queue(pos.get() as usize));
                }
                // drag to reorder
                let src = gtk::DragSource::new();
                src.set_actions(gdk::DragAction::MOVE);
                {
                    let pos = pos.clone();
                    src.connect_prepare(move |_, _, _| Some(gdk::ContentProvider::for_value(&pos.get().to_value())));
                }
                {
                    let root = root.downgrade();
                    src.connect_drag_begin(move |src, _| {
                        if let Some(r) = root.upgrade() {
                            src.set_icon(Some(&gtk::WidgetPaintable::new(Some(&r))), 0, 0);
                        }
                    });
                }
                root.add_controller(src);
                let drop = gtk::DropTarget::new(u32::static_type(), gdk::DragAction::MOVE);
                {
                    let (app, pos) = (app.clone(), pos.clone());
                    drop.connect_drop(move |_, v, _, _| {
                        let Ok(from) = v.get::<u32>() else { return false };
                        app.player.move_track(from as usize, pos.get() as usize);
                        true
                    });
                }
                {
                    let root = root.downgrade();
                    drop.connect_enter(move |_, _, _| {
                        if let Some(r) = root.upgrade() {
                            r.add_css_class("drop-target");
                        }
                        gdk::DragAction::MOVE
                    });
                }
                {
                    let root = root.downgrade();
                    drop.connect_leave(move |_| {
                        if let Some(r) = root.upgrade() {
                            r.remove_css_class("drop-target");
                        }
                    });
                }
                root.add_controller(drop);
                let _ = state;
                (root.clone().upcast(), RowParts { pic, title, artist, time, root, pos, want: Rc::new(RefCell::new(String::new())) })
            }
        },
        {
            let app = app.clone();
            move |p, t, pos| {
                p.pos.set(pos);
                p.title.set_text(&t.title);
                p.artist.set_text(&t.artist);
                p.time.set_text(&t.duration.map(|d| fmt_time(d as u64)).unwrap_or_default());
                let key = t.cover_art.clone().unwrap_or_default();
                if *p.want.borrow() != key {
                    match (app.client.borrow().as_ref(), t.is_dj()) {
                        (Some(c), false) => art::load_tracked(&p.pic, c, t.cover_art.as_deref(), lists::THUMB_PX, &p.want),
                        _ => {
                            *p.want.borrow_mut() = key;
                            art::show_placeholder(&p.pic);
                        }
                    }
                }
                let current = app.player.index() == Some(pos as usize);
                if current {
                    p.title.add_css_class("playing");
                    p.root.add_css_class("current");
                } else {
                    p.title.remove_css_class("playing");
                    p.root.remove_css_class("current");
                }
            }
        },
    );
    let lv = gtk::ListView::new(Some(gtk::NoSelection::new(Some(model.clone()))), Some(factory));
    lv.set_single_click_activate(true);
    lv.add_css_class("queue");
    let app = app.clone();
    lv.connect_activate(move |_, pos| app.player.jump_to(pos as usize));
    lv
}

/// The Now Playing menu: its items, then "Sleep timer" which opens the five choices (and "Turn off timer" while one runs).
fn menu_with_sleep(app: &Rc<App>, items: Vec<(String, Rc<dyn Fn()>)>) -> gtk::Popover {
    let pop = gtk::Popover::new();
    let stack = gtk::Stack::new();
    stack.set_hhomogeneous(false);
    stack.set_vhomogeneous(false);
    let flat = |text: &str| {
        let b = gtk::Button::with_label(text);
        b.add_css_class("flat");
        if let Some(l) = b.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
            l.set_halign(gtk::Align::Start);
        }
        b
    };
    let main = vbox(0);
    for (text, f) in items {
        let b = flat(&text);
        let pop2 = pop.clone();
        b.connect_clicked(move |_| {
            pop2.popdown();
            f();
        });
        main.append(&b);
    }
    let sleep_btn = flat("Sleep timer");
    {
        let stack = stack.clone();
        sleep_btn.connect_clicked(move |_| stack.set_visible_child_name("sleep"));
    }
    main.append(&sleep_btn);
    let sub = vbox(0);
    let back = flat("‹  Sleep timer");
    back.add_css_class("heading");
    {
        let stack = stack.clone();
        back.connect_clicked(move |_| stack.set_visible_child_name("main"));
    }
    sub.append(&back);
    for mode in sleep::CHOICES {
        let b = flat(&mode.label());
        let (pop2, app2) = (pop.clone(), app.clone());
        b.connect_clicked(move |_| {
            pop2.popdown();
            sleep::set(&app2, mode);
        });
        sub.append(&b);
    }
    if sleep::active().is_some() {
        let b = flat(sleep::TURN_OFF);
        let (pop2, app2) = (pop.clone(), app.clone());
        b.connect_clicked(move |_| {
            pop2.popdown();
            sleep::turn_off(&app2);
        });
        sub.append(&b);
    }
    stack.add_named(&main, Some("main"));
    stack.add_named(&sub, Some("sleep"));
    pop.set_child(Some(&stack));
    pop
}

fn header_menu(app: &Rc<App>) -> gtk::MenuButton {
    let mb = more_button();
    let app = app.clone();
    mb.set_create_popup_func(move |mb| {
        let Some(t) = app.player.current() else {
            mb.set_popover(None::<&gtk::Popover>);
            return;
        };
        let mut items: Vec<(String, Rc<dyn Fn()>)> = Vec::new();
        if !t.is_dj() {
            let (a, id) = (app.clone(), t.id.clone());
            items.push(("Add to playlist…".into(), Rc::new(move || super::playlists::add_to_playlist_dialog(&a, vec![id.clone()]))));
            if let Some(id) = t.album_id.clone() {
                let a = app.clone();
                items.push(("Go to album".into(), Rc::new(move || a.go_album(&id))));
            }
            if let Some(id) = t.artist_id.clone() {
                let a = app.clone();
                items.push(("Go to artist".into(), Rc::new(move || a.go_artist(&id))));
            }
        }
        mb.set_popover(Some(&menu_with_sleep(&app, items)));
    });
    mb
}

/// The panel's handle: the widget, and the things a size class changes about it.
#[derive(Clone)]
pub struct Panel {
    pub widget: gtk::Widget,
    player_form: Rc<Cell<bool>>,
    only_player: Rc<Vec<gtk::Widget>>,
    only_context: Rc<Vec<gtk::Widget>>,
    body: gtk::Box,
    head: gtk::Box,
    art_box: gtk::Widget,
    meta: gtk::Box,
    dock: gtk::Box,
    fmt: gtk::Label,
    art: adw::Clamp,
    lyrics_page: gtk::Box,
    tab_group: adw::ToggleGroup,
    /// The full-window lyrics mode (player form only).
    lyrics_on: Rc<Cell<bool>>,
    apply: Rc<dyn Fn()>,
}

impl Panel {
    /// Context form (Wide, Medium, Compact): no controls, no title. Player form (Narrow, Phone): the Android Now Playing
    /// screen plus a volume row, because the bar has become the mini player.
    pub fn set_form(&self, player: bool) {
        self.player_form.set(player);
        for w in self.only_player.iter() {
            w.set_visible(player);
        }
        for w in self.only_context.iter() {
            w.set_visible(!player);
        }
        let pad = if player { layout::SCREEN_PAD } else { 16 };
        self.body.set_margin_start(pad);
        self.body.set_margin_end(pad);
        self.head.set_margin_start(if player { 12 } else { 16 });
        self.head.set_margin_end(if player { 12 } else { 10 });
        self.art_box.set_margin_top(if player { 8 } else { 6 });
        self.meta.set_margin_top(if player { 20 } else { 16 });
        self.dock.set_margin_start(pad);
        self.dock.set_margin_end(pad);
        self.fmt.set_visible(!player && !self.fmt.text().is_empty());
        self.lyrics_page.set_margin_start(pad);
        self.lyrics_page.set_margin_end(pad);
        // a form change starts the lyrics mode from rest; the queue shows in the player form without touching the
        // saved tab
        self.lyrics_on.set(false);
        (self.apply)();
    }

    /// Context form: pick the Lyrics tab (or go back to Up next). Player form: the full Lyrics view.
    pub fn set_lyrics(&self, on: bool) {
        if self.player_form.get() {
            self.lyrics_on.set(on);
            (self.apply)();
        } else {
            self.tab_group.set_active_name(Some(if on { "lyrics" } else { "queue" }));
        }
    }

    /// Ctrl+Shift+L: the Lyrics tab or full view on, or back off.
    pub fn toggle_lyrics(&self) {
        let on = if self.player_form.get() { self.lyrics_on.get() } else { self.tab_group.active_name().as_deref() == Some("lyrics") };
        self.set_lyrics(!on);
    }

    /// Esc in the full lyrics view goes back to the cover first. True when it did.
    pub fn back_from_lyrics(&self) -> bool {
        if self.player_form.get() && self.lyrics_on.get() {
            self.set_lyrics(false);
            return true;
        }
        false
    }

    /// The cover is as wide as the column's inner width, but never taller than leaves room for the rest. The full-screen
    /// form centres a column of at most `SCREEN_COLUMN_MAX`, with Android's 24 px side padding.
    fn fit_art(&self, width: i32, height: i32) {
        let player = self.player_form.get();
        let inner = if player { width.min(layout::SCREEN_COLUMN_MAX) - 2 * layout::SCREEN_PAD } else { width - 32 };
        let side = layout::art_side(inner, height, player);
        if self.art.maximum_size() != side {
            self.art.set_maximum_size(side);
            self.art.set_tightening_threshold(side);
            // an AspectFrame can shrink its height to nothing, so say how tall the cover must stay (scrolls instead)
            self.art.set_height_request(side);
        }
    }
}

/// Android's swipe-down-to-close on the full-screen Now Playing: a mostly vertical drag of 80 px or more downwards on
/// the header or the cover (player form only; the docked panel has no such gesture). The queue and lyrics scroll, so
/// they are left alone.
fn swipe_down_to_close(w: &impl IsA<gtk::Widget>, player_form: &Rc<Cell<bool>>, on_close: &Rc<dyn Fn()>) {
    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    let (pf, f) = (player_form.clone(), on_close.clone());
    drag.connect_drag_end(move |_, dx, dy| {
        if pf.get() && dy >= 80.0 && dy > 2.0 * dx.abs() {
            f();
        }
    });
    w.add_controller(drag);
}

/// One line that gives way: its minimum width is one character, it fills the room it is given and ellipsizes.
fn ellipsize_one(l: &gtk::Label) {
    l.set_width_chars(1);
    l.set_halign(gtk::Align::Fill);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
}

pub fn build(app: &Rc<App>, on_close: impl Fn() + 'static) -> Panel {
    let outer = vbox(0);
    outer.add_css_class("now-panel");

    // header: label (ellipsizes) + menu + close, the two buttons fixed at the right
    let on_close: Rc<dyn Fn()> = Rc::new(on_close);
    let head = hbox(6);
    head.set_margin_start(16);
    head.set_margin_end(10);
    head.set_margin_top(8);
    head.set_margin_bottom(4);
    // player form: the collapse chevron on the left, as on Android
    let collapse = icon_button("go-down-symbolic", "Close Now Playing (Esc)");
    collapse.add_css_class("circular");
    collapse.add_css_class("collapse-btn");
    collapse.set_valign(gtk::Align::Center);
    {
        let f = on_close.clone();
        collapse.connect_clicked(move |_| f());
    }
    head.append(&collapse);
    // "PLAYING FROM ..." over its name (the album, playlist, mix, ...), centred; tapping the name opens it
    let from = vbox(2);
    from.set_hexpand(true);
    from.set_valign(gtk::Align::Center);
    let from_label = label("NOW PLAYING", &["caption-heading", "muted"]);
    ellipsize_one(&from_label);
    from_label.set_xalign(0.5);
    let from_name = ellipsized("", &["playing-from"]);
    ellipsize_one(&from_name);
    from_name.set_xalign(0.5);
    from.append(&from_label);
    from.append(&from_name);
    {
        let (app, click) = (app.clone(), gtk::GestureClick::new());
        click.connect_released(move |_, _, _, _| {
            let from = app.player.source().playing_from(app.player.current().as_ref());
            let Some(target) = from.target else { return };
            // the page opens behind the screen, so close the screen first
            super::shell::set_panel(&app, false);
            match target {
                FromTarget::Album(id) => app.go_album(&id),
                FromTarget::Artist(id) => app.go_artist(&id),
                FromTarget::Playlist(id) => app.go_playlist(&id),
                FromTarget::Mix(id) => app.go_mix(&id),
            }
        });
        from.add_controller(click);
    }
    head.append(&from);
    // full-window lyrics mode: a 40 px thumbnail and the song in place of "Playing from"; a click goes back to the cover
    let thumb_row = hbox(8);
    thumb_row.set_hexpand(true);
    thumb_row.set_valign(gtk::Align::Center);
    thumb_row.set_visible(false);
    let thumb_pic = art::cover(40);
    thumb_pic.add_css_class("thumb");
    thumb_pic.add_css_class("lyrics-thumb");
    let thumb_texts = vbox(0);
    thumb_texts.set_hexpand(true);
    thumb_texts.set_valign(gtk::Align::Center);
    let thumb_title = ellipsized("", &["lyrics-head-title"]);
    ellipsize_one(&thumb_title);
    let thumb_artist = ellipsized("", &["lyrics-head-artist"]);
    ellipsize_one(&thumb_artist);
    thumb_texts.append(&thumb_title);
    thumb_texts.append(&thumb_artist);
    thumb_row.append(&thumb_pic);
    thumb_row.append(&thumb_texts);
    thumb_row.set_cursor_from_name(Some("pointer"));
    thumb_row.set_tooltip_text(Some("Show cover"));
    head.append(&thumb_row);
    head.append(&header_menu(app));
    let close = icon_button("window-close-symbolic", "Hide panel");
    close.add_css_class("circular");
    {
        let f = on_close.clone();
        close.connect_clicked(move |_| f());
    }
    head.append(&close);
    let head_clamp = adw::Clamp::new();
    head_clamp.set_maximum_size(layout::SCREEN_COLUMN_MAX);
    head_clamp.set_tightening_threshold(layout::SCREEN_COLUMN_MAX);
    head_clamp.set_child(Some(&head));
    outer.append(&head_clamp);
    let player_form = Rc::new(Cell::new(false));
    swipe_down_to_close(&head_clamp, &player_form, &on_close);

    // everything below the header scrolls together on short windows
    let body = vbox(0);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(12);

    let cover = art::cover_flex();
    cover.add_css_class("big");
    cover.set_hexpand(true);
    let frame = gtk::AspectFrame::new(0.5, 0.5, 1.0, false);
    frame.set_hexpand(true);
    frame.set_child(Some(&cover));
    swipe_down_to_close(&frame, &player_form, &on_close);
    let art_clamp = adw::Clamp::new();
    art_clamp.set_maximum_size(320);
    art_clamp.set_tightening_threshold(320);
    art_clamp.set_child(Some(&frame));
    art_clamp.set_margin_top(6);
    body.append(&art_clamp);

    // player form only: title + favourite, artist · album
    let meta = hbox(8);
    meta.set_margin_top(16);
    let texts = vbox(2);
    texts.set_hexpand(true);
    let title = ellipsized("Nothing playing", &["now-title"]);
    ellipsize_one(&title);
    let sub = ellipsized("", &["dim", "now-artist"]);
    ellipsize_one(&sub);
    texts.append(&title);
    texts.append(&sub);
    meta.append(&texts);
    let star = heart_button("Favorite");
    star.remove_css_class("flat");
    star.add_css_class("circular");
    star.set_valign(gtk::Align::Center);
    {
        let app = app.clone();
        star.connect_clicked(move |_| {
            if let Some(t) = app.player.current().filter(|t| !t.is_dj()) {
                app.set_starred(&t.id, !app.is_starred(&t));
            }
        });
    }
    meta.append(&star);
    body.append(&meta);

    // context form only: album · year
    let album = ellipsized("", &["dim"]);
    ellipsize_one(&album);
    album.set_margin_top(14);
    body.append(&album);

    let fmt = label("", &["dim", "caption"]);
    ellipsize_one(&fmt);
    fmt.set_margin_top(6);
    body.append(&fmt);

    // Two tabs under the song info: Up next (the queue) and Lyrics, in the space the queue always had
    let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
    sep.set_margin_top(14);
    sep.set_margin_bottom(10);
    body.append(&sep);
    let tab_group = adw::ToggleGroup::new();
    tab_group.add_css_class("round");
    tab_group.add_css_class("np-tabs");
    tab_group.add(adw::Toggle::builder().name("queue").label("Queue").build());
    tab_group.add(adw::Toggle::builder().name("lyrics").label("Lyrics").build());
    tab_group.set_valign(gtk::Align::Center);
    let clear_tab = gtk::Button::with_label("Clear");
    clear_tab.add_css_class("line-btn");
    clear_tab.add_css_class("tab-clear");
    clear_tab.set_valign(gtk::Align::Center);
    let tabs = hbox(8);
    tabs.set_margin_bottom(10);
    let tab_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tab_spacer.set_hexpand(true);
    tabs.append(&tab_group);
    tabs.append(&tab_spacer);
    tabs.append(&clear_tab);
    body.append(&tabs);
    let tab_stack = gtk::Stack::new();
    tab_stack.set_vexpand(true);
    tab_stack.set_hhomogeneous(true);
    tab_stack.set_vhomogeneous(false);
    tab_stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    tab_stack.set_transition_duration(180);
    body.append(&tab_stack);

    let queue_page = vbox(0);
    queue_page.set_vexpand(true);
    // player form only: the "Up next" heading with its Clear (the tab row is hidden there)
    let qhead = hbox(8);
    qhead.set_margin_top(18);
    qhead.set_margin_bottom(2);
    let qheading = label("Queue", &["queue-heading"]);
    qheading.set_hexpand(true);
    qheading.set_valign(gtk::Align::Center);
    let clear_p = gtk::Button::with_label("Clear");
    clear_p.add_css_class("line-btn");
    clear_p.add_css_class("tab-clear");
    qhead.append(&qheading);
    qhead.append(&clear_p);
    qhead.set_visible(false);
    queue_page.append(&qhead);
    let qtitle = label("", &["queue-caption", "muted"]);
    ellipsize_one(&qtitle);
    qtitle.set_margin_bottom(6);
    queue_page.append(&qtitle);
    for c in [&clear_tab, &clear_p] {
        let app = app.clone();
        c.connect_clicked(move |_| app.clear_upcoming());
    }

    let model = lists::store();
    let lv = queue_view(app, &model);
    let empty = label("Play an album or add songs from their menu.", &["dim", "caption"]);
    empty.set_margin_top(8);
    empty.set_wrap(true);
    empty.set_width_chars(1);
    empty.set_max_width_chars(1);
    // Four rows stay visible below the context form's cover.
    let qscroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).min_content_height(232).child(&lv).build();
    queue_page.append(&qscroll);
    queue_page.append(&empty);
    tab_stack.add_named(&queue_page, Some("queue"));
    let tab_lyrics_view = super::lyrics::build(app, true);
    tab_stack.add_named(&tab_lyrics_view.widget(), Some("lyrics"));
    let saved_lyrics = app.config.borrow().panel_tab.as_deref() == Some("lyrics");
    tab_stack.set_visible_child_name(if saved_lyrics { "lyrics" } else { "queue" });
    tab_group.set_active_name(Some(if saved_lyrics { "lyrics" } else { "queue" }));

    // the full-screen form is a centred column on wide windows; everything in it scrolls as one page
    let body_clamp = adw::Clamp::new();
    body_clamp.set_maximum_size(layout::SCREEN_COLUMN_MAX);
    body_clamp.set_tightening_threshold(layout::SCREEN_COLUMN_MAX);
    body_clamp.set_child(Some(&body));
    let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&body_clamp).build();

    // the full-window Lyrics view; the controls under it are the dock's, so they never move
    let lyrics = super::lyrics::build(app, false);
    let lyrics_page = vbox(0);
    lyrics_page.set_margin_top(4);
    lyrics_page.set_margin_bottom(8);
    lyrics_page.append(&lyrics.widget());
    let lyrics_clamp = adw::Clamp::new();
    lyrics_clamp.set_maximum_size(layout::SCREEN_COLUMN_MAX);
    lyrics_clamp.set_tightening_threshold(layout::SCREEN_COLUMN_MAX);
    lyrics_clamp.set_child(Some(&lyrics_page));
    let view_stack = gtk::Stack::new();
    view_stack.set_vexpand(true);
    view_stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    view_stack.set_transition_duration(180);
    view_stack.add_named(&scroll, Some("now"));
    view_stack.add_named(&lyrics_clamp, Some("lyrics"));
    outer.append(&view_stack);

    // player form only, always on screen: seek, transport, volume, and the Lyrics / Up next row
    let dock_inner = vbox(10);
    dock_inner.set_margin_top(4);
    dock_inner.set_margin_bottom(10);
    dock_inner.append(&transport::seek_row(app, true));
    dock_inner.append(&transport::buttons(app, transport::Kind::Panel).row);
    let vol = transport::volume(app).row;
    vol.add_css_class("screen-volume");
    dock_inner.append(&vol);
    let bottom_btn = |icon: &str, text: &str| {
        let b = gtk::Button::new();
        b.add_css_class("flat");
        b.add_css_class("bottom-btn");
        let c = adw::ButtonContent::new();
        c.set_icon_name(icon);
        c.set_label(text);
        b.set_child(Some(&c));
        b
    };
    let lyrics_b = bottom_btn("text-x-generic-symbolic", "Lyrics");
    let upnext_b = bottom_btn("view-list-symbolic", "Queue");
    let bottom = hbox(0);
    let bottom_gap = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bottom_gap.set_hexpand(true);
    bottom.append(&lyrics_b);
    bottom.append(&bottom_gap);
    bottom.append(&upnext_b);
    dock_inner.append(&bottom);
    let dock_clamp = adw::Clamp::new();
    dock_clamp.set_maximum_size(layout::SCREEN_COLUMN_MAX);
    dock_clamp.set_tightening_threshold(layout::SCREEN_COLUMN_MAX);
    dock_clamp.set_child(Some(&dock_inner));
    let dock = vbox(0);
    dock.append(&dock_clamp);
    outer.append(&dock);

    // what the player form shows and what the queue's Clear buttons show, from the state below
    let lyrics_on = Rc::new(Cell::new(false));
    let has_upcoming = Rc::new(Cell::new(false));
    let apply: Rc<dyn Fn()> = {
        let (pf, on, vs, ts, tg) = (player_form.clone(), lyrics_on.clone(), view_stack.clone(), tab_stack.clone(), tab_group.clone());
        let (from, thumb, lb, ct, cp, qh, qheading, up) = (from.clone(), thumb_row.clone(), lyrics_b.clone(), clear_tab.clone(), clear_p.clone(), qhead.clone(), qheading.clone(), has_upcoming.clone());
        let _ = qheading;
        Rc::new(move || {
            let player = pf.get();
            let lyr = player && on.get();
            vs.set_visible_child_name(if lyr { "lyrics" } else { "now" });
            from.set_visible(!lyr);
            thumb.set_visible(lyr);
            if lyr {
                lb.add_css_class("on");
            } else {
                lb.remove_css_class("on");
            }
            // the player form always shows the queue, and never writes the saved tab
            let tab = if player { "queue".to_string() } else { tg.active_name().map(|n| n.to_string()).unwrap_or_else(|| "queue".into()) };
            ts.set_visible_child_name(&tab);
            ct.set_visible(!player && tab == "queue" && up.get());
            cp.set_visible(player && up.get());
            qh.set_visible(player);
        })
    };
    {
        let (app, apply) = (app.clone(), apply.clone());
        let pf = player_form.clone();
        tab_group.connect_active_name_notify(move |g| {
            apply();
            if pf.get() {
                return;
            }
            let name = g.active_name().map(|n| n.to_string()).unwrap_or_else(|| "queue".into());
            let changed = app.config.borrow().panel_tab.as_deref() != Some(name.as_str());
            if changed {
                app.config.borrow_mut().panel_tab = Some(name);
                crate::config::save_config(&app.config.borrow());
            }
        });
    }
    {
        let (on1, apply1, pf) = (lyrics_on.clone(), apply.clone(), player_form.clone());
        lyrics_b.connect_clicked(move |_| {
            if pf.get() {
                on1.set(!on1.get());
                apply1();
            }
        });
        let (on2, apply2) = (lyrics_on.clone(), apply.clone());
        let (scroll2, qpage) = (scroll.clone(), queue_page.clone());
        let body_ref = body_clamp.clone();
        upnext_b.connect_clicked(move |_| {
            on2.set(false);
            apply2();
            // the page is rebuilt on show; scroll to the "Up next" heading once it has its size
            let (scroll, qpage, body_ref) = (scroll2.clone(), qpage.clone(), body_ref.clone());
            glib::idle_add_local_once(move || {
                if let Some(b) = qpage.compute_bounds(&body_ref) {
                    scroll.vadjustment().set_value(b.y() as f64);
                }
            });
        });
        let (on, apply) = (lyrics_on.clone(), apply.clone());
        let click = gtk::GestureClick::new();
        click.connect_released(move |_, _, _, _| {
            on.set(false);
            apply();
        });
        thumb_row.add_controller(click);
    }

    // keep widgets in step with the player
    let ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let app2 = app.clone();
    let (from_label2, from_name2) = (from_label.clone(), from_name.clone());
    let pf2 = player_form.clone();
    let (cover2, title2, sub2, album2, star2, fmt2, qtitle2, qscroll2, empty2, lv2, model2, outer_scroll) = (
        cover.clone(),
        title.clone(),
        sub.clone(),
        album.clone(),
        star.clone(),
        fmt.clone(),
        qtitle.clone(),
        qscroll.clone(),
        empty.clone(),
        lv.clone(),
        model.clone(),
        scroll.clone(),
    );
    let last_cover = Rc::new(RefCell::new(String::new()));
    let last_thumb = Rc::new(RefCell::new(String::new()));
    let (thumb_title2, thumb_artist2, thumb_pic2) = (thumb_title.clone(), thumb_artist.clone(), thumb_pic.clone());
    let (has_upcoming2, apply2) = (has_upcoming.clone(), apply.clone());
    let update = move |e: Event| {
        let p = &app2.player;
        if matches!(e, Event::Track | Event::Starred | Event::Queue) {
            match p.current() {
                Some(t) => {
                    title2.set_text(&t.title);
                    sub2.set_text(&t.artist);
                    thumb_title2.set_text(&t.title);
                    thumb_artist2.set_text(&t.artist);
                    match (app2.client.borrow().as_ref(), t.is_dj()) {
                        (Some(c), false) => art::load_tracked(&thumb_pic2, c, t.cover_art.as_deref(), 96, &last_thumb),
                        _ => {
                            last_thumb.borrow_mut().clear();
                            art::show_placeholder(&thumb_pic2);
                        }
                    }
                    let pf = p.source().playing_from(Some(&t));
                    from_label2.set_text(&pf.label);
                    from_name2.set_text(&pf.name);
                    from_name2.set_visible(!pf.name.is_empty());
                    from_name2.set_cursor_from_name(pf.target.as_ref().map(|_| "pointer"));
                    let year = t.year.map(|y| y.to_string()).unwrap_or_default();
                    let al = [t.album.as_deref().unwrap_or(""), year.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                    album2.set_text(&al);
                    match (app2.client.borrow().as_ref(), t.is_dj()) {
                        (Some(c), false) => art::load_tracked(&cover2, c, t.cover_art.as_deref(), 720, &last_cover),
                        _ => {
                            last_cover.borrow_mut().clear();
                            art::show_placeholder(&cover2);
                        }
                    }
                    let on = app2.is_starred(&t);
                    set_heart(&star2, on);
                    star2.set_sensitive(!t.is_dj());
                    let line = crate::quality::describe(format_line(t.suffix.as_deref(), t.sampling_rate, t.bit_rate), p.transcoding(), t.suffix.as_deref());
                    fmt2.set_visible(line.is_some() && !pf2.get());
                    fmt2.set_text(&line.unwrap_or_default());
                }
                None => {
                    title2.set_text("Nothing playing");
                    sub2.set_text("");
                    thumb_title2.set_text("Nothing playing");
                    thumb_artist2.set_text("");
                    from_label2.set_text("NOW PLAYING");
                    from_name2.set_visible(false);
                    album2.set_text("");
                    last_cover.borrow_mut().clear();
                    art::show_placeholder(&cover2);
                    star2.set_sensitive(false);
                    fmt2.set_visible(false);
                }
            }
        }
        if matches!(e, Event::Track | Event::Queue) {
            let q = p.queue();
            let new_ids: Vec<String> = q.iter().map(|t| t.id.clone()).collect();
            if *ids.borrow() != new_ids {
                *ids.borrow_mut() = new_ids;
                lists::replace_items(&model2, q.iter().cloned());
            }
            let n = q.len();
            let total: u32 = q.iter().filter_map(|t| t.duration).sum();
            let total_text = if total > 0 { format!(" \u{b7} {}", fmt_long(total as u64)) } else { String::new() };
            qtitle2.set_text(&if n == 0 { String::new() } else { format!("{n} {}{total_text}", if n == 1 { "song" } else { "songs" }) });
            qtitle2.set_visible(n > 0);
            has_upcoming2.set(p.index().map(|i| i + 1 < n).unwrap_or(n > 0));
            apply2();
            qscroll2.set_visible(n > 0);
            empty2.set_visible(n == 0);
            if let Some(i) = p.index() {
                let (lv, outer) = (lv2.clone(), outer_scroll.clone());
                glib::idle_add_local_once(move || {
                    let at = outer.vadjustment().value();
                    lv.scroll_to(i as u32, gtk::ListScrollFlags::NONE, None);
                    // revealing the current row must not scroll the whole panel (on a short window that hid the cover)
                    outer.vadjustment().set_value(at);
                });
            }
        }
    };
    for e in [Event::Track, Event::Queue] {
        update(e);
    }
    app.player.connect_weak(&outer, move |_, e| update(e));

    let panel = Panel {
        widget: outer.clone().upcast(),
        player_form,
        only_player: Rc::new(vec![meta.clone().upcast(), dock.clone().upcast(), collapse.upcast()]),
        only_context: Rc::new(vec![album.upcast(), close.upcast(), tabs.upcast(), sep.upcast()]),
        body: body.clone(),
        head: head.clone(),
        art_box: art_clamp.clone().upcast(),
        meta,
        dock,
        fmt,
        art: art_clamp,
        lyrics_page,
        tab_group,
        lyrics_on,
        apply,
    };
    panel.set_form(false);
    {
        let panel = panel.clone();
        outer.add_tick_callback(move |o, _| {
            let (w, h) = (o.width(), o.height());
            if w > 0 && h > 0 {
                panel.fit_art(w, h);
            }
            glib::ControlFlow::Continue
        });
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::format_line;

    #[test]
    fn format_line_is_codec_rate_and_grouped_bitrate() {
        assert_eq!(format_line(Some("flac"), Some(44100), Some(1012)).as_deref(), Some("FLAC · 44.1 kHz · 1,012 kbps"));
        assert_eq!(format_line(Some("mp3"), Some(48000), Some(320)).as_deref(), Some("MP3 · 48 kHz · 320 kbps"));
        assert_eq!(format_line(Some("mp3"), None, Some(320)).as_deref(), Some("MP3 · 320 kbps"));
        assert_eq!(format_line(Some("opus"), None, None).as_deref(), Some("OPUS"));
        assert_eq!(format_line(None, None, Some(1411)).as_deref(), Some("1,411 kbps"));
        assert_eq!(format_line(None, None, None), None);
        assert_eq!(format_line(Some(""), Some(0), Some(0)), None);
    }
}
