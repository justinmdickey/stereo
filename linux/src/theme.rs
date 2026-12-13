//! The theme: Dark (default, OLED black) or Light, chosen in Preferences > Appearance > Theme (System / Light / Dark).
//! This file is the only place a neutral or status colour is written down; `assets/style.css` has `{{placeholders}}` that
//! `accent::css()` fills from [`palette()`] and the live accent. The same values ship in the Android app (`Color.kt`).

use std::sync::atomic::{AtomicBool, Ordering};

/// What the person picked. Saved by name; a missing or unknown name is Dark.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    System,
    Light,
    Dark,
}

impl Mode {
    /// The order of the picker.
    pub const ALL: [Mode; 3] = [Mode::System, Mode::Light, Mode::Dark];

    pub fn name(self) -> &'static str {
        match self {
            Mode::System => "System",
            Mode::Light => "Light",
            Mode::Dark => "Dark",
        }
    }

    pub fn from_name(name: Option<&str>) -> Mode {
        Mode::ALL.into_iter().find(|m| Some(m.name()) == name).unwrap_or(Mode::Dark)
    }

    /// Is the app dark, given what the desktop prefers?
    pub fn resolve(self, system_dark: bool) -> bool {
        match self {
            Mode::System => system_dark,
            Mode::Light => false,
            Mode::Dark => true,
        }
    }
}

/// One theme's neutral and status colours (hex), plus the few numbers the stylesheet needs per theme.
pub struct Palette {
    pub bg: &'static str,
    pub surface: &'static str,
    pub raised: &'static str,
    pub hairline: &'static str,
    pub track: &'static str,
    pub text: &'static str,
    pub text_secondary: &'static str,
    pub muted: &'static str,
    pub error: &'static str,
    pub success: &'static str,
    pub warning: &'static str,
    pub info: &'static str,
    /// The glyph on the big play circle (`text` on the other side of the circle), and its hover fill.
    pub text_hover: &'static str,
    /// "r,g,b" of the faint overlays that are not on a picture: white in dark, black in light.
    pub ink_rgb: &'static str,
    /// Selected-row alpha (and its hover): 16 / 22 % in dark, 20 / 26 % in light.
    pub a16: &'static str,
    pub a22: &'static str,
    /// Black overlay under panels and drawers.
    pub scrim: &'static str,
    /// The accent wash (chat bubble) as a fraction over the ground.
    pub wash: f64,
}

pub const DARK: Palette = Palette {
    bg: "#000000",
    surface: "#0E0E0E",
    raised: "#141414",
    hairline: "#1A1A1A",
    track: "#262626",
    text: "#F2F2F2",
    text_secondary: "#A6A6A6",
    muted: "#8C8C8C",
    error: "#CF6679",
    success: "#22C55E",
    warning: "#F59E0B",
    info: "#3B82F6",
    text_hover: "#FFFFFF",
    ink_rgb: "255,255,255",
    a16: ".16",
    a22: ".22",
    scrim: ".6",
    wash: 0.13,
};

pub const LIGHT: Palette = Palette {
    bg: "#F1F1EE",
    surface: "#F9F9F7",
    raised: "#FFFFFF",
    hairline: "#E4E4E0",
    track: "#D6D6D1",
    text: "#161616",
    text_secondary: "#575757",
    muted: "#696969",
    error: "#B3261E",
    success: "#157A3C",
    warning: "#A3530A",
    info: "#1F5FCC",
    text_hover: "#000000",
    ink_rgb: "0,0,0",
    a16: ".20",
    a22: ".26",
    scrim: ".4",
    wash: 0.20,
};

static DARK_NOW: AtomicBool = AtomicBool::new(true);

pub fn set_dark(dark: bool) {
    DARK_NOW.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK_NOW.load(Ordering::Relaxed)
}

pub fn palette() -> &'static Palette {
    if is_dark() { &DARK } else { &LIGHT }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accent::contrast;

    #[test]
    fn names_round_trip_and_unknown_is_dark() {
        assert_eq!(Mode::ALL.map(Mode::name), ["System", "Light", "Dark"]);
        for m in Mode::ALL {
            assert_eq!(Mode::from_name(Some(m.name())), m);
        }
        assert_eq!(Mode::from_name(None), Mode::Dark);
        assert_eq!(Mode::from_name(Some("Sepia")), Mode::Dark);
    }

    #[test]
    fn resolve_follows_the_desktop_only_for_system() {
        assert!(Mode::System.resolve(true) && !Mode::System.resolve(false));
        assert!(!Mode::Light.resolve(true) && Mode::Dark.resolve(false));
    }

    #[test]
    fn light_values_are_the_approved_ones() {
        let l = &LIGHT;
        assert_eq!(
            [l.bg, l.surface, l.raised, l.hairline, l.track, l.text, l.text_secondary, l.muted, l.error, l.success, l.warning, l.info],
            ["#F1F1EE", "#F9F9F7", "#FFFFFF", "#E4E4E0", "#D6D6D1", "#161616", "#575757", "#696969", "#B3261E", "#157A3C", "#A3530A", "#1F5FCC"]
        );
        assert_eq!(DARK.bg, "#000000");
    }

    #[test]
    fn light_text_and_status_read_on_the_light_ground() {
        let l = &LIGHT;
        assert!(contrast(l.text, l.bg) >= 12.0 && contrast(l.text_secondary, l.bg) >= 6.0);
        assert!(contrast(l.muted, l.bg) >= 4.5 && contrast(l.muted, l.raised) >= 4.5);
        for c in [l.error, l.success, l.warning, l.info] {
            assert!(contrast(c, l.bg) >= 4.5, "{c}");
        }
    }

    #[test]
    fn the_live_flag_picks_the_palette() {
        set_dark(false);
        assert_eq!(palette().bg, "#F1F1EE");
        set_dark(true);
        assert_eq!(palette().bg, "#000000");
    }
}
