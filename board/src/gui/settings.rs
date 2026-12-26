//! 설정 서랍을 그린다.

#[path = "settings_model.rs"]
pub mod model;

use super::records::widgets::{self, Look, Stack, button, font, galley_wrap, heading, label};
use super::{Action, Frame, Reply, UiState, theme};
use crate::recognize;
use crate::store::Py;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use model::{Msg, PARAMS};

#[derive(Default)]
pub struct Ui {
    pub m: model::Model,
    last_pass: Option<u64>,
    pending: Vec<Action>,
    bar_keys: Vec<super::keys::BarKey>,
    last_focus: Option<egui::Id>,
}

pub fn bar_focused(ctx: &egui::Context) -> Option<usize> {
    let id = ctx.memory(|m| m.focused())?;
    PARAMS.iter().position(|p| egui::Id::unique(p.key) == id)
}

pub fn bar_key(s: &mut UiState, k: super::keys::BarKey) {
    s.settings.bar_keys.push(k);
}

pub fn close(s: &mut UiState, st: &Py) -> Vec<Action> {
    let mut acts = vec![];
    apply(&mut s.settings, vec![Msg::Close], st, &mut acts);
    s.drawer = false;
    acts
}

pub fn answer(s: &mut UiState, yes: bool, st: &Py) -> Vec<Action> {
    let mut acts = vec![];
    apply(&mut s.settings, vec![Msg::Confirm(yes)], st, &mut acts);
    acts
}

const W: f32 = 440.0;
const PAD: f32 = 16.0;

fn content(panel: Rect, top: f32) -> Rect {
    Rect::from_min_max(pos2(panel.left() + PAD, top + PAD), pos2(panel.right() - PAD, top + panel.height() - PAD))
}

fn focus_moved(prev: Option<egui::Id>, now: Option<egui::Id>) -> Option<egui::Id> {
    now.filter(|n| prev != Some(*n))
}

fn apply(u: &mut Ui, msgs: Vec<Msg>, st: &Py, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (m, a) = model::update(std::mem::take(&mut u.m), msg, st);
        u.m = m;
        acts.extend(a);
    }
}

pub fn show(ctx: &egui::Context, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let st = f.st;
    let mut acts = std::mem::take(&mut s.settings.pending);
    let pass = ctx.cumulative_pass_nr();
    if s.settings.last_pass.is_none_or(|p| p + 1 < pass) {
        apply(&mut s.settings, vec![Msg::Open], st, &mut acts);
        s.settings.last_focus = ctx.memory(|m| m.focused());
    }
    s.settings.last_pass = Some(pass);
    let bar_keys = std::mem::take(&mut s.settings.bar_keys);
    let sc = model::screen(&s.settings.m, st);
    let mut out = vec![];
    let screen = ctx.content_rect();
    let mut close = false;
    let mut open_reg = false;
    let last_focus = s.settings.last_focus;
    egui::Area::new(egui::Id::unique("settings_drawer")).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_rect(screen, Sense::hover());
        let panel = Rect::from_min_max(pos2(screen.right() - W.min(screen.width()), screen.top()), screen.max);
        let shade = Rect::from_min_max(screen.min, pos2(panel.left(), screen.bottom()));
        ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
        if ui.interact(shade, egui::Id::unique("settings_shade"), Sense::CLICK).clicked() {
            close = true;
        }
        ui.painter().rect_filled(panel, 0.0, theme::PANEL);
        ui.painter().vline(panel.left() + 0.5, panel.y_range(), Stroke::new(1.0, theme::DIM));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(panel.left() + 1.0, panel.top()), panel.max)));
        egui::ScrollArea::vertical().id_salt("settings_scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            let top = ui.cursor().min.y;
            let used = drawer(ui, content(panel, top), &sc, &bar_keys, &mut out, &mut close, &mut open_reg, super::doctor::entry(st).is_some());
            ui.allocate_rect(Rect::from_min_max(pos2(panel.left(), top), pos2(panel.right() - 1.0, used + PAD)), Sense::hover());
            let moved = focus_moved(last_focus, ui.memory(|m| m.focused())).and_then(|id| place(ui.ctx(), id));
            if let Some((_, rect)) = moved.filter(|(layer, _)| *layer == ui.layer_id()) {
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
            }
        });
    });
    s.settings.last_focus = ctx.memory(|m| m.focused());
    if let Some((_, q)) = s.settings.m.ask.clone() {
        if let Some(yes) = widgets::confirm(ctx, "settings_confirm", &q) {
            out.push(Msg::Confirm(yes));
        }
    }
    apply(&mut s.settings, out, st, &mut acts);
    if close {
        acts.extend(self::close(s, st));
    }
    if open_reg && !s.register {
        s.register = true;
    }
    acts
}

