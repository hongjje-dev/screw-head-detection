//! 면 맞춤의 답(face_match)을 검사에 쓰는 부분.
//! 입력: 면 맞춤의 답과 찾은 나사. 출력: 쓸 면, 옮긴 자리, 자리와 나사의 짝.
//! 어느 맞춤 방식을 쓸지와 나사 신뢰도의 하한도 정한다.
//! 사람이 고른 면이 있으면 그 면의 답을 만든다.

use super::logic::Placed;
use screw_rs::face::{FaceBy, FaceDef, FaceRec, Found, Pick, Why};
use screw_rs::face_match::hybrid::AllHyps;
use screw_rs::face_match::pick::{self, Choice};
use screw_rs::face_match::{self, CamEvidence, FaceAnswer, FaceLayout, Matcher};
use screw_rs::inspect::{PyNum, Reference, py_round_to, reading_order};
use screw_rs::model::Det;

fn matchable(r: Option<&Reference>) -> bool {
    r.is_some_and(|r| r.points.len() >= 2 && r.size.is_some_and(|[w, h]| num(w) > 0.0 && num(h) > 0.0))
}

pub fn matcher_for(setting: Matcher, defs: &[Option<FaceDef>], by_face: &[Option<Reference>]) -> Matcher {
    if setting == Matcher::Old {
        return Matcher::Old;
    }
    let short = defs.iter().flatten().filter(|d| d.photo).any(|d| !matchable(by_face.get((d.face as usize).wrapping_sub(1)).and_then(Option::as_ref)));
    if short { Matcher::Old } else { Matcher::New }
}

pub fn det_conf(matcher: Matcher, auto: bool, conf: f64, low: Option<f64>) -> f64 {
    match matcher {
        Matcher::New if auto => low.unwrap_or(conf).min(face_match::guard::CONF_SNAP),
        _ => low.unwrap_or(conf),
    }
}

pub fn inspection_dets(matcher: Matcher, all: &[Det], conf: f64, low: Option<f64>) -> (Vec<Det>, Vec<Det>) {
    let dets: Vec<Det> = match matcher {
        Matcher::Old => all.to_vec(),
        Matcher::New => {
            let floor = low.unwrap_or(conf) as f32;
            all.iter().copied().filter(|d| d.conf as f32 >= floor).collect()
        }
    };
    let high = dets.iter().copied().filter(|d| d.conf >= conf).collect();
    (dets, high)
}

pub fn answer_of(worker: Option<(bool, Option<&CamEvidence>)>, all: &[Det], frame: (usize, usize), layouts: &[FaceLayout], chosen: Option<u32>) -> (Vec<Det>, Option<FaceAnswer>) {
    let (match_dets, answer, _) = answer_hyps(worker, all, frame, layouts, chosen);
    (match_dets, answer)
}

pub fn answer_hyps(worker: Option<(bool, Option<&CamEvidence>)>, all: &[Det], frame: (usize, usize), layouts: &[FaceLayout], chosen: Option<u32>) -> (Vec<Det>, Option<FaceAnswer>, Option<AllHyps>) {
    let match_dets: Vec<Det> = all.iter().copied().filter(|d| d.conf >= face_match::guard::CONF_SNAP).collect();
    let (answer, hyps) = match worker {
        Some((true, Some(ev))) => {
            let (a, h) = face_match::decide_with_hyps(&match_dets, frame, layouts, Some(ev), chosen);
            (Some(a), h)
        }
        _ => (None, None),
    };
    (match_dets, answer, hyps)
}

pub fn choices_of(hyps: Option<&AllHyps>, match_dets: &[Det], frame: (usize, usize), layouts: &[FaceLayout]) -> Vec<Choice> {
    let Some(h) = hyps else { return vec![] };
    let lay: Vec<(u32, &[[f64; 3]])> = layouts.iter().map(|l| (l.face, l.spots.as_slice())).collect();
    pick::choices(h, &face_match::guard::analyse(match_dets, frame, &lay))
}

