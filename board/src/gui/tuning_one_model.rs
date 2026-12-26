//! 한 화면 튜닝의 상태와 규칙.
//! 값 묶음의 표, 손으로 바꾸기, 자동 튜닝을 따라 움직이는 막대, 저장과 버리기.

use super::model::{self as old, Bar, Check, Run, Spec};
use crate::draw::Shape;
use crate::gui::Action;
use crate::store::{Dict, Py};
use crate::tuning::{self, FVal, Kind, Reading, TuneView};
use crate::tuning_fit::Dot;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const SAVE_TEXT: &str = "저장";
pub const DROP_TEXT: &str = "버리기";
pub const ASK_TEXT: &str = "";
pub const BRIGHT_TITLE: &str = "밝기";
pub const SIZE_NAME: &str = "사진 크기";
pub const ON_TEXT: &str = "켬";
pub const OFF_TEXT: &str = "끔";

pub const SET: &str = "/api/tuning/set";
pub const SAVE: &str = "/api/tuning/save";
pub const REVERT: &str = "/api/tuning/revert";

pub const HAND_WAIT: Duration = Duration::from_millis(700);
pub const SETTLE_WAIT: Duration = Duration::from_millis(150);
pub const STEP_SHOW: Duration = Duration::from_millis(700);
pub const STEP_SHOW_FAST: Duration = Duration::from_millis(350);
pub const GLIDE: Duration = Duration::from_millis(450);
pub const GLIDE_WAKE: Duration = Duration::from_millis(20);
pub const NEEDLE_STEP: f64 = 1.0;
pub const VIEW_EVERY: Duration = Duration::from_millis(250);
pub const SET_GIVE_UP: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Bar,
    Check,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowDef {
    pub key: &'static str,
    pub name: &'static str,
    pub kind: RowKind,
    pub lo: f64,
    pub hi: f64,
    pub log: bool,
    pub step: f64,
}

pub struct Group {
    pub title: &'static str,
    pub big: bool,
    pub rows: &'static [RowDef],
}

const fn bar(key: &'static str, name: &'static str, lo: f64, hi: f64, step: f64) -> RowDef {
    RowDef { key, name, kind: RowKind::Bar, lo, hi, log: false, step }
}

const fn text(key: &'static str, name: &'static str) -> RowDef {
    RowDef { key, name, kind: RowKind::Text, lo: 0.0, hi: 0.0, log: false, step: 0.0 }
}

pub const GROUPS: [Group; 4] = [
    Group {
        title: BRIGHT_TITLE,
        big: true,
        rows: &[
            RowDef { key: "ExposureTime", name: "노출 시간", kind: RowKind::Bar, lo: 2000.0, hi: 40000.0, log: true, step: 1.0 },
            bar("Gain", "게인", 0.0, 18.0, 0.1),
            bar("Gamma", "감마", 0.4, 1.6, 0.01),
        ],
    },
    Group {
        title: "색",
        big: false,
        rows: &[
            RowDef { key: "BalanceWhiteAuto", name: "화이트 밸런스 자동", kind: RowKind::Check, lo: 0.0, hi: 0.0, log: false, step: 0.0 },
            bar("BalanceRatio[Red]", "빨강 비율", 0.5, 3.0, 0.01),
            bar("BalanceRatio[Green]", "초록 비율", 0.5, 3.0, 0.01),
            bar("BalanceRatio[Blue]", "파랑 비율", 0.5, 3.0, 0.01),
            bar("BslSaturation", "채도", 0.0, 2.0, 0.01),
            bar("BslHue", "색조", -180.0, 180.0, 1.0),
        ],
    },
    Group { title: "화질", big: false, rows: &[bar("BslBrightness", "밝기 보정", -1.0, 1.0, 0.01), bar("BslContrast", "대비", -1.0, 1.0, 0.01), bar("BlackLevel", "블랙 레벨", 0.0, 64.0, 1.0)] },
    Group { title: "사진", big: false, rows: &[text("Width", SIZE_NAME), text("AcquisitionFrameRate", "초당 장수"), text("ReverseX", "좌우 뒤집기"), text("ReverseY", "상하 뒤집기")] },
];

