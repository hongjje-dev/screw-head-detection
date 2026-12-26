//! 모델 비교 화면의 상태와 규칙.
//! 고른 모델과 사진으로 요청을 만들고, 결과 JSON 을 표와 그림 칸으로 바꾼다.

use crate::gui::Action;
use crate::gui::records::js;
use crate::store::{Dict, Py};

pub const REPEATS: [i64; 4] = [1, 3, 5, 10];
pub const POLL_BUSY: f64 = 0.4;
pub const POLL_IDLE: f64 = 1.5;
pub const POLL_LOST: f64 = 5.0;

pub const PICK_ONE_TEXT: &str = "비교할 모델을 하나 이상 고르세요";
pub const RELEASED_TEXT: &str = "올려 둔 모델을 내렸습니다";
pub const RELEASE_LATER_TEXT: &str = "비교 중이라 끝나면 바로 내립니다";
pub const AUTO_MODEL_TEXT: &str = "검사 모델을 자동(기본)으로 되돌렸습니다";
pub const LOST_TEXT: &str = "검사 프로그램이 다시 켜져 이전 비교 결과가 없습니다. 다시 비교해 주세요.";
pub const KEYS_TEXT: &str = "키: 스페이스 = 지금 화면 비교 · B = 정답 사진 채점 · Esc = 확대 닫기 / 검사 화면으로";
pub const PREVIEW_EVERY_MS: u32 = 1000;

pub const REFERENCE_TIP: &str = "지금 비교하면 쓸 나사 자리 (지금 부품, 지금 면의 정의). 마지막 검사 사진은 그 검사의 부품과 면의 나사 자리를 쓰고, 정답 사진 채점은 나사 자리를 쓰지 않습니다";
pub const CPU_NOTE: &str = "CPU 모델(.onnx)은 이 프로그램에서 돌릴 수 없습니다. 지금 검사에 쓰는 모델은 표에서 밝은 줄입니다";
pub const FRAME_NOTE: &str = "인식 시간 = 전처리(사진을 모델 크기로 줄이기) + 추론(NPU 모델 계산) + 후처리(겹친 박스 고르기), ms. 기준 대비 = 기준 모델과 같은 자리 / +더 찾음 / −못 찾음. 처음 읽기 = 모델 파일을 처음 올리는 데 걸린 시간(이번 비교에서 읽었을 때만)";
pub const BENCH_NOTE: &str = "찾음 = 정답 나사 중 찾은 수, 잘못 = 나사가 아닌 곳을 나사로 본 수. 적어 둔 점수와 = 모델을 만들 때 적어 둔 점수와 비교 (labels.json 에서 뺀 사진은 세지 않음). 인식 시간은 큰 원본 사진을 줄이는 시간까지 포함";
pub const FRAME_HEAD: [&str; 12] = ["모델", "구분", "찾은 수", "기준 대비", "펜 선 각도", "인식 시간 (전체)", "추론", "전처리", "후처리", "범위", "처음 읽기", ""];
pub const BENCH_HEAD: [&str; 9] = ["모델", "구분", "찾음", "잘못", "만들 때 적어 둔 점수", "적어 둔 점수와", "평균 인식 시간 (사진 한 장)", "평균 추론", ""];

#[derive(Clone, Debug, PartialEq)]
pub struct Zoom {
    pub key: String,
    pub url: String,
    pub caption: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub open: bool,
    pub st: Py,
    pub pics: Py,
    pub pics_for: Option<String>,
    pub pics_asked: Option<String>,
    pub selected: Option<Vec<String>>,
    pub repeat: i64,
    pub ui_asked: bool,
    pub ui_touched: bool,
    pub msg: String,
    pub pick_open: bool,
    pub zoom: Option<Zoom>,
    pub notes: bool,
    pub waiting: bool,
    pub asked_at: Option<f64>,
    pub had_job: bool,
    pub lost: bool,
}

