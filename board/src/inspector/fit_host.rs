//! 자동 튜닝(tuning_fit)을 검사기의 카메라, 검사, 설정 저장에 잇는다.
//! 입력: 시작, 멈춤, 되돌리기 요청. 출력: 진행 상태의 JSON.
//! 스레드로 돌리고, 저장하지 않고 끝나거나 오류가 나면 앞 값으로 돌린다.
//! 도중에 카메라가 다시 열리면 멈춘다.

use super::tune_host::{FRESH_WAIT, SETTLE_WAIT, write_backup};
use super::{Frames, Inspector, lock, os_text, too_old};
use crate::inspector::conv::py_of;
use crate::inspector::logic::{self, err, ok_with};
use screw_rs::cv::Image;
use screw_rs::doctor::flow::light;
use screw_rs::store::{Dict, Py};
use screw_rs::tuning::{self, FVal, Tuner, Tuning};
use screw_rs::tuning_fit::{self as fit, Rig};
use screw_rs::tuning_search::{self as ts, Combo};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const CHECK_SOURCE: &str = "카메라 튜닝";
const NOT_READY_TEXT: &str = "검사 프로그램이 준비되지 않았습니다";
const REOPENED_TEXT: &str = "자동 튜닝 중에 카메라가 끊겼다 다시 열렸습니다";

const STOP_WAIT: Duration = Duration::from_secs(6);

const STOPPED_TEXT: &str = "멈춤";

const THREAD_NAME: &str = "tuning-fit";

pub(super) type CheckFn = Box<dyn FnMut(&Arc<Image>) -> Result<fit::Seen, String> + Send>;
pub(super) type SaveFn = Box<dyn FnMut(&Tuner) -> Result<(), String> + Send>;
pub(super) type SinkFn = Box<dyn FnMut(&fit::Event) + Send>;

