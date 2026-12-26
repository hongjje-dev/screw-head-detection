//! 한 화면 튜닝을 그린다.
//! 카메라 화면, 값 묶음마다의 막대, 밝기 눈금이 있다.

use super::model as old;
use super::one_model::{self as model, Answer, Buttons, Group, Msg, One, RowKind};
use crate::gui::inspect::{layout as cam, view};
use crate::gui::keys::BarKey;
use crate::gui::records::widgets::{self, Look, button, font, label};
use crate::gui::{Action, Frame, UiState, theme};
use crate::tuning::{FVal, TuneView};
use crate::tuning_fit::BAND;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use std::time::Instant;

const BASE_H: f32 = 1064.0;
const MIN_SCALE: f32 = 0.6;
const SCROLL_W: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lay {
    pub k: f32,
    pub head: Rect,
    pub close: Rect,
    pub side: Rect,
    pub pic: Rect,
    pub dots: Rect,
    pub big: Rect,
    pub slot: Rect,
    pub list: Rect,
    pub undo: Rect,
    pub g_head: f32,
    pub g_head_big: f32,
    pub row_h: f32,
    pub row_big: f32,
    pub g_pad: f32,
    pub g_gap: f32,
    pub g_in: f32,
    pub name_w: f32,
    pub val_w: f32,
    pub f_name: f32,
    pub f_val: f32,
    pub f_val_big: f32,
    pub f_head: f32,
}

pub fn layout(area: Rect) -> Lay {
    let k = (area.height() / BASE_H).clamp(MIN_SCALE, 1.0);
    let gap = theme::GAP;
    let head = Rect::from_min_size(area.min, vec2(area.width(), (52.0 * k).max(40.0).min(area.height())));
    let close_w = 140.0f32.min(area.width() * 0.3);
    let close = Rect::from_min_max(pos2(head.right() - 8.0 - close_w, head.top() + 8.0), pos2(head.right() - 8.0, head.bottom() - 8.0));
    let body_top = (head.bottom() + gap).min(area.bottom());
    let side_w = (area.width() * 0.336).round().clamp(400.0, 640.0).min(area.width());
    let side = Rect::from_min_max(pos2(area.right() - side_w, body_top), area.max);
    let lx1 = (side.left() - gap).max(area.left());
    let dots_h = (64.0 * k).max(34.0);
    let dots = Rect::from_min_max(pos2(area.left(), (area.bottom() - dots_h).max(body_top)), pos2(lx1, area.bottom()));
    let pic = Rect::from_min_max(pos2(area.left(), body_top), pos2(lx1, (dots.top() - gap).max(body_top)));
    let pad = (14.0 * k).max(8.0);
    let (ix0, ix1) = (side.left() + pad, side.right() - pad);
    let big = Rect::from_min_max(pos2(ix0, body_top + pad), pos2(ix1, body_top + pad + (64.0 * k).max(42.0)));
    let slot = Rect::from_min_max(pos2(ix0, big.bottom() + 6.0 * k), pos2(ix1, big.bottom() + 6.0 * k + (14.0 * k).max(10.0)));
    let row_h = (48.0 * k).max(32.0);
    let undo = Rect::from_min_max(pos2(ix0, area.bottom() - pad - row_h), pos2(ix1, area.bottom() - pad));
    let list = Rect::from_min_max(pos2(ix0, slot.bottom() + 8.0 * k), pos2(ix1, (undo.top() - 8.0 * k).max(slot.bottom() + 8.0 * k)));
    Lay {
        k,
        head,
        close,
        side,
        pic,
        dots,
        big,
        slot,
        list,
        undo,
        g_head: (34.0 * k).max(24.0),
        g_head_big: (44.0 * k).max(28.0),
        row_h: (44.0 * k).max(27.0),
        row_big: (48.0 * k).max(29.0),
        g_pad: (6.0 * k).max(4.0),
        g_gap: (9.0 * k).max(6.0),
        g_in: (14.0 * k).max(8.0),
        name_w: (132.0 * k).max(84.0),
        val_w: (112.0 * k).max(76.0),
        f_name: (16.0 * k).max(13.0),
        f_val: (18.0 * k).max(14.0),
        f_val_big: (22.0 * k).max(15.0),
        f_head: (16.0 * k).max(13.0),
    }
}

