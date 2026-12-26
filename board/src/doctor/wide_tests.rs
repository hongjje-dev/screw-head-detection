//! 넓은 범위 맞춤(wide)의 시험.
//! 만들어 낸 나사 배치를 돌리고 키운 뒤 답이 맞는지 본다.
//! 다른 시험도 쓰는 도움 함수(turned, placed)가 있다.

use super::*;
use crate::face_match::num::apply;

pub(crate) fn turned(deg: f64, s: f64, dx: f64, dy: f64) -> Aff {
    let (sn, c) = deg.to_radians().sin_cos();
    [[s * c, -s * sn, dx], [s * sn, s * c, dy]]
}

pub(crate) fn placed(spots: &[[f64; 3]], t: &Aff) -> Vec<[f64; 4]> {
    let s = t_scale(t);
    spots
        .iter()
        .map(|p| {
            let q = apply(t, [p[0], p[1]]);
            [q[0], q[1], p[2] * s, 0.9]
        })
        .collect()
}

fn four() -> Vec<[f64; 3]> {
    vec![[200.0, 160.0, 28.0], [560.0, 150.0, 28.0], [420.0, 330.0, 28.0], [860.0, 560.0, 28.0]]
}

fn face_eight() -> Vec<[f64; 3]> {
    vec![[180.0, 140.0, 26.0], [500.0, 110.0, 26.0], [830.0, 170.0, 27.0], [300.0, 350.0, 26.0], [700.0, 390.0, 26.0], [160.0, 610.0, 28.0], [520.0, 640.0, 26.0], [860.0, 590.0, 28.0]]
}

fn same(n: usize) -> Vec<(usize, usize)> {
    (0..n).map(|k| (k, k)).collect()
}

fn on_circle(a: f64, b: f64) -> f64 {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
}

#[test]
fn size_guide_wide_is_none_without_enough_to_fit() {
    let spots = four();
    let dets = placed(&spots, &turned(0.0, 1.0, 0.0, 0.0));
    assert!(fit(&spots, &dets, 1024.0).is_some());
    assert_eq!(search(&spots[..2], &dets, 1024.0), None);
    assert_eq!(search(&spots[..1], &dets, 1024.0), None);
    assert_eq!(search(&[], &dets, 1024.0), None);
    assert_eq!(fit(&spots[..2], &dets, 1024.0), None);
    assert!(search(&spots[..3], &dets, 1024.0).is_some());
    assert_eq!(search(&spots, &[], 1024.0), None);
    assert_eq!(search(&spots, &dets[..1], 1024.0), None);
    let mut weak = dets.clone();
    for d in weak.iter_mut().skip(1) {
        d[3] = 0.14;
    }
    assert_eq!(search(&spots, &weak, 1024.0), None);
    weak[1][3] = 0.15;
    let w = search(&spots, &weak, 1024.0).unwrap();
    assert!(w.all() && w.pairs == same(4), "{w:?}");
    let mut nan = dets.clone();
    nan[3][3] = f64::NAN;
    let w = search(&spots, &nan, 1024.0).unwrap();
    assert_eq!((w.n, w.pairs.clone()), (3, vec![(0, 0), (1, 1), (2, 2)]), "{w:?}");
}

#[test]
fn size_guide_wide_stops_above_max_tries() {
    assert!(4 * 3 * 41 * 40 <= MAX_TRIES && 4 * 3 * 42 * 41 > MAX_TRIES);
    assert!(8 * 7 * 19 * 18 <= MAX_TRIES && 8 * 7 * 20 * 19 > MAX_TRIES);
    assert_eq!((tries(4, 41), tries(4, 42), tries(8, 19), tries(8, 20)), (19_680, 20_664, 19_152, 21_280));
    for n in MIN_SPOTS..=150 {
        for strong in 2..=300 {
            if tries(n, strong) > MAX_TRIES {
                assert!(passes(n, strong, strong) > MAX_WORK, "자리 {n}, 센 탐지 {strong}");
            }
        }
    }
    let spots = four();
    let mut dets = placed(&spots, &turned(0.0, 1.0, 0.0, 0.0));
    for k in 0..31 {
        dets.push([20.0 + 27.0 * k as f64, 700.0 + (k % 5) as f64 * 9.0, 1.0, 0.5]);
    }
    assert_eq!(dets.len(), 35);
    assert!(passes(4, 35, 35) <= MAX_WORK && passes(4, 36, 36) > MAX_WORK);
    let w = search(&spots, &dets, 1024.0).unwrap();
    assert!(w.all() && w.pairs == same(4), "{w:?}");
    assert!((w.fit.e - 1.0).abs() < 1e-9);
    dets.push([1000.0, 20.0, 1.0, 0.5]);
    assert_eq!(search(&spots, &dets, 1024.0), None);
    assert_eq!(fit(&spots, &dets, 1024.0), None);
    for k in 0..6 {
        dets.push([30.0 + 150.0 * k as f64, 40.0, 1.0, 0.5]);
    }
    assert_eq!(dets.len(), 42);
    assert!(tries(4, 42) > MAX_TRIES);
    assert_eq!(search(&spots, &dets, 1024.0), None);
}

