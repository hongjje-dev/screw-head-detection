//! 크기 단계의 판정.
//! 입력: 면 맞춤의 답과 넓은 범위 맞춤의 답. 출력: 신호 색, 크기 비, 틀을 담은 JSON 값.
//! 면을 알아봤으면 그 면의 크기를 쓴다. 모르면 넓은 범위 맞춤(wide)을 보고
//! 크기가 크게 벗어났을 때만 작음 또는 큼이라고 한다.

use super::frame::{self, Frames, Quad};
use super::rules::{self, HeightIn};
use super::{HEIGHT_FACE, Light, Verdict, scale, wide};
use crate::store::pyjson::{Dict, Py};

pub const NAME: &str = "크기";
pub const SMALL: &str = "작음";
pub const BIG: &str = "큼";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Own,
    Wide,
}

impl By {
    pub fn key(self) -> &'static str {
        match self {
            By::Own => "own",
            By::Wide => "wide",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    pub v: Verdict,
    pub e: Option<f64>,
    pub by: Option<By>,
    pub percent: Option<i64>,
}

pub fn wants_wide(own: &Verdict) -> bool {
    own.light == Light::Grey && own.reason == "unknown"
}

pub fn percent(e: f64, target: f64) -> Option<i64> {
    if !(e.is_finite() && target.is_finite() && target > 0.0) {
        return None;
    }
    let p = (100.0 * e / target).round();
    p.is_finite().then_some(p as i64)
}

pub fn judge(own: &Verdict, target: f64, own_e: Option<f64>, wide_e: Option<f64>) -> Judged {
    let keep = |e: Option<f64>, by: Option<By>| Judged { v: own.clone(), e, by, percent: e.and_then(|e| percent(e, target)) };
    let Some(w) = wide_e.filter(|w| w.is_finite() && wants_wide(own)) else {
        return keep(own_e, own_e.map(|_| By::Own));
    };
    let h = rules::height(&HeightIn { face: Some(HEIGHT_FACE), sure: true, found: 1, expected: 1, e: Some(w), ref_e: Some(target) });
    if h.v.light == Light::Red {
        Judged { v: h.v, e: Some(w), by: Some(By::Wide), percent: percent(w, target) }
    } else {
        keep(Some(w), Some(By::Wide))
    }
}

pub fn word(reason: &str) -> Option<&'static str> {
    match reason {
        "low" => Some(SMALL),
        "high" => Some(BIG),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sized {
    pub judged: Judged,
    pub frames: Frames,
    pub target: f64,
}

pub fn look(bx: &[f64; 4], own: &Verdict, own_fit: Option<&scale::Fit>, target: f64, spots: Option<&[[f64; 3]]>, dets: &[[f64; 4]], frame_w: f64) -> Sized {
    let wide = if wants_wide(own) { spots.and_then(|s| wide::fit(s, dets, frame_w)) } else { None };
    let judged = judge(own, target, own_fit.map(|f| f.e), wide.map(|f| f.e));
    let used = if judged.by == Some(By::Wide) { wide } else { own_fit.copied() };
    Sized { judged, frames: frame::frames(bx, used.as_ref(), target), target }
}

fn num_py(v: Option<f64>) -> Py {
    v.filter(|x| x.is_finite()).map_or(Py::Null, Py::Float)
}

fn r2(x: f64) -> Py {
    num_py(Some((x * 100.0).round() / 100.0))
}

fn quad_py(q: &Quad) -> Py {
    Py::List(q.iter().map(|p| Py::List(vec![r2(p[0]), r2(p[1])])).collect())
}

pub fn to_py(s: &Sized) -> Py {
    let j = &s.judged;
    let kv: Vec<(&str, Py)> = vec![
        ("light", j.v.light.key().into()),
        ("reason", j.v.reason.as_str().into()),
        ("num", num_py(j.v.num)),
        ("e", num_py(j.e)),
        ("by", j.by.map_or(Py::Null, |b| b.key().into())),
        ("percent", j.percent.map_or(Py::Null, Py::from)),
        ("target", num_py(Some(s.target))),
        ("live", s.frames.live.as_ref().map_or(Py::Null, quad_py)),
        ("goal", quad_py(&s.frames.goal)),
    ];
    Py::Dict(Dict(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
}

#[cfg(test)]
mod tests {
    use super::super::{EPS, HEIGHT_BAND, HEIGHT_EDGE, HEIGHT_FALLBACK_E};
    use super::*;

    const T: f64 = HEIGHT_FALLBACK_E;

    fn height(face: Option<u32>, sure: bool, found: usize, expected: usize, e: Option<f64>, ref_e: Option<f64>) -> rules::HeightOut {
        rules::height(&HeightIn { face: face.filter(|_| sure), sure, found, expected, e, ref_e })
    }

    fn unknown() -> Verdict {
        let h = height(None, false, 0, 0, None, None);
        assert_eq!(h.v, Verdict::of(Light::Grey, "unknown", None));
        h.v
    }

    #[test]
    fn size_guide_words_are_small_and_big_only() {
        assert_eq!((NAME, SMALL, BIG), ("크기", "작음", "큼"));
        assert_eq!(word("low"), Some("작음"));
        assert_eq!(word("high"), Some("큼"));
        for r in rules::REASONS {
            if r != "low" && r != "high" {
                assert_eq!(word(r), None, "{r}");
            }
        }
        for r in ["", "LOW", "High", "small", "big", "raise", "lower", "green"] {
            assert_eq!(word(r), None, "{r}");
        }
        assert_eq!(height(Some(3), true, 6, 6, Some(0.80), None).v.reason, "low");
        assert_eq!(height(Some(3), true, 6, 6, Some(1.20), None).v.reason, "high");
        assert_eq!((By::Own.key(), By::Wide.key()), ("own", "wide"));
    }

    #[test]
    fn size_guide_percent_rounds_e_over_target() {
        assert_eq!(percent(0.89, 0.98), Some(91));
        assert_eq!(percent(0.981, 0.98), Some(100));
        assert_eq!(percent(0.98, 0.98), Some(100));
        assert_eq!(percent(1.09, 0.98), Some(111));
        assert_eq!(percent(1.15, 0.98), Some(117));
        assert_eq!(percent(0.69, 0.98), Some(70));
        assert_eq!(percent(0.90, 0.90), Some(100));
        assert_eq!(percent(0.5, 1.0), Some(50));
        assert_eq!(percent(1.004, 1.0), Some(100));
        assert_eq!(percent(1.006, 1.0), Some(101));
        assert_eq!(percent(0.0, 0.98), Some(0));
        for (e, t) in [(f64::NAN, 0.98), (0.98, f64::NAN), (f64::INFINITY, 0.98), (0.98, f64::INFINITY), (0.98, 0.0), (0.98, -0.98), (f64::MAX, f64::MIN_POSITIVE)] {
            assert_eq!(percent(e, t), None, "{e} {t}");
        }
    }

    #[test]
    fn size_guide_wide_is_wanted_only_without_a_sure_face() {
        assert!(wants_wide(&unknown()));
        assert!(wants_wide(&height(Some(3), false, 6, 6, None, None).v), "3 면이라도 확신하지 못했으면 본다");
        assert!(wants_wide(&height(Some(1), false, 5, 5, None, Some(0.9)).v));
        for other in [1, 2, 4, 6] {
            let v = height(Some(other), true, 5, 5, None, None).v;
            assert_eq!(v.reason, "other_face");
            assert!(!wants_wide(&v), "{other} 면을 확신했으면 3면 놓기가 남는다");
        }
        let not_all = height(Some(3), true, 5, 6, Some(0.98), None).v;
        assert_eq!(not_all.reason, "not_all");
        assert!(!wants_wide(&not_all));
        for e in [0.80, 0.92, 0.98, 1.04, 1.20] {
            let v = height(Some(3), true, 6, 6, Some(e), None).v;
            assert!(v.light != Light::Grey && !wants_wide(&v), "{e}");
        }
        assert!(!wants_wide(&Verdict::of(Light::Red, "unknown", None)));
        assert!(!wants_wide(&Verdict::of(Light::Grey, "", None)));
        assert!(!wants_wide(&Verdict::green(None)));
        for r in rules::REASONS {
            assert_eq!(wants_wide(&Verdict::of(Light::Grey, r, None)), r == "unknown", "{r}");
        }
    }

    #[test]
    fn size_guide_judge_keeps_every_own_fit_verdict() {
        let around = |t: f64| [t - 0.30, t - 0.0701, t - 0.07, t - 0.0699, t - 0.06, t - 0.0501, t - 0.05, t - 0.0499, t - 0.01, t, t + 0.01, t + 0.0499, t + 0.05, t + 0.0501, t + 0.06, t + 0.0699, t + 0.07, t + 0.0701, t + 0.30];
        let mut seen = std::collections::BTreeSet::new();
        for ref_e in [None, Some(0.90), Some(1.02)] {
            let t = ref_e.unwrap_or(T);
            for e in around(t) {
                for (face, sure, found, expected, has_fit) in [(Some(3), true, 6, 6, true), (Some(3), true, 5, 6, true), (Some(3), true, 0, 0, false), (Some(1), true, 5, 5, false), (Some(5), true, 1, 1, false)] {
                    let own_e = has_fit.then_some(e);
                    let h = height(face, sure, found, expected, own_e, ref_e);
                    assert_eq!(h.target, t);
                    assert!(!wants_wide(&h.v));
                    for wide_e in [None, Some(0.61), Some(t), Some(1.55), Some(f64::NAN)] {
                        let j = judge(&h.v, h.target, own_e, wide_e);
                        let tag = format!("{face:?} {found}/{expected} e {e} 기준 {ref_e:?} 넓은 맞춤 {wide_e:?}");
                        assert_eq!(j.v.light, h.v.light, "{tag}");
                        assert_eq!(j.v.reason, h.v.reason, "{tag}");
                        assert_eq!(j.v.num, h.v.num, "{tag}");
                        assert_eq!(j.v, h.v, "{tag}");
                        assert_eq!(j.e, own_e, "{tag}");
                        assert_eq!(j.by, own_e.map(|_| By::Own), "{tag}");
                        assert_eq!(j.percent, own_e.and_then(|e| percent(e, t)), "{tag}");
                    }
                    seen.insert((h.v.light.key(), h.v.reason.clone()));
                }
            }
        }
        let want: Vec<(&str, String)> =
            [("green", ""), ("grey", "not_all"), ("grey", "other_face"), ("red", "high"), ("red", "low"), ("yellow", "replace")].iter().map(|(l, r)| (*l, r.to_string())).collect();
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), want);
        let own = unknown();
        for wide_e in [None, Some(f64::NAN), Some(f64::INFINITY)] {
            let j = judge(&own, T, None, wide_e);
            assert_eq!(j, Judged { v: own.clone(), e: None, by: None, percent: None }, "{wide_e:?}");
        }
    }

    #[test]
    fn size_guide_wide_fit_never_gives_green_or_yellow() {
        let own = unknown();
        let out = HEIGHT_BAND + HEIGHT_EDGE;
        assert!((out - 0.07).abs() < 1e-12);
        let (mut red, mut grey) = (0, 0);
        for target in [T, 0.90, 1.02] {
            for i in 600..=1600 {
                let w = f64::from(i) / 1000.0;
                let j = judge(&own, target, None, Some(w));
                let tag = format!("넓은 맞춤 {w} 맞출 크기 {target}");
                assert!(j.v.light == Light::Grey || j.v.light == Light::Red, "{tag}: {:?}", j.v);
                assert_eq!(j.e, Some(w), "{tag}");
                assert_eq!(j.by, Some(By::Wide), "{tag}");
                assert_eq!(j.percent, percent(w, target), "{tag}");
                assert_eq!(j.percent, Some((100.0 * w / target).round() as i64), "{tag}");
                let d = w - target;
                if j.v.light == Light::Red {
                    red += 1;
                    assert_eq!(j.v, Verdict::of(Light::Red, if d < 0.0 { "low" } else { "high" }, Some(w)), "{tag}");
                    assert_eq!(word(&j.v.reason), Some(if d < 0.0 { SMALL } else { BIG }), "{tag}");
                    assert!(d.abs() > out - 1e-6, "{tag}");
                } else {
                    grey += 1;
                    assert_eq!(j.v, own, "{tag}");
                    assert!(d.abs() < out + 1e-6, "{tag}");
                }
                let as_own = height(Some(3), true, 6, 6, Some(w), Some(target)).v;
                assert_eq!(j.v.light == Light::Red, as_own.light == Light::Red, "{tag}");
                if as_own.light == Light::Red {
                    assert_eq!(j.v, as_own, "{tag}: 빨강은 높이의 규칙이 낸 것 그대로");
                }
            }
        }
        assert_eq!(red + grey, 3 * 1001);
        assert!((3 * 139..=3 * 143).contains(&grey), "{grey}");
        for (w, light, reason) in [(T - 0.0701, Light::Red, "low"), (T - 0.0699, Light::Grey, "unknown"), (T + 0.0699, Light::Grey, "unknown"), (T + 0.0701, Light::Red, "high")] {
            let j = judge(&own, T, None, Some(w));
            assert_eq!((j.v.light, j.v.reason.as_str()), (light, reason), "{w}");
        }
        assert!(EPS < 1e-6);
        let j = judge(&own, T, Some(0.5), Some(0.99));
        assert_eq!((j.e, j.by), (Some(0.99), Some(By::Wide)));
    }
}
