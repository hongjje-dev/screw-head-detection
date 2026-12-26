//! 설치 점검 창을 그린다.
//! 단계의 진행 줄, 카메라 화면, 옆 칸, 끝 화면이 있다.

use super::doctor_model::{self as model, Doc, Mark, Msg, Row, Sub, Tone};
use super::doctor_size as size_view;
use super::doctor_size_model::{self as size_model, Guide};
use super::inspect::{layout as cam, view};
use super::records::widgets::{self, Look, button, font, label, mono};
use super::doctor_flow;
use super::tuning::{easy, model as old};
use super::{Action, Frame, Reply, Tab, UiState, theme};
use crate::doctor::{Light, Mode, STEPS, Step, mode_of};
use crate::store::Py;
use crate::tuning_fit::Dot;
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Ui {
    pub m: Doc,
    pub start: bool,
    pub flow: doctor_flow::Ui,
}

pub fn entry(st: &Py) -> Option<Mode> {
    mode_of(st.at("settings").at(crate::settings::SETUP_CHECK_KEY).as_str())
}

fn request_id() -> egui::Id {
    egui::Id::unique("doctor_open_request")
}

pub fn request_open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(request_id(), true));
}

pub fn take_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(request_id())).unwrap_or(false)
}

fn apply(u: &mut Ui, msgs: Vec<Msg>, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (m, a) = model::update(std::mem::take(&mut u.m), msg);
        u.m = m;
        acts.extend(a);
    }
}

pub fn is_open(s: &UiState) -> bool {
    s.doctor.m.open || doctor_flow::is_open(s)
}

pub fn open(s: &mut UiState, st: &Py) -> Vec<Action> {
    let mut acts = vec![];
    if let Some(mode) = entry(st) {
        if doctor_flow::wanted(st) {
            return doctor_flow::open(s, mode);
        }
        apply(&mut s.doctor, vec![Msg::Open { mode, now: Instant::now() }], &mut acts);
    }
    acts
}

pub fn close(s: &mut UiState) -> Vec<Action> {
    if doctor_flow::is_open(s) {
        return doctor_flow::close(s);
    }
    let mut acts = vec![];
    if s.doctor.m.welcome.is_some() {
        s.tab = Tab::Inspect;
    }
    apply(&mut s.doctor, vec![Msg::Close], &mut acts);
    acts
}

pub fn on_reply(s: &mut UiState, r: &Reply) -> bool {
    let path = r.action.path.as_str();
    if doctor_flow::is_open(s) && super::doctor_flow_model::mine(path) {
        if let Some((mode, body)) = doctor_flow::on_reply(s, r) {
            let now = Instant::now();
            apply(&mut s.doctor, vec![Msg::Open { mode, now }, Msg::Reply { path: model::OPEN.to_string(), body, now }], &mut vec![]);
        }
        return true;
    }
    let mine = path.starts_with(model::PREFIX);
    let shared = s.doctor.m.open && matches!(path, old::EASY_START | old::EASY_STATE | old::EASY_STOP | old::EASY_UNDO | old::EASY_RELEASE);
    if !mine && !shared {
        return false;
    }
    let mut acts = vec![];
    apply(&mut s.doctor, vec![Msg::Reply { path: path.to_string(), body: r.body.clone(), now: Instant::now() }], &mut acts);
    true
}

pub fn wake(s: &UiState, now: Instant) -> Option<Duration> {
    if doctor_flow::is_open(s) {
        return doctor_flow::wake(s, now);
    }
    model::wake(&s.doctor.m, now)
}

pub const SHADE: Color32 = Color32::from_black_alpha(220);
pub const MAX_H: f32 = 1100.0;
pub const ITEM_MIN: f32 = 18.0;

