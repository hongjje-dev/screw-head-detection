//! 순서 안내 점검 창의 상태와 규칙.
//! 단계를 저절로 넘기기, 요청의 간격, 카메라 끊김, 건너뛰기, 보일 글을 정한다.

use super::Action;
use super::camera_lost_model::LINE_START;
use super::doctor_model::{CLOSE, OPEN, PREFIX, WELCOME_TEXT};
use super::tuning::model::{Bar, EASY_RELEASE, EASY_STATE, EASY_STOP, POLL_EVERY, POLL_FAILS, RELEASE_EVERY, Run, easy_refusal, end_error, frac_next};
use crate::doctor::flow::aperture::{self, Advice};
use crate::doctor::flow::focus::{Focus, FocusState, Peak};
use crate::doctor::flow::light::Rise;
use crate::doctor::flow::place::Placed;
use crate::doctor::flow::{self, FlowStep, Mark, Marks, lit};
use crate::doctor::frame::Quad;
use crate::doctor::{Light, rules};
use crate::store::{Dict, Py};
use std::time::{Duration, Instant};

pub const TICK_HOLD: Duration = Duration::from_millis(1000);
pub const ROW_SHOW: Duration = Duration::from_millis(350);
pub const AUTO_EVERY: Duration = Duration::from_millis(crate::doctor::AUTO_EVERY_MS);
pub const LOOK_GAP: Duration = Duration::from_millis(500);
pub const FOCUS_GAP: Duration = Duration::from_millis(100);
pub const GLARE_GAP: Duration = Duration::from_millis(1000);
pub const ERROR_GAP: Duration = Duration::from_millis(1000);
pub const FAILS: u32 = 3;
pub const FINISH_GAP: Duration = Duration::from_secs(2);
pub const PLACE_HOLD: Duration = Duration::from_millis(1500);
pub const LOOKS: u32 = 2;
pub const RISE_HOLD: Duration = Duration::from_secs(2);
pub const STILL_FOR: Duration = Duration::from_secs(2);
pub const RETRIES: u32 = 1;
pub const GLARE_TRIES: u32 = 3;
pub const FOCUS_LOST: f64 = 0.60;
pub const CLOSING_AFTER: Duration = Duration::from_millis(700);
pub const IDLE_WAKE: Duration = Duration::from_millis(250);

pub const SUB_TITLE: &str = "카메라를 맞춥니다";
pub const SKIP_TEXT: &str = "건너뛰기";
pub const SKIPPED_TEXT: &str = "건너뜀";
pub const KEEP_TEXT: &str = "그대로 두기";
pub const KEPT_TEXT: &str = "그대로 둠";
pub const RETRY_TEXT: &str = "다시";
pub const OK_TEXT: &str = "확인";
pub const RESUME_TEXT: &str = "꽂으면 이어서 진행합니다";
pub const PLACE_MAIN: &str = "사진과 같은 면을 위로 해서 흰 틀 안에 놓으세요";
pub const LIGHT_MAIN: &str = "조명을 더 밝게 하세요";
pub const HAND: &str = "손으로";
pub const AUTO_TEXT: &str = "자동";
pub const TICKED: &str = "완료";
pub const END_TEXT: &str = "완료";
pub const NO_LINK: &str = "연결 안 됨";
pub const RECONNECT_MAIN: &str = "카메라를 자동으로 다시 연결하는 중입니다";
pub const MEASURE_MAIN: &str = "화면 밝기를 확인하는 중입니다";
pub const CLOSING_MAIN: &str = "마무리하는 중입니다";
pub const TROUBLE_MAIN: &str = "밝기를 자동으로 맞추지 못했습니다";
pub const NO_PRODUCT_MAIN: &str = "부품을 찾지 못했습니다";

pub const GLARE_GONE: &str = "빛 반사가 없어졌습니다";

pub const TUNE_ROWS: [&str; 4] = ["지금 밝기에서 나사 확인", "밝기를 100 에 맞추기", "맞춘 밝기에서 나사 확인", "저장"];

pub const FLOW_PREFIX: &str = "/api/doctor/flow/";
pub const AUTO: &str = "/api/doctor/flow/auto";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Light,
    Look,
    Aperture,
    Focus,
    Fit,
    Glare,
    Finish,
}

impl Route {
    pub const ALL: [Route; 7] = [Route::Light, Route::Look, Route::Aperture, Route::Focus, Route::Fit, Route::Glare, Route::Finish];

    pub fn path(self) -> &'static str {
        match self {
            Route::Light => "/api/doctor/flow/light",
            Route::Look => "/api/doctor/flow/look",
            Route::Aperture => "/api/doctor/flow/aperture",
            Route::Focus => "/api/doctor/flow/focus",
            Route::Fit => "/api/doctor/flow/fit",
            Route::Glare => "/api/doctor/flow/glare",
            Route::Finish => "/api/doctor/flow/finish",
        }
    }
}

