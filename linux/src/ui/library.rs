//! Library: Artists · Albums · Songs · Genres. The tab switcher lives in the shared header; this
//! page is a stack of the four views, each built the first time its tab is shown.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::lists::{self, Columns};
use super::widgets::*;
use super::App;
use crate::api::{Artist, Genre};
use crate::player::{Source, Track};
use crate::rt;

pub const TABS: [(&str, &str); 4] = [("artists", "Artists"), ("albums", "Albums"), ("songs", "Songs"), ("genres", "Genres")];

pub fn page(app: &Rc<App>, tabs: &adw::ToggleGroup) -> adw::NavigationPage {
    // the server's genre cleanup: ask in the background (at most every 10 minutes); the genre views rebuild if it changed
    super::genre_data::kick(app);
    let stack = gtk::Stack::new();
    stack.set_hhomogeneous(false);
    stack.set_transition_type(gtk::StackTransitionType::None);
    let show = {
        let (app, stack, tabs) = (app.clone(), stack.clone(), tabs.clone());
        Rc::new(move || {
            let name = tabs.active_name().map(|n| n.to_string()).unwrap_or_else(|| "artists".into());
            if stack.child_by_name(&name).is_none() {
                let view: gtk::Widget = match name.as_str() {
                    "artists" => artists_view(&app),
                    "songs" => songs_view(&app),
                    "genres" => genres_view(&app),
                    _ => albums_view(&app),
                };
                stack.add_named(&view, Some(&name));
            }
            stack.set_visible_child_name(&name);
        })
    };
    {
        let show = show.clone();
        tabs.connect_active_name_notify(move |_| show());
    }
    show();
    adw::NavigationPage::new(&stack, "Library")
}

/// "Albums  1,284" with room on the right for controls.
fn heading(title: &str) -> (gtk::Box, gtk::Label) {
    let row = hbox(10);
    row.set_margin_start(24);
    row.set_margin_end(24);
    row.set_margin_top(14);
    row.set_margin_bottom(8);
    let t = label(title, &["title-2"]);
    t.set_valign(gtk::Align::Center);
    row.append(&t);
    let count = label("", &["dim"]);
    count.set_valign(gtk::Align::Center);
    count.set_hexpand(true);
    row.append(&count);
    // Mobile view: the Library title and the selected tab already say where you are, so the row is just the controls.
    let (row_w, t_w, c_w) = (row.downgrade(), t.downgrade(), count.downgrade());
    super::shell::watch_class(move |class| match (row_w.upgrade(), t_w.upgrade(), c_w.upgrade()) {
        (Some(row), Some(t), Some(c)) => {
            let m = class.compact_bar();
            t.set_visible(!m);
            c.set_visible(!m);
            row.set_margin_start(if m { 12 } else { 24 });
            row.set_margin_end(if m { 12 } else { 24 });
            true
        }
        _ => false,
    });
    (row, count)
}

/// A segmented icon toggle for how a view is shown; the choice is remembered per view (`key`) in the config.
fn mode_toggle(app: &Rc<App>, key: &'static str, modes: &[(&str, &str, &str)]) -> adw::ToggleGroup {
    let g = adw::ToggleGroup::new();
    for (name, icon, tip) in modes {
        g.add(adw::Toggle::builder().name(*name).icon_name(*icon).tooltip(*tip).build());
    }
    let saved = app.config.borrow().library_view.get(key).cloned();
    let first = modes[0].0;
    let start = saved.filter(|m| modes.iter().any(|x| x.0 == m)).unwrap_or_else(|| first.to_string());
    g.set_active_name(Some(&start));
    let app = app.clone();
    g.connect_active_name_notify(move |g| {
        if let Some(n) = g.active_name() {
            let mut c = app.config.borrow_mut();
            c.library_view.insert(key.to_string(), n.to_string());
            crate::config::save_config(&c);
        }
    });
    g
}

const GRID_LIST: [(&str, &str, &str); 2] = [("grid", "view-grid-symbolic", "Grid"), ("list", "view-list-symbolic", "List")];

