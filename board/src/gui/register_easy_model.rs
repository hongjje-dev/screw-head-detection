//! 쉬운 부품 등록 화면의 상태와 규칙.
//! 화면을 거듭 물어 찾은 나사가 가만히 있는지 본다.
//! 등록, 다시 찍기, 지우기의 요청 순서를 정한다.

use crate::gui::Action;
use crate::gui::records::js::{self, error_of, list, num, text, truthy};
use crate::gui::register::model as rm;
use crate::store::{Dict, Py};
use std::time::{Duration, Instant};

pub use rm::Circle;

pub const TITLE: &str = "대상 부품 등록";
pub const SAVE_TEXT: &str = "등록";
pub const RETAKE_TEXT: &str = "다시 찍기";
pub const DELETE_TEXT: &str = "지우기";
pub const EXPERT_TEXT: &str = "고급";
pub const CLOSE_TEXT: &str = "닫기";
pub const CODE_HINT: &str = "코드";

pub const DRAFT: &str = "/api/define/draft/camera";
pub const SAVE: &str = "/api/define/save";
pub const CLEAR: &str = "/api/define/clear";
pub const PRODUCTS: &str = "/api/products";
pub const LIST: &str = "/api/define/list";
pub const RELEASE: &str = "/api/release";
pub const MARK: &str = "easy";

