//! 검사 결과를 그릴 모양으로 바꾼다.
//! 입력: 표시(Mark), 글자, 선, 사진 크기. 출력: 모양(Shape: 원, 선, 상자, 글자) 목록.
//! 글자는 서로 겹치지 않는 자리에 둔다. 저장된 기록에서도 같은 모양을 다시 만든다.
//! 나사마다 잘라 한 줄로 붙인 JPEG 과 결과 안내 글도 만든다.

use crate::cv::Image;
use crate::inspect::{Line, Mark, MarkKind, py_round};
use crate::settings::{Json, exact_int_text, py_float, py_str};
use serde::Serialize;
use std::os::raw::{c_int, c_uchar, c_void};

unsafe extern "C" {
    fn sb_misc_resize(src: *const c_uchar, w: c_int, h: c_int, step: usize, ow: c_int, oh: c_int, area: c_int, out: *mut c_uchar) -> c_int;
    fn sb_misc_imencode_jpg(bgr: *const c_uchar, w: c_int, h: c_int, quality: c_int, out: *mut *mut c_uchar, len: *mut usize) -> c_int;
    fn sb_misc_free(p: *mut c_void);
}

pub type Bgr = [u8; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub blue: Bgr,
    pub grey: Bgr,
    pub head_line: Bgr,
    pub body_line: Bgr,
    pub label_box: Bgr,
    pub ring: f64,
    pub ring_min: f64,
    pub thick_div: i64,
    pub thick_min: i64,
    pub line_thick: f64,
    pub line_thick_min: i64,
    pub head_len: f64,
    pub body_from: f64,
    pub body_to: f64,
    pub body_both: bool,
    pub label_off_body: bool,
    pub dash_parts: i64,
    pub font_div: i64,
    pub font_min: i64,
    pub pad_div: i64,
    pub pad_min: i64,
    pub label_gap: f64,
    pub taken: f64,
    pub hershey_div: f64,
    pub hershey_thick_div: i64,
    pub hershey_gap: f64,
    pub view_side: usize,
    pub tile: usize,
    pub tile_quality: i32,
    pub tile_max: usize,
    pub tile_dark: Bgr,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            blue: [255, 200, 80],
            grey: [150, 150, 150],
            head_line: [0, 210, 255],
            body_line: [255, 80, 255],
            label_box: [17, 17, 17],
            ring: 1.2,
            ring_min: 6.0,
            thick_div: 300,
            thick_min: 2,
            line_thick: 0.1,
            line_thick_min: 2,
            head_len: 0.9,
            body_from: 1.3,
            body_to: 2.6,
            body_both: true,
            label_off_body: true,
            dash_parts: 8,
            font_div: 48,
            font_min: 14,
            pad_div: 6,
            pad_min: 3,
            label_gap: 1.25,
            taken: 1.2,
            hershey_div: 30.0,
            hershey_thick_div: 12,
            hershey_gap: 1.3,
            view_side: 1920,
            tile: 128,
            tile_quality: 85,
            tile_max: 120,
            tile_dark: [17, 17, 17],
        }
    }
}

impl Params {
    pub fn python() -> Self {
        Params { body_both: false, label_off_body: false, ..Params::default() }
    }
}

const MAX_THICKNESS: i64 = 32767;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Shape {
    Circle { center: [i32; 2], radius: i32, color: Bgr, thickness: i32 },
    Line { a: [i32; 2], b: [i32; 2], color: Bgr, thickness: i32, aa: bool },
    Rect { x0: f64, y0: f64, x1: f64, y1: f64, fill: Bgr },
    Text { x: f64, y: f64, text: String, size: i64, color: Bgr },
    Hershey { org: [i32; 2], text: String, scale: f64, color: Bgr, thickness: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawMark {
    pub kind: MarkKind,
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

impl From<&Mark> for DrawMark {
    fn from(m: &Mark) -> DrawMark {
        DrawMark { kind: m.kind, x: m.det.x, y: m.det.y, r: m.det.r }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VLine {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub head: Option<f64>,
    pub body: Option<f64>,
    pub weak: bool,
    pub off: Option<[f64; 2]>,
}

impl From<&Line> for VLine {
    fn from(l: &Line) -> VLine {
        VLine { x: l.x as f64, y: l.y as f64, r: l.r as f64, head: l.vl.head_axis, body: l.vl.body_dir, weak: l.vl.weak, off: l.off }
    }
}

pub fn chord_half(reach: f64, off: f64) -> f64 {
    py_max(0.0, reach * reach - off * off).sqrt()
}

pub type Measure<'a> = &'a dyn Fn(&str, i64) -> [f64; 4];

fn py_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn py_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

fn cv_int(v: f64) -> Result<i32, String> {
    let t = v.trunc();
    if t.is_finite() && (-2147483648.0..=2147483647.0).contains(&t) { Ok(t as i32) } else { Err(format!("그릴 수 없는 값입니다: {v}")) }
}

fn cv_thick(t: i64) -> Result<i32, String> {
    if (1..=MAX_THICKNESS).contains(&t) { Ok(t as i32) } else { Err(format!("그릴 수 없는 선 두께입니다: {t}")) }
}

fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b.max(1))
}

pub fn ring_thickness(p: &Params, w: usize) -> i64 {
    (p.thick_min).max(floor_div(w as i64, p.thick_div))
}

pub fn font_size(p: &Params, w: usize) -> i64 {
    p.font_min.max(floor_div(w as i64, p.font_div))
}

fn kind_color(p: &Params, k: MarkKind) -> Bgr {
    match k {
        MarkKind::Screw => p.blue,
        MarkKind::Absent | MarkKind::Ignored => p.grey,
    }
}

pub fn seg(p: &Params, p0: [i32; 2], p1: [i32; 2], color: Bgr, t: i64, dashed: bool) -> Result<Vec<Shape>, String> {
    let thickness = cv_thick(t)?;
    let line = |a: [i32; 2], b: [i32; 2]| Shape::Line { a, b, color, thickness, aa: true };
    if !dashed {
        return Ok(vec![line(p0, p1)]);
    }
    let n = p.dash_parts.max(1);
    let at = |i: i64| -> [i32; 2] {
        let f = |a: i32, b: i32| (a as f64 + ((b as i64 - a as i64) * i) as f64 / n as f64).trunc() as i32;
        [f(p0[0], p1[0]), f(p0[1], p1[1])]
    };
    Ok((0..n).step_by(2).map(|i| line(at(i), at(i + 1))).collect())
}

pub fn body_segments(p: &Params, [x, y, r]: [f64; 3], dir: f64, off: Option<f64>) -> Vec<[[f64; 2]; 2]> {
    let (c, s) = (dir.to_radians().cos(), dir.to_radians().sin());
    let sides: &[f64] = if p.body_both { &[1.0, -1.0] } else { &[1.0] };
    sides
        .iter()
        .map(|side| (c * side, s * side))
        .map(|(ux, uy)| match off {
            None => [p.body_from, p.body_to].map(|k| [x + ux * r * k, y + uy * r * k]),
            Some(o) => {
                let (fx, fy) = (x - s * o, y + c * o);
                [p.body_from, p.body_to].map(|k| chord_half(r * k, o)).map(|t| [fx + ux * t, fy + uy * t])
            }
        })
        .collect()
}

fn line_thickness(p: &Params, r: f64) -> i64 {
    p.line_thick_min.max(py_round(r * p.line_thick))
}

fn body_line_boxes(p: &Params, lines: &[Option<VLine>]) -> Vec<[f64; 4]> {
    let n = p.dash_parts.max(1);
    let one = |ln: &VLine, dir: f64| -> Vec<[f64; 4]> {
        let half = line_thickness(p, ln.r) as f64 / 2.0;
        let split = |[a, b]: [[f64; 2]; 2]| {
            let at = move |i: i64| [0, 1].map(|k| a[k] + (b[k] - a[k]) * i as f64 / n as f64);
            (0..n).map(move |i| (at(i), at(i + 1))).map(move |(u, v)| [u[0].min(v[0]) - half, u[1].min(v[1]) - half, u[0].max(v[0]) + half, u[1].max(v[1]) + half])
        };
        body_segments(p, [ln.x, ln.y, ln.r], dir, ln.off.map(|o| o[1])).into_iter().flat_map(split).collect()
    };
    lines.iter().flatten().filter_map(|ln| ln.body.map(|b| one(ln, b))).flatten().collect()
}

pub fn line_shapes(p: &Params, lines: &[Option<VLine>]) -> Result<Vec<Shape>, String> {
    lines.iter().flatten().try_fold(Vec::new(), |mut out, ln| {
        let rt = ln.r * p.line_thick;
        if !rt.is_finite() {
            return Err(format!("가상 선의 반지름을 쓸 수 없습니다: {}", ln.r));
        }
        let t = line_thickness(p, ln.r);
        let (x, y, r) = (ln.x, ln.y, ln.r);
        if let Some(h) = ln.head {
            let rad = h.to_radians();
            match ln.off {
                None => {
                    let u = (rad.cos() * r * p.head_len, rad.sin() * r * p.head_len);
                    out.extend(seg(p, [cv_int(x - u.0)?, cv_int(y - u.1)?], [cv_int(x + u.0)?, cv_int(y + u.1)?], p.head_line, t, ln.weak)?);
                }
                Some([o, _]) => {
                    let (c, s) = (rad.cos(), rad.sin());
                    let reach = r * p.head_len;
                    let half = py_max(chord_half(reach, o), 0.3 * reach);
                    let (fx, fy) = (x - s * o, y + c * o);
                    out.extend(seg(p, [cv_int(fx - c * half)?, cv_int(fy - s * half)?], [cv_int(fx + c * half)?, cv_int(fy + s * half)?], p.head_line, t, ln.weak)?);
                }
            }
        }
        if let Some(b) = ln.body {
            for [a, e] in body_segments(p, [x, y, r], b, ln.off.map(|o| o[1])) {
                out.extend(seg(p, [cv_int(a[0])?, cv_int(a[1])?], [cv_int(e[0])?, cv_int(e[1])?], p.body_line, t, ln.weak)?);
            }
        }
        Ok(out)
    })
}

fn overlap(b: [f64; 4], t: [f64; 4]) -> f64 {
    let [bx, by, bw, bh] = b;
    let [a, bb, c, d] = t;
    py_max(0.0, py_min(bx + bw, c) - py_max(bx, a)) * py_max(0.0, py_min(by + bh, d) - py_max(by, bb))
}

pub fn label_shapes(p: &Params, marks: &[DrawMark], labels: &[Option<String>], avoid: &[[f64; 4]], w: usize, h: usize, measure: Option<Measure>) -> Result<Vec<Shape>, String> {
    let fs = font_size(p, w);
    let items: Vec<(&DrawMark, &String)> = marks.iter().zip(labels).filter_map(|(m, t)| t.as_ref().filter(|t| !t.is_empty()).map(|t| (m, t))).collect();
    let Some(measure) = measure else {
        return items
            .iter()
            .map(|(m, text)| {
                let thickness = cv_thick(1.max(floor_div(fs, p.hershey_thick_div)))?;
                let digits: String = text.chars().filter(char::is_ascii_digit).collect();
                let text = if digits.is_empty() { "?".to_string() } else { digits };
                let org = [cv_int(m.x + m.r * p.hershey_gap)?, cv_int(m.y)?];
                Ok(Shape::Hershey { org, text, scale: fs as f64 / p.hershey_div, color: kind_color(p, m.kind), thickness })
            })
            .collect();
    };
    let pad = p.pad_min.max(floor_div(fs, p.pad_div)) as f64;
    let (wf, hf) = (w as f64, h as f64);
    let taken0: Vec<[f64; 4]> = marks.iter().map(|m| [m.x - m.r * p.taken, m.y - m.r * p.taken, m.x + m.r * p.taken, m.y + m.r * p.taken]).chain(avoid.iter().copied()).collect();
    let (_, shapes) = items.iter().fold((taken0, Vec::new()), |(mut taken, mut out), (m, text)| {
        let [x0, y0, x1, y1] = measure(text, fs);
        let (bw, bh) = (x1 - x0 + 2.0 * pad, y1 - y0 + 2.0 * pad);
        let g = m.r * p.label_gap + pad;
        let (x, y) = (m.x, m.y);
        let spots = [(x + g, y - bh / 2.0), (x - g - bw, y - bh / 2.0), (x - bw / 2.0, y + g), (x - bw / 2.0, y - g - bh)];
        let mut best: Option<(f64, f64, f64)> = None;
        for (bx, by) in spots {
            let bx = py_min(py_max(0.0, bx), py_max(0.0, wf - bw));
            let by = py_min(py_max(0.0, by), py_max(0.0, hf - bh));
            let cost = taken.iter().fold(0.0, |s, t| s + overlap([bx, by, bw, bh], *t));
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, bx, by));
            }
            if cost == 0.0 {
                break;
            }
        }
        let (_, bx, by) = best.unwrap_or((0.0, 0.0, 0.0));
        taken.push([bx, by, bx + bw, by + bh]);
        out.push(Shape::Rect { x0: bx, y0: by, x1: bx + bw, y1: by + bh, fill: p.label_box });
        out.push(Shape::Text { x: bx + pad - x0, y: by + pad - y0, text: (*text).clone(), size: fs, color: kind_color(p, m.kind) });
        (taken, out)
    });
    Ok(shapes)
}

