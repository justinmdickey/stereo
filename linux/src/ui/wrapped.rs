//! Wrapped: the yearly deck (11 card types) and the monthly recap (4), drawn entirely with cairo from one set of draw
//! functions that take a context and a size, so the card player (420x780 over a scrim) and the 1080x1920 share image
//! look the same. Black, the accent on the one number or word that matters per card, type up to 88 px / 800, no
//! gradients. Esc closes, the arrow keys and the side buttons move, a tap on either half moves, holding pauses, and a
//! card auto-advances after 8 s (off, with no count-up, when the desktop has animations turned off).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::cairo::{Context, Format, ImageSurface};
use gtk::{gdk, gio, glib};
use serde_json::Value;

use super::stats;
use super::stats_charts as ch;
use super::tokens as tok;
use super::widgets::*;
use super::App;
use crate::stats_api::Deck;
use crate::stats_model::*;
use crate::{rt, stats_model};

pub const CARD_W: i32 = 420;
pub const CARD_H: i32 = 780;
pub const SHARE_W: i32 = 1080;
pub const SHARE_H: i32 = 1920;
const ADVANCE: Duration = Duration::from_secs(8);
const COUNT_UP: f64 = 1.1;
/// Design width of a card; everything is laid out in these units and scaled to the surface.
const DW: f64 = 420.0;
const M: f64 = 32.0;
/// Width of the gutter on each side of the card (desktop) that holds the previous and next buttons.
const SIDE: i32 = 60;

// ---------------------------------------------------------------- reading the card JSON

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

fn strv(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn arr<'a>(v: &'a Value, k: &str) -> Vec<&'a Value> {
    v.get(k).and_then(|x| x.as_array()).map(|a| a.iter().collect()).unwrap_or_default()
}

fn name_of(v: &Value) -> String {
    let t = strv(v, "title");
    if t.is_empty() {
        strv(v, "name")
    } else {
        t
    }
}

fn month_name(key: &str) -> String {
    let m = key.get(5..7).and_then(|m| m.parse::<usize>().ok()).unwrap_or(0);
    MONTHS.get(m.wrapping_sub(1)).map(|s| s.to_string()).unwrap_or_default()
}

fn period_label(deck: &Deck) -> String {
    if deck.kind == "month" {
        format!("{} {}", month_name(&deck.period), deck.period.get(..4).unwrap_or(""))
    } else {
        deck.period.clone()
    }
}

/// The card types a deck has, in order (for tests and the progress bar).
pub fn card_types(deck: &Deck) -> Vec<String> {
    deck.cards.iter().map(|c| strv(c, "type")).collect()
}

// ---------------------------------------------------------------- drawing

type CloseFn = Box<dyn Fn()>;

/// Cover art by Navidrome id, already decoded (the player fills it in; the share image uses what the player has).
pub type ArtMap = HashMap<String, ImageSurface>;

struct Ctx<'a> {
    cr: &'a Context,
    /// Design height (the design width is `DW`).
    h: f64,
    /// 0..=1: how far the count-up has come.
    anim: f64,
    period: String,
    art: &'a ArtMap,
    /// (cover id, label) of the deck's albums, for the opening card's mosaic.
    pool: Vec<(Option<String>, String)>,
}

/// Placeholder pairs for covers without art (the one place gradients are allowed).
const PALETTE: [(&str, &str); 6] = [("#9a7a4a", "#3a2a15"), ("#6b4aa6", "#241447"), ("#4a9d82", "#134034"), ("#a64766", "#4a1a2c"), ("#4a68a8", "#1c2147"), ("#b5703f", "#4a2410")];

fn hash(s: &str) -> usize {
    s.bytes().fold(7usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize))
}

fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).take(2).collect::<String>().to_uppercase()
}

