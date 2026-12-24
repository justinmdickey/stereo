//! Virtualised lists: album/artist/genre tiles (`GtkGridView`), the album list view, and the track
//! table (`GtkColumnView`). Cells are recycled, so every cell keeps its current item in a small
//! state cell and re-renders from it on bind and on player events.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use super::layout::{cell_min, Class, CELL_GAP};
use super::selection::{self, Action, Picked};
use super::widgets::*;
use super::{shell, App};
use crate::api::{Album, Artist, Genre, Playlist};
use crate::art;
use crate::player::{Event, Track};

/// The item a recycled cell currently shows, plus nothing else: cells re-render from it.
pub type CellState<T> = Rc<RefCell<Option<T>>>;

fn boxed<T: 'static>(v: T) -> glib::BoxedAnyObject {
    glib::BoxedAnyObject::new(v)
}

fn unbox<T: Clone + 'static>(obj: &glib::Object) -> Option<T> {
    obj.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<T>().clone())
}

pub fn store() -> gio::ListStore {
    gio::ListStore::new::<glib::BoxedAnyObject>()
}

pub fn push_items<T: 'static>(store: &gio::ListStore, items: impl IntoIterator<Item = T>) {
    let v: Vec<glib::BoxedAnyObject> = items.into_iter().map(boxed).collect();
    store.splice(store.n_items(), 0, &v);
}

pub fn replace_items<T: 'static>(store: &gio::ListStore, items: impl IntoIterator<Item = T>) {
    let v: Vec<glib::BoxedAnyObject> = items.into_iter().map(boxed).collect();
    store.splice(0, store.n_items(), &v);
}

pub fn item_at<T: Clone + 'static>(store: &gio::ListStore, pos: u32) -> Option<T> {
    store.item(pos).and_then(|o| unbox::<T>(&o))
}

/// A list-item factory whose cells re-render on `events` (playing highlight, favourites).
/// `build` gets the cell's state (for click handlers) and returns the root widget and the parts
/// `refresh` needs; `refresh(parts, item, position)` runs on bind and on each matching event.
pub fn live_factory<T, W>(
    app: &Rc<App>,
    events: &'static [Event],
    build: impl Fn(&CellState<T>) -> (gtk::Widget, W) + 'static,
    refresh: impl Fn(&W, &T, u32) + 'static,
) -> gtk::SignalListItemFactory
where
    T: Clone + 'static,
    W: Clone + 'static,
{
    let factory = gtk::SignalListItemFactory::new();
    let refresh = Rc::new(refresh);
    #[allow(clippy::type_complexity)]
    let cells: Rc<RefCell<HashMap<usize, (CellState<T>, W)>>> = Rc::new(RefCell::new(HashMap::new()));
    let key = |li: &gtk::ListItem| li.as_ptr() as usize;
    {
        let (cells, refresh, app) = (cells.clone(), refresh.clone(), app.clone());
        factory.connect_setup(move |_, obj| {
            let Some(li) = obj.downcast_ref::<gtk::ListItem>() else { return };
            let state: CellState<T> = Rc::new(RefCell::new(None));
            let (widget, parts) = build(&state);
            li.set_child(Some(&widget));
            if !events.is_empty() {
                let (state, parts, refresh) = (state.clone(), parts.clone(), refresh.clone());
                let weak_li = li.downgrade();
                app.player.connect_weak(&widget, move |_, e| {
                    if !events.contains(&e) {
                        return;
                    }
                    let (Some(li), Some(t)) = (weak_li.upgrade(), state.borrow().clone()) else { return };
                    refresh(&parts, &t, li.position());
                });
            }
            cells.borrow_mut().insert(key(li), (state, parts));
        });
    }
    {
        let (cells, refresh) = (cells.clone(), refresh.clone());
        factory.connect_bind(move |_, obj| {
            let Some(li) = obj.downcast_ref::<gtk::ListItem>() else { return };
            let Some(t) = li.item().and_then(|o| unbox::<T>(&o)) else { return };
            let Some((state, parts)) = cells.borrow().get(&key(li)).cloned() else { return };
            *state.borrow_mut() = Some(t.clone());
            refresh(&parts, &t, li.position());
        });
    }
    {
        let cells = cells.clone();
        factory.connect_unbind(move |_, obj| {
            let Some(li) = obj.downcast_ref::<gtk::ListItem>() else { return };
            if let Some((state, _)) = cells.borrow().get(&key(li)) {
                *state.borrow_mut() = None;
            }
        });
    }
    factory.connect_teardown(move |_, obj| {
        if let Some(li) = obj.downcast_ref::<gtk::ListItem>() {
            cells.borrow_mut().remove(&key(li));
        }
    });
    factory
}

/// A vertical column that is as tall as its content, for stacking lists inside a scrolling page.
pub fn nested(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(child)
        .build()
}

/// `nested` for a track table: list views under-estimate their own natural height (rows that are
/// not realised yet count short), so the scroller gets an explicit height from the row count.
pub fn nested_table(table: &gtk::ColumnView, store: &gio::ListStore, columns: Columns) -> gtk::ScrolledWindow {
    const HEADER: i32 = 34;
    let row = columns.row_height();
    let sw = nested(table);
    let set = {
        let sw = sw.clone();
        move |n: u32| { let h = HEADER + row * n as i32 + 4; sw.set_min_content_height(h); sw.set_height_request(h) }
    };
    set(store.n_items());
    let set = Rc::new(set);
    store.connect_items_changed(move |s, _, _, _| set(s.n_items()));
    sw
}

