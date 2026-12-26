//! 면마다 90, 180, 270도 돌려 찍은 사진의 목록 파일.
//! 사진마다 각도, 놓임 변환, 파일 이름, 만든 때를 담는다.
//! 읽어서 검사하고, 바탕이 된 면 사진이 바뀐 것은 쓰지 않는다.

use super::calc::{FACES_MAX, code_ok, face_no};
use super::pyjson::{Dict, Py, py_eq, py_str};
use super::refs::{entry, faces_of, photo_path, put};
use std::path::{Path, PathBuf};

pub const TURNED_KEY: &str = "turned";
pub const TURNS: [i64; 3] = [90, 180, 270];

#[derive(Clone, Debug, PartialEq)]
pub struct TurnedEntry {
    pub turn: u32,
    pub place: [[f64; 3]; 2],
    pub photo: String,
    pub created: String,
    pub base_created: String,
}

impl TurnedEntry {
    pub fn to_py(&self) -> Py {
        let row = |r: &[f64; 3]| Py::List(r.iter().map(|v| Py::Float(*v)).collect());
        Py::Dict(Dict(vec![
            ("turn".into(), Py::Int(i128::from(self.turn))),
            ("place".into(), Py::List(vec![row(&self.place[0]), row(&self.place[1])])),
            ("photo".into(), self.photo.as_str().into()),
            ("created".into(), self.created.as_str().into()),
            ("base_created".into(), self.base_created.as_str().into()),
        ]))
    }
}

pub fn turned_name(product: &str, face: &Py, turn: i64) -> Option<String> {
    let f = face_no(face, FACES_MAX)?;
    (code_ok(product) && TURNS.contains(&turn)).then(|| format!("{product}_f{f}_t{turn:03}.jpg"))
}

fn parse_one(v: &Py, product: &str, face: &Py) -> Option<TurnedEntry> {
    let d = v.as_dict()?;
    let turn = match d.at("turn") {
        Py::Int(t) => i64::try_from(*t).ok()?,
        _ => return None,
    };
    let name = turned_name(product, face, turn)?;
    if !py_eq(d.at("photo"), &Py::from(name.as_str())) {
        return None;
    }
    let rows = d.at("place").as_list()?;
    if rows.len() != 2 {
        return None;
    }
    let mut place = [[0.0; 3]; 2];
    for (i, r) in rows.iter().enumerate() {
        let r = r.as_list()?;
        if r.len() != 3 {
            return None;
        }
        for (j, x) in r.iter().enumerate() {
            place[i][j] = x.finite_num()?;
        }
    }
    let det = place[0][0] * place[1][1] - place[0][1] * place[1][0];
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let created = d.at("created").as_str()?.to_string();
    let base_created = d.at("base_created").as_str()?.to_string();
    Some(TurnedEntry { turn: turn as u32, place, photo: name, created, base_created })
}

pub fn entries(e: &Py, product: &str, face: &Py) -> Vec<TurnedEntry> {
    let mut out: Vec<TurnedEntry> = vec![];
    for v in e.at(TURNED_KEY).as_list().unwrap_or(&[]) {
        if let Some(t) = parse_one(v, product, face)
            && !out.iter().any(|o| o.turn == t.turn)
        {
            out.push(t);
        }
    }
    out
}

pub fn stale(t: &TurnedEntry, e: &Py) -> bool {
    e.at("created").as_str() != Some(t.base_created.as_str())
}

pub fn usable(data: &Dict, product: &str, face: &Py) -> Vec<TurnedEntry> {
    let e = entry(data, product, face);
    if photo_path(Path::new(""), product, face, e).is_none() {
        return vec![];
    }
    entries(e, product, face).into_iter().filter(|t| !stale(t, e)).collect()
}

pub fn usable_paths(data: &Dict, dir: &Path, product: &str, n: i64) -> Vec<(u32, TurnedEntry, PathBuf)> {
    (1..=n.clamp(0, FACES_MAX))
        .flat_map(|k| usable(data, product, &Py::from(k)).into_iter().map(move |t| (k as u32, t)))
        .map(|(k, t)| {
            let p = dir.join(&t.photo);
            (k, t, p)
        })
        .collect()
}

