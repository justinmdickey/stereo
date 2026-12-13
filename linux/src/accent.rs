//! The one accent colour: Gold by default, or one of eight curated swatches (Preferences > Appearance). This file is the
//! only place a swatch colour is written down; `assets/style.css` has `{{accent}}`-style placeholders that `css()` fills.
//! The same eight swatches, names and order ship in the Android app (`AccentColor.kt`) and the Widgets app.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

pub const DEFAULT: &str = "Gold";

/// Curated for OLED black: each has at least 4.5:1 against #000.
pub const SWATCHES: [(&str, &str); 8] = [
    ("Gold", "#E9B949"),
    ("Orange", "#F08A4B"),
    ("Red", "#E5646E"),
    ("Pink", "#E883B5"),
    ("Purple", "#A98BFF"),
    ("Blue", "#5B9BF5"),
    ("Teal", "#3CC4B5"),
    ("Green", "#6CC56F"),
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// A swatch's name to its index; unknown or missing names are Gold (an older or newer build wrote them).
pub fn index_of(name: Option<&str>) -> usize {
    SWATCHES.iter().position(|(n, _)| Some(*n) == name).unwrap_or(0)
}

pub fn set_index(i: usize) {
    CURRENT.store(i.min(SWATCHES.len() - 1), Ordering::Relaxed);
}

pub fn index() -> usize {
    CURRENT.load(Ordering::Relaxed)
}

pub fn name() -> &'static str {
    SWATCHES[index()].0
}

fn parse(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim_start_matches('#');
    let v = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    (v(0), v(2), v(4))
}

fn to_hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn lin(c: u8) -> f64 {
    let s = c as f64 / 255.0;
    if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

/// WCAG relative luminance.
pub fn luminance(hex: &str) -> f64 {
    let (r, g, b) = parse(hex);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

pub fn contrast(a: &str, b: &str) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Black or white, whichever reads better on `accent`: gold gets black, a dark blue would get white.
pub fn on_accent(accent: &str) -> &'static str {
    if contrast(accent, "#000000") >= contrast(accent, "#FFFFFF") { "#000000" } else { "#FFFFFF" }
}

/// The accent over black at `f` (0..1): the dim and the two data tones are 25, 47 and 72 percent.
pub fn shade(accent: &str, f: f64) -> String {
    shade_over(accent, f, "#000000")
}

/// The accent over `ground` at `f`: the same mix, for the light theme's ground.
pub fn shade_over(accent: &str, f: f64, ground: &str) -> String {
    let ((r, g, b), (gr, gg, gb)) = (parse(accent), parse(ground));
    let k = |c: u8, g: u8| (g as f64 + (c as f64 - g as f64) * f).round() as u8;
    to_hex((k(r, gr), k(g, gg), k(b, gb)))
}

/// The swatch as foreground on the light ground (text, icons, thin lines): the darker tone that reads 4.5:1 there. Gold
/// stays bright by decision, the others match Android's `AccentColor.LIGHT_TEXT`.
pub const LIGHT_TEXT: [(&str, &str); 8] = [
    ("Gold", "#E9B949"),
    ("Orange", "#AC5002"),
    ("Red", "#C53046"),
    ("Pink", "#B0417D"),
    ("Purple", "#7950D2"),
    ("Blue", "#1A68CC"),
    ("Teal", "#03776D"),
    ("Green", "#017C1C"),
];

/// The accent as foreground in this theme: the swatch itself in dark, `LIGHT_TEXT` in light.
pub fn text_for(name: &str, hex: &'static str, dark: bool) -> &'static str {
    if dark { hex } else { LIGHT_TEXT.iter().find(|(n, _)| *n == name).map(|(_, h)| *h).unwrap_or(hex) }
}

/// The accent moved a fifth of the way to white (hover).
pub fn lighten(accent: &str) -> String {
    let (r, g, b) = parse(accent);
    let k = |c: u8| (c as f64 + (255.0 - c as f64) * 0.2).round() as u8;
    to_hex((k(r), k(g), k(b)))
}

/// Every colour derived from one swatch.
pub struct Tones {
    pub accent: &'static str,
    pub hover: String,
    pub dim: String,
    pub mid: String,
    pub high: String,
    /// The accent at 13 percent over black: the "Wrapped" pill and the listener's chat bubble.
    pub wash: String,
    pub on: &'static str,
    pub rgb: String,
    /// The accent as text and icons: `LIGHT_TEXT` in the light theme.
    pub text: &'static str,
    pub pal: &'static crate::theme::Palette,
}

fn tones_for(i: usize) -> &'static Tones {
    tones_in(i, crate::theme::is_dark())
}

/// Swatch `i`'s tones in one theme: the derived tones mix over that theme's ground.
pub fn tones_in(i: usize, dark: bool) -> &'static Tones {
    static ALL: OnceLock<[Vec<Tones>; 2]> = OnceLock::new();
    let both = ALL.get_or_init(|| {
        let build = |dark: bool| -> Vec<Tones> {
            let pal = if dark { &crate::theme::DARK } else { &crate::theme::LIGHT };
            SWATCHES
                .iter()
                .map(|(name, hex)| {
                    let (r, g, b) = parse(hex);
                    let over = |f: f64| shade_over(hex, f, pal.bg);
                    Tones {
                        accent: hex,
                        hover: lighten(hex),
                        dim: over(0.25),
                        mid: over(0.47),
                        high: over(0.72),
                        wash: over(pal.wash),
                        on: on_accent(hex),
                        rgb: format!("{r},{g},{b}"),
                        text: text_for(name, hex, dark),
                        pal,
                    }
                })
                .collect()
        };
        [build(true), build(false)]
    });
    &both[if dark { 0 } else { 1 }][i]
}

