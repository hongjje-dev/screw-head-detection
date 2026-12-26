//! 모델 비교 화면을 그린다.

#[path = "debug_model.rs"]
pub mod model;

use super::records::js;
use super::keys::{DebugKey, Nav};
use super::records::widgets::{self, Keep, Look, Stack, button, font, galley, label};
use super::{Action, Frame, Reply, UiState, filepick, theme};
use crate::draw::Shape;
use crate::store::Py;
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use model::{BenchCells, BenchRow, Body, CellLook, FrameCells, FrameRow, JobView, Main, MatrixRow, Msg, Pick, Screen, Span, St, Tag, Tile, Use, Zoom, sp};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const NG: Color32 = Color32::from_rgb(0xff, 0x5a, 0x52);
const SIDE_W: f32 = 340.0;
const PAD: f32 = 16.0;
const FRAME_COLS: [f32; 13] = [0.0, 171.0, 240.0, 322.0, 445.0, 708.0, 978.0, 1034.0, 1105.0, 1176.0, 1273.0, 1366.0, 1524.0];
const BENCH_COLS: [f32; 10] = [0.0, 191.0, 280.0, 362.0, 423.0, 760.0, 942.0, 1244.0, 1347.0, 1524.0];

pub struct Pic {
    pub w: f32,
    pub shapes: Vec<Shape>,
}

#[derive(Default)]
pub struct Ui {
    pub m: model::Model,
    pending: Vec<Action>,
    pics: HashMap<String, Pic>,
    keep: Keep,
    t0: Option<Instant>,
    pub pick: filepick::Ui,
    pick_was_open: bool,
    keyed: Vec<Msg>,
    pub fields: Vec<egui::Id>,
}

pub fn is_field(fields: &[egui::Id], focused: Option<egui::Id>) -> bool {
    focused.is_some_and(|id| fields.contains(&id))
}

pub fn field_focused(u: &Ui, ctx: &egui::Context) -> bool {
    u.m.open && is_field(&u.fields, ctx.memory(|m| m.focused()))
}

pub fn sync_pics(have: HashMap<String, Pic>, open: bool, from: &Py) -> HashMap<String, Pic> {
    if from.is_null() {
        HashMap::new()
    } else if open && have.is_empty() {
        pics_of(from)
    } else {
        have
    }
}

fn apply(u: &mut Ui, msgs: Vec<Msg>, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (m, a) = model::update(std::mem::take(&mut u.m), msg);
        u.m = m;
        acts.extend(a);
    }
}

pub fn is_open(s: &UiState) -> bool {
    s.debug.m.open
}

pub fn open(s: &mut UiState) -> Vec<Action> {
    let mut acts = vec![];
    apply(&mut s.debug, vec![Msg::Open], &mut acts);
    acts
}

fn request_id() -> egui::Id {
    egui::Id::unique("debug_open_request")
}

pub fn request_open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(request_id(), true));
}

pub fn take_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(request_id())).unwrap_or(false)
}

pub fn key_msg(k: DebugKey) -> Msg {
    match k {
        DebugKey::Current => Msg::Run("current"),
        DebugKey::Bench => Msg::Run("bench"),
        DebugKey::CloseZoom => Msg::Zoom(None),
        DebugKey::Back => Msg::Back,
    }
}

pub fn key(s: &mut UiState, k: DebugKey) {
    s.debug.keyed.push(key_msg(k));
}

pub fn chooser_key(s: &mut UiState, nav: Nav) {
    s.debug.pick.key(nav);
}

pub fn chooser_close(s: &mut UiState) {
    s.debug.keyed.push(Msg::PickClose);
}

pub fn wake(u: &Ui, now: Instant) -> Option<Duration> {
    if !u.m.open {
        return None;
    }
    let Some(t0) = u.t0 else { return Some(Duration::ZERO) };
    let left = model::next_tick(&u.m, now.saturating_duration_since(t0).as_secs_f64())?;
    Some(Duration::try_from_secs_f64(left + 0.002).unwrap_or(Duration::ZERO))
}

pub(super) fn begin(u: &mut Ui, now: Instant) -> Vec<Action> {
    let mut acts = std::mem::take(&mut u.pending);
    let t0 = *u.t0.get_or_insert(now);
    let mut msgs = std::mem::take(&mut u.keyed);
    msgs.push(Msg::Tick(now.saturating_duration_since(t0).as_secs_f64()));
    apply(u, msgs, &mut acts);
    u.pics = sync_pics(std::mem::take(&mut u.pics), u.m.open, &u.m.pics);
    acts
}

fn finish(u: &mut Ui) -> Vec<String> {
    let mut gone = u.keep.sweep();
    if !u.m.open {
        gone.extend(u.keep.sweep());
        u.pics.clear();
        u.fields.clear();
        u.t0 = None;
        u.pick_was_open = false;
    }
    gone
}

pub fn on_reply(s: &mut UiState, r: &Reply) {
    let path = r.action.path.as_str();
    if !path.starts_with("/api/compare") && path != "/api/settings" {
        return;
    }
    let u = &mut s.debug;
    let mut acts = vec![];
    apply(u, vec![Msg::Reply { path: path.to_string(), req: r.action.body.clone(), body: r.body.clone() }], &mut acts);
    if path.starts_with("/api/compare/shapes/") {
        u.pics = pics_of(&u.m.pics);
    }
    u.pending.extend(acts);
}