#[test]
fn size_guide_wide_counts_tries_and_passes() {
    assert_eq!((tries(0, 5), tries(1, 5), tries(4, 0), tries(4, 1)), (0, 0, 0, 0));
    assert_eq!((tries(3, 2), tries(4, 2), tries(4, 16), tries(8, 16)), (12, 24, 2_880, 13_440));
    assert_eq!((passes(4, 16, 0), passes(4, 16, 16), passes(8, 16, 16)), (0, 184_320, 1_720_320));
    assert_eq!((passes(4, 35, 35), passes(4, 36, 36)), (1_999_200, 2_177_280));
    assert_eq!((passes(8, 16, 16), passes(8, 17, 17)), (1_720_320, 2_071_552));
    assert_eq!((passes(4, 12, 300), passes(4, 13, 300)), (1_900_800, 2_246_400));
    assert_eq!(tries(usize::MAX, 2), usize::MAX);
    assert_eq!(tries(4, usize::MAX), usize::MAX);
    assert_eq!(passes(4, 41, usize::MAX), usize::MAX);
    assert_eq!(passes(usize::MAX, usize::MAX, usize::MAX), usize::MAX);
}

#[test]
fn size_guide_wide_stops_above_max_work() {
    let spots = four();
    let mut dets = placed(&spots, &turned(0.0, 1.0, 0.0, 0.0));
    for k in 0..16 {
        dets.push([20.0 + 60.0 * k as f64, 700.0 + (k % 5) as f64 * 9.0, 1.0, 0.5]);
    }
    assert_eq!(tries(4, 20), 4_560);
    assert!(search(&spots, &dets, 1024.0).is_some_and(|w| w.all()));
    let mut k = 0;
    while dets.len() < 109 {
        dets.push([12.0 + 11.0 * k as f64, 20.0 + (k % 7) as f64 * 5.0, 1.0, 0.05]);
        k += 1;
    }
    assert!(passes(4, 20, 109) <= MAX_WORK && passes(4, 20, 110) > MAX_WORK);
    let w = search(&spots, &dets, 1024.0).unwrap();
    assert!(w.all() && w.pairs == same(4), "{w:?}");
    assert!((w.fit.e - 1.0).abs() < 1e-9);
    dets.push([1000.0, 60.0, 1.0, 0.05]);
    assert_eq!(search(&spots, &dets, 1024.0), None);
    assert_eq!(fit(&spots, &dets, 1024.0), None);
    dets[109][3] = 0.01;
    assert_eq!(search(&spots, &dets, 1024.0), None);
    dets.pop();
    assert!(fit(&spots, &dets, 1024.0).is_some());
    assert_eq!(crate::detect::MAX_DET, 300);
    assert!(passes(4, 12, 300) <= MAX_WORK && passes(4, 13, 300) > MAX_WORK);
    let mut full = placed(&spots, &turned(0.0, 1.0, 0.0, 0.0));
    for k in 0..8 {
        full.push([20.0 + 120.0 * k as f64, 700.0 + (k % 5) as f64 * 9.0, 1.0, 0.5]);
    }
    let mut k = 0;
    while full.len() < 300 {
        full.push([4.0 + 3.4 * k as f64, 20.0 + (k % 7) as f64 * 5.0, 1.0, 0.05]);
        k += 1;
    }
    let w = search(&spots, &full, 1024.0).unwrap();
    assert!(w.all() && w.pairs == same(4), "{w:?}");
    full[299][3] = 0.5;
    assert_eq!(search(&spots, &full, 1024.0), None);
}

