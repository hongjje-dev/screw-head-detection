//! 저장된 기록을 목록의 줄과 자세한 글로 바꾼다.

use super::js::{self, cell, is_null, is_num, is_str, list, num, same, text, truthy, val};
use crate::store::Py;

pub const PAGE: usize = 200;
pub const CROP_MAX: usize = 120;
pub const LIST_TIP: &str = "각도는 시계 방향이 +";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Normal,
    Error,
    None,
}

impl Mark {
    pub const ALL: [Mark; 3] = [Mark::Normal, Mark::Error, Mark::None];

    pub fn key(self) -> &'static str {
        match self {
            Mark::Normal => "normal",
            Mark::Error => "error",
            Mark::None => "none",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mark::Normal => "정상",
            Mark::Error => "오류",
            Mark::None => "미정",
        }
    }

    pub fn from_key(k: &str) -> Option<Mark> {
        Mark::ALL.into_iter().find(|m| m.key() == k)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Only(Mark),
}

impl Filter {
    pub const BUTTONS: [Filter; 4] = [Filter::All, Filter::Only(Mark::None), Filter::Only(Mark::Normal), Filter::Only(Mark::Error)];

    pub fn name(self) -> &'static str {
        match self {
            Filter::All => "전체",
            Filter::Only(m) => m.name(),
        }
    }
}

pub fn mark_of(r: &Py) -> Mark {
    Mark::from_key(&text(r.at("mark"))).unwrap_or(Mark::None)
}

pub fn id_of(r: &Py) -> String {
    text(r.at("id"))
}

pub fn in_product(r: &Py, product: &str) -> bool {
    product.is_empty() || is_str(r.at("product"), product)
}

pub fn in_list(r: &Py, filter: Filter, product: &str) -> bool {
    in_product(r, product) && matches_filter(r, filter)
}

fn matches_filter(r: &Py, filter: Filter) -> bool {
    match filter {
        Filter::All => true,
        Filter::Only(m) => mark_of(r) == m,
    }
}

pub fn shown_items<'a>(items: &'a [Py], filter: Filter, product: &str, sel: Option<&str>) -> Vec<&'a Py> {
    items.iter().filter(|r| in_product(r, product) && (matches_filter(r, filter) || sel.is_some_and(|s| is_str(r.at("id"), s)))).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    pub none: usize,
    pub normal: usize,
    pub error: usize,
}

impl Counts {
    pub fn of(self, f: Filter) -> usize {
        match f {
            Filter::All => self.all,
            Filter::Only(Mark::None) => self.none,
            Filter::Only(Mark::Normal) => self.normal,
            Filter::Only(Mark::Error) => self.error,
        }
    }
}

pub fn counts(items: &[Py], product: &str) -> Counts {
    items.iter().filter(|r| in_product(r, product)).fold(Counts::default(), |c, r| match mark_of(r) {
        Mark::None => Counts { all: c.all + 1, none: c.none + 1, ..c },
        Mark::Normal => Counts { all: c.all + 1, normal: c.normal + 1, ..c },
        Mark::Error => Counts { all: c.all + 1, error: c.error + 1, ..c },
    })
}

