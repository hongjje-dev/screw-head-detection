//! 카메라가 끊겼을 때 뜨는 창을 그린다.

use super::camera_lost_model::{self as model, Bar, Card, Cover, Head, Line, Model, Phase, Row};
use super::records::widgets::{self, font, label};
use super::{Frame, Tab, UiState, debug, doctor, inspect, motion, register_easy, theme, tuning};
use crate::store::Py;
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};
use std::time::Instant;

pub const SHADE: Color32 = Color32::from_rgba_premultiplied(63, 63, 63, 205);
const SOFT: Color32 = Color32::from_rgb(200, 200, 200);
const LATER: Color32 = Color32::from_rgb(112, 112, 112);
const RING: Color32 = Color32::from_rgb(75, 75, 75);
const BAR_BG: Color32 = Color32::from_rgb(62, 62, 62);
const BAR_FG: Color32 = Color32::from_rgb(205, 205, 205);
const MARK_FG: Color32 = Color32::from_rgb(20, 20, 20);
const CLOSE_HOVER: Color32 = Color32::from_rgb(62, 62, 62);

#[derive(Default)]
pub struct Ui {
    pub m: Model,
    at: Option<Instant>,
    base: Option<Instant>,
    ok: bool,
}

pub fn cover(s: &UiState, st: &Py, popup: bool) -> Cover {
    Cover {
        other_tab: s.tab != Tab::Inspect,
        holding: inspect::view::holding(st),
        capturing: s.inspect.capturing,
        after_capture: s.inspect.after_capture.is_some(),
        busy: st.at("busy").truthy(),
        ask: s.inspect.ask.is_some(),
        photo: s.inspect.photo.is_some(),
        drawer: s.drawer,
        register: s.register,
        register_easy: register_easy::is_open(s),
        tuning: tuning::is_open(s),
        doctor: doctor::is_open(s),
        debug: debug::is_open(s),
        popup,
    }
}

pub fn tick(ctx: &egui::Context, s: &mut UiState, st: &Py, now: Instant) {
    let clear = cover(s, st, egui::Popup::is_any_open(ctx)).clear();
    let hidden = !model::blocks(&s.lost.m);
    let m = model::step(s.lost.m, st, clear, now);
    if hidden && model::blocks(&m) {
        s.lost.base = Some(now);
    }
    (s.lost.m, s.lost.at) = (m, Some(now));
    let ok = matches!(st.at("camera_ok"), Py::Bool(true));
    let was_ok = std::mem::replace(&mut s.lost.ok, ok);
    if (m.phase == Phase::Up || (ok && !was_ok)) && s.inspect.msg == crate::inspector::NO_CAMERA_TEXT {
        s.inspect.msg.clear();
    }
}

pub fn blocks(s: &UiState) -> bool {
    model::blocks(&s.lost.m)
}