#[test]
fn size_guide_wide_time_at_the_work_limit() {
    let spots = four();
    for (strong, all) in [(35usize, 35usize), (20, 109), (12, 300)] {
        assert!(strong <= all && tries(4, strong) <= MAX_TRIES && passes(4, strong, all) <= MAX_WORK);
        assert!(passes(4, strong, all + 1) > MAX_WORK || passes(4, strong + 1, all) > MAX_WORK);
        let mut seed = 12345u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        let dets: Vec<[f64; 4]> = (0..all).map(|k| [next() * 1024.0, next() * 768.0, 20.0, if k < strong { 0.5 } else { 0.05 }]).collect();
        let t0 = std::time::Instant::now();
        let got = search(&spots, &dets, 1024.0);
        println!("넓은 맞춤, 센 탐지 {strong} 개 + 탐지 {all} 개 (비교 {} 번까지): {:?}, 답 {}", passes(4, strong, all), t0.elapsed(), got.map_or("없음".to_string(), |w| format!("{}/{}", w.n, w.of)));
    }
}

#[test]
fn size_guide_wide_finds_the_layout_at_any_turn_inside_the_scale_window() {
    for spots in [four(), face_eight()] {
        let n = spots.len();
        for deg in [0.0, 90.0, 180.0, 270.0, 33.0] {
            for s in [0.61, 0.7, 1.0, 1.5, 1.59] {
                let dets = placed(&spots, &turned(deg, s, 40.0, -25.0));
                let w = search(&spots, &dets, 1024.0).unwrap_or_else(|| panic!("{n} 자리 {deg} 도 {s} 배"));
                assert!(w.all() && w.n == n && w.of == n, "{n} 자리 {deg} 도 {s} 배: {w:?}");
                assert_eq!(w.pairs, same(n), "{n} 자리 {deg} 도 {s} 배");
                assert!((w.fit.e - s).abs() < 1e-9 && on_circle(w.fit.angle, deg) < 1e-6 && w.fit.rms < 1e-6, "{n} 자리 {deg} 도 {s} 배: {:?}", w.fit);
                assert_eq!(fit(&spots, &dets, 1024.0), Some(w.fit));
            }
            for s in [0.55, 0.59, 1.61, 1.65] {
                let dets = placed(&spots, &turned(deg, s, 40.0, -25.0));
                assert_eq!(fit(&spots, &dets, 1024.0), None, "{n} 자리 {deg} 도 {s} 배");
                assert!(search(&spots, &dets, 1024.0).is_none_or(|w| w.n < n), "{n} 자리 {deg} 도 {s} 배");
            }
        }
    }
    let spots = four();
    let mut dets = placed(&spots, &turned(180.0, 0.88, 1000.0, 700.0));
    dets.reverse();
    let w = search(&spots, &dets, 1024.0).unwrap();
    assert_eq!(w.pairs, vec![(0, 3), (1, 2), (2, 1), (3, 0)]);
    assert!((w.fit.e - 0.88).abs() < 1e-9);
}

#[test]
fn size_guide_wide_never_pairs_a_weak_or_wrong_sized_detection() {
    let spots = four();
    let base = placed(&spots, &turned(0.0, 0.9, 10.0, 5.0));
    let three = vec![(0, 0), (1, 1), (2, 2)];
    for (conf, paired) in [(0.02, false), (0.0299, false), (0.03, true), (0.14, true)] {
        let mut dets = base.clone();
        dets[3][3] = conf;
        let w = search(&spots, &dets, 1024.0).unwrap();
        assert_eq!(w.all(), paired, "{conf}: {w:?}");
        assert_eq!(w.pairs, if paired { same(4) } else { three.clone() }, "{conf}");
        assert_eq!(fit(&spots, &dets, 1024.0).is_some(), paired, "{conf}");
    }
    for (ratio, paired) in [(0.40, false), (0.44, false), (0.46, true), (1.0, true), (1.59, true), (1.61, false), (1.70, false)] {
        let mut dets = base.clone();
        dets[3][2] = spots[3][2] * 0.9 * ratio;
        let w = search(&spots, &dets, 1024.0).unwrap();
        assert_eq!(w.all(), paired, "{ratio}: {w:?}");
        assert_eq!((w.n, w.of), (if paired { 4 } else { 3 }, 4), "{ratio}");
        assert_eq!(fit(&spots, &dets, 1024.0).is_some(), paired, "{ratio}");
    }
    let w = search(&spots, &base[..3], 1024.0).unwrap();
    assert_eq!((w.n, w.of, w.all()), (3, 4, false));
    assert_eq!(w.pairs, three);
    assert!((w.fit.e - 0.9).abs() < 1e-9 && w.fit.n == 3);
    assert_eq!(fit(&spots, &base[..3], 1024.0), None);
    let mut far = base.clone();
    far[3][0] += 150.0;
    let w = search(&spots, &far, 1024.0).unwrap();
    assert_eq!((w.n, w.pairs.clone()), (3, three.clone()), "{w:?}");
    assert_eq!(fit(&spots, &far, 1024.0), None);
    let mut near = base.clone();
    near[3][0] += 5.0;
    let w = search(&spots, &near, 1024.0).unwrap();
    assert!(w.all() && w.fit.rms > 0.5 && w.fit.rms < 5.0 && (w.fit.e - 0.9).abs() < 0.02, "{w:?}");
}