pub fn pics_of(v: &Py) -> HashMap<String, Pic> {
    let Some(d) = v.at("pics").as_dict() else { return HashMap::new() };
    d.iter()
        .map(|(k, p)| {
            let shapes = super::inspect::layout::shapes_from_json(&crate::store::dumps(p.at("shapes"))).unwrap_or_default();
            let w = js::num(p.at("w")) as f32;
            (k.to_string(), Pic { w: if w.is_finite() { w } else { 0.0 }, shapes })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Txt {
    size: f32,
    muted: f32,
    bold: Color32,
}

fn txt(size: f32) -> Txt {
    Txt { size, muted: size.min(14.0), bold: theme::FG }
}

struct Piece {
    g: Arc<egui::Galley>,
    st: St,
    w: f32,
    blank: bool,
}

fn piece(ui: &egui::Ui, text: &str, st: St, t: Txt) -> Piece {
    let (f, c): (FontId, Color32) = match st {
        St::Fg | St::Link => (font(t.size), theme::FG),
        St::Muted => (font(t.muted), theme::MUTED),
        St::Bold => (theme::bold(t.size), t.bold),
        St::NgBold => (theme::bold(t.size), NG),
        St::Ng => (font(t.size), NG),
        St::Tag(Tag::Main) => (theme::bold(12.0), theme::INV_FG),
        St::Tag(Tag::Cpu) => (theme::bold(12.0), theme::MUTED),
        St::Tag(Tag::Plain) => (theme::bold(12.0), theme::FG),
    };
    let g = ui.painter().layout_no_wrap(text.to_string(), f, c);
    let w = g.size().x + if matches!(st, St::Tag(_)) { 16.0 } else { 0.0 };
    Piece { g, st, w, blank: text.trim().is_empty() }
}

fn paint_piece(ui: &egui::Ui, x: f32, cy: f32, p: &Piece) -> Rect {
    let h = p.g.size().y;
    match p.st {
        St::Tag(kind) => {
            let r = Rect::from_min_size(pos2(x, (cy - 9.5).round()), vec2(p.w, 19.0));
            match kind {
                Tag::Main => {
                    ui.painter().rect_filled(r, 0.0, theme::INV_BG);
                }
                Tag::Plain => {
                    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
                }
                Tag::Cpu => {
                    let q = r.shrink(0.5);
                    let pts = [q.left_top(), q.right_top(), q.right_bottom(), q.left_bottom(), q.left_top()];
                    ui.painter().extend(egui::Shape::dashed_line(&pts, Stroke::new(1.0, theme::DIM), 3.0, 2.0));
                }
            }
            ui.painter().galley(pos2(x + 8.0, r.center().y - h / 2.0), p.g.clone(), theme::FG);
            r
        }
        _ => {
            let r = Rect::from_min_size(pos2(x, cy - h / 2.0), vec2(p.w, h));
            ui.painter().galley(r.min, p.g.clone(), theme::FG);
            if p.st == St::Link {
                ui.painter().hline(r.x_range(), r.bottom() - 1.5, Stroke::new(1.0, theme::FG));
            }
            r
        }
    }
}

fn line(ui: &egui::Ui, spans: &[Span], t: Txt, x: f32, cy: f32, right: bool) -> f32 {
    let ps: Vec<Piece> = spans.iter().map(|s| piece(ui, &s.text, s.st, t)).collect();
    let w: f32 = ps.iter().map(|p| p.w).sum();
    let mut at = if right { x - w } else { x };
    for p in &ps {
        paint_piece(ui, at, cy, p);
        at += p.w;
    }
    w
}

fn flow(ui: &egui::Ui, spans: &[Span], t: Txt, at: egui::Pos2, max_w: f32, line_h: f32, center: bool) -> (f32, Vec<Rect>) {
    let mut toks: Vec<(usize, Piece)> = vec![];
    for (i, s) in spans.iter().enumerate() {
        if matches!(s.st, St::Tag(_)) {
            toks.push((i, piece(ui, &s.text, s.st, t)));
        } else {
            toks.extend(s.text.split_inclusive(' ').map(|w| (i, piece(ui, w, s.st, t))));
        }
    }
    let mut lines: Vec<Vec<usize>> = vec![vec![]];
    let mut x = 0.0;
    for (n, (_, p)) in toks.iter().enumerate() {
        if x > 0.0 && x + p.w > max_w {
            lines.push(vec![]);
            x = 0.0;
        }
        if x == 0.0 && p.blank {
            continue;
        }
        if let Some(l) = lines.last_mut() {
            l.push(n);
        }
        x += p.w;
    }
    let mut rects = vec![Rect::NOTHING; spans.len()];
    for (li, l) in lines.iter().enumerate() {
        let w: f32 = l.iter().filter_map(|n| toks.get(*n)).map(|(_, p)| p.w).sum();
        let mut x = at.x + if center { ((max_w - w) / 2.0).max(0.0) } else { 0.0 };
        let cy = at.y + (li as f32 + 0.5) * line_h;
        for (i, p) in l.iter().filter_map(|n| toks.get(*n)) {
            let r = paint_piece(ui, x, cy, p);
            if let Some(slot) = rects.get_mut(*i) {
                *slot = slot.union(r);
            }
            x += p.w;
        }
    }
    (lines.len() as f32 * line_h, rects)
}

fn para(ui: &egui::Ui, text: &str, f: FontId, color: Color32, max_w: f32, line_h: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: f, color, line_height: Some(line_h), ..Default::default() });
    job.wrap.max_width = max_w.max(1.0);
    ui.painter().layout_job(job)
}

fn text_w(ui: &egui::Ui, t: &str, f: FontId) -> f32 {
    galley(ui, t, f, theme::FG, f32::INFINITY).size().x
}

fn h2(ui: &egui::Ui, r: Rect, text: &str) {
    label(ui, r, text, theme::bold(16.0), theme::MUTED, Align2::LEFT_CENTER);
}

fn hover_tip(ui: &egui::Ui, at: Rect, id: impl std::hash::Hash + std::fmt::Debug, text: &str) {
    if !text.is_empty() {
        ui.interact(at, ui.scope_id().with(id), Sense::hover()).on_hover_text(text);
    }
}

fn small_rights(right: f32, widths: &[f32]) -> Vec<f32> {
    let mut out = vec![right; widths.len()];
    let mut right = right;
    for (at, w) in out.iter_mut().zip(widths).rev() {
        *at = right;
        right = right - w - 2.0;
    }
    out
}

fn small(ui: &mut egui::Ui, right: f32, cy: f32, text: &str, enabled: bool) -> egui::Response {
    let w = text_w(ui, text, font(13.0)) + 20.0;
    let r = Rect::from_min_size(pos2(right - w, cy - 15.0), vec2(w, 30.0));
    button(ui, r, text, &Look::default().size(13.0).enabled(enabled))
}

fn card(ui: &mut egui::Ui, x0: f32, x1: f32, top: f32, body: impl FnOnce(&mut egui::Ui, &mut Stack)) -> f32 {
    let bg = ui.painter().add(egui::Shape::Noop);
    let mut k = Stack::new(Rect::from_min_max(pos2(x0 + PAD, top + PAD), pos2(x1 - PAD, top + PAD)), 12.0);
    body(ui, &mut k);
    let bottom = (k.y - k.gap).max(top + PAD) + PAD;
    ui.painter().set(bg, egui::Shape::rect_filled(Rect::from_min_max(pos2(x0, top), pos2(x1, bottom)), 0.0, theme::PANEL));
    bottom
}

struct Cx<'a, 'f> {
    f: &'a mut Frame<'f>,
    keep: &'a mut Keep,
    pics: &'a HashMap<String, Pic>,
    m: &'a model::Model,
    out: Vec<Msg>,
    fields: Vec<egui::Id>,
}

fn picture(ui: &egui::Ui, cx: &mut Cx, rect: Rect, key: &str, url: &str, upscale: bool) -> Rect {
    cx.keep.mark(url);
    let Some(tex) = cx.f.tex.get(ui.ctx(), cx.f.backend, url) else {
        return rect;
    };
    let [w, h] = tex.resolution();
    let mut at = widgets::contain(rect, w as f32, h as f32);
    if !upscale && at.width() > w as f32 {
        at = Rect::from_center_size(rect.center(), vec2(w as f32, h as f32));
    }
    ui.painter().image(tex.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    if let Some(p) = cx.pics.get(key).filter(|p| p.w > 0.0) {
        widgets::paint_shapes(ui, at, p.w, &p.shapes);
    }
    at
}

pub fn show(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let mut acts = begin(&mut s.debug, f.now);
    let sc = model::screen(&s.debug.m);
    let ctx = ui.ctx().clone();
    let area = ui.available_rect_before_wrap();
    let side = Rect::from_min_max(area.min, pos2((area.left() + SIDE_W).min(area.right()), area.bottom()));
    let main = Rect::from_min_max(pos2((side.right() + theme::GAP).min(area.right()), area.top()), area.max);
    let out = {
        let Ui { m, keep, pics, pick, pick_was_open, .. } = &mut s.debug;
        if m.pick_open && !*pick_was_open {
            pick.open(&ctx);
        }
        *pick_was_open = m.pick_open;
        let mut cx = Cx { f, keep, pics, m, out: vec![], fields: vec![] };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(side));
        egui::ScrollArea::vertical().id_salt("debug_side").auto_shrink([false, false]).show(&mut child, |ui| {
            let top = ui.cursor().min.y;
            let bottom = side_cards(ui, side.left(), side.right(), top, &sc, &mut cx);
            ui.allocate_rect(Rect::from_min_max(pos2(side.left(), top), pos2(side.right(), bottom)), Sense::hover());
        });
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(main));
        egui::ScrollArea::vertical().id_salt("debug_main").auto_shrink([false, false]).show(&mut child, |ui| {
            let top = ui.cursor().min.y;
            let bottom = main_cards(ui, main.left(), main.right(), top, &sc, &mut cx);
            ui.allocate_rect(Rect::from_min_max(pos2(main.left(), top), pos2(main.right(), bottom)), Sense::hover());
        });
        if let Some(z) = cx.m.zoom.clone() {
            zoom_overlay(&ctx, &mut cx, &z);
        }
        if cx.m.pick_open {
            match pick.show_over(&ctx, "debug_pick") {
                Some(filepick::Done::Picked(p)) => cx.out.push(Msg::Picked(p)),
                Some(filepick::Done::Cancel) => cx.out.push(Msg::PickClose),
                None => {}
            }
        }
        (cx.out, cx.fields)
    };
    let (out, fields) = out;
    s.debug.fields = fields;
    apply(&mut s.debug, out, &mut acts);
    for p in finish(&mut s.debug) {
        f.tex.forget(&p);
    }
    acts
}

