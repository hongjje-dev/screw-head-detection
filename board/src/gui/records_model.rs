//! 기록 탭의 상태와 규칙.
//! 날짜와 부품 고르기, 표시와 메모 남기기, 지우기 요청과 답 처리.

use super::js::{self, error_of, list, same, text, truthy};
use super::view::{self, DetailImage, DetailUnit, Filter, KvRow, ListRow, Mark, PAGE, RecRow};
use crate::gui::Action;
use crate::store::{Dict, Py};
use std::time::{Duration, Instant};

pub const DEL_MAX: usize = 5000;
pub const LAZY: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Records,
    Changed { today: Option<String>, was: Option<String> },
    AfterDelete,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    DeleteRecord,
    DeleteList { date: String, ids: Vec<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct DelJob {
    pub date: String,
    pub ids: Vec<String>,
    pub at: usize,
    pub records: f64,
    pub files: f64,
    pub mb: f64,
    pub error: String,
    pub one: Option<(String, Option<String>)>,
    pub next: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub days: Vec<Py>,
    pub date: Option<String>,
    pub items: Vec<Py>,
    pub units: Py,
    pub filter: Filter,
    pub product: String,
    pub sel: Option<String>,
    pub detail: Option<String>,
    pub detail_at: Option<Instant>,
    pub shown: usize,
    pub busy: bool,
    pub error: String,
    pub orig: bool,
    pub deleting: bool,
    pub unlock_on_records: bool,
    pub msg: String,
    pub top_msg: String,
    pub memo: String,
    pub memo_for: Option<String>,
    pub memo_hold: bool,
    pub seen: String,
    pub fire_at: Option<Instant>,
    pub due: Option<Instant>,
    pub then: Option<Then>,
    pub ask: Option<(Ask, String)>,
    pub job: Option<DelJob>,
    pub scroll_top: bool,
    pub scroll_sel: bool,
    pub scroll_detail: bool,
    pub place_req: bool,
}

impl Default for Model {
    fn default() -> Model {
        Model {
            days: vec![],
            date: None,
            items: vec![],
            units: Py::Dict(Dict::new()),
            filter: Filter::All,
            product: String::new(),
            sel: None,
            detail: None,
            detail_at: None,
            shown: PAGE,
            busy: false,
            error: String::new(),
            orig: false,
            deleting: false,
            unlock_on_records: false,
            msg: String::new(),
            top_msg: String::new(),
            memo: String::new(),
            memo_for: None,
            memo_hold: false,
            seen: String::new(),
            fire_at: None,
            due: None,
            then: None,
            ask: None,
            job: None,
            scroll_top: false,
            scroll_sel: false,
            scroll_detail: false,
            place_req: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open { seen: String },
    Tick { seen: String, today: Option<String> },
    Reply { path: String, req: Py, body: Py },
    PickDate(String),
    SetFilter(Filter),
    PickProduct(String),
    Select(String),
    Move { d: i64, repeat: bool },
    ShowMore,
    ToggleOriginal,
    SetMark(Mark),
    MemoInput(String),
    MemoCommit,
    MemoSync { focused: bool },
    GotoFace(usize),
    DeleteRecord,
    DeleteList,
    Confirm(bool),
    ChangePlace,
    PlaceChanged,
}

pub const PLACE_TEXT: &str = "저장 위치";
pub const CHANGE_TEXT: &str = "바꾸기";
pub const PLACE_PATH: &str = "/api/records/dir";

pub fn place_action(dir: &str) -> Action {
    let mut d = Dict::new();
    d.set("dir", Py::from(dir));
    Action::new(PLACE_PATH, Py::Dict(d))
}

pub const PLACE_BUSY_TEXT: &str = "검사 중";
pub const PLACE_SETTINGS_TEXT: &str = "설정 파일을 쓸 수 없음";
pub const PLACE_FAIL_TEXT: &str = "바꾸지 못함";

pub fn place_answer(body: &Py) -> Result<String, String> {
    match error_of(body) {
        Some(e) => Err(place_short(&e).to_string()),
        None => Ok(if truthy(body.at("dir")) { text(body.at("dir")) } else { String::new() }),
    }
}

pub fn place_short(e: &str) -> &'static str {
    use crate::store::place::{COMPARING_TEXT, REFUSE_TEXT};
    match e {
        REFUSE_TEXT => REFUSE_TEXT,
        COMPARING_TEXT => COMPARING_TEXT,
        _ if e == crate::inspector::BUSY_TEXT || e == crate::inspector::CAPTURE_BUSY_TEXT || e == crate::tuning_search::BUSY_TEXT => PLACE_BUSY_TEXT,
        _ if e.starts_with("설정 파일을 쓰지 못했습니다") => PLACE_SETTINGS_TEXT,
        _ => PLACE_FAIL_TEXT,
    }
}

pub fn place_of(st: &Py) -> String {
    let d = st.at("settings").at("records_dir");
    if truthy(d) { text(d) } else { String::new() }
}

#[derive(Clone, Copy, Debug)]
pub struct Env {
    pub ctl: bool,
    pub now: Instant,
}

pub fn days_action() -> Action {
    Action::bare("/api/records/days")
}

pub fn records_action(date: &str) -> Action {
    Action::bare(&format!("/api/records?date={}", js::uri(date)))
}

fn mark_action(date: &Option<String>, id: &Py, mark: Option<Mark>, memo: Option<String>) -> Action {
    let mut d = Dict::new();
    d.set("date", date.clone().map(Py::Str).unwrap_or(Py::Null));
    d.set("id", id.clone());
    if let Some(m) = mark {
        d.set("mark", Py::from(m.key()));
    }
    if let Some(t) = memo {
        d.set("memo", Py::Str(t));
    }
    Action::new("/api/records/mark", Py::Dict(d))
}

fn delete_action(job: &DelJob) -> Action {
    let ids: Vec<Py> = job.ids[job.at..(job.at + DEL_MAX).min(job.ids.len())].iter().map(|i| Py::from(i.as_str())).collect();
    let mut d = Dict::new();
    d.set("date", Py::from(job.date.as_str()));
    d.set("ids", Py::List(ids));
    Action::new("/api/records/delete", Py::Dict(d))
}

pub fn selected<'a>(m: &'a Model) -> Option<&'a Py> {
    let s = m.sel.as_deref()?;
    m.items.iter().find(|r| js::is_str(r.at("id"), s))
}

fn find<'a>(m: &'a Model, id: Option<&str>) -> Option<&'a Py> {
    let s = id?;
    m.items.iter().find(|r| js::is_str(r.at("id"), s))
}

pub fn row_ids(m: &Model) -> Vec<String> {
    let items = view::shown_items(&m.items, m.filter, &m.product, m.sel.as_deref());
    let at = m.sel.as_deref().and_then(|s| items.iter().position(|r| js::is_str(r.at("id"), s)));
    items.iter().take(view::page_limit(m.shown, at)).map(|r| view::id_of(r)).collect()
}

fn load_records(mut m: Model) -> (Model, Vec<Action>) {
    match m.date.clone() {
        None => {
            m.items.clear();
            m.units = Py::Dict(Dict::new());
            m.busy = false;
            m.error.clear();
            (m, vec![])
        }
        Some(d) => (m, vec![records_action(&d)]),
    }
}

fn load_days(mut m: Model, then: Then) -> (Model, Vec<Action>) {
    m.then = Some(match (m.then.take(), then) {
        (Some(Then::AfterDelete), _) | (_, Then::AfterDelete) => Then::AfterDelete,
        (Some(Then::Records), _) | (_, Then::Records) => Then::Records,
        (_, t) => t,
    });
    (m, vec![days_action()])
}

fn unlock(mut m: Model) -> Model {
    m.deleting = false;
    m.unlock_on_records = false;
    m
}