pub fn file_name(r: &Py) -> String {
    if matches!(r.at("photo_saved"), Py::Bool(false)) {
        String::new()
    } else if truthy(r.at("image")) {
        text(r.at("image")).rsplit('/').next().unwrap_or("").to_string()
    } else if truthy(r.at("id")) {
        format!("{}.jpg", text(r.at("id")))
    } else {
        String::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecRow {
    pub id: String,
    pub mark: Mark,
    pub cells: [String; 10],
    pub gone: bool,
    pub sel: bool,
}

pub const HEADS: [&str; 10] = ["표시", "시각", "부품", "면", "스코어", "찾은 나사", "각도 읽음", "가장 큰 각도", "검사 방법", "파일 이름"];
pub const RIGHT: [usize; 5] = [3, 4, 5, 6, 7];

pub fn rec_row(r: &Py, sel: Option<&str>) -> RecRow {
    let m = mark_of(r);
    let found = if truthy(r.at("expected")) { Py::Str(format!("{} / {}", val(r.at("found")), text(r.at("expected")))) } else { r.at("found").clone() };
    let angle = if is_null(r.at("max_angle")) { "-".to_string() } else { format!("{}°", text(r.at("max_angle"))) };
    let id = id_of(r);
    RecRow {
        sel: sel == Some(id.as_str()),
        id,
        mark: m,
        cells: [
            m.name().to_string(),
            cell(r.at("time")),
            cell(r.at("product")),
            cell(r.at("face")),
            cell(r.at("score")),
            cell(&found),
            cell(r.at("read")),
            angle,
            cell(r.at("source")),
            cell(&Py::Str(file_name(r))),
        ],
        gone: !truthy(r.at("has_image")),
    }
}

pub fn list_note(error: &str, busy: bool, items: usize, shown: usize) -> String {
    if !error.is_empty() {
        error.to_string()
    } else if busy {
        "불러오는 중...".into()
    } else if items == 0 {
        "저장된 기록이 없습니다".into()
    } else if shown == 0 {
        "고른 조건에 맞는 기록이 없습니다".into()
    } else {
        String::new()
    }
}

pub fn page_limit(shown: usize, sel_at: Option<usize>) -> usize {
    match sel_at {
        Some(at) if at >= shown => (at + 1).div_ceil(PAGE) * PAGE,
        _ => shown,
    }
}

pub fn more_text(limit: usize, n: usize) -> Option<String> {
    (n > limit).then(|| format!("{} / {n}건", limit.min(n)))
}

pub fn date_options(days: &[Py]) -> Vec<(String, String)> {
    if days.is_empty() {
        return vec![(String::new(), "기록 없음".into())];
    }
    days.iter().map(|d| (text(d.at("date")), format!("{} ({}건)", text(d.at("date")), text(d.at("count"))))).collect()
}

pub fn pick_date(days: &[Py], cur: Option<&str>) -> Option<String> {
    match cur {
        Some(c) if days.iter().any(|d| is_str(d.at("date"), c)) => Some(c.to_string()),
        _ => days.first().map(|d| text(d.at("date"))),
    }
}

pub fn select_index(opts: &[(String, String)], value: &str) -> usize {
    opts.iter().position(|(v, _)| v == value).unwrap_or(0)
}

pub fn storage_line(sto: &Py) -> String {
    if is_num(sto.at("used_mb")).is_none() {
        return String::new();
    }
    let limit = if truthy(sto.at("limit_mb")) { js::fmt_mb(sto.at("limit_mb")) } else { "한도 없음".into() };
    let images = if is_null(sto.at("images")) { String::new() } else { format!(" · 사진 {}장", text(sto.at("images"))) };
    format!("저장 공간 {} / {limit}{images}", js::fmt_mb(sto.at("used_mb")))
}

pub fn photos_line(sto: &Py) -> String {
    if is_num(sto.at("used_mb")).is_none() {
        return String::new();
    }
    let images = if is_null(sto.at("images")) { String::new() } else { format!("사진 {}장 · ", text(sto.at("images"))) };
    format!("{images}{}", js::fmt_mb(sto.at("used_mb")))
}

pub fn product_options(products: &Py) -> Option<Vec<(String, String)>> {
    let l = list(products);
    (l.len() >= 2).then(|| std::iter::once((String::new(), "모든 부품".to_string())).chain(l.iter().map(|p| (text(p.at("code")), code_name(p)))).collect())
}

pub fn code_name(p: &Py) -> String {
    let name = if truthy(p.at("name")) { text(p.at("name")) } else { String::new() };
    format!("{} {name}", text(p.at("code"))).trim().to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub struct DetailImage {
    pub src: String,
    pub gone: String,
    pub cap: String,
}

pub fn detail_image(r: &Py, orig: bool) -> DetailImage {
    let pick = |k: &str| truthy(r.at(k)).then(|| text(r.at(k)));
    let src = if !truthy(r.at("has_image")) {
        String::new()
    } else if orig {
        pick("image").unwrap_or_default()
    } else {
        pick("view").or_else(|| pick("image")).unwrap_or_default()
    };
    if src.is_empty() {
        let gone = if matches!(r.at("photo_saved"), Py::Bool(false)) { "사진을 저장하지 않은 기록입니다" } else { "사진 파일이 없습니다. 기록은 남아 있습니다" };
        return DetailImage { src, gone: gone.into(), cap: String::new() };
    }
    let cap = if orig { "원본 사진 · 누르면 결과 그림" } else { "결과 그림 · 누르면 원본 사진" };
    DetailImage { src, gone: String::new(), cap: cap.into() }
}

pub const IMAGE_FAILED: &str = "사진을 불러오지 못했습니다. 사진 파일이 없거나 연결이 끊겼습니다";

fn face_by(v: &Py) -> Option<&'static str> {
    match v.as_str() {
        Some("auto") => Some("자동"),
        Some("chosen") => Some("고른 면"),
        Some("picked") => Some(crate::gui::inspect::view::PICKED_NAME),
        _ => None,
    }
}

pub fn miss_text(r: &Py) -> String {
    if !truthy(r.at("missing")) {
        return String::new();
    }
    let rows = match r.at("screws").as_list() {
        Some(l) => l.iter().any(|s| is_str(s.at("status"), "missing")),
        None => true,
    };
    let n = text(r.at("missing"));
    if rows { format!("못 찾음 {n}") } else { format!("못 찾은 나사 {n}") }
}

pub fn unit_of_record<'a>(r: &Py, units: &'a Py) -> Option<&'a Py> {
    if !truthy(r.at("unit")) {
        return None;
    }
    let u = units.as_dict()?.get(&text(r.at("unit")))?;
    u.at("faces").as_list().map(|_| u)
}

fn nth<'a>(items: &'a [Py], k: &Py) -> Option<&'a Py> {
    let i = num(k) - 1.0;
    (i.fract() == 0.0 && i >= 0.0 && (i as usize) < items.len()).then(|| &items[i as usize])
}

#[derive(Clone, Debug, PartialEq)]
pub struct KvRow {
    pub key: String,
    pub val: String,
    pub mono: bool,
}

fn kv(key: &str, val: String, mono: bool) -> KvRow {
    KvRow { key: key.into(), val, mono }
}

