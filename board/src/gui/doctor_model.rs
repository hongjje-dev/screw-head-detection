//! 설치 점검 창의 상태와 규칙.
//! 언제 무엇을 묻고 언제 다음 단계로 갈지 정한다.

use super::Action;
use super::tuning::model::{Bar, EASY_RELEASE, EASY_START, EASY_STATE, EASY_STOP, EASY_UNDO, POLL_EVERY, POLL_FAILS, RELEASE_EVERY, Run, easy_refusal, end_error, frac_next};
use crate::doctor::rules::{self, Move};
use crate::doctor::store::Entry;
use crate::doctor::{self, ITEMS, Item, Light, Mode, STEPS, Step, Verdict};
use crate::store::Py;
use std::time::{Duration, Instant};

pub const TITLE: &str = "설치 점검";
pub const NEXT_TEXT: &str = "다음";
pub const FINISH_TEXT: &str = "끝내기";
pub const SHARP_TEXT: &str = "선명함";
pub const SEEN_TEXT: &str = "확인";
pub const SHOOT_TEXT: &str = "사진 찍기";
pub const RETAKE_TEXT: &str = "다시 찍기";
pub const NOW_TEXT: &str = "지금";
pub const REG_TEXT: &str = "등록";
pub const WELCOME_TEXT: &str = "점검이 끝났습니다";
pub const START_TEXT: &str = "검사 시작";

pub fn face_text(n: u32) -> String {
    format!("{n}면")
}

pub fn pick_text(n: u32) -> String {
    format!("{n}면 맞음")
}

pub const PREFIX: &str = "/api/doctor/";
pub const OPEN: &str = "/api/doctor/open";
pub const AUTO: &str = "/api/doctor/auto";
pub const LOOK: &str = "/api/doctor/look";
pub const TEST_START: &str = "/api/doctor/test/start";
pub const TEST: &str = "/api/doctor/test";
pub const PICK: &str = "/api/doctor/pick";
pub const DROP: &str = "/api/doctor/drop";
pub const FINISH: &str = "/api/doctor/finish";
pub const CLOSE: &str = "/api/doctor/close";

