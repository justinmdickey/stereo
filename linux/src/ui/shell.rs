//! Main window layout (docs/design.md, "Desktop responsive layout").
//!
//! ```text
//! AdwApplicationWindow            width-request 360, height-request 480, five AdwBreakpoints
//! └─ root (vertical GtkBox)
//!    ├─ split: AdwOverlaySplitView               sidebar = the full nav (docked, or the drawer)
//!    │  └─ content: GtkOverlay                   overlay child = nav scrim
//!    │     └─ panel_split: AdwOverlaySplitView   sidebar-position end, sidebar = the now-playing panel
//!    │        └─ content: GtkOverlay             overlay child = panel scrim
//!    │           └─ horizontal GtkBox: rail (64 px) + AdwToolbarView (header, tab row, content_nav)
//!    └─ bar: GtkStack with the "full" and "compact" player bars
//! ```
//!
//! Under 720 px (Narrow, Phone) the now-playing panel is not in `panel_split`: it moves into `screen`, a GtkRevealer
//! (slide up) in a GtkOverlay above the whole window, split and bar alike. `panel_split.show-sidebar` stays the one
//! open/closed bit in every class; there it has no sidebar widget and `reflect` drives the revealer from it.
//!
//! The layout class is a pure function of the window width (`layout.rs`). The five breakpoints carry no setters; each
//! one calls `apply_layout`, the only place layout state is set. The panel and drawer are transient overlays outside
//! Wide, closed on every class change.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::layout::{self, Class};
use super::widgets::{self, hbox, vbox};
use super::{bottombar, home, library, panel, playlists, radio, search, tabbar, App};
use crate::config;
use crate::rt;

#[derive(Clone)]
pub struct Shell {
    /// The nav: docked full in Wide and Medium, the drawer elsewhere.
    pub split: adw::OverlaySplitView,
    /// The now-playing panel: docked in Wide, an overlay or the whole window elsewhere.
    pub panel_split: adw::OverlaySplitView,
    pub panel: panel::Panel,
    /// The panel with its drag handle, parked in `panel_split` (Wide, Medium, Compact) or in `screen` (Narrow, Phone).
    panel_wrap: gtk::Overlay,
    /// The full-window Now Playing: slides up over the window and the mini bar.
    screen: gtk::Revealer,
    pub bar: Rc<bottombar::Bar>,
    pub content_nav: adw::NavigationView,
    pub list: gtk::ListBox,
    pub keys: Vec<&'static str>,
    pub search_entry: gtk::SearchEntry,
    /// Library tab switcher (Artists / Albums / Songs / Genres): in the header, or in its own row in Narrow and Phone.
    pub tabs: adw::ToggleGroup,
    pub forward: Rc<RefCell<Vec<adw::NavigationPage>>>,
    pub pinned: gtk::ListBox,
    pub footer: gtk::Label,
    rail: gtk::Box,
    rail_btns: Rc<Vec<gtk::Button>>,
    rail_pins: gtk::Box,
    nav_scrim: gtk::Box,
    panel_scrim: gtk::Box,
    nav_handle: gtk::Box,
    panel_handle: gtk::Box,
    nav_btn: gtk::Button,
    /// Main menu in the mobile header (Android's Home has its gear there); the drawer carried it before.
    menu_btn: gtk::MenuButton,
    /// Mobile view: the bar-chart icon beside the main menu on Home (opens Stats).
    stats_btn: gtk::Button,
    /// Header slot the Stats page parks its range chips in (720 px and up).
    pub stats_slot: gtk::Box,
    back: gtk::Button,
    fwd: gtk::Button,
    /// The mobile view's bottom navigation (Narrow, Phone).
    pub(super) tabbar: Rc<tabbar::TabBar>,
    pub refresh: Rc<dyn Fn()>,
}

/// key, title, icon, shortcut hint. The same order as Android's tabs.
pub const SECTIONS: [(&str, &str, &str, &str); 5] = [
    ("home", "Home", "go-home-symbolic", "Ctrl 1"),
    ("library", "Library", "folder-music-symbolic", "Ctrl 2"),
    ("search", "Search", "system-search-symbolic", "Ctrl 3"),
    ("playlists", "Playlists", "view-list-symbolic", "Ctrl 4"),
    ("radio", "Radio", "network-wireless-symbolic", "Ctrl 5"),
];

/// Pinned playlists shown when the user has not chosen any yet.
const DEFAULT_PINS: usize = 5;

/// Home shows fresh recently-played rows when it is opened again after this long.
const HOME_REFRESH_AFTER: std::time::Duration = std::time::Duration::from_secs(5 * 60);

// ---------------------------------------------------------------- the class, and who follows it

thread_local! {
    static CLASS: Cell<Class> = const { Cell::new(Class::Wide) };
    static WATCHERS: RefCell<Vec<Box<dyn Fn(Class) -> bool>>> = const { RefCell::new(Vec::new()) };
    static BREAKPOINTS_ADDED: Cell<bool> = const { Cell::new(false) };
}

impl Shell {
    /// The Radio section needs the optional radio server: hidden in the sidebar, rail and tab bar without one.
    pub fn set_radio_visible(&self, visible: bool) {
        let Some(i) = self.keys.iter().position(|k| *k == "radio") else { return };
        if let Some(r) = self.list.row_at_index(i as i32) {
            r.set_visible(visible);
        }
        if let Some(b) = self.rail_btns.get(i) {
            b.set_visible(visible);
        }
        self.tabbar.set_tab_visible(i, visible);
    }

    /// Allocated width of the rail (0 when it is hidden); for the screenshot driver.
    pub fn rail_width(&self) -> i32 {
        if self.rail.is_visible() { self.rail.width() } else { 0 }
    }
}

pub fn current_class() -> Class {
    CLASS.with(|c| c.get())
}

/// Run `f` now and again whenever the window changes size class, until it returns false (its widget is gone).
/// Pages use this for the things the stylesheet cannot do: cover sizes, margins, which actions are visible.
pub fn watch_class(f: impl Fn(Class) -> bool + 'static) {
    if f(current_class()) {
        WATCHERS.with(|w| w.borrow_mut().push(Box::new(f)));
    }
}

/// Side margins of a page header or body: 24 px, 12 px in Narrow and Phone, so narrow windows keep their width.
pub fn page_margin(w: &impl IsA<gtk::Widget>) {
    let w = w.upcast_ref::<gtk::Widget>().downgrade();
    watch_class(move |c| match w.upgrade() {
        Some(w) => {
            let m = if c <= Class::Narrow { 12 } else { 24 };
            w.set_margin_start(m);
            w.set_margin_end(m);
            true
        }
        None => false,
    });
}

