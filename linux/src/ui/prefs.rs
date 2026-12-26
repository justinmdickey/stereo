//! App menu, actions, preferences.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use super::{shell, App};
use crate::accent;
use crate::config;
use crate::quality::StreamQuality;
use crate::replaygain;
use crate::api::Client;
use crate::rt;
use crate::settings_logic::{check_ai, check_radio, connect_then_save, describe_api, normalize_address, opening_status, secret_in_use, server_rows, Status, BAD_ADDRESS, SECTIONS};
use super::server_page::{self, Field, FieldKind};

thread_local! {
    static MENU: gio::Menu = build_menu();
    static STATS_ITEM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The one main menu the three menu buttons share (so "Stats" can come and go with the size class).
pub fn app_menu() -> gio::Menu {
    MENU.with(|m| m.clone())
}

/// 720 px and up: the main menu has a "Stats" item (under 720 the chart icon in the header does that job).
pub fn sync_stats_item(on: bool) {
    if STATS_ITEM.with(|s| s.replace(on)) == on {
        return;
    }
    MENU.with(|m| {
        if on {
            m.insert(0, Some("Stats"), Some("app.stats"));
        } else {
            m.remove(0);
        }
    });
}

fn build_menu() -> gio::Menu {
    let m = gio::Menu::new();
    m.append(Some("Preferences"), Some("app.preferences"));
    m.append(Some("Keyboard Shortcuts"), Some("app.shortcuts"));
    m.append(Some("Sign out"), Some("app.sign-out"));
    m.append(Some("Quit"), Some("app.quit"));
    m
}

pub fn install_actions(app: &Rc<App>, gapp: &adw::Application) {
    super::updates::on_available(|on| {
        MENU.with(|m| {
            let at = STATS_ITEM.with(|s| s.get()) as i32;
            m.remove(at);
            m.insert(at, Some(if on { "Preferences · Update available" } else { "Preferences" }), Some("app.preferences"));
        });
    });
    let add = |name: &str, f: Box<dyn Fn()>| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        gapp.add_action(&a);
    };
    {
        let app = app.clone();
        add("preferences", Box::new(move || preferences(&app)));
    }
    {
        let app = app.clone();
        add("stats", Box::new(move || super::stats::open(&app)));
    }
    {
        let app = app.clone();
        add("sign-out", Box::new(move || app.sign_out()));
    }
    {
        let g = gapp.clone();
        add("quit", Box::new(move || g.quit()));
    }
    {
        let app = app.clone();
        add("search", Box::new(move || shell::focus_search(&app)));
    }
    {
        let app = app.clone();
        add("play-pause", Box::new(move || app.player.toggle()));
    }
    {
        let app = app.clone();
        add("mini-player", Box::new(move || super::mini::open(&app)));
    }
    {
        let app = app.clone();
        add("back", Box::new(move || shell::back(&app)));
    }
    {
        let app = app.clone();
        add("forward", Box::new(move || shell::forward(&app)));
    }
    {
        let app = app.clone();
        add("toggle-sidebar", Box::new(move || shell::toggle_sidebar(&app)));
    }
    {
        let app = app.clone();
        add("shortcuts", Box::new(move || shortcuts(&app)));
    }
    for (i, (key, _, _, _)) in shell::SECTIONS.iter().enumerate() {
        let app = app.clone();
        let key = *key;
        add(&format!("section-{}", i + 1), Box::new(move || shell::select(&app, key)));
        gapp.set_accels_for_action(&format!("app.section-{}", i + 1), &[&format!("<primary>{}", i + 1)]);
    }
    gapp.set_accels_for_action("app.stats", &["<primary>i"]);
    gapp.set_accels_for_action("app.mini-player", &["<primary>m"]);
    gapp.set_accels_for_action("app.quit", &["<primary>q"]);
    gapp.set_accels_for_action("app.preferences", &["<primary>comma"]);
    gapp.set_accels_for_action("app.search", &["<primary>k", "<primary>f"]);
    gapp.set_accels_for_action("app.back", &["<alt>Left"]);
    gapp.set_accels_for_action("app.forward", &["<alt>Right"]);
    gapp.set_accels_for_action("app.toggle-sidebar", &["F9"]);
    gapp.set_accels_for_action("app.shortcuts", &["<primary>question", "<primary><shift>slash"]);

    // Space toggles playback from the capture phase, before a focused button or list row can activate itself.
    // Only a text field keeps it, so typing a space still works.
    let space = gtk::EventControllerKey::new();
    space.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let app = app.clone();
        space.connect_key_pressed(move |_, key, _, state| {
            use gtk::gdk::ModifierType as M;
            if key != gtk::gdk::Key::space || state.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SHIFT_MASK) {
                return glib::Propagation::Proceed;
            }
            if focus_is_text(gtk::prelude::GtkWindowExt::focus(&app.window)) {
                return glib::Propagation::Proceed;
            }
            app.player.toggle();
            glib::Propagation::Stop
        });
    }
    app.window.add_controller(space);

    // The other shortcuts stay on the bubble phase so arrow keys still work in lists and sliders.
    let keys = gtk::EventControllerKey::new();
    {
        let app = app.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            use gtk::gdk::{Key, ModifierType as M};
            let ctrl = state.contains(M::CONTROL_MASK) && !state.contains(M::ALT_MASK);
            let shift = state.contains(M::SHIFT_MASK) && !state.intersects(M::CONTROL_MASK | M::ALT_MASK);
            let p = &app.player;
            // These run only for keys nothing focused (an entry, a slider, a list) took first.
            if ctrl && key == Key::Right {
                p.next();
            } else if ctrl && key == Key::Left {
                p.prev();
            } else if shift && key == Key::Right {
                p.seek_ms(p.position_ms() + 5_000);
            } else if shift && key == Key::Left {
                p.seek_ms(p.position_ms().saturating_sub(5_000));
            } else if ctrl && (key == Key::Up || key == Key::Down) {
                let v = (p.volume() + if key == Key::Up { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
                p.set_volume(v);
                let mut c = app.config.borrow_mut();
                c.volume = Some(v);
                config::save_config(&c);
            } else if ctrl && state.contains(M::SHIFT_MASK) && (key == Key::l || key == Key::L) {
                // Ctrl+Shift+L: the Lyrics tab (docked panel) or the full lyrics view (under 720 px)
                if let Some(sh) = app.shell() {
                    super::shell::set_panel(&app, true);
                    sh.panel.toggle_lyrics();
                }
            } else if ctrl && (key == Key::l || key == Key::L) {
                if let Some(t) = p.current().filter(|t| !t.is_dj()) {
                    let on = !app.is_starred(&t);
                    app.set_starred(&t.id, on);
                    app.toast(if on { "Added to favorites" } else { "Removed from favorites" });
                }
            } else {
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Stop
        });
    }
    app.window.add_controller(keys);
}