fn id_of(v: &Value, k: &str) -> Option<String> {
    match v.get(k)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The Navidrome id to ask for a cover of this item: the artist for artist rows, else the album (a song's album).
fn cover_id(v: &Value, artist: bool) -> Option<String> {
    if artist {
        id_of(v, "nd_artist_id")
    } else {
        id_of(v, "nd_album_id").or_else(|| id_of(v, "nd_song_id"))
    }
}

/// Every cover id a deck can show, in order, without repeats (what the player fetches up front).
pub fn deck_cover_ids(deck: &Deck) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |id: Option<String>| {
        if let Some(i) = id {
            if !out.contains(&i) {
                out.push(i);
            }
        }
    };
    for c in &deck.cards {
        add(c.get("artist").and_then(|a| cover_id(a, true)));
        add(c.get("top_album").and_then(|a| cover_id(a, false)));
        for (k, artist) in [("songs", false), ("albums", false), ("artists", true), ("next", true), ("top_songs", false), ("top_artists", true)] {
            for it in arr(c, k) {
                add(cover_id(it, artist));
            }
        }
    }
    out
}

/// Turns a decoded texture into a cairo surface.
pub fn surface_from_texture(tex: &gdk::Texture) -> Option<ImageSurface> {
    let (w, h) = (tex.width(), tex.height());
    if w <= 0 || h <= 0 {
        return None;
    }
    let stride = w as usize * 4;
    let mut data = vec![0u8; stride * h as usize];
    tex.download(&mut data, stride);
    ImageSurface::create_for_data(data, Format::ARgb32, w, h, stride as i32).ok()
}

/// A cover (or a circle for artists): the art centre-cropped to a square, else the gradient placeholder (with the initials
/// in a circle).
fn cover(c: &Ctx, id: Option<&str>, label: &str, x: f64, y: f64, size: f64, round: bool) {
    let cr = c.cr;
    cr.save().ok();
    if round {
        cr.new_sub_path();
        cr.arc(x + size / 2.0, y + size / 2.0, size / 2.0, 0.0, std::f64::consts::TAU);
    } else {
        ch::rounded(cr, x, y, size, size, (size * 0.06).clamp(4.0, 10.0));
    }
    cr.clip();
    match id.and_then(|i| c.art.get(i)) {
        Some(s) => {
            let (w, h) = (s.width() as f64, s.height() as f64);
            let k = size / w.min(h);
            cr.translate(x + size / 2.0, y + size / 2.0);
            cr.scale(k, k);
            if cr.set_source_surface(s, -w / 2.0, -h / 2.0).is_ok() {
                cr.source().set_filter(gtk::cairo::Filter::Good);
                let _ = cr.paint();
            }
        }
        None => {
            let (a, b) = PALETTE[hash(label) % PALETTE.len()];
            let g = gtk::cairo::LinearGradient::new(x, y, x + size, y + size);
            let (ar, ag, ab) = tok::rgb(a);
            let (br, bg, bb) = tok::rgb(b);
            g.add_color_stop_rgb(0.0, ar, ag, ab);
            g.add_color_stop_rgb(1.0, br, bg, bb);
            let _ = cr.set_source(&g);
            let _ = cr.paint();
            if round {
                let ini = initials(label);
                let fs = size * 0.31;
                ch::font(cr, fs, true);
                let w = cr.text_extents(&ini).map(|e| e.x_advance()).unwrap_or(0.0);
                cr.set_source_rgba(0.949, 0.949, 0.949, 0.75);
                cr.move_to(x + (size - w) / 2.0, y + size / 2.0 + fs * 0.35);
                let _ = cr.show_text(&ini);
            }
        }
    }
    cr.restore().ok();
}

/// Top of the content: 100 plus a share of whatever room a card of height `ht` leaves, so short cards sit in the
/// middle and tall ones start under the header.
fn t0(c: &Ctx, ht: f64) -> f64 {
    100.0 + ((c.h - 146.0 - ht).max(0.0) * 0.5)
}

fn kicker(c: &Ctx, s: &str, y: f64) {
    ch::text(c.cr, &s.to_uppercase(), M, y, 13.0, true, crate::theme::DARK.text_secondary, 0);
}

fn big(c: &Ctx, s: &str, y: f64, size: f64, hex: &str) -> f64 {
    let size = fit_size(c.cr, s, size, DW - 2.0 * M, true);
    ch::text(c.cr, s, M, y, size, true, hex, 0);
    size
}

/// Largest size at most `size` where `s` fits the width.
fn fit_size(cr: &Context, s: &str, size: f64, max_w: f64, bold: bool) -> f64 {
    let mut z = size;
    while z > 20.0 && ch::text_width(cr, s, z, bold) > max_w {
        z -= 2.0;
    }
    z
}

#[allow(clippy::too_many_arguments)]
fn lines(c: &Ctx, s: &str, x: f64, y: f64, size: f64, bold: bool, hex: &str, max_lines: usize, gap: f64) -> f64 {
    let mut y = y;
    for l in ch::wrap(c.cr, s, size, bold, DW - M - x, max_lines) {
        ch::text(c.cr, &l, x, y, size, bold, hex, 0);
        y += size * gap;
    }
    y
}

fn count(v: f64, anim: f64) -> String {
    group((v * anim.clamp(0.0, 1.0)).round())
}

/// A dark rounded panel.
fn tile(c: &Ctx, x: f64, y: f64, w: f64, h: f64) {
    tok::set(c.cr, crate::theme::DARK.raised);
    ch::rounded(c.cr, x, y, w, h, 12.0);
    let _ = c.cr.fill();
}

fn cap(c: &Ctx, s: &str, x: f64, y: f64) {
    ch::text(c.cr, &s.to_uppercase(), x, y, 12.0, true, crate::theme::DARK.text_secondary, 0);
}

/// A panel with a small caption, a bold value and optional second line.
fn stat_tile(c: &Ctx, y: f64, h: f64, label: &str, value: &str, sub: &str) {
    tile(c, M, y, DW - 2.0 * M, h);
    let (cy, vy) = if sub.is_empty() { (22.0, 46.0) } else { (26.0, 54.0) };
    cap(c, label, M + 16.0, y + cy);
    let vs = fit_size(c.cr, value, 20.0, DW - 2.0 * M - 32.0, true);
    ch::text(c.cr, &ch::fit(c.cr, value, vs, true, DW - 2.0 * M - 32.0), M + 16.0, y + vy, vs, true, crate::theme::DARK.text, 0);
    if !sub.is_empty() {
        ch::text(c.cr, &ch::fit(c.cr, sub, 14.0, false, DW - 2.0 * M - 32.0), M + 16.0, y + 74.0, 14.0, false, crate::theme::DARK.text_secondary, 0);
    }
}

/// Rows with art: big accent rank, a cover (circle for artists), name and sub line, plays on the right. Returns the end y.
fn art_rows(c: &Ctx, items: &[&Value], first: usize, mut y: f64, row_h: f64, artist: bool, sub: impl Fn(&Value) -> String) -> f64 {
    let cs = row_h - 20.0;
    for (i, it) in items.iter().enumerate() {
        let rank = first + i + 1;
        let cy = y + (row_h - cs) / 2.0;
        ch::text(c.cr, &rank.to_string(), M, y + row_h / 2.0 + 11.0, 30.0, true, tok::accent(), 0);
        let cx = M + 32.0;
        let name = name_of(it);
        cover(c, cover_id(it, artist).as_deref(), &name, cx, cy, cs, artist);
        let tx = cx + cs + 14.0;
        let plays = num(it, "plays");
        let rw = if plays > 0.0 { 58.0 } else { 0.0 };
        let tw = DW - M - tx - rw;
        let s = sub(it);
        let (ny, sy) = if s.is_empty() { (y + row_h / 2.0 + 6.0, 0.0) } else { (y + row_h / 2.0 - 2.0, y + row_h / 2.0 + 18.0) };
        ch::text(c.cr, &ch::fit(c.cr, &name, 16.0, true, tw), tx, ny, 16.0, true, crate::theme::DARK.text, 0);
        if !s.is_empty() {
            ch::text(c.cr, &ch::fit(c.cr, &s, 13.0, false, tw), tx, sy, 13.0, false, crate::theme::DARK.text_secondary, 0);
        }
        if plays > 0.0 {
            ch::text(c.cr, &group(plays), DW - M, y + row_h / 2.0 - 2.0, 16.0, true, crate::theme::DARK.text, 2);
            ch::text(c.cr, "plays", DW - M, y + row_h / 2.0 + 16.0, 12.0, false, crate::theme::DARK.muted, 2);
        }
        y += row_h;
    }
    y
}

fn card_opening(c: &Ctx, v: &Value) {
    let t = t0(c, 540.0);
    kicker(c, "Stereo Wrapped", t);
    big(c, &format!("{}", num(v, "year") as i64), t + 108.0, 112.0, tok::accent());
    big(c, "Wrapped", t + 160.0, 48.0, crate::theme::DARK.text);
    lines(c, "Your year in music, from what you played in Stereo.", M, t + 200.0, 18.0, false, crate::theme::DARK.text_secondary, 2, 1.35);
    // a mosaic of the year's albums
    let cell = (DW - 2.0 * M - 16.0) / 3.0;
    let top = t + 270.0;
    for i in 0..6usize {
        let (id, label) = c.pool.get(i).cloned().unwrap_or((None, format!("Stereo {i}")));
        let (col, row) = ((i % 3) as f64, (i / 3) as f64);
        cover(c, id.as_deref(), &label, M + col * (cell + 8.0), top + row * (cell + 8.0), cell, false);
    }
}

fn card_minutes(c: &Ctx, v: &Value) {
    let months = arr(v, "months");
    let t = t0(c, if months.is_empty() { 420.0 } else { 540.0 });
    kicker(c, "You listened for", t);
    let minutes = num(v, "minutes");
    let s = count(minutes, c.anim);
    let size = big(c, &s, t + 92.0, 88.0, tok::accent());
    ch::text(c.cr, "minutes", M, t + 92.0 + size * 0.5, 36.0, true, crate::theme::DARK.text, 0);
    let days = num(v, "days");
    let mut y = t + 188.0;
    if days >= 1.0 {
        y = lines(c, &format!("That is {} days of music.", days), M, y, 20.0, true, crate::theme::DARK.text, 2, 1.3);
    } else {
        y = lines(c, &format!("That is {} hours of music.", num(v, "hours")), M, y, 20.0, true, crate::theme::DARK.text, 2, 1.3);
    }
    y = lines(c, &format!("Across {}.", fmt_plays(num(v, "plays"))), M, y, 16.0, false, crate::theme::DARK.text_secondary, 1, 1.3);
    if !months.is_empty() {
        let vals: Vec<f64> = months.iter().map(|m| num(m, "minutes")).collect();
        let labels: Vec<Option<String>> = months.iter().map(|m| Some(month_name(&strv(m, "month")).chars().next().map(|c| c.to_string()).unwrap_or_default())).collect();
        let top = y + 36.0;
        cap(c, "Month by month", M, top);
        let ch_h = 170.0;
        c.cr.save().ok();
        c.cr.translate(M, top + 16.0);
        ch::activity(c.cr, DW - 2.0 * M, ch_h, &vals, &labels);
        c.cr.restore().ok();
        // the bar that is highlighted is the one named, so take the month from the same numbers
        if let Some(pi) = ch::peak_index(&vals) {
            let txt = format!("Biggest month: {}, {} minutes", month_name(&strv(months[pi], "month")), group(vals[pi]));
            lines(c, &txt, M, top + 16.0 + ch_h + 36.0, 16.0, true, crate::theme::DARK.text, 2, 1.3);
        }
    } else {
        // a monthly recap has no month bars: show the totals as tiles instead
        let top = y + 40.0;
        let w = (DW - 2.0 * M - 24.0) / 3.0;
        let mut stats = vec![(format!("{}", num(v, "hours")), "hours"), (group(num(v, "plays")), "plays")];
        if days >= 1.0 {
            stats.push((format!("{days}"), "days"));
        }
        for (i, (val, label)) in stats.iter().enumerate() {
            let x = M + i as f64 * (w + 12.0);
            tile(c, x, top, w, 96.0);
            let vs = fit_size(c.cr, val, 28.0, w - 20.0, true);
            ch::text(c.cr, val, x + 14.0, top + 46.0, vs, true, tok::accent(), 0);
            ch::text(c.cr, label, x + 14.0, top + 72.0, 14.0, false, crate::theme::DARK.text_secondary, 0);
        }
    }
}

fn card_top_artist(c: &Ctx, v: &Value) {
    let next = arr(v, "next");
    let t = t0(c, 400.0 + 44.0 * next.len().min(4) as f64);
    kicker(c, "Your top artist", t);
    let a = v.get("artist").cloned().unwrap_or(Value::Null);
    let name = name_of(&a);
    let d = 172.0;
    cover(c, cover_id(&a, true).as_deref(), &name, (DW - d) / 2.0, t + 24.0, d, true);
    let mut y = t + 24.0 + d + 44.0;
    let size = fit_size(c.cr, &name, 34.0, DW - 2.0 * M, true);
    ch::text(c.cr, &ch::fit(c.cr, &name, size, true, DW - 2.0 * M), DW / 2.0, y, size, true, crate::theme::DARK.text, 1);
    y += 28.0;
    let hours = num(v, "hours");
    let hs = format!("{} {}", (hours * c.anim.clamp(0.0, 1.0) * 10.0).round() / 10.0, if hours == 1.0 { "hour" } else { "hours" });
    ch::text(c.cr, &format!("{} plays \u{00b7} {}", group(num(&a, "plays")), hs), DW / 2.0, y, 16.0, false, crate::theme::DARK.text_secondary, 1);
    let (n, m) = (num(v, "number_one_months"), num(v, "months_in_year"));
    if n > 0.0 && m > 0.0 {
        y += 28.0;
        ch::text(c.cr, &format!("Number one in {} of {} months", n, m), DW / 2.0, y, 15.0, true, tok::accent(), 1);
    }
    if !next.is_empty() {
        y += 26.0;
        tok::set(c.cr, crate::theme::DARK.hairline);
        c.cr.rectangle(M, y, DW - 2.0 * M, 1.0);
        let _ = c.cr.fill();
        let rows: Vec<&Value> = next.iter().take(4).cloned().collect();
        art_rows_small(c, &rows, y + 8.0);
    }
}

/// The compact "then" rows of the top artist card: rank 2.., small circle, name, plays.
fn art_rows_small(c: &Ctx, items: &[&Value], mut y: f64) {
    for (i, it) in items.iter().enumerate() {
        let name = name_of(it);
        ch::text(c.cr, &(i + 2).to_string(), M, y + 28.0, 16.0, true, tok::accent(), 0);
        cover(c, cover_id(it, true).as_deref(), &name, M + 26.0, y + 4.0, 36.0, true);
        let plays = num(it, "plays");
        let rw = if plays > 0.0 { 84.0 } else { 0.0 };
        ch::text(c.cr, &ch::fit(c.cr, &name, 15.0, true, DW - M - (M + 74.0) - rw), M + 74.0, y + 28.0, 15.0, true, crate::theme::DARK.text, 0);
        if plays > 0.0 {
            ch::text(c.cr, &format!("{} plays", group(plays)), DW - M, y + 28.0, 13.0, false, crate::theme::DARK.text_secondary, 2);
        }
        y += 44.0;
    }
}

fn card_songs(c: &Ctx, v: &Value) {
    let items = arr(v, "songs");
    let t = t0(c, 520.0);
    ch::text(c.cr, "Your top songs", M, t + 20.0, 32.0, true, crate::theme::DARK.text, 0);
    let end = art_rows(c, &items.iter().take(5).cloned().collect::<Vec<_>>(), 0, t + 44.0, 76.0, false, |i| strv(i, "artist"));
    if let Some(b) = v.get("number_one_best_month").filter(|b| !b.is_null()) {
        lines(c, &format!("Your number one peaked in {} with {}.", month_name(&strv(b, "month")), fmt_plays(num(b, "plays"))), M, end + 28.0, 16.0, false, crate::theme::DARK.text_secondary, 3, 1.35);
    }
}

fn card_artists(c: &Ctx, v: &Value) {
    let items = arr(v, "artists");
    let t = t0(c, 470.0);
    ch::text(c.cr, "Your top artists", M, t + 20.0, 32.0, true, crate::theme::DARK.text, 0);
    art_rows(c, &items.iter().take(5).cloned().collect::<Vec<_>>(), 0, t + 44.0, 82.0, true, |_| String::new());
}

fn card_albums(c: &Ctx, v: &Value) {
    let items = arr(v, "albums");
    let t = t0(c, 530.0);
    ch::text(c.cr, "Your top albums", M, t + 20.0, 32.0, true, crate::theme::DARK.text, 0);
    let Some(first) = items.first() else { return };
    let d = 140.0;
    let name = name_of(first);
    cover(c, cover_id(first, false).as_deref(), &name, (DW - d) / 2.0, t + 44.0, d, false);
    let mut y = t + 44.0 + d + 30.0;
    let size = fit_size(c.cr, &name, 22.0, DW - 2.0 * M, true);
    ch::text(c.cr, &ch::fit(c.cr, &name, size, true, DW - 2.0 * M), DW / 2.0, y, size, true, crate::theme::DARK.text, 1);
    y += 24.0;
    let sub = format!("{} \u{00b7} {} plays", strv(first, "artist"), group(num(first, "plays")));
    ch::text(c.cr, &ch::fit(c.cr, &sub, 14.0, false, DW - 2.0 * M), DW / 2.0, y, 14.0, false, crate::theme::DARK.text_secondary, 1);
    let rest: Vec<&Value> = items.iter().skip(1).take(4).cloned().collect();
    art_rows(c, &rest, 1, y + 14.0, 62.0, false, |i| strv(i, "artist"));
}

fn card_genres(c: &Ctx, v: &Value) {
    let genres = arr(v, "genres");
    let t = t0(c, 540.0);
    kicker(c, "Your sound", t);
    let mut y = t + 66.0;
    if let Some(g) = genres.first() {
        let size = big(c, &name_of(g), y, 52.0, tok::accent());
        y += size * 0.45 + 14.0;
        y = lines(c, &format!("was your top genre, {}% of plays.", (num(g, "share") * 100.0).round()), M, y + 8.0, 17.0, false, crate::theme::DARK.text_secondary, 2, 1.3);
    }
    y += 22.0;
    let first = genres.first().map(|g| num(g, "share")).unwrap_or(0.0);
    for g in genres.iter().skip(1).take(4) {
        ch::text(c.cr, &ch::fit(c.cr, &name_of(g), 17.0, true, 240.0), M, y, 17.0, true, crate::theme::DARK.text, 0);
        ch::text(c.cr, &format!("{}%", (num(g, "share") * 100.0).round()), DW - M, y, 15.0, false, crate::theme::DARK.text_secondary, 2);
        c.cr.save().ok();
        c.cr.translate(M, y + 10.0);
        ch::bar(c.cr, DW - 2.0 * M, 8.0, bar_fraction(num(g, "share"), first), tok::data_high());
        c.cr.restore().ok();
        y += 42.0;
    }
    let decades = arr(v, "decades");
    if !decades.is_empty() {
        y += 12.0;
        cap(c, "By decade", M, y);
        let vals: Vec<f64> = decades.iter().map(|d| num(d, "share")).collect();
        let labels: Vec<Option<String>> = decades.iter().map(|d| Some(format!("'{:02}s", (num(d, "decade") as i64) % 100))).collect();
        c.cr.save().ok();
        c.cr.translate(M, y + 14.0);
        ch::activity(c.cr, DW - 2.0 * M, 90.0, &vals, &labels);
        c.cr.restore().ok();
        y += 14.0 + 90.0 + 30.0;
    }
    if let Some(ty) = v.get("top_year").and_then(|t| t.as_i64()) {
        y = lines(c, &format!("Your year sounded like {ty}."), M, y, 17.0, true, crate::theme::DARK.text, 2, 1.3);
    }
    if let Some(d) = decades.iter().max_by(|a, b| num(a, "share").partial_cmp(&num(b, "share")).unwrap()) {
        lines(c, &format!("Most of it came from the {}s.", num(d, "decade") as i64), M, y + 2.0, 15.0, false, crate::theme::DARK.text_secondary, 2, 1.3);
    }
}

fn card_clock(c: &Ctx, v: &Value) {
    let t = t0(c, 520.0);
    kicker(c, "When you listen", t);
    let read = strv(v, "read");
    let read = if read.is_empty() { "Around the clock".to_string() } else { read };
    // the last word in accent
    let (head, last) = match read.rsplit_once(' ') {
        Some((h, l)) => (format!("{h} "), l.to_string()),
        None => (String::new(), read.clone()),
    };
    let size = fit_size(c.cr, &read, 34.0, DW - 2.0 * M, true);
    let w = ch::text(c.cr, &head, M, t + 50.0, size, true, crate::theme::DARK.text, 0);
    ch::text(c.cr, &last, M + w, t + 50.0, size, true, tok::accent(), 0);
    let grid: Vec<Vec<f64>> = arr(v, "grid").iter().map(|r| r.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default()).collect();
    c.cr.save().ok();
    c.cr.translate(M, t + 84.0);
    ch::clock(c.cr, DW - 2.0 * M, 180.0, &grid);
    c.cr.restore().ok();
    let mut y = t + 84.0 + 180.0 + 26.0;
    let hour = |h: i64| match h {
        0 => "12 AM".to_string(),
        1..=11 => format!("{h} AM"),
        12 => "12 PM".to_string(),
        _ => format!("{} PM", h - 12),
    };
    if let Some(h) = v.get("busiest_hour").and_then(|x| x.as_i64()) {
        stat_tile(c, y, 58.0, "Busiest hour", &hour(h), "");
        y += 66.0;
    }
    if let Some(d) = v.get("busiest_weekday").and_then(|x| x.as_i64()) {
        if let Some(n) = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"].get(d as usize) {
            stat_tile(c, y, 58.0, "Busiest day", n, "");
            y += 66.0;
        }
    }
    if let Some(n) = v.get("latest_night").filter(|n| !n.is_null()) {
        stat_tile(c, y, 58.0, "Latest night", &latest_night(&strv(n, "time"), &strv(n, "day")), "");
    }
}