pub fn scene(p: &Params, marks: &[DrawMark], labels: &[Option<String>], lines: &[Option<VLine>], w: usize, h: usize, measure: Option<Measure>) -> Result<Vec<Shape>, String> {
    let mut out = marks.iter().try_fold(Vec::new(), |mut out, m| {
        let t = cv_thick(ring_thickness(p, w))?;
        let color = kind_color(p, m.kind);
        let radius = cv_int(py_max(p.ring_min, m.r * p.ring))?;
        out.push(Shape::Circle { center: [cv_int(m.x)?, cv_int(m.y)?], radius, color, thickness: t });
        if m.kind == MarkKind::Absent {
            out.push(Shape::Line { a: [cv_int(m.x - m.r)?, cv_int(m.y - m.r)?], b: [cv_int(m.x + m.r)?, cv_int(m.y + m.r)?], color, thickness: t, aa: false });
        }
        Ok::<_, String>(out)
    })?;
    out.extend(line_shapes(p, lines)?);
    if labels.iter().any(|l| l.as_ref().is_some_and(|t| !t.is_empty())) {
        let avoid = if p.label_off_body { body_line_boxes(p, lines) } else { vec![] };
        out.extend(label_shapes(p, marks, labels, &avoid, w, h, measure)?);
    }
    Ok(out)
}

pub fn scene_of_result(p: &Params, marks: &[Mark], summary: &crate::inspect::Summary, w: usize, h: usize, measure: Option<Measure>) -> Result<Vec<Shape>, String> {
    let ms: Vec<DrawMark> = marks.iter().map(DrawMark::from).collect();
    let ls: Vec<Option<VLine>> = summary.lines.iter().map(|l| l.as_ref().map(VLine::from)).collect();
    scene(p, &ms, &summary.labels, &ls, w, h, measure)
}

pub fn without_ignored(marks: &[DrawMark], labels: &[Option<String>]) -> (Vec<DrawMark>, Vec<Option<String>>) {
    let keep: Vec<usize> = (0..marks.len()).filter(|&i| marks[i].kind != MarkKind::Ignored).collect();
    (keep.iter().map(|&i| marks[i].clone()).collect(), keep.iter().filter_map(|&i| labels.get(i).cloned()).collect())
}