pub const SIZE_PAIR: &str = "Height";
pub const FOLDED: [&str; 3] = ["ExposureAuto", "GainAuto", "AcquisitionFrameRateEnable"];
pub const HIDDEN: [&str; 17] = [
    "AutoExposureTimeLowerLimit",
    "AutoExposureTimeUpperLimit",
    "AutoGainLowerLimit",
    "AutoGainUpperLimit",
    "AutoTargetBrightness",
    "AutoFunctionProfile",
    "AutoFunctionROIWidth[ROI1]",
    "AutoFunctionROIHeight[ROI1]",
    "AutoFunctionROIOffsetX[ROI1]",
    "AutoFunctionROIOffsetY[ROI1]",
    "AutoFunctionROIWidth[ROI2]",
    "AutoFunctionROIHeight[ROI2]",
    "AutoFunctionROIOffsetX[ROI2]",
    "AutoFunctionROIOffsetY[ROI2]",
    "DeviceLinkThroughputLimitMode",
    "DeviceLinkThroughputLimit",
    "PixelFormat",
];

pub const BARS: usize = 11;
pub const SLOTS: usize = BARS + 1;
pub const NEEDLE: usize = BARS;
pub const FIT_BARS: usize = 3;

pub fn bar_defs() -> Vec<&'static RowDef> {
    GROUPS.iter().flat_map(|g| g.rows.iter()).filter(|r| r.kind == RowKind::Bar).collect()
}

pub fn bar_index(key: &str) -> Option<usize> {
    bar_defs().iter().position(|r| r.key == key)
}

pub fn auto_key(key: &str) -> Option<&'static str> {
    match key {
        "ExposureTime" => Some("ExposureAuto"),
        "Gain" => Some("GainAuto"),
        k if k.starts_with("BalanceRatio[") => Some("BalanceWhiteAuto"),
        _ => None,
    }
}

pub fn row_range(def: &RowDef, r: Option<&Reading>) -> Spec {
    let table = Spec { min: def.lo, max: def.hi, step: def.step, log: def.log };
    let Some(r) = r.filter(|r| r.readable && matches!(r.kind, Some(Kind::Int | Kind::Float))) else { return table };
    let (lo, hi) = tuning::safe_range(def.key, r.min, r.max);
    if !(lo.is_finite() && hi.is_finite()) {
        return table;
    }
    let (min, max) = (def.lo.max(lo), def.hi.min(hi));
    if min < max { Spec { min, max, ..table } } else { table }
}

pub fn bar_pos(s: &Spec, v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    if s.log { tuning::log_pos(v.clamp(s.min, s.max), s.min, s.max) } else { ((v - s.min) / (s.max - s.min)).clamp(0.0, 1.0) }
}

fn fixed(x: f64, d: usize) -> String {
    let t = format!("{x:.d$}");
    if t.starts_with('-') && t.chars().all(|c| matches!(c, '-' | '0' | '.')) { t[1..].to_string() } else { t }
}

pub fn plain_text(key: &str, v: &FVal) -> String {
    match (key, v) {
        (_, FVal::Bool(b)) => (if *b { ON_TEXT } else { OFF_TEXT }).to_string(),
        (_, FVal::Text(t)) => t.clone(),
        (_, FVal::Num(x)) if !x.is_finite() => "-".to_string(),
        ("ExposureTime", FVal::Num(x)) => {
            let ms = x / 1000.0;
            format!("{} ms", if ms < 0.995 { fixed(ms, 2) } else { fixed(ms, 1) })
        }
        ("Gain", FVal::Num(x)) => format!("{} dB", fixed(*x, 1)),
        ("BslHue", FVal::Num(x)) => format!("{} 도", fixed(*x, 0)),
        ("ReverseX" | "ReverseY", FVal::Num(x)) => (if *x != 0.0 { ON_TEXT } else { OFF_TEXT }).to_string(),
        ("BlackLevel" | "Width" | "Height" | "AcquisitionFrameRate", FVal::Num(x)) => fixed(*x, 0),
        (_, FVal::Num(x)) => fixed(*x, 2),
    }
}

pub fn size_text(w: Option<f64>, h: Option<f64>) -> String {
    match (w, h) {
        (Some(w), Some(h)) if w.is_finite() && h.is_finite() => format!("{} × {}", fixed(w, 0), fixed(h, 0)),
        _ => "-".to_string(),
    }
}

pub fn rate_text(enable: Option<bool>, limit: Option<f64>, measured: Option<f64>) -> String {
    let whole = |x: f64| fixed(x.round(), 0);
    match (enable, limit.filter(|x| x.is_finite() && *x > 0.0), measured.filter(|x| x.is_finite() && *x > 0.0)) {
        (Some(true), Some(l), _) => whole(l),
        (_, _, Some(m)) => whole(m),
        _ => "-".to_string(),
    }
}

