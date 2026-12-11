//! The bar-and-pill slider shared by the seek bar and the volume control. It reproduces the
//! Android app's seek bar: a thick rounded bar, amber where played and grey after, split by an
//! upright amber pill with a small gap either side so both pieces end in a rounded cap.
//!
//! Click jumps, dragging moves the pill with the pointer. `on_change` fires on release for the
//! seek bar and continuously (`live`) for volume. Arrow keys nudge by `step` while focused.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::cairo;
use gtk::glib;
use gtk::prelude::*;

const ACCENT: (f64, f64, f64) = (0xE9 as f64 / 255.0, 0xB9 as f64 / 255.0, 0x49 as f64 / 255.0);
const ACCENT_HOVER: (f64, f64, f64) = (0xF4 as f64 / 255.0, 0xCB as f64 / 255.0, 0x6B as f64 / 255.0);
const TRACK: (f64, f64, f64) = (0x26 as f64 / 255.0, 0x26 as f64 / 255.0, 0x26 as f64 / 255.0);

struct State {
    value: Cell<f64>,
    drag: Cell<Option<f64>>,
    drag_start: Cell<f64>,
    hover: Cell<bool>,
    step: Cell<f64>,
    live: bool,
    bar_h: f64,
    thumb_w: f64,
    thumb_h: f64,
    gap: f64,
    on_change: RefCell<Option<Box<dyn Fn(f64)>>>,
}

#[derive(Clone)]
pub struct Slider {
    pub area: gtk::DrawingArea,
    st: Rc<State>,
}

fn round_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64) {
    let r = (h / 2.0).min(w / 2.0);
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -pi / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, pi / 2.0);
    cr.arc(x + r, y + h - r, r, pi / 2.0, pi);
    cr.arc(x + r, y + r, r, pi, 3.0 * pi / 2.0);
    cr.close_path();
}

impl Slider {
    /// `bar_h`/`thumb_h` in px; the widget is `thumb_h` + 8 tall. `step` is the arrow-key
    /// nudge as a fraction of the range.
    pub fn new(label: &str, bar_h: f64, thumb_w: f64, thumb_h: f64, step: f64, live: bool) -> Slider {
        let area: gtk::DrawingArea = glib::Object::builder().property("accessible-role", gtk::AccessibleRole::Slider).build();
        area.set_content_height((thumb_h + 8.0) as i32);
        area.set_content_width(40);
        area.set_focusable(true);
        area.set_cursor_from_name(Some("pointer"));
        area.set_valign(gtk::Align::Center);
        area.add_css_class("stereo-slider");
        area.update_property(&[
            gtk::accessible::Property::Label(label),
            gtk::accessible::Property::ValueMin(0.0),
            gtk::accessible::Property::ValueMax(1.0),
            gtk::accessible::Property::ValueNow(0.0),
        ]);
        let st = Rc::new(State {
            value: Cell::new(0.0),
            drag: Cell::new(None),
            drag_start: Cell::new(0.0),
            hover: Cell::new(false),
            step: Cell::new(step),
            live,
            bar_h,
            thumb_w,
            thumb_h,
            gap: 4.0,
            on_change: RefCell::new(None),
        });
        let s = Slider { area: area.clone(), st: st.clone() };

        {
            let st = st.clone();
            area.set_draw_func(move |a, cr, w, h| {
                let (w, h) = (w as f64, h as f64);
                let shown = st.drag.get().unwrap_or(st.value.get()).clamp(0.0, 1.0);
                let active = st.drag.get().is_some() || st.hover.get();
                let col = if active { ACCENT_HOVER } else { ACCENT };
                let sens = a.is_sensitive();
                let alpha = if sens { 1.0 } else { 0.4 };
                // the pill grows a little on hover, as far as the widget is tall enough
                let thumb_h = st.thumb_h + if active { (h - st.thumb_h).clamp(0.0, 2.0) } else { 0.0 };
                let top = (h - st.bar_h) / 2.0;
                let x = (w * shown).clamp(st.thumb_w / 2.0, w - st.thumb_w / 2.0);
                let active_end = x - st.thumb_w / 2.0 - st.gap;
                let inactive_start = x + st.thumb_w / 2.0 + st.gap;
                if active_end > 0.0 {
                    cr.set_source_rgba(col.0, col.1, col.2, alpha);
                    round_rect(cr, 0.0, top, active_end, st.bar_h);
                    let _ = cr.fill();
                }
                if inactive_start < w {
                    cr.set_source_rgba(TRACK.0, TRACK.1, TRACK.2, alpha);
                    round_rect(cr, inactive_start, top, w - inactive_start, st.bar_h);
                    let _ = cr.fill();
                }
                cr.set_source_rgba(col.0, col.1, col.2, alpha);
                round_rect(cr, x - st.thumb_w / 2.0, (h - thumb_h) / 2.0, st.thumb_w, thumb_h);
                let _ = cr.fill();
            });
        }

        let frac = |a: &gtk::DrawingArea, x: f64| (x / a.width().max(1) as f64).clamp(0.0, 1.0);

        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        {
            let (s, a) = (s.clone(), area.clone());
            drag.connect_drag_begin(move |_, x, _| {
                if !a.is_sensitive() {
                    return;
                }
                a.grab_focus();
                s.st.drag_start.set(x);
                let f = frac(&a, x);
                s.st.drag.set(Some(f));
                if s.st.live {
                    s.emit(f);
                }
                a.queue_draw();
            });
        }
        {
            let (s, a) = (s.clone(), area.clone());
            drag.connect_drag_update(move |_, dx, _| {
                if s.st.drag.get().is_none() {
                    return;
                }
                let f = frac(&a, s.st.drag_start.get() + dx);
                s.st.drag.set(Some(f));
                if s.st.live {
                    s.emit(f);
                }
                a.queue_draw();
            });
        }
        {
            let (s, a) = (s.clone(), area.clone());
            drag.connect_drag_end(move |_, _, _| {
                if let Some(f) = s.st.drag.take() {
                    s.st.value.set(f);
                    s.emit(f);
                    s.sync_a11y();
                }
                a.queue_draw();
            });
        }
        area.add_controller(drag);

        let motion = gtk::EventControllerMotion::new();
        {
            let (st, a) = (st.clone(), area.clone());
            motion.connect_enter(move |_, _, _| {
                st.hover.set(true);
                a.queue_draw();
            });
        }
        {
            let (st, a) = (st.clone(), area.clone());
            motion.connect_leave(move |_| {
                st.hover.set(false);
                a.queue_draw();
            });
        }
        area.add_controller(motion);

        let keys = gtk::EventControllerKey::new();
        {
            let s = s.clone();
            keys.connect_key_pressed(move |_, key, _, _| {
                let dir = match key {
                    gtk::gdk::Key::Left | gtk::gdk::Key::Down => -1.0,
                    gtk::gdk::Key::Right | gtk::gdk::Key::Up => 1.0,
                    _ => return glib::Propagation::Proceed,
                };
                s.nudge(dir);
                glib::Propagation::Stop
            });
        }
        area.add_controller(keys);
        s
    }

