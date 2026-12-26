//! 모델 비교를 실행한다(Comparer).
//! 입력: 모델 목록과 사진 한 장 또는 정답이 있는 사진 폴더. 출력: 모델마다의 시간과 찾은 결과.
//! 모델을 차례로 올려 같은 사진으로 여러 번 돌리고 시간의 중앙값을 쓴다.
//! 멈춤 요청을 받고, 오래 쓰지 않은 모델은 내린다.

use super::calc::{self, BenchRow, Cell, Measured, Run, Timing};
use super::job::{self, Begin, Job};
use crate::cv::Image;
use crate::draw::Shape;
use crate::inspect::{Reference, py_round_to};
use crate::model::Det;
use crate::store::{DateTime, Dict, Py, dumps};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

pub const STOPPED_TEXT: &str = "프로그램을 끝내는 중입니다";
pub const CANCEL_TEXT: &str = "프로그램을 끝내는 중이라 비교를 그만두었습니다";

fn ending(out: Result<(), String>, stopped: bool) -> (Option<String>, bool) {
    let out = out.and_then(|()| if stopped { Err(CANCEL_TEXT.to_string()) } else { Ok(()) });
    (out.err().map(|e| format!("비교 오류: {e}")), !stopped)
}

pub trait Model: Send {
    fn backend(&self) -> String;
    fn warm(&mut self) -> Result<(), String>;
    fn detect(&mut self, img: &Image, conf: f64) -> Result<(Vec<Det>, [Option<f64>; 3]), String>;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub models: Vec<String>,
    pub models_dir: PathBuf,
    pub active: String,
    pub conf: f64,
    pub tolerance: f64,
    pub save_images: bool,
    pub check_dirs: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Looked {
    pub basis: String,
    pub expected: usize,
    pub no_lines: bool,
    pub read: usize,
    pub unread: usize,
    pub max_angle: Option<i64>,
    pub matched: usize,
    pub ignored: usize,
    pub shapes: Vec<Shape>,
}

pub trait Host: Send + Sync {
    fn now(&self) -> DateTime;
    fn mono(&self) -> f64;
    fn config(&self) -> Config;
    fn load(&self, path: &Path, conf: f64) -> Result<Box<dyn Model>, String>;
    fn npu(&self, f: &mut dyn FnMut());
    fn look(&self, dets: &[Det], img: &Image, reference: Option<&Reference>, s: f64, small: (usize, usize)) -> Result<Looked, String>;
    fn make_day(&self, day: &str) -> Result<(), String>;
    fn save_photo(&self, day: &str, name: &str, jpg: &[u8]) -> Result<String, String>;
    fn append(&self, day: &str, line: &str) -> Result<(), String>;
}

pub trait Front {
    fn camera(&self) -> (String, bool);
    fn frame(&self) -> Option<Arc<Image>>;
    fn reference(&self, of: Option<&[Py; 2]>) -> (Option<Reference>, String);
}

pub enum Source {
    Frame { img: Arc<Image>, reference: Option<Reference>, text: String },
    Bench,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pic {
    pub w: usize,
    pub h: usize,
    pub shapes: Vec<Shape>,
}

#[derive(Default)]
struct Inner {
    job: Option<Job>,
    images: HashMap<String, Arc<Vec<u8>>>,
    pics: BTreeMap<String, Pic>,
    seq: u64,
}

type Held = Arc<Mutex<Box<dyn Model>>>;

#[derive(Default)]
pub struct Comparer {
    inner: Mutex<Inner>,
    cache: Mutex<BTreeMap<String, (SystemTime, Held)>>,
    running: AtomicBool,
    release_pending: AtomicBool,
    used: Mutex<f64>,
    last: Mutex<Option<(Arc<Image>, Dict)>>,
    watching: AtomicBool,
    cancel: AtomicBool,
    stopped: AtomicBool,
    worker: Mutex<Option<JoinHandle<()>>>,
    watcher: Mutex<Option<JoinHandle<()>>>,
    quit: Arc<(Mutex<bool>, Condvar)>,
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn trim() {
    unsafe { libc::malloc_trim(0) };
}

fn os_text(e: &std::io::Error, path: &Path) -> String {
    match e.raw_os_error() {
        Some(n) => {
            let msg = unsafe { std::ffi::CStr::from_ptr(libc::strerror(n)) }.to_string_lossy().into_owned();
            format!("[Errno {n}] {msg}: '{}'", path.display())
        }
        None => e.to_string(),
    }
}

pub fn check_dir(dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter().find(|d| d.join("labels.json").exists()).cloned()
}

pub fn info(models_dir: &Path, name: &str) -> Dict {
    let texts: Vec<Option<String>> = calc::info_files(name).iter().map(|f| std::fs::read_to_string(models_dir.join(f)).ok()).collect();
    calc::info_of(name, &texts)
}

pub fn read_image(path: &Path) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| os_text(&e, path))?;
    let unreadable = || format!("사진을 읽을 수 없습니다: {}", path.display());
    let (w, h) = crate::inspector::pic::photo_size(&bytes).ok_or_else(unreadable)?;
    if w.saturating_mul(h) > calc::MAX_PIXELS {
        return Err(format!("사진이 너무 큽니다 ({w}x{h}, {}백만 화소까지)", calc::MAX_PIXELS / 1_000_000));
    }
    crate::camera::decode_photo(&bytes).ok_or_else(unreadable)
}

fn small_jpg(img: &Image, to: usize, quality: i64) -> (Vec<u8>, (usize, usize), f64) {
    let (w, h, s) = calc::shrink_size(img.w, img.h, to);
    let jpg = if s >= 1.0 { crate::inspector::pic::encode_jpg(img, quality) } else { crate::inspector::pic::resize_area(img, w, h).and_then(|small| crate::inspector::pic::encode_jpg(&small, quality)) };
    (jpg.unwrap_or_default(), (w, h), s)
}

struct Running<'a>(&'a Comparer);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.edit(|j| if j.status == "running" { Job { error: "비교 오류: 비교를 끝내지 못했습니다".into(), ..j }.finished() } else { j });
        self.0.running.store(false, Ordering::SeqCst);
    }
}

impl Comparer {
    pub fn new() -> Comparer {
        Comparer::default()
    }

    pub fn remember(&self, img: &Arc<Image>, res: &Dict) {
        *lock(&self.last) = Some((Arc::clone(img), res.clone()));
    }

    pub fn has_last(&self) -> bool {
        lock(&self.last).is_some()
    }

    pub fn loaded(&self) -> Vec<String> {
        lock(&self.cache).keys().cloned().collect()
    }

    pub fn busy(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    fn detector(&self, host: &dyn Host, name: &str) -> Result<(Held, Option<f64>), String> {
        let cfg = host.config();
        let path = cfg.models_dir.join(name);
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).map_err(|e| os_text(&e, &path))?;
        {
            let mut cache = lock(&self.cache);
            match cache.get(name) {
                Some((t, m)) if *t == mtime => return Ok((Arc::clone(m), None)),
                Some(_) => drop(cache.remove(name)),
                None => {}
            }
        }
        let t = host.mono();
        let mut model = host.load(&path, cfg.conf)?;
        let load_ms = (host.mono() - t) * 1000.0;
        let mut warmed = Ok(());
        host.npu(&mut || warmed = model.warm());
        warmed?;
        let held: Held = Arc::new(Mutex::new(model));
        lock(&self.cache).insert(name.to_string(), (mtime, Arc::clone(&held)));
        Ok((held, Some(load_ms)))
    }

    pub fn release(&self) -> bool {
        if self.running.swap(true, Ordering::SeqCst) {
            self.release_pending.store(true, Ordering::SeqCst);
            return false;
        }
        self.release_pending.store(false, Ordering::SeqCst);
        let old = std::mem::take(&mut *lock(&self.cache));
        drop(old);
        trim();
        self.running.store(false, Ordering::SeqCst);
        true
    }

    pub fn tick(&self, now: f64) -> bool {
        let n = lock(&self.cache).len();
        let used = *lock(&self.used);
        calc::idle_due(n, now, used, calc::IDLE_RELEASE as f64) && self.release()
    }