#[allow(clippy::too_many_arguments)]
pub fn place_picked<R, P>(found: Option<&Found>, answer: Option<&FaceAnswer>, choice: &Choice, face: i64, reference_of: R, plan_of: P, dets: &[Det], w: usize, h: usize) -> Placed
where
    R: Fn(u32) -> Option<Reference>,
    P: FnOnce(i64) -> (Option<Reference>, Option<i64>),
{
    let forced = pick::picked_answer(choice);
    let mut placed = place_matched(Some((found, Some(&forced))), false, face, reference_of, plan_of, dets, w, h);
    if let Some(p) = placed.pick.as_mut() {
        p.rec.face_by = FaceBy::Picked;
        p.rec.face_sure = answer.is_some_and(|a| a.sure && a.face.is_some());
        p.rec.face_best = answer.and_then(|a| a.face);
        p.rec.face_angle = Some(record_angle(choice.angle));
    }
    placed
}

fn record_angle(v: f64) -> f64 {
    let a = py_round_to(v, 1);
    if a >= 360.0 { a - 360.0 } else { a }
}

fn num(v: PyNum) -> f64 {
    match v {
        PyNum::Int(i) => i as f64,
        PyNum::Float(f) => f,
    }
}

pub fn layouts(by_face: &[Option<Reference>]) -> Vec<FaceLayout> {
    by_face
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let r = r.as_ref()?;
            let [sw, sh] = r.size?;
            let (w, h) = (num(sw), num(sh));
            if r.points.is_empty() || !(w > 0.0 && h > 0.0) {
                return None;
            }
            let px: Vec<[f64; 3]> = r.points.iter().map(|q| [q[0] * w, q[1] * h, q[2] * w]).collect();
            let spots = reading_order(&px).into_iter().map(|k| [py_round_to(px[k][0], 2), py_round_to(px[k][1], 2), py_round_to(px[k][2], 2)]).collect();
            Some(FaceLayout { face: i as u32 + 1, spots })
        })
        .collect()
}

pub fn pick_answer<R>(found: Option<&Found>, answer: Option<&FaceAnswer>, chosen: bool, face: u32, reference: R, w: usize, h: usize) -> Pick
where
    R: Fn(u32) -> Option<Reference>,
{
    let sure = answer.is_some_and(|a| a.sure && a.face.is_some());
    let best = answer.and_then(|a| a.face);
    let (by, face) = match (chosen, sure, best) {
        (true, _, _) => (FaceBy::Chosen, face),
        (false, true, Some(b)) => (FaceBy::Auto, b),
        _ => (FaceBy::Order, face),
    };
    let r = reference(face);
    let same = r.as_ref().and_then(|r| r.size).is_some_and(|[sw, sh]| sw.equals(w) && sh.equals(h));
    let (wf, hf) = (w as f64, h as f64);
    let (moved, why) = match (r, answer) {
        (None, _) => (None, None),
        _ if !sure => (None, Some(Why::Unsure)),
        _ if best != Some(face) => (None, Some(Why::Other)),
        (Some(_), Some(a)) => match a.spots.as_ref().filter(|s| !s.is_empty() && w > 0 && h > 0) {
            Some(s) => (Some(s.iter().map(|&[x, y, rr]| [x / wf, y / hf, rr / wf]).collect()), None),
            None => (None, Some(Why::Move)),
        },
        (Some(_), None) => (None, Some(Why::Unsure)),
    };
    let why = why.filter(|_| !same);
    let rec = FaceRec {
        face_by: by,
        face_best: best,
        face_sure: sure,
        face_top: found.map(|f| f.top),
        face_second: found.map(|f| f.second),
        face_scores: found.map(|f| f.scores.clone()),
        face_ms: found.map(|f| f.ms),
        face_angle: answer.filter(|_| sure).and_then(|a| a.angle).map(record_angle),
    };
    Pick { face, moved, why, rec }
}

