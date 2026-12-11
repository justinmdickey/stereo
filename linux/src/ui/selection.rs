//! The desktop selection model (docs/design.md, "Selecting and acting on items"): song tables, album tiles/rows and
//! artist tiles share one multi-selection behaviour and one action bar.
//!
//! * The lists use `GtkMultiSelection`, so click selects (album and artist tiles and rows open on a plain click instead, 12-08), Ctrl+click toggles, Shift+click selects a range, Ctrl+A selects
//!   all and dragging on the background rubber-bands; double-click or Enter activates.
//! * At most one list holds a selection at a time. The bar (a bottom bar of the content area) acts on that list's items.
//! * Albums and artists are expanded into songs when an action needs them: fetched concurrently off the UI thread.
//! * Under 720 px (Narrow, Phone) tapping acts, as it always did, and nothing stays selected.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use super::layout::Class;
use super::widgets::*;
use super::{lists, shell, App};
use crate::api::{self, Album, Artist, Client, Playlist};
use crate::radio_api::SeedKind;
use crate::order;
use crate::player::{Source, Track};
use crate::rt;

/// What a list's selection holds.
#[derive(Clone)]
pub enum Picked {
    Tracks(Vec<Track>),
    Albums(Vec<Album>),
    Artists(Vec<Artist>),
}

impl Picked {
    pub fn len(&self) -> usize {
        match self {
            Picked::Tracks(v) => v.len(),
            Picked::Albums(v) => v.len(),
            Picked::Artists(v) => v.len(),
        }
    }

