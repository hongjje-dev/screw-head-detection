//! 나사 원의 중심을 다시 맞춘다.
//! 입력: 크기를 맞춘 밝기 사진. 출력: 옮길 양(dx, dy).
//! 1) 여러 반지름의 고리에서 32방향으로 안쪽과 바깥쪽의 밝기 차이를 측정한다.
//! 2) 차이가 고리 전체에 같은 부호로 나타날수록 높은 점수를 준다.
//! 3) 넓은 격자로 중심을 옮겨 보고, 가장 좋은 곳 둘레를 좁은 격자로 다시 본다.
//! 4) 최고점 둘레 3x3 의 가중 평균을 답으로 한다. 점수가 낮으면 옮기지 않는다.

use super::img;
use crate::angle;
use crate::cv::Image;

pub const WORK_R: f64 = 40.0;
pub const OUTER: f64 = 2.2;
pub const STAGES: [(f64, i32); 2] = [(0.08, 3), (0.03, 2)];
pub const NA: usize = 32;
pub const R0: f64 = 0.50;
pub const R1: f64 = 1.15;
pub const NR: usize = 8;
pub const DELTA: f64 = 0.06;
pub const CLIP: f32 = 0.25;
pub const MIN: f64 = 0.04;
pub const V_FLOOR: f32 = 16.0;

pub fn circle_radii() -> [f64; NR] {
    let step = (R1 - R0) / (NR - 1) as f64;
    std::array::from_fn(|i| if i == NR - 1 { R1 } else { i as f64 * step + R0 })
}

pub fn ring_score(vf: &[f32], w: usize, h: usize, cx: f64, cy: f64, rk: f64, dirs: &[(f64, f64); NA], radii: &[f64; NR]) -> f32 {
    let dl = (DELTA * rk).max(1.0);
    let at = |rad: f64, (ca, sa): (f64, f64)| -> f32 {
        let xi = ((cx + rad * ca + 0.5).floor() as i64).clamp(0, w as i64 - 1) as usize;
        let yi = ((cy + rad * sa + 0.5).floor() as i64).clamp(0, h as i64 - 1) as usize;
        vf[yi * w + xi]
    };
    let mut sq = [0.0f32; NR];
    for (q, rr) in sq.iter_mut().zip(radii) {
        let rr = rr * rk;
        let mut acc = [0.0f32; 8];
        for (j, d) in dirs.iter().enumerate() {
            let (a, b) = (at(rr - dl, *d), at(rr + dl, *d));
            let g = (2.0 * (a - b) / (a + b).max(2.0 * V_FLOOR)).clamp(-CLIP, CLIP);
            if j < 8 {
                acc[j] = g;
            } else {
                acc[j % 8] += g;
            }
        }
        let ring = (((acc[0] + acc[1]) + (acc[2] + acc[3])) + ((acc[4] + acc[5]) + (acc[6] + acc[7]))) / NA as f32;
        *q = ring * ring;
    }
    ((sq[0] + sq[1]) + (sq[2] + sq[3])) + ((sq[4] + sq[5]) + (sq[6] + sq[7]))
}

pub fn directions() -> [(f64, f64); NA] {
    std::array::from_fn(|j| {
        let a = j as f64 * (2.0 * std::f64::consts::PI / NA as f64);
        (a.cos(), a.sin())
    })
}