    fn watch(self: &Arc<Self>, host: Arc<dyn Host>) {
        if self.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let me: Weak<Self> = Arc::downgrade(self);
        let quit = Arc::clone(&self.quit);
        let spawned = std::thread::Builder::new().name("compare-idle".into()).spawn(move || {
            loop {
                for _ in 0..30 {
                    let (m, cv) = &*quit;
                    let (g, _) = cv.wait_timeout_while(lock(m), Duration::from_secs(1), |q| !*q).unwrap_or_else(|e| e.into_inner());
                    if *g || me.strong_count() == 0 {
                        return;
                    }
                }
                let Some(c) = me.upgrade() else { return };
                c.tick(host.mono());
                let idle = |c: &Comparer| lock(&c.cache).is_empty() && !c.busy();
                if idle(&c) {
                    c.watching.store(false, Ordering::SeqCst);
                    if idle(&c) || c.watching.swap(true, Ordering::SeqCst) {
                        return;
                    }
                }
            }
        });
        match spawned {
            Ok(h) => *lock(&self.watcher) = Some(h),
            Err(_) => self.watching.store(false, Ordering::SeqCst),
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn go_on(&self) -> Result<(), String> {
        if self.cancelled() { Err(CANCEL_TEXT.into()) } else { Ok(()) }
    }

    pub fn ask_stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.cancel.store(true, Ordering::SeqCst);
        let (m, cv) = &*self.quit;
        *lock(m) = true;
        cv.notify_all();
    }

    pub fn stop(&self, wait: Duration) -> bool {
        self.ask_stop();
        let me = std::thread::current().id();
        let t = Instant::now();
        let h = lock(&self.worker).take();
        if h.as_ref().is_some_and(|h| h.thread().id() == me) {
            return true;
        }
        let over = |c: &Comparer| h.as_ref().is_none_or(|h| h.is_finished()) && !c.busy();
        while !over(self) && t.elapsed() < wait {
            std::thread::sleep(Duration::from_millis(5));
        }
        let done = over(self);
        match h {
            Some(h) if h.is_finished() => drop(h.join()),
            Some(h) => *lock(&self.worker) = Some(h),
            None => {}
        }
        let w = lock(&self.watcher).take();
        if let Some(w) = w.filter(|w| w.thread().id() != me) {
            let _ = w.join();
        }
        if done {
            let old = std::mem::take(&mut *lock(&self.cache));
            drop(old);
        }
        done
    }

    pub fn begin(&self, host: &dyn Host, front: &dyn Front, kind: &str, models: &[String], repeat: &Py, upload: Option<(Arc<Image>, String)>) -> Result<(u64, Source), String> {
        if self.stopped.load(Ordering::SeqCst) {
            return Err(STOPPED_TEXT.into());
        }
        let cfg = host.config();
        let models = calc::pick_models(models, &cfg.models)?;
        let repeat = calc::repeat_of(repeat).ok_or(calc::BAD_REPEAT_TEXT)?;
        let (mut image, mut ref_of) = (String::new(), None);
        let (label, img) = match kind {
            "current" => {
                let img = front.frame().ok_or(calc::NO_CAMERA_TEXT)?;
                (calc::label_current(&front.camera().0), Some(img))
            }
            "last" => {
                let (img, res) = lock(&self.last).clone().ok_or(calc::NO_LAST_TEXT)?;
                let (label, of, kept) = calc::last_source(&res);
                (image, ref_of) = (kept, of);
                (label, Some(img))
            }
            "upload" => {
                let (img, name) = upload.ok_or(calc::NO_UPLOAD_TEXT)?;
                (calc::label_upload(&name), Some(img))
            }
            "bench" => {
                check_dir(&cfg.check_dirs).ok_or(calc::NO_CHECK_TEXT)?;
                (calc::BENCH_LABEL.to_string(), None)
            }
            other => return Err(format!("알 수 없는 비교 대상: {other}")),
        };
        let src = match img {
            Some(img) => {
                let (reference, text) = front.reference(ref_of.as_ref());
                Source::Frame { img, reference, text }
            }
            None => Source::Bench,
        };
        if self.running.swap(true, Ordering::SeqCst) {
            return Err(calc::BUSY_TEXT.into());
        }
        if self.stopped.load(Ordering::SeqCst) {
            self.running.store(false, Ordering::SeqCst);
            return Err(STOPPED_TEXT.into());
        }
        self.release_pending.store(false, Ordering::SeqCst);
        *lock(&self.used) = host.mono();
        let t = host.now();
        let started = format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second);
        let mut g = lock(&self.inner);
        g.seq += 1;
        let id = g.seq;
        g.job = Some(Job::new(id, Begin { kind: kind.to_string(), label, models, repeat, conf: cfg.conf, started, image, ref_of }));
        g.images.clear();
        g.pics.clear();
        Ok((id, src))
    }

    pub fn start(self: &Arc<Self>, host: Arc<dyn Host>, front: &dyn Front, kind: &str, models: &[String], repeat: &Py, upload: Option<(Arc<Image>, String)>) -> Result<u64, String> {
        let mut slot = lock(&self.worker);
        let (id, src) = self.begin(&*host, front, kind, models, repeat, upload)?;
        self.watch(Arc::clone(&host));
        let me = Arc::clone(self);
        match std::thread::Builder::new().name("compare".into()).spawn(move || me.run(&*host, src)) {
            Ok(h) => *slot = Some(h),
            Err(e) => {
                drop(Running(self));
                return Err(format!("비교를 시작하지 못했습니다: {e}"));
            }
        }
        Ok(id)
    }

    fn edit(&self, f: impl FnOnce(Job) -> Job) {
        let mut g = lock(&self.inner);
        if let Some(j) = g.job.take() {
            g.job = Some(f(j));
        }
    }

    fn job(&self) -> Option<Job> {
        lock(&self.inner).job.clone()
    }

    pub fn run(&self, host: &dyn Host, src: Source) {
        let guard = Running(self);
        let t0 = host.mono();
        let out = match &src {
            Source::Bench => self.bench(host),
            Source::Frame { img, reference, text } => self.frame(host, img, reference.as_ref(), text),
        };
        let (error, keep) = ending(out, self.cancelled());
        if let Some(error) = error {
            self.edit(|j| Job { error, ..j });
        }
        let seconds = py_round_to(host.mono() - t0, 1);
        self.edit(|j| Job { seconds: Some(seconds), ..j });
        let img = match &src {
            Source::Frame { img, .. } => Some(&**img),
            Source::Bench => None,
        };
        let saved = if keep { self.save(host, img) } else { Ok(String::new()) };
        match saved {
            Err(e) => self.edit(|j| Job { save_error: format!("비교 기록을 저장하지 못했습니다: {e}"), ..j }),
            Ok(note) if !note.is_empty() => self.edit(|j| Job { save_error: note, ..j }),
            Ok(_) => {}
        }
        drop(src);
        trim();
        self.edit(Job::finished);
        *lock(&self.used) = host.mono();
        drop(guard);
        if self.release_pending.load(Ordering::SeqCst) {
            self.release();
        }
    }

    fn measure(&self, host: &dyn Host, model: &Held, img: &Image, repeat: i64) -> Result<(Vec<Det>, Timing), String> {
        let mut runs = vec![];
        let mut dets = vec![];
        for _ in 0..repeat.max(1) {
            self.go_on()?;
            let conf = host.config().conf;
            let mut out = None;
            host.npu(&mut || {
                let t = host.mono();
                let got = lock(model).detect(img, conf);
                out = Some((got, (host.mono() - t) * 1000.0));
            });
            let (got, total) = out.ok_or("NPU 를 쓰지 못했습니다")?;
            let (d, [pre, infer, post]) = got?;
            runs.push(Run { total, pre, infer, post });
            dets = d;
        }
        let tm = calc::median_timing(&runs).ok_or("측정한 시간이 없습니다")?;
        Ok((dets, tm))
    }

