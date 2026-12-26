//! 검사 탭과 맨 위 줄을 그린다.

use super::layout::{self, Layout, Metrics, Op};
use super::view::{self, Angle, Row};
use super::{Cmd, answer, press, press_face};
use crate::gui::frame_log::part;
use crate::gui::{Action, Frame, Tab, UiState, theme};
use crate::recognize;
use crate::store::Py;
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, Align, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Stroke, pos2, vec2};

const BADGE_BG: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 184);
const CROSS_FG: Color32 = Color32::from_rgba_premultiplied(178, 178, 178, 178);
const CROSS_EDGE: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 115);

fn reg(size: f32) -> FontId {
    FontId::proportional(size)
}

fn fmt(font: FontId, color: Color32) -> TextFormat {
    TextFormat { valign: Align::BOTTOM, ..TextFormat::simple(font, color) }
}

fn line(p: &Painter, rect: Rect, text: &str, font: FontId, color: Color32, align: Align) -> Rect {
    spans(p, rect, &[(text, font, color, 0.0)], align).0
}

type Part<'a> = (&'a str, FontId, Color32, f32);

fn baseline(g: &egui::Galley) -> f32 {
    g.rows.first().and_then(|r| r.row.glyphs.first().map(|gl| r.pos.y + gl.pos.y)).unwrap_or(g.size().y * 0.8)
}

fn spans(p: &Painter, rect: Rect, parts: &[Part], align: Align) -> (Rect, f32) {
    let parts: Vec<&Part> = parts.iter().filter(|pt| !pt.0.is_empty()).collect();
    let mut gs: Vec<(std::sync::Arc<egui::Galley>, f32)> = parts.iter().enumerate().map(|(i, (t, f, c, sp))| (p.layout_no_wrap(t.to_string(), f.clone(), *c), if i == 0 { 0.0 } else { *sp })).collect();
    let total: f32 = gs.iter().map(|(g, sp)| g.size().x + sp).sum();
    if total > rect.width() {
        if let (Some((t, f, c, _)), Some(last)) = (parts.last(), gs.last_mut()) {
            let room = (rect.width() - (total - last.0.size().x - last.1) - last.1).max(1.0);
            let mut job = LayoutJob::single_section(t.to_string(), fmt(f.clone(), *c));
            job.wrap = TextWrapping { max_width: room, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
            last.0 = p.layout_job(job);
        }
    }
    let up = gs.iter().map(|(g, _)| baseline(g)).fold(0.0, f32::max);
    let down = gs.iter().map(|(g, _)| g.size().y - baseline(g)).fold(0.0, f32::max);
    let base_y = rect.center().y - (up + down) / 2.0 + up;
    let w: f32 = gs.iter().map(|(g, sp)| g.size().x + sp).sum();
    let x0 = match align {
        Align::Min => rect.min.x,
        Align::Center => rect.center().x - w / 2.0,
        Align::Max => rect.max.x - w,
    };
    let mut x = x0;
    for (g, sp) in gs {
        x += sp;
        let (b, gw) = (baseline(&g), g.size().x);
        p.galley(pos2(x, base_y - b), g, Color32::WHITE);
        x += gw;
    }
    (Rect::from_min_max(pos2(x0, base_y - up), pos2(x, base_y + down)), base_y)
}

fn at_baseline(p: &Painter, x: f32, base_y: f32, text: &str, font: FontId, color: Color32) {
    let g = p.layout_no_wrap(text.to_string(), font, color);
    let b = baseline(&g);
    p.galley(pos2(x, base_y - b), g, Color32::WHITE);
}

fn para(p: &Painter, at: Pos2, width: f32, mut job: LayoutJob, lh: f32, rows: usize) -> f32 {
    for sec in &mut job.sections {
        sec.format.line_height = Some(lh);
    }
    job.wrap = TextWrapping { max_width: width.max(1.0), max_rows: rows, break_anywhere: false, overflow_character: Some('…') };
    let g = p.layout_job(job);
    let n = g.rows.len().max(1);
    p.galley(at, g, Color32::WHITE);
    n as f32 * lh
}

fn text_w(p: &Painter, text: &str, font: FontId) -> f32 {
    p.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    On,
    Big,
}

fn button(ui: &mut egui::Ui, rect: Rect, id: &str, enabled: bool, look: Look) -> (egui::Response, Color32) {
    let resp = ui.interact(rect, ui.scope_id().with(id), if enabled { Sense::click() } else { Sense::hover() });
    let hover = enabled && resp.hovered();
    let (bg, fg) = match (look, enabled) {
        (Look::Plain, true) => (if hover { theme::HOVER } else { theme::PANEL2 }, theme::FG),
        (Look::Plain | Look::Big, false) => (theme::PANEL2, theme::DIM),
        (Look::On | Look::Big, true) => (if hover { Color32::WHITE } else { theme::INV_BG }, theme::INV_FG),
        (Look::On, false) => (theme::HOVER, theme::FG),
    };
    ui.painter().rect_filled(rect, 0.0, bg);
    crate::gui::records::widgets::outline(ui, resp.has_focus(), rect);
    (resp, fg)
}

fn bar(p: &Painter, rect: Rect, pct: f64, color: Color32) {
    p.rect_filled(rect, 0.0, theme::PANEL2);
    let w = rect.width() * (pct.clamp(0.0, 100.0) as f32) / 100.0;
    p.rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), 0.0, color);
}

fn window_size(ui: &egui::Ui) -> egui::Vec2 {
    ui.ctx().content_rect().size()
}

