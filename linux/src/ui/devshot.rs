//! Developer aid: with `STEREO_SHOTS=<dir>` the app walks through its main screens after sign-in
//! and saves a PNG of each (rendered from the widget tree, so it works on headless Broadway).

use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use super::{playlists, shell, App};
use crate::player::Source;
use crate::rt;

fn save(app: &App, dir: &str, name: &str) -> bool {
    let mini = super::mini::window();
    let w: &gtk::Window = match &mini {
        Some(m) => m.upcast_ref(),
        None => app.window.upcast_ref(),
    };
    let (width, height) = (w.width(), w.height());
    if std::env::var("STEREO_SHOTS_MEASURE").is_ok() {
        log_min_chain(w.upcast_ref(), name);
        fn find(w: &gtk::Widget) -> Option<gtk::Widget> {
            if w.has_css_class("now-panel") {
                return Some(w.clone());
            }
            let mut c = w.first_child();
            while let Some(ch) = c {
                if let Some(f) = find(&ch) {
                    return Some(f);
                }
                c = ch.next_sibling();
            }
            None
        }
        if let Some(p) = find(w.upcast_ref()) {
            log_min_chain(&p, &format!("{name} PANEL"));
        }
        fn find_type(w: &gtk::Widget, ty: &str) -> Option<gtk::Widget> {
            if w.type_().name() == ty {
                return Some(w.clone());
            }
            let mut c = w.first_child();
            while let Some(ch) = c {
                if let Some(f) = find_type(&ch, ty) {
                    return Some(f);
                }
                c = ch.next_sibling();
            }
            None
        }
        for ty in ["AdwPreferencesPage", "AdwAlertDialog"] {
            if let Some(p) = find_type(w.upcast_ref(), ty) {
                log_min_chain(&p, &format!("{name} {ty}"));
            }
        }
    }
    if width <= 0 || height <= 0 {
        eprintln!("shot {name}: window has no size yet");
        return false;
    }
    let paintable = gtk::WidgetPaintable::new(Some(w));
    let snap = gtk::Snapshot::new();
    paintable.snapshot(&snap, width as f64, height as f64);
    let Some(node) = snap.to_node() else {
        return false;
    };
    let Some(native) = w.native() else { return false };
    let Some(renderer) = native.renderer() else {
        eprintln!("shot {name}: no renderer");
        return false;
    };
    let tex = renderer.render_texture(&node, None);
    let path = format!("{dir}/{name}.png");
    if tex.save_to_png(&path).is_ok() {
        println!("shot: {path}");
        return true;
    }
    false
}

/// `STEREO_SHOTS_MEASURE=1`: log the chain of widgets that decides the window's minimum width (at each level the child
/// with the largest minimum), so a too-wide minimum can be traced to the widget that causes it.
fn log_min_chain(w: &gtk::Widget, name: &str) {
    let mut line = format!("measure {name}: ");
    let mut cur = w.clone();
    for _ in 0..40 {
        let (min, _, _, _) = cur.measure(gtk::Orientation::Horizontal, -1);
        let classes: Vec<String> = cur.css_classes().iter().map(|c| c.to_string()).collect();
        line.push_str(&format!("{}[{}]{}={} > ", cur.type_().name(), cur.widget_name(), classes.join("."), min));
        let mut best: Option<(i32, gtk::Widget)> = None;
        let mut c = cur.first_child();
        while let Some(ch) = c {
            if ch.is_visible() {
                let m = ch.measure(gtk::Orientation::Horizontal, -1).0;
                if best.as_ref().map_or(true, |(b, _)| m > *b) {
                    best = Some((m, ch.clone()));
                }
            }
            c = ch.next_sibling();
        }
        match best {
            Some((_, ch)) => cur = ch,
            None => break,
        }
    }
    eprintln!("{line}");
}

/// PNG of an open popover (it is its own surface, so the window shot does not contain it).
fn save_popover(pop: &gtk::Popover, dir: &str, name: &str) {
    let (w, h) = (pop.width(), pop.height());
    if w <= 0 || h <= 0 {
        return eprintln!("shot {name}: popover has no size");
    }
    let snap = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(pop)).snapshot(&snap, w as f64, h as f64);
    let (Some(node), Some(native)) = (snap.to_node(), pop.native()) else { return };
    let Some(renderer) = native.renderer() else { return };
    let path = format!("{dir}/{name}.png");
    if renderer.render_texture(&node, None).save_to_png(&path).is_ok() {
        println!("shot: {path}");
    }
}

/// A freshly invalidated window sometimes snapshots empty on Broadway; redraw and retry.
fn save_retry(app: Rc<App>, dir: String, name: &'static str, tries: u32) {
    if save(&app, &dir, name) {
        return;
    }
    if tries == 0 {
        eprintln!("shot {name}: empty render node");
        return;
    }
    app.window.queue_draw();
    glib::timeout_add_local_once(Duration::from_millis(300), move || save_retry(app, dir, name, tries - 1));
}

/// Show Library tab `tab`, then (if given) switch its mapped mode toggle (`ui/library.rs`) to `mode`.
fn library_tab(app: &Rc<App>, tab: &'static str, mode: Option<&'static str>) {
    shell::select(app, "library");
    if let Some(sh) = app.shell() {
        sh.tabs.set_active_name(Some(tab));
    }
    let Some(mode) = mode else { return };
    fn find(w: &gtk::Widget) -> Option<adw::ToggleGroup> {
        if let Some(g) = w.downcast_ref::<adw::ToggleGroup>() {
            if w.is_mapped() && g.toggle_by_name("grid").is_some() || g.toggle_by_name("cards").is_some() {
                if w.is_mapped() {
                    return Some(g.clone());
                }
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(g) = find(&ch) {
                return Some(g);
            }
            c = ch.next_sibling();
        }
        None
    }
    let app = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(1200), move || {
        let win: gtk::Widget = app.window.clone().upcast();
        match find(&win) {
            Some(g) => g.set_active_name(Some(mode)),
            None => eprintln!("library_tab: no mode toggle for {mode}"),
        }
    });
}