pub fn refine_centre(v: &[u8], w: usize, h: usize, c0x: f64, c0y: f64, rk: f64) -> (f64, f64, f64) {
    let vf: Vec<f32> = v.iter().map(|&x| x as f32).collect();
    let (dirs, radii) = (directions(), circle_radii());
    let (mut bx, mut by, mut ox, mut oy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let (mut sc, mut sh, mut bi, mut bj): (Vec<f32>, Vec<f64>, usize, usize) = (vec![], vec![], 0, 0);
    for (step, n) in STAGES {
        sh = (-n..=n).map(|i| i as f64 * step * rk).collect();
        let m = sh.len();
        sc = (0..m * m).map(|q| ring_score(&vf, w, h, c0x + (bx + sh[q / m]), c0y + (by + sh[q % m]), rk, &dirs, &radii)).collect();
        let best = sc.iter().enumerate().fold(0, |b, (i, s)| if *s > sc[b] { i } else { b });
        (bi, bj) = (best / m, best % m);
        (ox, oy) = (bx, by);
        (bx, by) = (bx + sh[bi], by + sh[bj]);
    }
    let m = sh.len();
    let best = sc[bi * m + bj] as f64;
    if best < MIN {
        return (0.0, 0.0, best);
    }
    let (i0, i1, j0, j1) = (bi.saturating_sub(1), (bi + 2).min(m), bj.saturating_sub(1), (bj + 2).min(m));
    let cells: Vec<f32> = (i0..i1).flat_map(|i| (j0..j1).map(move |j| (i, j))).map(|(i, j)| sc[i * m + j]).collect();
    let low = cells.iter().copied().fold(f32::INFINITY, f32::min);
    let wgt: Vec<f32> = cells.iter().map(|c| c - low).collect();
    let tot = super::num::sum32(&wgt);
    if tot <= 0.0 {
        return (bx, by, best);
    }
    let nj = j1 - j0;
    let sx: f64 = (i0..i1).map(|i| (0..nj).fold(0.0f32, |s, j| s + wgt[(i - i0) * nj + j]) as f64 * sh[i]).fold(0.0, |s, x| s + x) / tot as f64;
    let sy: f64 = (j0..j1).map(|j| (0..i1 - i0).fold(0.0f32, |s, i| s + wgt[i * nj + (j - j0)]) as f64 * sh[j]).fold(0.0, |s, x| s + x) / tot as f64;
    (ox + sx, oy + sy, best)
}

pub fn refined(img: &Image, cx: f64, cy: f64, r: f64) -> (f64, f64, f64) {
    let Some((x0, y0, x1, y1)) = angle::window(img.w, img.h, cx, cy, r, OUTER) else {
        return (cx, cy, 0.0);
    };
    let (rw, rh) = (x1 - x0, y1 - y0);
    let (w, h, bgr) = match angle::work_size(rw, rh, r, WORK_R) {
        Some((ow, oh)) => match angle::resize_area(img, (x0, y0, rw, rh), ow, oh) {
            Some(b) => (ow, oh, b),
            None => return (cx, cy, 0.0),
        },
        None => (rw, rh, super::prep::copy_window(img, x0, y0, rw, rh)),
    };
    if w.min(h) < 8 {
        return (cx, cy, 0.0);
    }
    let v = img::box3(&img::vmax(&bgr), w, h);
    let (kx, ky) = (w as f64 / rw.max(1) as f64, h as f64 / rh.max(1) as f64);
    let k = (kx + ky) / 2.0;
    let dx0 = x0 as f64 + 0.5 / kx - 0.5 - cx;
    let dy0 = y0 as f64 + 0.5 / ky - 0.5 - cy;
    let (sx, sy, score) = refine_centre(&v, w, h, -(dx0 * k), -(dy0 * k), r * k);
    (cx + sx / k, cy + sy / k, score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_radii_match_linspace() {
        assert_eq!(circle_radii(), [0.5, 0.5928571428571429, 0.6857142857142857, 0.7785714285714285, 0.8714285714285714, 0.9642857142857142, 1.057142857142857, 1.15]);
    }

    #[test]
    fn ring_score_of_a_flat_picture_is_zero() {
        let (d, rr) = (directions(), circle_radii());
        assert_eq!(ring_score(&[90.0; 81 * 81], 81, 81, 40.0, 40.0, 18.0, &d, &rr), 0.0);
        assert_eq!(ring_score(&[90.0; 16], 4, 4, -30.0, 50.0, 18.0, &d, &rr), 0.0);
    }

    #[test]
    fn refine_centre_keeps_the_centre_when_nothing_is_round() {
        assert_eq!(refine_centre(&[90; 81 * 81], 81, 81, 40.0, 40.0, 18.0), (0.0, 0.0, 0.0));
    }

    #[test]
    fn refined_keeps_the_centre_when_the_window_is_too_small_or_the_circle_is_broken() {
        let img = Image { w: 6, h: 6, bgr: vec![0; 108] };
        assert_eq!(refined(&img, 3.0, 3.0, 10.0), (3.0, 3.0, 0.0));
        let (x, y, s) = refined(&img, f64::NAN, 3.0, 10.0);
        assert!(x.is_nan() && y == 3.0 && s == 0.0);
    }
}
