//! 모델 비교와 검사기를 잇는 부분.
//! NPU 모델 올리기, 카메라 화면과 면 정의 넘기기, 비교 요청(/api/compare...) 처리, 결과 저장.

use super::{Clock, Core, Inspector, Loaded, Options, lock, os_text};
use crate::inspector::conv::reference_of;
use crate::inspector::logic::{err, ok_with};
use crate::inspector::pic::label_box;
use crate::inspector::query::Query;
use screw_rs::compare::calc;
use screw_rs::compare::ui;
use screw_rs::compare::{Config, Front, Host, Looked, Model};
use screw_rs::cv::Image;
use screw_rs::detect::Detector;
use screw_rs::draw::{self, DrawMark};
use screw_rs::gui::Action;
use screw_rs::inspect::{self, Reference};
use screw_rs::model::Det;
use screw_rs::store::{self, DateTime, Dict, Error as StoreError, Py, py_str};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Npu(Detector);

impl Model for Npu {
    fn backend(&self) -> String {
        "rknn(NPU)".into()
    }
    fn warm(&mut self) -> Result<(), String> {
        let (w, h) = (self.0.w, self.0.h);
        self.0.detect(&Image { w, h, bgr: vec![0; w * h * 3] }).map(|_| ())
    }
    fn detect(&mut self, img: &Image, conf: f64) -> Result<(Vec<Det>, [Option<f64>; 3]), String> {
        self.0.conf = conf as f32;
        let dets = self.0.detect(img)?;
        let t = &self.0.timing;
        Ok((dets, [Some(t.pre), Some(t.infer), Some(t.post)]))
    }
}

pub(super) struct InsHost {
    pub(super) core: Arc<Mutex<Core>>,
    pub(super) det: Arc<Mutex<Option<Loaded>>>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) o: Options,
}

pub(super) fn ui_load(file: &Path) -> ui::Ui {
    ui::parse(std::fs::read_to_string(file).ok().as_deref())
}

pub(super) fn ui_save(file: &Path, change: &Py) -> bool {
    let old = std::fs::read_to_string(file).ok();
    match ui::merged(old.as_deref(), change) {
        Some(text) => match store::write_atomic(file, text.as_bytes(), false) {
            Ok(()) => true,
            Err(e) => {
                store::log_error("디버그 화면에서 고른 것을 저장하지 못했습니다", &e);
                false
            }
        },
        None => false,
    }
}

pub(super) fn check_dirs(settings: &Path) -> Vec<PathBuf> {
    let here = settings.parent().map(Path::to_path_buf).unwrap_or_default();
    let up = here.parent().map(|p| p.join("check"));
    std::iter::once(here.join("check")).chain(up).collect()
}

impl InsHost {
    fn records_dir(&self) -> PathBuf {
        lock(&self.core).store.root.clone()
    }
}