pub fn top_bar(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let l = Layout::new(window_size(ui));
    ui.allocate_rect(l.top, Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(l.top, 0.0, theme::PANEL);
    for (i, (name, key, tab)) in [("검사", "1", Tab::Inspect), ("기록", "2", Tab::Records)].into_iter().enumerate() {
        let on = s.tab == tab;
        let (resp, fg) = button(ui, l.tabs[i], name, true, if on { Look::On } else { Look::Plain });
        if resp.clicked() {
            s.tab = tab;
        }
        let main = if on { theme::bold(17.0) } else { reg(17.0) };
        spans(&p, l.tabs[i], &[(name, main, fg, 0.0), (key, reg(12.0), fg.gamma_multiply(0.55), 8.0)], Align::Center);
    }
    let (resp, fg) = button(ui, l.settings, "settings", true, Look::Plain);
    line(&p, l.settings, "설정", reg(16.0), fg, Align::Center);
    if resp.clicked() {
        s.drawer = true;
    }
    let st = f.st;
    let now = crate::store::DateTime::now_local();
    let clock = view::clock_text(now.hour, now.minute, now.second);
    let cw = text_w(&p, &clock, reg(18.0));
    let clock_r = Rect::from_min_max(pos2(l.info.max.x - cw, l.info.min.y), l.info.max);
    line(&p, clock_r, &clock, reg(18.0), theme::FG, Align::Max);
    let (cam_ok, cam_text) = view::camera_label(st, f.backend.cam_name().as_deref());
    const DOT: f32 = 16.0;
    let items = [("부품", view::top_product(st)), ("카메라", cam_text)];
    let kw: Vec<f32> = items.iter().enumerate().map(|(i, (k, _))| text_w(&p, k, reg(12.0)) + 8.0 + if i == 1 { DOT } else { 0.0 }).collect();
    let vw: Vec<f32> = items.iter().map(|(_, v)| text_w(&p, v, reg(15.0))).collect();
    let room = (clock_r.min.x - 24.0 - l.info.min.x - 24.0).max(0.0);
    let need: f32 = kw.iter().chain(vw.iter()).sum();
    let k = if need > room && need > 0.0 { room / need } else { 1.0 };
    let mut x = clock_r.min.x - 24.0;
    for i in (0..items.len()).rev() {
        let w = (kw[i] + vw[i]) * k;
        let r = Rect::from_min_max(pos2(x - w, l.info.min.y), pos2(x, l.info.max.y));
        let gap = if i == 1 { 8.0 + DOT } else { 8.0 };
        let (shown, _) = spans(&p, r, &[(items[i].0, reg(12.0), theme::MUTED, 0.0), (&items[i].1, reg(15.0), theme::FG, gap)], Align::Min);
        if i == 1 {
            let dot = pos2(r.min.x + text_w(&p, items[i].0, reg(12.0)) + 8.0 + 6.0, r.center().y);
            p.circle_filled(dot, 6.0, if cam_ok { theme::NORMAL } else { theme::ERROR });
            let area = Rect::from_min_max(shown.min.min(pos2(r.min.x, r.min.y)), pos2(shown.max.x.max(dot.x + 8.0), r.max.y));
            ui.interact(area, ui.scope_id().with("camtip"), Sense::hover()).on_hover_text(view::top_camera(st));
        }
        x -= w + 24.0;
    }
    vec![]
}

pub fn inspect_tab(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame, now_ms: f64) -> Vec<Action> {
    let size = window_size(ui);
    let l = Layout::new(size);
    let m = Metrics::new(size.x, size.y);
    ui.allocate_rect(Rect::from_min_max(l.view.min, l.ci.max), Sense::hover());
    part("ins_cam", || camera(ui, s, f, l.view));
    let mut acts = part("ins_result", || result_cell(ui, s, f, l.res, &m, now_ms));
    let p = ui.painter().clone();
    p.rect_filled(l.band, 0.0, theme::PANEL);
    part("ins_zones", || {
        product_zone(ui, s, f, l.zones[0], &m);
        sys_zone(&p, s, f.st, l.zones[1], &m, now_ms);
        times_zone(&p, f.st, l.zones[2], &m);
        ci_cell(ui, f, l.ci);
    });
    if !crate::gui::doctor::is_open(s) {
        if let Some(q) = s.inspect.ask.clone() {
            acts.extend(ask(ui, s, f.st, &q));
        }
        photo_overlay(ui, s, f);
    }
    acts
}

fn paint_ops(p: &Painter, ops: &[Op]) {
    let c = |v: [u8; 3]| Color32::from_rgb(v[0], v[1], v[2]);
    for op in ops {
        match op {
            Op::Ring { center, radius, width, rgb } => {
                p.circle_stroke(*center, *radius, Stroke::new(*width, c(*rgb)));
            }
            Op::Seg { a, b, width, rgb } => {
                p.line_segment([*a, *b], Stroke::new(*width, c(*rgb)));
            }
            Op::Fill { rect, rgb } => {
                p.rect_filled(*rect, 0.0, c(*rgb));
            }
            Op::Text { pos, size, text, rgb, top } => {
                p.text(*pos, if *top { Align2::LEFT_TOP } else { Align2::LEFT_BOTTOM }, text, theme::bold(size.max(1.0)), c(*rgb));
            }
        }
    }
}

fn badge(p: &Painter, at: Pos2, anchor: Align2, text: &str, color: Color32, max_w: f32) -> Rect {
    let w = (text_w(p, text, reg(15.0)) + 28.0).min(max_w.max(28.0));
    let size = vec2(w, 31.0);
    let r = anchor.anchor_size(at, size);
    p.rect_filled(r, 0.0, BADGE_BG);
    line(p, r.shrink2(vec2(14.0, 7.0)), text, reg(15.0), color, Align::Min);
    r
}

fn cam_overlay(p: &Painter, ir: Rect, info: &crate::camera::CamInfo) {
    let cross = layout::center_cross(ir);
    for seg in cross {
        p.line_segment(seg, Stroke::new(3.0, CROSS_EDGE));
    }
    for seg in cross {
        p.line_segment(seg, Stroke::new(1.0, CROSS_FG));
    }
    badge(p, ir.max, Align2::RIGHT_BOTTOM, &view::cam_info_text(info), theme::FG, ir.width());
}

fn camera(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame, r: Rect) {
    let p = ui.painter_at(r);
    let st = f.st;
    p.rect_filled(r, 0.0, Color32::BLACK);
    let (v, tex) = f.tex.camera(ui.ctx(), f.backend);
    if view::no_picture(st) {} else if let (Some(img), Some(tex)) = (v.img.clone(), tex) {
        if let Some((ir, sc)) = layout::fit_contain(img.w as f32, img.h as f32, r) {
            p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            crate::gui::textures::drawn_hook(&p, ir, v.mark.as_ref());
            paint_ops(&p, &layout::shape_ops(&v.shapes, ir.min, sc));
            if view::cam_overlay_on(st)
                && let Some(info) = f.backend.cam_info()
            {
                cam_overlay(&p, ir, &info);
            }
        }
    }
    match view::face_badge(st) {
        Some(face) if face.is_empty() => {}
        Some(face) => {
            let w = (text_w(&p, &face, theme::bold(24.0)) + 32.0).min(r.width().max(32.0));
            let br = Rect::from_min_size(r.min, vec2(w, 44.0));
            p.rect_filled(br, 0.0, BADGE_BG);
            line(&p, br.shrink2(vec2(16.0, 8.0)), &face, theme::bold(24.0), theme::FG, Align::Min);
        }
        None => {
            badge(&p, r.min, Align2::LEFT_TOP, &view::badge(st), theme::FG, r.width());
        }
    }
    if let Some((t, _)) = &s.inspect.auto_note {
        badge(&p, pos2(r.min.x, r.max.y), Align2::LEFT_BOTTOM, t, theme::FG, r.width());
    }
}

fn result_cell(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame, r: Rect, m: &Metrics, now_ms: f64) -> Vec<Action> {
    let st = f.st;
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, theme::PANEL);
    let inner = r.shrink2(vec2(12.0, m.res_pad_y));
    let (x0, w, gap) = (inner.min.x, inner.width(), m.res_gap);
    let mut y = inner.min.y;
    let mut acts = vec![];

    if let Some(u) = view::unit_view(st) {
        let row = Rect::from_min_size(pos2(x0, y), vec2(w, m.unit_btn_h));
        let cw = text_w(&p, view::UNIT_CLEAR_TEXT, reg(14.0)) + 16.0;
        let cr = Rect::from_min_max(pos2(row.max.x - cw, row.min.y), row.max);
        let (resp, fg) = button(ui, cr, "clear_unit", view::unit_clear(st).is_some(), Look::Plain);
        line(&p, cr, view::UNIT_CLEAR_TEXT, reg(14.0), fg, Align::Center);
        if resp.clicked() {
            acts.extend(press(s, Cmd::ClearUnit, st));
        }
        let room = Rect::from_min_max(row.min, pos2(cr.min.x - 10.0, row.max.y));
        let fits = |t: &str| text_w(&p, t, reg(15.0)) <= room.width();
        let least = view::done_least(&u.done_short);
        let done = if fits(&u.done) { u.done.as_str() } else if fits(&u.done_short) { u.done_short.as_str() } else { least };
        let shown = line(&p, room, done, reg(15.0), theme::FG, Align::Min);
        if !u.title.is_empty() {
            ui.interact(shown, ui.scope_id().with("udone"), Sense::hover()).on_hover_text(&u.title);
        }
        y += m.unit_btn_h + gap;
        let fh = m.face_h();
        let n = u.faces.len().max(1) as f32;
        let cw = (w - 2.0 * (n - 1.0)) / n;
        for (i, c) in u.faces.iter().enumerate() {
            let cr = Rect::from_min_size(pos2(x0 + i as f32 * (cw + 2.0), y), vec2(cw, fh));
            let (resp, _) = button(ui, cr, &format!("face{}", c.k), !c.disabled, if c.on { Look::On } else { Look::Plain });
            if u.read_only {
                ui.painter().rect_filled(cr, 0.0, if c.on { theme::INV_BG } else { theme::PANEL2 });
                crate::gui::records::widgets::outline(ui, resp.has_focus(), cr);
            }
            let (label, num) = if c.on { (theme::INV_FG, theme::INV_FG) } else { (theme::MUTED, if c.none && !c.gap { theme::DIM } else if c.gap { theme::MUTED } else { theme::FG }) };
            line(&p, Rect::from_min_size(pos2(cr.min.x + 5.0, cr.min.y + m.face_pad_top), vec2(cw - 10.0, m.face_span_lh)), &format!("{}면", c.k), reg(12.0), label, Align::Min);
            let font = if c.small { reg(13.0) } else if c.none { reg(m.face_num) } else { theme::bold(m.face_num) };
            let num_y = cr.min.y + m.face_pad_top + m.face_span_lh + 1.0;
            line(&p, Rect::from_min_size(pos2(cr.min.x + 5.0, num_y), vec2(cw - 10.0, m.face_num_lh())), &c.text, font, num, Align::Min);
            let resp = resp.on_hover_text(&c.tip);
            if resp.clicked() && !u.read_only {
                acts.extend(press_face(s, c.k, st));
            }
        }
        y += fh + gap;
    }

    let (rv, res) = view::result_view(st);
    line(&p, Rect::from_min_size(pos2(x0, y), vec2(w, 16.0)), &rv.basis, reg(12.0), theme::MUTED, Align::Min);
    y += 16.0 + gap;

    let col = (w - 12.0) / 2.0;
    let big_h = m.big_lh;
    let num_c = if rv.nores { theme::DIM } else { theme::FG };
    for (i, (cap, val)) in [("스코어", &rv.score), ("찾은 나사", &rv.found)].into_iter().enumerate() {
        let cx = x0 + i as f32 * (col + 12.0);
        line(&p, Rect::from_min_size(pos2(cx, y), vec2(col, 16.0)), cap, reg(12.0), theme::MUTED, Align::Min);
        line(&p, Rect::from_min_size(pos2(cx, y + 16.0), vec2(col, big_h)), val, theme::bold(m.big_num), num_c, Align::Min);
    }
    let (bar_gap, bar_h) = if m.low { (3.0, 4.0) } else { (4.0, 6.0) };
    bar(&p, Rect::from_min_size(pos2(x0, y + 16.0 + big_h + bar_gap), vec2(col, bar_h)), rv.score_bar, theme::FG);
    let extra = view::shown_extra(&rv.extra);
    let extra_h: f32 = if extra.is_empty() {
        0.0
    } else {
        line(&p, Rect::from_min_size(pos2(x0 + col + 12.0, y + 16.0 + big_h + m.extra_mt), vec2(col, m.extra_lh)), &extra, reg(12.0), theme::FG, Align::Min);
        m.extra_mt + m.extra_lh
    };
    y += 16.0 + big_h + extra_h.max(bar_gap + bar_h) + gap;

    if !(m.low && rv.nores) {
        let lines = res.map_or_else(|| recognize::lines_on(st), |r| !recognize::no_lines(r));
        stats_row(&p, pos2(x0, y), w, &rv, num_c, lines);
        y += 23.0 + gap;
    }

    if let Some((big, sub)) = view::pane_state(&rv, st) {
        let c = if rv.off { theme::MUTED } else { theme::FG };
        let mut job = LayoutJob::default();
        if !big.is_empty() {
            job.append(big, 0.0, fmt(theme::bold(16.0), c));
        }
        job.append(sub, if big.is_empty() { 0.0 } else { 8.0 }, fmt(reg(14.0), c));
        y += para(&p, pos2(x0, y), w, job, 20.0, 3) + gap;
    }
    if !rv.hint.is_empty() {
        let (size, lh, rows) = if m.low { (13.0, 17.0, 2) } else { (14.0, 20.0, 3) };
        y += para(&p, pos2(x0, y), w, LayoutJob::single_section(rv.hint.clone(), fmt(reg(size), theme::FG)), lh, rows) + gap;
    }

    if let Some(a) = view::alert_text(st) {
        let (font, lh, px) = (reg(m.alert_font), m.alert_lh, m.alert_pad_x);
        let mut job = LayoutJob::single_section("알림 ".to_string(), fmt(font.clone(), theme::MUTED));
        job.append(&a, 0.0, fmt(font, theme::FG));
        let rows = m.alert_rows();
        let g = p.layout_job(LayoutJob { wrap: TextWrapping { max_width: w - 2.0 * px, max_rows: rows, ..Default::default() }, ..job.clone() });
        let h = g.rows.len().max(1) as f32 * lh + 16.0;
        p.rect_filled(Rect::from_min_size(pos2(x0, y), vec2(w, h)), 0.0, theme::PANEL2);
        para(&p, pos2(x0 + px, y + 8.0), w - 2.0 * px, job, lh, rows);
        y += h + gap;
    }

    let c = view::controls(st, s.inspect.capturing);
    let msg_job = LayoutJob::single_section(s.inspect.msg.clone(), fmt(reg(13.0), theme::FG));
    let hinted_low = m.low && !rv.hint.is_empty();
    let msg_rows = if s.inspect.msg.is_empty() { if m.low { 0 } else { 1 } } else { p.layout_job(LayoutJob { wrap: TextWrapping { max_width: w, max_rows: 2, ..Default::default() }, ..msg_job.clone() }).rows.len().clamp(1, 2) };
    let ctl_h = msg_rows as f32 * 18.0 + if msg_rows > 0 { 4.0 } else { 0.0 } + if c.view_only { 18.0 + 4.0 } else { 0.0 } + m.go_h;
    let ctl_y = inner.max.y - ctl_h;
    let list = view::screws_view(st, res);
    let angles = shows_angles(st, &list);
    if let Some(row) = layout::list_bar(Rect::from_min_max(pos2(x0, y), pos2(x0 + w, ctl_y - gap)), m.unit_btn_h) {
        if list_bar(ui, &p, row, &list, angles, m, view::face_delete(st).is_some()) {
            acts.extend(press(s, Cmd::DeleteFace, st));
        }
        y += m.unit_btn_h + gap;
    }
    para(&p, pos2(x0, ctl_y), w, msg_job, 18.0, 2);
    let mut by = ctl_y + msg_rows as f32 * 18.0 + if msg_rows > 0 { 4.0 } else { 0.0 };
    if c.view_only {
        line(&p, Rect::from_min_size(pos2(x0, by), vec2(w, 18.0)), "보기 전용 (조작은 장치 화면에서)", reg(13.0), theme::MUTED, Align::Min);
        by += 22.0;
    }
    let go = Rect::from_min_size(pos2(x0, by), vec2(w, m.go_h));
    let split = c.cancel_text.as_deref().map(|text| (layout::go_split(go), text));
    let yes_r = split.as_ref().map_or(go, |((yes, _), _)| *yes);
    let font_for = |text: &str, base: FontId, width: f32| FontId::new(layout::fit_font(base.size, text_w(&p, text, base.clone()), width), base.family);
    let (resp, fg) = button(ui, yes_r, "capture", c.capture_enabled, Look::Big);
    let font = if split.is_some() { font_for(&c.capture_text, theme::bold(m.go_font), yes_r.width()) } else { theme::bold(m.go_font) };
    line(&p, yes_r, &c.capture_text, font, fg, Align::Center);
    let click_ok = |s: &UiState, resp: &egui::Response| super::click_ok(s.inspect.cancel_click, now_ms, resp.interact_pointer_pos());
    if resp.clicked() && click_ok(s, &resp) {
        acts.extend(press(s, Cmd::Capture, st));
    }
    if let Some(((_, no_r), text)) = split {
        let (resp, fg) = button(ui, no_r, "capture_cancel", c.cancel_enabled, Look::Plain);
        line(&p, no_r, text, font_for(text, reg(m.go_font), no_r.width()), fg, Align::Center);
        if resp.clicked() && click_ok(s, &resp) {
            acts.extend(press(s, Cmd::Cancel, st));
            s.inspect.cancel_click = resp.interact_pointer_pos().map(|_| (now_ms, no_r));
        }
    }

    let list_r = Rect::from_min_max(pos2(x0, y), pos2(x0 + w, (ctl_y - gap).max(y)));
    screws(ui, s, f, list_r, list, angles, if hinted_low { 23.0 } else { m.row_h });
    acts
}

