//! 크기 안내에서 무엇을 보일지 정한다.

use super::doctor_model::{Doc, Row, Sub, Tone};
use super::inspect::view;
use super::tuning::model::Run;
use crate::doctor::frame::Quad;
use crate::doctor::{HEIGHT_FACE, Light, Step, Verdict, guide, size};
use crate::settings::{SETUP_CHECK_KEY, SIZE_GUIDE_KEY};
use crate::store::Py;

#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    pub bx: [f64; 4],
    pub photo: String,
    pub size: Option<(f64, f64)>,
}

pub fn guide_of(st: &Py) -> Option<Guide> {
    let set = st.at("settings");
    let code = st.at("product").at("code");
    let bx = guide::box_for(set.at(SETUP_CHECK_KEY).as_str(), set.at(SIZE_GUIDE_KEY), code.as_str().unwrap_or(""))?;
    let face = HEIGHT_FACE as usize;
    let def = st.at("definitions").as_list().and_then(|l| l.get(face - 1)).unwrap_or(&Py::Null);
    let photo = if matches!(def.at("photo"), Py::Bool(true)) { view::photo_url(Some(code), face, def) } else { String::new() };
    let size = match def.at("size").as_list() {
        Some([w, h]) => w.finite_num().zip(h.finite_num()).filter(|(w, h)| *w > 0.0 && *h > 0.0),
        _ => None,
    };
    Some(Guide { bx, photo, size })
}

#[derive(Clone, Debug, PartialEq)]
pub struct SizeSeen {
    pub v: Verdict,
    pub e: Option<f64>,
    pub wide: bool,
    pub percent: Option<i64>,
    pub target: Option<f64>,
    pub live: Option<Quad>,
    pub goal: Option<Quad>,
}

fn quad_of(v: &Py) -> Option<Quad> {
    let l = v.as_list()?;
    if l.len() != 4 {
        return None;
    }
    let mut q = [[0.0; 2]; 4];
    for (slot, p) in q.iter_mut().zip(l) {
        let [x, y] = p.as_list()? else { return None };
        *slot = [x.finite_num()?, y.finite_num()?];
    }
    Some(q)
}

pub fn size_of(v: &Py) -> Option<SizeSeen> {
    v.as_dict()?;
    let text = |k: &str| v.at(k).as_str().unwrap_or("");
    Some(SizeSeen {
        v: Verdict { light: Light::from_key(text("light")), reason: text("reason").to_string(), num: v.at("num").finite_num() },
        e: v.at("e").finite_num(),
        wide: text("by") == size::By::Wide.key(),
        percent: match v.at("percent") {
            Py::Int(i) => i64::try_from(*i).ok(),
            _ => None,
        },
        target: v.at("target").finite_num(),
        live: quad_of(v.at("live")),
        goal: quad_of(v.at("goal")),
    })
}

pub fn name(step: Step, on: bool) -> &'static str {
    if on && step == Step::Height { size::NAME } else { step.name() }
}

pub fn row(d: &Doc, mut r: Row) -> Row {
    let Some(s) = d.seen.as_ref().filter(|_| !d.waiting) else { return r };
    let v = s.size.as_ref().map_or(&s.height, |z| &z.v);
    if s.size.is_some() {
        r.light = v.light;
    }
    if !r.open || r.light == Light::Green {
        r.line = String::new();
    } else if let Some(w) = size::word(&v.reason) {
        r.line = w.to_string();
    }
    r
}

pub fn sub(d: &Doc) -> Sub {
    match d.seen.as_ref().filter(|_| !d.waiting).and_then(|s| s.size.as_ref()).and_then(|z| z.percent) {
        Some(p) => Sub::Num(p.to_string()),
        None => Sub::None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub goal: Quad,
    pub goal_green: bool,
    pub live: Option<(Quad, Tone)>,
}

pub fn paint(d: &Doc) -> Option<Paint> {
    let s = d.seen.as_ref().filter(|_| d.cur() == Step::Height && !d.waiting && d.run == Run::Idle && d.welcome.is_none())?;
    if !(s.w > 0.0) {
        return None;
    }
    let z = s.size.as_ref()?;
    let tone = if z.v.light == Light::Grey { Tone::Muted } else { Tone::Light(z.v.light) };
    Some(Paint { goal: z.goal?, goal_green: z.v.light == Light::Green, live: z.live.map(|q| (q, tone)) })
}

#[cfg(test)]
#[path = "doctor_size_model_tests.rs"]
pub mod tests;