pub fn hand_cmds(key: &str, v: &FVal, auto_on: bool) -> Vec<(String, FVal)> {
    match (auto_key(key), auto_on) {
        (Some("BalanceWhiteAuto"), true) => vec![],
        (Some(auto), true) => vec![(auto.to_string(), FVal::text("Off")), (key.to_string(), v.clone())],
        _ => vec![(key.to_string(), v.clone())],
    }
}

pub fn hand_value(spec: &Spec, b1: f64, shown: f64) -> Option<f64> {
    let x = old::from_bar(spec, b1);
    if !spec.log {
        return Some(x);
    }
    let x = x.round();
    ((x - shown).abs() >= 0.5).then_some(x)
}

pub fn wb_value(on: bool) -> FVal {
    FVal::text(if on { "Continuous" } else { "Off" })
}

pub fn auto_text_on(t: Option<&str>) -> bool {
    t.is_some_and(|t| t != "Off")
}

pub fn cam_value(v: &TuneView, key: &str) -> Option<FVal> {
    let read = || v.reading(key).and_then(Reading::fval);
    let live = || v.live.get(key).cloned();
    if v.connected && !v.reopening { read().or_else(live) } else { live().or_else(read) }
}

pub fn saved_mark(key: &str, v: &TuneView) -> Option<f64> {
    let saved = v.active.num(key)?;
    let live = v.live.num(key)?;
    ((saved - live).abs() > 1e-9 * saved.abs().max(1.0)).then_some(saved)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub view: bool,
    pub have: bool,
    pub dirty: bool,
    pub pending: usize,
    pub connected: bool,
    pub reopening: bool,
    pub wb_auto: bool,
    pub vals: [Option<f64>; SLOTS],
}

pub fn seen_of(v: Option<&TuneView>, bright: Option<f64>) -> Seen {
    let mut vals = [None; SLOTS];
    let Some(v) = v else { return Seen { vals, ..Seen::default() } };
    for (i, d) in bar_defs().iter().enumerate() {
        vals[i] = cam_value(v, d.key).and_then(|x| x.num()).filter(|x| x.is_finite());
    }
    vals[NEEDLE] = bright.filter(|b| b.is_finite());
    let wb_auto = auto_text_on(cam_value(v, "BalanceWhiteAuto").as_ref().and_then(FVal::as_text));
    Seen { view: true, have: !v.readings.is_empty(), dirty: v.dirty, pending: v.pending, connected: v.connected, reopening: v.reopening, wb_auto, vals }
}

pub fn cam_ready(s: &Seen) -> bool {
    s.view && s.have && s.connected && !s.reopening
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub phase: String,
    pub v: [f64; FIT_BARS],
}

const STEP_KEYS: [&str; FIT_BARS] = ["exposure_us", "gain_db", "gamma"];

pub fn steps_of(body: &Py) -> Vec<Step> {
    let Some(list) = body.at("steps").as_list() else { return vec![] };
    list.iter()
        .filter_map(|s| {
            let v = [s.at(STEP_KEYS[0]).finite_num()?, s.at(STEP_KEYS[1]).finite_num()?, s.at(STEP_KEYS[2]).finite_num()?];
            Some(Step { phase: s.at("phase").as_str().unwrap_or("").to_string(), v })
        })
        .collect()
}

