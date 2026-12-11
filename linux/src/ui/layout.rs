//! Window size classes and the pure width arithmetic behind them (docs/design.md, "Desktop responsive layout").
//!
//! The class is a pure function of the window width. Nothing else (dragged sidebar widths, the panel being open, the page
//! shown) changes it. Everything here is plain integer maths so the rules can be unit-tested without GTK.

/// Smallest to largest, so `Class::Narrow < Class::Wide`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Under 360 px: tighter tiles and covers; the window minimum is 300.
    Tiny,
    Phone,
    Narrow,
    Compact,
    Medium,
    Wide,
}

pub const WIDE_MIN: i32 = 1360;
pub const MEDIUM_MIN: i32 = 1040;
pub const COMPACT_MIN: i32 = 720;
pub const NARROW_MIN: i32 = 480;
pub const PHONE_MIN: i32 = 360;
/// The window never claims more than this (width, height); every page lays out down to it.
pub const WINDOW_MIN: (i32, i32) = (300, 480);

pub const RAIL_W: i32 = 64;
pub const DRAWER_W: i32 = 280;
pub const NAV_MIN: i32 = 200;
pub const NAV_MAX: i32 = 300;
pub const NAV_DEFAULT: i32 = 250;
pub const PANEL_MIN: i32 = 300;
pub const PANEL_MAX: i32 = 480;
pub const PANEL_DEFAULT: i32 = 360;
/// Overlay panels are not resizable and never wider than this.
pub const OVERLAY_PANEL_MAX: i32 = 400;
/// The page between the nav and a docked panel is never narrower than this.
pub const PAGE_MIN: i32 = 740;
/// Tile grids: the empty space between two cells (each cell carries half of it as a margin).
pub const CELL_GAP: i32 = 12;
/// Tile grids: one cell (gap included) is at least this wide. Compact and wider get the bigger 216 px cell;
/// Narrow and Phone keep 176 so two columns always fit the 360 px page.
pub fn cell_min(class: Class) -> i32 {
    match class {
        Class::Wide | Class::Medium | Class::Compact => 216,
        Class::Narrow | Class::Phone => 176,
        Class::Tiny => 140,
    }
}

impl Class {
    pub fn for_width(w: i32) -> Class {
        match w {
            w if w >= WIDE_MIN => Class::Wide,
            w if w >= MEDIUM_MIN => Class::Medium,
            w if w >= COMPACT_MIN => Class::Compact,
            w if w >= NARROW_MIN => Class::Narrow,
            w if w >= PHONE_MIN => Class::Phone,
            _ => Class::Tiny,
        }
    }

    pub const ALL: [Class; 6] = [Class::Wide, Class::Medium, Class::Compact, Class::Narrow, Class::Phone, Class::Tiny];

    /// The `AdwBreakpoint` condition of this class. The five are mutually exclusive and cover every width.
    pub fn condition(self) -> &'static str {
        match self {
            Class::Wide => "min-width: 1360px",
            Class::Medium => "min-width: 1040px and max-width: 1359px",
            Class::Compact => "min-width: 720px and max-width: 1039px",
            Class::Narrow => "min-width: 480px and max-width: 719px",
            Class::Phone => "min-width: 360px and max-width: 479px",
            Class::Tiny => "max-width: 359px",
        }
    }

    /// CSS class set on the window.
    pub fn css(self) -> &'static str {
        match self {
            Class::Wide => "w-wide",
            Class::Medium => "w-medium",
            Class::Compact => "w-compact",
            Class::Narrow => "w-narrow",
            Class::Phone => "w-phone",
            Class::Tiny => "w-tiny",
        }
    }

    /// The nav can be docked at full width (and the user can fold it to the rail) only here.
    pub fn nav_can_dock(self) -> bool {
        matches!(self, Class::Wide | Class::Medium)
    }

    /// The 64 px rail is shown: always in Compact, by choice in Wide and Medium.
    pub fn has_rail(self, rail_chosen: bool) -> bool {
        self == Class::Compact || (self.nav_can_dock() && rail_chosen)
    }

    /// The full nav is docked beside the page (not a drawer).
    pub fn nav_docked(self, rail_chosen: bool) -> bool {
        self.nav_can_dock() && !rail_chosen
    }

    pub fn panel_docked(self) -> bool {
        self == Class::Wide
    }

    /// Under 720 px the bar becomes the mini player and Now Playing is a full-window screen (the Android layout).
    pub fn compact_bar(self) -> bool {
        self <= Class::Narrow
    }

    /// Now Playing covers the whole window (header and mini bar included) and slides up over it, with no scrim.
    pub fn player_screen(self) -> bool {
        self.compact_bar()
    }

    pub fn tabs_in_row(self) -> bool {
        self <= Class::Narrow
    }

    /// Album and playlist cover side on their pages.
    pub fn page_cover(self) -> i32 {
        match self {
            Class::Wide | Class::Medium => 240,
            Class::Compact => 200,
            Class::Narrow => 160,
            Class::Phone => 128,
            Class::Tiny => 112,
        }
    }

    /// Volume slider width in the full bar.
    pub fn bar_volume(self) -> i32 {
        if self == Class::Compact {
            120
        } else {
            160
        }
    }
}