pub fn close(s: &mut UiState) {
    if let Some(now) = s.lost.at {
        s.lost.m = model::close(s.lost.m, now);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lay {
    pub k: f32,
    pub popup: Rect,
    pub x0: f32,
    pub x1: f32,
    pub head: Pos2,
    pub head_r: f32,
    pub title: Rect,
    pub title_marked: Rect,
    pub line: Rect,
    pub rows: [Rect; 3],
    pub mark_r: f32,
    pub bar: Rect,
    pub usual_x: f32,
    pub under: Rect,
}

impl Lay {
    pub fn f(&self, size: f32, least: f32) -> f32 {
        (size * self.k).max(least)
    }

    pub fn close(&self, text_w: f32) -> Rect {
        let size = vec2((132.0 * self.k).max(text_w + 24.0), 42.0 * self.k).round();
        let right_bottom = pos2(self.x1, (self.popup.bottom() - 28.0 * self.k).round());
        Rect::from_min_max(right_bottom - size, right_bottom)
    }

    pub fn mark(&self, i: usize) -> Pos2 {
        pos2(self.x0 + 12.0 * self.k, self.rows[i].center().y)
    }

    pub fn name(&self, i: usize) -> Rect {
        Rect::from_min_max(pos2(self.x0 + 36.0 * self.k, self.rows[i].top()), pos2(self.x1, self.rows[i].bottom()))
    }
}

pub fn popup_layout(screen: Rect) -> Lay {
    let k = (screen.width() / 1920.0).min(screen.height() / 1080.0).clamp(0.72, 1.25);
    let size = vec2(560.0 * k, 366.0 * k).round();
    let popup = Rect::from_min_size((screen.min + (screen.size() - size) / 2.0).floor(), size);
    let (x0, x1) = ((popup.left() + 32.0 * k).round(), (popup.right() - 32.0 * k).round());
    let y = |v: f32| (popup.top() + v * k).round();
    let text = |x: f32, at: f32, h: f32| Rect::from_min_max(pos2(x, y(at - h / 2.0)), pos2(x1, y(at + h / 2.0)));
    let pad = 12.0 * k;
    let bar_top = y(288.0);
    let bar = Rect::from_min_max(pos2(x0, bar_top), pos2(x1, bar_top + (7.0 * k).round().max(4.0)));
    Lay {
        k,
        popup,
        x0,
        x1,
        head: pos2(x0 + 15.0 * k, y(50.0)),
        head_r: 15.0 * k,
        title: text(x0, 50.0, 40.0),
        title_marked: text(x0 + 46.0 * k, 50.0, 40.0),
        line: text(x0, 95.0, 32.0),
        rows: std::array::from_fn(|i| Rect::from_min_max(pos2((x0 - pad).round(), y(124.0 + 46.0 * i as f32)), pos2((x1 + pad).round(), y(170.0 + 46.0 * i as f32)))),
        mark_r: 10.0 * k,
        bar,
        usual_x: (x0 + (x1 - x0) * model::USUAL_AT as f32).round(),
        under: text(x0, 316.0, 28.0),
    }
}

pub fn show(ctx: &egui::Context, s: &mut UiState, f: &Frame) {
    let m = s.lost.m;
    if !model::blocks(&m) {
        return;
    }
    let now = s.lost.at.unwrap_or(f.now);
    let ms = motion::ms_since(s.lost.base.unwrap_or(now), now);
    let card = model::card(&m, now, f.backend.cam_name().as_deref());
    let opacity = model::opacity(&m, now) as f32;
    let screen = ctx.content_rect();
    let l = popup_layout(screen);
    let area = egui::Area::new(egui::Id::unique("camera_lost")).order(egui::Order::Foreground).fixed_pos(screen.min).fade_in(false).show(ctx, |ui| {
        widgets::modal(ui);
        ui.allocate_rect(screen, Sense::CLICK);
        ui.set_opacity(opacity);
        let p = ui.painter().clone();
        p.rect_filled(screen, 0.0, SHADE);
        p.rect_filled(l.popup, 0.0, theme::PANEL);
        paint_card(ui, &l, &card, ms);
        p.rect_stroke(l.popup, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
        card.close.then(|| close_button(ui, &l)).flatten()
    });
    ctx.move_to_top(area.response.layer_id);
    if let Some(rect) = area.inner {
        close(s);
        s.inspect.cancel_click = Some((inspect::now_ms(s, f), rect));
    }
}

fn close_button(ui: &mut egui::Ui, l: &Lay) -> Option<Rect> {
    let text_font = font(l.f(16.0, 13.0));
    let w = ui.painter().layout_no_wrap(model::CLOSE_TEXT.into(), text_font.clone(), theme::FG).size().x;
    let rect = l.close(w);
    let resp = ui.allocate_rect(rect, Sense::CLICK);
    ui.painter().rect_filled(rect, 0.0, if resp.hovered() { CLOSE_HOVER } else { theme::HOVER });
    label(ui, rect, model::CLOSE_TEXT, text_font, theme::FG, Align2::CENTER_CENTER);
    resp.clicked().then_some(rect)
}

fn paint_card(ui: &egui::Ui, l: &Lay, c: &Card, ms: f64) {
    let p = ui.painter();
    let left = |r: Rect, text: &str, f: FontId, color: Color32| label(ui, r, text, f, color, Align2::LEFT_CENTER);
    match c.head {
        Head::None => {}
        Head::Tick => tick_mark(p, l.head, l.head_r, c.head_check),
        Head::Warn => warn_mark(p, l.head, l.head_r),
    }
    left(if c.head == Head::None { l.title } else { l.title_marked }, c.title, theme::bold(l.f(27.0, 12.0)), theme::FG);
    if c.strong {
        left(l.line, &c.line, theme::bold(l.f(19.0, 13.0)), theme::FG);
    } else {
        left(l.line, &c.line, font(l.f(17.0, 13.0)), SOFT);
    }
    for (i, row) in c.rows.iter().enumerate().take(l.rows.len()) {
        paint_row(ui, l, i, row, ms);
    }
    if let Some(b) = &c.bar {
        paint_bar(p, l, b, ms);
    }
    let small = font(l.f(15.0, 12.0));
    if let Some(n) = c.seconds {
        left(l.under, &model::seconds_text(n), small.clone(), SOFT);
    }
    if c.bar.is_some_and(|b| !b.back) {
        p.text(pos2(l.usual_x, l.under.center().y), Align2::CENTER_CENTER, model::usual_text(), small, theme::MUTED);
    }
}

fn paint_row(ui: &egui::Ui, l: &Lay, i: usize, row: &Line, ms: f64) {
    let p = ui.painter();
    let (at, r) = (l.mark(i), l.mark_r);
    let now = matches!(row.row, Row::Run | Row::Warn);
    if now {
        p.rect_filled(l.rows[i], 0.0, theme::PANEL2);
    }
    match row.row {
        Row::Wait => ring(p, at, r, (r * 0.18).max(1.6)),
        Row::Run => {
            let w = (r * 0.26).max(2.0);
            ring(p, at, r, w);
            let mid = (r - w / 2.0) as f64;
            let arc = motion::arc(motion::turn(ms) + 40.0, motion::ARC_DEG, 24);
            p.add(Shape::line(arc.iter().map(|q| at + vec2((q[0] * mid) as f32, (q[1] * mid) as f32)).collect(), Stroke::new(w, Color32::WHITE)));
        }
        Row::Done => tick_mark(p, at, r, row.check),
        Row::Warn => warn_mark(p, at, r),
    }
    let size = l.f(19.0, 13.0);
    let (f, color) = match row.row {
        Row::Run | Row::Warn => (theme::bold(size), theme::FG),
        Row::Done => (font(size), SOFT),
        Row::Wait => (font(size), LATER),
    };
    label(ui, l.name(i), row.name, f, color, Align2::LEFT_CENTER);
}

fn ring(p: &Painter, at: Pos2, r: f32, w: f32) {
    p.circle_stroke(at, r - w, Stroke::new(w, RING));
}

fn tick_mark(p: &Painter, at: Pos2, r: f32, q: f64) {
    p.circle_filled(at, r, theme::NORMAL);
    let w = (r * 0.24).max(1.8);
    let pts: Vec<Pos2> = motion::stroke(q).iter().map(|v| at + vec2(v[0] as f32, v[1] as f32) * r).collect();
    for q in &pts {
        p.circle_filled(*q, w / 2.0, Color32::WHITE);
    }
    p.add(Shape::line(pts, Stroke::new(w, Color32::WHITE)));
}

fn warn_mark(p: &Painter, at: Pos2, r: f32) {
    let pts = vec![at + vec2(0.0, -r), at + vec2(1.08 * r, 0.88 * r), at + vec2(-1.08 * r, 0.88 * r)];
    p.add(Shape::convex_polygon(pts, theme::NONE, Stroke::NONE));
    p.text(at + vec2(0.0, 0.22 * r), Align2::CENTER_CENTER, "!", theme::bold((1.25 * r).max(8.0)), MARK_FG);
}

fn filled(r: Rect, b: &Bar) -> Rect {
    let to = r.left() + r.width() * b.at.clamp(0.0, 1.0) as f32;
    Rect::from_min_max(r.min, pos2(if b.back && r.right() - to < 3.0 { r.right() } else { to }, r.bottom()))
}

fn paint_bar(p: &Painter, l: &Lay, b: &Bar, ms: f64) {
    let r = l.bar;
    p.rect_filled(r, 0.0, BAR_BG);
    let full = filled(r, b);
    p.rect_filled(full, 0.0, if b.back { theme::NORMAL } else { BAR_FG });
    if b.back {
        return;
    }
    p.add(light(full, ms, 40.0 * l.k));
    let up = 4.0 * l.k;
    p.rect_filled(Rect::from_min_max(pos2(l.usual_x - 1.0, r.top() - up), pos2(l.usual_x + 1.0, r.bottom() + up)), 0.0, theme::MUTED);
}

fn light(full: Rect, ms: f64, half: f32) -> egui::Mesh {
    const N: u32 = 16;
    let (a, b, half) = (full.left() as f64, full.right() as f64, half as f64);
    let center = motion::sheen(ms, a, b, half);
    let (from, to) = ((center - half).clamp(a, b), (center + half).clamp(a, b));
    let mut mesh = egui::Mesh::default();
    if to <= from {
        return mesh;
    }
    for i in 0..=N {
        let x = from + (to - from) * f64::from(i) / f64::from(N);
        let c = Color32::from_white_alpha((motion::glow(x, center, half, a, b) * 255.0).round() as u8);
        mesh.colored_vertex(pos2(x as f32, full.top()), c);
        mesh.colored_vertex(pos2(x as f32, full.bottom()), c);
    }
    for i in 0..N {
        let v = 2 * i;
        mesh.add_triangle(v, v + 1, v + 2);
        mesh.add_triangle(v + 1, v + 2, v + 3);
    }
    mesh
}

#[cfg(test)]
#[path = "camera_lost_tests.rs"]
mod tests;
