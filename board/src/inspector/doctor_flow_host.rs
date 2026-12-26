//! 순서 안내 점검 요청(/api/doctor/flow/...)을 처리한다.
//! 밝기, 놓기, 조리개, 초점, 자동 튜닝, 반사, 끝내기의 답을 JSON 으로 준다.
//! 점검하는 동안 바꾼 카메라 값은, 저장하지 않았으면 닫을 때 되돌린다.

use super::super::fit_host::{Base, End, FitParts, Guide};
use super::super::tune_host::{FRESH_WAIT, SETTLE_WAIT};
use super::super::{Inspector, lock, os_text, too_old};
use super::{CANNOT_FINISH_TEXT, CLOSED_TEXT, Facts, LookNow, Looked, append_synced, auto_fields, light_of, num_py, obj, r2, write_synced};
use crate::inspector::logic::{self, err, ok_with};
use screw_rs::cv::Image;
use screw_rs::doctor::flow::aperture::{Advice, dark_ring, left_db, lower, recommend, ring_now, ring_of};
use screw_rs::doctor::flow::focus::{self, Focus};
use screw_rs::doctor::flow::glare::{self, Glare};
use screw_rs::doctor::flow::light::{self, Light as Lit};
use screw_rs::doctor::flow::line::{FROM_USER, FlowLine, steps};
use screw_rs::doctor::flow::place::{self, Place, PlaceIn, Placed};
use screw_rs::doctor::flow::{self, FLOW, FlowStep, GUIDED, Mark, Marks, Prepare};
use screw_rs::doctor::store::{self as dstore, CheckLine, Entry, RefFace};
use screw_rs::doctor::{HEIGHT_FACE, Item, Light, Mode, SETUP_LOG_FILE, SETUP_REF_FILE, Verdict, scale};
use screw_rs::face_match::FaceLayout;
use screw_rs::face_match::num::apply;
use screw_rs::inspect::MarkKind;
use screw_rs::model::Det;
use screw_rs::store::{Dict, Py};
use screw_rs::tuning::{NOT_TUNABLE_TEXT, Reading, Tuner, Tuning};
use screw_rs::tuning_fit::{self as fit, Aim, Limits, Outcome};
use screw_rs::tuning_search::{self as ts, Combo};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const PRODUCT_TEXT: &str = "부품이 바뀌었습니다. 설치 점검을 다시 여세요";
pub(super) const RING_TEXT: &str = "조리개 수가 잘못됐습니다";
const NO_FOCUS_TEXT: &str = "초점을 측정할 수 없습니다";
const NO_READ_TEXT: &str = "카메라에서 값을 읽지 못했습니다";
const QUIT_WAIT: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(3);

type Reply = (Py, u16);

#[derive(Clone, Debug, Default, PartialEq)]
struct Ended {
    saved: bool,
    kept: bool,
    name: String,
}

#[derive(Clone, Debug)]
struct Run {
    temporary: bool,
    end: End,
    ended: Option<Ended>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shone {
    light: Lit,
    limits: Option<Limits>,
}

#[derive(Clone, Debug)]
pub(super) struct FlowMemo {
    bx: [f64; 4],
    code: String,
    base: Option<Base>,
    shone: Option<Shone>,
    logged: Option<f64>,
    confirmed: Option<f64>,
    ring_ok: bool,
    around: (Option<f64>, Option<f64>),
    was_in: bool,
    in_e: Option<f64>,
    focused: bool,
    run: Option<Run>,
    glare: Option<bool>,
    finished: Option<Py>,
}

impl FlowMemo {
    pub(super) fn new(bx: [f64; 4], code: &str, log: &str) -> FlowMemo {
        FlowMemo {
            bx,
            code: code.to_string(),
            base: None,
            shone: None,
            logged: screw_rs::doctor::flow::line::last_aperture(log, code),
            confirmed: None,
            ring_ok: false,
            around: (None, None),
            was_in: false,
            in_e: None,
            focused: false,
            run: None,
            glare: None,
            finished: None,
        }
    }