/// Width the nav takes from the window layout: the clamped dragged width when docked full, 64 for the rail, nothing when
/// it is hidden (the drawer overlays and takes no layout space).
pub fn nav_width(class: Class, saved: f64, rail_chosen: bool) -> i32 {
    if class.has_rail(rail_chosen) {
        RAIL_W
    } else if class.nav_docked(rail_chosen) {
        clamp_nav(saved)
    } else {
        0
    }
}

/// The dragged nav width, kept in 200..=300.
pub fn clamp_nav(saved: f64) -> i32 {
    (saved.round() as i32).clamp(NAV_MIN, NAV_MAX)
}

/// Width of the Now Playing panel in `class` for a window `window` wide whose nav takes `nav`.
/// Wide: docked, the user's width clamped to 300..=480 and to what leaves the page 740 px. Medium, Compact:
/// an overlay of `clamp(saved, 300, 400)`. Narrow and Phone: the whole window (a full-screen Now Playing).
pub fn panel_width(class: Class, saved: f64, window: i32, nav: i32) -> i32 {
    let saved = (saved.round() as i32).clamp(PANEL_MIN, PANEL_MAX);
    match class {
        Class::Wide => saved.min(window - nav - PAGE_MIN).min(window),
        Class::Medium | Class::Compact => saved.min(OVERLAY_PANEL_MAX).min(window),
        Class::Narrow | Class::Phone | Class::Tiny => window,
    }
}

/// Tile grid columns for a grid `grid_width` px wide (the page minus its 4 px margins).
#[cfg(test)]
pub fn grid_columns(grid_width: i32, class: Class) -> i32 {
    (grid_width / cell_min(class)).max(2)
}

/// Width of the bar's centre cluster (transport + seek): the room between two equal side clusters, 252..=560.
pub fn bar_centre_width(window: i32) -> i32 {
    // card margins 2 x 8, card padding 2 x 8, two 12 px gaps, and a side cluster of at least 204 on each side
    (window - 32 - 24 - 2 * BAR_SIDE_MIN).clamp(BAR_CENTRE_MIN, BAR_CENTRE_MAX)
}

pub const BAR_SIDE_MIN: i32 = 204;
pub const BAR_CENTRE_MIN: i32 = 252;
pub const BAR_CENTRE_MAX: i32 = 560;

/// Widest the full-screen Now Playing column gets (header, cover, controls); wider windows centre it.
pub const SCREEN_COLUMN_MAX: i32 = 520;
/// Side padding of the full-screen Now Playing (Android: 24dp).
pub const SCREEN_PAD: i32 = 24;

