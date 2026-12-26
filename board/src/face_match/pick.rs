//! 면을 확신하지 못할 때 고를 수 있는 후보를 만든다.
//! 입력: 면마다의 가설. 출력: 후보 면 목록, 그리고 사람이 고른 면의 답.
//! 1등과 점수 차이가 작고 배치 분석이 받쳐 주는 면만 후보로 낸다.

use super::hybrid::{AllHyps, GAP_FACE, MIN_SPOTS};
use super::place::Hyp;
use super::{FaceAnswer, GEO_MIN, guard};

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub face: u32,
    pub spots: Vec<[f64; 3]>,
    pub assign: Vec<Option<usize>>,
    pub angle: f64,
    pub total: f64,
}

pub fn on_screws(h: &Hyp, res: &guard::Analysis) -> bool {
    let n = h.assign.len();
    if n == 0 || h.n < n.min(MIN_SPOTS) {
        return false;
    }
    match res.get(h.face) {
        Some(guard::Fit::Multi { .. }) => guard::geo_ok(res, h.face, &h.assign, GEO_MIN),
        Some(guard::Fit::Pair { .. }) => h.n >= 2,
        None => false,
    }
}

pub fn choices(allh: &AllHyps, res: &guard::Analysis) -> Vec<Choice> {
    let top = allh.faces.iter().filter_map(|(_, h)| h.first().map(|b| b.total)).fold(f64::NEG_INFINITY, f64::max);
    let mut out: Vec<Choice> = allh
        .faces
        .iter()
        .filter_map(|(f, hy)| {
            let b = hy.first()?;
            (top - b.total < GAP_FACE && on_screws(b, res)).then(|| Choice {
                face: *f,
                spots: b.pred.iter().zip(&b.rexp).map(|(p, r)| [p[0], p[1], *r]).collect(),
                assign: b.assign.clone(),
                angle: b.angle,
                total: b.total,
            })
        })
        .collect();
    out.sort_by(|a, b| b.total.total_cmp(&a.total).then(b.face.cmp(&a.face)));
    out
}

