//! 기록 저장소(Store).
//! 날짜 폴더마다 기록 한 줄(JSON)과 사진을 저장한다. 용량 한도와 디스크의 남은 양을 먼저 본다.
//! 하루 기록 읽기, 날짜 목록, 표시 남기기, 지우기도 한다.
//! save_face 는 한 면을 저장하고 부품 한 개의 진행 상태(Unit)를 다음으로 넘긴다.

use super::Error;
use super::calc::{FACES_MAX, ITEM_KEYS, MARKS, NOT_SAVED, date_ok, face_no, id_ok, limit_bytes, path_name, photo_id, plain_error, record_id, score, stamp};
use super::clock::DateTime;
use super::day::{DayCache, Fate, Recs, count_lines, delete_args, drop_plan, has_text, keep_newlines, line_hits, marks_without, merge_day, photo_owner, read_from, tally};
use super::image::encode_image;
use super::pyjson::{Dict, Py, dumps, dumps_indent, loads_utf8, py_eq, py_str, py_strip};
use super::unit::{Unit, face_summary, unit_name};
use super::calc::OsStep;
use super::{WriteError, log_error, mkdir_p, replace, write_atomic, write_file};
use crate::cv::Image;
use crate::inspect::{py_format_g, py_round};
use crate::model::round_to;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const NEAR_TEXT: &str = "저장 한도의 90%를 넘었습니다. 한도가 차면 새 사진을 저장하지 않습니다";
pub const FULL_TEXT: &str = "저장 한도가 찼습니다. 새 사진은 저장하지 않고 글 기록만 남깁니다. 기록 탭에서 지우거나 설정에서 한도를 올리세요";
pub const FULL_NOTE: &str = "저장 한도가 차서 이 검사의 사진은 저장하지 않았습니다(글 기록은 남겼습니다)";
pub const EXTRA_FULL_NOTE: &str = "저장 한도가 차서 비교 사진은 저장하지 않았습니다(비교 기록은 남겼습니다)";
const GB: f64 = 1073741824.0;
const MB: f64 = 1048576.0;

#[derive(Clone, Debug, PartialEq)]
pub struct StoreParams {
    pub min_free_gb: f64,
    pub near_frac: f64,
    pub recount_sec: f64,
    pub full_recount_sec: f64,
    pub cache_days: usize,
}

impl Default for StoreParams {
    fn default() -> Self {
        StoreParams { min_free_gb: 1.0, near_frac: 0.9, recount_sec: 3600.0, full_recount_sec: 10.0, cache_days: 2 }
    }
}