/// Side of the cover in the panel: the inner width, capped so the controls (player form) or at least four Up next rows
/// (context form) stay on screen. The player form reserves header 52 + gaps + title row + seek + transport + volume.
pub fn art_side(inner_width: i32, panel_height: i32, player_form: bool) -> i32 {
    let reserved = if player_form { 380 } else { 376 };
    inner_width.min((panel_height - reserved).max(96))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_match_the_table_at_each_boundary() {
        for (w, c) in [
            (1360, Class::Wide),
            (1359, Class::Medium),
            (1040, Class::Medium),
            (1039, Class::Compact),
            (720, Class::Compact),
            (719, Class::Narrow),
            (480, Class::Narrow),
            (479, Class::Phone),
            (360, Class::Phone),
            (359, Class::Tiny),
            (300, Class::Tiny),
            (2600, Class::Wide),
        ] {
            assert_eq!(Class::for_width(w), c, "width {w}");
        }
    }

    #[test]
    fn class_is_monotonic_in_width() {
        let mut prev = Class::for_width(300);
        for w in 300..=2600 {
            let c = Class::for_width(w);
            assert!(c >= prev, "class went down at {w}");
            prev = c;
        }
    }

    #[test]
    fn conditions_are_exclusive_and_cover_every_width() {
        // Re-evaluate each condition string by hand against every width: exactly one matches.
        fn matches(cond: &str, w: i32) -> bool {
            cond.split(" and ").all(|part| {
                let (k, v) = part.split_once(": ").unwrap();
                let v: i32 = v.trim_end_matches("px").parse().unwrap();
                match k {
                    "min-width" => w >= v,
                    "max-width" => w <= v,
                    _ => panic!("{k}"),
                }
            })
        }
        for w in 300..=2600 {
            let hits: Vec<_> = Class::ALL.iter().filter(|c| matches(c.condition(), w)).collect();
            assert_eq!(hits.len(), 1, "width {w}: {hits:?}");
            assert_eq!(*hits[0], Class::for_width(w));
        }
    }

    #[test]
    fn chrome_only_shrinks_going_down() {
        // Rail or nav, then drawer; the panel is docked only in Wide; the compact bar appears once and stays.
        let mut was_compact = false;
        for w in (360..=2000).rev() {
            let c = Class::for_width(w);
            if c.compact_bar() {
                was_compact = true;
            }
            assert!(!was_compact || c.compact_bar(), "bar form came back at {w}");
        }
    }

    #[test]
    fn nav_width_by_class() {
        assert_eq!(nav_width(Class::Wide, 250.0, false), 250);
        assert_eq!(nav_width(Class::Wide, 520.0, false), 300);
        assert_eq!(nav_width(Class::Medium, 10.0, false), 200);
        assert_eq!(nav_width(Class::Wide, 250.0, true), RAIL_W);
        assert_eq!(nav_width(Class::Compact, 250.0, false), RAIL_W);
        assert_eq!(nav_width(Class::Narrow, 250.0, false), 0);
        assert_eq!(nav_width(Class::Phone, 250.0, true), 0);
    }

    #[test]
    fn panel_width_never_leaves_the_page_under_740_or_the_window() {
        for class in Class::ALL {
            let lo = match class {
                Class::Wide => 1360,
                Class::Medium => 1040,
                Class::Compact => 720,
                Class::Narrow => 480,
                Class::Phone => 360,
                Class::Tiny => 300,
            };
            let hi = match class {
                Class::Wide => 2600,
                Class::Medium => 1359,
                Class::Compact => 1039,
                Class::Narrow => 719,
                Class::Phone => 479,
                Class::Tiny => 359,
            };
            for window in lo..=hi {
                for rail in [false, true] {
                    for saved in (0..=2000).step_by(10) {
                        let nav = nav_width(class, 300.0, rail);
                        let p = panel_width(class, saved as f64, window, nav);
                        assert!(p <= window, "{class:?} {window} saved {saved}: {p} wider than the window");
                        assert!(p >= PANEL_MIN.min(window), "{class:?} {window}: {p} too narrow");
                        if class == Class::Wide {
                            assert!(p <= window - nav - PAGE_MIN, "{window} nav {nav} saved {saved}: page under 740");
                            assert!((PANEL_MIN..=PANEL_MAX).contains(&p));
                        }
                        if matches!(class, Class::Medium | Class::Compact) {
                            assert!(p <= OVERLAY_PANEL_MAX);
                            assert!(window - p >= 80, "{class:?} {window}: no scrim left to click");
                        }
                    }
                }
            }
        }
        assert_eq!(panel_width(Class::Wide, 360.0, 1360, 300), 320);
        assert_eq!(panel_width(Class::Wide, 520.0, 1440, 250), 450);
        assert_eq!(panel_width(Class::Wide, 360.0, 1920, 250), 360);
        assert_eq!(panel_width(Class::Phone, 360.0, 400, 0), 400);
        assert_eq!(panel_width(Class::Narrow, 360.0, 600, 0), 600);
    }

    #[test]
    fn grid_columns_match_the_reference_widths() {
        // page width = window - nav - docked panel; the grid is 8 px narrower (4 px margins).
        let cols = |window: i32, class: Class, rail: bool| {
            let nav = nav_width(class, 250.0, rail);
            let panel = if class.panel_docked() { panel_width(class, 360.0, window, nav) } else { 0 };
            grid_columns(window - nav - panel - 8, class)
        };
        assert_eq!(cols(1440, Class::Wide, false), 3);
        assert_eq!(cols(1200, Class::Medium, false), 4);
        assert_eq!(cols(1000, Class::Compact, false), 4);
        assert_eq!(cols(820, Class::Compact, false), 3);
        assert_eq!(cols(640, Class::Narrow, false), 3);
        assert_eq!(cols(400, Class::Phone, false), 2);
        assert_eq!(cols(360, Class::Phone, false), 2);
        assert_eq!(cols(300, Class::Tiny, false), 2);
    }

    #[test]
    fn bar_fits_its_class_lower_bounds() {
        // Compact 720: 16 margins + 16 padding, two 12 px gaps, two side clusters and the centre.
        let c = bar_centre_width(720);
        assert!(c >= BAR_CENTRE_MIN);
        assert!(2 * BAR_SIDE_MIN + c + 24 <= 720 - 32);
        assert_eq!(bar_centre_width(1920), BAR_CENTRE_MAX);
    }

    #[test]
    fn art_never_under_96_and_never_wider_than_the_panel() {
        assert_eq!(art_side(320, 900, false), 320);
        assert_eq!(art_side(320, 600, false), 224);
        assert_eq!(art_side(312, 480, true), 100);
        assert_eq!(art_side(312, 800, true), 312);
        assert_eq!(art_side(320, 400, true), 96);
        assert_eq!(art_side(50, 900, false), 50);
    }
}
