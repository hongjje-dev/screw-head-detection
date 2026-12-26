//! 검사기 본체(Inspector). 설정, 카메라, 모델, 기록 저장소를 들고 있다.
//! 스레드 하나가 새 화면을 받아, 실시간 방식이면 계속 검사한다.
//! 검사 한 번: 나사 찾기와 면 찾기를 같이 돌리고, 자리를 놓고, 선을 읽어 결과를 만든다.
//! 화면의 요청(/api/...)도 처리한다: 사진 찍기, 면 고르기, 등록, 설정, 기록 보기와 지우기.
//! 시각과 카메라는 트레잇(Clock, Frames)으로 받는다.

use super::conv::{face_defs, json_from_py, py_from_json, py_of, reference_of};
use super::logic::{self, Crops, LiveTile, Measured, Today, ViewKey, err, ok_with};
use super::matched;
use super::turned_host;
use super::pic::{self, label_box};
use super::query::{self, small_digits};
use screw_rs::camera::{self, Camera};
use screw_rs::cv::Image;
use screw_rs::detect::Detector;
use screw_rs::draw::{self, Shape};
use screw_rs::face::{self, FaceDef, FaceFinder, Found};
use screw_rs::face_match::{CamEvidence, Matcher};
use screw_rs::gui::{Action, Backend, View};
use screw_rs::inspect::{self, Mark, Summary};
use screw_rs::model::Det;
use screw_rs::settings::{self, SettingsFile, Val};
use screw_rs::store::{self, DateTime, Dict, Error as StoreError, Py, Products, References, SaveOpts, Store, Unit, date_ok, face_count, id_ok, plain_error, py_str};
use screw_rs::sysmon::Monitor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};
use std::time::{Duration, Instant};
#[path = "../compare/host.rs"] mod compare_host;
#[path = "tune_host.rs"] mod tune_host;
#[path = "fit_host.rs"] mod fit_host;
#[path = "recdir_host.rs"] mod recdir_host;
#[path = "doctor_host.rs"] mod doctor_host;

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime;
    fn mono(&self) -> f64;
    fn epoch_ms(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime {
        DateTime::now_local()
    }
    fn mono(&self) -> f64 {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
    }
    fn epoch_ms(&self) -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
    }
}

pub trait Frames: Send + Sync {
    fn latest_at(&self, since_k: u64) -> (Option<Arc<Image>>, u64, Option<Instant>);
    fn peek_at(&self) -> (Option<Arc<Image>>, u64, Option<Instant>);
    fn status(&self) -> String;
    fn ok(&self) -> bool;
    fn still(&self) -> bool;
    fn drawn(&self) -> Option<Arc<camera::Drawn>> {
        None
    }
    fn tuner(&self) -> Option<Arc<screw_rs::tuning::Tuner>> {
        None
    }
    fn info(&self) -> Option<camera::CamInfo> {
        None
    }
    fn name(&self) -> Option<String> {
        None
    }
    fn loss(&self) -> Option<camera::Loss> {
        None
    }
}

fn camera_now(cam: &dyn Frames) -> (bool, Option<camera::Loss>) {
    let loss = cam.loss();
    if cam.ok() { (true, None) } else { (false, loss.or_else(|| cam.loss())) }
}

impl Frames for Camera {
    fn latest_at(&self, since_k: u64) -> (Option<Arc<Image>>, u64, Option<Instant>) {
        Camera::latest_at(self, since_k)
    }
    fn peek_at(&self) -> (Option<Arc<Image>>, u64, Option<Instant>) {
        Camera::peek_at(self)
    }
    fn status(&self) -> String {
        Camera::status(self)
    }
    fn ok(&self) -> bool {
        Camera::ok(self)
    }
    fn still(&self) -> bool {
        Camera::still(self)
    }
    fn drawn(&self) -> Option<Arc<camera::Drawn>> {
        Camera::drawn(self)
    }
    fn info(&self) -> Option<camera::CamInfo> {
        Some(Camera::info(self))
    }
    fn name(&self) -> Option<String> {
        Camera::name(self)
    }
    fn loss(&self) -> Option<camera::Loss> {
        Camera::loss(self)
    }
    fn tuner(&self) -> Option<Arc<screw_rs::tuning::Tuner>> {
        Camera::tuner(self)
    }
}

pub struct HandFrames {
    state: Mutex<camera::State>,
    still: bool,
}

impl HandFrames {
    pub fn new(still: bool) -> HandFrames {
        HandFrames { state: Mutex::new(camera::State::default()), still }
    }
    pub fn put(&self, img: Image, status: &str) {
        let mut g = lock(&self.state);
        let s = std::mem::take(&mut *g);
        *g = s.put(Arc::new(img), Instant::now()).say(status.to_string());
    }
}

impl Frames for HandFrames {
    fn latest_at(&self, since_k: u64) -> (Option<Arc<Image>>, u64, Option<Instant>) {
        lock(&self.state).latest_at(since_k)
    }
    fn peek_at(&self) -> (Option<Arc<Image>>, u64, Option<Instant>) {
        lock(&self.state).peek_at()
    }
    fn status(&self) -> String {
        lock(&self.state).status.clone()
    }
    fn ok(&self) -> bool {
        lock(&self.state).ok
    }
    fn still(&self) -> bool {
        self.still
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn try_lock<T>(m: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match m.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub logic: logic::Params,
    pub draw: draw::Params,
    pub angle: screw_rs::angle::Params,
    pub inspect: inspect::Params,
    pub face: face::Params,
    pub auto: store::AutoParams,
    pub no_monitor: bool,
}

struct Loaded {
    det: Detector,
    name: String,
}

#[derive(Clone)]
struct Held {
    serial: u64,
    img: Arc<Image>,
    shapes: Arc<Vec<Shape>>,
}

const STOPPED_TEXT: &str = "프로그램을 끝내는 중입니다";

const COMPARE_STOP_WAIT: Duration = Duration::from_secs(10);

fn after_release(held: Option<Held>, shows_result: bool) -> Option<Held> {
    held.filter(|_| shows_result)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CamOpts {
    max_age: f64,
    width: i64,
    quality: i64,
}

#[derive(Clone)]
struct Draft {
    id: i64,
    jpg: Arc<Vec<u8>>,
    size: [usize; 2],
    model: String,
}

struct Core {
    settings: SettingsFile,
    store: Store,
    products: Products,
    refs: References,
    unit: Unit,
    model_name: String,
    model_error: String,
    fallback_note: String,
    loaded: bool,
    ms: f64,
    result: Option<Dict>,
    result_t: f64,
    hold_until: f64,
    held: Option<Held>,
    serial: u64,
    error: String,
    today: Today,
    crops: Crops,
    auto: store::AutoSave,
    auto_last: Py,
    times: Vec<Py>,
    draft: Option<Draft>,
    draft_seq: i64,
    asked: Option<Asked>,
}

struct Asked {
    img: Arc<Image>,
    file: Option<String>,
    choices: Vec<u32>,
    product: (String, i64),
}

impl Core {
    fn drop_hold(&mut self) {
        self.hold_until = 0.0;
        let shows_result = self.settings.data.mode == "live" && self.loaded;
        self.held = after_release(self.held.take(), shows_result);
    }
}

struct Photo<'a> {
    img: &'a Image,
    pre: Option<((i64, i64), Result<(Vec<u8>, [usize; 2]), String>)>,
}

fn photo_jpg(p: &Photo, side: i64, q: i64) -> Result<(Vec<u8>, [usize; 2]), String> {
    match &p.pre {
        Some((k, r)) if *k == (side, q) => r.clone(),
        _ => store::encode_image(p.img, side, q),
    }
}

struct Inspected {
    res: Dict,
    summary: Summary,
    shapes: Vec<Shape>,
    marks: Vec<Mark>,
    all: Vec<Det>,
    count: (i64, Option<i64>, bool),
    choices: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct PhotoCheck {
    pub res: Dict,
    pub ask: Option<Py>,
    pub summary: Summary,
    pub marks: Vec<Mark>,
    pub dets: Vec<Det>,
    pub expected: i64,
    pub lacking: Option<i64>,
    pub by_count: bool,
    pub ms: f64,
}

pub struct Inspector {
    core: Arc<Mutex<Core>>,
    det: Arc<Mutex<Option<Loaded>>>,
    cmp: Arc<screw_rs::compare::Comparer>,
    finder: Arc<Mutex<FaceFinder>>,
    turned: Arc<Mutex<turned_host::Cache>>,
    capturing: AtomicBool,
    cam: Arc<dyn Frames>,
    clock: Arc<dyn Clock>,
    mon: Option<Monitor>,
    o: Options,
    started: String,
    host: String,
    stop: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    acts: AtomicU64,
    cache: Mutex<Option<(Instant, u64, Arc<Py>)>>,
    shown: Mutex<(ViewKey, u64, View)>,
    cam_opts: CamOpts,
    cam_view: Mutex<Option<(u64, Arc<Vec<u8>>)>>,
    me: Mutex<Weak<Inspector>>,
    root_watch: Mutex<store::rootwatch::RootWatch>,
    doctor: Mutex<Option<doctor_host::Session>>,
}

pub struct Busy<'a>(&'a AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn host_name() -> String {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if rc != 0 {
        return String::new();
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn os_text(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(n) => {
            let msg = unsafe { std::ffi::CStr::from_ptr(libc::strerror(n)) }.to_string_lossy().into_owned();
            format!("[Errno {n}] {msg}")
        }
        None => e.to_string(),
    }
}

fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "알 수 없는 오류".to_string())
}

fn save_fail_text(e: &StoreError) -> Option<String> {
    let os = match e {
        StoreError::Os(w) => w.py_text(),
        StoreError::Io(e) | StoreError::PhotoLeft(e) => os_text(e),
        StoreError::Value(_) | StoreError::NoSize(_) => return None,
    };
    Some(format!("기록을 저장하지 못했습니다: {os}"))
}

const REST_NO_FRAME: Duration = Duration::from_millis(20);
const REST_PREVIEW: Duration = Duration::from_millis(30);
const REST_ERROR: Duration = Duration::from_secs(1);

pub fn too_old(still: bool, age: Option<f64>, max_age: f64) -> bool {
    !still && age.is_none_or(|a| a > max_age)
}

fn day_of(t: DateTime) -> String {
    t.day_name()
}

fn hms(t: DateTime) -> String {
    format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
}

impl Inspector {
    pub fn new(settings: SettingsFile, cam: Box<dyn Frames>, clock: Arc<dyn Clock>, o: Options) -> Inspector {
        let s = settings.data.clone();
        let store = Store::new(&s.records_dir);
        let root_watch = store::rootwatch::RootWatch::new(&store.root, store.root.is_dir());
        let mut products = Products::new(settings.path.with_file_name("products.json"));
        let code = py_str(products.current().at("code"));
        let refs = References::new(settings.path.with_file_name("references.json"), Some(&settings.path.with_file_name("reference.json")), &code);
        let n = face_count(&Py::Dict(products.current()));
        let seq = clock.epoch_ms();
        let now = clock.now();
        let core = Core {
            settings,
            store,
            products,
            refs,
            unit: Unit::new(&code, &Py::from(n), []),
            model_name: String::new(),
            model_error: String::new(),
            fallback_note: String::new(),
            loaded: false,
            ms: 0.0,
            result: None,
            result_t: 0.0,
            hold_until: 0.0,
            held: None,
            serial: 0,
            error: String::new(),
            today: Today::restore(&day_of(now), &[], o.logic.history_max),
            crops: Crops::new(seq),
            auto: store::AutoSave::new(),
            auto_last: Py::Null,
            times: vec![],
            draft: None,
            draft_seq: seq,
            asked: None,
        };
        let mon = (!o.no_monitor).then(|| Monitor::start(Path::new(&s.records_dir)));
        let ins = Inspector {
            core: Arc::new(Mutex::new(core)),
            det: Arc::new(Mutex::new(None)),
            cmp: Arc::default(),
            finder: Arc::new(Mutex::new(FaceFinder::new(o.face.clone()))),
            turned: Arc::default(),
            capturing: AtomicBool::new(false),
            cam: Arc::from(cam),
            clock,
            mon,
            o,
            started: now.iso_seconds(),
            host: host_name(),
            stop: AtomicBool::new(false),
            thread: Mutex::new(None),
            acts: AtomicU64::new(0),
            cache: Mutex::new(None),
            shown: Mutex::new((ViewKey::Empty, 0, View::default())),
            cam_opts: CamOpts { max_age: s.max_frame_age, width: s.stream_width, quality: s.jpeg_quality },
            cam_view: Mutex::new(None),
            me: Mutex::new(Weak::new()),
            root_watch: Mutex::new(root_watch),
            doctor: Mutex::new(None),
        };
        ins.warm_faces(&mut lock(&ins.core), None);
        ins.restore_today();
        let first = Arc::new(ins.state_now());
        *lock(&ins.cache) = Some((Instant::now(), u64::MAX, first));
        ins
    }

    pub fn start(self: &Arc<Self>) {
        self.remember();
        let mut slot = lock(&self.thread);
        if self.stop.load(Ordering::SeqCst) || slot.as_ref().is_some_and(|h| !h.is_finished()) {
            return;
        }
        let me: Weak<Self> = Arc::downgrade(self);
        *slot = std::thread::Builder::new()
            .name("inspector".into())
            .spawn(move || {
                let mut last_k = u64::MAX;
                while let Some(ins) = me.upgrade() {
                    if ins.stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let rest = ins.step_guarded(&mut last_k);
                    drop(ins);
                    std::thread::sleep(rest);
                }
            })
            .ok();
    }

    fn remember(self: &Arc<Self>) {
        *lock(&self.me) = Arc::downgrade(self);
    }

    fn step_guarded(&self, last_k: &mut u64) -> Duration {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.step(last_k))) {
            Ok(rest) => rest,
            Err(p) => {
                lock(&self.core).error = format!("검사 오류: {}", panic_text(p.as_ref()));
                REST_ERROR
            }
        }
    }