/// An album or playlist page cover: its side follows the size class (240 / 240 / 200 / 160 / 128).
pub fn page_cover(pic: &gtk::Picture) {
    let w = pic.downgrade();
    watch_class(move |c| match w.upgrade() {
        Some(p) => {
            crate::art::set_cover_size(&p, c.page_cover());
            true
        }
        None => false,
    });
}

fn window_width(app: &Rc<App>) -> i32 {
    let w = app.window.width();
    if w > 0 {
        w
    } else {
        app.window.default_width().max(layout::WINDOW_MIN.0)
    }
}

/// Wrap a split view's sidebar with a thin drag handle on its inner edge (`right_panel`: the sidebar sits on the end side,
/// so the handle is on its left edge). Dragging sets the width in the config (clamped through `layout.rs`) and re-runs the
/// layout, which applies it clamped to the window; the saved value is never overwritten by that clamp. The pointer is
/// tracked in window coordinates because the handle moves while it is dragged. Returns the wrapper and the handle (the
/// handle is hidden whenever its split is not docked).
fn resizable(app: &Rc<App>, sidebar: &impl IsA<gtk::Widget>, right_panel: bool) -> (gtk::Overlay, gtk::Box) {
    let (min, max) = if right_panel { (layout::PANEL_MIN, layout::PANEL_MAX) } else { (layout::NAV_MIN, layout::NAV_MAX) };
    let (min, max) = (min as f64, max as f64);
    let handle = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    handle.set_size_request(7, -1);
    handle.set_halign(if right_panel { gtk::Align::Start } else { gtk::Align::End });
    handle.set_vexpand(true);
    handle.set_cursor_from_name(Some("col-resize"));
    handle.add_css_class("resize-handle");
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(sidebar));
    overlay.add_overlay(&handle);
    let start: Rc<Cell<(f64, f64)>> = Rc::new(Cell::new((0.0, 0.0)));
    let drag = gtk::GestureDrag::new();
    drag.set_button(gtk::gdk::BUTTON_PRIMARY);
    let window_x = {
        let handle = handle.clone();
        let app = app.clone();
        move |g: &gtk::GestureDrag, extra: f64| -> f64 {
            let (sx, _) = g.start_point().unwrap_or((0.0, 0.0));
            handle
                .compute_point(&app.window, &gtk::graphene::Point::new((sx + extra) as f32, 0.0))
                .map(|p| p.x() as f64)
                .unwrap_or(0.0)
        }
    };
    {
        let (start, app, window_x) = (start.clone(), app.clone(), window_x.clone());
        drag.connect_drag_begin(move |g, _, _| {
            let w0 = app.shell().map(|sh| if right_panel { sh.panel_split.min_sidebar_width() } else { sh.split.min_sidebar_width() }).unwrap_or(min);
            start.set((window_x(g, 0.0), w0));
        });
    }
    {
        let (start, app, window_x) = (start.clone(), app.clone(), window_x.clone());
        drag.connect_drag_update(move |g, ox, _| {
            let (x0, w0) = start.get();
            let dx = window_x(g, ox) - x0;
            let w = (if right_panel { w0 - dx } else { w0 + dx }).clamp(min, max).round();
            {
                let mut cfg = app.config.borrow_mut();
                if right_panel {
                    cfg.panel_width = Some(w);
                } else {
                    cfg.nav_width = Some(w);
                }
            }
            relayout(&app);
        });
    }
    {
        let app = app.clone();
        drag.connect_drag_end(move |_, _, _| config::save_config(&app.config.borrow()));
    }
    handle.add_controller(drag);
    (overlay, handle)
}

