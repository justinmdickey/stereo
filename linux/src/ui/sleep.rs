//! Sleep timer (Now Playing menu): 15 / 30 / 45 / 60 minutes or the end of the current song, then playback pauses.
//! Same choices and wording as Android. One timer at a time; choosing again replaces it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;

use super::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Minutes(u32),
    EndOfSong,
}

pub const CHOICES: [Mode; 5] = [Mode::Minutes(15), Mode::Minutes(30), Mode::Minutes(45), Mode::Minutes(60), Mode::EndOfSong];

impl Mode {
    /// Menu label: "15 minutes" … "End of song".
    pub fn label(self) -> String {
        match self {
            Mode::Minutes(m) => format!("{m} minutes"),
            Mode::EndOfSong => "End of song".into(),
        }
    }

    /// Toast when it is set: "Sleep timer set: 30 minutes" / "Sleep timer set: end of song".
    pub fn set_message(self) -> String {
        format!("Sleep timer set: {}", self.label().to_lowercase())
    }
}

pub const OFF_MESSAGE: &str = "Sleep timer off";
pub const FIRED_MESSAGE: &str = "Sleep timer: paused";
pub const TURN_OFF: &str = "Turn off timer";

struct Active {
    mode: Mode,
    source: Option<glib::SourceId>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

pub fn active() -> Option<Mode> {
    ACTIVE.with(|a| a.borrow().as_ref().map(|a| a.mode))
}

/// Forget the timer without telling anyone (it fired, or sign-out).
pub fn clear(app: &App) {
    let old = ACTIVE.with(|a| a.borrow_mut().take());
    if let Some(Active { source: Some(s), .. }) = old {
        s.remove();
    }
    app.player.set_stop_after_song(false);
}

pub fn set(app: &Rc<App>, mode: Mode) {
    clear(app);
    let source = match mode {
        Mode::Minutes(m) => {
            let app2 = app.clone();
            Some(glib::timeout_add_local_once(Duration::from_secs(m as u64 * 60), move || {
                // The source is gone once it has fired: forget it so `clear` doesn't remove it again.
                ACTIVE.with(|a| *a.borrow_mut() = None);
                app2.player.pause();
                app2.toast(FIRED_MESSAGE);
            }))
        }
        Mode::EndOfSong => {
            app.player.set_stop_after_song(true);
            None
        }
    };
    ACTIVE.with(|a| *a.borrow_mut() = Some(Active { mode, source }));
    app.toast(&mode.set_message());
}

pub fn turn_off(app: &Rc<App>) {
    clear(app);
    app.toast(OFF_MESSAGE);
}

/// The player paused at the end of the song (the timer's job is done).
pub fn fired(app: &Rc<App>) {
    ACTIVE.with(|a| *a.borrow_mut() = None);
    app.toast(FIRED_MESSAGE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wording() {
        assert_eq!(Mode::Minutes(30).label(), "30 minutes");
        assert_eq!(Mode::EndOfSong.label(), "End of song");
        assert_eq!(Mode::Minutes(30).set_message(), "Sleep timer set: 30 minutes");
        assert_eq!(Mode::EndOfSong.set_message(), "Sleep timer set: end of song");
        assert_eq!(CHOICES.len(), 5);
    }
}