fn card_streaks(c: &Ctx, v: &Value) {
    let t = t0(c, 520.0);
    kicker(c, "Longest streak", t);
    let ls = v.get("longest_streak").cloned().unwrap_or(Value::Null);
    let days = num(&ls, "days");
    let size = big(c, &count(days, c.anim), t + 92.0, 88.0, tok::accent());
    ch::text(c.cr, if days == 1.0 { "day in a row" } else { "days in a row" }, M, t + 92.0 + size * 0.45, 26.0, true, crate::theme::DARK.text, 0);
    let mut y = t + 92.0 + size * 0.45 + 32.0;
    if !strv(&ls, "from").is_empty() {
        y = lines(c, &date_span(&strv(&ls, "from"), &strv(&ls, "to")), M, y, 16.0, false, crate::theme::DARK.text_secondary, 1, 1.3);
    }
    y += 22.0;
    let md = |s: &str| Day::parse(s).map(short_date).unwrap_or_default();
    if let Some(d) = v.get("biggest_day").filter(|d| !d.is_null()) {
        stat_tile(c, y, 88.0, "Biggest day", &fmt_minutes(num(d, "minutes")), &format!("on {}", md(&strv(d, "day"))));
        y += 100.0;
    }
    if let Some(d) = v.get("most_plays_day").filter(|d| !d.is_null()) {
        stat_tile(c, y, 88.0, "Most plays in a day", &format!("{} plays", group(num(d, "plays"))), &format!("on {}", md(&strv(d, "day"))));
        y += 100.0;
    }
    if let Some(d) = v.get("most_replayed").filter(|d| !d.is_null()) {
        stat_tile(c, y, 88.0, "Most replayed", &strv(d, "title"), &format!("by {}", strv(d, "artist")));
    }
}