pub fn start_of(body: &Py) -> [Option<f64>; FIT_BARS] {
    std::array::from_fn(|i| body.at("start").at(STEP_KEYS[i]).finite_num())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play {
    pub started: usize,
    pub at: Option<Instant>,
    pub from: [f64; FIT_BARS],
    pub to: [f64; FIT_BARS],
}

impl Play {
    pub fn rest(v: [f64; FIT_BARS], started: usize) -> Play {
        Play { started, at: None, from: v, to: v }
    }
}

pub fn ease(at: Instant, now: Instant) -> f64 {
    let t = (now.saturating_duration_since(at).as_secs_f64() / GLIDE.as_secs_f64()).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn mix(from: f64, to: f64, e: f64) -> f64 {
    if !from.is_finite() || e >= 1.0 { to } else { from + (to - from) * e }
}

pub fn play_shown(p: &Play, now: Instant) -> [f64; FIT_BARS] {
    let e = p.at.map_or(1.0, |at| ease(at, now));
    std::array::from_fn(|i| mix(p.from[i], p.to[i], e))
}

pub fn play_next(p: Play, steps: &[Step], now: Instant) -> Play {
    if p.started >= steps.len() {
        return p;
    }
    let wait = if steps.len() - p.started >= 2 { STEP_SHOW_FAST } else { STEP_SHOW };
    if p.at.is_some_and(|at| now.saturating_duration_since(at) < wait) {
        return p;
    }
    Play { started: p.started + 1, at: Some(now), from: play_shown(&p, now), to: steps[p.started].v }
}

pub fn play_done(p: &Play, len: usize, now: Instant) -> bool {
    p.started >= len && p.at.is_none_or(|at| now.saturating_duration_since(at) >= GLIDE)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    pub slot: usize,
    pub from: f64,
    pub to: f64,
    pub at: Instant,
}

pub fn glide_pos(g: &Glide, now: Instant) -> f64 {
    mix(g.from, g.to, ease(g.at, now))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    #[default]
    Free,
    Out,
    Replied,
    Checking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Save,
    Drop,
    Stay,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct One {
    pub open: bool,
    pub run: Run,
    pub finishing: bool,
    pub bar: Bar,
    pub check: Option<Check>,
    pub undo: bool,
    pub err: String,
    pub blocked: bool,
    pub check_out: bool,
    pub state_out: bool,
    pub undo_out: bool,
    pub save_out: bool,
    pub revert_out: bool,
    pub check_at: Option<Instant>,
    pub state_at: Option<Instant>,
    pub poll_fails: u32,
    pub state_seen: bool,
    pub release_at: Option<Instant>,
    pub seen: Seen,
    pub unsaved: bool,
    pub hand_at: Option<Instant>,
    pub sets_out: usize,
    pub set_sent: Option<Instant>,
    pub set_at: Option<Instant>,
    pub settled_at: Option<Instant>,
    pub lock: Lock,
    pub ask_close: bool,
    pub close_after_save: bool,
    pub close_failed: bool,
    pub local: Vec<(String, FVal, Instant)>,
    pub start: [Option<f64>; FIT_BARS],
    pub bright0: Option<f64>,
    pub steps: Vec<Step>,
    pub play: Option<Play>,
    pub glides: Vec<Glide>,
    pub target: [Option<f64>; SLOTS],
    pub refetch: bool,
}

impl One {
    pub fn fresh() -> One {
        One { open: true, check_out: true, state_out: true, refetch: true, ..One::default() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open,
    Tick { now: Instant, seen: Seen },
    Held(Instant),
    Fit,
    Hand { key: String, v: FVal, auto_on: bool, now: Instant },
    Save,
    Undo,
    Close,
    CloseAnswer(Answer),
    Reply { path: String, body: Py, now: Instant },
}

pub fn one_path(path: &str) -> bool {
    old::easy_path(path) || matches!(path, SET | SAVE | REVERT)
}

fn due(at: Option<Instant>, now: Instant, every: Duration) -> bool {
    at.is_none_or(|t| now.saturating_duration_since(t) >= every)
}

pub fn out(o: &One) -> bool {
    o.save_out || o.revert_out || o.undo_out || o.sets_out > 0 || (o.seen.connected && o.seen.pending > 0)
}

pub fn busy(o: &One) -> bool {
    o.run != Run::Idle || o.play.is_some()
}

pub fn view_wanted(o: &One) -> bool {
    o.open && !busy(o)
}

pub fn check_due(o: &One, now: Instant) -> bool {
    if busy(o) || o.blocked || o.check_out || o.save_out || o.revert_out || o.undo_out {
        return false;
    }
    match o.hand_at {
        Some(t) if o.seen.connected => {
            now.saturating_duration_since(t) >= HAND_WAIT && o.sets_out == 0 && o.seen.pending == 0 && o.settled_at.is_some_and(|s| now.saturating_duration_since(s) >= SETTLE_WAIT)
        }
        _ => due(o.check_at, now, old::CHECK_EVERY),
    }
}

pub fn shown_check(o: &One) -> Option<&Check> {
    if busy(o) { None } else { o.check.as_ref() }
}

pub fn dots(o: &One) -> [(Dot, String); 3] {
    old::easy_dots(shown_check(o))
}

pub fn check_of(body: &Py) -> Check {
    let mut c = old::check_of(body);
    c.shapes = Arc::new(c.shapes.iter().filter(|s| matches!(s, Shape::Circle { .. } | Shape::Line { .. })).cloned().collect());
    c
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buttons {
    pub fit_text: &'static str,
    pub fit: bool,
    pub start: bool,
    pub undo: bool,
    pub save: bool,
    pub close: bool,
    pub bar: Option<f32>,
}

pub fn buttons(o: &One, cam_ok: bool) -> Buttons {
    let idle = !busy(o);
    let free = idle && !out(o) && !o.ask_close;
    Buttons {
        fit_text: if o.run == Run::Idle { old::EASY_FIT_TEXT } else { old::EASY_STOP_TEXT },
        fit: match o.run {
            Run::Idle => free && cam_ok && !o.blocked && o.seen.view && o.seen.connected && !o.seen.reopening,
            Run::Running => !o.finishing,
            Run::Starting | Run::Stopping => false,
        },
        start: o.run == Run::Idle,
        undo: free && !o.blocked && o.lock == Lock::Free && (o.unsaved || o.undo),
        save: free && !o.blocked && o.unsaved && o.seen.view && o.seen.connected && !o.seen.reopening,
        close: idle && !out(o),
        bar: (o.run != Run::Idle).then_some(o.bar.frac.clamp(0.0, 1.0)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowLook {
    pub hand: bool,
    pub lit: bool,
}

pub fn row_look(o: &One, group: usize, key: &str, auto_on: bool) -> RowLook {
    if o.blocked || !cam_ready(&o.seen) {
        return RowLook { hand: false, lit: false };
    }
    if busy(o) {
        return RowLook { hand: false, lit: group == 0 };
    }
    let own = !(auto_on && auto_key(key) == Some("BalanceWhiteAuto"));
    RowLook { hand: own && !o.ask_close, lit: own }
}

pub fn held<'a>(o: &'a One, key: &str, now: Instant) -> Option<&'a FVal> {
    o.local.iter().find(|(k, _, at)| k == key && now.saturating_duration_since(*at) < old::HOLD).map(|(_, v, _)| v)
}

pub fn slot_value(o: &One, slot: usize, now: Instant) -> Option<f64> {
    if slot < FIT_BARS
        && let Some(p) = &o.play
    {
        return Some(play_shown(p, now)[slot]).filter(|x| x.is_finite());
    }
    if slot < BARS
        && let Some(v) = held(o, bar_defs()[slot].key, now).and_then(FVal::num)
    {
        return Some(v);
    }
    match o.glides.iter().find(|g| g.slot == slot) {
        Some(g) => Some(glide_pos(g, now)),
        None => o.target[slot],
    }
}

pub fn mark_value(o: &One, slot: usize, saved: Option<f64>) -> Option<f64> {
    if busy(o) {
        return match slot {
            s if s < FIT_BARS => o.start[s],
            NEEDLE => o.bright0,
            _ => None,
        };
    }
    if slot < BARS && o.unsaved { saved } else { None }
}

pub fn wake(o: &One, now: Instant) -> Duration {
    let moving = !o.glides.is_empty() || o.play.as_ref().is_some_and(|p| p.at.is_some_and(|at| now.saturating_duration_since(at) < GLIDE));
    if moving {
        GLIDE_WAKE
    } else if busy(o) || o.hand_at.is_some() {
        old::POLL_EVERY.min(SETTLE_WAIT)
    } else {
        old::EASY_IDLE_WAKE
    }
}

fn act(path: &str, items: Vec<(&str, Py)>) -> Action {
    Action::new(path, Py::Dict(Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())))
}

fn fval_py(v: &FVal) -> Py {
    match v {
        FVal::Num(x) => Py::Float(*x),
        FVal::Text(s) => Py::Str(s.clone()),
        FVal::Bool(b) => Py::Bool(*b),
    }
}

fn save_action() -> Action {
    act(SAVE, vec![("hand", Py::Bool(true))])
}

fn revert_action() -> Action {
    act(REVERT, vec![("changed_only", Py::Bool(true))])
}

pub fn update(mut o: One, msg: Msg) -> (One, Vec<Action>) {
    if !o.open && msg != Msg::Open {
        return (o, vec![]);
    }
    match msg {
        Msg::Open => (One::fresh(), vec![Action::bare(old::EASY_RELEASE), Action::bare(old::EASY_STATE), Action::bare(old::EASY_CHECK)]),
        Msg::Tick { now, seen } => tick(o, now, seen),
        Msg::Held(now) => {
            if !due(o.release_at, now, old::RELEASE_EVERY) {
                return (o, vec![]);
            }
            o.release_at = Some(now);
            (o, vec![Action::bare(old::EASY_RELEASE)])
        }
        Msg::Fit => fit(o),
        Msg::Hand { key, v, auto_on, now } => {
            let known = bar_index(&key).is_some() || key == "BalanceWhiteAuto";
            if !known || busy(&o) || o.blocked || o.ask_close || !cam_ready(&o.seen) {
                return (o, vec![]);
            }
            let cmds = hand_cmds(&key, &v, auto_on);
            if cmds.is_empty() {
                return (o, vec![]);
            }
            let mut acts = vec![];
            for (k, v) in cmds {
                o.local.retain(|(x, _, _)| *x != k);
                o.local.push((k.clone(), v.clone(), now));
                acts.push(act(SET, vec![("key", Py::Str(k)), ("value", fval_py(&v))]));
            }
            if let Some(i) = bar_index(&key) {
                o.glides.retain(|g| g.slot != i);
            }
            (o.hand_at, o.settled_at, o.unsaved) = (Some(now), None, true);
            o.close_failed = false;
            o.sets_out += acts.len();
            o.set_sent = Some(now);
            (o, acts)
        }
        Msg::Save => {
            if !buttons(&o, true).save {
                return (o, vec![]);
            }
            o.save_out = true;
            o.err.clear();
            (o, vec![save_action()])
        }
        Msg::Undo => {
            if !buttons(&o, true).undo {
                return (o, vec![]);
            }
            o.err.clear();
            o.lock = Lock::Out;
            if o.unsaved {
                o.revert_out = true;
                (o, vec![revert_action()])
            } else {
                o.undo_out = true;
                (o, vec![Action::bare(old::EASY_UNDO)])
            }
        }
        Msg::Close => {
            if o.ask_close || !buttons(&o, true).close {
                return (o, vec![]);
            }
            if !o.unsaved {
                return (One::default(), vec![]);
            }
            if o.close_failed || !cam_ready(&o.seen) {
                return (One::default(), vec![revert_action()]);
            }
            o.save_out = true;
            o.close_after_save = true;
            o.err.clear();
            (o, vec![save_action()])
        }
        Msg::CloseAnswer(a) => {
            if !o.ask_close {
                return (o, vec![]);
            }
            o.ask_close = false;
            match a {
                Answer::Stay => (o, vec![]),
                Answer::Save => {
                    o.save_out = true;
                    o.close_after_save = true;
                    o.err.clear();
                    (o, vec![save_action()])
                }
                Answer::Drop => (One::default(), vec![revert_action()]),
            }
        }
        Msg::Reply { path, body, now } => reply(o, &path, &body, now),
    }
}

fn tick(mut o: One, now: Instant, seen: Seen) -> (One, Vec<Action>) {
    let mut acts = vec![];
    o.local.retain(|(_, _, at)| now.saturating_duration_since(*at) < old::HOLD);
    o.glides.retain(|g| now.saturating_duration_since(g.at) < GLIDE);
    if busy(&o) {
        sync_slot(&mut o, NEEDLE, seen.vals[NEEDLE], now, true);
        o.seen.vals[NEEDLE] = seen.vals[NEEDLE];
        if let Some(p) = o.play {
            let p = play_next(p, &o.steps, now);
            o.play = Some(p);
            if o.run == Run::Idle && play_done(&p, o.steps.len(), now) {
                for i in 0..FIT_BARS {
                    o.target[i] = Some(p.to[i]).filter(|x| x.is_finite());
                }
                (o.play, o.start, o.bright0, o.refetch, o.check_at) = (None, [None; FIT_BARS], None, true, None);
                o.steps.clear();
                return (o, acts);
            }
        }
        if matches!(o.run, Run::Running | Run::Stopping) && !o.state_out && due(o.state_at, now, old::POLL_EVERY) {
            o.state_out = true;
            acts.push(Action::bare(old::EASY_STATE));
        }
        return (o, acts);
    }
    let ready = cam_ready(&seen) && cam_ready(&o.seen);
    let wb = wb_on(&o, &seen, now);
    for i in 0..SLOTS {
        let glide = match i {
            NEEDLE => true,
            _ => {
                let key = bar_defs()[i].key;
                ready && held(&o, key, now).is_none() && !(wb && auto_key(key) == Some("BalanceWhiteAuto"))
            }
        };
        sync_slot(&mut o, i, seen.vals[i], now, glide);
    }
    if o.sets_out > 0 && o.set_sent.is_none_or(|t| now.saturating_duration_since(t) >= SET_GIVE_UP) {
        o.sets_out = 0;
    }
    if seen.pending == 0 || !seen.connected {
        o.settled_at.get_or_insert(now);
        let rested = |t: Option<Instant>| t.is_none_or(|t| now.saturating_duration_since(t) >= 2 * VIEW_EVERY);
        if !(o.save_out || o.revert_out || o.undo_out) && o.sets_out == 0 && seen.pending == 0 && rested(o.hand_at) && rested(o.set_at) {
            o.unsaved = seen.view && seen.dirty;
        }
    } else {
        o.settled_at = None;
    }
    if !seen.view {
        o.unsaved = false;
    }
    o.seen = seen;
    o.refetch = false;
    if check_due(&o, now) {
        o.check_out = true;
        o.hand_at = None;
        if o.lock == Lock::Replied {
            o.lock = Lock::Checking;
        }
        acts.push(Action::bare(old::EASY_CHECK));
    }
    (o, acts)
}

pub fn wb_on(o: &One, seen: &Seen, now: Instant) -> bool {
    match held(o, "BalanceWhiteAuto", now).and_then(FVal::as_text) {
        Some(t) => auto_text_on(Some(t)),
        None => seen.wb_auto,
    }
}

fn a_max(a: Option<f64>, b: Option<f64>) -> f64 {
    a.map_or(0.0, f64::abs).max(b.map_or(0.0, f64::abs))
}

fn sync_slot(o: &mut One, slot: usize, new: Option<f64>, now: Instant, glide: bool) {
    let old_v = o.target[slot];
    if old_v == new {
        return;
    }
    let min_step = if slot == NEEDLE { NEEDLE_STEP } else { 1e-3 * a_max(old_v, new) };
    match (old_v, new) {
        (Some(a), Some(b)) if glide && (a - b).abs() > min_step => {
            let from = o.glides.iter().find(|g| g.slot == slot).map_or(a, |g| glide_pos(g, now));
            o.glides.retain(|g| g.slot != slot);
            o.glides.push(Glide { slot, from, to: b, at: now });
        }
        (Some(_), Some(b)) => {
            if let Some(g) = o.glides.iter_mut().find(|g| g.slot == slot) {
                g.to = b;
            }
        }
        _ => o.glides.retain(|g| g.slot != slot),
    }
    o.target[slot] = new;
}

fn fit(mut o: One) -> (One, Vec<Action>) {
    match o.run {
        Run::Idle if buttons(&o, true).fit => {
            o.run = Run::Starting;
            o.finishing = false;
            o.bar = Bar::default();
            o.err.clear();
            o.local.clear();
            o.glides.retain(|g| g.slot == NEEDLE);
            o.hand_at = None;
            o.steps.clear();
            o.start = std::array::from_fn(|i| o.target[i]);
            o.bright0 = o.target[NEEDLE];
            o.play = Some(Play::rest(std::array::from_fn(|i| o.target[i].unwrap_or(f64::NAN)), 0));
            (o, vec![Action::bare(old::EASY_START)])
        }
        Run::Running if !o.finishing => {
            o.run = Run::Stopping;
            (o, vec![Action::bare(old::EASY_STOP)])
        }
        _ => (o, vec![]),
    }
}

fn to_idle(o: &mut One) {
    (o.run, o.finishing, o.bar, o.check) = (Run::Idle, false, Bar::default(), None);
    o.play.get_or_insert(Play::rest([f64::NAN; FIT_BARS], 0));
}

fn reply(mut o: One, path: &str, body: &Py, now: Instant) -> (One, Vec<Action>) {
    let error = old::easy_refusal(body);
    let undo_flag = |o: &mut One| {
        if let Py::Bool(u) = body.at("undo") {
            o.undo = *u;
        }
    };
    match path {
        old::EASY_CHECK => {
            o.check_out = false;
            o.check_at = Some(now);
            if o.lock == Lock::Checking {
                o.lock = Lock::Free;
            }
            match error {
                Some(_) => o.check = None,
                None => {
                    o.check = Some(check_of(body));
                    undo_flag(&mut o);
                }
            }
        }
        old::EASY_STATE => {
            o.state_out = false;
            o.state_at = Some(now);
            if let Some(text) = error {
                if o.run == Run::Idle {
                    if !o.state_seen {
                        o.blocked = true;
                        o.check = None;
                        o.err = text;
                    }
                } else {
                    o.poll_fails += 1;
                    if o.poll_fails >= old::POLL_FAILS {
                        to_idle(&mut o);
                        o.steps.truncate(o.play.map_or(0, |p| p.started));
                        o.err = text;
                    }
                }
                return (o, vec![]);
            }
            o.state_seen = true;
            o.poll_fails = 0;
            undo_flag(&mut o);
            let n = |k: &str| body.at(k).finite_num().filter(|v| *v >= 0.0).map_or(0, |v| v as usize);
            let running = matches!(body.at("running"), Py::Bool(true));
            let take_steps = |o: &mut One| {
                o.steps = steps_of(body);
                for (i, s) in start_of(body).into_iter().enumerate() {
                    if s.is_some() {
                        o.start[i] = s;
                    }
                }
                if let Some(p) = &mut o.play
                    && p.started == 0
                    && p.at.is_none()
                {
                    *p = Play::rest(std::array::from_fn(|i| o.start[i].unwrap_or(p.to[i])), 0);
                }
            };
            match (running, o.run) {
                (_, Run::Starting) => {}
                (true, was) => {
                    if was == Run::Idle {
                        (o.run, o.bar) = (Run::Running, Bar::default());
                        o.err.clear();
                        o.local.clear();
                        o.glides.retain(|g| g.slot == NEEDLE);
                        o.start = start_of(body);
                        o.bright0 = None;
                        let steps = steps_of(body);
                        let at = steps.last().map_or(std::array::from_fn(|i| o.start[i].or(o.target[i]).unwrap_or(f64::NAN)), |s| s.v);
                        o.play = Some(Play::rest(at, steps.len()));
                        o.steps = steps;
                    } else {
                        take_steps(&mut o);
                    }
                    o.finishing = body.at("phase").as_str() == Some("finish");
                    o.bar = old::frac_next(o.bar, n("done"), n("total"));
                }
                (false, was @ (Run::Running | Run::Stopping)) => {
                    take_steps(&mut o);
                    if was == Run::Stopping {
                        o.steps.truncate(o.play.map_or(0, |p| p.started));
                    }
                    to_idle(&mut o);
                    o.check_at = None;
                    o.err = old::end_error(body);
                }
                (false, Run::Idle) => {}
            }
        }
        old::EASY_START => {
            if o.run == Run::Starting {
                match error {
                    Some(text) => {
                        (o.run, o.play, o.start, o.bright0) = (Run::Idle, None, [None; FIT_BARS], None);
                        o.err = text;
                    }
                    None => (o.run, o.finishing, o.bar, o.state_at, o.poll_fails) = (Run::Running, false, Bar::default(), None, 0),
                }
            }
        }
        old::EASY_STOP => {
            if error.is_some() && o.run == Run::Stopping {
                o.run = Run::Running;
            }
        }
        old::EASY_UNDO | REVERT => {
            if path == REVERT {
                o.revert_out = false;
            } else {
                o.undo_out = false;
            }
            match error {
                Some(text) => {
                    o.err = text;
                    o.lock = Lock::Free;
                }
                None => {
                    undo_flag(&mut o);
                    o.local.clear();
                    o.unsaved = false;
                    o.refetch = true;
                    o.lock = Lock::Replied;
                    (o.check_at, o.check, o.hand_at, o.settled_at) = (None, None, Some(now), None);
                }
            }
        }
        SAVE => {
            o.save_out = false;
            let close = std::mem::take(&mut o.close_after_save);
            match error {
                Some(text) => {
                    o.err = text;
                    o.close_failed = close;
                }
                None => {
                    if close {
                        return (One::default(), vec![]);
                    }
                    o.close_failed = false;
                    undo_flag(&mut o);
                    o.unsaved = false;
                    o.refetch = true;
                }
            }
        }
        SET => {
            o.sets_out = o.sets_out.saturating_sub(1);
            o.set_at = Some(now);
            (o.refetch, o.settled_at) = (true, None);
        }
        _ => {}
    }
    (o, vec![])
}

#[cfg(test)]
#[path = "tuning_one_model_tests.rs"]
pub(crate) mod tests;
