//! penline 이 쓰는 수 계산.
//! 32비트 합과 중앙값, 0~1 경사 함수(ramp, band), 각도를 -90~90도로 접기,
//! 히스토그램 백분위, 정렬된 배열에서 자리 찾기.
//! sum32 는 NumPy(BSD-3-Clause)의 더하는 차례를 옮긴 것이다 (THIRD_PARTY.md).

use crate::angle::py;

pub fn sum32(a: &[f32]) -> f32 {
    let n = a.len();
    if n < 8 {
        a.iter().fold(0.0, |s, x| s + x)
    } else if n <= 128 {
        let m = n - n % 8;
        let mut r = [0.0f32; 8];
        r.copy_from_slice(&a[..8]);
        for c in a[8..m].chunks_exact(8) {
            for (ri, x) in r.iter_mut().zip(c) {
                *ri += x;
            }
        }
        let res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        a[m..].iter().fold(res, |s, x| s + x)
    } else {
        let n2 = n / 2;
        let n2 = n2 - n2 % 8;
        sum32(&a[..n2]) + sum32(&a[n2..])
    }
}

pub fn median32(v: &mut [f32]) -> Option<f32> {
    let n = v.len();
    if n == 0 {
        return None;
    }
    let (lo, mid, _) = v.select_nth_unstable_by(n / 2, f32::total_cmp);
    let mid = *mid;
    if n % 2 == 1 {
        return Some(mid);
    }
    let below = lo.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    Some((below + mid) / 2.0)
}

pub fn ramp(v: f64, lo: f64, hi: f64) -> f64 {
    if hi <= lo {
        return if v >= hi { 1.0 } else { 0.0 };
    }
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

pub fn ramp32(v: f32, lo: f64, hi: f64) -> f32 {
    if hi <= lo {
        return if v >= hi as f32 { 1.0 } else { 0.0 };
    }
    ((v - lo as f32) / ((hi - lo) as f32)).clamp(0.0, 1.0)
}

pub fn band32(d: f32, lo: f64, hi: f64, ramp: f64) -> f32 {
    ramp32(d, lo, lo + ramp).min(1.0 - ramp32(d, hi - ramp, hi))
}

pub fn fold(a: f64) -> f64 {
    py::fmod(a + 90.0, 180.0) - 90.0
}

pub fn percentiles(hist: &[u32; 256], qs: &[f64]) -> Vec<f64> {
    let mut cum = [0u64; 256];
    let mut s = 0u64;
    for (c, h) in cum.iter_mut().zip(hist) {
        s += *h as u64;
        *c = s;
    }
    let n = s as f64;
    qs.iter().map(|q| cum.partition_point(|&c| (c as f64) < q * (n - 1.0) + 1.0) as f64).collect()
}

pub fn hist_bin(v: f32) -> usize {
    (v + 0.5).clamp(0.0, 255.0) as usize
}

pub fn search_left(a: &[f32], v: f64) -> usize {
    a.partition_point(|&x| (x as f64) < v)
}

pub fn search_right(a: &[f32], v: f64) -> usize {
    a.partition_point(|&x| (x as f64) <= v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sum32_follows_numpy_pairwise_order() {
        let a = vec![0.1f32; 1000];
        assert_eq!(sum32(&a), 100.000015);
        assert_eq!(a.iter().fold(0.0f32, |s, x| s + x), 99.99905);
        assert_eq!(sum32(&a[..7]), 0.70000005);
        assert_eq!(sum32(&a[..130]), 13.000001);
        assert_eq!(sum32(&[]), 0.0);
    }

    #[test]
    fn median32_odd_even_empty() {
        assert_eq!(median32(&mut [3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median32(&mut [4.0, 1.0, 2.0, 3.5]), Some(2.75));
        assert_eq!(median32(&mut [5.0]), Some(5.0));
        assert_eq!(median32(&mut []), None);
    }

    #[test]
    fn ramp_is_linear_between_and_steps_when_degenerate() {
        assert_eq!((ramp(0.0, 1.0, 3.0), ramp(2.0, 1.0, 3.0), ramp(9.0, 1.0, 3.0)), (0.0, 0.5, 1.0));
        assert_eq!((ramp(0.9, 1.0, 1.0), ramp(1.0, 1.0, 1.0)), (0.0, 1.0));
        assert_eq!((ramp32(2.0, 1.0, 3.0), ramp32(-1.0, 1.0, 3.0), ramp32(1.0, 2.0, 1.0)), (0.5, 0.0, 1.0));
    }

    #[test]
    fn band32_fades_at_both_ends() {
        let b = |d: f32| band32(d, 1.0, 2.0, 0.5);
        assert_eq!((b(0.9), b(1.0), b(1.25), b(1.5), b(1.75), b(2.0), b(2.1)), (0.0, 0.0, 0.5, 1.0, 0.5, 0.0, 0.0));
    }

    #[test]
    fn fold_keeps_minus90_to_90() {
        assert_eq!((fold(0.0), fold(90.0), fold(-90.0), fold(100.0), fold(-100.0), fold(270.0)), (0.0, -90.0, -90.0, -80.0, 80.0, -90.0));
    }

    #[test]
    fn percentiles_from_histogram_like_python() {
        let mut h = [0u32; 256];
        for v in [0.0f32, 1.0, 2.0, 3.0, 10.0] {
            h[hist_bin(v)] += 1;
        }
        assert_eq!(percentiles(&h, &[0.5, 0.99]), vec![2.0, 10.0]);
        assert_eq!(percentiles(&[0; 256], &[0.5]), vec![256.0]);
        assert_eq!((hist_bin(-3.0), hist_bin(0.49), hist_bin(0.5), hist_bin(254.6), hist_bin(300.0)), (0, 0, 1, 255, 255));
    }

    #[test]
    fn search_compares_in_float64() {
        let a = [0.1f32, 0.5];
        assert_eq!((search_left(&a, 0.1), search_right(&a, 0.1), search_left(&a, 0.5), search_right(&a, 0.5), search_left(&a, 9.0)), (0, 0, 1, 2, 2));
    }
}