/// Draws an absolute SVG path made of M, H, V and A commands (all the wordmark needs) onto the cairo context.
fn svg_path(cr: &gtk::cairo::Context, d: &str) {
    let mut toks: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() {
            if !cur.is_empty() {
                toks.push(std::mem::take(&mut cur));
            }
            toks.push(ch.to_string());
        } else if ch == ' ' || ch == ',' {
            if !cur.is_empty() {
                toks.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    let (mut x, mut y) = (0.0f64, 0.0f64);
    let mut i = 0;
    let num = |i: usize| toks.get(i).and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
    while i < toks.len() {
        match toks[i].as_str() {
            "M" => {
                (x, y) = (num(i + 1), num(i + 2));
                cr.move_to(x, y);
                i += 3;
            }
            "H" => {
                x = num(i + 1);
                cr.line_to(x, y);
                i += 2;
            }
            "V" => {
                y = num(i + 1);
                cr.line_to(x, y);
                i += 2;
            }
            "A" => {
                let (rx, ry, rot, large, sweep, ex, ey) = (num(i + 1), num(i + 2), num(i + 3), num(i + 4) != 0.0, num(i + 5) != 0.0, num(i + 6), num(i + 7));
                svg_arc(cr, x, y, rx, ry, rot, large, sweep, ex, ey);
                (x, y) = (ex, ey);
                i += 8;
            }
            _ => i += 1,
        }
    }
}

/// SVG endpoint arc -> cairo arc (SVG 1.1 implementation notes, F.6.5), via a unit-circle transform so ellipses work.
#[allow(clippy::too_many_arguments)]
fn svg_arc(cr: &gtk::cairo::Context, x1: f64, y1: f64, mut rx: f64, mut ry: f64, rot_deg: f64, large: bool, sweep: bool, x2: f64, y2: f64) {
    if rx == 0.0 || ry == 0.0 || (x1 == x2 && y1 == y2) {
        cr.line_to(x2, y2);
        return;
    }
    let phi = rot_deg.to_radians();
    let (cp, sp) = (phi.cos(), phi.sin());
    let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
    let (x1p, y1p) = (cp * dx + sp * dy, -sp * dx + cp * dy);
    rx = rx.abs();
    ry = ry.abs();
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        rx *= lam.sqrt();
        ry *= lam.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut co = (num / den).max(0.0).sqrt();
    if large == sweep {
        co = -co;
    }
    let (cxp, cyp) = (co * rx * y1p / ry, -co * ry * x1p / rx);
    let (cx, cy) = (cp * cxp - sp * cyp + (x1 + x2) / 2.0, sp * cxp + cp * cyp + (y1 + y2) / 2.0);
    let ang = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let th1 = ang(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dth = ang((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    if !sweep && dth > 0.0 {
        dth -= std::f64::consts::TAU;
    } else if sweep && dth < 0.0 {
        dth += std::f64::consts::TAU;
    }
    let _ = cr.save();
    cr.translate(cx, cy);
    cr.rotate(phi);
    cr.scale(rx, ry);
    if sweep {
        cr.arc(0.0, 0.0, 1.0, th1, th1 + dth);
    } else {
        cr.arc_negative(0.0, 0.0, 1.0, th1, th1 + dth);
    }
    let _ = cr.restore();
}

/// The "stereo" wordmark (two e's as ear cups under one arch), drawn as vector paths with cairo at the exact device
/// scale, so it is crisp at any scale factor (a texture would be a raster). Same artwork as `assets/wordmark.svg`.
fn wordmark() -> gtk::DrawingArea {
    // (x offset, mirrored, SVG path, accent)
    const SHAPES: [(f64, bool, &str, bool); 6] = [
        (0.0, false, "M20.40 6.58A10 10 0 1 0 11 20A10 10 0 1 1 1.60 26.58", false),
        (35.0, false, "M8 -16V30A10 10 0 0 0 18 40H21M0 0H19", false),
        (69.0, false, "M0 20H40A20 20 0 1 0 34.14 34.14", true),
        (122.0, false, "M0 0V40M0 17A17 17 0 0 1 17 0H19", false),
        (194.0, true, "M0 20H40A20 20 0 1 0 34.14 34.14", true),
        (0.0, false, "M69 20A62.5 42 0 0 1 194 20", true),
    ];
    // Glyph bounds in SVG units (stroke included), so the left edge sits exactly on the widget edge.
    const X0: f64 = -3.5;
    const Y0: f64 = -26.0;
    const W: f64 = 254.0;
    const H: f64 = 70.0;
    let area = gtk::DrawingArea::new();
    let (w, h) = (96, (96.0 * H / W).round() as i32);
    area.set_content_width(w);
    area.set_content_height(h);
    area.set_halign(gtk::Align::Start);
    area.set_valign(gtk::Align::Center);
    area.set_tooltip_text(Some("Stereo"));
    area.set_draw_func(move |_, cr, width, height| {
        let k = (width as f64 / W).min(height as f64 / H);
        cr.scale(k, k);
        cr.translate(-X0, -Y0);
        cr.set_line_width(7.0);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        let colour = |gold: bool| if gold { super::tokens::rgb(super::tokens::accent()) } else { super::tokens::rgb(super::tokens::text()) };
        for shape in SHAPES.iter() {
            let (r, g, b) = colour(shape.3);
            cr.set_source_rgb(r, g, b);
            let _ = cr.save();
            cr.translate(shape.0, 0.0);
            if shape.1 {
                cr.scale(-1.0, 1.0);
            }
            cr.new_path();
            svg_path(cr, shape.2);
            let _ = cr.stroke();
            let _ = cr.restore();
        }
        // The right-hand ear cup is a plain circle.
        let (r, g, b) = colour(false);
        cr.set_source_rgb(r, g, b);
        cr.new_sub_path();
        cr.arc(227.0, 20.0, 20.0, 0.0, std::f64::consts::TAU);
        let _ = cr.stroke();
    });
    area
}


fn scrim(on_click: impl Fn() + 'static) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.add_css_class("scrim");
    b.set_visible(false);
    let click = gtk::GestureClick::new();
    click.connect_pressed(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        on_click();
    });
    b.add_controller(click);
    b
}

/// The 64 px rail: logo mark, the destinations as 44 px icon buttons, a hairline, the pinned playlists as 36 px covers,
/// and the main menu at the bottom.
fn build_rail(app: &Rc<App>) -> (gtk::Box, Vec<gtk::Button>, gtk::Box) {
    let rail = vbox(0);
    rail.add_css_class("rail");
    rail.set_size_request(layout::RAIL_W, -1);
    // The mark's hexpand below would otherwise propagate up and make the rail share the extra width with the page.
    rail.set_hexpand(false);
    rail.set_halign(gtk::Align::Start);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    top.set_size_request(-1, 47);
    let mark = gtk::Image::from_icon_name(crate::APP_ID);
    mark.set_pixel_size(28);
    mark.set_halign(gtk::Align::Center);
    mark.set_hexpand(true);
    mark.set_tooltip_text(Some("Stereo"));
    top.append(&mark);
    rail.append(&top);
    let btns = vbox(4);
    btns.set_halign(gtk::Align::Center);
    let mut buttons = Vec::new();
    for (key, title, icon, hint) in SECTIONS {
        let b = gtk::Button::from_icon_name(icon);
        b.add_css_class("flat");
        b.add_css_class("rail-btn");
        b.set_size_request(44, 44);
        b.set_tooltip_text(Some(&format!("{title} ({hint})")));
        let app = app.clone();
        b.connect_clicked(move |_| select(&app, key));
        btns.append(&b);
        buttons.push(b);
    }
    rail.append(&btns);
    let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
    sep.set_margin_top(10);
    sep.set_margin_bottom(10);
    sep.set_margin_start(14);
    sep.set_margin_end(14);
    rail.append(&sep);
    let pins = vbox(8);
    pins.set_halign(gtk::Align::Center);
    let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vscrollbar_policy(gtk::PolicyType::Automatic).vexpand(true).child(&pins).build();
    rail.append(&scroll);
    let menu = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&super::prefs::app_menu()).build();
    super::updates::mark_menu(&menu);
    menu.add_css_class("flat");
    menu.set_halign(gtk::Align::Center);
    menu.set_margin_top(6);
    menu.set_margin_bottom(10);
    rail.append(&menu);
    (rail, buttons, pins)
}

pub fn build(app: &Rc<App>) -> adw::NavigationPage {
    // ---- navigation sidebar: the full nav, docked or the drawer
    let split = adw::OverlaySplitView::new();
    split.set_min_sidebar_width(layout::DRAWER_W as f64);
    split.set_max_sidebar_width(layout::DRAWER_W as f64);

    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    list.set_selection_mode(gtk::SelectionMode::Single);
    for (_, title, icon, hint) in SECTIONS {
        let row = gtk::ListBoxRow::new();
        let h = hbox(12);
        h.set_margin_top(9);
        h.set_margin_bottom(9);
        h.set_margin_start(8);
        h.set_margin_end(8);
        h.append(&gtk::Image::from_icon_name(icon));
        let t = widgets::label(title, &[]);
        t.set_hexpand(true);
        h.append(&t);
        h.append(&widgets::label(hint, &["dim", "caption", "hint"]));
        row.set_child(Some(&h));
        list.append(&row);
    }

    let pinned_head = hbox(0);
    pinned_head.set_margin_start(18);
    pinned_head.set_margin_end(10);
    pinned_head.set_margin_top(18);
    pinned_head.set_margin_bottom(4);
    let ph = widgets::label("PINNED PLAYLISTS", &["caption-heading", "muted"]);
    ph.set_hexpand(true);
    pinned_head.append(&ph);
    let new_pl = widgets::icon_button("list-add-symbolic", "New playlist");
    new_pl.add_css_class("circular");
    {
        let app = app.clone();
        new_pl.connect_clicked(move |_| playlists::new_playlist_dialog(&app, vec![]));
    }
    pinned_head.append(&new_pl);
    let pinned = gtk::ListBox::new();
    pinned.add_css_class("navigation-sidebar");
    pinned.set_selection_mode(gtk::SelectionMode::None);
    pinned.set_activate_on_single_click(true);

    let side_col = vbox(0);
    side_col.append(&list);
    side_col.append(&pinned_head);
    side_col.append(&pinned);

    let footer = widgets::label("Navidrome", &["dim", "caption"]);
    footer.set_margin_start(18);
    footer.set_margin_top(10);
    footer.set_margin_bottom(10);

    let sidebar = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    hb.set_show_title(true);
    hb.set_show_end_title_buttons(false);
    hb.set_show_start_title_buttons(false);
    let brand = hbox(10);
    // HeaderBar pads its start by 6px; the nav icons sit 25px in, so line the wordmark up with them.
    brand.set_margin_start(19);
    brand.append(&wordmark());
    hb.pack_start(&brand);
    hb.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let menu = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&super::prefs::app_menu()).build();
    super::updates::mark_menu(&menu);
    hb.pack_end(&menu);
    sidebar.add_top_bar(&hb);
    sidebar.set_content(Some(&widgets::scrolled(&side_col)));
    sidebar.add_bottom_bar(&footer);
    let (nav_overlay, nav_handle) = resizable(app, &sidebar, false);
    split.set_sidebar(Some(&nav_overlay));

    // ---- centre
    let content_nav = adw::NavigationView::new();
    content_nav.set_pop_on_escape(false);
    let forward: Rc<RefCell<Vec<adw::NavigationPage>>> = Rc::new(RefCell::new(Vec::new()));

    let make_tabs = || {
        let t = adw::ToggleGroup::new();
        for (name, label) in library::TABS {
            t.add(adw::Toggle::builder().name(name).label(label).build());
        }
        t.set_active_name(Some("artists"));
        t.add_css_class("library-tabs");
        // The labels never ellipsize and never clip.
        t.set_can_shrink(false);
        t
    };
    // Two switchers kept in step: one in the header (Wide, Medium, Compact), one in a row under it (Narrow, Phone).
    let tabs = make_tabs();
    let tabs_row = make_tabs();
    tabs_row.set_homogeneous(true);
    // In its own row the tabs may shorten their labels rather than widen a narrow window.
    tabs_row.set_can_shrink(true);
    tabs_row.set_hexpand(true);
    tabs.bind_property("active-name", &tabs_row, "active-name").bidirectional().sync_create().build();
    let tab_row = hbox(0);
    tab_row.add_css_class("tab-row");
    tab_row.append(&tabs_row);
    tab_row.set_visible(false);

    let nav_btn = widgets::icon_button("sidebar-show-symbolic", "Sidebar (F9)");
    {
        let app = app.clone();
        nav_btn.connect_clicked(move |_| toggle_sidebar(&app));
    }
    let back = widgets::icon_button("go-previous-symbolic", "Back (Alt+Left)");
    let fwd = widgets::icon_button("go-next-symbolic", "Forward (Alt+Right)");
    back.set_sensitive(false);
    fwd.set_sensitive(false);

    let crumbs = widgets::ellipsized("", &["crumbs"]);
    crumbs.set_width_chars(1);
    crumbs.set_max_width_chars(60);
    let title_stack = gtk::Stack::new();
    title_stack.set_hhomogeneous(false);
    title_stack.add_named(&tabs, Some("tabs"));
    title_stack.add_named(&crumbs, Some("crumbs"));
    // Desktop detail pages: the trail as clickable crumbs (Justin 12-08); each one pops back to its page.
    let trail = hbox(0);
    trail.add_css_class("crumb-trail");
    title_stack.add_named(&trail, Some("trail"));
    // Mobile view: the Stereo wordmark on Home (Android's Home header), nothing elsewhere (the pages carry their titles).
    let brand = wordmark();
    brand.set_margin_start(6);
    title_stack.add_named(&brand, Some("brand"));
    title_stack.add_named(&gtk::Box::new(gtk::Orientation::Horizontal, 0), Some("empty"));
    // Stats: the range chips, parked here by the Stats page (like the Library tabs).
    let stats_slot = hbox(0);
    stats_slot.set_margin_start(6);
    title_stack.add_named(&stats_slot, Some("stats"));

    let header = adw::HeaderBar::new();
    header.set_show_title(false);
    header.set_show_start_title_buttons(false);
    header.pack_start(&nav_btn);
    header.pack_start(&back);
    header.pack_start(&fwd);
    header.pack_start(&title_stack);
    let menu_btn = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&super::prefs::app_menu()).build();
    super::updates::mark_menu(&menu_btn);
    menu_btn.add_css_class("flat");
    menu_btn.set_visible(false);
    header.pack_end(&menu_btn);
    let stats_btn = gtk::Button::new();
    stats_btn.set_child(Some(&super::stats::chart_icon()));
    stats_btn.add_css_class("flat");
    stats_btn.set_tooltip_text(Some("Stats"));
    stats_btn.set_visible(false);
    {
        let app = app.clone();
        stats_btn.connect_clicked(move |_| super::stats::open(&app));
    }
    header.pack_end(&stats_btn);
    {
        // Under 480 px the title bar keeps only the close button; minimise and maximise would push the header wider
        // than the window (a tiling WM draws its own anyway).
        let h = header.downgrade();
        watch_class(move |c| match h.upgrade() {
            Some(h) => {
                h.set_decoration_layout(if c <= Class::Phone { Some(":close") } else { None });
                true
            }
            None => false,
        });
    }

    // The now-playing panel: a second split view, sidebar on the end.
    let panel_split = adw::OverlaySplitView::new();
    panel_split.set_sidebar_position(gtk::PackType::End);
    panel_split.set_min_sidebar_width(layout::PANEL_DEFAULT as f64);
    panel_split.set_max_sidebar_width(layout::PANEL_DEFAULT as f64);
    panel_split.set_collapsed(true);

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.add_top_bar(&tab_row);
    tv.set_content(Some(&content_nav));
    // The selection bar (a selection in a song, album or artist list): above the player bar, under the page.
    tv.add_bottom_bar(&super::selection::install(app));
    let (rail, rail_btns, rail_pins) = build_rail(app);
    let page_box = hbox(0);
    page_box.append(&rail);
    tv.set_hexpand(true);
    page_box.append(&tv);
    let panel_scrim = scrim({
        let app = app.clone();
        move || set_panel(&app, false)
    });
    let panel_overlay = gtk::Overlay::new();
    panel_overlay.set_child(Some(&page_box));
    panel_overlay.add_overlay(&panel_scrim);
    panel_split.set_content(Some(&panel_overlay));
    let panel = {
        let app2 = app.clone();
        panel::build(app, move || set_panel(&app2, false))
    };
    let (panel_wrap, panel_handle) = resizable(app, &panel.widget, true);
    panel_split.set_sidebar(Some(&panel_wrap));
    let nav_scrim = scrim({
        let app = app.clone();
        move || set_drawer(&app, false)
    });
    let outer = gtk::Overlay::new();
    outer.set_child(Some(&panel_split));
    outer.add_overlay(&nav_scrim);
    split.set_content(Some(&outer));

    let bar = Rc::new(bottombar::build(app));
    let screen = gtk::Revealer::new();
    screen.set_transition_type(gtk::RevealerTransitionType::SlideUp);
    screen.set_transition_duration(240);
    screen.set_hexpand(true);
    screen.set_vexpand(true);
    screen.set_halign(gtk::Align::Fill);
    screen.set_valign(gtk::Align::Fill);
    // The revealer is allocated over the whole window even when closed or empty; without this it swallows every
    // click in the app (0.7.1 regression). It only takes input while open or sliding.
    screen.set_can_target(false);
    let sync_target = |r: &gtk::Revealer| r.set_can_target(r.reveals_child() || r.is_child_revealed());
    screen.connect_reveal_child_notify(sync_target);
    screen.connect_child_revealed_notify(sync_target);

    // ---- search: a nav section with the field at the top of its page
    let search_page = search::SearchPage::new(app);
    search_page.page.set_tag(Some("search"));

    // ---- header follows navigation
    let refresh: Rc<dyn Fn()> = {
        let (nav, back, fwd, forward, tabs, stack, crumbs, tab_row, stats_btn) = (content_nav.clone(), back.clone(), fwd.clone(), forward.clone(), tabs.clone(), title_stack.clone(), crumbs.clone(), tab_row.clone(), stats_btn.clone());
        let trail = trail.clone();
        Rc::new(move || {
            let class = current_class();
            let pages = nav.navigation_stack();
            let n = pages.n_items();
            let top_tag = pages.item((n as i32 - 1).max(0) as u32).and_then(|p| p.downcast::<adw::NavigationPage>().ok()).and_then(|p| p.tag().map(|t| t.to_string()));
            let root_is_home = pages.item(0).and_then(|p| p.downcast::<adw::NavigationPage>().ok()).and_then(|p| p.tag().map(|t| t.to_string())).as_deref() == Some("home");
            stats_btn.set_visible(class.compact_bar() && n <= 1 && root_is_home);
            back.set_sensitive(n > 1);
            // Mobile view: the back arrow only exists when there is somewhere to go back to (Android).
            back.set_visible(!class.compact_bar() || n > 1);
            fwd.set_sensitive(!forward.borrow().is_empty());
            let title_of = |i: u32| pages.item(i).and_then(|p| p.downcast::<adw::NavigationPage>().ok());
            let Some(root) = title_of(0) else { return };
            let is_library = root.tag().as_deref() == Some("library");
            if class.compact_bar() && top_tag.as_deref() == Some("stats") {
                tab_row.set_visible(false);
                stack.set_visible_child_name("empty");
                return;
            }
            if !class.compact_bar() && top_tag.as_deref() == Some("stats") {
                // The Stats page's range chips take the header, like the Library tabs.
                tab_row.set_visible(false);
                stack.set_visible_child_name("stats");
                return;
            }
            if class.compact_bar() {
                // Android has no shared header: root pages carry their own title (Library and Search get theirs here,
                // Home shows the wordmark), detail pages show just the back arrow.
                tab_row.set_visible(is_library && n <= 1);
                let name = match (n <= 1, root.tag().as_deref()) {
                    (true, Some("library")) => {
                        crumbs.set_text("Library");
                        "crumbs"
                    }
                    (true, Some("search")) => {
                        crumbs.set_text("Search");
                        "crumbs"
                    }
                    (true, Some("home")) => "brand",
                    _ => "empty",
                };
                stack.set_visible_child_name(name);
                return;
            }
            if n <= 1 && is_library {
                // The tabs are in the header, or (Narrow, Phone) in their own row with the page title above them.
                tab_row.set_visible(class.tabs_in_row());
                if class.tabs_in_row() {
                    crumbs.set_text("Library");
                    stack.set_visible_child_name("crumbs");
                } else {
                    stack.set_visible_child_name("tabs");
                }
                return;
            }
            tab_row.set_visible(false);
            // (label, index of the page in the navigation stack it returns to)
            let mut parts: Vec<(String, u32)> = Vec::new();
            if is_library {
                let name = tabs.active_name().map(|n| n.to_string()).unwrap_or_default();
                if let Some((_, label)) = library::TABS.iter().find(|t| t.0 == name) {
                    parts.push(((*label).to_string(), 0));
                }
            }
            for i in 0..n {
                if let Some(p) = title_of(i) {
                    if i > 0 || !is_library {
                        parts.push((p.title().to_string(), i));
                    }
                }
            }
            crumbs.set_text(&parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join("  ›  "));
            while let Some(c) = trail.first_child() {
                trail.remove(&c);
            }
            let last = parts.len().saturating_sub(1);
            for (k, (label, idx)) in parts.into_iter().enumerate() {
                if k > 0 {
                    trail.append(&widgets::label("›", &["crumb-sep"]));
                }
                let text = widgets::ellipsized(&label, &["crumbs"]);
                text.set_max_width_chars(28);
                if k == last {
                    trail.append(&text);
                    continue;
                }
                let b = gtk::Button::new();
                b.set_child(Some(&text));
                b.add_css_class("flat");
                b.add_css_class("crumb");
                b.set_tooltip_text(Some(&label));
                let nav = nav.clone();
                b.connect_clicked(move |_| {
                    let target = nav.navigation_stack().item(idx).and_then(|p| p.downcast::<adw::NavigationPage>().ok());
                    if let Some(page) = target {
                        nav.pop_to_page(&page);
                    }
                });
                trail.append(&b);
            }
            stack.set_visible_child_name("trail");
        })
    };

    let tabbar = Rc::new(tabbar::TabBar::build(app));
    let shell = Shell {
        split: split.clone(),
        panel_split: panel_split.clone(),
        panel,
        panel_wrap: panel_wrap.clone(),
        screen: screen.clone(),
        bar: bar.clone(),
        content_nav: content_nav.clone(),
        list: list.clone(),
        keys: SECTIONS.iter().map(|s| s.0).collect(),
        search_entry: search_page.entry.clone(),
        tabs: tabs.clone(),
        forward: forward.clone(),
        pinned: pinned.clone(),
        footer: footer.clone(),
        rail,
        rail_btns: Rc::new(rail_btns),
        rail_pins,
        nav_scrim,
        panel_scrim,
        nav_handle,
        panel_handle,
        nav_btn,
        menu_btn,
        stats_btn,
        stats_slot,
        back: back.clone(),
        fwd: fwd.clone(),
        tabbar: tabbar.clone(),
        refresh: refresh.clone(),
    };
    shell.set_radio_visible(app.config.borrow().has_radio());
    *app.shell.borrow_mut() = Some(shell);

    // ---- layout: five mutually exclusive breakpoints, each calling the one function that sets layout state.
    // Added once per window (a breakpoint cannot be removed, and the closures read the current shell).
    if !BREAKPOINTS_ADDED.with(|b| b.replace(true)) {
        for class in Class::ALL {
            let bp = adw::Breakpoint::new(adw::BreakpointCondition::parse(class.condition()).expect("breakpoint"));
            let app2 = app.clone();
            bp.connect_apply(move |_| apply_layout(&app2, class));
            app.window.add_breakpoint(bp);
        }
        // One width handler: the sidebars' widths and the bar's centre follow the window width within a class. It never
        // touches `collapsed` or `show-sidebar`. (A tick callback comparing the width is exact; `default-width` does not
        // notify for a user's drag, see design.md.)
        let last = Cell::new(0);
        let app2 = app.clone();
        app.window.add_tick_callback(move |w, _| {
            let width = w.width();
            if width > 0 && width != last.replace(width) {
                relayout(&app2);
            }
            glib::ControlFlow::Continue
        });
        // Esc closes the transient overlays.
        let keys = gtk::EventControllerKey::new();
        let app3 = app.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gtk::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            let Some(sh) = app3.shell() else { return glib::Propagation::Proceed };
            // the full lyrics view goes back to the cover first; a second Esc closes Now Playing
            if sh.panel_split.shows_sidebar() && sh.panel.back_from_lyrics() {
                return glib::Propagation::Stop;
            }
            if sh.panel_split.is_collapsed() && sh.panel_split.shows_sidebar() {
                set_panel(&app3, false);
            } else if sh.split.is_collapsed() && sh.split.shows_sidebar() {
                set_drawer(&app3, false);
            } else {
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Stop
        });
        app.window.add_controller(keys);
    }
    for sp in [&split, &panel_split] {
        let a1 = app.clone();
        sp.connect_show_sidebar_notify(move |_| reflect(&a1));
        let a2 = app.clone();
        sp.connect_collapsed_notify(move |_| reflect(&a2));
    }

    {
        let r = refresh.clone();
        content_nav.connect_visible_page_notify(move |_| {
            super::selection::clear();
            r()
        });
        let r = refresh.clone();
        tabs.connect_active_name_notify(move |_| {
            super::selection::clear();
            r()
        });
        let (fw, r) = (forward.clone(), refresh.clone());
        content_nav.connect_popped(move |_, page| {
            fw.borrow_mut().push(page.clone());
            r();
        });
        let r = refresh.clone();
        content_nav.connect_pushed(move |_| r());
    }
    {
        let nav = content_nav.clone();
        back.connect_clicked(move |_| {
            nav.pop();
        });
    }
    {
        let (nav, fw, r) = (content_nav.clone(), forward.clone(), refresh.clone());
        fwd.connect_clicked(move |_| {
            let page = fw.borrow_mut().pop();
            if let Some(p) = page {
                nav.push(&p);
            }
            r();
        });
    }

    // ---- sidebar sections
    let pages: Rc<RefCell<HashMap<&'static str, adw::NavigationPage>>> = Rc::new(RefCell::new(HashMap::new()));
    pages.borrow_mut().insert("search", search_page.page.clone());
    // When each cached section page was built: Home is rebuilt when it is shown again after a while.
    let built: Rc<RefCell<HashMap<&'static str, std::time::Instant>>> = Rc::new(RefCell::new(HashMap::new()));
    {
        let (app, split, nav, forward, refresh, entry) = (app.clone(), split.clone(), content_nav.clone(), forward.clone(), refresh.clone(), search_page.entry.clone());
        // The section whose page the stack is rooted at. GTK re-emits `row-selected` for the row that is already
        // selected (seen on a size-class change while the row has focus); treating that as a new choice replaced the
        // whole stack with the section's root page, which looked like resizing "took you out" of an artist page.
        let current: Cell<Option<usize>> = Cell::new(None);
        list.connect_row_selected(move |_, row| {
            let Some(row) = row else { return };
            if std::env::var("STEREO_LOG_LAYOUT").is_ok() {
                eprintln!("layout: row-selected {} at width {}", row.index(), app.window.width());
            }
            let idx = row.index() as usize;
            if !is_new_section(current.replace(Some(idx)), idx) {
                return;
            }
            let key = SECTIONS[idx].0;
            if let Some(sh) = app.shell() {
                sh.tabbar.set_selected(idx);
                for (i, b) in sh.rail_btns.iter().enumerate() {
                    if i == idx {
                        b.add_css_class("selected");
                    } else {
                        b.remove_css_class("selected");
                    }
                }
            }
            let stale = key == "home" && built.borrow().get(key).is_some_and(|t| t.elapsed() >= HOME_REFRESH_AFTER);
            let cached = if stale { None } else { pages.borrow().get(key).cloned() };
            let page = cached.unwrap_or_else(|| {
                let p = match key {
                    "home" => home::page(&app),
                    "library" => library::page(&app, &tabs),
                    "playlists" => playlists::page(&app),
                    _ => radio::page(&app),
                };
                p.set_tag(Some(key));
                pages.borrow_mut().insert(key, p.clone());
                built.borrow_mut().insert(key, std::time::Instant::now());
                p
            });
            nav.replace(&[page]);
            forward.borrow_mut().clear();
            refresh();
            if split.is_collapsed() {
                split.set_show_sidebar(false);
            }
            if key == "search" {
                focus_entry(&entry);
            }
        });
    }
    {
        // Clicking the entry you are already on does not reload or re-animate; if something is open on top of it,
        // it pops back to the section's root page.
        let nav = content_nav.clone();
        list.connect_row_activated(move |_, row| {
            let key = SECTIONS[row.index() as usize].0;
            if std::env::var("STEREO_LOG_LAYOUT").is_ok() {
                eprintln!("layout: row-activated {key}");
            }
            if nav.visible_page().and_then(|p| p.tag()).as_deref() != Some(key) {
                nav.pop_to_tag(key);
            }
        });
    }
    {
        let app = app.clone();
        pinned.connect_row_activated(move |_, row| {
            let id = row.widget_name().to_string();
            if !id.is_empty() {
                select(&app, "playlists");
                app.go_playlist(&id);
                if let Some(sh) = app.shell() {
                    if sh.split.is_collapsed() {
                        sh.split.set_show_sidebar(false);
                    }
                }
            }
        });
    }
    if let Some(r) = list.row_at_index(0) {
        list.select_row(Some(&r));
    }
    refresh_pinned(app);
    load_footer(app);

    // The player bar spans the whole window, under the sidebar, content and panel.
    split.set_vexpand(true);
    let root = vbox(0);
    root.append(&split);
    root.append(&bar.widget);
    root.append(&tabbar.widget);
    let window_overlay = gtk::Overlay::new();
    window_overlay.set_child(Some(&root));
    window_overlay.add_overlay(&screen);
    let page = adw::NavigationPage::builder().child(&window_overlay).title("Stereo").tag("main").build();
    apply_layout(app, Class::for_width(window_width(app)));
    page
}