impl StoreParams {
    fn disk_note(&self) -> String {
        format!("디스크 남은 공간이 {} GB 아래라 사진을 저장하지 않았습니다(글 기록은 남겼습니다)", py_format_g(self.min_free_gb))
    }
    pub fn extra_disk_note(&self) -> String {
        format!("디스크 남은 공간이 {} GB 아래라 비교 사진은 저장하지 않았습니다(비교 기록은 남겼습니다)", py_format_g(self.min_free_gb))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveOpts {
    pub max_side: i64,
    pub quality: i64,
    pub limit_gb: Py,
}

impl Default for SaveOpts {
    fn default() -> Self {
        SaveOpts { max_side: 1920, quality: 88, limit_gb: Py::Float(0.0) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhotoFile {
    pub day: String,
    pub mtime: f64,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeleteOut {
    pub records: usize,
    pub files: usize,
    pub freed: u64,
    pub error: String,
    pub ids: Vec<String>,
}

impl DeleteOut {
    pub fn to_dict(&self) -> Dict {
        Dict(vec![
            ("records".into(), self.records.into()),
            ("files".into(), self.files.into()),
            ("freed".into(), Py::Int(self.freed as i128)),
            ("error".into(), self.error.as_str().into()),
            ("ids".into(), Py::List(self.ids.iter().map(|s| Py::from(s.as_str())).collect())),
        ])
    }
}

pub fn over_limit(used: u64, nbytes: u64, limit: f64) -> bool {
    limit > 0.0 && used.saturating_add(nbytes) as f64 > limit
}

pub fn stale(p: &StoreParams, waited: f64, used: u64, limit: f64) -> bool {
    waited > p.recount_sec || (limit > 0.0 && used as f64 >= limit * p.near_frac && waited >= p.full_recount_sec)
}

pub fn photo_totals(files: &[PhotoFile]) -> (u64, usize) {
    let used = files.iter().map(|f| f.size).sum();
    let ids: HashSet<(&str, String)> = files.iter().map(|f| (f.day.as_str(), photo_id(&f.name))).collect();
    (used, ids.len())
}

pub fn status_of(p: &StoreParams, used: u64, images: usize, refused: u64, warning: &str, disk_low: bool, limit_gb: &Py) -> Dict {
    let limit = limit_bytes(limit_gb);
    let used_f = used as f64;
    let warning = if disk_low {
        format!("디스크 남은 공간이 {} GB 아래라 사진을 저장하지 않습니다(글 기록은 남깁니다)", py_format_g(p.min_free_gb))
    } else {
        let full = limit > 0.0 && (used_f >= limit || (refused > 0 && used.saturating_add(refused) as f64 > limit));
        let near = limit > 0.0 && used_f >= limit * p.near_frac;
        [warning, if full { FULL_TEXT } else if near { NEAR_TEXT } else { "" }].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" ")
    };
    let limit_mb = if limit > 0.0 { py_round(limit / MB).max(1) } else { 0 };
    Dict(vec![
        ("used_mb".into(), round_to(used_f / MB, 1).into()),
        ("limit_mb".into(), limit_mb.into()),
        ("images".into(), images.into()),
        ("warning".into(), warning.into()),
    ])
}

pub fn item(day: &str, rec: &Dict, mark: &Py, names: &HashSet<String>) -> Dict {
    let rid = py_str(rec.at("id"));
    let image = path_name(&py_str(rec.at("image").or(&Py::from(format!("{rid}.jpg"))))).to_string();
    let screws: Vec<Py> = rec.at("screws").as_list().map(<[Py]>::to_vec).unwrap_or_default();
    let sc = score(&screws, rec.at("expected").or(&Py::Int(0)), false).ok();
    let m = mark.as_dict().cloned().unwrap_or_default();
    let mut out = Dict(ITEM_KEYS.iter().map(|k| (k.to_string(), rec.at(k).clone())).collect());
    out.set("photo_saved", (!rec.contains("saved_size") || !rec.at("saved_size").is_null()).into());
    let mark = if MARKS.iter().any(|k| py_eq(m.at("mark"), &Py::from(*k))) { m.at("mark").clone() } else { Py::from("none") };
    let pick = |k: &str, or: Py| if rec.at(k).is_null() { or } else { rec.at(k).clone() };
    let updates: Vec<(&str, Py)> = vec![
        ("id", rid.as_str().into()),
        ("product", rec.at("product").or(&Py::from("")).clone()),
        ("score", pick("score", sc.as_ref().map_or(Py::Null, |s| s.value.into()))),
        ("score_basis", rec.at("score_basis").or(&sc.as_ref().map_or(Py::Null, |s| s.basis.as_str().into())).clone()),
        ("score_min", if rec.contains("score_min") { rec.at("score_min").clone() } else { sc.as_ref().and_then(|s| s.low).into() }),
        ("mark", mark),
        ("memo", py_str(m.at("memo").or(&Py::from(""))).into()),
        ("marked_at", m.at("at").clone()),
        ("has_image", names.contains(&image).into()),
        ("image", format!("/records/{day}/{image}").into()),
        ("view", format!("/api/records/view?date={day}&id={rid}").into()),
        ("screws", Py::List(screws)),
        ("size", rec.at("size").clone()),
        ("face", face_no(rec.at("face"), FACES_MAX).into()),
        ("faces", face_no(rec.at("faces"), FACES_MAX).into()),
        ("unit", unit_name(rec.at("unit")).map(str::to_string).into()),
    ];
    for (k, v) in updates {
        out.set(k, v);
    }
    out
}

pub fn record_line(res: &Dict, rid: &str, size: Option<[usize; 2]>) -> Result<Dict, Error> {
    for k in ["image", "id", "saved_size"] {
        if res.contains(k) {
            return Err(Error::Value(format!("dict() got multiple values for keyword argument '{k}'")));
        }
    }
    let mut line = Dict(vec![("image".into(), format!("{rid}.jpg").into())]);
    line.0.extend(res.iter().filter(|(k, _)| !NOT_SAVED.contains(k)).map(|(k, v)| (k.to_string(), v.clone())));
    line.0.push(("id".into(), rid.into()));
    line.0.push(("saved_size".into(), size.map_or(Py::Null, |[w, h]| Py::List(vec![w.into(), h.into()]))));
    Ok(line)
}

fn mono_now() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

fn free_bytes(root: &Path) -> Option<u64> {
    let p = root.ancestors().find(|p| p.exists())?;
    let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

fn mtime_ns_of(m: &std::fs::Metadata) -> i128 {
    m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128
}

pub struct Store {
    pub root: PathBuf,
    pub params: StoreParams,
    pub used: u64,
    pub images: usize,
    pub warning: String,
    pub refused: u64,
    pub counted: f64,
    pub mono: fn() -> f64,
    pub free: fn(&Path) -> Option<u64>,
    pub scans: usize,
    issued: Vec<String>,
    cache: Vec<(String, DayCache)>,
    counts: HashMap<String, ((i128, u64), usize)>,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Store {
        Self::with(root, StoreParams::default(), mono_now, free_bytes)
    }

    pub fn with(root: impl Into<PathBuf>, params: StoreParams, mono: fn() -> f64, free: fn(&Path) -> Option<u64>) -> Store {
        let mut s = Store { root: root.into(), params, used: 0, images: 0, warning: String::new(), refused: 0, counted: 0.0, mono, free, scans: 0, issued: vec![], cache: vec![], counts: HashMap::new() };
        s.recount();
        s
    }

    pub fn photos(&mut self) -> Vec<PhotoFile> {
        self.scans += 1;
        let Ok(rd) = std::fs::read_dir(&self.root) else { return vec![] };
        let days: Vec<(String, PathBuf)> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().to_str().filter(|n| date_ok(n)).map(|n| (n.to_string(), e.path())))
            .collect();
        days.iter()
            .flat_map(|(day, path)| {
                std::fs::read_dir(path).into_iter().flatten().flatten().filter_map(move |e| {
                    let name = e.file_name().to_str()?.to_string();
                    if !name.ends_with(".jpg") || !e.file_type().ok()?.is_file() {
                        return None;
                    }
                    let m = std::fs::symlink_metadata(e.path()).ok()?;
                    Some(PhotoFile { day: day.clone(), mtime: m.mtime() as f64 + m.mtime_nsec() as f64 / 1e9, name, path: e.path(), size: m.size() })
                })
            })
            .collect()
    }

    pub fn recount(&mut self) {
        let files = self.photos();
        (self.used, self.images) = photo_totals(&files);
        self.counted = (self.mono)();
    }

    pub fn free_bytes(&self) -> Option<u64> {
        (self.free)(&self.root)
    }

    pub fn disk_low(&self) -> bool {
        self.free_bytes().is_some_and(|f| (f as f64) < self.params.min_free_gb * GB)
    }

    pub fn status(&self, limit_gb: &Py) -> Dict {
        status_of(&self.params, self.used, self.images, self.refused, &self.warning, self.disk_low(), limit_gb)
    }

    fn fits(&mut self, nbytes: u64, limit: f64) -> bool {
        if over_limit(self.used, nbytes, limit) && (self.mono)() - self.counted >= self.params.full_recount_sec {
            self.recount();
        }
        !over_limit(self.used, nbytes, limit)
    }

    pub fn put_photo(&mut self, day: &str, name: &str, jpg: &[u8], limit_gb: &Py) -> Result<String, Error> {
        if !date_ok(day) || path_name(name) != name || !name.ends_with(".jpg") {
            return Err(Error::Value(format!("사진 이름이 잘못됐습니다: {day}/{name}")));
        }
        if self.disk_low() {
            return Ok(self.params.extra_disk_note());
        }
        let d = self.root.join(day);
        if !self.fits(jpg.len() as u64, limit_bytes(limit_gb)) {
            return Ok(EXTRA_FULL_NOTE.into());
        }
        mkdir_p(&d).map_err(Error::Os)?;
        if d.join(name).exists() {
            return Err(Error::Io(std::io::Error::new(std::io::ErrorKind::AlreadyExists, format!("같은 이름의 사진이 이미 있습니다: {name}"))));
        }
        let tmp = d.join(format!("{name}.tmp"));
        write_file(&tmp, jpg, false).and_then(|()| replace(&tmp, &d.join(name))).map_err(Error::Os)?;
        (self.used, self.images) = (self.used + jpg.len() as u64, self.images + 1);
        Ok(String::new())
    }

    pub fn new_id(&mut self, res: &Dict, now: DateTime) -> Result<(String, DateTime), Error> {
        let mut at = now;
        loop {
            let rid = record_id(at, res.at("product"), res.at("score"), res.at("found"), res.at("read"), res.at("face")).map_err(|e| Error::Value(format!("기록 id 를 만들 수 없는 값입니다({e:?})")))?;
            if !self.issued.contains(&rid) && !self.root.join(at.day_name()).join(format!("{rid}.jpg")).exists() {
                self.issued.push(rid.clone());
                let n = self.issued.len();
                if n > 500 {
                    self.issued.drain(..n - 500);
                }
                return Ok((rid, at));
            }
            at = at.add_micros(1000);
        }
    }

    pub fn save(&mut self, res: &Dict, img: Option<&Image>, o: &SaveOpts, now: DateTime) -> Result<(Dict, String), Error> {
        self.save_with(res, img, encode_image, o, now)
    }

    pub fn save_with<T: ?Sized>(&mut self, res: &Dict, img: Option<&T>, encode: impl Fn(&T, i64, i64) -> Result<(Vec<u8>, [usize; 2]), String>, o: &SaveOpts, now: DateTime) -> Result<(Dict, String), Error> {
        let (rid, at) = self.new_id(res, stamp(res.at("time"), now))?;
        let d = self.root.join(at.day_name());
        let (mut jpg, mut note, mut failed) = (None, String::new(), String::new());
        if let Some(img) = img {
            if self.disk_low() {
                note = self.params.disk_note();
            } else {
                match encode(img, o.max_side, o.quality.clamp(50, 95)) {
                    Ok(v) => jpg = Some(v),
                    Err(ex) => (note, failed) = (format!("사진을 저장하지 못했습니다: {ex}"), format!("사진을 저장하지 못했습니다: {ex}")),
                }
            }
        }
        let limit = limit_bytes(&o.limit_gb);
        mkdir_p(&d).map_err(Error::Os)?;
        if let Some((j, _)) = &jpg
            && !self.fits(j.len() as u64, limit)
        {
            (self.refused, note, jpg) = (j.len() as u64, FULL_NOTE.into(), None);
        }
        let mut line = record_line(res, &rid, jpg.as_ref().map(|j| j.1))?;
        let mut size = None;
        if let Some((j, dims)) = &jpg {
            let tmp = d.join(format!("{rid}.jpg.tmp"));
            match write_file(&tmp, j, false).and_then(|()| replace(&tmp, &d.join(format!("{rid}.jpg")))) {
                Ok(()) => size = Some(*dims),
                Err(ex) => {
                    let msg = ex.py_text();
                    (note, failed) = (format!("사진을 저장하지 못했습니다: {msg}"), format!("사진을 저장하지 못했습니다: {msg}"));
                    line = record_line(res, &rid, None)?;
                }
            }
        }
        let data = (dumps(&Py::Dict(line.clone())) + "\n").into_bytes();
        if let Err(e) = append_line(&d.join("results.jsonl"), &data) {
            if size.is_some() {
                let _ = std::fs::remove_file(d.join(format!("{rid}.jpg")));
            }
            return Err(Error::Os(e));
        }
        self.warning = failed;
        if let (Some(_), Some((j, _))) = (size, &jpg) {
            (self.used, self.images, self.refused) = (self.used + j.len() as u64, self.images + 1, 0);
        }
        if stale(&self.params, (self.mono)() - self.counted, self.used, limit) {
            self.recount();
        }
        Ok((line, note))
    }

    pub fn load_day(&mut self, day: &str) -> Recs {
        if !date_ok(day) {
            return Arc::new(vec![]);
        }
        let f = self.root.join(day).join("results.jsonl");
        let Ok(st) = std::fs::metadata(&f) else { return Arc::new(vec![]) };
        let sig = (st.ino(), mtime_ns_of(&st), st.size());
        let hit = self.cache.iter().position(|(k, _)| k == day).map(|i| self.cache.remove(i).1);
        if let Some(h) = hit.as_ref().filter(|h| h.sig == sig) {
            self.cache.push((day.to_string(), h.clone()));
            return h.out.clone();
        }
        let (pos, end, recs) = read_from(hit.as_ref(), st.ino(), st.size());
        let read = (|| -> std::io::Result<(u64, Vec<u8>, Recs, Vec<u8>)> {
            let mut fh = std::fs::File::open(&f)?;
            fh.seek(SeekFrom::Start(pos - end.len() as u64))?;
            let mut head = vec![0; end.len()];
            let got = read_up_to(&mut fh, &mut head)?;
            let (pos, end, recs) = if head[..got] == end[..] {
                (pos, end, recs)
            } else {
                fh.seek(SeekFrom::Start(0))?;
                (0, vec![], Arc::new(vec![]))
            };
            let mut data = vec![];
            fh.read_to_end(&mut data)?;
            Ok((pos, end, recs, data))
        })();
        let Ok((pos, end, recs, data)) = read else { return Arc::new(vec![]) };
        let c = merge_day(sig, pos, &end, &recs, &data);
        let out = c.out.clone();
        self.cache.push((day.to_string(), c));
        while self.cache.len() > self.params.cache_days {
            self.cache.remove(0);
        }
        out
    }

    pub fn raw(&mut self, day: &str, rid: &str) -> Option<Dict> {
        if !id_ok(rid) {
            return None;
        }
        self.load_day(day).iter().rev().find(|r| r.at("id").as_str() == Some(rid)).map(|r| Dict::clone(r))
    }

    pub fn marks(&self, day: &str) -> Dict {
        match std::fs::read(self.root.join(day).join("marks.json")).ok().map(|b| loads_utf8(&b)) {
            Some(Ok(Py::Dict(d))) => d,
            _ => Dict::new(),
        }
    }

    pub fn names(&self, day: &str) -> HashSet<String> {
        std::fs::read_dir(self.root.join(day)).map(|rd| rd.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).collect()).unwrap_or_default()
    }

    pub fn items(&mut self, day: &str) -> Vec<Dict> {
        let recs = self.load_day(day);
        let (marks, names) = (self.marks(day), self.names(day));
        let by_id: HashMap<&str, &Py> = marks.iter().collect();
        recs.iter().rev().map(|r| item(day, r, by_id.get(py_str(r.at("id")).as_str()).copied().unwrap_or(&Py::Null), &names)).collect()
    }

    pub fn count(&mut self, day: &str) -> usize {
        let f = self.root.join(day).join("results.jsonl");
        let Ok(st) = std::fs::metadata(&f) else { return 0 };
        let sig = (mtime_ns_of(&st), st.size());
        if let Some((s, n)) = self.counts.get(day)
            && *s == sig
        {
            return *n;
        }
        let Ok(data) = std::fs::read(&f) else { return 0 };
        let n = count_lines(&data);
        self.counts.insert(day.to_string(), (sig, n));
        n
    }

    pub fn days(&mut self) -> Vec<Dict> {
        let Ok(rd) = std::fs::read_dir(&self.root) else { return vec![] };
        let mut names: Vec<String> = rd.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|n| date_ok(n)).collect();
        names.sort_by(|a, b| b.cmp(a));
        names
            .into_iter()
            .filter_map(|day| {
                let n = self.count(&day);
                (n > 0).then(|| {
                    let marks = self.marks(&day);
                    let got: Vec<&Py> = marks.iter().filter_map(|(_, m)| m.as_dict().map(|m| m.at("mark"))).collect();
                    let k = |s: &str| got.iter().filter(|m| py_eq(m, &Py::from(s))).count();
                    let (normal, error) = (k("normal"), k("error"));
                    Dict(vec![
                        ("date".into(), day.as_str().into()),
                        ("count".into(), n.into()),
                        ("normal".into(), normal.into()),
                        ("error".into(), error.into()),
                        ("none".into(), n.saturating_sub(normal + error).into()),
                    ])
                })
            })
            .collect()
    }

    pub fn delete(&mut self, day: &Py, ids: &Py) -> Result<DeleteOut, Error> {
        let (day, want) = delete_args(day, ids)?;
        let day = day.as_str();
        let mut out = DeleteOut::default();
        let d = self.root.join(day);
        let (f, mp) = (d.join("results.jsonl"), d.join("marks.json"));
        let is_link = std::fs::symlink_metadata(&d).is_ok_and(|m| m.file_type().is_symlink());
        if want.is_empty() || is_link || !d.is_dir() {
            return Ok(out);
        }
        let data = match std::fs::read(&f) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => {
                log_error("기록 지우기, 기록 파일 읽기", &e);
                out.error = format!("기록 파일을 읽지 못했습니다 ({})", plain_error(&e));
                return Ok(out);
            }
        };
        let lines = keep_newlines(&data);
        let (known, hit) = line_hits(&lines, &want);
        let found: HashSet<String> = hit.iter().map(|(_, r)| r.clone()).collect();
        let mut stuck = HashSet::new();
        let (mut emptied, mut kept) = (false, false);
        if !found.is_empty() {
            let entries: Vec<std::fs::DirEntry> = match std::fs::read_dir(&d) {
                Ok(rd) => rd.flatten().collect(),
                Err(e) => {
                    log_error("기록 지우기, 날짜 폴더 읽기", &e);
                    out.error = format!("날짜 폴더를 읽지 못했습니다 ({})", plain_error(&e));
                    return Ok(out);
                }
            };
            let tried: Vec<(String, Fate, Option<std::io::Error>)> = entries
                .iter()
                .filter_map(|e| e.file_name().to_str().filter(|n| n.ends_with(".jpg") && e.file_type().is_ok_and(|t| t.is_file())).map(|n| (n.to_string(), e.path())))
                .map(|(name, path)| match photo_owner(&name, &known, &found) {
                    None => (name, Fate::Kept, None),
                    Some(rid) => {
                        let (fate, ex) = unlink_photo(&path, rid);
                        (name, fate, ex)
                    }
                })
                .collect();
            if let Some(ex) = tried.iter().find_map(|(_, _, ex)| ex.as_ref()) {
                log_error("기록 지우기, 사진 지우기", ex);
            }
            let t = tally(tried.iter().map(|(n, f, _)| (n.as_str(), f)));
            (out.files, out.freed, out.error) = (t.files, t.freed, t.error.clone());
            self.used = self.used.saturating_sub(t.freed);
            self.images = self.images.saturating_sub(t.images_gone());
            let (records, rest, ids) = drop_plan(&lines, &hit, &t.stuck);
            stuck = t.stuck;
            if records > 0 {
                let r = if rest.iter().any(|l| has_text(l)) { write_atomic(&f, &rest.concat(), true).map_err(std::io::Error::from) } else { std::fs::remove_file(&f).map(|_| emptied = true) };
                match r {
                    Ok(()) => (out.records, out.ids) = (records, ids),
                    Err(ex) => {
                        log_error("기록 지우기, 기록 파일 고치기", &ex);
                        (out.error, kept) = (format!("사진은 지웠지만 기록 파일을 고치지 못했습니다 ({}). 다시 지워 보세요", plain_error(&ex)), true);
                    }
                }
                if emptied && let Err(ex) = std::fs::remove_file(&mp) && ex.kind() != std::io::ErrorKind::NotFound {
                    log_error("기록 지우기, 표시 파일 지우기", &ex);
                    out.error = format!("기록은 지웠지만 표시 파일을 지우지 못했습니다 ({})", plain_error(&ex));
                }
                self.cache.retain(|(k, _)| k != day);
                self.counts.remove(day);
            }
        }
        if !emptied && !kept {
            let fail = |ex: &std::io::Error| {
                log_error("기록 지우기, 표시 파일 고치기", ex);
                format!("기록은 지웠지만 표시 파일을 고치지 못했습니다 ({})", plain_error(ex))
            };
            match std::fs::read(&mp) {
                Err(ex) if ex.kind() == std::io::ErrorKind::NotFound => {}
                Err(ex) => out.error = fail(&ex),
                Ok(b) => {
                    if let Some(keep) = loads_utf8(&b).ok().and_then(|m| marks_without(&m, &want, &stuck))
                        && let Err(ex) = write_atomic(&mp, (dumps_indent(&Py::Dict(keep), 1) + "\n").as_bytes(), false)
                    {
                        out.error = fail(&ex.err);
                    }
                }
            }
        }
        if emptied {
            let _ = std::fs::remove_dir(&d);
        }
        Ok(out)
    }

    pub fn set_mark(&mut self, day: &Py, rid: &Py, mark: &Py, memo: &Py, now: DateTime) -> (Option<Dict>, String) {
        let (day_s, rid_s) = (py_str(day), py_str(rid));
        if !date_ok(&day_s) || !id_ok(&rid_s) {
            return (None, "날짜나 기록 번호가 잘못됐습니다".into());
        }
        if !mark.is_null() && !mark.as_str().is_some_and(|m| MARKS.contains(&m)) {
            return (None, "표시는 정상(normal), 오류(error), 미정(none) 가운데 하나입니다".into());
        }
        if !memo.is_null() && memo.as_str().is_none() {
            return (None, "메모는 글로 넣으세요".into());
        }
        if memo.as_str().is_some_and(|m| m.chars().count() > 200) {
            return (None, "메모는 200자까지입니다".into());
        }
        let rec = rid.as_str().and_then(|r| self.raw(&day_s, r));
        let Some(rec) = rec else { return (None, "기록이 없습니다".into()) };
        let p = self.root.join(&day_s).join("marks.json");
        let read = if p.exists() { std::fs::read(&p).map_err(|_| ()).and_then(|b| loads_utf8(&b).map_err(|_| ())) } else { Ok(Py::Dict(Dict::new())) };
        let mut marks = match read {
            Ok(Py::Dict(d)) => d,
            _ => {
                let _ = std::fs::rename(&p, self.root.join(&day_s).join(format!("marks.json.bad-{}", now.bad_stamp())));
                Dict::new()
            }
        };
        let old = marks.at(&rid_s).as_dict().cloned().unwrap_or_default();
        let mark = if mark.is_null() {
            if MARKS.iter().any(|k| py_eq(old.at("mark"), &Py::from(*k))) { old.at("mark").clone() } else { Py::from("none") }
        } else {
            mark.clone()
        };
        let memo = match memo.as_str() {
            None => py_str(old.at("memo").or(&Py::from(""))),
            Some(m) => py_strip(m).to_string(),
        };
        marks.set(&rid_s, Py::Dict(Dict(vec![("mark".into(), mark), ("memo".into(), memo.into()), ("at".into(), now.iso_seconds().into())])));
        if let Err(ex) = write_atomic(&p, (dumps_indent(&Py::Dict(marks.clone()), 1) + "\n").as_bytes(), false) {
            return (None, format!("표시를 저장하지 못했습니다: {}", ex.py_text()));
        }
        let names = self.names(&day_s);
        (Some(item(&day_s, &rec, marks.at(&rid_s), &names)), String::new())
    }
}

fn unlink_photo(path: &Path, rid: String) -> (Fate, Option<std::io::Error>) {
    match std::fs::symlink_metadata(path).and_then(|m| std::fs::remove_file(path).map(|_| m.size())) {
        Ok(size) => (Fate::Removed(size), None),
        Err(ex) if ex.kind() == std::io::ErrorKind::NotFound => (Fate::Missing, None),
        Err(ex) => (Fate::Stuck { rid, why: plain_error(&ex) }, Some(ex)),
    }
}

fn read_up_to(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

fn append_line(path: &Path, data: &[u8]) -> Result<(), WriteError> {
    let mut f = std::fs::OpenOptions::new().read(true).append(true).create(true).open(path).map_err(|err| WriteError { step: OsStep::Open(path.to_path_buf()), err })?;
    let mut put = || -> std::io::Result<()> {
        let len = f.seek(SeekFrom::End(0))?;
        if len > 0 {
            f.seek(SeekFrom::End(-1))?;
            let mut last = [0u8];
            f.read_exact(&mut last)?;
            if last[0] != b'\n' {
                f.write_all(b"\n")?;
            }
        }
        f.write_all(data)
    };
    put().map_err(|err| WriteError { step: OsStep::Write, err })
}

#[derive(Clone, Debug)]
pub struct SavedFace {
    pub unit: Unit,
    pub line: Dict,
    pub note: String,
    pub res: Dict,
}

pub fn save_face<T: ?Sized>(
    store: &mut Store,
    unit: &Unit,
    res: &Dict,
    img: Option<&T>,
    encode: impl Fn(&T, i64, i64) -> Result<(Vec<u8>, [usize; 2]), String>,
    o: &SaveOpts,
    now: DateTime,
) -> Result<SavedFace, Error> {
    let uid = unit.plan(res.at("product"), res.at("faces"), res.at("face"), stamp(res.at("time"), now));
    let res = res.clone().with("unit", uid.clone().into());
    let (line, note) = store.save_with(&res, img, encode, o, now)?;
    let summary = face_summary(&line, res.at("crops")).map_err(|e| Error::Value(format!("요약을 만들 수 없는 값입니다({e:?})")))?;
    let next = unit.commit(uid.as_deref(), res.at("product"), res.at("faces"), &summary, res.at("face_by").truthy()).unwrap_or_else(|| unit.clone());
    Ok(SavedFace { unit: next, line, note, res })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pydict;

    #[test]
    fn status_texts_and_limits() {
        let p = StoreParams::default();
        let st = |used: u64, refused: u64, warn: &str, low: bool, lim: Py| status_of(&p, used, 4, refused, warn, low, &lim);
        let limit = Py::Float(5000.0 / GB);
        assert_eq!(st(3500, 0, "", false, limit.clone()), pydict![("used_mb", 0.0), ("limit_mb", 1i64), ("images", 4usize), ("warning", "")]);
        assert_eq!(st(4500, 0, "", false, limit.clone()).at("warning"), &Py::from(NEAR_TEXT));
        assert_eq!(st(5000, 0, "", false, limit.clone()).at("warning"), &Py::from(FULL_TEXT));
        assert_eq!(st(4500, 501, "", false, limit.clone()).at("warning"), &Py::from(FULL_TEXT));
        assert_eq!(st(4500, 500, "", false, limit.clone()).at("warning"), &Py::from(NEAR_TEXT));
        assert_eq!(st(4500, 0, "앞 알림", false, limit.clone()).at("warning"), &Py::from(format!("앞 알림 {NEAR_TEXT}")));
        assert!(st(0, 0, "", true, limit).at("warning").as_str().unwrap().starts_with("디스크 남은 공간이 1 GB 아래라"));
        assert_eq!(st(0, 0, "", false, Py::Float(3.0)).at("limit_mb"), &Py::Int(3072));
        let mbs: Vec<Py> = [0.0001, 0.0004, 0.0005, 0.001, 0.5, 0.0].iter().map(|v| st(0, 0, "", false, Py::Float(*v)).at("limit_mb").clone()).collect();
        assert_eq!(mbs, [1i64, 1, 1, 1, 512, 0].map(Py::from));
        for v in [Py::Float(f64::INFINITY), Py::Float(f64::NAN), Py::Int(-1), Py::from("x"), Py::Null] {
            assert_eq!(st(0, 0, "", false, v).at("limit_mb"), &Py::Int(0));
        }
        assert_eq!(st(1572864, 0, "", false, Py::Null).at("used_mb"), &Py::Float(1.5));
        assert_eq!(st(1101005, 0, "", false, Py::Null).at("used_mb"), &Py::Float(1.1));
        assert_eq!(st(262144, 0, "", false, Py::Null).at("used_mb"), &Py::Float(0.2));
    }

    #[test]
    fn limit_and_recount_decisions() {
        assert!(!over_limit(u64::MAX, u64::MAX, 0.0) && !over_limit(10, 10, -1.0));
        assert!(!over_limit(60, 40, 100.0) && over_limit(60, 41, 100.0));
        assert!(!over_limit(u64::MAX, 1, 1e30) && over_limit(u64::MAX, 1, 1e18));
        let p = StoreParams::default();
        assert!(!stale(&p, 3600.0, 0, 0.0) && stale(&p, 3600.5, 0, 0.0));
        assert!(!stale(&p, 9.9, 90, 100.0) && stale(&p, 10.0, 90, 100.0));
        assert!(!stale(&p, 10.0, 89, 100.0));
        assert!(!stale(&p, 10.0, 90, 0.0));
        let quick = StoreParams { recount_sec: 1.0, ..StoreParams::default() };
        assert!(stale(&quick, 1.5, 0, 0.0));
    }

    #[test]
    fn photo_totals_count_old_small_photos_as_one() {
        let f = |day: &str, name: &str, size| PhotoFile { day: day.into(), mtime: 0.0, name: name.into(), path: PathBuf::new(), size };
        let files = [f("2024-09-15", "030405_100.jpg", 10), f("2024-09-15", "030405_100_result.jpg", 5), f("2024-09-15", "a_t.jpg", 1), f("2024-09-15", "a.jpg", 1), f("2024-09-16", "a.jpg", 1)];
        assert_eq!(photo_totals(&files), (18, 3));
        assert_eq!(photo_totals(&[]), (0, 0));
    }

    #[test]
    fn item_shape_like_python() {
        let rec = pydict![("image", "030405_100.jpg"), ("time", "03:04:05"), ("found", 2i64), ("expected", 0i64), ("screws", Py::List(vec![
            Py::Dict(pydict![("n", 1i64), ("conf", 0.712), ("status", "partial")]), Py::Dict(pydict![("n", 2i64), ("conf", 0.734), ("status", "ok")])])), ("size", Py::List(vec![Py::Int(4284), Py::Int(5712)])), ("id", "030405_100")];
        let names: HashSet<String> = ["030405_100.jpg".to_string()].into();
        let it = item("2024-09-15", &rec, &Py::Null, &names);
        let keys: Vec<&str> = it.keys().collect();
        assert_eq!(keys[..16], ITEM_KEYS.iter().copied().chain(["photo_saved"]).collect::<Vec<_>>()[..]);
        assert_eq!(keys[16..], ["id", "product", "score", "score_basis", "score_min", "mark", "memo", "marked_at", "has_image", "image", "view", "screws", "size", "face", "faces", "unit"]);
        assert_eq!((it.at("score"), it.at("score_min"), it.at("score_basis"), it.at("product")), (&Py::Int(72), &Py::Int(71), &Py::from("나사 인식 신뢰도 평균"), &Py::from("")));
        assert_eq!((it.at("has_image"), it.at("photo_saved"), it.at("mark"), it.at("memo"), it.at("marked_at")), (&Py::Bool(true), &Py::Bool(true), &Py::from("none"), &Py::from(""), &Py::Null));
        assert_eq!(it.at("image"), &Py::from("/records/2024-09-15/030405_100.jpg"));
        assert_eq!(it.at("view"), &Py::from("/api/records/view?date=2024-09-15&id=030405_100"));
        let rec2 = rec.clone().with("score", 5i64.into()).with("score_min", Py::Null).with("saved_size", Py::Null).with("product", "A".into()).with("face", 3i64.into()).with("unit", "U20240921-080001".into());
        let marks = pydict![("030405_100", Py::Dict(pydict![("mark", "pass"), ("memo", 12i64), ("at", "t")]))];
        let it = item("2024-09-15", &rec2, marks.at("030405_100"), &HashSet::new());
        assert_eq!((it.at("score"), it.at("score_min"), it.at("photo_saved"), it.at("has_image")), (&Py::Int(5), &Py::Null, &Py::Bool(false), &Py::Bool(false)));
        assert_eq!((it.at("mark"), it.at("memo"), it.at("marked_at"), it.at("face"), it.at("unit")), (&Py::from("none"), &Py::from("12"), &Py::from("t"), &Py::Int(3), &Py::from("U20240921-080001")));
    }

    #[test]
    fn record_line_order_and_duplicate_keys() {
        let res = pydict![("time", "18:15:30"), ("crops", 1i64), ("hint", "x"), ("score", 85i64)];
        let l = record_line(&res, "R", Some([4, 3])).unwrap();
        assert_eq!(dumps(&Py::Dict(l)), r#"{"image": "R.jpg", "time": "18:15:30", "score": 85, "id": "R", "saved_size": [4, 3]}"#);
        for k in ["image", "id", "saved_size"] {
            assert!(matches!(record_line(&res.clone().with(k, 1i64.into()), "R", None), Err(Error::Value(_))), "{k}");
        }
    }
}
