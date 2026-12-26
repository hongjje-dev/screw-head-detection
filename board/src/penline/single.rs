//! 흰 펜 선을 한 번 읽는다.
//! 입력: prep 이 준비한 사진. 출력: 각도와 품질, 못 읽으면 이유(Why).
//! 1) 고리가 사진 밖으로 나가거나 포화된 화소가 많으면 그만둔다.
//! 2) 머리: 고리 밝기에서 문턱을 정해 밝은 덩어리를 찾는다(높은 문턱으로 씨앗, 낮은 문턱으로 넓힘).
//!    둘레를 따라가는 가는 호는 반사로 보고 무게를 줄인다.
//!    남은 덩어리의 가중 2차 모멘트로 직선을 맞추고, 선에서 먼 조각을 빼고 다시 맞춘다.
//! 3) 몸: 극좌표 대비에서 덩어리를 찾아 하나 또는 둘의 짝을 후보로 만든다.
//!    중심을 지나는지, 길쭉한지, 머리 선과 같은 획인지로 점수를 준다.
//! 4) 고른 선 위의 다른 조각을 더한다. 다음 후보와의 점수 차이도 품질에 넣는다.
//! 5) 머리 축에서 몸 축을 뺀 것이 각도다.

use super::num::{band32, fold, hist_bin, percentiles, ramp, ramp32, search_left, search_right, sum32};
use super::onestroke::{align_factor, misalignment, paint_grey, same_stroke};
use super::prep::{BODY_GROW, BODY_SEED, Polar, Prep};
use super::{img, trig};
use crate::angle::py;

pub const HEAD_SEED: (f64, f64) = (0.45, 0.85);
pub const HEAD_GROW: (f64, f64) = (0.36, 1.00);
pub const HEAD_RAMP: f64 = 0.04;
pub const HEAD_LEVEL: f64 = 0.50;
pub const HEAD_GROW_K: f64 = 0.70;
pub const HEAD_NOISE: f64 = 8.0;
pub const HEAD_CONTRAST: f64 = 1.22;
pub const HEAD_PART: (f64, f64) = (0.10, 0.30);
pub const ARC_ACROSS: (f64, f64) = (50.0, 70.0);
pub const ARC_ELONG: (f64, f64) = (2.0, 3.0);
pub const HEAD_THICK: (f64, f64) = (0.16, 0.26);
pub const HEAD_BESIDE: (f64, f64) = (0.15, 0.35);
pub const HEAD_REFIT: usize = 2;
pub const HEAD_REL: (f64, f64) = (0.08, 0.20);
pub const HEAD_FAR: (f64, f64) = (0.20, 0.35);
pub const HEAD_LONG: (f64, f64) = (0.28, 0.38);
pub const HEAD_NEED: (f64, f64) = (0.5, 1.0);
pub const HEAD_ELONG: (f64, f64) = (1.0, 1.6);

pub const BODY_RAMP: f64 = 0.05;
pub const BODY_LEVEL: f64 = 0.20;
pub const BODY_NOISE: f64 = 6.0;
pub const BODY_GROW_K: f64 = 0.5;
pub const BODY_PART: (f64, f64) = (0.30, 0.90);
pub const BODY_PARTS: usize = 6;
pub const BODY_ON_LINE: f64 = 0.20;
pub const BODY_NEED: (f64, f64) = (0.6, 1.2);
pub const BODY_STRONG: f64 = 3.0;
pub const BODY_DOMINANT: (f64, f64) = (0.50, 0.62);
pub const BODY_OFF: (f64, f64) = (0.45, 0.75);
pub const BODY_ELONG: (f64, f64) = (2.0, 3.5);
pub const SAME_STROKE: (f64, f64) = (0.28, 0.48);
pub const CLIP_BODY: f64 = 0.06;
pub const CLIP_HEAD: f64 = 0.25;
pub const CLEAN_WIDTH: f64 = 0.11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Read,
    HeadOutside,
    BodyOutside,
    Washed,
    HeadFlat,
    HeadNoPart,
    HeadArcs,
    HeadWeak,
    BodyNoPart,
    BodyWeak,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Read => "",
            Why::HeadOutside => "head ring outside the picture",
            Why::BodyOutside => "body ring outside the picture",
            Why::Washed => "washed out",
            Why::HeadFlat => "head: nothing brighter than the ring",
            Why::HeadNoPart => "head: no paint part",
            Why::HeadArcs => "head: only thin arcs (reflections)",
            Why::HeadWeak => "head: too little paint, no direction, or a short piece far from the centre",
            Why::BodyNoPart => "body: no paint part",
            Why::BodyWeak => "body: too little paint, no line towards the screw, or two marks",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub m: f64,
    pub mx: f64,
    pub my: f64,
    pub axis: f64,
    pub long: f64,
    pub short: f64,
}

