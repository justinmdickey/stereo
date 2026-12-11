//! Playlists: list, open, play, create, delete, pin, add songs.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use super::lists::{self, Columns};
use super::widgets::*;
use super::{pages, shell, App};
use crate::api::Playlist;
use crate::art;
use crate::config;
use crate::player::{Source, Track};
use crate::rt;

pub fn page(app: &Rc<App>) -> adw::NavigationPage {
    let a = app.clone();
    let view = loadable(
        app,
        |c| async move { c.get_playlists().await },
        move |lists| render_list(&a, lists),
    );
    nav_page("Playlists", &view)
}

fn render_list(app: &Rc<App>, lists: Vec<Playlist>) -> gtk::Widget {
    let col = vbox(0);
    let head = hbox(10);
    shell::page_margin(&head);
    head.set_margin_top(14);
    head.set_margin_bottom(8);
    let t = label("Playlists", &["title-2"]);
    t.set_valign(gtk::Align::Center);
    head.append(&t);
    let count = label(&lists.len().to_string(), &["dim"]);
    count.set_valign(gtk::Align::Center);
    count.set_hexpand(true);
    head.append(&count);
    let add = gtk::Button::new();
    add.set_child(Some(&adw::ButtonContent::builder().icon_name("list-add-symbolic").label("New playlist").build()));
    add.add_css_class("pill");
    {
        let app = app.clone();
        add.connect_clicked(move |_| new_playlist_dialog(&app, vec![]));
    }
    pages::icon_only_when_tight(&add);
    head.append(&add);
    // AI playlists are built by the optional radio server: no button or menu entry without one.
    let has_radio = app.config.borrow().has_radio();
    let ai = pages::pill_button("starred-symbolic", "New AI playlist", false);
    ai.set_visible(has_radio);
    {
        let app = app.clone();
        ai.connect_clicked(move |_| super::aiplaylist::open(&app));
    }
    pages::icon_only_when_tight(&ai);
    {
        // "…" has the same entry; Tiny has no room for a third button beside the title.
        let ai = ai.downgrade();
        shell::watch_class(move |c| match ai.upgrade() {
            Some(b) => {
                b.set_visible(c != super::layout::Class::Tiny && has_radio);
                true
            }
            None => false,
        });
    }
    head.append(&ai);
    let more = gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text("More").valign(gtk::Align::Center).build();
    more.add_css_class("flat");
    {
        let app = app.clone();
        more.set_create_popup_func(move |mb| {
            let a = app.clone();
            mb.set_popover(Some(&menu_popover(vec![("AI playlist".into(), Rc::new(move || super::aiplaylist::open(&a)))])));
        });
    }
    more.set_visible(has_radio);
    head.append(&more);
    col.append(&head);
    let empty = empty_status("view-list-symbolic", "No playlists yet", "Create one with the New playlist button, or from a song's menu.");
    let st = lists::store();
    lists::push_items(&st, lists);
    let grid = lists::playlist_grid(app, &st);
    grid.set_margin_start(4);
    grid.set_margin_end(4);
    grid.set_margin_bottom(16);
    let body = scrolled(&grid);
    col.append(&empty);
    col.append(&body);
    // Deleting or creating a playlist elsewhere changes this store; the count and the empty state follow it.
    let sync = {
        let (count, empty, body) = (count.clone(), empty.clone(), body.clone());
        move |st: &gio::ListStore| {
            count.set_text(&st.n_items().to_string());
            empty.set_visible(st.n_items() == 0);
            body.set_visible(st.n_items() != 0);
        }
    };
    sync(&st);
    st.connect_items_changed(move |st, _, _, _| sync(st));
    GRID.with(|g| *g.borrow_mut() = Some(st.downgrade()));
    col.upcast()
}

thread_local! {
    /// The store behind the Playlists grid, so a delete or create anywhere updates it at once.
    static GRID: std::cell::RefCell<Option<glib::WeakRef<gio::ListStore>>> = const { std::cell::RefCell::new(None) };
}

fn grid_store() -> Option<gio::ListStore> {
    GRID.with(|g| g.borrow().as_ref().and_then(|w| w.upgrade()))
}

/// Take a playlist out of the grid; returns where it was so a failed delete can put it back.
fn grid_remove(id: &str) -> Option<(u32, Playlist)> {
    let st = grid_store()?;
    let pos = (0..st.n_items()).find(|&i| lists::item_at::<Playlist>(&st, i).is_some_and(|p| p.id == id))?;
    let p = lists::item_at::<Playlist>(&st, pos)?;
    st.remove(pos);
    Some((pos, p))
}