pub fn shown_scene_of_result(p: &Params, marks: &[Mark], summary: &crate::inspect::Summary, w: usize, h: usize, measure: Option<Measure>) -> Result<Vec<Shape>, String> {
    let ms: Vec<DrawMark> = marks.iter().map(DrawMark::from).collect();
    let (ms, labels) = without_ignored(&ms, &summary.labels);
    let ls: Vec<Option<VLine>> = summary.lines.iter().map(|l| l.as_ref().map(VLine::from)).collect();
    scene(p, &ms, &labels, &ls, w, h, measure)
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordDrawing {
    pub marks: Vec<DrawMark>,
    pub labels: Vec<Option<String>>,
    pub lines: Vec<Option<VLine>>,
}

impl RecordDrawing {
    pub fn shown(self) -> RecordDrawing {
        let (marks, labels) = without_ignored(&self.marks, &self.labels);
        RecordDrawing { marks, labels, lines: self.lines }
    }
}

pub fn view_size(p: &Params, w: usize, h: usize) -> (usize, usize) {
    let side = w.max(h);
    if side <= p.view_side {
        return (w, h);
    }
    let k = p.view_side as f64 / side as f64;
    (py_round(w as f64 * k).max(0) as usize, py_round(h as f64 * k).max(0) as usize)
}

fn num(v: Option<&Json>, what: &str) -> Result<f64, String> {
    v.and_then(Json::num).ok_or_else(|| format!("기록의 {what} 값이 수가 아닙니다"))
}

pub fn record_scale(rec: &Json, width: usize) -> Result<f64, String> {
    if !matches!(rec, Json::Dict(_)) {
        return Err("기록 줄이 객체가 아닙니다".into());
    }
    match rec.get("size").filter(|s| s.truthy()) {
        None => Ok(1.0),
        Some(Json::List(s)) => {
            let first = &s[0];
            let w = width as f64;
            match first {
                Json::Int(t) if t.parse::<f64>().is_ok_and(f64::is_infinite) => Ok(if t.starts_with('-') { -0.0 } else { 0.0 }),
                _ => {
                    let d = num(Some(first), "size")?;
                    if d == 0.0 { Err("기록의 size 가 0 입니다".into()) } else { Ok(w / d) }
                }
            }
        }
        Some(_) => Err("기록의 size 가 목록이 아닙니다".into()),
    }
}

fn py_eq(a: &Json, b: &Json) -> bool {
    let as_int = |v: &Json| -> Option<String> {
        match v {
            Json::Int(s) => Some(s.clone()),
            Json::Bool(x) => Some((*x as i64).to_string()),
            Json::Float(f) => exact_int_text(*f),
            _ => None,
        }
    };
    match (a, b) {
        (Json::Float(x), Json::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Json::Float(f), other) | (other, Json::Float(f)) if matches!(other, Json::Int(_) | Json::Bool(_)) => as_int(&Json::Float(*f)).is_some_and(|t| Some(t) == as_int(other)),
        (Json::Int(_) | Json::Bool(_), Json::Int(_) | Json::Bool(_)) => as_int(a) == as_int(b),
        (Json::Null, Json::Null) => true,
        (Json::Str(x), Json::Str(y)) => x == y,
        (Json::List(x), Json::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| py_eq(a, b)),
        (Json::Dict(x), Json::Dict(y)) => x.len() == y.len() && x.iter().all(|(k, v)| b.get(k).is_some_and(|w| py_eq(v, w))),
        _ => false,
    }
}

fn unread_text(status: &str) -> Option<&'static str> {
    match status {
        "none" => Some("선 없음"),
        "partial" => Some("각도 못 읽음"),
        "unclear" => Some("선 불명"),
        _ => None,
    }
}

fn record_vo(sc: &Json, k: f64) -> Option<[f64; 2]> {
    let Some(Json::List(v)) = sc.get("vo") else { return None };
    let [a, b] = v.as_slice() else { return None };
    let (a, b) = (py_float(a)? * k, py_float(b)? * k);
    (a.is_finite() && b.is_finite()).then_some([a, b])
}

fn record_vl(vl: &Json) -> Result<(Option<f64>, Option<f64>, bool), String> {
    let Json::List(v) = vl else { return Err("기록의 vl 이 [머리, 몸체, 약함] 이 아닙니다".into()) };
    let [h, b, weak] = v.as_slice() else { return Err("기록의 vl 이 세 칸이 아닙니다".into()) };
    let dir = |d: &Json| -> Result<Option<f64>, String> {
        match d {
            Json::Null => Ok(None),
            other => num(Some(other), "vl").map(Some),
        }
    };
    Ok((dir(h)?, dir(b)?, weak.truthy()))
}

fn record_text(sc: &Json) -> Result<(MarkKind, String), String> {
    let status = sc.get("status");
    match status {
        Some(Json::Str(s)) if s == "missing" => Ok((MarkKind::Absent, "못 찾음".into())),
        Some(Json::Str(s)) if s == "ok" => {
            let text = match sc.get("deg").filter(|d| d.truthy()) {
                None => "0°".to_string(),
                Some(Json::Int(t)) => format!("{}{t}°", if t.starts_with('-') { "" } else { "+" }),
                Some(Json::Bool(_)) => "+1°".to_string(),
                Some(_) => return Err("기록의 deg 가 정수가 아닙니다".into()),
            };
            Ok((MarkKind::Screw, text))
        }
        Some(Json::List(_) | Json::Dict(_)) => Err("기록의 status 를 읽을 수 없습니다".into()),
        Some(Json::Str(s)) => Ok((MarkKind::Screw, unread_text(s).unwrap_or("").to_string())),
        _ => Ok((MarkKind::Screw, String::new())),
    }
}

pub fn marks_from_record(rec: &Json, width: usize) -> Result<RecordDrawing, String> {
    let k = record_scale(rec, width)?;
    let list = |key: &str| -> Result<Vec<Json>, String> {
        match rec.get(key).filter(|v| v.truthy()) {
            None => Ok(vec![]),
            Some(Json::List(a)) => Ok(a.clone()),
            Some(_) => Err(format!("기록의 {key} 가 목록이 아닙니다")),
        }
    };
    let mut out = RecordDrawing { marks: vec![], labels: vec![], lines: vec![] };
    let mut used: Vec<[Json; 3]> = vec![];
    for sc in list("screws")? {
        if !matches!(sc, Json::Dict(_)) {
            return Err("기록의 나사 줄이 객체가 아닙니다".into());
        }
        let (x, y, r) = (num(sc.get("x"), "x")? * k, num(sc.get("y"), "y")? * k, num(sc.get("r"), "r")? * k);
        if let Some(c) = sc.get("conf").filter(|c| c.truthy()) {
            py_float(c).ok_or("기록의 conf 가 수가 아닙니다")?;
        }
        let line = match sc.get("vl").filter(|v| v.truthy()) {
            Some(vl) => {
                let ax = num(sc.get("ax").or(sc.get("x")), "ax")? * k;
                let ay = num(sc.get("ay").or(sc.get("y")), "ay")? * k;
                let (head, body, weak) = record_vl(vl)?;
                if !(r * 0.1).is_finite() {
                    return Err("기록의 r 로 선 두께를 셀 수 없습니다".into());
                }
                Some(VLine { x: ax, y: ay, r, head, body, weak, off: record_vo(&sc, k) })
            }
            None => None,
        };
        let (kind, text) = record_text(&sc)?;
        if kind == MarkKind::Screw {
            used.push([sc.get("x"), sc.get("y"), sc.get("r")].map(|v| v.cloned().unwrap_or(Json::Null)));
        }
        let n = sc.get("n").ok_or("기록의 나사 줄에 n 이 없습니다")?;
        out.lines.push(line);
        out.marks.push(DrawMark { kind, x, y, r });
        let plain = matches!(sc.get("status"), Some(Json::Str(s)) if s.is_empty());
        out.labels.push(Some(if plain { format!("{}번", py_str(n)) } else { format!("{}번 {text}", py_str(n)) }));
    }
    for d in list("dets")? {
        let Json::List(d) = d else { return Err("기록의 dets 한 칸이 목록이 아닙니다".into()) };
        let first3 = &d[..d.len().min(3)];
        match used.iter().position(|u| first3.len() == 3 && u.iter().zip(first3).all(|(a, b)| py_eq(a, b))) {
            Some(i) => {
                used.remove(i);
            }
            None => {
                let at = |i: usize| num(d.get(i), "dets");
                let (x, y, r) = (at(0)? * k, at(1)? * k, at(2)? * k);
                d.get(3).ok_or("기록의 dets 한 칸이 네 칸이 아닙니다")?;
                out.marks.push(DrawMark { kind: MarkKind::Ignored, x, y, r });
                out.labels.push(None);
            }
        }
    }
    Ok(out)
}