/// Select the first mapped check/radio button whose own text or title label is `text`.
fn click_check(_app: &Rc<App>, text: &str) {
    fn has_text(w: &gtk::Widget, text: &str) -> bool {
        if let Some(l) = w.downcast_ref::<gtk::Label>() {
            return l.text() == text;
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if has_text(&ch, text) {
                return true;
            }
            c = ch.next_sibling();
        }
        false
    }
    fn find(w: &gtk::Widget, text: &str) -> Option<gtk::CheckButton> {
        if let Some(b) = w.downcast_ref::<gtk::CheckButton>() {
            if w.is_mapped() && b.child().is_some_and(|c| has_text(&c, text)) {
                return Some(b.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(b) = find(&ch, text) {
                return Some(b);
            }
            c = ch.next_sibling();
        }
        None
    }
    // The dialog is its own top-level layer: look in every toplevel.
    for t in gtk::Window::list_toplevels() {
        if let Some(b) = find(&t.upcast(), text) {
            b.set_active(true);
            return;
        }
    }
    eprintln!("shot: no check button {text:?}");
}

/// Expand the first mapped `adw::ExpanderRow` titled `title`.
fn expand_row(app: &Rc<App>, title: &str) {
    fn find(w: &gtk::Widget, title: &str) -> Option<adw::ExpanderRow> {
        if let Some(r) = w.downcast_ref::<adw::ExpanderRow>() {
            if r.title() == title {
                return Some(r.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(r) = find(&ch, title) {
                return Some(r);
            }
            c = ch.next_sibling();
        }
        None
    }
    let _ = app;
    for t in gtk::Window::list_toplevels() {
        if let Some(r) = find(&t.upcast(), title) {
            r.set_expanded(true);
            return;
        }
    }
    eprintln!("shot: no expander {title:?}");
}

/// Close the open add dialog (its Cancel button).
fn close_dialog(app: &Rc<App>) {
    click_button(app, "Cancel");
}

/// Click the first mapped button whose label or tooltip is `text` (drives the AI playlist flow in shots).
fn click_button(app: &Rc<App>, text: &str) {
    fn find(w: &gtk::Widget, text: &str) -> Option<gtk::Button> {
        if let Some(b) = w.downcast_ref::<gtk::Button>() {
            let label = b.label().map(|l| l.to_string()).or_else(|| b.child().and_then(|c| c.downcast::<adw::ButtonContent>().ok()).map(|c| c.label().to_string()));
            if w.is_mapped() && (label.as_deref() == Some(text) || b.tooltip_text().as_deref() == Some(text)) {
                return Some(b.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(b) = find(&ch, text) {
                return Some(b);
            }
            c = ch.next_sibling();
        }
        None
    }
    let win: gtk::Widget = app.window.clone().upcast();
    match find(&win, text) {
        Some(b) => b.emit_clicked(),
        None => eprintln!("shot: no button {text:?}"),
    }
}


/// `STEREO_SHOTS_SWEEP=1`: resize the window from 1920 down to 360 in 20 px steps and log the size class at each, to
/// check the class sequence never goes back up (and that `apply_layout` follows live resizes).
fn sweep(app: &Rc<App>) {
    let h = app.window.height().max(480);
    {
        let n = Rc::new(std::cell::Cell::new(0));
        let n2 = n.clone();
        app.window.connect_default_width_notify(move |_| n2.set(n2.get() + 1));
        glib::timeout_add_local(Duration::from_millis(4000), move || {
            println!("sweep: default-width notified {} times so far", n.get());
            glib::ControlFlow::Continue
        });
    }
    let w = Rc::new(std::cell::Cell::new(1920));
    let app = app.clone();
    glib::timeout_add_local(Duration::from_millis(900), move || {
        let cur = w.get();
        if cur < 360 {
            println!("sweep: done");
            let win = app.window.clone();
            glib::timeout_add_local_once(Duration::from_millis(500), move || win.close());
            return glib::ControlFlow::Break;
        }
        app.window.set_default_size(cur, h);
        w.set(cur - 20);
        let app2 = app.clone();
        glib::timeout_add_local_once(Duration::from_millis(600), move || {
            let sh = app2.shell();
            let panel = sh.as_ref().map(|s| (s.panel_split.min_sidebar_width() as i32, s.panel_split.shows_sidebar())).unwrap_or((0, false));
            let pw = sh.as_ref().map(|s| s.panel.widget.width()).unwrap_or(0);
            println!("sweep: asked {cur} got {} class {:?} panel {:?} panel-widget {pw}", app2.window.width(), shell::current_class(), panel);
        });
        glib::ControlFlow::Continue
    });
}

/// First mapped list or grid view under `w` that has a multi-selection model.
fn find_selectable(w: &gtk::Widget) -> Option<gtk::MultiSelection> {
    let model = if let Some(v) = w.downcast_ref::<gtk::GridView>() {
        v.model()
    } else if let Some(v) = w.downcast_ref::<gtk::ListView>() {
        v.model()
    } else if let Some(v) = w.downcast_ref::<gtk::ColumnView>() {
        v.model()
    } else {
        None
    };
    if let Some(sel) = model.and_then(|m| m.downcast::<gtk::MultiSelection>().ok()) {
        if w.is_mapped() && sel.n_items() > 0 {
            return Some(sel);
        }
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        if let Some(s) = find_selectable(&ch) {
            return Some(s);
        }
        c = ch.next_sibling();
    }
    None
}

/// After `delay_ms` (the page has loaded), select rows `from..from+n` of the first visible list, as a Shift+click range
/// does, then add the one `extra` positions as Ctrl+clicks do.
fn select_later(app: &Rc<App>, delay_ms: u64, n: u32, extra: &'static [u32]) {
    let app = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(delay_ms), move || {
        let win: gtk::Widget = app.window.clone().upcast();
        match find_selectable(&win) {
            Some(sel) => {
                sel.select_range(0, n, true);
                for p in extra {
                    sel.select_item(*p, false);
                }
                println!("selected {} of {}", sel.selection().size(), sel.n_items());
            }
            None => eprintln!("select: no list found"),
        }
    });
}

/// After `delay_ms`, open the first mapped menu button whose css class or tooltip matches.
fn open_menu_later(app: &Rc<App>, delay_ms: u64, class: &'static str, tooltip: &'static str) {
    fn find(w: &gtk::Widget, class: &str, tip: &str) -> Option<gtk::MenuButton> {
        if let Some(mb) = w.downcast_ref::<gtk::MenuButton>() {
            if w.is_mapped() && (w.has_css_class(class) || (class.is_empty() && mb.tooltip_text().as_deref() == Some(tip))) {
                return Some(mb.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(m) = find(&ch, class, tip) {
                return Some(m);
            }
            c = ch.next_sibling();
        }
        None
    }
    let app = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(delay_ms), move || {
        let win: gtk::Widget = app.window.clone().upcast();
        match find(&win, class, tooltip) {
            Some(mb) => {
                mb.popup();
                // STEREO_SHOTS_POPOVER=<name> also saves the open menu itself as <name>.png.
                if let (Ok(name), Ok(dir), Some(pop)) = (std::env::var("STEREO_SHOTS_POPOVER"), std::env::var("STEREO_SHOTS"), mb.popover()) {
                    glib::timeout_add_local_once(Duration::from_millis(500), move || save_popover(&pop, &dir, &name));
                }
            }
            None => eprintln!("menu: no button found"),
        }
    });
}

/// Scrolls the Stats page (the scrolled window around its body) to `frac` of its length.
fn switch_row(w: &gtk::Widget, title: &str) -> Option<adw::SwitchRow> {
    if let Some(r) = w.downcast_ref::<adw::SwitchRow>().filter(|r| r.title() == title) {
        return Some(r.clone());
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(r) = switch_row(&x, title) {
            return Some(r);
        }
        c = x.next_sibling();
    }
    None
}

fn scroll_stats(app: &Rc<App>, frac: f64) {
    fn find(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
        if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>() {
            let mut inner = sw.child();
            if let Some(vp) = inner.as_ref().and_then(|c| c.downcast_ref::<gtk::Viewport>()) {
                inner = vp.child();
            }
            if inner.is_some_and(|c| c.has_css_class("stats-body")) && w.is_mapped() {
                return Some(sw.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(s) = find(&ch) {
                return Some(s);
            }
            c = ch.next_sibling();
        }
        None
    }
    let win: gtk::Widget = app.window.clone().upcast();
    match find(&win) {
        Some(sw) => {
            let adj = sw.vadjustment();
            adj.set_value((adj.upper() - adj.page_size()) * frac);
        }
        None => eprintln!("scroll: no stats page found"),
    }
}

/// After `delay_ms`, scroll the first button with this tooltip into view and focus it.
/// Open the "..." menu of the tile whose tooltip is `tooltip`; with `choose`, press that menu entry as well.
fn more_menu(app: &Rc<App>, tooltip: &str, choose: Option<&str>) {
    fn find(w: &gtk::Widget, tip: &str) -> Option<gtk::MenuButton> {
        if let Some(b) = w.downcast_ref::<gtk::MenuButton>() {
            if b.tooltip_text().as_deref() == Some(tip) && w.is_mapped() {
                return Some(b.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(b) = find(&ch, tip) {
                return Some(b);
            }
            c = ch.next_sibling();
        }
        None
    }
    fn entry(w: &gtk::Widget, text: &str) -> Option<gtk::Button> {
        if let Some(b) = w.downcast_ref::<gtk::Button>() {
            if b.label().as_deref() == Some(text) {
                return Some(b.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(b) = entry(&ch, text) {
                return Some(b);
            }
            c = ch.next_sibling();
        }
        None
    }
    let win: gtk::Widget = app.window.clone().upcast();
    if let Some(mb) = find(&win, tooltip) {
        mb.popup();
        if let Some(text) = choose {
            let text = text.to_string();
            glib::timeout_add_local_once(Duration::from_millis(300), move || {
                if let Some(b) = mb.popover().and_then(|p| p.child()).and_then(|c| entry(&c, &text)) {
                    b.emit_clicked();
                }
            });
        }
    }
}

fn focus_later(app: &Rc<App>, delay_ms: u64, tooltip: &'static str) {
    fn find(w: &gtk::Widget, tip: &str) -> Option<gtk::Button> {
        if let Some(b) = w.downcast_ref::<gtk::Button>() {
            if b.tooltip_text().as_deref() == Some(tip) {
                return Some(b.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(b) = find(&ch, tip) {
                return Some(b);
            }
            c = ch.next_sibling();
        }
        None
    }
    let app = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(delay_ms), move || {
        let win: gtk::Widget = app.window.clone().upcast();
        match find(&win, tooltip) {
            Some(b) => {
                // The nearest ancestor that scrolls vertically: put the button near its top.
                let mut up = b.parent();
                while let Some(w) = up {
                    if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>().filter(|s| s.vscrollbar_policy() != gtk::PolicyType::Never) {
                        if let (Some(child), true) = (sw.child(), true) {
                            if let Some(r) = b.compute_bounds(&child) {
                                let adj = sw.vadjustment();
                                adj.set_value((r.y() as f64 - 120.0).clamp(0.0, (adj.upper() - adj.page_size()).max(0.0)));
                            }
                        }
                        break;
                    }
                    up = w.parent();
                }
                b.grab_focus();
            }
            None => eprintln!("focus: no button {tooltip:?}"),
        }
    });
}

/// Opens the range picker of the Stats page: the popover from the calendar chip, or (mobile) the bottom sheet.
fn open_picker_later(app: &Rc<App>, delay_ms: u64) {
    fn find(w: &gtk::Widget) -> Option<gtk::Widget> {
        if w.is_mapped() && w.has_css_class("cal-chip") && w.is_visible() && (w.is::<gtk::MenuButton>() || w.is::<gtk::Button>()) {
            return Some(w.clone());
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(s) = find(&ch) {
                return Some(s);
            }
            c = ch.next_sibling();
        }
        None
    }
    let app = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(delay_ms), move || {
        let win: gtk::Widget = app.window.clone().upcast();
        match find(&win) {
            Some(w) => {
                if let Some(mb) = w.downcast_ref::<gtk::MenuButton>() {
                    mb.popup();
                } else if let Some(b) = w.downcast_ref::<gtk::Button>() {
                    b.emit_clicked();
                }
            }
            None => eprintln!("picker: no calendar chip found"),
        }
    });
}

fn wide_children(w: &gtk::Widget, limit: i32, depth: usize) {
    let (min, nat, _, _) = w.measure(gtk::Orientation::Horizontal, -1);
    let min = min.max(if std::env::var("STEREO_LOG_MINW").as_deref() == Ok("nat") { nat } else { 0 });
    if min > limit || w.width() > limit {
        eprintln!("minw: {}{} {} min {min} (alloc {})", " ".repeat(depth), w.type_().name(), w.css_classes().join("."), w.width());
    }
    if depth < 40 {
        let mut c = w.first_child();
        while let Some(ch) = c {
            wide_children(&ch, limit, depth + 1);
            c = ch.next_sibling();
        }
    }
}

/// `STEREO_TEST_SPACE=1`: focus a button, a list row, a slider and the search field, and print what Space would do.
fn space_probe(app: &Rc<App>) {
    fn find(w: &gtk::Widget, pred: &dyn Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
        if pred(w) && w.is_mapped() && w.is_focusable() {
            return Some(w.clone());
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(f) = find(&ch, pred) {
                return Some(f);
            }
            c = ch.next_sibling();
        }
        None
    }
    let win: gtk::Widget = app.window.clone().upcast();
    let cases: Vec<(&str, Box<dyn Fn(&gtk::Widget) -> bool>)> = vec![
        ("button", Box::new(|w| w.is::<gtk::Button>() || w.is::<gtk::ToggleButton>())),
        ("list row", Box::new(|w| w.type_().name() == "GtkGridViewChild" || w.type_().name() == "GtkListItemWidget" || w.is::<gtk::ListBoxRow>())),
        ("slider", Box::new(|w| w.is::<gtk::DrawingArea>())),
        ("search field", Box::new(|w| w.is::<gtk::SearchEntry>() || w.is::<gtk::Text>())),
    ];
    for (name, pred) in cases {
        match find(&win, &*pred) {
            Some(w) => {
                w.grab_focus();
                let f = gtk::prelude::GtkWindowExt::focus(&app.window);
                eprintln!("space: {name}: focused {} -> Space {}", f.as_ref().map(|f| f.type_().name().to_string()).unwrap_or_default(),
                    if super::prefs::focus_is_text(f) { "passes through (types a space)" } else { "toggles playback" });
            }
            None => eprintln!("space: {name}: no focusable widget found"),
        }
    }
}

/// Click-swallowing check: every full-size child added with `add_overlay` takes all clicks unless it can't be targeted
/// while hidden or closed (0.7.1 shipped that bug). Clicks can't be injected headless, so print, for each overlay child
/// of each `GtkOverlay`, whether it could receive a click right now: visible, mapped, `can_target`, and its size.
fn overlay_probe(app: &Rc<App>, label: &str) {
    fn walk(w: &gtk::Widget, win: (i32, i32), rows: &mut Vec<String>, bad: &mut u32) {
        if let Some(o) = w.downcast_ref::<gtk::Overlay>() {
            let main = o.child();
            let mut c = o.first_child();
            while let Some(ch) = c {
                if Some(&ch) != main.as_ref() {
                    let full = ch.width() * 10 >= win.0 * 8 && ch.height() * 10 >= win.1 * 8;
                    let targetable = ch.is_visible() && ch.is_mapped() && ch.can_target() && ch.width() > 0;
                    if full && targetable {
                        *bad += 1;
                    }
                    rows.push(format!(
                        "  overlay child {} .{} {}x{} visible={} mapped={} can_target={} -> {}",
                        ch.type_().name(), ch.css_classes().join("."), ch.width(), ch.height(), ch.is_visible(), ch.is_mapped(), ch.can_target(),
                        if targetable { if full { "TARGETABLE, full size" } else { "targetable, small" } } else { "not targetable" }
                    ));
                }
                c = ch.next_sibling();
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            walk(&ch, win, rows, bad);
            c = ch.next_sibling();
        }
    }
    let win: gtk::Widget = app.window.clone().upcast();
    let (mut rows, mut bad) = (Vec::new(), 0);
    walk(&win, (app.window.width(), app.window.height()), &mut rows, &mut bad);
    let rail = app.shell().map(|s| s.rail_width()).unwrap_or(0);
    println!("overlays ({label}): class {:?} window {}x{} rail-width {rail}", shell::current_class(), app.window.width(), app.window.height());
    for r in rows {
        println!("{r}");
    }
    println!("overlays ({label}): {bad} full-size overlay(s) targetable (must be 0 when closed; 1 = the Now Playing screen when open)");
}


/// One line describing where the user is: every page on the content stack (tag/title), the sidebar section and the
/// Library tab. Used by the navigation sweep.
fn nav_state(app: &Rc<App>) -> String {
    let Some(sh) = app.shell() else { return "no shell".into() };
    let stack = sh.content_nav.navigation_stack();
    let pages: Vec<String> = (0..stack.n_items())
        .filter_map(|i| stack.item(i).and_then(|o| o.downcast::<adw::NavigationPage>().ok()))
        .map(|p| format!("{}:{}", p.tag().map(|t| t.to_string()).unwrap_or_else(|| "-".into()), p.title()))
        .collect();
    let sel = sh.list.selected_row().map(|r| sh.keys[r.index() as usize]).unwrap_or("?");
    let fwd = sh.forward.borrow().len();
    format!(
        "stack=[{}] section={sel} tab={} forward={fwd}",
        pages.join(" > "),
        sh.tabs.active_name().map(|n| n.to_string()).unwrap_or_default()
    )
}

/// `STEREO_NAV_SWEEP=artist|album|search|home-artist`: open a page, then resize 1440 down to 360 and back up across
/// every size-class boundary, printing the navigation state after each step. The state must never change.
fn nav_sweep(app: &Rc<App>, mode: String) {
    let app = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(5000), move || {
        let a = app.clone();
        {
            // Something is playing, as in real use (the panel has a queue).
            let c = a.client();
            let a2 = a.clone();
            glib::spawn_future_local(async move {
                let r = crate::rt::net(async move {
                    let l = c.get_album_list("alphabeticalByName", 1, 0, None).await?;
                    c.get_album(&l[0].id).await
                })
                .await;
                if let Ok(al) = r {
                    a2.player.play_tracks(super::pages::tracks_of(&al), 1, Source::Other);
                }
            });
        }
        match mode.as_str() {
            "search" => {
                shell::select(&a, "search");
                if let Some(sh) = a.shell() {
                    sh.search_entry.set_text("a");
                }
            }
            "home-artist" => {
                shell::select(&a, "home");
                a.go_artist("ar-1");
            }
            _ => {
                shell::select(&a, "library");
                if std::env::var("STEREO_NAV_FOCUS").is_ok() {
                    if let Some(sh) = a.shell() {
                        if let Some(r) = sh.list.row_at_index(1) {
                            r.grab_focus();
                        }
                    }
                }
                if let Some(sh) = a.shell() {
                    sh.tabs.set_active_name(Some("artists"));
                }
                if mode == "album" {
                    let c = a.client();
                    let a2 = a.clone();
                    glib::spawn_future_local(async move {
                        if let Ok(list) = crate::rt::net(async move { c.get_album_list("alphabeticalByName", 1, 0, None).await }).await {
                            if let Some(al) = list.first() {
                                a2.go_album(&al.id);
                            }
                        }
                    });
                } else {
                    a.go_artist("ar-1");
                }
            }
        }
        let widths: Vec<i32> = [1440, 1361, 1360, 1359, 1200, 1041, 1040, 1039, 900, 721, 720, 719, 600, 481, 480, 479, 400, 360]
            .iter()
            .copied()
            .chain([479, 480, 481, 719, 720, 721, 1039, 1040, 1041, 1359, 1360, 1361, 1440])
            .collect();
        let widths: Vec<i32> = match std::env::var("STEREO_NAV_WIDTHS") {
            Ok(v) if !v.is_empty() => v.split(',').filter_map(|x| x.parse().ok()).collect(),
            _ => widths,
        };
        let h = a.window.height().max(600);
        let shots = std::env::var("STEREO_NAV_SHOTS").ok();
        let idx = Rc::new(std::cell::Cell::new(0usize));
        let first = Rc::new(std::cell::RefCell::new(None::<String>));
        let bad = Rc::new(std::cell::Cell::new(0u32));
        glib::timeout_add_local_once(Duration::from_millis(3000), move || {
            println!("navsweep[{mode}]: start {}", nav_state(&a));
            glib::timeout_add_local(Duration::from_millis(1500), move || {
                let i = idx.get();
                if i >= widths.len() {
                    println!("navsweep[{mode}]: done, {} step(s) differed from the start state", bad.get());
                    let w = a.window.clone();
                    glib::timeout_add_local_once(Duration::from_millis(500), move || w.close());
                    return glib::ControlFlow::Break;
                }
                let w = widths[i];
                idx.set(i + 1);
                a.window.set_default_size(w, h);
                let (a2, first, bad, mode, shots) = (a.clone(), first.clone(), bad.clone(), mode.clone(), shots.clone());
                glib::timeout_add_local_once(Duration::from_millis(900), move || {
                    let st = nav_state(&a2);
                    let start = first.borrow().clone();
                    let same = start.as_ref().map(|s| *s == st).unwrap_or(true);
                    if start.is_none() {
                        *first.borrow_mut() = Some(st.clone());
                    }
                    if !same {
                        bad.set(bad.get() + 1);
                    }
                    println!("navsweep[{mode}]: asked {w} got {} class {:?} {} {st}", a2.window.width(), shell::current_class(), if same { "same" } else { "CHANGED" });
                    if let Some(dir) = shots {
                        if [1200, 900, 600, 400].contains(&w) {
                            save_retry(a2, dir, Box::leak(format!("artist-{w}").into_boxed_str()), 4);
                        }
                    }
                });
                glib::ControlFlow::Continue
            });
        });
    });
}

/// Lyrics screenshots: play song number `idx` (0-based) of the first album, open the Lyrics view in the panel and, once
/// the song is loaded, seek to `seek_s`.
fn lyrics_shot(a: &Rc<App>, idx: usize, seek_s: u64) {
    let c = a.client();
    let a = a.clone();
    glib::spawn_future_local(async move {
        let r = crate::rt::net(async move {
            let l = c.get_album_list("alphabeticalByName", 1, 0, None).await?;
            c.get_album(&l[0].id).await
        })
        .await;
        if let Ok(al) = r {
            a.player.play_tracks(super::pages::tracks_of(&al), idx, Source::Other);
        }
        shell::select(&a, "library");
        shell::set_panel(&a, true);
        if let Some(sh) = a.shell() {
            sh.panel.set_lyrics(true);
        }
        let a2 = a.clone();
        glib::timeout_add_local_once(Duration::from_millis(1200), move || {
            if seek_s > 0 {
                a2.player.seek_ms(seek_s * 1000);
            }
        });
    });
}

pub fn maybe_start(app: &Rc<App>) {
    if let Ok(mode) = std::env::var("STEREO_NAV_SWEEP") {
        nav_sweep(app, mode);
        return;
    }
    if std::env::var("STEREO_TEST_SPACE").is_ok() {
        let app2 = app.clone();
        glib::timeout_add_local(Duration::from_millis(4000), move || {
            space_probe(&app2);
            super::shell::focus_search(&app2);
            let app3 = app2.clone();
            glib::timeout_add_local_once(Duration::from_millis(800), move || space_probe(&app3));
            glib::ControlFlow::Break
        });
    }
    if std::env::var("STEREO_LOG_MINW").is_ok() {
        let app2 = app.clone();
        glib::timeout_add_local(Duration::from_millis(5200), move || {
            let m = app2.window.measure(gtk::Orientation::Horizontal, -1);
            eprintln!("minw: window measure {:?} width {} default {:?}", m, app2.window.width(), app2.window.default_size());
            wide_children(app2.window.upcast_ref(), 361, 0);
            glib::ControlFlow::Continue
        });
    }
    if std::env::var("STEREO_SHOTS_SWEEP").is_ok() {
        sweep(app);
        return;
    }
    let Ok(dir) = std::env::var("STEREO_SHOTS") else { return };
    if dir.is_empty() || std::env::var("STEREO_SHOTS_WALK").as_deref() == Ok("0") {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    let app = app.clone();
    #[allow(clippy::type_complexity)]
    let steps: Vec<(&'static str, Box<dyn Fn(&Rc<App>)>)> = vec![
        ("01-library-grid", Box::new(|a| {
            // Something is playing, so the now-playing panel and the "Playing" tile have content.
            let c = a.client();
            let a = a.clone();
            glib::spawn_future_local(async move {
                let r = crate::rt::net(async move {
                    let l = c.get_album_list("alphabeticalByName", 1, 0, None).await?;
                    c.get_album(&l[0].id).await
                })
                .await;
                if let Ok(al) = r {
                    // STEREO_SHOTS_SOURCE=album|other|playlist|mix|search|radio picks the "Playing from" source.
                    let src = match std::env::var("STEREO_SHOTS_SOURCE").as_deref() {
                        Ok("other") => Source::Other,
                        Ok("playlist") => Source::Playlist { id: "pl-1".into(), name: "Road trip, the long and winding one".into() },
                        Ok("mix") => Source::Mix { id: "rediscover".into(), name: "Rediscover".into() },
                        Ok("search") => Source::Search,
                        Ok("radio") => Source::Radio { name: "Stereo FM".into() },
                        _ => super::pages::album_source(&al),
                    };
                    a.player.play_tracks(super::pages::tracks_of(&al), 1, src);
                }
                shell::select(&a, "library");
                if let Some(sh) = a.shell() {
                    // STEREO_SHOTS_TAB picks the Library tab shown (default Artists).
                    sh.tabs.set_active_name(Some(&std::env::var("STEREO_SHOTS_TAB").unwrap_or_else(|_| "artists".into())));
                }
                if std::env::var("STEREO_SHOTS_MINI").is_ok() {
                    super::mini::open(&a);
                }
                // STEREO_SHOTS_PANEL=open|closed forces the panel (docked in Wide, an overlay or the full page below);
                // STEREO_SHOTS_NAV=open opens the drawer (Compact and below).
                match std::env::var("STEREO_SHOTS_PANEL").as_deref() {
                    Ok("open") => shell::set_panel(&a, true),
                    Ok("closed") => shell::set_panel(&a, false),
                    _ => {}
                }
                if std::env::var("STEREO_SHOTS_NAV").as_deref() == Ok("open") {
                    shell::set_drawer(&a, true);
                }
            });
        })),
        ("02-album", Box::new(|a| {
            // STEREO_SHOTS_SEEK=<seconds>: seek the playing track (exercises the transcoded-stream reload).
            if let Some(sec) = std::env::var("STEREO_SHOTS_SEEK").ok().and_then(|v| v.parse::<u64>().ok()) {
                a.player.seek_ms(sec * 1000);
            }
            let c = a.client();
            let a = a.clone();
            glib::spawn_future_local(async move {
                if let Ok(list) = crate::rt::net(async move { c.get_album_list("alphabeticalByName", 1, 0, None).await }).await {
                    if let Some(al) = list.first() {
                        a.go_album(&al.id);
                    }
                }
            });
        })),
        ("10-search", Box::new(|a| {
            shell::select(a, "search");
            if let Some(sh) = a.shell() {
                sh.search_entry.set_text("a");
            }
        })),
        // 11/12: close the panel (what Esc and the chevron do), then open it again (the mini bar tap); for the full-screen
        // Now Playing's slide-up and the page behind it.
        ("11-panel-closed", Box::new(|a| shell::set_panel(a, false))),
        ("13-overlays-closed", Box::new(|a| overlay_probe(a, "closed"))),
        ("12-panel-reopened", Box::new(|a| shell::open_panel(a))),
        ("14-overlays-open", Box::new(|a| overlay_probe(a, "open"))),
        ("03-home", Box::new(|a| shell::select(a, "home"))),
        // 15/16: the Mixes page and one mix (Rediscover), pushed over Home.
        ("15-mixes", Box::new(|a| {
            shell::select(a, "home");
            a.go_mixes();
        })),
        ("16-mix", Box::new(|a| a.go_mix(&std::env::var("STEREO_SHOTS_MIX").unwrap_or_else(|_| "rediscover".into())))),
        ("04-playlists", Box::new(|a| shell::select(a, "playlists"))),
        ("05-radio", Box::new(|a| shell::select(a, "radio"))),
        ("07-artists", Box::new(|a| {
            shell::select(a, "library");
            if let Some(sh) = a.shell.borrow().as_ref() {
                sh.tabs.set_active_name(Some("artists"));
            }
        })),
        ("08-artist", Box::new(|a| a.go_artist("ar-1"))),
        ("09-playlist", Box::new(|a| a.go_playlist("pl-1"))),
        // 20-26: the selection model. A range plus one Ctrl+click picked (the bar shows the count), and the artist menus.
        ("20-sel-albums", Box::new(|a| {
            shell::select(a, "library");
            if let Some(sh) = a.shell() {
                sh.tabs.set_active_name(Some("albums"));
            }
            select_later(a, 1800, 3, &[5]);
        })),
        ("21-sel-artists", Box::new(|a| {
            shell::select(a, "library");
            if let Some(sh) = a.shell() {
                sh.tabs.set_active_name(Some("artists"));
            }
            select_later(a, 1800, 2, &[]);
        })),
        ("22-sel-songs", Box::new(|a| {
            shell::select(a, "library");
            if let Some(sh) = a.shell() {
                sh.tabs.set_active_name(Some("songs"));
            }
            select_later(a, 1800, 4, &[]);
        })),
        ("23-artist-page-menu", Box::new(|a| {
            a.go_artist("ar-1");
            open_menu_later(a, 1500, "", "More");
        })),
        ("24-artist-tile-menu", Box::new(|a| {
            shell::select(a, "library");
            if let Some(sh) = a.shell() {
                sh.tabs.set_active_name(Some("artists"));
            }
            open_menu_later(a, 1800, "tile-menu", "");
        })),
        ("25-playlist-sel", Box::new(|a| {
            a.go_playlist("pl-1");
            select_later(a, 1800, 2, &[]);
        })),
        ("26-album-menu", Box::new(|a| {
            a.go_album("al-2");
            open_menu_later(a, 1500, "", "More");
        })),
        ("27-mix", Box::new(|a| a.go_mix(&std::env::var("STEREO_SHOTS_MIX").unwrap_or_else(|_| "rediscover".into())))),
        ("28-search-songs", Box::new(|a| {
            shell::select(a, "search");
            if let Some(sh) = a.shell() {
                sh.search_entry.set_text("night");
            }
        })),
        // 56-59: Start radio (Linux 0.14; needs STEREO_RADIO_URL on the mock). 56 an artist's "…" menu, 57 a station started from
        // the artist (Now Playing says "PLAYING FROM RADIO / The Killers Radio"), 58 the quiet 404 toast, 59 the playlist menu.
        ("56-artist-menu-radio", Box::new(|a| {
            a.go_artist("ar-1");
            open_menu_later(a, 1500, "", "More");
        })),
        ("57-radio-station-started", Box::new(|a| {
            if let Some(r) = a.radio.borrow().clone() {
                r.start_seeded(crate::radio_api::SeedKind::Artist, "ar-1".into());
            }
            shell::set_panel(a, true);
        })),
        ("58-radio-nothing-toast", Box::new(|a| {
            if let Some(r) = a.radio.borrow().clone() {
                r.start_seeded(crate::radio_api::SeedKind::Album, "al-none".into());
            }
        })),
        ("59-playlist-menu-radio", Box::new(|a| {
            a.go_playlist("pl-1");
            open_menu_later(a, 1500, "", "More");
        })),
        // 30-41: Stats and Wrapped. STEREO_SHOTS_RANGE picks the range ("30d", "2026-11", ...); the mock's variant
        // (MOCK_STATS=big|early|none) decides what the service says.
        ("30-stats", Box::new(|a| {
            super::wrapped::close_current();
            shell::select(a, "home");
            if let Some(r) = std::env::var("STEREO_SHOTS_RANGE").ok().and_then(|s| crate::stats_model::Range::from_stored(&s)) {
                super::stats::set_range(a, r);
            }
            super::stats::open(a);
        })),
        ("31-stats-scrolled", Box::new(|a| scroll_stats(a, 0.45))),
        ("32-stats-bottom", Box::new(|a| scroll_stats(a, 1.0))),
        ("33-top-list", Box::new(|a| {
            let r = std::env::var("STEREO_SHOTS_RANGE").ok().and_then(|s| crate::stats_model::Range::from_stored(&s)).unwrap_or(crate::stats_model::Range::Month);
            a.push(&super::stats_top::top_page(a, "artists", r));
        })),
        ("34-picker", Box::new(|a| {
            super::wrapped::close_current();
            if let Some(sh) = a.shell() {
                while sh.content_nav.navigation_stack().n_items() > 1 {
                    sh.content_nav.pop();
                }
            }
            let a2 = a.clone();
            glib::timeout_add_local_once(Duration::from_millis(700), move || {
                super::stats::open(&a2);
                open_picker_later(&a2, 1200);
            });
        })),
        ("35-wrapped-opening", Box::new(|a| super::wrapped::open_period_at(a, "2026", 0))),
        ("36-wrapped-minutes", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 1) })),
        ("37-wrapped-artist", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 2) })),
        ("38-wrapped-genres", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 5) })),
        ("39-wrapped-clock", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 6) })),
        ("40-wrapped-summary", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 10) })),
        ("40a-wrapped-songs", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 3) })),
        ("40b-wrapped-albums", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 4) })),
        ("40c-wrapped-streaks", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 7) })),
        ("40d-wrapped-discoveries", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 8) })),
        ("40e-wrapped-how", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026", 9) })),
        ("40f-wrapped-month-minutes", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026-11", 0) })),
        ("40g-wrapped-month-artists", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026-11", 1) })),
        ("40h-wrapped-month-summary", Box::new(|a| { super::wrapped::close_current(); super::wrapped::open_period_at(a, "2026-11", 3) })),
        ("41-home-week", Box::new(|a| {
            super::wrapped::close_current();
            shell::select(a, "home");
        })),
        // 50-54: the Lyrics view. 50 synced from the server (mid-song), 51 plain from the server, 52 none anywhere,
        // 53 synced from LRCLIB (with the credit), 54 instrumental, 55 legacy getLyrics only.
        ("50-lyrics-synced", Box::new(|a| lyrics_shot(a, 1, 62))),
        ("50a-panel-upnext", Box::new(|a| {
            lyrics_shot(a, 1, 62);
            let a2 = a.clone();
            glib::timeout_add_local_once(Duration::from_millis(1500), move || {
                if let Some(sh) = a2.shell() {
                    sh.panel.set_lyrics(false);
                }
            });
        })),
        // 50b: the same, then a hand scroll: following pauses and the "Current line" pill shows.
        ("50b-lyrics-scrolled", Box::new(|a| {
            lyrics_shot(a, 1, 62);
            let a2 = a.clone();
            glib::timeout_add_local_once(Duration::from_millis(1800), move || {
                fn find(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
                    if w.has_css_class("lyrics-scroll") && w.is_mapped() {
                        return w.clone().downcast::<gtk::ScrolledWindow>().ok();
                    }
                    let mut c = w.first_child();
                    while let Some(ch) = c {
                        if let Some(f) = find(&ch) {
                            return Some(f);
                        }
                        c = ch.next_sibling();
                    }
                    None
                }
                if let Some(sw) = find(a2.window.upcast_ref()) {
                    let adj = sw.vadjustment();
                    adj.set_value((adj.value() + 160.0).min(adj.upper() - adj.page_size()));
                }
            });
        })),
        ("51-lyrics-plain", Box::new(|a| lyrics_shot(a, 0, 0))),
        ("52-lyrics-none", Box::new(|a| lyrics_shot(a, 5, 0))),
        ("53-lyrics-lrclib", Box::new(|a| lyrics_shot(a, 3, 40))),
        ("54-lyrics-instrumental", Box::new(|a| lyrics_shot(a, 4, 0))),
        ("55-lyrics-legacy", Box::new(|a| lyrics_shot(a, 2, 0))),
        // 60-65: AI playlists. 60 the Playlists page with its buttons, 61 the prompt screen, 62 the draft the mock builds
        // (Generate is clicked for real), 63 after removing the first song and moving the next one down, 64 after Save
        // (the new playlist opens), 65 Preferences with the custom endpoint. Needs STEREO_RADIO_URL on the mock.
        ("60-playlists-ai", Box::new(|a| shell::select(a, "playlists"))),
        ("61-ai-prompt", Box::new(|a| click_button(a, "New AI playlist"))),
        ("62-ai-draft", Box::new(|a| click_button(a, "Generate"))),
        ("63-ai-draft-edited", Box::new(|a| {
            click_button(a, "Remove");
            click_button(a, "Move down");
        })),
        ("64-ai-saved", Box::new(|a| click_button(a, "Save"))),
        ("65-prefs-ai-custom", Box::new(|a| {
            {
                let mut c = a.config.borrow_mut();
                c.ai_custom = true;
                c.ai_base_url = Some("https://llm.example/v1".into());
                c.ai_model = Some("example-model".into());
            }
            if let Some(g) = a.window.application() {
                g.activate_action("preferences", None);
            }
        })),
        // 66-69: Discover (needs STEREO_RADIO_URL on the mock). 66 Home with its Discover row, 67 the page (shelves and covers),
        // 68 after pressing the first Request (Requested; the mock records it), 69 after Refresh, 70 the album shelves with covers and the 502 toast. For the no-Lidarr state run
        // step 67 against a mock toggled with `GET /dev/discover?can_request=0` (the Request buttons are gone).
        ("66-home-discover", Box::new(|a| {
            shell::select(a, "home");
            focus_later(a, 1000, "Discover"); // scrolls Home down to the row
        })),
        ("67-discover", Box::new(|a| click_button(a, "Discover"))),
        ("68-discover-requested", Box::new(|a| click_button(a, "Request Copper Tide and the Lantern Keepers"))),
        ("69-discover-refreshed", Box::new(|a| click_button(a, "Refresh"))),
        // 70: scrolled down to the album shelves (covers from the mock); the failing request (mock mbid ffffffff) shows its toast.
        ("70-discover-albums-failed", Box::new(|a| {
            focus_later(a, 100, "Request Broken Request Demo");
            click_button(a, "Request Broken Request Demo");
        })),
        // 82-85: Not interested. 82 the "..." menu open on the first artist, 83 after choosing Not interested (the tile is gone and
        // the page says how many are hidden), 84 the Hidden suggestions list, 85 after Show again. Run 66,67 first (STEREO_SHOTS_STEPS=66,67,82,83,84,85).
        ("82-discover-menu", Box::new(|a| more_menu(a, "More options for Copper Tide and the Lantern Keepers", None))),
        ("83-discover-hidden-one", Box::new(|a| more_menu(a, "More options for Copper Tide and the Lantern Keepers", Some("Not interested")))),
        ("84-discover-hidden-list", Box::new(|a| click_button(a, "Hidden suggestions"))),
        ("85-discover-show-again", Box::new(|a| click_button(a, "Show Copper Tide and the Lantern Keepers again"))),
        // 86-97: Requests (run Home step 96 at STEREO_WINDOW_HEIGHT=1700 so its row fits; needs the mock radio: STEREO_RADIO_URL + STEREO_MOCK_LIDARR, see linux/dev/run_radio_mock.py;
        // STEREO_SHOTS_STEPS=86,87,...,97). 86 Search with "Not in your library", 87 an artist preview, 88 the add dialog for one album,
        // 89 its More options, 90-93 a second artist: search, preview, add dialog, Pick albums; 94 the Requests page, 95 after
        // /dev/finish completed a download, 96 Home with its Requests row, 97 the Ready tab.
        ("86-req-search", Box::new(|a| {
            shell::select(a, "search");
            if let Some(sh) = a.shell() {
                sh.search_entry.set_text("harbour");
            }
        })),
        ("87-req-artist", Box::new(|a| click_button(a, "Open Harbour Static"))),
        ("88-req-add-album", Box::new(|a| click_button(a, "Add Low Tide Radio"))),
        ("89-req-add-more", Box::new(|a| expand_row(a, "More options"))),
        ("90-req-search-two", Box::new(|a| {
            close_dialog(a);
            shell::select(a, "search");
            if let Some(sh) = a.shell() {
                sh.search_entry.set_text("harbourmaster");
            }
        })),
        ("91-req-artist-two", Box::new(|a| click_button(a, "Open Harbourmaster"))),
        ("92-req-add-artist", Box::new(|a| click_button(a, "Add artist"))),
        ("93-req-add-pick", Box::new(|a| click_check(a, "Pick albums"))),
        ("94-req-page", Box::new(|a| {
            close_dialog(a);
            super::requests_page::open(a);
        })),
        ("95-req-finished", Box::new(|a| {
            let url = std::env::var("STEREO_MOCK_LIDARR").unwrap_or_else(|_| "http://127.0.0.1:4598".into());
            rt::spawn_bg(async move {
                let _ = reqwest::get(format!("{url}/dev/finish?album=salt_lines")).await;
            });
            let a = a.clone();
            glib::timeout_add_local_once(Duration::from_millis(1500), move || click_button(&a, "Refresh"));
        })),
        ("96-req-home", Box::new(|a| {
            shell::select(a, "home");
            focus_later(a, 2500, "Requests");
        })),
        ("97-req-ready", Box::new(|a| {
            super::requests_page::open(a);
            let a = a.clone();
            glib::timeout_add_local_once(Duration::from_millis(1500), move || click_button(&a, "Ready"));
        })),
        // 71-77: Library views (STEREO_SHOTS_STEPS=71,72,...; mock with MOCK_GENRE_MAP=1): grids, lists, genre cards, map.
        ("71-lib-artists-grid", Box::new(|a| library_tab(a, "artists", None))),
        ("72-lib-artists-list", Box::new(|a| library_tab(a, "artists", Some("list")))),
        ("73-lib-albums-grid", Box::new(|a| library_tab(a, "albums", None))),
        ("74-lib-albums-list", Box::new(|a| library_tab(a, "albums", Some("list")))),
        ("75-lib-genres-cards", Box::new(|a| library_tab(a, "genres", None))),
        ("76-lib-genres-map", Box::new(|a| library_tab(a, "genres", Some("map")))),
        ("77-lib-artists-back-to-grid", Box::new(|a| library_tab(a, "artists", Some("grid")))),
        // 78-80: deleting a playlist. 78 the Playlists grid, 79 after deleting "Pop-punk Sunday" (gone from the grid and the
        // sidebar at once, no reload), 80 after deleting "Gym", which the mock refuses (it comes back with a toast).
        ("78-pl-before", Box::new(|a| shell::select(a, "playlists"))),
        ("79-pl-deleted", Box::new(|a| playlists::delete_now(a, "pl-2".into(), false))),
        ("80-pl-delete-refused", Box::new(|a| playlists::delete_now(a, "pl-4".into(), false))),
        // 81: a cleaned genre page ("Blues" with its subgenres' albums); needs the Library opened first (75/76) so the server's
        // genres are in, and MOCK_GENRE_MAP=1. Without them it is the raw-tag page.
        ("81-genre-page", Box::new(|a| a.go_genre("Blues"))),
        ("06-preferences", Box::new(|a| {
            if let Some(g) = a.window.application() {
                g.activate_action("preferences", None);
            }
        })),
        // 98-99: switches "Include Spotify history" off with Preferences over a list opened from Stats (STEREO_SHOTS_STEPS=30,33,06,98,99).
        ("98-prefs-spotify-off", Box::new(|a| {
            if let Some(r) = switch_row(a.window.upcast_ref(), "Include Spotify history") {
                r.set_active(false);
            }
        })),
        ("99-stats-spotify-off", Box::new(|a| {
            a.root_nav.pop();
        })),
    ];
    // STEREO_SHOTS_STEPS=01,02 keeps only the steps whose name starts with one of the prefixes.
    let steps: Vec<_> = match std::env::var("STEREO_SHOTS_STEPS") {
        Ok(f) if !f.is_empty() => steps.into_iter().filter(|(n, _)| f.split(',').any(|p| n.starts_with(p))).collect(),
        _ => steps,
    };
    let steps = Rc::new(steps);
    let i = Rc::new(std::cell::Cell::new(0usize));
    glib::timeout_add_local(Duration::from_millis(5000), move || {
        let n = i.get();
        if n >= steps.len() {
            if std::env::var("STEREO_SHOTS_QUIT").is_ok() {
                let w = app.window.clone();
                glib::timeout_add_local_once(Duration::from_millis(1500), move || w.close());
            }
            return glib::ControlFlow::Break;
        }
        (steps[n].1)(&app);
        i.set(n + 1);
        // Let the page load and settle, then capture; retries stay well inside the 5 s step.
        let (app2, dir2, name) = (app.clone(), dir.clone(), steps[n].0);
        glib::timeout_add_local_once(Duration::from_millis(2500), move || {
            app2.window.queue_draw();
            save_retry(app2, dir2, name, 6);
        });
        glib::ControlFlow::Continue
    });
}

/// Screenshot of the sign-in page (only with `STEREO_SHOTS`).
pub fn login_shot(app: &Rc<App>, error: Option<&str>) {
    let Ok(dir) = std::env::var("STEREO_SHOTS") else { return };
    eprintln!("sign-in page shown (error: {error:?})");
    let _ = std::fs::create_dir_all(&dir);
    let app = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(1500), move || save_retry(app, dir, "00-login", 6));
}
