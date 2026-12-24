//! GTK/libadwaita user interface.

mod aiplaylist;
mod bottombar;
mod devshot;
mod genre_data;
mod genre_map_view;
mod discover;
mod home;
mod layout;
mod library;
mod lists;
mod lyrics;
mod login;
mod mini;
mod mixes;
mod mpris;
mod pages;
mod panel;
mod playlists;
mod prefs;
mod server_page;
mod radio;
mod requests_page;
mod resume;
mod search;
mod shelf;
mod selection;
mod shell;
mod sleep;
mod stats;
mod stats_charts;
mod stats_top;
mod slider;
mod tabbar;
mod tokens;
mod transport;
mod wrapped;
mod updates;
pub mod widgets;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::accent;
use crate::theme;
use crate::api::Client;
use crate::config::{self, Config};
use crate::player::Player;
use crate::{rt, APP_ID};

/// Shared application state, handed around as `Rc<App>`.
pub struct App {
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    pub root_nav: adw::NavigationView,
    pub player: Rc<Player>,
    pub client: RefCell<Option<Client>>,
    pub config: RefCell<Config>,
    pub shell: RefCell<Option<shell::Shell>>,
    pub radio: RefCell<Option<Rc<radio::RadioSession>>>,
    /// Favourite changes made this session, by song id: the table cells hold stale `Track`s.
    pub starred: RefCell<HashMap<String, bool>>,
    /// Every album of the library, fetched once per session for the Genre map and the cleaned genre pages.
    pub album_index: RefCell<Option<std::sync::Arc<Vec<crate::api::Album>>>>,
    /// The server's cleaned genres (`genre_clean`): the cache first, replaced when a refresh finds a new version.
    pub genre_store: RefCell<Option<std::sync::Arc<crate::genre_clean::Store>>>,
    /// When the Library last asked the server (it re-asks at most every `genre_clean::REFRESH_SECS`).
    pub genre_checked: Cell<Option<std::time::Instant>>,
    /// Views to rebuild when the cleaned genres change; each lives only as long as its widget.
    pub genre_subs: RefCell<Vec<(glib::WeakRef<gtk::Widget>, Rc<dyn Fn()>)>>,
}

impl App {
    pub fn client(&self) -> Client {
        self.client.borrow().clone().expect("signed in")
    }

    pub fn toast(&self, msg: &str) {
        // High priority: feedback shows at once even while the resume offer waits for an answer.
        let t = adw::Toast::new(msg);
        t.set_priority(adw::ToastPriority::High);
        self.toasts.add_toast(t);
    }

    pub fn shell(&self) -> Option<shell::Shell> {
        self.shell.borrow().clone()
    }

    /// Push a detail page (album, artist, …) onto the content area. A new destination ends the
    /// "forward" history, like a browser.
    pub fn push(&self, page: &adw::NavigationPage) {
        if let Some(sh) = self.shell() {
            sh.forward.borrow_mut().clear();
            sh.content_nav.push(page);
        }
    }

    pub fn go_album(self: &Rc<Self>, id: &str) {
        self.push(&pages::album_page(self, id));
    }

    pub fn go_artist(self: &Rc<Self>, id: &str) {
        self.push(&pages::artist_page(self, id));
    }

    pub fn go_playlist(self: &Rc<Self>, id: &str) {
        self.push(&playlists::playlist_page(self, id));
    }

    pub fn go_mix(self: &Rc<Self>, id: &str) {
        self.push(&mixes::mix_page(self, id));
    }

    pub fn go_mixes(self: &Rc<Self>) {
        self.push(&mixes::mixes_page(self));
    }

    pub fn go_genre(self: &Rc<Self>, name: &str) {
        self.push(&pages::genre_page(self, name));
    }

    pub fn is_starred(&self, t: &crate::player::Track) -> bool {
        self.starred.borrow().get(&t.id).copied().unwrap_or(t.starred)
    }

    /// Favourite / unfavourite a song on the server and in the queue.
    pub fn set_starred(self: &Rc<Self>, id: &str, on: bool) {
        self.starred.borrow_mut().insert(id.to_string(), on);
        self.player.set_starred(id, on);
        let (app, id) = (self.clone(), id.to_string());
        let client = self.client();
        glib::spawn_future_local(async move {
            let id2 = id.clone();
            if let Err(e) = rt::net(async move { client.star(&id2, on).await }).await {
                app.starred.borrow_mut().insert(id.clone(), !on);
                app.player.set_starred(&id, !on);
                app.toast(&format!("Couldn't update the favorite: {e}"));
            }
        });
    }

    /// The x on an Up next row: removes the song and offers Undo, which puts it back at the same position.
    pub fn remove_from_queue(self: &Rc<Self>, pos: usize) {
        let Some(track) = self.player.remove_at(pos) else { return };
        let toast = adw::Toast::new(&format!("Removed {}", track.title));
        // Nothing to put it back into once the queue has been emptied.
        if self.player.queue_len() > 0 {
            toast.set_button_label(Some("Undo"));
            let app = self.clone();
            toast.connect_button_clicked(move |_| app.player.restore_at(pos, track.clone()));
        }
        self.toasts.add_toast(toast);
    }

