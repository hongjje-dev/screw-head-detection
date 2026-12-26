//! 크기 안내 틀의 좌표를 셈한다.
//! 입력: 안내 상자와 크기 맞춤. 출력: 지금 틀과 목표 틀의 네 꼭짓점, 모서리 꺾쇠의 선.

use super::SCALE_MIN;
use super::scale::Fit;
use crate::face_match::num::{Aff, apply};

pub type Quad = [[f64; 2]; 4];

pub const ARM: f64 = 62.0;

pub fn corners(b: &[f64; 4], k: f64) -> Quad {
    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let at = |x: f64, y: f64| [cx + k * (x - cx), cy + k * (y - cy)];
    [at(b[0], b[1]), at(b[2], b[1]), at(b[2], b[3]), at(b[0], b[3])]
}

pub fn carried(b: &[f64; 4], t: &Aff) -> Quad {
    corners(b, 1.0).map(|p| apply(t, p))
}

pub fn target(b: &[f64; 4], t: &Aff, e: f64, target: f64) -> Quad {
    if !(e > SCALE_MIN) {
        return carried(b, t);
    }
    corners(b, target / e).map(|p| apply(t, p))
}

pub fn no_fit(b: &[f64; 4], target: f64) -> Quad {
    corners(b, target)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frames {
    pub live: Option<Quad>,
    pub goal: Quad,
}

pub fn frames(b: &[f64; 4], fit: Option<&Fit>, target: f64) -> Frames {
    match fit {
        Some(f) => Frames { live: Some(carried(b, &f.t)), goal: self::target(b, &f.t, f.e, target) },
        None => Frames { live: None, goal: no_fit(b, target) },
    }
}

pub fn brackets(q: &Quad, arm: f64) -> [[[f64; 2]; 3]; 4] {
    let end = |p: [f64; 2], to: [f64; 2]| {
        let (dx, dy) = (to[0] - p[0], to[1] - p[1]);
        let len = dx.hypot(dy);
        if !(len > 0.0 && len.is_finite() && arm > 0.0 && arm.is_finite()) {
            return p;
        }
        let l = arm.min(len / 2.0);
        [p[0] + dx / len * l, p[1] + dy / len * l]
    };
    std::array::from_fn(|i| [end(q[i], q[(i + 3) % 4]), q[i], end(q[i], q[(i + 1) % 4])])
}

#[cfg(test)]
mod tests {
    use super::super::wide::tests::turned;
    use super::*;

    const BOX: [f64; 4] = [112.0, 84.0, 912.0, 684.0];
    const ID: Aff = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

    fn close(a: &Quad, b: &Quad, tol: f64) -> bool {
        a.iter().zip(b).all(|(p, q)| (p[0] - q[0]).abs() <= tol && (p[1] - q[1]).abs() <= tol)
    }

    fn centre(q: &Quad) -> [f64; 2] {
        [q.iter().map(|p| p[0]).sum::<f64>() / 4.0, q.iter().map(|p| p[1]).sum::<f64>() / 4.0]
    }

    fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }

    fn dir(a: [f64; 2], b: [f64; 2]) -> f64 {
        (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees()
    }

    fn fit_of(t: Aff, e: f64) -> Fit {
        Fit { e, angle: 0.0, rms: 0.0, n: 4, t }
    }

    #[test]
    fn size_guide_corners_are_the_box_scaled_about_its_centre() {
        assert_eq!(corners(&BOX, 1.0), [[112.0, 84.0], [912.0, 84.0], [912.0, 684.0], [112.0, 684.0]]);
        let h = corners(&BOX, 0.5);
        assert_eq!(h, [[312.0, 234.0], [712.0, 234.0], [712.0, 534.0], [312.0, 534.0]]);
        assert_eq!(centre(&h), [512.0, 384.0]);
        let d = corners(&BOX, 2.0);
        assert_eq!(d, [[-288.0, -216.0], [1312.0, -216.0], [1312.0, 984.0], [-288.0, 984.0]]);
        assert_eq!(corners(&BOX, 0.0), [[512.0, 384.0]; 4]);
        for k in [0.6, 0.98, 1.0, 1.3] {
            let q = corners(&BOX, k);
            assert!((dist(q[0], q[1]) - 800.0 * k).abs() < 1e-9 && (dist(q[1], q[2]) - 600.0 * k).abs() < 1e-9, "{k}");
            assert!(close(&[centre(&q); 4], &[[512.0, 384.0]; 4], 1e-9), "{k}");
        }
    }

    #[test]
    fn size_guide_carried_follows_the_fit() {
        assert_eq!(carried(&BOX, &ID), corners(&BOX, 1.0));
        let shift: Aff = [[1.0, 0.0, 30.0], [0.0, 1.0, -12.0]];
        assert_eq!(carried(&BOX, &shift), [[142.0, 72.0], [942.0, 72.0], [942.0, 672.0], [142.0, 672.0]]);
        let quarter: Aff = [[0.0, -1.0, 700.0], [1.0, 0.0, 0.0]];
        assert_eq!(carried(&BOX, &quarter), [[616.0, 112.0], [616.0, 912.0], [16.0, 912.0], [16.0, 112.0]]);
        let half: Aff = [[0.5, 0.0, 100.0], [0.0, 0.5, 200.0]];
        assert_eq!(carried(&BOX, &half), [[156.0, 242.0], [556.0, 242.0], [556.0, 542.0], [156.0, 542.0]]);
    }

    #[test]
    fn size_guide_target_spreads_from_the_centre_by_target_over_e() {
        for deg in [0.0, 90.0, 180.0, 270.0, 33.0] {
            for e in [0.70, 0.88, 0.98, 1.10, 1.30] {
                let t = turned(deg, e, 40.0, -25.0);
                let live = carried(&BOX, &t);
                assert!(close(&target(&BOX, &t, e, e), &live, 1e-9), "{deg} {e}");
                let goal = target(&BOX, &t, e, 0.98);
                let (c, g) = (centre(&live), centre(&goal));
                assert!(dist(c, g) < 1e-9, "{deg} {e}");
                for k in 0..4 {
                    let (a, b) = (k, (k + 1) % 4);
                    let ratio = dist(goal[a], goal[b]) / dist(live[a], live[b]);
                    assert!((ratio - 0.98 / e).abs() < 1e-9, "{deg} {e}: {ratio}");
                    let turn = (dir(goal[a], goal[b]) - dir(live[a], live[b]) + 180.0).rem_euclid(360.0) - 180.0;
                    assert!(turn.abs() < 1e-9, "{deg} {e}: {turn}");
                }
                assert!((dist(goal[0], goal[1]) - 800.0 * 0.98).abs() < 1e-9 && (dist(goal[1], goal[2]) - 600.0 * 0.98).abs() < 1e-9, "{deg} {e}");
                assert_eq!(dist(goal[0], goal[2]) > dist(live[0], live[2]), e < 0.98, "{deg} {e}");
            }
        }
        let t = turned(10.0, 1.0, 0.0, 0.0);
        for e in [0.0, SCALE_MIN, -1.0, f64::NAN] {
            assert_eq!(target(&BOX, &t, e, 0.98), carried(&BOX, &t), "{e}");
        }
    }

    #[test]
    fn size_guide_frames_without_a_fit_sit_at_the_registered_place() {
        assert_eq!(no_fit(&BOX, 0.98), corners(&BOX, 0.98));
        let f = frames(&BOX, None, 0.98);
        assert_eq!(f.live, None);
        assert_eq!(f.goal, corners(&BOX, 0.98));
        assert!(close(&f.goal, &[[120.0, 90.0], [904.0, 90.0], [904.0, 678.0], [120.0, 678.0]], 1e-9), "{:?}", f.goal);
        let t = turned(180.0, 0.9, 1000.0, 700.0);
        let f = frames(&BOX, Some(&fit_of(t, 0.9)), 0.98);
        assert_eq!(f.live, Some(carried(&BOX, &t)));
        assert_eq!(f.goal, target(&BOX, &t, 0.9, 0.98));
        let live = f.live.unwrap();
        assert!(live[0][0] > live[1][0] && live[0][1] > live[3][1], "{live:?}");
    }

    #[test]
    fn size_guide_brackets_have_arms_along_the_sides() {
        let q = corners(&BOX, 1.0);
        let b = brackets(&q, ARM);
        assert_eq!(b[0], [[112.0, 146.0], [112.0, 84.0], [174.0, 84.0]]);
        assert_eq!(b[1], [[850.0, 84.0], [912.0, 84.0], [912.0, 146.0]]);
        assert_eq!(b[2], [[912.0, 622.0], [912.0, 684.0], [850.0, 684.0]]);
        assert_eq!(b[3], [[174.0, 684.0], [112.0, 684.0], [112.0, 622.0]]);
        for deg in [0.0, 90.0, 180.0, 270.0, 17.0] {
            let t = turned(deg, 0.9, 30.0, 20.0);
            let q = carried(&BOX, &t);
            let b = brackets(&q, ARM);
            for i in 0..4 {
                assert_eq!(b[i][1], q[i], "{deg} {i}");
                let (pa, pb) = (q[(i + 3) % 4], q[(i + 1) % 4]);
                for (end, to) in [(b[i][0], pa), (b[i][2], pb)] {
                    assert!((dist(end, q[i]) - ARM).abs() < 1e-9, "{deg} {i}");
                    assert!((dist(q[i], end) + dist(end, to) - dist(q[i], to)).abs() < 1e-9, "{deg} {i}");
                }
                let (u, v) = ([b[i][0][0] - q[i][0], b[i][0][1] - q[i][1]], [b[i][2][0] - q[i][0], b[i][2][1] - q[i][1]]);
                assert!((u[0] * v[0] + u[1] * v[1]).abs() < 1e-6, "{deg} {i}: 직각");
            }
        }
    }

    #[test]
    fn size_guide_bracket_arms_are_clamped_to_half_the_side() {
        let q = corners(&[0.0, 0.0, 100.0, 40.0], 1.0);
        let b = brackets(&q, ARM);
        assert_eq!(b[0], [[0.0, 20.0], [0.0, 0.0], [50.0, 0.0]]);
        assert_eq!(b[1], [[50.0, 0.0], [100.0, 0.0], [100.0, 20.0]]);
        assert_eq!(b[2], [[100.0, 20.0], [100.0, 40.0], [50.0, 40.0]]);
        assert_eq!(b[3], [[50.0, 40.0], [0.0, 40.0], [0.0, 20.0]]);
        for arm in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            let b = brackets(&q, arm);
            for i in 0..4 {
                assert_eq!(b[i], [q[i]; 3], "{arm}");
            }
        }
        let dot = [[5.0, 5.0]; 4];
        assert_eq!(brackets(&dot, ARM), [[[5.0, 5.0]; 3]; 4]);
        let nan = [[f64::NAN, 0.0]; 4];
        let b = brackets(&nan, ARM);
        assert!(b[0][1][0].is_nan());
    }
}