impl Default for Model {
    fn default() -> Model {
        Model {
            open: false,
            st: Py::Null,
            pics: Py::Null,
            pics_for: None,
            pics_asked: None,
            selected: None,
            repeat: 3,
            ui_asked: false,
            ui_touched: false,
            msg: String::new(),
            pick_open: false,
            zoom: None,
            notes: false,
            waiting: false,
            asked_at: None,
            had_job: false,
            lost: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Npu,
    All,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open,
    Tick(f64),
    Reply { path: String, req: Py, body: Py },
    Toggle(String),
    Pick(Pick),
    Repeat(i64),
    Run(&'static str),
    PickOpen,
    PickClose,
    Picked(String),
    Release,
    Use(String),
    Zoom(Option<Zoom>),
    Notes,
    Back,
}

pub fn short(m: &str) -> &str {
    fn ext(s: &str) -> Option<&str> {
        s.strip_suffix(".rknn").or_else(|| s.strip_suffix(".onnx"))
    }
    let first = ext(m).and_then(|s| s.strip_suffix("-fp16").unwrap_or(s).strip_suffix("-800x608")).unwrap_or(m);
    ext(first).unwrap_or(first)
}

pub fn ms(v: &Py) -> String {
    if js::is_null(v) {
        return "-".into();
    }
    let x = js::num(v);
    js::to_fixed(x, if x < 100.0 { 1 } else { 0 })
}

pub fn bar_px(v: &Py, max: f64) -> f32 {
    let x = js::num(v);
    if !js::truthy(v) || !x.is_finite() || !(max > 0.0) {
        return 0.0;
    }
    (120.0 * x / max).round().clamp(2.0, 120.0) as f32
}

pub fn pic_key(url: &str) -> String {
    let file = url.rsplit('/').next().unwrap_or("");
    file.strip_suffix(".jpg").unwrap_or(file).to_string()
}

pub fn photo_url(id: &str, key: &str) -> String {
    format!("/api/compare/img/{id}/{}.jpg", crate::compare::job::photo_key(key))
}

pub fn file_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

pub fn before_paren(s: &str) -> &str {
    let newline = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    match s.char_indices().find(|(i, c)| *c == '(' && !s[*i..].contains(newline)) {
        Some((i, _)) => s[..i].trim_end_matches(js_space),
        None => s,
    }
}

fn js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn dict(v: &Py) -> &Dict {
    static EMPTY: Dict = Dict(Vec::new());
    v.as_dict().unwrap_or(&EMPTY)
}

fn strs(v: &Py) -> Vec<String> {
    js::list(v).iter().map(js::text).collect()
}

pub fn chosen(m: &Model) -> Vec<String> {
    let all = strs(m.st.at("models"));
    match &m.selected {
        Some(sel) => all.into_iter().filter(|x| sel.contains(x)).collect(),
        None => all.into_iter().filter(|x| x.ends_with(".rknn")).collect(),
    }
}

fn can_control(st: &Py) -> bool {
    js::truthy(st.at("can_control"))
}

fn busy(st: &Py) -> bool {
    js::truthy(st.at("busy"))
}

fn pics_key(job: &Py) -> String {
    format!("{}/{}/{}/{}", js::text(job.at("id")), js::text(job.at("done")), js::text(job.at("status")), js::list(job.at("results")).len())
}

fn state_action() -> Action {
    Action::new("/api/compare", Py::Null)
}

pub const UI_PATH: &str = "/api/compare/ui";

fn save_models(sel: &[String]) -> Action {
    Action::new(UI_PATH, pairs(vec![("models", Py::List(sel.iter().map(|x| Py::from(x.as_str())).collect()))]))
}

fn remembered(mut m: Model, body: &Py) -> Model {
    if let Some(list) = body.at("models").as_list() {
        m.selected = Some(list.iter().filter_map(|x| x.as_str().map(str::to_string)).collect());
    }
    if let Some(n) = body.at("repeat").as_int().and_then(|n| i64::try_from(n).ok()).filter(|n| REPEATS.contains(n)) {
        m.repeat = n;
    }
    m
}

fn pairs(v: Vec<(&str, Py)>) -> Py {
    Py::Dict(Dict(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
}

fn poll_now(mut m: Model) -> Model {
    if !m.waiting {
        m.asked_at = None;
    }
    m
}

pub fn update(m: Model, msg: Msg) -> (Model, Vec<Action>) {
    let mut m = m;
    match msg {
        Msg::Open => {
            m.open = true;
            m.msg.clear();
            m.zoom = None;
            m.pick_open = false;
            m.waiting = true;
            m.asked_at = None;
            let ask_ui = (!m.ui_asked).then(|| Action::new(UI_PATH, Py::Null));
            m.ui_asked = true;
            (m, ask_ui.into_iter().chain([state_action()]).collect())
        }
        Msg::Tick(now) => {
            if !m.open || !now.is_finite() {
                return (m, vec![]);
            }
            let mut acts: Vec<Action> = (!m.ui_asked).then(|| Action::new(UI_PATH, Py::Null)).into_iter().collect();
            m.ui_asked = true;
            if m.waiting {
                match m.asked_at {
                    None => m.asked_at = Some(now),
                    Some(t) if now - t > POLL_LOST => m.waiting = false,
                    Some(_) => {}
                }
                return (m, acts);
            }
            let every = if busy(&m.st) { POLL_BUSY } else { POLL_IDLE };
            if m.asked_at.is_none_or(|t| now - t >= every || now < t) {
                m.waiting = true;
                m.asked_at = Some(now);
                acts.push(state_action());
            }
            (m, acts)
        }
        Msg::Reply { path, req, body } => on_reply(m, &path, &req, &body),
        Msg::Toggle(name) => {
            let mut sel = chosen(&m);
            match sel.iter().position(|x| *x == name) {
                Some(i) => {
                    sel.remove(i);
                }
                None => sel.push(name),
            }
            let save = save_models(&sel);
            m.selected = Some(sel);
            m.ui_touched = true;
            (m, vec![save])
        }
        Msg::Pick(p) => {
            let all = strs(m.st.at("models"));
            let sel = match p {
                Pick::None => vec![],
                Pick::All => all,
                Pick::Npu => all.into_iter().filter(|x| x.ends_with(".rknn")).collect(),
            };
            let save = save_models(&sel);
            m.selected = Some(sel);
            m.ui_touched = true;
            (m, vec![save])
        }
        Msg::Repeat(n) => {
            if !REPEATS.contains(&n) {
                return (m, vec![]);
            }
            m.repeat = n;
            m.ui_touched = true;
            (m, vec![Action::new(UI_PATH, pairs(vec![("repeat", n.into())]))])
        }
        Msg::Run(kind) => {
            if !can_control(&m.st) || busy(&m.st) {
                return (m, vec![]);
            }
            let models = chosen(&m);
            if models.is_empty() {
                m.msg = PICK_ONE_TEXT.into();
                return (m, vec![]);
            }
            m.msg.clear();
            let body = pairs(vec![("kind", kind.into()), ("models", Py::List(models.iter().map(|x| Py::from(x.as_str())).collect())), ("repeat", m.repeat.into())]);
            (m, vec![Action::new("/api/compare", body)])
        }
        Msg::PickOpen => {
            if can_control(&m.st) && !busy(&m.st) {
                m.pick_open = true;
            }
            (m, vec![])
        }
        Msg::PickClose => {
            m.pick_open = false;
            (m, vec![])
        }
        Msg::Picked(path) => {
            m.pick_open = false;
            if !can_control(&m.st) {
                return (m, vec![]);
            }
            let models = chosen(&m);
            if models.is_empty() {
                m.msg = PICK_ONE_TEXT.into();
                return (m, vec![]);
            }
            let name = file_name(&path).to_string();
            m.msg = format!("사진 올리는 중: {name}");
            let url = format!("/api/compare/upload?models={}&repeat={}", js::uri(&models.join(",")), m.repeat);
            (m, vec![Action::new(&url, pairs(vec![("path", path.as_str().into()), ("name", name.as_str().into())]))])
        }
        Msg::Release => {
            if !can_control(&m.st) || busy(&m.st) {
                return (m, vec![]);
            }
            (m, vec![Action::bare("/api/compare/release")])
        }
        Msg::Use(name) => {
            if !can_control(&m.st) {
                return (m, vec![]);
            }
            (m, vec![Action::new("/api/settings", pairs(vec![("model", name.as_str().into())]))])
        }
        Msg::Zoom(z) => {
            m.zoom = z;
            (m, vec![])
        }
        Msg::Notes => {
            m.notes = !m.notes;
            (m, vec![])
        }
        Msg::Back => leave(m),
    }
}

pub fn next_tick(m: &Model, now: f64) -> Option<f64> {
    if !m.open || !now.is_finite() {
        return None;
    }
    if !m.ui_asked {
        return Some(0.0);
    }
    let left = match (m.waiting, m.asked_at) {
        (_, None) => 0.0,
        (true, Some(t)) => t + POLL_LOST - now,
        (false, Some(t)) if now < t => 0.0,
        (false, Some(t)) => t + (if busy(&m.st) { POLL_BUSY } else { POLL_IDLE }) - now,
    };
    Some(if left.is_finite() { left.max(0.0) } else { 0.0 })
}

fn leave(mut m: Model) -> (Model, Vec<Action>) {
    let held = !js::list(m.st.at("loaded")).is_empty() || busy(&m.st);
    let acts = if m.open && can_control(&m.st) && held { vec![Action::bare("/api/compare/release")] } else { vec![] };
    m.open = false;
    m.zoom = None;
    m.pick_open = false;
    m.waiting = false;
    (m, acts)
}

fn on_reply(mut m: Model, path: &str, req: &Py, body: &Py) -> (Model, Vec<Action>) {
    let base = path.split('?').next().unwrap_or(path);
    let err = js::error_of(body);
    match base {
        UI_PATH => {
            if req.is_null() && err.is_none() && !m.ui_touched {
                m = remembered(m, body);
            }
            (m, vec![])
        }
        "/api/compare" if req.is_null() => {
            m.waiting = false;
            if !body.as_dict().is_some_and(|d| d.contains("models")) {
                return (m, vec![]);
            }
            m.st = body.clone();
            let job = m.st.at("job");
            if !js::truthy(job) {
                m.lost = m.lost || m.had_job;
                m.had_job = false;
                m.pics = Py::Null;
                m.pics_for = None;
                m.pics_asked = None;
                m.zoom = None;
                return (m, vec![]);
            }
            m.had_job = true;
            m.lost = false;
            if !m.pics.is_null() && js::text(m.pics.at("id")) != js::text(job.at("id")) {
                m.pics = Py::Null;
                m.pics_for = None;
            }
            let key = pics_key(job);
            if !m.open || m.pics_for.as_deref() == Some(&key) || m.pics_asked.as_deref() == Some(&key) {
                return (m, vec![]);
            }
            let ask = Action::new(&format!("/api/compare/shapes/{}", js::text(job.at("id"))), Py::Null);
            m.pics_asked = Some(key);
            (m, vec![ask])
        }
        "/api/compare" | "/api/compare/upload" => {
            if !m.open {
                return (m, vec![]);
            }
            m.msg = err.unwrap_or_default();
            (poll_now(m), vec![])
        }
        "/api/compare/release" => {
            if !m.open {
                return (m, vec![]);
            }
            m.msg = err.unwrap_or_else(|| if js::truthy(body.at("ok")) { RELEASED_TEXT.into() } else { RELEASE_LATER_TEXT.into() });
            (poll_now(m), vec![])
        }
        "/api/settings" => {
            let keys: Vec<&str> = req.as_dict().map(|d| d.keys().collect()).unwrap_or_default();
            if !m.open || keys != ["model"] {
                return (m, vec![]);
            }
            let name = js::text(req.at("model"));
            m.msg = err.unwrap_or_else(|| if name.is_empty() { AUTO_MODEL_TEXT.into() } else { format!("검사 모델을 {}(으)로 바꿨습니다", short(&name)) });
            (poll_now(m), vec![])
        }
        p if p.starts_with("/api/compare/shapes/") => {
            let asked = m.pics_asked.take();
            let same_job = js::truthy(m.st.at("job")) && js::text(m.st.at("job").at("id")) == js::text(body.at("id"));
            if err.is_none() && same_job {
                m.pics = body.clone();
                m.pics_for = asked;
            }
            (m, vec![])
        }
        _ => (m, vec![]),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Main,
    Cpu,
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum St {
    Fg,
    Muted,
    Bold,
    NgBold,
    Ng,
    Link,
    Tag(Tag),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub st: St,
}

pub fn sp(text: impl Into<String>, st: St) -> Span {
    Span { text: text.into(), st }
}

pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| if matches!(s.st, St::Tag(_)) { format!("[{}]", s.text) } else { s.text.clone() }).collect()
}

pub fn tier_tag(t: &Py) -> Option<Span> {
    if !js::truthy(t) {
        return None;
    }
    let text = js::text(t);
    let kind = match text.as_str() {
        "기본" => Tag::Main,
        "CPU" => Tag::Cpu,
        _ => Tag::Plain,
    };
    Some(sp(text, St::Tag(kind)))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelRow {
    pub name: String,
    pub short: String,
    pub tier: Option<Span>,
    pub checked: bool,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    None,
    Active,
    Button,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub px: f32,
    pub cpu: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FrameCells {
    Done { found: Vec<Span>, vs: Vec<Span>, angle: Vec<Span>, bar: Bar, infer: String, pre: String, post: String, range: String, load: String, use_: Use },
    Wide(Span),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameRow {
    pub model: String,
    pub name: String,
    pub tip: String,
    pub tier: Option<Span>,
    pub active: bool,
    pub cells: FrameCells,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub key: String,
    pub url: String,
    pub name: String,
    pub tier: Option<Span>,
    pub right: Vec<Span>,
    pub caption: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BenchCells {
    Done { score: String, extra: String, noted: String, noted_tip: String, same: Vec<Span>, bar: Bar, infer: String, use_: Use },
    Wide(Span),
}

#[derive(Clone, Debug, PartialEq)]
pub struct BenchRow {
    pub model: String,
    pub name: String,
    pub tip: String,
    pub tier: Option<Span>,
    pub active: bool,
    pub cells: BenchCells,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellLook {
    Miss,
    Extra,
    Good,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhotoCell {
    pub text: String,
    pub look: CellLook,
    pub zoom: Zoom,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatrixRow {
    pub name: String,
    pub cells: Vec<Option<PhotoCell>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Frame { rows: Vec<FrameRow>, tiles: Vec<Tile> },
    Bench { rows: Vec<BenchRow>, photos: Vec<String>, matrix: Vec<MatrixRow> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct JobView {
    pub id: String,
    pub title: String,
    pub state: String,
    pub right: String,
    pub sub: Vec<Span>,
    pub errors: Vec<String>,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Main {
    Empty(Vec<Span>),
    Job(Box<JobView>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub tier: Option<Span>,
    pub name: String,
    pub line: String,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub status: Vec<Span>,
    pub reference_at: Option<usize>,
    pub view_only: bool,
    pub can_run: bool,
    pub can_last: bool,
    pub msg: String,
    pub models: Vec<ModelRow>,
    pub repeat: i64,
    pub bar: f64,
    pub step: String,
    pub loaded: String,
    pub camera: String,
    pub main: Main,
    pub notes: Vec<Note>,
}

fn use_of(st: &Py, model: &str) -> Use {
    if !can_control(st) {
        Use::None
    } else if js::text(st.at("active")) == model {
        Use::Active
    } else {
        Use::Button
    }
}

fn empty_hint() -> Vec<Span> {
    vec![
        sp("왼쪽에서 비교할 대상을 고르세요. 카메라가 없으면 ", St::Muted),
        sp("정답 사진 채점", St::Bold),
        sp("이나 ", St::Muted),
        sp("사진 파일 열기", St::Bold),
        sp("로 비교할 수 있습니다.", St::Muted),
    ]
}

fn status_line(st: &Py) -> Vec<Span> {
    if st.is_null() {
        return vec![sp("-", St::Muted)];
    }
    let active = st.at("active");
    let name = if js::truthy(active) { js::text(active) } else { "없음".to_string() };
    let mut out = vec![sp("검사 모델: ", St::Muted), sp(short(&name), St::Bold), sp(format!(" · 신뢰도 하한 {}", js::text(st.at("conf"))), St::Muted)];
    if can_control(st) && js::truthy(active) {
        out.push(sp(" · ", St::Muted));
        out.push(sp("자동으로", St::Link));
    }
    if js::truthy(st.at("reference")) {
        out.push(sp(" · ", St::Muted));
        out.push(sp(js::text(st.at("reference")), St::Muted));
    }
    out
}

fn reference_at(st: &Py, status: &[Span]) -> Option<usize> {
    (!st.is_null() && js::truthy(st.at("reference"))).then(|| status.len().saturating_sub(1))
}

fn tip_text(v: &Py) -> String {
    if js::is_null(v) { String::new() } else { js::text(v) }
}

fn model_rows(m: &Model) -> Vec<ModelRow> {
    let st = &m.st;
    let sel = chosen(m);
    let active = js::text(st.at("active"));
    strs(st.at("models"))
        .into_iter()
        .map(|name| ModelRow { short: short(&name).to_string(), tier: tier_tag(st.at("info").at(&name).at("tier")), checked: sel.contains(&name), active: name == active, name })
        .collect()
}

fn loaded_text(st: &Py) -> String {
    if st.is_null() {
        return "-".into();
    }
    let n = js::list(st.at("loaded")).len();
    if n == 0 {
        return "메모리에 올린 모델 없음".into();
    }
    format!("메모리에 올린 모델 {n}개 ({}분 동안 안 쓰면 내림)", js::number((js::num(st.at("idle_release")) / 60.0 + 0.5).floor()))
}

fn progress(job: &Py) -> (f64, String) {
    if !js::truthy(job) {
        return (0.0, "-".into());
    }
    let (done, total) = (js::num(job.at("done")), js::num(job.at("total")));
    let pct = if js::truthy(job.at("total")) && total.is_finite() && done.is_finite() { (100.0 * done / total + 0.5).floor() } else { 0.0 };
    match js::text(job.at("status")).as_str() {
        "running" => (pct.clamp(0.0, 100.0), format!("{} · {}%", js::text(job.at("step")), js::number(pct))),
        "error" => (100.0, js::text(job.at("error"))),
        _ => (100.0, format!("끝 · {}초 걸림", js::text(job.at("seconds")))),
    }
}

fn header(st: &Py, job: &Py) -> (String, String, String, Vec<Span>, Vec<String>) {
    let kind = js::text(job.at("kind"));
    let title = match kind.as_str() {
        "current" => "지금 화면".to_string(),
        "last" => "마지막 검사 사진".to_string(),
        "upload" => "사진 파일".to_string(),
        "bench" => "정답 사진 채점".to_string(),
        _ => kind,
    };
    let state = match js::text(job.at("status")).as_str() {
        "running" => "비교 중",
        "error" => "오류",
        _ => "끝",
    };
    let seconds = job.at("seconds");
    let right = format!("{}{}", js::text(job.at("started")), if js::is_null(seconds) { String::new() } else { format!(" · {}초", js::text(seconds)) });
    let size = js::list(job.at("size"));
    let mut line = js::text(job.at("label"));
    if js::truthy(job.at("size")) {
        line += &format!(" · {}x{}", size.first().map(js::text).unwrap_or_default(), size.get(1).map(js::text).unwrap_or_default());
    }
    line += &format!(" · 신뢰도 하한 {} · {}번 측정한 가운데 값", js::text(job.at("conf")), js::text(job.at("repeat")));
    if js::truthy(job.at("reference")) {
        line += &format!(" · {}", js::text(job.at("reference")));
    }
    let mut sub = vec![];
    let base = job.at("base");
    if js::truthy(base) {
        let b = js::text(base);
        sub.push(sp(format!("{line} · 기준 모델: {} ", short(&b)), St::Muted));
        sub.extend(tier_tag(st.at("info").at(&b).at("tier")));
        if b == js::text(st.at("active")) {
            sub.push(sp(" (검사 중)", St::Muted));
        }
    } else {
        sub.push(sp(line, St::Muted));
    }
    let errors = [job.at("error"), job.at("save_error")].into_iter().filter(|e| js::truthy(e)).map(js::text).collect();
    (title, state.to_string(), right, sub, errors)
}

fn frame_rows(st: &Py, job: &Py) -> Vec<FrameRow> {
    let rs = js::list(job.at("results"));
    let max = rs.iter().map(|r| if js::truthy(r.at("ms")) { js::num(r.at("ms").at("total")) } else { 0.0 }).filter(|v| v.is_finite()).fold(1.0, f64::max);
    let active = js::text(st.at("active"));
    let base = js::text(job.at("base"));
    let done = rs.iter().map(|r| {
        let model = js::text(r.at("model"));
        let (name, tier) = (short(&model).to_string(), tier_tag(r.at("tier")));
        if js::truthy(r.at("error")) {
            return FrameRow { tip: model.clone(), model, name, tier, active: false, cells: FrameCells::Wide(sp(js::text(r.at("error")), St::Fg)) };
        }
        let t = r.at("ms");
        let mut found = vec![sp(js::text(r.at("found")), St::Bold)];
        if js::truthy(r.at("expected")) {
            found.push(sp(format!(" / {}", js::text(r.at("expected"))), St::Muted));
        }
        let v = r.at("vs_base");
        let vs = if !js::truthy(v) {
            vec![sp("-", St::Fg)]
        } else if model == base {
            vec![sp("기준", St::Muted)]
        } else {
            let mut out = vec![sp(format!("{} 같음", js::text(v.at("same"))), St::Fg)];
            if js::truthy(v.at("extra")) {
                out.push(sp(" · ", St::Fg));
                out.push(sp(format!("+{}", js::text(v.at("extra"))), St::Bold));
            }
            if js::truthy(v.at("missing")) {
                out.push(sp(" · ", St::Fg));
                out.push(sp("−", St::Ng));
                out.push(sp(js::text(v.at("missing")), St::NgBold));
            }
            out
        };
        let mut angle = vec![if crate::recognize::no_lines(r) { sp("-", St::Fg) } else { sp(format!("읽음 {}", js::text(r.at("read"))), St::Fg) }];
        if js::truthy(r.at("unread")) {
            angle.push(sp(format!(" · 못 읽음 {}", js::text(r.at("unread"))), St::Muted));
        }
        if !js::is_null(r.at("max_angle")) {
            angle.push(sp(format!(" · 최대 {}°", js::text(r.at("max_angle"))), St::Muted));
        }
        let cpu = r.at("backend").as_str().is_some_and(|b| b.contains("CPU"));
        let bar = Bar { px: bar_px(t.at("total"), max), cpu, text: format!("{} ms", ms(t.at("total"))) };
        let range = if js::num(t.at("runs")) > 1.0 { format!("{}~{}", ms(t.at("min")), ms(t.at("max"))) } else { "-".to_string() };
        let load = if js::is_null(r.at("load_ms")) { "-".to_string() } else { js::text(r.at("load_ms")) };
        let cells = FrameCells::Done { found, vs, angle, bar, infer: ms(t.at("infer")), pre: ms(t.at("pre")), post: ms(t.at("post")), range, load, use_: use_of(st, &model) };
        FrameRow { active: model == active, tip: model.clone(), model, name, tier, cells }
    });
    let wait = if js::text(job.at("status")) == "running" { "기다리는 중…" } else { "-" };
    let pending = js::list(job.at("models")).iter().skip(rs.len()).map(|m| {
        let model = js::text(m);
        FrameRow { name: short(&model).to_string(), tip: String::new(), tier: tier_tag(st.at("info").at(&model).at("tier")), model, active: false, cells: FrameCells::Wide(sp(wait, St::Muted)) }
    });
    done.chain(pending).collect()
}

pub fn label_legend(rows: &[FrameRow]) -> &'static str {
    let mut done = rows.iter().filter_map(|r| match &r.cells {
        FrameCells::Done { angle, .. } => Some(angle.first().is_some_and(|s| s.text == "-")),
        FrameCells::Wide(_) => None,
    });
    let first = done.next();
    if first == Some(true) && done.all(|off| off) { "나사 옆 글자 = 번호" } else { "나사 옆 글자 = 번호와 펜 선 각도 (시계 방향 +)" }
}

fn tiles(job: &Py) -> Vec<Tile> {
    let id = js::text(job.at("id"));
    let mut out = vec![];
    if js::truthy(job.at("size")) {
        let size = strs(job.at("size")).join("x");
        out.push(Tile { key: "orig".into(), url: photo_url(&id, "orig"), name: "원본".into(), tier: None, right: vec![sp(size, St::Muted)], caption: "원본".into() });
    }
    for r in js::list(job.at("results")).iter().filter(|r| js::truthy(r.at("img"))) {
        let model = js::text(r.at("model"));
        let key = pic_key(&js::text(r.at("img")));
        if out.iter().any(|t: &Tile| t.key == key) {
            continue;
        }
        let (found, total) = (js::text(r.at("found")), ms(r.at("ms").at("total")));
        out.push(Tile {
            url: photo_url(&id, &key),
            key,
            name: short(&model).to_string(),
            tier: tier_tag(r.at("tier")),
            right: vec![sp(format!("{found}개 · "), St::Fg), sp(format!("{total} ms"), St::Bold)],
            caption: format!("{} · 찾은 나사 {found}개 · {total} ms", short(&model)),
        });
    }
    out
}

fn bench_rows(st: &Py, job: &Py) -> Vec<BenchRow> {
    let rs = js::list(job.at("results"));
    let max = rs.iter().map(|r| if js::truthy(r.at("ms")) { js::num(r.at("ms")) } else { 0.0 }).filter(|v| v.is_finite()).fold(1.0, f64::max);
    let active = js::text(st.at("active"));
    let running = js::text(job.at("status")) == "running";
    rs.iter()
        .map(|r| {
            let model = js::text(r.at("model"));
            let (name, tier) = (short(&model).to_string(), tier_tag(r.at("tier")));
            if js::truthy(r.at("error")) {
                return BenchRow { model, name, tip: String::new(), tier, active: false, cells: BenchCells::Wide(sp(js::text(r.at("error")), St::Fg)) };
            }
            let noted_text = if js::truthy(r.at("noted")) { js::text(r.at("noted")) } else { "-".to_string() };
            let mut same = vec![];
            if !running {
                same.push(match r.at("same_as_noted") {
                    Py::Bool(true) => sp("같음", St::Bold),
                    Py::Bool(false) => sp("다름", St::Bold),
                    _ => sp("-", St::Muted),
                });
                if js::truthy(r.at("noted_set")) {
                    same.push(sp(format!(" {}", js::text(r.at("noted_set"))), St::Muted));
                }
            }
            let cells = BenchCells::Done {
                score: format!("{}/{}", js::text(r.at("hits")), js::text(r.at("n"))),
                extra: js::text(r.at("extra")),
                noted: before_paren(&noted_text).to_string(),
                noted_tip: tip_text(r.at("noted")),
                same,
                bar: Bar { px: bar_px(r.at("ms"), max), cpu: model.ends_with(".onnx"), text: format!("{} ms", ms(r.at("ms"))) },
                infer: ms(r.at("infer")),
                use_: use_of(st, &model),
            };
            BenchRow { active: model == active, tip: model.clone(), model, name, tier, cells }
        })
        .collect()
}

fn matrix(job: &Py) -> (Vec<String>, Vec<MatrixRow>) {
    let id = js::text(job.at("id"));
    let photos = strs(job.at("photos"));
    let rows = js::list(job.at("results"))
        .iter()
        .filter(|r| !js::truthy(r.at("error")))
        .map(|r| {
            let name = short(&js::text(r.at("model"))).to_string();
            let cells = photos
                .iter()
                .map(|p| {
                    let c = js::list(r.at("cells")).iter().find(|c| js::text(c.at("photo")) == *p)?;
                    let (hits, n, extra, t) = (js::text(c.at("hits")), js::text(c.at("n")), js::text(c.at("extra")), js::text(c.at("ms")));
                    let look = if js::num(c.at("hits")) < js::num(c.at("n")) {
                        CellLook::Miss
                    } else if js::truthy(c.at("extra")) {
                        CellLook::Extra
                    } else {
                        CellLook::Good
                    };
                    let key = pic_key(&js::text(c.at("img")));
                    let zoom = Zoom { url: photo_url(&id, &key), key, caption: format!("{name} · 사진 {p} · {hits}/{n} 잘못 {extra} · {t} ms") };
                    Some(PhotoCell { text: format!("{hits}/{n} · 잘못 {extra} · {t}ms"), look, zoom })
                })
                .collect();
            MatrixRow { name, cells }
        })
        .collect();
    (photos, rows)
}

fn notes(st: &Py) -> Vec<Note> {
    strs(st.at("models"))
        .into_iter()
        .filter_map(|m| {
            let i = dict(st.at("info").at(&m));
            let has = |k: &str| js::truthy(i.at(k));
            if !has("note") && !has("baseline_800x608") && !has("source") {
                return None;
            }
            let mut line = format!("만들 때 적어 둔 기준 사진 점수: {}", if has("baseline_800x608") { js::text(i.at("baseline_800x608")) } else { "-".into() });
            if has("source") {
                line += &format!(" · 원본 {}", js::text(i.at("source")));
            }
            if has("converted") {
                line += &format!(" · {}", js::text(i.at("converted")));
            }
            Some(Note { tier: tier_tag(i.at("tier")), name: short(&m).to_string(), line, note: if has("note") { js::text(i.at("note")) } else { String::new() } })
        })
        .collect()
}

pub fn screen(m: &Model) -> Screen {
    let st = &m.st;
    let job = st.at("job");
    let ctl = can_control(st) && !busy(st);
    let (bar, step) = progress(job);
    let main = if js::truthy(job) {
        let (title, state, right, sub, errors) = header(st, job);
        let body = if js::text(job.at("kind")) == "bench" {
            let (photos, matrix) = matrix(job);
            Body::Bench { rows: bench_rows(st, job), photos, matrix }
        } else {
            Body::Frame { rows: frame_rows(st, job), tiles: tiles(job) }
        };
        Main::Job(Box::new(JobView { id: js::text(job.at("id")), title, state, right, sub, errors, body }))
    } else if m.lost {
        Main::Empty(vec![sp(LOST_TEXT, St::Muted)])
    } else {
        Main::Empty(empty_hint())
    };
    let status = status_line(st);
    Screen {
        reference_at: reference_at(st, &status),
        status,
        view_only: !st.is_null() && !can_control(st),
        can_run: ctl,
        can_last: ctl && js::truthy(st.at("has_last")),
        msg: m.msg.clone(),
        models: model_rows(m),
        repeat: m.repeat,
        bar,
        step,
        loaded: loaded_text(st),
        camera: if st.is_null() { "-".into() } else { js::text(st.at("camera")) },
        main,
        notes: notes(st),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;

    fn p(t: &str) -> Py {
        loads(t).unwrap()
    }

    fn idle() -> Py {
        p(r#"{"job": null, "models": ["a-800x608-fp16.rknn", "b.rknn", "a-800x608.onnx"],
              "info": {"a-800x608-fp16.rknn": {"tier": "기본", "baseline_800x608": "17/17 잘못 4 (예시)", "note": "처음 모델"}, "b.rknn": {"tier": "비교"}, "a-800x608.onnx": {"tier": "CPU", "baseline_800x608": "", "source": "a.pt"}},
              "active": "b.rknn", "loaded": [], "idle_release": 600, "busy": false, "has_last": false, "check_dir": "/x/check", "conf": 0.15,
              "camera": "사진 폴더 1/6: cam_01.jpg", "camera_ok": true, "reference": "나사 자리: PART-01 1면", "can_control": true}"#)
    }

    fn with(st: Py) -> Model {
        Model { open: true, ui_asked: true, st, ..Model::default() }
    }

    fn set(st: &Py, k: &str, v: &str) -> Py {
        Py::Dict(dict(st).clone().with(k, p(v)))
    }

    fn state_reply(m: Model, st: Py) -> (Model, Vec<Action>) {
        update(m, Msg::Reply { path: "/api/compare".into(), req: Py::Null, body: st })
    }

    const FRAME_JOB: &str = r#"{"id": 7, "kind": "current", "label": "지금 화면 · 사진 폴더 6/6: cam_06.jpg", "models": ["a-800x608-fp16.rknn", "b.rknn", "a-800x608.onnx"], "repeat": 3, "conf": 0.15,
        "status": "running", "step": "b 측정 (2/3)", "done": 2, "total": 3, "error": "", "base": "b.rknn", "started": "10:20:30", "seconds": null, "size": [1280, 800], "photos": [], "image": "", "save_error": "", "reference": "나사 자리: PART-01 1면", "ref_of": null,
        "results": [
          {"model": "a-800x608-fp16.rknn", "info": {}, "tier": "기본", "backend": "rknn(NPU)", "found": 6, "basis": "reference", "expected": 4, "read": 1, "unread": 5, "max_angle": 65, "matched": 4, "ignored": 2,
           "ms": {"total": 300.4, "min": 299.6, "max": 350.7, "runs": 3, "pre": 20.2, "infer": 270.0, "post": 2.4}, "load_ms": 800, "img": "/api/compare/img/7/m0.jpg", "dets": [], "vs_base": {"same": 4, "extra": 2, "missing": 1}},
          {"model": "b.rknn", "info": {}, "tier": "비교", "backend": "rknn(NPU)", "found": 4, "basis": "found", "expected": 0, "read": 0, "unread": 0, "max_angle": null, "matched": 0, "ignored": 0,
           "ms": {"total": 99.95, "min": 99.95, "max": 99.95, "runs": 1, "pre": null, "infer": null, "post": null}, "load_ms": null, "img": "/api/compare/img/7/m1.jpg", "dets": [], "vs_base": {"same": 4, "extra": 0, "missing": 0}}
        ]}"#;

    const BENCH_JOB: &str = r#"{"id": 9, "kind": "bench", "label": "정답 사진 채점 (기준 사진과 labels.json)", "models": ["a-800x608-fp16.rknn", "b.rknn"], "repeat": 1, "conf": 0.15,
        "status": "done", "step": "끝", "done": 4, "total": 4, "error": "", "base": "", "started": "10:40:00", "seconds": 11.5, "size": null, "photos": ["001", "004"], "image": "", "save_error": "", "reference": "", "ref_of": null,
        "results": [
          {"model": "a-800x608-fp16.rknn", "info": {}, "hits": 10, "n": 17, "extra": 1, "tier": "기본", "ms": 320.4, "infer": 280.0, "load_ms": 800, "noted": "17/17 잘못 4 (예시)", "noted_set": "5/5 잘못 1", "same_as_noted": false,
           "cells": [{"photo": "001", "hits": 5, "n": 5, "extra": 1, "ms": 310, "img": "/api/compare/img/9/b0_0.jpg"}, {"photo": "004", "hits": 5, "n": 12, "extra": 0, "ms": 331, "img": "/api/compare/img/9/b1_0.jpg"}]},
          {"model": "b.rknn", "info": {}, "hits": 0, "n": 0, "extra": 0, "cells": [], "tier": "비교", "error": "모델을 읽을 수 없습니다", "ms": null, "infer": null, "load_ms": null, "noted": "", "noted_set": "0/0 잘못 0", "same_as_noted": null}
        ]}"#;

    #[test]
    fn short_strips_size_and_extension() {
        assert_eq!(short("screws-variant-800x608-fp16.rknn"), "screws-variant");
        assert_eq!(short("screws-variant-800x608.onnx"), "screws-variant");
        assert_eq!(short("screw.rknn"), "screw");
        assert_eq!(short("a-fp16.rknn"), "a-fp16", "크기가 없으면 -fp16 은 남는다");
        assert_eq!(short("x.rknn-800x608.rknn"), "x", "뗀 뒤에 남은 확장자도 뗀다 (JS 는 두 번 바꾼다)");
        assert_eq!(short("없음"), "없음");
        assert_eq!(short(""), "");
        assert_eq!(short(".rknn"), "");
    }

    #[test]
    fn ms_text_like_js() {
        assert_eq!(ms(&Py::Null), "-");
        assert_eq!(ms(&Py::Float(99.95)), "100.0", "100 보다 작으면 소수 한 자리 (반올림해 100.0 이 돼도)");
        assert_eq!(ms(&Py::Float(300.4)), "300");
        assert_eq!(ms(&Py::Int(100)), "100");
        assert_eq!(ms(&Py::Float(1.25)), "1.3");
        assert_eq!(ms(&Py::Int(0)), "0.0");
    }

    #[test]
    fn bar_px_is_two_to_120() {
        assert_eq!(bar_px(&Py::Float(300.0), 300.0), 120.0);
        assert_eq!(bar_px(&Py::Float(150.0), 300.0), 60.0);
        assert_eq!(bar_px(&Py::Float(0.5), 1000.0), 2.0, "아주 짧아도 2 픽셀");
        assert_eq!(bar_px(&Py::Int(0), 300.0), 0.0, "0 이면 막대 없음");
        assert_eq!(bar_px(&Py::Null, 300.0), 0.0);
        assert_eq!(bar_px(&Py::Float(5.0), 0.0), 0.0, "0 으로 나누지 않는다");
        assert_eq!(bar_px(&Py::Float(f64::NAN), 5.0), 0.0);
        assert_eq!(bar_px(&Py::Float(500.0), 100.0), 120.0, "칸을 넘지 않는다");
    }

    #[test]
    fn keys_and_urls() {
        assert_eq!(pic_key("/api/compare/img/7/m0.jpg"), "m0");
        assert_eq!(pic_key("b2_1"), "b2_1");
        assert_eq!(pic_key(""), "");
        assert_eq!(photo_url("7", "m3"), "/api/compare/img/7/orig.jpg");
        assert_eq!(photo_url("7", "b2_1"), "/api/compare/img/7/b2.jpg");
        assert_eq!(photo_url("7", "orig"), "/api/compare/img/7/orig.jpg");
        assert_eq!(file_name("/a/b/사진 1.jpg"), "사진 1.jpg");
        assert_eq!(file_name("x.png"), "x.png");
        assert_eq!(file_name("/a/b/"), "b");
    }

    #[test]
    fn before_paren_cuts_note() {
        assert_eq!(before_paren("17/17 잘못 4 (예시)"), "17/17 잘못 4");
        assert_eq!(before_paren("17/17(a)(b)"), "17/17");
        assert_eq!(before_paren("-"), "-");
        assert_eq!(before_paren("a (b\nc"), "a (b\nc", "줄이 바뀌면 끝까지 닿지 못해 그대로 (JS 의 . 은 줄바꿈이 아니다)");
        assert_eq!(before_paren("a (b\nc (d)"), "a (b\nc");
    }

    #[test]
    fn default_selection_is_all_npu_models() {
        let m = with(idle());
        assert_eq!(chosen(&m), vec!["a-800x608-fp16.rknn", "b.rknn"]);
        let (m, _) = update(m, Msg::Toggle("b.rknn".into()));
        assert_eq!(chosen(&m), vec!["a-800x608-fp16.rknn"]);
        let (m, _) = update(m, Msg::Toggle("a-800x608.onnx".into()));
        assert_eq!(chosen(&m), vec!["a-800x608-fp16.rknn", "a-800x608.onnx"], "모델 목록 차례로");
        let (m, _) = update(m, Msg::Pick(Pick::None));
        assert!(chosen(&m).is_empty());
        let (m, _) = update(m, Msg::Pick(Pick::All));
        assert_eq!(chosen(&m).len(), 3);
        let (m, _) = update(m, Msg::Pick(Pick::Npu));
        assert_eq!(chosen(&m), vec!["a-800x608-fp16.rknn", "b.rknn"]);
        let gone = Model { selected: Some(vec!["없는.rknn".into(), "b.rknn".into()]), ..with(idle()) };
        assert_eq!(chosen(&gone), vec!["b.rknn"]);
        assert!(chosen(&Model::default()).is_empty(), "상태를 받기 전에는 없음");
    }

    fn ui_reply(m: Model, body: &str) -> Model {
        update(m, Msg::Reply { path: UI_PATH.into(), req: Py::Null, body: p(body) }).0
    }

    #[test]
    fn remembered_choice_comes_back_on_open() {
        let (m, _) = update(Model { st: idle(), ..Model::default() }, Msg::Open);
        let m = ui_reply(m, r#"{"models": ["b.rknn", "a-800x608.onnx"], "repeat": 10}"#);
        assert_eq!((m.selected.clone(), m.repeat), (Some(vec!["b.rknn".to_string(), "a-800x608.onnx".to_string()]), 10));
        assert_eq!(chosen(&m), vec!["b.rknn", "a-800x608.onnx"], "모델 목록의 차례로");
        assert_eq!(screen(&m).repeat, 10);
        let (_, a) = update(m, Msg::Run("current"));
        assert_eq!(a, vec![Action::new("/api/compare", p(r#"{"kind": "current", "models": ["b.rknn", "a-800x608.onnx"], "repeat": 10}"#))]);
        let m = ui_reply(with(idle()), r#"{"models": null, "repeat": 3}"#);
        assert_eq!((m.selected.clone(), m.repeat, chosen(&m)), (None, 3, vec!["a-800x608-fp16.rknn".to_string(), "b.rknn".to_string()]));
        let m = ui_reply(with(idle()), r#"{"models": [], "repeat": 1}"#);
        assert_eq!((m.selected.clone(), m.repeat, chosen(&m).len()), (Some(vec![]), 1, 0));
    }

    #[test]
    fn remembered_models_that_are_gone_are_not_used() {
        let m = ui_reply(with(idle()), r#"{"models": ["없어진 모델.rknn", "b.rknn"], "repeat": 5}"#);
        assert_eq!(chosen(&m), vec!["b.rknn"]);
        let rows = screen(&m).models;
        assert_eq!(rows.iter().filter(|r| r.checked).map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["b.rknn"]);
        let (m, a) = update(m, Msg::Toggle("a-800x608.onnx".into()));
        assert_eq!(a, vec![Action::new(UI_PATH, p(r#"{"models": ["b.rknn", "a-800x608.onnx"]}"#))]);
        assert_eq!(m.selected, Some(vec!["b.rknn".to_string(), "a-800x608.onnx".to_string()]));
        let m = ui_reply(with(idle()), r#"{"models": ["없어진 모델.rknn"], "repeat": 3}"#);
        let (m, a) = update(m, Msg::Run("current"));
        assert!(a.is_empty());
        assert_eq!(m.msg, PICK_ONE_TEXT);
    }

    #[test]
    fn odd_remembered_values_keep_the_defaults() {
        for body in [r#"{"ok": true}"#, "null", "[]", "3", r#"{"error": "그 비교가 없습니다", "models": ["b.rknn"], "repeat": 10}"#, r#"{"models": "b.rknn", "repeat": "10"}"#, r#"{"models": 3, "repeat": 7}"#, r#"{"repeat": 0}"#, r#"{"repeat": 3.0}"#, r#"{"repeat": 99999999999999999999999}"#] {
            let m = ui_reply(with(idle()), body);
            assert_eq!((m.selected.clone(), m.repeat), (None, 3), "{body}");
        }
        let m = ui_reply(with(idle()), r#"{"models": ["b.rknn", 3, null], "repeat": 7}"#);
        assert_eq!((m.selected.clone(), m.repeat), (Some(vec!["b.rknn".to_string()]), 3));
        let m = ui_reply(with(idle()), r#"{"models": null, "repeat": 5}"#);
        assert_eq!((m.selected.clone(), m.repeat), (None, 5));
    }

    #[test]
    fn a_choice_made_before_the_remembered_one_arrives_wins() {
        let (m, _) = update(Model { st: idle(), ..Model::default() }, Msg::Open);
        let (m, _) = update(m, Msg::Repeat(5));
        assert!(m.ui_touched);
        let m = ui_reply(m, r#"{"models": ["b.rknn"], "repeat": 10}"#);
        assert_eq!((m.selected.clone(), m.repeat), (None, 5), "늦게 온 답으로 덮지 않는다");
        let before = ui_reply(with(idle()), r#"{"models": ["b.rknn"], "repeat": 10}"#);
        let (after, a) = update(before.clone(), Msg::Reply { path: UI_PATH.into(), req: p(r#"{"repeat": 1}"#), body: p(r#"{"ok": true, "models": [], "repeat": 1}"#) });
        assert_eq!(after, before);
        assert!(a.is_empty());
    }

    #[test]
    fn choices_are_saved_when_they_change() {
        let m = with(idle());
        let (m, a) = update(m, Msg::Toggle("b.rknn".into()));
        assert_eq!(a, vec![Action::new("/api/compare/ui", p(r#"{"models": ["a-800x608-fp16.rknn"]}"#))]);
        let (m, a) = update(m, Msg::Pick(Pick::None));
        assert_eq!(a, vec![Action::new(UI_PATH, p(r#"{"models": []}"#))]);
        let (m, a) = update(m, Msg::Pick(Pick::All));
        assert_eq!(a, vec![Action::new(UI_PATH, p(r#"{"models": ["a-800x608-fp16.rknn", "b.rknn", "a-800x608.onnx"]}"#))]);
        let (m, a) = update(m, Msg::Pick(Pick::Npu));
        assert_eq!(a, vec![Action::new(UI_PATH, p(r#"{"models": ["a-800x608-fp16.rknn", "b.rknn"]}"#))]);
        for n in REPEATS {
            let (m2, a) = update(m.clone(), Msg::Repeat(n));
            assert_eq!(a, vec![Action::new(UI_PATH, pairs(vec![("repeat", n.into())]))]);
            assert_eq!(m2.repeat, n);
        }
        for n in [0, 2, 7, 11, -1, i64::MAX] {
            let (m2, a) = update(m.clone(), Msg::Repeat(n));
            assert!(a.is_empty(), "고르기 칸에 없는 값은 받지도 저장하지도 않는다: {n}");
            assert_eq!(m2, m);
        }
    }

    #[test]
    fn a_page_opened_without_open_still_asks_the_remembered_choice_once() {
        let (m, a) = update(Model { open: true, ..Model::default() }, Msg::Tick(1.0));
        assert_eq!(a, vec![Action::new(UI_PATH, Py::Null), Action::new("/api/compare", Py::Null)]);
        assert!(m.ui_asked && m.waiting);
        let (m, a) = update(m, Msg::Tick(1.1));
        assert!(a.is_empty());
        let (m, _) = state_reply(m, idle());
        let (_, a) = update(m, Msg::Tick(3.0));
        assert_eq!(a, vec![Action::new("/api/compare", Py::Null)]);
        let (m, a) = update(Model { open: true, waiting: true, ..Model::default() }, Msg::Tick(1.0));
        assert_eq!(a, vec![Action::new(UI_PATH, Py::Null)]);
        assert!(m.ui_asked);
        let (m, a) = update(Model::default(), Msg::Tick(1.0));
        assert!(a.is_empty() && !m.ui_asked);
        let fresh = Model { open: true, waiting: true, asked_at: Some(1.0), ..Model::default() };
        assert_eq!(next_tick(&fresh, 1.0), Some(0.0));
        assert_eq!(next_tick(&Model { ui_asked: true, ..fresh }, 1.0), Some(POLL_LOST));
        assert_eq!(next_tick(&Model::default(), 1.0), None);
    }

    #[test]
    fn open_asks_state_and_tick_polls() {
        let (m, a) = update(Model::default(), Msg::Open);
        assert_eq!(a, vec![Action::new("/api/compare/ui", Py::Null), Action::new("/api/compare", Py::Null)], "처음 열 때는 기억해 둔 고른 것부터 묻는다");
        assert!(m.open && m.waiting && m.ui_asked);
        let (again, a) = update(Model { open: false, ..m.clone() }, Msg::Open);
        assert_eq!(a, vec![Action::new("/api/compare", Py::Null)]);
        assert!(again.ui_asked);
        let (m, a) = update(m, Msg::Tick(10.0));
        assert!(a.is_empty());
        let (m, a) = update(m, Msg::Tick(12.0));
        assert!(a.is_empty());
        let (m, a) = state_reply(m, idle());
        assert!(a.is_empty() && !m.waiting);
        let (m, a) = update(m, Msg::Tick(11.0));
        assert!(a.is_empty());
        let (m, a) = update(m, Msg::Tick(11.5));
        assert_eq!(a.len(), 1);
        let (m, _) = state_reply(m, set(&idle(), "busy", "true"));
        let (m, a) = update(m, Msg::Tick(11.8));
        assert!(a.is_empty());
        let (m, a) = update(m, Msg::Tick(11.9));
        assert_eq!(a.len(), 1);
        let (m, a) = update(m, Msg::Tick(17.0));
        assert!(a.is_empty() && !m.waiting);
        let (m, a) = update(m, Msg::Tick(17.01));
        assert_eq!(a.len(), 1);
        let (_, a) = update(Model { open: false, ..m.clone() }, Msg::Tick(99.0));
        assert!(a.is_empty());
        let (_, a) = update(Model { waiting: false, ..m }, Msg::Tick(f64::NAN));
        assert!(a.is_empty());
    }

    #[test]
    fn run_sends_kind_models_repeat() {
        let m = with(idle());
        let (m, a) = update(m, Msg::Run("current"));
        assert_eq!(a, vec![Action::new("/api/compare", p(r#"{"kind": "current", "models": ["a-800x608-fp16.rknn", "b.rknn"], "repeat": 3}"#))]);
        let (m, _) = update(m, Msg::Repeat(10));
        let (m, _) = update(m, Msg::Repeat(7));
        assert_eq!(m.repeat, 10, "고르기 칸에 없는 값은 받지 않는다");
        let (m, _) = update(m, Msg::Pick(Pick::None));
        let (m, a) = update(m, Msg::Run("bench"));
        assert!(a.is_empty());
        assert_eq!(m.msg, PICK_ONE_TEXT);
        for (k, v) in [("busy", "true"), ("can_control", "false")] {
            let (m, a) = update(with(set(&idle(), k, v)), Msg::Run("current"));
            assert!(a.is_empty() && m.msg.is_empty());
        }
        let m = Model { asked_at: Some(5.0), msg: "앞 글".into(), ..with(idle()) };
        let (m2, _) = update(m.clone(), Msg::Reply { path: "/api/compare".into(), req: p(r#"{"kind": "current"}"#), body: p(r#"{"error": "카메라 화면이 없습니다"}"#) });
        assert_eq!(m2.msg, "카메라 화면이 없습니다");
        let (m2, _) = update(m, Msg::Reply { path: "/api/compare".into(), req: p(r#"{"kind": "current"}"#), body: p(r#"{"ok": true, "id": 3}"#) });
        assert_eq!((m2.msg.as_str(), m2.asked_at), ("", None));
        let (_, a) = update(m2, Msg::Tick(5.1));
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn picked_photo_file_is_uploaded() {
        let m = with(idle());
        let (m, a) = update(m, Msg::PickOpen);
        assert!(m.pick_open && a.is_empty());
        let (m, a) = update(m, Msg::PickClose);
        assert!(!m.pick_open && a.is_empty() && m.msg.is_empty());
        let (m, _) = update(m, Msg::PickOpen);
        let (m, a) = update(m, Msg::Picked("/data/사진 1.jpg".into()));
        assert_eq!(a, vec![Action::new("/api/compare/upload?models=a-800x608-fp16.rknn%2Cb.rknn&repeat=3", p(r#"{"path": "/data/사진 1.jpg", "name": "사진 1.jpg"}"#))]);
        assert_eq!(m.msg, "사진 올리는 중: 사진 1.jpg");
        assert!(!m.pick_open);
        let (m, _) = update(m, Msg::Reply { path: a[0].path.clone(), req: a[0].body.clone(), body: p(r#"{"error": "사진을 읽을 수 없습니다 (JPG·PNG 사진만 됩니다)"}"#) });
        assert_eq!(m.msg, "사진을 읽을 수 없습니다 (JPG·PNG 사진만 됩니다)");
        let (m, _) = update(with(set(&idle(), "busy", "true")), Msg::PickOpen);
        assert!(!m.pick_open);
        let (m, _) = update(with(set(&idle(), "can_control", "false")), Msg::PickOpen);
        assert!(!m.pick_open);
    }

    #[test]
    fn picked_photo_file_follows_the_page_rules() {
        let m = Model { pick_open: true, ..with(set(&idle(), "can_control", "false")) };
        let (m, a) = update(m, Msg::Picked("/a.jpg".into()));
        assert!(a.is_empty() && !m.pick_open && m.msg.is_empty());
        let m = Model { pick_open: true, selected: Some(vec![]), ..with(idle()) };
        let (m, a) = update(m, Msg::Picked("/a.jpg".into()));
        assert!(a.is_empty() && !m.pick_open);
        assert_eq!(m.msg, PICK_ONE_TEXT);
        let m = Model { pick_open: true, ..with(set(&idle(), "busy", "true")) };
        let (m, a) = update(m, Msg::Picked("/a.jpg".into()));
        assert_eq!(a.len(), 1);
        assert!(a[0].path.starts_with("/api/compare/upload?"));
        assert_eq!(m.msg, "사진 올리는 중: a.jpg");
        let (m, _) = update(Model { pick_open: true, ..with(idle()) }, Msg::Back);
        assert!(!m.pick_open && !m.open);
        let (m, _) = update(Model { pick_open: true, open: false, ..with(idle()) }, Msg::Open);
        assert!(!m.pick_open && m.open);
    }

    #[test]
    fn next_tick_tells_when_a_tick_will_do_something() {
        assert_eq!(next_tick(&Model { open: false, ..with(idle()) }, 3.0), None);
        assert_eq!(next_tick(&with(idle()), f64::NAN), None);
        assert_eq!(next_tick(&with(idle()), f64::INFINITY), None);
        assert_eq!(next_tick(&Model { waiting: true, asked_at: None, ..with(idle()) }, 3.0), Some(0.0));
        assert_eq!(next_tick(&Model { waiting: false, asked_at: None, ..with(idle()) }, 3.0), Some(0.0));
        let wait = Model { waiting: true, asked_at: Some(10.0), ..with(idle()) };
        assert_eq!(next_tick(&wait, 10.0), Some(POLL_LOST));
        assert_eq!(next_tick(&wait, 12.0), Some(3.0));
        assert_eq!(next_tick(&wait, 15.0), Some(0.0));
        assert_eq!(next_tick(&wait, 99.0), Some(0.0), "지났으면 0 (음수가 아니다)");
        let rest = Model { waiting: false, asked_at: Some(10.0), ..with(idle()) };
        assert_eq!(next_tick(&rest, 10.0), Some(POLL_IDLE));
        assert_eq!(next_tick(&rest, 11.0), Some(0.5));
        assert_eq!(next_tick(&rest, 11.5), Some(0.0));
        let run = Model { waiting: false, asked_at: Some(0.0), ..with(set(&idle(), "busy", "true")) };
        assert_eq!(next_tick(&run, 0.0), Some(POLL_BUSY));
        assert_eq!(next_tick(&run, 0.25), Some(POLL_BUSY - 0.25));
        assert_eq!(next_tick(&run, 0.5), Some(0.0));
        assert_eq!(next_tick(&rest, 9.0), Some(0.0));
        assert_eq!(next_tick(&Model { waiting: true, asked_at: Some(f64::NAN), ..with(idle()) }, 1.0), Some(0.0));
    }

    #[test]
    fn next_tick_agrees_with_update() {
        for busy in ["false", "true"] {
            for waiting in [false, true] {
                for asked in [None, Some(0.0), Some(7.25)] {
                    let m = Model { waiting, asked_at: asked, ..with(set(&idle(), "busy", busy)) };
                    for now in [7.25, 7.3, 7.7, 8.0, 9.0, 12.0, 12.25, 12.3, 40.0] {
                        let left = next_tick(&m, now).unwrap();
                        if left > 0.01 {
                            let (same, acts) = update(m.clone(), Msg::Tick(now + left - 0.01));
                            assert!(same == m && acts.is_empty(), "{busy} {waiting} {asked:?} {now}: 아직 할 일이 없어야 한다");
                        }
                        let (after, _) = update(m.clone(), Msg::Tick(now + left + 0.001));
                        assert!(after != m, "{busy} {waiting} {asked:?} {now}: {left} 초 뒤에는 할 일이 있어야 한다");
                    }
                }
            }
        }
    }

    #[test]
    fn release_use_and_their_replies() {
        let m = with(idle());
        let (m, a) = update(m, Msg::Release);
        assert_eq!(a, vec![Action::bare("/api/compare/release")]);
        let reply = |m: Model, path: &str, req: &str, body: &str| update(m, Msg::Reply { path: path.into(), req: p(req), body: p(body) }).0;
        assert_eq!(reply(m.clone(), "/api/compare/release", "{}", r#"{"ok": true}"#).msg, RELEASED_TEXT);
        assert_eq!(reply(m.clone(), "/api/compare/release", "{}", r#"{"ok": false}"#).msg, RELEASE_LATER_TEXT);
        let (m, a) = update(m, Msg::Use("a-800x608-fp16.rknn".into()));
        assert_eq!(a, vec![Action::new("/api/settings", p(r#"{"model": "a-800x608-fp16.rknn"}"#))]);
        assert_eq!(reply(m.clone(), "/api/settings", r#"{"model": "a-800x608-fp16.rknn"}"#, r#"{"ok": true}"#).msg, "검사 모델을 a(으)로 바꿨습니다");
        assert_eq!(reply(m.clone(), "/api/settings", r#"{"model": ""}"#, r#"{"ok": true}"#).msg, AUTO_MODEL_TEXT);
        assert_eq!(reply(m.clone(), "/api/settings", r#"{"model": "x"}"#, r#"{"error": "모델이 없습니다"}"#).msg, "모델이 없습니다");
        assert_eq!(reply(m.clone(), "/api/settings", r#"{"conf": 0.2}"#, r#"{"ok": true}"#).msg, "");
        assert_eq!(reply(Model { open: false, ..m.clone() }, "/api/compare/release", "{}", r#"{"ok": true}"#).msg, "");
        let (_, a) = update(with(set(&idle(), "can_control", "false")), Msg::Use("b.rknn".into()));
        assert!(a.is_empty());
    }

    #[test]
    fn back_releases_only_when_models_are_held() {
        let (m, a) = update(with(idle()), Msg::Back);
        assert!(!m.open && a.is_empty(), "올린 모델이 없으면 그냥 나간다");
        let (m, a) = update(with(set(&idle(), "loaded", r#"["b.rknn"]"#)), Msg::Back);
        assert!(!m.open);
        assert_eq!(a, vec![Action::bare("/api/compare/release")]);
        let (_, a) = update(with(set(&idle(), "busy", "true")), Msg::Back);
        assert_eq!(a.len(), 1, "비교 중이면 끝나고 내리게 한다");
        let (_, a) = update(with(set(&set(&idle(), "busy", "true"), "can_control", "false")), Msg::Back);
        assert!(a.is_empty());
        let z = Zoom { key: "m0".into(), url: "u".into(), caption: "c".into() };
        let (m, _) = update(Model { zoom: Some(z.clone()), ..with(idle()) }, Msg::Zoom(None));
        assert!(m.zoom.is_none() && m.open);
        let (m, _) = update(Model { zoom: Some(z), ..with(idle()) }, Msg::Back);
        assert!(m.zoom.is_none() && !m.open);
        let (_, a) = update(Model { open: false, ..with(set(&idle(), "busy", "true")) }, Msg::Back);
        assert!(a.is_empty());
    }

    #[test]
    fn a_new_job_drops_the_shapes_of_the_job_before() {
        let (m, _) = state_reply(with(idle()), set(&idle(), "job", FRAME_JOB));
        let pics = p(r#"{"id": 7, "pics": {"m0": {"w": 960, "h": 600, "shapes": []}}}"#);
        let (m, _) = update(m, Msg::Reply { path: "/api/compare/shapes/7".into(), req: Py::Null, body: pics.clone() });
        assert_eq!(m.pics, pics);
        let more = FRAME_JOB.replace(r#""done": 2"#, r#""done": 3"#);
        let (m, a) = state_reply(m, set(&idle(), "job", &more));
        assert_eq!(a, vec![Action::new("/api/compare/shapes/7", Py::Null)]);
        assert_eq!(m.pics, pics);
        let next = FRAME_JOB.replace(r#"{"id": 7,"#, r#"{"id": 8,"#);
        assert_ne!(next, FRAME_JOB);
        let (m, a) = state_reply(m, set(&idle(), "job", &next));
        assert_eq!(a, vec![Action::new("/api/compare/shapes/8", Py::Null)]);
        assert!(m.pics.is_null() && m.pics_for.is_none(), "앞 비교의 표시가 남았다: {:?}", m.pics);
        let (m, _) = update(m, Msg::Reply { path: "/api/compare/shapes/8".into(), req: Py::Null, body: p(r#"{"id": 8, "pics": {}}"#) });
        assert!(!m.pics.is_null());
        let (m, a) = state_reply(Model { open: false, ..m }, set(&idle(), "job", FRAME_JOB));
        assert!(a.is_empty() && m.pics.is_null());
    }

    #[test]
    fn shapes_are_asked_when_the_job_changes() {
        let st = set(&idle(), "job", FRAME_JOB);
        let (m, a) = state_reply(with(idle()), st.clone());
        assert_eq!(a, vec![Action::new("/api/compare/shapes/7", Py::Null)]);
        let (m, a) = state_reply(m, st.clone());
        assert!(a.is_empty());
        let pics = p(r#"{"id": 7, "pics": {"m0": {"w": 960, "h": 600, "shapes": []}}}"#);
        let (m, _) = update(m, Msg::Reply { path: "/api/compare/shapes/7".into(), req: Py::Null, body: pics.clone() });
        assert_eq!(m.pics, pics);
        let (m, a) = state_reply(m, st.clone());
        assert!(a.is_empty());
        let more = FRAME_JOB.replace(r#""done": 2"#, r#""done": 3"#);
        let (m, a) = state_reply(m, set(&idle(), "job", &more));
        assert_eq!(a.len(), 1);
        let (m, _) = update(m, Msg::Reply { path: "/api/compare/shapes/6".into(), req: Py::Null, body: p(r#"{"id": 6, "pics": {}}"#) });
        assert_eq!(m.pics, pics);
        let (m, a) = state_reply(m, set(&idle(), "job", &more));
        assert_eq!(a.len(), 1);
        let (m, _) = update(m, Msg::Reply { path: "/api/compare/shapes/7".into(), req: Py::Null, body: p(r#"{"error": "그 비교가 없습니다"}"#) });
        let (m, a) = state_reply(m, set(&idle(), "job", &more));
        assert_eq!(a.len(), 1);
        let (m, _) = state_reply(m, idle());
        assert!(m.lost && m.pics.is_null());
        assert_eq!(screen(&m).main, Main::Empty(vec![sp(LOST_TEXT, St::Muted)]));
        let (m2, _) = state_reply(m.clone(), p(r#"{"error": "x"}"#));
        assert_eq!(m2.st, m.st);
    }

    #[test]
    fn side_texts() {
        let s = screen(&with(idle()));
        assert_eq!(plain(&s.status), "검사 모델: b · 신뢰도 하한 0.15 · 자동으로 · 나사 자리: PART-01 1면");
        assert_eq!(s.status[4].st, St::Link);
        assert_eq!(s.reference_at.map(|i| s.status[i].text.as_str()), Some("나사 자리: PART-01 1면"));
        assert_eq!((s.models[0].name.as_str(), s.models[0].short.as_str()), ("a-800x608-fp16.rknn", "a"), "모델 줄의 풀이 글은 파일 이름 그대로, 보이는 글은 줄인 이름");
        assert!(s.can_run && !s.can_last && !s.view_only);
        assert_eq!(s.loaded, "메모리에 올린 모델 없음");
        assert_eq!((s.bar, s.step.as_str()), (0.0, "-"));
        assert_eq!(s.camera, "사진 폴더 1/6: cam_01.jpg");
        assert_eq!(s.models.len(), 3);
        assert_eq!((s.models[0].short.as_str(), s.models[0].tier.clone(), s.models[0].checked, s.models[0].active), ("a", Some(sp("기본", St::Tag(Tag::Main))), true, false));
        assert_eq!((s.models[1].tier.clone(), s.models[1].active), (Some(sp("비교", St::Tag(Tag::Plain))), true));
        assert_eq!((s.models[2].tier.clone(), s.models[2].checked), (Some(sp("CPU", St::Tag(Tag::Cpu))), false));
        assert_eq!(s.main, Main::Empty(empty_hint()));
        let st = set(&set(&idle(), "active", r#""""#), "reference", r#""""#);
        assert_eq!(plain(&screen(&with(st.clone())).status), "검사 모델: 없음 · 신뢰도 하한 0.15");
        assert_eq!(screen(&with(st)).reference_at, None, "나사 자리 글이 없으면 풀이 글도 없다");
        let st = set(&set(&idle(), "loaded", r#"["a", "b"]"#), "has_last", "true");
        let s = screen(&with(st));
        assert_eq!(s.loaded, "메모리에 올린 모델 2개 (10분 동안 안 쓰면 내림)");
        assert!(s.can_last);
        let s = screen(&with(set(&idle(), "can_control", "false")));
        assert!(s.view_only && !s.can_run);
        assert_eq!(plain(&s.status), "검사 모델: b · 신뢰도 하한 0.15 · 나사 자리: PART-01 1면");
        assert!(!screen(&with(set(&set(&idle(), "busy", "true"), "has_last", "true"))).can_last);
        let s = screen(&Model::default());
        assert_eq!((plain(&s.status).as_str(), s.loaded.as_str(), s.camera.as_str(), s.view_only), ("-", "-", "-", false));
        assert_eq!(s.reference_at, None);
    }

    #[test]
    fn notes_only_for_models_with_something_written() {
        let n = notes(&idle());
        assert_eq!(n.len(), 2);
        assert_eq!((n[0].name.as_str(), n[0].line.as_str(), n[0].note.as_str()), ("a", "만들 때 적어 둔 기준 사진 점수: 17/17 잘못 4 (예시)", "처음 모델"));
        assert_eq!((n[1].name.as_str(), n[1].line.as_str(), n[1].note.as_str()), ("a", "만들 때 적어 둔 기준 사진 점수: - · 원본 a.pt", ""));
        assert!(notes(&Py::Null).is_empty());
    }

    #[test]
    fn frame_job_view() {
        let st = set(&idle(), "job", FRAME_JOB);
        let s = screen(&with(st.clone()));
        assert_eq!((s.bar, s.step.as_str()), (67.0, "b 측정 (2/3) · 67%"));
        let Main::Job(j) = &s.main else { panic!("비교가 있어야 한다") };
        assert_eq!((j.title.as_str(), j.state.as_str(), j.right.as_str()), ("지금 화면", "비교 중", "10:20:30"));
        assert_eq!(plain(&j.sub), "지금 화면 · 사진 폴더 6/6: cam_06.jpg · 1280x800 · 신뢰도 하한 0.15 · 3번 측정한 가운데 값 · 나사 자리: PART-01 1면 · 기준 모델: b [비교] (검사 중)");
        assert!(j.errors.is_empty());
        let Body::Frame { rows, tiles } = &j.body else { panic!("한 화면 비교") };
        assert_eq!(rows.len(), 3);
        let FrameCells::Done { found, vs, angle, bar, infer, pre, post, range, load, use_ } = &rows[0].cells else { panic!("측정한 줄") };
        assert_eq!((rows[0].name.as_str(), rows[0].active), ("a", false));
        assert_eq!((plain(found).as_str(), plain(vs).as_str(), plain(angle).as_str()), ("6 / 4", "4 같음 · +2 · −1", "읽음 1 · 못 읽음 5 · 최대 65°"));
        assert_eq!((vs[4].clone(), vs[5].clone()), (sp("−", St::Ng), sp("1", St::NgBold)), "빼기표는 보통 굵기 (굵은 글꼴에 없는 글자)");
        assert_eq!(*bar, Bar { px: 120.0, cpu: false, text: "300 ms".into() });
        assert_eq!((infer.as_str(), pre.as_str(), post.as_str(), range.as_str(), load.as_str(), *use_), ("270", "20.2", "2.4", "300~351", "800", Use::Button));
        let FrameCells::Done { found, vs, angle, bar, infer, range, load, use_, .. } = &rows[1].cells else { panic!("측정한 줄") };
        assert!(rows[1].active);
        assert_eq!((plain(found).as_str(), plain(vs).as_str(), plain(angle).as_str()), ("4", "기준", "읽음 0"));
        assert_eq!((bar.px, bar.text.as_str(), infer.as_str(), range.as_str(), load.as_str(), *use_), (40.0, "100.0 ms", "-", "-", "-", Use::Active));
        assert_eq!(rows[2].cells, FrameCells::Wide(sp("기다리는 중…", St::Muted)));
        assert_eq!(rows[2].tier, Some(sp("CPU", St::Tag(Tag::Cpu))));
        assert_eq!(tiles.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["orig", "m0", "m1"]);
        assert!(tiles.iter().all(|t| t.url == "/api/compare/img/7/orig.jpg"), "모델마다의 그림도 바탕 사진은 하나");
        assert_eq!((tiles[0].name.as_str(), plain(&tiles[0].right)), ("원본", "1280x800".to_string()));
        assert_eq!((tiles[1].name.as_str(), plain(&tiles[1].right), tiles[1].caption.as_str()), ("a", "6개 · 300 ms".to_string(), "a · 찾은 나사 6개 · 300 ms"));
        let done = FRAME_JOB.replace(r#""status": "running""#, r#""status": "done""#).replace(r#""seconds": null"#, r#""seconds": 10.9"#);
        let s = screen(&with(set(&idle(), "job", &done)));
        assert_eq!((s.bar, s.step.as_str()), (100.0, "끝 · 10.9초 걸림"));
        let Main::Job(j) = &s.main else { panic!() };
        assert_eq!((j.state.as_str(), j.right.as_str()), ("끝", "10:20:30 · 10.9초"));
        let Body::Frame { rows, .. } = &j.body else { panic!() };
        assert_eq!(rows[2].cells, FrameCells::Wide(sp("-", St::Muted)));
        assert_eq!((rows[0].tip.as_str(), rows[2].tip.as_str()), (rows[0].model.as_str(), ""));
        assert!(rows[0].tip.ends_with(".rknn") || rows[0].tip.ends_with(".onnx"));
        let bad = FRAME_JOB.replace(r#""status": "running""#, r#""status": "error""#).replace(r#""error": "", "base""#, r#""error": "카메라가 끊겼습니다", "base""#).replace(r#""save_error": """#, r#""save_error": "저장 한도가 찼습니다""#);
        let s = screen(&with(set(&idle(), "job", &bad)));
        assert_eq!((s.bar, s.step.as_str()), (100.0, "카메라가 끊겼습니다"));
        let Main::Job(j) = &s.main else { panic!() };
        assert_eq!(j.state, "오류");
        assert_eq!(j.errors, ["카메라가 끊겼습니다", "저장 한도가 찼습니다"]);
        let s = screen(&with(set(&st, "can_control", "false")));
        let Main::Job(j) = &s.main else { panic!() };
        let Body::Frame { rows, .. } = &j.body else { panic!() };
        assert!(matches!(&rows[0].cells, FrameCells::Done { use_: Use::None, .. }));
    }

    #[test]
    fn frame_job_without_lines() {
        let rows_of = |job: &str| {
            let s = screen(&with(set(&idle(), "job", job)));
            let Main::Job(j) = s.main else { panic!() };
            let Body::Frame { rows, .. } = j.body else { panic!() };
            rows
        };
        let job = r#"{"id": 1, "kind": "frame", "label": "x", "models": ["a.rknn", "b.rknn"], "repeat": 1, "conf": 0.2, "status": "done", "step": "", "done": 0, "total": 0, "error": "", "base": "", "started": "1", "seconds": 0, "size": null,
            "results": [{"model": "a.rknn", "tier": "", "found": 4, "read": null, "unread": null, "max_angle": null, "ms": {"total": 1, "runs": 1}}]}"#;
        let rows = rows_of(job);
        let FrameCells::Done { angle, .. } = &rows[0].cells else { panic!() };
        assert_eq!((plain(angle).as_str(), label_legend(&rows)), ("-", "나사 옆 글자 = 번호"));
        let line = "나사 옆 글자 = 번호와 펜 선 각도 (시계 방향 +)";
        assert_eq!(label_legend(&rows_of(&job.replace(r#""read": null"#, r#""read": 0"#))), line);
        assert_eq!(label_legend(&[]), line, "아직 끝난 줄이 없다");
    }

    #[test]
    fn frame_row_with_model_error_and_odd_values() {
        let job = r#"{"id": 1, "kind": "odd", "label": "x", "models": ["a.rknn"], "repeat": 1, "conf": 0.2, "status": "done", "step": "", "done": 0, "total": 0, "error": "", "base": "", "started": "1", "seconds": 0, "size": null,
            "results": [{"model": "a.rknn", "info": {}, "tier": "", "error": "모델을 읽을 수 없습니다"}, {"model": "c.rknn", "tier": "시험", "found": 0, "read": 0, "ms": {"total": 0, "runs": 1}}]}"#;
        let s = screen(&with(set(&idle(), "job", job)));
        assert_eq!(s.step, "끝 · 0초 걸림");
        let Main::Job(j) = &s.main else { panic!() };
        assert_eq!((j.title.as_str(), j.right.as_str()), ("odd", "1 · 0초"), "모르는 종류는 그 이름 그대로, 0초도 적는다");
        assert_eq!(plain(&j.sub), "x · 신뢰도 하한 0.2 · 1번 측정한 가운데 값");
        let Body::Frame { rows, tiles } = &j.body else { panic!() };
        assert_eq!(rows[0].cells, FrameCells::Wide(sp("모델을 읽을 수 없습니다", St::Fg)));
        assert_eq!(rows[0].tier, None);
        assert_eq!(rows[0].tip, "a.rknn", "결과와 인식 시간 표는 오류 줄에도 풀이 글이 있다");
        let FrameCells::Done { vs, bar, infer, load, .. } = &rows[1].cells else { panic!() };
        assert_eq!(rows[1].tier, Some(sp("시험", St::Tag(Tag::Plain))));
        assert_eq!((plain(vs).as_str(), bar.px, bar.text.as_str(), infer.as_str(), load.as_str()), ("-", 0.0, "0.0 ms", "-", "-"));
        assert!(tiles.is_empty(), "크기도 그림도 없으면 타일이 없다");
        assert_eq!(progress(&p(r#"{"status": "running", "step": "준비 중", "done": 0, "total": 0}"#)), (0.0, "준비 중 · 0%".to_string()));
    }

    #[test]
    fn bench_job_view() {
        let st = set(&idle(), "job", BENCH_JOB);
        let s = screen(&with(st));
        let Main::Job(j) = &s.main else { panic!() };
        assert_eq!((j.title.as_str(), j.state.as_str(), j.right.as_str()), ("정답 사진 채점", "끝", "10:40:00 · 11.5초"));
        assert_eq!(plain(&j.sub), "정답 사진 채점 (기준 사진과 labels.json) · 신뢰도 하한 0.15 · 1번 측정한 가운데 값");
        let Body::Bench { rows, photos, matrix } = &j.body else { panic!("채점") };
        let BenchCells::Done { score, extra, noted, noted_tip, same, bar, infer, use_ } = &rows[0].cells else { panic!() };
        assert_eq!((score.as_str(), extra.as_str(), noted.as_str(), plain(same).as_str()), ("10/17", "1", "17/17 잘못 4", "다름 5/5 잘못 1"));
        assert_eq!(noted_tip, "17/17 잘못 4 (예시)");
        assert_eq!((rows[0].tip.as_str(), rows[1].tip.as_str()), (rows[0].model.as_str(), ""));
        assert_eq!((bar.px, bar.text.as_str(), infer.as_str(), *use_), (120.0, "320 ms", "280", Use::Button));
        assert_eq!(rows[1].cells, BenchCells::Wide(sp("모델을 읽을 수 없습니다", St::Fg)));
        assert_eq!(photos, &["001", "004"]);
        assert_eq!(matrix.len(), 1, "오류 난 모델은 사진별 표에 없다");
        let c: Vec<&PhotoCell> = matrix[0].cells.iter().flatten().collect();
        assert_eq!((c[0].text.as_str(), c[0].look), ("5/5 · 잘못 1 · 310ms", CellLook::Extra));
        assert_eq!((c[1].text.as_str(), c[1].look), ("5/12 · 잘못 0 · 331ms", CellLook::Miss));
        assert_eq!(c[1].zoom, Zoom { key: "b1_0".into(), url: "/api/compare/img/9/b1.jpg".into(), caption: "a · 사진 004 · 5/12 잘못 0 · 331 ms".into() });
        let running = BENCH_JOB.replace(r#""status": "done""#, r#""status": "running""#).replace(r#", {"photo": "004", "hits": 5, "n": 12, "extra": 0, "ms": 331, "img": "/api/compare/img/9/b1_0.jpg"}"#, "");
        let s = screen(&with(set(&idle(), "job", &running)));
        let Main::Job(j) = &s.main else { panic!() };
        let Body::Bench { rows, matrix, .. } = &j.body else { panic!() };
        assert!(matches!(&rows[0].cells, BenchCells::Done { same, .. } if same.is_empty()));
        assert!(matrix[0].cells[0].is_some() && matrix[0].cells[1].is_none());
        let same = BENCH_JOB.replace(r#""same_as_noted": false"#, r#""same_as_noted": true"#);
        let Main::Job(j) = screen(&with(set(&idle(), "job", &same))).main else { panic!() };
        let Body::Bench { rows, .. } = &j.body else { panic!() };
        assert!(matches!(&rows[0].cells, BenchCells::Done { same, .. } if plain(same) == "같음 5/5 잘못 1"));
        let none = BENCH_JOB.replace(r#""same_as_noted": false"#, r#""same_as_noted": null"#).replace(r#""noted": "17/17 잘못 4 (예시)""#, r#""noted": """#);
        let Main::Job(j) = screen(&with(set(&idle(), "job", &none))).main else { panic!() };
        let Body::Bench { rows, .. } = &j.body else { panic!() };
        assert!(matches!(&rows[0].cells, BenchCells::Done { same, noted, noted_tip, .. } if plain(same) == "- 5/5 잘못 1" && noted == "-" && noted_tip.is_empty()));
    }

    #[test]
    fn screen_never_panics_on_odd_state() {
        for t in ["null", "[]", "{}", r#"{"job": 3, "models": 5, "info": [], "loaded": "x"}"#, r#"{"job": {"results": [1, "a", null, {"ms": "x", "cells": 3}], "models": {}, "size": [1], "photos": [null], "kind": "bench"}, "models": [1, null]}"#, r#"{"job": {"results": [{"ms": {"total": "abc"}, "vs_base": 3}], "size": "big"}, "can_control": true}"#] {
            let m = with(p(t));
            let _ = screen(&m);
            let _ = chosen(&m);
            for msg in [Msg::Run("current"), Msg::Back, Msg::PickOpen, Msg::PickClose, Msg::Picked("/x.jpg".into()), Msg::Pick(Pick::All), Msg::Toggle("x".into()), Msg::Tick(1.0)] {
                let _ = update(m.clone(), msg);
            }
        }
    }
}
