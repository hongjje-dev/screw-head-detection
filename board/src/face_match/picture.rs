//! 면 사진과 지금 사진이 맞는 정도를 사진 증거로 측정한다.
//! 입력: 두 사진의 SIFT 특징점과 기울기, 변환 가설. 출력: 씨앗 변환, 짝의 수, 방향이 맞는 정도.
//! 1) SIFT 근접 짝을 찾는다. 180도 뒤집힌 기술자도 본다.
//! 2) 방향 히스토그램과 이동 칸에 투표해 변환 씨앗을 만든다.
//! 3) guided_count: 가설 변환으로 옮겼을 때 맞는 짝의 수.
//! 4) edge_sparse: 기울기가 강한 가장자리에서 두 사진의 방향이 맞는 정도(cos2 의 가중 평균).

use super::num::{Aff, argsort_quick, np_sum, py_mod};

pub const SIDE: f64 = 640.0;
pub const CAM_FEATURES: u32 = 800;
pub const KNN: usize = 4;
pub const GUIDE_TOL: f64 = 6.0;
pub const GUIDE_ANG: f64 = 20.0;
pub const GUIDE_DMAX: f64 = 0.55;
pub const SEED_BIN: f64 = 10.0;
pub const SEED_TOP: usize = 3;
pub const SEED_T_BIN: f32 = 12.0;
pub const SEED_MIN: usize = 4;
pub const EDGE_DOWN: usize = 2;
pub const EDGE_BLUR: f64 = 1.0;
pub const EDGE_KEEP: f64 = 0.25;
pub const EDGE_MIN_PIX: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grad {
    pub w: usize,
    pub h: usize,
    pub gx: Vec<f32>,
    pub gy: Vec<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sift {
    pub pts: Vec<[f32; 2]>,
    pub ang: Vec<f32>,
    pub desc: Vec<f32>,
    pub k: f64,
}

impl Sift {
    pub fn len(&self) -> usize {
        self.pts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pts.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edges {
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
    pub gx: Vec<f32>,
    pub gy: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pair {
    pub ci: u32,
    pub fi: u32,
    pub d: f32,
    pub flip: bool,
}

pub fn perm() -> [usize; 128] {
    let mut p = [0usize; 128];
    for i in 0..4 {
        for j in 0..4 {
            for o in 0..8 {
                p[(i * 4 + j) * 8 + o] = ((3 - i) * 4 + (3 - j)) * 8 + o;
            }
        }
    }
    p
}

pub fn flip_desc(desc: &[f32]) -> Vec<f32> {
    let p = perm();
    desc.chunks_exact(128).flat_map(|row| p.iter().map(move |&k| row[k])).collect()
}

fn dot128(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for j in 0..8 {
            acc[j] += x[j] * y[j];
        }
    }
    ((acc[0] + acc[1]) + (acc[2] + acc[3])) + ((acc[4] + acc[5]) + (acc[6] + acc[7]))
}

pub fn knn_pairs(cam: &[f32], face: &[f32], face_flip: &[f32]) -> Vec<Pair> {
    let (nc, nf) = (cam.len() / 128, face.len() / 128);
    if nc == 0 || nf < 2 {
        return vec![];
    }
    let k = KNN.min(nf);
    let mut out = Vec::with_capacity(2 * nc * k);
    for (flip, fd) in [(false, face), (true, face_flip)] {
        let mut best: Vec<(f32, u32)> = Vec::with_capacity(k + 1);
        for (ci, c) in cam.chunks_exact(128).enumerate() {
            best.clear();
            for (fi, f) in fd.chunks_exact(128).enumerate() {
                let d2 = (2.0f32 - 2.0f32 * dot128(c, f)).max(0.0);
                if best.len() == k && d2 >= best[k - 1].0 {
                    continue;
                }
                let at = best.iter().position(|&(v, _)| d2 < v).unwrap_or(best.len());
                best.insert(at, (d2, fi as u32));
                best.truncate(k);
            }
            out.extend(best.iter().map(|&(d2, fi)| Pair { ci: ci as u32, fi, d: d2.sqrt(), flip }));
        }
    }
    out
}

fn ang_diff(a: f64, b: f64) -> f64 {
    py_mod(a - b + 180.0, 360.0) - 180.0
}

pub fn kp_turn(cam: &Sift, face: &Sift, p: &Pair) -> f64 {
    let d = cam.ang[p.ci as usize] - face.ang[p.fi as usize];
    py_mod(f64::from(d) + if p.flip { 180.0 } else { 0.0 }, 360.0)
}

pub fn guided_count(cam: &Sift, face: &Sift, pairs: &[Pair], m: &Aff) -> (usize, usize) {
    if pairs.is_empty() {
        return (0, 0);
    }
    let turn = super::num::angle_of(m);
    let (kf, kc) = (face.k as f32, cam.k);
    let mut plain: Vec<u32> = vec![];
    let mut flip: Vec<u32> = vec![];
    for p in pairs.iter().filter(|p| f64::from(p.d) <= GUIDE_DMAX) {
        let fpt = face.pts[p.fi as usize];
        let (fx, fy) = (f64::from(fpt[0] / kf), f64::from(fpt[1] / kf));
        let px = fx * m[0][0] + fy * m[0][1] + m[0][2];
        let py = fx * m[1][0] + fy * m[1][1] + m[1][2];
        let c = cam.pts[p.ci as usize];
        let d = (px * kc - f64::from(c[0])).hypot(py * kc - f64::from(c[1]));
        let da = ang_diff(kp_turn(cam, face, p), turn).abs();
        if d <= GUIDE_TOL && da <= GUIDE_ANG {
            if p.flip { flip.push(p.ci) } else { plain.push(p.ci) }
        }
    }
    plain.sort_unstable();
    plain.dedup();
    flip.sort_unstable();
    flip.dedup();
    let only_flip = flip.iter().filter(|c| plain.binary_search(c).is_err()).count();
    (plain.len(), only_flip)
}

pub fn sift_seeds(cam: &Sift, face: &Sift, pairs: &[Pair]) -> Vec<(Aff, usize)> {
    let p: Vec<&Pair> = pairs.iter().filter(|p| f64::from(p.d) <= GUIDE_DMAX).collect();
    if p.len() < SEED_MIN {
        return vec![];
    }
    let turns: Vec<f64> = p.iter().map(|q| kp_turn(cam, face, q)).collect();
    let nb = (360.0 / SEED_BIN).round() as usize;
    let mut hist0 = vec![0.0f64; nb];
    for t in &turns {
        hist0[((t / SEED_BIN) as i64).rem_euclid(nb as i64) as usize] += 1.0;
    }
    let hist: Vec<f64> = (0..nb).map(|i| (hist0[i] + hist0[(i + nb - 1) % nb]) + hist0[(i + 1) % nb]).collect();
    let neg: Vec<f64> = hist.iter().map(|v| -v).collect();
    let mut seeds = vec![];
    let mut used: Vec<usize> = vec![];
    let (kf, kc) = (face.k as f32, cam.k as f32);
    for b in argsort_quick(&neg) {
        if seeds.len() >= SEED_TOP {
            break;
        }
        if used.iter().any(|&u| (b as i64 - u as i64).abs().min(nb as i64 - (b as i64 - u as i64).abs()) <= 1) {
            continue;
        }
        used.push(b);
        let centre = (b as f64 + 0.5) * SEED_BIN;
        let sel: Vec<usize> = (0..p.len()).filter(|&i| ang_diff(turns[i], centre).abs() <= 1.5 * SEED_BIN).collect();
        if sel.len() < SEED_MIN {
            continue;
        }
        let th = median(&sel.iter().map(|&i| turns[i]).collect::<Vec<_>>()).to_radians();
        let (c, s) = (th.cos() as f32, th.sin() as f32);
        let fp: Vec<[f32; 2]> = sel.iter().map(|&i| face.pts[p[i].fi as usize]).map(|q| [q[0] / kf * kc, q[1] / kf * kc]).collect();
        let cp: Vec<[f32; 2]> = sel.iter().map(|&i| cam.pts[p[i].ci as usize]).collect();
        let tb: Vec<[i64; 2]> = fp
            .iter()
            .zip(&cp)
            .map(|(f, q)| {
                let rx = c * f[0] - s * f[1];
                let ry = s * f[0] + c * f[1];
                [((q[0] - rx) / SEED_T_BIN).floor() as i64, ((q[1] - ry) / SEED_T_BIN).floor() as i64]
            })
            .collect();
        let mut keys: Vec<[i64; 2]> = tb.clone();
        keys.sort_unstable();
        keys.dedup();
        let cnt: Vec<f64> = keys.iter().map(|k| tb.iter().filter(|t| *t == k).count() as f64).collect();
        let mut score = cnt.clone();
        for (i, k) in keys.iter().enumerate() {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if dx != 0 || dy != 0 {
                        if let Ok(j) = keys.binary_search(&[k[0] + dx, k[1] + dy]) {
                            score[i] += cnt[j];
                        }
                    }
                }
            }
        }
        let best = (0..keys.len()).fold(0, |b, i| if score[i] > score[b] { i } else { b });
        let near: Vec<usize> = (0..tb.len()).filter(|&i| (tb[i][0] - keys[best][0]).abs() <= 1 && (tb[i][1] - keys[best][1]).abs() <= 1).collect();
        if near.len() < SEED_MIN {
            continue;
        }
        let f2: Vec<[f64; 2]> = near.iter().map(|&i| [f64::from(fp[i][0]), f64::from(fp[i][1])]).collect();
        let c2: Vec<[f64; 2]> = near.iter().map(|&i| [f64::from(cp[i][0]), f64::from(cp[i][1])]).collect();
        let Some(m) = super::num::lsq_sim(&f2, &c2) else { continue };
        let ck = cam.k;
        seeds.push(([[m[0][0], m[0][1], m[0][2] / ck], [m[1][0], m[1][1], m[1][2] / ck]], near.len()));
    }
    seeds
}

fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 }
}

