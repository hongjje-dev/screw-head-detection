//! 모델 비교의 셈.
//! 시간의 중앙값, 정답 상자와 찾은 나사의 짝, 점수 읽기, 그릴 모양을 구한다.
//! 모델 정보 파일과 정답 파일(labels.json)을 풀고 결과 표의 JSON 줄을 만든다.

use crate::inspect::{match_reference, median, py_round, py_round_to};
use crate::model::Det;
use crate::store::pyjson::py_int;
use crate::store::{Dict, Py, loads, py_str};

pub const IDLE_RELEASE: i64 = 600;
pub const VIEW_W: usize = 960;
pub const BENCH_W: usize = 720;
pub const MAX_REPEAT: i128 = 20;
pub const MAX_PIXELS: u64 = 50_000_000;
pub const YELLOW: [u8; 3] = [0, 200, 255];
pub const GREEN: [u8; 3] = [60, 200, 60];
pub const RED: [u8; 3] = [50, 50, 230];

pub const NO_CAMERA_TEXT: &str = "카메라 화면이 없습니다. 카메라 연결을 확인하세요";
pub const NO_LAST_TEXT: &str = "아직 검사한 사진이 없습니다. 검사 화면에서 먼저 검사(스페이스)하세요";
pub const NO_UPLOAD_TEXT: &str = "사진을 읽을 수 없습니다";
pub const NO_CHECK_TEXT: &str = "정답 사진 폴더(check/와 labels.json)가 없습니다. 폴더를 만든 뒤 다시 시도하세요";
pub const BUSY_TEXT: &str = "비교 중입니다. 끝난 뒤 다시 눌러 주세요";
pub const BAD_REPEAT_TEXT: &str = "반복 횟수가 잘못됐습니다";
pub const BAD_MODELS_TEXT: &str = "모델 목록이 잘못됐습니다";
pub const BENCH_LABEL: &str = "정답 사진 채점 (기준 사진과 labels.json)";
pub const JPEG_FAIL_TEXT: &str = "사진을 JPEG 으로 만들지 못했습니다";

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Run {
    pub total: f64,
    pub pre: Option<f64>,
    pub infer: Option<f64>,
    pub post: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub total: f64,
    pub min: f64,
    pub max: f64,
    pub runs: usize,
    pub pre: Option<f64>,
    pub infer: Option<f64>,
    pub post: Option<f64>,
}

pub fn median_timing(runs: &[Run]) -> Option<Timing> {
    if runs.is_empty() {
        return None;
    }
    let r1 = |v: f64| py_round_to(v, 1);
    let tot: Vec<f64> = runs.iter().map(|r| r.total).collect();
    let part = |f: fn(&Run) -> Option<f64>| {
        let vals: Vec<f64> = runs.iter().filter_map(f).collect();
        (!vals.is_empty()).then(|| r1(median(&vals)))
    };
    Some(Timing {
        total: r1(median(&tot)),
        min: r1(tot.iter().copied().fold(f64::INFINITY, f64::min)),
        max: r1(tot.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        runs: runs.len(),
        pre: part(|r| r.pre),
        infer: part(|r| r.infer),
        post: part(|r| r.post),
    })
}

impl Timing {
    pub fn to_py(&self) -> Py {
        Py::Dict(Dict(vec![
            ("total".into(), self.total.into()),
            ("min".into(), self.min.into()),
            ("max".into(), self.max.into()),
            ("runs".into(), self.runs.into()),
            ("pre".into(), self.pre.into()),
            ("infer".into(), self.infer.into()),
            ("post".into(), self.post.into()),
        ]))
    }
}

pub fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

pub fn match_truth(dets: &[Det], boxes: &[[f64; 4]]) -> Vec<bool> {
    let mut left: Vec<[f64; 4]> = boxes.to_vec();
    let mut order: Vec<usize> = (0..dets.len()).collect();
    order.sort_by(|&a, &b| (-dets[a].conf).total_cmp(&(-dets[b].conf)));
    let mut hit = vec![false; dets.len()];
    for i in order {
        let d = dets[i];
        if let Some(k) = left.iter().position(|b| b[0] <= d.x && d.x <= b[2] && b[1] <= d.y && d.y <= b[3]) {
            left.remove(k);
            hit[i] = true;
        }
    }
    hit
}

pub fn parse_score(text: &Py) -> Option<(u128, u128, u128)> {
    let s = if text.truthy() { py_str(text) } else { String::new() };
    let mut rest = s.as_str();
    let space = |t: &str| -> usize { t.chars().take_while(|c| crate::store::pyjson::py_space(*c)).map(char::len_utf8).sum() };
    let number = |rest: &mut &str| -> Option<u128> {
        *rest = &rest[space(rest)..];
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return None;
        }
        let v = rest[..n].parse::<u128>().unwrap_or(u128::MAX);
        *rest = &rest[n..];
        Some(v)
    };
    let a = number(&mut rest)?;
    rest = rest[space(rest)..].strip_prefix('/')?;
    let b = number(&mut rest)?;
    rest = rest[space(rest)..].strip_prefix("잘못")?;
    let c = number(&mut rest)?;
    Some((a, b, c))
}