/// True when the focused widget is, or sits inside, something you type into.
pub fn focus_is_text(mut w: Option<gtk::Widget>) -> bool {
    while let Some(x) = w {
        if x.is::<gtk::Text>() || x.is::<gtk::Editable>() || x.is::<gtk::TextView>() {
            return true;
        }
        w = x.parent();
    }
    false
}

/// The keyboard shortcuts window.
fn shortcuts(app: &Rc<App>) {
    let dlg = adw::ShortcutsDialog::new();
    let section = |title: &str, items: &[(&str, &str)]| {
        let s = adw::ShortcutsSection::new(Some(title));
        for (accel, label) in items {
            s.add(adw::ShortcutsItem::new(label, accel));
        }
        s
    };
    dlg.add(section(
        "Playback",
        &[
            ("space", "Play / pause"),
            ("<primary>Right", "Next song"),
            ("<primary>Left", "Previous song"),
            ("<shift>Right", "Forward 5 seconds"),
            ("<shift>Left", "Back 5 seconds"),
            ("<primary>Up", "Volume up"),
            ("<primary>Down", "Volume down"),
            ("<primary>l", "Favorite the current song"),
            ("<primary><shift>l", "Lyrics tab, or the full lyrics view"),
            ("<primary>m", "Open the mini player"),
        ],
    ));
    dlg.add(section(
        "Navigation",
        &[
            ("<primary>1", "Home"),
            ("<primary>2", "Library"),
            ("<primary>3", "Search"),
            ("<primary>4", "Playlists"),
            ("<primary>5", "Radio"),
            ("<primary>i", "Stats"),
            ("<alt>Left", "Back"),
            ("<alt>Right", "Forward"),
            ("<primary>k <primary>f", "Search"),
            ("F9", "Fold the sidebar to icons, or open the drawer"),
        ],
    ));
    dlg.add(section("General", &[("<primary>comma", "Preferences"), ("<primary>question", "Keyboard shortcuts"), ("<primary>q", "Quit")]));
    dlg.present(Some(&app.window));
}

