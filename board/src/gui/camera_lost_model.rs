//! 카메라 끊김 창의 상태와 규칙.
//! 입력: 카메라의 끊긴 단계와 시각. 출력: 창을 띄울지, 보일 줄과 막대.

use super::motion;
use crate::camera::LossStep;
use crate::store::Py;
use std::time::{Duration, Instant};

pub const SHOW_MS: u64 = 1500;
pub const START_MS: u64 = 3000;
pub const ABSENT_MS: u64 = 3000;
pub const CLOSE_MS: u64 = 60_000;
pub const STEADY_MS: u64 = 3000;
pub const BACK_MS: u64 = 1100;
pub const CANNOT_MS: u64 = 20_000;
pub const USUAL_S: f64 = 25.0;
pub const USUAL_AT: f64 = 0.90;

pub const TITLE_WAIT: &str = "카메라 연결 중";
pub const TITLE_HAND: &str = "카메라 연결 안 됨";
pub const TITLE_BACK: &str = "연결됨";
pub const LINE_AGAIN: &str = "자동으로 다시 연결하는 중입니다";
pub const LINE_START: &str = "자동으로 연결하는 중입니다";
pub const LINE_REPLUG: &str = "카메라 선을 뽑았다 다시 꽂으세요";
pub const LINE_STOPPED: &str = "프로그램을 다시 켜세요";
pub const ROW_NAMES: [&str; 3] = ["카메라 확인", "카메라 다시 켜기", "화면 기다리기"];
pub const CLOSE_TEXT: &str = "닫기 (Esc)";

pub fn seconds_text(s: u64) -> String {
    format!("{s}초")
}

pub fn usual_text() -> String {
    format!("보통 {USUAL_S:.0}초")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub step: LossStep,
    pub down_ms: u64,
    pub dark_ms: u64,
    pub requests: u32,
    pub start: bool,
    pub revive: bool,
    pub k: u64,
}