impl Host for InsHost {
    fn now(&self) -> DateTime {
        self.clock.now()
    }
    fn mono(&self) -> f64 {
        self.clock.mono()
    }
    fn config(&self) -> Config {
        let c = lock(&self.core);
        let s = &c.settings.data;
        Config { models: c.settings.models(), models_dir: PathBuf::from(&s.models_dir), active: c.model_name.clone(), conf: s.conf, tolerance: s.tolerance, save_images: s.save_images, check_dirs: check_dirs(&c.settings.path) }
    }
    fn load(&self, path: &Path, conf: f64) -> Result<Box<dyn Model>, String> {
        if path.extension().is_some_and(|e| e == "onnx") {
            return Err("CPU 모델(.onnx)은 이 프로그램에서 돌릴 수 없습니다".into());
        }
        Ok(Box::new(Npu(Detector::new(&path.to_string_lossy(), conf as f32)?)))
    }
    fn npu(&self, f: &mut dyn FnMut()) {
        let _g = lock(&self.det);
        f()
    }
    fn look(&self, dets: &[Det], img: &Image, reference: Option<&Reference>, s: f64, small: (usize, usize)) -> Result<Looked, String> {
        let (si, reader, recognize) = {
            let c = lock(&self.core);
            (c.settings.data.inspect(), c.settings.data.line_reader(), c.settings.data.recognize())
        };
        let pen = screw_rs::angle::pen(inspect::pen_name(&si)).unwrap_or(screw_rs::angle::Pen::White);
        let (marks, sum) = recognize.count(
            |d| screw_rs::penline::measure_pen(reader, img, d.x, d.y, d.r, &pen, &self.o.angle),
            |read| inspect::measure_screws_with(&self.o.inspect, dets, img.w, img.h, &si, reference, None, read),
        );
        let scaled: Vec<DrawMark> = marks.iter().map(|m| DrawMark { kind: m.kind, x: m.det.x * s, y: m.det.y * s, r: m.det.r * s }).collect();
        let shapes = draw::scene(&self.o.draw, &scaled, &sum.labels, &[], small.0, small.1, Some(&label_box))?;
        Ok(Looked { basis: sum.basis, expected: sum.expected, no_lines: !recognize.lines(), read: sum.read, unread: sum.unread, max_angle: sum.max_angle, matched: sum.found, ignored: sum.ignored, shapes })
    }
    fn make_day(&self, day: &str) -> Result<(), String> {
        store::mkdir_p(&self.records_dir().join(day)).map_err(|w| w.py_text())
    }
    fn save_photo(&self, day: &str, name: &str, jpg: &[u8]) -> Result<String, String> {
        let mut c = lock(&self.core);
        let limit = Py::Float(c.settings.data.records_max_gb);
        c.store.put_photo(day, name, jpg, &limit).map_err(|e| photo_fail_text(&e))
    }
    fn append(&self, day: &str, line: &str) -> Result<(), String> {
        let dir = self.records_dir().join(day);
        store::mkdir_p(&dir).map_err(|w| w.py_text())?;
        let file = dir.join("compare.jsonl");
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(&file).map_err(|e| store::py_os_text(&e, &store::OsStep::Open(file.clone())))?;
        f.write_all(line.as_bytes()).map_err(|e| os_text(&e))
    }
}

fn photo_fail_text(e: &StoreError) -> String {
    match e {
        StoreError::Os(w) => w.py_text(),
        StoreError::Io(e) if e.raw_os_error().is_some() => os_text(e),
        other => other.to_string(),
    }
}

struct Now<'a>(&'a Inspector);

impl Front for Now<'_> {
    fn camera(&self) -> (String, bool) {
        (self.0.cam.status(), self.0.cam.ok())
    }
    fn frame(&self) -> Option<Arc<Image>> {
        let (img, _, t) = self.0.cam.latest_at(u64::MAX);
        let max_age = lock(&self.0.core).settings.data.max_frame_age;
        img.filter(|_| !super::too_old(self.0.cam.still(), t.map(|t| t.elapsed().as_secs_f64()), max_age))
    }
    fn reference(&self, of: Option<&[Py; 2]>) -> (Option<Reference>, String) {
        let mut c = lock(&self.0.core);
        let (code, face) = match of {
            Some([code, face]) => (py_str(code), face.clone()),
            None => {
                let (code, _, face) = self.0.now_face(&mut c);
                (code, Py::from(face))
            }
        };
        let use_reference = c.settings.data.use_reference;
        let face_text = py_str(&face);
        if !use_reference {
            return (None, calc::reference_text(&code, &face_text, false, false, None));
        }
        let r = c.refs.get(&code, &face).and_then(|r| reference_of(&r));
        let points = c.refs.face(&code, &face).map(|d| d.points);
        let text = calc::reference_text(&code, &face_text, true, r.is_some(), points);
        (r, text)
    }
}

fn models_of(q: &Query) -> Vec<String> {
    q.first("models").unwrap_or("").split(',').filter(|m| !m.is_empty()).map(str::to_string).collect()
}

