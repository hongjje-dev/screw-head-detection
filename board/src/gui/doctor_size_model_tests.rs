//! 크기 안내에서 보일 것을 고르는 규칙의 시험.

use super::*;
use crate::doctor::frame;
use crate::doctor::rules::{self, HeightIn};
use crate::doctor::scale;
use crate::gui::doctor_model::tests::{SCREWS, SPOTS, look_json};
use crate::gui::doctor_model::{self as model, seen_of};
use crate::store::{dumps, loads};

pub const BOX: [f64; 4] = [112.0, 84.0, 912.0, 684.0];
const T: f64 = crate::doctor::HEIGHT_FALLBACK_E;

pub fn py(s: &str) -> Py {
    loads(s).unwrap_or_else(|e| panic!("{e}\n{s}"))
}

pub fn own(ref_e: Option<f64>) -> (rules::HeightOut, scale::Fit) {
    let seen: Vec<Option<(f64, f64)>> = SCREWS.iter().map(|q| Some((q[0], q[1]))).collect();
    let fit = scale::fit(&SPOTS, &seen).expect("맞춤");
    (rules::height(&HeightIn { face: Some(3), sure: true, found: 5, expected: 5, e: Some(fit.e), ref_e }), fit)
}

pub fn with_size(json: &str, z: &size::Sized) -> String {
    format!("{}, \"size\": {}}}", &json[..json.len() - 1], dumps(&size::to_py(z)))
}

pub fn own_json(ref_e: Option<f64>) -> String {
    let (h, fit) = own(ref_e);
    with_size(&look_json(ref_e, None, true), &size::look(&BOX, &h.v, Some(&fit), h.target, Some(&SPOTS[..]), &[], 1024.0))
}

pub fn unsure_json(step: Option<&str>) -> String {
    let h = rules::height(&HeightIn { face: None, sure: false, found: 0, expected: 0, e: None, ref_e: None });
    assert!(step.is_none());
    let dets: Vec<[f64; 4]> = vec![];
    with_size(&look_json(None, None, false), &size::look(&BOX, &h.v, None, h.target, Some(&SPOTS[..]), &dets, 1024.0))
}

const STATE: &str = r#"{"settings": {"setup_check": "on", "size_guide": {"PART-01": [112, 84, 912, 684], "OTHER": [1, 2, 3, 4]}},
    "product": {"code": "PART-01", "name": "Part 01", "faces": 5},
    "definitions": [{"face": 1, "photo": true, "photo_v": 5, "size": [1024, 768]}, {"face": 2, "photo": true, "photo_v": 5, "size": [1024, 768]},
                    {"face": 3, "photo": true, "photo_v": 7, "size": [1024, 768]}, {"face": 4, "photo": false, "photo_v": 0, "size": null}]}"#;

pub fn put(st: &Py, path: &[&str], v: Option<Py>) -> Py {
    let Py::Dict(d) = st else { panic!("사전이 아니다") };
    let mut d = d.clone();
    match (path, v) {
        ([k], Some(v)) => d.set(k, v),
        ([k], None) => {
            d.remove(k);
        }
        ([k, rest @ ..], v) => {
            let inner = put(d.at(k), rest, v);
            d.set(k, inner);
        }
        ([], _) => panic!("빈 길"),
    }
    Py::Dict(d)
}

