//! 머리와 몸의 칠이 한 번에 곧게 그은 획인지 보는 규칙.
//! 입력: 머리 선과 몸 조각의 값. 출력: 맞는 정도 또는 예/아니오.
//! 1) 몸 조각의 방향이 전체 선과 얼마나 어긋나는가.
//! 2) 머리 선과 몸 선이 중심에서 벗어난 거리가 비슷한가.
//! 3) 머리의 칠이 몸의 칠보다 뚜렷이 어두운가.

use super::num::{fold, ramp};
use super::single::{Fit, SAME_STROKE};
use crate::angle::py;

pub const BODY_DIR_EL: (f64, f64) = (1.5, 2.5);
pub const BODY_ALIGN: (f64, f64) = (12.0, 24.0);
pub const HEAD_BODY_GREY: f64 = 0.85;
pub const DARKER_HEAD: &str = "head paint darker than body paint";

pub fn misalignment(pieces: &[(Fit, f64)], axis: f64) -> f64 {
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for (f, e) in pieces {
        let dw = ramp(f.long / f.short, BODY_DIR_EL.0, BODY_DIR_EL.1) * e;
        num += dw * fold(f.axis - axis).abs();
        den += dw;
    }
    if den > 0.0 { num / den } else { 0.0 }
}

pub fn align_factor(mis: f64) -> f64 {
    1.0 - ramp(mis, BODY_ALIGN.0, BODY_ALIGN.1)
}

pub fn same_stroke(off: f64, head_off: f64) -> f64 {
    1.0 - ramp((off - head_off).abs(), SAME_STROKE.0, SAME_STROKE.1)
}

pub fn paint_grey(w: &[f64], grey: &[f64]) -> f64 {
    let prod: Vec<f64> = w.iter().zip(grey).map(|(a, b)| a * b).collect();
    py::sum(&prod) / py::sum(w).max(1e-9)
}

pub fn grey_ratio(head: f64, body: f64) -> f64 {
    head / body.max(1e-6)
}

pub fn min_ratio(ratios: impl IntoIterator<Item = f64>) -> Option<f64> {
    ratios.into_iter().fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| if v < m { v } else { m })))
}

pub fn head_darker(min: f64) -> bool {
    min < HEAD_BODY_GREY
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(axis: f64, long: f64, short: f64) -> Fit {
        Fit { m: 1.0, mx: 0.0, my: 0.0, axis, long, short }
    }

    #[test]
    fn misalignment_weights_by_evidence_and_direction() {
        assert_eq!(misalignment(&[(piece(90.0, 5.0, 1.0), 3.0)], 90.0), 0.0);
        assert_eq!(misalignment(&[(piece(110.0, 5.0, 1.0), 3.0)], 90.0), 20.0);
        assert!((misalignment(&[(piece(170.0, 5.0, 1.0), 1.0)], 10.0) - 20.0).abs() < 1e-12);
        assert_eq!(misalignment(&[(piece(90.0, 4.0, 1.0), 2.0), (piece(30.0, 1.4, 1.0), 9.0)], 90.0), 0.0);
        assert_eq!(misalignment(&[(piece(60.0, 2.0, 1.0), 2.0), (piece(90.0, 3.0, 1.0), 1.0)], 90.0), 15.0);
        assert_eq!(misalignment(&[(piece(10.0, 1.2, 1.0), 5.0)], 90.0), 0.0);
        assert_eq!(misalignment(&[], 90.0), 0.0);
    }

    #[test]
    fn align_factor_ramps_from_12_to_24_degrees() {
        assert_eq!(align_factor(0.0), 1.0);
        assert_eq!(align_factor(12.0), 1.0);
        assert!((align_factor(15.0) - (1.0 - 3.0 / 12.0)).abs() < 1e-12);
        assert_eq!(align_factor(18.0), 0.5);
        assert_eq!(align_factor(24.0), 0.0);
        assert_eq!(align_factor(35.0), 0.0);
        assert!((align_factor(19.8) - 0.35).abs() < 1e-12);
    }

    #[test]
    fn same_stroke_compares_the_two_offsets() {
        assert_eq!(same_stroke(0.07, 0.07), 1.0);
        assert_eq!(same_stroke(0.25, 0.02), 1.0);
        assert!((same_stroke(0.39, 0.01) - 0.5).abs() < 1e-12);
        assert_eq!(same_stroke(0.0, 0.5), 0.0);
        assert_eq!(same_stroke(0.5, 0.0), same_stroke(0.0, 0.5));
    }

    #[test]
    fn paint_grey_is_the_weighted_mean() {
        assert_eq!(paint_grey(&[1.0, 3.0], &[100.0, 200.0]), 175.0);
        assert_eq!(paint_grey(&[0.0, 2.0, 0.0], &[10.0, 50.0, 90.0]), 50.0);
        assert_eq!(paint_grey(&[0.0, 0.0], &[10.0, 20.0]), 0.0);
        let w: Vec<f64> = (0..1000).map(|i| (i % 7) as f64 * 0.1).collect();
        assert!((paint_grey(&w, &vec![123.25; 1000]) - 123.25).abs() < 1e-12);
    }

    #[test]
    fn grey_guard_refuses_a_head_darker_than_the_body() {
        assert_eq!(grey_ratio(170.0, 200.0), 0.85);
        assert_eq!(grey_ratio(5.0, 0.0), 5e6);
        assert!(!head_darker(0.85) && head_darker(0.8499) && !head_darker(1.2));
        assert!(!head_darker(0.90) && !head_darker(0.95) && head_darker(0.80) && head_darker(0.70));
        assert_eq!(min_ratio([1.1, 0.9, 1.3]), Some(0.9));
        assert_eq!(min_ratio(Vec::<f64>::new()), None);
    }
}
