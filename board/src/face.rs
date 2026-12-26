//! 사진이 부품의 어느 면인지 특징점으로 찾는다.
//! 입력: 사진과 면마다의 등록 사진. 출력: 면, 확신 여부, 점수, 등록 사진에서 지금 사진으로 가는 변환.
//! 1) 회색으로 바꾸고 줄인다(CLAHE 는 선택).
//! 2) SIFT 특징점을 뽑아 RootSIFT 로 바꾼다.
//! 3) 등록 사진마다 FLANN 색인을 만들고 2-근접 비율 검사로 짝을 고른다. 사진이 바뀐 면만 다시 만든다.
//! 4) 호모그래피를 구하고 말이 되는 변환인지(넓이, 볼록) 본다. 안쪽 점의 수가 점수다.
//! 5) 최고점이 하한을 넘고 다음 면보다 충분히 높을 때만 확신한다.
//! 6) 등록 자리를 변환으로 옮기고, 찾은 나사에 부분 아핀으로 한 번 더 맞춘다.
//! pick_face 는 사람이 고른 면, 자동으로 찾은 면, 순서 가운데 어느 면을 쓸지 정한다.
//! face_match 가 쓸 사진 증거(특징점 방향, 기울기)도 만든다.
//! np_sum_f32 는 NumPy(BSD-3-Clause)의 더하는 차례를 옮긴 것이다 (THIRD_PARTY.md).

use crate::cv::Image;
use crate::inspect::{PyNum, Reference, match_reference, median};
use crate::model::Det;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::os::raw::{c_int, c_uchar, c_void};
use std::time::Instant;

unsafe extern "C" {
    fn sb_face_free(p: *mut c_void);
    fn sb_face_bgr2gray(bgr: *const c_uchar, w: c_int, h: c_int, out: *mut c_uchar) -> c_int;
    fn sb_face_decode_gray(buf: *const c_uchar, len: usize, out: *mut *mut c_uchar, w: *mut c_int, h: *mut c_int) -> c_int;
    fn sb_face_resize_area(src: *const c_uchar, w: c_int, h: c_int, ow: c_int, oh: c_int, out: *mut c_uchar) -> c_int;
    fn sb_face_clahe(src: *const c_uchar, w: c_int, h: c_int, clip: f64, tiles: c_int, out: *mut c_uchar) -> c_int;
    fn sb_face_sift(gray: *const c_uchar, w: c_int, h: c_int, nfeatures: c_int, pts: *mut *mut f32, desc: *mut *mut f32, dim: *mut c_int, ang: *mut *mut f32) -> c_int;
    fn sb_face_grad(gray: *const c_uchar, w: c_int, h: c_int, blur: f64, gx: *mut f32, gy: *mut f32) -> c_int;
    fn sb_face_warp_affine(bgr: *const c_uchar, w: c_int, h: c_int, m: *const f64, ow: c_int, oh: c_int, grey: c_int, out: *mut c_uchar) -> c_int;
    fn sb_face_index_new(desc: *const f32, n: c_int, dim: c_int, trees: c_int, checks: c_int, rng: *mut u64) -> *mut c_void;
    fn sb_face_index_free(ix: *mut c_void);
    fn sb_face_index_knn(ix: *mut c_void, q: *const f32, nq: c_int, dim: c_int, train: *mut c_int, dist: *mut f32, count: *mut c_int) -> c_int;
    fn sb_face_homography(src: *const f32, dst: *const f32, n: c_int, method: c_int, thresh: f64, h: *mut f64, mask: *mut c_uchar) -> c_int;
    fn sb_face_affine_partial(src: *const f32, dst: *const f32, n: c_int, thresh: f64, m: *mut f64, inl: *mut c_uchar) -> c_int;
    fn sb_face_perspective(pts: *const f32, n: c_int, h: *const f64, out: *mut f32) -> c_int;
    fn sb_face_transform(pts: *const f32, n: c_int, m: *const f64, out: *mut f32) -> c_int;
    fn sb_face_contour_area(pts: *const f32, n: c_int, area: *mut f64) -> c_int;
}

pub const USAC_DEFAULT: i32 = 32;
pub const RNG_START: u64 = 0xffff_ffff;
pub const FACES_MAX: u32 = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub side: f64,
    pub features: u32,
    pub clahe: bool,
    pub clahe_clip: f64,
    pub clahe_tiles: u32,
    pub ratio: f64,
    pub ransac: f64,
    pub homography: i32,
    pub checks: u32,
    pub trees: u32,
    pub min_matches: usize,
    pub min_inliers: u32,
    pub min_lead: f64,
    pub spread: f64,
    pub area: (f64, f64),
    pub move_r: (f64, f64),
    pub snap: f64,
    pub snap_min: usize,
    pub snap_scale: (f64, f64),
    pub snap_shift: f64,
    pub snap_thresh: (f64, f64),
    pub move_same: bool,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            side: 640.0,
            features: 800,
            clahe: false,
            clahe_clip: 2.0,
            clahe_tiles: 8,
            ratio: 0.8,
            ransac: 3.0,
            homography: USAC_DEFAULT,
            checks: 32,
            trees: 4,
            min_matches: 8,
            min_inliers: 8,
            min_lead: 2.0,
            spread: 0.03,
            area: (1.0 / 16.0, 16.0),
            move_r: (0.002, 0.2),
            snap: 2.5,
            snap_min: 3,
            snap_scale: (0.8, 1.25),
            snap_shift: 3.0,
            snap_thresh: (2.0, 0.6),
            move_same: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feats {
    pub pts: Vec<[f32; 2]>,
    pub desc: Vec<f32>,
    pub dim: usize,
}

pub type KnnRow = Vec<(usize, f32)>;

fn py_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

pub fn np_sum_f32(a: &[f32]) -> f32 {
    let n = a.len();
    if n < 8 {
        a.iter().fold(0.0f32, |s, &x| s + x)
    } else if n <= 128 {
        let mut r = [0.0f32; 8];
        r.copy_from_slice(&a[..8]);
        let body = n - n % 8;
        a[8..body].chunks_exact(8).for_each(|c| r.iter_mut().zip(c).for_each(|(acc, &x)| *acc += x));
        let res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        a[body..].iter().fold(res, |s, &x| s + x)
    } else {
        let half = n / 2;
        let half = half - half % 8;
        np_sum_f32(&a[..half]) + np_sum_f32(&a[half..])
    }
}

fn cint(v: usize) -> Option<c_int> {
    c_int::try_from(v).ok()
}

pub fn bgr_to_gray(img: &Image) -> Option<Gray> {
    if img.w == 0 || img.h == 0 || img.bgr.len() != img.w.checked_mul(img.h)?.checked_mul(3)? {
        return None;
    }
    let mut px = vec![0u8; img.w * img.h];
    let rc = unsafe { sb_face_bgr2gray(img.bgr.as_ptr(), cint(img.w)?, cint(img.h)?, px.as_mut_ptr()) };
    (rc == 0).then_some(Gray { w: img.w, h: img.h, px })
}

pub fn decode_gray(jpg: &[u8]) -> Option<Gray> {
    if jpg.is_empty() {
        return None;
    }
    let mut p: *mut c_uchar = std::ptr::null_mut();
    let (mut w, mut h) = (0, 0);
    let rc = unsafe { sb_face_decode_gray(jpg.as_ptr(), jpg.len(), &mut p, &mut w, &mut h) };
    if rc != 0 || p.is_null() {
        return None;
    }
    let n = (w.max(0) as usize) * (h.max(0) as usize);
    let px = unsafe { std::slice::from_raw_parts(p, n).to_vec() };
    unsafe { sb_face_free(p as *mut c_void) };
    Some(Gray { w: w as usize, h: h as usize, px })
}

fn gray_ok(g: &Gray) -> bool {
    g.w > 0 && g.h > 0 && g.w.checked_mul(g.h) == Some(g.px.len())
}

pub fn resize_area(g: &Gray, ow: usize, oh: usize) -> Option<Gray> {
    if !gray_ok(g) || ow == 0 || oh == 0 {
        return None;
    }
    let mut px = vec![0u8; ow.checked_mul(oh)?];
    let rc = unsafe { sb_face_resize_area(g.px.as_ptr(), cint(g.w)?, cint(g.h)?, cint(ow)?, cint(oh)?, px.as_mut_ptr()) };
    (rc == 0).then_some(Gray { w: ow, h: oh, px })
}

pub fn clahe(g: &Gray, clip: f64, tiles: u32) -> Option<Gray> {
    if !gray_ok(g) || tiles == 0 {
        return None;
    }
    let mut px = vec![0u8; g.px.len()];
    let rc = unsafe { sb_face_clahe(g.px.as_ptr(), cint(g.w)?, cint(g.h)?, clip, c_int::try_from(tiles).ok()?, px.as_mut_ptr()) };
    (rc == 0).then_some(Gray { w: g.w, h: g.h, px })
}

pub fn sift(g: &Gray, nfeatures: u32) -> Option<Feats> {
    sift_ang(g, nfeatures).map(|(f, _)| f)
}

pub fn sift_ang(g: &Gray, nfeatures: u32) -> Option<(Feats, Vec<f32>)> {
    if !gray_ok(g) {
        return None;
    }
    let (mut pts, mut desc, mut dim, mut ang): (*mut f32, *mut f32, c_int, *mut f32) = (std::ptr::null_mut(), std::ptr::null_mut(), 0, std::ptr::null_mut());
    let n = unsafe { sb_face_sift(g.px.as_ptr(), cint(g.w)?, cint(g.h)?, c_int::try_from(nfeatures).ok()?, &mut pts, &mut desc, &mut dim, &mut ang) };
    if n < 0 {
        return None;
    }
    if n == 0 || pts.is_null() || desc.is_null() || ang.is_null() {
        unsafe { sb_face_free(pts as *mut c_void) };
        unsafe { sb_face_free(desc as *mut c_void) };
        unsafe { sb_face_free(ang as *mut c_void) };
        return (n == 0).then(|| (Feats::default(), vec![]));
    }
    let (n, d) = (n as usize, dim.max(0) as usize);
    let xy = unsafe { std::slice::from_raw_parts(pts, 2 * n) };
    let out = Feats { pts: xy.chunks_exact(2).map(|c| [c[0], c[1]]).collect(), desc: unsafe { std::slice::from_raw_parts(desc, n * d) }.to_vec(), dim: d };
    let angles = unsafe { std::slice::from_raw_parts(ang, n) }.to_vec();
    unsafe { sb_face_free(pts as *mut c_void) };
    unsafe { sb_face_free(desc as *mut c_void) };
    unsafe { sb_face_free(ang as *mut c_void) };
    Some((out, angles))
}