    pub fn hold_busy(&self) -> Option<Busy<'_>> {
        (!self.capturing.swap(true, Ordering::SeqCst)).then(|| Busy(&self.capturing))
    }

    pub fn stop(&self) -> bool {
        self.stop.store(true, Ordering::SeqCst);
        self.cmp.ask_stop();
        if let Some(t) = self.cam.tuner() {
            t.search_cancel();
            self.fit_wait(&t);
            self.flow_stop();
        }
        let h = lock(&self.thread).take();
        if let Some(h) = h.filter(|h| h.thread().id() != std::thread::current().id()) {
            let _ = h.join();
        }
        let ended = self.cmp.stop(COMPARE_STOP_WAIT);
        let had = lock(&self.det).take();
        if had.is_some() {
            lock(&self.core).loaded = false;
        }
        drop(had);
        ended
    }

    pub fn load_model(&self, name: Option<&str>) -> String {
        if self.stop.load(Ordering::SeqCst) {
            return STOPPED_TEXT.to_string();
        }
        let (path, conf) = {
            let c = lock(&self.core);
            (c.settings.model_path(name), c.settings.data.conf)
        };
        let shown = path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let made = match &path {
            Some(p) if p.exists() => Detector::new(&p.to_string_lossy(), conf as f32),
            _ => Err(format!("모델 파일이 없습니다: {}", path.as_ref().map_or("None".to_string(), |p| p.display().to_string()))),
        };
        match made {
            Err(e) => {
                let msg = e.replace("ERROR ", "");
                let mut c = lock(&self.core);
                if !c.loaded {
                    (c.model_name, c.model_error) = (shown, msg.clone());
                }
                msg
            }
            Ok(det) => {
                {
                    let mut g = lock(&self.det);
                    if self.stop.load(Ordering::SeqCst) {
                        return STOPPED_TEXT.to_string();
                    }
                    *g = Some(Loaded { det, name: shown.clone() });
                }
                let mut c = lock(&self.core);
                (c.model_name, c.model_error, c.fallback_note, c.loaded) = (shown, String::new(), String::new(), true);
                String::new()
            }
        }
    }

    pub fn load_auto(&self) -> String {
        let models = lock(&self.core).settings.models();
        let Some(first) = models.first().cloned() else { return self.load_model(None) };
        let mut e = self.load_model(Some(first.as_str()));
        if e.is_empty() {
            return e;
        }
        for name in models.iter().filter(|n| n.ends_with(".onnx")) {
            let e2 = self.load_model(Some(name.as_str()));
            if e2.is_empty() {
                lock(&self.core).fallback_note = format!("{first}을(를) 쓸 수 없어 {name}(으)로 검사합니다({e}). ");
                return String::new();
            }
            e = format!("{e} / {name}도 쓸 수 없습니다: {e2}");
        }
        let mut c = lock(&self.core);
        if !c.loaded {
            c.model_error = e.clone();
        }
        e
    }

    pub fn model(&self) -> (String, String) {
        let c = lock(&self.core);
        (c.model_name.clone(), c.model_error.clone())
    }

    fn product_faces(c: &mut Core) -> (String, i64) {
        let p = c.products.current();
        (py_str(p.at("code")), face_count(&Py::Dict(p)))
    }

    fn now_face(&self, c: &mut Core) -> (String, i64, i64) {
        let (code, n) = Self::product_faces(c);
        if let Some(u) = c.unit.sync(&code, &Py::from(n)) {
            c.unit = u;
            c.drop_hold();
            Self::keep_crops(c);
            self.warm_faces(c, Some((&code, n)));
        }
        (code, n, c.unit.face)
    }

    fn warm_faces(&self, c: &mut Core, which: Option<(&str, i64)>) {
        if !c.settings.data.auto_face {
            return;
        }
        let (code, n) = match which {
            Some((code, n)) => (code.to_string(), n),
            None => Self::product_faces(c),
        };
        let defs = face_defs(&c.refs.listing(&code, &Py::from(n), false));
        let (finder, core) = (Arc::clone(&self.finder), Arc::clone(&self.core));
        let (turned, params) = (Arc::clone(&self.turned), self.o.face.clone());
        let _ = std::thread::Builder::new().name("face-warm".into()).spawn(move || {
            let mut f = lock(&finder);
            if let Some(face) = f.warm(&code, &defs, |k| lock(&core).refs.photo(&code, &Py::from(k as i64))) {
                eprintln!("면 사진 특징을 만들지 못했습니다: {code} {face}면");
            }
            drop(f);
            let plan = Self::turned_plan(&mut lock(&core), &code, n, &defs);
            match plan {
                Some(plan) => {
                    let _ = Self::turned_build(&turned, &plan, &params);
                }
                None => lock(&turned).clear(),
            }
        });
    }

    fn turned_plan(c: &mut Core, code: &str, n: i64, defs: &[Option<FaceDef>]) -> Option<turned_host::Plan> {
        let s = c.settings.data.clone();
        if !s.auto_face || !turned_host::wanted(s.face_matcher(), s.face_photos()) {
            return None;
        }
        let by_face: Vec<Option<inspect::Reference>> = (1..=n.max(0)).map(|k| c.refs.get(code, &Py::from(k)).and_then(|r| reference_of(&r))).collect();
        let dir = c.refs.dir.clone();
        turned_host::plan_for(&s, defs, &by_face, c.refs.data(), &dir, code, n)
    }

    fn turned_build(turned: &Mutex<turned_host::Cache>, plan: &turned_host::Plan, p: &face::Params) -> Arc<screw_rs::face_match::turned::Turned> {
        let (t, bad) = lock(turned).get(plan, |path| std::fs::read(path).ok().and_then(|jpg| face::face_pic(&jpg, p)));
        for b in bad {
            eprintln!("돌려 찍은 면 사진을 읽지 못했습니다 (그 사진은 쓰지 않습니다): {}", b.display());
        }
        t
    }

    fn listed(c: &mut Core, code: &Py) -> Result<Dict, String> {
        let p = match code {
            Py::Null => Some(c.products.current()),
            Py::Str(s) => c.products.all().into_iter().find(|p| p.at("code").as_str() == Some(s)),
            _ => None,
        };
        p.map(logic::with_faces).ok_or_else(|| logic::no_product_text(code))
    }

    fn product_list(c: &mut Core) -> Py {
        Py::List(c.products.all().into_iter().map(|p| Py::Dict(logic::with_faces(p))).collect())
    }

    fn keep_crops(c: &mut Core) {
        let keys = c.unit.crop_keys();
        c.crops = std::mem::take(&mut c.crops).keep(&keys);
    }

    fn add_crops(&self, res: &mut Dict, img: &Image, summary: &Summary, live: bool) {
        let now = self.clock.mono();
        let p = &self.o.logic;
        if live && let Some(v) = lock(&self.core).crops.live_reuse(now, res.at("screws"), p) {
            res.set("crops", Py::Dict(v));
            return;
        }
        let made = draw::crop_tiles(&self.o.draw, img, &draw::screw_spots(&summary.screws), 1.0);
        let (jpg, n) = match made {
            Some((j, n)) => (Some(j), n as i64),
            None => (None, 0),
        };
        let had = jpg.is_some();
        let mut c = lock(&self.core);
        let (crops, v) = std::mem::take(&mut c.crops).add(jpg, n, p);
        c.crops = crops;
        if live {
            c.crops.live = had.then(|| LiveTile { at: now, screws: res.at("screws").clone(), crops: v.clone() });
        }
        res.set("crops", Py::Dict(v));
    }

    fn record_crops_of(&self, rec: &Dict, file: &Path) -> Option<Vec<u8>> {
        let screws = rec.at("screws").as_list().filter(|l| !l.is_empty())?;
        if !file.is_file() {
            return None;
        }
        let img = screw_rs::cv::imread(&file.to_string_lossy()).ok()?;
        let k = draw::record_scale(&json_from_py(&Py::Dict(rec.clone())), img.w).ok()?;
        let spots: Vec<Option<[f64; 3]>> = screws.iter().map(|s| draw::tile_spot(&json_from_py(s))).collect();
        draw::crop_tiles(&self.o.draw, &img, &spots, k).map(|(j, _)| j)
    }

    fn fill_crops(&self, day: &str) {
        let jobs: Vec<(String, i64, Dict, PathBuf)> = {
            let mut c = lock(&self.core);
            let faces = c.unit.state().at("faces").as_list().map(<[Py]>::to_vec).unwrap_or_default();
            logic::crop_jobs(&faces)
                .into_iter()
                .filter_map(|(rid, n)| {
                    let rec = c.store.raw(day, &rid)?;
                    let file = c.store.root.join(day).join(store::path_name(&py_str(rec.at("image").or(&Py::Null))));
                    Some((rid, n, rec, file))
                })
                .collect()
        };
        let made: Vec<(String, i64, Vec<u8>)> = jobs.into_iter().filter_map(|(rid, n, rec, file)| Some((rid, n, self.record_crops_of(&rec, &file)?))).collect();
        let mut c = lock(&self.core);
        for (rid, n, jpg) in made {
            let (crops, k) = std::mem::take(&mut c.crops).add_kept(jpg);
            c.crops = crops;
            let v = logic::crops_value(k, self.o.logic.tile, n.min(self.o.logic.tile_max));
            if let Some(u) = c.unit.set_crops(&Py::from(rid.as_str()), &Py::Dict(v)) {
                c.unit = u;
            }
        }
        Self::keep_crops(&mut c);
    }

    fn restore_today(&self) {
        let day = day_of(self.clock.now());
        self.restore_core(&mut lock(&self.core), &day);
        self.fill_crops(&day);
    }

    fn restore_core(&self, c: &mut Core, day: &str) {
        let items = c.store.items(day);
        let keep = self.o.logic.history_max;
        c.today = Today::restore(day, &items, keep);
        c.times = logic::times_from_items(&items, keep);
        let (code, n) = Self::product_faces(c);
        let recs = c.store.load_day(day);
        c.unit = Unit::resume(&recs.iter().map(|r| Dict::clone(r)).collect::<Vec<_>>(), &code, &Py::from(n));
        let newest = c.unit.newest.clone();
        if recs.iter().rev().find(|r| store::py_eq(r.at("id"), &newest)).is_some_and(|r| r.at("face_by").truthy()) {
            c.unit = c.unit.stay();
        }
    }

    fn photo_for<'a>(&self, img: &'a Image) -> Photo<'a> {
        let (save, side, q) = {
            let c = lock(&self.core);
            (c.settings.data.save_images, c.settings.data.save_max_side, c.settings.data.save_quality)
        };
        let key = (side, q.clamp(50, 95));
        Photo { img, pre: save.then(|| (key, store::encode_image(img, key.0, key.1))) }
    }

    fn record(&self, c: &mut Core, res: &mut Dict, photo: &Photo) -> Result<bool, String> {
        let s = c.settings.data.clone();
        let opts = SaveOpts { max_side: s.save_max_side, quality: s.save_quality, limit_gb: Py::Float(s.records_max_gb) };
        let now = self.clock.now();
        if res.at("file").is_null()
            && let Some(j) = self.tuning_record()
        {
            res.set("camera_tuning", py_from_json(&j));
        }
        let img = s.save_images.then_some(photo);
        match store::save_face(&mut c.store, &c.unit, res, img, |p: &Photo, side, q| photo_jpg(p, side, q), &opts, now) {
            Ok(saved) => {
                c.unit = if saved.res.at("face_by").truthy() { saved.unit.stay() } else { saved.unit };
                *res = saved.res;
                res.set("id", saved.line.at("id").clone());
                res.set("photo_saved", (!saved.line.at("saved_size").is_null()).into());
                if !saved.note.is_empty() {
                    res.set("save_error", saved.note.as_str().into());
                }
                c.today = std::mem::take(&mut c.today).recorded(&day_of(now), res, self.o.logic.history_max);
                Self::keep_crops(c);
                Ok(true)
            }
            Err(e) => match save_fail_text(&e) {
                Some(text) => {
                    res.set("save_error", text.as_str().into());
                    c.store.warning = text;
                    Ok(false)
                }
                None => Err(e.to_string()),
            },
        }
    }

    fn auto_record(&self, res: &mut Dict, img: &Image) -> Result<(), String> {
        let mut c = lock(&self.core);
        if !c.settings.data.auto_save {
            c.auto = c.auto.reset();
            return Ok(());
        }
        let dets: Vec<(f64, f64, f64, f64)> = res
            .at("dets")
            .as_list()
            .unwrap_or(&[])
            .iter()
            .filter_map(|d| {
                let d = d.as_list()?;
                let f = |i: usize| d.get(i).and_then(Py::finite_num);
                Some((f(0)?, f(1)?, f(2)?, f(3)?))
            })
            .collect();
        let width = res.at("size").as_list().and_then(|s| s.first()).and_then(Py::finite_num).unwrap_or(0.0);
        let (auto, save) = c.auto.feed(&dets, width, self.clock.mono(), &self.o.auto);
        c.auto = auto;
        if !save {
            return Ok(());
        }
        drop(c);
        let photo = self.photo_for(img);
        let mut c = lock(&self.core);
        let mut rec = res.clone().with("source", "자동".into());
        let (code, n, face) = self.now_face(&mut c);
        if !(store::py_eq(rec.at("product"), &Py::from(code)) && store::py_eq(rec.at("faces"), &Py::from(n)) && store::py_eq(rec.at("face"), &Py::from(face))) {
            c.auto = c.auto.retry();
            return Ok(());
        }
        let saved = self.record(&mut c, &mut rec, &photo)?;
        for k in ["id", "photo_saved", "save_error", "unit"] {
            if let Some(v) = rec.get(k) {
                res.set(k, v.clone());
            }
        }
        if !saved {
            c.auto = c.auto.retry();
            return Ok(());
        }
        c.auto_last = Py::Dict(Dict(vec![
            ("id".into(), rec.at("id").clone()),
            ("time".into(), rec.at("time").clone()),
            ("score".into(), rec.at("score").clone()),
            ("photo_saved".into(), rec.at("photo_saved").truthy().into()),
            ("face".into(), rec.at("face").clone()),
        ]));
        Ok(())
    }

    fn delete_records(&self, day: &str, ids: &[String]) -> Result<store::DeleteOut, StoreError> {
        let out = self.delete_in_core(day, ids)?;
        if out.records > 0 {
            self.fill_crops(day);
        }
        Ok(out)
    }

    fn delete_answer(&self, day: &str, ids: &[String]) -> (Py, u16) {
        Self::delete_reply(&self.delete_out(day, ids))
    }

    fn delete_out(&self, day: &str, ids: &[String]) -> store::DeleteOut {
        match self.delete_records(day, ids) {
            Ok(o) => o,
            Err(StoreError::Value(e) | StoreError::NoSize(e)) => store::DeleteOut { error: format!("지우지 못했습니다: {e}"), ..Default::default() },
            Err(StoreError::Io(e) | StoreError::PhotoLeft(e) | StoreError::Os(store::WriteError { err: e, .. })) => {
                store::log_error("기록 지우기", &e);
                store::DeleteOut { error: format!("지우지 못했습니다 ({})", plain_error(&e)), ..Default::default() }
            }
        }
    }

    fn delete_reply(out: &store::DeleteOut) -> (Py, u16) {
        if out.error.is_empty() { (logic::delete_reply(out.records, out.files, out.freed), 200) } else { (err(logic::delete_error(&out.error, out.records, out.files)), 500) }
    }

    fn cancel_capture(&self, want: &Py) -> (Py, u16) {
        if self.busy() {
            return (err(logic::BUSY_TEXT), 409);
        }
        let target = {
            let c = lock(&self.core);
            let held = c.settings.data.mode != "live" && logic::holding(self.clock.mono(), c.hold_until);
            logic::cancel_target(held, c.result.as_ref().map(|r| r.at("id")), want)
        };
        match target {
            None => (logic::delete_reply(0, 0, 0), 200),
            Some((day, id)) => {
                let answer = self.clear_face(&day, &id);
                self.release_hold();
                answer
            }
        }
    }

    fn clear_face(&self, day: &str, id: &str) -> (Py, u16) {
        let ids = {
            let mut c = lock(&self.core);
            let recs = c.store.load_day(day);
            logic::face_ids(&recs.iter().map(|r| Dict::clone(r)).collect::<Vec<_>>(), id)
        };
        self.delete_answer(day, &ids)
    }

    fn delete_face(&self, want: &Py) -> (Py, u16) {
        if self.busy() {
            return (err(logic::BUSY_TEXT), 409);
        }
        let target = {
            let c = lock(&self.core);
            let faces = c.unit.state().at("faces").as_list().map(<[Py]>::to_vec).unwrap_or_default();
            logic::face_target(&faces, want)
        };
        match target {
            None => (logic::delete_reply(0, 0, 0), 200),
            Some((day, id)) => self.clear_face(&day, &id),
        }
    }

    fn clear_unit(&self) -> (Py, u16) {
        if self.busy() {
            return (err(logic::BUSY_TEXT), 409);
        }
        let ids: Vec<(String, Vec<String>)> = {
            let mut c = lock(&self.core);
            let faces = c.unit.state().at("faces").as_list().map(<[Py]>::to_vec).unwrap_or_default();
            let mut days: Vec<(String, Vec<String>)> = vec![];
            for (day, id) in logic::unit_targets(&faces) {
                let recs = c.store.load_day(&day);
                let more = logic::face_ids(&recs.iter().map(|r| Dict::clone(r)).collect::<Vec<_>>(), &id);
                match days.iter_mut().find(|d| d.0 == day) {
                    Some(d) => d.1.extend(more),
                    None => days.push((day, more)),
                }
            }
            days
        };
        let mut sum = store::DeleteOut::default();
        for (day, ids) in &ids {
            let out = self.delete_out(day, ids);
            sum.records += out.records;
            sum.files += out.files;
            sum.freed += out.freed;
            if !out.error.is_empty() {
                sum.error = out.error;
                break;
            }
        }
        {
            let mut c = lock(&self.core);
            if c.unit.faces.iter().all(Option::is_none) {
                let (code, n) = Self::product_faces(&mut c);
                c.unit = c.unit.reset(Some(&code), Some(&Py::from(n)));
                Self::keep_crops(&mut c);
            }
        }
        Self::delete_reply(&sum)
    }

    fn delete_in_core(&self, day: &str, ids: &[String]) -> Result<store::DeleteOut, StoreError> {
        let mut c = lock(&self.core);
        let ids_py = Py::List(ids.iter().map(|i| Py::from(i.as_str())).collect());
        let out = c.store.delete(&Py::from(day), &ids_py)?;
        if out.records > 0 {
            let left: Vec<Py> = c.store.load_day(day).iter().map(|r| Py::Dict(Dict::clone(r))).collect();
            let (u, _) = c.unit.remove(&out.ids, &left);
            c.unit = if c.settings.data.auto_face { u.open_if_gap() } else { u };
            if c.result.as_ref().is_some_and(|r| r.at("id").as_str().is_some_and(|i| out.ids.iter().any(|g| g == i))) {
                c.drop_hold();
            }
            let today = day_of(self.clock.now());
            c.today = std::mem::take(&mut c.today).deleted(&today, day, &out.ids, out.records);
            if c.today.date == day && c.auto_last.at("id").as_str().is_some_and(|i| out.ids.iter().any(|g| g == i)) {
                c.auto_last = Py::Null;
            }
        }
        Ok(out)
    }

    fn find_face(&self, img: &Image, code: &str, n: i64, defs: &[Option<FaceDef>], matcher: Matcher) -> (Option<Found>, Option<CamEvidence>) {
        let mut f = lock(&self.finder);
        let photo = |k: u32| lock(&self.core).refs.photo(code, &Py::from(k as i64));
        match matcher {
            Matcher::Old => (f.find(img, code, usize::try_from(n).unwrap_or(0), defs, photo), None),
            Matcher::New => {
                let fe = f.find_ev(img, code, usize::try_from(n).unwrap_or(0), defs, photo);
                (fe.found, fe.ev)
            }
        }
    }

    fn inspect(&self, img: &Arc<Image>, source: &str, auto: bool) -> Result<Option<Inspected>, String> {
        self.inspect_with(img, source, auto, None)
    }

    fn inspect_with(&self, img: &Arc<Image>, source: &str, auto: bool, picked_face: Option<u32>) -> Result<Option<Inspected>, String> {
        let (code, faces, face, s, defs, by_face, tplan) = {
            let mut c = lock(&self.core);
            let (code, n, face) = self.now_face(&mut c);
            let defs = face_defs(&c.refs.listing(&code, &Py::from(n), false));
            let by_face: Vec<Option<inspect::Reference>> = (1..=n.max(0)).map(|k| c.refs.get(&code, &Py::from(k)).and_then(|r| reference_of(&r))).collect();
            let tplan = if auto { Self::turned_plan(&mut c, &code, n, &defs) } else { None };
            (code, n, face, c.settings.data.clone(), defs, by_face, tplan)
        };
        let auto = auto && face::has_face_photos(&defs);
        let (w, h) = (img.w, img.h);
        let conf = s.conf;
        let low = s.conf_auto.then(|| conf.min(s.conf_spot));
        let matcher = matched::matcher_for(s.face_matcher(), &defs, &by_face);
        let det_conf = matched::det_conf(matcher, auto, conf, low);
        let (detected, found, wait_ms) = std::thread::scope(|sc| {
            let worker = auto.then(|| sc.spawn(|| self.find_face(img, &code, faces, &defs, matcher)));
            let detected = {
                let mut g = lock(&self.det);
                match g.as_mut() {
                    None => None,
                    Some(l) => {
                        l.det.conf = det_conf as f32;
                        let t0 = Instant::now();
                        let got = l.det.detect(img);
                        Some((got, t0.elapsed().as_secs_f64() * 1000.0, l.name.clone()))
                    }
                }
            };
            let t1 = Instant::now();
            let found = worker.map(|w| w.join().unwrap_or((None, None)));
            (detected, found, t1.elapsed().as_secs_f64() * 1000.0)
        });
        let Some((got, ms, model)) = detected else { return Ok(None) };
        lock(&self.core).ms = ms;
        let all = got?;
        let (dets, high) = matched::inspection_dets(matcher, &all, conf, low);
        let new_answer = match matcher {
            Matcher::Old => None,
            Matcher::New => {
                let chosen = lock(&self.core).unit.chosen;
                let worker = found.as_ref().map(|(f, ev)| (f.is_some(), ev.as_ref()));
                let picked = chosen.then(|| u32::try_from(face).unwrap_or(1));
                let layouts = matched::layouts(&by_face);
                let (match_dets, answer, hyps) = match tplan.filter(|_| auto && found.is_some()) {
                    None => matched::answer_hyps(worker, &all, (w, h), &layouts, picked),
                    Some(p) => {
                        let (d, a, o) = turned_host::answer_of(worker, &all, (w, h), &layouts, picked, || Some(Self::turned_build(&self.turned, &p, &self.o.face)));
                        (d, a, o.and_then(|o| o.hyps))
                    }
                };
                let unsure = answer.as_ref().is_some_and(|a| !(a.sure && a.face.is_some()));
                let choices = if unsure || picked_face.is_some() { matched::choices_of(hyps.as_ref(), &match_dets, (w, h), &layouts) } else { vec![] };
                Some((chosen, (match_dets, answer), choices))
            }
        };
        let choices: Vec<screw_rs::face_match::pick::Choice> = new_answer.as_ref().map(|(_, _, c)| c.clone()).unwrap_or_default();
        let forced = match picked_face {
            None => None,
            Some(k) => Some(choices.iter().find(|c| c.face == k).cloned().ok_or_else(|| logic::NO_PICK_TEXT.to_string())?),
        };
        let logic::Placed { pick, face, reference, count, snapped, matched } = {
            let mut c = lock(&self.core);
            let chosen_now = c.unit.chosen;
            let refs = &mut c.refs;
            let reference_of_face = |k: u32| by_face.get((k as usize).wrapping_sub(1)).cloned().flatten();
            let plan_of = |k: i64| {
                let (r, count) = refs.plan(&code, &Py::from(k));
                (r.and_then(|r| reference_of(&r)), count)
            };
            match new_answer {
                None => logic::place(found.as_ref().map(|(f, _)| f.as_ref()), chosen_now, face, reference_of_face, plan_of, &high, w, h, &self.o.face),
                Some((_, (match_dets, answer), _)) if forced.is_some() => {
                    let c = forced.as_ref().expect("고른 면의 후보");
                    matched::place_picked(found.as_ref().and_then(|(f, _)| f.as_ref()), answer.as_ref(), c, face, reference_of_face, plan_of, &match_dets, w, h)
                }
                Some((chosen, (match_dets, answer), _)) => {
                    let input = found.as_ref().map(|(f, _)| (f.as_ref(), answer.as_ref()));
                    matched::place_matched(input, chosen, face, reference_of_face, plan_of, &match_dets, w, h)
                }
            }
        };
        let si = s.inspect();
        let pen = screw_rs::angle::pen(inspect::pen_name(&si)).unwrap_or(screw_rs::angle::Pen::White);
        let t0 = Instant::now();
        let reader = s.line_reader();
        let recognize = s.recognize();
        let (marks, summary) = recognize.count(
            |d| screw_rs::penline::measure_pen(reader, img, d.x, d.y, d.r, &pen, &self.o.angle),
            |read| inspect::placed::measure_screws_placed(&s.inspect_params(&self.o.inspect), &dets, w, h, &si, reference.as_ref(), matched.as_deref(), low, read),
        );
        let angle_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let rec_dets: Vec<Det> = summary.dets.clone().unwrap_or(high);
        let skipped = reference.is_some() && s.use_reference && summary.expected == 0;
        let shapes = Self::shapes_of(&self.o.draw, &marks, &summary, w, h)?;
        let (expected, lacking, by_count) = store::expect_count(summary.found as i64, summary.expected as i64, &count.map_or(Py::Null, Py::from));
        let screws_py = py_of(&summary.screws);
        let score = store::score(screws_py.as_list().unwrap_or(&[]), &Py::from(expected), by_count).map_err(|e| format!("스코어를 셀 수 없습니다({e:?})"))?;
        let ref_moved = reference.as_ref().is_some_and(|r| r.moved) && summary.expected > 0;
        let m = Measured {
            time: hms(self.clock.now()),
            ms,
            source,
            model: &model,
            summary: &summary,
            angle_ms,
            dets: &rec_dets,
            size: (w, h),
            score: &score,
            by_count: by_count.then_some((expected, lacking)),
            product: Py::Str(code.to_string()),
            face,
            faces,
            pick: pick.as_ref().map(|p| (&p.rec, wait_ms, snapped)),
            low,
            ref_moved,
            hint: String::new(),
        };
        let mut res = logic::build_result(&m);
        if !recognize.lines() {
            screw_rs::recognize::blank(&mut res);
        }
        let hint = draw::result_hint(&logic::hint_in(&res), by_count, skipped, pick.as_ref().and_then(|p| p.why).map(why_key));
        res.set("hint", hint.into());
        {
            let mut c = lock(&self.core);
            c.times = logic::push_time(&c.times, logic::time_row(res.at("ms").clone(), res.at("angle_ms").clone()), self.o.logic.history_max);
        }
        let choices = if forced.is_some() { vec![] } else { choices.iter().map(|c| c.face).collect() };
        Ok(Some(Inspected { res, summary, shapes, marks, all, count: (expected, lacking, by_count), choices }))
    }

    pub fn inspect_photo(&self, img: Arc<Image>) -> Result<Option<PhotoCheck>, String> {
        let auto = lock(&self.core).settings.data.auto_face;
        let t0 = Instant::now();
        let got = self.inspect(&img, "사진 파일", auto)?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok(got.map(|i| Self::photo_check(i, ms)))
    }

    pub fn inspect_photo_picked(&self, img: Arc<Image>, face: u32) -> Result<Option<PhotoCheck>, String> {
        let auto = lock(&self.core).settings.data.auto_face;
        let t0 = Instant::now();
        let got = self.inspect_with(&img, "사진 파일", auto, Some(face))?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok(got.map(|i| Self::photo_check(i, ms)))
    }

    fn photo_check(i: Inspected, ms: f64) -> PhotoCheck {
        let (expected, lacking, by_count) = i.count;
        let ask = logic::ask_face(&i.res).map(|a| logic::ask_with_choices(a, &i.choices));
        PhotoCheck { ask, res: i.res, summary: i.summary, marks: i.marks, dets: i.all, expected, lacking, by_count, ms }
    }

    fn shapes_of(p: &draw::Params, marks: &[Mark], summary: &Summary, w: usize, h: usize) -> Result<Vec<Shape>, String> {
        draw::shown_scene_of_result(p, marks, summary, w, h, Some(&label_box))
    }

    fn capture(&self, upload: Option<(Arc<Image>, String)>) -> Py {
        if self.capturing.swap(true, Ordering::SeqCst) {
            return err(logic::CAPTURE_BUSY_TEXT);
        }
        let _busy = Busy(&self.capturing);
        if self.searching() {
            return err(screw_rs::tuning_search::BUSY_TEXT);
        }
        lock(&self.core).asked = None;
        let (img, file) = match upload {
            Some((img, name)) => (img, Some(name)),
            None => {
                let (img, _, t) = self.cam.latest_at(u64::MAX);
                let max_age = lock(&self.core).settings.data.max_frame_age;
                match img {
                    Some(i) if !too_old(self.cam.still(), t.map(|t| t.elapsed().as_secs_f64()), max_age) => (i, None),
                    _ => return err(logic::NO_CAMERA_TEXT),
                }
            }
        };
        self.capture_image(img, file)
    }

    fn capture_asked(&self) -> Py {
        if self.capturing.swap(true, Ordering::SeqCst) {
            return err(logic::CAPTURE_BUSY_TEXT);
        }
        let _busy = Busy(&self.capturing);
        if self.searching() {
            return err(screw_rs::tuning_search::BUSY_TEXT);
        }
        let asked = {
            let mut c = lock(&self.core);
            let a = c.asked.take();
            if a.is_some() {
                self.now_face(&mut c);
                c.unit = c.unit.release();
            }
            a
        };
        match asked {
            Some(a) => self.capture_image(a.img, a.file),
            None => err(logic::NO_ASKED_TEXT),
        }
    }

    fn capture_picked(&self, face: &Py) -> Py {
        if self.capturing.swap(true, Ordering::SeqCst) {
            return err(logic::CAPTURE_BUSY_TEXT);
        }
        let _busy = Busy(&self.capturing);
        if self.searching() {
            return err(screw_rs::tuning_search::BUSY_TEXT);
        }
        let asked = {
            let mut c = lock(&self.core);
            match c.asked.as_ref().map(|a| logic::picked_face(face, &a.choices)) {
                None => return err(logic::NO_ASKED_TEXT),
                Some(None) => return err(logic::NO_PICK_TEXT),
                Some(Some(k)) => {
                    let a = c.asked.take();
                    let (code, n, _) = self.now_face(&mut c);
                    if a.as_ref().is_some_and(|a| a.product != (code, n)) {
                        return err(logic::NO_ASKED_TEXT);
                    }
                    if logic::picked_releases(c.unit.chosen, c.unit.face, k) {
                        c.unit = c.unit.release();
                    }
                    a.map(|a| (a, k))
                }
            }
        };
        match asked {
            Some((a, k)) => self.capture_image_with(a.img, a.file, Some(k)),
            None => err(logic::NO_ASKED_TEXT),
        }
    }

    fn capture_image(&self, img: Arc<Image>, file: Option<String>) -> Py {
        self.capture_image_with(img, file, None)
    }

    fn capture_image_with(&self, img: Arc<Image>, file: Option<String>, picked: Option<u32>) -> Py {
        let from_file = file.is_some();
        let name = file.clone().unwrap_or_default();
        let auto = lock(&self.core).settings.data.auto_face;
        let fail = |e: String| {
            let mut c = lock(&self.core);
            c.error = format!("검사 오류: {e}");
            err(c.error.clone())
        };
        let ins = match self.inspect_with(&img, if from_file { "사진 파일" } else { "사진 찍기" }, auto, picked) {
            Err(e) => return fail(e),
            Ok(None) => {
                let e = lock(&self.core).model_error.clone();
                return err(if e.is_empty() { logic::NO_MODEL_TEXT.to_string() } else { e });
            }
            Ok(Some(i)) => i,
        };
        let mut res = ins.res;
        if let Some(ask) = logic::ask_face(&res) {
            let ask = logic::ask_with_choices(ask, &ins.choices);
            let choices: Vec<u32> = ask.at("choices").as_list().map(|l| l.iter().filter_map(|f| f.as_int().and_then(|f| u32::try_from(f).ok())).collect()).unwrap_or_default();
            if !ask.at("best").is_null() || !choices.is_empty() {
                let product = (py_str(res.at("product")), res.at("faces").as_int().and_then(|n| i64::try_from(n).ok()).unwrap_or(0));
                lock(&self.core).asked = Some(Asked { img, file, choices, product });
            }
            return Py::Dict(Dict(vec![("ask_face".into(), ask)]));
        }
        if from_file {
            res.set("file", name.into());
        }
        self.add_crops(&mut res, &img, &ins.summary, false);
        let photo = self.photo_for(&img);
        let mut c = lock(&self.core);
        if let Err(e) = self.record(&mut c, &mut res, &photo) {
            c.error = format!("검사 오류: {e}");
            return err(c.error.clone());
        }
        self.compare_remember(&img, &res);
        let now = self.clock.mono();
        c.serial += 1;
        c.held = Some(Held { serial: c.serial, img, shapes: Arc::new(ins.shapes) });
        (c.result, c.result_t, c.hold_until, c.error) = (Some(res.clone()), now, now + self.o.logic.hold_sec, String::new());
        Py::Dict(res)
    }

    fn live_once(&self, img: Arc<Image>) -> Result<(), String> {
        let Some(ins) = self.inspect(&img, "실시간", false)? else { return Ok(()) };
        let mut res = ins.res;
        self.add_crops(&mut res, &img, &ins.summary, true);
        self.auto_record(&mut res, &img)?;
        let mut c = lock(&self.core);
        c.serial += 1;
        c.held = Some(Held { serial: c.serial, img, shapes: Arc::new(ins.shapes) });
        (c.result, c.result_t, c.error) = (Some(res), self.clock.mono(), String::new());
        Ok(())
    }

    pub fn step(&self, last_k: &mut u64) -> Duration {
        self.watch_root(self.clock.mono());
        let (img, k, _) = self.cam.latest_at(*last_k);
        let Some(img) = img else { return REST_NO_FRAME };
        *last_k = k;
        let (live, ready) = {
            let c = lock(&self.core);
            (c.settings.data.mode == "live", c.loaded)
        };
        if live && ready && !self.searching() {
            return match self.live_once(img) {
                Ok(()) => Duration::ZERO,
                Err(e) => {
                    lock(&self.core).error = format!("검사 오류: {e}");
                    REST_ERROR
                }
            };
        }
        {
            let mut c = lock(&self.core);
            c.auto = c.auto.reset();
            if !logic::holding(self.clock.mono(), c.hold_until) {
                c.held = None;
            }
        }
        REST_PREVIEW
    }

    fn make_draft(&self, upload: Option<(Arc<Image>, String)>) -> (Py, u16) {
        if self.capturing.swap(true, Ordering::SeqCst) {
            return (err(logic::BUSY_TEXT), 409);
        }
        let _busy = Busy(&self.capturing);
        if self.searching() {
            return (err(screw_rs::tuning_search::BUSY_TEXT), 409);
        }
        let from_file = upload.is_some();
        let (img, name) = match upload {
            Some(u) => u,
            None => {
                let (img, _, t) = self.cam.peek_at();
                let max_age = lock(&self.core).settings.data.max_frame_age;
                match img {
                    Some(i) if !too_old(self.cam.still(), t.map(|t| t.elapsed().as_secs_f64()), max_age) => (i, String::new()),
                    _ => return (err(logic::NO_CAMERA_TEXT), 503),
                }
            }
        };
        let conf = lock(&self.core).settings.data.conf;
        let got = {
            let mut g = lock(&self.det);
            match g.as_mut() {
                None => None,
                Some(l) => {
                    l.det.conf = conf as f32;
                    Some((l.det.detect(&img), l.name.clone()))
                }
            }
        };
        let Some((dets, model)) = got else {
            let e = lock(&self.core).model_error.clone();
            return (err(if e.is_empty() { logic::NO_MODEL_TEXT.to_string() } else { e }), 503);
        };
        let failed = || {
            store::log_error("초안 만들기", &"사진에서 나사를 찾지 못했습니다");
            (err(logic::DRAFT_FAIL_TEXT), 500)
        };
        let Ok(dets) = dets else { return failed() };
        let (w, h) = (img.w, img.h);
        let circles = logic::draft_circles(&dets, w, h);
        let Ok((jpg, small)) = store::encode_image(&img, store::FACE_PHOTO_SIDE, store::FACE_PHOTO_QUALITY) else { return failed() };
        let k = {
            let mut c = lock(&self.core);
            c.draft_seq += 1;
            c.draft = Some(Draft { id: c.draft_seq, jpg: Arc::new(jpg), size: [w, h], model: model.clone() });
            c.draft_seq
        };
        let mut out = vec![
            ("draft", Py::from(k)),
            ("size", Py::List(vec![w.into(), h.into()])),
            ("model", model.as_str().into()),
            ("circles", logic::circles_py(&circles)),
            ("count", circles.len().into()),
            ("found", dets.len().into()),
            ("photo", format!("/api/define/draft.jpg?id={k}").into()),
            ("photo_size", Py::List(small.iter().map(|v| Py::from(*v)).collect())),
            ("source", if from_file { "사진 파일" } else { "사진 찍기" }.into()),
        ];
        if from_file {
            out.push(("file", name.into()));
        }
        (ok_with(out), 200)
    }

    fn busy(&self) -> bool {
        self.capturing.load(Ordering::SeqCst)
    }

    fn searching(&self) -> bool {
        self.cam.tuner().is_some_and(|t| t.searching())
    }

    fn define_save(&self, data: &Dict) -> (Py, u16) {
        let mut c = lock(&self.core);
        if self.busy() {
            return (err(logic::BUSY_TEXT), 409);
        }
        let p = match Self::listed(&mut c, data.at("product")) {
            Ok(p) => p,
            Err(e) => return (err(e), 400),
        };
        let (code, n) = (py_str(p.at("code")), face_count(&Py::Dict(p.clone())));
        let a = match logic::define_args(data, n) {
            Ok(a) => a,
            Err(e) => return (err(e), 400),
        };
        let now = self.clock.now();
        let circles = logic::circles_py(&a.circles);
        let saved = if a.draft.is_null() {
            c.refs.set_points(&code, &a.face, &circles, &a.count, now).map(|_| ())
        } else {
            let draft = c.draft.clone().filter(|d| logic::draft_no(&a.draft) == Some(d.id as i128));
            let Some(d) = draft else { return (err("넣은 사진이 남아 있지 않습니다. 사진을 다시 넣어 주세요"), 400) };
            let entry = Py::Dict(Dict(vec![
                ("created".into(), now.iso_seconds().into()),
                ("size".into(), Py::List(vec![d.size[0].into(), d.size[1].into()])),
                ("model".into(), d.model.as_str().into()),
                ("points".into(), circles.clone()),
                ("count".into(), a.count.clone()),
            ]));
            let r = c.refs.set(&code, &a.face, &entry, Some(&d.jpg));
            if r.is_ok() && c.draft.as_ref().is_some_and(|x| x.id == d.id) {
                c.draft = None;
            }
            r
        };
        match saved {
            Ok(()) => {}
            Err(StoreError::NoSize(_)) => return (err("이 면에는 면 사진이 없어 나사 자리를 넣을 수 없습니다. 사진을 먼저 넣어 주세요(나사 수만 적을 수는 있습니다)"), 400),
            Err(StoreError::Value(_)) => return (err(logic::CODE_TEXT), 400),
            Err(StoreError::Io(e) | StoreError::PhotoLeft(e) | StoreError::Os(store::WriteError { err: e, .. })) => {
                store::log_error("부품 정의 저장", &e);
                return (err(format!("부품 정의를 저장하지 못했습니다 ({})", plain_error(&e))), 500);
            }
        }
        if !a.draft.is_null() {
            self.warm_faces(&mut c, Some((&code, n)));
        }
        let def = c.refs.face(&code, &a.face).map(|d| d.to_dict()).unwrap_or_default();
        let mut out = Dict(vec![("ok".into(), true.into()), ("product".into(), code.as_str().into()), ("face".into(), a.face.clone())]);
        out.0.extend(def.0);
        out.set("photo_changed", (!a.draft.is_null()).into());
        out.set("definitions", Py::List(c.refs.listing(&code, &Py::from(n), true)));
        (Py::Dict(out), 200)
    }

    fn define_count(&self, data: &Dict) -> (Py, u16) {
        let mut c = lock(&self.core);
        if self.busy() {
            return (err(logic::BUSY_TEXT), 409);
        }
        let p = match Self::listed(&mut c, data.at("product")) {
            Ok(p) => p,
            Err(e) => return (err(e), 400),
        };
        let (code, n) = (py_str(p.at("code")), face_count(&Py::Dict(p)));
        let (face, count) = (data.at("face"), data.at("count"));
        if store::face_no(face, n).is_none() {
            return (err(format!("면 번호는 1~{n} 사이 정수로 넣으세요")), 400);
        }
        if store::count_no(count).is_none() {
            return (err(format!("나사 수는 0~{} 사이 정수로 넣으세요", store::COUNT_MAX)), 400);
        }
        let now = self.clock.now();
        match c.refs.set_count(&code, face, count, now) {
            Ok(d) => {
                let mut out = Dict(vec![("ok".into(), true.into()), ("product".into(), code.as_str().into()), ("face".into(), face.clone())]);
                out.0.extend(d.map(|d| d.to_dict()).unwrap_or_default().0);
                out.set("definitions", Py::List(c.refs.listing(&code, &Py::from(n), true)));
                (Py::Dict(out), 200)
            }
            Err(StoreError::Value(_) | StoreError::NoSize(_)) => (err(logic::CODE_TEXT), 400),
            Err(StoreError::Io(e) | StoreError::PhotoLeft(e) | StoreError::Os(store::WriteError { err: e, .. })) => {
                store::log_error("나사 수 적기", &e);
                (err(format!("부품 정의를 저장하지 못했습니다 ({})", plain_error(&e))), 500)
            }
        }
    }

    fn define_clear(&self, data: &Dict) -> (Py, u16) {
        let mut c = lock(&self.core);
        if self.busy() {
            return (err(logic::BUSY_TEXT), 409);
        }
        let p = match Self::listed(&mut c, data.at("product")) {
            Ok(p) => p,
            Err(e) => return (err(e), 400),
        };
        let (code, n) = (py_str(p.at("code")), face_count(&Py::Dict(p)));
        let face = data.at("face");
        if store::face_no(face, n).is_none() {
            return (err(format!("면 번호는 1~{n} 사이 정수로 넣으세요")), 400);
        }
        let defs = |c: &mut Core| Py::List(c.refs.listing(&code, &Py::from(n), true));
        match c.refs.clear(&code, face) {
            Ok(false) => (err("등록된 정의가 없습니다"), 400),
            Ok(true) => (ok_with(vec![("product", Py::from(code.as_str())), ("face", face.clone()), ("definitions", defs(&mut c))]), 200),
            Err(StoreError::PhotoLeft(e)) => {
                store::log_error("부품 정의 지우기(면 사진 파일)", &e);
                let text = format!("{}면 정의는 지웠지만 면 사진 파일은 지우지 못했습니다 ({}). 남은 사진은 화면에 나오지 않습니다", py_str(face), plain_error(&e));
                (Py::Dict(Dict(vec![("error".into(), text.into()), ("definitions".into(), defs(&mut c))])), 500)
            }
            Err(e) => {
                let why = match &e {
                    StoreError::Io(io) | StoreError::Os(store::WriteError { err: io, .. }) => plain_error(io),
                    _ => "파일 오류",
                };
                store::log_error("부품 정의 지우기", &e);
                (Py::Dict(Dict(vec![("error".into(), format!("부품 정의를 지우지 못했습니다 ({why})").into()), ("definitions".into(), defs(&mut c))])), 500)
            }
        }
    }

    fn save_product(&self, data: &Dict) -> (Py, u16) {
        let mut c = lock(&self.core);
        let e = c.products.upsert(data.at("code"), data.at("name"), data.at("note"), data.at("faces"), data.at("new"));
        self.now_face(&mut c);
        if !e.is_empty() {
            let exists = e.starts_with(store::EXISTS_TEXT);
            return (Py::Dict(Dict(vec![("error".into(), e.into()), ("exists".into(), exists.into())])), 400);
        }
        let code = logic::norm_code(data.at("code"));
        let product = Self::listed(&mut c, &code).map_or(Py::Null, Py::Dict);
        (ok_with(vec![("unit", Py::Dict(c.unit.state())), ("product", product)]), 200)
    }

    fn remove_product(&self, data: &Dict) -> (Py, u16) {
        let mut c = lock(&self.core);
        if self.busy() {
            return (err(logic::BUSY_TEXT), 409);
        }
        let code = logic::norm_code(data.at("code"));
        let e = c.products.remove(&code, true);
        if !e.is_empty() {
            return (err(e), 400);
        }
        let code_s = py_str(&code);
        let (faces, files, left) = match c.refs.remove_product(&code_s) {
            Ok((f, n)) => (Py::from(f), Py::from(n), String::new()),
            Err(StoreError::PhotoLeft(e)) => {
                store::log_error("부품 지우기(면 사진 파일)", &e);
                (Py::Null, Py::Null, format!("면 사진 파일 가운데 지우지 못한 것이 있습니다 ({}). 남은 사진은 화면에 나오지 않습니다", plain_error(&e)))
            }
            Err(e) => {
                let why = match &e {
                    StoreError::Io(io) | StoreError::Os(store::WriteError { err: io, .. }) => plain_error(io),
                    _ => "파일 오류",
                };
                store::log_error("부품 지우기(부품 정의)", &e);
                return (err(format!("부품을 지우지 못했습니다 ({why})")), 500);
            }
        };
        let e = c.products.remove(&code, false);
        if !e.is_empty() {
            let text = format!("{code_s} 부품의 정의는 지웠지만 부품 목록에서 빼지 못했습니다: {e}");
            return (Py::Dict(Dict(vec![("error".into(), text.into()), ("products".into(), Self::product_list(&mut c))])), 500);
        }
        if !left.is_empty() {
            let text = format!("{code_s} 부품은 지웠지만 {left}");
            return (Py::Dict(Dict(vec![("error".into(), text.into()), ("products".into(), Self::product_list(&mut c))])), 500);
        }
        (ok_with(vec![("code", code), ("faces", faces), ("photos", files), ("products", Self::product_list(&mut c))]), 200)
    }

    fn definition_list(&self, code: &Py) -> (Py, u16) {
        let mut c = lock(&self.core);
        let p = match Self::listed(&mut c, code) {
            Ok(p) => p,
            Err(e) => return (err(e), 404),
        };
        let pc = py_str(p.at("code"));
        let defs = c.refs.listing(&pc, p.at("faces"), true);
        let note = c.products.remove(p.at("code"), true);
        let total: i128 = defs.iter().filter(|d| d.truthy()).filter_map(|d| d.at("count").as_int()).sum();
        let current = c.products.current().at("code").clone();
        let out = Dict(vec![
            ("product".into(), Py::Dict(p)),
            ("current".into(), current),
            ("definitions".into(), Py::List(defs)),
            ("total".into(), Py::Int(total)),
            ("removable".into(), note.is_empty().into()),
            ("remove_note".into(), note.into()),
        ]);
        (Py::Dict(out), 200)
    }

    fn release_hold(&self) {
        lock(&self.core).drop_hold();
    }

    fn set_face(&self, face: &Py, release: bool) -> String {
        let mut c = lock(&self.core);
        if self.busy() {
            return logic::BUSY_TEXT.into();
        }
        self.now_face(&mut c);
        if release {
            c.unit = c.unit.release();
            return String::new();
        }
        match c.unit.select(face) {
            Ok(u) => {
                c.unit = u;
                String::new()
            }
            Err(e) => e,
        }
    }

    fn new_unit(&self) -> String {
        let mut c = lock(&self.core);
        if self.busy() {
            return logic::BUSY_TEXT.into();
        }
        let (code, n) = Self::product_faces(&mut c);
        c.unit = c.unit.reset(Some(&code), Some(&Py::from(n)));
        Self::keep_crops(&mut c);
        c.drop_hold();
        String::new()
    }

    fn change_settings(&self, data: &Dict) -> (Py, u16) {
        let changes = match settings::validate_update(&json_from_py(&Py::Dict(data.clone()))) {
            Ok(v) => v,
            Err(e) => return (err(e), 400),
        };
        let recognize = match screw_rs::recognize::from_request(&json_from_py(&Py::Dict(data.clone()))) {
            Ok(v) => v,
            Err(e) => return (err(e), 400),
        };
        let model = changes.iter().find(|(k, _)| k == "model").and_then(|(_, v)| match v {
            Val::Str(s) => Some(s.clone()),
            _ => None,
        });
        let (set_model, models, loaded_name) = {
            let c = lock(&self.core);
            (c.settings.data.model.clone(), c.settings.models(), c.model_name.clone())
        };
        match model.as_deref() {
            Some("") => {
                if !set_model.is_empty() {
                    let e = self.load_auto();
                    if !e.is_empty() {
                        return (err(format!("모델을 바꾸지 못했습니다(원래 모델을 계속 씁니다): {e}")), 400);
                    }
                }
            }
            Some(m) if m != loaded_name => {
                if !models.iter().any(|x| x == m) {
                    return (err(format!("모델이 없습니다: {m}")), 400);
                }
                let e = self.load_model(Some(m));
                if !e.is_empty() {
                    return (err(format!("모델을 바꾸지 못했습니다(원래 모델을 계속 씁니다): {e}")), 400);
                }
            }
            _ => {}
        }
        let tol_auto = json_from_py(&Py::Dict(data.clone())).get(settings::TOLERANCE_AUTO_KEY).map(settings::Json::truthy);
        let mut c = lock(&self.core);
        c.settings.data = c.settings.data.with(&changes);
        if let Some(on) = tol_auto {
            c.settings.data = c.settings.data.with_extra(settings::TOLERANCE_AUTO_KEY, settings::Json::Bool(on));
        }
        if let Some(r) = recognize {
            c.settings.data = c.settings.data.with_recognize(r);
        }
        if let Err(e) = c.settings.save() {
            return (err(format!("설정 파일을 쓰지 못했습니다: {}", os_text(&e))), 500);
        }
        (ok_with(vec![]), 200)
    }

    fn change_mode(&self, data: &Dict) -> (Py, u16) {
        let m = match settings::validate_mode(&json_from_py(&Py::Dict(data.clone()))) {
            Ok(m) => m,
            Err(e) => return (err(e), 400),
        };
        let mut c = lock(&self.core);
        c.settings.data.mode = m;
        if let Err(e) = c.settings.save() {
            return (err(format!("설정 파일을 쓰지 못했습니다: {}", os_text(&e))), 500);
        }
        c.drop_hold();
        (ok_with(vec![]), 200)
    }

    fn uploaded(&self, data: &Dict, name_q: Option<&str>) -> Result<(Arc<Image>, String), (Py, u16)> {
        let p = &self.o.logic;
        let limit = 50u64 * 1024 * 1024;
        let too_big = || (err(format!("사진이 없거나 너무 큽니다({}MB까지)", limit / (1 << 20))), 400);
        let path = data.at("path").as_str().ok_or_else(too_big)?;
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if size == 0 || size > limit {
            return Err(too_big());
        }
        let bytes = std::fs::read(path).map_err(|_| too_big())?;
        let unreadable = || (err("사진을 읽을 수 없습니다 (JPG·PNG 사진만 됩니다)"), 400);
        let (w, h) = pic::photo_size(&bytes).ok_or_else(unreadable)?;
        if w.saturating_mul(h) > p.max_pixels {
            return Err((err(format!("사진이 너무 큽니다 ({w}x{h}, {}백만 화소까지)", p.max_pixels / 1_000_000)), 400));
        }
        let img = camera::decode_photo(&bytes).ok_or_else(unreadable)?;
        let name = name_q.map(str::to_string).or_else(|| data.at("name").as_str().map(str::to_string)).unwrap_or_default();
        Ok((Arc::new(img), logic::head(&name, p.name_max)))
    }

    pub fn state_now(&self) -> Py {
        let (sys, busy) = (self.sys_now(), self.busy());
        self.state_of(&mut lock(&self.core), sys, busy)
    }

    fn sys_now(&self) -> Py {
        let (sys, uptime) = self.mon.as_ref().map(Monitor::read).unwrap_or_default();
        match py_of(&sys) {
            Py::Dict(d) => Py::Dict(d.with("uptime", Py::from(uptime as i64))),
            other => other,
        }
    }

    fn state_of(&self, c: &mut Core, sys: Py, busy: bool) -> Py {
        let models = c.settings.models();
        let backend = if c.loaded { "rknn(NPU)" } else { "" };
        let s = c.settings.data.clone();
        let storage = c.store.status(&Py::Float(s.records_max_gb));
        let product = logic::with_faces(c.products.current());
        let products: Vec<Dict> = c.products.all().into_iter().map(logic::with_faces).collect();
        let (code, n, _) = self.now_face(c);
        let definitions = c.refs.listing(&code, &Py::from(n), false);
        let auto = s.auto_face && definitions.iter().any(|d| d.at("photo").truthy());
        let unit = logic::unit_for_screen(c.unit.state(), c.unit.chosen, auto, &c.crops);
        let day = day_of(self.clock.now());
        c.today = std::mem::take(&mut c.today).roll(&day);
        let now = self.clock.mono();
        let warnings = vec![c.settings.warning.clone(), c.refs.warning.clone(), c.fallback_note.clone(), c.products.warning.clone(), py_str(storage.at("warning"))];
        let tiers = models.iter().map(|m| (m.clone(), c.settings.tier(m))).collect();
        let (camera_ok, camera_loss) = camera_now(&*self.cam);
        logic::state_json(logic::StateParts {
            mode: s.mode.clone(),
            result: c.result.clone(),
            result_age: c.result.as_ref().map(|_| now - c.result_t),
            history: c.today.history.clone(),
            today: c.today.to_py(),
            ms: c.ms,
            holding: logic::holding(now, c.hold_until),
            model: c.model_name.clone(),
            model_error: c.model_error.clone(),
            backend: backend.into(),
            camera: self.cam.status(),
            camera_ok,
            camera_loss,
            error: c.error.clone(),
            warnings,
            settings: py_from_json(&s.to_json()),
            models,
            model_tiers: tiers,
            definitions,
            unit,
            pens: logic::pens(),
            host: self.host.clone(),
            started: self.started.clone(),
            can_control: true,
            busy,
            product,
            products,
            ci: c.settings.ci_url(),
            sys,
            storage,
            auto_save: s.auto_save,
            auto_armed: c.auto.armed,
            auto_last: c.auto_last.clone(),
            times: c.times.clone(),
            stale_sec: self.o.logic.stale_sec,
        })
    }

    pub fn act_status(&self, a: &Action) -> (Py, u16) {
        self.acts.fetch_add(1, Ordering::SeqCst);
        let out = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.handle(a))) {
            Ok(out) => out,
            Err(p) => {
                let r = logic::panic_reply(query::split(&a.path).0, &panic_text(p.as_ref()));
                if let Some(e) = r.error {
                    lock(&self.core).error = e;
                }
                (r.body, r.status)
            }
        };
        self.acts.fetch_add(1, Ordering::SeqCst);
        out
    }

    fn handle(&self, a: &Action) -> (Py, u16) {
        let (path, q) = query::split(&a.path);
        match path {
            "/api/state" => return (self.state_now(), 200),
            "/api/records/days" => {
                let days = lock(&self.core).store.days();
                return (Py::Dict(Dict(vec![("days".into(), Py::List(days.into_iter().map(Py::Dict).collect()))])), 200);
            }
            "/api/records" => {
                let day = q.first("date").map(str::to_string).unwrap_or_else(|| day_of(self.clock.now()));
                if !date_ok(&day) {
                    return (err(logic::BAD_DATE_TEXT), 400);
                }
                let items = lock(&self.core).store.items(&day);
                let units = store::units(&items);
                return (Py::Dict(Dict(vec![("date".into(), day.into()), ("items".into(), Py::List(items.into_iter().map(Py::Dict).collect())), ("units".into(), Py::Dict(units))])), 200);
            }
            "/api/define/list" => return self.definition_list(&q.first("product").map_or(Py::Null, Py::from)),
            "/api/camera.jpg" => {
                return match self.camera_jpg() {
                    Some(_) => (ok_with(vec![]), 200),
                    None => (Py::Dict(Dict(vec![("error".into(), logic::NO_CAMERA_TEXT.into()), ("camera".into(), self.cam.status().into())])), 503),
                };
            }
            "/api/records/shapes" => return self.record_shapes(q.first("date").unwrap_or(""), q.first("id").unwrap_or("")),
            p if p.starts_with("/api/compare") => return self.compare_act(p, &q, a),
            _ => {}
        }
        let Some(data) = a.body.as_dict() else { return (err(logic::BAD_REQUEST_TEXT), 400) };
        match path {
            "/api/capture" => (self.capture(None), 200),
            "/api/capture/as" => (self.capture_asked(), 200),
            "/api/capture/pick" => (self.capture_picked(data.at("face")), 200),
            "/api/capture/upload" => match self.uploaded(data, q.first("name")) {
                Ok(u) => (self.capture(Some(u)), 200),
                Err(e) => e,
            },
            "/api/define/draft/upload" => match self.uploaded(data, q.first("name")) {
                Ok(u) => self.make_draft(Some(u)),
                Err(e) => e,
            },
            "/api/define/draft/camera" => self.make_draft(None),
            "/api/records/mark" => {
                let now = self.clock.now();
                let (item, e) = lock(&self.core).store.set_mark(data.at("date"), data.at("id"), data.at("mark"), data.at("memo"), now);
                match item {
                    Some(it) if e.is_empty() => (ok_with(vec![("item", Py::Dict(it))]), 200),
                    _ => (err(e), 400),
                }
            }
            "/api/records/dir" => self.records_dir_act(data),
            "/api/records/delete" => match logic::delete_args(data, &self.o.logic) {
                Err(e) => (err(e), 400),
                Ok((day, ids)) => self.delete_answer(&day, &ids),
            },
            "/api/capture/cancel" => self.cancel_capture(data.at("id")),
            "/api/face/delete" => self.delete_face(data.at("id")),
            "/api/unit/clear" => self.clear_unit(),
            "/api/product" => {
                let mut c = lock(&self.core);
                let e = c.products.select(data.at("code"));
                self.now_face(&mut c);
                if e.is_empty() { (ok_with(vec![("unit", Py::Dict(c.unit.state()))]), 200) } else { (err(e), 400) }
            }
            "/api/products" => self.save_product(data),
            "/api/products/delete" => self.remove_product(data),
            "/api/face" => {
                let e = self.set_face(data.at("face"), data.at("release").truthy());
                if e.is_empty() {
                    let unit = lock(&self.core).unit.state();
                    (ok_with(vec![("face", data.at("face").clone()), ("unit", Py::Dict(unit))]), 200)
                } else {
                    let code = if e == logic::BUSY_TEXT { 409 } else { 400 };
                    (err(e), code)
                }
            }
            "/api/unit/new" => {
                let e = self.new_unit();
                if e.is_empty() { (ok_with(vec![("unit", Py::Dict(lock(&self.core).unit.state()))]), 200) } else { (err(e), 409) }
            }
            "/api/release" => {
                self.release_hold();
                (ok_with(vec![]), 200)
            }
            "/api/mode" => self.change_mode(data),
            "/api/settings" => self.change_settings(data),
            "/api/define/save" => self.define_save(data),
            "/api/define/count" => self.define_count(data),
            "/api/define/clear" => self.define_clear(data),
            p if p.starts_with("/api/doctor/") && self.doctor_on() => self.doctor_act(p, data),
            p if p.starts_with("/api/tuning/") => self.tuning_act(p, data),
            _ => (err(format!("없는 주소입니다: {}", logic::head(path, 80))), 404),
        }
    }

    fn camera_jpg(&self) -> Option<Arc<Vec<u8>>> {
        let (img, k, t) = self.cam.peek_at();
        let o = self.cam_opts;
        let img = img.filter(|_| !too_old(self.cam.still(), t.map(|t| t.elapsed().as_secs_f64()), o.max_age))?;
        let cached = lock(&self.cam_view).as_ref().filter(|(ck, _)| *ck == k).map(|(_, j)| Arc::clone(j));
        if cached.is_some() {
            return cached;
        }
        let jpg = Arc::new(pic::stream_jpg(&img, o.width, o.quality)?);
        *lock(&self.cam_view) = Some((k, Arc::clone(&jpg)));
        Some(jpg)
    }

    fn record_file(&self, day: &str, rid: &str) -> Option<(Dict, PathBuf, PathBuf)> {
        if !date_ok(day) || !id_ok(rid) {
            return None;
        }
        let mut c = lock(&self.core);
        let rec = c.store.raw(day, rid)?;
        let d = c.store.root.join(day);
        let file = d.join(store::path_name(&py_str(rec.at("image").or(&Py::Null))));
        Some((rec, d.join(format!("{rid}_result.jpg")), file))
    }

    fn record_view(&self, day: &str, rid: &str) -> Option<Vec<u8>> {
        let (_, old, file) = self.record_file(day, rid)?;
        if old.is_file() {
            return std::fs::read(old).ok();
        }
        if !file.is_file() {
            return None;
        }
        let img = screw_rs::cv::imread(&file.to_string_lossy()).ok()?;
        let (vw, vh) = draw::view_size(&self.o.draw, img.w, img.h);
        if (vw, vh) == (img.w, img.h) {
            return std::fs::read(&file).ok();
        }
        pic::encode_jpg(&pic::resize_area(&img, vw, vh)?, 85)
    }

    fn record_shapes(&self, day: &str, rid: &str) -> (Py, u16) {
        let missing = || (err("기록이나 사진이 없습니다"), 404);
        let Some((rec, old, file)) = self.record_file(day, rid) else { return missing() };
        let path = if old.is_file() { &old } else { &file };
        let Ok(img) = screw_rs::cv::imread(&path.to_string_lossy()) else { return missing() };
        let out = |w: usize, h: usize, shapes: Py| (Py::Dict(Dict(vec![("w".into(), w.into()), ("h".into(), h.into()), ("shapes".into(), shapes)])), 200);
        if old.is_file() {
            return out(img.w, img.h, Py::List(vec![]));
        }
        let (vw, vh) = draw::view_size(&self.o.draw, img.w, img.h);
        let drawn = draw::marks_from_record(&json_from_py(&Py::Dict(rec)), vw).map(draw::RecordDrawing::shown).and_then(|d| draw::scene(&self.o.draw, &d.marks, &d.labels, &d.lines, vw, vh, Some(&label_box)));
        match drawn {
            Ok(s) => out(vw, vh, py_of(&s)),
            Err(_) => missing(),
        }
    }

    pub fn image_bytes(&self, full: &str) -> Option<Vec<u8>> {
        let (path, q) = query::split(full);
        let date = q.first("date").unwrap_or("");
        let id = q.first("id").unwrap_or("");
        match path {
            "/api/records/view" => self.record_view(date, id),
            "/api/records/crops" => {
                let (rec, _, file) = self.record_file(date, id)?;
                self.record_crops_of(&rec, &file)
            }
            "/api/crops.jpg" => {
                let k = small_digits(q.first("k")?, 18)?;
                lock(&self.core).crops.get(k).map(|j| j.to_vec())
            }
            "/api/define/draft.jpg" => {
                let k = small_digits(q.first("id")?, 18)?;
                lock(&self.core).draft.as_ref().filter(|d| d.id == k).map(|d| d.jpg.to_vec())
            }
            "/api/define/photo" => {
                let face = small_digits(q.first("face")?, 2)?;
                let mut c = lock(&self.core);
                let code = q.first("product").map(str::to_string).unwrap_or_else(|| py_str(c.products.current().at("code")));
                c.refs.photo(&code, &Py::from(face))
            }
            "/api/camera.jpg" => self.camera_jpg().map(|j| j.to_vec()),
            p if p.starts_with("/api/compare/img/") => self.compare_bytes(p),
            "/ci" => {
                let f = lock(&self.core).settings.ci_file()?;
                std::fs::read(f).ok()
            }
            p if p.starts_with("/records/") => {
                let root = std::fs::canonicalize(&lock(&self.core).store.root).ok()?;
                let f = std::fs::canonicalize(root.join(&p["/records/".len()..])).ok()?;
                (f.starts_with(&root) && f != root && f.is_file()).then(|| std::fs::read(&f).ok()).flatten()
            }
            _ => None,
        }
    }

    pub fn view_now(&self) -> View {
        self.view_with(true)
    }

    fn view_with(&self, wait: bool) -> View {
        let (cam_img, cam_k, _) = self.cam.peek_at();
        let cam = cam_img.as_ref().map(|_| cam_k);
        let core = if wait { Some(lock(&self.core)) } else { try_lock(&self.core) };
        let decided = core.map(|c| {
            let live = c.settings.data.mode == "live";
            let holding = logic::holding(self.clock.mono(), c.hold_until);
            let held = c.held.clone();
            (logic::view_source(live, c.loaded, holding, held.as_ref().map(|h| h.serial), cam), held)
        });
        let mut shown = lock(&self.shown);
        let (key, held) = decided.unwrap_or_else(|| (logic::busy_view(shown.0, cam), None));
        let (key, k) = logic::next_view((shown.0, shown.1), key);
        let v = match (key, held) {
            (ViewKey::Result(_), Some(h)) => View { img: Some(h.img), k, shapes: h.shapes, mark: None },
            (ViewKey::Result(_), None) => View { k, mark: None, ..shown.2.clone() },
            (ViewKey::Camera(_), _) => {
                let mark = cam_img.as_ref().and(self.cam.drawn()).map(|gate| camera::DrawMark { k: cam_k, gate });
                View { img: cam_img, k, shapes: Arc::new(vec![]), mark }
            }
            (ViewKey::Empty, _) => View { img: None, k, shapes: Arc::new(vec![]), mark: None },
        };
        *shown = (key, k, v.clone());
        v
    }
}