/// The live swatch's tones.
pub fn tones() -> &'static Tones {
    tones_for(index())
}

/// `assets/style.css` with the live accent filled in.
pub fn css() -> String {
    css_for(include_str!("../assets/style.css"), tones())
}

pub fn css_for(template: &str, t: &Tones) -> String {
    let p = t.pal;
    template
        .replace("{{accent_text}}", t.text)
        .replace("{{accent_rgb}}", &t.rgb)
        .replace("{{accent_hover}}", &t.hover)
        .replace("{{accent_wash}}", &t.wash)
        .replace("{{on_accent}}", t.on)
        .replace("{{accent}}", t.accent)
        .replace("{{bg}}", p.bg)
        .replace("{{surface}}", p.surface)
        .replace("{{raised}}", p.raised)
        .replace("{{hairline}}", p.hairline)
        .replace("{{track}}", p.track)
        .replace("{{text_hover}}", p.text_hover)
        .replace("{{text2}}", p.text_secondary)
        .replace("{{text}}", p.text)
        .replace("{{muted}}", p.muted)
        .replace("{{error}}", p.error)
        .replace("{{success}}", p.success)
        .replace("{{warning}}", p.warning)
        .replace("{{ink_rgb}}", p.ink_rgb)
        .replace("{{a16}}", p.a16)
        .replace("{{a22}}", p.a22)
        .replace("{{scrim}}", p.scrim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_swatches_gold_first() {
        assert_eq!(SWATCHES.len(), 8);
        assert_eq!(SWATCHES[0], ("Gold", "#E9B949"));
        let names: Vec<_> = SWATCHES.iter().map(|s| s.0).collect();
        assert_eq!(names, ["Gold", "Orange", "Red", "Pink", "Purple", "Blue", "Teal", "Green"]);
    }

    #[test]
    fn every_swatch_reads_on_black() {
        for (n, hex) in SWATCHES {
            assert!(contrast(hex, "#000000") >= 4.5, "{n}");
        }
    }

    #[test]
    fn on_accent_picks_the_better_contrast() {
        for (n, hex) in SWATCHES {
            let pick = on_accent(hex);
            let other = if pick == "#000000" { "#FFFFFF" } else { "#000000" };
            assert!(contrast(hex, pick) >= contrast(hex, other), "{n}");
        }
        assert_eq!(on_accent("#E9B949"), "#000000");
        assert_eq!(on_accent("#1B2A6B"), "#FFFFFF");
    }

    #[test]
    fn gold_tones_match_the_old_hardcoded_ones() {
        let near = |a: &str, b: &str| {
            let (x, y) = (parse(a), parse(b));
            x.0.abs_diff(y.0) <= 2 && x.1.abs_diff(y.1) <= 2 && x.2.abs_diff(y.2) <= 2
        };
        assert!(near(&shade("#E9B949", 0.25), "#3A2F14"));
        assert!(near(&shade("#E9B949", 0.47), "#6E5822"));
        assert!(near(&shade("#E9B949", 0.72), "#A98634"));
    }

    #[test]
    fn unknown_name_is_gold_and_choice_selects_tones() {
        assert_eq!(index_of(None), 0);
        assert_eq!(index_of(Some("Chartreuse")), 0);
        assert_eq!(index_of(Some("Blue")), 5);
        // (the live index is process-wide state other tests read, so only pure functions are exercised here)
        let blue = tones_for(index_of(Some("Blue")));
        assert_eq!(blue.accent, "#5B9BF5");
        let css = css_for(include_str!("../assets/style.css"), blue);
        assert!(css.contains("#5B9BF5") && !css.contains("{{") && !css.to_uppercase().contains("E9B949"));
        assert_eq!(tones_for(0).accent, "#E9B949");
    }

    #[test]
    fn stylesheet_has_no_gold_literals_and_every_placeholder_is_known() {
        let raw = include_str!("../assets/style.css");
        let up = raw.to_uppercase();
        for lit in ["E9B949", "F4CB6B", "1E1A0E", "233,185,73"] {
            assert!(!up.contains(lit), "style.css still hardcodes {lit}: use a {{{{placeholder}}}}");
        }
        assert!(!css_for(raw, tones_for(0)).contains("{{"));
    }

    #[test]
    fn accent_text_per_swatch_per_theme() {
        for (i, (name, hex)) in SWATCHES.iter().enumerate() {
            assert_eq!(tones_in(i, true).text, *hex, "{name} dark");
            let l = tones_in(i, false).text;
            if *name == "Gold" {
                assert_eq!(l, "#E9B949");
            } else {
                assert!(contrast(l, "#FFFFFF") >= 4.5 && contrast(l, crate::theme::LIGHT.bg) >= 4.0, "{name} {l}");
            }
        }
        assert_eq!(tones_in(5, false).text, "#1A68CC");
    }

    #[test]
    fn light_tones_mix_over_the_light_ground() {
        let (d, l) = (tones_in(0, true), tones_in(0, false));
        assert_eq!(d.dim, shade("#E9B949", 0.25));
        assert_ne!(l.dim, d.dim);
        assert!(luminance(&l.dim) > luminance(&d.dim) && luminance(&l.wash) > 0.5);
    }

    #[test]
    fn both_themes_fill_every_placeholder_and_light_has_no_dark_neutrals() {
        let raw = include_str!("../assets/style.css");
        for dark in [true, false] {
            let css = css_for(raw, tones_in(0, dark));
            assert!(!css.contains("{{"), "dark={dark}");
        }
        let light = css_for(raw, tones_in(5, false));
        assert!(light.contains("#F1F1EE") && light.contains("#1A68CC"));
    }

    #[test]
    fn stylesheet_only_writes_neutral_literals_on_pictures() {
        let neutral = ["#000000", "#0E0E0E", "#141414", "#1A1A1A", "#262626", "#F2F2F2", "#A6A6A6", "#8C8C8C", "#FFFFFF"];
        for (n, line) in include_str!("../assets/style.css").lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("/*") || line.contains("/*pic*/") {
                continue;
            }
            for lit in neutral {
                assert!(!line.to_uppercase().contains(lit), "style.css:{} has {lit} off a picture: use a placeholder", n + 1);
            }
        }
    }
}
