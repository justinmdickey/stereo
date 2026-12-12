//! Home: recently played (Jump back in), mixes (Made for you), recently added, random albums.

use std::rc::Rc;

use adw::prelude::*;

use super::mixes as mixes_ui;
use super::widgets::*;
use super::App;
use crate::api::Album;
use crate::mixes::MixInfo;

struct HomeData {
    recent: Vec<Album>,
    newest: Vec<Album>,
    random: Vec<Album>,
    mixes: Vec<MixInfo>,
}

fn greeting() -> &'static str {
    let hour = glib_hour();
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

fn glib_hour() -> i32 {
    gtk::glib::DateTime::now_local().map(|d| d.hour()).unwrap_or(12)
}

pub fn page(app: &Rc<App>) -> adw::NavigationPage {
    let a = app.clone();
    let store_app = app.clone();
    let view = loadable(
        app,
        move |c| {
            let store = super::genre_data::store(&store_app);
            async move {
            let day = mixes_ui::today();
            // Mixes are a bonus: if their lookup fails Home still shows the rest.
            let mixes = {
                let c = c.clone();
                tokio::spawn(async move { crate::mixes::catalog(&c, day, store).await.unwrap_or_default() })
            };
            let (recent, newest, random) = tokio_join(c).await;
            Ok(HomeData { recent: recent?, newest: newest?, random: random?, mixes: mixes.await.unwrap_or_default() })
            }
        },
        move |d| render(&a, d),
    );
    nav_page("Home", &view)
}

async fn tokio_join(c: crate::api::Client) -> (crate::api::Result<Vec<Album>>, crate::api::Result<Vec<Album>>, crate::api::Result<Vec<Album>>) {
    let (c1, c2, c3) = (c.clone(), c.clone(), c);
    let a = tokio::spawn(async move { c1.get_album_list("recent", 12, 0, None).await });
    let b = tokio::spawn(async move { c2.get_album_list("newest", 20, 0, None).await });
    let r = tokio::spawn(async move { c3.get_album_list("random", 20, 0, None).await });
    let join = |r: Result<crate::api::Result<Vec<Album>>, tokio::task::JoinError>| r.unwrap_or_else(|e| Err(crate::api::Error::Http(e.to_string())));
    (join(a.await), join(b.await), join(r.await))
}

fn render(app: &Rc<App>, d: HomeData) -> gtk::Widget {
    let col = vbox(0);
    let head = vbox(0);
    head.set_margin_start(24);
    head.set_margin_top(16);
    head.append(&label(greeting(), &["greeting"]));
    col.append(&head);
    // "Your week": hidden until the cached stats bundle has one counted play.
    let week = vbox(0);
    col.append(&week);
    super::stats::fill_home_slot(app, &week);
    if d.recent.is_empty() && d.newest.is_empty() && d.random.is_empty() && d.mixes.is_empty() {
        col.append(&empty_status("folder-music-symbolic", "Your library is empty", "Add music to Navidrome and it shows up here."));
    }
    if !d.recent.is_empty() {
        col.append(&album_row(app, "Jump back in", &d.recent));
    }
    if !d.mixes.is_empty() {
        col.append(&mixes_ui::made_for_you(app, &d.mixes));
    }
    if app.config.borrow().has_radio() {
        col.append(&super::discover::home_row(app));
    }
    col.append(&super::requests_page::home_row(app));
    if !d.newest.is_empty() {
        col.append(&album_row(app, "Recently added", &d.newest));
    }
    if !d.random.is_empty() {
        col.append(&album_row(app, "Random albums", &d.random));
    }
    col.set_margin_bottom(24);
    scrolled(&col).upcast()
}
