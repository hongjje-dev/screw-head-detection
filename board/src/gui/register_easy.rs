//! 쉬운 부품 등록 화면을 그린다.
//! 카메라 화면, 등록 버튼, 면의 줄이 있다.

#[path = "register_easy_model.rs"]
pub mod model;

use super::inspect::{layout as cam, view};
use super::records::js::truthy;
use super::records::widgets::{self, InputOpt, Look, button, font, label, mono};
use super::{Action, Frame, Reply, UiState, keys, register, theme};
use crate::store::Py;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use model::{Buttons, Msg};
use std::time::{Duration, Instant};

const BASE_H: f32 = 1064.0;
const BADGE_BG: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 184);
const EDGE: f32 = 3.0;

enum Got {
    Reply { id: u64, body: Py },
    Close,
    FieldEsc,
    Answer(bool),
}

#[derive(Default)]
pub struct Ui {
    pub m: model::Model,
    inbox: Vec<Got>,
    keep: widgets::Keep,
    pub start: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lay {
    pub k: f32,
    pub head: Rect,
    pub title: Rect,
    pub field: Rect,
    pub cam: Rect,
    pub expert: Rect,
    pub close: Rect,
    pub pic: Rect,
    pub panel: Rect,
    pub inner: Rect,
    pub slot: Rect,
    pub big: Rect,
    pub retake: Rect,
    pub delete: Rect,
    pub tiles: [Rect; 6],
}

pub fn layout(area: Rect) -> Lay {
    let g = theme::GAP;
    let k = (area.height() / BASE_H).clamp(0.6, 1.35);
    let head_h = (52.0 * k).max(40.0).min(area.height());
    let head = Rect::from_min_size(area.min, vec2(area.width(), head_h));
    let pad = 14.0 * k;
    let tile_h = (132.0 * k).max(96.0);
    let body_top = (head.bottom() + g).min(area.bottom());
    let panel = Rect::from_min_max(pos2(area.left(), (area.bottom() - (pad + tile_h + pad)).max(body_top)), area.max);
    let pic = Rect::from_min_max(pos2(area.left(), body_top), pos2(area.right(), (panel.top() - g).max(body_top)));
    let inner_w = (area.width() - 2.0 * pad).min(1876.0 * k).max(0.0);
    let inner = Rect::from_min_size(pos2(area.center().x - inner_w / 2.0, panel.top() + pad), vec2(inner_w, tile_h));
    let side_w = (420.0 * k).clamp(300.0, 567.0).min(inner_w / 2.0);
    let slot = Rect::from_min_size(pos2(inner.right() - side_w, inner.top()), vec2(side_w, (20.0 * k).max(16.0)));
    let big = Rect::from_min_max(pos2(slot.left(), slot.bottom() + (6.0 * k).max(4.0)), inner.max);
    let fb_w = (150.0 * k).clamp(110.0, 200.0);
    let fb_h = (tile_h - g) / 2.0;
    let tile_w = ((inner_w - side_w - 24.0 - fb_w - 16.0 - 40.0) / 6.0).clamp(0.0, tile_h * 4.0 / 3.0);
    let tiles = std::array::from_fn(|i| Rect::from_min_size(pos2(inner.left() + i as f32 * (tile_w + g), inner.top()), vec2(tile_w, tile_h)));
    let fb_left = inner.left() + 6.0 * tile_w + 40.0 + 16.0;
    let retake = Rect::from_min_size(pos2(fb_left, inner.top()), vec2(fb_w, fb_h));
    let delete = Rect::from_min_size(pos2(fb_left, inner.top() + fb_h + g), vec2(fb_w, fb_h));
    let bw = (140.0 * k).clamp(110.0, 190.0).min(0.3 * area.width());
    let close = Rect::from_min_max(pos2(head.right() - 8.0 - bw, head.top() + 8.0), pos2(head.right() - 8.0, head.bottom() - 8.0));
    let expert = close.translate(vec2(-(bw + 8.0), 0.0));
    let title = Rect::from_min_size(pos2(head.left() + 14.0, head.top()), vec2(7.6 * title_size(k), head_h));
    let field = Rect::from_min_size(pos2(title.right() + 20.0, head.top() + 6.0), vec2((230.0 * k).clamp(180.0, 310.0), head_h - 12.0));
    let cam_left = field.right() + 20.0;
    let cam = Rect::from_min_max(pos2(cam_left, head.top()), pos2((expert.left() - 12.0).max(cam_left), head.bottom()));
    Lay { k, head, title, field, cam, expert, close, pic, panel, inner, slot, big, retake, delete, tiles }
}

fn title_size(k: f32) -> f32 {
    (20.0 * k).clamp(16.0, 27.0)
}

pub fn is_open(s: &UiState) -> bool {
    s.reg_easy.m.open
}

fn request_id() -> egui::Id {
    egui::Id::unique("register_easy_open_request")
}

pub fn request_open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(request_id(), true));
}

