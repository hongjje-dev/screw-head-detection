//! 부품의 면 정의 파일(나사 자리, 나사 수, 면 사진).
//! 자리 값을 검사하고, 읽기, 목록, 저장, 지우기를 한다. 면 사진의 파일 이름도 정한다.

use super::clock::DateTime;
use super::calc::{COUNT_MAX, FACES_MAX, R_MAX, code_ok, count_no, face_no};
use super::pyjson::{Dict, Py, dumps_indent, loads_utf8, py_eq, py_str};
use super::{Error, mtime_ns, write_atomic};
use std::path::{Path, PathBuf};

pub fn valid_ref(r: &Py) -> bool {
    let Some(d) = r.as_dict() else { return false };
    let Some(Py::List(pts)) = d.get("points") else { return false };
    let size = d.at("size");
    let point_ok = |p: &Py| p.as_list().is_some_and(|p| p.len() >= 3 && p[..3].iter().all(|v| v.finite_num().is_some()));
    !pts.is_empty() && pts.iter().all(point_ok) && (!size.truthy() || size.as_list().is_some_and(|s| s.len() == 2 && s.iter().all(|v| v.finite_num().is_some())))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceDef {
    pub count: i64,
    pub points: i64,
    pub use_points: bool,
}

impl FaceDef {
    pub fn to_dict(self) -> Dict {
        Dict(vec![("count".into(), self.count.into()), ("points".into(), self.points.into()), ("use_points".into(), self.use_points.into())])
    }
}

pub fn face_def(entry: &Py) -> Option<FaceDef> {
    let d = entry.as_dict()?;
    let points = if valid_ref(entry) { d.at("points").as_list().map_or(0, |p| p.len() as i64) } else { 0 };
    let count = match count_no(d.at("count")) {
        Some(c) => c,
        None if points > 0 => points,
        None => return None,
    };
    Some(FaceDef { count, points, use_points: points > 0 && count == points })
}

pub fn clean_points(points: &Py) -> Result<Vec<[f64; 3]>, String> {
    let Some(list) = points.as_list() else { return Err("나사 자리는 목록으로 보내세요".into()) };
    if list.len() > COUNT_MAX as usize {
        return Err(format!("나사 자리는 {COUNT_MAX}곳까지입니다"));
    }
    list.iter()
        .enumerate()
        .map(|(i, p)| {
            let v: Option<Vec<f64>> = p.as_list().filter(|p| p.len() == 3).and_then(|p| p.iter().map(Py::finite_num).collect());
            match v.as_deref() {
                Some(&[x, y, r]) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) && r > 0.0 && r <= R_MAX => Ok([x, y, r]),
                _ => Err(format!("나사 자리 값이 잘못됐습니다({}번째. 가운데는 사진 안, 반지름은 사진 너비의 절반까지)", i + 1)),
            }
        })
        .collect()
}

pub fn face_size(entry: &Py) -> Option<Vec<Py>> {
    let size = entry.as_dict()?.get("size")?.as_list()?;
    (size.len() == 2 && size.iter().all(|v| v.finite_num().is_some_and(|f| f > 0.0))).then(|| size.to_vec())
}

pub fn face_key(k: &str) -> bool {
    !k.is_empty() && k.bytes().all(|c| c.is_ascii_digit()) && k.parse::<i64>().is_ok_and(|v| (1..=FACES_MAX).contains(&v))
}

pub fn photo_name(product: &str, face: &Py) -> Option<String> {
    let f = face_no(face, FACES_MAX)?;
    code_ok(product).then(|| format!("{product}_f{f}.jpg"))
}

static EMPTY: Dict = Dict(Vec::new());

pub fn faces_of<'a>(data: &'a Dict, product: &str) -> &'a Dict {
    data.get(product).and_then(Py::as_dict).unwrap_or(&EMPTY)
}

pub fn entry<'a>(data: &'a Dict, product: &str, face: &Py) -> &'a Py {
    faces_of(data, product).at(&py_str(face))
}

pub fn put(data: &Dict, product: &str, faces: Dict) -> Dict {
    let rest = Dict(data.0.iter().filter(|(k, _)| k != product).cloned().collect());
    if faces.is_empty() { rest } else { rest.with(product, Py::Dict(faces)) }
}

