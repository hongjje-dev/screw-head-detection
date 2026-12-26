//! 나사 배치 점수와 사진 증거를 더해 면과 번호를 고른다.
//! 입력: 면마다의 가설과 사진 증거. 출력: 가장 좋은 가설과 확신 여부.
//! 1) 면마다 위쪽 가설 몇 개에 배치 점수, 가장자리 방향, SIFT 짝의 수를 더한다.
//! 2) 합이 가장 큰 가설을 고른다. 사람이 고른 면이 있으면 그 면을 먼저 본다.
//! 3) 맞은 자리 수와 가장자리 점수가 하한을 넘어야 한다.
//! 4) 번호가 다른 놓임과 다른 면의 1등보다 점수가 충분히 높을 때만 확신한다.

use super::num::py_mod;
use super::picture::{self, Pair};
use super::place::{self, Hyp};
use super::{CamEvidence, FaceLayout};
use crate::model::Det;

pub const TOP_PER_FACE: usize = 6;
pub const BASE_SPOTS: f64 = 2.0;
pub const W_EDGE: f64 = 4.0;
pub const W_SIFT: f64 = 1.0;
pub const SIFT_CAP: f64 = 20.0;
pub const MIN_SPOTS: usize = 3;
pub const EDGE_MIN: f64 = 0.25;
pub const GAP_SAME: f64 = 0.8;
pub const GAP_FACE: f64 = 0.8;
pub const GAP_FACE_CHOSEN: f64 = 0.6;
pub const NOIMG_GAP: f64 = 1.0;
pub const ANG_SAME: f64 = 12.0;
pub const POS_SAME: f64 = 0.5;

#[derive(Clone, Debug, PartialEq)]
pub struct AllHyps {
    pub faces: Vec<(u32, Vec<Hyp>)>,
}

impl AllHyps {
    pub fn get(&self, f: u32) -> &[Hyp] {
        self.faces.iter().find(|(g, _)| *g == f).map_or(&[], |(_, h)| h.as_slice())
    }
}

pub fn same_numbering(a: &[Option<usize>], b: &[Option<usize>]) -> bool {
    for (x, y) in a.iter().zip(b) {
        if let (Some(x), Some(y)) = (x, y) {
            if x != y {
                return false;
            }
        }
    }
    let map = |v: &[Option<usize>]| {
        let mut m: Vec<(usize, usize)> = vec![];
        for (k, x) in v.iter().enumerate() {
            if let Some(x) = x {
                match m.iter_mut().find(|(s, _)| s == x) {
                    Some(e) => e.1 = k,
                    None => m.push((*x, k)),
                }
            }
        }
        m
    };
    let (sa, sb) = (map(a), map(b));
    sa.iter().all(|(x, k)| sb.iter().find(|(s, _)| s == x).is_none_or(|(_, kb)| kb == k))
}

fn same_place(h1: &Hyp, h2: &Hyp) -> bool {
    let da = (py_mod(h1.angle - h2.angle + 180.0, 360.0) - 180.0).abs();
    let d: Vec<f64> = h1.pred.iter().zip(&h2.pred).zip(&h1.rexp).map(|((p, q), r)| (p[0] - q[0]).hypot(p[1] - q[1]) / r).collect();
    let disp = super::num::np_mean(&d);
    da <= ANG_SAME && disp <= POS_SAME
}

pub fn evidence(dets: &[Det], frame: (usize, usize), layouts: &[FaceLayout], ev: Option<&CamEvidence>) -> AllHyps {
    let (w, h) = (frame.0 as f64, frame.1 as f64);
    let mut order: Vec<&FaceLayout> = layouts.iter().collect();
    order.sort_by_key(|l| l.face);
    let faces = order
        .into_iter()
        .map(|l| {
            let p: Vec<[f64; 2]> = l.spots.iter().map(|s| [s[0], s[1]]).collect();
            let r: Vec<f64> = l.spots.iter().map(|s| s[2]).collect();
            let fe = ev.and_then(|e| e.faces.iter().find(|f| f.face == l.face));
            let pic = fe.and_then(|f| f.pic.as_deref());
            let pairs: &[Pair] = fe.map_or(&[], |f| f.pairs.as_slice());
            let seeds: Vec<super::num::Aff> = match (ev, pic) {
                (Some(e), Some(pc)) => picture::sift_seeds(&e.sift, &pc.sift, pairs).into_iter().map(|(m, _)| m).collect(),
                _ => vec![],
            };
            let mut hy = place::hypotheses_for_face(l.face, &p, &r, dets, w, h, &seeds);
            hy.truncate(TOP_PER_FACE);
            (l, pic, pairs, hy)
        })
        .collect::<Vec<_>>();
    let jobs: Vec<(usize, usize)> = faces.iter().enumerate().flat_map(|(i, f)| (0..f.3.len()).map(move |k| (i, k))).collect();
    let edges: Vec<Option<f64>> = match ev {
        Some(e) => super::par_map(&jobs, |&(i, k)| faces[i].1.and_then(|pc| picture::edge_sparse_xy(&e.edges, &pc.grad, &faces[i].3[k].m))),
        None => vec![None; jobs.len()],
    };
    let mut at = 0;
    let faces = faces
        .into_iter()
        .map(|(l, pic, pairs, mut hy)| {
            for g in hy.iter_mut() {
                g.total = g.geo - BASE_SPOTS;
                if let Some(e) = ev {
                    let edge = edges[at].unwrap_or(0.0);
                    g.edge = Some(edge);
                    g.total += W_EDGE * edge;
                    let (gp, gf) = pic.map_or((0, 0), |pc| picture::guided_count(&e.sift, &pc.sift, pairs, &g.m));
                    g.sift = Some(gp + gf);
                    g.total += W_SIFT * ((gp + gf) as f64 / SIFT_CAP).min(1.0);
                }
                at += 1;
            }
            let neg: Vec<f64> = hy.iter().map(|g| -g.total).collect();
            let hy = super::num::argsort_stable(&neg).into_iter().map(|i| hy[i].clone()).collect();
            (l.face, hy)
        })
        .collect();
    AllHyps { faces }
}