/// Preferences. Same sections, order and wording as Android's Settings (docs/design.md, "Settings (both apps)"):
/// Servers · Playback · Notifications · Stats · Appearance · About · Update (the desktop app has no Downloads).
/// Row vocabulary: switch row = toggle, combo row = choice, entry row = text, red row = destructive action
/// (confirms first), `property` row = read-only info, chevron row = opens a Server screen or sub-page.
///
/// It is a page pushed onto the main window, not an `AdwPreferencesDialog`: a libadwaita dialog never goes narrower
/// than about 360 px and cropped on the right below that, while a page follows the window down to 300 px.
fn preferences(app: &Rc<App>) {
    if app.root_nav.visible_page().and_then(|p| p.tag()).as_deref() == Some("preferences") {
        return;
    }
    let left = gtk::Box::new(gtk::Orientation::Vertical, 24);
    let right = gtk::Box::new(gtk::Orientation::Vertical, 24);
    let (servers, refresh_servers) = servers_group(app);
    for (i, name) in SECTIONS.into_iter().enumerate() {
        let g = match name {
            "Servers" => servers.clone(),
            "Playback" => playback_group(app),
            "Notifications" => notifications_group(app),
            "Stats" => stats_group(app),
            "Appearance" => appearance_group(app),
            "About" => about_group(app),
            _ => super::updates::group(app),
        };
        (if i < 2 { &left } else { &right }).append(&g);
    }
    // The page fills the window: two columns of groups, read left then right, and one column when narrow.
    let cols = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    cols.add_css_class("prefs");
    cols.set_homogeneous(true);
    cols.append(&left);
    cols.append(&right);
    let sw = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&cols).build();
    let bin = adw::BreakpointBin::builder().width_request(300).height_request(200).child(&sw).build();
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 860px").expect("a valid condition"));
    narrow.add_setter(&cols, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
    narrow.add_setter(&cols, "homogeneous", Some(&false.to_value()));
    narrow.add_setter(&cols, "margin-start", Some(&12i32.to_value()));
    narrow.add_setter(&cols, "margin-end", Some(&12i32.to_value()));
    cols.set_margin_start(24);
    cols.set_margin_end(24);
    cols.set_margin_top(12);
    cols.set_margin_bottom(24);
    bin.add_breakpoint(narrow);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&bin));
    let nav_page = adw::NavigationPage::builder().title("Preferences").tag("preferences").child(&toolbar).build();
    nav_page.connect_showing({
        let app = app.clone();
        move |_| {
            refresh_servers();
            super::updates::check_if_due(&app);
        }
    });
    app.root_nav.push(&nav_page);
    // Dev screenshots only: STEREO_SHOTS_PREFS_SCROLL=<pixels> scrolls the page so the lower sections can be shot.
    if let Some(px) = std::env::var("STEREO_SHOTS_PREFS_SCROLL").ok().and_then(|v| v.parse::<f64>().ok()) {
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || sw.vadjustment().set_value(px));
    }
}

/// A read-only row: muted title above the value, no suffix, not activatable.
pub fn info_row(title: &str, value: &str) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(glib::markup_escape_text(title)).subtitle(glib::markup_escape_text(value)).subtitle_selectable(true).build();
    r.add_css_class("property");
    r
}

/// A red row: it destroys something, so it asks first. `confirm` is (question, one sentence of consequence, verb).
fn destructive_row(app: &Rc<App>, title: &str, confirm: (&'static str, &'static str, &'static str), on_confirm: Rc<dyn Fn()>) -> adw::ActionRow {
    let out = adw::ActionRow::builder().title(title).activatable(true).build();
    out.add_css_class("error");
    let app = app.clone();
    out.connect_activated(move |_| {
        let d = adw::AlertDialog::new(Some(confirm.0), Some(confirm.1));
        d.add_responses(&[("cancel", "Cancel"), ("go", confirm.2)]);
        d.set_response_appearance("go", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("cancel"));
        d.set_close_response("cancel");
        let on_confirm = on_confirm.clone();
        d.connect_response(None, move |_, r| {
            if r == "go" {
                on_confirm();
            }
        });
        d.present(Some(&app.window));
    });
    out
}

/// A Server row: name, host (and user) as the second line, a status dot and a chevron.
fn server_row(name: &str, host: &str, status: Status, on_open: impl Fn() + 'static) -> (adw::ActionRow, Rc<dyn Fn(Status)>) {
    let r = adw::ActionRow::builder().title(name).subtitle(glib::markup_escape_text(host)).activatable(true).build();
    let (dot, set) = server_page::status_dot(status);
    r.add_suffix(&dot);
    r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    r.connect_activated(move |_| on_open());
    (r, set)
}

fn http_of(app: &Rc<App>) -> reqwest::Client {
    app.client.borrow().as_ref().map(|c| c.http().clone()).unwrap_or_default()
}

/// Servers: Navidrome, Radio, AI model. The second value refreshes the rows from what is saved now and checks each server once
/// (one cheap request each, 5 s); Preferences calls it every time the page is shown, so a change made on a Server screen is
/// there when you come back.
fn servers_group(app: &Rc<App>) -> (adw::PreferencesGroup, Rc<dyn Fn()>) {
    let g = adw::PreferencesGroup::builder().title("Servers").build();
    let (nav_row, nav_set) = server_row("Navidrome", "", Status::NotSet, {
        let app = app.clone();
        move || navidrome_page(&app)
    });
    g.add(&nav_row);
    let (radio_row, radio_set) = server_row("Radio", "", Status::NotSet, {
        let app = app.clone();
        move || radio_page(&app)
    });
    g.add(&radio_row);

    // AI model: Default / Custom. Custom opens its Server screen.
    let mode = adw::ComboRow::builder().title("AI model").model(&gtk::StringList::new(&["Default", "Custom"])).build();
    mode.set_tooltip_text(Some("Default uses the radio server's model. Custom uses an OpenAI-compatible endpoint of your own."));
    g.add(&mode);
    // Set while `refresh` writes the saved choice into the row, so that is not taken for a pick.
    let showing = Rc::new(std::cell::Cell::new(false));
    {
        let (app, showing) = (app.clone(), showing.clone());
        mode.connect_selected_notify(move |r| {
            if showing.get() {
                return;
            }
            let on = r.selected() == 1;
            {
                let mut c = app.config.borrow_mut();
                if !on {
                    c.ai_custom = false;
                    config::save_config(&c);
                    return;
                }
                // Custom with a complete saved endpoint is on straight away; the Server screen edits it.
                if c.ai_base_url.as_deref().is_some_and(|u| !u.is_empty()) && c.ai_model.as_deref().is_some_and(|m| !m.is_empty()) {
                    c.ai_custom = true;
                    config::save_config(&c);
                }
            }
            ai_page(&app);
        });
    }

    let round = Rc::new(std::cell::Cell::new(0u32));
    let app = app.clone();
    let refresh = Rc::new(move || {
        let n = round.get() + 1;
        round.set(n);
        let client = app.client.borrow().clone();
        let (server, user) = client.as_ref().map(|c| (c.server().to_string(), c.user().to_string())).unwrap_or_default();
        let rows = server_rows(&server, &user, &app.config.borrow());
        nav_row.set_subtitle(&glib::markup_escape_text(&rows.navidrome));
        radio_row.set_subtitle(&glib::markup_escape_text(&rows.radio));
        showing.set(true);
        mode.set_selected(rows.ai_custom as u32);
        showing.set(false);

        nav_set(opening_status(client.is_some()));
        if let Some(c) = client {
            let (set, round) = (nav_set.clone(), round.clone());
            glib::spawn_future_local(async move {
                let st = check_navidrome(c).await;
                if round.get() == n {
                    set(st);
                }
            });
        }
        let has_radio = app.config.borrow().has_radio();
        radio_set(opening_status(has_radio));
        if has_radio {
            let (set, round, http, url) = (radio_set.clone(), round.clone(), http_of(&app), app.config.borrow().radio_url());
            glib::spawn_future_local(async move {
                let ok = rt::net(async move { check_radio(&http, &url).await }).await;
                if round.get() == n {
                    set(if ok.is_ok() { Status::Connected } else { Status::CantConnect });
                }
            });
        }
    });
    (g, refresh)
}

/// One ping of the signed-in server, at most 5 s.
async fn check_navidrome(c: Client) -> Status {
    let ok = rt::net(async move { tokio::time::timeout(std::time::Duration::from_secs(5), c.ping()).await }).await;
    if matches!(ok, Ok(Ok(()))) {
        Status::Connected
    } else {
        Status::CantConnect
    }
}

fn push(app: &Rc<App>, page: &adw::NavigationPage) {
    app.root_nav.push(page);
}

fn remove_group(row: adw::ActionRow) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::new();
    g.add(&row);
    g
}

