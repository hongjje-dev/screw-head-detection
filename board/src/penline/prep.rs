//! 선을 읽기 전의 준비.
//! 입력: 사진과 나사 원. 출력: 크기를 맞춘 회색 사진, 포화 화소, 잡음 크기, 극좌표 대비.
//! 1) 나사 둘레를 잘라 반지름이 일정한 화소 수가 되게 줄인다.
//! 2) 회색으로 바꾸고 흐리게 한다. 하얗게 포화된 화소와 잡음 크기도 구한다.
//! 3) polar: 몸 고리를 극좌표(240칸)로 편다. 칸마다 좌우 옆구리의 평균 가운데 밝은 쪽을 빼서
//!    둘레보다 얼마나 밝은지(대비)를 만든다.

use super::{img, num, trig};
use crate::angle;
use crate::cv::Image;

pub const WORK_R: f64 = 40.0;
pub const BODY_GROW: (f64, f64) = (1.00, 2.30);
pub const BODY_SEED: (f64, f64) = (1.05, 2.20);
pub const SHIFT: f64 = 0.07;
pub const RADIUS: f64 = 0.06;
pub const FLANK: (f64, f64) = (0.40, 0.90);
pub const BG_SOFT: f64 = 0.15;
pub const CLIP_V: u8 = 250;

#[derive(Clone, Debug, PartialEq)]
pub struct Prep {
    pub x0: usize,
    pub y0: usize,
    pub w: usize,
    pub h: usize,
    pub kx: f64,
    pub ky: f64,
    pub k: f64,
    pub r: f64,
    pub clip: Vec<u8>,
    pub g: Vec<f32>,
    pub noise: f64,
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
}

pub fn copy_window(img: &Image, x0: usize, y0: usize, w: usize, h: usize) -> Vec<u8> {
    (y0..y0 + h).fold(Vec::with_capacity(w * h * 3), |mut v, y| {
        v.extend_from_slice(&img.bgr[(y * img.w + x0) * 3..(y * img.w + x0 + w) * 3]);
        v
    })
}

pub fn window(w: usize, h: usize, cx: f64, cy: f64, r: f64) -> Option<(usize, usize, usize, usize)> {
    let half = (r * (BODY_GROW.1 * (1.0 + RADIUS) + SHIFT) + 2.0).ceil();
    if !(half.is_finite() && half < 1e9 && cx.abs() < 1e9 && cy.abs() < 1e9) {
        return None;
    }
    let half = half as i64;
    let span = |c: f64, n: usize| {
        let i = c.floor() as i64;
        let (lo, hi) = ((i - half).max(0), (i + half + 1).min(n as i64));
        (hi - lo >= 8).then_some((lo as usize, hi as usize))
    };
    let ((x0, x1), (y0, y1)) = (span(cx, w)?, span(cy, h)?);
    Some((x0, y0, x1, y1))
}

pub fn pixel_noise(g: &[f32], w: usize, h: usize) -> f64 {
    let mut d: Vec<f32> = Vec::with_capacity(w.saturating_sub(1) * h);
    for row in g.chunks_exact(w.max(1)).take(h) {
        d.extend(row.windows(2).map(|p| (p[1] - p[0]).abs()));
    }
    num::median32(&mut d).map_or(f64::NAN, |m| 1.4826 * m as f64 / 2.0f64.sqrt())
}

pub fn pixel_centres(x0: usize, n: usize, k: f64) -> Vec<f32> {
    (0..n).map(|i| x0 as f32 + (i as f32 + 0.5) / k as f32 - 0.5).collect()
}