    fn sync(&mut self, running: bool) {
        let Some(run) = self.run.as_mut().filter(|r| r.ended.is_none()) else { return };
        let ended = match lock(&run.end).as_ref() {
            Some(p) => {
                if p.saved || matches!(p.restored, Some(Ok(()))) {
                    self.base = None;
                }
                Ended { saved: p.saved, kept: p.outcome == Some(Outcome::Kept), name: p.name.clone() }
            }
            None if running => return,
            None => Ended::default(),
        };
        run.ended = Some(ended);
    }

    fn tuned(&self) -> Option<&Ended> {
        let run = self.run.as_ref()?;
        run.ended.as_ref().filter(|e| e.saved || (e.kept && !run.temporary))
    }

    fn marks(&self, ready: bool, skipped: &[FlowStep]) -> Marks {
        let seen = [ready, self.in_e.is_some(), self.confirmed.is_some() && self.ring_ok, self.focused, self.tuned().is_some()];
        std::array::from_fn(|i| match (skipped.contains(&FLOW[i]), seen[i]) {
            (true, _) => Mark::Skipped,
            (false, true) => Mark::Done,
            (false, false) => Mark::Todo,
        })
    }

    fn ring(&self) -> Option<f64> {
        self.confirmed.or(self.logged).and_then(ring_of)
    }
}

fn why(text: &str, code: u16, model_error: &str) -> &'static str {
    match text {
        CLOSED_TEXT => "closed",
        PRODUCT_TEXT => "product",
        fit::RUNNING_TEXT | ts::RUNNING_TEXT => "running",
        logic::BUSY_TEXT => "busy",
        logic::NO_MODEL_TEXT => "model",
        t if !t.is_empty() && t == model_error => "model",
        NOT_TUNABLE_TEXT => "no_tuner",
        CANNOT_FINISH_TEXT => "unproven",
        _ if code == 503 => "camera",
        _ if code == 400 => "request",
        _ => "error",
    }
}

fn explained((body, code): Reply, model_error: &str) -> Reply {
    match body {
        Py::Dict(d) if d.contains("error") => {
            let w = why(d.at("error").as_str().unwrap_or(""), code, model_error);
            (Py::Dict(d.with("why", w.into())), code)
        }
        other => (other, code),
    }
}

fn auto_reply(items: &[(Item, Verdict)], cam_text: &str) -> Py {
    let rows = flow::prepare_rows(items);
    let state = flow::prepare(&rows);
    let ready = state == Prepare::Pass && flow::can_finish(light_of(items, Item::Camera), light_of(items, Item::Storage), &[Mark::Done; 5]);
    let model = items.iter().any(|(i, v)| *i == Item::Model && *v == rows[3].1);
    let keys = [Item::Camera, Item::Storage, Item::Product, if model { Item::Model } else { Item::Board }];
    let rows_py = rows
        .iter()
        .zip(keys)
        .map(|((name, v), item)| obj(vec![("name", (*name).into()), ("item", item.key().into()), ("light", v.light.key().into()), ("reason", v.reason.as_str().into()), ("num", num_py(v.num))]))
        .collect();
    let (key, row) = match state {
        Prepare::Wait => ("wait", Py::Null),
        Prepare::Blocked(i) => ("blocked", i.into()),
        Prepare::Pass => ("pass", Py::Null),
    };
    let mut out = auto_fields(items, cam_text, ready);
    out.extend([("rows", Py::List(rows_py)), ("prepare", obj(vec![("state", key.into()), ("row", row)]))]);
    ok_with(out)
}

fn advice_py(a: Advice) -> Py {
    match a {
        Advice::Set { n, low } => obj(vec![("set", Py::Float(n)), ("low", low.into())]),
        Advice::MoreLight => obj(vec![("more_light", true.into())]),
    }
}