fn check_box(ui: &egui::Ui, b: Rect, checked: bool, enabled: bool) {
    let fill = if enabled { theme::INV_BG } else { Color32::from_gray(150) };
    ui.painter().rect_filled(b, 2.0, fill);
    if checked {
        let pts = [pos2(b.left() + 3.5, b.center().y), pos2(b.left() + 6.5, b.bottom() - 4.0), pos2(b.right() - 3.0, b.top() + 4.0)];
        ui.painter().line(pts.to_vec(), Stroke::new(2.0, theme::INV_FG));
    }
}

fn side_cards(ui: &mut egui::Ui, x0: f32, x1: f32, top: f32, sc: &Screen, cx: &mut Cx) -> f32 {
    let w = (x1 - x0 - 2.0 * PAD).max(1.0);
    let mut y = card(ui, x0, x1, top, |ui, k| {
        let r = k.take(32.0);
        let g = ui.painter().layout_no_wrap("모델 비교".to_string(), theme::bold(22.0), theme::FG);
        let gw = g.size().x;
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, theme::FG);
        label(ui, Rect::from_min_max(pos2(r.left() + gw + 8.0, r.top() + 6.0), r.max), "디버그", font(14.0), theme::MUTED, Align2::LEFT_CENTER);
        if small(ui, r.right(), r.center().y, "← 검사 화면", true).clicked() {
            cx.out.push(Msg::Back);
        }
        let (h, rects) = flow(ui, &sc.status, Txt { bold: theme::MUTED, ..txt(14.0) }, pos2(r.left(), k.y), w, 20.0, false);
        for (s, at) in sc.status.iter().zip(&rects) {
            if s.st == St::Link {
                let resp = ui.interact(*at, egui::Id::unique("debug_auto"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    cx.out.push(Msg::Use(String::new()));
                }
                widgets::outline(ui, resp.has_focus(), *at);
            }
        }
        if let Some(at) = sc.reference_at.and_then(|i| rects.get(i)) {
            hover_tip(ui, *at, "debug_reference", model::REFERENCE_TIP);
        }
        k.take(h);
        if sc.view_only {
            label(ui, k.take(20.0), "보기 전용 (비교는 장치 화면에서)", font(14.0), theme::MUTED, Align2::LEFT_CENTER);
        }
    });
    y = card(ui, x0, x1, y + theme::GAP, |ui, k| {
        h2(ui, k.take(24.0), "무엇으로 비교할까");
        if button(ui, k.take(48.0), "지금 화면 비교 (스페이스)", &Look::default().size(18.0).on(sc.can_run).enabled(sc.can_run)).clicked() {
            cx.out.push(Msg::Run("current"));
        }
        let r = k.take(46.0);
        let half = (r.width() - 2.0) / 2.0;
        if button(ui, Rect::from_min_size(r.min, vec2(half, r.height())), "마지막 검사 사진", &Look::default().enabled(sc.can_last)).clicked() {
            cx.out.push(Msg::Run("last"));
        }
        if button(ui, Rect::from_min_max(pos2(r.right() - half, r.top()), r.max), "사진 파일 열기…", &Look::default().enabled(sc.can_run)).clicked() {
            cx.out.push(Msg::PickOpen);
        }
        if button(ui, k.take(46.0), "정답 사진 채점 (B)", &Look::default().enabled(sc.can_run)).clicked() {
            cx.out.push(Msg::Run("bench"));
        }
        let g = para(ui, &sc.msg, font(15.0), theme::FG, w, 20.0);
        let r = k.take(g.size().y.max(20.0));
        ui.painter().galley(r.min, g, theme::FG);
    });
    y = card(ui, x0, x1, y + theme::GAP, |ui, k| {
        let r = k.take(32.0);
        h2(ui, r, "모델");
        let picks = [("NPU 전체", Pick::Npu), ("모두", Pick::All), ("지우기", Pick::None)];
        let widths: Vec<f32> = picks.iter().map(|(t, _)| text_w(ui, t, font(13.0)) + 20.0).collect();
        let rights = small_rights(r.right(), &widths);
        for ((text, pick), right) in picks.into_iter().zip(rights) {
            if small(ui, right, r.center().y, text, true).clicked() {
                cx.out.push(Msg::Pick(pick));
            }
        }
        let block = k.take(33.0 * sc.models.len() as f32);
        for (i, row) in sc.models.iter().enumerate() {
            let r = Rect::from_min_size(pos2(block.left(), block.top() + 33.0 * i as f32), vec2(block.width(), 33.0));
            let resp = widgets::tip(ui.allocate_rect(r, Sense::click()), &row.name);
            cx.fields.push(resp.id);
            if resp.hovered() {
                ui.painter().rect_filled(r, 0.0, theme::PANEL2);
            }
            let b = Rect::from_center_size(pos2(r.left() + 12.0, r.center().y), vec2(16.0, 16.0));
            check_box(ui, b, row.checked, true);
            let clicked = widgets::check_clicked(ui, &resp);
            let mut x = b.right() + 10.0;
            if let Some(t) = &row.tier {
                x += line(ui, std::slice::from_ref(t), txt(14.0), x, r.center().y, false) + 10.0;
            }
            let mut name = vec![sp(row.short.clone(), St::Fg)];
            if row.active {
                name.push(sp(" · 검사 중", St::Muted));
            }
            line(&ui.new_child(egui::UiBuilder::new().max_rect(r)), &name, txt(14.0), x, r.center().y, false);
            if clicked {
                resp.surrender_focus();
                cx.out.push(Msg::Toggle(row.name.clone()));
            }
            widgets::outline(ui, ui.memory(|m| m.has_focus(resp.id)), b);
        }
        let r = k.take(39.0);
        let lw = text_w(ui, "반복해서 측정 (가운데 값)", font(14.0));
        label(ui, r, "반복해서 측정 (가운데 값)", font(14.0), theme::MUTED, Align2::LEFT_CENTER);
        let opts: Vec<(String, String)> = model::REPEATS.iter().map(|n| (n.to_string(), n.to_string())).collect();
        let at = model::REPEATS.iter().position(|n| *n == sc.repeat).unwrap_or(0);
        let sel = Rect::from_min_size(pos2(r.left() + lw + 6.0, r.top()), vec2(56.0, 37.0));
        let (picked, sel_id) = widgets::select_id(ui, "debug_repeat", sel, &opts, at, true, 16.0, widgets::OnChange::Blur);
        cx.fields.extend(sel_id);
        if let Some(i) = picked {
            cx.out.extend(model::REPEATS.get(i).map(|n| Msg::Repeat(*n)));
        }
        let g = para(ui, model::CPU_NOTE, font(14.0), theme::MUTED, w, 20.0);
        let r = k.take(g.size().y);
        ui.painter().galley(r.min, g, theme::MUTED);
    });
    y = card(ui, x0, x1, y + theme::GAP, |ui, k| {
        h2(ui, k.take(24.0), "진행");
        let bar = k.take(6.0);
        ui.painter().rect_filled(bar, 0.0, theme::PANEL2);
        let frac = (sc.bar / 100.0).clamp(0.0, 1.0) as f32;
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height())), 0.0, theme::FG);
        let g = para(ui, &sc.step, font(14.0), theme::MUTED, w, 20.0);
        let r = k.take(g.size().y.max(20.0));
        ui.painter().galley(r.min, g, theme::MUTED);
        let bw = text_w(ui, "모델 내리기", font(13.0)) + 20.0;
        let g = para(ui, &sc.loaded, font(14.0), theme::MUTED, w - bw - 8.0, 20.0);
        let r = k.take(g.size().y.max(30.0));
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, theme::MUTED);
        if small(ui, r.right(), r.center().y, "모델 내리기", sc.can_run).clicked() {
            cx.out.push(Msg::Release);
        }
    });
    y = card(ui, x0, x1, y + theme::GAP, |ui, k| {
        h2(ui, k.take(24.0), "검사 화면 미리보기");
        let (view, tex) = cx.f.tex.camera_every(ui.ctx(), cx.f.backend, model::PREVIEW_EVERY_MS);
        let ratio = tex.as_ref().map(|t| t.resolution()).filter(|s| s[0] > 0).map(|s| s[1] as f32 / s[0] as f32).unwrap_or(0.0);
        let r = k.take((w * ratio).max(120.0));
        ui.painter().rect_filled(r, 0.0, Color32::BLACK);
        if let (Some(t), Some(img)) = (&tex, view.img.as_ref()) {
            let at = widgets::image(ui, r, t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
            crate::gui::textures::drawn_hook(ui.painter(), at, view.mark.as_ref());
            widgets::paint_shapes(ui, at, img.w as f32, &view.shapes);
        }
        let g = para(ui, &sc.camera, font(14.0), theme::MUTED, w, 20.0);
        let r = k.take(g.size().y.max(20.0));
        ui.painter().galley(r.min, g, theme::MUTED);
    });
    let g = para(ui, model::KEYS_TEXT, font(14.0), theme::MUTED, x1 - x0 - 8.0, 20.0);
    let h = g.size().y;
    ui.painter().galley(pos2(x0 + 4.0, y + theme::GAP), g, theme::MUTED);
    y + theme::GAP + h
}