pub(super) struct FitParts {
    pub(super) check: CheckFn,
    pub(super) save: SaveFn,
    pub(super) sink: SinkFn,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Base {
    pub(super) before: Tuning,
    pub(super) live: Tuning,
}

pub(super) type End = Arc<Mutex<Option<fit::Progress>>>;

pub(super) struct Guide {
    pub(super) aim: fit::Aim,
    pub(super) back: Option<Base>,
    pub(super) end: End,
}

fn seen_of(res: &Dict) -> fit::Seen {
    let n = |k: &str| res.at(k).as_int().and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
    fit::Seen { found: n("found"), expected: n("expected"), missing: n("missing"), read: n("read"), unread: n("unread"), face: n("face") }
}

fn obj(kv: Vec<(&str, Py)>) -> Py {
    Py::Dict(Dict(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
}

fn check_reply(seen: &fit::Seen, brightness: f64, clipped: f64, size: (usize, usize), k: u64, face: Py, shapes: Py, undo: bool, lines: bool) -> Py {
    let read = |n: usize| if lines { n.into() } else { Py::Null };
    let mut dots = vec![("glare", fit::dot_key(fit::glare_dot(clipped)).into()), ("screws", fit::dot_key(fit::screws_dot(seen.found, seen.missing)).into())];
    let mut labels = vec![("glare", fit::GLARE_LABEL.into()), ("screws", fit::screws_label(seen.found, seen.expected).into())];
    if lines {
        dots.push(("lines", fit::dot_key(fit::lines_dot(seen.found, seen.read)).into()));
        labels.push(("lines", fit::lines_label(seen.found, seen.read).into()));
    }
    ok_with(vec![
        ("found", seen.found.into()),
        ("expected", seen.expected.into()),
        ("missing", seen.missing.into()),
        ("read", read(seen.read)),
        ("unread", read(seen.unread)),
        ("clipped", Py::Float(clipped)),
        ("brightness", Py::Float(brightness)),
        ("dots", obj(dots)),
        ("labels", obj(labels)),
        ("face", face),
        ("k", Py::Int(i128::from(k))),
        ("w", size.0.into()),
        ("h", size.1.into()),
        ("shapes", shapes),
        ("undo", undo.into()),
    ])
}

fn checked_py(c: &fit::Checked) -> Vec<(&'static str, Py)> {
    vec![
        ("frames", c.frames.into()),
        ("found", c.found.into()),
        ("expected", c.expected.into()),
        ("missing", c.missing.into()),
        ("read", c.read.into()),
        ("unread", c.unread.into()),
        ("clipped", Py::Float(c.clipped)),
        ("brightness", Py::Float(c.brightness)),
        ("faces", Py::List(fit::faces_of(c.faces).into_iter().map(Py::from).collect())),
    ]
}

fn state_reply(p: Option<&fit::Progress>, running: bool, undo: bool, now: Instant) -> Py {
    let Some(p) = p else {
        return ok_with(vec![
            ("running", running.into()),
            ("phase", "idle".into()),
            ("done", 0usize.into()),
            ("total", 0usize.into()),
            ("outcome", Py::Null),
            ("error", "".into()),
            ("name", "".into()),
            ("saved", false.into()),
            ("restored", Py::Null),
            ("restore_error", "".into()),
            ("undo", undo.into()),
            ("seconds", Py::Float(0.0)),
            ("before", Py::Null),
            ("candidates", Py::List(vec![])),
            ("chosen", Py::Null),
            ("start", Py::Null),
            ("steps", Py::List(vec![])),
        ]);
    };
    let error = match &p.outcome {
        Some(fit::Outcome::Failed(e)) => e.clone(),
        _ => String::new(),
    };
    let (restored, restore_error) = match &p.restored {
        None => (Py::Null, String::new()),
        Some(Ok(())) => (true.into(), String::new()),
        Some(Err(e)) => (false.into(), e.clone()),
    };
    let secs = p.ended.unwrap_or(now).saturating_duration_since(p.started).as_secs_f64();
    let cands = p
        .cands
        .iter()
        .map(|c| {
            let mut kv = vec![("target", Py::Float(c.target)), ("exposure_us", Py::Float(c.combo.exposure_us)), ("gain_db", Py::Float(c.combo.gain_db)), ("gamma", Py::Float(c.combo.gamma)), ("reached", c.reached.into()), ("rounds", c.rounds.into())];
            kv.extend(checked_py(&c.checked));
            obj(kv)
        })
        .collect();
    ok_with(vec![
        ("running", running.into()),
        ("phase", fit::phase_key(p.phase).into()),
        ("done", p.done.into()),
        ("total", p.total.into()),
        ("outcome", p.outcome.as_ref().map_or(Py::Null, |o| fit::outcome_key(o).into())),
        ("error", error.into()),
        ("name", p.name.as_str().into()),
        ("saved", p.saved.into()),
        ("restored", restored),
        ("restore_error", restore_error.into()),
        ("undo", undo.into()),
        ("seconds", Py::Float((secs * 10.0).round() / 10.0)),
        ("before", p.before.as_ref().map_or(Py::Null, |c| obj(checked_py(c)))),
        ("candidates", Py::List(cands)),
        ("chosen", p.chosen.map_or(Py::Null, Py::from)),
        ("start", start_py(&p.start)),
        ("steps", Py::List(p.trail.iter().map(|(ph, c)| obj(vec![("phase", fit::phase_key(*ph).into()), ("exposure_us", Py::Float(c.exposure_us)), ("gain_db", Py::Float(c.gain_db)), ("gamma", Py::Float(c.gamma))])).collect())),
    ])
}

fn start_py(s: &fit::Start) -> Py {
    let f = |v: Option<f64>| v.map_or(Py::Null, Py::Float);
    obj(vec![("exposure_us", f(s.exposure_us)), ("gain_db", f(s.gain_db)), ("gamma", f(s.gamma))])
}

fn journal_line(e: &fit::Event) -> Option<String> {
    let combo = |c: &Combo| format!("노출 {:.2} ms, 게인 {:.1} dB, 감마 {:.2}", c.exposure_us / 1000.0, c.gain_db, c.gamma);
    let head = "[카메라 튜닝] 자동 튜닝";
    match e {
        fit::Event::Start { start, mode, .. } => Some(format!("{head} 시작{}: 처음 걸 값 {}", if *mode == fit::Mode::Save { "" } else { " (시험: 저장하지 않음)" }, combo(start))),
        fit::Event::Put { written: Err(e), .. } => Some(format!("{head}: 값을 걸지 못했습니다: {e}")),
        fit::Event::Put { .. } | fit::Event::Shot { .. } | fit::Event::Verdict { .. } => None,
        fit::Event::Round { round, target, combo: c, brightness, clipped, .. } => Some(format!("{head} 밝기 맞추기 {}번째 (목표 {target:.0}): {} → 밝기 {brightness:.1}, 꽉 찬 점 {clipped:.2}%", round + 1, combo(c))),
        fit::Event::Set { combo: c, target, checked: k, .. } => {
            let what = match (c, target) {
                (Some(c), Some(t)) => format!("목표 {t:.0} ({})", combo(c)),
                (Some(c), None) => combo(c),
                (None, _) => "앞 값".to_string(),
            };
            let lines = if k.found > 0 && k.read + k.unread == 0 { String::new() } else { format!(", 선 {}/{}", k.read, k.found) };
            Some(format!("{head} 검사 {what}: {}장에서 나사 {}/{}{lines}, 꽉 찬 점 {:.2}%, 밝기 {:.1}", k.frames, k.found, k.expected, k.clipped, k.brightness))
        }
        fit::Event::Dry { start, .. } => Some(format!("{head} (걸지 않는 시험): 걸었다면 처음 값 {}", combo(start))),
        fit::Event::Finish { outcome, name, saved, restored, secs } => {
            let how = match outcome {
                fit::Outcome::Changed if *saved => format!("바꾸고 저장함 '{name}'"),
                fit::Outcome::Changed => "바꾸는 것이 낫다고 판단 (시험이라 저장하지 않고 앞 값으로)".to_string(),
                fit::Outcome::Kept => "앞 값 그대로".to_string(),
                fit::Outcome::NoProduct => "나사가 보이지 않아 그대로".to_string(),
                fit::Outcome::Stopped => "멈춤 (사용자)".to_string(),
                fit::Outcome::Failed(e) => format!("멈춤 ({e})"),
            };
            let back = match restored {
                None => String::new(),
                Some(Ok(())) => ", 앞 값으로 돌려 둠".to_string(),
                Some(Err(e)) => format!(", 앞 값으로 다 돌려 두지 못함: {e}"),
            };
            Some(format!("{head} 끝: {how}{back}, {secs:.1}초"))
        }
    }
}

struct FitCam {
    tuner: Arc<Tuner>,
    cam: Arc<dyn Frames>,
    check: CheckFn,
    save: SaveFn,
    before: Tuning,
    live_before: Tuning,
    last_k: u64,
    exposure_us: f64,
    opens: u64,
    committed: bool,
}

impl FitCam {
    fn same_camera(&self) -> Result<(), String> {
        if self.tuner.opens() == self.opens { Ok(()) } else { Err(REOPENED_TEXT.to_string()) }
    }
}

impl Rig for FitCam {
    fn put(&mut self, cmds: &[(String, FVal)]) -> Result<Vec<(String, FVal)>, String> {
        self.same_camera()?;
        let r = self.tuner.probe(cmds.to_vec(), ts::PUT_WAIT);
        self.last_k = self.cam.peek_at().1;
        match r {
            Ok(w) => {
                self.exposure_us = ts::actual(&Combo { exposure_us: self.exposure_us, gain_db: 0.0, gamma: 1.0 }, &w).exposure_us;
                Ok(w)
            }
            Err(ts::RigError::Refused(e)) => Err(format!("카메라가 값을 받지 않았습니다: {e}")),
            Err(ts::RigError::Stop(e)) => Err(e),
        }
    }

    fn frame(&mut self, skip: usize) -> Result<Arc<Image>, String> {
        let want = self.last_k.saturating_add(skip as u64 + 1);
        let limit = ts::FRAME_WAIT + Duration::from_secs_f64((self.exposure_us.max(0.0) / 1e6).min(10.0) * (skip as f64 + 1.0));
        let t0 = Instant::now();
        loop {
            self.same_camera()?;
            let (img, k, _) = self.cam.peek_at();
            if let Some(img) = img.filter(|_| k >= want) {
                self.last_k = k;
                return Ok(img);
            }
            if t0.elapsed() > limit {
                return Err("카메라 화면이 오지 않습니다".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn inspect(&mut self, img: &Arc<Image>) -> Result<fit::Seen, String> {
        (self.check)(img)
    }

    fn cancelled(&self) -> bool {
        self.tuner.search_cancelled()
    }

    fn commit(&mut self, name: &str, combo: &Combo) -> Result<(), String> {
        let written = self.put(&ts::combo_cmds(combo, true))?;
        if self.cancelled() {
            return Err(STOPPED_TEXT.to_string());
        }
        let mut live = ts::applied(&self.live_before, &ts::actual(combo, &written));
        live.name = name.to_string();
        self.tuner.restore_live(live);
        (self.save)(&self.tuner)?;
        self.committed = true;
        Ok(())
    }

    fn restore(&mut self) -> Result<(), String> {
        self.tuner.search_restore(&self.before, self.live_before.clone(), ts::PUT_WAIT)
    }
}

fn bare_cam(tuner: &Arc<Tuner>, cam: &Arc<dyn Frames>, exposure_us: f64) -> FitCam {
    let no = || NOT_READY_TEXT.to_string();
    FitCam {
        tuner: Arc::clone(tuner),
        cam: Arc::clone(cam),
        check: Box::new(move |_| Err(no())),
        save: Box::new(move |_| Err(no())),
        before: Tuning::default(),
        live_before: Tuning::default(),
        last_k: cam.peek_at().1,
        exposure_us,
        opens: tuner.opens(),
        committed: false,
    }
}

struct EndFit(Arc<Tuner>);

impl Drop for EndFit {
    fn drop(&mut self) {
        self.0.fit_end();
    }
}

fn real_check(me: Weak<Inspector>) -> CheckFn {
    Box::new(move |img| {
        let ins = me.upgrade().ok_or_else(|| NOT_READY_TEXT.to_string())?;
        match ins.tuning_inspect(img)? {
            Some(i) => Ok(seen_of(&i.res)),
            None => Err(ins.no_model_text()),
        }
    })
}

pub(super) fn real_save(me: Weak<Inspector>) -> SaveFn {
    Box::new(move |t| {
        let ins = me.upgrade().ok_or_else(|| NOT_READY_TEXT.to_string())?;
        ins.tuning_store(t, None).map(|_| ()).map_err(|(e, _)| e)
    })
}

impl Inspector {
    fn no_model_text(&self) -> String {
        let e = lock(&self.core).model_error.clone();
        if e.is_empty() { logic::NO_MODEL_TEXT.to_string() } else { e }
    }

    fn tuning_inspect(&self, img: &Arc<Image>) -> Result<Option<super::Inspected>, String> {
        let auto = lock(&self.core).settings.data.auto_face;
        self.inspect(img, CHECK_SOURCE, auto)
    }

    pub(super) fn undo_ready(&self) -> bool {
        lock(&self.core).settings.data.extra_get(tuning::SETTINGS_PREV_KEY).is_some()
    }

    pub(super) fn tuning_check(&self) -> (Py, u16) {
        if self.busy() {
            return (err(logic::BUSY_TEXT), 409);
        }
        let (img, k, at) = self.cam.peek_at();
        let max_age = lock(&self.core).settings.data.max_frame_age;
        let Some(img) = img.filter(|_| !too_old(self.cam.still(), at.map(|t| t.elapsed().as_secs_f64()), max_age)) else {
            return (err(logic::NO_CAMERA_TEXT), 503);
        };
        let ins = match self.tuning_inspect(&img) {
            Ok(Some(i)) => i,
            Ok(None) => return (err(self.no_model_text()), 503),
            Err(e) => return (err(format!("검사 오류: {e}")), 500),
        };
        let (brightness, clipped) = ts::look(&img);
        let lines = !screw_rs::recognize::no_lines(&Py::Dict(ins.res.clone()));
        (check_reply(&seen_of(&ins.res), brightness, clipped, (img.w, img.h), k, ins.res.at("face").clone(), py_of(&ins.shapes), self.undo_ready(), lines), 200)
    }

    pub(super) fn fit_state(&self, t: &Tuner) -> Py {
        state_reply(t.fit().as_ref(), t.fitting(), self.undo_ready(), Instant::now())
    }

    pub(super) fn fit_start(&self, t: &Arc<Tuner>) -> (Py, u16) {
        match self.real_parts().and_then(|parts| self.fit_begin(t, fit::Mode::Save, parts)) {
            Ok(total) => (ok_with(vec![("total", total.into())]), 200),
            Err(e) => e,
        }
    }

    pub(super) fn real_parts(&self) -> Result<FitParts, (Py, u16)> {
        if lock(&self.det).is_none() {
            return Err((err(self.no_model_text()), 503));
        }
        let me = lock(&self.me).clone();
        if me.upgrade().is_none() {
            return Err((err(NOT_READY_TEXT), 503));
        }
        let sink: SinkFn = Box::new(|e| {
            if let Some(line) = journal_line(e) {
                eprintln!("{line}");
            }
        });
        Ok(FitParts { check: real_check(me.clone()), save: real_save(me), sink })
    }

    pub(super) fn light_bring(&self, t: &Arc<Tuner>, cur: &Combo, lim: &fit::Limits) -> Result<light::Light, String> {
        let mut rig = bare_cam(t, &self.cam, cur.exposure_us);
        let mut first = true;
        let got = light::bring(cur, lim, &mut |c| {
            let written = rig.put(&ts::combo_cmds(c, first))?;
            first = false;
            let mut sum = 0.0;
            for i in 0..fit::BRIGHT_TAKE {
                sum += ts::look(rig.frame(if i == 0 { fit::DISCARD } else { 0 })?.as_ref()).0;
            }
            Ok((ts::actual(c, &written), sum / fit::BRIGHT_TAKE as f64))
        });
        got.map_err(|e: String| if e == REOPENED_TEXT { logic::NO_CAMERA_TEXT.to_string() } else { e })
    }

    fn fit_begin(&self, t: &Arc<Tuner>, mode: fit::Mode, parts: FitParts) -> Result<usize, (Py, u16)> {
        self.fit_begin_with(t, mode, parts, None)
    }

    pub(super) fn fit_begin_with(&self, t: &Arc<Tuner>, mode: fit::Mode, parts: FitParts, guide: Option<Guide>) -> Result<usize, (Py, u16)> {
        let (img, _, at) = self.cam.peek_at();
        let max_age = lock(&self.core).settings.data.max_frame_age;
        if img.is_none() || too_old(self.cam.still(), at.map(|t| t.elapsed().as_secs_f64()), max_age) {
            return Err((err(logic::NO_CAMERA_TEXT), 503));
        }
        let running = |t: &Tuner| (err(if t.fitting() { fit::RUNNING_TEXT } else { ts::RUNNING_TEXT }), 409);
        if t.searching() {
            return Err(running(t));
        }
        t.settle(SETTLE_WAIT);
        let readings = t.fresh(FRESH_WAIT).ok_or_else(|| (err("카메라에서 값을 읽지 못했습니다 (카메라가 화면을 보내는지 보세요)"), 503))?;
        let aim = guide.as_ref().map_or(fit::Aim::Band, |g| g.aim);
        let plan = fit::plan_aim(&readings, mode, aim).map_err(|e| (err(e), 503))?;
        if !t.fit_begin() {
            return Err(running(t));
        }
        if self.busy() {
            t.fit_end();
            return Err((err(logic::BUSY_TEXT), 409));
        }
        let started = Instant::now();
        t.put_fit(fit::Progress::new(started));
        let FitParts { check, save, mut sink } = parts;
        let (back, end) = guide.map_or((None, None), |g| (g.back, Some(g.end)));
        let lit = back.is_some();
        let Base { before, live } = back.unwrap_or_else(|| Base { before: plan.before.clone(), live: t.live() });
        let mut rig = FitCam { tuner: Arc::clone(t), cam: Arc::clone(&self.cam), check, save, before, live_before: live, last_k: self.cam.peek_at().1, exposure_us: 0.0, opens: t.opens(), committed: false };
        let (tuner, clock) = (Arc::clone(t), Arc::clone(&self.clock));
        let spawned = std::thread::Builder::new().name(THREAD_NAME.into()).spawn(move || {
            let _end = EndFit(Arc::clone(&tuner));
            let name = || {
                let n = clock.now();
                fit::tuning_name(n.month, n.day, n.hour, n.minute)
            };
            let ran = catch_unwind(AssertUnwindSafe(|| fit::run(&plan, &mut rig, &Instant::now, &name, &mut |p| tuner.put_fit(p.clone()), &mut *sink)));
            let p = match ran {
                Ok(mut p) => {
                    if lit && !p.saved && p.restored.is_none() {
                        p.restored = Some(rig.restore());
                    }
                    p
                }
                Err(_) => {
                    let restored = (!rig.committed).then(|| catch_unwind(AssertUnwindSafe(|| rig.restore())).unwrap_or_else(|_| Err("앞 값으로 돌려 두다 오류가 났습니다".into())));
                    let p = fit::Progress::failed(started, Instant::now(), "자동 튜닝 안에서 오류가 났습니다", restored);
                    eprintln!("[카메라 튜닝] 자동 튜닝 끝: 멈춤 (스레드 안의 오류), 앞 값으로 돌려 둠: {:?}", p.restored);
                    p
                }
            };
            if let Some(end) = end {
                *lock(&end) = Some(p.clone());
            }
            tuner.put_fit(p);
        });
        if spawned.is_err() {
            t.fit_end();
            return Err((err("자동 튜닝 스레드를 띄우지 못했습니다"), 500));
        }
        Ok(fit::steps_total(false))
    }

    pub(super) fn fit_wait(&self, t: &Tuner) -> bool {
        if std::thread::current().name() == Some(THREAD_NAME) {
            return false;
        }
        let t0 = Instant::now();
        while t.fitting() && t0.elapsed() < STOP_WAIT {
            std::thread::sleep(Duration::from_millis(10));
        }
        !t.fitting()
    }

    pub fn fit_trial(self: &Arc<Self>, dry: bool, sink: Box<dyn FnMut(&fit::Event) + Send>) -> Result<usize, String> {
        self.remember();
        let t = self.cam.tuner().ok_or_else(|| tuning::NOT_TUNABLE_TEXT.to_string())?;
        if lock(&self.det).is_none() {
            return Err(self.no_model_text());
        }
        let save: SaveFn = Box::new(|_| Err("시험에서는 저장하지 않습니다".to_string()));
        let mode = if dry { fit::Mode::Dry } else { fit::Mode::Trial };
        self.fit_begin(&t, mode, FitParts { check: real_check(Arc::downgrade(self)), save, sink }).map_err(|(body, _)| body.at("error").as_str().unwrap_or("자동 튜닝을 시작하지 못했습니다").to_string())
    }

    pub(super) fn tuning_undo(&self, t: &Tuner) -> (Py, u16) {
        let mut c = lock(&self.core);
        let Some(prev) = c.settings.data.extra_get(tuning::SETTINGS_PREV_KEY).cloned() else {
            return (err(fit::NO_UNDO_TEXT), 400);
        };
        let tu = match Tuning::from_json(&prev) {
            Ok((tu, _)) => tu,
            Err(e) => return (err(format!("앞 값을 읽지 못해 되돌리지 않았습니다: {e}")), 400),
        };
        let old = c.settings.data.clone();
        let mut new = old.with_extra(tuning::SETTINGS_KEY, prev);
        if let Some(cur) = old.extra_get(tuning::SETTINGS_KEY) {
            let dir = c.settings.path.with_file_name(tuning::FOLDER);
            if let Err(e) = write_backup(&dir, "설정", &(screw_rs::settings::dumps(cur, 1) + "\n")) {
                return (err(format!("앞 값을 백업하지 못해 되돌리지 않았습니다: {}", os_text(&e))), 500);
            }
            new = new.with_extra(tuning::SETTINGS_PREV_KEY, cur.clone());
        }
        c.settings.data = new;
        if let Err(e) = c.settings.save() {
            c.settings.data = old;
            return (err(format!("설정 파일을 쓰지 못했습니다: {}", os_text(&e))), 500);
        }
        drop(c);
        t.apply(&tu);
        t.set_active(tu.clone());
        let applied = t.settle(ts::PUT_WAIT);
        eprintln!("[카메라 튜닝] 되돌리기: 저장값을 '{}' 로 바꿨습니다 (카메라에 다 걸림: {applied})", tu.name);
        (ok_with(vec![("name", tu.name.as_str().into()), ("applied", applied.into()), ("undo", true.into())]), 200)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{HandFrames, Options, REST_PREVIEW, SystemClock};
    use super::*;
    use screw_rs::gui::Action;
    use screw_rs::settings::{Json, SettingsFile, parse_json};
    use screw_rs::store;
    use screw_rs::tuning::{Kind, Knobs, Reading};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[test]
    fn seen_reads_the_result_row() {
        let res = store::loads(r#"{"found": 5, "expected": 6, "ignored": 1, "missing": 1, "read": 4, "unread": 1, "face": 3}"#).unwrap();
        assert_eq!(seen_of(res.as_dict().unwrap()), fit::Seen { found: 5, expected: 6, missing: 1, read: 4, unread: 1, face: 3 });
        let res = store::loads(r#"{"found": "x", "expected": -1, "missing": null}"#).unwrap();
        assert_eq!(seen_of(res.as_dict().unwrap()), fit::Seen::default());
    }

    #[test]
    fn check_reply_has_numbers_dots_names_and_shapes() {
        use screw_rs::draw::Shape;
        let shapes = vec![
            Shape::Circle { center: [100, 200], radius: 30, color: [0, 200, 0], thickness: 3 },
            Shape::Line { a: [1, 2], b: [3, 4], color: [255, 255, 0], thickness: 2, aa: true },
            Shape::Rect { x0: 1.0, y0: 2.5, x1: 30.0, y1: 40.0, fill: [17, 17, 17] },
            Shape::Text { x: 5.0, y: 6.5, text: "1번 +17°".into(), size: 26, color: [0, 200, 0] },
        ];
        let seen = fit::Seen { found: 5, expected: 6, missing: 1, read: 4, unread: 1, face: 0 };
        let r = check_reply(&seen, 99.5, 1.0, (1024, 768), 1234, Py::from(3i64), py_of(&shapes), true, true);
        let want = r#"{"ok": true, "found": 5, "expected": 6, "missing": 1, "read": 4, "unread": 1, "clipped": 1.0, "brightness": 99.5, "dots": {"glare": "yellow", "screws": "red", "lines": "yellow"}, "labels": {"glare": "빛 반사", "screws": "나사 5/6", "lines": "선 4/5"}, "face": 3, "k": 1234, "w": 1024, "h": 768, "shapes": [{"op": "circle", "center": [100, 200], "radius": 30, "color": [0, 200, 0], "thickness": 3}, {"op": "line", "a": [1, 2], "b": [3, 4], "color": [255, 255, 0], "thickness": 2, "aa": true}, {"op": "rect", "x0": 1.0, "y0": 2.5, "x1": 30.0, "y1": 40.0, "fill": [17, 17, 17]}, {"op": "text", "x": 5.0, "y": 6.5, "text": "1번 +17°", "size": 26, "color": [0, 200, 0]}], "undo": true}"#;
        assert_eq!(store::dumps(&r), want);
        let back = screw_rs::gui::inspect::layout::shapes_from_json(&store::dumps(r.at("shapes"))).unwrap();
        assert_eq!(back, shapes);
        let none = check_reply(&fit::Seen { found: 0, expected: 6, missing: 6, read: 0, unread: 0, face: 0 }, 20.0, 0.0, (4, 2), 1, Py::Null, Py::List(vec![]), false, true);
        assert_eq!(store::dumps(none.at("dots")), r#"{"glare": "green", "screws": "grey", "lines": "grey"}"#);
        assert_eq!(store::dumps(none.at("labels")), r#"{"glare": "빛 반사", "screws": "나사 0/6", "lines": "선"}"#);
        let off = check_reply(&fit::Seen { found: 5, expected: 6, missing: 1, read: 0, unread: 0, face: 0 }, 99.5, 1.0, (4, 2), 1, Py::Null, Py::List(vec![]), false, false);
        assert_eq!((off.at("read"), off.at("unread"), off.at("found").as_int()), (&Py::Null, &Py::Null, Some(5)));
        assert_eq!(store::dumps(off.at("dots")), r#"{"glare": "yellow", "screws": "red"}"#);
        assert_eq!(store::dumps(off.at("labels")), r#"{"glare": "빛 반사", "screws": "나사 5/6"}"#);
    }

    #[test]
    fn state_reply_before_during_and_after() {
        let t0 = Instant::now();
        assert_eq!(
            store::dumps(&state_reply(None, false, false, t0)),
            r#"{"ok": true, "running": false, "phase": "idle", "done": 0, "total": 0, "outcome": null, "error": "", "name": "", "saved": false, "restored": null, "restore_error": "", "undo": false, "seconds": 0.0, "before": null, "candidates": [], "chosen": null, "start": null, "steps": []}"#
        );
        let mut p = fit::Progress::new(t0);
        p.phase = fit::Phase::Fit;
        p.done = 5;
        p.start = fit::Start { exposure_us: Some(12000.0), gain_db: Some(4.0), gamma: None };
        p.trail = vec![(fit::Phase::Fit, Combo { exposure_us: 16667.0, gain_db: 1.15, gamma: 0.8 })];
        let k = fit::Checked { frames: 3, found: 15, expected: 15, missing: 0, read: 6, unread: 9, clipped: 0.5, brightness: 64.0, faces: fit::face_bit(1) };
        p.before = Some(k);
        assert_eq!(
            store::dumps(&state_reply(Some(&p), true, true, t0 + Duration::from_millis(2340))),
            r#"{"ok": true, "running": true, "phase": "fit", "done": 5, "total": 12, "outcome": null, "error": "", "name": "", "saved": false, "restored": null, "restore_error": "", "undo": true, "seconds": 2.3, "before": {"frames": 3, "found": 15, "expected": 15, "missing": 0, "read": 6, "unread": 9, "clipped": 0.5, "brightness": 64.0, "faces": [1]}, "candidates": [], "chosen": null, "start": {"exposure_us": 12000.0, "gain_db": 4.0, "gamma": null}, "steps": [{"phase": "fit", "exposure_us": 16667.0, "gain_db": 1.15, "gamma": 0.8}]}"#
        );
        p.trail.push((fit::Phase::Check, Combo { exposure_us: 16667.0, gain_db: 9.5, gamma: 0.8 }));
        p.phase = fit::Phase::Done;
        p.done = 12;
        p.outcome = Some(fit::Outcome::Changed);
        p.cands = vec![fit::Cand { target: 100.0, combo: Combo { exposure_us: 16667.0, gain_db: 9.5, gamma: 0.8 }, reached: true, rounds: 2, checked: fit::Checked { read: 15, unread: 0, brightness: 100.0, ..k } }];
        p.chosen = Some(0);
        p.name = "자동 튜닝 10-19 14:05".into();
        p.saved = true;
        p.ended = Some(t0 + Duration::from_secs(11));
        assert_eq!(
            store::dumps(&state_reply(Some(&p), false, true, t0 + Duration::from_secs(99))),
            r#"{"ok": true, "running": false, "phase": "done", "done": 12, "total": 12, "outcome": "changed", "error": "", "name": "자동 튜닝 10-19 14:05", "saved": true, "restored": null, "restore_error": "", "undo": true, "seconds": 11.0, "before": {"frames": 3, "found": 15, "expected": 15, "missing": 0, "read": 6, "unread": 9, "clipped": 0.5, "brightness": 64.0, "faces": [1]}, "candidates": [{"target": 100.0, "exposure_us": 16667.0, "gain_db": 9.5, "gamma": 0.8, "reached": true, "rounds": 2, "frames": 3, "found": 15, "expected": 15, "missing": 0, "read": 15, "unread": 0, "clipped": 0.5, "brightness": 100.0, "faces": [1]}], "chosen": 0, "start": {"exposure_us": 12000.0, "gain_db": 4.0, "gamma": null}, "steps": [{"phase": "fit", "exposure_us": 16667.0, "gain_db": 1.15, "gamma": 0.8}, {"phase": "check", "exposure_us": 16667.0, "gain_db": 9.5, "gamma": 0.8}]}"#
        );
        let f = fit::Progress::failed(t0, t0, "카메라 화면이 오지 않습니다", Some(Err("나중에 겁니다".into())));
        let r = state_reply(Some(&f), false, false, t0);
        assert_eq!((r.at("outcome").as_str(), r.at("error").as_str(), r.at("restored"), r.at("restore_error").as_str()), (Some("failed"), Some("카메라 화면이 오지 않습니다"), &Py::Bool(false), Some("나중에 겁니다")));
        let s = fit::Progress { outcome: Some(fit::Outcome::Stopped), restored: Some(Ok(())), ..fit::Progress::new(t0) };
        let r = state_reply(Some(&s), false, false, t0);
        assert_eq!((r.at("outcome").as_str(), r.at("restored")), (Some("stopped"), &Py::Bool(true)));
    }

    #[test]
    fn journal_lines_for_the_main_events() {
        let c = Combo { exposure_us: 16667.0, gain_db: 9.53, gamma: 0.8 };
        let k = fit::Checked { frames: 3, found: 15, expected: 15, missing: 0, read: 11, unread: 4, clipped: 0.25, brightness: 99.6, faces: fit::face_bit(1) };
        let line = |e: fit::Event| journal_line(&e);
        assert_eq!(line(fit::Event::Round { phase: fit::Phase::Fit, round: 1, target: 100.0, combo: c, frames: vec![99.0], brightness: 99.0, clipped: 0.5, next: fit::Move::Hold, ms: 1.0 }).unwrap(), "[카메라 튜닝] 자동 튜닝 밝기 맞추기 2번째 (목표 100): 노출 16.67 ms, 게인 9.5 dB, 감마 0.80 → 밝기 99.0, 꽉 찬 점 0.50%");
        assert_eq!(line(fit::Event::Set { phase: fit::Phase::CheckBefore, combo: None, target: None, checked: k }).unwrap(), "[카메라 튜닝] 자동 튜닝 검사 앞 값: 3장에서 나사 15/15, 선 11/15, 꽉 찬 점 0.25%, 밝기 99.6");
        let off = fit::Checked { read: 0, unread: 0, ..k };
        assert_eq!(line(fit::Event::Set { phase: fit::Phase::CheckBefore, combo: None, target: None, checked: off }).unwrap(), "[카메라 튜닝] 자동 튜닝 검사 앞 값: 3장에서 나사 15/15, 꽉 찬 점 0.25%, 밝기 99.6", "나사 인식");
        assert!(line(fit::Event::Set { phase: fit::Phase::Check, combo: Some(c), target: Some(100.0), checked: k }).unwrap().contains("검사 목표 100 (노출 16.67 ms, 게인 9.5 dB, 감마 0.80):"));
        assert_eq!(line(fit::Event::Finish { outcome: fit::Outcome::Changed, name: "자동 튜닝 10-19 14:05".into(), saved: true, restored: None, secs: 11.26 }).unwrap(), "[카메라 튜닝] 자동 튜닝 끝: 바꾸고 저장함 '자동 튜닝 10-19 14:05', 11.3초");
        assert_eq!(line(fit::Event::Finish { outcome: fit::Outcome::Kept, name: String::new(), saved: false, restored: Some(Ok(())), secs: 9.0 }).unwrap(), "[카메라 튜닝] 자동 튜닝 끝: 앞 값 그대로, 앞 값으로 돌려 둠, 9.0초");
        assert!(line(fit::Event::Finish { outcome: fit::Outcome::Failed("화면 없음".into()), name: String::new(), saved: false, restored: Some(Err("나중".into())), secs: 1.0 }).unwrap().contains("멈춤 (화면 없음), 앞 값으로 다 돌려 두지 못함: 나중"));
        assert!(line(fit::Event::Put { phase: fit::Phase::Fit, cmds: vec![], written: Err("거절".into()), ms: 1.0 }).unwrap().contains("값을 걸지 못했습니다: 거절"));
        assert!(line(fit::Event::Put { phase: fit::Phase::Fit, cmds: vec![], written: Ok(vec![]), ms: 1.0 }).is_none());
        assert!(line(fit::Event::Verdict { verdict: fit::Verdict::Keep }).is_none());
    }

    pub(in super::super) struct TCam(pub(in super::super) Arc<HandFrames>, pub(in super::super) Arc<Tuner>);
    impl Frames for TCam {
        fn latest_at(&self, k: u64) -> (Option<Arc<Image>>, u64, Option<Instant>) {
            self.0.latest_at(k)
        }
        fn peek_at(&self) -> (Option<Arc<Image>>, u64, Option<Instant>) {
            self.0.peek_at()
        }
        fn status(&self) -> String {
            self.0.status()
        }
        fn ok(&self) -> bool {
            self.0.ok()
        }
        fn still(&self) -> bool {
            self.0.still()
        }
        fn tuner(&self) -> Option<Arc<Tuner>> {
            Some(Arc::clone(&self.1))
        }
    }

    #[derive(Clone)]
    pub(in super::super) struct Knob(pub(in super::super) Arc<Mutex<HashMap<String, Reading>>>);

    impl Knob {
        pub(in super::super) fn new() -> Knob {
            let mut m = HashMap::new();
            let num = |k: &str, v: f64, min: f64, max: f64| Reading { key: k.into(), kind: Some(Kind::Float), readable: true, writable: true, value: Some(v), min, max, ..Reading::default() };
            let pick = |k: &str, v: &str| Reading { key: k.into(), kind: Some(Kind::Enum), readable: true, writable: true, text: Some(v.into()), entries: tuning::AUTO_MODES.iter().map(|s| s.to_string()).collect(), ..Reading::default() };
            for r in [pick("ExposureAuto", "Continuous"), num("ExposureTime", 5000.0, 9.0, 1e7), pick("GainAuto", "Continuous"), num("Gain", 0.0, 0.0, 48.0), num("Gamma", 1.0, 0.0, 3.99998)] {
                m.insert(r.key.clone(), r);
            }
            Knob(Arc::new(Mutex::new(m)))
        }
        fn num(&self, key: &str) -> f64 {
            lock(&self.0).get(key).and_then(|r| r.value).unwrap_or(f64::NAN)
        }
        pub(in super::super) fn text(&self, key: &str) -> String {
            lock(&self.0).get(key).and_then(|r| r.text.clone()).unwrap_or_default()
        }
        pub(in super::super) fn now(&self) -> (f64, f64, f64) {
            (self.num("ExposureTime"), self.num("Gain"), self.num("Gamma"))
        }
    }

    impl Knobs for Knob {
        fn knob_read(&mut self, name: &str) -> Option<Reading> {
            lock(&self.0).get(name).cloned()
        }
        fn knob_write(&mut self, name: &str, v: &FVal) -> Result<(), String> {
            let mut g = lock(&self.0);
            let Some(r) = g.get_mut(name) else { return Err("없는 기능".into()) };
            match v {
                FVal::Text(t) => r.text = Some(t.clone()),
                other => r.value = other.num(),
            }
            Ok(())
        }
    }

    const BEFORE: (f64, f64, f64) = (12_000.0, 4.0, 0.9);
    const SETTINGS: &str = r#"{"camera_tuning": {"format": "screw-rs camera-tuning 1", "name": "앞", "saved_at": "2024-10-19T10:00:00", "values": {"ExposureAuto": "Off", "ExposureTime": 12000.0, "GainAuto": "Off", "Gain": 4.0, "Gamma": 0.9}}}"#;

    struct World {
        ins: Arc<Inspector>,
        tuner: Arc<Tuner>,
        knob: Knob,
        pause: Arc<AtomicBool>,
        reopen: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        pump: Option<std::thread::JoinHandle<()>>,
        dir: PathBuf,
    }

    fn bright_of(base: f64, v: (f64, f64, f64)) -> f64 {
        (base * (v.0 / 16667.0 * 10f64.powf(v.1 / 20.0)).powf(v.2)).min(255.0)
    }

    impl World {
        fn new(name: &str, base: f64) -> World {
            let dir = std::env::temp_dir().join(format!("screw_rs_fit_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("records")).unwrap();
            std::fs::write(dir.join("settings.json"), SETTINGS).unwrap();
            let sf = SettingsFile::open(&dir.join("settings.json"), &dir).unwrap();
            let (active, warn) = Tuning::from_json(sf.data.extra_get(tuning::SETTINGS_KEY).unwrap()).unwrap();
            assert!(warn.is_empty() && active.values.len() == 5);
            let tuner = Arc::new(Tuner::new(active));
            let frames = Arc::new(HandFrames::new(true));
            let ins = Arc::new(Inspector::new(sf, Box::new(TCam(Arc::clone(&frames), Arc::clone(&tuner))), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() }));
            let knob = Knob::new();
            let (pause, reopen, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            let (t2, mut k2, p2, r2, s2) = (Arc::clone(&tuner), knob.clone(), Arc::clone(&pause), Arc::clone(&reopen), Arc::clone(&stop));
            t2.opened(&mut k2, Instant::now());
            let pump = std::thread::spawn(move || {
                while !s2.load(Ordering::SeqCst) {
                    if r2.swap(false, Ordering::SeqCst) {
                        t2.closed();
                        t2.opened(&mut k2, Instant::now());
                    }
                    if !p2.load(Ordering::SeqCst) {
                        let v = bright_of(base, k2.now()).round().clamp(0.0, 255.0) as u8;
                        frames.put(Image { w: 10, h: 10, bgr: vec![v; 300] }, "연결됨");
                        t2.tick(&mut k2, Instant::now());
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            });
            let w = World { ins, tuner, knob, pause, reopen, stop, pump: Some(pump), dir };
            assert_eq!(w.knob.now(), BEFORE);
            let t0 = Instant::now();
            while w.ins.cam.peek_at().0.is_none() {
                assert!(t0.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(1));
            }
            w
        }

        fn ask(&self, path: &str) -> (Py, u16) {
            self.ins.act_status(&Action::new(path, store::loads("{}").unwrap()))
        }

        fn start(&self, mode: fit::Mode, check: CheckFn) -> Result<usize, (Py, u16)> {
            self.ins.fit_begin(&self.tuner, mode, FitParts { check, save: real_save(Arc::downgrade(&self.ins)), sink: Box::new(|_| {}) })
        }

        fn wait(&self) -> Py {
            let t0 = Instant::now();
            loop {
                let (st, code) = self.ask("/api/tuning/fit/state");
                assert_eq!(code, 200);
                if st.at("running") == &Py::Bool(false) {
                    return st;
                }
                assert!(t0.elapsed() < Duration::from_secs(60), "끝나지 않는다: {}", store::dumps(&st));
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn file_text(&self) -> String {
            std::fs::read_to_string(self.dir.join("settings.json")).unwrap()
        }

        fn file_key(&self, key: &str) -> Option<Json> {
            parse_json(&self.file_text()).unwrap().get(key).cloned()
        }

        fn assert_idle(&self) {
            assert!(!self.tuner.fitting() && !self.tuner.searching() && !self.ins.busy());
            assert!(self.tuner.saved(), "live {:?} / active {:?}", self.tuner.live(), self.tuner.active());
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(h) = self.pump.take() {
                let _ = h.join();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    pub(in super::super) fn seen_by(img: &Image) -> fit::Seen {
        let b = screw_rs::camera::brightness(img).unwrap_or(0.0);
        let read = if (70.0..=132.0).contains(&b) {
            4
        } else if (53.0..=146.0).contains(&b) {
            2
        } else {
            0
        };
        fit::Seen { found: 4, expected: 4, missing: 0, read, unread: 4 - read, face: 0 }
    }

    fn plain_check() -> CheckFn {
        Box::new(|img| Ok(seen_by(img)))
    }

    fn check_with(n: usize, mut f: impl FnMut() -> Result<(), String> + Send + 'static) -> CheckFn {
        let count = AtomicUsize::new(0);
        Box::new(move |img| {
            if count.fetch_add(1, Ordering::SeqCst) + 1 == n {
                f()?;
            }
            Ok(seen_by(img))
        })
    }

    #[test]
    fn a_change_is_written_saved_and_can_be_undone_twice() {
        let w = World::new("change", 57.0);
        let text0 = w.file_text();
        let block0 = w.file_key(tuning::SETTINGS_KEY).unwrap();
        assert!(w.file_key(tuning::SETTINGS_PREV_KEY).is_none());
        assert_eq!(w.ask("/api/tuning/fit/state").0.at("undo"), &Py::Bool(false));
        assert_eq!(w.ask("/api/tuning/undo"), (err(fit::NO_UNDO_TEXT), 400));
        assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE));

        assert_eq!(w.start(fit::Mode::Save, plain_check()).unwrap(), 12);
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("saved"), st.at("restored"), st.at("chosen"), st.at("undo")), (Some("changed"), &Py::Bool(true), &Py::Null, &Py::from(0i64), &Py::Bool(true)), "{}", store::dumps(&st));
        assert_eq!((st.at("phase").as_str(), st.at("done"), st.at("total")), (Some("done"), &Py::from(12i64), &Py::from(12i64)));
        let name = st.at("name").as_str().unwrap().to_string();
        assert!(name.starts_with("자동 튜닝 ") && name.chars().count() == "자동 튜닝 10-19 14:05".chars().count(), "{name}");
        assert_eq!((st.at("before").at("read"), st.at("candidates").as_list().unwrap()[0].at("read")), (&Py::from(6i64), &Py::from(12i64)));
        w.assert_idle();
        let chosen = w.knob.now();
        assert_eq!((chosen.0, chosen.2, w.knob.text("ExposureAuto"), w.knob.text("GainAuto")), (16667.0, 0.8, "Off".to_string(), "Off".to_string()));
        assert!(chosen.1 > 4.0 && chosen.1 <= 8.0, "{chosen:?}");
        let block1 = w.file_key(tuning::SETTINGS_KEY).unwrap();
        assert_eq!(block1.get("name"), Some(&Json::Str(name.clone())));
        assert_eq!(block1.get("format"), Some(&Json::Str(tuning::FORMAT.into())));
        let vals = block1.get("values").unwrap();
        assert_eq!((vals.get("ExposureAuto"), vals.get("ExposureTime"), vals.get("GainAuto"), vals.get("Gain"), vals.get("Gamma")), (Some(&Json::Str("Off".into())), Some(&Json::Float(16667.0)), Some(&Json::Str("Off".into())), Some(&Json::Float(chosen.1)), Some(&Json::Float(0.8))));
        assert_eq!(w.file_key(tuning::SETTINGS_PREV_KEY), Some(block0.clone()));
        let bdir = w.dir.join(tuning::FOLDER).join(tuning::BACKUP_FOLDER);
        let backups: Vec<PathBuf> = std::fs::read_dir(&bdir).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(backups.len(), 1);
        assert!(backups[0].file_name().unwrap().to_string_lossy().starts_with("설정-"));
        assert_eq!(parse_json(&std::fs::read_to_string(&backups[0]).unwrap()).unwrap(), block0);
        assert_eq!((w.tuner.active().name, w.tuner.active().num("ExposureTime")), (name.clone(), Some(16667.0)));
        let text1 = w.file_text();

        let (r, code) = w.ask("/api/tuning/undo");
        assert_eq!((code, store::dumps(&r)), (200, r#"{"ok": true, "name": "앞", "applied": true, "undo": true}"#.to_string()));
        assert_eq!((w.file_key(tuning::SETTINGS_KEY), w.file_key(tuning::SETTINGS_PREV_KEY)), (Some(block0.clone()), Some(block1.clone())));
        assert_eq!(w.knob.now(), BEFORE);
        assert_eq!(w.tuner.active().name, "앞");
        w.assert_idle();
        let (r, code) = w.ask("/api/tuning/undo");
        assert_eq!((code, r.at("name").as_str(), r.at("applied")), (200, Some(name.as_str()), &Py::Bool(true)));
        assert_eq!(w.file_text(), text1, "두 번 되돌리면 파일이 글자까지 같다");
        assert_eq!(w.knob.now(), chosen);
        assert_eq!(w.tuner.active().name, name);
        w.assert_idle();
        let backed = |bdir: &PathBuf| -> Vec<Json> { std::fs::read_dir(bdir).unwrap().map(|e| parse_json(&std::fs::read_to_string(e.unwrap().path()).unwrap()).unwrap()).collect() };
        let b = backed(&bdir);
        assert_eq!(b.len(), 3);
        assert_eq!((b.iter().filter(|x| **x == block0).count(), b.iter().filter(|x| **x == block1).count()), (2, 1));
        assert_eq!(lock(&w.ins.core).settings.data.extra_get(tuning::SETTINGS_PREV_KEY), Some(&block0));

        assert_eq!(w.ask("/api/tuning/undo").1, 200);
        assert_eq!((w.file_key(tuning::SETTINGS_KEY), w.file_key(tuning::SETTINGS_PREV_KEY)), (Some(block0.clone()), Some(block1.clone())));
        let (r, code) = w.ask("/api/tuning/save");
        assert_eq!(code, 200, "{}", store::dumps(&r));
        assert_eq!(w.file_key(tuning::SETTINGS_PREV_KEY), Some(block0.clone()));
        assert_ne!(w.file_key(tuning::SETTINGS_KEY), Some(block1.clone()));
        assert!(backed(&bdir).contains(&block1), "자동 튜닝 값이 설정 파일에서 빠져도 백업에 있다");
    }

    #[test]
    fn a_hand_change_is_reverted_alone_and_a_hand_save_is_named_and_says_undo() {
        let w = World::new("hand", 85.0);
        let set = |k: &str, v: f64| w.ins.act_status(&Action::new("/api/tuning/set", store::loads(&format!(r#"{{"key": "{k}", "value": {v}}}"#)).unwrap())).1;
        assert_eq!(set("Gain", 8.0), 200);
        assert!(w.tuner.settle(Duration::from_secs(5)));
        assert_eq!(w.knob.num("Gain"), 8.0);
        assert!(!w.tuner.saved());
        let writes = w.tuner.view_rows(Instant::now()).writes;
        let revert = || w.ins.act_status(&Action::new("/api/tuning/revert", store::loads(r#"{"changed_only": true}"#).unwrap()));
        let (r, code) = revert();
        assert_eq!((code, r.at("applied"), r.at("commands")), (200, &Py::Bool(true), &Py::from(1usize)), "{}", store::dumps(&r));
        assert_eq!(w.knob.now(), BEFORE);
        assert_eq!(w.tuner.view_rows(Instant::now()).writes, writes + 1, "바뀐 값 하나만 걸었다");
        w.assert_idle();
        let (r, _) = revert();
        assert_eq!((r.at("applied"), r.at("commands")), (&Py::Bool(true), &Py::from(0usize)));
        assert_eq!(set("Gain", 7.0), 200);
        assert!(w.tuner.settle(Duration::from_secs(5)));
        let writes = w.tuner.view_rows(Instant::now()).writes;
        let (r, code) = w.ask("/api/tuning/revert");
        assert_eq!((code, store::dumps(&r)), (200, r#"{"ok": true}"#.to_string()));
        assert!(w.tuner.settle(Duration::from_secs(5)));
        assert_eq!(w.knob.now(), BEFORE);
        assert!(w.tuner.view_rows(Instant::now()).writes > writes + 1, "다른 값 하나만이 아니라 모두 걸었다");
        assert!(w.tuner.saved());
        w.assert_idle();
        assert_eq!(w.file_key(tuning::SETTINGS_PREV_KEY), None);
        let block0 = w.file_key(tuning::SETTINGS_KEY).unwrap();
        assert_eq!(set("Gain", 9.0), 200);
        let (r, code) = w.ins.act_status(&Action::new("/api/tuning/save", store::loads(r#"{"hand": true}"#).unwrap()));
        assert_eq!((code, r.at("undo")), (200, &Py::Bool(true)), "{}", store::dumps(&r));
        let block1 = w.file_key(tuning::SETTINGS_KEY).unwrap();
        let name = block1.get("name").and_then(|n| if let Json::Str(s) = n { Some(s.clone()) } else { None }).unwrap();
        assert!(name.starts_with("손 튜닝 ") && name.chars().count() == "손 튜닝 10-20 09:05".chars().count(), "{name}");
        assert_eq!(block1.get("values").and_then(|v| v.get("Gain")).and_then(Json::num), Some(9.0));
        assert_eq!(w.file_key(tuning::SETTINGS_PREV_KEY), Some(block0));
        assert_eq!((w.tuner.active().name, w.knob.num("Gain")), (name.clone(), 9.0));
        w.assert_idle();
        let (r, code) = w.ask("/api/tuning/save");
        assert_eq!((code, r.at("undo")), (200, &Py::Bool(true)));
        assert_eq!(w.tuner.active().name, name);
        assert_eq!(w.start(fit::Mode::Trial, plain_check()).unwrap(), 12);
        let st = w.wait();
        assert_eq!((st.at("start").at("exposure_us").finite_num(), st.at("start").at("gain_db").finite_num(), st.at("start").at("gamma").finite_num()), (Some(12_000.0), Some(9.0), Some(0.9)));
        let steps = st.at("steps").as_list().unwrap();
        assert!(!steps.is_empty() && steps.len() <= fit::TRAIL_MAX, "{}", store::dumps(&st));
        assert_eq!((steps[0].at("phase").as_str(), steps[0].at("exposure_us").finite_num(), steps[0].at("gamma").finite_num()), (Some("fit"), Some(16667.0), Some(0.8)));
        assert_eq!(w.knob.num("Gain"), 9.0, "시험은 앞 값으로 돌려 둔다");
    }

    #[test]
    fn equal_results_keep_everything_as_it_was() {
        let w = World::new("keep", 85.0);
        let text0 = w.file_text();
        assert_eq!(w.start(fit::Mode::Save, plain_check()).unwrap(), 12);
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("saved"), st.at("restored"), st.at("chosen"), st.at("name").as_str(), st.at("undo")), (Some("kept"), &Py::Bool(false), &Py::Bool(true), &Py::Null, Some(""), &Py::Bool(false)), "{}", store::dumps(&st));
        assert_eq!((w.file_text(), w.knob.now()), (text0, BEFORE));
        assert!(!w.dir.join(tuning::FOLDER).exists(), "백업도 만들지 않는다");
        assert_eq!(w.tuner.active().name, "앞");
        w.assert_idle();
    }

    #[test]
    fn a_worse_candidate_and_a_trial_leave_the_settings_alone() {
        let w = World::new("worse", 57.0);
        let text0 = w.file_text();
        let only_dark: CheckFn = Box::new(|img| {
            let b = screw_rs::camera::brightness(img).unwrap_or(0.0);
            let read = if (60.0..=70.0).contains(&b) { 4 } else { 1 };
            Ok(fit::Seen { found: 4, expected: 4, missing: 0, read, unread: 4 - read, face: 0 })
        });
        w.start(fit::Mode::Save, only_dark).unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("restored")), (Some("kept"), &Py::Bool(true)), "{}", store::dumps(&st));
        assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE));
        w.assert_idle();
        w.start(fit::Mode::Save, Box::new(|_| Ok(fit::Seen { found: 0, expected: 4, missing: 4, read: 0, unread: 0, face: 0 }))).unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("restored")), (Some("no_product"), &Py::Bool(true)));
        assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE));
        w.assert_idle();
        w.start(fit::Mode::Trial, plain_check()).unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("saved"), st.at("restored"), st.at("chosen")), (Some("changed"), &Py::Bool(false), &Py::Bool(true), &Py::from(0i64)));
        assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE));
        w.assert_idle();
        let writes = w.tuner.view(Instant::now()).writes;
        w.start(fit::Mode::Dry, plain_check()).unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("restored")), (Some("kept"), &Py::Null));
        assert_eq!((w.tuner.view(Instant::now()).writes, w.file_text(), w.knob.now()), (writes, text0, BEFORE));
        w.assert_idle();
    }

    #[test]
    fn requests_are_refused_while_a_fit_runs_and_a_fit_does_not_start_over_other_work() {
        let w = World::new("busy", 57.0);
        assert!(w.tuner.fit_begin());
        for path in [
            "/api/tuning/set",
            "/api/tuning/size",
            "/api/tuning/save",
            "/api/tuning/revert",
            "/api/tuning/reset",
            "/api/tuning/files",
            "/api/tuning/file/save",
            "/api/tuning/file/load",
            "/api/tuning/test",
            "/api/tuning/search/plan",
            "/api/tuning/search/start",
            "/api/tuning/search/cancel",
            "/api/tuning/search/apply",
            "/api/tuning/check",
            "/api/tuning/fit/start",
            "/api/tuning/undo",
        ] {
            assert_eq!(w.ask(path), (err(fit::RUNNING_TEXT), 409), "{path}");
        }
        assert!(!w.tuner.search_cancelled(), "자동 찾기의 멈춤 주소는 자동 튜닝을 멈추지 않는다");
        assert_eq!(w.ask("/api/capture"), (err(ts::BUSY_TEXT), 200));
        assert_eq!(w.ask("/api/define/draft/camera"), (err(ts::BUSY_TEXT), 409));
        assert!(!w.ins.busy());
        let mut k = u64::MAX;
        assert_eq!(w.ins.step(&mut k), REST_PREVIEW);
        let (st, code) = w.ask("/api/tuning/fit/state");
        assert_eq!((code, st.at("running"), st.at("phase").as_str()), (200, &Py::Bool(true), Some("idle")));
        assert_eq!(w.ask("/api/tuning/fit/stop"), (ok_with(vec![("running", Py::Bool(true))]), 200));
        assert!(w.tuner.search_cancelled());
        w.tuner.fit_end();
        assert!(w.tuner.fit_begin());
        w.tuner.fit_end();
        assert_eq!(w.ask("/api/tuning/fit/stop"), (ok_with(vec![("running", Py::Bool(false))]), 200));
        assert!(!w.tuner.search_cancelled());

        assert_eq!(w.ask("/api/tuning/fit/start"), (err(logic::NO_MODEL_TEXT), 503));
        assert_eq!(w.ask("/api/tuning/check"), (err(logic::NO_MODEL_TEXT), 503));
        assert!(!w.tuner.searching());

        assert!(w.tuner.search_begin());
        for path in ["/api/tuning/fit/start", "/api/tuning/check", "/api/tuning/undo", "/api/tuning/fit/stop"] {
            assert_eq!(w.ask(path), (err(ts::RUNNING_TEXT), 409), "{path}");
        }
        assert_eq!(w.start(fit::Mode::Save, plain_check()), Err((err(ts::RUNNING_TEXT), 409)));
        assert_eq!(w.ask("/api/tuning/fit/state").1, 200);
        assert!(w.tuner.searching() && !w.tuner.fitting());
        w.tuner.search_end();

        {
            let _busy = w.ins.hold_busy().unwrap();
            assert_eq!(w.start(fit::Mode::Save, plain_check()), Err((err(logic::BUSY_TEXT), 409)));
            assert!(!w.tuner.searching() && !w.tuner.fitting());
            assert_eq!(w.ask("/api/tuning/check"), (err(logic::BUSY_TEXT), 409));
        }
        let gate = Arc::new(AtomicBool::new(false));
        let g2 = Arc::clone(&gate);
        w.start(
            fit::Mode::Save,
            check_with(1, move || {
                while !g2.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(())
            }),
        )
        .unwrap();
        assert_eq!(w.start(fit::Mode::Save, plain_check()), Err((err(fit::RUNNING_TEXT), 409)));
        assert_eq!(w.ask("/api/tuning/fit/start"), (err(fit::RUNNING_TEXT), 409));
        assert_eq!(w.ask("/api/capture"), (err(ts::BUSY_TEXT), 200));
        assert_eq!(w.ask("/api/tuning/fit/stop").1, 200);
        gate.store(true, Ordering::SeqCst);
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("restored")), (Some("stopped"), &Py::Null), "{}", store::dumps(&st));
        assert_eq!(w.knob.now(), BEFORE);
        w.assert_idle();
        assert_ne!(w.ask("/api/capture").0, err(ts::BUSY_TEXT));
    }

    #[test]
    fn stop_error_and_panic_in_the_middle_put_the_values_back() {
        let w = World::new("fail", 57.0);
        let text0 = w.file_text();
        let t2 = Arc::clone(&w.tuner);
        w.start(
            fit::Mode::Save,
            check_with(5, move || {
                t2.search_cancel();
                Ok(())
            }),
        )
        .unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("restored"), st.at("saved")), (Some("stopped"), &Py::Bool(true), &Py::Bool(false)), "{}", store::dumps(&st));
        assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE));
        w.assert_idle();
        let t2 = Arc::clone(&w.tuner);
        w.start(
            fit::Mode::Save,
            check_with(6, move || {
                t2.search_cancel();
                Ok(())
            }),
        )
        .unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("restored"), st.at("saved"), st.at("name").as_str()), (Some("stopped"), &Py::Bool(true), &Py::Bool(false), Some("")), "{}", store::dumps(&st));
        assert_eq!(st.at("candidates").as_list().map(|c| c.len()), Some(1), "후보까지 검사했다");
        assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE));
        assert!(!w.dir.join(tuning::FOLDER).exists(), "백업도 쓰지 않았다");
        w.assert_idle();
        for (n, restored) in [(2, Py::Null), (4, Py::Bool(true))] {
            w.start(fit::Mode::Save, check_with(n, || Err("가짜 검사 오류".into()))).unwrap();
            let st = w.wait();
            assert_eq!((st.at("outcome").as_str(), st.at("error").as_str(), st.at("restored")), (Some("failed"), Some("가짜 검사 오류"), &restored), "{n}");
            assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE), "{n}");
            w.assert_idle();
        }
        w.start(fit::Mode::Save, check_with(5, || panic!("시험이 일부러 낸 오류"))).unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("error").as_str(), st.at("restored"), st.at("phase").as_str()), (Some("failed"), Some("자동 튜닝 안에서 오류가 났습니다"), &Py::Bool(true), Some("done")));
        assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE));
        w.assert_idle();
        let (r2, t2) = (Arc::clone(&w.reopen), Arc::clone(&w.tuner));
        w.start(
            fit::Mode::Save,
            check_with(4, move || {
                let opens = t2.opens();
                r2.store(true, Ordering::SeqCst);
                while t2.opens() == opens {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(())
            }),
        )
        .unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("error").as_str(), st.at("restored")), (Some("failed"), Some(REOPENED_TEXT), &Py::Bool(true)), "{}", store::dumps(&st));
        assert_eq!((w.file_text(), w.knob.now()), (text0.clone(), BEFORE));
        w.assert_idle();
        w.start(fit::Mode::Save, plain_check()).unwrap();
        assert_eq!(w.wait().at("outcome").as_str(), Some("changed"));
        w.assert_idle();
    }

