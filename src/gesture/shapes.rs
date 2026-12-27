//! Pure-Rust single-stroke shape gesture recognizer for EdgeTap.
//!
//! Recognizes 10 upright touchpad patterns (`Circle`, `Square`, `Triangle`, `Z`, `W`, `N`, `M`,
//! `V`, `U`, `S`) using orientation-preserving `$1` template matching with geometric disambiguation:
//! - Zero external crates, zero heap allocations per frame beyond the capped stroke buffer (`<= 192` pts)
//! - Accepts CW/CCW closed loops from any starting point and forward/reverse open strokes
//! - Never confuses rotated letters (`Z` vs `N`, `M` vs `W`) or `V` vs `U` or `Circle` vs `Square`
//! - Rejects tiny nudges, straight lines, and ambiguous scribbles cleanly
//! - Never logs or persists raw stroke coordinates (buffer cleared immediately on lift/cancel)

use crate::events::ShapeKind;

const RESAMPLE_N: usize = 32;
pub const MAX_SHAPE_POINTS: usize = 192;
const MIN_SAMPLE_STEP: f32 = 0.015;
const MIN_PATH_LEN: f32 = 0.35;
const MIN_DURATION_MS: u64 = 80;
const MAX_DURATION_MS: u64 = 2500;
const MIN_ASPECT_RATIO: f32 = 0.22;
const MAX_CLOSED_GAP_RATIO: f32 = 0.42;
const MIN_OPEN_GAP_RATIO: f32 = 0.20;
const MAX_DIST_SCALE: f32 = 0.78;
const MIN_RUNNER_UP_MARGIN: f32 = 0.025;
const SKEW_ANGLES_RAD: [f32; 3] = [-0.20, 0.0, 0.20]; // ~±11.5° natural wrist tilt tolerance

/// Lightweight stroke accumulator held inside `GestureEngine` and cleared immediately on lift/reset.
#[derive(Debug, Clone, Default)]
pub struct ShapeStroke {
    contact_id: u32,
    start_ms: u64,
    points: Vec<(f32, f32)>,
}

impl ShapeStroke {
    pub fn begin(&mut self, contact_id: u32, x: f32, y: f32, now_ms: u64) {
        self.contact_id = contact_id;
        self.start_ms = now_ms;
        self.points.clear();
        self.points.push((x, y));
    }

    pub fn is_active(&self) -> bool {
        !self.points.is_empty()
    }

    pub fn contact_id(&self) -> u32 {
        self.contact_id
    }

    pub fn push(&mut self, x: f32, y: f32) {
        if self.points.is_empty() || self.points.len() >= MAX_SHAPE_POINTS {
            return;
        }
        let last = self.points[self.points.len() - 1];
        if dist(last, (x, y)) >= MIN_SAMPLE_STEP {
            self.points.push((x, y));
        }
    }

    pub fn finish(
        &mut self,
        x: f32,
        y: f32,
        now_ms: u64,
        min_size_ratio: f32,
        min_confidence: f32,
    ) -> Option<(ShapeKind, f32)> {
        if self.points.is_empty() {
            return None;
        }
        let last = self.points[self.points.len() - 1];
        if self.points.len() < MAX_SHAPE_POINTS && dist(last, (x, y)) > 0.002 {
            self.points.push((x, y));
        }
        let dur = now_ms.saturating_sub(self.start_ms);
        let res = if (MIN_DURATION_MS..=MAX_DURATION_MS).contains(&dur) {
            recognize_shape(&self.points, min_size_ratio, min_confidence)
        } else {
            None
        };
        self.points.clear();
        res
    }

    pub fn clear(&mut self) {
        self.points.clear();
    }
}