/// Desktop (Compact and up): a click selects, double-click or Enter activates. Mobile view (Narrow, Phone): a tap acts.
/// `set(view, desktop)` flips the view's `single-click-activate` whenever the size class crosses 720 px.
fn follow_click_model<W: IsA<gtk::Widget>>(view: &W, set: impl Fn(&W, bool) + 'static) {
    let weak = view.downgrade();
    shell::watch_class(move |c| match weak.upgrade() {
        Some(v) => {
            set(&v, c >= Class::Compact);
            true
        }
        None => false,
    });
}

/// Justin 12-08: on the desktop a plain click on an album or artist opens it (Ctrl/Shift-click and rubber-band still
/// select). Mobile widths already activate on a single tap, so this only acts in the desktop click model.
fn open_on_click<T: Clone + 'static>(w: &impl IsA<gtk::Widget>, state: &CellState<T>, open: impl Fn(&T) + 'static) {
    let click = gtk::GestureClick::builder().button(gdk::BUTTON_PRIMARY).build();
    let state = state.clone();
    click.connect_released(move |g, n, _, _| {
        let mods = g.current_event_state();
        if n != 1 || mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK) {
            return;
        }
        if shell::current_class() < Class::Compact {
            return;
        }
        let item = state.borrow().clone();
        if let Some(t) = item {
            selection::clear();
            open(&t);
        }
    });
    w.add_controller(click);
}

// ---------------------------------------------------------------- albums

fn album_subtitle(a: &Album) -> String {
    let mut sub = Vec::new();
    if let Some(ar) = &a.artist {
        sub.push(ar.clone());
    }
    if let Some(y) = a.year.filter(|y| *y > 0) {
        sub.push(y.to_string());
    }
    sub.join(" · ")
}

pub fn is_playing_album(app: &App, a: &Album) -> bool {
    app.player.current().and_then(|t| t.album_id).as_deref() == Some(a.id.as_str())
}

#[derive(Clone)]
struct TileParts {
    pic: gtk::Picture,
    title: gtk::Label,
    sub: gtk::Label,
    pill: gtk::Widget,
    want: Rc<RefCell<String>>,
}

fn playing_pill() -> gtk::Box {
    let pill = hbox(4);
    pill.add_css_class("now-pill");
    pill.append(&gtk::Image::from_icon_name("media-playback-start-symbolic"));
    pill.append(&label("Playing", &[]));
    pill.set_halign(gtk::Align::Start);
    pill.set_valign(gtk::Align::End);
    pill.set_margin_start(8);
    pill.set_margin_bottom(8);
    pill
}

/// A tile's name or subtitle: fills the cell and ellipsizes inside it. Its natural width is one character, so a long
/// name never widens the cell (GridView sizes its columns from the cell's natural width).
fn tile_label(l: &gtk::Label) {
    l.set_width_chars(1);
    l.set_max_width_chars(1);
    l.set_halign(gtk::Align::Fill);
}

/// Tile root width = the class's cell minus the gap (the grid stylesheet gives every cell a half-gap margin), and the
/// cover frame inside it 16 px narrower (the tile's padding). Follows size class changes.
fn size_tile(root: &gtk::Box, frame: Option<&gtk::AspectFrame>) {
    let apply = |root: &gtk::Box, frame: Option<&gtk::AspectFrame>, c: Class| {
        let w = cell_min(c) - CELL_GAP;
        root.set_size_request(w, -1);
        if let Some(f) = frame {
            f.set_size_request(w - 16, w - 16);
        }
    };
    apply(root, frame, super::shell::current_class());
    let (r, f) = (root.downgrade(), frame.map(|f| f.downgrade()));
    super::shell::watch_class(move |c| match r.upgrade() {
        Some(root) => {
            apply(&root, f.as_ref().and_then(|f| f.upgrade()).as_ref(), c);
            true
        }
        None => false,
    });
}

/// The artist avatar: 176 px in Compact and wider, 144 in Narrow and Phone.
fn avatar_size(c: Class) -> i32 {
    match c {
        Class::Narrow | Class::Phone => 144,
        Class::Tiny => 112,
        _ => 176,
    }
}

