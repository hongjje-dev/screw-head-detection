//! 부품 등록 창(고급)을 그린다.

#[path = "register_model.rs"]
pub mod model;

use super::records::widgets::{self, InputOpt, Look, button, font, galley_wrap, label, mono};
use super::loader::{self, PollDo};
use super::{Action, Frame, Reply, UiState, filepick, theme};
use crate::store::Py;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use model::{Msg, ProdForm};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Ui {
    pub m: model::Model,
    inbox: Vec<Msg>,
    cam_poll: loader::Poll,
    epoch: Option<Instant>,
    told_bad: String,
    keep: widgets::Keep,
    pub pick: filepick::Ui,
    pick_open: bool,
}

impl Ui {
    pub fn wake(&self, now: Instant) -> Option<Duration> {
        if !self.m.cam {
            return None;
        }
        let left = self.cam_poll.next_ms? - ms_since(self.epoch?, now);
        Duration::try_from_secs_f64(left.max(0.0) / 1000.0).ok()
    }

    pub fn set_cam_poll(&mut self, p: loader::Poll, epoch: Instant) {
        self.cam_poll = p;
        self.epoch = Some(epoch);
    }
}

fn ms_since(epoch: Instant, now: Instant) -> f64 {
    now.saturating_duration_since(epoch).as_secs_f64() * 1000.0
}

const CAM: &str = "/api/camera.jpg";

fn apply(u: &mut Ui, msgs: Vec<Msg>, st: &Py, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (m, a) = model::update(std::mem::take(&mut u.m), msg, st);
        u.m = m;
        acts.extend(a);
    }
}

pub fn close_by_key(s: &mut UiState) {
    s.reg.inbox.push(Msg::Close { ok: 0 });
}

pub fn answer(s: &mut UiState, yes: bool) {
    s.reg.inbox.push(Msg::Confirm(yes));
}

pub fn open_on(s: &mut UiState, code: &str, known: bool) {
    s.register = true;
    if code.is_empty() {
        return;
    }
    if known {
        s.reg.inbox.push(Msg::PickProduct { code: code.to_string(), ok: 0 });
    } else {
        s.reg.inbox.extend([Msg::New { ok: 0 }, Msg::Typed(ProdForm { code: code.to_string(), ..Default::default() })]);
    }
}

#[cfg(test)]
pub(crate) fn inbox_len(s: &UiState) -> usize {
    s.reg.inbox.len()
}

pub fn chooser_key(s: &mut UiState, nav: super::keys::Nav) {
    s.reg.pick.key(nav);
}

pub fn chooser_close(s: &mut UiState) {
    s.reg.inbox.push(Msg::PickClose);
}

pub fn drafting(s: &UiState) -> bool {
    model::drafting(&s.reg.m, &s.reg.inbox)
}

fn closed(s: &mut UiState, f: &mut Frame) {
    s.register = false;
    s.reg.told_bad.clear();
    s.reg.pick_open = false;
    s.reg.cam_poll = loader::Poll::default();
    for p in s.reg.keep.sweep() {
        f.tex.forget(&p);
    }
    f.tex.forget(CAM);
}

fn cam_step(ctx: &egui::Context, u: &mut Ui, f: &mut Frame, st: &Py, acts: &mut Vec<Action>) {
    if !u.m.cam {
        if u.cam_poll != loader::Poll::default() {
            u.cam_poll = loader::Poll::default();
            f.tex.forget(CAM);
        }
        return;
    }
    let now_ms = ms_since(*u.epoch.get_or_insert(f.now), f.now);
    for _ in 0..2 {
        let (p, todo) = loader::poll(&u.cam_poll, f.tex.arrived(CAM), f.tex.state(CAM), now_ms, model::REG_CAM_MS as f64, 1000.0);
        u.cam_poll = p;
        match todo {
            PollDo::Nothing => break,
            PollDo::Ask => f.tex.refresh(ctx, f.backend, CAM),
            PollDo::Got(ok) => {
                let size = f.tex.peek(CAM).filter(|_| ok).map(|t| {
                    let [w, h] = t.resolution();
                    [w as f64, h as f64]
                });
                apply(u, vec![Msg::CamFrame(size)], st, acts);
                break;
            }
        }
    }
}