pub fn same_as_noted(noted: Option<(u128, u128, u128)>, counted: [usize; 3]) -> Option<bool> {
    let [h, n, e] = counted.map(|v| v as u128);
    noted.filter(|m| m.1 == n).map(|m| (h, e) == (m.0, m.2))
}

pub fn noted_set(counted: [usize; 3]) -> String {
    let [h, n, e] = counted;
    if n == 0 { String::new() } else { format!("{h}/{n} 잘못 {e}") }
}

pub fn shrink_size(w: usize, h: usize, to: usize) -> (usize, usize, f64) {
    if w == 0 {
        return (w, h, 1.0);
    }
    let s = (to as f64 / w as f64).min(1.0);
    if s >= 1.0 {
        return (w, h, 1.0);
    }
    (py_round(w as f64 * s).max(0) as usize, py_round(h as f64 * s).max(0) as usize, s)
}

pub fn thickness(w: usize) -> i32 {
    i32::try_from(w / 300).unwrap_or(i32::MAX).max(2)
}

fn cv_int(v: f64) -> Option<i32> {
    (v.is_finite() && v.abs() < i32::MAX as f64).then(|| v.trunc() as i32)
}

pub fn bench_shapes(boxes: &[[f64; 4]], dets: &[Det], hit: &[bool], s: f64, w: usize) -> Vec<crate::draw::Shape> {
    use crate::draw::Shape;
    let t = thickness(w);
    let mut out = vec![];
    for b in boxes {
        let (Some(x0), Some(y0), Some(x1), Some(y1)) = (cv_int(b[0] * s), cv_int(b[1] * s), cv_int(b[2] * s), cv_int(b[3] * s)) else { continue };
        for (a, b) in [([x0, y0], [x1, y0]), ([x1, y0], [x1, y1]), ([x1, y1], [x0, y1]), ([x0, y1], [x0, y0])] {
            out.push(Shape::Line { a, b, color: YELLOW, thickness: t, aa: false });
        }
    }
    for (i, d) in dets.iter().enumerate() {
        let (Some(x), Some(y), Some(r)) = (cv_int(d.x * s), cv_int(d.y * s), cv_int((d.r * s * 1.2).max(6.0))) else { continue };
        let color = if hit.get(i).copied().unwrap_or(false) { GREEN } else { RED };
        out.push(Shape::Circle { center: [x, y], radius: r, color, thickness: t });
    }
    out
}

const INFO_KEYS: [&str; 5] = ["tier", "baseline_800x608", "note", "source", "converted"];

pub fn info_files(name: &str) -> Vec<String> {
    let Some(first) = crate::settings::json_name(name) else { return vec![] };
    let mut out = vec![first.clone()];
    if name.ends_with(".onnx") {
        out.push(format!("{}-fp16.json", first.trim_end_matches(".json")));
    }
    out
}

pub fn info_of(name: &str, texts: &[Option<String>]) -> Dict {
    let onnx = name.ends_with(".onnx");
    for t in texts {
        let Some(Ok(doc)) = t.as_deref().map(loads) else { continue };
        let picked = match &doc {
            Py::Dict(d) => Dict(INFO_KEYS.iter().filter_map(|k| d.get(k).map(|v| (k.to_string(), v.clone()))).collect()),
            Py::List(v) if !INFO_KEYS.iter().any(|k| v.iter().any(|x| x.as_str() == Some(k))) => Dict::default(),
            Py::Str(s) if !INFO_KEYS.iter().any(|k| s.contains(k)) => Dict::default(),
            _ => continue,
        };
        if onnx {
            let get = |k: &str| picked.get(k).cloned().unwrap_or_else(|| "".into());
            return Dict(vec![("tier".into(), "CPU".into()), ("baseline_800x608".into(), get("baseline_800x608")), ("source".into(), get("source"))]);
        }
        return picked;
    }
    if onnx { Dict(vec![("tier".into(), "CPU".into())]) } else { Dict::default() }
}

pub fn tier_of(info: &Dict) -> Py {
    info.get("tier").cloned().unwrap_or_else(|| "".into())
}

pub fn pick_models(given: &[String], all: &[String]) -> Result<Vec<String>, String> {
    let mut models: Vec<String> = given.iter().filter(|m| !m.is_empty()).cloned().collect();
    if models.is_empty() {
        models = all.iter().filter(|m| m.ends_with(".rknn")).cloned().collect();
    }
    let bad: Vec<&str> = models.iter().filter(|m| !all.contains(m)).map(String::as_str).collect();
    if bad.is_empty() { Ok(models) } else { Err(format!("모델이 없습니다: {}", bad.join(", "))) }
}

pub fn repeat_of(v: &Py) -> Option<i64> {
    py_int(v).ok().map(|n| n.clamp(1, MAX_REPEAT) as i64)
}

pub fn label_current(status: &str) -> String {
    format!("지금 화면 · {status}")
}

pub fn label_upload(name: &str) -> String {
    format!("사진 파일 · {name}")
}

fn get_str(d: &Dict, k: &str) -> String {
    d.get(k).map(py_str).unwrap_or_default()
}