struct Cols {
    x: Vec<f32>,
}

impl Cols {
    fn scaled(left: f32, width: f32, rel: &[f32]) -> Cols {
        let full = rel.last().copied().filter(|v| *v > 0.0).unwrap_or(1.0);
        Cols { x: rel.iter().map(|v| left + v * width / full).collect() }
    }
    fn edge(&self, i: usize) -> f32 {
        self.x.get(i).or(self.x.last()).copied().unwrap_or(0.0)
    }
    fn l(&self, i: usize) -> f32 {
        self.edge(i) + 8.0
    }
    fn r(&self, i: usize) -> f32 {
        self.edge(i + 1) - 8.0
    }
    fn left(&self) -> f32 {
        self.edge(0)
    }
    fn right(&self) -> f32 {
        self.edge(usize::MAX)
    }
}

fn table_head(ui: &egui::Ui, c: &Cols, y: f32, names: &[String], lefts: &[usize]) -> f32 {
    for (i, name) in names.iter().enumerate() {
        let r = Rect::from_min_max(pos2(c.l(i), y), pos2(c.r(i), y + 35.0));
        let align = if lefts.contains(&i) { Align2::LEFT_CENTER } else { Align2::RIGHT_CENTER };
        label(ui, r, name, theme::bold(13.0), theme::MUTED, align);
    }
    ui.painter().hline(c.left()..=c.right(), y + 35.5, Stroke::new(1.0, theme::LINE));
    y + 36.0
}

fn row_base(ui: &egui::Ui, c: &Cols, y: f32, h: f32, name: &str, tip: &str, tier: &Option<Span>, active: bool) -> f32 {
    let cy = y + (h - 1.0) / 2.0;
    if active {
        ui.painter().rect_filled(Rect::from_min_max(pos2(c.left(), y), pos2(c.right(), y + h - 1.0)), 0.0, Color32::from_white_alpha(18));
    }
    label(ui, Rect::from_min_max(pos2(c.l(0), y), pos2(c.r(0), y + h - 1.0)), name, font(15.0), theme::FG, Align2::LEFT_CENTER);
    hover_tip(ui, Rect::from_min_max(pos2(c.edge(0), y), pos2(c.edge(1), y + h - 1.0)), ("debug_name", tip), tip);
    if let Some(t) = tier {
        line(ui, std::slice::from_ref(t), txt(15.0), c.l(1), cy, false);
    }
    ui.painter().hline(c.left()..=c.right(), y + h - 0.5, Stroke::new(1.0, theme::LINE));
    cy
}

fn plain_right(ui: &egui::Ui, x: f32, cy: f32, text: &str, st: St) {
    line(ui, &[sp(text, st)], txt(15.0), x, cy, true);
}