    /// "Playing from" for playing this selection: one album or one artist names itself, anything else is `Other`.
    pub fn source(&self) -> Source {
        match self {
            Picked::Albums(v) if v.len() == 1 => Source::Album { id: v[0].id.clone(), name: v[0].name.clone() },
            Picked::Artists(v) if v.len() == 1 => Source::Artist { id: v[0].id.clone(), name: v[0].name.clone() },
            _ => Source::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Play,
    Shuffle,
    PlayNext,
    Queue,
    AddToPlaylist,
    Favourite,
}

/// Sorted positions of the set bits of a selection.
pub fn selected_positions(set: &gtk::Bitset) -> Vec<u32> {
    if set.is_empty() {
        return Vec::new();
    }
    positions_between(set.minimum(), set.maximum(), |i| set.contains(i))
}

/// The positions in `min..=max` that `contains` accepts, ascending. A `GtkBitset` has no cheap ordered iterator in the
/// bindings; lists are at most a few thousand rows, so probing the range is fine.
fn positions_between(min: u32, max: u32, contains: impl Fn(u32) -> bool) -> Vec<u32> {
    (min..=max).filter(|i| contains(*i)).collect()
}

// ---------------------------------------------------------------- the bar

struct Bar {
    revealer: gtk::Revealer,
    count: gtk::Label,
}

struct Active {
    sel: glib::WeakRef<gtk::MultiSelection>,
    picked: Rc<dyn Fn() -> Picked>,
}

thread_local! {
    static BAR: RefCell<Option<Rc<Bar>>> = const { RefCell::new(None) };
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

/// Build the action bar. The shell parks the returned widget under the page, above the player bar.
pub fn install(app: &Rc<App>) -> gtk::Revealer {
    let row = hbox(4);
    row.add_css_class("selection-bar");
    let count = label("", &["selection-count"]);
    count.set_hexpand(true);
    count.set_xalign(0.0);
    row.append(&count);
    let buttons: [(&str, &str, Action); 5] = [
        ("media-playback-start-symbolic", "Play", Action::Play),
        ("media-playlist-shuffle-symbolic", "Shuffle", Action::Shuffle),
        ("go-next-symbolic", "Play next", Action::PlayNext),
        ("view-list-symbolic", "Add to queue", Action::Queue),
        ("list-add-symbolic", "Add to playlist…", Action::AddToPlaylist),
    ];
    for (icon, tip, action) in buttons {
        let b = icon_button(icon, tip);
        let app = app.clone();
        b.connect_clicked(move |_| {
            let Some(picked) = active_picked() else { return };
            run(&app, picked, action);
            // Favourite toggles in place; everything else is done with the selection.
            if action != Action::Favourite {
                clear();
            }
        });
        row.append(&b);
    }
    // Favourite uses the same heart as the song rows, not a star.
    let fav = super::widgets::heart_button("Favourite");
    {
        let app = app.clone();
        fav.connect_clicked(move |_| {
            if let Some(picked) = active_picked() {
                run(&app, picked, Action::Favourite);
            }
        });
    }
    row.append(&fav);
    let clear_btn = gtk::Button::with_label("Clear");
    clear_btn.add_css_class("flat");
    clear_btn.set_tooltip_text(Some("Clear selection (Esc)"));
    clear_btn.connect_clicked(|_| clear());
    row.append(&clear_btn);

    // Hidden outright while nothing is selected: a revealer measures its child even when it is folded away, and this
    // row (seven buttons) is wider than a narrow window.
    let revealer = gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::SlideUp).child(&row).visible(false).build();
    revealer.connect_child_revealed_notify(|r| {
        if !r.is_child_revealed() && !r.reveals_child() {
            r.set_visible(false);
        }
    });
    BAR.with(|b| *b.borrow_mut() = Some(Rc::new(Bar { revealer: revealer.clone(), count })));
    // Going down to Narrow or Phone: the selection model is a desktop thing.
    shell::watch_class(|c| {
        if c < Class::Compact {
            clear();
        }
        true
    });
    revealer
}

fn bar() -> Option<Rc<Bar>> {
    BAR.with(|b| b.borrow().clone())
}

fn active_picked() -> Option<Picked> {
    ACTIVE.with(|a| a.borrow().as_ref().map(|a| (a.picked.clone(), a.sel.upgrade()))).and_then(|(p, sel)| sel.map(|_| p())).filter(|p| p.len() > 0)
}

fn show(n: u32) {
    if let Some(b) = bar() {
        b.count.set_text(&format!("{n} selected"));
        if n > 0 {
            b.revealer.set_visible(true);
        }
        b.revealer.set_reveal_child(n > 0);
        if n == 0 && !b.revealer.is_child_revealed() {
            b.revealer.set_visible(false);
        }
    }
}

/// Drop whatever is selected and hide the bar (Esc, Clear, leaving the page, the window getting narrow).
pub fn clear() {
    let old = ACTIVE.with(|a| a.borrow_mut().take());
    if let Some(sel) = old.and_then(|a| a.sel.upgrade()) {
        sel.unselect_all();
    }
    show(0);
}

/// Wire a list view to the shared bar: the model's selection feeds it, Esc clears. `wrap` tags the items' kind.
pub fn attach<T: Clone + 'static>(view: &impl IsA<gtk::Widget>, sel: &gtk::MultiSelection, store: &gio::ListStore, wrap: fn(Vec<T>) -> Picked) {
    let picked: Rc<dyn Fn() -> Picked> = {
        let (sel, store) = (sel.downgrade(), store.clone());
        Rc::new(move || {
            let Some(sel) = sel.upgrade() else { return wrap(Vec::new()) };
            wrap(selected_positions(&sel.selection()).into_iter().filter_map(|p| lists::item_at::<T>(&store, p)).collect())
        })
    };
    {
        let (weak, picked) = (sel.downgrade(), picked.clone());
        sel.connect_selection_changed(move |sel, _, _| {
            let n = sel.selection().size() as u32;
            let me = ACTIVE.with(|a| a.borrow().as_ref().and_then(|a| a.sel.upgrade()).is_some_and(|s| &s == sel));
            if n > 0 && shell::current_class() < Class::Compact {
                // Mobile view: tapping acts, so a selection never lingers.
                sel.unselect_all();
            } else if n > 0 {
                if !me {
                    // Take over first, so the old list's own "now empty" report is ignored.
                    let old = ACTIVE.with(|a| a.borrow_mut().replace(Active { sel: weak.clone(), picked: picked.clone() }));
                    if let Some(old) = old.and_then(|o| o.sel.upgrade()) {
                        old.unselect_all();
                    }
                }
                show(n);
            } else if me {
                ACTIVE.with(|a| *a.borrow_mut() = None);
                show(0);
            }
        });
    }
    let keys = gtk::EventControllerKey::new();
    let weak = sel.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        let has = weak.upgrade().is_some_and(|s| !s.selection().is_empty());
        if key == gdk::Key::Escape && has {
            clear();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    view.add_controller(keys);
}

// ---------------------------------------------------------------- actions

/// Fully fetched albums, in the order given; all requests run at once on the network runtime.
async fn fetch_albums(c: &Client, ids: Vec<String>) -> api::Result<Vec<Album>> {
    let handles: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let c = c.clone();
            tokio::spawn(async move { c.get_album(&id).await })
        })
        .collect();
    let mut out = Vec::new();
    for h in handles {
        out.push(h.await.map_err(|e| api::Error::Http(e.to_string()))??);
    }
    Ok(out)
}

