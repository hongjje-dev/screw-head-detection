//! 검사기의 순수 규칙. 카메라나 파일을 직접 읽지 않는다.
//! 결과 JSON 과 상태 JSON 만들기, 오늘 기록과 시간 목록, 화면에 보일 그림 고르기,
//! 요청 값의 검사, 면을 되묻는 후보, 등록 자리 놓기를 한다.

use screw_rs::camera::Loss;
use screw_rs::draw::HintIn;
use screw_rs::face::{self, FaceRec, Found, Pick};
use screw_rs::inspect::{Reference, Summary};
use screw_rs::model::{Det, round_to};
use screw_rs::settings::HISTORY_KEYS;
use screw_rs::store::{COUNT_MAX, Dict, Py, Score, clean_points, count_no, date_ok, face_no, id_ok, py_str};
use std::sync::Arc;

use super::conv::py_of;

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub history_max: usize,
    pub crops_keep: usize,
    pub tile: i64,
    pub tile_max: i64,
    pub live_tile_sec: f64,
    pub hold_sec: f64,
    pub stale_sec: f64,
    pub max_pixels: u64,
    pub name_max: usize,
    pub delete_max: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            history_max: 30,
            crops_keep: 4,
            tile: 128,
            tile_max: 120,
            live_tile_sec: 1.0,
            hold_sec: 3600.0,
            stale_sec: 3.0,
            max_pixels: 50_000_000,
            name_max: 80,
            delete_max: 5000,
        }
    }
}

pub const BUSY_TEXT: &str = "검사 중입니다. 검사가 끝난 뒤에 다시 눌러 주세요";
pub const CAPTURE_BUSY_TEXT: &str = "검사 중입니다";
pub const NO_CAMERA_TEXT: &str = "카메라 화면이 없습니다. 카메라 연결을 확인하세요";
pub const BAD_DATE_TEXT: &str = "날짜가 잘못됐습니다 (예: 2024-09-20)";
pub const BAD_REQUEST_TEXT: &str = "잘못된 요청입니다";
pub const NO_MODEL_TEXT: &str = "모델이 준비되지 않았습니다";
pub const NO_ASKED_TEXT: &str = "기록할 사진이 없습니다. 다시 찍어 주세요";
pub const NO_PICK_TEXT: &str = "그 면으로 기록할 수 없습니다. 다시 찍어 주세요";
pub const CODE_TEXT: &str = "이 부품의 코드로는 정의를 저장할 수 없습니다. 부품 코드를 확인하세요";
pub const DRAFT_FAIL_TEXT: &str = "사진에서 나사를 찾는 중에 오류가 났습니다. 다시 해 주세요";

#[derive(Clone, Debug, PartialEq)]
pub struct PanicReply {
    pub body: Py,
    pub status: u16,
    pub error: Option<String>,
}

pub fn panic_reply(path: &str, text: &str) -> PanicReply {
    match path {
        "/api/capture" | "/api/capture/upload" => {
            let e = format!("검사 오류: {text}");
            PanicReply { body: err(e.clone()), status: 200, error: Some(e) }
        }
        "/api/define/draft/camera" | "/api/define/draft/upload" => PanicReply { body: err(DRAFT_FAIL_TEXT), status: 500, error: None },
        _ => PanicReply { body: err(format!("요청을 처리하지 못했습니다: {text}")), status: 500, error: None },
    }
}

pub fn state_with_error(prev: &Py, text: &str) -> Py {
    let e = Py::Str(format!("검사 오류: {text}"));
    match prev {
        Py::Dict(d) => Py::Dict(d.clone().with("error", e)),
        _ => Py::Dict(Dict(vec![("error".into(), e)])),
    }
}

pub fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub fn err(text: impl Into<String>) -> Py {
    Py::Dict(Dict(vec![("error".into(), Py::Str(text.into()))]))
}

pub fn ok_with(rest: Vec<(&str, Py)>) -> Py {
    Py::Dict(Dict(std::iter::once(("ok".to_string(), Py::Bool(true))).chain(rest.into_iter().map(|(k, v)| (k.to_string(), v))).collect()))
}

#[derive(Clone, Debug)]
pub struct Measured<'a> {
    pub time: String,
    pub ms: f64,
    pub source: &'a str,
    pub model: &'a str,
    pub summary: &'a Summary,
    pub angle_ms: f64,
    pub dets: &'a [Det],
    pub size: (usize, usize),
    pub score: &'a Score,
    pub by_count: Option<(i64, Option<i64>)>,
    pub product: Py,
    pub face: i64,
    pub faces: i64,
    pub pick: Option<(&'a FaceRec, f64, Option<bool>)>,
    pub low: Option<f64>,
    pub ref_moved: bool,
    pub hint: String,
}

pub fn build_result(m: &Measured) -> Dict {
    let mut summary = py_of(m.summary).as_dict().cloned().unwrap_or_default();
    for k in ["labels", "lines", "dets"] {
        summary.remove(k);
    }
    let at = summary.0.iter().position(|(k, _)| k == "screws").map_or(summary.len(), |i| i + 1);
    summary.0.insert(at, ("angle_ms".into(), Py::Int(m.angle_ms.round_ties_even() as i128)));
    if let Some((expected, lacking)) = m.by_count {
        summary.set("expected", expected.into());
        summary.set("missing", lacking.into());
    }
    let mut res = Dict(vec![
        ("time".into(), m.time.as_str().into()),
        ("ms".into(), Py::Int(m.ms.round_ties_even() as i128)),
        ("source".into(), m.source.into()),
        ("model".into(), m.model.into()),
    ]);
    res.0.extend(summary.0);
    let dets = m.dets.iter().map(|d| Py::List(vec![round_int(d.x), round_int(d.y), round_int(d.r), Py::Float(round_to(d.conf, 3))])).collect();
    res.0.extend([
        ("dets".into(), Py::List(dets)),
        ("size".into(), Py::List(vec![m.size.0.into(), m.size.1.into()])),
        ("score".into(), m.score.value.into()),
        ("score_basis".into(), m.score.basis.as_str().into()),
        ("score_min".into(), m.score.low.into()),
        ("product".into(), m.product.clone()),
        ("face".into(), m.face.into()),
        ("faces".into(), m.faces.into()),
        ("unit".into(), Py::Null),
    ]);
    if let Some((rec, wait, snapped)) = m.pick {
        if let Some(d) = py_of(rec).as_dict() {
            res.0.extend(d.0.iter().cloned());
        }
        res.set("face_wait_ms", Py::Int(wait.round_ties_even() as i128));
        if let Some(s) = snapped {
            res.set("ref_snapped", s.into());
        }
    }
    if let Some(low) = m.low {
        res.set("conf_auto", true.into());
        res.set("conf_spot", low.into());
        res.set("low_found", m.summary.low_found.unwrap_or(0).into());
    }
    if m.pick.is_some() {
        res.set("ref_moved", m.ref_moved.into());
    }
    res.set("hint", m.hint.as_str().into());
    res
}

fn round_int(v: f64) -> Py {
    if v.is_finite() { Py::Int(v.round_ties_even() as i128) } else { Py::Null }
}

pub fn hint_in(res: &Dict) -> HintIn {
    let int = |k: &str| res.at(k).as_int().and_then(|v| i64::try_from(v).ok());
    HintIn {
        faces: int("faces"),
        found: int("found"),
        expected: int("expected"),
        ignored: int("ignored"),
        face: int("face"),
        face_by: res.at("face_by").as_str().map(str::to_string),
        face_sure: res.at("face_sure").truthy(),
        face_best: int("face_best"),
    }
}

pub fn history_row(res: &Dict) -> Py {
    Py::Dict(Dict(HISTORY_KEYS.iter().map(|k| (k.to_string(), res.at(k).clone())).collect()))
}