fn time_cell(ui: &egui::Ui, right: f32, cy: f32, bar: &model::Bar) {
    let w = line(ui, &[sp(bar.text.clone(), St::Bold)], txt(15.0), right, cy, true);
    let track = Rect::from_min_size(pos2(right - w - 10.0 - 120.0, cy - 4.0), vec2(120.0, 8.0));
    ui.painter().rect_filled(track, 0.0, theme::PANEL2);
    ui.painter().rect_filled(Rect::from_min_size(track.min, vec2(bar.px.clamp(0.0, 120.0), 8.0)), 0.0, if bar.cpu { theme::MUTED } else { theme::FG });
}

fn use_cell(ui: &mut egui::Ui, right: f32, cy: f32, u: Use, model: &str, cx: &mut Cx) {
    match u {
        Use::None => {}
        Use::Active => plain_right(ui, right, cy, "검사 중", St::Muted),
        Use::Button => {
            if small(ui, right, cy, "이 모델로 검사", true).clicked() {
                cx.out.push(Msg::Use(model.to_string()));
            }
        }
    }
}

fn frame_row(ui: &mut egui::Ui, c: &Cols, y: f32, row: &FrameRow, cx: &mut Cx) -> f32 {
    let h = if matches!(&row.cells, FrameCells::Done { use_: Use::Button, .. }) { 48.0 } else { 39.0 };
    let cy = row_base(ui, c, y, h, &row.name, &row.tip, &row.tier, row.active);
    match &row.cells {
        FrameCells::Wide(s) => {
            line(ui, std::slice::from_ref(s), txt(15.0), c.l(2), cy, false);
        }
        FrameCells::Done { found, vs, angle, bar, infer, pre, post, range, load, use_ } => {
            line(ui, found, txt(15.0), c.r(2), cy, true);
            line(ui, vs, txt(15.0), c.r(3), cy, true);
            line(ui, angle, txt(15.0), c.r(4), cy, true);
            time_cell(ui, c.r(5), cy, bar);
            plain_right(ui, c.r(6), cy, infer, St::Fg);
            plain_right(ui, c.r(7), cy, pre, St::Fg);
            plain_right(ui, c.r(8), cy, post, St::Fg);
            plain_right(ui, c.r(9), cy, range, St::Muted);
            plain_right(ui, c.r(10), cy, load, St::Muted);
            use_cell(ui, c.r(11), cy, *use_, &row.model, cx);
        }
    }
    y + h
}

fn bench_row(ui: &mut egui::Ui, c: &Cols, y: f32, row: &BenchRow, cx: &mut Cx) -> f32 {
    let h = if matches!(&row.cells, BenchCells::Done { use_: Use::Button, .. }) { 48.0 } else { 39.0 };
    let cy = row_base(ui, c, y, h, &row.name, &row.tip, &row.tier, row.active);
    match &row.cells {
        BenchCells::Wide(s) => {
            line(ui, std::slice::from_ref(s), txt(15.0), c.l(2), cy, false);
        }
        BenchCells::Done { score, extra, noted, noted_tip, same, bar, infer, use_ } => {
            plain_right(ui, c.r(2), cy, score, St::Bold);
            plain_right(ui, c.r(3), cy, extra, St::Bold);
            line(ui, &[sp(noted.clone(), St::Muted)], txt(15.0), c.l(4), cy, false);
            hover_tip(ui, Rect::from_min_max(pos2(c.edge(4), y), pos2(c.edge(5), y + h - 1.0)), ("debug_noted", &row.model), noted_tip);
            line(ui, same, txt(15.0), c.r(5), cy, true);
            time_cell(ui, c.r(6), cy, bar);
            plain_right(ui, c.r(7), cy, infer, St::Fg);
            use_cell(ui, c.r(8), cy, *use_, &row.model, cx);
        }
    }
    y + h
}

fn note_text(ui: &egui::Ui, k: &mut Stack, text: &str) {
    let g = para(ui, text, font(14.0), theme::MUTED, k.width(), 20.0);
    let r = k.take(g.size().y);
    ui.painter().galley(r.min, g, theme::MUTED);
}

#[derive(Clone, Copy)]
enum Mark {
    Circle(Color32),
    Square(Color32),
    None,
}

fn legend(ui: &egui::Ui, r: Rect, items: &[(Mark, &str)]) {
    let mut x = r.right();
    for (mark, text) in items.iter().rev() {
        let g = ui.painter().layout_no_wrap(text.to_string(), font(13.0), theme::MUTED);
        x -= g.size().x;
        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, theme::MUTED);
        match mark {
            Mark::Circle(c) => {
                x -= 17.0;
                ui.painter().circle_stroke(pos2(x + 6.0, r.center().y), 5.0, Stroke::new(2.0, *c));
            }
            Mark::Square(c) => {
                x -= 17.0;
                ui.painter().rect_stroke(Rect::from_center_size(pos2(x + 6.0, r.center().y), vec2(12.0, 12.0)), 0.0, Stroke::new(2.0, *c), StrokeKind::Inside);
            }
            Mark::None => {}
        }
        x -= 12.0;
    }
}

fn tiles_card(ui: &mut egui::Ui, x0: f32, x1: f32, top: f32, tiles: &[Tile], letters: &str, cx: &mut Cx) -> f32 {
    card(ui, x0, x1, top, |ui, k| {
        let r = k.take(24.0);
        h2(ui, r, "모델마다 찾은 자리 (누르면 크게)");
        let items = [
            (Mark::Circle(Color32::from_rgb(0x50, 0xc8, 0xff)), "나사"),
            (Mark::Circle(Color32::from_rgb(0x96, 0x96, 0x96)), "가위표: 나사 자리에 나사 없음 · 글자 없는 원: 나사 자리 밖"),
            (Mark::None, letters),
        ];
        legend(ui, r, &items);
        let w = k.width();
        let n = (((w + 8.0) / 288.0).floor() as usize).max(1);
        let tw = (w - 8.0 * (n as f32 - 1.0)) / n as f32;
        let (ih, ch) = (tw * 0.75, 38.0);
        let rows = tiles.len().div_ceil(n);
        let block = k.take((rows as f32 * (ih + ch + 8.0) - 8.0).max(0.0));
        for (i, t) in tiles.iter().enumerate() {
            let min = pos2(block.left() + (i % n) as f32 * (tw + 8.0), block.top() + (i / n) as f32 * (ih + ch + 8.0));
            let r = Rect::from_min_size(min, vec2(tw, ih + ch));
            if !ui.is_rect_visible(r) {
                continue;
            }
            let img = Rect::from_min_size(min, vec2(tw, ih));
            let resp = ui.allocate_rect(img, Sense::CLICK).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(r, 0.0, theme::PANEL2);
            ui.painter().rect_filled(img, 0.0, Color32::BLACK);
            picture(ui, cx, img, &t.key, &t.url, true);
            let cy = img.bottom() + ch / 2.0;
            let (l, rr) = (r.left() + 10.0, r.right() - 10.0);
            let nw = line(ui, &[sp(t.name.clone(), St::Bold)], txt(14.0), l, cy, false);
            let rw = line(ui, &t.right, txt(14.0), rr, cy, true);
            if let Some(tag) = &t.tier {
                let p = piece(ui, &tag.text, tag.st, txt(14.0));
                let gap = ((rr - rw) - (l + nw) - p.w) / 2.0;
                paint_piece(ui, l + nw + gap.max(4.0), cy, &p);
            }
            if resp.clicked() {
                cx.out.push(Msg::Zoom(Some(Zoom { key: t.key.clone(), url: t.url.clone(), caption: t.caption.clone() })));
            }
        }
    })
}