    #[test]
    fn closing_the_program_waits_until_the_fit_has_put_the_values_back() {
        let w = World::new("close", 57.0);
        let text0 = w.file_text();
        let t2 = Arc::clone(&w.tuner);
        let reached = Arc::new(AtomicBool::new(false));
        let r2 = Arc::clone(&reached);
        w.start(
            fit::Mode::Save,
            check_with(5, move || {
                r2.store(true, Ordering::SeqCst);
                while !t2.search_cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(())
            }),
        )
        .unwrap();
        let t0 = Instant::now();
        while !reached.load(Ordering::SeqCst) {
            assert!(t0.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_ne!(w.knob.now(), BEFORE, "걸어 보는 값이 걸려 있다");
        w.ins.stop();
        assert!(!w.tuner.fitting() && !w.tuner.searching());
        assert_eq!((w.file_text(), w.knob.now()), (text0, BEFORE));
        let st = w.ask("/api/tuning/fit/state").0;
        assert_eq!((st.at("outcome").as_str(), st.at("restored"), st.at("saved")), (Some("stopped"), &Py::Bool(true), &Py::Bool(false)), "{}", store::dumps(&st));
    }

    #[test]
    fn a_stream_break_fails_the_fit_and_the_old_values_are_written_when_the_camera_returns() {
        let w = World::new("gone", 57.0);
        let text0 = w.file_text();
        let p2 = Arc::clone(&w.pause);
        w.start(
            fit::Mode::Save,
            check_with(4, move || {
                p2.store(true, Ordering::SeqCst);
                Ok(())
            }),
        )
        .unwrap();
        let st = w.wait();
        assert_eq!((st.at("outcome").as_str(), st.at("error").as_str(), st.at("restored"), st.at("saved")), (Some("failed"), Some("카메라 화면이 오지 않습니다"), &Py::Bool(false), &Py::Bool(false)), "{}", store::dumps(&st));
        assert!(st.at("restore_error").as_str().unwrap().contains("다시 화면을 보내면"));
        assert!(!w.tuner.fitting() && !w.tuner.searching());
        assert_eq!(w.file_text(), text0);
        assert_ne!(w.knob.now(), BEFORE);
        assert!(w.tuner.view(Instant::now()).pending > 0);
        assert!(w.tuner.saved(), "지금 건 튜닝(live)은 앞의 것으로 돌려 두었다");
        w.pause.store(false, Ordering::SeqCst);
        assert!(w.tuner.settle(Duration::from_secs(5)));
        let t0 = Instant::now();
        while w.knob.now() != BEFORE {
            assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", w.knob.now());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(w.tuner.active().name, "앞");
    }
}