fn why_key(w: face::Why) -> &'static str {
    match w {
        face::Why::Unsure => "unsure",
        face::Why::Other => "other",
        face::Why::Move => "move",
    }
}

impl Drop for Inspector {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Backend for Inspector {
    fn state(&self) -> Arc<Py> {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.state_screen())) {
            Ok(st) => st,
            Err(p) => {
                let prev = lock(&self.cache).as_ref().map(|(_, _, st)| Arc::clone(st));
                Arc::new(logic::state_with_error(prev.as_deref().unwrap_or(&Py::Null), &panic_text(p.as_ref())))
            }
        }
    }

    fn act(&self, a: &Action) -> Py {
        self.act_status(a).0
    }

    fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.image_bytes(path))).ok().flatten()
    }

    fn view(&self) -> View {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.view_with(false))).unwrap_or_else(|_| lock(&self.shown).2.clone())
    }

    fn cam_info(&self) -> Option<camera::CamInfo> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.cam.info())).ok().flatten()
    }

    fn cam_name(&self) -> Option<String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.cam.name())).ok().flatten()
    }

    fn tuning(&self) -> Option<screw_rs::tuning::TuneView> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.cam.tuner().map(|t| t.view(Instant::now())))).ok().flatten()
    }

    fn tuning_rows(&self) -> Option<screw_rs::tuning::TuneView> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.cam.tuner().map(|t| t.view_rows(Instant::now())))).ok().flatten()
    }
}

