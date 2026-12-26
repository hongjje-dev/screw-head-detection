//! 면 맞춤이 쓰는 2x3 아핀 변환 도구.
//! 점 옮기기, 각도와 배율, 닮음 변환과 아핀 변환의 최소제곱 맞춤, 특이값, 역행렬.
//! numpy 와 같은 순서로 더하고 정렬하는 함수도 있다.
//! pairwise 와 argsort_quick 은 NumPy(BSD-3-Clause)의 방식을 Rust 로 옮긴 것이다 (THIRD_PARTY.md).

pub type Aff = [[f64; 3]; 2];

pub fn np_sum(a: &[f64]) -> f64 {
    0.0 + pairwise(a)
}

fn pairwise(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        let mut res = 0.0;
        for &x in a {
            res += x;
        }
        res
    } else if n <= 128 {
        let mut r = [0.0f64; 8];
        r.copy_from_slice(&a[..8]);
        let body = n - n % 8;
        let mut i = 8;
        while i < body {
            for j in 0..8 {
                r[j] += a[i + j];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        res
    } else {
        let half = n / 2;
        let half = half - half % 8;
        pairwise(&a[..half]) + pairwise(&a[half..])
    }
}

pub fn np_mean(a: &[f64]) -> f64 {
    np_sum(a) / a.len() as f64
}

pub fn py_mod(x: f64, m: f64) -> f64 {
    let r = x % m;
    if r != 0.0 && ((r < 0.0) != (m < 0.0)) { r + m } else if r == 0.0 { 0.0f64.copysign(m) } else { r }
}

fn np_less(a: f64, b: f64) -> bool {
    a < b || (b.is_nan() && !a.is_nan())
}

pub fn argsort_quick(v: &[f64]) -> Vec<usize> {
    let n = v.len();
    let mut ts: Vec<usize> = (0..n).collect();
    if n < 2 {
        return ts;
    }
    let (mut pl, mut pr) = (0usize, n - 1);
    let mut stack: Vec<(usize, usize, i64)> = vec![];
    let mut cdepth: i64 = ((usize::BITS - 1 - n.leading_zeros()) as i64) * 2;
    loop {
        if cdepth < 0 {
            let seg = &mut ts[pl..=pr];
            seg.sort_by(|&a, &b| v[a].partial_cmp(&v[b]).unwrap_or(std::cmp::Ordering::Equal));
        } else {
            while pr - pl > 15 {
                let pm = pl + ((pr - pl) >> 1);
                if np_less(v[ts[pm]], v[ts[pl]]) {
                    ts.swap(pm, pl);
                }
                if np_less(v[ts[pr]], v[ts[pm]]) {
                    ts.swap(pr, pm);
                }
                if np_less(v[ts[pm]], v[ts[pl]]) {
                    ts.swap(pm, pl);
                }
                let vp = v[ts[pm]];
                let mut pi = pl;
                let mut pj = pr - 1;
                ts.swap(pm, pj);
                loop {
                    pi += 1;
                    while np_less(v[ts[pi]], vp) {
                        pi += 1;
                    }
                    pj -= 1;
                    while np_less(vp, v[ts[pj]]) {
                        pj -= 1;
                    }
                    if pi >= pj {
                        break;
                    }
                    ts.swap(pi, pj);
                }
                let pk = pr - 1;
                ts.swap(pi, pk);
                cdepth -= 1;
                if pi - pl < pr - pi {
                    stack.push((pi + 1, pr, cdepth));
                    pr = pi - 1;
                } else {
                    stack.push((pl, pi - 1, cdepth));
                    pl = pi + 1;
                }
            }
            for pi in pl + 1..=pr {
                let vi = ts[pi];
                let vp = v[vi];
                let mut pj = pi;
                while pj > pl && np_less(vp, v[ts[pj - 1]]) {
                    ts[pj] = ts[pj - 1];
                    pj -= 1;
                }
                ts[pj] = vi;
            }
        }
        match stack.pop() {
            None => break,
            Some((l, r, d)) => {
                pl = l;
                pr = r;
                cdepth = d;
            }
        }
    }
    ts
}

pub fn argsort_stable(v: &[f64]) -> Vec<usize> {
    let mut ts: Vec<usize> = (0..v.len()).collect();
    ts.sort_by(|&a, &b| {
        if np_less(v[a], v[b]) {
            std::cmp::Ordering::Less
        } else if np_less(v[b], v[a]) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    ts
}

pub fn apply(t: &Aff, p: [f64; 2]) -> [f64; 2] {
    [p[0] * t[0][0] + p[1] * t[0][1] + t[0][2], p[0] * t[1][0] + p[1] * t[1][1] + t[1][2]]
}

pub fn det2(t: &Aff) -> f64 {
    t[0][0] * t[1][1] - t[0][1] * t[1][0]
}

pub fn angle_of(t: &Aff) -> f64 {
    let (a, b, c, d) = (t[0][0], t[0][1], t[1][0], t[1][1]);
    if a * d - b * c >= 0.0 {
        py_mod((c - b).atan2(a + d).to_degrees(), 360.0)
    } else {
        py_mod((c + b).atan2(a - d).to_degrees(), 360.0)
    }
}

pub fn scale_of(t: &Aff) -> f64 {
    det2(t).abs().sqrt()
}

pub fn lsq_sim(p: &[[f64; 2]], q: &[[f64; 2]]) -> Option<Aff> {
    let m = p.len();
    if m == 0 {
        return None;
    }
    let mean = |v: &[[f64; 2]], i: usize| {
        let mut s = 0.0;
        for x in v {
            s += x[i];
        }
        s / m as f64
    };
    let (pm, qm) = ([mean(p, 0), mean(p, 1)], [mean(q, 0), mean(q, 1)]);
    let pc: Vec<[f64; 2]> = p.iter().map(|v| [v[0] - pm[0], v[1] - pm[1]]).collect();
    let qc: Vec<[f64; 2]> = q.iter().map(|v| [v[0] - qm[0], v[1] - qm[1]]).collect();
    let sq: Vec<f64> = pc.iter().flat_map(|v| [v[0] * v[0], v[1] * v[1]]).collect();
    let den = np_sum(&sq);
    if den.is_nan() || den <= 0.0 {
        return None;
    }
    let dots: Vec<f64> = pc.iter().zip(&qc).map(|(a, b)| a[0] * b[0] + a[1] * b[1]).collect();
    let crs: Vec<f64> = pc.iter().zip(&qc).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).collect();
    let a = np_sum(&dots) / den;
    let b = np_sum(&crs) / den;
    Some([[a, -b, qm[0] - (a * pm[0] + (-b) * pm[1])], [b, a, qm[1] - (b * pm[0] + a * pm[1])]])
}

pub fn lsq_aff(p: &[[f64; 2]], q: &[[f64; 2]]) -> Aff {
    let m = p.len() as f64;
    let mut pm = [0.0; 2];
    let mut qm = [0.0; 2];
    for (a, b) in p.iter().zip(q) {
        pm[0] += a[0];
        pm[1] += a[1];
        qm[0] += b[0];
        qm[1] += b[1];
    }
    pm = [pm[0] / m, pm[1] / m];
    qm = [qm[0] / m, qm[1] / m];
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    let mut c = [[0.0; 2]; 2];
    for (a, b) in p.iter().zip(q) {
        let (x, y) = (a[0] - pm[0], a[1] - pm[1]);
        let (u, v) = (b[0] - qm[0], b[1] - qm[1]);
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        c[0][0] += x * u;
        c[0][1] += y * u;
        c[1][0] += x * v;
        c[1][1] += y * v;
    }
    let det = sxx * syy - sxy * sxy;
    if !(det.abs() > 1e-12 * (sxx * syy).abs().max(1e-300)) {
        return [[f64::NAN; 3]; 2];
    }
    let mut out = [[0.0; 3]; 2];
    for i in 0..2 {
        let a0 = (c[i][0] * syy - c[i][1] * sxy) / det;
        let a1 = (c[i][1] * sxx - c[i][0] * sxy) / det;
        out[i] = [a0, a1, qm[i] - (a0 * pm[0] + a1 * pm[1])];
    }
    out
}

pub fn sing2(t: &Aff) -> (f64, f64) {
    let e = (t[0][0] + t[1][1]) / 2.0;
    let f = (t[0][0] - t[1][1]) / 2.0;
    let g = (t[1][0] + t[0][1]) / 2.0;
    let h = (t[1][0] - t[0][1]) / 2.0;
    let (qq, rr) = (e.hypot(h), f.hypot(g));
    (qq + rr, (qq - rr).abs())
}

pub fn inv2(t: &Aff) -> Option<[[f64; 2]; 2]> {
    let d = det2(t);
    if d == 0.0 || !d.is_finite() {
        return None;
    }
    Some([[t[1][1] / d, -t[0][1] / d], [-t[1][0] / d, t[0][0] / d]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn np_sum_uses_pairwise_blocks() {
        let big = 9007199254740992.0;
        let a = [big, 0., 1., 1., 0., 0., 0., 0.];
        assert_eq!(np_sum(&a), big + 2.0);
        assert_eq!(np_sum(&a[..7]), big);
        assert_eq!(np_sum(&[]), 0.0);
        let long: Vec<f64> = (0..300).map(f64::from).collect();
        assert_eq!(np_sum(&long), 44850.0);
        assert_eq!(np_mean(&[1.0, 2.0, 6.0]), 3.0);
    }

    #[test]
    fn py_mod_is_python_modulo() {
        assert_eq!(py_mod(-10.0, 360.0), 350.0);
        assert_eq!(py_mod(370.0, 360.0), 10.0);
        assert_eq!(py_mod(0.0, 360.0), 0.0);
        assert_eq!(py_mod(-0.0, 360.0), 0.0);
        assert_eq!(py_mod(-1e-20, 360.0), 360.0, "파이썬 (-1e-20) % 360.0 도 360.0");
    }

    #[test]
    fn argsort_quick_matches_numpy_ties() {
        let v: Vec<f64> = [3., 1., 2., 2., 1., 0., 0., 3., 1., 2., 2., 1., 0., 0., 3., 3., 1., 2., 2., 1., 0., 0., 3., 1., 2., 2., 1., 0., 0., 3., 1., 1., 2., 0., 0., 0.].iter().map(|x: &f64| -x).collect();
        let want = [0, 29, 22, 7, 15, 14, 32, 25, 24, 18, 17, 9, 2, 3, 10, 11, 1, 31, 30, 26, 4, 23, 19, 16, 8, 5, 20, 6, 34, 27, 28, 13, 12, 33, 21, 35];
        assert_eq!(argsort_quick(&v), want);
        assert_eq!(argsort_quick(&[2.0, 1.0, 1.0, 0.0]), vec![3, 1, 2, 0]);
        assert_eq!(argsort_quick(&[]), Vec::<usize>::new());
    }

    #[test]
    fn argsort_stable_keeps_first_of_equal() {
        assert_eq!(argsort_stable(&[1.0, 0.0, 1.0, 0.0]), vec![1, 3, 0, 2]);
    }

    #[test]
    fn similarity_and_affine_fit_recover_a_turn() {
        let th: f64 = 30f64.to_radians();
        let t: Aff = [[1.02 * th.cos(), -1.02 * th.sin(), 50.0], [1.02 * th.sin(), 1.02 * th.cos(), -20.0]];
        let p = [[0.0, 0.0], [100.0, 0.0], [0.0, 80.0], [60.0, 70.0], [10.0, 5.0]];
        let q: Vec<[f64; 2]> = p.iter().map(|v| apply(&t, *v)).collect();
        for m in [lsq_sim(&p, &q).unwrap(), lsq_aff(&p, &q)] {
            for i in 0..2 {
                for j in 0..3 {
                    assert!((m[i][j] - t[i][j]).abs() < 1e-9, "{m:?}");
                }
            }
            assert!((angle_of(&m) - 30.0).abs() < 1e-9);
            assert!((scale_of(&m) - 1.02).abs() < 1e-12);
        }
        assert!(lsq_sim(&[[1.0, 1.0], [1.0, 1.0]], &[[0.0, 0.0], [2.0, 0.0]]).is_none());
        assert!(lsq_aff(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]], &[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]])[0][0].is_nan());
    }

    #[test]
    fn sing2_of_a_stretch() {
        let (a, b) = sing2(&[[2.0, 0.0, 0.0], [0.0, 0.5, 0.0]]);
        assert!((a - 2.0).abs() < 1e-12 && (b - 0.5).abs() < 1e-12);
        assert!((angle_of(&[[0.0, -1.0, 0.0], [1.0, 0.0, 0.0]]) - 90.0).abs() < 1e-12);
    }
}