pub fn edge_list(g: &Grad) -> Edges {
    let n = g.w * g.h;
    if n == 0 || g.gx.len() != n || g.gy.len() != n {
        return Edges::default();
    }
    let mag: Vec<f32> = g.gx.iter().zip(&g.gy).map(|(x, y)| x.hypot(*y)).collect();
    let thr = quantile_f32(&mag, 1.0 - EDGE_KEEP) as f32;
    let mut e = Edges::default();
    for (i, m) in mag.iter().enumerate() {
        if *m >= thr {
            e.xs.push((i % g.w) as f32);
            e.ys.push((i / g.w) as f32);
            e.gx.push(g.gx[i]);
            e.gy.push(g.gy[i]);
        }
    }
    e
}

pub fn quantile_f32(a: &[f32], q: f64) -> f64 {
    let n = a.len();
    let virt = (n as f64 - 1.0) * q;
    let prev = virt.floor();
    let lo = (prev as usize).min(n - 1);
    let hi = (lo + 1).min(n - 1);
    let mut s = a.to_vec();
    let (_, lo_v, right) = s.select_nth_unstable_by(lo, |x, y| x.total_cmp(y));
    let lo_v = *lo_v;
    let hi_v = if hi == lo { lo_v } else { right.iter().copied().fold(f32::INFINITY, f32::min) };
    let gamma = virt - prev;
    let diff = f64::from(hi_v - lo_v);
    if gamma >= 0.5 { f64::from(hi_v) - diff * (1.0 - gamma) } else { f64::from(lo_v) + diff * gamma }
}

