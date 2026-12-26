//! 면 하나가 어떻게 놓였는지의 가설을 만든다.
//! 입력: 나사 목록, 면의 자리, 사진에서 얻은 씨앗 변환. 출력: 점수가 붙은 가설 목록.
//! 1) 신뢰도가 높은 나사의 짝과 자리의 짝마다 닮음 변환을 만든다.
//! 2) 빠른 점수로 위쪽만 남기고 사진의 씨앗을 더한다.
//! 3) 짝짓기와 변환 맞춤을 여러 번 되풀이한다(짝이 많으면 아핀).
//! 4) 맞은 자리는 신뢰도만큼 더하고, 화면 안인데 나사가 없는 자리는 뺀다.

use super::num::{Aff, angle_of, apply, argsort_stable, det2, lsq_aff, lsq_sim, np_sum, scale_of, sing2};
use crate::model::Det;

pub const TOL: f64 = 0.6;
pub const SLACK: f64 = 0.01;
pub const SCALE: (f64, f64) = (0.82, 1.22);
pub const RAD: (f64, f64) = (0.6, 1.6);
pub const ANCHOR_CONF: f64 = 0.10;
pub const ANCHOR_MAX: usize = 24;
pub const MIN_BASE: f64 = 60.0;
pub const LOOSE: f64 = 1.5;
pub const KEEP: usize = 30;
pub const ANISO_MAX: f64 = 1.35;
pub const Q_FLOOR: f64 = 0.5;
pub const Q_FULL: f64 = 0.5;
pub const MISS: f64 = 0.6;
pub const INNER_RAD: f64 = 0.4;
pub const INNER_POS: f64 = 0.35;
pub const EDGE: f64 = 0.5;

#[derive(Clone, Debug, PartialEq)]
pub struct Hyp {
    pub face: u32,
    pub m: Aff,
    pub assign: Vec<Option<usize>>,
    pub pred: Vec<[f64; 2]>,
    pub rexp: Vec<f64>,
    pub geo: f64,
    pub n: usize,
    pub miss: usize,
    pub off: usize,
    pub angle: f64,
    pub edge: Option<f64>,
    pub sift: Option<usize>,
    pub total: f64,
}

pub fn assign(pred: &[[f64; 2]], rexp: &[f64], dets: &[Det], w: f64, gate_k: f64) -> (Vec<Option<usize>>, Vec<Option<f64>>) {
    let (n, m) = (pred.len(), dets.len());
    let mut out = vec![None; n];
    let mut dist = vec![None; n];
    if m == 0 {
        return (out, dist);
    }
    let mut cand: Vec<(f64, usize, usize)> = vec![];
    for i in 0..n {
        for (j, dt) in dets.iter().enumerate() {
            let d = (pred[i][0] - dt.x).hypot(pred[i][1] - dt.y);
            let rr = dt.r / rexp[i];
            let ok = (d <= gate_k * rexp[i] + SLACK * w && rr >= RAD.0 && rr <= RAD.1) || (d <= INNER_POS * rexp[i] && rr >= INNER_RAD && rr < RAD.0);
            if ok {
                cand.push((d, i, j));
            }
        }
    }
    let order = argsort_stable(&cand.iter().map(|c| c.0).collect::<Vec<_>>());
    let (mut used_i, mut used_j) = (vec![false; n], vec![false; m]);
    for k in order {
        let (d, i, j) = cand[k];
        if used_i[i] || used_j[j] {
            continue;
        }
        used_i[i] = true;
        used_j[j] = true;
        out[i] = Some(j);
        dist[i] = Some(d);
    }
    (out, dist)
}

fn in_frame(pt: [f64; 2], r: f64, w: f64, h: f64) -> bool {
    -EDGE * r <= pt[0] && pt[0] <= w + EDGE * r && -EDGE * r <= pt[1] && pt[1] <= h + EDGE * r
}

pub fn geo_score(face: u32, m: &Aff, p: &[[f64; 2]], r: &[f64], dets: &[Det], w: f64, h: f64) -> Hyp {
    let s = scale_of(m);
    let pred: Vec<[f64; 2]> = p.iter().map(|q| apply(m, *q)).collect();
    let rexp: Vec<f64> = r.iter().map(|v| v * s).collect();
    let (asg, _) = assign(&pred, &rexp, dets, w, TOL);
    let (mut sc, mut nm, mut nmiss, mut noff) = (0.0, 0, 0, 0);
    for k in 0..p.len() {
        match asg[k] {
            Some(j) => {
                sc += Q_FLOOR + (1.0 - Q_FLOOR) * (dets[j].conf / Q_FULL).min(1.0);
                nm += 1;
            }
            None if in_frame(pred[k], rexp[k], w, h) => {
                sc -= MISS;
                nmiss += 1;
            }
            None => noff += 1,
        }
    }
    Hyp { face, m: *m, assign: asg, pred, rexp, geo: sc, n: nm, miss: nmiss, off: noff, angle: angle_of(m), edge: None, sift: None, total: 0.0 }
}

