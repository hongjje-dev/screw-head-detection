//! 순서 안내 점검 창을 그린다.

use super::doctor::{Lay, SHADE, popup_layout};
use super::doctor_flow_model::{self as model, Buttons, Cam, Doing, Dot, Flow, Kind, Msg, Phase, Right, Say, StepLine};
use super::doctor_flow_paint::{self as paint, Form, GREEN_TEXT, LATER, Lens, SOFT, Spin, Which};
use super::doctor_model::TITLE;
use super::doctor_size;
use super::doctor_size_model::{self as size_model, Guide};
use super::inspect::{layout as cam, view};
use super::motion;
use super::records::widgets::{self, Look, button, font, label, mono};
use super::tuning::model as old;
use super::{Action, Frame, Reply, Tab, UiState, theme};
use crate::doctor::flow::aperture::Advice;
use crate::doctor::flow::place::Placed;
use crate::doctor::flow::{self, FlowStep};
use crate::doctor::frame::{self, Quad};
use crate::doctor::{HEIGHT_FALLBACK_E, Mode};
use crate::settings::{SETUP_CHECK_KEY, SETUP_FLOW_KEY, SIZE_GUIDE_KEY};
use crate::store::Py;
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Anim {
    at: Option<Instant>,
    needle: Option<f64>,
    meter: Option<f64>,
    bar: (u32, f64),
    pub moving: bool,
}

#[derive(Default)]
pub struct Ui {
    pub m: Flow,
    pub anim: Anim,
    mode: Option<Mode>,
}

pub fn wanted(st: &Py) -> bool {
    let set = st.at("settings");
    flow::guided(set.at(SETUP_CHECK_KEY).as_str(), set.at(SETUP_FLOW_KEY), set.at(SIZE_GUIDE_KEY), st.at("product").at("code").as_str().unwrap_or("")).is_some()
}

fn apply(u: &mut Ui, msgs: Vec<Msg>, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (m, a) = model::update(std::mem::take(&mut u.m), msg);
        u.m = m;
        acts.extend(a);
    }
}

pub fn is_open(s: &UiState) -> bool {
    s.doctor.flow.m.open
}

fn clock(m: &Flow) -> Instant {
    let now = Instant::now();
    m.now.map_or(now, |t| t.max(now))
}

pub fn open(s: &mut UiState, mode: Mode) -> Vec<Action> {
    let mut acts = vec![];
    let u = &mut s.doctor.flow;
    (u.anim, u.mode) = (Anim::default(), Some(mode));
    let now = clock(&u.m);
    apply(u, vec![Msg::Open { now }], &mut acts);
    acts
}

pub fn close(s: &mut UiState) -> Vec<Action> {
    let mut acts = vec![];
    if s.doctor.flow.m.phase == Phase::End {
        s.tab = Tab::Inspect;
    }
    let now = clock(&s.doctor.flow.m);
    apply(&mut s.doctor.flow, vec![Msg::Close { now }], &mut acts);
    acts
}

pub fn on_reply(s: &mut UiState, r: &Reply) -> Option<(Mode, Py)> {
    let mut acts = vec![];
    let u = &mut s.doctor.flow;
    let now = clock(&u.m);
    apply(u, vec![Msg::Reply { path: r.action.path.clone(), sent: r.action.body.clone(), body: r.body.clone(), now }], &mut acts);
    if !acts.is_empty() {
        u.m.open_out = None;
    }
    u.mode.zip(u.m.fallback.take())
}

pub fn fading(m: &Flow, now: Instant) -> bool {
    !m.open && m.closed_at.is_some_and(|t| motion::ms_since(t, now) < motion::FADE_MS)
}

pub fn wake(s: &UiState, now: Instant) -> Option<Duration> {
    let u = &s.doctor.flow;
    if !u.m.open {
        return fading(&u.m, now).then_some(motion::FRAME);
    }
    let opening = u.m.opened_at.is_some_and(|t| motion::ms_since(t, now) < motion::FADE_MS + 50.0);
    let w = model::wake(&u.m, now);
    Some(if opening || u.anim.moving || model::moving(&u.m, now) { w.min(motion::FRAME) } else { w })
}

pub fn step(a: &Anim, m: &Flow, now: Instant) -> Anim {
    let dt = a.at.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64());
    let ease = |shown: Option<f64>, goal: Option<f64>, near: f64| goal.map(|g| shown.map_or(g, |v| motion::toward(v, g, dt, near)));
    let needle = ease(a.needle, m.brightness(), 0.3);
    let focus = (m.cur() == Some(FlowStep::Focus)).then(|| m.focus_meter().0);
    let meter = ease(a.meter, focus, 0.002);
    let goal = f64::from(m.tune.bar.frac);
    let bar = if a.bar.0 == m.tune.bar_no { (a.bar.0, motion::bar(a.bar.1, goal, dt)) } else { (m.tune.bar_no, 0.0) };
    let far = |v: Option<f64>, g: Option<f64>| v.zip(g).is_some_and(|(v, g)| v != g);
    Anim { at: Some(now), needle, meter, bar, moving: far(needle, m.brightness()) || far(meter, focus) || (goal - bar.1 > 0.004) }
}