fn fix_sel(mut m: Model) -> Model {
    if m.sel.is_some() && selected(&m).is_none() {
        m.sel = None;
    }
    if m.detail.is_some() && find(&m, m.detail.as_deref()).is_none() {
        m.detail = m.sel.clone();
    }
    m
}

fn select(mut m: Model, id: String, by_key: bool, lazy: bool, now: Instant) -> Model {
    if m.sel.as_deref() != Some(id.as_str()) {
        m.orig = false;
        m.msg.clear();
        m.top_msg.clear();
        m.scroll_detail = true;
    }
    m.scroll_sel |= by_key;
    m.sel = Some(id.clone());
    if lazy {
        m.detail_at = Some(now + LAZY);
    } else {
        m.detail = Some(id);
        m.detail_at = None;
    }
    m
}

fn after_delete(mut m: Model, date: &str, text: String, gone: &[String], next: Option<String>) -> (Model, Vec<Action>) {
    m.orig = false;
    m.msg.clear();
    if m.date.as_deref() == Some(date) {
        m.items.retain(|r| !gone.contains(&view::id_of(r)));
        m.sel = next.clone();
        m.detail = next;
        m = fix_sel(m);
    }
    m.top_msg = text;
    load_days(m, Then::AfterDelete)
}

fn on_delete(mut m: Model, body: &Py) -> (Model, Vec<Action>) {
    let Some(mut job) = m.job.take() else { return (m, vec![]) };
    match error_of(body) {
        Some(e) => job.error = e,
        None => {
            let n = |k: &str| if truthy(body.at(k)) { js::num(body.at(k)) } else { 0.0 };
            job.records += n("records");
            job.files += n("files");
            job.mb += n("freed_mb");
            job.at += DEL_MAX;
        }
    }
    if job.error.is_empty() && job.at < job.ids.len() {
        let a = delete_action(&job);
        m.job = Some(job);
        return (m, vec![a]);
    }
    let text = view::delete_text(job.records, job.files, job.mb, &job.error);
    let failed = !job.error.is_empty();
    match job.one {
        Some((id, next)) if job.records != 0.0 => after_delete(m, &job.date, text, &[id], next),
        Some((id, _)) => after_delete(m, &job.date, text, &[], Some(id)),
        None => {
            let (gone, next) = if failed { (vec![], m.sel.clone()) } else { (job.ids.clone(), job.next.clone()) };
            after_delete(m, &job.date, text, &gone, next)
        }
    }
}

fn take_day(body: Py) -> (Vec<Py>, Py) {
    let Py::Dict(mut d) = body else { return (vec![], Py::Dict(Dict::new())) };
    let items = match d.remove("items") {
        Some(Py::List(v)) => v,
        _ => vec![],
    };
    let units = match d.remove("units") {
        Some(u @ Py::Dict(_)) => u,
        _ => Py::Dict(Dict::new()),
    };
    (items, units)
}

fn on_reply(mut m: Model, path: &str, req: &Py, body: Py) -> (Model, Vec<Action>) {
    let base = path.split('?').next().unwrap_or(path);
    if base == "/api/records" {
        let date = js::query(path, "date");
        if m.unlock_on_records {
            m = unlock(m);
        }
        if date.is_some() && date != m.date {
            return (m, vec![]);
        }
        match error_of(&body) {
            Some(e) => m.error = e,
            None => {
                (m.items, m.units) = take_day(body);
                m.error.clear();
            }
        }
        m.busy = false;
        return (fix_sel(m), vec![]);
    }
    let body = &body;
    match base {
        "/api/records/days" => {
            let then = m.then.take();
            if let Some(e) = error_of(body) {
                m.busy = false;
                m.error = e;
                if then == Some(Then::AfterDelete) {
                    m = unlock(m);
                }
                return (m, vec![]);
            }
            m.days = list(body.at("days")).to_vec();
            let was = m.date.clone();
            m.date = view::pick_date(&m.days, m.date.as_deref());
            let err_before = !m.error.is_empty();
            if m.date != was {
                m.items.clear();
                m.sel = None;
                m.detail = None;
                m.shown = PAGE;
                m.busy = true;
                m.error.clear();
                m.scroll_top = true;
            }
            match then {
                Some(Then::Records) => load_records(m),
                Some(Then::AfterDelete) => {
                    let (m, a) = load_records(m);
                    let m = if a.is_empty() { unlock(m) } else { Model { unlock_on_records: true, ..m } };
                    (m, a)
                }
                Some(Then::Changed { today, was: before }) => {
                    if m.date == today || m.date != before || err_before {
                        load_records(m)
                    } else {
                        (m, vec![])
                    }
                }
                None => (m, vec![]),
            }
        }
        "/api/records/mark" => {
            m.memo_hold = false;
            if let Some(e) = error_of(body) {
                m.msg = e;
                return (m, vec![]);
            }
            let id = req.at("id");
            let Some(at) = m.items.iter().position(|x| same(x.at("id"), id)) else { return (m, vec![]) };
            m.items[at] = if truthy(body.at("item")) {
                body.at("item").clone()
            } else {
                let mut d = m.items[at].as_dict().cloned().unwrap_or_default();
                for (k, v) in req.as_dict().map(|d| d.0.clone()).unwrap_or_default() {
                    d.set(&k, v);
                }
                Py::Dict(d)
            };
            m.msg.clear();
            (m, vec![])
        }
        "/api/records/delete" => on_delete(m, body),
        _ => (m, vec![]),
    }
}

pub fn update(m: Model, msg: Msg, env: Env) -> (Model, Vec<Action>) {
    let (m, a) = step(m, msg, env);
    (keep_shown(m), a)
}

fn keep_shown(mut m: Model) -> Model {
    let items = view::shown_items(&m.items, m.filter, &m.product, m.sel.as_deref());
    let at = m.sel.as_deref().and_then(|s| items.iter().position(|r| js::is_str(r.at("id"), s)));
    m.shown = view::page_limit(m.shown, at);
    m
}

