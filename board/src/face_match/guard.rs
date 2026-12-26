//! 사진 없이 나사 배치만으로 면과 번호를 맞춘다.
//! 입력: 나사 목록과 면마다의 자리. 출력: 면마다의 가장 좋은 놓임과 확신 여부.
//! 1) 자리 둘과 나사 둘의 짝마다 닮음 변환을 만든다. 배율과 반지름 비가 벗어나면 버린다.
//! 2) 자리마다 가까운 나사를 짝짓고 변환을 두 번 다시 맞춘다(짝이 많으면 아핀).
//! 3) 거리, 반지름, 신뢰도로 점수를 내고 보여야 할 자리 수로 나눈다.
//! 4) 같은 나사들이 다른 번호로도 겹치는 모양인지 본다(pinned).
//! 5) 다른 놓임, 다른 면보다 점수가 충분히 높을 때만 확신한다.
//! 자리가 둘뿐인 면은 두 나사의 거리와 다른 나사가 없는지로 본다.
//! geo_ok 는 다른 방법이 낸 번호를 배치로 확인한다.

use super::num::{Aff, apply, argsort_stable, np_mean, py_mod};
use crate::model::Det;
use std::cell::RefCell;
use std::collections::HashMap;

pub const CONF_SEED: f64 = 0.15;
pub const CONF_SNAP: f64 = 0.03;
pub const CONF_FULL: f64 = 0.30;
pub const CONF_FOREIGN: f64 = 0.30;
pub const SCALE_LO: f64 = 0.86;
pub const SCALE_HI: f64 = 1.16;
pub const FIT_SCALE_LO: f64 = 0.90;
pub const FIT_SCALE_HI: f64 = 1.10;
pub const ANISO_MAX: f64 = 1.40;
pub const AFFINE_MIN: usize = 5;
pub const RAD_LO: f64 = 0.75;
pub const RAD_HI: f64 = 1.30;
pub const RAD_ZERO_LO: f64 = 0.45;
pub const RAD_ZERO_HI: f64 = 1.60;
pub const SEED_TOL: f64 = 1.8;
pub const MID_TOL: f64 = 1.0;
pub const FINAL_TOL: f64 = 0.6;
pub const FINAL_SLACK: f64 = 0.01;
pub const EDGE_IN: f64 = 0.5;
pub const MATCH_FRAC_MIN: f64 = 0.6;
pub const EXP_FRAC_MIN: f64 = 0.75;
pub const PARTIAL_GAP: usize = 1;
pub const EVID_MIN: f64 = 0.60;
pub const OWN_MARGIN: f64 = 0.75;
pub const FACE_MARGIN: f64 = 0.20;
pub const FACE_MARGIN_CHOSEN: f64 = 0.10;
pub const SAME_PLACE: f64 = 1.0;
pub const PLACES_KEPT: usize = 6;
pub const DOM_EXTRA_MIN: f64 = 0.30;
pub const SEEDS_KEPT: usize = 60;
pub const PAIR_SCALE_LO: f64 = 0.90;
pub const PAIR_SCALE_HI: f64 = 1.10;

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub t: Aff,
    pub pred: Vec<[f64; 2]>,
    pub rexp: Vec<f64>,
    pub assign: Vec<Option<usize>>,
    pub credit: Vec<f64>,
    pub sum: f64,
    pub m: usize,
    pub pinned: bool,
    pub n_exp: usize,
    pub evid: f64,
    pub scale: f64,
    pub aniso: f64,
    pub angle: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PairCand {
    pub pair: (usize, usize),
    pub scale: f64,
    pub foreign: usize,
    pub credit: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fit {
    Multi { n: usize, places: Vec<Placement>, ok: bool },
    Pair { n: usize, best: Option<PairCand>, ok: bool },
}

impl Fit {
    pub fn ok(&self) -> bool {
        match self {
            Fit::Multi { ok, .. } | Fit::Pair { ok, .. } => *ok,
        }
    }
    pub fn is_pair(&self) -> bool {
        matches!(self, Fit::Pair { .. })
    }
    pub fn best(&self) -> Option<&Placement> {
        match self {
            Fit::Multi { places, .. } => places.first(),
            Fit::Pair { .. } => None,
        }
    }
    fn has_best(&self) -> bool {
        match self {
            Fit::Multi { places, .. } => !places.is_empty(),
            Fit::Pair { best, .. } => best.is_some(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    pub faces: Vec<(u32, Fit)>,
}

impl Analysis {
    pub fn get(&self, f: u32) -> Option<&Fit> {
        self.faces.iter().find(|(g, _)| *g == f).map(|(_, r)| r)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub face: Option<u32>,
    pub sure: bool,
    pub spots: Option<Vec<[f64; 3]>>,
    pub assign: Option<Vec<Option<usize>>>,
    pub angle: Option<f64>,
    pub score: f64,
    pub why: String,
}

pub fn shape(t: &Aff) -> (f64, f64, f64, f64) {
    let (a, b, c, d) = (t[0][0], t[0][1], t[1][0], t[1][1]);
    let det = a * d - b * c;
    let e = a * a + b * b + c * c + d * d;
    let root = (e * e - 4.0 * det * det).max(0.0).sqrt();
    let (s1, s2) = (((e + root) / 2.0).max(0.0).sqrt(), ((e - root) / 2.0).max(0.0).sqrt());
    let ang = py_mod((c - b).atan2(a + d).to_degrees(), 360.0);
    ((s1 * s2).max(1e-9).sqrt(), s1 / s2.max(1e-9), det, ang)
}

fn rad_credit(ratio: f64) -> f64 {
    if (RAD_LO..=RAD_HI).contains(&ratio) {
        1.0
    } else if ratio < RAD_LO {
        ((ratio - RAD_ZERO_LO) / (RAD_LO - RAD_ZERO_LO)).max(0.0)
    } else {
        ((RAD_ZERO_HI - ratio) / (RAD_ZERO_HI - RAD_HI)).max(0.0)
    }
}

fn conf_credit(c: f64) -> f64 {
    0.5 + 0.5 * (c / CONF_FULL).min(1.0)
}

pub fn assign(pred: &[[f64; 2]], rexp: &[f64], d: &[Det], tol: f64, slack: f64) -> (Vec<Option<usize>>, Vec<Option<f64>>) {
    let n = pred.len();
    if d.is_empty() {
        return (vec![None; n], vec![None; n]);
    }
    let mut cand: Vec<(f64, usize, usize, f64)> = vec![];
    for k in 0..n {
        let lim = tol * rexp[k] + slack;
        for (j, dt) in d.iter().enumerate() {
            let dist = (pred[k][0] - dt.x).hypot(pred[k][1] - dt.y);
            let ratio = dt.r / rexp[k];
            if dist <= lim && ratio > RAD_ZERO_LO && ratio < RAD_ZERO_HI && dt.conf >= CONF_SNAP {
                cand.push((dist / lim, k, j, dist));
            }
        }
    }
    cand.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let (mut out, mut dist) = (vec![None; n], vec![None; n]);
    let mut used = vec![false; d.len()];
    for (_, k, j, dd) in cand {
        if out[k].is_none() && !used[j] {
            out[k] = Some(j);
            dist[k] = Some(dd);
            used[j] = true;
        }
    }
    (out, dist)
}

pub fn pinned(s: &[[f64; 3]], idx: &[usize], w: f64) -> bool {
    let p: Vec<[f64; 3]> = idx.iter().map(|&i| s[i]).collect();
    let m = p.len();
    if m < 3 {
        return false;
    }
    let dp: Vec<Det> = p.iter().map(|q| Det { x: q[0], y: q[1], r: q[2], conf: 1.0 }).collect();
    let pts: Vec<[f64; 2]> = p.iter().map(|q| [q[0], q[1]]).collect();
    let ident: Vec<Option<usize>> = (0..m).map(Some).collect();
    for a in 0..m {
        for b in 0..m {
            if a == b || (a, b) == (0, 1) {
                continue;
            }
            let vp = [p[1][0] - p[0][0], p[1][1] - p[0][1]];
            let vq = [p[b][0] - p[a][0], p[b][1] - p[a][1]];
            let lp = vp[0].hypot(vp[1]);
            let s0 = vq[0].hypot(vq[1]) / lp.max(1e-9);
            if !(FIT_SCALE_LO..=FIT_SCALE_HI).contains(&s0) {
                continue;
            }
            let th = vq[1].atan2(vq[0]) - vp[1].atan2(vp[0]);
            let (c, si) = (s0 * th.cos(), s0 * th.sin());
            let t0 = [p[a][0] - (c * p[0][0] + (-si) * p[0][1]), p[a][1] - (si * p[0][0] + c * p[0][1])];
            let t: Aff = [[c, -si, t0[0]], [si, c, t0[1]]];
            let rexp: Vec<f64> = p.iter().map(|q| q[2] * s0).collect();
            let pred: Vec<[f64; 2]> = pts.iter().map(|q| apply(&t, *q)).collect();
            let (asg, _) = assign(&pred, &rexp, &dp, SEED_TOL, FINAL_SLACK * w);
            if asg.iter().any(Option::is_none) || asg == ident {
                continue;
            }
            let to: Vec<[f64; 2]> = asg.iter().map(|j| pts[j.unwrap_or(0)]).collect();
            let Some(t2) = similarity_fit(&pts, &to) else { continue };
            let s2 = shape(&t2).0;
            if !(FIT_SCALE_LO..=FIT_SCALE_HI).contains(&s2) {
                continue;
            }
            let rexp2: Vec<f64> = p.iter().map(|q| q[2] * s2).collect();
            let pred2: Vec<[f64; 2]> = pts.iter().map(|q| apply(&t2, *q)).collect();
            let (asg2, _) = assign(&pred2, &rexp2, &dp, MID_TOL, FINAL_SLACK * w);
            if asg2.iter().all(Option::is_some) && asg2 != ident {
                return false;
            }
        }
    }
    true
}

pub fn pinned_table(s: &[[f64; 3]], w: f64) -> Vec<bool> {
    let n = s.len().min(16);
    (0..1usize << n).map(|mask| pinned(s, &(0..n).filter(|i| mask >> i & 1 == 1).collect::<Vec<_>>(), w)).collect()
}

fn similarity_fit(p: &[[f64; 2]], q: &[[f64; 2]]) -> Option<Aff> {
    if p.len() < 2 {
        return None;
    }
    super::num::lsq_sim(p, q)
}

fn affine_fit(p: &[[f64; 2]], q: &[[f64; 2]]) -> Aff {
    super::num::lsq_aff(p, q)
}

pub struct PinMemo {
    w: f64,
    memo: RefCell<HashMap<(Vec<u64>, Vec<usize>), bool>>,
}

impl PinMemo {
    pub fn new(w: f64) -> PinMemo {
        PinMemo { w, memo: RefCell::new(HashMap::new()) }
    }
    fn get(&self, s: &[[f64; 3]], idx: &[usize]) -> bool {
        let key = (s.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>(), idx.to_vec());
        if let Some(&v) = self.memo.borrow().get(&key) {
            return v;
        }
        let v = pinned(s, idx, self.w);
        self.memo.borrow_mut().insert(key, v);
        v
    }
}

fn evaluate(t: &Aff, s: &[[f64; 3]], d: &[Det], frame: (f64, f64), w: f64, pin: &PinMemo) -> Placement {
    let (scale, aniso, _, ang) = shape(t);
    let pred: Vec<[f64; 2]> = s.iter().map(|q| apply(t, [q[0], q[1]])).collect();
    let rexp: Vec<f64> = s.iter().map(|q| q[2] * scale).collect();
    let (a, dist) = assign(&pred, &rexp, d, FINAL_TOL, FINAL_SLACK * w);
    let (fw, fh) = frame;
    let (mut credit, mut n_exp, mut m) = (vec![], 0usize, 0usize);
    for k in 0..s.len() {
        let (x, y) = (pred[k][0], pred[k][1]);
        let e = EDGE_IN * rexp[k];
        if e <= x && x <= fw - e && e <= y && y <= fh - e {
            n_exp += 1;
        }
        let Some(j) = a[k] else {
            credit.push(0.0);
            continue;
        };
        m += 1;
        let lim = FINAL_TOL * rexp[k] + FINAL_SLACK * w;
        let r = dist[k].unwrap_or(0.0) / lim;
        credit.push((1.0 - 0.5 * (r * r)) * rad_credit(d[j].r / rexp[k]) * conf_credit(d[j].conf));
    }
    let n = s.len();
    let mut sum = 0.0;
    for c in &credit {
        sum += c;
    }
    let den = (n_exp as f64).max(EXP_FRAC_MIN * n as f64).max(1.0);
    let evid = sum / den;
    let idx: Vec<usize> = (0..n).filter(|&k| a[k].is_some()).collect();
    let pinned = pin.get(s, &idx);
    Placement { t: *t, pred, rexp, assign: a, credit, sum, m, pinned, n_exp, evid, scale, aniso, angle: ang }
}

fn refine(t0: &Aff, s: &[[f64; 3]], d: &[Det], frame: (f64, f64), w: f64, pin: &PinMemo) -> Option<Placement> {
    let mut t = *t0;
    for tol in [SEED_TOL, MID_TOL] {
        let scale = shape(&t).0;
        let pred: Vec<[f64; 2]> = s.iter().map(|q| apply(&t, [q[0], q[1]])).collect();
        let rexp: Vec<f64> = s.iter().map(|q| q[2] * scale).collect();
        let (a, _) = assign(&pred, &rexp, d, tol, FINAL_SLACK * w);
        let idx: Vec<usize> = (0..s.len()).filter(|&k| a[k].is_some()).collect();
        if idx.len() < 2 {
            return None;
        }
        let p: Vec<[f64; 2]> = idx.iter().map(|&k| [s[k][0], s[k][1]]).collect();
        let q: Vec<[f64; 2]> = idx.iter().map(|&k| a[k].map(|j| [d[j].x, d[j].y]).unwrap_or([0.0; 2])).collect();
        let mut t2 = if idx.len() >= AFFINE_MIN { Some(affine_fit(&p, &q)) } else { similarity_fit(&p, &q) };
        let bad = match &t2 {
            None => true,
            Some(m2) => {
                let (sc, an, det, _) = shape(m2);
                !(det > 0.0) || an > ANISO_MAX || !(FIT_SCALE_LO..=FIT_SCALE_HI).contains(&sc)
            }
        };
        if bad {
            t2 = similarity_fit(&p, &q);
            let m2 = t2?;
            let sc = shape(&m2).0;
            if !(FIT_SCALE_LO..=FIT_SCALE_HI).contains(&sc) {
                return None;
            }
        }
        t = t2?;
    }
    Some(evaluate(&t, s, d, frame, w, pin))
}

fn seeds(s: &[[f64; 3]], d: &[Det]) -> Vec<(usize, Aff, Vec<i64>)> {
    let seed_idx: Vec<usize> = (0..d.len()).filter(|&j| d[j].conf >= CONF_SEED).collect();
    let n = s.len();
    if seed_idx.len() < 2 || n < 2 {
        return vec![];
    }
    let mut dp: Vec<(usize, usize)> = vec![];
    for &a in &seed_idx {
        for &b in &seed_idx {
            if a != b {
                dp.push((a, b));
            }
        }
    }
    let mut all: Vec<(usize, Aff, Vec<i64>)> = vec![];
    for i in 0..n {
        for j in i + 1..n {
            for &(a, b) in &dp {
                let (ps, pt) = (s[i], s[j]);
                let (qs, qt) = (&d[a], &d[b]);
                let vp = [pt[0] - ps[0], pt[1] - ps[1]];
                let vq = [qt.x - qs.x, qt.y - qs.y];
                let (lp, lq) = (vp[0].hypot(vp[1]), vq[0].hypot(vq[1]));
                let sc = lq / lp.max(1e-9);
                let r1 = qs.r / (ps[2] * sc);
                let r2 = qt.r / (pt[2] * sc);
                if !(sc >= SCALE_LO && sc <= SCALE_HI && r1 > RAD_ZERO_LO && r1 < RAD_ZERO_HI && r2 > RAD_ZERO_LO && r2 < RAD_ZERO_HI) {
                    continue;
                }
                let th = vq[1].atan2(vq[0]) - vp[1].atan2(vp[0]);
                let (c, si) = (sc * th.cos(), sc * th.sin());
                let t = [qs.x - (c * ps[0] + (-si) * ps[1]), qs.y - (si * ps[0] + c * ps[1])];
                let mut support = 0;
                let mut key = Vec::with_capacity(n);
                for k in 0..n {
                    let px = c * s[k][0] + (-si) * s[k][1] + t[0];
                    let py = si * s[k][0] + c * s[k][1] + t[1];
                    let rexp = s[k][2] * sc;
                    let (mut best, mut bj) = (f64::INFINITY, -1i64);
                    for (jj, dt) in d.iter().enumerate() {
                        let dd = (px - dt.x).hypot(py - dt.y);
                        let ratio = dt.r / rexp;
                        if dd <= SEED_TOL * rexp && ratio > RAD_ZERO_LO && ratio < RAD_ZERO_HI && dt.conf >= CONF_SNAP {
                            let v = dd / rexp;
                            if v < best {
                                best = v;
                                bj = jj as i64;
                            }
                        }
                    }
                    if bj >= 0 {
                        support += 1;
                    }
                    key.push(bj);
                }
                all.push((support, [[c, -si, t[0]], [si, c, t[1]]], key));
            }
        }
    }
    let neg: Vec<f64> = all.iter().map(|x| -(x.0 as f64)).collect();
    let mut out = vec![];
    for h in argsort_stable(&neg) {
        if all[h].0 < 3.min(n) {
            break;
        }
        out.push(all[h].clone());
    }
    out
}

fn distinct(a: &Placement, b: &Placement) -> bool {
    let d: Vec<f64> = a.pred.iter().zip(&b.pred).zip(&a.rexp).map(|((p, q), r)| (p[0] - q[0]).hypot(p[1] - q[1]) / r.max(1.0)).collect();
    np_mean(&d) > SAME_PLACE
}

fn face_placements(s: &[[f64; 3]], d: &[Det], frame: (f64, f64), w: f64, pin: &PinMemo) -> Vec<Placement> {
    let mut placed: Vec<Placement> = vec![];
    let mut tried = 0;
    let mut seen: Vec<Vec<i64>> = vec![];
    for (_, t, key) in seeds(s, d) {
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        tried += 1;
        if tried > SEEDS_KEPT {
            break;
        }
        if let Some(p) = refine(&t, s, d, frame, w, pin) {
            placed.push(p);
        }
    }
    let neg: Vec<f64> = placed.iter().map(|p| -p.sum).collect();
    let mut kept: Vec<Placement> = vec![];
    for i in argsort_stable(&neg) {
        let p = &placed[i];
        if kept.iter().all(|q| distinct(q, p) && q.assign != p.assign) {
            kept.push(p.clone());
        }
        if kept.len() >= PLACES_KEPT {
            break;
        }
    }
    kept
}

fn matched(p: &Placement) -> Vec<usize> {
    let mut v: Vec<usize> = p.assign.iter().flatten().copied().collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn dominates(b: &Placement, p: &Placement) -> bool {
    let (sb, sp) = (matched(b), matched(p));
    sp.iter().all(|x| sb.contains(x)) && sb.len() > sp.len() && b.sum - p.sum >= DOM_EXTRA_MIN
}

fn eligible(p: Option<&Placement>, n: usize) -> bool {
    p.is_some_and(|p| p.m >= 3.max((MATCH_FRAC_MIN * n as f64).ceil() as usize) && p.evid >= EVID_MIN && p.pinned)
}

fn pair_candidates(s: &[[f64; 3]], d: &[Det]) -> Option<PairCand> {
    let seed: Vec<usize> = (0..d.len()).filter(|&j| d[j].conf >= CONF_SEED).collect();
    let dd = (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1]);
    let mut rs = [s[0][2], s[1][2]];
    rs.sort_by(f64::total_cmp);
    let mut best: Option<PairCand> = None;
    for ia in 0..seed.len() {
        for ib in ia + 1..seed.len() {
            let (a, b) = (seed[ia], seed[ib]);
            let sc = (d[b].x - d[a].x).hypot(d[b].y - d[a].y) / dd;
            if !(PAIR_SCALE_LO..=PAIR_SCALE_HI).contains(&sc) {
                continue;
            }
            let mut rr = [d[a].r / sc, d[b].r / sc];
            rr.sort_by(f64::total_cmp);
            if rad_credit(rr[0] / rs[0]).min(rad_credit(rr[1] / rs[1])) <= 0.0 {
                continue;
            }
            let foreign = (0..d.len()).filter(|&j| j != a && j != b && d[j].conf >= CONF_FOREIGN).count();
            let cand = PairCand { pair: (a, b), scale: sc, foreign, credit: conf_credit(d[a].conf) + conf_credit(d[b].conf) };
            let better = match &best {
                None => true,
                Some(bc) => cand.foreign < bc.foreign || (cand.foreign == bc.foreign && -cand.credit < -bc.credit),
            };
            if better {
                best = Some(cand);
            }
        }
    }
    best
}

pub fn analyse(dets: &[Det], frame: (usize, usize), layouts: &[(u32, &[[f64; 3]])]) -> Analysis {
    let w = frame.0 as f64;
    let fr = (frame.0 as f64, frame.1 as f64);
    let pin = PinMemo::new(w);
    let faces = layouts
        .iter()
        .map(|&(f, s)| {
            let fit = if s.len() >= 3 {
                let places = face_placements(s, dets, fr, w, &pin);
                let ok = eligible(places.first(), s.len());
                Fit::Multi { n: s.len(), places, ok }
            } else if s.len() == 2 {
                let best = pair_candidates(s, dets);
                let ok = best.as_ref().is_some_and(|b| b.foreign == 0);
                Fit::Pair { n: 2, best, ok }
            } else {
                Fit::Pair { n: s.len(), best: None, ok: false }
            };
            (f, fit)
        })
        .collect();
    Analysis { faces }
}

fn own_rival(places: &[Placement]) -> Option<&Placement> {
    let b = places.first()?;
    for p in &places[1..] {
        if dominates(b, p) {
            continue;
        }
        if b.sum - p.sum < OWN_MARGIN {
            return Some(p);
        }
        return None;
    }
    None
}

fn own_clear(r: &Fit) -> bool {
    match r {
        Fit::Pair { .. } => true,
        Fit::Multi { places, .. } => own_rival(places).is_none(),
    }
}

fn face_clear(res: &Analysis, f: u32, margin: f64) -> (bool, String) {
    let Some(r) = res.get(f) else { return (false, String::new()) };
    for (g, o) in &res.faces {
        if *g == f || !o.has_best() {
            continue;
        }
        match (r, o) {
            (Fit::Pair { .. }, Fit::Pair { ok, .. }) => {
                if *ok {
                    return (false, format!("face {g} fits the same pair"));
                }
            }
            (Fit::Pair { .. }, _) => {
                if o.ok() {
                    return (false, format!("face {g} fits too"));
                }
            }
            (_, Fit::Pair { .. }) => {}
            (Fit::Multi { places: rp, .. }, Fit::Multi { n: on, places: op, .. }) => {
                let b = &rp[0];
                let complete = b.m >= b.n_exp;
                for p in op {
                    if eligible(Some(p), *on) {
                        if dominates(b, p) {
                            continue;
                        }
                    } else if complete || p.m < 2.max(b.m.saturating_sub(PARTIAL_GAP)) {
                        continue;
                    }
                    if b.evid - p.evid < margin {
                        return (false, format!("face {g} nearly as good ({:.2} vs {:.2})", p.evid, b.evid));
                    }
                }
            }
        }
    }
    (true, String::new())
}

fn score(r: &Fit) -> f64 {
    match r {
        Fit::Multi { places, .. } => places.first().map_or(0.0, |b| b.evid),
        Fit::Pair { best, ok, .. } => {
            if best.is_none() {
                0.0
            } else if *ok {
                1.0
            } else {
                0.0
            }
        }
    }
}

fn answer(dets: &[Det], res: &Analysis, f: u32, sure: bool, why: String) -> Answer {
    let r = res.get(f);
    let sc = r.map_or(0.0, score);
    let unsure = Answer { face: Some(f), sure: false, spots: None, assign: None, angle: None, score: sc, why: why.clone() };
    if !sure {
        return unsure;
    }
    match r {
        Some(Fit::Multi { n, places, .. }) => {
            let p = &places[0];
            let mut spots = vec![];
            let mut asg = vec![];
            for k in 0..*n {
                match p.assign[k] {
                    None => spots.push([p.pred[k][0], p.pred[k][1], p.rexp[k]]),
                    Some(j) => spots.push([dets[j].x, dets[j].y, dets[j].r]),
                }
                asg.push(p.assign[k]);
            }
            Answer { face: Some(f), sure: true, spots: Some(spots), assign: Some(asg), angle: Some(p.angle), score: sc, why }
        }
        _ => Answer { face: Some(f), sure: true, spots: None, assign: None, angle: None, score: sc, why },
    }
}

pub fn decide(dets: &[Det], res: &Analysis, chosen: Option<u32>) -> Answer {
    if let Some(k) = chosen.filter(|k| res.get(*k).is_some()) {
        let r = res.get(k).unwrap_or(&Fit::Pair { n: 0, best: None, ok: false });
        if r.ok() && own_clear(r) {
            let (clear, _) = face_clear(res, k, FACE_MARGIN_CHOSEN);
            if clear {
                return answer(dets, res, k, true, "chosen face fits".into());
            }
        }
    }
    let cands: Vec<u32> = res.faces.iter().filter(|(_, r)| r.ok()).map(|(f, _)| *f).collect();
    if cands.is_empty() {
        return Answer { face: None, sure: false, spots: None, assign: None, angle: None, score: 0.0, why: "no face fits".into() };
    }
    let multi: Vec<u32> = cands.iter().copied().filter(|f| res.get(*f).is_some_and(|r| !r.is_pair())).collect();
    let pool = if multi.is_empty() { cands } else { multi };
    let key = |g: u32| match res.get(g) {
        Some(Fit::Multi { places, .. }) => places.first().map_or(f64::NEG_INFINITY, |b| b.evid),
        Some(Fit::Pair { best: Some(b), .. }) => -b.scale.ln().abs(),
        _ => f64::NEG_INFINITY,
    };
    let mut f = pool[0];
    for &g in &pool[1..] {
        if key(g) > key(f) {
            f = g;
        }
    }
    let Some(rf) = res.get(f) else { return answer(dets, res, f, false, String::new()) };
    if !own_clear(rf) {
        return answer(dets, res, f, false, format!("two placements of face {f} fit"));
    }
    let (clear, why) = face_clear(res, f, FACE_MARGIN);
    if !clear {
        return answer(dets, res, f, false, why);
    }
    answer(dets, res, f, true, "auto".into())
}

pub fn geo_ok(res: &Analysis, f: u32, asg: &[Option<usize>], geo_min: usize) -> bool {
    let Some(Fit::Multi { places, .. }) = res.get(f) else { return false };
    places.iter().any(|p| {
        p.m >= geo_min
            && asg.iter().zip(&p.assign).all(|(a, b)| a.is_none() || b.is_none() || a == b)
            && asg.iter().zip(&p.assign).filter(|(a, b)| a.is_some() && a == b).count() >= geo_min
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face_match::num::det2;

    fn face4() -> Vec<[f64; 3]> {
        vec![[250.0, 200.0, 28.0], [610.0, 200.0, 28.0], [250.0, 440.0, 28.0], [610.0, 440.0, 28.0], [820.0, 230.0, 28.0]]
    }
    fn face6() -> Vec<[f64; 3]> {
        vec![[300.0, 130.0, 28.0], [420.0, 130.0, 28.0], [300.0, 560.0, 28.0], [420.0, 560.0, 28.0], [560.0, 250.0, 28.0]]
    }

    #[test]
    fn an_even_rectangle_is_not_pinned_but_with_the_fifth_spot_it_is() {
        for s in [face4(), face6()] {
            assert!(!pinned(&s, &[0, 1, 2, 3], 1024.0), "네모로 놓인 자리 넷은 번호를 정하지 못한다");
            assert!(pinned(&s, &[0, 1, 2, 3, 4], 1024.0));
            assert!(pinned(&s, &[0, 1, 4], 1024.0));
            assert!(!pinned(&s, &[0, 4], 1024.0), "자리 둘은 늘 정해지지 않는다");
        }
        let t = pinned_table(&face4(), 1024.0);
        assert_eq!(t.len(), 32);
        assert!(!t[0b01111] && t[0b11111]);
    }

    fn place(s: &[[f64; 3]], m: &Aff, conf: f64) -> Vec<Det> {
        s.iter().map(|q| { let a = apply(m, [q[0], q[1]]); Det { x: a[0], y: a[1], r: q[2], conf } }).collect()
    }

    #[test]
    fn turned_face_4_is_sure_and_numbered_without_a_picture() {
        let th: f64 = 180f64.to_radians();
        let m: Aff = [[th.cos(), -th.sin(), 1100.0], [th.sin(), th.cos(), 760.0]];
        let dets = place(&face4(), &m, 0.8);
        let s4 = face4();
        let s6 = face6();
        let res = analyse(&dets, (1024, 768), &[(4, &s4), (6, &s6)]);
        let a = decide(&dets, &res, None);
        assert_eq!((a.face, a.sure), (Some(4), true), "{}", a.why);
        assert_eq!(a.assign, Some(vec![Some(0), Some(1), Some(2), Some(3), Some(4)]));
        assert!((a.angle.unwrap() - 180.0).abs() < 1e-6);
    }

    #[test]
    fn mirrored_face_4_does_not_fit_face_4() {
        let dets: Vec<Det> = face4().iter().map(|q| Det { x: 1024.0 - q[0], y: q[1], r: q[2], conf: 0.8 }).collect();
        let s4 = face4();
        let res = analyse(&dets, (1024, 768), &[(4, &s4)]);
        let a = decide(&dets, &res, None);
        assert!(!a.sure || a.face != Some(4), "{a:?}");
        if let Some(Fit::Multi { places, .. }) = res.get(4) {
            assert!(places.iter().all(|p| p.m < 5), "거울 배치에 다섯을 모두 놓으면 안 된다");
            assert!(places.iter().all(|p| det2(&p.t) > 0.0));
        }
    }

    #[test]
    fn face_6_without_the_fifth_spot_is_not_sure() {
        let th: f64 = 90f64.to_radians();
        let m: Aff = [[th.cos(), -th.sin(), 900.0], [th.sin(), th.cos(), -50.0]];
        let dets: Vec<Det> = place(&face6(), &m, 0.8).into_iter().take(4).collect();
        let s6 = face6();
        let res = analyse(&dets, (1024, 768), &[(6, &s6)]);
        let a = decide(&dets, &res, None);
        assert!(!a.sure, "{a:?}");
        let a = decide(&dets, &res, Some(6));
        assert!(!a.sure, "{a:?}");
    }

    #[test]
    fn geo_ok_needs_the_same_screws_under_three_spots() {
        let th: f64 = 0.0;
        let m: Aff = [[th.cos(), -th.sin(), 10.0], [th.sin(), th.cos(), 5.0]];
        let dets = place(&face4(), &m, 0.8);
        let s4 = face4();
        let res = analyse(&dets, (1024, 768), &[(4, &s4)]);
        assert!(geo_ok(&res, 4, &[Some(0), Some(1), Some(2), Some(3), Some(4)], 3));
        assert!(geo_ok(&res, 4, &[Some(0), Some(1), Some(2), None, None], 3));
        assert!(!geo_ok(&res, 4, &[Some(0), Some(2), Some(1), Some(3), Some(4)], 3));
        assert!(!geo_ok(&res, 4, &[Some(0), Some(1), None, None, None], 3));
        assert!(!geo_ok(&res, 6, &[Some(0), Some(1)], 3));
    }
}