// ---------------------------------------------------------------- layout

/// The only place a size class is applied (called by the breakpoints, and once at start-up).
pub fn apply_layout(app: &Rc<App>, class: Class) {
    let Some(sh) = app.shell() else { return };
    if std::env::var("STEREO_LOG_LAYOUT").is_ok() {
        eprintln!("layout: class {class:?} at width {}", app.window.width());
    }
    CLASS.with(|c| c.set(class));
    for c in Class::ALL {
        app.window.remove_css_class(c.css());
    }
    app.window.add_css_class(class.css());

    // Transient overlays close on every class change; on entering Wide the panel is shown iff panel_open.
    sh.split.set_show_sidebar(false);
    sh.panel_split.set_show_sidebar(false);
    relayout(app);
    if class.panel_docked() && app.config.borrow().panel_open.unwrap_or(true) {
        sh.panel_split.set_show_sidebar(true);
    }

    // Under 720 px the panel lives in the full-window screen; elsewhere in the split view's sidebar.
    let in_screen = sh.screen.child().is_some();
    if class.player_screen() && !in_screen {
        sh.panel_split.set_sidebar(None::<&gtk::Widget>);
        sh.screen.set_child(Some(&sh.panel_wrap));
    } else if !class.player_screen() && in_screen {
        sh.screen.set_reveal_child(false);
        sh.screen.set_child(None::<&gtk::Widget>);
        sh.panel_split.set_sidebar(Some(&sh.panel_wrap));
    }
    sh.panel.set_form(class.player_screen());
    // Mobile view (under 720 px): bottom tabs instead of the drawer, Android's back arrow instead of the icon row.
    let mobile = class.compact_bar();
    sh.tabbar.widget.set_visible(mobile);
    sh.nav_btn.set_visible(!mobile);
    sh.menu_btn.set_visible(mobile);
    super::prefs::sync_stats_item(!mobile);
    sh.fwd.set_visible(!mobile);
    if mobile {
        sh.back.set_child(Some(&tabbar::back_icon()));
        sh.back.set_tooltip_text(Some("Back"));
    } else {
        sh.back.set_icon_name("go-previous-symbolic");
        sh.back.set_tooltip_text(Some("Back (Alt+Left)"));
    }
    sh.nav_btn.set_icon_name("sidebar-show-symbolic");
    sh.nav_btn.set_tooltip_text(Some(if class.nav_can_dock() { "Fold the sidebar (F9)" } else { "Navigation (F9)" }));
    WATCHERS.with(|w| w.borrow_mut().retain(|f| f(class)));
    reflect(app);
    (sh.refresh)();
}