pub fn group_lines(g: &Group) -> usize {
    let bars = g.rows.iter().filter(|r| r.kind == RowKind::Bar).count();
    let texts = g.rows.iter().filter(|r| r.kind == RowKind::Text).count();
    bars + texts.div_ceil(2)
}

fn head_h(l: &Lay, g: &Group) -> f32 {
    if g.big { l.g_head_big } else { l.g_head }
}

fn line_h(l: &Lay, g: &Group) -> f32 {
    if g.big { l.row_big } else { l.row_h }
}

pub fn group_h(l: &Lay, g: &Group) -> f32 {
    head_h(l, g) + group_lines(g) as f32 * line_h(l, g) + l.g_pad
}

pub fn groups_height(l: &Lay) -> f32 {
    model::GROUPS.iter().map(|g| group_h(l, g)).sum::<f32>() + l.g_gap * (model::GROUPS.len() - 1) as f32
}

pub fn scrolls(l: &Lay) -> bool {
    groups_height(l) > l.list.height() + 0.5
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupLay {
    pub card: Rect,
    pub head: Rect,
    pub lines: Vec<Rect>,
}

pub fn group_lays(l: &Lay, top: f32) -> Vec<GroupLay> {
    let x1 = l.list.right() - if scrolls(l) { SCROLL_W } else { 0.0 };
    let mut y = top;
    model::GROUPS
        .iter()
        .map(|g| {
            let card = Rect::from_min_max(pos2(l.list.left(), y), pos2(x1, y + group_h(l, g)));
            let head = Rect::from_min_max(pos2(card.left() + l.g_in, y), pos2(card.right() - l.g_in, y + head_h(l, g)));
            let lines = (0..group_lines(g)).map(|i| Rect::from_min_size(pos2(head.left(), head.bottom() + i as f32 * line_h(l, g)), vec2(head.width(), line_h(l, g)))).collect();
            y = card.bottom() + l.g_gap;
            GroupLay { card, head, lines }
        })
        .collect()
}

pub fn bar_rect(l: &Lay, line: Rect) -> Rect {
    Rect::from_min_max(pos2(line.left() + l.name_w + 6.0, line.top()), pos2((line.right() - l.val_w - 6.0).max(line.left() + l.name_w + 6.0), line.bottom()))
}

pub fn knob_at(bar: Rect, t: f64) -> f32 {
    widgets::knob_x(bar.left() + 2.0, bar.width() - 4.0, t as f32, widgets::KNOB)
}

pub fn mark_span(line: Rect) -> (f32, f32) {
    let cy = line.center().y;
    let top = cy + (0.18 * line.height()).max(7.0);
    (top, (cy + line.height() / 2.0 - 2.0).min(top + 9.0))
}

pub fn dot_cells(l: &Lay) -> [Rect; 3] {
    let cell_w = (300.0 * l.k).max(170.0).min(l.dots.width() / 3.0);
    let left = l.dots.center().x - 1.5 * cell_w;
    std::array::from_fn(|i| Rect::from_min_size(pos2(left + i as f32 * cell_w, l.dots.top()), vec2(cell_w, l.dots.height())))
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn text_w(ui: &egui::Ui, text: &str, f: egui::FontId) -> f32 {
    widgets::galley(ui, text, f, theme::FG, f32::INFINITY).size().x
}

pub fn bar_key(s: &mut UiState, k: BarKey) {
    s.tune.one_keys.push(k);
}

pub fn show(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let mut acts = vec![];
    let now = f.now;
    let t = &mut s.tune;
    if model::view_wanted(&t.one) && (t.one.refetch || t.one_view_at.is_none_or(|at| now.saturating_duration_since(at) >= model::VIEW_EVERY)) {
        t.one_view = f.backend.tuning_rows();
        t.one_view_at = Some(now);
    }
    let (cam_ok, cam_text) = view::camera_label(f.st, f.backend.cam_name().as_deref());
    let info = f.backend.cam_info();
    let no_pic = view::no_picture(f.st);
    let bright = info.as_ref().and_then(|i| i.brightness).filter(|_| cam_ok && !no_pic);
    let seen = model::seen_of(t.one_view.as_ref(), bright);
    let mut tick = vec![Msg::Tick { now, seen }];
    if view::holding(f.st) && !s.inspect.capturing {
        tick.push(Msg::Held(now));
    }
    super::apply_one(&mut s.tune, tick, &mut acts);
    let keys = std::mem::take(&mut s.tune.one_keys);
    let l = layout(ui.available_rect_before_wrap());
    let o = &s.tune.one;
    let v = s.tune.one_view.as_ref();
    let b = model::buttons(o, cam_ok);
    let mut out = vec![];
    ui.painter().rect_filled(l.head, 0.0, theme::PANEL);
    ui.painter().rect_filled(l.side, 0.0, theme::PANEL);
    ui.painter().rect_filled(l.dots, 0.0, theme::PANEL);
    picture(ui, l.pic, o, f);
    err_band(ui, &l, o);
    dots(ui, &l, o, f.st);
    let mut big = Look::default().size((26.0 * l.k).max(18.0)).on(b.start && b.fit).enabled(b.fit);
    big.font = theme::bold(big.font.size);
    if button(ui, l.big, b.fit_text, &big).clicked() {
        out.push(Msg::Fit);
    }
    if let Some(frac) = b.bar {
        let bar = Rect::from_center_size(l.slot.center(), vec2(l.slot.width(), (8.0 * l.k).max(6.0)));
        ui.painter().rect_filled(bar, 0.0, theme::HOVER);
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height())), 0.0, theme::INV_BG);
    }
    let fps = info.as_ref().and_then(|i| i.fps);
    groups(ui, &l, o, v, fps, now, &keys, &mut out);
    let row = Look::default().size((16.0 * l.k).max(14.0));
    if button(ui, l.undo, old::EASY_UNDO_TEXT, &row.clone().enabled(b.undo)).clicked() {
        out.push(Msg::Undo);
    }
    header(ui, &l, cam_ok, &cam_text, &b, &mut out);
    if o.ask_close {
        match widgets::confirm_with(ui.ctx(), "tuning_one_ask", model::ASK_TEXT, model::SAVE_TEXT, Some(model::DROP_TEXT)) {
            Some(true) => out.push(Msg::CloseAnswer(Answer::Save)),
            Some(false) => out.push(Msg::CloseAnswer(Answer::Drop)),
            None => {}
        }
    }
    super::apply_one(&mut s.tune, out, &mut acts);
    acts
}