#[test]
fn size_guide_guide_of_reads_box_photo_and_size_from_the_state() {
    let st = py(STATE);
    let g = guide_of(&st).expect("켜짐");
    assert_eq!(g, Guide { bx: BOX, photo: "/api/define/photo?product=PART-01&face=3&v=7".into(), size: Some((1024.0, 768.0)) });
    assert_eq!(g.photo, view::photo_url(Some(&Py::from("PART-01")), 3, &py(r#"{"photo": true, "photo_v": 7}"#)));
    assert!(guide_of(&put(&st, &["settings", "setup_check"], Some(Py::from("reference")))).is_some());
    for off in [
        put(&st, &["settings", "size_guide"], None),
        put(&st, &["settings", "setup_check"], None),
        put(&st, &["settings", "setup_check"], Some(Py::from("old"))),
        put(&st, &["product", "code"], Some(Py::from("PART-02"))),
        put(&st, &["product", "code"], Some(Py::from(""))),
        put(&st, &["product"], None),
        put(&st, &["settings"], None),
        put(&st, &["settings", "size_guide"], Some(Py::from("x"))),
        put(&st, &["settings", "size_guide"], Some(py(r#"{"PART-01": [1, 2, 3]}"#))),
        put(&st, &["settings", "size_guide"], Some(py(r#"{"PART-01": [912, 84, 112, 684]}"#))),
        put(&st, &["settings", "size_guide"], Some(py(r#"{"OTHER": [112, 84, 912, 684]}"#))),
        put(&st, &["settings", "size_guide"], Some(py(r#"[112, 84, 912, 684]"#))),
        Py::Null,
    ] {
        assert_eq!(guide_of(&off), None, "{}", dumps(&off));
    }
    for (defs, size) in [(Some(py("[]")), None), (None, None), (Some(py(r#"[null, null, {"face": 3, "photo": false, "photo_v": 0, "size": [1024, 768]}]"#)), Some((1024.0, 768.0))), (Some(py(r#"[null, null, null]"#)), None)] {
        let g = guide_of(&put(&st, &["definitions"], defs)).expect("켜짐");
        assert_eq!((g.bx, g.photo.as_str(), g.size), (BOX, "", size));
    }
    for (size, want) in [("[1600, 1200]", Some((1600.0, 1200.0))), ("null", None), ("[0, 768]", None), ("[1024]", None), (r#"["a", 768]"#, None), ("[1024, 768, 3]", None)] {
        let defs = py(&format!(r#"[null, null, {{"face": 3, "photo": true, "photo_v": 9, "size": {size}}}]"#));
        let g = guide_of(&put(&st, &["definitions"], Some(defs))).expect("켜짐");
        assert_eq!((g.photo.as_str(), g.size), ("/api/define/photo?product=PART-01&face=3&v=9", want), "{size}");
    }
    let scene = py(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/gui_doctor/height/state.json")).unwrap());
    assert_eq!(guide_of(&scene), None);
    let on = put(&scene, &["settings", "size_guide"], Some(py(r#"{"PART-01": [112, 84, 912, 684]}"#)));
    assert_eq!(guide_of(&on), Some(Guide { bx: BOX, photo: "/api/define/photo?product=PART-01&face=3&v=1".into(), size: Some((1024.0, 768.0)) }));
}

#[test]
fn size_guide_size_of_reads_the_reply_piece() {
    let (h, fit) = own(None);
    let z = size::look(&BOX, &h.v, Some(&fit), h.target, Some(&SPOTS[..]), &[], 1024.0);
    let got = size_of(&size::to_py(&z)).expect("size");
    assert_eq!((got.v.clone(), got.e, got.wide, got.percent, got.target), (h.v.clone(), Some(fit.e), false, Some(100), Some(T)));
    let near = |a: &Quad, b: &Quad| a.iter().zip(b).all(|(p, q)| (p[0] - q[0]).abs() <= 0.005 + 1e-9 && (p[1] - q[1]).abs() <= 0.005 + 1e-9);
    assert!(near(&got.live.unwrap(), &frame::carried(&BOX, &fit.t)) && near(&got.goal.unwrap(), &frame::target(&BOX, &fit.t, fit.e, T)));
    assert_eq!(size_of(&py(&dumps(&size::to_py(&z)))), Some(got));
    for v in ["null", "[]", "3", r#""x""#, "true"] {
        assert_eq!(size_of(&py(v)), None, "{v}");
    }
    assert_eq!(size_of(&py("{}")), Some(SizeSeen { v: Verdict::default(), e: None, wide: false, percent: None, target: None, live: None, goal: None }));
    let w = size_of(&py(r#"{"light": "red", "reason": "low", "num": 0.89, "e": 0.89, "by": "wide", "percent": 91, "target": 0.98, "live": [[1, 2], [3, 2], [3, 4], [1, 4]], "goal": [[0, 1], [4, 1], [4, 5], [0, 5]]}"#)).unwrap();
    assert_eq!((w.v.clone(), w.wide, w.percent), (Verdict::of(Light::Red, "low", Some(0.89)), true, Some(91)));
    assert_eq!((w.live, w.goal), (Some([[1.0, 2.0], [3.0, 2.0], [3.0, 4.0], [1.0, 4.0]]), Some([[0.0, 1.0], [4.0, 1.0], [4.0, 5.0], [0.0, 5.0]])));
    for bad in [r#"[[1, 2], [3, 2], [3, 4]]"#, r#"[[1, 2], [3, 2], [3, 4], [1, "a"]]"#, r#"[[1, 2], [3, 2], [3, 4], [null, 4]]"#, r#"[[1, 2], [3, 2], [3, 4], [1, 4, 5]]"#, r#"[1, 2, 3, 4]"#, "null", r#""x""#] {
        let s = size_of(&py(&format!(r#"{{"light": "green", "live": {bad}, "goal": {bad}, "percent": 99.5, "by": "own"}}"#))).unwrap();
        assert_eq!((s.live, s.goal, s.percent, s.wide, s.v.light), (None, None, None, false, Light::Green), "{bad}");
    }
}

#[test]
fn size_guide_seen_of_without_the_piece_is_as_before() {
    for (ref_e, sure) in [(None, true), (Some(1.06), true), (None, false)] {
        let plain = look_json(ref_e, None, sure);
        let a = seen_of(&py(&plain));
        assert_eq!(a.size, None);
        let sized = if sure { own_json(ref_e) } else { unsure_json(None) };
        let b = seen_of(&py(&sized));
        assert!(b.size.is_some());
        assert_eq!(model::Seen { size: None, ..b.clone() }, a, "나머지 칸은 같다");
        assert_eq!((a.w, a.h, a.targets.len(), a.height.light), (1024.0, 768.0, 5, b.height.light));
    }
}

#[test]
fn size_guide_name_is_size_only_for_step_two_when_on() {
    use crate::doctor::STEPS;
    assert_eq!(STEPS.map(|s| name(s, true)), ["자동 점검", "크기", "초점", "밝기", "빛 반사", "시험 검사"]);
    assert_eq!(STEPS.map(|s| name(s, false)), ["자동 점검", "높이", "초점", "밝기", "빛 반사", "시험 검사"]);
    assert_eq!(STEPS.map(|s| name(s, false)), STEPS.map(|s| s.name()));
}
