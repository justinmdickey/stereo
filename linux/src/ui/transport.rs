//! The transport pieces: seek row (elapsed, bar, total), the button row, and the volume row (mute button + slider).
//! Each is built on demand, because the player bar, its compact form and the panel's player form each have their own
//! copy (`docs/design.md`, Roles); every copy follows the same player events.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use super::slider::Slider;
use super::widgets::*;
use super::App;
use crate::config;
use crate::player::{Event, PlayState, Repeat};

pub fn play_icon(state: PlayState) -> &'static str {
    if state == PlayState::Playing {
        "media-playback-pause-symbolic"
    } else {
        "media-playback-start-symbolic"
    }
}

/// Elapsed time, the seek bar and the total, on one row. The bar is the shared 10 px / 4x24 geometry, 24 px tall.
///
/// `stacked` is the Android Now Playing form: the bar on its own line with elapsed, the format line and the total
/// underneath it (the full-screen Now Playing); otherwise the times sit beside the bar.
pub fn seek_row(app: &Rc<App>, stacked: bool) -> gtk::Box {
    let row = hbox(10);
    let t_pos = label("0:00", &["time"]);
    let t_dur = label("0:00", &["time"]);
    // Fixed tabular columns, so the bar does not move as the digits change.
    t_pos.set_width_chars(5);
    t_dur.set_width_chars(5);
    t_pos.set_xalign(1.0);
    t_dur.set_xalign(0.0);
    let seek = Slider::new("Seek bar", 10.0, 4.0, 24.0, 0.02, false).with_height(24);
    seek.area.set_hexpand(true);
    let t_fmt = label("", &["dim", "caption"]);
    let outer = vbox(2);
    if stacked {
        t_pos.set_xalign(0.0);
        t_pos.set_width_chars(1);
        t_dur.set_xalign(1.0);
        t_dur.set_width_chars(1);
        t_fmt.set_width_chars(1);
        t_fmt.set_hexpand(true);
        t_fmt.set_halign(gtk::Align::Fill);
        t_fmt.set_xalign(0.5);
        t_fmt.set_ellipsize(gtk::pango::EllipsizeMode::End);
        // elapsed and total keep their natural width; the format line takes what is left and gives way
        t_pos.set_width_chars(5);
        t_dur.set_width_chars(5);
        t_pos.set_hexpand(false);
        outer.append(&seek.area);
        row.append(&t_pos);
        row.append(&t_fmt);
        row.append(&t_dur);
        outer.append(&row);
    } else {
        row.append(&t_pos);
        row.append(&seek.area);
        row.append(&t_dur);
        outer.append(&row);
    }

    // Fires on release (or click); the pill follows the pointer while dragging.
    {
        let p = app.player.clone();
        seek.connect_change(move |f| p.seek_fraction(f));
    }
    let app2 = app.clone();
    let update = move |e: Event| {
        if matches!(e, Event::Position | Event::Track) {
            let p = &app2.player;
            let (pos, dur) = (p.position_ms(), p.duration_ms());
            t_pos.set_text(&fmt_time(pos / 1000));
            t_dur.set_text(&if dur > 0 { fmt_time(dur / 1000) } else { "--:--".into() });
            seek.area.set_sensitive(dur > 0);
            seek.set_value(if dur > 0 { pos as f64 / dur as f64 } else { 0.0 });
            if dur > 0 {
                seek.set_step((5000.0 / dur as f64).min(0.5));
            }
        }
        if stacked && matches!(e, Event::Track) {
            let p = &app2.player;
            let line = p.current().and_then(|t| crate::quality::describe(super::panel::format_line(t.suffix.as_deref(), t.sampling_rate, t.bit_rate), p.transcoding(), t.suffix.as_deref()));
            t_fmt.set_text(&line.unwrap_or_default());
        }
    };
    update(Event::Position);
    update(Event::Track);
    app.player.connect_weak(&outer, move |_, e| update(e));
    outer
}

/// Which buttons and how big.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Full bar, row A: all five, plain glyph for play.
    Bar,
    /// Mini player: previous (optionally), play, next.
    Compact,
    /// Panel player form: all five, the white-circle play button.
    Panel,
}

pub struct Buttons {
    pub row: gtk::Box,
    pub prev: gtk::Button,
}