pub fn last_source(res: &Dict) -> (String, Option<[Py; 2]>, String) {
    let label = format!("마지막 검사 사진 · {} · {}", get_str(res, "time"), get_str(res, "model"));
    let ref_of = (res.at("product").truthy() && res.at("face").truthy()).then(|| [res.at("product").clone(), res.at("face").clone()]);
    let id = res.at("id");
    let rid: Vec<char> = if id.truthy() { py_str(id).chars().collect() } else { vec![] };
    let cut = |a: usize, b: usize| rid.iter().skip(a).take(b - a).collect::<String>();
    let image = if !rid.is_empty() && res.at("photo_saved").truthy() { format!("/records/{}-{}-{}/{}.jpg", cut(0, 4), cut(4, 6), cut(6, 8), rid.iter().collect::<String>()) } else { String::new() };
    (label, ref_of, image)
}

pub fn reference_text(code: &str, face: &str, use_reference: bool, has_ref: bool, points: Option<i64>) -> String {
    if !use_reference {
        return format!("나사 자리: {code} {face}면 (설정에서 나사 자리 비교를 쓰지 않음)");
    }
    let why = if has_ref {
        ""
    } else if points.is_some_and(|p| p != 0) {
        " (나사 수가 나사 자리 수와 달라 쓰지 않음)"
    } else {
        " (등록된 나사 자리 없음)"
    };
    format!("나사 자리: {code} {face}면{why}")
}

pub fn photo_name(hour: u32, minute: u32, second: u32, micro: u32) -> String {
    format!("compare_{hour:02}{minute:02}{second:02}_{:03}.jpg", (micro / 1000).min(999))
}

pub fn idle_due(loaded: usize, now: f64, used: f64, limit: f64) -> bool {
    loaded > 0 && now - used > limit
}

pub fn round_dets(dets: &[Det]) -> Vec<[f64; 4]> {
    dets.iter().map(|d| [py_round(d.x) as f64, py_round(d.y) as f64, py_round(d.r) as f64, py_round_to(d.conf, 3)]).collect()
}

pub fn dets_py(rows: &[[f64; 4]]) -> Py {
    Py::List(rows.iter().map(|r| Py::List(vec![Py::Int(r[0] as i128), Py::Int(r[1] as i128), Py::Int(r[2] as i128), Py::Float(r[3])])).collect())
}

pub fn base_name(ok: &[String], active: &str, is_prod: impl Fn(&str) -> bool) -> String {
    if ok.iter().any(|m| m == active) {
        return active.to_string();
    }
    ok.iter().find(|m| is_prod(m)).or(ok.first()).cloned().unwrap_or_default()
}

pub fn vs_base(base: &[[f64; 4]], dets: &[[f64; 4]], tol: f64, w: usize) -> Py {
    let pts: Vec<[f64; 3]> = base.iter().map(|d| [d[0], d[1], d[2]]).collect();
    let ds: Vec<Det> = dets.iter().map(|d| Det { x: d[0], y: d[1], r: d[2], conf: d[3] }).collect();
    let same = match_reference(&pts, &ds, |rr| tol * rr + 0.01 * w as f64).iter().flatten().count();
    Py::Dict(Dict(vec![("same".into(), same.into()), ("extra".into(), (ds.len() - same.min(ds.len())).into()), ("missing".into(), (pts.len() - same.min(pts.len())).into())]))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    pub backend: String,
    pub found: usize,
    pub basis: String,
    pub expected: usize,
    pub no_lines: bool,
    pub read: usize,
    pub unread: usize,
    pub max_angle: Option<i64>,
    pub matched: usize,
    pub ignored: usize,
    pub ms: Timing,
    pub load_ms: Option<f64>,
    pub img: String,
    pub dets: Vec<[f64; 4]>,
}

pub fn frame_result(model: &str, info: &Dict, out: Result<&Measured, &str>) -> Py {
    let mut d = Dict(vec![("model".into(), model.into()), ("info".into(), Py::Dict(info.clone())), ("tier".into(), tier_of(info))]);
    match out {
        Ok(m) => {
            let more: Vec<(&str, Py)> = vec![
                ("backend", m.backend.as_str().into()),
                ("found", m.found.into()),
                ("basis", m.basis.as_str().into()),
                ("expected", m.expected.into()),
                ("read", if m.no_lines { Py::Null } else { m.read.into() }),
                ("unread", if m.no_lines { Py::Null } else { m.unread.into() }),
                ("max_angle", m.max_angle.into()),
                ("matched", m.matched.into()),
                ("ignored", m.ignored.into()),
                ("ms", m.ms.to_py()),
                ("load_ms", m.load_ms.map(|v| py_round(v)).into()),
                ("img", m.img.as_str().into()),
                ("dets", dets_py(&m.dets)),
            ];
            more.into_iter().for_each(|(k, v)| d.set(k, v));
        }
        Err(e) => d.set("error", e.into()),
    }
    Py::Dict(d)
}

pub fn error_text(e: &str) -> String {
    let t = e.replace("ERROR ", "");
    if t.is_empty() { "RuntimeError".into() } else { t }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub code: String,
    pub boxes: Vec<[f64; 4]>,
    pub in_noted_score: bool,
}