pub const LIVE_REST: Duration = Duration::from_millis(300);
pub const LIVE_RETRY: Duration = Duration::from_secs(1);
pub const AFTER_SAVE_REST: Duration = Duration::from_millis(1500);
pub const POLL_GIVE_UP: Duration = Duration::from_secs(10);
pub const FRESH: Duration = Duration::from_secs(2);
pub const PEND_MAX: Duration = Duration::from_secs(2);
pub const FAILS_SHOWN: u32 = 3;
pub const DELETE_ARM: Duration = Duration::from_secs(5);
pub const MIN_GAP: Duration = Duration::from_millis(600);
pub const RELEASE_EVERY: Duration = Duration::from_secs(1);
pub const NEAR: f64 = 0.3;
pub const MOVED: f64 = 1.0;
pub const FACES_MAX: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub id: i128,
    pub size: [f64; 2],
    pub photo: String,
    pub raw: Vec<Circle>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Poll {
    #[default]
    None,
    Good {
        draft: Draft,
        shown: Vec<Circle>,
        steady: bool,
        at: Instant,
    },
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Src {
    Draft(Draft),
    Saved,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sel {
    Live { face: Option<usize> },
    Still { face: usize, src: Src },
}

impl Default for Sel {
    fn default() -> Sel {
        Sel::Live { face: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    NoCode,
    New,
    Known,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm {
    Delete(usize),
    Close,
    Tile(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pend {
    Freeze { fx: f64, fy: f64, near: f64, at: Instant },
    Save { at: Instant },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Keep,
    Saved(usize),
    Next,
    Free,
    Live(usize),
    AfterClear(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum After {
    Poll,
    Gone,
    Grow { from: Option<usize> },
    Look { from: Option<usize> },
    Saved { from: Option<usize> },
    PutBack { go: Go },
    Cleared { face: usize },
    Shrunk,
    List { go: Go },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub face: usize,
    pub circles: Vec<Circle>,
    pub draft: Option<i128>,
    pub raw: Option<Vec<Circle>>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Model {
    pub open: bool,
    pub under: bool,
    pub code: String,
    pub field: String,
    pub field_focus: bool,
    pub kind: Kind,
    pub fresh: bool,
    pub info: Option<Py>,
    pub sel: Sel,
    pub circles: Vec<Circle>,
    pub live: Poll,
    pub prev: Option<Vec<Circle>>,
    pub live_out: Option<Instant>,
    pub rest_until: Option<Instant>,
    pub fails: u32,
    pub poll_err: String,
    pub unrest: u32,
    pub guard: Option<Vec<Circle>>,
    pub pend: Option<Pend>,
    pub busy: bool,
    pub job: Option<Job>,
    pub arm: Option<(Arm, Instant)>,
    pub err: String,
    pub ask: Option<(String, Box<Msg>)>,
    pub wait: Vec<(u64, After)>,
    pub next: u64,
    pub release_at: Option<Instant>,
    pub cam_ok: bool,
    pub focus_code: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open { code: String },
    Tick { now: Instant, cam_ok: bool },
    Held(Instant),
    CodeTyped(String),
    CodeFocus(bool),
    CodeDone,
    CodeEsc,
    PicPress { fx: f64, fy: f64, near: f64, now: Instant },
    Tile(usize, Instant),
    Save { now: Instant, ok: bool },
    Retake(Instant),
    Delete { now: Instant, ok: bool },
    Expert(Instant),
    Close(Instant),
    ExpertClosed,
    Confirm(bool, Instant),
    Reply { id: u64, body: Py, now: Instant },
}

fn since(t: Instant, now: Instant) -> Duration {
    now.saturating_duration_since(t)
}

pub fn code_typed(raw: &str) -> String {
    raw.chars().map(|c| c.to_ascii_uppercase()).filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '-').take(12).collect()
}

pub fn kind_of(code: &str, st: &Py) -> Kind {
    if code.is_empty() {
        Kind::NoCode
    } else if list(st.at("products")).iter().any(|p| p.at("code").as_str() == Some(code)) {
        Kind::Known
    } else {
        Kind::New
    }
}

pub fn cur_code(st: &Py) -> String {
    st.at("product").at("code").as_str().unwrap_or("").to_string()
}

fn circles_from(v: &Py) -> Option<Vec<Circle>> {
    list(v).iter().map(|c| {
        let l = list(c);
        let c = [l.first()?.finite_num()?, l.get(1)?.finite_num()?, l.get(2)?.finite_num()?];
        Some(c)
    }).collect()
}

pub fn draft_of(body: &Py) -> Option<Draft> {
    let id = body.at("draft").as_int()?;
    let s = list(body.at("size"));
    let size = [s.first()?.finite_num()?, s.get(1)?.finite_num()?];
    if !(size[0] > 0.0 && size[1] > 0.0) || body.at("circles").as_list().is_none() {
        return None;
    }
    Some(Draft { id, size, photo: body.at("photo").as_str()?.to_string(), raw: circles_from(body.at("circles"))? })
}

fn near(c: &Circle, others: &[Circle], size: [f64; 2], lim: f64) -> bool {
    let [w, h] = size;
    others.iter().any(|o| ((c[0] - o[0]) * w).hypot((c[1] - o[1]) * h) <= lim * c[2] * w)
}

pub fn confirmed(prev: &[Circle], cur: &[Circle], size: [f64; 2]) -> Vec<Circle> {
    cur.iter().filter(|c| near(c, prev, size, NEAR)).copied().collect()
}

pub fn steady(prev: &[Circle], cur: &[Circle], size: [f64; 2]) -> bool {
    let (a, b) = (confirmed(prev, cur, size).len(), confirmed(cur, prev, size).len());
    a >= 1 && 2 * a >= cur.len() && 2 * b >= prev.len()
}

pub fn moved(kept: &[Circle], cur: &[Circle], size: [f64; 2]) -> bool {
    2 * kept.iter().filter(|s| near(s, cur, size, MOVED)).count() < kept.len()
}

pub fn defs(m: &Model) -> &[Py] {
    m.info.as_ref().map_or(&[], |i| list(i.at("definitions")))
}

pub fn faces(m: &Model) -> usize {
    defs(m).len()
}

pub fn def(m: &Model, k: usize) -> Option<&Py> {
    k.checked_sub(1).and_then(|i| defs(m).get(i)).filter(|d| truthy(d))
}

fn size_of(d: &Py) -> Option<[f64; 2]> {
    let s = list(d.at("size"));
    let (w, h) = (num(s.first()?), num(s.get(1)?));
    (w > 0.0 && h > 0.0).then_some([w, h])
}

pub fn next_empty(defs: &[Py], faces: usize) -> Option<usize> {
    (1..=faces).find(|k| !defs.get(k - 1).is_some_and(truthy)).or((faces < FACES_MAX).then_some(faces + 1))
}

pub fn faces_after_clear(defs: &[Py], k: usize, faces: usize) -> Option<usize> {
    if k != faces || k <= 1 || defs.get(k - 1).is_some_and(truthy) {
        return None;
    }
    Some((1..k).rev().find(|j| defs.get(j - 1).is_some_and(truthy)).unwrap_or(1))
}

pub fn quiet(error: &str) -> bool {
    ["넣은 사진이 남아 있지 않습니다", "면 번호는 1~", "부품이 없습니다", crate::store::EXISTS_TEXT, "등록된 정의가 없습니다", "이 면에는 면 사진이 없어", "부품 이름을 넣으세요"].iter().any(|p| error.starts_with(p))
}

pub fn unit_question(st: &Py, code: &str, new_faces: usize) -> Option<String> {
    let u = crate::gui::settings::model::open_unit(st)?;
    (code == cur_code(st) && num(u.at("n")) != new_faces as f64).then(|| {
        format!(
            "지금 부품은 {}면 가운데 {}면을 검사했습니다. 면 수를 {new_faces}면으로 바꾸면 여기서 닫히고 1면부터 다시 시작합니다. 바꿀까요? 저장된 기록과 사진은 그대로 남습니다.",
            text(u.at("n")),
            text(u.at("done"))
        )
    })
}

pub fn is_mine(a: &Action) -> bool {
    a.body.at("by").as_str() == Some(MARK) || a.path.split_once('?').is_some_and(|(_, q)| q.split('&').any(|kv| kv == "by=easy"))
}

pub fn id_of(a: &Action) -> Option<u64> {
    let in_path = || a.path.split_once('?')?.1.split('&').find_map(|kv| kv.strip_prefix("n=")?.parse().ok());
    a.body.at("n").as_int().and_then(|n| u64::try_from(n).ok()).or_else(in_path)
}

fn send(m: &mut Model, path: &str, body: Vec<(&str, Py)>, after: After) -> Action {
    m.next += 1;
    m.wait.push((m.next, after));
    let mut d = Dict::new();
    for (k, v) in body {
        d.set(k, v);
    }
    d.set("by", Py::from(MARK));
    d.set("n", Py::Int(m.next as i128));
    Action::new(path, Py::Dict(d))
}

fn send_list(m: &mut Model, after: After) -> Action {
    m.next += 1;
    m.wait.push((m.next, after));
    Action::bare(&format!("{LIST}?product={}&by={MARK}&n={}", js::uri(&m.code), m.next))
}

fn release() -> Action {
    Action::new(RELEASE, Py::Dict(Dict::new().with("by", Py::from(MARK))))
}

fn code_py(m: &Model) -> Py {
    Py::from(m.code.as_str())
}

pub fn polling(m: &Model) -> bool {
    m.open && !m.under && !m.busy && m.cam_ok && m.kind != Kind::NoCode && matches!(m.sel, Sel::Live { .. })
}

pub fn ready(m: &Model, now: Instant) -> bool {
    matches!(m.sel, Sel::Live { face: Some(_) })
        && m.kind != Kind::NoCode
        && !m.field_focus
        && m.guard.is_none()
        && matches!(&m.live, Poll::Good { shown, steady: true, at, .. } if !shown.is_empty() && since(*at, now) <= FRESH)
}

pub fn shown(m: &Model) -> &[Circle] {
    match (&m.sel, &m.live) {
        (Sel::Still { .. }, _) => &m.circles,
        (Sel::Live { .. }, Poll::Good { shown, .. }) => shown,
        _ => &[],
    }
}

pub fn dirty(m: &Model) -> bool {
    match &m.sel {
        Sel::Still { src: Src::Draft(_), .. } => true,
        Sel::Still { face, src: Src::Saved } => !rm::same_circles(&m.circles, &rm::circles_of(def(m, *face))),
        Sel::Live { .. } => false,
    }
}

pub fn retake_of(m: &Model) -> Option<usize> {
    match m.sel {
        Sel::Live { face: Some(k) } if def(m, k).is_some() => Some(k),
        _ => None,
    }
}

pub fn reason(m: &Model) -> &str {
    if !m.err.is_empty() {
        &m.err
    } else if m.fails >= FAILS_SHOWN {
        &m.poll_err
    } else {
        ""
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Buttons {
    pub save: bool,
    pub saving: bool,
    pub retake: bool,
    pub retake_lit: bool,
    pub delete: bool,
    pub delete_red: bool,
    pub expert: bool,
    pub close: bool,
    pub close_red: bool,
    pub field: bool,
    pub tiles: bool,
}

pub fn buttons(m: &Model, ctl: bool, now: Instant) -> Buttons {
    let lock = m.busy || m.pend.is_some() || m.ask.is_some() || m.under;
    let free = !lock && ctl;
    let dirty = dirty(m);
    let save = free
        && match &m.sel {
            Sel::Live { .. } => ready(m, now),
            Sel::Still { src: Src::Draft(_), .. } => !m.circles.is_empty(),
            Sel::Still { face, src: Src::Saved } => dirty && !m.circles.is_empty() && def(m, *face).is_some_and(|d| size_of(d).is_some()),
        };
    let stored = matches!(&m.sel, Sel::Still { face, src: Src::Saved } if def(m, *face).is_some());
    let armed = |a: Arm, limit: Option<Duration>| m.arm.is_some_and(|(x, at)| x == a && limit.is_none_or(|l| since(at, now) <= l));
    Buttons {
        save,
        saving: m.busy || matches!(m.pend, Some(Pend::Save { .. })),
        retake: free && (matches!(m.sel, Sel::Still { .. }) || retake_of(m).is_some()),
        retake_lit: retake_of(m).is_some(),
        delete: free && stored,
        delete_red: matches!(m.sel, Sel::Still { face, .. } if armed(Arm::Delete(face), Some(DELETE_ARM))),
        expert: free && !dirty && (!m.field_focus || m.field == m.code),
        close: !m.busy && m.pend.is_none() && !m.under,
        close_red: armed(Arm::Close, None),
        field: field_free(m, ctl),
        tiles: !lock && !m.field_focus && m.kind != Kind::NoCode,
    }
}

pub fn field_free(m: &Model, ctl: bool) -> bool {
    ctl && !(m.busy || m.pend.is_some() || m.ask.is_some() || m.under) && !dirty(m)
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tile {
    pub k: usize,
    pub url: String,
    pub count: String,
    pub empty: bool,
    pub edged: bool,
    pub dim: bool,
    pub red: bool,
}

pub fn tiles(m: &Model) -> Vec<Tile> {
    let n = match m.kind {
        Kind::NoCode => 0,
        Kind::New => 1,
        Kind::Known if m.info.is_none() => 0,
        Kind::Known => (faces(m) + 1).min(FACES_MAX),
    };
    let target = match m.sel {
        Sel::Live { face } => face,
        Sel::Still { face, .. } => Some(face),
    };
    (1..=n)
        .map(|k| {
            let d = def(m, k);
            let url = d.filter(|d| truthy(d.at("photo"))).map(|d| rm::photo_url(&m.code, k, d)).unwrap_or_default();
            let red = m.arm.is_some_and(|(a, _)| a == Arm::Delete(k) || a == Arm::Tile(k));
            Tile { k, url, count: d.map(|d| text(d.at("count"))).unwrap_or_default(), empty: d.is_none(), edged: target == Some(k), dim: retake_of(m) == Some(k), red }
        })
        .collect()
}

pub fn still(m: &Model) -> Option<(String, Option<[f64; 2]>)> {
    match &m.sel {
        Sel::Live { .. } => None,
        Sel::Still { src: Src::Draft(d), .. } => Some((d.photo.clone(), Some(d.size))),
        Sel::Still { face, src: Src::Saved } => {
            let d = def(m, *face)?;
            let url = if truthy(d.at("photo")) { rm::photo_url(&m.code, *face, d) } else { String::new() };
            Some((url, size_of(d)))
        }
    }
}

pub fn wake(m: &Model, now: Instant) -> Option<Duration> {
    if !m.open {
        return None;
    }
    let left = |t: Instant, d: Duration| (t + d).saturating_duration_since(now);
    let mut out: Vec<Duration> = vec![];
    if polling(m) {
        match m.live_out {
            Some(t) => out.push(left(t, POLL_GIVE_UP)),
            None => out.push(m.rest_until.map_or(Duration::ZERO, |t| t.saturating_duration_since(now))),
        }
        if let Poll::Good { at, .. } = &m.live
            && since(*at, now) <= FRESH
        {
            out.push(left(*at, FRESH) + Duration::from_millis(1));
        }
    }
    if let Some((Arm::Delete(_), at)) = m.arm {
        out.push(left(at, DELETE_ARM) + Duration::from_millis(1));
    }
    match m.pend {
        Some(Pend::Freeze { at, .. } | Pend::Save { at }) => out.push(left(at, PEND_MAX) + Duration::from_millis(1)),
        None => {}
    }
    out.into_iter().min()
}

fn stop_live(m: &mut Model) {
    m.live = Poll::None;
    m.prev = None;
    m.unrest = 0;
}

fn take_code(m: &mut Model, st: &Py, acts: &mut Vec<Action>, arm_new: bool) {
    if m.code != m.field {
        m.fresh = false;
    }
    m.code = m.field.clone();
    m.wait.clear();
    m.info = None;
    m.circles.clear();
    m.guard = None;
    m.pend = None;
    m.arm = None;
    m.err.clear();
    m.busy = false;
    m.job = None;
    m.live_out = None;
    m.rest_until = None;
    m.fails = 0;
    m.poll_err.clear();
    stop_live(m);
    m.kind = kind_of(&m.code, st);
    m.sel = Sel::Live { face: (m.kind == Kind::New && arm_new).then_some(1) };
    if m.kind == Kind::Known {
        acts.push(send_list(m, After::List { go: Go::Keep }));
    }
}

fn select_saved(m: &mut Model, k: usize) {
    m.circles = rm::circles_of(def(m, k));
    m.sel = if def(m, k).is_some() { Sel::Still { face: k, src: Src::Saved } } else { Sel::Live { face: None } };
    m.pend = None;
    stop_live(m);
}

fn freeze(m: &mut Model, fx: f64, fy: f64, near: f64) {
    let (Sel::Live { face: Some(face) }, Poll::Good { draft, shown, .. }) = (m.sel.clone(), m.live.clone()) else { return };
    match rm::press(&shown, draft.size, fx, fy, near) {
        Ok(c) => m.circles = c,
        Err(e) => {
            m.circles = shown;
            m.err = e;
        }
    }
    m.sel = Sel::Still { face, src: Src::Draft(draft) };
    stop_live(m);
}

fn save_action(m: &mut Model, job: &Job, from: Option<usize>) -> Action {
    let circles = Py::List(job.circles.iter().map(|c| Py::List(c.iter().map(|v| Py::Float(*v)).collect())).collect());
    let mut body = vec![("product", code_py(m)), ("face", Py::from(job.face)), ("circles", circles), ("count", Py::from(job.circles.len()))];
    if let Some(id) = job.draft {
        body.push(("draft", Py::Int(id)));
    }
    send(m, SAVE, body, After::Saved { from })
}

fn run_job(m: &mut Model, job: Job, acts: &mut Vec<Action>) {
    m.busy = true;
    m.pend = None;
    m.arm = None;
    let n = faces(m);
    let a = if m.kind == Kind::New {
        let body = vec![("code", code_py(m)), ("name", code_py(m)), ("note", Py::from("")), ("faces", Py::from(1usize)), ("new", Py::Bool(true))];
        send(m, PRODUCTS, body, After::Grow { from: None })
    } else if job.face > n {
        let body = vec![("code", code_py(m)), ("faces", Py::from(job.face)), ("new", Py::Bool(false))];
        send(m, PRODUCTS, body, After::Grow { from: Some(n) })
    } else {
        save_action(m, &job, None)
    };
    m.job = Some(job);
    acts.push(a);
}

fn grow_question(m: &Model, st: &Py, face: usize) -> Option<String> {
    (m.kind == Kind::Known && face > faces(m)).then(|| unit_question(st, &m.code, face)).flatten()
}

fn poll_failed(m: &mut Model, e: String, now: Instant) {
    m.live = Poll::Failed;
    m.prev = None;
    m.fails += 1;
    if !e.is_empty() {
        m.poll_err = e;
    }
    m.rest_until = Some(now + LIVE_RETRY);
}

fn good_poll(m: &mut Model, d: Draft, now: Instant, acts: &mut Vec<Action>) {
    let (shown, still) = match &m.prev {
        Some(p) => (confirmed(p, &d.raw, d.size), steady(p, &d.raw, d.size)),
        None => (vec![], false),
    };
    if let Some(kept) = m.guard.take() {
        if m.prev.is_some() {
            m.unrest = if still { 0 } else { m.unrest + 1 };
        }
        if d.raw.is_empty() || moved(&kept, &d.raw, d.size) || m.unrest >= 2 {
            m.unrest = 0;
        } else {
            m.guard = Some(kept);
        }
    }
    m.prev = Some(d.raw.clone());
    m.fails = 0;
    m.poll_err.clear();
    m.rest_until = Some(now + LIVE_REST);
    m.live = Poll::Good { draft: d, shown, steady: still, at: now };
    match m.pend.take() {
        Some(Pend::Freeze { fx, fy, near, .. }) => freeze(m, fx, fy, near),
        Some(Pend::Save { .. }) if ready(m, now) => save_live(m, acts),
        p => m.pend = p,
    }
}

fn save_live(m: &mut Model, acts: &mut Vec<Action>) {
    let (Sel::Live { face: Some(face) }, Poll::Good { draft, shown, .. }) = (m.sel.clone(), m.live.clone()) else { return };
    run_job(m, Job { face, circles: shown, draft: Some(draft.id), raw: Some(draft.raw) }, acts);
}

fn go_to(m: &mut Model, go: Go, acts: &mut Vec<Action>) {
    match go {
        Go::Keep => match m.sel.clone() {
            Sel::Still { face, src: Src::Saved } if def(m, face).is_none() => m.sel = Sel::Live { face: None },
            Sel::Live { face: Some(k) } | Sel::Still { face: k, .. } if k > (faces(m) + 1).min(FACES_MAX) => m.sel = Sel::Live { face: None },
            _ => {}
        },
        Go::Saved(k) => select_saved(m, k),
        Go::Next => {
            m.sel = Sel::Live { face: next_empty(defs(m), faces(m)) };
            m.circles.clear();
        }
        Go::Free => {
            m.sel = Sel::Live { face: None };
            m.circles.clear();
        }
        Go::Live(k) => {
            m.sel = Sel::Live { face: Some(k) };
            m.circles.clear();
        }
        Go::AfterClear(k) => match faces_after_clear(defs(m), k, faces(m)) {
            Some(n) => {
                m.busy = true;
                let body = vec![("code", code_py(m)), ("faces", Py::from(n)), ("new", Py::Bool(false))];
                acts.push(send(m, PRODUCTS, body, After::Shrunk));
            }
            None => go_to(m, if m.fresh { Go::Next } else { Go::Free }, acts),
        },
    }
}

fn on_reply(m: &mut Model, id: u64, body: &Py, now: Instant, st: &Py, acts: &mut Vec<Action>) {
    let Some(i) = m.wait.iter().position(|w| w.0 == id) else { return };
    let (_, after) = m.wait.remove(i);
    let err = error_of(body);
    let say = |m: &mut Model, e: &str| {
        if !quiet(e) {
            m.err = e.to_string();
        }
    };
    match after {
        After::Gone => {}
        After::Poll => {
            m.live_out = None;
            if !polling(m) {
                return;
            }
            match (err, draft_of(body)) {
                (None, Some(d)) => good_poll(m, d, now, acts),
                (e, _) => poll_failed(m, e.unwrap_or_default(), now),
            }
        }
        After::Grow { from } => match err {
            Some(e) => {
                m.job = None;
                if truthy(body.at("exists")) || e.starts_with(crate::store::EXISTS_TEXT) {
                    m.kind = Kind::Known;
                    acts.push(send_list(m, After::List { go: Go::Free }));
                } else {
                    say(m, &e);
                    m.kind = kind_of(&m.code, st);
                    if m.kind == Kind::Known { acts.push(send_list(m, After::List { go: Go::Keep })) } else { m.busy = false }
                }
            }
            None => {
                m.fresh |= from.is_none();
                m.kind = Kind::Known;
                acts.push(send_list(m, After::Look { from }));
            }
        },
        After::Look { from } => {
            let Some(job) = m.job.clone() else {
                m.busy = false;
                return;
            };
            match err {
                Some(e) => {
                    say(m, &e);
                    m.job = None;
                    put_back(m, from, Go::Keep, acts);
                }
                None => {
                    m.info = Some(body.clone());
                    if def(m, job.face).is_some() {
                        m.job = None;
                        m.busy = false;
                        select_saved(m, job.face);
                    } else {
                        acts.push(save_action(m, &job, from));
                    }
                }
            }
        }
        After::Saved { from } => {
            let Some(job) = m.job.take() else {
                m.busy = false;
                return;
            };
            match err {
                Some(e) => {
                    say(m, &e);
                    let go = if e.starts_with("넣은 사진이 남아 있지 않습니다") { Go::Live(job.face) } else { Go::Keep };
                    put_back(m, from, go, acts);
                }
                None => {
                    if let Some(raw) = job.raw {
                        m.guard = Some(raw);
                        m.unrest = 0;
                    }
                    m.rest_until = Some(now + AFTER_SAVE_REST);
                    let go = if m.fresh { Go::Next } else { Go::Saved(job.face) };
                    acts.push(send_list(m, After::List { go }));
                }
            }
        }
        After::PutBack { go } => {
            if let Some(e) = err {
                say(m, &e);
            }
            acts.push(send_list(m, After::List { go }));
        }
        After::Cleared { face } => {
            if let Some(e) = err {
                say(m, &e);
            }
            acts.push(send_list(m, After::List { go: Go::AfterClear(face) }));
        }
        After::Shrunk => {
            if let Some(e) = err {
                say(m, &e);
            }
            let go = if m.fresh { Go::Next } else { Go::Free };
            acts.push(send_list(m, After::List { go }));
        }
        After::List { go } => {
            m.busy = false;
            match err {
                Some(e) => {
                    say(m, &e);
                    m.info = None;
                    m.kind = kind_of(&m.code, st);
                    m.sel = Sel::Live { face: None };
                    m.circles.clear();
                }
                None => {
                    m.info = Some(body.clone());
                    go_to(m, go, acts);
                }
            }
        }
    }
}

fn put_back(m: &mut Model, from: Option<usize>, go: Go, acts: &mut Vec<Action>) {
    match from {
        Some(old) if old >= 1 => {
            let body = vec![("code", code_py(m)), ("faces", Py::from(old)), ("new", Py::Bool(false))];
            acts.push(send(m, PRODUCTS, body, After::PutBack { go }));
        }
        _ => acts.push(send_list(m, After::List { go })),
    }
}

pub fn update(m: Model, msg: Msg, st: &Py) -> (Model, Vec<Action>) {
    let mut m = m;
    let mut acts = vec![];
    let ctl = truthy(st.at("can_control"));
    if !m.open && !matches!(msg, Msg::Open { .. }) {
        return (m, acts);
    }
    let press = matches!(msg, Msg::PicPress { .. } | Msg::Tile(..) | Msg::Save { .. } | Msg::Retake(_) | Msg::Delete { .. } | Msg::Expert(_) | Msg::Close(_) | Msg::CodeFocus(true));
    let arm = if press { m.arm.take() } else { None };
    if press {
        m.err.clear();
    }
    match msg {
        Msg::Open { code } => {
            if m.open {
                return (m, acts);
            }
            m = Model { open: true, next: m.next, field: code_typed(&code), ..Model::default() };
            acts.push(release());
            take_code(&mut m, st, &mut acts, false);
            m.focus_code = m.kind == Kind::NoCode;
        }
        Msg::Tick { now, cam_ok } => {
            m.cam_ok = cam_ok;
            if matches!(m.arm, Some((Arm::Delete(_), at)) if since(at, now) > DELETE_ARM) {
                m.arm = None;
            }
            if matches!(m.pend, Some(Pend::Freeze { at, .. } | Pend::Save { at }) if since(at, now) > PEND_MAX) {
                m.pend = None;
            }
            if m.live_out.is_some_and(|t| since(t, now) > POLL_GIVE_UP) {
                for w in m.wait.iter_mut().filter(|w| w.1 == After::Poll) {
                    w.1 = After::Gone;
                }
                m.live_out = None;
                poll_failed(&mut m, String::new(), now);
            }
            if !polling(&m) {
                stop_live(&mut m);
                m.pend = None;
            } else if m.live_out.is_none() && m.rest_until.is_none_or(|t| now >= t) {
                let a = send(&mut m, DRAFT, vec![], After::Poll);
                acts.push(a);
                m.live_out = Some(now);
            }
        }
        Msg::Held(now) => {
            if m.release_at.is_none_or(|t| since(t, now) >= RELEASE_EVERY) {
                m.release_at = Some(now);
                acts.push(release());
            }
        }
        Msg::CodeTyped(raw) => {
            if m.field_focus {
                m.field = code_typed(&raw);
            }
        }
        Msg::CodeFocus(on) => m.field_focus = on && field_free(&m, ctl),
        Msg::CodeDone => {
            let was = std::mem::take(&mut m.field_focus);
            if was && m.field != m.code && !m.busy && !dirty(&m) {
                take_code(&mut m, st, &mut acts, true);
            } else {
                m.field = m.code.clone();
            }
        }
        Msg::CodeEsc => {
            m.field = m.code.clone();
            m.field_focus = false;
        }
        Msg::PicPress { fx, fy, near, now } => {
            if !ctl || m.busy || m.ask.is_some() || m.field_focus || m.under || m.pend.is_some() || !(0.0..=1.0).contains(&fx) || !(0.0..=1.0).contains(&fy) {
                return (m, acts);
            }
            match m.sel.clone() {
                Sel::Live { face: None } => {}
                Sel::Live { face: Some(_) } => {
                    let fresh = matches!(&m.live, Poll::Good { at, .. } if since(*at, now) <= FRESH);
                    if fresh && m.live_out.is_none() {
                        freeze(&mut m, fx, fy, near);
                    } else if polling(&m) {
                        m.pend = Some(Pend::Freeze { fx, fy, near, at: now });
                    }
                }
                Sel::Still { face, src } => {
                    let size = match &src {
                        Src::Draft(d) => Some(d.size),
                        Src::Saved => def(&m, face).and_then(size_of),
                    };
                    if let Some(size) = size {
                        match rm::press(&m.circles, size, fx, fy, near) {
                            Ok(c) => m.circles = c,
                            Err(e) => m.err = e,
                        }
                    }
                }
            }
        }
        Msg::Tile(k, now) => {
            if !buttons(&m, ctl, now).tiles || !tiles(&m).iter().any(|t| t.k == k) {
                return (m, acts);
            }
            if dirty(&m) {
                match arm {
                    Some((Arm::Tile(j), at)) if j == k && since(at, now) >= MIN_GAP => {}
                    Some((Arm::Tile(j), at)) if j == k => {
                        m.arm = Some((Arm::Tile(k), at));
                        return (m, acts);
                    }
                    _ => {
                        m.arm = Some((Arm::Tile(k), now));
                        return (m, acts);
                    }
                }
            }
            if def(&m, k).is_some() {
                if matches!(m.sel, Sel::Still { face, src: Src::Saved } if face == k) {
                    m.sel = Sel::Live { face: if m.fresh { next_empty(defs(&m), faces(&m)) } else { None } };
                    m.circles.clear();
                } else {
                    select_saved(&mut m, k);
                }
            } else {
                let same = matches!(m.sel, Sel::Live { face: Some(j) } if j == k);
                let was_still = matches!(m.sel, Sel::Still { .. });
                m.sel = Sel::Live { face: if same && !m.fresh && m.kind == Kind::Known { None } else { Some(k) } };
                m.circles.clear();
                if was_still {
                    stop_live(&mut m);
                }
            }
        }
        Msg::Save { now, ok } => {
            if !(buttons(&m, ctl, now).save || (ok && ctl && !m.busy && !m.under)) {
                return (m, acts);
            }
            match m.sel.clone() {
                Sel::Live { face: Some(face) } => {
                    if !ok && let Some(q) = grow_question(&m, st, face) {
                        m.ask = Some((q, Box::new(Msg::Save { now, ok: true })));
                    } else if m.live_out.is_some() || !ready(&m, now) {
                        m.pend = Some(Pend::Save { at: now });
                    } else {
                        save_live(&mut m, &mut acts);
                    }
                }
                Sel::Live { face: None } => {}
                Sel::Still { face, src } => {
                    if m.circles.is_empty() {
                        return (m, acts);
                    }
                    if !ok && let Some(q) = grow_question(&m, st, face) {
                        m.ask = Some((q, Box::new(Msg::Save { now, ok: true })));
                        return (m, acts);
                    }
                    let (draft, raw) = match src {
                        Src::Draft(d) => (Some(d.id), Some(d.raw)),
                        Src::Saved => (None, None),
                    };
                    let job = Job { face, circles: m.circles.clone(), draft, raw };
                    run_job(&mut m, job, &mut acts);
                }
            }
        }
        Msg::Retake(now) => {
            if !buttons(&m, ctl, now).retake {
                return (m, acts);
            }
            match m.sel.clone() {
                Sel::Still { face, .. } => {
                    m.sel = Sel::Live { face: Some(face) };
                    m.circles.clear();
                    stop_live(&mut m);
                }
                Sel::Live { face: Some(k) } if def(&m, k).is_some() => select_saved(&mut m, k),
                Sel::Live { .. } => {}
            }
        }
        Msg::Delete { now, ok } => {
            let Sel::Still { face, src: Src::Saved } = m.sel.clone() else { return (m, acts) };
            if !(buttons(&m, ctl, now).delete || (ok && ctl && !m.busy && !m.under)) || def(&m, face).is_none() {
                return (m, acts);
            }
            if !ok {
                match arm {
                    Some((Arm::Delete(k), at)) if k == face && since(at, now) <= DELETE_ARM => {
                        if since(at, now) < MIN_GAP {
                            m.arm = Some((Arm::Delete(face), at));
                            return (m, acts);
                        }
                    }
                    _ => {
                        m.arm = Some((Arm::Delete(face), now));
                        return (m, acts);
                    }
                }
                let mut after = defs(&m).to_vec();
                after[face - 1] = Py::Null;
                if let Some(q) = faces_after_clear(&after, face, faces(&m)).and_then(|n| unit_question(st, &m.code, n)) {
                    m.ask = Some((q, Box::new(Msg::Delete { now, ok: true })));
                    return (m, acts);
                }
            }
            m.busy = true;
            let body = vec![("product", code_py(&m)), ("face", Py::from(face))];
            let a = send(&mut m, CLEAR, body, After::Cleared { face });
            acts.push(a);
        }
        Msg::Expert(now) => {
            if buttons(&m, ctl, now).expert {
                m.under = true;
                m.field_focus = false;
                m.pend = None;
                stop_live(&mut m);
            }
        }
        Msg::ExpertClosed => {
            if m.under {
                let fresh = m.fresh;
                m.under = false;
                m.field = m.code.clone();
                take_code(&mut m, st, &mut acts, false);
                m.fresh = fresh && m.kind == Kind::Known;
            }
        }
        Msg::Close(now) => {
            if !buttons(&m, ctl, now).close || m.ask.is_some() {
                m.arm = arm;
                return (m, acts);
            }
            if dirty(&m) {
                match arm {
                    Some((Arm::Close, at)) if since(at, now) >= MIN_GAP => {}
                    Some((Arm::Close, at)) => {
                        m.arm = Some((Arm::Close, at));
                        return (m, acts);
                    }
                    _ => {
                        m.arm = Some((Arm::Close, now));
                        return (m, acts);
                    }
                }
            }
            m = Model { next: m.next, ..Model::default() };
        }
        Msg::Confirm(yes, now) => match m.ask.take() {
            Some((_, then)) if yes => {
                let then = match *then {
                    Msg::Save { .. } => Msg::Save { now, ok: true },
                    Msg::Delete { .. } => Msg::Delete { now, ok: true },
                    other => other,
                };
                return update(m, then, st);
            }
            _ => {}
        },
        Msg::Reply { id, body, now } => on_reply(&mut m, id, &body, now, st, &mut acts),
    }
    (m, acts)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscTo {
    Nothing,
    Field,
    Close,
}

pub fn esc_to(typing: bool, popup: bool, repeat: bool, combo: bool) -> EscTo {
    if repeat || combo {
        EscTo::Nothing
    } else if typing {
        EscTo::Field
    } else if popup {
        EscTo::Nothing
    } else {
        EscTo::Close
    }
}

#[cfg(test)]
#[path = "register_easy_model_tests.rs"]
mod tests;