fn light_fields(s: &Shone, on: bool, ring: Option<f64>, advice: Option<Advice>) -> Vec<(&'static str, Py)> {
    let left = s.limits.as_ref().map(|l| left_db(&s.light.combo, l));
    vec![
        ("on", on.into()),
        ("reached", s.light.reached.into()),
        ("stuck", s.light.stuck.into()),
        ("enough", s.light.ok().into()),
        ("brightness", num_py(Some(s.light.brightness))),
        ("left_db", num_py(left)),
        ("advice", advice.map_or(Py::Null, advice_py)),
        ("ring", num_py(ring)),
        ("open", num_py(dark_ring(ring).map(|r| r.1))),
    ]
}

fn advise(s: &Shone, confirmed: Option<f64>, logged: Option<f64>) -> Advice {
    match &s.limits {
        Some(l) => recommend(&s.light, l, ring_now(confirmed, logged)),
        None if s.light.ok() => Advice::Set { n: flow::aperture::RECOMMEND, low: false },
        None => Advice::MoreLight,
    }
}

pub(super) struct PlacedIn<'a> {
    pub bx: &'a [f64; 4],
    pub out: &'a Looked,
    pub sure: Option<u32>,
    pub found: usize,
    pub expected: usize,
    pub layouts: &'a [FaceLayout],
    pub dets: &'a [Det],
    pub size: (usize, usize),
    pub was_in: bool,
}

fn spots(layouts: &[FaceLayout]) -> Option<&[[f64; 3]]> {
    layouts.iter().find(|l| l.face == HEIGHT_FACE).map(|l| l.spots.as_slice())
}

pub(super) fn placed(i: &PlacedIn) -> Place {
    let w = i.size.0 as f64;
    let wide = if i.sure.is_none() {
        let dets: Vec<[f64; 4]> = i.dets.iter().map(|d| [d.x, d.y, d.r, d.conf]).collect();
        place::wide_fit(&i.out.height, spots(i.layouts), &dets, w)
    } else {
        None
    };
    place::place(&PlaceIn {
        bx: i.bx,
        height: &i.out.height,
        target: i.out.target,
        sure: i.sure,
        found: i.found,
        expected: i.expected,
        own: i.out.fit.as_ref(),
        wide: wide.as_ref(),
        frame_w: w,
        was_in: i.was_in,
    })
}

pub(super) fn zoom(layouts: &[FaceLayout], fit: Option<&scale::Fit>, size: (usize, usize)) -> Option<[f64; 3]> {
    let (f, (w, h)) = (fit?, (size.0 as f64, size.1 as f64));
    spots(layouts)?
        .iter()
        .map(|s| {
            let p = apply(&f.t, [s[0], s[1]]);
            [p[0], p[1], s[2] * f.e]
        })
        .filter(|s| (0.0..w).contains(&s[0]) && (0.0..h).contains(&s[1]))
        .min_by(|a, b| (a[0] - w / 2.0).hypot(a[1] - h / 2.0).total_cmp(&(b[0] - w / 2.0).hypot(b[1] - h / 2.0)))
}

fn points_py(p: &[[f64; 2]]) -> Py {
    Py::List(p.iter().map(|p| Py::List(vec![r2(p[0]), r2(p[1])])).collect())
}

pub(super) fn with_place(reply: Py, p: &Place, zoom: Option<[f64; 3]>) -> Py {
    let (dx, dy) = if let Placed::Shift { dx, dy } = p.placed { (dx, dy) } else { (0.0, 0.0) };
    let place = obj(vec![
        ("state", p.placed.key().into()),
        ("dx", r2(dx)),
        ("dy", r2(dy)),
        ("off", p.off.map_or(Py::Null, r2)),
        ("goal", points_py(&p.goal)),
        ("live", p.live.as_ref().map_or(Py::Null, |q| points_py(q))),
        ("zoom", zoom.map_or(Py::Null, |z| obj(vec![("x", r2(z[0])), ("y", r2(z[1])), ("r", r2(z[2]))]))),
    ]);
    match reply {
        Py::Dict(d) => Py::Dict(d.with("place", place)),
        other => other,
    }
}

