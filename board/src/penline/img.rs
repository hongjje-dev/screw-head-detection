//! penline 이 쓰는 작은 영상 연산.
//! 회색 평균, 최대 채널, 1-2-1 흐림, 3x3 평균, 겹선형 표본과 최근접 표본,
//! 8방향 덩어리 번호 매기기, 좌우가 이어진 극좌표 그림의 덩어리 번호 매기기.

pub fn grey_mean(bgr: &[u8]) -> Vec<f32> {
    bgr.chunks_exact(3).map(|p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0).collect()
}

pub fn vmax(bgr: &[u8]) -> Vec<u8> {
    bgr.chunks_exact(3).map(|p| p[0].max(p[1]).max(p[2])).collect()
}

pub fn blur121(g: &[f32], w: usize, h: usize) -> Vec<f32> {
    if w == 0 || h == 0 || g.len() != w * h {
        return vec![];
    }
    let mut hz = vec![0.0f32; w * h];
    for y in 0..h {
        let row = &g[y * w..(y + 1) * w];
        let out = &mut hz[y * w..(y + 1) * w];
        for x in 0..w {
            let (l, r) = (row[x.saturating_sub(1)], row[(x + 1).min(w - 1)]);
            out[x] = (l + r) * 0.25 + row[x] * 0.5;
        }
    }
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        let (up, dn) = (y.saturating_sub(1) * w, (y + 1).min(h - 1) * w);
        for x in 0..w {
            out[y * w + x] = (hz[up + x] + hz[dn + x]) * 0.25 + hz[y * w + x] * 0.5;
        }
    }
    out
}

pub fn box3(v: &[u8], w: usize, h: usize) -> Vec<u8> {
    if w == 0 || h == 0 || v.len() != w * h {
        return vec![];
    }
    let fold = |i: isize, n: usize| -> usize {
        if n == 1 {
            0
        } else if i < 0 {
            (-i) as usize
        } else if i as usize >= n {
            2 * n - 2 - i as usize
        } else {
            i as usize
        }
    };
    let mut hz = vec![0u16; w * h];
    for y in 0..h {
        for x in 0..w {
            let (l, r) = (fold(x as isize - 1, w), fold(x as isize + 1, w));
            hz[y * w + x] = v[y * w + l] as u16 + v[y * w + x] as u16 + v[y * w + r] as u16;
        }
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let (up, dn) = (fold(y as isize - 1, h), fold(y as isize + 1, h));
        for x in 0..w {
            let s = hz[up * w + x] as u32 + hz[y * w + x] as u32 + hz[dn * w + x] as u32;
            out[y * w + x] = ((2 * s + 9) / 18) as u8;
        }
    }
    out
}

pub fn remap_linear(g: &[f32], w: usize, h: usize, mx: f32, my: f32) -> f32 {
    let sx = (mx * 32.0).round_ties_even() as i32;
    let sy = (my * 32.0).round_ties_even() as i32;
    let (ix, iy) = (sx >> 5, sy >> 5);
    let (fx, fy) = ((sx & 31) as f32 / 32.0, (sy & 31) as f32 / 32.0);
    let cx = |i: i32| i.clamp(0, w as i32 - 1) as usize;
    let cy = |i: i32| i.clamp(0, h as i32 - 1) as usize;
    let (x0, x1, y0, y1) = (cx(ix), cx(ix + 1), cy(iy), cy(iy + 1));
    let (w0, w1, w2, w3) = ((1.0 - fy) * (1.0 - fx), (1.0 - fy) * fx, fy * (1.0 - fx), fy * fx);
    let t = g[y0 * w + x1] * w1;
    let t = g[y0 * w + x0].mul_add(w0, t);
    let t = g[y1 * w + x0].mul_add(w2, t);
    g[y1 * w + x1].mul_add(w3, t)
}

pub fn remap_nearest(m: &[u8], w: usize, h: usize, mx: f32, my: f32) -> u8 {
    let x = (mx.round_ties_even() as i32).clamp(0, w as i32 - 1) as usize;
    let y = (my.round_ties_even() as i32).clamp(0, h as i32 - 1) as usize;
    m[y * w + x]
}

pub fn label8(mask: &[u8], w: usize, h: usize) -> (usize, Vec<i32>) {
    let mut lab = vec![0i32; w * h];
    if w == 0 || h == 0 || mask.len() != w * h {
        return (1, lab);
    }
    let mut parent: Vec<u32> = vec![0];
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] == 0 {
                continue;
            }
            let mut l = 0u32;
            let mut join = |q: i32, parent: &mut Vec<u32>| {
                if q != 0 {
                    let q = find(parent, q as u32);
                    if l == 0 {
                        l = q;
                    } else if l != q {
                        let (a, b) = (l.min(q), l.max(q));
                        parent[b as usize] = a;
                        l = a;
                    }
                }
            };
            if x > 0 {
                join(lab[y * w + x - 1], &mut parent);
            }
            if y > 0 {
                if x > 0 {
                    join(lab[(y - 1) * w + x - 1], &mut parent);
                }
                join(lab[(y - 1) * w + x], &mut parent);
                if x + 1 < w {
                    join(lab[(y - 1) * w + x + 1], &mut parent);
                }
            }
            if l == 0 {
                l = parent.len() as u32;
                parent.push(l);
            }
            lab[y * w + x] = l as i32;
        }
    }
    let bw = w.div_ceil(2);
    let mut first = vec![usize::MAX; parent.len()];
    for y in 0..h {
        for x in 0..w {
            let l = lab[y * w + x];
            if l != 0 {
                let root = find(&mut parent, l as u32) as usize;
                first[root] = first[root].min((y / 2) * bw + x / 2);
            }
        }
    }
    let mut roots: Vec<usize> = (1..parent.len()).filter(|&i| parent[i] as usize == i).collect();
    roots.sort_by_key(|&i| first[i]);
    let mut number = vec![0i32; parent.len()];
    for (k, &root) in roots.iter().enumerate() {
        number[root] = k as i32 + 1;
    }
    for l in lab.iter_mut() {
        if *l != 0 {
            *l = number[find(&mut parent, *l as u32) as usize];
        }
    }
    (roots.len() + 1, lab)
}