pub fn get(data: &Dict, product: &str, face: &Py) -> Option<Py> {
    let r = entry(data, product, face);
    face_def(r).filter(|d| d.use_points).map(|_| r.clone())
}

pub fn plan(data: &Dict, product: &str, face: &Py) -> (Option<Py>, Option<i64>) {
    (get(data, product, face), face_def(entry(data, product, face)).map(|d| d.count))
}

pub fn counts(data: &Dict, product: &str) -> Dict {
    let mut v: Vec<(String, Py)> = faces_of(data, product).iter().filter(|(k, _)| face_key(k)).filter_map(|(k, e)| face_def(e).map(|d| (k.to_string(), Py::from(d.count)))).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    Dict(v)
}

pub fn photo_path(dir: &Path, product: &str, face: &Py, e: &Py) -> Option<PathBuf> {
    let name = photo_name(product, face)?;
    (e.as_dict().is_some() && py_eq(e.at("photo"), &Py::from(name.as_str()))).then(|| dir.join(name))
}

pub fn listing(data: &Dict, dir: &Path, product: &str, n: &Py, circles: bool, photo_v: impl Fn(&Path) -> Option<i64>) -> Vec<Py> {
    let faces = faces_of(data, product);
    (1..=face_no(n, FACES_MAX).unwrap_or(FACES_MAX))
        .map(|k| {
            let e = faces.at(&k.to_string());
            let Some(d) = face_def(e) else { return Py::Null };
            let ver = photo_path(dir, product, &Py::from(k), e).and_then(|p| photo_v(&p));
            let size = match e.at("size") {
                Py::List(s) if s.len() == 2 => Py::List(s.clone()),
                _ => Py::Null,
            };
            let created = if e.at("created").as_str().is_some() { e.at("created").clone() } else { Py::Null };
            let mut out = Dict(vec![("face".into(), k.into())]);
            out.0.extend(d.to_dict().0);
            out.0.extend([
                ("photo".into(), ver.is_some().into()),
                ("photo_v".into(), ver.unwrap_or(0).into()),
                ("size".into(), size),
                ("model".into(), py_str(e.at("model").or(&Py::from(""))).into()),
                ("created".into(), created),
            ]);
            if circles {
                let c = if d.points > 0 { e.at("points").as_list().unwrap_or(&[]).iter().map(|p| Py::List(p.as_list().unwrap_or(&[]).iter().take(3).cloned().collect())).collect() } else { vec![] };
                out.set("circles", Py::List(c));
            }
            Py::Dict(out)
        })
        .collect()
}

pub fn new_entry(product: &str, face: &Py, r: &Py, with_photo: bool) -> Result<Dict, Error> {
    let bad = || Error::Value("부품 정의 값이 잘못됐습니다".into());
    let name = photo_name(product, face).ok_or_else(bad)?;
    let mut e = Dict(r.as_dict().ok_or_else(bad)?.iter().filter(|(k, _)| *k != "photo" && *k != super::turned::TURNED_KEY).map(|(k, v)| (k.to_string(), v.clone())).collect());
    let good = if e.at("points").is_null() || py_eq(e.at("points"), &Py::List(vec![])) {
        e.remove("points");
        count_no(e.at("count")).is_some()
    } else {
        let ok = valid_ref(&Py::Dict(e.clone()));
        if ok {
            let n = e.at("points").as_list().map_or(0, |p| p.len() as i64);
            if !e.contains("count") {
                e.set("count", n.into());
            }
            count_no(e.at("count")).is_some() || py_eq(e.at("count"), &Py::from(n))
        } else {
            false
        }
    };
    if !good {
        return Err(bad());
    }
    if with_photo {
        e.set("photo", name.into());
    }
    Ok(e)
}

pub fn with_face(data: &Dict, product: &str, face: &Py, e: Py) -> Dict {
    faces_of(data, product).clone().with(&py_str(face), e)
}

pub fn count_entry(data: &Dict, product: &str, face: &Py, count: &Py, now: DateTime) -> Result<Dict, Error> {
    if photo_name(product, face).is_none() || count_no(count).is_none() {
        return Err(Error::Value("부품 정의 값이 잘못됐습니다".into()));
    }
    Ok(match entry(data, product, face) {
        Py::Dict(old) => old.clone().with("count", count.clone()),
        _ => Dict(vec![("created".into(), now.iso_seconds().into()), ("count".into(), count.clone())]),
    })
}