/// Recompute everything that depends on widths, from the class, the saved widths and the window width. Never changes
/// the class, and leaves the panel and drawer open or closed as they are.
fn relayout(app: &Rc<App>) {
    let Some(sh) = app.shell() else { return };
    let class = current_class();
    let (rail, nav_saved, panel_saved) = {
        let c = app.config.borrow();
        (c.nav_rail.unwrap_or(false), c.nav_width.unwrap_or(layout::NAV_DEFAULT as f64), c.panel_width.unwrap_or(layout::PANEL_DEFAULT as f64))
    };
    let width = window_width(app);

    // the nav: docked full, or the rail with the full nav behind a button, or the drawer
    let docked = class.nav_docked(rail);
    let side = if docked { layout::clamp_nav(nav_saved) } else { layout::DRAWER_W };
    sh.split.set_min_sidebar_width(side as f64);
    sh.split.set_max_sidebar_width(side as f64);
    if docked {
        if sh.split.is_collapsed() {
            sh.split.set_collapsed(false);
        }
        if !sh.split.shows_sidebar() {
            sh.split.set_show_sidebar(true);
        }
    } else if class.nav_can_dock() {
        // Folded to the rail by choice: the sidebar is simply hidden.
        if sh.split.is_collapsed() {
            sh.split.set_collapsed(false);
        }
        if sh.split.shows_sidebar() {
            sh.split.set_show_sidebar(false);
        }
    } else if !sh.split.is_collapsed() {
        sh.split.set_show_sidebar(false);
        sh.split.set_collapsed(true);
    }
    sh.rail.set_visible(class.has_rail(rail));
    sh.nav_handle.set_visible(docked);

    // the panel
    let nav = layout::nav_width(class, nav_saved, rail);
    let pw = layout::panel_width(class, panel_saved, width, nav);
    // Phone: the page is the window. A fraction of 1.0 with min 280 / max 480 does that without tracking the width
    // (tested: libadwaita honours it while collapsed). Every other class pins min = max to the clamped width.
    if class <= Class::Phone {
        sh.panel_split.set_sidebar_width_fraction(1.0);
        sh.panel_split.set_min_sidebar_width(280.0);
        sh.panel_split.set_max_sidebar_width(480.0);
    } else {
        sh.panel_split.set_sidebar_width_fraction(0.25);
        sh.panel_split.set_min_sidebar_width(pw as f64);
        sh.panel_split.set_max_sidebar_width(pw as f64);
    }
    let want_collapsed = !class.panel_docked();
    if sh.panel_split.is_collapsed() != want_collapsed {
        if want_collapsed {
            sh.panel_split.set_show_sidebar(false);
        }
        sh.panel_split.set_collapsed(want_collapsed);
    }
    sh.panel_handle.set_visible(class.panel_docked());

    sh.bar.layout(class, width);
    reflect(app);
}