fn card_discoveries(c: &Ctx, v: &Value) {
    let t = t0(c, 500.0);
    kicker(c, "Discoveries", t);
    let mut y = t + 40.0;
    if let Some(n) = v.get("new_artists").and_then(|n| n.as_f64()) {
        let size = big(c, &count(n, c.anim), t + 112.0, 88.0, tok::accent());
        ch::text(c.cr, if n == 1.0 { "new artist" } else { "new artists" }, M, t + 112.0 + size * 0.45, 26.0, true, crate::theme::DARK.text, 0);
        y = t + 112.0 + size * 0.45 + 36.0;
    }
    let person = |label: &str, name: &str, sub: &str, y: f64| {
        tile(c, M, y, DW - 2.0 * M, 104.0);
        cover(c, None, name, M + 16.0, y + 24.0, 56.0, true);
        cap(c, label, M + 88.0, y + 32.0);
        let tw = DW - M - 16.0 - (M + 88.0);
        ch::text(c.cr, &ch::fit(c.cr, name, 20.0, true, tw), M + 88.0, y + 58.0, 20.0, true, crate::theme::DARK.text, 0);
        ch::text(c.cr, &ch::fit(c.cr, sub, 14.0, false, tw), M + 88.0, y + 80.0, 14.0, false, crate::theme::DARK.text_secondary, 0);
    };
    if let Some(s) = v.get("stuck").filter(|s| !s.is_null()) {
        let sub = match Day::parse(&strv(v, "first_play")) {
            Some(d) => format!("Stuck with you since {}", long_date(d)),
            None => "Stuck with you".to_string(),
        };
        person("The one that stuck", &name_of(s), &sub, y);
        y += 116.0;
    }
    if let Some(cb) = v.get("comeback").filter(|b| !b.is_null()) {
        person("Comeback", &name_of(cb), &format!("Back with {}", fmt_plays(num(cb, "plays"))), y);
    }
}