/// Recognize a drawn normalized touchpad stroke `(x, y)` in `0.0..=1.0` (`y` increases downward).
pub fn recognize_shape(
    raw: &[(f32, f32)],
    min_size_ratio: f32,
    min_confidence: f32,
) -> Option<(ShapeKind, f32)> {
    if raw.len() < 4 || raw.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return None;
    }

    let len = path_length(raw);
    if len < MIN_PATH_LEN {
        return None;
    }

    let (min_x, max_x, min_y, max_y) = bbox(raw);
    let bw = max_x - min_x;
    let bh = max_y - min_y;
    let max_dim = bw.max(bh);
    let min_dim = bw.min(bh);
    if max_dim < min_size_ratio.clamp(0.08, 0.70) || max_dim <= 1e-4 {
        return None;
    }
    // Reject straight single-axis swipes so scrolling/flicks never trigger letters.
    if (min_dim / max_dim) < MIN_ASPECT_RATIO {
        return None;
    }

    let diag = bw.hypot(bh).max(1e-4);
    let close_ratio = dist(raw[0], raw[raw.len() - 1]) / diag;

    let resampled = resample(raw, RESAMPLE_N);
    let norm = normalize_points(&resampled);
    let mut rev = norm;
    rev.reverse();

    let is_closed = close_ratio <= MAX_CLOSED_GAP_RATIO;
    let is_open = close_ratio >= MIN_OPEN_GAP_RATIO;

    let radial_cv = radial_coeff_variation(&norm);
    let corners = count_sharp_corners(&norm, 0.88); // ~50 deg corner threshold
    let bottom_spread = bottom_band_width_ratio(&norm);
    let min_conf = min_confidence.clamp(0.45, 0.96);

    let mut best: Option<(ShapeKind, f32)> = None;
    let mut second_best = 0.0f32;

    for shape in ShapeKind::ALL {
        let mut score = if is_closed_shape(shape) {
            if !is_closed {
                continue;
            }
            let tpl = canonical_template(shape);
            let mut best_d = f32::MAX;
            for cand in [&norm, &rev] {
                for &shift in &[0usize, 4, 8, 12, 16, 20, 24, 28] {
                    let d = min_skew_distance(cand, shift, &tpl);
                    if d < best_d {
                        best_d = d;
                    }
                }
            }
            let mut s = (1.0 - best_d / MAX_DIST_SCALE).clamp(0.0, 1.0);
            // Geometric disambiguation between smooth Circle, 4-corner Square, and 3-corner Triangle
            match shape {
                ShapeKind::Circle => {
                    if radial_cv < 0.115 && corners <= 1 {
                        s += 0.09;
                    } else if corners >= 3 || radial_cv > 0.19 {
                        s -= 0.12;
                    }
                }
                ShapeKind::Square => {
                    if corners == 4 {
                        s += 0.09;
                    } else if radial_cv < 0.095 && corners <= 1 {
                        s -= 0.11;
                    } else if corners == 3 {
                        s -= 0.08;
                    }
                }
                ShapeKind::Triangle => {
                    if corners == 3 {
                        s += 0.10;
                    } else if radial_cv < 0.11 && corners <= 1 {
                        s -= 0.12;
                    }
                }
                _ => {}
            }
            s.clamp(0.0, 1.0)
        } else {
            if !is_open {
                continue;
            }
            let tpl = canonical_template(shape);
            let d_fwd = min_skew_distance(&norm, 0, &tpl);
            let d_rev = min_skew_distance(&rev, 0, &tpl);
            let mut s = (1.0 - d_fwd.min(d_rev) / MAX_DIST_SCALE).clamp(0.0, 1.0);
            // Geometric disambiguation between sharp-bottom V and rounded-bowl U
            match shape {
                ShapeKind::U => {
                    if bottom_spread >= 0.44 {
                        s += 0.08;
                    } else if bottom_spread <= 0.30 {
                        s -= 0.09;
                    }
                }
                ShapeKind::V => {
                    if bottom_spread <= 0.32 {
                        s += 0.08;
                    } else if bottom_spread >= 0.48 {
                        s -= 0.09;
                    }
                }
                // Extra safeguard: S has smooth turns while Z has sharp top-right/bottom-left elbows
                ShapeKind::S if corners >= 2 => {
                    let top_bar_flat = segment_horizontal_span(&norm, 0, 8) >= 0.55;
                    let bot_bar_flat = segment_horizontal_span(&norm, 23, 31) >= 0.55;
                    if top_bar_flat && bot_bar_flat {
                        s -= 0.06;
                    }
                }
                ShapeKind::Z => {
                    let top_bar_flat = segment_horizontal_span(&norm, 0, 9) >= 0.55;
                    let bot_bar_flat = segment_horizontal_span(&norm, 22, 31) >= 0.55;
                    if top_bar_flat && bot_bar_flat && corners >= 2 {
                        s += 0.06;
                    }
                }
                _ => {}
            }
            s.clamp(0.0, 1.0)
        };

        if shape == ShapeKind::Square && is_closed && corners >= 5 {
            score = (score - 0.04).clamp(0.0, 1.0);
        }

        match best {
            None => best = Some((shape, score)),
            Some((_, bs)) if score > bs => {
                second_best = bs;
                best = Some((shape, score));
            }
            Some(_) if score > second_best => second_best = score,
            _ => {}
        }
    }

    let (winner, score) = best?;
    if score < min_conf {
        return None;
    }
    if second_best > 0.0 && (score - second_best) < MIN_RUNNER_UP_MARGIN {
        return None;
    }
    Some((winner, score))
}