/// One-way: scrims, the bar's panel button and the bar's visibility follow the two splits.
fn reflect(app: &Rc<App>) {
    let Some(sh) = app.shell() else { return };
    let class = current_class();
    let drawer = sh.split.is_collapsed() && sh.split.shows_sidebar();
    let overlay = sh.panel_split.is_collapsed() && sh.panel_split.shows_sidebar();
    sh.nav_scrim.set_visible(drawer);
    // The full-screen Now Playing has no scrim: it covers the window.
    sh.panel_scrim.set_visible(overlay && !class.player_screen());
    sh.bar.panel_btn.set_active(sh.panel_split.shows_sidebar());
    sh.screen.set_reveal_child(class.player_screen() && sh.panel_split.shows_sidebar());
}

/// Open or close the drawer (Compact only). Opening it closes an overlay panel.
pub fn set_drawer(app: &Rc<App>, open: bool) {
    let Some(sh) = app.shell() else { return };
    // Only Compact has a drawer; under 720 px the bottom tabs replace it.
    if !sh.split.is_collapsed() || current_class().compact_bar() {
        return;
    }
    if open && sh.panel_split.is_collapsed() {
        sh.panel_split.set_show_sidebar(false);
    }
    sh.split.set_show_sidebar(open);
}

/// Show or hide the now-playing panel. In Wide that is the docked panel and the choice is saved (`panel_open`); in
/// every other class the panel is transient, nothing is saved, and opening it closes the drawer.
pub fn set_panel(app: &Rc<App>, open: bool) {
    let Some(sh) = app.shell() else { return };
    if current_class().panel_docked() {
        let mut cfg = app.config.borrow_mut();
        if cfg.panel_open.unwrap_or(true) != open {
            cfg.panel_open = Some(open);
            config::save_config(&cfg);
        }
    } else if open && sh.split.is_collapsed() {
        sh.split.set_show_sidebar(false);
    }
    sh.panel_split.set_show_sidebar(open);
}

