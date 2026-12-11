//! AI playlists: the prompt screen and the editable draft screen. Nothing is written to Navidrome until Save.
//! Contract and wording: docs/design.md, "AI playlists (shared)". Same flow and words as the Android app.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::widgets::*;
use super::{shell, App};
use crate::ai_playlist::{Draft, DraftRequest, Length, LlmEndpoint};
use crate::art;
use crate::config;
use crate::radio_api::RadioApi;
use crate::rt;

const EXAMPLES: [&str; 4] = [
    "Upbeat songs for a road trip",
    "Rainy evening, quiet and slow",
    "Focus music, nothing distracting",
    "Throwback hits from the 2000s",
];

/// What a request needs besides the prompt: kept so Regenerate can ask again.
#[derive(Clone)]
struct Ask {
    prompt: String,
    length: Length,
    seed: Option<String>,
}

/// Open the prompt screen (the Playlists button and menu item).
pub fn open(app: &Rc<App>) {
    app.push(&prompt_page(app));
}

/// Ask the server for a draft. Custom endpoint settings (and the key from the keyring) ride with this one request.
async fn fetch(app: &Rc<App>, ask: &Ask, exclude: Vec<String>) -> Result<Draft, String> {
    let (custom, base, model) = {
        let c = app.config.borrow();
        (c.ai_custom, c.ai_base_url.clone().unwrap_or_default(), c.ai_model.clone().unwrap_or_default())
    };
    let llm = if custom {
        let key = rt::net(async { config::load_ai_key().await }).await.unwrap_or_default();
        let l = LlmEndpoint { base_url: base, model, api_key: key };
        if !l.is_complete() {
            return Err("The custom AI endpoint is not finished. Fill in Base URL, Model and API key in Preferences, or switch back to Default.".into());
        }
        Some(l)
    } else {
        None
    };
    let req = DraftRequest { prompt: ask.prompt.clone(), length: ask.length, seed_song_id: ask.seed.clone(), exclude_ids: exclude, llm };
    let api = RadioApi::new(&app.config.borrow().radio_url(), app.client());
    rt::net(async move { api.draft(&req).await }).await.map_err(|e| {
        let m = e.to_string();
        if m.ends_with("HTTP 502") {
            "The radio server couldn't build a playlist from that. Try a different prompt.".to_string()
        } else {
            m
        }
    })
}

fn prompt_page(app: &Rc<App>) -> adw::NavigationPage {
    let col = vbox(14);
    col.set_margin_top(18);
    col.set_margin_bottom(24);
    col.set_margin_start(16);
    col.set_margin_end(16);
    col.append(&label("AI playlist", &["title-2"]));
    let intro = label("Describe the playlist you want. It is built only from songs in your library.", &["dim"]);
    intro.set_wrap(true);
    intro.set_xalign(0.0);
    col.append(&intro);

    let text = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).left_margin(12).right_margin(12).top_margin(10).bottom_margin(10).build();
    let frame = gtk::ScrolledWindow::builder().child(&text).min_content_height(96).max_content_height(160).hscrollbar_policy(gtk::PolicyType::Never).build();
    let boxed = gtk::Frame::new(None);
    boxed.set_child(Some(&frame));
    col.append(&boxed);

    // Dev hook (screenshots): prefill the prompt.
    if let Ok(p) = std::env::var("STEREO_SHOTS_AI_PROMPT") {
        text.buffer().set_text(&p);
    }
    let chips = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(4).column_spacing(6).row_spacing(6).homogeneous(false).build();
    for ex in EXAMPLES {
        let b = gtk::Button::with_label(ex);
        b.add_css_class("pill");
        b.add_css_class("small");
        let text = text.clone();
        b.connect_clicked(move |_| text.buffer().set_text(ex));
        chips.append(&b);
    }
    col.append(&chips);

    col.append(&label("Length", &["caption-heading", "muted"]));
    let lengths = adw::ToggleGroup::new();
    for (i, l) in Length::CHOICES.iter().enumerate() {
        lengths.add(adw::Toggle::builder().name(i.to_string()).label(l.label()).build());
    }
    lengths.set_active(0);
    lengths.set_halign(gtk::Align::Start);
    lengths.set_can_shrink(true);
    col.append(&lengths);

    // Only while a song is loaded.
    let seed_row = adw::SwitchRow::builder().title("Start from the playing song").build();
    let playing = app.player.current().filter(|t| !t.is_dj());
    let seed_id = playing.as_ref().map(|t| t.id.clone());
    if let Some(t) = &playing {
        seed_row.set_subtitle(&glib::markup_escape_text(&format!("{} · {}", t.title, t.artist)));
    }
    let seed_list = gtk::ListBox::new();
    seed_list.add_css_class("boxed-list");
    seed_list.set_selection_mode(gtk::SelectionMode::None);
    seed_list.append(&seed_row);
    seed_list.set_visible(playing.is_some());
    col.append(&seed_list);

    let error = label("", &["error"]);
    error.set_wrap(true);
    error.set_visible(false);
    col.append(&error);

    let generate = super::pages::pill_button("starred-symbolic", "Generate", true);
    generate.set_halign(gtk::Align::Start);
    col.append(&generate);

    // Waiting view
    let wait = vbox(12);
    wait.set_valign(gtk::Align::Center);
    wait.set_halign(gtk::Align::Center);
    wait.append(&gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build());
    wait.append(&label("Building your playlist...", &[]));
    let cancel = gtk::Button::with_label("Cancel");
    cancel.add_css_class("pill");
    wait.append(&cancel);

    let stack = gtk::Stack::new();
    stack.add_named(&scrolled(&adw::Clamp::builder().maximum_size(640).child(&col).build()), Some("form"));
    stack.add_named(&wait, Some("wait"));
    let page = nav_page("AI playlist", &stack);

    let job = Rc::new(Cell::new(0u32));
    {
        let (stack, job) = (stack.clone(), job.clone());
        cancel.connect_clicked(move |_| {
            job.set(job.get() + 1); // the answer, when it comes, is dropped
            stack.set_visible_child_name("form");
        });
    }
    {
        let (app, page, stack, error, text, lengths, seed_row) = (app.clone(), page.clone(), stack.clone(), error.clone(), text.clone(), lengths.clone(), seed_row.clone());
        generate.connect_clicked(move |_| {
            let buf = text.buffer();
            let prompt = buf.text(&buf.start_iter(), &buf.end_iter(), false).trim().to_string();
            let seed = (seed_row.is_active()).then(|| seed_id.clone()).flatten();
            if prompt.is_empty() && seed.is_none() {
                error.set_text("Describe the playlist first, or start from the playing song.");
                error.set_visible(true);
                return;
            }
            error.set_visible(false);
            let length = Length::CHOICES.get(lengths.active() as usize).copied().unwrap_or(Length::Songs(25));
            let ask = Ask { prompt, length, seed };
            stack.set_visible_child_name("wait");
            let n = job.get() + 1;
            job.set(n);
            let (app, page, stack, error, job) = (app.clone(), page.clone(), stack.clone(), error.clone(), job.clone());
            glib::spawn_future_local(async move {
                let res = fetch(&app, &ask, vec![]).await;
                if job.get() != n {
                    return;
                }
                stack.set_visible_child_name("form");
                match res {
                    Ok(d) => app.push(&draft_page(&app, d, ask, page)),
                    Err(e) => {
                        error.set_text(&e);
                        error.set_visible(true);
                    }
                }
            });
        });
    }
    page
}

