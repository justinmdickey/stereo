//! App menu, actions, preferences, about.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use super::{shell, App};
use crate::accent;
use crate::config;
use crate::quality::StreamQuality;
use crate::radio_api;
use crate::replaygain;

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
    m.append(Some("About Stereo"), Some("app.about"));
    m.append(Some("Quit"), Some("app.quit"));
    m
}

pub fn install_actions(app: &Rc<App>, gapp: &adw::Application) {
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
        let app = app.clone();
        add("about", Box::new(move || about(&app)));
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
                    app.toast(if on { "Added to favourites" } else { "Removed from favourites" });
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
            ("<primary>l", "Favourite the current song"),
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

fn about(app: &Rc<App>) {
    let d = adw::AboutDialog::builder()
        .application_name("Stereo")
        .application_icon(crate::APP_ID)
        .developer_name("Justin Dickey")
        .version(env!("CARGO_PKG_VERSION"))
        .comments("A native desktop client for your self-hosted Navidrome library.")
        .website("https://github.com/justinmdickey/stereo")
        .license_type(gtk::License::MitX11)
        .build();
    d.present(Some(&app.window));
}

/// Preferences. Same sections, order and wording as Android's Settings (docs/design.md, "Settings").
/// Row vocabulary: switch row = toggle, combo row = choice, entry row = text, red row = destructive action
/// (confirms first), `property` row = read-only info, no suffix and not activatable.
///
/// It is a page pushed onto the main window, not an `AdwPreferencesDialog`: a libadwaita dialog never goes narrower
/// than about 360 px and cropped on the right below that, while a page follows the window down to 300 px.
fn preferences(app: &Rc<App>) {
    if app.root_nav.visible_page().and_then(|p| p.tag()).as_deref() == Some("preferences") {
        return;
    }
    let page = adw::PreferencesPage::new();
    page.add(&appearance_group(app));
    page.add(&playback_group(app));
    page.add(&loudness_group(app));
    page.add(&radio_and_ai_group(app));
    page.add(&account_group(app));
    page.add(&about_group(app));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    let nav_page = adw::NavigationPage::builder().title("Preferences").tag("preferences").child(&toolbar).build();
    app.root_nav.push(&nav_page);
    // Dev screenshots only: STEREO_SHOTS_PREFS_SCROLL=<pixels> scrolls the page so the lower sections can be shot.
    if let Some(px) = std::env::var("STEREO_SHOTS_PREFS_SCROLL").ok().and_then(|v| v.parse::<f64>().ok()) {
        let page = page.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            fn find(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
                if let Ok(sw) = w.clone().downcast::<gtk::ScrolledWindow>() {
                    return Some(sw);
                }
                let mut c = w.first_child();
                while let Some(x) = c {
                    if let Some(f) = find(&x) {
                        return Some(f);
                    }
                    c = x.next_sibling();
                }
                None
            }
            if let Some(sw) = find(page.upcast_ref()) {
                sw.vadjustment().set_value(px);
            }
        });
    }
}

/// A read-only row: muted title above the value, no suffix, not activatable.
fn info_row(title: &str, value: &str) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(glib::markup_escape_text(title)).subtitle(glib::markup_escape_text(value)).subtitle_selectable(true).build();
    r.add_css_class("property");
    r
}

/// Eight round swatches; the picked one has a ring and a check. Applies at once and is saved.
fn appearance_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("Appearance").build();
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
                super::tokens::set(cr, super::tokens::TEXT);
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
    let g = adw::PreferencesGroup::builder().title("Playback").description("Lower qualities are converted to Opus by the server and use less data.").build();
    let names: Vec<String> = StreamQuality::ALL.iter().map(|q| q.description()).collect();
    let name_refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let combo = adw::ComboRow::builder()
        .title("Streaming quality")
        .model(&gtk::StringList::new(&name_refs))
        .build();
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
    g
}

/// Steady loudness (ReplayGain): the server's gain values, or the file's own tags, level songs and albums.
fn loudness_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder()
        .title("Steady loudness")
        .description("Uses ReplayGain tags from your library. Album keeps an album's own balance.")
        .build();
    let modes: Vec<&str> = replaygain::Mode::ALL.iter().map(|m| m.label()).collect();
    let mode_row = adw::ComboRow::builder()
        .title("Mode")
        .subtitle("Evens out quiet and loud songs")
        .model(&gtk::StringList::new(&modes))
        .build();
    mode_row.set_selected(replaygain::Mode::ALL.iter().position(|m| *m == app.config.borrow().replay_gain.mode).unwrap_or(0) as u32);
    let preamp = adw::SpinRow::builder()
        .title("Preamp")
        .subtitle("Raise or lower every song, in dB")
        .adjustment(&gtk::Adjustment::new(app.config.borrow().replay_gain.preamp_db, replaygain::PREAMP_MIN, replaygain::PREAMP_MAX, 0.5, 1.0, 0.0))
        .digits(1)
        .build();
    let clip = adw::SwitchRow::builder().title("Prevent clipping").subtitle("Never boost a song past its loudest peak").active(app.config.borrow().replay_gain.prevent_clipping).build();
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
    g
}