/// Navidrome: Address, Username (info), Connect, Sign out. Same account, new address: tested first, nothing lost on failure.
fn navidrome_page(app: &Rc<App>) {
    let (server, user) = {
        let c = app.client.borrow();
        c.as_ref().map(|c| (c.server().to_string(), c.user().to_string())).unwrap_or_default()
    };
    let connect: Rc<dyn Fn(Vec<String>, Box<dyn FnOnce(Result<(), String>)>)> = {
        let (app, old_server, user) = (app.clone(), server.clone(), user.clone());
        Rc::new(move |vals, done| {
            let (app, old_server, user) = (app.clone(), old_server.clone(), user.clone());
            let Some(addr) = normalize_address(&vals[0]) else { return done(Err(BAD_ADDRESS.into())) };
            glib::spawn_future_local(async move {
                let Some(pw) = config::load_password(&old_server, &user).await else {
                    return done(Err("Sign out, then sign in again.".into()));
                };
                let client = Client::new(&addr, &user, &pw);
                let c = client.clone();
                let result = connect_then_save(
                    async move { rt::net(async move { c.ping().await }).await.map_err(|e| describe_api(&e)) },
                    {
                        let (app, addr, user, pw, old_server, client) = (app.clone(), addr.clone(), user.clone(), pw.clone(), old_server.clone(), client.clone());
                        async move {
                            if addr != old_server {
                                let _ = config::store_password(&addr, &user, &pw).await;
                                config::delete_password(&old_server, &user).await;
                                {
                                    let mut c = app.config.borrow_mut();
                                    c.server = addr.clone();
                                    config::save_config(&c);
                                }
                                // Same account on a new address: rebuild the session around the new client.
                                app.sign_in(client);
                            }
                        }
                    },
                )
                .await;
                done(result);
            });
        })
    };
    let out = destructive_row(app, "Sign out", ("Sign out?", "This stops playback and signs you out of this account.", "Sign out"), {
        let app = app.clone();
        Rc::new(move || app.sign_out())
    });
    let sp = server_page::build(
        "Navidrome",
        opening_status(!server.is_empty()),
        vec![
            Field { title: "Address", text: server.clone(), kind: FieldKind::Text },
            Field { title: "Username", text: user, kind: FieldKind::ReadOnly },
        ],
        !server.is_empty(),
        connect,
        Some(remove_group(out)),
    );
    if let Some(c) = app.client.borrow().clone() {
        let set = sp.set_status.clone();
        glib::spawn_future_local(async move { set(check_navidrome(c).await) });
    }
    push(app, &sp.page);
}

