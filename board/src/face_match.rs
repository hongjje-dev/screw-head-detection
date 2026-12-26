//! 나사의 배치와 사진 증거로 면, 놓인 방향, 나사 번호를 정하는 묶음의 입구.
//! 입력: 나사 목록, 사진 크기, 면마다의 자리, 사진 증거(SIFT 짝, 가장자리).
//! 출력: FaceAnswer(면, 확신 여부, 각도, 옮긴 자리, 자리와 나사의 짝, 이유).
//! 1) guard 로 나사 배치만 보고 분석한다.
//! 2) hybrid 로 배치와 사진 증거를 합친 점수를 낸다.
//! 3) 자리가 여럿인 면은 배치 분석이 같은 번호를 확인해야 확신한다.
//! 4) 자리가 둘뿐인 면은 나사가 화면 가장자리에서 떨어져 있어야 확신한다.
//! 5) 사진 증거가 없으면 배치만 쓰고, 자리가 둘뿐인 면은 확신하지 않는다.
//! par_map 은 여러 스레드로 나눠 셈한다.

pub mod guard;
pub mod hybrid;
pub mod num;
pub mod pick;
pub mod picture;
pub mod place;
pub mod turned;

use crate::model::Det;
pub use num::Aff;
pub use picture::{Edges, Grad, Pair, Sift};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Matcher {
    #[default]
    New,
    Old,
}

impl Matcher {
    pub fn from_setting(v: Option<&str>) -> Matcher {
        if v == Some("old") { Matcher::Old } else { Matcher::New }
    }
}

pub const GEO_MIN: usize = 3;
pub const PAIR_GAP_CHOSEN: f64 = 0.8;
pub const PAIR_EDGE_IN: f64 = 1.5;