fn sz(k: f32, v: f32, min: f32) -> f32 {
    (v * k).round().max(min)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lay {
    pub k: f32,
    pub pad: f32,
    pub popup: Rect,
    pub head: Rect,
    pub close: Rect,
    pub rail: Rect,
    pub cells: [Rect; 6],
    pub nodes: [Pos2; 6],
    pub node_r: f32,
    pub ring_r: f32,
    pub name_y: f32,
    pub sub_y: f32,
    pub count: Rect,
    pub pic: Rect,
    pub side: Rect,
    pub xin: f32,
    pub t: Rect,
    pub line: Rect,
    pub c: Rect,
    pub bar: Rect,
    pub a: Rect,
    pub a_left: Rect,
    pub a_right: Rect,
    pub err: Rect,
    pub next: Rect,
}

impl Lay {
    pub fn s(&self, v: f32, min: f32) -> f32 {
        sz(self.k, v, min)
    }

    pub fn f(&self, v: f32, min: f32) -> f32 {
        (v * self.k).max(min)
    }
}

pub fn popup_layout(screen: Rect) -> Lay {
    let (w, h) = (screen.width(), screen.height());
    let m = (0.10 * (h - 480.0)).round().clamp(12.0, 64.0);
    let ph0 = (h - 2.0 * m).min(MAX_H);
    let k = (ph0 / 960.0).clamp(0.6, 1.0);
    let s = |v: f32, min: f32| sz(k, v, min);
    let (pad, head_h, rail_h) = (s(24.0, 12.0), s(56.0, 40.0), s(108.0, 76.0));
    let pic_h = (((ph0 - head_h - 1.0 - rail_h - pad) / 3.0).floor() * 3.0).max(120.0);
    let pic_w0 = pic_h * 4.0 / 3.0;
    let side0 = s(560.0, 360.0);
    let pw = (w - 2.0 * m).floor().min(3.0 * pad + pic_w0 + side0);
    let side_w = (pw - 3.0 * pad - pic_w0).clamp(360.0, side0);
    let pic_w = (pw - 3.0 * pad - side_w).max(120.0);
    let ph = head_h + 1.0 + rail_h + pic_h + pad;
    let popup = Rect::from_min_size(pos2(screen.left() + ((w - pw) / 2.0).floor(), screen.top() + ((h - ph) / 2.0).floor().max(0.0)), vec2(pw, ph));
    let head = Rect::from_min_size(popup.min, vec2(pw, head_h));
    let inset = s(10.0, 6.0).min(((head_h - 28.0) / 2.0).floor());
    let close = Rect::from_min_max(pos2(popup.right() - pad - s(120.0, 88.0), head.top() + inset), pos2(popup.right() - pad, head.bottom() - inset));
    let rail = Rect::from_min_size(pos2(popup.left(), head.bottom() + 1.0), vec2(pw, rail_h));
    let node_y = rail.top() + s(34.0, 24.0);
    let (cells, nodes) = rail_cells(popup.left() + pad, close.left() - s(24.0, 12.0), rail, node_y);
    let node_r = s(16.0, 11.0);
    let count_h = s(20.0, 14.0);
    let count = Rect::from_min_max(pos2(close.left(), node_y - count_h), pos2(close.right(), node_y + count_h));
    let pic = Rect::from_min_size(pos2(popup.left() + pad, rail.bottom()), vec2(pic_w, pic_h));
    let side = Rect::from_min_max(pos2(pic.right() + pad, pic.top()), pos2(popup.right() - pad, pic.bottom()));
    let row = |y: f32, h: f32| Rect::from_min_max(pos2(side.left(), y), pos2(side.right(), y + h));
    let t = row(side.top(), s(48.0, 30.0));
    let line = row(t.bottom(), s(32.0, 22.0));
    let next = row(side.bottom() - s(56.0, 40.0), s(56.0, 40.0));
    let err = row(next.top() - s(28.0, 18.0), s(28.0, 18.0));
    let a = row(err.top() - s(64.0, 44.0), s(64.0, 44.0));
    let bar = row(a.top() - s(20.0, 14.0), s(20.0, 14.0));
    let c_top = (line.bottom() + s(16.0, 10.0)).min(bar.top());
    let c = row(c_top, bar.top() - c_top);
    let a_left = Rect::from_min_size(a.min, vec2(s(168.0, 110.0).min(a.width()), a.height()));
    let a_right = Rect::from_min_max(pos2((a_left.right() + s(12.0, 8.0)).min(a.right()), a.top()), a.max);
    Lay {
        k,
        pad,
        popup,
        head,
        close,
        rail,
        cells,
        nodes,
        node_r,
        ring_r: node_r + s(6.0, 4.0),
        name_y: rail.top() + s(70.0, 50.0),
        sub_y: rail.top() + s(91.0, 65.0),
        count,
        pic,
        side,
        xin: side.left() + s(28.0, 20.0),
        t,
        line,
        c,
        bar,
        a,
        a_left,
        a_right,
        err,
        next,
    }
}

fn rail_cells(x0: f32, x1: f32, rail: Rect, node_y: f32) -> ([Rect; 6], [Pos2; 6]) {
    let cw = (x1 - x0) / 6.0;
    let edge = |i: usize| (x0 + i as f32 * cw).round();
    let cells = std::array::from_fn(|i| Rect::from_min_max(pos2(edge(i), rail.top()), pos2(edge(i + 1), rail.bottom())));
    let nodes = std::array::from_fn(|i| pos2((x0 + (i as f32 + 0.5) * cw).round(), node_y));
    (cells, nodes)
}

pub fn welcome_rail(l: &Lay) -> Lay {
    let (cells, nodes) = rail_cells(l.popup.left() + l.pad, l.popup.right() - l.pad, l.rail, l.nodes[0].y);
    Lay { cells, nodes, ..*l }
}

pub fn check_parts(l: &Lay) -> (Rect, Rect) {
    let (b, inset) = (l.s(26.0, 18.0).min(l.a.height()), l.s(20.0, 12.0));
    let mark = Rect::from_min_size(pos2(l.a.left() + inset, (l.a.center().y - b / 2.0).round()), vec2(b, b));
    let left = (mark.right() + l.s(14.0, 10.0)).min(l.a.right());
    (mark, Rect::from_min_max(pos2(left, l.a.top()), pos2((l.a.right() - inset).max(left), l.a.bottom())))
}

pub fn undo_rect(l: &Lay, with_big: bool) -> Rect {
    if with_big { l.a_left } else { l.a }
}

pub fn focus_squares(l: &Lay) -> [(Rect, Rect); 2] {
    let cap = l.s(28.0, 18.0);
    let q = ((l.side.width() - l.s(12.0, 8.0)) / 2.0).min(l.c.height() - cap).max(40.0).floor();
    let top = l.c.bottom() - cap - q;
    [l.side.left(), l.side.right() - q].map(|x| (Rect::from_min_size(pos2(x, top), vec2(q, q)), Rect::from_min_size(pos2(x, top + q), vec2(q, cap))))
}

pub fn item_rows(l: &Lay, n: usize) -> Vec<Rect> {
    if n == 0 {
        return vec![];
    }
    let h = l.s(44.0, 28.0).min((l.c.height() / n as f32).floor()).max(ITEM_MIN);
    (0..n).map(|i| Rect::from_min_size(pos2(l.c.left(), l.c.top() + i as f32 * h), vec2(l.c.width(), h))).collect()
}

pub fn chip_row(l: &Lay) -> Rect {
    let h = l.s(56.0, 36.0).min(l.c.height());
    Rect::from_min_max(pos2(l.c.left(), l.c.bottom() - h), l.c.max)
}

pub fn chip_rects(r: Rect, n: usize, gap: f32) -> Vec<Rect> {
    if n == 0 {
        return vec![];
    }
    let w = ((r.width() - gap * (n - 1) as f32) / n as f32).max(1.0);
    (0..n).map(|i| Rect::from_min_size(pos2(r.left() + i as f32 * (w + gap), r.top()), vec2(w, r.height()))).collect()
}

pub fn sub_dots(l: &Lay, i: usize, n: usize) -> Vec<Pos2> {
    let pitch = l.s(12.0, 9.0);
    let n = n.min(((l.cells[i].width() - pitch) / pitch).max(0.0) as usize);
    (0..n).map(|j| pos2(l.nodes[i].x + (j as f32 - (n as f32 - 1.0) / 2.0) * pitch, l.sub_y)).collect()
}

pub fn green_runs(l: &Lay, lights: [Light; 6]) -> Vec<(f32, f32)> {
    let mut runs: Vec<(f32, f32)> = vec![];
    for i in 0..5 {
        if lights[i] != Light::Green || lights[i + 1] != Light::Green {
            continue;
        }
        let (a, b) = (l.nodes[i].x, l.nodes[i + 1].x);
        if let Some(last) = runs.last_mut().filter(|last| last.1 >= a) {
            last.1 = b;
        } else {
            runs.push((a, b));
        }
    }
    runs
}

pub fn light_color(l: Light) -> Color32 {
    easy::dot_color(match l {
        Light::Green => Dot::Green,
        Light::Yellow => Dot::Yellow,
        Light::Red => Dot::Red,
        Light::Grey => Dot::Grey,
    })
}

pub fn tone_color(t: Tone) -> Color32 {
    match t {
        Tone::Light(l) => light_color(l),
        Tone::Muted => theme::MUTED,
        Tone::Note => theme::NONE,
        Tone::Plain => theme::FG,
    }
}

fn line_color(l: Light) -> Color32 {
    match l {
        Light::Red => theme::ERROR,
        Light::Yellow => theme::NONE,
        Light::Green | Light::Grey => theme::MUTED,
    }
}

fn text_w(ui: &egui::Ui, text: &str, f: egui::FontId) -> f32 {
    widgets::galley(ui, text, f, theme::FG, f32::INFINITY).size().x
}

pub fn mark_ops(marks: &[Mark], at: egui::Pos2, scale: f32) -> Vec<cam::Op> {
    let p = |x: f64, y: f64| pos2(at.x + x as f32 * scale, at.y + y as f32 * scale);
    let rgb = |t: Tone| {
        let c = tone_color(t);
        [c.r(), c.g(), c.b()]
    };
    marks
        .iter()
        .map(|m| match *m {
            Mark::Ring { x, y, r, width, tone } => cam::Op::Ring { center: p(x, y), radius: (r as f32 * scale).max(1.0), width, rgb: rgb(tone) },
            Mark::Seg { a, b, width, tone } => cam::Op::Seg { a: p(a.0, a.1), b: p(b.0, b.1), width: (width * scale).max(2.0), rgb: rgb(tone) },
        })
        .collect()
}

pub fn show(ctx: &egui::Context, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    if doctor_flow::is_open(s) {
        return doctor_flow::show(ctx, s, f);
    }
    let mut acts = vec![];
    let mut tick = vec![Msg::Tick { now: f.now }];
    if view::holding(f.st) && !s.inspect.capturing {
        tick.push(Msg::Held);
    }
    apply(&mut s.doctor, tick, &mut acts);
    let mut out = vec![];
    let screen = ctx.content_rect();
    let l = popup_layout(screen);
    let area = egui::Area::new(egui::Id::unique("doctor_window")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        widgets::modal(ui);
        ui.allocate_rect(screen, Sense::hover());
        ui.painter().rect_filled(screen, 0.0, SHADE);
        ui.painter().rect_filled(l.popup, 0.0, theme::PANEL);
        let d = &s.doctor.m;
        if d.welcome.is_some() {
            welcome(ui, &l, d, f, &mut out);
        } else {
            steps(ui, &l, d, f, &mut out);
        }
        ui.painter().rect_stroke(l.popup, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
    });
    ctx.move_to_top(area.response.layer_id);
    if out.contains(&Msg::Start) || (out.contains(&Msg::Close) && s.doctor.m.welcome.is_some()) {
        s.tab = Tab::Inspect;
    }
    apply(&mut s.doctor, out, &mut acts);
    acts
}

fn steps(ui: &mut egui::Ui, l: &Lay, d: &Doc, f: &mut Frame, out: &mut Vec<Msg>) {
    let guide = size_model::guide_of(f.st);
    let mut rows = model::rows(d);
    if guide.is_some() {
        let i = Step::Height.index();
        rows[i] = size_model::row(d, rows[i].clone());
    }
    let at = d.cur().index();
    let (cam_ok, cam_label) = view::camera_label(f.st, f.backend.cam_name().as_deref());
    let (cam_light, cam_text) = model::head_camera(d, cam_ok, &cam_label);
    header(ui, l, Some((cam_light, cam_text.as_str())), out);
    let mut subs: Vec<Sub> = rows.iter().map(|r| model::sub(d, r)).collect();
    if guide.is_some() {
        subs[Step::Height.index()] = size_model::sub(d);
    }
    let (n, total) = model::progress(d);
    rail(ui, l, step_names(guide.is_some()), rows.each_ref().map(|r| r.light), Some(Now { at, subs: &subs, count: model::count_text(n, total) }), out);
    let live = picture(ui, l.pic, d, guide.is_some(), f);
    side(ui, l, d, &rows[at], live.as_ref(), guide.as_ref(), f, out);
    if !d.err.is_empty() {
        label(ui, Rect::from_min_max(pos2(l.xin, l.err.top()), l.err.max), &d.err, font(l.f(15.0, 13.0)), theme::ERROR, Align2::LEFT_CENTER);
    }
    let b = model::bottom(d);
    if button(ui, l.next, b.text, &Look::default().size(l.f(20.0, 16.0)).enabled(b.enabled).on(b.on && b.enabled)).clicked() {
        out.push(if b.finish { Msg::Finish } else { Msg::Next });
    }
}

fn header(ui: &mut egui::Ui, l: &Lay, cam: Option<(Light, &str)>, out: &mut Vec<Msg>) {
    let r = l.head;
    ui.painter().rect_filled(Rect::from_min_max(pos2(l.popup.left(), r.bottom()), pos2(l.popup.right(), r.bottom() + 1.0)), 0.0, theme::LINE);
    if button(ui, l.close, old::EASY_CLOSE_TEXT, &Look::default().size(l.f(15.0, 13.0))).clicked() {
        out.push(Msg::Close);
    }
    let title = theme::bold(l.f(20.0, 16.0));
    let x0 = l.popup.left() + l.pad;
    let room = (l.close.left() - 12.0 - x0).max(0.0);
    let tw = text_w(ui, model::TITLE, title.clone()).min(room);
    label(ui, Rect::from_min_max(pos2(x0, r.top()), pos2(x0 + tw, r.bottom())), model::TITLE, title, theme::FG, Align2::LEFT_CENTER);
    let Some((cam, cam_text)) = cam else { return };
    let dot = pos2(x0 + tw + 28.0, r.center().y);
    let text_r = Rect::from_min_max(pos2(dot.x + 14.0, r.top()), pos2(l.close.left() - 12.0, r.bottom()));
    if text_r.width() > 0.0 {
        let color = match cam {
            Light::Green => theme::NORMAL,
            Light::Red => theme::ERROR,
            Light::Yellow | Light::Grey => light_color(Light::Grey),
        };
        ui.painter().circle_filled(dot, 6.0, color);
        if !cam_text.is_empty() {
            label(ui, text_r, cam_text, font(l.f(15.0, 13.0)), theme::MUTED, Align2::LEFT_CENTER);
        }
    }
}

struct Now<'a> {
    at: usize,
    subs: &'a [Sub],
    count: String,
}