#[test]
fn size_guide_wide_duplicate_spots_do_not_panic() {
    let mut spots = four();
    spots.push(spots[1]);
    let dets = placed(&four(), &turned(0.0, 1.0, 0.0, 0.0));
    let w = search(&spots, &dets, 1024.0).unwrap();
    assert_eq!((w.n, w.of, w.all()), (4, 5, false), "{w:?}");
    assert_eq!(w.pairs, same(4));
    assert_eq!(fit(&spots, &dets, 1024.0), None);
    let dot = vec![[100.0, 100.0, 20.0]; 4];
    assert_eq!(search(&dot, &dets, 1024.0), None);
    let mut zero = four();
    zero[0][2] = 0.0;
    let w = search(&zero, &dets, 1024.0).unwrap();
    assert_eq!(w.pairs, vec![(1, 1), (2, 2), (3, 3)]);
    let mut nan = four();
    nan[2] = [f64::NAN, f64::NAN, 20.0];
    assert!(search(&nan, &dets, 1024.0).is_none_or(|w| !w.all()));
    let mut bad = dets.clone();
    bad[0] = [f64::NAN, f64::INFINITY, 20.0, 0.9];
    assert!(search(&four(), &bad, 1024.0).is_none_or(|w| !w.all()));
    let _ = search(&four(), &dets, f64::NAN);
    let _ = search(&four(), &dets, 0.0);
}

#[test]
fn size_guide_wide_seed_puts_two_spots_on_two_detections() {
    let spots = four();
    for (deg, s) in [(0.0, 1.0), (90.0, 0.7), (201.0, 1.4)] {
        let t = turned(deg, s, 33.0, -8.0);
        let dets = placed(&spots, &t);
        let seed = seed_t(&spots[0], &spots[3], &dets[0], &dets[3]);
        for r in 0..2 {
            for c in 0..3 {
                assert!((seed[r][c] - t[r][c]).abs() < 1e-9, "{deg} {s}: {seed:?} {t:?}");
            }
        }
        assert!((t_scale(&seed) - s).abs() < 1e-12);
        let pr = inliers(&spots, &dets, &seed, SEED_TOL, 0.0);
        assert_eq!(pr.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), same(4));
        assert!(dist_sum(&pr) < 1e-9);
    }
    assert_eq!(dist_sum(&[]), 0.0);
    assert_eq!(dist_sum(&[(0, 0, 1.5), (1, 1, 2.25)]), 3.75);
}

#[test]
fn size_guide_wide_inliers_take_the_nearest_unused_detection() {
    let id: Aff = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let spots = [[100.0, 100.0, 20.0], [110.0, 100.0, 20.0]];
    let dets = [[104.0, 100.0, 20.0, 0.9], [118.0, 100.0, 20.0, 0.9], [96.0, 100.0, 20.0, 0.9]];
    let pr = inliers(&spots, &dets, &id, 1.0, 0.0);
    assert_eq!(pr, vec![(0, 0, 4.0), (1, 1, 8.0)]);
    let one = [[100.0, 100.0, 20.0]];
    let at = |d: f64| [[100.0 + d, 100.0, 20.0, 0.9]];
    assert_eq!(inliers(&one, &at(12.0), &id, 0.6, 0.0).len(), 1);
    assert_eq!(inliers(&one, &at(12.5), &id, 0.6, 0.0).len(), 0);
    assert_eq!(inliers(&one, &at(22.0), &id, 0.6, 10.24).len(), 1);
    assert_eq!(inliers(&one, &at(22.5), &id, 0.6, 10.24).len(), 0);
    let twice: Aff = [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0]];
    assert_eq!(inliers(&one, &[[223.0, 200.0, 40.0, 0.9]], &twice, 0.6, 0.0).len(), 1);
    assert_eq!(inliers(&one, &[[225.0, 200.0, 40.0, 0.9]], &twice, 0.6, 0.0).len(), 0);
    assert_eq!(inliers(&one, &[[200.0, 200.0, 17.0, 0.9]], &twice, 0.6, 0.0).len(), 0);
    assert_eq!(inliers(&one, &[[200.0, 200.0, 18.0, 0.9]], &twice, 0.6, 0.0).len(), 1);
    assert_eq!(inliers(&one, &[[200.0, 200.0, 64.0, 0.9]], &twice, 0.6, 0.0).len(), 1);
    assert_eq!(inliers(&one, &[[200.0, 200.0, 65.0, 0.9]], &twice, 0.6, 0.0).len(), 0);
    let flat: Aff = [[0.0, 0.0, 100.0], [0.0, 0.0, 100.0]];
    assert_eq!(inliers(&one, &at(0.0), &flat, 1.0, 5.0).len(), 0);
}