/// Radio: Address, Connect, Remove.
fn radio_page(app: &Rc<App>) {
    let url = app.config.borrow().radio_url();
    let has = app.config.borrow().has_radio();
    let http = http_of(app);
    let connect: Rc<dyn Fn(Vec<String>, Box<dyn FnOnce(Result<(), String>)>)> = {
        let app = app.clone();
        Rc::new(move |vals, done| {
            let (app, http, raw) = (app.clone(), http.clone(), vals[0].clone());
            glib::spawn_future_local(async move {
                let Some(addr) = normalize_address(&raw) else { return done(Err(BAD_ADDRESS.into())) };
                let r = connect_then_save(
                    async move { rt::net(async move { check_radio(&http, &raw).await }).await },
                    {
                        let app = app.clone();
                        async move {
                            app.config.borrow_mut().radio_url = Some(addr);
                            config::save_config(&app.config.borrow());
                            if let Some(sh) = app.shell() {
                                sh.set_radio_visible(true);
                            }
                        }
                    },
                )
                .await;
                done(r);
            });
        })
    };
    let footer = has.then(|| {
        remove_group(destructive_row(app, "Remove", ("Remove the radio server?", "Stereo FM, Discover and requests stay hidden until you add one again.", "Remove"), {
            let app = app.clone();
            Rc::new(move || {
                app.config.borrow_mut().radio_url = None;
                config::save_config(&app.config.borrow());
                if let Some(sh) = app.shell() {
                    sh.set_radio_visible(app.config.borrow().has_radio());
                }
                app.root_nav.pop();
            })
        }))
    });
    let sp = server_page::build("Radio", opening_status(has), vec![Field { title: "Address", text: url.clone(), kind: FieldKind::Text }], true, connect, footer);
    if has {
        let (set, http2) = (sp.set_status.clone(), http_of(app));
        glib::spawn_future_local(async move {
            let ok = rt::net(async move { check_radio(&http2, &url).await }).await;
            set(if ok.is_ok() { Status::Connected } else { Status::CantConnect });
        });
    }
    push(app, &sp.page);
}

/// AI model, Custom: Address, Model, API key (kept in the keyring), Connect, Remove.
fn ai_page(app: &Rc<App>) {
    let app = app.clone();
    glib::spawn_future_local(async move {
        let key = rt::net(async { config::load_ai_key().await }).await.unwrap_or_default();
        let (addr, model, had_key) = {
            let c = app.config.borrow();
            (c.ai_base_url.clone().unwrap_or_default(), c.ai_model.clone().unwrap_or_default(), !key.is_empty())
        };
        let configured = !addr.is_empty() && !model.is_empty();
        let http = http_of(&app);
        let connect: Rc<dyn Fn(Vec<String>, Box<dyn FnOnce(Result<(), String>)>)> = {
            let app = app.clone();
            Rc::new(move |vals, done| {
                let (app, http) = (app.clone(), http.clone());
                glib::spawn_future_local(async move {
                    let (raw, model, typed) = (vals[0].clone(), vals[1].trim().to_string(), vals[2].trim().to_string());
                    let Some(addr) = normalize_address(&raw) else { return done(Err(BAD_ADDRESS.into())) };
                    if model.is_empty() {
                        return done(Err("Enter a model name.".into()));
                    }
                    // An empty field keeps the saved key; Remove is what deletes it.
                    let saved = rt::net(async { config::load_ai_key().await }).await.unwrap_or_default();
                    let k = secret_in_use(&typed, &saved);
                    let r = connect_then_save(
                        async move { rt::net(async move { check_ai(&http, &raw, &k).await }).await },
                        {
                            let app = app.clone();
                            async move {
                                {
                                    let mut c = app.config.borrow_mut();
                                    c.ai_custom = true;
                                    c.ai_base_url = Some(addr);
                                    c.ai_model = Some(model);
                                    config::save_config(&c);
                                }
                                if !typed.is_empty() {
                                    if let Err(e) = rt::net(async move { config::store_ai_key(&typed).await }).await {
                                        app.toast(&format!("Couldn't save the key: {e}"));
                                    }
                                }
                            }
                        },
                    )
                    .await;
                    done(r);
                });
            })
        };
        let footer = (configured || had_key).then(|| {
            remove_group(destructive_row(&app, "Remove", ("Remove the custom model?", "AI playlists go back to the radio server's default model.", "Remove"), {
                let app = app.clone();
                Rc::new(move || {
                    {
                        let mut c = app.config.borrow_mut();
                        c.ai_custom = false;
                        c.ai_base_url = None;
                        c.ai_model = None;
                        config::save_config(&c);
                    }
                    let app2 = app.clone();
                    glib::spawn_future_local(async move {
                        rt::net(async { config::delete_ai_key().await }).await;
                        app2.root_nav.pop();
                    });
                })
            }))
        });
        let sp = server_page::build(
            "AI model",
            opening_status(configured),
            vec![
                Field { title: "Address", text: addr.clone(), kind: FieldKind::Text },
                Field { title: "Model", text: model, kind: FieldKind::Text },
                Field { title: "API key", text: String::new(), kind: FieldKind::Secret { saved: had_key } },
            ],
            true,
            connect,
            footer,
        );
        if configured {
            let (set, http2) = (sp.set_status.clone(), http_of(&app));
            glib::spawn_future_local(async move {
                let ok = rt::net(async move { check_ai(&http2, &addr, &key).await }).await;
                set(if ok.is_ok() { Status::Connected } else { Status::CantConnect });
            });
        }
        push(&app, &sp.page);
    });
}

