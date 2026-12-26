//! 카메라 튜닝 요청(/api/tuning/...)을 처리한다.
//! 값 걸기, 사진 크기, 저장과 되돌리기, 튜닝 파일 저장과 불러오기, 시험 검사,
//! 조합 탐색의 시작과 멈춤과 적용.

use super::{Frames, Inspector, Loaded, lock, os_text};
use crate::inspector::conv::json_from_py;
use crate::inspector::logic::{self, err, ok_with};
use screw_rs::settings::{Json, local_stamp, write_atomic};
use screw_rs::store::{Dict, Py};
use screw_rs::cv::Image;
use screw_rs::tuning::{self, FVal, Tuner, Tuning};
use screw_rs::tuning_search::{self as ts, Rig, RigError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const FRESH_WAIT: Duration = Duration::from_millis(3500);
const TEST_LIST_MAX: usize = 60;
pub(super) const SETTLE_WAIT: Duration = Duration::from_millis(500);
const REVERT_WAIT: Duration = Duration::from_millis(500);

pub(super) fn write_backup(dir: &Path, what: &str, text: &str) -> std::io::Result<String> {
    let bdir = dir.join(tuning::BACKUP_FOLDER);
    std::fs::create_dir_all(&bdir)?;
    let stamp = local_stamp();
    let mut name = tuning::backup_name(what, &stamp);
    let mut n = 2;
    while bdir.join(&name).exists() {
        name = tuning::backup_name(what, &format!("{stamp}-{n}"));
        n += 1;
    }
    write_atomic(&bdir.join(&name), text)?;
    Ok(format!("{}/{name}", tuning::BACKUP_FOLDER))
}

fn now_iso() -> String {
    screw_rs::store::DateTime::now_local().iso_seconds()
}

impl Inspector {
    fn tune_dir(&self) -> PathBuf {
        lock(&self.core).settings.path.with_file_name(tuning::FOLDER)
    }

    fn tune_snapshot(t: &Tuner, name: &str) -> Result<Tuning, String> {
        let readings = t.fresh(FRESH_WAIT).ok_or("카메라에서 값을 읽지 못해 저장하지 않았습니다 (카메라가 화면을 보내는지 보세요)")?;
        let snap = tuning::snapshot(&readings, name);
        if snap.is_empty() {
            return Err("카메라에서 읽은 값이 없어 저장하지 않았습니다".into());
        }
        Ok(snap)
    }

    pub(super) fn tuning_act(&self, path: &str, data: &Dict) -> (Py, u16) {
        let Some(t) = self.cam.tuner() else { return (err(tuning::NOT_TUNABLE_TEXT), 400) };
        if path == "/api/tuning/fit/state" {
            return (self.fit_state(&t), 200);
        }
        if t.fitting() {
            return match path {
                "/api/tuning/fit/stop" => {
                    t.search_cancel();
                    (ok_with(vec![("running", Py::Bool(t.fitting()))]), 200)
                }
                _ => (err(screw_rs::tuning_fit::RUNNING_TEXT), 409),
            };
        }
        if t.searching() && !matches!(path, "/api/tuning/search/cancel" | "/api/tuning/files") {
            return (err(ts::RUNNING_TEXT), 409);
        }
        let body = json_from_py(&Py::Dict(data.clone()));
        match path {
            "/api/tuning/set" => match tuning::parse_set(&body).and_then(|(k, v)| t.set(&k, v)) {
                Ok(()) => (ok_with(vec![]), 200),
                Err(e) => (err(e), 400),
            },
            "/api/tuning/size" => {
                let dim = |k: &str| data.at(k).finite_num().filter(|v| v.fract() == 0.0 && *v >= 0.0 && *v <= f64::from(u32::MAX)).map(|v| v as u32);
                match (dim("w"), dim("h")) {
                    (Some(w), Some(h)) => match t.size(w, h) {
                        Ok(()) => (ok_with(vec![]), 200),
                        Err(e) => (err(e), 400),
                    },
                    _ => (err("사진 크기는 가로와 세로를 정수로 주세요"), 400),
                }
            }
            "/api/tuning/save" => self.tuning_save(&t, matches!(data.at("hand"), Py::Bool(true))),
            "/api/tuning/revert" if !matches!(data.at("changed_only"), Py::Bool(true)) => {
                t.apply(&t.active());
                (ok_with(vec![]), 200)
            }
            "/api/tuning/revert" => {
                let commands = t.revert();
                let applied = t.connected() && t.settle(REVERT_WAIT);
                (ok_with(vec![("applied", applied.into()), ("commands", commands.into())]), 200)
            }
            "/api/tuning/reset" => {
                t.reset();
                (ok_with(vec![]), 200)
            }
            "/api/tuning/files" => (ok_with(vec![("names", Py::List(self.tuning_names().into_iter().map(Py::from).collect()))]), 200),
            "/api/tuning/file/save" => self.tuning_file_save(&t, data.at("name").as_str().unwrap_or("")),
            "/api/tuning/file/load" => self.tuning_file_load(&t, data.at("name").as_str().unwrap_or("")),
            "/api/tuning/test" => self.tuning_test(&t),
            "/api/tuning/search/plan" => match self.search_plan(&t) {
                Ok(p) => (plan_reply(&p), 200),
                Err(e) => (err(e), 503),
            },
            "/api/tuning/search/start" => self.search_start(&t),
            "/api/tuning/search/cancel" => {
                t.search_cancel();
                (ok_with(vec![("running", Py::Bool(t.searching()))]), 200)
            }
            "/api/tuning/search/apply" => search_apply(&t, data.at("row").finite_num()),
            "/api/tuning/check" => self.tuning_check(),
            "/api/tuning/fit/start" => self.fit_start(&t),
            "/api/tuning/fit/stop" => (ok_with(vec![("running", Py::Bool(false))]), 200),
            "/api/tuning/undo" => self.tuning_undo(&t),
            _ => (err(format!("없는 주소입니다: {}", logic::head(path, 80))), 404),
        }
    }

    fn tuning_names(&self) -> Vec<String> {
        let names = std::fs::read_dir(self.tune_dir())
            .map(|rd| rd.filter_map(|e| e.ok()).filter(|e| e.path().is_file()).filter_map(|e| e.file_name().into_string().ok()).collect())
            .unwrap_or_default();
        tuning::list_names(names)
    }

    fn tuning_save(&self, t: &Tuner, hand: bool) -> (Py, u16) {
        let name = hand.then(|| {
            let n = self.clock.now();
            screw_rs::tuning_fit::hand_name(n.month, n.day, n.hour, n.minute)
        });
        if t.connected() {
            t.settle(SETTLE_WAIT);
        }
        match self.tuning_store(t, name.as_deref()) {
            Ok((n, backup)) => (ok_with(vec![("saved", Py::from(n)), ("backup", Py::from(backup)), ("undo", self.undo_ready().into())]), 200),
            Err((e, code)) => (err(e), code),
        }
    }

    pub(super) fn tuning_store(&self, t: &Tuner, name: Option<&str>) -> Result<(usize, String), (String, u16)> {
        let live_name = t.live().name;
        let snap = Self::tune_snapshot(t, name.unwrap_or(&live_name)).map_err(|e| (e, 503))?;
        let dir = self.tune_dir();
        let stamp = now_iso();
        let mut c = lock(&self.core);
        let mut backup = String::new();
        let before = c.settings.data.extra_get(tuning::SETTINGS_KEY).cloned();
        if let Some(prev) = &before {
            let text = screw_rs::settings::dumps(prev, 1) + "\n";
            match write_backup(&dir, "설정", &text) {
                Ok(name) => backup = name,
                Err(e) => return Err((format!("앞 값을 백업하지 못해 저장하지 않았습니다: {}", os_text(&e)), 500)),
            }
        }
        let old = c.settings.data.clone();
        let mut new = old.with_extra(tuning::SETTINGS_KEY, snap.to_json(&stamp));
        if let Some(prev) = before {
            new = new.with_extra(tuning::SETTINGS_PREV_KEY, prev);
        }
        c.settings.data = new;
        if let Err(e) = c.settings.save() {
            c.settings.data = old;
            return Err((format!("설정 파일을 쓰지 못했습니다: {}", os_text(&e)), 500));
        }
        drop(c);
        let n = snap.values.len();
        t.set_active(snap);
        Ok((n, backup))
    }

    fn tuning_file_save(&self, t: &Tuner, name: &str) -> (Py, u16) {
        let name = match tuning::valid_name(name) {
            Ok(n) => n,
            Err(e) => return (err(e), 400),
        };
        let snap = match Self::tune_snapshot(t, &name) {
            Ok(s) => s,
            Err(e) => return (err(e), 503),
        };
        let dir = self.tune_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return (err(format!("튜닝 폴더를 만들지 못했습니다: {}", os_text(&e))), 500);
        }
        let file = dir.join(format!("{name}.json"));
        let mut backup = String::new();
        if let Ok(old) = std::fs::read_to_string(&file) {
            match write_backup(&dir, &name, &old) {
                Ok(b) => backup = b,
                Err(e) => return (err(format!("앞 파일을 백업하지 못해 저장하지 않았습니다: {}", os_text(&e))), 500),
            }
        }
        if let Err(e) = write_atomic(&file, &snap.to_text(&now_iso())) {
            return (err(format!("튜닝 파일을 쓰지 못했습니다: {}", os_text(&e))), 500);
        }
        (ok_with(vec![("name", Py::from(name)), ("saved", Py::from(snap.values.len())), ("backup", Py::from(backup))]), 200)
    }

    fn tuning_file_load(&self, t: &Tuner, name: &str) -> (Py, u16) {
        let name = match tuning::valid_name(name) {
            Ok(n) => n,
            Err(e) => return (err(e), 400),
        };
        let file = self.tune_dir().join(format!("{name}.json"));
        let text = match std::fs::read_to_string(&file) {
            Ok(s) => s,
            Err(e) => return (err(format!("튜닝 파일을 읽지 못했습니다 ({name}): {}", os_text(&e))), 404),
        };
        match Tuning::from_text(&text) {
            Ok((mut tu, warn)) => {
                tu.name = name.clone();
                t.apply(&tu);
                (ok_with(vec![("name", Py::from(name)), ("values", Py::from(tu.values.len())), ("warnings", Py::List(warn.into_iter().map(Py::from).collect()))]), 200)
            }
            Err(e) => (err(e), 400),
        }
    }

    fn tuning_test(&self, t: &Tuner) -> (Py, u16) {
        let (img, _, at) = self.cam.peek_at();
        let (max_age, conf) = {
            let c = lock(&self.core);
            (c.settings.data.max_frame_age, c.settings.data.conf)
        };
        let Some(img) = img.filter(|_| !super::too_old(self.cam.still(), at.map(|t| t.elapsed().as_secs_f64()), max_age)) else {
            return (err(logic::NO_CAMERA_TEXT), 503);
        };
        let mut g = lock(&self.det);
        let Some(l) = g.as_mut() else { return (err(logic::NO_MODEL_TEXT), 503) };
        l.det.conf = conf as f32;
        let t0 = Instant::now();
        let dets = match l.det.detect(&img) {
            Ok(d) => d,
            Err(e) => return (err(format!("인식 시험 오류: {e}")), 500),
        };
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let model = l.name.clone();
        drop(g);
        t.note_model_ms(ms);
        let mut confs: Vec<f64> = dets.iter().map(|d| f64::from(d.conf)).filter(|c| *c >= conf).collect();
        confs.sort_by(|a, b| b.total_cmp(a));
        let found = confs.len();
        confs.truncate(TEST_LIST_MAX);
        let round = |x: f64| (x * 1000.0).round() / 1000.0;
        (
            ok_with(vec![
                ("found", Py::from(found)),
                ("confs", Py::List(confs.into_iter().map(|c| Py::from(round(c))).collect())),
                ("conf", Py::from(conf)),
                ("ms", Py::from(round(ms))),
                ("model", Py::from(model)),
                ("size", Py::List(vec![Py::from(img.w), Py::from(img.h)])),
            ]),
            200,
        )
    }

    pub(super) fn tuning_record(&self) -> Option<Json> {
        let t: Arc<Tuner> = self.cam.tuner()?;
        let stats = self.cam.info().map(|i| i.stats).unwrap_or_default();
        Some(t.record(stats.exposure_ms.map(|ms| ms * 1000.0), stats.gain_db))
    }
}