fn header(ui: &mut egui::Ui, l: &Lay, cam_ok: bool, cam_text: &str, b: &Buttons, out: &mut Vec<Msg>) {
    let r = l.head;
    if button(ui, l.close, old::EASY_CLOSE_TEXT, &Look::default().size(15.0).enabled(b.close)).clicked() {
        out.push(Msg::Close);
    }
    let x0 = r.left() + 14.0;
    let room = (l.close.left() - 12.0 - x0).max(0.0);
    let tw = text_w(ui, old::EASY_TITLE, theme::bold(20.0)).min(room);
    label(ui, Rect::from_min_max(pos2(x0, r.top()), pos2(x0 + tw, r.bottom())), old::EASY_TITLE, theme::bold(20.0), theme::FG, Align2::LEFT_CENTER);
    let dot = pos2(x0 + tw + 30.0, r.center().y);
    let text_r = Rect::from_min_max(pos2(dot.x + 14.0, r.top()), pos2(l.close.left() - 12.0, r.bottom()));
    if text_r.width() > 0.0 {
        ui.painter().circle_filled(dot, 6.0, if cam_ok { theme::NORMAL } else { theme::ERROR });
        label(ui, text_r, cam_text, font(15.0), theme::FG, Align2::LEFT_CENTER);
    }
}

fn picture(ui: &mut egui::Ui, r: Rect, o: &One, f: &mut Frame) {
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, Color32::BLACK);
    let (v, tex) = f.tex.camera(ui.ctx(), f.backend);
    let shown = match (v.img.clone(), tex) {
        (Some(img), Some(tex)) if !view::no_picture(f.st) => cam::fit_contain(img.w as f32, img.h as f32, r).map(|(ir, _)| (ir, tex)),
        _ => None,
    };
    let Some((ir, tex)) = shown else {
        p.text(r.center(), Align2::CENTER_CENTER, view::NO_PICTURE, font(20.0), theme::MUTED);
        return;
    };
    p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    crate::gui::textures::drawn_hook(&p, ir, v.mark.as_ref());
    if let Some(c) = model::shown_check(o).filter(|c| c.w > 0) {
        let rgb = |v: [u8; 3]| Color32::from_rgb(v[0], v[1], v[2]);
        for op in cam::shape_ops(&c.shapes, ir.min, ir.width() / c.w as f32) {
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
}

pub fn err_rect(l: &Lay, text_h: f32) -> Rect {
    let h = (text_h + 16.0 * l.k.max(0.75)).min(l.pic.height());
    Rect::from_min_max(pos2(l.pic.left(), l.pic.bottom() - h), l.pic.max)
}

fn err_band(ui: &egui::Ui, l: &Lay, o: &One) {
    if o.err.is_empty() || l.pic.width() < 40.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::simple(o.err.clone(), font((15.0 * l.k).max(13.0)), theme::ERROR, l.pic.width() - 28.0);
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let g = ui.painter().layout_job(job);
    let band = err_rect(l, g.size().y);
    let p = ui.painter_at(l.pic);
    p.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 215));
    p.galley(pos2(band.center().x, band.center().y - g.size().y / 2.0), g, theme::ERROR);
}