fn focus_reply(k: u64, f: &Focus) -> Py {
    ok_with(vec![("k", Py::Int(i128::from(k))), ("score", num_py(Some(f.score))), ("noise", num_py(Some(f.noise))), ("clean", num_py(Some(f.clean))), ("brightness", num_py(Some(f.brightness)))])
}

fn glare_reply(g: Option<&Glare>) -> Py {
    let areas = g.map_or(vec![], |g| g.areas.iter().map(|a| points_py(a)).collect());
    let shares = g.map_or(vec![], |g| g.shares.iter().map(|s| num_py(Some(*s))).collect());
    ok_with(vec![("sure", g.is_some().into()), ("reach", g.map_or(Py::Null, |g| g.reach.into())), ("areas", Py::List(areas)), ("shares", Py::List(shares)), ("white", num_py(g.map(|g| g.white)))])
}

fn finish_reply(name: &str, code: &str, date: &str, reference: bool) -> Py {
    ok_with(vec![("name", name.into()), ("code", code.into()), ("date", date.into()), ("reference", reference.into())])
}

fn unproven(camera: Light, storage: Light, marks: &Marks) -> Reply {
    let step = if camera != Light::Green {
        "camera"
    } else if !matches!(storage, Light::Green | Light::Yellow) {
        "storage"
    } else {
        flow::lit(marks).unwrap_or(FlowStep::Prepare).key()
    };
    let Py::Dict(d) = err(CANNOT_FINISH_TEXT) else { return (err(CANNOT_FINISH_TEXT), 409) };
    (Py::Dict(d.with("step", step.into())), 409)
}

fn skipped_of(v: &Py) -> Option<Vec<FlowStep>> {
    match v {
        Py::Null => Some(vec![]),
        Py::List(l) => l.iter().map(|s| FlowStep::from_key(s.as_str()?)).collect(),
        _ => None,
    }
}

fn combo_of(readings: &[Reading]) -> Option<Combo> {
    let num = |k: &str| readings.iter().find(|r| r.key == k).and_then(|r| r.value).filter(|v| v.is_finite());
    Some(Combo { exposure_us: num("ExposureTime").filter(|e| *e > 0.0)?, gain_db: num("Gain")?, gamma: num("Gamma")? })
}

fn autos_off(readings: &[Reading]) -> bool {
    ["ExposureAuto", "GainAuto"].iter().all(|k| readings.iter().any(|r| r.key == *k && r.text.as_deref() == Some("Off")))
}

fn base_of(readings: &[Reading], live: Tuning) -> Base {
    let mut before = Tuning::default();
    for k in ts::BEFORE_KEYS {
        if let Some(v) = readings.iter().find(|r| r.key == k).and_then(Reading::fval) {
            before.set(k, v);
        }
    }
    Base { before, live }
}

impl Inspector {
    fn flow_wanted(&self) -> (bool, Option<[f64; 4]>, String) {
        let mut c = lock(&self.core);
        let code = Self::product_faces(&mut c).0;
        let s = &c.settings.data;
        let py = |j: Option<&screw_rs::settings::Json>| j.map_or(Py::Null, crate::inspector::conv::py_from_json);
        let want = py(s.setup_flow());
        (want.as_str() == Some(GUIDED), flow::guided(s.setup_check(), &want, &py(s.size_guide()), &code), code)
    }

    pub(super) fn flow_new(&self) -> Option<FlowMemo> {
        let (wanted, bx, code) = self.flow_wanted();
        if wanted && bx.is_none() {
            eprintln!("[설치 점검] setup_flow 가 guided 이지만 부품 '{code}' 의 size_guide 상자가 없거나 틀려 지금까지의 점검으로 엽니다");
        }
        let log = super::read_text(&self.doctor_file(SETUP_LOG_FILE)).unwrap_or_default();
        bx.map(|b| FlowMemo::new(b, &code, &log))
    }