fn is_closed_shape(shape: ShapeKind) -> bool {
    matches!(
        shape,
        ShapeKind::Circle | ShapeKind::Square | ShapeKind::Triangle
    )
}

fn canonical_template(shape: ShapeKind) -> [(f32, f32); RESAMPLE_N] {
    let raw: Vec<(f32, f32)> = match shape {
        ShapeKind::Circle => (0..=32)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + (i as f32 / 32.0) * std::f32::consts::TAU;
                (0.5 + 0.45 * a.cos(), 0.5 + 0.45 * a.sin())
            })
            .collect(),
        ShapeKind::Square => vec![
            (0.08, 0.08),
            (0.92, 0.08),
            (0.92, 0.92),
            (0.08, 0.92),
            (0.08, 0.08),
        ],
        ShapeKind::Triangle => vec![(0.50, 0.08), (0.94, 0.90), (0.06, 0.90), (0.50, 0.08)],
        ShapeKind::Z => vec![(0.08, 0.12), (0.92, 0.12), (0.08, 0.88), (0.92, 0.88)],
        ShapeKind::W => vec![
            (0.04, 0.10),
            (0.27, 0.90),
            (0.50, 0.34),
            (0.73, 0.90),
            (0.96, 0.10),
        ],
        ShapeKind::N => vec![(0.12, 0.90), (0.12, 0.10), (0.88, 0.90), (0.88, 0.10)],
        ShapeKind::M => vec![
            (0.06, 0.90),
            (0.06, 0.10),
            (0.50, 0.62),
            (0.94, 0.10),
            (0.94, 0.90),
        ],
        ShapeKind::V => vec![(0.10, 0.10), (0.50, 0.90), (0.90, 0.10)],
        ShapeKind::U => {
            let mut pts = vec![(0.14, 0.10), (0.14, 0.56)];
            for i in 1..15 {
                let t = i as f32 / 14.0;
                let a = std::f32::consts::PI * (1.0 - t); // pi -> 0 (left bottom -> right bottom)
                pts.push((0.50 + 0.36 * a.cos(), 0.56 + 0.34 * a.sin()));
            }
            pts.push((0.86, 0.56));
            pts.push((0.86, 0.10));
            pts
        }
        ShapeKind::S => vec![
            (0.84, 0.18),
            (0.70, 0.08),
            (0.46, 0.06),
            (0.22, 0.14),
            (0.14, 0.28),
            (0.22, 0.42),
            (0.50, 0.50),
            (0.78, 0.58),
            (0.86, 0.72),
            (0.76, 0.86),
            (0.52, 0.94),
            (0.28, 0.92),
            (0.14, 0.82),
        ],
    };
    let rs = resample(&raw, RESAMPLE_N);
    normalize_points(&rs)
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn path_length(pts: &[(f32, f32)]) -> f32 {
    pts.windows(2).map(|w| dist(w[0], w[1])).sum()
}