pub fn parse_labels(text: &str) -> Result<Vec<(String, Py)>, String> {
    let doc = loads(text).map_err(|e| format!("labels.json 을 읽을 수 없습니다: {e}"))?;
    let d = doc.as_dict().ok_or("labels.json 이 {사진 번호: 정답} 꼴이 아닙니다")?;
    Ok(d.iter().map(|(code, lab)| (code.to_string(), lab.clone())).collect())
}

pub fn parse_label(code: &str, lab: &Py) -> Result<Label, String> {
    let bad = || format!("labels.json 의 {code} 정답 상자가 잘못됐습니다");
    let boxes = lab
        .at("boxes")
        .as_list()
        .ok_or_else(bad)?
        .iter()
        .map(|b| {
            let v = b.at("box").as_list().filter(|v| v.len() == 4).ok_or_else(bad)?;
            let f = |i: usize| v[i].finite_num().ok_or_else(bad);
            Ok([f(0)?, f(1)?, f(2)?, f(3)?])
        })
        .collect::<Result<Vec<_>, String>>()?;
    let in_noted_score = lab.as_dict().and_then(|l| l.get("in_noted_score")).is_none_or(Py::truthy);
    Ok(Label { code: code.to_string(), boxes, in_noted_score })
}

pub fn photo_file<'a>(names: &'a [String], code: &str) -> Option<&'a str> {
    let mut sorted: Vec<&str> = names.iter().map(String::as_str).collect();
    sorted.sort();
    sorted.into_iter().find(|n| {
        let Some(p) = n.rfind('.').filter(|p| *p > 0) else { return false };
        let (stem, ext) = (&n[..p], n[p..].to_lowercase());
        stem.ends_with(code) && (ext == ".jpeg" || ext == ".jpg") && !n.starts_with('.')
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub photo: String,
    pub hits: usize,
    pub n: usize,
    pub extra: usize,
    pub ms: f64,
    pub img: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct BenchRow {
    pub model: String,
    pub info: Dict,
    pub hits: usize,
    pub n: usize,
    pub extra: usize,
    pub cells: Vec<Cell>,
    pub error: Option<String>,
    pub ms: Vec<f64>,
    pub infer: Vec<Option<f64>>,
    pub load: Option<f64>,
    pub noted: [usize; 3],
}

pub fn add_cell(mut r: BenchRow, cell: Cell, in_noted_score: bool, total_ms: f64, infer_ms: Option<f64>) -> BenchRow {
    (r.hits, r.n, r.extra) = (r.hits + cell.hits, r.n + cell.n, r.extra + cell.extra);
    if in_noted_score {
        r.noted = [r.noted[0] + cell.hits, r.noted[1] + cell.n, r.noted[2] + cell.extra];
    }
    r.ms.push(total_ms);
    r.infer.push(infer_ms);
    r.cells.push(cell);
    r
}

pub fn bench_row(r: &BenchRow) -> Py {
    let cells = r.cells.iter().map(|c| {
        Py::Dict(Dict(vec![
            ("photo".into(), c.photo.as_str().into()),
            ("hits".into(), c.hits.into()),
            ("n".into(), c.n.into()),
            ("extra".into(), c.extra.into()),
            ("ms".into(), Py::Int(py_round(c.ms) as i128)),
            ("img".into(), c.img.as_str().into()),
        ]))
    });
    let mut d = Dict(vec![
        ("model".into(), r.model.as_str().into()),
        ("info".into(), Py::Dict(r.info.clone())),
        ("hits".into(), r.hits.into()),
        ("n".into(), r.n.into()),
        ("extra".into(), r.extra.into()),
        ("cells".into(), Py::List(cells.collect())),
        ("tier".into(), tier_of(&r.info)),
    ]);
    if let Some(e) = &r.error {
        d.set("error", e.as_str().into());
    }
    let infer: Vec<f64> = r.infer.iter().flatten().copied().collect();
    let score = r.info.get("baseline_800x608").cloned();
    d.set("ms", mean(&r.ms).map(|v| py_round_to(v, 1)).into());
    d.set("infer", mean(&infer).map(|v| py_round_to(v, 1)).into());
    d.set("load_ms", r.load.map(py_round).into());
    d.set("noted", score.clone().unwrap_or_else(|| "".into()));
    d.set("noted_set", noted_set(r.noted).into());
    d.set("same_as_noted", same_as_noted(parse_score(&score.unwrap_or(Py::Null)), r.noted).into());
    Py::Dict(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::dumps;

    fn det(x: f64, y: f64, r: f64, conf: f64) -> Det {
        Det { x, y, r, conf }
    }

    #[test]
    fn median_timing_rounds_and_takes_middle() {
        let run = |t: f64, p: f64| Run { total: t, pre: Some(p), infer: Some(t - p), post: None };
        let t = median_timing(&[run(300.04, 20.26), run(350.0, 10.0), run(304.57, 30.0)]).unwrap();
        assert_eq!((t.total, t.min, t.max, t.runs), (304.6, 300.0, 350.0, 3), "가운데 값, 소수 한 자리");
        assert_eq!((t.pre, t.post), (Some(20.3), None), "값이 하나도 없는 칸은 None");
        let even = median_timing(&[run(10.0, 1.0), run(20.0, 2.0)]).unwrap();
        assert_eq!((even.total, even.pre), (15.0, Some(1.5)), "짝수 개면 가운데 둘의 평균");
        assert_eq!(median_timing(&[]), None);
        assert_eq!(dumps(&even.to_py()), r#"{"total": 15.0, "min": 10.0, "max": 20.0, "runs": 2, "pre": 1.5, "infer": 13.5, "post": null}"#);
    }

    #[test]
    fn median_timing_skips_missing_parts() {
        let t = median_timing(&[Run { total: 5.0, pre: None, infer: Some(4.0), post: None }, Run { total: 7.0, pre: Some(1.0), infer: None, post: None }]).unwrap();
        assert_eq!((t.pre, t.infer, t.post), (Some(1.0), Some(4.0), None));
    }

    #[test]
    fn match_truth_takes_high_conf_first() {
        let boxes = [[0.0, 0.0, 10.0, 10.0], [20.0, 0.0, 30.0, 10.0]];
        let dets = [det(5.0, 5.0, 3.0, 0.3), det(6.0, 5.0, 3.0, 0.9), det(25.0, 5.0, 3.0, 0.5), det(50.0, 5.0, 3.0, 0.99)];
        assert_eq!(match_truth(&dets, &boxes), vec![false, true, true, false]);
        assert_eq!(match_truth(&dets, &[]), vec![false; 4]);
        assert_eq!(match_truth(&[], &boxes), Vec::<bool>::new());
        assert_eq!(match_truth(&[det(10.0, 0.0, 1.0, 0.5)], &boxes), vec![true]);
        let over = [[0.0, 0.0, 10.0, 10.0], [0.0, 0.0, 10.0, 10.0]];
        assert_eq!(match_truth(&[det(5.0, 5.0, 1.0, 0.5), det(5.0, 5.0, 1.0, 0.5), det(5.0, 5.0, 1.0, 0.5)], &over), vec![true, true, false], "같은 신뢰도는 앞 차례부터");
        assert_eq!(match_truth(&[det(f64::NAN, 5.0, 1.0, f64::NAN)], &boxes), vec![false]);
    }

    #[test]
    fn parse_score_reads_three_numbers() {
        let p = |s: &str| parse_score(&Py::from(s));
        assert_eq!(p("17/17 잘못 4"), Some((17, 17, 4)));
        assert_eq!(p("  15 / 17  잘못12 (참고만)"), Some((15, 17, 12)));
        assert_eq!(p("17/17"), None);
        assert_eq!(p("잘못 4"), None);
        assert_eq!(p("x 17/17 잘못 4"), None, "처음부터 맞아야 한다");
        assert_eq!(p(""), None);
        assert_eq!(parse_score(&Py::Null), None);
        assert_eq!(parse_score(&Py::Int(20)), None);
        assert_eq!(p("99999999999999999999999999999999999999999999/1 잘못 0").map(|v| v.1), Some(1), "긴 숫자에도 죽지 않는다");
    }

    #[test]
    fn same_as_noted_rules() {
        assert_eq!(same_as_noted(Some((17, 17, 4)), [17, 17, 4]), Some(true));
        assert_eq!(same_as_noted(Some((17, 17, 4)), [17, 17, 5]), Some(false));
        assert_eq!(same_as_noted(Some((17, 17, 4)), [16, 17, 4]), Some(false));
        assert_eq!(same_as_noted(Some((17, 17, 4)), [5, 5, 0]), None, "센 정답 수가 다르면 비교하지 않는다");
        assert_eq!(same_as_noted(None, [17, 17, 4]), None);
        assert_eq!(noted_set([17, 17, 4]), "17/17 잘못 4");
        assert_eq!(noted_set([0, 0, 2]), "");
    }

    #[test]
    fn shrink_size_like_python() {
        assert_eq!(shrink_size(1280, 800, 960), (960, 600, 0.75));
        assert_eq!(shrink_size(960, 600, 960), (960, 600, 1.0));
        assert_eq!(shrink_size(640, 480, 960), (640, 480, 1.0), "작은 사진은 키우지 않는다");
        let (w, h, s) = shrink_size(5712, 4284, 720);
        assert_eq!((w, h), (720, 540));
        assert!((s - 720.0 / 5712.0).abs() < 1e-15);
        assert_eq!(shrink_size(0, 0, 960), (0, 0, 1.0), "0 으로 나누지 않는다");
        assert_eq!(shrink_size(1001, 3, 500).1, 1, "round(1.4985) = 1");
        assert_eq!((thickness(720), thickness(960), thickness(100)), (2, 3, 2));
    }

    #[test]
    fn bench_shapes_boxes_then_circles() {
        use crate::draw::Shape;
        let s = bench_shapes(&[[100.0, 200.0, 300.0, 400.0]], &[det(210.0, 310.0, 40.0, 0.9), det(900.0, 900.0, 2.0, 0.2)], &[true, false], 0.5, 720);
        assert_eq!(s.len(), 6);
        assert_eq!(s[0], Shape::Line { a: [50, 100], b: [150, 100], color: YELLOW, thickness: 2, aa: false });
        assert_eq!(s[4], Shape::Circle { center: [105, 155], radius: 24, color: GREEN, thickness: 2 });
        assert_eq!(s[5], Shape::Circle { center: [450, 450], radius: 6, color: RED, thickness: 2 }, "작은 원은 반지름 6");
        assert!(bench_shapes(&[[f64::NAN, 0.0, 1.0, 1.0]], &[det(f64::INFINITY, 0.0, 1.0, 0.5)], &[], 1.0, 720).is_empty(), "그릴 수 없는 값은 건너뛴다");
    }

    #[test]
    fn info_of_picks_keys_in_order() {
        let t = Some(r#"{"imgsz": [800, 608], "source": "runs/a/best.pt", "converted": "2026-01-01", "tier": "비교", "baseline_800x608": "17/17 잘못 7", "note": "메모"}"#.to_string());
        assert_eq!(dumps(&Py::Dict(info_of("a-800x608-fp16.rknn", &[t.clone()]))), r#"{"tier": "비교", "baseline_800x608": "17/17 잘못 7", "note": "메모", "source": "runs/a/best.pt", "converted": "2026-01-01"}"#);
        assert_eq!(dumps(&Py::Dict(info_of("a-800x608.onnx", &[None, t]))), r#"{"tier": "CPU", "baseline_800x608": "17/17 잘못 7", "source": "runs/a/best.pt"}"#, ".onnx 는 NPU 용 .json 에서");
        assert_eq!(dumps(&Py::Dict(info_of("a.onnx", &[None, None]))), r#"{"tier": "CPU"}"#);
        assert_eq!(dumps(&Py::Dict(info_of("a.rknn", &[Some("{깨진".into())]))), "{}");
        assert_eq!(dumps(&Py::Dict(info_of("a.rknn", &[Some("[1, 2]".into())]))), "{}");
        assert_eq!(dumps(&Py::Dict(info_of("a.onnx", &[Some("3".into()), Some(r#"{"source": "s"}"#.into())]))), r#"{"tier": "CPU", "baseline_800x608": "", "source": "s"}"#, "dict 가 아닌 파일은 건너뛴다");
        assert_eq!(info_files("a-800x608.onnx"), vec!["a-800x608.json", "a-800x608-fp16.json"]);
        assert_eq!(info_files("a-fp16.rknn"), vec!["a-fp16.json"]);
        assert!(info_files("").is_empty());
    }

    #[test]
    fn pick_models_and_repeat() {
        let all: Vec<String> = ["a.rknn", "b.rknn", "c.onnx"].map(String::from).to_vec();
        assert_eq!(pick_models(&[], &all).unwrap(), vec!["a.rknn", "b.rknn"], "고르지 않으면 NPU 모델 전부");
        assert_eq!(pick_models(&["".into(), "c.onnx".into()], &all).unwrap(), vec!["c.onnx"]);
        assert_eq!(pick_models(&["x.rknn".into(), "a.rknn".into(), "y".into()], &all).unwrap_err(), "모델이 없습니다: x.rknn, y");
        assert_eq!(pick_models(&[], &[]).unwrap(), Vec::<String>::new());
        assert_eq!(repeat_of(&Py::Int(3)), Some(3));
        assert_eq!(repeat_of(&Py::Int(0)), Some(1));
        assert_eq!(repeat_of(&Py::Int(-5)), Some(1));
        assert_eq!(repeat_of(&Py::Int(1000)), Some(20));
        assert_eq!(repeat_of(&Py::Float(3.9)), Some(3));
        assert_eq!(repeat_of(&Py::from(" 5 ")), Some(5), "주소로 온 글도 읽는다");
        assert_eq!(repeat_of(&Py::from("3.5")), None);
        assert_eq!(repeat_of(&Py::Null), None);
        assert_eq!(repeat_of(&Py::Float(f64::NAN)), None);
        assert_eq!(repeat_of(&Py::Float(f64::INFINITY)), None);
        assert_eq!(repeat_of(&Py::List(vec![])), None);
    }

    #[test]
    fn last_source_texts() {
        let res = loads(r#"{"time": "10:11:12", "model": "a.rknn", "product": "PART-01", "face": 3, "id": "20241003_101112_123_PART-01", "photo_saved": true}"#).unwrap();
        let (label, ref_of, image) = last_source(res.as_dict().unwrap());
        assert_eq!(label, "마지막 검사 사진 · 10:11:12 · a.rknn");
        assert_eq!(ref_of, Some([Py::from("PART-01"), Py::Int(3)]));
        assert_eq!(image, "/records/2024-10-03/20241003_101112_123_PART-01.jpg");
        let res = loads(r#"{"product": "", "face": 1, "id": "한글", "photo_saved": true}"#).unwrap();
        let (label, ref_of, image) = last_source(res.as_dict().unwrap());
        assert_eq!((label.as_str(), ref_of), ("마지막 검사 사진 ·  · ", None));
        assert_eq!(image, "/records/한글--/한글.jpg", "짧은 id 도 글자 단위로 자른다 (죽지 않는다)");
        let res = loads(r#"{"id": "20241003_x", "photo_saved": false}"#).unwrap();
        assert_eq!(last_source(res.as_dict().unwrap()).2, "");
    }

    #[test]
    fn reference_text_cases() {
        assert_eq!(reference_text("PART-01", "1", true, true, Some(5)), "나사 자리: PART-01 1면");
        assert_eq!(reference_text("PART-01", "2", true, false, Some(5)), "나사 자리: PART-01 2면 (나사 수가 나사 자리 수와 달라 쓰지 않음)");
        assert_eq!(reference_text("PART-01", "2", true, false, Some(0)), "나사 자리: PART-01 2면 (등록된 나사 자리 없음)");
        assert_eq!(reference_text("PART-01", "2", true, false, None), "나사 자리: PART-01 2면 (등록된 나사 자리 없음)");
        assert_eq!(reference_text("M", "1", false, true, Some(5)), "나사 자리: M 1면 (설정에서 나사 자리 비교를 쓰지 않음)");
    }

    #[test]
    fn photo_name_and_idle() {
        assert_eq!(photo_name(9, 5, 7, 123_456), "compare_090507_123.jpg");
        assert_eq!(photo_name(23, 59, 59, 999), "compare_235959_000.jpg");
        assert!(idle_due(2, 1000.0, 399.0, 600.0));
        assert!(!idle_due(2, 1000.0, 400.0, 600.0), "딱 600초는 아직");
        assert!(!idle_due(0, 1e9, 0.0, 600.0), "올려 둔 것이 없으면 내릴 것도 없다");
        assert!(!idle_due(1, f64::NAN, 0.0, 600.0));
    }

    #[test]
    fn base_and_vs_base() {
        let ok: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        assert_eq!(base_name(&ok, "b", |_| false), "b", "지금 검사 모델이 먼저");
        assert_eq!(base_name(&ok, "x", |m| m == "c"), "c", "다음은 기본 모델");
        assert_eq!(base_name(&ok, "x", |_| false), "a", "다음은 첫 모델");
        assert_eq!(base_name(&[], "x", |_| true), "");
        let base = [[100.0, 100.0, 20.0, 0.9], [300.0, 100.0, 20.0, 0.8]];
        let other = [[104.0, 98.0, 20.0, 0.5], [600.0, 600.0, 20.0, 0.4], [700.0, 100.0, 20.0, 0.3]];
        assert_eq!(dumps(&vs_base(&base, &other, 0.6, 1280)), r#"{"same": 1, "extra": 2, "missing": 1}"#);
        assert_eq!(dumps(&vs_base(&base, &base, 0.6, 1280)), r#"{"same": 2, "extra": 0, "missing": 0}"#);
        assert_eq!(dumps(&vs_base(&[], &other, 0.6, 1280)), r#"{"same": 0, "extra": 3, "missing": 0}"#);
    }

    #[test]
    fn round_dets_like_python() {
        let rows = round_dets(&[det(10.5, 11.5, 2.4999, 0.31249999)]);
        assert_eq!(rows, vec![[10.0, 12.0, 2.0, 0.312]], "딱 반은 짝수 쪽");
        assert_eq!(dumps(&dets_py(&rows)), "[[10, 12, 2, 0.312]]");
    }

    fn timing() -> Timing {
        Timing { total: 300.4, min: 300.0, max: 350.2, runs: 3, pre: Some(20.2), infer: Some(270.0), post: Some(2.4) }
    }

    #[test]
    fn frame_result_key_order() {
        let info = Dict(vec![("tier".into(), "기본".into())]);
        let m = Measured { backend: "rknn(NPU)".into(), found: 6, basis: "나사 자리".into(), expected: 7, no_lines: false, read: 1, unread: 5, max_angle: Some(65), matched: 6, ignored: 0, ms: timing(), load_ms: Some(799.6), img: "/api/compare/img/1/m0.jpg".into(), dets: vec![[1.0, 2.0, 3.0, 0.5]] };
        assert_eq!(
            dumps(&frame_result("a.rknn", &info, Ok(&m))),
            r#"{"model": "a.rknn", "info": {"tier": "기본"}, "tier": "기본", "backend": "rknn(NPU)", "found": 6, "basis": "나사 자리", "expected": 7, "read": 1, "unread": 5, "max_angle": 65, "matched": 6, "ignored": 0, "ms": {"total": 300.4, "min": 300.0, "max": 350.2, "runs": 3, "pre": 20.2, "infer": 270.0, "post": 2.4}, "load_ms": 800, "img": "/api/compare/img/1/m0.jpg", "dets": [[1, 2, 3, 0.5]]}"#
        );
        let off = frame_result("a.rknn", &info, Ok(&Measured { no_lines: true, read: 0, unread: 0, max_angle: None, ..m.clone() }));
        assert_eq!(dumps(&off), dumps(&frame_result("a.rknn", &info, Ok(&m))).replace(r#""read": 1, "unread": 5, "max_angle": 65"#, r#""read": null, "unread": null, "max_angle": null"#));
        assert_eq!(dumps(&frame_result("b.rknn", &Dict::default(), Err("모델을 읽을 수 없습니다"))), r#"{"model": "b.rknn", "info": {}, "tier": "", "error": "모델을 읽을 수 없습니다"}"#);
        assert_eq!(error_text("ERROR 입력 크기를 모릅니다"), "입력 크기를 모릅니다");
        assert_eq!(error_text(""), "RuntimeError");
    }

    #[test]
    fn parse_labels_and_photo_file() {
        let l = parse_labels(r#"{"001": {"boxes": [{"box": [1, 2, 3, 4], "conf": 0.5}]}, "004": {"in_noted_score": false, "boxes": []}, "009": {}, "010": 3}"#).unwrap();
        assert_eq!(l.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(), vec!["001", "004", "009", "010"], "파일에 적힌 차례. 잘못된 사진 정답도 여기서는 그대로 둔다");
        assert_eq!(parse_label(&l[0].0, &l[0].1), Ok(Label { code: "001".into(), boxes: vec![[1.0, 2.0, 3.0, 4.0]], in_noted_score: true }));
        assert_eq!(parse_label(&l[1].0, &l[1].1), Ok(Label { code: "004".into(), boxes: vec![], in_noted_score: false }));
        assert_eq!(parse_label(&l[2].0, &l[2].1), Err("labels.json 의 009 정답 상자가 잘못됐습니다".to_string()), "boxes 가 없다");
        assert!(parse_label(&l[3].0, &l[3].1).is_err(), "정답이 사전 꼴이 아니다");
        let one = |text: &str| parse_label("001", &loads(text).unwrap());
        assert!(one(r#"{"boxes": [{"box": [1, 2, 3]}]}"#).is_err(), "숫자 넷이 아니다");
        assert!(one(r#"{"boxes": [{"box": [1, 2, 3, "4"]}]}"#).is_err());
        assert!(one(r#"{"boxes": [[1, 2, 3, 4]]}"#).is_err());
        assert!(one(r#"{"boxes": {"box": [1, 2, 3, 4]}}"#).is_err());
        assert!(parse_labels("[]").is_err());
        assert!(parse_labels("3").is_err());
        assert!(parse_labels("{깨진").is_err());
        assert_eq!(parse_labels("{}"), Ok(vec![]));
        let names: Vec<String> = ["labels.json", "b 001.jpeg", "a 001.JPG", "._c 001.jpg", "x 0012.jpg", "001.png", "사진 004.jpeg"].map(String::from).to_vec();
        assert_eq!(photo_file(&names, "001"), Some("a 001.JPG"), "이름 차례로 처음");
        assert_eq!(photo_file(&names, "004"), Some("사진 004.jpeg"));
        assert_eq!(photo_file(&names, "002"), None);
        assert_eq!(photo_file(&[".001.jpg".into()], "001"), None, ". 으로 시작하는 파일은 건너뛴다");
    }

    #[test]
    fn bench_row_sums_and_scores() {
        let info = Dict(vec![("tier".into(), "기본".into()), ("baseline_800x608".into(), "7/7 잘못 1 (참고)".into())]);
        let cell = |p: &str, h: usize, n: usize, e: usize, ms: f64| Cell { photo: p.into(), hits: h, n, extra: e, ms, img: format!("/api/compare/img/2/b{p}.jpg") };
        let r = BenchRow { model: "a.rknn".into(), info, ..Default::default() };
        let r = add_cell(r, cell("001", 5, 5, 1, 310.4), true, 310.4, Some(270.0));
        let r = add_cell(r, cell("002", 2, 2, 0, 331.5), true, 331.5, None);
        let r = add_cell(r, cell("004", 5, 12, 0, 310.0), false, 310.0, Some(280.0));
        assert_eq!((r.hits, r.n, r.extra, r.noted), (12, 19, 1, [7, 7, 1]), "004 는 적어 둔 점수에 넣지 않는다");
        let py = bench_row(&BenchRow { load: Some(800.4), ..r.clone() });
        assert_eq!(
            dumps(&py),
            r#"{"model": "a.rknn", "info": {"tier": "기본", "baseline_800x608": "7/7 잘못 1 (참고)"}, "hits": 12, "n": 19, "extra": 1, "cells": [{"photo": "001", "hits": 5, "n": 5, "extra": 1, "ms": 310, "img": "/api/compare/img/2/b001.jpg"}, {"photo": "002", "hits": 2, "n": 2, "extra": 0, "ms": 332, "img": "/api/compare/img/2/b002.jpg"}, {"photo": "004", "hits": 5, "n": 12, "extra": 0, "ms": 310, "img": "/api/compare/img/2/b004.jpg"}], "tier": "기본", "ms": 317.3, "infer": 275.0, "load_ms": 800, "noted": "7/7 잘못 1 (참고)", "noted_set": "7/7 잘못 1", "same_as_noted": true}"#
        );
        let empty = bench_row(&BenchRow { model: "b".into(), error: Some("오류".into()), ..Default::default() });
        assert_eq!(dumps(&empty), r#"{"model": "b", "info": {}, "hits": 0, "n": 0, "extra": 0, "cells": [], "tier": "", "error": "오류", "ms": null, "infer": null, "load_ms": null, "noted": "", "noted_set": "", "same_as_noted": null}"#);
    }
}
