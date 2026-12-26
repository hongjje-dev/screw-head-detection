//! 기록 저장소를 실제 임시 폴더에서 쓰는 시험.
//! 하루 기록 이어 읽기, 사진 다시 세기, 지운 뒤의 진행 상태, 쓰기에 실패했을 때 남는 것을 본다.

use screw_rs::pydict;
use screw_rs::store::*;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::borrow::Borrow;
use std::sync::Arc;

fn tmp_root() -> PathBuf {
    match std::env::var("STORE_TEST_TMP") {
        Ok(d) => PathBuf::from(d).join("shell"),
        Err(_) => Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("store_shell_{}", std::process::id())),
    }
}

struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::process::Command::new("chmod").args(["-R", "u+w"]).arg(&self.0).status();
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_dir(tmp_root());
    }
}

impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Tmp {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

fn tmp(name: &str) -> Tmp {
    let d = tmp_root().join(name);
    if d.exists() {
        std::fs::remove_dir_all(&d).unwrap();
    }
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

thread_local! {
    static MONO: Cell<f64> = const { Cell::new(1000.0) };
}

fn mono() -> f64 {
    MONO.with(|m| m.get())
}

fn tick(sec: f64) {
    MONO.with(|m| m.set(m.get() + sec));
}

fn plenty(_: &Path) -> Option<u64> {
    Some(u64::MAX)
}

fn store(root: &Path) -> Store {
    Store::with(root, StoreParams::default(), mono, plenty)
}

fn at(h: u32, m: u32, s: u32, us: u32) -> DateTime {
    DateTime::new(2024, 9, 20, h, m, s, us).unwrap()
}

fn screw(n: i64, conf: f64) -> Py {
    Py::Dict(pydict![("n", n), ("x", 100 * n), ("y", 50i64), ("r", 20i64), ("status", "ok"), ("conf", conf)])
}

fn result(time: &str) -> Dict {
    pydict![("time", time), ("ms", 120i64), ("found", 2i64), ("expected", 0i64), ("read", 2i64), ("screws", Py::List(vec![screw(1, 0.9), screw(2, 0.8)])), ("score", 85i64), ("product", "PART-01")]
}

fn fake(n: &usize, _side: i64, _q: i64) -> Result<(Vec<u8>, [usize; 2]), String> {
    Ok((vec![0; *n], [4, 3]))
}

fn save(st: &mut Store, t: DateTime, img: Option<usize>, limit: f64) -> (Dict, String) {
    let o = SaveOpts { limit_gb: Py::Float(limit), ..SaveOpts::default() };
    st.save_with(&result(&format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)), img.as_ref(), fake, &o, t).unwrap()
}

fn ids<R: Borrow<Dict>>(v: &[R]) -> Vec<String> {
    v.iter().map(|r| r.borrow().at("id").as_str().unwrap().to_string()).collect()
}

fn set_mtime(p: &Path, secs: u64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    std::fs::File::options().write(true).open(p).unwrap().set_times(std::fs::FileTimes::new().set_modified(t)).unwrap();
}

#[test]
fn load_day_reuses_parsed_lines_and_notices_rewrites() {
    let root = tmp("load_day");
    let mut st = store(&root);
    let day = "2024-09-20";
    for _ in 0..3 {
        save(&mut st, at(18, 15, 30, 408000), None, 0.0);
    }
    let a = st.load_day(day);
    assert_eq!(a.len(), 3);
    assert!(Arc::ptr_eq(&a, &st.load_day(day)));
    let (line, _) = save(&mut st, at(18, 15, 30, 408000), None, 0.0);
    let b = st.load_day(day);
    assert_eq!((b.len(), ids(&b).last().cloned()), (4, line.at("id").as_str().map(str::to_string)));
    assert_eq!(*b, *store(&root).load_day(day));
    assert!(a.iter().zip(b.iter()).all(|(x, y)| Arc::ptr_eq(x, y)));
    let f = root.join(day).join("results.jsonl");
    std::fs::OpenOptions::new().append(true).open(&f).and_then(|mut h| std::io::Write::write_all(&mut h, br#"{"image": "old9.jpg", "time": "09:00:00", "screws": []}"#)).unwrap();
    assert_eq!(ids(&st.load_day(day)).last().map(String::as_str), Some("old9"));
    let (c, _) = save(&mut st, at(18, 15, 31, 0), None, 0.0);
    let got = ids(&st.load_day(day));
    assert_eq!(got[got.len() - 2..], ["old9".to_string(), c.at("id").as_str().unwrap().to_string()]);
    let text = std::fs::read(&f).unwrap();
    let first_end = text.iter().position(|c| *c == b'\n').unwrap() + 1;
    let first_id = ids(&st.load_day(day))[0].clone();
    std::fs::write(&f, &text[first_end..]).unwrap();
    set_mtime(&f, 7);
    assert_eq!(st.load_day(day).len(), 5);
    assert!(st.raw(day, &first_id).is_none());
    let keep = String::from_utf8(std::fs::read(&f).unwrap()).unwrap();
    std::fs::write(&f, keep.replace("\"18:15:30\"", "\"18:15:39\", \"note\": \"edit\"") + "{\"image\": \"old10.jpg\", \"screws\": []}\n").unwrap();
    set_mtime(&f, 8);
    let d = st.load_day(day);
    assert_eq!(d.len(), 6);
    assert!(d.iter().all(|r| r.at("time") != &Py::from("18:15:30")));
    assert_eq!(*d, *store(&root).load_day(day));
    assert!(st.load_day("2024-09-20\n").is_empty() && st.raw(day, "old9\n").is_none());
}

#[test]
fn photos_are_recounted_only_when_needed() {
    let root = tmp("recount");
    let day = "2024-09-20";
    std::fs::create_dir_all(root.join(day)).unwrap();
    for i in 0..3 {
        std::fs::write(root.join(day).join(format!("old{i}.jpg")), vec![0u8; 1000]).unwrap();
    }
    let mut st = store(&root);
    let scans = st.scans;
    assert_eq!((st.used, st.images), (3000, 3));
    let gb = 1073741824.0;
    for _ in 0..5 {
        save(&mut st, at(10, 0, 0, 0), None, 1.0);
    }
    let (line, note) = save(&mut st, at(10, 0, 1, 0), Some(500), 1.0);
    assert_eq!((st.scans, st.used, note.as_str(), line.at("saved_size")), (scans, 3500, "", &Py::List(vec![Py::Int(4), Py::Int(3)])));
    let limit = 5000.0 / gb;
    save(&mut st, at(10, 0, 2, 0), Some(1000), limit);
    assert_eq!(st.status(&Py::Float(limit)).at("warning"), &Py::from(screw_rs::store::records::NEAR_TEXT));
    let (line, note) = save(&mut st, at(10, 0, 3, 0), Some(501), limit);
    assert_eq!((note.as_str(), line.at("saved_size"), st.used, st.refused), (screw_rs::store::records::FULL_NOTE, &Py::Null, 4500, 501));
    assert_eq!(st.status(&Py::Float(limit)).at("warning"), &Py::from(screw_rs::store::records::FULL_TEXT));
    let (_, note) = save(&mut st, at(10, 0, 4, 0), Some(500), limit);
    assert_eq!((note.as_str(), st.used, st.refused, st.scans), ("", 5000, 0, scans));
    std::fs::remove_file(root.join(day).join("old0.jpg")).unwrap();
    std::fs::remove_file(root.join(day).join("old1.jpg")).unwrap();
    let (_, note) = save(&mut st, at(10, 0, 5, 0), Some(1000), limit);
    assert_eq!((note.as_str(), st.scans, st.used), (screw_rs::store::records::FULL_NOTE, scans, 5000));
    tick(10.0);
    let (_, note) = save(&mut st, at(10, 0, 6, 0), Some(1000), limit);
    assert_eq!((note.as_str(), st.scans, st.used, st.images), ("", scans + 1, 4000, 5));
    tick(10.0);
    save(&mut st, at(10, 0, 7, 0), None, 0.0);
    assert_eq!(st.scans, scans + 1);
    tick(3601.0);
    save(&mut st, at(10, 0, 8, 0), None, 0.0);
    assert_eq!(st.scans, scans + 2);
    assert!(root.join(day).join("old2.jpg").exists());
}

fn shoot(st: &mut Store, u: &Unit, t: DateTime, conf: f64) -> (Unit, Dict) {
    let res = pydict![("time", format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)), ("product", "PART-01"), ("face", u.face), ("faces", u.n), ("unit", Py::Null),
        ("found", 1i64), ("read", 1i64), ("screws", Py::List(vec![screw(1, conf)]))];
    let f = save_face::<usize>(st, u, &res, None, fake, &SaveOpts::default(), t).unwrap();
    (f.unit, f.line)
}

fn same_as_files(st: &mut Store, u: &Unit, day: &str) -> bool {
    let s = u.state();
    let items = st.items(day);
    let tab = units(&items);
    let again = Unit::resume(&st.load_day(day)[..], &u.product, &Py::from(u.n)).state();
    let pick = |f: &Py| if f.is_null() { Py::Null } else { Py::List(vec![f.at("id").clone(), f.at("score").clone()]) };
    let mine: Vec<Py> = s.at("faces").as_list().unwrap().iter().map(pick).collect();
    match &u.id {
        None => s.at("done") == &Py::Int(0),
        Some(id) => {
            let theirs: Vec<Py> = tab.at(id).at("faces").as_list().unwrap().iter().map(pick).collect();
            theirs == mine && again.at("faces") == s.at("faces") && again.at("id") == s.at("id")
        }
    }
}

fn drop_lines(st: &mut Store, u: &Unit, day: &str, lines: &[&Dict]) -> (Unit, usize) {
    let ids = Py::List(lines.iter().map(|l| l.at("id").clone()).collect());
    let out = st.delete(&Py::from(day), &ids).unwrap();
    assert_eq!((out.records, out.error.as_str()), (lines.len(), ""));
    let rest: Vec<Py> = st.load_day(day).iter().map(|r| Py::Dict(Dict::clone(r))).collect();
    u.remove(&out.ids, &rest)
}

#[test]
fn unit_after_deletes_matches_records_tab_and_restart() {
    let root = tmp("unit_delete");
    let mut st = store(&root);
    let day = "2024-09-21";
    let t = |s: u32| DateTime::new(2024, 9, 21, 14, 0, s, 0).unwrap();
    let u = Unit::new("PART-01", &Py::Int(6), []);
    let (u, a) = shoot(&mut st, &u, t(0), 0.9);
    let (u, n) = drop_lines(&mut st, &u, day, &[&a]);
    assert_eq!((n, u.id.clone(), u.face, u.fresh), (1, None, 1, false));
    assert!(same_as_files(&mut st, &u, day));
    let (u, _a) = shoot(&mut st, &u, t(1), 0.9);
    let (u, b) = shoot(&mut st, &u, t(2), 0.5);
    let (u, c) = shoot(&mut st, &u, t(3), 0.85);
    let (u, _) = drop_lines(&mut st, &u, day, &[&c]);
    assert_eq!((u.face, u.fresh), (3, false));
    assert!(same_as_files(&mut st, &u, day));
    let (u, _c) = shoot(&mut st, &u, t(4), 0.85);
    let u = u.select(&Py::Int(2)).unwrap();
    let (u, b2) = shoot(&mut st, &u, t(5), 0.8);
    let (u, _) = drop_lines(&mut st, &u, day, &[&b2]);
    let f2 = u.state().at("faces").as_list().unwrap()[1].clone();
    assert_eq!((f2.at("id"), f2.at("score"), u.face), (b.at("id"), &Py::Int(50), 4));
    assert!(same_as_files(&mut st, &u, day));
    let (u, _) = shoot(&mut st, &u, t(10), 0.85);
    let (u, _) = shoot(&mut st, &u, t(11), 0.85);
    let (u, last) = shoot(&mut st, &u, t(12), 0.85);
    assert!(u.fresh);
    let (u, _) = drop_lines(&mut st, &u, day, &[&last]);
    assert_eq!((u.face, u.fresh), (6, false));
    assert!(same_as_files(&mut st, &u, day));
}

#[test]
fn failed_record_write_leaves_unit_and_photos_alone() {
    let root = tmp("unit_fail");
    let mut st = store(&root);
    let day = "2024-09-21";
    std::fs::create_dir_all(root.join(day).join("results.jsonl")).unwrap();
    let u = Unit::new("PART-01", &Py::Int(3), []);
    let res = pydict![("time", "10:00:00"), ("product", "PART-01"), ("face", 1i64), ("faces", 3i64), ("unit", Py::Null), ("screws", Py::List(vec![]))];
    let r = save_face(&mut st, &u, &res, Some(&1000usize), fake, &SaveOpts::default(), DateTime::new(2024, 9, 21, 10, 0, 0, 0).unwrap());
    let Err(Error::Os(w)) = &r else { panic!("글 파일을 못 열었는데: {r:?}") };
    assert_eq!(w.py_text(), format!("[Errno 21] Is a directory: '{}'", root.join(day).join("results.jsonl").display()));
    assert_eq!(r.as_ref().unwrap_err().to_string(), w.py_text());
    let jpgs: Vec<_> = std::fs::read_dir(root.join(day)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".jpg")).collect();
    assert!(jpgs.is_empty());
    assert_eq!((st.used, st.images), (0, 0));
    assert_eq!((u.id.clone(), u.face), (None, 1));
}

#[test]
fn write_errors_name_the_step_like_python() {
    let dir = tmp("write_steps");
    let e = write_atomic(&dir.join("no/x.json"), b"{}", false).unwrap_err();
    assert_eq!(e.step, OsStep::Open(dir.join("no/x.json.tmp")));
    assert_eq!(e.py_text(), format!("[Errno 2] No such file or directory: '{}'", dir.join("no/x.json.tmp").display()));
    std::os::unix::fs::symlink("/dev/full", dir.join("m.json.tmp")).unwrap();
    let e = write_atomic(&dir.join("m.json"), b"{}", false).unwrap_err();
    assert_eq!((e.step.clone(), e.py_text()), (OsStep::Write, "[Errno 28] No space left on device".to_string()));
    let e = write_file(&dir.join("m.json.tmp"), &[0; 100_000], true).unwrap_err();
    assert_eq!(e.step, OsStep::Write);
    std::fs::remove_file(dir.join("m.json.tmp")).unwrap();
    std::fs::create_dir_all(dir.join("d.json/x")).unwrap();
    let e = write_atomic(&dir.join("d.json"), b"{}", true).unwrap_err();
    assert_eq!(e.step, OsStep::Replace(dir.join("d.json.tmp"), dir.join("d.json")));
    assert_eq!(e.py_text(), format!("[Errno 21] Is a directory: '{}' -> '{}'", dir.join("d.json.tmp").display(), dir.join("d.json").display()));
    write_atomic(&dir.join("ok.json"), b"[1]", true).unwrap();
    assert_eq!(std::fs::read(dir.join("ok.json")).unwrap(), b"[1]");
    assert!(!dir.join("ok.json.tmp").exists());
}
