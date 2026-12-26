//! 카메라 높이가 등록할 때와 많이 달라도 되는 나사 배치 맞춤.
//! 입력: 등록 자리와 찾은 나사. 출력: 닮음 변환과 짝. 모든 자리가 맞았을 때만 답을 낸다.
//! 1) 자리 둘과 신뢰도 높은 나사 둘의 짝마다 넓은 배율 범위(0.60~1.60)에서 변환을 만든다.
//! 2) 위쪽 후보만 남겨 짝짓기와 맞춤을 세 번 되풀이한다(짝이 많으면 아핀).
//! 3) 맞은 수가 많고 거리의 합이 작은 것을 고른다.
//! 4) 고른 짝으로 닮음 변환을 다시 구한다.
//! 계산량에는 상한이 있다.
//! py_hypot 은 CPython(PSF License)의 vector_norm 을 Rust 로 옮긴 것이다 (THIRD_PARTY.md).

use super::scale;
use crate::face_match::num::{Aff, lsq_aff, py_mod, sing2};

pub const S_LO: f64 = 0.60;
pub const S_HI: f64 = 1.60;
pub const STRONG: f64 = 0.15;
pub const WEAK: f64 = 0.03;
pub const R_LO: f64 = 0.45;
pub const R_HI: f64 = 1.6;
pub const SEED_TOL: f64 = 1.8;
pub const MID_TOL: f64 = 1.0;
pub const TOL: f64 = 0.6;
pub const SLACK_W: f64 = 0.01;
pub const TOP: usize = 60;
pub const AFF_MIN: usize = 5;
pub const AFF_AXIS: f64 = 1.40;
pub const MIN_SPOTS: usize = 3;
pub const MAX_TRIES: usize = 20_000;
pub const MAX_WORK: usize = 2_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Wide {
    pub fit: scale::Fit,
    pub n: usize,
    pub of: usize,
    pub pairs: Vec<(usize, usize)>,
}

impl Wide {
    pub fn all(&self) -> bool {
        self.n == self.of
    }
}

type Pair = (usize, usize, f64);

fn py_hypot(a: f64, b: f64) -> f64 {
    let v = [a.abs(), b.abs()];
    let mut max = 0.0;
    for x in v {
        if x > max {
            max = x;
        }
    }
    if max.is_infinite() {
        return max;
    }
    if v[0].is_nan() || v[1].is_nan() {
        return f64::NAN;
    }
    if max == 0.0 {
        return max;
    }
    let (mut csum, mut frac) = (1.0, 0.0);
    for x in v {
        let x = x / max;
        let x = x * x;
        let old = csum;
        csum += x;
        frac += (old - csum) + x;
    }
    max * (csum - 1.0 + frac).sqrt()
}

fn tries(n: usize, strong: usize) -> usize {
    n.saturating_mul(n.saturating_sub(1)).saturating_mul(strong.saturating_mul(strong.saturating_sub(1)))
}

fn passes(n: usize, strong: usize, dets: usize) -> usize {
    tries(n, strong).saturating_mul(n).saturating_mul(dets)
}

fn seed_t(p1: &[f64; 3], p2: &[f64; 3], q1: &[f64; 4], q2: &[f64; 4]) -> Aff {
    let (dx, dy) = (p2[0] - p1[0], p2[1] - p1[1]);
    let (ex, ey) = (q2[0] - q1[0], q2[1] - q1[1]);
    let den = dx * dx + dy * dy;
    let a = (dx * ex + dy * ey) / den;
    let b = (dx * ey - dy * ex) / den;
    [[a, -b, q1[0] - (a * p1[0] - b * p1[1])], [b, a, q1[1] - (b * p1[0] + a * p1[1])]]
}

fn t_scale(t: &Aff) -> f64 {
    (t[0][0] * t[1][1] - t[0][1] * t[1][0]).abs().sqrt()
}

fn inliers(spots: &[[f64; 3]], dets: &[[f64; 4]], t: &Aff, tol: f64, slack: f64) -> Vec<Pair> {
    let s = t_scale(t);
    let mut used = vec![false; dets.len()];
    let mut pairs = Vec::new();
    for (k, p) in spots.iter().enumerate() {
        let x = t[0][0] * p[0] + t[0][1] * p[1] + t[0][2];
        let y = t[1][0] * p[0] + t[1][1] * p[1] + t[1][2];
        let mut best: Option<(f64, usize)> = None;
        for (j, d) in dets.iter().enumerate() {
            if used[j] || !(d[3] >= WEAK) {
                continue;
            }
            let ratio = d[2] / (p[2] * s);
            if !(R_LO <= ratio && ratio <= R_HI) {
                continue;
            }
            let dist = py_hypot(d[0] - x, d[1] - y);
            if dist <= tol * p[2] * s + slack && best.is_none_or(|b| dist < b.0) {
                best = Some((dist, j));
            }
        }
        if let Some((dist, j)) = best {
            used[j] = true;
            pairs.push((k, j, dist));
        }
    }
    pairs
}

