//! Shelf: the section pattern of Home and Discover (docs/design.md, "Shelves"). A header (title, one reason line,
//! optional action), a wrapping grid of tiles that uses the Library > Albums cell size and gap, and "Show more" that
//! expands the section in place. No horizontal scrolling.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::layout::{Class, CELL_GAP};
use super::shell;
use super::widgets::*;

/// Shelf cell: smaller than the Library grid's (Justin 12-08: Library-sized shelves felt too big).
pub fn shelf_cell(c: Class) -> i32 {
    match c {
        Class::Wide | Class::Medium | Class::Compact => 164,
        Class::Narrow | Class::Phone => 136,
        Class::Tiny => 128,
    }
}

/// Tile width without its half-gap margins: the shelf cell minus the gap.
pub fn tile_width(c: Class) -> i32 {
    shelf_cell(c) - CELL_GAP
}

/// The cover side inside a tile (the tile pads 8 px each side).
pub fn cover_side(c: Class) -> i32 {
    tile_width(c) - 16
}

/// One tile: `cover` (square, resized by `resize` to the class's cover side), a title of up to two lines, an optional
/// caption, a tooltip with the full text. The result is an overlay whose base is the tile button, so callers can lay
/// a corner button over the cover (top end, 16 px in).
pub fn tile(cover: gtk::Widget, resize: impl Fn(i32) + 'static, title: Option<&str>, sub: Option<&str>, tip: &str, on_click: Option<Box<dyn Fn()>>) -> (gtk::Overlay, gtk::Button) {
    let col = vbox(4);
    col.set_margin_top(8);
    col.set_margin_bottom(8);
    col.set_margin_start(8);
    col.set_margin_end(8);
    col.set_halign(gtk::Align::Start);
    cover.set_halign(gtk::Align::Start);
    col.append(&cover);
    let two = |text: &str, classes: &[&str]| {
        let l = label(text, classes);
        l.set_wrap(true);
        l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        l.set_lines(2);
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        l.set_width_chars(1);
        l.set_max_width_chars(1);
        l.set_halign(gtk::Align::Fill);
        l
    };
    if let Some(t) = title.filter(|t| !t.is_empty()) {
        let l = two(t, &["card-title"]);
        l.set_margin_top(4);
        col.append(&l);
    }
    if let Some(s) = sub.filter(|s| !s.is_empty()) {
        col.append(&two(s, &["dim", "caption"]));
    }
    // A clamp pins the tile to its width: a loaded cover's own pixel size would otherwise widen every cell.
    let clamp = adw::Clamp::builder().build();
    clamp.set_halign(gtk::Align::Start);
    let weak = col.downgrade();
    let cl = clamp.downgrade();
    shell::watch_class(move |c| match (weak.upgrade(), cl.upgrade()) {
        (Some(col), Some(cl)) => {
            cl.set_maximum_size(tile_width(c));
            cl.set_tightening_threshold(tile_width(c));
            col.set_size_request(cover_side(c), -1);
            resize(cover_side(c));
            true
        }
        _ => false,
    });
    let btn = gtk::Button::builder().child(&col).build();
    btn.add_css_class("card-btn");
    btn.set_tooltip_text(Some(tip));
    match on_click {
        Some(f) => {
            btn.connect_clicked(move |_| f());
        }
        None => btn.set_focus_on_click(false),
    }
    let root = gtk::Overlay::new();
    clamp.set_child(Some(&btn));
    root.set_child(Some(&clamp));
    root.set_halign(gtk::Align::Start);
    root.set_valign(gtk::Align::Start);
    (root, btn)
}

/// A section header: title, optional one-line reason (dim), optional action button on the right.
pub fn header(title: &str, subtitle: Option<&str>, action: Option<(&str, Rc<dyn Fn()>)>) -> gtk::Box {
    let head = hbox(8);
    shell::page_margin(&head);
    head.set_margin_top(24);
    head.set_margin_bottom(6);
    let left = vbox(2);
    left.set_hexpand(true);
    left.set_valign(gtk::Align::Center);
    let t = label(title, &["section-title"]);
    t.set_wrap(true);
    t.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    left.append(&t);
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        let l = label(s, &["dim", "caption"]);
        l.set_wrap(true);
        left.append(&l);
    }
    head.append(&left);
    if let Some((text, f)) = action {
        let b = gtk::Button::with_label(text);
        b.add_css_class("line-btn");
        b.set_valign(gtk::Align::Center);
        b.connect_clicked(move |_| f());
        head.append(&b);
    }
    head
}

/// Header + wrapping grid + "Show more". Shows `rows` rows (as many tiles as fit the width) until expanded.
pub fn section(title: &str, subtitle: Option<&str>, action: Option<(&str, Rc<dyn Fn()>)>, tiles: Vec<gtk::Widget>, rows: usize) -> gtk::Box {
    let col = vbox(0);
    col.append(&header(title, subtitle, action));
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_homogeneous(true);
    flow.set_min_children_per_line(2);
    flow.set_max_children_per_line(14);
    flow.set_halign(gtk::Align::Fill);
    flow.set_valign(gtk::Align::Start);
    flow.set_margin_start(4);
    flow.set_margin_end(4);
    flow.add_css_class("shelf-grid");
    let n = tiles.len();
    for (i, t) in tiles.iter().enumerate() {
        t.set_margin_start(CELL_GAP / 2);
        t.set_margin_end(CELL_GAP / 2);
        t.set_margin_top(CELL_GAP / 2);
        t.set_margin_bottom(CELL_GAP / 2);
        flow.insert(t, -1);
        if let Some(c) = flow.child_at_index(i as i32) {
            c.set_focusable(false);
        }
    }
    let limit = Rc::new(Cell::new(0usize));
    {
        let limit = limit.clone();
        flow.set_filter_func(move |c| (c.index() as usize) < limit.get());
    }
    col.append(&flow);

    let more = gtk::Button::with_label("Show more");
    more.add_css_class("line-btn");
    more.set_halign(gtk::Align::Start);
    more.set_margin_top(2);
    shell::page_margin(&more);
    col.append(&more);

    let expanded = Rc::new(Cell::new(false));
    let cols = Rc::new(Cell::new(2usize));
    let apply: Rc<dyn Fn()> = {
        let (flow, more, limit, expanded, cols) = (flow.clone(), more.clone(), limit.clone(), expanded.clone(), cols.clone());
        Rc::new(move || {
            let fit = cols.get() * rows;
            limit.set(if expanded.get() { usize::MAX } else { fit });
            more.set_visible(n > fit);
            more.set_label(if expanded.get() { "Show less" } else { "Show more" });
            flow.invalidate_filter();
        })
    };
    {
        let (expanded, apply) = (expanded.clone(), apply.clone());
        more.connect_clicked(move |_| {
            expanded.set(!expanded.get());
            apply();
        });
    }
    apply();
    // The number of columns follows the grid's width (the cell is the Library's, so the count matches Library > Albums).
    let last = Cell::new(-1);
    flow.add_tick_callback(move |w, _| {
        let width = w.width();
        if width != last.get() && width > 0 {
            last.set(width);
            cols.set(((width / shelf_cell(shell::current_class())).max(2)) as usize);
            apply();
        }
        glib::ControlFlow::Continue
    });
    col
}