pub fn fit(s: &[f64; 6]) -> Option<Fit> {
    let m = s[0];
    if !(m > 1e-9) {
        return None;
    }
    let (mx, my) = (s[1] / m, s[2] / m);
    let (sxx, syy, sxy) = (s[3] / m - mx * mx, s[4] / m - my * my, s[5] / m - mx * my);
    let half = py::hypot((sxx - syy) / 2.0, sxy);
    let mid = (sxx + syy) / 2.0;
    let axis = py::fmod((0.5 * (2.0 * sxy).atan2(sxx - syy)).to_degrees(), 180.0);
    Some(Fit { m, mx, my, axis, long: ((mid + half).max(0.0) + 1.0 / 12.0).sqrt(), short: ((mid - half).max(0.0) + 1.0 / 12.0).sqrt() })
}

pub fn arc_like(f: Option<&Fit>, rk: f64, k: f64, thick: Option<(f64, f64)>) -> f64 {
    let Some(f) = f else { return 0.0 };
    let across = ramp(fold(f.axis - f.my.atan2(f.mx).to_degrees()).abs(), ARC_ACROSS.0, ARC_ACROSS.1);
    let strip = ramp(f.long / f.short, ARC_ELONG.0, ARC_ELONG.1);
    match thick {
        None => across * strip,
        Some((lo, hi)) => {
            let t = f.m / (3.464 * f.long * k) / rk;
            across * strip * (1.0 - ramp(t, lo, hi))
        }
    }
}

pub fn offset(f: &Fit) -> f64 {
    let (c, s) = (f.axis.to_radians().cos(), f.axis.to_radians().sin());
    (-s * f.mx + c * f.my).abs()
}

pub fn add_pixel(s: &mut [f64; 6], w: f64, x: f64, y: f64) {
    s[0] += w;
    s[1] += w * x;
    s[2] += w * y;
    s[3] += w * x * x;
    s[4] += w * y * y;
    s[5] += w * x * y;
}