fn step(m: Model, msg: Msg, env: Env) -> (Model, Vec<Action>) {
    let mut m = m;
    match msg {
        Msg::Open { seen } => {
            m.seen = seen;
            if m.items.is_empty() {
                m.busy = true;
            }
            load_days(m, Then::Records)
        }
        Msg::Tick { seen, today } => {
            let mut acts = vec![];
            if seen != m.seen {
                let first = m.seen.is_empty();
                m.seen = seen;
                if !first && m.fire_at.is_none() {
                    m.fire_at = Some(m.due.map_or(env.now, |d| d.max(env.now)));
                }
            }
            if m.fire_at.is_some_and(|t| env.now >= t) {
                m.fire_at = None;
                m.due = Some(env.now + Duration::from_secs(if m.items.len() > 500 { 10 } else { 3 }));
                let was = m.date.clone();
                let (m2, a) = load_days(m, Then::Changed { today, was });
                m = m2;
                acts = a;
            }
            if m.detail_at.is_some_and(|t| env.now >= t) {
                m.detail_at = None;
                m.detail = m.sel.clone();
            }
            (m, acts)
        }
        Msg::Reply { path, req, body } => on_reply(m, &path, &req, body),
        Msg::PickDate(v) => {
            m.date = (!v.is_empty()).then_some(v);
            m.sel = None;
            m.detail = None;
            m.shown = PAGE;
            m.items.clear();
            m.busy = true;
            m.error.clear();
            m.top_msg.clear();
            m.scroll_top = true;
            load_records(m)
        }
        Msg::SetFilter(f) => {
            m.filter = f;
            m.shown = PAGE;
            m.top_msg.clear();
            if let (Some(r), Filter::Only(k)) = (selected(&m), f) {
                if view::mark_of(r) != k {
                    m.sel = None;
                    m.detail = None;
                }
            }
            m.scroll_top = true;
            (fix_sel(m), vec![])
        }
        Msg::PickProduct(code) => {
            m.product = code;
            m.shown = PAGE;
            m.top_msg.clear();
            if selected(&m).is_some_and(|r| !view::in_product(r, &m.product)) {
                m.sel = None;
                m.detail = None;
            }
            m.scroll_top = true;
            (fix_sel(m), vec![])
        }
        Msg::Select(id) => (select(m, id, false, false, env.now), vec![]),
        Msg::Move { d, repeat } => {
            let rows = row_ids(&m);
            match view::move_sel(&rows, m.sel.as_deref(), d) {
                Some(id) => (select(m, id, true, repeat, env.now), vec![]),
                None => (m, vec![]),
            }
        }
        Msg::ShowMore => {
            m.shown += PAGE;
            (m, vec![])
        }
        Msg::ToggleOriginal => {
            if selected(&m).is_some_and(|r| truthy(r.at("has_image"))) {
                m.orig = !m.orig;
            }
            (m, vec![])
        }
        Msg::SetMark(mark) => match selected(&m) {
            Some(r) if env.ctl => {
                let a = mark_action(&m.date, r.at("id"), Some(mark), None);
                (m, vec![a])
            }
            _ => (m, vec![]),
        },
        Msg::MemoInput(t) => {
            m.memo = t;
            (m, vec![])
        }
        Msg::MemoCommit => {
            let memo = js::slice16(&m.memo, 200);
            match find(&m, m.memo_for.as_deref()) {
                Some(r) if env.ctl && memo != (if truthy(r.at("memo")) { text(r.at("memo")) } else { String::new() }) => {
                    let a = mark_action(&m.date, r.at("id"), None, Some(memo));
                    m.memo_hold = true;
                    (m, vec![a])
                }
                _ => (m, vec![]),
            }
        }
        Msg::MemoSync { focused } => {
            if let Some(r) = find(&m, m.detail.as_deref()) {
                let id = view::id_of(r);
                if m.memo_for.as_deref() != Some(id.as_str()) || (!focused && !m.memo_hold) {
                    m.memo = if truthy(r.at("memo")) { text(r.at("memo")) } else { String::new() };
                    m.memo_for = Some(id);
                }
            }
            (m, vec![])
        }
        Msg::GotoFace(k) => {
            let target = selected(&m).and_then(|r| view::unit_of_record(r, &m.units)).and_then(|u| list(u.at("faces")).get(k.wrapping_sub(1))).filter(|f| truthy(f)).map(|f| f.at("id").clone());
            match target {
                Some(id) if !m.sel.as_deref().is_some_and(|s| js::is_str(&id, s)) && m.items.iter().any(|x| same(x.at("id"), &id)) => (select(m, text(&id), true, false, env.now), vec![]),
                _ => (m, vec![]),
            }
        }
        Msg::DeleteRecord => {
            if selected(&m).is_some() && m.date.is_some() && env.ctl && !m.deleting {
                m.ask = Some((Ask::DeleteRecord, view::DELETE_ONE_QUESTION.into()));
            }
            (m, vec![])
        }
        Msg::DeleteList => {
            let items: Vec<&Py> = m.items.iter().filter(|r| view::in_list(r, m.filter, &m.product)).collect();
            if let Some(date) = m.date.clone().filter(|_| !items.is_empty() && env.ctl && !m.deleting) {
                let q = view::delete_list_question(&date, m.filter, &m.product, &items);
                let ids = items.iter().map(|r| view::id_of(r)).collect();
                m.ask = Some((Ask::DeleteList { date, ids }, q));
            }
            (m, vec![])
        }
        Msg::ChangePlace => {
            if env.ctl && !m.deleting && m.ask.is_none() {
                m.place_req = true;
            }
            (m, vec![])
        }
        Msg::PlaceChanged => {
            m.days.clear();
            m.date = None;
            m.items.clear();
            m.units = Py::Dict(Dict::new());
            m.sel = None;
            m.detail = None;
            m.detail_at = None;
            m.shown = PAGE;
            m.orig = false;
            m.busy = true;
            m.error.clear();
            m.msg.clear();
            m.top_msg.clear();
            m.memo.clear();
            m.memo_for = None;
            m.scroll_top = true;
            load_days(m, Then::Records)
        }
        Msg::Confirm(yes) => {
            let ask = m.ask.take();
            match (ask, yes) {
                (Some((Ask::DeleteRecord, _)), true) => {
                    let (Some(r), Some(date)) = (selected(&m), m.date.clone()) else { return (m, vec![]) };
                    if !env.ctl || m.deleting {
                        return (m, vec![]);
                    }
                    let id = view::id_of(r);
                    let list: Vec<String> = view::shown_items(&m.items, m.filter, &m.product, m.sel.as_deref()).iter().map(|x| view::id_of(x)).collect();
                    let next = view::next_after(&list, &id);
                    let job = DelJob { date, ids: vec![id.clone()], at: 0, records: 0.0, files: 0.0, mb: 0.0, error: String::new(), one: Some((id, next)), next: None };
                    m.deleting = true;
                    let a = delete_action(&job);
                    m.job = Some(job);
                    (m, vec![a])
                }
                (Some((Ask::DeleteList { date, ids }, _)), true) => {
                    if ids.is_empty() || !env.ctl || m.deleting {
                        return (m, vec![]);
                    }
                    let next = selected(&m).map(view::id_of).filter(|k| !ids.contains(k));
                    m.top_msg = format!("기록 {}건을 지우는 중...", ids.len());
                    let job = DelJob { date, ids, at: 0, records: 0.0, files: 0.0, mb: 0.0, error: String::new(), one: None, next };
                    m.deleting = true;
                    let a = delete_action(&job);
                    m.job = Some(job);
                    (m, vec![a])
                }
                _ => (m, vec![]),
            }
        }
    }
}