fn matrix_card(ui: &mut egui::Ui, x0: f32, x1: f32, top: f32, photos: &[String], rows: &[MatrixRow], cx: &mut Cx) -> f32 {
    card(ui, x0, x1, top, |ui, k| {
        let r = k.take(24.0);
        h2(ui, r, "사진별 (누르면 크게)");
        let items = [(Mark::Square(Color32::from_rgb(0xff, 0xc8, 0x00)), "정답"), (Mark::Circle(Color32::from_rgb(0x3c, 0xc8, 0x3c)), "맞음"), (Mark::Circle(Color32::from_rgb(0xe6, 0x32, 0x32)), "잘못된 인식")];
        legend(ui, r, &items);
        let w = k.width();
        let first = 176.0_f32.min(w);
        let each = (w - first) / photos.len().max(1) as f32;
        let x: Vec<f32> = std::iter::once(0.0).chain((0..=photos.len()).map(|i| first + each * i as f32)).collect();
        let c = Cols::scaled(r.left(), w, &x);
        let names: Vec<String> = std::iter::once("모델".to_string()).chain(photos.iter().map(|p| format!("사진 {p}"))).collect();
        let mut y = table_head(ui, &c, k.y, &names, &[0]);
        for row in rows {
            let h = 38.0;
            let cy = row_base(ui, &c, y, h, &row.name, "", &None, false);
            for (i, cell) in row.cells.iter().enumerate() {
                let right = c.r(i + 1);
                let Some(cell) = cell else {
                    plain_right(ui, right, cy, "…", St::Muted);
                    continue;
                };
                let (f, color) = match cell.look {
                    CellLook::Miss => (theme::bold(13.0), NG),
                    _ => (font(13.0), theme::FG),
                };
                let g = ui.painter().layout_no_wrap(cell.text.clone(), f, color);
                let b = Rect::from_min_max(pos2(right - g.size().x - 12.0, cy - 11.5), pos2(right, cy + 11.5));
                let resp = ui.allocate_rect(b, Sense::CLICK).on_hover_cursor(egui::CursorIcon::PointingHand);
                if cell.look == CellLook::Extra {
                    ui.painter().rect_filled(b, 0.0, theme::PANEL2);
                }
                ui.painter().galley(pos2(b.left() + 6.0, cy - g.size().y / 2.0), g, color);
                if resp.clicked() {
                    cx.out.push(Msg::Zoom(Some(cell.zoom.clone())));
                }
            }
            y += h;
        }
        k.y = y + k.gap;
    })
}

fn notes_card(ui: &mut egui::Ui, x0: f32, x1: f32, top: f32, sc: &Screen, cx: &mut Cx) -> f32 {
    card(ui, x0, x1, top, |ui, k| {
        let r = k.take(24.0);
        let resp = ui.allocate_rect(r, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let c = pos2(r.left() + 4.0, r.center().y);
        let pts = if cx.m.notes { vec![c + vec2(-4.5, -3.0), c + vec2(4.5, -3.0), c + vec2(0.0, 4.5)] } else { vec![c + vec2(-3.0, -4.5), c + vec2(4.5, 0.0), c + vec2(-3.0, 4.5)] };
        ui.painter().add(egui::Shape::convex_polygon(pts, theme::MUTED, Stroke::NONE));
        label(ui, Rect::from_min_max(pos2(r.left() + 17.0, r.top()), r.max), "모델 메모 (모델을 만들 때 적어 둔 것)", font(16.0), theme::MUTED, Align2::LEFT_CENTER);
        if resp.clicked() {
            cx.out.push(Msg::Notes);
        }
        widgets::outline(ui, resp.has_focus(), r);
        if !cx.m.notes {
            return;
        }
        let w = k.width() - 20.0;
        for n in &sc.notes {
            let bg = ui.painter().add(egui::Shape::Noop);
            let (left, top) = (r.left() + 10.0, k.y);
            let mut y = top + 8.0;
            let mut head: Vec<Span> = n.tier.iter().cloned().collect();
            head.push(sp(format!("{}{}", if head.is_empty() { "" } else { " " }, n.name), St::Bold));
            line(ui, &head, txt(14.0), left, y + 10.0, false);
            y += 20.0;
            for (text, color) in [(&n.line, theme::MUTED), (&n.note, theme::FG)] {
                if text.is_empty() {
                    continue;
                }
                let g = para(ui, text, font(14.0), color, w, 20.0);
                let h = g.size().y;
                ui.painter().galley(pos2(left, y), g, color);
                y += h;
            }
            ui.painter().set(bg, egui::Shape::rect_filled(Rect::from_min_max(pos2(r.left(), top), pos2(r.right(), y + 8.0)), 0.0, theme::PANEL2));
            k.y = y + 8.0 + 2.0;
        }
        k.y += k.gap - 2.0;
    })
}

fn job_cards(ui: &mut egui::Ui, x0: f32, x1: f32, top: f32, j: &JobView, cx: &mut Cx) -> f32 {
    let mut y = card(ui, x0, x1, top, |ui, k| {
        let r = k.take(32.0);
        let g = ui.painter().layout_no_wrap(j.title.clone(), theme::bold(22.0), theme::FG);
        let gw = g.size().x;
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, theme::FG);
        label(ui, Rect::from_min_max(pos2(r.left() + gw + 8.0, r.top() + 6.0), r.max), &j.state, theme::bold(14.0), theme::FG, Align2::LEFT_CENTER);
        line(ui, &[sp(j.right.clone(), St::Muted)], txt(14.0), r.right(), r.center().y, true);
        let (h, _) = flow(ui, &j.sub, txt(14.0), pos2(r.left(), k.y), k.width(), 20.0, false);
        k.take(h);
        for e in &j.errors {
            let g = para(ui, e, font(15.0), theme::FG, k.width(), 20.0);
            let r = k.take(g.size().y.max(20.0));
            ui.painter().galley(r.min, g, theme::FG);
        }
    });
    match &j.body {
        Body::Frame { rows, tiles } => {
            y = card(ui, x0, x1, y + 12.0, |ui, k| {
                h2(ui, k.take(24.0), "결과와 인식 시간");
                let c = Cols::scaled(*k.x.start(), k.width(), &FRAME_COLS);
                let names: Vec<String> = model::FRAME_HEAD.iter().map(|s| s.to_string()).collect();
                let mut y = table_head(ui, &c, k.y, &names, &[0, 1]);
                for row in rows {
                    y = frame_row(ui, &c, y, row, cx);
                }
                k.y = y + k.gap;
                note_text(ui, k, model::FRAME_NOTE);
            });
            y = tiles_card(ui, x0, x1, y + theme::GAP, tiles, model::label_legend(rows), cx);
        }
        Body::Bench { rows, photos, matrix } => {
            y = card(ui, x0, x1, y + 12.0, |ui, k| {
                h2(ui, k.take(24.0), "정답 채점과 인식 시간");
                let c = Cols::scaled(*k.x.start(), k.width(), &BENCH_COLS);
                let names: Vec<String> = model::BENCH_HEAD.iter().map(|s| s.to_string()).collect();
                let mut y = table_head(ui, &c, k.y, &names, &[0, 1, 4]);
                for row in rows {
                    y = bench_row(ui, &c, y, row, cx);
                }
                k.y = y + k.gap;
                note_text(ui, k, model::BENCH_NOTE);
            });
            y = matrix_card(ui, x0, x1, y + 12.0, photos, matrix, cx) + theme::GAP;
        }
    }
    y
}

