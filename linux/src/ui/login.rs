//! Sign-in page: server URL, username, password (stored in the system keyring).

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::widgets::*;
use super::App;
use crate::api::{self, Client};
use crate::config;
use crate::rt;

pub fn page(app: &Rc<App>, server: &str, user: &str, password: &str, error: Option<&str>) -> adw::NavigationPage {
    let col = vbox(18);
    col.set_valign(gtk::Align::Center);
    col.set_margin_top(32);
    col.set_margin_bottom(32);
    col.set_margin_start(24);
    col.set_margin_end(24);

    let logo = gtk::Image::from_icon_name(crate::APP_ID);
    logo.set_pixel_size(96);
    logo.set_halign(gtk::Align::Center);
    col.append(&logo);
    let t = label("Stereo", &["app-title"]);
    t.set_halign(gtk::Align::Center);
    col.append(&t);
    let d = label("Sign in to your Navidrome server.", &["dim"]);
    d.set_halign(gtk::Align::Center);
    col.append(&d);

    let group = adw::PreferencesGroup::new();
    let server_row = adw::EntryRow::builder().title("Server (https://music.example.com)").input_purpose(gtk::InputPurpose::Url).build();
    server_row.set_text(server);
    let user_row = adw::EntryRow::builder().title("Username").build();
    user_row.set_text(user);
    let pw_row = adw::PasswordEntryRow::builder().title("Password").build();
    pw_row.set_text(password);
    group.add(&server_row);
    group.add(&user_row);
    group.add(&pw_row);
    col.append(&group);

    let err = label(error.unwrap_or(""), &["error"]);
    err.set_wrap(true);
    err.set_visible(error.is_some());
    col.append(&err);

    let btn = gtk::Button::with_label("Sign in");
    btn.add_css_class("pill");
    btn.add_css_class("suggested-action");
    btn.set_halign(gtk::Align::Center);
    col.append(&btn);
    let note = label("Your password is kept in the system keyring, never in a file.", &["dim", "caption"]);
    note.set_halign(gtk::Align::Center);
    note.set_wrap(true);
    col.append(&note);

    let submit = {
        let (app, server_row, user_row, pw_row, err, btn) = (app.clone(), server_row.clone(), user_row.clone(), pw_row.clone(), err.clone(), btn.clone());
        Rc::new(move || {
            let server = api::normalize_server(&server_row.text());
            let user = user_row.text().trim().to_string();
            let pw = pw_row.text().to_string();
            let fail = |m: &str| {
                err.set_text(m);
                err.set_visible(true);
            };
            if server_row.text().trim().is_empty() || user.is_empty() || pw.is_empty() {
                return fail("Enter the server, your username and your password.");
            }
            if url::Url::parse(&server).map(|u| u.host().is_none()).unwrap_or(true) {
                return fail("That doesn't look like a server address.");
            }
            err.set_visible(false);
            btn.set_sensitive(false);
            btn.set_label("Signing in…");
            let client = Client::new(&server, &user, &pw);
            let (app, btn, err) = (app.clone(), btn.clone(), err.clone());
            glib::spawn_future_local(async move {
                let c = client.clone();
                match rt::net(async move { c.ping().await }).await {
                    Ok(()) => {
                        if let Err(e) = config::store_password(&server, &user, &pw).await {
                            app.toast(&format!("Couldn't save the password to the keyring ({e}); you'll need to sign in again next time."));
                        }
                        {
                            let mut c = app.config.borrow_mut();
                            c.server = server.clone();
                            c.user = user.clone();
                            config::save_config(&c);
                        }
                        app.sign_in(client);
                    }
                    Err(e) => {
                        err.set_text(&e.to_string());
                        err.set_visible(true);
                        btn.set_sensitive(true);
                        btn.set_label("Sign in");
                    }
                }
            });
        })
    };
    {
        let s = submit.clone();
        btn.connect_clicked(move |_| s());
    }
    for r in [server_row.upcast_ref::<adw::EntryRow>(), user_row.upcast_ref()] {
        let s = submit.clone();
        r.connect_entry_activated(move |_| s());
    }
    {
        let s = submit.clone();
        pw_row.connect_entry_activated(move |_| s());
    }

    // Test hook: sign in through this very form (keyring store included) without typing.
    if let Ok(p) = std::env::var("STEREO_TEST_LOGIN_PASSWORD") {
        pw_row.set_text(&p);
        let btn = btn.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || btn.emit_clicked());
    }

    // The sign-in form is a short prompt, not content: keep it at a readable width.
    let c = adw::Clamp::builder().maximum_size(420).tightening_threshold(300).child(&col).build();
    c.set_valign(gtk::Align::Center);
    let tv = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    hb.set_show_title(false);
    hb.add_css_class("flat");
    tv.add_top_bar(&hb);
    tv.set_content(Some(&scrolled(&c)));
    adw::NavigationPage::builder().child(&tv).title("Sign in").tag("login").build()
}
