//! doctor_flow_host 의 시험. 흉내 낸 카메라를 쓴다.
//! 밝기, 조리개, 초점, 자동 튜닝, 닫기, 끝내기 요청의 답과 카메라 값 되돌리기를 본다.

use super::super::super::fit_host::tests::{Knob, TCam, seen_by};
use super::super::super::fit_host::{CheckFn, real_save};
use super::super::super::{HandFrames, Options, SystemClock};
use super::*;
use screw_rs::doctor::GIB;
use screw_rs::gui::Action;
use screw_rs::settings::{SettingsFile, parse_json};
use screw_rs::store::{dumps, loads};
use screw_rs::tuning;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const BEFORE: (f64, f64, f64) = (12_000.0, 4.0, 0.9);
const SAVED: &str = r#", "camera_tuning": {"format": "screw-rs camera-tuning 1", "name": "앞", "saved_at": "2024-10-19T10:00:00", "values": {"ExposureAuto": "Off", "ExposureTime": 12000.0, "GainAuto": "Off", "Gain": 4.0, "Gamma": 0.9}}"#;
const GUIDE: &str = r#", "setup_check": "on", "size_guide": {"PART-01": [112, 84, 912, 684]}, "setup_flow": "guided""#;
const SUBS: [&str; 8] = ["auto", "light", "look", "aperture", "focus", "fit", "glare", "finish"];

struct World {
    ins: Arc<Inspector>,
    tuner: Arc<Tuner>,
    knob: Knob,
    stops: Arc<Mutex<f64>>,
    pause: Arc<AtomicBool>,
    reopen: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    pump: Option<std::thread::JoinHandle<()>>,
    dir: PathBuf,
    text: String,
}

fn picture(b: f64) -> Image {
    let (w, h) = (64, 48);
    let bgr = (0..w * h)
        .flat_map(|i| {
            let k = if (i % w / 4 + i / w / 4) % 2 == 0 { 0.8 } else { 1.2 };
            [(b * k).round().clamp(0.0, 255.0) as u8; 3]
        })
        .collect();
    Image { w, h, bgr }
}