fn main_cards(ui: &mut egui::Ui, x0: f32, x1: f32, top: f32, sc: &Screen, cx: &mut Cx) -> f32 {
    let mut y = match &sc.main {
        Main::Empty(spans) => {
            let bottom = card(ui, x0, x1, top, |ui, k| {
                k.y += 40.0;
                let t = Txt { size: 16.0, muted: 16.0, bold: theme::MUTED };
                let (h, _) = flow(ui, spans, t, pos2(*k.x.start() + 10.0, k.y), (k.width() - 20.0).max(1.0), 24.0, true);
                k.take(h);
                k.y += 40.0;
            });
            bottom + theme::GAP
        }
        Main::Job(j) => job_cards(ui, x0, x1, top, j, cx),
    };
    if !sc.notes.is_empty() {
        y = notes_card(ui, x0, x1, y + theme::GAP, sc, cx);
    }
    y
}

fn zoom_overlay(ctx: &egui::Context, cx: &mut Cx, z: &Zoom) {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("debug_zoom")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        widgets::modal(ui);
        let resp = ui.allocate_rect(screen, Sense::CLICK);
        ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(230));
        let room = Rect::from_min_max(screen.min + vec2(16.0, 16.0), pos2(screen.right() - 16.0, screen.bottom() - 64.0));
        let at = picture(ui, cx, room, &z.key, &z.url, false);
        let cap = Rect::from_min_max(pos2(screen.left() + 16.0, at.bottom() + 10.0), pos2(screen.right() - 16.0, at.bottom() + 34.0));
        label(ui, cap, &z.caption, font(16.0), theme::FG, Align2::CENTER_CENTER);
        if resp.clicked() {
            cx.out.push(Msg::Zoom(None));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;

    #[test]
    fn small_rights_pack_the_buttons_against_the_right_edge() {
        assert_eq!(small_rights(500.0, &[70.0, 50.0, 60.0]), vec![500.0 - 60.0 - 2.0 - 50.0 - 2.0, 500.0 - 60.0 - 2.0, 500.0]);
        assert_eq!(small_rights(500.0, &[70.0]), vec![500.0]);
        assert_eq!(small_rights(500.0, &[]), Vec::<f32>::new());
    }

    #[test]
    fn keys_of_the_page() {
        assert_eq!(key_msg(DebugKey::Current), Msg::Run("current"));
        assert_eq!(key_msg(DebugKey::Bench), Msg::Run("bench"));
        assert_eq!(key_msg(DebugKey::CloseZoom), Msg::Zoom(None));
        assert_eq!(key_msg(DebugKey::Back), Msg::Back);
    }

    #[test]
    fn wake_follows_the_poll_times() {
        let now = Instant::now();
        let mut u = Ui::default();
        assert_eq!(wake(&u, now), None, "닫힌 화면은 깨우지 않는다");
        let mut acts = vec![];
        apply(&mut u, vec![Msg::Open], &mut acts);
        assert_eq!(wake(&u, now), Some(Duration::ZERO), "열고 아직 그리지 않았다: 바로");
        begin(&mut u, now);
        let d = wake(&u, now).unwrap().as_secs_f64();
        assert!(d > model::POLL_LOST && d < model::POLL_LOST + 0.01, "{d}");
        let d = wake(&u, now + Duration::from_secs(2)).unwrap().as_secs_f64();
        assert!((d - 3.002).abs() < 1e-6, "{d}");
        assert_eq!(wake(&u, now + Duration::from_secs(60)).unwrap(), Duration::from_millis(2), "지났으면 곧바로");
        apply(&mut u, vec![Msg::Reply { path: "/api/compare".into(), req: Py::Null, body: loads(r#"{"models": [], "can_control": true, "busy": false}"#).unwrap() }], &mut acts);
        let d = wake(&u, now + Duration::from_millis(500)).unwrap().as_secs_f64();
        assert!((d - (model::POLL_IDLE - 0.5 + 0.002)).abs() < 1e-6, "{d}");
        u.m.st = loads(r#"{"models": [], "can_control": true, "busy": true}"#).unwrap();
        let d = wake(&u, now + Duration::from_millis(100)).unwrap().as_secs_f64();
        assert!((d - (model::POLL_BUSY - 0.1 + 0.002)).abs() < 1e-6, "{d}");
        let later = now + Duration::from_millis(100) + wake(&u, now + Duration::from_millis(100)).unwrap();
        assert_eq!(begin(&mut u, later), vec![Action::new("/api/compare", Py::Null)]);
        apply(&mut u, vec![Msg::Back], &mut acts);
        assert_eq!(wake(&u, later), None);
    }

    #[test]
    fn chooser_keys_and_close() {
        let mut s = UiState::default();
        open(&mut s);
        s.debug.m.st = loads(r#"{"models": [], "can_control": true}"#).unwrap();
        let mut acts = vec![];
        apply(&mut s.debug, vec![Msg::PickOpen], &mut acts);
        assert!(s.debug.m.pick_open);
        chooser_close(&mut s);
        assert!(s.debug.m.pick_open, "적어만 둔다");
        begin(&mut s.debug, Instant::now());
        assert!(!s.debug.m.pick_open && is_open(&s));
    }

    #[test]
    fn pics_from_shapes_reply() {
        let v = loads(r#"{"id": 3, "pics": {"m0": {"w": 960, "h": 600, "shapes": [{"op": "circle", "center": [10, 20], "radius": 5, "color": [255, 200, 80], "thickness": 2}]}, "orig": {"w": 960, "h": 600, "shapes": []}, "bad": {"w": "x", "shapes": 3}}}"#).unwrap();
        let p = pics_of(&v);
        assert_eq!(p.len(), 3);
        assert_eq!((p["m0"].w, p["m0"].shapes.len()), (960.0, 1));
        assert!(matches!(p["m0"].shapes[0], Shape::Circle { center: [10, 20], radius: 5, .. }));
        assert_eq!(p["orig"].shapes.len(), 0);
        assert_eq!((p["bad"].w, p["bad"].shapes.len()), (0.0, 0), "읽을 수 없는 것은 빈 그림으로");
        assert!(pics_of(&Py::Null).is_empty());
        assert!(pics_of(&loads(r#"{"pics": [1, 2]}"#).unwrap()).is_empty());
    }

    #[test]
    fn columns_scale_with_width() {
        let c = Cols::scaled(100.0, 762.0, &FRAME_COLS);
        assert_eq!((c.left(), c.right()), (100.0, 862.0));
        assert_eq!(c.l(1), 100.0 + 171.0 / 2.0 + 8.0);
        assert_eq!(c.r(11), 862.0 - 8.0);
        assert_eq!(c.r(99), 862.0 - 8.0, "없는 칸은 마지막 경계");
        let empty = Cols::scaled(5.0, 10.0, &[]);
        assert_eq!((empty.left(), empty.right()), (0.0, 0.0));
        let zero = Cols::scaled(5.0, 10.0, &[0.0, 0.0]);
        assert!(zero.right().is_finite(), "0 으로 나누지 않는다");
    }

    #[test]
    fn closing_by_key_releases_pictures() {
        {
            let mut s = UiState::default();
            open(&mut s);
            let now = Instant::now();
            begin(&mut s.debug, now);
            s.debug.keep.mark("/api/compare/img/4/orig.jpg");
            s.debug.keep.mark("/api/compare/img/4/m0.jpg");
            assert!(finish(&mut s.debug).is_empty());
            let st = loads(r#"{"job": {"id": 4, "done": 1, "status": "done", "results": []}, "models": [], "can_control": true}"#).unwrap();
            on_reply(&mut s, &Reply { action: Action::new("/api/compare", Py::Null), body: st });
            let pics = loads(r#"{"id": 4, "pics": {"orig": {"w": 960, "h": 600, "shapes": []}}}"#).unwrap();
            on_reply(&mut s, &Reply { action: Action::new("/api/compare/shapes/4", Py::Null), body: pics });
            assert_eq!(s.debug.pics.len(), 1);
            key(&mut s, DebugKey::Back);
            assert!(is_open(&s), "키를 누른 화면에서는 아직 열려 있다: show 가 불려야 정리할 수 있다");
            begin(&mut s.debug, now);
            assert!(!is_open(&s), "Esc 로 닫힌다");
            let mut gone = finish(&mut s.debug);
            gone.sort();
            assert_eq!(gone, vec!["/api/compare/img/4/m0.jpg", "/api/compare/img/4/orig.jpg"], "그리던 그림을 모두 놓아준다");
            assert!(s.debug.pics.is_empty() && s.debug.t0.is_none() && s.debug.keyed.is_empty());
            let acts = open(&mut s);
            assert!(!acts.iter().any(|a| a.path.starts_with("/api/compare/shapes/")), "같은 결과의 그릴 것은 다시 묻지 않는다");
            let acts = begin(&mut s.debug, now);
            assert!(!acts.iter().any(|a| a.path.starts_with("/api/compare/shapes/")));
            assert_eq!(s.debug.pics.len(), 1, "닫았다 다시 연 화면의 그림에도 원과 글자가 있어야 한다");
            assert_eq!(s.debug.pics.get("orig").map(|p| p.w), Some(960.0));
        }
        let mut s = UiState::default();
        open(&mut s);
        s.debug.m.zoom = Some(Zoom { key: "m0".into(), url: "a".into(), caption: "c".into() });
        s.debug.keep.mark("a");
        finish(&mut s.debug);
        s.debug.keep.mark("a");
        key(&mut s, DebugKey::CloseZoom);
        begin(&mut s.debug, Instant::now());
        assert!(is_open(&s) && s.debug.m.zoom.is_none());
        assert!(finish(&mut s.debug).is_empty());
    }

    #[test]
    fn sync_pics_follows_the_model() {
        let from = loads(r#"{"id": 4, "pics": {"orig": {"w": 960, "h": 600, "shapes": []}, "m0": {"w": 960, "h": 600, "shapes": []}}}"#).unwrap();
        let one = || HashMap::from([("x".to_string(), Pic { w: 1.0, shapes: vec![] })]);
        assert!(sync_pics(one(), true, &Py::Null).is_empty());
        assert!(sync_pics(one(), false, &Py::Null).is_empty());
        let got = sync_pics(HashMap::new(), true, &from);
        assert_eq!(got.len(), 2);
        assert_eq!(got.get("m0").map(|p| p.w), Some(960.0));
        assert!(sync_pics(HashMap::new(), false, &from).is_empty());
        let kept = sync_pics(one(), true, &from);
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["x"]);
        assert!(sync_pics(HashMap::new(), true, &loads(r#"{"pics": 3}"#).unwrap()).is_empty());
    }

    #[test]
    fn is_field_only_for_listed_ids() {
        let (a, b, c) = (egui::Id::unique("a"), egui::Id::unique("b"), egui::Id::unique("c"));
        assert!(is_field(&[a, b], Some(a)) && is_field(&[a, b], Some(b)));
        assert!(!is_field(&[a, b], Some(c)), "버튼의 초점은 칸의 초점이 아니다");
        assert!(!is_field(&[a, b], None));
        assert!(!is_field(&[], Some(a)));
        let ctx = egui::Context::default();
        let mut u = Ui { fields: vec![a], ..Default::default() };
        assert!(!field_focused(&u, &ctx));
        u.m.open = true;
        assert!(!field_focused(&u, &ctx), "초점 가진 것이 없다");
    }

    #[test]
    fn open_and_reply_go_through_the_model() {
        let mut s = UiState::default();
        assert!(!is_open(&s));
        let acts = open(&mut s);
        assert!(is_open(&s));
        assert_eq!(acts, vec![Action::new("/api/compare/ui", Py::Null), Action::new("/api/compare", Py::Null)]);
        on_reply(&mut s, &Reply { action: Action::new("/api/compare/ui", Py::Null), body: loads(r#"{"models": ["b.rknn"], "repeat": 10}"#).unwrap() });
        assert_eq!((s.debug.m.selected.clone(), s.debug.m.repeat), (Some(vec!["b.rknn".to_string()]), 10));
        on_reply(&mut s, &Reply { action: Action::bare("/api/records"), body: loads(r#"{"error": "x"}"#).unwrap() });
        assert!(s.debug.m.waiting && s.debug.pending.is_empty());
        let st = loads(r#"{"job": {"id": 4, "done": 1, "status": "running", "results": []}, "models": [], "can_control": true}"#).unwrap();
        on_reply(&mut s, &Reply { action: Action::new("/api/compare", Py::Null), body: st });
        assert_eq!(s.debug.pending, vec![Action::new("/api/compare/shapes/4", Py::Null)]);
        let pics = loads(r#"{"id": 4, "pics": {"orig": {"w": 960, "h": 600, "shapes": []}}}"#).unwrap();
        on_reply(&mut s, &Reply { action: Action::new("/api/compare/shapes/4", Py::Null), body: pics });
        assert_eq!(s.debug.pics.len(), 1);
    }
}