#[test]
fn size_guide_wide_hypot_is_pythons_to_the_last_bit() {
    let mut differ = 0;
    for (a, b, bits) in [
        (-789.485703, 547.403274, 0x408e0592b40a8b7e_u64),
        (208.709908, -720.7912409259814, 0x40877332c2f474bf_u64),
        (494.77, -762.23, 0x408c65d8f85d719d_u64),
        (-603.97, 340.5963475602837, 0x4085ab18b9add844_u64),
        (-397.599321, 4.7528824268962, 0x4078da0b2c5a43d8_u64),
        (204.4102470103785, -411.3, 0x407cb4b562dfdec9_u64),
        (-128.47, 244.664957, 0x4071457d2383fb6d_u64),
        (255.8144458145582, -711.845339, 0x4087a3537f4df39c_u64),
        (-786.83, -628.79, 0x408f79b483af29cb_u64),
        (-163.57, -766.833014, 0x408880ac6b8e8807_u64),
        (547.652263, -552.5471876208005, 0x40884fbac2cfabc5_u64),
        (-430.1399761994437, -657.1855232749604, 0x40888b817e0e7a99_u64),
    ] {
        let h: f64 = py_hypot(a, b);
        assert_eq!(h.to_bits(), bits, "{a} {b}: {h}");
        assert_eq!(py_hypot(b, a).to_bits(), bits, "{b} {a}");
        assert!((h - f64::hypot(a, b)).abs() <= h * 4.0 * f64::EPSILON, "{a} {b}");
        differ += usize::from(h != f64::hypot(a, b));
    }
    assert!(differ >= 1, "{differ}");
    assert_eq!(py_hypot(3.0, 4.0), 5.0);
    assert_eq!(py_hypot(-4.0, 0.0), 4.0);
    assert_eq!(py_hypot(0.0, -8.0), 8.0);
    assert_eq!(py_hypot(0.0, 0.0), 0.0);
    assert_eq!(py_hypot(-0.0, 0.0).to_bits(), 0.0f64.to_bits());
    assert_eq!(py_hypot(f64::INFINITY, 1.0), f64::INFINITY);
    assert_eq!(py_hypot(1.0, f64::NEG_INFINITY), f64::INFINITY);
    assert_eq!(py_hypot(f64::NAN, f64::INFINITY), f64::INFINITY);
    assert!(py_hypot(f64::NAN, 1.0).is_nan() && py_hypot(1.0, f64::NAN).is_nan() && py_hypot(f64::NAN, f64::NAN).is_nan());
    assert_eq!(py_hypot(1e200, 1e200), 1e200 * 2.0f64.sqrt());
    assert!(py_hypot(1e-200, 1e-200) > 1.4e-200);
}