fn bbox(pts: &[(f32, f32)]) -> (f32, f32, f32, f32) {
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for &(x, y) in pts {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (min_x, max_x, min_y, max_y)
}

fn resample(pts: &[(f32, f32)], n: usize) -> [(f32, f32); RESAMPLE_N] {
    let mut out = [(0.0f32, 0.0f32); RESAMPLE_N];
    if pts.is_empty() {
        return out;
    }
    let total = path_length(pts);
    let interval = total / (n.saturating_sub(1).max(1) as f32);
    if interval <= 1e-6 {
        out.fill(pts[0]);
        return out;
    }
    out[0] = pts[0];
    let mut out_idx = 1usize;
    let mut acc = 0.0f32;
    let mut prev = pts[0];
    for &cur in &pts[1..] {
        let seg = dist(prev, cur);
        if seg <= 1e-6 {
            continue;
        }
        let mut p = prev;
        let mut rem = seg;
        while acc + rem >= interval && out_idx < RESAMPLE_N {
            let need = interval - acc;
            let t = (need / rem).clamp(0.0, 1.0);
            let q = (p.0 + t * (cur.0 - p.0), p.1 + t * (cur.1 - p.1));
            out[out_idx] = q;
            out_idx += 1;
            p = q;
            rem -= need;
            acc = 0.0;
        }
        acc += rem;
        prev = cur;
    }
    let last = pts[pts.len() - 1];
    while out_idx < RESAMPLE_N {
        out[out_idx] = last;
        out_idx += 1;
    }
    out
}

fn normalize_points(pts: &[(f32, f32); RESAMPLE_N]) -> [(f32, f32); RESAMPLE_N] {
    let (min_x, max_x, min_y, max_y) = bbox(pts);
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let bw = (max_x - min_x).max(1e-4);
    let bh = (max_y - min_y).max(1e-4);
    let max_dim = bw.max(bh);
    // Gently accommodate wide laptop touchpads while keeping aspect distinctness for narrow shapes.
    let aspect = (bw.min(bh) / max_dim).clamp(0.0, 1.0);
    let sx = if aspect >= 0.42 {
        0.7 * (1.0 / bw) + 0.3 * (1.0 / max_dim)
    } else {
        1.0 / max_dim
    };
    let sy = if aspect >= 0.42 {
        0.7 * (1.0 / bh) + 0.3 * (1.0 / max_dim)
    } else {
        1.0 / max_dim
    };
    let mut out = [(0.0f32, 0.0f32); RESAMPLE_N];
    for i in 0..RESAMPLE_N {
        out[i] = ((pts[i].0 - cx) * sx, (pts[i].1 - cy) * sy);
    }
    out
}

fn min_skew_distance(
    cand: &[(f32, f32); RESAMPLE_N],
    shift: usize,
    tpl: &[(f32, f32); RESAMPLE_N],
) -> f32 {
    let mut best = f32::MAX;
    for &ang in &SKEW_ANGLES_RAD {
        let (sn, cs) = ang.sin_cos();
        let mut sum = 0.0f32;
        for (i, tpt) in tpl.iter().enumerate() {
            let p = cand[(i + shift) % RESAMPLE_N];
            let rx = p.0 * cs - p.1 * sn;
            let ry = p.0 * sn + p.1 * cs;
            sum += (rx - tpt.0).hypot(ry - tpt.1);
        }
        let avg = sum / RESAMPLE_N as f32;
        if avg < best {
            best = avg;
        }
    }
    best
}

fn radial_coeff_variation(pts: &[(f32, f32); RESAMPLE_N]) -> f32 {
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    for &(x, y) in pts {
        cx += x;
        cy += y;
    }
    cx /= RESAMPLE_N as f32;
    cy /= RESAMPLE_N as f32;
    let radii: Vec<f32> = pts.iter().map(|&(x, y)| (x - cx).hypot(y - cy)).collect();
    let mean = radii.iter().sum::<f32>() / radii.len() as f32;
    if mean <= 1e-4 {
        return 1.0;
    }
    let var = radii.iter().map(|r| (r - mean) * (r - mean)).sum::<f32>() / radii.len() as f32;
    var.sqrt() / mean
}

fn count_sharp_corners(pts: &[(f32, f32); RESAMPLE_N], min_angle_rad: f32) -> usize {
    let step = 3usize;
    let mut turns = [0.0f32; RESAMPLE_N];
    for i in 0..RESAMPLE_N {
        let prev = pts[(i + RESAMPLE_N - step) % RESAMPLE_N];
        let cur = pts[i];
        let next = pts[(i + step) % RESAMPLE_N];
        let v1 = (cur.0 - prev.0, cur.1 - prev.1);
        let v2 = (next.0 - cur.0, next.1 - cur.1);
        let l1 = v1.0.hypot(v1.1);
        let l2 = v2.0.hypot(v2.1);
        if l1 <= 1e-4 || l2 <= 1e-4 {
            continue;
        }
        let cos_a = ((v1.0 * v2.0 + v1.1 * v2.1) / (l1 * l2)).clamp(-1.0, 1.0);
        turns[i] = cos_a.acos();
    }
    let mut count = 0usize;
    let mut i = 0usize;
    while i < RESAMPLE_N {
        if turns[i] >= min_angle_rad {
            // Find local peak across contiguous window so each corner counts once.
            let mut j = i + 1;
            while j < RESAMPLE_N && turns[j] >= min_angle_rad * 0.72 {
                j += 1;
            }
            count += 1;
            i = j + 1;
        } else {
            i += 1;
        }
    }
    count
}

fn bottom_band_width_ratio(pts: &[(f32, f32); RESAMPLE_N]) -> f32 {
    let (min_x, max_x, min_y, max_y) = bbox(pts);
    let bw = (max_x - min_x).max(1e-4);
    let bh = (max_y - min_y).max(1e-4);
    let thresh = max_y - 0.22 * bh;
    let mut b_min = f32::MAX;
    let mut b_max = f32::MIN;
    for &(x, y) in pts {
        if y >= thresh {
            b_min = b_min.min(x);
            b_max = b_max.max(x);
        }
    }
    if b_max <= b_min {
        0.0
    } else {
        (b_max - b_min) / bw
    }
}

fn segment_horizontal_span(pts: &[(f32, f32); RESAMPLE_N], start: usize, end: usize) -> f32 {
    let (min_x, max_x, _, _) = bbox(pts);
    let bw = (max_x - min_x).max(1e-4);
    let mut s_min = f32::MAX;
    let mut s_max = f32::MIN;
    for &(x, _) in &pts[start..=end.min(RESAMPLE_N - 1)] {
        s_min = s_min.min(x);
        s_max = s_max.max(x);
    }
    if s_max <= s_min {
        0.0
    } else {
        (s_max - s_min) / bw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_polyline(corners: &[(f32, f32)], per_seg: usize) -> Vec<(f32, f32)> {
        let mut pts = Vec::new();
        for w in corners.windows(2) {
            for i in 0..per_seg {
                let t = i as f32 / per_seg as f32;
                pts.push((
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                ));
            }
        }
        if let Some(&last) = corners.last() {
            pts.push(last);
        }
        pts
    }

    #[test]
    fn recognizes_all_ten_requested_shapes() {
        let cases: Vec<(ShapeKind, Vec<(f32, f32)>)> = vec![
            (
                ShapeKind::Circle,
                (0..=36)
                    .map(|i| {
                        let a = (i as f32 / 36.0) * std::f32::consts::TAU;
                        (0.50 + 0.22 * a.cos(), 0.50 + 0.22 * a.sin())
                    })
                    .collect(),
            ),
            (
                ShapeKind::Square,
                synth_polyline(
                    &[
                        (0.30, 0.25),
                        (0.70, 0.25),
                        (0.70, 0.75),
                        (0.30, 0.75),
                        (0.30, 0.25),
                    ],
                    8,
                ),
            ),
            (
                ShapeKind::Triangle,
                synth_polyline(
                    &[(0.50, 0.22), (0.74, 0.76), (0.26, 0.76), (0.50, 0.22)],
                    10,
                ),
            ),
            (
                ShapeKind::Z,
                synth_polyline(&[(0.28, 0.24), (0.72, 0.24), (0.28, 0.76), (0.72, 0.76)], 8),
            ),
            (
                ShapeKind::W,
                synth_polyline(
                    &[
                        (0.20, 0.25),
                        (0.35, 0.75),
                        (0.50, 0.42),
                        (0.65, 0.75),
                        (0.80, 0.25),
                    ],
                    6,
                ),
            ),
            (
                ShapeKind::N,
                synth_polyline(&[(0.30, 0.75), (0.30, 0.25), (0.70, 0.75), (0.70, 0.25)], 8),
            ),
            (
                ShapeKind::M,
                synth_polyline(
                    &[
                        (0.22, 0.75),
                        (0.22, 0.25),
                        (0.50, 0.56),
                        (0.78, 0.25),
                        (0.78, 0.75),
                    ],
                    6,
                ),
            ),
            (
                ShapeKind::V,
                synth_polyline(&[(0.28, 0.24), (0.50, 0.78), (0.72, 0.24)], 10),
            ),
            (ShapeKind::U, {
                let mut pts = vec![(0.30, 0.24), (0.30, 0.54)];
                for i in 1..=16 {
                    let a = std::f32::consts::PI * (1.0 - i as f32 / 16.0);
                    pts.push((0.50 + 0.20 * a.cos(), 0.54 + 0.22 * a.sin()));
                }
                pts.push((0.70, 0.24));
                pts
            }),
            (ShapeKind::S, {
                vec![
                    (0.68, 0.26),
                    (0.60, 0.20),
                    (0.48, 0.19),
                    (0.36, 0.24),
                    (0.32, 0.34),
                    (0.38, 0.43),
                    (0.50, 0.49),
                    (0.62, 0.55),
                    (0.68, 0.65),
                    (0.64, 0.75),
                    (0.52, 0.80),
                    (0.40, 0.79),
                    (0.32, 0.72),
                ]
            }),
        ];

        for (expected, pts) in cases {
            let res = recognize_shape(&pts, 0.18, 0.72);
            assert_eq!(
                res.map(|(s, _)| s),
                Some(expected),
                "expected {expected:?}, got {res:?}"
            );
            let mut rev = pts.clone();
            rev.reverse();
            let rev_res = recognize_shape(&rev, 0.18, 0.72);
            assert_eq!(
                rev_res.map(|(s, _)| s),
                Some(expected),
                "reversed expected {expected:?}, got {rev_res:?}"
            );
        }
    }

    #[test]
    fn rejects_straight_line_and_tiny_jitter() {
        let horiz = synth_polyline(&[(0.20, 0.50), (0.80, 0.50)], 10);
        assert!(recognize_shape(&horiz, 0.18, 0.72).is_none());

        let diag = synth_polyline(&[(0.20, 0.20), (0.80, 0.80)], 12);
        assert!(recognize_shape(&diag, 0.18, 0.72).is_none());

        let tiny = synth_polyline(
            &[
                (0.48, 0.48),
                (0.52, 0.48),
                (0.52, 0.52),
                (0.48, 0.52),
                (0.48, 0.48),
            ],
            4,
        );
        assert!(recognize_shape(&tiny, 0.18, 0.72).is_none());
    }

    #[test]
    fn stress_tests_jitter_wide_touchpad_aspect_and_wrist_skew() {
        let base_cases: Vec<(ShapeKind, Vec<(f32, f32)>)> = vec![
            (
                ShapeKind::Circle,
                (0..=36)
                    .map(|i| {
                        let a = (i as f32 / 36.0) * std::f32::consts::TAU;
                        (0.50 + 0.20 * a.cos(), 0.50 + 0.20 * a.sin())
                    })
                    .collect(),
            ),
            (
                ShapeKind::Square,
                synth_polyline(
                    &[
                        (0.30, 0.25),
                        (0.70, 0.25),
                        (0.70, 0.75),
                        (0.30, 0.75),
                        (0.30, 0.25),
                    ],
                    8,
                ),
            ),
            (
                ShapeKind::Triangle,
                synth_polyline(
                    &[(0.50, 0.22), (0.74, 0.76), (0.26, 0.76), (0.50, 0.22)],
                    10,
                ),
            ),
            (
                ShapeKind::Z,
                synth_polyline(&[(0.28, 0.24), (0.72, 0.24), (0.28, 0.76), (0.72, 0.76)], 8),
            ),
            (
                ShapeKind::W,
                synth_polyline(
                    &[
                        (0.20, 0.25),
                        (0.35, 0.75),
                        (0.50, 0.42),
                        (0.65, 0.75),
                        (0.80, 0.25),
                    ],
                    6,
                ),
            ),
            (
                ShapeKind::N,
                synth_polyline(&[(0.30, 0.75), (0.30, 0.25), (0.70, 0.75), (0.70, 0.25)], 8),
            ),
            (
                ShapeKind::M,
                synth_polyline(
                    &[
                        (0.22, 0.75),
                        (0.22, 0.25),
                        (0.50, 0.56),
                        (0.78, 0.25),
                        (0.78, 0.75),
                    ],
                    6,
                ),
            ),
            (
                ShapeKind::V,
                synth_polyline(&[(0.28, 0.24), (0.50, 0.78), (0.72, 0.24)], 10),
            ),
            (ShapeKind::U, {
                let mut pts = vec![(0.30, 0.24), (0.30, 0.54)];
                for i in 1..=16 {
                    let a = std::f32::consts::PI * (1.0 - i as f32 / 16.0);
                    pts.push((0.50 + 0.20 * a.cos(), 0.54 + 0.22 * a.sin()));
                }
                pts.push((0.70, 0.24));
                pts
            }),
            (ShapeKind::S, {
                vec![
                    (0.68, 0.26),
                    (0.60, 0.20),
                    (0.48, 0.19),
                    (0.36, 0.24),
                    (0.32, 0.34),
                    (0.38, 0.43),
                    (0.50, 0.49),
                    (0.62, 0.55),
                    (0.68, 0.65),
                    (0.64, 0.75),
                    (0.52, 0.80),
                    (0.40, 0.79),
                    (0.32, 0.72),
                ]
            }),
        ];

        for (expected, pts) in &base_cases {
            // 1. Deterministic hand-drawn jitter (±0.012)
            let jittered: Vec<(f32, f32)> = pts
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| {
                    let jx = (i as f32 * 1.7).sin() * 0.012;
                    let jy = (i as f32 * 2.3).cos() * 0.012;
                    ((x + jx).clamp(0.0, 1.0), (y + jy).clamp(0.0, 1.0))
                })
                .collect();
            let jr = recognize_shape(&jittered, 0.18, 0.72);
            assert_eq!(
                jr.map(|(s, _)| s),
                Some(*expected),
                "jittered {expected:?} got {jr:?}"
            );

            // 2. Natural wrist skew (±9 deg)
            for ang in [-0.157f32, 0.157f32] {
                let (sn, cs) = ang.sin_cos();
                let skewed: Vec<(f32, f32)> = pts
                    .iter()
                    .map(|&(x, y)| {
                        let dx = x - 0.5;
                        let dy = y - 0.5;
                        (
                            (0.5 + dx * cs - dy * sn).clamp(0.0, 1.0),
                            (0.5 + dx * sn + dy * cs).clamp(0.0, 1.0),
                        )
                    })
                    .collect();
                let sr = recognize_shape(&skewed, 0.18, 0.72);
                assert_eq!(
                    sr.map(|(s, _)| s),
                    Some(*expected),
                    "skewed({ang}) {expected:?} got {sr:?}"
                );
            }

            // 3. Wide laptop touchpad aspect distortion (1.4x horizontal stretch)
            let wide: Vec<(f32, f32)> = pts
                .iter()
                .map(|&(x, y)| ((0.5 + (x - 0.5) * 1.35).clamp(0.0, 1.0), y))
                .collect();
            let wr = recognize_shape(&wide, 0.18, 0.72);
            assert_eq!(
                wr.map(|(s, _)| s),
                Some(*expected),
                "wide-aspect {expected:?} got {wr:?}"
            );
        }
    }
}