pub fn memo_first(msgs: Vec<Msg>) -> Vec<Msg> {
    let (memo, rest): (Vec<Msg>, Vec<Msg>) = msgs.into_iter().partition(|g| matches!(g, Msg::MemoInput(_) | Msg::MemoCommit));
    memo.into_iter().chain(rest).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Top {
    pub dates: Vec<(String, String)>,
    pub date_at: usize,
    pub date_enabled: bool,
    pub counts: view::Counts,
    pub filter: Filter,
    pub products: Option<Vec<(String, String)>>,
    pub product_at: usize,
    pub del_list: bool,
    pub msg: String,
    pub storage: String,
    pub place: String,
    pub place_enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub id: String,
    pub image: DetailImage,
    pub has_image: bool,
    pub mark: Mark,
    pub marks_enabled: bool,
    pub del_enabled: bool,
    pub msg: String,
    pub unit: Option<DetailUnit>,
    pub head: String,
    pub rows: Vec<ListRow>,
    pub kv: Vec<KvRow>,
    pub draw: Option<Py>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub top: Top,
    pub rows: Vec<RecRow>,
    pub more: Option<String>,
    pub note: String,
    pub detail: Option<Detail>,
    pub view_only: bool,
}

pub fn screen(m: &Model, st: &Py) -> Screen {
    let ctl = truthy(st.at("can_control"));
    let dates = view::date_options(&m.days);
    let products = view::product_options(st.at("products"));
    let items = view::shown_items(&m.items, m.filter, &m.product, m.sel.as_deref());
    let at = m.sel.as_deref().and_then(|s| items.iter().position(|r| js::is_str(r.at("id"), s)));
    let limit = view::page_limit(m.shown, at);
    let top = Top {
        date_at: view::select_index(&dates, m.date.as_deref().unwrap_or("")),
        dates,
        date_enabled: !m.days.is_empty(),
        counts: view::counts(&m.items, &m.product),
        filter: m.filter,
        product_at: products.as_ref().map_or(0, |o| view::select_index(o, &m.product)),
        products,
        del_list: ctl && !m.deleting && m.date.is_some() && m.items.iter().any(|r| view::in_list(r, m.filter, &m.product)),
        msg: m.top_msg.clone(),
        storage: view::photos_line(st.at("storage")),
        place: place_of(st),
        place_enabled: ctl && !m.deleting,
    };
    let rows = items.iter().take(limit).map(|r| view::rec_row(r, m.sel.as_deref())).collect();
    let detail = find(m, m.detail.as_deref()).map(|r| {
        let off = !ctl || m.sel.is_none();
        let l = view::record_list(r, &m.items, &m.units, m.date.as_deref());
        let image = view::detail_image(r, m.orig);
        Detail {
            id: view::id_of(r),
            has_image: truthy(r.at("has_image")),
            draw: (!m.orig && !image.src.is_empty()).then(|| r.clone()),
            image,
            mark: view::mark_of(r),
            marks_enabled: !off,
            del_enabled: !off && !m.deleting,
            msg: m.msg.clone(),
            unit: view::detail_unit(r, &m.units),
            head: view::list_head(&l),
            rows: view::list_rows(&l),
            kv: view::kv_rows(r, m.date.as_deref(), st.at("products"), &m.units),
        }
    });
    Screen { top, more: view::more_text(limit, items.len()), note: view::list_note(&m.error, m.busy, m.items.len(), items.len()), rows, detail, view_only: !ctl }
}

pub fn wake(m: &Model, now: Instant) -> Option<Duration> {
    [m.fire_at, m.detail_at].into_iter().flatten().map(|t| t.saturating_duration_since(now)).min()
}

pub fn seen_of(st: &Py) -> String {
    let t = st.at("today");
    if truthy(t) { format!("{}:{}", text(t.at("date")), text(t.at("count"))) } else { String::new() }
}

pub fn today_of(st: &Py) -> Option<String> {
    let d = st.at("today").at("date");
    truthy(d).then(|| text(d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;

    fn p(s: &str) -> Py {
        loads(s).unwrap()
    }

    fn env() -> Env {
        Env { ctl: true, now: Instant::now() }
    }

    const RECS: &str = r#"{"date": "2024-10-05", "items": [
        {"id": "A", "time": "3", "face": 1, "mark": "none", "memo": "", "unit": "U", "has_image": true, "image": "/records/2024-10-05/A.jpg", "view": "/api/records/view?date=2024-10-05&id=A"},
        {"id": "B", "time": "2", "face": 2, "mark": "error", "memo": "확인", "unit": "U", "has_image": true},
        {"id": "C", "time": "1", "face": 1, "mark": "normal", "memo": "", "has_image": false, "photo_saved": false}],
        "units": {"U": {"faces": [{"id": "A"}, {"id": "B"}], "done": 2}}}"#;

    fn reply(m: Model, path: &str, body: &str) -> (Model, Vec<Action>) {
        update(m, Msg::Reply { path: path.into(), req: Py::Null, body: p(body) }, env())
    }

    fn loaded() -> Model {
        let (m, a) = update(Model::default(), Msg::Open { seen: "2024-10-05:3".into() }, env());
        assert_eq!(a, vec![days_action()]);
        assert!(m.busy);
        let (m, a) = reply(m, "/api/records/days", r#"{"days": [{"date": "2024-10-05", "count": 3}]}"#);
        assert_eq!(a, vec![records_action("2024-10-05")]);
        let (m, a) = reply(m, "/api/records?date=2024-10-05", RECS);
        assert!(a.is_empty());
        assert!(!m.busy);
        m
    }

    #[test]
    fn wake_is_the_nearest_of_reload_and_lazy_detail() {
        let now = Instant::now();
        let mut m = loaded();
        assert_eq!(wake(&m, now), None, "기다리는 것이 없으면 깨우지 않는다");
        m.fire_at = Some(now + Duration::from_millis(3000));
        assert_eq!(wake(&m, now), Some(Duration::from_millis(3000)));
        m.detail_at = Some(now + LAZY);
        assert_eq!(wake(&m, now), Some(LAZY), "더 가까운 것");
        assert_eq!(wake(&m, now + Duration::from_secs(10)), Some(Duration::ZERO));
    }

    #[test]
    fn records_reply_is_taken_whole_and_odd_shapes_are_empty() {
        let body = p(RECS);
        assert_eq!(take_day(body.clone()), (list(body.at("items")).to_vec(), body.at("units").clone()));
        let m = loaded();
        assert_eq!(m.items, list(body.at("items")).to_vec());
        assert_eq!(m.units, body.at("units").clone());
        let empty = || (Vec::<Py>::new(), Py::Dict(Dict::new()));
        for odd in ["{}", r#"{"items": 3, "units": []}"#, r#"{"items": null, "units": null}"#, r#"{"items": {"a": 1}, "units": "x"}"#, "[]", "null", "3"] {
            assert_eq!(take_day(p(odd)), empty(), "{odd}");
        }
        assert_eq!(take_day(p(r#"{"items": [{"id": "A"}]}"#)), (vec![p(r#"{"id": "A"}"#)], Py::Dict(Dict::new())));
        assert_eq!(take_day(p(r#"{"units": {"U": 1}}"#)), (vec![], p(r#"{"U": 1}"#)));
        for odd in ["{}", r#"{"date": "2024-10-05", "items": []}"#] {
            let (m2, a) = reply(loaded(), "/api/records?date=2024-10-05", odd);
            assert!(a.is_empty() && !m2.busy && m2.error.is_empty(), "{odd}");
            assert_eq!((m2.items, m2.units), empty(), "{odd}");
        }
        let (m2, _) = reply(loaded(), "/api/records?date=2024-10-05", r#"{"error": "기록을 읽을 수 없습니다"}"#);
        assert_eq!((m2.items.len(), m2.error.as_str()), (3, "기록을 읽을 수 없습니다"));
    }

    #[test]
    fn open_loads_days_then_records() {
        let m = loaded();
        assert_eq!(m.items.len(), 3);
        assert_eq!(m.date.as_deref(), Some("2024-10-05"));
        let s = screen(&m, &p(r#"{"can_control": true}"#));
        assert_eq!(s.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["A", "B", "C"]);
        assert_eq!(s.top.dates, vec![("2024-10-05".into(), "2024-10-05 (3건)".into())]);
        assert_eq!(s.top.counts, view::Counts { all: 3, none: 1, normal: 1, error: 1 });
        assert!(s.top.del_list && s.detail.is_none() && s.note.is_empty() && !s.view_only);
    }

    #[test]
    fn no_days_means_empty_without_request() {
        let (m, _) = update(Model::default(), Msg::Open { seen: String::new() }, env());
        let (m, a) = reply(m, "/api/records/days", r#"{"days": []}"#);
        assert!(a.is_empty(), "날짜가 없으면 기록을 받지 않는다");
        let s = screen(&m, &Py::Null);
        assert_eq!(s.top.dates, vec![(String::new(), "기록 없음".into())]);
        assert!(!s.top.date_enabled && !s.top.del_list);
        assert_eq!(s.note, "저장된 기록이 없습니다");
        assert!(s.view_only, "can_control 이 없으면 보기 전용");
    }

    #[test]
    fn days_error_shows_text() {
        let (m, _) = update(Model::default(), Msg::Open { seen: String::new() }, env());
        let (m, a) = reply(m, "/api/records/days", r#"{"error": "검사 프로그램과 연결할 수 없습니다"}"#);
        assert!(a.is_empty());
        assert_eq!(screen(&m, &Py::Null).note, "검사 프로그램과 연결할 수 없습니다");
    }

    #[test]
    fn old_reply_for_other_date_is_dropped() {
        let m = loaded();
        let (m, a) = update(m, Msg::PickDate("2024-10-04".into()), env());
        assert_eq!(a, vec![records_action("2024-10-04")]);
        assert!(m.items.is_empty() && m.busy);
        let (m, _) = reply(m, "/api/records?date=2024-10-05", RECS);
        assert!(m.items.is_empty(), "앞 날짜의 늦은 답은 버린다");
    }

    #[test]
    fn filter_and_selection() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("A".into()), env());
        assert_eq!(screen(&m, &Py::Null).detail.unwrap().id, "A");
        let (m, _) = update(m, Msg::SetFilter(Filter::Only(Mark::Error)), env());
        assert_eq!(m.sel, None, "고른 줄이 거르기에 안 맞으면 푼다");
        let s = screen(&m, &Py::Null);
        assert_eq!(s.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["B"]);
        assert!(m.scroll_top);
        let (m, _) = update(m, Msg::Move { d: 1, repeat: false }, env());
        assert_eq!(m.sel.as_deref(), Some("B"), "고른 줄이 없으면 첫 줄");
        assert!(m.scroll_sel);
        let (m, _) = update(m, Msg::SetFilter(Filter::Only(Mark::Error)), env());
        assert_eq!(m.sel.as_deref(), Some("B"), "맞으면 그대로");
    }

    #[test]
    fn keys_move_and_lazy_detail() {
        let m = loaded();
        let t0 = Instant::now();
        let e = Env { ctl: true, now: t0 };
        let (m, _) = update(m, Msg::Move { d: 1, repeat: false }, e);
        assert_eq!((m.sel.as_deref(), m.detail.as_deref()), (Some("A"), Some("A")));
        let (m, _) = update(m, Msg::Move { d: 1, repeat: true }, e);
        assert_eq!((m.sel.as_deref(), m.detail.as_deref()), (Some("B"), Some("A")), "누르고 있으면 자세히 칸은 늦게");
        let (m, _) = update(m, Msg::Tick { seen: String::new(), today: None }, Env { ctl: true, now: t0 + Duration::from_millis(100) });
        assert_eq!(m.detail.as_deref(), Some("A"));
        let (m, _) = update(m, Msg::Tick { seen: String::new(), today: None }, Env { ctl: true, now: t0 + Duration::from_millis(200) });
        assert_eq!(m.detail.as_deref(), Some("B"));
        let (m, _) = update(m, Msg::Move { d: 5, repeat: false }, e);
        assert_eq!(m.sel.as_deref(), Some("C"), "끝에서 멈춘다");
        let (m, _) = update(m, Msg::Move { d: -9, repeat: false }, e);
        assert_eq!(m.sel.as_deref(), Some("A"));
    }

    #[test]
    fn mark_sends_and_reply_replaces_row() {
        let m = loaded();
        let (m, a) = update(m, Msg::SetMark(Mark::Normal), env());
        assert!(a.is_empty(), "고른 줄이 없으면 보내지 않는다");
        let (m, _) = update(m, Msg::Select("A".into()), env());
        let (m2, a) = update(m.clone(), Msg::SetMark(Mark::Normal), Env { ctl: false, now: Instant::now() });
        assert!(a.is_empty(), "보기 전용 화면에서는 보내지 않는다");
        let (m, a) = update(m2, Msg::SetMark(Mark::Normal), env());
        assert_eq!(a, vec![Action::new("/api/records/mark", p(r#"{"date": "2024-10-05", "id": "A", "mark": "normal"}"#))]);
        let item = r#"{"ok": true, "item": {"id": "A", "time": "3", "mark": "normal", "memo": "", "unit": "U", "has_image": true}}"#;
        let (m, _) = update(m, Msg::Reply { path: "/api/records/mark".into(), req: a[0].body.clone(), body: p(item) }, env());
        assert_eq!(view::mark_of(&m.items[0]), Mark::Normal);
        assert_eq!(screen(&m, &p(r#"{"can_control": true}"#)).top.counts.normal, 2);
        let (m, _) = update(m, Msg::Reply { path: "/api/records/mark".into(), req: p(r#"{"date": "d", "id": "B", "mark": "none"}"#), body: p(r#"{"ok": true}"#) }, env());
        assert_eq!(view::mark_of(&m.items[1]), Mark::None);
        assert_eq!(text(m.items[1].at("memo")), "확인", "보내지 않은 메모는 그대로");
        let (m, _) = update(m, Msg::Reply { path: "/api/records/mark".into(), req: p(r#"{"id": "B"}"#), body: p(r#"{"error": "기록이 없습니다"}"#) }, env());
        assert_eq!(m.msg, "기록이 없습니다");
    }

    #[test]
    fn memo_commit_only_when_changed() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("B".into()), env());
        let (m, _) = update(m, Msg::MemoSync { focused: false }, env());
        assert_eq!(m.memo, "확인");
        let (m, a) = update(m, Msg::MemoCommit, env());
        assert!(a.is_empty(), "바꾸지 않았으면 보내지 않는다");
        let (m, _) = update(m, Msg::MemoInput("다시 볼 것".into()), env());
        let (m, _) = update(m, Msg::MemoSync { focused: true }, env());
        assert_eq!(m.memo, "다시 볼 것", "적는 중인 메모는 덮지 않는다");
        let (m, a) = update(m, Msg::MemoCommit, env());
        assert_eq!(a, vec![Action::new("/api/records/mark", p(r#"{"date": "2024-10-05", "id": "B", "memo": "다시 볼 것"}"#))]);
        let (m, _) = update(m, Msg::MemoSync { focused: false }, env());
        assert_eq!(m.memo, "다시 볼 것", "답을 기다리는 동안 칸을 되돌리지 않는다");
        let long: String = "가".repeat(250);
        let (m, _) = update(m, Msg::MemoInput(long), env());
        let (_, a) = update(m, Msg::MemoCommit, env());
        assert_eq!(text(a[0].body.at("memo")).chars().count(), 200, "200자까지");
    }

    #[test]
    fn memo_goes_to_the_record_it_was_typed_for() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("A".into()), env());
        let (m, _) = update(m, Msg::MemoSync { focused: false }, env());
        let (m, _) = update(m, Msg::MemoInput("A 의 메모".into()), env());
        let (m, _) = update(m, Msg::Select("B".into()), env());
        let (m, a) = update(m, Msg::MemoCommit, env());
        assert_eq!(a, vec![Action::new("/api/records/mark", p(r#"{"date": "2024-10-05", "id": "A", "memo": "A 의 메모"}"#))]);
        let (m, _) = update(m, Msg::MemoSync { focused: false }, env());
        assert_eq!((m.memo.as_str(), m.memo_for.as_deref()), ("확인", Some("B")), "B 의 칸은 B 의 메모");
    }

    #[test]
    fn memo_first_order_keeps_date() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("C".into()), env());
        let (m, _) = update(m, Msg::MemoSync { focused: true }, env());
        let msgs = super::memo_first(vec![Msg::PickDate("2024-10-04".into()), Msg::MemoInput("x".into()), Msg::MemoCommit]);
        assert_eq!(msgs, vec![Msg::MemoInput("x".into()), Msg::MemoCommit, Msg::PickDate("2024-10-04".into())]);
        let (acts, _) = msgs.into_iter().fold((vec![], m), |(mut acts, m), g| {
            let (m, a) = update(m, g, env());
            acts.extend(a);
            (acts, m)
        });
        assert_eq!(acts[0], Action::new("/api/records/mark", p(r#"{"date": "2024-10-05", "id": "C", "memo": "x"}"#)));
        assert_eq!(acts[1], records_action("2024-10-04"));
    }

    #[test]
    fn delete_record_flow() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("A".into()), env());
        let (m, a) = update(m, Msg::DeleteRecord, env());
        assert!(a.is_empty());
        assert_eq!(m.ask, Some((Ask::DeleteRecord, view::DELETE_ONE_QUESTION.into())));
        let (m, a) = update(m.clone(), Msg::Confirm(false), env());
        assert!(a.is_empty() && m.ask.is_none() && !m.deleting, "아니오면 아무것도 하지 않는다");
        let (m, _) = update(m, Msg::DeleteRecord, env());
        let (m, a) = update(m, Msg::Confirm(true), env());
        assert_eq!(a, vec![Action::new("/api/records/delete", p(r#"{"date": "2024-10-05", "ids": ["A"]}"#))]);
        assert!(m.deleting);
        assert!(!screen(&m, &p(r#"{"can_control": true}"#)).top.del_list, "지우는 동안 잠긴다");
        let (m, a) = reply(m, "/api/records/delete", r#"{"ok": true, "records": 1, "files": 1, "freed_mb": 0.18}"#);
        assert_eq!(a, vec![days_action()]);
        assert_eq!(m.top_msg, "기록 1건과 사진 1장을 지웠습니다 (0.2 MB)");
        assert_eq!(m.sel.as_deref(), Some("B"), "다음 줄을 고른다");
        assert_eq!(m.items.len(), 2, "화면 목록에서 바로 뺀다");
        assert!(m.deleting, "다시 받을 때까지 잠근다");
        let (m, a) = reply(m, "/api/records/days", r#"{"days": [{"date": "2024-10-05", "count": 2}]}"#);
        assert_eq!(a, vec![records_action("2024-10-05")]);
        let (m, _) = reply(m, "/api/records?date=2024-10-05", RECS);
        assert!(!m.deleting);
    }

    #[test]
    fn delete_unlocks_even_when_tick_and_open_interleave() {
        let t0 = Instant::now();
        let e = |s: u64| Env { ctl: true, now: t0 + Duration::from_secs(s) };
        let m = loaded();
        let (m, _) = update(m, Msg::Tick { seen: "2024-10-05:3".into(), today: Some("2024-10-05".into()) }, e(0));
        let (m, _) = update(m, Msg::Select("A".into()), e(0));
        let (m, _) = update(m, Msg::DeleteRecord, e(0));
        let (m, _) = update(m, Msg::Confirm(true), e(0));
        let (m, a) = reply(m, "/api/records/delete", r#"{"ok": true, "records": 1, "files": 1, "freed_mb": 0.18}"#);
        assert_eq!(a, vec![days_action()]);
        let (m, a) = update(m, Msg::Tick { seen: "2024-10-05:2".into(), today: Some("2024-10-05".into()) }, e(0));
        assert_eq!(a, vec![days_action()]);
        let (m, a) = update(m, Msg::Open { seen: "2024-10-05:2".into() }, e(0));
        assert_eq!(a, vec![days_action()]);
        assert_eq!(m.then, Some(Then::AfterDelete), "지운 뒤의 할 일이 덮이지 않는다");
        let days = r#"{"days": [{"date": "2024-10-05", "count": 2}]}"#;
        let (m, a) = reply(m, "/api/records/days", days);
        assert_eq!(a, vec![records_action("2024-10-05")]);
        assert!(m.deleting, "기록을 다시 받을 때까지는 잠근다");
        let (m, a) = reply(m, "/api/records/days", days);
        assert!(a.is_empty(), "할 일이 없는 남은 답");
        let (m, _) = reply(m, "/api/records?date=2024-10-05", RECS);
        assert!(!m.deleting && !m.unlock_on_records);
        let s = screen(&m, &p(r#"{"can_control": true}"#));
        assert!(s.top.del_list, "목록 지우기가 다시 눌린다");
    }

    #[test]
    fn delete_unlocks_when_days_fail_or_date_is_gone() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("A".into()), env());
        let (m, _) = update(m, Msg::DeleteRecord, env());
        let (m, _) = update(m, Msg::Confirm(true), env());
        let (m, _) = reply(m, "/api/records/delete", r#"{"ok": true, "records": 1, "files": 1, "freed_mb": 0}"#);
        let (m, _) = reply(m, "/api/records/days", r#"{"error": "끊김"}"#);
        assert!(!m.deleting, "다시 받기가 실패해도 풀린다");
        let (m, _) = update(m, Msg::DeleteList, env());
        let (m, _) = update(m, Msg::Confirm(true), env());
        assert!(m.deleting);
        let (m, _) = reply(m, "/api/records/delete", r#"{"ok": true, "records": 2, "files": 2, "freed_mb": 0}"#);
        let (m, a) = reply(m, "/api/records/days", r#"{"days": []}"#);
        assert!(a.is_empty() && !m.deleting, "날짜가 다 없어졌으면 받을 것 없이 풀린다");
    }

    #[test]
    fn delete_failure_keeps_selection() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("C".into()), env());
        let (m, _) = update(m, Msg::DeleteRecord, env());
        let (m, _) = update(m, Msg::Confirm(true), env());
        let (m, a) = reply(m, "/api/records/delete", r#"{"error": "지우지 못했습니다 (권한)"}"#);
        assert_eq!(a, vec![days_action()]);
        assert_eq!(m.top_msg, "지우지 못했습니다 (권한)");
        assert_eq!(m.sel.as_deref(), Some("C"));
        assert_eq!(m.items.len(), 3);
    }

    #[test]
    fn delete_list_in_chunks() {
        let items: Vec<String> = (0..5001).map(|i| format!(r#"{{"id": "R{i}", "mark": "none"}}"#)).collect();
        let body = format!(r#"{{"items": [{}], "units": {{}}}}"#, items.join(","));
        let (m, _) = update(Model::default(), Msg::Open { seen: String::new() }, env());
        let (m, _) = reply(m, "/api/records/days", r#"{"days": [{"date": "d", "count": 5001}]}"#);
        let (m, _) = reply(m, "/api/records?date=d", &body);
        let (m, _) = update(m, Msg::DeleteList, env());
        assert!(m.ask.as_ref().unwrap().1.starts_with("d · 전체\n기록 5001건 (정상 0건, 오류 0건, 미정 5001건)"));
        let (m, a) = update(m, Msg::Confirm(true), env());
        assert_eq!(list(a[0].body.at("ids")).len(), 5000);
        assert_eq!(m.top_msg, "기록 5001건을 지우는 중...");
        let (m, a) = reply(m, "/api/records/delete", r#"{"ok": true, "records": 5000, "files": 5000, "freed_mb": 900.5}"#);
        assert_eq!(list(a[0].body.at("ids")).iter().map(text).collect::<Vec<_>>(), ["R5000"]);
        let (m, a) = reply(m, "/api/records/delete", r#"{"ok": true, "records": 1, "files": 0, "freed_mb": 0}"#);
        assert_eq!(a, vec![days_action()]);
        assert_eq!(m.top_msg, "기록 5001건과 사진 5000장을 지웠습니다 (901 MB)");
        assert!(m.items.is_empty());
    }

    #[test]
    fn delete_list_removes_what_was_asked() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("C".into()), env());
        let (m, _) = update(m, Msg::DeleteList, env());
        let ids = |m: &Model| match &m.ask {
            Some((Ask::DeleteList { date, ids }, _)) => (date.clone(), ids.clone()),
            other => panic!("{other:?}"),
        };
        assert_eq!(ids(&m), ("2024-10-05".to_string(), vec!["A".to_string(), "B".to_string(), "C".to_string()]));
        assert!(m.ask.as_ref().unwrap().1.contains("기록 3건"));
        let more = RECS.replace(r#""items": ["#, r#""items": [{"id": "D", "time": "4", "face": 1, "mark": "none", "memo": "", "has_image": false},"#);
        let (m, _) = reply(m, "/api/records?date=2024-10-05", &more);
        assert_eq!(m.items.len(), 4);
        assert_eq!(ids(&m).1, ["A", "B", "C"], "물음이 정해 둔 것은 그대로");
        let (m, a) = update(m, Msg::Confirm(true), env());
        assert_eq!(a.len(), 1);
        assert_eq!(text(a[0].body.at("date")), "2024-10-05");
        assert_eq!(list(a[0].body.at("ids")).iter().map(text).collect::<Vec<_>>(), ["A", "B", "C"]);
        assert_eq!(m.top_msg, "기록 3건을 지우는 중...");
        assert_eq!(m.job.as_ref().and_then(|j| j.next.clone()), None, "고른 줄 C 는 지우는 것 가운데 있다");
        let m = loaded();
        let (m, _) = update(m, Msg::DeleteList, env());
        let (m, _) = reply(m, "/api/records?date=2024-10-05", &more);
        let (m, _) = update(m, Msg::Select("D".into()), env());
        let (m, _) = update(m, Msg::Confirm(true), env());
        assert_eq!(m.job.as_ref().and_then(|j| j.next.clone()), Some("D".to_string()));
        let m = loaded();
        let (m, _) = update(m, Msg::DeleteList, env());
        let (m, a) = update(m, Msg::Confirm(false), env());
        assert!(a.is_empty() && m.ask.is_none() && !m.deleting);
    }

    #[test]
    fn delete_list_stops_at_error() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("C".into()), env());
        let (m, _) = update(m, Msg::SetFilter(Filter::Only(Mark::Error)), env());
        assert_eq!(m.sel, None);
        let (m, _) = update(m, Msg::Select("B".into()), env());
        let (m, _) = update(m, Msg::DeleteList, env());
        let (m, _) = update(m, Msg::Confirm(true), env());
        let (m, _) = reply(m, "/api/records/delete", r#"{"error": "끊김"}"#);
        assert_eq!(m.top_msg, "끊김");
        assert_eq!(m.items.len(), 3, "다 지우지 못했으면 화면 목록은 그대로");
        assert_eq!(m.sel.as_deref(), Some("B"));
    }

    #[test]
    fn today_change_reloads_after_delay() {
        let m = loaded();
        let t0 = Instant::now();
        let (m, a) = update(m, Msg::Tick { seen: "2024-10-05:3".into(), today: Some("2024-10-05".into()) }, Env { ctl: true, now: t0 });
        assert!(a.is_empty(), "같으면 다시 받지 않는다");
        let (m, a) = update(m, Msg::Tick { seen: "2024-10-05:4".into(), today: Some("2024-10-05".into()) }, Env { ctl: true, now: t0 });
        assert_eq!(a, vec![days_action()], "처음 바뀌면 바로");
        let (m, a) = reply(m, "/api/records/days", r#"{"days": [{"date": "2024-10-05", "count": 4}]}"#);
        assert_eq!(a, vec![records_action("2024-10-05")], "오늘을 보고 있으면 기록도");
        let (m, a) = update(m, Msg::Tick { seen: "2024-10-05:5".into(), today: Some("2024-10-05".into()) }, Env { ctl: true, now: t0 + Duration::from_secs(1) });
        assert!(a.is_empty(), "3초 안에는 미룬다");
        let (_, a) = update(m, Msg::Tick { seen: "2024-10-05:5".into(), today: Some("2024-10-05".into()) }, Env { ctl: true, now: t0 + Duration::from_secs(3) });
        assert_eq!(a, vec![days_action()]);
    }

    #[test]
    fn today_change_on_other_day_skips_records() {
        let m = loaded();
        let (m, _) = update(m, Msg::Tick { seen: "2024-10-07:1".into(), today: Some("2024-10-07".into()) }, env());
        let (_, a) = reply(m, "/api/records/days", r#"{"days": [{"date": "2024-10-07", "count": 1}, {"date": "2024-10-05", "count": 3}]}"#);
        assert!(a.is_empty(), "다른 날짜를 보고 있으면 그 목록은 다시 받지 않는다");
    }

    #[test]
    fn goto_face_and_original() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("A".into()), env());
        let (m, _) = update(m, Msg::GotoFace(2), env());
        assert_eq!(m.sel.as_deref(), Some("B"));
        let (m, _) = update(m, Msg::GotoFace(9), env());
        assert_eq!(m.sel.as_deref(), Some("B"), "없는 면은 그대로");
        let (m, _) = update(m, Msg::ToggleOriginal, env());
        assert!(m.orig);
        let d = screen(&m, &Py::Null).detail.unwrap();
        assert!(d.draw.is_none(), "원본 사진에는 그리지 않는다");
        let (m, _) = update(m, Msg::Select("C".into()), env());
        assert!(!m.orig, "다른 줄을 고르면 결과 그림으로");
        let (m, _) = update(m, Msg::ToggleOriginal, env());
        assert!(!m.orig, "사진 없는 기록은 바꾸지 않는다");
        let d = screen(&m, &p(r#"{"can_control": true}"#)).detail.unwrap();
        assert_eq!(d.image.gone, "사진을 저장하지 않은 기록입니다");
        assert!(d.marks_enabled && d.del_enabled);
    }

    #[test]
    fn shown_rows_stay_after_moving_back_up() {
        let items: Vec<String> = (0..450).map(|i| format!(r#"{{"id": "R{i}", "mark": "none"}}"#)).collect();
        let body = format!(r#"{{"items": [{}], "units": {{}}}}"#, items.join(","));
        let (m, _) = update(Model::default(), Msg::Open { seen: String::new() }, env());
        let (m, _) = reply(m, "/api/records/days", r#"{"days": [{"date": "d", "count": 450}]}"#);
        let (m, _) = reply(m, "/api/records?date=d", &body);
        assert_eq!(row_ids(&m).len(), PAGE);
        let (m, _) = update(m, Msg::Select("R250".into()), env());
        assert_eq!((m.shown, row_ids(&m).len()), (2 * PAGE, 2 * PAGE));
        let (m, _) = update(m, Msg::Select("R10".into()), env());
        assert_eq!(row_ids(&m).len(), 2 * PAGE, "위로 옮겨도 400줄");
        let (m, _) = update(m, Msg::ShowMore, env());
        assert_eq!(screen(&m, &Py::Null).rows.len(), 450);
        assert_eq!(m.shown, 3 * PAGE, "더 보기는 600 으로");
        let (m, _) = update(m, Msg::SetFilter(Filter::All), env());
        assert_eq!(m.shown, PAGE, "거르기를 누르면 처음으로 (고른 R10 은 그 안에 있다)");
        let (m, _) = update(m, Msg::Select("R420".into()), env());
        let (m, _) = update(m, Msg::SetFilter(Filter::All), env());
        assert_eq!(m.shown, 3 * PAGE, "고른 줄이 뒤에 있으면 그 줄까지 다시 늘린다");
    }

    #[test]
    fn product_filter_and_more() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("A".into()), env());
        let (m, _) = update(m, Msg::PickProduct("X".into()), env());
        assert_eq!(m.sel, None);
        assert_eq!(screen(&m, &Py::Null).note, "고른 조건에 맞는 기록이 없습니다");
        let (m, _) = update(m, Msg::ShowMore, env());
        assert_eq!(m.shown, 2 * PAGE);
        let st = p(r#"{"products": [{"code": "A"}, {"code": "X", "name": "x"}], "storage": {"used_mb": 0.7, "limit_mb": 3072, "images": 4}, "today": {"date": "d", "count": 2}}"#);
        let s = screen(&m, &st);
        assert_eq!(s.top.product_at, 2);
        assert_eq!(s.top.storage, "사진 4장 · 0.7 MB");
        assert_eq!(seen_of(&st), "d:2");
        assert_eq!(today_of(&st).as_deref(), Some("d"));
        assert_eq!(seen_of(&Py::Null), "");
    }

    #[test]
    fn memo_typed_before_the_mark_reply_is_kept() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("A".into()), env());
        let (m, _) = update(m, Msg::MemoSync { focused: false }, env());
        assert_eq!(m.memo, "");
        let (m, a) = update(m, Msg::SetMark(Mark::Error), env());
        assert_eq!(a, vec![Action::new("/api/records/mark", p(r#"{"date": "2024-10-05", "id": "A", "mark": "error"}"#))]);
        let (m, _) = update(m, Msg::MemoInput("나사 머리 확인".into()), env());
        let (m, _) = update(m, Msg::MemoSync { focused: true }, env());
        assert_eq!(m.memo, "나사 머리 확인");
        let item = r#"{"ok": true, "item": {"id": "A", "time": "3", "face": 1, "mark": "error", "memo": "", "unit": "U", "has_image": true}}"#;
        let (m, _) = update(m, Msg::Reply { path: "/api/records/mark".into(), req: a[0].body.clone(), body: p(item) }, env());
        assert_eq!(view::mark_of(&m.items[0]), Mark::Error);
        let (m, _) = update(m, Msg::MemoSync { focused: true }, env());
        assert_eq!(m.memo, "나사 머리 확인", "적는 중인 메모를 표시의 답이 덮었다");
        let (_, a) = update(m, Msg::MemoCommit, env());
        assert_eq!(a, vec![Action::new("/api/records/mark", p(r#"{"date": "2024-10-05", "id": "A", "memo": "나사 머리 확인"}"#))]);
    }

    #[test]
    fn memo_typed_again_before_the_memo_reply_is_kept() {
        let m = loaded();
        let (m, _) = update(m, Msg::Select("B".into()), env());
        let (m, _) = update(m, Msg::MemoSync { focused: false }, env());
        assert_eq!(m.memo, "확인");
        let (m, _) = update(m, Msg::MemoInput("확인 1".into()), env());
        let (m, a) = update(m, Msg::MemoCommit, env());
        assert_eq!(a.len(), 1);
        let (m, _) = update(m, Msg::MemoSync { focused: false }, env());
        assert_eq!(m.memo, "확인 1", "답을 기다리는 동안 칸을 되돌리지 않는다");
        let (m, _) = update(m, Msg::MemoInput("확인 1차 끝".into()), env());
        let (m, _) = update(m, Msg::MemoSync { focused: true }, env());
        let item = r#"{"ok": true, "item": {"id": "B", "time": "2", "face": 2, "mark": "error", "memo": "확인 1", "unit": "U", "has_image": true}}"#;
        let (m, _) = update(m, Msg::Reply { path: "/api/records/mark".into(), req: a[0].body.clone(), body: p(item) }, env());
        let (m, _) = update(m, Msg::MemoSync { focused: true }, env());
        assert_eq!(m.memo, "확인 1차 끝", "더 적은 글을 먼저 보낸 메모의 답이 덮었다");
        let (m, a) = update(m, Msg::MemoCommit, env());
        assert_eq!(a, vec![Action::new("/api/records/mark", p(r#"{"date": "2024-10-05", "id": "B", "memo": "확인 1차 끝"}"#))]);
        assert!(m.memo_hold);
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;
    use crate::store::loads;

    fn env(ctl: bool) -> Env {
        Env { ctl, now: Instant::now() }
    }

    fn loaded() -> Model {
        let (m, _) = update(Model::default(), Msg::Open { seen: "2024-10-22:2".into() }, env(true));
        let body = loads(r#"{"days": [{"date": "2024-10-22", "count": 2}]}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/records/days".into(), req: Py::Null, body }, env(true));
        let body = loads(r#"{"date": "2024-10-22", "items": [{"id": "A", "mark": "none", "memo": "앞"}, {"id": "B", "mark": "none"}], "units": {}}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/records?date=2024-10-22".into(), req: Py::Null, body }, env(true));
        let (m, _) = update(m, Msg::Select("A".into()), env(true));
        m
    }

    #[test]
    fn change_place_is_asked_only_when_allowed() {
        let (m, a) = update(loaded(), Msg::ChangePlace, env(true));
        assert!(m.place_req && a.is_empty());
        let (m, _) = update(loaded(), Msg::ChangePlace, env(false));
        assert!(!m.place_req, "보기 전용 화면");
        let (m, _) = update(Model { deleting: true, ..loaded() }, Msg::ChangePlace, env(true));
        assert!(!m.place_req, "지우는 중");
    }

    #[test]
    fn place_changed_forgets_the_old_folder_and_reloads() {
        let m = loaded();
        assert_eq!((m.items.len(), m.date.as_deref(), m.sel.as_deref()), (2, Some("2024-10-22"), Some("A")));
        let (m, a) = update(Model { top_msg: "기록 1건을 지웠습니다".into(), ..m }, Msg::PlaceChanged, env(true));
        assert_eq!(a, vec![days_action()]);
        assert!(m.items.is_empty() && m.days.is_empty() && m.date.is_none() && m.sel.is_none() && m.detail.is_none() && m.memo_for.is_none());
        assert!(m.busy && m.top_msg.is_empty() && m.scroll_top);
        let body = loads(r#"{"days": [{"date": "2024-10-20", "count": 1}]}"#).unwrap();
        let (m, a) = update(m, Msg::Reply { path: "/api/records/days".into(), req: Py::Null, body }, env(true));
        assert_eq!(a, vec![records_action("2024-10-20")]);
        let (m, _) = update(m, Msg::PlaceChanged, env(true));
        let (m, a) = update(m, Msg::Reply { path: "/api/records/days".into(), req: Py::Null, body: loads(r#"{"days": []}"#).unwrap() }, env(true));
        assert!(a.is_empty() && m.date.is_none() && !m.busy);
    }

    #[test]
    fn place_line_and_answers() {
        let st = loads(r#"{"can_control": true, "settings": {"records_dir": "/media/tester/USB/기록"}, "storage": {}}"#).unwrap();
        let sc = screen(&loaded(), &st);
        assert_eq!((sc.top.place.as_str(), sc.top.place_enabled), ("/media/tester/USB/기록", true));
        assert!(!screen(&Model { deleting: true, ..loaded() }, &st).top.place_enabled);
        assert_eq!(place_of(&Py::Null), "");
        assert_eq!(place_action("/a b"), Action::new("/api/records/dir", loads(r#"{"dir": "/a b"}"#).unwrap()));
        assert_eq!(place_answer(&loads(r#"{"ok": true, "dir": "/a"}"#).unwrap()), Ok("/a".into()));
        assert_eq!(place_answer(&loads(r#"{"error": "쓸 수 없는 폴더"}"#).unwrap()), Err("쓸 수 없는 폴더".into()));
        let short = |e: &str| place_answer(&Py::Dict(crate::pydict![("error", e)]));
        assert_eq!(short(crate::inspector::BUSY_TEXT), Err("검사 중".into()));
        assert_eq!(short(crate::inspector::CAPTURE_BUSY_TEXT), Err("검사 중".into()));
        assert_eq!(short(crate::store::place::COMPARING_TEXT), Err("비교 중".into()));
        assert_eq!(short("설정 파일을 쓰지 못했습니다: [Errno 13] Permission denied: '/opt/screw-rs/settings.json'"), Err("설정 파일을 쓸 수 없음".into()));
        assert_eq!(short("알 수 없는 오류"), Err("바꾸지 못함".into()));
        assert_eq!(place_answer(&crate::gui::refusal(PLACE_PATH)), Err("검사 중".into()));
    }
}
