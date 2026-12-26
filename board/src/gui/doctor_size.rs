//! 크기 안내를 그린다.
//! 목표 크기의 꺾쇠, 지금 크기의 네모, 등록 사진이 있다.

use super::doctor::{Lay, light_color, tone_color};
use super::doctor_model::{self as model, Doc};
use super::doctor_size_model::{Guide, Paint};
use super::records::widgets::{self, font, label};
use super::{Frame, theme};
use crate::doctor::Light;
use crate::doctor::frame::{self, Quad};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Shape, Stroke, pos2};

pub const SHADOW: Color32 = Color32::from_black_alpha(120);
pub const BASE_W: f32 = 1028.0;
pub const THUMB_BASE: f32 = 560.0;
pub const PHOTO_MIN_H: f32 = 40.0;

pub fn widths(pic_w: f32) -> (f32, f32, f32, f32) {
    let k = pic_w / BASE_W;
    let (thick, thin) = ((5.0 * k).max(3.0), (2.5 * k).max(1.5));
    (thick, thin, thick + 3.0 * k, thin + 2.5 * k)
}

fn bracket_lines(q: &Quad, to: &impl Fn([f64; 2]) -> Pos2, stroke: Stroke) -> Vec<Shape> {
    frame::brackets(q, frame::ARM).iter().map(|b| Shape::line(b.iter().map(|p| to(*p)).collect(), stroke)).collect()
}

pub fn frame_shapes(p: &Paint, at: Pos2, scale: f32, pic_w: f32) -> Vec<Shape> {
    let to = |v: [f64; 2]| pos2(at.x + v[0] as f32 * scale, at.y + v[1] as f32 * scale);
    let (thick, thin, thick_sh, thin_sh) = widths(pic_w);
    let goal = if p.goal_green { light_color(Light::Green) } else { theme::FG };
    let live = p.live.as_ref().map(|(q, tone)| (q.iter().map(|v| to(*v)).collect::<Vec<Pos2>>(), tone_color(*tone)));
    let mut out = vec![];
    if let Some((pts, _)) = &live {
        out.push(Shape::closed_line(pts.clone(), Stroke::new(thin_sh, SHADOW)));
    }
    out.extend(bracket_lines(&p.goal, &to, Stroke::new(thick_sh, SHADOW)));
    if let Some((pts, color)) = live {
        out.push(Shape::closed_line(pts, Stroke::new(thin, color)));
    }
    out.extend(bracket_lines(&p.goal, &to, Stroke::new(thick, goal)));
    out
}

pub fn photo_rects(l: &Lay, aspect: f32) -> Option<(Rect, Rect)> {
    if !(aspect > 0.0 && aspect.is_finite()) {
        return None;
    }
    let (cap_h, gap) = (l.s(34.0, 22.0), l.s(8.0, 6.0));
    let bottom = l.next.top() - gap - cap_h;
    let room = (bottom - l.c.top().max(l.line.bottom())).floor();
    let w0 = l.side.width();
    let full = (w0 / aspect).round();
    let (w, h) = if full <= room { (w0, full) } else { ((room * aspect).round().min(w0), room) };
    if h < PHOTO_MIN_H || w < 1.0 {
        return None;
    }
    let x = (l.side.center().x - w / 2.0).round();
    let photo = Rect::from_min_max(pos2(x, bottom - h), pos2(x + w, bottom));
    let cap = Rect::from_min_max(pos2(l.side.left(), bottom), pos2(l.side.right(), bottom + cap_h));
    Some((photo, cap))
}

pub fn thumb_shapes(bx: &[f64; 4], at: Rect, reg_w: f32) -> Vec<Shape> {
    if !(reg_w > 0.0 && at.width() > 0.0) {
        return vec![];
    }
    let scale = at.width() / reg_w;
    let k = at.width() / THUMB_BASE;
    let thick = (3.0 * k).max(2.0);
    let to = |v: [f64; 2]| pos2(at.left() + v[0] as f32 * scale, at.top() + v[1] as f32 * scale);
    let q = frame::corners(bx, 1.0);
    let mut out = bracket_lines(&q, &to, Stroke::new(thick + 3.0 * k, SHADOW));
    out.extend(bracket_lines(&q, &to, Stroke::new(thick, theme::FG)));
    out
}

pub(super) fn paint_camera(p: &egui::Painter, ir: Rect, frame_w: f32, paint: &Paint) {
    if !(frame_w > 0.0) {
        return;
    }
    p.with_clip_rect(ir).extend(frame_shapes(paint, ir.min, ir.width() / frame_w, ir.width()));
}

pub(super) fn side(ui: &egui::Ui, l: &Lay, d: &Doc, g: &Guide, f: &mut Frame) {
    if g.photo.is_empty() {
        return;
    }
    let tex = f.tex.get(ui.ctx(), f.backend, &g.photo);
    let res = tex.as_ref().map(|t| t.resolution()).map(|r| (r[0] as f32, r[1] as f32)).filter(|r| r.0 > 0.0 && r.1 > 0.0);
    let size = g.size.map(|s| (s.0 as f32, s.1 as f32)).or(res);
    let Some((photo, cap)) = photo_rects(l, size.map_or(4.0 / 3.0, |s| s.0 / s.1)) else { return };
    let p = ui.painter().clone();
    p.rect_filled(photo, 0.0, Color32::BLACK);
    if let Some(t) = &tex {
        let at = widgets::image(ui, photo, t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        if let Some((reg_w, _)) = size {
            p.with_clip_rect(at.intersect(ui.clip_rect())).extend(thumb_shapes(&g.bx, at, reg_w));
        }
    }
    if d.err.is_empty() {
        label(ui, cap, model::REG_TEXT, font(l.f(15.0, 13.0)), theme::MUTED, Align2::CENTER_CENTER);
    }
}

#[cfg(test)]
#[path = "doctor_size_tests.rs"]
mod tests;
