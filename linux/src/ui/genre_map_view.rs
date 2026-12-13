//! Library > Genres > Map: the genre graph (`genre_map.rs`) drawn on a `GtkDrawingArea` with cairo. Pan by dragging,
//! zoom with the wheel or a pinch. Zoomed out it shows one bubble per genre family; zooming into an area splits the
//! families there into their genres (semantic zoom: the layout is computed once, the views only decide what is visible
//! and ease it in), and clicking a family bubble flies into it. On the desktop (Compact and wider) hovering a genre lights its neighbours and shows
//! its card, a plain click opens the genre (as the tiles do) and Ctrl/Shift-click pins the highlight. With the pointer
//! merely near a group (~120 px) the names of the genres around it fade in and the nearest genre's community is lit.
//! In the mobile widths a tap highlights, a second tap or the card's Open button opens, and a tap on empty space near
//! a cluster labels it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, glib};

use super::layout::Class;
use super::stats_charts::{fit, font};
use super::tokens::{self as tok, set};
use super::widgets::*;
use super::App;
use crate::api::Genre;
use crate::genre_map::{self as gm, GenreIn, Graph};
use crate::rt;

/// An animated move of the view to a zoom and a graph-space centre.
struct Fly {
    t0: i64,
    z0: f64,
    z1: f64,
    c0: (f64, f64),
    c1: (f64, f64),
}

const FLY_SECS: f64 = 0.55;

/// What the pointer is over.
#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Node(usize),
    Fam(usize),
}

struct St {
    graph: Option<Rc<Graph>>,
    zoom: f64,
    /// Detail level (`gm::lod_level`), with hysteresis.
    level: usize,
    /// Eased 0..1 per family: how far it has split into its genres.
    fam_open: Vec<f64>,
    /// Eased 0..1 per genre: its visibility.
    node_a: Vec<f64>,
    fly: Option<Fly>,
    last_frame: Option<i64>,
    ticking: bool,
    hover_fam: Option<usize>,
    /// STEREO_SHOTS_GENRE_ZOOM / _CENTER: screenshots start zoomed in on a family or genre.
    shot_view: Option<(f64, Option<String>)>,
    pan: (f64, f64),
    pinned: Option<usize>,
    hover: Option<usize>,
    size: (f64, f64),
    drag_from: (f64, f64),
    drag_pan: (f64, f64),
    pinch_zoom: f64,
    ptr: (f64, f64),
    /// The pointer is over the map (desktop proximity labels).
    ptr_in: bool,
    /// Touch widths: where the last tap on empty space near a cluster landed.
    probe: Option<(f64, f64)>,
    /// STEREO_SHOTS_GENRE_NEAR=<name>: screenshots park the pointer just beside that genre.
    shot_near: Option<String>,
    fake_ptr: Option<(f64, f64)>,
}

