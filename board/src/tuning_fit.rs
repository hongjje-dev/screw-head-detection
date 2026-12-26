//! 자동 튜닝: 노출과 게인을 목표 밝기에 맞추고, 검사 결과가 나아졌을 때만 바꾼다.
//! 입력: 카메라의 지금 값과 Rig(카메라와 검사를 대신하는 트레잇). 출력: 진행 상태(Progress)와 사건 기록.
//! 1) 지금 값으로 사진 몇 장을 검사해 기준으로 삼는다.
//! 2) 밝기를 측정하고, 정해진 노출 단계와 로그 밝기 비로 셈한 게인을 걸기를 목표까지 되풀이한다.
//! 3) 그 값으로 다시 검사한다.
//! 4) 하얗게 포화된 곳이 많으면 목표를 낮춰 한 번 더 한다.
//! 5) 못 찾은 나사, 읽은 선, 빛 반사의 순서로 앞과 비교한다. 같은 면일 때만 바꾼다.
//! 6) 나아지지 않았거나 실패하면 앞 값으로 돌린다.
//! 저장하는 방식 말고 시험만 하는 방식과 측정만 하는 방식도 있다.

use crate::cv::Image;
use crate::tuning::{FVal, Reading, Tuning};
use crate::tuning_search::{self as ts, Axis, Combo};
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::sync::Arc;
use std::time::Instant;

pub const TARGET: f64 = 100.0;
pub const TARGET_DARK: f64 = 85.0;
pub const TOLERANCE: f64 = 6.0;
pub const GAMMA: f64 = 0.8;
pub const EXPOSURES_US: [f64; 3] = [8333.0, 16667.0, 33333.0];
pub const EXPOSURE_START_US: f64 = 16667.0;
pub const GAIN_START_DB: f64 = 6.0;
pub const GAIN_SOFT_DB: f64 = 12.0;
pub const GAIN_HARD_DB: f64 = 18.0;
pub const STEP_MAX_DB: f64 = 12.0;
pub const ROUNDS: usize = 5;
pub const DISCARD: usize = 2;
pub const BRIGHT_TAKE: usize = 3;
pub const CHECK_TAKE: usize = 3;
pub const GLARE_OK: f64 = 1.0;
pub const GLARE_MAX: f64 = 3.0;
pub const BAND: (f64, f64) = (80.0, 120.0);

pub const RUNNING_TEXT: &str = "자동 튜닝 중입니다. 끝나거나 멈춘 뒤에 다시 해 주세요";
pub const NO_UNDO_TEXT: &str = "되돌릴 앞 값이 없습니다";

pub fn gain_step_db(measured: f64, target: f64, gamma: f64) -> f64 {
    if !measured.is_finite() || !target.is_finite() || target <= 0.0 {
        return 0.0;
    }
    if measured <= 0.0 {
        return STEP_MAX_DB;
    }
    let g = if gamma.is_finite() && gamma > 0.05 { gamma } else { 1.0 };
    (20.0 / g * (target / measured).log10()).clamp(-STEP_MAX_DB, STEP_MAX_DB)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    pub exposures: Vec<f64>,
    pub gain: Axis,
    pub gain_soft: f64,
    pub gamma: f64,
}

pub fn limits(readings: &[Reading]) -> Result<Limits, String> {
    let find = |k: &str| readings.iter().find(|r| r.key == k);
    let (Some(ea), Some(ga), Some(ma)) = (ts::axis_of(find("ExposureTime")), ts::axis_of(find("Gain")), ts::axis_of(find("Gamma"))) else {
        return Err("카메라에서 노출, 게인, 감마의 범위를 읽지 못해 자동 튜닝을 할 수 없습니다".into());
    };
    let mut exposures = ts::axis_values(&EXPOSURES_US, &ea);
    exposures.sort_by(f64::total_cmp);
    let gain = Axis { lo: ga.lo, hi: ga.hi.min(GAIN_HARD_DB).max(ga.lo), inc: ga.inc };
    let (Some(gain_soft), Some(gamma)) = (ts::snap(GAIN_SOFT_DB, &gain), ts::snap(GAMMA, &ma)) else {
        return Err("카메라의 게인이나 감마의 범위가 수가 아니라 자동 튜닝을 할 수 없습니다".into());
    };
    if exposures.is_empty() {
        return Err("걸어 볼 노출이 없습니다 (카메라의 범위가 비었습니다)".into());
    }
    Ok(Limits { exposures, gain, gain_soft, gamma })
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9_f64.max(1e-6 * a.abs().max(b.abs()))
}

fn rung(lim: &Limits, e: f64) -> usize {
    (0..lim.exposures.len()).min_by(|&i, &j| (lim.exposures[i] - e).abs().total_cmp(&(lim.exposures[j] - e).abs())).unwrap_or(0)
}

fn snap_gain(lim: &Limits, g: f64) -> f64 {
    ts::snap(g, &lim.gain).unwrap_or(lim.gain.lo)
}

pub fn start_combo(before: &Tuning, lim: &Limits) -> Combo {
    let exposure_us = lim.exposures[rung(lim, EXPOSURE_START_US)];
    let was = match (before.num("ExposureTime"), before.num("Gain")) {
        (Some(e), Some(g)) if e.is_finite() && e > 0.0 && g.is_finite() => g + 20.0 * (e / exposure_us).log10(),
        _ => GAIN_START_DB,
    };
    let gain_db = snap_gain(lim, was.clamp(lim.gain.lo, lim.gain_soft.max(lim.gain.lo)));
    Combo { exposure_us, gain_db, gamma: lim.gamma }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Hold,
    Set(Combo),
    Stuck,
}

pub fn next_move(cur: &Combo, measured: f64, target: f64, lim: &Limits) -> Move {
    if measured.is_finite() && (measured - target).abs() <= TOLERANCE {
        return Move::Hold;
    }
    let want = cur.gain_db + gain_step_db(measured, target, cur.gamma);
    let i = rung(lim, cur.exposure_us);
    let (lo, hi) = (lim.gain.lo, lim.gain.hi);
    let at = |exposure_us: f64, gain_db: f64| Combo { exposure_us, gain_db: snap_gain(lim, gain_db.clamp(lo, hi)), gamma: cur.gamma };
    let next = if want < lo && !same(want, lo) {
        match i.checked_sub(1) {
            Some(j) => at(lim.exposures[j], want + 20.0 * (cur.exposure_us / lim.exposures[j]).log10()),
            None => at(cur.exposure_us, lo),
        }
    } else if want > lim.gain_soft && !same(want, lim.gain_soft) {
        match lim.exposures.get(i + 1) {
            Some(&e) => at(e, want - 20.0 * (e / cur.exposure_us).log10()),
            None => at(cur.exposure_us, want),
        }
    } else {
        at(cur.exposure_us, want)
    };
    if same(next.exposure_us, cur.exposure_us) && same(next.gain_db, cur.gain_db) { Move::Stuck } else { Move::Set(next) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    CheckBefore,
    Fit,
    Check,
    FitDark,
    CheckDark,
    Finish,
    Done,
}

pub fn phase_key(p: Phase) -> &'static str {
    match p {
        Phase::CheckBefore => "check_before",
        Phase::Fit => "fit",
        Phase::Check => "check",
        Phase::FitDark => "fit_dark",
        Phase::CheckDark => "check_dark",
        Phase::Finish => "finish",
        Phase::Done => "done",
    }
}

pub fn steps_total(dark: bool) -> usize {
    CHECK_TAKE + ROUNDS + CHECK_TAKE + if dark { ROUNDS + CHECK_TAKE } else { 0 } + 1
}

