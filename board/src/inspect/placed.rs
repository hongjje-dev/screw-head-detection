//! 면 맞춤이 이미 정한 자리와 나사의 짝을 그대로 써서 표시와 요약을 만든다.
//! 입력: 나사 목록, 등록 자리, 자리마다의 나사 번호. 출력: Mark 목록과 Summary.
//! 짝을 쓸 수 없으면(크기나 개수가 다름, 자리 비교를 끔) inspect 의 보통 짝짓기로 돌아간다.

use super::{Mark, MarkKind, Params, Plan, Reference, Settings, Summary, near_limit, plan_marks, summarize};
use crate::model::{Det, Measure};

pub fn plan_placed(p: &Params, dets: &[Det], w: usize, h: usize, s: &Settings, r: &Reference, matched: &[Option<Det>], low: Option<f64>) -> Plan {
    if !s.use_reference || !r.moved || matched.len() != r.points.len() || !r.size.is_some_and(|[sw, sh]| sw.equals(w) && sh.equals(h)) {
        return plan_marks(p, dets, w, h, s, Some(r), low);
    }
    let conf = s.conf;
    let (wf, hf) = (w as f64, h as f64);
    let pts: Vec<[f64; 3]> = r.points.iter().map(|q| [q[0] * wf, q[1] * hf, q[2] * wf]).collect();
    let tol = |rr: f64| near_limit(p, s, true, w, rr);
    let in_spot = |d: &Det| pts.iter().any(|q| (d.x - q[0]).hypot(d.y - q[1]) <= tol(q[2]));
    let is_matched = |d: &Det| matched.iter().flatten().any(|m| m == d);
    let dets: Vec<Det> = match low {
        Some(_) => dets.iter().filter(|d| d.conf >= conf || in_spot(d) || is_matched(d)).copied().collect(),
        None => dets.to_vec(),
    };
    let pairs: Vec<Option<usize>> = matched.iter().map(|m| m.and_then(|m| dets.iter().position(|d| *d == m))).collect();
    let marks = pts
        .iter()
        .zip(&pairs)
        .map(|(q, pr)| match pr {
            Some(j) => Mark { kind: MarkKind::Screw, det: dets[*j] },
            None => Mark { kind: MarkKind::Absent, det: Det { x: q[0], y: q[1], r: q[2], conf: 0.0 } },
        })
        .collect();
    let used: Vec<bool> = (0..dets.len()).map(|j| pairs.contains(&Some(j))).collect();
    let extra = dets.iter().zip(&used).filter(|(d, u)| !**u && d.conf >= conf).map(|(d, _)| *d).collect();
    let kept = dets.iter().zip(&used).filter(|(d, u)| **u || d.conf >= conf).map(|(d, _)| *d).collect();
    let basis = format!("번호는 나사 자리 {}곳 (면 사진에서 옮긴 자리){}", pts.len(), if low.is_some() { " · 신뢰도 자동" } else { "" });
    Plan { marks, extra, kept, basis, by_reference: true }
}