fn grid_insert(pos: u32, p: Playlist) {
    if let Some(st) = grid_store() {
        let pos = pos.min(st.n_items());
        st.splice(pos, 0, &[glib::BoxedAnyObject::new(p)]);
    }
}

/// A playlist was just created: show it in the Playlists grid without a reload.
pub fn note_created(p: &Playlist) {
    if let Some(st) = grid_store() {
        if !(0..st.n_items()).any(|i| lists::item_at::<Playlist>(&st, i).is_some_and(|q| q.id == p.id)) {
            lists::push_items(&st, [p.clone()]);
        }
    }
}

/// Drop `id` from a pin list; returns its old index.
fn drop_pin(pins: &mut Vec<String>, id: &str) -> Option<usize> {
    let i = pins.iter().position(|p| p == id)?;
    pins.remove(i);
    Some(i)
}

/// Put a dropped pin back where it was.
fn restore_pin(pins: &mut Vec<String>, id: &str, at: usize) {
    if !pins.iter().any(|p| p == id) {
        pins.insert(at.min(pins.len()), id.to_string());
    }
}

/// Whether the playlist is pinned to the sidebar.
pub fn is_pinned(app: &Rc<App>, id: &str) -> bool {
    let key = app.client().account_key();
    app.config.borrow().pinned.get(&key).map(|v| v.iter().any(|p| p == id)).unwrap_or(false)
}

/// Pin or unpin a playlist and refresh the sidebar; returns the new state.
pub fn toggle_pin(app: &Rc<App>, id: &str) -> bool {
    let key = app.client().account_key();
    let on = {
        let mut cfg = app.config.borrow_mut();
        let pins = cfg.pinned.entry(key).or_default();
        let on = if let Some(i) = pins.iter().position(|p| p == id) {
            pins.remove(i);
            false
        } else {
            pins.push(id.to_string());
            true
        };
        config::save_config(&cfg);
        on
    };
    shell::refresh_pinned(app);
    on
}

pub fn playlist_page(app: &Rc<App>, id: &str) -> adw::NavigationPage {
    let a = app.clone();
    let pid = id.to_string();
    let weak: Rc<std::cell::RefCell<Option<glib::WeakRef<adw::NavigationPage>>>> = Rc::new(std::cell::RefCell::new(None));
    let w2 = weak.clone();
    let view = loadable(
        app,
        {
            let pid = pid.clone();
            move |c| {
                let id = pid.clone();
                async move { c.get_playlist(&id).await }
            }
        },
        move |p| {
            if let Some(page) = w2.borrow().as_ref().and_then(|w| w.upgrade()) {
                page.set_title(&p.name);
            }
            render_playlist(&a, p)
        },
    );
    let page = nav_page("Playlist", &view);
    *weak.borrow_mut() = Some(page.downgrade());
    page
}

/// Ask, then delete. The playlist leaves the grid and the sidebar at once; if the server refuses it comes back with a toast.
/// `on_page` is true when the playlist's own page is open (it is closed on delete).
pub fn confirm_delete(app: &Rc<App>, id: String, on_page: bool) {
    let dlg = adw::AlertDialog::new(Some("Delete this playlist?"), Some("The songs stay in your library."));
    dlg.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
    dlg.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dlg.set_default_response(Some("cancel"));
    let app2 = app.clone();
    dlg.connect_response(None, move |_, r| {
        if r == "delete" {
            delete_now(&app2, id.clone(), on_page);
        }
    });
    dlg.present(Some(&app.window));
}

pub fn delete_now(app: &Rc<App>, id: String, on_page: bool) {
    let app = app.clone();
    let client = app.client();
    let removed = grid_remove(&id);
    let key = client.account_key();
    let was_pinned = {
        let mut cfg = app.config.borrow_mut();
        let at = cfg.pinned.get_mut(&key).and_then(|v| drop_pin(v, &id));
        if at.is_some() {
            config::save_config(&cfg);
        }
        at
    };
    if on_page {
        if let Some(sh) = app.shell() {
            sh.content_nav.pop();
            sh.forward.borrow_mut().clear();
        }
    }
    shell::refresh_pinned(&app);
    glib::spawn_future_local(async move {
        let id2 = id.clone();
        match rt::net(async move { client.delete_playlist(&id2).await }).await {
            Ok(()) => app.toast("Playlist deleted"),
            Err(e) => {
                if let Some((pos, p)) = removed {
                    grid_insert(pos, p);
                }
                if let Some(at) = was_pinned {
                    let mut cfg = app.config.borrow_mut();
                    restore_pin(cfg.pinned.entry(key).or_default(), &id, at);
                    config::save_config(&cfg);
                }
                shell::refresh_pinned(&app);
                app.toast(&format!("Couldn't delete the playlist: {e}"));
            }
        }
    });
}

