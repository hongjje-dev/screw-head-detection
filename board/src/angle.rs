//! 나사 머리와 몸에 그은 펜 선에서 머리가 돌아간 각도를 읽는다.
//! 색 펜 전부와 흰 펜의 예전 방식이 여기 있다.
//! 입력: 사진, 나사 원, 펜 색, 문턱값. 출력: Measure.
//! 1) 나사 둘레를 잘라 반지름이 일정한 화소 수가 되게 줄이고, 화소마다 중심 거리를 셈한다.
//! 2) HSV 로 바꾼다.
//! 3) 색 펜: 색상, 채도, 명도로 펜 화소를 고르고 머리 띠와 몸 띠로 나눈다.
//!    머리 화소를 돌려 가며 몸 화소와 합쳐 가장 곧은 한 줄이 되는 각도를 찾는다.
//!    넓은 간격으로 찾은 뒤 좁은 간격으로 다시 찾는다.
//! 4) 흰 펜: 띠의 밝기 중앙값보다 밝고 채도가 낮은 화소를 고른다. 덩어리의 길쭉함과 방향을 보고
//!    테두리 반사를 버린다. 머리 축과 몸 축의 차이가 각도다.
//! 5) 한쪽만 보이면 문턱을 낮춰 다시 보고, 그 답에는 어림이라는 표시를 한다.
//! py 모듈은 numpy, 파이썬과 같은 방식의 합, 평균, 나머지 계산이다.
//! pairwise 는 NumPy(BSD-3-Clause), hypot 은 CPython(PSF License), HSV 정수 변환은 OpenCV(Apache-2.0)의 방식을 옮긴 것이다 (THIRD_PARTY.md).

use crate::cv::Image;
use crate::model::{Measure, Status};
use std::os::raw::{c_int, c_uchar};

unsafe extern "C" {
    fn sb_angle_resize_area(src: *const c_uchar, w: c_int, h: c_int, step: usize, ow: c_int, oh: c_int, out: *mut c_uchar) -> c_int;
    fn sb_angle_open(src: *const c_uchar, w: c_int, h: c_int, shape: c_int, kw: c_int, kh: c_int, out: *mut c_uchar) -> c_int;
    fn sb_angle_components(mask: *const c_uchar, w: c_int, h: c_int, labels: *mut c_int, areas: *mut c_int, cap: c_int) -> c_int;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pen {
    White,
    Color { hue: i32, dh: i32, smin: i32, vmin: i32 },
}

pub fn pen(name: &str) -> Option<Pen> {
    let c = |hue, dh| Some(Pen::Color { hue, dh, smin: 90, vmin: 45 });
    match name {
        "흰색" => Some(Pen::White),
        "노랑" => c(25, 10),
        "초록" => c(65, 14),
        "분홍" => c(160, 10),
        "파랑" => c(104, 10),
        "주황" => c(13, 7),
        "빨강" => c(178, 8),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub head: (f64, f64),
    pub body: (f64, f64),
    pub min_px: f64,
    pub min_line: f64,
    pub min_body_elong: f64,
    pub work_r: f64,
    pub head_w: (f64, f64),
    pub body_w: (f64, f64),
    pub pos_rh: f64,
    pub pos_rb: f64,
    pub pos_floor: f64,
    pub rel_body: f64,
    pub rel_tophat: f64,
    pub estimate: bool,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            head: (0.38, 0.80),
            body: (1.20, 2.20),
            min_px: 0.03,
            min_line: 0.93,
            min_body_elong: 10.0,
            work_r: 40.0,
            head_w: (0.45, 0.80),
            body_w: (1.00, 2.20),
            pos_rh: 0.40,
            pos_rb: 0.85,
            pos_floor: 130.0,
            rel_body: 20.0,
            rel_tophat: 20.0,
            estimate: true,
        }
    }
}

const OPEN_MIN_R: f64 = 25.0;
const SMAX: i32 = 70;
const HEAD_FLOOR: f64 = 140.0;
const HEAD_REL: f64 = 70.0;
const HEAD_V_EMPTY: f64 = 60.0;
const BODY_V_EMPTY: f64 = 100.0;
const HEAD_MIN_AREA: f64 = 0.004;
const BODY_MIN_AREA: f64 = 0.012;
const RIM_ELONG: f64 = 2.5;
const RIM_OFF: f64 = 55.0;
const BODY_ELONG: f64 = 1.8;
const BODY_OFF: f64 = 35.0;
const GROUP_DEG: f64 = 20.0;
const BG_K: f64 = 1.0;
const EST_HEAD_FLOOR: f64 = 110.0;
const EST_HEAD_REL: f64 = 40.0;
const EST_RH: f64 = 0.70;
const EST_POS_FLOOR: f64 = 110.0;
const EST_REL_BODY: f64 = 10.0;
const EST_REL_TOPHAT: f64 = 12.0;
const EST_SAT_V: i32 = 250;
const EST_SAT_FRAC: f64 = 0.10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WhiteRule {
    pub head_floor: f64,
    pub head_rel: f64,
    pub est_head_floor: f64,
    pub est_head_rel: f64,
    pub est_rh: f64,
    pub est_pos_floor: f64,
    pub est_rel_body: f64,
    pub est_rel_tophat: f64,
}

impl Default for WhiteRule {
    fn default() -> Self {
        WhiteRule {
            head_floor: HEAD_FLOOR,
            head_rel: HEAD_REL,
            est_head_floor: EST_HEAD_FLOOR,
            est_head_rel: EST_HEAD_REL,
            est_rh: EST_RH,
            est_pos_floor: EST_POS_FLOOR,
            est_rel_body: EST_REL_BODY,
            est_rel_tophat: EST_REL_TOPHAT,
        }
    }
}

pub fn measure(img: &Image, cx: f64, cy: f64, r: f64, pen: &Pen, p: &Params) -> Measure {
    measure_with_rule(img, cx, cy, r, pen, p, &WhiteRule::default())
}

