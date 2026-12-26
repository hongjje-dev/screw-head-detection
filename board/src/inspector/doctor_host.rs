//! 설치 점검 요청(/api/doctor/...)을 처리한다.
//! USB, 보드, 저장 폴더의 값을 읽어 자동 점검의 답을 만든다.
//! 지금 화면의 크기와 밝기를 판정하고, 면마다 시험 검사를 한다.
//! 끝낼 때 점검 기록과 기준 파일을 쓴다.

use super::{Inspector, lock, os_text, too_old};
use crate::inspector::conv::{face_defs, py_from_json, reference_of};
use crate::inspector::logic::{self, err, ok_with};
use crate::inspector::{matched, turned_host};
use screw_rs::cv::Image;
use screw_rs::doctor::rules::{self, BoardIn, BrightIn, CameraIn, ClockIn, DirKind, FaceIn, HeightIn, ModelIn, ProductIn, StorageIn, TestIn, UsbDev};
use screw_rs::doctor::store::{self as dstore, CheckLine, Entry, FaceLine, RefCamera, RefFace};
use screw_rs::doctor::{self, HEIGHT_FACE, ITEMS, Item, Light, Mode, PROBE_EVERY_S, REF_VERSION, SETUP_LOG_FILE, SETUP_REF_FILE, STEPS, Step, Verdict, scale};
use screw_rs::face_match::{FaceLayout, Matcher};
use screw_rs::inspect::{self, Mark, MarkKind, ScrewStatus, Summary};
use screw_rs::model::Det;
use screw_rs::store::{self, Dict, Py, place, py_eq, py_str};
use screw_rs::tuning_search as ts;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub(super) const CLOSED_TEXT: &str = "설치 점검이 닫혀 있습니다";
pub(super) const CANNOT_FINISH_TEXT: &str = "끝낼 수 없습니다";
pub(super) const NOT_STARTED_TEXT: &str = "시험 검사를 시작하지 않았습니다";
pub(super) const BAD_FACE_TEXT: &str = "면 번호가 잘못됐습니다";
const BAD_REPLY_TEXT: &str = "검사 오류";
const LOOK_SOURCE: &str = "설치 점검";
const SYS_ROOT: &str = "/sys";
const USB_DIR: &str = "bus/usb/devices";
const AUTOSUSPEND_FILE: &str = "module/usbcore/parameters/autosuspend";
const CPUFREQ_DIR: &str = "devices/system/cpu/cpufreq";

#[derive(Clone, Debug)]
pub(super) struct Session {
    mode: Mode,
    reference: Option<dstore::Reference>,
    sys: PathBuf,
    down_since: Option<Instant>,
    probe: Option<(Instant, bool)>,
    test_started: bool,
    pending_ask: Option<u32>,
    faces: Vec<Option<FaceLine>>,
    items: Vec<(Item, Verdict)>,
    memo: Memo,
    flow: Option<flow_host::FlowMemo>,
}

pub(super) struct LookNow {
    out: Looked,
    img: Arc<Image>,
    face: Option<u32>,
    found: usize,
    expected: usize,
    marks: Vec<Mark>,
    layouts: Vec<FaceLayout>,
    dets: Vec<Det>,
    guide: Option<[f64; 4]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Memo {
    pub last_e3: Option<f64>,
    pub height: Option<Verdict>,
    pub bright: Option<(Verdict, bool)>,
}

pub(super) fn remember(m: &Memo, out: &Looked) -> Memo {
    Memo {
        last_e3: if out.height.light == Light::Grey { m.last_e3 } else { out.e.or(m.last_e3) },
        height: Some(rules::keep_height(m.height.as_ref(), &out.height)),
        bright: Some(rules::keep_bright(m.bright.as_ref(), &out.bright, out.on_face)),
    }
}

struct Facts {
    items: Vec<(Item, Verdict)>,
    cam_text: String,
    usb: Option<UsbDev>,
    frame: Option<(u32, u32)>,
    model: String,
    code: String,
    name: String,
    faces_n: u32,
    photos: Vec<(u32, i64)>,
}

fn read_text(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

pub(super) fn usb_devices(root: &Path) -> Vec<UsbDev> {
    let Ok(rd) = std::fs::read_dir(root) else { return vec![] };
    let devs = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let d = e.path();
            let vendor = read_text(&d.join("idVendor"))?;
            rules::usb_dev(&name, &vendor, read_text(&d.join("speed")).as_deref(), read_text(&d.join("power/control")).as_deref())
        })
        .collect();
    rules::usb_sorted(devs)
}

pub(super) fn board_in(sys: &Path, cam: Option<&str>) -> BoardIn {
    let auto = read_text(&sys.join(AUTOSUSPEND_FILE));
    let control = cam.and_then(|c| read_text(&sys.join(USB_DIR).join(c).join("power/control")));
    let mut policies: Vec<PathBuf> = std::fs::read_dir(sys.join(CPUFREQ_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("policy")))
        .map(|e| e.path())
        .collect();
    policies.sort();
    let governors: Vec<String> = policies.iter().filter_map(|p| read_text(&p.join("scaling_governor"))).collect();
    rules::board_of(auto.as_deref(), control.as_deref(), &governors)
}

fn sync_dir(path: &Path) {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::File::open(dir).and_then(|d| d.sync_all());
    }
}

pub(super) fn write_synced(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    if let Err(e) = written.and_then(|()| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    sync_dir(path);
    Ok(())
}

pub(super) fn append_synced(path: &Path, line: &str) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(format!("{line}\n").as_bytes())?;
    f.sync_all()?;
    sync_dir(path);
    Ok(())
}