#[test]
fn size_guide_wide_sim_fit_gives_scale_angle_and_centres() {
    let p: Vec<[f64; 2]> = four().iter().map(|s| [s[0], s[1]]).collect();
    for (deg, s) in [(0.0, 1.0), (87.7, 0.9887), (180.0, 0.6), (269.5, 1.6), (359.0, 1.1)] {
        let t = turned(deg, s, 12.0, 34.0);
        let q: Vec<[f64; 2]> = p.iter().map(|x| apply(&t, *x)).collect();
        let (e, ang, c) = sim_fit(&p, &q).unwrap();
        assert!((e - s).abs() < 1e-12 && on_circle(ang, deg) < 1e-9 && (0.0..=360.0).contains(&ang), "{deg} {s}: {e} {ang}");
        assert!((c[0] - 510.0).abs() < 1e-12 && (c[1] - 300.0).abs() < 1e-12, "{c:?}");
        let qc = apply(&t, [510.0, 300.0]);
        assert!((c[2] - qc[0]).abs() < 1e-9 && (c[3] - qc[1]).abs() < 1e-9);
    }
    assert_eq!(sim_fit(&[[5.0, 5.0], [5.0, 5.0]], &[[1.0, 2.0], [3.0, 4.0]]), None);
    assert_eq!(sim_fit(&[[f64::NAN, 5.0], [5.0, 5.0]], &[[1.0, 2.0], [3.0, 4.0]]), None);
}

#[test]
fn size_guide_wide_fit_t_uses_affine_only_inside_the_axis_ratio() {
    let spots = face_eight();
    let pr = |n: usize| -> Vec<Pair> { (0..n).map(|k| (k, k, 0.0)).collect() };
    let stretched = |k: f64| -> Vec<[f64; 4]> { spots.iter().map(|p| [k * p[0] + 7.0, p[1] - 3.0, p[2], 0.9]).collect() };
    let is_sim = |t: &Aff| (t[0][0] - t[1][1]).abs() < 1e-12 && (t[0][1] + t[1][0]).abs() < 1e-12;
    let d = stretched(1.30);
    let t = fit_t(&spots, &d, &pr(8)).unwrap();
    assert!((t[0][0] - 1.30).abs() < 1e-9 && (t[1][1] - 1.0).abs() < 1e-9 && t[0][1].abs() < 1e-9 && t[1][0].abs() < 1e-9, "{t:?}");
    assert!((t[0][2] - 7.0).abs() < 1e-6 && (t[1][2] + 3.0).abs() < 1e-6, "{t:?}");
    assert!(!is_sim(&t));
    assert!(!is_sim(&fit_t(&spots, &stretched(1.39), &pr(8)).unwrap()));
    let t = fit_t(&spots, &stretched(1.41), &pr(8)).unwrap();
    assert!(is_sim(&t), "{t:?}");
    let t = fit_t(&spots, &stretched(1.50), &pr(8)).unwrap();
    assert!(is_sim(&t), "{t:?}");
    assert!(t_scale(&t) > 1.0 && t_scale(&t) < 1.5, "{}", t_scale(&t));
    let t = fit_t(&spots, &stretched(1.30), &pr(4)).unwrap();
    assert!(is_sim(&t), "{t:?}");
    assert!(!is_sim(&fit_t(&spots, &stretched(1.30), &pr(5)).unwrap()));
    let line: Vec<[f64; 3]> = (0..5).map(|k| [100.0 + 50.0 * k as f64, 200.0, 20.0]).collect();
    let dl: Vec<[f64; 4]> = line.iter().map(|p| [p[0] + 4.0, p[1] + 9.0, 20.0, 0.9]).collect();
    let t = fit_t(&line, &dl, &pr(5)).unwrap();
    assert!(is_sim(&t) && (t_scale(&t) - 1.0).abs() < 1e-9 && (t[0][2] - 4.0).abs() < 1e-6 && (t[1][2] - 9.0).abs() < 1e-6, "{t:?}");
    let dot = vec![[5.0, 5.0, 20.0]; 5];
    assert_eq!(fit_t(&dot, &dl, &pr(5)), None);
    assert_eq!(fit_t(&dot, &dl, &pr(2)), None);
    let w = search(&spots, &stretched(1.30), 1024.0).unwrap();
    assert!(w.n >= 5, "{w:?}");
}

#[test]
fn size_guide_wide_constants_are_fixed() {
    assert_eq!((S_LO, S_HI, STRONG, WEAK, R_LO, R_HI), (0.60, 1.60, 0.15, 0.03, 0.45, 1.6));
    assert_eq!((SEED_TOL, MID_TOL, TOL, SLACK_W), (1.8, 1.0, 0.6, 0.01));
    assert_eq!((TOP, AFF_MIN, AFF_AXIS, MIN_SPOTS, MAX_TRIES), (60, 5, 1.40, 3, 20_000));
    assert_eq!(MAX_WORK, 2_000_000);
    assert_eq!(SLACK_W * 1024.0, 10.24);
}
