//! 흰 펜 선 읽기(새 방식)의 입구. 같은 나사를 조금씩 바꿔 여러 번 읽고, 답이 모일 때만 믿는다.
//! 입력: 사진, 나사 원. 출력: Measure(각도, 머리 축, 몸 방향, 선이 중심에서 벗어난 거리).
//! 1) centre 로 나사 중심을 다시 맞춘다.
//! 2) 기본 한 번에 중심 이동 4가지, 반지름 2가지, 문턱 2가지를 더해 9번 읽는다(single).
//! 3) 거의 모두 읽혀야 하고, 각도의 원형 중앙값을 답으로 한다.
//! 4) 가장 먼 값과의 차이가 작고 선이 가늘면 ok, 조금 크면 어림, 더 크거나 약하면 못 읽음이다.
//! 5) 머리의 칠이 몸의 칠보다 뚜렷이 어두우면 버린다.
//! measure_pen 은 설정과 펜 색을 보고 이 방식과 angle 가운데 하나를 고른다.

pub mod centre;
pub mod img;
pub mod num;
pub mod onestroke;
pub mod prep;
pub mod single;
pub mod trig;

use crate::angle::{self, Pen};
use crate::cv::Image;
use crate::model::{Measure, Status, round_to};
use num::fold;
use prep::{Prep, RADIUS, SHIFT};
use single::{Fit, Single, Why};

pub const LEVELS: f64 = 0.20;
pub const MIN_VALID: usize = 8;
pub const AGREE_OK: f64 = 6.0;
pub const AGREE_EST: f64 = 10.0;
pub const MIN_Q: f64 = 0.35;

