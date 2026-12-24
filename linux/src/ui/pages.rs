//! Detail pages: album, artist, genre.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::lists::{self, Columns};
use super::selection::{self, Action, Picked};
use super::widgets::*;
use super::{shell, App};
use crate::api::{Album, Artist};
use crate::art;
use crate::player::{Source, Track};
use crate::rt;

/// An album's songs as tracks, in disc/track order.
/// The "Playing from" source for playing this album's own songs.
pub fn album_source(album: &Album) -> Source {
    Source::Album { id: album.id.clone(), name: album.name.clone() }
}

pub fn tracks_of(album: &Album) -> Vec<Track> {
    crate::order::album_tracks(album)
}

pub fn title_label(text: &str) -> gtk::Label {
    // 26 px in Wide to Compact, 20 px in Narrow and Phone (style.css, `.page-title`)
    let l = label(text, &["title-1", "page-title"]);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    // two lines, then an ellipsis
    l.set_lines(2);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l
}

type TitleSetter = Rc<dyn Fn(&str)>;

/// A page whose title follows its loaded content (the shared header shows it in the breadcrumb).
fn titled_page(default: &str, build: impl FnOnce(TitleSetter) -> gtk::Stack) -> adw::NavigationPage {
    let cell: Rc<RefCell<Option<glib::WeakRef<adw::NavigationPage>>>> = Rc::new(RefCell::new(None));
    let setter: TitleSetter = {
        let cell = cell.clone();
        Rc::new(move |t: &str| {
            if let Some(p) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                p.set_title(t);
            }
        })
    };
    let view = build(setter);
    let page = nav_page(default, &view);
    *cell.borrow_mut() = Some(page.downgrade());
    page
}

// ---------------------------------------------------------------- album

pub fn album_page(app: &Rc<App>, id: &str) -> adw::NavigationPage {
    let a = app.clone();
    let id = id.to_string();
    titled_page("Album", |set_title| {
        loadable(
            app,
            move |c| {
                let id = id.clone();
                async move { c.get_album(&id).await }
            },
            move |album| {
                set_title(&album.name);
                render_album(&a, album)
            },
        )
    })
}

/// Page header: square art on the left, the info and actions to its right (always, at every width).
pub fn page_header(art: &impl IsA<gtk::Widget>, info: &impl IsA<gtk::Widget>) -> gtk::Box {
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    h.set_margin_top(24);
    h.set_margin_bottom(16);
    // Narrow and Phone have no room for the generous margins.
    let weak = h.downgrade();
    shell::watch_class(move |c| match weak.upgrade() {
        Some(h) => {
            let (m, gap) = if c.compact_bar() { (16, 16) } else { (24, 24) };
            h.set_margin_start(m);
            h.set_margin_end(m);
            h.set_spacing(gap);
            // Under 480 px the cover and the info cannot sit side by side: stack them.
            h.set_orientation(if c <= super::layout::Class::Phone { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal });
            true
        }
        None => false,
    });
    h.append(art);
    h.append(info);
    h
}

pub fn pill_button(icon: &str, text: &str, suggested: bool) -> gtk::Button {
    let b = gtk::Button::new();
    b.set_child(Some(&adw::ButtonContent::builder().icon_name(icon).label(text).build()));
    b.add_css_class("pill");
    if suggested {
        b.add_css_class("suggested-action");
    }
    b
}

/// A button made with `ButtonContent` (icon + label) drops its label in Narrow and Phone, keeping the icon and giving the
/// text as a tooltip, so a row of them still fits a narrow window.
pub fn icon_only_when_tight(b: &gtk::Button) {
    let Some(content) = b.child().and_then(|c| c.downcast::<adw::ButtonContent>().ok()) else { return };
    let text = content.label().to_string();
    let weak = content.downgrade();
    let btn = b.downgrade();
    shell::watch_class(move |c| {
        let (Some(content), Some(btn)) = (weak.upgrade(), btn.upgrade()) else { return false };
        let tight = c <= super::layout::Class::Narrow;
        content.set_label(if tight { "" } else { &text });
        if tight {
            btn.remove_css_class("pill");
            btn.add_css_class("circular");
        } else {
            btn.add_css_class("pill");
            btn.remove_css_class("circular");
        }
        btn.set_tooltip_text(if tight { Some(&text) } else { None });
        true
    });
}

pub fn circle_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.add_css_class("circular");
    b.set_tooltip_text(Some(tip));
    b
}