fn stats_row(p: &Painter, at: Pos2, w: f32, rv: &view::ResultView, num_c: Color32, lines: bool) {
    p.hline(at.x..=at.x + w, at.y + 0.5, Stroke::new(1.0, theme::LINE));
    let stats = [("각도 읽음", &rv.read), ("못 읽음", &rv.unread), ("가장 큰 각도", &rv.max_angle), ("가장 낮은 신뢰도", &rv.min_conf)];
    let stats = if lines { &stats[..] } else { &stats[3..] };
    let font = if rv.nores { reg(15.0) } else { theme::bold(15.0) };
    let sw: Vec<f32> = stats.iter().map(|(k, v)| text_w(p, k, reg(12.0)) + 5.0 + text_w(p, v, font.clone())).collect();
    let spare = ((w - sw.iter().sum::<f32>()) / 3.0).max(8.0);
    let mut sx = at.x;
    for ((k, v), sw) in stats.iter().zip(&sw) {
        spans(p, Rect::from_min_size(pos2(sx, at.y + 5.0), vec2(*sw + 1.0, 18.0)), &[(k, reg(12.0), theme::MUTED, 0.0), (v, font.clone(), num_c, 5.0)], Align::Min);
        sx += sw + spare;
    }
}

fn shows_angles(st: &Py, list: &view::ListView) -> bool {
    recognize::angle_head(recognize::lines_on(st), list.rows.iter().filter_map(view::angle_cell))
}