pub const AUTO_EVERY: Duration = Duration::from_millis(doctor::AUTO_EVERY_MS);
pub const LOOK_EVERY: Duration = Duration::from_millis(doctor::LOOK_EVERY_MS);
pub const IDLE_WAKE: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screw {
    pub n: u32,
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub found: bool,
    pub read: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crop {
    pub n: u32,
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub photo: String,
    pub px: f64,
    pub py: f64,
    pub pr: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub w: f64,
    pub h: f64,
    pub face: Option<u32>,
    pub sure: bool,
    pub found: usize,
    pub expected: usize,
    pub e: Option<f64>,
    pub targets: Vec<[f64; 3]>,
    pub height: Verdict,
    pub mv: Move,
    pub bright: Verdict,
    pub brightness: Option<f64>,
    pub screws: Vec<Screw>,
    pub unread: Vec<u32>,
    pub lines: bool,
    pub focus: Option<Crop>,
    pub size: Option<super::doctor_size_model::SizeSeen>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub face: u32,
    pub light: Light,
    pub reason: String,
    pub notes: Vec<String>,
    pub num: Option<f64>,
    pub total: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Welcome {
    pub name: String,
    pub date: String,
    pub faces: Vec<(u32, Light, String)>,
    pub steps: Vec<(Step, Light)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub open: bool,
    pub mode: Option<Mode>,
    pub now: Option<Instant>,
    pub at: usize,
    pub advanced: bool,
    pub ready: bool,
    pub items: Vec<Entry>,
    pub auto: Option<Light>,
    pub waiting: bool,
    pub can_finish: bool,
    pub auto_out: bool,
    pub auto_at: Option<Instant>,
    pub code: String,
    pub name: String,
    pub faces_n: u32,
    pub date: String,
    pub seen: Option<Seen>,
    pub look_failed: bool,
    pub look_out: bool,
    pub look_at: Option<Instant>,
    pub undo: bool,
    pub focus: bool,
    pub glare: bool,
    pub test_started: bool,
    pub start_out: bool,
    pub faces: Vec<Face>,
    pub next: Option<u32>,
    pub shot_out: bool,
    pub ask: Option<u32>,
    pub test_err: String,
    pub failed: Option<u32>,
    pub run: Run,
    pub finishing: bool,
    pub bar: Bar,
    pub state_out: bool,
    pub state_at: Option<Instant>,
    pub poll_fails: u32,
    pub undo_out: bool,
    pub fitted: bool,
    pub fit_err: String,
    pub release_at: Option<Instant>,
    pub finish_out: bool,
    pub err: String,
    pub welcome: Option<Welcome>,
}

impl Doc {
    pub fn cur(&self) -> Step {
        STEPS[self.at.min(STEPS.len() - 1)]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open { mode: Mode, now: Instant },
    Tick { now: Instant },
    Held,
    Go(Step),
    Next,
    Check(Step, bool),
    Shoot,
    Pick,
    Retake,
    Fit,
    Stop,
    Undo,
    Finish,
    Start,
    Close,
    Reply { path: String, body: Py, now: Instant },
}

fn due(at: Option<Instant>, now: Instant, every: Duration) -> bool {
    at.is_none_or(|t| now.saturating_duration_since(t) >= every)
}

fn flag(v: &Py) -> bool {
    matches!(v, Py::Bool(true))
}

fn uint(v: &Py) -> Option<u32> {
    v.finite_num().filter(|x| *x >= 0.0 && *x <= u32::MAX as f64).map(|x| x as u32)
}

fn count(v: &Py) -> usize {
    uint(v).unwrap_or(0) as usize
}

fn text(v: &Py) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn light_of(v: &Py) -> Light {
    Light::from_key(v.as_str().unwrap_or(""))
}

fn verdict_of(v: &Py) -> Verdict {
    Verdict { light: light_of(v.at("light")), reason: text(v.at("reason")), num: v.at("num").finite_num() }
}

fn move_of(v: &Py) -> Move {
    match v.as_str() {
        Some("lower") => Move::Lower,
        Some("raise") => Move::Raise,
        _ => Move::None,
    }
}

fn list(v: &Py) -> &[Py] {
    v.as_list().unwrap_or(&[])
}

fn face_act(path: &str, face: u32) -> Action {
    Action::new(path, Py::Dict(crate::pydict![("face", face as i64)]))
}

pub fn seen_of(body: &Py) -> Seen {
    let n = |v: &Py| v.finite_num().unwrap_or(0.0);
    let focus = body.at("focus");
    Seen {
        w: n(body.at("w")),
        h: n(body.at("h")),
        face: uint(body.at("face")).filter(|f| *f > 0),
        sure: flag(body.at("sure")),
        found: count(body.at("found")),
        expected: count(body.at("expected")),
        e: body.at("e").finite_num(),
        targets: list(body.at("targets")).iter().filter_map(|t| t.as_list()).filter(|t| t.len() == 3).map(|t| [n(&t[0]), n(&t[1]), n(&t[2])]).collect(),
        height: verdict_of(body.at("height")),
        mv: move_of(body.at("height").at("move")),
        bright: verdict_of(body.at("bright")),
        brightness: body.at("brightness").finite_num(),
        screws: list(body.at("screws")).iter().map(|s| Screw { n: uint(s.at("n")).unwrap_or(0), x: n(s.at("x")), y: n(s.at("y")), r: n(s.at("r")), found: flag(s.at("found")), read: flag(s.at("read")) }).collect(),
        unread: list(body.at("unread_screws")).iter().filter_map(uint).collect(),
        lines: !body.as_dict().and_then(|d| d.get("unread_screws")).is_some_and(Py::is_null),
        focus: focus.as_dict().map(|_| Crop { n: uint(focus.at("n")).unwrap_or(0), x: n(focus.at("x")), y: n(focus.at("y")), r: n(focus.at("r")), photo: text(focus.at("photo")), px: n(focus.at("px")), py: n(focus.at("py")), pr: n(focus.at("pr")) }),
        size: super::doctor_size_model::size_of(body.at("size")),
    }
}

fn faces_of(v: &Py) -> Vec<Face> {
    list(v)
        .iter()
        .map(|f| Face { face: uint(f.at("face")).unwrap_or(0), light: light_of(f.at("light")), reason: text(f.at("reason")), notes: list(f.at("notes")).iter().map(text).collect(), num: None, total: None })
        .collect()
}

fn go(d: &mut Doc, step: Step) {
    d.at = step.index();
    if step.looks() && !d.look_out {
        d.look_at = None;
    }
}

fn take_auto(d: &mut Doc, body: &Py, now: Instant) {
    d.auto_out = false;
    d.auto_at = Some(now);
    if easy_refusal(body).is_some() {
        return;
    }
    if let Some(items) = body.at("items").as_list() {
        d.items = items.iter().map(|i| Entry { key: text(i.at("key")), light: light_of(i.at("light")), reason: text(i.at("reason")), num: i.at("num").finite_num() }).collect();
    }
    d.auto = body.at("light").as_str().map(Light::from_key);
    let was = d.waiting;
    d.waiting = flag(body.at("waiting"));
    d.can_finish = flag(body.at("can_finish"));
    if was && !d.waiting && !d.look_out {
        d.look_at = None;
    }
    if d.cur() == Step::Auto && !d.advanced && d.auto == Some(Light::Green) {
        d.advanced = true;
        go(d, Step::Height);
    }
}

fn can_shoot(d: &Doc) -> bool {
    d.test_started && !d.shot_out && !d.waiting && d.run == Run::Idle && !d.undo_out && !d.finish_out
}

fn shoot(d: &mut Doc, acts: &mut Vec<Action>) {
    if let Some(n) = d.next.filter(|_| can_shoot(d) && d.ask.is_none()) {
        d.shot_out = true;
        d.test_err.clear();
        acts.push(face_act(TEST, n));
    }
}

fn take_shot(d: &mut Doc, path: &str, body: &Py) {
    d.shot_out = false;
    if let Some(e) = easy_refusal(body) {
        d.test_err = e;
        if path == PICK {
            d.ask = None;
        }
        return;
    }
    if let Some(n) = uint(body.at("ask").at("face")) {
        d.ask = Some(n);
        return;
    }
    d.ask = None;
    let r = body.at("result");
    if r.as_dict().is_none() {
        return;
    }
    if body.at("faces").as_list().is_some() {
        d.faces = faces_of(body.at("faces"));
    }
    let face = uint(r.at("face")).unwrap_or(0);
    if let Some(f) = d.faces.iter_mut().find(|f| f.face == face) {
        f.num = r.at("num").finite_num();
        f.total = r.at("expected").finite_num();
    }
    d.failed = (light_of(r.at("light")) != Light::Green).then_some(face);
    d.next = uint(body.at("next"));
    d.can_finish = flag(body.at("can_finish"));
}

fn welcome_of(d: &Doc, body: &Py) -> Welcome {
    let w = body.at("welcome");
    let pick = |a: String, b: &str| if a.trim().is_empty() { b.to_string() } else { a };
    let name = pick(pick(text(w.at("name")), &d.name), &d.code);
    let mut faces: Vec<(u32, Light, String)> = list(w.at("faces")).iter().map(|f| (uint(f.at("face")).unwrap_or(0), light_of(f.at("light")), text(f.at("photo")))).collect();
    if faces.is_empty() {
        faces = d.faces.iter().map(|f| (f.face, f.light, String::new())).collect();
    }
    let mut steps: Vec<(Step, Light)> = list(w.at("steps")).iter().filter_map(|s| Some((Step::from_key(s.at("key").as_str()?)?, light_of(s.at("light"))))).collect();
    if steps.len() != STEPS.len() {
        steps = rows(d).iter().map(|r| (r.step, r.light)).collect();
    }
    Welcome { name, date: pick(text(w.at("date")), &d.date), faces, steps }
}

fn take_fit(d: &mut Doc, path: &str, body: &Py, now: Instant) {
    let error = easy_refusal(body);
    let undo_flag = |d: &mut Doc| {
        if let Py::Bool(u) = body.at("undo") {
            d.undo = *u;
        }
    };
    let look_again = |d: &mut Doc| (d.look_at, d.seen) = (None, None);
    match path {
        EASY_STATE => {
            d.state_out = false;
            d.state_at = Some(now);
            if let Some(text) = error {
                if d.run != Run::Idle {
                    d.poll_fails += 1;
                    if d.poll_fails >= POLL_FAILS {
                        (d.run, d.finishing, d.bar) = (Run::Idle, false, Bar::default());
                        d.fit_err = text;
                        look_again(d);
                    }
                }
                return;
            }
            d.poll_fails = 0;
            undo_flag(d);
            let n = |k: &str| count(body.at(k));
            match (flag(body.at("running")), d.run) {
                (_, Run::Starting) | (_, Run::Idle) => {}
                (true, _) => {
                    d.finishing = body.at("phase").as_str() == Some("finish");
                    d.bar = frac_next(d.bar, n("done"), n("total"));
                }
                (false, _) => {
                    (d.run, d.finishing, d.bar) = (Run::Idle, false, Bar::default());
                    d.fit_err = end_error(body);
                    d.fitted |= flag(body.at("saved"));
                    look_again(d);
                }
            }
        }
        EASY_START => {
            if d.run == Run::Starting {
                match error {
                    Some(text) => {
                        d.run = Run::Idle;
                        d.fit_err = text;
                    }
                    None => (d.run, d.finishing, d.bar, d.state_at, d.poll_fails) = (Run::Running, false, Bar::default(), None, 0),
                }
            }
        }
        EASY_STOP => {
            if error.is_some() && d.run == Run::Stopping {
                d.run = Run::Running;
            }
        }
        EASY_UNDO => {
            d.undo_out = false;
            match error {
                Some(text) => d.fit_err = text,
                None => {
                    undo_flag(d);
                    look_again(d);
                }
            }
        }
        _ => {}
    }
}

fn reply(mut d: Doc, path: &str, body: &Py, now: Instant) -> (Doc, Vec<Action>) {
    if !d.open {
        return (d, vec![]);
    }
    match path {
        OPEN => {
            d.ready = true;
            if let Some(e) = easy_refusal(body) {
                (d.auto_out, d.auto_at) = (false, Some(now));
                d.err = e;
                return (d, vec![]);
            }
            let p = body.at("product");
            (d.code, d.name, d.faces_n) = (text(p.at("code")), text(p.at("name")), uint(p.at("faces")).unwrap_or(0));
            d.date = text(body.at("date"));
            take_auto(&mut d, body, now);
        }
        AUTO => take_auto(&mut d, body, now),
        LOOK => {
            d.look_out = false;
            d.look_at = Some(now);
            if d.run != Run::Idle || d.undo_out {
                return (d, vec![]);
            }
            match easy_refusal(body) {
                Some(_) => (d.seen, d.look_failed) = (None, true),
                None => {
                    (d.seen, d.look_failed) = (Some(seen_of(body)), false);
                    if let Py::Bool(u) = body.at("undo") {
                        d.undo = *u;
                    }
                }
            }
        }
        TEST_START => {
            d.start_out = false;
            match easy_refusal(body) {
                Some(e) => d.test_err = e,
                None => {
                    d.test_started = true;
                    d.faces = faces_of(body.at("faces"));
                    d.next = uint(body.at("next")).or(Some(1));
                    (d.ask, d.failed) = (None, None);
                }
            }
        }
        TEST | PICK => take_shot(&mut d, path, body),
        FINISH => {
            d.finish_out = false;
            match easy_refusal(body) {
                Some(e) => d.err = e,
                None => d.welcome = Some(welcome_of(&d, body)),
            }
        }
        EASY_START | EASY_STATE | EASY_STOP | EASY_UNDO => take_fit(&mut d, path, body, now),
        _ => {}
    }
    (d, vec![])
}

fn tick(mut d: Doc, now: Instant) -> (Doc, Vec<Action>) {
    d.now = Some(now);
    if !d.open || d.welcome.is_some() {
        return (d, vec![]);
    }
    let mut acts = vec![];
    if !d.auto_out && due(d.auto_at, now, AUTO_EVERY) {
        d.auto_out = true;
        acts.push(Action::bare(AUTO));
    }
    let idle = d.run == Run::Idle && !d.undo_out;
    if d.ready && d.cur().looks() && !d.waiting && idle && !d.look_out && due(d.look_at, now, LOOK_EVERY) {
        d.look_out = true;
        acts.push(Action::bare(LOOK));
    }
    if d.ready && d.cur() == Step::Test && !d.test_started && !d.start_out && !d.waiting && d.test_err.is_empty() {
        d.start_out = true;
        acts.push(Action::bare(TEST_START));
    }
    if matches!(d.run, Run::Running | Run::Stopping) && !d.state_out && due(d.state_at, now, POLL_EVERY) {
        d.state_out = true;
        acts.push(Action::bare(EASY_STATE));
    }
    (d, acts)
}

pub fn update(mut d: Doc, msg: Msg) -> (Doc, Vec<Action>) {
    if !d.open && !matches!(msg, Msg::Open { .. }) {
        return (d, vec![]);
    }
    let mut acts = vec![];
    match msg {
        Msg::Open { mode, now } => {
            d = Doc { open: true, mode: Some(mode), now: Some(now), auto_out: true, ..Doc::default() };
            acts.push(Action::bare(OPEN));
        }
        Msg::Tick { now } => return tick(d, now),
        Msg::Held => {
            if let Some(now) = d.now.filter(|now| d.welcome.is_none() && !d.shot_out && d.ask.is_none() && due(d.release_at, *now, RELEASE_EVERY)) {
                d.release_at = Some(now);
                acts.push(Action::bare(EASY_RELEASE));
            }
        }
        Msg::Go(step) => {
            if d.welcome.is_none() {
                go(&mut d, step);
            }
        }
        Msg::Next => {
            if let Some(step) = d.cur().next().filter(|_| d.welcome.is_none()) {
                go(&mut d, step);
            }
        }
        Msg::Check(step, on) => match step {
            Step::Focus => d.focus = on,
            Step::Glare => d.glare = on,
            _ => {}
        },
        Msg::Shoot => {
            if !d.test_started {
                d.test_err.clear();
            } else {
                shoot(&mut d, &mut acts);
            }
        }
        Msg::Pick => {
            if let Some(n) = d.ask.filter(|_| can_shoot(&d)) {
                d.shot_out = true;
                d.test_err.clear();
                acts.push(face_act(PICK, n));
            }
        }
        Msg::Retake => {
            if d.ask.is_some() && !d.shot_out {
                d.ask = None;
                acts.push(Action::bare(DROP));
                shoot(&mut d, &mut acts);
            }
        }
        Msg::Fit => {
            if d.run == Run::Idle && !d.waiting && !d.undo_out && !d.shot_out {
                (d.run, d.finishing, d.bar) = (Run::Starting, false, Bar::default());
                d.fit_err.clear();
                acts.push(Action::bare(EASY_START));
            }
        }
        Msg::Stop => {
            if d.run == Run::Running && !d.finishing {
                d.run = Run::Stopping;
                acts.push(Action::bare(EASY_STOP));
            }
        }
        Msg::Undo => {
            if d.run == Run::Idle && d.undo && !d.undo_out && !d.shot_out {
                d.undo_out = true;
                d.fit_err.clear();
                acts.push(Action::bare(EASY_UNDO));
            }
        }
        Msg::Finish => {
            if d.can_finish && !d.finish_out && !d.shot_out && d.welcome.is_none() {
                d.finish_out = true;
                d.err.clear();
                acts.push(Action::new(FINISH, Py::Dict(crate::pydict![("focus", d.focus), ("glare", d.glare)])));
            }
        }
        Msg::Start | Msg::Close => {
            if d.run != Run::Idle {
                acts.push(Action::bare(EASY_STOP));
            }
            acts.push(Action::bare(CLOSE));
            d = Doc::default();
        }
        Msg::Reply { path, body, now } => return reply(d, &path, &body, now),
    }
    (d, acts)
}

pub fn wake(d: &Doc, now: Instant) -> Option<Duration> {
    if !d.open || d.welcome.is_some() {
        return None;
    }
    if d.run != Run::Idle {
        return Some(POLL_EVERY);
    }
    let left = |at: Option<Instant>, every: Duration| at.map_or(Duration::ZERO, |t| every.saturating_sub(now.saturating_duration_since(t)));
    let auto = if d.auto_out { IDLE_WAKE } else { left(d.auto_at, AUTO_EVERY) };
    let look = if d.cur().looks() && !d.look_out && !d.waiting { left(d.look_at, LOOK_EVERY) } else { IDLE_WAKE };
    Some(auto.min(look).clamp(Duration::from_millis(50), IDLE_WAKE))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub step: Step,
    pub light: Light,
    pub num: String,
    pub line: String,
    pub open: bool,
}

fn light(d: &Doc, step: Step) -> Light {
    let seen = d.seen.as_ref();
    match step {
        Step::Auto => d.auto.unwrap_or(Light::Grey),
        Step::Height => seen.map_or(Light::Grey, |s| s.height.light),
        Step::Focus => rules::tick(d.focus),
        Step::Bright => seen.map_or(Light::Grey, |s| s.bright.light),
        Step::Glare => rules::tick(d.glare),
        Step::Test => rules::test_light(&d.faces.iter().map(|f| f.light).collect::<Vec<_>>()),
    }
}

fn unknown() -> String {
    rules::text("unknown", None, None)
}

fn height_line(v: &Verdict, expected: usize) -> String {
    match v.reason.as_str() {
        _ if v.light == Light::Green => String::new(),
        "other_face" => rules::text("face3", None, None),
        "not_all" => rules::text("not_all", v.num, Some(expected as f64)),
        r => rules::text(r, v.num, None),
    }
}

fn line(d: &Doc, step: Step) -> String {
    if d.waiting {
        return rules::text("waiting", None, None);
    }
    let seen = d.seen.as_ref();
    let lost = d.look_failed || seen.is_some_and(|s| !s.sure);
    match step {
        Step::Auto => String::new(),
        Step::Height => match seen {
            Some(s) => height_line(&s.height, s.expected),
            None if d.look_failed => unknown(),
            None => String::new(),
        },
        Step::Focus => {
            if d.look_failed || seen.is_some_and(|s| s.focus.is_none()) { unknown() } else { String::new() }
        }
        Step::Bright => {
            if !d.fit_err.is_empty() {
                d.fit_err.clone()
            } else {
                seen.filter(|s| matches!(s.bright.light, Light::Yellow | Light::Red)).map_or_else(String::new, |s| rules::text(&s.bright.reason, s.bright.num, None))
            }
        }
        Step::Glare => {
            if lost { unknown() } else { String::new() }
        }
        Step::Test => {
            if !d.test_err.is_empty() {
                return d.test_err.clone();
            }
            d.failed.and_then(|n| d.faces.iter().find(|f| f.face == n)).filter(|f| f.light != Light::Green).map_or_else(String::new, |f| rules::text(&f.reason, f.num, f.total))
        }
    }
}

fn num_text(d: &Doc, step: Step) -> String {
    if d.waiting {
        return String::new();
    }
    let seen = d.seen.as_ref();
    match step {
        Step::Bright => seen.and_then(|s| s.brightness).map_or_else(String::new, |b| format!("{b:.0}")),
        Step::Glare => seen.filter(|s| s.sure && s.lines).map_or_else(String::new, |s| s.unread.len().to_string()),
        Step::Test => format!("{}/{}", d.faces.iter().filter(|f| f.light == Light::Green).count(), d.faces_n.max(d.faces.len() as u32)),
        Step::Auto | Step::Height | Step::Focus => String::new(),
    }
}

pub fn head_camera(d: &Doc, cam_ok: bool, label: &str) -> (Light, String) {
    if d.waiting {
        (Light::Grey, String::new())
    } else if cam_ok {
        (Light::Green, label.to_string())
    } else {
        (Light::Red, String::new())
    }
}

pub fn rows(d: &Doc) -> [Row; 6] {
    STEPS.map(|step| {
        let open = d.cur() == step;
        let light = if d.waiting { Light::Grey } else { light(d, step) };
        let refused = step == Step::Bright && !d.fit_err.is_empty();
        let line = if open && (light != Light::Green || refused) { line(d, step) } else { String::new() };
        Row { step, light, num: num_text(d, step), line, open }
    })
}

pub fn items(d: &Doc) -> Vec<(Light, &'static str, String)> {
    if d.auto == Some(Light::Green) {
        return vec![];
    }
    ITEMS
        .iter()
        .filter_map(|item| {
            let e = d.items.iter().find(|e| e.key == item.key());
            let light = e.map_or(Light::Grey, |e| e.light);
            if !rules::item_shown(*item, light) {
                return None;
            }
            let text = match e {
                Some(e) if light != Light::Green && (e.reason != "waiting" || *item == Item::Camera) => rules::text(&e.reason, e.num, None),
                _ => String::new(),
            };
            Some((if d.waiting { Light::Grey } else { light }, item.name(), text))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bottom {
    pub text: &'static str,
    pub enabled: bool,
    pub finish: bool,
    pub on: bool,
}

pub fn bottom(d: &Doc) -> Bottom {
    if d.cur() == Step::Test {
        let enabled = d.can_finish && !d.waiting && !d.finish_out && !d.shot_out;
        Bottom { text: FINISH_TEXT, enabled, finish: true, on: enabled }
    } else {
        Bottom { text: NEXT_TEXT, enabled: true, finish: false, on: !d.waiting && d.run == Run::Idle && light(d, d.cur()) == Light::Green }
    }
}

pub fn progress(d: &Doc) -> (usize, usize) {
    (STEPS.iter().filter(|step| !d.waiting && light(d, **step) == Light::Green).count(), STEPS.len())
}

pub fn count_text(n: usize, total: usize) -> String {
    format!("{n} / {total}")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sub {
    None,
    Num(String),
    Dots(Vec<Light>),
}

pub fn sub(d: &Doc, row: &Row) -> Sub {
    let dots = |v: Vec<Light>| if v.is_empty() { Sub::None } else { Sub::Dots(v) };
    match row.step {
        Step::Bright | Step::Glare if !row.num.is_empty() => Sub::Num(row.num.clone()),
        Step::Auto => dots(items(d).iter().map(|i| i.0).collect()),
        Step::Test => dots(chips(d).iter().map(|c| c.light).collect()),
        _ => Sub::None,
    }
}

pub fn can_check(d: &Doc, step: Step) -> bool {
    let seen = d.seen.as_ref();
    !d.waiting
        && match step {
            Step::Focus => seen.is_some_and(|s| s.focus.is_some()),
            Step::Glare => seen.is_some_and(|s| s.sure),
            _ => false,
        }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub button: bool,
    pub start: bool,
    pub enabled: bool,
    pub bar: Option<f32>,
    pub undo: bool,
}

pub fn fit(d: &Doc) -> Option<Fit> {
    let idle = d.run == Run::Idle;
    let out = !d.waiting && d.seen.as_ref().is_some_and(|s| matches!(s.bright.light, Light::Yellow | Light::Red));
    let back = d.fitted && d.undo;
    if idle && !out && !back {
        return None;
    }
    Some(Fit {
        button: !idle || out,
        start: idle,
        enabled: match d.run {
            Run::Idle => !d.waiting && !d.undo_out,
            Run::Running => !d.finishing,
            Run::Starting | Run::Stopping => false,
        },
        bar: (!idle).then_some(d.bar.frac.clamp(0.0, 1.0)),
        undo: idle && d.undo && !d.undo_out && !d.waiting,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chip {
    pub face: u32,
    pub light: Light,
    pub asked: bool,
    pub note: bool,
}

pub fn chips(d: &Doc) -> Vec<Chip> {
    let asked = d.ask.or(d.next);
    (1..=d.faces_n.max(d.faces.len() as u32))
        .map(|n| {
            let f = d.faces.iter().find(|f| f.face == n);
            let light = f.map_or(Light::Grey, |f| f.light);
            Chip { face: n, light: if d.waiting { Light::Grey } else { light }, asked: asked == Some(n), note: !d.waiting && light == Light::Green && f.is_some_and(|f| !f.notes.is_empty()) }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub ask: Option<u32>,
    pub enabled: bool,
}

pub fn shot(d: &Doc) -> Shot {
    let free = !d.shot_out && !d.start_out && !d.waiting && d.run == Run::Idle && !d.undo_out && !d.finish_out;
    match d.ask {
        Some(n) => Shot { ask: Some(n), enabled: free },
        None => Shot { ask: None, enabled: free && (d.next.is_some() || !d.test_started) },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Light(Light),
    Muted,
    Note,
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Ring { x: f64, y: f64, r: f64, width: f32, tone: Tone },
    Seg { a: (f64, f64), b: (f64, f64), width: f32, tone: Tone },
}

pub fn arrow(w: f64, h: f64, down: bool, tone: Tone) -> [Mark; 3] {
    let x = w * 0.94;
    let (y0, y1) = (h * 0.375, h * 0.625);
    let head = h * 0.07;
    let (tail, tip, back) = if down { (y0, y1, y1 - head) } else { (y1, y0, y0 + head) };
    let width = 8.0;
    [
        Mark::Seg { a: (x, tail), b: (x, tip), width, tone },
        Mark::Seg { a: (x - head * 0.7, back), b: (x, tip), width, tone },
        Mark::Seg { a: (x + head * 0.7, back), b: (x, tip), width, tone },
    ]
}

pub const NOTE_RING: f64 = 1.6;

pub fn overlay(d: &Doc) -> Vec<Mark> {
    let Some(s) = d.seen.as_ref().filter(|_| !d.waiting && d.run == Run::Idle && d.welcome.is_none()) else { return vec![] };
    match d.cur() {
        Step::Height => {
            let tone = if s.height.light == Light::Grey { Tone::Muted } else { Tone::Light(s.height.light) };
            let mut m: Vec<Mark> = s.targets.iter().map(|t| Mark::Ring { x: t[0], y: t[1], r: t[2], width: 3.0, tone }).collect();
            if s.mv != Move::None && s.w > 0.0 && s.h > 0.0 {
                m.extend(arrow(s.w, s.h, s.mv == Move::Lower, tone));
            }
            m
        }
        Step::Focus => s.focus.iter().map(|c| Mark::Ring { x: c.x, y: c.y, r: c.r * NOTE_RING, width: 2.0, tone: Tone::Plain }).collect(),
        Step::Glare => s.screws.iter().filter(|q| q.found && s.unread.contains(&q.n)).map(|q| Mark::Ring { x: q.x, y: q.y, r: q.r * NOTE_RING, width: 3.0, tone: Tone::Note }).collect(),
        Step::Auto | Step::Bright | Step::Test => vec![],
    }
}

pub fn crop_uv(x: f64, y: f64, r: f64, w: f64, h: f64) -> Option<[f32; 4]> {
    if !(w > 0.0 && h > 0.0 && x.is_finite() && y.is_finite() && r.is_finite()) {
        return None;
    }
    let half = rules::focus_half(r).min(w / 2.0).min(h / 2.0);
    let cx = x.clamp(half, w - half);
    let cy = y.clamp(half, h - half);
    Some([((cx - half) / w) as f32, ((cy - half) / h) as f32, ((cx + half) / w) as f32, ((cy + half) / h) as f32])
}

#[cfg(test)]
#[path = "doctor_model_tests.rs"]
pub mod tests;