fn render_album(app: &Rc<App>, album: Album) -> gtk::Widget {
    let tracks = tracks_of(&album);

    // header: art on the left, info + actions on the right
    let left = vbox(6);
    left.set_valign(gtk::Align::End);
    left.set_hexpand(true);
    let cover = art::cover(shell::current_class().page_cover());
    shell::page_cover(&cover);
    cover.add_css_class("big");
    cover.set_halign(gtk::Align::Start);
    cover.set_valign(gtk::Align::Start);
    cover.set_vexpand(false);
    art::load_into(&cover, &app.client(), Some(album.art_id()), 480);
    let kind = match album.year.filter(|y| *y > 0) {
        Some(y) => format!("ALBUM · {y}"),
        None => "ALBUM".to_string(),
    };
    left.append(&label(&kind, &["caption-heading", "muted"]));
    let name = title_label(&album.name);
    name.set_width_chars(1);
    name.set_max_width_chars(1);
    name.set_xalign(0.0);
    left.append(&name);
    if let Some(artist) = album.artist.clone() {
        let b = gtk::Button::with_label(&artist);
        b.add_css_class("flat");
        b.add_css_class("artist-link");
        b.set_halign(gtk::Align::Fill);
        if let Some(l) = b.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
            l.add_css_class("accent");
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            l.set_max_width_chars(1);
            l.set_width_chars(1);
            l.set_xalign(0.0);
            l.set_hexpand(true);
        }
        if let Some(id) = album.artist_id.clone() {
            let app = app.clone();
            b.connect_clicked(move |_| app.go_artist(&id));
        }
        left.append(&b);
    }
    let total: u32 = tracks.iter().filter_map(|t| t.duration).sum();
    let mut meta = vec![format!("{} {}", tracks.len(), if tracks.len() == 1 { "song" } else { "songs" })];
    if total > 0 {
        meta.push(fmt_long(total as u64));
    }
    if let Some(g) = album.genre.clone().filter(|g| !g.is_empty()) {
        meta.push(g);
    }
    let m = label(&meta.join(" · "), &["dim"]);
    m.set_wrap(true);
    m.set_xalign(0.0);
    m.set_width_chars(1);
    m.set_max_width_chars(1);
    left.append(&m);

    let src = album_source(&album);
    let actions = hbox(8);
    actions.add_css_class("page-actions");
    actions.set_margin_top(10);
    let play = pill_button("media-playback-start-symbolic", "Play", true);
    {
        let (app, t, src) = (app.clone(), tracks.clone(), src.clone());
        play.connect_clicked(move |_| app.player.play_all(t.clone(), src.clone()));
    }
    let shuffle = circle_button("media-playlist-shuffle-symbolic", "Shuffle");
    {
        let (app, t, src) = (app.clone(), tracks.clone(), src.clone());
        shuffle.connect_clicked(move |_| app.player.play_shuffled(t.clone(), src.clone()));
    }
    let starred = Rc::new(std::cell::Cell::new(album.starred.is_some()));
    let heart = heart_button("Favorite album");
    heart.remove_css_class("flat");
    heart.add_css_class("circular");
    set_heart(&heart, starred.get());
    {
        let (app, id, starred) = (app.clone(), album.id.clone(), starred.clone());
        heart.connect_clicked(move |b| {
            let on = !starred.get();
            starred.set(on);
            set_heart(b, on);
            let (app, id, b) = (app.clone(), id.clone(), b.clone());
            let client = app.client();
            glib::spawn_future_local(async move {
                if let Err(e) = rt::net(async move { client.star_album(&id, on).await }).await {
                    app.toast(&format!("Couldn't update the favorite: {e}"));
                    set_heart(&b, false);
                }
            });
        });
    }
    let more = gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text("More").build();
    more.add_css_class("circular");
    {
        // Play and Shuffle are always visible; in Narrow and Phone the favourite goes into the "…" menu.
        let heart = heart.downgrade();
        shell::watch_class(move |c| match heart.upgrade() {
            Some(h) => {
                h.set_visible(!c.compact_bar());
                true
            }
            None => false,
        });
    }
    {
        let (app, album, tracks, heart, starred) = (app.clone(), album.clone(), tracks.clone(), heart.clone(), starred.clone());
        more.set_create_popup_func(move |mb| {
            // The same set as the album's "…" in every list (Play, Shuffle, Start radio, Play next, Add to queue, Add to playlist,
            // Favourite, Go to artist); the songs are already loaded here, so nothing is fetched.
            let mut items: Vec<(String, Rc<dyn Fn()>)> = Vec::new();
            let (a, t, src) = (app.clone(), tracks.clone(), album_source(&album));
            items.push(("Play".into(), Rc::new(move || a.player.play_all(t.clone(), src.clone()))));
            let (a, t, src) = (app.clone(), tracks.clone(), album_source(&album));
            items.push(("Shuffle".into(), Rc::new(move || a.player.play_shuffled(t.clone(), src.clone()))));
            items.push(selection::start_radio_item(&app, crate::radio_api::SeedKind::Album, album.id.clone()));
            let (a, t) = (app.clone(), tracks.clone());
            items.push(("Play next".into(), Rc::new(move || enqueue_tracks(&a, t.clone(), true))));
            let (a, t) = (app.clone(), tracks.clone());
            items.push(("Add to queue".into(), Rc::new(move || enqueue_tracks(&a, t.clone(), false))));
            let (a, t) = (app.clone(), tracks.clone());
            items.push(("Add to playlist…".into(), Rc::new(move || super::playlists::add_to_playlist_dialog(&a, t.iter().map(|t| t.id.clone()).collect()))));
            let (heart, on) = (heart.clone(), starred.get());
            items.push((if on { "Remove from favorites" } else { "Add to favorites" }.into(), Rc::new(move || heart.emit_clicked())));
            if let Some(id) = album.artist_id.clone() {
                let a = app.clone();
                items.push(("Go to artist".into(), Rc::new(move || a.go_artist(&id))));
            }
            mb.set_popover(Some(&menu_popover(items)));
        });
    }
    for w in [play.upcast_ref::<gtk::Widget>(), shuffle.upcast_ref(), heart.upcast_ref(), more.upcast_ref()] {
        actions.append(w);
    }
    left.append(&actions);

    // the whole album as a full-width table
    let right = vbox(0);
    right.set_margin_start(8);
    right.set_margin_end(8);
    let st = lists::track_store(&tracks);
    let (a3, t3) = (app.clone(), tracks.clone());
    let src3 = album_source(&album);
    let table = lists::track_table(app, &st, Columns::Album, move |i| a3.player.play_tracks(t3.clone(), i as usize, src3.clone()));
    right.append(&lists::nested_table(&table, &st, Columns::Album));

    let page = vbox(0);
    page.append(&page_header(&cover, &left));
    page.append(&right);

    // More by <artist>
    if let Some(artist_id) = album.artist_id.clone() {
        let holder = vbox(0);
        page.append(&holder);
        let (app, this_id, artist_name) = (app.clone(), album.id.clone(), album.artist.clone().unwrap_or_default());
        let client = app.client();
        glib::spawn_future_local(async move {
            let aid = artist_id.clone();
            let Ok(artist) = rt::net(async move { client.get_artist(&aid).await }).await else { return };
            let mut others: Vec<Album> = artist.album.into_iter().filter(|a| a.id != this_id).collect();
            if others.is_empty() {
                return;
            }
            others.sort_by_key(|a| std::cmp::Reverse(a.year.unwrap_or(0)));
            let total = others.len();
            others.truncate(12);
            let head = hbox(8);
            head.set_margin_start(24);
            head.set_margin_end(24);
            head.set_margin_top(18);
            head.set_margin_bottom(6);
            let t = label(&format!("More by {artist_name}"), &["section-title"]);
            t.set_hexpand(true);
            head.append(&t);
            if total > others.len() {
                let all = gtk::Button::with_label("Show all");
                all.add_css_class("line-btn");
                all.set_valign(gtk::Align::Center);
                let app2 = app.clone();
                all.connect_clicked(move |_| app2.go_artist(&artist_id));
                head.append(&all);
            }
            holder.append(&head);
            let st = lists::store();
            lists::push_items(&st, others);
            let g = lists::album_grid(&app, &st);
            g.set_max_columns(6);
            g.set_margin_start(4);
            g.set_margin_end(4);
            g.set_margin_bottom(24);
            holder.append(&lists::nested(&g));
        });
    } else {
        page.set_margin_bottom(24);
    }
    scrolled(&page).upcast()
}