fn plan_reply(p: &ts::Plan) -> Py {
    let uniq = |f: &dyn Fn(&ts::Combo) -> f64| {
        let mut v: Vec<f64> = vec![];
        for c in &p.combos {
            let x = f(c);
            if !v.contains(&x) {
                v.push(x);
            }
        }
        Py::List(v.into_iter().map(Py::Float).collect())
    };
    ok_with(vec![
        ("total", Py::from(p.combos.len())),
        ("estimate_s", Py::Float((p.estimate.as_secs_f64() * 10.0).round() / 10.0)),
        ("exposures_ms", uniq(&|c| c.exposure_us / 1000.0)),
        ("gains_db", uniq(&|c| c.gain_db)),
        ("gammas", uniq(&|c| c.gamma)),
    ])
}

fn search_apply(t: &Tuner, row: Option<f64>) -> (Py, u16) {
    let Some(p) = t.search().filter(|p| !p.running()) else { return (err("자동 찾기 결과가 없습니다"), 400) };
    let Some(o) = row.filter(|r| *r >= 0.0 && r.fract() == 0.0).and_then(|r| p.ranked.get(r as usize)).and_then(|&i| p.outcomes.get(i)) else {
        return (err("결과 표에 없는 줄입니다"), 400);
    };
    let c = o.combo;
    t.apply(&ts::applied(&t.live(), &c));
    (ok_with(vec![("exposure_us", Py::Float(c.exposure_us)), ("gain_db", Py::Float(c.gain_db)), ("gamma", Py::Float(c.gamma))]), 200)
}

