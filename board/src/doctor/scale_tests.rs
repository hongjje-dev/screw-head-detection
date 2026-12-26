//! scale 의 시험. 만들어 낸 점을 쓴다.
//! 맞출 수 없는 입력, 돌리고 옮겨도 같은 크기 비, 목표 자리 좌표, 중앙값을 본다.

use super::*;
use crate::model::Det;

fn mk(kind: MarkKind, x: f64, y: f64) -> Mark {
    Mark { kind, det: Det { x, y, r: 10.0, conf: 0.9 } }
}

fn moved(p: &[[f64; 3]], th: f64, s: f64, dx: f64, dy: f64) -> Vec<Option<(f64, f64)>> {
    let (sn, c) = th.to_radians().sin_cos();
    p.iter().map(|q| Some((s * (c * q[0] - sn * q[1]) + dx, s * (sn * q[0] + c * q[1]) + dy))).collect()
}

#[test]
fn fit_is_none_when_it_cannot_be_fitted() {
    let spots = [[100.0, 100.0, 10.0], [300.0, 100.0, 10.0], [200.0, 400.0, 10.0]];
    assert_eq!(fit(&[], &[]), None);
    assert_eq!(fit(&spots, &[None, None, None]), None);
    assert_eq!(fit(&spots, &[Some((1.0, 2.0)), None, None]), None, "하나");
    assert_eq!(fit(&spots[..1], &[Some((1.0, 2.0))]), None);
    assert_eq!(fit(&spots, &[Some((100.0, 100.0)), Some((300.0, 100.0))]), None);
    assert_eq!(fit(&spots[..2], &[Some((100.0, 100.0)), Some((300.0, 100.0)), Some((200.0, 400.0))]), None);
    let same = [[5.0, 5.0, 1.0]; 3];
    assert_eq!(fit(&same, &[Some((1.0, 1.0)), Some((2.0, 2.0)), Some((3.0, 5.0))]), None);
    assert_eq!(fit(&spots, &[Some((0.1, 0.1)); 3]), None);
    assert_eq!(fit(&spots, &[Some((7.0, 7.0)); 3]), None);
    assert_eq!(fit(&spots, &[Some((f64::NAN, 1.0)), Some((2.0, 2.0)), Some((3.0, 5.0))]), None);
    assert_eq!(fit(&spots, &[Some((f64::INFINITY, 1.0)), Some((2.0, 2.0)), Some((3.0, 5.0))]), None);
}

#[test]
fn two_points_give_the_exact_distance_ratio() {
    let spots = [[330.0, 380.0, 30.0], [690.0, 400.0, 30.0]];
    let seen = [Some((120.0, 80.5)), Some((417.25, 300.0))];
    let m = fit(&spots, &seen).unwrap();
    let want = (417.25f64 - 120.0).hypot(300.0 - 80.5) / (690.0f64 - 330.0).hypot(400.0 - 380.0);
    assert!((m.e - want).abs() < 1e-12, "{} {want}", m.e);
    assert_eq!(m.n, 2);
    assert!(m.rms < 1e-9, "{}", m.rms);
    let spots3 = [spots[0], [1.0, 2.0, 3.0], spots[1]];
    let m3 = fit(&spots3, &[seen[0], None, seen[1]]).unwrap();
    assert!((m3.e - want).abs() < 1e-12);
    assert_eq!(m3.n, 2);
}

#[test]
fn turning_and_shifting_do_not_change_the_scale() {
    let spots = [[200.0, 160.0, 28.0], [560.0, 150.0, 28.0], [420.0, 330.0, 28.0], [860.0, 560.0, 28.0]];
    for s in [0.80, 0.93, 0.98, 1.0, 1.05, 1.20] {
        for th in [0.0, 1.5, 90.0, 137.0, 180.0, 270.0, 359.0] {
            for (dx, dy) in [(0.0, 0.0), (-310.0, 166.5), (1200.0, -40.0)] {
                let m = fit(&spots, &moved(&spots, th, s, dx, dy)).unwrap();
                assert!((m.e - s).abs() < 1e-9, "s {s} th {th}: {}", m.e);
                let da = (m.angle - th + 180.0).rem_euclid(360.0) - 180.0;
                assert!(da.abs() < 1e-7, "s {s} th {th}: {}", m.angle);
                assert!(m.rms < 1e-7, "{}", m.rms);
                assert_eq!(m.n, 4);
            }
        }
    }
}

#[test]
fn targets_without_a_fit_are_centred_on_the_frame() {
    let spots = [[200.0, 160.0, 28.0], [560.0, 150.0, 28.0], [420.0, 330.0, 28.0], [860.0, 560.0, 28.0]];
    let (cx, cy) = ((200.0 + 560.0 + 420.0 + 860.0) / 4.0, (160.0 + 150.0 + 330.0 + 560.0) / 4.0);
    for target in [0.98, 1.0, 1.06] {
        let t = targets(&spots, None, target, (1024.0, 768.0));
        assert_eq!(t.len(), 4);
        let (mx, my) = (t.iter().map(|p| p[0]).sum::<f64>() / 4.0, t.iter().map(|p| p[1]).sum::<f64>() / 4.0);
        assert!((mx - 512.0).abs() < 1e-9 && (my - 384.0).abs() < 1e-9, "{mx} {my}");
        for (a, s) in t.iter().zip(&spots) {
            assert!((a[0] - (512.0 + target * (s[0] - cx))).abs() < 1e-9);
            assert!((a[1] - (384.0 + target * (s[1] - cy))).abs() < 1e-9);
            assert!((a[2] - s[2] * target).abs() < 1e-12);
        }
    }
    assert!(targets(&[], None, 0.98, (1024.0, 768.0)).is_empty());
    let one = targets(&[[10.0, 20.0, 5.0]], None, 2.0, (100.0, 60.0));
    assert_eq!(one, vec![[50.0, 30.0, 10.0]]);
}

#[test]
fn seen_of_marks_skips_ignored_and_keeps_absent_as_none() {
    use MarkKind::*;
    let marks = [mk(Screw, 1.5, 2.5), mk(Ignored, 9.0, 9.0), mk(Absent, 3.0, 4.0), mk(Screw, 5.25, 6.0), mk(Ignored, 0.0, 0.0)];
    assert_eq!(seen_of_marks(&marks), vec![Some((1.5, 2.5)), None, Some((5.25, 6.0))]);
    assert!(seen_of_marks(&[]).is_empty());
    assert!(seen_of_marks(&[mk(Ignored, 1.0, 1.0)]).is_empty());
}

#[test]
fn median_of_zero_one_two_five_values() {
    assert_eq!(median(&[]), None);
    assert_eq!(median(&[0.98]), Some(0.98));
    assert_eq!(median(&[1.0, 0.96]), Some(0.98));
    assert_eq!(median(&[1.03, 0.97, 0.99, 0.95, 0.98]), Some(0.98));
    assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
    assert_eq!(median(&[f64::NAN, 0.97, f64::INFINITY]), Some(0.97));
    assert_eq!(median(&[f64::NAN]), None);
}