pub fn picked_answer(c: &Choice) -> FaceAnswer {
    FaceAnswer {
        face: Some(c.face),
        sure: true,
        angle: Some(crate::inspect::py_round_to(c.angle, 1)),
        spots: Some(c.spots.clone()),
        assign: Some(c.assign.clone()),
        score: c.total,
        why: format!("{}면 (사람이 고름)", c.face),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face_match::{FaceLayout, hybrid};
    use crate::model::Det;

    fn hyp(face: u32, assign: Vec<Option<usize>>, total: f64) -> Hyp {
        let k = assign.len();
        Hyp {
            face,
            m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            n: assign.iter().flatten().count(),
            assign,
            pred: (0..k).map(|i| [100.0 + 50.0 * i as f64, 200.0]).collect(),
            rexp: vec![20.0; k],
            geo: 0.0,
            miss: 0,
            off: 0,
            angle: 180.0,
            edge: Some(0.4),
            sift: Some(3),
            total,
        }
    }

    fn pair_res(faces: &[u32]) -> guard::Analysis {
        guard::Analysis { faces: faces.iter().map(|&f| (f, guard::Fit::Pair { n: 2, best: None, ok: false })).collect() }
    }

    #[test]
    fn two_look_alike_pair_faces_are_both_offered_best_first() {
        let allh = AllHyps { faces: vec![(3, vec![hyp(3, vec![Some(0), Some(1)], 3.1)]), (5, vec![hyp(5, vec![Some(1), Some(0)], 3.4)])] };
        let c = choices(&allh, &pair_res(&[3, 5]));
        assert_eq!(c.iter().map(|c| c.face).collect::<Vec<_>>(), vec![5, 3], "합 높은 면 먼저");
        assert_eq!(c[0].assign, vec![Some(1), Some(0)]);
        assert_eq!(c[0].spots, vec![[100.0, 200.0, 20.0], [150.0, 200.0, 20.0]]);
        let tie = AllHyps { faces: vec![(3, vec![hyp(3, vec![Some(0), Some(1)], 3.0)]), (5, vec![hyp(5, vec![Some(0), Some(1)], 3.0)])] };
        assert_eq!(choices(&tie, &pair_res(&[3, 5])).iter().map(|c| c.face).collect::<Vec<_>>(), vec![5, 3]);
    }

    #[test]
    fn a_face_far_behind_or_off_the_screws_is_not_offered() {
        let far = AllHyps { faces: vec![(3, vec![hyp(3, vec![Some(0), Some(1)], 3.0)]), (5, vec![hyp(5, vec![Some(0), Some(1)], 3.0 - hybrid::GAP_FACE - 0.01)])] };
        assert_eq!(choices(&far, &pair_res(&[3, 5])).iter().map(|c| c.face).collect::<Vec<_>>(), vec![3]);
        let half = AllHyps { faces: vec![(3, vec![hyp(3, vec![Some(0), None], 3.0)]), (5, vec![hyp(5, vec![Some(0), Some(1)], 2.9)])] };
        assert_eq!(choices(&half, &pair_res(&[3, 5])).iter().map(|c| c.face).collect::<Vec<_>>(), vec![5]);
        let lead = AllHyps { faces: vec![(3, vec![hyp(3, vec![Some(0), None], 6.0)]), (5, vec![hyp(5, vec![Some(0), Some(1)], 3.0)])] };
        assert!(choices(&lead, &pair_res(&[3, 5])).is_empty());
        let none = AllHyps { faces: vec![(3, vec![]), (5, vec![hyp(5, vec![Some(0), Some(1)], 3.0)]), (9, vec![hyp(9, vec![Some(0), Some(1)], 3.0)])] };
        assert_eq!(choices(&none, &pair_res(&[3, 5])).iter().map(|c| c.face).collect::<Vec<_>>(), vec![5]);
        assert!(choices(&AllHyps { faces: vec![] }, &pair_res(&[])).is_empty());
    }

    #[test]
    fn a_multi_spot_face_needs_three_screws_and_the_geometry_guard() {
        let spots6 = vec![[300.0, 130.0, 28.0], [420.0, 130.0, 28.0], [300.0, 560.0, 28.0], [420.0, 560.0, 28.0], [560.0, 250.0, 28.0]];
        let dets: Vec<Det> = spots6.iter().map(|q| Det { x: q[0], y: q[1], r: q[2], conf: 0.8 }).collect();
        let lay = vec![FaceLayout { face: 6, spots: spots6.clone() }];
        let l: Vec<(u32, &[[f64; 3]])> = lay.iter().map(|l| (l.face, l.spots.as_slice())).collect();
        let res = guard::analyse(&dets, (1024, 768), &l);
        let good = hyp(6, vec![Some(0), Some(1), Some(2), Some(3), Some(4)], 5.0);
        assert!(on_screws(&good, &res));
        assert!(!on_screws(&hyp(6, vec![Some(1), Some(0), Some(3), Some(2), Some(4)], 5.0), &res));
        assert!(!on_screws(&hyp(6, vec![Some(0), Some(1), None, None, None], 5.0), &res));
        let allh = AllHyps { faces: vec![(6, vec![good])] };
        assert_eq!(choices(&allh, &res).iter().map(|c| c.face).collect::<Vec<_>>(), vec![6]);
    }

    #[test]
    fn the_picked_answer_places_the_spots_of_that_choice() {
        let c = Choice { face: 3, spots: vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]], assign: vec![Some(1), Some(0)], angle: 180.05, total: 3.0 };
        let a = picked_answer(&c);
        assert_eq!((a.face, a.sure, a.angle, a.spots.clone(), a.assign.clone()), (Some(3), true, Some(180.1), Some(c.spots.clone()), Some(c.assign.clone())));
    }
}