pub fn open_panel(app: &Rc<App>) {
    set_panel(app, true);
}

pub fn toggle_panel(app: &Rc<App>) {
    if let Some(sh) = app.shell() {
        set_panel(app, !sh.panel_split.shows_sidebar());
    }
}

/// The sidebar button and F9. Wide and Medium fold the nav between full and the rail and remember it; Compact, Narrow
/// and Phone open and close the drawer (never saved), so the nav is never completely gone at 720 px and up.
pub fn toggle_sidebar(app: &Rc<App>) {
    let Some(sh) = app.shell() else { return };
    if current_class().nav_can_dock() {
        {
            let mut cfg = app.config.borrow_mut();
            let rail = cfg.nav_rail.unwrap_or(false);
            cfg.nav_rail = Some(!rail);
            config::save_config(&cfg);
        }
        relayout(app);
    } else {
        set_drawer(app, !sh.split.shows_sidebar());
    }
}

// ---------------------------------------------------------------- sections, search, history

fn focus_entry(entry: &gtk::SearchEntry) {
    let e = entry.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || {
        e.grab_focus();
        e.select_region(0, -1);
    });
}

/// True when `idx` is a different section from the one the stack is rooted at (or the first selection). A repeat of the
/// current section must never rebuild the stack.
fn is_new_section(current: Option<usize>, idx: usize) -> bool {
    current != Some(idx)
}