pub(super) fn dir_kind(root: &Path) -> DirKind {
    match std::fs::metadata(root) {
        Ok(m) if m.is_dir() => DirKind::Dir,
        Ok(_) => DirKind::Other,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DirKind::Missing,
        Err(_) => DirKind::Other,
    }
}

pub(super) fn probe_write(root: &Path) -> bool {
    let f = root.join(place::probe_name(std::process::id()));
    let once = || -> std::io::Result<()> {
        let mut h = std::fs::OpenOptions::new().write(true).create_new(true).open(&f)?;
        let wrote = h.write_all(b"1");
        drop(h);
        let removed = std::fs::remove_file(&f);
        wrote.and(removed)
    };
    match once() {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => std::fs::remove_file(&f).is_ok() && once().is_ok(),
        Err(_) => false,
    }
}

pub(super) fn newest_day(root: &Path) -> Option<String> {
    let names: Vec<String> = std::fs::read_dir(root).ok()?.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).collect();
    rules::newest_day(&names)
}

fn obj(kv: Vec<(&str, Py)>) -> Py {
    Py::Dict(Dict(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
}

fn num_py(v: Option<f64>) -> Py {
    v.filter(|x| x.is_finite()).map_or(Py::Null, Py::Float)
}

fn face_py(v: Option<u32>) -> Py {
    v.map_or(Py::Null, |f| Py::from(i64::from(f)))
}

fn r2(x: f64) -> Py {
    num_py(Some((x * 100.0).round() / 100.0))
}

fn notes_py(notes: &[String]) -> Py {
    Py::List(notes.iter().map(|n| Py::from(n.as_str())).collect())
}

fn entry_py(key: &str, v: &Verdict) -> Py {
    obj(vec![("key", key.into()), ("light", v.light.key().into()), ("reason", v.reason.as_str().into()), ("num", num_py(v.num))])
}

pub(super) fn photo_url(code: &str, face: u32, v: i64) -> String {
    format!("/api/define/photo?product={code}&face={face}&v={v}")
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct FaceFact {
    pub face: u32,
    pub spots: usize,
    pub photo: bool,
    pub photo_v: i64,
    pub size: Option<(u32, u32)>,
    pub model: String,
}

pub(super) fn face_facts(listing: &[Py]) -> Vec<FaceFact> {
    let dim = |v: &Py| v.finite_num().filter(|x| *x >= 1.0 && *x <= f64::from(u32::MAX)).map(|x| x as u32);
    listing
        .iter()
        .filter_map(|d| {
            let face = d.at("face").as_int().and_then(|f| u32::try_from(f).ok())?;
            let size = match d.at("size").as_list() {
                Some([w, h]) => dim(w).zip(dim(h)),
                _ => None,
            };
            Some(FaceFact {
                face,
                spots: d.at("points").as_int().and_then(|n| usize::try_from(n).ok()).unwrap_or(0),
                photo: d.at("photo").truthy(),
                photo_v: d.at("photo_v").as_int().and_then(|v| i64::try_from(v).ok()).unwrap_or(0),
                size,
                model: py_str(d.at("model").or(&Py::from(""))),
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct AutoIn {
    pub camera: CameraIn,
    pub model: ModelIn,
    pub product: ProductIn,
    pub storage: StorageIn,
    pub board: BoardIn,
    pub clock: ClockIn,
}

pub(super) fn auto_items(i: &AutoIn) -> Vec<(Item, Verdict)> {
    ITEMS
        .iter()
        .map(|&item| {
            let v = match item {
                Item::Camera => rules::camera(&i.camera),
                Item::Model => rules::model(&i.model),
                Item::Product => rules::product(&i.product),
                Item::Storage => rules::storage(&i.storage),
                Item::Board => rules::board(&i.board),
                Item::Clock => rules::clock(&i.clock),
            };
            (item, v)
        })
        .collect()
}

fn light_of(items: &[(Item, Verdict)], item: Item) -> Light {
    items.iter().find(|(i, _)| *i == item).map_or(Light::Grey, |(_, v)| v.light)
}

pub(super) fn face_lights(faces: &[Option<FaceLine>]) -> Vec<Light> {
    faces.iter().map(|f| f.as_ref().map_or(Light::Grey, |f| f.light)).collect()
}

pub(super) fn finishable(items: &[(Item, Verdict)], faces: &[Option<FaceLine>]) -> bool {
    rules::can_finish(light_of(items, Item::Camera), light_of(items, Item::Storage), rules::test_light(&face_lights(faces)))
}

pub(super) fn auto_fields(items: &[(Item, Verdict)], cam_text: &str, can_finish: bool) -> Vec<(&'static str, Py)> {
    vec![
        ("items", Py::List(items.iter().map(|(i, v)| entry_py(i.key(), v)).collect())),
        ("light", rules::auto_light(items).key().into()),
        ("waiting", (light_of(items, Item::Camera) == Light::Grey).into()),
        ("cam_text", cam_text.into()),
        ("can_finish", can_finish.into()),
    ]
}

pub(super) fn auto_reply(items: &[(Item, Verdict)], cam_text: &str, can_finish: bool) -> Py {
    ok_with(auto_fields(items, cam_text, can_finish))
}

pub(super) fn sure_face(res: &Dict) -> (Option<u32>, bool) {
    let face = res.at("face").as_int().and_then(|f| u32::try_from(f).ok());
    let sure = res.at("face_sure").truthy() && !res.at("face_best").is_null() && py_eq(res.at("face_best"), res.at("face"));
    (face, sure)
}

pub(super) struct LookIn<'a> {
    pub k: u64,
    pub size: (usize, usize),
    pub face: Option<u32>,
    pub sure: bool,
    pub summary: &'a Summary,
    pub marks: &'a [Mark],
    pub brightness: f64,
    pub clipped: f64,
    pub layouts: &'a [FaceLayout],
    pub code: &'a str,
    pub photos: &'a [(u32, i64)],
    pub reference: Option<&'a dstore::Reference>,
    pub undo: bool,
}

pub(super) struct Looked {
    pub reply: Py,
    pub e: Option<f64>,
    pub height: Verdict,
    pub bright: Verdict,
    pub on_face: bool,
    pub fit: Option<scale::Fit>,
    pub target: f64,
}

pub(super) fn look_reply(i: &LookIn) -> Looked {
    let shown: Vec<&Mark> = i.marks.iter().filter(|m| m.kind != MarkKind::Ignored).collect();
    let joined = shown.len() == i.summary.screws.len();
    let screws: Vec<(usize, [f64; 3], bool, bool)> = i
        .summary
        .screws
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let at = if joined { [shown[k].det.x, shown[k].det.y, shown[k].det.r] } else { [s.x as f64, s.y as f64, s.r as f64] };
            (s.n, at, s.status != ScrewStatus::Missing, s.status == ScrewStatus::Ok)
        })
        .collect();
    let face = i.face.filter(|_| i.sure);
    let layout_of = |k: u32| i.layouts.iter().find(|l| l.face == k);
    let fit = if joined && face == Some(HEIGHT_FACE) { layout_of(HEIGHT_FACE).and_then(|l| scale::fit(&l.spots, &scale::seen_of_marks(i.marks))) } else { None };
    let e = fit.map(|f| f.e);
    let h = rules::height(&HeightIn { face, sure: i.sure, found: i.summary.found, expected: i.summary.expected, e, ref_e: dstore::ref_height(i.reference) });
    let (w, hh) = (i.size.0 as f64, i.size.1 as f64);
    let targets = layout_of(HEIGHT_FACE).map(|l| scale::targets(&l.spots, fit.as_ref(), h.target, (w, hh))).unwrap_or_default();
    let ref_b = dstore::ref_brightness(i.reference, Some(face.unwrap_or(HEIGHT_FACE)));
    let b = rules::bright(&BrightIn { brightness: Some(i.brightness), ref_b });
    let lines = !i.summary.screws.iter().any(|s| s.status == ScrewStatus::Found);
    let read = |v: Py| if lines { v } else { Py::Null };
    let unread: Vec<Py> = screws.iter().filter(|s| s.2 && !s.3).map(|s| Py::from(s.0)).collect();
    let focus = face
        .and_then(|f| {
            let s = screws.iter().find(|s| s.2)?;
            let spot = layout_of(f)?.spots.get(s.0.checked_sub(1)?)?;
            let v = i.photos.iter().find(|p| p.0 == f)?.1;
            Some(obj(vec![
                ("n", s.0.into()),
                ("x", r2(s.1[0])),
                ("y", r2(s.1[1])),
                ("r", r2(s.1[2])),
                ("photo", photo_url(i.code, f, v).into()),
                ("px", r2(spot[0])),
                ("py", r2(spot[1])),
                ("pr", r2(spot[2])),
            ]))
        })
        .unwrap_or(Py::Null);
    let screws_py = screws.iter().map(|s| obj(vec![("n", s.0.into()), ("x", r2(s.1[0])), ("y", r2(s.1[1])), ("r", r2(s.1[2])), ("found", s.2.into()), ("read", s.3.into())])).collect();
    let reply = ok_with(vec![
        ("k", Py::Int(i128::from(i.k))),
        ("w", i.size.0.into()),
        ("h", i.size.1.into()),
        ("face", face_py(face)),
        ("sure", i.sure.into()),
        ("found", i.summary.found.into()),
        ("expected", i.summary.expected.into()),
        ("missing", i.summary.missing.into()),
        ("read", read(i.summary.read.into())),
        ("unread", read(i.summary.unread.into())),
        ("brightness", num_py(Some(i.brightness))),
        ("clipped", num_py(Some(i.clipped))),
        ("screws", Py::List(screws_py)),
        ("e", num_py(e)),
        ("targets", Py::List(targets.iter().map(|t| Py::List(vec![r2(t[0]), r2(t[1]), r2(t[2])])).collect())),
        ("height", obj(vec![("light", h.v.light.key().into()), ("reason", h.v.reason.as_str().into()), ("num", num_py(h.v.num)), ("move", h.mv.key().into()), ("target", num_py(Some(h.target)))])),
        ("bright", obj(vec![("light", b.light.key().into()), ("reason", b.reason.as_str().into()), ("num", num_py(b.num)), ("target", num_py(ref_b))])),
        ("unread_screws", read(Py::List(unread))),
        ("focus", focus),
        ("undo", i.undo.into()),
    ]);
    Looked { reply, e, height: h.v, bright: b, on_face: face == Some(HEIGHT_FACE), fit, target: h.target }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Outcome {
    Error(String),
    Ask(Vec<u32>),
    NotSure,
    Result,
}

pub(super) fn outcome(reply: &Py, asked: u32) -> Outcome {
    let Some(d) = reply.as_dict() else { return Outcome::Error(BAD_REPLY_TEXT.to_string()) };
    if d.contains("error") {
        return Outcome::Error(py_str(d.at("error")));
    }
    if d.contains("ask_face") {
        let choices: Vec<u32> = d.at("ask_face").at("choices").as_list().map(|l| l.iter().filter_map(|f| f.as_int().and_then(|f| u32::try_from(f).ok())).collect()).unwrap_or_default();
        return if choices.contains(&asked) { Outcome::Ask(choices) } else { Outcome::NotSure };
    }
    Outcome::Result
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shot {
    pub face: Option<u32>,
    pub sure: bool,
    pub picked: bool,
    pub found: usize,
    pub expected: usize,
    pub read: usize,
    pub low_found: usize,
    pub id: String,
    pub seen: Vec<Option<(f64, f64)>>,
}

pub(super) fn shot_of(res: &Py) -> Shot {
    let n = |k: &str| res.at(k).as_int().and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
    let d = res.as_dict().cloned().unwrap_or_default();
    let (face, sure) = sure_face(&d);
    let seen = res
        .at("screws")
        .as_list()
        .unwrap_or(&[])
        .iter()
        .map(|s| if s.at("status").as_str() == Some("missing") { None } else { s.at("x").finite_num().zip(s.at("y").finite_num()) })
        .collect();
    Shot {
        face,
        sure,
        picked: res.at("face_by").as_str() == Some(logic::PICKED),
        found: n("found"),
        expected: n("expected"),
        read: n("read"),
        low_found: n("low_found"),
        id: res.at("id").as_str().unwrap_or("").to_string(),
        seen,
    }
}

pub(super) fn photo_proof(rec: &Dict, file: &Path) -> (bool, bool) {
    let photo = std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() > 0);
    if !photo {
        return (false, false);
    }
    let whole = std::fs::read(file).is_ok_and(|b| b.ends_with(&[0xff, 0xd9]));
    let decoded = whole
        && screw_rs::cv::imread(&file.to_string_lossy()).is_ok_and(|img| match rec.at("saved_size").as_list() {
            Some([w, h]) => w.as_int() == Some(img.w as i128) && h.as_int() == Some(img.h as i128),
            _ => true,
        });
    (true, decoded)
}

fn faces_py(faces: &[Option<FaceLine>]) -> Py {
    Py::List(
        faces
            .iter()
            .enumerate()
            .map(|(k, f)| match f {
                Some(f) => obj(vec![("face", face_py(Some(f.face))), ("light", f.light.key().into()), ("reason", f.reason.as_str().into()), ("notes", notes_py(&f.notes))]),
                None => obj(vec![("face", (k + 1).into()), ("light", Light::Grey.key().into()), ("reason", "".into()), ("notes", Py::List(vec![]))]),
            })
            .collect(),
    )
}

fn e_median(faces: &[Option<FaceLine>]) -> Option<f64> {
    scale::median(&faces.iter().flatten().filter_map(|f| f.e).collect::<Vec<_>>())
}

pub(super) fn test_reply(line: &FaceLine, got: Option<u32>, num: Option<f64>, faces: &[Option<FaceLine>], can_finish: bool) -> Py {
    ok_with(vec![
        (
            "result",
            obj(vec![
                ("face", face_py(Some(line.face))),
                ("light", line.light.key().into()),
                ("reason", line.reason.as_str().into()),
                ("num", num_py(num)),
                ("id", line.id.as_str().into()),
                ("got", face_py(got)),
                ("found", line.found.into()),
                ("expected", line.expected.into()),
                ("read", line.read.into()),
                ("notes", notes_py(&line.notes)),
                ("e", num_py(line.e)),
                ("brightness", num_py(line.brightness)),
            ]),
        ),
        ("faces", faces_py(faces)),
        ("next", face_py(rules::next_face(&face_lights(faces)))),
        ("e_median", num_py(e_median(faces))),
        ("can_finish", can_finish.into()),
    ])
}

pub(super) fn step_entries(items: &[(Item, Verdict)], height: Option<&Verdict>, bright: Option<&Verdict>, focus: bool, glare: bool, faces: &[Light]) -> Vec<Entry> {
    let grey = Verdict::of(Light::Grey, "", None);
    STEPS
        .iter()
        .map(|&s| {
            let v = match s {
                Step::Auto => Verdict::of(rules::auto_light(items), "", None),
                Step::Height => height.cloned().unwrap_or_else(|| grey.clone()),
                Step::Focus => Verdict::of(rules::tick(focus), "", None),
                Step::Bright => bright.cloned().unwrap_or_else(|| grey.clone()),
                Step::Glare => Verdict::of(rules::tick(glare), "", None),
                Step::Test => Verdict::of(rules::test_light(faces), "", Some(faces.iter().filter(|l| **l == Light::Green).count() as f64)),
            };
            Entry::of(s.key(), &v)
        })
        .collect()
}

pub(super) struct LineIn<'a> {
    pub time: String,
    pub mode: Mode,
    pub product: &'a str,
    pub model: &'a str,
    pub camera: RefCamera,
    pub reference: bool,
    pub items: &'a [(Item, Verdict)],
    pub height: Option<&'a Verdict>,
    pub bright: Option<&'a Verdict>,
    pub focus: bool,
    pub glare: bool,
    pub faces: &'a [Option<FaceLine>],
    pub last_e3: Option<f64>,
}

pub(super) fn check_line(i: &LineIn) -> CheckLine {
    let items: Vec<Entry> = i.items.iter().map(|(it, v)| Entry::of(it.key(), v)).collect();
    let steps = step_entries(i.items, i.height, i.bright, i.focus, i.glare, &face_lights(i.faces));
    let faces: Vec<FaceLine> = i.faces.iter().flatten().cloned().collect();
    let not_green = dstore::not_green(&items, &steps);
    CheckLine {
        time: i.time.clone(),
        mode: i.mode.key().to_string(),
        product: i.product.to_string(),
        model: i.model.to_string(),
        camera: i.camera.clone(),
        reference: i.reference,
        height_e: i.last_e3.or_else(|| faces.iter().find(|f| f.face == HEIGHT_FACE).and_then(|f| f.e)),
        e_median: e_median(i.faces),
        records: faces.iter().filter(|f| !f.id.is_empty()).map(|f| f.id.clone()).collect(),
        items,
        steps,
        faces,
        focus: i.focus,
        glare: i.glare,
        not_green,
        flow: None,
    }
}

pub(super) fn reference_of_line(l: &CheckLine) -> dstore::Reference {
    dstore::Reference {
        version: REF_VERSION,
        time: l.time.clone(),
        product: l.product.clone(),
        model: l.model.clone(),
        camera: l.camera.clone(),
        height_face: HEIGHT_FACE,
        height_e: l.height_e,
        e_median: l.e_median,
        faces: l.faces.iter().map(|f| RefFace { face: f.face, e: f.e, brightness: f.brightness }).collect(),
    }
}

pub(super) fn welcome_reply(name: &str, code: &str, date: &str, faces: &[Light], photos: &[(u32, i64)], steps: &[Entry], reference_written: bool) -> Py {
    let faces_py = faces
        .iter()
        .enumerate()
        .map(|(k, l)| {
            let f = k as u32 + 1;
            let photo = photos.iter().find(|p| p.0 == f).map_or(String::new(), |p| photo_url(code, f, p.1));
            obj(vec![("face", face_py(Some(f))), ("light", l.key().into()), ("photo", photo.into())])
        })
        .collect();
    let steps_py = steps.iter().map(|e| obj(vec![("key", e.key.as_str().into()), ("light", e.light.key().into())])).collect();
    ok_with(vec![
        ("welcome", obj(vec![("name", name.into()), ("code", code.into()), ("date", date.into()), ("faces", Py::List(faces_py)), ("steps", Py::List(steps_py))])),
        ("reference_written", reference_written.into()),
    ])
}

impl Inspector {
    pub(super) fn doctor_on(&self) -> bool {
        lock(&self.core).settings.data.setup_check().is_some()
    }

    pub(super) fn doctor_act(&self, path: &str, data: &Dict) -> (Py, u16) {
        if path == "/api/doctor/open" {
            return self.doctor_open();
        }
        if let Some(out) = path.strip_prefix("/api/doctor/flow/").and_then(|sub| self.flow_act(sub, data)) {
            return out;
        }
        if !matches!(path, "/api/doctor/auto" | "/api/doctor/look" | "/api/doctor/test/start" | "/api/doctor/test" | "/api/doctor/pick" | "/api/doctor/drop" | "/api/doctor/finish" | "/api/doctor/close") {
            return (err(format!("없는 주소입니다: {}", logic::head(path, 80))), 404);
        }
        if lock(&self.doctor).is_none() {
            return (err(CLOSED_TEXT), 409);
        }
        match path {
            "/api/doctor/auto" => self.doctor_auto(),
            "/api/doctor/look" => self.doctor_look(),
            "/api/doctor/test/start" => self.doctor_test_start(),
            "/api/doctor/test" => self.doctor_shoot(data.at("face"), false),
            "/api/doctor/pick" => self.doctor_shoot(data.at("face"), true),
            "/api/doctor/drop" => self.doctor_drop(),
            "/api/doctor/finish" => self.doctor_finish(data),
            _ => self.doctor_close(),
        }
    }

    fn doctor_file(&self, name: &str) -> PathBuf {
        lock(&self.core).settings.path.with_file_name(name)
    }

    fn doctor_layouts(&self) -> Vec<FaceLayout> {
        let mut c = lock(&self.core);
        let (code, n) = Self::product_faces(&mut c);
        let by_face: Vec<Option<inspect::Reference>> = (1..=n.max(0)).map(|k| c.refs.get(&code, &Py::from(k)).and_then(|r| reference_of(&r))).collect();
        matched::layouts(&by_face)
    }

    fn doctor_open(&self) -> (Py, u16) {
        let (mode, code, name, n) = {
            let mut c = lock(&self.core);
            let mode = doctor::mode_of(c.settings.data.setup_check());
            let p = c.products.current();
            let (code, n) = Self::product_faces(&mut c);
            (mode, code, py_str(p.at("name")), n)
        };
        let Some(mode) = mode else { return (err(CLOSED_TEXT), 409) };
        let read = read_text(&self.doctor_file(SETUP_REF_FILE)).and_then(|t| dstore::reference_of(&t));
        let reference = dstore::reference_for(read, mode, &code);
        self.release_hold();
        let _ = self.set_face(&Py::Null, true);
        let faces_n = u32::try_from(n.max(0)).unwrap_or(0);
        let left = lock(&self.doctor).as_mut().and_then(|s| s.flow.take());
        if let Some(m) = left {
            self.flow_leave(m, ts::PUT_WAIT);
        }
        let flow = self.flow_new();
        let guided = flow.is_some();
        {
            let mut g = lock(&self.doctor);
            let carried = g.as_ref().is_some_and(|s| s.test_started);
            *g = Some(Session {
                mode,
                reference,
                sys: PathBuf::from(SYS_ROOT),
                down_since: None,
                probe: None,
                test_started: carried,
                pending_ask: None,
                faces: vec![None; faces_n as usize],
                items: vec![],
                memo: Memo::default(),
                flow,
            });
        }
        let Some(f) = self.doctor_facts(false) else { return (err(CLOSED_TEXT), 409) };
        let has_ref = lock(&self.doctor).as_ref().is_some_and(|s| s.reference.is_some());
        let mut out = vec![
            ("mode", mode.key().into()),
            ("product", obj(vec![("code", code.as_str().into()), ("name", name.as_str().into()), ("faces", face_py(Some(faces_n)))])),
            ("reference", has_ref.into()),
            ("date", self.clock.now().day_name().into()),
            ("height_face", face_py(Some(HEIGHT_FACE))),
        ];
        out.extend(auto_fields(&f.items, &f.cam_text, false));
        if guided {
            out.push(("flow", true.into()));
        }
        (ok_with(out), 200)
    }

    fn doctor_facts(&self, force: bool) -> Option<Facts> {
        let (reference, sys, down_since, probe) = {
            let g = lock(&self.doctor);
            let s = g.as_ref()?;
            (s.reference.clone(), s.sys.clone(), s.down_since, s.probe)
        };
        let now = Instant::now();
        let (img, _, at) = self.cam.peek_at();
        let (status, ok, still, basler) = (self.cam.status(), self.cam.ok(), self.cam.still(), self.cam.tuner().is_some());
        let (s, code, name, n, listing, matcher, turned, model_error, loaded, model, root, free) = {
            let mut c = lock(&self.core);
            let s = c.settings.data.clone();
            let p = c.products.current();
            let (code, n) = Self::product_faces(&mut c);
            let listing = c.refs.listing(&code, &Py::from(n), false);
            let by_face: Vec<Option<inspect::Reference>> = (1..=n.max(0)).map(|k| c.refs.get(&code, &Py::from(k)).and_then(|r| reference_of(&r))).collect();
            let matcher = matched::matcher_for(s.face_matcher(), &face_defs(&listing), &by_face);
            let turned = if s.auto_face && turned_host::wanted(s.face_matcher(), s.face_photos()) {
                let dir = c.refs.dir.clone();
                store::turned::usable_paths(c.refs.data(), &dir, &code, n)
            } else {
                vec![]
            };
            (s, code, py_str(p.at("name")), n, listing, matcher, turned, c.model_error.clone(), c.loaded, c.model_name.clone(), c.store.root.clone(), c.store.free_bytes())
        };
        let fresh = img.is_some() && !too_old(still, at.map(|t| t.elapsed().as_secs_f64()), s.max_frame_age);
        let down_since = if ok && fresh { None } else { Some(down_since.unwrap_or(now)) };
        let down_s = down_since.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64());
        let usb = usb_devices(&sys.join(USB_DIR));
        let frame = img.as_ref().map(|i| (i.w as u32, i.h as u32));
        let facts = face_facts(&listing);
        let faces_n = u32::try_from(n.max(0)).unwrap_or(0);
        let kind = dir_kind(&root);
        let probe = match kind {
            DirKind::Dir if force || probe.is_none_or(|(t, _)| now.saturating_duration_since(t).as_secs_f64() >= PROBE_EVERY_S) => Some((now, probe_write(&root))),
            DirKind::Dir => probe,
            _ => None,
        };
        let input = AutoIn {
            camera: CameraIn {
                ok,
                fresh,
                state: rules::cam_state(&status),
                down_s,
                basler,
                usb: usb.clone(),
                ref_usb: dstore::ref_usb(reference.as_ref()),
                frame,
                face_sizes: facts.iter().filter_map(|f| f.size).collect(),
            },
            model: ModelIn { error: model_error, npu: loaded, model: model.clone(), face_models: facts.iter().map(|f| f.model.clone()).collect(), ref_model: dstore::ref_model(reference.as_ref()) },
            product: ProductIn {
                code: code.clone(),
                faces_n,
                faces: facts
                    .iter()
                    .map(|f| FaceIn { face: f.face, spots: f.spots, photo: f.photo, size: f.size, turned_missing: turned.iter().filter(|t| t.0 == f.face && !t.2.is_file()).count() })
                    .collect(),
                auto_face: s.auto_face,
                matcher_new: matcher == Matcher::New,
            },
            storage: StorageIn { kind, writable: probe.map(|p| p.1), free },
            board: board_in(&sys, usb.first().map(|u| u.path.as_str())),
            clock: ClockIn { today: self.clock.now().day_name(), newest_day: newest_day(&root) },
        };
        let items = auto_items(&input);
        {
            let mut g = lock(&self.doctor);
            let sess = g.as_mut()?;
            (sess.down_since, sess.probe, sess.items) = (down_since, probe, items.clone());
        }
        Some(Facts { items, cam_text: status, usb: usb.into_iter().next(), frame, model, code, name, faces_n, photos: facts.iter().filter(|f| f.photo).map(|f| (f.face, f.photo_v)).collect() })
    }

    fn doctor_auto(&self) -> (Py, u16) {
        let Some(f) = self.doctor_facts(false) else { return (err(CLOSED_TEXT), 409) };
        let can = lock(&self.doctor).as_ref().is_some_and(|s| finishable(&f.items, &s.faces));
        (auto_reply(&f.items, &f.cam_text, can), 200)
    }

    fn doctor_look(&self) -> (Py, u16) {
        let now = match self.look_now() {
            Ok(n) => n,
            Err(e) => return e,
        };
        let out = match now.guide {
            Some(b) => size_host::with_size(now.out, &b, &now.layouts, &now.dets, now.img.w as f64),
            None => now.out,
        };
        (out.reply, 200)
    }

    fn look_now(&self) -> Result<LookNow, (Py, u16)> {
        if self.busy() {
            return Err((err(logic::BUSY_TEXT), 409));
        }
        if self.cam.tuner().is_some_and(|t| t.fitting() || t.searching()) {
            return Err((err(screw_rs::tuning_fit::RUNNING_TEXT), 409));
        }
        let (img, k, at) = self.cam.peek_at();
        let (max_age, auto) = {
            let c = lock(&self.core);
            (c.settings.data.max_frame_age, c.settings.data.auto_face)
        };
        let Some(img) = img.filter(|_| !too_old(self.cam.still(), at.map(|t| t.elapsed().as_secs_f64()), max_age)) else {
            return Err((err(logic::NO_CAMERA_TEXT), 503));
        };
        let ins = match self.inspect(&img, LOOK_SOURCE, auto) {
            Ok(Some(i)) => i,
            Ok(None) => {
                let e = lock(&self.core).model_error.clone();
                return Err((err(if e.is_empty() { logic::NO_MODEL_TEXT.to_string() } else { e }), 503));
            }
            Err(e) => return Err((err(format!("검사 오류: {e}")), 500)),
        };
        let (brightness, clipped) = ts::look(&img);
        let (face, sure) = sure_face(&ins.res);
        let (code, photos, guide) = {
            let mut c = lock(&self.core);
            let (code, n) = Self::product_faces(&mut c);
            let photos: Vec<(u32, i64)> = face_facts(&c.refs.listing(&code, &Py::from(n), false)).iter().filter(|f| f.photo).map(|f| (f.face, f.photo_v)).collect();
            let guide = doctor::guide::box_for(c.settings.data.setup_check(), &c.settings.data.size_guide().map_or(Py::Null, py_from_json), &code);
            (code, photos, guide)
        };
        let layouts = self.doctor_layouts();
        let undo = self.undo_ready();
        let reference = lock(&self.doctor).as_ref().and_then(|s| s.reference.clone());
        let out = look_reply(&LookIn {
            k,
            size: (img.w, img.h),
            face,
            sure,
            summary: &ins.summary,
            marks: &ins.marks,
            brightness,
            clipped,
            layouts: &layouts,
            code: &code,
            photos: &photos,
            reference: reference.as_ref(),
            undo,
        });
        if let Some(s) = lock(&self.doctor).as_mut() {
            s.memo = remember(&s.memo, &out);
        }
        Ok(LookNow { out, img, face: face.filter(|_| sure), found: ins.summary.found, expected: ins.summary.expected, marks: ins.marks, layouts, dets: ins.all, guide })
    }

    fn doctor_test_start(&self) -> (Py, u16) {
        let e = self.new_unit();
        if !e.is_empty() {
            return (err(e), 409);
        }
        let n = {
            let mut c = lock(&self.core);
            c.asked = None;
            Self::product_faces(&mut c).1
        };
        let faces: Vec<Option<FaceLine>> = vec![None; usize::try_from(n.max(0)).unwrap_or(0)];
        let mut g = lock(&self.doctor);
        let Some(s) = g.as_mut() else { return (err(CLOSED_TEXT), 409) };
        (s.test_started, s.pending_ask, s.faces) = (true, None, faces.clone());
        (ok_with(vec![("faces", faces_py(&faces)), ("next", face_py(rules::next_face(&face_lights(&faces))))]), 200)
    }

    fn doctor_shoot(&self, face: &Py, pick: bool) -> (Py, u16) {
        let (started, faces_n, pending) = match lock(&self.doctor).as_ref() {
            Some(s) => (s.test_started, s.faces.len(), s.pending_ask),
            None => return (err(CLOSED_TEXT), 409),
        };
        if !started {
            return (err(NOT_STARTED_TEXT), 409);
        }
        let Some(n) = face.as_int().and_then(|f| u32::try_from(f).ok()).filter(|f| *f >= 1 && (*f as usize) <= faces_n) else {
            return (err(BAD_FACE_TEXT), 400);
        };
        let reply = if pick {
            if pending != Some(n) {
                return (err(logic::NO_ASKED_TEXT), 409);
            }
            self.capture_picked(&Py::from(i64::from(n)))
        } else {
            self.doctor_pending(None);
            self.capture(None)
        };
        self.doctor_answer(&reply, n, pick)
    }

    fn doctor_pending(&self, v: Option<u32>) {
        if let Some(s) = lock(&self.doctor).as_mut() {
            s.pending_ask = v;
        }
    }

    fn doctor_answer(&self, reply: &Py, n: u32, pick: bool) -> (Py, u16) {
        let set_pending = |v: Option<u32>| self.doctor_pending(v);
        match outcome(reply, n) {
            Outcome::Error(e) => {
                if lock(&self.core).asked.is_none() {
                    set_pending(None);
                }
                (err(e), 409)
            }
            Outcome::Ask(_) => {
                set_pending(Some(n));
                (ok_with(vec![("ask", obj(vec![("face", face_py(Some(n)))]))]), 200)
            }
            Outcome::NotSure => {
                lock(&self.core).asked = None;
                set_pending(None);
                let line = FaceLine { face: n, light: Light::Red, reason: "unknown".to_string(), ..FaceLine::default() };
                self.doctor_keep(line, None, None)
            }
            Outcome::Result => {
                set_pending(None);
                self.doctor_result(reply, n, pick)
            }
        }
    }

    fn doctor_proof(&self, id: &str) -> (bool, bool, bool) {
        let Some(day) = logic::id_day(id) else { return (false, false, false) };
        let Some((rec, _, file)) = self.record_file(&day, id) else { return (false, false, false) };
        let (photo, decoded) = photo_proof(&rec, &file);
        (true, photo, decoded)
    }

    fn doctor_result(&self, reply: &Py, n: u32, picked: bool) -> (Py, u16) {
        let shot = shot_of(reply);
        let (line, photo, decoded) = self.doctor_proof(&shot.id);
        let (held, free) = {
            let c = lock(&self.core);
            (c.held.as_ref().map(|h| Arc::clone(&h.img)), c.store.free_bytes())
        };
        let brightness = held.map(|img| ts::look(&img).0);
        self.release_hold();
        let layouts = self.doctor_layouts();
        let e = if shot.face == Some(n) { layouts.iter().find(|l| l.face == n).and_then(|l| scale::fit(&l.spots, &shot.seen)).map(|f| f.e) } else { None };
        let ref_b = lock(&self.doctor).as_ref().and_then(|s| dstore::ref_brightness(s.reference.as_ref(), Some(n)));
        let out = rules::test_face(&TestIn {
            asked: n,
            face: shot.face,
            sure: shot.sure,
            picked: picked || shot.picked,
            found: shot.found,
            expected: shot.expected,
            read: shot.read,
            low_found: shot.low_found,
            id: shot.id.clone(),
            line,
            photo,
            decoded,
            free,
            brightness,
            ref_b,
        });
        let fl = FaceLine { face: n, light: out.v.light, reason: out.v.reason.clone(), id: shot.id, e, brightness, found: shot.found, expected: shot.expected, read: shot.read, notes: out.notes };
        self.doctor_keep(fl, shot.face, out.v.num)
    }

    fn doctor_keep(&self, line: FaceLine, got: Option<u32>, num: Option<f64>) -> (Py, u16) {
        let mut g = lock(&self.doctor);
        let Some(s) = g.as_mut() else { return (err(CLOSED_TEXT), 409) };
        if let Some(slot) = (line.face as usize).checked_sub(1).and_then(|k| s.faces.get_mut(k)) {
            *slot = Some(line.clone());
        }
        (test_reply(&line, got, num, &s.faces, finishable(&s.items, &s.faces)), 200)
    }

    fn doctor_drop(&self) -> (Py, u16) {
        lock(&self.core).asked = None;
        if let Some(s) = lock(&self.doctor).as_mut() {
            s.pending_ask = None;
        }
        (ok_with(vec![]), 200)
    }

    fn doctor_finish(&self, data: &Dict) -> (Py, u16) {
        let Some(f) = self.doctor_facts(true) else { return (err(CLOSED_TEXT), 409) };
        let Some(s) = lock(&self.doctor).clone() else { return (err(CLOSED_TEXT), 409) };
        if !finishable(&f.items, &s.faces) {
            return (err(CANNOT_FINISH_TEXT), 409);
        }
        let (focus, glare) = (matches!(data.at("focus"), Py::Bool(true)), matches!(data.at("glare"), Py::Bool(true)));
        let now = self.clock.now();
        let camera = self.ref_camera(&f);
        let line = check_line(&LineIn {
            time: now.iso_seconds(),
            mode: s.mode,
            product: &f.code,
            model: &f.model,
            camera,
            reference: s.reference.is_some(),
            items: &f.items,
            height: s.memo.height.as_ref(),
            bright: s.memo.bright.as_ref().map(|b| &b.0),
            focus,
            glare,
            faces: &s.faces,
            last_e3: s.memo.last_e3,
        });
        let reference = s.mode == Mode::Reference;
        if reference
            && let Err(e) = write_synced(&self.doctor_file(SETUP_REF_FILE), &dstore::reference_text(&reference_of_line(&line)))
        {
            return (err(os_text(&e)), 500);
        }
        if let Err(e) = append_synced(&self.doctor_file(SETUP_LOG_FILE), &dstore::line_text(&line)) {
            return (err(os_text(&e)), 500);
        }
        let mut lights = face_lights(&s.faces);
        lights.resize(f.faces_n as usize, Light::Grey);
        (welcome_reply(&f.name, &f.code, &now.day_name(), &lights, &f.photos, &line.steps, reference), 200)
    }

    fn ref_camera(&self, f: &Facts) -> RefCamera {
        let values = self.tuning_record().and_then(|j| serde_json::from_str(&store::dumps(&py_from_json(&j))).ok()).unwrap_or(serde_json::Value::Null);
        RefCamera {
            name: self.cam.name().unwrap_or_default(),
            usb_path: f.usb.as_ref().map(|u| u.path.clone()).unwrap_or_default(),
            speed: f.usb.as_ref().map(|u| u.speed.clone()).unwrap_or_default(),
            frame: f.frame.map_or([0, 0], |(w, h)| [w, h]),
            values,
        }
    }

    fn doctor_close(&self) -> (Py, u16) {
        let Some(mut s) = lock(&self.doctor).take() else { return (err(CLOSED_TEXT), 409) };
        if let Some(m) = s.flow.take() {
            self.flow_leave(m, ts::PUT_WAIT);
        }
        lock(&self.core).asked = None;
        if s.test_started {
            let _ = self.new_unit();
        }
        self.release_hold();
        (ok_with(vec![]), 200)
    }
}

#[path = "doctor_flow_host.rs"]
mod flow_host;

#[path = "doctor_size_host.rs"]
mod size_host;

#[cfg(test)]
#[path = "doctor_host_tests.rs"]
mod tests;