fn render_playlist(app: &Rc<App>, p: Playlist) -> gtk::Widget {
    let tracks: Vec<Track> = p.entry.iter().map(Track::from_song).collect();

    let left = vbox(6);
    left.set_valign(gtk::Align::End);
    left.set_hexpand(true);
    let cover = art::cover(shell::current_class().page_cover());
    shell::page_cover(&cover);
    cover.add_css_class("big");
    cover.set_halign(gtk::Align::Start);
    cover.set_valign(gtk::Align::Start);
    art::load_into(&cover, &app.client(), p.cover_art.as_deref(), 480);
    left.append(&label("PLAYLIST", &["caption-heading", "muted"]));
    let t = label(&p.name, &["title-1", "page-title"]);
    t.set_wrap(true);
    t.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    t.set_lines(2);
    t.set_ellipsize(gtk::pango::EllipsizeMode::End);
    left.append(&t);
    let total: u32 = tracks.iter().filter_map(|t| t.duration).sum();
    left.append(&label(
        &format!("{} {}{}", tracks.len(), if tracks.len() == 1 { "song" } else { "songs" }, if total > 0 { format!(" · {}", fmt_long(total as u64)) } else { String::new() }),
        &["dim"],
    ));
    let src = Source::Playlist { id: p.id.clone(), name: p.name.clone() };
    let actions = hbox(8);
    actions.add_css_class("page-actions");
    actions.set_margin_top(10);
    let play = pages::pill_button("media-playback-start-symbolic", "Play", true);
    {
        let (app, t, src) = (app.clone(), tracks.clone(), src.clone());
        play.connect_clicked(move |_| app.player.play_all(t.clone(), src.clone()));
    }
    let shuffle = pages::circle_button("media-playlist-shuffle-symbolic", "Shuffle");
    {
        let (app, t, src) = (app.clone(), tracks.clone(), src.clone());
        shuffle.connect_clicked(move |_| app.player.play_shuffled(t.clone(), src.clone()));
    }
    let pin = pages::circle_button("view-pin-symbolic", "Pin to the sidebar");
    if is_pinned(app, &p.id) {
        pin.add_css_class("accent");
    }
    {
        let (app, id) = (app.clone(), p.id.clone());
        pin.connect_clicked(move |b| {
            if toggle_pin(&app, &id) {
                b.add_css_class("accent");
                app.toast("Pinned to the sidebar");
            } else {
                b.remove_css_class("accent");
            }
        });
    }
    let del = pages::circle_button("user-trash-symbolic", "Delete playlist");
    {
        let (app, id) = (app.clone(), p.id.clone());
        del.connect_clicked(move |_| confirm_delete(&app, id.clone(), true));
    }
    // Play and Shuffle are always visible; the "…" menu always has Start radio, and in Narrow and Phone also pin and delete.
    let more = gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text("More").build();
    more.add_css_class("circular");
    {
        let (app, id) = (app.clone(), p.id.clone());
        more.set_create_popup_func(move |mb| {
            let mut items: Vec<(String, Rc<dyn Fn()>)> = vec![super::selection::start_radio_item(&app, crate::radio_api::SeedKind::Playlist, id.clone())];
            // Wide pages have the pin and delete buttons; the menu repeats them only where the buttons are folded away.
            if !shell::current_class().compact_bar() {
                mb.set_popover(Some(&menu_popover(items)));
                return;
            }
            let (a, i) = (app.clone(), id.clone());
            items.push((if is_pinned(&app, &id) { "Unpin from the sidebar" } else { "Pin to the sidebar" }.into(), Rc::new(move || {
                toggle_pin(&a, &i);
            })));
            let (a, i) = (app.clone(), id.clone());
            items.push(("Delete playlist".into(), Rc::new(move || confirm_delete(&a, i.clone(), true))));
            mb.set_popover(Some(&menu_popover(items)));
        });
    }
    for w in [play.upcast_ref::<gtk::Widget>(), shuffle.upcast_ref(), pin.upcast_ref(), del.upcast_ref(), more.upcast_ref()] {
        actions.append(w);
    }
    {
        let (pin, del) = (pin.downgrade(), del.downgrade());
        shell::watch_class(move |c| match (pin.upgrade(), del.upgrade()) {
            (Some(pin), Some(del)) => {
                pin.set_visible(!c.compact_bar());
                del.set_visible(!c.compact_bar());
                true
            }
            _ => false,
        });
    }
    left.append(&actions);

    let right = vbox(0);
    right.set_margin_start(8);
    right.set_margin_end(8);
    if tracks.is_empty() {
        right.append(&label("This playlist is empty.", &["dim"]));
    } else {
        let st = lists::track_store(&tracks);
        let (a3, t3, src3) = (app.clone(), tracks.clone(), src.clone());
        let table = lists::track_table(app, &st, Columns::Songs, move |i| a3.player.play_tracks(t3.clone(), i as usize, src3.clone()));
        right.append(&lists::nested_table(&table, &st, Columns::Songs));
    }
    let page = vbox(0);
    page.set_margin_bottom(24);
    page.append(&pages::page_header(&cover, &left));
    page.append(&right);
    scrolled(&page).upcast()
}