fn step_names(guide: bool) -> [&'static str; 6] {
    STEPS.map(|s| size_model::name(s, guide))
}

fn rail(ui: &mut egui::Ui, l: &Lay, names: [&'static str; 6], lights: [Light; 6], now: Option<Now>, out: &mut Vec<Msg>) {
    let hover: [bool; 6] = std::array::from_fn(|i| {
        if now.is_none() {
            return false;
        }
        let r = ui.allocate_rect(l.cells[i], Sense::CLICK);
        if r.clicked() {
            out.push(Msg::Go(STEPS[i]));
        }
        r.hovered()
    });
    let p = ui.painter().clone();
    let y = l.nodes[0].y;
    let band = |a: f32, b: f32, w: f32, c: Color32| p.rect_filled(Rect::from_min_max(pos2(a, (y - w / 2.0).floor()), pos2(b, (y - w / 2.0).floor() + w)), 0.0, c);
    band(l.nodes[0].x, l.nodes[5].x, 2.0, theme::DIM);
    for (a, b) in green_runs(l, lights) {
        band(a, b, l.s(4.0, 3.0), theme::NORMAL);
    }
    let size = l.f(15.0, 12.0);
    for (i, name) in names.into_iter().enumerate() {
        let (c, light) = (l.nodes[i], lights[i]);
        let on = now.as_ref().is_some_and(|n| n.at == i);
        if on {
            p.circle_filled(c, l.ring_r + 2.0, theme::PANEL);
            p.circle_stroke(c, l.ring_r, Stroke::new(2.0, theme::FG));
        } else {
            p.circle_filled(c, l.node_r + 3.0, theme::PANEL);
        }
        let num = (i + 1).to_string();
        if light == Light::Grey {
            p.circle_stroke(c, l.node_r - 1.0, Stroke::new(2.0, theme::DIM));
            p.text(c, Align2::CENTER_CENTER, num, mono(size), if on { theme::FG } else { theme::MUTED });
        } else {
            p.circle_filled(c, l.node_r, light_color(light));
            p.text(c, Align2::CENTER_CENTER, num, theme::mono_bold(size), theme::INV_FG);
        }
        let cell = l.cells[i];
        let name_r = Rect::from_min_max(pos2(cell.left() + 2.0, l.name_y - l.s(11.0, 9.0)), pos2(cell.right() - 2.0, l.name_y + l.s(11.0, 9.0)));
        let (name_f, color) = match &now {
            Some(_) if on => (theme::bold(l.f(16.0, 13.0)), theme::FG),
            Some(_) => (font(l.f(15.0, 13.0)), if hover[i] { theme::FG } else { theme::MUTED }),
            None => (font(l.f(15.0, 13.0)), theme::FG),
        };
        label(ui, name_r, name, name_f, color, Align2::CENTER_CENTER);
        match now.as_ref().and_then(|n| n.subs.get(i)) {
            Some(Sub::Num(text)) => {
                let h = l.s(9.0, 8.0);
                label(ui, Rect::from_min_max(pos2(cell.left() + 2.0, l.sub_y - h), pos2(cell.right() - 2.0, l.sub_y + h)), text, mono(l.f(13.0, 12.0)), theme::MUTED, Align2::CENTER_CENTER);
            }
            Some(Sub::Dots(dots)) => {
                for (at, light) in sub_dots(l, i, dots.len()).into_iter().zip(dots) {
                    p.circle_filled(at, l.s(4.0, 3.0), light_color(*light));
                }
            }
            Some(Sub::None) | None => {}
        }
    }
    if let Some(n) = &now {
        let (big, small) = n.count.split_at(n.count.find(' ').unwrap_or(n.count.len()));
        let mut job = egui::text::LayoutJob::default();
        job.append(big, 0.0, egui::TextFormat { font_id: theme::mono_bold(l.f(30.0, 20.0)), color: theme::FG, valign: egui::Align::BOTTOM, ..Default::default() });
        job.append(small, 0.0, egui::TextFormat { font_id: mono(l.f(18.0, 13.0)), color: theme::MUTED, valign: egui::Align::BOTTOM, ..Default::default() });
        let g = ui.painter().layout_job(job);
        let at = Align2::RIGHT_CENTER.align_size_within_rect(g.size(), l.count).min;
        p.galley(at, g, theme::FG);
    }
}

fn picture(ui: &mut egui::Ui, r: Rect, d: &Doc, guide: bool, f: &mut Frame) -> Option<egui::TextureHandle> {
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, Color32::BLACK);
    let (v, tex) = f.tex.camera(ui.ctx(), f.backend);
    let shown = match (v.img.clone(), tex) {
        (Some(img), Some(tex)) if !view::no_picture(f.st) => cam::fit_contain(img.w as f32, img.h as f32, r).map(|(ir, _)| (ir, tex)),
        _ => None,
    };
    let Some((ir, tex)) = shown else {
        p.text(r.center(), Align2::CENTER_CENTER, view::NO_PICTURE, font(20.0), theme::MUTED);
        return None;
    };
    p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    crate::gui::textures::drawn_hook(&p, ir, v.mark.as_ref());
    if guide && d.cur() == Step::Height {
        if let (Some(paint), Some(s)) = (size_model::paint(d), d.seen.as_ref()) {
            size_view::paint_camera(&p, ir, s.w as f32, &paint);
        }
        return Some(tex);
    }
    if let Some(w) = d.seen.as_ref().map(|s| s.w as f32).filter(|w| *w > 0.0) {
        let rgb = |v: [u8; 3]| Color32::from_rgb(v[0], v[1], v[2]);
        for op in mark_ops(&model::overlay(d), ir.min, ir.width() / w) {
            match op {
                cam::Op::Ring { center, radius, width, rgb: c } => {
                    p.circle_stroke(center, radius, Stroke::new(width, rgb(c)));
                }
                cam::Op::Seg { a, b, width, rgb: c } => {
                    p.line_segment([a, b], Stroke::new(width, rgb(c)));
                }
                cam::Op::Fill { .. } | cam::Op::Text { .. } => {}
            }
        }
    }
    Some(tex)
}