fn list_bar(ui: &mut egui::Ui, p: &Painter, row: Rect, list: &view::ListView, angles: bool, m: &Metrics, enabled: bool) -> bool {
    let bw = text_w(p, view::FACE_DELETE_TEXT, reg(14.0)) + 16.0;
    let br = Rect::from_min_max(pos2(row.max.x - bw, row.min.y), row.max);
    if let Some(head) = &list.head {
        let note = if head.note.is_empty() { String::new() } else { format!(" · {}", head.note) };
        let font = reg(if m.low { 13.0 } else { 15.0 });
        let room = Rect::from_min_max(row.min, pos2(br.min.x - 10.0, row.max.y));
        let (shown, _) = spans(p, room, &[(&head.sum, font.clone(), theme::FG, 0.0), (&note, font, theme::MUTED, 0.0)], Align::Min);
        let tip = if angles { head.tip.as_str() } else { view::tip_without_angle(&head.tip) };
        if !tip.is_empty() {
            ui.interact(shown, ui.scope_id().with("listtip"), Sense::hover()).on_hover_text(tip);
        }
    }
    let (resp, fg) = button(ui, br, "delete_face", enabled, Look::Plain);
    line(p, br, view::FACE_DELETE_TEXT, reg(14.0), fg, Align::Center);
    resp.clicked()
}

fn screws(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame, r: Rect, list: view::ListView, angles: bool, row_h: f32) {
    let p = ui.painter_at(r);
    if list.key != s.inspect.list_key {
        s.inspect.list_key = list.key.clone();
        s.inspect.scroll_now = true;
    }
    if list.head.is_none() {
        return;
    }
    let cols = layout::screw_columns(r.width(), row_h);
    let cx = |i: usize| r.min.x + cols[i].0;
    let hr = Rect::from_min_size(r.min, vec2(r.width(), 16.0));
    let body = Rect::from_min_max(pos2(r.min.x, hr.max.y + 3.0), r.max);
    if body.height() < row_h / 2.0 {
        return;
    }
    if angles {
        line(&p, Rect::from_min_size(pos2(cx(2), hr.min.y), vec2(cols[2].1, 16.0)), "각도", reg(12.0), theme::MUTED, Align::Min);
    }
    line(&p, Rect::from_min_max(pos2(cx(3), hr.min.y), pos2(r.max.x, hr.max.y)), "신뢰도", reg(12.0), theme::MUTED, Align::Max);
    p.hline(r.min.x..=r.max.x, hr.max.y + 2.5, Stroke::new(1.0, theme::LINE));
    let scroll_now = std::mem::take(&mut s.inspect.scroll_now);
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        egui::ScrollArea::vertical().id_salt("screws").auto_shrink([false, false]).min_scrolled_height(0.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let mut now_rects: Vec<Rect> = vec![];
            for row in &list.rows {
                let (rr, _) = ui.allocate_exact_size(vec2(body.width(), row_h), Sense::hover());
                if !ui.is_rect_visible(rr) {
                    if matches!(row, Row::Screw { now: true, .. } | Row::Note { now: true, .. }) {
                        now_rects.push(rr);
                    }
                    continue;
                }
                let rp = ui.painter().clone();
                screw_row(ui, &rp, f, rr, row, &cols);
                if matches!(row, Row::Screw { now: true, .. } | Row::Note { now: true, .. }) {
                    now_rects.push(rr);
                }
            }
            if scroll_now {
                if let (Some(a), Some(z)) = (now_rects.first(), now_rects.last()) {
                    let block = a.union(*z);
                    let align = if block.height() > body.height() { Some(Align::TOP) } else { None };
                    ui.scroll_to_rect(if align.is_some() { *a } else { block }, align);
                }
            }
        });
    });
}

