//! 찾은 나사를 등록된 자리와 짝짓고 검사 요약을 만든다.
//! 입력: 나사 목록, 사진 크기, 설정, 등록 자리(Reference), 각도를 측정하는 함수.
//! 출력: 나사마다의 표시(Mark)와 요약(Summary).
//! 1) 등록 자리에 위에서 아래, 왼쪽에서 오른쪽 순서로 번호를 준다.
//! 2) 허용 거리 안에서 자리와 나사를 가장 많이 이어지게 짝짓는다(augmenting path).
//! 3) 짝이 없는 자리는 못 찾음, 짝이 없는 나사는 세지 않는다.
//! 4) 신뢰도가 낮은 나사는 등록 자리 안에 있을 때만 받는다.
//! 5) 등록 자리가 없거나 사진 크기가 다르면 찾은 나사의 위치 순서로 번호를 준다.
//! 6) 나사마다 각도를 측정해 상태와 글자를 정한다.
//! py_repr, py_format_g 는 수를 파이썬과 같은 글자로 적는다.

use crate::model::{Det, Measure, PEN_NAMES, Status};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cmp::Ordering;

pub mod placed;

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub face_near: f64,
    pub width_slack: f64,
}

impl Default for Params {
    fn default() -> Self {
        Params { face_near: 2.0, width_slack: 0.01 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub conf: f64,
    pub use_reference: bool,
    pub tolerance: f64,
    pub pen: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { conf: 0.15, use_reference: true, tolerance: 0.6, pen: "흰색".into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    #[serde(deserialize_with = "points_from_rows")]
    pub points: Vec<[f64; 3]>,
    #[serde(default, deserialize_with = "size_from_value", skip_serializing_if = "Option::is_none")]
    pub size: Option<[PyNum; 2]>,
    #[serde(default, deserialize_with = "truthy_from_value", skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PyNum {
    Int(i128),
    Float(f64),
}

impl PyNum {
    fn from_json(v: &serde_json::Value) -> Option<PyNum> {
        let n = v.as_number()?;
        n.as_i64()
            .map(|i| PyNum::Int(i.into()))
            .or_else(|| n.as_u64().map(|u| PyNum::Int(u.into())))
            .or_else(|| n.as_f64().map(PyNum::Float))
    }

    pub fn equals(self, n: usize) -> bool {
        match self {
            PyNum::Int(i) => i == n as i128,
            PyNum::Float(f) => f.fract() == 0.0 && (0.0..18446744073709551616.0).contains(&f) && f as u64 as u128 == n as u128,
        }
    }

    pub fn py_str(self) -> String {
        match self {
            PyNum::Int(i) => i.to_string(),
            PyNum::Float(f) => py_repr(f),
        }
    }
}

impl Serialize for PyNum {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match *self {
            PyNum::Int(i) => match (i64::try_from(i), u64::try_from(i)) {
                (Ok(v), _) => s.serialize_i64(v),
                (_, Ok(v)) => s.serialize_u64(v),
                _ => s.serialize_f64(i as f64),
            },
            PyNum::Float(f) => s.serialize_f64(f),
        }
    }
}

fn py_truthy(v: &serde_json::Value) -> bool {
    use serde_json::Value as V;
    match v {
        V::Null => false,
        V::Bool(b) => *b,
        V::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        V::String(s) => !s.is_empty(),
        V::Array(a) => !a.is_empty(),
        V::Object(o) => !o.is_empty(),
    }
}

fn truthy_from_value<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    serde_json::Value::deserialize(d).map(|v| py_truthy(&v))
}

fn points_from_rows<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<[f64; 3]>, D::Error> {
    let rows: Vec<Vec<serde_json::Value>> = Vec::deserialize(d)?;
    let num = |v: &serde_json::Value| PyNum::from_json(v).map(|n| match n {
        PyNum::Int(i) => i as f64,
        PyNum::Float(f) => f,
    });
    rows.iter()
        .map(|p| match p.as_slice() {
            [x, y, r, ..] => num(x).zip(num(y)).zip(num(r)).map(|((x, y), r)| [x, y, r]),
            _ => None,
        })
        .map(|p| p.ok_or_else(|| serde::de::Error::custom("나사 자리는 앞의 셋이 수인 [x, y, r, ...] 이어야 합니다")))
        .collect()
}

fn size_from_value<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[PyNum; 2]>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if !py_truthy(&v) {
        return Ok(None);
    }
    match v.as_array().map(Vec::as_slice) {
        Some([a, b]) => PyNum::from_json(a).zip(PyNum::from_json(b)).map(|(a, b)| Some([a, b])).ok_or_else(|| serde::de::Error::custom("사진 크기는 수여야 합니다")),
        _ => Err(serde::de::Error::custom("사진 크기는 [가로, 세로] 여야 합니다")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkKind {
    Screw,
    Absent,
    Ignored,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub kind: MarkKind,
    pub det: Det,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrewStatus {
    Ok,
    None,
    Partial,
    Unclear,
    Missing,
    #[serde(rename = "")]
    Found,
}

impl From<Status> for ScrewStatus {
    fn from(s: Status) -> Self {
        match s {
            Status::Ok => ScrewStatus::Ok,
            Status::None => ScrewStatus::None,
            Status::Partial => ScrewStatus::Partial,
            Status::Unclear => ScrewStatus::Unclear,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vl {
    pub head_axis: Option<f64>,
    pub body_dir: Option<f64>,
    pub weak: bool,
}

impl Serialize for Vl {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (self.head_axis, self.body_dir, self.weak).serialize(s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub x: i64,
    pub y: i64,
    pub r: i64,
    pub vl: Vl,
    pub off: Option<[f64; 2]>,
}

impl Serialize for Line {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.off {
            None => (self.x, self.y, self.r, self.vl).serialize(s),
            Some(off) => (self.x, self.y, self.r, self.vl, off).serialize(s),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Screw {
    pub n: usize,
    pub x: i64,
    pub y: i64,
    pub r: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conf: Option<f64>,
    pub status: ScrewStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vl: Option<Vl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deg: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub est: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vo: Option<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub found: usize,
    pub expected: usize,
    pub ignored: usize,
    pub missing: usize,
    pub read: usize,
    pub unread: usize,
    pub max_angle: Option<i64>,
    pub basis: String,
    pub pen: String,
    pub screws: Vec<Screw>,
    pub labels: Vec<Option<String>>,
    pub lines: Vec<Option<Line>>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "dets_as_rows")]
    pub dets: Option<Vec<Det>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low_found: Option<usize>,
}

fn dets_as_rows<S: Serializer>(dets: &Option<Vec<Det>>, s: S) -> Result<S::Ok, S::Error> {
    dets.as_ref().map(|v| v.iter().map(|d| [d.x, d.y, d.r, d.conf]).collect::<Vec<_>>()).serialize(s)
}

pub fn py_round(v: f64) -> i64 {
    v.round_ties_even() as i64
}

pub fn py_round_to(v: f64, n: usize) -> f64 {
    crate::model::round_to(v, n)
}

pub fn py_format_g(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.into();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.into();
    }
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    let sci = format!("{v:.5e}");
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if (-4..6).contains(&exp) {
        let digits = (5 - exp) as usize;
        trim(&format!("{v:.digits$}"))
    } else {
        format!("{}e{}{:02}", trim(mant), if exp < 0 { '-' } else { '+' }, exp.unsigned_abs())
    }
}

pub fn py_repr(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.into();
    }
    let shortest = format!("{:e}", v.abs());
    let n = shortest.split('e').next().unwrap_or("").chars().filter(char::is_ascii_digit).count().max(1);
    let sci = format!("{:.*e}", n - 1, v.abs());
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mant.chars().filter(char::is_ascii_digit).collect();
    let digits = match digits.trim_end_matches('0') {
        "" => "0".to_string(),
        d => d.to_string(),
    };
    let sign = if v.is_sign_negative() { "-" } else { "" };
    let body = if (-4..16).contains(&exp) {
        if exp < 0 {
            format!("0.{}{digits}", "0".repeat(exp.unsigned_abs() as usize - 1))
        } else {
            let point = exp as usize + 1;
            let padded = format!("{digits:0<point$}");
            let (int_part, frac) = padded.split_at(point);
            format!("{int_part}.{}", if frac.is_empty() { "0" } else { frac })
        }
    } else {
        let (first, rest) = digits.split_at(digits.len().min(1));
        let dot = if rest.is_empty() { String::new() } else { format!(".{rest}") };
        format!("{first}{dot}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.unsigned_abs())
    };
    format!("{sign}{body}")
}

fn py_cmp(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or_else(|| a.total_cmp(&b))
}

fn py_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

pub fn median(vals: &[f64]) -> f64 {
    if vals.is_empty() || vals.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let m = v.len() / 2;
    if v.len() % 2 == 1 { v[m] } else { (v[m - 1] + v[m]) / 2.0 }
}

pub fn unread_text(s: Status) -> Option<&'static str> {
    match s {
        Status::Ok => None,
        Status::None => Some("선 없음"),
        Status::Partial => Some("각도 못 읽음"),
        Status::Unclear => Some("선 불명"),
    }
}

pub fn deg_text(deg: i64) -> String {
    if deg == 0 { "0°".into() } else { format!("{deg:+}°") }
}

pub fn label_text(n: usize, text: &str) -> String {
    format!("{n}번 {text}")
}

pub fn pen_name(s: &Settings) -> &str {
    if pen_known(s) { &s.pen } else { PEN_NAMES[0] }
}

fn pen_known(s: &Settings) -> bool {
    PEN_NAMES.contains(&s.pen.as_str())
}

pub fn reading_order(pts: &[[f64; 3]]) -> Vec<usize> {
    if pts.is_empty() {
        return vec![];
    }
    let rad = median(&pts.iter().map(|p| p[2]).collect::<Vec<_>>());
    let mut by_y: Vec<usize> = (0..pts.len()).collect();
    by_y.sort_by(|&a, &b| py_cmp(pts[a][1], pts[b][1]).then(py_cmp(pts[a][0], pts[b][0])));
    let rows = by_y.into_iter().fold(Vec::<(f64, Vec<usize>)>::new(), |mut rows, i| {
        match rows.last_mut() {
            Some((top, row)) if pts[i][1] - *top <= rad => row.push(i),
            _ => rows.push((pts[i][1], vec![i])),
        }
        rows
    });
    rows.into_iter()
        .flat_map(|(_, mut row)| {
            row.sort_by(|&a, &b| py_cmp(pts[a][0], pts[b][0]).then(py_cmp(pts[a][1], pts[b][1])));
            row
        })
        .collect()
}

pub fn match_reference<T: Fn(f64) -> f64>(ref_pts: &[[f64; 3]], dets: &[Det], tol: T) -> Vec<Option<usize>> {
    let cand: Vec<Vec<usize>> = ref_pts
        .iter()
        .map(|&[rx, ry, rr]| {
            let lim = tol(rr);
            let mut near: Vec<(usize, f64)> = dets
                .iter()
                .enumerate()
                .map(|(j, d)| (j, (d.x - rx).hypot(d.y - ry)))
                .filter(|&(_, dist)| dist <= lim)
                .collect();
            near.sort_by(|a, b| a.1.total_cmp(&b.1));
            near.into_iter().map(|(j, _)| j).collect()
        })
        .collect();
    let owner = (0..ref_pts.len()).fold(vec![None; dets.len()], |mut owner, i| {
        augment(i, &cand, &mut owner, &mut vec![false; dets.len()]);
        owner
    });
    owner.iter().enumerate().fold(vec![None; ref_pts.len()], |mut pairs, (j, o)| {
        if let Some(i) = *o {
            pairs[i] = Some(j);
        }
        pairs
    })
}

fn augment(start: usize, cand: &[Vec<usize>], owner: &mut [Option<usize>], seen: &mut [bool]) -> bool {
    let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
    let mut via: Vec<usize> = vec![];
    while let Some(top) = stack.last_mut() {
        let i = top.0;
        let next = cand[i].iter().enumerate().skip(top.1).find(|&(_, &j)| !seen[j]);
        match next {
            None => {
                stack.pop();
                via.pop();
            }
            Some((p, &j)) => {
                top.1 = p + 1;
                seen[j] = true;
                match owner[j] {
                    None => {
                        owner[j] = Some(i);
                        via.iter().zip(&stack).for_each(|(&jj, &(ii, _))| owner[jj] = Some(ii));
                        return true;
                    }
                    Some(o) => {
                        via.push(j);
                        stack.push((o, 0));
                    }
                }
            }
        }
    }
    false
}

pub fn near_limit(p: &Params, s: &Settings, moved: bool, w: usize, rr: f64) -> f64 {
    let base = s.tolerance * rr + p.width_slack * w as f64;
    if moved { py_max(base, p.face_near * rr) } else { base }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub marks: Vec<Mark>,
    pub extra: Vec<Det>,
    pub kept: Vec<Det>,
    pub basis: String,
    pub by_reference: bool,
}

pub fn plan_marks(p: &Params, dets: &[Det], w: usize, h: usize, s: &Settings, reference: Option<&Reference>, low: Option<f64>) -> Plan {
    let conf = s.conf;
    let reference = reference.filter(|_| s.use_reference);
    let (reference, note) = match reference.and_then(|r| r.size.map(|sz| (r, sz))) {
        Some((_, [sw, sh])) if !(sw.equals(w) && sh.equals(h)) => {
            (None, format!(" (나사 자리를 등록한 화면 {}x{}와 크기가 달라 나사 자리를 쓰지 않음)", sw.py_str(), sh.py_str()))
        }
        _ => (reference, String::new()),
    };
    match reference {
        Some(r) => by_reference(p, dets, w, h, s, r, low),
        None => {
            let (kept, note) = match low {
                Some(_) => (dets.iter().filter(|d| d.conf >= conf).copied().collect(), note + &format!(" · 신뢰도 {} (자리를 몰라 자동 안 씀)", py_format_g(conf))),
                None => (dets.to_vec(), note),
            };
            let marks = reading_order(&xyr(&kept)).into_iter().map(|i| Mark { kind: MarkKind::Screw, det: kept[i] }).collect();
            Plan { marks, extra: vec![], kept, basis: format!("번호는 사진 속 위치 순서{note}"), by_reference: false }
        }
    }
}

fn xyr(dets: &[Det]) -> Vec<[f64; 3]> {
    dets.iter().map(|d| [d.x, d.y, d.r]).collect()
}

fn by_reference(p: &Params, dets: &[Det], w: usize, h: usize, s: &Settings, r: &Reference, low: Option<f64>) -> Plan {
    let conf = s.conf;
    let (wf, hf) = (w as f64, h as f64);
    let scaled: Vec<[f64; 3]> = r.points.iter().map(|q| [q[0] * wf, q[1] * hf, q[2] * wf]).collect();
    let pts: Vec<[f64; 3]> = reading_order(&scaled).into_iter().map(|i| scaled[i]).collect();
    let tol = |rr: f64| near_limit(p, s, r.moved, w, rr);
    let in_spot = |d: &Det| pts.iter().any(|q| (d.x - q[0]).hypot(d.y - q[1]) <= tol(q[2]));
    let dets: Vec<Det> = match low {
        Some(_) => dets.iter().filter(|d| d.conf >= conf || in_spot(d)).copied().collect(),
        None => dets.to_vec(),
    };
    let pairs = match_reference(&pts, &dets, tol);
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
    let basis = format!(
        "번호는 나사 자리 {}곳{}{}",
        pts.len(),
        if r.moved { " (면 사진에서 옮긴 자리)" } else { "" },
        if low.is_some() { " · 신뢰도 자동" } else { "" }
    );
    Plan { marks, extra, kept, basis, by_reference: true }
}

pub fn offset_from_rounded(o: f64, dir: f64, x: f64, y: f64) -> f64 {
    let (s, c) = dir.to_radians().sin_cos();
    py_round_to(o + s * (py_round(x) as f64 - x) - c * (py_round(y) as f64 - y), 1)
}

pub fn read_screw<F: Fn(&Det) -> Measure>(n: usize, mark: &Mark, measure: &F) -> (Screw, String) {
    let d = mark.det;
    let base = Screw { n, x: py_round(d.x), y: py_round(d.y), r: py_round(d.r), conf: None, status: ScrewStatus::Missing, vl: None, turn: None, deg: None, est: None, vo: None };
    if mark.kind == MarkKind::Absent {
        return (base, label_text(n, "못 찾음"));
    }
    let m = measure(&d);
    let vl = (m.head_axis.is_some() || m.body_dir.is_some()).then_some(Vl { head_axis: m.head_axis, body_dir: m.body_dir, weak: m.status != Status::Ok || m.est.is_some() });
    let (status, turn) = match (m.status, m.turn.filter(|t| t.is_finite())) {
        (Status::Ok, Some(t)) => (Status::Ok, Some(t)),
        (Status::Ok, None) => (Status::Unclear, None),
        (st, _) => (st, None),
    };
    let deg = turn.map(py_round);
    let est = (m.est.is_some() && deg.is_some()).then_some(true);
    let text = match (deg, unread_text(status)) {
        (Some(g), _) => deg_text(g),
        (None, Some(why)) => why.to_string(),
        (None, None) => unread_text(Status::Unclear).unwrap_or_default().to_string(),
    };
    let vo = m
        .off
        .filter(|_| vl.is_some())
        .map(|[h, b]| [m.head_axis.map_or(h, |a| offset_from_rounded(h, a, d.x, d.y)), m.body_dir.map_or(b, |a| offset_from_rounded(b, a, d.x, d.y))])
        .filter(|o| o.iter().all(|v| v.is_finite()));
    let sc = Screw { conf: Some(py_round_to(d.conf, 3)), status: status.into(), vl, turn, deg, est, vo, ..base };
    (sc, label_text(n, &text))
}

pub fn measure_screws<F: Fn(&Det) -> Measure>(dets: &[Det], w: usize, h: usize, s: &Settings, reference: Option<&Reference>, low: Option<f64>, measure: F) -> (Vec<Mark>, Summary) {
    measure_screws_with(&Params::default(), dets, w, h, s, reference, low, measure)
}

#[allow(clippy::too_many_arguments)]
pub fn measure_screws_with<F: Fn(&Det) -> Measure>(
    p: &Params,
    dets: &[Det],
    w: usize,
    h: usize,
    s: &Settings,
    reference: Option<&Reference>,
    low: Option<f64>,
    measure: F,
) -> (Vec<Mark>, Summary) {
    let plan = plan_marks(p, dets, w, h, s, reference, low);
    summarize(plan, s, low, measure)
}

pub fn summarize<F: Fn(&Det) -> Measure>(plan: Plan, s: &Settings, low: Option<f64>, measure: F) -> (Vec<Mark>, Summary) {
    let (screws, labels): (Vec<Screw>, Vec<String>) = plan.marks.iter().enumerate().map(|(k, m)| read_screw(k + 1, m, &measure)).unzip();
    let present: Vec<&Screw> = screws.iter().filter(|sc| sc.status != ScrewStatus::Missing).collect();
    let read: Vec<&Screw> = present.iter().copied().filter(|sc| sc.status == ScrewStatus::Ok).collect();
    let pen = pen_name(s).to_string();
    let pen_note = if pen_known(s) { String::new() } else { format!("(설정의 펜 '{}'을 몰라 흰색으로)", s.pen) };
    let n_extra = plan.extra.len();
    let summary = Summary {
        found: present.len(),
        expected: if plan.by_reference { screws.len() } else { 0 },
        ignored: n_extra,
        missing: screws.len() - present.len(),
        read: read.len(),
        unread: present.len() - read.len(),
        max_angle: read.iter().filter_map(|sc| sc.deg).map(i64::saturating_abs).max(),
        basis: format!("{} · {pen} 펜{pen_note}", plan.basis),
        lines: screws.iter().map(|sc| sc.vl.map(|vl| Line { x: sc.x, y: sc.y, r: sc.r, vl, off: sc.vo })).chain(std::iter::repeat_n(None, n_extra)).collect(),
        labels: labels.into_iter().map(Some).chain(std::iter::repeat_n(None, n_extra)).collect(),
        low_found: low.map(|_| present.iter().filter(|sc| sc.conf.is_some_and(|c| c < s.conf)).count()),
        dets: low.map(|_| plan.kept.clone()),
        pen,
        screws,
    };
    let marks = plan.marks.into_iter().chain(plan.extra.into_iter().map(|det| Mark { kind: MarkKind::Ignored, det })).collect();
    (marks, summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn det(x: f64, y: f64, r: f64, conf: f64) -> Det {
        Det { x, y, r, conf }
    }

    fn ok(turn: f64) -> Measure {
        Measure { status: Status::Ok, turn: Some(turn), ..Default::default() }
    }

    fn status(s: Status) -> Measure {
        Measure { status: s, ..Default::default() }
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
    }

    fn match_recursive(ref_pts: &[[f64; 3]], dets: &[Det], tol: impl Fn(f64) -> f64) -> Vec<Option<usize>> {
        let cand: Vec<Vec<usize>> = ref_pts
            .iter()
            .map(|&[rx, ry, rr]| {
                let mut js: Vec<usize> = (0..dets.len()).filter(|&j| (dets[j].x - rx).hypot(dets[j].y - ry) <= tol(rr)).collect();
                js.sort_by(|&a, &b| (dets[a].x - rx).hypot(dets[a].y - ry).total_cmp(&(dets[b].x - rx).hypot(dets[b].y - ry)));
                js
            })
            .collect();
        fn aug(i: usize, cand: &[Vec<usize>], owner: &mut Vec<Option<usize>>, seen: &mut Vec<bool>) -> bool {
            for &j in &cand[i] {
                if seen[j] {
                    continue;
                }
                seen[j] = true;
                if owner[j].is_none() || aug(owner[j].unwrap(), cand, owner, seen) {
                    owner[j] = Some(i);
                    return true;
                }
            }
            false
        }
        let mut owner = vec![None; dets.len()];
        for i in 0..ref_pts.len() {
            aug(i, &cand, &mut owner, &mut vec![false; dets.len()]);
        }
        let mut pairs = vec![None; ref_pts.len()];
        for (j, o) in owner.iter().enumerate() {
            if let Some(i) = o {
                pairs[*i] = Some(j);
            }
        }
        pairs
    }

    fn brute_max(adj: &[Vec<bool>]) -> usize {
        fn go(i: usize, adj: &[Vec<bool>], used: &mut Vec<bool>) -> usize {
            if i == adj.len() {
                return 0;
            }
            let mut best = go(i + 1, adj, used);
            for j in 0..used.len() {
                if adj[i][j] && !used[j] {
                    used[j] = true;
                    best = best.max(1 + go(i + 1, adj, used));
                    used[j] = false;
                }
            }
            best
        }
        let n = adj.first().map_or(0, |r| r.len());
        go(0, adj, &mut vec![false; n])
    }

    #[test]
    fn py_round_is_half_to_even() {
        assert_eq!([0.5, 1.5, 2.5, -0.5, -1.5, -2.5, 2.4999, 2.5001].map(py_round), [0, 2, 2, 0, -2, -2, 2, 3]);
    }

    #[test]
    fn py_round_never_panics_on_odd_values() {
        assert_eq!(py_round(f64::NAN), 0);
        assert_eq!(py_round(1e300), i64::MAX);
        assert_eq!(py_round(f64::NEG_INFINITY), i64::MIN);
    }

    #[test]
    fn py_round_to_uses_exact_binary_value_and_even_ties() {
        assert_eq!(py_round_to(0.1875, 3), 0.188);
        assert_eq!(py_round_to(0.3125, 3), 0.312);
        assert_eq!(py_round_to(0.0625, 3), 0.062);
        assert_eq!(py_round_to(2.675, 2), 2.67);
        assert_eq!(py_round_to(-0.0005, 3), -0.001);
        assert_eq!(py_round_to(0.8173828125, 3), 0.817);
        assert!(py_round_to(f64::NAN, 3).is_nan());
        assert_eq!(py_round_to(f64::INFINITY, 3), f64::INFINITY);
    }

    #[test]
    fn py_format_g_matches_python() {
        let cases = [
            (0.15, "0.15"),
            (0.03, "0.03"),
            (1.0, "1"),
            (1e-5, "1e-05"),
            (0.0001, "0.0001"),
            (100000.0, "100000"),
            (1e6, "1e+06"),
            (999999.5, "1e+06"),
            (123456789.0, "1.23457e+08"),
            (-0.25, "-0.25"),
            (0.1234567, "0.123457"),
            (0.0, "0"),
            (-0.0, "-0"),
            (f64::NAN, "nan"),
            (f64::NEG_INFINITY, "-inf"),
            (1.5e-300, "1.5e-300"),
        ];
        for (v, want) in cases {
            assert_eq!(py_format_g(v), want, "{v}");
        }
    }

    #[test]
    fn deg_and_label_texts() {
        assert_eq!(deg_text(17), "+17°");
        assert_eq!(deg_text(-3), "-3°");
        assert_eq!(deg_text(0), "0°");
        assert_eq!(label_text(3, "+17°"), "3번 +17°");
        assert_eq!(unread_text(Status::None), Some("선 없음"));
        assert_eq!(unread_text(Status::Partial), Some("각도 못 읽음"));
        assert_eq!(unread_text(Status::Unclear), Some("선 불명"));
        assert_eq!(unread_text(Status::Ok), None);
    }

    #[test]
    fn median_like_numpy() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), 2.5);
        assert!(median(&[1.0, f64::NAN, 2.0]).is_nan());
        assert!(median(&[]).is_nan());
    }

    #[test]
    fn unknown_pen_reads_as_white() {
        let s = Settings { pen: "노랑".into(), ..Default::default() };
        assert_eq!(pen_name(&s), "노랑");
        let s = Settings { pen: "검정".into(), ..Default::default() };
        assert_eq!(pen_name(&s), "흰색");
    }

    #[test]
    fn settings_default_is_python_defaults() {
        let s = Settings::default();
        assert_eq!((s.conf, s.use_reference, s.tolerance, s.pen.as_str()), (0.15, true, 0.6, "흰색"));
        let p = Params::default();
        assert_eq!((p.face_near, p.width_slack), (2.0, 0.01));
        let s: Settings = serde_json::from_str(r#"{"conf": 0.3, "port": 8080, "pen": "초록"}"#).unwrap();
        assert_eq!((s.conf, s.use_reference, s.tolerance, s.pen.as_str()), (0.3, true, 0.6, "초록"));
    }

    #[test]
    fn reference_reads_python_json_shape() {
        use PyNum::{Float, Int};
        let txt = r#"{"created": "2026-01-02T03:04:05", "size": [5712, 4284], "model": "m.rknn",
                      "points": [[0.4, 0.1, 0.02], [0.5, 0.6, 0.03, 9]], "count": 2, "photo": "PART-01_f1.jpg"}"#;
        let r: Reference = serde_json::from_str(txt).unwrap();
        assert_eq!(r.points, vec![[0.4, 0.1, 0.02], [0.5, 0.6, 0.03]]);
        assert_eq!(r.size, Some([Int(5712), Int(4284)]));
        assert!(!r.moved);
        let r: Reference = serde_json::from_str(r#"{"points": [[0.1, 0.2, 0.3]], "size": [1280.0, 800], "moved": true}"#).unwrap();
        assert_eq!((r.size, r.moved), (Some([Float(1280.0), Int(800)]), true));
        let r: Reference = serde_json::from_str(r#"{"points": [], "size": [12.5, -2]}"#).unwrap();
        assert_eq!(r.size, Some([Float(12.5), Int(-2)]));
        for falsy in ["[]", "null", "0", "0.0", "false", "\"\"", "{}"] {
            let r: Reference = serde_json::from_str(&format!(r#"{{"points": [], "size": {falsy}}}"#)).unwrap();
            assert_eq!(r.size, None, "{falsy}");
        }
        assert!(serde_json::from_str::<Reference>(r#"{"points": [[0.1, 0.2]]}"#).is_err());
        assert!(serde_json::from_str::<Reference>(r#"{"points": [], "size": [1, 2, 3]}"#).is_err());
        assert!(serde_json::from_str::<Reference>(r#"{"points": [], "size": [1280, "800"]}"#).is_err());
        assert!(serde_json::from_str::<Reference>(r#"{"points": [], "size": [true, 800]}"#).is_err());
        assert!(serde_json::from_str::<Reference>(r#"{"points": [], "size": "1280x800"}"#).is_err());
    }

    #[test]
    fn reference_points_read_only_first_three_like_python() {
        let r: Reference = serde_json::from_str(r#"{"points": [[0.1, 0.2, 0.01, "a"], [1, 0, 0, null, {}]]}"#).unwrap();
        assert_eq!(r.points, vec![[0.1, 0.2, 0.01], [1.0, 0.0, 0.0]]);
        for bad in [r#"[[0.1, "0.2", 0.01]]"#, r#"[[0.1, true, 0.01]]"#, r#"[[0.1, null, 0.01]]"#, r#"[0.1, 0.2, 0.01]"#] {
            assert!(serde_json::from_str::<Reference>(&format!(r#"{{"points": {bad}}}"#)).is_err(), "{bad}");
        }
    }

    #[test]
    fn reference_moved_follows_python_truthiness() {
        let moved = |v: &str| serde_json::from_str::<Reference>(&format!(r#"{{"points": [], "moved": {v}}}"#)).unwrap().moved;
        for yes in ["true", "1", "-1", "0.5", "\"yes\"", "\"0\"", "[0]", "{\"a\": 1}"] {
            assert!(moved(yes), "{yes}");
        }
        for no in ["false", "0", "0.0", "-0.0", "\"\"", "[]", "{}", "null"] {
            assert!(!moved(no), "{no}");
        }
    }

    #[test]
    fn reference_writes_python_json_shape() {
        let r = Reference { points: vec![[0.5, 0.25, 0.125]], size: Some([PyNum::Int(640), PyNum::Int(480)]), moved: false };
        assert_eq!(serde_json::to_string(&r).unwrap(), r#"{"points":[[0.5,0.25,0.125]],"size":[640,480]}"#);
        let back: Reference = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        let r = Reference { size: Some([PyNum::Float(640.0), PyNum::Int(u64::MAX as i128)]), moved: true, ..r };
        assert_eq!(serde_json::to_string(&r).unwrap(), r#"{"points":[[0.5,0.25,0.125]],"size":[640.0,18446744073709551615],"moved":true}"#);
        assert_eq!(serde_json::from_str::<Reference>(&serde_json::to_string(&r).unwrap()).unwrap(), r);
    }

    #[test]
    fn py_num_compares_and_prints_like_python() {
        use PyNum::{Float, Int};
        assert!(Int(1280).equals(1280) && Float(1280.0).equals(1280) && Float(0.0).equals(0) && Float(-0.0).equals(0));
        assert!(!Float(1280.5).equals(1280) && !Int(-1).equals(0) && !Float(-1.0).equals(0) && !Int(1281).equals(1280));
        assert!(!Float(18446744073709551616.0).equals(usize::MAX));
        assert!(!Float(f64::NAN).equals(0) && !Float(f64::INFINITY).equals(usize::MAX));
        assert_eq!((Int(1280).py_str(), Float(1280.0).py_str(), Float(1280.5).py_str(), Int(-3).py_str()), ("1280".into(), "1280.0".into(), "1280.5".into(), "-3".into()));
    }

    #[test]
    fn py_repr_matches_python_forms() {
        let cases = [
            (1280.0, "1280.0"),
            (0.1, "0.1"),
            (-0.0, "-0.0"),
            (0.0, "0.0"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (123456789012345680.0, "1.2345678901234568e+17"),
            (0.0001, "0.0001"),
            (0.00012, "0.00012"),
            (1e-05, "1e-05"),
            (-2.5e-7, "-2.5e-07"),
            (1.5e300, "1.5e+300"),
            (5e-324, "5e-324"),
            (9999999999999998.0, "9999999999999998.0"),
            (0.30000000000000004, "0.30000000000000004"),
            (1500000000000000.25, "1500000000000000.2"),
            (f64::NAN, "nan"),
            (f64::NEG_INFINITY, "-inf"),
        ];
        for (v, want) in cases {
            assert_eq!(py_repr(v), want, "{v:e}");
        }
    }

    #[test]
    fn reading_order_rows_top_to_bottom_then_left_to_right() {
        let pts = [[300.0, 105.0, 10.0], [50.0, 200.0, 10.0], [100.0, 100.0, 10.0], [20.0, 201.0, 10.0]];
        assert_eq!(reading_order(&pts), vec![2, 0, 3, 1]);
        assert!(reading_order(&[]).is_empty());
    }

    #[test]
    fn reading_order_row_gap_is_inclusive_and_measured_from_row_top() {
        assert_eq!(reading_order(&[[50.0, 10.0, 10.0], [10.0, 0.0, 10.0]]), vec![1, 0]);
        assert_eq!(reading_order(&[[10.0, 0.0, 10.0], [5.0, 10.0, 10.0]]), vec![1, 0]);
        assert_eq!(reading_order(&[[10.0, 0.0, 10.0], [5.0, 10.5, 10.0]]), vec![0, 1]);
        let pts = [[30.0, 0.0, 10.0], [20.0, 8.0, 10.0], [10.0, 16.0, 10.0]];
        assert_eq!(reading_order(&pts), vec![1, 0, 2]);
    }

    #[test]
    fn reading_order_uses_median_radius() {
        let pts = [[50.0, 0.0, 4.0], [10.0, 10.0, 4.0], [0.0, 30.0, 100.0]];
        assert_eq!(reading_order(&pts), vec![0, 1, 2]);
    }

    #[test]
    fn reading_order_ties_keep_input_order() {
        let pts = [[5.0, 5.0, 1.0], [5.0, 5.0, 1.0], [5.0, 5.0, 1.0]];
        assert_eq!(reading_order(&pts), vec![0, 1, 2]);
        assert_eq!(reading_order(&[[9.0, 0.0, 0.0], [1.0, -0.0, 0.0]]), vec![1, 0]);
    }

    #[test]
    fn reading_order_is_a_permutation_even_with_nan() {
        let mut g = Lcg(7);
        for n in 0..40 {
            let mut pts: Vec<[f64; 3]> = (0..n).map(|_| [g.below(500) as f64, g.below(300) as f64, 1.0 + g.below(30) as f64]).collect();
            if n % 7 == 3 {
                pts[0][1] = f64::NAN;
            }
            let mut got = reading_order(&pts);
            got.sort();
            assert_eq!(got, (0..n).collect::<Vec<_>>());
        }
    }

    #[test]
    fn match_reference_takes_nearest_within_tolerance_inclusive() {
        let dets = [det(110.0, 100.0, 5.0, 0.9), det(103.0, 104.0, 5.0, 0.9)];
        assert_eq!(match_reference(&[[100.0, 100.0, 10.0]], &dets, |_| 10.0), vec![Some(1)]);
        assert_eq!(match_reference(&[[100.0, 100.0, 10.0]], &dets[..1], |_| 10.0), vec![Some(0)]);
        assert_eq!(match_reference(&[[100.0, 100.0, 10.0]], &dets[..1], |_| 9.999), vec![None]);
        assert_eq!(match_reference(&[[100.0, 100.0, 10.0]], &[], |_| 10.0), vec![None]);
        assert!(match_reference(&[], &dets, |_| 10.0).is_empty());
    }

    #[test]
    fn match_reference_reassigns_to_make_more_pairs() {
        let refs = [[0.0, 0.0, 1.0], [10.0, 0.0, 1.0]];
        let dets = [det(5.0, 0.0, 1.0, 0.9), det(-6.0, 0.0, 1.0, 0.9)];
        assert_eq!(match_reference(&refs, &dets, |_| 6.0), vec![Some(1), Some(0)]);
    }

    #[test]
    fn match_reference_picks_the_same_maximum_matching_as_python() {
        let refs = [[0.0, 0.0, 1.0], [3.0, 0.0, 1.0]];
        let dets = [det(1.0, 0.0, 1.0, 0.9), det(-1.5, 0.0, 1.0, 0.9)];
        assert_eq!(match_reference(&refs, &dets, |_| 5.0), vec![Some(1), Some(0)]);
        let dets = [det(1.0, 0.0, 1.0, 0.9), det(-1.0, 0.0, 1.0, 0.9)];
        assert_eq!(match_reference(&refs[..1], &dets, |_| 5.0), vec![Some(0)]);
    }

    #[test]
    fn match_reference_ignores_nan_positions() {
        let dets = [det(f64::NAN, 0.0, 1.0, 0.9), det(1.0, 0.0, 1.0, 0.9)];
        assert_eq!(match_reference(&[[0.0, 0.0, 1.0]], &dets, |_| 5.0), vec![Some(1)]);
        assert_eq!(match_reference(&[[f64::NAN, 0.0, 1.0]], &dets, |_| 5.0), vec![None]);
    }

    #[test]
    fn match_reference_is_maximum_unique_and_same_as_recursive_python() {
        let mut g = Lcg(2026);
        for case in 0..600 {
            let nr = g.below(6) as usize;
            let nd = g.below(7) as usize;
            let refs: Vec<[f64; 3]> = (0..nr).map(|_| [g.below(40) as f64, g.below(40) as f64, 2.0 + g.below(6) as f64]).collect();
            let dets: Vec<Det> = (0..nd).map(|_| det(g.below(40) as f64, g.below(40) as f64, 3.0, 0.5)).collect();
            let tol = |rr: f64| rr * 2.0;
            let got = match_reference(&refs, &dets, tol);
            assert_eq!(got.len(), nr);
            let mut js: Vec<usize> = got.iter().flatten().copied().collect();
            let n_pairs = js.len();
            js.sort();
            js.dedup();
            assert_eq!(js.len(), n_pairs, "case {case}: 한 나사를 두 번 씀");
            for (i, j) in got.iter().enumerate() {
                if let Some(j) = j {
                    assert!((dets[*j].x - refs[i][0]).hypot(dets[*j].y - refs[i][1]) <= tol(refs[i][2]), "case {case}: 허용 거리 밖");
                }
            }
            let adj: Vec<Vec<bool>> = refs.iter().map(|q| dets.iter().map(|d| (d.x - q[0]).hypot(d.y - q[1]) <= tol(q[2])).collect()).collect();
            assert_eq!(n_pairs, brute_max(&adj), "case {case}: 짝이 가장 많지 않음");
            assert_eq!(got, match_recursive(&refs, &dets, tol), "case {case}: 파이썬 재귀와 다른 답");
        }
    }

    #[test]
    fn match_reference_deep_chain_does_not_overflow_stack() {
        let n = 5_000;
        let refs: Vec<[f64; 3]> = (0..=n).map(|k| [k as f64 * 10.0 - 3.0, 0.0, 1.0]).collect();
        let dets: Vec<Det> = (0..=n).map(|j| det(j as f64 * 10.0 - 10.0, 0.0, 1.0, 0.9)).collect();
        let got = match_reference(&refs[..n], &dets, |_| 7.5);
        assert_eq!(got, (1..=n).map(Some).collect::<Vec<_>>());
        let got = match_reference(&refs, &dets, |_| 7.5);
        assert_eq!(got, (0..=n).map(Some).collect::<Vec<_>>());
    }

    #[test]
    fn near_limit_widens_moved_spots_only() {
        let p = Params::default();
        let s = Settings::default();
        assert!((near_limit(&p, &s, false, 1280, 20.0) - 24.8).abs() < 1e-12);
        assert_eq!(near_limit(&p, &s, true, 1280, 20.0), 40.0);
        assert!((near_limit(&p, &s, true, 1280, 5.0) - 15.8).abs() < 1e-12);
        let wide = Params { face_near: 3.0, ..p };
        assert_eq!(near_limit(&wide, &s, true, 1280, 20.0), 60.0);
    }

    fn ref_at(pts: &[[f64; 3]], w: f64, h: f64) -> Reference {
        Reference { points: pts.iter().map(|p| [p[0] / w, p[1] / h, p[2] / w]).collect(), size: Some([PyNum::Int(w as i128), PyNum::Int(h as i128)]), moved: false }
    }

    #[test]
    fn plan_without_reference_counts_in_reading_order() {
        let dets = [det(500.0, 300.0, 10.0, 0.9), det(100.0, 100.0, 10.0, 0.2), det(400.0, 102.0, 10.0, 0.5)];
        let plan = plan_marks(&Params::default(), &dets, 1000, 800, &Settings::default(), None, None);
        assert_eq!(plan.marks.iter().map(|m| m.det.x).collect::<Vec<_>>(), vec![100.0, 400.0, 500.0]);
        assert!(plan.marks.iter().all(|m| m.kind == MarkKind::Screw));
        assert_eq!(plan.basis, "번호는 사진 속 위치 순서");
        assert!(!plan.by_reference && plan.extra.is_empty());
    }

    #[test]
    fn plan_with_low_but_no_reference_keeps_only_conf_and_says_so() {
        let dets = [det(100.0, 100.0, 10.0, 0.1), det(200.0, 100.0, 10.0, 0.15)];
        let plan = plan_marks(&Params::default(), &dets, 1000, 800, &Settings::default(), None, Some(0.03));
        assert_eq!(plan.kept, vec![dets[1]]);
        assert_eq!(plan.basis, "번호는 사진 속 위치 순서 · 신뢰도 0.15 (자리를 몰라 자동 안 씀)");
    }

    #[test]
    fn plan_skips_reference_of_other_size_or_when_switched_off() {
        let r = ref_at(&[[100.0, 100.0, 10.0]], 2000.0, 1000.0);
        let dets = [det(100.0, 100.0, 10.0, 0.9)];
        let plan = plan_marks(&Params::default(), &dets, 1000, 500, &Settings::default(), Some(&r), Some(0.03));
        assert!(!plan.by_reference);
        assert_eq!(plan.basis, "번호는 사진 속 위치 순서 (나사 자리를 등록한 화면 2000x1000와 크기가 달라 나사 자리를 쓰지 않음) · 신뢰도 0.15 (자리를 몰라 자동 안 씀)");
        let off = Settings { use_reference: false, ..Default::default() };
        let plan = plan_marks(&Params::default(), &dets, 1000, 500, &off, Some(&r), None);
        assert_eq!(plan.basis, "번호는 사진 속 위치 순서");
        let r = Reference { size: None, ..r };
        assert!(plan_marks(&Params::default(), &dets, 1000, 500, &Settings::default(), Some(&r), None).by_reference);
    }

    #[test]
    fn plan_reads_hand_written_reference_like_python() {
        let plan_for = |txt: &str| {
            let r: Reference = serde_json::from_str(txt).unwrap();
            plan_marks(&Params::default(), &[], 1281, 800, &Settings::default(), Some(&r), None)
        };
        let plan = plan_for(r#"{"points": [[0.1, 0.1, 0.01]], "size": [1280.0, 800.0]}"#);
        assert_eq!(plan.basis, "번호는 사진 속 위치 순서 (나사 자리를 등록한 화면 1280.0x800.0와 크기가 달라 나사 자리를 쓰지 않음)");
        let plan = plan_for(r#"{"points": [[0.1, 0.1, 0.01]], "size": [1280.5, 800]}"#);
        assert_eq!(plan.basis, "번호는 사진 속 위치 순서 (나사 자리를 등록한 화면 1280.5x800와 크기가 달라 나사 자리를 쓰지 않음)");
        assert!(plan_for(r#"{"points": [[0.1, 0.1, 0.01]], "size": [1281.0, 800]}"#).by_reference);
        let plan = plan_for(r#"{"points": [[0.1, 0.1, 0.01, "a"]], "size": [1281, 800], "moved": 1}"#);
        assert!(plan.by_reference);
        assert_eq!(plan.basis, "번호는 나사 자리 1곳 (면 사진에서 옮긴 자리)");
        assert!(plan_for(r#"{"points": [[0.1, 0.1, 0.01]], "size": 0}"#).by_reference);
    }

    #[test]
    fn plan_with_reference_marks_absent_spots_and_ignores_outside() {
        let r = ref_at(&[[100.0, 100.0, 10.0], [300.0, 100.0, 10.0]], 1000.0, 800.0);
        let dets = [det(800.0, 700.0, 10.0, 0.9), det(102.0, 101.0, 10.0, 0.8)];
        let plan = plan_marks(&Params::default(), &dets, 1000, 800, &Settings::default(), Some(&r), None);
        assert_eq!(plan.marks.len(), 2);
        assert_eq!(plan.marks[0], Mark { kind: MarkKind::Screw, det: dets[1] });
        assert_eq!(plan.marks[1], Mark { kind: MarkKind::Absent, det: det(300.0, 100.0, 10.0, 0.0) });
        assert_eq!(plan.extra, vec![dets[0]]);
        assert_eq!(plan.basis, "번호는 나사 자리 2곳");
    }

    #[test]
    fn plan_low_takes_weak_screws_only_inside_spots() {
        let r = ref_at(&[[100.0, 100.0, 10.0]], 1000.0, 800.0);
        let weak_in = det(104.0, 100.0, 10.0, 0.05);
        let weak_out = det(500.0, 500.0, 10.0, 0.05);
        let strong_out = det(700.0, 500.0, 10.0, 0.5);
        let dets = [weak_out, strong_out, weak_in];
        let plan = plan_marks(&Params::default(), &dets, 1000, 800, &Settings::default(), Some(&r), Some(0.03));
        assert_eq!(plan.marks[0].det, weak_in);
        assert_eq!(plan.extra, vec![strong_out]);
        assert_eq!(plan.kept, vec![strong_out, weak_in]);
        assert_eq!(plan.basis, "번호는 나사 자리 1곳 · 신뢰도 자동");
        let weak_far_in = det(110.0, 100.0, 10.0, 0.05);
        let plan = plan_marks(&Params::default(), &[weak_far_in, weak_in], 1000, 800, &Settings::default(), Some(&r), Some(0.03));
        assert_eq!(plan.kept, vec![weak_in]);
        assert!(plan.extra.is_empty());
    }

    #[test]
    fn plan_moved_reference_reaches_further() {
        let mut r = ref_at(&[[100.0, 100.0, 20.0]], 1000.0, 800.0);
        let dets = [det(130.0, 100.0, 20.0, 0.9)];
        let plan = plan_marks(&Params::default(), &dets, 1000, 800, &Settings::default(), Some(&r), None);
        assert_eq!(plan.marks[0].kind, MarkKind::Absent);
        r.moved = true;
        let plan = plan_marks(&Params::default(), &dets, 1000, 800, &Settings::default(), Some(&r), None);
        assert_eq!(plan.marks[0].kind, MarkKind::Screw);
        assert_eq!(plan.basis, "번호는 나사 자리 1곳 (면 사진에서 옮긴 자리)");
    }

    #[test]
    fn plan_numbers_spots_in_reading_order_not_file_order() {
        let r = ref_at(&[[300.0, 100.0, 10.0], [100.0, 100.0, 10.0]], 1000.0, 800.0);
        let plan = plan_marks(&Params::default(), &[], 1000, 800, &Settings::default(), Some(&r), None);
        assert_eq!(plan.marks.iter().map(|m| m.det.x).collect::<Vec<_>>(), vec![100.0, 300.0]);
    }

    #[test]
    fn read_screw_ok_has_turn_deg_and_rounded_conf() {
        let m = Mark { kind: MarkKind::Screw, det: det(10.5, 11.5, 7.5, 0.1875) };
        let (sc, label) = read_screw(3, &m, &|_: &Det| ok(-2.5));
        assert_eq!((sc.x, sc.y, sc.r), (10, 12, 8));
        assert_eq!(sc.conf, Some(0.188));
        assert_eq!((sc.status, sc.turn, sc.deg), (ScrewStatus::Ok, Some(-2.5), Some(-2)));
        assert_eq!(label, "3번 -2°");
        let (_, label) = read_screw(1, &m, &|_: &Det| ok(0.5));
        assert_eq!(label, "1번 0°");
    }

    #[test]
    fn read_screw_absent_does_not_measure() {
        let calls = RefCell::new(0);
        let spy = |_: &Det| {
            *calls.borrow_mut() += 1;
            ok(1.0)
        };
        let (sc, label) = read_screw(2, &Mark { kind: MarkKind::Absent, det: det(1.0, 2.0, 3.0, 0.0) }, &spy);
        assert_eq!(*calls.borrow(), 0);
        assert_eq!(label, "2번 못 찾음");
        assert_eq!(serde_json::to_string(&sc).unwrap(), r#"{"n":2,"x":1,"y":2,"r":3,"status":"missing"}"#);
    }

    #[test]
    fn read_screw_unread_reason_and_virtual_line() {
        let m = Mark { kind: MarkKind::Screw, det: det(0.0, 0.0, 5.0, 0.5) };
        let meas = Measure { status: Status::Partial, head_axis: Some(30.0), ..Default::default() };
        let (sc, label) = read_screw(1, &m, &|_: &Det| meas.clone());
        assert_eq!(label, "1번 각도 못 읽음");
        assert_eq!(sc.vl, Some(Vl { head_axis: Some(30.0), body_dir: None, weak: true }));
        assert_eq!((sc.turn, sc.deg), (None, None));
        assert_eq!(serde_json::to_value(&sc).unwrap()["vl"], serde_json::json!([30.0, null, true]));
        let (sc, _) = read_screw(1, &m, &|_: &Det| status(Status::None));
        assert_eq!(sc.vl, None);
    }

    #[test]
    fn read_screw_marks_an_estimated_angle() {
        let m = Mark { kind: MarkKind::Screw, det: det(0.0, 0.0, 5.0, 0.5) };
        let meas = Measure { status: Status::Ok, turn: Some(36.6), head_axis: Some(8.6), body_dir: Some(152.0), est: Some("head".into()), ..Default::default() };
        let (sc, label) = read_screw(3, &m, &|_: &Det| meas.clone());
        assert_eq!(label, "3번 +37°");
        assert_eq!((sc.status, sc.deg, sc.est), (ScrewStatus::Ok, Some(37), Some(true)));
        assert_eq!(sc.vl, Some(Vl { head_axis: Some(8.6), body_dir: Some(152.0), weak: true }));
        assert_eq!(serde_json::to_value(&sc).unwrap()["est"], serde_json::json!(true));
        let read = Measure { est: None, ..meas.clone() };
        let (sc, label) = read_screw(3, &m, &|_: &Det| read.clone());
        assert_eq!((label.as_str(), sc.est), ("3번 +37°", None));
        assert!(serde_json::to_value(&sc).unwrap().get("est").is_none());
        assert_eq!(sc.vl.map(|v| v.weak), Some(false));
    }

    #[test]
    fn read_screw_ok_without_usable_turn_becomes_unclear() {
        let m = Mark { kind: MarkKind::Screw, det: det(0.0, 0.0, 5.0, 0.5) };
        for t in [None, Some(f64::NAN), Some(f64::INFINITY)] {
            let meas = Measure { status: Status::Ok, turn: t, body_dir: Some(10.0), ..Default::default() };
            let (sc, label) = read_screw(4, &m, &|_: &Det| meas.clone());
            assert_eq!((sc.status, sc.turn, sc.deg), (ScrewStatus::Unclear, None, None));
            assert_eq!(label, "4번 선 불명");
            assert_eq!(sc.vl.map(|v| v.weak), Some(false));
        }
    }

    #[test]
    fn measure_screws_summary_counts_and_order() {
        let r = ref_at(&[[100.0, 100.0, 10.0], [300.0, 100.0, 10.0], [500.0, 100.0, 10.0]], 1000.0, 800.0);
        let dets = [det(100.0, 101.0, 10.0, 0.9), det(301.0, 100.0, 10.0, 0.8), det(900.0, 700.0, 10.0, 0.6)];
        let meas = |d: &Det| if d.x < 200.0 { Measure { body_dir: Some(90.0), ..ok(-17.0) } } else { status(Status::None) };
        let (marks, sm) = measure_screws(&dets, 1000, 800, &Settings::default(), Some(&r), None, meas);
        assert_eq!(marks.iter().map(|m| m.kind).collect::<Vec<_>>(), vec![MarkKind::Screw, MarkKind::Screw, MarkKind::Absent, MarkKind::Ignored]);
        assert_eq!((sm.found, sm.expected, sm.ignored, sm.missing, sm.read, sm.unread), (2, 3, 1, 1, 1, 1));
        assert_eq!(sm.max_angle, Some(17));
        assert_eq!(sm.labels, vec![Some("1번 -17°".to_string()), Some("2번 선 없음".into()), Some("3번 못 찾음".into()), None]);
        assert_eq!(sm.lines.len(), 4);
        assert_eq!(sm.lines[0], Some(Line { x: 100, y: 101, r: 10, vl: Vl { head_axis: None, body_dir: Some(90.0), weak: false }, off: None }));
        assert_eq!(sm.lines[1..], [None, None, None]);
        assert_eq!(sm.basis, "번호는 나사 자리 3곳 · 흰색 펜");
        assert_eq!(sm.pen, "흰색");
        let v = serde_json::to_value(&sm).unwrap();
        assert!(v.get("dets").is_none() && v.get("low_found").is_none() && v.get("angle_ms").is_none());
        assert_eq!(v["max_angle"], 17);
        assert_eq!(v["lines"][0], serde_json::json!([100, 101, 10, [null, 90.0, false]]));
    }

    #[test]
    fn line_offsets_ride_beside_vl_only_when_present() {
        let mark = Mark { kind: MarkKind::Screw, det: det(100.4, 50.0, 20.0, 0.61) };
        let new = Measure { status: Status::Ok, turn: Some(40.2), head_axis: Some(150.0), body_dir: Some(289.8), est: Some("wide".into()), off: Some([1.5, -3.2]), ..Default::default() };
        let (sc, label) = read_screw(2, &mark, &|_| new.clone());
        assert_eq!((label.as_str(), sc.est, sc.vo), ("2번 +40°", Some(true), Some([1.3, -2.8])));
        let v = serde_json::to_value(&sc).unwrap();
        assert_eq!((&v["vl"], &v["vo"]), (&serde_json::json!([150.0, 289.8, true]), &serde_json::json!([1.3, -2.8])));
        let (_, sm) = measure_screws(&[mark.det], 1000, 800, &Settings::default(), None, None, |_| new.clone());
        assert_eq!(sm.lines[0].and_then(|l| l.off), Some([1.3, -2.8]));
        assert_eq!(serde_json::to_value(&sm).unwrap()["lines"][0], serde_json::json!([100, 50, 20, [150.0, 289.8, true], [1.3, -2.8]]));
        let whole = Mark { kind: MarkKind::Screw, det: det(100.0, 50.0, 20.0, 0.61) };
        assert_eq!(read_screw(2, &whole, &|_| new.clone()).0.vo, Some([1.5, -3.2]));
        let (sc, _) = read_screw(2, &mark, &|_| Measure { off: None, ..new.clone() });
        assert!(sc.vo.is_none() && serde_json::to_value(&sc).unwrap().get("vo").is_none());
        let (sc, label) = read_screw(2, &mark, &|_| Measure { status: Status::Partial, ..Default::default() });
        assert_eq!((label.as_str(), sc.vl, sc.vo), ("2번 각도 못 읽음", None, None));
    }

    #[test]
    fn line_offsets_are_taken_from_the_rounded_centre() {
        let foot = |cx: f64, cy: f64, dir: f64, o: f64| {
            let (s, c) = dir.to_radians().sin_cos();
            (cx - s * o, cy + c * o)
        };
        let side = |cx: f64, cy: f64, dir: f64, o: f64, p: (f64, f64)| {
            let (s, c) = dir.to_radians().sin_cos();
            (-s * (p.0 - cx) + c * (p.1 - cy) - o).abs()
        };
        let mut worst_before = 0.0f64;
        for (x, y) in [(100.4, 50.0), (100.5, 50.5), (99.51, 50.49), (640.49, 383.51), (12.3, 7.8), (100.0, 50.0)] {
            for dir in [0.0, 33.3, 90.0, 150.0, 179.9, 289.8, 301.5] {
                for o in [0.0, 1.5, -3.2, 9.9] {
                    let got = offset_from_rounded(o, dir, x, y);
                    let p = foot(x, y, dir, o);
                    let (rx, ry) = (py_round(x) as f64, py_round(y) as f64);
                    assert!(side(rx, ry, dir, got, p) <= 0.05 + 1e-9, "({x}, {y}) {dir} {o}: {got}");
                    worst_before = worst_before.max(side(rx, ry, dir, o, p));
                    assert_eq!(got, py_round_to(got, 1), "소수 한 자리");
                }
            }
        }
        assert!(worst_before > 0.6, "옮겨 적지 않으면 {worst_before:.2} 픽셀까지 벗어난다");
        assert_eq!(offset_from_rounded(2.0, 0.0, 100.0, 50.6), 1.6);
        assert_eq!(offset_from_rounded(2.0, 90.0, 100.4, 50.0), 1.6);
        let mark = Mark { kind: MarkKind::Screw, det: det(100.4, 50.3, 20.0, 0.61) };
        let m = Measure { status: Status::Ok, turn: Some(40.2), head_axis: Some(150.0), body_dir: Some(289.8), off: Some([1.5, -3.2]), ..Default::default() };
        let (sc, _) = read_screw(1, &mark, &|_| m.clone());
        assert_eq!(sc.vo, Some([offset_from_rounded(1.5, 150.0, 100.4, 50.3), offset_from_rounded(-3.2, 289.8, 100.4, 50.3)]));
        assert_eq!((sc.x, sc.y), (100, 50));
    }

    #[test]
    fn measure_screws_measures_each_found_screw_once_in_number_order() {
        let seen = RefCell::new(vec![]);
        let spy = |d: &Det| {
            seen.borrow_mut().push(d.x);
            status(Status::None)
        };
        let dets = [det(300.0, 100.0, 10.0, 0.9), det(100.0, 100.0, 10.0, 0.9), det(200.0, 400.0, 10.0, 0.9)];
        measure_screws(&dets, 1000, 800, &Settings::default(), None, None, spy);
        assert_eq!(*seen.borrow(), vec![100.0, 300.0, 200.0]);
    }

    #[test]
    fn measure_screws_empty_and_nothing_read() {
        let (marks, sm) = measure_screws(&[], 1000, 800, &Settings::default(), None, None, |_: &Det| ok(1.0));
        assert!(marks.is_empty());
        assert_eq!((sm.found, sm.expected, sm.missing, sm.max_angle), (0, 0, 0, None));
        assert_eq!(serde_json::to_value(&sm).unwrap()["max_angle"], serde_json::Value::Null);
        let r = ref_at(&[[100.0, 100.0, 10.0], [300.0, 100.0, 10.0]], 1000.0, 800.0);
        let (_, sm) = measure_screws(&[], 1000, 800, &Settings::default(), Some(&r), Some(0.03), |_: &Det| ok(1.0));
        assert_eq!((sm.found, sm.expected, sm.missing, sm.low_found), (0, 2, 2, Some(0)));
        assert_eq!(sm.dets, Some(vec![]));
    }

    #[test]
    fn measure_screws_unknown_pen_note_and_zero_size_image() {
        let s = Settings { pen: "검정".into(), ..Default::default() };
        let (_, sm) = measure_screws(&[det(1.0, 1.0, 1.0, 0.9)], 0, 0, &s, None, None, |_: &Det| ok(45.5));
        assert_eq!(sm.basis, "번호는 사진 속 위치 순서 · 흰색 펜(설정의 펜 '검정'을 몰라 흰색으로)");
        assert_eq!(sm.pen, "흰색");
        assert_eq!(sm.max_angle, Some(46));
    }

    #[test]
    fn measure_screws_low_found_counts_rounded_conf_below_conf() {
        let r = ref_at(&[[100.0, 100.0, 10.0], [300.0, 100.0, 10.0], [500.0, 100.0, 10.0]], 1000.0, 800.0);
        let dets = [det(100.0, 100.0, 10.0, 0.05), det(300.0, 100.0, 10.0, 0.1496), det(500.0, 100.0, 10.0, 0.9)];
        let (_, sm) = measure_screws(&dets, 1000, 800, &Settings::default(), Some(&r), Some(0.03), |_: &Det| status(Status::None));
        assert_eq!(sm.low_found, Some(1));
        let v = serde_json::to_value(&sm).unwrap();
        assert_eq!(v["dets"][0], serde_json::json!([100.0, 100.0, 10.0, 0.05]));
        assert_eq!(v["low_found"], 1);
    }
}