    pub(super) fn flow_act(&self, sub: &str, data: &Dict) -> Option<Reply> {
        if !matches!(sub, "auto" | "light" | "look" | "aperture" | "focus" | "fit" | "glare" | "finish") {
            return None;
        }
        let running = self.cam.tuner().is_some_and(|t| t.fitting());
        let memo = {
            let mut g = lock(&self.doctor);
            match g.as_mut() {
                None => None,
                Some(s) => {
                    let m = s.flow.as_mut()?;
                    m.sync(running);
                    Some(m.clone())
                }
            }
        };
        let (_, bx, code) = self.flow_wanted();
        let Some(m) = memo else {
            return bx.map(|_| explained((err(CLOSED_TEXT), 409), ""));
        };
        if m.code != code {
            return Some(explained((err(PRODUCT_TEXT), 409), ""));
        }
        let out = match sub {
            "auto" => self.flow_auto(),
            "light" => self.flow_light(&m, matches!(data.at("again"), Py::Bool(true))),
            "look" => self.flow_look(&m),
            "aperture" => self.flow_aperture(&m, data.at("set")),
            "focus" => self.flow_focus(),
            "fit" => self.flow_fit(&m),
            "glare" => self.flow_glare(),
            _ => self.flow_finish(m, data),
        };
        let model_error = lock(&self.core).model_error.clone();
        Some(explained(out.unwrap_or_else(|e| e), &model_error))
    }

    fn flow_note(&self, f: impl FnOnce(&mut FlowMemo)) {
        if let Some(m) = lock(&self.doctor).as_mut().and_then(|s| s.flow.as_mut()) {
            f(m);
        }
    }

    fn flow_free(&self) -> Result<(), Reply> {
        if self.busy() {
            return Err((err(logic::BUSY_TEXT), 409));
        }
        match self.cam.tuner() {
            Some(t) if t.fitting() || t.searching() => Err((err(fit::RUNNING_TEXT), 409)),
            _ => Ok(()),
        }
    }

    fn flow_frame(&self) -> Result<(Arc<Image>, u64), Reply> {
        let (img, k, at) = self.cam.peek_at();
        let max_age = lock(&self.core).settings.data.max_frame_age;
        img.filter(|_| !too_old(self.cam.still(), at.map(|t| t.elapsed().as_secs_f64()), max_age)).map(|i| (i, k)).ok_or_else(|| (err(logic::NO_CAMERA_TEXT), 503))
    }

    fn flow_frames(&self, n: usize) -> Result<(Vec<Arc<Image>>, u64), Reply> {
        let (img, mut last) = self.flow_frame()?;
        if self.cam.still() {
            return Ok((vec![img; n], last));
        }
        let (t0, mut got) = (Instant::now(), vec![]);
        while got.len() < n {
            let (img, k, _) = self.cam.peek_at();
            match img.filter(|_| k > last) {
                Some(i) => {
                    last = k;
                    got.push(i);
                }
                None if t0.elapsed() > ts::FRAME_WAIT => return Err((err(logic::NO_CAMERA_TEXT), 503)),
                None => std::thread::sleep(POLL),
            }
        }
        Ok((got, last))
    }

    fn flow_auto(&self) -> Result<Reply, Reply> {
        let f = self.doctor_facts(false).ok_or_else(|| (err(CLOSED_TEXT), 409))?;
        Ok((auto_reply(&f.items, &f.cam_text), 200))
    }

