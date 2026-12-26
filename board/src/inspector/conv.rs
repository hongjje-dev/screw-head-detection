//! 자료형 사이의 변환.
//! 설정 JSON 과 기록 값(Py)을 서로 바꾸고, 면 정의를 검사용 자리(Reference)로 바꾼다.

use screw_rs::face::FaceDef;
use screw_rs::inspect::{PyNum, Reference};
use screw_rs::settings::Json;
use screw_rs::store::{Dict, Py, loads};
use serde::Serialize;

pub fn py_from_json(j: &Json) -> Py {
    match j {
        Json::Null => Py::Null,
        Json::Bool(b) => Py::Bool(*b),
        Json::Int(s) => s.parse::<i128>().map_or_else(|_| Py::BigInt(s.clone()), Py::Int),
        Json::Float(f) => Py::Float(*f),
        Json::Str(s) => Py::Str(s.clone()),
        Json::List(v) => Py::List(v.iter().map(py_from_json).collect()),
        Json::Dict(kv) => Py::Dict(Dict(kv.iter().map(|(k, v)| (k.clone(), py_from_json(v))).collect())),
    }
}

pub fn json_from_py(p: &Py) -> Json {
    match p {
        Py::Null => Json::Null,
        Py::Bool(b) => Json::Bool(*b),
        Py::Int(i) => Json::Int(i.to_string()),
        Py::BigInt(s) => Json::Int(s.clone()),
        Py::Float(f) => Json::Float(*f),
        Py::Str(s) => Json::Str(s.clone()),
        Py::List(v) => Json::List(v.iter().map(json_from_py).collect()),
        Py::Dict(d) => Json::Dict(d.iter().map(|(k, v)| (k.to_string(), json_from_py(v))).collect()),
    }
}

pub fn py_of<T: Serialize>(v: &T) -> Py {
    serde_json::to_string(v).ok().and_then(|t| loads(&t).ok()).unwrap_or(Py::Null)
}

fn py_num(v: &Py) -> Option<PyNum> {
    match v {
        Py::Int(i) => Some(PyNum::Int(*i)),
        Py::Float(f) if f.is_finite() => Some(PyNum::Float(*f)),
        Py::BigInt(_) | Py::Float(_) => v.finite_num().map(PyNum::Float),
        _ => None,
    }
}

pub fn reference_of(r: &Py) -> Option<Reference> {
    let d = r.as_dict()?;
    let points = d
        .at("points")
        .as_list()?
        .iter()
        .map(|p| {
            let p = p.as_list()?;
            let f = |i: usize| p.get(i).and_then(Py::finite_num);
            Some([f(0)?, f(1)?, f(2)?])
        })
        .collect::<Option<Vec<_>>>()?;
    let size = match d.at("size") {
        s if !s.truthy() => None,
        Py::List(s) if s.len() == 2 => Some([py_num(&s[0])?, py_num(&s[1])?]),
        _ => return None,
    };
    Some(Reference { points, size, moved: d.at("moved").truthy() })
}

pub fn face_defs(listing: &[Py]) -> Vec<Option<FaceDef>> {
    listing
        .iter()
        .map(|e| {
            let d = e.as_dict()?;
            let face = u32::try_from(d.at("face").as_int()?).ok()?;
            let size = d.at("size").as_list().and_then(|s| s.iter().map(Py::finite_num).collect::<Option<Vec<f64>>>());
            Some(FaceDef { face, photo: d.at("photo").truthy(), photo_v: d.at("photo_v").as_int().and_then(|v| i64::try_from(v).ok()).unwrap_or(0), size })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use screw_rs::pydict;
    use screw_rs::store::dumps;

    #[test]
    fn json_round_trip_keeps_order_and_number_kinds() {
        let j = Json::Dict(vec![("b".into(), Json::Int("3".into())), ("a".into(), Json::Float(3.0)), ("big".into(), Json::Int("123456789012345678901234567890123456789012".into()))]);
        let p = py_from_json(&j);
        assert_eq!(dumps(&p), r#"{"b": 3, "a": 3.0, "big": 123456789012345678901234567890123456789012}"#);
        assert_eq!(json_from_py(&p), j);
    }

    #[test]
    fn py_of_keeps_struct_field_order_and_float_kind() {
        #[derive(Serialize)]
        struct S {
            z: i64,
            a: f64,
            m: Option<i64>,
        }
        assert_eq!(dumps(&py_of(&S { z: 1, a: 17.0, m: None })), r#"{"z": 1, "a": 17.0, "m": null}"#);
        assert_eq!(py_of(&f64::NAN), Py::Null, "serde 는 NaN 을 null 로 적는다");
    }

    #[test]
    fn reference_reads_first_three_and_size_kinds() {
        let r = Py::Dict(pydict![
            ("points", Py::List(vec![Py::List(vec![Py::Float(0.5), Py::Int(0), Py::Float(0.01), Py::from("x")])])),
            ("size", Py::List(vec![Py::Int(1280), Py::Float(800.0)])),
            ("moved", Py::Int(1))
        ]);
        let got = reference_of(&r).unwrap();
        assert_eq!(got.points, vec![[0.5, 0.0, 0.01]]);
        assert_eq!(got.size, Some([PyNum::Int(1280), PyNum::Float(800.0)]));
        assert!(got.moved);
        let r2 = Py::Dict(pydict![("points", Py::List(vec![])), ("size", Py::List(vec![]))]);
        assert_eq!(reference_of(&r2).unwrap().size, None);
        assert!(reference_of(&Py::Dict(pydict![("points", Py::List(vec![Py::List(vec![Py::from("a"), Py::Int(1), Py::Int(1)])]))])).is_none());
        assert!(reference_of(&Py::Dict(pydict![("points", Py::List(vec![])), ("size", Py::List(vec![Py::Int(1)]))])).is_none());
        assert!(reference_of(&Py::Null).is_none());
    }

    #[test]
    fn face_defs_skip_empty_faces() {
        let listing = vec![
            Py::Dict(pydict![("face", 1i64), ("photo", true), ("photo_v", 17i64), ("size", Py::List(vec![Py::Int(5712), Py::Int(4284)]))]),
            Py::Null,
            Py::Dict(pydict![("face", 3i64), ("photo", false), ("photo_v", 0i64), ("size", Py::Null)]),
        ];
        let got = face_defs(&listing);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], Some(FaceDef { face: 1, photo: true, photo_v: 17, size: Some(vec![5712.0, 4284.0]) }));
        assert_eq!(got[1], None);
        assert_eq!(got[2], Some(FaceDef { face: 3, photo: false, photo_v: 0, size: None }));
    }
}