/// Every track of one artist, in `order::artist_tracks` order. A list tile has no albums yet, so `getArtist` first.
async fn fetch_artist_tracks(c: Client, artist: Artist) -> api::Result<Vec<Track>> {
    let albums = if artist.album.is_empty() { c.get_artist(&artist.id).await?.album } else { artist.album };
    let ids = order::artist_album_order(&albums).into_iter().map(|a| a.id.clone()).collect();
    Ok(order::artist_tracks(&fetch_albums(&c, ids).await?))
}

/// The songs behind a selection, in selection order. Albums and artists are fetched concurrently off the UI thread.
pub async fn resolve_tracks(app: &Rc<App>, picked: Picked) -> api::Result<Vec<Track>> {
    let client = app.client();
    match picked {
        Picked::Tracks(t) => Ok(t),
        Picked::Albums(albums) => {
            app.toast("Loading songs…");
            let ids = albums.into_iter().map(|a| a.id).collect();
            let full = rt::net(async move { fetch_albums(&client, ids).await }).await?;
            Ok(full.iter().flat_map(order::album_tracks).collect())
        }
        Picked::Artists(artists) => {
            app.toast("Loading songs…");
            rt::net(async move {
                let handles: Vec<_> = artists.into_iter().map(|a| tokio::spawn(fetch_artist_tracks(client.clone(), a))).collect();
                let mut out = Vec::new();
                for h in handles {
                    out.extend(h.await.map_err(|e| api::Error::Http(e.to_string()))??);
                }
                Ok(out)
            })
            .await
        }
    }
}

/// Whether the item is a favourite, counting changes made this session (list cells hold stale copies).
fn starred_now(app: &App, id: &str, listed: bool) -> bool {
    app.starred.borrow().get(id).copied().unwrap_or(listed)
}

fn favourite(app: &Rc<App>, picked: Picked) {
    match picked {
        Picked::Tracks(tracks) => {
            let on = order::should_star(&tracks.iter().map(|t| app.is_starred(t)).collect::<Vec<_>>());
            for t in tracks.iter().filter(|t| app.is_starred(t) != on) {
                app.set_starred(&t.id, on);
            }
            app.toast(&favourite_message(tracks.len(), "song", on));
        }
        Picked::Albums(albums) => {
            let items: Vec<(String, bool)> = albums.iter().map(|a| (a.id.clone(), starred_now(app, &a.id, a.starred.is_some()))).collect();
            star_ids(app, items, "album", true);
        }
        Picked::Artists(artists) => {
            let items: Vec<(String, bool)> = artists.iter().map(|a| (a.id.clone(), starred_now(app, &a.id, a.starred.is_some()))).collect();
            star_ids(app, items, "artist", false);
        }
    }
}