struct CamRig {
    tuner: Arc<Tuner>,
    cam: Arc<dyn Frames>,
    det: Arc<Mutex<Option<Loaded>>>,
    conf: f64,
    last_k: u64,
    exposure_us: f64,
}

impl Rig for CamRig {
    fn put(&mut self, cmds: &[(String, FVal)]) -> Result<Vec<(String, FVal)>, RigError> {
        let r = self.tuner.probe(cmds.to_vec(), ts::PUT_WAIT);
        self.last_k = self.cam.peek_at().1;
        if let Ok(w) = &r {
            self.exposure_us = ts::actual(&ts::Combo { exposure_us: self.exposure_us, gain_db: 0.0, gamma: 1.0 }, w).exposure_us;
        }
        r
    }

    fn frame(&mut self, skip: usize) -> Result<Arc<Image>, String> {
        let want = self.last_k.saturating_add(skip as u64 + 1);
        let limit = ts::FRAME_WAIT + Duration::from_secs_f64((self.exposure_us.max(0.0) / 1e6).min(10.0) * (skip as f64 + 1.0));
        let t0 = Instant::now();
        loop {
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

    fn detect(&mut self, img: &Image) -> Result<Vec<f64>, String> {
        let mut g = lock(&self.det);
        let Some(l) = g.as_mut() else { return Err(logic::NO_MODEL_TEXT.to_string()) };
        l.det.conf = self.conf.min(ts::SCORE_CONF) as f32;
        let t0 = Instant::now();
        let dets = l.det.detect(img).map_err(|e| format!("나사 찾기 오류: {e}"))?;
        drop(g);
        self.tuner.note_model_ms(t0.elapsed().as_secs_f64() * 1000.0);
        Ok(dets.iter().map(|d| d.conf).collect())
    }

    fn cancelled(&self) -> bool {
        self.tuner.search_cancelled()
    }
}

fn combo_text(c: &ts::Combo) -> String {
    format!("노출 {:.1} ms, 게인 {:.1} dB, 감마 {:.2}", c.exposure_us / 1000.0, c.gain_db, c.gamma)
}

fn summary_text(p: &ts::Progress) -> String {
    let phase = match &p.phase {
        ts::Phase::Done => "끝남".to_string(),
        ts::Phase::Cancelled => "멈춤 (사용자)".to_string(),
        ts::Phase::Failed(e) => format!("멈춤 ({e})"),
        ts::Phase::Running => "도는 중".to_string(),
    };
    let secs = p.ended.map_or(0.0, |e| e.saturating_duration_since(p.started).as_secs_f64());
    let (clip, refused) = p.skipped();
    let best: Vec<String> = p
        .top()
        .iter()
        .take(3)
        .filter_map(|o| o.score().map(|s| format!("{} → 나사 {:.1}개 신뢰도 {:.2}", combo_text(&o.combo), s.found, s.mean_conf)))
        .collect();
    format!("[카메라 튜닝] 자동 찾기 {phase}: {}/{} 짝, {secs:.0}초, 꽉 차서 건너뜀 {clip}, 받지 않음 {refused}. 좋은 짝: {}", p.done(), p.total, if best.is_empty() { "없음".into() } else { best.join(" / ") })
}

impl Inspector {
    fn search_plan(&self, t: &Tuner) -> Result<ts::Plan, String> {
        let readings = t.fresh(FRESH_WAIT).ok_or("카메라에서 값을 읽지 못했습니다 (카메라가 화면을 보내는지 보세요)")?;
        let fps = self.cam.info().and_then(|i| i.fps);
        ts::plan(&readings, fps, t.model_ms())
    }

    fn search_start(&self, t: &Arc<Tuner>) -> (Py, u16) {
        if lock(&self.det).is_none() {
            return (err(logic::NO_MODEL_TEXT), 503);
        }
        let (img, _, at) = self.cam.peek_at();
        let (max_age, conf) = {
            let c = lock(&self.core);
            (c.settings.data.max_frame_age, c.settings.data.conf)
        };
        if img.is_none() || super::too_old(self.cam.still(), at.map(|t| t.elapsed().as_secs_f64()), max_age) {
            return (err(logic::NO_CAMERA_TEXT), 503);
        }
        let plan = match self.search_plan(t) {
            Ok(p) => p,
            Err(e) => return (err(e), 503),
        };
        if !t.search_begin() {
            return (err(ts::RUNNING_TEXT), 409);
        }
        if self.busy() {
            t.search_end();
            return (err(logic::BUSY_TEXT), 409);
        }
        let live_before = t.live();
        t.put_search(ts::Progress::new(plan.combos.len(), plan.estimate, Instant::now()));
        let mut rig = CamRig { tuner: Arc::clone(t), cam: Arc::clone(&self.cam), det: Arc::clone(&self.det), conf, last_k: 0, exposure_us: 0.0 };
        let tuner = Arc::clone(t);
        let (total, est) = (plan.combos.len(), plan.estimate);
        eprintln!("[카메라 튜닝] 자동 찾기 시작: 짝 {total}개, 어림 {:.0}초", est.as_secs_f64());
        let spawned = std::thread::Builder::new().name("tuning-search".into()).spawn(move || {
            let now = Instant::now;
            let mut p = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ts::run(&plan, &mut rig, &now, &mut |p| tuner.put_search(p.clone())))) {
                Ok(p) => p,
                Err(_) => {
                    let mut p = ts::Progress::new(total, est, Instant::now());
                    p.phase = ts::Phase::Failed("자동 찾기 안에서 오류가 났습니다".into());
                    p.ended = Some(Instant::now());
                    p
                }
            };
            p.restored = Some(tuner.search_restore(&plan.before, live_before, ts::PUT_WAIT));
            eprintln!("{}", summary_text(&p));
            if let Some(Err(e)) = &p.restored {
                eprintln!("[카메라 튜닝] 자동 찾기 뒤 앞 값으로 다 돌려 두지 못했습니다: {e}");
            }
            tuner.put_search(p);
            tuner.search_end();
        });
        if spawned.is_err() {
            t.search_end();
            return (err("자동 찾기 스레드를 띄우지 못했습니다"), 500);
        }
        (ok_with(vec![("total", Py::from(total)), ("estimate_s", Py::Float((est.as_secs_f64() * 10.0).round() / 10.0))]), 200)
    }
}