fn card_how(c: &Ctx, v: &Value) {
    let t = t0(c, 480.0);
    kicker(c, "How you listen", t);
    let sk = v.get("skips").cloned().unwrap_or(Value::Null);
    let li = v.get("listen").cloned().unwrap_or(Value::Null);
    let mut y = t + 40.0;
    if !sk.is_null() {
        let share = num(&sk, "finished_share");
        let pct = (share * 100.0 * c.anim.clamp(0.0, 1.0)).round();
        let size = big(c, &format!("{pct}%"), t + 112.0, 88.0, tok::accent());
        ch::text(c.cr, "of songs finished", M, t + 112.0 + size * 0.42, 24.0, true, crate::theme::DARK.text, 0);
        y = t + 112.0 + size * 0.42 + 30.0;
        c.cr.save().ok();
        c.cr.translate(M, y);
        ch::bar(c.cr, DW - 2.0 * M, 10.0, share, tok::accent());
        c.cr.restore().ok();
        y = lines(c, &format!("You skipped {} of {} starts.", group(num(&sk, "skipped")), group(num(&sk, "started"))), M, y + 38.0, 16.0, false, crate::theme::DARK.text_secondary, 2, 1.3);
    }
    if !li.is_null() {
        y += 14.0;
        let mut rows = vec![("On shuffle", num(&li, "shuffle_share"))];
        if num(&li, "offline_share") > 0.0 {
            rows.push(("Played offline", num(&li, "offline_share")));
        }
        for (label, share) in rows {
            tile(c, M, y, DW - 2.0 * M, 80.0);
            cap(c, label, M + 16.0, y + 26.0);
            ch::text(c.cr, &format!("{}%", (share * 100.0).round()), M + 16.0, y + 60.0, 26.0, true, crate::theme::DARK.text, 0);
            c.cr.save().ok();
            c.cr.translate(M + 110.0, y + 46.0);
            ch::bar(c.cr, DW - 2.0 * M - 110.0 - 16.0, 8.0, share, tok::data_high());
            c.cr.restore().ok();
            y += 92.0;
        }
    }
}

fn card_summary(c: &Ctx, v: &Value) {
    let monthly = v.get("month").is_some();
    let label = if monthly { month_name(&strv(v, "month")) } else { format!("{}", num(v, "year") as i64) };
    let spare = (c.h - 704.0).max(0.0);
    let bump = spare * 0.25;
    let d = 168.0 + (spare * 0.5).min(40.0);
    let top_album = v.get("top_album").filter(|a| !a.is_null());
    let mut y = 70.0 + bump;
    if let Some(a) = top_album {
        let name = name_of(a);
        cover(c, cover_id(a, false).as_deref(), &name, (DW - d) / 2.0, y, d, false);
        y += d + 24.0;
        let line = format!("{} \u{00b7} {}", name, strv(a, "artist"));
        ch::text(c.cr, &ch::fit(c.cr, &line, 14.0, false, DW - 2.0 * M), DW / 2.0, y, 14.0, false, crate::theme::DARK.text_secondary, 1);
        y += 34.0;
    } else {
        y += 20.0;
    }
    let col_w = (DW - 2.0 * M - 16.0) / 2.0;
    for (k, title, left) in [("top_artists", "Top artists", true), ("top_songs", "Top songs", false)] {
        let x = if left { M } else { M + col_w + 16.0 };
        cap(c, title, x, y);
        let mut yy = y + 26.0;
        for (i, it) in arr(v, k).iter().take(5).enumerate() {
            ch::text(c.cr, &(i + 1).to_string(), x, yy, 14.0, true, tok::accent(), 0);
            ch::text(c.cr, &ch::fit(c.cr, &name_of(it), 14.0, true, col_w - 20.0), x + 18.0, yy, 14.0, true, crate::theme::DARK.text, 0);
            yy += 26.0;
        }
    }
    y += 26.0 + 5.0 * 26.0 + 16.0;
    let genre = v.get("top_genre").and_then(|g| g.as_str()).filter(|g| !g.is_empty());
    let minutes = group(num(v, "minutes"));
    cap(c, "Minutes listened", M, y);
    let vs = fit_size(c.cr, &minutes, 28.0, col_w, true);
    ch::text(c.cr, &minutes, M, y + 32.0, vs, true, crate::theme::DARK.text, 0);
    if let Some(g) = genre {
        cap(c, "Top genre", M + col_w + 16.0, y);
        let gs = fit_size(c.cr, g, 28.0, col_w, true);
        ch::text(c.cr, &ch::fit(c.cr, g, gs, true, col_w), M + col_w + 16.0, y + 32.0, gs, true, crate::theme::DARK.text, 0);
    }
    y += 64.0;
    tok::set(c.cr, crate::theme::DARK.hairline);
    c.cr.rectangle(M, y, DW - 2.0 * M, 1.0);
    let _ = c.cr.fill();
    ch::text(c.cr, "Stereo", M, y + 40.0, 26.0, true, crate::theme::DARK.text, 0);
    ch::text(c.cr, &label, DW - M, y + 38.0, 22.0, true, tok::accent(), 2);
}