fn favourite_message(n: usize, noun: &str, on: bool) -> String {
    let plural = if n == 1 { "" } else { "s" };
    if on {
        format!("Added {n} {noun}{plural} to favourites")
    } else {
        format!("Removed {n} {noun}{plural} from favourites")
    }
}

/// Star (or unstar) albums or artists: optimistic, undone with a toast if the server refuses.
fn star_ids(app: &Rc<App>, items: Vec<(String, bool)>, noun: &'static str, album: bool) {
    let on = order::should_star(&items.iter().map(|(_, s)| *s).collect::<Vec<_>>());
    let todo: Vec<String> = items.iter().filter(|(_, s)| *s != on).map(|(id, _)| id.clone()).collect();
    for id in &todo {
        app.starred.borrow_mut().insert(id.clone(), on);
    }
    app.toast(&favourite_message(items.len(), noun, on));
    let (app, client) = (app.clone(), app.client());
    glib::spawn_future_local(async move {
        let ids = todo.clone();
        let res = rt::net(async move {
            for id in ids {
                if album { client.star_album(&id, on).await? } else { client.star_artist(&id, on).await? }
            }
            Ok::<_, api::Error>(())
        })
        .await;
        if let Err(e) = res {
            for id in &todo {
                app.starred.borrow_mut().insert(id.clone(), !on);
            }
            app.toast(&format!("Couldn't update the favourite: {e}"));
        }
    });
}

/// Do `action` to whatever was picked. Albums and artists are expanded into songs first.
pub fn run(app: &Rc<App>, picked: Picked, action: Action) {
    if picked.len() == 0 {
        return;
    }
    if action == Action::Favourite {
        return favourite(app, picked);
    }
    let source = picked.source();
    let app = app.clone();
    glib::spawn_future_local(async move {
        let tracks = match resolve_tracks(&app, picked).await {
            Ok(t) => t,
            Err(e) => return app.toast(&format!("Couldn't load songs: {e}")),
        };
        if tracks.is_empty() {
            return app.toast("Nothing to play");
        }
        match action {
            Action::Play => app.player.play_all(tracks, source),
            Action::Shuffle => app.player.play_shuffled(tracks, source),
            Action::PlayNext => enqueue_tracks(&app, tracks, true),
            Action::Queue => enqueue_tracks(&app, tracks, false),
            Action::AddToPlaylist => super::playlists::add_to_playlist_dialog(&app, tracks.iter().map(|t| t.id.clone()).collect()),
            Action::Favourite => {}
        }
    });
}

// ---------------------------------------------------------------- menus

type Items = Vec<(String, Rc<dyn Fn()>)>;

/// The station seed of a single picked album or artist (a multi-pick has none).
fn radio_seed(picked: &Picked) -> Option<(SeedKind, String)> {
    match picked {
        Picked::Albums(a) if a.len() == 1 => Some((SeedKind::Album, a[0].id.clone())),
        Picked::Artists(a) if a.len() == 1 => Some((SeedKind::Artist, a[0].id.clone())),
        _ => None,
    }
}

/// The "Start radio" menu entry of an artist, album or playlist (the wording is shared with Android).
pub fn start_radio_item(app: &Rc<App>, kind: SeedKind, id: String) -> (String, Rc<dyn Fn()>) {
    let app = app.clone();
    (
        "Start radio".into(),
        Rc::new(move || match app.radio.borrow().clone() {
            Some(r) => r.start_seeded(kind, id.clone()),
            None => app.toast("Radio isn't available"),
        }),
    )
}