/// Grid of square cover tiles: title, "artist · year", hover play button and "…" menu, and a
/// "Playing" mark on the album that is playing.
pub fn album_grid(app: &Rc<App>, store: &gio::ListStore) -> gtk::GridView {
    let app2 = app.clone();
    let factory = live_factory::<Album, TileParts>(
        app,
        &[Event::Track, Event::State],
        move |state| {
            let root = vbox(6);
            root.add_css_class("album-tile");
            {
                let app = app2.clone();
                open_on_click(&root, state, move |a: &Album| app.go_album(&a.id));
            }
            // 176 px minimum (8 px padding each side), then the cell stretches to fill the row.
            root.set_halign(gtk::Align::Fill);
            let overlay = gtk::Overlay::new();
            let pic = art::cover_flex();
            pic.set_hexpand(true);
            let frame = art::square_frame(&pic, 0);
            size_tile(&root, Some(&frame));
            overlay.set_child(Some(&frame));

            let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
            play.add_css_class("tile-play");
            play.set_halign(gtk::Align::End);
            play.set_valign(gtk::Align::End);
            play.set_margin_end(8);
            play.set_margin_bottom(8);
            play.set_tooltip_text(Some("Play"));
            {
                let (app, state) = (app2.clone(), state.clone());
                play.connect_clicked(move |_| {
                    if let Some(a) = state.borrow().clone() {
                        selection::run(&app, Picked::Albums(vec![a]), Action::Play);
                    }
                });
            }
            overlay.add_overlay(&play);

            let mb = more_button();
            mb.add_css_class("tile-menu");
            mb.set_halign(gtk::Align::End);
            mb.set_valign(gtk::Align::Start);
            mb.set_margin_end(8);
            mb.set_margin_top(8);
            {
                let (app, state) = (app2.clone(), state.clone());
                mb.set_create_popup_func(move |mb| {
                    if let Some(a) = state.borrow().clone() {
                        mb.set_popover(Some(&menu_popover(selection::album_menu_items(&app, &a))));
                    }
                });
            }
            overlay.add_overlay(&mb);
            let pill = playing_pill();
            overlay.add_overlay(&pill);
            root.append(&overlay);
            {
                let (app, state) = (app2.clone(), state.clone());
                selection::context_menu(&root, move || state.borrow().as_ref().map(|a| selection::album_menu_items(&app, a)).unwrap_or_default());
            }

            let title = ellipsized("", &["card-title"]);
            let sub = ellipsized("", &["dim", "caption"]);
            for l in [&title, &sub] {
                tile_label(l);
            }
            root.append(&title);
            root.append(&sub);
            let parts = TileParts { pic, title, sub, pill: pill.upcast(), want: Rc::new(RefCell::new(String::new())) };
            (root.upcast(), parts)
        },
        {
            let app = app.clone();
            move |p, a, _| {
                p.title.set_text(&a.name);
                p.sub.set_text(&album_subtitle(a));
                if *p.want.borrow() != a.art_id() {
                    if let Some(c) = app.client.borrow().as_ref() {
                        art::load_tracked(&p.pic, c, Some(a.art_id()), 480, &p.want);
                    }
                }
                let playing = is_playing_album(&app, a);
                p.pill.set_visible(playing);
                if playing {
                    p.title.add_css_class("accent");
                } else {
                    p.title.remove_css_class("accent");
                }
            }
        },
    );
    let sel = gtk::MultiSelection::new(Some(store.clone()));
    let gv = gtk::GridView::new(Some(sel.clone()), Some(factory));
    gv.set_min_columns(2);
    gv.set_max_columns(14);
    gv.set_enable_rubberband(true);
    gv.add_css_class("tiles");
    follow_click_model(&gv, |gv, desktop| gv.set_single_click_activate(!desktop));
    selection::attach(&gv, &sel, store, Picked::Albums);
    let (app, store) = (app.clone(), store.clone());
    gv.connect_activate(move |_, pos| {
        if let Some(a) = item_at::<Album>(&store, pos) {
            app.go_album(&a.id);
        }
    });
    gv
}

/// The same albums as rows: small cover, title, artist, year.
pub fn album_list(app: &Rc<App>, store: &gio::ListStore) -> gtk::ListView {
    #[derive(Clone)]
    struct Parts {
        pic: gtk::Picture,
        title: gtk::Label,
        sub: gtk::Label,
        year: gtk::Label,
        want: Rc<RefCell<String>>,
    }
    let app2 = app.clone();
    let factory = live_factory::<Album, Parts>(
        app,
        &[Event::Track, Event::State],
        move |state| {
            let row = hbox(12);
            row.add_css_class("album-row");
            {
                let app = app2.clone();
                open_on_click(&row, state, move |a: &Album| app.go_album(&a.id));
            }
            {
                let (app, state) = (app2.clone(), state.clone());
                selection::context_menu(&row, move || state.borrow().as_ref().map(|a| selection::album_menu_items(&app, a)).unwrap_or_default());
            }
            let pic = art::cover(56);
            row.append(&pic);
            let col = vbox(1);
            col.set_hexpand(true);
            col.set_valign(gtk::Align::Center);
            let title = ellipsized("", &["track-title"]);
            title.set_width_chars(1);
            let sub = ellipsized("", &["dim", "caption"]);
            sub.set_width_chars(1);
            col.append(&title);
            col.append(&sub);
            row.append(&col);
            let year = label("", &["time"]);
            year.set_valign(gtk::Align::Center);
            row.append(&year);
            row.append(&chevron());
            (row.upcast(), Parts { pic, title, sub, year, want: Rc::new(RefCell::new(String::new())) })
        },
        {
            let app = app.clone();
            move |p, a, _| {
                p.title.set_text(&a.name);
                p.sub.set_text(a.artist.as_deref().unwrap_or(""));
                p.year.set_text(&a.year.filter(|y| *y > 0).map(|y| y.to_string()).unwrap_or_default());
                if *p.want.borrow() != a.art_id() {
                    if let Some(c) = app.client.borrow().as_ref() {
                        art::load_tracked(&p.pic, c, Some(a.art_id()), 96, &p.want);
                    }
                }
                if is_playing_album(&app, a) {
                    p.title.add_css_class("playing");
                } else {
                    p.title.remove_css_class("playing");
                }
            }
        },
    );
    let sel = gtk::MultiSelection::new(Some(store.clone()));
    let lv = gtk::ListView::new(Some(sel.clone()), Some(factory));
    lv.set_enable_rubberband(true);
    lv.add_css_class("rows");
    follow_click_model(&lv, |lv, desktop| lv.set_single_click_activate(!desktop));
    selection::attach(&lv, &sel, store, Picked::Albums);
    let (app, store) = (app.clone(), store.clone());
    lv.connect_activate(move |_, pos| {
        if let Some(a) = item_at::<Album>(&store, pos) {
            app.go_album(&a.id);
        }
    });
    lv
}