impl Inspector {
    fn state_screen(&self) -> Arc<Py> {
        let acts = self.acts.load(Ordering::SeqCst);
        if let Some((t, g, st)) = lock(&self.cache).as_ref()
            && *g == acts
            && t.elapsed() < Duration::from_millis(250)
        {
            return Arc::clone(st);
        }
        let (sys, busy) = (self.sys_now(), self.busy());
        let Some(mut c) = try_lock(&self.core) else {
            if let Some((_, _, st)) = lock(&self.cache).as_ref() {
                return Arc::clone(st);
            }
            return Arc::new(self.state_now());
        };
        let st = Arc::new(self.state_of(&mut c, sys, busy));
        drop(c);
        *lock(&self.cache) = Some((Instant::now(), acts, Arc::clone(&st)));
        st
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn too_old_only_for_live_cameras() {
        assert!(!too_old(true, None, 2.0), "사진 폴더는 오래돼도 된다");
        assert!(!too_old(false, Some(2.0), 2.0), "딱 한도까지는 된다");
        assert!(too_old(false, Some(2.01), 2.0));
        assert!(too_old(false, None, 2.0), "들어온 때를 모르면 오래된 것");
    }

    #[test]
    fn save_fail_text_like_python_oserror() {
        use store::{OsStep, WriteError};
        let os = |n: i32, step: OsStep| StoreError::Os(WriteError { step, err: std::io::Error::from_raw_os_error(n) });
        let text = |e: StoreError| save_fail_text(&e);
        assert_eq!(text(os(libc::EACCES, OsStep::Open(PathBuf::from("/r/2024-10-04")))).as_deref(), Some("기록을 저장하지 못했습니다: [Errno 13] Permission denied: '/r/2024-10-04'"));
        assert_eq!(
            text(os(libc::EISDIR, OsStep::Open(PathBuf::from("/r/2024-10-04/results.jsonl")))).as_deref(),
            Some("기록을 저장하지 못했습니다: [Errno 21] Is a directory: '/r/2024-10-04/results.jsonl'")
        );
        assert_eq!(text(os(libc::ENOSPC, OsStep::Write)).as_deref(), Some("기록을 저장하지 못했습니다: [Errno 28] No space left on device"));
        assert_eq!(text(StoreError::Io(std::io::Error::from_raw_os_error(libc::EACCES))).as_deref(), Some("기록을 저장하지 못했습니다: [Errno 13] Permission denied"));
        assert_eq!(text(StoreError::PhotoLeft(std::io::Error::other("같은 이름"))).as_deref(), Some("기록을 저장하지 못했습니다: 같은 이름"));
        assert_eq!(text(StoreError::Value("값".into())), None);
        assert_eq!(text(StoreError::NoSize("크기".into())), None);
    }

    #[test]
    fn hms_and_os_text() {
        let t = DateTime::new(2024, 10, 3, 9, 5, 7, 1).unwrap();
        assert_eq!(hms(t), "09:05:07");
        assert_eq!(day_of(t), "2024-10-03");
        assert_eq!(os_text(&std::io::Error::from_raw_os_error(28)), "[Errno 28] No space left on device");
        assert_eq!(os_text(&std::io::Error::other("x")), "x");
    }

    #[test]
    fn why_keys_match_draw_texts() {
        for w in [face::Why::Unsure, face::Why::Other, face::Why::Move] {
            assert_eq!(draw::face_why(why_key(w)), Some(w.text()));
        }
    }

    #[test]
    fn photo_jpg_reuses_only_a_matching_encode() {
        let img = Image { w: 4, h: 2, bgr: vec![90; 24] };
        let marker = Ok((vec![1, 2, 3], [4, 2]));
        let p = Photo { img: &img, pre: Some(((1920, 90), marker.clone())) };
        assert_eq!(photo_jpg(&p, 1920, 90), marker, "같은 긴 변, 품질이면 미리 만든 것");
        let fresh = photo_jpg(&p, 1920, 80).unwrap();
        assert_eq!((&fresh.0[..2], fresh.1), (&[0xff, 0xd8][..], [4, 2]), "품질이 바뀌었으면 새로 만든다");
        assert_eq!(photo_jpg(&p, 2, 90).unwrap().1, [2, 1], "긴 변이 바뀌었으면 새로 만든다");
        let none = Photo { img: &img, pre: None };
        assert_eq!(photo_jpg(&none, 1920, 90).unwrap().1, [4, 2], "미리 만든 것이 없으면 만든다");
    }

    struct Shared(Arc<HandFrames>);
    impl Frames for Shared {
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
    }

    fn test_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("screw_rs_shell_{name}_{}", std::process::id()))
    }

    fn bare(name: &str) -> (Arc<Inspector>, Arc<HandFrames>, PathBuf) {
        let base = test_dir(name);
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("records")).unwrap();
        let sf = SettingsFile::open(&base.join("settings.json"), &base).unwrap();
        let frames = Arc::new(HandFrames::new(true));
        let ins = Arc::new(Inspector::new(sf, Box::new(Shared(Arc::clone(&frames))), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() }));
        let t0 = Instant::now();
        while Arc::strong_count(&ins.core) > 1 {
            assert!(t0.elapsed() < Duration::from_secs(30), "face-warm 이 끝나지 않는다");
            std::thread::sleep(Duration::from_millis(1));
        }
        (ins, frames, base)
    }

    #[test]
    fn first_view_while_core_is_held_shows_the_picture_next_time() {
        let (ins, frames, base) = bare("first_view");
        frames.put(tiny(1), "a");
        let held = lock(&ins.core);
        assert!(Backend::view(&*ins).img.is_none());
        drop(held);
        assert!(Backend::view(&*ins).img.is_some());
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    struct Flaky {
        ok: Mutex<Vec<bool>>,
        loss: Mutex<Vec<Option<camera::Loss>>>,
    }
    impl Frames for Flaky {
        fn latest_at(&self, _: u64) -> (Option<Arc<Image>>, u64, Option<Instant>) {
            (None, 0, None)
        }
        fn peek_at(&self) -> (Option<Arc<Image>>, u64, Option<Instant>) {
            (None, 0, None)
        }
        fn status(&self) -> String {
            String::new()
        }
        fn ok(&self) -> bool {
            lock(&self.ok).remove(0)
        }
        fn still(&self) -> bool {
            false
        }
        fn loss(&self) -> Option<camera::Loss> {
            lock(&self.loss).remove(0)
        }
    }

    #[test]
    fn camera_ok_and_loss_never_disagree() {
        let l = camera::Loss { step: camera::LossStep::Check, down_ms: 1, dark_ms: 2, requests: 0, start: false, revive: true, k: 3 };
        let read = |loss: Vec<Option<camera::Loss>>, ok| camera_now(&Flaky { ok: Mutex::new(vec![ok]), loss: Mutex::new(loss) });
        assert_eq!(read(vec![Some(l)], false), (false, Some(l)));
        assert_eq!(read(vec![None], true), (true, None));
        assert_eq!(read(vec![Some(l)], true), (true, None), "읽는 사이에 화면이 왔다");
        assert_eq!(read(vec![None, Some(l)], false), (false, Some(l)), "읽는 사이에 끊겼다");
        assert_eq!(read(vec![None, None], false), (false, None), "사진 폴더: 끊김이 아니다");
    }

    #[test]
    fn state_reply_carries_the_loss() {
        let (ins, _frames, base) = bare("loss_state");
        let st = ins.state_now();
        assert_eq!(st.at("camera_ok"), &Py::Bool(false));
        assert!(!st.as_dict().unwrap().contains("camera_loss"));
        drop(ins);
        let l = camera::Loss { step: camera::LossStep::Picture, down_ms: 21_000, dark_ms: 24_000, requests: 1, start: false, revive: true, k: 9 };
        let cam = Flaky { ok: Mutex::new(vec![false; 50]), loss: Mutex::new(vec![Some(l); 50]) };
        let sf = SettingsFile::open(&base.join("settings.json"), &base).unwrap();
        let ins = Inspector::new(sf, Box::new(cam), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() });
        let st = ins.state_now();
        assert_eq!((st.at("camera_loss").at("step"), st.at("camera_loss").at("k")), (&Py::from("picture"), &Py::Int(9)));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    fn tiny(v: u8) -> Image {
        Image { w: 2, h: 2, bgr: vec![v; 12] }
    }

    struct Tunable(Arc<HandFrames>, Arc<screw_rs::tuning::Tuner>);
    impl Frames for Tunable {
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
        fn tuner(&self) -> Option<Arc<screw_rs::tuning::Tuner>> {
            Some(Arc::clone(&self.1))
        }
    }

    #[test]
    fn captures_and_tuning_requests_are_refused_while_the_auto_search_runs() {
        use screw_rs::tuning_search as ts;
        let base = test_dir("search");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("records")).unwrap();
        let sf = SettingsFile::open(&base.join("settings.json"), &base).unwrap();
        let frames = Arc::new(HandFrames::new(true));
        let tuner = Arc::new(screw_rs::tuning::Tuner::default());
        let ins = Inspector::new(sf, Box::new(Tunable(Arc::clone(&frames), Arc::clone(&tuner))), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() });
        frames.put(tiny(1), "a");
        let ask = |path: &str, body: &str| ins.act_status(&Action::new(path, store::loads(body).unwrap()));
        assert!(tuner.search_begin());
        assert_eq!(ask("/api/capture", "{}"), (err(ts::BUSY_TEXT), 200), "사진 찍기는 까닭을 말하고 거절한다");
        assert_eq!(ask("/api/define/draft/camera", "{}"), (err(ts::BUSY_TEXT), 409));
        assert!(!ins.busy(), "거절한 뒤 검사 중을 놓았다");
        for path in ["/api/tuning/set", "/api/tuning/save", "/api/tuning/test", "/api/tuning/revert", "/api/tuning/search/start", "/api/tuning/search/plan", "/api/tuning/search/apply"] {
            assert_eq!(ask(path, r#"{"key": "Gamma", "value": 1.0}"#), (err(ts::RUNNING_TEXT), 409), "{path}");
        }
        assert_eq!(ask("/api/tuning/files", "{}").1, 200, "파일 목록은 받는다");
        assert_eq!(ask("/api/tuning/search/cancel", "{}").1, 200);
        assert!(tuner.search_cancelled());
        let mut k = u64::MAX;
        assert_eq!(ins.step(&mut k), REST_PREVIEW);
        tuner.search_end();
        let (reply, _) = ask("/api/capture", "{}");
        assert_ne!(reply, err(ts::BUSY_TEXT), "끝난 뒤에는 자동 찾기 때문에 거절하지 않는다");
        assert_eq!(ask("/api/tuning/search/start", "{}"), (err(logic::NO_MODEL_TEXT), 503));
        assert!(!tuner.searching());
        assert_eq!(ask("/api/tuning/search/apply", r#"{"row": 0}"#), (err("자동 찾기 결과가 없습니다"), 400));
    }

    #[test]
    fn hold_busy_is_one_at_a_time_and_ends_on_drop() {
        let (ins, _frames, base) = bare("hold");
        assert!(!ins.busy());
        let held = ins.hold_busy();
        assert!(held.is_some() && ins.busy());
        assert!(ins.hold_busy().is_none(), "쥐고 있는 동안 또 쥘 수 없다");
        assert!(ins.busy(), "실패한 두 번째가 첫 번째를 풀면 안 된다");
        assert_eq!(ins.state_now().at("busy"), &Py::Bool(true));
        drop(held);
        assert!(!ins.busy());
        assert_eq!(ins.state_now().at("busy"), &Py::Bool(false));
        assert!(ins.hold_busy().is_some(), "놓은 뒤에는 다시 쥔다");
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn requests_while_busy_get_python_status_and_text() {
        let (ins, frames, base) = bare("busy");
        frames.put(tiny(1), "a");
        let ask = |path: &str, body: &str| ins.act_status(&Action::new(path, store::loads(body).unwrap()));
        let held = ins.hold_busy();
        assert_eq!(ask("/api/capture", "{}"), (err("검사 중입니다"), 200));
        for (path, body) in [
            ("/api/define/draft/camera", "{}"),
            ("/api/define/save", r#"{"face": 99}"#),
            ("/api/define/count", r#"{"face": "x"}"#),
            ("/api/define/clear", r#"{"product": "NOPE", "face": 1}"#),
            ("/api/products/delete", r#"{"code": "NOPE"}"#),
            ("/api/face", r#"{"face": 9}"#),
            ("/api/face", r#"{"release": true}"#),
            ("/api/unit/new", "{}"),
        ] {
            assert_eq!(ask(path, body), (err(logic::BUSY_TEXT), 409), "{path} {body}");
        }
        for (path, body) in [("/api/mode", r#"{"mode": "live"}"#), ("/api/release", "{}"), ("/api/settings", r#"{"conf": 0.2}"#), ("/api/records/days", "{}")] {
            assert_eq!(ask(path, body).1, 200, "{path} 는 검사 중에도 받는다");
        }
        drop(held);
        assert_eq!(ask("/api/unit/new", "{}").1, 200);
        assert_eq!(ask("/api/face", r#"{"face": 9}"#).1, 400);
        let (reply, code) = ask("/api/capture", "{}");
        assert_eq!(code, 200);
        assert_ne!(reply, err("검사 중입니다"));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn step_tells_how_long_to_rest() {
        let (ins, frames, base) = bare("step");
        let mut k = u64::MAX;
        assert_eq!((ins.step(&mut k), k), (REST_NO_FRAME, u64::MAX), "화면이 없다");
        frames.put(tiny(1), "a");
        assert_eq!((ins.step(&mut k), k), (REST_PREVIEW, 1), "사진 찍기 모드");
        assert_eq!((ins.step(&mut k), k), (REST_NO_FRAME, 1), "같은 화면을 또 보지 않는다");
        assert_eq!(ins.act_status(&Action::new("/api/mode", store::loads(r#"{"mode": "live"}"#).unwrap())).1, 200);
        frames.put(tiny(2), "b");
        assert_eq!((ins.step(&mut k), k), (REST_PREVIEW, 2), "실시간이어도 모델이 없으면 검사하지 않는다");
        let st = ins.state_now();
        assert_eq!((st.at("result"), st.at("error")), (&Py::Null, &Py::from("")));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn panic_text_of_any_payload() {
        let text = |f: fn()| panic_text(std::panic::catch_unwind(f).unwrap_err().as_ref());
        assert_eq!(text(|| panic!("글")), "글");
        assert_eq!(text(|| panic!("{} 번", 3)), "3 번");
        assert_eq!(text(|| std::panic::panic_any(7)), "알 수 없는 오류");
    }

    struct Bomb(Arc<std::sync::atomic::AtomicU8>, Arc<HandFrames>);
    const LATEST: u8 = 1;
    const PEEK: u8 = 2;
    const STATUS: u8 = 3;

    impl Bomb {
        fn maybe(&self, at: u8) {
            if self.0.compare_exchange(at, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                panic!("시험용 panic");
            }
        }
    }

    impl Frames for Bomb {
        fn latest_at(&self, k: u64) -> (Option<Arc<Image>>, u64, Option<Instant>) {
            self.maybe(LATEST);
            self.1.latest_at(k)
        }
        fn peek_at(&self) -> (Option<Arc<Image>>, u64, Option<Instant>) {
            self.maybe(PEEK);
            self.1.peek_at()
        }
        fn status(&self) -> String {
            self.maybe(STATUS);
            self.1.status()
        }
        fn ok(&self) -> bool {
            self.1.ok()
        }
        fn still(&self) -> bool {
            self.1.still()
        }
    }

    fn bombed(name: &str) -> (Inspector, Arc<HandFrames>, Arc<std::sync::atomic::AtomicU8>, PathBuf) {
        let base = test_dir(name);
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("records")).unwrap();
        let sf = SettingsFile::open(&base.join("settings.json"), &base).unwrap();
        let frames = Arc::new(HandFrames::new(true));
        let arm = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let cam = Bomb(Arc::clone(&arm), Arc::clone(&frames));
        let ins = Inspector::new(sf, Box::new(cam), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() });
        let t0 = Instant::now();
        while Arc::strong_count(&ins.core) > 1 {
            assert!(t0.elapsed() < Duration::from_secs(30), "face-warm 이 끝나지 않는다");
            std::thread::sleep(Duration::from_millis(1));
        }
        (ins, frames, arm, base)
    }

    #[test]
    fn a_panic_inside_one_step_does_not_end_the_loop() {
        let (ins, frames, arm, base) = bombed("bomb");
        frames.put(tiny(1), "a");
        arm.store(LATEST, Ordering::SeqCst);
        let mut k = u64::MAX;
        assert_eq!(ins.step_guarded(&mut k), REST_ERROR);
        assert_eq!(ins.state_now().at("error"), &Py::from("검사 오류: 시험용 panic"));
        assert_eq!((ins.step_guarded(&mut k), k), (REST_PREVIEW, 1), "다음 바퀴는 돈다");
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_panic_inside_a_request_still_answers() {
        let (ins, frames, arm, base) = bombed("actbomb");
        frames.put(tiny(1), "a");
        let ask = |path: &str| ins.act_status(&Action::new(path, store::loads("{}").unwrap()));
        arm.store(LATEST, Ordering::SeqCst);
        assert_eq!(ask("/api/capture"), (err("검사 오류: 시험용 panic"), 200));
        assert!(!ins.busy(), "검사 중이 풀려 있다");
        let st = ins.state_now();
        assert_eq!((st.at("error"), st.at("busy")), (&Py::from("검사 오류: 시험용 panic"), &Py::Bool(false)), "검사 탭의 오류 글에도 남는다");
        assert_eq!(ask("/api/capture"), (err(logic::NO_MODEL_TEXT), 200), "다음 사진 찍기는 평소 답 (이 시험에는 모델이 없다)");
        lock(&ins.core).error = String::new();
        arm.store(PEEK, Ordering::SeqCst);
        assert_eq!(ask("/api/define/draft/camera"), (err(logic::DRAFT_FAIL_TEXT), 500));
        assert!(!ins.busy());
        assert_eq!(ins.state_now().at("error"), &Py::from(""));
        assert_eq!(ask("/api/define/draft/camera"), (err(logic::NO_MODEL_TEXT), 503));
        arm.store(STATUS, Ordering::SeqCst);
        assert_eq!(ask("/api/state"), (err("요청을 처리하지 못했습니다: 시험용 panic"), 500));
        assert_eq!(ask("/api/state").1, 200, "잠금을 쥔 채 터졌어도 다음 요청은 답한다");
        assert_eq!(ask("/api/release"), (ok_with(vec![]), 200));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_panic_inside_screen_calls_keeps_the_window() {
        let (ins, frames, arm, base) = bombed("screenbomb");
        frames.put(tiny(1), "a");
        let before = Backend::view(&ins);
        assert!(before.img.is_some());
        lock(&ins.core).error = String::new();
        ins.acts.fetch_add(1, Ordering::SeqCst);
        arm.store(STATUS, Ordering::SeqCst);
        let st = Backend::state(&ins);
        assert_eq!((st.at("error"), st.at("mode")), (&Py::from("검사 오류: 시험용 panic"), &Py::from("capture")));
        assert_eq!(Backend::state(&ins).at("error"), &Py::from(""), "다음 state() 는 평소대로");
        frames.put(tiny(2), "b");
        arm.store(PEEK, Ordering::SeqCst);
        let v = Backend::view(&ins);
        assert_eq!((v.k, v.img.as_ref().map(|i| i.bgr[0])), (before.k, Some(1)));
        assert_eq!(Backend::view(&ins).img.map(|i| i.bgr[0]), Some(2), "다음 view() 는 새 화면");
        arm.store(PEEK, Ordering::SeqCst);
        assert_eq!(Backend::bytes(&ins, "/api/camera.jpg"), None);
        assert!(Backend::bytes(&ins, "/api/camera.jpg").is_some_and(|b| b.starts_with(&[0xff, 0xd8])), "다음 bytes() 는 그림");
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    fn held(v: u8) -> Held {
        Held { serial: 1, img: Arc::new(tiny(v)), shapes: Arc::new(vec![]) }
    }

    #[test]
    fn after_release_keeps_the_result_only_while_it_is_still_shown() {
        assert!(after_release(Some(held(9)), false).is_none(), "카메라로 돌아가면 내린다");
        assert!(after_release(Some(held(9)), true).is_some(), "실시간에서는 다음 결과까지 둔다");
        assert!(after_release(None, true).is_none());
    }

    fn pane(ins: &Inspector) -> Option<u8> {
        ins.view_now().img.map(|i| i.bgr[0])
    }

    fn with_held_result(ins: &Inspector, loaded: bool) {
        let mut c = lock(&ins.core);
        c.loaded = loaded;
        c.held = Some(held(9));
        c.hold_until = ins.clock.mono() + 3600.0;
    }

    #[test]
    fn a_released_result_does_not_come_back_in_live_mode() {
        let (ins, frames, base) = bare("back");
        let ask = |path: &str, body: &str| ins.act_status(&Action::new(path, store::loads(body).unwrap())).1;
        const LIVE: &str = r#"{"mode": "live"}"#;
        const CAPTURE: &str = r#"{"mode": "capture"}"#;
        frames.put(tiny(1), "a");
        for path in ["/api/release", "/api/unit/new"] {
            with_held_result(&ins, true);
            assert_eq!(pane(&ins), Some(9), "고정한 결과");
            assert_eq!(ask(path, "{}"), 200);
            assert_eq!(pane(&ins), Some(1), "{path}: 놓으면 카메라");
            assert_eq!(ask("/api/mode", LIVE), 200);
            assert_eq!(pane(&ins), Some(1), "{path}: 실시간으로 바꿔도 옛 결과가 돌아오지 않는다");
            assert_eq!(ask("/api/mode", CAPTURE), 200);
        }
        with_held_result(&ins, true);
        assert_eq!(ask("/api/mode", LIVE), 200);
        assert_eq!(pane(&ins), Some(9));
        assert_eq!(ask("/api/release", "{}"), 200);
        assert_eq!(pane(&ins), Some(9));
        assert_eq!(ask("/api/mode", CAPTURE), 200);
        assert_eq!(pane(&ins), Some(1));
        assert_eq!(ask("/api/mode", LIVE), 200);
        assert_eq!(pane(&ins), Some(1));
        with_held_result(&ins, false);
        assert_eq!(pane(&ins), Some(9), "고정 중에는 보인다");
        assert_eq!(ask("/api/release", "{}"), 200);
        assert_eq!(pane(&ins), Some(1));
        lock(&ins.core).loaded = true;
        assert_eq!(pane(&ins), Some(1));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn cancel_capture_deletes_only_the_held_record_and_returns_to_the_camera() {
        let (ins, frames, base) = bare("cancel");
        frames.put(tiny(1), "a");
        let ask = |id: &str| ins.act_status(&Action::new("/api/capture/cancel", store::loads(&format!(r#"{{"id": "{id}"}}"#)).unwrap()));
        let records = |r: &Py| r.as_dict().and_then(|d| d.at("records").finite_num());
        let now = ins.clock.now();
        let day = day_of(now);
        let save = |sec: i64| {
            let res: Dict = store::loads(r#"{"time": "10:00:00", "ms": 1, "found": 0, "expected": 0, "read": 0, "screws": [], "score": 0, "product": "PART-01"}"#).unwrap().as_dict().unwrap().clone();
            let (line, _) = lock(&ins.core).store.save(&res, None, &SaveOpts::default(), now.add_micros(sec * 1_000_000)).unwrap();
            line.at("id").as_str().unwrap().to_string()
        };
        let (first, second) = (save(0), save(1));
        let count = || lock(&ins.core).store.count(&day);
        let hold = |id: &str| {
            with_held_result(&ins, true);
            lock(&ins.core).result = Some(store::loads(&format!(r#"{{"id": "{id}"}}"#)).unwrap().as_dict().unwrap().clone());
        };
        assert_eq!(count(), 2);
        hold(&second);
        let (r, code) = ask(&first);
        assert_eq!((records(&r), code, count(), pane(&ins)), (Some(0.0), 200, 2, Some(9)));
        let (r, code) = ask(&second);
        assert_eq!((records(&r), code, count(), pane(&ins)), (Some(1.0), 200, 1, Some(1)));
        lock(&ins.core).result = Some(store::loads(&format!(r#"{{"id": "{first}"}}"#)).unwrap().as_dict().unwrap().clone());
        assert_eq!((records(&ask(&first).0), count()), (Some(0.0), 1));
        hold(&first);
        assert_eq!(ins.act_status(&Action::new("/api/mode", store::loads(r#"{"mode": "live"}"#).unwrap())).1, 200);
        lock(&ins.core).hold_until = ins.clock.mono() + 3600.0;
        assert_eq!((records(&ask(&first).0), count()), (Some(0.0), 1));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn capture_pick_takes_only_an_offered_face_of_the_held_photo() {
        let (ins, _frames, base) = bare("pick");
        let pick = |face: &str| ins.act_status(&Action::new("/api/capture/pick", store::loads(&format!(r#"{{"face": {face}}}"#)).unwrap()));
        let now = {
            let mut c = lock(&ins.core);
            let (code, n, _) = ins.now_face(&mut c);
            (code, n)
        };
        assert_eq!(pick("3"), (err(logic::NO_ASKED_TEXT), 200));
        lock(&ins.core).asked = Some(Asked { img: Arc::new(tiny(1)), file: None, choices: vec![3, 5], product: now.clone() });
        for bad in ["4", "\"3\"", "3.0", "null", "true", "-3"] {
            assert_eq!(pick(bad), (err(logic::NO_PICK_TEXT), 200), "{bad}");
            assert!(lock(&ins.core).asked.is_some(), "{bad}: 사진은 그대로");
        }
        let (r, code) = pick("5");
        assert_eq!(code, 200);
        assert!(r.at("error").truthy() && r.at("ask_face").is_null(), "{}", store::dumps(&r));
        assert!(lock(&ins.core).asked.is_none());
        assert_eq!(pick("5"), (err(logic::NO_ASKED_TEXT), 200), "같은 사진을 두 번 기록하지 않는다");
        lock(&ins.core).asked = Some(Asked { img: Arc::new(tiny(1)), file: None, choices: vec![], product: now.clone() });
        assert_eq!(pick("3"), (err(logic::NO_PICK_TEXT), 200));
        lock(&ins.core).asked = Some(Asked { img: Arc::new(tiny(1)), file: None, choices: vec![3, 5], product: (now.0.clone(), now.1 + 1) });
        assert_eq!(pick("3"), (err(logic::NO_ASKED_TEXT), 200));
        assert!(lock(&ins.core).asked.is_none(), "바뀐 부품의 사진은 버린다");
        let (product, n) = {
            let mut c = lock(&ins.core);
            let (code, n, _) = ins.now_face(&mut c);
            (code, n)
        };
        let text = format!(r#"{{"time": "10:00:00", "ms": 1, "found": 2, "expected": 2, "read": 0, "screws": [], "score": 50, "product": "{product}", "faces": {n}, "face": 3, "face_by": "picked", "face_sure": false, "face_best": null}}"#);
        let mut res: Dict = store::loads(&text).unwrap().as_dict().unwrap().clone();
        assert_eq!(logic::ask_face(&res), None);
        let img = tiny(1);
        let photo = ins.photo_for(&img);
        {
            let mut c = lock(&ins.core);
            assert_eq!(ins.record(&mut c, &mut res, &photo), Ok(true));
        }
        let day = day_of(ins.clock.now());
        let items = lock(&ins.core).store.items(&day);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].at("face"), items[0].at("face_by")), (&Py::from(3i64), &Py::from("picked")));
        if n >= 3 {
            let c = lock(&ins.core);
            assert!(c.unit.faces[2].as_ref().is_some_and(|f| f.at("id") == items[0].at("id")), "3면을 차지한다");
            assert_eq!(c.unit.face, 3, "찍은 면에 있는다 (면 자동 고르기의 기록과 같다)");
        }
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn capture_pick_of_another_face_on_a_finished_product_starts_a_new_one() {
        let (ins, _frames, base) = bare("pickfin");
        let (product, n) = {
            let mut c = lock(&ins.core);
            let (code, n, _) = ins.now_face(&mut c);
            (code, n)
        };
        assert!(n >= 5, "면이 5개는 있는 부품으로 시험한다 (지금 {n})");
        let img = tiny(1);
        let shoot = |face: i64, by: &str| -> Dict {
            std::thread::sleep(Duration::from_millis(5));
            let photo = ins.photo_for(&img);
            let mut c = lock(&ins.core);
            let text = format!(r#"{{"time": "10:00:00", "ms": 1, "found": 0, "expected": 0, "read": 0, "screws": [], "score": 0, "product": "{product}", "faces": {n}, "face": {face}, "face_by": "{by}"}}"#);
            let mut res: Dict = store::loads(&text).unwrap().as_dict().unwrap().clone();
            assert_eq!(ins.record(&mut c, &mut res, &photo), Ok(true));
            res
        };
        for k in 1..=n {
            shoot(k, "auto");
        }
        let (old_id, old_face5) = {
            let c = lock(&ins.core);
            assert!(c.unit.fresh, "모든 면이 찼다: 끝남");
            (c.unit.id.clone().unwrap(), c.unit.faces[4].as_ref().unwrap().at("id").clone())
        };
        let choose3 = || {
            let mut c = lock(&ins.core);
            c.unit = c.unit.select(&Py::from(3i64)).unwrap();
            c.asked = Some(Asked { img: Arc::new(tiny(1)), file: None, choices: vec![3, 5], product: (product.clone(), n) });
        };
        let pick = |face: &str| ins.act_status(&Action::new("/api/capture/pick", store::loads(&format!(r#"{{"face": {face}}}"#)).unwrap()));
        choose3();
        assert_eq!(pick("3").1, 200);
        assert!(lock(&ins.core).unit.chosen, "고른 면 그대로를 누르면 고른 면을 풀지 않는다");
        choose3();
        assert_eq!(pick("5").1, 200);
        {
            let c = lock(&ins.core);
            assert!(!c.unit.chosen && c.unit.fresh, "고른 면을 풀고 끝남으로");
        }
        let rec = shoot(5, logic::PICKED);
        assert_ne!(rec.at("unit"), &Py::from(old_id.as_str()), "새 부품");
        let day = day_of(ins.clock.now());
        let items = lock(&ins.core).store.items(&day);
        let old5: Vec<&Dict> = items.iter().filter(|r| r.at("id") == &old_face5).collect();
        assert_eq!(old5.len(), 1);
        assert_eq!(old5[0].at("unit"), &Py::from(old_id.as_str()), "끝난 부품의 5면 기록은 그 부품에 그대로");
        assert_eq!(items.iter().filter(|r| r.at("unit") == &Py::from(old_id.as_str())).count(), n as usize, "끝난 부품에 더해진 기록이 없다");
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn recorded_face_stays_and_delete_face_clears_every_record_of_it() {
        let (ins, frames, base) = bare("delface");
        frames.put(tiny(1), "a");
        let img = tiny(1);
        let (product, n) = {
            let mut c = lock(&ins.core);
            let (code, n, _) = ins.now_face(&mut c);
            (code, n)
        };
        assert!(n >= 3, "면이 3개는 있는 부품으로 시험한다 (지금 {n})");
        let shoot = |face: i64, by: &str| -> String {
            std::thread::sleep(Duration::from_millis(5));
            let photo = ins.photo_for(&img);
            let mut c = lock(&ins.core);
            let text = format!(r#"{{"time": "10:00:00", "ms": 1, "found": 0, "expected": 0, "read": 0, "screws": [], "score": 0, "product": "{product}", "faces": {n}, "face": {face}, "face_by": {by}}}"#);
            let mut res: Dict = store::loads(&text).unwrap().as_dict().unwrap().clone();
            assert_eq!(ins.record(&mut c, &mut res, &photo), Ok(true));
            res.at("id").as_str().unwrap().to_string()
        };
        let at = || {
            let c = lock(&ins.core);
            (c.unit.face, c.unit.fresh, c.unit.faces.iter().map(Option::is_some).collect::<Vec<_>>())
        };
        let day = day_of(ins.clock.now());
        let count = || lock(&ins.core).store.count(&day);
        let del = |id: &str| ins.act_status(&Action::new("/api/face/delete", store::loads(&format!(r#"{{"id": "{id}"}}"#)).unwrap()));
        let records = |r: &Py| r.as_dict().and_then(|d| d.at("records").finite_num());
        let a = shoot(3, r#""auto""#);
        assert_eq!((at().0, at().1), (3, false));
        let b = shoot(3, r#""chosen""#);
        assert_eq!((at().0, at().1), (3, false));
        let other = shoot(1, r#""auto""#);
        assert_eq!((at().0, at().1, count()), (1, false, 3));
        assert_eq!((records(&del(&a).0), count()), (Some(0.0), 3));
        assert_eq!((records(&del("20200101-000000_X").0), count()), (Some(0.0), 3));
        let (r, code) = del(&b);
        assert_eq!((records(&r), code, count()), (Some(2.0), 200, 1));
        let (face, fresh, full) = at();
        assert_eq!((face, fresh, full[0], full[2]), (1, false, true, false));
        with_held_result(&ins, true);
        lock(&ins.core).result = Some(store::loads(&format!(r#"{{"id": "{other}"}}"#)).unwrap().as_dict().unwrap().clone());
        assert_eq!((records(&del(&other).0), count(), pane(&ins)), (Some(1.0), 0, Some(1)));
        assert!(lock(&ins.core).unit.id.is_none());
        shoot(1, "null");
        assert_eq!(at().0, 2);
        assert_eq!(ins.act_status(&Action::bare("/api/capture/as")), (err(logic::NO_ASKED_TEXT), 200));
        let clear = || ins.act_status(&Action::bare("/api/unit/clear"));
        shoot(2, r#""auto""#);
        shoot(2, r#""auto""#);
        shoot(4, r#""auto""#);
        assert_eq!(count(), 4);
        let (r, code) = clear();
        assert_eq!((records(&r), code, count()), (Some(4.0), 200, 0));
        assert!(at().2.iter().all(|full| !full), "모든 면이 빈다");
        assert_eq!((at().0, at().1), (1, false), "새 부품처럼 1면부터");
        assert!(lock(&ins.core).unit.id.is_none());
        assert_eq!((records(&clear().0), count()), (Some(0.0), 0));
        let held = ins.hold_busy();
        assert_eq!(del(&b), (err(logic::BUSY_TEXT), 409));
        assert_eq!(clear(), (err(logic::BUSY_TEXT), 409));
        drop(held);
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_preview_frame_does_not_drop_a_held_result() {
        let (ins, frames, base) = bare("heldstep");
        frames.put(tiny(1), "a");
        with_held_result(&ins, true);
        let mut k = u64::MAX;
        assert_eq!(ins.step(&mut k), REST_PREVIEW);
        assert_eq!(pane(&ins), Some(9));
        lock(&ins.core).hold_until = ins.clock.mono() - 1.0;
        frames.put(tiny(2), "b");
        assert_eq!(ins.step(&mut k), REST_PREVIEW);
        assert_eq!(pane(&ins), Some(2));
        assert_eq!(ins.act_status(&Action::new("/api/mode", store::loads(r#"{"mode": "live"}"#).unwrap())).1, 200);
        assert_eq!(pane(&ins), Some(2));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn camera_picture_does_not_wait_for_core() {
        let (ins, frames, base) = bare("camjpg");
        frames.put(tiny(1), "a");
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let ins = Arc::clone(&ins);
            std::thread::spawn(move || {
                let _c = lock(&ins.core);
                held_tx.send(()).unwrap();
                let _ = go_rx.recv_timeout(Duration::from_secs(10));
            })
        };
        held_rx.recv().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let ins = Arc::clone(&ins);
            std::thread::spawn(move || {
                let a = Backend::bytes(&*ins, "/api/camera.jpg");
                let b = Backend::bytes(&*ins, "/api/camera.jpg");
                let _ = tx.send((a, b));
            });
        }
        let got = rx.recv_timeout(Duration::from_secs(3));
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        let (a, b) = got.expect("카메라 보기가 core 를 기다리며 멈췄다");
        assert!(a.as_ref().is_some_and(|j| j.starts_with(&[0xff, 0xd8])), "JPEG");
        assert_eq!(a, b, "같은 화면이면 만들어 둔 것");
        frames.put(Image { w: 2, h: 2, bgr: vec![250; 12] }, "b");
        assert_ne!(Backend::bytes(&*ins, "/api/camera.jpg"), a);
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn stop_waits_for_the_thread_and_start_is_once() {
        let (ins, frames, base) = bare("stop");
        ins.stop();
        assert!(lock(&ins.thread).is_none());
        let (ins, frames2, base2) = {
            drop((ins, frames));
            std::fs::remove_dir_all(&base).unwrap();
            bare("stop2")
        };
        ins.start();
        let id = lock(&ins.thread).as_ref().map(|h| h.thread().id());
        assert!(id.is_some(), "스레드가 떴다");
        ins.start();
        assert_eq!(lock(&ins.thread).as_ref().map(|h| h.thread().id()), id, "돌고 있으면 또 띄우지 않는다");
        frames2.put(tiny(1), "a");
        let t = Instant::now();
        ins.stop();
        assert!(lock(&ins.thread).is_none(), "끝난 스레드는 들고 있지 않는다");
        assert_eq!(Arc::strong_count(&ins), 1, "스레드가 끝났으니 다른 주인이 없다");
        assert!(t.elapsed() < Duration::from_secs(2), "한 바퀴(쉬는 시간까지)보다 오래 기다리지 않는다");
        ins.stop();
        ins.start();
        assert!(lock(&ins.thread).is_none(), "stop 뒤에는 띄우지 않는다");
        assert_eq!(ins.load_model(None), STOPPED_TEXT, "stop 뒤에는 모델도 올리지 않는다");
        let body = store::loads(r#"{"kind": "current", "models": ["a.rknn"], "repeat": 1}"#).unwrap();
        let (reply, code) = ins.act_status(&Action::new("/api/compare", body));
        assert_eq!((reply.at("error").as_str(), code), (Some(STOPPED_TEXT), 400));
        let (st, code) = ins.act_status(&Action::new("/api/compare", Py::Null));
        assert_eq!((st.at("job"), st.at("busy"), code), (&Py::Null, &Py::Bool(false), 200));
        assert!(ins.stop(), "도는 비교가 없으면 다 끝났다고 돌려준다");
        assert_eq!(Arc::strong_count(&ins), 1);
        drop(ins);
        std::fs::remove_dir_all(&base2).unwrap();
    }

    #[test]
    fn debug_choices_survive_a_restart_and_leave_settings_alone() {
        let (ins, frames, base) = bare("debugui");
        let ask = |ins: &Inspector, body: Py| ins.act_status(&Action::new("/api/compare/ui", body));
        let settings = std::fs::read(base.join("settings.json")).unwrap();
        assert_eq!(ask(&ins, Py::Null), (store::loads(r#"{"models": null, "repeat": 3}"#).unwrap(), 200), "처음에는 고른 적 없음");
        assert!(!base.join("debug_ui.json").exists(), "읽기만 해서는 파일을 만들지 않는다");
        assert_eq!(ask(&ins, store::loads(r#"{"models": ["b.rknn", "없는 모델.rknn"]}"#).unwrap()), (store::loads(r#"{"ok": true}"#).unwrap(), 200));
        assert_eq!(ask(&ins, store::loads(r#"{"repeat": 10}"#).unwrap()), (store::loads(r#"{"ok": true}"#).unwrap(), 200));
        assert_eq!(ask(&ins, store::loads(r#"{"repeat": 7}"#).unwrap()), (store::loads(r#"{"ok": false}"#).unwrap(), 200), "고르기 칸에 없는 값은 쓰지 않는다");
        assert_eq!(std::fs::read_to_string(base.join("debug_ui.json")).unwrap(), r#"{"cmp.models": ["b.rknn", "없는 모델.rknn"], "cmp.repeat": "10"}"#);
        ins.stop();
        drop((ins, frames));
        let sf = SettingsFile::open(&base.join("settings.json"), &base).unwrap();
        let frames = Arc::new(HandFrames::new(true));
        let ins = Inspector::new(sf, Box::new(Shared(Arc::clone(&frames))), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() });
        assert_eq!(ask(&ins, Py::Null), (store::loads(r#"{"models": ["b.rknn", "없는 모델.rknn"], "repeat": 10}"#).unwrap(), 200));
        assert_eq!(std::fs::read(base.join("settings.json")).unwrap(), settings, "설정 파일은 한 글자도 바뀌지 않았다");
        std::fs::write(base.join("debug_ui.json"), "{깨진").unwrap();
        assert_eq!(ask(&ins, Py::Null).0, store::loads(r#"{"models": null, "repeat": 3}"#).unwrap());
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn step_without_inspection_resets_auto_save() {
        let (ins, frames, base) = bare("auto");
        let p = store::AutoParams::default();
        let dets = [(100.0, 100.0, 20.0, 0.9)];
        {
            let mut c = lock(&ins.core);
            for t in [1.0, 2.0] {
                c.auto = c.auto.feed(&dets, 1280.0, t, &p).0;
            }
            assert_eq!((c.auto.still, c.auto.anchor.is_some()), (2, true), "시험이 뜻이 있으려면 세던 중이어야 한다");
        }
        frames.put(tiny(1), "a");
        let mut k = u64::MAX;
        ins.step(&mut k);
        assert_eq!(lock(&ins.core).auto, store::AutoSave::new());
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn poisoned_locks_do_not_stop_the_screen() {
        let (ins, frames, base) = bare("poison");
        frames.put(tiny(1), "a");
        for which in 0..3 {
            let ins2 = Arc::clone(&ins);
            let r = std::thread::spawn(move || {
                let _a = (which == 0).then(|| lock(&ins2.core));
                let _b = (which == 1).then(|| lock(&ins2.cache));
                let _c = (which == 2).then(|| lock(&ins2.shown));
                panic!("시험: 잠금을 쥔 채 멈춘다");
            })
            .join();
            assert!(r.is_err());
        }
        assert!(ins.core.is_poisoned() && ins.cache.is_poisoned() && ins.shown.is_poisoned());
        assert_eq!(Backend::state(&*ins).at("mode"), &Py::from("capture"));
        assert!(Backend::view(&*ins).img.is_some());
        assert_eq!(ins.act_status(&Action::bare("/api/release")), (ok_with(vec![]), 200));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn first_state_does_not_wait_for_core() {
        let (ins, _frames, base) = bare("first");
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let ins = Arc::clone(&ins);
            std::thread::spawn(move || {
                let _c = lock(&ins.core);
                held_tx.send(()).unwrap();
                let _ = go_rx.recv_timeout(Duration::from_secs(10));
            })
        };
        held_rx.recv().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let ins = Arc::clone(&ins);
            std::thread::spawn(move || {
                let _ = tx.send(Backend::state(&*ins));
            });
        }
        let got = rx.recv_timeout(Duration::from_secs(3));
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        let st = got.expect("첫 state() 가 core 를 기다리며 멈췄다");
        assert_eq!(st.at("mode"), &Py::from("capture"));
        assert!(!Arc::ptr_eq(&Backend::state(&*ins), &st));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn screen_calls_do_not_wait_for_core() {
        let (ins, frames, base) = bare("wait");
        frames.put(Image { w: 2, h: 2, bgr: vec![1; 12] }, "a");
        let before = Backend::state(&*ins);
        let v1 = Backend::view(&*ins);
        assert!(v1.img.is_some());
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let ins = Arc::clone(&ins);
            std::thread::spawn(move || {
                let _c = lock(&ins.core);
                held_tx.send(()).unwrap();
                let _ = go_rx.recv_timeout(Duration::from_secs(10));
            })
        };
        held_rx.recv().unwrap();
        ins.acts.fetch_add(1, Ordering::SeqCst);
        frames.put(Image { w: 2, h: 2, bgr: vec![2; 12] }, "b");
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let ins = Arc::clone(&ins);
            std::thread::spawn(move || {
                let st = Backend::state(&*ins);
                let v = Backend::view(&*ins);
                let _ = tx.send((st, v));
            });
        }
        let got = rx.recv_timeout(Duration::from_secs(3));
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        let (st, v2) = got.expect("core 를 기다리며 멈췄다");
        assert!(Arc::ptr_eq(&st, &before), "core 를 못 얻으면 앞 상태");
        assert_eq!(v2.k, v1.k + 1, "카메라를 보이던 중이면 새 카메라 화면");
        assert_eq!(v2.img.unwrap().bgr[0], 2);
        assert!(!Arc::ptr_eq(&Backend::state(&*ins), &before));
        drop(ins);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn hand_frames_count_and_peek() {
        let f = HandFrames::new(true);
        assert!(f.latest_at(u64::MAX).0.is_none() && !f.ok());
        f.put(Image { w: 1, h: 1, bgr: vec![1, 2, 3] }, "사진 1/1");
        let (img, k, t) = f.latest_at(u64::MAX);
        assert!(img.is_some() && t.is_some());
        assert_eq!((k, f.status(), f.ok(), f.still()), (1, "사진 1/1".to_string(), true, true));
        assert!(f.latest_at(1).0.is_none(), "같은 번호면 새것이 없다");
        assert!(f.peek_at().0.is_some());
    }
}