pub fn decide(allh: &AllHyps, face: u32, have_image: bool, chosen: bool, gap_chosen: f64) -> (Option<&Hyp>, bool, String) {
    let hy = allh.get(face);
    let Some(best) = hy.first() else { return (None, false, format!("{face}면: 나사 배치가 맞는 자리가 없음")) };
    let n = best.assign.len();
    let need = n.min(MIN_SPOTS);
    if best.n < need {
        return (Some(best), false, format!("{face}면: 나사 자리 {}곳만 나사 위 (모자람)", best.n));
    }
    if !have_image && n < MIN_SPOTS {
        return (Some(best), false, format!("{face}면은 자리 {n}곳: 사진 없이는 닮은 면과 반 바퀴를 가릴 수 없음"));
    }
    if have_image && best.edge.unwrap_or(0.0) < EDGE_MIN {
        return (Some(best), false, format!("{face}면: 모서리 방향 맞음 {:.2} 뿐", best.edge.unwrap_or(0.0)));
    }
    let gap_same = if have_image { GAP_SAME } else { NOIMG_GAP };
    if let Some(r) = hy[1..].iter().find(|h| !same_numbering(&h.assign, &best.assign) && !same_place(h, best)) {
        if best.total - r.total < gap_same {
            return (Some(best), false, format!("{face}면: 다르게 번호 붙인 자리({:.0}도)와 점수가 가까움 {:.2} 대 {:.2}", r.angle, best.total, r.total));
        }
    }
    let gap_face = if have_image { if chosen { gap_chosen } else { GAP_FACE } } else { NOIMG_GAP };
    let mut others: Option<(f64, u32)> = None;
    for (g, h) in &allh.faces {
        if *g == face {
            continue;
        }
        if let Some(t) = h.first() {
            let c = (t.total, *g);
            if others.is_none_or(|o| c.0 > o.0 || (c.0 == o.0 && c.1 > o.1)) {
                others = Some(c);
            }
        }
    }
    if let Some((t2, g2)) = others {
        if best.total - t2 < gap_face {
            return (Some(best), false, format!("{face}면 {:.2} 대 {g2}면 {t2:.2}: 차이가 작아 확신 못 함", best.total));
        }
    }
    let sift = best.sift.map_or("-".to_string(), |s| s.to_string());
    let edge = best.edge.map_or("-".to_string(), |e| format!("{e:.2}"));
    (Some(best), true, format!("{face}면 {:.0}도 돌아감: 자리 {}/{n}곳 나사 위, 모서리 방향 {edge}, SIFT {sift}, 합 {:.2}", best.angle, best.n, best.total))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub face: Option<u32>,
    pub sure: bool,
    pub spots: Option<Vec<[f64; 3]>>,
    pub assign: Option<Vec<Option<usize>>>,
    pub angle: Option<f64>,
    pub score: f64,
    pub why: String,
}

fn answer(face: Option<u32>, h: Option<&Hyp>, sure: bool, why: String) -> Answer {
    match h {
        Some(h) if sure => Answer {
            face,
            sure: true,
            spots: Some(h.pred.iter().zip(&h.rexp).map(|(p, r)| [p[0], p[1], *r]).collect()),
            assign: Some(h.assign.clone()),
            angle: Some(h.angle),
            score: h.total,
            why,
        },
        _ => Answer { face: if sure { face } else { None }, sure: false, spots: None, assign: None, angle: None, score: h.map_or(0.0, |h| h.total), why },
    }
}

pub fn decide_all(allh: &AllHyps, have_image: bool, chosen: Option<u32>, gap_chosen: f64) -> Answer {
    let mut tops: Vec<(f64, u32)> = allh.faces.iter().filter_map(|(f, h)| h.first().map(|b| (b.total, *f))).collect();
    tops.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    let Some(&(_, f1)) = tops.first() else { return answer(None, None, false, "어느 면도 나사 배치가 맞지 않음".into()) };
    if let Some(k) = chosen {
        let (h, sure, why) = decide(allh, k, have_image, true, gap_chosen);
        if sure {
            return answer(Some(k), h, true, why);
        }
        if f1 != k {
            let (h2, sure2, why2) = decide(allh, f1, have_image, false, gap_chosen);
            if sure2 {
                return answer(Some(f1), h2, true, format!("{k}면이 아님: {why2}"));
            }
        }
        return answer(None, h, false, why);
    }
    let (h, sure, why) = decide(allh, f1, have_image, false, gap_chosen);
    answer(Some(f1), h, sure, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_numbering_needs_no_screw_with_two_numbers() {
        assert!(same_numbering(&[Some(1), Some(2), None], &[Some(1), None, Some(3)]));
        assert!(!same_numbering(&[Some(1), Some(2)], &[Some(2), Some(1)]));
        assert!(!same_numbering(&[Some(1), None], &[None, Some(1)]));
        assert!(same_numbering(&[None, None], &[Some(4), Some(5)]));
    }
}