pub fn easy_entry(st: &Py) -> bool {
    st.at("settings").at(crate::settings::REGISTER_SCREEN_KEY).as_str() == Some("easy")
}

pub fn take_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(request_id())).unwrap_or(false)
}

fn apply(u: &mut Ui, msgs: Vec<Msg>, st: &Py, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (m, a) = model::update(std::mem::take(&mut u.m), msg, st);
        u.m = m;
        acts.extend(a);
    }
}

pub fn open(s: &mut UiState, st: &Py) -> Vec<Action> {
    let mut acts = vec![];
    s.reg_easy.inbox.clear();
    apply(&mut s.reg_easy, vec![Msg::Open { code: model::cur_code(st) }], st, &mut acts);
    acts
}

pub fn close_by_key(s: &mut UiState) {
    s.reg_easy.inbox.push(Got::Close);
}

pub fn field_esc(s: &mut UiState) {
    s.reg_easy.inbox.push(Got::FieldEsc);
}

pub fn answer(s: &mut UiState, yes: bool) {
    s.reg_easy.inbox.push(Got::Answer(yes));
}

pub fn on_reply(s: &mut UiState, r: &Reply) -> bool {
    if !model::is_mine(&r.action) {
        return false;
    }
    if let (true, Some(id)) = (s.reg_easy.m.open, model::id_of(&r.action)) {
        s.reg_easy.inbox.push(Got::Reply { id, body: r.body.clone() });
    }
    true
}

pub fn wake(u: &Ui, now: Instant) -> Option<Duration> {
    if !u.inbox.is_empty() { Some(Duration::ZERO) } else { model::wake(&u.m, now) }
}

pub fn keep_key(e: &egui::Event) -> bool {
    !matches!(e, egui::Event::Key { key: egui::Key::Enter | egui::Key::Space, pressed: true, repeat: true, .. })
}

pub fn eat_repeats(ctx: &egui::Context) {
    ctx.input_mut(|i| i.events.retain(keep_key));
}

pub fn on_keys(ctx: &egui::Context, s: &mut UiState, pressed: &[keys::Press], focus: keys::Focus) {
    let popup = egui::Popup::is_any_open(ctx);
    let asking = s.reg_easy.m.ask.is_some();
    let (mut eaten, mut tabbed, mut ask_to) = (vec![], false, None);
    for p in pressed {
        if p.key == keys::Key::F11 {
            let now = Instant::now();
            let held = keys::f11_held(p.repeat, s.last_f11.map(|t| now.saturating_duration_since(t)));
            s.last_f11 = Some(now);
            if !held {
                s.window_flips += 1;
            }
        } else if asking {
            let w = keys::Where { ask: true, ask_on: focus.ask, tabbed, ..Default::default() };
            if keys::swallow(&w, p.key, p.combo) {
                eaten.push(p.key);
            }
            if let keys::To::Ask(yes) = keys::route(&w, p.key, p.repeat, p.combo) {
                answer(s, yes);
            }
            if p.key == keys::Key::Tab
                && !p.combo
                && let (Some(yes), Some((ok, cancel))) = (keys::ask_wrap(w.ask_on), widgets::confirm_buttons(ctx))
            {
                ask_to = Some(if yes { ok } else { cancel });
            }
        } else if p.key == keys::Key::Escape {
            match model::esc_to(focus.typing, popup, p.repeat, p.combo) {
                model::EscTo::Field => field_esc(s),
                model::EscTo::Close => close_by_key(s),
                model::EscTo::Nothing => {}
            }
        }
        tabbed |= p.key == keys::Key::Tab;
    }
    keys::eat(ctx, &eaten);
    eat_repeats(ctx);
    if let Some(to) = keys::focus_fix(pressed, popup) {
        let direction = match to {
            keys::Move::Stay => egui::FocusDirection::None,
            keys::Move::Next => egui::FocusDirection::Next,
            keys::Move::Previous => egui::FocusDirection::Previous,
        };
        ctx.memory_mut(|m| m.move_focus(direction));
    }
    if let Some(id) = ask_to {
        ctx.memory_mut(|m| {
            m.move_focus(egui::FocusDirection::None);
            m.request_focus(id);
        });
    }
}

