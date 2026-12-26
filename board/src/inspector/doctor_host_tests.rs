//! doctor_host 의 시험.
//! 가짜 /sys 폴더로 USB 와 보드 값 읽기를 보고, 저장 폴더 검사, 자동 점검의 답,
//! 시험 검사와 기록 확인, 끝낼 때 쓰는 파일을 본다.

use super::super::{Asked, Frames, HandFrames, Held, Options, Photo, SystemClock, lock};
use super::*;
use screw_rs::cv::Image;
use screw_rs::doctor::GIB;
use screw_rs::gui::Action;
use screw_rs::model::Det;
use screw_rs::settings::SettingsFile;
use screw_rs::store::{DateTime, dumps, loads};
use screw_rs::tuning::Tuner;
use serde_json::Value;

const PATHS: [&str; 9] = [
    "/api/doctor/open",
    "/api/doctor/auto",
    "/api/doctor/look",
    "/api/doctor/test/start",
    "/api/doctor/test",
    "/api/doctor/pick",
    "/api/doctor/drop",
    "/api/doctor/finish",
    "/api/doctor/close",
];

struct Cam(Arc<HandFrames>, Option<Arc<Tuner>>);
impl Frames for Cam {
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
        self.1.clone()
    }
}

struct Rig {
    ins: Inspector,
    frames: Arc<HandFrames>,
    tuner: Option<Arc<Tuner>>,
    b: PathBuf,
    text: String,
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn base(name: &str) -> PathBuf {
    let b = std::env::temp_dir().join(format!("screw_doctor_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&b);
    std::fs::create_dir_all(b.join("records")).unwrap();
    b
}

fn rig(name: &str, key: Option<&str>, tunable: bool) -> Rig {
    let b = base(name);
    std::fs::write(b.join("products.json"), "{\n \"current\": \"PART-01\",\n \"products\": [\n  {\n   \"code\": \"PART-01\",\n   \"name\": \"Part 01\",\n   \"note\": \"\",\n   \"faces\": 5\n  }\n ]\n}\n").unwrap();
    let file = b.join("settings.json");
    let extra = key.map_or(String::new(), |k| format!(", \"setup_check\": \"{k}\""));
    std::fs::write(&file, format!("{{\"records_dir\": \"{}\"{extra}}}", s(&b.join("records")))).unwrap();
    let sf = SettingsFile::open(&file, &b).unwrap();
    sf.save().unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let frames = Arc::new(HandFrames::new(true));
    let tuner = tunable.then(|| Arc::new(Tuner::default()));
    let ins = Inspector::new(sf, Box::new(Cam(Arc::clone(&frames), tuner.clone())), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() });
    let t0 = Instant::now();
    while Arc::strong_count(&ins.core) > 1 {
        assert!(t0.elapsed() < std::time::Duration::from_secs(30), "face-warm 이 끝나지 않는다");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    lock(&ins.core).store.free = |_| Some(10 * GIB);
    Rig { ins, frames, tuner, b, text }
}

fn act(ins: &Inspector, path: &str, body: &str) -> (Py, u16) {
    ins.act_status(&Action::new(path, loads(body).unwrap()))
}

fn done(r: Rig) {
    let b = r.b.clone();
    drop(r);
    std::fs::remove_dir_all(&b).unwrap();
}

fn snapshot(root: &Path) -> Vec<(String, u64)> {
    let mut out = vec![];
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                todo.push(e.path());
            } else {
                out.push((s(e.path().strip_prefix(root).unwrap()), m.len()));
            }
        }
    }
    out.sort();
    out
}

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn sysfs(b: &Path, name: &str, cams: &[(&str, &str)]) -> PathBuf {
    let sys = b.join(name);
    put(&sys, AUTOSUSPEND_FILE, "-1\n");
    put(&sys, "devices/system/cpu/cpufreq/policy0/scaling_governor", "performance\n");
    put(&sys, "devices/system/cpu/cpufreq/policy4/scaling_governor", "performance\n");
    put(&sys, "bus/usb/devices/1-1/idVendor", "1d6b\n");
    put(&sys, "bus/usb/devices/1-1/speed", "480\n");
    put(&sys, "bus/usb/devices/3-1.4:1.0/bInterfaceClass", "ff\n");
    std::fs::create_dir_all(sys.join("bus/usb/devices/usb6")).unwrap();
    for (dev, speed) in cams {
        put(&sys, &format!("bus/usb/devices/{dev}/idVendor"), "2676\n");
        put(&sys, &format!("bus/usb/devices/{dev}/speed"), &format!("{speed}\n"));
        put(&sys, &format!("bus/usb/devices/{dev}/power/control"), "on\n");
    }
    sys
}

fn grey(w: usize, h: usize, v: u8) -> Image {
    Image { w, h, bgr: vec![v; w * h * 3] }
}

fn shot(r: &Rig, face: i64, screws: &[(f64, f64, f64, &str)], img: &Image) -> Py {
    let mut c = lock(&r.ins.core);
    let (code, n, _) = r.ins.now_face(&mut c);
    let t = DateTime::now_local();
    let list: Vec<Py> = screws
        .iter()
        .enumerate()
        .map(|(k, q)| loads(&format!(r#"{{"n": {}, "x": {}, "y": {}, "r": {}, "status": "{}", "conf": 0.9}}"#, k + 1, q.0.round() as i64, q.1.round() as i64, q.2.round() as i64, q.3)).unwrap())
        .collect();
    let found = screws.iter().filter(|q| q.3 != "missing").count() as i64;
    let read = screws.iter().filter(|q| q.3 == "ok").count() as i64;
    let mut res = Dict(vec![
        ("time".into(), format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second).into()),
        ("product".into(), code.into()),
        ("face".into(), face.into()),
        ("faces".into(), n.into()),
        ("found".into(), found.into()),
        ("expected".into(), (screws.len() as i64).into()),
        ("read".into(), read.into()),
        ("screws".into(), Py::List(list)),
        ("size".into(), Py::List(vec![img.w.into(), img.h.into()])),
        ("face_by".into(), "auto".into()),
        ("face_best".into(), face.into()),
        ("face_sure".into(), true.into()),
    ]);
    assert!(r.ins.record(&mut c, &mut res, &Photo { img, pre: None }).unwrap(), "{}", dumps(&Py::Dict(res.clone())));
    Py::Dict(res)
}

fn id_of(reply: &Py) -> String {
    reply.at("id").as_str().unwrap().to_string()
}

fn unit_done(ins: &Inspector) -> i128 {
    lock(&ins.core).unit.state().at("done").as_int().unwrap()
}

fn set_sys(r: &Rig, sys: &Path) {
    lock(&r.ins.doctor).as_mut().unwrap().sys = sys.to_path_buf();
}

fn light(v: &Py) -> &str {
    v.at("light").as_str().unwrap_or("")
}

fn item<'a>(reply: &'a Py, key: &str) -> &'a Py {
    reply.at("items").as_list().unwrap().iter().find(|i| i.at("key").as_str() == Some(key)).unwrap()
}

#[test]
fn key_absent_answers_the_old_404_and_writes_nothing() {
    let r = rig("absent", None, true);
    assert!(!r.ins.doctor_on());
    let before = snapshot(&r.b);
    r.frames.put(grey(8, 6, 90), "a");
    let old = act(&r.ins, "/api/nope", "{}");
    assert_eq!(old, (err("없는 주소입니다: /api/nope"), 404));
    for path in PATHS.iter().copied().chain(["/api/doctor/", "/api/doctor/zzz"]) {
        for body in ["{}", r#"{"face": 1}"#, r#"{"focus": true, "glare": true}"#] {
            assert_eq!(act(&r.ins, path, body), (err(format!("없는 주소입니다: {path}")), 404), "{path}");
        }
    }
    assert_eq!(act(&r.ins, "/api/doctor/open", "[]"), (err(logic::BAD_REQUEST_TEXT), 400));
    assert!(lock(&r.ins.doctor).is_none(), "점검은 열리지 않는다");
    assert_eq!(snapshot(&r.b), before, "파일은 하나도 생기거나 바뀌지 않는다");
    assert_eq!(std::fs::read_to_string(r.b.join("settings.json")).unwrap(), r.text);
    assert!(r.ins.state_now().at("settings").at("setup_check").is_null());
    done(r);
    let r = rig("absent_old", Some("old"), false);
    assert!(!r.ins.doctor_on());
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}"), (err("없는 주소입니다: /api/doctor/open"), 404));
    done(r);
}