pub fn weighted_total(sums: &[[f64; 6]], pf: &[f64]) -> [f64; 6] {
    sums.iter().zip(pf).fold([0.0; 6], |mut t, (s, p)| {
        for (a, b) in t.iter_mut().zip(s) {
            *a += b * p;
        }
        t
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeadWindow {
    pub i0: usize,
    pub j0: usize,
    pub w: usize,
    pub h: usize,
    pub dx: Vec<f32>,
    pub dy: Vec<f32>,
    pub d: Vec<f32>,
}

pub fn head_window(p: &Prep, cx: f64, cy: f64, r: f64) -> HeadWindow {
    let hh = HEAD_GROW.1 * r + 1.0;
    let (j0, j1) = (search_left(&p.xs, cx - hh), search_right(&p.xs, cx + hh));
    let (i0, i1) = (search_left(&p.ys, cy - hh), search_right(&p.ys, cy + hh));
    let (w, h) = (j1.saturating_sub(j0), i1.saturating_sub(i0));
    let dx: Vec<f32> = p.xs[j0..j0 + w].iter().map(|x| x - cx as f32).collect();
    let dy: Vec<f32> = p.ys[i0..i0 + h].iter().map(|y| y - cy as f32).collect();
    let d = dy.iter().flat_map(|y| dx.iter().map(move |x| (x * x + y * y).sqrt() / r as f32)).collect();
    HeadWindow { i0, j0, w, h, dx, dy, d }
}

fn in_ring(d: f32, ring: (f64, f64)) -> bool {
    d >= ring.0 as f32 && d <= ring.1 as f32
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadLine {
    pub fit: Fit,
    pub q: f64,
    pub grey: f64,
}

pub fn head_line(win: &HeadWindow, g: &[f32], noise: f64, k: f64, r: f64, hlev: f64) -> Result<HeadLine, Why> {
    let rk = r * k;
    let n_px = win.w * win.h;
    let hring: Vec<bool> = win.d.iter().map(|&d| in_ring(d, HEAD_SEED)).collect();
    let mut hist = [0u32; 256];
    for q in 0..n_px {
        if hring[q] {
            hist[hist_bin(g[q])] += 1;
        }
    }
    let pc = percentiles(&hist, &[0.50, 0.99]);
    let (med, top) = (pc[0], pc[1]);
    if top < HEAD_CONTRAST * med || top - med < HEAD_NOISE * noise {
        return Err(Why::HeadFlat);
    }
    let seed_t = med + HEAD_LEVEL * hlev * (top - med);
    let grow_t = med + HEAD_GROW_K * HEAD_LEVEL * hlev * (top - med);
    let mask: Vec<u8> = (0..n_px).map(|q| (g[q] >= grow_t as f32 && in_ring(win.d[q], HEAD_GROW)) as u8).collect();
    let (n, lab) = img::label8(&mask, win.w, win.h);
    let mut cnt = vec![0.0f64; n];
    for q in 0..n_px {
        if g[q] >= seed_t as f32 && hring[q] {
            cnt[lab[q] as usize] += 1.0;
        }
    }
    cnt[0] = 0.0;
    let sig: Vec<f64> = cnt.iter().map(|c| ramp(c / rk, HEAD_PART.0, HEAD_PART.1)).collect();
    let mut hs = vec![[0.0f64; 6]; n];
    let mut wts = vec![0.0f64; n_px];
    let mut any = false;
    for q in 0..n_px {
        let l = lab[q] as usize;
        let wgt = (ramp32(g[q], grow_t, seed_t) * band32(win.d[q], HEAD_GROW.0, HEAD_GROW.1, HEAD_RAMP)) as f64 * sig[l];
        wts[q] = wgt;
        if wgt > 0.0 {
            any = true;
            add_pixel(&mut hs[l], wgt, win.dx[q % win.w] as f64, win.dy[q / win.w] as f64);
        }
    }
    if !any {
        return Err(Why::HeadNoPart);
    }
    let mut pf: Vec<f64> = hs.iter().map(|s| if s[0] > 0.0 { 1.0 - arc_like(fit(s).as_ref(), rk, k, Some(HEAD_THICK)) } else { 0.0 }).collect();
    let pm: Vec<f64> = hs.iter().zip(&pf).map(|(s, p)| s[0] * p).collect();
    let pm_max = pm.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !(pm_max > 0.0) {
        return Err(Why::HeadArcs);
    }
    for (p, m) in pf.iter_mut().zip(&pm) {
        *p *= ramp(m / pm_max, HEAD_REL.0, HEAD_REL.1);
    }
    let mut hm = fit(&weighted_total(&hs, &pf)).ok_or(Why::HeadNoPart)?;
    let mut used: Option<Vec<f64>> = None;
    for _ in 0..HEAD_REFIT {
        let (c, s) = (hm.axis.to_radians().cos(), hm.axis.to_radians().sin());
        let pf2: Vec<f64> = hs
            .iter()
            .zip(&pf)
            .map(|(q, p)| {
                let (mx, my) = (q[1] / q[0].max(1e-9), q[2] / q[0].max(1e-9));
                let dist = (-s * (mx - hm.mx) + c * (my - hm.my)).abs() / r;
                p * (1.0 - ramp(dist, HEAD_BESIDE.0, HEAD_BESIDE.1))
            })
            .collect();
        match fit(&weighted_total(&hs, &pf2)) {
            Some(again) => (hm, used) = (again, Some(pf2)),
            None => {
                used = None;
                break;
            }
        }
    }
    let pf = used.unwrap_or(pf);
    let wh: Vec<f64> = wts.iter().zip(&lab).map(|(w, &l)| w * pf[l as usize]).collect();
    let gv: Vec<f64> = g[..n_px].iter().map(|&v| v as f64).collect();
    let grey = paint_grey(&wh, &gv);
    let q_far = (1.0 - ramp(offset(&hm) / r, HEAD_FAR.0, HEAD_FAR.1)).max(ramp(hm.long / r, HEAD_LONG.0, HEAD_LONG.1));
    let q = ramp(hm.m / rk, HEAD_NEED.0, HEAD_NEED.1).min(ramp(hm.long / hm.short, HEAD_ELONG.0, HEAD_ELONG.1)).min(q_far);
    if q <= 0.0 { Err(Why::HeadWeak) } else { Ok(HeadLine { fit: hm, q, grey }) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    pub score: f64,
    pub fitq: f64,
    pub fit: Fit,
    pub off: f64,
    pub members: Vec<usize>,
    pub mis: f64,
}

pub fn rate(s: &[[f64; 6]], e: &[f64], members: &[usize], r: f64, head_off: f64) -> Option<Cand> {
    let total = members.iter().fold([0.0f64; 6], |mut t, &i| {
        for (a, b) in t.iter_mut().zip(&s[i]) {
            *a += b;
        }
        t
    });
    let f = fit(&total)?;
    let (off, elong) = (offset(&f) / r, f.long / f.short);
    let fitq = (1.0 - ramp(off, BODY_OFF.0, BODY_OFF.1)) * ramp(elong, BODY_ELONG.0, BODY_ELONG.1);
    let pieces: Vec<(Fit, f64)> = members.iter().filter_map(|&i| fit(&s[i]).map(|fi| (fi, e[i]))).collect();
    let mis = misalignment(&pieces, f.axis);
    let fitq = fitq * align_factor(mis);
    let sel = fitq * same_stroke(off, head_off);
    let ev = members.iter().fold(0.0, |t, &i| t + e[i]);
    Some(Cand { score: ev * sel, fitq, fit: f, off, members: members.to_vec(), mis })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyLine {
    pub fit: Fit,
    pub q: f64,
    pub grey: f64,
}

pub fn body_ring(b: &Polar, k: f64, r: f64) -> Result<f64, Why> {
    let rk = r * k;
    let n = trig::N;
    let (mut ring, mut clipped): (Vec<f32>, Vec<f32>) = (vec![], vec![]);
    for i in 0..b.nr {
        if !in_ring(b.rho[i] / r as f32, BODY_SEED) {
            continue;
        }
        for q in i * n..(i + 1) * n {
            if b.inside[q] {
                ring.push(b.area[i]);
                if b.clip[q] {
                    clipped.push(b.area[i]);
                }
            }
        }
    }
    let ring_area = sum32(&ring) as f64;
    let full_area = std::f64::consts::PI * (BODY_SEED.1 * BODY_SEED.1 - BODY_SEED.0 * BODY_SEED.0) * rk * rk;
    if ring_area < 0.5 * full_area {
        return Err(Why::BodyOutside);
    }
    Ok(sum32(&clipped) as f64 / ring_area)
}

pub fn body_line(b: &Polar, noise: f64, k: f64, r: f64, blev: f64, head_off: f64) -> Result<BodyLine, Why> {
    let rk = r * k;
    let n = trig::N;
    let cells = b.nr * n;
    let seed_c = BODY_LEVEL.max(BODY_NOISE * noise / (b.level + 1e-3)) * blev;
    let grow_c = BODY_GROW_K * seed_c;
    let dp: Vec<f32> = b.rho.iter().map(|v| v / r as f32).collect();
    let mask: Vec<u8> = (0..cells).map(|q| (b.con[q] >= grow_c as f32 && in_ring(dp[q / n], BODY_GROW) && b.inside[q]) as u8).collect();
    let (count, lab) = img::label8_wrap(&mask, n, b.nr);
    let mut cnt = vec![0.0f64; count];
    for q in 0..cells {
        if b.con[q] >= seed_c as f32 && in_ring(dp[q / n], BODY_SEED) && b.inside[q] {
            cnt[lab[q] as usize] += b.area[q / n] as f64;
        }
    }
    cnt[0] = 0.0;
    let sig: Vec<f64> = cnt.iter().map(|c| ramp(c / rk, BODY_PART.0, BODY_PART.1)).collect();
    let mut s = vec![[0.0f64; 6]; count];
    let mut e = vec![0.0f64; count];
    let cap = (BODY_STRONG * seed_c) as f32;
    let mut sel: Vec<(usize, f64)> = vec![];
    for q in 0..cells {
        let (i, l) = (q / n, lab[q] as usize);
        let wgt = (ramp32(b.con[q], grow_c, seed_c) * band32(dp[i], BODY_GROW.0, BODY_GROW.1, BODY_RAMP)) as f64 * sig[l] * b.area[i] as f64;
        if wgt > 0.0 {
            sel.push((q, wgt));
            add_pixel(&mut s[l], wgt, b.px[q] as f64, b.py[q] as f64);
            e[l] += wgt * b.con[q].min(cap) as f64;
        }
    }
    if sel.is_empty() {
        return Err(Why::BodyNoPart);
    }
    for l in 0..count {
        if s[l][0] > 0.0 {
            let keep = 1.0 - arc_like(fit(&s[l]).as_ref(), rk, k, None);
            s[l].iter_mut().for_each(|v| *v *= keep);
            e[l] *= keep;
        }
    }
    let mut ids: Vec<usize> = (0..count).filter(|&l| s[l][0] > 1e-6).collect();
    ids.sort_by(|&a, &c| e[c].partial_cmp(&e[a]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&c)));
    ids.truncate(BODY_PARTS);
    if ids.is_empty() {
        return Err(Why::BodyNoPart);
    }
    let singles = ids.iter().map(|&i| vec![i]);
    let pairs = ids.iter().enumerate().flat_map(|(a, &i)| ids[a + 1..].iter().map(move |&j| vec![i, j]));
    let mut cands: Vec<Cand> = singles.chain(pairs).filter_map(|m| rate(&s, &e, &m, r, head_off)).collect();
    cands.sort_by(|a, c| c.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then(a.members.len().cmp(&c.members.len())).then(a.members.cmp(&c.members)));
    let Some(mut best) = cands.first().cloned() else { return Err(Why::BodyNoPart) };
    if best.score > 0.0 {
        let (c, sn) = (best.fit.axis.to_radians().cos(), best.fit.axis.to_radians().sin());
        let more: Vec<usize> = ids
            .iter()
            .copied()
            .filter(|i| !best.members.contains(i) && (-sn * (s[*i][1] / s[*i][0] - best.fit.mx) + c * (s[*i][2] / s[*i][0] - best.fit.my)).abs() <= BODY_ON_LINE * r)
            .collect();
        if !more.is_empty() {
            let members: Vec<usize> = best.members.iter().copied().chain(more).collect();
            if let Some(wider) = rate(&s, &e, &members, r, head_off) {
                best = wider;
            }
        }
    }
    let rival = cands.iter().filter(|c| !c.members.iter().any(|i| best.members.contains(i))).map(|c| c.score).fold(0.0, f64::max);
    let dom = if best.score > 0.0 { best.score / (best.score + rival) } else { 0.0 };
    let (bw, bg): (Vec<f64>, Vec<f64>) = sel.iter().filter(|(q, _)| best.members.contains(&(lab[*q] as usize))).map(|&(q, w)| (w, b.pol[q] as f64)).unzip();
    let grey = paint_grey(&bw, &bg);
    let off_diff = (head_off - best.off).abs();
    let q = ramp(best.fit.m / rk, BODY_NEED.0, BODY_NEED.1).min(best.fitq).min(ramp(dom, BODY_DOMINANT.0, BODY_DOMINANT.1)).min(1.0 - ramp(off_diff, SAME_STROKE.0, SAME_STROKE.1));
    if q <= 0.0 { Err(Why::BodyWeak) } else { Ok(BodyLine { fit: best.fit, q, grey }) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Single {
    pub turn: Option<f64>,
    pub why: Why,
    pub q_head: f64,
    pub q_body: f64,
    pub clean: bool,
    pub head: Option<Fit>,
    pub body: Option<Fit>,
    pub cx: f64,
    pub cy: f64,
    pub head_grey: f64,
    pub body_grey: f64,
}

pub fn single(p: &Prep, b: &Polar, cx: f64, cy: f64, r: f64, hlev: f64, blev: f64) -> Single {
    let none = |why: Why| Single { turn: None, why, q_head: 0.0, q_body: 0.0, clean: false, head: None, body: None, cx, cy, head_grey: 0.0, body_grey: 0.0 };
    let win = head_window(p, cx, cy, r);
    let ring_n = win.d.iter().filter(|&&d| in_ring(d, HEAD_SEED)).count();
    if ring_n < 30 {
        return none(Why::HeadOutside);
    }
    let clip_body = match body_ring(b, p.k, r) {
        Ok(v) => v,
        Err(why) => return none(why),
    };
    let at = |q: usize| (win.i0 + q / win.w) * p.w + win.j0 + q % win.w;
    let clip_n = (0..win.w * win.h).filter(|&q| in_ring(win.d[q], HEAD_SEED) && p.clip[at(q)] != 0).count();
    let clip_head = clip_n as f64 / ring_n as f64;
    if clip_body > CLIP_BODY || clip_head > CLIP_HEAD {
        return none(Why::Washed);
    }
    let g: Vec<f32> = (0..win.w * win.h).map(|q| p.g[at(q)]).collect();
    let head = match head_line(&win, &g, p.noise, p.k, r, hlev) {
        Ok(h) => h,
        Err(why) => return none(why),
    };
    let body = match body_line(b, p.noise, p.k, r, blev, offset(&head.fit) / r) {
        Ok(v) => v,
        Err(why) => return Single { head: Some(head.fit), ..none(why) },
    };
    let clean = head.fit.short / r <= CLEAN_WIDTH && body.fit.short / r <= CLEAN_WIDTH;
    Single {
        turn: Some(fold(head.fit.axis - body.fit.axis)),
        why: Why::Read,
        q_head: head.q,
        q_body: body.q,
        clean,
        head: Some(head.fit),
        body: Some(body.fit),
        cx,
        cy,
        head_grey: head.grey,
        body_grey: body.grey,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sums(pts: &[(f64, f64, f64)]) -> [f64; 6] {
        pts.iter().fold([0.0; 6], |mut s, &(w, x, y)| {
            add_pixel(&mut s, w, x, y);
            s
        })
    }

    #[test]
    fn fit_gives_centre_axis_and_spreads() {
        let f = fit(&sums(&[(1.0, 0.0, 0.0), (1.0, 1.0, 1.0), (1.0, 2.0, 2.0)])).unwrap();
        assert!((f.axis - 45.0).abs() < 1e-9 && (f.mx, f.my, f.m) == (1.0, 1.0, 3.0), "{f:?}");
        assert!((f.long - (4.0f64 / 3.0 + 1.0 / 12.0).sqrt()).abs() < 1e-12 && (f.short - (1.0f64 / 12.0).sqrt()).abs() < 1e-12);
        assert!((fit(&sums(&[(1.0, 5.0, 0.0), (2.0, 5.0, 3.0)])).unwrap().axis - 90.0).abs() < 1e-9);
        assert_eq!(fit(&sums(&[(1.0, 0.0, 7.0), (1.0, 4.0, 7.0)])).unwrap().axis, 0.0);
        assert!(fit(&[0.0; 6]).is_none() && fit(&[1e-10, 0.0, 0.0, 0.0, 0.0, 0.0]).is_none());
    }

    #[test]
    fn fit_uses_python_hypot_to_the_last_bit() {
        let s = [60.0, 305.44, 236.19, 2104.27, 1210.88, 1325.96];
        let f = fit(&s).unwrap();
        assert_eq!((f.m, f.mx, f.my, f.axis), (60.0, 5.0906666666666665, 3.9365, 21.32973411650983));
        assert_eq!((f.long.to_bits(), f.short.to_bits()), (0x4009_5a91_ac87_e9ac, 0x3fff_db55_120e_5b9b), "{} {}", f.long, f.short);
        assert_eq!((f.long, f.short), (3.169223163507203, 1.9910479264560539));
    }

    #[test]
    fn offset_is_the_distance_of_the_line_from_the_origin() {
        assert!((offset(&fit(&sums(&[(1.0, 0.0, 7.0), (1.0, 4.0, 7.0)])).unwrap()) - 7.0).abs() < 1e-12);
        assert!(offset(&fit(&sums(&[(1.0, -2.0, -2.0), (1.0, 3.0, 3.0)])).unwrap()) < 1e-12);
    }

    #[test]
    fn arc_like_marks_thin_strips_across_the_radius_only() {
        let across: Vec<(f64, f64, f64)> = (-6..=6).map(|y| (1.0, 10.0, y as f64)).collect();
        let along: Vec<(f64, f64, f64)> = (4..=16).map(|x| (1.0, x as f64, 0.0)).collect();
        let (fa, fl) = (fit(&sums(&across)).unwrap(), fit(&sums(&along)).unwrap());
        assert_eq!(arc_like(Some(&fa), 20.0, 1.0, None), 1.0);
        assert_eq!(arc_like(Some(&fl), 20.0, 1.0, None), 0.0);
        assert_eq!(arc_like(None, 20.0, 1.0, None), 0.0);
        assert_eq!(arc_like(Some(&fa), 20.0, 1.0, Some(HEAD_THICK)), 1.0);
        let fat = Fit { m: fa.m * 6.0, ..fa };
        assert_eq!(arc_like(Some(&fat), 20.0, 1.0, Some(HEAD_THICK)), 0.0);
    }

    #[test]
    fn weighted_total_scales_each_part() {
        let s = [[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], [10.0, 20.0, 30.0, 40.0, 50.0, 60.0]];
        assert_eq!(weighted_total(&s, &[1.0, 0.5]), [6.0, 12.0, 18.0, 24.0, 30.0, 36.0]);
        assert_eq!(weighted_total(&s, &[0.0, 0.0]), [0.0; 6]);
    }

    #[test]
    fn rate_prefers_lines_that_point_at_the_centre() {
        let towards: Vec<(f64, f64, f64)> = (25..=40).map(|x| (1.0, x as f64, 0.0)).collect();
        let beside: Vec<(f64, f64, f64)> = (25..=40).map(|x| (1.0, x as f64, 20.0)).collect();
        let s = [[0.0; 6], sums(&towards), sums(&beside)];
        let e = [0.0, 4.0, 4.0];
        let (a, b) = (rate(&s, &e, &[1], 20.0, 0.0).unwrap(), rate(&s, &e, &[2], 20.0, 0.0).unwrap());
        assert_eq!((a.fitq, a.score, a.off, a.mis), (1.0, 4.0, 0.0, 0.0));
        assert_eq!((b.fitq, b.score), (0.0, 0.0));
        assert!(rate(&s, &e, &[0], 20.0, 0.0).is_none());
        assert_eq!(rate(&s, &e, &[1, 2], 20.0, 0.0).unwrap().members, vec![1, 2]);
    }

    #[test]
    fn rate_drops_a_mark_whose_pieces_do_not_line_up() {
        let right: Vec<(f64, f64, f64)> = (25..=40).map(|x| (1.0, x as f64, 0.0)).collect();
        let left_line: Vec<(f64, f64, f64)> = (-40..=-25).map(|x| (1.0, x as f64, 0.0)).collect();
        let left_cross: Vec<(f64, f64, f64)> = (-8..=8).map(|y| (1.0, -30.0, y as f64)).collect();
        let speck: Vec<(f64, f64, f64)> = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (1.0, -30.0 + x as f64, y as f64))).collect();
        let s = [[0.0; 6], sums(&right), sums(&left_line), sums(&left_cross), sums(&speck)];
        let e = [0.0, 4.0, 4.0, 4.0, 4.0];
        let line = rate(&s, &e, &[1, 2], 20.0, 0.0).unwrap();
        assert_eq!((line.mis, line.fitq), (0.0, 1.0));
        let cross = rate(&s, &e, &[1, 3], 20.0, 0.0).unwrap();
        assert!(cross.fit.axis.min(180.0 - cross.fit.axis) < 1e-6, "짝의 선은 가로 {}", cross.fit.axis);
        assert!((cross.mis - 45.0).abs() < 1e-6 && cross.fitq == 0.0 && cross.score == 0.0, "{cross:?}");
        let dot = rate(&s, &e, &[1, 4], 20.0, 0.0).unwrap();
        assert!(dot.mis < 1e-6 && dot.fitq == 1.0, "{dot:?}");
    }

    #[test]
    fn rate_prefers_the_mark_that_continues_the_head_stroke() {
        let through: Vec<(f64, f64, f64)> = (25..=40).map(|x| (1.0, x as f64, 0.0)).collect();
        let beside: Vec<(f64, f64, f64)> = (25..=40).map(|x| (1.0, x as f64, 7.0)).collect();
        let s = [[0.0; 6], sums(&through), sums(&beside)];
        let e = [0.0, 4.0, 4.0];
        let (a, b) = (rate(&s, &e, &[1], 20.0, 0.4).unwrap(), rate(&s, &e, &[2], 20.0, 0.4).unwrap());
        assert_eq!((a.fitq, b.fitq, b.off), (1.0, 1.0, 0.35));
        assert!((a.score - 4.0 * 0.4).abs() < 1e-12 && b.score == 4.0, "{} {}", a.score, b.score);
        let (a, b) = (rate(&s, &e, &[1], 20.0, 0.0).unwrap(), rate(&s, &e, &[2], 20.0, 0.0).unwrap());
        assert!(a.score == 4.0 && (b.score - 4.0 * (1.0 - (0.35 - 0.28) / 0.2)).abs() < 1e-12, "{} {}", a.score, b.score);
    }

    #[test]
    fn why_texts_are_fixed() {
        assert_eq!(Why::Washed.text(), "washed out");
        assert_eq!(Why::Read.text(), "");
    }
}
