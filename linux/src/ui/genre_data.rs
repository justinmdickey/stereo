//! The cleaned genres (`genre_clean`) as the UI uses them: the cache first, a background refresh when the Library opens
//! (at most every `REFRESH_SECS`), and a nudge to the views that show genres when the version changes.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

use super::App;
use crate::genre_clean::{self as gc, Refresh, Store};
use crate::radio_api::RadioApi;
use crate::rt;

/// Radio server + account: a cached store is only read back for the same ones.
fn cache_key(app: &App) -> String {
    let c = app.client();
    format!("{}|{}|{}", app.config.borrow().radio_url(), c.server(), c.user())
}

/// The cleaned genres, or `None` (no cache and no good answer yet): callers then use raw tags and the built-in table.
pub fn store(app: &Rc<App>) -> Option<Arc<Store>> {
    if app.genre_store.borrow().is_none() {
        let key = cache_key(app);
        if let Some(s) = gc::load(&gc::cache_path(), &key) {
            *app.genre_store.borrow_mut() = Some(Arc::new(s));
        }
    }
    app.genre_store.borrow().clone()
}

/// Rebuild `widget`'s content with `cb` whenever the cleaned genres change; dropped with the widget.
pub fn subscribe(app: &Rc<App>, widget: &impl IsA<gtk::Widget>, cb: impl Fn() + 'static) {
    app.genre_subs.borrow_mut().push((widget.upcast_ref::<gtk::Widget>().downgrade(), Rc::new(cb)));
}

fn notify(app: &Rc<App>) {
    app.genre_subs.borrow_mut().retain(|(w, _)| w.upgrade().is_some());
    let cbs: Vec<Rc<dyn Fn()>> = app.genre_subs.borrow().iter().map(|(_, c)| c.clone()).collect();
    for c in cbs {
        c();
    }
}

/// Ask the server whether the genres changed (nothing if it did less than `REFRESH_SECS` ago). The answer replaces the
/// store, is cached on disk, and the subscribed views rebuild. A server that is down or not ready leaves everything as is.
pub fn kick(app: &Rc<App>) {
    if app.client.borrow().is_none() {
        return;
    }
    if app.genre_checked.get().map(|t| t.elapsed() < Duration::from_secs(gc::REFRESH_SECS)).unwrap_or(false) {
        return;
    }
    app.genre_checked.set(Some(Instant::now()));
    let old = store(app);
    let key = cache_key(app);
    let api = RadioApi::new(&app.config.borrow().radio_url(), app.client());
    let app = app.clone();
    glib::spawn_future_local(async move {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let key2 = key.clone();
        let res = rt::net(async move {
            let r = gc::refresh(&api, old.as_deref(), &key2, now).await;
            if let Ok(Refresh::Updated(s)) = &r {
                gc::save(&gc::cache_path(), s);
            }
            r
        })
        .await;
        match res {
            Ok(Refresh::Updated(s)) => {
                *app.genre_store.borrow_mut() = Some(Arc::new(s));
                notify(&app);
            }
            Ok(_) => {}
            Err(_) => {}
        }
    });
}
