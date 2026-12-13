//! Charts and text for the stats page and the Wrapped cards, drawn with cairo from a context and a size, so the page,
//! the card player and the 1080x1920 share image use the same code. There is no pangocairo here, so text uses cairo's
//! toy API (select_font_face, text_extents) with fit-to-width and wrapping helpers.

use gtk::cairo::{Context, FontSlant, FontWeight};

use super::tokens::{self as tok, set};

pub fn font(cr: &Context, size: f64, bold: bool) {
    cr.select_font_face("Sans", FontSlant::Normal, if bold { FontWeight::Bold } else { FontWeight::Normal });
    cr.set_font_size(size);
}

pub fn text_width(cr: &Context, s: &str, size: f64, bold: bool) -> f64 {
    font(cr, size, bold);
    cr.text_extents(s).map(|e| e.x_advance()).unwrap_or(0.0)
}

/// `s`, cut with an ellipsis so it fits `max_w`.
pub fn fit(cr: &Context, s: &str, size: f64, bold: bool, max_w: f64) -> String {
    if text_width(cr, s, size, bold) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>() + "\u{2026}";
        if text_width(cr, &t, size, bold) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_string() + "\u{2026}"
}

/// Greedy word wrap to `max_w`, at most `max_lines` lines (the last one gets an ellipsis).
pub fn wrap(cr: &Context, s: &str, size: f64, bold: bool, max_w: f64, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let trial = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if text_width(cr, &trial, size, bold) <= max_w || cur.is_empty() {
            cur = trial;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.len() > max_lines {
        let rest = lines[max_lines - 1..].join(" ");
        lines.truncate(max_lines - 1);
        lines.push(rest);
    }
    lines.iter().map(|l| fit(cr, l, size, bold, max_w)).collect()
}

/// Draws `s` with its baseline at `y`. `align`: 0 left, 1 centre, 2 right of `x`. Returns the width.
#[allow(clippy::too_many_arguments)]
pub fn text(cr: &Context, s: &str, x: f64, y: f64, size: f64, bold: bool, hex: &str, align: u8) -> f64 {
    font(cr, size, bold);
    let w = cr.text_extents(s).map(|e| e.x_advance()).unwrap_or(0.0);
    let x0 = match align {
        1 => x - w / 2.0,
        2 => x - w,
        _ => x,
    };
    set(cr, hex);
    cr.move_to(x0, y);
    let _ = cr.show_text(s);
    w
}

pub fn rounded(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * std::f64::consts::FRAC_PI_2);
    cr.close_path();
}

/// A proportion bar: the #262626 track and the fill.
pub fn bar(cr: &Context, w: f64, h: f64, frac: f64, fill: &str) {
    set(cr, tok::track());
    rounded(cr, 0.0, 0.0, w, h, h / 2.0);
    let _ = cr.fill();
    let fw = (w * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { h } else { 0.0 });
    if fw > 0.0 {
        set(cr, fill);
        rounded(cr, 0.0, 0.0, fw, h, h / 2.0);
        let _ = cr.fill();
    }
}

/// Index of the tallest bar (the first of equals), `None` when every value is zero.
pub fn peak_index(vals: &[f64]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, v) in vals.iter().enumerate() {
        if *v > 0.0 && best.is_none_or(|b| *v > vals[b]) {
            best = Some(i);
        }
    }
    best
}

/// Bars with the peak in accent and the rest in DATA_MID; `labels` sit under the bars that have one.
pub fn activity(cr: &Context, w: f64, h: f64, vals: &[f64], labels: &[Option<String>]) {
    let n = vals.len().max(1) as f64;
    let label_h = if labels.iter().any(|l| l.is_some()) { 18.0 } else { 0.0 };
    let ch = (h - label_h).max(1.0);
    let max = vals.iter().cloned().fold(0.0, f64::max);
    let slot = w / n;
    let bw = (slot * 0.68).clamp(2.0, 28.0);
    let peak = peak_index(vals);
    for (i, v) in vals.iter().enumerate() {
        let x = slot * i as f64 + (slot - bw) / 2.0;
        let bh = if max > 0.0 && *v > 0.0 { (ch * v / max).max(3.0) } else { 2.0 };
        set(cr, if Some(i) == peak { tok::accent() } else if *v > 0.0 { tok::data_mid() } else { tok::track() });
        rounded(cr, x, ch - bh, bw, bh, (bw / 4.0).min(3.0));
        let _ = cr.fill();
        if let Some(Some(l)) = labels.get(i) {
            let tw = text_width(cr, l, 11.0, false);
            let cx = (slot * i as f64 + slot / 2.0).clamp(tw / 2.0, w - tw / 2.0);
            text(cr, l, cx, h - 4.0, 11.0, false, tok::muted(), 1);
        }
    }
}

/// The 7x24 listening clock in five steps. Row 0 is Monday.
pub fn clock(cr: &Context, w: f64, h: f64, grid: &[Vec<f64>]) {
    let left = 16.0;
    let bottom = 16.0;
    let cw = (w - left) / 24.0;
    let ch = (h - bottom) / 7.0;
    let max = grid.iter().flatten().cloned().fold(0.0, f64::max);
    for (d, row) in grid.iter().take(7).enumerate() {
        text(cr, ["M", "T", "W", "T", "F", "S", "S"][d], 0.0, ch * d as f64 + ch * 0.5 + 4.0, 11.0, false, tok::muted(), 0);
        for hr in 0..24 {
            let v = row.get(hr).copied().unwrap_or(0.0);
            set(cr, tok::clock_steps()[clock_step(v, max)]);
            rounded(cr, left + cw * hr as f64 + 1.0, ch * d as f64 + 1.0, cw - 2.0, ch - 2.0, 3.0);
            let _ = cr.fill();
        }
    }
    for (hr, l) in [(0, "12a"), (6, "6a"), (12, "12p"), (18, "6p")] {
        text(cr, l, left + cw * hr as f64, h - 2.0, 11.0, false, tok::muted(), 0);
    }
}

/// 0 = nothing, 1..=4 by share of the busiest cell.
pub fn clock_step(v: f64, max: f64) -> usize {
    if v <= 0.0 || max <= 0.0 {
        0
    } else {
        ((4.0 * v / max).ceil() as usize).clamp(1, 4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_and_steps() {
        assert_eq!(peak_index(&[0.0, 3.0, 9.0, 9.0]), Some(2));
        assert_eq!(peak_index(&[0.0, 0.0]), None);
        assert_eq!(clock_step(0.0, 10.0), 0);
        assert_eq!(clock_step(1.0, 10.0), 1);
        assert_eq!(clock_step(10.0, 10.0), 4);
        assert_eq!(clock_step(5.0, 10.0), 2);
    }
}