fn check_card(ui: &mut egui::Ui, l: &Lay, checked: bool, text: &str, enabled: bool) -> bool {
    let r = ui.allocate_rect(l.a, if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter().clone();
    p.rect_filled(l.a, 0.0, if enabled && r.hovered() { theme::HOVER } else { theme::PANEL2 });
    let (b, text_r) = check_parts(l);
    if checked {
        p.rect_filled(b, 2.0, if enabled { theme::INV_BG } else { Color32::from_gray(150) });
        let at = |x: f32, y: f32| pos2(b.left() + x * b.width(), b.top() + y * b.height());
        p.line(vec![at(0.22, 0.5), at(0.42, 0.75), at(0.8, 0.25)], Stroke::new(b.width() * 0.12, theme::INV_FG));
    } else {
        p.rect_stroke(b, 2.0, Stroke::new(2.0, if enabled { theme::FG } else { theme::DIM }), StrokeKind::Inside);
    }
    label(ui, text_r, text, theme::bold(l.f(20.0, 15.0)), if enabled { theme::FG } else { theme::MUTED }, Align2::LEFT_CENTER);
    let clicked = widgets::check_clicked(ui, &r);
    if clicked {
        r.surrender_focus();
    }
    widgets::outline(ui, ui.memory(|m| m.has_focus(r.id)), l.a);
    enabled && clicked
}

#[allow(clippy::too_many_arguments)]
fn side(ui: &mut egui::Ui, l: &Lay, d: &Doc, row: &Row, live: Option<&egui::TextureHandle>, guide: Option<&Guide>, f: &mut Frame, out: &mut Vec<Msg>) {
    let p = ui.painter().clone();
    let dot_x = l.side.left() + l.s(9.0, 6.0);
    p.circle_filled(pos2(dot_x, l.t.center().y), l.s(9.0, 6.0), light_color(row.light));
    let big = l.f(28.0, 18.0);
    let num_w = if row.num.is_empty() { 0.0 } else { text_w(ui, &row.num, theme::mono_bold(big)) + l.s(12.0, 8.0) };
    label(ui, Rect::from_min_max(pos2(l.xin, l.t.top()), pos2((l.t.right() - num_w).max(l.xin), l.t.bottom())), size_model::name(row.step, guide.is_some()), theme::bold(big), theme::FG, Align2::LEFT_CENTER);
    if !row.num.is_empty() {
        label(ui, Rect::from_min_max(pos2(l.xin, l.t.top()), l.t.max), &row.num, theme::mono_bold(big), theme::FG, Align2::RIGHT_CENTER);
    }
    let items = if row.step == Step::Auto { model::items(d) } else { vec![] };
    if !row.line.is_empty() && items.is_empty() {
        label(ui, Rect::from_min_max(pos2(l.xin, l.line.top()), l.line.max), &row.line, font(l.f(17.0, 13.0)), line_color(row.light), Align2::LEFT_CENTER);
    }
    let (f_big, f_small) = (l.f(22.0, 16.0), l.f(18.0, 14.0));
    match row.step {
        Step::Auto => {
            let (name_f, text_f) = (font(l.f(17.0, 13.0)), font(l.f(16.0, 13.0)));
            for (i, ((light, name, text), r)) in items.iter().zip(item_rows(l, items.len())).enumerate() {
                if i > 0 {
                    p.rect_filled(Rect::from_min_max(r.min, pos2(r.right(), r.top() + 1.0)), 0.0, theme::LINE);
                }
                p.circle_filled(pos2(dot_x, r.center().y), (6.0 * l.k).max(4.5), light_color(*light));
                let tw = text_w(ui, text, text_f.clone()).min((r.right() - l.xin) * 0.6);
                label(ui, Rect::from_min_max(pos2(l.xin, r.top()), pos2((r.right() - tw - 8.0).max(l.xin), r.bottom())), name, name_f.clone(), theme::FG, Align2::LEFT_CENTER);
                if !text.is_empty() {
                    label(ui, Rect::from_min_max(pos2(r.right() - tw - 1.0, r.top()), r.max), text, text_f.clone(), line_color(*light), Align2::RIGHT_CENTER);
                }
            }
        }
        Step::Height => {
            if let Some(g) = guide {
                size_view::side(ui, l, d, g, f);
            }
        }
        Step::Focus => {
            if let Some((s, c)) = d.seen.as_ref().and_then(|s| s.focus.as_ref().map(|c| (s, c))).filter(|_| !d.waiting) {
                let uv = |v: [f32; 4]| Rect::from_min_max(pos2(v[0], v[1]), pos2(v[2], v[3]));
                let reg = f.tex.get(ui.ctx(), f.backend, &c.photo);
                let reg_cut = reg.as_ref().and_then(|t| model::crop_uv(c.px, c.py, c.pr, t.resolution()[0] as f64, t.resolution()[1] as f64));
                let [now, was] = focus_squares(l);
                let pc = p.with_clip_rect(l.c.intersect(ui.clip_rect()));
                for ((r, cap), pic, cut, text) in [(now, live.cloned(), model::crop_uv(c.x, c.y, c.r, s.w, s.h), model::NOW_TEXT), (was, reg, reg_cut, model::REG_TEXT)] {
                    pc.rect_filled(r, 0.0, Color32::BLACK);
                    if let (Some(t), Some(cut)) = (pic, cut) {
                        pc.image(t.id(), r, uv(cut), Color32::WHITE);
                    }
                    label(ui, cap, text, font(l.f(15.0, 13.0)), theme::MUTED, Align2::CENTER_CENTER);
                }
            }
            if check_card(ui, l, d.focus, model::SHARP_TEXT, model::can_check(d, Step::Focus)) {
                out.push(Msg::Check(Step::Focus, !d.focus));
            }
        }
        Step::Bright => {
            let Some(b) = model::fit(d) else { return };
            if let Some(frac) = b.bar {
                let bar = Rect::from_center_size(l.bar.center(), vec2(l.bar.width(), l.s(8.0, 6.0)));
                p.rect_filled(bar, 0.0, theme::HOVER);
                p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height())), 0.0, theme::INV_BG);
            }
            if button(ui, undo_rect(l, b.button), old::EASY_UNDO_TEXT, &Look::default().size(f_small).enabled(b.undo)).clicked() {
                out.push(Msg::Undo);
            }
            if b.button {
                let mut look = Look::default().size(f_big).on(b.start && b.enabled).enabled(b.enabled);
                look.font = theme::bold(f_big);
                if button(ui, l.a_right, if b.start { old::EASY_FIT_TEXT } else { old::EASY_STOP_TEXT }, &look).clicked() {
                    out.push(if b.start { Msg::Fit } else { Msg::Stop });
                }
            }
        }
        Step::Glare => {
            if check_card(ui, l, d.glare, model::SEEN_TEXT, model::can_check(d, Step::Glare)) {
                out.push(Msg::Check(Step::Glare, !d.glare));
            }
        }
        Step::Test => {
            chips(ui, l, chip_row(l), d);
            let sh = model::shot(d);
            let mut look = Look::default().size(f_big).on(sh.enabled).enabled(sh.enabled);
            look.font = theme::bold(f_big);
            match sh.ask {
                Some(n) => {
                    if button(ui, l.a_left, model::RETAKE_TEXT, &Look::default().size(f_small).enabled(sh.enabled)).clicked() {
                        out.push(Msg::Retake);
                    }
                    if button(ui, l.a_right, &model::pick_text(n), &look).clicked() {
                        out.push(Msg::Pick);
                    }
                }
                None => {
                    if button(ui, l.a, model::SHOOT_TEXT, &look).clicked() {
                        out.push(Msg::Shoot);
                    }
                }
            }
        }
    }
}

