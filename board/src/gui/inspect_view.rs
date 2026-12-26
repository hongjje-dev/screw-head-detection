//! 검사기의 상태를 검사 탭에 보일 글과 숫자로 바꾼다.

use super::js::{self, get, is_num, number, number_str, string, strict_eq, truthy};
use super::Action;
use crate::store::{Dict, Py};
use crate::sysmon::{self, Time, TimesPanel};

pub fn status_text(s: &str) -> Option<&'static str> {
    match s {
        "ok" => Some("선 읽음"),
        "none" => Some("선 없음"),
        "partial" => Some("각도 못 읽음"),
        "unclear" => Some("선 불명"),
        "missing" => Some("못 찾음"),
        _ => None,
    }
}

pub fn face_by_text(s: Option<&Py>) -> Option<&'static str> {
    match s.and_then(Py::as_str) {
        Some("auto") => Some("자동"),
        Some("chosen") => Some("고른 면"),
        Some("picked") => Some(PICKED_NAME),
        _ => None,
    }
}

pub const PICKED_NAME: &str = "선택";
pub const PICK_TITLE: &str = "면 선택";
pub const PICK_CLOSE: &str = "닫기";

pub const LIST_EMPTY: &str = "검사하면 나사마다 사진, 각도, 신뢰도가 여기에 나옵니다";
pub const LIST_TIP: &str = "각도는 시계 방향이 +";
pub fn tip_without_angle(tip: &str) -> &str {
    tip.strip_prefix(LIST_TIP).map_or(tip, |t| t.strip_prefix(" · ").unwrap_or(t))
}

pub fn angle_cell(r: &Row) -> Option<&str> {
    match r {
        Row::Screw { angle: Angle::Deg(t) | Angle::Status(t), .. } => Some(t),
        Row::Note { .. } => None,
    }
}

pub fn shows_angle_time(st: &Py) -> bool {
    crate::recognize::lines_on(st) || number(get(st_get(st, "times").and_then(Py::as_list).and_then(<[Py]>::last), "angle_ms")) > 0.0
}

pub const CROP_MAX: usize = 120;
pub const CONFIRM_TEXT: &str = "확정 (Space)";
pub const CANCEL_TEXT: &str = "취소 (Esc)";
pub const NO_PICTURE: &str = "카메라 화면 없음";

pub const SHOW_GUIDE: bool = false;

pub fn guide(msg: String) -> String {
    if SHOW_GUIDE { msg } else { String::new() }
}
pub const CAPTURE_TEXT: &str = "사진 찍기";

pub fn cam_info_text(i: &crate::camera::CamInfo) -> String {
    let num = |v: Option<f64>, digits: usize, unit: &str| match v {
        Some(x) if x.is_finite() => format!("{x:.digits$}{unit}"),
        _ => "-".to_string(),
    };
    let mut parts = vec![format!("초점 {}", num(i.focus, 0, "")), format!("밝기 {}", num(i.brightness, 0, ""))];
    if i.basler {
        parts.push(format!("노출 {}", num(i.stats.exposure_ms, 1, " ms")));
        parts.push(format!("게인 {}", num(i.stats.gain_db, 1, " dB")));
        parts.push(format!("온도 {}", num(i.stats.temp_c, 1, "°C")));
    }
    if let Some(f) = i.fps {
        parts.push(format!("초당 {}", num(Some(f), 1, "장")));
    }
    parts.join(" · ")
}

pub fn cam_overlay_on(st: &Py) -> bool {
    !no_picture(st) && !holding(st)
}

fn st_get<'a>(st: &'a Py, k: &str) -> Option<&'a Py> {
    get(Some(st), k)
}

pub fn is_live(st: &Py) -> bool {
    st_get(st, "mode").and_then(Py::as_str) == Some("live")
}

pub fn shown_result(st: &Py) -> Option<&Py> {
    let r = st_get(st, "result");
    ((is_live(st) || truthy(st_get(st, "holding"))) && truthy(r)).then_some(r).flatten()
}

fn problem_of(st: &Py) -> Option<String> {
    if truthy(st_get(st, "model_error")) {
        return Some(format!("모델 오류: {}", string(st_get(st, "model_error"))));
    }
    let v = if !truthy(st_get(st, "camera_ok")) { st_get(st, "camera") } else { st_get(st, "error") };
    truthy(v).then(|| string(v))
}

pub fn unit_of(st: &Py) -> Option<&Py> {
    let u = st_get(st, "unit")?;
    get(Some(u), "faces")?.as_list().map(|_| u)
}

fn faces_of(u: &Py) -> &[Py] {
    get(Some(u), "faces").and_then(Py::as_list).unwrap_or(&[])
}

pub fn many_faces(u: Option<&Py>) -> bool {
    u.is_some_and(|u| number(get(Some(u), "n")) > 1.0)
}

pub fn auto_face(u: Option<&Py>) -> bool {
    truthy(get(u, "auto"))
}

pub fn gaps_of(u: Option<&Py>) -> Vec<usize> {
    match u {
        Some(u) if number(get(Some(u), "done")) > 0.0 => faces_of(u).iter().enumerate().filter(|(_, f)| !truthy(Some(f))).map(|(i, _)| i + 1).collect(),
        _ => vec![],
    }
}

pub fn defs_of(st: &Py) -> &[Py] {
    st_get(st, "definitions").and_then(Py::as_list).unwrap_or(&[])
}

pub fn count_of(d: &Py) -> Option<f64> {
    if truthy(Some(d)) { is_num(get(Some(d), "count")) } else { None }
}

pub fn want_of(f: Option<&Py>, count: Option<f64>) -> Option<f64> {
    if truthy(f) {
        let e = get(f, "expected");
        if number(e) > 0.0 {
            Some(number(e))
        } else if count == Some(0.0) {
            Some(0.0)
        } else {
            None
        }
    } else {
        count
    }
}

pub fn can_control(st: &Py) -> bool {
    truthy(st_get(st, "can_control"))
}

pub fn top_product(st: &Py) -> String {
    let p = st_get(st, "product");
    if !truthy(p) {
        return "-".into();
    }
    js::trim(&format!("{} {}", js::or_str(get(p, "code"), "-"), js::or_str(get(p, "name"), ""))).to_string()
}

pub fn top_camera(st: &Py) -> String {
    js::or_str(st_get(st, "camera"), "-")
}

pub fn camera_dot(st: &Py) -> (bool, String) {
    let ok = truthy(st_get(st, "camera_ok"));
    (ok, if ok { String::new() } else { top_camera(st) })
}

pub const CAMERA_ON_TEXT: &str = "연결됨";

pub fn camera_label(st: &Py, name: Option<&str>) -> (bool, String) {
    match camera_dot(st) {
        (true, _) => (true, match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => format!("{CAMERA_ON_TEXT} · {n}"),
            None => CAMERA_ON_TEXT.to_string(),
        }),
        off => off,
    }
}

pub fn clock_text(h: u32, m: u32, s: u32) -> String {
    format!("{h:02}:{m:02}:{s:02}")
}

pub fn badge(st: &Py) -> String {
    let auto = st_get(st, "auto");
    let set = st_get(st, "settings");
    let what = if get(set, "save_images") == Some(&Py::Bool(false)) { "자동 저장 켜짐 (글 기록만)" } else { "자동 저장 켜짐" };
    let note = if !truthy(get(auto, "on")) {
        String::new()
    } else if truthy(get(auto, "armed")) {
        format!(" · {what}")
    } else {
        format!(" · {what} (이 부품은 저장함)")
    };
    let u = unit_of(st);
    let res = shown_result(st);
    let face = if !many_faces(u) {
        String::new()
    } else {
        let rf = get(res, "face");
        let k = if truthy(rf) { string(rf) } else { string(get(u, "face")) };
        let by = if truthy(rf) { face_by_text(get(res, "face_by")).map(|t| format!(" ({t})")).unwrap_or_default() } else { String::new() };
        format!(" · {k}면{by}")
    };
    if is_live(st) { format!("실시간{face}{note}") } else { format!("사진 찍기{face}") }
}

pub fn face_badge(st: &Py) -> Option<String> {
    if is_live(st) {
        return None;
    }
    let u = unit_of(st);
    if !many_faces(u) {
        return Some(String::new());
    }
    let rf = get(shown_result(st), "face");
    Some(format!("{}면", if truthy(rf) { string(rf) } else { string(get(u, "face")) }))
}

pub fn holding(st: &Py) -> bool {
    truthy(st_get(st, "holding"))
}