#[allow(clippy::too_many_arguments)]
pub fn place_matched<R, P>(found: Option<(Option<&Found>, Option<&FaceAnswer>)>, chosen: bool, face: i64, reference_of: R, plan_of: P, dets: &[Det], w: usize, h: usize) -> Placed
where
    R: Fn(u32) -> Option<Reference>,
    P: FnOnce(i64) -> (Option<Reference>, Option<i64>),
{
    let pick = found.map(|(f, a)| pick_answer(f, a, chosen, u32::try_from(face).unwrap_or(1), reference_of, w, h));
    let face = pick.as_ref().map_or(face, |p| p.face as i64);
    let (reference, count) = plan_of(face);
    let answer = found.and_then(|(_, a)| a);
    match (&pick, reference) {
        (Some(p), Some(_)) if p.moved.is_some() => {
            let points = p.moved.clone().unwrap_or_default();
            let size = Some([PyNum::Int(w as i128), PyNum::Int(h as i128)]);
            let matched = answer.and_then(|a| a.assign.as_ref()).map(|asg| asg.iter().map(|j| j.and_then(|j| dets.get(j).copied())).collect());
            Placed { pick, face, reference: Some(Reference { points, size, moved: true }), count, snapped: None, matched }
        }
        (_, reference) => Placed { pick, face, reference, count, snapped: None, matched: None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(points: Vec<[f64; 3]>) -> Reference {
        Reference { points, size: Some([PyNum::Int(1024), PyNum::Int(768)]), moved: false }
    }

    #[test]
    fn layouts_number_in_reading_order_and_round_like_make_defs() {
        let r4 = reference(vec![[0.1953125, 0.20833333333333334, 0.02734375], [0.41015625, 0.4296875, 0.02734375], [0.546875, 0.1953125, 0.02734375], [0.83984375, 0.7291666666666666, 0.02734375]]);
        let ls = layouts(&[None, None, None, Some(r4), Some(Reference { size: None, ..reference(vec![[0.5, 0.5, 0.02]]) })]);
        assert_eq!(ls.len(), 1);
        assert_eq!(ls[0].face, 4);
        assert_eq!(ls[0].spots, vec![[200.0, 160.0, 28.0], [560.0, 150.0, 28.0], [420.0, 330.0, 28.0], [860.0, 560.0, 28.0]]);
    }

    fn answer(face: Option<u32>, sure: bool) -> FaceAnswer {
        FaceAnswer { face, sure, angle: Some(270.04), spots: Some(vec![[102.4, 96.0, 20.48], [512.0, 384.0, 10.24]]), assign: Some(vec![Some(1), None]), score: 3.0, why: String::new() }
    }

    #[test]
    fn pick_answer_follows_pick_face_rules() {
        let refs = |_: u32| Some(reference(vec![[0.5, 0.5, 0.02]]));
        let p = pick_answer(None, Some(&answer(Some(5), true)), false, 1, refs, 1024, 768);
        assert_eq!((p.face, p.rec.face_by, p.rec.face_sure, p.rec.face_best, p.why), (5, FaceBy::Auto, true, Some(5), None));
        assert_eq!(p.moved, Some(vec![[0.1, 0.125, 0.02], [0.5, 0.5, 0.01]]));
        assert_eq!(p.rec.face_angle, Some(270.0));
        let p = pick_answer(None, Some(&answer(None, false)), false, 2, refs, 1024, 768);
        assert_eq!((p.face, p.rec.face_by, p.moved.clone(), p.why, p.rec.face_angle), (2, FaceBy::Order, None, None, None));
        let p = pick_answer(None, Some(&answer(None, false)), false, 2, refs, 1280, 800);
        assert_eq!(p.why, Some(Why::Unsure));
        let p = pick_answer(None, Some(&answer(Some(5), true)), true, 3, refs, 1280, 800);
        assert_eq!((p.face, p.rec.face_by, p.rec.face_best, p.moved.clone(), p.why), (3, FaceBy::Chosen, Some(5), None, Some(Why::Other)));
        let p = pick_answer(None, None, false, 3, refs, 1280, 800);
        assert_eq!((p.face, p.rec.face_sure, p.why), (3, false, Some(Why::Unsure)));
        let p = pick_answer(None, Some(&answer(Some(5), true)), false, 1, |_| None, 1024, 768);
        assert_eq!((p.face, p.moved, p.why), (5, None, None));
    }

    fn def(face: u32, photo: bool) -> Option<FaceDef> {
        Some(FaceDef { face, photo, photo_v: 1, size: Some(vec![1024.0, 768.0]) })
    }

    #[test]
    fn matcher_for_falls_back_to_old_when_a_photographed_face_cannot_be_matched() {
        let two = Some(reference(vec![[0.5, 0.2, 0.02], [0.5, 0.6, 0.02]]));
        let defs = vec![def(1, true), def(2, true)];
        assert_eq!(matcher_for(Matcher::New, &defs, &[two.clone(), two.clone()]), Matcher::New);
        assert_eq!(matcher_for(Matcher::Old, &defs, &[two.clone(), two.clone()]), Matcher::Old, "설정이 예전이면 늘 예전");
        assert_eq!(matcher_for(Matcher::New, &defs, &[two.clone(), None]), Matcher::Old, "나사 수만 등록한 면");
        assert_eq!(matcher_for(Matcher::New, &defs, &[two.clone(), Some(reference(vec![[0.5, 0.5, 0.02]]))]), Matcher::Old, "자리 하나");
        assert_eq!(matcher_for(Matcher::New, &defs, &[two.clone(), Some(reference(vec![]))]), Matcher::Old, "자리 없음");
        let no_size = Some(Reference { size: None, ..reference(vec![[0.5, 0.2, 0.02], [0.5, 0.6, 0.02]]) });
        assert_eq!(matcher_for(Matcher::New, &defs, &[two.clone(), no_size]), Matcher::Old, "크기 없음");
        assert_eq!(matcher_for(Matcher::New, &[def(1, true), def(2, false)], &[two.clone(), None]), Matcher::New);
        assert_eq!(matcher_for(Matcher::New, &[def(1, true), None], &[two, None]), Matcher::New);
    }

    #[test]
    fn det_conf_and_inspection_dets_keep_the_old_path_as_it_was() {
        assert_eq!(det_conf(Matcher::Old, true, 0.15, Some(0.03)), 0.03);
        assert_eq!(det_conf(Matcher::Old, true, 0.15, None), 0.15);
        assert_eq!(det_conf(Matcher::New, true, 0.15, None), 0.03, "면 맞추기는 0.03 까지 본다");
        assert_eq!(det_conf(Matcher::New, false, 0.15, None), 0.15, "면 자동 고르기를 하지 않으면 낮추지 않는다");
        assert_eq!(det_conf(Matcher::New, true, 0.15, Some(0.01)), 0.01);
        let at = Det { x: 1.0, y: 1.0, r: 5.0, conf: f64::from(0.03f32) };
        let high = Det { x: 9.0, y: 9.0, r: 5.0, conf: 0.5 };
        let low = Det { x: 5.0, y: 5.0, r: 5.0, conf: 0.05 };
        let all = [high, low, at];
        assert_eq!(inspection_dets(Matcher::Old, &all, 0.15, Some(0.03)), (all.to_vec(), vec![high]));
        assert_eq!(inspection_dets(Matcher::New, &all, 0.15, Some(0.03)), (all.to_vec(), vec![high]));
        assert_eq!(inspection_dets(Matcher::New, &all, 0.15, None), (vec![high], vec![high]), "하한 자동이 꺼져 있으면 conf 아래는 검사에 넘기지 않는다");
    }

    fn ask_of(p: &Pick) -> Option<screw_rs::store::Py> {
        let mut d = super::super::conv::py_of(&p.rec).as_dict().cloned().unwrap_or_default();
        d.set("face", (p.face as i64).into());
        super::super::logic::ask_face(&d)
    }

    #[test]
    fn without_picture_evidence_nothing_is_decided_and_the_popup_appears() {
        let spots6 = [[300.0, 130.0, 28.0], [420.0, 130.0, 28.0], [300.0, 560.0, 28.0], [420.0, 560.0, 28.0], [560.0, 250.0, 28.0]];
        let th: f64 = 270f64.to_radians();
        let dets: Vec<Det> = spots6.iter().map(|q| Det { x: th.cos() * q[0] - th.sin() * q[1] + 100.0, y: th.sin() * q[0] + th.cos() * q[1] + 1000.0, r: q[2], conf: 0.8 }).collect();
        let lay = vec![FaceLayout { face: 6, spots: spots6.to_vec() }];
        assert!(face_match::decide(&dets, (1024, 768), &lay, None, None).sure, "배치만이면 확신한다 (그래서 쓰면 안 된다)");
        let refs = |_: u32| Some(reference(vec![[0.5, 0.5, 0.02], [0.2, 0.2, 0.02]]));
        let found = Found { scores: vec![Some(3); 6], best: Some(6), top: 3, second: 3, sure: false, ..Found::default() };
        for (worker, why) in [(Some((false, None)), "일꾼 멈춤 / 오류"), (Some((true, None)), "사진 증거를 만들지 못함")] {
            let (md, answer) = answer_of(worker, &dets, (1024, 768), &lay, None);
            assert_eq!((md.len(), answer.clone()), (5, None), "{why}");
            let f = worker.and_then(|(ok, _)| ok.then_some(&found));
            for chosen in [false, true] {
                let p = place_matched(Some((f, answer.as_ref())), chosen, 3, refs, |k| (refs(k as u32), Some(2)), &md, 1280, 800);
                let pk = p.pick.as_ref().unwrap();
                assert_eq!((p.face, pk.rec.face_sure, pk.rec.face_angle, p.matched.clone()), (3, false, None, None), "{why}");
                assert_eq!(ask_of(pk), Some(screw_rs::store::Py::Dict(screw_rs::store::Dict(vec![("face".into(), 3i64.into()), ("best".into(), screw_rs::store::Py::Null)]))), "{why}: 묻는 창");
            }
        }
        assert_eq!(answer_of(None, &dets, (1024, 768), &lay, None).1, None);
        let weak = [Det { conf: 0.02, ..dets[0] }];
        assert!(answer_of(None, &weak, (1024, 768), &lay, None).0.is_empty());
    }

    #[test]
    fn a_chosen_face_that_differs_from_the_sure_face_is_asked_with_the_sure_face() {
        let refs = |_: u32| Some(reference(vec![[0.5, 0.5, 0.02], [0.2, 0.2, 0.02]]));
        let a = answer(Some(5), true);
        let p = place_matched(Some((None, Some(&a))), true, 3, refs, |k| (refs(k as u32), Some(2)), &[], 1024, 768);
        let pk = p.pick.as_ref().unwrap();
        assert_eq!((p.face, pk.rec.face_by, pk.rec.face_best, p.matched.clone()), (3, FaceBy::Chosen, Some(5), None));
        let best = ask_of(pk).unwrap();
        assert_eq!(best.as_dict().unwrap().at("best"), &screw_rs::store::Py::from(5i64));
        let p = place_matched(Some((None, Some(&a))), true, 5, refs, |k| (refs(k as u32), Some(2)), &[], 1024, 768);
        assert_eq!((p.face, ask_of(p.pick.as_ref().unwrap())), (5, None));
        assert!(p.reference.unwrap().moved);
    }

    #[test]
    fn record_angle_is_python_round_and_stays_below_360() {
        assert_eq!(record_angle(270.05), 270.1);
        assert_eq!(record_angle(359.95), 359.9);
        assert_eq!(record_angle(359.96), 0.0);
        assert_eq!(record_angle(0.04), 0.0);
    }

    #[test]
    fn place_matched_hands_over_the_matched_detections_in_number_order() {
        let dets = [Det { x: 1.0, y: 2.0, r: 3.0, conf: 0.5 }, Det { x: 4.0, y: 5.0, r: 6.0, conf: 0.04 }];
        let refs = |_: u32| Some(reference(vec![[0.5, 0.5, 0.02], [0.2, 0.2, 0.02]]));
        let a = answer(Some(5), true);
        let p = place_matched(Some((None, Some(&a))), false, 1, refs, |k| (refs(k as u32), Some(2)), &dets, 1024, 768);
        assert_eq!(p.face, 5);
        assert_eq!(p.matched, Some(vec![Some(dets[1]), None]));
        let r = p.reference.unwrap();
        assert!(r.moved);
        assert_eq!(r.points, vec![[0.1, 0.125, 0.02], [0.5, 0.5, 0.01]]);
        assert_eq!((p.count, p.snapped), (Some(2), None));
        let u = answer(None, false);
        let p = place_matched(Some((None, Some(&u))), false, 1, refs, |k| (refs(k as u32), Some(2)), &dets, 1024, 768);
        assert_eq!((p.face, p.matched.clone(), p.reference.map(|r| r.moved)), (1, None, Some(false)));
        let p = place_matched(None, false, 3, refs, |k| (refs(k as u32), None), &dets, 1024, 768);
        assert_eq!((p.pick, p.face, p.matched), (None, 3, None));
    }
}