fn closed(s: &mut UiState, f: &mut Frame) {
    s.reg_easy.inbox.clear();
    for p in s.reg_easy.keep.sweep() {
        f.tex.forget(&p);
    }
}

pub fn show(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let (st, now) = (f.st, f.now);
    let ctx = ui.ctx().clone();
    let mut acts = vec![];
    let (cam_ok, cam_text) = view::camera_label(st, f.backend.cam_name().as_deref());
    let mut first: Vec<Msg> = std::mem::take(&mut s.reg_easy.inbox)
        .into_iter()
        .map(|g| match g {
            Got::Reply { id, body } => Msg::Reply { id, body, now },
            Got::Close => Msg::Close(now),
            Got::FieldEsc => Msg::CodeEsc,
            Got::Answer(yes) => Msg::Confirm(yes, now),
        })
        .collect();
    if s.reg_easy.m.under && !s.register {
        first.push(Msg::ExpertClosed);
    }
    first.push(Msg::Tick { now, cam_ok });
    if view::holding(st) && !s.inspect.capturing {
        first.push(Msg::Held(now));
    }
    apply(&mut s.reg_easy, first, st, &mut acts);
    if !s.reg_easy.m.open {
        closed(s, f);
        return acts;
    }
    let l = layout(ui.available_rect_before_wrap());
    let b = model::buttons(&s.reg_easy.m, truthy(st.at("can_control")), now);
    let mut out = vec![];
    ui.painter().rect_filled(l.head, 0.0, theme::PANEL);
    ui.painter().rect_filled(l.panel, 0.0, theme::PANEL);
    code_field(ui, &l, &mut s.reg_easy, &b, &mut out);
    picture(ui, &l, &mut s.reg_easy, f, now, &mut out);
    tiles(ui, &l, &mut s.reg_easy, f, &b, now, &mut out);
    reason(ui, &l, &s.reg_easy.m);
    let mut big = Look::default().size((26.0 * l.k).max(18.0)).on(b.save).enabled(b.save);
    big.font = theme::bold(big.font.size);
    if button(ui, l.big, model::SAVE_TEXT, &big).clicked() {
        out.push(Msg::Save { now, ok: false });
    }
    let small = Look::default().size((16.0 * l.k).max(14.0));
    let red = |on: bool| if on { small.clone().on(true).on_fill(theme::ERROR) } else { small.clone() };
    if button(ui, l.retake, model::RETAKE_TEXT, &small.clone().on(b.retake_lit).enabled(b.retake)).clicked() {
        out.push(Msg::Retake(now));
    }
    if button(ui, l.delete, model::DELETE_TEXT, &red(b.delete_red).enabled(b.delete)).clicked() {
        out.push(Msg::Delete { now, ok: false });
    }
    if button(ui, l.expert, model::EXPERT_TEXT, &small.clone().enabled(b.expert)).clicked() {
        out.push(Msg::Expert(now));
    }
    if button(ui, l.close, model::CLOSE_TEXT, &red(b.close_red).enabled(b.close)).clicked() {
        out.push(Msg::Close(now));
    }
    header(ui, &l, cam_ok, &cam_text);
    if let Some((q, _)) = s.reg_easy.m.ask.clone()
        && let Some(yes) = widgets::confirm(&ctx, "register_easy_confirm", &q)
    {
        out.push(Msg::Confirm(yes, now));
    }
    apply(&mut s.reg_easy, out, st, &mut acts);
    if s.reg_easy.m.under && !s.register {
        let (code, known) = (s.reg_easy.m.code.clone(), s.reg_easy.m.kind == model::Kind::Known);
        register::open_on(s, &code, known);
    }
    for p in s.reg_easy.keep.sweep() {
        f.tex.forget(&p);
    }
    if !s.reg_easy.m.open {
        closed(s, f);
    }
    acts
}