    /// "Clear" under Up next: drops the songs after the current one (it keeps playing) and offers Undo.
    pub fn clear_upcoming(self: &Rc<Self>) {
        let removed = self.player.clear_upcoming();
        if removed.is_empty() {
            return;
        }
        let n = removed.len();
        let toast = adw::Toast::new(&format!("Cleared {n} {}", if n == 1 { "song" } else { "songs" }));
        toast.set_button_label(Some("Undo"));
        let app = self.clone();
        toast.connect_button_clicked(move |_| app.player.restore_upcoming(removed.clone()));
        self.toasts.add_toast(toast);
    }

    pub fn sign_in(self: &Rc<Self>, client: Client) {
        *self.client.borrow_mut() = Some(client.clone());
        self.player.set_client(Some(client.clone()));
        let main = shell::build(self);
        self.root_nav.replace(&[main]);
        let vol = self.config.borrow().volume.unwrap_or(1.0);
        self.player.set_volume(vol);
        *self.radio.borrow_mut() = Some(radio::RadioSession::new(self));
        self.player.set_quality(self.config.borrow().stream_quality);
        self.player.set_replay_gain(self.config.borrow().replay_gain);
        {
            let c = self.config.borrow();
            self.player.set_buffer(c.buffer_count(), c.buffer_mobile);
        }
        // Plays that couldn't be reported earlier: try now and every 5 minutes.
        {
            let c = client.clone();
            rt::spawn_bg(async move {
                crate::plays::flush(&c).await;
            });
            let weak = Rc::downgrade(self);
            glib::timeout_add_seconds_local(300, move || {
                let Some(app) = weak.upgrade() else { return glib::ControlFlow::Break };
                if let Some(c) = app.client.borrow().clone() {
                    rt::spawn_bg(async move {
                        crate::plays::flush(&c).await;
                    });
                }
                glib::ControlFlow::Continue
            });
        }
        // Back online: whatever is owed goes out at once, not at the next 5 minute tick.
        {
            let weak = Rc::downgrade(self);
            gio::NetworkMonitor::default().connect_network_changed(move |_, available| {
                let Some(app) = weak.upgrade() else { return };
                let client = app.client.borrow().clone();
                if let (true, Some(c)) = (available, client) {
                    rt::spawn_bg(async move {
                        crate::plays::flush(&c).await;
                    });
                }
            });
        }
        let restored = self.player.restore(&client);
        resume::check_on_start(self, restored);
        requests_page::start_poller(self);
        devshot::maybe_start(self);
    }

    pub fn sign_out(self: &Rc<Self>) {
        let cfg = self.config.borrow().clone();
        sleep::clear(self);
        self.player.clear();
        self.player.set_client(None);
        *self.client.borrow_mut() = None;
        *self.radio.borrow_mut() = None;
        *self.shell.borrow_mut() = None;
        self.starred.borrow_mut().clear();
        *self.album_index.borrow_mut() = None;
        *self.genre_store.borrow_mut() = None;
        self.genre_checked.set(None);
        {
            let mut c = self.config.borrow_mut();
            c.user.clear();
            config::save_config(&c);
        }
        let app = self.clone();
        glib::spawn_future_local(async move {
            config::delete_password(&cfg.server, &cfg.user).await;
            let page = login::page(&app, &cfg.server, "", "", None);
            app.root_nav.replace(&[page]);
        });
    }

    pub fn show_login(self: &Rc<Self>, server: &str, user: &str, error: Option<&str>) {
        let page = login::page(self, server, user, "", error);
        self.root_nav.replace(&[page]);
        devshot::login_shot(self, error);
    }
}

thread_local! {
    static STYLE: gtk::CssProvider = gtk::CssProvider::new();
}

/// Make `name` the live accent: reload the stylesheet, redraw every custom-drawn widget and the tab icons.
/// Pages built later pick it up as they are built.
pub fn apply_accent(app: &App, name: &str) {
    accent::set_index(accent::index_of(Some(name)));
    reload_style(app);
}

fn redraw_all() {
    fn redraw(w: &gtk::Widget) {
        if w.is::<gtk::DrawingArea>() {
            w.queue_draw();
        }
        let mut c = w.first_child();
        while let Some(x) = c {
            redraw(&x);
            c = x.next_sibling();
        }
    }
    for win in gtk::Window::list_toplevels() {
        redraw(win.upcast_ref());
    }
}

fn reload_style(app: &App) {
    STYLE.with(|p| p.load_from_string(&accent::css()));
    redraw_all();
    if let Some(sh) = app.shell() {
        sh.tabbar.refresh_accent();
    }
}

/// Make `mode` the live theme: libadwaita's colour scheme (force dark / force light / follow the desktop), our own
/// palette flag, the stylesheet, and every custom-drawn widget. `System` is re-resolved whenever the desktop flips.
pub fn apply_theme(app: &App, mode: theme::Mode) {
    resolve_theme(mode);
    reload_style(app);
    // Registered once; it re-reads the saved mode, so a later pick needs no new handler.
    thread_local!(static WATCHING: Cell<bool> = const { Cell::new(false) });
    if !WATCHING.with(|w| w.replace(true)) {
        adw::StyleManager::default().connect_dark_notify(|sm| {
            if theme::Mode::from_name(config::load_config().theme.as_deref()) == theme::Mode::System {
                theme::set_dark(sm.is_dark());
                STYLE.with(|p| p.load_from_string(&accent::css()));
                redraw_all();
            }
        });
    }
}