pub fn no_picture(st: &Py) -> bool {
    !truthy(st_get(st, "camera_ok")) && !holding(st)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum AutoSeen {
    #[default]
    NotYet,
    Seen(Option<Py>),
}

pub fn auto_note(seen: &AutoSeen, st: &Py) -> (AutoSeen, Option<String>) {
    let last = st_get(st, "auto").and_then(|a| get(Some(a), "last")).filter(|l| truthy(Some(l)));
    let id: Option<Option<&Py>> = match last {
        None => Some(None),
        Some(l) => get(Some(l), "id").map(|v| Some(v).filter(|v| !v.is_null())),
    };
    let fresh = match (seen, id) {
        (AutoSeen::Seen(prev), Some(Some(v))) => truthy(Some(v)) && !strict_eq(Some(v), prev.as_ref()),
        _ => false,
    };
    let text = fresh.then(|| {
        let only = if get(last, "photo_saved") == Some(&Py::Bool(false)) { " (글 기록만)" } else { "" };
        let time = js::or_str(get(last, "time"), "");
        let score = get(last, "score").filter(|v| !v.is_null()).map_or_else(|| "-".to_string(), |v| string(Some(v)));
        format!("자동 저장{only} {time} · 스코어 {score}")
    });
    (id.map_or(AutoSeen::NotYet, |v| AutoSeen::Seen(v.cloned())), text)
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceCell {
    pub k: usize,
    pub on: bool,
    pub none: bool,
    pub gap: bool,
    pub text: String,
    pub small: bool,
    pub tip: String,
    pub disabled: bool,
}

pub fn faces_row(faces: &[Py], on: Option<&Py>, fresh: bool, lock: bool, counts: Option<&[Option<f64>]>, auto: bool) -> Vec<FaceCell> {
    let some = faces.iter().any(|f| truthy(Some(f)));
    faces
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let k = i + 1;
            let f = Some(f).filter(|f| truthy(Some(f)));
            let count = counts.and_then(|c| c.get(i).copied().flatten());
            let want = want_of(f, count).filter(|w| *w != 0.0 && !w.is_nan());
            let gap = f.is_none() && fresh && some;
            let w = |w: f64| number_str(w);
            let (text, small) = match (f, gap, want) {
                (Some(f), _, _) => (js::val(get(Some(f), "found")) + &want.map(|x| format!(" / {}", w(x))).unwrap_or_default(), false),
                (None, true, _) => ("빠짐".to_string(), true),
                (None, false, Some(x)) => (format!("- / {}", w(x)), false),
                (None, false, None) => ("-".to_string(), false),
            };
            let later = match (f, want, count) {
                (Some(_), None, Some(c)) if c > 0.0 => format!(" · 정의의 나사 수 {}개는 이 면을 다시 검사하면 비교합니다", w(c)),
                _ => String::new(),
            };
            let detail = match (f, gap) {
                (Some(f), _) => format!(" · 찾은 나사 {}", js::val(get(Some(f), "found"))) + &want.map(|x| format!(" / 나사 수 {}", w(x))).unwrap_or_default() + &later,
                (None, true) => " · 검사하지 않음".to_string(),
                (None, false) => want.map(|x| format!(" · 나사 수 {}", w(x))).unwrap_or_default(),
            };
            let next = match (fresh && k == 1, auto) {
                (true, true) => " · 다음 검사는 새 부품 (면은 사진을 보고 고름)",
                (true, false) => " · 다음 검사는 새 부품의 1면",
                _ => "",
            };
            FaceCell {
                k,
                on: strict_eq(Some(&Py::Int(k as i128)), on),
                none: f.is_none(),
                gap,
                text,
                small,
                tip: format!("{k}면{detail}{next}"),
                disabled: lock && f.is_none(),
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnitView {
    pub done: String,
    pub done_short: String,
    pub title: String,
    pub new_enabled: bool,
    pub read_only: bool,
    pub faces: Vec<FaceCell>,
}

pub fn unit_view(st: &Py) -> Option<UnitView> {
    let u = unit_of(st);
    if !many_faces(u) {
        return None;
    }
    let fresh = truthy(get(u, "fresh"));
    let gaps = if fresh { gaps_of(u) } else { vec![] };
    let gaps_text = gaps.iter().map(|g| g.to_string()).collect::<Vec<_>>().join(", ");
    let done = format!("검사한 면 {} / {}면", string(get(u, "done")), string(get(u, "n"))) + if fresh { " · 끝남" } else { "" };
    let title = if !fresh {
        String::new()
    } else {
        let base = if auto_face(u) { "끝남: 다음 검사는 새 부품이 됩니다 (면은 사진을 보고 고릅니다)" } else { "끝남: 다음 검사는 새 부품의 1면이 됩니다" };
        let more = if gaps.is_empty() { String::new() } else { format!(". {gaps_text}면은 검사하지 않았습니다. 그 면 칸을 누르고 검사하면 이 부품에 들어갑니다") };
        format!("{base}{more}")
    };
    let counts: Vec<Option<f64>> = defs_of(st).iter().map(count_of).collect();
    let ctl = can_control(st);
    Some(UnitView {
        done: if gaps.is_empty() { done.clone() } else { format!("{done} · {gaps_text}면 빠짐") },
        done_short: done,
        title,
        new_enabled: ctl,
        read_only: !ctl,
        faces: faces_row(u.map_or(&[], faces_of), get(u, "face"), fresh, false, Some(&counts), auto_face(u)),
    })
}

pub fn done_least(done_short: &str) -> &str {
    done_short.strip_prefix("검사한 면 ").unwrap_or(done_short)
}

pub fn miss_text(r: &Py) -> String {
    let m = get(Some(r), "missing");
    if !truthy(m) {
        return String::new();
    }
    let rows = match get(Some(r), "screws").and_then(Py::as_list) {
        Some(l) => l.iter().filter(|s| get(Some(s), "status").and_then(Py::as_str) == Some("missing")).count() > 0,
        None => truthy(m),
    };
    if rows { format!("못 찾음 {}", string(m)) } else { format!("못 찾은 나사 {}", string(m)) }
}

pub fn face_text(r: &Py) -> String {
    let face = string(get(Some(r), "face"));
    if get(Some(r), "face_by").and_then(Py::as_str) == Some("order") {
        return format!("면을 알아보지 못해 순서대로 {face}면");
    }
    format!("{face}면") + &face_by_text(get(Some(r), "face_by")).map(|t| format!(" ({t})")).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResultView {
    pub nores: bool,
    pub off: bool,
    pub basis: String,
    pub score: String,
    pub score_bar: f64,
    pub found: String,
    pub extra: String,
    pub read: String,
    pub unread: String,
    pub max_angle: String,
    pub min_conf: String,
    pub state: Option<(String, String)>,
    pub hint: String,
}

pub fn bar_pct(v: Option<f64>) -> f64 {
    v.filter(|x| x.is_finite()).map_or(0.0, |x| x.clamp(0.0, 100.0))
}

fn set_state(on: bool, big: &str, sub: &str) -> ResultView {
    let dash = || "-".to_string();
    ResultView {
        nores: true,
        off: !on,
        basis: String::new(),
        score: dash(),
        score_bar: 0.0,
        found: dash(),
        extra: String::new(),
        read: dash(),
        unread: dash(),
        max_angle: dash(),
        min_conf: dash(),
        state: Some((big.to_string(), if sub.is_empty() { dash() } else { sub.to_string() })),
        hint: String::new(),
    }
}

pub const IDLE_TEXT: (&str, &str) = ("대기", "사진 찍기 버튼을 누르세요");

pub fn shown_state(rv: &ResultView) -> Option<&(String, String)> {
    rv.state.as_ref().filter(|(big, sub)| !(rv.off && big == IDLE_TEXT.0 && sub == IDLE_TEXT.1))
}

pub fn pane_state<'a>(rv: &'a ResultView, st: &Py) -> Option<&'a (String, String)> {
    let camera = !truthy(st_get(st, "model_error")) && !truthy(st_get(st, "camera_ok")) && truthy(st_get(st, "camera"));
    shown_state(rv).filter(|_| !camera)
}

pub fn shown_extra(extra: &str) -> String {
    extra.split(" · ").filter(|s| !s.starts_with("나사 자리 밖 ")).collect::<Vec<_>>().join(" · ")
}

pub fn show_result(res: Option<&Py>) -> ResultView {
    let Some(r) = res.filter(|r| truthy(Some(r))) else {
        return set_state(false, IDLE_TEXT.0, IDLE_TEXT.1);
    };
    let g = |k: &str| get(Some(r), k);
    let or_dash = |v: Option<&Py>| v.filter(|v| !v.is_null()).map_or_else(|| "-".to_string(), |v| string(Some(v)));
    let ignored = if truthy(g("ignored")) { format!("나사 자리 밖 {}", string(g("ignored"))) } else { String::new() };
    let extra = [miss_text(r), ignored].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let face = if number(g("faces")) > 1.0 && truthy(g("face")) { format!("{} 결과", face_text(r)) } else { String::new() };
    let basis_calc = if truthy(g("score_basis")) { format!("스코어 계산 · {}", string(g("score_basis"))) } else { String::new() };
    ResultView {
        nores: false,
        off: false,
        basis: [face, basis_calc].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
        score: or_dash(g("score")),
        score_bar: bar_pct(is_num(g("score"))),
        found: if truthy(g("expected")) { format!("{} / {}", string(g("found")), string(g("expected"))) } else { string(g("found")) },
        extra,
        read: or_dash(g("read")),
        unread: or_dash(g("unread")),
        max_angle: g("max_angle").filter(|v| !v.is_null()).map_or_else(|| "-".to_string(), |v| format!("{}°", string(Some(v)))),
        min_conf: or_dash(g("score_min")),
        state: None,
        hint: if truthy(g("hint")) { string(g("hint")) } else { String::new() },
    }
}

pub fn result_view(st: &Py) -> (ResultView, Option<&Py>) {
    let problem = problem_of(st);
    let blocked = if is_live(st) { truthy(st_get(st, "stale")) } else { !holding(st) && problem.is_some() };
    if blocked {
        return (set_state(true, "확인 필요", &problem.unwrap_or_else(|| "실시간 결과가 멈췄습니다".into())), None);
    }
    let res = shown_result(st);
    (show_result(res), res)
}

pub fn alert_text(st: &Py) -> Option<String> {
    let sto_warn = get(st_get(st, "storage"), "warning");
    let full = if truthy(sto_warn) { js::trim(&string(sto_warn)).to_string() } else { String::new() };
    let res = shown_result(st);
    let saved = if truthy(get(res, "save_error")) { string(get(res, "save_error")) } else { String::new() };
    let warning = st_get(st, "warning");
    let error = st_get(st, "error");
    let notes = [
        if truthy(warning) { string(warning) } else { String::new() },
        if truthy(error) && !(is_live(st) && truthy(st_get(st, "stale"))) { string(error) } else { String::new() },
        if !full.is_empty() && saved.contains("저장 한도") { String::new() } else { saved },
        if !full.is_empty() && !js::or_str(warning, "").contains(&full) { full } else { String::new() },
    ];
    let notes: Vec<String> = notes.into_iter().filter(|s| !s.is_empty()).collect();
    (!notes.is_empty()).then(|| notes.join(" · "))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Angle {
    Deg(String),
    Status(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Screw {
        photo: Option<(String, usize, usize)>,
        name: String,
        angle: Angle,
        conf: Option<i64>,
        now: bool,
        dim: bool,
    },
    Note { tag: String, text: String, now: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListHead {
    pub sum: String,
    pub note: String,
    pub tip: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListView {
    pub head: Option<ListHead>,
    pub rows: Vec<Row>,
    pub key: String,
}

struct Group<'a> {
    k: usize,
    screws: &'a [Py],
    url: String,
    cells: usize,
    lacking: f64,
    now: bool,
}

fn group_of<'a>(k: usize, x: &'a Py, crops: Option<&Py>, now: bool) -> Group<'a> {
    let list = get(Some(x), "screws").and_then(Py::as_list).unwrap_or(&[]);
    let ok = !list.is_empty() && truthy(crops) && is_num(get(crops, "n")) == Some(list.len().min(CROP_MAX) as f64);
    let url = if ok { format!("/api/crops.jpg?k={}", js::encode_uri(&string(get(crops, "k")))) } else { String::new() };
    let e = number(get(Some(x), "expected"));
    Group { k, screws: list, cells: if ok { list.len().min(CROP_MAX) } else { 0 }, url, lacking: if e > 0.0 { (e - list.len() as f64).max(0.0) } else { 0.0 }, now }
}

fn screw_row(s: &Py, i: usize, g: &Group) -> Row {
    let status = get(Some(s), "status");
    let gone = status.and_then(Py::as_str) == Some("missing");
    let conf = if gone { None } else { is_num(get(Some(s), "conf")).map(|c| sysmon::js_round(c * 100.0).clamp(0.0, 100.0) as i64) };
    let angle = if status.and_then(Py::as_str) == Some("ok") {
        let deg = get(Some(s), "deg");
        Angle::Deg(format!("{}{}°", if number(deg) > 0.0 { "+" } else { "" }, string(deg)))
    } else {
        Angle::Status(status.and_then(Py::as_str).and_then(status_text).map_or_else(|| js::esc(status), str::to_string))
    };
    let n = string(get(Some(s), "n"));
    Row::Screw {
        photo: (!g.url.is_empty() && i < g.cells).then(|| (g.url.clone(), i, g.cells)),
        name: if g.k > 0 { format!("{}면-{n}", g.k) } else { format!("{n}번") },
        angle,
        conf,
        now: g.now,
        dim: gone,
    }
}

fn group_rows(g: &Group) -> Vec<Row> {
    let tag = if g.k > 0 { format!("{}면", g.k) } else { String::new() };
    let note = if g.lacking > 0.0 {
        format!("못 찾은 나사 {}개", number_str(g.lacking))
    } else if g.screws.is_empty() {
        "찾은 나사 없음".to_string()
    } else {
        String::new()
    };
    g.screws.iter().enumerate().map(|(i, s)| screw_row(s, i, g)).chain((!note.is_empty()).then(|| Row::Note { tag, text: note, now: g.now })).collect()
}

pub fn screws_view(st: &Py, res: Option<&Py>) -> ListView {
    screws_list(st, res, true)
}

pub fn screws_view_all(st: &Py, res: Option<&Py>) -> ListView {
    screws_list(st, res, false)
}

fn screws_list(st: &Py, res: Option<&Py>, one_face: bool) -> ListView {
    let u = unit_of(st);
    let counts: Vec<Option<f64>> = defs_of(st).iter().map(count_of).collect();
    let product = st_get(st, "product");
    let own = res.is_some() && u.is_some() && truthy(product) && strict_eq(get(res, "product"), get(product, "code"));
    let at = match (own, u) {
        (true, Some(u)) => {
            let n = get(Some(u), "n");
            if strict_eq(n, Some(&Py::Int(1))) {
                1
            } else {
                let f = get(res, "face");
                let fv = number(f);
                if js::is_integer(f) && fv >= 1.0 && fv <= number(n) { fv as usize } else { 0 }
            }
        }
        _ => 0,
    };
    let note = if res.is_some() && !truthy(get(res, "id")) { "미리보기" } else { "" };
    let tip = format!("{LIST_TIP}") + &if truthy(get(res, "basis")) { format!(" · {}", string(get(res, "basis"))) } else { String::new() };
    let (groups, want, faces, done): (Vec<Group>, Option<f64>, f64, usize) = match (res, at, u) {
        (Some(r), 0, _) => {
            let k = if number(get(Some(r), "faces")) > 1.0 && truthy(get(Some(r), "face")) { number(get(Some(r), "face")) as usize } else { 0 };
            let e = number(get(Some(r), "expected"));
            (vec![group_of(k, r, get(Some(r), "crops"), false)], (e > 0.0).then_some(e), 1.0, 0)
        }
        (_, _, Some(u)) => {
            let fs = faces_of(u);
            let pick = |i: usize| if i + 1 == at { res } else { Some(&fs[i]).filter(|f| truthy(Some(f))) };
            let wants: Vec<Option<f64>> = (0..fs.len()).map(|i| want_of(pick(i), counts.get(i).copied().flatten())).collect();
            let many = number(get(Some(u), "n")) > 1.0;
            let groups: Vec<Group> = (0..fs.len())
                .filter_map(|i| {
                    let x = pick(i)?;
                    let f = Some(&fs[i]).filter(|f| truthy(Some(f)));
                    let crops = get(Some(x), "crops").filter(|c| truthy(Some(c))).or_else(|| if f.is_some_and(|f| strict_eq(get(Some(f), "id"), get(Some(x), "id"))) { get(f, "crops") } else { None });
                    Some(group_of(if many { i + 1 } else { 0 }, x, crops, i + 1 == at))
                })
                .collect();
            let want = wants.iter().all(Option::is_some).then(|| wants.iter().flatten().sum());
            let done = groups.len();
            (groups, want, number(get(Some(u), "n")), done)
        }
        _ => (vec![], None, 1.0, 0),
    };
    let show = match (at, u) {
        _ if !one_face => None,
        (0, Some(u)) if res.is_none() && many_faces(Some(u)) => Some(number(get(Some(u), "face")) as usize),
        (0, _) => None,
        (at, _) => Some(at),
    };
    let listed = |g: &&Group| show.is_none_or(|k| g.k == 0 || g.k == k);
    let key = if at > 0 { format!("{at}:{}", js::or_str(get(res, "id"), "")) } else { String::new() };
    if groups.is_empty() {
        return ListView { head: None, rows: vec![], key };
    }
    let found: usize = groups.iter().map(|g| g.screws.iter().filter(|s| get(Some(s), "status").and_then(Py::as_str) != Some("missing")).count()).sum();
    let sum = format!("나사 {found}{}개", want.map(|w| format!(" / {}", number_str(w))).unwrap_or_default())
        + &if faces > 1.0 { format!(" · {done} / {}면", number_str(faces)) } else { String::new() };
    ListView { head: Some(ListHead { sum, note: note.into(), tip }), rows: groups.iter().filter(listed).flat_map(group_rows).collect(), key }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Controls {
    pub capture_text: String,
    pub capture_enabled: bool,
    pub cancel_text: Option<String>,
    pub cancel_enabled: bool,
    pub view_only: bool,
    pub back_to_capture: bool,
}

pub fn capture_text(st: &Py) -> String {
    let u = unit_of(st);
    let auto = auto_face(u) && !truthy(get(u, "chosen"));
    let fresh = truthy(get(u, "fresh"));
    let face = string(get(u, "face"));
    let text = if !many_faces(u) {
        "사진 찍기".to_string()
    } else if auto {
        if fresh { "사진 찍기 · 새 부품" } else { "사진 찍기 · 면 자동" }.to_string()
    } else if fresh {
        format!("사진 찍기 · 새 부품 {face}면")
    } else {
        format!("사진 찍기 · {face}면")
    };
    text
}

pub fn controls(st: &Py, capturing: bool) -> Controls {
    let live = is_live(st);
    let ctl = can_control(st);
    let held = !live && holding(st);
    let busy = capturing || truthy(st_get(st, "busy"));
    let text = if held { CONFIRM_TEXT } else { CAPTURE_TEXT }.to_string();
    let split = held && ctl;
    Controls {
        capture_text: text,
        capture_enabled: !(live || !ctl || busy),
        cancel_text: split.then(|| CANCEL_TEXT.to_string()),
        cancel_enabled: split && !busy && cancel_action(st).is_some(),
        view_only: !ctl,
        back_to_capture: live && ctl,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProductView {
    pub code: String,
    pub name: String,
    pub note: String,
    pub spots: String,
    pub spots_tip: String,
    pub model: String,
    pub model_full: String,
    pub pen: String,
    pub today: String,
    pub thumbs: Vec<(usize, String)>,
}

pub const REGISTER_TEXT: &str = "등록 · 수정";

pub fn can_register(st: &Py) -> bool {
    st_get(st, "products").is_some_and(|p| p.as_list().is_some())
}

pub fn photo_url(code: Option<&Py>, k: usize, d: &Py) -> String {
    let v = get(Some(d), "photo_v");
    let v = if v.is_none_or(Py::is_null) { String::new() } else { string(v) };
    format!("/api/define/photo?product={}&face={k}&v={}", js::encode_uri(&js::or_str(code, "")), js::encode_uri(&v))
}

fn strip_model_ext(s: &str) -> &str {
    let n = s.len();
    [".rknn", ".onnx"].iter().find(|e| n >= e.len() && s.is_char_boundary(n - e.len()) && s[n - e.len()..].eq_ignore_ascii_case(e)).map_or(s, |e| &s[..n - e.len()])
}

pub fn product_view(st: &Py) -> ProductView {
    let p = st_get(st, "product").filter(|p| truthy(Some(p)));
    let set = st_get(st, "settings").filter(|s| truthy(Some(s)));
    let defs = defs_of(st);
    let counts: Vec<Option<f64>> = defs.iter().map(count_of).collect();
    let some = counts.iter().any(Option::is_some);
    let total: f64 = counts.iter().map(|c| c.unwrap_or(0.0)).sum();
    let spots = if !some {
        "정의 없음".to_string()
    } else {
        format!("{}개", number_str(total))
            + &if defs.len() > 1 { format!(" ({})", counts.iter().map(|c| c.map_or_else(|| "-".into(), number_str)).collect::<Vec<_>>().join(" · ")) } else { String::new() }
    };
    let use_ref_off = get(set, "use_reference") == Some(&Py::Bool(false));
    let spots_tip = if !some {
        "대상 부품 칸의 등록 · 수정에서 면마다 등록합니다".to_string()
    } else {
        format!("부품 정의의 나사 수 합계 {spots}") + if use_ref_off { " · 나사 자리로 번호 고정 안 함" } else { "" }
    };
    let backend = st_get(st, "backend");
    let be = if truthy(backend) { format!(" · {}", string(backend)) } else { String::new() };
    let model_name = js::or_str(st_get(st, "model"), "-");
    let model_full = if truthy(st_get(st, "model_error")) { format!("오류: {}", string(st_get(st, "model_error"))) } else { format!("{model_name}{be}") };
    let model = if truthy(st_get(st, "model_error")) { model_full.clone() } else { format!("{}{be}", strip_model_ext(&model_name)) };
    let today = st_get(st, "today");
    ProductView {
        code: js::or_str(get(p, "code"), "-"),
        name: js::or_str(get(p, "name"), ""),
        note: js::or_str(get(p, "note"), ""),
        spots,
        spots_tip,
        model,
        model_full,
        pen: if truthy(get(set, "pen")) { format!("{} 펜", string(get(set, "pen"))) } else { "-".into() },
        today: if truthy(today) { format!("{}번", js::or_str(get(today, "count"), "0")) } else { "-".into() },
        thumbs: defs.iter().enumerate().filter(|(_, d)| truthy(Some(d)) && truthy(get(Some(d), "photo"))).map(|(i, d)| (i + 1, photo_url(get(p, "code"), i + 1, d))).collect(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhotoBig {
    pub url: String,
    pub caption: String,
}

pub fn photo_big(st: &Py, k: usize) -> Option<PhotoBig> {
    let defs = defs_of(st);
    let d = defs.get(k.checked_sub(1)?)?;
    if !truthy(Some(d)) || !truthy(get(Some(d), "photo")) {
        return None;
    }
    let p = st_get(st, "product").filter(|p| truthy(Some(p)));
    let code = js::or_str(get(p, "code"), "");
    let face = if defs.len() > 1 { format!("{k}면") } else { String::new() };
    let head = format!("{code} {face}").trim().to_string() + " 면 사진";
    let count = is_num(get(Some(d), "count")).map(|c| format!("나사 수 {}개", number_str(c)));
    let created = get(Some(d), "created").filter(|c| truthy(Some(c))).map(|c| format!("{} 등록", string(Some(c)).replacen('T', " ", 1)));
    let caption = [Some(head), count, created].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    Some(PhotoBig { url: photo_url(get(p, "code"), k, d), caption })
}

#[derive(Clone, Debug, PartialEq)]
pub struct SysView {
    pub cpu: (String, &'static str),
    pub cores: Vec<f64>,
    pub mem: String,
    pub mem_bar: f64,
    pub temp: String,
    pub npu: Option<String>,
    pub storage: String,
    pub storage_bar: f64,
    pub disk: String,
    pub disk_space: String,
    pub disk_bar: f64,
}

pub fn sys_view(st: &Py) -> SysView {
    let sys = st_get(st, "sys");
    let sto = st_get(st, "storage");
    let n = |k: &str| is_num(get(sys, k));
    let cores: Vec<f64> = match get(sys, "cores").and_then(Py::as_list) {
        Some(c) if !c.is_empty() => c.iter().take(8).map(|v| bar_pct(is_num(Some(v)))).collect(),
        _ => vec![0.0; 4],
    };
    let mem = match (n("mem_used"), n("mem_total")) {
        (Some(u), Some(t)) => format!("{} / {} GB", sysmon::js_to_fixed(u / 1024.0, 1), sysmon::js_to_fixed(t / 1024.0, 1)),
        _ => "-".to_string(),
    };
    let total = get(sys, "mem_total");
    let mem_bar = match n("mem_used") {
        Some(u) if truthy(total) => bar_pct(Some(u / number(total) * 100.0)),
        _ => 0.0,
    };
    let limit = get(sto, "limit_mb");
    let (storage, _) = sysmon::storage_text(is_num(get(sto, "used_mb")), truthy(limit).then(|| number(limit)));
    let storage_bar = match is_num(get(sto, "used_mb")) {
        Some(u) if truthy(limit) => bar_pct(Some(u / number(limit) * 100.0)),
        _ => 0.0,
    };
    let (disk_space, disk_bar) = sysmon::disk_space(n("disk_free"), n("disk_total"));
    SysView {
        disk_space,
        disk_bar,
        cpu: sysmon::cpu_text(n("cpu")),
        cores,
        mem,
        mem_bar,
        temp: sysmon::temp_text(n("temp")),
        npu: n("npu").map(|v| format!("{} %", sysmon::js_to_fixed(v, 0))),
        storage,
        storage_bar,
        disk: sysmon::disk_text(n("disk_free"), n("disk_total")),
    }
}

pub fn mem_pct(st: &Py) -> Option<f64> {
    let sys = st_get(st, "sys");
    match (is_num(get(sys, "mem_used")), is_num(get(sys, "mem_total"))) {
        (Some(u), Some(t)) if t > 0.0 => Some((u / t * 100.0).clamp(0.0, 100.0)),
        _ => None,
    }
}

pub fn temp_points(h: &CpuHist, now: f64) -> Vec<[f64; 2]> {
    let vals = || h.points.iter().map(|(_, v)| *v);
    let (min, max) = (vals().fold(f64::INFINITY, f64::min), vals().fold(f64::NEG_INFINITY, f64::max));
    if !min.is_finite() || !max.is_finite() {
        return vec![];
    }
    let lo = min.floor() - 2.0;
    let hi = (max.ceil() + 2.0).max(lo + 10.0);
    h.points.iter().map(|(t, v)| [120.0 - (now - t) / 500.0, 38.0 - (v - lo) / (hi - lo) * 36.0]).collect()
}

pub fn core_rows(cores: &[f64]) -> Vec<(String, String, f64)> {
    cores.iter().enumerate().map(|(i, c)| (format!("코어 {}", i + 1), format!("{}%", sysmon::js_to_fixed(*c, 0)), *c)).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuHist {
    pub points: Vec<(f64, f64)>,
    pub at: Option<f64>,
}

pub fn cpu_hist_push(h: &CpuHist, now: f64, cpu: Option<f64>) -> CpuHist {
    let mut points: Vec<(f64, f64)> = h.points.clone();
    let mut at = h.at;
    if let Some(c) = cpu.filter(|c| c.is_finite()) {
        if h.at.is_none_or(|a| now - a >= 900.0) {
            at = Some(now);
            points.push((now, c));
        }
    }
    let keep = points.iter().position(|(t, _)| now - t <= 60000.0).unwrap_or(points.len());
    CpuHist { points: points.split_off(keep), at }
}

pub fn cpu_points(h: &CpuHist, now: f64) -> Vec<[f64; 2]> {
    h.points.iter().map(|(t, v)| [120.0 - (now - t) / 500.0, 38.0 - v.clamp(0.0, 100.0) * 0.36]).collect()
}

fn time_of(t: &Py) -> Time {
    let v = |k: &str| {
        let x = number(get(Some(t), k));
        if x.is_nan() { 0.0 } else { x }
    };
    if truthy(Some(t)) { Time { ms: v("ms"), angle_ms: v("angle_ms") } } else { Time::default() }
}

pub fn times_view(st: &Py) -> TimesPanel {
    let raw = st_get(st, "times").and_then(Py::as_list).unwrap_or(&[]);
    let times: Vec<Time> = raw.iter().map(time_of).collect();
    if let Some(last) = raw.last() {
        let p = sysmon::times_panel(&times, is_live(st));
        return if truthy(Some(last)) { p } else { TimesPanel { all: "-".into(), det: "-".into(), ang: "-".into(), bars: (0.0, 0.0), ..p } };
    }
    if !truthy(st_get(st, "ms")) {
        return sysmon::times_panel(&[], is_live(st));
    }
    let res = shown_result(st);
    let ang = get(res, "angle_ms");
    let mut fb = Dict::new();
    fb.set("ms", st_get(st, "ms").cloned().unwrap_or(Py::Null));
    fb.set("angle_ms", if truthy(ang) { ang.cloned().unwrap_or(Py::Null) } else { Py::Int(0) });
    let one = sysmon::times_panel(&[time_of(&Py::Dict(fb))], is_live(st));
    let fps = one.caption.split_once(" · 초당").map(|(_, f)| format!(" · 초당{f}")).unwrap_or_default();
    TimesPanel { totals: vec![], caption: format!("최근 30번{fps}"), ..one }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeBar {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub last: bool,
}

pub fn time_bars(totals: &[f64]) -> Vec<TimeBar> {
    let top = totals.iter().copied().fold(1.0_f64, f64::max);
    let n = totals.len();
    totals
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let h = (v / top * 36.0).max(0.5);
            TimeBar { x: 120.0 - (n - i) as f64 * 4.0 + 0.5, y: 39.0 - h, w: 3.0, h, last: i + 1 == n }
        })
        .collect()
}

pub fn ci_view(st: &Py) -> (Option<String>, String) {
    let src = st_get(st, "ci").and_then(Py::as_str).filter(|s| s.starts_with("/ci")).map(str::to_string);
    let up = is_num(get(st_get(st, "sys"), "uptime"));
    (src, up.map_or_else(String::new, |u| format!("켜진 지 {}", sysmon::duration_text(u))))
}

pub fn capture_action(st: &Py, capturing: bool) -> Option<Action> {
    (!capturing && !is_live(st) && can_control(st)).then(|| Action::bare("/api/capture"))
}

pub fn face_action(st: &Py, k: f64) -> Option<(Action, String)> {
    let u = unit_of(st);
    let auto = auto_face(u);
    let n = number(get(u, "n"));
    if !many_faces(u) || !can_control(st) || !(k >= 1.0 && k <= n) {
        return None;
    }
    let same = number(get(u, "face")) == k;
    let fresh = truthy(get(u, "fresh"));
    if same && !fresh && !auto {
        return None;
    }
    let release = auto && same && truthy(get(u, "chosen"));
    let mut body = Dict::new();
    body.set("face", if k.fract() == 0.0 { Py::Int(k as i128) } else { Py::Float(k) });
    if release {
        body.set("release", Py::Bool(true));
    }
    let msg = if !auto {
        String::new()
    } else if release {
        "고른 면을 풀었습니다. 다음 사진은 면을 자동으로 고릅니다".to_string()
    } else {
        format!("다음 사진은 {}면으로 기록합니다. 같은 칸을 다시 누르면 풉니다", number_str(k))
    };
    Some((Action::new("/api/face", Py::Dict(body)), msg))
}

pub fn step_face(st: &Py, d: i32) -> Option<(Action, String)> {
    let u = unit_of(st);
    if !many_faces(u) {
        return None;
    }
    face_action(st, number(get(u, "face")) + d as f64)
}

#[derive(Clone, Debug, PartialEq)]
pub enum NewUnit {
    Ask(String),
    Go,
}

pub fn new_unit(st: &Py) -> Option<NewUnit> {
    let u = unit_of(st);
    if !many_faces(u) || !can_control(st) {
        return None;
    }
    let auto = auto_face(u);
    if number(get(u, "done")) > 0.0 && !truthy(get(u, "fresh")) {
        return Some(NewUnit::Ask(format!(
            "지금 부품은 {}면 가운데 {}면을 검사했습니다. 여기서 닫고 새 부품을 {}시작할까요? 저장된 기록과 사진은 그대로 남습니다.",
            string(get(u, "n")),
            string(get(u, "done")),
            if auto { "" } else { "1면부터 " }
        )));
    }
    Some(NewUnit::Go)
}

pub fn new_unit_msg(st: &Py) -> &'static str {
    if auto_face(unit_of(st)) { "새 부품을 시작합니다. 찍은 사진으로 면을 고릅니다" } else { "새 부품을 시작합니다. 1면부터 검사하세요" }
}

pub fn release_action(st: &Py) -> Option<Action> {
    can_control(st).then(|| Action::bare("/api/release"))
}

pub fn cancel_action(st: &Py) -> Option<(Action, Option<String>)> {
    if !can_control(st) {
        return None;
    }
    let res = st_get(st, "result").filter(|_| !is_live(st) && holding(st));
    match res.and_then(|r| get(Some(r), "id")).and_then(Py::as_str).filter(|i| !i.is_empty()) {
        Some(id) => {
            let face = res.filter(|r| number(get(Some(r), "faces")) > 1.0).map(|r| format!("{}면 ", string(get(Some(r), "face")))).unwrap_or_default();
            Some((Action::new("/api/capture/cancel", Py::Dict(crate::pydict![("id", id)])), Some(format!("{face}기록을 지웠습니다. 다시 찍으세요"))))
        }
        None => release_action(st).map(|a| (a, None)),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceDelete {
    pub id: String,
    pub ask: String,
    pub done: String,
}

pub fn face_delete(st: &Py) -> Option<FaceDelete> {
    if !can_control(st) {
        return None;
    }
    let u = unit_of(st)?;
    let faces = faces_of(u);
    let held = st_get(st, "result").filter(|_| !is_live(st) && holding(st)).and_then(|r| get(Some(r), "id")).and_then(Py::as_str).filter(|i| !i.is_empty());
    let at = match held {
        Some(id) => faces.iter().position(|f| get(Some(f), "id").and_then(Py::as_str) == Some(id))?,
        None => {
            let k = number(get(Some(u), "face"));
            if !(k >= 1.0 && k.fract() == 0.0) {
                return None;
            }
            k as usize - 1
        }
    };
    let id = faces.get(at).and_then(|f| get(Some(f), "id")).and_then(Py::as_str).filter(|i| !i.is_empty())?;
    let name = if many_faces(Some(u)) { format!("{}면", at + 1) } else { "이 부품의".to_string() };
    Some(FaceDelete {
        id: id.to_string(),
        ask: format!("{name} 기록을 지울까요? 이 면의 사진과 나사 사진이 모두 지워지고, 면이 빈 칸으로 돌아갑니다."),
        done: format!("{name} 기록을 지웠습니다. 다시 찍으세요"),
    })
}

pub const FACE_DELETE_TEXT: &str = "나사 지우기 (Del)";

pub const UNIT_CLEAR_TEXT: &str = "다시 찍기";
pub const UNIT_CLEAR_DONE: &str = "모두 지웠습니다. 다시 찍으세요";

pub fn unit_clear(st: &Py) -> Option<String> {
    if !can_control(st) {
        return None;
    }
    let u = unit_of(st)?;
    let n = faces_of(u).iter().filter(|f| get(Some(f), "id").and_then(Py::as_str).is_some_and(|i| !i.is_empty())).count();
    (n > 0).then(|| format!("찍은 면 {n}개의 기록과 사진을 모두 지웁니다."))
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceAsk {
    pub text: String,
    pub yes: Option<String>,
    pub picks: Vec<u32>,
}

pub fn face_ask(reply: &Py) -> Option<FaceAsk> {
    let a = get(Some(reply), "ask_face").filter(|a| truthy(Some(a)))?;
    let face = string(get(Some(a), "face"));
    let picks = pick_faces(get(Some(a), "choices"));
    Some(match get(Some(a), "best").filter(|b| !b.is_null()) {
        Some(b) => {
            let b = string(Some(b));
            FaceAsk { text: format!("{face}면이 아닌 것 같습니다. 사진은 {b}면으로 보입니다.\n기록하지 않았습니다. {b}면으로 기록할까요?"), yes: Some(format!("{b}면으로 기록")), picks: vec![] }
        }
        None if !picks.is_empty() => FaceAsk { text: PICK_TITLE.to_string(), yes: None, picks },
        None => FaceAsk { text: "어느 면인지 알아보지 못해 기록하지 않았습니다.\n부품이 화면에 다 들어오게 놓고 다시 찍어 주세요.".to_string(), yes: None, picks: vec![] },
    })
}

fn pick_faces(v: Option<&Py>) -> Vec<u32> {
    let mut out: Vec<u32> = vec![];
    for f in v.and_then(Py::as_list).unwrap_or(&[]) {
        if let Some(k) = f.as_int().and_then(|k| u32::try_from(k).ok()).filter(|k| (1..=6).contains(k)) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

pub fn pick_buttons(picks: &[u32]) -> (Vec<String>, &'static str) {
    (picks.iter().map(|k| format!("{k}면")).collect(), PICK_CLOSE)
}

pub fn pick_action(face: u32) -> Action {
    Action::new("/api/capture/pick", Py::Dict(crate::pydict![("face", i64::from(face))]))
}

pub fn reply_error(body: &Py) -> Option<String> {
    let e = get(Some(body), "error");
    truthy(e).then(|| string(e))
}

pub fn capture_msg(reply: &Py) -> String {
    reply_error(reply).unwrap_or_else(|| js::or_str(get(Some(reply), "save_error"), ""))
}

pub fn after_capture_msg(reply: &Py, st: &Py) -> Option<String> {
    if reply_error(reply).is_some() || truthy(get(Some(reply), "save_error")) {
        return None;
    }
    let u = unit_of(st);
    let gaps = if truthy(get(u, "fresh")) { gaps_of(u) } else { vec![] };
    (many_faces(u) && !gaps.is_empty())
        .then(|| format!("{}면을 검사하지 않고 끝났습니다. 그 면 칸을 누르고 검사하면 이 부품에 들어갑니다", gaps.iter().map(|g| g.to_string()).collect::<Vec<_>>().join(", ")))
}

#[derive(Clone, Debug, PartialEq)]
pub struct AfterCapture {
    pub reply: Py,
    pub frames: u32,
}

pub const AFTER_CAPTURE_WAIT: u32 = 30;

#[derive(Clone, Debug, PartialEq)]
pub enum AfterStep {
    Wait(AfterCapture),
    Done(Option<String>),
}

pub fn after_capture_step(a: &AfterCapture, st: &Py) -> AfterStep {
    let id = get(Some(&a.reply), "id").filter(|v| !v.is_null());
    let shows = match id {
        Some(id) => strict_eq(get(st_get(st, "result"), "id"), Some(id)),
        None => a.frames >= 1,
    };
    if shows || a.frames >= AFTER_CAPTURE_WAIT {
        AfterStep::Done(after_capture_msg(&a.reply, st))
    } else {
        AfterStep::Wait(AfterCapture { reply: a.reply.clone(), frames: a.frames + 1 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;

    fn p(s: &str) -> Py {
        loads(s).unwrap()
    }

    fn six(unit: &str, extra: &str) -> Py {
        p(&format!(
            r#"{{"mode": "capture", "holding": false, "camera_ok": true, "camera": "사진 폴더 1/6: cam_01.jpg", "can_control": true, "error": "",
            "product": {{"code": "PART-01", "name": "Part 01", "note": "sample"}},
            "definitions": [{{"count": 6, "photo": true, "photo_v": 17}}, {{"count": 3}}, {{"count": 5}}, {{"count": 4}}, {{"count": 1}}, {{"count": 2}}],
            "unit": {unit}{extra}}}"#
        ))
    }

    const FRESH_UNIT: &str = r#"{"n": 6, "face": 1, "fresh": false, "done": 0, "faces": [null, null, null, null, null, null]}"#;

    #[test]
    fn disk_gauge_and_core_rows() {
        let (text, pct) = sysmon::disk_space(Some(1.4), Some(30.0));
        assert_eq!(text, "28.6 / 30.0 GB · 남음 1.4 GB");
        assert!((pct - 28.6 / 30.0 * 100.0).abs() < 1e-9);
        assert_eq!(sysmon::disk_space(None, Some(30.0)), ("-".to_string(), 0.0));
        assert_eq!(sysmon::disk_space(Some(1.4), None), ("남음 1.4 GB".to_string(), 0.0));
        assert_eq!(mem_pct(&p(r#"{"sys": {"mem_used": 1000, "mem_total": 4000}}"#)), Some(25.0));
        assert_eq!(mem_pct(&p(r#"{"sys": {"mem_used": 1000}}"#)), None);
        assert_eq!(mem_pct(&p("{}")), None);
        let h = CpuHist { points: vec![(0.0, 46.0), (30000.0, 48.0)], at: Some(30000.0) };
        assert_eq!(temp_points(&h, 60000.0), vec![[0.0, 38.0 - 2.0 / 10.0 * 36.0], [60.0, 38.0 - 4.0 / 10.0 * 36.0]]);
        let wide = CpuHist { points: vec![(0.0, 40.0), (0.0, 70.0)], at: Some(0.0) };
        assert_eq!(temp_points(&wide, 0.0), vec![[120.0, 38.0 - 2.0 / 34.0 * 36.0], [120.0, 38.0 - 32.0 / 34.0 * 36.0]]);
        assert!(temp_points(&CpuHist::default(), 0.0).is_empty());
        assert_eq!(core_rows(&[53.0, 100.0]), vec![("코어 1".to_string(), "53%".to_string(), 53.0), ("코어 2".to_string(), "100%".to_string(), 100.0)]);
        let v = sys_view(&p(r#"{"sys": {"disk_free": 5.9, "disk_total": 30.0}}"#));
        assert_eq!(v.disk_space, "24.1 / 30.0 GB · 남음 5.9 GB");
        assert!((v.disk_bar - 24.1 / 30.0 * 100.0).abs() < 1e-9);
    }

    #[test]
    fn face_badge_names_only_the_face() {
        let unit = r#""unit": {"n": 6, "face": 2, "faces": [null, null, null, null, null, null]}"#;
        assert_eq!(face_badge(&p(&format!(r#"{{"mode": "capture", {unit}}}"#))), Some("2면".to_string()));
        let held = p(&format!(r#"{{"mode": "capture", "holding": true, "result": {{"id": "x", "face": 5, "faces": 6, "face_by": "auto"}}, {unit}}}"#));
        assert_eq!(face_badge(&held), Some("5면".to_string()), "결과가 떠 있으면 그 결과의 면만");
        assert_eq!(face_badge(&p(r#"{"mode": "capture", "unit": {"n": 1, "face": 1, "faces": [null]}}"#)), Some(String::new()), "면이 하나면 적지 않는다");
        assert_eq!(face_badge(&p(&format!(r#"{{"mode": "live", {unit}}}"#))), None, "실시간은 예전 딱지");
    }

    #[test]
    fn camera_dot_is_green_when_connected() {
        assert_eq!(camera_dot(&p(r#"{"camera_ok": true, "camera": "카메라 basler:15@1280x960 연결됨 (1280x960)"}"#)), (true, String::new()));
        assert_eq!(camera_dot(&p(r#"{"camera_ok": false, "camera": "카메라가 끊겼습니다. 다시 연결하는 중"}"#)), (false, "카메라가 끊겼습니다. 다시 연결하는 중".to_string()));
        assert_eq!(camera_dot(&p("{}")), (false, "-".to_string()));
        let on = p(r#"{"camera_ok": true, "camera": "카메라 basler:15@1280x960 연결됨 (1280x960)"}"#);
        assert_eq!(camera_label(&on, Some("Basler a2A2048-114ucBAS")), (true, "연결됨 · Basler a2A2048-114ucBAS".to_string()));
        assert_eq!(camera_label(&on, None), (true, "연결됨".to_string()));
        assert_eq!(camera_label(&on, Some("  ")), (true, "연결됨".to_string()));
        let off = p(r#"{"camera_ok": false, "camera": "카메라가 끊겼습니다. 다시 연결하는 중"}"#);
        assert_eq!(camera_label(&off, Some("Basler a2A2048-114ucBAS")), (false, "카메라가 끊겼습니다. 다시 연결하는 중".to_string()), "끊기면 이름 대신 까닭");
    }

    #[test]
    fn clean_screen_texts() {
        let idle = show_result(None);
        assert!(idle.state.is_some() && shown_state(&idle).is_none(), "대기 글은 그리지 않는다");
        let problem = set_state(true, "확인 필요", "카메라가 끊겼습니다");
        assert_eq!(shown_state(&problem), problem.state.as_ref(), "문제 글은 그린다");
        let auto = p(r#"{"mode": "capture", "can_control": true, "holding": false, "settings": {"auto_face": true}, "unit": {"n": 6, "face": 2, "auto": true, "faces": [null, null, null, null, null, null]}}"#);
        assert_eq!(controls(&auto, false).capture_text, "사진 찍기");
        assert_eq!((FACE_DELETE_TEXT, UNIT_CLEAR_TEXT), ("나사 지우기 (Del)", "다시 찍기"));
        assert_eq!(done_least("검사한 면 6 / 6면 · 끝남"), "6 / 6면 · 끝남");
    }

    #[test]
    fn face_delete_picks_the_held_face_or_the_lit_face() {
        let faces = r#"[null, {"face": 2, "id": "20241018-1_A_f2"}, null, null, {"face": 5, "id": "20241018-2_A_f5"}, null]"#;
        let st = |face: i64, extra: &str| p(&format!(r#"{{"mode": "capture", "can_control": true, "holding": false, "unit": {{"n": 6, "face": {face}, "faces": {faces}}}{extra}}}"#));
        let d = face_delete(&st(5, "")).unwrap();
        assert_eq!((d.id.as_str(), d.done.as_str()), ("20241018-2_A_f5", "5면 기록을 지웠습니다. 다시 찍으세요"));
        assert!(d.ask.starts_with("5면 기록을 지울까요?"));
        assert_eq!(face_delete(&st(2, "")).unwrap().id, "20241018-1_A_f2");
        assert_eq!(face_delete(&st(1, "")), None, "기록이 없는 면");
        assert_eq!(face_delete(&st(9, "")), None);
        let held = r#", "holding": true, "result": {"id": "20241018-1_A_f2", "face": 2}"#;
        assert_eq!(face_delete(&p(&format!(r#"{{"mode": "capture", "can_control": true, "unit": {{"n": 6, "face": 5, "faces": {faces}}}{held}}}"#))).unwrap().id, "20241018-1_A_f2");
        let lost = r#", "holding": true, "result": {"id": "20241018-9_A_f2", "face": 2}"#;
        assert_eq!(face_delete(&p(&format!(r#"{{"mode": "capture", "can_control": true, "unit": {{"n": 6, "face": 5, "faces": {faces}}}{lost}}}"#))), None);
        assert_eq!(face_delete(&p(&format!(r#"{{"mode": "capture", "can_control": false, "unit": {{"n": 6, "face": 5, "faces": {faces}}}}}"#))), None);
        let one = p(r#"{"mode": "capture", "can_control": true, "unit": {"n": 1, "face": 1, "faces": [{"face": 1, "id": "20241018-3_B"}]}}"#);
        assert!(face_delete(&one).unwrap().ask.starts_with("이 부품의 기록을 지울까요?"));
        assert_eq!(face_delete(&p("{}")), None);
    }

    #[test]
    fn screw_row_shows_an_estimated_angle_like_any_other() {
        let st = six(
            r#"{"n": 6, "face": 1, "fresh": false, "done": 1, "faces": [
                {"id": "a", "expected": 2, "screws": [{"n": 1, "status": "ok", "deg": 24, "conf": 0.8, "est": true}, {"n": 2, "status": "ok", "deg": 24, "conf": 0.8}]},
                null, null, null, null, null]}"#,
            "",
        );
        let angles: Vec<Angle> = screws_view(&st, None).rows.into_iter().filter_map(|r| if let Row::Screw { angle, .. } = r { Some(angle) } else { None }).collect();
        assert_eq!(angles, vec![Angle::Deg("+24°".into()), Angle::Deg("+24°".into())]);
    }

    #[test]
    fn screw_rows_without_lines_have_an_empty_angle_cell() {
        let st = six(
            r#"{"n": 6, "face": 1, "fresh": false, "done": 1, "faces": [
                {"id": "a", "expected": 2, "screws": [{"n": 1, "status": "", "conf": 0.8}, {"n": 2, "status": "missing"}]}, null, null, null, null, null]}"#,
            r#", "settings": {"recognize": "screw"}"#,
        );
        let v = screws_view(&st, None);
        assert_eq!(v.rows.iter().filter_map(angle_cell).collect::<Vec<_>>(), ["", "못 찾음"]);
        assert!(!crate::recognize::angle_head(crate::recognize::lines_on(&st), v.rows.iter().filter_map(angle_cell)));
        assert_eq!(tip_without_angle("각도는 시계 방향이 +"), "");
        assert_eq!(tip_without_angle("각도는 시계 방향이 + · 신뢰도 하한 0.2"), "신뢰도 하한 0.2");
        assert_eq!(tip_without_angle("다른 글"), "다른 글");
    }

    #[test]
    fn angle_time_row_follows_the_setting_and_the_last_inspection() {
        assert!(shows_angle_time(&p("{}")));
        assert!(shows_angle_time(&p(r#"{"times": [{"ms": 3, "angle_ms": 0}]}"#)));
        assert!(!shows_angle_time(&p(r#"{"settings": {"recognize": "screw"}}"#)));
        assert!(!shows_angle_time(&p(r#"{"settings": {"recognize": "screw"}, "times": [{"ms": 3, "angle_ms": 120}, {"ms": 3, "angle_ms": 0}]}"#)));
        assert!(shows_angle_time(&p(r#"{"settings": {"recognize": "screw"}, "times": [{"ms": 3, "angle_ms": 0}, {"ms": 3, "angle_ms": 120}]}"#)), "막 바꿨다: 앞 검사의 시간");
    }

    #[test]
    fn face_ask_reads_the_capture_reply() {
        let a = face_ask(&p(r#"{"ask_face": {"face": 1, "best": 5}}"#)).unwrap();
        assert_eq!(a.yes.as_deref(), Some("5면으로 기록"));
        assert!(a.text.starts_with("1면이 아닌 것 같습니다. 사진은 5면으로 보입니다."));
        let b = face_ask(&p(r#"{"ask_face": {"face": 1, "best": null}}"#)).unwrap();
        assert_eq!((b.yes.clone(), b.picks.clone()), (None, vec![]));
        assert!(b.text.starts_with("어느 면인지 알아보지 못해 기록하지 않았습니다."));
        let c = face_ask(&p(r#"{"ask_face": {"face": 3, "best": null, "choices": [5, 3]}}"#)).unwrap();
        assert_eq!(c, FaceAsk { text: "면 선택".into(), yes: None, picks: vec![5, 3] });
        assert_eq!(pick_buttons(&c.picks), (vec!["5면".to_string(), "3면".to_string()], "닫기"));
        let d = face_ask(&p(r#"{"ask_face": {"face": 2, "best": null, "choices": [0, 7, "2", 2.0, true, null, 3, 3]}}"#)).unwrap();
        assert_eq!(d.picks, vec![3]);
        let e = face_ask(&p(r#"{"ask_face": {"face": 2, "best": null, "choices": []}}"#)).unwrap();
        assert!(e.text.starts_with("어느 면인지 알아보지 못해") && e.picks.is_empty());
        let f = face_ask(&p(r#"{"ask_face": {"face": 1, "best": 5, "choices": [5]}}"#)).unwrap();
        assert_eq!((f.yes.as_deref(), f.picks.len()), (Some("5면으로 기록"), 0));
        assert_eq!(pick_action(4), Action::new("/api/capture/pick", p(r#"{"face": 4}"#)));
        for other in [r#"{"id": "x"}"#, r#"{"error": "검사 중입니다"}"#, r#"{"ask_face": null}"#, "{}"] {
            assert_eq!(face_ask(&p(other)), None, "{other}");
        }
    }

    #[test]
    fn top_texts() {
        let st = six(FRESH_UNIT, "");
        assert_eq!(top_product(&st), "PART-01 Part 01");
        assert_eq!(top_product(&p(r#"{"product": {"code": "", "name": ""}}"#)), "-", "코드가 비면 \"-\" 이고 뒤 빈칸은 trim");
        assert_eq!(top_product(&p(r#"{"product": null}"#)), "-");
        assert_eq!(top_product(&p(r#"{"product": {"name": "N"}}"#)), "- N");
        assert_eq!(top_camera(&st), "사진 폴더 1/6: cam_01.jpg");
        assert_eq!(top_camera(&p("{}")), "-");
        assert_eq!(clock_text(7, 5, 9), "07:05:09");
    }

    #[test]
    fn badge_shows_result_face_then_next_face() {
        let st = six(FRESH_UNIT, "");
        assert_eq!(badge(&st), "사진 찍기 · 1면");
        let held = six(r#"{"n": 6, "face": 5, "done": 1, "faces": [null, null, null, {"found": 4}, null, null]}"#, r#", "holding": true, "result": {"face": 4, "face_by": "auto"}"#);
        assert_eq!(badge(&held), "사진 찍기 · 4면 (자동)", "고정한 결과의 면");
        let one = p(r#"{"mode": "capture", "unit": {"n": 1, "face": 1, "faces": [null]}}"#);
        assert_eq!(badge(&one), "사진 찍기", "면 하나면 면 글을 쓰지 않는다");
        let live = p(r#"{"mode": "live", "auto": {"on": true, "armed": false}, "settings": {"save_images": false}, "unit": {"n": 1, "faces": [null]}}"#);
        assert_eq!(badge(&live), "실시간 · 자동 저장 켜짐 (글 기록만) (이 부품은 저장함)");
    }

    #[test]
    fn cam_info_line_shows_basler_fields_only_for_basler() {
        use crate::camera::{CamInfo, CamStats};
        let full = CamInfo {
            focus: Some(412.4),
            brightness: Some(127.6),
            fps: Some(29.96),
            basler: true,
            stats: CamStats { exposure_ms: Some(8.25), gain_db: Some(0.0), temp_c: Some(41.5) },
        };
        assert_eq!(cam_info_text(&full), "초점 412 · 밝기 128 · 노출 8.2 ms · 게인 0.0 dB · 온도 41.5°C · 초당 30.0장");
        let blank = CamInfo { basler: true, fps: Some(0.0), ..CamInfo::default() };
        assert_eq!(cam_info_text(&blank), "초점 - · 밝기 - · 노출 - · 게인 - · 온도 - · 초당 0.0장");
        let usb = CamInfo { basler: false, ..full };
        assert_eq!(cam_info_text(&usb), "초점 412 · 밝기 128 · 초당 30.0장");
        let folder = CamInfo { fps: None, ..usb };
        assert_eq!(cam_info_text(&folder), "초점 412 · 밝기 128");
        assert_eq!(cam_info_text(&CamInfo { focus: Some(f64::NAN), ..folder }), "초점 - · 밝기 128");
        for t in [cam_info_text(&full), cam_info_text(&blank)] {
            assert!(!t.contains('\u{2014}') && !t.contains('\u{2013}'), "긴 줄표를 쓰지 않는다: {t}");
        }
    }

    #[test]
    fn cam_overlay_only_on_the_live_camera_picture() {
        assert!(cam_overlay_on(&p(r#"{"camera_ok": true, "holding": false}"#)));
        assert!(cam_overlay_on(&p(r#"{"mode": "live", "camera_ok": true}"#)), "실시간도 카메라 칸이다");
        assert!(!cam_overlay_on(&p(r#"{"camera_ok": false, "holding": false}"#)), "카메라 화면 없음");
        assert!(!cam_overlay_on(&p(r#"{"camera_ok": true, "holding": true}"#)), "고정한 결과 사진");
        assert!(!cam_overlay_on(&p(r#"{"camera_ok": false, "holding": true}"#)));
    }

    #[test]
    fn picture_flags() {
        assert!(no_picture(&p(r#"{"camera_ok": false, "holding": false}"#)));
        assert!(!no_picture(&p(r#"{"camera_ok": false, "holding": true}"#)), "고정한 결과는 카메라가 없어도 보인다");
        assert!(!no_picture(&p(r#"{"camera_ok": true}"#)));
        assert!(holding(&p(r#"{"holding": true}"#)));
    }

    #[test]
    fn auto_note_only_for_a_new_id_after_the_first_state() {
        let st = p(r#"{"auto": {"last": {"id": "a", "time": "10:00:01", "score": 70, "photo_saved": false}}}"#);
        let (seen, text) = auto_note(&AutoSeen::NotYet, &st);
        assert_eq!(text, None, "처음 받은 상태에서는 보이지 않는다");
        let (seen2, text2) = auto_note(&seen, &st);
        assert_eq!(text2, None, "같은 id");
        let st2 = p(r#"{"auto": {"last": {"id": "b", "time": "10:00:05", "score": null}}}"#);
        let (_, text3) = auto_note(&seen2, &st2);
        assert_eq!(text3.as_deref(), Some("자동 저장 10:00:05 · 스코어 -"));
        let (_, t4) = auto_note(&seen2, &p(r#"{"auto": {"last": {"id": "c", "photo_saved": false, "score": 0}}}"#));
        assert_eq!(t4.as_deref(), Some("자동 저장 (글 기록만)  · 스코어 0"), "time 이 없으면 빈 글 (빈칸 둘)");
        let (s5, t5) = auto_note(&seen2, &p(r#"{"auto": {"last": null}}"#));
        assert_eq!((s5.clone(), t5), (AutoSeen::Seen(None), None));
        let (_, t6) = auto_note(&s5, &st);
        assert!(t6.is_some(), "null 다음의 새 id 는 보인다");
        let (s7, _) = auto_note(&s5, &p(r#"{"auto": {"last": {"time": "x"}}}"#));
        assert_eq!(s7, AutoSeen::NotYet, "id 가 없으면 undefined: 아직 못 본 것과 같다");
        assert_eq!(auto_note(&s7, &st).1, None);
    }

    #[test]
    fn want_of_rules() {
        let f = p(r#"{"expected": 4}"#);
        assert_eq!(want_of(Some(&f), Some(6.0)), Some(4.0), "검사한 면은 그 검사가 쓴 수");
        let f0 = p(r#"{"expected": 0}"#);
        assert_eq!(want_of(Some(&f0), Some(6.0)), None, "검사한 뒤에 정의를 적은 면은 다시 검사할 때까지 없음");
        assert_eq!(want_of(Some(&f0), Some(0.0)), Some(0.0));
        assert_eq!(want_of(None, Some(2.0)), Some(2.0));
        assert_eq!(want_of(None, None), None);
        assert_eq!(want_of(Some(&Py::Null), Some(3.0)), Some(3.0), "null 면은 검사하지 않은 면");
    }

    #[test]
    fn faces_row_texts_and_classes() {
        let faces = p(r#"[{"found": 5, "expected": 6}, {"found": 5, "expected": 3}, null, {"found": 4, "expected": 0}, null, null]"#);
        let counts = [Some(6.0), Some(3.0), Some(5.0), Some(4.0), Some(0.0), None];
        let row = faces_row(faces.as_list().unwrap(), Some(&p("5")), true, false, Some(&counts), false);
        assert_eq!(row.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["5 / 6", "5 / 3", "빠짐", "4", "빠짐", "빠짐"]);
        assert!(row[2].small && row[2].gap && row[2].none);
        assert!(row[4].on && !row[0].on);
        assert_eq!(row[3].tip, "4면 · 찾은 나사 4 · 정의의 나사 수 4개는 이 면을 다시 검사하면 비교합니다");
        assert_eq!(row[0].tip, "1면 · 찾은 나사 5 / 나사 수 6 · 다음 검사는 새 부품의 1면");
        assert_eq!(row[2].tip, "3면 · 검사하지 않음");
        let row2 = faces_row(faces.as_list().unwrap(), Some(&p("3")), false, true, Some(&counts), true);
        assert_eq!(row2[2].text, "- / 5");
        assert_eq!(row2[4].text, "-");
        assert_eq!(row2[5].text, "-");
        assert!(row2[2].disabled && !row2[0].disabled, "lock 이면 결과 없는 면만 잠긴다");
        assert_eq!(row2[2].tip, "3면 · 나사 수 5");
        let empty = p("[null, null]");
        let row3 = faces_row(empty.as_list().unwrap(), Some(&p("1")), true, false, None, true);
        assert_eq!(row3[1].text, "-");
        assert_eq!(row3[0].tip, "1면 · 다음 검사는 새 부품 (면은 사진을 보고 고름)");
    }

    #[test]
    fn unit_view_done_texts() {
        let st = six(r#"{"n": 6, "face": 1, "fresh": true, "done": 4, "auto": false, "faces": [{"found": 5}, {"found": 5}, null, {"found": 4}, null, {"found": 4}]}"#, "");
        let u = unit_view(&st).unwrap();
        assert_eq!(u.done, "검사한 면 4 / 6면 · 끝남 · 3, 5면 빠짐");
        assert_eq!(u.done_short, "검사한 면 4 / 6면 · 끝남");
        assert!(u.title.starts_with("끝남: 다음 검사는 새 부품의 1면이 됩니다. 3, 5면은"));
        assert!(u.new_enabled && !u.read_only);
        assert_eq!(unit_view(&p(r#"{"unit": {"n": 1, "faces": [null]}}"#)), None, "면 하나는 숨김");
        assert_eq!(unit_view(&p(r#"{"unit": {"n": 6, "faces": "x"}}"#)), None, "faces 가 목록이 아니면 칸이 없는 것과 같다");
        let start = unit_view(&six(FRESH_UNIT, "")).unwrap();
        assert_eq!(start.done, "검사한 면 0 / 6면");
        assert_eq!(start.title, "");
        assert_eq!(start.faces[0].text, "- / 6");
        assert!(start.faces[0].on);
    }

    #[test]
    fn miss_and_face_texts() {
        assert_eq!(miss_text(&p(r#"{"missing": 1, "screws": [{"status": "missing"}]}"#)), "못 찾음 1");
        assert_eq!(miss_text(&p(r#"{"missing": 3, "screws": [{"status": "ok"}]}"#)), "못 찾은 나사 3");
        assert_eq!(miss_text(&p(r#"{"missing": 2}"#)), "못 찾음 2", "screws 가 없으면 missing 값으로");
        assert_eq!(miss_text(&p(r#"{"missing": 0}"#)), "");
        assert_eq!(face_text(&p(r#"{"face": 3, "face_by": "order"}"#)), "면을 알아보지 못해 순서대로 3면");
        assert_eq!(face_text(&p(r#"{"face": 4, "face_by": "chosen"}"#)), "4면 (고른 면)");
        assert_eq!(face_text(&p(r#"{"face": 5, "face_by": "picked"}"#)), "5면 (선택)");
        assert_eq!(face_text(&p(r#"{"face": 4}"#)), "4면");
    }

    #[test]
    fn show_result_numbers() {
        let r = p(r#"{"found": 4, "expected": 4, "score": 71, "read": 3, "unread": 1, "max_angle": 14, "score_min": 55, "faces": 6, "face": 4,
                     "score_basis": "나사 수 4개 기준, 못 찾은 나사는 0점", "missing": 0, "ignored": 1, "hint": "안내"}"#);
        let v = show_result(Some(&r));
        assert_eq!(v.found, "4 / 4");
        assert_eq!(v.score, "71");
        assert_eq!(v.score_bar, 71.0);
        assert_eq!(v.basis, "4면 결과 · 스코어 계산 · 나사 수 4개 기준, 못 찾은 나사는 0점");
        assert_eq!(v.max_angle, "14°");
        assert_eq!(v.extra, "나사 자리 밖 1");
        assert_eq!(shown_extra(&v.extra), "");
        assert_eq!(shown_extra("못 찾음 2 · 나사 자리 밖 3"), "못 찾음 2");
        assert_eq!(shown_extra("못 찾음 2"), "못 찾음 2");
        assert_eq!(v.hint, "안내");
        assert_eq!(v.state, None);
        assert!(!v.nores);
        let none = p(r#"{"found": 7, "expected": 0, "score": null, "read": null, "max_angle": null, "faces": 1, "face": 1}"#);
        let v2 = show_result(Some(&none));
        assert_eq!((v2.found.as_str(), v2.score.as_str(), v2.read.as_str(), v2.max_angle.as_str(), v2.basis.as_str()), ("7", "-", "-", "-", ""));
        assert_eq!(v2.score_bar, 0.0);
        assert_eq!(show_result(Some(&p(r#"{"score": 150}"#))).score_bar, 100.0, "막대는 100 에서 자른다");
        let wait = show_result(None);
        assert_eq!(wait.state, Some(("대기".into(), "사진 찍기 버튼을 누르세요".into())));
        assert!(wait.nores && wait.off);
    }

    #[test]
    fn result_view_problem_first() {
        let nocam = p(r#"{"mode": "capture", "holding": false, "camera_ok": false, "camera": "카메라를 열 수 없습니다: 9 (2초 뒤 다시 시도)", "result": {"score": 1}}"#);
        let (v, res) = result_view(&nocam);
        assert_eq!(v.state, Some(("확인 필요".into(), "카메라를 열 수 없습니다: 9 (2초 뒤 다시 시도)".into())));
        assert!(!v.off && res.is_none());
        let model = p(r#"{"mode": "capture", "model_error": "없음", "camera_ok": true}"#);
        assert_eq!(result_view(&model).0.state.unwrap().1, "모델 오류: 없음");
        let held = p(r#"{"mode": "capture", "holding": true, "camera_ok": false, "camera": "x", "result": {"score": 5, "found": 1}}"#);
        assert_eq!(result_view(&held).0.score, "5", "고정 중이면 문제가 있어도 결과");
        let stale = p(r#"{"mode": "live", "stale": true, "camera_ok": true, "error": ""}"#);
        assert_eq!(result_view(&stale).0.state.unwrap().1, "실시간 결과가 멈췄습니다");
        let idle = p(r#"{"mode": "capture", "holding": false, "camera_ok": true, "error": "", "result": {"score": 5}}"#);
        assert_eq!(result_view(&idle).0.state.unwrap().0, "대기", "고정을 풀면 결과는 보이지 않는다");
    }

    #[test]
    fn pane_state_hides_only_the_camera_reason() {
        let drawn = |text: &str| {
            let st = p(text);
            let rv = result_view(&st).0;
            (pane_state(&rv, &st).map(|s| s.1.clone()), shown_state(&rv).map(|s| s.1.clone()))
        };
        assert_eq!(drawn(r#"{"mode": "capture", "holding": false, "camera_ok": false, "camera": "카메라를 다시 켜는 중입니다"}"#), (None, Some("카메라를 다시 켜는 중입니다".into())));
        let model = Some("모델 오류: 없음".to_string());
        assert_eq!(drawn(r#"{"mode": "capture", "model_error": "없음", "camera_ok": true}"#), (model.clone(), model.clone()));
        assert_eq!(drawn(r#"{"mode": "capture", "model_error": "없음", "camera_ok": false, "camera": "끊김"}"#), (model.clone(), model), "둘 다면 모델 오류");
        let error = Some("검사 오류".to_string());
        assert_eq!(drawn(r#"{"mode": "capture", "camera_ok": true, "error": "검사 오류"}"#), (error.clone(), error));
        assert_eq!(drawn(r#"{"mode": "capture", "camera_ok": true, "error": ""}"#), (None, None), "대기 글은 전처럼 없다");
    }

    #[test]
    fn alert_joins_and_skips_duplicates() {
        let st = p(r#"{"mode": "capture", "holding": true, "warning": "설정 경고.", "error": "검사 오류: x",
                      "storage": {"warning": " 저장 한도가 찼습니다. "}, "result": {"save_error": "저장 한도가 차서 이 검사의 사진은 저장하지 않았습니다"}}"#);
        assert_eq!(alert_text(&st).unwrap(), "설정 경고. · 검사 오류: x · 저장 한도가 찼습니다.");
        let st2 = p(r#"{"mode": "capture", "holding": true, "warning": "앞. 저장 한도가 찼습니다.", "storage": {"warning": "저장 한도가 찼습니다."}, "result": {"save_error": "디스크 오류"}}"#);
        assert_eq!(alert_text(&st2).unwrap(), "앞. 저장 한도가 찼습니다. · 디스크 오류", "경고에 이미 있으면 다시 적지 않는다");
        assert_eq!(alert_text(&p(r#"{"mode": "capture", "warning": "", "error": ""}"#)), None);
        let stale = p(r#"{"mode": "live", "stale": true, "error": "검사 오류"}"#);
        assert_eq!(alert_text(&stale), None, "실시간이 멈췄으면 오류는 결과 칸에 이미 나온다");
        let released = p(r#"{"mode": "capture", "holding": false, "result": {"save_error": "옛 오류"}}"#);
        assert_eq!(alert_text(&released), None, "보이지 않는 결과의 글은 남기지 않는다");
    }

    #[test]
    fn screws_rows_for_a_unit() {
        let st = six(
            r#"{"n": 6, "face": 5, "fresh": false, "done": 2, "faces": [
                {"id": "a", "expected": 6, "screws": [{"n": 1, "status": "partial", "conf": 0.9}, {"n": 2, "status": "ok", "deg": 30, "conf": 0.8}], "crops": {"k": 11, "n": 2}},
                null, null,
                {"id": "b", "expected": 4, "screws": [{"n": 1, "status": "ok", "deg": -20, "conf": 0.625}, {"n": 2, "status": "missing", "conf": 0.9}], "crops": {"k": 12, "n": 2}},
                null, null]}"#,
            r#", "holding": true, "result": {"id": "b", "product": "PART-01", "face": 4, "faces": 6, "expected": 4,
                "screws": [{"n": 1, "status": "ok", "deg": -20, "conf": 0.625}, {"n": 2, "status": "missing", "conf": 0.9}], "crops": {"k": 13, "n": 2}}"#,
        );
        let (_, res) = result_view(&st);
        let l = screws_view(&st, res);
        let h = l.head.unwrap();
        assert_eq!(h.sum, "나사 3 / 21개 · 2 / 6면", "1면 2개 + 4면 1개 (못 찾은 줄은 세지 않는다). 합계는 정의 6+3+5+4+1+2");
        assert_eq!(h.note, "");
        assert_eq!(l.key, "4:b");
        assert_eq!(l.rows.len(), 3);
        assert_eq!(
            l.rows[0],
            Row::Screw { photo: Some(("/api/crops.jpg?k=13".into(), 0, 2)), name: "4면-1".into(), angle: Angle::Deg("-20°".into()), conf: Some(63), now: true, dim: false },
            "보이는 결과는 자기 타일로. 0.625*100 은 62.5 → Math.round 63"
        );
        assert_eq!(l.rows[1], Row::Screw { photo: Some(("/api/crops.jpg?k=13".into(), 1, 2)), name: "4면-2".into(), angle: Angle::Status("못 찾음".into()), conf: None, now: true, dim: true });
        assert_eq!(l.rows[2], Row::Note { tag: "4면".into(), text: "못 찾은 나사 2개".into(), now: true });
    }

    #[test]
    fn screws_rows_in_preview_follow_the_selected_face() {
        let unit = |face: u32| {
            format!(
                r#"{{"n": 6, "face": {face}, "fresh": false, "done": 2, "faces": [
                {{"id": "a", "expected": 6, "screws": [{{"n": 1, "status": "partial", "conf": 0.9}}, {{"n": 2, "status": "ok", "deg": 30, "conf": 0.8}}], "crops": {{"k": 11, "n": 2}}}},
                null, null,
                {{"id": "b", "expected": 4, "screws": [{{"n": 1, "status": "ok", "deg": -20, "conf": 0.625}}], "crops": {{"k": 12, "n": 1}}}},
                null, null]}}"#
            )
        };
        let l = screws_view(&six(&unit(1), ""), None);
        assert_eq!(l.head.as_ref().unwrap().sum, "나사 3 / 21개 · 2 / 6면");
        assert_eq!(l.rows.len(), 3);
        assert!(matches!(&l.rows[0], Row::Screw { name, photo: Some((url, 0, 2)), now: false, .. } if name == "1면-1" && url == "/api/crops.jpg?k=11"));
        assert_eq!(l.rows[2], Row::Note { tag: "1면".into(), text: "못 찾은 나사 4개".into(), now: false });
        let l = screws_view(&six(&unit(4), ""), None);
        assert!(matches!(&l.rows[..], [Row::Screw { name, .. }, Row::Note { tag, .. }] if name == "4면-1" && tag == "4면"));
        let l = screws_view(&six(&unit(5), ""), None);
        assert_eq!(l.head.unwrap().sum, "나사 3 / 21개 · 2 / 6면");
        assert!(l.rows.is_empty());
    }

    #[test]
    fn screws_preview_other_product_and_empty() {
        let st = six(FRESH_UNIT, r#", "holding": true, "result": {"product": "OTHER", "face": 2, "faces": 6, "expected": 3, "basis": "번호 순서", "screws": [{"n": 1, "status": "none", "conf": 0.5}], "crops": {"k": 9, "n": 2}}"#);
        let (_, res) = result_view(&st);
        let l = screws_view(&st, res);
        let h = l.head.unwrap();
        assert_eq!(h.sum, "나사 1 / 3개", "다른 부품의 결과: 그 결과만, 면 수 없이");
        assert_eq!(h.note, "미리보기", "id 가 없는 결과");
        assert_eq!(h.tip, "각도는 시계 방향이 + · 번호 순서");
        assert_eq!(l.key, "");
        assert!(matches!(&l.rows[0], Row::Screw { photo: None, name, .. } if name == "2면-1"), "타일 칸 수가 나사 수와 다르면 사진 없이");
        assert_eq!(l.rows[1], Row::Note { tag: "2면".into(), text: "못 찾은 나사 2개".into(), now: false });
        let empty = screws_view(&six(FRESH_UNIT, ""), None);
        assert_eq!(empty.head, None);
        assert!(empty.rows.is_empty());
        let one = p(r#"{"product": {"code": "P"}, "unit": {"n": 1, "faces": [{"id": "x", "expected": 0, "screws": []}]}}"#);
        let l1 = screws_view(&one, None);
        assert_eq!(l1.head.unwrap().sum, "나사 0개");
        assert_eq!(l1.rows, vec![Row::Note { tag: String::new(), text: "찾은 나사 없음".into(), now: false }]);
    }

    #[test]
    fn screws_name_without_faces_and_status_fallback() {
        let st = p(r#"{"product": {"code": "P"}, "mode": "capture", "holding": true, "unit": {"n": 1, "faces": [null]},
                      "result": {"id": "r", "product": "P", "face": 1, "faces": 1, "screws": [{"n": 3, "status": "weird"}, {"n": 4}]}}"#);
        let (_, res) = result_view(&st);
        let l = screws_view(&st, res);
        assert_eq!(l.key, "1:r", "면 하나 부품은 늘 1면 자리");
        assert!(matches!(&l.rows[0], Row::Screw { name, angle: Angle::Status(s), conf: None, .. } if name == "3번" && s == "weird"));
        assert!(matches!(&l.rows[1], Row::Screw { angle: Angle::Status(s), .. } if s.is_empty()), "상태가 없으면 빈 글");
    }

    #[test]
    fn controls_texts() {
        let st = six(FRESH_UNIT, "");
        assert_eq!(controls(&st, false).capture_text, "사진 찍기");
        let auto = six(r#"{"n": 6, "face": 1, "fresh": false, "done": 0, "auto": true, "chosen": false, "faces": [null, null, null, null, null, null]}"#, "");
        assert_eq!(controls(&auto, false).capture_text, "사진 찍기");
        let chosen = six(r#"{"n": 6, "face": 4, "fresh": false, "done": 0, "auto": true, "chosen": true, "faces": [null, null, null, null, null, null]}"#, "");
        assert_eq!(controls(&chosen, false).capture_text, "사진 찍기");
        let fresh = six(r#"{"n": 6, "face": 1, "fresh": true, "done": 6, "faces": [null, null, null, null, null, null]}"#, "");
        assert_eq!(controls(&fresh, false).capture_text, "사진 찍기");
        let fresh_auto = six(r#"{"n": 6, "face": 1, "fresh": true, "auto": true, "faces": [null, null, null, null, null, null]}"#, "");
        assert_eq!(controls(&fresh_auto, false).capture_text, "사진 찍기");
        let c = controls(&st, true);
        assert!(!c.capture_enabled, "찍는 중에는 잠근다");
        let held = six(FRESH_UNIT, r#", "holding": true, "result": {"id": "r"}"#);
        let ch = controls(&held, false);
        assert_eq!((ch.capture_text.as_str(), ch.capture_enabled), (CONFIRM_TEXT, true));
        assert_eq!((CONFIRM_TEXT, CANCEL_TEXT), ("확정 (Space)", "취소 (Esc)"));
        let view = p(r#"{"mode": "live", "can_control": false, "unit": {"n": 1, "faces": [null]}}"#);
        let cv = controls(&view, false);
        assert_eq!(cv.capture_text, "사진 찍기");
        assert!(cv.view_only && !cv.capture_enabled && !cv.back_to_capture);
        assert!(controls(&p(r#"{"mode": "live", "can_control": true}"#), false).back_to_capture);
        assert!(!controls(&p(r#"{"mode": "capture", "can_control": true, "busy": true}"#), false).capture_enabled);
    }

    #[test]
    fn controls_split_confirm_and_cancel_only_while_a_result_is_held() {
        let cancel = |c: &Controls| (c.cancel_text.clone(), c.cancel_enabled);
        let two = (Some("취소 (Esc)".to_string()), true);
        let one = (None, false);
        let idle = six(FRESH_UNIT, "");
        let c = controls(&idle, false);
        assert_eq!((c.capture_text.as_str(), c.capture_enabled, cancel(&c)), ("사진 찍기", true, one.clone()));
        let c = controls(&idle, true);
        assert_eq!((c.capture_text.as_str(), c.capture_enabled, cancel(&c)), ("사진 찍기", false, one.clone()));
        let released = six(FRESH_UNIT, r#", "result": {"id": "r"}"#);
        assert_eq!(cancel(&controls(&released, false)), one);
        let held = six(FRESH_UNIT, r#", "holding": true, "result": {"id": "20241024-1_A", "face": 1, "faces": 6}"#);
        let c = controls(&held, false);
        assert_eq!((c.capture_text.as_str(), c.capture_enabled, cancel(&c)), ("확정 (Space)", true, two.clone()));
        assert!(!c.view_only && !c.back_to_capture);
        for unsaved in [r#", "holding": true, "result": {"face": 1, "faces": 6}"#, r#", "holding": true, "result": {"id": "", "face": 1}"#, r#", "holding": true"#] {
            let st = six(FRESH_UNIT, unsaved);
            let c = controls(&st, false);
            assert_eq!((c.capture_text.as_str(), c.capture_enabled, cancel(&c)), ("확정 (Space)", true, two.clone()), "{unsaved}");
            assert_eq!(cancel_action(&st), release_action(&st).map(|a| (a, None)), "{unsaved}: 취소 = 고정 풀기");
        }
        let c = controls(&held, true);
        assert_eq!((c.capture_enabled, cancel(&c)), (false, (two.0.clone(), false)), "찍는 중");
        let busy = six(FRESH_UNIT, r#", "holding": true, "busy": true, "result": {"id": "20241024-1_A"}"#);
        let c = controls(&busy, false);
        assert_eq!((c.capture_text.as_str(), c.capture_enabled, cancel(&c)), ("확정 (Space)", false, (two.0.clone(), false)), "검사 중");
        let view = p(r#"{"mode": "capture", "can_control": false, "holding": true, "result": {"id": "20241024-1_A"}}"#);
        let c = controls(&view, false);
        assert_eq!((c.capture_text.as_str(), c.capture_enabled, cancel(&c), c.view_only), ("확정 (Space)", false, one.clone(), true));
        assert_eq!(cancel_action(&view), None);
        let live = p(r#"{"mode": "live", "can_control": true, "holding": true, "result": {"id": "20241024-1_A"}}"#);
        let c = controls(&live, false);
        assert_eq!((c.capture_text.as_str(), c.capture_enabled, cancel(&c), c.back_to_capture), ("사진 찍기", false, one.clone(), true));
        let live_view = p(r#"{"mode": "live", "can_control": false, "holding": true}"#);
        assert_eq!(cancel(&controls(&live_view, false)), one);
        for st in [&idle, &released, &held, &busy, &view, &live, &live_view] {
            for capturing in [false, true] {
                let c = controls(st, capturing);
                assert!(c.cancel_text.is_none() || c.capture_text == CONFIRM_TEXT);
                assert!(!c.cancel_enabled || (c.cancel_text.is_some() && c.capture_enabled));
            }
        }
    }

    #[test]
    fn photo_big_caption_and_address() {
        let st = p(r#"{"product": {"code": "PART-01"}, "definitions": [
            {"photo": "PART-01_1.jpg", "photo_v": 7, "count": 6, "created": "2026-01-02T03:04:05"},
            {"count": 3},
            null,
            {"photo": "x.jpg", "count": null, "created": ""},
            {"photo": "y.jpg", "count": 0, "created": "2026-01-02 TT"}]}"#);
        let big = photo_big(&st, 1).unwrap();
        assert_eq!(big.caption, "PART-01 1면 면 사진 · 나사 수 6개 · 2026-01-02 03:04:05 등록");
        assert_eq!(big.url, photo_url(Some(&p(r#""PART-01""#)), 1, &p(r#"{"photo_v": 7}"#)), "작은 그림과 같은 주소");
        assert_eq!(photo_big(&st, 2), None);
        assert_eq!(photo_big(&st, 3), None);
        assert_eq!(photo_big(&st, 0), None);
        assert_eq!(photo_big(&st, 6), None);
        assert_eq!(photo_big(&st, usize::MAX), None);
        assert_eq!(photo_big(&st, 4).unwrap().caption, "PART-01 4면 면 사진");
        assert_eq!(photo_big(&st, 5).unwrap().caption, "PART-01 5면 면 사진 · 나사 수 0개 · 2026-01-02  T 등록");
        let one = p(r#"{"product": {"code": "A"}, "definitions": [{"photo": "a.jpg"}]}"#);
        assert_eq!(photo_big(&one, 1).unwrap().caption, "A 면 사진");
        let bare = p(r#"{"definitions": [{"photo": "a.jpg"}]}"#);
        assert_eq!(photo_big(&bare, 1).unwrap().caption, " 면 사진");
        assert_eq!(photo_big(&p("{}"), 1), None);
        assert_eq!(photo_big(&Py::Null, 1), None);
    }

    #[test]
    fn product_texts() {
        let st = p(r#"{"product": {"code": "PART-01", "name": "Part 01", "note": "sample"}, "settings": {"pen": "흰색"},
            "model": "screw-800x608-fp16.rknn", "backend": "rknn(NPU)", "today": {"count": 3},
            "definitions": [{"count": 7, "photo": true, "photo_v": 1767323045000}, null, {"count": 5, "photo": false}]}"#);
        let v = product_view(&st);
        assert_eq!(v.spots, "12개 (7 · - · 5)");
        assert_eq!(v.model, "screw-800x608-fp16 · rknn(NPU)");
        assert_eq!(v.model_full, "screw-800x608-fp16.rknn · rknn(NPU)");
        assert_eq!(v.pen, "흰색 펜");
        assert_eq!(v.today, "3번");
        assert_eq!(v.thumbs, vec![(1, "/api/define/photo?product=PART-01&face=1&v=1767323045000".to_string())]);
        let bare = product_view(&p(r#"{"model_error": "파일 없음", "today": {"count": 0}, "settings": {"use_reference": false}}"#));
        assert_eq!((bare.code.as_str(), bare.spots.as_str(), bare.model.as_str(), bare.pen.as_str(), bare.today.as_str()), ("-", "정의 없음", "오류: 파일 없음", "-", "0번"));
        assert_eq!(strip_model_ext("a.ONNX"), "a");
        assert_eq!(strip_model_ext("a.rknn.bak"), "a.rknn.bak");
        assert_eq!(strip_model_ext("한글.rknn"), "한글");
        let one = product_view(&p(r#"{"definitions": [{"count": 4}], "settings": {"use_reference": false}}"#));
        assert_eq!(one.spots, "4개", "면 하나면 괄호 없이");
        assert_eq!(one.spots_tip, "부품 정의의 나사 수 합계 4개 · 나사 자리로 번호 고정 안 함");
        assert_eq!(photo_url(Some(&p("\"A B\"")), 2, &p(r#"{"photo_v": null}"#)), "/api/define/photo?product=A%20B&face=2&v=");
    }

    #[test]
    fn sys_texts() {
        let st = p(r#"{"sys": {"cpu": 53.5, "cores": [53.0, 147.5], "mem_used": 2800, "mem_total": 4000, "temp": 45.2, "disk_free": 5.9, "disk_total": 30.0, "npu": null},
                      "storage": {"used_mb": 0.5, "limit_mb": 3072}}"#);
        let v = sys_view(&st);
        assert_eq!(v.cpu, ("54".into(), "%"), "toFixed(0): 53.5 → 54");
        assert_eq!(v.cores, vec![53.0, 100.0]);
        assert_eq!(v.mem, "2.7 / 3.9 GB");
        assert!((v.mem_bar - 70.0).abs() < 1e-9);
        assert_eq!(v.temp, "45.2 °C");
        assert_eq!(v.npu, None);
        assert_eq!(v.storage, "0.5 MB / 3.0 GB");
        assert_eq!(v.disk, "5.9 GB (전체 30.0 GB)");
        let none = sys_view(&p("{}"));
        assert_eq!(none.cpu, ("-".into(), ""));
        assert_eq!(none.cores, vec![0.0; 4]);
        assert_eq!((none.mem.as_str(), none.temp.as_str(), none.storage.as_str(), none.disk.as_str()), ("-", "-", "-", "-"));
        let nolimit = sys_view(&p(r#"{"sys": {"npu": 37}, "storage": {"used_mb": 120, "limit_mb": 0}}"#));
        assert_eq!(nolimit.storage, "120 MB / 한도 없음");
        assert_eq!(nolimit.storage_bar, 0.0);
        assert_eq!(nolimit.npu.as_deref(), Some("37 %"));
    }

    #[test]
    fn cpu_history_keeps_sixty_seconds() {
        let h = cpu_hist_push(&CpuHist::default(), 1000.0, Some(10.0));
        assert_eq!(h.at, Some(1000.0));
        assert_eq!(cpu_hist_push(&CpuHist::default(), 0.0, Some(7.0)).points, vec![(0.0, 7.0)], "처음 값은 창을 연 순간에도 더한다");
        let h = cpu_hist_push(&h, 1500.0, Some(20.0));
        assert_eq!(h.points.len(), 1, "0.9초가 지나기 전에는 더하지 않는다");
        let h = cpu_hist_push(&h, 1900.0, Some(30.0));
        assert_eq!(h.points, vec![(1000.0, 10.0), (1900.0, 30.0)]);
        let h = cpu_hist_push(&h, 61000.0, None);
        assert_eq!(h.points.len(), 2, "딱 60초 된 것은 남는다 (> 60000 만 버린다)");
        let h = cpu_hist_push(&h, 61000.5, None);
        assert_eq!(h.points, vec![(1900.0, 30.0)], "60초 넘은 것은 버린다");
        let pts = cpu_points(&h, 61900.0);
        assert_eq!(pts, vec![[0.0, 38.0 - 30.0 * 0.36]]);
        assert_eq!(cpu_points(&CpuHist { points: vec![(0.0, 150.0)], at: Some(0.0) }, 0.0), vec![[120.0, 2.0]], "100 % 넘으면 자른다");
        assert_eq!(cpu_hist_push(&CpuHist::default(), 5.0, Some(f64::NAN)).points.len(), 0);
    }

    #[test]
    fn times_texts_and_bars() {
        let st = p(r#"{"mode": "capture", "times": [{"ms": 240, "angle_ms": 110}, {"ms": "190", "angle_ms": null}, null]}"#);
        let t = times_view(&st);
        assert_eq!(t.totals, vec![350.0, 190.0, 0.0]);
        assert_eq!((t.all.as_str(), t.det.as_str()), ("-", "-"), "마지막이 null 이면 \"-\"");
        assert_eq!(t.caption, "최근 3번 · 최대 350 ms");
        let empty = times_view(&p(r#"{"mode": "capture", "times": []}"#));
        assert_eq!((empty.all.as_str(), empty.caption.as_str()), ("-", "최근 30번"));
        let old = times_view(&p(r#"{"mode": "live", "ms": 200, "result": {"angle_ms": 50}}"#));
        assert_eq!((old.all.as_str(), old.det.as_str(), old.ang.as_str()), ("250", "200 ms", "50 ms"));
        assert_eq!(old.caption, "최근 30번 · 초당 약 4.0장");
        assert!(old.totals.is_empty());
        let bars = time_bars(&[100.0, 50.0, 0.0]);
        assert_eq!(bars[0], TimeBar { x: 108.5, y: 3.0, w: 3.0, h: 36.0, last: false });
        assert_eq!(bars[1].h, 18.0);
        assert_eq!(bars[2], TimeBar { x: 116.5, y: 38.5, w: 3.0, h: 0.5, last: true }, "0 도 0.5 높이");
        assert_eq!(time_bars(&[0.5])[0].h, 18.0, "가장 긴 것이 1 보다 작으면 1 에 맞춘다");
        assert!(time_bars(&[]).is_empty());
    }

    #[test]
    fn ci_texts() {
        assert_eq!(ci_view(&p(r#"{"ci": "/ci?v=1", "sys": {"uptime": 3700}}"#)), (Some("/ci?v=1".into()), "켜진 지 1시간 1분".into()));
        assert_eq!(ci_view(&p(r#"{"ci": "http://x/ci", "sys": null}"#)), (None, String::new()));
        assert_eq!(ci_view(&p(r#"{"ci": 5, "sys": {"uptime": 16}}"#)).1, "켜진 지 16초");
    }

    #[test]
    fn capture_and_face_actions() {
        let st = six(FRESH_UNIT, "");
        assert_eq!(capture_action(&st, false), Some(Action::bare("/api/capture")));
        assert_eq!(capture_action(&st, true), None);
        assert_eq!(capture_action(&p(r#"{"mode": "live", "can_control": true}"#), false), None);
        assert_eq!(capture_action(&p(r#"{"mode": "capture", "can_control": false}"#), false), None);
        assert_eq!(face_action(&st, 1.0), None, "자동이 아니면 이미 다음 면");
        let (a, msg) = face_action(&st, 4.0).unwrap();
        assert_eq!((a.path.as_str(), crate::store::dumps(&a.body), msg.as_str()), ("/api/face", r#"{"face": 4}"#.to_string(), ""));
        assert_eq!(face_action(&st, 7.0), None);
        assert_eq!(face_action(&st, 0.0), None);
        assert_eq!(step_face(&st, -1), None, "1면에서 멈춘다");
        assert_eq!(step_face(&st, 1).unwrap().0.body, Py::Dict(crate::pydict![("face", 2i64)]));
        let chosen = six(r#"{"n": 6, "face": 4, "fresh": false, "done": 1, "auto": true, "chosen": true, "faces": [null, null, null, null, null, null]}"#, "");
        let (a2, m2) = face_action(&chosen, 4.0).unwrap();
        assert_eq!(crate::store::dumps(&a2.body), r#"{"face": 4, "release": true}"#);
        assert_eq!(m2, "고른 면을 풀었습니다. 다음 사진은 면을 자동으로 고릅니다");
        assert_eq!(face_action(&chosen, 2.0).unwrap().1, "다음 사진은 2면으로 기록합니다. 같은 칸을 다시 누르면 풉니다");
        let fresh = six(r#"{"n": 6, "face": 1, "fresh": true, "done": 6, "faces": [null, null, null, null, null, null]}"#, "");
        assert!(face_action(&fresh, 1.0).is_some(), "끝남이면 같은 면도 다시 고른다");
        assert_eq!(release_action(&st), Some(Action::bare("/api/release")));
        assert_eq!(release_action(&p("{}")), None);
    }

    #[test]
    fn new_unit_asks_only_for_an_open_unit() {
        let open = six(r#"{"n": 6, "face": 4, "fresh": false, "done": 3, "faces": [null, null, null, null, null, null]}"#, "");
        assert_eq!(
            new_unit(&open),
            Some(NewUnit::Ask("지금 부품은 6면 가운데 3면을 검사했습니다. 여기서 닫고 새 부품을 1면부터 시작할까요? 저장된 기록과 사진은 그대로 남습니다.".into()))
        );
        let auto = six(r#"{"n": 6, "face": 4, "fresh": false, "done": 3, "auto": true, "faces": [null, null, null, null, null, null]}"#, "");
        assert!(matches!(new_unit(&auto), Some(NewUnit::Ask(t)) if t.contains("새 부품을 시작할까요")));
        assert_eq!(new_unit(&six(FRESH_UNIT, "")), Some(NewUnit::Go));
        assert_eq!(new_unit(&p(r#"{"can_control": true, "unit": {"n": 1, "faces": [null]}}"#)), None);
        assert_eq!(new_unit_msg(&open), "새 부품을 시작합니다. 1면부터 검사하세요");
        assert_eq!(new_unit_msg(&auto), "새 부품을 시작합니다. 찍은 사진으로 면을 고릅니다");
    }

    #[test]
    fn capture_reply_messages() {
        assert_eq!(capture_msg(&p(r#"{"error": "검사 중입니다"}"#)), "검사 중입니다");
        assert_eq!(capture_msg(&p(r#"{"save_error": "저장 한도"}"#)), "저장 한도");
        assert_eq!(capture_msg(&p(r#"{"score": 1}"#)), "");
        let done = six(r#"{"n": 6, "face": 1, "fresh": true, "done": 4, "faces": [{"a": 1}, {"a": 1}, null, {"a": 1}, null, {"a": 1}]}"#, "");
        assert_eq!(after_capture_msg(&p("{}"), &done).as_deref(), Some("3, 5면을 검사하지 않고 끝났습니다. 그 면 칸을 누르고 검사하면 이 부품에 들어갑니다"));
        assert_eq!(after_capture_msg(&p(r#"{"save_error": "x"}"#), &done), None);
        assert_eq!(after_capture_msg(&p("{}"), &six(FRESH_UNIT, "")), None);
        assert_eq!(reply_error(&p(r#"{"error": ""}"#)), None);
    }

    #[test]
    fn after_capture_waits_for_the_state_that_shows_the_capture() {
        let before = six(r#"{"n": 6, "face": 6, "fresh": false, "done": 3, "faces": [{"a": 1}, {"a": 1}, null, {"a": 1}, null, null]}"#, r#", "result": {"id": "a1"}"#);
        let after = six(r#"{"n": 6, "face": 1, "fresh": true, "done": 4, "faces": [{"a": 1}, {"a": 1}, null, {"a": 1}, null, {"a": 1}]}"#, r#", "result": {"id": "b2"}"#);
        let a0 = AfterCapture { reply: p(r#"{"id": "b2", "score": 5}"#), frames: 0 };
        let AfterStep::Wait(a1) = after_capture_step(&a0, &before) else { panic!("앞 상태로 끝내면 안 된다") };
        assert_eq!(a1.frames, 1);
        let AfterStep::Wait(a2) = after_capture_step(&a1, &before) else { panic!("id 가 다르면 기다린다") };
        assert_eq!(
            after_capture_step(&a2, &after),
            AfterStep::Done(Some("3, 5면을 검사하지 않고 끝났습니다. 그 면 칸을 누르고 검사하면 이 부품에 들어갑니다".into()))
        );
        assert!(matches!(after_capture_step(&a0, &after), AfterStep::Done(Some(_))));
        let num = AfterCapture { reply: p(r#"{"id": 1}"#), frames: 1 };
        assert!(matches!(after_capture_step(&num, &six(FRESH_UNIT, r#", "result": {"id": "1"}"#)), AfterStep::Wait(_)));
    }

    #[test]
    fn after_capture_gives_up_waiting_and_uses_the_state_then() {
        let open = six(r#"{"n": 6, "face": 2, "fresh": false, "done": 1, "faces": [{"a": 1}, null, null, null, null, null]}"#, r#", "result": {"id": "a1"}"#);
        let late = AfterCapture { reply: p(r#"{"id": "zz"}"#), frames: AFTER_CAPTURE_WAIT };
        assert_eq!(after_capture_step(&late, &open), AfterStep::Done(None), "기다림이 끝나면 그때 상태로 (열린 부품이라 알릴 것 없음)");
        let early = AfterCapture { frames: AFTER_CAPTURE_WAIT - 1, ..late };
        assert!(matches!(after_capture_step(&early, &open), AfterStep::Wait(AfterCapture { frames: AFTER_CAPTURE_WAIT, .. })));
        let no_id = AfterCapture { reply: p(r#"{"save_error": "기록을 저장하지 못했습니다"}"#), frames: 0 };
        let AfterStep::Wait(n1) = after_capture_step(&no_id, &open) else { panic!() };
        assert_eq!(after_capture_step(&n1, &open), AfterStep::Done(None));
        let null_id = AfterCapture { reply: p(r#"{"id": null}"#), frames: 1 };
        assert_eq!(after_capture_step(&null_id, &open), AfterStep::Done(None));
    }
}