pub fn points_entry(data: &Dict, product: &str, face: &Py, points: &Py, count: &Py, now: DateTime) -> Result<Dict, Error> {
    if photo_name(product, face).is_none() || count_no(count).is_none() || clean_points(points).is_err() {
        return Err(Error::Value("부품 정의 값이 잘못됐습니다".into()));
    }
    let old = entry(data, product, face);
    if points.truthy() && face_size(old).is_none() {
        return Err(Error::NoSize("면 사진을 넣은 적이 없는 면입니다".into()));
    }
    let mut e = old.as_dict().map(|o| Dict(o.iter().filter(|(k, _)| *k != "points").map(|(k, v)| (k.to_string(), v.clone())).collect())).unwrap_or_default();
    e.set("created", now.iso_seconds().into());
    e.set("count", count.clone());
    if points.truthy() {
        e.set("points", Py::List(points.as_list().unwrap_or(&[]).iter().map(|p| Py::List(p.as_list().unwrap_or(&[]).to_vec())).collect()));
    }
    Ok(e)
}

pub fn dump_refs(data: &Dict) -> String {
    dumps_indent(&Py::Dict(data.clone()), 1) + "\n"
}

pub struct References {
    pub path: PathBuf,
    pub dir: PathBuf,
    pub warning: String,
    pub wall: fn() -> DateTime,
    data: Dict,
    mtime: Option<i128>,
    broken: bool,
}

const UNREADABLE: &str = "부품 정의 파일을 읽을 수 없습니다. 다시 등록해 주세요";

fn unlink(f: &Path, quiet: bool) -> std::io::Result<()> {
    let r = match std::fs::symlink_metadata(f) {
        Ok(m) if m.file_type().is_symlink() || m.is_file() => std::fs::remove_file(f),
        _ => Ok(()),
    };
    if quiet { Ok(()) } else { r }
}

impl References {
    pub fn new(path: impl Into<PathBuf>, legacy: Option<&Path>, product: &str) -> References {
        Self::with_clock(path, legacy, product, DateTime::now_local)
    }

    pub fn with_clock(path: impl Into<PathBuf>, legacy: Option<&Path>, product: &str, wall: fn() -> DateTime) -> References {
        let path = path.into();
        let dir = path.with_file_name("faces");
        let mut r = References { path, dir, warning: String::new(), wall, data: Dict::new(), mtime: None, broken: false };
        if let Some(legacy) = legacy
            && !r.path.exists()
        {
            r.migrate(legacy, product);
        }
        r.load();
        r
    }