pub fn measure_with_rule(img: &Image, cx: f64, cy: f64, r: f64, pen: &Pen, p: &Params, rule: &WhiteRule) -> Measure {
    let Some(c) = crop(img, cx, cy, r, p) else {
        return Measure::default();
    };
    let rk = r * c.k;
    let hsv = hsv(&c.bgr, c.w);
    let got = match *pen {
        Pen::White => measure_white(&c, &hsv, rk, p, rule),
        Pen::Color { hue, dh, smin, vmin } => pen_mask(&hsv, c.w, c.h, (hue, dh, smin, vmin), rk).map(|m| measure_color(&m, &c, rk, p)),
    };
    got.unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Crop {
    pub w: usize,
    pub h: usize,
    pub bgr: Vec<u8>,
    pub d: Vec<f64>,
    pub dx: Vec<f64>,
    pub dy: Vec<f64>,
    pub k: f64,
}

pub fn window(w: usize, h: usize, cx: f64, cy: f64, r: f64, outer: f64) -> Option<(usize, usize, usize, usize)> {
    if !(cx.is_finite() && cy.is_finite() && r.is_finite() && r > 0.0 && outer.is_finite()) {
        return None;
    }
    let big = (r * outer).ceil();
    if !(0.0..1e9).contains(&big) {
        return None;
    }
    let rr = big as i64;
    let span = |c: f64, n: usize| {
        let ic = c.trunc() as i64;
        let lo = ic.saturating_sub(rr).max(0);
        let hi = ic.saturating_add(rr).saturating_add(1).min(n as i64);
        (hi > lo).then_some((lo as usize, hi as usize))
    };
    let (x0, x1) = span(cx, w)?;
    let (y0, y1) = span(cy, h)?;
    Some((x0, y0, x1, y1))
}

pub fn work_size(rw: usize, rh: usize, r: f64, work_r: f64) -> Option<(usize, usize)> {
    if !(work_r > 0.0 && r > work_r) || rw == 0 || rh == 0 {
        return None;
    }
    let k = work_r / r;
    let side = |n: usize| ((n as f64 * k).round_ties_even() as usize).max(1);
    Some((side(rw), side(rh)))
}

pub fn geometry(x0: usize, y0: usize, rw: usize, rh: usize, w: usize, h: usize, cx: f64, cy: f64, r: f64) -> (Vec<f64>, Vec<f64>, Vec<f64>, f64) {
    let kx = w as f64 / rw.max(1) as f64;
    let ky = h as f64 / rh.max(1) as f64;
    let xs: Vec<f64> = (0..w).map(|x| x0 as f64 + (x as f64 + 0.5) / kx - 0.5 - cx).collect();
    let ys: Vec<f64> = (0..h).map(|y| y0 as f64 + (y as f64 + 0.5) / ky - 0.5 - cy).collect();
    let dx: Vec<f64> = ys.iter().flat_map(|_| xs.iter().copied()).collect();
    let dy: Vec<f64> = ys.iter().flat_map(|&y| std::iter::repeat_n(y, w)).collect();
    let d = dx.iter().zip(&dy).map(|(x, y)| x.hypot(*y) / r).collect();
    (d, dx, dy, (kx + ky) / 2.0)
}

pub fn crop(img: &Image, cx: f64, cy: f64, r: f64, p: &Params) -> Option<Crop> {
    if img.bgr.len() < img.w.checked_mul(img.h)?.checked_mul(3)? {
        return None;
    }
    let (x0, y0, x1, y1) = window(img.w, img.h, cx, cy, r, p.body.1)?;
    let (rw, rh) = (x1 - x0, y1 - y0);
    let (w, h, bgr) = match work_size(rw, rh, r, p.work_r) {
        Some((ow, oh)) => (ow, oh, resize_area(img, (x0, y0, rw, rh), ow, oh)?),
        None => (rw, rh, (y0..y1).fold(Vec::with_capacity(rw * rh * 3), |mut v, y| {
            v.extend_from_slice(&img.bgr[(y * img.w + x0) * 3..(y * img.w + x1) * 3]);
            v
        })),
    };
    let (d, dx, dy, k) = geometry(x0, y0, rw, rh, w, h, cx, cy, r);
    Some(Crop { w, h, bgr, d, dx, dy, k })
}

const fn frecpe(x: f32) -> f32 {
    let b = x.to_bits();
    let exp = (b >> 23) & 0xff;
    let a = ((1 << 8) | ((b & 0x7f_ffff) >> 15)) * 2 + 1;
    let r = ((1u32 << 19) / a).div_ceil(2);
    f32::from_bits(((253 - exp) << 23) | ((r & 0xff) << 15))
}

const fn sdiv_table() -> [i32; 256] {
    let mut t = [0i32; 256];
    let mut v = 1;
    while v < 256 {
        let x = v as f32;
        let r0 = frecpe(x);
        let r1 = r0 * (2.0 - x * r0);
        t[v] = ((255.0 * 4096.0) * r1 + 0.5) as i32;
        v += 1;
    }
    t
}

const fn hdiv_table() -> [i32; 256] {
    let mut t = [0i32; 256];
    let mut d = 1;
    while d < 256 {
        let (q, rem) = (122_880 / d as i32, 122_880 % d as i32);
        t[d] = if 2 * rem > d as i32 || (2 * rem == d as i32 && q % 2 == 1) { q + 1 } else { q };
        d += 1;
    }
    t
}

const SDIV: [i32; 256] = sdiv_table();
const HDIV: [i32; 256] = hdiv_table();

fn sat_tail(v: i32, diff: i32) -> i32 {
    if v <= 0 {
        return 0;
    }
    let x = (diff as f64 * 1_044_480.0 * (1.0f32 / v as f32) as f64) as f32;
    (x as i32 + (1 << 11)) >> 12
}

fn hsv_px(b: u8, g: u8, r: u8, tail: bool) -> [u8; 3] {
    let (b, g, r) = (b as i32, g as i32, r as i32);
    let v = b.max(g).max(r);
    let diff = v - b.min(g).min(r);
    let vr = if v == r { -1 } else { 0 };
    let vg = if v == g { -1 } else { 0 };
    let s = if tail { sat_tail(v, diff) } else { (diff * SDIV[v as usize] + (1 << 11)) >> 12 };
    let h = (vr & (g - b)) + (!vr & ((vg & (b - r + 2 * diff)) + (!vg & (r - g + 4 * diff))));
    let h = (h * HDIV[diff as usize] + (1 << 11)) >> 12;
    let h = if h < 0 { h + 180 } else { h };
    [h.clamp(0, 255) as u8, s.clamp(0, 255) as u8, v as u8]
}

pub fn hsv(bgr: &[u8], w: usize) -> Vec<u8> {
    let w = w.max(1);
    let neon = w - w % 8;
    bgr.chunks_exact(3).enumerate().flat_map(|(i, p)| hsv_px(p[0], p[1], p[2], i % w >= neon)).collect()
}

fn hue_dist(h: u8, hue: i32) -> i64 {
    let hd = (h as i64 - hue as i64).abs();
    hd.min(180 - hd)
}

pub fn hue_mask(hsv: &[u8], (hue, dh, smin, vmin): (i32, i32, i32, i32)) -> Vec<u8> {
    hsv.chunks_exact(3)
        .map(|p| {
            (hue_dist(p[0], hue) <= dh as i64 && p[1] as i32 >= smin && p[2] as i32 >= vmin) as u8
        })
        .collect()
}

fn pen_mask(hsv: &[u8], w: usize, h: usize, pen: (i32, i32, i32, i32), rk: f64) -> Option<Vec<u8>> {
    let m = hue_mask(hsv, pen);
    if rk >= OPEN_MIN_R { open(&m, w, h, Kernel::Rect(3, 3)) } else { Some(m) }
}

fn dims(w: usize, h: usize) -> Option<(c_int, c_int)> {
    let (cw, ch) = (c_int::try_from(w).ok()?, c_int::try_from(h).ok()?);
    (cw > 0 && ch > 0 && w.checked_mul(h)?.checked_mul(3)? < c_int::MAX as usize).then_some((cw, ch))
}

pub fn resize_area(img: &Image, (x0, y0, w, h): (usize, usize, usize, usize), ow: usize, oh: usize) -> Option<Vec<u8>> {
    let ((cw, ch), (cow, coh)) = (dims(w, h)?, dims(ow, oh)?);
    let fits = x0.checked_add(w)? <= img.w && y0.checked_add(h)? <= img.h && img.bgr.len() >= img.w.checked_mul(img.h)?.checked_mul(3)?;
    if !fits {
        return None;
    }
    let mut out = vec![0u8; ow * oh * 3];
    let src = img.bgr[(y0 * img.w + x0) * 3..].as_ptr();
    let rc = unsafe { sb_angle_resize_area(src, cw, ch, img.w * 3, cow, coh, out.as_mut_ptr()) };
    (rc == 0).then_some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    Rect(usize, usize),
    Ellipse(usize),
}

pub fn open(m: &[u8], w: usize, h: usize, k: Kernel) -> Option<Vec<u8>> {
    let (cw, ch) = dims(w, h)?;
    let (shape, kw, kh) = match k {
        Kernel::Rect(kw, kh) => (0, kw, kh),
        Kernel::Ellipse(s) => (1, s, s),
    };
    let (kw, kh) = (c_int::try_from(kw).ok()?, c_int::try_from(kh).ok()?);
    if m.len() != w * h || kw <= 0 || kh <= 0 {
        return None;
    }
    let mut out = vec![0u8; w * h];
    let rc = unsafe { sb_angle_open(m.as_ptr(), cw, ch, shape, kw, kh, out.as_mut_ptr()) };
    (rc == 0).then_some(out)
}

pub fn components(m: &[u8], w: usize, h: usize) -> Option<(Vec<i32>, Vec<u32>)> {
    let (cw, ch) = dims(w, h)?;
    if m.len() != w * h {
        return None;
    }
    let cap = w.div_ceil(2) * h.div_ceil(2) + 1;
    let mut labels = vec![0 as c_int; w * h];
    let mut areas = vec![0 as c_int; cap];
    let n = unsafe { sb_angle_components(m.as_ptr(), cw, ch, labels.as_mut_ptr(), areas.as_mut_ptr(), c_int::try_from(cap).ok()?) };
    let n = usize::try_from(n).ok().filter(|&n| n >= 1)?;
    areas.truncate(n);
    Some((labels, areas.into_iter().map(|a| a.max(0) as u32).collect()))
}

fn gather(v: &[f64], idx: &[usize]) -> Vec<f64> {
    idx.iter().filter_map(|&i| v.get(i).copied()).collect()
}

fn products(a: &[f64], b: &[f64]) -> Vec<f64> {
    a.iter().zip(b).map(|(x, y)| x * y).collect()
}

pub fn moments(xs: &[f64], ys: &[f64]) -> [f64; 6] {
    [xs.len() as f64, py::sum(xs), py::sum(ys), py::sum(&products(xs, xs)), py::sum(&products(ys, ys)), py::sum(&products(xs, ys))]
}

pub fn spread(hm: &[f64; 6], bm: &[f64; 6], th: f64) -> (f64, f64) {
    let p = py::rad(-th);
    let (c, s) = (p.cos(), p.sin());
    let [n, sx_, sy_, sxx_, syy_, sxy_] = *hm;
    let sx = c * sx_ - s * sy_;
    let sy = s * sx_ + c * sy_;
    let sxx = c * c * sxx_ - 2.0 * c * s * sxy_ + s * s * syy_;
    let syy = s * s * sxx_ + 2.0 * c * s * sxy_ + c * c * syy_;
    let sxy = c * s * sxx_ + (c * c - s * s) * sxy_ - c * s * syy_;
    let nn = n + bm[0];
    let (mx, my) = ((sx + bm[1]) / nn, (sy + bm[2]) / nn);
    let (cxx, cyy, cxy) = ((sxx + bm[3]) / nn - mx * mx, (syy + bm[4]) / nn - my * my, (sxy + bm[5]) / nn - mx * my);
    let half = (cxx - cyy) / 2.0;
    let t = (half * half + cxy * cxy).sqrt();
    ((cxx + cyy) / 2.0 - t, (cxx + cyy) / 2.0 + t)
}

pub fn joint_turn(hx: &[f64], hy: &[f64], bx: &[f64], by: &[f64]) -> (f64, f64) {
    let (hm, bm) = (moments(hx, hy), moments(bx, by));
    let coarse = py::arange(-90.0, 90.0, 0.5);
    let l2: Vec<f64> = coarse.iter().map(|&t| spread(&hm, &bm, t).0).collect();
    let best = py::argmin(&l2).and_then(|i| coarse.get(i).copied()).unwrap_or(0.0);
    let fine: Vec<f64> = py::arange(-0.5, 0.5, 0.02).iter().map(|v| best + v).collect();
    let sf: Vec<(f64, f64)> = fine.iter().map(|&t| spread(&hm, &bm, t)).collect();
    let l2f: Vec<f64> = sf.iter().map(|s| s.0).collect();
    match py::argmin(&l2f).and_then(|i| Some((*fine.get(i)?, *sf.get(i)?))) {
        Some((t, (l2, l1))) => (py::fmod(t + 90.0, 180.0) - 90.0, 1.0 - l2 / l1),
        None => (f64::NAN, f64::NAN),
    }
}

fn cov2(x: &[f64], y: &[f64]) -> (f64, f64, f64) {
    let (mx, my) = (py::mean(x), py::mean(y));
    let xc: Vec<f64> = x.iter().map(|v| v - mx).collect();
    let yc: Vec<f64> = y.iter().map(|v| v - my).collect();
    let f = 1.0 / (x.len() as f64 - 1.0);
    (py::sum(&products(&xc, &xc)) * f, py::sum(&products(&xc, &yc)) * f, py::sum(&products(&yc, &yc)) * f)
}

fn eig2((a, b, c): (f64, f64, f64)) -> (f64, f64) {
    let m = (a + c) / 2.0;
    let t = (((a - c) / 2.0).powi(2) + b * b).sqrt();
    (m - t, m + t)
}

fn measure_color(m: &[u8], c: &Crop, rk: f64, p: &Params) -> Measure {
    let pick = |(lo, hi): (f64, f64)| -> Vec<usize> {
        m.iter().zip(&c.d).enumerate().filter(|(_, (mv, d))| **mv != 0 && **d >= lo && **d <= hi).map(|(i, _)| i).collect()
    };
    let (head, body) = (pick(p.head), pick(p.body));
    let base = Measure { head_px: head.len() as u32, body_px: body.len() as u32, ..Default::default() };
    let need = p.min_px * rk * rk;
    let (hn, bn) = (head.len() as f64, body.len() as f64);
    if hn < need && bn < need {
        return Measure { status: Status::None, ..base };
    }
    if hn < need || bn < need {
        return Measure { status: Status::Partial, ..base };
    }
    let (bx, by) = (gather(&c.dx, &body), gather(&c.dy, &body));
    let (e0, e1) = eig2(cov2(&bx, &by));
    if e1 < p.min_body_elong * py::max(e0, 1e-6) {
        return Measure { status: Status::Unclear, ..base };
    }
    let (turn, line) = joint_turn(&gather(&c.dx, &head), &gather(&c.dy, &head), &bx, &by);
    let status = if line < p.min_line { Status::Unclear } else { Status::Ok };
    Measure { status, line: Some(py::round(line, 3)), turn: Some(py::round(turn, 1)), ..base }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub idx: Vec<usize>,
    pub area: usize,
    pub elong: f64,
    pub axis: f64,
    pub off: f64,
}

pub fn part_stats(idx: Vec<usize>, dx: &[f64], dy: &[f64]) -> Part {
    let (xs, ys) = (gather(dx, &idx), gather(dy, &idx));
    let (mx, my) = (py::mean(&xs), py::mean(&ys));
    let x: Vec<f64> = xs.iter().map(|v| v - mx).collect();
    let y: Vec<f64> = ys.iter().map(|v| v - my).collect();
    let (cxx, cyy, cxy) = (py::mean(&products(&x, &x)), py::mean(&products(&y, &y)), py::mean(&products(&x, &y)));
    let t = (py::pow2((cxx - cyy) / 2.0) + py::pow2(cxy)).sqrt();
    let (l1, l2) = ((cxx + cyy) / 2.0 + t, py::max(1e-9, (cxx + cyy) / 2.0 - t));
    let axis = py::fmod(0.5 * py::deg((2.0 * cxy).atan2(cxx - cyy)), 180.0);
    let rad = py::fmod(py::deg(my.atan2(mx)), 180.0);
    Part { area: idx.len(), elong: (l1 / l2).sqrt(), axis, off: (py::fmod(axis - rad + 90.0, 180.0) - 90.0).abs(), idx }
}

pub fn parts_from_labels(labels: &[i32], areas: &[u32], dx: &[f64], dy: &[f64], min_px: f64) -> Vec<Part> {
    let mut sel: Vec<Vec<usize>> = vec![Vec::new(); areas.len()];
    for (i, &l) in labels.iter().enumerate() {
        if let Some(v) = usize::try_from(l).ok().filter(|&l| l > 0).and_then(|l| sel.get_mut(l)) {
            v.push(i);
        }
    }
    sel.into_iter().zip(areas).skip(1).filter(|(_, a)| !((**a as f64) < min_px)).map(|(s, _)| part_stats(s, dx, dy)).collect()
}

fn parts(mask: &[u8], c: &Crop, rk: f64, min_area: f64) -> Option<Vec<Part>> {
    let (labels, areas) = components(mask, c.w, c.h)?;
    Some(parts_from_labels(&labels, &areas, &c.dx, &c.dy, min_area * rk * rk))
}

pub fn axial(xs: &[f64], ys: &[f64]) -> (f64, f64) {
    let a: Vec<f64> = xs.iter().zip(ys).map(|(x, y)| 2.0 * y.atan2(*x)).collect();
    let c = py::mean(&a.iter().map(|v| v.cos()).collect::<Vec<_>>());
    let s = py::mean(&a.iter().map(|v| v.sin()).collect::<Vec<_>>());
    (py::fmod(py::deg(s.atan2(c)) / 2.0, 180.0), py::hypot(c, s))
}

fn axial_of(idx: &[usize], dx: &[f64], dy: &[f64]) -> (f64, f64) {
    axial(&gather(dx, idx), &gather(dy, idx))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub axis: f64,
    pub idx: Vec<usize>,
}

pub fn group_parts(parts: &[Part], dx: &[f64], dy: &[f64]) -> Vec<Group> {
    let mut order: Vec<&Part> = parts.iter().collect();
    order.sort_by_key(|q| std::cmp::Reverse(q.area));
    order.into_iter().fold(Vec::new(), |mut groups: Vec<Group>, q| {
        let ax = axial_of(&q.idx, dx, dy).0;
        match groups.iter_mut().find(|g| (py::fmod(g.axis - ax + 90.0, 180.0) - 90.0).abs() <= GROUP_DEG) {
            Some(g) => {
                let mut idx: Vec<usize> = g.idx.iter().chain(&q.idx).copied().collect();
                idx.sort_unstable();
                g.axis = axial_of(&idx, dx, dy).0;
                g.idx = idx;
            }
            None => groups.push(Group { axis: ax, idx: q.idx.clone() }),
        }
        groups
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cand {
    bad: bool,
    abs_t: f64,
    t: Option<f64>,
    br: f64,
    ba: f64,
    side: f64,
}

fn cand(g: &Group, head: Option<(f64, f64)>, dx: &[f64], dy: &[f64], p: &Params) -> Cand {
    let (bx, by) = (gather(dx, &g.idx), gather(dy, &g.idx));
    let (ba, br) = axial(&bx, &by);
    let side = py::fmod(py::deg(py::mean(&by).atan2(py::mean(&bx))), 360.0);
    let t = head.map(|(ha, _)| py::fmod(ha - ba + 90.0, 180.0) - 90.0);
    let bad = head.is_none_or(|(_, hr)| !(hr >= p.pos_rh && br >= p.pos_rb));
    Cand { bad, abs_t: t.map_or(0.0, f64::abs), t, br, ba, side }
}

fn best_cand(cands: &[Cand]) -> Option<Cand> {
    cands.iter().copied().reduce(|b, c| if c.bad < b.bad || (c.bad == b.bad && c.abs_t < b.abs_t) { c } else { b })
}

pub fn body_direction(ba: f64, side: f64) -> f64 {
    let key = |a: f64| (py::fmod(a - side + 180.0, 360.0) - 180.0).abs();
    py::fmod(if key(ba + 180.0) < key(ba) { ba + 180.0 } else { ba }, 360.0)
}

fn measure_white(c: &Crop, hsv: &[u8], rk: f64, p: &Params, rule: &WhiteRule) -> Option<Measure> {
    let (s, v): (Vec<i32>, Vec<i32>) = hsv.chunks_exact(3).map(|q| (q[1] as i32, q[2] as i32)).unzip();
    let in_ring = |(lo, hi): (f64, f64)| -> Vec<bool> { c.d.iter().map(|&d| d >= lo && d <= hi).collect() };
    let ring_median = |ring: &[bool], empty: f64| py::median(&ring.iter().zip(&v).filter(|(r, _)| **r).map(|(_, &x)| x).collect::<Vec<_>>()).unwrap_or(empty);

    let ring = in_ring(p.head_w);
    let head_of = |floor: f64, rel: f64| -> Option<Vec<usize>> {
        let head_th = py::max(floor, ring_median(&ring, HEAD_V_EMPTY) + rel);
        let head_c: Vec<u8> = (0..ring.len()).map(|i| (ring[i] && s[i] <= SMAX && v[i] as f64 >= head_th) as u8).collect();
        let mut head: Vec<usize> = parts(&head_c, c, rk, HEAD_MIN_AREA)?
            .into_iter()
            .filter(|q| !(q.elong >= RIM_ELONG && q.off > RIM_OFF))
            .flat_map(|q| q.idx)
            .collect();
        head.sort_unstable();
        Some(head)
    };
    let head = head_of(rule.head_floor, rule.head_rel)?;

    let bring = in_ring(p.body_w);
    let k = 3.max(((rk * BG_K).trunc() as i64) | 1) as usize;
    let vplane: Vec<u8> = v.iter().map(|&x| x as u8).collect();
    let bg = open(&vplane, c.w, c.h, Kernel::Ellipse(k))?;
    let need = p.min_px * rk * rk;
    let body_of = |floor: f64, rel: f64, tophat: f64| -> Option<(u32, Vec<Group>)> {
        let body_th = py::max(floor, ring_median(&bring, BODY_V_EMPTY) + rel);
        let body_c: Vec<u8> = (0..bring.len())
            .map(|i| (bring[i] && s[i] <= SMAX - 10 && v[i] as f64 >= body_th && (v[i] - bg[i] as i32) as f64 >= tophat) as u8)
            .collect();
        let body_c = open(&body_c, c.w, c.h, Kernel::Rect(2, 2))?;
        let bparts: Vec<Part> = parts(&body_c, c, rk, BODY_MIN_AREA)?
            .into_iter()
            .filter(|q| (q.elong >= BODY_ELONG && q.off <= BODY_OFF) || (q.elong < BODY_ELONG && q.area as f64 >= need))
            .collect();
        let groups = group_parts(&bparts, &c.dx, &c.dy).into_iter().filter(|g| g.idx.len() as f64 >= need).collect();
        Some((bparts.iter().map(|q| q.area as u32).sum(), groups))
    };
    let (body_px, groups) = body_of(p.pos_floor, p.rel_body, p.rel_tophat)?;

    let mut out = Measure { head_px: head.len() as u32, body_px, ..Default::default() };
    let ha = (head.len() as f64 >= need).then(|| axial_of(&head, &c.dx, &c.dy));
    if let Some((a, r)) = ha {
        out.head_axis = Some(py::round(a, 1));
        out.head_r = Some(py::round(r, 2));
    }
    let cands: Vec<Cand> = groups.iter().map(|g| cand(g, ha, &c.dx, &c.dy, p)).collect();
    match best_cand(&cands) {
        None => out.status = if ha.is_some() { Status::Partial } else { Status::None },
        Some(b) => {
            out.body_dir = Some(py::round(body_direction(b.ba, b.side), 1));
            out.body_r = Some(py::round(b.br, 2));
            out.lines = Some(groups.len() as u32);
            match b.t {
                Some(t) => {
                    out.turn = Some(py::round(t, 1));
                    out.status = if b.bad { Status::Unclear } else { Status::Ok };
                }
                None => out.status = Status::Partial,
            }
        }
    }
    if out.status != Status::Partial || !p.estimate {
        return Some(out);
    }

    let ring_n = bring.iter().filter(|b| **b).count();
    let washed = bring.iter().zip(&v).filter(|(b, x)| **b && **x >= EST_SAT_V).count();
    if ring_n > 0 && washed as f64 / ring_n as f64 > EST_SAT_FRAC {
        return Some(out);
    }
    let (side, head_dir, body_groups) = match ha {
        None => {
            if groups.len() != 1 {
                return Some(out);
            }
            let head2 = head_of(rule.est_head_floor, rule.est_head_rel)?;
            if (head2.len() as f64) < need {
                return Some(out);
            }
            let (a, r) = axial_of(&head2, &c.dx, &c.dy);
            if r < rule.est_rh {
                return Some(out);
            }
            ("head", (a, r), groups)
        }
        Some((a, r)) => {
            if r < p.pos_rh {
                return Some(out);
            }
            let (_, groups2) = body_of(rule.est_pos_floor, rule.est_rel_body, rule.est_rel_tophat)?;
            if groups2.len() != 1 {
                return Some(out);
            }
            ("body", (a, r), groups2)
        }
    };
    let b = cand(&body_groups[0], Some(head_dir), &c.dx, &c.dy, p);
    let (Some(t), false) = (b.t, b.br < p.pos_rb) else { return Some(out) };
    Some(Measure {
        status: Status::Ok,
        turn: Some(py::round(t, 1)),
        head_axis: Some(py::round(head_dir.0, 1)),
        head_r: Some(py::round(head_dir.1, 2)),
        body_dir: Some(py::round(body_direction(b.ba, b.side), 1)),
        body_r: Some(py::round(b.br, 2)),
        lines: Some(1),
        est: Some(side.to_string()),
        ..out
    })
}

pub mod py {
    pub fn sum(a: &[f64]) -> f64 {
        0.0 + pairwise(a)
    }

    fn pairwise(a: &[f64]) -> f64 {
        let n = a.len();
        if n < 8 {
            a.iter().fold(0.0, |s, x| s + x)
        } else if n <= 128 {
            let m = n - n % 8;
            let mut r = [0.0; 8];
            r.copy_from_slice(&a[..8]);
            let r = a[8..m].chunks_exact(8).fold(r, |mut r, c| {
                r.iter_mut().zip(c).for_each(|(ri, x)| *ri += x);
                r
            });
            let res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
            a[m..].iter().fold(res, |s, x| s + x)
        } else {
            let n2 = n / 2;
            let n2 = n2 - n2 % 8;
            pairwise(&a[..n2]) + pairwise(&a[n2..])
        }
    }

    pub fn mean(a: &[f64]) -> f64 {
        sum(a) / a.len() as f64
    }

    pub fn median(a: &[i32]) -> Option<f64> {
        let mut s = a.to_vec();
        s.sort_unstable();
        let n = s.len();
        match n {
            0 => None,
            _ if n % 2 == 1 => s.get(n / 2).map(|&x| x as f64),
            _ => Some((s[n / 2 - 1] as f64 + s[n / 2] as f64) / 2.0),
        }
    }

    pub fn round(v: f64, n: usize) -> f64 {
        crate::model::round_to(v, n)
    }

    pub fn fmod(a: f64, b: f64) -> f64 {
        let m = a % b;
        if m == 0.0 {
            0.0f64.copysign(b)
        } else if (b < 0.0) != (m < 0.0) {
            m + b
        } else {
            m
        }
    }

    pub fn hypot(x: f64, y: f64) -> f64 {
        let (a, b) = (x.abs(), y.abs());
        let max = [a, b].iter().fold(0.0, |m, &v| if v > m { v } else { m });
        if max.is_infinite() {
            return max;
        }
        if a.is_nan() || b.is_nan() {
            return f64::NAN;
        }
        if max == 0.0 {
            return max;
        }
        let (csum, frac) = [a, b].iter().fold((1.0f64, 0.0f64), |(csum, frac), &v| {
            let q = v / max;
            let q = q * q;
            let next = csum + q;
            (next, frac + ((csum - next) + q))
        });
        max * (csum - 1.0 + frac).sqrt()
    }

    pub fn arange(start: f64, stop: f64, step: f64) -> Vec<f64> {
        let n = ((stop - start) / step).ceil();
        if !(n >= 1.0 && n < 1e7) {
            return vec![];
        }
        let second = start + step;
        let delta = second - start;
        (0..n as usize).map(|i| if i == 1 { second } else { start + i as f64 * delta }).collect()
    }

    pub fn argmin(a: &[f64]) -> Option<usize> {
        if let Some(i) = a.iter().position(|x| x.is_nan()) {
            return Some(i);
        }
        a.iter().enumerate().fold(None, |best: Option<(usize, f64)>, (i, &x)| match best {
            Some((_, b)) if !(x < b) => best,
            _ => Some((i, x)),
        }).map(|(i, _)| i)
    }

    pub fn max(a: f64, b: f64) -> f64 {
        if b > a { b } else { a }
    }

    pub fn deg(x: f64) -> f64 {
        x * (180.0 / std::f64::consts::PI)
    }

    pub fn rad(x: f64) -> f64 {
        x * (std::f64::consts::PI / 180.0)
    }

    pub fn pow2(x: f64) -> f64 {
        x.powf(std::hint::black_box(2.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PEN_NAMES;

    unsafe extern "C" {
        fn sb_angle_cv_hsv(src: *const c_uchar, w: c_int, h: c_int, out: *mut c_uchar) -> c_int;
    }

    fn flat(w: usize, h: usize, bgr: [u8; 3]) -> Image {
        Image { w, h, bgr: bgr.repeat(w * h) }
    }

    fn synth(w: usize, h: usize, cx: f64, cy: f64, bgr: [u8; 3], paint: impl Fn(f64, f64) -> bool) -> Image {
        let px = (0..w * h).flat_map(|i| if paint((i % w) as f64 - cx, (i / w) as f64 - cy) { bgr } else { [0, 0, 0] });
        Image { w, h, bgr: px.collect() }
    }

    fn band(dx: f64, dy: f64, deg: f64, half: f64, lo: f64, hi: f64, both: bool) -> bool {
        let (c, s) = (deg.to_radians().cos(), deg.to_radians().sin());
        let along = dx * c + dy * s;
        let across = -dx * s + dy * c;
        across.abs() <= half && along.abs() >= lo && along.abs() <= hi && (both || along > 0.0)
    }

    fn pts(deg: f64, from: f64, to: f64, n: usize) -> (Vec<f64>, Vec<f64>) {
        let (c, s) = (deg.to_radians().cos(), deg.to_radians().sin());
        (0..n).map(|i| from + (to - from) * i as f64 / (n - 1) as f64).map(|t| (t * c, t * s)).unzip()
    }

    #[test]
    fn every_pen_name_is_known_with_python_values() {
        assert!(PEN_NAMES.iter().all(|n| pen(n).is_some()));
        assert_eq!(pen("흰색"), Some(Pen::White));
        assert_eq!(pen("노랑"), Some(Pen::Color { hue: 25, dh: 10, smin: 90, vmin: 45 }));
        assert_eq!(pen("초록"), Some(Pen::Color { hue: 65, dh: 14, smin: 90, vmin: 45 }));
        assert_eq!(pen("빨강"), Some(Pen::Color { hue: 178, dh: 8, smin: 90, vmin: 45 }));
        assert_eq!(pen("주황"), Some(Pen::Color { hue: 13, dh: 7, smin: 90, vmin: 45 }));
    }

    #[test]
    fn unknown_pen_name_is_none() {
        assert_eq!(pen("검정"), None);
        assert_eq!(pen(""), None);
        assert_eq!(pen("white"), None);
    }

    #[test]
    fn params_default_holds_python_constants() {
        let p = Params::default();
        assert_eq!((p.head, p.body, p.head_w, p.body_w), ((0.38, 0.80), (1.20, 2.20), (0.45, 0.80), (1.00, 2.20)));
        assert_eq!((p.min_px, p.min_line, p.min_body_elong, p.work_r), (0.03, 0.93, 10.0, 40.0));
        assert_eq!((p.pos_rh, p.pos_rb, p.pos_floor, p.rel_body, p.rel_tophat), (0.40, 0.85, 130.0, 20.0, 20.0));
    }

    #[test]
    fn window_clips_at_borders_with_exclusive_end() {
        assert_eq!(window(100, 50, 5.9, 40.2, 10.0, 2.2), Some((0, 18, 28, 50)));
        assert_eq!(window(100, 100, 50.0, 50.0, 10.0, 2.2), Some((28, 28, 73, 73)));
    }

    #[test]
    fn window_truncates_toward_zero_like_python_int() {
        assert_eq!(window(10, 10, -0.5, 5.0, 1.0, 2.2), Some((0, 2, 4, 9)));
    }

    #[test]
    fn window_none_for_bad_circles() {
        assert_eq!(window(100, 100, f64::NAN, 5.0, 3.0, 2.2), None);
        assert_eq!(window(100, 100, 5.0, 5.0, 0.0, 2.2), None);
        assert_eq!(window(100, 100, 5.0, 5.0, -3.0, 2.2), None);
        assert_eq!(window(100, 100, 5.0, 5.0, f64::INFINITY, 2.2), None);
        assert_eq!(window(100, 100, 500.0, 5.0, 1.0, 2.2), None);
        assert_eq!(window(0, 0, 0.0, 0.0, 1.0, 2.2), None);
    }

    #[test]
    fn work_size_rounds_half_to_even() {
        assert_eq!(work_size(5, 7, 80.0, 40.0), Some((2, 4)));
        assert_eq!(work_size(201, 99, 44.0, 40.0), Some((183, 90)));
    }

    #[test]
    fn work_size_only_when_bigger_than_work_r() {
        assert_eq!(work_size(100, 100, 40.0, 40.0), None);
        assert_eq!(work_size(100, 100, 400.0, 0.0), None);
        assert_eq!(work_size(0, 10, 400.0, 40.0), None);
        assert_eq!(work_size(1, 1, 1000.0, 40.0), Some((1, 1)));
    }

    #[test]
    fn geometry_without_resize_is_pixel_offsets() {
        let (d, dx, dy, k) = geometry(10, 20, 3, 3, 3, 3, 11.0, 21.0, 2.0);
        assert_eq!(k, 1.0);
        assert_eq!(dx, vec![-1.0, 0.0, 1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0]);
        assert_eq!(dy, vec![-1.0, -1.0, -1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(d[4], 0.0);
        assert_eq!(d[0], 2f64.sqrt() / 2.0);
    }

    #[test]
    fn geometry_maps_shrunk_pixel_to_centre_of_its_originals() {
        let (_, dx, dy, k) = geometry(0, 0, 4, 1, 2, 1, 0.0, 0.0, 1.0);
        assert_eq!(dx, vec![0.5, 2.5]);
        assert_eq!(dy, vec![0.0, 0.0]);
        assert_eq!(k, 0.75);
    }

    #[test]
    fn crop_shrinks_big_screws_to_work_r() {
        let img = flat(400, 400, [10, 20, 30]);
        let c = crop(&img, 200.0, 200.0, 80.0, &Params::default()).unwrap();
        assert_eq!((c.w, c.h), (176, 176));
        assert!((c.k - 176.0 / 353.0).abs() < 1e-15);
        assert_eq!(&c.bgr[..3], &[10, 20, 30]);
        assert_eq!(c.d.len(), 176 * 176);
        let small = crop(&img, 200.0, 200.0, 10.0, &Params::default()).unwrap();
        assert_eq!((small.w, small.h, small.k), (45, 45, 1.0));
    }

    #[test]
    fn crop_rejects_short_buffer() {
        let img = Image { w: 10, h: 10, bgr: vec![0; 299] };
        assert_eq!(crop(&img, 5.0, 5.0, 2.0, &Params::default()), None);
    }

    #[test]
    fn hsv_known_colours() {
        for w in [1, 8] {
            assert_eq!(hsv(&[0, 0, 255].repeat(w), w)[..3], [0, 255, 255]);
            assert_eq!(hsv(&[0, 255, 0].repeat(w), w)[..3], [60, 255, 255]);
            assert_eq!(hsv(&[255, 0, 0].repeat(w), w)[..3], [120, 255, 255]);
            assert_eq!(hsv(&[0, 255, 255].repeat(w), w)[..3], [30, 255, 255]);
            assert_eq!(hsv(&[255, 255, 255].repeat(w), w)[..3], [0, 0, 255]);
            assert_eq!(hsv(&[0, 0, 0].repeat(w), w)[..3], [0, 0, 0]);
        }
        assert!(hsv(&[1, 2], 1).is_empty());
        assert_eq!(hsv(&[0, 0, 255], 0), vec![0, 255, 255]);
    }

    fn sat_at_both(bgr: [u8; 3]) -> (u8, u8) {
        let h = hsv(&bgr.repeat(9), 9);
        (h[1], h[8 * 3 + 1])
    }

    #[test]
    fn hsv_saturation_follows_python_cv2() {
        assert_eq!(sat_at_both([15, 18, 16]), (42, 43));
        assert_eq!(sat_at_both([25, 115, 209]), (224, 224));
        assert_eq!(sat_at_both([1, 1, 2]), (127, 128));
        assert_eq!(sat_at_both([135, 208, 208]), (90, 89));
    }

    #[test]
    fn hsv_row_tail_is_last_w_mod_8_columns_of_every_row() {
        let sat = |w: usize, rows: usize| -> Vec<u8> { hsv(&[135, 208, 208].repeat(w * rows), w).chunks(3).map(|p| p[1]).collect() };
        assert_eq!(sat(9, 2), [[90; 8].as_slice(), &[89], &[90; 8], &[89]].concat());
        assert_eq!(sat(5, 1), vec![89; 5]);
        assert_eq!(sat(16, 1), vec![90; 16]);
        assert_eq!(sat(12, 1), [[90; 8].as_slice(), &[89; 4]].concat());
    }

    #[test]
    fn sat_tail_edges() {
        assert_eq!(sat_tail(0, 0), 0);
        assert_eq!(sat_tail(255, 255), 255);
        assert_eq!(sat_tail(255, 0), 0);
        assert_eq!(sat_tail(208, 73), 89);
    }

    #[test]
    fn yellow_pen_at_saturation_edge_depends_on_column() {
        let yellow = (25, 10, 90, 45);
        let m: Vec<u8> = hue_mask(&hsv(&[135, 208, 208].repeat(9), 9), yellow);
        assert_eq!(m, [[1; 8].as_slice(), &[0]].concat());
    }

    #[test]
    fn opencv_451_hsv_differs_only_in_saturation_at_15_cells() {
        let cells: Vec<(i32, i32)> = (0..256).flat_map(|v| (0..=v).map(move |d| (v, d))).collect();
        let bgr: Vec<u8> = cells.iter().flat_map(|&(v, d)| [(v - d) as u8, (v - d) as u8, v as u8]).collect();
        let mut cv = vec![0u8; bgr.len()];
        assert_eq!(unsafe { sb_angle_cv_hsv(bgr.as_ptr(), cells.len() as c_int, 1, cv.as_mut_ptr()) }, 0);
        let ours = hsv(&bgr, cells.len());
        let diff: Vec<(i32, i32, i32)> = cells
            .iter()
            .enumerate()
            .filter(|(i, _)| ours[3 * i + 1] != cv[3 * i + 1])
            .map(|(i, &(v, d))| (v, d, ours[3 * i + 1] as i32 - cv[3 * i + 1] as i32))
            .collect();
        let want = [(2, 1), (4, 2), (14, 7), (18, 3), (18, 9), (18, 15), (118, 59), (118, 90), (209, 25), (209, 75), (209, 125), (209, 134), (209, 175), (209, 184), (209, 193)];
        assert_eq!(diff, want.iter().map(|&(v, d)| (v, d, -1)).collect::<Vec<_>>());
        assert!(ours.chunks(3).zip(cv.chunks(3)).all(|(a, b)| a[0] == b[0] && a[2] == b[2]));
    }

    #[test]
    fn hue_dist_wraps_and_never_overflows() {
        assert_eq!(hue_dist(2, 178), 4);
        assert_eq!(hue_dist(170, 178), 8);
        assert_eq!(hue_dist(90, 0), 90);
        assert_eq!(hue_dist(0, i32::MIN), 180 - (1i64 << 31));
        assert_eq!(hue_dist(255, i32::MAX), 180 - (i32::MAX as i64 - 255));
    }

    #[test]
    fn hue_mask_takes_any_pen_values_without_panic() {
        let px = [30u8, 200, 200];
        assert_eq!(hue_mask(&px, (i32::MIN, i32::MIN, i32::MIN, i32::MIN)), vec![0]);
        assert_eq!(hue_mask(&px, (i32::MIN, 0, 0, 0)), vec![1]);
        assert_eq!(hue_mask(&px, (i32::MAX, i32::MAX, i32::MAX, i32::MAX)), vec![0]);
    }

    #[test]
    fn hue_mask_wraps_around_and_bounds_are_inclusive() {
        let red = (178, 8, 90, 45);
        let px = [[2, 90, 45], [170, 90, 45], [169, 90, 45], [178, 89, 45], [178, 90, 44], [180, 255, 255]];
        let hsv: Vec<u8> = px.iter().flatten().copied().collect();
        assert_eq!(hue_mask(&hsv, red), vec![1, 1, 0, 0, 0, 1]);
    }

    fn grid(rows: &[&str]) -> (Vec<u8>, usize, usize) {
        (rows.iter().flat_map(|r| r.bytes().map(|b| (b == b'#') as u8)).collect(), rows[0].len(), rows.len())
    }

    #[test]
    fn open_3x3_removes_specks_keeps_blocks() {
        let (m, w, h) = grid(&[".......", ".#.....", ".......", "...###.", "...###.", "...###.", "......."]);
        let (want, _, _) = grid(&[".......", ".......", ".......", "...###.", "...###.", "...###.", "......."]);
        assert_eq!(open(&m, w, h, Kernel::Rect(3, 3)), Some(want));
    }

    #[test]
    fn open_2x2_shifts_like_python_cv2() {
        let (m, w, h) = grid(&["######", "......", "..##..", "..##..", "......", "......"]);
        let (want, _, _) = grid(&["######", "######", "......", "...##.", "...##.", "......"]);
        assert_eq!(open(&m, w, h, Kernel::Rect(2, 2)), Some(want));
    }

    #[test]
    fn open_ellipse_keeps_wide_and_drops_thin() {
        let v: Vec<u8> = (0..15 * 15).map(|i| if i % 15 == 7 { 200 } else { 50 }).collect();
        let bg = open(&v, 15, 15, Kernel::Ellipse(5)).unwrap();
        assert!(bg.iter().all(|&x| x == 50));
    }

    #[test]
    fn components_are_8_connected_in_scan_order() {
        let (m, w, h) = grid(&["#..#", ".#..", "...#"]);
        let (labels, areas) = components(&m, w, h).unwrap();
        assert_eq!(labels, vec![1, 0, 0, 2, 0, 1, 0, 0, 0, 0, 0, 3]);
        assert_eq!(areas, vec![8, 2, 1, 1]);
    }

    #[test]
    fn components_of_empty_mask_is_background_only() {
        assert_eq!(components(&[0; 6], 3, 2), Some((vec![0; 6], vec![6])));
    }

    #[test]
    fn resize_area_averages_blocks() {
        let img = Image { w: 2, h: 2, bgr: vec![0, 100, 7, 100, 0, 8, 0, 100, 9, 100, 0, 10] };
        assert_eq!(resize_area(&img, (0, 0, 2, 2), 1, 1), Some(vec![50, 50, 9]));
    }

    #[test]
    fn resize_area_reads_window_inside_bigger_image() {
        let img = Image { w: 3, h: 2, bgr: [[255; 3], [0, 100, 7], [100, 0, 8], [255; 3], [0, 100, 9], [100, 0, 10]].concat() };
        assert_eq!(resize_area(&img, (1, 0, 2, 2), 1, 1), Some(vec![50, 50, 9]));
        assert_eq!(resize_area(&img, (2, 0, 2, 2), 1, 1), None);
    }

    #[test]
    fn opencv_wrappers_refuse_bad_sizes() {
        assert_eq!(resize_area(&Image { w: 2, h: 2, bgr: vec![0; 11] }, (0, 0, 2, 2), 1, 1), None);
        assert_eq!(resize_area(&Image { w: 2, h: 2, bgr: vec![0; 12] }, (0, 0, 2, 2), 0, 1), None);
        assert_eq!(resize_area(&Image { w: 2, h: 2, bgr: vec![0; 12] }, (0, 0, 0, 2), 1, 1), None);
        assert_eq!(open(&[0; 4], 0, 4, Kernel::Rect(3, 3)), None);
        assert_eq!(open(&[0; 4], 2, 2, Kernel::Rect(0, 3)), None);
        assert_eq!(components(&[0; 5], 2, 3), None);
    }

    #[test]
    fn py_sum_is_pairwise_like_numpy() {
        let a = [1e16, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, -1e16];
        assert_eq!(py::sum(&a), 6.0);
        assert_eq!(a.iter().sum::<f64>(), 0.0);
        assert_eq!(py::sum(&[]), 0.0);
        assert!(py::mean(&[]).is_nan());
    }

    #[test]
    fn py_median_takes_middle_or_mean_of_two() {
        assert_eq!(py::median(&[5, 1, 3]), Some(3.0));
        assert_eq!(py::median(&[4, 1, 3, 2]), Some(2.5));
        assert_eq!(py::median(&[7]), Some(7.0));
        assert_eq!(py::median(&[]), None);
    }

    #[test]
    fn py_round_is_half_even_on_the_binary_value() {
        assert_eq!(py::round(0.25, 1), 0.2);
        assert_eq!(py::round(0.75, 1), 0.8);
        assert_eq!(py::round(0.15, 1), 0.1);
        assert_eq!(py::round(2.675, 2), 2.67);
        assert_eq!(py::round(-12.25, 1), -12.2);
        assert_eq!(py::round(1.0005, 3), 1.0);
        assert_eq!(py::round(2.0005, 3), 2.001);
        assert_eq!(py::round(0.285, 2), 0.28);
        assert!(py::round(f64::NAN, 1).is_nan());
        assert_eq!(crate::model::round_to(0.15, 1), 0.1);
    }

    #[test]
    fn py_fmod_sign_follows_divisor() {
        assert_eq!(py::fmod(-90.0, 180.0), 90.0);
        assert_eq!(py::fmod(-370.5, 360.0), 349.5);
        assert_eq!(py::fmod(370.5, 360.0), 10.5);
        assert_eq!(py::fmod(-1e-17, 180.0), 180.0);
        assert!(py::fmod(-0.0, 180.0).is_sign_positive());
        assert!(py::fmod(-180.0, 180.0).is_sign_positive());
    }

    #[test]
    fn py_hypot_edges() {
        assert_eq!(py::hypot(3.0, 4.0), 5.0);
        assert_eq!(py::hypot(-0.0, 0.0), 0.0);
        assert!(py::hypot(f64::NAN, 1.0).is_nan());
        assert_eq!(py::hypot(f64::NAN, f64::INFINITY), f64::INFINITY);
        assert_eq!(py::hypot(f64::INFINITY, f64::NAN), f64::INFINITY);
    }

    #[test]
    fn py_arange_matches_numpy_fill() {
        let a = py::arange(-90.0, 90.0, 0.5);
        assert_eq!((a.len(), a[1], a[359]), (360, -89.5, 89.5));
        let f = py::arange(-0.5, 0.5, 0.02);
        assert_eq!(f.len(), 50);
        assert_eq!(f[1], -0.48);
        assert_eq!(f[2], -0.45999999999999996);
        assert!(py::arange(1.0, 0.0, 0.5).is_empty());
        assert!(py::arange(0.0, f64::NAN, 0.5).is_empty());
    }

    #[test]
    fn py_argmin_first_minimum_and_nan_first() {
        assert_eq!(py::argmin(&[3.0, 1.0, 1.0, 2.0]), Some(1));
        assert_eq!(py::argmin(&[0.0, f64::NAN, -1.0]), Some(1));
        assert_eq!(py::argmin(&[]), None);
    }

    #[test]
    fn py_max_keeps_first_unless_second_is_bigger() {
        assert_eq!(py::max(1e-9, f64::NAN), 1e-9);
        assert!(py::max(f64::NAN, 1e-6).is_nan());
        assert_eq!(py::max(140.0, 150.5), 150.5);
        assert_eq!(py::max(140.0, 140.0), 140.0);
    }

    #[test]
    fn py_pow2_squares() {
        assert_eq!(py::pow2(3.0), 9.0);
        assert_eq!(py::pow2(-0.5), 0.25);
    }

    #[test]
    fn spread_is_zero_for_collinear_points() {
        let (hx, hy) = pts(0.0, -0.8, 0.8, 9);
        let (bx, by) = pts(0.0, 1.2, 2.2, 9);
        let (l2, l1) = spread(&moments(&hx, &hy), &moments(&bx, &by), 0.0);
        assert!(l2.abs() < 1e-12 && l1 > 0.1);
    }

    #[test]
    fn joint_turn_finds_head_rotation_clockwise_positive() {
        let (bx, by) = pts(0.0, 1.2, 2.2, 30);
        for want in [20.0, -30.0, 0.0, 47.3] {
            let (hx, hy) = pts(want, -0.8, 0.8, 30);
            let (turn, line) = joint_turn(&hx, &hy, &bx, &by);
            assert!((turn - want).abs() <= 0.011, "{want}: {turn}");
            assert!(line > 0.999, "{want}: {line}");
        }
    }

    #[test]
    fn joint_turn_wraps_into_minus_90_to_90() {
        let (bx, by) = pts(0.0, 1.2, 2.2, 30);
        let (hx, hy) = pts(100.0, -0.8, 0.8, 30);
        let (turn, _) = joint_turn(&hx, &hy, &bx, &by);
        assert!((turn + 80.0).abs() <= 0.011, "{turn}");
    }

    #[test]
    fn joint_turn_on_empty_points_is_like_python() {
        let (t, l) = joint_turn(&[], &[], &[], &[]);
        assert_eq!(t, 89.5);
        assert!(l.is_nan());
    }

    #[test]
    fn eig2_orders_small_then_big() {
        assert_eq!(eig2((4.0, 0.0, 1.0)), (1.0, 4.0));
        let (a, b) = eig2(cov2(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0]));
        assert!(a.abs() < 1e-12 && (b - 2.0).abs() < 1e-12);
    }

    #[test]
    fn part_stats_radial_line_points_to_centre() {
        let dx: Vec<f64> = (5..=15).map(|v| v as f64).collect();
        let q = part_stats((0..11).collect(), &dx, &[0.0; 11]);
        assert_eq!((q.area, q.axis, q.off), (11, 0.0, 0.0));
        assert!(q.elong > 1e4);
    }

    #[test]
    fn part_stats_tangential_line_is_off_90() {
        let dy: Vec<f64> = (-5..=5).map(|v| v as f64).collect();
        let q = part_stats((0..11).collect(), &[10.0; 11], &dy);
        assert_eq!((q.axis, q.off), (90.0, 90.0));
    }

    #[test]
    fn part_stats_single_pixel_is_not_long() {
        let q = part_stats(vec![0], &[3.0], &[4.0]);
        assert_eq!((q.area, q.elong), (1, 0.0));
    }

    #[test]
    fn parts_from_labels_drops_small_keeps_equal_and_label_order() {
        let labels = [1, 0, 2, 0, 2, 2];
        let (dx, dy) = ([1.0, 2.0, 3.0, 4.0, 5.0, 6.0], [0.0; 6]);
        let got = parts_from_labels(&labels, &[2, 1, 3], &dx, &dy, 2.0);
        assert_eq!(got.iter().map(|q| q.idx.clone()).collect::<Vec<_>>(), vec![vec![2, 4, 5]]);
        let both = parts_from_labels(&labels, &[2, 1, 3], &dx, &dy, 1.0);
        assert_eq!(both.iter().map(|q| q.idx.clone()).collect::<Vec<_>>(), vec![vec![0], vec![2, 4, 5]]);
        let odd = parts_from_labels(&[0, 7], &[1, 1], &dx, &dy, 0.0);
        assert_eq!(odd.iter().map(|q| q.idx.len()).collect::<Vec<_>>(), vec![0]);
    }

    #[test]
    fn axial_merges_opposite_ends_and_stays_in_0_180() {
        let (a, r) = axial(&[1.0, -1.0], &[0.0, 0.0]);
        assert!((a.min(180.0 - a)).abs() < 1e-12 && (r - 1.0).abs() < 1e-12, "{a}");
        let (a, _) = axial(&[0.0, 0.0], &[1.0, -1.0]);
        assert!((a - 90.0).abs() < 1e-12);
        let (_, r) = axial(&[1.0, 0.0, -1.0, 0.0], &[0.0, 1.0, 0.0, -1.0]);
        assert!(r < 1e-12);
        let t = -10f64.to_radians();
        let (a, _) = axial(&[t.cos()], &[t.sin()]);
        assert!((a - 170.0).abs() < 1e-9, "{a}");
    }

    fn part_at(deg: f64, from: f64, to: f64, n: usize, dx: &mut Vec<f64>, dy: &mut Vec<f64>) -> Part {
        let (x, y) = pts(deg, from, to, n);
        let start = dx.len();
        dx.extend(x);
        dy.extend(y);
        let idx: Vec<usize> = (start..dx.len()).collect();
        Part { area: idx.len(), elong: 5.0, axis: 0.0, off: 0.0, idx }
    }

    #[test]
    fn group_parts_joins_same_direction_biggest_first() {
        let (mut dx, mut dy) = (vec![], vec![]);
        let small = part_at(180.0, 1.2, 2.0, 3, &mut dx, &mut dy);
        let cross = part_at(90.0, 1.2, 2.0, 4, &mut dx, &mut dy);
        let big = part_at(0.0, 1.2, 2.2, 6, &mut dx, &mut dy);
        let tilted = part_at(19.0, 1.2, 2.2, 2, &mut dx, &mut dy);
        let g = group_parts(&[small, cross, big, tilted], &dx, &dy);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].idx, vec![0, 1, 2, 7, 8, 9, 10, 11, 12, 13, 14]);
        assert_eq!(g[1].idx, vec![3, 4, 5, 6]);
        assert!(g[0].axis < 5.0 || g[0].axis > 175.0);
    }

    #[test]
    fn group_parts_keeps_far_directions_apart() {
        let (mut dx, mut dy) = (vec![], vec![]);
        let a = part_at(0.0, 1.2, 2.2, 5, &mut dx, &mut dy);
        let b = part_at(21.0, 1.2, 2.2, 5, &mut dx, &mut dy);
        assert_eq!(group_parts(&[a, b], &dx, &dy).len(), 2);
    }

    #[test]
    fn body_direction_picks_end_with_mark_tie_keeps_axis() {
        assert_eq!(body_direction(30.0, 200.0), 210.0);
        assert_eq!(body_direction(30.0, 40.0), 30.0);
        assert_eq!(body_direction(30.0, 120.0), 30.0);
        assert_eq!(body_direction(170.0, 355.0), 350.0);
    }

    #[test]
    fn best_cand_prefers_clear_then_smallest_angle_then_first() {
        let c = |bad, abs_t| Cand { bad, abs_t, t: Some(abs_t), br: abs_t, ba: 0.0, side: 0.0 };
        assert_eq!(best_cand(&[c(true, 1.0), c(false, 30.0), c(false, 5.0)]), Some(c(false, 5.0)));
        let tie = [c(false, 5.0), Cand { br: 0.5, ..c(false, 5.0) }];
        assert_eq!(best_cand(&tie).map(|b| b.br), Some(5.0));
        assert_eq!(best_cand(&[c(false, f64::NAN), c(false, 3.0)]).map(|b| b.br.is_nan()), Some(true));
        assert_eq!(best_cand(&[]), None);
    }

    #[test]
    fn measure_never_panics_on_odd_input() {
        let p = Params::default();
        let img = flat(50, 40, [90, 90, 90]);
        let odd = [
            (Image { w: 0, h: 0, bgr: vec![] }, 5.0, 5.0, 3.0),
            (Image { w: 10, h: 10, bgr: vec![0; 10] }, 5.0, 5.0, 3.0),
            (img.clone(), f64::NAN, 5.0, 3.0),
            (img.clone(), 5.0, 5.0, 0.0),
            (img.clone(), 5.0, 5.0, -4.0),
            (img.clone(), 5.0, 5.0, 1e12),
            (img.clone(), -500.0, 5.0, 3.0),
            (img.clone(), 0.0, 0.0, 0.3),
            (img.clone(), 49.9, 39.9, 1.0),
        ];
        for (im, x, y, r) in odd {
            for pen in [Pen::White, pen("노랑").unwrap()] {
                let m = measure(&im, x, y, r, &pen, &p);
                assert_eq!((m.status, m.head_px, m.body_px), (Status::None, 0, 0), "{x} {y} {r} {pen:?}");
            }
        }
    }

    #[test]
    fn measure_colour_reads_turned_head() {
        let (cx, cy, r) = (100.0, 100.0, 30.0);
        let img = synth(200, 200, cx, cy, [0, 255, 255], |x, y| band(x, y, 0.0, 2.0, 34.0, 68.0, false) || band(x, y, 15.0, 2.0, 9.0, 26.0, true));
        let m = measure(&img, cx, cy, r, &pen("노랑").unwrap(), &Params::default());
        assert_eq!(m.status, Status::Ok, "{m:?}");
        assert!((m.turn.unwrap() - 15.0).abs() <= 0.5, "{m:?}");
        assert!(m.line.unwrap() >= 0.93);
        assert!(m.head_axis.is_none() && m.lines.is_none());
    }

    #[test]
    fn measure_colour_partial_and_wrong_colour() {
        let (cx, cy, r) = (100.0, 100.0, 30.0);
        let body_only = synth(200, 200, cx, cy, [0, 255, 255], |x, y| band(x, y, 0.0, 2.0, 34.0, 68.0, false));
        assert_eq!(measure(&body_only, cx, cy, r, &pen("노랑").unwrap(), &Params::default()).status, Status::Partial);
        assert_eq!(measure(&body_only, cx, cy, r, &pen("파랑").unwrap(), &Params::default()).status, Status::None);
    }

    #[test]
    fn measure_white_reads_turned_head_and_body_side() {
        let (cx, cy, r) = (100.0, 100.0, 30.0);
        let img = synth(200, 200, cx, cy, [255, 255, 255], |x, y| band(x, y, 0.0, 2.0, 32.0, 64.0, false) || band(x, y, 10.0, 2.0, 14.0, 24.0, true));
        let m = measure(&img, cx, cy, r, &Pen::White, &Params::default());
        assert_eq!(m.status, Status::Ok, "{m:?}");
        assert_eq!(m.head_axis, Some(10.0));
        assert_eq!((m.body_dir, m.turn), (Some(1.2), Some(8.8)), "{m:?}");
        assert_eq!(m.lines, Some(1));
        let left = synth(200, 200, cx, cy, [255, 255, 255], |x, y| band(x, y, 180.0, 2.0, 32.0, 64.0, false));
        let m = measure(&left, cx, cy, r, &Pen::White, &Params::default());
        assert_eq!(m.status, Status::Partial);
        assert_eq!(m.body_dir, Some(178.1), "{m:?}");
        assert!(m.turn.is_none() && m.head_axis.is_none());
    }

    #[test]
    fn measure_white_ignores_grey_metal() {
        let img = flat(200, 200, [128, 128, 128]);
        let m = measure(&img, 100.0, 100.0, 30.0, &Pen::White, &Params::default());
        assert_eq!((m.status, m.head_px, m.body_px), (Status::None, 0, 0));
    }
}