/// Select a sidebar section programmatically (Ctrl+1–5, the screenshot driver, Go-to actions).
pub fn select(app: &Rc<App>, key: &str) {
    if key == "radio" && !app.config.borrow().has_radio() {
        app.toast("Set a radio server in Preferences to use Radio");
        return;
    }
    if let Some(sh) = app.shell() {
        if let Some(i) = sh.keys.iter().position(|k| *k == key) {
            if let Some(r) = sh.list.row_at_index(i as i32) {
                if sh.list.selected_row().as_ref() == Some(&r) {
                    // Already there: pop back to the section's root page.
                    sh.content_nav.pop_to_tag(key);
                    sh.forward.borrow_mut().clear();
                    if key == "search" {
                        focus_entry(&sh.search_entry);
                    }
                } else {
                    sh.list.select_row(Some(&r));
                }
            }
        }
    }
}

/// Ctrl+K / Ctrl+F: open the Search section with its field focused.
pub fn focus_search(app: &Rc<App>) {
    select(app, "search");
}

pub fn back(app: &Rc<App>) {
    if let Some(sh) = app.shell() {
        sh.content_nav.pop();
    }
}

pub fn forward(app: &Rc<App>) {
    if let Some(sh) = app.shell() {
        let page = sh.forward.borrow_mut().pop();
        if let Some(p) = page {
            sh.content_nav.push(&p);
        }
    }
}

/// Rebuild the "Pinned playlists" list (and the rail's covers) from the server's playlists and the saved pins.
pub fn refresh_pinned(app: &Rc<App>) {
    let Some(sh) = app.shell() else { return };
    let Some(client) = app.client.borrow().clone() else { return };
    let app = app.clone();
    glib::spawn_future_local(async move {
        let c = client.clone();
        let Ok(lists) = rt::net(async move { c.get_playlists().await }).await else { return };
        let key = client.account_key();
        let pins = {
            let mut cfg = app.config.borrow_mut();
            if !cfg.pinned.contains_key(&key) {
                let first: Vec<String> = lists.iter().take(DEFAULT_PINS).map(|p| p.id.clone()).collect();
                cfg.pinned.insert(key.clone(), first);
                config::save_config(&cfg);
            }
            cfg.pinned.get(&key).cloned().unwrap_or_default()
        };
        while let Some(c) = sh.pinned.first_child() {
            sh.pinned.remove(&c);
        }
        while let Some(c) = sh.rail_pins.first_child() {
            sh.rail_pins.remove(&c);
        }
        for id in pins {
            let Some(p) = lists.iter().find(|p| p.id == id) else { continue };
            let row = gtk::ListBoxRow::new();
            row.set_widget_name(&p.id);
            let h = hbox(10);
            h.set_margin_top(5);
            h.set_margin_bottom(5);
            h.set_margin_start(8);
            h.set_margin_end(8);
            let cover = crate::art::cover(36);
            crate::art::load_into(&cover, &client, p.cover_art.as_deref(), 48);
            h.append(&cover);
            let name = widgets::ellipsized(&p.name, &[]);
            name.set_hexpand(true);
            name.set_width_chars(1);
            h.append(&name);
            h.append(&widgets::label(&p.song_count.unwrap_or(0).to_string(), &["dim", "caption"]));
            row.set_child(Some(&h));
            sh.pinned.append(&row);

            // the same playlist as a 36 px cover on the rail
            let b = gtk::Button::new();
            b.add_css_class("flat");
            b.add_css_class("rail-pin");
            b.set_tooltip_text(Some(&p.name));
            let rc = crate::art::cover(36);
            crate::art::load_into(&rc, &client, p.cover_art.as_deref(), 48);
            b.set_child(Some(&rc));
            let (app, pid) = (app.clone(), p.id.clone());
            b.connect_clicked(move |_| {
                select(&app, "playlists");
                app.go_playlist(&pid);
            });
            sh.rail_pins.append(&b);
        }
    });
}

fn load_footer(app: &Rc<App>) {
    let Some(sh) = app.shell() else { return };
    let Some(client) = app.client.borrow().clone() else { return };
    glib::spawn_future_local(async move {
        if let Ok(artists) = rt::net(async move { client.get_artists().await }).await {
            let total: u32 = artists.iter().filter_map(|a| a.album_count).sum();
            sh.footer.set_text(&format!("Navidrome · {} albums", widgets::group_digits(total as u64)));
        }
    });
}

#[cfg(test)]
mod section_tests {
    use super::is_new_section;

    #[test]
    fn reselecting_the_current_section_is_not_a_navigation() {
        assert!(is_new_section(None, 0));
        assert!(is_new_section(Some(0), 1));
        assert!(!is_new_section(Some(1), 1));
    }
}