fn started(out: Result<u64, String>) -> (Py, u16) {
    match out {
        Ok(id) => (ok_with(vec![("id", Py::Int(id as i128))]), 200),
        Err(e) => (err(e), 400),
    }
}

pub(super) fn start_request(body: &Py) -> Result<(String, Vec<String>, Py), (Py, u16)> {
    let Some(d) = body.as_dict() else { return Err((err(super::logic::BAD_REQUEST_TEXT), 400)) };
    let models = match d.at("models") {
        Py::List(v) => v.iter().map(py_str).collect(),
        m if !m.truthy() => vec![],
        _ => return Err((err("모델 목록이 잘못됐습니다"), 400)),
    };
    let kind = d.get("kind").map(py_str).unwrap_or_default();
    Ok((kind, models, d.get("repeat").cloned().unwrap_or(Py::Int(1))))
}

impl Inspector {
    fn compare_host(&self) -> Arc<InsHost> {
        Arc::new(InsHost { core: Arc::clone(&self.core), det: Arc::clone(&self.det), clock: Arc::clone(&self.clock), o: self.o.clone() })
    }

    pub(super) fn compare_remember(&self, img: &Arc<Image>, res: &Dict) {
        self.cmp.remember(img, res);
    }

    pub(super) fn compare_act(&self, path: &str, q: &Query, a: &Action) -> (Py, u16) {
        let host = self.compare_host();
        let data = a.body.as_dict();
        match path {
            "/api/compare" if a.body.is_null() => (self.cmp.state(&*host, &Now(self), true), 200),
            "/api/compare" => match start_request(&a.body) {
                Err(e) => e,
                Ok((kind, models, repeat)) => started(self.cmp.start(host, &Now(self), &kind, &models, &repeat, None)),
            },
            "/api/compare/upload" => {
                let Some(d) = data else { return (err(super::logic::BAD_REQUEST_TEXT), 400) };
                match self.uploaded(d, q.first("name")) {
                    Err(e) => e,
                    Ok(up) => started(self.cmp.start(host, &Now(self), "upload", &models_of(q), &Py::from(q.first("repeat").unwrap_or("1")), Some(up))),
                }
            }
            "/api/compare/release" => (Py::Dict(Dict(vec![("ok".into(), self.cmp.release().into())])), 200),
            "/api/compare/ui" => {
                let file = lock(&self.core).settings.path.with_file_name(ui::FILE);
                if a.body.is_null() { (ui::reply(&ui_load(&file)), 200) } else { (Py::Dict(Dict(vec![("ok".into(), ui_save(&file, &a.body).into())])), 200) }
            }
            p => match p.strip_prefix("/api/compare/shapes/").and_then(|id| self.cmp.pics(id)) {
                Some(pics) => (pics, 200),
                None => (err("그 비교가 없습니다"), 404),
            },
        }
    }