fn sim_fit(p: &[[f64; 2]], q: &[[f64; 2]]) -> Option<(f64, f64, [f64; 4])> {
    let n = p.len() as f64;
    let mean = |v: &[[f64; 2]], i: usize| {
        let mut s = 0.0;
        for x in v {
            s += x[i];
        }
        s / n
    };
    let (pcx, pcy, qcx, qcy) = (mean(p, 0), mean(p, 1), mean(q, 0), mean(q, 1));
    let (mut a, mut b, mut den) = (0.0, 0.0, 0.0);
    for (p, q) in p.iter().zip(q) {
        let (px, py, qx, qy) = (p[0] - pcx, p[1] - pcy, q[0] - qcx, q[1] - qcy);
        a += px * qx + py * qy;
        b += px * qy - py * qx;
        den += px * px + py * py;
    }
    if !(den > 0.0) {
        return None;
    }
    let s = py_hypot(a, b) / den;
    let th = b.atan2(a);
    Some((s, py_mod(th.to_degrees(), 360.0), [pcx, pcy, qcx, qcy]))
}

fn fit_t(spots: &[[f64; 3]], dets: &[[f64; 4]], pr: &[Pair]) -> Option<Aff> {
    let p: Vec<[f64; 2]> = pr.iter().map(|x| [spots[x.0][0], spots[x.0][1]]).collect();
    let q: Vec<[f64; 2]> = pr.iter().map(|x| [dets[x.1][0], dets[x.1][1]]).collect();
    if pr.len() >= AFF_MIN {
        let t = lsq_aff(&p, &q);
        let (big, small) = sing2(&t);
        if small > 0.0 && big / small <= AFF_AXIS {
            return Some(t);
        }
    }
    let (s, ang, [pcx, pcy, qcx, qcy]) = sim_fit(&p, &q)?;
    let th = ang.to_radians();
    let (a, b) = (s * th.cos(), s * th.sin());
    Some([[a, -b, qcx - (a * pcx - b * pcy)], [b, a, qcy - (b * pcx + a * pcy)]])
}

fn dist_sum(pr: &[Pair]) -> f64 {
    let mut s = 0.0;
    for x in pr {
        s += x.2;
    }
    s
}

pub fn search(spots: &[[f64; 3]], dets: &[[f64; 4]], w: f64) -> Option<Wide> {
    let n = spots.len();
    if n < MIN_SPOTS {
        return None;
    }
    let strong: Vec<usize> = dets.iter().enumerate().filter(|(_, d)| d[3] >= STRONG).map(|(j, _)| j).collect();
    if strong.len() < 2 {
        return None;
    }
    if tries(n, strong.len()) > MAX_TRIES || passes(n, strong.len(), dets.len()) > MAX_WORK {
        return None;
    }
    let mut cands: Vec<(usize, f64, Vec<Pair>)> = Vec::new();
    for i in 0..n {
        for j in 0..n {
            if i == j {
                continue;
            }
            let dij = py_hypot(spots[i][0] - spots[j][0], spots[i][1] - spots[j][1]);
            if !(dij > 0.0 && dij.is_finite()) {
                continue;
            }
            for &a in &strong {
                for &b in &strong {
                    if a == b {
                        continue;
                    }
                    let s = py_hypot(dets[a][0] - dets[b][0], dets[a][1] - dets[b][1]) / dij;
                    if !(S_LO <= s && s <= S_HI) {
                        continue;
                    }
                    let pr = inliers(spots, dets, &seed_t(&spots[i], &spots[j], &dets[a], &dets[b]), SEED_TOL, 0.0);
                    cands.push((pr.len(), dist_sum(&pr), pr));
                }
            }
        }
    }
    cands.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.total_cmp(&y.1)));
    let slack = SLACK_W * w;
    let mut best: Option<(usize, f64, Vec<Pair>)> = None;
    for (_, _, seed) in cands.into_iter().take(TOP) {
        let mut pr = seed;
        let mut dead = false;
        for (tol, sl) in [(MID_TOL, 0.0), (TOL, slack), (TOL, slack)] {
            if pr.len() < 2 {
                break;
            }
            match fit_t(spots, dets, &pr) {
                Some(t) => pr = inliers(spots, dets, &t, tol, sl),
                None => {
                    dead = true;
                    break;
                }
            }
        }
        if dead || pr.len() < 2 {
            continue;
        }
        let sum = dist_sum(&pr);
        if best.as_ref().is_none_or(|b| pr.len() > b.0 || (pr.len() == b.0 && sum < b.1)) {
            best = Some((pr.len(), sum, pr));
        }
    }
    let (_, _, pr) = best?;
    let mut seen: Vec<Option<(f64, f64)>> = vec![None; n];
    for x in &pr {
        seen[x.0] = Some((dets[x.1][0], dets[x.1][1]));
    }
    let fit = scale::fit(spots, &seen)?;
    Some(Wide { fit, n: pr.len(), of: n, pairs: pr.iter().map(|x| (x.0, x.1)).collect() })
}

pub fn fit(spots: &[[f64; 3]], dets: &[[f64; 4]], w: f64) -> Option<scale::Fit> {
    search(spots, dets, w).filter(Wide::all).map(|x| x.fit)
}

#[cfg(test)]
#[path = "wide_tests.rs"]
pub(crate) mod tests;