pub fn mine(path: &str) -> bool {
    path.starts_with(PREFIX) || matches!(path, EASY_STATE | EASY_STOP | EASY_RELEASE)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub light: Light,
    pub reason: String,
    pub num: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cam {
    pub brightness: Option<f64>,
    pub fps: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub k: Option<u64>,
    pub w: f64,
    pub placed: Placed,
    pub goal: Option<Quad>,
    pub live: Option<Quad>,
    pub zoom: Option<[f64; 3]>,
    pub height: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    #[default]
    Wait,
    Light,
    Focus,
    Look,
    Fit,
    Dark,
    Trouble,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tune {
    pub doing: Doing,
    pub run: Run,
    pub idle: bool,
    pub temporary: bool,
    pub retries: u32,
    pub after_dark: bool,
    pub polls: u32,
    pub row: usize,
    pub bar: Bar,
    pub bar_no: u32,
    pub err: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Steps,
    Glare,
    Card,
    Finish,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lost {
    pub wait: bool,
    pub reason: String,
    pub num: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Flow {
    pub open: bool,
    pub epoch: u64,
    pub open_no: u64,
    pub ready: bool,
    pub fallback: Option<Py>,
    pub now: Option<Instant>,
    pub opened_at: Option<Instant>,
    pub closed_at: Option<Instant>,
    pub name: String,
    pub date: String,
    pub marks: Marks,
    pub phase: Phase,
    pub phase_at: Option<Instant>,
    pub hold: Option<(FlowStep, Instant)>,
    pub open_out: Option<u64>,
    pub auto_out: Option<u64>,
    pub state_out: Option<u64>,
    pub step_out: Option<(Route, u64)>,
    auto_at: Option<Instant>,
    state_at: Option<Instant>,
    next_at: Option<Instant>,
    release_at: Option<Instant>,
    pub fails: u32,
    pub err: String,
    pub rows: Vec<Row>,
    pub shown: usize,
    shown_at: Option<Instant>,
    pub cam: Cam,
    still_at: Option<Instant>,
    pub lost: Option<Lost>,
    need_light: Option<bool>,
    pub light: Option<(bool, f64)>,
    rise: Option<Rise>,
    pub ring: Option<f64>,
    pub look: Option<Look>,
    in_n: u32,
    in_since: Option<Instant>,
    out_n: u32,
    zoom: Option<[f64; 3]>,
    pub advice: Option<Advice>,
    pub from: Option<f64>,
    confirm: bool,
    pub set: Option<f64>,
    pub peak: Peak,
    first_v: Option<f64>,
    pub focus_best: Option<f64>,
    pub focus_end: Option<f64>,
    pub tune: Tune,
    pub tuned: Option<(Option<f64>, bool)>,
    pub areas: Vec<Vec<[f64; 2]>>,
    pub cleared: bool,
    unsure: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open { now: Instant },
    Tick { now: Instant, cam: Cam },
    Held,
    Confirm,
    Skip,
    Again,
    Seen,
    Close { now: Instant },
    Reply { path: String, sent: Py, body: Py, now: Instant },
}

impl Flow {
    pub fn cur(&self) -> Option<FlowStep> {
        self.hold.map(|(s, _)| s).or_else(|| lit(&self.marks))
    }

    pub fn brightness(&self) -> Option<f64> {
        self.cam.brightness.or(self.light.map(|l| l.1))
    }

    fn mark(&self, s: FlowStep) -> Mark {
        self.marks[s.index()]
    }

    pub fn holding_place(&self) -> bool {
        self.cur() == Some(FlowStep::Place) && self.look.as_ref().is_some_and(|l| l.placed == Placed::In)
    }

    pub fn confirming(&self) -> bool {
        self.confirm || matches!(self.step_out, Some((Route::Aperture, _)))
    }

    pub fn dark_place(&self) -> bool {
        self.light.is_some_and(|l| !l.0) && self.look.as_ref().is_none_or(|l| l.placed == Placed::None)
    }

    pub fn dark(&self) -> bool {
        match self.cur() {
            Some(FlowStep::Place) => self.dark_place(),
            Some(FlowStep::Tune) => self.tune.doing == Doing::Dark,
            _ => false,
        }
    }
}

fn due(at: Option<Instant>, now: Instant, every: Duration) -> bool {
    at.is_none_or(|t| now.saturating_duration_since(t) >= every)
}

fn flag(v: &Py) -> bool {
    matches!(v, Py::Bool(true))
}

fn uint(v: &Py) -> Option<u64> {
    v.finite_num().filter(|x| *x >= 0.0).map(|x| x as u64)
}

fn quad(v: &Py) -> Option<Quad> {
    let p = points(v);
    <[[f64; 2]; 4]>::try_from(p).ok()
}

fn points(v: &Py) -> Vec<[f64; 2]> {
    v.as_list().unwrap_or(&[]).iter().filter_map(|p| match p.as_list() { Some([x, y]) => Some([x.finite_num()?, y.finite_num()?]), _ => None }).collect()
}

pub fn look_of(b: &Py) -> Look {
    let p = b.at("place");
    let n = |v: &Py| v.finite_num().unwrap_or(0.0);
    let z = p.at("zoom");
    Look {
        k: uint(b.at("k")),
        w: n(b.at("w")),
        placed: Placed::of(p.at("state").as_str().unwrap_or(""), n(p.at("dx")), n(p.at("dy"))).unwrap_or(Placed::None),
        goal: quad(p.at("goal")),
        live: quad(p.at("live")),
        zoom: z.as_dict().map(|_| [n(z.at("x")), n(z.at("y")), n(z.at("r"))]),
        height: b.at("height").at("light").as_str() == Some("green"),
    }
}

pub fn advice_of(v: &Py) -> Option<Advice> {
    if flag(v.at("more_light")) {
        return Some(Advice::MoreLight);
    }
    Some(Advice::Set { n: aperture::ring_of(v.at("set").finite_num()?)?, low: flag(v.at("low")) })
}

pub fn tune_row(phase: &str, total: usize) -> Option<(usize, usize, usize)> {
    let end = total.saturating_sub(1);
    match phase {
        "check_before" => Some((0, 0, 3)),
        "fit" => Some((1, 3, 8)),
        "check" | "fit_dark" | "check_dark" => Some((2, 8, end.max(9))),
        "finish" | "done" => Some((3, end, total.max(1))),
        _ => None,
    }
}

fn opened(f: &Flow, now: Instant) -> Flow {
    Flow { open: true, epoch: f.epoch + 1, open_no: f.open_no + 1, now: Some(now), opened_at: Some(now), ..Flow::default() }
}

fn enter(f: &mut Flow, now: Instant, back: bool) {
    f.epoch += 1;
    (f.hold, f.fails, f.next_at, f.need_light, f.rise, f.confirm) = (None, 0, None, None, None, false);
    f.err.clear();
    match lit(&f.marks) {
        None if f.phase == Phase::Steps => go(f, Phase::Glare, now),
        None => {}
        Some(FlowStep::Prepare) => {}
        Some(FlowStep::Place) => {
            (f.need_light, f.light, f.look, f.in_n, f.in_since) = (Some(false), None, None, 0, None);
        }
        Some(FlowStep::Aperture) => {
            f.need_light = Some(true);
            if !back {
                (f.advice, f.from) = (None, None);
            }
        }
        Some(FlowStep::Focus) => (f.peak, f.first_v) = (Peak::new(), None),
        Some(FlowStep::Tune) => {
            let old = std::mem::take(&mut f.tune);
            f.tune = Tune { retries: if back { old.retries } else { 0 }, run: old.run, bar_no: old.bar_no + 1, ..Tune::default() };
            (f.from, f.out_n) = (None, 0);
        }
    }
}

fn go(f: &mut Flow, phase: Phase, now: Instant) {
    (f.phase, f.phase_at, f.fails, f.next_at) = (phase, Some(now), 0, None);
    f.err.clear();
}

fn done(f: &mut Flow, s: FlowStep, now: Instant) {
    f.marks[s.index()] = Mark::Done;
    (f.hold, f.fails, f.next_at) = (Some((s, now)), 0, None);
    f.err.clear();
}

fn back_to(f: &mut Flow, steps: &[FlowStep], now: Instant) {
    for s in steps {
        f.marks[s.index()] = Mark::Todo;
    }
    enter(f, now, false);
}

fn tune_failed(f: &mut Flow, err: String) {
    let t = &mut f.tune;
    if t.retries < RETRIES {
        t.retries += 1;
        (t.doing, t.row, t.bar) = (Doing::Light, 0, Bar::default());
        t.bar_no += 1;
    } else {
        (t.doing, t.err) = (Doing::Trouble, err);
    }
}

fn request(f: &Flow, extra: Vec<(&str, Py)>) -> Py {
    let mut kv: Vec<(String, Py)> = extra.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    kv.push(("seq".into(), Py::from(f.epoch as i64)));
    kv.push(("open".into(), Py::from(f.open_no as i64)));
    Py::Dict(Dict(kv))
}

fn wanted(f: &Flow) -> Option<Route> {
    if f.lost.is_some() || f.step_out.is_some() || !f.ready {
        return None;
    }
    if let Some((s, _)) = f.hold {
        return (s == FlowStep::Focus).then_some(Route::Focus);
    }
    match f.phase {
        Phase::Glare | Phase::Card => Some(Route::Glare),
        Phase::Finish => Some(Route::Finish),
        Phase::End => None,
        Phase::Steps => match lit(&f.marks)? {
            FlowStep::Prepare => None,
            FlowStep::Place => Some(if f.need_light.is_some() { Route::Light } else { Route::Look }),
            FlowStep::Aperture if f.need_light.is_some() => Some(Route::Light),
            FlowStep::Aperture => f.confirm.then_some(Route::Aperture),
            FlowStep::Focus => Some(Route::Focus),
            FlowStep::Tune => match f.tune.doing {
                Doing::Light => Some(Route::Light),
                Doing::Focus => Some(Route::Focus),
                Doing::Look => Some(Route::Look),
                Doing::Fit if f.tune.run == Run::Idle && f.tune.idle => Some(Route::Fit),
                Doing::Fit | Doing::Wait | Doing::Dark | Doing::Trouble => None,
            },
        },
    }
}

fn polls(f: &Flow) -> bool {
    f.phase == Phase::Steps && f.hold.is_none() && lit(&f.marks) == Some(FlowStep::Tune) && (f.tune.doing == Doing::Wait || matches!(f.tune.run, Run::Running | Run::Stopping))
}

fn send(f: &mut Flow, r: Route, acts: &mut Vec<Action>) {
    let extra = match r {
        Route::Light => vec![("again", Py::Bool(f.need_light.unwrap_or(true)))],
        Route::Aperture => match f.advice {
            Some(Advice::Set { n, .. }) => vec![("set", Py::Float(n))],
            _ => return,
        },
        Route::Finish => {
            let skipped = flow::FLOW.iter().filter(|s| f.mark(**s) == Mark::Skipped).map(|s| Py::from(s.key())).collect();
            let num = |v: Option<f64>| v.map_or(Py::Null, Py::Float);
            vec![("skipped", Py::List(skipped)), ("focus_best", num(f.focus_best)), ("focus_end", num(f.focus_end))]
        }
        _ => vec![],
    };
    if r == Route::Fit {
        (f.tune.run, f.tune.idle, f.tune.polls) = (Run::Starting, false, 0);
        f.from = f.brightness();
    }
    f.step_out = Some((r, f.epoch));
    acts.push(Action::new(r.path(), request(f, extra)));
}

fn drive(f: &mut Flow, now: Instant, acts: &mut Vec<Action>) {
    if !f.ready {
        if f.open_out.is_none() && due(f.next_at, now, Duration::ZERO) {
            f.open_out = Some(f.epoch);
            acts.push(Action::new(OPEN, request(f, vec![])));
        }
        return;
    }
    if f.phase == Phase::End {
        return;
    }
    if f.auto_out.is_none() && due(f.auto_at, now, AUTO_EVERY) {
        f.auto_out = Some(f.epoch);
        acts.push(Action::new(AUTO, request(f, vec![])));
    }
    if polls(f) && f.state_out.is_none() && due(f.state_at, now, POLL_EVERY) {
        f.state_out = Some(f.epoch);
        acts.push(Action::new(EASY_STATE, request(f, vec![])));
    }
    if let Some(r) = wanted(f).filter(|_| f.next_at.is_none_or(|t| now >= t)) {
        send(f, r, acts);
    }
}

fn prepare(f: &mut Flow, now: Instant) {
    if f.hold.is_some() || lit(&f.marks) != Some(FlowStep::Prepare) || f.rows.len() != flow::ROWS.len() {
        return;
    }
    let fine = |r: &Row| matches!(r.light, Light::Green | Light::Yellow);
    if let Some(i) = f.rows[..f.shown].iter().position(|r| !fine(r)) {
        (f.shown, f.shown_at) = (i, Some(now));
    }
    if f.shown < f.rows.len() && now.saturating_duration_since(*f.shown_at.get_or_insert(now)) >= ROW_SHOW && fine(&f.rows[f.shown]) {
        (f.shown, f.shown_at) = (f.shown + 1, Some(now));
    }
    if f.shown == f.rows.len() {
        done(f, FlowStep::Prepare, now);
    }
}

fn camera(f: &mut Flow, now: Instant) {
    f.still_at = if f.cam.fps.is_some_and(|v| v <= 0.0) { f.still_at.or(Some(now)) } else { None };
    let Some(r) = f.rows.first().filter(|_| f.mark(FlowStep::Prepare) == Mark::Done) else { return };
    let lost = if r.light != Light::Green {
        Some(Lost { wait: r.light == Light::Grey, reason: r.reason.clone(), num: r.num })
    } else {
        f.still_at.filter(|t| now.saturating_duration_since(*t) >= STILL_FOR).map(|_| Lost { wait: true, reason: String::new(), num: None })
    };
    match (f.lost.is_some(), lost.is_some()) {
        (false, true) => f.epoch += 1,
        (true, false) => {
            f.lost = None;
            if f.hold.is_none() && f.phase == Phase::Steps { enter(f, now, true) } else { (f.epoch, f.next_at) = (f.epoch + 1, None) }
        }
        _ => {}
    }
    f.lost = lost;
}

fn brighter(f: &mut Flow, now: Instant) {
    let waits = match f.cur() {
        _ if f.hold.is_some() || f.lost.is_some() || f.phase != Phase::Steps => false,
        Some(FlowStep::Place) => !f.holding_place(),
        Some(FlowStep::Aperture) => f.advice == Some(Advice::MoreLight),
        Some(FlowStep::Tune) => f.tune.doing == Doing::Dark,
        _ => false,
    };
    let (Some(rise), Some(b)) = (f.rise.as_mut().filter(|_| waits), f.cam.brightness) else { return };
    if !rise.push(b, now) {
        return;
    }
    if f.cur() == Some(FlowStep::Tune) {
        f.tune.doing = Doing::Light;
    } else {
        f.need_light = Some(true);
    }
}

fn refused(f: &mut Flow, r: Option<Route>, body: &Py, text: String, now: Instant, acts: &mut Vec<Action>) {
    let why = body.at("why").as_str().unwrap_or("");
    if matches!(why, "product" | "closed") {
        *f = opened(f, now);
        drive(f, now, acts);
        return;
    }
    let Some(r) = r else { return };
    let tuning = f.phase == Phase::Steps && f.cur() == Some(FlowStep::Tune);
    if r == Route::Fit {
        (f.tune.run, f.tune.idle) = (Run::Idle, true);
    }
    if tuning && why == "running" {
        (f.tune.doing, f.tune.idle) = (Doing::Wait, false);
        return;
    }
    if tuning && why == "no_tuner" {
        (f.tune.doing, f.tune.err) = (Doing::Trouble, text);
        return;
    }
    f.fails += 1;
    if r == Route::Finish {
        (f.err, f.next_at) = (text, Some(now + FINISH_GAP));
        return;
    }
    f.next_at = Some(now + ERROR_GAP);
    if f.fails < FAILS {
        return;
    }
    match r {
        Route::Glare if f.phase == Phase::Glare => go(f, Phase::Finish, now),
        Route::Glare => {}
        Route::Light if f.cur() == Some(FlowStep::Place) => (f.need_light, f.fails) = (None, 0),
        _ if tuning => (f.tune.doing, f.tune.err, f.fails) = (Doing::Trouble, text, 0),
        _ => {
            if r == Route::Aperture {
                f.confirm = false;
            }
            f.err = text;
        }
    }
}

fn step_reply(f: &mut Flow, r: Route, body: &Py, now: Instant, acts: &mut Vec<Action>) {
    if f.hold.is_some() && r != Route::Focus {
        return;
    }
    if let Some(text) = easy_refusal(body) {
        return refused(f, Some(r), body, text, now, acts);
    }
    (f.fails, f.next_at) = (0, None);
    f.err.clear();
    let cur = f.cur();
    match r {
        Route::Light => {
            let (enough, b) = (flag(body.at("enough")), body.at("brightness").finite_num().unwrap_or(0.0));
            (f.need_light, f.light, f.rise) = (None, Some((enough, b)), Some(Rise::new(b, RISE_HOLD)));
            f.ring = body.at("ring").finite_num().and_then(aperture::ring_of);
            match cur {
                Some(FlowStep::Aperture) if !matches!(f.advice, Some(Advice::Set { .. })) => {
                    let ring = aperture::ring_now(None, f.ring);
                    f.advice = advice_of(body.at("advice")).or(Some(if enough { Advice::Set { n: aperture::RECOMMEND, low: false } } else { aperture::lower(ring) }));
                    f.from = Some(b);
                }
                Some(FlowStep::Tune) if enough => {
                    let check = f.tune.after_dark && f.mark(FlowStep::Focus) == Mark::Done && f.focus_best.is_some();
                    f.tune.doing = if check { Doing::Focus } else { Doing::Look };
                }
                Some(FlowStep::Tune) => (f.tune.doing, f.tune.after_dark) = (Doing::Dark, true),
                _ => {}
            }
        }
        Route::Look => {
            f.next_at = Some(now + LOOK_GAP);
            look_reply(f, look_of(body), now);
        }
        Route::Aperture => {
            f.confirm = false;
            f.ring = body.at("ring").finite_num().and_then(aperture::ring_of);
            f.light = body.at("brightness").finite_num().map(|b| (flag(body.at("enough")), b)).or(f.light);
            if flag(body.at("enough")) {
                f.set = match f.advice {
                    Some(Advice::Set { n, .. }) => Some(n),
                    _ => f.ring,
                };
                done(f, FlowStep::Aperture, now);
            } else {
                f.advice = advice_of(body.at("advice")).or(Some(Advice::MoreLight));
                f.from = f.light.map(|l| l.1);
                f.rise = f.from.map(|b| Rise::new(b, RISE_HOLD));
            }
        }
        Route::Focus => {
            f.next_at = Some(now + FOCUS_GAP);
            let n = |k: &str| body.at(k).finite_num().unwrap_or(f64::NAN);
            focus_reply(f, uint(body.at("k")).unwrap_or(0), Focus { score: n("score"), noise: n("noise"), clean: n("clean"), brightness: n("brightness") }, now);
        }
        Route::Fit => {}
        Route::Glare => {
            f.next_at = Some(now + GLARE_GAP);
            let sure = flag(body.at("sure"));
            let areas: Vec<_> = body.at("areas").as_list().unwrap_or(&[]).iter().map(points).filter(|p| p.len() > 2).collect();
            match f.phase {
                Phase::Card if sure => (f.cleared, f.areas) = (areas.is_empty(), areas),
                Phase::Glare if sure && flag(body.at("reach")) => {
                    go(f, Phase::Card, now);
                    (f.areas, f.cleared, f.next_at) = (areas, false, Some(now + GLARE_GAP));
                }
                Phase::Glare => {
                    f.unsure += 1;
                    if sure || f.unsure >= GLARE_TRIES {
                        go(f, Phase::Finish, now);
                    }
                }
                _ => {}
            }
        }
        Route::Finish => {
            let text = |k: &str, old: &str| body.at(k).as_str().filter(|t| !t.trim().is_empty()).unwrap_or(old).to_string();
            (f.name, f.date) = (text("name", &f.name), text("date", &f.date));
            go(f, Phase::End, now);
        }
    }
}

fn look_reply(f: &mut Flow, l: Look, now: Instant) {
    let is_in = l.placed == Placed::In;
    if is_in {
        f.zoom = l.zoom.or(f.zoom);
    }
    let newer = l.k.is_none() || l.k != f.look.as_ref().and_then(|o| o.k);
    let height = l.height;
    let none = l.placed == Placed::None;
    f.look = Some(l);
    match f.cur() {
        Some(FlowStep::Place) if f.hold.is_none() => {
            if none && f.light.is_none() {
                f.need_light = Some(false);
            }
            if !is_in {
                (f.in_n, f.in_since) = (0, None);
            } else if newer {
                f.in_n += 1;
                let since = *f.in_since.get_or_insert(now);
                if f.in_n >= LOOKS && now.saturating_duration_since(since) >= PLACE_HOLD {
                    done(f, FlowStep::Place, now);
                }
            }
        }
        Some(FlowStep::Tune) if f.tune.doing == Doing::Look => {
            if is_in && f.mark(FlowStep::Place) == Mark::Skipped {
                f.marks[FlowStep::Place.index()] = Mark::Done;
            }
            if is_in || f.mark(FlowStep::Place) == Mark::Skipped {
                f.tune.doing = Doing::Fit;
                f.next_at = None;
                return;
            }
            f.out_n += 1;
            if f.out_n >= LOOKS {
                let focus = !height && f.mark(FlowStep::Focus) == Mark::Done;
                back_to(f, if focus { &[FlowStep::Place, FlowStep::Focus] } else { &[FlowStep::Place] }, now);
            }
        }
        _ => {}
    }
}

fn focus_reply(f: &mut Flow, k: u64, s: Focus, now: Instant) {
    match f.cur() {
        Some(FlowStep::Tune) if f.tune.doing == Doing::Focus => {
            if f.focus_best.is_some_and(|b| s.clean < FOCUS_LOST * b) { back_to(f, &[FlowStep::Focus], now) } else { (f.tune.doing, f.next_at) = (Doing::Look, None) }
        }
        Some(FlowStep::Focus) => {
            let state = f.peak.push(k, &s, now);
            if f.first_v.is_none() {
                f.first_v = f.peak.v();
            }
            (f.focus_best, f.focus_end) = (f.peak.best(), f.peak.v());
            match (state == FocusState::Held, f.hold.is_some()) {
                (true, false) => {
                    done(f, FlowStep::Focus, now);
                    f.next_at = Some(now + FOCUS_GAP);
                }
                (false, true) => (f.marks[FlowStep::Focus.index()], f.hold) = (Mark::Todo, None),
                _ => {}
            }
        }
        _ => {}
    }
}

fn fit_started(f: &mut Flow, body: &Py, now: Instant) {
    (f.tune.run, f.state_at, f.fails) = (Run::Running, Some(now), 0);
    f.tune.temporary = flag(body.at("temporary"));
}

fn state_reply(f: &mut Flow, body: &Py, now: Instant) {
    if let Some(text) = easy_refusal(body) {
        f.tune.polls += 1;
        if f.tune.polls < POLL_FAILS || f.lost.is_some() {
            return;
        }
        (f.tune.run, f.tune.idle, f.tune.polls) = (Run::Idle, false, 0);
        if f.tune.doing == Doing::Fit {
            tune_failed(f, text);
            if f.tune.doing == Doing::Light {
                f.tune.doing = Doing::Wait;
            }
        } else {
            (f.tune.doing, f.tune.err) = (Doing::Trouble, text);
        }
        return;
    }
    f.tune.polls = 0;
    if flag(body.at("running")) {
        let (done, total) = (uint(body.at("done")).unwrap_or(0) as usize, uint(body.at("total")).unwrap_or(0) as usize);
        if let Some((row, from, to)) = tune_row(body.at("phase").as_str().unwrap_or(""), total).filter(|(r, ..)| f.tune.doing == Doing::Fit && *r >= f.tune.row) {
            if row > f.tune.row {
                (f.tune.row, f.tune.bar) = (row, Bar::default());
                f.tune.bar_no += 1;
            }
            f.tune.bar = frac_next(f.tune.bar, done.saturating_sub(from), to - from);
        }
        return;
    }
    let was = std::mem::replace(&mut f.tune.run, Run::Idle);
    f.tune.idle = true;
    if f.tune.doing == Doing::Wait {
        if f.lost.is_none() {
            f.tune.doing = Doing::Light;
        }
        return;
    }
    if was != Run::Idle {
        fit_ended(f, body, now);
    }
}

fn fit_ended(f: &mut Flow, body: &Py, now: Instant) {
    let outcome = body.at("outcome").as_str().unwrap_or("");
    if outcome == "changed" || (outcome == "kept" && !f.tune.temporary) {
        let chosen = uint(body.at("chosen")).and_then(|i| body.at("candidates").as_list()?.get(i as usize)?.at("brightness").finite_num());
        let b = chosen.or(body.at("before").at("brightness").finite_num()).or(f.brightness());
        (f.tuned, f.tune.row, f.tune.bar) = (Some((b, outcome == "changed")), TUNE_ROWS.len(), Bar::default());
        return done(f, FlowStep::Tune, now);
    }
    if f.lost.is_some() {
        f.tune.doing = Doing::Wait;
        return;
    }
    if outcome == "no_product" {
        if f.mark(FlowStep::Place) == Mark::Done {
            return back_to(f, &[FlowStep::Place], now);
        }
        (f.tune.doing, f.tune.err) = (Doing::Trouble, NO_PRODUCT_MAIN.into());
        return;
    }
    tune_failed(f, end_error(body));
}

fn auto_reply(f: &mut Flow, body: &Py, now: Instant, acts: &mut Vec<Action>) {
    f.auto_at = Some(now);
    if let Some(text) = easy_refusal(body) {
        return refused(f, None, body, text, now, acts);
    }
    if let Some(rows) = body.at("rows").as_list() {
        f.rows = rows.iter().map(|r| Row { light: Light::from_key(r.at("light").as_str().unwrap_or("")), reason: r.at("reason").as_str().unwrap_or("").into(), num: r.at("num").finite_num() }).collect();
    }
    camera(f, now);
}

fn open_reply(f: &mut Flow, body: &Py, now: Instant) {
    if let Some(text) = easy_refusal(body) {
        f.fails += 1;
        f.next_at = Some(now + ERROR_GAP);
        if f.fails >= FAILS {
            f.err = text;
        }
        return;
    }
    if !flag(body.at("flow")) {
        (f.fallback, f.open, f.closed_at) = (Some(body.clone()), false, None);
        return;
    }
    let text = |v: &Py| v.as_str().unwrap_or("").trim().to_string();
    let p = body.at("product");
    f.name = if text(p.at("name")).is_empty() { text(p.at("code")) } else { text(p.at("name")) };
    (f.date, f.ready, f.fails, f.next_at) = (text(body.at("date")), true, 0, None);
    f.err.clear();
}

fn take(slot: &mut Option<u64>, seq: Option<u64>) {
    if seq.is_some() && *slot == seq {
        *slot = None;
    }
}

fn reply(f: &mut Flow, path: &str, sent: &Py, body: &Py, now: Instant, acts: &mut Vec<Action>) {
    let (seq, same) = (uint(sent.at("seq")), uint(sent.at("open")) == Some(f.open_no));
    let fresh = seq == Some(f.epoch) && same;
    match path {
        OPEN => {
            take(&mut f.open_out, seq);
            if fresh && !f.ready {
                open_reply(f, body, now);
            }
        }
        AUTO => {
            take(&mut f.auto_out, seq);
            if same {
                auto_reply(f, body, now, acts);
            }
        }
        EASY_STATE => {
            take(&mut f.state_out, seq);
            if fresh {
                f.state_at = Some(now);
                state_reply(f, body, now);
            }
        }
        _ => {
            let Some(r) = Route::ALL.into_iter().find(|r| r.path() == path) else { return };
            if f.step_out.is_some_and(|(o, s)| o == r && Some(s) == seq) {
                f.step_out = None;
            }
            if r == Route::Fit && same && easy_refusal(body).is_none() {
                fit_started(f, body, now);
            } else if fresh {
                step_reply(f, r, body, now, acts);
            }
        }
    }
}

pub fn update(mut f: Flow, msg: Msg) -> (Flow, Vec<Action>) {
    let mut acts = vec![];
    match msg {
        Msg::Open { now } => {
            f = opened(&f, now);
            drive(&mut f, now, &mut acts);
        }
        _ if !f.open => {}
        Msg::Tick { now, cam } => {
            (f.now, f.cam) = (Some(now), cam);
            camera(&mut f, now);
            if f.hold.is_some_and(|(_, t)| now.saturating_duration_since(t) >= TICK_HOLD) {
                enter(&mut f, now, false);
            }
            prepare(&mut f, now);
            brighter(&mut f, now);
            drive(&mut f, now, &mut acts);
        }
        Msg::Held => {
            if let Some(now) = f.now.filter(|now| f.phase != Phase::End && due(f.release_at, *now, RELEASE_EVERY)) {
                f.release_at = Some(now);
                acts.push(Action::bare(EASY_RELEASE));
            }
        }
        Msg::Confirm => {
            if buttons(&f).main.is_some_and(|b| b.enabled && b.msg == Msg::Confirm) {
                f.confirm = true;
                f.err.clear();
                f.fails = 0;
            }
        }
        Msg::Skip => {
            if let (true, Some(s), Some(now)) = (buttons(&f).skip, f.cur(), f.now) {
                f.marks[s.index()] = Mark::Skipped;
                enter(&mut f, now, false);
            }
        }
        Msg::Again => {
            if buttons(&f).main.is_some_and(|b| b.msg == Msg::Again) {
                if f.phase == Phase::Finish {
                    f.next_at = None;
                } else {
                    f.tune = Tune { bar_no: f.tune.bar_no + 1, after_dark: f.tune.after_dark, ..Tune::default() };
                    f.state_at = None;
                }
            }
        }
        Msg::Seen => {
            if let (Phase::Card, Some(now)) = (f.phase, f.now) {
                f.epoch += 1;
                f.areas.clear();
                go(&mut f, Phase::Finish, now);
            }
        }
        Msg::Close { now } => {
            if f.tune.run != Run::Idle {
                acts.push(Action::bare(EASY_STOP));
            }
            acts.push(Action::bare(CLOSE));
            f.epoch += 1;
            (f.open, f.closed_at, f.now) = (false, Some(now), Some(now));
            (f.open_out, f.auto_out, f.state_out, f.step_out) = (None, None, None, None);
        }
        Msg::Reply { path, sent, body, now } => reply(&mut f, &path, &sent, &body, now, &mut acts),
    }
    (f, acts)
}

pub fn wake(f: &Flow, now: Instant) -> Duration {
    let left = |at: Option<Instant>, every: Duration| at.map_or(Duration::ZERO, |t| every.saturating_sub(now.saturating_duration_since(t)));
    let mut w = IDLE_WAKE;
    if let Some((_, t)) = f.hold {
        w = w.min(left(Some(t), TICK_HOLD));
    }
    if f.ready && f.auto_out.is_none() && f.phase != Phase::End {
        w = w.min(left(f.auto_at, AUTO_EVERY));
    }
    if wanted(f).is_some() {
        w = w.min(f.next_at.map_or(Duration::ZERO, |t| t.saturating_duration_since(now)));
    }
    w.max(Duration::from_millis(20))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Hand,
    Auto,
    Hold(f64),
    Done(f64),
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Say {
    pub kind: Kind,
    pub pre: String,
    pub main: String,
    pub post: String,
}

fn say_of(kind: Kind, pre: &str, main: &str, post: &str) -> Say {
    Say { kind, pre: pre.into(), main: main.into(), post: post.into() }
}

fn ms(from: Instant, now: Instant) -> f64 {
    super::motion::ms_since(from, now)
}

fn camera_say(wait: bool, reason: &str, num: Option<f64>, first: bool) -> Say {
    if wait {
        return say_of(Kind::Auto, "", if first { LINE_START } else { RECONNECT_MAIN }, "");
    }
    match rules::text(reason, num, None) {
        t if !t.is_empty() && !matches!(reason, "absent" | "replug" | "no_frames") => say_of(Kind::Error, "카메라", &t, ""),
        _ => say_of(Kind::Error, "카메라가 연결되지 않았습니다", "카메라 선을 뺐다가 다시 꽂으세요", ""),
    }
}

fn blocked(f: &Flow) -> Option<usize> {
    let i = f.rows.iter().position(|r| r.light == Light::Red)?;
    (i <= f.shown || f.rows.get(f.shown).is_some_and(|r| r.light == Light::Grey)).then_some(i)
}

fn kept(f: &Flow) -> bool {
    f.mark(FlowStep::Aperture) == Mark::Skipped && matches!(f.advice, Some(Advice::Set { .. }))
}

pub fn skip_text(f: &Flow) -> &'static str {
    match (f.phase, f.cur(), f.advice) {
        (Phase::Steps, Some(FlowStep::Aperture), Some(Advice::Set { .. })) => KEEP_TEXT,
        _ => SKIP_TEXT,
    }
}

pub fn say(f: &Flow, now: Instant) -> Say {
    let any_skipped = flow::FLOW.iter().any(|s| f.mark(*s) == Mark::Skipped && !(*s == FlowStep::Aperture && kept(f)));
    match f.phase {
        Phase::End if any_skipped => return say_of(Kind::Hand, "", WELCOME_TEXT, ""),
        Phase::End => return say_of(Kind::Done(f.phase_at.map_or(1e9, |t| ms(t, now))), "", WELCOME_TEXT, ""),
        _ => {}
    }
    if let Some(l) = &f.lost {
        return camera_say(l.wait, &l.reason, l.num, false);
    }
    if f.phase == Phase::Card {
        return if f.cleared { say_of(Kind::Done(1e9), "", GLARE_GONE, "") } else { say_of(Kind::Warn, "빛 반사 주의", "노란 테두리 안이 조명에 비쳐 하얗게 날아갔습니다", "") };
    }
    if let Some((s, t)) = f.hold {
        let next = lit(&f.marks).map(|n| format!("다음은 {}입니다", n.name())).unwrap_or_default();
        return say_of(Kind::Done(ms(t, now)), "", &format!("{} 완료", s.name()), &next);
    }
    if !f.err.is_empty() {
        let red = f.rows.iter().position(|r| r.light == Light::Red).filter(|i| f.phase == Phase::Finish && *i < flow::ROWS.len());
        return match red.map(|i| (flow::ROWS[i], rules::text(&f.rows[i].reason, f.rows[i].num, None))) {
            Some((name, text)) if !text.is_empty() => say_of(Kind::Error, name, &text, ""),
            _ => say_of(Kind::Error, "", &f.err, ""),
        };
    }
    let Some(step) = lit(&f.marks).filter(|_| f.phase == Phase::Steps) else {
        let young = f.phase_at.is_some_and(|t| now.saturating_duration_since(t) < CLOSING_AFTER) && f.phase == Phase::Glare && f.mark(FlowStep::Tune) == Mark::Done;
        return if young { say_of(Kind::Done(1e9), "", &format!("{} 완료", FlowStep::Tune.name()), "") } else { say_of(Kind::Auto, "", CLOSING_MAIN, "") };
    };
    match step {
        FlowStep::Prepare => match (blocked(f), f.rows.first()) {
            (Some(0), Some(r)) => camera_say(false, &r.reason, r.num, true),
            (Some(i), _) => say_of(Kind::Error, flow::ROWS[i], &rules::text(&f.rows[i].reason, f.rows[i].num, None), ""),
            (None, Some(r)) if r.light == Light::Grey => camera_say(true, "", None, true),
            _ => say_of(Kind::Auto, "", "준비 상태를 자동으로 확인하는 중입니다", ""),
        },
        FlowStep::Place if f.dark_place() => say_of(Kind::Hand, "어두워서 부품을 알아볼 수 없습니다", LIGHT_MAIN, ""),
        FlowStep::Place => place_say(f, now),
        FlowStep::Aperture => match f.advice {
            _ if f.confirming() => say_of(Kind::Auto, "", MEASURE_MAIN, ""),
            None => say_of(Kind::Auto, "", MEASURE_MAIN, ""),
            Some(Advice::MoreLight) => say_of(Kind::Hand, "빛이 모자랍니다", LIGHT_MAIN, ""),
            Some(Advice::Set { n, low }) => {
                let main = format!("조리개는 {} {} 권장합니다", aperture::text(n), aperture::particle(n));
                say_of(Kind::Hand, if low { "빛이 모자랍니다" } else { "" }, &main, "링을 돌려 흰 표시선에 맞추세요")
            }
        },
        FlowStep::Focus => match f.peak.state() {
            FocusState::Waiting | FocusState::Turning => say_of(Kind::Hand, "", "초점 링을 천천히 돌리세요", "막대가 길어지다가 짧아지기 시작할 때까지"),
            FocusState::Passed => say_of(Kind::Hand, "지나쳤습니다", "반대로 조금 돌려 막대를 ▼ 에 맞추세요", ""),
            FocusState::AtBest | FocusState::Held => say_of(Kind::Hold(f.peak.waited(now)), "가장 선명했던 곳입니다", "고정 나사를 다시 조이고 손을 떼세요", ""),
        },
        FlowStep::Tune => match f.tune.doing {
            Doing::Dark => say_of(Kind::Hand, "카메라 값만으로는 더 밝게 할 수 없습니다", LIGHT_MAIN, ""),
            Doing::Trouble => say_of(Kind::Error, "", if f.tune.err.is_empty() { TROUBLE_MAIN } else { f.tune.err.as_str() }, ""),
            _ => say_of(Kind::Auto, "", "밝기를 자동으로 맞추는 중입니다", "부품을 그대로 두세요"),
        },
    }
}

fn place_say(f: &Flow, now: Instant) -> Say {
    let hand = |pre: &str, main: &str| say_of(Kind::Hand, pre, main, "");
    match f.look.as_ref().map_or(Placed::None, |l| l.placed) {
        Placed::None | Placed::OtherFace => hand("", PLACE_MAIN),
        Placed::Shift { .. } => hand("틀에서 벗어났습니다", "부품을 화살표 쪽으로 조금 옮기세요"),
        Placed::Small => hand("틀보다 작게 보입니다", "카메라를 조금 낮추세요"),
        Placed::Big => hand("틀보다 크게 보입니다", "카메라를 조금 올리세요"),
        Placed::Turn => hand("부품이 돌아가 있습니다", "사진과 같은 방향으로 돌리세요"),
        Placed::NotAll => hand("나사가 다 보이지 않습니다", "부품을 가린 것을 치우세요"),
        Placed::In => {
            let q = f.in_since.map_or(0.0, |t| ms(t, now) / (PLACE_HOLD.as_millis() as f64));
            say_of(Kind::Hold(q.min(1.0)), "틀에 맞았습니다", "이대로 고정하고 손을 떼세요", "")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dot {
    Later,
    Run,
    Hand,
    Bad,
    Tick(f64),
    Done,
    Skipped,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Right {
    None,
    Text(String),
    Bright { v: f64, saved: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubLine {
    pub name: &'static str,
    pub dot: Dot,
    pub fact: String,
    pub bar: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepLine {
    pub step: FlowStep,
    pub dot: Dot,
    pub right: Right,
    pub sub: Vec<SubLine>,
}

pub fn number(f: &Flow) -> usize {
    f.cur().map_or(flow::FLOW.len(), |s| s.index() + 1)
}

fn prepare_lines(f: &Flow) -> Vec<SubLine> {
    let bad = blocked(f).filter(|_| f.hold.is_none());
    flow::ROWS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let r = f.rows.get(i);
            let dot = match () {
                _ if bad == Some(i) => Dot::Bad,
                _ if i < f.shown => Dot::Done,
                _ if i == f.shown && f.err.is_empty() => Dot::Run,
                _ => Dot::Later,
            };
            let fact = match (dot, r) {
                (Dot::Bad, Some(r)) if i == 0 && matches!(r.reason.as_str(), "absent" | "replug" | "no_frames") => NO_LINK.to_string(),
                (Dot::Bad, Some(r)) => rules::text(&r.reason, r.num, None),
                (Dot::Done, _) if i == 2 => f.name.clone(),
                (Dot::Done, Some(r)) if r.light == Light::Yellow => rules::text(&r.reason, r.num, None),
                _ => String::new(),
            };
            SubLine { name, dot, fact, bar: None }
        })
        .collect()
}

fn tune_lines(f: &Flow) -> Vec<SubLine> {
    TUNE_ROWS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let dot = if i < f.tune.row { Dot::Done } else if i == f.tune.row { Dot::Run } else { Dot::Later };
            SubLine { name, dot, fact: String::new(), bar: (dot == Dot::Run).then_some(f.tune.bar.frac) }
        })
        .collect()
}

pub fn lines(f: &Flow, now: Instant) -> Vec<StepLine> {
    let cur = f.cur();
    let over = cur.is_none();
    flow::FLOW
        .into_iter()
        .map(|step| {
            let mark = f.mark(step);
            let is_cur = cur == Some(step);
            let stuck = step == FlowStep::Tune && matches!(f.tune.doing, Doing::Dark | Doing::Trouble);
            let measuring = is_cur && step == FlowStep::Aperture && (f.advice.is_none() || f.confirming());
            let by_hand = (step.by_hand() && !measuring) || (is_cur && stuck);
            let dot = match (mark, f.hold) {
                (_, Some((s, t))) if s == step => Dot::Tick(ms(t, now)),
                (Mark::Done, _) => Dot::Done,
                (Mark::Skipped, _) if step == FlowStep::Aperture && kept(f) => Dot::Done,
                (Mark::Skipped, _) => Dot::Skipped,
                (Mark::Todo, _) if !is_cur => Dot::Later,
                _ if f.lost.as_ref().is_some_and(|l| !l.wait) || (step == FlowStep::Prepare && blocked(f).is_some()) || !f.err.is_empty() => Dot::Bad,
                _ if f.tune.doing == Doing::Trouble && step == FlowStep::Tune => Dot::Bad,
                _ if by_hand => Dot::Hand,
                _ => Dot::Run,
            };
            let sub = match step {
                FlowStep::Prepare if is_cur => prepare_lines(f),
                FlowStep::Tune if is_cur && !stuck => tune_lines(f),
                _ => vec![],
            };
            let text = |t: &str| Right::Text(t.to_string());
            let right = match dot {
                Dot::Tick(_) => text(TICKED),
                Dot::Skipped => text(SKIPPED_TEXT),
                Dot::Done if step == FlowStep::Prepare => text(&f.name),
                Dot::Done if !over => Right::None,
                Dot::Done => match step {
                    FlowStep::Place => text("틀 안"),
                    FlowStep::Aperture if kept(f) => text(KEPT_TEXT),
                    FlowStep::Aperture => f.set.map_or(Right::None, |n| text(&aperture::text(n))),
                    FlowStep::Focus => text("가장 선명했던 곳"),
                    _ => f.tuned.and_then(|(b, saved)| Some(Right::Bright { v: b?, saved })).unwrap_or(Right::None),
                },
                Dot::Run => match sub.iter().position(|s| s.dot == Dot::Run) {
                    Some(i) => Right::Text(format!("{}개 중 {}번째", sub.len(), i + 1)),
                    None => text(AUTO_TEXT),
                },
                _ => text(if by_hand { HAND } else { AUTO_TEXT }),
            };
            StepLine { step, dot, right, sub }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Main {
    pub text: String,
    pub enabled: bool,
    pub msg: Msg,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Buttons {
    pub main: Option<Main>,
    pub skip: bool,
}

pub fn buttons(f: &Flow) -> Buttons {
    let main = |text: &str, enabled: bool, msg: Msg| Some(Main { text: text.into(), enabled, msg });
    match f.phase {
        Phase::End => return Buttons { main: f.now.and_then(|now| main(END_TEXT, true, Msg::Close { now })), skip: false },
        Phase::Card => return Buttons { main: main(OK_TEXT, true, Msg::Seen), skip: false },
        _ => {}
    }
    if f.hold.is_some() || f.lost.is_some() {
        return Buttons::default();
    }
    match (f.phase, f.cur()) {
        (Phase::Finish, _) if !f.err.is_empty() => Buttons { main: main(RETRY_TEXT, true, Msg::Again), skip: false },
        (Phase::Steps, Some(FlowStep::Place)) => Buttons { main: None, skip: !f.holding_place() },
        (Phase::Steps, Some(FlowStep::Aperture)) => Buttons {
            main: match f.advice {
                Some(Advice::Set { n, .. }) => main(&format!("{} 에 맞췄습니다", aperture::text(n)), !f.confirming(), Msg::Confirm),
                _ => None,
            },
            skip: true,
        },
        (Phase::Steps, Some(FlowStep::Focus)) => Buttons { main: None, skip: !matches!(f.peak.state(), FocusState::AtBest | FocusState::Held) },
        (Phase::Steps, Some(FlowStep::Tune)) => Buttons { main: if f.tune.doing == Doing::Trouble { main(RETRY_TEXT, true, Msg::Again) } else { None }, skip: matches!(f.tune.doing, Doing::Dark | Doing::Trouble) },
        _ => Buttons::default(),
    }
}

pub fn lens_ring(f: &Flow) -> Option<(f64, f64)> {
    if f.dark() {
        return aperture::dark_ring(f.ring).map(|(from, to)| (to, from));
    }
    match (f.cur(), f.advice) {
        (Some(FlowStep::Aperture), Some(Advice::Set { n, .. })) => Some((n, aperture::ring_now(None, f.ring))),
        _ => None,
    }
}

pub fn focus_ring(f: &Flow) -> f64 {
    aperture::ring_now(f.set, f.ring)
}

pub const RING_HEAD: &str = "권장 위치";
pub const RING_NOTE: &str = "숫자가 클수록 빛이 적게 들어옵니다";
pub const LATER_NOTE: &str = "밝기는 마지막 단계에서 자동으로 맞춥니다";
pub const SCREW_HINT: &str = "고정 나사를 풀고 돌린 뒤 다시 조입니다";
pub const RESUME_TUNE: &str = "밝아지면 자동 튜닝이 이어집니다";
pub const RESUME_LIGHT: &str = "밝아지면 이어서 진행합니다";

pub fn hints(f: &Flow) -> Vec<String> {
    let mut out = vec![];
    if f.dark() {
        if let Some((from, to)) = aperture::dark_ring(f.ring) {
            out.push(format!("조명으로 안 되면 조리개 링을 한 칸 작은 수로 돌립니다 ({} → {})", aperture::text(from), aperture::text(to)));
            out.push(SCREW_HINT.into());
        }
        if f.cur() == Some(FlowStep::Tune) {
            out.push(RESUME_TUNE.into());
        }
    } else if f.cur() == Some(FlowStep::Aperture) {
        match f.advice {
            Some(Advice::Set { .. }) => out.push(SCREW_HINT.into()),
            Some(Advice::MoreLight) => out.push(RESUME_LIGHT.into()),
            None => {}
        }
    }
    out
}

pub fn focus_bar(v: f64, best: f64, first: f64) -> f64 {
    let full = best + 2.0 * first.clamp(0.05 * best.max(0.0), best.max(0.0));
    if full > 0.0 { (v / full).clamp(0.0, 1.0) } else { 0.0 }
}

impl Flow {
    pub fn focus_meter(&self) -> (f64, Option<f64>, bool) {
        let v = self.peak.v().unwrap_or(0.0);
        let (best, first) = (self.peak.best().unwrap_or(0.0), self.first_v.unwrap_or(v));
        let mark = self.peak.proven().then(|| focus_bar(best, best, first));
        (focus_bar(v, best, first), mark, matches!(self.peak.state(), FocusState::AtBest | FocusState::Held))
    }

    pub fn zoom(&self) -> Option<[f64; 2]> {
        self.zoom.map(|z| [z[0], z[1]])
    }
}

pub fn moving(f: &Flow, now: Instant) -> bool {
    let young = |v: f64| v < super::motion::CHECK_MS + 100.0;
    let red = f.lost.as_ref().is_some_and(|l| !l.wait) || (f.cur() == Some(FlowStep::Prepare) && blocked(f) == Some(0));
    red || match say(f, now).kind {
        Kind::Auto => true,
        Kind::Hold(q) => q < 1.0,
        Kind::Done(v) => young(v),
        Kind::Hand | Kind::Warn | Kind::Error => false,
    }
}

#[cfg(test)]
#[path = "doctor_flow_model_tests.rs"]
mod tests;