fn labelled_dropdown(name: &str, options: &[&str]) -> (gtk::Box, gtk::DropDown) {
    let b = hbox(6);
    b.add_css_class("pick");
    let cap = label(name, &["dim"]);
    b.append(&cap);
    let cap_w = cap.downgrade();
    super::shell::watch_class(move |class| match cap_w.upgrade() {
        Some(c) => {
            c.set_visible(!class.compact_bar());
            true
        }
        None => false,
    });
    let dd = gtk::DropDown::from_strings(options);
    b.append(&dd);
    (b, dd)
}

// ---------------------------------------------------------------- artists

fn letter_key(name: &str) -> (bool, String) {
    let n = name.trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    (!n.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false), n)
}

fn artists_view(app: &Rc<App>) -> gtk::Widget {
    let col = vbox(0);
    let (head, count) = heading("Artists");
    let mode = mode_toggle(app, "artists", &GRID_LIST);
    head.append(&mode);
    col.append(&head);
    let a = app.clone();
    let view = loadable(
        app,
        |c| async move { c.get_artists().await },
        move |mut artists: Vec<Artist>| {
            if artists.is_empty() {
                return empty_status("avatar-default-symbolic", "No artists yet", "").upcast();
            }
            artists.sort_by_key(|x| letter_key(&x.name));
            count.set_text(&group_digits(artists.len() as u64));
            let st = lists::store();
            lists::push_items(&st, artists);
            let grid = lists::artist_grid(&a, &st);
            grid.set_margin_start(4);
            grid.set_margin_end(4);
            grid.set_margin_bottom(16);
            let list = lists::artist_list(&a, &st);
            list.set_margin_start(12);
            list.set_margin_end(12);
            list.set_margin_bottom(16);
            let views = gtk::Stack::new();
            views.set_vexpand(true);
            views.set_hhomogeneous(false);
            views.add_named(&scrolled(&grid), Some("grid"));
            views.add_named(&scrolled(&list), Some("list"));
            let show = {
                let (views, mode) = (views.clone(), mode.clone());
                move || views.set_visible_child_name(&mode.active_name().unwrap_or_else(|| "grid".into()))
            };
            show();
            mode.connect_active_name_notify(move |_| show());
            views.upcast()
        },
    );
    col.append(&view);
    col.upcast()
}

// ---------------------------------------------------------------- albums

const SORTS: [(&str, &str); 6] = [
    ("Newest", "newest"),
    ("Name", "alphabeticalByName"),
    ("Artist", "alphabeticalByArtist"),
    ("Recently played", "recent"),
    ("Most played", "frequent"),
    ("Random", "random"),
];
const PAGE: u32 = 60;