pub fn perturbations() -> [(f64, f64, f64, f64, f64); 9] {
    [
        (0.0, 0.0, 1.0, 1.0, 1.0),
        (SHIFT, 0.0, 1.0, 1.0, 1.0),
        (-SHIFT, 0.0, 1.0, 1.0, 1.0),
        (0.0, SHIFT, 1.0, 1.0, 1.0),
        (0.0, -SHIFT, 1.0, 1.0, 1.0),
        (0.0, 0.0, 1.0 - RADIUS, 1.0, 1.0),
        (0.0, 0.0, 1.0 + RADIUS, 1.0, 1.0),
        (0.0, 0.0, 1.0, 1.0 - LEVELS, 1.0 - LEVELS),
        (0.0, 0.0, 1.0, 1.0 + LEVELS, 1.0 + LEVELS),
    ]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineStatus {
    Ok,
    Est,
    #[default]
    None,
}

impl LineStatus {
    pub fn text(self) -> &'static str {
        match self {
            LineStatus::Ok => "ok",
            LineStatus::Est => "est",
            LineStatus::None => "none",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintLine {
    pub x: f64,
    pub y: f64,
    pub axis: f64,
    pub mass: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub status: LineStatus,
    pub turn: Option<f64>,
    pub head_axis: Option<f64>,
    pub body_axis: Option<f64>,
    pub quality: f64,
    pub spread: Option<f64>,
    pub qmin: Option<f64>,
    pub grey: Option<f64>,
    pub why: String,
    pub shift: (f64, f64),
    pub round: f64,
    pub head: Option<PaintLine>,
    pub body: Option<PaintLine>,
}

pub fn circ_median(vals: &[f64]) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for &v in vals {
        let s = vals.iter().fold(0.0, |s, &u| s + fold(v - u).abs());
        if best.is_none_or(|(_, bs)| s < bs) {
            best = Some((v, s));
        }
    }
    best.map(|(v, _)| v)
}

pub fn decide(rs: &[Single]) -> Reading {
    let valid: Vec<&Single> = rs.iter().filter(|q| q.turn.is_some()).collect();
    let Some(first) = rs.first() else { return Reading::default() };
    if first.turn.is_none() || valid.len() < MIN_VALID {
        let why = match first.why {
            Why::Read => format!("perturbed readings missing: {}", rs.iter().find(|q| q.turn.is_none()).map_or("", |q| q.why.text())),
            w => w.text().to_string(),
        };
        return Reading { why, ..Default::default() };
    }
    let turns: Vec<f64> = valid.iter().filter_map(|q| q.turn).collect();
    let Some(med) = circ_median(&turns) else { return Reading::default() };
    let spread = turns.iter().fold(f64::NEG_INFINITY, |m, t| m.max(fold(t - med).abs()));
    let qmin = valid.iter().fold(f64::INFINITY, |m, q| m.min(q.q_head.min(q.q_body)));
    let base = Reading { spread: Some(spread), qmin: Some(qmin), ..Default::default() };
    if spread > AGREE_EST || qmin < MIN_Q {
        let why = if spread > AGREE_EST { format!("readings disagree ({spread:.1} deg)") } else { "weak".to_string() };
        return Reading { why, ..base };
    }
    let grey = onestroke::min_ratio(valid.iter().map(|q| onestroke::grey_ratio(q.head_grey, q.body_grey)));
    let base = Reading { grey, ..base };
    if grey.is_some_and(onestroke::head_darker) {
        return Reading { why: onestroke::DARKER_HEAD.to_string(), ..base };
    }
    let Some(mid) = valid.iter().find(|q| q.turn == Some(med)) else { return base };
    let line = |f: &Fit| PaintLine { x: mid.cx + f.mx, y: mid.cy + f.my, axis: f.axis, mass: f.m };
    Reading {
        status: if spread <= AGREE_OK && mid.clean { LineStatus::Ok } else { LineStatus::Est },
        turn: Some(med),
        head_axis: mid.head.map(|f| f.axis),
        body_axis: mid.body.map(|f| f.axis),
        quality: (1.0 - spread / AGREE_EST).max(0.0) * qmin,
        head: mid.head.as_ref().map(line),
        body: mid.body.as_ref().map(line),
        ..base
    }
}

pub fn singles(img: &Image, cx: f64, cy: f64, r: f64) -> Vec<Single> {
    let Some(p) = Prep::new(img, cx, cy, r) else { return vec![] };
    let base = p.polar(cx, cy);
    let all = perturbations();
    let mut rs: Vec<Single> = Vec::with_capacity(all.len());
    for (sx, sy, kr, hl, bl) in all {
        let (x, y) = (cx + sx * r, cy + sy * r);
        let moved = (sx != 0.0 || sy != 0.0).then(|| p.polar(x, y));
        rs.push(single::single(&p, moved.as_ref().unwrap_or(&base), x, y, r * kr, hl, bl));
        let failed = rs.iter().filter(|q| q.turn.is_none()).count();
        if failed > all.len() - MIN_VALID || rs[0].turn.is_none() {
            break;
        }
    }
    rs
}

pub fn read_circle(img: &Image, cx: f64, cy: f64, r: f64) -> Reading {
    decide(&singles(img, cx, cy, r))
}

pub fn read(img: &Image, cx: f64, cy: f64, r: f64) -> Reading {
    if img.bgr.len() < img.w.saturating_mul(img.h).saturating_mul(3) {
        return Reading::default();
    }
    let (x, y, round) = centre::refined(img, cx, cy, r);
    Reading { shift: (x - cx, y - cy), round, ..read_circle(img, x, y, r) }
}

pub fn est_reason(rd: &Reading) -> Option<&'static str> {
    match rd.status {
        LineStatus::Est if rd.spread.is_some_and(|s| s > AGREE_OK) => Some("spread"),
        LineStatus::Est => Some("wide"),
        _ => None,
    }
}

pub fn line_offset(line: &PaintLine, dir: f64, cx: f64, cy: f64) -> f64 {
    let (s, c) = dir.to_radians().sin_cos();
    -s * (line.x - cx) + c * (line.y - cy)
}

pub fn body_direction(line: &PaintLine, cx: f64, cy: f64) -> f64 {
    let (s, c) = line.axis.to_radians().sin_cos();
    if c * (line.x - cx) + s * (line.y - cy) >= 0.0 { line.axis } else { line.axis + 180.0 }
}

pub fn to_measure(rd: &Reading, cx: f64, cy: f64) -> Measure {
    let (Some(turn), Some(head), Some(body), true) = (rd.turn, rd.head, rd.body, rd.status != LineStatus::None) else {
        return Measure { status: Status::Partial, ..Default::default() };
    };
    let body_dir = body_direction(&body, cx, cy);
    Measure {
        status: Status::Ok,
        head_px: head.mass.round() as u32,
        body_px: body.mass.round() as u32,
        turn: Some(round_to(turn, 1)),
        head_axis: Some(round_to(head.axis, 1)),
        body_dir: Some(round_to(body_dir, 1) % 360.0),
        est: est_reason(rd).map(str::to_string),
        off: Some([round_to(line_offset(&head, head.axis, cx, cy), 1), round_to(line_offset(&body, body_dir, cx, cy), 1)]),
        ..Default::default()
    }
}

pub fn measure(img: &Image, cx: f64, cy: f64, r: f64) -> Measure {
    to_measure(&read(img, cx, cy, r), cx, cy)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reader {
    #[default]
    New,
    Old,
}

impl Reader {
    pub fn from_setting(v: Option<&str>) -> Reader {
        if v == Some("old") { Reader::Old } else { Reader::New }
    }
}

pub fn measure_pen(reader: Reader, img: &Image, cx: f64, cy: f64, r: f64, pen: &Pen, p: &angle::Params) -> Measure {
    match (reader, pen) {
        (Reader::New, Pen::White) => measure(img, cx, cy, r),
        _ => angle::measure(img, cx, cy, r, pen, p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(turn: Option<f64>, q: f64, clean: bool, why: Why) -> Single {
        let f = Fit { m: 30.0, mx: 2.0, my: -1.0, axis: 70.0, long: 5.0, short: 1.0 };
        Single {
            turn,
            why,
            q_head: q,
            q_body: 1.0,
            clean,
            head: turn.map(|_| f),
            body: turn.map(|t| Fit { axis: 70.0 - t, mx: 30.0, my: 4.0, ..f }),
            cx: 100.0,
            cy: 200.0,
            head_grey: 120.0,
            body_grey: 100.0,
        }
    }

    fn nine(turns: [f64; 9]) -> Vec<Single> {
        turns.iter().map(|&t| one(Some(t), 0.9, true, Why::Read)).collect()
    }

    #[test]
    fn perturbations_change_one_thing_at_a_time() {
        let p = perturbations();
        assert_eq!(p[0], (0.0, 0.0, 1.0, 1.0, 1.0));
        assert_eq!((p[1].0, p[2].0, p[3].1, p[4].1), (0.07, -0.07, 0.07, -0.07));
        assert_eq!((p[5].2, p[6].2, p[7].3, p[8].4), (0.94, 1.06, 0.8, 1.2));
        assert!(p.iter().skip(1).all(|q| ((q.0 != 0.0) as u8 + (q.1 != 0.0) as u8 + (q.2 != 1.0) as u8 + (q.3 != 1.0) as u8) == 1));
    }

    #[test]
    fn circ_median_wraps_at_180() {
        assert_eq!(circ_median(&[10.0, 12.0, 50.0]), Some(12.0));
        assert_eq!(circ_median(&[-89.0, 89.0, 88.0]), Some(89.0));
        assert_eq!(circ_median(&[5.0, 5.0, 7.0, 7.0]), Some(5.0));
        assert_eq!(circ_median(&[]), None);
    }

    #[test]
    fn decide_ok_needs_agreement_and_thin_lines() {
        let rd = decide(&nine([60.0, 60.5, 59.5, 61.0, 60.2, 60.1, 59.9, 60.3, 60.4]));
        assert_eq!((rd.status, rd.turn, rd.spread, rd.qmin), (LineStatus::Ok, Some(60.2), Some(0.7999999999999972), Some(0.9)));
        assert!((rd.quality - (1.0 - 0.8 / 10.0) * 0.9).abs() < 1e-12);
        assert_eq!((rd.head_axis, rd.body_axis), (Some(70.0), Some(70.0 - 60.2)));
        assert_eq!(rd.head, Some(PaintLine { x: 102.0, y: 199.0, axis: 70.0, mass: 30.0 }));
        assert_eq!(est_reason(&rd), None);
        let mut rs = nine([60.0; 9]);
        rs[0].clean = false;
        let rd = decide(&rs);
        assert_eq!((rd.status, est_reason(&rd)), (LineStatus::Est, Some("wide")));
        let rd = decide(&nine([60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 67.0]));
        assert_eq!((rd.status, rd.spread, est_reason(&rd)), (LineStatus::Est, Some(7.0), Some("spread")));
        let rd = decide(&nine([60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 71.0]));
        assert_eq!((rd.status, rd.turn, rd.why.as_str(), rd.spread), (LineStatus::None, None, "readings disagree (11.0 deg)", Some(11.0)));
    }

    #[test]
    fn decide_none_when_readings_are_missing_or_weak() {
        let rd = decide(&[one(None, 0.0, false, Why::Washed)]);
        assert_eq!((rd.status, rd.why.as_str(), rd.spread), (LineStatus::None, "washed out", None));
        let mut rs = nine([60.0; 9]);
        rs[3] = one(None, 0.0, false, Why::BodyWeak);
        rs[5] = one(None, 0.0, false, Why::HeadFlat);
        assert_eq!(decide(&rs[..6]).why, "perturbed readings missing: body: too little paint, no line towards the screw, or two marks");
        rs[5] = one(Some(60.0), 0.9, true, Why::Read);
        assert_eq!(decide(&rs).status, LineStatus::Ok);
        rs[8] = one(Some(60.0), 0.3, true, Why::Read);
        let rd = decide(&rs);
        assert_eq!((rd.status, rd.why.as_str(), rd.qmin), (LineStatus::None, "weak", Some(0.3)));
        assert_eq!(decide(&[]), Reading::default());
    }

    #[test]
    fn decide_none_when_the_head_paint_is_darker_than_the_body_paint() {
        let rd = decide(&nine([60.0; 9]));
        assert_eq!((rd.status, rd.grey), (LineStatus::Ok, Some(1.2)));
        let mut rs = nine([60.0; 9]);
        rs[5].head_grey = 84.0;
        let rd = decide(&rs);
        assert_eq!((rd.status, rd.turn, rd.why.as_str(), rd.grey, rd.spread, rd.qmin), (LineStatus::None, None, "head paint darker than body paint", Some(0.84), Some(0.0), Some(0.9)));
        assert_eq!(to_measure(&rd, 100.0, 200.0).status, Status::Partial);
        rs[5].head_grey = 85.0;
        assert_eq!(decide(&rs).status, LineStatus::Ok);
        rs[5] = one(None, 0.0, false, Why::BodyWeak);
        rs[5].head_grey = 1.0;
        assert_eq!((decide(&rs).status, decide(&rs).grey), (LineStatus::Ok, Some(1.2)));
        let mut rs = nine([60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 71.0]);
        rs[0].head_grey = 10.0;
        let rd = decide(&rs);
        assert_eq!((rd.why.as_str(), rd.grey), ("readings disagree (11.0 deg)", None));
    }

    #[test]
    fn body_direction_points_at_the_paint() {
        let line = |x: f64, y: f64, axis: f64| PaintLine { x, y, axis, mass: 1.0 };
        assert_eq!(body_direction(&line(130.0, 100.0, 10.0), 100.0, 100.0), 10.0);
        assert_eq!(body_direction(&line(70.0, 100.0, 10.0), 100.0, 100.0), 190.0);
        assert_eq!(body_direction(&line(100.0, 60.0, 90.0), 100.0, 100.0), 270.0);
    }

    #[test]
    fn line_offset_is_signed_along_the_left_normal() {
        let line = PaintLine { x: 130.0, y: 104.0, axis: 0.0, mass: 1.0 };
        assert!((line_offset(&line, 0.0, 100.0, 100.0) - 4.0).abs() < 1e-12);
        assert!((line_offset(&line, 180.0, 100.0, 100.0) + 4.0).abs() < 1e-9);
        assert!(line_offset(&PaintLine { x: 103.0, y: 103.0, axis: 45.0, mass: 1.0 }, 45.0, 100.0, 100.0).abs() < 1e-12);
    }

    #[test]
    fn to_measure_maps_ok_est_none() {
        let rd = decide(&nine([60.0, 60.5, 59.5, 61.0, 60.2, 60.1, 59.9, 60.3, 60.4]));
        let m = to_measure(&rd, 100.0, 200.0);
        assert_eq!((m.status, m.turn, m.head_axis, m.est.clone()), (Status::Ok, Some(60.2), Some(70.0), None));
        assert_eq!((m.head_px, m.body_px), (30, 30));
        assert_eq!(m.body_dir, Some(9.8));
        let off = m.off.unwrap();
        assert!((off[0] - round_to(-70f64.to_radians().sin() * 2.0 - 70f64.to_radians().cos(), 1)).abs() < 1e-12, "{off:?}");
        assert_eq!(off[1], round_to(-9.8f64.to_radians().sin() * 30.0 + 9.8f64.to_radians().cos() * 4.0, 1));
        let wrap = Reading { body: Some(PaintLine { x: 130.0, y: 200.0 - 0.01, axis: 179.97, mass: 30.0 }), ..rd.clone() };
        assert!((body_direction(&wrap.body.unwrap(), 100.0, 200.0) - 359.97).abs() < 1e-9);
        assert_eq!(to_measure(&wrap, 100.0, 200.0).body_dir, Some(0.0));
        let mut rs = nine([60.0; 9]);
        rs[0].clean = false;
        assert_eq!(to_measure(&decide(&rs), 100.0, 200.0).est.as_deref(), Some("wide"));
        let none = to_measure(&decide(&[one(None, 0.0, false, Why::Washed)]), 100.0, 200.0);
        assert_eq!(none, Measure { status: Status::Partial, ..Default::default() });
    }

    #[test]
    fn reader_from_setting_defaults_to_new() {
        assert_eq!(Reader::from_setting(None), Reader::New);
        assert_eq!(Reader::from_setting(Some("new")), Reader::New);
        assert_eq!(Reader::from_setting(Some("old")), Reader::Old);
        assert_eq!(Reader::from_setting(Some("OLD?")), Reader::New);
    }

    #[test]
    fn read_gives_none_on_broken_input() {
        let img = Image { w: 4, h: 4, bgr: vec![0; 48] };
        assert_eq!(read(&img, 2.0, 2.0, 20.0).status, LineStatus::None);
        assert_eq!(read(&img, f64::NAN, 2.0, 20.0).status, LineStatus::None);
        assert_eq!(read(&Image { w: 100, h: 100, bgr: vec![0; 10] }, 50.0, 50.0, 20.0), Reading::default());
        assert_eq!(measure(&img, 2.0, 2.0, 20.0).status, Status::Partial);
    }
}