impl St {
    fn base(&self) -> f64 {
        self.size.0.min(self.size.1) / 2.0 * 0.86
    }
    fn to_screen(&self, x: f64, y: f64) -> (f64, f64) {
        let s = self.base() * self.zoom;
        (self.size.0 / 2.0 + self.pan.0 + x * s, self.size.1 / 2.0 + self.pan.1 + y * s)
    }
    fn scale(&self) -> f64 {
        self.zoom.powf(0.4).clamp(0.7, 1.9) * (self.base() / 300.0).clamp(0.55, 1.0)
    }
    fn radius(&self, size: f64) -> f64 {
        (5.0 + 14.0 * size) * self.scale()
    }
    fn fam_radius(&self, size: f64) -> f64 {
        (11.0 + 28.0 * size) * self.scale()
    }
    /// Where genre `i` is drawn now: between its family's centroid and its own spot by how far the family has opened.
    fn node_pos(&self, i: usize) -> (f64, f64) {
        let g = self.graph.as_ref().unwrap();
        let (x, y) = gm::drawn_pos(g, i, self.fam_open.get(g.nodes[i].fam).copied().unwrap_or(1.0));
        self.to_screen(x, y)
    }
    fn view_rect(&self) -> gm::View {
        let s = self.base() * self.zoom;
        let (hx, hy) = (self.size.0 / 2.0, self.size.1 / 2.0);
        gm::View { x0: (-hx - self.pan.0) / s, y0: (-hy - self.pan.1) / s, x1: (hx - self.pan.0) / s, y1: (hy - self.pan.1) / s }
    }
    fn centre(&self) -> (f64, f64) {
        let s = self.base() * self.zoom;
        (-self.pan.0 / s, -self.pan.1 / s)
    }
    fn set_view(&mut self, zoom: f64, c: (f64, f64)) {
        self.zoom = zoom.clamp(0.5, 10.0);
        let s = self.base() * self.zoom;
        self.pan = (-c.0 * s, -c.1 * s);
    }
    fn fly_to(&mut self, zoom: f64, c: (f64, f64)) {
        self.fly = Some(Fly { t0: 0, z0: self.zoom, z1: zoom, c0: self.centre(), c1: c });
        self.probe = None;
    }
    /// A new graph: back to the fit view, everything collapsed to bubbles.
    fn reset_anim(&mut self) {
        let g = self.graph.clone();
        self.level = 0;
        self.fam_open = vec![0.0; g.as_ref().map(|g| g.fams.len()).unwrap_or(0)];
        self.node_a = vec![0.0; g.as_ref().map(|g| g.nodes.len()).unwrap_or(0)];
        self.fly = None;
    }
    /// Jump the displayed detail to its targets (screenshots).
    fn snap(&mut self) {
        let Some(g) = self.graph.clone() else { return };
        self.level = gm::lod_level(self.zoom, 0);
        let t = gm::lod_targets(&g, self.level, self.zoom, &self.view_rect());
        self.fam_open = t.open.iter().map(|&o| if o { 1.0 } else { 0.0 }).collect();
        self.node_a = t.show.iter().map(|&o| if o { 1.0 } else { 0.0 }).collect();
    }
    /// One animation frame (`now` in microseconds): advance a fly, then ease the detail towards its targets. True while
    /// anything is still moving.
    fn step(&mut self, now: i64) -> bool {
        let Some(g) = self.graph.clone() else { return false };
        let dt = self.last_frame.map(|p| ((now - p) as f64 / 1e6).clamp(0.0, 0.1)).unwrap_or(1.0 / 60.0);
        self.last_frame = Some(now);
        let mut busy = false;
        if let Some(f) = self.fly.as_mut() {
            if f.t0 == 0 {
                f.t0 = now;
            }
            let t = ((now - f.t0) as f64 / 1e6 / FLY_SECS).clamp(0.0, 1.0);
            let e = t * t * (3.0 - 2.0 * t);
            let (z, c) = (f.z0 * (f.z1 / f.z0).powf(e), (f.c0.0 + (f.c1.0 - f.c0.0) * e, f.c0.1 + (f.c1.1 - f.c0.1) * e));
            if t >= 1.0 {
                self.fly = None;
            } else {
                busy = true;
            }
            self.set_view(z, c);
        }
        self.level = gm::lod_level(self.zoom, self.level);
        let t = gm::lod_targets(&g, self.level, self.zoom, &self.view_rect());
        for (cur, &want) in self.fam_open.iter_mut().zip(&t.open) {
            let tgt = if want { 1.0 } else { 0.0 };
            *cur = gm::ease(*cur, tgt, dt);
            busy |= *cur != tgt;
        }
        for (cur, &want) in self.node_a.iter_mut().zip(&t.show) {
            let tgt = if want { 1.0 } else { 0.0 };
            *cur = gm::ease(*cur, tgt, dt);
            busy |= *cur != tgt;
        }
        // a selection whose genre has faded out is dropped
        for slot in [&mut self.pinned, &mut self.hover] {
            if slot.map(|i| !t.show[i] && self.node_a[i] < 0.02).unwrap_or(false) {
                *slot = None;
            }
        }
        busy
    }
    fn focus(&self) -> Option<usize> {
        self.pinned.or(self.hover)
    }
    /// The genre or family bubble under (px, py): visible genres win over a bubble.
    fn hit(&self, px: f64, py: f64) -> Option<Hit> {
        let g = self.graph.as_ref()?;
        let mut best: Option<(usize, f64)> = None;
        for (i, n) in g.nodes.iter().enumerate() {
            if self.node_a.get(i).copied().unwrap_or(0.0) < 0.5 {
                continue;
            }
            let (x, y) = self.node_pos(i);
            let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
            if d <= self.radius(n.size).max(11.0) && best.map(|b| d < b.1).unwrap_or(true) {
                best = Some((i, d));
            }
        }
        if let Some(b) = best {
            return Some(Hit::Node(b.0));
        }
        let mut bf: Option<(usize, f64)> = None;
        for (k, f) in g.fams.iter().enumerate() {
            if 1.0 - self.fam_open.get(k).copied().unwrap_or(0.0) < 0.5 {
                continue;
            }
            let (x, y) = self.to_screen(f.x, f.y);
            let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
            if d <= self.fam_radius(f.size).max(14.0) && bf.map(|b| d < b.1).unwrap_or(true) {
                bf = Some((k, d));
            }
        }
        bf.map(|b| Hit::Fam(b.0))
    }
    /// Where proximity labels centre: the pointer on the desktop, the last tap in the touch widths.
    fn prox_point(&self) -> Option<(f64, f64)> {
        if touch_mode() {
            self.probe
        } else {
            self.fake_ptr.or(if self.ptr_in { Some(self.ptr) } else { None })
        }
    }
    /// Proximity per node (0..1, faded by distance) and the nearest node with any.
    fn proximity(&self, (px, py): (f64, f64)) -> (Vec<f64>, Option<(usize, f64)>) {
        let Some(g) = self.graph.as_ref() else { return (Vec::new(), None) };
        let reach = gm::reach(self.zoom);
        let mut out = vec![0.0; g.nodes.len()];
        let mut nearest: Option<(usize, f64)> = None;
        for (i, n) in g.nodes.iter().enumerate() {
            let a = self.node_a.get(i).copied().unwrap_or(0.0);
            if a < 0.05 {
                continue;
            }
            let (x, y) = self.node_pos(i);
            let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt() - self.radius(n.size);
            out[i] = gm::prox_alpha(d, reach) * a;
            if out[i] > 0.0 && a > 0.5 && nearest.map(|b| d < b.1).unwrap_or(true) {
                nearest = Some((i, d));
            }
        }
        (out, nearest)
    }
    fn zoom_at(&mut self, factor: f64, px: f64, py: f64) {
        let z = (self.zoom * factor).clamp(0.5, 10.0);
        let k = z / self.zoom;
        let (cx, cy) = (self.size.0 / 2.0, self.size.1 / 2.0);
        // keep the graph point under (px, py) where it is
        self.pan = (px - cx - (px - cx - self.pan.0) * k, py - cy - (py - cy - self.pan.1) * k);
        self.zoom = z;
        self.probe = None;
    }
}

