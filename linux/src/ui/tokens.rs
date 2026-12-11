//! Design tokens (docs/design.md, "Colours"): the stats charts and Wrapped cards draw with these. `DATA_MID` and
//! `DATA_HIGH` are data-only tones for marks, never for text.

pub const BG: &str = "#000000";
pub const SURFACE: &str = "#141414";
pub const TRACK: &str = "#262626";
pub const ACCENT: &str = "#E9B949";
pub const TEXT: &str = "#F2F2F2";
pub const TEXT_SECONDARY: &str = "#A6A6A6";
pub const MUTED: &str = "#8C8C8C";
/// Data marks: the quiet bars of a chart (the peak is `ACCENT`).
pub const DATA_MID: &str = "#6E5822";
pub const DATA_HIGH: &str = "#A98634";
/// The listening clock's five steps, empty to busiest.
pub const CLOCK_STEPS: [&str; 5] = ["#141414", "#3A2F14", DATA_MID, DATA_HIGH, ACCENT];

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
        let (r, g, b) = rgb(ACCENT);
        assert!((r - 233.0 / 255.0).abs() < 1e-9 && (g - 185.0 / 255.0).abs() < 1e-9 && (b - 73.0 / 255.0).abs() < 1e-9);
        assert_eq!(CLOCK_STEPS.len(), 5);
        assert_eq!(DATA_MID, "#6E5822");
        assert_eq!(DATA_HIGH, "#A98634");
    }
}