fn chips(ui: &egui::Ui, l: &Lay, r: Rect, d: &Doc) {
    let list = model::chips(d);
    let size = l.f(17.0, 13.0);
    let rad = (6.0 * l.k).max(4.5);
    let p = ui.painter();
    for (c, cell) in list.iter().zip(chip_rects(r, list.len(), l.s(8.0, 6.0))) {
        p.rect_filled(cell, 0.0, theme::PANEL2);
        if c.asked {
            p.rect_stroke(cell, 0.0, Stroke::new(2.0, theme::FG), StrokeKind::Inside);
        }
        let text = model::face_text(c.face);
        let tw = text_w(ui, &text, font(size)).min((cell.width() - 2.0 * rad - 10.0).max(0.0));
        let x = cell.center().x - (2.0 * rad + 8.0 + tw) / 2.0;
        p.circle_filled(pos2(x + rad, cell.center().y), rad, light_color(c.light));
        label(ui, Rect::from_min_max(pos2(x + 2.0 * rad + 8.0, cell.top()), pos2(x + 2.0 * rad + 8.0 + tw + 1.0, cell.bottom())), &text, font(size), theme::FG, Align2::LEFT_CENTER);
        if c.note {
            p.circle_filled(pos2(cell.right() - 8.0, cell.top() + 8.0), 3.0, theme::NONE);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WelcomeLay {
    pub title: Rect,
    pub name: Rect,
    pub date: Rect,
    pub faces: Vec<(Rect, Rect)>,
    pub start: Rect,
}

pub fn welcome_area(l: &Lay) -> Rect {
    Rect::from_min_max(l.pic.min, l.side.max)
}

pub fn welcome_layout(l: &Lay, faces: usize) -> WelcomeLay {
    let area = welcome_area(l);
    let n = faces.max(1) as f32;
    let gap = l.s(16.0, 8.0);
    let thumb_w = ((l.s(240.0, 120.0).min((area.width() - gap * (n - 1.0)) / n) / 4.0).floor() * 4.0).max(4.0);
    let thumb_h = thumb_w * 0.75;
    let (title_h, name_h, date_h, cap_h, start_h) = (l.s(64.0, 40.0), l.s(40.0, 28.0), l.s(30.0, 22.0), l.s(40.0, 26.0), l.s(72.0, 44.0));
    let (gap1, gap2) = (l.s(36.0, 20.0), l.s(40.0, 24.0));
    let total = title_h + name_h + date_h + gap1 + thumb_h + cap_h + gap2 + start_h;
    let band = |y: f32, h: f32| Rect::from_min_max(pos2(area.left(), y), pos2(area.right(), y + h));
    let mut y = area.top() + ((area.height() - total) / 2.0).floor().max(0.0);
    let title = band(y, title_h);
    y += title_h;
    let name = band(y, name_h);
    y += name_h;
    let date = band(y, date_h);
    y += date_h + gap1;
    let x0 = (area.center().x - (n * thumb_w + (n - 1.0) * gap) / 2.0).round();
    let face_rects = (0..faces)
        .map(|i| {
            let x = x0 + i as f32 * (thumb_w + gap);
            (Rect::from_min_size(pos2(x, y), vec2(thumb_w, thumb_h)), Rect::from_min_size(pos2(x, y + thumb_h), vec2(thumb_w, cap_h)))
        })
        .collect();
    y += thumb_h + cap_h + gap2;
    let start_w = l.s(360.0, 220.0).min(area.width());
    let start = Rect::from_min_size(pos2((area.center().x - start_w / 2.0).round(), y.min(area.bottom() - start_h)), vec2(start_w, start_h));
    WelcomeLay { title, name, date, faces: face_rects, start }
}

fn welcome(ui: &mut egui::Ui, l: &Lay, d: &Doc, f: &mut Frame, out: &mut Vec<Msg>) {
    let Some(w) = d.welcome.as_ref() else { return };
    header(ui, l, None, out);
    let lights = STEPS.map(|step| w.steps.iter().find(|(s, _)| *s == step).map_or(Light::Grey, |(_, light)| *light));
    rail(ui, &welcome_rail(l), step_names(size_model::guide_of(f.st).is_some()), lights, None, out);
    let wl = welcome_layout(l, w.faces.len());
    label(ui, wl.title, model::WELCOME_TEXT, theme::bold(l.f(34.0, 22.0)), theme::FG, Align2::CENTER_CENTER);
    label(ui, wl.name, &w.name, font(l.f(22.0, 16.0)), theme::FG, Align2::CENTER_CENTER);
    label(ui, wl.date, &w.date, mono(l.f(16.0, 13.0)), theme::MUTED, Align2::CENTER_CENTER);
    let size = l.f(17.0, 13.0);
    let rad = l.s(7.0, 5.0);
    for ((face, light, photo), (pic, cap)) in w.faces.iter().zip(&wl.faces) {
        ui.painter().rect_filled(*pic, 0.0, Color32::BLACK);
        if !photo.is_empty()
            && let Some(t) = f.tex.get(ui.ctx(), f.backend, photo)
        {
            widgets::image(ui, *pic, &t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        }
        let text = model::face_text(*face);
        let tw = text_w(ui, &text, font(size)).min((cap.width() - 2.0 * rad - 10.0).max(0.0));
        let x = cap.center().x - (2.0 * rad + 10.0 + tw) / 2.0;
        ui.painter().circle_filled(pos2(x + rad, cap.center().y), rad, light_color(*light));
        label(ui, Rect::from_min_max(pos2(x + 2.0 * rad + 10.0, cap.top()), pos2(x + 2.0 * rad + 10.0 + tw + 1.0, cap.bottom())), &text, font(size), theme::FG, Align2::LEFT_CENTER);
    }
    if button(ui, wl.start, model::START_TEXT, &Look::default().size(l.f(24.0, 17.0)).on(true)).clicked() {
        out.push(Msg::Start);
    }
}

#[cfg(test)]
#[path = "doctor_tests.rs"]
mod tests;