fn albums_view(app: &Rc<App>) -> gtk::Widget {
    let col = vbox(0);
    let (head, count) = heading("Albums");

    let (show_box, show_dd) = labelled_dropdown("Show", &["All", "Favourites"]);
    let sort_names: Vec<&str> = SORTS.iter().map(|s| s.0).collect();
    let (sort_box, sort_dd) = labelled_dropdown("Sort", &sort_names);
    let mode = mode_toggle(app, "albums", &GRID_LIST);
    head.append(&show_box);
    head.append(&sort_box);
    head.append(&mode);
    col.append(&head);

    let store = lists::store();
    let grid = lists::album_grid(app, &store);
    grid.set_margin_start(4);
    grid.set_margin_end(4);
    grid.set_margin_bottom(16);
    let list = lists::album_list(app, &store);
    list.set_margin_start(12);
    list.set_margin_end(12);
    let grid_scroll = scrolled(&grid);
    let list_scroll = scrolled(&list);
    let views = gtk::Stack::new();
    views.set_vexpand(true);
    views.set_hhomogeneous(false);
    views.add_named(&grid_scroll, Some("grid"));
    views.add_named(&list_scroll, Some("list"));
    col.append(&views);
    {
        let views = views.clone();
        let show = move |m: &adw::ToggleGroup| views.set_visible_child_name(&m.active_name().unwrap_or_else(|| "grid".into()));
        show(&mode);
        mode.connect_active_name_notify(show);
    }
    let status = label("", &["dim"]);
    status.set_margin_start(24);
    status.set_margin_bottom(6);
    col.append(&status);

    // total album count: the sum of every artist's albums
    {
        let (client, count) = (app.client(), count.clone());
        glib::spawn_future_local(async move {
            if let Ok(artists) = rt::net(async move { client.get_artists().await }).await {
                let total: u32 = artists.iter().filter_map(|a| a.album_count).sum();
                if total > 0 {
                    count.set_text(&group_digits(total as u64));
                }
            }
        });
    }

    let offset = Rc::new(Cell::new(0u32));
    let busy = Rc::new(Cell::new(false));
    let gen = Rc::new(Cell::new(0u32));
    let more = Rc::new(Cell::new(true));
    #[allow(clippy::type_complexity)]
    let load: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));
    let f: Rc<dyn Fn(bool)> = {
        let (app, store, status, show_dd, sort_dd, offset, busy, gen, more) =
            (app.clone(), store.clone(), status.clone(), show_dd.clone(), sort_dd.clone(), offset.clone(), busy.clone(), gen.clone(), more.clone());
        Rc::new(move |reset: bool| {
            if reset {
                gen.set(gen.get() + 1);
                offset.set(0);
                more.set(true);
                store.remove_all();
            } else if busy.get() || !more.get() {
                return;
            }
            busy.set(true);
            status.set_text("Loading…");
            let favourites = show_dd.selected() == 1;
            sort_dd.set_sensitive(!favourites);
            let kind = if favourites { "starred" } else { SORTS[sort_dd.selected() as usize].1 };
            let my_gen = gen.get();
            let (app, store, status, offset, busy, gen, more) = (app.clone(), store.clone(), status.clone(), offset.clone(), busy.clone(), gen.clone(), more.clone());
            let client = app.client();
            let off = offset.get();
            glib::spawn_future_local(async move {
                let res = rt::net(async move { client.get_album_list(kind, PAGE, off, None).await }).await;
                if gen.get() != my_gen {
                    return;
                }
                busy.set(false);
                match res {
                    Ok(albums) => {
                        let n = albums.len() as u32;
                        lists::push_items(&store, albums);
                        offset.set(offset.get() + n);
                        more.set(n == PAGE && kind != "random");
                        status.set_text(if store.n_items() == 0 { if kind == "starred" { "No favourite albums yet." } else { "No albums." } } else { "" });
                    }
                    Err(e) => status.set_text(&format!("Couldn't load albums: {e}")),
                }
            });
        })
    };
    *load.borrow_mut() = Some(f.clone());
    for dd in [&show_dd, &sort_dd] {
        let f = f.clone();
        dd.connect_selected_notify(move |_| f(true));
    }
    for sc in [&grid_scroll, &list_scroll] {
        let f = f.clone();
        sc.connect_edge_reached(move |_, pos| {
            if pos == gtk::PositionType::Bottom {
                f(false);
            }
        });
    }
    f(true);
    col.upcast()
}

// ---------------------------------------------------------------- songs

const SONG_PAGE: u32 = 100;

fn songs_view(app: &Rc<App>) -> gtk::Widget {
    let col = vbox(0);
    let (head, count) = heading("Songs");
    col.append(&head);
    let store = lists::store();
    let table = lists::track_table(app, &store, Columns::Songs, {
        let (app, store) = (app.clone(), store.clone());
        move |i| {
            let tracks: Vec<Track> = (0..store.n_items()).filter_map(|n| lists::item_at::<Track>(&store, n)).collect();
            app.player.play_tracks(tracks, i as usize, Source::Other);
        }
    });
    table.set_margin_start(12);
    table.set_margin_end(12);
    table.set_margin_bottom(16);
    let sc = scrolled(&table);
    col.append(&sc);
    let status = label("", &["dim"]);
    status.set_margin_start(24);
    status.set_margin_bottom(6);
    col.append(&status);

    let offset = Rc::new(Cell::new(0u32));
    let busy = Rc::new(Cell::new(false));
    let more = Rc::new(Cell::new(true));
    let f: Rc<dyn Fn()> = {
        let (app, store, status, count, offset, busy, more) = (app.clone(), store.clone(), status.clone(), count.clone(), offset.clone(), busy.clone(), more.clone());
        Rc::new(move || {
            if busy.get() || !more.get() {
                return;
            }
            busy.set(true);
            status.set_text("Loading…");
            let (store, status, count, offset, busy, more) = (store.clone(), status.clone(), count.clone(), offset.clone(), busy.clone(), more.clone());
            let client = app.client();
            let off = offset.get();
            glib::spawn_future_local(async move {
                let res = rt::net(async move { client.get_songs(SONG_PAGE, off).await }).await;
                busy.set(false);
                match res {
                    Ok(songs) => {
                        let n = songs.len() as u32;
                        lists::push_items(&store, songs.iter().map(Track::from_song));
                        offset.set(off + n);
                        more.set(n == SONG_PAGE);
                        let total = store.n_items() as u64;
                        count.set_text(&format!("{}{}", group_digits(total), if more.get() { "+" } else { "" }));
                        status.set_text(if total == 0 { "No songs." } else { "" });
                    }
                    Err(e) => status.set_text(&format!("Couldn't load songs: {e}")),
                }
            });
        })
    };
    {
        let f = f.clone();
        sc.connect_edge_reached(move |_, pos| {
            if pos == gtk::PositionType::Bottom {
                f();
            }
        });
    }
    f();
    col.upcast()
}