pub fn message_y(l: &Lay) -> f32 {
    l.rail.center().y.round()
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowAt {
    pub bg: Rect,
    pub y: f32,
    pub subs: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub count: Pos2,
    pub rows: Vec<RowAt>,
    pub next_y: f32,
    pub main: Rect,
    pub skip: Rect,
    pub body: Rect,
}

pub fn side_layout(l: &Lay, subs: &[usize], main: bool, skip: bool) -> Side {
    let s = l.side;
    let (pitch, half, sub) = (l.s(50.0, 28.0), l.s(23.0, 13.0), l.s(34.0, 21.0));
    let mut y = s.top() + l.s(71.0, 42.0);
    let mut rows = vec![];
    for n in subs {
        let subs_y: Vec<f32> = (0..*n).map(|i| y + l.s(38.0, 23.0) + i as f32 * sub).collect();
        let grow = if *n > 0 { *n as f32 * sub + l.s(6.0, 4.0) } else { 0.0 };
        rows.push(RowAt { bg: Rect::from_min_max(pos2(s.left(), y - half), pos2(s.right(), y + half + grow)), y, subs: subs_y });
        y += pitch + grow;
    }
    let skip_r = Rect::from_min_max(pos2(s.right() - l.s(132.0, 84.0), s.bottom() - l.s(38.0, 40.0)), s.max);
    let main_x = if skip { skip_r.left() - l.s(16.0, 10.0) } else { s.right() };
    let main_r = Rect::from_min_max(pos2(s.left(), s.bottom() - l.s(56.0, 44.0)), pos2(main_x, s.bottom()));
    let bottom = if main { main_r.top() } else if skip { skip_r.top() } else { s.bottom() };
    let body = Rect::from_min_max(pos2(s.left(), y - half), pos2(s.right(), bottom.max(y - half)));
    Side { count: pos2(s.left() + l.s(13.0, 8.0), s.top() + l.s(17.0, 12.0)), rows, next_y: y, main: main_r, skip: skip_r, body }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensAt {
    pub form: Form,
    pub r: f32,
    pub cx: f32,
    pub top: f32,
    pub caption: Option<f32>,
    pub hint: f32,
    pub pitch: f32,
}

pub fn aperture_at(l: &Lay, body: Rect, big: bool, hints: usize) -> LensAt {
    let pitch = l.s(30.0, 20.0);
    let foot = if hints > 0 { l.s(30.0, 19.0) + (hints - 1) as f32 * pitch + l.s(15.0, 10.0) } else { 0.0 };
    let head = if big { l.s(43.0, 26.0) } else { l.s(25.0, 10.0) };
    let room = |h: f32| (body.height() - h - foot).max(1.0);
    let left = body.left() + if big { 12.0 } else { 33.0 } * l.k;
    let least = (paint::DIGIT_MIN / paint::DIGIT).ceil();
    let wide = (body.right() - left - 84.0) / (1.0 + paint::NAME_X);
    let r = ((if big { 160.0 } else { 142.0 }) * l.k).max(least).min(room(head) / paint::lens_height(Which::Aperture, Form::Full)).min(wide);
    let done = |form: Form, r: f32, cx: f32, head: f32, caption: bool| {
        let top = body.top() + head;
        let hint = top + r * paint::lens_height(Which::Aperture, form) + l.s(30.0, 19.0);
        LensAt { form, r, cx, top, caption: caption.then(|| body.top() + l.s(22.0, 13.0)), hint, pitch }
    };
    if !paint::too_small(r) {
        return done(Form::Full, r, left + r, head, big);
    }
    let h = paint::lens_height(Which::Aperture, Form::Short);
    let fit = |head: f32| (room(head) / h).min((body.width() - 1.0) / 2.45).min(190.0 * l.k);
    let (with, without) = (fit(head), fit(6.0));
    let caption = big && !paint::too_small(with);
    let r = if caption { with } else { without };
    done(Form::Short, r, body.left() + 1.03 * r + 1.0, if caption { head } else { 6.0 }, caption)
}

pub fn focus_at(l: &Lay, room: Rect) -> (Form, f32, f32, f32) {
    let full = paint::lens_height(Which::Focus, Form::Full);
    let note = 10.0 * l.f(17.0, 13.0);
    let r = (104.0 * l.k).min(room.height() / full).min((room.width() - 24.0 * l.k - note) / (1.0 + paint::NAME_X));
    if r >= 66.0 {
        return (Form::Full, r, room.left() + 24.0 * l.k + r, room.top());
    }
    let h = paint::lens_height(Which::Focus, Form::Short);
    let r = (room.height() / h).min((room.width() - note - 6.0) / (1.05 + paint::NAME_X)).clamp(20.0, 104.0);
    (Form::Short, r, room.left() + 1.05 * r, room.top() + ((room.height() - h * r) / 2.0).max(0.0))
}

pub fn loupe_rect(l: &Lay) -> Rect {
    let bottom = l.side.bottom() - l.s(56.0, 46.0);
    Rect::from_min_max(pos2(l.side.left(), bottom - l.s(156.0, 84.0)), pos2(l.side.right(), bottom))
}

pub fn loupe_uv(c: Option<[f64; 2]>, w: f64, h: f64, aspect: f64) -> Rect {
    let (cw, ch) = (280.0 / 1024.0, 280.0 / 1024.0 * w / h / aspect);
    let c = c.map_or([0.5, 0.5], |c| [c[0] / w, c[1] / h]);
    let x = (c[0] - cw / 2.0).clamp(0.0, 1.0 - cw);
    let y = (c[1] - ch / 2.0).clamp(0.0, (1.0 - ch).max(0.0));
    Rect::from_min_size(pos2(x as f32, y as f32), vec2(cw as f32, ch as f32))
}

const STAND_W: f32 = 118.0;

pub fn photo_rect(l: &Lay, body: Rect, aspect: f32) -> Rect {
    let top = body.top() + l.s(61.0, 32.0);
    let w = (440.0 * l.k).min(body.width() - STAND_W * l.k);
    let h = (w / aspect).min(body.bottom() - l.s(14.0, 8.0) - top).max(1.0).floor();
    Rect::from_min_size(pos2(body.left(), top), vec2((h * aspect).round(), h))
}

pub fn pair(live: &Quad, goal: &Quad) -> [([f64; 2], [f64; 2]); 4] {
    live.map(|a| {
        let far = |b: &[f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        (a, *goal.iter().min_by(|p, q| far(p).total_cmp(&far(q))).unwrap_or(&a))
    })
}

fn centre(q: &Quad) -> [f64; 2] {
    [q.iter().map(|p| p[0]).sum::<f64>() / 4.0, q.iter().map(|p| p[1]).sum::<f64>() / 4.0]
}

pub fn fit_line(room: f32, size: f32, least: f32, widths: impl Fn(f32) -> (f32, f32, f32)) -> (f32, bool, bool) {
    let dot = 30.0 / 34.0;
    let need = |s: f32, pre: bool, post: bool| {
        let (a, b, c) = widths(s);
        let part = |w: f32, on: bool| if on && w > 0.0 { w + dot * s } else { 0.0 };
        part(a, pre) + b + part(c, post)
    };
    for (pre, post) in [(true, true), (true, false), (false, false)] {
        let mut s = size;
        while s >= least {
            if need(s, pre, post) <= room {
                return (s, pre, post);
            }
            s -= 1.0;
        }
    }
    (least, false, false)
}

pub fn show(ctx: &egui::Context, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let mut acts = vec![];
    let now = f.now;
    let live = s.doctor.flow.m.open;
    if live {
        let info = f.backend.cam_info();
        let mut tick = vec![Msg::Tick { now, cam: Cam { brightness: info.and_then(|i| i.brightness), fps: info.and_then(|i| i.fps) } }];
        if view::holding(f.st) && !s.inspect.capturing {
            tick.push(Msg::Held);
        }
        apply(&mut s.doctor.flow, tick, &mut acts);
        s.doctor.flow.anim = step(&s.doctor.flow.anim, &s.doctor.flow.m, now);
    } else if !fading(&s.doctor.flow.m, now) {
        return acts;
    }
    let (m, anim) = (&s.doctor.flow.m, s.doctor.flow.anim);
    let opacity = match (live, m.opened_at, m.closed_at) {
        (true, Some(t), _) => motion::fade(motion::ms_since(t, now)),
        (false, _, Some(t)) => 1.0 - motion::fade(motion::ms_since(t, now)),
        _ => 1.0,
    };
    let mut out = vec![];
    let screen = ctx.content_rect();
    let l = popup_layout(screen);
    let area = egui::Area::new(egui::Id::unique("doctor_flow")).order(egui::Order::Foreground).fixed_pos(screen.min).fade_in(false).interactable(live).show(ctx, |ui| {
        if live {
            widgets::modal(ui);
            ui.allocate_rect(screen, Sense::hover());
        }
        ui.set_opacity(opacity as f32);
        ui.painter().rect_filled(screen, 0.0, SHADE);
        ui.painter().rect_filled(l.popup, 0.0, theme::PANEL);
        header(ui, &l, now, &mut out);
        message(ui, &l, &model::say(m, now), m, now);
        let tex = picture(ui, &l, m, &anim, f);
        side(ui, &l, m, &anim, tex.as_ref(), f, &mut out);
        ui.painter().rect_stroke(l.popup, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
    });
    if !live {
        return acts;
    }
    ctx.move_to_top(area.response.layer_id);
    if out.iter().any(|m| matches!(m, Msg::Close { .. })) && s.doctor.flow.m.phase == Phase::End {
        s.tab = Tab::Inspect;
    }
    apply(&mut s.doctor.flow, out, &mut acts);
    acts
}

fn text_w(ui: &egui::Ui, text: &str, f: egui::FontId) -> f32 {
    if text.is_empty() { 0.0 } else { widgets::galley(ui, text, f, theme::FG, f32::INFINITY).size().x }
}

fn left(ui: &egui::Ui, x: f32, y: f32, x1: f32, text: &str, f: egui::FontId, least: f32, color: Color32) {
    let mut f = f;
    while f.size > least && text_w(ui, text, f.clone()) > x1 - x {
        f.size = (f.size - 0.5).max(least);
    }
    let h = 0.9 * f.size;
    label(ui, Rect::from_min_max(pos2(x, y - h), pos2(x1.max(x + 1.0), y + h)), text, f, color, Align2::LEFT_CENTER);
}

fn header(ui: &mut egui::Ui, l: &Lay, now: Instant, out: &mut Vec<Msg>) {
    let r = l.head;
    ui.painter().rect_filled(Rect::from_min_max(pos2(l.popup.left(), r.bottom()), pos2(l.popup.right(), r.bottom() + 1.0)), 0.0, theme::LINE);
    if button(ui, l.close, old::EASY_CLOSE_TEXT, &Look::default().size(l.f(16.0, 13.0))).clicked() {
        out.push(Msg::Close { now });
    }
    let title = theme::bold(l.f(22.0, 16.0));
    let x0 = l.popup.left() + l.pad;
    let w = text_w(ui, TITLE, title.clone());
    let end = l.close.left() - 12.0;
    left(ui, x0, r.center().y, end, TITLE, title.clone(), title.size, theme::FG);
    left(ui, x0 + w + l.s(22.0, 14.0), r.center().y + 1.0, end, model::SUB_TITLE, font(l.f(17.0, 13.0)), 12.0, theme::MUTED);
}

fn message(ui: &egui::Ui, l: &Lay, say: &Say, m: &Flow, now: Instant) {
    let p = ui.painter();
    let (x0, y) = (l.popup.left() + l.pad, message_y(l));
    let k = l.k.max(0.7);
    let c = pos2(x0 + 15.0 * k, y);
    let spin = m.opened_at.map_or(0.0, |t| motion::ms_since(t, now));
    match say.kind {
        Kind::Hand => {}
        Kind::Auto => paint::spinner(p, c, 14.0 * k, 4.0 * k, spin),
        Kind::Hold(q) => {
            paint::ring(p, c, 14.0 * k, 4.0 * k, paint::RING);
            paint::arc(p, c, 14.0 * k, 4.0 * k, -90.0, 360.0 * q, theme::NORMAL);
        }
        Kind::Done(t) => paint::tick(p, c, 15.0 * k, motion::check(t)),
        Kind::Warn => paint::warn(p, c, 15.5 * k),
        Kind::Error => paint::bad(p, c, 15.0 * k),
    }
    let x = if say.kind == Kind::Hand { x0 } else { x0 + 48.0 * k };
    let (bold, soft) = (|s: f32| theme::bold(s), |s: f32| font(s * 29.0 / 34.0));
    let room = l.popup.right() - l.pad - x;
    let widths = |s: f32| (text_w(ui, &say.pre, soft(s)), text_w(ui, &say.main, bold(s)), text_w(ui, &say.post, soft(s)));
    let (size, pre, post) = fit_line(room, l.f(34.0, 22.0), 18.0, widths);
    let mut x = x;
    let parts = [(&say.pre, false, pre), (&say.main, true, true), (&say.post, false, post)];
    for (i, (text, main, _)) in parts.into_iter().filter(|(t, _, on)| *on && !t.is_empty()).enumerate() {
        if i > 0 {
            p.circle_filled(pos2(x + 14.0 / 34.0 * size, y + 1.0), 2.8 / 34.0 * size, theme::MUTED);
            x += 30.0 / 34.0 * size;
        }
        let (f, col, dy) = if main { (bold(size), theme::FG, 0.0) } else { (soft(size), SOFT, 1.0) };
        let g = widgets::galley(ui, text, f, col, (l.popup.right() - l.pad - x).max(1.0) + 1.0);
        let (w, h) = (g.size().x, g.size().y);
        p.galley(pos2(x, y + dy - h / 2.0), g, col);
        x += w;
    }
}

fn picture(ui: &egui::Ui, l: &Lay, m: &Flow, anim: &Anim, f: &mut Frame) -> Option<(egui::TextureHandle, f32, f32)> {
    let r = l.pic;
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, Color32::from_gray(8));
    let (v, tex) = f.tex.camera(ui.ctx(), f.backend);
    let shown = match (v.img.clone(), tex) {
        (Some(img), Some(tex)) if !view::no_picture(f.st) => cam::fit_contain(img.w as f32, img.h as f32, r).map(|(ir, _)| (ir, tex, img.w as f32, img.h as f32)),
        _ => None,
    };
    let Some((ir, tex, w, h)) = shown else {
        p.text(r.center(), Align2::CENTER_CENTER, view::NO_PICTURE, font(l.f(19.0, 15.0)), theme::MUTED);
        return None;
    };
    p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    crate::gui::textures::drawn_hook(&p, ir, v.mark.as_ref());
    if m.lost.is_some() && m.phase != Phase::Card {
        return Some((tex, w, h));
    }
    let k = ir.width() / doctor_size::BASE_W;
    let track = paint::track(ir);
    let dim = || paint::shade(&p, ir, 150.0 * track.k);
    let p = p.with_clip_rect(ir);
    let gauge = |aim: bool| {
        dim();
        if let Some(v) = anim.needle.or(m.brightness()) {
            paint::bright_gauge(&p, &track, v, m.from, aim);
        }
    };
    match (m.phase, m.cur()) {
        (Phase::Card, _) => {
            let s = ir.width() / w;
            for a in &m.areas {
                let pts: Vec<Pos2> = a.iter().map(|q| pos2(ir.left() + q[0] as f32 * s, ir.top() + q[1] as f32 * s)).collect();
                p.add(Shape::closed_line(pts.clone(), Stroke::new((6.0 * k).max(4.0), Color32::from_black_alpha(110))));
                p.add(Shape::closed_line(pts, Stroke::new((3.0 * k).max(2.0), paint::GLARE)));
            }
        }
        (Phase::Steps, Some(FlowStep::Place)) if m.dark_place() => gauge(false),
        (Phase::Steps, Some(FlowStep::Place)) => place(&p, ir, m, size_model::guide_of(f.st).as_ref(), w, l),
        (Phase::Steps, Some(FlowStep::Aperture)) if m.advice.is_some() => {
            if matches!(m.advice, Some(Advice::Set { .. })) {
                paint::shade(&p, ir, 70.0 * track.k);
                paint::photo_note(&p, &track, model::LATER_NOTE);
            }
        }
        (Phase::Steps, Some(FlowStep::Focus)) => {
            dim();
            let uv = loupe_uv(m.zoom(), w as f64, h as f64, (loupe_rect(l).width() / loupe_rect(l).height()) as f64);
            let at = Rect::from_min_max(ir.lerp_inside(uv.min.to_vec2()), ir.lerp_inside(uv.max.to_vec2()));
            p.rect_stroke(at, 0.0, Stroke::new(3.5, Color32::from_black_alpha(110)), StrokeKind::Middle);
            p.rect_stroke(at, 0.0, Stroke::new(1.6, Color32::from_white_alpha(235)), StrokeKind::Middle);
            paint::tag(&p, ir, pos2(at.left(), at.top() - 16.0 * track.k), "크게 본 곳", l.f(15.0, 12.0), false);
            let (len, mark, best) = m.focus_meter();
            paint::focus_meter(&p, &track, anim.meter.unwrap_or(len), mark, best);
        }
        (Phase::Steps, Some(FlowStep::Tune)) => gauge(m.tune.doing != Doing::Dark),
        _ => {}
    }
    Some((tex, w, h))
}

fn place(p: &egui::Painter, ir: Rect, m: &Flow, g: Option<&Guide>, frame_w: f32, l: &Lay) {
    let look = m.look.as_ref();
    let placed = look.map_or(Placed::None, |l| l.placed);
    let ok = placed == Placed::In;
    let w = look.map(|l| l.w as f32).filter(|w| *w > 0.0).unwrap_or(frame_w);
    let s = ir.width() / w;
    let to = |v: [f64; 2]| pos2(ir.left() + v[0] as f32 * s, ir.top() + v[1] as f32 * s);
    let Some(goal) = look.and_then(|l| l.goal).or(g.map(|g| frame::no_fit(&g.bx, HEIGHT_FALLBACK_E))) else { return };
    let live = look.and_then(|l| l.live);
    let (thick, thin, thick_sh, thin_sh) = doctor_size::widths(ir.width());
    let col = if ok { theme::NORMAL } else { Color32::WHITE };
    let marks = frame::brackets(&goal, frame::ARM * f64::from(w) / 1024.0).map(|b| b.map(to).to_vec());
    let quad = live.map(|q| q.map(to).to_vec());
    if let Some(q) = &quad {
        p.add(Shape::closed_line(q.clone(), Stroke::new(thin_sh, doctor_size::SHADOW)));
    }
    for b in &marks {
        p.add(Shape::line(b.clone(), Stroke::new(thick_sh, doctor_size::SHADOW)));
    }
    if let Some(q) = &quad {
        if ok {
            p.add(Shape::closed_line(q.clone(), Stroke::new(thin, col)));
        } else {
            let mut round = q.clone();
            round.push(q[0]);
            p.extend(Shape::dashed_line(&round, Stroke::new(thin, Color32::WHITE), 14.0, 9.0));
        }
    }
    for b in marks {
        paint::line(p, b, thick, col);
    }
    if ok {
        return;
    }
    let k = (ir.width() / doctor_size::BASE_W).max(0.7);
    let size = l.f(15.0, 12.0);
    let top = |q: &[Pos2]| q.iter().copied().min_by(|a, b| (a.x + a.y).total_cmp(&(b.x + b.y))).unwrap_or(ir.min);
    let g0 = top(&goal.map(to));
    paint::tag(p, ir, pos2(g0.x - 2.0, g0.y - 22.0 * k), "맞출 틀", size, false);
    let (Some(live), Some(quad)) = (live, quad) else { return };
    let q1 = if placed == Placed::Big {
        let mut top = quad.clone();
        top.sort_by(|a, b| a.y.total_cmp(&b.y));
        pos2((top[0].x + top[1].x) / 2.0, (top[0].y + top[1].y) / 2.0)
    } else {
        quad.iter().copied().max_by(|a, b| (a.x - a.y).total_cmp(&(b.x - b.y))).unwrap_or(ir.min)
    };
    paint::tag(p, ir, pos2(q1.x - 8.0 * k, q1.y + 22.0 * k), "지금 부품", size, true);
    match placed {
        Placed::Shift { .. } => {
            let (a, b) = (to(centre(&live)), to(centre(&goal)));
            if (b - a).length() > 1.0 {
                let from = a + vec2(0.0, 150.0 * k);
                paint::arrow_shadowed(p, from, from + (b - a).normalized() * 130.0 * k, 7.0 * k, 26.0 * k);
            }
        }
        Placed::Small | Placed::Big => {
            for (a, b) in pair(&live, &goal).map(|(a, b)| (to(a), to(b))) {
                if (b - a).length() > 18.0 {
                    let u = (b - a).normalized();
                    paint::arrow_shadowed(p, a + u * 4.0, b - u * 7.0, 3.6 * k, 13.0 * k);
                }
            }
        }
        _ => {}
    }
}

fn dot(p: &egui::Painter, c: Pos2, r: f32, d: Dot, spin: f64) {
    match d {
        Dot::Later => paint::ring(p, c, r, 2.0, paint::RING),
        Dot::Run => paint::spinner(p, c, r, (r * 0.28).max(2.2), spin),
        Dot::Hand => {
            paint::ring(p, c, r, (r * 0.27).max(2.4), Color32::WHITE);
            p.circle_filled(c, 0.41 * r, Color32::WHITE);
        }
        Dot::Bad => paint::bad(p, c, r),
        Dot::Tick(t) => paint::tick(p, c, r * (1.0 + 0.36 * motion::check(t) as f32), motion::check(t)),
        Dot::Done => paint::tick(p, c, r, 1.0),
        Dot::Skipped => paint::skipped(p, c, r),
    }
}

fn steps(ui: &egui::Ui, l: &Lay, s: &Side, lines: &[StepLine], m: &Flow, anim: &Anim, spin: f64) {
    let p = ui.painter();
    let num = format!("{} / {}", model::number(m), flow::FLOW.len());
    let big = theme::bold(l.f(28.0, 18.0));
    let w = text_w(ui, &num, big.clone());
    left(ui, s.count.x, s.count.y, l.side.right(), &num, big.clone(), big.size, theme::FG);
    left(ui, s.count.x + w + l.s(10.0, 7.0), s.count.y + 2.0 * l.k, l.side.right(), "단계", font(l.f(19.0, 13.0)), 13.0, SOFT);
    let (dot_x, name_x, right_x) = (l.side.left() + l.s(24.0, 16.0), l.side.left() + l.s(52.0, 34.0), l.side.right() - l.s(18.0, 10.0));
    for (line, at) in lines.iter().zip(&s.rows) {
        let tick = matches!(line.dot, Dot::Tick(_));
        if tick {
            p.rect(at.bg, 8.0, paint::TICK_BG, Stroke::new(1.5, theme::NORMAL), StrokeKind::Inside);
        } else if matches!(line.dot, Dot::Run | Dot::Hand | Dot::Bad) {
            p.rect_filled(at.bg, 8.0, theme::PANEL2);
        }
        dot(p, pos2(dot_x, at.y), l.s(11.0, 8.0), line.dot, spin);
        let color = match line.dot {
            Dot::Later => LATER,
            Dot::Skipped => theme::MUTED,
            _ => theme::FG,
        };
        let small = l.f(16.0, 12.0);
        let mut end = right_x;
        match &line.right {
            Right::None => {}
            Right::Text(t) => {
                let (f, c) = if tick { (theme::bold(l.f(18.0, 13.0)), GREEN_TEXT) } else { (font(small), if line.dot == Dot::Later { Color32::from_gray(96) } else { theme::MUTED }) };
                end -= text_w(ui, t, f.clone());
                p.text(pos2(right_x, at.y + 1.0), Align2::RIGHT_CENTER, t, f, c);
            }
            Right::Bright { v, saved } => {
                let t = if *saved { format!("{} · 저장됨", v.round() as i64) } else { format!("{}", v.round() as i64) };
                end -= text_w(ui, &t, font(small));
                p.text(pos2(right_x, at.y + 1.0), Align2::RIGHT_CENTER, t, font(small), theme::MUTED);
                let (gap, name) = (l.s(16.0, 10.0), text_w(ui, line.step.name(), theme::bold(l.f(21.0, 14.0))));
                let w = l.s(110.0, 70.0).min(end - gap - 9.0 - name_x - name).max(40.0);
                paint::mini_bright(p, end - gap, at.y, w, *v);
                end -= w + gap;
            }
        }
        left(ui, name_x, at.y, end - 8.0, line.step.name(), theme::bold(l.f(21.0, 14.0)), 12.0, color);
        for (sub, y) in line.sub.iter().zip(&at.subs) {
            dot(p, pos2(l.side.left() + l.s(64.0, 42.0), *y), l.s(8.0, 6.0), sub.dot, spin + 120.0);
            let run = sub.dot == Dot::Run;
            let (f, c) = match sub.dot {
                Dot::Run => (theme::bold(l.f(18.0, 13.0)), theme::FG),
                Dot::Later => (font(l.f(18.0, 13.0)), Color32::from_gray(110)),
                _ => (font(l.f(18.0, 13.0)), SOFT),
            };
            let mut end = right_x;
            if !sub.fact.is_empty() {
                end -= text_w(ui, &sub.fact, font(small)) + 8.0;
                p.text(pos2(right_x, *y), Align2::RIGHT_CENTER, &sub.fact, font(small), if sub.dot == Dot::Bad { paint::RED_TEXT } else { theme::MUTED });
            }
            if sub.bar.is_some() && run {
                let name_end = l.side.left() + l.s(86.0, 56.0) + text_w(ui, sub.name, f.clone()) + 10.0;
                let (w, h) = (l.s(160.0, 84.0).min(right_x - name_end).max(40.0), l.s(6.0, 5.0));
                let bar = Rect::from_min_size(pos2(right_x - w, (*y - h / 2.0).round()), vec2(w, h));
                p.rect_filled(bar, h / 2.0, Color32::from_gray(80));
                let full = Rect::from_min_size(bar.min, vec2(w * anim.bar.1.clamp(0.0, 1.0) as f32, h));
                if full.width() >= 1.0 {
                    p.rect_filled(full, h / 2.0, Color32::WHITE);
                    paint::sheen(p, full, spin, 24.0 * l.k);
                }
                end -= w + 8.0;
            }
            left(ui, l.side.left() + l.s(86.0, 56.0), *y, end, sub.name, f, 11.0, c);
        }
    }
}

fn hints(ui: &egui::Ui, l: &Lay, mut y: f32, pitch: f32, lines: &[String]) {
    for t in lines {
        ui.painter().circle_filled(pos2(l.side.left() + l.s(8.0, 5.0), y), 2.5 * l.k.max(0.7), theme::MUTED);
        left(ui, l.side.left() + l.s(22.0, 14.0), y, l.side.right(), t, font(l.f(17.0, 13.0)), 11.0, SOFT);
        y += pitch;
    }
}

fn side(ui: &mut egui::Ui, l: &Lay, m: &Flow, anim: &Anim, tex: Option<&(egui::TextureHandle, f32, f32)>, f: &mut Frame, out: &mut Vec<Msg>) {
    let now = f.now;
    let lines = model::lines(m, now);
    let b: Buttons = model::buttons(m);
    let s = side_layout(l, &lines.iter().map(|l| l.sub.len()).collect::<Vec<_>>(), b.main.is_some(), b.skip);
    let spin = m.opened_at.map_or(0.0, |t| motion::ms_since(t, now));
    steps(ui, l, &s, &lines, m, anim, spin);
    let red = m.lost.as_ref().is_some_and(|l| !l.wait) || (m.cur() == Some(FlowStep::Prepare) && lines[0].sub.first().is_some_and(|s| s.dot == Dot::Bad));
    let p = ui.painter().clone();
    match (m.phase, m.cur()) {
        (Phase::Card, _) if m.cleared => {}
        (Phase::Card, _) => card(ui, l, s.next_y),
        (Phase::End, _) => {
            left(ui, l.side.left() + l.s(12.0, 8.0), s.next_y + l.s(26.0, 14.0), l.side.right(), &m.date, mono(l.f(17.0, 13.0)), 12.0, theme::MUTED);
        }
        _ if red => {
            let (x, y) = (l.side.left(), s.next_y + 2.0);
            paint::spinner(&p, pos2(x + l.s(12.0, 8.0), y), l.s(8.0, 6.0), 2.5, spin);
            left(ui, x + l.s(32.0, 22.0), y + 1.0, l.side.right(), model::RESUME_TEXT, font(l.f(17.0, 13.0)), 12.0, SOFT);
        }
        _ if m.lost.is_some() => {}
        (Phase::Steps, Some(step)) => help(ui, l, m, step, &s, tex, f),
        _ => {}
    }
    if let Some(main) = b.main {
        let mut look = Look::default().size(l.f(22.0, 16.0)).on(main.enabled).enabled(main.enabled);
        look.font = theme::bold(l.f(22.0, 16.0));
        if button(ui, s.main, &main.text, &look).clicked() {
            out.push(main.msg);
        }
    }
    if b.skip && button(ui, s.skip, model::skip_text(m), &Look::default().size(l.f(15.0, 13.0))).clicked() {
        out.push(Msg::Skip);
    }
    if b.skip {
        ui.painter().rect_stroke(s.skip, 2.0, Stroke::new(1.0, paint::RING), StrokeKind::Inside);
    }
}

fn help(ui: &egui::Ui, l: &Lay, m: &Flow, step: FlowStep, s: &Side, tex: Option<&(egui::TextureHandle, f32, f32)>, f: &mut Frame) {
    let p = ui.painter().clone();
    if step == FlowStep::Aperture || m.dark() {
        let lines = model::hints(m);
        match model::lens_ring(m) {
            Some((to, now)) => {
                let big = step == FlowStep::Aperture;
                let at = aperture_at(l, s.body, big, lines.len());
                if let Some(y) = at.caption {
                    let head = theme::bold(l.f(17.0, 13.0));
                    let w = text_w(ui, model::RING_HEAD, head.clone());
                    left(ui, l.side.left(), y, l.side.right(), model::RING_HEAD, head, 12.0, SOFT);
                    left(ui, l.side.left() + w + l.s(14.0, 9.0), y, l.side.right(), model::RING_NOTE, font(l.f(16.0, 12.0)), 11.0, SOFT);
                }
                paint::draw_lens(&p, &Lens { cx: at.cx, top: at.top, r: at.r, k: l.k, which: Which::Aperture, form: at.form, ring: to, spin: paint::spin_to(now, to), note: "고정 나사" });
                hints(ui, l, at.hint, at.pitch, &lines);
            }
            None => hints(ui, l, s.body.top() + l.s(34.0, 20.0), l.s(30.0, 20.0), &lines),
        }
        return;
    }
    match step {
        FlowStep::Place => {
            let Some(g) = size_model::guide_of(f.st).filter(|g| !g.photo.is_empty()) else { return };
            let tex = f.tex.get(ui.ctx(), f.backend, &g.photo);
            let got = tex.as_ref().map(|t| t.resolution()).map(|r| (r[0] as f64, r[1] as f64)).filter(|r| r.0 > 0.0 && r.1 > 0.0);
            let size = g.size.or(got).unwrap_or((4.0, 3.0));
            let r = photo_rect(l, s.body, (size.0 / size.1) as f32);
            let y = r.top() - l.s(22.0, 14.0);
            let head = theme::bold(l.f(17.0, 13.0));
            let w = text_w(ui, "이렇게 놓습니다", head.clone());
            left(ui, r.left(), y, l.side.right(), "이렇게 놓습니다", head, 12.0, SOFT);
            left(ui, r.left() + w + l.s(14.0, 9.0), y, l.side.right(), "몸통이 틀 안에 오게", font(l.f(16.0, 12.0)), 11.0, theme::MUTED);
            p.rect_filled(r, 0.0, Color32::BLACK);
            if let Some(t) = &tex {
                let at = widgets::image(ui, r, t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
                p.with_clip_rect(at).extend(doctor_size::thumb_shapes(&g.bx, at, size.0 as f32));
            }
            let placed = m.look.as_ref().map_or(Placed::None, |l| l.placed);
            if m.hold.is_none() && matches!(placed, Placed::None | Placed::OtherFace | Placed::Turn) {
                p.rect_stroke(r.expand(2.0), 0.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Middle);
            }
            let k = (r.height() / 330.0).min((l.side.right() - r.right() - 18.0 * l.k) / 100.0);
            if matches!(placed, Placed::Small | Placed::Big) && k > 0.3 {
                paint::stand(&p, pos2(r.right() + 18.0 * l.k, r.top() + (r.height() - 194.0 * k) / 2.0), k, placed == Placed::Small);
            }
        }
        FlowStep::Focus => {
            let q = loupe_rect(l);
            let y = q.top() - l.s(20.0, 12.0);
            let room = Rect::from_min_max(pos2(l.side.left(), s.rows.last().map_or(s.body.top(), |r| r.bg.bottom()) + l.s(17.0, 8.0)), pos2(l.side.right(), y - l.s(14.0, 10.0)));
            let (form, r, cx, top) = focus_at(l, room);
            let still = matches!(m.peak.state(), crate::doctor::flow::focus::FocusState::AtBest | crate::doctor::flow::focus::FocusState::Held);
            let (spin, note) = if still { (Spin::No, "고정 나사") } else { (Spin::Both, "고정 나사를 먼저 풉니다") };
            paint::draw_lens(&p, &Lens { cx, top, r, k: l.k, which: Which::Focus, form, ring: model::focus_ring(m), spin, note });
            left(ui, q.left(), y, q.right(), "크게 본 화면", theme::bold(l.f(17.0, 13.0)), 12.0, SOFT);
            p.rect_filled(q, 0.0, Color32::BLACK);
            if let Some((t, w, h)) = tex {
                p.image(t.id(), q, loupe_uv(m.zoom(), *w as f64, *h as f64, (q.width() / q.height()) as f64), Color32::WHITE);
            }
        }
        _ => {}
    }
}

fn card(ui: &egui::Ui, l: &Lay, next_y: f32) {
    let p = ui.painter();
    let top = next_y + 6.0 * l.k;
    let r = Rect::from_min_size(pos2(l.side.left(), top), vec2(l.side.width(), l.s(138.0, 96.0)));
    p.rect(r, 8.0, paint::CARD, Stroke::new(1.5, theme::NONE), StrokeKind::Inside);
    let k = r.height() / 138.0;
    let (x, x1) = (r.left() + l.s(52.0, 34.0), r.right() - l.s(12.0, 8.0));
    paint::warn(p, pos2(r.left() + l.s(26.0, 17.0), top + 30.0 * k), l.s(12.0, 9.0));
    left(ui, x, top + 31.0 * k, x1, "빛 반사", theme::bold(l.f(20.0, 15.0)), 13.0, theme::FG);
    for (y, t) in [(68.0, "나사가 테두리 안에 들면 나사의 흰 펜 선을 읽기 어렵습니다"), (98.0, "조명 방향을 바꾸면 테두리가 줄어듭니다 (화면에 바로 보입니다)")] {
        left(ui, x, top + y * k, x1, t, font(l.f(17.0, 13.0)), 11.0, SOFT);
    }
}

#[cfg(test)]
#[path = "doctor_flow_tests.rs"]
mod tests;