pub fn show(ctx: &egui::Context, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let st = f.st;
    let mut acts = vec![];
    let mut first = vec![];
    if !s.reg.m.open {
        first.push(Msg::Open);
    }
    first.extend(std::mem::take(&mut s.reg.inbox));
    apply(&mut s.reg, first, st, &mut acts);
    if !s.reg.m.open {
        closed(s, f);
        return acts;
    }
    cam_step(ctx, &mut s.reg, f, st, &mut acts);
    if s.reg.m.path_open && !s.reg.pick_open {
        s.reg.pick.open(ctx);
    }
    s.reg.pick_open = s.reg.m.path_open;
    let sc = model::screen(&s.reg.m, st);
    let mut out = vec![];
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("register_window")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        widgets::modal(ui);
        ui.allocate_rect(screen, Sense::hover());
        ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 184));
        let rg = screen.shrink(8.0);
        ui.painter().rect_filled(rg, 0.0, theme::PANEL);
        ui.painter().rect_stroke(rg, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
        window(ui, rg.shrink(13.0), &sc, &mut s.reg, f, &mut out);
    });
    if s.reg.m.path_open {
        match s.reg.pick.show_over(ctx, "register_pick") {
            Some(filepick::Done::Picked(p)) => out.extend([Msg::Path(p), Msg::Upload { ok: 0 }]),
            Some(filepick::Done::Cancel) => out.push(Msg::PickClose),
            None => {}
        }
    }
    if let Some((q, _)) = s.reg.m.ask.clone() {
        if let Some(yes) = widgets::confirm(ctx, "register_confirm", &q) {
            out.push(Msg::Confirm(yes));
        }
    }
    apply(&mut s.reg, out, st, &mut acts);
    for p in s.reg.keep.sweep() {
        f.tex.forget(&p);
    }
    if !s.reg.m.open {
        closed(s, f);
    }
    acts
}

fn text_w(ui: &egui::Ui, t: &str, size: f32) -> f32 {
    widgets::galley(ui, t, font(size), theme::FG, f32::INFINITY).size().x
}