fn place(ctx: &egui::Context, id: egui::Id) -> Option<(egui::LayerId, Rect)> {
    ctx.viewport(|v| v.this_pass.widgets.get(id).or_else(|| v.prev_pass.widgets.get(id)).map(|w| (w.layer_id, w.rect)))
}

#[allow(clippy::too_many_arguments)]
fn drawer(ui: &mut egui::Ui, inner: Rect, sc: &model::Screen, bar_keys: &[super::keys::BarKey], out: &mut Vec<Msg>, close: &mut bool, open_reg: &mut bool, setup: bool) -> f32 {
    let mut k = Stack::new(inner, 20.0);
    let w = k.width();
    let ctl = sc.ctl;
    let head = k.take(32.0);
    label(ui, head, "설정", font(18.0), theme::FG, Align2::LEFT_CENTER);
    let bw = 28.0 + text_w(ui, "닫기 (Esc)", 14.0);
    if button(ui, Rect::from_min_size(pos2(head.right() - bw, head.top()), vec2(bw, 32.0)), "닫기 (Esc)", &Look::default().size(14.0)).clicked() {
        *close = true;
    }
    if !ctl {
        label(ui, k.take(18.0), "보기 전용 (설정은 장치 화면에서 고칩니다)", font(13.0), theme::MUTED, Align2::LEFT_CENTER);
    }
    let g = galley_wrap(ui, &sc.msg, font(13.0), theme::FG, w);
    let r = k.take(g.size().y.max(18.0));
    ui.painter().galley(r.min, g, theme::FG);
    k.gap = 10.0;
    heading(ui, k.take(26.0), "파라미터");
    let val_col = sc.params.iter().map(|pv| text_w_bold(ui, &pv.text, 20.0)).fold(text_w_bold(ui, "0.00", 20.0), f32::max);
    for (i, pv) in sc.params.iter().enumerate() {
        let row = k.take(24.0);
        let val_w = text_w_bold(ui, &pv.text, 20.0);
        label(ui, row, PARAMS[i].name, font(13.0), theme::MUTED, Align2::LEFT_BOTTOM);
        let auto = sc.auto(i);
        label(ui, Rect::from_min_max(pos2(row.right() - val_w - 2.0, row.top()), row.max), &pv.text, theme::bold(20.0), if auto { theme::MUTED } else { theme::FG }, Align2::RIGHT_BOTTOM);
        {
            let aw = 18.0 + 10.0 + text_w(ui, "자동", 15.0) + 2.0;
            let ar = Rect::from_min_size(pos2(row.right() - val_col - 14.0 - aw, row.top()), vec2(aw, row.height()));
            if widgets::checkbox(ui, ar, auto, "자동", ctl, 15.0) {
                out.push(if i == 0 { Msg::ConfAuto(!auto) } else { Msg::TolAuto(!auto) });
            }
        }
        k.y -= 6.0;
        let bar = k.take(34.0);
        let p = &PARAMS[i];
        let (v, released) = widgets::slider(ui, p.key, bar, pv.value, p.min, p.max, p.step, ctl && !auto, bar_keys);
        let t = model::range_text(v, p);
        if released {
            out.push(Msg::Release { k: i, v: t });
        } else if t != pv.text && ctl && !auto && ui.ctx().input(|inp| inp.pointer.primary_down()) {
            out.push(Msg::Drag { k: i, v: t });
        }
        k.y -= 6.0;
        let note = k.take(16.0);
        if !auto {
            label(ui, note, model::PARAM_NOTES[i], font(12.0), theme::MUTED, Align2::LEFT_CENTER);
        }
    }
    k.y += 10.0;
    heading(ui, k.take(26.0), "설정");
    let mut form = sc.form.clone();
    let mut edited = false;
    if widgets::checkbox(ui, k.take(18.0), !form.screws_only, recognize::LINE_NAME, ctl, 15.0) {
        form.screws_only = !form.screws_only;
        edited = true;
    }
    label(ui, k.take(15.0), "펜 색", font(13.0), theme::MUTED, Align2::LEFT_BOTTOM);
    k.y -= 6.0;
    let at = sc.pens.iter().position(|o| o.0 == form.pen).unwrap_or(0);
    let pens = model::short_options(&sc.pens);
    if let Some(i) = widgets::select(ui, "settings_pen", k.take(37.0), &pens, at, ctl && !form.screws_only, 16.0, widgets::OnChange::Stay) {
        form.pen = sc.pens[i].0.clone();
        edited = true;
    }
    if widgets::checkbox(ui, k.take(18.0), form.use_ref, "나사 자리로 번호 고정", ctl, 15.0) {
        form.use_ref = !form.use_ref;
        edited = true;
    }
    if widgets::checkbox(ui, k.take(18.0), form.save, "검사한 사진 저장", ctl, 15.0) {
        form.save = !form.save;
        edited = true;
    }
    let row = k.take(37.0);
    let half = (row.width() - 2.0) / 2.0;
    if button(ui, Rect::from_min_size(row.min, vec2(half, row.height())), "설정 저장", &Look::default().enabled(ctl)).clicked() {
        out.push(Msg::Save);
    }
    if button(ui, Rect::from_min_size(pos2(row.left() + half + 2.0, row.top()), vec2(half, row.height())), "취소", &Look::default().enabled(ctl)).clicked() {
        out.push(Msg::Cancel);
    }
    if edited {
        out.insert(0, Msg::Edit(form));
    }
    k.y += 10.0;
    let _ = &open_reg;
    if let Some(opts) = sc.products.as_ref().filter(|o| model::pick_product(o)) {
        heading(ui, k.take(26.0), model::PRODUCT_HEAD);
        let at = opts.iter().position(|o| o.0 == sc.product).unwrap_or(0);
        if let Some(i) = widgets::select(ui, "settings_product", k.take(37.0), opts, at, ctl, 16.0, widgets::OnChange::Blur) {
            out.push(Msg::PickProduct(opts[i].0.clone()));
        }
        k.y += 10.0;
    }
    heading(ui, k.take(26.0), model::CAMERA_HEAD);
    let mut last = k.take(37.0);
    if button(ui, last, model::TUNING_TEXT, &Look::default()).clicked() {
        super::tuning::request_open(ui.ctx());
    }
    if setup {
        last = k.take(37.0);
        if button(ui, last, super::doctor_model::TITLE, &Look::default()).clicked() {
            super::doctor::request_open(ui.ctx());
        }
    }
    last.bottom()
}