fn dots(ui: &egui::Ui, l: &Lay, o: &One, st: &crate::store::Py) {
    let items = model::dots(o);
    let lines = crate::recognize::lines_on(st);
    let size = (20.0 * l.k).max(15.0);
    let rad = (9.0 * l.k).max(6.5);
    let gap = 12.0 * l.k;
    let p = ui.painter();
    for ((d, text), cell) in items.iter().zip(dot_cells(l)).take(if lines { 3 } else { 2 }) {
        let cell = if lines { cell } else { cell.translate(vec2(cell.width() / 2.0, 0.0)) };
        let tw = text_w(ui, text, font(size)).min((cell.width() - 2.0 * rad - gap).max(0.0));
        let x = cell.center().x - (2.0 * rad + gap + tw) / 2.0;
        p.circle_filled(pos2(x + rad, cell.center().y), rad, super::easy::dot_color(*d));
        label(ui, Rect::from_min_max(pos2(x + 2.0 * rad + gap, cell.top()), pos2(x + 2.0 * rad + gap + tw + 1.0, cell.bottom())), text, font(size), theme::FG, Align2::LEFT_CENTER);
    }
}

#[allow(clippy::too_many_arguments)]
fn groups(ui: &mut egui::Ui, l: &Lay, o: &One, v: Option<&TuneView>, fps: Option<f64>, now: Instant, keys: &[BarKey], out: &mut Vec<Msg>) {
    let need = groups_height(l);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(l.list));
    let res = egui::ScrollArea::vertical()
        .id_salt("tuning_one_list")
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut child, |ui| {
            let top = ui.cursor().min.y;
            for (gi, (g, gl)) in model::GROUPS.iter().zip(group_lays(l, top)).enumerate() {
                group(ui, l, gi, g, &gl, o, v, fps, now, keys, out);
            }
            ui.allocate_rect(Rect::from_min_max(pos2(l.list.left(), top), pos2(l.list.right(), top + need)), Sense::hover());
        });
    if scrolls(l) {
        let room = l.list.height();
        let x = l.list.right() - SCROLL_W / 2.0;
        let thumb_h = room * room / need;
        let y = l.list.top() + (res.state.clamped_offset().y / need * room).clamp(0.0, room - thumb_h);
        ui.painter().rect_filled(Rect::from_min_max(pos2(x - 2.0, l.list.top()), pos2(x + 2.0, l.list.bottom())), 2.0, theme::HOVER);
        ui.painter().rect_filled(Rect::from_min_max(pos2(x - 2.0, y), pos2(x + 2.0, y + thumb_h)), 2.0, theme::MUTED);
    }
}

fn value_text(v: Option<&TuneView>, key: &str) -> String {
    v.and_then(|v| model::cam_value(v, key)).map_or_else(|| "-".to_string(), |x| model::plain_text(key, &x))
}

fn cam_num(v: Option<&TuneView>, key: &str) -> Option<f64> {
    v.and_then(|v| model::cam_value(v, key)).and_then(|x| x.num())
}