fn screw_row(ui: &mut egui::Ui, p: &Painter, f: &mut Frame, rr: Rect, row: &Row, cols: &[(f32, f32); 5]) {
    let now = matches!(row, Row::Screw { now: true, .. } | Row::Note { now: true, .. });
    let inner = Rect::from_min_max(rr.min, pos2(rr.max.x, rr.max.y - 1.0));
    if now {
        p.rect_filled(inner, 0.0, theme::HOVER);
    }
    p.hline(rr.min.x..=rr.max.x, rr.max.y - 0.5, Stroke::new(1.0, if now { theme::BG } else { theme::LINE }));
    let cell = |i: usize| Rect::from_min_size(pos2(rr.min.x + cols[i].0, inner.min.y), vec2(cols[i].1, inner.height()));
    match row {
        Row::Screw { photo, name, angle, conf, dim, .. } => {
            if let Some((url, i, cells)) = photo {
                let side = inner.height() - 1.0;
                let ph = Rect::from_center_size(pos2(rr.min.x + side / 2.0, inner.center().y), vec2(side, side));
                let a = if *dim { 0.5 } else { 1.0 };
                p.rect_filled(ph, 0.0, Color32::BLACK.gamma_multiply(a));
                if let Some(t) = f.tex.get(ui.ctx(), f.backend, url) {
                    let n = (*cells).max(1) as f32;
                    let uv = Rect::from_min_max(pos2(*i as f32 / n, 0.0), pos2((*i + 1) as f32 / n, 1.0));
                    p.image(t.id(), ph, uv, Color32::WHITE.gamma_multiply(a));
                }
            }
            let soft = if *dim { theme::MUTED } else { theme::FG };
            line(p, cell(1), name, reg(14.0), soft, Align::Min);
            match angle {
                Angle::Deg(d) => line(p, cell(2), d, theme::bold(16.0), theme::FG, Align::Min),
                Angle::Status(t) => line(p, cell(2), t, reg(13.0), theme::MUTED, Align::Min),
            };
            line(p, cell(3), &conf.map_or_else(|| "-".to_string(), |c| c.to_string()), reg(14.0), soft, Align::Max);
            let b = cell(4);
            bar(p, Rect::from_center_size(b.center(), vec2(b.width(), 3.0)), conf.unwrap_or(0) as f64, theme::FG);
        }
        Row::Note { tag, text, .. } => {
            line(p, cell(1), tag, reg(14.0), theme::MUTED, Align::Min);
            let wide = Rect::from_min_max(cell(2).min, pos2(rr.max.x, inner.max.y));
            line(p, wide, text, reg(13.0), theme::MUTED, Align::Min);
        }
    }
}

fn zone_inner(p: &Painter, z: Rect, first: bool) -> Rect {
    if !first {
        p.vline(z.min.x + 0.5, z.min.y..=z.max.y, Stroke::new(1.0, theme::LINE));
    }
    Rect::from_min_max(pos2(z.min.x + if first { 12.0 } else { 13.0 }, z.min.y + 10.0), pos2(z.max.x - 12.0, z.max.y - 10.0))
}

fn product_zone(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame, z: Rect, m: &Metrics) {
    let p = ui.painter_at(z);
    let r = zone_inner(&p, z, true);
    let (t, n) = (m.band_t, m.band_n);
    let lh = t * 1.45;
    let v = view::product_view(f.st);
    let mut y = r.min.y;
    line(&p, Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), t * 1.3)), "대상 부품", reg(t), theme::MUTED, Align::Min);
    if view::can_register(f.st) {
        let bw = text_w(&p, view::REGISTER_TEXT, reg(13.0)) + 20.0;
        let br = Rect::from_min_size(pos2(r.max.x - bw, r.min.y - 3.0), vec2(bw, 26.0));
        let (resp, fg) = button(ui, br, "open_register", true, Look::Plain);
        line(&ui.painter_at(z), br, view::REGISTER_TEXT, reg(13.0), fg, Align::Center);
        if resp.clicked() {
            if crate::gui::register_easy::easy_entry(f.st) {
                crate::gui::register_easy::request_open(ui.ctx());
            } else {
                s.register = true;
            }
        }
    }
    y += t * 1.3 + 4.0;
    spans(&p, Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), n * 1.15)), &[(&v.code, theme::mono_bold(n), theme::FG, 0.0), (&v.name, reg(t + 3.0), theme::FG, 12.0)], Align::Min);
    y += n * 1.15 + 4.0;
    line(&p, Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), lh)), &v.note, reg(t), theme::MUTED, Align::Min);
    y += lh + 4.0;
    let rows = [("나사 수", &v.spots, &v.spots_tip), ("인식 모델", &v.model, &v.model_full), ("펜 색", &v.pen, &v.pen), ("오늘 검사", &v.today, &v.today)];
    let dt = rows.iter().map(|(k, ..)| text_w(&p, k, reg(t))).fold(0.0, f32::max) + 12.0;
    for (i, (k, val, tip)) in rows.iter().enumerate() {
        let ry = y + i as f32 * lh;
        line(&p, Rect::from_min_size(pos2(r.min.x, ry), vec2(dt, lh)), k, reg(t), theme::MUTED, Align::Min);
        let shown = line(&p, Rect::from_min_max(pos2(r.min.x + dt, ry), pos2(r.max.x, ry + lh)), val, reg(t), theme::FG, Align::Min);
        if tip != val {
            ui.interact(shown, ui.scope_id().with(("prtip", i)), Sense::hover()).on_hover_text(tip.as_str());
        }
    }
    y += 4.0 * lh + 4.0;
    let h = (r.max.y - y - 2.0).min(72.0 - 2.0);
    if v.thumbs.is_empty() || h < 8.0 || m.low {
        return;
    }
    let k = v.thumbs.len() as f32;
    let cw = ((r.width() - 4.0 * (k - 1.0)) / k).min(88.0);
    for (i, (face, url)) in v.thumbs.iter().enumerate() {
        let br = Rect::from_min_size(pos2(r.min.x + i as f32 * (cw + 4.0), y + 2.0), vec2(cw, h));
        p.rect_filled(br, 0.0, Color32::BLACK);
        if let Some(tex) = f.tex.get(ui.ctx(), f.backend, url) {
            let [iw, ih] = tex.resolution();
            p.image(tex.id(), br, layout::cover_uv(iw as f32, ih as f32, br.width(), br.height()), Color32::WHITE);
        }
        let label = format!("{face}면");
        let lw = text_w(&p, &label, reg(11.0)) + 10.0;
        let lr = Rect::from_min_size(br.min, vec2(lw.min(br.width()), 16.0));
        p.rect_filled(lr, 0.0, BADGE_BG);
        line(&p, lr, &label, reg(11.0), theme::FG, Align::Center);
        let hit = ui.interact(br, ui.scope_id().with(("prthumb", *face)), Sense::click()).on_hover_text(format!("{face}면 사진 크게 보기"));
        crate::gui::records::widgets::outline(ui, hit.has_focus(), br);
        if hit.clicked() {
            hit.surrender_focus();
            s.inspect.photo = view::photo_big(f.st, *face);
        }
    }
}