/// Eight round swatches; the picked one has a ring and a check. Applies at once and is saved.
fn appearance_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("Appearance").build();
    // Theme first (same order as Android): System / Light / Dark, applied at once and saved.
    let names: Vec<&str> = crate::theme::Mode::ALL.iter().map(|m| m.name()).collect();
    let theme_row = adw::ComboRow::builder().title("Theme").model(&gtk::StringList::new(&names)).build();
    let current = crate::theme::Mode::from_name(app.config.borrow().theme.as_deref());
    theme_row.set_selected(crate::theme::Mode::ALL.iter().position(|m| *m == current).unwrap_or(2) as u32);
    {
        let app = app.clone();
        theme_row.connect_selected_notify(move |r| {
            let mode = crate::theme::Mode::ALL[(r.selected() as usize).min(2)];
            {
                let mut c = app.config.borrow_mut();
                if c.theme.as_deref() == Some(mode.name()) {
                    return;
                }
                c.theme = Some(mode.name().to_string());
                config::save_config(&c);
            }
            super::apply_theme(&app, mode);
        });
    }
    g.add(&theme_row);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::Start);
    row.set_margin_top(6);
    row.set_margin_bottom(6);
    let label = gtk::Label::builder().label("Accent").halign(gtk::Align::Start).css_classes(["heading"]).build();
    let areas: Rc<std::cell::RefCell<Vec<gtk::DrawingArea>>> = Rc::default();
    for (i, (name, hex)) in accent::SWATCHES.iter().enumerate() {
        let area = gtk::DrawingArea::new();
        area.set_content_width(32);
        area.set_content_height(32);
        area.set_can_target(false);
        area.set_draw_func(move |_, cr, w, h| {
            let (w, h) = (w as f64, h as f64);
            let c = (w.min(h) / 2.0).floor();
            let on = accent::index() == i;
            let (r, gr, b) = super::tokens::rgb(hex);
            cr.set_source_rgb(r, gr, b);
            cr.arc(w / 2.0, h / 2.0, if on { c - 5.0 } else { c - 2.0 }, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            if on {
                super::tokens::set(cr, super::tokens::text());
                cr.set_line_width(2.0);
                cr.arc(w / 2.0, h / 2.0, c - 1.0, 0.0, std::f64::consts::TAU);
                let _ = cr.stroke();
                super::tokens::set(cr, accent::on_accent(hex));
                cr.set_line_width(2.5);
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.set_line_join(gtk::cairo::LineJoin::Round);
                cr.move_to(w / 2.0 - 5.0, h / 2.0 + 0.5);
                cr.line_to(w / 2.0 - 1.5, h / 2.0 + 4.0);
                cr.line_to(w / 2.0 + 5.5, h / 2.0 - 4.0);
                let _ = cr.stroke();
            }
        });
        let btn = gtk::Button::new();
        btn.add_css_class("flat");
        btn.add_css_class("circular");
        btn.set_child(Some(&area));
        btn.set_tooltip_text(Some(name));
        btn.update_property(&[gtk::accessible::Property::Label(name)]);
        areas.borrow_mut().push(area);
        let (app, areas) = (app.clone(), areas.clone());
        btn.connect_clicked(move |_| {
            if accent::index() == i {
                return;
            }
            super::apply_accent(&app, accent::SWATCHES[i].0);
            {
                let mut c = app.config.borrow_mut();
                c.accent = Some(accent::SWATCHES[i].0.to_string());
                config::save_config(&c);
            }
            for a in areas.borrow().iter() {
                a.queue_draw();
            }
        });
        row.append(&btn);
    }
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.append(&label);
    col.append(&row);
    let r = adw::PreferencesRow::new();
    r.set_activatable(false);
    r.set_child(Some(&col));
    col.set_margin_start(12);
    col.set_margin_top(8);
    col.set_margin_bottom(4);
    g.add(&r);
    g
}