fn touch_mode() -> bool {
    super::shell::current_class() < Class::Compact
}

fn hex_alpha(cr: &gtk::cairo::Context, hex: &str, a: f64) {
    let (r, g, b) = tok::rgb(hex);
    cr.set_source_rgba(r, g, b, a);
}

fn draw(st: &St, cr: &gtk::cairo::Context) {
    let Some(g) = st.graph.as_ref() else { return };
    let na = |i: usize| st.node_a.get(i).copied().unwrap_or(0.0);
    let fa = |k: usize| 1.0 - st.fam_open.get(k).copied().unwrap_or(0.0);
    let focus = st.focus();
    let near = |i: usize| focus.map(|f| f == i || g.adj[f].contains(&i)).unwrap_or(true);
    // proximity: only without an exact focus, which keeps its own look
    let (prox, nearest) = match (focus, st.prox_point()) {
        (None, Some(p)) => st.proximity(p),
        _ => (vec![0.0; g.nodes.len()], None),
    };
    let (group, gk) = match nearest {
        Some((i, _)) => (g.group(i), prox[i]),
        None => (Vec::new(), 0.0),
    };
    let in_group = |i: usize| group.get(i).copied().unwrap_or(false);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.set_line_join(gtk::cairo::LineJoin::Round); // label halos on a sharp "M" would spike
    // family links: the aggregated edges, there while both bubbles are
    let wmax = g.fam_edges.iter().map(|e| e.w).fold(1e-9, f64::max);
    for e in &g.fam_edges {
        let a = fa(e.a) * fa(e.b);
        if a < 0.02 {
            continue;
        }
        let (ax, ay) = st.to_screen(g.fams[e.a].x, g.fams[e.a].y);
        let (bx, by) = st.to_screen(g.fams[e.b].x, g.fams[e.b].y);
        let r = e.w / wmax;
        hex_alpha(cr, tok::text_secondary(), (0.16 + 0.34 * r) * a);
        cr.set_line_width(1.0 + 4.0 * r);
        cr.move_to(ax, ay);
        cr.line_to(bx, by);
        let _ = cr.stroke();
    }
    for e in &g.edges {
        let vis = na(e.a).min(na(e.b));
        if vis < 0.02 {
            continue;
        }
        let (ax, ay) = st.node_pos(e.a);
        let (bx, by) = st.node_pos(e.b);
        let lit = focus.map(|f| f == e.a || f == e.b).unwrap_or(false);
        // weak fallback links are fainter and thinner
        let fade: f64 = if e.weak { 0.45 } else { 1.0 };
        if lit {
            hex_alpha(cr, tok::accent(), 0.9 * vis);
            cr.set_line_width(1.5 + 2.5 * e.w);
        } else if gk > 0.0 && in_group(e.a) && in_group(e.b) {
            hex_alpha(cr, tok::accent(), (0.18 + 0.45 * gk) * fade.max(0.6) * vis);
            cr.set_line_width(1.0 + 2.0 * e.w);
        } else {
            let base = if focus.is_some() { 0.10 } else { (0.18 + 0.35 * e.w) * (1.0 - 0.4 * gk) };
            hex_alpha(cr, tok::text_secondary(), base * fade * vis);
            cr.set_line_width((0.8 + 2.0 * e.w) * if e.weak { 0.7 } else { 1.0 });
        }
        cr.move_to(ax, ay);
        cr.line_to(bx, by);
        let _ = cr.stroke();
    }
    // family bubbles, then genres (biggest last so small genres never hide a big one's label)
    for (k, f) in g.fams.iter().enumerate() {
        let a = fa(k);
        if a < 0.02 {
            continue;
        }
        let (x, y) = st.to_screen(f.x, f.y);
        let r = st.fam_radius(f.size);
        let hot = st.hover_fam == Some(k);
        hex_alpha(cr, gm::FAMILY_COLORS[f.color], (if hot { 1.0 } else { 0.95 }) * a);
        cr.arc(x, y, r, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
        hex_alpha(cr, tok::bg(), 0.35 * a);
        cr.set_line_width(2.0);
        cr.arc(x, y, r, 0.0, std::f64::consts::TAU);
        let _ = cr.stroke();
    }
    for (i, n) in g.nodes.iter().enumerate().rev() {
        let vis = na(i);
        if vis < 0.02 {
            continue;
        }
        let (x, y) = st.node_pos(i);
        let r = st.radius(n.size);
        let alpha = if focus.is_some() {
            if near(i) { 1.0 } else { 0.22 }
        } else if gk > 0.0 && !in_group(i) {
            1.0 - 0.4 * gk
        } else {
            1.0
        };
        hex_alpha(cr, gm::FAMILY_COLORS[g.fams[n.fam].color], alpha * vis);
        cr.arc(x, y, r, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
        if focus == Some(i) {
            set(cr, tok::text());
            cr.set_line_width(2.0);
            cr.arc(x, y, r + 2.5, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
        }
    }
    // labels: family names always (while a bubble shows); genres: the focus and its neighbours, else the big ones (more
    // as you zoom) and the ones near the pointer, fading by distance. Priority = family, forced, song count;
    // `place_labels` skips what would pile up.
    let thr = gm::label_threshold(st.zoom);
    // (genre or family, alpha, forced); a family is `nodes.len() + k`
    let nn = g.nodes.len();
    let mut cands: Vec<(usize, f64, bool)> = Vec::new();
    for k in 0..g.fams.len() {
        if fa(k) > 0.03 {
            cands.push((nn + k, fa(k), true));
        }
    }
    for (i, n) in g.nodes.iter().enumerate() {
        let vis = na(i);
        if vis < 0.03 {
            continue;
        }
        if focus.is_some() {
            if near(i) {
                cands.push((i, vis, true));
            }
        } else {
            let a = if n.size > thr { 1.0 } else { prox[i] };
            if a * vis > 0.03 {
                cands.push((i, a * vis, false));
            }
        }
    }
    let songs = |c: usize| if c >= nn { g.fams[c - nn].songs } else { g.nodes[c].songs };
    cands.sort_by(|a, b| b.2.cmp(&a.2).then((b.0 >= nn).cmp(&(a.0 >= nn))).then(songs(b.0).cmp(&songs(a.0))).then(a.0.cmp(&b.0)));
    let mut texts: Vec<String> = Vec::new();
    let mut reqs: Vec<gm::LabelReq> = Vec::new();
    for &(c, _, force) in &cands {
        let is_fam = c >= nn;
        let (name, x, y, r) = if is_fam {
            let f = &g.fams[c - nn];
            let (x, y) = st.to_screen(f.x, f.y);
            (f.name.as_str(), x, y, st.fam_radius(f.size))
        } else {
            let (x, y) = st.node_pos(c);
            (g.nodes[c].name.as_str(), x, y, st.radius(g.nodes[c].size))
        };
        let bold = is_fam || focus == Some(c);
        let txt = fit(cr, name, 13.0, bold, 130.0);
        font(cr, 13.0, bold);
        let w = cr.text_extents(&txt).map(|e| e.x_advance()).unwrap_or(0.0);
        reqs.push(gm::LabelReq { x, y, r, w, h: 16.0, force });
        texts.push(txt);
    }
    let spots = gm::place_labels(&reqs);
    for (k, &(c, alpha, _)) in cands.iter().enumerate().rev() {
        let Some((lx, ly)) = spots[k] else { continue };
        let is_fam = c >= nn;
        let bold = is_fam || focus == Some(c);
        font(cr, 13.0, bold);
        // a dark halo keeps the label readable over edges
        cr.move_to(lx, ly + 12.5);
        cr.text_path(&texts[k]);
        hex_alpha(cr, tok::bg(), 0.85 * alpha);
        cr.set_line_width(3.5);
        let _ = cr.stroke_preserve();
        let (r, gg, b) = tok::rgb(if bold || nearest.map(|m| m.0) == Some(c) { tok::text() } else { tok::text_secondary() });
        cr.set_source_rgba(r, gg, b, alpha);
        let _ = cr.fill();
    }
}

/// The map page for `genres` (all of the library's genres, any order).
pub fn view(app: &Rc<App>, genres: &[Genre], clean: Option<Arc<crate::genre_clean::Store>>) -> gtk::Widget {
    let genres: Arc<Vec<GenreIn>> = Arc::new(genres.iter().map(|g| GenreIn { name: g.value.clone(), songs: g.song_count, albums: g.album_count }).collect());
    let st = Rc::new(RefCell::new(St {
        graph: None,
        zoom: 1.0,
        level: 0,
        fam_open: Vec::new(),
        node_a: Vec::new(),
        fly: None,
        last_frame: None,
        ticking: false,
        hover_fam: None,
        shot_view: std::env::var("STEREO_SHOTS_GENRE_ZOOM").ok().and_then(|z| z.parse::<f64>().ok()).map(|z| (z, std::env::var("STEREO_SHOTS_GENRE_CENTER").ok())),
        pan: (0.0, 0.0),
        pinned: None,
        hover: None,
        size: (600.0, 400.0),
        drag_from: (0.0, 0.0),
        drag_pan: (0.0, 0.0),
        pinch_zoom: 1.0,
        ptr: (0.0, 0.0),
        ptr_in: false,
        probe: None,
        shot_near: std::env::var("STEREO_SHOTS_GENRE_NEAR").ok(),
        fake_ptr: None,
    }));
    let overlay = gtk::Overlay::new();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    let area = gtk::DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_focusable(true);
    area.set_content_width(300);
    area.set_content_height(300);
    overlay.set_child(Some(&area));
    {
        let st = st.clone();
        area.set_draw_func(move |_, cr, w, h| {
            let mut s = st.borrow_mut();
            s.size = (w as f64, h as f64);
            if let (Some((zoom, centre)), Some(g)) = (s.shot_view.clone(), s.graph.clone()) {
                s.shot_view = None;
                let c = centre.and_then(|want| {
                    g.fams.iter().find(|f| f.name == want).map(|f| (f.x, f.y)).or_else(|| g.nodes.iter().find(|n| n.name == want).map(|n| (n.x, n.y)))
                });
                s.set_view(zoom, c.unwrap_or((0.0, 0.0)));
                s.snap();
            }
            if let (Some(want), Some(g)) = (s.shot_near.clone(), s.graph.clone()) {
                s.shot_near = None;
                if let Some(i) = g.nodes.iter().position(|n| n.name == want) {
                    let (x, y) = s.node_pos(i);
                    s.fake_ptr = Some((x + 24.0, y + 24.0));
                }
            }
            draw(&s, cr);
        });
    }

    let status = label("Building the map…", &["dim"]);
    status.set_halign(gtk::Align::Center);
    status.set_valign(gtk::Align::Center);
    status.set_can_target(false);
    overlay.add_overlay(&status);

    // top-left: the hint
    let top = hbox(8);
    // fills the row up to the reset button, so a narrow window ellipsizes the hint instead of widening the page
    top.set_halign(gtk::Align::Fill);
    top.set_valign(gtk::Align::Start);
    top.set_margin_start(12);
    top.set_margin_end(56);
    top.set_margin_top(4);
    let hint = label("Zoom in to see more", &["dim", "caption"]);
    hint.set_valign(gtk::Align::Center);
    hint.set_ellipsize(gtk::pango::EllipsizeMode::End);
    hint.set_width_chars(1);
    hint.set_xalign(0.0);
    hint.set_hexpand(true);
    top.append(&hint);
    overlay.add_overlay(&top);
    let reset = gtk::Button::from_icon_name("zoom-fit-best-symbolic");
    reset.set_tooltip_text(Some("Reset view"));
    reset.add_css_class("flat");
    reset.set_halign(gtk::Align::End);
    reset.set_valign(gtk::Align::Start);
    reset.set_margin_end(12);
    reset.set_margin_top(4);
    overlay.add_overlay(&reset);

    // bottom: the focused genre's card
    let card = hbox(14);
    card.add_css_class("genre-map-card");
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::End);
    card.set_margin_bottom(14);
    card.set_visible(false);
    let col = vbox(2);
    let card_name = ellipsized("", &["heading"]);
    card_name.set_width_chars(1);
    card_name.set_max_width_chars(28);
    let card_sub = ellipsized("", &["dim", "caption"]);
    card_sub.set_width_chars(1);
    card_sub.set_max_width_chars(36);
    col.append(&card_name);
    col.append(&card_sub);
    card.append(&col);
    let open = gtk::Button::with_label("Open");
    open.add_css_class("suggested-action");
    open.add_css_class("pill");
    open.set_valign(gtk::Align::Center);
    card.append(&open);
    overlay.add_overlay(&card);

    let sync_card: Rc<dyn Fn()> = {
        let (st, card, name, sub, area, open) = (st.clone(), card.clone(), card_name.clone(), card_sub.clone(), area.clone(), open.clone());
        Rc::new(move || {
            let s = st.borrow();
            match (s.graph.as_ref(), s.focus(), s.hover_fam) {
                (Some(g), Some(i), _) => {
                    let n = &g.nodes[i];
                    name.set_text(&n.name);
                    sub.set_text(&format!("{} albums · {} songs · {} related", n.albums, n.songs, g.adj[i].len()));
                    open.set_label("Open");
                    card.set_visible(true);
                }
                (Some(g), None, Some(k)) => {
                    let f = &g.fams[k];
                    name.set_text(&f.name);
                    sub.set_text(&format!("{} genres · {} songs", f.members.len(), f.songs));
                    open.set_label("Zoom in");
                    card.set_visible(true);
                }
                _ => card.set_visible(false),
            }
            area.queue_draw();
        })
    };
    let open_genre: Rc<dyn Fn(usize)> = {
        let (st, app) = (st.clone(), app.clone());
        Rc::new(move |i: usize| {
            let name = st.borrow().graph.as_ref().map(|g| g.nodes[i].name.clone());
            if let Some(n) = name {
                app.go_genre(&n);
            }
        })
    };
    // wake the animation: it runs frames until the detail has eased to where the view says and then stops itself
    let kick: Rc<dyn Fn()> = {
        let (st, area) = (st.clone(), area.clone());
        Rc::new(move || {
            if st.borrow().ticking {
                return;
            }
            st.borrow_mut().ticking = true;
            let st = st.clone();
            area.add_tick_callback(move |w, clock| {
                let busy = st.borrow_mut().step(clock.frame_time());
                w.queue_draw();
                if busy {
                    glib::ControlFlow::Continue
                } else {
                    let mut s = st.borrow_mut();
                    s.ticking = false;
                    s.last_frame = None;
                    glib::ControlFlow::Break
                }
            });
        })
    };
    // fly into family `k`
    let enter_family: Rc<dyn Fn(usize)> = {
        let (st, kick) = (st.clone(), kick.clone());
        Rc::new(move |k: usize| {
            {
                let mut s = st.borrow_mut();
                let Some(g) = s.graph.clone() else { return };
                s.hover_fam = None;
                s.fly_to(gm::family_focus(&g, k), (g.fams[k].x, g.fams[k].y));
            }
            kick();
        })
    };
    {
        let (st, f, enter, sync) = (st.clone(), open_genre.clone(), enter_family.clone(), sync_card.clone());
        open.connect_clicked(move |_| {
            let (i, k) = {
                let s = st.borrow();
                (s.focus(), s.hover_fam)
            };
            if let Some(i) = i {
                f(i);
            } else if let Some(k) = k {
                enter(k);
                sync();
            }
        });
    }
    {
        let (st, sync, kick) = (st.clone(), sync_card.clone(), kick.clone());
        reset.connect_clicked(move |_| {
            {
                let mut s = st.borrow_mut();
                s.pinned = None;
                s.fly_to(1.0, (0.0, 0.0));
            }
            kick();
            sync();
        });
    }

    // pan, and tap: a drag that barely moved is a tap
    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    {
        let st = st.clone();
        drag.connect_drag_begin(move |_, x, y| {
            let mut s = st.borrow_mut();
            s.drag_from = (x, y);
            s.drag_pan = s.pan;
            s.fly = None;
        });
    }
    {
        let (st, area, kick) = (st.clone(), area.clone(), kick.clone());
        drag.connect_drag_update(move |_, dx, dy| {
            let mut s = st.borrow_mut();
            s.pan = (s.drag_pan.0 + dx, s.drag_pan.1 + dy);
            s.probe = None;
            drop(s);
            area.queue_draw();
            kick(); // panning brings other families into view
        });
    }
    {
        let (st, sync, open_genre, enter, area) = (st.clone(), sync_card.clone(), open_genre.clone(), enter_family.clone(), area.clone());
        drag.connect_drag_end(move |g, dx, dy| {
            if dx.abs() > 5.0 || dy.abs() > 5.0 {
                return;
            }
            area.grab_focus();
            let mods = g.current_event_state();
            let (from, hit) = {
                let s = st.borrow();
                (s.drag_from, s.hit(s.drag_from.0, s.drag_from.1))
            };
            if hit.is_some() {
                st.borrow_mut().probe = None;
            }
            match hit {
                None => {
                    let mut s = st.borrow_mut();
                    s.pinned = None;
                    // touch widths: a tap on empty space near a cluster labels that cluster
                    s.probe = if touch_mode() && s.proximity(from).1.is_some() { Some(from) } else { None };
                }
                Some(Hit::Fam(k)) => enter(k),
                Some(Hit::Node(i)) if touch_mode() || mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK) => {
                    let already = st.borrow().pinned == Some(i);
                    if already && touch_mode() {
                        open_genre(i);
                    } else {
                        st.borrow_mut().pinned = if already { None } else { Some(i) };
                    }
                }
                Some(Hit::Node(i)) => open_genre(i),
            }
            sync();
        });
    }
    area.add_controller(drag);

    // hover (desktop only)
    let motion = gtk::EventControllerMotion::new();
    {
        let (st, sync, area) = (st.clone(), sync_card.clone(), area.clone());
        motion.connect_motion(move |_, x, y| {
            if touch_mode() {
                return;
            }
            let mut s = st.borrow_mut();
            s.ptr = (x, y);
            s.ptr_in = true;
            s.fake_ptr = None;
            let (h, hf) = match s.hit(x, y) {
                Some(Hit::Node(i)) => (Some(i), None),
                Some(Hit::Fam(k)) => (None, Some(k)),
                None => (None, None),
            };
            if h != s.hover || hf != s.hover_fam {
                s.hover = h;
                s.hover_fam = hf;
                drop(s);
                sync();
            } else {
                drop(s);
                area.queue_draw();
            }
        });
    }
    {
        let (st, sync) = (st.clone(), sync_card.clone());
        motion.connect_leave(move |_| {
            let mut s = st.borrow_mut();
            s.hover = None;
            s.hover_fam = None;
            s.ptr_in = false;
            drop(s);
            sync();
        });
    }
    area.add_controller(motion);

    // wheel zoom around the pointer
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    {
        let (st, area, kick) = (st.clone(), area.clone(), kick.clone());
        scroll.connect_scroll(move |_, _, dy| {
            let mut s = st.borrow_mut();
            let (px, py) = s.ptr;
            s.fly = None;
            s.zoom_at((-dy * 0.12).exp(), px, py);
            drop(s);
            area.queue_draw();
            kick();
            glib::Propagation::Stop
        });
    }
    area.add_controller(scroll);
    let ptr_track = gtk::EventControllerMotion::new();
    {
        let st = st.clone();
        ptr_track.connect_motion(move |_, x, y| st.borrow_mut().ptr = (x, y));
    }
    area.add_controller(ptr_track);

    // pinch
    let pinch = gtk::GestureZoom::new();
    {
        let st = st.clone();
        pinch.connect_begin(move |_, _| {
            let mut s = st.borrow_mut();
            s.pinch_zoom = s.zoom;
            s.fly = None;
        });
    }
    {
        let (st, area, kick) = (st.clone(), area.clone(), kick.clone());
        pinch.connect_scale_changed(move |g, scale| {
            let mut s = st.borrow_mut();
            let (cx, cy) = g.bounding_box_center().unwrap_or((s.size.0 / 2.0, s.size.1 / 2.0));
            let want = s.pinch_zoom * scale;
            let f = want / s.zoom;
            s.zoom_at(f, cx, cy);
            drop(s);
            area.queue_draw();
            kick();
        });
    }
    area.add_controller(pinch);

    // graph: built off the UI thread once; the album genre lists are cached for the session
    {
        let (app, st, status, sync, genres, kick, clean) = (app.clone(), st.clone(), status.clone(), sync_card.clone(), genres.clone(), kick.clone(), clean);
        glib::spawn_future_local(async move {
            // The server's cleaned genres and graph when it has them (no album fetch needed); otherwise the raw tags and the
            // built-in table, as before.
            let graph = match clean.filter(|c| c.graph_ready()) {
                Some(c) => {
                    let (g, e) = c.map_input();
                    Rc::new(rt::net(async move { gm::build_clean(&g, &e) }).await)
                }
                None => {
                    let cached = app.album_index.borrow().clone();
                    let albums: Arc<Vec<crate::api::Album>> = match cached {
                        Some(a) => a,
                        None => {
                            let client = app.client();
                            match rt::net(async move { client.get_all_albums().await }).await {
                                Ok(a) => {
                                    let a = Arc::new(a);
                                    *app.album_index.borrow_mut() = Some(a.clone());
                                    a
                                }
                                Err(e) => {
                                    status.set_text(&format!("Couldn't build the map: {e}"));
                                    return;
                                }
                            }
                        }
                    };
                    Rc::new(
                        rt::net(async move {
                            let ins: Vec<gm::AlbumIn> = albums.iter().map(|a| a.genre_in()).collect();
                            gm::build(&genres, &ins, &std::collections::HashMap::new())
                        })
                        .await,
                    )
                }
            };
            {
                let mut s = st.borrow_mut();
                s.graph = Some(graph);
                s.pinned = None;
                s.hover = None;
                s.hover_fam = None;
                s.probe = None;
                s.zoom = 1.0;
                s.pan = (0.0, 0.0);
                s.reset_anim();
                // STEREO_SHOTS_GENRE_FOCUS=<name>: screenshots pin a genre
                if let (Ok(want), Some(g)) = (std::env::var("STEREO_SHOTS_GENRE_FOCUS"), s.graph.clone()) {
                    s.pinned = g.nodes.iter().position(|n| n.name == want);
                }
                // the bubbles are there at once (they are the level-0 view)
                s.fam_open = vec![0.0; s.graph.as_ref().map(|g| g.fams.len()).unwrap_or(0)];
            }
            status.set_visible(false);
            sync();
            kick();
        });
    }
    overlay.upcast()
}
