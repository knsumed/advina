//! Magic Lamp: a minimized window is cut into thin horizontal strips that
//! narrow into a funnel and pour into a point (the dock, or the bottom of
//! the screen), like a genie going back into its lamp. Bringing the window
//! back plays it the other way. Pure geometry here; render.rs draws it.

/// Strips a window is cut into.
pub const STRIPS: usize = 48;

/// Where one strip of the window is drawn: the rows it takes from the
/// window (`src_y0..src_y1`), and where they go (`dst_y0..dst_y1`, centred
/// on `dst_cx`, `dst_w` wide).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pub src_y0: i32,
    pub src_y1: i32,
    pub dst_cx: f64,
    pub dst_w: f64,
    pub dst_y0: f64,
    pub dst_y1: f64,
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// The strips of a window at `(x, y)` sized `w`×`h`, `e` of the way into
/// the lamp at `target` (0: as it is, 1: gone), the funnel ending `tip`
/// wide. Rows nearest the target go first; each row narrows a little
/// before it moves, which bends the sides into the genie's curve.
pub fn strips(x: f64, y: f64, w: f64, h: f64, target: (f64, f64), tip: f64, e: f64) -> Vec<Strip> {
    let (tx, ty) = target;
    let down = ty >= y + h / 2.0;
    let e = e.clamp(0.0, 1.0);
    let row = |v: f64| -> (f64, f64, f64) {
        let lead = if down { v } else { 1.0 - v };
        let travel = smooth(e * 2.0 - (1.0 - lead));
        let squeeze = smooth(e * 2.4 - (1.0 - lead) * 1.2);
        let ry = lerp(y + v * h, ty, travel);
        let cx = lerp(x + w / 2.0, tx, squeeze);
        let width = lerp(w, tip.min(w), squeeze);
        (ry, cx, width)
    };
    let mut out = Vec::with_capacity(STRIPS);
    for i in 0..STRIPS {
        let v0 = i as f64 / STRIPS as f64;
        let v1 = (i + 1) as f64 / STRIPS as f64;
        let src_y0 = (y + v0 * h).round() as i32;
        let src_y1 = (y + v1 * h).round() as i32;
        if src_y1 <= src_y0 {
            continue;
        }
        let (dst_y0, _, _) = row(v0);
        let (dst_y1, _, _) = row(v1);
        let (_, cx, width) = row((v0 + v1) / 2.0);
        if dst_y1 - dst_y0 < 0.25 || width < 0.5 {
            continue;
        }
        out.push(Strip {
            src_y0,
            src_y1,
            dst_cx: cx,
            dst_w: width,
            dst_y0,
            dst_y1,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_at_the_start() {
        let s = strips(100.0, 50.0, 400.0, 280.0, (300.0, 1000.0), 40.0, 0.0);
        assert_eq!(s.len(), STRIPS);
        for st in &s {
            assert!((st.dst_w - 400.0).abs() < 1e-9);
            assert!((st.dst_cx - 300.0).abs() < 1e-9);
            assert!((st.dst_y0 - st.src_y0 as f64).abs() < 1.0);
        }
        assert_eq!(s[0].src_y0, 50);
        assert_eq!(s.last().unwrap().src_y1, 330);
    }

    #[test]
    fn gone_at_the_end() {
        assert!(strips(100.0, 50.0, 400.0, 280.0, (300.0, 1000.0), 40.0, 1.0).is_empty());
    }

    #[test]
    fn bottom_goes_first_and_narrows_into_a_funnel() {
        let s = strips(100.0, 50.0, 400.0, 280.0, (700.0, 1000.0), 40.0, 0.35);
        let (top, bottom) = (s.first().unwrap(), s.last().unwrap());
        // The bottom is narrower and closer to the lamp than the top.
        assert!(bottom.dst_w < top.dst_w);
        assert!(bottom.dst_cx > top.dst_cx);
        assert!(bottom.dst_y1 > 330.0);
        // Strips stay in order and never turn over.
        for p in s.windows(2) {
            assert!(p[1].dst_y0 >= p[0].dst_y0 - 1e-6);
        }
        for st in &s {
            assert!(st.dst_y1 > st.dst_y0);
        }
    }

    #[test]
    fn a_target_above_pulls_the_top_first() {
        let s = strips(100.0, 400.0, 400.0, 280.0, (300.0, 0.0), 40.0, 0.35);
        let (top, bottom) = (s.first().unwrap(), s.last().unwrap());
        assert!(top.dst_w < bottom.dst_w);
        assert!(top.dst_y0 < 400.0);
    }
}