    fn frame(&self, host: &dyn Host, img: &Image, reference: Option<&Reference>, text: &str) -> Result<(), String> {
        let (jpg, small, s) = small_jpg(img, calc::VIEW_W, 85);
        lock(&self.inner).images.insert("orig".into(), Arc::new(jpg));
        self.edit(|j| Job { size: Some([img.w, img.h]), reference: text.to_string(), ..j });
        let Some(job) = self.job() else { return Ok(()) };
        let n = job.models.len();
        let dir = host.config().models_dir;
        for (i, name) in job.models.iter().enumerate() {
            self.go_on()?;
            self.edit(|j| Job { step: job::step_model(name, i, n), ..j });
            let inf = info(&dir, name);
            let key = job::key_model(i);
            let one = || -> Result<Measured, String> {
                let (model, load_ms) = self.detector(host, name)?;
                let (dets, tm) = self.measure(host, &model, img, job.repeat)?;
                let backend = lock(&model).backend();
                let l = host.look(&dets, img, reference, s, small)?;
                lock(&self.inner).pics.insert(key.clone(), Pic { w: small.0, h: small.1, shapes: l.shapes });
                Ok(Measured { backend, found: dets.len(), basis: l.basis, expected: l.expected, no_lines: l.no_lines, read: l.read, unread: l.unread, max_angle: l.max_angle, matched: l.matched, ignored: l.ignored, ms: tm, load_ms, img: job::img_url(job.id, &key), dets: calc::round_dets(&dets) })
            };
            let r = match one() {
                Ok(m) => calc::frame_result(name, &inf, Ok(&m)),
                Err(e) => calc::frame_result(name, &inf, Err(&calc::error_text(&e))),
            };
            self.edit(|mut j| {
                j.results.push(r);
                Job { done: i + 1, ..j }
            });
        }
        let cfg = host.config();
        self.edit(|j| j.with_base(&cfg.active, |m| info(&cfg.models_dir, m).at("tier").as_str() == Some("기본"), cfg.tolerance, img.w));
        Ok(())
    }