pub fn buttons(app: &Rc<App>, kind: Kind) -> Buttons {
    let transport = hbox(if kind == Kind::Panel { 0 } else { 6 });
    transport.set_halign(if kind == Kind::Panel { gtk::Align::Fill } else { gtk::Align::Center });
    let shuffle = gtk::ToggleButton::new();
    shuffle.set_icon_name("media-playlist-shuffle-symbolic");
    shuffle.set_tooltip_text(Some("Shuffle"));
    let prev = gtk::Button::from_icon_name("media-skip-backward-symbolic");
    prev.set_tooltip_text(Some("Previous"));
    let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
    play.set_tooltip_text(Some("Play / pause (Space)"));
    play.add_css_class(if kind == Kind::Panel { "play-btn-big" } else { "play-btn-small" });
    let next = gtk::Button::from_icon_name("media-skip-forward-symbolic");
    next.set_tooltip_text(Some("Next"));
    let repeat = gtk::Button::from_icon_name("media-playlist-repeat-symbolic");
    repeat.set_tooltip_text(Some("Repeat"));
    for w in [shuffle.upcast_ref::<gtk::Widget>(), prev.upcast_ref(), next.upcast_ref(), repeat.upcast_ref()] {
        w.add_css_class("flat");
        w.add_css_class("circular");
        if kind != Kind::Panel {
            w.add_css_class("bar-btn");
        }
    }
    let shown: Vec<gtk::Widget> = if kind == Kind::Compact {
        vec![prev.clone().upcast(), play.clone().upcast(), next.clone().upcast()]
    } else {
        vec![shuffle.clone().upcast(), prev.clone().upcast(), play.clone().upcast(), next.clone().upcast(), repeat.clone().upcast()]
    };
    for (i, w) in shown.iter().enumerate() {
        w.set_valign(gtk::Align::Center);
        if kind == Kind::Panel && i > 0 {
            // Android spreads the five buttons across the row (SpaceBetween)
            let gap = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            gap.set_hexpand(true);
            transport.append(&gap);
        }
        transport.append(w);
    }
    if kind == Kind::Panel {
        prev.add_css_class("skip-btn");
        next.add_css_class("skip-btn");
    }
    let p = app.player.clone();
    {
        let p = p.clone();
        prev.connect_clicked(move |_| p.prev());
    }
    {
        let p = p.clone();
        next.connect_clicked(move |_| p.next());
    }
    {
        let p = p.clone();
        play.connect_clicked(move |_| p.toggle());
    }
    {
        let p = p.clone();
        shuffle.connect_clicked(move |b| p.set_shuffle(b.is_active()));
    }
    {
        let p = p.clone();
        repeat.connect_clicked(move |_| p.cycle_repeat());
    }
    let app2 = app.clone();
    let prev2 = prev.clone();
    let update = move |e: Event| {
        let p = &app2.player;
        match e {
            Event::Track | Event::Queue => {
                prev2.set_sensitive(p.has_prev());
                next.set_sensitive(p.has_next());
                play.set_sensitive(p.queue_len() > 0);
            }
            Event::State => play.set_icon_name(play_icon(p.state())),
            Event::Modes => {
                shuffle.set_active(p.shuffle());
                let on = |b: &gtk::Widget, yes: bool| {
                    if yes {
                        b.add_css_class("mode-on");
                    } else {
                        b.remove_css_class("mode-on");
                    }
                };
                on(shuffle.upcast_ref(), p.shuffle());
                repeat.set_icon_name(if p.repeat() == Repeat::One { "media-playlist-repeat-song-symbolic" } else { "media-playlist-repeat-symbolic" });
                on(repeat.upcast_ref(), p.repeat() != Repeat::Off);
            }
            _ => {}
        }
    };
    for e in [Event::Track, Event::State, Event::Modes] {
        update(e);
    }
    app.player.connect_weak(&transport, move |_, e| update(e));
    Buttons { row: transport, prev }
}

pub struct Volume {
    pub row: gtk::Box,
    /// The slider widget, so a size class can set its width (160, or 120 in Compact).
    pub slider: gtk::DrawingArea,
}

fn volume_icon(v: f64) -> &'static str {
    if v <= 0.001 {
        "audio-volume-muted-symbolic"
    } else if v < 0.34 {
        "audio-volume-low-symbolic"
    } else if v < 0.67 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

/// Mute button (the speaker icon) and the volume slider: the same geometry as the seek bar, same baseline.
pub fn volume(app: &Rc<App>) -> Volume {
    let row = hbox(8);
    let mute = gtk::Button::from_icon_name("audio-volume-high-symbolic");
    mute.add_css_class("flat");
    mute.add_css_class("circular");
    mute.add_css_class("bar-btn");
    mute.add_css_class("dim");
    mute.set_valign(gtk::Align::Center);
    mute.set_tooltip_text(Some("Mute"));
    let scale = Slider::new("Volume", 10.0, 4.0, 24.0, 0.05, true).with_height(24).with_scroll(0.05);
    scale.area.set_hexpand(true);
    scale.set_value(app.player.volume());
    scale.area.set_tooltip_text(Some("Volume"));
    row.append(&mute);
    row.append(&scale.area);
    let save: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    // Remember the volume, without writing the config on every pixel of a drag.
    let persist: Rc<dyn Fn()> = {
        let (app, save) = (app.clone(), save.clone());
        Rc::new(move || {
            if let Some(id) = save.borrow_mut().take() {
                id.remove();
            }
            let (app2, save2) = (app.clone(), save.clone());
            let id = glib::timeout_add_local_once(Duration::from_millis(600), move || {
                *save2.borrow_mut() = None;
                let mut c = app2.config.borrow_mut();
                c.volume = Some(app2.player.volume());
                config::save_config(&c);
            });
            *save.borrow_mut() = Some(id);
        })
    };
    {
        let (app, persist) = (app.clone(), persist.clone());
        scale.connect_change(move |v| {
            if (app.player.volume() - v).abs() > 0.001 {
                app.player.set_volume(v);
            }
            persist();
        });
    }
    {
        // Mute remembers the level it took away and puts it back.
        let before: Rc<Cell<f64>> = Rc::new(Cell::new(0.5));
        let (app, persist) = (app.clone(), persist.clone());
        mute.connect_clicked(move |_| {
            let v = app.player.volume();
            if v > 0.001 {
                before.set(v);
                app.player.set_volume(0.0);
            } else {
                app.player.set_volume(before.get().max(0.05));
            }
            persist();
        });
    }
    let app2 = app.clone();
    let (scale2, mute2) = (scale.clone(), mute.clone());
    app.player.connect_weak(&row, move |_, e| {
        if e == Event::Volume {
            let v = app2.player.volume();
            if (scale2.value() - v).abs() > 0.001 {
                scale2.set_value(v);
            }
            mute2.set_icon_name(volume_icon(v));
        }
    });
    Volume { row, slider: scale.area.clone() }
}