// ---------------------------------------------------------------- artist

pub fn artist_page(app: &Rc<App>, id: &str) -> adw::NavigationPage {
    let a = app.clone();
    let id = id.to_string();
    titled_page("Artist", |set_title| {
        loadable(
            app,
            move |c| {
                let id = id.clone();
                async move { c.get_artist(&id).await }
            },
            move |artist| {
                set_title(&artist.name);
                render_artist(&a, artist)
            },
        )
    })
}

fn render_artist(app: &Rc<App>, artist: Artist) -> gtk::Widget {
    let col = vbox(0);
    let hero = hbox(24);
    hero.set_margin_top(24);
    hero.set_margin_bottom(8);
    shell::page_margin(&hero);
    let avatar = adw::Avatar::new(176, Some(&artist.name), true);
    avatar.set_valign(gtk::Align::End);
    {
        // Narrow: a smaller avatar beside the info; under 480 px the avatar sits above it, the page being too narrow for both.
        let (hero, avatar) = (hero.downgrade(), avatar.downgrade());
        shell::watch_class(move |c| match (hero.upgrade(), avatar.upgrade()) {
            (Some(h), Some(av)) => {
                av.set_size(match c {
                    super::layout::Class::Narrow => 144,
                    super::layout::Class::Phone | super::layout::Class::Tiny => 112,
                    _ => 176,
                });
                av.set_halign(gtk::Align::Start);
                h.set_orientation(if c <= super::layout::Class::Phone { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal });
                true
            }
            _ => false,
        });
    }
    if let Some(c) = app.client.borrow().as_ref() {
        art::load_avatar(&avatar, c, artist.cover_art.as_deref(), 500, &Rc::new(RefCell::new(String::new())));
    }
    hero.append(&avatar);
    let info = vbox(4);
    info.set_valign(gtk::Align::End);
    info.append(&label("ARTIST", &["caption-heading", "muted"]));
    info.append(&title_label(&artist.name));
    info.append(&label(&format!("{} {}", artist.album.len(), if artist.album.len() == 1 { "album" } else { "albums" }), &["dim"]));
    // Play and Shuffle like the album page header, plus the artist's "…" menu (the same set as in the Artists list,
    // without "Go to artist"). Songs of every album are fetched concurrently, oldest album first.
    let actions = hbox(8);
    actions.add_css_class("page-actions");
    actions.set_margin_top(10);
    let play = pill_button("media-playback-start-symbolic", "Play", true);
    {
        let (app, artist) = (app.clone(), artist.clone());
        play.connect_clicked(move |_| selection::run(&app, Picked::Artists(vec![artist.clone()]), Action::Play));
    }
    let shuffle = circle_button("media-playlist-shuffle-symbolic", "Shuffle");
    {
        let (app, artist) = (app.clone(), artist.clone());
        shuffle.connect_clicked(move |_| selection::run(&app, Picked::Artists(vec![artist.clone()]), Action::Shuffle));
    }
    let more = gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text("More").build();
    more.add_css_class("circular");
    {
        let (app, artist) = (app.clone(), artist.clone());
        more.set_create_popup_func(move |mb| mb.set_popover(Some(&menu_popover(selection::artist_menu_items(&app, &artist, false)))));
    }
    for w in [play.upcast_ref::<gtk::Widget>(), shuffle.upcast_ref(), more.upcast_ref()] {
        actions.append(w);
    }
    info.append(&actions);
    hero.append(&info);
    col.append(&hero);
    let t = label("Albums", &["section-title"]);
    shell::page_margin(&t);
    t.set_margin_top(14);
    t.set_margin_bottom(4);
    col.append(&t);
    let mut albums = artist.album.clone();
    albums.sort_by_key(|a| std::cmp::Reverse(a.year.unwrap_or(0)));
    let st = lists::store();
    lists::push_items(&st, albums);
    let grid = lists::album_grid(app, &st);
    grid.set_margin_start(4);
    grid.set_margin_end(4);
    grid.set_margin_bottom(24);
    col.append(&lists::nested(&grid));
    scrolled(&col).upcast()
}