// ---------------------------------------------------------------- artists, genres

pub fn artist_grid(app: &Rc<App>, store: &gio::ListStore) -> gtk::GridView {
    #[derive(Clone)]
    struct Parts {
        avatar: adw::Avatar,
        name: gtk::Label,
        sub: gtk::Label,
        want: Rc<RefCell<String>>,
    }
    let (app2, app3) = (app.clone(), app.clone());
    let factory = live_factory::<Artist, Parts>(
        app,
        &[],
        move |state| {
            let root = vbox(6);
            root.add_css_class("artist-tile");
            {
                let app = app3.clone();
                open_on_click(&root, state, move |a: &Artist| app.go_artist(&a.id));
            }
            root.set_halign(gtk::Align::Fill);
            size_tile(&root, None);
            // A fixed 176 px circle (144 on Narrow and Phone) centred in the cell, with the hover play button and "…" menu at its corners.
            let avatar = adw::Avatar::new(176, None, true);
            {
                let w = avatar.downgrade();
                super::shell::watch_class(move |c| match w.upgrade() {
                    Some(a) => {
                        a.set_size(avatar_size(c));
                        true
                    }
                    None => false,
                });
            }
            let overlay = gtk::Overlay::new();
            overlay.set_halign(gtk::Align::Center);
            overlay.set_child(Some(&avatar));
            let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
            play.add_css_class("tile-play");
            play.set_halign(gtk::Align::End);
            play.set_valign(gtk::Align::End);
            play.set_margin_end(2);
            play.set_margin_bottom(2);
            play.set_tooltip_text(Some("Play"));
            {
                let (app, state) = (app3.clone(), state.clone());
                play.connect_clicked(move |_| {
                    if let Some(a) = state.borrow().clone() {
                        selection::run(&app, Picked::Artists(vec![a]), Action::Play);
                    }
                });
            }
            overlay.add_overlay(&play);
            let mb = more_button();
            mb.add_css_class("tile-menu");
            mb.set_halign(gtk::Align::End);
            mb.set_valign(gtk::Align::Start);
            mb.set_margin_end(2);
            mb.set_margin_top(2);
            {
                let (app, state) = (app3.clone(), state.clone());
                mb.set_create_popup_func(move |mb| {
                    if let Some(a) = state.borrow().clone() {
                        mb.set_popover(Some(&menu_popover(selection::artist_menu_items(&app, &a, true))));
                    }
                });
            }
            overlay.add_overlay(&mb);
            root.append(&overlay);
            {
                let (app, state) = (app3.clone(), state.clone());
                selection::context_menu(&root, move || state.borrow().as_ref().map(|a| selection::artist_menu_items(&app, a, true)).unwrap_or_default());
            }
            // Every cell is the same width: long names ellipsize inside it instead of widening their column.
            let name = ellipsized("", &["card-title"]);
            let sub = ellipsized("", &["dim", "caption"]);
            for l in [&name, &sub] {
                tile_label(l);
                l.set_xalign(0.5);
            }
            root.append(&name);
            root.append(&sub);
            (root.upcast(), Parts { avatar, name, sub, want: Rc::new(RefCell::new(String::new())) })
        },
        move |p, a, _| {
            p.avatar.set_text(Some(&a.name));
            if let Some(c) = app2.client.borrow().as_ref() {
                art::load_avatar(&p.avatar, c, a.cover_art.as_deref(), 300, &p.want);
            }
            p.name.set_text(&a.name);
            let n = a.album_count.unwrap_or(0);
            p.sub.set_text(&if n == 0 { String::new() } else { format!("{n} {}", if n == 1 { "album" } else { "albums" }) });
        },
    );
    let sel = gtk::MultiSelection::new(Some(store.clone()));
    let gv = gtk::GridView::new(Some(sel.clone()), Some(factory));
    gv.set_min_columns(2);
    gv.set_max_columns(14);
    gv.set_enable_rubberband(true);
    gv.add_css_class("tiles");
    follow_click_model(&gv, |gv, desktop| gv.set_single_click_activate(!desktop));
    selection::attach(&gv, &sel, store, Picked::Artists);
    let (app, store) = (app.clone(), store.clone());
    gv.connect_activate(move |_, pos| {
        if let Some(a) = item_at::<Artist>(&store, pos) {
            app.go_artist(&a.id);
        }
    });
    gv
}