pub fn grad(g: &Gray, blur: f64) -> Option<crate::face_match::Grad> {
    if !gray_ok(g) {
        return None;
    }
    let n = g.w * g.h;
    let (mut gx, mut gy) = (vec![0f32; n], vec![0f32; n]);
    let rc = unsafe { sb_face_grad(g.px.as_ptr(), cint(g.w)?, cint(g.h)?, blur, gx.as_mut_ptr(), gy.as_mut_ptr()) };
    (rc == 0).then_some(crate::face_match::Grad { w: g.w, h: g.h, gx, gy })
}

pub fn warp_affine(img: &Image, m: &[f64; 6], ow: usize, oh: usize, grey: u8) -> Option<Image> {
    if img.w == 0 || img.h == 0 || img.bgr.len() != img.w.checked_mul(img.h)?.checked_mul(3)? || ow == 0 || oh == 0 {
        return None;
    }
    let mut out = vec![0u8; ow.checked_mul(oh)?.checked_mul(3)?];
    let rc = unsafe { sb_face_warp_affine(img.bgr.as_ptr(), cint(img.w)?, cint(img.h)?, m.as_ptr(), cint(ow)?, cint(oh)?, c_int::from(grey), out.as_mut_ptr()) };
    (rc == 0).then_some(Image { w: ow, h: oh, bgr: out })
}

#[derive(Debug)]
pub struct FlannIndex {
    ptr: *mut c_void,
    dim: usize,
}

unsafe impl Send for FlannIndex {}

impl Drop for FlannIndex {
    fn drop(&mut self) {
        unsafe { sb_face_index_free(self.ptr) };
    }
}

impl FlannIndex {
    pub fn build(desc: &[f32], dim: usize, trees: u32, checks: u32, rng: u64) -> Option<(FlannIndex, u64)> {
        if dim == 0 || desc.is_empty() || desc.len() % dim != 0 {
            return None;
        }
        let mut state = rng;
        let ptr = unsafe {
            sb_face_index_new(desc.as_ptr(), cint(desc.len() / dim)?, cint(dim)?, c_int::try_from(trees).ok()?, c_int::try_from(checks).ok()?, &mut state)
        };
        (!ptr.is_null()).then_some((FlannIndex { ptr, dim }, state))
    }

    pub fn knn(&self, q: &[f32]) -> Option<Vec<KnnRow>> {
        if q.is_empty() || q.len() % self.dim != 0 {
            return None;
        }
        let nq = q.len() / self.dim;
        let (mut train, mut dist, mut count) = (vec![-1 as c_int; 2 * nq], vec![0f32; 2 * nq], vec![0 as c_int; nq]);
        let rc = unsafe { sb_face_index_knn(self.ptr, q.as_ptr(), cint(nq)?, cint(self.dim)?, train.as_mut_ptr(), dist.as_mut_ptr(), count.as_mut_ptr()) };
        if rc != 0 {
            return None;
        }
        Some(
            (0..nq)
                .map(|i| (0..count[i].clamp(0, 2) as usize).filter(|&k| train[2 * i + k] >= 0).map(|k| (train[2 * i + k] as usize, dist[2 * i + k])).collect())
                .collect(),
        )
    }
}

fn flat(pts: &[[f32; 2]]) -> Vec<f32> {
    pts.iter().flat_map(|p| *p).collect()
}

fn pairs(v: &[f32]) -> Vec<[f32; 2]> {
    v.chunks_exact(2).map(|c| [c[0], c[1]]).collect()
}

pub fn find_homography(src: &[[f32; 2]], dst: &[[f32; 2]], method: i32, thresh: f64) -> Option<([f64; 9], Vec<bool>)> {
    if src.len() != dst.len() {
        return None;
    }
    let (mut h, mut mask) = ([0f64; 9], vec![0u8; src.len()]);
    let rc = unsafe { sb_face_homography(flat(src).as_ptr(), flat(dst).as_ptr(), cint(src.len())?, method, thresh, h.as_mut_ptr(), mask.as_mut_ptr()) };
    (rc == 1).then(|| (h, mask.iter().map(|&m| m != 0).collect()))
}

pub fn affine_partial(src: &[[f32; 2]], dst: &[[f32; 2]], thresh: f64) -> Option<([f64; 6], Vec<bool>)> {
    if src.len() != dst.len() {
        return None;
    }
    let (mut m, mut inl) = ([0f64; 6], vec![0u8; src.len()]);
    let rc = unsafe { sb_face_affine_partial(flat(src).as_ptr(), flat(dst).as_ptr(), cint(src.len())?, thresh, m.as_mut_ptr(), inl.as_mut_ptr()) };
    (rc == 1).then(|| (m, inl.iter().map(|&v| v != 0).collect()))
}

pub fn perspective(pts: &[[f32; 2]], h: &[f64; 9]) -> Option<Vec<[f32; 2]>> {
    if pts.is_empty() {
        return Some(vec![]);
    }
    let mut out = vec![0f32; 2 * pts.len()];
    let rc = unsafe { sb_face_perspective(flat(pts).as_ptr(), cint(pts.len())?, h.as_ptr(), out.as_mut_ptr()) };
    (rc == 0).then(|| pairs(&out))
}

pub fn transform(pts: &[[f32; 2]], m: &[f64; 6]) -> Option<Vec<[f32; 2]>> {
    if pts.is_empty() {
        return Some(vec![]);
    }
    let mut out = vec![0f32; 2 * pts.len()];
    let rc = unsafe { sb_face_transform(flat(pts).as_ptr(), cint(pts.len())?, m.as_ptr(), out.as_mut_ptr()) };
    (rc == 0).then(|| pairs(&out))
}

pub fn contour_area(pts: &[[f32; 2]]) -> Option<f64> {
    let mut a = 0.0;
    let rc = unsafe { sb_face_contour_area(flat(pts).as_ptr(), cint(pts.len())?, &mut a) };
    (rc == 0).then_some(a)
}

pub fn gray_size(w: usize, h: usize, side: f64) -> Option<(usize, usize, f64)> {
    let long = w.max(h);
    if long == 0 {
        return None;
    }
    let x = side / long as f64;
    let k = if x < 1.0 { x } else { 1.0 };
    if k >= 1.0 {
        return Some((w, h, k));
    }
    let (ow, oh) = ((w as f64 * k).round_ties_even(), (h as f64 * k).round_ties_even());
    (ow >= 1.0 && oh >= 1.0).then_some((ow as usize, oh as usize, k))
}

pub fn shrink_gray(g: Gray, p: &Params) -> Option<(Gray, f64)> {
    if !gray_ok(&g) {
        return None;
    }
    let (ow, oh, k) = gray_size(g.w, g.h, p.side)?;
    let g = if k < 1.0 { resize_area(&g, ow, oh)? } else { g };
    let g = if p.clahe { clahe(&g, p.clahe_clip, p.clahe_tiles)? } else { g };
    Some((g, k))
}

pub fn face_gray(img: &Image, p: &Params) -> Option<(Gray, f64)> {
    shrink_gray(bgr_to_gray(img)?, p)
}

pub fn root_sift(desc: &[f32], dim: usize) -> Vec<f32> {
    if dim == 0 {
        return vec![];
    }
    desc.chunks_exact(dim)
        .flat_map(|row| {
            let abs: Vec<f32> = row.iter().map(|x| x.abs()).collect();
            let s = (0.0f32 + np_sum_f32(&abs)) + 1e-7f32;
            row.iter().map(move |&x| (x / s).sqrt()).collect::<Vec<_>>()
        })
        .collect()
}

pub fn ratio_matches(rows: &[KnnRow], ratio: f64) -> Vec<(usize, usize)> {
    rows.iter()
        .enumerate()
        .filter_map(|(q, row)| match row.as_slice() {
            [a, b] if (a.1 as f64) < ratio * b.1 as f64 => Some((q, a.0)),
            _ => None,
        })
        .collect()
}

pub fn sane_homography(h: Option<&[f64; 9]>, pts: &[[f32; 2]], size: (usize, usize), p: &Params) -> bool {
    let Some(h) = h else { return false };
    if pts.len() < 4 || !h.iter().all(|v| v.is_finite()) || !pts.iter().flatten().all(|v| v.is_finite()) {
        return false;
    }
    let lo = |i: usize| pts.iter().map(|q| q[i]).fold(f32::INFINITY, f32::min);
    let hi = |i: usize| pts.iter().map(|q| q[i]).fold(f32::NEG_INFINITY, f32::max);
    let (x0, y0, x1, y1) = (lo(0), lo(1), hi(0), hi(1));
    let a0 = ((x1 - x0) * (y1 - y0)) as f64;
    if a0 < p.spread * size.0 as f64 * size.1 as f64 || a0 <= 0.0 {
        return false;
    }
    let Some(c) = perspective(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], h) else { return false };
    let v: Vec<[f32; 2]> = (0..4).map(|i| [c[(i + 1) % 4][0] - c[i][0], c[(i + 1) % 4][1] - c[i][1]]).collect();
    let turns_right = (0..4).all(|i| {
        let (a, b) = (v[i], v[(i + 1) % 4]);
        a[0] * b[1] - a[1] * b[0] > 0.0
    });
    if !turns_right {
        return false;
    }
    contour_area(&c).is_some_and(|a| {
        let k = a / a0;
        p.area.0 <= k && k <= p.area.1
    })
}