// ---------------------------------------------------------------- genre

pub fn genre_page(app: &Rc<App>, name: &str) -> adw::NavigationPage {
    // The server's cleaned genres when it has them: "Hip-Hop", "Rap" and "hip hop" are one page, with its subgenres' albums.
    if let Some(store) = super::genre_data::store(app).filter(|s| s.ready()) {
        if let Some(key) = store.resolve(name) {
            return clean_genre_page(app, store, key);
        }
    }
    let a = app.clone();
    let (n1, n2) = (name.to_string(), name.to_string());
    let view = loadable(
        app,
        move |c| {
            let n = n1.clone();
            async move { c.get_album_list("byGenre", 120, 0, Some(&n)).await }
        },
        move |albums| {
            let g = n2.clone();
            let app2 = a.clone();
            let shuffle: Rc<dyn Fn()> = Rc::new(move || {
                let (app, g) = (app2.clone(), g.clone());
                let client = app.client();
                glib::spawn_future_local(async move {
                    match rt::net(async move { client.get_random_songs(100, Some(&g)).await }).await {
                        Ok(songs) if !songs.is_empty() => {
                            let tracks = songs.iter().map(Track::from_song).collect();
                            app.player.play_shuffled(tracks, Source::Other);
                        }
                        Ok(_) => app.toast("No songs in this genre"),
                        Err(e) => app.toast(&format!("Couldn't load songs: {e}")),
                    }
                });
            });
            genre_body(&a, &n2, albums, shuffle)
        },
    );
    nav_page(name, &view)
}