pub fn edge_sparse(e: &Edges, f: &Grad, m: &Aff) -> Option<f64> {
    edge_sparse_xy(e, &FaceGrad::from(f), m)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceGrad {
    pub w: usize,
    pub h: usize,
    pub gxy: Vec<[f32; 2]>,
}

impl From<&Grad> for FaceGrad {
    fn from(g: &Grad) -> FaceGrad {
        FaceGrad { w: g.w, h: g.h, gxy: g.gx.iter().zip(&g.gy).map(|(&x, &y)| [x, y]).collect() }
    }
}

pub fn edge_sparse_xy(e: &Edges, f: &FaceGrad, m: &Aff) -> Option<f64> {
    let k = 1.0 / EDGE_DOWN as f64;
    let t = [m[0][2] * k, m[1][2] * k];
    let ai = super::num::inv2(m)?;
    let (t0, t1) = (t[0] as f32, t[1] as f32);
    let a = [[ai[0][0] as f32, ai[0][1] as f32], [ai[1][0] as f32, ai[1][1] as f32]];
    let (w, h) = (f.w as f32, f.h as f32);
    let mut idx: Vec<usize> = vec![];
    let mut fxs: Vec<f32> = vec![];
    let mut fys: Vec<f32> = vec![];
    for i in 0..e.xs.len() {
        let dx = e.xs[i] - t0;
        let dy = e.ys[i] - t1;
        let fx = a[0][0] * dx + a[0][1] * dy;
        let fy = a[1][0] * dx + a[1][1] * dy;
        if fx >= 1.0 && fx < w - 2.0 && fy >= 1.0 && fy < h - 2.0 {
            idx.push(i);
            fxs.push(fx);
            fys.push(fy);
        }
    }
    if idx.len() < EDGE_MIN_PIX {
        return None;
    }
    let n = idx.len();
    let mut num = Vec::with_capacity(n);
    let mut den = Vec::with_capacity(n);
    for q in 0..n {
        let (fx, fy) = (fxs[q], fys[q]);
        let (x0, y0) = (fx as i32, fy as i32);
        let (ax, ay) = (f64::from(fx) - f64::from(x0), f64::from(fy) - f64::from(y0));
        let o = y0 as usize * f.w + x0 as usize;
        let (p00, p01, p10, p11) = (f.gxy[o], f.gxy[o + 1], f.gxy[o + f.w], f.gxy[o + f.w + 1]);
        let samp = |c: usize| {
            (f64::from(p00[c]) * (1.0 - ax) + f64::from(p01[c]) * ax) * (1.0 - ay) + (f64::from(p10[c]) * (1.0 - ax) + f64::from(p11[c]) * ax) * ay
        };
        let (fgx, fgy) = (samp(0), samp(1));
        let bx = ai[0][0] * fgx + ai[1][0] * fgy;
        let by = ai[0][1] * fgx + ai[1][1] * fgy;
        let i = idx[q];
        let (cx, cy) = (e.gx[i], e.gy[i]);
        let (cxd, cyd) = (f64::from(cx), f64::from(cy));
        let dot = cxd * bx + cyd * by;
        let crs = cxd * by - cyd * bx;
        let wgt = (f64::from(cx * cx + cy * cy) * (bx * bx + by * by)).sqrt() + 1e-6;
        num.push((dot * dot - crs * crs) / wgt);
        den.push(wgt);
    }
    Some(np_sum(&num) / np_sum(&den))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perm_turns_the_cell_grid_and_is_its_own_inverse() {
        let p = perm();
        assert_eq!(p[0], 15 * 8);
        assert_eq!(p[7], 15 * 8 + 7);
        assert_eq!(p[8], 14 * 8);
        let mut seen = [false; 128];
        for (i, &k) in p.iter().enumerate() {
            assert_eq!(p[k], i);
            seen[k] = true;
        }
        assert!(seen.iter().all(|&s| s));
        let d: Vec<f32> = (0..256).map(|i| i as f32).collect();
        let f = flip_desc(&d);
        assert_eq!(f[0], 120.0);
        assert_eq!(f[128], 128.0 + 120.0);
    }

    fn unit(seed: u32) -> Vec<f32> {
        let mut v: Vec<f32> = (0..128).map(|i| ((i as u32 * 2654435761u32.wrapping_add(seed)) % 97) as f32).collect();
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter_mut().for_each(|x| *x /= n);
        v
    }

    #[test]
    fn knn_pairs_finds_itself_and_its_flipped_self() {
        let face: Vec<f32> = (0..6).flat_map(unit).collect();
        let flip = flip_desc(&face);
        let cam: Vec<f32> = unit(3).into_iter().chain(flip_desc(&unit(4))).collect();
        let p = knn_pairs(&cam, &face, &flip);
        assert_eq!(p.len(), 2 * 2 * 4);
        assert_eq!((p[0].ci, p[0].fi, p[0].flip), (0, 3, false));
        assert!(p[0].d < 1e-3);
        let f1 = p.iter().find(|q| q.ci == 1 && q.flip).unwrap();
        assert_eq!(f1.fi, 4);
        assert!(f1.d < 1e-3);
        assert!(knn_pairs(&cam, &face[..128], &flip[..128]).is_empty());
        assert!(knn_pairs(&[], &face, &flip).is_empty());
    }

    #[test]
    fn quantile_matches_numpy_linear() {
        let a: Vec<f32> = (0..9).map(|i| i as f32).collect();
        assert_eq!(quantile_f32(&a, 0.75), 6.0);
        let b = [0.0f32, 1.0, 2.0, 4.0];
        assert_eq!(quantile_f32(&b, 0.75), 2.5);
        let c = [0.0f32, 10.0];
        assert_eq!(quantile_f32(&c, 0.75), 7.5);
    }

    #[test]
    fn edge_list_keeps_the_strongest_quarter_in_row_order() {
        let g = Grad { w: 4, h: 2, gx: vec![0., 1., 2., 3., 4., 5., 6., 7.], gy: vec![0.; 8] };
        let e = edge_list(&g);
        assert_eq!((e.xs.clone(), e.ys.clone()), (vec![2.0, 3.0], vec![1.0, 1.0]));
        assert_eq!(e.gx, vec![6.0, 7.0]);
    }

    #[test]
    fn edge_sparse_is_one_on_itself_and_minus_one_when_crossed() {
        let (w, h) = (40usize, 30usize);
        let mut g = Grad { w, h, gx: vec![0.0; w * h], gy: vec![0.0; w * h] };
        for y in 0..h {
            for x in 0..w {
                let a = (x as f32 * 0.3 + y as f32 * 0.7).sin();
                g.gx[y * w + x] = 1.0 + a;
                g.gy[y * w + x] = 0.5 - a;
            }
        }
        let e = Edges {
            xs: (0..w * h).map(|i| (i % w) as f32).collect(),
            ys: (0..w * h).map(|i| (i / w) as f32).collect(),
            gx: g.gx.clone(),
            gy: g.gy.clone(),
        };
        let id: Aff = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let s = edge_sparse(&e, &g, &id).unwrap();
        assert!((s - 1.0).abs() < 1e-6, "{s}");
        let crossed = Edges { gx: g.gy.iter().map(|v| -v).collect(), gy: g.gx.clone(), ..e.clone() };
        let s2 = edge_sparse(&crossed, &g, &id).unwrap();
        assert!((s2 + 1.0).abs() < 1e-6, "{s2}");
        assert!(edge_sparse(&e, &g, &[[1.0, 0.0, 70.0], [0.0, 1.0, 0.0]]).is_none());
    }

    #[test]
    fn guided_count_counts_each_camera_point_once() {
        let face = Sift { pts: vec![[100.0, 100.0], [200.0, 50.0]], ang: vec![10.0, 20.0], desc: vec![], k: 0.5 };
        let cam = Sift { pts: vec![[120.0, 110.0], [500.0, 500.0]], ang: vec![10.0, 200.0], desc: vec![], k: 0.5 };
        let m: Aff = [[1.0, 0.0, 40.0], [0.0, 1.0, 20.0]];
        let pairs = [
            Pair { ci: 0, fi: 0, d: 0.2, flip: false },
            Pair { ci: 0, fi: 0, d: 0.3, flip: true },
            Pair { ci: 0, fi: 1, d: 0.2, flip: false },
            Pair { ci: 1, fi: 0, d: 0.6, flip: false },
        ];
        assert_eq!(guided_count(&cam, &face, &pairs, &m), (1, 0));
        let cam2 = Sift { ang: vec![190.0, 0.0], ..cam.clone() };
        assert_eq!(guided_count(&cam2, &face, &pairs, &m), (0, 1));
        assert_eq!(guided_count(&cam, &face, &[], &m), (0, 0));
    }

    #[test]
    fn sift_seeds_find_the_turn_and_shift() {
        let th: f64 = 30f64.to_radians();
        let fpts: Vec<[f32; 2]> = (0..12).map(|i| [(40 + 37 * i % 300) as f32, (30 + 53 * i % 200) as f32]).collect();
        let face = Sift { pts: fpts.clone(), ang: (0..12).map(|i| (i * 25) as f32).collect(), desc: vec![], k: 0.5 };
        let cpts: Vec<[f32; 2]> = fpts.iter().map(|p| {
            let (x, y) = (f64::from(p[0]), f64::from(p[1]));
            [(x * th.cos() - y * th.sin() + 50.0) as f32, (x * th.sin() + y * th.cos() - 20.0) as f32]
        }).collect();
        let cam = Sift { pts: cpts, ang: face.ang.iter().map(|a| (a + 30.0) % 360.0).collect(), desc: vec![], k: 0.5 };
        let pairs: Vec<Pair> = (0..12).map(|i| Pair { ci: i, fi: i, d: 0.1, flip: false }).collect();
        let seeds = sift_seeds(&cam, &face, &pairs);
        assert!(!seeds.is_empty());
        let (m, votes) = seeds[0];
        assert_eq!(votes, 12);
        assert!((super::super::num::angle_of(&m) - 30.0).abs() < 1e-3);
        assert!((m[0][2] - 100.0).abs() < 1e-2 && (m[1][2] + 40.0).abs() < 1e-2, "{m:?}");
        assert!(sift_seeds(&cam, &face, &pairs[..3]).is_empty());
    }
}
