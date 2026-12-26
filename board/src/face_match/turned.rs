//! 첫 답이 확신이 아닐 때, 90, 180, 270도 돌려 찍은 면 사진으로 한 번 더 본다.
//! 입력: 첫 답과 가설들, 돌려 찍은 면 사진의 증거. 출력: 확신한 답 또는 첫 답.
//! 1) 자리가 둘뿐인 면이 둘 이상이고 돌린 사진이 모두 있을 때만 한다.
//! 2) 가설마다 각도가 가장 가까운 사진으로 증거를 다시 측정한다.
//! 3) 비교할 다른 면에도 비슷한 각도의 사진이 있어야 한다(same_light).
//! 4) 다시 고른 번호가 첫 번호와 같을 때만 받는다.

use super::hybrid::{self, AllHyps, BASE_SPOTS, SIFT_CAP, TOP_PER_FACE, W_EDGE, W_SIFT};
use super::num::{Aff, angle_of, argsort_stable};
use super::picture::{self, Pair};
use super::place;
use super::{CamEvidence, FaceAnswer, FaceLayout, FacePic, PAIR_GAP_CHOSEN, guard};
use crate::model::Det;
use std::sync::Arc;

pub const NEAR_TIE: f64 = 20.0;
pub const FAIR_SLACK: f64 = 45.0;
pub const TURNS: [u32; 3] = [90, 180, 270];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FacePhotos {
    #[default]
    Turned,
    One,
}

impl FacePhotos {
    pub fn from_setting(v: Option<&str>) -> FacePhotos {
        if v == Some("one") { FacePhotos::One } else { FacePhotos::Turned }
    }
}

#[derive(Clone, Debug)]
pub struct TurnedPic {
    pub turn: u32,
    pub place: Aff,
    pub pic: Arc<FacePic>,
}

#[derive(Clone, Debug, Default)]
pub struct Turned {
    pub faces: Vec<(u32, Vec<TurnedPic>)>,
}

impl Turned {
    pub fn new(list: Vec<(u32, TurnedPic)>) -> Turned {
        let mut faces: Vec<(u32, Vec<TurnedPic>)> = vec![];
        for (f, p) in list {
            if !TURNS.contains(&p.turn) || invert(&p.place).is_none() {
                continue;
            }
            match faces.iter_mut().find(|(g, _)| *g == f) {
                Some((_, v)) => {
                    if !v.iter().any(|q| q.turn == p.turn) {
                        v.push(p);
                    }
                }
                None => faces.push((f, vec![p])),
            }
        }
        faces.sort_by_key(|(f, _)| *f);
        for (_, v) in &mut faces {
            v.sort_by_key(|p| p.turn);
        }
        Turned { faces }
    }

    pub fn photos(&self, f: u32) -> &[TurnedPic] {
        self.faces.iter().find(|(g, _)| *g == f).map_or(&[], |(_, v)| v.as_slice())
    }

    pub fn is_empty(&self) -> bool {
        self.faces.iter().all(|(_, v)| v.is_empty())
    }

    pub fn ready(&self, layouts: &[FaceLayout]) -> bool {
        let have: Vec<(u32, Vec<u32>)> = self.faces.iter().filter(|(_, v)| !v.is_empty()).map(|(f, v)| (*f, v.iter().map(|p| p.turn).collect())).collect();
        ready_faces(&have, layouts)
    }

    fn flat(&self) -> Vec<(u32, &TurnedPic)> {
        self.faces.iter().flat_map(|(f, v)| v.iter().map(move |p| (*f, p))).collect()
    }
}

pub fn ready_faces(have: &[(u32, Vec<u32>)], layouts: &[FaceLayout]) -> bool {
    let pair_faces: Vec<u32> = layouts.iter().filter(|l| l.spots.len() == 2).map(|l| l.face).collect();
    let turns_of = |f: u32| have.iter().find(|(g, _)| *g == f).map_or(&[][..], |(_, v)| v.as_slice());
    !have.is_empty()
        && pair_faces.len() >= 2
        && have.iter().all(|(f, v)| v.is_empty() || pair_faces.contains(f))
        && pair_faces.iter().all(|&f| TURNS.iter().all(|t| turns_of(f).contains(t)))
}

