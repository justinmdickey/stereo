//! The Update section of Preferences and the dot on the main menu while a newer version is out (`update.rs` has the logic).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use super::App;
use crate::update::{self, State};
use crate::{config, rt};

type Watcher = Box<dyn Fn(&State) -> bool>;

thread_local! {
    static STATE: RefCell<State> = RefCell::new(if update::endpoint().is_some() { State::Idle } else { State::Disabled });
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
}

fn set(s: State) {
    STATE.with(|c| *c.borrow_mut() = s.clone());
    // Taken out while they run, so a watcher may add another one.
    let list = WATCHERS.with(|w| std::mem::take(&mut *w.borrow_mut()));
    let kept: Vec<Watcher> = list.into_iter().filter(|f| f(&s)).collect();
    WATCHERS.with(|w| {
        let added = std::mem::replace(&mut *w.borrow_mut(), kept);
        w.borrow_mut().extend(added);
    });
}

/// Calls `f` now and on every change, until it returns false (its widget is gone).
fn watch(f: impl Fn(&State) -> bool + 'static) {
    if f(&STATE.with(|c| c.borrow().clone())) {
        WATCHERS.with(|w| w.borrow_mut().push(Box::new(f)));
    }
}

fn now() -> i64 {
    glib::DateTime::now_utc().map(|t| t.to_unix()).unwrap_or(0)
}

/// The quiet check: on start and when Preferences opens. A failure is not shown.
pub fn check_if_due(app: &Rc<App>) {
    let busy = STATE.with(|c| matches!(*c.borrow(), State::Checking | State::Available(_)));
    if !busy && update::due(app.config.borrow().update_checked, now()) {
        check(app, true);
    }
}

fn check(app: &Rc<App>, quiet: bool) {
    let Some(base) = update::endpoint() else { return };
    let before = STATE.with(|c| c.borrow().clone());
    if before == State::Checking {
        return;
    }
    set(State::Checking);
    let app = app.clone();
    glib::spawn_future_local(async move {
        let result = rt::net(async move { update::check(&base, env!("CARGO_PKG_VERSION")).await }).await;
        let next = match result {
            Ok(found) => {
                let mut c = app.config.borrow_mut();
                c.update_checked = if found.is_some() { 0 } else { now() };
                config::save_config(&c);
                found.map_or(State::UpToDate, State::Available)
            }
            Err(_) if quiet => before,
            Err(m) => State::Failed(m),
        };
        set(next);
    });
}

/// A dot on a main menu button while an update is out; a screen reader and the tooltip say it in words.
pub fn mark_menu(b: &gtk::MenuButton) {
    let b = b.downgrade();
    watch(move |s| {
        let Some(b) = b.upgrade() else { return false };
        let words = if s.release().is_some() {
            b.add_css_class("has-update");
            "Main menu, update available"
        } else {
            b.remove_css_class("has-update");
            "Main menu"
        };
        b.set_tooltip_text(Some(words));
        b.update_property(&[gtk::accessible::Property::Label(words)]);
        true
    });
}

/// Tells `f` whether an update is out (the menu's Preferences item).
pub fn on_available(f: impl Fn(bool) + 'static) {
    watch(move |s| {
        f(s.release().is_some());
        true
    });
}

/// Always the last section: the installed version, then the check, or the newer version with the way to it.
pub fn group(app: &Rc<App>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title("Update").build();
    g.add(&super::prefs::info_row("Version", env!("CARGO_PKG_VERSION")));
    let row = adw::ActionRow::builder().title("Check for updates").activatable(true).build();
    g.add(&row);
    row.connect_activated({
        let app = app.clone();
        move |_| check(&app, false)
    });
    let offer = adw::ActionRow::builder().build();
    offer.add_css_class("update-offer");
    let get = gtk::Button::with_label("Get");
    get.add_css_class("suggested-action");
    get.add_css_class("pill-small");
    get.set_valign(gtk::Align::Center);
    offer.add_suffix(&get);
    g.add(&offer);
    get.connect_clicked({
        let app = app.clone();
        move |_| {
            if let Some(url) = STATE.with(|c| c.borrow().release().map(|r| r.url.clone())) {
                gtk::UriLauncher::new(&url).launch(Some(&app.window), gio::Cancellable::NONE, |_| {});
            }
        }
    });
    let (row, offer) = (row.downgrade(), offer.downgrade());
    watch(move |s| {
        let (Some(row), Some(offer)) = (row.upgrade(), offer.upgrade()) else { return false };
        let release = s.release();
        row.set_visible(release.is_none() && *s != State::Disabled);
        row.set_sensitive(*s != State::Checking);
        row.set_subtitle(&glib::markup_escape_text(s.check_line()));
        if matches!(s, State::Failed(_)) {
            row.add_css_class("failed");
        } else {
            row.remove_css_class("failed");
        }
        offer.set_visible(release.is_some());
        if let Some(r) = release {
            offer.set_title(&format!("{} available", r.version));
            offer.set_subtitle(&glib::markup_escape_text(&r.notes));
        }
        true
    });
    g
}