fn playback_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("Playback").build();
    let names: Vec<String> = StreamQuality::ALL.iter().map(|q| q.description()).collect();
    let name_refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let combo = adw::ComboRow::builder().title("Quality").model(&gtk::StringList::new(&name_refs)).build();
    combo.set_tooltip_text(Some("Lower qualities use less data."));
    combo.set_selected(StreamQuality::ALL.iter().position(|q| *q == app.config.borrow().stream_quality).unwrap_or(0) as u32);
    {
        let app = app.clone();
        combo.connect_selected_notify(move |r| {
            let Some(q) = StreamQuality::ALL.get(r.selected() as usize).copied() else { return };
            let mut c = app.config.borrow_mut();
            if c.stream_quality == q {
                return;
            }
            c.stream_quality = q;
            config::save_config(&c);
            drop(c);
            app.player.set_quality(q);
        });
    }
    g.add(&combo);

    // Loudness (ReplayGain): the server's gain values, or the file's own tags, level songs and albums.
    let modes: Vec<&str> = replaygain::Mode::ALL.iter().map(|m| m.label()).collect();
    let mode_row = adw::ComboRow::builder().title("Loudness").model(&gtk::StringList::new(&modes)).build();
    mode_row.set_tooltip_text(Some("Uses ReplayGain tags. Album keeps an album's own balance."));
    mode_row.set_selected(replaygain::Mode::ALL.iter().position(|m| *m == app.config.borrow().replay_gain.mode).unwrap_or(0) as u32);
    let preamp = adw::SpinRow::builder()
        .title("Preamp")
        .adjustment(&gtk::Adjustment::new(app.config.borrow().replay_gain.preamp_db, replaygain::PREAMP_MIN, replaygain::PREAMP_MAX, 0.5, 1.0, 0.0))
        .digits(1)
        .width_chars(8)
        .build();
    // The unit stands with the value ("+2.0 dB"); a typed number works with or without it.
    preamp.connect_output(|r| {
        r.set_text(&preamp_text(r.value()));
        true
    });
    preamp.connect_input(|r| parse_preamp(&r.text()).map(Ok));
    let clip = adw::SwitchRow::builder().title("Prevent clipping").active(app.config.borrow().replay_gain.prevent_clipping).build();
    let sync = {
        let (mode_row, preamp, clip) = (mode_row.clone(), preamp.clone(), clip.clone());
        move || {
            let on = mode_row.selected() != 0; // 0 = Off: the other two have nothing to adjust
            preamp.set_sensitive(on);
            clip.set_sensitive(on);
        }
    };
    sync();
    let apply = {
        let (app, mode_row, preamp, clip) = (app.clone(), mode_row.clone(), preamp.clone(), clip.clone());
        Rc::new(move || {
            let rg = replaygain::Settings {
                mode: replaygain::Mode::ALL.get(mode_row.selected() as usize).copied().unwrap_or_default(),
                preamp_db: preamp.value(),
                prevent_clipping: clip.is_active(),
            }
            .clamped();
            let mut c = app.config.borrow_mut();
            if c.replay_gain == rg {
                return;
            }
            c.replay_gain = rg;
            config::save_config(&c);
            drop(c);
            app.player.set_replay_gain(rg);
        })
    };
    {
        let apply = apply.clone();
        mode_row.connect_selected_notify(move |_| {
            sync();
            apply();
        });
    }
    {
        let apply = apply.clone();
        preamp.connect_value_notify(move |_| apply());
    }
    clip.connect_active_notify(move |_| apply());
    g.add(&mode_row);
    g.add(&preamp);
    g.add(&clip);

    // Buffer ahead: the next songs of the queue are fetched while playing, so a dropped connection does not stop the music.
    let counts: Vec<String> = crate::buffer::CHOICES.iter().map(|n| crate::buffer::label(*n)).collect();
    let count_refs: Vec<&str> = counts.iter().map(|s| s.as_str()).collect();
    let buffer_row = adw::ComboRow::builder().title("Buffer ahead").model(&gtk::StringList::new(&count_refs)).build();
    buffer_row.set_tooltip_text(Some("Fetches the next songs in the queue while you listen, so playback keeps going if the connection drops. Uses a little storage and is cleared automatically."));
    buffer_row.set_selected(crate::buffer::CHOICES.iter().position(|n| *n == app.config.borrow().buffer_count()).unwrap_or(0) as u32);
    let mobile_row = adw::SwitchRow::builder().title("Buffer on mobile data").active(app.config.borrow().buffer_mobile).build();
    mobile_row.set_sensitive(app.config.borrow().buffer_count() > 0);
    let apply_buffer = {
        let (app, buffer_row, mobile_row) = (app.clone(), buffer_row.clone(), mobile_row.clone());
        Rc::new(move || {
            let count = crate::buffer::CHOICES.get(buffer_row.selected() as usize).copied().unwrap_or(crate::buffer::DEFAULT_COUNT);
            mobile_row.set_sensitive(count > 0);
            let mobile = mobile_row.is_active();
            let mut c = app.config.borrow_mut();
            if c.buffer_count() == count && c.buffer_mobile == mobile {
                return;
            }
            c.buffer_ahead = Some(count);
            c.buffer_mobile = mobile;
            config::save_config(&c);
            drop(c);
            app.player.set_buffer(count, mobile);
        })
    };
    {
        let apply = apply_buffer.clone();
        buffer_row.connect_selected_notify(move |_| apply());
    }
    mobile_row.connect_active_notify(move |_| apply_buffer());
    g.add(&buffer_row);
    g.add(&mobile_row);
    g
}

