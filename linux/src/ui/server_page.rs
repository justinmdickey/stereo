//! The Server screen every server uses (docs/design.md, "Settings (both apps)"): a status line, the fields, one Connect button
//! that tests with what is typed and saves only when the test passes, one red line when it fails, and the destructive rows
//! (Sign out, Remove) at the bottom. The caller owns the test and the save, see `settings_logic::connect_then_save`.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use super::tokens;
use crate::settings_logic::Status;

pub enum FieldKind {
    Text,
    /// The field starts empty and never holds the saved secret; `saved` shows "Saved" while nothing is typed.
    /// Typing replaces it, leaving it empty keeps it.
    Secret { saved: bool },
    /// Shown as an info row (a signed-in username).
    ReadOnly,
}

pub struct Field {
    pub title: &'static str,
    pub text: String,
    pub kind: FieldKind,
}

/// What `build` hands back: the page, and a setter for the status line (the caller runs the one cheap probe when it opens).
pub struct ServerPage {
    pub page: adw::NavigationPage,
    pub set_status: Rc<dyn Fn(Status)>,
}

/// 8 px status dot with its setter: green connected, red can't connect, hollow ring not set, grey while checking.
pub fn status_dot(status: Status) -> (gtk::DrawingArea, Rc<dyn Fn(Status)>) {
    let area = gtk::DrawingArea::new();
    area.set_content_width(10);
    area.set_content_height(10);
    area.set_valign(gtk::Align::Center);
    let cell = Rc::new(Cell::new(status));
    set_dot(&area, cell.clone());
    let a = area.clone();
    (area, Rc::new(move |s| {
        cell.set(s);
        a.queue_draw();
    }))
}

fn set_dot(area: &gtk::DrawingArea, st: Rc<Cell<Status>>) {
    area.set_draw_func(move |_, cr, w, h| {
        let (cx, cy, r) = (w as f64 / 2.0, h as f64 / 2.0, 4.0);
        cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
        match st.get() {
            Status::Connected => {
                tokens::set(cr, crate::theme::palette().success);
                let _ = cr.fill();
            }
            Status::CantConnect => {
                tokens::set(cr, crate::theme::palette().error);
                let _ = cr.fill();
            }
            Status::Checking => {
                tokens::set(cr, tokens::muted());
                let _ = cr.fill();
            }
            Status::NotSet => {
                tokens::set(cr, tokens::track());
                cr.set_line_width(1.5);
                let _ = cr.stroke();
            }
        }
    });
}

/// `connect` gets the typed values (one per field, read-only ones included) and a `done` callback to call with the result.
#[allow(clippy::type_complexity)]
pub fn build(
    title: &str,
    status: Status,
    fields: Vec<Field>,
    connect_enabled: bool,
    connect: Rc<dyn Fn(Vec<String>, Box<dyn FnOnce(Result<(), String>)>)>,
    footer: Option<adw::PreferencesGroup>,
) -> ServerPage {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 12);
    col.set_margin_top(12);
    col.set_margin_bottom(24);
    col.set_margin_start(12);
    col.set_margin_end(12);

    // Status line: dot + words.
    let state = Rc::new(Cell::new(status));
    let (dot, set_dot_status) = status_dot(status);
    let line = gtk::Label::new(Some(status.line()));
    line.add_css_class("dim");
    let status_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    status_row.append(&dot);
    status_row.append(&line);
    col.append(&status_row);

    let group = adw::PreferencesGroup::new();
    let mut getters: Vec<Box<dyn Fn() -> String>> = Vec::new();
    let mut on_saved: Vec<Box<dyn Fn()>> = Vec::new();
    for f in fields {
        match f.kind {
            FieldKind::ReadOnly => {
                let r = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(f.title)).subtitle(gtk::glib::markup_escape_text(&f.text)).build();
                r.add_css_class("property");
                group.add(&r);
                let t = f.text.clone();
                getters.push(Box::new(move || t.clone()));
            }
            FieldKind::Text => {
                let e = adw::EntryRow::builder().title(f.title).build();
                e.set_text(&f.text);
                group.add(&e);
                getters.push(Box::new(move || e.text().to_string()));
            }
            FieldKind::Secret { saved } => {
                let e = adw::PasswordEntryRow::builder().title(f.title).build();
                let mark = gtk::Label::new(Some("Saved"));
                mark.add_css_class("dim");
                mark.set_visible(saved);
                e.add_suffix(&mark);
                let has = Rc::new(Cell::new(saved));
                e.connect_changed({
                    let has = has.clone();
                    move |e| mark.set_visible(has.get() && e.text().is_empty())
                });
                group.add(&e);
                // After a passing Connect the typed secret is the saved one: the field empties again.
                on_saved.push(Box::new({
                    let e = e.clone();
                    move || {
                        if !e.text().is_empty() {
                            has.set(true);
                            e.set_text("");
                        }
                    }
                }));
                getters.push(Box::new(move || e.text().to_string()));
            }
        }
    }
    col.append(&group);

    let btn = gtk::Button::with_label("Connect");
    btn.add_css_class("pill");
    btn.add_css_class("suggested-action");
    btn.set_halign(gtk::Align::Center);
    btn.set_sensitive(connect_enabled);
    col.append(&btn);
    let err = gtk::Label::builder().wrap(true).xalign(0.5).visible(false).build();
    err.add_css_class("error");
    col.append(&err);

    let set_status: Rc<dyn Fn(Status)> = {
        let (state, line) = (state.clone(), line.clone());
        Rc::new(move |s| {
            state.set(s);
            line.set_text(s.line());
            set_dot_status(s);
        })
    };

    let (getters, on_saved) = (Rc::new(getters), Rc::new(on_saved));
    btn.connect_clicked({
        let (btn, err, set_status, getters, connect, prev) = (btn.clone(), err.clone(), set_status.clone(), getters.clone(), connect.clone(), state.clone());
        move |_| {
            btn.set_sensitive(false);
            btn.set_label("Checking…");
            err.set_visible(false);
            let before = prev.get();
            set_status(Status::Checking);
            let values: Vec<String> = getters.iter().map(|g| g()).collect();
            let (btn, err, set_status, on_saved) = (btn.clone(), err.clone(), set_status.clone(), on_saved.clone());
            connect(
                values,
                Box::new(move |r| {
                    btn.set_sensitive(true);
                    btn.set_label("Connect");
                    match r {
                        Ok(()) => {
                            set_status(Status::Connected);
                            on_saved.iter().for_each(|f| f());
                        }
                        Err(m) => {
                            // Nothing was saved: the status goes back to what it was, or to "Can't connect" when it was fine before.
                            set_status(if before == Status::Connected || before == Status::Checking { Status::CantConnect } else { before });
                            err.set_text(&m);
                            err.set_visible(true);
                        }
                    }
                }),
            );
        }
    });

    if let Some(f) = footer {
        col.append(&f);
    }

    let clamp = adw::Clamp::builder().maximum_size(520).tightening_threshold(360).child(&col).build();
    let sw = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&sw));
    let page = adw::NavigationPage::builder().title(title).child(&tv).build();
    ServerPage { page, set_status }
}