/// A cleaned genre: its albums plus its subgenres' (from the server's categories), shuffle over a random few of them.
fn clean_genre_page(app: &Rc<App>, store: std::sync::Arc<crate::genre_clean::Store>, key: String) -> adw::NavigationPage {
    let title = store.canon.get(&key).map(|c| c.label.clone()).unwrap_or_else(|| key.clone());
    let a = app.clone();
    let cached = app.album_index.borrow().clone();
    let view = loadable(
        app,
        move |c| {
            let cached = cached.clone();
            async move {
                match cached {
                    Some(a) => Ok(a),
                    None => c.get_all_albums().await.map(std::sync::Arc::new),
                }
            }
        },
        {
            let title = title.clone();
            move |index: std::sync::Arc<Vec<Album>>| {
                *a.album_index.borrow_mut() = Some(index.clone());
                let ids: std::collections::HashSet<String> = store.album_ids(&key, true).into_iter().collect();
                let albums: Vec<Album> = index.iter().filter(|al| ids.contains(&al.id)).cloned().collect();
                let pool: Vec<String> = albums.iter().map(|al| al.id.clone()).collect();
                let app2 = a.clone();
                let shuffle: Rc<dyn Fn()> = Rc::new(move || {
                    use rand::seq::SliceRandom;
                    let (app, mut pick) = (app2.clone(), pool.clone());
                    pick.shuffle(&mut rand::rng());
                    pick.truncate(12);
                    let client = app.client();
                    glib::spawn_future_local(async move {
                        let songs = rt::net(async move {
                            let mut out = Vec::new();
                            for id in pick {
                                if let Ok(al) = client.get_album(&id).await {
                                    out.extend(al.song);
                                }
                            }
                            out
                        })
                        .await;
                        if songs.is_empty() {
                            app.toast("No songs in this genre");
                        } else {
                            let tracks = songs.iter().map(Track::from_song).collect();
                            app.player.play_shuffled(tracks, Source::Other);
                        }
                    });
                });
                genre_body(&a, &title, albums, shuffle)
            }
        },
    );
    nav_page(&title, &view)
}

fn genre_body(a: &Rc<App>, name: &str, albums: Vec<Album>, shuffle: Rc<dyn Fn()>) -> gtk::Widget {
    let col = vbox(0);
    let head = hbox(12);
    head.set_margin_start(24);
    head.set_margin_end(24);
    head.set_margin_top(18);
    head.set_margin_bottom(8);
    let title = label(name, &["title-1"]);
    title.set_hexpand(true);
    head.append(&title);
    let shuf = gtk::Button::with_label("Shuffle genre");
    shuf.add_css_class("pill");
    shuf.add_css_class("suggested-action");
    shuf.connect_clicked(move |_| shuffle());
    head.append(&shuf);
    col.append(&head);
    if albums.is_empty() {
        col.append(&empty_status("folder-music-symbolic", "No albums", "Nothing is tagged with this genre."));
    } else {
        let st = lists::store();
        lists::push_items(&st, albums);
        let grid = lists::album_grid(a, &st);
        grid.set_margin_start(4);
        grid.set_margin_end(4);
        grid.set_margin_bottom(24);
        col.append(&lists::nested(&grid));
    }
    scrolled(&col).upcast()
}