pub fn new_playlist_dialog(app: &Rc<App>, song_ids: Vec<String>) {
    let dlg = adw::AlertDialog::new(Some("New playlist"), None);
    let entry = gtk::Entry::builder().placeholder_text("Playlist name").activates_default(true).build();
    dlg.set_extra_child(Some(&entry));
    dlg.add_responses(&[("cancel", "Cancel"), ("create", "Create")]);
    dlg.set_response_appearance("create", adw::ResponseAppearance::Suggested);
    dlg.set_default_response(Some("create"));
    let app = app.clone();
    let window = app.window.clone();
    dlg.connect_response(None, move |_, r| {
        let name = entry.text().trim().to_string();
        if r != "create" || name.is_empty() {
            return;
        }
        let (app, ids) = (app.clone(), song_ids.clone());
        let client = app.client();
        glib::spawn_future_local(async move {
            match rt::net(async move { client.create_playlist(&name, &ids).await }).await {
                Ok(pl) => {
                    if let Some(pl) = pl {
                        note_created(&pl);
                    }
                    shell::refresh_pinned(&app);
                    app.toast("Playlist created");
                }
                Err(e) => app.toast(&format!("Couldn't create the playlist: {e}")),
            }
        });
    });
    dlg.present(Some(&window));
}

/// Pick a playlist to add songs to (or create a new one).
pub fn add_to_playlist_dialog(app: &Rc<App>, song_ids: Vec<String>) {
    let dlg = adw::Dialog::builder().title("Add to playlist").content_width(380).content_height(420).build();
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_margin_start(12);
    list.set_margin_end(12);
    list.set_margin_bottom(12);
    let new_row = adw::ActionRow::builder().title("New playlist…").activatable(true).build();
    new_row.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
    list.append(&new_row);
    {
        let (app, ids, dlg) = (app.clone(), song_ids.clone(), dlg.clone());
        new_row.connect_activated(move |_| {
            dlg.close();
            new_playlist_dialog(&app, ids.clone());
        });
    }
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&scrolled(&list)));
    dlg.set_child(Some(&tv));
    dlg.present(Some(&app.window));

    let (app, dlg2) = (app.clone(), dlg.clone());
    let client = app.client();
    glib::spawn_future_local(async move {
        let Ok(lists) = rt::net(async move { client.get_playlists().await }).await else {
            app.toast("Couldn't load playlists");
            return;
        };
        for p in lists {
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&p.name)).activatable(true).build();
            row.set_subtitle(&format!("{} songs", p.song_count.unwrap_or(0)));
            let (app, ids, dlg, pid, name) = (app.clone(), song_ids.clone(), dlg2.clone(), p.id.clone(), p.name.clone());
            row.connect_activated(move |_| {
                dlg.close();
                let (app, ids, pid, name) = (app.clone(), ids.clone(), pid.clone(), name.clone());
                let client = app.client();
                glib::spawn_future_local(async move {
                    match rt::net(async move { client.add_to_playlist(&pid, &ids).await }).await {
                        Ok(()) => app.toast(&format!("Added to {name}")),
                        Err(e) => app.toast(&format!("Couldn't add: {e}")),
                    }
                });
            });
            list.append(&row);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_drop_and_restore_round_trip() {
        let mut pins: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(drop_pin(&mut pins, "b"), Some(1));
        assert_eq!(pins, ["a", "c"]);
        assert_eq!(drop_pin(&mut pins, "zz"), None);
        restore_pin(&mut pins, "b", 1);
        assert_eq!(pins, ["a", "b", "c"]);
        restore_pin(&mut pins, "b", 0);
        assert_eq!(pins, ["a", "b", "c"]);
        restore_pin(&mut pins, "d", 99);
        assert_eq!(pins, ["a", "b", "c", "d"]);
    }
}