pub fn tile_spot(sc: &Json) -> Option<[f64; 3]> {
    let f = |k: &str| sc.get(k).and_then(py_float);
    match sc {
        Json::Dict(_) => Some([f("x")?, f("y")?, f("r")?]),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TilePlan {
    Dark,
    Full { x0: usize, y0: usize, x1: usize, y1: usize, area: bool },
    Part { src: [usize; 4], dst: [usize; 4], area: bool },
}

pub fn tile_plan(p: &Params, spot: Option<[f64; 3]>, k: f64, w: usize, h: usize) -> TilePlan {
    let Some([x, y, r]) = spot else { return TilePlan::Dark };
    let tile = p.tile as f64;
    let (x, y) = (x * k, y * k);
    let half = py_min(w.max(h) as f64, py_max(2.0, 2.0 * r * k));
    let rounded = [x - half, y - half, x + half, y + half].map(f64::round_ties_even);
    if rounded.iter().any(|v| !v.is_finite()) {
        return TilePlan::Dark;
    }
    let [x0, y0, x1, y1] = rounded;
    let (wf, hf) = (w as f64, h as f64);
    let (a0, b0, a1, b1) = (py_max(0.0, x0), py_max(0.0, y0), py_min(wf, x1), py_min(hf, y1));
    let area = y1 - y0 > tile;
    if (a0, b0, a1, b1) == (x0, y0, x1, y1) {
        if a1 <= a0 || b1 <= b0 {
            return TilePlan::Dark;
        }
        return TilePlan::Full { x0: a0 as usize, y0: b0 as usize, x1: a1 as usize, y1: b1 as usize, area };
    }
    if !(a1 > a0 && b1 > b0) {
        return TilePlan::Dark;
    }
    let (fx, fy) = (tile / (x1 - x0), tile / (y1 - y0));
    let p0 = py_min(tile - 1.0, ((a0 - x0) * fx).round_ties_even());
    let q0 = py_min(tile - 1.0, ((b0 - y0) * fy).round_ties_even());
    let p1 = py_min(tile, py_max(p0 + 1.0, ((a1 - x0) * fx).round_ties_even()));
    let q1 = py_min(tile, py_max(q0 + 1.0, ((b1 - y0) * fy).round_ties_even()));
    TilePlan::Part { src: [a0, b0, a1, b1].map(|v| v as usize), dst: [p0, q0, p1, q1].map(|v| v as usize), area }
}

pub fn resize_roi(img: &Image, roi: [usize; 4], ow: usize, oh: usize, area: bool) -> Option<Vec<u8>> {
    let [x0, y0, x1, y1] = roi;
    if img.bgr.len() != img.w * img.h * 3 || x1 <= x0 || y1 <= y0 || x1 > img.w || y1 > img.h || ow == 0 || oh == 0 {
        return None;
    }
    let mut out = vec![0u8; ow * oh * 3];
    let src = img.bgr[(y0 * img.w + x0) * 3..].as_ptr();
    let ci = |v: usize| c_int::try_from(v).ok();
    let rc = unsafe { sb_misc_resize(src, ci(x1 - x0)?, ci(y1 - y0)?, img.w * 3, ci(ow)?, ci(oh)?, area as c_int, out.as_mut_ptr()) };
    (rc == 0).then_some(out)
}

pub fn encode_jpg(img: &Image, quality: i32) -> Option<Vec<u8>> {
    if img.w == 0 || img.h == 0 || img.bgr.len() != img.w * img.h * 3 {
        return None;
    }
    let (mut p, mut len): (*mut c_uchar, usize) = (std::ptr::null_mut(), 0);
    let rc = unsafe { sb_misc_imencode_jpg(img.bgr.as_ptr(), c_int::try_from(img.w).ok()?, c_int::try_from(img.h).ok()?, quality, &mut p, &mut len) };
    if rc != 0 || p.is_null() {
        return None;
    }
    let out = unsafe { std::slice::from_raw_parts(p, len).to_vec() };
    unsafe { sb_misc_free(p as *mut c_void) };
    Some(out)
}

pub fn make_tile(p: &Params, img: &Image, plan: TilePlan) -> Vec<u8> {
    let t = p.tile;
    let dark: Vec<u8> = p.tile_dark.iter().copied().cycle().take(t * t * 3).collect();
    match plan {
        TilePlan::Dark => dark,
        TilePlan::Full { x0, y0, x1, y1, area } => resize_roi(img, [x0, y0, x1, y1], t, t, area).unwrap_or(dark),
        TilePlan::Part { src, dst: [p0, q0, p1, q1], area } => match resize_roi(img, src, p1 - p0, q1 - q0, area) {
            Some(part) => (0..q1 - q0).fold(dark, |mut tile, row| {
                let at = ((q0 + row) * t + p0) * 3;
                tile[at..at + (p1 - p0) * 3].copy_from_slice(&part[row * (p1 - p0) * 3..(row + 1) * (p1 - p0) * 3]);
                tile
            }),
            None => dark,
        },
    }
}

pub fn tile_strip(p: &Params, img: &Image, spots: &[Option<[f64; 3]>], k: f64) -> Option<Image> {
    let n = spots.len().min(p.tile_max);
    if n == 0 {
        return None;
    }
    let t = p.tile;
    let tiles: Vec<Vec<u8>> = spots[..n].iter().map(|s| make_tile(p, img, tile_plan(p, *s, k, img.w, img.h))).collect();
    let bgr = (0..t).flat_map(|row| tiles.iter().flat_map(move |tl| tl[row * t * 3..(row + 1) * t * 3].iter().copied())).collect();
    Some(Image { w: t * n, h: t, bgr })
}

pub fn crop_tiles(p: &Params, img: &Image, spots: &[Option<[f64; 3]>], k: f64) -> Option<(Vec<u8>, usize)> {
    let strip = tile_strip(p, img, spots, k)?;
    let n = strip.w / p.tile.max(1);
    encode_jpg(&strip, p.tile_quality).map(|j| (j, n))
}

pub fn record_crops(p: &Params, img: &Image, rec: &Json) -> Option<Vec<u8>> {
    let spots: Vec<Option<[f64; 3]>> = match rec.get("screws") {
        Some(Json::List(s)) if !s.is_empty() => s.iter().map(tile_spot).collect(),
        Some(Json::Str(s)) if !s.is_empty() => s.chars().map(|_| None).collect(),
        _ => return None,
    };
    let k = record_scale(rec, img.w).ok()?;
    crop_tiles(p, img, &spots, k).map(|(j, _)| j)
}

pub fn screw_spots(screws: &[crate::inspect::Screw]) -> Vec<Option<[f64; 3]>> {
    screws.iter().map(|s| Some([s.x as f64, s.y as f64, s.r as f64])).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HintIn {
    pub faces: Option<i64>,
    pub found: Option<i64>,
    pub expected: Option<i64>,
    pub ignored: Option<i64>,
    pub face: Option<i64>,
    pub face_by: Option<String>,
    pub face_sure: bool,
    pub face_best: Option<i64>,
}

pub fn face_why(why: &str) -> Option<&'static str> {
    match why {
        "unsure" => Some("사진을 면 사진과 맞추지 못해 나사 자리는 비교하지 않았습니다"),
        "other" => Some("나사 자리는 비교하지 않았습니다"),
        "move" => Some("면 사진에서 나사 자리를 옮기지 못해 나사 자리는 비교하지 않았습니다"),
        _ => None,
    }
}

fn show(v: Option<i64>) -> String {
    v.map_or_else(|| "None".into(), |v| v.to_string())
}

pub fn result_hint(res: &HintIn, by_count: bool, skipped: bool, why: Option<&str>) -> String {
    let many = res.faces.filter(|&f| f != 0).unwrap_or(1) > 1;
    let (found, expected) = (res.found.unwrap_or(0), res.expected.unwrap_or(0));
    let by = res.face_by.as_deref();
    let face = show(res.face);
    let where_ = |s: &str| if many { format!("면 번호(지금 {face}면)와 {s}") } else { s.to_string() };
    let notes = [
        (by == Some("order") && many).then(|| format!("면을 알아보지 못해 순서대로 {face}면으로 기록했습니다")),
        (by == Some("chosen") && res.face_sure && res.face_best != res.face).then(|| format!("사진은 {}면과 닮았습니다. 고른 {face}면으로 기록했습니다", show(res.face_best))),
        skipped.then(|| match why {
            Some("unsure") if by == Some("order") && many => "나사 자리는 비교하지 않았습니다".to_string(),
            Some(w) if face_why(w).is_some() => face_why(w).unwrap_or_default().to_string(),
            _ => "사진 크기가 정의를 등록한 사진과 달라 나사 자리는 비교하지 않았습니다".to_string(),
        }),
        (expected != 0 && !by_count && found == 0 && res.ignored.unwrap_or(0) != 0).then(|| format!("나사 자리에서 나사를 찾지 못했습니다. {}", where_("부품을 놓은 자리를 확인하세요"))),
        (expected != 0 && by_count && found > expected).then(|| format!("찾은 나사가 나사 수보다 {}개 많습니다. {}", found - expected, where_("정의의 나사 수를 확인하세요"))),
    ];
    notes.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::parse_json;

    fn p() -> Params {
        Params::default()
    }

    fn mk(kind: MarkKind, x: f64, y: f64, r: f64) -> DrawMark {
        DrawMark { kind, x, y, r }
    }

    fn fake_font(text: &str, size: i64) -> [f64; 4] {
        [0.0, 2.0, 10.0 * text.chars().count() as f64, size as f64 + 2.0]
    }

    #[test]
    fn sizes_follow_image_width() {
        assert_eq!(ring_thickness(&p(), 1280), 4);
        assert_eq!(ring_thickness(&p(), 500), 2);
        assert_eq!(font_size(&p(), 1280), 26);
        assert_eq!(font_size(&p(), 600), 14);
    }

    #[test]
    fn circle_radius_floor_and_truncation() {
        let s = scene(&p(), &[mk(MarkKind::Screw, 10.9, -3.7, 2.0), mk(MarkKind::Screw, 50.0, 50.0, 20.0)], &[], &[], 1280, 800, None).unwrap();
        assert_eq!(s[0], Shape::Circle { center: [10, -3], radius: 6, color: [255, 200, 80], thickness: 4 }, "반지름 6 아래로 가지 않고 좌표는 0 쪽으로 자른다");
        assert_eq!(s[1], Shape::Circle { center: [50, 50], radius: 24, color: [255, 200, 80], thickness: 4 });
    }

    #[test]
    fn absent_gets_grey_circle_and_one_diagonal() {
        let s = scene(&p(), &[mk(MarkKind::Absent, 100.0, 100.0, 10.5)], &[], &[], 600, 600, None).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[1], Shape::Line { a: [89, 89], b: [110, 110], color: [150, 150, 150], thickness: 2, aa: false });
    }

    #[test]
    fn nan_radius_still_draws_like_python_but_nan_center_fails() {
        let s = scene(&p(), &[mk(MarkKind::Screw, 5.0, 5.0, f64::NAN)], &[], &[], 600, 600, None).unwrap();
        assert!(matches!(s[0], Shape::Circle { radius: 6, .. }), "파이썬 max(6, nan) = 6");
        assert!(scene(&p(), &[mk(MarkKind::Screw, f64::NAN, 5.0, 3.0)], &[], &[], 600, 600, None).is_err());
        assert!(scene(&p(), &[mk(MarkKind::Screw, 3e9, 5.0, 3.0)], &[], &[], 600, 600, None).is_err(), "int32 밖");
        assert!(scene(&p(), &[mk(MarkKind::Screw, 5.0, 5.0, f64::INFINITY)], &[], &[], 600, 600, None).is_err());
    }

    #[test]
    fn virtual_line_endpoints() {
        let ln = VLine { x: 100.0, y: 100.0, r: 20.0, head: Some(0.0), body: Some(90.0), weak: false, off: None };
        let s = line_shapes(&p(), &[None, Some(ln)]).unwrap();
        assert_eq!(s[0], Shape::Line { a: [82, 100], b: [118, 100], color: [0, 210, 255], thickness: 2, aa: true }, "머리: 가운데에서 0.9r");
        assert_eq!(s[1], Shape::Line { a: [100, 126], b: [100, 152], color: [255, 80, 255], thickness: 2, aa: true }, "몸체: 1.3r ~ 2.6r");
        assert_eq!(s[2], Shape::Line { a: [100, 74], b: [100, 48], color: [255, 80, 255], thickness: 2, aa: true }, "몸체의 맞은편: 1.3r ~ 2.6r");
        assert_eq!(s.len(), 3);
        let py = line_shapes(&Params::python(), &[None, Some(ln)]).unwrap();
        assert_eq!(py[..], s[..2], "파이썬은 표시가 있는 쪽 하나만");
        let thick = line_shapes(&p(), &[Some(VLine { r: 45.0, head: Some(0.0), body: None, ..ln })]).unwrap();
        assert!(matches!(thick[0], Shape::Line { thickness: 4, .. }), "round(4.5) = 4 (짝수 쪽)");
        let thick = line_shapes(&p(), &[Some(VLine { r: 55.0, head: Some(0.0), body: None, ..ln })]).unwrap();
        assert!(matches!(thick[0], Shape::Line { thickness: 6, .. }), "round(5.5) = 6");
    }

    #[test]
    fn virtual_line_with_offsets_is_shifted_sideways() {
        let ends = |s: &Shape| match s {
            Shape::Line { a, b, .. } => (*a, *b),
            _ => panic!(),
        };
        let centred = VLine { x: 100.0, y: 100.0, r: 20.0, head: Some(0.0), body: Some(90.0), weak: false, off: None };
        let zero = line_shapes(&p(), &[Some(VLine { off: Some([0.0, 0.0]), ..centred })]).unwrap();
        assert_eq!(zero, line_shapes(&p(), &[Some(centred)]).unwrap());
        let s = line_shapes(&p(), &[Some(VLine { off: Some([6.0, 5.0]), ..centred })]).unwrap();
        assert_eq!(ends(&s[0]), ([83, 106], [116, 106]));
        assert_eq!(ends(&s[1]), ([95, 125], [95, 151]));
        assert_eq!(ends(&s[2]), ([95, 74], [95, 48]), "맞은편도 같은 직선 (x = 95) 위");
        let s = line_shapes(&p(), &[Some(VLine { off: Some([-6.0, -5.0]), ..centred })]).unwrap();
        assert_eq!((ends(&s[0]), ends(&s[1])), (([83, 94], [116, 94]), ([105, 125], [105, 151])));
        let s = line_shapes(&p(), &[Some(VLine { off: Some([19.0, 30.0]), ..centred })]).unwrap();
        assert_eq!(ends(&s[0]), ([94, 119], [105, 119]));
        assert_eq!((ends(&s[1]), ends(&s[2])), (([70, 100], [70, 142]), ([70, 100], [70, 57])));
        assert_eq!((chord_half(5.0, 3.0), chord_half(5.0, -4.0), chord_half(5.0, 7.0)), (4.0, 3.0, 0.0));
    }

    #[test]
    fn body_segments_lie_on_the_fitted_line_on_both_sides() {
        let (x, y, r) = (321.0, 207.0, 19.0);
        for dir in [0.0f64, 5.0, 45.0, 90.0, 130.0, 180.0, 235.0, 305.0, 359.9] {
            for off in [None, Some(0.0), Some(3.0), Some(-2.5), Some(6.0), Some(-14.0)] {
                let (c, s) = (dir.to_radians().cos(), dir.to_radians().sin());
                let o = off.unwrap_or(0.0);
                let foot = [x - s * o, y + c * o];
                let segs = body_segments(&p(), [x, y, r], dir, off);
                assert_eq!(segs.len(), 2);
                for (seg, side) in segs.iter().zip([1.0, -1.0]) {
                    for (q, k) in seg.iter().zip([1.3, 2.6]) {
                        let (dx, dy) = (q[0] - x, q[1] - y);
                        assert!((-s * dx + c * dy - o).abs() < 1e-9, "{dir} {off:?}: 직선에서 벗어남");
                        assert!((dx.hypot(dy) - k * r).abs() < 1e-9, "{dir} {off:?}: {k} r 원 위");
                        assert!((c * dx + s * dy) * side > 0.0, "{dir} {off:?}: 앞의 것이 표시 쪽, 뒤의 것이 맞은편");
                    }
                }
                for i in 0..2 {
                    for k in 0..2 {
                        assert!((segs[0][i][k] + segs[1][i][k] - 2.0 * foot[k]).abs() < 1e-9, "{dir} {off:?}: 발에 대해 맞은편");
                    }
                }
                assert_eq!(body_segments(&Params::python(), [x, y, r], dir, off), segs[..1]);
            }
        }
    }

    #[test]
    fn weak_body_line_is_dashed_on_both_sides() {
        let ln = VLine { x: 200.0, y: 100.0, r: 40.0, head: None, body: Some(0.0), weak: true, off: Some([0.0, 0.0]) };
        let ends: Vec<([i32; 2], [i32; 2])> = line_shapes(&p(), &[Some(ln)]).unwrap().iter().map(|s| match s {
            Shape::Line { a, b, color: [255, 80, 255], thickness: 4, aa: true } => (*a, *b),
            other => panic!("{other:?}"),
        }).collect();
        let x: Vec<(i32, i32)> = ends.iter().map(|(a, b)| (a[0], b[0])).collect();
        assert_eq!(x, vec![(252, 258), (265, 271), (278, 284), (291, 297), (148, 141), (135, 128), (122, 115), (109, 102)]);
        assert!(ends.iter().all(|(a, b)| a[1] == 100 && b[1] == 100));
        let solid = line_shapes(&p(), &[Some(VLine { weak: false, ..ln })]).unwrap();
        assert_eq!(solid.len(), 2, "뚜렷한 선은 실선 둘");
    }

    #[test]
    fn body_line_partly_outside_the_picture_keeps_its_place() {
        let ln = VLine { x: 20.0, y: 10.0, r: 20.0, head: None, body: Some(0.0), weak: false, off: Some([0.0, 4.0]) };
        let s = scene(&p(), &[mk(MarkKind::Screw, 20.0, 10.0, 20.0)], &[], &[Some(ln)], 600, 400, None).unwrap();
        let ends: Vec<_> = s.iter().filter_map(|s| if let Shape::Line { a, b, .. } = s { Some((*a, *b)) } else { None }).collect();
        assert_eq!(ends, vec![([45, 14], [71, 14]), ([-5, 14], [-31, 14])]);
        assert_eq!(line_shapes(&p(), &[Some(VLine { body: None, ..ln })]).unwrap(), vec![], "못 읽은 선은 양쪽 다 없다");
    }

    #[test]
    fn record_line_offsets_are_read_and_scaled() {
        let r = rec(r#"{"size": [1280, 960], "screws": [
            {"n": 1, "x": 100, "y": 50, "r": 20, "conf": 0.5, "status": "ok", "deg": 40, "est": true, "vl": [150.0, 289.8, true], "vo": [1.5, -3.0]},
            {"n": 2, "x": 300, "y": 50, "r": 20, "conf": 0.5, "status": "ok", "deg": 10, "vl": [10.0, 20.0, false]},
            {"n": 3, "x": 500, "y": 50, "r": 20, "conf": 0.5, "status": "ok", "deg": 10, "vl": [10.0, 20.0, false], "vo": [1.0]},
            {"n": 4, "x": 700, "y": 50, "r": 20, "conf": 0.5, "status": "ok", "deg": 10, "vl": [10.0, 20.0, false], "vo": "x"}]}"#);
        let d = marks_from_record(&r, 640).unwrap();
        assert_eq!(d.lines[0], Some(VLine { x: 50.0, y: 25.0, r: 10.0, head: Some(150.0), body: Some(289.8), weak: true, off: Some([0.75, -1.5]) }));
        assert_eq!(d.labels[0], Some("1번 +40°".into()));
        assert_eq!(d.lines[1..].iter().map(|l| l.and_then(|l| l.off)).collect::<Vec<_>>(), vec![None, None, None]);
    }

    #[test]
    fn weak_line_is_four_dashes() {
        let s = seg(&p(), [0, 0], [-7, 15], [1, 2, 3], 2, true).unwrap();
        let ends: Vec<([i32; 2], [i32; 2])> = s.iter().map(|x| match x {
            Shape::Line { a, b, .. } => (*a, *b),
            _ => panic!(),
        }).collect();
        assert_eq!(ends, vec![([0, 0], [0, 1]), ([-1, 3], [-2, 5]), ([-3, 7], [-4, 9]), ([-5, 11], [-6, 13])]);
        assert!(seg(&p(), [0, 0], [1, 1], [1, 2, 3], 0, false).is_err(), "두께 0 은 OpenCV 가 받지 않는다");
    }

    #[test]
    fn line_without_directions_draws_nothing_but_needs_finite_r() {
        let ln = VLine { x: 1.0, y: 1.0, r: 1e9, head: None, body: None, weak: true, off: None };
        assert_eq!(line_shapes(&p(), &[Some(ln)]).unwrap(), vec![], "두께가 커도 그리지 않으면 괜찮다");
        assert!(line_shapes(&p(), &[Some(VLine { r: f64::NAN, ..ln })]).is_err());
        assert!(line_shapes(&p(), &[Some(VLine { head: Some(0.0), ..ln })]).is_err(), "두께 1e8 은 OpenCV 가 받지 않는다");
    }

    #[test]
    fn label_goes_right_then_left_when_blocked() {
        let marks = [mk(MarkKind::Screw, 100.0, 100.0, 10.0), mk(MarkKind::Screw, 140.0, 100.0, 10.0)];
        let labels = [Some("1번 0°".to_string()), None];
        let s = label_shapes(&p(), &marks, &labels, &[], 600, 400, Some(&fake_font)).unwrap();
        assert_eq!(s[0], Shape::Rect { x0: 100.0 - 15.5 - 56.0, y0: 90.0, x1: 100.0 - 15.5, y1: 110.0, fill: [17, 17, 17] });
        assert_eq!(s[1], Shape::Text { x: 28.5 + 3.0, y: 90.0 + 3.0 - 2.0, text: "1번 0°".into(), size: 14, color: [255, 200, 80] });
    }

    #[test]
    fn label_leaves_the_body_line_free() {
        let marks = [mk(MarkKind::Screw, 300.0, 200.0, 20.0)];
        let labels = [Some("1번 0°".to_string())];
        let at = |p: &Params, dir: f64| {
            let ln = VLine { x: 300.0, y: 200.0, r: 20.0, head: Some(dir), body: Some(dir), weak: false, off: None };
            let s = scene(p, &marks, &labels, &[Some(ln)], 600, 400, Some(&fake_font)).unwrap();
            s.iter().find_map(|s| if let Shape::Rect { x0, y0, .. } = s { Some((*x0, *y0)) } else { None }).unwrap()
        };
        let (right, below) = ((328.0, 190.0), (272.0, 228.0));
        assert_eq!((at(&p(), 0.0), at(&p(), 180.0), at(&p(), 10.0)), (below, below, below));
        assert_eq!((at(&p(), 90.0), at(&p(), 45.0), at(&p(), 135.0)), (right, right, right));
        assert_eq!(at(&Params::python(), 0.0), right);
    }

    #[test]
    fn label_clamps_inside_image_and_skips_empty_text() {
        let marks = [mk(MarkKind::Absent, 595.0, 2.0, 4.0)];
        let s = label_shapes(&p(), &marks, &[Some("9".into())], &[], 600, 400, Some(&fake_font)).unwrap();
        let Shape::Rect { x0, y0, .. } = s[0] else { panic!() };
        assert!(x0 >= 0.0 && x0 + 16.0 <= 600.0 && y0 == 0.0, "{x0} {y0}");
        assert!(label_shapes(&p(), &marks, &[Some(String::new())], &[], 600, 400, Some(&fake_font)).unwrap().is_empty());
        assert!(scene(&p(), &marks, &[Some(String::new())], &[], 600, 400, Some(&fake_font)).unwrap().len() == 2, "빈 글자만 있으면 글자를 그리지 않는다");
    }

    #[test]
    fn label_without_font_keeps_digits_only() {
        let marks = [mk(MarkKind::Screw, 10.0, 20.0, 10.0), mk(MarkKind::Ignored, 0.0, 0.0, 1.0)];
        let s = label_shapes(&p(), &marks, &[Some("12번 +3°".into()), Some("못 찾음".into())], &[], 1280, 800, None).unwrap();
        assert_eq!(s[0], Shape::Hershey { org: [23, 20], text: "123".into(), scale: 26.0 / 30.0, color: [255, 200, 80], thickness: 2 });
        assert!(matches!(&s[1], Shape::Hershey { text, color: [150, 150, 150], .. } if text == "?"));
    }

    #[test]
    fn ignored_marks_are_not_shown() {
        let marks = [mk(MarkKind::Screw, 10.0, 20.0, 10.0), mk(MarkKind::Absent, 5.0, 5.0, 3.0), mk(MarkKind::Ignored, 0.0, 0.0, 1.0), mk(MarkKind::Ignored, 9.0, 9.0, 2.0)];
        let labels = [Some("1번 +3°".to_string()), Some("2번 못 찾음".to_string()), None, None];
        let (m, l) = without_ignored(&marks, &labels);
        assert_eq!(m, marks[..2].to_vec());
        assert_eq!(l, labels[..2].to_vec());
        let d = RecordDrawing { marks: marks.to_vec(), labels: labels.to_vec(), lines: vec![None, None] }.shown();
        assert_eq!((d.marks.len(), d.labels.len(), d.lines.len()), (2, 2, 2));
        let s = scene(&p(), &d.marks, &d.labels, &d.lines, 1280, 800, None).unwrap();
        assert_eq!(s.iter().filter(|x| matches!(x, Shape::Circle { color: [150, 150, 150], .. })).count(), 1);
    }

    #[test]
    fn view_size_like_python() {
        assert_eq!(view_size(&p(), 1280, 800), (1280, 800));
        assert_eq!(view_size(&p(), 5712, 4284), (1920, 1440));
        assert_eq!(view_size(&p(), 4284, 5712), (1440, 1920));
        assert_eq!(view_size(&p(), 3841, 10), (1920, 5), "4.999 → 5");
    }

    fn rec(t: &str) -> Json {
        parse_json(t).unwrap()
    }

    #[test]
    fn marks_from_record_scales_and_labels() {
        let r = rec(r#"{"size": [1280, 800], "screws": [
            {"n": 1, "x": 100, "y": 50, "r": 20, "conf": 0.5, "status": "ok", "deg": -20, "vl": [40.0, null, true]},
            {"n": 2, "x": 300, "y": 60, "r": 20, "status": "missing"},
            {"n": 3, "x": 500, "y": 70, "r": 20, "conf": 0.4, "status": "partial"},
            {"n": 4.0, "x": 600, "y": 70, "r": 20, "status": "ok", "deg": 0}],
            "dets": [[100, 50, 20, 0.5], [500.0, 70, 20, 0.4], [900, 90, 10, 0.3], [600, 70, 20, 0.1], [600, 70, 20, 0.2]]}"#);
        let d = marks_from_record(&r, 640).unwrap();
        assert_eq!(d.labels, vec![Some("1번 -20°".into()), Some("2번 못 찾음".into()), Some("3번 각도 못 읽음".into()), Some("4.0번 0°".into()), None, None]);
        assert_eq!(d.marks[0], mk(MarkKind::Screw, 50.0, 25.0, 10.0));
        assert_eq!(d.marks[1].kind, MarkKind::Absent);
        assert_eq!(d.marks[4], mk(MarkKind::Ignored, 450.0, 45.0, 5.0), "자리 밖 탐지만 회색으로");
        assert_eq!(d.marks[5], mk(MarkKind::Ignored, 300.0, 35.0, 10.0), "같은 탐지가 둘이면 하나만 나사로 친다");
        assert_eq!(d.lines[0], Some(VLine { x: 50.0, y: 25.0, r: 10.0, head: Some(40.0), body: None, weak: true, off: None }));
        assert_eq!(d.lines[1..], [None, None, None]);
    }

    #[test]
    fn marks_from_a_record_made_without_lines() {
        let r = rec(r#"{"size": [1024, 768], "read": null, "screws": [{"n": 1, "x": 100, "y": 50, "r": 20, "conf": 0.5, "status": ""}, {"n": 2, "x": 300, "y": 60, "r": 20, "status": "missing"},
            {"n": 3, "x": 500, "y": 60, "r": 20, "conf": 0.5, "status": "weird"}]}"#);
        let d = marks_from_record(&r, 1024).unwrap();
        assert_eq!(d.labels, vec![Some("1번".into()), Some("2번 못 찾음".into()), Some("3번 ".into())], "모르는 다른 상태는 전처럼");
        assert_eq!(d.lines, vec![None; 3]);
        assert_eq!(d.marks.iter().map(|m| m.kind).collect::<Vec<_>>(), [MarkKind::Screw, MarkKind::Absent, MarkKind::Screw]);
    }

    #[test]
    fn marks_from_record_without_size_or_dets() {
        let d = marks_from_record(&rec(r#"{"screws": [{"n": 1, "x": 1.5, "y": 2, "r": 3, "status": "none", "deg": 5}], "dets": []}"#), 999).unwrap();
        assert_eq!(d.marks, vec![mk(MarkKind::Screw, 1.5, 2.0, 3.0)]);
        assert_eq!(d.labels, vec![Some("1번 선 없음".into())]);
        assert_eq!(marks_from_record(&rec("{}"), 10).unwrap(), RecordDrawing { marks: vec![], labels: vec![], lines: vec![] });
        let d = marks_from_record(&rec(r#"{"screws": [{"n": true, "x": 1, "y": 2, "r": 3, "status": "ok", "deg": true}]}"#), 9).unwrap();
        assert_eq!(d.labels, vec![Some("True번 +1°".into())]);
    }

    #[test]
    fn marks_from_record_fails_where_python_raises() {
        for bad in [
            r#"[]"#,
            r#"{"size": [0, 1]}"#,
            r#"{"size": "ab"}"#,
            r#"{"screws": {"a": 1}}"#,
            r#"{"screws": [{"x": 1, "y": 2, "r": 3, "status": "ok"}]}"#,
            r#"{"screws": [{"n": 1, "x": "1", "y": 2, "r": 3}]}"#,
            r#"{"screws": [{"n": 1, "x": 1, "y": 2, "r": 3, "status": "ok", "deg": 1.5}]}"#,
            r#"{"screws": [{"n": 1, "x": 1, "y": 2, "r": 3, "status": ["ok"]}]}"#,
            r#"{"screws": [{"n": 1, "x": 1, "y": 2, "r": 3, "conf": "abc"}]}"#,
            r#"{"screws": [{"n": 1, "x": 1, "y": 2, "r": 3, "vl": [1, 2]}]}"#,
            r#"{"screws": [{"n": 1, "x": 1, "y": 2, "r": 3, "vl": "abc"}]}"#,
            r#"{"screws": [{"n": 1, "x": 1, "y": 2, "r": 3, "vl": ["a", null, false]}]}"#,
            r#"{"screws": [{"n": 1, "x": 1, "y": 2, "r": NaN, "vl": [1, null, false]}]}"#,
            r#"{"dets": [[1, 2, 3]]}"#,
            r#"{"dets": ["abcd"]}"#,
        ] {
            assert!(marks_from_record(&rec(bad), 100).is_err(), "{bad}");
        }
    }

    #[test]
    fn record_scale_cases() {
        assert_eq!(record_scale(&rec(r#"{"size": [1280, 800]}"#), 640), Ok(0.5));
        assert_eq!(record_scale(&rec(r#"{"size": []}"#), 640), Ok(1.0), "빈 목록은 거짓");
        assert_eq!(record_scale(&rec(r#"{"size": [true]}"#), 640), Ok(640.0));
        assert_eq!(record_scale(&rec(r#"{"size": [1e999]}"#), 640), Ok(0.0));
        assert!(record_scale(&rec(r#"{"size": [false]}"#), 640).is_err());
    }

    #[test]
    fn py_eq_matches_python_numbers() {
        assert!(py_eq(&rec("1"), &rec("1.0")));
        assert!(py_eq(&rec("true"), &rec("1")));
        assert!(!py_eq(&rec("9007199254740993"), &rec("9007199254740992.0")), "파이썬은 정수와 소수를 정확히 비교한다");
        assert!(py_eq(&rec("NaN"), &rec("NaN")), "JSON 의 NaN 은 파이썬에서 한 객체");
        assert!(py_eq(&rec("[1, NaN]"), &rec("[1.0, NaN]")));
        assert!(!py_eq(&rec("\"1\""), &rec("1")));
    }

    #[test]
    fn tile_plan_inside_edge_and_outside() {
        let pp = p();
        assert_eq!(tile_plan(&pp, Some([100.0, 100.0, 10.0]), 1.0, 640, 480), TilePlan::Full { x0: 80, y0: 80, x1: 120, y1: 120, area: false });
        assert!(matches!(tile_plan(&pp, Some([300.0, 300.0, 40.0]), 1.0, 640, 480), TilePlan::Full { area: true, .. }));
        assert_eq!(tile_plan(&pp, Some([5.0, 5.0, 10.0]), 1.0, 640, 480), TilePlan::Part { src: [0, 0, 25, 25], dst: [48, 48, 128, 128], area: false });
        assert_eq!(tile_plan(&pp, Some([-500.0, 5.0, 10.0]), 1.0, 640, 480), TilePlan::Dark);
        assert_eq!(tile_plan(&pp, Some([f64::NAN, 5.0, 10.0]), 1.0, 640, 480), TilePlan::Dark);
        assert_eq!(tile_plan(&pp, None, 1.0, 640, 480), TilePlan::Dark);
        assert_eq!(tile_plan(&pp, Some([10.0, 10.0, f64::NAN]), 1.0, 640, 480), TilePlan::Full { x0: 8, y0: 8, x1: 12, y1: 12, area: false });
        assert!(matches!(tile_plan(&pp, Some([10.0, 10.0, 1e9]), 1.0, 64, 48), TilePlan::Part { src: [0, 0, 64, 48], .. }));
    }

    #[test]
    fn tile_plan_fractional_k_rounds_half_to_even() {
        let pp = p();
        assert_eq!(tile_plan(&pp, Some([41.0, 43.0, 10.0]), 0.5, 640, 480), TilePlan::Full { x0: 10, y0: 12, x1: 30, y1: 32, area: false });
        let k = 1920.0 / 5712.0;
        assert_eq!(tile_plan(&pp, Some([100.0, 200.0, 30.0]), k, 640, 480), TilePlan::Full { x0: 13, y0: 47, x1: 54, y1: 87, area: false });
        assert_eq!(tile_plan(&pp, Some([1.0, 3.0, 5.0]), 0.5, 640, 480), TilePlan::Part { src: [0, 0, 6, 6], dst: [51, 51, 128, 128], area: false });
    }

    #[test]
    fn tile_spot_like_python_float() {
        assert_eq!(tile_spot(&rec(r#"{"x": "12", "y": 3, "r": true}"#)), Some([12.0, 3.0, 1.0]));
        assert_eq!(tile_spot(&rec(r#"{"x": null, "y": 3, "r": 1}"#)), None);
        assert_eq!(tile_spot(&rec(r#"[1, 2, 3]"#)), None);
    }

    fn gradient(w: usize, h: usize) -> Image {
        let bgr = (0..h).flat_map(|y| (0..w).flat_map(move |x| [(x * 7 % 256) as u8, (y * 5 % 256) as u8, ((x + y) % 256) as u8])).collect();
        Image { w, h, bgr }
    }

    #[test]
    fn tile_strip_layout_and_dark_fill() {
        let img = gradient(64, 48);
        let s = tile_strip(&p(), &img, &[Some([32.0, 24.0, 4.0]), None, Some([1.0, 1.0, 4.0])], 1.0).unwrap();
        assert_eq!((s.w, s.h, s.bgr.len()), (384, 128, 384 * 128 * 3));
        let px = |x: usize, y: usize| &s.bgr[(y * s.w + x) * 3..(y * s.w + x) * 3 + 3];
        assert_eq!(px(128 + 5, 5), &[17, 17, 17], "둘째 타일은 어둡다");
        assert_eq!(px(256, 0), &[17, 17, 17], "셋째 타일의 사진 밖 부분");
        assert_ne!(px(256 + 127, 127), &[17, 17, 17]);
        assert!(tile_strip(&p(), &img, &[], 1.0).is_none());
        let many = vec![None; 130];
        assert_eq!(tile_strip(&p(), &img, &many, 1.0).unwrap().w, 120 * 128, "120개까지만");
    }

    #[test]
    fn resize_roi_rejects_outside_and_matches_identity() {
        let img = gradient(8, 6);
        assert!(resize_roi(&img, [0, 0, 9, 6], 4, 4, false).is_none());
        assert!(resize_roi(&img, [3, 3, 3, 5], 4, 4, false).is_none());
        let same = resize_roi(&img, [2, 1, 6, 5], 4, 4, false).unwrap();
        let want: Vec<u8> = (1..5).flat_map(|y| img.bgr[(y * 8 + 2) * 3..(y * 8 + 6) * 3].to_vec()).collect();
        assert_eq!(same, want, "같은 크기는 그대로 베낀다");
    }

    #[test]
    fn record_crops_follows_python_shapes() {
        let img = gradient(64, 48);
        assert!(record_crops(&p(), &img, &rec(r#"{"screws": []}"#)).is_none());
        assert!(record_crops(&p(), &img, &rec(r#"{"screws": {"a": 1}}"#)).is_none());
        assert!(record_crops(&p(), &img, &rec(r#"{"screws": [{"x": 1, "y": 1, "r": 1}], "size": [0]}"#)).is_none(), "0 으로 나누기");
        let three = record_crops(&p(), &img, &rec(r#"{"screws": "abc"}"#)).unwrap();
        let back = image::load_from_memory(&three).unwrap();
        assert_eq!(back.width(), 3 * 128, "글은 글자마다 어두운 타일");
        let half = record_crops(&p(), &img, &rec(r#"{"screws": [{"x": 64, "y": 48, "r": 8}], "size": [128, 96]}"#)).unwrap();
        assert_eq!(image::load_from_memory(&half).unwrap().width(), 128);
    }

    #[test]
    fn crop_tiles_gives_jpeg() {
        let img = gradient(64, 48);
        let (j, n) = crop_tiles(&p(), &img, &[Some([32.0, 24.0, 4.0])], 1.0).unwrap();
        assert_eq!(n, 1);
        assert_eq!(&j[..2], &[0xff, 0xd8]);
        let back = image::load_from_memory(&j).unwrap();
        assert_eq!((back.width(), back.height()), (128, 128));
    }

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 33
    }

    fn random_json(seed: &mut u64, depth: u32) -> Json {
        let pick = lcg(seed) % if depth > 2 { 7 } else { 10 };
        let nums = [0.0, -0.0, 1.0, 3.5, -7.25, 1e9, -1e300, f64::NAN, f64::INFINITY, 640.0, 2147483647.0, 0.4999];
        match pick {
            0 => Json::Null,
            1 => Json::Bool(lcg(seed) % 2 == 0),
            2 => Json::Int(["0", "1", "-3", "800", "12345678901234567890123", "-1"][(lcg(seed) % 6) as usize].into()),
            3 | 4 => Json::Float(nums[(lcg(seed) % nums.len() as u64) as usize]),
            5 => Json::Str(["ok", "missing", "none", "partial", "", "12", "x"][(lcg(seed) % 7) as usize].into()),
            6 => Json::Str("unclear".into()),
            7 => Json::List((0..lcg(seed) % 5).map(|_| random_json(seed, depth + 1)).collect()),
            _ => {
                let keys = ["n", "x", "y", "r", "conf", "status", "deg", "vl", "ax", "ay", "size", "screws", "dets"];
                Json::Dict((0..lcg(seed) % 8).map(|_| (keys[(lcg(seed) % keys.len() as u64) as usize].to_string(), random_json(seed, depth + 1))).collect())
            }
        }
    }

    #[test]
    fn random_records_never_panic() {
        let img = gradient(40, 30);
        let mut seed = 3u64;
        let mut drawn = 0;
        for _ in 0..3000 {
            let screw = |seed: &mut u64| {
                let mut kv = vec![("n".to_string(), Json::int(1))];
                if let Json::Dict(more) = random_json(seed, 3) {
                    kv.extend(more);
                }
                for k in ["x", "y", "r"] {
                    if lcg(seed) % 4 != 0 {
                        kv.push((k.into(), random_json(seed, 3)));
                    }
                }
                Json::Dict(kv)
            };
            let screws: Vec<Json> = (0..lcg(&mut seed) % 4).map(|_| screw(&mut seed)).collect();
            let dets: Vec<Json> = (0..lcg(&mut seed) % 4).map(|_| Json::List((0..lcg(&mut seed) % 6).map(|_| random_json(&mut seed, 3)).collect())).collect();
            let mut kv = vec![("screws".to_string(), Json::List(screws)), ("dets".to_string(), Json::List(dets))];
            if lcg(&mut seed) % 2 == 0 {
                kv.push(("size".into(), random_json(&mut seed, 2)));
            }
            let rec = Json::Dict(kv);
            if let Ok(d) = marks_from_record(&rec, 40) {
                drawn += scene(&p(), &d.marks, &d.labels, &d.lines, 40, 30, Some(&fake_font)).is_ok() as usize;
                let _ = scene(&p(), &d.marks, &d.labels, &d.lines, 40, 30, None);
            }
            let _ = record_crops(&p(), &img, &rec);
        }
        assert!(drawn > 50, "그려진 것도 꽤 있어야 시험이 된다: {drawn}");
    }

    #[test]
    fn result_hint_cases() {
        let base = HintIn { faces: Some(6), found: Some(0), expected: Some(6), ignored: Some(2), face: Some(3), ..Default::default() };
        assert_eq!(result_hint(&base, false, false, None), "나사 자리에서 나사를 찾지 못했습니다. 면 번호(지금 3면)와 부품을 놓은 자리를 확인하세요");
        let one = HintIn { faces: Some(1), ..base.clone() };
        assert_eq!(result_hint(&one, false, false, None), "나사 자리에서 나사를 찾지 못했습니다. 부품을 놓은 자리를 확인하세요");
        let order = HintIn { face_by: Some("order".into()), ignored: None, ..base.clone() };
        assert_eq!(result_hint(&order, false, true, Some("unsure")), "면을 알아보지 못해 순서대로 3면으로 기록했습니다 · 나사 자리는 비교하지 않았습니다");
        assert_eq!(result_hint(&HintIn { faces: Some(1), ..order.clone() }, false, true, Some("unsure")), "사진을 면 사진과 맞추지 못해 나사 자리는 비교하지 않았습니다");
        assert_eq!(result_hint(&HintIn::default(), false, true, Some("zzz")), "사진 크기가 정의를 등록한 사진과 달라 나사 자리는 비교하지 않았습니다");
        let chosen = HintIn { face_by: Some("chosen".into()), face_sure: true, face_best: Some(6), ignored: None, ..base.clone() };
        assert_eq!(result_hint(&chosen, false, false, None), "사진은 6면과 닮았습니다. 고른 3면으로 기록했습니다");
        assert_eq!(result_hint(&HintIn { face_best: Some(3), ..chosen }, false, false, None), "");
        let many = HintIn { found: Some(9), ..base };
        assert_eq!(result_hint(&many, true, false, None), "찾은 나사가 나사 수보다 3개 많습니다. 면 번호(지금 3면)와 정의의 나사 수를 확인하세요");
        assert_eq!(result_hint(&HintIn { face: None, faces: Some(2), face_by: Some("order".into()), ..Default::default() }, false, false, None), "면을 알아보지 못해 순서대로 None면으로 기록했습니다");
    }
}
