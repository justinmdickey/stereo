//! Mixes (port of Android's `MixesScreen`, `MixScreen`, `MixViews`): the generated cover, the Home tile, the Mixes
//! page (daily mixes + "From your history") and a mix's own page with Play, Save as playlist and New mix.

use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::glib;

use super::lists::{self, Columns};
use super::pages;
use super::widgets::*;
use super::{shell, App};
use crate::api::Client;
use crate::mixes::{self, Mix, MixInfo};
use crate::player::{Source, Track};
use crate::rt;

fn rgb(c: u32) -> (f64, f64, f64) {
    (((c >> 16) & 0xFF) as f64 / 255.0, ((c >> 8) & 0xFF) as f64 / 255.0, (c & 0xFF) as f64 / 255.0)
}

/// Today in local time, as days since the epoch (a mix is the same all day).
pub fn today() -> i64 {
    let (y, m, d) = glib::DateTime::now_local().map(|t| t.ymd()).unwrap_or((1970, 1, 1));
    mixes::today((y, m, d))
}

fn size_attrs(px: f64) -> gtk::pango::AttrList {
    let l = gtk::pango::AttrList::new();
    l.insert(gtk::pango::AttrSize::new_size_absolute((px * gtk::pango::SCALE as f64) as i32));
    l
}

/// The generated mix cover: dark tile, an offset circle, a small amber "STEREO" and the mix name (Android `MixCover`),
/// or, for a daily mix tile, its genre as the headline under a small gold number. Scales with its size.
#[derive(Clone)]
pub struct Cover {
    pub root: gtk::Overlay,
    area: gtk::DrawingArea,
    stereo: gtk::Label,
    name: gtk::Label,
    number: Option<gtk::Label>,
    numbered: bool,
}