    fn flow_shine(&self, m: &FlowMemo) -> Result<Shone, Reply> {
        let (img, _) = self.flow_frame()?;
        let gone = |e: String| (err(e), 503);
        let Some(t) = self.cam.tuner() else {
            let nothing = Combo { exposure_us: 0.0, gain_db: 0.0, gamma: 0.0 };
            return Ok(Shone { light: Lit::as_is(nothing, ts::look(&img).0), limits: None });
        };
        t.settle(SETTLE_WAIT);
        let readings = t.fresh(FRESH_WAIT).ok_or_else(|| gone(NO_READ_TEXT.into()))?;
        let limits = fit::limits(&readings).map_err(gone)?;
        let cur = combo_of(&readings).ok_or_else(|| gone(NO_READ_TEXT.into()))?;
        let b = ts::look(&self.flow_frame()?.0).0;
        let light = if light::fine(b, autos_off(&readings)) {
            Lit::as_is(cur, b)
        } else {
            if m.base.is_none() {
                let base = base_of(&readings, t.live());
                self.flow_note(|m| m.base = Some(base));
            }
            self.flow_note(|m| m.shone = None);
            let l = self.light_bring(&t, &cur, &limits).map_err(gone)?;
            eprintln!("[설치 점검] 잠깐 거는 빛: 밝기 {b:.0} → {:.0} (노출 {:.2} ms, 게인 {:.1} dB). 저장하지 않습니다", l.brightness, l.combo.exposure_us / 1000.0, l.combo.gain_db);
            l
        };
        let s = Shone { light, limits: Some(limits) };
        self.flow_note(|m| m.shone = Some(s.clone()));
        Ok(s)
    }

    fn flow_lit(&self) -> bool {
        lock(&self.doctor).as_ref().and_then(|s| s.flow.as_ref()).is_some_and(|m| m.base.is_some())
    }

    fn flow_light(&self, m: &FlowMemo, again: bool) -> Result<Reply, Reply> {
        self.flow_free()?;
        let s = match m.shone.clone().filter(|_| !again) {
            Some(s) => {
                self.flow_frame()?;
                s
            }
            None => self.flow_shine(m)?,
        };
        Ok((ok_with(light_fields(&s, self.flow_lit(), m.ring(), Some(advise(&s, m.confirmed, m.logged)))), 200))
    }

    fn flow_aperture(&self, m: &FlowMemo, set: &Py) -> Result<Reply, Reply> {
        let n = set.finite_num().and_then(ring_of).ok_or_else(|| (err(RING_TEXT), 400))?;
        self.flow_free()?;
        let after = ts::look(&self.flow_frame()?.0).0;
        let before = m.shone.as_ref().map(|s| s.light.brightness);
        let s = self.flow_shine(m)?;
        let enough = s.light.ok();
        self.flow_note(|m| (m.confirmed, m.ring_ok, m.around) = (Some(n), enough, (before, Some(after))));
        let mut out = vec![("set", Py::Float(n))];
        out.extend(light_fields(&s, self.flow_lit(), Some(n), (!enough).then(|| lower(n))));
        Ok((ok_with(out), 200))
    }

    fn flow_look(&self, m: &FlowMemo) -> Result<Reply, Reply> {
        let now = self.look_now()?;
        let size = (now.img.w, now.img.h);
        let p = placed(&PlacedIn { bx: &m.bx, out: &now.out, sure: now.face, found: now.found, expected: now.expected, layouts: &now.layouts, dets: &now.dets, size, was_in: m.was_in });
        self.flow_placed(&p, now.out.e);
        let zoom = zoom(&now.layouts, now.out.fit.as_ref(), size);
        Ok((with_place(now.out.reply, &p, zoom), 200))
    }

    fn flow_placed(&self, p: &Place, e: Option<f64>) {
        self.flow_note(|m| {
            m.was_in = p.placed == Placed::In;
            if m.was_in {
                m.in_e = e;
            }
        });
    }