pub fn compose(a: &Aff, b: &Aff) -> Aff {
    let mut o = [[0.0; 3]; 2];
    for i in 0..2 {
        for j in 0..2 {
            o[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j];
        }
        o[i][2] = (a[i][0] * b[0][2] + a[i][1] * b[1][2]) + a[i][2];
    }
    o
}

pub fn invert(m: &Aff) -> Option<Aff> {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    if det == 0.0 || !det.is_finite() || m.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let ai = [[m[1][1] / det, -m[0][1] / det], [-m[1][0] / det, m[0][0] / det]];
    let t = [-(ai[0][0] * m[0][2] + ai[0][1] * m[1][2]), -(ai[1][0] * m[0][2] + ai[1][1] * m[1][2])];
    Some([[ai[0][0], ai[0][1], t[0]], [ai[1][0], ai[1][1], t[1]]])
}

pub fn turn_diff(m: &Aff) -> f64 {
    let a = angle_of(m);
    a.min(360.0 - a)
}

pub fn cam_pairs(ev: &CamEvidence, t: &Turned) -> Vec<Vec<Pair>> {
    let flat = t.flat();
    super::par_map(&flat, |(_, p)| picture::knn_pairs(&ev.sift.desc, &p.pic.sift.desc, &p.pic.flip))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extra {
    pub photo: Option<u32>,
    pub turn_diff: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ev2 {
    pub allh: AllHyps,
    pub extras: Vec<(u32, Vec<Extra>)>,
}

impl Ev2 {
    pub fn best_turn_diff(&self, f: u32) -> Option<f64> {
        self.extras.iter().find(|(g, _)| *g == f).and_then(|(_, v)| v.first()).and_then(|e| e.turn_diff)
    }
}

struct Ref<'a> {
    pic: &'a FacePic,
    pairs: &'a [Pair],
    t: Aff,
    tinv: Aff,
    turn: u32,
}

const ID: Aff = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

pub fn nearest(tds: &[f64]) -> Vec<usize> {
    let lo = tds.iter().copied().fold(f64::INFINITY, f64::min);
    (0..tds.len()).filter(|&i| tds[i] <= lo + NEAR_TIE).collect()
}

pub fn evidence2(dets: &[Det], frame: (usize, usize), layouts: &[FaceLayout], ev: &CamEvidence, t: &Turned, pairs: &[Vec<Pair>]) -> Ev2 {
    let (w, h) = (frame.0 as f64, frame.1 as f64);
    let mut order: Vec<&FaceLayout> = layouts.iter().collect();
    order.sort_by_key(|l| l.face);
    let mut at = 0usize;
    let mut first_of: Vec<(u32, usize)> = vec![];
    for (f, v) in &t.faces {
        first_of.push((*f, at));
        at += v.len();
    }
    let faces: Vec<_> = order
        .into_iter()
        .map(|l| {
            let p: Vec<[f64; 2]> = l.spots.iter().map(|s| [s[0], s[1]]).collect();
            let r: Vec<f64> = l.spots.iter().map(|s| s[2]).collect();
            let fe = ev.faces.iter().find(|f| f.face == l.face);
            let mut refs: Vec<Ref> = vec![];
            if let Some((fe, pc)) = fe.and_then(|f| f.pic.as_deref().map(|pc| (f, pc))) {
                refs.push(Ref { pic: pc, pairs: &fe.pairs, t: ID, tinv: ID, turn: 0 });
                let base = first_of.iter().find(|(f, _)| *f == l.face).map(|(_, k)| *k);
                for (k, tp) in t.photos(l.face).iter().enumerate() {
                    if let (Some(b), Some(tinv)) = (base, invert(&tp.place)) {
                        refs.push(Ref { pic: &tp.pic, pairs: pairs.get(b + k).map_or(&[], Vec::as_slice), t: tp.place, tinv, turn: tp.turn });
                    }
                }
            }
            let seeds: Vec<Aff> = refs.iter().flat_map(|rf| picture::sift_seeds(&ev.sift, &rf.pic.sift, rf.pairs).into_iter().map(|(m, _)| compose(&m, &rf.t))).collect();
            let mut hy = place::hypotheses_for_face(l.face, &p, &r, dets, w, h, &seeds);
            hy.truncate(TOP_PER_FACE);
            let cands: Vec<Vec<(usize, f64, Aff)>> = hy
                .iter()
                .map(|g| {
                    let all: Vec<(usize, f64, Aff)> = refs.iter().enumerate().map(|(i, rf)| {
                        let m = compose(&g.m, &rf.tinv);
                        (i, turn_diff(&m), m)
                    }).collect();
                    let keep = nearest(&all.iter().map(|c| c.1).collect::<Vec<_>>());
                    all.into_iter().enumerate().filter(|(i, _)| keep.contains(i)).map(|(_, c)| c).collect()
                })
                .collect();
            (l.face, refs, hy, cands)
        })
        .collect();
    let jobs: Vec<(usize, usize, usize)> = faces.iter().enumerate().flat_map(|(i, f)| f.3.iter().enumerate().flat_map(move |(k, c)| (0..c.len()).map(move |j| (i, k, j)))).collect();
    let edges: Vec<f64> = super::par_map(&jobs, |&(i, k, j)| {
        let (ri, _, m) = &faces[i].3[k][j];
        picture::edge_sparse_xy(&ev.edges, &faces[i].1[*ri].pic.grad, m).unwrap_or(0.0)
    });
    let mut e_at = 0usize;
    let mut allh = vec![];
    let mut extras = vec![];
    for (face, refs, mut hy, cands) in faces {
        let mut ex: Vec<Extra> = vec![];
        for (g, cs) in hy.iter_mut().zip(&cands) {
            let spot_ev = g.geo - BASE_SPOTS;
            if cs.is_empty() {
                g.edge = Some(0.0);
                g.sift = Some(0);
                g.total = spot_ev + 0.0;
                ex.push(Extra { photo: None, turn_diff: None });
                continue;
            }
            let mut best: Option<(f64, f64, usize, u32, f64)> = None;
            for (ri, td, m) in cs {
                let ea = edges[e_at];
                e_at += 1;
                let rf = &refs[*ri];
                let (gp, gf) = picture::guided_count(&ev.sift, &rf.pic.sift, rf.pairs, m);
                let sf = gp + gf;
                let val = W_EDGE * ea + W_SIFT * (sf as f64 / SIFT_CAP).min(1.0);
                if best.is_none_or(|b| val > b.0) {
                    best = Some((val, ea, sf, rf.turn, *td));
                }
            }
            let (val, ea, sf, turn, td) = best.expect("후보가 있다");
            g.edge = Some(ea);
            g.sift = Some(sf);
            g.total = spot_ev + val;
            ex.push(Extra { photo: Some(turn), turn_diff: Some(td) });
        }
        let neg: Vec<f64> = hy.iter().map(|g| -g.total).collect();
        let idx = argsort_stable(&neg);
        allh.push((face, idx.iter().map(|&i| hy[i].clone()).collect()));
        extras.push((face, idx.iter().map(|&i| ex[i]).collect()));
    }
    Ev2 { allh: AllHyps { faces: allh }, extras }
}

pub fn decide2(dets: &[Det], frame: (usize, usize), layouts: &[FaceLayout], ev: &CamEvidence, t: &Turned, pairs: &[Vec<Pair>], chosen: Option<u32>) -> (FaceAnswer, Ev2) {
    let lay: Vec<(u32, &[[f64; 3]])> = layouts.iter().map(|l| (l.face, l.spots.as_slice())).collect();
    let res = guard::analyse(dets, frame, &lay);
    let e2 = evidence2(dets, frame, layouts, ev, t, pairs);
    let chosen_pair = chosen.and_then(|k| res.get(k)).is_some_and(guard::Fit::is_pair);
    let gap = if chosen_pair { PAIR_GAP_CHOSEN } else { hybrid::GAP_FACE_CHOSEN };
    let a = hybrid::decide_all(&e2.allh, true, chosen, gap);
    let g = super::guarded(a, &res, frame);
    let g = same_light(g, &res, &e2);
    (g, e2)
}

pub fn same_light(g: FaceAnswer, res: &guard::Analysis, e2: &Ev2) -> FaceAnswer {
    let Some(f) = g.face.filter(|_| g.sure) else { return g };
    if !res.get(f).is_some_and(guard::Fit::is_pair) {
        return g;
    }
    let Some(td) = e2.best_turn_diff(f) else {
        let why = format!("2-spot face: face {f} has no photo evidence | {}", g.why);
        return FaceAnswer::unsure(why, g.score);
    };
    for (other, hy) in &e2.allh.faces {
        if *other == f || hy.is_empty() || !res.get(*other).is_some_and(guard::Fit::is_pair) {
            continue;
        }
        match e2.best_turn_diff(*other) {
            Some(tg) if tg > td + FAIR_SLACK => {
                let why = format!("2-spot face: face {other} has no photo at this turn (its nearest is {tg:.0} deg away, face {f}: {td:.0}) | {}", g.why);
                return FaceAnswer::unsure(why, g.score);
            }
            Some(_) => {}
            None => {
                let why = format!("2-spot face: face {other} has no photo at this turn (no photo evidence, face {f}: {td:.0}) | {}", g.why);
                return FaceAnswer::unsure(why, g.score);
            }
        }
    }
    g
}

pub fn second_guards(b: FaceAnswer, first: Option<&AllHyps>, t: &Turned) -> FaceAnswer {
    let Some(f) = b.face.filter(|_| b.sure) else { return b };
    if t.photos(f).is_empty() {
        return FaceAnswer::unsure(format!("extra photos: face {f} has no turned photo | {}", b.why), b.score);
    }
    let mine = b.assign.as_deref().unwrap_or(&[]);
    match first.and_then(|h| h.get(f).first()) {
        None => FaceAnswer::unsure(format!("extra photos: the first pass placed no layout of face {f} | {}", b.why), b.score),
        Some(h) if !hybrid::same_numbering(&h.assign, mine) => {
            FaceAnswer::unsure(format!("extra photos: numbering {mine:?} differs from the first pass {:?} | {}", h.assign, b.why), b.score)
        }
        Some(_) => b,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub answer: FaceAnswer,
    pub second: Option<FaceAnswer>,
    pub hyps: Option<AllHyps>,
}

impl Outcome {
    pub fn from_second(&self) -> bool {
        self.second.as_ref().is_some_and(|s| s.sure)
    }
}

pub fn pair_pics_ok(ev: &CamEvidence, layouts: &[FaceLayout]) -> bool {
    layouts.iter().filter(|l| l.spots.len() == 2).all(|l| ev.faces.iter().any(|f| f.face == l.face && f.pic.is_some()))
}

pub fn decide(dets: &[Det], frame: (usize, usize), layouts: &[FaceLayout], ev: &CamEvidence, t: &Turned, chosen: Option<u32>) -> Outcome {
    decide_with(dets, frame, layouts, ev, chosen, || Some(t))
}

pub fn decide_with<T: std::ops::Deref<Target = Turned>>(dets: &[Det], frame: (usize, usize), layouts: &[FaceLayout], ev: &CamEvidence, chosen: Option<u32>, get: impl FnOnce() -> Option<T>) -> Outcome {
    let (a, allh1) = super::decide_with_hyps(dets, frame, layouts, Some(ev), chosen);
    if a.sure || !pair_pics_ok(ev, layouts) {
        return Outcome { answer: a, second: None, hyps: allh1 };
    }
    let Some(t) = get().filter(|t| t.ready(layouts)) else {
        return Outcome { answer: a, second: None, hyps: allh1 };
    };
    let t: &Turned = &t;
    let pairs = cam_pairs(ev, t);
    let (b, e2) = decide2(dets, frame, layouts, ev, t, &pairs, chosen);
    let b = second_guards(b, allh1.as_ref(), t);
    if b.sure {
        let answer = FaceAnswer { why: format!("[extra photos] {}", b.why), ..b.clone() };
        Outcome { answer, second: Some(b), hyps: Some(e2.allh) }
    } else {
        Outcome { answer: a, second: Some(b), hyps: Some(e2.allh) }
    }
}

#[cfg(test)]
mod tests {
    use super::super::place::Hyp;
    use super::*;

    fn pic() -> Arc<FacePic> {
        Arc::new(FacePic::default())
    }

    fn tp(turn: u32) -> TurnedPic {
        TurnedPic { turn, place: [[0.0, -1.0, 700.0], [1.0, 0.0, 10.0]], pic: pic() }
    }

    fn layouts() -> Vec<FaceLayout> {
        vec![
            FaceLayout { face: 1, spots: vec![[100.0, 100.0, 20.0], [300.0, 100.0, 20.0], [100.0, 300.0, 20.0]] },
            FaceLayout { face: 3, spots: vec![[330.0, 380.0, 30.0], [690.0, 400.0, 30.0]] },
            FaceLayout { face: 5, spots: vec![[350.0, 300.0, 30.0], [700.0, 285.0, 30.0]] },
        ]
    }

    #[test]
    fn face_photos_setting() {
        assert_eq!(FacePhotos::from_setting(None), FacePhotos::Turned);
        assert_eq!(FacePhotos::from_setting(Some("turned")), FacePhotos::Turned);
        assert_eq!(FacePhotos::from_setting(Some("x")), FacePhotos::Turned);
        assert_eq!(FacePhotos::from_setting(Some("one")), FacePhotos::One);
    }

    #[test]
    fn compose_and_invert_are_affine_algebra() {
        let a: Aff = [[0.9, -0.3, 12.0], [0.25, 1.1, -7.0]];
        let b: Aff = [[0.0, -1.0, 700.0], [1.0, 0.0, 10.0]];
        let ab = compose(&a, &b);
        let p = [33.0, 71.0];
        let q = super::super::num::apply(&a, super::super::num::apply(&b, p));
        let r = super::super::num::apply(&ab, p);
        assert!((q[0] - r[0]).abs() < 1e-9 && (q[1] - r[1]).abs() < 1e-9);
        let i = compose(&a, &invert(&a).unwrap());
        for (x, y) in i.iter().flatten().zip(ID.iter().flatten()) {
            assert!((x - y).abs() < 1e-12, "{i:?}");
        }
        assert_eq!(compose(&a, &ID), a);
        assert_eq!(invert(&ID), Some(ID));
        assert_eq!(invert(&[[1.0, 2.0, 0.0], [2.0, 4.0, 0.0]]), None);
        assert_eq!(invert(&[[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0]]), None);
    }

    #[test]
    fn turn_diff_is_distance_from_zero() {
        let rot = |deg: f64| -> Aff {
            let t = deg.to_radians();
            [[t.cos(), -t.sin(), 0.0], [t.sin(), t.cos(), 0.0]]
        };
        for (d, want) in [(0.0, 0.0), (10.0, 10.0), (350.0, 10.0), (180.0, 180.0), (270.0, 90.0)] {
            assert!((turn_diff(&rot(d)) - want).abs() < 1e-9, "{d}");
        }
    }

    #[test]
    fn turned_new_sorts_dedups_and_drops_bad_entries() {
        let bad_place = TurnedPic { turn: 90, place: [[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]], pic: pic() };
        let t = Turned::new(vec![(5, tp(270)), (3, tp(180)), (3, tp(90)), (3, tp(90)), (5, tp(45)), (5, bad_place), (5, tp(90))]);
        let turns = |f| t.photos(f).iter().map(|p| p.turn).collect::<Vec<_>>();
        assert_eq!(t.faces.iter().map(|(f, _)| *f).collect::<Vec<_>>(), vec![3, 5]);
        assert_eq!(turns(3), vec![90, 180]);
        assert_eq!(turns(5), vec![90, 270]);
        assert!(t.photos(1).is_empty());
    }

    #[test]
    fn ready_needs_every_two_spot_face_at_all_three_turns() {
        let ls = layouts();
        let all = |faces: &[u32]| Turned::new(faces.iter().flat_map(|&f| TURNS.iter().map(move |&a| (f, tp(a)))).collect());
        assert!(all(&[3, 5]).ready(&ls));
        assert!(!all(&[3]).ready(&ls), "5면 사진이 없으면 3면이 사진 덕에 이긴다");
        assert!(!Turned::default().ready(&ls));
        let mut t = all(&[3, 5]);
        t.faces[1].1.pop();
        assert!(!t.ready(&ls), "5면 270 이 없다");
        assert!(!all(&[1, 3, 5]).ready(&ls), "1면 (자리 셋) 의 사진");
        assert!(!all(&[1]).ready(&[ls[0].clone()]));
        assert!(!all(&[3]).ready(&ls[..2]));
        let mut t = all(&[3, 5]);
        t.faces.push((1, vec![]));
        assert!(t.ready(&ls));
    }

    #[test]
    fn ready_faces_is_the_same_rule_on_turn_lists() {
        let ls = layouts();
        let both = vec![(3, vec![90, 180, 270]), (5, vec![90, 180, 270])];
        assert!(ready_faces(&both, &ls));
        assert!(!ready_faces(&both[..1], &ls), "5면 재등록 (5면 사진이 낡음): 3면 사진도 쓰지 않는다");
        assert!(!ready_faces(&[(3, vec![90, 180, 270]), (5, vec![90, 270])], &ls));
        assert!(!ready_faces(&[(3, vec![90, 180, 270]), (5, vec![90, 180, 270]), (1, vec![90])], &ls));
        assert!(!ready_faces(&[], &ls));
    }

    #[test]
    fn nearest_keeps_the_photos_within_near_tie_of_the_nearest_turn() {
        assert_eq!(nearest(&[170.0, 10.0, 25.0, 95.0]), vec![1, 2]);
        assert_eq!(nearest(&[10.0, 10.0 + NEAR_TIE, 10.0 + NEAR_TIE + 1e-9]), vec![0, 1]);
        assert_eq!(nearest(&[0.0]), vec![0]);
        assert!(nearest(&[]).is_empty());
    }

    fn ev2(tds: &[(u32, Option<f64>)]) -> Ev2 {
        Ev2 {
            allh: AllHyps { faces: tds.iter().map(|(f, _)| (*f, vec![hyp(*f, vec![Some(0), Some(1)])])).collect() },
            extras: tds.iter().map(|(f, td)| (*f, vec![Extra { photo: td.map(|_| 180), turn_diff: *td }])).collect(),
        }
    }

    fn pairs_res(faces: &[u32]) -> guard::Analysis {
        guard::Analysis { faces: faces.iter().map(|&f| (f, guard::Fit::Pair { n: 2, best: None, ok: true })).collect() }
    }

    #[test]
    fn same_light_guard_stops_a_face_that_wins_only_by_its_photos() {
        let res = pairs_res(&[3, 5]);
        let g = same_light(sure(3, vec![Some(0), Some(1)]), &res, &ev2(&[(3, Some(5.0)), (5, Some(175.0))]));
        assert!(!g.sure && g.face.is_none() && g.assign.is_none(), "{g:?}");
        assert!(g.why.starts_with("2-spot face: face 5 has no photo at this turn (its nearest is 175 deg away, face 3: 5)"), "{}", g.why);
        assert!(same_light(sure(3, vec![Some(0), Some(1)]), &res, &ev2(&[(3, Some(5.0)), (5, Some(50.0))])).sure);
        assert!(!same_light(sure(3, vec![Some(0), Some(1)]), &res, &ev2(&[(3, Some(5.0)), (5, Some(50.001))])).sure);
        let mut res3 = pairs_res(&[3]);
        res3.faces.push((5, guard::Fit::Multi { n: 3, places: vec![], ok: true }));
        assert!(same_light(sure(3, vec![Some(0), Some(1)]), &res3, &ev2(&[(3, Some(5.0)), (5, Some(175.0))])).sure);
        let mut e = ev2(&[(3, Some(5.0)), (5, Some(175.0))]);
        e.allh.faces[1].1.clear();
        assert!(same_light(sure(3, vec![Some(0), Some(1)]), &res, &e).sure);
        let u = FaceAnswer::unsure("x".into(), 1.0);
        assert_eq!(same_light(u.clone(), &res, &ev2(&[(3, Some(5.0)), (5, Some(175.0))])), u);
        let mut res1 = pairs_res(&[3, 5]);
        res1.faces.push((1, guard::Fit::Multi { n: 3, places: vec![], ok: true }));
        let a1 = sure(1, vec![Some(0), Some(1), Some(2)]);
        assert_eq!(same_light(a1.clone(), &res1, &ev2(&[(1, Some(0.0)), (3, Some(175.0)), (5, Some(175.0))])), a1);
    }

    #[test]
    fn same_light_guard_counts_a_face_without_photo_evidence_as_no_photo() {
        let res = pairs_res(&[3, 5]);
        let g = same_light(sure(3, vec![Some(0), Some(1)]), &res, &ev2(&[(3, Some(5.0)), (5, None)]));
        assert!(!g.sure && g.why.contains("face 5 has no photo at this turn (no photo evidence"), "{}", g.why);
        let g = same_light(sure(3, vec![Some(0), Some(1)]), &res, &ev2(&[(3, None), (5, Some(5.0))]));
        assert!(!g.sure && g.why.contains("face 3 has no photo evidence"), "{}", g.why);
    }

    #[test]
    fn decide_skips_pass_two_without_pair_face_pictures_and_asks_for_photos_only_when_needed() {
        let ls = layouts();
        let mut ev = CamEvidence { faces: ls.iter().map(|l| super::super::FaceEvidence { face: l.face, pic: Some(pic()), pairs: vec![] }).collect(), ..CamEvidence::default() };
        assert!(pair_pics_ok(&ev, &ls));
        ev.faces[2].pic = None;
        assert!(!pair_pics_ok(&ev, &ls), "5면의 0 도 사진 증거가 없다");
        ev.faces[2].pic = Some(pic());
        ev.faces[0].pic = None;
        assert!(pair_pics_ok(&ev, &ls), "자리 셋 이상인 면은 보지 않는다");
        let one = vec![ls[0].clone()];
        let dets: Vec<Det> = one[0].spots.iter().map(|q| Det { x: q[0], y: q[1], r: q[2], conf: 0.8 }).collect();
        let a = super::super::decide(&dets, (1024, 768), &one, Some(&ev), None);
        let mut asked = 0;
        let o = decide_with(&dets, (1024, 768), &one, &ev, None, || {
            asked += 1;
            None::<&Turned>
        });
        assert_eq!(o.answer, a);
        assert_eq!(asked, usize::from(!a.sure));
        let dets2: Vec<Det> = ls[1].spots.iter().map(|q| Det { x: q[0], y: q[1], r: q[2], conf: 0.8 }).collect();
        for (pic5, want) in [(true, 1), (false, 0)] {
            let mut ev = ev.clone();
            ev.faces[0].pic = Some(pic());
            ev.faces[2].pic = pic5.then(pic);
            let mut asked = 0;
            let o = decide_with(&dets2, (1024, 768), &ls, &ev, None, || {
                asked += 1;
                None::<&Turned>
            });
            assert!(!o.answer.sure && o.second.is_none());
            assert_eq!(asked, want, "5면 사진 증거 {pic5}");
        }
    }

    fn hyp(face: u32, assign: Vec<Option<usize>>) -> Hyp {
        Hyp { face, m: ID, pred: vec![[0.0, 0.0]; assign.len()], rexp: vec![20.0; assign.len()], assign, geo: 2.0, n: 2, miss: 0, off: 0, angle: 0.0, edge: Some(0.5), sift: Some(3), total: 2.0 }
    }

    fn sure(face: u32, assign: Vec<Option<usize>>) -> FaceAnswer {
        FaceAnswer { face: Some(face), sure: true, angle: Some(180.0), spots: Some(vec![[1.0, 2.0, 3.0]; assign.len()]), assign: Some(assign), score: 3.0, why: "3면".into() }
    }

    #[test]
    fn second_pass_answers_only_faces_with_turned_photos() {
        let t = Turned::new(TURNS.iter().flat_map(|&a| [(3, tp(a)), (5, tp(a))]).collect());
        let first = AllHyps { faces: vec![(1, vec![hyp(1, vec![Some(0), Some(1), Some(2)])]), (3, vec![hyp(3, vec![Some(0), Some(1)])])] };
        let b = second_guards(sure(1, vec![Some(0), Some(1), Some(2)]), Some(&first), &t);
        assert!(!b.sure && b.face.is_none(), "{b:?}");
        assert!(b.why.contains("no turned photo"));
        let b = second_guards(sure(3, vec![Some(0), Some(1)]), Some(&first), &t);
        assert!(b.sure, "{b:?}");
    }

    #[test]
    fn second_pass_may_not_contradict_the_first_numbering() {
        let t = Turned::new(TURNS.iter().map(|&a| (3, tp(a))).collect());
        let first = AllHyps { faces: vec![(3, vec![hyp(3, vec![Some(0), Some(1)]), hyp(3, vec![Some(1), Some(0)])])] };
        let b = second_guards(sure(3, vec![Some(1), Some(0)]), Some(&first), &t);
        assert!(!b.sure && b.spots.is_none() && b.assign.is_none(), "{b:?}");
        assert!(b.why.contains("differs from the first pass"));
        assert!(second_guards(sure(3, vec![Some(0), Some(1)]), Some(&first), &t).sure);
        assert!(second_guards(sure(3, vec![Some(0), None]), Some(&first), &t).sure);
        let none = AllHyps { faces: vec![(3, vec![])] };
        assert!(!second_guards(sure(3, vec![Some(0), Some(1)]), Some(&none), &t).sure);
        assert!(!second_guards(sure(3, vec![Some(0), Some(1)]), None, &t).sure);
        let u = FaceAnswer::unsure("x".into(), 1.0);
        assert_eq!(second_guards(u.clone(), Some(&first), &t), u);
    }

    #[test]
    fn without_ready_turned_photos_the_answer_is_the_first_pass() {
        let ls = layouts();
        let ev = CamEvidence { faces: ls.iter().map(|l| super::super::FaceEvidence { face: l.face, pic: Some(pic()), pairs: vec![] }).collect(), ..CamEvidence::default() };
        let dets: Vec<Det> = ls[1].spots.iter().map(|q| Det { x: q[0], y: q[1], r: q[2], conf: 0.8 }).collect();
        let only3 = Turned::new(TURNS.iter().map(|&a| (3, tp(a))).collect());
        for t in [Turned::default(), only3] {
            let o = decide(&dets, (1024, 768), &ls, &ev, &t, None);
            assert_eq!(o.answer, super::super::decide(&dets, (1024, 768), &ls, Some(&ev), None));
            assert_eq!(o.second, None);
            assert!(!o.from_second());
        }
    }
}