fn header(ui: &egui::Ui, l: &Lay, cam_ok: bool, cam_text: &str) {
    label(ui, l.title, model::TITLE, theme::bold(title_size(l.k)), theme::FG, Align2::LEFT_CENTER);
    if l.cam.width() > 40.0 {
        ui.painter().circle_filled(pos2(l.cam.left() + 6.0, l.cam.center().y), 6.0, if cam_ok { theme::NORMAL } else { theme::ERROR });
        label(ui, Rect::from_min_max(pos2(l.cam.left() + 20.0, l.cam.top()), l.cam.max), cam_text, font((15.0 * l.k).clamp(13.0, 20.0)), theme::FG, Align2::LEFT_CENTER);
    }
}

fn code_field(ui: &mut egui::Ui, l: &Lay, u: &mut Ui, b: &Buttons, out: &mut Vec<Msg>) {
    let mut text = u.m.field.clone();
    let opt = InputOpt { enabled: b.field, font: mono((18.0 * l.k).clamp(16.0, 24.0)), hint: model::CODE_HINT.into(), max: 12, ..Default::default() };
    let rsp = widgets::input(ui, "register_easy_code", l.field, &mut text, opt);
    if std::mem::take(&mut u.m.focus_code) {
        rsp.request_focus();
    }
    let has = rsp.has_focus();
    if has && !u.m.field_focus {
        out.push(Msg::CodeFocus(true));
    }
    if text != u.m.field {
        out.push(Msg::CodeTyped(text));
    }
    if u.m.field_focus && !has {
        out.push(Msg::CodeDone);
    }
    if u.m.code.is_empty() && u.m.field.is_empty() {
        ui.painter().rect_stroke(l.field, 0.0, Stroke::new(2.0, theme::FG), StrokeKind::Inside);
    }
}

fn picture(ui: &mut egui::Ui, l: &Lay, u: &mut Ui, f: &mut Frame, now: Instant, out: &mut Vec<Msg>) {
    let r = l.pic;
    let ctx = ui.ctx().clone();
    let rsp = ui.interact(r, egui::Id::unique("register_easy_pic"), Sense::CLICK);
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, Color32::BLACK);
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let still = model::still(&u.m);
    let print = still.as_ref().and_then(|(url, size)| {
        let [w, h] = size.unwrap_or([4.0, 3.0]);
        let fr = widgets::contain(r.shrink(12.0 * l.k), w as f32, h as f32);
        if url.is_empty() {
            return Some((fr, None));
        }
        u.keep.mark(url);
        let tex = f.tex.get(&ctx, f.backend, url);
        (tex.is_some() || matches!(u.m.sel, model::Sel::Still { src: model::Src::Saved, .. })).then_some((fr, tex))
    });
    let at = match print {
        Some((fr, tex)) => {
            if let Some(t) = tex {
                p.image(t.id(), fr, full, Color32::WHITE);
            }
            p.rect_stroke(fr, 0.0, Stroke::new(2.0, theme::FG), StrokeKind::Outside);
            still.as_ref().is_some_and(|(_, size)| size.is_some()).then_some(fr)
        }
        None => {
            let (v, tex) = f.tex.camera(&ctx, f.backend);
            let shown = match (v.img.clone(), tex) {
                (Some(img), Some(tex)) if !view::no_picture(f.st) => cam::fit_contain(img.w as f32, img.h as f32, r).map(|(ir, _)| (ir, tex)),
                _ => None,
            };
            match shown {
                Some((ir, tex)) => {
                    p.image(tex.id(), ir, full, Color32::WHITE);
                    crate::gui::textures::drawn_hook(&p, ir, v.mark.as_ref());
                    Some(ir)
                }
                None => {
                    p.text(r.center(), Align2::CENTER_CENTER, view::NO_PICTURE, font(20.0), theme::MUTED);
                    None
                }
            }
        }
    };
    let Some(ir) = at else { return };
    for c in model::shown(&u.m) {
        let center = pos2(ir.left() + c[0] as f32 * ir.width(), ir.top() + c[1] as f32 * ir.height());
        let rad = c[2] as f32 * ir.width();
        p.circle_stroke(center, rad, Stroke::new(5.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140)));
        p.circle_stroke(center, rad, Stroke::new(2.0, Color32::WHITE));
    }
    if rsp.clicked()
        && let Some(v) = rsp.interact_pointer_pos().and_then(|q| widgets::pos_in(ir, q))
    {
        out.push(Msg::PicPress { fx: v.x as f64, fy: v.y as f64, near: register::model::REG_TOUCH / ir.width() as f64, now });
    }
}