#[allow(clippy::too_many_arguments)]
pub fn measure_screws_placed<F: Fn(&Det) -> Measure>(
    p: &Params,
    dets: &[Det],
    w: usize,
    h: usize,
    s: &Settings,
    reference: Option<&Reference>,
    matched: Option<&[Option<Det>]>,
    low: Option<f64>,
    measure: F,
) -> (Vec<Mark>, Summary) {
    let plan = match (reference, matched) {
        (Some(r), Some(m)) => plan_placed(p, dets, w, h, s, r, m, low),
        _ => plan_marks(p, dets, w, h, s, reference, low),
    };
    summarize(plan, s, low, measure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect::{PyNum, measure_screws_with};
    use crate::model::Status;

    fn det(x: f64, y: f64, r: f64, conf: f64) -> Det {
        Det { x, y, r, conf }
    }

    fn settings() -> Settings {
        Settings { conf: 0.15, use_reference: true, tolerance: 0.6, pen: "흰색".into() }
    }

    fn measure(_: &Det) -> Measure {
        Measure { status: Status::None, ..Measure::default() }
    }

    #[test]
    fn numbers_follow_the_matched_screws_not_the_screen_position() {
        let (w, h) = (1000usize, 1000usize);
        let spots = [[0.8, 0.8, 0.02], [0.2, 0.2, 0.02], [0.5, 0.5, 0.05]];
        let dets = vec![det(200.0, 200.0, 20.0, 0.9), det(500.0, 500.0, 50.0, 0.9), det(800.0, 800.0, 20.0, 0.9), det(100.0, 900.0, 20.0, 0.9)];
        let r = Reference { points: spots.to_vec(), size: Some([PyNum::Int(1000), PyNum::Int(1000)]), moved: true };
        let matched = vec![Some(dets[2]), Some(dets[0]), Some(dets[1])];
        let (_, s) = measure_screws_placed(&Params::default(), &dets, w, h, &settings(), Some(&r), Some(&matched), None, measure);
        let xy: Vec<(i64, i64)> = s.screws.iter().map(|sc| (sc.x, sc.y)).collect();
        assert_eq!(xy, vec![(800, 800), (200, 200), (500, 500)]);
        assert_eq!((s.found, s.expected, s.ignored, s.missing), (3, 3, 1, 0));
        assert_eq!(s.basis, "번호는 나사 자리 3곳 (면 사진에서 옮긴 자리) · 흰색 펜");
        let (_, old) = measure_screws_with(&Params::default(), &dets, w, h, &settings(), Some(&r), None, measure);
        let xy_old: Vec<(i64, i64)> = old.screws.iter().map(|sc| (sc.x, sc.y)).collect();
        assert_eq!(xy_old, vec![(200, 200), (500, 500), (800, 800)]);
    }

    #[test]
    fn unmatched_spot_is_absent_and_low_conf_matched_screw_is_kept_with_auto() {
        let (w, h) = (1000usize, 1000usize);
        let r = Reference { points: vec![[0.2, 0.2, 0.02], [0.6, 0.6, 0.02]], size: Some([PyNum::Int(1000), PyNum::Int(1000)]), moved: true };
        let weak = det(205.0, 200.0, 20.0, 0.05);
        let dets = vec![weak, det(900.0, 100.0, 20.0, 0.04)];
        let matched = vec![Some(weak), None];
        let (marks, s) = measure_screws_placed(&Params::default(), &dets, w, h, &settings(), Some(&r), Some(&matched), Some(0.03), measure);
        assert_eq!((marks[0].kind, marks[1].kind), (MarkKind::Screw, MarkKind::Absent));
        assert_eq!((s.found, s.missing, s.ignored, s.low_found), (1, 1, 0, Some(1)));
        assert_eq!(s.dets, Some(vec![weak]), "자리 밖의 낮은 것은 버린다");
        let (_, s) = measure_screws_placed(&Params::default(), &[det(900.0, 100.0, 20.0, 0.9)], w, h, &settings(), Some(&r), Some(&matched), None, measure);
        assert_eq!((s.found, s.missing, s.ignored), (0, 2, 1));
    }

    #[test]
    fn without_matched_or_with_use_reference_off_it_is_the_old_plan() {
        let (w, h) = (1000usize, 1000usize);
        let r = Reference { points: vec![[0.2, 0.2, 0.02]], size: Some([PyNum::Int(1000), PyNum::Int(1000)]), moved: true };
        let dets = vec![det(200.0, 200.0, 20.0, 0.9)];
        let a = measure_screws_placed(&Params::default(), &dets, w, h, &settings(), Some(&r), None, None, measure);
        let b = measure_screws_with(&Params::default(), &dets, w, h, &settings(), Some(&r), None, measure);
        assert_eq!(a, b);
        let off = Settings { use_reference: false, ..settings() };
        let a = measure_screws_placed(&Params::default(), &dets, w, h, &off, Some(&r), Some(&[Some(dets[0])]), None, measure);
        let b = measure_screws_with(&Params::default(), &dets, w, h, &off, Some(&r), None, measure);
        assert_eq!(a, b);
    }
}