    fn flow_focus(&self) -> Result<Reply, Reply> {
        self.flow_free()?;
        let (frames, k) = self.flow_frames(focus::FRAMES)?;
        let f = focus::measure(&frames.iter().map(Arc::as_ref).collect::<Vec<_>>()).ok_or_else(|| (err(NO_FOCUS_TEXT), 503))?;
        self.flow_note(|m| m.focused = true);
        Ok((focus_reply(k, &f), 200))
    }

    fn flow_fit(&self, m: &FlowMemo) -> Result<Reply, Reply> {
        self.flow_free()?;
        let t = self.cam.tuner().ok_or_else(|| (err(NOT_TUNABLE_TEXT), 409))?;
        self.flow_frame()?;
        self.flow_fit_with(m, &t, self.real_parts()?)
    }

    fn flow_fit_with(&self, m: &FlowMemo, t: &Arc<Tuner>, parts: FitParts) -> Result<Reply, Reply> {
        let (temporary, end) = (m.base.is_some(), End::default());
        let total = self.fit_begin_with(t, fit::Mode::Save, parts, Some(Guide { aim: Aim::Near { temporary }, back: m.base.clone(), end: Arc::clone(&end) }))?;
        self.flow_note(|m| {
            m.run = Some(Run { temporary, end, ended: None });
            m.shone = None;
        });
        Ok((ok_with(vec![("total", total.into()), ("temporary", temporary.into())]), 200))
    }

    fn flow_glare(&self) -> Result<Reply, Reply> {
        let now = self.look_now()?;
        let g = glare_of(&now);
        if let Some(g) = &g {
            let reach = g.reach;
            self.flow_note(|m| m.glare = Some(reach));
        }
        Ok((glare_reply(g.as_ref()), 200))
    }

    fn flow_finish(&self, m: FlowMemo, data: &Dict) -> Result<Reply, Reply> {
        if let Some(r) = m.finished.clone() {
            return Ok((r, 200));
        }
        let skipped = skipped_of(data.at("skipped")).ok_or_else(|| (err(logic::BAD_REQUEST_TEXT), 400))?;
        self.flow_free()?;
        let f = self.doctor_facts(true).ok_or_else(|| (err(CLOSED_TEXT), 409))?;
        self.flow_finish_with(m, f, &skipped, data)
    }

    fn flow_finish_with(&self, mut m: FlowMemo, f: Facts, skipped: &[FlowStep], data: &Dict) -> Result<Reply, Reply> {
        let (mode, compared) = lock(&self.doctor).as_ref().map(|s| (s.mode, s.reference.is_some())).ok_or_else(|| (err(CLOSED_TEXT), 409))?;
        let marks = m.marks(flow::prepare(&flow::prepare_rows(&f.items)) == Prepare::Pass, skipped);
        let (camera, storage) = (light_of(&f.items, Item::Camera), light_of(&f.items, Item::Storage));
        if !flow::can_finish(camera, storage, &marks) {
            return Err(unproven(camera, storage, &marks));
        }
        let restored = m.base.is_some();
        if let Some(t) = self.cam.tuner() {
            self.flow_restore(&t, &mut m, ts::PUT_WAIT);
        }
        self.flow_note(|x| (x.base, x.shone) = (None, None));
        let img = if restored { self.flow_frames(fit::DISCARD + 1).map(|(v, _)| v.last().cloned()) } else { self.flow_frame().map(|(i, _)| Some(i)) };
        let brightness = img.ok().flatten().map(|i| ts::look(&i).0);
        let done = |s: FlowStep| marks[s.index()] == Mark::Done;
        let now = self.clock.now();
        let aperture = m.confirmed.filter(|_| done(FlowStep::Aperture));
        let tuned = m.tuned().filter(|_| done(FlowStep::Tune)).cloned();
        let flow = FlowLine {
            flow: GUIDED.to_string(),
            aperture,
            aperture_from: if aperture.is_some() { FROM_USER.to_string() } else { String::new() },
            light_before: m.around.0,
            light_after: m.around.1,
            focus_best: data.at("focus_best").finite_num(),
            focus_end: data.at("focus_end").finite_num(),
            tuning: tuned.as_ref().map_or("skipped", |e| if e.saved { "saved" } else { "kept" }).to_string(),
            tuning_name: tuned.map_or(String::new(), |e| e.name),
            brightness,
            skipped: skipped_keys(&marks),
            glare: m.glare,
        };
        let items: Vec<Entry> = f.items.iter().map(|(i, v)| Entry::of(i.key(), v)).collect();
        let steps = steps(&marks);
        let line = CheckLine {
            time: now.iso_seconds(),
            mode: mode.key().to_string(),
            product: f.code.clone(),
            model: f.model.clone(),
            camera: self.ref_camera(&f),
            reference: compared,
            not_green: dstore::not_green(&items, &steps),
            items,
            steps,
            height_e: m.in_e.filter(|_| done(FlowStep::Place)),
            flow: Some(flow),
            ..CheckLine::default()
        };
        let reference = mode == Mode::Reference && done(FlowStep::Place) && done(FlowStep::Tune);
        let failed = |e: std::io::Error| (err(os_text(&e)), 500);
        if reference {
            let r = dstore::Reference { faces: vec![RefFace { face: HEIGHT_FACE, e: line.height_e, brightness }], ..super::reference_of_line(&line) };
            write_synced(&self.doctor_file(SETUP_REF_FILE), &dstore::reference_text(&r)).map_err(failed)?;
        }
        append_synced(&self.doctor_file(SETUP_LOG_FILE), &dstore::line_text(&line)).map_err(failed)?;
        let reply = finish_reply(&f.name, &f.code, &now.day_name(), reference);
        self.flow_note(|m| m.finished = Some(reply.clone()));
        Ok((reply, 200))
    }