fn finite(m: &Aff) -> bool {
    m.iter().flatten().all(|v| v.is_finite())
}

pub fn aff_ok(m: &Aff) -> bool {
    if !finite(m) || det2(m) <= 0.0 {
        return false;
    }
    let (s0, s1) = sing2(m);
    SCALE.0 <= s1 && s0 <= SCALE.1 && s0 <= ANISO_MAX * s1
}

pub fn refine(m0: &Aff, p: &[[f64; 2]], r: &[f64], dets: &[Det], w: f64) -> Aff {
    let mut m = *m0;
    let mut s = scale_of(&m);
    for gate in [LOOSE, LOOSE, TOL, TOL] {
        let pred: Vec<[f64; 2]> = p.iter().map(|q| apply(&m, *q)).collect();
        let rexp: Vec<f64> = r.iter().map(|v| v * s).collect();
        let (asg, _) = assign(&pred, &rexp, dets, w, gate);
        let pr: Vec<(usize, usize)> = asg.iter().enumerate().filter_map(|(k, j)| j.map(|j| (k, j))).collect();
        if pr.len() < 2 {
            break;
        }
        let pp: Vec<[f64; 2]> = pr.iter().map(|&(k, _)| p[k]).collect();
        let qq: Vec<[f64; 2]> = pr.iter().map(|&(_, j)| [dets[j].x, dets[j].y]).collect();
        let sim = || lsq_sim(&pp, &qq).unwrap_or([[f64::NAN; 3]; 2]);
        let mut m2 = if pr.len() >= 4 { lsq_aff(&pp, &qq) } else { sim() };
        if !aff_ok(&m2) {
            m2 = sim();
            if !aff_ok(&m2) {
                break;
            }
        }
        m = m2;
        s = scale_of(&m);
    }
    m
}

pub fn pair_hypotheses(p: &[[f64; 2]], r: &[f64], dets: &[Det], w: f64) -> Vec<Aff> {
    let n = p.len();
    let conf: Vec<f64> = dets.iter().map(|d| -d.conf).collect();
    let anchors: Vec<usize> = argsort_stable(&conf).into_iter().filter(|&j| dets[j].conf >= ANCHOR_CONF).take(ANCHOR_MAX).collect();
    if anchors.len() < 2 || n < 2 {
        return vec![];
    }
    let mut sp: Vec<(usize, usize, f64)> = vec![];
    for i in 0..n {
        for k in i + 1..n {
            let base = (p[k][0] - p[i][0]).hypot(p[k][1] - p[i][1]);
            if base >= MIN_BASE {
                sp.push((i, k, base));
            }
        }
    }
    let mut ap: Vec<(usize, usize)> = vec![];
    for &a in &anchors {
        for &b in &anchors {
            if a != b {
                ap.push((a, b));
            }
        }
    }
    let q: Vec<f64> = dets.iter().map(|d| Q_FLOOR + (1.0 - Q_FLOOR) * (d.conf / Q_FULL).min(1.0)).collect();
    let mut hyps: Vec<[f64; 4]> = vec![];
    let mut quick: Vec<f64> = vec![];
    let mut near: Vec<Vec<i64>> = vec![];
    for &(i, k, base) in &sp {
        for &(a, b) in &ap {
            let (da, db) = (&dets[a], &dets[b]);
            let dab = (db.x - da.x).hypot(db.y - da.y);
            let s = dab / base;
            let r1 = da.r / (s * r[i]);
            let r2 = db.r / (s * r[k]);
            if !(s >= SCALE.0 && s <= SCALE.1 && r1 >= RAD.0 && r1 <= RAD.1 && r2 >= RAD.0 && r2 <= RAD.1) {
                continue;
            }
            let (p0, p1) = (p[i], p[k]);
            let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
            let (du, dv) = (db.x - da.x, db.y - da.y);
            let d2 = dx * dx + dy * dy;
            let a_ = (dx * du + dy * dv) / d2;
            let b_ = (dx * dv - dy * du) / d2;
            let t = [a_, b_, da.x - (a_ * p0[0] - b_ * p0[1]), da.y - (b_ * p0[0] + a_ * p0[1])];
            let ss = t[0].hypot(t[1]);
            let mut row = Vec::with_capacity(n);
            let mut nr = Vec::with_capacity(n);
            for kk in 0..n {
                let px = t[0] * p[kk][0] - t[1] * p[kk][1] + t[2];
                let py = t[1] * p[kk][0] + t[0] * p[kk][1] + t[3];
                let lim = LOOSE * (r[kk] * ss) + SLACK * w;
                let (mut best_q, mut best_d, mut best_j) = (0.0f64, f64::INFINITY, -1i64);
                let mut any = false;
                for (j, dt) in dets.iter().enumerate() {
                    let d = (px - dt.x).hypot(py - dt.y);
                    let rr = dt.r / (r[kk] * ss);
                    if d <= lim && rr >= RAD.0 && rr <= RAD.1 {
                        any = true;
                        if q[j] > best_q {
                            best_q = q[j];
                        }
                        if d < best_d {
                            best_d = d;
                            best_j = j as i64;
                        }
                    }
                }
                row.push(if any { best_q } else { 0.0 });
                nr.push(if any { best_j } else { -1 });
            }
            hyps.push(t);
            quick.push(np_sum(&row));
            near.push(nr);
        }
    }
    if hyps.is_empty() {
        return vec![];
    }
    let neg: Vec<f64> = quick.iter().map(|v| -v).collect();
    let mut out = vec![];
    let mut seen: Vec<&Vec<i64>> = vec![];
    for h in argsort_stable(&neg) {
        if seen.contains(&&near[h]) {
            continue;
        }
        seen.push(&near[h]);
        let t = hyps[h];
        out.push([[t[0], -t[1], t[2]], [t[1], t[0], t[3]]]);
        if out.len() >= KEEP {
            break;
        }
    }
    out
}