/// Draws card `v` of a deck on `cr`, which is `w` x `h` device pixels: black ground, content in design units. `art`
/// holds the covers fetched so far; a missing one is drawn as a placeholder.
pub fn draw_card(cr: &Context, w: f64, h: f64, deck: &Deck, v: &Value, anim: f64, art: &ArtMap) {
    tok::set(cr, crate::theme::DARK.bg);
    cr.rectangle(0.0, 0.0, w, h);
    let _ = cr.fill();
    let k = w / DW;
    cr.save().ok();
    cr.scale(k, k);
    let mut pool: Vec<(Option<String>, String)> = Vec::new();
    for c in &deck.cards {
        for it in arr(c, "albums").into_iter().chain(arr(c, "songs")) {
            let id = cover_id(it, false);
            if id.is_some() && !pool.iter().any(|(p, _)| *p == id) {
                pool.push((id, name_of(it)));
            }
        }
    }
    let c = Ctx { cr, h: h / k, anim, period: period_label(deck), art, pool };
    let ty = strv(v, "type");
    match ty.as_str() {
        "opening" => card_opening(&c, v),
        "minutes" => card_minutes(&c, v),
        "top_artist" => card_top_artist(&c, v),
        "top_songs" => card_songs(&c, v),
        "top_albums" => card_albums(&c, v),
        "top_artists" => card_artists(&c, v),
        "genres_decades" => card_genres(&c, v),
        "clock" => card_clock(&c, v),
        "streaks_records" => card_streaks(&c, v),
        "discoveries" => card_discoveries(&c, v),
        "how_you_listen" => card_how(&c, v),
        "summary" => card_summary(&c, v),
        _ => {}
    }
    // header: what this deck is (the close button sits at the right)
    let head = if deck.kind == "month" { c.period.to_uppercase() } else { format!("{} WRAPPED", c.period) };
    ch::text(cr, &head, M, 50.0, 12.5, true, crate::theme::DARK.text_secondary, 0);
    if ty != "summary" {
        ch::text(cr, "STEREO", M, c.h - 26.0, 11.0, true, crate::theme::DARK.muted, 0);
    }
    cr.restore().ok();
}