/// The same artists as rows: round photo, name, album count.
pub fn artist_list(app: &Rc<App>, store: &gio::ListStore) -> gtk::ListView {
    #[derive(Clone)]
    struct Parts {
        avatar: adw::Avatar,
        name: gtk::Label,
        sub: gtk::Label,
        want: Rc<RefCell<String>>,
    }
    let app2 = app.clone();
    let factory = live_factory::<Artist, Parts>(
        app,
        &[],
        {
            let app = app.clone();
            move |state| {
                let row = hbox(12);
                row.add_css_class("album-row");
                {
                    let app = app.clone();
                    open_on_click(&row, state, move |a: &Artist| app.go_artist(&a.id));
                }
                {
                    let (app, state) = (app.clone(), state.clone());
                    selection::context_menu(&row, move || state.borrow().as_ref().map(|a| selection::artist_menu_items(&app, a, true)).unwrap_or_default());
                }
                let avatar = adw::Avatar::new(56, None, true);
                row.append(&avatar);
                let name = ellipsized("", &["track-title"]);
                name.set_width_chars(1);
                name.set_hexpand(true);
                name.set_valign(gtk::Align::Center);
                row.append(&name);
                let sub = label("", &["dim"]);
                sub.set_valign(gtk::Align::Center);
                row.append(&sub);
                row.append(&chevron());
                (row.upcast(), Parts { avatar, name, sub, want: Rc::new(RefCell::new(String::new())) })
            }
        },
        move |p, a, _| {
            p.avatar.set_text(Some(&a.name));
            if let Some(c) = app2.client.borrow().as_ref() {
                art::load_avatar(&p.avatar, c, a.cover_art.as_deref(), 112, &p.want);
            }
            p.name.set_text(&a.name);
            let n = a.album_count.unwrap_or(0);
            p.sub.set_text(&if n == 0 { String::new() } else { format!("{n} {}", if n == 1 { "album" } else { "albums" }) });
        },
    );
    let sel = gtk::MultiSelection::new(Some(store.clone()));
    let lv = gtk::ListView::new(Some(sel.clone()), Some(factory));
    lv.set_enable_rubberband(true);
    lv.add_css_class("rows");
    follow_click_model(&lv, |lv, desktop| lv.set_single_click_activate(!desktop));
    selection::attach(&lv, &sel, store, Picked::Artists);
    let (app, store) = (app.clone(), store.clone());
    lv.connect_activate(move |_, pos| {
        if let Some(a) = item_at::<Artist>(&store, pos) {
            app.go_artist(&a.id);
        }
    });
    lv
}

pub fn genre_grid(app: &Rc<App>, store: &gio::ListStore) -> gtk::GridView {
    #[derive(Clone)]
    struct Parts {
        name: gtk::Label,
        sub: gtk::Label,
    }
    let factory = live_factory::<Genre, Parts>(
        app,
        &[],
        |_| {
            let col = vbox(2);
            col.add_css_class("genre-card");
            col.set_size_request(220, -1);
            let name = ellipsized("", &["heading"]);
            name.set_width_chars(1);
            let sub = ellipsized("", &["dim", "caption"]);
            sub.set_width_chars(1);
            col.append(&name);
            col.append(&sub);
            (col.upcast(), Parts { name, sub })
        },
        |p, g, _| {
            p.name.set_text(&g.value);
            p.sub.set_text(&format!("{} albums · {} songs", g.album_count, g.song_count));
        },
    );
    let gv = gtk::GridView::new(Some(gtk::NoSelection::new(Some(store.clone()))), Some(factory));
    gv.set_min_columns(1);
    gv.set_max_columns(6);
    gv.set_single_click_activate(true);
    gv.add_css_class("tiles");
    let (app, store) = (app.clone(), store.clone());
    gv.connect_activate(move |_, pos| {
        if let Some(g) = item_at::<Genre>(&store, pos) {
            app.go_genre(&g.value);
        }
    });
    gv
}

pub fn playlist_grid(app: &Rc<App>, store: &gio::ListStore) -> gtk::GridView {
    #[derive(Clone)]
    struct Parts {
        pic: gtk::Picture,
        name: gtk::Label,
        sub: gtk::Label,
        want: Rc<RefCell<String>>,
    }
    let factory = live_factory::<Playlist, Parts>(
        app,
        &[],
        {
            let app = app.clone();
            move |state| {
            let root = vbox(6);
            root.add_css_class("album-tile");
            root.set_halign(gtk::Align::Fill);
            let pic = art::cover_flex();
            pic.set_hexpand(true);
            // The "…" menu (Start radio) over the cover's top right corner, as on the album tiles.
            let overlay = gtk::Overlay::new();
            let frame = art::square_frame(&pic, 0);
            size_tile(&root, Some(&frame));
            overlay.set_child(Some(&frame));
            let mb = more_button();
            mb.add_css_class("tile-menu");
            mb.set_halign(gtk::Align::End);
            mb.set_valign(gtk::Align::Start);
            mb.set_margin_end(8);
            mb.set_margin_top(8);
            {
                let (app, state) = (app.clone(), state.clone());
                mb.set_create_popup_func(move |mb| {
                    if let Some(p) = state.borrow().clone() {
                        mb.set_popover(Some(&menu_popover(selection::playlist_menu_items(&app, &p))));
                    }
                });
            }
            overlay.add_overlay(&mb);
            root.append(&overlay);
            {
                let (app, state) = (app.clone(), state.clone());
                selection::context_menu(&root, move || state.borrow().as_ref().map(|p| selection::playlist_menu_items(&app, p)).unwrap_or_default());
            }
            let name = ellipsized("", &["card-title"]);
            let sub = ellipsized("", &["dim", "caption"]);
            for l in [&name, &sub] {
                tile_label(l);
            }
            root.append(&name);
            root.append(&sub);
            (root.upcast(), Parts { pic, name, sub, want: Rc::new(RefCell::new(String::new())) })
            }
        },
        {
            let app = app.clone();
            move |p, pl, _| {
                p.name.set_text(&pl.name);
                let n = pl.song_count.unwrap_or(0);
                let mut sub = format!("{n} {}", if n == 1 { "song" } else { "songs" });
                if let Some(d) = pl.duration.filter(|d| *d > 0) {
                    sub.push_str(&format!(" · {}", fmt_long(d as u64)));
                }
                p.sub.set_text(&sub);
                let art_id = pl.cover_art.clone().unwrap_or_default();
                if *p.want.borrow() != art_id {
                    if let Some(c) = app.client.borrow().as_ref() {
                        art::load_tracked(&p.pic, c, Some(&art_id), 480, &p.want);
                    }
                }
            }
        },
    );
    let gv = gtk::GridView::new(Some(gtk::NoSelection::new(Some(store.clone()))), Some(factory));
    gv.set_min_columns(2);
    gv.set_max_columns(14);
    gv.set_single_click_activate(true);
    gv.add_css_class("tiles");
    let (app, store) = (app.clone(), store.clone());
    gv.connect_activate(move |_, pos| {
        if let Some(p) = item_at::<Playlist>(&store, pos) {
            app.go_playlist(&p.id);
        }
    });
    gv
}