fn window(ui: &mut egui::Ui, r: Rect, sc: &model::Screen, u: &mut Ui, f: &mut Frame, out: &mut Vec<Msg>) {
    let head = Rect::from_min_size(r.min, vec2(r.width(), 36.0));
    let tw = widgets::galley(ui, "대상 부품 등록", theme::bold(18.0), theme::FG, f32::INFINITY).size().x;
    label(ui, Rect::from_min_size(head.min, vec2(tw + 2.0, 36.0)), "대상 부품 등록", theme::bold(18.0), theme::FG, Align2::LEFT_CENTER);
    let mut x = head.left() + tw + 12.0;
    label(ui, Rect::from_min_size(pos2(x, head.top()), vec2(30.0, 36.0)), "부품", font(13.0), theme::MUTED, Align2::LEFT_CENTER);
    x += text_w(ui, "부품", 13.0) + 8.0;
    let sel = Rect::from_min_size(pos2(x, head.top()), vec2(428.0, 36.0));
    if let Some(i) = widgets::select(ui, "register_product", sel, &sc.products, sc.product_at, sc.product_enabled, 16.0, widgets::OnChange::Blur) {
        out.push(Msg::PickProduct { code: sc.products[i].0.clone(), ok: 0 });
    }
    x = sel.right() + 12.0;
    let nw = 28.0 + text_w(ui, "새 부품", 14.0);
    let nb = Rect::from_min_size(pos2(x, head.top() + 2.0), vec2(nw, 32.0));
    if button(ui, nb, "새 부품", &Look::default().size(14.0).on(sc.is_new).enabled(sc.new_enabled)).clicked() {
        out.push(Msg::New { ok: 0 });
    }
    x = nb.right() + 12.0;
    let cw = 28.0 + text_w(ui, "닫기 (Esc)", 14.0);
    let cb = Rect::from_min_size(pos2(head.right() - cw, head.top() + 2.0), vec2(cw, 32.0));
    if !sc.ctl {
        label(ui, Rect::from_min_max(pos2(x, head.top()), pos2(cb.left() - 12.0, head.bottom())), "보기 전용 (등록과 고치기는 장치 화면에서)", font(13.0), theme::MUTED, Align2::LEFT_CENTER);
    }
    if button(ui, cb, "닫기 (Esc)", &Look::default().size(14.0)).clicked() {
        out.push(Msg::Close { ok: 0 });
    }
    let py = head.bottom() + 8.0;
    let sw = 32.0 + text_w(ui, "부품 저장", 15.0);
    let dw = 32.0 + text_w(ui, "부품 지우기", 15.0);
    let flex = r.width() - 150.0 - 96.0 - sw - dw - 5.0 * 8.0;
    let (nw2, mw) = (flex / 2.4, flex * 1.4 / 2.4);
    let xs = [r.left(), r.left() + 158.0, r.left() + 158.0 + nw2 + 8.0, r.left() + 158.0 + nw2 + 8.0 + mw + 8.0];
    let ws = [150.0, nw2, mw, 96.0];
    let names = ["코드", "이름", "메모", "면 수 (1~6)"];
    let mut form = u.m.form.clone();
    let mut typed = false;
    for i in 0..4 {
        label(ui, Rect::from_min_size(pos2(xs[i], py), vec2(ws[i], 17.0)), names[i], font(13.0), theme::MUTED, Align2::LEFT_CENTER);
        let ir = Rect::from_min_size(pos2(xs[i], py + 21.0), vec2(ws[i], 37.0));
        let number = i == 3;
        let (slot, max, enabled, fnt, hint) = match i {
            0 => (&mut form.code, 12, sc.code_enabled, mono(16.0), String::new()),
            1 => (&mut form.name, 40, sc.fields_enabled, font(16.0), String::new()),
            2 => (&mut form.note, 100, sc.fields_enabled, font(16.0), String::new()),
            _ => (&mut form.faces, 3, sc.fields_enabled, font(16.0), sc.faces_hint.clone()),
        };
        let before = slot.clone();
        let rsp = widgets::input(ui, &format!("register_field_{i}"), ir, slot, InputOpt { enabled, font: fnt, hint, max, number, ..Default::default() });
        if i == 0 && u.m.focus_code {
            rsp.request_focus();
            u.m.focus_code = false;
        }
        typed |= *slot != before;
    }
    if typed {
        out.push(Msg::Typed(ProdForm { ..form }));
    }
    let bx = r.right() - dw - 8.0 - sw;
    let sb = Rect::from_min_size(pos2(bx, py + 21.0), vec2(sw, 37.0));
    if button(ui, sb, "부품 저장", &Look::default().size(15.0).on(sc.save_product_big).enabled(sc.save_product)).clicked() {
        out.push(Msg::SaveProduct { ok: 0 });
    }
    let db = Rect::from_min_size(pos2(r.right() - dw, py + 21.0), vec2(dw, 37.0));
    let rsp = button(ui, db, "부품 지우기", &Look::default().size(15.0).enabled(sc.del_product));
    let rsp = widgets::tip(rsp, &sc.del_why);
    if rsp.clicked() {
        out.push(Msg::DeleteProduct { ok: 0 });
    }
    let ny = py + 58.0 + 8.0;
    let nr = Rect::from_min_size(pos2(r.left(), ny), vec2(r.width(), 19.0));
    label(ui, nr, &sc.note, font(13.0), if sc.note_say { theme::FG } else { theme::MUTED }, Align2::LEFT_CENTER);
    let fy = ny + 19.0 + 8.0;
    let fh = if sc.faces.is_empty() { 42.0 } else { 46.0 };
    let fr = Rect::from_min_size(pos2(r.left(), fy), vec2(r.width() - 200.0, fh));
    if let Some(k) = super::records::faces_row(ui, fr, &sc.faces, Some(132.0)) {
        out.push(Msg::Face { k, ok: 0 });
    }
    label(ui, Rect::from_min_max(pos2(r.right() - 200.0, fy), pos2(r.right(), fy + fh)), &sc.sum, font(15.0), theme::FG, Align2::RIGHT_CENTER);
    let hint = Rect::from_min_max(pos2(r.left(), r.bottom() - 19.0), r.max);
    label(ui, hint, model::HINT, font(13.0), theme::MUTED, Align2::LEFT_CENTER);
    let main = Rect::from_min_max(pos2(r.left(), fy + fh + 8.0), pos2(r.right(), hint.top() - 8.0));
    let side_w = (0.24 * ui.ctx().content_rect().width()).clamp(280.0, 400.0);
    let stage = Rect::from_min_max(main.min, pos2(main.right() - side_w - 12.0, main.bottom()));
    let side = Rect::from_min_max(pos2(main.right() - side_w, main.top()), main.max);
    paint_stage(ui, stage, sc, u, f, out);
    paint_side(ui, side, sc, u, out);
}