pub fn time_row(ms: Py, angle_ms: Py) -> Py {
    Py::Dict(Dict(vec![("ms".into(), ms), ("angle_ms".into(), angle_ms)]))
}

pub fn times_from_items(items: &[Dict], keep: usize) -> Vec<Py> {
    let zero = Py::Int(0);
    items.iter().take(keep).rev().map(|it| time_row(it.at("ms").or(&zero).clone(), it.at("angle_ms").or(&zero).clone())).collect()
}

pub fn push_time(times: &[Py], t: Py, keep: usize) -> Vec<Py> {
    let mut v: Vec<Py> = times.iter().cloned().chain(std::iter::once(t)).collect();
    let n = v.len().saturating_sub(keep);
    v.drain(..n);
    v
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Today {
    pub count: i64,
    pub date: String,
    pub history: Vec<Py>,
}

impl Today {
    pub fn restore(day: &str, items: &[Dict], keep: usize) -> Today {
        Today { count: items.len() as i64, date: day.to_string(), history: items.iter().take(keep).map(history_row).collect() }
    }

    pub fn roll(self, day: &str) -> Today {
        if self.date == day { self } else { Today { count: 0, date: day.to_string(), history: vec![] } }
    }

    pub fn recorded(self, day: &str, res: &Dict, keep: usize) -> Today {
        let t = self.roll(day);
        let history = std::iter::once(history_row(res)).chain(t.history).take(keep).collect();
        Today { count: t.count + 1, history, ..t }
    }

    pub fn deleted(self, today: &str, day: &str, gone: &[String], n: usize) -> Today {
        let t = self.roll(today);
        if t.date != day {
            return t;
        }
        let history = t.history.into_iter().filter(|h| !h.at("id").as_str().is_some_and(|i| gone.iter().any(|g| g == i))).collect();
        Today { count: (t.count - n as i64).max(0), history, ..t }
    }

    pub fn to_py(&self) -> Py {
        Py::Dict(Dict(vec![("count".into(), self.count.into()), ("date".into(), self.date.as_str().into())]))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveTile {
    pub at: f64,
    pub screws: Py,
    pub crops: Dict,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crops {
    pub seq: i64,
    pub recent: Vec<(i64, Arc<Vec<u8>>)>,
    pub kept: Vec<(i64, Arc<Vec<u8>>)>,
    pub live: Option<LiveTile>,
}

pub fn crops_value(k: i64, tile: i64, n: i64) -> Dict {
    Dict(vec![("k".into(), k.into()), ("tile".into(), tile.into()), ("n".into(), n.into())])
}

impl Crops {
    pub fn new(seq: i64) -> Crops {
        Crops { seq, ..Default::default() }
    }

    pub fn add(self, jpg: Option<Vec<u8>>, n: i64, p: &Params) -> (Crops, Dict) {
        let k = self.seq + 1;
        let mut recent = self.recent;
        if let Some(j) = jpg {
            recent.push((k, Arc::new(j)));
            recent.sort_by_key(|(k, _)| *k);
            let extra = recent.len().saturating_sub(p.crops_keep);
            recent.drain(..extra);
        }
        (Crops { seq: k, recent, ..self }, crops_value(k, p.tile, n))
    }

    pub fn add_kept(self, jpg: Vec<u8>) -> (Crops, i64) {
        let k = self.seq + 1;
        let mut kept = self.kept;
        kept.push((k, Arc::new(jpg)));
        (Crops { seq: k, kept, ..self }, k)
    }

    pub fn get(&self, k: i64) -> Option<Arc<Vec<u8>>> {
        self.recent.iter().chain(&self.kept).find(|(i, _)| *i == k).map(|(_, j)| Arc::clone(j))
    }

    pub fn keep(self, keys: &[Py]) -> Crops {
        let kept = keys.iter().filter_map(|k| k.as_int().and_then(|k| i64::try_from(k).ok())).filter_map(|k| self.get(k).map(|j| (k, j))).fold(Vec::new(), |mut acc: Vec<(i64, Arc<Vec<u8>>)>, (k, j)| {
            if !acc.iter().any(|(i, _)| *i == k) {
                acc.push((k, j));
            }
            acc
        });
        Crops { kept, ..self }
    }

    pub fn live_reuse(&self, now: f64, screws: &Py, p: &Params) -> Option<Dict> {
        self.live.as_ref().filter(|l| now - l.at < p.live_tile_sec && screw_rs::store::same_screws(&l.screws, screws)).map(|l| l.crops.clone())
    }
}

pub fn crop_jobs(faces: &[Py]) -> Vec<(String, i64)> {
    faces
        .iter()
        .filter_map(Py::as_dict)
        .filter(|f| !f.at("crops").truthy() && f.at("screws").truthy())
        .filter_map(|f| Some((f.at("id").as_str()?.to_string(), f.at("screws").as_list().map_or(0, <[Py]>::len) as i64)))
        .collect()
}

pub fn unit_for_screen(unit: Dict, chosen: bool, auto: bool, crops: &Crops) -> Py {
    let mut u = unit;
    if let Some(Py::List(faces)) = u.get("faces").cloned() {
        let faces = faces
            .into_iter()
            .map(|f| match f {
                Py::Dict(d) => {
                    let k = d.at("crops").at("k").as_int().and_then(|k| i64::try_from(k).ok());
                    let held = k.is_some_and(|k| crops.get(k).is_some());
                    if d.at("crops").truthy() && !held { Py::Dict(d.with("crops", Py::Null)) } else { Py::Dict(d) }
                }
                other => other,
            })
            .collect();
        u.set("faces", Py::List(faces));
    }
    u.set("chosen", chosen.into());
    u.set("auto", auto.into());
    Py::Dict(u)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewKey {
    Empty,
    Camera(u64),
    Result(u64),
}

pub fn view_source(live: bool, ready: bool, holding: bool, result: Option<u64>, camera: Option<u64>) -> ViewKey {
    match (live && ready, holding, result, camera) {
        (true, _, Some(r), _) | (_, true, Some(r), _) => ViewKey::Result(r),
        (_, _, _, Some(c)) => ViewKey::Camera(c),
        _ => ViewKey::Empty,
    }
}

pub fn busy_view(prev: ViewKey, camera: Option<u64>) -> ViewKey {
    match (prev, camera) {
        (ViewKey::Camera(_), Some(c)) => ViewKey::Camera(c),
        _ => prev,
    }
}

pub fn next_view(prev: (ViewKey, u64), key: ViewKey) -> (ViewKey, u64) {
    if prev.0 == key { prev } else { (key, prev.1 + 1) }
}

pub fn holding(now: f64, hold_until: f64) -> bool {
    now < hold_until
}

#[derive(Clone, Debug)]
pub struct StateParts {
    pub mode: String,
    pub result: Option<Dict>,
    pub result_age: Option<f64>,
    pub history: Vec<Py>,
    pub today: Py,
    pub ms: f64,
    pub holding: bool,
    pub model: String,
    pub model_error: String,
    pub backend: String,
    pub camera: String,
    pub camera_ok: bool,
    pub camera_loss: Option<Loss>,
    pub error: String,
    pub warnings: Vec<String>,
    pub settings: Py,
    pub models: Vec<String>,
    pub model_tiers: Vec<(String, String)>,
    pub definitions: Vec<Py>,
    pub unit: Py,
    pub pens: Vec<(String, String)>,
    pub host: String,
    pub started: String,
    pub can_control: bool,
    pub busy: bool,
    pub product: Dict,
    pub products: Vec<Dict>,
    pub ci: String,
    pub sys: Py,
    pub storage: Dict,
    pub auto_save: bool,
    pub auto_armed: bool,
    pub auto_last: Py,
    pub times: Vec<Py>,
    pub stale_sec: f64,
}

fn loss_py(l: &Loss) -> Py {
    let n = |v: u64| Py::Int(v.into());
    Py::Dict(Dict(vec![
        ("step".into(), l.step.as_str().into()),
        ("down_ms".into(), n(l.down_ms)),
        ("dark_ms".into(), n(l.dark_ms)),
        ("requests".into(), n(l.requests.into())),
        ("start".into(), l.start.into()),
        ("revive".into(), l.revive.into()),
        ("k".into(), n(l.k)),
    ]))
}

pub fn state_json(s: StateParts) -> Py {
    let live = s.mode == "live";
    let stale = live && s.result_age.is_none_or(|a| a > s.stale_sec);
    let warning = s.warnings.iter().map(|t| screw_rs::store::pyjson::py_strip(t)).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
    let strs = |v: Vec<String>| Py::List(v.into_iter().map(Py::Str).collect());
    let pairs = |v: Vec<(String, String)>| Py::Dict(Dict(v.into_iter().map(|(k, t)| (k, Py::Str(t))).collect()));
    let loss = s.camera_loss.as_ref().map(|l| ("camera_loss".to_string(), loss_py(l)));
    let mut all = vec![
        ("mode".into(), s.mode.as_str().into()),
        ("result".into(), s.result.map_or(Py::Null, Py::Dict)),
        ("result_age".into(), s.result_age.map(|a| round_to(a, 1)).into()),
        ("stale".into(), stale.into()),
        ("history".into(), Py::List(s.history)),
        ("today".into(), s.today),
        ("ms".into(), Py::Int(s.ms.round_ties_even() as i128)),
        ("holding".into(), s.holding.into()),
        ("model".into(), s.model.into()),
        ("model_error".into(), s.model_error.into()),
        ("backend".into(), s.backend.into()),
        ("camera".into(), s.camera.into()),
        ("camera_ok".into(), s.camera_ok.into()),
        ("error".into(), s.error.into()),
        ("warning".into(), warning.into()),
        ("settings".into(), s.settings),
        ("models".into(), strs(s.models)),
        ("model_tiers".into(), pairs(s.model_tiers)),
        ("definitions".into(), Py::List(s.definitions)),
        ("unit".into(), s.unit),
        ("pens".into(), pairs(s.pens)),
        ("host".into(), s.host.into()),
        ("started".into(), s.started.into()),
        ("can_control".into(), s.can_control.into()),
        ("busy".into(), s.busy.into()),
        ("product".into(), Py::Dict(s.product)),
        ("products".into(), Py::List(s.products.into_iter().map(Py::Dict).collect())),
        ("ci".into(), s.ci.into()),
        ("sys".into(), s.sys),
        ("storage".into(), Py::Dict(s.storage)),
        ("auto".into(), Py::Dict(Dict(vec![("on".into(), (live && s.auto_save).into()), ("armed".into(), s.auto_armed.into()), ("last".into(), s.auto_last)]))),
        ("times".into(), Py::List(s.times)),
    ];
    all.extend(loss);
    Py::Dict(Dict(all))
}

pub fn with_faces(p: Dict) -> Dict {
    let n = screw_rs::store::face_count(&Py::Dict(p.clone()));
    p.with("faces", n.into())
}

pub fn pens() -> Vec<(String, String)> {
    screw_rs::model::PEN_NAMES
        .iter()
        .map(|n| {
            let note = if matches!(*n, "주황" | "빨강") { "권하지 않음: 손 피부·녹과 겹침" } else { "" };
            (n.to_string(), note.to_string())
        })
        .collect()
}

pub fn delete_args(data: &Dict, p: &Params) -> Result<(String, Vec<String>), String> {
    let day = data.at("date").as_str().filter(|d| date_ok(d)).ok_or(BAD_DATE_TEXT)?;
    let ids: Vec<String> = match data.at("ids") {
        Py::List(v) => v.iter().map(|i| i.as_str().map(str::to_string)).collect::<Option<_>>().ok_or("지울 기록 번호를 목록으로 보내세요")?,
        _ => return Err("지울 기록 번호를 목록으로 보내세요".into()),
    };
    if ids.is_empty() || ids.len() > p.delete_max {
        return Err(format!("한 번에 지울 수 있는 기록은 1건에서 {}건까지입니다", p.delete_max));
    }
    if !ids.iter().all(|i| id_ok(i)) {
        return Err("기록 번호가 잘못됐습니다".into());
    }
    Ok((day.to_string(), ids))
}

pub fn cancel_target(held: bool, result_id: Option<&Py>, want: &Py) -> Option<(String, String)> {
    let id = result_id.and_then(Py::as_str).filter(|i| held && want.as_str() == Some(i))?;
    id_day(id).map(|day| (day, id.to_string()))
}

pub fn id_day(id: &str) -> Option<String> {
    let d = id.get(..8).filter(|d| id_ok(id) && d.bytes().all(|c| c.is_ascii_digit()) && id.as_bytes().get(8) == Some(&b'-'))?;
    let day = format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]);
    date_ok(&day).then_some(day)
}

pub fn face_target(faces: &[Py], want: &Py) -> Option<(String, String)> {
    let id = want.as_str()?;
    let held = faces.iter().filter_map(Py::as_dict).any(|f| f.at("id").as_str() == Some(id));
    if !held {
        return None;
    }
    id_day(id).map(|day| (day, id.to_string()))
}

pub fn unit_targets(faces: &[Py]) -> Vec<(String, String)> {
    faces.iter().filter_map(Py::as_dict).filter_map(|f| f.at("id").as_str()).filter_map(|id| id_day(id).map(|day| (day, id.to_string()))).collect()
}

pub fn face_ids<R: std::borrow::Borrow<Dict>>(recs: &[R], id: &str) -> Vec<String> {
    let me = recs.iter().map(std::borrow::Borrow::borrow).find(|r| r.at("id").as_str() == Some(id));
    let same: Vec<String> = match me {
        Some(me) if me.at("unit").as_str().is_some_and(|u| !u.is_empty()) => recs
            .iter()
            .map(std::borrow::Borrow::borrow)
            .filter(|r| screw_rs::store::py_eq(r.at("unit"), me.at("unit")) && screw_rs::store::py_eq(r.at("face"), me.at("face")))
            .filter_map(|r| r.at("id").as_str().map(str::to_string))
            .collect(),
        _ => vec![],
    };
    if same.iter().any(|i| i == id) { same } else { vec![id.to_string()] }
}

pub fn ask_face(res: &Dict) -> Option<Py> {
    if !res.at("face_by").truthy() || res.at("face_by").as_str() == Some(PICKED) {
        return None;
    }
    let ask = |best: Py| Some(Py::Dict(Dict(vec![("face".into(), res.at("face").clone()), ("best".into(), best)])));
    if !res.at("face_sure").truthy() || res.at("face_best").is_null() {
        return ask(Py::Null);
    }
    if res.at("face_by").as_str() == Some("chosen") && !screw_rs::store::py_eq(res.at("face_best"), res.at("face")) {
        return ask(res.at("face_best").clone());
    }
    None
}

pub const PICKED: &str = "picked";

pub fn ask_with_choices(ask: Py, choices: &[u32]) -> Py {
    match ask {
        Py::Dict(mut d) if d.at("best").is_null() && !choices.is_empty() => {
            d.set("choices", Py::List(choices.iter().map(|&f| Py::from(i64::from(f))).collect()));
            Py::Dict(d)
        }
        other => other,
    }
}

pub fn picked_face(v: &Py, choices: &[u32]) -> Option<u32> {
    v.as_int().and_then(|f| u32::try_from(f).ok()).filter(|f| choices.contains(f))
}

pub fn picked_releases(chosen: bool, face: i64, picked: u32) -> bool {
    chosen && face != i64::from(picked)
}

pub fn delete_reply(records: usize, files: usize, freed: u64) -> Py {
    ok_with(vec![("records", records.into()), ("files", files.into()), ("freed_mb", round_to(freed as f64 / 1048576.0, 2).into())])
}

pub fn delete_error(error: &str, records: usize, files: usize) -> String {
    let done = if records > 0 || files > 0 { format!(" (기록 {records}건과 사진 {files}장은 지웠습니다)") } else { String::new() };
    format!("{error}{done}")
}

#[derive(Clone, Debug, PartialEq)]
pub struct DefineArgs {
    pub face: Py,
    pub circles: Vec<[f64; 3]>,
    pub count: Py,
    pub draft: Py,
}

pub fn define_args(data: &Dict, n: i64) -> Result<DefineArgs, String> {
    let face = data.at("face").clone();
    if face_no(&face, n).is_none() {
        return Err(format!("면 번호는 1~{n} 사이 정수로 넣으세요"));
    }
    let circles = clean_points(data.at("circles"))?;
    let count = match data.at("count") {
        Py::Null => Py::from(circles.len()),
        c => c.clone(),
    };
    if count_no(&count).is_none() {
        return Err(format!("나사 수는 0~{COUNT_MAX} 사이 정수로 넣으세요"));
    }
    Ok(DefineArgs { face, circles, count, draft: data.at("draft").clone() })
}

pub fn circles_py(c: &[[f64; 3]]) -> Py {
    Py::List(c.iter().map(|p| Py::List(p.iter().map(|v| Py::Float(*v)).collect())).collect())
}

pub fn draft_circles(dets: &[Det], w: usize, h: usize) -> Vec<[f64; 3]> {
    let (wf, hf) = (w as f64, h as f64);
    dets.iter()
        .map(|d| [d.x.round_ties_even() / wf, d.y.round_ties_even() / hf, d.r.round_ties_even() / wf])
        .filter(|c| clean_points(&circles_py(&[*c])).is_ok_and(|v| !v.is_empty()))
        .take(COUNT_MAX as usize)
        .collect()
}

pub fn draft_no(v: &Py) -> Option<i128> {
    v.as_int()
}

pub fn norm_code(v: &Py) -> Py {
    match v.as_str() {
        Some(s) => Py::Str(screw_rs::store::pyjson::py_strip(s).to_uppercase()),
        None => Py::Null,
    }
}

pub fn no_product_text(code: &Py) -> String {
    format!("부품이 없습니다: {}", head(&py_str(code), 20))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub pick: Option<Pick>,
    pub face: i64,
    pub reference: Option<Reference>,
    pub count: Option<i64>,
    pub snapped: Option<bool>,
    pub matched: Option<Vec<Option<Det>>>,
}

#[allow(clippy::too_many_arguments)]
pub fn place<R, P>(found: Option<Option<&Found>>, chosen: bool, face: i64, reference_of: R, plan_of: P, high: &[Det], w: usize, h: usize, fp: &face::Params) -> Placed
where
    R: Fn(u32) -> Option<Reference>,
    P: FnOnce(i64) -> (Option<Reference>, Option<i64>),
{
    let pick = found.map(|f| face::pick_face(f, chosen, u32::try_from(face).unwrap_or(1), reference_of, w, h, fp));
    let face = pick.as_ref().map_or(face, |p| p.face as i64);
    let (reference, count) = plan_of(face);
    let (reference, snapped) = match &pick {
        Some(p) if reference.is_some() && p.moved.is_some() => face::moved_reference(reference, p.moved.as_deref(), high, w, h, fp),
        _ => (reference, None),
    };
    Placed { pick, face, reference, count, snapped, matched: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use screw_rs::inspect::{Screw, ScrewStatus};
    use screw_rs::pydict;
    use screw_rs::store::dumps;

    fn summary(low: bool) -> Summary {
        Summary {
            found: 1,
            expected: 0,
            ignored: 0,
            missing: 0,
            read: 1,
            unread: 0,
            max_angle: Some(17),
            basis: "b".into(),
            pen: "흰색".into(),
            screws: vec![Screw { n: 1, x: 10, y: 20, r: 5, conf: Some(0.5), status: ScrewStatus::Ok, vl: None, turn: Some(17.0), deg: Some(17), est: None, vo: None }],
            labels: vec![Some("1번 +17°".into())],
            lines: vec![None],
            dets: low.then(|| vec![Det { x: 1.0, y: 2.0, r: 3.0, conf: 0.04 }]),
            low_found: low.then_some(1),
        }
    }

    fn measured<'a>(s: &'a Summary, score: &'a Score, dets: &'a [Det]) -> Measured<'a> {
        Measured {
            time: "09:00:01".into(),
            ms: 452.5,
            source: "사진 찍기",
            model: "m.rknn",
            summary: s,
            angle_ms: 3.5,
            dets,
            size: (1280, 800),
            score,
            by_count: None,
            product: "PART-01".into(),
            face: 2,
            faces: 6,
            pick: None,
            low: None,
            ref_moved: false,
            hint: String::new(),
        }
    }

    #[test]
    fn result_has_python_key_order_and_rounding() {
        let s = summary(false);
        let score = Score { value: 50, basis: "평균".into(), low: Some(50) };
        let dets = [Det { x: 10.5, y: 19.5, r: 4.4, conf: 0.8212890625 }];
        let r = build_result(&measured(&s, &score, &dets));
        let keys: Vec<&str> = r.keys().collect();
        assert_eq!(
            keys,
            ["time", "ms", "source", "model", "found", "expected", "ignored", "missing", "read", "unread", "max_angle", "basis", "pen", "screws", "angle_ms", "dets", "size", "score", "score_basis", "score_min", "product", "face", "faces", "unit", "hint"]
        );
        assert_eq!(r.at("ms"), &Py::Int(452), "452.5 → 452 (짝수 쪽)");
        assert_eq!(r.at("angle_ms"), &Py::Int(4), "3.5 → 4");
        assert_eq!(dumps(r.at("dets")), "[[10, 20, 4, 0.821]]", "10.5 → 10, 19.5 → 20");
        assert_eq!(dumps(r.at("screws")), r#"[{"n": 1, "x": 10, "y": 20, "r": 5, "conf": 0.5, "status": "ok", "turn": 17.0, "deg": 17}]"#);
    }

    #[test]
    fn result_with_face_pick_auto_conf_and_count() {
        let s = summary(true);
        let score = Score { value: 25, basis: "n".into(), low: None };
        let rec = FaceRec { face_by: screw_rs::face::FaceBy::Auto, face_best: Some(4), face_sure: true, face_top: Some(20), face_second: Some(3), face_scores: Some(vec![Some(3), None]), face_ms: Some(80), face_angle: None };
        let m = Measured { pick: Some((&rec, 12.0, Some(true))), low: Some(0.03), ref_moved: true, by_count: Some((4, Some(3))), hint: "h".into(), ..measured(&s, &score, &[]) };
        let r = build_result(&m);
        let keys: Vec<&str> = r.keys().collect();
        let tail = &keys[keys.iter().position(|k| *k == "unit").unwrap()..];
        assert_eq!(tail, ["unit", "face_by", "face_best", "face_sure", "face_top", "face_second", "face_scores", "face_ms", "face_wait_ms", "ref_snapped", "conf_auto", "conf_spot", "ref_moved", "hint"]);
        assert_eq!(keys[14..16], ["angle_ms", "low_found"], "low_found 는 요약 자리(angle_ms 뒤)에 남는다");
        assert_eq!((r.at("expected"), r.at("missing")), (&Py::Int(4), &Py::Int(3)));
        assert_eq!(r.at("face_by"), &Py::from("auto"));
        assert_eq!(dumps(r.at("face_scores")), "[3, null]");
        assert_eq!(r.at("conf_spot"), &Py::Float(0.03));
        let m2 = Measured { by_count: Some((4, None)), ..measured(&s, &score, &[]) };
        assert_eq!(build_result(&m2).at("missing"), &Py::Null);
    }

    #[test]
    fn hint_in_reads_ints_only() {
        let r = pydict![("faces", 6i64), ("found", 0i64), ("expected", 5i64), ("ignored", 2i64), ("face", 3i64), ("face_by", "order"), ("face_sure", false), ("face_best", Py::Null)];
        let h = hint_in(&r);
        assert_eq!((h.faces, h.found, h.expected, h.ignored, h.face, h.face_by.as_deref(), h.face_sure, h.face_best), (Some(6), Some(0), Some(5), Some(2), Some(3), Some("order"), false, None));
        assert_eq!(screw_rs::draw::result_hint(&h, false, false, None), "면을 알아보지 못해 순서대로 3면으로 기록했습니다 · 나사 자리에서 나사를 찾지 못했습니다. 면 번호(지금 3면)와 부품을 놓은 자리를 확인하세요");
        assert_eq!(hint_in(&Dict::new()), HintIn::default());
    }

    #[test]
    fn today_rolls_records_and_deletes() {
        let res = |id: &str| pydict![("time", "t"), ("id", id), ("extra", 1i64)];
        let t = Today::restore("2024-10-03", &[res("b"), res("a")], 30);
        assert_eq!(t.count, 2);
        assert_eq!(dumps(&t.history[0]), r#"{"time": "t", "found": null, "expected": null, "missing": null, "read": null, "unread": null, "max_angle": null, "ms": null, "source": null, "score": null, "product": null, "id": "b", "face": null, "unit": null}"#);
        let t = t.recorded("2024-10-03", &res("c"), 2);
        assert_eq!((t.count, t.history.len(), t.history[0].at("id")), (3, 2, &Py::from("c")), "최근 결과는 2개까지");
        assert_eq!(t.clone().deleted("2024-10-03", "2024-10-02", &["c".into()], 1).count, 3);
        let d = t.clone().deleted("2024-10-03", "2024-10-03", &["c".into()], 1);
        assert_eq!((d.count, d.history.len()), (2, 1));
        assert_eq!(t.clone().deleted("2024-10-03", "2024-10-03", &[], 9).count, 0, "0 아래로 가지 않는다");
        let next = t.recorded("2024-10-04", &res("d"), 30);
        assert_eq!((next.count, next.history.len(), next.date.as_str()), (1, 1, "2024-10-04"));
        assert_eq!(dumps(&next.to_py()), r#"{"count": 1, "date": "2024-10-04"}"#);
    }

    #[test]
    fn times_restore_oldest_first_and_push_drops_oldest() {
        let it = |ms: Py| pydict![("ms", ms), ("angle_ms", Py::Null)];
        let got = times_from_items(&[it(Py::Int(3)), it(Py::Int(2)), it(Py::Int(1))], 2);
        assert_eq!(dumps(&Py::List(got.clone())), r#"[{"ms": 2, "angle_ms": 0}, {"ms": 3, "angle_ms": 0}]"#);
        let pushed = push_time(&got, time_row(Py::Int(9), Py::Int(1)), 2);
        assert_eq!(pushed.len(), 2);
        assert_eq!(pushed[0].at("ms"), &Py::Int(3));
        assert_eq!(pushed[1].at("ms"), &Py::Int(9));
    }

    #[test]
    fn crops_keep_recent_and_kept() {
        let p = Params { crops_keep: 2, ..Params::default() };
        let c = Crops::new(100);
        let (c, v1) = c.add(Some(vec![1]), 3, &p);
        assert_eq!(dumps(&Py::Dict(v1)), r#"{"k": 101, "tile": 128, "n": 3}"#);
        let (c, v2) = c.add(None, 0, &p);
        assert_eq!(v2.at("k"), &Py::Int(102), "JPEG 이 없어도 번호는 쓴다");
        assert!(c.get(102).is_none());
        let c = c.keep(&[Py::Int(101), Py::Int(101), Py::Int(999)]);
        assert_eq!(c.kept.iter().map(|(k, _)| *k).collect::<Vec<_>>(), vec![101], "있는 번호만, 한 번씩");
        let (c, _) = c.add(Some(vec![3]), 1, &p);
        let (c, _) = c.add(Some(vec![4]), 1, &p);
        assert_eq!(c.recent.iter().map(|(k, _)| *k).collect::<Vec<_>>(), vec![103, 104], "최근 2개만");
        assert_eq!(c.get(101).as_deref(), Some(&vec![1]), "면이 쓰는 것은 밀려나도 남는다");
        let (c, k) = c.add_kept(vec![7]);
        assert_eq!((k, c.seq), (105, 105));
        assert_eq!(c.clone().keep(&[]).kept.len(), 0);
    }

    #[test]
    fn live_tile_reused_only_when_still_and_recent() {
        let p = Params::default();
        let screws = Py::List(vec![Py::Dict(pydict![("x", 10i64), ("y", 10i64), ("r", 5i64)])]);
        let c = Crops { live: Some(LiveTile { at: 10.0, screws: screws.clone(), crops: crops_value(5, 128, 1) }), ..Crops::new(5) };
        assert!(c.live_reuse(10.5, &screws, &p).is_some());
        assert!(c.live_reuse(11.0, &screws, &p).is_none(), "1초가 지나면 새로");
        let moved = Py::List(vec![Py::Dict(pydict![("x", 90i64), ("y", 10i64), ("r", 5i64)])]);
        assert!(c.live_reuse(10.5, &moved, &p).is_none());
        assert!(Crops::new(0).live_reuse(0.0, &screws, &p).is_none());
    }

    #[test]
    fn crop_jobs_pick_faces_like_python_fill_crops() {
        let s = |n: usize| Py::List((0..n).map(|i| Py::Dict(pydict![("n", i as i64 + 1)])).collect());
        let faces = vec![
            Py::Null,
            Py::Dict(pydict![("id", "a"), ("screws", s(3)), ("crops", Py::Null)]),
            Py::Dict(pydict![("id", "b"), ("screws", s(2)), ("crops", Py::Dict(crops_value(1, 128, 2)))]),
            Py::Dict(pydict![("id", "c"), ("screws", s(0)), ("crops", Py::Null)]),
            Py::Dict(pydict![("id", 7i64), ("screws", s(1)), ("crops", Py::Null)]),
            Py::Dict(pydict![("id", "d"), ("screws", s(1))]),
        ];
        assert_eq!(crop_jobs(&faces), vec![("a".to_string(), 3), ("d".to_string(), 1)]);
        assert!(crop_jobs(&[]).is_empty());
    }

    #[test]
    fn unit_for_screen_drops_unheld_crops() {
        let p = Params::default();
        let (crops, _) = Crops::new(10).add(Some(vec![1]), 1, &p);
        let faces = Py::List(vec![
            Py::Dict(pydict![("face", 1i64), ("crops", Py::Dict(crops_value(11, 128, 1)))]),
            Py::Dict(pydict![("face", 2i64), ("crops", Py::Dict(crops_value(5, 128, 1)))]),
            Py::Null,
        ]);
        let u = unit_for_screen(pydict![("id", Py::Null), ("faces", faces)], true, false, &crops);
        assert_eq!(dumps(&u), r#"{"id": null, "faces": [{"face": 1, "crops": {"k": 11, "tile": 128, "n": 1}}, {"face": 2, "crops": null}, null], "chosen": true, "auto": false}"#);
    }

    #[test]
    fn view_source_follows_python_display_rules() {
        assert_eq!(view_source(false, true, true, Some(3), Some(9)), ViewKey::Result(3), "고정한 결과");
        assert_eq!(view_source(false, true, false, Some(3), Some(9)), ViewKey::Camera(9), "고정을 풀면 카메라");
        assert_eq!(view_source(false, true, true, None, Some(9)), ViewKey::Camera(9));
        assert_eq!(view_source(true, true, false, Some(3), Some(9)), ViewKey::Result(3), "실시간은 마지막 결과 그림");
        assert_eq!(view_source(true, true, false, None, Some(9)), ViewKey::Camera(9), "실시간인데 결과가 아직 없으면 미리보기");
        assert_eq!(view_source(true, false, false, Some(3), Some(9)), ViewKey::Camera(9), "모델이 없으면 실시간이어도 미리보기 (앞 결과를 붙들지 않는다)");
        assert_eq!(view_source(true, false, true, Some(3), Some(9)), ViewKey::Result(3), "모델이 없어도 고정한 결과는 보인다");
        assert_eq!(view_source(true, true, false, None, None), ViewKey::Empty);
        assert_eq!(view_source(false, false, false, None, None), ViewKey::Empty);
        assert_eq!(busy_view(ViewKey::Camera(4), Some(5)), ViewKey::Camera(5), "카메라는 계속 흐른다");
        assert_eq!(busy_view(ViewKey::Camera(4), None), ViewKey::Camera(4));
        assert_eq!(busy_view(ViewKey::Result(2), Some(5)), ViewKey::Result(2), "결과는 그대로");
        assert_eq!(busy_view(ViewKey::Empty, Some(5)), ViewKey::Empty);
        let k = next_view((ViewKey::Empty, 0), ViewKey::Camera(1));
        assert_eq!(k, (ViewKey::Camera(1), 1));
        assert_eq!(next_view(k, ViewKey::Camera(1)), k, "같으면 번호 그대로");
        assert_eq!(next_view(k, ViewKey::Result(1)).1, 2);
        assert!(holding(1.0, 2.0) && !holding(2.0, 2.0), "hold_until 은 넘지 않은 동안만");
    }

    fn parts() -> StateParts {
        StateParts {
            mode: "capture".into(),
            result: None,
            result_age: None,
            history: vec![],
            today: Today::restore("2024-10-03", &[], 30).to_py(),
            ms: 0.5,
            holding: false,
            model: "m".into(),
            model_error: String::new(),
            backend: "rknn(NPU)".into(),
            camera: "c".into(),
            camera_ok: true,
            camera_loss: None,
            error: String::new(),
            warnings: vec![" a ".into(), String::new(), "  ".into(), "b".into()],
            settings: Py::Dict(Dict::new()),
            models: vec!["m".into()],
            model_tiers: vec![("m".into(), "기본".into())],
            definitions: vec![Py::Null],
            unit: Py::Dict(Dict::new()),
            pens: pens(),
            host: "h".into(),
            started: "s".into(),
            can_control: true,
            busy: false,
            product: pydict![("code", "A")],
            products: vec![pydict![("code", "A")]],
            ci: String::new(),
            sys: Py::Dict(Dict::new()),
            storage: Dict::new(),
            auto_save: true,
            auto_armed: true,
            auto_last: Py::Null,
            times: vec![],
            stale_sec: 3.0,
        }
    }

    #[test]
    fn state_has_python_keys_warning_join_and_stale() {
        let st = state_json(parts());
        let d = st.as_dict().unwrap();
        let keys: Vec<&str> = d.keys().collect();
        assert_eq!(
            keys,
            ["mode", "result", "result_age", "stale", "history", "today", "ms", "holding", "model", "model_error", "backend", "camera", "camera_ok", "error", "warning", "settings", "models", "model_tiers", "definitions", "unit", "pens", "host", "started", "can_control", "busy", "product", "products", "ci", "sys", "storage", "auto", "times"]
        );
        assert_eq!(d.at("warning"), &Py::from("a b"));
        assert_eq!(d.at("ms"), &Py::Int(0), "0.5 → 0");
        assert_eq!(d.at("stale"), &Py::Bool(false), "사진 찍기 모드는 stale 이 아니다");
        assert_eq!(dumps(d.at("auto")), r#"{"on": false, "armed": true, "last": null}"#);
        assert_eq!(dumps(d.at("pens")), r#"{"흰색": "", "노랑": "", "초록": "", "분홍": "", "파랑": "", "주황": "권하지 않음: 손 피부·녹과 겹침", "빨강": "권하지 않음: 손 피부·녹과 겹침"}"#);
        let live = |age| state_json(StateParts { mode: "live".into(), result_age: age, ..parts() });
        assert_eq!(live(None).at("stale"), &Py::Bool(true));
        assert_eq!(live(Some(3.0)).at("stale"), &Py::Bool(false), "3초까지는 새것");
        assert_eq!(live(Some(3.04)).at("stale"), &Py::Bool(true));
        assert_eq!(live(Some(3.04)).at("result_age"), &Py::Float(3.0));
        assert_eq!(live(Some(0.0)).at("auto").at("on"), &Py::Bool(true));
    }

    #[test]
    fn state_has_camera_loss_only_when_lost() {
        use screw_rs::camera::LossStep;
        let keys = |st: &Py| st.as_dict().unwrap().keys().map(str::to_string).collect::<Vec<_>>();
        let good = state_json(parts());
        assert!(!good.as_dict().unwrap().contains("camera_loss"), "끊기지 않았으면 칸이 없다");
        let loss = Loss { step: LossStep::Restart, down_ms: 14000, dark_ms: 17000, requests: 1, start: false, revive: true, k: 1000 };
        let lost = state_json(StateParts { camera_ok: false, camera_loss: Some(loss), ..parts() });
        assert_eq!(dumps(lost.at("camera_loss")), r#"{"step": "restart", "down_ms": 14000, "dark_ms": 17000, "requests": 1, "start": false, "revive": true, "k": 1000}"#);
        let (a, b) = (keys(&good), keys(&lost));
        assert_eq!(b[..a.len()], a[..]);
        assert_eq!(b[a.len()..], ["camera_loss"]);
    }

    #[test]
    fn delete_args_checks_in_python_order() {
        let p = Params { delete_max: 2, ..Params::default() };
        let ids = |v: Vec<Py>| pydict![("date", "2024-10-03"), ("ids", Py::List(v))];
        assert_eq!(delete_args(&pydict![("date", "2024-1-3")], &p), Err(BAD_DATE_TEXT.into()));
        assert_eq!(delete_args(&pydict![("date", 5i64)], &p), Err(BAD_DATE_TEXT.into()));
        assert_eq!(delete_args(&pydict![("date", "2024-10-03"), ("ids", "x")], &p), Err("지울 기록 번호를 목록으로 보내세요".into()));
        assert_eq!(delete_args(&ids(vec![Py::Int(1)]), &p), Err("지울 기록 번호를 목록으로 보내세요".into()));
        assert_eq!(delete_args(&ids(vec![]), &p), Err("한 번에 지울 수 있는 기록은 1건에서 2건까지입니다".into()));
        assert_eq!(delete_args(&ids(vec!["a".into(), "b".into(), "c".into()]), &p).unwrap_err(), "한 번에 지울 수 있는 기록은 1건에서 2건까지입니다");
        assert_eq!(delete_args(&ids(vec!["../x".into()]), &p), Err("기록 번호가 잘못됐습니다".into()));
        assert_eq!(delete_args(&ids(vec!["030405_100".into()]), &p), Ok(("2024-10-03".into(), vec!["030405_100".into()])));
    }

    #[test]
    fn delete_reply_and_error_text() {
        assert_eq!(dumps(&delete_reply(2, 3, 1572864)), r#"{"ok": true, "records": 2, "files": 3, "freed_mb": 1.5}"#);
        assert_eq!(delete_reply(0, 0, 5243).at("freed_mb"), &Py::Float(0.01), "0.005 → 0.01 (2진 값이 0.005 보다 조금 크다)");
        assert_eq!(delete_error("못 지움", 0, 0), "못 지움");
        assert_eq!(delete_error("못 지움", 1, 0), "못 지움 (기록 1건과 사진 0장은 지웠습니다)");
    }

    #[test]
    fn define_args_order_and_default_count() {
        let c = Py::List(vec![Py::List(vec![Py::Int(0), Py::Float(0.5), Py::Float(0.1)])]);
        let a = define_args(&pydict![("face", 2i64), ("circles", c.clone())], 6).unwrap();
        assert_eq!((a.count.clone(), a.circles.clone(), a.draft.clone()), (Py::Int(1), vec![[0.0, 0.5, 0.1]], Py::Null));
        assert_eq!(dumps(&circles_py(&a.circles)), "[[0.0, 0.5, 0.1]]", "정수 0 도 소수로");
        assert_eq!(define_args(&pydict![("face", 7i64), ("circles", c.clone())], 6).unwrap_err(), "면 번호는 1~6 사이 정수로 넣으세요");
        assert_eq!(define_args(&pydict![("face", true), ("circles", c.clone())], 6).unwrap_err(), "면 번호는 1~6 사이 정수로 넣으세요", "참거짓은 면 번호가 아니다");
        assert_eq!(define_args(&pydict![("face", 1i64)], 6).unwrap_err(), "나사 자리는 목록으로 보내세요");
        assert_eq!(define_args(&pydict![("face", 1i64), ("circles", c.clone()), ("count", 100i64)], 6).unwrap_err(), "나사 수는 0~99 사이 정수로 넣으세요");
        assert_eq!(define_args(&pydict![("face", 1i64), ("circles", Py::List(vec![])), ("count", 0i64)], 6).unwrap().count, Py::Int(0));
    }

    #[test]
    fn draft_circles_round_then_divide_and_filter() {
        let dets = [Det { x: 640.5, y: 400.0, r: 10.4, conf: 0.9 }, Det { x: -30.0, y: 10.0, r: 5.0, conf: 0.8 }, Det { x: 10.0, y: 10.0, r: 0.2, conf: 0.5 }];
        let got = draft_circles(&dets, 1280, 800);
        assert_eq!(got, vec![[640.0 / 1280.0, 0.5, 10.0 / 1280.0]], "사진 밖 가운데, 반지름 0 은 뺀다");
        let many: Vec<Det> = (0..120).map(|i| Det { x: 10.0 + i as f64, y: 10.0, r: 3.0, conf: 0.5 }).collect();
        assert_eq!(draft_circles(&many, 1280, 800).len(), 99);
        assert!(draft_circles(&[], 1280, 800).is_empty());
    }

    #[test]
    fn panic_reply_follows_python_except_blocks() {
        let cap = panic_reply("/api/capture", "터짐");
        assert_eq!((dumps(&cap.body).as_str(), cap.status, cap.error.as_deref()), (r#"{"error": "검사 오류: 터짐"}"#, 200, Some("검사 오류: 터짐")));
        assert_eq!(panic_reply("/api/capture/upload", "터짐"), cap, "사진 파일로 검사도 capture 안이다");
        for path in ["/api/define/draft/camera", "/api/define/draft/upload"] {
            assert_eq!(panic_reply(path, "터짐"), PanicReply { body: err(DRAFT_FAIL_TEXT), status: 500, error: None }, "{path}: 까닭은 답에 넣지 않는다");
        }
        for path in ["/api/settings", "/api/state", "", "/api/capture/"] {
            let r = panic_reply(path, "터짐");
            assert_eq!((dumps(&r.body).as_str(), r.status, r.error), (r#"{"error": "요청을 처리하지 못했습니다: 터짐"}"#, 500, None), "{path}");
        }
    }

    #[test]
    fn state_with_error_keeps_the_rest() {
        let prev = Py::Dict(pydict![("mode", "capture"), ("error", ""), ("busy", false)]);
        assert_eq!(dumps(&state_with_error(&prev, "터짐")), r#"{"mode": "capture", "error": "검사 오류: 터짐", "busy": false}"#, "자리와 다른 값은 그대로");
        assert_eq!(dumps(&state_with_error(&Py::Dict(pydict![("mode", "live")]), "x")), r#"{"mode": "live", "error": "검사 오류: x"}"#, "없던 칸이면 붙인다");
        assert_eq!(dumps(&state_with_error(&Py::Null, "x")), r#"{"error": "검사 오류: x"}"#);
    }

    #[test]
    fn small_helpers() {
        assert_eq!(head("가나다라", 2), "가나");
        assert_eq!(dumps(&err("x")), r#"{"error": "x"}"#);
        assert_eq!(norm_code(&Py::from(" part-01 ")), Py::from("PART-01"));
        assert_eq!(norm_code(&Py::Int(3)), Py::Null);
        assert_eq!(no_product_text(&Py::from("ABCDEFGHIJKLMNOPQRSTUVWXYZ")), "부품이 없습니다: ABCDEFGHIJKLMNOPQRST");
        assert_eq!(no_product_text(&Py::Int(5)), "부품이 없습니다: 5");
        assert_eq!(draft_no(&Py::Bool(true)), None);
        assert_eq!(draft_no(&Py::Int(7)), Some(7));
        let p = with_faces(pydict![("code", "A"), ("faces", 3i64)]);
        assert_eq!(dumps(&Py::Dict(p)), r#"{"code": "A", "faces": 3}"#);
        let p = with_faces(pydict![("code", "A")]);
        assert_eq!(p.at("faces"), &Py::Int(6), "면 수가 없으면 6");
    }
    #[test]
    fn cancel_target_only_the_held_result_the_screen_saw() {
        let id = Py::from("20241018-101500_PART-01_f3_010_n06_a01_101");
        let hit = Some(("2024-10-18".to_string(), "20241018-101500_PART-01_f3_010_n06_a01_101".to_string()));
        assert_eq!(cancel_target(true, Some(&id), &id), hit);
        assert_eq!(cancel_target(false, Some(&id), &id), None, "고정돼 있지 않으면 지우지 않는다");
        assert_eq!(cancel_target(true, Some(&id), &Py::from("20241018-101400_PART-01_f3_030_n05_a02_103")), None, "화면이 본 결과와 다르면 지우지 않는다");
        assert_eq!(cancel_target(true, Some(&id), &Py::Null), None);
        assert_eq!(cancel_target(true, None, &id), None, "기록되지 않은 결과");
        assert_eq!(cancel_target(true, Some(&Py::Null), &Py::Null), None);
        for bad in ["2024101x-1_A", "20241018_101500", "2024", "20241318-1_A/../x"] {
            let b = Py::from(bad);
            assert_eq!(cancel_target(true, Some(&b), &b), None, "{bad}");
        }
    }

    #[test]
    fn face_target_only_a_record_that_holds_a_face_of_the_unit() {
        let id = "20241018-120000_PART-01_f5_020_n03_a00_102";
        let faces = vec![Py::Null, Py::Dict(pydict![("face", 2i64), ("id", "20241018-100000_PART-01_f2_000_n00_a00_104")]), Py::Dict(pydict![("face", 5i64), ("id", id)])];
        assert_eq!(face_target(&faces, &Py::from(id)), Some(("2024-10-18".to_string(), id.to_string())));
        assert_eq!(face_target(&faces, &Py::from("20241018-103000_PART-01_f5_040_n03_a00_105")), None, "면을 차지한 기록이 아니다");
        assert_eq!(face_target(&faces, &Py::Null), None);
        assert_eq!(face_target(&[], &Py::from(id)), None);
        let bad = vec![Py::Dict(pydict![("id", "x/../y")])];
        assert_eq!(face_target(&bad, &Py::from("x/../y")), None, "번호가 이상하면 지우지 않는다");
    }

    #[test]
    fn unit_targets_are_the_records_that_hold_a_face() {
        let face = |id: &str| Py::Dict(pydict![("id", id)]);
        let faces = vec![Py::Null, face("20241018-101010_A_f2"), Py::Null, face("x/../y"), face("20241017-235959_A_f5")];
        assert_eq!(unit_targets(&faces), vec![("2024-10-18".to_string(), "20241018-101010_A_f2".to_string()), ("2024-10-17".to_string(), "20241017-235959_A_f5".to_string())]);
        assert!(unit_targets(&[Py::Null, Py::Null]).is_empty());
    }

    #[test]
    fn face_ids_take_every_record_of_that_face_in_that_unit() {
        let rec = |id: &str, unit: Py, face: i64| pydict![("id", id), ("unit", unit), ("face", face)];
        let recs = vec![
            rec("a5", "U1".into(), 5),
            rec("b5", "U1".into(), 5),
            rec("c1", "U1".into(), 1),
            rec("d5", "U2".into(), 5),
            rec("e5", Py::Null, 5),
            rec("f5", "U1".into(), 5),
        ];
        assert_eq!(face_ids(&recs, "f5"), ["a5", "b5", "f5"], "같은 부품 1개, 같은 면의 기록 전부 (다시 찍어 덮인 것도)");
        assert_eq!(face_ids(&recs, "c1"), ["c1"]);
        assert_eq!(face_ids(&recs, "d5"), ["d5"], "다른 부품 1개의 기록은 건드리지 않는다");
        assert_eq!(face_ids(&recs, "e5"), ["e5"], "부품 1개 값이 없는 기록은 그 기록만");
        assert_eq!(face_ids(&recs, "없음"), ["없음"]);
        assert_eq!(face_ids::<Dict>(&[], "x"), ["x"]);
    }

    #[test]
    fn ask_face_when_unsure_or_when_the_chosen_face_is_another() {
        let res = |by: Py, face: i64, best: Py, sure: bool| pydict![("face_by", by), ("face", face), ("face_best", best), ("face_sure", sure)];
        let ask = |face: i64, best: Py| Some(Py::Dict(pydict![("face", face), ("best", best)]));
        assert_eq!(ask_face(&res("auto".into(), 5, Py::Int(5), true)), None, "자동으로 알아본 면은 그대로 기록");
        assert_eq!(ask_face(&res("chosen".into(), 5, Py::Int(5), true)), None, "고른 면과 알아본 면이 같다");
        assert_eq!(ask_face(&res("chosen".into(), 1, Py::Int(5), true)), ask(1, Py::Int(5)), "1면을 골랐는데 5면으로 보인다");
        assert_eq!(ask_face(&res("chosen".into(), 1, Py::Int(5), false)), ask(1, Py::Null), "확신하지 못하면 알아본 면을 말하지 않는다");
        assert_eq!(ask_face(&res("order".into(), 2, Py::Null, false)), ask(2, Py::Null));
        assert_eq!(ask_face(&res("order".into(), 2, Py::Int(3), false)), ask(2, Py::Null));
        assert_eq!(ask_face(&res("auto".into(), 2, Py::Null, true)), ask(2, Py::Null));
        assert_eq!(ask_face(&res(Py::Null, 1, Py::Null, false)), None, "면 자동 고르기가 꺼진 검사는 묻지 않는다");
        assert_eq!(ask_face(&Dict::new()), None);
        assert_eq!(ask_face(&res(PICKED.into(), 3, Py::Null, false)), None);
        assert_eq!(ask_face(&res(PICKED.into(), 5, Py::Int(3), true)), None);
    }

    #[test]
    fn a_pick_of_another_face_than_the_chosen_one_releases_it() {
        assert!(picked_releases(true, 3, 5), "고른 3면과 다른 5면: 고른 면을 푼다");
        assert!(!picked_releases(true, 3, 3), "고른 면 그대로: 그 면을 다시 찍은 것");
        assert!(!picked_releases(false, 3, 5) && !picked_releases(false, 5, 5), "면 띠에서 고르지 않았다");
    }

    #[test]
    fn the_unsure_ask_carries_the_faces_to_pick() {
        let unsure = || Py::Dict(Dict(vec![("face".into(), Py::Int(3)), ("best".into(), Py::Null)]));
        let got = ask_with_choices(unsure(), &[5, 3]);
        assert_eq!(screw_rs::store::dumps(&got), r#"{"face": 3, "best": null, "choices": [5, 3]}"#);
        assert_eq!(ask_with_choices(unsure(), &[]), unsure());
        let other = Py::Dict(Dict(vec![("face".into(), Py::Int(1)), ("best".into(), Py::Int(5))]));
        assert_eq!(ask_with_choices(other.clone(), &[5, 3]), other);
        assert_eq!(ask_with_choices(Py::Null, &[3]), Py::Null);
        assert_eq!(picked_face(&Py::Int(5), &[5, 3]), Some(5));
        for bad in [Py::Int(4), Py::Int(-3), Py::Null, Py::from("3"), Py::Bool(true), Py::Float(3.0)] {
            assert_eq!(picked_face(&bad, &[5, 3]), None, "{bad:?}");
        }
        assert_eq!(picked_face(&Py::Int(3), &[]), None);
    }

    #[test]
    fn place_picks_the_face_then_reads_that_faces_plan_once() {
        use screw_rs::face::FaceBy;
        use screw_rs::inspect::PyNum;
        use std::cell::RefCell;
        let fp = face::Params::default();
        let (w, h) = (1024, 768);
        let reference = |k: i64| Reference { points: vec![[k as f64 / 10.0, 0.5, 0.02]], size: Some([PyNum::Int(1024), PyNum::Int(768)]), moved: false };
        let asked = RefCell::new(vec![]);
        let plan = |k: i64| {
            asked.borrow_mut().push(k);
            (Some(reference(k)), Some(k + 10))
        };
        let get = |k: u32| Some(reference(i64::from(k)));
        let p = place(None, false, 2, get, plan, &[], w, h, &fp);
        assert_eq!((p.pick.clone(), p.face, p.reference.clone(), p.count, p.snapped), (None, 2, Some(reference(2)), Some(12), None));
        let sure = Found { scores: vec![Some(3), None, None, Some(80)], best: Some(4), top: 80, second: 3, sure: true, ..Found::default() };
        let p = place(Some(Some(&sure)), false, 2, get, plan, &[], w, h, &fp);
        assert_eq!((p.face, p.count, p.snapped), (4, Some(14), None));
        assert_eq!(p.reference, Some(reference(4)));
        assert_eq!(p.pick.as_ref().map(|k| (k.face, k.rec.face_by, k.rec.face_best, k.moved.clone())), Some((4, FaceBy::Auto, Some(4), None)));
        let p = place(Some(Some(&sure)), true, 2, get, plan, &[], w, h, &fp);
        assert_eq!((p.face, p.count, p.pick.as_ref().map(|k| k.rec.face_by)), (2, Some(12), Some(FaceBy::Chosen)));
        let p = place(Some(None), false, 3, get, plan, &[], w, h, &fp);
        assert_eq!((p.face, p.count, p.pick.as_ref().map(|k| (k.rec.face_by, k.rec.face_sure, k.rec.face_scores.clone()))), (3, Some(13), Some((FaceBy::Order, false, None))));
        let p = place(Some(Some(&sure)), false, 2, get, |_| (None, Some(4)), &[], w, h, &fp);
        assert_eq!((p.face, p.reference, p.count, p.snapped), (4, None, Some(4), None));
        assert_eq!(*asked.borrow(), [2, 4, 2, 3], "기록할 면으로 한 번씩만 읽는다");
    }
}