// ---------------------------------------------------------------- track table

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Columns {
    /// # · Title · Plays · favourite · Time (a whole album: track numbers, no thumbnails).
    Album,
    /// Thumbnail + title over artist · Album (wide layouts only) · favourite · Time (songs, playlists, search).
    Songs,
}

impl Columns {
    /// Row height in px: thumbnail rows are taller.
    pub fn row_height(self) -> i32 {
        match self {
            Columns::Album => 50,
            Columns::Songs => 58,
        }
    }
}

/// Below this width the Album column is hidden (the table is narrower than the window: the nav sidebar and the
/// now-playing panel take their share).
const ALBUM_COLUMN_MIN_WIDTH: f64 = 700.0;
/// Logical size of a list thumbnail, and the size asked of the server (small, so lists stay fast; 96 is also what
/// Up next and album rows use, so they share the disk cache).
pub const THUMB: i32 = 48;
pub const THUMB_PX: u32 = 96;

pub fn track_store(tracks: &[Track]) -> gio::ListStore {
    let s = store();
    push_items(&s, tracks.iter().cloned());
    s
}

fn is_current(app: &App, t: &Track) -> bool {
    app.player.current().map(|c| c.id == t.id).unwrap_or(false)
}

/// Hover-only controls are desktop things: in the mobile view they are gone, so a tap reaches the row.
fn desktop_only(w: &impl IsA<gtk::Widget>) {
    let weak = w.upcast_ref::<gtk::Widget>().downgrade();
    shell::watch_class(move |c| match weak.upgrade() {
        Some(w) => {
            w.set_visible(c >= Class::Compact);
            true
        }
        None => false,
    });
}

/// Right-click on a song cell opens the song's "…" menu.
fn track_context(app: &Rc<App>, w: &impl IsA<gtk::Widget>, state: &CellState<Track>) {
    let (app, state) = (app.clone(), state.clone());
    selection::context_menu(w, move || state.borrow().as_ref().map(|t| track_menu_items(&app, t)).unwrap_or_default());
}

/// Plays the table from a row (the row's play button, like a double-click).
type PlayAt = Rc<dyn Fn(u32)>;

fn text_column<F>(app: &Rc<App>, title: &str, width: Option<i32>, expand: bool, right: bool, text: F, mark_current: bool) -> gtk::ColumnViewColumn
where
    F: Fn(&Track, u32) -> String + 'static,
{
    #[derive(Clone)]
    struct Parts(gtk::Label);
    let app2 = app.clone();
    let factory = live_factory::<Track, Parts>(
        app,
        if mark_current { &[Event::Track, Event::State] } else { &[] },
        move |state| {
            let l = ellipsized("", &[]);
            track_context(&app2, &l, state);
            l.set_width_chars(1);
            l.set_valign(gtk::Align::Center);
            if expand {
                l.set_size_request(96, -1);
            }
            if right {
                l.set_xalign(1.0);
                l.set_halign(gtk::Align::End);
                l.add_css_class("time");
            }
            (l.clone().upcast(), Parts(l))
        },
        {
            let app = app.clone();
            move |p, t, pos| {
                p.0.set_text(&text(t, pos));
                if mark_current && is_current(&app, t) {
                    p.0.add_css_class("playing");
                } else {
                    p.0.remove_css_class("playing");
                }
            }
        },
    );
    let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_expand(expand);
    if let Some(w) = width {
        col.set_fixed_width(w);
    }
    col
}