pub fn hypotheses_for_face(face: u32, p: &[[f64; 2]], r: &[f64], dets: &[Det], w: f64, h: f64, seeds: &[Aff]) -> Vec<Hyp> {
    let mut out: Vec<Hyp> = vec![];
    for m0 in pair_hypotheses(p, r, dets, w).iter().chain(seeds) {
        let m = refine(m0, p, r, dets, w);
        let g = geo_score(face, &m, p, r, dets, w, h);
        if g.n == 0 {
            continue;
        }
        match out.iter_mut().find(|o| o.assign == g.assign) {
            Some(o) => {
                if g.geo > o.geo {
                    *o = g;
                }
            }
            None => out.push(g),
        }
    }
    let neg: Vec<f64> = out.iter().map(|g| -g.geo).collect();
    let order = argsort_stable(&neg);
    order.into_iter().map(|i| out[i].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn det(x: f64, y: f64, r: f64, conf: f64) -> Det {
        Det { x, y, r, conf }
    }

    fn four() -> (Vec<[f64; 2]>, Vec<f64>) {
        (vec![[200.0, 160.0], [560.0, 150.0], [420.0, 330.0], [860.0, 560.0]], vec![28.0; 4])
    }

    #[test]
    fn assign_is_greedy_nearest_and_unique_with_radius_check() {
        let pred = [[0.0, 0.0], [10.0, 0.0]];
        let rexp = [10.0, 10.0];
        let dets = [det(4.0, 0.0, 10.0, 0.9), det(30.0, 0.0, 10.0, 0.9), det(9.0, 0.0, 30.0, 0.9)];
        let (a, d) = assign(&pred, &rexp, &dets, 1000.0, TOL);
        assert_eq!(a, vec![Some(0), None]);
        assert_eq!(d[0], Some(4.0));
        let small = [det(2.0, 0.0, 5.0, 0.9)];
        assert_eq!(assign(&pred[..1], &rexp[..1], &small, 1000.0, TOL).0, vec![Some(0)]);
        let off = [det(5.0, 0.0, 5.0, 0.9)];
        assert_eq!(assign(&pred[..1], &rexp[..1], &off, 1000.0, TOL).0, vec![None]);
    }

    #[test]
    fn hypotheses_find_a_turned_face_and_number_it() {
        let (p, r) = four();
        let th: f64 = 90f64.to_radians();
        let m: Aff = [[th.cos(), -th.sin(), 900.0], [th.sin(), th.cos(), -150.0]];
        let mut dets: Vec<Det> = p.iter().zip(&r).map(|(q, rr)| { let a = apply(&m, *q); det(a[0], a[1], *rr, 0.8) }).collect();
        dets.reverse();
        dets.push(det(100.0, 100.0, 20.0, 0.9));
        let hy = hypotheses_for_face(4, &p, &r, &dets, 1024.0, 768.0, &[]);
        assert!(!hy.is_empty());
        let best = &hy[0];
        assert_eq!(best.assign, vec![Some(3), Some(2), Some(1), Some(0)]);
        assert_eq!(best.n, 4);
        assert!((best.angle - 90.0).abs() < 1e-6, "{}", best.angle);
        assert!((best.geo - 4.0).abs() < 1e-12);
    }

    #[test]
    fn aff_ok_rejects_mirror_and_stretch() {
        assert!(aff_ok(&[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]));
        assert!(!aff_ok(&[[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]));
        assert!(!aff_ok(&[[1.4, 0.0, 0.0], [0.0, 1.0, 0.0]]));
        assert!(!aff_ok(&[[0.8, 0.0, 0.0], [0.0, 0.8, 0.0]]));
        assert!(!aff_ok(&[[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0]]));
    }
}