fn notifications_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("Notifications").build();
    let notify = adw::SwitchRow::builder().title(crate::requests::NOTIFY_TITLE).build();
    notify.set_active(app.config.borrow().notifies_requests());
    {
        let app = app.clone();
        notify.connect_active_notify(move |r| {
            let mut c = app.config.borrow_mut();
            c.notify_requests = Some(r.is_active());
            config::save_config(&c);
        });
    }
    g.add(&notify);
    g
}

/// Only there once the Spotify history is imported, on a stats service that can leave it out.
fn stats_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("Stats").build();
    let row = adw::SwitchRow::builder().title("Include Spotify history").build();
    row.set_active(app.config.borrow().includes_spotify());
    {
        let app = app.clone();
        row.connect_active_notify(move |r| super::stats::set_spotify(&app, r.is_active()));
    }
    g.add(&row);
    let offered = |app: &Rc<App>| app.config.borrow().spotify_switch_offered(&app.client().account_key());
    g.set_visible(offered(app));
    let (app, src, g2) = (app.clone(), super::stats::source(app), g.clone());
    glib::spawn_future_local(async move {
        let res = rt::net(async move { src.coverage().await }).await;
        if app.client.borrow().is_none() {
            return;
        }
        super::stats::notice(&app, &res);
        if let Ok(c) = &res {
            super::stats::notice_coverage(&app, c);
        }
        g2.set_visible(offered(&app));
    });
    g
}

/// The open-source components and their licences; the app's own licence first (same list as Android's Licences screen).
const LICENCES: [(&str, &str); 6] = [
    ("Stereo", "MIT"),
    ("GTK and libadwaita", "LGPL 2.1 or later"),
    ("GStreamer", "LGPL 2.1 or later"),
    ("Tokio, reqwest and serde", "MIT or Apache 2.0"),
    ("oo7 (keyring)", "MIT"),
    ("mpris-server", "MIT"),
];

fn licences_page(app: &Rc<App>) {
    let g = adw::PreferencesGroup::builder().title("Open source").build();
    for (name, licence) in LICENCES {
        g.add(&info_row(name, licence));
    }
    let page = adw::PreferencesPage::new();
    page.add(&g);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&page));
    push(app, &adw::NavigationPage::builder().title("Licenses").child(&tv).build());
}

fn about_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("About").build();
    let source = adw::ActionRow::builder().title("Source").activatable(true).build();
    source.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    {
        let app = app.clone();
        source.connect_activated(move |_| gtk::UriLauncher::new(crate::update::SOURCE_URL).launch(Some(&app.window), gio::Cancellable::NONE, |_| {}));
    }
    g.add(&source);
    let lic = adw::ActionRow::builder().title("Licenses").activatable(true).build();
    lic.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    {
        let app = app.clone();
        lic.connect_activated(move |_| licences_page(&app));
    }
    g.add(&lic);
    g
}

fn preamp_text(db: f64) -> String {
    if db.abs() < 0.05 { "0.0 dB".into() } else { format!("{db:+.1} dB") }
}

fn parse_preamp(text: &str) -> Option<f64> {
    text.trim().trim_end_matches(|c: char| c.is_alphabetic()).trim().replace(',', ".").parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{parse_preamp, preamp_text};
    use crate::config;

    #[test]
    fn preamp_reads_with_its_unit_and_back() {
        assert_eq!((preamp_text(2.0).as_str(), preamp_text(-1.5).as_str(), preamp_text(0.0).as_str()), ("+2.0 dB", "-1.5 dB", "0.0 dB"));
        for v in [2.0, -1.5, 0.0] {
            assert_eq!(parse_preamp(&preamp_text(v)), Some(v));
        }
        assert_eq!(parse_preamp("3"), Some(3.0));
        assert_eq!(parse_preamp("loud"), None);
    }

    /// Preferences are presentation only: a config file written by the old Preferences page reads back unchanged.
    #[test]
    fn settings_saved_by_the_old_preferences_page_still_load() {
        let dir = std::env::temp_dir().join(format!("stereo-prefs-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(
            &path,
            r#"{"server":"https://music.example.com","user":"alex","radio_url":"http://radio.example:8410","ai_custom":true,
                "ai_base_url":"https://ai.example.com/v1","ai_model":"some-model","notify_requests":false,"accent":"Blue"}"#,
        )
        .unwrap();
        let c = config::load_config_from(&path);
        assert_eq!((c.server.as_str(), c.user.as_str()), ("https://music.example.com", "alex"));
        assert_eq!(c.radio_url.as_deref(), Some("http://radio.example:8410"));
        assert!(c.ai_custom);
        assert_eq!(c.ai_base_url.as_deref(), Some("https://ai.example.com/v1"));
        assert_eq!(c.ai_model.as_deref(), Some("some-model"));
        assert!(!c.notifies_requests());
        assert_eq!(c.accent.as_deref(), Some("Blue"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