/// The shared menu of an album or an artist: Play, Shuffle, Start radio, Play next, Add to queue, Add to playlist, Favourite, Go to.
fn entity_menu(app: &Rc<App>, picked: Picked, on: bool, go_to: Option<String>) -> Items {
    let mut items: Items = Vec::new();
    for (text, action) in [("Play", Action::Play), ("Shuffle", Action::Shuffle)] {
        let (app, picked) = (app.clone(), picked.clone());
        items.push((text.into(), Rc::new(move || run(&app, picked.clone(), action))));
    }
    if let Some((kind, id)) = radio_seed(&picked) {
        items.push(start_radio_item(app, kind, id));
    }
    for (text, action) in [("Play next", Action::PlayNext), ("Add to queue", Action::Queue), ("Add to playlist…", Action::AddToPlaylist)] {
        let (app, picked) = (app.clone(), picked.clone());
        items.push((text.into(), Rc::new(move || run(&app, picked.clone(), action))));
    }
    {
        let (app, picked) = (app.clone(), picked);
        items.push((if on { "Remove from favourites" } else { "Add to favourites" }.into(), Rc::new(move || run(&app, picked.clone(), Action::Favourite))));
    }
    if let Some(id) = go_to {
        let app = app.clone();
        items.push(("Go to artist".into(), Rc::new(move || app.go_artist(&id))));
    }
    items
}

/// A playlist's "…" and right-click menu on a grid tile: Start radio and Delete (the pin entry is the page's own).
pub fn playlist_menu_items(app: &Rc<App>, p: &Playlist) -> Items {
    let (a, id) = (app.clone(), p.id.clone());
    vec![
        start_radio_item(app, SeedKind::Playlist, p.id.clone()),
        ("Delete playlist…".into(), Rc::new(move || super::playlists::confirm_delete(&a, id.clone(), false))),
    ]
}

pub fn album_menu_items(app: &Rc<App>, a: &Album) -> Items {
    let on = starred_now(app, &a.id, a.starred.is_some());
    entity_menu(app, Picked::Albums(vec![a.clone()]), on, a.artist_id.clone())
}

/// `go_to`: the "Go to artist" entry, for the Artists list and search; the artist's own page leaves it out.
pub fn artist_menu_items(app: &Rc<App>, a: &Artist, go_to: bool) -> Items {
    let on = starred_now(app, &a.id, a.starred.is_some());
    entity_menu(app, Picked::Artists(vec![a.clone()]), on, go_to.then(|| a.id.clone()))
}

/// Right-click on `w` opens `items()` at the pointer: the same menu as the item's "…" button.
pub fn context_menu(w: &impl IsA<gtk::Widget>, items: impl Fn() -> Items + 'static) {
    let widget: gtk::Widget = w.clone().upcast();
    let weak = widget.downgrade();
    let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
    click.connect_pressed(move |g, _, x, y| {
        let Some(w) = weak.upgrade() else { return };
        let items = items();
        if items.is_empty() {
            return;
        }
        g.set_state(gtk::EventSequenceState::Claimed);
        let pop = menu_popover(items);
        pop.set_parent(&w);
        pop.set_has_arrow(false);
        pop.set_halign(gtk::Align::Start);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        pop.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        pop.popup();
    });
    widget.add_controller(click);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_follow_ranges_and_toggles() {
        use std::collections::BTreeSet;
        let mut set: BTreeSet<u32> = BTreeSet::new();
        let pos = |set: &BTreeSet<u32>| positions_between(*set.first().unwrap(), *set.last().unwrap(), |i| set.contains(&i));
        // Shift+click: a range from the anchor.
        set.extend(2..=5);
        assert_eq!(pos(&set), [2, 3, 4, 5]);
        // Ctrl+click: toggle one on, then one off.
        set.insert(9);
        set.remove(&3);
        assert_eq!(pos(&set), [2, 4, 5, 9]);
        // Ctrl+A: everything.
        set.extend(0..12);
        assert_eq!(pos(&set).len(), 12);
    }

    #[test]
    fn favourite_wording_counts() {
        assert_eq!(favourite_message(1, "album", true), "Added 1 album to favourites");
        assert_eq!(favourite_message(3, "artist", false), "Removed 3 artists from favourites");
    }
}