    /// Volume-style slider also reacts to the scroll wheel.
    pub fn with_scroll(self, step: f64) -> Slider {
        let sc = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let s = self.clone();
        sc.connect_scroll(move |_, dx, dy| {
            let d = if dy != 0.0 { dy } else { dx };
            let f = (s.st.value.get() - d * step).clamp(0.0, 1.0);
            s.st.value.set(f);
            s.emit(f);
            s.sync_a11y();
            s.area.queue_draw();
            glib::Propagation::Stop
        });
        self.area.add_controller(sc);
        self
    }

    fn nudge(&self, dir: f64) {
        if !self.area.is_sensitive() {
            return;
        }
        let f = (self.st.value.get() + dir * self.st.step.get()).clamp(0.0, 1.0);
        self.st.value.set(f);
        self.emit(f);
        self.sync_a11y();
        self.area.queue_draw();
    }

    fn emit(&self, f: f64) {
        if let Some(cb) = self.st.on_change.borrow().as_ref() {
            cb(f);
        }
    }

    fn sync_a11y(&self) {
        self.area.update_property(&[gtk::accessible::Property::ValueNow(self.st.value.get())]);
    }

    pub fn connect_change(&self, f: impl Fn(f64) + 'static) {
        *self.st.on_change.borrow_mut() = Some(Box::new(f));
    }

    /// Widget height in px (default: the thumb plus 8); the bar rows use the thumb height exactly.
    pub fn with_height(self, h: i32) -> Slider {
        self.area.set_content_height(h);
        self
    }

    pub fn set_step(&self, step: f64) {
        self.st.step.set(step);
    }

    pub fn value(&self) -> f64 {
        self.st.value.get()
    }

    /// Programmatic update (does not fire `connect_change`; ignored visually mid-drag).
    pub fn set_value(&self, v: f64) {
        let v = v.clamp(0.0, 1.0);
        if (self.st.value.get() - v).abs() < 1e-6 {
            return;
        }
        self.st.value.set(v);
        self.sync_a11y();
        self.area.queue_draw();
    }
}
