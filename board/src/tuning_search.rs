//! 노출, 게인, 감마의 조합을 차례로 걸어 보고 순위를 매긴다.
//! 입력: 조합 범위와 Rig(카메라와 모델을 대신하는 트레잇). 출력: 순위 목록과 진행 상태.
//! 1) 카메라 범위 안의 조합 목록과 걸릴 시간의 어림을 만든다.
//! 2) 조합마다 값을 걸고 앞의 몇 장을 버린 뒤, 받은 사진에서 나사를 센다.
//! 3) 하얗게 포화된 조합은 버리고 그보다 더 밝은 조합은 해 보지 않는다.
//! 4) 찾은 수, 평균 신뢰도, 장마다 수가 같은지, 짧은 노출, 낮은 게인의 순서로 순위를 정한다.

use crate::cv::Image;
use crate::tuning::{self, FVal, Kind, Reading, Tuning};
use std::cmp::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const EXPOSURES_MS: [f64; 6] = [2.0, 5.0, 10.0, 15.0, 20.0, 33.0];
pub const GAINS_DB: [f64; 4] = [0.0, 3.0, 6.0, 12.0];
pub const GAMMAS: [f64; 3] = [1.0, 0.8, 0.6];
pub const DISCARD: usize = 2;
pub const TAKE: usize = 2;
pub const SCORE_CONF: f64 = 0.5;
pub const CONF_TIE: f64 = 0.01;
pub const CLIP_MAX: f64 = 3.0;
pub const TOP: usize = 10;
pub const MODEL_MS_GUESS: f64 = 280.0;
pub const FPS_GUESS: f64 = 15.0;
pub const OVERHEAD_S: f64 = 0.08;
pub const PUT_WAIT: Duration = Duration::from_secs(4);
pub const FRAME_WAIT: Duration = Duration::from_millis(3500);

pub const BUSY_TEXT: &str = "카메라 자동 찾기 중이라 검사하지 않습니다. 튜닝 화면에서 자동 찾기가 끝나거나 멈춘 뒤에 다시 눌러 주세요";
pub const RUNNING_TEXT: &str = "자동 찾기 중입니다. 끝나거나 멈춘 뒤에 다시 해 주세요";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Combo {
    pub exposure_us: f64,
    pub gain_db: f64,
    pub gamma: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub lo: f64,
    pub hi: f64,
    pub inc: f64,
}

pub fn axis_of(r: Option<&Reading>) -> Option<Axis> {
    let r = r.filter(|r| r.readable && matches!(r.kind, Some(Kind::Int | Kind::Float)))?;
    let (lo, hi) = tuning::safe_range(&r.key, r.min, r.max);
    (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Axis { lo, hi, inc: if r.inc.is_finite() && r.inc > 0.0 { r.inc } else { 0.0 } })
}

pub fn snap(v: f64, a: &Axis) -> Option<f64> {
    let r = Reading { kind: Some(Kind::Float), min: a.lo, max: a.hi, inc: a.inc, ..Reading::default() };
    tuning::clamp_num(v, &r)
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9_f64.max(1e-6 * a.abs().max(b.abs()))
}