pub fn move_points(points: &[[f64; 3]], h: &[f64; 9], fw: usize, fh: usize, w: usize, hh: usize, p: &Params) -> Option<Vec<[f64; 3]>> {
    if w == 0 || hh == 0 {
        return None;
    }
    let (wf, hf, fwf, fhf) = (w as f64, hh as f64, fw as f64, fh as f64);
    points
        .iter()
        .map(|&[x, y, r]| {
            let (px, py, pr) = (x * fwf, y * fhf, r * fwf);
            let q = perspective(&[[px as f32, py as f32], [(px + pr) as f32, py as f32], [px as f32, (py + pr) as f32]], h)?;
            let len = |a: [f32; 2]| ((a[0] - q[0][0]).hypot(a[1] - q[0][1])) as f64;
            let rr = (len(q[1]) + len(q[2])) / 2.0;
            let (cx, cy) = (q[0][0] as f64, q[0][1] as f64);
            let ok = cx.is_finite()
                && cy.is_finite()
                && p.move_r.0 * wf <= rr
                && rr <= p.move_r.1 * wf
                && -rr <= cx
                && cx <= wf + rr
                && -rr <= cy
                && cy <= hf + rr;
            ok.then_some([cx / wf, cy / hf, rr / wf])
        })
        .collect()
}

pub fn snap_points(points: &[[f64; 3]], dets: &[Det], w: usize, h: usize, p: &Params) -> (Vec<[f64; 3]>, bool) {
    snap_inner(points, dets, w, h, p).map_or_else(|| (points.to_vec(), false), |v| (v, true))
}

fn snap_inner(points: &[[f64; 3]], dets: &[Det], w: usize, h: usize, p: &Params) -> Option<Vec<[f64; 3]>> {
    if w == 0 || h == 0 {
        return None;
    }
    let (wf, hf) = (w as f64, h as f64);
    let pts: Vec<[f64; 3]> = points.iter().map(|&[x, y, r]| [x * wf, y * hf, r * wf]).collect();
    let pairs = match_reference(&pts, dets, |rr| p.snap * rr);
    let keys: Vec<(usize, usize)> = pairs.iter().enumerate().filter_map(|(i, j)| j.map(|j| (i, j))).collect();
    if keys.len() < p.snap_min {
        return None;
    }
    let src: Vec<[f32; 2]> = keys.iter().map(|&(i, _)| [pts[i][0] as f32, pts[i][1] as f32]).collect();
    let dst: Vec<[f32; 2]> = keys.iter().map(|&(_, j)| [dets[j].x as f32, dets[j].y as f32]).collect();
    let rad = median(&keys.iter().map(|&(i, _)| pts[i][2]).collect::<Vec<_>>());
    let (m, inl) = affine_partial(&src, &dst, py_max(p.snap_thresh.0, p.snap_thresh.1 * rad))?;
    if inl.iter().filter(|&&b| b).count() < p.snap_min {
        return None;
    }
    let k = m[0].hypot(m[3]);
    let all: Vec<[f32; 2]> = pts.iter().map(|q| [q[0] as f32, q[1] as f32]).collect();
    let moved = transform(&all, &m)?;
    let shift = moved.iter().zip(&all).map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1])).fold(f32::NEG_INFINITY, |m, d| if m.is_nan() || d.is_nan() { f32::NAN } else { m.max(d) });
    if !(p.snap_scale.0 <= k && k <= p.snap_scale.1) || shift as f64 > p.snap_shift * rad {
        return None;
    }
    Some(moved.iter().zip(&pts).map(|(q, s)| [q[0] as f64 / wf, q[1] as f64 / hf, s[2] * k / wf]).collect())
}

pub fn rank(scores: &[Option<u32>], p: &Params) -> (Option<u32>, u32, u32, bool) {
    let mut got: Vec<(u32, u32)> = scores.iter().enumerate().filter_map(|(i, v)| v.filter(|&v| v > 0).map(|v| (v, i as u32 + 1))).collect();
    got.sort_by(|a, b| b.cmp(a));
    let (top, best) = got.first().map_or((0, None), |&(v, f)| (v, Some(f)));
    let second = got.get(1).map_or(0, |g| g.0);
    let sure = best.is_some() && top >= p.min_inliers && top as f64 >= p.min_lead * second.max(1) as f64;
    (best, top, second, sure)
}