pub fn steps_done(phase: Phase, k: usize, dark: bool) -> usize {
    let total = steps_total(dark);
    let (base, len) = match phase {
        Phase::CheckBefore => (0, CHECK_TAKE),
        Phase::Fit => (CHECK_TAKE, ROUNDS),
        Phase::Check => (CHECK_TAKE + ROUNDS, CHECK_TAKE),
        Phase::FitDark => (CHECK_TAKE + ROUNDS + CHECK_TAKE, ROUNDS),
        Phase::CheckDark => (CHECK_TAKE + ROUNDS + CHECK_TAKE + ROUNDS, CHECK_TAKE),
        Phase::Finish => (total - 1, 0),
        Phase::Done => (total, 0),
    };
    (base + k.min(len)).min(total)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub found: usize,
    pub expected: usize,
    pub missing: usize,
    pub read: usize,
    pub unread: usize,
    pub face: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Checked {
    pub frames: usize,
    pub found: usize,
    pub expected: usize,
    pub missing: usize,
    pub read: usize,
    pub unread: usize,
    pub clipped: f64,
    pub brightness: f64,
    pub faces: u64,
}

pub fn face_bit(face: usize) -> u64 {
    if (1..64).contains(&face) { 1u64 << face } else { 1 }
}

pub fn faces_of(faces: u64) -> Vec<usize> {
    (0..64).filter(|i| faces & (1u64 << i) != 0).collect()
}

pub fn same_face(a: &Checked, b: &Checked) -> bool {
    a.faces == b.faces && a.faces.count_ones() == 1
}

pub fn checked(shots: &[(Seen, f64, f64)]) -> Checked {
    let n = shots.len();
    let sum = |f: fn(&Seen) -> usize| shots.iter().map(|(s, _, _)| f(s)).sum::<usize>();
    Checked {
        frames: n,
        found: sum(|s| s.found),
        expected: sum(|s| s.expected),
        missing: sum(|s| s.missing),
        read: sum(|s| s.read),
        unread: sum(|s| s.unread),
        clipped: shots.iter().map(|(_, _, c)| *c).fold(0.0, f64::max),
        brightness: if n == 0 { 0.0 } else { shots.iter().map(|(_, b, _)| *b).sum::<f64>() / n as f64 },
        faces: shots.iter().fold(0, |m, (s, _, _)| m | face_bit(s.face)),
    }
}

pub fn in_band(brightness: f64) -> bool {
    brightness >= BAND.0 && brightness <= BAND.1
}

pub fn needs_dark(c: &Checked) -> bool {
    c.clipped > GLARE_MAX
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cand {
    pub target: f64,
    pub combo: Combo,
    pub reached: bool,
    pub rounds: usize,
    pub checked: Checked,
}

pub fn lacks(a: &Checked, b: &Checked) -> (usize, usize) {
    if a.expected > 0 && b.expected > 0 {
        (a.missing, b.missing)
    } else {
        let most = a.found.max(b.found);
        (most - a.found, most - b.found)
    }
}

fn reads(a: &Checked, b: &Checked) -> (usize, usize) {
    if [a, b].iter().all(|c| c.read + c.unread == c.found) { (a.read, b.read) } else { (0, 0) }
}

pub fn better(a: &Cand, b: &Cand) -> Ordering {
    let (am, bm) = lacks(&a.checked, &b.checked);
    let (ar, br) = reads(&a.checked, &b.checked);
    am.cmp(&bm)
        .then_with(|| br.cmp(&ar))
        .then_with(|| (b.checked.clipped < GLARE_OK).cmp(&(a.checked.clipped < GLARE_OK)))
        .then_with(|| (a.target - TARGET).abs().total_cmp(&(b.target - TARGET).abs()))
}

pub fn best(cands: &[Cand]) -> Option<usize> {
    (0..cands.len()).filter(|&i| cands[i].checked.found > 0).min_by(|&i, &j| better(&cands[i], &cands[j]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Change(usize),
    Keep,
    NoProduct,
}

pub fn decide(before: &Checked, cands: &[Cand]) -> Verdict {
    if before.found == 0 {
        return Verdict::NoProduct;
    }
    let Some(i) = (0..cands.len()).filter(|&i| cands[i].checked.found > 0 && same_face(before, &cands[i].checked)).min_by(|&i, &j| better(&cands[i], &cands[j])) else {
        return Verdict::Keep;
    };
    let c = &cands[i].checked;
    let (cm, bm) = lacks(c, before);
    let fewer_missing = cm < bm;
    let equal_missing = cm == bm;
    let (cr, br) = reads(c, before);
    if fewer_missing || (equal_missing && cr > br) || (equal_missing && cr == br && !in_band(before.brightness) && in_band(c.brightness)) {
        Verdict::Change(i)
    } else {
        Verdict::Keep
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Aim {
    #[default]
    Band,
    Near { temporary: bool },
}

pub const NEARER: f64 = 3.0;

pub fn decide_aim(before: &Checked, cands: &[Cand], aim: Aim) -> Verdict {
    let said = decide(before, cands);
    let (Aim::Near { temporary }, Verdict::Keep) = (aim, said) else {
        return said;
    };
    let Some(i) = (0..cands.len()).filter(|&i| cands[i].checked.found > 0 && same_face(before, &cands[i].checked)).min_by(|&i, &j| better(&cands[i], &cands[j])) else {
        return said;
    };
    let c = &cands[i].checked;
    let (cm, bm) = lacks(c, before);
    let (cr, br) = reads(c, before);
    let nearer = (before.brightness - TARGET).abs() - (c.brightness - TARGET).abs() > NEARER;
    if in_band(c.brightness) && ((cm == bm && cr == br && nearer) || (temporary && cm <= bm)) { Verdict::Change(i) } else { said }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Green,
    Yellow,
    Red,
    Grey,
}

pub fn dot_key(d: Dot) -> &'static str {
    match d {
        Dot::Green => "green",
        Dot::Yellow => "yellow",
        Dot::Red => "red",
        Dot::Grey => "grey",
    }
}

pub fn glare_dot(clipped: f64) -> Dot {
    if !clipped.is_finite() {
        Dot::Grey
    } else if clipped < GLARE_OK {
        Dot::Green
    } else if clipped <= GLARE_MAX {
        Dot::Yellow
    } else {
        Dot::Red
    }
}

pub fn screws_dot(found: usize, missing: usize) -> Dot {
    if found == 0 {
        Dot::Grey
    } else if missing > 0 {
        Dot::Red
    } else {
        Dot::Green
    }
}

pub fn lines_dot(found: usize, read: usize) -> Dot {
    if found == 0 {
        Dot::Grey
    } else if read >= found {
        Dot::Green
    } else if read == 0 {
        Dot::Red
    } else {
        Dot::Yellow
    }
}

pub const GLARE_LABEL: &str = "빛 반사";

pub fn screws_label(found: usize, expected: usize) -> String {
    if expected == 0 { format!("나사 {found}") } else { format!("나사 {found}/{expected}") }
}

pub fn lines_label(found: usize, read: usize) -> String {
    if found == 0 { "선".to_string() } else { format!("선 {read}/{found}") }
}

pub fn tuning_name(month: u32, day: u32, hour: u32, minute: u32) -> String {
    format!("자동 튜닝 {month:02}-{day:02} {hour:02}:{minute:02}")
}

pub fn hand_name(month: u32, day: u32, hour: u32, minute: u32) -> String {
    format!("손 튜닝 {month:02}-{day:02} {hour:02}:{minute:02}")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Changed,
    Kept,
    NoProduct,
    Stopped,
    Failed(String),
}

pub fn outcome_key(o: &Outcome) -> &'static str {
    match o {
        Outcome::Changed => "changed",
        Outcome::Kept => "kept",
        Outcome::NoProduct => "no_product",
        Outcome::Stopped => "stopped",
        Outcome::Failed(_) => "failed",
    }
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub done: usize,
    pub total: usize,
    pub outcome: Option<Outcome>,
    pub before: Option<Checked>,
    pub cands: Vec<Cand>,
    pub chosen: Option<usize>,
    pub name: String,
    pub saved: bool,
    pub restored: Option<Result<(), String>>,
    pub started: Instant,
    pub ended: Option<Instant>,
    pub start: Start,
    pub trail: Vec<(Phase, Combo)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Start {
    pub exposure_us: Option<f64>,
    pub gain_db: Option<f64>,
    pub gamma: Option<f64>,
}

pub fn start_of(before: &Tuning) -> Start {
    Start { exposure_us: before.num("ExposureTime"), gain_db: before.num("Gain"), gamma: before.num("Gamma") }
}

pub const TRAIL_MAX: usize = 2 * (ROUNDS + 1);

impl Progress {
    pub fn new(started: Instant) -> Progress {
        Progress { phase: Phase::CheckBefore, done: 0, total: steps_total(false), outcome: None, before: None, cands: vec![], chosen: None, name: String::new(), saved: false, restored: None, started, ended: None, start: Start::default(), trail: vec![] }
    }
    pub fn running(&self) -> bool {
        self.outcome.is_none()
    }
    pub fn failed(started: Instant, now: Instant, why: &str, restored: Option<Result<(), String>>) -> Progress {
        let mut p = Progress::new(started);
        p.phase = Phase::Done;
        p.done = p.total;
        p.outcome = Some(Outcome::Failed(why.to_string()));
        p.restored = restored;
        p.ended = Some(now);
        p
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Save,
    Trial,
    Dry,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub limits: Limits,
    pub before: Tuning,
    pub start: Combo,
    pub mode: Mode,
    pub aim: Aim,
}

pub fn plan(readings: &[Reading], mode: Mode) -> Result<Plan, String> {
    plan_aim(readings, mode, Aim::Band)
}

pub fn plan_aim(readings: &[Reading], mode: Mode, aim: Aim) -> Result<Plan, String> {
    let limits = limits(readings)?;
    let mut before = Tuning::default();
    for k in ts::BEFORE_KEYS {
        if let Some(v) = readings.iter().find(|r| r.key == k).and_then(Reading::fval) {
            before.set(k, v);
        }
    }
    let start = start_combo(&before, &limits);
    Ok(Plan { limits, before, start, mode, aim })
}

pub trait Rig {
    fn put(&mut self, cmds: &[(String, FVal)]) -> Result<Vec<(String, FVal)>, String>;
    fn frame(&mut self, skip: usize) -> Result<Arc<Image>, String>;
    fn inspect(&mut self, img: &Arc<Image>) -> Result<Seen, String>;
    fn cancelled(&self) -> bool;
    fn commit(&mut self, name: &str, combo: &Combo) -> Result<(), String>;
    fn restore(&mut self) -> Result<(), String>;
}

#[derive(Clone, Debug)]
pub enum Event {
    Start { before: Vec<(String, FVal)>, start: Combo, limits: Limits, mode: Mode },
    Put { phase: Phase, cmds: Vec<(String, FVal)>, written: Result<Vec<(String, FVal)>, String>, ms: f64 },
    Round { phase: Phase, round: usize, target: f64, combo: Combo, frames: Vec<f64>, brightness: f64, clipped: f64, next: Move, ms: f64 },
    Shot { phase: Phase, index: usize, img: Arc<Image>, seen: Seen, brightness: f64, clipped: f64, ms: f64 },
    Set { phase: Phase, combo: Option<Combo>, target: Option<f64>, checked: Checked },
    Dry { start: Combo, next: Move },
    Verdict { verdict: Verdict },
    Finish { outcome: Outcome, name: String, saved: bool, restored: Option<Result<(), String>>, secs: f64 },
}

fn ms_between(a: Instant, b: Instant) -> f64 {
    b.saturating_duration_since(a).as_secs_f64() * 1000.0
}

enum Halt {
    Stopped,
    Failed(String),
}

struct Fitted {
    combo: Combo,
    reached: bool,
    rounds: usize,
}

struct Ctx<'a> {
    plan: &'a Plan,
    rig: &'a mut dyn Rig,
    now: &'a dyn Fn() -> Instant,
    report: &'a mut dyn FnMut(&Progress),
    log: &'a mut dyn FnMut(&Event),
    p: Progress,
    first: bool,
    touched: bool,
    on_cam: Option<Combo>,
    dark: bool,
}

impl Ctx<'_> {
    fn alive(&self) -> Result<(), Halt> {
        if self.rig.cancelled() { Err(Halt::Stopped) } else { Ok(()) }
    }

    fn at(&mut self, phase: Phase, k: usize) {
        self.p.phase = phase;
        self.p.total = steps_total(self.dark);
        self.p.done = steps_done(phase, k, self.dark);
        (self.report)(&self.p);
    }

    fn put(&mut self, phase: Phase, c: &Combo) -> Result<Combo, Halt> {
        self.alive()?;
        let cmds = ts::combo_cmds(c, self.first);
        self.touched = true;
        let t0 = (self.now)();
        let res = self.rig.put(&cmds);
        let ms = ms_between(t0, (self.now)());
        (self.log)(&Event::Put { phase, cmds, written: res.clone(), ms });
        let written = res.map_err(Halt::Failed)?;
        self.first = false;
        let got = ts::actual(c, &written);
        self.on_cam = Some(got);
        if self.p.trail.len() < TRAIL_MAX {
            self.p.trail.push((phase, got));
        }
        (self.report)(&self.p);
        Ok(got)
    }

    fn frame(&mut self, skip: usize) -> Result<Arc<Image>, Halt> {
        self.alive()?;
        self.rig.frame(skip).map_err(Halt::Failed)
    }

    fn bright(&mut self, phase: Phase, target: f64, start: Combo) -> Result<Fitted, Halt> {
        let mut cur = start;
        let mut best: Option<(Combo, f64, bool)> = None;
        let mut rounds = 0;
        let mut last: Option<Combo> = None;
        for round in 0..ROUNDS {
            let t0 = (self.now)();
            cur = self.put(phase, &cur)?;
            if last == Some(cur) {
                break;
            }
            last = Some(cur);
            let mut frames = vec![];
            let mut clipped: f64 = 0.0;
            for i in 0..BRIGHT_TAKE {
                let img = self.frame(if i == 0 { DISCARD } else { 0 })?;
                let (b, c) = ts::look(&img);
                frames.push(b);
                clipped = clipped.max(c);
            }
            let brightness = frames.iter().sum::<f64>() / frames.len() as f64;
            let next = next_move(&cur, brightness, target, &self.plan.limits);
            rounds = round + 1;
            if best.is_none_or(|(_, b, _)| (brightness - target).abs() < (b - target).abs()) {
                best = Some((cur, brightness, next == Move::Hold));
            }
            let ms = ms_between(t0, (self.now)());
            (self.log)(&Event::Round { phase, round, target, combo: cur, frames, brightness, clipped, next, ms });
            self.at(phase, rounds);
            match next {
                Move::Hold | Move::Stuck => break,
                Move::Set(n) => cur = n,
            }
        }
        let (combo, _, reached) = best.unwrap_or((cur, 0.0, false));
        Ok(Fitted { combo, reached, rounds })
    }

    fn check(&mut self, phase: Phase, combo: Option<Combo>, target: Option<f64>) -> Result<(Checked, Option<Combo>), Halt> {
        let mut skip = 0;
        let mut actual = combo;
        if let Some(c) = combo
            && self.on_cam != Some(c)
        {
            actual = Some(self.put(phase, &c)?);
            skip = DISCARD;
        }
        let mut shots = vec![];
        for i in 0..CHECK_TAKE {
            let img = self.frame(if i == 0 { skip } else { 0 })?;
            let (brightness, clipped) = ts::look(&img);
            self.alive()?;
            let t0 = (self.now)();
            let seen = self.rig.inspect(&img).map_err(Halt::Failed)?;
            let ms = ms_between(t0, (self.now)());
            shots.push((seen, brightness, clipped));
            (self.log)(&Event::Shot { phase, index: i, img, seen, brightness, clipped, ms });
            self.at(phase, i + 1);
        }
        let c = checked(&shots);
        (self.log)(&Event::Set { phase, combo: actual, target, checked: c });
        Ok((c, actual))
    }

    fn steps(&mut self) -> Result<Verdict, Halt> {
        self.at(Phase::CheckBefore, 0);
        let (before, _) = self.check(Phase::CheckBefore, None, None)?;
        self.p.before = Some(before);
        if self.plan.mode == Mode::Dry {
            let next = next_move(&self.plan.start, before.brightness, TARGET, &self.plan.limits);
            (self.log)(&Event::Dry { start: self.plan.start, next });
            return Ok(Verdict::Keep);
        }
        self.at(Phase::Fit, 0);
        let fit = self.bright(Phase::Fit, TARGET, self.plan.start)?;
        self.at(Phase::Check, 0);
        let (c, actual) = self.check(Phase::Check, Some(fit.combo), Some(TARGET))?;
        let cand = Cand { target: TARGET, combo: actual.unwrap_or(fit.combo), reached: fit.reached, rounds: fit.rounds, checked: c };
        self.p.cands.push(cand);
        if needs_dark(&c) {
            self.dark = true;
            self.at(Phase::FitDark, 0);
            let start = match next_move(&cand.combo, c.brightness, TARGET_DARK, &self.plan.limits) {
                Move::Set(n) => n,
                Move::Hold | Move::Stuck => cand.combo,
            };
            let fit = self.bright(Phase::FitDark, TARGET_DARK, start)?;
            self.at(Phase::CheckDark, 0);
            let (c, actual) = self.check(Phase::CheckDark, Some(fit.combo), Some(TARGET_DARK))?;
            self.p.cands.push(Cand { target: TARGET_DARK, combo: actual.unwrap_or(fit.combo), reached: fit.reached, rounds: fit.rounds, checked: c });
        }
        let before = self.p.before.unwrap_or_default();
        Ok(decide_aim(&before, &self.p.cands, self.plan.aim))
    }

    fn restore(&mut self) {
        if self.touched {
            self.p.restored = Some(self.rig.restore());
        }
    }
}

pub fn run(plan: &Plan, rig: &mut dyn Rig, now: &dyn Fn() -> Instant, name: &dyn Fn() -> String, report: &mut dyn FnMut(&Progress), log: &mut dyn FnMut(&Event)) -> Progress {
    let started = now();
    let mut c = Ctx { plan, rig, now, report, log, p: Progress::new(started), first: true, touched: false, on_cam: None, dark: false };
    c.p.start = start_of(&plan.before);
    (c.log)(&Event::Start { before: plan.before.values.clone(), start: plan.start, limits: plan.limits.clone(), mode: plan.mode });
    let verdict = c.steps();
    if let Ok(v) = &verdict {
        (c.log)(&Event::Verdict { verdict: *v });
    }
    c.at(Phase::Finish, 0);
    let outcome = match verdict {
        Ok(Verdict::Change(i)) => {
            c.p.chosen = Some(i);
            if plan.mode == Mode::Save {
                if c.rig.cancelled() {
                    c.restore();
                    Outcome::Stopped
                } else {
                    let nm = name();
                    match c.rig.commit(&nm, &c.p.cands[i].combo) {
                        Ok(()) => {
                            c.p.name = nm;
                            c.p.saved = true;
                            Outcome::Changed
                        }
                        Err(_) if c.rig.cancelled() => {
                            c.restore();
                            Outcome::Stopped
                        }
                        Err(e) => {
                            c.restore();
                            Outcome::Failed(format!("바꾼 값을 저장하지 못해 앞 값으로 돌려 두었습니다: {e}"))
                        }
                    }
                }
            } else {
                c.restore();
                Outcome::Changed
            }
        }
        Ok(Verdict::Keep) => {
            c.restore();
            Outcome::Kept
        }
        Ok(Verdict::NoProduct) => {
            c.restore();
            Outcome::NoProduct
        }
        Err(Halt::Stopped) => {
            c.restore();
            Outcome::Stopped
        }
        Err(Halt::Failed(e)) => {
            c.restore();
            Outcome::Failed(e)
        }
    };
    let ended = (c.now)();
    c.p.outcome = Some(outcome.clone());
    c.p.ended = Some(ended);
    (c.log)(&Event::Finish { outcome, name: c.p.name.clone(), saved: c.p.saved, restored: c.p.restored.clone(), secs: ms_between(started, ended) / 1000.0 });
    c.at(Phase::Done, 0);
    c.p
}

fn fval_json(v: &FVal) -> Value {
    match v {
        FVal::Num(x) => json!(x),
        FVal::Text(s) => json!(s),
        FVal::Bool(b) => json!(b),
    }
}

fn pairs_json(v: &[(String, FVal)]) -> Value {
    Value::Array(v.iter().map(|(k, f)| json!([k, fval_json(f)])).collect())
}

pub fn combo_json(c: &Combo) -> Value {
    json!({"exposure_us": c.exposure_us, "gain_db": c.gain_db, "gamma": c.gamma})
}

pub fn seen_json(s: &Seen) -> Value {
    json!({"found": s.found, "expected": s.expected, "missing": s.missing, "read": s.read, "unread": s.unread, "face": s.face})
}

pub fn checked_json(c: &Checked) -> Value {
    json!({"frames": c.frames, "found": c.found, "expected": c.expected, "missing": c.missing, "read": c.read, "unread": c.unread, "clipped": c.clipped, "brightness": c.brightness, "faces": faces_of(c.faces)})
}

fn move_json(m: &Move) -> Value {
    match m {
        Move::Hold => json!({"move": "hold"}),
        Move::Stuck => json!({"move": "stuck"}),
        Move::Set(c) => json!({"move": "set", "to": combo_json(c)}),
    }
}

fn restored_json(r: &Option<Result<(), String>>) -> Value {
    match r {
        None => Value::Null,
        Some(Ok(())) => json!(true),
        Some(Err(e)) => json!({"error": e}),
    }
}

pub fn verdict_key(v: &Verdict) -> &'static str {
    match v {
        Verdict::Change(_) => "change",
        Verdict::Keep => "keep",
        Verdict::NoProduct => "no_product",
    }
}

fn mode_key(m: Mode) -> &'static str {
    match m {
        Mode::Save => "save",
        Mode::Trial => "trial",
        Mode::Dry => "dry",
    }
}

pub fn event_json(e: &Event) -> Value {
    match e {
        Event::Start { before, start, limits, mode } => json!({
            "event": "start", "mode": mode_key(*mode), "before": pairs_json(before), "start": combo_json(start),
            "limits": {"exposures_us": limits.exposures, "gain_lo": limits.gain.lo, "gain_hi": limits.gain.hi, "gain_inc": limits.gain.inc, "gain_soft": limits.gain_soft, "gamma": limits.gamma},
            "target": TARGET, "target_dark": TARGET_DARK, "tolerance": TOLERANCE, "discard": DISCARD, "bright_take": BRIGHT_TAKE, "check_take": CHECK_TAKE,
        }),
        Event::Put { phase, cmds, written, ms } => {
            let (w, err) = match written {
                Ok(w) => (pairs_json(w), Value::Null),
                Err(e) => (Value::Null, json!(e)),
            };
            json!({"event": "put", "phase": phase_key(*phase), "cmds": pairs_json(cmds), "written": w, "error": err, "ms": ms})
        }
        Event::Round { phase, round, target, combo, frames, brightness, clipped, next, ms } => json!({
            "event": "round", "phase": phase_key(*phase), "round": round, "target": target, "values": combo_json(combo),
            "frames": frames, "brightness": brightness, "clipped": clipped, "next": move_json(next), "ms": ms,
        }),
        Event::Shot { phase, index, img, seen, brightness, clipped, ms } => json!({
            "event": "shot", "phase": phase_key(*phase), "index": index, "size": [img.w, img.h], "seen": seen_json(seen), "brightness": brightness, "clipped": clipped, "inspect_ms": ms,
        }),
        Event::Set { phase, combo, target, checked } => json!({
            "event": "set", "phase": phase_key(*phase), "values": combo.as_ref().map(combo_json), "target": target, "checked": checked_json(checked),
        }),
        Event::Dry { start, next } => json!({"event": "dry", "start": combo_json(start), "next": move_json(next)}),
        Event::Verdict { verdict } => json!({"event": "verdict", "verdict": verdict_key(verdict), "candidate": match verdict { Verdict::Change(i) => json!(i), _ => Value::Null }}),
        Event::Finish { outcome, name, saved, restored, secs } => json!({
            "event": "finish", "outcome": outcome_key(outcome), "error": match outcome { Outcome::Failed(e) => json!(e), _ => Value::Null },
            "name": name, "saved": saved, "restored": restored_json(restored), "secs": secs,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuning::Kind;
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    fn rd(key: &str, v: f64, min: f64, max: f64, inc: f64) -> Reading {
        Reading { key: key.into(), kind: Some(Kind::Float), readable: true, writable: true, value: Some(v), min, max, inc, ..Reading::default() }
    }

    fn en(key: &str, v: &str) -> Reading {
        Reading { key: key.into(), kind: Some(Kind::Enum), readable: true, writable: true, text: Some(v.into()), entries: crate::tuning::AUTO_MODES.iter().map(|s| s.to_string()).collect(), ..Reading::default() }
    }

    fn camera() -> Vec<Reading> {
        vec![en("ExposureAuto", "Off"), rd("ExposureTime", 12_000.0, 9.0, 1e7, 0.0), en("GainAuto", "Off"), rd("Gain", 4.0, 0.0, 48.0, 0.0), rd("Gamma", 0.9, 0.0, 3.99998, 0.0)]
    }

    fn lim() -> Limits {
        limits(&camera()).unwrap()
    }

    fn c(e_us: f64, g: f64) -> Combo {
        Combo { exposure_us: e_us, gain_db: g, gamma: 0.8 }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn gain_step_follows_the_ratio_and_the_gamma() {
        assert!(near(gain_step_db(50.0, 100.0, 0.8), 7.526));
        assert!(near(gain_step_db(100.0, 50.0, 0.8), -7.526));
        assert!(near(gain_step_db(50.0, 100.0, 1.0), 6.021));
        assert_eq!(gain_step_db(100.0, 100.0, 0.8), 0.0);
        assert_eq!(gain_step_db(1.0, 100.0, 0.8), STEP_MAX_DB);
        assert_eq!(gain_step_db(255.0, 10.0, 0.8), -STEP_MAX_DB);
        assert_eq!(gain_step_db(0.0, 100.0, 0.8), STEP_MAX_DB);
        assert_eq!(gain_step_db(-3.0, 100.0, 0.8), STEP_MAX_DB);
        assert_eq!(gain_step_db(f64::NAN, 100.0, 0.8), 0.0);
        assert_eq!(gain_step_db(50.0, f64::NAN, 0.8), 0.0);
        assert_eq!(gain_step_db(50.0, 0.0, 0.8), 0.0);
        assert!(near(gain_step_db(50.0, 100.0, 0.0), 6.021));
        assert!(near(gain_step_db(50.0, 100.0, f64::NAN), 6.021));
    }

    #[test]
    fn limits_follow_the_camera_and_the_hard_gain_limit() {
        let l = lim();
        assert_eq!(l.exposures, vec![8333.0, 16667.0, 33333.0]);
        assert_eq!((l.gain.lo, l.gain.hi, l.gain_soft, l.gamma), (0.0, 18.0, 12.0, 0.8), "카메라는 48 dB 까지 받지만 18 dB 에서 막는다");
        let mut rs = camera();
        rs[3].max = 10.0;
        let l = limits(&rs).unwrap();
        assert_eq!((l.gain.hi, l.gain_soft), (10.0, 10.0));
        let mut rs = camera();
        rs[1].min = 10_000.0;
        rs[1].max = 20_000.0;
        assert_eq!(limits(&rs).unwrap().exposures, vec![10_000.0, 16667.0, 20_000.0]);
        rs[1].max = 12_000.0;
        assert_eq!(limits(&rs).unwrap().exposures, vec![10_000.0, 12_000.0]);
        let mut rs = camera();
        rs[4].min = 0.9;
        rs[3].inc = 0.5;
        let l = limits(&rs).unwrap();
        assert_eq!((l.gamma, l.gain.inc), (0.9, 0.5));
        let mut rs = camera();
        rs.retain(|r| r.key != "Gain");
        assert!(limits(&rs).unwrap_err().contains("노출, 게인, 감마"));
        let mut rs = camera();
        rs[1].readable = false;
        assert!(limits(&rs).is_err());
    }

    #[test]
    fn start_keeps_the_light_of_the_values_before() {
        let l = lim();
        let p = plan(&camera(), Mode::Save).unwrap();
        assert_eq!(p.start.exposure_us, 16667.0);
        assert!(near(p.start.gain_db, 1.146), "{}", p.start.gain_db);
        assert_eq!(p.start.gamma, 0.8);
        assert_eq!(p.before.text("ExposureAuto"), Some("Off"));
        assert_eq!((p.before.num("ExposureTime"), p.before.num("Gain"), p.before.num("Gamma")), (Some(12_000.0), Some(4.0), Some(0.9)));
        assert_eq!(p.before.values.len(), 5);
        let mut b = Tuning::default();
        b.set("ExposureTime", FVal::Num(100_000.0));
        b.set("Gain", FVal::Num(30.0));
        assert_eq!(start_combo(&b, &l).gain_db, 12.0);
        b.set("ExposureTime", FVal::Num(100.0));
        b.set("Gain", FVal::Num(0.0));
        assert_eq!(start_combo(&b, &l).gain_db, 0.0);
        assert_eq!(start_combo(&Tuning::default(), &l), c(16667.0, 6.0));
    }

    #[test]
    fn next_move_steps_the_gain_inside_the_range() {
        let l = lim();
        for b in [94.0, 100.0, 106.0] {
            assert_eq!(next_move(&c(16667.0, 6.0), b, TARGET, &l), Move::Hold, "{b}");
        }
        let Move::Set(n) = next_move(&c(16667.0, 6.0), 93.9, TARGET, &l) else { panic!() };
        assert!(n.exposure_us == 16667.0 && near(n.gain_db, 6.683) && n.gamma == 0.8, "{n:?}");
        let Move::Set(n) = next_move(&c(16667.0, 6.0), 150.0, TARGET, &l) else { panic!() };
        assert!(n.exposure_us == 16667.0 && near(n.gain_db, 1.598), "{n:?}");
        let Move::Set(n) = next_move(&c(16667.0, 6.0), 100.0, TARGET_DARK, &l) else { panic!() };
        assert!(near(n.gain_db, 6.0 + 25.0 * (0.85_f64).log10()), "{n:?}");
        let step = Limits { gain: Axis { lo: 0.0, hi: 18.0, inc: 1.0 }, ..l.clone() };
        assert_eq!(next_move(&c(16667.0, 6.0), 150.0, TARGET, &step), Move::Set(c(16667.0, 2.0)));
    }

    #[test]
    fn next_move_changes_the_exposure_at_the_gain_limits() {
        let l = lim();
        let Move::Set(n) = next_move(&c(16667.0, 2.0), 150.0, TARGET, &l) else { panic!() };
        assert!(n.exposure_us == 8333.0 && near(n.gain_db, 2.0 - 4.402 + 6.021), "{n:?}");
        assert_eq!(next_move(&c(8333.0, 2.0), 150.0, TARGET, &l), Move::Set(c(8333.0, 0.0)));
        assert_eq!(next_move(&c(8333.0, 0.0), 150.0, TARGET, &l), Move::Stuck);
        let Move::Set(n) = next_move(&c(16667.0, 10.0), 60.0, TARGET, &l) else { panic!() };
        assert!(n.exposure_us == 33333.0 && near(n.gain_db, 10.0 + 5.546 - 6.021), "{n:?}");
        let Move::Set(n) = next_move(&c(16667.0, 11.0), 91.3, TARGET, &l) else { panic!() };
        assert!(n.exposure_us == 16667.0 && n.gain_db > 11.9 && n.gain_db <= 12.0, "{n:?}");
        let Move::Set(n) = next_move(&c(33333.0, 10.0), 60.0, TARGET, &l) else { panic!() };
        assert!(n.exposure_us == 33333.0 && near(n.gain_db, 15.546), "{n:?}");
        assert_eq!(next_move(&c(33333.0, 15.0), 20.0, TARGET, &l), Move::Set(c(33333.0, 18.0)));
        assert_eq!(next_move(&c(33333.0, 18.0), 20.0, TARGET, &l), Move::Stuck);
        let Move::Set(n) = next_move(&c(16667.0, 6.0), 0.0, TARGET, &l) else { panic!() };
        assert!(n.exposure_us == 33333.0 && near(n.gain_db, 18.0 - 6.021), "{n:?}");
        let one = Limits { exposures: vec![16667.0], ..l.clone() };
        assert_eq!(next_move(&c(16667.0, 2.0), 150.0, TARGET, &one), Move::Set(c(16667.0, 0.0)));
        let Move::Set(n) = next_move(&c(16667.0, 10.0), 60.0, TARGET, &one) else { panic!() };
        assert!(n.exposure_us == 16667.0 && near(n.gain_db, 15.546), "{n:?}");
        assert_eq!(next_move(&c(16667.0, 6.0), f64::NAN, TARGET, &l), Move::Stuck);
    }

    #[test]
    fn steps_count_up_to_the_total() {
        assert_eq!((steps_total(false), steps_total(true)), (12, 20));
        let order = [Phase::CheckBefore, Phase::Fit, Phase::Check, Phase::FitDark, Phase::CheckDark];
        for dark in [false, true] {
            let mut last = 0;
            for ph in order.iter().take(if dark { 5 } else { 3 }) {
                for k in 0..=6 {
                    let d = steps_done(*ph, k, dark);
                    assert!(d >= last && d < steps_total(dark), "{ph:?} {k} {dark}");
                    last = d;
                }
            }
            assert_eq!(steps_done(Phase::Finish, 0, dark), steps_total(dark) - 1);
            assert_eq!(steps_done(Phase::Done, 0, dark), steps_total(dark));
            assert!(last <= steps_done(Phase::Finish, 0, dark));
        }
        assert_eq!(steps_done(Phase::CheckBefore, 2, false), 2);
        assert_eq!(steps_done(Phase::Fit, 2, false), 5);
        assert_eq!(steps_done(Phase::Fit, 9, false), 8, "단계의 걸음 수를 넘지 않는다");
        assert_eq!(steps_done(Phase::Check, 0, false), 8, "밝기 맞추기가 2번에 끝나도 다음 단계는 8 부터");
        assert_eq!(steps_done(Phase::CheckDark, 3, true), 19);
        let keys: Vec<&str> = [Phase::CheckBefore, Phase::Fit, Phase::Check, Phase::FitDark, Phase::CheckDark, Phase::Finish, Phase::Done].into_iter().map(phase_key).collect();
        assert_eq!(keys, ["check_before", "fit", "check", "fit_dark", "check_dark", "finish", "done"]);
    }

    #[test]
    fn dots_follow_the_limits() {
        assert_eq!(glare_dot(0.0), Dot::Green);
        assert_eq!(glare_dot(0.999), Dot::Green);
        assert_eq!(glare_dot(1.0), Dot::Yellow);
        assert_eq!(glare_dot(2.0), Dot::Yellow);
        assert_eq!(glare_dot(3.0), Dot::Yellow);
        assert_eq!(glare_dot(3.001), Dot::Red);
        assert_eq!(glare_dot(100.0), Dot::Red);
        assert_eq!(glare_dot(f64::NAN), Dot::Grey);
        assert_eq!(screws_dot(0, 8), Dot::Grey);
        assert_eq!(screws_dot(0, 0), Dot::Grey);
        assert_eq!(screws_dot(7, 1), Dot::Red);
        assert_eq!(screws_dot(8, 0), Dot::Green);
        assert_eq!(screws_dot(3, 0), Dot::Green, "등록한 나사 수가 없는 면: 못 찾은 것이 없다");
        assert_eq!(lines_dot(0, 0), Dot::Grey);
        assert_eq!(lines_dot(8, 8), Dot::Green);
        assert_eq!(lines_dot(8, 7), Dot::Yellow);
        assert_eq!(lines_dot(8, 1), Dot::Yellow);
        assert_eq!(lines_dot(8, 0), Dot::Red);
        assert_eq!(lines_dot(1, 1), Dot::Green);
        assert_eq!([Dot::Green, Dot::Yellow, Dot::Red, Dot::Grey].map(dot_key), ["green", "yellow", "red", "grey"]);
        assert_eq!(GLARE_LABEL, "빛 반사");
        assert_eq!(screws_label(7, 8), "나사 7/8");
        assert_eq!(screws_label(0, 8), "나사 0/8");
        assert_eq!(screws_label(3, 0), "나사 3");
        assert_eq!(lines_label(8, 7), "선 7/8");
        assert_eq!(lines_label(0, 0), "선");
        assert_eq!(tuning_name(10, 19, 14, 5), "자동 튜닝 10-19 14:05");
        assert_eq!(tuning_name(1, 2, 3, 4), "자동 튜닝 01-02 03:04");
    }

    fn ck(expected: usize, found: usize, read: usize, clipped: f64, brightness: f64) -> Checked {
        let s = Seen { found, expected, missing: expected.saturating_sub(found), read, unread: found - read, face: 0 };
        checked(&[(s, brightness, clipped), (s, brightness, clipped), (s, brightness, clipped)])
    }

    fn cand(target: f64, k: Checked) -> Cand {
        Cand { target, combo: c(16667.0, 6.0), reached: true, rounds: 1, checked: k }
    }

    #[test]
    fn checked_sums_screws_and_takes_the_worst_glare() {
        let a = Seen { found: 4, expected: 4, missing: 0, read: 4, unread: 0, face: 0 };
        let b = Seen { found: 3, expected: 4, missing: 1, read: 2, unread: 1, face: 0 };
        let k = checked(&[(a, 100.0, 0.5), (b, 104.0, 2.5), (a, 96.0, 1.0)]);
        assert_eq!(k, Checked { frames: 3, found: 11, expected: 12, missing: 1, read: 10, unread: 1, clipped: 2.5, brightness: 100.0, faces: 1 });
        assert_eq!(checked(&[]), Checked::default());
        assert!(in_band(80.0) && in_band(120.0) && in_band(100.0));
        assert!(!in_band(79.9) && !in_band(120.1) && !in_band(f64::NAN));
        assert!(!needs_dark(&ck(4, 4, 4, 3.0, 100.0)));
        assert!(needs_dark(&ck(4, 4, 4, 3.01, 100.0)));
    }

    #[test]
    fn decide_changes_only_when_strictly_better() {
        let good = ck(4, 4, 4, 0.2, 100.0);
        assert_eq!(decide(&ck(4, 3, 3, 0.2, 100.0), &[cand(TARGET, good)]), Verdict::Change(0));
        assert_eq!(decide(&ck(4, 4, 3, 0.2, 100.0), &[cand(TARGET, good)]), Verdict::Change(0));
        assert_eq!(decide(&ck(4, 4, 4, 0.2, 110.0), &[cand(TARGET, good)]), Verdict::Keep);
        assert_eq!(decide(&ck(4, 4, 4, 0.2, 80.0), &[cand(TARGET, good)]), Verdict::Keep, "꼭 80 은 안");
        assert_eq!(decide(&ck(4, 4, 4, 0.2, 120.0), &[cand(TARGET, good)]), Verdict::Keep, "꼭 120 은 안");
        assert_eq!(decide(&ck(4, 4, 4, 0.2, 140.0), &[cand(TARGET, good)]), Verdict::Change(0));
        assert_eq!(decide(&ck(4, 4, 4, 0.2, 60.0), &[cand(TARGET, good)]), Verdict::Change(0));
        assert_eq!(decide(&ck(4, 4, 4, 0.2, 60.0), &[cand(TARGET, ck(4, 4, 4, 0.2, 70.0))]), Verdict::Keep);
        assert_eq!(decide(&good, &[cand(TARGET, ck(4, 3, 3, 0.2, 100.0))]), Verdict::Keep);
        assert_eq!(decide(&ck(4, 4, 4, 0.2, 150.0), &[cand(TARGET, ck(4, 4, 3, 0.2, 100.0))]), Verdict::Keep);
        assert_eq!(decide(&ck(4, 4, 2, 0.2, 100.0), &[cand(TARGET, ck(4, 3, 3, 0.2, 100.0))]), Verdict::Keep);
    }

    #[test]
    fn decide_and_better_without_lines_use_screws_and_brightness() {
        let off = |expected, found, clipped, brightness| Checked { read: 0, unread: 0, ..ck(expected, found, 0, clipped, brightness) };
        assert_eq!(reads(&ck(4, 4, 3, 0.0, 100.0), &ck(4, 4, 1, 0.0, 100.0)), (9, 3));
        assert_eq!(reads(&off(4, 4, 0.0, 100.0), &ck(4, 4, 1, 0.0, 100.0)), (0, 0));
        assert_eq!(decide(&off(4, 3, 0.2, 100.0), &[cand(TARGET, off(4, 4, 0.2, 100.0))]), Verdict::Change(0));
        assert_eq!(decide(&off(4, 4, 0.2, 100.0), &[cand(TARGET, off(4, 4, 0.2, 100.0))]), Verdict::Keep);
        assert_eq!(decide(&off(4, 4, 0.2, 140.0), &[cand(TARGET, off(4, 4, 0.2, 100.0))]), Verdict::Change(0));
        assert_eq!(decide(&off(4, 4, 0.2, 140.0), &[cand(TARGET, off(4, 3, 0.2, 100.0))]), Verdict::Keep);
        assert_eq!(decide(&off(4, 4, 0.2, 100.0), &[cand(TARGET, ck(4, 4, 4, 0.2, 100.0))]), Verdict::Keep);
        assert_eq!(decide(&ck(4, 4, 4, 0.2, 60.0), &[cand(TARGET, off(4, 4, 0.2, 100.0))]), Verdict::Change(0));
        assert_eq!(best(&[cand(TARGET, off(4, 4, 5.0, 100.0)), cand(TARGET_DARK, off(4, 4, 0.1, 85.0))]), Some(1));
        assert_eq!(best(&[cand(TARGET_DARK, off(4, 4, 0.1, 85.0)), cand(TARGET, off(4, 4, 0.1, 100.0))]), Some(1));
    }

    #[test]
    fn decide_needs_a_candidate_that_found_a_screw() {
        let none = ck(4, 0, 0, 0.0, 100.0);
        assert_eq!(decide(&none, &[cand(TARGET, none)]), Verdict::NoProduct);
        assert_eq!(decide(&ck(0, 0, 0, 0.0, 30.0), &[cand(TARGET, ck(0, 0, 0, 0.0, 100.0))]), Verdict::NoProduct);
        assert_eq!(decide(&none, &[]), Verdict::NoProduct);
        assert_eq!(decide(&ck(4, 4, 4, 0.0, 100.0), &[cand(TARGET, none)]), Verdict::Keep);
        assert_eq!(decide(&none, &[cand(TARGET, ck(4, 4, 4, 0.0, 100.0))]), Verdict::NoProduct);
        assert_eq!(decide(&ck(0, 0, 0, 0.0, 100.0), &[cand(TARGET, ck(0, 3, 3, 0.0, 150.0))]), Verdict::NoProduct);
        assert_eq!(decide(&ck(4, 1, 0, 0.0, 100.0), &[cand(TARGET, none), cand(TARGET_DARK, ck(4, 2, 1, 0.0, 85.0))]), Verdict::Change(1));
        assert_eq!(decide(&ck(0, 3, 1, 0.0, 100.0), &[cand(TARGET, ck(0, 3, 3, 0.0, 100.0))]), Verdict::Change(0));
        assert_eq!(decide(&ck(0, 3, 3, 0.0, 100.0), &[cand(TARGET, ck(0, 3, 3, 0.0, 100.0))]), Verdict::Keep);
        assert_eq!(decide(&ck(0, 3, 3, 0.0, 100.0), &[cand(TARGET, ck(0, 5, 3, 0.0, 100.0))]), Verdict::Change(0), "더 많이 찾았다");
        assert_eq!(decide(&ck(0, 5, 3, 0.0, 100.0), &[cand(TARGET, ck(0, 3, 3, 0.0, 100.0))]), Verdict::Keep, "덜 찾았다");
        assert_eq!(decide(&ck(0, 5, 1, 0.0, 100.0), &[cand(TARGET, ck(0, 3, 3, 0.0, 100.0))]), Verdict::Keep, "선을 더 읽어도 덜 찾았으면 그대로");
        assert_eq!(decide(&ck(0, 5, 3, 0.0, 150.0), &[cand(TARGET, ck(0, 3, 3, 0.0, 100.0))]), Verdict::Keep, "밝기가 밖이어도 덜 찾았으면 그대로");
        assert_eq!(lacks(&ck(0, 5, 3, 0.0, 100.0), &ck(0, 3, 3, 0.0, 100.0)), (0, 6));
        assert_eq!(lacks(&ck(4, 3, 3, 0.0, 100.0), &ck(4, 4, 3, 0.0, 100.0)), (3, 0));
        assert_eq!(lacks(&ck(4, 3, 3, 0.0, 100.0), &ck(0, 4, 3, 0.0, 100.0)), (3, 0));
    }

    #[test]
    fn candidates_are_ordered_by_missing_lines_glare_then_target() {
        let a = cand(TARGET, ck(4, 4, 4, 5.0, 100.0));
        let b = cand(TARGET_DARK, ck(4, 4, 4, 0.5, 85.0));
        assert_eq!(better(&a, &b), Ordering::Greater);
        assert_eq!(best(&[a, b]), Some(1));
        let b2 = cand(TARGET_DARK, ck(4, 4, 4, 1.0, 85.0));
        assert_eq!(best(&[a, b2]), Some(0), "꼭 1% 는 미만이 아니다");
        let a3 = cand(TARGET, ck(4, 4, 4, 0.1, 100.0));
        assert_eq!(best(&[b, a3]), Some(1));
        let a4 = cand(TARGET, ck(4, 4, 4, 5.0, 100.0));
        let b4 = cand(TARGET_DARK, ck(4, 4, 3, 0.0, 85.0));
        assert_eq!(best(&[a4, b4]), Some(0));
        let a5 = cand(TARGET, ck(4, 3, 3, 0.0, 100.0));
        let b5 = cand(TARGET_DARK, ck(4, 4, 2, 0.0, 85.0));
        assert_eq!(best(&[a5, b5]), Some(1));
        let z = cand(TARGET, ck(4, 0, 0, 0.0, 100.0));
        assert_eq!(best(&[z, b5]), Some(1));
        assert_eq!(best(&[z]), None);
        assert_eq!(best(&[]), None);
        assert_eq!(best(&[a3, a3]), Some(0));
    }

    struct Fake {
        now: (f64, f64, f64),
        old: (f64, f64, f64),
        lag: usize,
        before: (f64, f64, f64),
        base: f64,
        gain_max: f64,
        clip: fn(f64) -> f64,
        seen: fn(f64) -> Seen,
        ops: Cell<usize>,
        fail_at: Option<usize>,
        cancel_at: Option<usize>,
        fail_commit: bool,
        stop_in_commit: bool,
        puts: usize,
        frames: usize,
        commits: Vec<(String, Combo)>,
        restores: usize,
        shot_with: Vec<(f64, f64, f64)>,
    }

    fn no_clip(_: f64) -> f64 {
        0.0
    }

    fn reads_by_brightness(b: f64) -> Seen {
        let read = if (70.0..=132.0).contains(&b) {
            4
        } else if (53.0..=146.0).contains(&b) {
            2
        } else {
            0
        };
        Seen { found: 4, expected: 4, missing: 0, read, unread: 4 - read, face: 0 }
    }

    impl Fake {
        fn new(base: f64) -> Fake {
            let b = (12_000.0, 4.0, 0.9);
            Fake { now: b, old: b, lag: 0, before: b, base, gain_max: 48.0, clip: no_clip, seen: reads_by_brightness, ops: Cell::new(0), fail_at: None, cancel_at: None, fail_commit: false, stop_in_commit: false, puts: 0, frames: 0, commits: vec![], restores: 0, shot_with: vec![] }
        }
        fn bright_of(&self, v: (f64, f64, f64)) -> f64 {
            (self.base * (v.0 / 16667.0 * 10f64.powf(v.1 / 20.0)).powf(v.2)).min(255.0)
        }
        fn op(&self) -> Result<(), String> {
            let n = self.ops.get();
            self.ops.set(n + 1);
            if self.fail_at == Some(n) { Err(format!("가짜 오류 {n}")) } else { Ok(()) }
        }
        fn image(b: f64, clip: f64) -> Image {
            let n = (clip.round() as usize).min(100);
            let v = if n >= 100 { 255.0 } else { ((b * 100.0 - 255.0 * n as f64) / (100 - n) as f64).round().clamp(0.0, 254.0) };
            let mut bgr = vec![v as u8; 300];
            for px in bgr.chunks_exact_mut(3).take(n) {
                px.copy_from_slice(&[255, 255, 255]);
            }
            Image { w: 10, h: 10, bgr }
        }
    }

    impl Rig for Fake {
        fn put(&mut self, cmds: &[(String, FVal)]) -> Result<Vec<(String, FVal)>, String> {
            self.op()?;
            self.puts += 1;
            let shown = if self.lag > 0 { self.old } else { self.now };
            let mut out = vec![];
            for (k, v) in cmds {
                let w = match (k.as_str(), v) {
                    ("ExposureTime", FVal::Num(x)) => {
                        self.now.0 = *x;
                        FVal::Num(*x)
                    }
                    ("Gain", FVal::Num(x)) => {
                        self.now.1 = x.clamp(0.0, self.gain_max);
                        FVal::Num(self.now.1)
                    }
                    ("Gamma", FVal::Num(x)) => {
                        self.now.2 = *x;
                        FVal::Num(*x)
                    }
                    _ => v.clone(),
                };
                out.push((k.clone(), w));
            }
            self.old = shown;
            self.lag = 2;
            Ok(out)
        }
        fn frame(&mut self, skip: usize) -> Result<Arc<Image>, String> {
            self.op()?;
            self.frames += 1;
            self.lag = self.lag.saturating_sub(skip);
            let v = if self.lag > 0 { self.old } else { self.now };
            self.lag = self.lag.saturating_sub(1);
            self.shot_with.push(v);
            let b = self.bright_of(v);
            Ok(Arc::new(Fake::image(b, (self.clip)(b))))
        }
        fn inspect(&mut self, img: &Arc<Image>) -> Result<Seen, String> {
            self.op()?;
            Ok((self.seen)(crate::camera::brightness(img).unwrap_or(0.0)))
        }
        fn cancelled(&self) -> bool {
            self.cancel_at.is_some_and(|n| self.ops.get() >= n)
        }
        fn commit(&mut self, name: &str, combo: &Combo) -> Result<(), String> {
            if self.fail_commit {
                return Err("가짜 저장 오류".into());
            }
            if self.stop_in_commit {
                self.now = (combo.exposure_us, combo.gain_db, combo.gamma);
                self.cancel_at = Some(0);
                return Err("멈춤".into());
            }
            self.now = (combo.exposure_us, combo.gain_db, combo.gamma);
            self.commits.push((name.to_string(), *combo));
            Ok(())
        }
        fn restore(&mut self) -> Result<(), String> {
            self.restores += 1;
            self.now = self.before;
            Ok(())
        }
    }

    struct Ran {
        p: Progress,
        events: Vec<Event>,
        reports: Vec<(Phase, usize, usize)>,
    }

    fn go(f: &mut Fake, mode: Mode) -> Ran {
        go_aim(f, mode, Aim::Band)
    }

    fn go_aim(f: &mut Fake, mode: Mode, aim: Aim) -> Ran {
        let plan = plan_aim(&camera(), mode, aim).unwrap();
        let t0 = Instant::now();
        let ticks = Cell::new(0u64);
        let now = || {
            ticks.set(ticks.get() + 1);
            t0 + Duration::from_millis(ticks.get() * 10)
        };
        let events = RefCell::new(vec![]);
        let reports = RefCell::new(vec![]);
        let p = run(&plan, f, &now, &|| tuning_name(10, 19, 14, 5), &mut |p| reports.borrow_mut().push((p.phase, p.done, p.total)), &mut |e| events.borrow_mut().push(e.clone()));
        Ran { p, events: events.into_inner(), reports: reports.into_inner() }
    }

    fn assert_progress(r: &Ran) {
        let mut last = (0, 0);
        for &(_, done, total) in &r.reports {
            assert!(done <= total, "{:?}", r.reports);
            assert!(done >= last.0 || total > last.1, "{:?}", r.reports);
            last = (done, total);
        }
        assert_eq!(r.reports.last().map(|x| (x.0, x.1 == x.2)), Some((Phase::Done, true)));
        assert!(!r.p.running() && r.p.ended.is_some() && r.p.phase == Phase::Done && r.p.done == r.p.total);
    }

    #[test]
    fn a_dark_scene_is_fitted_checked_and_changed() {
        let mut f = Fake::new(57.0);
        let r = go(&mut f, Mode::Save);
        assert_eq!(r.p.outcome, Some(Outcome::Changed));
        assert_progress(&r);
        let before = r.p.before.unwrap();
        assert_eq!((before.frames, before.found, before.expected, before.missing, before.read, before.unread), (3, 12, 12, 0, 6, 6));
        assert!((before.brightness - 64.2).abs() < 1.0, "{before:?}");
        assert_eq!(r.p.cands.len(), 1);
        let cd = r.p.cands[0];
        assert!(cd.reached && cd.target == TARGET && (cd.checked.brightness - TARGET).abs() <= TOLERANCE + 0.5, "{cd:?}");
        assert_eq!((cd.checked.read, cd.checked.missing), (12, 0));
        assert_eq!(cd.combo.exposure_us, 16667.0);
        assert_eq!(cd.combo.gamma, 0.8);
        assert!(cd.combo.gain_db > 4.0 && cd.combo.gain_db <= 8.0, "{cd:?}");
        assert_eq!(f.commits, vec![("자동 튜닝 10-19 14:05".to_string(), cd.combo)]);
        assert_eq!((r.p.chosen, r.p.name.as_str(), r.p.saved, r.p.restored.clone(), f.restores), (Some(0), "자동 튜닝 10-19 14:05", true, None, 0));
        assert_eq!(r.p.total, 12);
        let puts: Vec<&Event> = r.events.iter().filter(|e| matches!(e, Event::Put { .. })).collect();
        let Event::Put { cmds, .. } = puts[0] else { panic!() };
        assert_eq!(cmds.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["ExposureAuto", "GainAuto", "ExposureTime", "Gain", "Gamma"]);
        assert_eq!((cmds[0].1.clone(), cmds[1].1.clone(), cmds[4].1.clone()), (FVal::text("Off"), FVal::text("Off"), FVal::Num(0.8)));
        for e in &puts[1..] {
            let Event::Put { cmds, .. } = e else { panic!() };
            assert_eq!(cmds.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["ExposureTime", "Gain", "Gamma"]);
        }
        assert!(f.shot_with[..3].iter().all(|v| *v == f.before), "{:?}", &f.shot_with[..3]);
        for e in &r.events {
            if let Event::Round { combo, frames, .. } = e {
                let want = f.bright_of((combo.exposure_us, combo.gain_db, combo.gamma));
                assert!(frames.len() == BRIGHT_TAKE && frames.iter().all(|b| (b - want).abs() < 1.0), "{combo:?} {frames:?} {want}");
            }
        }
        let kinds: Vec<String> = r.events.iter().map(|e| event_json(e)["event"].as_str().unwrap().to_string()).collect();
        assert_eq!(kinds.first().map(String::as_str), Some("start"));
        assert_eq!(kinds.last().map(String::as_str), Some("finish"));
        assert_eq!(kinds.iter().filter(|k| *k == "verdict").count(), 1);
        assert_eq!(kinds.iter().filter(|k| *k == "shot").count(), 6);
        assert_eq!(kinds.iter().filter(|k| *k == "set").count(), 2);
    }

    #[test]
    fn equal_results_keep_the_values_before() {
        let mut f = Fake::new(85.0);
        let r = go(&mut f, Mode::Save);
        assert_eq!(r.p.outcome, Some(Outcome::Kept));
        assert_progress(&r);
        assert!(f.commits.is_empty() && !r.p.saved && r.p.name.is_empty() && r.p.chosen.is_none());
        assert_eq!((f.restores, r.p.restored.clone(), f.now), (1, Some(Ok(())), f.before), "앞 값으로 돌려 두었다");
        assert_eq!(r.p.before.unwrap().read, r.p.cands[0].checked.read);
    }

    const NEAR: Aim = Aim::Near { temporary: false };
    const TEMPORARY: Aim = Aim::Near { temporary: true };

    #[test]
    fn aim_band_equals_decide() {
        let mut seen = [0; 3];
        for bf in [0, 3, 4] {
            for cf in [0, 3, 4] {
                for (br, cr) in [(0, 0), (2, 3), (3, 2), (3, 3)] {
                    for (bb, cb) in [(60.0, 100.0), (82.0, 100.0), (100.0, 82.0), (130.0, 70.0)] {
                        let before = ck(4, bf, br.min(bf), 0.2, bb);
                        let cands = [cand(TARGET, ck(4, cf, cr.min(cf), 5.0, cb)), cand(TARGET_DARK, ck(4, cf, cr.min(cf), 0.2, 85.0))];
                        for list in [&cands[..], &cands[..1], &[]] {
                            let d = decide(&before, list);
                            assert_eq!(decide_aim(&before, list, Aim::Band), d);
                            seen[match d {
                                Verdict::Change(_) => 0,
                                Verdict::Keep => 1,
                                Verdict::NoProduct => 2,
                            }] += 1;
                            if d != Verdict::Keep {
                                assert_eq!((decide_aim(&before, list, NEAR), decide_aim(&before, list, TEMPORARY)), (d, d));
                            }
                        }
                    }
                }
            }
        }
        assert!(seen.iter().all(|n| *n > 20), "{seen:?}");
        assert_eq!(Aim::default(), Aim::Band);
        assert_eq!(plan(&camera(), Mode::Save).unwrap(), plan_aim(&camera(), Mode::Save, Aim::Band).unwrap());
    }

    #[test]
    fn aim_near_takes_100_over_82_when_equal() {
        let before = ck(4, 4, 4, 0.2, 82.0);
        let c = [cand(TARGET, ck(4, 4, 4, 0.2, 100.0))];
        assert_eq!(decide(&before, &c), Verdict::Keep);
        assert_eq!(decide_aim(&before, &c, NEAR), Verdict::Change(0));
        assert_eq!(decide_aim(&before, &[cand(TARGET, ck(4, 4, 3, 0.2, 100.0))], NEAR), Verdict::Keep);
        let screws = |b| Checked { read: 0, unread: 0, ..ck(4, 4, 4, 0.2, b) };
        assert_eq!(decide_aim(&screws(82.0), &[cand(TARGET, screws(100.0))], NEAR), Verdict::Change(0));
        let run = |aim| {
            let mut f = Fake::new(73.0);
            f.seen = |_| Seen { found: 4, expected: 4, missing: 0, read: 4, unread: 0, face: 4 };
            let r = go_aim(&mut f, Mode::Save, aim);
            let b = r.p.before.unwrap().brightness;
            assert!((81.0..84.0).contains(&b), "{b}");
            (r.p.outcome, f.commits.len(), f.restores)
        };
        assert_eq!(run(Aim::Band), (Some(Outcome::Kept), 0, 1));
        assert_eq!(run(NEAR), (Some(Outcome::Changed), 1, 0));
    }

    #[test]
    fn aim_near_keeps_97() {
        for (b, c, want) in [(97.0, 100.0, Verdict::Keep), (103.0, 100.0, Verdict::Keep), (96.9, 100.0, Verdict::Change(0)), (100.0, 97.0, Verdict::Keep), (92.0, 106.0, Verdict::Keep), (110.0, 95.0, Verdict::Change(0))] {
            assert_eq!(decide_aim(&ck(4, 4, 4, 0.2, b), &[cand(TARGET, ck(4, 4, 4, 0.2, c))], NEAR), want, "{b} {c}");
        }
    }

    #[test]
    fn aim_near_never_loses_screws() {
        for aim in [NEAR, TEMPORARY] {
            for b in [60.0, 82.0, 100.0, 140.0] {
                let before = ck(4, 4, 2, 0.2, b);
                assert_eq!(decide_aim(&before, &[cand(TARGET, ck(4, 3, 3, 0.2, 100.0))], aim), Verdict::Keep, "{aim:?} {b}");
                let other = Checked { faces: 1 << 2, ..ck(4, 4, 4, 0.2, 100.0) };
                assert_eq!(decide_aim(&before, &[cand(TARGET, other)], aim), Verdict::Keep);
                assert_eq!(decide_aim(&before, &[cand(TARGET, ck(4, 0, 0, 0.2, 100.0))], aim), Verdict::Keep);
            }
        }
    }

    #[test]
    fn aim_temporary_changes_when_read_drops() {
        let before = ck(4, 4, 4, 0.2, 100.0);
        let c = [cand(TARGET, ck(4, 4, 2, 0.2, 99.0))];
        assert_eq!(decide_aim(&before, &c, NEAR), Verdict::Keep);
        assert_eq!(decide_aim(&before, &c, TEMPORARY), Verdict::Change(0));
        assert_eq!(decide_aim(&before, &[cand(TARGET, ck(4, 4, 2, 0.2, 79.0))], TEMPORARY), Verdict::Keep);
        assert_eq!(decide_aim(&before, &[], TEMPORARY), Verdict::Keep);
    }

    #[test]
    fn aim_no_product_wins() {
        for aim in [Aim::Band, NEAR, TEMPORARY] {
            assert_eq!(decide_aim(&ck(4, 0, 0, 0.2, 60.0), &[cand(TARGET, ck(4, 4, 4, 0.2, 100.0))], aim), Verdict::NoProduct);
        }
    }

    #[test]
    fn event_json_unchanged() {
        let lines = |aim| {
            let r = go_aim(&mut Fake::new(57.0), Mode::Save, aim);
            r.events.iter().map(|e| event_json(e).to_string()).collect::<Vec<_>>()
        };
        let band = lines(Aim::Band);
        assert!(band.len() > 10);
        assert_eq!(band, lines(NEAR));
        let start: Value = serde_json::from_str(&band[0]).unwrap();
        let mut keys: Vec<&str> = start.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["before", "bright_take", "check_take", "discard", "event", "limits", "mode", "start", "target", "target_dark", "tolerance"]);
        assert!(band.iter().all(|l| !l.contains("aim") && !l.contains("temporary")));
    }

    #[test]
    fn equal_results_change_when_only_the_values_before_are_outside_the_band() {
        let mut f = Fake::new(114.0);
        let r = go(&mut f, Mode::Save);
        let before = r.p.before.unwrap();
        assert!(before.read == 12 && !in_band(before.brightness), "{before:?}");
        assert_eq!(r.p.outcome, Some(Outcome::Changed));
        assert!(in_band(r.p.cands[0].checked.brightness));
        assert_eq!((f.commits.len(), f.restores), (1, 0));
    }

    #[test]
    fn a_worse_candidate_keeps_the_values_before() {
        let mut f = Fake::new(57.0);
        f.seen = |b| {
            let read = if (60.0..=70.0).contains(&b) { 4 } else { 1 };
            Seen { found: 4, expected: 4, missing: 0, read, unread: 4 - read, face: 0 }
        };
        let r = go(&mut f, Mode::Save);
        assert_eq!(r.p.outcome, Some(Outcome::Kept));
        assert_eq!((r.p.before.unwrap().read, r.p.cands[0].checked.read), (12, 3));
        assert!(f.commits.is_empty());
        assert_eq!((f.restores, f.now), (1, f.before));
    }

    #[test]
    fn no_screw_anywhere_means_no_product() {
        let mut f = Fake::new(57.0);
        f.seen = |_| Seen { found: 0, expected: 4, missing: 4, read: 0, unread: 0, face: 0 };
        let r = go(&mut f, Mode::Save);
        assert_eq!(r.p.outcome, Some(Outcome::NoProduct));
        assert_progress(&r);
        assert!(f.commits.is_empty());
        assert_eq!((f.restores, f.now), (1, f.before));
    }

    #[test]
    fn glare_adds_a_second_candidate_at_the_dark_target() {
        let mut f = Fake::new(57.0);
        f.clip = |b| if b > 95.0 { 5.0 } else { 0.0 };
        let r = go(&mut f, Mode::Save);
        assert_progress(&r);
        assert_eq!(r.p.cands.len(), 2);
        let (a, b) = (r.p.cands[0], r.p.cands[1]);
        assert!(a.target == TARGET && a.checked.clipped > GLARE_MAX, "{a:?}");
        assert!(b.target == TARGET_DARK && b.checked.clipped < GLARE_OK && (b.checked.brightness - TARGET_DARK).abs() <= TOLERANCE + 0.5, "{b:?}");
        assert!(b.combo.gain_db < a.combo.gain_db);
        assert_eq!((a.checked.read, b.checked.read), (12, 12));
        assert_eq!((r.p.outcome.clone(), r.p.chosen), (Some(Outcome::Changed), Some(1)));
        assert_eq!(f.commits, vec![("자동 튜닝 10-19 14:05".to_string(), b.combo)]);
        assert_eq!(r.p.total, 20, "계획한 걸음 수가 늘었다");
        let phases: Vec<Phase> = r.reports.iter().map(|x| x.0).collect();
        for ph in [Phase::CheckBefore, Phase::Fit, Phase::Check, Phase::FitDark, Phase::CheckDark, Phase::Finish, Phase::Done] {
            assert!(phases.contains(&ph), "{ph:?}");
        }
        let mut f = Fake::new(57.0);
        f.clip = |b| if b > 95.0 { 3.0 } else { 0.0 };
        assert_eq!(go(&mut f, Mode::Save).p.cands.len(), 1);
    }

    #[test]
    fn the_first_candidate_wins_when_it_reads_more_lines_than_the_dark_one() {
        let mut f = Fake::new(57.0);
        f.clip = |b| if b > 95.0 { 5.0 } else { 0.0 };
        f.seen = |b| {
            let read = if b > 93.0 { 4 } else { 2 };
            Seen { found: 4, expected: 4, missing: 0, read, unread: 4 - read, face: 0 }
        };
        let r = go(&mut f, Mode::Save);
        assert_eq!(r.p.cands.len(), 2);
        assert_eq!((r.p.outcome.clone(), r.p.chosen), (Some(Outcome::Changed), Some(0)));
        assert_eq!(f.commits[0].1, r.p.cands[0].combo);
        assert_eq!(f.now, (r.p.cands[0].combo.exposure_us, r.p.cands[0].combo.gain_db, 0.8));
    }

    #[test]
    fn a_scene_that_never_reaches_the_target_uses_the_closest_values() {
        let mut f = Fake::new(6.0);
        let r = go(&mut f, Mode::Save);
        assert_progress(&r);
        let cd = r.p.cands[0];
        assert!(!cd.reached && cd.rounds <= ROUNDS, "{cd:?}");
        assert_eq!((cd.combo.exposure_us, cd.combo.gain_db), (33333.0, 18.0), "범위의 끝에서 멈춘다");
        assert!((cd.checked.brightness - 54.8).abs() < 1.0, "{cd:?}");
        assert_eq!((r.p.before.unwrap().read, cd.checked.read), (0, 6));
        assert_eq!(r.p.outcome, Some(Outcome::Changed));
        let last_round = r.events.iter().rev().find_map(|e| if let Event::Round { next, .. } = e { Some(*next) } else { None });
        assert_eq!(last_round, Some(Move::Stuck));
    }

    #[test]
    fn a_bright_scene_goes_to_the_short_exposure() {
        let mut f = Fake::new(150.0);
        let r = go(&mut f, Mode::Save);
        let cd = r.p.cands[0];
        assert_eq!(cd.combo.exposure_us, 8333.0, "{cd:?}");
        assert!(cd.reached && (cd.checked.brightness - TARGET).abs() <= TOLERANCE + 0.5, "{cd:?}");
        assert_eq!(r.p.outcome, Some(Outcome::Changed));
    }

    #[test]
    fn the_camera_gain_limit_is_respected() {
        let mut f = Fake::new(57.0);
        f.gain_max = 1.0;
        let r = go(&mut f, Mode::Save);
        assert_progress(&r);
        assert!(r.p.cands[0].combo.gain_db <= 1.0, "{:?}", r.p.cands[0]);
        assert_eq!(f.puts, 2, "같은 값이 다시 걸리면 더 걸어 보지 않는다");
    }

    fn ops_of(make: fn() -> Fake) -> usize {
        let mut f = make();
        go(&mut f, Mode::Save);
        f.ops.get()
    }

    fn dark_scene() -> Fake {
        Fake::new(57.0)
    }

    fn glare_scene() -> Fake {
        let mut f = Fake::new(57.0);
        f.clip = |b| if b > 95.0 { 5.0 } else { 0.0 };
        f
    }

    #[test]
    fn stopping_at_any_point_restores_and_saves_nothing() {
        for (make, dark) in [(dark_scene as fn() -> Fake, false), (glare_scene, true)] {
            let n = ops_of(make);
            assert!(n > 12, "{n}");
            let mut phases = vec![];
            for at in 0..=n {
                let mut f = make();
                f.cancel_at = Some(at);
                let r = go(&mut f, Mode::Save);
                assert_eq!(r.p.outcome, Some(Outcome::Stopped), "{at}");
                assert_progress(&r);
                assert!(f.commits.is_empty() && !r.p.saved, "{at}");
                assert_eq!(f.now, f.before, "{at}: 앞 값 그대로이거나 돌려 두었다");
                assert_eq!((f.restores, r.p.restored.clone()), if f.puts > 0 { (1, Some(Ok(()))) } else { (0, None) }, "{at}");
                assert_eq!(f.ops.get(), at, "{at}: 멈춘 뒤에는 카메라와 검사를 쓰지 않는다");
                let ph = r.reports[r.reports.len() - 3].0;
                if !phases.contains(&ph) {
                    phases.push(ph);
                }
            }
            assert!(phases.contains(&Phase::CheckBefore) && phases.contains(&Phase::Fit) && phases.contains(&Phase::Check), "{phases:?}");
            if dark {
                assert!(phases.contains(&Phase::FitDark) && phases.contains(&Phase::CheckDark), "{phases:?}");
            }
        }
    }

    #[test]
    fn a_camera_failure_at_any_point_restores_and_saves_nothing() {
        for make in [dark_scene as fn() -> Fake, glare_scene] {
            let n = ops_of(make);
            for at in 0..n {
                let mut f = make();
                f.fail_at = Some(at);
                let r = go(&mut f, Mode::Save);
                assert_eq!(r.p.outcome, Some(Outcome::Failed(format!("가짜 오류 {at}"))), "{at}");
                assert_progress(&r);
                assert!(f.commits.is_empty() && !r.p.saved, "{at}");
                assert_eq!(f.now, f.before, "{at}");
                let tried_put = r.events.iter().any(|e| matches!(e, Event::Put { .. }));
                assert_eq!((f.restores, r.p.restored.clone()), if tried_put { (1, Some(Ok(()))) } else { (0, None) }, "{at}");
                assert_eq!(f.ops.get(), at + 1, "{at}: 실패한 뒤에는 카메라와 검사를 쓰지 않는다");
                let fin = event_json(r.events.last().unwrap());
                assert_eq!((fin["outcome"].as_str(), fin["error"].as_str()), (Some("failed"), Some(format!("가짜 오류 {at}").as_str())));
            }
        }
    }

    #[test]
    fn a_stop_during_the_save_restores_and_saves_nothing() {
        let mut f = Fake::new(57.0);
        f.stop_in_commit = true;
        let r = go(&mut f, Mode::Save);
        assert_eq!(r.p.outcome, Some(Outcome::Stopped));
        assert_eq!((f.restores, r.p.restored.clone(), f.now, r.p.saved), (1, Some(Ok(())), f.before, false));
        assert!(f.commits.is_empty() && r.p.name.is_empty());
        assert_progress(&r);
        let fin = event_json(r.events.last().unwrap());
        assert_eq!((fin["outcome"].as_str(), fin["saved"].as_bool()), (Some("stopped"), Some(false)));
    }

    #[test]
    fn the_candidate_must_see_the_same_face_as_the_values_before() {
        let on = |face: usize, expected: usize, found: usize, read: usize, b: f64| {
            let s = Seen { found, expected, missing: expected.saturating_sub(found), read, unread: found - read, face };
            checked(&[(s, b, 0.2), (s, b, 0.2), (s, b, 0.2)])
        };
        let before = on(1, 5, 4, 4, 100.0);
        assert_eq!(faces_of(before.faces), vec![1]);
        assert_eq!(decide(&before, &[cand(TARGET, on(1, 5, 5, 5, 100.0))]), Verdict::Change(0));
        assert_eq!(decide(&before, &[cand(TARGET, on(2, 3, 3, 3, 100.0))]), Verdict::Keep);
        assert_eq!(decide(&before, &[cand(TARGET, on(2, 3, 3, 3, 100.0)), cand(TARGET_DARK, on(1, 5, 5, 5, 85.0))]), Verdict::Change(1));
        let s1 = Seen { found: 5, expected: 5, missing: 0, read: 5, unread: 0, face: 1 };
        let s2 = Seen { face: 2, ..s1 };
        let mixed = checked(&[(s1, 100.0, 0.2), (s2, 100.0, 0.2), (s1, 100.0, 0.2)]);
        assert_eq!(faces_of(mixed.faces), vec![1, 2]);
        assert!(!same_face(&mixed, &mixed));
        assert_eq!(decide(&before, &[cand(TARGET, mixed)]), Verdict::Keep);
        assert_eq!(decide(&mixed, &[cand(TARGET, on(1, 5, 5, 5, 100.0))]), Verdict::Keep);
        assert_eq!((face_bit(0), face_bit(1), face_bit(63), face_bit(64)), (1, 2, 1 << 63, 1));
        assert_eq!(checked(&[]).faces, 0);
        assert!(!same_face(&checked(&[]), &checked(&[])));
    }

    #[test]
    fn a_failed_save_restores_the_values_before() {
        let mut f = Fake::new(57.0);
        f.fail_commit = true;
        let r = go(&mut f, Mode::Save);
        assert!(matches!(&r.p.outcome, Some(Outcome::Failed(e)) if e.contains("가짜 저장 오류") && e.contains("저장하지 못해")), "{:?}", r.p.outcome);
        assert_eq!((f.restores, r.p.restored.clone(), f.now, r.p.saved), (1, Some(Ok(())), f.before, false));
        assert!(r.p.name.is_empty());
    }

    #[test]
    fn a_trial_decides_but_restores_and_never_saves() {
        let mut f = Fake::new(57.0);
        let r = go(&mut f, Mode::Trial);
        assert_eq!((r.p.outcome.clone(), r.p.chosen, r.p.saved), (Some(Outcome::Changed), Some(0), false));
        assert!(f.commits.is_empty() && r.p.name.is_empty());
        assert_eq!((f.restores, r.p.restored.clone(), f.now), (1, Some(Ok(())), f.before));
        let fin = event_json(r.events.last().unwrap());
        assert_eq!((fin["outcome"].as_str(), fin["saved"].as_bool(), fin["restored"].as_bool()), (Some("changed"), Some(false), Some(true)));
    }

    #[test]
    fn a_dry_run_writes_nothing_to_the_camera() {
        let mut f = Fake::new(57.0);
        let r = go(&mut f, Mode::Dry);
        assert_eq!(r.p.outcome, Some(Outcome::Kept));
        assert_progress(&r);
        assert_eq!((f.puts, f.restores, f.commits.len(), f.frames), (0, 0, 0, 3));
        assert_eq!(r.p.restored, None);
        assert!(r.p.cands.is_empty() && r.p.before.is_some());
        let dry = r.events.iter().find_map(|e| if let Event::Dry { start, next } = e { Some((*start, *next)) } else { None }).unwrap();
        assert_eq!(dry.0.exposure_us, 16667.0);
        assert!(matches!(dry.1, Move::Set(n) if n.gain_db > dry.0.gain_db), "{dry:?}");
        assert!(!r.events.iter().any(|e| matches!(e, Event::Put { .. })));
    }

    #[test]
    fn events_turn_into_json_lines() {
        let mut f = glare_scene();
        let r = go(&mut f, Mode::Save);
        let lines: Vec<Value> = r.events.iter().map(event_json).collect();
        let start = &lines[0];
        assert_eq!(start["mode"], "save");
        assert_eq!(start["before"][1], json!(["ExposureTime", 12000.0]));
        assert_eq!(start["limits"]["exposures_us"], json!([8333.0, 16667.0, 33333.0]));
        assert_eq!((start["limits"]["gain_hi"].as_f64(), start["target"].as_f64()), (Some(18.0), Some(100.0)));
        let put = lines.iter().find(|l| l["event"] == "put").unwrap();
        assert_eq!(put["phase"], "fit");
        assert_eq!(put["cmds"][0], json!(["ExposureAuto", "Off"]));
        assert_eq!(put["written"][2][0], "ExposureTime");
        assert!(put["error"].is_null() && put["ms"].as_f64().unwrap() > 0.0);
        let round = lines.iter().find(|l| l["event"] == "round").unwrap();
        assert_eq!(round["frames"].as_array().map(Vec::len), Some(BRIGHT_TAKE));
        assert!(["hold", "set", "stuck"].contains(&round["next"]["move"].as_str().unwrap()));
        let shot = lines.iter().find(|l| l["event"] == "shot").unwrap();
        assert_eq!((shot["phase"].as_str(), shot["size"].clone(), shot["seen"]["found"].as_u64()), (Some("check_before"), json!([10, 10]), Some(4)));
        let sets: Vec<&Value> = lines.iter().filter(|l| l["event"] == "set").collect();
        assert!(sets[0]["values"].is_null() && sets[0]["target"].is_null(), "앞 값은 걸지 않았다");
        assert_eq!((sets[1]["target"].as_f64(), sets[2]["target"].as_f64()), (Some(100.0), Some(85.0)));
        assert_eq!(sets[1]["checked"]["frames"], 3);
        let verdict = lines.iter().find(|l| l["event"] == "verdict").unwrap();
        assert_eq!((verdict["verdict"].as_str(), verdict["candidate"].as_u64()), (Some("change"), Some(1)));
        let fin = lines.last().unwrap();
        assert_eq!((fin["outcome"].as_str(), fin["name"].as_str(), fin["saved"].as_bool()), (Some("changed"), Some("자동 튜닝 10-19 14:05"), Some(true)));
        assert!(fin["restored"].is_null() && fin["error"].is_null() && fin["secs"].as_f64().unwrap() > 0.0);
        assert_eq!([Outcome::Changed, Outcome::Kept, Outcome::NoProduct, Outcome::Stopped, Outcome::Failed("x".into())].iter().map(outcome_key).collect::<Vec<_>>(), ["changed", "kept", "no_product", "stopped", "failed"]);
        assert_eq!([Verdict::Change(0), Verdict::Keep, Verdict::NoProduct].iter().map(verdict_key).collect::<Vec<_>>(), ["change", "keep", "no_product"]);
        let t = Instant::now();
        let p = Progress::failed(t, t, "오류", Some(Err("못 돌림".into())));
        assert_eq!((p.outcome.clone(), p.done, p.phase, p.running()), (Some(Outcome::Failed("오류".into())), p.total, Phase::Done, false));
    }

    fn go_trail(f: &mut Fake, mode: Mode) -> (Progress, Vec<Event>, Vec<usize>) {
        let plan = plan(&camera(), mode).unwrap();
        let t0 = Instant::now();
        let ticks = Cell::new(0u64);
        let now = || {
            ticks.set(ticks.get() + 1);
            t0 + Duration::from_millis(ticks.get() * 10)
        };
        let events = RefCell::new(vec![]);
        let lens = RefCell::new(vec![]);
        let p = run(&plan, f, &now, &|| tuning_name(10, 19, 14, 5), &mut |p| lens.borrow_mut().push(p.trail.len()), &mut |e| events.borrow_mut().push(e.clone()));
        (p, events.into_inner(), lens.into_inner())
    }

    fn good_puts(events: &[Event]) -> Vec<(Phase, Combo)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Put { phase, written: Ok(w), .. } => Some((*phase, ts::actual(&c(0.0, 0.0), w))),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_trail_has_every_good_write_in_order_and_is_reported_at_once() {
        for make in [dark_scene as fn() -> Fake, glare_scene] {
            let mut f = make();
            let (p, events, lens) = go_trail(&mut f, Mode::Save);
            assert_eq!(p.trail, good_puts(&events), "건 차례 그대로, 카메라가 실제로 건 값");
            assert!(!p.trail.is_empty() && p.trail.len() <= TRAIL_MAX, "{}", p.trail.len());
            assert_eq!(p.trail[0].0, Phase::Fit);
            let mut last = 0;
            for &n in &lens {
                assert!(n == last || n == last + 1, "{lens:?}");
                last = n;
            }
            assert_eq!(last, p.trail.len());
            assert_eq!(p.start, Start { exposure_us: Some(12_000.0), gain_db: Some(4.0), gamma: Some(0.9) });
        }
        assert_eq!(TRAIL_MAX, 12);
        let mut f = glare_scene();
        let (p, _, _) = go_trail(&mut f, Mode::Save);
        assert!(p.trail.iter().any(|(ph, _)| *ph == Phase::FitDark), "{:?}", p.trail);
    }

    #[test]
    fn a_run_gives_two_steps() {
        let mut f = Fake::new(90.0 / 10f64.powf(1.146 / 20.0 * 0.8));
        let (p, _, _) = go_trail(&mut f, Mode::Save);
        assert_eq!(p.outcome, Some(Outcome::Kept));
        assert_eq!(p.trail.len(), 2, "{:?}", p.trail);
        let (a, b) = (p.trail[0].1, p.trail[1].1);
        assert_eq!((p.trail[0].0, p.trail[1].0), (Phase::Fit, Phase::Fit));
        assert!(a.exposure_us == 16667.0 && (a.gain_db - 1.15).abs() < 0.01 && a.gamma == 0.8, "{a:?}");
        assert!(b.exposure_us == 16667.0 && (b.gain_db - 2.29).abs() < 0.06 && b.gamma == 0.8, "{b:?}");
        assert_eq!((f.restores, f.now), (1, f.before));
    }

    #[test]
    fn the_trail_stays_as_written_however_the_run_ends() {
        let n = ops_of(dark_scene);
        for at in 0..n {
            for stop in [true, false] {
                let mut f = dark_scene();
                if stop {
                    f.cancel_at = Some(at);
                } else {
                    f.fail_at = Some(at);
                }
                let (p, events, _) = go_trail(&mut f, Mode::Save);
                assert!(matches!(p.outcome, Some(Outcome::Stopped | Outcome::Failed(_))), "{at} {stop}: {:?}", p.outcome);
                assert_eq!(p.trail, good_puts(&events), "{at} {stop}");
                assert_eq!(p.trail.len(), f.puts, "{at} {stop}: 걸지 못한 것은 줄에 없다");
            }
        }
        let mut f = Fake::new(57.0);
        let (p, _, lens) = go_trail(&mut f, Mode::Dry);
        assert!(p.trail.is_empty() && lens.iter().all(|n| *n == 0) && f.puts == 0);
        assert_eq!(p.start.gain_db, Some(4.0));
        let mut t = Tuning::default();
        t.set("Gain", FVal::Num(3.0));
        assert_eq!(start_of(&t), Start { exposure_us: None, gain_db: Some(3.0), gamma: None });
        assert_eq!(hand_name(10, 20, 9, 5), "손 튜닝 10-20 09:05");
    }
}