pub fn with_turned(data: &Dict, product: &str, face: &Py, list: &[TurnedEntry]) -> Option<Dict> {
    let mut e = entry(data, product, face).as_dict()?.clone();
    if list.is_empty() {
        e.remove(TURNED_KEY);
    } else {
        e.set(TURNED_KEY, Py::List(list.iter().map(TurnedEntry::to_py).collect()));
    }
    let faces = faces_of(data, product).clone().with(&py_str(face), Py::Dict(e));
    let mut out = data.clone();
    if out.contains(product) {
        out.set(product, Py::Dict(faces));
        Some(out)
    } else {
        Some(put(data, product, faces))
    }
}

#[cfg(test)]
mod tests {
    use super::super::pyjson::loads;
    use super::super::refs::{dump_refs, new_entry};
    use super::*;

    const FILE: &str = r#"{
 "PART-01": {
  "1": {"created": "2026-01-02T03:05:06", "size": [1024, 768], "points": [[0.2, 0.3, 0.02]], "count": 1, "photo": "PART-01_f1.jpg"},
  "3": {"created": "2026-01-02T03:05:07", "size": [1024, 768], "points": [[0.15, 0.7, 0.03], [0.6, 0.72, 0.03]], "count": 2, "photo": "PART-01_f3.jpg"}
 },
 "OTHER": {"1": {"count": 3}}
}"#;

    fn data() -> Dict {
        loads(FILE).unwrap().as_dict().unwrap().clone()
    }

    fn t(turn: u32, base: &str) -> TurnedEntry {
        TurnedEntry {
            turn,
            place: [[-0.99, 0.05, 1310.5], [-0.05, -0.99, 790.25]],
            photo: format!("PART-01_f3_t{turn:03}.jpg"),
            created: "2026-01-02T15:00:00".into(),
            base_created: base.into(),
        }
    }

    const BASE: &str = "2026-01-02T03:05:07";

    #[test]
    fn names() {
        assert_eq!(turned_name("PART-01", &Py::from(3i64), 90).as_deref(), Some("PART-01_f3_t090.jpg"));
        assert_eq!(turned_name("PART-01", &Py::from(5i64), 270).as_deref(), Some("PART-01_f5_t270.jpg"));
        assert_eq!(turned_name("PART-01", &Py::from(3i64), 45), None);
        assert_eq!(turned_name("../x", &Py::from(3i64), 90), None);
        assert_eq!(turned_name("PART-01", &Py::from(7i64), 90), None);
    }

    #[test]
    fn old_files_without_the_key_load_as_today() {
        let d = data();
        assert!(usable(&d, "PART-01", &Py::from(3i64)).is_empty());
        assert!(usable_paths(&d, Path::new("/f"), "PART-01", 5).is_empty());
        assert_eq!(dump_refs(&loads(&dump_refs(&d)).unwrap().as_dict().unwrap().clone()), dump_refs(&d));
    }

    #[test]
    fn round_trip_keeps_the_entries_and_every_other_byte() {
        let d = data();
        let list = vec![t(90, BASE), t(180, BASE), t(270, BASE)];
        let d2 = with_turned(&d, "PART-01", &Py::from(3i64), &list).unwrap();
        assert_eq!(d2.keys().collect::<Vec<_>>(), vec!["PART-01", "OTHER"]);
        let mut back = d2.clone();
        let mut e2 = entry(&back, "PART-01", &Py::from(3i64)).as_dict().unwrap().clone();
        e2.remove(TURNED_KEY);
        back = with_turned(&back, "PART-01", &Py::from(3i64), &[]).unwrap();
        assert_eq!(dump_refs(&back), dump_refs(&d), "칸을 빼면 처음과 같은 바이트");
        assert_eq!(entry(&back, "PART-01", &Py::from(3i64)).as_dict(), Some(&e2));
        let text = dump_refs(&d2);
        let d3 = loads(&text).unwrap().as_dict().unwrap().clone();
        assert_eq!(dump_refs(&d3), text);
        assert_eq!(usable(&d3, "PART-01", &Py::from(3i64)), list);
        let paths = usable_paths(&d3, Path::new("/opt/x/faces"), "PART-01", 5);
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[0].0, 3);
        assert_eq!(paths[0].2, Path::new("/opt/x/faces/PART-01_f3_t090.jpg"));
        assert!(with_turned(&d, "PART-01", &Py::from(4i64), &list).is_none(), "정의가 없는 면");
    }

    #[test]
    fn stale_entries_are_never_used() {
        let d = data();
        let d2 = with_turned(&d, "PART-01", &Py::from(3i64), &[t(90, BASE), t(180, "2026-01-01T00:00:00")]).unwrap();
        let u = usable(&d2, "PART-01", &Py::from(3i64));
        assert_eq!(u.iter().map(|x| x.turn).collect::<Vec<_>>(), vec![90], "등록 때의 0 도 정의와 다른 것은 뺀다");
        let mut e = entry(&d2, "PART-01", &Py::from(3i64)).as_dict().unwrap().clone();
        e.set("created", "2026-01-03T09:00:00".into());
        let d3 = Dict(vec![("PART-01".into(), Py::Dict(faces_of(&d2, "PART-01").clone().with("3", Py::Dict(e))))]);
        assert!(!entries(entry(&d3, "PART-01", &Py::from(3i64)), "PART-01", &Py::from(3i64)).is_empty());
        assert!(usable(&d3, "PART-01", &Py::from(3i64)).is_empty());
        let mut e = entry(&d2, "PART-01", &Py::from(3i64)).as_dict().unwrap().clone();
        e.remove("photo");
        let d4 = Dict(vec![("PART-01".into(), Py::Dict(faces_of(&d2, "PART-01").clone().with("3", Py::Dict(e))))]);
        assert!(usable(&d4, "PART-01", &Py::from(3i64)).is_empty());
    }

    #[test]
    fn registering_the_face_again_drops_a_copied_turned_key() {
        let d = with_turned(&data(), "PART-01", &Py::from(3i64), &[t(90, BASE)]).unwrap();
        let mut req = entry(&d, "PART-01", &Py::from(3i64)).as_dict().unwrap().clone();
        req.set("created", BASE.into());
        let e = new_entry("PART-01", &Py::from(3i64), &Py::Dict(req), true).unwrap();
        assert!(!e.contains(TURNED_KEY), "{e:?}");
        assert_eq!(e.at("photo"), &Py::from("PART-01_f3.jpg"));
    }

    #[test]
    fn bad_shapes_are_skipped() {
        let d = data();
        let raw = |v: &str| {
            let mut e = entry(&d, "PART-01", &Py::from(3i64)).as_dict().unwrap().clone();
            e.set(TURNED_KEY, loads(v).unwrap());
            entries(&Py::Dict(e), "PART-01", &Py::from(3i64))
        };
        let good = r#"{"turn": 90, "place": [[1, 0, 0], [0, 1, 0]], "photo": "PART-01_f3_t090.jpg", "created": "c", "base_created": "b"}"#;
        assert_eq!(raw(&format!("[{good}]")).len(), 1);
        assert_eq!(raw(&format!("[{good}, {good}]")).len(), 1, "같은 각도는 앞의 것");
        for bad in [
            r#""x""#,
            r#"[1]"#,
            r#"[{"turn": 45, "place": [[1, 0, 0], [0, 1, 0]], "photo": "PART-01_f3_t045.jpg", "created": "c", "base_created": "b"}]"#,
            r#"[{"turn": 90.0, "place": [[1, 0, 0], [0, 1, 0]], "photo": "PART-01_f3_t090.jpg", "created": "c", "base_created": "b"}]"#,
            r#"[{"turn": 90, "place": [[1, 0, 0], [0, 1, 0]], "photo": "../PART-01_f3_t090.jpg", "created": "c", "base_created": "b"}]"#,
            r#"[{"turn": 90, "place": [[1, 0, 0], [0, 1, 0]], "photo": "PART-01_f5_t090.jpg", "created": "c", "base_created": "b"}]"#,
            r#"[{"turn": 90, "place": [[0, 0, 0], [0, 0, 0]], "photo": "PART-01_f3_t090.jpg", "created": "c", "base_created": "b"}]"#,
            r#"[{"turn": 90, "place": [[1, 0], [0, 1]], "photo": "PART-01_f3_t090.jpg", "created": "c", "base_created": "b"}]"#,
            r#"[{"turn": 90, "place": [[1, 0, NaN], [0, 1, 0]], "photo": "PART-01_f3_t090.jpg", "created": "c", "base_created": "b"}]"#,
            r#"[{"turn": 90, "place": [[1, 0, 0], [0, 1, 0]], "photo": "PART-01_f3_t090.jpg", "created": "c"}]"#,
        ] {
            assert!(raw(bad).is_empty(), "{bad}");
        }
    }
}