    pub(super) fn compare_bytes(&self, path: &str) -> Option<Vec<u8>> {
        let mut parts = path.strip_prefix("/api/compare/img/")?.split('/');
        let (id, file, None) = (parts.next()?, parts.next()?, parts.next()) else { return None };
        self.cmp.image(id, file.strip_suffix(".jpg")?).map(|b| b.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use screw_rs::store::{dumps, loads};

    #[test]
    fn ui_file_load_and_save() {
        let dir = std::env::temp_dir().join(format!("screw_rs_compare_ui_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(ui::FILE);
        assert_eq!(ui_load(&file), ui::Ui::default(), "파일이 없다");
        assert!(!ui_save(&file, &loads(r#"{"repeat": 7}"#).unwrap()));
        assert!(!file.exists(), "받을 수 없는 값으로는 파일을 만들지 않는다");
        assert!(ui_save(&file, &loads(r#"{"models": ["b.rknn", "기준 모델.rknn"]}"#).unwrap()));
        assert!(ui_save(&file, &loads(r#"{"repeat": 10}"#).unwrap()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"cmp.models": ["b.rknn", "기준 모델.rknn"], "cmp.repeat": "10"}"#);
        assert_eq!(ui_load(&file), ui::Ui { models: Some(vec!["b.rknn".into(), "기준 모델.rknn".into()]), repeat: 10 });
        assert!(!dir.join(format!("{}.tmp", ui::FILE)).exists(), "임시 파일이 남지 않는다");
        assert!(!ui_save(&file, &loads(r#"{"models": 3}"#).unwrap()));
        assert_eq!(ui_load(&file).repeat, 10, "거절한 값은 파일을 바꾸지 않는다");
        std::fs::write(&file, b"{\xff\xfe").unwrap();
        assert_eq!(ui_load(&file), ui::Ui::default());
        assert!(ui_save(&file, &loads(r#"{"repeat": 5}"#).unwrap()));
        assert_eq!(ui_load(&file), ui::Ui { models: None, repeat: 5 });
        assert!(!ui_save(&dir.join("없는 폴더").join(ui::FILE), &loads(r#"{"repeat": 5}"#).unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn photo_fail_text_like_python_str() {
        use screw_rs::store::{OsStep, WriteError};
        let os = |n: i32, step: OsStep| StoreError::Os(WriteError { step, err: std::io::Error::from_raw_os_error(n) });
        assert_eq!(photo_fail_text(&os(libc::EACCES, OsStep::Open(PathBuf::from("/r/2024-10-07/compare_1.jpg.tmp")))), "[Errno 13] Permission denied: '/r/2024-10-07/compare_1.jpg.tmp'");
        assert_eq!(photo_fail_text(&os(libc::ENOSPC, OsStep::Write)), "[Errno 28] No space left on device");
        assert_eq!(photo_fail_text(&StoreError::Io(std::io::Error::from_raw_os_error(libc::EACCES))), "[Errno 13] Permission denied");
        assert_eq!(photo_fail_text(&StoreError::Io(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "같은 이름의 사진이 이미 있습니다: a.jpg"))), "같은 이름의 사진이 이미 있습니다: a.jpg");
        assert_eq!(photo_fail_text(&StoreError::Value("사진 이름이 잘못됐습니다: x/y".into())), "사진 이름이 잘못됐습니다: x/y");
    }

    #[test]
    fn start_request_like_python() {
        let ask = |t: &str| start_request(&loads(t).unwrap());
        let refused = |t: &str| ask(t).map_err(|(b, code)| (dumps(&b), code)).unwrap_err();
        assert_eq!(ask(r#"{"kind": "current", "models": ["a", 3], "repeat": "2"}"#), Ok(("current".into(), vec!["a".into(), "3".into()], Py::Str("2".into()))));
        assert_eq!(ask(r#"{"models": ["a"]}"#), Ok((String::new(), vec!["a".into()], Py::Int(1))), "kind 가 없으면 빈 글, 반복은 1");
        assert_eq!(ask(r#"{"repeat": 3}"#), Ok((String::new(), vec![], Py::Int(3))));
        assert_eq!(ask(r#"{"kind": null, "models": null}"#), Ok(("None".into(), vec![], Py::Int(1))), "파이썬 str(None), None or []");
        assert_eq!(ask(r#"{"kind": "bench", "models": ""}"#).map(|r| r.1), Ok(vec![]));
        assert_eq!(refused(r#"{"kind": "current", "models": "a"}"#), (r#"{"error": "모델 목록이 잘못됐습니다"}"#.to_string(), 400));
        assert_eq!(refused(r#"{"models": {"a": 1}}"#).1, 400);
        assert_eq!(refused("[1]"), (r#"{"error": "잘못된 요청입니다"}"#.to_string(), 400), "사전 꼴이 아닌 본문");
        assert_eq!(refused(r#""current""#).1, 400);
        assert_eq!(ask("{}"), Ok((String::new(), vec![], Py::Int(1))), "아주 빈 본문도 파이썬처럼 그대로 넘긴다 (없는 주소 404 가 아니다)");
    }
}