/// The share image: card `v` at 1080x1920 as a texture. Nothing is uploaded.
pub fn render_texture(deck: &Deck, v: &Value, art: &ArtMap) -> Option<gdk::MemoryTexture> {
    let mut surface = ImageSurface::create(Format::ARgb32, SHARE_W, SHARE_H).ok()?;
    {
        let cr = Context::new(&surface).ok()?;
        draw_card(&cr, SHARE_W as f64, SHARE_H as f64, deck, v, 1.0, art);
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?.to_vec();
    Some(gdk::MemoryTexture::new(SHARE_W, SHARE_H, gdk::MemoryFormat::B8g8r8a8Premultiplied, &glib::Bytes::from_owned(data), stride))
}

/// The same image as PNG bytes.
pub fn render_png(deck: &Deck, v: &Value, art: &ArtMap) -> Option<Vec<u8>> {
    Some(render_texture(deck, v, art)?.save_to_png_bytes().to_vec())
}

/// Index of the summary card (the main thing to share), else the last.
pub fn summary_index(deck: &Deck) -> usize {
    deck.cards.iter().position(|c| strv(c, "type") == "summary").unwrap_or(deck.cards.len().saturating_sub(1))
}

// ---------------------------------------------------------------- the player

struct Player {
    app: Rc<App>,
    deck: Deck,
    index: Cell<usize>,
    /// Seconds into the current card.
    elapsed: Cell<f64>,
    held: Cell<bool>,
    area: gtk::DrawingArea,
    bar: gtk::DrawingArea,
    animate: bool,
    art: Rc<RefCell<ArtMap>>,
}

impl Player {
    fn go(self: &Rc<Self>, i: isize) {
        let n = self.deck.cards.len() as isize;
        let t = (self.index.get() as isize + i).clamp(0, n - 1) as usize;
        if t != self.index.get() {
            self.index.set(t);
            self.elapsed.set(0.0);
        }
        self.area.queue_draw();
        self.bar.queue_draw();
    }

    fn anim(&self) -> f64 {
        if self.animate {
            (self.elapsed.get() / COUNT_UP).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    fn current(&self) -> Value {
        self.deck.cards.get(self.index.get()).cloned().unwrap_or(Value::Null)
    }

    fn save_image(self: &Rc<Self>) {
        let Some(png) = render_png(&self.deck, &self.current(), &self.art.borrow()) else {
            self.app.toast("Couldn't draw the image");
            return;
        };
        let dlg = gtk::FileDialog::builder().title("Save image").initial_name(format!("stereo-wrapped-{}.png", self.deck.period)).build();
        let app = self.app.clone();
        dlg.save(Some(&self.app.window), gio::Cancellable::NONE, move |res| {
            if let Ok(file) = res {
                if let Some(path) = file.path() {
                    match std::fs::write(&path, &png) {
                        Ok(()) => app.toast("Image saved"),
                        Err(e) => app.toast(&format!("Couldn't save: {e}")),
                    }
                }
            }
        });
    }

    fn copy_image(self: &Rc<Self>) {
        match render_texture(&self.deck, &self.current(), &self.art.borrow()) {
            Some(tex) => {
                self.app.window.clipboard().set_texture(&tex);
                self.app.toast("Image copied");
            }
            None => self.app.toast("Couldn't draw the image"),
        }
    }
}

/// Fetches every cover the deck shows (through the normal cover cache) and redraws as they arrive.
fn load_art(player: &Rc<Player>) {
    let client = player.app.client();
    for id in deck_cover_ids(&player.deck) {
        let (p, client, id) = (player.clone(), client.clone(), id);
        glib::spawn_future_local(async move {
            if let Some(tex) = crate::art::texture(&client, &id, 480).await {
                if let Some(surface) = surface_from_texture(&tex) {
                    p.art.borrow_mut().insert(id, surface);
                    p.area.queue_draw();
                }
            }
        });
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Closes the open card player, if any (the screenshot driver moves from card to card).
pub fn close_current() {
    if let Some(f) = CURRENT.with(|c| c.borrow_mut().take()) {
        f();
    }
}

fn animations_on() -> bool {
    gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations())
}

/// Opens a deck by period ("2026" or "2026-11"): from the service, else from the cache (so a viewed deck opens offline).
pub fn open_period(app: &Rc<App>, period: &str) {
    open_period_at(app, period, 0);
}

pub fn open_period_at(app: &Rc<App>, period: &str, index: usize) {
    let (src, p, app2) = (stats::source(app), period.to_string(), app.clone());
    glib::spawn_future_local(async move {
        let p2 = p.clone();
        let own = src.own_only;
        let res = rt::net(async move { src.wrapped_deck(&p2).await }).await;
        stats::notice(&app2, &res);
        if stats::own_only(&app2) != own {
            return;
        }
        let mut cache = stats::load_cache(&app2);
        let deck = match res {
            Ok(d) => {
                if d.ready || !d.cards.is_empty() {
                    cache.decks.insert(p.clone(), d.clone());
                    cache.save(&stats_model::cache_path(own));
                }
                Some(d)
            }
            Err(_) => cache.decks.get(&p).cloned(),
        };
        match deck {
            Some(d) if !d.cards.is_empty() => present(&app2, d, index),
            Some(_) => app2.toast("No Wrapped for that period yet"),
            None => app2.toast("Wrapped needs a connection the first time"),
        }
    });
}

fn present(app: &Rc<App>, deck: Deck, index: usize) {
    let class = super::shell::current_class();
    let full = class.compact_bar();
    let (ww, wh) = (app.window.width().max(320), app.window.height().max(480));
    let (dw, dh) = if full { (ww, wh) } else { (CARD_W + 2 * SIDE, CARD_H.min(wh - 40)) };
    // desktop: a floating dialog; narrow: the story fills the whole window (an overlay, not a framed dialog)
    let dialog = (!full).then(|| {
        let d = adw::Dialog::builder().presentation_mode(adw::DialogPresentationMode::Floating).follows_content_size(false).content_width(dw).content_height(dh).build();
        d.add_css_class("wrapped-dialog");
        d
    });
    let closed = Rc::new(Cell::new(false));
    // how the full-window story removes itself (filled in below)
    let slot: Rc<RefCell<Option<CloseFn>>> = Rc::new(RefCell::new(None));
    let host: Rc<dyn Fn()> = {
        let (d, closed, slot) = (dialog.clone(), closed.clone(), slot.clone());
        Rc::new(move || {
            if closed.replace(true) {
                return;
            }
            if let Some(d) = &d {
                d.force_close();
            } else if let Some(g) = slot.borrow().as_ref() {
                g();
            }
        })
    };
    let area = gtk::DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    let bar = gtk::DrawingArea::new();
    bar.set_content_height(14);
    bar.set_valign(gtk::Align::Start);
    bar.set_can_target(false);
    let player = Rc::new(Player { app: app.clone(), deck: deck.clone(), index: Cell::new(index.min(deck.cards.len().saturating_sub(1))), elapsed: Cell::new(0.0), held: Cell::new(false), area: area.clone(), bar: bar.clone(), animate: animations_on(), art: Rc::new(RefCell::new(ArtMap::new())) });
    load_art(&player);
    {
        let p = player.clone();
        area.set_draw_func(move |_, cr, w, h| {
            draw_card(cr, w as f64, h as f64, &p.deck, &p.current(), p.anim(), &p.art.borrow());
        });
        let p = player.clone();
        bar.set_draw_func(move |_, cr, w, _| {
            let n = p.deck.cards.len().max(1);
            let gap = 4.0;
            let sw = (w as f64 - 24.0 - gap * (n as f64 - 1.0)) / n as f64;
            for i in 0..n {
                let x = 12.0 + i as f64 * (sw + gap);
                tok::set(cr, crate::theme::DARK.track);
                ch::rounded(cr, x, 8.0, sw, 3.0, 1.5);
                let _ = cr.fill();
                let fill = if i < p.index.get() { 1.0 } else if i == p.index.get() { if p.animate { (p.elapsed.get() / ADVANCE.as_secs_f64()).clamp(0.0, 1.0) } else { 1.0 } } else { 0.0 };
                if fill > 0.0 {
                    tok::set(cr, tok::accent());
                    ch::rounded(cr, x, 8.0, sw * fill, 3.0, 1.5);
                    let _ = cr.fill();
                }
            }
        });
    }
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&area));
    overlay.add_overlay(&bar);
    // side buttons
    let side = |icon: &str, tip: &str, start: bool| {
        let b = gtk::Button::from_icon_name(icon);
        b.add_css_class("circular");
        b.add_css_class("osd");
        b.set_tooltip_text(Some(tip));
        b.set_valign(gtk::Align::Center);
        b.set_halign(if start { gtk::Align::Start } else { gtk::Align::End });
        b.set_margin_start(8);
        b.set_margin_end(8);
        b
    };
    let prev = side("go-previous-symbolic", "Previous card (Left)", true);
    let next = side("go-next-symbolic", "Next card (Right)", false);
    {
        let p = player.clone();
        prev.connect_clicked(move |_| p.go(-1));
        let p = player.clone();
        next.connect_clicked(move |_| p.go(1));
    }
    // share row at the bottom
    let share = hbox(8);
    share.set_halign(gtk::Align::Center);
    share.set_margin_top(10);
    share.set_margin_bottom(12);
    let save = gtk::Button::with_label("Save image...");
    let copy = gtk::Button::with_label("Copy image");
    for b in [&save, &copy] {
        b.add_css_class("pill");
        b.add_css_class("osd");
    }
    {
        let p = player.clone();
        save.connect_clicked(move |_| p.save_image());
        let p = player.clone();
        copy.connect_clicked(move |_| p.copy_image());
    }
    share.append(&save);
    share.append(&copy);
    let close = gtk::Button::from_icon_name("window-close-symbolic");
    close.add_css_class("circular");
    close.add_css_class("osd");
    close.set_tooltip_text(Some("Close (Esc)"));
    close.set_halign(gtk::Align::End);
    close.set_valign(gtk::Align::Start);
    close.set_margin_top(22);
    close.set_margin_end(10);
    {
        let h = host.clone();
        close.connect_clicked(move |_| h());
    }
    overlay.add_overlay(&close);
    overlay.set_vexpand(true);
    let column = vbox(0);
    if full {
        // a phone-style story: the card is the whole window; tap, swipe keys and the share row move it
        column.append(&overlay);
    } else {
        // the buttons live in the gutters beside the card, never over its text
        overlay.set_hexpand(false);
        overlay.set_halign(gtk::Align::Center);
        overlay.set_size_request(CARD_W, -1);
        let row = hbox(0);
        for b in [&prev, &next] {
            b.set_halign(gtk::Align::Center);
        }
        let gutter = |b: &gtk::Button| {
            let g = vbox(0);
            g.set_size_request(SIDE, -1);
            g.set_valign(gtk::Align::Fill);
            b.set_vexpand(true);
            b.set_valign(gtk::Align::Center);
            g.append(b);
            g
        };
        row.append(&gutter(&prev));
        row.append(&overlay);
        row.append(&gutter(&next));
        row.set_vexpand(true);
        row.set_halign(gtk::Align::Center);
        column.append(&row);
    }
    column.append(&share);
    area.set_focusable(true);
    let story = column.clone();
    if let Some(d) = &dialog {
        d.set_child(Some(&column));
        d.set_focus(Some(&area));
    }

    // tap a half to move, hold to pause
    let down = Rc::new(RefCell::new(None::<Instant>));
    let click = gtk::GestureClick::new();
    {
        let (p, down1) = (player.clone(), down.clone());
        click.connect_pressed(move |_, _, _, _| {
            *down1.borrow_mut() = Some(Instant::now());
            p.held.set(true);
        });
        let (p, down2, area2) = (player.clone(), down.clone(), area.clone());
        click.connect_released(move |_, _, x, _| {
            p.held.set(false);
            let short = down2.borrow_mut().take().is_some_and(|t| t.elapsed() < Duration::from_millis(280));
            if short {
                p.go(if x < area2.width() as f64 / 2.0 { -1 } else { 1 });
            }
        });
        let p = player.clone();
        click.connect_stopped(move |_| p.held.set(false));
    }
    area.add_controller(click);
    // keys
    let keys = gtk::EventControllerKey::new();
    {
        let p = player.clone();
        keys.connect_key_pressed(move |_, key, _, _| match key {
            gdk::Key::Right | gdk::Key::Page_Down => {
                p.go(1);
                glib::Propagation::Stop
            }
            gdk::Key::Left | gdk::Key::Page_Up => {
                p.go(-1);
                glib::Propagation::Stop
            }
            gdk::Key::Escape => {
                if let Some(f) = CURRENT.with(|c| c.borrow_mut().take()) {
                    f();
                }
                glib::Propagation::Stop
            }
            gdk::Key::space => {
                p.held.set(!p.held.get());
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
    }
    if let Some(d) = &dialog {
        d.add_controller(keys);
    } else {
        story.add_controller(keys);
    }
    // the clock: count-up, progress and the 8 s auto-advance (none of it with animations off)
    {
        let weak = player.clone();
        let last = Rc::new(Cell::new(Instant::now()));
        let closed2 = closed.clone();
        glib::timeout_add_local(Duration::from_millis(33), move || {
            if closed2.get() {
                return glib::ControlFlow::Break;
            }
            let now = Instant::now();
            let dt = now.duration_since(last.replace(now)).as_secs_f64();
            if weak.animate && !weak.held.get() {
                let e = weak.elapsed.get() + dt;
                weak.elapsed.set(e);
                if e >= ADVANCE.as_secs_f64() {
                    if weak.index.get() + 1 < weak.deck.cards.len() {
                        weak.go(1);
                    } else {
                        weak.elapsed.set(ADVANCE.as_secs_f64());
                    }
                }
                weak.bar.queue_draw();
                if e < COUNT_UP + 0.1 {
                    weak.area.queue_draw();
                }
            }
            glib::ControlFlow::Continue
        });
    }
    CURRENT.with(|c| *c.borrow_mut() = Some(host.clone()));
    if let Some(d) = &dialog {
        let closed = closed.clone();
        d.connect_closed(move |_| closed.set(true));
        d.present(Some(&app.window));
    } else {
        // the story covers the window: stack it over whatever the toast overlay holds
        story.add_css_class("wrapped-dialog");
        story.set_hexpand(true);
        story.set_vexpand(true);
        let ov = match app.toasts.child().and_then(|c| c.downcast::<gtk::Overlay>().ok()).filter(|o| o.widget_name() == "wrapped-host") {
            Some(o) => o,
            None => {
                let o = gtk::Overlay::new();
                o.set_widget_name("wrapped-host");
                let old = app.toasts.child();
                app.toasts.set_child(None::<&gtk::Widget>);
                o.set_child(old.as_ref());
                app.toasts.set_child(Some(&o));
                o
            }
        };
        ov.add_overlay(&story);
        let (ov2, story2) = (ov.clone(), story.clone());
        *slot.borrow_mut() = Some(Box::new(move || ov2.remove_overlay(&story2)));
    }
    area.grab_focus();
    let _ = &player.area;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn deck() -> Deck {
        Deck {
            period: "2026".into(),
            kind: "year".into(),
            from: "2026-01-01".into(),
            to: "2026-12-31".into(),
            ready: true,
            cards: vec![
                json!({"type":"opening","year":2026}),
                json!({"type":"minutes","minutes":18420,"days":12.8,"hours":307.0,"plays":4120,"months":[{"month":"2026-10","minutes":900},{"month":"2026-11","minutes":1800}],"biggest_month":"2026-11"}),
                json!({"type":"top_artist","artist":{"name":"Ella Langley","plays":212,"ms":3000000},"hours":38.2,"number_one_months":3,"months_in_year":12,"next":[{"name":"A"},{"name":"B"}]}),
                json!({"type":"top_songs","songs":[{"title":"Bottom Of Your Boots","artist":"Ella Langley","plays":40}],"number_one_best_month":{"month":"2026-11","plays":20}}),
                json!({"type":"top_albums","albums":[{"name":"Dandelion","artist":"Ella Langley","plays":90}]}),
                json!({"type":"genres_decades","genres":[{"name":"Country","share":0.4},{"name":"Rock","share":0.2}],"decades":[{"decade":2010,"share":0.5}],"top_year":2014}),
                json!({"type":"clock","grid":vec![vec![1.0;24];7],"read":"Evenings are yours","busiest_hour":21,"latest_night":{"day":"2026-11-03","time":"2:14 AM"}}),
                json!({"type":"streaks_records","longest_streak":{"days":12,"from":"2026-11-03","to":"2026-11-14"},"biggest_day":{"day":"2026-11-08","minutes":410},"most_plays_day":null,"most_replayed":null}),
                json!({"type":"discoveries","new_artists":14,"stuck":{"name":"Zach Top"},"first_play":"2026-03-02","comeback":null}),
                json!({"type":"how_you_listen","skips":{"started":900,"finished":700,"skipped":200,"finished_share":0.78},"listen":{"shuffle_share":0.3,"offline_share":0.0}}),
                json!({"type":"summary","year":2026,"minutes":18420,"top_album":{"name":"Dandelion","artist":"Ella Langley"},"top_artists":[{"name":"Ella Langley"}],"top_songs":[{"title":"Bottom Of Your Boots","artist":"Ella Langley"}],"top_genre":"Country"}),
            ],
        }
    }

    #[test]
    fn every_card_type_renders_a_1080x1920_png() {
        let d = deck();
        assert_eq!(card_types(&d).len(), 11);
        for (i, c) in d.cards.iter().enumerate() {
            let png = render_png(&d, c, &ArtMap::new()).unwrap_or_else(|| panic!("card {i} did not render"));
            assert_eq!(&png[1..4], b"PNG");
            // the IHDR chunk holds the size
            let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
            let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
            assert_eq!((w, h), (1080, 1920));
        }
        assert_eq!(summary_index(&d), 10);
    }

    #[test]
    fn a_card_draws_something_and_the_count_up_changes_it() {
        let d = deck();
        let render = |anim: f64| {
            let mut s = ImageSurface::create(Format::ARgb32, 420, 780).unwrap();
            {
                let cr = Context::new(&s).unwrap();
                draw_card(&cr, 420.0, 780.0, &d, &d.cards[1], anim, &ArtMap::new());
            }
            s.flush();
            let v = s.data().unwrap().to_vec();
            v
        };
        let (a, b) = (render(0.2), render(1.0));
        assert_ne!(a, b, "the number counts up");
        assert_eq!(render(1.0), b, "deterministic once settled");
    }

    #[test]
    fn month_names_and_period_labels() {
        assert_eq!(month_name("2026-11"), "November");
        let mut d = deck();
        d.kind = "month".into();
        d.period = "2026-11".into();
        assert_eq!(period_label(&d), "November 2026");
    }
}