fn find(parent: &mut [u32], mut a: u32) -> u32 {
    while parent[a as usize] != a {
        parent[a as usize] = parent[parent[a as usize] as usize];
        a = parent[a as usize];
    }
    a
}

pub fn label8_wrap(mask: &[u8], w: usize, h: usize) -> (usize, Vec<i32>) {
    let (n, mut lab) = label8(mask, w, h);
    if n <= 1 || w == 0 {
        return (n, lab);
    }
    let mut parent: Vec<u32> = (0..n as u32).collect();
    let mut any = false;
    for y in 0..h {
        let u = lab[y * w + w - 1];
        if u == 0 {
            continue;
        }
        for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            let v = lab[yy * w];
            if v != 0 {
                any = true;
                let (ru, rv) = (find(&mut parent, u as u32), find(&mut parent, v as u32));
                if ru != rv {
                    parent[ru.max(rv) as usize] = ru.min(rv);
                }
            }
        }
    }
    if any {
        for l in lab.iter_mut() {
            *l = find(&mut parent, *l as u32) as i32;
        }
    }
    (n, lab)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grey_and_vmax() {
        assert_eq!(grey_mean(&[10, 20, 31, 255, 255, 255]), vec![61.0f32 / 3.0, 255.0]);
        assert_eq!(vmax(&[10, 20, 31, 7, 3, 5]), vec![31, 7]);
    }

    #[test]
    fn blur121_replicates_the_border() {
        let got = blur121(&[0.0, 4.0, 8.0, 4.0, 8.0, 12.0], 3, 2);
        assert_eq!(got, vec![2.0, 5.0, 8.0, 4.0, 7.0, 10.0]);
        assert!(blur121(&[1.0], 2, 2).is_empty());
    }

    #[test]
    fn box3_reflects_101_and_rounds() {
        let got = box3(&[0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 255], 4, 3);
        assert_eq!(got, vec![33, 37, 47, 50, 47, 50, 76, 79, 60, 63, 89, 93]);
    }

    #[test]
    fn remap_linear_quantises_to_a_32nd_and_clamps() {
        let mut g = vec![0.0f32; 16];
        g[4 + 2] = 64.0;
        assert_eq!(remap_linear(&g, 4, 4, 1.0 + 1.0 / 64.0, 1.0), 0.0);
        assert_eq!(remap_linear(&g, 4, 4, 1.0 + 3.0 / 64.0, 1.0), 4.0);
        assert_eq!(remap_linear(&g, 4, 4, 1.3, 1.0), 20.0);
        let ramp: Vec<f32> = (0..16).map(|i| i as f32).collect();
        assert_eq!(remap_linear(&ramp, 4, 4, -5.0, -5.0), 0.0);
        assert_eq!(remap_linear(&ramp, 4, 4, 9.0, 9.0), 15.0);
        assert_eq!(remap_linear(&ramp, 4, 4, 3.5, 0.0), 3.0);
    }

    #[test]
    fn remap_nearest_rounds_half_to_even() {
        let m: Vec<u8> = (0..16).collect();
        let at = |x: f32, y: f32| remap_nearest(&m, 4, 4, x, y);
        assert_eq!((at(0.5, 0.0), at(1.5, 0.0), at(2.5, 0.0), at(0.49, 0.0), at(1.51, 0.0)), (0, 2, 2, 0, 2));
        assert_eq!((at(0.0, 0.5) / 4, at(0.0, 1.5) / 4, at(0.0, 2.5) / 4), (0, 2, 2));
        assert_eq!((at(-3.0, -3.0), at(7.0, 7.0)), (0, 15));
    }

    #[test]
    fn label8_numbers_by_first_2x2_block_like_opencv() {
        #[rustfmt::skip]
        let m = [
            0, 0, 0, 0, 1,
            1, 0, 0, 0, 0,
            0, 0, 0, 0, 0,
            0, 0, 1, 1, 0,
        ];
        let (n, lab) = label8(&m, 5, 4);
        assert_eq!(n, 4);
        #[rustfmt::skip]
        assert_eq!(lab, vec![
            0, 0, 0, 0, 2,
            1, 0, 0, 0, 0,
            0, 0, 0, 0, 0,
            0, 0, 3, 3, 0,
        ]);
        #[rustfmt::skip]
        let u = [
            1, 0, 1,
            1, 0, 1,
            0, 1, 0,
        ];
        assert_eq!(label8(&u, 3, 3), (2, vec![1, 0, 1, 1, 0, 1, 0, 1, 0]));
        assert_eq!(label8(&[0, 0], 2, 1), (1, vec![0, 0]));
    }

    #[test]
    fn label8_wrap_joins_across_the_seam() {
        #[rustfmt::skip]
        let m = [
            1, 0, 0, 0,
            0, 0, 0, 1,
            0, 1, 0, 0,
            0, 0, 0, 0,
            1, 0, 0, 1,
        ];
        let (n, lab) = label8_wrap(&m, 4, 5);
        assert_eq!(n, 6);
        #[rustfmt::skip]
        assert_eq!(lab, vec![
            1, 0, 0, 0,
            0, 0, 0, 1,
            0, 3, 0, 0,
            0, 0, 0, 0,
            4, 0, 0, 4,
        ]);
    }
}