#[derive(Clone, Debug, PartialEq)]
pub struct FaceLayout {
    pub face: u32,
    pub spots: Vec<[f64; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FacePic {
    pub sift: Sift,
    pub flip: Vec<f32>,
    pub grad: picture::FaceGrad,
}

impl FacePic {
    pub fn new(sift: Sift, grad: Grad) -> FacePic {
        let flip = picture::flip_desc(&sift.desc);
        FacePic { sift, flip, grad: picture::FaceGrad::from(&grad) }
    }
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4)
}

pub(crate) fn par_map<T: Sync, R: Send, F: Fn(&T) -> R + Sync>(items: &[T], f: F) -> Vec<R> {
    let n = threads().min(items.len());
    if n <= 1 {
        return items.iter().map(f).collect();
    }
    let chunk = items.len().div_ceil(n);
    std::thread::scope(|sc| {
        let hs: Vec<_> = items.chunks(chunk).map(|c| sc.spawn(|| c.iter().map(&f).collect::<Vec<R>>())).collect();
        hs.into_iter().flat_map(|h| h.join().expect("par_map 일꾼")).collect()
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceEvidence {
    pub face: u32,
    pub pic: Option<Arc<FacePic>>,
    pub pairs: Vec<Pair>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CamEvidence {
    pub sift: Sift,
    pub edges: Edges,
    pub faces: Vec<FaceEvidence>,
}

impl CamEvidence {
    pub fn build(sift: Sift, grad: &Grad, faces: &[(u32, Option<Arc<FacePic>>)]) -> CamEvidence {
        let edges = picture::edge_list(grad);
        let faces = par_map(faces, |(f, pic)| {
            let pairs = pic.as_ref().map_or(vec![], |p| picture::knn_pairs(&sift.desc, &p.sift.desc, &p.flip));
            FaceEvidence { face: *f, pic: pic.clone(), pairs }
        });
        CamEvidence { sift, edges, faces }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceAnswer {
    pub face: Option<u32>,
    pub sure: bool,
    pub angle: Option<f64>,
    pub spots: Option<Vec<[f64; 3]>>,
    pub assign: Option<Vec<Option<usize>>>,
    pub score: f64,
    pub why: String,
}

impl FaceAnswer {
    pub(crate) fn unsure(why: String, score: f64) -> FaceAnswer {
        FaceAnswer { face: None, sure: false, angle: None, spots: None, assign: None, score, why }
    }
}

fn inside(spots: &[[f64; 3]], frame: (usize, usize)) -> f64 {
    let (w, h) = (frame.0 as f64, frame.1 as f64);
    spots.iter().map(|&[x, y, r]| x.min(y).min(w - x).min(h - y) / r.max(1.0)).fold(f64::INFINITY, f64::min)
}

pub fn decide(dets: &[Det], frame: (usize, usize), layouts: &[FaceLayout], ev: Option<&CamEvidence>, chosen: Option<u32>) -> FaceAnswer {
    decide_with_hyps(dets, frame, layouts, ev, chosen).0
}

pub fn decide_with_hyps(dets: &[Det], frame: (usize, usize), layouts: &[FaceLayout], ev: Option<&CamEvidence>, chosen: Option<u32>) -> (FaceAnswer, Option<hybrid::AllHyps>) {
    let lay: Vec<(u32, &[[f64; 3]])> = layouts.iter().map(|l| (l.face, l.spots.as_slice())).collect();
    let res = guard::analyse(dets, frame, &lay);
    let Some(ev) = ev else {
        let a = guard::decide(dets, &res, chosen);
        if a.sure && a.face.and_then(|f| res.get(f)).is_some_and(guard::Fit::is_pair) {
            return (FaceAnswer::unsure("2-spot face without picture".into(), 0.0), None);
        }
        return (FaceAnswer { face: a.face, sure: a.sure, angle: a.angle, spots: a.spots, assign: a.assign, score: a.score, why: a.why }, None);
    };
    let chosen_pair = chosen.and_then(|k| res.get(k)).is_some_and(guard::Fit::is_pair);
    let gap = if chosen_pair { PAIR_GAP_CHOSEN } else { hybrid::GAP_FACE_CHOSEN };
    let allh = hybrid::evidence(dets, frame, layouts, Some(ev));
    let a = hybrid::decide_all(&allh, true, chosen, gap);
    let ans = guarded(a, &res, frame);
    (ans, Some(allh))
}

pub(crate) fn guarded(a: hybrid::Answer, res: &guard::Analysis, frame: (usize, usize)) -> FaceAnswer {
    let plain = |a: hybrid::Answer| FaceAnswer { face: a.face, sure: a.sure, angle: a.angle.map(|v| crate::inspect::py_round_to(v, 1)), spots: a.spots, assign: a.assign, score: a.score, why: a.why };
    if !a.sure {
        return plain(a);
    }
    let Some(f) = a.face else { return plain(a) };
    match res.get(f) {
        Some(guard::Fit::Multi { .. }) => {
            if !guard::geo_ok(res, f, a.assign.as_deref().unwrap_or(&[]), GEO_MIN) {
                return FaceAnswer::unsure(format!("geometry does not confirm the numbering | {}", a.why), a.score);
            }
            plain(a)
        }
        _ => {
            let k = inside(a.spots.as_deref().unwrap_or(&[]), frame);
            if k < PAIR_EDGE_IN {
                return FaceAnswer::unsure(format!("2-spot face: a screw only {k:.1} r inside the frame | {}", a.why), a.score);
            }
            plain(a)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use num::apply;

    fn layouts() -> Vec<FaceLayout> {
        vec![
            FaceLayout { face: 3, spots: vec![[330.0, 380.0, 30.0], [690.0, 400.0, 30.0]] },
            FaceLayout { face: 4, spots: vec![[250.0, 200.0, 28.0], [610.0, 200.0, 28.0], [250.0, 440.0, 28.0], [610.0, 440.0, 28.0], [820.0, 230.0, 28.0]] },
            FaceLayout { face: 5, spots: vec![[350.0, 300.0, 30.0], [700.0, 285.0, 30.0]] },
            FaceLayout { face: 6, spots: vec![[300.0, 130.0, 28.0], [420.0, 130.0, 28.0], [300.0, 560.0, 28.0], [420.0, 560.0, 28.0], [560.0, 250.0, 28.0]] },
        ]
    }

    fn placed(l: &FaceLayout, m: &Aff) -> Vec<Det> {
        l.spots.iter().map(|q| { let a = apply(m, [q[0], q[1]]); Det { x: a[0], y: a[1], r: q[2], conf: 0.8 } }).collect()
    }

    #[test]
    fn without_a_picture_two_spot_faces_are_never_sure() {
        let ls = layouts();
        let dets = placed(&ls[0], &[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        for chosen in [None, Some(3), Some(5)] {
            let a = decide(&dets, (1024, 768), &ls, None, chosen);
            assert!(!a.sure, "{a:?}");
        }
    }

    #[test]
    fn without_a_picture_face_6_at_270_is_numbered_by_the_screws() {
        let ls = layouts();
        let th: f64 = 270f64.to_radians();
        let m: Aff = [[th.cos(), -th.sin(), 100.0], [th.sin(), th.cos(), 1000.0]];
        let dets = placed(&ls[3], &m);
        let a = decide(&dets, (1024, 768), &ls, None, None);
        assert_eq!((a.face, a.sure), (Some(6), true), "{}", a.why);
        assert_eq!(a.assign, Some(vec![Some(0), Some(1), Some(2), Some(3), Some(4)]));
        assert!((a.angle.unwrap() - 270.0).abs() < 1e-6);
        let a = decide(&dets[..4], (1024, 768), &ls, None, None);
        assert!(!a.sure, "{a:?}");
        let a = decide(&dets[..4], (1024, 768), &ls, None, Some(6));
        assert!(!a.sure, "{a:?}");
    }

    #[test]
    fn angles_round_like_python() {
        assert_eq!(crate::inspect::py_round_to(270.05, 1), 270.1);
        assert_eq!(crate::inspect::py_round_to(359.95, 1), 359.9);
        assert_eq!((270.05f64 * 10.0).round_ties_even() / 10.0, 270.0, "예전 식은 다르다");
    }

    #[test]
    fn inside_is_in_radii() {
        assert_eq!(inside(&[[30.0, 300.0, 20.0], [500.0, 300.0, 20.0]], (1024, 768)), 1.5);
        assert_eq!(inside(&[[500.0, 760.0, 0.5]], (1024, 768)), 8.0);
    }
}