/// Thumbnail + title with the artist underneath (Spotify-style); the playing song gets an accent title and a play
/// mark over its thumbnail.
fn song_column(app: &Rc<App>, play_at: PlayAt) -> gtk::ColumnViewColumn {
    #[derive(Clone)]
    struct Parts {
        pic: gtk::Picture,
        now: gtk::Image,
        title: gtk::Label,
        artist: gtk::Label,
        want: Rc<RefCell<String>>,
        pos: Rc<Cell<u32>>,
    }
    let app2 = app.clone();
    let factory = live_factory::<Track, Parts>(
        app,
        &[Event::Track, Event::State],
        move |state| {
            let pos = Rc::new(Cell::new(0u32));
            let row = hbox(12);
            track_context(&app2, &row, state);
            row.set_valign(gtk::Align::Center);
            let pic = art::cover(THUMB);
            pic.add_css_class("thumb");
            let overlay = gtk::Overlay::new();
            overlay.set_child(Some(&pic));
            overlay.set_valign(gtk::Align::Center);
            let now = gtk::Image::from_icon_name("media-playback-start-symbolic");
            now.add_css_class("thumb-now");
            now.set_size_request(THUMB, THUMB);
            now.set_halign(gtk::Align::Center);
            now.set_valign(gtk::Align::Center);
            now.set_can_target(false);
            overlay.add_overlay(&now);
            // The row's play affordance: a play button over the thumbnail while the row is hovered.
            let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
            play.add_css_class("thumb-play");
            play.set_size_request(THUMB, THUMB);
            play.set_tooltip_text(Some("Play"));
            desktop_only(&play);
            {
                let (pos, play_at) = (pos.clone(), play_at.clone());
                play.connect_clicked(move |_| play_at(pos.get()));
            }
            overlay.add_overlay(&play);
            row.append(&overlay);
            let col = vbox(1);
            col.set_hexpand(true);
            col.set_valign(gtk::Align::Center);
            let title = ellipsized("", &["track-title"]);
            title.set_width_chars(1);
            let artist = ellipsized("", &["dim", "caption"]);
            artist.set_width_chars(1);
            col.append(&title);
            col.append(&artist);
            row.append(&col);
            (row.upcast(), Parts { pic, now, title, artist, want: Rc::new(RefCell::new(String::new())), pos })
        },
        {
            let app = app.clone();
            move |p, t, pos| {
                p.pos.set(pos);
                p.title.set_text(&t.title);
                match &t.why {
                    // Mix pages: "artist · why" with the reason in the mix tint (Android MixScreen).
                    Some(why) => {
                        let (a, w) = (gtk::glib::markup_escape_text(&t.artist), gtk::glib::markup_escape_text(why));
                        p.artist.set_markup(&format!("{a} · <span foreground=\"#B8952F\">{w}</span>"));
                    }
                    None => p.artist.set_text(&t.artist),
                }
                p.artist.set_visible(!t.artist.is_empty() || t.why.is_some());
                let key = t.cover_art.clone().unwrap_or_default();
                if *p.want.borrow() != key {
                    match (app.client.borrow().as_ref(), t.is_dj()) {
                        (Some(c), false) => art::load_tracked(&p.pic, c, t.cover_art.as_deref(), THUMB_PX, &p.want),
                        _ => {
                            *p.want.borrow_mut() = key;
                            art::show_placeholder(&p.pic);
                        }
                    }
                }
                if is_current(&app, t) {
                    p.title.add_css_class("playing");
                    p.now.set_icon_name(Some(if app.player.is_playing() { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" }));
                    p.now.set_visible(true);
                } else {
                    p.title.remove_css_class("playing");
                    p.now.set_visible(false);
                }
            }
        },
    );
    let col = gtk::ColumnViewColumn::new(Some("Title"), Some(factory));
    col.set_expand(true);
    col
}

fn number_column(app: &Rc<App>, play_at: PlayAt) -> gtk::ColumnViewColumn {
    #[derive(Clone)]
    struct Parts {
        stack: gtk::Stack,
        num: gtk::Label,
        icon: gtk::Image,
        pos: Rc<Cell<u32>>,
    }
    let app2 = app.clone();
    let factory = live_factory::<Track, Parts>(
        app,
        &[Event::Track, Event::State],
        move |state| {
            let pos = Rc::new(Cell::new(0u32));
            let stack = gtk::Stack::new();
            let num = label("", &["track-num"]);
            num.set_xalign(1.0);
            num.set_halign(gtk::Align::End);
            let icon = gtk::Image::from_icon_name("media-playback-start-symbolic");
            icon.add_css_class("accent");
            icon.set_halign(gtk::Align::End);
            stack.add_named(&num, Some("num"));
            stack.add_named(&icon, Some("icon"));
            stack.set_valign(gtk::Align::Center);
            // The row's play affordance: a play button over the number while the row is hovered.
            let cell = gtk::Overlay::new();
            cell.set_child(Some(&stack));
            let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
            play.add_css_class("num-play");
            play.set_halign(gtk::Align::End);
            play.set_valign(gtk::Align::Center);
            play.set_tooltip_text(Some("Play"));
            desktop_only(&play);
            {
                let (pos, play_at) = (pos.clone(), play_at.clone());
                play.connect_clicked(move |_| play_at(pos.get()));
            }
            cell.add_overlay(&play);
            track_context(&app2, &cell, state);
            (cell.upcast(), Parts { stack, num, icon, pos })
        },
        {
            let app = app.clone();
            move |p, t, pos| {
                p.pos.set(pos);
                p.num.set_text(&(pos + 1).to_string());
                if is_current(&app, t) {
                    p.icon.set_icon_name(Some(if app.player.is_playing() { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" }));
                    p.stack.set_visible_child_name("icon");
                } else {
                    p.stack.set_visible_child_name("num");
                }
            }
        },
    );
    let col = gtk::ColumnViewColumn::new(Some("#"), Some(factory));
    col.set_fixed_width(44);
    col
}

fn heart_column(app: &Rc<App>) -> gtk::ColumnViewColumn {
    #[derive(Clone)]
    struct Parts(gtk::Button);
    let factory = live_factory::<Track, Parts>(
        app,
        &[Event::Starred],
        {
            let app = app.clone();
            move |state: &CellState<Track>| {
                let b = heart_button("Favorite");
                b.add_css_class("heart");
                b.set_valign(gtk::Align::Center);
                b.set_halign(gtk::Align::Center);
                let (app, state) = (app.clone(), state.clone());
                b.connect_clicked(move |_| {
                    if let Some(t) = state.borrow().clone() {
                        app.set_starred(&t.id, !app.is_starred(&t));
                    }
                });
                (b.clone().upcast(), Parts(b))
            }
        },
        {
            let app = app.clone();
            move |p, t, _| {
                let on = app.is_starred(t);
                set_heart(&p.0, on);
                p.0.set_visible(!t.is_dj());
            }
        },
    );
    let col = gtk::ColumnViewColumn::new(None, Some(factory));
    col.set_fixed_width(48);
    col
}

fn menu_column(app: &Rc<App>) -> gtk::ColumnViewColumn {
    #[derive(Clone)]
    struct Parts;
    let factory = live_factory::<Track, Parts>(
        app,
        &[],
        {
            let app = app.clone();
            move |state: &CellState<Track>| {
                let mb = more_button();
                let (app, state) = (app.clone(), state.clone());
                mb.set_create_popup_func(move |mb| {
                    if let Some(t) = state.borrow().clone() {
                        mb.set_popover(Some(&menu_popover(track_menu_items(&app, &t))));
                    }
                });
                (mb.upcast(), Parts)
            }
        },
        |_, _, _| {},
    );
    let col = gtk::ColumnViewColumn::new(None, Some(factory));
    col.set_fixed_width(48);
    col
}

/// The track table. `on_activate(i)` gets the row index when a row is activated (double-click or Enter, or its play
/// button; a single tap in the mobile view). A single click selects (Ctrl toggles, Shift selects a range).
pub fn track_table(app: &Rc<App>, store: &gio::ListStore, columns: Columns, on_activate: impl Fn(u32) + 'static) -> gtk::ColumnView {
    let on_activate: PlayAt = Rc::new(on_activate);
    let sel = gtk::MultiSelection::new(Some(store.clone()));
    let cv = gtk::ColumnView::new(Some(sel.clone()));
    cv.add_css_class("track-table");
    cv.set_enable_rubberband(true);
    follow_click_model(&cv, |cv, desktop| cv.set_single_click_activate(!desktop));
    cv.set_show_column_separators(false);
    cv.set_show_row_separators(false);
    match columns {
        Columns::Album => {
            cv.append_column(&number_column(app, on_activate.clone()));
            cv.append_column(&text_column(app, "Title", None, true, false, |t, _| t.title.clone(), true));
            let plays = text_column(app, "Plays", Some(70), false, true, |t, _| if t.play_count > 0 { t.play_count.to_string() } else { String::new() }, false);
            cv.append_column(&plays);
            // Narrow and Phone have no room for a play-count column beside the title (the table must fit 360 px).
            let plays = plays.downgrade();
            super::shell::watch_class(move |c| match plays.upgrade() {
                Some(col) => {
                    col.set_visible(c >= Class::Compact);
                    true
                }
                None => false,
            });
        }
        Columns::Songs => {
            cv.add_css_class("with-thumbs");
            cv.append_column(&song_column(app, on_activate.clone()));
            let album = text_column(app, "Album", None, true, false, |t, _| t.album.clone().unwrap_or_default(), false);
            cv.append_column(&album);
            // Album gets its own column only when there is room. Two things must hold: the size class has the room (never
            // under 720 px, whatever the scroller reports: inside a `nested` scroller the adjustment's page size can be 0,
            // which used to read as "plenty of room" and starved the title), and the scroller is at least 700 px wide.
            let class_ok = Rc::new(Cell::new(shell::current_class() >= Class::Compact));
            let width = Rc::new(Cell::new(0.0f64));
            let apply = {
                let (album, class_ok, width) = (album.downgrade(), class_ok.clone(), width.clone());
                Rc::new(move || match album.upgrade() {
                    Some(col) => {
                        col.set_visible(album_column_fits(class_ok.get(), width.get()));
                        true
                    }
                    None => false,
                })
            };
            apply();
            {
                let apply = apply.clone();
                shell::watch_class(move |c| {
                    class_ok.set(c >= Class::Compact);
                    apply()
                });
            }
            let attached = Rc::new(Cell::new(false));
            cv.connect_realize(move |cv| {
                if attached.replace(true) {
                    return;
                }
                let Some(adj) = cv.hadjustment() else { return };
                width.set(adj.page_size());
                apply();
                let (width, apply) = (width.clone(), apply.clone());
                adj.connect_page_size_notify(move |a| {
                    width.set(a.page_size());
                    apply();
                });
            });
        }
    }
    cv.append_column(&heart_column(app));
    let time = text_column(app, "Time", Some(70), false, true, |t, _| t.duration.map(|d| fmt_time(d as u64)).unwrap_or_default(), false);
    cv.append_column(&time);
    {
        // Under 360 px the row is title, heart and menu; the duration is on the track's own page in Now Playing.
        let time = time.downgrade();
        shell::watch_class(move |c| match time.upgrade() {
            Some(col) => {
                col.set_visible(c != Class::Tiny);
                true
            }
            None => false,
        });
    }
    cv.append_column(&menu_column(app));
    selection::attach(&cv, &sel, store, Picked::Tracks);
    cv.connect_activate(move |_, pos| on_activate(pos));
    cv
}

/// Whether the Album column fits: the size class allows it and the scroller (0 = not measured yet) is wide enough.
pub fn album_column_fits(class_ok: bool, scroller_width: f64) -> bool {
    class_ok && (scroller_width <= 0.0 || scroller_width >= ALBUM_COLUMN_MIN_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_column_never_shows_in_the_mobile_view() {
        // The 400 px bug: the page size read 0 (not measured), which used to mean "show it".
        assert!(!album_column_fits(false, 0.0));
        assert!(!album_column_fits(false, 900.0));
        assert!(album_column_fits(true, 0.0));
        assert!(album_column_fits(true, 700.0));
        assert!(!album_column_fits(true, 699.0));
    }
}