fn tiles(ui: &mut egui::Ui, l: &Lay, u: &mut Ui, f: &mut Frame, b: &Buttons, now: Instant, out: &mut Vec<Msg>) {
    let ctx = ui.ctx().clone();
    for t in model::tiles(&u.m) {
        let r = l.tiles[t.k - 1];
        if r.width() < 1.0 {
            continue;
        }
        let rsp = ui.interact(r, egui::Id::unique(("register_easy_tile", t.k)), if b.tiles { Sense::CLICK } else { Sense::hover() });
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, Color32::BLACK);
        if !t.url.is_empty() {
            u.keep.mark(&t.url);
            if let Some(tex) = f.tex.get(&ctx, f.backend, &t.url) {
                let [iw, ih] = tex.resolution();
                let tint = if t.dim { Color32::from_gray(89) } else { Color32::WHITE };
                p.image(tex.id(), r, cam::cover_uv(iw as f32, ih as f32, r.width(), r.height()), tint);
            }
        }
        let bs = (13.0 * l.k).max(11.0);
        let name = format!("{}면", t.k);
        let nw = widgets::galley(ui, &name, font(bs), theme::FG, r.width()).size().x;
        let inn = r.shrink(EDGE);
        let br = Rect::from_min_size(inn.min, vec2((nw + 10.0).min(inn.width()), bs + 6.0));
        p.rect_filled(br, 0.0, BADGE_BG);
        label(ui, br, &name, font(bs), theme::FG, Align2::CENTER_CENTER);
        if !t.count.is_empty() {
            let cs = (24.0 * l.k).max(16.0);
            let cw = widgets::galley(ui, &t.count, theme::bold(cs), theme::FG, r.width()).size().x;
            let cr = Rect::from_min_max(pos2((inn.right() - cw - 14.0).max(inn.left()), inn.bottom() - cs - 8.0), inn.max);
            p.rect_filled(cr, 0.0, BADGE_BG);
            label(ui, cr, &t.count, theme::bold(cs), theme::FG, Align2::CENTER_CENTER);
        }
        let edge = if t.red {
            Stroke::new(EDGE, theme::ERROR)
        } else if t.edged {
            Stroke::new(EDGE, theme::FG)
        } else if t.empty {
            Stroke::new(1.0, theme::DIM)
        } else {
            Stroke::NONE
        };
        p.rect_stroke(r, 0.0, edge, StrokeKind::Inside);
        if rsp.clicked() {
            out.push(Msg::Tile(t.k, now));
        }
    }
}

pub fn reason_size(k: f32) -> f32 {
    (15.0 * k).max(13.0)
}

pub fn reason_job(why: &str, size: f32, width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple(why.to_string(), font(size), theme::ERROR, width.max(1.0));
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    job
}

pub fn reason_rect(l: &Lay, text_h: f32) -> Rect {
    let h = (text_h + 16.0 * l.k.max(0.75)).min(l.pic.height());
    Rect::from_min_max(pos2(l.pic.left(), l.pic.bottom() - h), l.pic.max)
}

fn reason(ui: &egui::Ui, l: &Lay, m: &model::Model) {
    let why = model::reason(m);
    if why.is_empty() || l.pic.width() < 40.0 {
        return;
    }
    let g = ui.painter().layout_job(reason_job(why, reason_size(l.k), l.pic.width() - 28.0));
    let band = reason_rect(l, g.size().y);
    let p = ui.painter_at(l.pic);
    p.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 215));
    p.galley(pos2(band.center().x, band.center().y - g.size().y / 2.0), g, theme::ERROR);
}

#[cfg(test)]
#[path = "register_easy_tests.rs"]
mod tests;