pub fn read(st: &Py) -> Option<Seen> {
    let l = st.at("camera_loss");
    let num = |k: &str| match l.at(k) {
        Py::Int(v) => u64::try_from(*v).ok(),
        _ => None,
    };
    let flag = |k: &str| match l.at(k) {
        Py::Bool(b) => Some(*b),
        _ => None,
    };
    Some(Seen {
        step: LossStep::parse(l.at("step").as_str()?)?,
        down_ms: num("down_ms")?,
        dark_ms: num("dark_ms")?,
        requests: num("requests")?.try_into().ok()?,
        start: flag("start")?,
        revive: flag("revive")?,
        k: num("k")?,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cover {
    pub other_tab: bool,
    pub holding: bool,
    pub capturing: bool,
    pub after_capture: bool,
    pub busy: bool,
    pub ask: bool,
    pub photo: bool,
    pub drawer: bool,
    pub register: bool,
    pub register_easy: bool,
    pub tuning: bool,
    pub doctor: bool,
    pub debug: bool,
    pub popup: bool,
}

impl Cover {
    pub fn clear(&self) -> bool {
        *self == Cover::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Row {
    #[default]
    Wait,
    Run,
    Done,
    Warn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Head {
    None,
    Tick,
    Warn,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub name: &'static str,
    pub row: Row,
    pub check: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub at: f64,
    pub back: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub title: &'static str,
    pub line: String,
    pub strong: bool,
    pub head: Head,
    pub head_check: f64,
    pub rows: Vec<Line>,
    pub seconds: Option<u64>,
    pub bar: Option<Bar>,
    pub close: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Off,
    Up,
    Back(Instant),
    Leaving(Instant),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    pub phase: Phase,
    pub seen: Option<Seen>,
    lost: bool,
    ok_at: Option<Instant>,
    trouble_at: Option<Instant>,
    lost_at: Option<Instant>,
    dark_at: Option<Instant>,
    show: LossStep,
    step_at: Option<Instant>,
    absent_at: Option<Instant>,
    rows: [Row; 3],
    changed: [Option<Instant>; 3],
    up_at: Option<Instant>,
    back: Option<Instant>,
    bar: Option<f64>,
    bar_at: Option<Instant>,
    closed: bool,
    clear: bool,
}

impl Default for Model {
    fn default() -> Model {
        Model {
            phase: Phase::Off,
            seen: None,
            lost: false,
            ok_at: None,
            trouble_at: None,
            lost_at: None,
            dark_at: None,
            show: LossStep::Check,
            step_at: None,
            absent_at: None,
            rows: [Row::Wait; 3],
            changed: [None; 3],
            up_at: None,
            back: None,
            bar: None,
            bar_at: None,
            closed: false,
            clear: false,
        }
    }
}

fn since(from: Option<Instant>, now: Instant) -> Duration {
    from.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
}

fn passed(from: Option<Instant>, now: Instant, ms: u64) -> bool {
    since(from, now) >= Duration::from_millis(ms)
}

fn show_after(m: &Model) -> Duration {
    Duration::from_millis(match m.seen {
        Some(Seen { step: LossStep::Stopped, .. }) => 0,
        Some(Seen { start: true, .. }) => START_MS,
        _ => SHOW_MS,
    })
}

fn long(m: &Model, now: Instant) -> bool {
    passed(m.trouble_at, now, CLOSE_MS)
}

fn amber(m: &Model, now: Instant) -> bool {
    let Some(s) = m.seen else { return false };
    match m.show {
        LossStep::Stopped | LossStep::Replug | LossStep::Absent => true,
        LossStep::Check => passed(m.lost_at, now, if s.revive { CLOSE_MS } else { CANNOT_MS }),
        LossStep::Restart | LossStep::Picture => !s.revive && passed(m.step_at, now, CANNOT_MS),
    }
}

fn rows_of(m: &Model, now: Instant) -> [Row; 3] {
    use Row::{Done, Run, Wait, Warn};
    let restarted = if m.seen.is_some_and(|s| s.requests > 0) { Done } else { Wait };
    if m.back.is_some() {
        return [Done, restarted, Done];
    }
    match (m.show, amber(m, now)) {
        (LossStep::Check, false) => [Run, Wait, Wait],
        (LossStep::Restart, false) => [Done, Run, Wait],
        (LossStep::Picture, false) => [Done, restarted, Run],
        (LossStep::Picture, true) => [Done, restarted, Warn],
        (LossStep::Replug | LossStep::Restart, _) => [Done, Warn, Wait],
        (LossStep::Check | LossStep::Absent | LossStep::Stopped, _) => [Warn, Wait, Wait],
    }
}

fn two_rows(m: &Model) -> bool {
    m.seen.is_some_and(|s| !s.revive && s.requests == 0) && !matches!(m.show, LossStep::Replug | LossStep::Stopped)
}

fn bar_goal(m: &Model, now: Instant) -> Option<f64> {
    if m.back.is_some() {
        return Some(1.0);
    }
    let usual = m.seen.is_some_and(|s| s.revive && (!s.start || s.requests > 0));
    (usual && !amber(m, now) && !long(m, now)).then(|| motion::bar_goal(since(m.lost_at, now).as_secs_f64(), USUAL_S, USUAL_AT))
}

fn track(m: Model, s: Seen, now: Instant) -> Model {
    let ago = |ms: u64| now.checked_sub(Duration::from_millis(ms)).unwrap_or(now);
    let (lost_at, dark_at) = (ago(s.down_ms), ago(s.dark_ms));
    let fresh = m.ok_at.is_some() || m.seen.is_none_or(|p| p.k != s.k);
    let mut m = if fresh {
        let steady = m.ok_at.is_some_and(|t| dark_at.saturating_duration_since(t) >= Duration::from_millis(STEADY_MS));
        let (trouble_at, closed) = if steady { (None, false) } else { (m.trouble_at, m.closed) };
        Model {
            trouble_at: Some(trouble_at.unwrap_or(lost_at)),
            closed,
            lost_at: Some(lost_at),
            dark_at: Some(dark_at),
            step_at: Some(now),
            phase: m.phase,
            up_at: m.up_at,
            back: m.back,
            clear: m.clear,
            ..Model::default()
        }
    } else {
        Model { lost_at: m.lost_at.min(Some(lost_at)), dark_at: m.dark_at.min(Some(dark_at)), trouble_at: m.trouble_at.min(Some(lost_at)), ..m }
    };
    m.absent_at = (s.step == LossStep::Absent).then(|| m.absent_at.unwrap_or(now));
    let show = match s.step {
        LossStep::Absent if !passed(m.absent_at, now, ABSENT_MS) => m.show,
        step => step,
    };
    if show != m.show {
        m.show = show;
        m.step_at = Some(now);
    }
    Model { seen: Some(s), lost: true, ..m }
}

pub fn step(m: Model, st: &Py, clear: bool, now: Instant) -> Model {
    let ok = matches!(st.at("camera_ok"), Py::Bool(true));
    let was_shown = blocks(&m);
    let m = Model { clear, ..m };
    let mut m = match read(st).filter(|_| !ok) {
        Some(s) => track(m, s, now),
        None if ok => Model { lost: false, ok_at: m.ok_at.or(Some(now)), absent_at: None, ..m },
        None => Model { lost: false, ..m },
    };
    let up = |m: Model, up_at: Instant| Model { phase: Phase::Up, up_at: Some(up_at), back: None, ..m };
    m = match m.phase {
        _ if !clear => Model { phase: Phase::Off, back: None, ..m },
        Phase::Off if m.lost && !m.closed && since(m.dark_at, now) >= show_after(&m) => up(m, now),
        Phase::Up if ok => Model { phase: Phase::Back(now), back: Some(now), ..m },
        Phase::Up if !m.lost => Model { phase: Phase::Leaving(now), ..m },
        Phase::Back(_) if m.lost => Model { phase: Phase::Up, back: None, ..m },
        Phase::Back(t) if passed(Some(t), now, BACK_MS) => Model { phase: Phase::Leaving(now), ..m },
        Phase::Leaving(_) if m.lost && !m.closed => {
            let seen_for = Duration::from_secs_f64(opacity(&m, now) * motion::FADE_MS / 1000.0);
            up(m, now.checked_sub(seen_for).unwrap_or(now))
        }
        Phase::Leaving(t) if motion::fade(motion::ms_since(t, now)) >= 1.0 => Model { phase: Phase::Off, back: None, ..m },
        _ => m,
    };
    let rows = rows_of(&m, now);
    let drawn = was_shown && blocks(&m);
    for (i, row) in rows.iter().enumerate() {
        m.changed[i] = match (row, m.rows[i]) {
            (Row::Done, Row::Done) => m.changed[i],
            (Row::Done, _) => drawn.then_some(now),
            _ => None,
        };
    }
    m.rows = rows;
    m.bar = bar_goal(&m, now).filter(|_| blocks(&m)).map(|goal| match m.bar {
        Some(shown) => motion::bar(shown, goal, since(m.bar_at, now).as_secs_f64()),
        None if m.back.is_some() => 0.0,
        None => goal,
    });
    m.bar_at = Some(now);
    m
}

pub fn card(m: &Model, now: Instant, name: Option<&str>) -> Card {
    let two = two_rows(m);
    let drawn = |at: Option<Instant>| at.map_or(1.0, |t| motion::check(motion::ms_since(t, now)));
    let rows = rows_of(m, now);
    let lines = (0..3).filter(|i| !(two && *i == 1)).map(|i| Line { name: ROW_NAMES[i], row: rows[i], check: drawn(m.changed[i]) }).collect();
    let bar = m.bar.map(|at| Bar { at, back: m.back.is_some() });
    let base = Card { title: TITLE_BACK, line: name.unwrap_or("").to_string(), strong: false, head: Head::Tick, head_check: drawn(m.back), rows: lines, seconds: None, bar, close: false };
    if m.back.is_some() {
        return base;
    }
    if amber(m, now) {
        let line = if m.show == LossStep::Stopped { LINE_STOPPED } else { LINE_REPLUG };
        return Card { title: TITLE_HAND, line: line.into(), strong: true, head: Head::Warn, close: true, ..base };
    }
    let line = if m.seen.is_some_and(|s| s.start) { LINE_START } else { LINE_AGAIN };
    Card { title: TITLE_WAIT, line: line.into(), head: Head::None, seconds: Some(since(m.lost_at, now).as_secs()), close: long(m, now), ..base }
}

pub fn close(m: Model, now: Instant) -> Model {
    if m.phase == Phase::Up && card(&m, now, None).close { Model { phase: Phase::Leaving(now), closed: true, ..m } } else { m }
}

pub fn blocks(m: &Model) -> bool {
    m.phase != Phase::Off
}

pub fn opacity(m: &Model, now: Instant) -> f64 {
    let shown = |at: Instant| motion::fade(m.up_at.map_or(motion::FADE_MS, |t| motion::ms_since(t, at)));
    match m.phase {
        Phase::Off => 0.0,
        Phase::Up | Phase::Back(_) => shown(now),
        Phase::Leaving(t) => shown(t) * (1.0 - motion::fade(motion::ms_since(t, now))),
    }
}

pub fn wake(m: &Model, now: Instant) -> Option<Duration> {
    match m.phase {
        Phase::Off => (m.lost && m.clear && !m.closed).then(|| show_after(m).saturating_sub(since(m.dark_at, now))),
        Phase::Back(_) | Phase::Leaving(_) => Some(motion::FRAME),
        Phase::Up => {
            let checking = m.changed.iter().flatten().any(|t| motion::ms_since(*t, now) < motion::CHECK_MS);
            if !amber(m, now) || opacity(m, now) < 1.0 || checking {
                return Some(motion::FRAME);
            }
            m.absent_at.filter(|_| m.show != LossStep::Absent).map(|t| Duration::from_millis(ABSENT_MS).saturating_sub(since(Some(t), now)))
        }
    }
}

#[cfg(test)]
#[path = "camera_lost_model_tests.rs"]
mod tests;