fn cam_flag(v: Option<&TuneView>, key: &str) -> Option<bool> {
    match v.and_then(|v| model::cam_value(v, key)) {
        Some(FVal::Bool(b)) => Some(b),
        Some(FVal::Num(x)) => Some(x != 0.0),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn group(ui: &mut egui::Ui, l: &Lay, gi: usize, g: &Group, gl: &GroupLay, o: &One, v: Option<&TuneView>, fps: Option<f64>, now: Instant, keys: &[BarKey], out: &mut Vec<Msg>) {
    let ready = !o.blocked && model::cam_ready(&o.seen);
    let quiet = !ready || (model::busy(o) && !g.big);
    let fg = |lit: bool| if lit { theme::FG } else { theme::MUTED };
    let f_val = if g.big { l.f_val_big } else { l.f_val };
    let wb = model::wb_on(o, &o.seen, now);
    ui.painter().rect_filled(gl.card, 0.0, theme::PANEL2);
    label(ui, gl.head, g.title, theme::bold(l.f_head), fg(!quiet), Align2::LEFT_CENTER);
    let bar_of = |line: Rect| bar_rect(l, line);
    if g.big {
        let strip = bar_of(gl.head).shrink2(vec2(2.0, 0.0));
        let live = ready && o.seen.vals[model::NEEDLE].is_some();
        let value = model::slot_value(o, model::NEEDLE, now).filter(|_| live);
        gauge(ui, strip, gl.head, value, model::mark_value(o, model::NEEDLE, None), live);
        let text = value.map_or_else(|| "-".to_string(), |b| format!("{b:.0}"));
        label(ui, gl.head, &text, theme::bold(f_val), fg(live), Align2::RIGHT_CENTER);
    }
    ui.painter().rect_filled(Rect::from_min_max(pos2(gl.head.left(), gl.head.bottom() - 1.0), gl.head.max), 0.0, theme::LINE);
    let mut line = 0;
    let mut cell = 0;
    for def in g.rows {
        match def.kind {
            RowKind::Check => {
                let look = model::row_look(o, gi, def.key, false);
                let w = (28.0 + text_w(ui, def.name, font(l.f_name)) + 2.0).min(gl.head.width());
                let r = Rect::from_min_max(pos2(gl.head.right() - w, gl.head.top()), gl.head.max);
                if widgets::checkbox(ui, r, wb, def.name, look.hand, l.f_name) {
                    out.push(Msg::Hand { key: def.key.to_string(), v: model::wb_value(!wb), auto_on: wb, now });
                }
            }
            RowKind::Bar => {
                let Some(&row) = gl.lines.get(line) else { continue };
                line += 1;
                let Some(slot) = model::bar_index(def.key) else { continue };
                let auto_on = match model::auto_key(def.key) {
                    Some("BalanceWhiteAuto") => wb,
                    Some(auto) => model::auto_text_on(model::held(o, auto, now).cloned().or_else(|| v.and_then(|v| model::cam_value(v, auto))).as_ref().and_then(FVal::as_text)),
                    None => false,
                };
                let look = model::row_look(o, gi, def.key, auto_on);
                let spec = model::row_range(def, v.and_then(|v| v.reading(def.key)));
                let value = model::slot_value(o, slot, now);
                let text = value.map_or_else(|| "-".to_string(), |x| model::plain_text(def.key, &FVal::Num(x)));
                label(ui, Rect::from_min_max(row.min, pos2(row.left() + l.name_w, row.bottom())), def.name, font(l.f_name), fg(look.lit), Align2::LEFT_CENTER);
                label(ui, Rect::from_min_max(pos2(row.right() - l.val_w, row.top()), row.max), &text, theme::bold(f_val), fg(look.lit), Align2::RIGHT_CENTER);
                let bar = bar_of(row);
                let t = value.map_or(0.0, |x| model::bar_pos(&spec, x));
                let saved = v.and_then(|v| model::saved_mark(def.key, v));
                if let Some(m) = model::mark_value(o, slot, saved) {
                    let mx = knob_at(bar, model::bar_pos(&spec, m));
                    if value.is_some() && (mx - knob_at(bar, t)).abs() >= 1.0 {
                        let (top, bot) = mark_span(row);
                        ui.painter().rect_filled(Rect::from_min_max(pos2(mx - 1.5, top), pos2(mx + 1.5, bot)), 0.0, mix(theme::FG, theme::PANEL2, 0.15));
                    }
                }
                if look.hand && value.is_some() {
                    let (lo, hi, step) = old::bar_range(&spec);
                    let b0 = old::to_bar(&spec, value.unwrap_or(spec.min).clamp(spec.min, spec.max));
                    let id = format!("tuning_one_{}", def.key);
                    let (b1, _released) = widgets::slider(ui, &id, bar, b0, lo, hi, step, true, keys);
                    if widgets::range_changed(b1, b0, step)
                        && let Some(x) = model::hand_value(&spec, b1, value.unwrap_or(spec.min))
                    {
                        out.push(Msg::Hand { key: def.key.to_string(), v: FVal::Num(x), auto_on, now });
                    }
                    let moved = !keys.is_empty() || ui.input(|i| i.key_pressed(egui::Key::Tab));
                    if moved && ui.memory(|m| m.has_focus(egui::Id::unique(id.as_str()))) && !ui.clip_rect().contains_rect(row) {
                        ui.scroll_to_rect_animation(row, None, egui::style::ScrollAnimation::none());
                    }
                } else {
                    paint_bar(ui, bar, value.map(|_| t), look.lit);
                }
            }
            RowKind::Text => {
                let Some(&row) = gl.lines.get(line + cell / 2) else { continue };
                let half = (row.width() - 24.0) / 2.0;
                let x0 = row.left() + (cell % 2) as f32 * (half + 24.0);
                cell += 1;
                let r = Rect::from_min_max(pos2(x0, row.top()), pos2(x0 + half, row.bottom()));
                let text = match def.key {
                    "Width" => model::size_text(cam_num(v, "Width"), cam_num(v, model::SIZE_PAIR)),
                    "AcquisitionFrameRate" => model::rate_text(cam_flag(v, "AcquisitionFrameRateEnable"), cam_num(v, def.key), fps),
                    _ => value_text(v, def.key),
                };
                let tw = text_w(ui, &text, theme::bold(l.f_val)).min(r.width());
                label(ui, Rect::from_min_max(r.min, pos2((r.right() - tw - 6.0).max(r.left()), r.bottom())), def.name, font(l.f_name), fg(!quiet), Align2::LEFT_CENTER);
                label(ui, r, &text, theme::bold(l.f_val), fg(!quiet), Align2::RIGHT_CENTER);
            }
        }
    }
}

fn paint_bar(ui: &egui::Ui, bar: Rect, t: Option<f64>, lit: bool) {
    let cy = bar.center().y;
    let track = Rect::from_min_max(pos2(bar.left() + 2.0, cy - 2.0), pos2(bar.right() - 2.0, cy + 2.0));
    let (fg, bg) = if lit { (theme::FG, Color32::from_gray(0x55)) } else { (theme::FG.gamma_multiply(0.5), Color32::from_gray(0x55).gamma_multiply(0.5)) };
    ui.painter().rect_filled(track, 2.0, bg);
    if let Some(t) = t {
        let x = knob_at(bar, t);
        ui.painter().rect_filled(Rect::from_min_max(track.min, pos2(x, track.max.y)), 2.0, fg);
        ui.painter().circle_filled(pos2(x, cy), widgets::KNOB / 2.0, fg);
    }
}

fn gauge(ui: &egui::Ui, r: Rect, line: Rect, value: Option<f64>, mark: Option<f64>, live: bool) {
    let cy = r.center().y;
    let w = r.width();
    let x_of = |b: f64| r.left() + w * (b.clamp(0.0, 255.0) / 255.0) as f32;
    let p = ui.painter();
    p.rect_filled(Rect::from_min_max(pos2(r.left(), cy - 5.0), pos2(r.right(), cy + 5.0)), 0.0, Color32::from_gray(0x38));
    let green = if live { theme::NORMAL } else { mix(theme::NORMAL, theme::PANEL2, 0.6) };
    p.rect_filled(Rect::from_min_max(pos2(x_of(BAND.0), cy - 5.0), pos2(x_of(BAND.1), cy + 5.0)), 0.0, green);
    let needle = value.filter(|_| live).map(|b| x_of(b));
    if let (Some(m), Some(nx)) = (mark, needle) {
        let mx = x_of(m);
        if (mx - nx).abs() >= 1.0 {
            let (top, bot) = mark_span(line);
            p.rect_filled(Rect::from_min_max(pos2(mx - 1.5, top), pos2(mx + 1.5, bot)), 0.0, mix(theme::FG, theme::PANEL2, 0.15));
        }
    }
    if let Some(px) = needle {
        let half = (line.height() / 2.0 - 3.0).min(11.0);
        p.rect_filled(Rect::from_min_max(pos2(px - 3.5, cy - half), pos2(px + 3.5, cy + half)), 0.0, theme::PANEL2);
        p.rect_filled(Rect::from_min_max(pos2(px - 1.5, cy - half), pos2(px + 1.5, cy + half)), 0.0, theme::FG);
    }
}

#[cfg(test)]
#[path = "tuning_one_tests.rs"]
mod tests;