    fn flow_restore(&self, t: &Tuner, m: &mut FlowMemo, wait: Duration) {
        let Some(b) = m.base.take() else { return };
        let wait = if t.connected() { wait } else { Duration::ZERO };
        match t.search_restore(&b.before, b.live, wait) {
            Ok(()) => eprintln!("[설치 점검] 잠깐 거는 빛을 거두고 처음 카메라 값으로 돌려 두었습니다"),
            Err(e) => eprintln!("[설치 점검] 처음 카메라 값으로 다 돌려 두지 못했습니다: {e}"),
        }
    }

    pub(super) fn flow_leave(&self, mut m: FlowMemo, wait: Duration) {
        let Some(t) = self.cam.tuner() else { return };
        let running = t.fitting();
        m.sync(running);
        if running && m.run.as_ref().is_some_and(|r| r.ended.is_none()) {
            t.search_cancel();
            if !self.fit_wait(&t) {
                eprintln!("[설치 점검] 자동 튜닝이 아직 끝나지 않았습니다: 끝나면 처음 카메라 값으로 돌아갑니다");
                return;
            }
            m.sync(false);
        }
        self.flow_restore(&t, &mut m, wait);
    }

    pub(in super::super) fn flow_stop(&self) {
        let m = lock(&self.doctor).as_mut().and_then(|s| s.flow.take());
        if let Some(m) = m {
            self.flow_leave(m, QUIT_WAIT);
        }
    }
}

fn skipped_keys(marks: &Marks) -> Vec<String> {
    FLOW.iter().zip(marks).filter(|(_, m)| **m == Mark::Skipped).map(|(s, _)| s.key().to_string()).collect()
}

fn glare_of(now: &LookNow) -> Option<Glare> {
    now.face.filter(|f| *f == HEIGHT_FACE)?;
    let at: Vec<[f64; 3]> = now.marks.iter().filter(|m| m.kind != MarkKind::Ignored).map(|m| [m.det.x, m.det.y, m.det.r]).collect();
    glare::glare(&now.img, &at)
}

#[cfg(test)]
#[path = "doctor_flow_host_tests.rs"]
mod tests;