pub fn kv_rows(r: &Py, date: Option<&str>, products: &Py, units: &Py) -> Vec<KvRow> {
    let p = list(products).iter().find(|x| same(x.at("code"), r.at("product")));
    let or_dash = |k: &str| if truthy(r.at(k)) { text(r.at(k)) } else { "-".into() };
    let basis = if truthy(r.at("score_basis")) {
        text(r.at("score_basis"))
    } else if truthy(r.at("expected")) {
        format!("나사 자리 {}곳 기준, 못 찾은 자리는 0점", text(r.at("expected")))
    } else {
        "나사 인식 신뢰도 평균".into()
    };
    let faces = unit_of_record(r, units).map(|u| list(u.at("faces"))).unwrap_or(&[]);
    let last = if is_null(r.at("face")) { None } else { nth(faces, r.at("face")) };
    let newer = last.is_some_and(|l| truthy(l) && !same(l.at("id"), r.at("id")));
    let product = if truthy(r.at("product")) {
        let name = p.filter(|p| truthy(p.at("name"))).map(|p| format!(" {}", text(p.at("name")))).unwrap_or_default();
        format!("{}{name}", text(r.at("product")))
    } else {
        "-".into()
    };
    let face = if is_null(r.at("face")) {
        "-".into()
    } else {
        let how = if !(num(r.at("faces")) > 1.0) {
            String::new()
        } else if is_str(r.at("face_by"), "order") {
            " · 면을 알아보지 못해 순서대로".into()
        } else {
            face_by(r.at("face_by")).map(|t| format!(" · {t}")).unwrap_or_default()
        };
        format!("{} / {}{how}{}", text(r.at("face")), val(r.at("faces")), if newer { " · 이 면을 뒤에 다시 검사한 기록이 있습니다" } else { "" })
    };
    let score = if is_null(r.at("score")) {
        "-".into()
    } else {
        let min = if is_null(r.at("score_min")) { String::new() } else { format!(" · 가장 낮은 신뢰도 {}", text(r.at("score_min"))) };
        format!("{} · {basis}{min}", text(r.at("score")))
    };
    let found = if truthy(r.at("expected")) { format!("{} / {}", val(r.at("found")), text(r.at("expected"))) } else { val(r.at("found")) };
    let found = if truthy(r.at("missing")) { format!("{found} · {}", miss_text(r)) } else { found };
    let unread = if truthy(r.at("unread")) { format!(" · 못 읽음 {}", text(r.at("unread"))) } else { String::new() };
    let max = if is_null(r.at("max_angle")) { String::new() } else { format!(" · 가장 큰 각도 {}°", text(r.at("max_angle"))) };
    let ms = if is_null(r.at("ms")) {
        "-".into()
    } else {
        let a = if is_null(r.at("angle_ms")) { String::new() } else { format!(" + 각도 {} ms", text(r.at("angle_ms"))) };
        format!("인식 {} ms{a}", text(r.at("ms")))
    };
    let name = file_name(r);
    let time = format!("{} {}", date.unwrap_or(""), if truthy(r.at("time")) { text(r.at("time")) } else { String::new() });
    let mut rows = vec![
        kv("시각", time.trim().to_string(), false),
        kv("부품", product, false),
        kv("면", face, false),
        kv("스코어", score, false),
        kv("찾은 나사", found, false),
        kv("각도", format!("읽음 {}{unread}{max}", val(r.at("read"))), false),
        kv("처리 시간", ms, false),
        kv("검사 방법", or_dash("source"), false),
        kv("인식 모델", or_dash("model"), false),
        kv("펜", or_dash("pen"), false),
        kv("파일 이름", if name.is_empty() { "-".into() } else { name }, true),
    ];
    if crate::recognize::no_lines(r) {
        rows.retain(|k| k.key != "각도" && k.key != "펜");
    }
    if truthy(r.at("file")) {
        rows.push(kv("올린 파일", text(r.at("file")), true));
    }
    if truthy(r.at("marked_at")) {
        rows.push(kv("표시한 때", text(r.at("marked_at")).replacen('T', " ", 1), false));
    }
    rows
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceCell {
    pub k: usize,
    pub label: String,
    pub text: String,
    pub small: bool,
    pub on: bool,
    pub none: bool,
    pub gap: bool,
    pub disabled: bool,
    pub tip: String,
}

fn want_of(f: &Py, count: Option<f64>) -> Option<Py> {
    if truthy(f) {
        if num(f.at("expected")) > 0.0 {
            Some(f.at("expected").clone())
        } else if count == Some(0.0) {
            Some(Py::Int(0))
        } else {
            None
        }
    } else {
        count.map(Py::Float)
    }
}

pub fn faces_row(faces: &[Py], on: f64, fresh: bool, lock: bool, counts: Option<&[Option<f64>]>, auto: bool) -> Vec<FaceCell> {
    let some = faces.iter().any(truthy);
    faces
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let k = i + 1;
            let count = counts.and_then(|c| c.get(i).copied().flatten());
            let want = want_of(f, count).filter(truthy);
            let has = truthy(f);
            let gap = !has && fresh && some;
            let w = want.as_ref().map(text);
            let txt = if has {
                format!("{}{}", val(f.at("found")), w.as_ref().map(|w| format!(" / {w}")).unwrap_or_default())
            } else if gap {
                "빠짐".into()
            } else {
                w.as_ref().map(|w| format!("- / {w}")).unwrap_or_else(|| "-".into())
            };
            let later = match count {
                Some(c) if has && want.is_none() && c > 0.0 => format!(" · 정의의 나사 수 {}개는 이 면을 다시 검사하면 비교합니다", js::number(c)),
                _ => String::new(),
            };
            let tip = if has {
                format!(" · 찾은 나사 {}{}{later}", val(f.at("found")), w.as_ref().map(|w| format!(" / 나사 수 {w}")).unwrap_or_default())
            } else if gap {
                " · 검사하지 않음".into()
            } else {
                w.as_ref().map(|w| format!(" · 나사 수 {w}")).unwrap_or_default()
            };
            let next = match (fresh && k == 1, auto) {
                (false, _) => "",
                (true, true) => " · 다음 검사는 새 부품 (면은 사진을 보고 고름)",
                (true, false) => " · 다음 검사는 새 부품의 1면",
            };
            FaceCell { k, label: format!("{k}면"), text: txt, small: gap, on: k as f64 == on, none: !has, gap, disabled: lock && !has, tip: format!("{k}면{tip}{next}") }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct DetailUnit {
    pub done: String,
    pub title: String,
    pub faces: Vec<FaceCell>,
}

pub fn detail_unit(r: &Py, units: &Py) -> Option<DetailUnit> {
    let u = unit_of_record(r, units)?;
    let faces = list(u.at("faces"));
    if faces.len() <= 1 {
        return None;
    }
    let last = if is_null(r.at("face")) { None } else { nth(faces, r.at("face")) };
    let older = last.is_some_and(|l| truthy(l) && !same(l.at("id"), r.at("id")));
    let done = if is_null(u.at("done")) { faces.iter().filter(|f| truthy(f)).count().to_string() } else { text(u.at("done")) };
    let face = text(r.at("face"));
    let tail = if older { format!("{face}면은 뒤에 다시 검사함") } else { "칸을 누르면 그 면의 기록".into() };
    let title = if older {
        format!("이 기록은 {face}면을 다시 검사하기 전의 기록입니다. 면 줄은 면마다 가장 새 기록을 보여 줍니다. {face}면 칸을 누르면 가장 새 기록으로 갑니다")
    } else {
        String::new()
    };
    let on = if older { 0.0 } else { is_num(r.at("face")).unwrap_or(f64::NAN) };
    Some(DetailUnit { done: format!("검사한 면 {done} / {}면 · {tail}", faces.len()), title, faces: faces_row(faces, on, false, true, None, false) })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub k: usize,
    pub screws: Vec<Py>,
    pub url: String,
    pub cells: usize,
    pub lacking: usize,
    pub now: bool,
    pub empty: String,
}

pub fn record_group(k: usize, x: &Py, now: bool, date: Option<&str>) -> Group {
    let screws = list(x.at("screws")).to_vec();
    let old = screws.is_empty() && num(x.at("found")) > 0.0;
    let url = match date {
        Some(d) if !screws.is_empty() && truthy(x.at("has_image")) && !d.is_empty() => format!("/api/records/crops?date={}&id={}", js::uri(d), js::uri(&text(x.at("id")))),
        _ => String::new(),
    };
    let expected = num(x.at("expected"));
    let lacking = if !old && expected > 0.0 { (expected - screws.len() as f64).max(0.0) as usize } else { 0 };
    Group { k, cells: screws.len().min(CROP_MAX), screws, url, lacking, now, empty: if old { "나사마다의 값이 없는 기록".into() } else { String::new() } }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrewList {
    pub groups: Vec<Group>,
    pub want: Option<f64>,
    pub faces: usize,
    pub done: usize,
    pub note: String,
    pub tip: String,
}

pub fn record_list(r: &Py, items: &[Py], units: &Py, date: Option<&str>) -> ScrewList {
    let mut l = ScrewList { groups: vec![], want: None, faces: 1, done: 0, note: String::new(), tip: LIST_TIP.into() };
    let faces = unit_of_record(r, units).map(|u| list(u.at("faces"))).unwrap_or(&[]);
    let fr = num(r.at("face"));
    if faces.len() < 2 || !(fr >= 1.0 && fr <= faces.len() as f64) {
        l.groups.push(record_group(0, r, false, date));
        l.want = (num(r.at("expected")) > 0.0).then(|| num(r.at("expected")));
        return l;
    }
    let at = is_num(r.at("face"));
    let rows: Vec<Option<&Py>> = faces
        .iter()
        .enumerate()
        .map(|(i, f)| if at == Some((i + 1) as f64) { Some(r) } else if truthy(f) { items.iter().find(|x| same(x.at("id"), f.at("id"))) } else { None })
        .collect();
    l.groups = rows.iter().enumerate().filter_map(|(i, x)| x.map(|x| record_group(i + 1, x, at == Some((i + 1) as f64), date))).collect();
    l.faces = faces.len();
    l.done = l.groups.len();
    l.want = rows.iter().all(|x| x.is_some_and(|x| num(x.at("expected")) > 0.0)).then(|| rows.iter().flatten().map(|x| num(x.at("expected"))).sum());
    l
}

pub fn list_head(l: &ScrewList) -> String {
    let found: usize = l.groups.iter().map(|g| g.screws.iter().filter(|s| !is_str(s.at("status"), "missing")).count()).sum();
    let want = l.want.map(|w| format!(" / {}", js::number(w))).unwrap_or_default();
    let faces = if l.faces > 1 { format!(" · {} / {}면", l.done, l.faces) } else { String::new() };
    format!("나사 {found}{want}개{faces}")
}

pub fn status_text(s: &Py) -> String {
    match s.as_str() {
        Some("ok") => "선 읽음".into(),
        Some("none") => "선 없음".into(),
        Some("partial") => "각도 못 읽음".into(),
        Some("unclear") => "선 불명".into(),
        Some("missing") => "못 찾음".into(),
        _ if is_null(s) => String::new(),
        _ => text(s),
    }
}

pub fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListRow {
    Screw {
        name: String,
        angle: Option<String>,
        status: String,
        conf: Option<i64>,
        dim: bool,
        now: bool,
        photo: Option<(String, usize, usize)>,
    },
    Note { tag: String, note: String, now: bool },
}

pub fn list_rows(l: &ScrewList) -> Vec<ListRow> {
    l.groups
        .iter()
        .flat_map(|g| {
            let tag = if g.k > 0 { format!("{}면", g.k) } else { String::new() };
            let rows = g.screws.iter().enumerate().map(move |(i, s)| {
                let gone = is_str(s.at("status"), "missing");
                let conf = if gone { None } else { is_num(s.at("conf")).map(|c| js_round(c * 100.0).clamp(0.0, 100.0) as i64) };
                let angle = is_str(s.at("status"), "ok").then(|| format!("{}{}°", if num(s.at("deg")) > 0.0 { "+" } else { "" }, text(s.at("deg"))));
                let name = if g.k > 0 { format!("{}면-{}", g.k, text(s.at("n"))) } else { format!("{}번", text(s.at("n"))) };
                let photo = (!g.url.is_empty() && i < g.cells).then(|| (g.url.clone(), i, g.cells));
                ListRow::Screw { name, angle, status: status_text(s.at("status")), conf, dim: gone, now: g.now, photo }
            });
            let note = if g.lacking > 0 {
                format!("못 찾은 나사 {}개", g.lacking)
            } else if !g.screws.is_empty() {
                String::new()
            } else if !g.empty.is_empty() {
                g.empty.clone()
            } else {
                "찾은 나사 없음".into()
            };
            let tail = (!note.is_empty()).then(|| ListRow::Note { tag, note, now: g.now });
            rows.collect::<Vec<_>>().into_iter().chain(tail)
        })
        .collect()
}

pub fn move_sel(rows: &[String], sel: Option<&str>, d: i64) -> Option<String> {
    if rows.is_empty() {
        return None;
    }
    let at = sel.and_then(|s| rows.iter().position(|r| r == s));
    let i = match at {
        None => 0,
        Some(a) => (a as i64 + d).clamp(0, rows.len() as i64 - 1) as usize,
    };
    Some(rows[i].clone())
}

pub fn next_after(list: &[String], id: &str) -> Option<String> {
    let at = list.iter().position(|x| x == id)?;
    list.get(at + 1).or(if at > 0 { list.get(at - 1) } else { None }).cloned()
}

pub fn delete_list_question(date: &str, filter: Filter, product: &str, items: &[&Py]) -> String {
    let c = counts(&items.iter().map(|r| (*r).clone()).collect::<Vec<_>>(), "");
    let what = format!("{date} · {}{}", filter.name(), if product.is_empty() { String::new() } else { format!(" · 부품 {product}") });
    format!("{what}\n기록 {}건 (정상 {}건, 오류 {}건, 미정 {}건)\n\n기록과 사진을 모두 지웁니다. 되돌릴 수 없습니다. 지울까요?", items.len(), c.normal, c.error, c.none)
}

pub const DELETE_ONE_TEXT: &str = "이 기록 삭제 (Del)";
pub const DELETE_LIST_TEXT: &str = "전체 삭제";

pub const DELETE_ONE_QUESTION: &str = "이 기록과 사진을 지울까요? 되돌릴 수 없습니다.";

pub fn delete_text(records: f64, files: f64, mb: f64, error: &str) -> String {
    let done = format!("기록 {}건과 사진 {}장을 지웠습니다 ({})", js::number(records), js::number(files), js::fmt_mb(&Py::Float(mb)));
    if error.is_empty() {
        done
    } else if records != 0.0 || files != 0.0 {
        format!("{error} · 그 앞에 {done}")
    } else {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;

    fn p(s: &str) -> Py {
        loads(s).unwrap()
    }

    fn rec(extra: &str) -> Py {
        let base = r#"{"id": "R1", "time": "10:20:30", "product": "PART-01", "face": 4, "faces": 6, "score": 71, "found": 4, "expected": 4,
            "read": 3, "unread": 1, "max_angle": 14, "source": "사진 찍기", "model": "m.rknn", "pen": "흰색", "ms": 240, "angle_ms": 130,
            "score_basis": "나사 수 4개 기준, 못 찾은 나사는 0점", "score_min": 55, "mark": "none", "memo": "", "marked_at": null,
            "has_image": true, "photo_saved": true, "image": "/records/2024-10-05/R1.jpg", "view": "/api/records/view?date=2024-10-05&id=R1"}"#;
        let mut d = p(base).as_dict().cloned().unwrap();
        for (k, v) in p(extra).as_dict().cloned().unwrap_or_default().0 {
            d.set(&k, v);
        }
        Py::Dict(d)
    }

    #[test]
    fn mark_of_unknown_is_none() {
        assert_eq!(mark_of(&rec(r#"{"mark": "error"}"#)), Mark::Error);
        assert_eq!(mark_of(&rec(r#"{"mark": "bad"}"#)), Mark::None);
        assert_eq!(mark_of(&rec(r#"{"mark": null}"#)), Mark::None);
        assert_eq!(mark_of(&rec(r#"{"mark": ["normal"]}"#)), Mark::Normal, "JS MARKS[[\"normal\"]] 는 MARKS[\"normal\"]");
    }

    #[test]
    fn shown_keeps_selected_row() {
        let items = vec![rec(r#"{"id": "a", "mark": "normal"}"#), rec(r#"{"id": "b", "mark": "error"}"#), rec(r#"{"id": "c", "mark": "error", "product": "X"}"#)];
        let ids = |v: Vec<&Py>| v.iter().map(|r| id_of(r)).collect::<Vec<_>>();
        assert_eq!(ids(shown_items(&items, Filter::Only(Mark::Error), "", None)), ["b", "c"]);
        assert_eq!(ids(shown_items(&items, Filter::Only(Mark::Error), "", Some("a"))), ["a", "b", "c"], "고른 줄은 거르기에 안 맞아도 남는다");
        assert_eq!(ids(shown_items(&items, Filter::All, "X", Some("a"))), ["c"], "부품 거르기는 고른 줄도 뺀다");
        assert!(in_list(&items[1], Filter::Only(Mark::Error), "PART-01") && !in_list(&items[0], Filter::Only(Mark::Error), ""));
    }

    #[test]
    fn counts_by_mark_within_product() {
        let items = vec![rec(r#"{"mark": "normal"}"#), rec(r#"{"mark": "error"}"#), rec(r#"{"mark": "x"}"#), rec(r#"{"mark": "error", "product": "B"}"#)];
        assert_eq!(counts(&items, ""), Counts { all: 4, none: 1, normal: 1, error: 2 });
        assert_eq!(counts(&items, "B"), Counts { all: 1, none: 0, normal: 0, error: 1 });
        assert_eq!(counts(&[], ""), Counts::default());
    }

    #[test]
    fn file_name_rules() {
        assert_eq!(file_name(&rec("{}")), "R1.jpg");
        assert_eq!(file_name(&rec(r#"{"photo_saved": false}"#)), "", "사진을 저장하지 않은 기록은 이름이 없다");
        assert_eq!(file_name(&rec(r#"{"image": ""}"#)), "R1.jpg", "image 가 비면 id 로");
        assert_eq!(file_name(&rec(r#"{"image": null, "id": ""}"#)), "");
        assert_eq!(file_name(&rec(r#"{"image": "a/b/"}"#)), "", "끝이 / 면 빈 이름 (JS pop)");
    }

    #[test]
    fn row_cells_match_js() {
        let r = rec(r#"{"mark": "error"}"#);
        let row = rec_row(&r, Some("R1"));
        assert_eq!(row.cells, ["오류", "10:20:30", "PART-01", "4", "71", "4 / 4", "3", "14°", "사진 찍기", "R1.jpg"].map(String::from));
        assert!(row.sel && !row.gone);
        let r = rec(r#"{"expected": 0, "found": 5, "max_angle": null, "read": 0, "source": "", "photo_saved": false, "has_image": false, "score": null}"#);
        let row = rec_row(&r, None);
        assert_eq!(row.cells[5], "5", "나사 수가 0 이면 찾은 수만");
        assert_eq!(row.cells[7], "-");
        assert_eq!(row.cells[6], "0", "0 은 - 가 아니다");
        assert_eq!(row.cells[8], "-", "빈 글은 -");
        assert_eq!(row.cells[4], "-");
        assert_eq!(row.cells[9], "-");
        assert!(row.gone && !row.sel);
        let r = rec(r#"{"found": null, "expected": 6}"#);
        assert_eq!(rec_row(&r, None).cells[5], "- / 6");
    }

    #[test]
    fn notes_and_paging() {
        assert_eq!(list_note("오류", true, 0, 0), "오류");
        assert_eq!(list_note("", true, 5, 5), "불러오는 중...");
        assert_eq!(list_note("", false, 0, 0), "저장된 기록이 없습니다");
        assert_eq!(list_note("", false, 3, 0), "고른 조건에 맞는 기록이 없습니다");
        assert_eq!(list_note("", false, 3, 3), "");
        assert_eq!(page_limit(200, Some(199)), 200, "200번째 줄(0부터 199)은 첫 쪽 안");
        assert_eq!(page_limit(200, Some(200)), 400);
        assert_eq!(page_limit(200, Some(650)), 800);
        assert_eq!(page_limit(400, Some(10)), 400);
        assert_eq!(page_limit(200, None), 200);
        assert_eq!(more_text(200, 200), None);
        assert_eq!(more_text(200, 201).as_deref(), Some("200 / 201건"));
    }

    #[test]
    fn dates() {
        let days = list(&p(r#"[{"date": "2024-10-07", "count": 5}, {"date": "2024-10-05", "count": 4}]"#)).to_vec();
        assert_eq!(date_options(&days)[1], ("2024-10-05".to_string(), "2024-10-05 (4건)".to_string()));
        assert_eq!(date_options(&[]), vec![(String::new(), "기록 없음".to_string())]);
        assert_eq!(pick_date(&days, Some("2024-10-05")).as_deref(), Some("2024-10-05"));
        assert_eq!(pick_date(&days, Some("2024-01-01")).as_deref(), Some("2024-10-07"), "없어진 날짜면 가장 새 날짜");
        assert_eq!(pick_date(&days, None).as_deref(), Some("2024-10-07"));
        assert_eq!(pick_date(&[], Some("x")), None);
        let opts = date_options(&days);
        assert_eq!(select_index(&opts, "2024-10-05"), 1);
        assert_eq!(select_index(&opts, "zzz"), 0, "목록에 없으면 첫 줄");
    }

    #[test]
    fn storage_and_products() {
        assert_eq!(storage_line(&p(r#"{"used_mb": 0.7, "limit_mb": 3072, "images": 4}"#)), "저장 공간 0.7 MB / 3.0 GB · 사진 4장");
        assert_eq!(storage_line(&p(r#"{"used_mb": 120.4, "limit_mb": 0, "images": null}"#)), "저장 공간 120 MB / 한도 없음");
        assert_eq!(storage_line(&p(r#"{"used_mb": "1"}"#)), "");
        assert_eq!(storage_line(&Py::Null), "");
        assert_eq!(product_options(&p(r#"[{"code": "A", "name": "Part 01"}]"#)), None, "부품이 하나면 숨긴다");
        let o = product_options(&p(r#"[{"code": "A", "name": "Part 01"}, {"code": "B", "name": null}]"#)).unwrap();
        assert_eq!(o, vec![(String::new(), "모든 부품".into()), ("A".into(), "A Part 01".into()), ("B".into(), "B".into())]);
    }

    #[test]
    fn detail_image_texts() {
        let r = rec("{}");
        assert_eq!(detail_image(&r, false), DetailImage { src: "/api/records/view?date=2024-10-05&id=R1".into(), gone: "".into(), cap: "결과 그림 · 누르면 원본 사진".into() });
        assert_eq!(detail_image(&r, true).src, "/records/2024-10-05/R1.jpg");
        assert_eq!(detail_image(&r, true).cap, "원본 사진 · 누르면 결과 그림");
        assert_eq!(detail_image(&rec(r#"{"view": ""}"#), false).src, "/records/2024-10-05/R1.jpg", "결과 그림 주소가 없으면 원본");
        let g = detail_image(&rec(r#"{"has_image": false, "photo_saved": false}"#), false);
        assert_eq!((g.src.as_str(), g.gone.as_str(), g.cap.as_str()), ("", "사진을 저장하지 않은 기록입니다", ""));
        assert_eq!(detail_image(&rec(r#"{"has_image": false}"#), true).gone, "사진 파일이 없습니다. 기록은 남아 있습니다");
    }

    #[test]
    fn miss_text_two_kinds() {
        assert_eq!(miss_text(&rec(r#"{"missing": 0}"#)), "");
        assert_eq!(miss_text(&rec(r#"{"missing": 2, "screws": [{"status": "missing"}]}"#)), "못 찾음 2");
        assert_eq!(miss_text(&rec(r#"{"missing": 3, "screws": [{"status": "ok"}]}"#)), "못 찾은 나사 3");
        assert_eq!(miss_text(&rec(r#"{"missing": 1}"#)), "못 찾음 1", "나사 목록이 없으면 못 찾음");
    }

    #[test]
    fn kv_rows_match_js() {
        let units = p(r#"{"U1": {"n": 6, "faces": [null, null, null, {"id": "R1"}, null, null], "done": 1}}"#);
        let r = rec(r#"{"unit": "U1", "marked_at": "2024-10-05T10:22:05", "missing": 0}"#);
        let rows = kv_rows(&r, Some("2024-10-05"), &p(r#"[{"code": "PART-01", "name": "Part 01"}]"#), &units);
        let got: Vec<(String, String)> = rows.iter().map(|k| (k.key.clone(), k.val.clone())).collect();
        let want = [
            ("시각", "2024-10-05 10:20:30"),
            ("부품", "PART-01 Part 01"),
            ("면", "4 / 6"),
            ("스코어", "71 · 나사 수 4개 기준, 못 찾은 나사는 0점 · 가장 낮은 신뢰도 55"),
            ("찾은 나사", "4 / 4"),
            ("각도", "읽음 3 · 못 읽음 1 · 가장 큰 각도 14°"),
            ("처리 시간", "인식 240 ms + 각도 130 ms"),
            ("검사 방법", "사진 찍기"),
            ("인식 모델", "m.rknn"),
            ("펜", "흰색"),
            ("파일 이름", "R1.jpg"),
            ("표시한 때", "2024-10-05 10:22:05"),
        ];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
        assert!(rows[10].mono && !rows[0].mono);
        let units2 = p(r#"{"U1": {"faces": [null, null, null, {"id": "R9"}, null, null]}}"#);
        let r = rec(r#"{"unit": "U1", "face_by": "order", "file": "a.jpg", "score_basis": "", "expected": 0, "found": 3, "unread": 0, "max_angle": null, "angle_ms": null}"#);
        let rows = kv_rows(&r, None, &Py::Null, &units2);
        assert_eq!(rows[0].val, "10:20:30", "날짜가 없으면 앞 빈칸을 뗀다");
        assert_eq!(rows[1].val, "PART-01", "부품 목록에 없으면 코드만");
        assert_eq!(rows[2].val, "4 / 6 · 면을 알아보지 못해 순서대로 · 이 면을 뒤에 다시 검사한 기록이 있습니다");
        assert_eq!(rows[3].val, "71 · 나사 인식 신뢰도 평균 · 가장 낮은 신뢰도 55");
        assert_eq!(rows[4].val, "3");
        assert_eq!(rows[5].val, "읽음 3");
        assert_eq!(rows[6].val, "인식 240 ms");
        assert_eq!((rows[11].key.as_str(), rows[11].val.as_str(), rows[11].mono), ("올린 파일", "a.jpg", true));
        let r = rec(r#"{"face_by": "auto", "faces": 1}"#);
        assert_eq!(kv_rows(&r, None, &Py::Null, &Py::Null)[2].val, "4 / 1", "면 수 1인 부품은 고른 방법을 적지 않는다");
        let r = rec(r#"{"face_by": "picked", "faces": 6, "face": 3}"#);
        assert_eq!(kv_rows(&r, None, &Py::Null, &Py::Null)[2].val, "3 / 6 · 선택", "면 선택 창에서 고른 면");
        let r = rec(r#"{"face_by": "chosen", "face": null, "score": null, "ms": null, "source": null}"#);
        let rows = kv_rows(&r, None, &Py::Null, &Py::Null);
        assert_eq!((rows[2].val.as_str(), rows[3].val.as_str(), rows[6].val.as_str(), rows[7].val.as_str()), ("-", "-", "-", "-"));
        let r = rec(r#"{"score_basis": null, "expected": 6}"#);
        assert_eq!(kv_rows(&r, None, &Py::Null, &Py::Null)[3].val, "71 · 나사 자리 6곳 기준, 못 찾은 자리는 0점 · 가장 낮은 신뢰도 55");
    }

    #[test]
    fn a_record_made_without_lines_says_nothing_about_lines() {
        let old = kv_rows(&rec("{}"), None, &Py::Null, &Py::Null);
        assert!(old.iter().any(|k| k.key == "각도") && old.iter().any(|k| k.key == "펜"), "예전 기록은 그대로");
        let r = rec(r#"{"read": null, "unread": null, "max_angle": null, "angle_ms": null, "pen": null, "found": 2, "screws": [{"n": 1, "x": 1, "y": 2, "r": 3, "conf": 0.8, "status": ""}, {"n": 2, "x": 1, "y": 2, "r": 3, "status": "missing"}]}"#);
        let rows = kv_rows(&r, None, &Py::Null, &Py::Null);
        assert_eq!(rows.len(), old.len() - 2);
        assert_eq!(rows.iter().find(|k| k.key == "처리 시간").unwrap().val, "인식 240 ms");
        assert!(rows.iter().all(|k| !k.key.contains("각도") && !k.val.contains("각도") && !k.val.contains("선 ") && k.key != "펜"), "{rows:?}");
        let list = list_rows(&record_list(&r, &[], &Py::Null, None));
        let cells: Vec<(Option<String>, String)> = list.into_iter().filter_map(|x| if let ListRow::Screw { angle, status, .. } = x { Some((angle, status)) } else { None }).collect();
        assert_eq!(cells, [(None, String::new()), (None, "못 찾음".into())]);
    }

    #[test]
    fn faces_row_texts() {
        let faces = list(&p(r#"[{"found": 5, "expected": 6}, {"found": 5, "expected": 0}, null, {"found": 4, "expected": 4}, null, null]"#)).to_vec();
        let c = faces_row(&faces, 4.0, false, true, None, false);
        assert_eq!(c.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["5 / 6", "5", "-", "4 / 4", "-", "-"]);
        assert!(c[3].on && !c[0].on);
        assert!(c[2].disabled && c[2].none && !c[0].disabled, "lock: 결과 없는 면은 누를 수 없다");
        assert_eq!(c[0].tip, "1면 · 찾은 나사 5 / 나사 수 6");
        let counts = [Some(6.0), Some(0.0), Some(5.0), None, Some(3.0), Some(1.0)];
        let c = faces_row(&faces, 1.0, true, false, Some(&counts), true);
        assert_eq!(c.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["5 / 6", "5", "빠짐", "4 / 4", "빠짐", "빠짐"]);
        assert!(c[2].small && c[2].gap);
        assert_eq!(c[0].tip, "1면 · 찾은 나사 5 / 나사 수 6 · 다음 검사는 새 부품 (면은 사진을 보고 고름)");
        assert_eq!(c[2].tip, "3면 · 검사하지 않음");
        let c = faces_row(&faces, 0.0, false, false, Some(&counts), false);
        assert_eq!(c[2].text, "- / 5");
        assert_eq!(c[2].tip, "3면 · 나사 수 5");
        assert_eq!(c[1].text, "5", "검사한 면의 나사 수 0 은 적지 않는다");
        let faces2 = list(&p(r#"[{"found": 2, "expected": 0}]"#)).to_vec();
        let c = faces_row(&faces2, 0.0, false, false, Some(&[Some(6.0)]), false);
        assert_eq!(c[0].tip, "1면 · 찾은 나사 2 · 정의의 나사 수 6개는 이 면을 다시 검사하면 비교합니다");
        assert!(faces_row(&[], 1.0, true, true, None, false).is_empty());
    }

    #[test]
    fn detail_unit_older_record() {
        let units = p(r#"{"U1": {"faces": [{"id": "A", "found": 5, "expected": 6}, null, null, {"id": "B", "found": 4, "expected": 4}, null, null], "done": 2}}"#);
        let d = detail_unit(&rec(r#"{"id": "B", "unit": "U1"}"#), &units).unwrap();
        assert_eq!(d.done, "검사한 면 2 / 6면 · 칸을 누르면 그 면의 기록");
        assert!(d.faces[3].on && d.title.is_empty());
        let d = detail_unit(&rec(r#"{"id": "OLD", "unit": "U1"}"#), &units).unwrap();
        assert_eq!(d.done, "검사한 면 2 / 6면 · 4면은 뒤에 다시 검사함");
        assert!(!d.faces.iter().any(|f| f.on), "다시 검사하기 전의 기록이면 어느 칸도 뒤집지 않는다");
        assert!(d.title.starts_with("이 기록은 4면을 다시 검사하기 전의 기록입니다"));
        let units1 = p(r#"{"U1": {"faces": [{"id": "A"}]}}"#);
        assert_eq!(detail_unit(&rec(r#"{"unit": "U1"}"#), &units1), None, "면 수 1 이면 면 줄이 없다");
        assert_eq!(detail_unit(&rec("{}"), &units), None, "unit 이 없는 예전 기록");
        let units3 = p(r#"{"U1": {"faces": [null, {"id": "R1"}]}}"#);
        assert_eq!(detail_unit(&rec(r#"{"unit": "U1", "face": 2}"#), &units3).unwrap().done, "검사한 면 1 / 2면 · 칸을 누르면 그 면의 기록", "done 이 없으면 결과 있는 면을 센다");
    }

    #[test]
    fn estimated_angle_reads_like_any_other() {
        let r = p(r#"{"id": "X", "found": 1, "expected": 1, "screws": [{"n": 1, "status": "ok", "deg": 24, "conf": 0.8, "est": true}]}"#);
        let rows = list_rows(&record_list(&r, &[], &Py::Null, None));
        assert!(matches!(&rows[0], ListRow::Screw { angle: Some(a), .. } if a == "+24°"), "{rows:?}");
    }

    #[test]
    fn record_list_groups_unit_faces() {
        let items = list(&p(r#"[
            {"id": "F1", "face": 1, "expected": 6, "found": 5, "has_image": true, "screws": [{"n": 1, "status": "ok", "deg": -20, "conf": 0.912}, {"n": 2, "status": "missing"}]},
            {"id": "F4", "face": 4, "expected": 4, "found": 1, "has_image": false, "screws": [{"n": 1, "status": "partial", "conf": 0.005}]}
        ]"#))
        .to_vec();
        let units = p(r#"{"U": {"faces": [{"id": "F1"}, null, null, {"id": "F4"}, null, {"id": "GONE"}]}}"#);
        let r4 = {
            let mut d = items[1].as_dict().cloned().unwrap();
            d.set("unit", Py::from("U"));
            Py::Dict(d)
        };
        let l = record_list(&r4, &items, &units, Some("2024-10-05"));
        assert_eq!(l.groups.iter().map(|g| (g.k, g.now)).collect::<Vec<_>>(), [(1, false), (4, true)], "목록에 없는 기록(GONE)은 뺀다");
        assert_eq!((l.faces, l.done, l.want), (6, 2, None), "모든 면의 나사 수를 알 때만 합계");
        assert_eq!(l.groups[0].url, "/api/records/crops?date=2024-10-05&id=F1");
        assert_eq!(l.groups[1].url, "", "사진이 없는 기록은 타일 없음");
        assert_eq!(l.groups[0].lacking, 4, "6 - 나사 목록 2줄");
        assert_eq!(list_head(&l), "나사 2개 · 2 / 6면", "못 찾음 줄은 세지 않는다");
        let rows = list_rows(&l);
        assert_eq!(
            rows[0],
            ListRow::Screw { name: "1면-1".into(), angle: Some("-20°".into()), status: "선 읽음".into(), conf: Some(91), dim: false, now: false, photo: Some(("/api/records/crops?date=2024-10-05&id=F1".into(), 0, 2)) }
        );
        assert!(matches!(&rows[1], ListRow::Screw { dim: true, conf: None, status, .. } if status == "못 찾음"));
        assert_eq!(rows[2], ListRow::Note { tag: "1면".into(), note: "못 찾은 나사 4개".into(), now: false });
        assert!(matches!(&rows[3], ListRow::Screw { conf: Some(1), now: true, photo: None, .. }), "0.005 × 100 = 0.5 → JS Math.round 는 1");
        assert_eq!(rows[4], ListRow::Note { tag: "4면".into(), note: "못 찾은 나사 3개".into(), now: true });
        let l = record_list(&items[0], &items, &Py::Null, None);
        assert_eq!((l.groups.len(), l.groups[0].k, l.want, l.groups[0].url.as_str()), (1, 0, Some(6.0), ""));
        assert!(matches!(&list_rows(&l)[0], ListRow::Screw { name, .. } if name == "1번"));
        assert_eq!(list_head(&l), "나사 1 / 6개");
    }

    #[test]
    fn old_record_without_screws() {
        let r = p(r#"{"id": "X", "found": 3, "expected": 5}"#);
        let l = record_list(&r, &[], &Py::Null, Some("d"));
        assert_eq!(list_rows(&l), vec![ListRow::Note { tag: "".into(), note: "나사마다의 값이 없는 기록".into(), now: false }]);
        let r = p(r#"{"id": "X", "found": 0, "expected": 0, "screws": []}"#);
        assert_eq!(list_rows(&record_list(&r, &[], &Py::Null, None)), vec![ListRow::Note { tag: "".into(), note: "찾은 나사 없음".into(), now: false }]);
    }

    #[test]
    fn status_and_round() {
        assert_eq!(status_text(&p("\"unclear\"")), "선 불명");
        assert_eq!(status_text(&p("\"weird\"")), "weird");
        assert_eq!(status_text(&Py::Null), "");
        assert_eq!(js_round(0.5), 1.0);
        assert_eq!(js_round(-0.5), 0.0);
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(91.2), 91.0);
        assert_eq!(js_round(2.5), 3.0, "JS 는 짝수 쪽이 아니라 위로");
    }

    #[test]
    fn move_and_next() {
        let rows: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        assert_eq!(move_sel(&rows, None, 1).as_deref(), Some("a"), "고른 줄이 없으면 첫 줄");
        assert_eq!(move_sel(&rows, Some("a"), -1).as_deref(), Some("a"), "맨 위에서 멈춘다");
        assert_eq!(move_sel(&rows, Some("b"), 1).as_deref(), Some("c"));
        assert_eq!(move_sel(&rows, Some("c"), 1).as_deref(), Some("c"));
        assert_eq!(move_sel(&rows, Some("zz"), -1).as_deref(), Some("a"));
        assert_eq!(move_sel(&[], Some("a"), 1), None);
        assert_eq!(next_after(&rows, "a").as_deref(), Some("b"));
        assert_eq!(next_after(&rows, "c").as_deref(), Some("b"), "끝 줄이면 앞 줄");
        assert_eq!(next_after(&rows[..1], "a"), None);
        assert_eq!(next_after(&rows, "q"), None);
    }

    #[test]
    fn delete_texts() {
        assert_eq!(delete_text(1.0, 1.0, 0.18, ""), "기록 1건과 사진 1장을 지웠습니다 (0.2 MB)");
        assert_eq!(delete_text(1.0, 0.0, 0.0, ""), "기록 1건과 사진 0장을 지웠습니다 (0.0 MB)");
        assert_eq!(delete_text(0.0, 0.0, 0.0, "날짜가 잘못됐습니다"), "날짜가 잘못됐습니다");
        assert_eq!(delete_text(5000.0, 4999.0, 1500.0, "끊김"), "끊김 · 그 앞에 기록 5000건과 사진 4999장을 지웠습니다 (1.5 GB)");
        let items = [rec(r#"{"mark": "normal"}"#), rec(r#"{"mark": "error"}"#), rec(r#"{"mark": "none"}"#)];
        let refs: Vec<&Py> = items.iter().collect();
        assert_eq!(
            delete_list_question("2024-10-05", Filter::All, "", &refs),
            "2024-10-05 · 전체\n기록 3건 (정상 1건, 오류 1건, 미정 1건)\n\n기록과 사진을 모두 지웁니다. 되돌릴 수 없습니다. 지울까요?"
        );
        assert!(delete_list_question("d", Filter::Only(Mark::Error), "B", &refs[1..2]).starts_with("d · 오류 · 부품 B\n기록 1건 (정상 0건, 오류 1건, 미정 0건)"));
    }
}
