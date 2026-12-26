//! 화면에서 하얗게 반사된 곳을 찾는다.
//! 입력: 사진과 나사 원. 출력: 반사 영역의 윤곽, 나사마다의 반사 비율, 전체 비율.
//! 1) 한 채널이라도 거의 최댓값인 화소를 고른다.
//! 2) 닫기 연산으로 틈을 메운다.
//! 3) 덩어리마다 바깥 윤곽을 따라가 넓이를 측정하고 작은 것은 버린다.
//! 4) 나사 둘레 고리에서 하얀 화소의 비율이 하한을 넘으면 나사에 닿은 것으로 한다.
//! 5) 윤곽을 점이 적은 꺾은선으로 줄인다.

use crate::cv::Image;

pub const WHITE: u8 = 250;
pub const CLOSE: usize = 9;
pub const AREA_MIN: f64 = 150.0;
const BASE_W: f64 = 1024.0;
pub const RING: (f64, f64) = (1.2, 2.5);
pub const REACH: f64 = 0.20;
const SIMPLE: f64 = 1.5;
pub const AREAS_MAX: usize = 40;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glare {
    pub areas: Vec<Vec<[f64; 2]>>,
    pub shares: Vec<f64>,
    pub white: f64,
    pub reach: bool,
}

pub fn glare(img: &Image, screws: &[[f64; 3]]) -> Option<Glare> {
    let (w, h) = (img.w, img.h);
    if w == 0 || h == 0 || img.bgr.len() < w.checked_mul(h)?.checked_mul(3)? {
        return None;
    }
    let raw: Vec<bool> = img.bgr.chunks_exact(3).take(w * h).map(|p| p.iter().any(|c| *c >= WHITE)).collect();
    let m = close(&raw, w, h);
    let least = AREA_MIN * (w as f64 / BASE_W).powi(2);
    let mut found: Vec<(f64, Vec<[f64; 2]>)> = outlines(&m, w, h).into_iter().map(|o| (area(&o), o)).filter(|(a, _)| *a > least).collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let white = found.iter().map(|(a, _)| a).sum::<f64>() / (w * h) as f64 * 100.0;
    let shares: Vec<f64> = screws.iter().map(|s| share(&m, w, h, s)).collect();
    let reach = shares.iter().any(|s| *s >= REACH);
    Some(Glare { areas: found.into_iter().take(AREAS_MAX).map(|(_, o)| simple(&o)).collect(), shares, white, reach })
}

fn any(m: &[bool], w: usize, h: usize, want: bool) -> Vec<bool> {
    let r = CLOSE / 2;
    let pass = |src: &[bool], n: usize, step: usize, line: usize, starts: usize| {
        let mut out = vec![false; src.len()];
        for s in 0..starts {
            let at = |i: usize| s * line + i * step;
            let mut count = (0..r.min(n)).filter(|i| src[at(*i)]).count();
            for i in 0..n {
                if i + r < n && src[at(i + r)] {
                    count += 1;
                }
                if i > r && src[at(i - r - 1)] {
                    count -= 1;
                }
                out[at(i)] = count > 0;
            }
        }
        out
    };
    let hit: Vec<bool> = m.iter().map(|x| *x == want).collect();
    pass(&pass(&hit, w, 1, w, h), h, w, 1, w)
}

fn close(m: &[bool], w: usize, h: usize) -> Vec<bool> {
    let wide = any(m, w, h, true);
    any(&wide, w, h, false).into_iter().map(|x| !x).collect()
}

const DIRS: [(i64, i64); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

fn outlines(m: &[bool], w: usize, h: usize) -> Vec<Vec<[f64; 2]>> {
    let at = |x: i64, y: i64| x >= 0 && y >= 0 && x < w as i64 && y < h as i64 && m[y as usize * w + x as usize];
    let mut seen = vec![false; m.len()];
    let mut out = vec![];
    let mut stack: Vec<usize> = vec![];
    for first in 0..m.len() {
        if !m[first] || seen[first] {
            continue;
        }
        out.push(trace(&at, (first % w) as i64, (first / w) as i64));
        seen[first] = true;
        stack.push(first);
        while let Some(i) = stack.pop() {
            for (dx, dy) in DIRS {
                let (x, y) = ((i % w) as i64 + dx, (i / w) as i64 + dy);
                if at(x, y) {
                    let j = y as usize * w + x as usize;
                    if !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
    }
    out
}

fn trace(at: &dyn Fn(i64, i64) -> bool, x0: i64, y0: i64) -> Vec<[f64; 2]> {
    let mut out = vec![[x0 as f64, y0 as f64]];
    let step = |x: i64, y: i64, from: usize| (0..8).map(|i| (from + i) % 8).find(|&d| at(x + DIRS[d].0, y + DIRS[d].1));
    let Some(d0) = step(x0, y0, 0) else { return out };
    let (mut x, mut y, mut d) = (x0, y0, d0);
    loop {
        (x, y) = (x + DIRS[d].0, y + DIRS[d].1);
        let next = step(x, y, if d % 2 == 0 { d + 7 } else { d + 6 }).unwrap_or(d);
        if (x, y) == (x0, y0) && next == d0 {
            return out;
        }
        if next != d {
            out.push([x as f64, y as f64]);
        }
        d = next;
    }
}

fn area(p: &[[f64; 2]]) -> f64 {
    (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>().abs() / 2.0
}

fn simple(p: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let n = p.len();
    if n < 4 {
        return p.to_vec();
    }
    let far = (0..n).max_by(|&a, &b| dist(p[a], p[0]).total_cmp(&dist(p[b], p[0]))).unwrap_or(0);
    let mut keep = vec![false; n + 1];
    (keep[0], keep[far], keep[n]) = (true, true, true);
    let q = |i: usize| p[i % n];
    let mut stack = vec![(0, far), (far, n)];
    while let Some((a, b)) = stack.pop() {
        let worst = (a + 1..b).map(|i| (off_line(q(i), q(a), q(b)), i)).max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((_, i)) = worst.filter(|(d, _)| *d > SIMPLE) {
            keep[i] = true;
            stack.extend([(a, i), (i, b)]);
        }
    }
    (0..n).filter(|i| keep[*i]).map(|i| p[i]).collect()
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn off_line(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let len = dist(a, b);
    if len == 0.0 { dist(p, a) } else { ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])).abs() / len }
}

fn share(m: &[bool], w: usize, h: usize, s: &[f64; 3]) -> f64 {
    let (lo, hi) = (s[2] * RING.0, s[2] * RING.1);
    if ![s[0], s[1], hi].iter().all(|v| v.is_finite()) {
        return 0.0;
    }
    let span = |c: f64, n: usize| ((c - hi).floor().max(0.0) as usize).min(n)..((c + hi).ceil() + 1.0).clamp(0.0, n as f64) as usize;
    let (mut hit, mut n) = (0u32, 0u32);
    for y in span(s[1], h) {
        for x in span(s[0], w) {
            let d = (x as f64 - s[0]).hypot(y as f64 - s[1]);
            if d > lo && d < hi {
                n += 1;
                hit += u32::from(m[y * w + x]);
            }
        }
    }
    if n == 0 { 0.0 } else { f64::from(hit) / f64::from(n) }
}