impl Prep {
    pub fn new(img: &Image, cx: f64, cy: f64, r: f64) -> Option<Prep> {
        if !(cx.is_finite() && cy.is_finite() && r.is_finite() && r >= 6.0) || img.bgr.len() < img.w.checked_mul(img.h)?.checked_mul(3)? {
            return None;
        }
        let (x0, y0, x1, y1) = window(img.w, img.h, cx, cy, r)?;
        let (rw, rh) = (x1 - x0, y1 - y0);
        let k = (WORK_R / r).min(1.0);
        let (w, h, bgr) = if k < 1.0 {
            let side = |n: usize| ((n as f64 * k).round_ties_even() as usize).max(1);
            let (ow, oh) = (side(rw), side(rh));
            (ow, oh, angle::resize_area(img, (x0, y0, rw, rh), ow, oh)?)
        } else {
            (rw, rh, copy_window(img, x0, y0, rw, rh))
        };
        let (kx, ky) = (w as f64 / rw as f64, h as f64 / rh as f64);
        let clip: Vec<u8> = img::vmax(&bgr).iter().map(|&v| (v >= CLIP_V) as u8).collect();
        let g = img::blur121(&img::grey_mean(&bgr), w, h);
        let noise = pixel_noise(&g, w, h);
        Some(Prep { x0, y0, w, h, kx, ky, k: (kx + ky) / 2.0, r, clip, g, noise, xs: pixel_centres(x0, w, kx), ys: pixel_centres(y0, h, ky) })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Polar {
    pub nr: usize,
    pub rho: Vec<f32>,
    pub pol: Vec<f32>,
    pub con: Vec<f32>,
    pub area: Vec<f32>,
    pub inside: Vec<bool>,
    pub clip: Vec<bool>,
    pub px: Vec<f32>,
    pub py: Vec<f32>,
    pub level: f64,
}

pub fn dth() -> f64 {
    2.0 * std::f64::consts::PI / trig::N as f64
}

pub fn flank_cells(rho: f32, r: f64) -> (usize, usize) {
    let d = dth() as f32;
    let half = trig::N as i64 / 2;
    let cells = |f: f64| ((f * r) as f32 / rho / d).round_ties_even();
    let a = (cells(FLANK.0).max(2.0) as i64).min(half - 3);
    let b = (a + 2).max(cells(FLANK.1) as i64).min(half - 1);
    (a as usize, b as usize)
}

impl Prep {
    pub fn polar(&self, cx: f64, cy: f64) -> Polar {
        let n = trig::N;
        let (r, k) = (self.r, self.k);
        let (lo, hi) = (BODY_GROW.0 * (1.0 - RADIUS) * r, BODY_GROW.1 * (1.0 + RADIUS) * r);
        let nr = (((hi - lo) * k).ceil() as usize + 1).max(2);
        let rho: Vec<f32> = (0..nr).map(|i| lo as f32 + i as f32 / k as f32).collect();
        let (w, h) = (self.w, self.h);
        let (cx32, cy32, x0, y0, kx, ky) = (cx as f32, cy as f32, self.x0 as f32, self.y0 as f32, self.kx as f32, self.ky as f32);
        let cells = nr * n;
        let (mut pol, mut px, mut py) = (vec![0.0f32; cells], vec![0.0f32; cells], vec![0.0f32; cells]);
        let (mut inside, mut clip) = (vec![false; cells], vec![false; cells]);
        for i in 0..nr {
            for j in 0..n {
                let (c, s) = trig::dir(j);
                let (x, y) = (rho[i] * c, rho[i] * s);
                let mx = (cx32 + x - x0 + 0.5) * kx - 0.5;
                let my = (cy32 + y - y0 + 0.5) * ky - 0.5;
                let q = i * n + j;
                (px[q], py[q]) = (x, y);
                inside[q] = mx >= 0.0 && mx <= (w - 1) as f32 && my >= 0.0 && my <= (h - 1) as f32;
                pol[q] = img::remap_linear(&self.g, w, h, mx, my);
                clip[q] = img::remap_nearest(&self.clip, w, h, mx, my) > 0;
            }
        }
        let in_ring = |v: f32| v >= (BODY_SEED.0 * r) as f32 && v <= (BODY_SEED.1 * r) as f32;
        let mut ring: Vec<f32> = (0..nr).filter(|&i| in_ring(rho[i])).flat_map(|i| pol[i * n..(i + 1) * n].iter().copied()).collect();
        if ring.is_empty() {
            ring = pol.clone();
        }
        let level = num::median32(&mut ring).map_or(f64::NAN, |m| m as f64);
        let soft = (BG_SOFT * level) as f32;
        let mut con = vec![0.0f32; cells];
        let mut cs = vec![0.0f64; 3 * n];
        for i in 0..nr {
            let row = &pol[i * n..(i + 1) * n];
            let mut s = 0.0f64;
            for (t, c) in cs.iter_mut().enumerate() {
                s += row[t % n] as f64;
                *c = s;
            }
            let (a, b) = flank_cells(rho[i], r);
            let cnt = (b - a + 1) as f64;
            for j in 0..n {
                let m = j + n;
                let right = (cs[m + b] - cs[m + a - 1]) / cnt;
                let left = (cs[m - a] - cs[m - b - 1]) / cnt;
                let bg = left.max(right) as f32;
                con[i * n + j] = (row[j] - bg) / (bg + soft + 1e-3);
            }
        }
        let area: Vec<f32> = rho.iter().map(|&v| v * k as f32 * dth() as f32).collect();
        Polar { nr, rho, pol, con, area, inside, clip, px, py, level }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_is_floor_plus_minus_half_and_needs_8_pixels() {
        assert_eq!(window(1024, 768, 300.7, 400.2, 20.0), Some((247, 347, 354, 454)));
        assert_eq!(window(1024, 768, 10.0, 760.0, 20.0), Some((0, 707, 64, 768)));
        assert_eq!(window(1024, 768, -50.0, 400.0, 20.0), None);
        assert_eq!(window(1024, 768, -46.0, 400.0, 20.0), Some((0, 347, 8, 454)));
        assert_eq!(window(1024, 768, f64::NAN, 400.0, 20.0), None);
        assert_eq!(window(1024, 768, 300.0, 400.0, f64::INFINITY), None);
    }

    #[test]
    fn copy_window_takes_rows_as_they_are() {
        let img = Image { w: 3, h: 2, bgr: (0..18).collect() };
        assert_eq!(copy_window(&img, 1, 0, 2, 2), vec![3, 4, 5, 6, 7, 8, 12, 13, 14, 15, 16, 17]);
    }

    #[test]
    fn pixel_noise_is_scaled_median_of_neighbour_differences() {
        assert_eq!(pixel_noise(&[0.0, 1.0, 4.0, 5.0, 3.0, 5.0], 3, 2), 1.4826 * 2.0 / 2.0f64.sqrt());
        assert!(pixel_noise(&[1.0, 2.0], 1, 2).is_nan());
    }

    #[test]
    fn pixel_centres_map_work_pixels_back_to_the_photo() {
        assert_eq!(pixel_centres(100, 3, 1.0), vec![100.0, 101.0, 102.0]);
        assert_eq!(pixel_centres(100, 2, 0.5), vec![100.5, 102.5]);
    }

    #[test]
    fn flank_cells_follow_the_radius() {
        assert_eq!(flank_cells(20.0, 20.0), (15, 34));
        assert_eq!(flank_cells(46.0, 20.0), (7, 15));
        assert_eq!(flank_cells(2.0, 20.0), (117, 119));
        assert_eq!(flank_cells(4000.0, 20.0), (2, 4));
    }
}