// ---------------------------------------------------------------- genres

fn genres_view(app: &Rc<App>) -> gtk::Widget {
    let col = vbox(0);
    let (head, count) = heading("Genres");
    let mode = mode_toggle(app, "genres", &[("cards", "view-grid-symbolic", "Cards"), ("map", "network-workgroup-symbolic", "Map")]);
    head.append(&mode);
    col.append(&head);
    let a = app.clone();
    let view = loadable(
        app,
        |c| async move { c.get_genres().await },
        move |genres: Vec<Genre>| {
            // The server's cleaned genres when it has them (cache first), the raw tags otherwise. A refresh that finds a new
            // version rebuilds the content in place.
            let holder = vbox(0);
            holder.set_vexpand(true);
            let fill = {
                let (a, genres, count, mode, holder) = (a.clone(), genres.clone(), count.clone(), mode.clone(), holder.clone());
                Rc::new(move || {
                    while let Some(c) = holder.first_child() {
                        holder.remove(&c);
                    }
                    let store = super::genre_data::store(&a);
                    holder.append(&genres_content(&a, &genres, store, &count, &mode));
                })
            };
            fill();
            super::genre_data::subscribe(&a, &holder, {
                let fill = fill.clone();
                move || fill()
            });
            holder.upcast()
        },
    );
    col.append(&view);
    col.upcast()
}

fn genres_content(a: &Rc<App>, raw: &[Genre], store: Option<std::sync::Arc<crate::genre_clean::Store>>, count: &gtk::Label, mode: &adw::ToggleGroup) -> gtk::Widget {
    let store = store.filter(|s| s.ready());
    let genres = crate::genre_clean::view_list(store.as_deref(), raw);
    if genres.is_empty() {
        return empty_status("view-grid-symbolic", "No genres tagged", "Tag your music with genres and they show up here.").upcast();
    }
    count.set_text(&group_digits(genres.len() as u64));
    let st = lists::store();
    lists::push_items(&st, genres.clone());
    let grid = lists::genre_grid(a, &st);
    grid.set_margin_start(16);
    grid.set_margin_end(16);
    grid.set_margin_bottom(16);
    let views = gtk::Stack::new();
    views.set_vexpand(true);
    views.set_hhomogeneous(false);
    views.add_named(&scrolled(&grid), Some("cards"));
    // the map is built the first time it is shown
    let built = Rc::new(Cell::new(false));
    let show = {
        let (views, mode, a, raw, built) = (views.clone(), mode.clone(), a.clone(), raw.to_vec(), built.clone());
        move || {
            let name = mode.active_name().unwrap_or_else(|| "cards".into());
            if name == "map" && !built.get() {
                built.set(true);
                views.add_named(&super::genre_map_view::view(&a, &raw, store.clone()), Some("map"));
            }
            views.set_visible_child_name(&name);
        }
    };
    show();
    let id = mode.connect_active_name_notify(move |_| show());
    // the toggle outlives this content: drop the handler when the content goes
    let (mode, id) = (mode.clone(), std::cell::RefCell::new(Some(id)));
    views.connect_destroy(move |_| {
        if let Some(id) = id.borrow_mut().take() {
            mode.disconnect(id);
        }
    });
    views.upcast()
}