#[test]
fn starting_writes_the_same_files_with_and_without_the_key() {
    let names = |r: &Rig| snapshot(&r.b).into_iter().map(|f| f.0).collect::<Vec<_>>();
    let (a, b) = (rig("files_absent", None, false), rig("files_on", Some("on"), false));
    assert_eq!(names(&a), names(&b), "켜기만 해서는 새 파일이 없다");
    assert!(!names(&b).iter().any(|n| n.starts_with("setup-")));
    done(a);
    done(b);
}

#[test]
fn key_on_opens_and_closed_requests_get_409() {
    let r = rig("on", Some("on"), false);
    assert!(r.ins.doctor_on());
    for path in &PATHS[1..] {
        assert_eq!(act(&r.ins, path, "{}"), (err(CLOSED_TEXT), 409), "{path}");
    }
    assert_eq!(act(&r.ins, "/api/doctor/zzz", "{}"), (err("없는 주소입니다: /api/doctor/zzz"), 404), "모르는 주소는 예전 글 그대로");
    let (o, code) = act(&r.ins, "/api/doctor/open", "{}");
    assert_eq!(code, 200, "{}", dumps(&o));
    assert_eq!(o.at("ok"), &Py::Bool(true));
    assert_eq!(o.at("mode").as_str(), Some("on"));
    assert_eq!(dumps(o.at("product")), r#"{"code": "PART-01", "name": "Part 01", "faces": 5}"#);
    assert_eq!(o.at("reference"), &Py::Bool(false));
    assert_eq!(o.at("date").as_str(), Some(DateTime::now_local().day_name().as_str()));
    assert_eq!(o.at("height_face").as_int(), Some(3));
    let keys: Vec<&str> = o.at("items").as_list().unwrap().iter().map(|i| i.at("key").as_str().unwrap()).collect();
    assert_eq!(keys, ["camera", "model", "product", "storage", "board", "clock"]);
    assert_eq!((light(item(&o, "camera")), item(&o, "camera").at("reason").as_str()), ("grey", Some("waiting")));
    assert_eq!(o.at("waiting"), &Py::Bool(true));
    assert_eq!(o.at("can_finish"), &Py::Bool(false));
    assert_eq!((light(item(&o, "model")), item(&o, "model").at("reason").as_str()), ("red", Some("no_npu")));
    assert_eq!((light(item(&o, "product")), item(&o, "product").at("reason").as_str(), item(&o, "product").at("num").finite_num()), ("red", Some("face_missing"), Some(1.0)));
    assert_eq!(light(item(&o, "storage")), "green");
    assert_eq!(light(item(&o, "clock")), "green");
    assert_eq!(std::fs::read_dir(r.b.join("records")).unwrap().count(), 0, "써 본 파일은 남지 않는다");
    let (a, code) = act(&r.ins, "/api/doctor/auto", "{}");
    assert_eq!((code, a.at("items").as_list().map(|l| l.len())), (200, Some(6)));
    assert_eq!(act(&r.ins, "/api/doctor/zzz", "{}").1, 404);
    assert_eq!(act(&r.ins, "/api/doctor/close", "{}"), (ok_with(vec![]), 200));
    assert_eq!(act(&r.ins, "/api/doctor/auto", "{}"), (err(CLOSED_TEXT), 409));
    assert_eq!(act(&r.ins, "/api/doctor/close", "{}"), (err(CLOSED_TEXT), 409));
    assert_eq!(std::fs::read_to_string(r.b.join("settings.json")).unwrap(), r.text, "설정 파일은 그대로");
    done(r);
}

#[test]
fn doctor_host_usb_devices_from_a_sysfs_tree() {
    let b = base("usb");
    assert_eq!(Path::new(SYS_ROOT).join(USB_DIR), Path::new(screw_rs::camera::USB_DEVICES), "카메라 살리기가 보는 곳과 같다");
    let dev = |p: &str, sp: &str| UsbDev { path: p.to_string(), speed: sp.to_string(), control: "on".to_string() };
    let cam = |usb: Vec<UsbDev>, ref_usb: Option<&str>| {
        rules::camera(&CameraIn { ok: true, fresh: true, state: rules::CamState::Normal, down_s: 0.0, basler: true, usb, ref_usb: ref_usb.map(str::to_string), frame: Some((8, 6)), face_sizes: vec![] })
    };
    let present = usb_devices(&sysfs(&b, "present", &[("3-1.4", "5000")]).join(USB_DIR));
    assert_eq!(present, [dev("3-1.4", "5000")]);
    assert_eq!(cam(present.clone(), None).light, Light::Green);
    assert_eq!(cam(present.clone(), Some("3-1.4")).light, Light::Green);
    let absent = usb_devices(&sysfs(&b, "absent", &[]).join(USB_DIR));
    assert!(absent.is_empty());
    assert_eq!(cam(absent, None).reason, "absent");
    let slow = usb_devices(&sysfs(&b, "slow", &[("3-1.4", "480")]).join(USB_DIR));
    assert_eq!(slow, [dev("3-1.4", "480")]);
    assert_eq!(cam(slow, None).reason, "usb2");
    let hub = usb_devices(&sysfs(&b, "hub", &[("3-1.4.1", "5000")]).join(USB_DIR));
    assert_eq!(hub, [dev("3-1.4.1", "5000")]);
    assert_eq!(cam(hub.clone(), Some("3-1.4")).reason, "other_port");
    assert_eq!(cam(hub, None).light, Light::Green);
    let two = sysfs(&b, "two", &[("3-1.4", "5000"), ("2-1", "5000")]);
    put(&two, "bus/usb/devices/9-1/idVendor", "2676\n");
    assert_eq!(usb_devices(&two.join(USB_DIR)), [dev("2-1", "5000"), dev("3-1.4", "5000"), UsbDev { path: "9-1".into(), speed: String::new(), control: String::new() }]);
    assert!(usb_devices(&b.join("none")).is_empty());
    std::fs::remove_dir_all(&b).unwrap();
}

#[test]
fn doctor_host_board_values_from_a_sysfs_tree() {
    let b = base("board");
    let sys = sysfs(&b, "sys", &[("3-1.4", "5000")]);
    let good = board_in(&sys, Some("3-1.4"));
    assert_eq!(good, BoardIn { autosuspend: Some("-1".into()), cam_control: Some("on".into()), governors: vec!["performance".into(), "performance".into()] });
    assert_eq!(rules::board(&good).light, Light::Green);
    assert_eq!(rules::board(&board_in(&sys, None)).reason, "usb_power");
    assert_eq!(rules::board(&board_in(&sys, Some("1-1"))).reason, "usb_power");
    put(&sys, "bus/usb/devices/3-1.4/power/control", "auto\n");
    assert_eq!(rules::board(&board_in(&sys, Some("3-1.4"))).reason, "usb_power");
    put(&sys, "bus/usb/devices/3-1.4/power/control", "on\n");
    put(&sys, "devices/system/cpu/cpufreq/policy4/scaling_governor", "ondemand\n");
    let b2 = board_in(&sys, Some("3-1.4"));
    assert_eq!(b2.governors, ["performance", "ondemand"]);
    assert_eq!(rules::board(&b2).reason, "governor");
    put(&sys, "devices/system/cpu/cpufreq/policy4/scaling_governor", "performance\n");
    put(&sys, AUTOSUSPEND_FILE, "2\n");
    assert_eq!(rules::board(&board_in(&sys, Some("3-1.4"))).reason, "autosuspend");
    let empty = board_in(&b.join("none"), Some("3-1.4"));
    assert_eq!(empty, BoardIn { autosuspend: None, cam_control: None, governors: vec![] });
    assert_eq!(rules::board(&empty).light, Light::Yellow);
    std::fs::remove_dir_all(&b).unwrap();
}

#[test]
fn doctor_host_dir_kind_and_probe_write() {
    let b = base("probe");
    let names = |d: &Path| {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    let dir = b.join("records");
    std::fs::create_dir_all(dir.join("2024-10-20")).unwrap();
    std::fs::write(dir.join("keep.txt"), b"x").unwrap();
    let before = names(&dir);
    assert_eq!(dir_kind(&dir), DirKind::Dir);
    assert!(probe_write(&dir));
    assert_eq!(names(&dir), before);
    let stale = dir.join(place::probe_name(std::process::id()));
    std::fs::write(&stale, b"old").unwrap();
    assert!(probe_write(&dir));
    assert!(!stale.exists());
    assert_eq!(names(&dir), before);
    let missing = b.join("gone/records");
    assert_eq!(dir_kind(&missing), DirKind::Missing);
    assert!(!probe_write(&missing));
    assert!(!missing.exists() && !b.join("gone").exists(), "없는 폴더는 없는 채로");
    assert_eq!(dir_kind(&dir.join("keep.txt")), DirKind::Other);
    assert!(!probe_write(&dir.join("keep.txt")));
    if unsafe { libc::geteuid() } != 0 {
        use std::os::unix::fs::PermissionsExt;
        let ro = b.join("readonly");
        std::fs::create_dir(&ro).unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert_eq!(dir_kind(&ro), DirKind::Dir);
        assert!(!probe_write(&ro));
        assert_eq!(rules::storage(&StorageIn { kind: dir_kind(&ro), writable: Some(probe_write(&ro)), free: Some(10 * GIB) }).reason, "not_writable");
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::remove_dir_all(&b).unwrap();
}

#[test]
fn doctor_host_newest_day_reads_folder_names() {
    let b = base("newest");
    let dir = b.join("records");
    assert_eq!(newest_day(&dir), None, "빈 폴더");
    for d in ["2024-10-01", "2024-10-20", "2024-09-30", "notes", "2024-10-2x"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    assert_eq!(newest_day(&dir).as_deref(), Some("2024-10-20"));
    assert_eq!(newest_day(&b.join("none")), None, "없는 폴더");
    assert_eq!(rules::clock(&ClockIn { today: "2024-10-19".into(), newest_day: newest_day(&dir) }).reason, "clock");
    assert_eq!(rules::clock(&ClockIn { today: "2024-10-20".into(), newest_day: newest_day(&dir) }).light, Light::Green);
    std::fs::remove_dir_all(&b).unwrap();
}

fn good_auto() -> AutoIn {
    AutoIn {
        camera: CameraIn {
            ok: true,
            fresh: true,
            state: rules::CamState::Normal,
            down_s: 0.0,
            basler: true,
            usb: vec![UsbDev { path: "3-1.4".into(), speed: "5000".into(), control: "on".into() }],
            ref_usb: None,
            frame: Some((1024, 768)),
            face_sizes: vec![(1024, 768); 5],
        },
        model: ModelIn { error: String::new(), npu: true, model: "m.rknn".into(), face_models: vec!["m.rknn".into(); 5], ref_model: None },
        product: ProductIn {
            code: "PART-01".into(),
            faces_n: 5,
            faces: (1..=5).map(|face| FaceIn { face, spots: 5, photo: true, size: Some((1024, 768)), turned_missing: 0 }).collect(),
            auto_face: true,
            matcher_new: true,
        },
        storage: StorageIn { kind: DirKind::Dir, writable: Some(true), free: Some(10 * GIB) },
        board: BoardIn { autosuspend: Some("-1".into()), cam_control: Some("on".into()), governors: vec!["performance".into()] },
        clock: ClockIn { today: "2024-10-23".into(), newest_day: Some("2024-10-23".into()) },
    }
}

#[test]
fn doctor_host_auto_items_and_reply_are_pinned() {
    let good = auto_items(&good_auto());
    assert_eq!(good.iter().map(|(i, _)| *i).collect::<Vec<_>>(), ITEMS);
    assert!(good.iter().all(|(_, v)| v.light == Light::Green), "{good:?}");
    let mut i = good_auto();
    i.storage.free = Some(3 * GIB / 2);
    i.model.model = "other.rknn".into();
    let items = auto_items(&i);
    let faces: Vec<Option<FaceLine>> = (1..=5).map(|face| Some(FaceLine { face, light: Light::Green, ..FaceLine::default() })).collect();
    assert!(finishable(&items, &faces), "저장 노랑과 모델 노랑은 막지 않는다");
    assert!(!finishable(&items, &faces[..0]), "면이 없으면 끝낼 수 없다");
    assert_eq!(
        dumps(&auto_reply(&items, "cam ok", true)),
        concat!(
            r#"{"ok": true, "items": [{"key": "camera", "light": "green", "reason": "", "num": null}, "#,
            r#"{"key": "model", "light": "yellow", "reason": "model_differs", "num": null}, "#,
            r#"{"key": "product", "light": "green", "reason": "", "num": null}, "#,
            r#"{"key": "storage", "light": "yellow", "reason": "disk_warn", "num": 1.5}, "#,
            r#"{"key": "board", "light": "green", "reason": "", "num": null}, "#,
            r#"{"key": "clock", "light": "green", "reason": "", "num": null}], "#,
            r#""light": "yellow", "waiting": false, "cam_text": "cam ok", "can_finish": true}"#
        )
    );
    let mut w = good_auto();
    (w.camera.ok, w.camera.fresh, w.camera.state, w.camera.down_s) = (false, false, rules::CamState::Reviving, 12.0);
    let items = auto_items(&w);
    let reply = auto_reply(&items, "", finishable(&items, &faces));
    assert_eq!((reply.at("waiting"), reply.at("light").as_str(), reply.at("can_finish")), (&Py::Bool(true), Some("grey"), &Py::Bool(false)));
    assert_eq!((light(item(&reply, "camera")), item(&reply, "camera").at("num").finite_num()), ("grey", Some(12.0)));
    let mut red = faces.clone();
    red[2] = Some(FaceLine { face: 3, light: Light::Red, reason: "not_all".into(), ..FaceLine::default() });
    assert!(!finishable(&good, &red));
    assert!(finishable(&good, &faces));
}

#[test]
fn doctor_host_face_facts_from_the_listing() {
    let listing = vec![
        loads(r#"{"face": 1, "count": 5, "points": 5, "use_points": true, "photo": true, "photo_v": 1766000000123, "size": [1024, 768], "model": "m.rknn", "created": "x"}"#).unwrap(),
        Py::Null,
        loads(r#"{"face": 3, "count": 6, "points": 0, "use_points": false, "photo": false, "photo_v": 0, "size": null, "model": "", "created": null}"#).unwrap(),
    ];
    assert_eq!(
        face_facts(&listing),
        [
            FaceFact { face: 1, spots: 5, photo: true, photo_v: 1766000000123, size: Some((1024, 768)), model: "m.rknn".into() },
            FaceFact { face: 3, spots: 0, photo: false, photo_v: 0, size: None, model: String::new() },
        ]
    );
    assert_eq!(photo_url("PART-01", 3, 17), "/api/define/photo?product=PART-01&face=3&v=17");
}

#[allow(dead_code)]
struct Row {
    id: String,
    face: u32,
    screws: Vec<(f64, f64, f64, String)>,
    scale: f64,
    brightness: f64,
}

#[allow(dead_code)]
fn seen(row: &Row) -> (Vec<Mark>, Summary) {
    let status = |t: &str| match t {
        "ok" => ScrewStatus::Ok,
        "missing" => ScrewStatus::Missing,
        "" => ScrewStatus::Found,
        _ => ScrewStatus::Partial,
    };
    let mut marks: Vec<Mark> = row.screws.iter().map(|q| Mark { kind: if q.3 == "missing" { MarkKind::Absent } else { MarkKind::Screw }, det: Det { x: q.0, y: q.1, r: q.2, conf: 0.9 } }).collect();
    marks.push(Mark { kind: MarkKind::Ignored, det: Det { x: 5.0, y: 5.0, r: 9.0, conf: 0.4 } });
    let screws: Vec<inspect::Screw> = row
        .screws
        .iter()
        .enumerate()
        .map(|(k, q)| inspect::Screw { n: k + 1, x: q.0.round() as i64, y: q.1.round() as i64, r: q.2.round() as i64, conf: Some(0.9), status: status(&q.3), vl: None, turn: None, deg: None, est: None, vo: None })
        .collect();
    let found = screws.iter().filter(|q| q.status != ScrewStatus::Missing).count();
    let read = screws.iter().filter(|q| q.status == ScrewStatus::Ok).count();
    let summary = Summary {
        found,
        expected: screws.len(),
        ignored: 1,
        missing: screws.len() - found,
        read,
        unread: found - read,
        max_angle: None,
        basis: String::new(),
        pen: String::new(),
        screws,
        labels: vec![],
        lines: vec![],
        dets: None,
        low_found: None,
    };
    (marks, summary)
}

#[test]
fn doctor_host_files_are_replaced_whole_and_appended_by_line() {
    let b = base("synced");
    let file = b.join(SETUP_REF_FILE);
    let tmp = b.join(format!("{SETUP_REF_FILE}.tmp"));
    write_synced(&file, "{\"version\": 1}\n").unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"version\": 1}\n");
    std::fs::write(&tmp, "쓰다 만 것").unwrap();
    write_synced(&file, "{}\n").unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}\n");
    assert!(!tmp.exists(), "임시 파일은 남지 않는다");
    let log = b.join(SETUP_LOG_FILE);
    append_synced(&log, "{\"a\": 1}").unwrap();
    append_synced(&log, "{\"a\": 2}").unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "{\"a\": 1}\n{\"a\": 2}\n");
    let gone = b.join("없는폴더");
    assert!(write_synced(&gone.join(SETUP_REF_FILE), "x").is_err());
    assert!(append_synced(&gone.join(SETUP_LOG_FILE), "x").is_err());
    assert!(!gone.exists());
    let dir = b.join("폴더");
    std::fs::create_dir_all(dir.join("안")).unwrap();
    assert!(write_synced(&dir, "x").is_err());
    assert!(!b.join("폴더.tmp").exists() && dir.join("안").is_dir());
    let _ = std::fs::remove_dir_all(&b);
}

#[test]
fn doctor_host_sure_face_reads_the_result_line() {
    let d = |t: &str| loads(t).unwrap().as_dict().cloned().unwrap();
    assert_eq!(sure_face(&d(r#"{"face": 3, "face_by": "auto", "face_best": 3, "face_sure": true}"#)), (Some(3), true));
    assert_eq!(sure_face(&d(r#"{"face": 1, "face_by": "order", "face_best": 3, "face_sure": false}"#)), (Some(1), false));
    assert_eq!(sure_face(&d(r#"{"face": 1, "face_by": "chosen", "face_best": 3, "face_sure": true}"#)), (Some(1), false), "확신한 면이 기록할 면이 아니다");
    assert_eq!(sure_face(&d(r#"{"face": 2, "face_by": "order", "face_best": null, "face_sure": false}"#)), (Some(2), false));
    assert_eq!(sure_face(&d(r#"{"face": 2}"#)), (Some(2), false), "면 자동 인식이 꺼진 검사");
    assert_eq!(sure_face(&d("{}")), (None, false));
}

#[test]
fn doctor_host_look_refuses_without_touching_anything() {
    let r = rig("look", Some("on"), true);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    lock(&r.ins.core).asked = Some(Asked { img: Arc::new(grey(8, 6, 90)), file: None, choices: vec![3, 5], product: ("PART-01".to_string(), 5) });
    let state = |r: &Rig| {
        let c = lock(&r.ins.core);
        (dumps(&Py::Dict(c.unit.state())), c.result.clone(), c.asked.as_ref().map(|a| a.choices.clone()), c.held.is_some(), c.hold_until)
    };
    let (files, before) = (snapshot(&r.b), state(&r));
    assert_eq!(act(&r.ins, "/api/doctor/look", "{}"), (err(logic::NO_CAMERA_TEXT), 503));
    r.frames.put(grey(8, 6, 90), "a");
    {
        let _busy = r.ins.hold_busy().unwrap();
        assert_eq!(act(&r.ins, "/api/doctor/look", "{}"), (err(logic::BUSY_TEXT), 409));
    }
    let t = r.tuner.as_ref().unwrap();
    assert!(t.fit_begin());
    assert_eq!(act(&r.ins, "/api/doctor/look", "{}"), (err(screw_rs::tuning_fit::RUNNING_TEXT), 409));
    t.fit_end();
    t.search_end();
    assert_eq!(act(&r.ins, "/api/doctor/look", "{}"), (err(logic::NO_MODEL_TEXT), 503));
    assert_eq!(state(&r), before, "부품 1개의 차례, 결과, 물은 사진, 잡아 둔 그림은 그대로");
    assert_eq!(snapshot(&r.b), files, "파일도 그대로");
    done(r);
}

#[test]
fn doctor_host_outcome_of_canned_capture_replies() {
    let o = |t: &str, asked: u32| outcome(&loads(t).unwrap(), asked);
    assert_eq!(o(r#"{"error": "검사 중입니다"}"#, 2), Outcome::Error("검사 중입니다".into()));
    assert_eq!(o(r#"{"ask_face": {"face": 1, "best": null, "choices": [5, 3]}}"#, 3), Outcome::Ask(vec![5, 3]));
    assert_eq!(o(r#"{"ask_face": {"face": 1, "best": null, "choices": [5, 3]}}"#, 5), Outcome::Ask(vec![5, 3]));
    assert_eq!(o(r#"{"ask_face": {"face": 1, "best": null, "choices": [5, 3]}}"#, 4), Outcome::NotSure, "찍으라고 한 면은 고를 수 없다");
    assert_eq!(o(r#"{"ask_face": {"face": 1, "best": null}}"#, 1), Outcome::NotSure, "고를 면이 없다");
    assert_eq!(o(r#"{"ask_face": {"face": 1, "best": 3}}"#, 3), Outcome::NotSure, "다른 면으로 보인다는 물음");
    assert_eq!(o(r#"{"time": "10:00:00", "found": 6, "id": "20241023-100000_PART-01_f3"}"#, 3), Outcome::Result);
    assert_eq!(o(r#"{"time": "10:00:00", "found": 6, "save_error": "x"}"#, 3), Outcome::Result, "저장하지 못한 결과도 결과다 (저장 안 됨 으로 빨강)");
    assert_eq!(o("[1]", 3), Outcome::Error(BAD_REPLY_TEXT.into()));
    let shot = shot_of(
        &loads(
            r#"{"found": 2, "expected": 3, "read": 1, "low_found": 1, "id": "A", "face": 4, "face_by": "picked", "face_best": null, "face_sure": false,
            "screws": [{"n": 1, "x": 10, "y": 20, "r": 3, "status": "ok"}, {"n": 2, "x": 30, "y": 40, "r": 3, "status": "missing"}, {"n": 3, "x": 50.5, "y": 60, "r": 3, "status": "partial"}]}"#,
        )
        .unwrap(),
    );
    assert_eq!(shot, Shot { face: Some(4), sure: false, picked: true, found: 2, expected: 3, read: 1, low_found: 1, id: "A".into(), seen: vec![Some((10.0, 20.0)), None, Some((50.5, 60.0))] });
    assert_eq!(shot_of(&loads("{}").unwrap()), Shot { face: None, sure: false, picked: false, found: 0, expected: 0, read: 0, low_found: 0, id: String::new(), seen: vec![] });
}

#[test]
fn doctor_host_test_requests_need_a_start_and_a_good_face() {
    let r = rig("teststart", Some("on"), false);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    assert_eq!(act(&r.ins, "/api/doctor/test", r#"{"face": 1}"#), (err(NOT_STARTED_TEXT), 409));
    assert_eq!(act(&r.ins, "/api/doctor/pick", r#"{"face": 1}"#), (err(NOT_STARTED_TEXT), 409));
    let (st, code) = act(&r.ins, "/api/doctor/test/start", "{}");
    assert_eq!(code, 200);
    assert_eq!(dumps(&st), format!(r#"{{"ok": true, "faces": [{}], "next": 1}}"#, (1..=5).map(|k| format!(r#"{{"face": {k}, "light": "grey", "reason": "", "notes": []}}"#)).collect::<Vec<_>>().join(", ")));
    for body in [r#"{"face": 0}"#, r#"{"face": 6}"#, r#"{"face": "1"}"#, r#"{"face": 1.5}"#, "{}"] {
        assert_eq!(act(&r.ins, "/api/doctor/test", body), (err(BAD_FACE_TEXT), 400), "{body}");
        assert_eq!(act(&r.ins, "/api/doctor/pick", body), (err(BAD_FACE_TEXT), 400), "{body}");
    }
    let files = snapshot(&r.b);
    assert_eq!(act(&r.ins, "/api/doctor/test", r#"{"face": 1}"#), (err(logic::NO_CAMERA_TEXT), 409));
    r.frames.put(grey(8, 6, 90), "a");
    assert_eq!(act(&r.ins, "/api/doctor/test", r#"{"face": 1}"#), (err(logic::NO_MODEL_TEXT), 409));
    assert!(lock(&r.ins.doctor).as_ref().unwrap().faces.iter().all(Option::is_none));
    assert_eq!(act(&r.ins, "/api/doctor/pick", r#"{"face": 2}"#), (err(logic::NO_ASKED_TEXT), 409));
    assert_eq!(snapshot(&r.b), files, "기록은 생기지 않았다");
    done(r);
}

#[test]
fn doctor_host_answers_ask_pick_and_not_sure() {
    let r = rig("ask", Some("on"), false);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}").1, 200);
    let hold = |r: &Rig| lock(&r.ins.core).asked = Some(Asked { img: Arc::new(grey(8, 6, 90)), file: None, choices: vec![3, 5], product: ("PART-01".to_string(), 5) });
    let asked = |r: &Rig| lock(&r.ins.core).asked.is_some();
    let pending = |r: &Rig| lock(&r.ins.doctor).as_ref().unwrap().pending_ask;
    let ask = loads(r#"{"ask_face": {"face": 1, "best": null, "choices": [3, 5]}}"#).unwrap();
    hold(&r);
    assert_eq!(r.ins.doctor_answer(&ask, 3, false), (loads(r#"{"ok": true, "ask": {"face": 3}}"#).unwrap(), 200));
    assert!(asked(&r), "물은 사진은 들고 있다");
    assert_eq!(pending(&r), Some(3));
    assert_eq!(act(&r.ins, "/api/doctor/pick", r#"{"face": 5}"#), (err(logic::NO_ASKED_TEXT), 409));
    assert!(asked(&r) && pending(&r) == Some(3));
    assert_eq!(act(&r.ins, "/api/doctor/drop", "{}"), (ok_with(vec![]), 200));
    assert!(!asked(&r) && pending(&r).is_none());
    lock(&r.ins.doctor).as_mut().unwrap().pending_ask = Some(3);
    assert_eq!(act(&r.ins, "/api/doctor/pick", r#"{"face": 3}"#), (err(logic::NO_ASKED_TEXT), 409));
    assert_eq!(pending(&r), None);
    hold(&r);
    let (out, code) = r.ins.doctor_answer(&ask, 4, false);
    assert_eq!(code, 200);
    assert!(!asked(&r), "사진을 놓았다");
    assert_eq!(pending(&r), None);
    assert_eq!(dumps(out.at("result")), r#"{"face": 4, "light": "red", "reason": "unknown", "num": null, "id": "", "got": null, "found": 0, "expected": 0, "read": 0, "notes": [], "e": null, "brightness": null}"#);
    assert_eq!((light(&out.at("faces").as_list().unwrap()[3]), out.at("next").as_int(), out.at("can_finish")), ("red", Some(1), &Py::Bool(false)));
    assert_eq!(r.ins.doctor_answer(&err("검사 오류: x"), 4, false), (err("검사 오류: x"), 409));
    assert_eq!(lock(&r.ins.doctor).as_ref().unwrap().faces[3].as_ref().map(|f| f.reason.clone()).as_deref(), Some("unknown"));
    assert_eq!(std::fs::read_dir(r.b.join("records")).unwrap().count(), 0, "기록은 생기지 않았다");
    done(r);
}

#[test]
fn doctor_host_proof_reads_the_record_back() {
    let r = rig("proof", Some("on"), false);
    let img = grey(64, 48, 100);
    let ids: Vec<String> = (0..4).map(|_| id_of(&shot(&r, 1, &[(10.0, 10.0, 3.0, "ok")], &img))).collect();
    let day = logic::id_day(&ids[0]).unwrap();
    let jpg = |k: usize| r.b.join("records").join(&day).join(format!("{}.jpg", ids[k]));
    assert!(jpg(0).is_file() && jpg(3).is_file());
    assert_eq!(r.ins.doctor_proof(&ids[0]), (true, true, true));
    std::fs::remove_file(jpg(1)).unwrap();
    assert_eq!(r.ins.doctor_proof(&ids[1]), (true, false, false));
    let whole = std::fs::read(jpg(2)).unwrap();
    std::fs::write(jpg(2), &whole[..whole.len() / 2]).unwrap();
    assert_eq!(r.ins.doctor_proof(&ids[2]), (true, true, false));
    std::fs::write(jpg(3), b"").unwrap();
    assert_eq!(r.ins.doctor_proof(&ids[3]), (true, false, false));
    std::fs::write(jpg(3), [1u8, 2, 3, 0xff, 0xd9]).unwrap();
    assert_eq!(r.ins.doctor_proof(&ids[3]), (true, true, false));
    std::fs::write(jpg(3), store::encode_image(&grey(32, 24, 100), 1920, 90).unwrap().0).unwrap();
    assert_eq!(r.ins.doctor_proof(&ids[3]), (true, true, false), "기록 줄의 크기와 다르다");
    std::fs::write(jpg(3), &whole).unwrap();
    assert_eq!(r.ins.doctor_proof(&ids[3]), (true, true, true));
    assert_eq!(r.ins.doctor_proof("20241023-101010_PART-01_f1_100_n1_a1_000"), (false, false, false));
    assert_eq!(r.ins.doctor_proof(""), (false, false, false));
    assert_eq!(r.ins.doctor_proof("../x"), (false, false, false));
    done(r);
}

#[test]
fn doctor_host_result_goes_green_only_with_the_saved_record() {
    let r = rig("result", Some("on"), false);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}").1, 200);
    let img = grey(64, 48, 100);
    let reply = shot(&r, 1, &[(10.0, 10.0, 3.0, "ok"), (30.0, 20.0, 3.0, "partial")], &img);
    {
        let mut c = lock(&r.ins.core);
        c.held = Some(Held { serial: 1, img: Arc::new(grey(64, 48, 100)), shapes: Arc::new(vec![]) });
        c.hold_until = f64::MAX;
    }
    let (out, code) = r.ins.doctor_answer(&reply, 1, false);
    assert_eq!(code, 200, "{}", dumps(&out));
    let re = out.at("result");
    assert_eq!(
        dumps(re),
        format!(r#"{{"face": 1, "light": "green", "reason": "", "num": 1.0, "id": "{}", "got": 1, "found": 2, "expected": 2, "read": 1, "notes": [], "e": null, "brightness": 100.0}}"#, id_of(&reply))
    );
    assert_eq!((light(&out.at("faces").as_list().unwrap()[0]), out.at("next").as_int(), out.at("e_median"), out.at("can_finish")), ("green", Some(2), &Py::Null, &Py::Bool(false)));
    {
        let c = lock(&r.ins.core);
        assert!(c.held.is_none() && c.hold_until == 0.0, "잡아 둔 결과는 놓는다");
    }
    let other = shot(&r, 5, &[(10.0, 10.0, 3.0, "ok")], &img);
    let (out, _) = r.ins.doctor_answer(&other, 2, false);
    assert_eq!((light(out.at("result")), out.at("result").at("reason").as_str(), out.at("result").at("num").finite_num(), out.at("result").at("got").as_int()), ("red", Some("other_face"), Some(5.0), Some(5)));
    assert_eq!(out.at("next").as_int(), Some(2));
    let mut picked = shot(&r, 2, &[(10.0, 10.0, 3.0, "partial"), (40.0, 10.0, 3.0, "partial"), (25.0, 30.0, 3.0, "partial")], &img).as_dict().cloned().unwrap();
    picked.set("face_by", "picked".into());
    picked.set("face_sure", false.into());
    picked.set("low_found", 1i64.into());
    lock(&r.ins.core).held = Some(Held { serial: 2, img: Arc::new(grey(64, 48, 200)), shapes: Arc::new(vec![]) });
    let (out, _) = r.ins.doctor_answer(&Py::Dict(picked), 2, true);
    assert_eq!((light(out.at("result")), out.at("result").at("num").finite_num()), ("green", Some(0.0)), "선은 세기만 한다");
    assert_eq!(dumps(out.at("result").at("notes")), r#"["picked", "low_conf", "bright"]"#);
    assert_eq!(dumps(&out.at("faces").as_list().unwrap()[1]), r#"{"face": 2, "light": "green", "reason": "", "notes": ["picked", "low_conf", "bright"]}"#);
    assert_eq!(out.at("next").as_int(), Some(3));
    let lost = shot(&r, 3, &[(10.0, 10.0, 3.0, "ok"), (30.0, 20.0, 3.0, "missing")], &img);
    let (out, _) = r.ins.doctor_answer(&lost, 3, false);
    assert_eq!((light(out.at("result")), out.at("result").at("reason").as_str(), out.at("result").at("num").finite_num()), ("red", Some("not_all"), Some(1.0)));
    let gone = shot(&r, 3, &[(10.0, 10.0, 3.0, "ok")], &img);
    let day = logic::id_day(&id_of(&gone)).unwrap();
    std::fs::remove_file(r.b.join("records").join(&day).join(format!("{}.jpg", id_of(&gone)))).unwrap();
    let (out, _) = r.ins.doctor_answer(&gone, 3, false);
    assert_eq!((light(out.at("result")), out.at("result").at("reason").as_str()), ("red", Some("not_saved")));
    let unsaved = loads(r#"{"found": 1, "expected": 1, "read": 1, "face": 3, "face_by": "auto", "face_best": 3, "face_sure": true, "save_error": "기록을 저장하지 못했습니다: x"}"#).unwrap();
    let (out, _) = r.ins.doctor_answer(&unsaved, 3, false);
    assert_eq!((light(out.at("result")), out.at("result").at("reason").as_str(), out.at("result").at("id").as_str()), ("red", Some("not_saved"), Some("")));
    let low = shot(&r, 3, &[(10.0, 10.0, 3.0, "ok")], &img);
    lock(&r.ins.core).store.free = |_| Some(GIB - 1);
    let (out, _) = r.ins.doctor_answer(&low, 3, false);
    assert_eq!((light(out.at("result")), out.at("result").at("reason").as_str()), ("red", Some("disk_low")));
    lock(&r.ins.core).store.free = |_| Some(10 * GIB);
    let mut plain = shot(&r, 3, &[(10.0, 10.0, 3.0, "ok")], &img).as_dict().cloned().unwrap();
    for k in ["face_by", "face_best", "face_sure"] {
        plain.remove(k);
    }
    let (out, _) = r.ins.doctor_answer(&Py::Dict(plain), 3, false);
    assert_eq!((light(out.at("result")), out.at("result").at("reason").as_str()), ("red", Some("unknown")));
    let again = shot(&r, 3, &[(10.0, 10.0, 3.0, "ok")], &img);
    let (out, _) = r.ins.doctor_answer(&again, 3, false);
    assert_eq!((light(out.at("result")), out.at("next").as_int()), ("green", Some(4)));
    let lights: Vec<&str> = out.at("faces").as_list().unwrap().iter().map(light).collect();
    assert_eq!(lights, ["green", "green", "green", "grey", "grey"]);
    done(r);
}

#[test]
fn doctor_host_test_start_and_close_reset_only_the_progress() {
    let r = rig("unit", Some("on"), false);
    let img = grey(64, 48, 100);
    shot(&r, 1, &[(10.0, 10.0, 3.0, "ok")], &img);
    assert_eq!(unit_done(&r.ins), 1);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    assert_eq!(unit_done(&r.ins), 1, "열 때는 차례를 건드리지 않는다");
    assert_eq!(act(&r.ins, "/api/doctor/close", "{}").1, 200);
    assert_eq!(unit_done(&r.ins), 1, "시험 검사를 시작하지 않았으면 닫아도 그대로");
    let files = snapshot(&r.b.join("records"));
    assert_eq!(files.iter().filter(|f| f.0.ends_with(".jpg")).count(), 1);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    lock(&r.ins.core).asked = Some(Asked { img: Arc::new(grey(8, 6, 90)), file: None, choices: vec![3, 5], product: ("PART-01".to_string(), 5) });
    assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}").1, 200);
    assert_eq!(unit_done(&r.ins), 0);
    assert!(lock(&r.ins.core).asked.is_none(), "앞에서 물은 사진은 버린다");
    assert_eq!(snapshot(&r.b.join("records")), files, "기록은 지우지 않는다");
    shot(&r, 1, &[(10.0, 10.0, 3.0, "ok")], &img);
    shot(&r, 2, &[(10.0, 10.0, 3.0, "ok")], &img);
    assert_eq!(unit_done(&r.ins), 2);
    assert_eq!(act(&r.ins, "/api/doctor/close", "{}").1, 200);
    assert_eq!(unit_done(&r.ins), 0, "시험 검사 뒤의 첫 검사는 1 면부터");
    assert_eq!(snapshot(&r.b.join("records")).iter().filter(|f| f.0.ends_with(".jpg")).count(), 3);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}").1, 200);
    shot(&r, 1, &[(10.0, 10.0, 3.0, "ok")], &img);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    assert_eq!(unit_done(&r.ins), 1);
    assert_eq!(act(&r.ins, "/api/doctor/close", "{}").1, 200);
    assert_eq!(unit_done(&r.ins), 0);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    {
        let _busy = r.ins.hold_busy().unwrap();
        assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}"), (err(logic::BUSY_TEXT), 409));
    }
    assert!(!lock(&r.ins.doctor).as_ref().unwrap().test_started);
    done(r);
}

fn five_green(r: &Rig) -> Vec<String> {
    let img = grey(64, 48, 100);
    (1..=5)
        .map(|k| {
            let reply = shot(r, k, &[(10.0, 10.0, 3.0, "ok"), (30.0, 20.0, 3.0, "partial")], &img);
            let (out, code) = r.ins.doctor_answer(&reply, k as u32, false);
            assert_eq!((code, light(out.at("result"))), (200, "green"), "{}", dumps(&out));
            id_of(&reply)
        })
        .collect()
}

fn lines(p: &Path) -> Vec<CheckLine> {
    std::fs::read_to_string(p).unwrap().lines().map(|l| serde_json::from_str::<CheckLine>(l).unwrap()).collect()
}

#[test]
fn doctor_host_finish_appends_one_line_and_never_writes_settings() {
    let r = rig("finish", Some("on"), true);
    let sys = sysfs(&r.b.join("fake"), "sys", &[("3-1.4", "5000")]);
    let (log, reference) = (r.b.join(SETUP_LOG_FILE), r.b.join(SETUP_REF_FILE));
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    set_sys(&r, &sys);
    r.frames.put(grey(64, 48, 100), "연결됨");
    let (a, _) = act(&r.ins, "/api/doctor/auto", "{}");
    assert_eq!((light(item(&a, "camera")), light(item(&a, "storage")), a.at("waiting"), a.at("can_finish")), ("green", "green", &Py::Bool(false), &Py::Bool(false)), "{}", dumps(&a));
    assert_eq!(a.at("cam_text").as_str(), Some("연결됨"));
    assert_eq!(light(item(&a, "board")), "green");
    assert_eq!(act(&r.ins, "/api/doctor/finish", r#"{"focus": true, "glare": true}"#), (err(CANNOT_FINISH_TEXT), 409));
    assert!(!log.exists() && !reference.exists());
    assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}").1, 200);
    let ids = five_green(&r);
    let (a, _) = act(&r.ins, "/api/doctor/auto", "{}");
    assert_eq!(a.at("can_finish"), &Py::Bool(true), "{}", dumps(&a));
    let before = snapshot(&r.b);
    let (w, code) = act(&r.ins, "/api/doctor/finish", r#"{"focus": true, "glare": false}"#);
    assert_eq!(code, 200, "{}", dumps(&w));
    let today = DateTime::now_local().day_name();
    assert_eq!(
        dumps(&w),
        format!(
            concat!(
                r#"{{"ok": true, "welcome": {{"name": "Part 01", "code": "PART-01", "date": "{}", "faces": [{}], "#,
                r#""steps": [{{"key": "auto", "light": "red"}}, {{"key": "height", "light": "grey"}}, {{"key": "focus", "light": "green"}}, {{"key": "bright", "light": "grey"}}, "#,
                r#"{{"key": "glare", "light": "grey"}}, {{"key": "test", "light": "green"}}]}}, "reference_written": false}}"#
            ),
            today,
            (1..=5).map(|k| format!(r#"{{"face": {k}, "light": "green", "photo": ""}}"#)).collect::<Vec<_>>().join(", ")
        )
    );
    let got = lines(&log);
    assert_eq!(got.len(), 1);
    let l = &got[0];
    assert_eq!((l.mode.as_str(), l.product.as_str(), l.reference, l.focus, l.glare), ("on", "PART-01", false, true, false));
    assert!(l.time.starts_with(&today));
    assert_eq!(l.records, ids, "저장된 기록 다섯 개의 번호");
    assert_eq!(l.faces.iter().map(|f| (f.face, f.light, f.found, f.expected, f.read)).collect::<Vec<_>>(), (1..=5).map(|k| (k, Light::Green, 2, 2, 1)).collect::<Vec<_>>());
    assert_eq!(l.items.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["camera", "model", "product", "storage", "board", "clock"]);
    assert_eq!(l.steps.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["auto", "height", "focus", "bright", "glare", "test"]);
    assert_eq!(l.steps[5].num, Some(5.0));
    assert_eq!(l.not_green, ["model", "product", "auto", "height", "bright", "glare"]);
    assert_eq!((l.camera.usb_path.as_str(), l.camera.speed.as_str(), l.camera.frame), ("3-1.4", "5000", [64, 48]));
    assert!(l.camera.values.is_object(), "카메라에 건 값: {}", l.camera.values);
    assert_eq!((l.height_e, l.e_median), (None, None), "등록한 배치가 없어 크기는 측정하지 못했다");
    assert!(!reference.exists(), "on 으로는 점검 기준을 쓰지 않는다");
    let mut after = snapshot(&r.b);
    after.retain(|f| f.0 != SETUP_LOG_FILE);
    assert_eq!(after, before, "늘어난 파일은 점검 기록 하나뿐");
    assert_eq!(act(&r.ins, "/api/doctor/finish", r#"{"focus": true, "glare": true}"#).1, 200);
    let got = lines(&log);
    assert_eq!(got.len(), 2);
    assert_eq!((got[0].glare, got[1].glare), (false, true));
    assert_eq!(got[1].not_green, ["model", "product", "auto", "height", "bright"]);
    assert_eq!(act(&r.ins, "/api/doctor/close", "{}").1, 200);
    assert_eq!(unit_done(&r.ins), 0);
    assert_eq!(std::fs::read_to_string(r.b.join("settings.json")).unwrap(), r.text, "설정 파일은 한 글자도 바뀌지 않았다");
    assert!(!r.b.join("settings.json.tmp").exists());
    done(r);
}

#[test]
fn doctor_host_finish_blocks_on_camera_and_storage_only() {
    let r = rig("block", Some("on"), true);
    let sys = sysfs(&r.b.join("fake"), "sys", &[("3-1.4", "5000")]);
    let log = r.b.join(SETUP_LOG_FILE);
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").1, 200);
    set_sys(&r, &sys);
    r.frames.put(grey(64, 48, 100), "a");
    assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}").1, 200);
    five_green(&r);
    let finish = |r: &Rig| act(&r.ins, "/api/doctor/finish", "{}");
    lock(&r.ins.core).store.free = |_| Some(GIB - 1);
    assert_eq!(finish(&r), (err(CANNOT_FINISH_TEXT), 409));
    lock(&r.ins.core).store.free = |_| Some(GIB);
    let (a, _) = act(&r.ins, "/api/doctor/auto", "{}");
    assert_eq!((light(item(&a, "storage")), item(&a, "storage").at("reason").as_str(), a.at("can_finish")), ("yellow", Some("disk_warn"), &Py::Bool(true)));
    lock(&r.ins.core).store.free = |_| Some(10 * GIB);
    put(&sys, "bus/usb/devices/3-1.4/speed", "480\n");
    assert_eq!(finish(&r), (err(CANNOT_FINISH_TEXT), 409));
    let (a, _) = act(&r.ins, "/api/doctor/auto", "{}");
    assert_eq!((light(item(&a, "camera")), item(&a, "camera").at("reason").as_str()), ("red", Some("usb2")));
    put(&sys, "bus/usb/devices/3-1.4/speed", "5000\n");
    let (rec, moved) = (r.b.join("records"), r.b.join("records-moved"));
    std::fs::rename(&rec, &moved).unwrap();
    assert_eq!(finish(&r), (err(CANNOT_FINISH_TEXT), 409));
    let (a, _) = act(&r.ins, "/api/doctor/auto", "{}");
    assert_eq!((light(item(&a, "storage")), item(&a, "storage").at("reason").as_str()), ("red", Some("no_folder")));
    assert!(!rec.exists(), "없는 저장 폴더는 만들지 않는다");
    std::fs::rename(&moved, &rec).unwrap();
    assert!(!log.exists(), "끝내지 못한 동안에는 아무것도 쓰지 않았다");
    put(&sys, AUTOSUSPEND_FILE, "2\n");
    let (w, code) = finish(&r);
    assert_eq!(code, 200, "{}", dumps(&w));
    let got = lines(&log);
    assert_eq!(got.len(), 1);
    assert!(got[0].not_green.contains(&"board".to_string()));
    assert_eq!(got[0].items[4].reason, "autosuspend");
    done(r);
}

#[test]
fn doctor_host_reference_mode_writes_the_reference_and_check_mode_compares() {
    let r = rig("reference", Some("reference"), true);
    let sys = sysfs(&r.b.join("fake"), "sys", &[("3-1.4", "5000")]);
    let (log, file) = (r.b.join(SETUP_LOG_FILE), r.b.join(SETUP_REF_FILE));
    let old = dstore::Reference { version: REF_VERSION, product: "PART-01".into(), camera: RefCamera { usb_path: "9-9".into(), ..RefCamera::default() }, height_face: 3, height_e: Some(1.2), ..dstore::Reference::default() };
    std::fs::write(&file, dstore::reference_text(&old)).unwrap();
    let (o, code) = act(&r.ins, "/api/doctor/open", "{}");
    assert_eq!((code, o.at("mode").as_str(), o.at("reference")), (200, Some("reference"), &Py::Bool(false)));
    set_sys(&r, &sys);
    r.frames.put(grey(64, 48, 100), "a");
    let (a, _) = act(&r.ins, "/api/doctor/auto", "{}");
    assert_eq!(light(item(&a, "camera")), "green", "옛 기준의 다른 포트와 견주지 않는다");
    assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}").1, 200);
    let img = grey(64, 48, 100);
    for k in 1..=5i64 {
        let reply = shot(&r, k, &[(10.0, 10.0, 3.0, "ok")], &img);
        lock(&r.ins.core).held = Some(Held { serial: k as u64, img: Arc::new(grey(64, 48, 90 + 2 * k as u8)), shapes: Arc::new(vec![]) });
        assert_eq!(light(r.ins.doctor_answer(&reply, k as u32, false).0.at("result")), "green");
    }
    lock(&r.ins.doctor).as_mut().unwrap().memo.last_e3 = Some(0.981);
    let (w, code) = act(&r.ins, "/api/doctor/finish", r#"{"focus": true, "glare": true}"#);
    assert_eq!((code, w.at("reference_written")), (200, &Py::Bool(true)), "{}", dumps(&w));
    let made = dstore::reference_of(&std::fs::read_to_string(&file).unwrap()).expect("점검 기준이 읽힌다");
    assert_eq!((made.version, made.product.as_str(), made.height_face, made.height_e), (REF_VERSION, "PART-01", 3, Some(0.981)));
    assert_eq!((made.camera.usb_path.as_str(), made.camera.speed.as_str(), made.camera.frame), ("3-1.4", "5000", [64, 48]));
    assert_eq!(made.faces.iter().map(|f| (f.face, f.brightness)).collect::<Vec<_>>(), (1..=5u32).map(|k| (k, Some(90.0 + 2.0 * f64::from(k)))).collect::<Vec<_>>());
    assert!(!r.b.join(format!("{SETUP_REF_FILE}.tmp")).exists(), "임시 파일은 남지 않는다");
    let got = lines(&log);
    assert_eq!((got.len(), got[0].mode.as_str(), got[0].reference, got[0].height_e), (1, "reference", false, Some(0.981)));
    assert_eq!(reference_of_line(&got[0]), made, "기준은 그 줄에서 나온 값이다");
    assert_eq!(act(&r.ins, "/api/doctor/close", "{}").1, 200);
    assert_eq!(std::fs::read_to_string(r.b.join("settings.json")).unwrap(), r.text);
    let text = std::fs::read_to_string(&file).unwrap();
    done(r);

    let r = rig("check", Some("on"), true);
    let file = r.b.join(SETUP_REF_FILE);
    std::fs::write(&file, &text).unwrap();
    let (o, _) = act(&r.ins, "/api/doctor/open", "{}");
    assert_eq!(o.at("reference"), &Py::Bool(true));
    r.frames.put(grey(64, 48, 100), "a");
    set_sys(&r, &sysfs(&r.b.join("fake"), "same", &[("3-1.4", "5000")]));
    assert_eq!(light(item(&act(&r.ins, "/api/doctor/auto", "{}").0, "camera")), "green");
    set_sys(&r, &sysfs(&r.b.join("fake"), "other", &[("3-1.5", "5000")]));
    let (a, _) = act(&r.ins, "/api/doctor/auto", "{}");
    assert_eq!((light(item(&a, "camera")), item(&a, "camera").at("reason").as_str()), ("red", Some("other_port")));
    assert_eq!(act(&r.ins, "/api/doctor/test/start", "{}").1, 200);
    let img = grey(64, 48, 100);
    for (v, notes) in [(100u8, "[]"), (120, r#"["bright"]"#)] {
        let reply = shot(&r, 1, &[(10.0, 10.0, 3.0, "ok")], &img);
        lock(&r.ins.core).held = Some(Held { serial: 1, img: Arc::new(grey(64, 48, v)), shapes: Arc::new(vec![]) });
        let (out, _) = r.ins.doctor_answer(&reply, 1, false);
        assert_eq!((light(out.at("result")), dumps(out.at("result").at("notes")).as_str()), ("green", notes), "밝기 {v}");
    }
    set_sys(&r, &sysfs(&r.b.join("fake"), "same2", &[("3-1.4", "5000")]));
    for k in 2..=5i64 {
        let reply = shot(&r, k, &[(10.0, 10.0, 3.0, "ok")], &img);
        r.ins.doctor_answer(&reply, k as u32, false);
    }
    let (w, code) = act(&r.ins, "/api/doctor/finish", "{}");
    assert_eq!((code, w.at("reference_written")), (200, &Py::Bool(false)), "{}", dumps(&w));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    assert!(lines(&r.b.join(SETUP_LOG_FILE))[0].reference, "기준과 견줬다고 적는다");
    done(r);

    let r = rig("check_other", Some("on"), false);
    std::fs::write(r.b.join(SETUP_REF_FILE), text.replace("PART-01", "PART-02")).unwrap();
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").0.at("reference"), &Py::Bool(false));
    std::fs::write(r.b.join(SETUP_REF_FILE), "{not json").unwrap();
    assert_eq!(act(&r.ins, "/api/doctor/open", "{}").0.at("reference"), &Py::Bool(false));
    done(r);
}

#[test]
fn doctor_host_check_line_and_welcome_are_pure() {
    let items = auto_items(&good_auto());
    let faces = vec![
        Some(FaceLine { face: 1, light: Light::Green, id: "A".into(), e: Some(0.97), brightness: Some(80.0), found: 5, expected: 5, read: 3, ..FaceLine::default() }),
        Some(FaceLine { face: 2, light: Light::Red, reason: "unknown".into(), ..FaceLine::default() }),
        Some(FaceLine { face: 3, light: Light::Green, id: "C".into(), e: Some(0.99), brightness: Some(100.0), found: 6, expected: 6, read: 0, notes: vec!["low_conf".into()], ..FaceLine::default() }),
        None,
    ];
    let height = Verdict::of(Light::Yellow, "replace", Some(0.92));
    let input = |last_e3: Option<f64>| LineIn {
        time: "2024-10-23T16:00:00".into(),
        mode: Mode::Reference,
        product: "PART-01",
        model: "m.rknn",
        camera: RefCamera { name: "Basler a2A2048-114ucBAS".into(), usb_path: "3-1.4".into(), speed: "5000".into(), frame: [1024, 768], values: Value::Null },
        reference: false,
        items: &items,
        height: Some(&height),
        bright: None,
        focus: true,
        glare: false,
        faces: &faces,
        last_e3,
    };
    let l = check_line(&input(Some(0.981)));
    assert_eq!(l.height_e, Some(0.981), "마지막 보기가 측정한 값이 먼저");
    assert_eq!(check_line(&input(None)).height_e, Some(0.99), "없으면 3 면을 찍을 때의 값");
    assert_eq!(l.e_median, Some(0.98));
    assert_eq!(l.records, ["A", "C"]);
    assert_eq!(l.faces.len(), 3, "찍은 면만");
    assert_eq!(l.steps.iter().map(|e| (e.key.as_str(), e.light)).collect::<Vec<_>>(), [("auto", Light::Green), ("height", Light::Yellow), ("focus", Light::Green), ("bright", Light::Grey), ("glare", Light::Grey), ("test", Light::Red)]);
    assert_eq!((l.steps[1].reason.as_str(), l.steps[1].num, l.steps[5].num), ("replace", Some(0.92), Some(2.0)));
    assert_eq!(l.not_green, ["height", "bright", "glare", "test"]);
    assert_eq!(serde_json::from_str::<CheckLine>(&dstore::line_text(&l)).unwrap(), l);
    assert!(!dstore::line_text(&l).contains('\n'));
    let rf = reference_of_line(&l);
    assert_eq!((rf.version, rf.height_face, rf.height_e, rf.e_median, rf.model.as_str()), (REF_VERSION, HEIGHT_FACE, Some(0.981), Some(0.98), "m.rknn"));
    assert_eq!(rf.faces, [RefFace { face: 1, e: Some(0.97), brightness: Some(80.0) }, RefFace { face: 2, e: None, brightness: None }, RefFace { face: 3, e: Some(0.99), brightness: Some(100.0) }]);
    assert_eq!(dstore::reference_of(&dstore::reference_text(&rf)), Some(rf));
    let w = welcome_reply("Part 01", "PART-01", "2024-10-23", &face_lights(&faces), &[(1, 5), (3, 7)], &l.steps, true);
    assert_eq!(
        dumps(&w),
        concat!(
            r#"{"ok": true, "welcome": {"name": "Part 01", "code": "PART-01", "date": "2024-10-23", "faces": ["#,
            r#"{"face": 1, "light": "green", "photo": "/api/define/photo?product=PART-01&face=1&v=5"}, {"face": 2, "light": "red", "photo": ""}, "#,
            r#"{"face": 3, "light": "green", "photo": "/api/define/photo?product=PART-01&face=3&v=7"}, {"face": 4, "light": "grey", "photo": ""}], "#,
            r#""steps": [{"key": "auto", "light": "green"}, {"key": "height", "light": "yellow"}, {"key": "focus", "light": "green"}, {"key": "bright", "light": "grey"}, "#,
            r#"{"key": "glare", "light": "grey"}, {"key": "test", "light": "red"}]}, "reference_written": true}"#
        )
    );
    let t = test_reply(faces[2].as_ref().unwrap(), Some(3), Some(0.0), &faces, false);
    assert_eq!(
        dumps(&t),
        concat!(
            r#"{"ok": true, "result": {"face": 3, "light": "green", "reason": "", "num": 0.0, "id": "C", "got": 3, "found": 6, "expected": 6, "read": 0, "notes": ["low_conf"], "e": 0.99, "brightness": 100.0}, "#,
            r#""faces": [{"face": 1, "light": "green", "reason": "", "notes": []}, {"face": 2, "light": "red", "reason": "unknown", "notes": []}, "#,
            r#"{"face": 3, "light": "green", "reason": "", "notes": ["low_conf"]}, {"face": 4, "light": "grey", "reason": "", "notes": []}], "#,
            r#""next": 2, "e_median": 0.98, "can_finish": false}"#
        )
    );
}
