//! The mobile view's bottom navigation bar (docs/design.md, "Mobile view"): Android's `NavigationBar` with the same
//! five tabs, the same line icons (`StereoIcons`, drawn from the same 24x24 path data), 12 px labels, an 80 px bar on the
//! app background, the selected tab in the accent colour and no indicator pill (Android sets `indicatorColor` to
//! transparent). Shown only under 720 px; the Now Playing screen covers it.

use std::rc::Rc;

use adw::prelude::*;
use gtk::gdk;
use gtk::glib;

use super::{shell, App};

/// Android `StereoIcons`: Home, Library, Search, Playlists, Radio (same order as `shell::SECTIONS`).
const PATHS: [&str; 5] = [
    "M3 11l9-7 9 7v9a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z",
    "M5 4v16M10 4v16M15 4l4 16",
    "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM21 21l-5-5",
    "M4 6h12M4 12h12M4 18h8M17 15v6M14 18h6",
    "M4.9 19.1a10 10 0 0 1 0-14.2M19.1 4.9a10 10 0 0 1 0 14.2M7.8 16.2a6 6 0 0 1 0-8.4M16.2 7.8a6 6 0 0 1 0 8.4M12 13a1 1 0 1 0 0-2 1 1 0 0 0 0 2z",
];
/// Android `StereoIcons.Back`.
const BACK: &str = "M15 5l-7 7 7 7";

/// Android `NavigationBar` height.
pub const BAR_HEIGHT: i32 = 80;

/// A 24x24 line icon as an SVG texture (the stroke colour is baked in, so it never depends on the icon theme).
pub fn icon(path: &str, colour: &str) -> Option<gdk::Texture> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="96" height="96"><path d="{path}" fill="none" stroke="{colour}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    gdk::Texture::from_bytes(&glib::Bytes::from_owned(svg.into_bytes())).ok()
}

/// Android's back arrow, for the mobile view's header.
pub fn back_icon() -> gtk::Image {
    let img = gtk::Image::new();
    img.set_pixel_size(24);
    img.set_paintable(icon(BACK, super::tokens::text()).as_ref());
    img
}

struct Item {
    button: gtk::Button,
    image: gtk::Image,
    off: std::cell::RefCell<Option<gdk::Texture>>,
    on: std::cell::RefCell<Option<gdk::Texture>>,
}

pub struct TabBar {
    pub widget: gtk::Box,
    items: Vec<Item>,
}

impl TabBar {
    pub fn build(app: &Rc<App>) -> TabBar {
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        widget.add_css_class("tab-bar");
        widget.set_homogeneous(true);
        widget.set_size_request(-1, BAR_HEIGHT);
        let mut items = Vec::new();
        for (i, (key, title, _, hint)) in shell::SECTIONS.iter().enumerate() {
            let (off, on) = (icon(PATHS[i], super::tokens::text_secondary()), icon(PATHS[i], super::tokens::accent_text()));
            let image = gtk::Image::new();
            image.set_pixel_size(24);
            image.set_paintable(off.as_ref());
            image.set_halign(gtk::Align::Center);
            let label = gtk::Label::new(Some(title));
            label.add_css_class("tab-label");
            // A tight window shortens the label instead of widening the bar.
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_width_chars(1);
            let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
            col.set_valign(gtk::Align::Center);
            col.set_halign(gtk::Align::Center);
            col.append(&image);
            col.append(&label);
            let button = gtk::Button::new();
            button.add_css_class("flat");
            button.add_css_class("tab-btn");
            button.set_child(Some(&col));
            button.set_hexpand(true);
            button.set_tooltip_text(Some(&format!("{title} ({hint})")));
            let (app, key) = (app.clone(), *key);
            // Reselecting the current tab: nothing at its root, back to the root when deeper (`shell::select`).
            button.connect_clicked(move |_| shell::select(&app, key));
            widget.append(&button);
            items.push(Item { button, image, off: std::cell::RefCell::new(off), on: std::cell::RefCell::new(on) });
        }
        TabBar { widget, items }
    }

    /// Hide or show the tab at `i` (the same index as `shell::SECTIONS`).
    pub fn set_tab_visible(&self, i: usize, visible: bool) {
        if let Some(it) = self.items.get(i) {
            it.button.set_visible(visible);
        }
    }

    /// The accent or the theme changed: draw the tab icons in the new colours.
    pub fn refresh_accent(&self) {
        for (i, it) in self.items.iter().enumerate() {
            let tex = icon(PATHS[i], super::tokens::accent_text());
            let off = icon(PATHS[i], super::tokens::text_secondary());
            let selected = it.button.has_css_class("selected");
            it.image.set_paintable(if selected { tex.as_ref() } else { off.as_ref() });
            *it.off.borrow_mut() = off;
            *it.on.borrow_mut() = tex;
        }
    }

    /// Mark tab `idx` selected (accent icon and label), the others secondary.
    pub fn set_selected(&self, idx: usize) {
        for (i, it) in self.items.iter().enumerate() {
            let on = i == idx;
            if on {
                it.button.add_css_class("selected");
            } else {
                it.button.remove_css_class("selected");
            }
            let tex = if on { it.on.borrow().clone() } else { it.off.borrow().clone() };
            it.image.set_paintable(tex.as_ref());
        }
    }
}