fn photo_overlay(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) {
    let Some(big) = s.inspect.photo.clone() else { return };
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect();
    let l = layout::photo_big(screen);
    let clicked = egui::Area::new(egui::Id::unique("inspect_photo"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(&ctx, |ui| {
            crate::gui::records::widgets::modal(ui);
            let resp = ui.allocate_rect(screen, Sense::CLICK).on_hover_cursor(egui::CursorIcon::PointingHand);
            let p = ui.painter().clone();
            p.rect_filled(screen, 0.0, Color32::from_black_alpha(224));
            if let Some(tex) = f.tex.get(&ctx, f.backend, &big.url) {
                let [iw, ih] = tex.resolution();
                if let Some((at, _)) = layout::fit_contain(iw as f32, ih as f32, l.img) {
                    p.image(tex.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
            }
            p.rect_filled(l.bar, 0.0, theme::PANEL);
            let close = "닫기 (Esc)";
            let cw = text_w(&p, close, reg(15.0));
            line(&p, Rect::from_min_max(pos2(l.text.max.x - cw, l.text.min.y), l.text.max), close, reg(15.0), theme::MUTED, Align::Min);
            line(&p.with_clip_rect(Rect::from_min_max(l.text.min, pos2(l.text.max.x - cw - 16.0, l.text.max.y))), l.text, &big.caption, reg(15.0), theme::FG, Align::Min);
            resp.clicked()
        })
        .inner;
    if clicked {
        s.inspect.photo = None;
    }
}

fn chart_pt(c: Rect, x: f64, y: f64) -> Pos2 {
    pos2(c.min.x + (x as f32) / 120.0 * c.width(), c.min.y + (y as f32) / 40.0 * c.height())
}

fn chart_axis(p: &Painter, c: Rect) {
    p.hline(c.min.x..=c.max.x, chart_pt(c, 0.0, 39.5).y, Stroke::new(1.0, theme::DIM));
}

fn mrow(p: &Painter, r: Rect, k: &str, v: &str, t: f32) {
    let kw = text_w(p, k, reg(t));
    line(p, r, k, reg(t), theme::MUTED, Align::Min);
    line(p, Rect::from_min_max(pos2(r.min.x + kw + 8.0, r.min.y), r.max), v, reg(t), theme::FG, Align::Max);
}

fn sys_zone(p: &Painter, s: &mut UiState, st: &Py, z: Rect, m: &Metrics, now_ms: f64) {
    let p = p.with_clip_rect(z);
    let r = zone_inner(&p, z, false);
    let (t, n) = (m.band_t, m.band_n);
    let lh = t * 1.45;
    let v = view::sys_view(st);
    line(&p, Rect::from_min_size(r.min, vec2(r.width(), t * 1.3)), "컴퓨팅 리소스", reg(t), theme::MUTED, Align::Min);
    let top = r.min.y + t * 1.3 + 4.0;
    let c1 = (r.width() - 16.0) * 0.4;
    let left = Rect::from_min_max(pos2(r.min.x, top), pos2(r.min.x + c1, r.max.y));
    let right = Rect::from_min_max(pos2(left.max.x + 16.0, top), pos2(r.max.x, r.max.y));
    let mh = n * 0.8 * 1.15;
    let mr = Rect::from_min_size(left.min, vec2(left.width(), mh));
    let (_, base) = spans(&p, mr, &[(&v.cpu.0, theme::bold(n * 0.8), theme::FG, 0.0), (v.cpu.1, reg(t), theme::MUTED, 4.0)], Align::Max);
    at_baseline(&p, mr.min.x, base, "CPU", reg(t), theme::MUTED);
    let mut y = mr.max.y + 6.0;
    let small = (t - 2.0).max(10.0);
    let rh = small * 1.35;
    let rows = view::core_rows(&v.cores);
    let name_w = rows.iter().map(|r| text_w(&p, &r.0, reg(small))).fold(0.0, f32::max) + 8.0;
    let val_w = text_w(&p, "100%", reg(small)) + 8.0;
    for (name, val, pct) in &rows {
        let row = Rect::from_min_size(pos2(left.min.x, y), vec2(left.width(), rh));
        line(&p, row, name, reg(small), theme::MUTED, Align::Min);
        line(&p, row, val, reg(small), theme::FG, Align::Max);
        bar(&p, Rect::from_min_max(pos2(row.min.x + name_w, row.center().y - 3.0), pos2(row.max.x - val_w, row.center().y + 3.0)), *pct, theme::FG);
        y += rh + 2.0;
    }
    y += 4.0;
    let cap_y = left.max.y - t * 1.3;
    let chart = Rect::from_min_max(pos2(left.min.x, y), pos2(left.max.x, (cap_y - 4.0).max(y)));
    chart_axis(&p, chart);
    let pts: Vec<Pos2> = view::cpu_points(&s.inspect.cpu, now_ms).iter().map(|q| chart_pt(chart, q[0], q[1])).collect();
    if pts.len() >= 2 {
        p.add(egui::Shape::line(pts, Stroke::new(1.5, theme::FG)));
    }
    line(&p, Rect::from_min_max(pos2(left.min.x, cap_y), left.max), "최근 60초", reg(t), theme::MUTED, Align::Min);
    let bar_row = lh + 6.0 + 3.0;
    let plain_row = lh + 3.0;
    let fixed = bar_row + plain_row + if v.npu.is_some() { plain_row } else { 0.0 } + bar_row;
    let chart_h = ((right.height() - fixed) / 2.0 - 6.0).clamp(0.0, 64.0);
    let mut y = right.min.y;
    let row = |y: &mut f32, k: &str, val: &str, bar_pct: Option<f64>| {
        mrow(&p, Rect::from_min_size(pos2(right.min.x, *y), vec2(right.width(), lh)), k, val, t);
        *y += lh;
        if let Some(b) = bar_pct {
            bar(&p, Rect::from_min_size(pos2(right.min.x, *y + 2.0), vec2(right.width(), 4.0)), b, theme::FG);
            *y += 6.0;
        }
        *y += 3.0;
    };
    let chart = |y: &mut f32, pts: Vec<[f64; 2]>| {
        if chart_h < 12.0 {
            return;
        }
        let c = Rect::from_min_size(pos2(right.min.x, *y), vec2(right.width(), chart_h));
        chart_axis(&p, c);
        let pts: Vec<Pos2> = pts.iter().map(|q| chart_pt(c, q[0], q[1])).collect();
        if pts.len() >= 2 {
            p.add(egui::Shape::line(pts, Stroke::new(1.5, theme::FG)));
        }
        *y += chart_h + 6.0;
    };
    row(&mut y, "메모리", &v.mem, Some(v.mem_bar));
    chart(&mut y, view::cpu_points(&s.inspect.mem, now_ms));
    row(&mut y, "온도", &v.temp, None);
    chart(&mut y, view::temp_points(&s.inspect.temp, now_ms));
    if let Some(npu) = &v.npu {
        row(&mut y, "NPU", npu, None);
    }
    row(&mut y, "디스크 공간", &v.disk_space, Some(v.disk_bar));
}

fn times_zone(p: &Painter, st: &Py, z: Rect, m: &Metrics) {
    let p = p.with_clip_rect(z);
    let r = zone_inner(&p, z, false);
    let (t, n) = (m.band_t, m.band_n);
    let lh = t * 1.45;
    let v = view::times_view(st);
    line(&p, Rect::from_min_size(r.min, vec2(r.width(), t * 1.3)), "처리 시간", reg(t), theme::MUTED, Align::Min);
    let y = r.min.y + t * 1.3 + 4.0;
    let head_h = (n * 1.15).max(2.0 * lh);
    let rows = [("인식 시간", &v.det, theme::FG), ("각도 시간", &v.ang, theme::MUTED)];
    let rows = if view::shows_angle_time(st) { &rows[..] } else { &rows[..1] };
    let dd = rows.iter().map(|(_, s, _)| text_w(&p, s, reg(t))).fold(0.0, f32::max);
    let dt = ["인식 시간", "각도 시간"].iter().map(|s| text_w(&p, s, reg(t))).fold(0.0, f32::max) + 14.0;
    let x1 = r.max.x;
    let kx = x1 - dd - 10.0 - dt;
    let (size, unit) = layout::time_head(n, text_w(&p, &v.all, theme::bold(n)), 4.0 + text_w(&p, "ms", reg(t)), kx - r.min.x);
    spans(&p, Rect::from_min_size(pos2(r.min.x, y + head_h - n * 1.15), vec2(r.width() * 0.5, n * 1.15)), &[(&v.all, theme::bold(size), theme::FG, 0.0), (if unit { "ms" } else { "" }, reg(t), theme::MUTED, 4.0)], Align::Min);
    for (i, &(k, val, sq)) in rows.iter().enumerate() {
        let ry = y + head_h - 2.0 * lh + i as f32 * lh;
        p.rect_filled(Rect::from_center_size(pos2(kx + 4.0, ry + lh / 2.0), vec2(8.0, 8.0)), 0.0, sq);
        line(&p, Rect::from_min_size(pos2(kx + 14.0, ry), vec2(dt - 14.0, lh)), k, reg(t), theme::MUTED, Align::Min);
        line(&p, Rect::from_min_size(pos2(x1 - dd, ry), vec2(dd, lh)), val, reg(t), theme::FG, Align::Max);
    }
    let by = y + head_h + 4.0;
    let br = Rect::from_min_size(pos2(r.min.x, by), vec2(r.width(), 6.0));
    p.rect_filled(br, 0.0, theme::PANEL2);
    let (d, a) = (v.bars.0.clamp(0.0, 100.0) as f32, v.bars.1.clamp(0.0, 100.0) as f32);
    p.rect_filled(Rect::from_min_size(br.min, vec2(br.width() * d / 100.0, 6.0)), 0.0, theme::FG);
    p.rect_filled(Rect::from_min_size(pos2(br.min.x + br.width() * d / 100.0, by), vec2(br.width() * a / 100.0, 6.0)), 0.0, theme::MUTED);
    let cap_y = r.max.y - t * 1.3;
    let chart = Rect::from_min_max(pos2(r.min.x, by + 10.0), pos2(r.max.x, (cap_y - 4.0).max(by + 10.0)));
    chart_axis(&p, chart);
    for b in view::time_bars(&v.totals) {
        let rect = Rect::from_min_max(chart_pt(chart, b.x, b.y), chart_pt(chart, b.x + b.w, b.y + b.h));
        p.rect_filled(rect, 0.0, if b.last { theme::FG } else { theme::DIM });
    }
    line(&p, Rect::from_min_max(pos2(r.min.x, cap_y), r.max), &v.caption, reg(t), theme::MUTED, Align::Min);
}

fn ci_cell(ui: &mut egui::Ui, f: &mut Frame, r: Rect) {
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, theme::PANEL);
    let inner = r.shrink(8.0);
    let foot = Rect::from_min_max(pos2(inner.min.x, inner.max.y - 16.0), inner.max);
    let bx = Rect::from_min_max(inner.min, pos2(inner.max.x, foot.min.y - 4.0));
    let (src, up) = view::ci_view(f.st);
    let tex = src.as_deref().and_then(|s| f.tex.get(ui.ctx(), f.backend, s));
    if let Some(t) = tex {
        p.rect_filled(bx, 0.0, theme::INV_BG);
        let [w, h] = t.resolution();
        if let Some((ir, _)) = layout::fit_contain(w as f32, h as f32, bx.shrink(16.0)) {
            p.image(t.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
    line(&p, foot, "나사 검사", reg(11.0), theme::DIM, Align::Min);
    line(&p, foot, &up, reg(11.0), theme::DIM, Align::Max);
}

fn ask(ui: &egui::Ui, s: &mut UiState, st: &Py, q: &str) -> Vec<Action> {
    let what = s.inspect.ask_do.clone();
    if let super::AskDo::Pick(faces) = &what {
        let (labels, close) = super::view::pick_buttons(faces);
        let said = crate::gui::records::widgets::choose_with(ui.ctx(), "inspect_pick", q, &labels, close);
        return match said {
            Some(crate::gui::records::widgets::Chose::Pick(i)) => faces.get(i).map(|&k| super::pick(s, k)).unwrap_or_default(),
            Some(crate::gui::records::widgets::Chose::Close) => answer(s, false, st),
            None => vec![],
        };
    }
    let (yes, no) = what.buttons();
    let said = crate::gui::records::widgets::confirm_with(ui.ctx(), "inspect_ask", q, yes, no);
    said.map(|yes| answer(s, yes, st)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{CamInfo, CamStats};
    use crate::gui::fake::Fake;
    use crate::gui::{Backend, Textures};
    use std::path::Path;
    use std::time::Instant;

    fn scene(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gui_a/scenes").join(name)
    }

    fn info() -> CamInfo {
        CamInfo { focus: Some(412.0), brightness: Some(128.0), fps: Some(30.0), basler: true, stats: CamStats { exposure_ms: Some(8.2), gain_db: Some(0.0), temp_c: Some(41.5) } }
    }

    fn paint(backend: &dyn Backend) -> (Vec<(String, Rect)>, Vec<[Pos2; 2]>, Option<Rect>) {
        fn walk(s: &egui::Shape, texts: &mut Vec<(String, Rect)>, segs: &mut Vec<[Pos2; 2]>, pic: &mut Option<Rect>) {
            match s {
                egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, texts, segs, pic)),
                egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()))),
                egui::Shape::LineSegment { points, .. } => segs.push(*points),
                egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() && pic.is_none() => {
                    *pic = Some(m.vertices.iter().fold(Rect::NOTHING, |r, v| r.union(Rect::from_min_max(v.pos, v.pos))));
                }
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        theme::style(&ctx);
        let mut tex = Textures::default();
        let mut s = UiState::default();
        let (mut texts, mut segs, mut pic) = (vec![], vec![], None);
        for _ in 0..3 {
            let st = backend.state();
            tex.begin_frame();
            let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1920.0, 1080.0));
            let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let out = ctx.run_ui(raw, |ui| {
                let mut f = Frame { st: &st, backend, tex: &mut tex, now: Instant::now() };
                inspect_tab(ui, &mut s, &mut f, 0.0);
            });
            (texts, segs, pic) = (vec![], vec![], None);
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts, &mut segs, &mut pic));
        }
        (texts, segs, pic)
    }

    #[test]
    fn camera_pane_overlays_cross_and_info_on_the_picture_only() {
        let fake = Fake::open(&scene("preview")).unwrap().with_cam_info(info());
        let before = fake.view().img.unwrap().bgr.clone();
        let (texts, segs, pic) = paint(&fake);
        let pic = pic.expect("카메라 그림");
        let line = "초점 412 · 밝기 128 · 노출 8.2 ms · 게인 0.0 dB · 온도 41.5°C · 초당 30.0장";
        let (_, at) = texts.iter().find(|(t, _)| t == line).unwrap_or_else(|| panic!("겹쳐 보일 줄이 없음: {texts:?}"));
        assert!(pic.contains_rect(*at), "줄은 카메라 그림 안 ({at:?} in {pic:?})");
        assert!((at.max.x - (pic.max.x - 14.0)).abs() < 2.0 && at.max.y < pic.max.y && at.min.y > pic.max.y - 31.0, "오른쪽 아래 구석: {at:?} {pic:?}");
        let want = layout::center_cross(pic);
        assert_eq!(segs.iter().filter(|s| **s == want[0]).count(), 2, "{segs:?}");
        assert_eq!(segs.iter().filter(|s| **s == want[1]).count(), 2);
        assert!(want[0][1].x - want[0][0].x < pic.width() * 0.1, "작은 십자");
        assert_eq!(fake.view().img.unwrap().bgr, before);
    }

    #[test]
    fn corner_without_a_picture_has_only_the_foot_line() {
        type Drawn = (Vec<String>, Vec<(Color32, f32)>, usize);
        fn walk(s: &egui::Shape, out: &mut Drawn) {
            match s {
                egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, out)),
                egui::Shape::Text(t) => out.0.push(t.galley.text().to_string()),
                egui::Shape::Rect(r) => out.1.push((r.fill, r.stroke.width)),
                egui::Shape::Mesh(_) => out.2 += 1,
                egui::Shape::Noop => {}
                other => panic!("모르는 그림: {other:?}"),
            }
        }
        fn corner(ctx: &egui::Context, tex: &mut Textures, fake: &Fake) -> Drawn {
            let (st, r) = (fake.state(), Rect::from_min_size(pos2(100.0, 100.0), vec2(400.0, 220.0)));
            tex.begin_frame();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
            let out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                ci_cell(ui, &mut Frame { st: &st, backend: fake, tex: &mut *tex, now: Instant::now() }, r);
            });
            let mut drawn = Drawn::default();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut drawn));
            drawn
        }
        let dir = std::env::temp_dir().join(format!("screw_corner_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("bytes")).unwrap();
        let state = |ci: &str| format!(r#"{{"ci": "{ci}", "sys": {{"uptime": 3700}}}}"#);
        std::fs::write(dir.join("state.json"), state("")).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/angle_자름_63.jpg"), dir.join("bytes/_ci_v_1")).unwrap();
        let fake = Fake::open(&dir).unwrap();
        let ctx = egui::Context::default();
        theme::style(&ctx);
        let mut tex = Textures::default();
        let foot = ["나사 검사", "켜진 지 1시간 1분"];
        for ci in ["", "/ci?v=none"] {
            fake.set_state(crate::store::loads(&state(ci)).unwrap());
            for _ in 0..20 {
                let (texts, boxes, pics) = corner(&ctx, &mut tex, &fake);
                assert_eq!(texts, foot, "{ci:?}");
                assert_eq!((boxes.as_slice(), pics), (&[(theme::PANEL, 0.0)][..], 0), "바탕만 있고 테두리는 없다 {ci:?}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        fake.set_state(crate::store::loads(&state("/ci?v=1")).unwrap());
        let t0 = Instant::now();
        let (texts, boxes, pics) = loop {
            let drawn = corner(&ctx, &mut tex, &fake);
            if drawn.2 > 0 || t0.elapsed().as_secs() >= 10 {
                break drawn;
            }
            assert_eq!(drawn.1, [(theme::PANEL, 0.0)], "받는 동안에도 빈 자리다");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(texts, foot);
        assert_eq!((boxes.as_slice(), pics), (&[(theme::PANEL, 0.0), (theme::INV_BG, 0.0)][..], 1), "그림이 있으면 그림을 그린다");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_overlay_without_info_or_picture_or_on_a_held_result() {
        let (texts, segs, pic) = paint(&Fake::open(&scene("preview")).unwrap());
        assert!(!texts.iter().any(|(t, _)| t.starts_with("초점 ")), "{texts:?}");
        let want = layout::center_cross(pic.expect("카메라 그림"));
        let pane = Layout::new(egui::vec2(1920.0, 1080.0)).view;
        let in_pane = |pic: Option<Rect>| pic.is_some_and(|r| pane.contains(r.center()));
        assert!(in_pane(pic), "카메라가 있으면 카메라 칸에 그림이 있다");
        assert!(!segs.contains(&want[0]) && !segs.contains(&want[1]), "십자도 없다");
        let nocam = Fake::open(&scene("nocam")).unwrap().with_cam_info(info());
        let (texts, _, pic) = paint(&nocam);
        let why = nocam.state().at("camera").as_str().unwrap().to_string();
        assert!(!why.is_empty() && !nocam.state().at("camera_ok").truthy(), "장면: 카메라가 없다");
        assert!(!in_pane(pic), "카메라 칸은 비어 있다 {pic:?}");
        assert!(!texts.iter().any(|(t, _)| t == view::NO_PICTURE || t.contains("확인 필요") || t.contains(&why)), "{texts:?}");
        assert!(!texts.iter().any(|(t, _)| t.starts_with("초점 ")));
        let (texts, ..) = paint(&Fake::open(&scene("result")).unwrap().with_cam_info(info()));
        assert!(!texts.iter().any(|(t, _)| t.starts_with("초점 ")), "{texts:?}");
    }
}