/// The review screen: name, songs with remove and move buttons, Regenerate, Save.
fn draft_page(app: &Rc<App>, draft: Draft, ask: Ask, prompt: adw::NavigationPage) -> adw::NavigationPage {
    let state = Rc::new(RefCell::new(draft));
    let edited = Rc::new(Cell::new(false));
    let busy = Rc::new(Cell::new(false));

    let col = vbox(10);
    col.set_margin_top(14);
    col.set_margin_start(16);
    col.set_margin_end(16);
    col.set_margin_bottom(8);

    let top = hbox(8);
    let name = gtk::Entry::builder().placeholder_text("Playlist name").hexpand(true).build();
    name.set_text(&state.borrow().title);
    top.append(&name);
    let regen = gtk::Button::with_label("Regenerate");
    regen.add_css_class("pill");
    let save = gtk::Button::with_label("Save");
    save.add_css_class("pill");
    save.add_css_class("suggested-action");
    top.append(&regen);
    top.append(&save);
    col.append(&top);

    let warning = label("", &["dim"]);
    warning.set_wrap(true);
    col.append(&warning);
    let summary = label("", &["dim"]);
    col.append(&summary);

    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let body = vbox(0);
    body.append(&list);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(24);

    let root = vbox(0);
    root.append(&col);
    root.append(&scrolled(&body));
    let page = nav_page("Draft playlist", &adw::Clamp::builder().maximum_size(720).child(&root).build());

    // `render` rebuilds the rows after every change; it calls itself through the buttons, hence the Rc cell.
    let render: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let f: Rc<dyn Fn()> = {
        let (app, state, list, summary, warning, save, render, edited) = (app.clone(), state.clone(), list.clone(), summary.clone(), warning.clone(), save.clone(), render.clone(), edited.clone());
        Rc::new(move || {
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            let d = state.borrow();
            summary.set_text(&d.summary());
            match d.warning.as_deref().filter(|w| !w.is_empty()) {
                Some(w) => {
                    warning.set_text(w);
                    warning.set_visible(true);
                }
                None => warning.set_visible(false),
            }
            save.set_sensitive(!d.songs.is_empty());
            let client = app.client();
            let n = d.songs.len();
            for (i, s) in d.songs.iter().enumerate() {
                let row = hbox(10);
                row.set_margin_top(6);
                row.set_margin_bottom(6);
                row.set_margin_start(10);
                row.set_margin_end(6);
                let cover = art::cover(44);
                art::load_into(&cover, &client, s.cover_art.as_deref(), 96);
                row.append(&cover);
                let text = vbox(1);
                text.set_hexpand(true);
                text.set_valign(gtk::Align::Center);
                text.append(&ellipsized(&s.title, &[]));
                text.append(&ellipsized(&s.artist, &["dim", "caption"]));
                if let Some(r) = s.reason.as_deref().filter(|r| !r.is_empty()) {
                    text.append(&ellipsized(r, &["dim", "caption"]));
                }
                row.append(&text);
                let mk = |icon: &str, tip: &str, enabled: bool, act: Box<dyn Fn(&mut Draft)>| {
                    let b = icon_button(icon, tip);
                    b.set_valign(gtk::Align::Center);
                    b.set_sensitive(enabled);
                    let (state, edited, render) = (state.clone(), edited.clone(), render.clone());
                    b.connect_clicked(move |_| {
                        act(&mut state.borrow_mut());
                        edited.set(true);
                        let f = render.borrow().clone();
                        if let Some(f) = f {
                            f();
                        }
                    });
                    b
                };
                row.append(&mk("go-up-symbolic", "Move up", i > 0, Box::new(move |d| {
                    d.move_up(i);
                })));
                row.append(&mk("go-down-symbolic", "Move down", i + 1 < n, Box::new(move |d| {
                    d.move_down(i);
                })));
                row.append(&mk("window-close-symbolic", "Remove", true, Box::new(move |d| {
                    d.remove(i);
                })));
                list.append(&row);
            }
        })
    };
    *render.borrow_mut() = Some(f.clone());
    f();

    // Regenerate: same prompt, avoiding the current songs; asks first when the user has edited the draft.
    {
        let (app, state, edited, busy, ask, render, name, summary, regen2) = (app.clone(), state.clone(), edited.clone(), busy.clone(), ask.clone(), render.clone(), name.clone(), summary.clone(), regen.clone());
        regen.connect_clicked(move |_| {
            if busy.get() {
                return;
            }
            let go = {
                let (app, state, edited, busy, ask, render, name, summary, regen) = (app.clone(), state.clone(), edited.clone(), busy.clone(), ask.clone(), render.clone(), name.clone(), summary.clone(), regen2.clone());
                Rc::new(move || {
                    busy.set(true);
                    regen.set_sensitive(false);
                    summary.set_text("Building your playlist...");
                    let (app, state, edited, busy, ask, render, name, regen) = (app.clone(), state.clone(), edited.clone(), busy.clone(), ask.clone(), render.clone(), name.clone(), regen.clone());
                    glib::spawn_future_local(async move {
                        let exclude = state.borrow().ids();
                        match fetch(&app, &ask, exclude).await {
                            Ok(d) => {
                                name.set_text(&d.title);
                                *state.borrow_mut() = d;
                                edited.set(false);
                            }
                            Err(e) => app.toast(&format!("Couldn't regenerate: {e}")),
                        }
                        busy.set(false);
                        regen.set_sensitive(true);
                        let f = render.borrow().clone();
                        if let Some(f) = f {
                            f();
                        }
                    });
                })
            };
            if !edited.get() {
                return go();
            }
            let dlg = adw::AlertDialog::new(Some("Replace your edits?"), Some("Regenerate builds a new draft and drops the changes you made."));
            dlg.add_responses(&[("cancel", "Cancel"), ("regen", "Regenerate")]);
            dlg.set_response_appearance("regen", adw::ResponseAppearance::Destructive);
            dlg.set_default_response(Some("cancel"));
            dlg.connect_response(None, move |_, r| {
                if r == "regen" {
                    go();
                }
            });
            dlg.present(Some(&app.window));
        });
    }

    // Save: the only write to Navidrome.
    {
        let (app, state, name, prompt, save2) = (app.clone(), state.clone(), name.clone(), prompt.clone(), save.clone());
        save.connect_clicked(move |_| {
            let title = name.text().trim().to_string();
            let ids = state.borrow().ids();
            if title.is_empty() {
                return app.toast("Give the playlist a name first");
            }
            if ids.is_empty() {
                return;
            }
            save2.set_sensitive(false);
            let (app, prompt, save, client) = (app.clone(), prompt.clone(), save2.clone(), app.client());
            glib::spawn_future_local(async move {
                let (t2, i2) = (title.clone(), ids.clone());
                match rt::net(async move { client.create_playlist(&t2, &i2).await }).await {
                    Ok(pl) => {
                        app.toast(&format!("Saved {title}"));
                        shell::refresh_pinned(&app);
                        if let Some(sh) = app.shell() {
                            sh.content_nav.pop_to_page(&prompt);
                            sh.content_nav.pop();
                        }
                        if let Some(pl) = pl {
                            super::playlists::note_created(&pl);
                            app.go_playlist(&pl.id);
                        }
                    }
                    Err(e) => {
                        save.set_sensitive(true);
                        app.toast(&format!("Couldn't save: {e}"));
                    }
                }
            });
        });
    }
    page
}
