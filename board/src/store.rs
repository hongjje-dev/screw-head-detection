//! 검사 기록 저장 묶음의 입구.
//! 하위 모듈을 내보내고, 오류 종류와 파일 도움 함수(쓰기, 폴더 만들기, 바꿔 넣기, 수정 시각)를 둔다.

pub mod auto;
pub mod clock;
pub mod calc;
pub mod day;
pub mod image;
pub mod products;
pub mod pyjson;
pub mod records;
pub mod place;
pub mod rootwatch;
pub mod refs;
pub mod turned;
pub mod unit;

pub use auto::{AutoParams, AutoSave, same_place, same_screws};
pub use clock::DateTime;
pub use calc::*;
pub use image::{encode_image, encode_size};
pub use products::{CURRENT_TEXT, EXISTS_TEXT, ONLY_TEXT, ProductList, Products};
pub use pyjson::{Dict, Py, PyErr, dumps, dumps_indent, loads, py_eq, py_str};
pub use day::{DayCache, Fate, PhotoTally};
pub use records::{DeleteOut, SaveOpts, SavedFace, Store, StoreParams, item, save_face};
pub use refs::{FaceDef, References, clean_points, face_def, face_key, face_size, valid_ref};
pub use unit::{Unit, face_summary, next_face, unit_name, units};

use std::fmt;
use std::io::Write as _;
use std::path::Path;

#[derive(Debug)]
pub enum Error {
    Value(String),
    NoSize(String),
    PhotoLeft(std::io::Error),
    Io(std::io::Error),
    Os(WriteError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Value(s) | Error::NoSize(s) => f.write_str(s),
            Error::PhotoLeft(e) | Error::Io(e) => write!(f, "{e}"),
            Error::Os(w) => f.write_str(&w.py_text()),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

#[derive(Debug)]
pub struct WriteError {
    pub step: OsStep,
    pub err: std::io::Error,
}

impl WriteError {
    pub fn py_text(&self) -> String {
        py_os_text(&self.err, &self.step)
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.py_text())
    }
}

impl From<WriteError> for std::io::Error {
    fn from(w: WriteError) -> std::io::Error {
        w.err
    }
}

impl From<WriteError> for Error {
    fn from(w: WriteError) -> Error {
        Error::Io(w.err)
    }
}

pub fn write_file(path: &Path, data: &[u8], sync: bool) -> Result<(), WriteError> {
    let mut f = std::fs::File::create(path).map_err(|err| WriteError { step: OsStep::Open(path.to_path_buf()), err })?;
    let wrote = f.write_all(data).and_then(|()| if sync { f.sync_all() } else { Ok(()) });
    wrote.map_err(|err| WriteError { step: OsStep::Write, err })
}

pub fn mkdir_p(path: &Path) -> Result<(), WriteError> {
    mkdir_p_with(path, &|p| std::fs::create_dir(p), &|p| std::fs::metadata(p).map(|m| m.is_dir()))
}

pub fn mkdir_p_with(path: &Path, mk: &dyn Fn(&Path) -> std::io::Result<()>, is_dir: &dyn Fn(&Path) -> std::io::Result<bool>) -> Result<(), WriteError> {
    let at = |err: std::io::Error| WriteError { step: OsStep::Open(path.to_path_buf()), err };
    let unless_dir = |err: std::io::Error| match is_dir(path) {
        Ok(true) => Ok(()),
        Ok(false) => Err(at(err)),
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOENT | libc::ENOTDIR | libc::EBADF | libc::ELOOP)) => Err(at(err)),
        Err(e) => Err(at(e)),
    };
    match mk(path) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
            let up = match path.parent() {
                Some(u) if u.as_os_str().is_empty() => Path::new("."),
                Some(u) => u,
                None => return Err(at(e)),
            };
            if up == path {
                return Err(at(e));
            }
            mkdir_p_with(up, mk, is_dir)?;
            match mk(path) {
                Ok(()) => Ok(()),
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => Err(at(e)),
                Err(e) => unless_dir(e),
            }
        }
        Err(e) => unless_dir(e),
    }
}

pub fn replace(from: &Path, to: &Path) -> Result<(), WriteError> {
    std::fs::rename(from, to).map_err(|err| WriteError { step: OsStep::Replace(from.to_path_buf(), to.to_path_buf()), err })
}

pub fn write_atomic(path: &Path, data: &[u8], sync: bool) -> Result<(), WriteError> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    write_file(&tmp, data, sync)?;
    replace(&tmp, path)
}

pub fn mtime_ns(path: &Path) -> Option<i128> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128)
}

