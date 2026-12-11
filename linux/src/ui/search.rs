//! Search: artists, albums, songs via search3. A nav section like Home or Library: the page has the search field at the
//! top of the content, focused when the section is opened, and the results below it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use super::lists::{self, Columns};
use super::widgets::*;
use super::App;
use crate::api::SearchResult;
use crate::player::{Source, Track};
use crate::rt;

#[derive(Clone)]
pub struct SearchPage {
    pub page: adw::NavigationPage,
    /// The field at the top of the page; Ctrl+K and Ctrl+F select the page and focus it.
    pub entry: gtk::SearchEntry,
    results: adw::Bin,
    gen: Rc<Cell<u32>>,
    /// "Not in your library": asked of the radio server on its own 400 ms debounce.
    req: super::requests_page::SearchSlot,
}

fn idle_status() -> adw::StatusPage {
    empty_status("system-search-symbolic", "Search your library", "Find artists, albums and songs.")
}

impl SearchPage {
    /// The Search section: a field at the top of the content, results below. It is a root page like Home or Library.
    pub fn new(app: &Rc<App>) -> SearchPage {
        let results = adw::Bin::new();
        results.set_vexpand(true);
        results.set_child(Some(&idle_status()));
        let entry = gtk::SearchEntry::builder().placeholder_text("Search artists, albums, songs").hexpand(true).build();
        entry.set_tooltip_text(Some("Search (Ctrl+K)"));
        entry.add_css_class("page-search");
        let col = vbox(0);
        let bar = adw::Clamp::builder().maximum_size(720).tightening_threshold(560).build();
        bar.set_child(Some(&entry));
        bar.set_margin_start(16);
        bar.set_margin_end(16);
        bar.set_margin_top(12);
        bar.set_margin_bottom(4);
        col.append(&bar);
        col.append(&results);
        let page = adw::NavigationPage::new(&col, "Search");
        let this = SearchPage { page, entry: entry.clone(), results, gen: Rc::new(Cell::new(0)), req: super::requests_page::SearchSlot::new() };
        {
            let (this, app) = (this.clone(), app.clone());
            entry.connect_search_changed(move |e| this.changed(&app, e.text().trim()));
        }
        // Esc clears the query.
        entry.connect_stop_search(|e| e.set_text(""));
        this
    }

    /// The query text changed (already trimmed).
    pub fn changed(&self, app: &Rc<App>, q: &str) {
        self.gen.set(self.gen.get() + 1);
        let my = self.gen.get();
        self.req.query(app, q);
        if q.is_empty() {
            self.results.set_child(Some(&idle_status()));
            return;
        }
        let (this, app, q) = (self.clone(), app.clone(), q.to_string());
        glib::timeout_add_local_once(Duration::from_millis(280), move || {
            if this.gen.get() != my {
                return;
            }
            let client = app.client();
            let q2 = q.clone();
            glib::spawn_future_local(async move {
                let res = rt::net(async move { client.search(&q2).await }).await;
                if this.gen.get() != my {
                    return;
                }
                match res {
                    Ok(r) => this.results.set_child(Some(&render(&app, r, &q, &this.req))),
                    Err(e) => this.results.set_child(Some(&empty_status("dialog-warning-symbolic", "Search failed", &e.to_string()))),
                }
            });
        });
    }
}

fn section(title: &str) -> gtk::Label {
    let l = label(title, &["section-title"]);
    l.set_margin_start(24);
    l.set_margin_top(18);
    l.set_margin_bottom(6);
    l
}

pub fn render(app: &Rc<App>, r: SearchResult, query: &str, req: &super::requests_page::SearchSlot) -> gtk::Widget {
    // The slot lives on the page; take it out of the previous results before it goes into this one.
    let slot = &req.slot;
    if let Some(p) = slot.parent().and_then(|p| p.downcast::<gtk::Box>().ok()) {
        p.remove(slot);
    }
    req.set_empty(None);
    let nothing = r.artist.is_empty() && r.album.is_empty() && r.song.is_empty();
    let col = vbox(0);
    if nothing {
        // Library found nothing: the section below may still have something to add.
        let l = empty_status("system-search-symbolic", "No results", &format!("Nothing matched “{query}”."));
        l.set_vexpand(false);
        col.append(&l);
        req.set_empty(Some(l.clone().upcast()));
    }
    col.set_margin_bottom(24);
    if !r.artist.is_empty() {
        col.append(&section("Artists"));
        let st = lists::store();
        lists::push_items(&st, r.artist.iter().cloned());
        let g = lists::artist_grid(app, &st);
        g.set_margin_start(4);
        g.set_margin_end(4);
        col.append(&lists::nested(&g));
    }
    if !r.album.is_empty() {
        col.append(&section("Albums"));
        let st = lists::store();
        lists::push_items(&st, r.album.iter().cloned());
        let g = lists::album_grid(app, &st);
        g.set_margin_start(4);
        g.set_margin_end(4);
        col.append(&lists::nested(&g));
    }
    if !r.song.is_empty() {
        col.append(&section("Songs"));
        let tracks: Vec<Track> = r.song.iter().map(Track::from_song).collect();
        let st = lists::track_store(&tracks);
        let a = app.clone();
        let table = lists::track_table(app, &st, Columns::Songs, move |i| a.player.play_tracks(tracks.clone(), i as usize, Source::Search));
        table.set_margin_start(12);
        table.set_margin_end(12);
        col.append(&lists::nested_table(&table, &st, Columns::Songs));
    }
    col.append(slot);
    scrolled(&col).upcast()
}
