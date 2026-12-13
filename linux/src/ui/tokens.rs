//! Design tokens (docs/design.md, "Colours"): the stats charts and Wrapped cards draw with these. `DATA_MID` and
//! `DATA_HIGH` are data-only tones for marks, never for text.

// Neutrals follow the live theme (`crate::theme`, Preferences > Appearance > Theme); call these at draw time.
pub fn bg() -> &'static str {
    crate::theme::palette().bg
}
pub fn track() -> &'static str {
    crate::theme::palette().track
}
pub fn text() -> &'static str {
    crate::theme::palette().text
}
pub fn text_secondary() -> &'static str {
    crate::theme::palette().text_secondary
}
pub fn muted() -> &'static str {
    crate::theme::palette().muted
}
/// The accent as text and icons (darker than the swatch in the light theme).
pub fn accent_text() -> &'static str {
    crate::accent::tones().text
}

// The accent and the tones derived from it follow the live swatch (`crate::accent`, Preferences > Appearance).
/// The accent colour, Gold by default.
pub fn accent() -> &'static str {
    crate::accent::tones().accent
}
/// Text and icons on an accent fill.
pub fn on_accent() -> &'static str {
    crate::accent::tones().on
}
/// Data marks: the quiet bars of a chart (the peak is `accent()`).
pub fn data_mid() -> &'static str {
    &crate::accent::tones().mid
}
pub fn data_high() -> &'static str {
    &crate::accent::tones().high
}
/// The listening clock's five steps, empty to busiest.
pub fn clock_steps() -> [&'static str; 5] {
    [crate::theme::palette().raised, &crate::accent::tones().dim, data_mid(), data_high(), accent()]
}

pub fn rgb(hex: &str) -> (f64, f64, f64) {
    let h = hex.trim_start_matches('#');
    let v = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f64 / 255.0;
    (v(0), v(2), v(4))
}

pub fn set(cr: &gtk::cairo::Context, hex: &str) {
    let (r, g, b) = rgb(hex);
    cr.set_source_rgb(r, g, b);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parses() {
        assert_eq!(rgb("#000000"), (0.0, 0.0, 0.0));
        let (r, g, b) = rgb(accent());
        assert!((r - 233.0 / 255.0).abs() < 1e-9 && (g - 185.0 / 255.0).abs() < 1e-9 && (b - 73.0 / 255.0).abs() < 1e-9);
        assert_eq!(clock_steps().len(), 5);
        // derived from the accent (25/47/72 percent), within a unit of the old hardcoded gold tones
        assert_eq!(data_mid(), crate::accent::shade("#E9B949", 0.47));
        assert_eq!(data_high(), crate::accent::shade("#E9B949", 0.72));
    }
}