pub fn back_scale(h: &[f64; 9], k: f64) -> [f64; 9] {
    let s = 1.0 / k;
    std::array::from_fn(|i| if i < 6 { s * h[i] } else { h[i] })
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Trace {
    pub face: u32,
    pub matches: usize,
    pub inliers: Option<usize>,
    pub sane: bool,
}

pub fn score_face<F>(face_pts: &[[f32; 2]], size: (usize, usize), cam_pts: &[[f32; 2]], rows: &[KnnRow], p: &Params, homography: F) -> (Option<(u32, [f64; 9])>, Trace)
where
    F: FnOnce(&[[f32; 2]], &[[f32; 2]]) -> Option<([f64; 9], Vec<bool>)>,
{
    let m: Vec<([f32; 2], [f32; 2])> = ratio_matches(rows, p.ratio).into_iter().filter_map(|(q, t)| Some((*face_pts.get(t)?, *cam_pts.get(q)?))).collect();
    let mut tr = Trace { matches: m.len(), ..Trace::default() };
    if m.len() < p.min_matches {
        return (None, tr);
    }
    let (src, dst): (Vec<[f32; 2]>, Vec<[f32; 2]>) = m.into_iter().unzip();
    let Some((h, mask)) = homography(&src, &dst).filter(|(_, mask)| mask.len() == src.len()) else { return (None, tr) };
    let ins: Vec<[f32; 2]> = src.iter().zip(&mask).filter(|&(_, &k)| k).map(|(q, _)| *q).collect();
    tr.inliers = Some(ins.len());
    tr.sane = sane_homography(Some(&h), &ins, size, p);
    let got = (tr.sane && !ins.is_empty()).then(|| (u32::try_from(ins.len()).unwrap_or(u32::MAX), h));
    (got, tr)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub scores: Vec<Option<u32>>,
    pub best: Option<u32>,
    pub top: u32,
    pub second: u32,
    pub sure: bool,
    pub h: BTreeMap<u32, [f64; 9]>,
    pub size: BTreeMap<u32, (usize, usize)>,
    pub ms: u64,
    pub trace: Vec<Trace>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CamFeats {
    pub feats: Feats,
    pub k: f64,
}

pub fn find_with<'a, I, K, F>(faces: I, n: usize, cam: Option<&CamFeats>, p: &Params, knn: K, homography: F) -> Found
where
    I: IntoIterator<Item = (u32, &'a FaceRef)>,
    K: Fn(u32, &FaceRef) -> Option<Vec<KnnRow>>,
    F: Fn(u32, &[[f32; 2]], &[[f32; 2]]) -> Option<([f64; 9], Vec<bool>)>,
{
    let mut out = Found { scores: vec![None; n], ..Found::default() };
    let usable = cam.filter(|c| c.feats.pts.len() >= 2);
    for (f, c) in faces {
        let Some(slot) = (f as usize).checked_sub(1).and_then(|i| out.scores.get_mut(i)) else { continue };
        *slot = Some(0);
        let Some(cam) = usable else { continue };
        let Some(rows) = knn(f, c) else { continue };
        let (got, tr) = score_face(&c.pts, c.size, &cam.feats.pts, &rows, p, |s, d| homography(f, s, d));
        out.trace.push(Trace { face: f, ..tr });
        if let Some((v, h)) = got {
            *slot = Some(v);
            out.h.insert(f, back_scale(&h, cam.k));
            out.size.insert(f, c.size);
        }
    }
    let (best, top, second, sure) = rank(&out.scores, p);
    Found { best, top, second, sure, ..out }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct FaceDef {
    pub face: u32,
    #[serde(default)]
    pub photo: bool,
    #[serde(default)]
    pub photo_v: i64,
    #[serde(default)]
    pub size: Option<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceKey {
    pub photo_v: i64,
    pub size: Vec<f64>,
}

impl FaceKey {
    pub fn of(d: &FaceDef) -> FaceKey {
        FaceKey { photo_v: d.photo_v, size: d.size.clone().unwrap_or_default() }
    }
}

#[derive(Debug)]
pub struct FaceRef {
    pub key: FaceKey,
    pub pts: Vec<[f32; 2]>,
    pub index: Option<FlannIndex>,
    pub size: (usize, usize),
    pub pic: Option<std::sync::Arc<crate::face_match::FacePic>>,
}

#[derive(Debug, Default)]
pub struct FaceRefs {
    pub map: BTreeMap<(String, u32), FaceRef>,
}

impl FaceRefs {
    pub fn of<'a>(&'a self, code: &'a str) -> impl Iterator<Item = (u32, &'a FaceRef)> + 'a {
        self.map.iter().filter(move |((c, _), _)| c == code).map(|((_, f), r)| (*f, r))
    }
}

#[derive(Debug)]
pub enum Built {
    Made(FaceRef),
    Unreadable,
    Failed,
}

#[derive(Debug, Default)]
pub struct Refreshed {
    pub refs: FaceRefs,
    pub broken: Option<u32>,
}

pub fn refresh<B>(old: FaceRefs, code: &str, listing: &[Option<FaceDef>], rng: u64, mut build: B) -> Refreshed
where
    B: FnMut(u32, &FaceKey, u64) -> (Built, u64),
{
    let mut map = old.map;
    let mut keep = BTreeSet::new();
    let mut state = rng;
    for d in listing.iter().flatten().filter(|d| d.photo) {
        let key = FaceKey::of(d);
        let slot = (code.to_string(), d.face);
        if map.get(&slot).is_some_and(|c| c.key == key) {
            keep.insert(d.face);
            continue;
        }
        let (made, next) = build(d.face, &key, state);
        state = next;
        match made {
            Built::Made(c) => {
                map.insert(slot, c);
                keep.insert(d.face);
            }
            Built::Unreadable => {}
            Built::Failed => return Refreshed { refs: FaceRefs { map }, broken: Some(d.face) },
        }
    }
    map.retain(|(c, f), _| c != code || keep.contains(f));
    Refreshed { refs: FaceRefs { map }, broken: None }
}

pub fn build_face_ref(jpg: &[u8], key: &FaceKey, p: &Params, rng: u64) -> (Built, u64) {
    let Some(g) = decode_gray(jpg) else { return (Built::Unreadable, rng) };
    let Some((g, _)) = shrink_gray(g, p) else { return (Built::Failed, rng) };
    let Some(fs) = sift(&g, 0) else { return (Built::Failed, rng) };
    let desc = root_sift(&fs.desc, fs.dim);
    let pic = face_pic(jpg, p).map(std::sync::Arc::new);
    let (index, next) = if fs.pts.len() >= 2 {
        match FlannIndex::build(&desc, fs.dim, p.trees, p.checks, rng) {
            Some((ix, s)) => (Some(ix), s),
            None => return (Built::Failed, rng),
        }
    } else {
        (None, rng)
    };
    (Built::Made(FaceRef { key: key.clone(), pts: fs.pts, index, size: (g.w, g.h), pic }), next)
}

pub fn face_pic(jpg: &[u8], p: &Params) -> Option<crate::face_match::FacePic> {
    use crate::face_match::picture::{EDGE_BLUR, EDGE_DOWN};
    let full = bgr_to_gray(&crate::camera::decode_photo(jpg)?)?;
    let half = resize_area(&full, full.w / EDGE_DOWN, full.h / EDGE_DOWN)?;
    let gr = grad(&half, EDGE_BLUR)?;
    let (g, k) = shrink_gray(full, p)?;
    let (fs, ang) = sift_ang(&g, 0)?;
    if ang.len() != fs.pts.len() || !(fs.dim == 128 || fs.pts.is_empty()) {
        return None;
    }
    let s = crate::face_match::Sift { desc: root_sift(&fs.desc, fs.dim), pts: fs.pts, ang, k };
    Some(crate::face_match::FacePic::new(s, gr))
}

pub fn cam_evidence(img: &Image, p: &Params, faces: &[(u32, Option<std::sync::Arc<crate::face_match::FacePic>>)]) -> Option<crate::face_match::CamEvidence> {
    use crate::face_match::picture::{EDGE_BLUR, EDGE_DOWN};
    let gray = bgr_to_gray(img)?;
    let half = resize_area(&gray, gray.w / EDGE_DOWN, gray.h / EDGE_DOWN)?;
    let gr = grad(&half, EDGE_BLUR)?;
    let (g, k) = shrink_gray(gray, p)?;
    let (fs, ang) = sift_ang(&g, p.features)?;
    if ang.len() != fs.pts.len() || !(fs.dim == 128 || fs.pts.is_empty()) {
        return None;
    }
    let s = crate::face_match::Sift { desc: root_sift(&fs.desc, fs.dim), pts: fs.pts, ang, k };
    Some(crate::face_match::CamEvidence::build(s, &gr, faces))
}

pub fn camera_feats(img: &Image, p: &Params) -> Option<CamFeats> {
    let (g, k) = face_gray(img, p)?;
    let fs = sift(&g, p.features)?;
    Some(CamFeats { feats: Feats { desc: root_sift(&fs.desc, fs.dim), ..fs }, k })
}

#[derive(Debug, Default)]
pub struct FaceFinder {
    pub p: Params,
    pub refs: FaceRefs,
}

impl FaceFinder {
    pub fn new(p: Params) -> FaceFinder {
        FaceFinder { p, refs: FaceRefs::default() }
    }

    fn sync<L: Fn(u32) -> Option<Vec<u8>>>(&mut self, code: &str, listing: &[Option<FaceDef>], photo: L) -> Option<u32> {
        let p = self.p.clone();
        let old = std::mem::take(&mut self.refs);
        let r = refresh(old, code, listing, RNG_START, |f, key, rng| match photo(f) {
            Some(jpg) => build_face_ref(&jpg, key, &p, rng),
            None => (Built::Unreadable, rng),
        });
        self.refs = r.refs;
        r.broken
    }

    pub fn warm<L: Fn(u32) -> Option<Vec<u8>>>(&mut self, code: &str, listing: &[Option<FaceDef>], photo: L) -> Option<u32> {
        self.sync(code, listing, photo)
    }

    pub fn find<L: Fn(u32) -> Option<Vec<u8>>>(&mut self, img: &Image, code: &str, n: usize, listing: &[Option<FaceDef>], photo: L) -> Option<Found> {
        let t0 = Instant::now();
        if self.sync(code, listing, photo).is_some() {
            return None;
        }
        let any = self.refs.of(code).next().is_some();
        let cam = if any { Some(camera_feats(img, &self.p)?) } else { None };
        let found = find_with(
            self.refs.of(code),
            n,
            cam.as_ref(),
            &self.p,
            |_, r| r.index.as_ref().and_then(|ix| cam.as_ref().and_then(|c| ix.knn(&c.feats.desc))),
            |_, s, d| find_homography(s, d, self.p.homography, self.p.ransac),
        );
        Some(Found { ms: (t0.elapsed().as_secs_f64() * 1000.0).round() as u64, ..found })
    }

    pub fn find_ev<L: Fn(u32) -> Option<Vec<u8>>>(&mut self, img: &Image, code: &str, n: usize, listing: &[Option<FaceDef>], photo: L) -> FoundEv {
        let t0 = Instant::now();
        let mut out = FoundEv::default();
        if self.sync(code, listing, photo).is_some() {
            return out;
        }
        let any = self.refs.of(code).next().is_some();
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let cam = if any {
            let t = Instant::now();
            let Some(gray) = bgr_to_gray(img) else { return out };
            let Some((g, k)) = shrink_gray(gray.clone(), &self.p) else { return out };
            let Some((fs, ang)) = sift_ang(&g, self.p.features) else { return out };
            let cam = CamFeats { feats: Feats { desc: root_sift(&fs.desc, fs.dim), ..fs }, k };
            out.ms.sift = ms(t);
            Some((gray, cam, ang))
        } else {
            None
        };
        let t = Instant::now();
        let found = find_with(
            self.refs.of(code),
            n,
            cam.as_ref().map(|c| &c.1),
            &self.p,
            |_, r| r.index.as_ref().and_then(|ix| cam.as_ref().and_then(|c| ix.knn(&c.1.feats.desc))),
            |_, s, d| find_homography(s, d, self.p.homography, self.p.ransac),
        );
        out.ms.old = ms(t);
        if let Some((gray, c, ang)) = cam {
            let t = Instant::now();
            let half = resize_area(&gray, gray.w / crate::face_match::picture::EDGE_DOWN, gray.h / crate::face_match::picture::EDGE_DOWN);
            let gr = half.and_then(|h| grad(&h, crate::face_match::picture::EDGE_BLUR));
            out.ms.edge = ms(t);
            if let Some(gr) = gr.filter(|_| ang.len() == c.feats.pts.len() && (c.feats.dim == 128 || c.feats.pts.is_empty())) {
                let t = Instant::now();
                let sift = crate::face_match::Sift { pts: c.feats.pts, ang, desc: c.feats.desc, k: c.k };
                let faces: Vec<(u32, Option<std::sync::Arc<crate::face_match::FacePic>>)> = self.refs.of(code).map(|(f, r)| (f, r.pic.clone())).collect();
                out.ev = Some(crate::face_match::CamEvidence::build(sift, &gr, &faces));
                out.ms.knn = ms(t);
            }
        }
        out.found = Some(Found { ms: (t0.elapsed().as_secs_f64() * 1000.0).round() as u64, ..found });
        out
    }
}

#[derive(Clone, Debug, Default)]
pub struct FoundEv {
    pub found: Option<Found>,
    pub ev: Option<crate::face_match::CamEvidence>,
    pub ms: EvMs,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EvMs {
    pub sift: f64,
    pub old: f64,
    pub edge: f64,
    pub knn: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FaceBy {
    Auto,
    Order,
    Chosen,
    Picked,
}

impl FaceBy {
    pub fn label(self) -> &'static str {
        match self {
            FaceBy::Auto => "자동",
            FaceBy::Order => "순서",
            FaceBy::Chosen => "고른 면",
            FaceBy::Picked => "선택",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    Unsure,
    Other,
    Move,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Unsure => "사진을 면 사진과 맞추지 못해 나사 자리는 비교하지 않았습니다",
            Why::Other => "나사 자리는 비교하지 않았습니다",
            Why::Move => "면 사진에서 나사 자리를 옮기지 못해 나사 자리는 비교하지 않았습니다",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FaceRec {
    pub face_by: FaceBy,
    pub face_best: Option<u32>,
    pub face_sure: bool,
    pub face_top: Option<u32>,
    pub face_second: Option<u32>,
    pub face_scores: Option<Vec<Option<u32>>>,
    pub face_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_angle: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub face: u32,
    pub moved: Option<Vec<[f64; 3]>>,
    pub why: Option<Why>,
    pub rec: FaceRec,
}

pub fn pick_face<R>(found: Option<&Found>, chosen: bool, face: u32, reference: R, w: usize, h: usize, p: &Params) -> Pick
where
    R: Fn(u32) -> Option<Reference>,
{
    let sure = found.is_some_and(|f| f.sure);
    let best = found.and_then(|f| f.best);
    let (by, face) = match (chosen, sure, best) {
        (true, _, _) => (FaceBy::Chosen, face),
        (false, true, Some(b)) => (FaceBy::Auto, b),
        _ => (FaceBy::Order, face),
    };
    let r = reference(face);
    let same = r.as_ref().and_then(|r| r.size).is_some_and(|[sw, sh]| sw.equals(w) && sh.equals(h));
    let (moved, why) = match r.filter(|_| !same || p.move_same) {
        None => (None, None),
        Some(_) if !sure => (None, Some(Why::Unsure)),
        Some(_) if best != Some(face) => (None, Some(Why::Other)),
        Some(r) => {
            let hm = found.and_then(|f| Some((f.h.get(&face)?, f.size.get(&face)?)));
            let moved = hm.and_then(|(hh, &(fw, fh))| move_points(&r.points, hh, fw, fh, w, h, p)).filter(|m| !m.is_empty());
            let why = moved.is_none().then_some(Why::Move);
            (moved, why)
        }
    };
    let why = why.filter(|_| !same);
    let rec = FaceRec {
        face_by: by,
        face_best: best,
        face_sure: sure,
        face_top: found.map(|f| f.top),
        face_second: found.map(|f| f.second),
        face_scores: found.map(|f| f.scores.clone()),
        face_ms: found.map(|f| f.ms),
        face_angle: None,
    };
    Pick { face, moved, why, rec }
}

pub fn moved_reference(reference: Option<Reference>, moved: Option<&[[f64; 3]]>, high: &[Det], w: usize, h: usize, p: &Params) -> (Option<Reference>, Option<bool>) {
    match (reference, moved.filter(|m| !m.is_empty())) {
        (Some(_), Some(m)) => {
            let (points, snapped) = snap_points(m, high, w, h, p);
            let size = Some([PyNum::Int(w as i128), PyNum::Int(h as i128)]);
            (Some(Reference { points, size, moved: true }), Some(snapped))
        }
        (r, _) => (r, None),
    }
}

pub fn face_no(v: i64, n: u32) -> Option<u32> {
    u32::try_from(v).ok().filter(|&f| (1..=n).contains(&f))
}

pub fn product_changed(unit_product: &str, unit_n: u32, code: &str, n: i64) -> bool {
    (unit_product, unit_n) != (code, face_no(n, FACES_MAX).unwrap_or(FACES_MAX))
}

pub fn has_face_photos(listing: &[Option<FaceDef>]) -> bool {
    listing.iter().flatten().any(|d| d.photo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p() -> Params {
        Params::default()
    }

    const EYE: [f64; 9] = [1., 0., 0., 0., 1., 0., 0., 0., 1.];

    #[test]
    fn params_default_are_python_constants() {
        let p = p();
        assert_eq!((p.side, p.features, p.clahe, p.ratio, p.ransac, p.homography, p.checks), (640.0, 800, false, 0.8, 3.0, 32, 32));
        assert_eq!((p.min_inliers, p.min_lead, p.spread, p.area, p.snap), (8, 2.0, 0.03, (0.0625, 16.0), 2.5));
        assert_eq!((p.min_matches, p.trees, p.snap_min, p.snap_scale, p.snap_shift, p.snap_thresh, p.move_r), (8, 4, 3, (0.8, 1.25), 3.0, (2.0, 0.6), (0.002, 0.2)));
    }

    #[test]
    fn gray_size_shrinks_long_side_and_rounds_half_to_even() {
        assert_eq!(gray_size(1280, 800, 640.0), Some((640, 400, 0.5)));
        assert_eq!(gray_size(960, 1280, 640.0), Some((480, 640, 0.5)));
        assert_eq!(gray_size(640, 400, 640.0), Some((640, 400, 1.0)));
        assert_eq!(gray_size(100, 3, 640.0), Some((100, 3, 1.0)));
        assert_eq!(gray_size(1280, 401, 640.0), Some((640, 200, 0.5)));
        assert_eq!(gray_size(1280, 403, 640.0), Some((640, 202, 0.5)));
        assert_eq!(gray_size(1281, 1, 640.0), None);
        assert_eq!(gray_size(0, 0, 640.0), None);
    }

    #[test]
    fn np_sum_uses_numpy_pairwise_order() {
        let big = 16_777_216.0f32;
        let a = [big, 0., 1., 1., 0., 0., 0., 0.];
        assert_eq!(np_sum_f32(&a), big + 2.0);
        assert_eq!(a.iter().fold(0f32, |s, x| s + x), big);
        assert_eq!(np_sum_f32(&[1., 2., 3.]), 6.0);
        assert_eq!(np_sum_f32(&[]), 0.0);
        let long: Vec<f32> = (0..300).map(|i| i as f32).collect();
        assert_eq!(np_sum_f32(&long), 44850.0);
    }

    #[test]
    fn root_sift_divides_by_l1_then_sqrt() {
        let out = root_sift(&[1., 3., 0., 0.], 2);
        assert_eq!(out[0], (1f32 / (4f32 + 1e-7)).sqrt());
        assert_eq!(out[1], (3f32 / (4f32 + 1e-7)).sqrt());
        assert_eq!(&out[2..], &[0., 0.]);
        assert!(root_sift(&[1., 2.], 0).is_empty());
        assert_eq!(root_sift(&[4., 0., 9.], 2).len(), 2);
        let neg = root_sift(&[-1., 3.], 2);
        assert!(neg[0].is_nan());
    }

    #[test]
    fn ratio_test_compares_float32_distance_in_double() {
        let rows: Vec<KnnRow> = vec![
            vec![(5, 0.8), (6, 1.0)],
            vec![(7, 0.799_999_9), (1, 1.0)],
            vec![(2, 0.1)],
            vec![],
            vec![(3, 0.5), (4, 0.5)],
            vec![(9, 0.0), (8, 0.0)],
        ];
        assert_eq!(ratio_matches(&rows, 0.8), vec![(1, 7)]);
        assert!(ratio_matches(&[], 0.8).is_empty());
    }

    #[test]
    fn rank_breaks_ties_by_higher_face_and_needs_lead() {
        let p = p();
        assert_eq!(rank(&[Some(9), Some(9)], &p), (Some(2), 9, 9, false));
        assert_eq!(rank(&[Some(8), Some(4)], &p), (Some(1), 8, 4, true));
        assert_eq!(rank(&[Some(8), Some(5)], &p), (Some(1), 8, 5, false));
        assert_eq!(rank(&[Some(7), None, Some(0)], &p), (Some(1), 7, 0, false));
        assert_eq!(rank(&[None, Some(8), Some(0)], &p), (Some(2), 8, 0, true));
        assert_eq!(rank(&[Some(0), None], &p), (None, 0, 0, false));
        assert_eq!(rank(&[], &p), (None, 0, 0, false));
        let loose = Params { min_lead: 9.0, ..p };
        assert_eq!(rank(&[Some(8)], &loose), (Some(1), 8, 0, false));
    }

    #[test]
    fn back_scale_scales_top_two_rows() {
        let h = [1., 2., 3., 4., 5., 6., 7., 8., 9.];
        assert_eq!(back_scale(&h, 0.5), [2., 4., 6., 8., 10., 12., 7., 8., 9.]);
        assert_eq!(back_scale(&h, 1.0), h);
    }

    fn square(a: f32, b: f32) -> Vec<[f32; 2]> {
        vec![[a, a], [b, a], [b, b], [a, b], [(a + b) / 2.0, (a + b) / 2.0]]
    }

    #[test]
    fn sane_homography_accepts_plain_and_rejects_bad_shapes() {
        let p = p();
        let pts = square(0., 200.);
        assert!(sane_homography(Some(&EYE), &pts, (480, 640), &p));
        assert!(!sane_homography(None, &pts, (480, 640), &p));
        assert!(!sane_homography(Some(&EYE), &pts[..3], (480, 640), &p));
        assert!(!sane_homography(Some(&[-1., 0., 400., 0., 1., 0., 0., 0., 1.]), &pts, (480, 640), &p));
        assert!(!sane_homography(Some(&[f64::NAN, 0., 0., 0., 1., 0., 0., 0., 1.]), &pts, (480, 640), &p));
        assert!(!sane_homography(Some(&[0.2, 0., 0., 0., 0.2, 0., 0., 0., 1.]), &pts, (480, 640), &p));
        assert!(sane_homography(Some(&[0.25, 0., 0., 0., 0.25, 0., 0., 0., 1.]), &pts, (480, 640), &p));
        assert!(sane_homography(Some(&[4., 0., 0., 0., 4., 0., 0., 0., 1.]), &pts, (480, 640), &p));
        assert!(!sane_homography(Some(&[4.01, 0., 0., 0., 4., 0., 0., 0., 1.]), &pts, (480, 640), &p));
        let nan_pt = [[f32::NAN, 0.], [1., 1.], [300., 300.], [0., 300.]];
        assert!(!sane_homography(Some(&EYE), &nan_pt, (480, 640), &p));
    }

    #[test]
    fn sane_homography_spread_boundary_is_inclusive() {
        let p = p();
        assert!(sane_homography(Some(&EYE), &square(0., 96.), (480, 640), &p));
        assert!(!sane_homography(Some(&EYE), &square(0., 95.), (480, 640), &p));
        assert!(!sane_homography(Some(&EYE), &[[5., 5.]; 6], (480, 640), &p));
        assert!(sane_homography(Some(&EYE), &square(0., 96.), (0, 0), &p));
        assert!(!sane_homography(Some(&EYE), &[[5., 5.]; 6], (0, 0), &p));
    }

    #[test]
    fn move_points_maps_centre_and_radius() {
        let p = p();
        let h = [2., 0., 10., 0., 2., 20., 0., 0., 1.];
        let got = move_points(&[[0.5, 0.25, 0.01]], &h, 400, 200, 1000, 500, &p).unwrap();
        assert_eq!(got, vec![[0.41, 0.24, 0.008]]);
        assert_eq!(move_points(&[], &h, 400, 200, 1000, 500, &p), Some(vec![]));
        assert_eq!(move_points(&[[0.5, 0.5, 0.01]], &h, 400, 200, 0, 500, &p), None);
    }

    #[test]
    fn move_points_rejects_points_far_outside_or_wrong_radius() {
        let p = p();
        assert!(move_points(&[[-0.01, 0.5, 0.01]], &EYE, 1000, 1000, 1000, 1000, &p).is_some());
        assert!(move_points(&[[-0.011, 0.5, 0.01]], &EYE, 1000, 1000, 1000, 1000, &p).is_none());
        assert!(move_points(&[[0.5, 0.5, 0.002]], &EYE, 1000, 1000, 1000, 1000, &p).is_some());
        assert!(move_points(&[[0.5, 0.5, 0.0019]], &EYE, 1000, 1000, 1000, 1000, &p).is_none());
        assert!(move_points(&[[0.5, 0.5, 0.21]], &EYE, 1000, 1000, 1000, 1000, &p).is_none());
        assert!(move_points(&[[0.5, 0.5, 0.01], [3.0, 0.5, 0.01]], &EYE, 1000, 1000, 1000, 1000, &p).is_none());
    }

    fn det(x: f64, y: f64, r: f64) -> Det {
        Det { x, y, r, conf: 0.9 }
    }

    #[test]
    fn snap_points_shifts_every_point_together() {
        let p = p();
        let pts = [[0.2, 0.2, 0.01], [0.8, 0.2, 0.01], [0.5, 0.8, 0.01], [0.5, 0.5, 0.01]];
        let dets: Vec<Det> = pts[..3].iter().map(|q| det(q[0] * 1000. + 6., q[1] * 1000. - 4., 10.)).collect();
        let (got, ok) = snap_points(&pts, &dets, 1000, 1000, &p);
        assert!(ok);
        for (g, q) in got.iter().zip(&pts) {
            assert!((g[0] * 1000. - (q[0] * 1000. + 6.)).abs() < 1e-3 && (g[1] * 1000. - (q[1] * 1000. - 4.)).abs() < 1e-3, "{g:?}");
            assert!((g[2] - q[2]).abs() < 1e-6);
        }
    }

    #[test]
    fn snap_points_keeps_points_when_not_enough_pairs_or_too_big() {
        let p = p();
        let pts = [[0.2, 0.2, 0.01], [0.8, 0.2, 0.01], [0.5, 0.8, 0.01]];
        let two: Vec<Det> = pts[..2].iter().map(|q| det(q[0] * 1000., q[1] * 1000., 10.)).collect();
        assert_eq!(snap_points(&pts, &two, 1000, 1000, &p), (pts.to_vec(), false));
        let far: Vec<Det> = pts.iter().map(|q| det(q[0] * 1000. + 26., q[1] * 1000., 10.)).collect();
        assert_eq!(snap_points(&pts, &far, 1000, 1000, &p).1, false);
        let big: Vec<Det> = pts.iter().map(|q| det(500. + (q[0] * 1000. - 500.) * 1.03, 500. + (q[1] * 1000. - 500.) * 1.03, 10.)).collect();
        let tight = Params { snap_scale: (0.99, 1.01), ..p.clone() };
        assert_eq!(snap_points(&pts, &big, 1000, 1000, &tight).1, false);
        assert_eq!(snap_points(&pts, &big, 1000, 1000, &p).1, true);
        assert_eq!(snap_points(&pts, &big, 0, 1000, &p), (pts.to_vec(), false));
        assert_eq!(snap_points(&[], &big, 1000, 1000, &p), (vec![], false));
    }

    fn face_ref(pts: Vec<[f32; 2]>, size: (usize, usize)) -> FaceRef {
        FaceRef { key: FaceKey { photo_v: 1, size: vec![] }, pts, index: None, size, pic: None }
    }

    fn rows(n: usize, good: usize) -> Vec<KnnRow> {
        (0..n).map(|i| vec![(i, if i < good { 0.1 } else { 0.9 }), ((i + 1) % n, 1.0)]).collect()
    }

    fn grid(n: usize) -> Vec<[f32; 2]> {
        (0..n).map(|i| [(i % 5) as f32 * 80.0, (i / 5) as f32 * 80.0]).collect()
    }

    #[test]
    fn score_face_needs_matches_then_sane_homography() {
        let p = p();
        let pts = grid(20);
        let all = |s: &[[f32; 2]], _: &[[f32; 2]]| Some((EYE, vec![true; s.len()]));
        let (got, tr) = score_face(&pts, (480, 640), &pts, &rows(20, 12), &p, all);
        assert_eq!(got, Some((12, EYE)));
        assert_eq!(tr, Trace { face: 0, matches: 12, inliers: Some(12), sane: true });
        let never = |_: &[[f32; 2]], _: &[[f32; 2]]| -> Option<([f64; 9], Vec<bool>)> { panic!("부르면 안 된다") };
        assert_eq!(score_face(&pts, (480, 640), &pts, &rows(20, 7), &p, never).0, None);
        assert_eq!(score_face(&pts, (480, 640), &pts, &rows(20, 12), &p, |_, _| None).0, None);
        assert_eq!(score_face(&pts, (480, 640), &pts, &rows(20, 12), &p, |_, _| Some((EYE, vec![true; 3]))).0, None);
        let mirror = [-1., 0., 400., 0., 1., 0., 0., 0., 1.];
        let (got, tr) = score_face(&pts, (480, 640), &pts, &rows(20, 12), &p, |s, _| Some((mirror, vec![true; s.len()])));
        assert_eq!((got, tr.sane, tr.inliers), (None, false, Some(12)));
    }

    #[test]
    fn score_face_passes_face_points_as_src_and_camera_points_as_dst() {
        let p = p();
        let face: Vec<[f32; 2]> = grid(10);
        let cam: Vec<[f32; 2]> = (0..10).map(|i| [1000.0 + i as f32, 2000.0]).collect();
        let r: Vec<KnnRow> = (0..10).map(|q| vec![(9 - q, 0.1), (0, 1.0)]).collect();
        let seen = std::cell::RefCell::new((vec![], vec![]));
        score_face(&face, (480, 640), &cam, &r, &p, |s, d| {
            *seen.borrow_mut() = (s.to_vec(), d.to_vec());
            None
        });
        let (s, d) = seen.into_inner();
        assert_eq!(s[0], face[9]);
        assert_eq!(d[0], cam[0]);
        assert_eq!(s.len(), 10);
        let bad: Vec<KnnRow> = (0..10).map(|q| vec![(if q == 0 { 99 } else { q }, 0.1), (0, 1.0)]).collect();
        let (_, tr) = score_face(&face, (480, 640), &cam, &bad, &p, |_, _| None);
        assert_eq!(tr.matches, 9);
    }

    fn cam(n: usize, k: f64) -> CamFeats {
        CamFeats { feats: Feats { pts: grid(n), desc: vec![0.0; n * 4], dim: 4 }, k }
    }

    #[test]
    fn find_with_scores_faces_and_scales_homography_back() {
        let p = p();
        let refs: Vec<(u32, FaceRef)> = vec![(1, face_ref(grid(20), (480, 640))), (2, face_ref(grid(20), (480, 640))), (4, face_ref(grid(20), (640, 480)))];
        let good = |f: u32| match f {
            1 => 20,
            2 => 9,
            _ => 3,
        };
        let c = cam(20, 0.5);
        let found = find_with(refs.iter().map(|(f, r)| (*f, r)), 6, Some(&c), &p, |f, _| Some(rows(20, good(f))), |_, s, _| Some((EYE, vec![true; s.len()])));
        assert_eq!(found.scores, vec![Some(20), Some(9), None, Some(0), None, None]);
        assert_eq!((found.best, found.top, found.second, found.sure), (Some(1), 20, 9, true));
        assert_eq!(found.h[&1], [2., 0., 0., 0., 2., 0., 0., 0., 1.]);
        assert_eq!(found.size[&2], (480, 640));
        assert!(!found.h.contains_key(&4));
        assert_eq!(found.trace.iter().map(|t| (t.face, t.matches)).collect::<Vec<_>>(), vec![(1, 20), (2, 9), (4, 3)]);
    }

    #[test]
    fn find_with_skips_faces_beyond_n_and_needs_two_camera_points() {
        let p = p();
        let refs: Vec<(u32, FaceRef)> = vec![(1, face_ref(grid(20), (480, 640))), (5, face_ref(grid(20), (480, 640))), (0, face_ref(grid(20), (480, 640)))];
        let it = || refs.iter().map(|(f, r)| (*f, r));
        let all = |_: u32, s: &[[f32; 2]], _: &[[f32; 2]]| Some((EYE, vec![true; s.len()]));
        let found = find_with(it(), 3, Some(&cam(20, 1.0)), &p, |_, _| Some(rows(20, 20)), all);
        assert_eq!(found.scores, vec![Some(20), None, None]);
        let one = find_with(it(), 3, Some(&cam(1, 1.0)), &p, |_, _| Some(rows(20, 20)), all);
        assert_eq!((one.scores[0], one.best), (Some(0), None));
        let none = find_with(it(), 3, None, &p, |_, _| Some(rows(20, 20)), all);
        assert_eq!(none.scores, vec![Some(0), None, None]);
        let no_index = find_with(it(), 3, Some(&cam(20, 1.0)), &p, |_, _| None, all);
        assert_eq!(no_index.scores[0], Some(0));
        let empty = find_with(std::iter::empty(), 2, None, &p, |_, _| None, all);
        assert_eq!((empty.scores, empty.best), (vec![None, None], None));
    }

    fn def(face: u32, photo: bool, v: i64) -> Option<FaceDef> {
        Some(FaceDef { face, photo, photo_v: v, size: Some(vec![4284.0, 5712.0]) })
    }

    fn fake_build<'a>(log: &'a std::cell::RefCell<Vec<(u32, u64)>>, unreadable: &'a [u32], failed: &'a [u32]) -> impl FnMut(u32, &FaceKey, u64) -> (Built, u64) + 'a {
        move |f, key, rng| {
            log.borrow_mut().push((f, rng));
            if unreadable.contains(&f) {
                return (Built::Unreadable, rng);
            }
            if failed.contains(&f) {
                return (Built::Failed, rng);
            }
            (Built::Made(FaceRef { key: key.clone(), pts: vec![[f as f32, 0.]], index: None, size: (1, 1), pic: None }), rng + 1)
        }
    }

    #[test]
    fn refresh_builds_only_new_or_changed_faces_in_order() {
        let log = std::cell::RefCell::new(vec![]);
        let listing = vec![def(1, true, 10), None, def(3, true, 30), def(4, false, 0)];
        let refs = refresh(FaceRefs::default(), "A", &listing, 100, fake_build(&log, &[], &[])).refs;
        assert_eq!(*log.borrow(), vec![(1, 100), (3, 101)]);
        assert_eq!(refs.of("A").map(|(f, _)| f).collect::<Vec<_>>(), vec![1, 3]);
        log.borrow_mut().clear();
        let listing2 = vec![def(1, true, 10), None, def(3, true, 31)];
        let refs = refresh(refs, "A", &listing2, 100, fake_build(&log, &[], &[])).refs;
        assert_eq!(*log.borrow(), vec![(3, 100)]);
        log.borrow_mut().clear();
        let mut listing3 = listing2.clone();
        listing3[0] = Some(FaceDef { size: None, ..listing2[0].clone().unwrap() });
        let refs = refresh(refs, "A", &listing3, 7, fake_build(&log, &[], &[])).refs;
        assert_eq!(*log.borrow(), vec![(1, 7)]);
        assert_eq!(refs.of("A").map(|(f, r)| (f, r.key.size.len())).collect::<Vec<_>>(), vec![(1, 0), (3, 2)]);
    }

    #[test]
    fn refresh_drops_removed_or_unreadable_faces_but_keeps_other_products() {
        let log = std::cell::RefCell::new(vec![]);
        let refs = refresh(FaceRefs::default(), "B", &[def(2, true, 1)], 0, fake_build(&log, &[], &[])).refs;
        let refs = refresh(refs, "A", &[def(1, true, 1), def(2, true, 1)], 0, fake_build(&log, &[], &[])).refs;
        assert_eq!(refs.map.len(), 3);
        let refs = refresh(refs, "A", &[None, def(2, true, 2)], 0, fake_build(&log, &[2], &[])).refs;
        assert_eq!(refs.of("A").count(), 0);
        assert_eq!(refs.of("B").map(|(f, _)| f).collect::<Vec<_>>(), vec![2]);
        let log2 = std::cell::RefCell::new(vec![]);
        refresh(FaceRefs::default(), "C", &[def(1, true, 1), def(2, true, 1)], 5, fake_build(&log2, &[1], &[]));
        assert_eq!(*log2.borrow(), vec![(1, 5), (2, 5)]);
    }

    #[test]
    fn refresh_stops_at_failed_face_like_python_exception() {
        let log = std::cell::RefCell::new(vec![]);
        let refs = refresh(FaceRefs::default(), "A", &[def(1, true, 1), def(2, true, 1), def(3, true, 1), def(4, true, 1)], 0, fake_build(&log, &[], &[])).refs;
        log.borrow_mut().clear();
        let r = refresh(refs, "A", &[def(1, true, 2), def(2, true, 2), None, def(4, true, 1)], 0, fake_build(&log, &[], &[2]));
        assert_eq!(r.broken, Some(2));
        assert_eq!(*log.borrow(), vec![(1, 0), (2, 1)]);
        let keys: Vec<(u32, i64)> = r.refs.of("A").map(|(f, c)| (f, c.key.photo_v)).collect();
        assert_eq!(keys, vec![(1, 2), (2, 1), (3, 1), (4, 1)]);
        let ok = refresh(r.refs, "A", &[def(1, true, 2), def(2, true, 3), None, def(4, true, 1)], 0, fake_build(&log, &[2], &[]));
        assert_eq!(ok.broken, None);
        assert_eq!(ok.refs.of("A").map(|(f, _)| f).collect::<Vec<_>>(), vec![1, 4]);
    }

    fn checker_jpeg(w: u32, h: u32) -> Vec<u8> {
        let px: Vec<u8> = (0..w * h).map(|i| if ((i % w) / 12 + (i / w) / 12) % 2 == 0 { 30 } else { 220 }).collect();
        let mut out = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode(&px, w, h, image::ExtendedColorType::L8).unwrap();
        out
    }

    fn checker_bgr(w: usize, h: usize) -> Image {
        Image { w, h, bgr: (0..w * h).flat_map(|i| [if ((i % w) / 12 + (i / w) / 12) % 2 == 0 { 30u8 } else { 220 }; 3]).collect() }
    }

    #[test]
    fn build_face_ref_tells_unreadable_from_failed() {
        let key = FaceKey { photo_v: 1, size: vec![] };
        assert!(matches!(build_face_ref(b"not a photo", &key, &p(), 9), (Built::Unreadable, 9)));
        assert!(matches!(build_face_ref(&checker_jpeg(1281, 1), &key, &p(), 9), (Built::Failed, 9)));
        let (made, next) = build_face_ref(&checker_jpeg(96, 96), &key, &p(), RNG_START);
        let Built::Made(c) = made else { panic!("특징을 만들지 못했다") };
        assert_eq!(c.size, (96, 96));
        assert!(c.pts.len() >= 2 && c.index.is_some());
        assert_ne!(next, RNG_START);
    }

    #[test]
    fn finder_find_is_none_where_python_find_raises() {
        let listing = vec![def(1, true, 1)];
        let good = |_: u32| Some(checker_jpeg(96, 96));
        let mut ff = FaceFinder::new(p());
        assert_eq!(ff.warm("A", &listing, good), None);
        assert_eq!(ff.find(&Image { w: 1281, h: 1, bgr: vec![100; 1281 * 3] }, "A", 6, &listing, good), None);
        let ok = ff.find(&checker_bgr(96, 96), "A", 6, &listing, good).expect("보통 사진");
        assert_eq!(ok.scores.len(), 6);
        assert_eq!((ok.scores[0].is_some(), ok.scores[1]), (true, None));
        let none = ff.find(&Image { w: 1281, h: 1, bgr: vec![100; 1281 * 3] }, "A", 6, &[def(1, false, 0)], good).expect("면 사진 없음");
        assert_eq!((none.scores, none.best, none.sure), (vec![None; 6], None, false));
        let bad = |_: u32| Some(checker_jpeg(1281, 1));
        let mut ff2 = FaceFinder::new(p());
        assert_eq!(ff2.warm("A", &listing, bad), Some(1));
        assert_eq!(ff2.find(&checker_bgr(96, 96), "A", 6, &listing, bad), None);
        let junk = |_: u32| Some(b"junk".to_vec());
        let skip = FaceFinder::new(p()).find(&checker_bgr(96, 96), "A", 6, &listing, junk).expect("못 읽는 면 사진");
        assert_eq!(skip.scores, vec![None; 6]);
    }

    fn reference(points: Vec<[f64; 3]>, size: Option<[usize; 2]>) -> Reference {
        Reference { points, size: size.map(|[w, h]| [PyNum::Int(w as i128), PyNum::Int(h as i128)]), moved: false }
    }

    fn found(scores: Vec<Option<u32>>, h: &[(u32, [f64; 9])]) -> Found {
        let p = p();
        let (best, top, second, sure) = rank(&scores, &p);
        Found { scores, best, top, second, sure, h: h.iter().copied().collect(), size: h.iter().map(|&(f, _)| (f, (480, 640))).collect(), ms: 12, trace: vec![] }
    }

    #[test]
    fn pick_face_auto_moves_points_of_best_face() {
        let p = p();
        let f = found(vec![Some(0), Some(0), Some(0), Some(20), Some(3), None], &[(4, EYE)]);
        let refs = |_: u32| Some(reference(vec![[0.5, 0.5, 0.02]], Some([4284, 5712])));
        let got = pick_face(Some(&f), false, 2, refs, 1280, 800, &p);
        assert_eq!((got.face, got.why, got.rec.face_by), (4, None, FaceBy::Auto));
        let rr = ((240.0f64 + 9.6) as f32 - 240.0f32) as f64;
        assert_eq!(got.moved, Some(vec![[240.0 / 1280.0, 320.0 / 800.0, rr / 1280.0]]));
        assert_ne!(rr, 9.6);
        assert_eq!((got.rec.face_best, got.rec.face_top, got.rec.face_second, got.rec.face_ms), (Some(4), Some(20), Some(3), Some(12)));
    }

    #[test]
    fn pick_face_reasons_for_not_moving() {
        let p = p();
        let refs = |_: u32| Some(reference(vec![[0.5, 0.5, 0.02]], Some([4284, 5712])));
        let sure = found(vec![Some(0), Some(0), Some(0), Some(20)], &[(4, EYE)]);
        let unsure = found(vec![Some(7), Some(0), Some(0), Some(6)], &[(1, EYE)]);
        let got = pick_face(Some(&unsure), false, 2, refs, 1280, 800, &p);
        assert_eq!((got.face, got.why, got.rec.face_by, got.moved), (2, Some(Why::Unsure), FaceBy::Order, None));
        let got = pick_face(Some(&sure), true, 2, refs, 1280, 800, &p);
        assert_eq!((got.face, got.why, got.rec.face_by), (2, Some(Why::Other), FaceBy::Chosen));
        let got = pick_face(Some(&sure), true, 4, refs, 1280, 800, &p);
        assert_eq!((got.why, got.moved.is_some()), (None, true));
        let no_h = Found { h: BTreeMap::new(), ..sure.clone() };
        assert_eq!(pick_face(Some(&no_h), false, 1, refs, 1280, 800, &p).why, Some(Why::Move));
        let far = Found { h: [(4, [1., 0., -5000., 0., 1., 0., 0., 0., 1.])].into_iter().collect(), ..sure.clone() };
        assert_eq!(pick_face(Some(&far), false, 1, refs, 1280, 800, &p).why, Some(Why::Move));
        let empty = |_: u32| Some(reference(vec![], None));
        let got = pick_face(Some(&sure), false, 1, empty, 1280, 800, &p);
        assert_eq!((got.moved, got.why), (None, Some(Why::Move)));
    }

    #[test]
    fn pick_face_same_size_moves_when_sure_and_keeps_definition_otherwise() {
        let p = p();
        assert!(p.move_same, "크기가 같아도 옮긴다");
        let turn = [-1., 0., 480., 0., -1., 640., 0., 0., 1.];
        let sure = found(vec![Some(0), Some(0), Some(0), Some(20)], &[(4, turn)]);
        let same = |_: u32| Some(reference(vec![[0.25, 0.25, 0.02]], Some([480, 640])));
        let got = pick_face(Some(&sure), false, 1, same, 480, 640, &p);
        assert_eq!((got.face, got.why), (4, None));
        let m = got.moved.expect("옮긴 자리");
        assert!((m[0][0] - 0.75).abs() < 1e-6 && (m[0][1] - 0.75).abs() < 1e-6 && (m[0][2] - 0.02).abs() < 1e-6, "{m:?}");
        let unsure = found(vec![Some(7), Some(0), Some(0), Some(6)], &[(1, turn)]);
        let got = pick_face(Some(&unsure), false, 2, same, 480, 640, &p);
        assert_eq!((got.face, got.moved, got.why), (2, None, None));
        let got = pick_face(Some(&sure), true, 2, same, 480, 640, &p);
        assert_eq!((got.face, got.moved, got.why), (2, None, None));
        let far = Found { h: [(4, [1., 0., -5000., 0., 1., 0., 0., 0., 1.])].into_iter().collect(), ..sure.clone() };
        let got = pick_face(Some(&far), false, 1, same, 480, 640, &p);
        assert_eq!((got.moved, got.why), (None, None));
    }

    #[test]
    fn pick_face_no_reference_or_same_size_does_nothing() {
        let p = p();
        let sure = found(vec![Some(0), Some(0), Some(0), Some(20)], &[(4, EYE)]);
        let got = pick_face(Some(&sure), false, 1, |_| None, 1280, 800, &p);
        assert_eq!((got.face, got.moved, got.why), (4, None, None));
        let py = Params { move_same: false, ..p.clone() };
        let same = |_: u32| Some(reference(vec![[0.5, 0.5, 0.02]], Some([1280, 800])));
        let got = pick_face(Some(&sure), false, 1, same, 1280, 800, &py);
        assert_eq!((got.moved, got.why), (None, None));
        let float = |_: u32| Some(Reference { points: vec![[0.5, 0.5, 0.02]], size: Some([PyNum::Float(1280.0), PyNum::Float(800.0)]), moved: false });
        assert_eq!(pick_face(Some(&sure), false, 1, float, 1280, 800, &py).why, None);
        let got = pick_face(None, false, 3, |_| Some(reference(vec![[0.5, 0.5, 0.02]], None)), 1280, 800, &p);
        assert_eq!((got.face, got.why, got.rec.face_by, got.rec.face_top, got.rec.face_scores), (3, Some(Why::Unsure), FaceBy::Order, None, None));
    }

    #[test]
    fn face_rec_json_uses_python_keys() {
        let rec = pick_face(None, true, 2, |_| None, 10, 10, &p()).rec;
        let v = serde_json::to_value(&rec).unwrap();
        assert_eq!(v["face_by"], "chosen");
        assert!(v["face_best"].is_null() && v["face_ms"].is_null());
        assert_eq!(v.as_object().unwrap().len(), 7);
        assert_eq!(serde_json::to_value(Why::Move).unwrap(), "move");
        assert_eq!((FaceBy::Auto.label(), FaceBy::Order.label(), FaceBy::Chosen.label()), ("자동", "순서", "고른 면"));
        assert!(Why::Unsure.text().starts_with("사진을 면 사진과"));
    }

    #[test]
    fn moved_reference_snaps_and_marks_moved() {
        let p = p();
        let r = reference(vec![[0.1, 0.1, 0.01]], Some([4284, 5712]));
        let moved = [[0.2, 0.2, 0.01], [0.8, 0.2, 0.01], [0.5, 0.8, 0.01]];
        let dets: Vec<Det> = moved.iter().map(|q| det(q[0] * 1000. + 3., q[1] * 1000., 10.)).collect();
        let (got, snapped) = moved_reference(Some(r.clone()), Some(&moved), &dets, 1000, 1000, &p);
        let got = got.unwrap();
        assert_eq!((snapped, got.moved, got.size), (Some(true), true, Some([PyNum::Int(1000), PyNum::Int(1000)])));
        assert!((got.points[0][0] - 0.203).abs() < 1e-6);
        assert_eq!(moved_reference(Some(r.clone()), None, &dets, 1000, 1000, &p), (Some(r.clone()), None));
        assert_eq!(moved_reference(Some(r.clone()), Some(&[]), &dets, 1000, 1000, &p), (Some(r), None));
        assert_eq!(moved_reference(None, Some(&moved), &dets, 1000, 1000, &p), (None, None));
    }

    #[test]
    fn product_changed_uses_face_no_or_six() {
        assert!(!product_changed("PART-01", 6, "PART-01", 6));
        assert!(product_changed("PART-01", 6, "PART-01", 4));
        assert!(product_changed("PART-02", 6, "PART-01", 6));
        assert!(!product_changed("PART-01", 6, "PART-01", 0));
        assert!(!product_changed("PART-01", 6, "PART-01", 7));
        assert_eq!((face_no(1, 6), face_no(6, 6), face_no(0, 6), face_no(-1, 6), face_no(7, 6)), (Some(1), Some(6), None, None, None));
    }

    #[test]
    fn has_face_photos_needs_one_photo() {
        assert!(!has_face_photos(&[None, def(1, false, 0)]));
        assert!(has_face_photos(&[None, def(1, false, 0), def(2, true, 1)]));
        assert!(!has_face_photos(&[]));
        let d: FaceDef = serde_json::from_str(r#"{"face": 2, "count": 4, "photo": true, "photo_v": 17, "size": null, "model": "m"}"#).unwrap();
        assert_eq!(d, FaceDef { face: 2, photo: true, photo_v: 17, size: None });
    }

    #[test]
    fn opencv_bad_inputs_give_none() {
        assert_eq!(decode_gray(b"not a jpeg"), None);
        assert_eq!(decode_gray(&[]), None);
        assert_eq!(bgr_to_gray(&Image { w: 2, h: 2, bgr: vec![0; 5] }), None);
        assert_eq!(resize_area(&Gray { w: 2, h: 2, px: vec![0; 4] }, 0, 1), None);
        assert_eq!(sift(&Gray { w: 0, h: 0, px: vec![] }, 0), None);
        assert!(FlannIndex::build(&[], 128, 4, 32, RNG_START).is_none());
        assert!(FlannIndex::build(&[1.0; 5], 2, 4, 32, RNG_START).is_none());
        assert_eq!(find_homography(&[[0., 0.]], &[[0., 0.], [1., 1.]], USAC_DEFAULT, 3.0), None);
        assert_eq!(find_homography(&[[0., 0.]; 3], &[[0., 0.]; 3], USAC_DEFAULT, 3.0), None);
        assert_eq!(affine_partial(&[], &[], 3.0), None);
    }

    #[test]
    fn opencv_gray_and_flat_image_has_no_features() {
        let img = Image { w: 4, h: 2, bgr: [[255u8, 0, 0], [0, 255, 0], [0, 0, 255], [10, 20, 30]].repeat(2).concat() };
        let g = bgr_to_gray(&img).unwrap();
        assert_eq!(g.px[..4], [29, 150, 76, 22]);
        let flat = Gray { w: 64, h: 64, px: vec![128; 64 * 64] };
        assert_eq!(sift(&flat, 0), Some(Feats::default()));
        let (small, k) = shrink_gray(Gray { w: 1280, h: 800, px: vec![7; 1280 * 800] }, &p()).unwrap();
        assert_eq!((small.w, small.h, k, small.px[0]), (640, 400, 0.5, 7));
        let eq = shrink_gray(Gray { w: 64, h: 64, px: (0..64 * 64).map(|i| (i % 64) as u8).collect() }, &Params { clahe: true, ..p() }).unwrap().0;
        assert_ne!(eq.px[..64], (0..64).map(|i| i as u8).collect::<Vec<_>>()[..]);
    }

    #[test]
    fn opencv_geometry_helpers() {
        assert_eq!(contour_area(&[[0., 0.], [10., 0.], [10., 10.], [0., 10.]]), Some(100.0));
        assert_eq!(contour_area(&[]), Some(0.0));
        assert_eq!(perspective(&[[3., 4.]], &[2., 0., 1., 0., 2., 1., 0., 0., 1.]), Some(vec![[7., 9.]]));
        assert_eq!(perspective(&[[1., 0.]], &[1., 0., 0., 0., 1., 0., -1., 0., 1.]), Some(vec![[0., 0.]]));
        assert_eq!(transform(&[[3., 4.]], &[0., -1., 10., 1., 0., 0.]), Some(vec![[6., 3.]]));
        let src: Vec<[f32; 2]> = (0..12).map(|i| [(i % 4) as f32 * 50.0, (i / 4) as f32 * 70.0 + (i % 3) as f32]).collect();
        let dst: Vec<[f32; 2]> = src.iter().map(|q| [q[0] + 5.0, q[1] - 2.0]).collect();
        let (h, mask) = find_homography(&src, &dst, USAC_DEFAULT, 3.0).unwrap();
        assert!(mask.iter().all(|&m| m));
        assert!((h[2] - 5.0).abs() < 1e-6 && (h[5] + 2.0).abs() < 1e-6 && (h[0] - 1.0).abs() < 1e-9);
        let (m, inl) = affine_partial(&src, &dst, 3.0).unwrap();
        assert!(inl.iter().all(|&b| b));
        assert!((m[2] - 5.0).abs() < 1e-4 && (m[5] + 2.0).abs() < 1e-4);
    }

    #[test]
    fn opencv_flann_finds_itself_first() {
        let dim = 8;
        let desc: Vec<f32> = (0..40 * dim).map(|i| ((i * 37 % 101) as f32) / 101.0).collect();
        let (ix, rng) = FlannIndex::build(&desc, dim, 4, 32, RNG_START).unwrap();
        assert_ne!(rng, RNG_START);
        let rows = ix.knn(&desc[..3 * dim]).unwrap();
        assert_eq!(rows.len(), 3);
        for (i, r) in rows.iter().enumerate() {
            assert_eq!((r.len(), r[0]), (2, (i, 0.0)));
        }
        assert!(ix.knn(&desc[..dim + 1]).is_none());
        let (_, rng2) = FlannIndex::build(&desc, dim, 4, 32, RNG_START).unwrap();
        assert_eq!(rng, rng2);
    }

    #[test]
    fn opencv_sift_on_drawn_pattern() {
        let (w, h) = (96usize, 96usize);
        let px: Vec<u8> = (0..w * h).map(|i| if ((i % w) / 12 + (i / w) / 12) % 2 == 0 { 30 } else { 220 }).collect();
        let f = sift(&Gray { w, h, px }, 50).unwrap();
        assert!(!f.pts.is_empty() && f.dim == 128 && f.desc.len() == f.pts.len() * 128);
        assert!(f.desc.iter().all(|&v| v >= 0.0 && v <= 255.0 && v.fract() == 0.0));
    }
}