/// The Radio tab's station server, and which model builds AI playlists.
/// Base URL and model are plain settings; the API key goes to the keyring and is never logged.
fn radio_and_ai_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder()
        .title("Radio and AI")
        .description("Optional. A self-hosted stereo-radio server (see the project README) adds Stereo FM, Discover, requests and AI playlists. It signs in with your Navidrome account. Leave it empty to hide those features.")
        .build();
    let entry = adw::EntryRow::builder().title("Radio station server").show_apply_button(true).build();
    entry.set_text(&app.config.borrow().radio_url());
    {
        let app = app.clone();
        entry.connect_apply(move |e| {
            let t = e.text().trim().to_string();
            let mut c = app.config.borrow_mut();
            c.radio_url = if t.is_empty() || t == radio_api::DEFAULT_URL { None } else { Some(t) };
            config::save_config(&c);
            drop(c);
            e.set_text(&app.config.borrow().radio_url());
            let has = app.config.borrow().has_radio();
            if let Some(sh) = app.shell() {
                sh.set_radio_visible(has);
            }
            app.toast(if has { "Radio station URL saved" } else { "Radio server cleared" });
        });
    }
    g.add(&entry);

    let notify = adw::SwitchRow::builder().title(crate::requests::NOTIFY_TITLE).subtitle(crate::requests::NOTIFY_SUB).build();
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

    let mode = adw::ComboRow::builder()
        .title("AI playlist model")
        .subtitle("Which model builds AI playlists")
        .model(&gtk::StringList::new(&["Default", "Custom endpoint"]))
        .build();
    let custom_now = app.config.borrow().ai_custom;
    mode.set_selected(custom_now as u32);
    let base = adw::EntryRow::builder().title("Base URL").show_apply_button(true).visible(custom_now).build();
    base.set_text(app.config.borrow().ai_base_url.as_deref().unwrap_or(""));
    let model = adw::EntryRow::builder().title("Model name").show_apply_button(true).visible(custom_now).build();
    model.set_text(app.config.borrow().ai_model.as_deref().unwrap_or(""));
    let key = adw::PasswordEntryRow::builder().title("API key").show_apply_button(true).visible(custom_now).build();
    {
        let (base, model, key) = (base.clone(), model.clone(), key.clone());
        mode.connect_selected_notify({
            let app = app.clone();
            move |r| {
                let on = r.selected() == 1;
                for w in [base.upcast_ref::<gtk::Widget>(), model.upcast_ref(), key.upcast_ref()] {
                    w.set_visible(on);
                }
                let mut c = app.config.borrow_mut();
                c.ai_custom = on;
                config::save_config(&c);
            }
        });
    }
    {
        let app = app.clone();
        base.connect_apply(move |e| {
            let t = e.text().trim().to_string();
            let mut c = app.config.borrow_mut();
            c.ai_base_url = (!t.is_empty()).then_some(t);
            config::save_config(&c);
        });
    }
    {
        let app = app.clone();
        model.connect_apply(move |e| {
            let t = e.text().trim().to_string();
            let mut c = app.config.borrow_mut();
            c.ai_model = (!t.is_empty()).then_some(t);
            config::save_config(&c);
        });
    }
    {
        let app = app.clone();
        key.connect_apply(move |e| {
            let t = e.text().trim().to_string();
            let app = app.clone();
            glib::spawn_future_local(async move {
                if t.is_empty() {
                    crate::rt::net(async { config::delete_ai_key().await }).await;
                    app.toast("API key removed");
                } else {
                    match crate::rt::net(async move { config::store_ai_key(&t).await }).await {
                        Ok(()) => app.toast("API key saved to the keyring"),
                        Err(e) => app.toast(&format!("Couldn't save the key: {e}")),
                    }
                }
            });
        });
    }
    {
        let key = key.clone();
        glib::spawn_future_local(async move {
            if let Some(k) = crate::rt::net(async { config::load_ai_key().await }).await {
                key.set_text(&k);
            }
        });
    }
    g.add(&mode);
    g.add(&base);
    g.add(&model);
    g.add(&key);
    g
}

fn account_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("Account").build();
    let (server, user) = {
        let c = app.client.borrow();
        c.as_ref().map(|c| (c.server().to_string(), c.user().to_string())).unwrap_or_default()
    };
    g.add(&info_row("Server", &server));
    g.add(&info_row("Signed in as", &user));
    let out = adw::ActionRow::builder().title("Sign out").activatable(true).build();
    out.add_css_class("error");
    {
        let app = app.clone();
        out.connect_activated(move |_| {
            let confirm = adw::AlertDialog::new(Some("Sign out?"), Some("This stops playback and signs you out of this account."));
            confirm.add_responses(&[("cancel", "Cancel"), ("out", "Sign out")]);
            confirm.set_response_appearance("out", adw::ResponseAppearance::Destructive);
            confirm.set_default_response(Some("cancel"));
            confirm.set_close_response("cancel");
            let app2 = app.clone();
            confirm.connect_response(None, move |_, r| {
                if r == "out" {
                    app2.sign_out();
                }
            });
            confirm.present(Some(&app.window));
        });
    }
    g.add(&out);
    g
}

fn about_group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("About").build();
    g.add(&info_row("Version", env!("CARGO_PKG_VERSION")));
    let more = adw::ActionRow::builder().title("About Stereo").subtitle("Licence and links").activatable(true).build();
    more.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    {
        let app = app.clone();
        more.connect_activated(move |_| about(&app));
    }
    g.add(&more);
    g
}