fn resolve_theme(mode: theme::Mode) {
    let sm = adw::StyleManager::default();
    sm.set_color_scheme(match mode {
        theme::Mode::System => adw::ColorScheme::Default,
        theme::Mode::Light => adw::ColorScheme::ForceLight,
        theme::Mode::Dark => adw::ColorScheme::ForceDark,
    });
    theme::set_dark(mode.resolve(sm.is_dark()));
}

pub fn setup_style(saved: Option<&str>, saved_theme: Option<&str>) {
    accent::set_index(accent::index_of(saved));
    resolve_theme(theme::Mode::from_name(saved_theme));
    let provider = STYLE.with(|p| p.clone());
    provider.load_from_string(&accent::css());
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        gtk::IconTheme::for_display(&display).add_search_path(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
    }
    gtk::Window::set_default_icon_name(APP_ID);
}

/// Dev-only: `STEREO_WINDOW_WIDTH` / `STEREO_WINDOW_HEIGHT` force the initial size (layout screenshots).
fn dev_size(var: &str) -> Option<i32> {
    std::env::var(var).ok()?.parse().ok()
}

pub fn activate(gapp: &adw::Application) {
    if let Some(w) = gapp.active_window() {
        w.present();
        return;
    }
    let window = adw::ApplicationWindow::builder()
        .application(gapp)
        .title("Stereo")
        .default_width(dev_size("STEREO_WINDOW_WIDTH").unwrap_or(1280))
        .default_height(dev_size("STEREO_WINDOW_HEIGHT").unwrap_or(800))
        .width_request(layout::WINDOW_MIN.0)
        .height_request(layout::WINDOW_MIN.1)
        .build();
    let toasts = adw::ToastOverlay::new();
    let root_nav = adw::NavigationView::new();
    toasts.set_child(Some(&root_nav));
    window.set_content(Some(&toasts));

    let player = Player::new();
    let app = Rc::new(App {
        window: window.clone(),
        toasts,
        root_nav,
        player: player.clone(),
        client: RefCell::new(None),
        config: RefCell::new(config::load_config()),
        shell: RefCell::new(None),
        radio: RefCell::new(None),
        starred: RefCell::new(HashMap::new()),
        album_index: RefCell::new(None),
        genre_store: RefCell::new(None),
        genre_checked: Cell::new(None),
        genre_subs: RefCell::new(Vec::new()),
    });
    {
        let p = player.clone();
        window.connect_close_request(move |w| {
            // With the mini player open the app keeps running (playback on the shared player):
            // hide the main window; closing the mini window then ends the app.
            if mini::window().is_some() {
                w.set_visible(false);
                return glib::Propagation::Stop;
            }
            p.shutdown();
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        player.connect(move |e| {
            if e == crate::player::Event::Sleep {
                sleep::fired(&a);
            }
            if e == crate::player::Event::Error {
                let title = a.player.last_error_title().unwrap_or_else(|| "this song".into());
                a.toast(&format!("Couldn't play {title}"));
            }
        });
    }
    mpris::init(&app);
    prefs::install_actions(&app, gapp);
    updates::check_if_due(&app);
    requests_page::install_actions(&app, gapp);
    resume::watch_focus(&app);
    window.present();

    // Sign in: saved server + user, password from the keyring (or env for dev/test).
    let a = app.clone();
    glib::spawn_future_local(async move {
        let cfg = a.config.borrow().clone();
        let env_pw = std::env::var("STEREO_PASSWORD").ok().filter(|s| !s.is_empty());
        let server = std::env::var("STEREO_SERVER").ok().filter(|s| !s.is_empty()).unwrap_or(cfg.server.clone());
        let user = std::env::var("STEREO_USER").ok().filter(|s| !s.is_empty()).unwrap_or(cfg.user.clone());
        if server.is_empty() || user.is_empty() {
            return a.show_login(&server, &user, None);
        }
        let password = match env_pw {
            Some(p) => Some(p),
            // A locked keyring may wait on an unlock prompt; don't leave the window on a spinner forever.
            None => glib::future_with_timeout(std::time::Duration::from_secs(20), config::load_password(&server, &user))
                .await
                .ok()
                .flatten(),
        };
        let Some(password) = password else {
            return a.show_login(&server, &user, None);
        };
        let client = Client::new(&server, &user, &password);
        let c = client.clone();
        match rt::net(async move { c.ping().await }).await {
            Ok(()) => a.sign_in(client),
            Err(e) => a.show_login(&server, &user, Some(&e.to_string())),
        }
    });
    // Until the check above finishes, show the login page shell so the window is never empty.
    app.root_nav.add(&widgets::splash_page());
}

#[allow(dead_code)]
type Sections = HashMap<&'static str, adw::NavigationPage>;