pub fn axis_values(wanted: &[f64], a: &Axis) -> Vec<f64> {
    let mut out: Vec<f64> = vec![];
    for v in wanted.iter().filter_map(|v| snap(*v, a)) {
        if !out.iter().any(|o| same(*o, v)) {
            out.push(v);
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub combos: Vec<Combo>,
    pub before: Tuning,
    pub estimate: Duration,
}

pub const BEFORE_KEYS: [&str; 5] = ["ExposureAuto", "ExposureTime", "GainAuto", "Gain", "Gamma"];

pub fn plan(readings: &[Reading], fps: Option<f64>, model_ms: Option<f64>) -> Result<Plan, String> {
    let find = |k: &str| readings.iter().find(|r| r.key == k);
    let (Some(ea), Some(ga), Some(ma)) = (axis_of(find("ExposureTime")), axis_of(find("Gain")), axis_of(find("Gamma"))) else {
        return Err("카메라에서 노출, 게인, 감마의 범위를 읽지 못해 자동 찾기를 할 수 없습니다".into());
    };
    let mut wanted: Vec<f64> = EXPOSURES_MS.iter().map(|ms| ms * 1000.0).collect();
    if let Some(now) = find("ExposureTime").and_then(|r| r.value).filter(|v| v.is_finite()) {
        wanted.push(now);
    }
    let mut exps = axis_values(&wanted, &ea);
    exps.sort_by(f64::total_cmp);
    let mut gains = axis_values(&GAINS_DB, &ga);
    gains.sort_by(f64::total_cmp);
    let gammas = axis_values(&GAMMAS, &ma);
    let mut combos = vec![];
    for &gamma in &gammas {
        for &gain_db in &gains {
            for &exposure_us in &exps {
                combos.push(Combo { exposure_us, gain_db, gamma });
            }
        }
    }
    if combos.is_empty() {
        return Err("걸어 볼 값이 없습니다 (카메라의 범위가 비었습니다)".into());
    }
    let mut before = Tuning::default();
    for k in BEFORE_KEYS {
        if let Some(v) = find(k).and_then(Reading::fval) {
            before.set(k, v);
        }
    }
    let estimate = estimate(&combos, fps, model_ms);
    Ok(Plan { combos, before, estimate })
}

pub fn estimate(combos: &[Combo], fps: Option<f64>, model_ms: Option<f64>) -> Duration {
    let fps = fps.filter(|f| f.is_finite() && *f > 0.0).unwrap_or(FPS_GUESS);
    let model = model_ms.filter(|m| m.is_finite() && *m > 0.0).unwrap_or(MODEL_MS_GUESS) / 1000.0;
    let frames = (1 + DISCARD + TAKE) as f64;
    let secs: f64 = combos.iter().map(|c| frames * (1.0 / fps).max(c.exposure_us / 1e6) + TAKE as f64 * model + OVERHEAD_S).sum();
    Duration::from_secs_f64(secs.max(0.0))
}

pub fn combo_cmds(c: &Combo, first: bool) -> Vec<(String, FVal)> {
    let mut out = vec![];
    if first {
        out.push(("ExposureAuto".to_string(), FVal::text("Off")));
        out.push(("GainAuto".to_string(), FVal::text("Off")));
    }
    out.push(("ExposureTime".to_string(), FVal::Num(c.exposure_us)));
    out.push(("Gain".to_string(), FVal::Num(c.gain_db)));
    out.push(("Gamma".to_string(), FVal::Num(c.gamma)));
    out
}

pub fn actual(c: &Combo, written: &[(String, FVal)]) -> Combo {
    let get = |k: &str, d: f64| written.iter().rev().find(|(w, _)| w == k).and_then(|(_, v)| v.num()).unwrap_or(d);
    Combo { exposure_us: get("ExposureTime", c.exposure_us), gain_db: get("Gain", c.gain_db), gamma: get("Gamma", c.gamma) }
}

pub fn applied(live: &Tuning, c: &Combo) -> Tuning {
    let mut t = live.clone();
    t.set("ExposureAuto", FVal::text("Off"));
    t.set("ExposureTime", FVal::Num(c.exposure_us));
    t.set("GainAuto", FVal::text("Off"));
    t.set("Gain", FVal::Num(c.gain_db));
    t.set("Gamma", FVal::Num(c.gamma));
    t
}

pub fn pruned(c: &Combo, clipped: &[Combo]) -> bool {
    clipped.iter().any(|k| (c.exposure_us >= k.exposure_us || same(c.exposure_us, k.exposure_us)) && (c.gain_db >= k.gain_db || same(c.gain_db, k.gain_db)) && (c.gamma <= k.gamma || same(c.gamma, k.gamma)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub found: usize,
    pub conf_sum: f64,
    pub brightness: f64,
    pub clipped: f64,
}

pub fn shot(confs: &[f64], brightness: f64, clipped: f64) -> Shot {
    let good: Vec<f64> = confs.iter().copied().filter(|c| c.is_finite() && *c >= SCORE_CONF).collect();
    Shot { found: good.len(), conf_sum: good.iter().sum(), brightness, clipped }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Score {
    pub found: f64,
    pub mean_conf: f64,
    pub stable: bool,
    pub brightness: f64,
    pub clipped: f64,
}

pub fn score(shots: &[Shot]) -> Option<Score> {
    let n = shots.len();
    if n == 0 {
        return None;
    }
    let total: usize = shots.iter().map(|s| s.found).sum();
    let conf: f64 = shots.iter().map(|s| s.conf_sum).sum();
    Some(Score {
        found: total as f64 / n as f64,
        mean_conf: if total > 0 { conf / total as f64 } else { 0.0 },
        stable: shots.iter().all(|s| s.found == shots[0].found),
        brightness: shots.iter().map(|s| s.brightness).sum::<f64>() / n as f64,
        clipped: shots.iter().map(|s| s.clipped).fold(0.0, f64::max),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fate {
    Scored(Score),
    Clipped { brightness: f64, clipped: f64 },
    Pruned,
    Refused(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub combo: Combo,
    pub fate: Fate,
}

impl Outcome {
    pub fn score(&self) -> Option<&Score> {
        match &self.fate {
            Fate::Scored(s) => Some(s),
            _ => None,
        }
    }
}

fn conf_step(c: f64) -> i64 {
    (c / CONF_TIE).round() as i64
}

pub fn compare(a: (&Combo, &Score), b: (&Combo, &Score)) -> Ordering {
    b.1.found
        .total_cmp(&a.1.found)
        .then_with(|| conf_step(b.1.mean_conf).cmp(&conf_step(a.1.mean_conf)))
        .then_with(|| b.1.stable.cmp(&a.1.stable))
        .then_with(|| a.0.exposure_us.total_cmp(&b.0.exposure_us))
        .then_with(|| a.0.gain_db.total_cmp(&b.0.gain_db))
        .then_with(|| (a.0.gamma - 1.0).abs().total_cmp(&(b.0.gamma - 1.0).abs()))
}

pub fn rank(outs: &[Outcome]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..outs.len()).filter(|&i| outs[i].score().is_some()).collect();
    idx.sort_by(|&i, &j| {
        let (a, b) = (&outs[i], &outs[j]);
        match (a.score(), b.score()) {
            (Some(sa), Some(sb)) => compare((&a.combo, sa), (&b.combo, sb)),
            _ => Ordering::Equal,
        }
    });
    idx
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Running,
    Done,
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub total: usize,
    pub outcomes: Vec<Outcome>,
    pub ranked: Vec<usize>,
    pub started: Instant,
    pub ended: Option<Instant>,
    pub estimate: Duration,
    pub current: Option<Combo>,
    pub restored: Option<Result<(), String>>,
}

impl Progress {
    pub fn new(total: usize, estimate: Duration, started: Instant) -> Progress {
        Progress { phase: Phase::Running, total, outcomes: vec![], ranked: vec![], started, ended: None, estimate, current: None, restored: None }
    }
    pub fn done(&self) -> usize {
        self.outcomes.len()
    }
    pub fn running(&self) -> bool {
        self.phase == Phase::Running || self.restored.is_none()
    }
    pub fn top(&self) -> Vec<&Outcome> {
        self.ranked.iter().take(TOP).filter_map(|&i| self.outcomes.get(i)).collect()
    }
    pub fn skipped(&self) -> (usize, usize) {
        let clip = self.outcomes.iter().filter(|o| matches!(o.fate, Fate::Clipped { .. } | Fate::Pruned)).count();
        let refused = self.outcomes.iter().filter(|o| matches!(o.fate, Fate::Refused(_))).count();
        (clip, refused)
    }
    pub fn remaining(&self, now: Instant) -> Duration {
        let done = self.done();
        let left = self.total.saturating_sub(done);
        if done == 0 {
            return self.estimate;
        }
        let spent = now.saturating_duration_since(self.started);
        spent.mul_f64(left as f64 / done as f64)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RigError {
    Refused(String),
    Stop(String),
}

pub trait Rig {
    fn put(&mut self, cmds: &[(String, FVal)]) -> Result<Vec<(String, FVal)>, RigError>;
    fn frame(&mut self, skip: usize) -> Result<Arc<Image>, String>;
    fn detect(&mut self, img: &Image) -> Result<Vec<f64>, String>;
    fn cancelled(&self) -> bool;
}

pub fn look(img: &Image) -> (f64, f64) {
    (crate::camera::brightness(img).unwrap_or(0.0), tuning::tone(img).map_or(0.0, |t| t.clipped))
}

fn try_combo(c: &Combo, first: &mut bool, clipped_at: &mut Vec<Combo>, rig: &mut dyn Rig) -> Result<Outcome, String> {
    let written = match rig.put(&combo_cmds(c, *first)) {
        Ok(w) => w,
        Err(RigError::Refused(e)) => return Ok(Outcome { combo: *c, fate: Fate::Refused(e) }),
        Err(RigError::Stop(e)) => return Err(e),
    };
    *first = false;
    let combo = actual(c, &written);
    let mut shots = vec![];
    for i in 0..TAKE {
        let img = rig.frame(if i == 0 { DISCARD } else { 0 })?;
        let (b, cl) = look(&img);
        if i == 0 && cl > CLIP_MAX {
            clipped_at.push(*c);
            return Ok(Outcome { combo, fate: Fate::Clipped { brightness: b, clipped: cl } });
        }
        let confs = rig.detect(&img)?;
        shots.push(shot(&confs, b, cl));
    }
    let s = score(&shots).ok_or("받은 화면이 없습니다")?;
    Ok(Outcome { combo, fate: Fate::Scored(s) })
}

pub fn run(plan: &Plan, rig: &mut dyn Rig, now: &dyn Fn() -> Instant, report: &mut dyn FnMut(&Progress)) -> Progress {
    let mut p = Progress::new(plan.combos.len(), plan.estimate, now());
    let mut clipped_at: Vec<Combo> = vec![];
    let mut first = true;
    for c in &plan.combos {
        if rig.cancelled() {
            p.phase = Phase::Cancelled;
            break;
        }
        if pruned(c, &clipped_at) {
            p.outcomes.push(Outcome { combo: *c, fate: Fate::Pruned });
            continue;
        }
        p.current = Some(*c);
        report(&p);
        match try_combo(c, &mut first, &mut clipped_at, rig) {
            Ok(o) => {
                p.outcomes.push(o);
                p.ranked = rank(&p.outcomes);
            }
            Err(e) => {
                p.phase = Phase::Failed(e);
                break;
            }
        }
    }
    if p.phase == Phase::Running {
        p.phase = Phase::Done;
    }
    p.current = None;
    p.ranked = rank(&p.outcomes);
    p.ended = Some(now());
    report(&p);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn rd(key: &str, v: f64, min: f64, max: f64, inc: f64) -> Reading {
        Reading { key: key.into(), kind: Some(Kind::Float), readable: true, writable: true, value: Some(v), min, max, inc, ..Reading::default() }
    }

    fn en(key: &str, v: &str) -> Reading {
        Reading { key: key.into(), kind: Some(Kind::Enum), readable: true, writable: true, text: Some(v.into()), entries: tuning::AUTO_MODES.iter().map(|s| s.to_string()).collect(), ..Reading::default() }
    }

    fn camera() -> Vec<Reading> {
        vec![en("ExposureAuto", "Continuous"), rd("ExposureTime", 7400.0, 9.0, 33_200.0, 0.0), en("GainAuto", "Continuous"), rd("Gain", 4.2, 0.0, 48.0, 0.0), rd("Gamma", 1.0, 0.0, 3.99998, 0.0)]
    }

    fn c(e_ms: f64, g: f64, gm: f64) -> Combo {
        Combo { exposure_us: e_ms * 1000.0, gain_db: g, gamma: gm }
    }

    fn sc(found: f64, conf: f64, stable: bool) -> Score {
        Score { found, mean_conf: conf, stable, brightness: 100.0, clipped: 0.0 }
    }

    #[test]
    fn grid_is_short_first_clamped_and_includes_the_current_exposure() {
        let p = plan(&camera(), Some(30.0), Some(250.0)).unwrap();
        let exps: Vec<f64> = p.combos.iter().take(7).map(|c| c.exposure_us).collect();
        assert_eq!(exps, vec![2000.0, 5000.0, 7400.0, 10_000.0, 15_000.0, 20_000.0, 33_000.0]);
        assert_eq!(p.combos.len(), 7 * 4 * 3);
        assert_eq!(p.combos[0], c(2.0, 0.0, 1.0));
        assert_eq!(p.combos[7], c(2.0, 3.0, 1.0));
        assert_eq!(p.combos[28], c(2.0, 0.0, 0.8));
        assert_eq!(*p.combos.last().unwrap(), c(33.0, 12.0, 0.6));
        assert_eq!(p.before.text("ExposureAuto"), Some("Continuous"));
        assert_eq!(p.before.num("ExposureTime"), Some(7400.0));
        assert_eq!(p.before.num("Gain"), Some(4.2));
        assert_eq!(p.before.values.len(), 5);
    }

    #[test]
    fn grid_follows_narrow_ranges_and_steps_without_duplicates() {
        let rs = vec![rd("ExposureTime", 10_000.0, 9.0, 12_000.0, 0.0), rd("Gain", 0.0, 0.0, 5.0, 2.0), rd("Gamma", 1.0, 0.7, 2.0, 0.0)];
        let p = plan(&rs, None, None).unwrap();
        let exps: Vec<f64> = p.combos.iter().take(4).map(|c| c.exposure_us).collect();
        assert_eq!(exps, vec![2000.0, 5000.0, 10_000.0, 12_000.0]);
        assert_eq!(p.combos.len(), 4 * 2 * 3);
        let mut gains: Vec<f64> = p.combos.iter().map(|c| c.gain_db).collect();
        gains.sort_by(f64::total_cmp);
        gains.dedup();
        assert_eq!(gains, vec![0.0, 4.0]);
        let mut gammas: Vec<f64> = p.combos.iter().map(|c| c.gamma).collect();
        gammas.sort_by(f64::total_cmp);
        gammas.dedup();
        assert_eq!(gammas, vec![0.7, 0.8, 1.0], "0.6 은 아래 끝 0.7 로");
    }

    #[test]
    fn gamma_values_keep_their_order_and_clamp() {
        let a = Axis { lo: 0.7, hi: 2.0, inc: 0.0 };
        assert_eq!(axis_values(&GAMMAS, &a), vec![1.0, 0.8, 0.7]);
        let a = Axis { lo: 0.0, hi: 4.0, inc: 0.5 };
        assert_eq!(axis_values(&GAMMAS, &a), vec![1.0, 0.5], "0.8 → 1.0 (같아서 빠짐), 0.6 → 0.5");
        assert_eq!(axis_values(&[f64::NAN, 1.0], &a), vec![1.0]);
    }

    #[test]
    fn plan_needs_exposure_gain_and_gamma_ranges() {
        let mut rs = camera();
        rs.retain(|r| r.key != "Gamma");
        assert!(plan(&rs, None, None).unwrap_err().contains("노출, 게인, 감마"));
        let mut rs = camera();
        rs[1].readable = false;
        assert!(plan(&rs, None, None).is_err());
        let mut rs = camera();
        rs[3].min = 10.0;
        rs[3].max = 5.0;
        assert!(plan(&rs, None, None).is_err(), "거꾸로 된 범위");
        let mut rs = camera();
        rs[1].max = 1e7;
        rs[1].value = Some(5e6);
        let p = plan(&rs, None, None).unwrap();
        assert!(p.combos.iter().all(|c| c.exposure_us <= tuning::EXPOSURE_MAX_US));
        assert!(p.combos.iter().any(|c| c.exposure_us == tuning::EXPOSURE_MAX_US), "지금 값 5초는 2초로");
    }

    #[test]
    fn estimate_counts_frames_and_model_runs() {
        let one = [c(2.0, 0.0, 1.0)];
        let d = estimate(&one, Some(30.0), Some(250.0)).as_secs_f64();
        assert!((d - (5.0 / 30.0 + 0.5 + OVERHEAD_S)).abs() < 1e-9, "{d}");
        let long = [c(100.0, 0.0, 1.0)];
        let d = estimate(&long, Some(30.0), Some(250.0)).as_secs_f64();
        assert!((d - (5.0 * 0.1 + 0.5 + OVERHEAD_S)).abs() < 1e-9, "{d}");
        let d = estimate(&one, None, Some(f64::NAN)).as_secs_f64();
        assert!((d - (5.0 / FPS_GUESS + 2.0 * MODEL_MS_GUESS / 1000.0 + OVERHEAD_S)).abs() < 1e-9);
        assert_eq!(estimate(&[], Some(30.0), None), Duration::ZERO);
        let p = plan(&camera(), Some(30.0), None).unwrap();
        let s = p.estimate.as_secs_f64();
        assert!((60.0..=180.0).contains(&s), "{s}");
        let s = plan(&camera(), Some(15.0), None).unwrap().estimate.as_secs_f64();
        assert!(s <= 180.0, "{s}");
    }

    #[test]
    fn commands_turn_autos_off_only_for_the_first_combo() {
        let k = |v: &[(String, FVal)]| v.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>();
        assert_eq!(k(&combo_cmds(&c(5.0, 3.0, 0.8), true)), ["ExposureAuto", "GainAuto", "ExposureTime", "Gain", "Gamma"]);
        let later = combo_cmds(&c(5.0, 3.0, 0.8), false);
        assert_eq!(k(&later), ["ExposureTime", "Gain", "Gamma"]);
        assert_eq!(later[0].1, FVal::Num(5000.0));
        let mut t = Tuning::default();
        for (k, v) in combo_cmds(&c(5.0, 3.0, 0.8), true) {
            t.set(&k, v);
        }
        assert_eq!(k(&tuning::apply_plan(&t)), ["ExposureAuto", "GainAuto", "ExposureTime", "Gain", "Gamma"]);
    }

    #[test]
    fn actual_values_come_from_what_the_camera_took() {
        let w = vec![("ExposureAuto".to_string(), FVal::text("Off")), ("ExposureTime".to_string(), FVal::Num(4998.0)), ("Gamma".to_string(), FVal::Num(0.79))];
        assert_eq!(actual(&c(5.0, 3.0, 0.8), &w), Combo { exposure_us: 4998.0, gain_db: 3.0, gamma: 0.79 });
    }

    #[test]
    fn applied_keeps_the_rest_of_the_tuning_and_turns_autos_off() {
        let mut live = Tuning { name: "밝은 조명".into(), values: vec![] };
        live.set("ExposureAuto", FVal::text("Continuous"));
        live.set("BalanceWhiteAuto", FVal::text("Continuous"));
        live.set("Width", FVal::Num(1600.0));
        let t = applied(&live, &c(10.0, 6.0, 0.8));
        assert_eq!(t.name, "밝은 조명");
        assert_eq!(t.text("ExposureAuto"), Some("Off"));
        assert_eq!(t.text("GainAuto"), Some("Off"));
        assert_eq!((t.num("ExposureTime"), t.num("Gain"), t.num("Gamma")), (Some(10_000.0), Some(6.0), Some(0.8)));
        assert_eq!(t.text("BalanceWhiteAuto"), Some("Continuous"));
        assert_eq!(t.num("Width"), Some(1600.0));
        assert_eq!(t.open_over(), live.open_over(), "크기는 그대로 (다시 열지 않는다)");
    }

    #[test]
    fn brighter_combos_after_a_clipped_one_are_pruned() {
        let k = [c(10.0, 3.0, 0.8)];
        assert!(pruned(&c(10.0, 3.0, 0.8), &k), "같은 짝");
        assert!(pruned(&c(20.0, 3.0, 0.8), &k), "노출이 길다");
        assert!(pruned(&c(10.0, 6.0, 0.6), &k), "게인이 높고 감마가 작다");
        assert!(!pruned(&c(5.0, 12.0, 0.6), &k), "노출이 짧으면 모른다");
        assert!(!pruned(&c(20.0, 0.0, 0.8), &k), "게인이 낮으면 모른다");
        assert!(!pruned(&c(20.0, 3.0, 1.0), &k), "감마가 크면 (어둡다) 모른다");
        assert!(!pruned(&c(20.0, 3.0, 0.8), &[]));
    }

    #[test]
    fn shots_count_only_confident_screws() {
        let s = shot(&[0.9, 0.5, 0.49, 0.2, f64::NAN], 120.0, 0.5);
        assert_eq!((s.found, s.conf_sum), (2, 1.4));
        let sc = score(&[s, shot(&[0.8, 0.7, 0.6], 100.0, 1.5)]).unwrap();
        assert_eq!(sc.found, 2.5);
        assert!((sc.mean_conf - (1.4 + 2.1) / 5.0).abs() < 1e-12);
        assert!(!sc.stable);
        assert_eq!((sc.brightness, sc.clipped), (110.0, 1.5));
        let none = score(&[shot(&[0.1], 10.0, 0.0), shot(&[], 12.0, 0.0)]).unwrap();
        assert_eq!((none.found, none.mean_conf, none.stable), (0.0, 0.0, true));
        assert!(score(&[]).is_none());
    }

    #[test]
    fn ranking_order_and_tie_breaks() {
        let outs = vec![
            Outcome { combo: c(20.0, 0.0, 1.0), fate: Fate::Scored(sc(12.0, 0.90, true)) },
            Outcome { combo: c(10.0, 0.0, 1.0), fate: Fate::Scored(sc(12.0, 0.90, true)) },
            Outcome { combo: c(10.0, 0.0, 1.0), fate: Fate::Scored(sc(12.5, 0.80, false)) },
            Outcome { combo: c(10.0, 3.0, 1.0), fate: Fate::Scored(sc(12.0, 0.904, true)) },
            Outcome { combo: c(10.0, 0.0, 0.8), fate: Fate::Scored(sc(12.0, 0.90, true)) },
            Outcome { combo: c(10.0, 0.0, 1.0), fate: Fate::Scored(sc(12.0, 0.90, false)) },
            Outcome { combo: c(2.0, 0.0, 1.0), fate: Fate::Scored(sc(12.0, 0.92, false)) },
            Outcome { combo: c(2.0, 0.0, 1.0), fate: Fate::Pruned },
            Outcome { combo: c(5.0, 0.0, 1.0), fate: Fate::Clipped { brightness: 250.0, clipped: 20.0 } },
            Outcome { combo: c(5.0, 0.0, 1.0), fate: Fate::Refused("x".into()) },
            Outcome { combo: c(1.0, 0.0, 1.0), fate: Fate::Scored(sc(0.0, 0.0, true)) },
        ];
        assert_eq!(rank(&outs), vec![2, 6, 1, 4, 3, 0, 5, 10]);
        assert!(rank(&[]).is_empty());
    }

    #[test]
    fn confidence_ties_within_a_step_fall_to_shorter_exposure() {
        let a = (&c(5.0, 0.0, 1.0), &sc(8.0, 0.871, true));
        let b = (&c(2.0, 0.0, 1.0), &sc(8.0, 0.869, true));
        assert_eq!(compare(a, b), Ordering::Greater, "0.871 과 0.869 는 0.01 단위로 같다 (0.87) → 노출이 짧은 b");
        let b2 = (&c(2.0, 0.0, 1.0), &sc(8.0, 0.86, true));
        assert_eq!(compare(a, b2), Ordering::Less, "0.87 > 0.86");
        assert_eq!(compare(a, a), Ordering::Equal);
    }

    #[test]
    fn progress_counts_and_remaining_time() {
        let t0 = Instant::now();
        let mut p = Progress::new(4, Duration::from_secs(8), t0);
        assert!(p.running());
        assert_eq!(p.remaining(t0 + Duration::from_secs(1)), Duration::from_secs(8));
        p.outcomes.push(Outcome { combo: c(2.0, 0.0, 1.0), fate: Fate::Scored(sc(1.0, 0.9, true)) });
        assert_eq!(p.remaining(t0 + Duration::from_secs(2)), Duration::from_secs(6), "한 짝에 2초, 3짝 남음");
        p.outcomes.push(Outcome { combo: c(5.0, 0.0, 1.0), fate: Fate::Clipped { brightness: 250.0, clipped: 9.0 } });
        p.outcomes.push(Outcome { combo: c(10.0, 0.0, 1.0), fate: Fate::Pruned });
        p.outcomes.push(Outcome { combo: c(10.0, 0.0, 1.0), fate: Fate::Refused("x".into()) });
        assert_eq!(p.skipped(), (2, 1));
        assert_eq!(p.remaining(t0 + Duration::from_secs(4)), Duration::ZERO);
        p.phase = Phase::Done;
        assert!(p.running(), "앞 값으로 돌려 두기 전까지는 돌고 있다");
        p.restored = Some(Ok(()));
        assert!(!p.running());
        p.ranked = rank(&p.outcomes);
        assert_eq!(p.top().len(), 1);
    }

    struct FakeRig {
        cam: (f64, f64, f64),
        log: Vec<String>,
        refuse_gain_over: f64,
        frames: usize,
        stop_after_frames: Option<usize>,
        cancel_after_puts: Option<usize>,
        puts: Cell<usize>,
        detects: usize,
        skips: Vec<usize>,
    }

    impl FakeRig {
        fn new() -> FakeRig {
            FakeRig { cam: (7400.0, 4.0, 1.0), log: vec![], refuse_gain_over: 100.0, frames: 0, stop_after_frames: None, cancel_after_puts: None, puts: Cell::new(0), detects: 0, skips: vec![] }
        }
        fn level(&self) -> f64 {
            let (e, g, gm) = self.cam;
            e / 1000.0 * 2f64.powf(g / 6.0) / gm * 10.0
        }
    }

    impl Rig for FakeRig {
        fn put(&mut self, cmds: &[(String, FVal)]) -> Result<Vec<(String, FVal)>, RigError> {
            self.puts.set(self.puts.get() + 1);
            let mut out = vec![];
            for (k, v) in cmds {
                self.log.push(format!("{k}={}", v.num().map_or_else(|| v.as_text().unwrap_or("").to_string(), |x| format!("{x}"))));
                let x = v.num().unwrap_or(0.0);
                match k.as_str() {
                    "ExposureTime" => self.cam.0 = x.round(),
                    "Gain" if x > self.refuse_gain_over => return Err(RigError::Refused("게인: 지금은 바꿀 수 없습니다".into())),
                    "Gain" => self.cam.1 = x,
                    "Gamma" => self.cam.2 = x,
                    _ => {}
                }
                out.push((k.clone(), if k == "ExposureTime" { FVal::Num(x.round()) } else { v.clone() }));
            }
            Ok(out)
        }
        fn frame(&mut self, skip: usize) -> Result<Arc<Image>, String> {
            self.skips.push(skip);
            self.frames += skip + 1;
            if self.stop_after_frames.is_some_and(|n| self.frames > n) {
                return Err("카메라 화면이 오지 않습니다".into());
            }
            let v = self.level().min(255.0) as u8;
            Ok(Arc::new(Image { w: 4, h: 4, bgr: vec![v; 48] }))
        }
        fn detect(&mut self, img: &Image) -> Result<Vec<f64>, String> {
            self.detects += 1;
            let b = f64::from(img.bgr[0]);
            let n = if (60.0..=200.0).contains(&b) { 10 } else { 3 };
            let conf = 0.95 - (b - 120.0).abs() / 1000.0;
            Ok(vec![conf; n])
        }
        fn cancelled(&self) -> bool {
            self.cancel_after_puts.is_some_and(|n| self.puts.get() >= n)
        }
    }

    fn fixed_now() -> Instant {
        thread_local!(static T: Instant = Instant::now());
        T.with(|t| *t)
    }

    #[test]
    fn run_scores_every_combo_and_prefers_short_exposure_on_ties() {
        let p = plan(&camera(), Some(30.0), None).unwrap();
        let mut rig = FakeRig::new();
        let mut reports = 0;
        let out = run(&p, &mut rig, &fixed_now, &mut |_| reports += 1);
        assert_eq!(out.phase, Phase::Done);
        assert_eq!(out.done(), p.combos.len(), "짝마다 결과가 있다");
        assert!(reports >= 2);
        assert!(out.current.is_none() && out.ended.is_some());
        assert_eq!(rig.log.iter().filter(|l| l.starts_with("ExposureAuto")).count(), 1);
        assert_eq!(rig.log[0], "ExposureAuto=Off");
        let best = &out.outcomes[out.ranked[0]];
        let s = best.score().unwrap();
        assert_eq!(s.found, 10.0);
        assert!(s.stable);
        assert!((s.brightness - 120.0).abs() <= 25.0, "{:?}", best);
        let (clip, refused) = out.skipped();
        assert!(clip > 0 && refused == 0);
        assert!(out.outcomes.iter().any(|o| o.fate == Fate::Pruned));
        let scored = out.outcomes.iter().filter(|o| o.score().is_some()).count();
        assert_eq!(rig.detects, scored * TAKE, "점수를 매긴 짝만 2번씩 찾았다");
        let clipped = out.outcomes.iter().filter(|o| matches!(o.fate, Fate::Clipped { .. })).count();
        assert_eq!(rig.skips.iter().filter(|&&s| s == DISCARD).count(), scored + clipped, "건 짝마다 한 번 버린다");
        assert_eq!(rig.frames, scored * (DISCARD + 2) + clipped * (DISCARD + 1));
    }

    #[test]
    fn refused_combos_are_skipped_and_the_rest_continue() {
        let p = plan(&camera(), Some(30.0), None).unwrap();
        let mut rig = FakeRig { refuse_gain_over: 5.0, ..FakeRig::new() };
        let out = run(&p, &mut rig, &fixed_now, &mut |_| {});
        assert_eq!(out.phase, Phase::Done);
        assert!(out.skipped().1 > 0);
        assert!(out.outcomes.iter().filter_map(Outcome::score).count() > 0);
        assert!(out.ranked.iter().all(|&i| out.outcomes[i].combo.gain_db <= 5.0));
    }

    #[test]
    fn cancel_stops_before_the_next_combo() {
        let p = plan(&camera(), Some(30.0), None).unwrap();
        let mut rig = FakeRig { cancel_after_puts: Some(3), ..FakeRig::new() };
        let out = run(&p, &mut rig, &fixed_now, &mut |_| {});
        assert_eq!(out.phase, Phase::Cancelled);
        assert_eq!(rig.puts.get(), 3);
        assert!(out.done() < p.combos.len());
        assert!(out.ended.is_some() && out.restored.is_none(), "돌려 두기는 부른 쪽이 한다");
    }

    #[test]
    fn a_camera_without_frames_fails_the_search() {
        let p = plan(&camera(), Some(30.0), None).unwrap();
        let mut rig = FakeRig { stop_after_frames: Some(10), ..FakeRig::new() };
        let out = run(&p, &mut rig, &fixed_now, &mut |_| {});
        assert_eq!(out.phase, Phase::Failed("카메라 화면이 오지 않습니다".into()));
        assert!(out.done() < p.combos.len());
    }

    #[test]
    fn texts_have_no_long_dash() {
        for t in [BUSY_TEXT, RUNNING_TEXT] {
            assert!(!t.contains('\u{2014}') && !t.contains('\u{2013}'));
        }
    }
}