    fn migrate(&mut self, legacy: &Path, product: &str) {
        let raw = match std::fs::read(legacy) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => Err(String::new()),
            Ok(b) => loads_utf8(&b),
        };
        let Ok(r) = raw else {
            self.warning = UNREADABLE.into();
            return;
        };
        if !valid_ref(&r) || !code_ok(product) {
            return;
        }
        self.data = Dict(vec![(product.to_string(), Py::Dict(Dict(vec![("1".into(), r)])))]);
        if self.write().is_err() {
            self.warning = "부품 정의 파일을 쓸 수 없습니다".into();
        }
    }

    fn write(&mut self) -> std::io::Result<()> {
        if self.broken {
            let bad = self.path.with_file_name(format!("{}.bad-{}", self.path.file_name().unwrap_or_default().to_string_lossy(), (self.wall)().bad_stamp()));
            let _ = std::fs::rename(&self.path, bad);
        }
        write_atomic(&self.path, dump_refs(&self.data).as_bytes(), false)?;
        (self.mtime, self.broken, self.warning) = (mtime_ns(&self.path), false, String::new());
        Ok(())
    }

    fn load(&mut self) {
        let m = mtime_ns(&self.path);
        if m == self.mtime {
            return;
        }
        self.mtime = m;
        let raw = match m {
            None => Ok(Py::Dict(Dict::new())),
            Some(_) => std::fs::read(&self.path).map_err(|e| e.to_string()).and_then(|b| loads_utf8(&b)),
        };
        match raw {
            Ok(Py::Dict(d)) => (self.data, self.broken, self.warning) = (d, false, String::new()),
            _ => (self.data, self.broken, self.warning) = (Dict::new(), true, UNREADABLE.into()),
        }
    }

    fn put(&mut self, product: &str, faces: Dict) -> std::io::Result<()> {
        let new = put(&self.data, product, faces);
        let old = std::mem::replace(&mut self.data, new);
        self.write().inspect_err(|_| self.data = old)
    }

    pub fn data(&mut self) -> &Dict {
        self.load();
        &self.data
    }

    pub fn get(&mut self, product: &str, face: &Py) -> Option<Py> {
        get(self.data(), product, face)
    }

    pub fn plan(&mut self, product: &str, face: &Py) -> (Option<Py>, Option<i64>) {
        plan(self.data(), product, face)
    }

    pub fn face(&mut self, product: &str, face: &Py) -> Option<FaceDef> {
        face_def(entry(self.data(), product, face))
    }

    pub fn counts(&mut self, product: &str) -> Dict {
        counts(self.data(), product)
    }

    pub fn photo_name(&self, product: &str, face: &Py) -> Option<String> {
        photo_name(product, face)
    }

    pub fn listing(&mut self, product: &str, n: &Py, circles: bool) -> Vec<Py> {
        self.load();
        listing(&self.data, &self.dir, product, n, circles, |p| {
            std::fs::symlink_metadata(p).ok().filter(|m| m.is_file()).map(|_| mtime_ns(p).map_or(0, |ns| ns.div_euclid(1_000_000) as i64))
        })
    }

    pub fn photo(&mut self, product: &str, face: &Py) -> Option<Vec<u8>> {
        self.load();
        let f = photo_path(&self.dir, product, face, entry(&self.data, product, face))?;
        std::fs::symlink_metadata(&f).ok().filter(|m| m.is_file()).and_then(|_| std::fs::read(&f).ok())
    }

    pub fn set(&mut self, product: &str, face: &Py, r: &Py, photo: Option<&[u8]>) -> Result<(), Error> {
        let e = new_entry(product, face, r, photo.is_some())?;
        let name = photo_name(product, face).ok_or_else(|| Error::Value("부품 정의 값이 잘못됐습니다".into()))?;
        let tmp = self.dir.join(format!("{name}.tmp"));
        self.load();
        let old = entry(&self.data, product, face).clone();
        let first = (|| {
            if let Some(jpg) = photo {
                std::fs::create_dir_all(&self.dir)?;
                std::fs::write(&tmp, jpg)?;
            }
            let faces = with_face(&self.data, product, face, Py::Dict(e));
            self.put(product, faces)
        })();
        if let Err(ex) = first {
            if photo.is_some() {
                let _ = unlink(&tmp, true);
            }
            return Err(Error::Io(ex));
        }
        if photo.is_some()
            && let Err(ex) = std::fs::rename(&tmp, self.dir.join(&name))
        {
            let _ = unlink(&tmp, true);
            let back = Dict(with_face(&self.data, product, face, old).0.into_iter().filter(|(_, v)| !v.is_null()).collect());
            let _ = self.put(product, back);
            return Err(Error::Io(ex));
        }
        Ok(())
    }

    pub fn set_count(&mut self, product: &str, face: &Py, count: &Py, now: DateTime) -> Result<Option<FaceDef>, Error> {
        self.load();
        let e = count_entry(&self.data, product, face, count, now)?;
        let faces = with_face(&self.data, product, face, Py::Dict(e.clone()));
        self.put(product, faces).map_err(Error::Io)?;
        Ok(face_def(&Py::Dict(e)))
    }

    pub fn set_points(&mut self, product: &str, face: &Py, points: &Py, count: &Py, now: DateTime) -> Result<Option<FaceDef>, Error> {
        if photo_name(product, face).is_none() || count_no(count).is_none() || clean_points(points).is_err() {
            return Err(Error::Value("부품 정의 값이 잘못됐습니다".into()));
        }
        self.load();
        let e = points_entry(&self.data, product, face, points, count, now)?;
        let faces = with_face(&self.data, product, face, Py::Dict(e.clone()));
        self.put(product, faces).map_err(Error::Io)?;
        Ok(face_def(&Py::Dict(e)))
    }

    pub fn remove_product(&mut self, product: &str) -> Result<(usize, usize), Error> {
        self.load();
        let faces = faces_of(&self.data, product).keys().filter(|k| face_key(k)).count();
        if self.data.contains(product) {
            self.put(product, Dict::new()).map_err(Error::Io)?;
        }
        let mut files = 0;
        let mut failed = None;
        for k in 1..=FACES_MAX {
            let Some(name) = photo_name(product, &Py::from(k)) else { continue };
            let f = self.dir.join(&name);
            let _ = unlink(&self.dir.join(format!("{name}.tmp")), true);
            let there = std::fs::symlink_metadata(&f).is_ok_and(|m| m.file_type().is_symlink() || m.is_file());
            match unlink(&f, false) {
                Ok(()) => files += there as usize,
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        match failed {
            Some(e) => Err(Error::PhotoLeft(e)),
            None => Ok((faces, files)),
        }
    }

    pub fn clear(&mut self, product: &str, face: &Py) -> Result<bool, Error> {
        self.load();
        let key = py_str(face);
        if !faces_of(&self.data, product).contains(&key) {
            return Ok(false);
        }
        let faces = Dict(faces_of(&self.data, product).0.iter().filter(|(k, _)| *k != key).cloned().collect());
        self.put(product, faces).map_err(Error::Io)?;
        if let Some(name) = photo_name(product, face) {
            unlink(&self.dir.join(name), false).map_err(Error::PhotoLeft)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pydict;
    use crate::store::pyjson::loads;

    fn pts(n: usize) -> Py {
        Py::List((0..n).map(|i| Py::List(vec![Py::Float(0.1 * (i + 1) as f64), Py::Float(0.5), Py::Float(0.02)])).collect())
    }

    fn r(n: usize) -> Py {
        Py::Dict(pydict![("created", "2024-09-21T10:20:30"), ("size", Py::List(vec![Py::Int(1920), Py::Int(1080)])), ("model", "m.rknn"), ("points", pts(n))])
    }

    #[test]
    fn valid_ref_shapes() {
        assert!(valid_ref(&r(2)));
        assert!(valid_ref(&loads(r#"{"points": [[0.1, 0.2, 0.3, "extra"]], "size": null}"#).unwrap()));
        assert!(valid_ref(&loads(r#"{"points": [[0, 1, 2]], "size": 0}"#).unwrap()));
        for bad in [r#"{"points": []}"#, r#"{"points": [[0.1, 0.2]]}"#, r#"{"points": [[0.1, true, 0.2]]}"#, r#"{"points": [[0.1, NaN, 0.2]]}"#, r#"{"points": [[1, 2, 3]], "size": [1]}"#,
            r#"{"points": [[1, 2, 3]], "size": [1, "2"]}"#, r#"{"size": [1, 2]}"#, r#"[1]"#, r#"{"points": "abc"}"#, r#"{"points": [[1, 2, 3]], "size": "x"}"#] {
            assert!(!valid_ref(&loads(bad).unwrap()), "{bad}");
        }
    }

    #[test]
    fn face_def_count_and_points() {
        assert_eq!(face_def(&r(4)), Some(FaceDef { count: 4, points: 4, use_points: true }));
        assert_eq!(face_def(&loads(r#"{"count": 8}"#).unwrap()), Some(FaceDef { count: 8, points: 0, use_points: false }));
        assert_eq!(face_def(&loads(r#"{"count": 0}"#).unwrap()), Some(FaceDef { count: 0, points: 0, use_points: false }));
        let mut d = r(4).as_dict().unwrap().clone();
        d.set("count", 3i64.into());
        assert_eq!(face_def(&Py::Dict(d.clone())), Some(FaceDef { count: 3, points: 4, use_points: false }));
        d.set("count", "3".into());
        assert_eq!(face_def(&Py::Dict(d)), Some(FaceDef { count: 4, points: 4, use_points: true }));
        assert_eq!(face_def(&loads(r#"{"count": 100}"#).unwrap()), None);
        assert_eq!(face_def(&Py::Null), None);
        assert_eq!(face_def(&loads("{}").unwrap()), None);
    }

    #[test]
    fn clean_points_bounds() {
        assert_eq!(clean_points(&loads("[[0, 1, 0.5], [0.5, 0.5, 1e-9]]").unwrap()), Ok(vec![[0.0, 1.0, 0.5], [0.5, 0.5, 1e-9]]));
        assert_eq!(clean_points(&loads("[]").unwrap()), Ok(vec![]));
        assert_eq!(clean_points(&Py::from("x")), Err("나사 자리는 목록으로 보내세요".into()));
        assert_eq!(clean_points(&Py::List(vec![Py::List(vec![Py::Float(0.5); 3]); 100])), Err("나사 자리는 99곳까지입니다".into()));
        assert!(clean_points(&Py::List(vec![Py::List(vec![Py::Float(0.5), Py::Float(0.5), Py::Float(0.25)]); 99])).is_ok());
        let msg2 = "나사 자리 값이 잘못됐습니다(2번째. 가운데는 사진 안, 반지름은 사진 너비의 절반까지)";
        for bad in ["[[0.5, 0.5, 0]]", "[[0.5, 0.5, 0.51]]", "[[-0.1, 0.5, 0.1]]", "[[0.5, 1.01, 0.1]]", "[[0.5, 0.5]]", "[[0.5, 0.5, 0.1, 1]]", "[[true, 0.5, 0.1]]", "[[\"0.5\", 0.5, 0.1]]", "[[NaN, 0.5, 0.1]]", "[5]"] {
            let v = loads(&format!("[[0.5, 0.5, 0.1], {}]", &bad[1..bad.len() - 1])).unwrap();
            assert_eq!(clean_points(&v), Err(msg2.into()), "{bad}");
        }
    }

    #[test]
    fn face_size_and_key() {
        assert_eq!(face_size(&r(1)), Some(vec![Py::Int(1920), Py::Int(1080)]));
        for bad in [r#"{"size": [0, 1]}"#, r#"{"size": [1]}"#, r#"{"size": [true, 1]}"#, r#"{"size": [1, Infinity]}"#, r#"{}"#, r#"[1, 2]"#] {
            assert_eq!(face_size(&loads(bad).unwrap()), None, "{bad}");
        }
        assert!(face_key("1") && face_key("6") && face_key("03"));
        for bad in ["0", "7", "", "²", "١", "-1", "1 ", "99999999999999999999999"] {
            assert!(!face_key(bad), "{bad}");
        }
    }

    #[test]
    fn counts_and_odd_face_keys() {
        let data = loads(r#"{"PART-01": {"²": {"count": 2}, "3": {"count": 6}, "03": {"count": 1}, "": {"count": 1}, "2": "x"}, "B": [1]}"#).unwrap();
        let d = data.as_dict().unwrap();
        assert_eq!(counts(d, "PART-01"), pydict![("03", 1i64), ("3", 6i64)]);
        assert_eq!(counts(d, "B"), Dict::new());
        assert_eq!(counts(d, "없음"), Dict::new());
    }

    #[test]
    fn get_and_plan_use_points_only_when_counts_match() {
        let mut faces = Dict::new();
        faces.set("1", r(4));
        faces.set("2", Py::Dict(r(4).as_dict().unwrap().clone().with("count", 3i64.into())));
        faces.set("3", loads(r#"{"count": 5}"#).unwrap());
        let data = put(&Dict::new(), "A", faces);
        assert_eq!(get(&data, "A", &Py::Int(1)), Some(r(4)));
        assert_eq!(get(&data, "A", &Py::from("1")), Some(r(4)));
        assert_eq!(plan(&data, "A", &Py::Int(2)), (None, Some(3)));
        assert_eq!(plan(&data, "A", &Py::Int(3)), (None, Some(5)));
        assert_eq!(plan(&data, "A", &Py::Int(4)), (None, None));
    }

    #[test]
    fn put_moves_product_to_the_end_and_drops_empty() {
        let data = loads(r#"{"A": {"1": {"count": 1}}, "B": {"1": {"count": 2}}}"#).unwrap().as_dict().unwrap().clone();
        assert_eq!(put(&data, "A", pydict![("2", Py::Dict(pydict![("count", 3i64)]))]).keys().collect::<Vec<_>>(), ["B", "A"]);
        assert_eq!(put(&data, "A", Dict::new()).keys().collect::<Vec<_>>(), ["B"]);
    }

    #[test]
    fn new_entry_rules() {
        let e = new_entry("PART-01", &Py::Int(1), &r(2).as_dict().unwrap().clone().with("photo", "../x.jpg".into()).into(), true).unwrap();
        assert_eq!(e.keys().collect::<Vec<_>>(), ["created", "size", "model", "points", "count", "photo"]);
        assert_eq!((e.at("count"), e.at("photo")), (&Py::Int(2), &Py::from("PART-01_f1.jpg")));
        assert!(new_entry("PART-01", &Py::Int(1), &loads(r#"{"points": [], "count": 0}"#).unwrap(), false).unwrap().get("points").is_none());
        for bad in [r#"{"points": []}"#, r#"{"points": null, "count": -1}"#, r#"{"points": [[0.1, 0.2]], "count": 1}"#, r#"{"points": [[0.1, 0.2, 0.3]], "count": 100}"#, "[1]"] {
            assert!(matches!(new_entry("PART-01", &Py::Int(1), &loads(bad).unwrap(), false), Err(Error::Value(_))), "{bad}");
        }
        assert!(new_entry("bad_code", &Py::Int(1), &r(1), false).is_err() && new_entry("A", &Py::Int(7), &r(1), false).is_err() && new_entry("A", &Py::from("1"), &r(1), false).is_err());
        let many = Py::Dict(pydict![("points", pts(120))]);
        assert_eq!(new_entry("A", &Py::Int(1), &many, false).unwrap().at("count"), &Py::Int(120));
    }

    #[test]
    fn count_and_points_entries() {
        let now = DateTime::new(2024, 10, 1, 9, 0, 0, 0).unwrap();
        let data = put(&Dict::new(), "A", pydict![("1", r(2).as_dict().unwrap().clone().with("photo", "A_f1.jpg".into()))]);
        let e = count_entry(&data, "A", &Py::Int(1), &Py::Int(5), now).unwrap();
        assert_eq!((e.at("count"), e.at("created"), e.at("photo")), (&Py::Int(5), &Py::from("2024-09-21T10:20:30"), &Py::from("A_f1.jpg")));
        assert_eq!(count_entry(&data, "A", &Py::Int(2), &Py::Int(5), now).unwrap(), pydict![("created", "2024-10-01T09:00:00"), ("count", 5i64)]);
        assert!(count_entry(&data, "A", &Py::Int(2), &Py::Int(100), now).is_err());
        let p = loads("[[0.5, 0.5, 0.1]]").unwrap();
        let e = points_entry(&data, "A", &Py::Int(1), &p, &Py::Int(1), now).unwrap();
        assert_eq!(e.keys().collect::<Vec<_>>(), ["created", "size", "model", "photo", "count", "points"]);
        assert_eq!(e.at("created"), &Py::from("2024-10-01T09:00:00"));
        assert!(matches!(points_entry(&data, "A", &Py::Int(2), &p, &Py::Int(1), now), Err(Error::NoSize(_))));
        assert_eq!(points_entry(&data, "A", &Py::Int(2), &Py::List(vec![]), &Py::Int(3), now).unwrap(), pydict![("created", "2024-10-01T09:00:00"), ("count", 3i64)]);
        assert!(matches!(points_entry(&data, "A", &Py::Int(1), &loads("[[2, 0.5, 0.1]]").unwrap(), &Py::Int(1), now), Err(Error::Value(_))));
    }

    #[test]
    fn listing_shape() {
        let data = put(&Dict::new(), "A", pydict![("1", r(2).as_dict().unwrap().clone().with("photo", "A_f1.jpg".into())), ("3", loads(r#"{"count": 6, "size": [1, 2, 3], "model": 7}"#).unwrap())]);
        let dir = Path::new("/없음/faces");
        let got = listing(&data, dir, "A", &Py::Int(3), true, |p| (p == dir.join("A_f1.jpg")).then_some(123));
        assert_eq!(got.len(), 3);
        let f1 = got[0].as_dict().unwrap();
        assert_eq!(f1.keys().collect::<Vec<_>>(), ["face", "count", "points", "use_points", "photo", "photo_v", "size", "model", "created", "circles"]);
        assert_eq!((f1.at("photo"), f1.at("photo_v"), f1.at("circles").as_list().unwrap().len()), (&Py::Bool(true), &Py::Int(123), 2));
        assert!(got[1].is_null());
        let f3 = got[2].as_dict().unwrap();
        assert_eq!((f3.at("photo"), f3.at("size"), f3.at("model"), f3.at("created"), f3.at("circles")), (&Py::Bool(false), &Py::Null, &Py::from("7"), &Py::Null, &Py::List(vec![])));
        assert_eq!(listing(&data, dir, "A", &Py::Int(9), false, |_| None).len(), 6);
    }
}
