//! 등록 자리와 찾은 나사를 비교해 화면 속 부품의 크기 비를 구한다.
//! 입력: 자리와 나사의 짝. 출력: 크기 비, 각도, 맞춤 오차.
//! 1) 짝들에 닮음 변환을 최소제곱으로 맞춘다.
//! 2) 변환의 배율이 크기 비다.
//! 목표 크기일 때의 자리 좌표와 중앙값 함수도 있다.

use super::SCALE_MIN;
use crate::face_match::num::{Aff, angle_of, apply, lsq_sim, scale_of};
use crate::inspect::{Mark, MarkKind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub e: f64,
    pub angle: f64,
    pub rms: f64,
    pub n: usize,
    pub t: Aff,
}

pub fn seen_of_marks(marks: &[Mark]) -> Vec<Option<(f64, f64)>> {
    marks
        .iter()
        .filter(|m| m.kind != MarkKind::Ignored)
        .map(|m| match m.kind {
            MarkKind::Screw => Some((m.det.x, m.det.y)),
            _ => None,
        })
        .collect()
}

pub fn fit(spots: &[[f64; 3]], seen: &[Option<(f64, f64)>]) -> Option<Fit> {
    if spots.len() != seen.len() {
        return None;
    }
    let (p, q): (Vec<[f64; 2]>, Vec<[f64; 2]>) = spots.iter().zip(seen).filter_map(|(s, q)| q.map(|q| ([s[0], s[1]], [q.0, q.1]))).unzip();
    if p.len() < 2 {
        return None;
    }
    let t = lsq_sim(&p, &q)?;
    let e = scale_of(&t);
    let sq: f64 = p.iter().zip(&q).map(|(a, b)| {
        let c = apply(&t, *a);
        (c[0] - b[0]).powi(2) + (c[1] - b[1]).powi(2)
    }).sum();
    let rms = (sq / p.len() as f64).sqrt();
    if !(e.is_finite() && rms.is_finite()) || e < SCALE_MIN {
        return None;
    }
    Some(Fit { e, angle: angle_of(&t), rms, n: p.len(), t })
}

pub fn targets(spots: &[[f64; 3]], fit: Option<&Fit>, target: f64, frame: (f64, f64)) -> Vec<[f64; 3]> {
    if spots.is_empty() {
        return vec![];
    }
    let n = spots.len() as f64;
    let mean = |v: &[[f64; 2]]| [v.iter().map(|p| p[0]).sum::<f64>() / n, v.iter().map(|p| p[1]).sum::<f64>() / n];
    let (at, k, to): (Vec<[f64; 2]>, f64, Option<[f64; 2]>) = match fit {
        Some(f) => (spots.iter().map(|s| apply(&f.t, [s[0], s[1]])).collect(), target / f.e, None),
        None => (spots.iter().map(|s| [s[0], s[1]]).collect(), target, Some([frame.0 / 2.0, frame.1 / 2.0])),
    };
    let c = mean(&at);
    let to = to.unwrap_or(c);
    at.iter().zip(spots).map(|(p, s)| [to[0] + k * (p[0] - c[0]), to[1] + k * (p[1] - c[1]), s[2] * target]).collect()
}

pub fn median(v: &[f64]) -> Option<f64> {
    let mut s: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(s[n / 2]),
        _ => Some((s[n / 2 - 1] + s[n / 2]) / 2.0),
    }
}

#[cfg(test)]
#[path = "scale_tests.rs"]
mod tests;