fn text_w(ui: &egui::Ui, t: &str, size: f32) -> f32 {
    widgets::galley(ui, t, font(size), theme::FG, f32::INFINITY).size().x
}

fn text_w_bold(ui: &egui::Ui, t: &str, size: f32) -> f32 {
    widgets::galley(ui, t, theme::bold(size), theme::FG, f32::INFINITY).size().x
}

pub(super) fn take_pending(s: &mut UiState) -> Vec<Action> {
    std::mem::take(&mut s.settings.pending)
}

pub fn on_reply(s: &mut UiState, r: &Reply) {
    if r.action.path != "/api/settings" && r.action.path != "/api/product" {
        return;
    }
    let msg = Msg::Reply { path: r.action.path.clone(), req: r.action.body.clone(), body: r.body.clone() };
    let st = Py::Null;
    let (m, a) = model::update(std::mem::take(&mut s.settings.m), msg, &st);
    s.settings.m = m;
    s.settings.pending.extend(a);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_is_the_padded_panel_when_not_scrolled() {
        for (w, h) in [(1920.0, 1080.0), (1280.0, 800.0), (320.0, 200.0)] {
            let panel = Rect::from_min_max(pos2(w - W.min(w), 0.0), pos2(w, h));
            assert_eq!(content(panel, panel.top()), panel.shrink(16.0), "{w}x{h}");
        }
        let panel = Rect::from_min_max(pos2(100.0, 30.0), pos2(540.0, 830.0));
        assert_eq!(content(panel, 30.0), panel.shrink(16.0));
    }

    #[test]
    fn content_goes_up_by_what_was_scrolled_and_keeps_its_sides() {
        let panel = Rect::from_min_max(pos2(840.0, 0.0), pos2(1280.0, 800.0));
        let at0 = content(panel, 0.0);
        for scrolled in [0.5, 1.0, 154.0, 800.0, 5000.0] {
            let at = content(panel, -scrolled);
            assert_eq!((at.left(), at.right()), (at0.left(), at0.right()), "좌우는 그대로");
            assert_eq!(at.top(), at0.top() - scrolled, "굴린 만큼 위로");
            assert_eq!(at.width(), 440.0 - 32.0);
            assert_eq!(at.height(), at0.height(), "높이는 바뀌지 않는다");
        }
        assert_eq!(content(panel, -154.0).top(), -154.0 + 16.0);
        assert_eq!(PAD, 16.0);
    }

    #[test]
    fn focus_moved_only_when_another_field_took_it() {
        let (a, b) = (egui::Id::unique("a"), egui::Id::unique("b"));
        assert_eq!(focus_moved(None, None), None);
        assert_eq!(focus_moved(Some(a), None), None, "초점을 잃은 것은 옮겨 간 것이 아니다");
        assert_eq!(focus_moved(None, Some(a)), Some(a), "처음 받은 초점");
        assert_eq!(focus_moved(Some(a), Some(a)), None, "그대로면 굴리지 않는다 (바퀴로 굴린 자리를 지킨다)");
        assert_eq!(focus_moved(Some(a), Some(b)), Some(b));
        assert_eq!(focus_moved(Some(b), Some(a)), Some(a));
    }
}