pub fn log_error(what: &str, e: &dyn fmt::Display) {
    eprintln!("ERROR {what}: {e}");
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        fn pick(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn any(r: &mut Lcg, depth: u32) -> Py {
        let keys = ["n", "x", "y", "r", "conf", "status", "id", "image", "face", "faces", "unit", "screws", "expected", "score", "points", "size", "count", "photo", "k", "time"];
        match r.pick(if depth > 2 { 8 } else { 10 }) {
            0 => Py::Null,
            1 => Py::Bool(r.pick(2) == 1),
            2 => Py::Int([0, 1, -1, 3, 6, 7, 99, 100, i64::MAX as i128, i128::MIN][r.pick(10)]),
            3 => Py::Float([0.0, -0.0, 0.5, 1.5, 1e308, f64::NAN, f64::INFINITY, -1e-300][r.pick(8)]),
            4 => Py::from(["", "missing", "ok", "3", "높음", "U20240921-080001", "1e999", " 1_0 ", "../x.jpg", "가.jpg"][r.pick(10)]),
            5 => Py::BigInt("123456789012345678901234567890123456789012".into()),
            6 | 7 => Py::from(["18:15:30", "9:5:3", "24:00:00", "nan"][r.pick(4)]),
            8 => Py::List((0..r.pick(4)).map(|_| any(r, depth + 1)).collect()),
            _ => Py::Dict(Dict::from_pairs((0..r.pick(6)).map(|_| (keys[r.pick(keys.len())].to_string(), any(r, depth + 1))).collect::<Vec<_>>())),
        }
    }

    struct FakeDisk {
        dirs: std::cell::RefCell<Vec<PathBuf>>,
        files: Vec<PathBuf>,
        locked: Vec<PathBuf>,
        blind: Vec<PathBuf>,
        calls: std::cell::RefCell<Vec<String>>,
    }

    use std::path::PathBuf;

    impl FakeDisk {
        fn new(dirs: &[&str], files: &[&str], locked: &[&str], blind: &[&str]) -> FakeDisk {
            let v = |a: &[&str]| a.iter().map(PathBuf::from).collect::<Vec<_>>();
            FakeDisk { dirs: v(dirs).into(), files: v(files), locked: v(locked), blind: v(blind), calls: vec![].into() }
        }
        fn err(n: i32) -> std::io::Error {
            std::io::Error::from_raw_os_error(n)
        }
        fn mk(&self, p: &Path) -> std::io::Result<()> {
            self.calls.borrow_mut().push(format!("mk {}", p.display()));
            let up = p.parent().map(Path::to_path_buf).unwrap_or_default();
            let has = |q: &Path| self.dirs.borrow().iter().any(|d| d == q);
            if has(p) || self.files.iter().any(|f| f == p) {
                Err(Self::err(libc::EEXIST))
            } else if self.files.contains(&up) {
                Err(Self::err(libc::ENOTDIR))
            } else if !has(&up) {
                Err(Self::err(libc::ENOENT))
            } else if self.locked.contains(&up) {
                Err(Self::err(libc::EACCES))
            } else {
                self.dirs.borrow_mut().push(p.to_path_buf());
                Ok(())
            }
        }
        fn is_dir(&self, p: &Path) -> std::io::Result<bool> {
            self.calls.borrow_mut().push(format!("dir? {}", p.display()));
            if self.blind.iter().any(|b| b == p) {
                return Err(Self::err(libc::EACCES));
            }
            if self.files.iter().any(|f| f == p) {
                return Ok(false);
            }
            if self.dirs.borrow().iter().any(|d| d == p) { Ok(true) } else { Err(Self::err(libc::ENOENT)) }
        }
        fn run(&self, p: &str) -> Result<(), (String, i32)> {
            mkdir_p_with(Path::new(p), &|q| self.mk(q), &|q| self.is_dir(q)).map_err(|w| (w.py_text(), w.err.raw_os_error().unwrap_or(0)))
        }
    }

    #[test]
    fn mkdir_p_follows_python_mkdir_parents() {
        let d = FakeDisk::new(&["/", "/r", "/r/d"], &[], &[], &[]);
        assert_eq!(d.run("/r/d"), Ok(()));
        assert_eq!(*d.calls.borrow(), ["mk /r/d", "dir? /r/d"]);
        let d = FakeDisk::new(&["/", "/r"], &[], &[], &[]);
        assert_eq!(d.run("/r/d"), Ok(()));
        assert_eq!(*d.calls.borrow(), ["mk /r/d"]);
        let d = FakeDisk::new(&["/"], &[], &[], &[]);
        assert_eq!(d.run("/a/b/c"), Ok(()));
        assert_eq!(*d.calls.borrow(), ["mk /a/b/c", "mk /a/b", "mk /a", "mk /a/b", "mk /a/b/c"]);
        assert_eq!(d.dirs.borrow().len(), 4);
        let d = FakeDisk::new(&["/", "/r"], &["/r/d"], &[], &[]);
        assert_eq!(d.run("/r/d"), Err(("[Errno 17] File exists: '/r/d'".into(), libc::EEXIST)));
        let d = FakeDisk::new(&["/", "/r"], &[], &["/r"], &[]);
        assert_eq!(d.run("/r/d"), Err(("[Errno 13] Permission denied: '/r/d'".into(), libc::EACCES)));
        let d = FakeDisk::new(&["/", "/x"], &[], &["/x"], &[]);
        assert_eq!(d.run("/x/r/d"), Err(("[Errno 13] Permission denied: '/x/r'".into(), libc::EACCES)));
        assert_eq!(*d.calls.borrow(), ["mk /x/r/d", "mk /x/r", "dir? /x/r"]);
        let d = FakeDisk::new(&["/"], &["/f"], &[], &[]);
        assert_eq!(d.run("/f/d"), Err(("[Errno 20] Not a directory: '/f/d'".into(), libc::ENOTDIR)));
        let d = FakeDisk::new(&["/", "/r"], &["/r/d"], &[], &["/r/d"]);
        assert_eq!(d.run("/r/d"), Err(("[Errno 13] Permission denied: '/r/d'".into(), libc::EACCES)));
    }

    #[test]
    fn mkdir_p_stops_at_the_top() {
        let no = |_: &Path| Err(std::io::Error::from_raw_os_error(libc::ENOENT));
        let never = |_: &Path| -> std::io::Result<bool> { panic!("없다는 오류에서는 폴더인지 보지 않는다") };
        let e = mkdir_p_with(Path::new("/a/b"), &no, &never).unwrap_err();
        assert_eq!(e.py_text(), "[Errno 2] No such file or directory: '/'");
        let seen = std::cell::RefCell::new(vec![]);
        let log = |p: &Path| {
            seen.borrow_mut().push(p.to_path_buf());
            Err(std::io::Error::from_raw_os_error(libc::ENOENT))
        };
        let e = mkdir_p_with(Path::new("a"), &log, &never).unwrap_err();
        assert_eq!(e.py_text(), "[Errno 2] No such file or directory: '.'");
        assert_eq!(*seen.borrow(), [PathBuf::from("a"), PathBuf::from(".")]);
        let n = std::cell::Cell::new(0);
        let flaky = |p: &Path| {
            n.set(n.get() + 1);
            if p == Path::new("/a") { Ok(()) } else { Err(std::io::Error::from_raw_os_error(libc::ENOENT)) }
        };
        let e = mkdir_p_with(Path::new("/a/b"), &flaky, &never).unwrap_err();
        assert_eq!((e.py_text().as_str(), n.get()), ("[Errno 2] No such file or directory: '/a/b'", 3));
    }

    #[test]
    fn os_error_shows_the_python_text() {
        let w = |step| Error::Os(WriteError { step, err: std::io::Error::from_raw_os_error(libc::ENOSPC) });
        assert_eq!(w(OsStep::Write).to_string(), "[Errno 28] No space left on device");
        assert_eq!(w(OsStep::Open(PathBuf::from("/r/d/results.jsonl"))).to_string(), "[Errno 28] No space left on device: '/r/d/results.jsonl'");
    }

    #[test]
    fn never_panics_on_odd_values() {
        let mut r = Lcg(12345);
        let now = DateTime::new(2026, 1, 1, 0, 0, 0, 0).unwrap();
        for _ in 0..3000 {
            let (a, b, c) = (any(&mut r, 0), any(&mut r, 0), any(&mut r, 0));
            let d = a.as_dict().cloned().unwrap_or_default();
            let _ = score(a.as_list().unwrap_or(&[]), &b, c.truthy());
            let _ = record_id(now, &a, &b, &c, &a, &b);
            let _ = (stamp(&a, now), safe_code(&a), face_no(&a, 6), count_no(&a), face_count(&a), limit_bytes(&a), unit_name(&a));
            let _ = (rec_id(&d), usable(&d), face_summary(&d, &b), same_screws(&a, &b), valid_ref(&a), face_def(&a), clean_points(&a), face_size(&a));
            let _ = records::item("2026-01-01", &d, &b, &Default::default());
            let u = Unit::new("PART-01", &b, []);
            let _ = u.select(&a).map(|u| u.release());
            let _ = u.commit(Some("U1"), &Py::from("PART-01"), &Py::Int(6), &d, c.truthy());
            let _ = u.remove(&["x".into()], &[a.clone(), b.clone()]);
            let _ = Unit::resume(&[d.clone()], "PART-01", &c);
            let _ = units(&[d.clone()]);
            let _ = products::parse_products(&a);
            let _ = products::default_products().upsert(&a, &b, &c, &a, &b);
            let _ = loads(&dumps(&a));
        }
        for _ in 0..2000 {
            let abc = b"{}[]\":,0123456789.eE-+ \n\\uanulltrfs\xff\xc3";
            let bytes: Vec<u8> = (0..r.pick(40)).map(|_| abc[r.pick(abc.len())]).collect();
            let _ = parse_lines(&bytes);
            let _ = line_id(&bytes);
            let _ = pyjson::loads_lossy(&bytes);
        }
    }

    #[test]
    fn dumps_of_loads_is_stable() {
        let mut r = Lcg(7);
        for _ in 0..2000 {
            let v = any(&mut r, 0);
            let t = dumps(&v);
            assert_eq!(dumps(&loads(&t).unwrap()), t);
            let t1 = dumps_indent(&v, 1);
            assert_eq!(dumps_indent(&loads(&t1).unwrap(), 1), t1);
        }
    }
}