    fn bench(&self, host: &dyn Host) -> Result<(), String> {
        let cfg = host.config();
        let folder = check_dir(&cfg.check_dirs).ok_or("정답 사진 폴더가 없습니다")?;
        let labels_file = folder.join("labels.json");
        let labels = calc::parse_labels(&std::fs::read_to_string(&labels_file).map_err(|e| os_text(&e, &labels_file))?)?;
        let names: Vec<String> = std::fs::read_dir(&folder).map_err(|e| os_text(&e, &folder))?.filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned())).collect();
        let photos: Vec<(&str, &Py, PathBuf)> = labels.iter().filter_map(|(code, raw)| calc::photo_file(&names, code).map(|f| (code.as_str(), raw, folder.join(f)))).collect();
        if photos.is_empty() {
            return Err(format!("정답 사진이 없습니다: {}", folder.display()));
        }
        let Some(job) = self.job() else { return Ok(()) };
        let mut rows: Vec<BenchRow> = job.models.iter().map(|m| BenchRow { model: m.clone(), info: info(&cfg.models_dir, m), ..Default::default() }).collect();
        let total = photos.len() * job.models.len();
        self.edit(|j| Job { total, photos: photos.iter().map(|(code, _, _)| code.to_string()).collect(), ..j });
        let mut done = 0;
        for (p, (code, raw, file)) in photos.iter().enumerate() {
            self.go_on()?;
            self.edit(|j| Job { step: job::step_read(code, p, photos.len()), ..j });
            let img = read_image(file)?;
            let lab = calc::parse_label(code, raw)?;
            let (jpg, small, s) = small_jpg(&img, calc::BENCH_W, 80);
            lock(&self.inner).images.insert(format!("b{p}"), Arc::new(jpg));
            for (m, name) in job.models.iter().enumerate() {
                self.go_on()?;
                self.edit(|j| Job { step: job::step_cell(&lab.code, name, done, total), ..j });
                if let Some(r) = rows.get_mut(m).filter(|r| r.error.is_none()) {
                    let key = job::key_cell(p, m);
                    let one = |r: &mut BenchRow| -> Result<(Cell, f64, Option<f64>), String> {
                        let (model, load_ms) = self.detector(host, name)?;
                        if load_ms.is_some() {
                            r.load = load_ms;
                        }
                        let (dets, tm) = self.measure(host, &model, &img, job.repeat)?;
                        let hit = calc::match_truth(&dets, &lab.boxes);
                        let hits = hit.iter().filter(|h| **h).count();
                        lock(&self.inner).pics.insert(key.clone(), Pic { w: small.0, h: small.1, shapes: calc::bench_shapes(&lab.boxes, &dets, &hit, s, small.0) });
                        Ok((Cell { photo: lab.code.clone(), hits, n: lab.boxes.len(), extra: hit.len() - hits, ms: tm.total, img: job::img_url(job.id, &key) }, tm.total, tm.infer))
                    };
                    match one(r) {
                        Ok((cell, total_ms, infer)) => *r = calc::add_cell(std::mem::take(r), cell, lab.in_noted_score, total_ms, infer),
                        Err(e) => r.error = Some(calc::error_text(&e)),
                    }
                }
                done += 1;
                let results: Vec<Py> = rows.iter().map(calc::bench_row).collect();
                self.edit(|j| Job { done, results, ..j });
            }
        }
        Ok(())
    }

    fn save(&self, host: &dyn Host, img: Option<&Image>) -> Result<String, String> {
        let Some(job) = self.job() else { return Ok(String::new()) };
        let day = host.now().day_name();
        host.make_day(&day)?;
        let (mut image, mut note) = (job.image.clone(), String::new());
        if let Some(img) = img.filter(|_| job.keeps_photo(host.config().save_images)) {
            let t = host.now();
            let name = calc::photo_name(t.hour, t.minute, t.second, t.micro);
            note = match crate::inspector::pic::encode_jpg(img, 95) {
                None => format!("비교 사진을 저장하지 못했습니다: {}", calc::JPEG_FAIL_TEXT),
                Some(jpg) => host.save_photo(&day, &name, &jpg).unwrap_or_else(|e| format!("비교 사진을 저장하지 못했습니다: {e}")),
            };
            if note.is_empty() {
                image = format!("/records/{day}/{name}");
            }
        }
        let job = self.job().unwrap_or(job);
        let line = job.line(&host.now().iso_seconds(), &image);
        host.append(&day, &format!("{}\n", dumps(&line)))?;
        Ok(note)
    }

    pub fn state(&self, host: &dyn Host, front: &dyn Front, can_control: bool) -> Py {
        let cfg = host.config();
        let job = self.job().map_or(Py::Null, |j| j.to_py());
        let (camera, camera_ok) = front.camera();
        let strs = |v: &[String]| Py::List(v.iter().map(|s| Py::from(s.as_str())).collect());
        Py::Dict(Dict(vec![
            ("job".into(), job),
            ("models".into(), strs(&cfg.models)),
            ("info".into(), Py::Dict(Dict(cfg.models.iter().map(|m| (m.clone(), Py::Dict(info(&cfg.models_dir, m)))).collect()))),
            ("active".into(), cfg.active.as_str().into()),
            ("loaded".into(), strs(&self.loaded())),
            ("idle_release".into(), calc::IDLE_RELEASE.into()),
            ("busy".into(), self.busy().into()),
            ("has_last".into(), self.has_last().into()),
            ("check_dir".into(), check_dir(&cfg.check_dirs).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default().into()),
            ("conf".into(), cfg.conf.into()),
            ("camera".into(), camera.into()),
            ("camera_ok".into(), camera_ok.into()),
            ("reference".into(), front.reference(None).1.into()),
            ("can_control".into(), can_control.into()),
        ]))
    }

    pub fn image(&self, job_id: &str, key: &str) -> Option<Arc<Vec<u8>>> {
        let g = lock(&self.inner);
        if g.job.as_ref().map(|j| j.id.to_string()).as_deref() != Some(job_id) {
            return None;
        }
        g.images.get(&job::photo_key(key)).filter(|b| !b.is_empty()).cloned()
    }

    pub fn pics(&self, job_id: &str) -> Option<Py> {
        let g = lock(&self.inner);
        let id = g.job.as_ref().map(|j| j.id).filter(|id| id.to_string() == job_id)?;
        let pics = g.pics.iter().map(|(k, p)| (k.clone(), Py::Dict(Dict(vec![("w".into(), p.w.into()), ("h".into(), p.h.into()), ("shapes".into(), crate::inspector::py_of(&p.shapes))]))));
        Some(Py::Dict(Dict(vec![("id".into(), Py::Int(id as i128)), ("pics".into(), Py::Dict(Dict(pics.collect())))])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;
    use std::sync::atomic::AtomicUsize;

    struct FakeModel {
        dets: Vec<Det>,
        ms: f64,
        clock: Arc<Mutex<f64>>,
        alive: Arc<AtomicUsize>,
        warmed: Arc<AtomicUsize>,
        fail: bool,
    }

    impl Model for FakeModel {
        fn backend(&self) -> String {
            "가짜(NPU)".into()
        }
        fn warm(&mut self) -> Result<(), String> {
            self.warmed.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn detect(&mut self, _img: &Image, conf: f64) -> Result<(Vec<Det>, [Option<f64>; 3]), String> {
            if self.fail {
                return Err("ERROR 추론 실패".into());
            }
            *lock(&self.clock) += self.ms / 1000.0;
            Ok((self.dets.iter().copied().filter(|d| d.conf >= conf).collect(), [Some(1.0), Some(self.ms - 2.0), Some(1.0)]))
        }
    }

    impl Drop for FakeModel {
        fn drop(&mut self) {
            self.alive.fetch_sub(1, Ordering::SeqCst);
        }
    }

    struct FakeHost {
        dir: PathBuf,
        clock: Arc<Mutex<f64>>,
        cfg: Mutex<Config>,
        alive: Arc<AtomicUsize>,
        warmed: Arc<AtomicUsize>,
        npu: AtomicUsize,
        lines: Mutex<Vec<(String, String)>>,
        photos: Mutex<Vec<(String, String, usize)>>,
        photo_note: Mutex<Result<String, String>>,
        frame: Mutex<Option<Arc<Image>>>,
        append_error: Mutex<Option<String>>,
        allowed: (Mutex<Option<usize>>, Condvar),
        monos: AtomicUsize,
        at_mono: Mutex<Option<(usize, Box<dyn Fn() + Send>)>>,
    }

    fn picture(w: usize, h: usize) -> Arc<Image> {
        Arc::new(Image { w, h, bgr: vec![90; w * h * 3] })
    }

    impl FakeHost {
        fn new(tag: &str) -> Arc<FakeHost> {
            let dir = std::env::temp_dir().join(format!("screw_rs_compare_run_{tag}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("models")).unwrap();
            for (name, tier) in [("a.rknn", "비교"), ("b.rknn", "기본"), ("c.rknn", "비교")] {
                std::fs::write(dir.join("models").join(name), b"x").unwrap();
                std::fs::write(dir.join("models").join(name.replace(".rknn", ".json")), format!(r#"{{"tier": "{tier}", "baseline_800x608": "2/2 잘못 0"}}"#)).unwrap();
            }
            let cfg = Config { models: vec!["b.rknn".into(), "a.rknn".into(), "c.rknn".into()], models_dir: dir.join("models"), active: "a.rknn".into(), conf: 0.15, tolerance: 0.6, save_images: true, check_dirs: vec![dir.join("check")] };
            Arc::new(FakeHost {
                dir,
                clock: Arc::new(Mutex::new(100.0)),
                cfg: Mutex::new(cfg),
                alive: Arc::default(),
                warmed: Arc::default(),
                npu: AtomicUsize::new(0),
                lines: Mutex::default(),
                photos: Mutex::default(),
                photo_note: Mutex::new(Ok(String::new())),
                frame: Mutex::new(Some(picture(1280, 800))),
                append_error: Mutex::default(),
                allowed: Default::default(),
                monos: AtomicUsize::new(0),
                at_mono: Mutex::default(),
            })
        }
        fn advance(&self, s: f64) {
            *lock(&self.clock) += s;
        }
        fn allow(&self, n: Option<usize>) {
            *lock(&self.allowed.0) = n;
            self.allowed.1.notify_all();
        }
    }

    impl Drop for FakeHost {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Host for FakeHost {
        fn now(&self) -> DateTime {
            DateTime { year: 2024, month: 10, day: 6, hour: 10, minute: 11, second: 12, micro: 345_678 }
        }
        fn mono(&self) -> f64 {
            let n = self.monos.fetch_add(1, Ordering::SeqCst) + 1;
            if let Some((at, f)) = &*lock(&self.at_mono)
                && *at == n
            {
                f();
            }
            *lock(&self.clock)
        }
        fn config(&self) -> Config {
            lock(&self.cfg).clone()
        }
        fn load(&self, path: &Path, _conf: f64) -> Result<Box<dyn Model>, String> {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.advance(0.7);
            self.alive.fetch_add(1, Ordering::SeqCst);
            let dets = match name.as_str() {
                "a.rknn" => vec![Det { x: 100.4, y: 100.6, r: 20.0, conf: 0.91 }, Det { x: 300.0, y: 100.0, r: 20.0, conf: 0.8 }, Det { x: 5.0, y: 5.0, r: 3.0, conf: 0.1 }],
                _ => vec![Det { x: 102.0, y: 99.0, r: 20.0, conf: 0.7 }, Det { x: 900.0, y: 600.0, r: 20.0, conf: 0.4 }],
            };
            Ok(Box::new(FakeModel { dets, ms: if name == "a.rknn" { 200.0 } else { 250.0 }, clock: Arc::clone(&self.clock), alive: Arc::clone(&self.alive), warmed: Arc::clone(&self.warmed), fail: name == "c.rknn" }))
        }
        fn npu(&self, f: &mut dyn FnMut()) {
            let k = self.npu.fetch_add(1, Ordering::SeqCst) + 1;
            let (m, cv) = &self.allowed;
            drop(cv.wait_while(lock(m), |a| a.is_some_and(|a| k > a)).unwrap_or_else(|e| e.into_inner()));
            f()
        }
        fn look(&self, dets: &[Det], _img: &Image, reference: Option<&Reference>, s: f64, small: (usize, usize)) -> Result<Looked, String> {
            let shapes = dets.iter().map(|d| Shape::Circle { center: [(d.x * s) as i32, (d.y * s) as i32], radius: (d.r * s) as i32, color: [255, 0, 0], thickness: (small.0 / 300) as i32 }).collect();
            Ok(Looked { basis: if reference.is_some() { "번호는 나사 자리 2곳".into() } else { "번호는 사진 속 위치 순서".into() }, expected: reference.map_or(0, |r| r.points.len()), no_lines: false, read: 1, unread: dets.len().saturating_sub(1), max_angle: Some(-12), matched: dets.len(), ignored: 0, shapes })
        }
        fn make_day(&self, _day: &str) -> Result<(), String> {
            Ok(())
        }
        fn save_photo(&self, day: &str, name: &str, jpg: &[u8]) -> Result<String, String> {
            lock(&self.photos).push((day.into(), name.into(), jpg.len()));
            lock(&self.photo_note).clone()
        }
        fn append(&self, day: &str, line: &str) -> Result<(), String> {
            if let Some(e) = lock(&self.append_error).clone() {
                return Err(e);
            }
            lock(&self.lines).push((day.into(), line.into()));
            Ok(())
        }
    }

    impl Front for FakeHost {
        fn camera(&self) -> (String, bool) {
            ("사진 폴더 1/6: cam_01.jpg".into(), true)
        }
        fn frame(&self) -> Option<Arc<Image>> {
            lock(&self.frame).clone()
        }
        fn reference(&self, of: Option<&[Py; 2]>) -> (Option<Reference>, String) {
            match of {
                Some([code, face]) => (None, format!("나사 자리: {} {}면 (등록된 나사 자리 없음)", crate::store::py_str(code), crate::store::py_str(face))),
                None => (Some(Reference { points: vec![[0.1, 0.1, 0.02], [0.3, 0.1, 0.02]], size: None, moved: false }), "나사 자리: PART-01 1면".into()),
            }
        }
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn run_once(c: &Comparer, h: &FakeHost, kind: &str, models: &[&str], repeat: i64) -> Job {
        let (_, src) = c.begin(h, h, kind, &names(models), &Py::Int(repeat as i128), None).unwrap();
        c.run(h, src);
        c.job().unwrap()
    }

    #[test]
    fn current_job_runs_to_done() {
        let h = FakeHost::new("current");
        let c = Comparer::new();
        let (id, src) = c.begin(&*h, &*h, "current", &names(&["a.rknn", "b.rknn"]), &Py::Int(3), None).unwrap();
        assert_eq!(id, 1);
        let j = c.job().unwrap();
        assert_eq!((j.status.as_str(), j.step.as_str(), j.total, j.started.as_str()), ("running", "준비 중", 2, "10:11:12"));
        assert_eq!(j.label, "지금 화면 · 사진 폴더 1/6: cam_01.jpg");
        assert!(c.busy());
        c.run(&*h, src);
        let j = c.job().unwrap();
        assert!(!c.busy());
        assert_eq!((j.status.as_str(), j.step.as_str(), j.done, j.error.as_str()), ("done", "끝", 2, ""));
        assert_eq!((j.size, j.reference.as_str(), j.base.as_str()), (Some([1280, 800]), "나사 자리: PART-01 1면", "a.rknn"));
        assert_eq!(j.seconds, Some(2.8));
        let a = &j.results[0];
        assert_eq!(dumps(a.at("ms")), r#"{"total": 200.0, "min": 200.0, "max": 200.0, "runs": 3, "pre": 1.0, "infer": 198.0, "post": 1.0}"#);
        assert_eq!(dumps(a.at("dets")), "[[100, 101, 20, 0.91], [300, 100, 20, 0.8]]", "신뢰도 하한 아래는 뺀다");
        assert_eq!((a.at("load_ms").as_int(), a.at("backend").as_str(), a.at("found").as_int(), a.at("expected").as_int()), (Some(700), Some("가짜(NPU)"), Some(2), Some(2)));
        assert_eq!(a.at("img").as_str(), Some("/api/compare/img/1/m0.jpg"));
        assert_eq!(dumps(a.at("vs_base")), r#"{"same": 2, "extra": 0, "missing": 0}"#);
        assert_eq!(dumps(j.results[1].at("vs_base")), r#"{"same": 1, "extra": 1, "missing": 1}"#);
        let orig = c.image("1", "orig").unwrap();
        assert_eq!(crate::inspector::pic::photo_size(&orig), Some((960, 600)), "폭 960 으로 줄인다");
        assert_eq!(c.image("1", "m1").as_deref(), Some(&*orig), "모델 그림의 바탕은 같은 사진");
        assert!(c.image("2", "orig").is_none(), "다른 비교 번호");
        assert!(c.image("1", "m9x").is_none());
        let pics = c.pics("1").unwrap();
        assert_eq!(pics.at("pics").as_dict().unwrap().keys().collect::<Vec<_>>(), vec!["m0", "m1"]);
        assert_eq!(pics.at("pics").at("m0").at("w").as_int(), Some(960));
        assert_eq!(dumps(pics.at("pics").at("m0").at("shapes").as_list().unwrap().first().unwrap()), r#"{"op": "circle", "center": [75, 75], "radius": 15, "color": [255, 0, 0], "thickness": 3}"#);
        assert!(c.pics("2").is_none());
        let lines = lock(&h.lines).clone();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].0, "2024-10-06");
        assert!(lines[0].1.ends_with("}\n"));
        let line = loads(lines[0].1.trim_end()).unwrap();
        assert_eq!((line.at("time").as_str(), line.at("image").as_str(), line.at("status").as_str()), (Some("2024-10-06T10:11:12"), Some("/records/2024-10-06/compare_101112_345.jpg"), Some("done")));
        assert_eq!(line.at("seconds"), &Py::Float(2.8));
        assert!(line.at("results").as_list().unwrap().iter().all(|r| !r.as_dict().unwrap().contains("img") && !r.as_dict().unwrap().contains("info")));
        let photos = lock(&h.photos).clone();
        assert_eq!((photos.len(), photos[0].1.as_str()), (1, "compare_101112_345.jpg"));
        assert_eq!(j.image, "", "화면의 job 에는 사진 주소를 넣지 않는다 (파이썬과 같다)");
        assert_eq!((h.npu.load(Ordering::SeqCst), h.warmed.load(Ordering::SeqCst)), (8, 2));
    }

    #[test]
    fn second_run_reuses_models_and_reloads_changed_file() {
        let h = FakeHost::new("reuse");
        let c = Comparer::new();
        run_once(&c, &h, "current", &["a.rknn"], 1);
        assert_eq!(c.loaded(), vec!["a.rknn"]);
        let j = run_once(&c, &h, "current", &["a.rknn"], 1);
        assert_eq!(j.id, 2);
        assert!(j.results[0].at("load_ms").is_null(), "올려 둔 모델은 다시 읽지 않는다");
        assert_eq!(h.alive.load(Ordering::SeqCst), 1);
        let f = h.config().models_dir.join("a.rknn");
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(later).unwrap();
        let j = run_once(&c, &h, "current", &["a.rknn"], 1);
        assert_eq!(j.results[0].at("load_ms").as_int(), Some(700));
        assert_eq!(h.alive.load(Ordering::SeqCst), 1, "옛 것은 내렸다");
    }

    #[test]
    fn model_errors_stay_in_their_row() {
        let h = FakeHost::new("errors");
        let c = Comparer::new();
        std::fs::remove_file(h.config().models_dir.join("b.rknn")).unwrap();
        let j = run_once(&c, &h, "current", &["c.rknn", "b.rknn", "a.rknn"], 2);
        assert_eq!(j.status, "done", "모델 하나의 오류는 비교 전체의 오류가 아니다");
        assert_eq!(dumps(&j.results[0]), r#"{"model": "c.rknn", "info": {"tier": "비교", "baseline_800x608": "2/2 잘못 0"}, "tier": "비교", "error": "추론 실패"}"#);
        let e = crate::store::py_str(j.results[1].at("error"));
        assert!(e.starts_with("[Errno 2] ") && e.ends_with("b.rknn'"), "{e}");
        assert_eq!(j.results[2].at("found").as_int(), Some(2));
        assert_eq!(j.base, "a.rknn");
        assert!(!j.results[0].as_dict().unwrap().contains("vs_base"));
        assert_eq!(j.done, 3);
    }

    #[test]
    fn start_checks_in_python_order() {
        let h = FakeHost::new("checks");
        let c = Comparer::new();
        let go = |kind: &str, models: &[&str], repeat: Py| c.begin(&*h, &*h, kind, &names(models), &repeat, None).map(|x| x.0);
        assert_eq!(go("nope", &["x.rknn"], Py::Null).unwrap_err(), "모델이 없습니다: x.rknn", "모델 먼저");
        assert_eq!(go("nope", &["a.rknn"], Py::from("세 번")).unwrap_err(), "반복 횟수가 잘못됐습니다", "다음은 반복 횟수");
        assert_eq!(go("nope", &["a.rknn"], Py::Int(1)).unwrap_err(), "알 수 없는 비교 대상: nope");
        assert_eq!(go("last", &[], Py::Int(1)).unwrap_err(), calc::NO_LAST_TEXT);
        assert_eq!(go("upload", &[], Py::Int(1)).unwrap_err(), calc::NO_UPLOAD_TEXT);
        assert_eq!(go("bench", &[], Py::Int(1)).unwrap_err(), calc::NO_CHECK_TEXT);
        *lock(&h.frame) = None;
        assert_eq!(go("current", &[], Py::Int(1)).unwrap_err(), calc::NO_CAMERA_TEXT);
        assert!(!c.busy(), "시작하지 못했으면 비교 중이 아니다");
        assert!(c.job().is_none());
        *lock(&h.frame) = Some(picture(64, 48));
        assert_eq!(go("current", &[], Py::Int(99)), Ok(1));
        let j = c.job().unwrap();
        assert_eq!((j.models, j.repeat), (names(&["b.rknn", "a.rknn", "c.rknn"]), 20), "고르지 않으면 NPU 모델 전부, 반복은 20번까지");
        assert_eq!(go("current", &[], Py::Int(1)).unwrap_err(), calc::BUSY_TEXT, "비교는 한 번에 하나");
    }

    #[test]
    fn last_uses_that_inspection() {
        let h = FakeHost::new("last");
        let c = Comparer::new();
        let res = loads(r#"{"time": "09:00:01", "model": "a.rknn", "product": "PART-01", "face": 3, "id": "20241006_090001_123_PART-01", "photo_saved": true}"#).unwrap();
        c.remember(&picture(640, 480), res.as_dict().unwrap());
        assert!(c.has_last());
        let j = run_once(&c, &h, "last", &["a.rknn"], 1);
        assert_eq!(j.label, "마지막 검사 사진 · 09:00:01 · a.rknn");
        assert_eq!(j.reference, "나사 자리: PART-01 3면 (등록된 나사 자리 없음)", "그 검사의 부품과 면");
        assert_eq!(j.image, "/records/2024-10-06/20241006_090001_123_PART-01.jpg");
        assert_eq!(j.size, Some([640, 480]));
        assert!(lock(&h.photos).is_empty(), "마지막 검사 사진은 다시 남기지 않는다");
        let line = loads(lock(&h.lines)[0].1.trim_end()).unwrap();
        assert_eq!(line.at("image").as_str(), Some("/records/2024-10-06/20241006_090001_123_PART-01.jpg"));
        assert_eq!(crate::inspector::pic::photo_size(&c.image("1", "orig").unwrap()), Some((640, 480)), "작은 사진은 키우지 않는다");
    }

    #[test]
    fn upload_label_and_photo_notes() {
        let h = FakeHost::new("upload");
        let c = Comparer::new();
        let up = |c: &Comparer| {
            let (_, src) = c.begin(&*h, &*h, "upload", &names(&["a.rknn"]), &Py::Int(1), Some((picture(320, 240), "나사 001.jpg".into()))).unwrap();
            c.run(&*h, src);
            c.job().unwrap()
        };
        assert_eq!(up(&c).label, "사진 파일 · 나사 001.jpg");
        *lock(&h.photo_note) = Ok("저장 한도가 차서".into());
        let j = up(&c);
        assert_eq!((j.save_error.as_str(), j.status.as_str()), ("저장 한도가 차서", "done"));
        assert_eq!(loads(lock(&h.lines)[1].1.trim_end()).unwrap().at("image").as_str(), Some(""));
        *lock(&h.photo_note) = Err("[Errno 28] No space left on device".into());
        assert_eq!(up(&c).save_error, "비교 사진을 저장하지 못했습니다: [Errno 28] No space left on device");
        assert_eq!(lock(&h.lines).len(), 3, "사진을 못 써도 기록 줄은 남긴다");
        lock(&h.cfg).save_images = false;
        let before = lock(&h.photos).len();
        assert_eq!(up(&c).save_error, "");
        assert_eq!(lock(&h.photos).len(), before);
        *lock(&h.append_error) = Some("[Errno 13] Permission denied".into());
        let j = up(&c);
        assert_eq!((j.save_error.as_str(), j.status.as_str()), ("비교 기록을 저장하지 못했습니다: [Errno 13] Permission denied", "done"));
    }

    #[test]
    fn release_frees_models_and_waits_for_running_job() {
        let h = FakeHost::new("release");
        let c = Comparer::new();
        run_once(&c, &h, "current", &["a.rknn", "b.rknn"], 1);
        assert_eq!((c.loaded(), h.alive.load(Ordering::SeqCst)), (names(&["a.rknn", "b.rknn"]), 2));
        assert!(c.release());
        assert_eq!((c.loaded().len(), h.alive.load(Ordering::SeqCst)), (0, 0), "내리면 모델이 정말 없어진다");
        assert!(c.release(), "내릴 것이 없어도 된다");
        let (_, src) = c.begin(&*h, &*h, "current", &names(&["a.rknn"]), &Py::Int(1), None).unwrap();
        assert!(!c.release());
        c.run(&*h, src);
        assert_eq!(h.alive.load(Ordering::SeqCst), 0, "미뤄 둔 내리기를 끝난 뒤에 했다");
        let (_, src) = c.begin(&*h, &*h, "current", &names(&["a.rknn"]), &Py::Int(1), None).unwrap();
        assert!(!c.release());
        c.run(&*h, src);
        let (_, src) = c.begin(&*h, &*h, "current", &names(&["a.rknn"]), &Py::Int(1), None).unwrap();
        c.run(&*h, src);
        assert_eq!(h.alive.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn idle_release_follows_the_clock() {
        let h = FakeHost::new("idle");
        let c = Comparer::new();
        assert!(!c.tick(1e9), "올려 둔 것이 없으면 아무 일도 없다");
        run_once(&c, &h, "current", &["a.rknn", "b.rknn"], 1);
        let end = h.mono();
        assert!(!c.tick(end + 600.0), "600초까지는 그대로");
        assert_eq!(h.alive.load(Ordering::SeqCst), 2);
        assert!(c.tick(end + 600.5));
        assert_eq!((h.alive.load(Ordering::SeqCst), c.loaded().len()), (0, 0));
        h.advance(5000.0);
        run_once(&c, &h, "current", &["a.rknn"], 1);
        assert!(!c.tick(h.mono() + 599.0));
        assert_eq!(h.alive.load(Ordering::SeqCst), 1);
        let (_, src) = c.begin(&*h, &*h, "current", &names(&["a.rknn"]), &Py::Int(1), None).unwrap();
        assert!(!c.tick(h.mono() + 10_000.0));
        assert_eq!(h.alive.load(Ordering::SeqCst), 1);
        c.run(&*h, src);
    }

    #[test]
    fn job_after_long_rest_keeps_its_models() {
        let h = FakeHost::new("rest");
        let c = Comparer::new();
        run_once(&c, &h, "current", &["a.rknn"], 1);
        h.advance(5000.0);
        let (_, src) = c.begin(&*h, &*h, "current", &names(&["a.rknn"]), &Py::Int(1), None).unwrap();
        assert!(!c.tick(h.mono() + 31.0));
        c.run(&*h, src);
        assert_eq!((c.loaded(), h.alive.load(Ordering::SeqCst)), (names(&["a.rknn"]), 1), "끝난 뒤에 내리기가 예약돼 있으면 안 된다");
    }

    fn make_check(h: &FakeHost, labels: &str, files: &[&str]) {
        let d = h.dir.join("check");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("labels.json"), labels).unwrap();
        let jpg = crate::inspector::pic::encode_jpg(&picture(1440, 1080), 80).unwrap();
        for f in files {
            std::fs::write(d.join(f), &jpg).unwrap();
        }
    }

    #[test]
    fn bench_scores_photos() {
        let h = FakeHost::new("bench");
        let c = Comparer::new();
        let labels = r#"{"001": {"boxes": [{"box": [80, 80, 120, 120]}, {"box": [280, 80, 320, 120]}]}, "009": {"boxes": []}, "004": {"in_noted_score": false, "boxes": [{"box": [0, 0, 10, 10]}]}}"#;
        make_check(&h, labels, &["사진 001.jpg", "사진 004.jpeg", "._사진 001.jpg"]);
        let j = run_once(&c, &h, "bench", &["a.rknn", "c.rknn", "b.rknn"], 1);
        assert_eq!((j.status.as_str(), j.error.as_str()), ("done", ""));
        assert_eq!((j.label.as_str(), j.photos.clone(), j.total, j.done), (calc::BENCH_LABEL, names(&["001", "004"]), 6, 6));
        assert_eq!((j.size, j.reference.as_str(), j.base.as_str()), (None, "", ""));
        let a = &j.results[0];
        assert_eq!((a.at("hits").as_int(), a.at("n").as_int(), a.at("extra").as_int()), (Some(2), Some(3), Some(2)));
        assert_eq!((a.at("noted_set").as_str(), a.at("same_as_noted")), (Some("2/2 잘못 0"), &Py::Bool(true)));
        assert_eq!(dumps(a.at("cells").as_list().unwrap().first().unwrap()), r#"{"photo": "001", "hits": 2, "n": 2, "extra": 0, "ms": 200, "img": "/api/compare/img/1/b0_0.jpg"}"#);
        assert_eq!((a.at("ms"), a.at("infer"), a.at("load_ms").as_int()), (&Py::Float(200.0), &Py::Float(198.0), Some(700)));
        let bad = &j.results[1];
        assert_eq!((bad.at("error").as_str(), bad.at("cells").as_list().map(<[Py]>::len), bad.at("ms")), (Some("추론 실패"), Some(0), &Py::Null), "오류 난 모델은 그 뒤로 돌지 않는다");
        let b = &j.results[2];
        assert_eq!((b.at("hits").as_int(), b.at("extra").as_int(), b.at("noted_set").as_str(), b.at("same_as_noted")), (Some(1), Some(3), Some("1/2 잘못 1"), &Py::Bool(false)));
        assert_eq!(crate::inspector::pic::photo_size(&c.image("1", "b0_2").unwrap()), Some((720, 540)));
        assert_eq!(c.image("1", "b0_2"), c.image("1", "b0"));
        let pics = c.pics("1").unwrap();
        assert_eq!(pics.at("pics").as_dict().unwrap().keys().collect::<Vec<_>>(), vec!["b0_0", "b0_2", "b1_0", "b1_2"]);
        assert_eq!(pics.at("pics").at("b0_0").at("shapes").as_list().map(<[Py]>::len), Some(10));
        assert!(lock(&h.photos).is_empty());
        let line = loads(lock(&h.lines)[0].1.trim_end()).unwrap();
        assert_eq!((line.at("kind").as_str(), line.at("image").as_str(), dumps(line.at("photos"))), (Some("bench"), Some(""), r#"["001", "004"]"#.to_string()));
        assert_eq!(dumps(line.at("results").as_list().unwrap()[0].at("cells").as_list().unwrap().first().unwrap()), r#"{"photo": "001", "hits": 2, "n": 2, "extra": 0, "ms": 200}"#);
    }

    #[test]
    fn bench_without_photos_is_an_error_job() {
        let h = FakeHost::new("benchbad");
        let c = Comparer::new();
        make_check(&h, r#"{"001": {"boxes": []}}"#, &[]);
        let j = run_once(&c, &h, "bench", &["a.rknn"], 1);
        assert_eq!((j.status.as_str(), j.step.as_str()), ("error", "오류"));
        assert!(j.error.starts_with("비교 오류: 정답 사진이 없습니다: "), "{}", j.error);
        assert_eq!(loads(lock(&h.lines)[0].1.trim_end()).unwrap().at("status").as_str(), Some("error"), "오류도 기록에 남긴다");
        assert!(!c.busy());
        make_check(&h, "{깨진", &[]);
        let j = run_once(&c, &h, "bench", &["a.rknn"], 1);
        assert!(j.error.starts_with("비교 오류: labels.json 을 읽을 수 없습니다"), "{}", j.error);
    }

    #[test]
    fn bench_error_at_a_later_photo_keeps_earlier_rows() {
        let h = FakeHost::new("benchlate");
        let c = Comparer::new();
        let good = r#"{"boxes": [{"box": [80, 80, 120, 120]}]}"#;
        make_check(&h, &format!(r#"{{"001": {good}, "004": {{"in_noted_score": false}}, "008": {good}}}"#), &["사진 001.jpg", "사진 004.jpg", "사진 008.jpg"]);
        let j = run_once(&c, &h, "bench", &["a.rknn", "b.rknn"], 1);
        assert_eq!((j.status.as_str(), j.error.as_str()), ("error", "비교 오류: labels.json 의 004 정답 상자가 잘못됐습니다"));
        assert_eq!((j.photos.clone(), j.total, j.done), (names(&["001", "004", "008"]), 6, 2), "사진 목록과 할 일 수는 그대로, 한 일은 첫 사진까지");
        let cells = |j: &Job| j.results.iter().map(|r| r.at("cells").as_list().map_or(0, <[Py]>::len)).collect::<Vec<_>>();
        assert_eq!((j.results.len(), cells(&j)), (2, vec![1, 1]));
        assert_eq!(j.results[0].at("hits").as_int(), Some(1));
        let line = loads(lock(&h.lines)[0].1.trim_end()).unwrap();
        assert_eq!((line.at("status").as_str(), line.at("results").as_list().map(<[Py]>::len)), (Some("error"), Some(2)), "기록에도 앞 사진의 결과가 남는다");
        make_check(&h, &format!(r#"{{"001": {good}, "004": {good}}}"#), &["사진 001.jpg", "사진 004.jpg"]);
        std::fs::write(h.dir.join("check").join("사진 004.jpg"), b"not a photo").unwrap();
        let j = run_once(&c, &h, "bench", &["a.rknn", "b.rknn"], 1);
        assert!(j.error.starts_with("비교 오류: 사진을 읽을 수 없습니다: ") && j.error.ends_with("사진 004.jpg"), "{}", j.error);
        assert_eq!((j.status.as_str(), j.done, cells(&j)), ("error", 2, vec![1, 1]));
        make_check(&h, r#"{"001": 3}"#, &["사진 001.jpg"]);
        let j = run_once(&c, &h, "bench", &["a.rknn"], 1);
        assert_eq!((j.error.as_str(), j.results.len(), j.total, j.done), ("비교 오류: labels.json 의 001 정답 상자가 잘못됐습니다", 0, 1, 0));
    }

    #[test]
    fn state_json_keys_like_python() {
        let h = FakeHost::new("state");
        let c = Comparer::new();
        let st = c.state(&*h, &*h, true);
        assert_eq!(st.as_dict().unwrap().keys().collect::<Vec<_>>(), vec!["job", "models", "info", "active", "loaded", "idle_release", "busy", "has_last", "check_dir", "conf", "camera", "camera_ok", "reference", "can_control"]);
        assert!(st.at("job").is_null());
        assert_eq!(dumps(st.at("info").at("b.rknn")), r#"{"tier": "기본", "baseline_800x608": "2/2 잘못 0"}"#);
        assert_eq!((st.at("idle_release").as_int(), st.at("busy"), st.at("has_last"), st.at("check_dir").as_str()), (Some(600), &Py::Bool(false), &Py::Bool(false), Some("")));
        assert_eq!((st.at("reference").as_str(), st.at("camera").as_str()), (Some("나사 자리: PART-01 1면"), Some("사진 폴더 1/6: cam_01.jpg")));
        run_once(&c, &h, "current", &["b.rknn", "a.rknn"], 1);
        make_check(&h, "{}", &[]);
        let st = c.state(&*h, &*h, true);
        assert_eq!(dumps(st.at("loaded")), r#"["a.rknn", "b.rknn"]"#, "이름 차례");
        assert_eq!(st.at("job").at("id").as_int(), Some(1));
        assert_eq!(st.at("check_dir").as_str(), Some(h.dir.join("check").to_string_lossy().as_ref()));
    }

    #[test]
    fn poisoned_lock_does_not_stop_the_comparer() {
        let h = FakeHost::new("poison");
        let c = Arc::new(Comparer::new());
        let c2 = Arc::clone(&c);
        let _ = std::thread::spawn(move || {
            let _g = c2.inner.lock().unwrap();
            panic!("일부러");
        })
        .join();
        assert!(c.inner.is_poisoned());
        let j = run_once(&c, &h, "current", &["a.rknn"], 1);
        assert_eq!(j.status, "done");
    }

    #[test]
    fn start_runs_in_a_thread() {
        let h = FakeHost::new("thread");
        let c = Arc::new(Comparer::new());
        let host: Arc<dyn Host> = h.clone();
        let id = c.start(host, &*h, "current", &names(&["a.rknn"]), &Py::Int(2), None).unwrap();
        assert_eq!(id, 1);
        let t = std::time::Instant::now();
        while c.busy() && t.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(c.job().unwrap().status, "done");
        assert!(c.release());
    }

    fn wait_npu(h: &FakeHost, n: usize) {
        let t = Instant::now();
        while h.npu.load(Ordering::SeqCst) < n && t.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(h.npu.load(Ordering::SeqCst) >= n, "비교 스레드가 NPU 까지 오지 않았다");
    }

    #[test]
    fn stop_cancels_a_running_frame_job_and_waits_for_it() {
        let h = FakeHost::new("stopframe");
        let c = Arc::new(Comparer::new());
        let host: Arc<dyn Host> = h.clone();
        h.allow(Some(0));
        c.start(host, &*h, "current", &names(&["a.rknn", "b.rknn"]), &Py::Int(3), None).unwrap();
        wait_npu(&h, 1);
        assert!(c.busy() && !c.cancelled());
        c.ask_stop();
        assert!(c.cancelled() && c.busy(), "알리기만 하고 기다리지 않는다");
        h.allow(None);
        assert!(c.stop(Duration::from_secs(20)), "비교 스레드가 끝날 때까지 기다린다");
        assert!(!c.busy());
        let j = c.job().unwrap();
        assert_eq!((j.status.as_str(), j.step.as_str(), j.error.as_str()), ("error", "오류", "비교 오류: 프로그램을 끝내는 중이라 비교를 그만두었습니다"));
        assert_eq!(j.error, format!("비교 오류: {CANCEL_TEXT}"));
        assert_eq!((j.done, j.total, j.results.len()), (1, 2, 1));
        assert_eq!((j.results[0].at("model").as_str(), j.results[0].at("error").as_str(), j.results[0].at("ms")), (Some("a.rknn"), Some(CANCEL_TEXT), &Py::Null));
        assert_eq!(h.npu.load(Ordering::SeqCst), 1, "첫 추론 뒤로 NPU 를 쓰지 않았다 (둘째 모델은 읽지도 않는다)");
        assert_eq!(h.alive.load(Ordering::SeqCst), 0, "올려 둔 모델을 내렸다");
        assert!(lock(&h.lines).is_empty() && lock(&h.photos).is_empty(), "그만둔 비교는 기록도 사진도 남기지 않는다");
        assert!(lock(&c.worker).is_none() && lock(&c.watcher).is_none(), "두 스레드를 다 거두었다");
        assert!(c.stop(Duration::ZERO), "또 불러도 된다");
    }

    #[test]
    fn ending_reads_the_stop_request_once_for_error_and_record() {
        assert_eq!(ending(Ok(()), false), (None, true));
        assert_eq!(ending(Ok(()), true), (Some(format!("비교 오류: {CANCEL_TEXT}")), false));
        assert_eq!(ending(Err("labels.json 없음".into()), false), (Some("비교 오류: labels.json 없음".into()), true));
        assert_eq!(ending(Err(CANCEL_TEXT.into()), true), (Some(format!("비교 오류: {CANCEL_TEXT}")), false));
        assert_eq!(ending(Err("다른 오류".into()), true), (Some("비교 오류: 다른 오류".into()), false));
        for out in [Ok(()), Err("x".to_string())] {
            for stopped in [false, true] {
                let (error, keep) = ending(out.clone(), stopped);
                assert!(error.is_some() || keep, "{out:?} {stopped}");
            }
        }
    }

    #[test]
    fn a_stop_after_the_last_step_leaves_no_job_without_error_and_without_record() {
        let h = FakeHost::new("stoplate_count");
        let c = Comparer::new();
        let j = run_once(&c, &h, "current", &["a.rknn", "b.rknn"], 3);
        assert_eq!((j.error.as_str(), lock(&h.lines).len()), ("", 1));
        let calls = h.monos.load(Ordering::SeqCst);
        let h = FakeHost::new("stoplate");
        let c = Arc::new(Comparer::new());
        let c2 = c.clone();
        *lock(&h.at_mono) = Some((calls - 1, Box::new(move || c2.ask_stop())));
        let j = run_once(&c, &h, "current", &["a.rknn", "b.rknn"], 3);
        assert!(c.cancelled(), "그만두라는 요청이 왔다");
        assert_eq!(h.monos.load(Ordering::SeqCst), calls, "같은 길로 끝까지 돌았다");
        assert_eq!((j.status.as_str(), j.done, j.results.len()), ("done", 2, 2));
        assert_eq!(j.error, "");
        assert_eq!(lock(&h.lines).len(), 1, "끝까지 돈 비교의 기록");
    }

    #[test]
    fn stop_cancels_between_repeats_and_between_bench_cells() {
        let h = FakeHost::new("stoprepeat");
        let c = Arc::new(Comparer::new());
        let host: Arc<dyn Host> = h.clone();
        h.allow(Some(3));
        c.start(host, &*h, "current", &names(&["a.rknn"]), &Py::Int(10), None).unwrap();
        wait_npu(&h, 4);
        c.ask_stop();
        h.allow(None);
        assert!(c.stop(Duration::from_secs(20)));
        assert_eq!(h.npu.load(Ordering::SeqCst), 4, "알린 뒤에는 하던 한 번만 마친다 (열 번 가운데 세 번)");
        assert_eq!(c.job().unwrap().error, format!("비교 오류: {CANCEL_TEXT}"));
        let h = FakeHost::new("stopbench");
        let c = Arc::new(Comparer::new());
        let host: Arc<dyn Host> = h.clone();
        let good = r#"{"boxes": [{"box": [80, 80, 120, 120]}]}"#;
        make_check(&h, &format!(r#"{{"001": {good}, "004": {good}}}"#), &["사진 001.jpg", "사진 004.jpg"]);
        h.allow(Some(0));
        c.start(host, &*h, "bench", &names(&["a.rknn", "b.rknn"]), &Py::Int(1), None).unwrap();
        wait_npu(&h, 1);
        c.ask_stop();
        h.allow(None);
        assert!(c.stop(Duration::from_secs(20)));
        let j = c.job().unwrap();
        assert_eq!((j.status.as_str(), j.error.as_str(), j.total), ("error", "비교 오류: 프로그램을 끝내는 중이라 비교를 그만두었습니다", 4));
        assert!(j.done <= 1, "한 일 {}", j.done);
        assert_eq!(h.npu.load(Ordering::SeqCst), 1);
        assert!(lock(&h.lines).is_empty(), "그만둔 채점은 기록에 남기지 않는다");
    }

    #[test]
    fn start_is_refused_after_stop() {
        let h = FakeHost::new("stopstart");
        let c = Arc::new(Comparer::new());
        assert!(c.stop(Duration::ZERO), "도는 비교가 없으면 바로 끝난다");
        let host: Arc<dyn Host> = h.clone();
        assert_eq!(c.start(host, &*h, "current", &names(&["a.rknn"]), &Py::Int(1), None), Err(STOPPED_TEXT.to_string()));
        assert_eq!(c.begin(&*h, &*h, "bench", &names(&["a.rknn"]), &Py::Int(1), None).err(), Some("프로그램을 끝내는 중입니다".to_string()));
        assert!(!c.busy() && c.job().is_none(), "비교를 열지 않았다");
        assert_eq!(h.alive.load(Ordering::SeqCst), 0);
        assert!(lock(&c.worker).is_none() && lock(&c.watcher).is_none(), "스레드를 띄우지 않았다");
    }

    #[test]
    fn stop_gives_up_after_the_wait_and_keeps_the_models() {
        let h = FakeHost::new("stopwait");
        let c = Arc::new(Comparer::new());
        let host: Arc<dyn Host> = h.clone();
        h.allow(Some(0));
        c.start(host, &*h, "current", &names(&["a.rknn"]), &Py::Int(1), None).unwrap();
        wait_npu(&h, 1);
        let t = Instant::now();
        assert!(!c.stop(Duration::from_millis(60)), "NPU 에 걸려 있는 비교는 기다려도 끝나지 않는다");
        assert!(t.elapsed() >= Duration::from_millis(60));
        assert!(c.busy());
        assert_eq!(h.alive.load(Ordering::SeqCst), 1, "쓰는 중일 수 있는 모델은 내리지 않는다");
        h.allow(None);
        assert!(c.stop(Duration::from_secs(20)), "다시 부르면 마저 기다린다");
        assert_eq!(h.alive.load(Ordering::SeqCst), 0);
        assert!(!c.busy());
    }

    #[test]
    fn stop_after_a_finished_job_drops_models_and_ends_the_watcher() {
        let h = FakeHost::new("stopidle");
        let c = Arc::new(Comparer::new());
        let host: Arc<dyn Host> = h.clone();
        c.start(host, &*h, "current", &names(&["a.rknn", "b.rknn"]), &Py::Int(1), None).unwrap();
        let t = Instant::now();
        while c.busy() && t.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(c.job().unwrap().status, "done");
        assert_eq!(h.alive.load(Ordering::SeqCst), 2);
        assert!(lock(&c.watcher).is_some(), "지킴이가 돌고 있다");
        assert!(c.stop(Duration::from_secs(20)));
        assert_eq!(h.alive.load(Ordering::SeqCst), 0);
        assert!(lock(&c.watcher).is_none(), "지킴이가 끝났다 (끝나지 않았으면 stop 이 돌아오지 않는다)");
        assert_eq!(lock(&h.lines).len(), 1, "끝난 비교의 기록은 그대로다");
        assert_eq!(c.job().unwrap().status, "done", "끝난 비교의 결과는 그대로 보인다");
    }
}