impl World {
    fn new(name: &str, at_now: f64, extra: &str) -> World {
        let dir = std::env::temp_dir().join(format!("screw_flow_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("records")).unwrap();
        std::fs::write(
            dir.join("products.json"),
            r#"{"current": "PART-01", "products": [{"code": "PART-01", "name": "Part 01", "note": "", "faces": 5}, {"code": "OTHER", "name": "Other", "note": "", "faces": 2}]}"#,
        )
        .unwrap();
        let file = dir.join("settings.json");
        std::fs::write(&file, format!("{{\"records_dir\": \"{}\"{extra}}}", dir.join("records").display())).unwrap();
        let sf = SettingsFile::open(&file, &dir).unwrap();
        sf.save().unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let active = sf.data.extra_get(tuning::SETTINGS_KEY).map(|j| Tuning::from_json(j).unwrap().0).unwrap_or_default();
        let tuner = Arc::new(Tuner::new(active));
        let frames = Arc::new(HandFrames::new(false));
        let ins = Arc::new(Inspector::new(sf, Box::new(TCam(Arc::clone(&frames), Arc::clone(&tuner))), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() }));
        let knob = Knob::new();
        let (stops, pause, reopen, stop) = (Arc::new(Mutex::new(0.0)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (t, mut k, st, p, r, s) = (Arc::clone(&tuner), knob.clone(), Arc::clone(&stops), Arc::clone(&pause), Arc::clone(&reopen), Arc::clone(&stop));
        t.opened(&mut k, Instant::now());
        let pump = std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                if r.swap(false, Ordering::SeqCst) {
                    t.closed();
                    let factory = lock(&Knob::new().0).clone();
                    *lock(&k.0) = factory;
                    t.opened(&mut k, Instant::now());
                }
                if !p.load(Ordering::SeqCst) {
                    let (e, g, _) = k.now();
                    let db = light::exposure_db(e, 12_000.0) + g - 4.0 - flow::aperture::STOP_DB * *lock(&st);
                    frames.put(picture((at_now * 10f64.powf(db / 20.0 * 0.45)).min(255.0)), "연결됨");
                    t.tick(&mut k, Instant::now());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let w = World { ins, tuner, knob, stops, pause, reopen, stop, pump: Some(pump), dir, text };
        w.until("첫 화면", || w.ins.cam.peek_at().0.is_some());
        lock(&w.ins.core).store.free = |_| Some(10 * GIB);
        w
    }

    fn guided(name: &str, at_now: f64) -> World {
        let w = World::new(name, at_now, &format!("{GUIDE}{SAVED}"));
        assert_eq!(w.knob.now(), BEFORE);
        w
    }

    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let t0 = Instant::now();
        while !f() {
            assert!(t0.elapsed() < Duration::from_secs(60), "{what}: 오지 않는다");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn post(&self, path: &str, body: &str) -> Reply {
        self.ins.act_status(&Action::new(path, loads(body).unwrap()))
    }

    fn flow(&self, sub: &str, body: &str) -> Reply {
        self.post(&format!("/api/doctor/flow/{sub}"), body)
    }

    fn good(&self, sub: &str, body: &str) -> Py {
        let (r, code) = self.flow(sub, body);
        assert!(code == 200 && r.at("ok") == &Py::Bool(true), "{sub}: {code} {}", dumps(&r));
        r
    }

    fn refused(&self, sub: &str, body: &str) -> (u16, String) {
        let (r, code) = self.flow(sub, body);
        assert!(!r.at("error").is_null(), "{sub}: {code} {}", dumps(&r));
        (code, r.at("why").as_str().unwrap_or("-").to_string())
    }

    fn open(&self) {
        let (r, code) = self.post("/api/doctor/open", "{}");
        assert!(code == 200 && r.at("flow") == &Py::Bool(true), "{}", dumps(&r));
        lock(&self.ins.doctor).as_mut().unwrap().sys = self.dir.join("no-sys");
    }

    fn close(&self) {
        assert_eq!(self.post("/api/doctor/close", "{}").1, 200);
    }

    fn memo(&self) -> FlowMemo {
        lock(&self.ins.doctor).as_ref().unwrap().flow.clone().unwrap()
    }

    fn fit(&self, check: CheckFn) -> Py {
        let parts = FitParts { check, save: real_save(Arc::downgrade(&self.ins)), sink: Box::new(|_| {}) };
        self.ins.flow_fit_with(&self.memo(), &self.tuner, parts).unwrap_or_else(|e| panic!("{}", dumps(&e.0))).0
    }

    fn fit_ends(&self) {
        self.until("자동 튜닝", || !self.tuner.fitting());
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.join("settings.json")).unwrap()
    }

    fn lines(&self) -> Vec<CheckLine> {
        super::super::read_text(&self.dir.join(SETUP_LOG_FILE)).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn reference(&self) -> Option<dstore::Reference> {
        super::super::read_text(&self.dir.join(SETUP_REF_FILE)).map(|t| serde_json::from_str(&t).unwrap())
    }

    fn as_before(&self, live: &Tuning) {
        assert_eq!((self.knob.now(), &self.tuner.live()), (BEFORE, live));
        assert!(self.tuner.saved() && !self.tuner.searching());
    }

    fn prove(&self, tune: Option<Run>) {
        self.ins.flow_note(|m| {
            (m.in_e, m.confirmed, m.ring_ok, m.focused, m.run) = (Some(0.981), Some(4.0), true, true, tune);
        });
    }

    fn finish(&self, skipped: &[FlowStep]) -> Result<Reply, Reply> {
        self.ins.flow_finish_with(self.memo(), facts(None), skipped, loads(r#"{"focus_best": 210.5, "focus_end": 205.25}"#).unwrap().as_dict().unwrap())
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.pause.store(false, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.pump.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ended(saved: bool, kept: bool, temporary: bool) -> Option<Run> {
    Some(Run { temporary, end: End::default(), ended: Some(Ended { saved, kept, name: if saved { "자동 튜닝 10-25 09:00".into() } else { String::new() } }) })
}

fn plain() -> CheckFn {
    Box::new(|img| Ok(seen_by(img)))
}

fn slow() -> CheckFn {
    Box::new(|img| {
        std::thread::sleep(Duration::from_millis(100));
        Ok(seen_by(img))
    })
}

fn facts(bad: Option<(Item, Verdict)>) -> Facts {
    let of = |i: Item| bad.as_ref().filter(|b| b.0 == i).map_or(Verdict::green(None), |b| b.1.clone());
    Facts {
        items: screw_rs::doctor::ITEMS.iter().map(|i| (*i, of(*i))).collect(),
        cam_text: "연결됨".into(),
        usb: None,
        frame: Some((1024, 768)),
        model: "screw-800x608-fp16.rknn".into(),
        code: "PART-01".into(),
        name: "Part 01".into(),
        faces_n: 5,
        photos: vec![],
    }
}

fn keys(v: &Py) -> Vec<&str> {
    v.as_dict().unwrap().keys().collect()
}

#[test]
fn flow_key_absent_same_404_and_replies() {
    let on = r#", "setup_check": "on", "size_guide": {"PART-01": [112, 84, 912, 684]}"#;
    let a = World::new("absent", 60.0, &format!("{on}{SAVED}"));
    let same = |w: &World| {
        for sub in SUBS.iter().chain(&["zzz", ""]) {
            let path = format!("/api/doctor/flow/{sub}");
            let (r, code) = w.post(&path, "{}");
            assert_eq!((dumps(&r), code), (format!(r#"{{"error": "없는 주소입니다: {path}"}}"#), 404));
        }
    };
    same(&a);
    let (open, code) = a.post("/api/doctor/open", "{}");
    assert_eq!((code, open.at("flow")), (200, &Py::Null));
    same(&a);
    let g = World::guided("absent_twin", 60.0);
    let with = g.post("/api/doctor/open", "{}").0;
    let want = dumps(&open);
    assert_eq!(dumps(&with), format!(r#"{}, "flow": true}}"#, want.strip_suffix('}').unwrap()));
    for path in ["/api/doctor/look", "/api/doctor/zzz", "/api/doctor/close", "/api/doctor/close", "/api/doctor/look"] {
        assert_eq!(a.post(path, "{}"), g.post(path, "{}"), "{path}");
    }
    assert_eq!(a.knob.now(), BEFORE);
    assert_eq!(a.file(), a.text);
    for (i, extra) in [
        r#", "setup_check": "on", "size_guide": {"PART-01": [112, 84, 912, 684]}, "setup_flow": "on""#,
        r#", "setup_check": "on", "size_guide": {"OTHER": [112, 84, 912, 684]}, "setup_flow": "guided""#,
        r#", "setup_check": "on", "setup_flow": "guided""#,
    ]
    .iter()
    .enumerate()
    {
        let w = World::new(&format!("absent_{i}"), 60.0, extra);
        same(&w);
        let (r, code) = w.post("/api/doctor/open", "{}");
        assert!(code == 200 && !keys(&r).contains(&"flow"), "{extra}");
        same(&w);
    }
}

#[test]
fn flow_closed_409() {
    let w = World::guided("closed", 60.0);
    let closed = |w: &World| {
        for sub in SUBS {
            assert_eq!(w.refused(sub, "{}"), (409, "closed".into()), "{sub}");
        }
    };
    closed(&w);
    assert_eq!(w.flow("zzz", "{}"), (err("없는 주소입니다: /api/doctor/flow/zzz"), 404));
    w.open();
    w.good("auto", "{}");
    assert_eq!(w.flow("zzz", "{}").1, 404);
    w.close();
    closed(&w);
    assert_eq!(w.knob.now(), BEFORE);
}

#[test]
fn flow_product_change_is_refused_and_close_restores() {
    let w = World::guided("product", 60.0);
    let live = w.tuner.live();
    w.open();
    w.good("light", "{}");
    assert_ne!(w.knob.now(), BEFORE);
    assert_eq!(w.post("/api/product", r#"{"code": "OTHER"}"#).1, 200);
    for sub in SUBS {
        assert_eq!(w.refused(sub, "{}"), (409, "product".into()), "{sub}");
    }
    w.close();
    w.as_before(&live);
}

#[test]
fn flow_light_is_never_saved() {
    let w = World::guided("light", 60.0);
    let (live, active) = (w.tuner.live(), w.tuner.active());
    w.open();
    let r = w.good("light", "{}");
    assert_eq!(keys(&r), ["ok", "on", "reached", "stuck", "enough", "brightness", "left_db", "advice", "ring", "open"]);
    assert_eq!((r.at("on"), r.at("reached"), r.at("enough")), (&Py::Bool(true), &Py::Bool(true), &Py::Bool(true)), "{}", dumps(&r));
    assert!((r.at("brightness").finite_num().unwrap() - 100.0).abs() <= 7.0, "{}", dumps(&r));
    let lit = w.knob.now();
    assert_ne!(lit, BEFORE);
    assert_eq!(w.good("light", "{}"), r);
    let again = w.good("light", r#"{"again": true}"#);
    assert_eq!((again.at("on"), w.knob.now()), (&Py::Bool(true), lit));
    assert_eq!((w.tuner.active(), w.file()), (active, w.text.clone()));
    assert!(!w.tuner.saved());
    w.close();
    w.as_before(&live);
    assert_eq!(w.file(), w.text);
    let w = World::guided("light_fine", 101.0);
    w.open();
    let r = w.good("light", r#"{"again": true}"#);
    assert_eq!((r.at("on"), r.at("reached"), w.knob.now()), (&Py::Bool(false), &Py::Bool(true), BEFORE));
    assert!(w.memo().base.is_none() && w.tuner.saved());
}

#[test]
fn flow_light_turns_autos_off() {
    let w = World::new("autos", 100.0, GUIDE);
    assert_eq!((w.knob.text("ExposureAuto"), w.knob.text("GainAuto")), ("Continuous".into(), "Continuous".into()));
    w.open();
    w.good("light", "{}");
    assert_eq!((w.knob.text("ExposureAuto"), w.knob.text("GainAuto")), ("Off".into(), "Off".into()));
}

#[test]
fn flow_restore_without_saved_tuning() {
    let w = World::new("nosaved", 100.0, GUIDE);
    let gamma = w.knob.now().2;
    assert!(w.tuner.live().values.is_empty());
    w.open();
    w.good("light", "{}");
    assert!(w.knob.now().2 != gamma && !w.tuner.live().values.is_empty());
    w.close();
    assert_eq!((w.knob.text("ExposureAuto"), w.knob.text("GainAuto"), w.knob.now().2), ("Continuous".into(), "Continuous".into(), gamma));
    assert!(w.tuner.live().values.is_empty(), "다시 열려도 잠깐 건 빛이 돌아오지 않는다");
    assert_eq!(w.file(), w.text);
}

#[test]
fn flow_reopen_reapplies_light() {
    let w = World::guided("reopen", 60.0);
    let live = w.tuner.live();
    w.open();
    w.good("light", "{}");
    let (lit, opens) = (w.knob.now(), w.tuner.opens());
    w.reopen.store(true, Ordering::SeqCst);
    w.until("다시 열림", || w.tuner.opens() > opens);
    w.until("빛", || w.knob.now() == lit);
    w.close();
    w.as_before(&live);
}

#[test]
fn flow_abandoned_check_gives_the_light_back() {
    let w = World::guided("abandoned", 60.0);
    let live = w.tuner.live();
    w.open();
    w.good("light", "{}");
    assert_ne!(w.knob.now(), BEFORE);
    w.open();
    w.as_before(&live);
    assert!(w.memo().base.is_none());
    w.good("light", "{}");
    assert_ne!(w.knob.now(), BEFORE);
    w.ins.flow_stop();
    w.as_before(&live);
}

#[test]
fn flow_frozen_camera_is_refused_before_any_write() {
    let w = World::guided("frozen", 60.0);
    let live = w.tuner.live();
    lock(&w.ins.core).settings.data.max_frame_age = 0.2;
    w.open();
    w.pause.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(400));
    for (sub, body) in [("light", "{}"), ("aperture", r#"{"set": 4}"#), ("focus", "{}"), ("fit", "{}")] {
        let t0 = Instant::now();
        assert_eq!(w.refused(sub, body), (503, "camera".into()), "{sub}");
        assert!(t0.elapsed() < Duration::from_secs(1), "{sub}: 멈춘 카메라에 값을 묻지 않는다");
    }
    w.good("auto", "{}");
    w.pause.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(50));
    w.as_before(&live);
}

#[test]
fn flow_close_during_fit_ends_on_original_values() {
    let w = World::guided("close_fit", 60.0);
    let live = w.tuner.live();
    w.open();
    w.good("light", "{}");
    let r = w.fit(slow());
    assert_eq!(r.at("temporary"), &Py::Bool(true));
    std::thread::sleep(Duration::from_millis(150));
    assert!(w.tuner.fitting());
    w.good("auto", "{}");
    for (sub, body) in [("light", "{}"), ("look", "{}"), ("aperture", r#"{"set": 4}"#), ("focus", "{}"), ("fit", "{}"), ("glare", "{}"), ("finish", "{}")] {
        assert_eq!(w.refused(sub, body), (409, "running".into()), "{sub}");
    }
    w.close();
    assert!(!w.tuner.fitting());
    w.as_before(&live);
    assert_eq!(w.file(), w.text);
}

#[test]
fn flow_close_when_fit_wait_times_out_ends_on_original_values() {
    let w = World::guided("close_late", 60.0);
    let live = w.tuner.live();
    w.open();
    w.good("light", "{}");
    let go = Arc::new(AtomicBool::new(false));
    let g = Arc::clone(&go);
    w.fit(Box::new(move |img| {
        while !g.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(seen_by(img))
    }));
    std::thread::sleep(Duration::from_millis(300));
    w.close();
    assert!(w.tuner.fitting(), "검사 하나가 끝나지 않아 기다리다 만다");
    assert_ne!(w.knob.now(), BEFORE);
    go.store(true, Ordering::SeqCst);
    w.fit_ends();
    w.as_before(&live);
    assert_eq!(w.file(), w.text);
}

#[test]
fn flow_close_after_save_keeps_new() {
    let w = World::guided("saved", 60.0);
    w.open();
    w.good("light", "{}");
    w.fit(plain());
    w.fit_ends();
    let kept = w.knob.now();
    assert_ne!(kept, BEFORE);
    assert_ne!(w.file(), w.text, "자동 튜닝은 저장한다");
    w.good("auto", "{}");
    let m = w.memo();
    assert!(m.base.is_none() && m.tuned().is_some_and(|e| e.saved && e.name.starts_with("자동 튜닝")), "{m:?}");
    let saved = w.file();
    w.close();
    assert_eq!((w.knob.now(), w.file()), (kept, saved));
    assert!(w.tuner.saved());
    let prev = parse_json(&w.file()).unwrap().get(tuning::SETTINGS_PREV_KEY).cloned().unwrap();
    assert_eq!(Tuning::from_json(&prev).unwrap().0.num("ExposureTime"), Some(12_000.0));
}

#[test]
fn flow_old_fit_result_is_not_mine() {
    let w = World::guided("old_fit", 60.0);
    w.open();
    w.good("light", "{}");
    w.fit(plain());
    w.fit_ends();
    w.close();
    w.open();
    assert!(w.tuner.fit().is_some_and(|p| p.saved), "앞의 결과가 Tuner 에 남아 있다");
    w.good("auto", "{}");
    w.prove(None);
    let (r, code) = w.finish(&[]).unwrap_err();
    assert_eq!((code, r.at("step").as_str()), (409, Some("tune")));
    let base = Base { before: Tuning::default(), live: Tuning::default() };
    let mut m = w.memo();
    let run = |p: Option<fit::Progress>| Some(Run { temporary: true, end: Arc::new(Mutex::new(p)), ended: None });
    let t = Instant::now();
    for (p, keeps, tuned) in [
        (None, true, false),
        (Some(fit::Progress::failed(t, t, "x", None)), true, false),
        (Some(fit::Progress::failed(t, t, "x", Some(Err("y".into())))), true, false),
        (Some(fit::Progress::failed(t, t, "x", Some(Ok(())))), false, false),
        (Some(fit::Progress { outcome: Some(Outcome::Kept), restored: Some(Ok(())), ..fit::Progress::new(t) }), false, false),
        (Some(fit::Progress { outcome: Some(Outcome::Changed), saved: true, ..fit::Progress::new(t) }), false, true),
    ] {
        (m.base, m.run) = (Some(base.clone()), run(p.clone()));
        m.sync(true);
        assert_eq!(m.run.as_ref().unwrap().ended.is_some(), p.is_some(), "도는 중이면 기다린다");
        m.sync(false);
        assert_eq!((m.base.is_some(), m.tuned().is_some()), (keeps, tuned), "{p:?}");
    }
    m.run = ended(false, true, false);
    assert!(m.tuned().is_some());
}

#[test]
fn flow_aperture_takes_ring_numbers_and_notes_the_light() {
    let w = World::guided("ring", 100.0);
    w.open();
    let l = w.good("light", "{}");
    assert_eq!((dumps(l.at("ring")), dumps(l.at("open"))), ("null".into(), "null".into()), "기록이 없으면 링의 수를 모른다");
    for bad in [r#"{"set": 3}"#, r#"{"set": "4"}"#, "{}", r#"{"set": true}"#] {
        assert_eq!(w.refused("aperture", bad), (400, "request".into()), "{bad}");
    }
    assert!(w.memo().confirmed.is_none());
    *lock(&w.stops) = 2.0;
    std::thread::sleep(Duration::from_millis(50));
    let r = w.good("aperture", r#"{"set": 4}"#);
    assert_eq!(keys(&r)[..3], ["ok", "set", "on"]);
    assert_eq!((r.at("set").finite_num(), r.at("ring").finite_num(), r.at("open").finite_num()), (Some(4.0), Some(4.0), Some(2.8)));
    assert_eq!((r.at("enough"), r.at("advice"), r.at("on")), (&Py::Bool(true), &Py::Null, &Py::Bool(true)), "{}", dumps(&r));
    let m = w.memo();
    let (before, after) = (m.around.0.unwrap(), m.around.1.unwrap());
    assert!((before - 100.0).abs() < 2.0 && (after / before - 0.536).abs() < 0.03, "두 칸이면 밝기가 x0.54 쯤: {before} {after}");
    assert!(m.confirmed == Some(4.0) && m.ring_ok);
}

#[test]
fn flow_aperture_too_dark_advises_the_next_number() {
    let w = World::guided("dark", 60.0);
    w.open();
    *lock(&w.stops) = 6.0;
    std::thread::sleep(Duration::from_millis(50));
    let r = w.good("aperture", r#"{"set": 4}"#);
    assert_eq!((r.at("enough"), r.at("stuck")), (&Py::Bool(false), &Py::Bool(true)), "{}", dumps(&r));
    assert_eq!(dumps(r.at("advice")), r#"{"set": 2.8, "low": true}"#);
    let r = w.good("aperture", r#"{"set": 2}"#);
    assert_eq!(dumps(r.at("advice")), r#"{"more_light": true}"#);
    assert!(!w.memo().ring_ok);
    w.ins.flow_note(|m| (m.in_e, m.focused, m.run) = (Some(0.98), true, ended(true, false, true)));
    let (r, code) = w.finish(&[]).unwrap_err();
    assert_eq!((code, r.at("step").as_str()), (409, Some("aperture")));
}

#[test]
fn flow_ring_comes_from_the_last_line_of_this_product() {
    let w = World::guided("logged", 100.0);
    let line = |p: &str, n: f64| dstore::line_text(&CheckLine { product: p.into(), flow: Some(FlowLine { aperture: Some(n), ..FlowLine::default() }), ..CheckLine::default() });
    std::fs::write(w.dir.join(SETUP_LOG_FILE), format!("{}\n{}\n", line("PART-01", 5.6), line("OTHER", 8.0))).unwrap();
    w.open();
    let r = w.good("light", "{}");
    assert_eq!((r.at("ring").finite_num(), r.at("open").finite_num()), (Some(5.6), Some(4.0)));
    assert_eq!(dumps(r.at("advice")), r#"{"set": 4.0, "low": false}"#);
}

#[test]
fn flow_focus_uses_three_new_frames() {
    let w = World::guided("focus", 100.0);
    w.open();
    assert!(!w.memo().focused);
    let k0 = w.ins.cam.peek_at().1;
    let r = w.good("focus", "{}");
    assert_eq!(keys(&r), ["ok", "k", "score", "noise", "clean", "brightness"]);
    let k1 = r.at("k").as_int().unwrap();
    assert!(k1 >= i128::from(k0) + 3, "{k0} {k1}");
    assert!(r.at("clean").finite_num().unwrap() > 0.0 && r.at("noise").finite_num() == Some(0.0), "{}", dumps(&r));
    assert!(w.good("focus", "{}").at("k").as_int().unwrap() >= k1 + 3);
    assert!(w.memo().focused);
}

#[test]
fn flow_refuses_while_busy_and_without_model() {
    let w = World::guided("refuse", 100.0);
    w.open();
    {
        let _held = w.ins.hold_busy().unwrap();
        for (sub, body) in [("light", "{}"), ("look", "{}"), ("aperture", r#"{"set": 4}"#), ("focus", "{}"), ("fit", "{}"), ("glare", "{}"), ("finish", "{}")] {
            assert_eq!(w.refused(sub, body), (409, "busy".into()), "{sub}");
        }
        w.good("auto", "{}");
    }
    for sub in ["look", "fit", "glare"] {
        assert_eq!(w.refused(sub, "{}"), (503, "model".into()), "{sub}");
    }
    assert!(!w.tuner.searching() && w.memo().run.is_none());
    assert_eq!(w.refused("finish", r#"{"skipped": ["nope"]}"#), (400, "request".into()));
    assert_eq!(w.refused("finish", r#"{"skipped": "tune"}"#), (400, "request".into()));
    let (r, code) = w.flow("finish", r#"{"skipped": ["place", "aperture", "focus", "tune"]}"#);
    assert_eq!((code, r.at("why").as_str(), r.at("step").as_str()), (409, Some("unproven"), Some("camera")), "{}", dumps(&r));
    assert!(w.lines().is_empty());
}

#[test]
fn flow_why_names() {
    for (t, c, want) in [
        (CLOSED_TEXT, 409, "closed"),
        (PRODUCT_TEXT, 409, "product"),
        (fit::RUNNING_TEXT, 409, "running"),
        (ts::RUNNING_TEXT, 409, "running"),
        (logic::BUSY_TEXT, 409, "busy"),
        (logic::NO_MODEL_TEXT, 503, "model"),
        ("모델 파일이 없습니다: a.rknn", 503, "model"),
        (logic::NO_CAMERA_TEXT, 503, "camera"),
        (NO_FOCUS_TEXT, 503, "camera"),
        ("값을 걸지 못했습니다", 503, "camera"),
        (NOT_TUNABLE_TEXT, 409, "no_tuner"),
        (CANNOT_FINISH_TEXT, 409, "unproven"),
        (RING_TEXT, 400, "request"),
        ("디스크 오류", 500, "error"),
    ] {
        assert_eq!(why(t, c, "모델 파일이 없습니다: a.rknn"), want, "{t}");
    }
    assert_eq!(explained((ok_with(vec![]), 200), ""), (ok_with(vec![]), 200));
}

#[test]
fn flow_finish_refuses_unproven() {
    let w = World::guided("unproven", 100.0);
    w.open();
    let tuned = ended(true, false, true);
    let lose: [(&str, fn(&mut FlowMemo)); 5] = [
        ("place", |m| m.in_e = None),
        ("aperture", |m| m.confirmed = None),
        ("focus", |m| m.focused = false),
        ("tune", |m| m.run = None),
        ("tune", |m| m.run = ended(false, true, true)),
    ];
    for (step, f) in lose {
        w.prove(tuned.clone());
        w.ins.flow_note(f);
        let (r, code) = w.finish(&[]).unwrap_err();
        assert_eq!((code, r.at("step").as_str(), r.at("error").as_str()), (409, Some(step), Some(CANNOT_FINISH_TEXT)));
    }
    w.prove(tuned.clone());
    for (item, step) in [(Item::Camera, "camera"), (Item::Storage, "storage"), (Item::Model, "prepare")] {
        let f = facts(Some((item, Verdict::of(Light::Red, "x", None))));
        let (r, code) = w.ins.flow_finish_with(w.memo(), f, &[FlowStep::Prepare], &Dict(vec![])).unwrap_err();
        assert_eq!((code, r.at("step").as_str()), (409, Some(if step == "prepare" { "prepare" } else { step })));
    }
    assert!(w.lines().is_empty() && w.memo().finished.is_none());
    assert_eq!(w.finish(&[]).unwrap().1, 200);
    assert_eq!(w.lines().len(), 1);
}

#[test]
fn flow_finish_twice_one_line() {
    let w = World::guided("twice", 100.0);
    w.open();
    w.prove(ended(true, false, true));
    w.ins.flow_note(|m| (m.around, m.glare) = ((Some(100.0), Some(54.0)), Some(true)));
    let (r, _) = w.finish(&[]).unwrap();
    assert_eq!(keys(&r), ["ok", "name", "code", "date", "reference"]);
    assert_eq!((r.at("name").as_str(), r.at("code").as_str(), r.at("reference")), (Some("Part 01"), Some("PART-01"), &Py::Bool(false)));
    assert_eq!(w.good("finish", r#"{"skipped": ["tune"]}"#), r);
    let lines = w.lines();
    assert_eq!(lines.len(), 1);
    let l = &lines[0];
    assert_eq!((l.mode.as_str(), l.product.as_str(), l.height_e, l.not_green.len(), l.items.len(), l.steps.len()), ("on", "PART-01", Some(0.981), 0, 6, 5));
    assert!(l.faces.is_empty() && l.records.is_empty() && !l.focus && !l.glare);
    let f = l.flow.as_ref().unwrap();
    assert_eq!((f.flow.as_str(), f.aperture, f.aperture_from.as_str(), f.light_before, f.light_after), ("guided", Some(4.0), "user", Some(100.0), Some(54.0)));
    assert_eq!((f.focus_best, f.focus_end, f.tuning.as_str(), f.tuning_name.as_str(), f.glare), (Some(210.5), Some(205.25), "saved", "자동 튜닝 10-25 09:00", Some(true)));
    assert!(f.skipped.is_empty() && (f.brightness.unwrap() - 100.0).abs() < 2.0);
    w.close();
    w.open();
    assert_eq!(w.memo().logged, Some(4.0));
}

#[test]
fn flow_finish_with_skipped_tune_restores() {
    let w = World::guided("skip_tune", 60.0);
    let live = w.tuner.live();
    w.open();
    w.good("light", "{}");
    assert_ne!(w.knob.now(), BEFORE);
    w.prove(None);
    w.finish(&[FlowStep::Aperture, FlowStep::Tune]).unwrap();
    w.as_before(&live);
    assert!(w.memo().base.is_none());
    assert_eq!(w.file(), w.text);
    let l = w.lines().remove(0);
    let f = l.flow.unwrap();
    assert_eq!((f.tuning.as_str(), f.tuning_name.as_str(), f.aperture, f.aperture_from.as_str()), ("skipped", "", None, ""), "건너뛴 단계의 수는 적지 않는다");
    assert_eq!(f.skipped, ["aperture", "tune"]);
    assert!((f.brightness.unwrap() - 60.0).abs() < 2.0, "돌려 둔 뒤의 밝기를 적는다: {f:?}");
    assert_eq!(l.steps.iter().map(|s| s.light).collect::<Vec<_>>(), [Light::Green, Light::Green, Light::Grey, Light::Green, Light::Grey]);
    w.close();
    w.as_before(&live);
}

#[test]
fn flow_reference_rules() {
    let extra = format!("{}{SAVED}", GUIDE.replace(r#""on""#, r#""reference""#));
    for (i, (skipped, want)) in [(vec![], true), (vec![FlowStep::Aperture, FlowStep::Focus], true), (vec![FlowStep::Place], false), (vec![FlowStep::Tune], false)].into_iter().enumerate() {
        let w = World::new(&format!("ref_{i}"), 100.0, &extra);
        w.open();
        w.prove(ended(true, false, true));
        let (r, _) = w.finish(&skipped).unwrap();
        assert_eq!(r.at("reference"), &Py::Bool(want), "{skipped:?}");
        assert_eq!(w.lines().len(), 1);
        let Some(f) = w.reference() else {
            assert!(!want, "{skipped:?}");
            continue;
        };
        assert!(want, "{skipped:?}");
        assert_eq!((f.product.as_str(), f.height_face, f.height_e, f.faces.len()), ("PART-01", 3, Some(0.981), 1));
        assert_eq!((f.faces[0].face, f.faces[0].e), (3, Some(0.981)));
        assert!((f.faces[0].brightness.unwrap() - 100.0).abs() < 2.0);
        assert!(dstore::reference_for(Some(f.clone()), Mode::On, "PART-01").is_some() && dstore::reference_for(Some(f), Mode::On, "OTHER").is_none());
    }
}

#[test]
fn flow_settings_untouched_without_fit() {
    let w = World::guided("untouched", 60.0);
    w.open();
    w.good("auto", "{}");
    w.good("light", "{}");
    w.good("aperture", r#"{"set": 2.8}"#);
    w.good("focus", "{}");
    w.prove(None);
    w.finish(&[FlowStep::Tune]).unwrap();
    w.close();
    assert_eq!(w.file(), w.text);
    w.open();
    w.good("light", "{}");
    w.fit(plain());
    w.fit_ends();
    assert_ne!(w.file(), w.text);
}

#[test]
fn flow_place_memo_keeps_the_last_good_height() {
    let w = World::guided("place", 100.0);
    w.open();
    let p = |placed| Place { placed, off: Some(1.0), goal: [[0.0; 2]; 4], live: None };
    w.ins.flow_placed(&p(Placed::Small), Some(0.7));
    assert_eq!((w.memo().was_in, w.memo().in_e), (false, None));
    w.ins.flow_placed(&p(Placed::In), Some(0.98));
    w.ins.flow_placed(&p(Placed::None), None);
    assert_eq!((w.memo().was_in, w.memo().in_e), (false, Some(0.98)));
}

#[test]
fn flow_auto_rows_and_prepare() {
    let of = |bad| auto_reply(&facts(bad).items, "연결됨");
    let r = of(None);
    assert_eq!((dumps(r.at("prepare")), r.at("can_finish")), (r#"{"state": "pass", "row": null}"#.into(), &Py::Bool(true)));
    let r = of(Some((Item::Board, Verdict::of(Light::Red, "governor", None))));
    assert_eq!((dumps(r.at("prepare")), r.at("can_finish")), (r#"{"state": "blocked", "row": 3}"#.into(), &Py::Bool(false)));
    assert_eq!(dumps(&r.at("rows").as_list().unwrap()[3]), r#"{"name": "검사 프로그램", "item": "board", "light": "red", "reason": "governor", "num": null}"#);
    let r = of(Some((Item::Model, Verdict::of(Light::Red, "model", None))));
    assert_eq!(r.at("rows").as_list().unwrap()[3].at("item").as_str(), Some("model"));
    let r = of(Some((Item::Camera, Verdict::of(Light::Grey, "waiting", Some(3.0)))));
    assert_eq!((r.at("prepare").at("state").as_str(), r.at("can_finish")), (Some("wait"), &Py::Bool(false)));
    let r = of(Some((Item::Clock, Verdict::of(Light::Yellow, "past", None))));
    assert_eq!(r.at("prepare").at("state").as_str(), Some("pass"));
}