impl Cover {
    pub fn new(info: &MixInfo, size: i32, numbered: bool) -> Cover {
        let area = gtk::DrawingArea::new();
        let (bg, fg) = (rgb(info.swatch.bg), rgb(info.swatch.fg));
        area.set_draw_func(move |_, cr, w, h| {
            let k = w.min(h) as f64 / 148.0;
            cr.set_source_rgb(bg.0, bg.1, bg.2);
            let _ = cr.paint();
            cr.set_source_rgb(fg.0, fg.1, fg.2);
            cr.arc(w as f64 - 28.0 * k, 28.0 * k, 48.0 * k, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        });
        let col = vbox(0);
        col.set_halign(gtk::Align::Fill);
        col.set_valign(gtk::Align::End);
        let stereo = label("STEREO", &["mix-stereo"]);
        // A numbered (daily) tile leads with its genre; "Daily Mix N" stays off the tile (tooltip and accessible label have it).
        let numbered = numbered && info.number.is_some();
        let name = label(&if numbered { mixes::genre_title(info.tag.as_deref().unwrap_or_default()) } else { info.name.clone() }, &["mix-name"]);
        let number = info.number.filter(|_| numbered).map(|n| label(&n.to_string(), &["mix-number"]));
        name.set_wrap(true);
        name.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        name.set_lines(2);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_width_chars(1);
        name.set_max_width_chars(1);
        name.set_hexpand(true);
        match &number {
            Some(n) => {
                n.set_halign(gtk::Align::Start);
                col.append(n);
            }
            None => col.append(&stereo),
        }
        col.append(&name);
        let root = gtk::Overlay::new();
        root.set_child(Some(&area));
        root.add_overlay(&col);
        root.add_css_class("mix-cover");
        root.set_overflow(gtk::Overflow::Hidden);
        root.set_halign(gtk::Align::Start);
        root.set_valign(gtk::Align::Start);
        let c = Cover { root, area, stereo, name, number, numbered };
        c.set_size(size);
        c
    }

    pub fn set_size(&self, size: i32) {
        let k = size as f64 / 148.0;
        self.root.set_size_request(size, size);
        self.area.set_content_width(size);
        self.area.set_content_height(size);
        if self.numbered {
            let kd = size as f64 / 100.0;
            self.name.set_attributes(Some(&size_attrs((14.0 * kd).clamp(12.0, 18.0))));
            if let Some(n) = &self.number {
                n.set_attributes(Some(&size_attrs((12.0 * kd).clamp(11.0, 16.0))));
            }
        } else {
            self.stereo.set_attributes(Some(&size_attrs((10.0 * k).max(7.0))));
            self.name.set_attributes(Some(&size_attrs((20.0 * k).max(11.0))));
        }
        if let Some(col) = self.name.parent() {
            let (start, end, bottom) = if self.numbered { (8.0 * size as f64 / 100.0, 3.0 * size as f64 / 100.0, 8.0 * size as f64 / 100.0) } else { (12.0 * k, 8.0 * k, 10.0 * k) };
            col.set_margin_start(start as i32);
            col.set_margin_end(end as i32);
            col.set_margin_bottom(bottom as i32);
        }
    }
}

/// A mix tile for Home: cover plus its description (two lines).
pub fn mix_tile(app: &Rc<App>, info: &MixInfo) -> gtk::Widget {
    let cover = Cover::new(info, 156, info.number.is_some());
    let c2 = cover.clone();
    let (a, id) = (app.clone(), info.id.clone());
    let tip = format!("{}\n{}", info.spoken_name(), info.description);
    let (root, btn) = super::shelf::tile(cover.root.clone().upcast(), move |s| c2.set_size(s), None, Some(&info.description), &tip, Some(Box::new(move || a.go_mix(&id))));
    btn.update_property(&[gtk::accessible::Property::Label(&format!("{}. {}", info.spoken_name(), info.description))]);
    root.upcast()
}

/// Home's "Made for you": the shared section with "All mixes" in the header, up to three Daily Mixes and three more.
pub fn made_for_you(app: &Rc<App>, infos: &[MixInfo]) -> gtk::Box {
    let a = app.clone();
    let all: Rc<dyn Fn()> = Rc::new(move || a.go_mixes());
    // Three Daily Mixes and three from your history, as before; the Mixes page shows all six dailies.
    let shown = infos.iter().filter(|i| i.number.is_some()).take(3).chain(infos.iter().filter(|i| i.number.is_none()).take(3));
    let tiles = shown.map(|i| mix_tile(app, i)).collect();
    super::shelf::section("Made for you", None, Some(("All mixes", all)), tiles, 1)
}

// ---------------------------------------------------------------- Mixes page

pub fn mixes_page(app: &Rc<App>) -> adw::NavigationPage {
    let a = app.clone();
    let store_app = app.clone();
    let view = loadable(
        app,
        move |c: Client| {
            let (day, store) = (today(), super::genre_data::store(&store_app));
            async move { mixes::catalog(&c, day, store).await }
        },
        move |infos| render_mixes(&a, infos),
    );
    nav_page("Mixes", &view)
}

fn heading(text: &str) -> gtk::Label {
    let l = label(&text.to_uppercase(), &["caption-heading", "muted"]);
    l.set_margin_bottom(10);
    l
}

fn render_mixes(app: &Rc<App>, infos: Vec<MixInfo>) -> gtk::Widget {
    let col = vbox(0);
    col.set_margin_start(24);
    col.set_margin_end(24);
    col.set_margin_top(18);
    col.set_margin_bottom(24);
    col.append(&label("Mixes", &["title-1", "page-title"]));
    let sub = label("Built from your library and what you play. New ones every morning.", &["dim"]);
    sub.set_wrap(true);
    sub.set_margin_top(6);
    sub.set_margin_bottom(22);
    col.append(&sub);
    let (daily, smart): (Vec<MixInfo>, Vec<MixInfo>) = infos.into_iter().partition(|i| i.number.is_some());
    if !daily.is_empty() {
        col.append(&heading("Daily mixes"));
        // Rows of three (up to six mixes), as on Android.
        let grid = vbox(10);
        grid.set_margin_bottom(12);
        grid.set_halign(gtk::Align::Start);
        let rows: Vec<gtk::Box> = daily.chunks(3).map(|_| hbox(10)).collect();
        for r in &rows {
            grid.append(r);
        }
        let covers: Vec<Cover> = daily
            .iter()
            .enumerate()
            .map(|(i, info)| {
                let tile = vbox(6);
                let cover = Cover::new(info, 140, true);
                tile.append(&cover.root);
                let b = gtk::Button::builder().child(&tile).build();
                b.add_css_class("card-btn");
                b.set_tooltip_text(Some(&info.spoken_name()));
                b.update_property(&[gtk::accessible::Property::Label(&info.spoken_name())]);
                let (app, id) = (app.clone(), info.id.clone());
                b.connect_clicked(move |_| app.go_mix(&id));
                rows[i / 3].append(&b);
                cover
            })
            .collect();
        // Three tiles must fit the page at 360 px: 92 px covers in the mobile view.
        shell::watch_class(move |c| {
            let size = if c.compact_bar() { 92 } else { 140 };
            for cv in &covers {
                if cv.root.parent().is_none() {
                    return false;
                }
                cv.set_size(size);
            }
            true
        });
        col.append(&grid);
    }
    if !smart.is_empty() {
        col.append(&heading("From your history"));
        let rows = row_group();
        for info in &smart {
            let row = hbox(12);
            let sw = gtk::Overlay::new();
            let cover = gtk::DrawingArea::new();
            let (bg, ic) = (rgb(info.swatch.bg), info.icon);
            cover.set_content_width(56);
            cover.set_content_height(56);
            cover.set_draw_func(move |_, cr, _, _| {
                cr.set_source_rgb(bg.0, bg.1, bg.2);
                let _ = cr.paint();
            });
            sw.set_child(Some(&cover));
            if let Some(tex) = ic.and_then(|i| super::tabbar::icon(i.path(), super::tokens::accent())) {
                let img = gtk::Image::new();
                img.set_pixel_size(24);
                img.set_paintable(Some(&tex));
                img.set_can_target(false);
                sw.add_overlay(&img);
            }
            sw.add_css_class("mix-cover");
            sw.set_overflow(gtk::Overflow::Hidden);
            sw.set_valign(gtk::Align::Center);
            row.append(&sw);
            let text = vbox(2);
            text.set_hexpand(true);
            text.set_valign(gtk::Align::Center);
            let n = ellipsized(&info.name, &["card-title"]);
            n.set_width_chars(1);
            n.set_halign(gtk::Align::Fill);
            let d = ellipsized(&info.description, &["muted", "caption"]);
            d.set_width_chars(1);
            d.set_halign(gtk::Align::Fill);
            text.append(&n);
            text.append(&d);
            row.append(&text);
            if let Some(count) = mixes::built_count(&info.id) {
                row.append(&label(&count.to_string(), &["muted", "caption"]));
            }
            row.append(&chevron());
            let b = gtk::Button::builder().child(&row).build();
            b.add_css_class("flat");
            b.add_css_class("mix-row");
            let (app, id) = (app.clone(), info.id.clone());
            b.connect_clicked(move |_| app.go_mix(&id));
            rows.append(&b);
        }
        col.append(&rows);
    }
    if daily.is_empty() && smart.is_empty() {
        col.append(&label("No mixes yet. Play some music and they will show up here.", &["dim"]));
    }
    scrolled(&col).upcast()
}

// ---------------------------------------------------------------- one mix

pub fn mix_page(app: &Rc<App>, id: &str) -> adw::NavigationPage {
    let a = app.clone();
    let id = id.to_string();
    let cell: Rc<std::cell::RefCell<Option<glib::WeakRef<adw::NavigationPage>>>> = Rc::new(std::cell::RefCell::new(None));
    let c2 = cell.clone();
    let id2 = id.clone();
    let id3 = id.clone();
    let store_app = app.clone();
    let view = loadable(
        app,
        move |c: Client| {
            let (day, id, store) = (today(), id.clone(), super::genre_data::store(&store_app));
            async move { mixes::mix(&c, day, &id, store).await }
        },
        move |mix| {
            if let Some(p) = c2.borrow().as_ref().and_then(|w| w.upgrade()) {
                p.set_title(&mix.info.name);
            }
            render_mix(&a, &id2, mix)
        },
    );
    let page = nav_page(&mixes::title_for_id(&id3), &view);
    *cell.borrow_mut() = Some(page.downgrade());
    page
}

fn tracks_of(mix: &Mix) -> Vec<Track> {
    mix.songs
        .iter()
        .map(|m| {
            let mut t = Track::from_song(&m.song);
            t.why = Some(m.why.clone());
            t
        })
        .collect()
}

/// "Daily Mix 1 · Jul 4" style name for a saved mix (same as Android).
fn playlist_name(mix: &Mix) -> String {
    let date = glib::DateTime::now_local().ok().and_then(|d| d.format("%b %-d").ok()).map(|s| s.to_string()).unwrap_or_default();
    format!("{} · {date}", mix.info.name)
}

fn save_as_playlist(app: &Rc<App>, mix: &Mix) {
    if mix.songs.is_empty() {
        return;
    }
    let name = playlist_name(mix);
    let ids: Vec<String> = mix.songs.iter().map(|m| m.song.id.clone()).collect();
    let (app, client, n2) = (app.clone(), app.client(), name.clone());
    glib::spawn_future_local(async move {
        match rt::net(async move { client.create_playlist(&n2, &ids).await }).await {
            Ok(_) => {
                shell::refresh_pinned(&app);
                app.toast(&format!("Saved as playlist “{name}”"));
            }
            Err(e) => app.toast(&format!("Couldn't save the playlist: {e}")),
        }
    });
}

fn new_mix(app: &Rc<App>, id: &str) {
    mixes::regenerate(id);
    if let Some(sh) = app.shell() {
        sh.content_nav.pop();
    }
    app.push(&mix_page(app, id));
}

fn render_mix(app: &Rc<App>, id: &str, mix: Arc<Mix>) -> gtk::Widget {
    let tracks = tracks_of(&mix);
    let cover = Cover::new(&mix.info, shell::current_class().page_cover(), false);
    shell::watch_class({
        let cover = cover.clone();
        move |c| {
            if cover.root.parent().is_none() {
                return false;
            }
            cover.set_size(c.page_cover());
            true
        }
    });

    let left = vbox(6);
    left.set_valign(gtk::Align::End);
    left.set_hexpand(true);
    left.append(&label("MIX", &["caption-heading", "muted"]));
    let name = pages::title_label(&mix.info.name);
    name.set_width_chars(1);
    name.set_max_width_chars(1);
    left.append(&name);
    let d = label(&mix.info.description, &["dim"]);
    d.set_wrap(true);
    d.set_xalign(0.0);
    d.set_width_chars(1);
    d.set_max_width_chars(1);
    left.append(&d);
    let n = mix.songs.len();
    let mut meta = vec![format!("{n} {}", if n == 1 { "song" } else { "songs" })];
    if n > 0 {
        meta.push(mixes::duration(mix.duration_sec()));
    }
    meta.push("today".into());
    left.append(&label(&meta.join(" · "), &["dim", "caption"]));

    let src = Source::Mix { id: mix.info.id.clone(), name: mix.info.name.clone() };
    let actions = hbox(8);
    actions.add_css_class("page-actions");
    actions.set_margin_top(10);
    let play = pages::pill_button("media-playback-start-symbolic", "Play", true);
    {
        let (app, t, src) = (app.clone(), tracks.clone(), src.clone());
        play.connect_clicked(move |_| {
            if !t.is_empty() {
                app.player.play_all(t.clone(), src.clone())
            }
        });
    }
    let shuffle = pages::circle_button("media-playlist-shuffle-symbolic", "Shuffle");
    {
        let (app, t, src) = (app.clone(), tracks.clone(), src.clone());
        shuffle.connect_clicked(move |_| {
            if !t.is_empty() {
                app.player.play_shuffled(t.clone(), src.clone())
            }
        });
    }
    let save = pages::circle_button("view-list-symbolic", "Save as playlist");
    {
        let (app, mix) = (app.clone(), mix.clone());
        save.connect_clicked(move |_| save_as_playlist(&app, &mix));
    }
    let more = gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text("Mix options").build();
    more.add_css_class("circular");
    {
        let (app, mix, id) = (app.clone(), mix.clone(), id.to_string());
        more.set_create_popup_func(move |mb| {
            let mut items: Vec<(String, Rc<dyn Fn()>)> = Vec::new();
            let (a, m) = (app.clone(), mix.clone());
            items.push(("Save as playlist".into(), Rc::new(move || save_as_playlist(&a, &m))));
            let (a, i) = (app.clone(), id.clone());
            items.push(("New mix".into(), Rc::new(move || new_mix(&a, &i))));
            mb.set_popover(Some(&menu_popover(items)));
        });
    }
    // Play and Shuffle stay visible; in Narrow and Phone "Save as playlist" is in the "…" menu only.
    {
        let save = save.downgrade();
        shell::watch_class(move |c| match save.upgrade() {
            Some(s) => {
                s.set_visible(!c.compact_bar());
                true
            }
            None => false,
        });
    }
    for w in [play.upcast_ref::<gtk::Widget>(), shuffle.upcast_ref(), save.upcast_ref(), more.upcast_ref()] {
        actions.append(w);
    }
    left.append(&actions);

    let right = vbox(0);
    right.set_margin_start(8);
    right.set_margin_end(8);
    if tracks.is_empty() {
        let l = label("Nothing to put in this mix yet. Play more music, then try New mix.", &["dim"]);
        l.set_wrap(true);
        l.set_margin_start(16);
        right.append(&l);
    } else {
        let st = lists::track_store(&tracks);
        let (a3, t3, src3) = (app.clone(), tracks.clone(), src.clone());
        let table = lists::track_table(app, &st, Columns::Songs, move |i| a3.player.play_tracks(t3.clone(), i as usize, src3.clone()));
        right.append(&lists::nested_table(&table, &st, Columns::Songs));
    }
    let page = vbox(0);
    page.set_margin_bottom(24);
    page.append(&pages::page_header(&cover.root, &left));
    page.append(&right);
    scrolled(&page).upcast()
}