fn paint_stage(ui: &mut egui::Ui, rect: Rect, sc: &model::Screen, u: &mut Ui, f: &mut Frame, out: &mut Vec<Msg>) {
    let ctx = ui.ctx().clone();
    let st = &sc.stage;
    let rsp = ui.interact(rect, egui::Id::unique("register_stage"), if st.can { Sense::CLICK } else { Sense::hover() });
    ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
    let fit = st.fit.map(|[w, h]| widgets::contain(rect, w as f32, h as f32));
    let mut waiting = false;
    if let Some(fr) = fit {
        ui.painter().rect_stroke(fr, 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
        let src = if sc.cam_on { CAM.to_string() } else { st.src.clone() };
        if !src.is_empty() {
            u.keep.mark(&src);
            let got = f.tex.get(&ctx, f.backend, &src);
            waiting = got.is_none() && f.tex.state(&src) == loader::State::Loading;
            match got {
                Some(t) => {
                    ui.painter().image(t.id(), fr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                None if !sc.cam_on && f.tex.state(&src) == loader::State::Missing && u.told_bad != src => {
                    u.told_bad = src.clone();
                    out.push(Msg::PhotoFailed(src));
                }
                None => {}
            }
        }
        if st.draw && !waiting {
            let [w, _] = st.fit.unwrap_or([1.0, 1.0]);
            let s = fr.width() / w as f32;
            for c in &u.m.circles {
                let center = pos2(fr.left() + c[0] as f32 * fr.width(), fr.top() + c[1] as f32 * fr.height());
                let rad = c[2] as f32 * w as f32 * s;
                ui.painter().circle_stroke(center, rad, Stroke::new(5.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140)));
                ui.painter().circle_stroke(center, rad, Stroke::new(2.0, Color32::WHITE));
            }
        }
        if rsp.clicked() {
            if let Some(p) = rsp.interact_pointer_pos() {
                if let Some(v) = widgets::pos_in(fr, p) {
                    out.push(Msg::Press { fx: v.x as f64, fy: v.y as f64, near: model::REG_TOUCH / fr.width() as f64 });
                }
            }
        }
    }
    if !st.note.is_empty() {
        let g = galley_wrap(ui, &st.note, font(17.0), theme::MUTED, rect.width() - 32.0);
        let p = Align2::CENTER_CENTER.align_size_within_rect(g.size(), rect).min;
        ui.painter().galley(p, g, theme::MUTED);
    }
    if !st.badge.is_empty() {
        let g = widgets::galley(ui, &st.badge, font(15.0), theme::FG, rect.width());
        let br = Rect::from_min_size(rect.min, g.size() + vec2(28.0, 14.0));
        ui.painter().rect_filled(br, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 184));
        ui.painter().galley(br.min + vec2(14.0, 7.0), g, theme::FG);
    }
    if st.can {
        rsp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

pub fn side_step(h: Option<f32>) -> f32 {
    h.map_or(0.0, |h| if h.is_finite() { h.max(0.0) } else { 0.0 } + 8.0)
}

fn paint_side(ui: &mut egui::Ui, rect: Rect, sc: &model::Screen, u: &mut Ui, out: &mut Vec<Msg>) {
    let mut y = rect.top();
    let w = rect.width();
    let row = |y: f32, h: f32| Rect::from_min_size(pos2(rect.left(), y), vec2(w, h));
    let t = row(y, 26.0);
    let g = widgets::galley(ui, &sc.face_name, theme::bold(20.0), theme::FG, w);
    let nw = g.size().x;
    label(ui, t, &sc.face_name, theme::bold(20.0), theme::FG, Align2::LEFT_CENTER);
    if sc.dirty {
        label(ui, Rect::from_min_max(pos2(t.left() + nw + 12.0, t.top() + 3.0), t.max), "저장 안 됨", font(14.0), theme::FG, Align2::LEFT_CENTER);
    }
    y += 26.0 + 8.0;
    let cr = row(y, 42.0);
    label(ui, cr, "나사 수 (0~99)", font(15.0), theme::FG, Align2::LEFT_CENTER);
    let ir = Rect::from_min_max(pos2(cr.right() - 96.0, cr.top()), cr.max);
    let mut count = u.m.count.clone();
    widgets::input(ui, "register_count", ir, &mut count, InputOpt { enabled: sc.count_enabled, font: theme::bold(22.0), hint: "-".into(), align: egui::Align::Max, max: 8, number: true });
    if count != u.m.count {
        out.push(Msg::Count(count));
    }
    y += 42.0 + 8.0;
    let spots_h = if sc.spots.is_empty() { 0.0 } else { 20.0 };
    if !sc.spots.is_empty() {
        label(ui, row(y, spots_h), &sc.spots, font(15.0), theme::FG, Align2::LEFT_CENTER);
    }
    y += side_step(Some(spots_h));
    let mut diff_h = None;
    if sc.diff {
        let g = galley_wrap(ui, "나사 수가 나사 자리 수와 달라, 검사할 때 나사 수로만 비교합니다", font(13.0), theme::MUTED, w);
        diff_h = Some(g.size().y);
        ui.painter().galley(pos2(rect.left(), y), g, theme::MUTED);
    }
    y += side_step(diff_h);
    let mut info_h = 0.0;
    if !sc.info.is_empty() {
        let g = galley_wrap(ui, &sc.info, font(13.0), theme::MUTED, w);
        info_h = g.size().y.max(19.0);
        let ir = row(y, info_h);
        ui.painter().galley(ir.min, g, theme::MUTED);
        widgets::tip(ui.interact(ir, egui::Id::unique("register_info"), Sense::hover()), &sc.info_tip);
    }
    y += side_step(Some(info_h));
    let b3 = (w - 4.0) / 3.0;
    let at = |i: f32| Rect::from_min_size(pos2(rect.left() + i * (b3 + 2.0), y), vec2(b3, 40.0));
    if button(ui, at(0.0), "카메라 보기", &Look::default().on(sc.cam_on).enabled(sc.cam_enabled)).clicked() {
        out.push(Msg::Cam);
    }
    if button(ui, at(1.0), "사진 찍기", &Look::default().enabled(sc.shoot_enabled)).clicked() {
        out.push(Msg::Shoot { ok: 0 });
    }
    if button(ui, at(2.0), "사진 파일", &Look::default().on(u.m.path_open).enabled(sc.shoot_enabled)).clicked() {
        out.push(Msg::PickFile);
    }
    y += 40.0 + 8.0;
    if button(ui, row(y, 40.0), "처음으로", &Look::default().enabled(sc.reset_enabled)).clicked() {
        out.push(Msg::Reset);
    }
    y += 40.0 + 8.0;
    if button(ui, row(y, 46.0), "이 면 저장", &Look::default().size(18.0).on(sc.save_big).enabled(sc.save_enabled)).clicked() {
        out.push(Msg::SaveFace { ok: 0 });
    }
    y += 46.0 + 8.0;
    if button(ui, row(y, 40.0), "이 면 지우기", &Look::default().enabled(sc.clear_enabled)).clicked() {
        out.push(Msg::ClearFace { ok: 0 });
    }
    y += 40.0 + 8.0;
    if !u.m.msg.is_empty() {
        let g = galley_wrap(ui, &u.m.msg, font(13.0), theme::FG, w);
        ui.painter().galley(pos2(rect.left(), y), g, theme::FG);
    }
}

pub fn on_reply(s: &mut UiState, r: &Reply) {
    let p = r.action.path.split('?').next().unwrap_or("");
    if p.starts_with("/api/define/") || p == "/api/products" || p == "/api/products/delete" {
        s.reg.inbox.push(Msg::Reply { path: r.action.path.clone(), req: r.action.body.clone(), body: r.body.clone() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_step_counts_empty_rows_but_not_hidden_ones() {
        assert_eq!(side_step(Some(20.0)), 28.0);
        assert_eq!(side_step(Some(42.0)), 50.0);
        assert_eq!(side_step(Some(0.0)), 8.0);
        assert_eq!(side_step(None), 0.0);
        assert_eq!(side_step(Some(-5.0)), 8.0);
        assert_eq!(side_step(Some(f32::NAN)), 8.0);
        assert_eq!(side_step(Some(f32::INFINITY)), 8.0);
    }

    #[test]
    fn side_rows_of_a_new_product_match_fixed_numbers() {
        let top: f32 = [Some(26.0), Some(42.0), Some(0.0), None, Some(0.0)].into_iter().map(side_step).sum();
        assert_eq!(top, 100.0);
        let top: f32 = [Some(26.0), Some(42.0), Some(20.0), None, Some(19.0)].into_iter().map(side_step).sum();
        assert_eq!(top, 139.0);
    }
}
