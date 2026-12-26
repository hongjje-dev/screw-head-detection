//! 여러 화면이 같이 쓰는 부분.
//! 버튼, 고르기, 글 입력, 막대, 확인 창.

use crate::draw::Shape;
use crate::gui::keys::BarKey;
use crate::gui::theme;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn galley(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

pub fn galley_wrap(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<egui::Galley> {
    ui.painter().layout(text.to_string(), font, color, max_w.max(1.0))
}

pub fn label(ui: &Ui, rect: Rect, text: &str, font: FontId, color: Color32, align: Align2) {
    let g = galley(ui, text, font, color, rect.width());
    let pos = align.align_size_within_rect(g.size(), rect).min;
    ui.painter().with_clip_rect(rect.expand(1.0)).galley(pos, g, color);
}

#[derive(Clone, Debug)]
pub struct Look {
    pub on: bool,
    pub enabled: bool,
    pub left: Option<Color32>,
    pub font: FontId,
    pub on_fill: Color32,
    pub fg: Color32,
    pub bold_on: bool,
    pub tab: bool,
    pub ring: bool,
}

impl Default for Look {
    fn default() -> Look {
        Look { on: false, enabled: true, left: None, font: font(16.0), on_fill: theme::INV_BG, fg: theme::FG, bold_on: true, tab: true, ring: true }
    }
}

impl Look {
    pub fn size(mut self, s: f32) -> Look {
        self.font = font(s);
        self
    }
    pub fn on(mut self, on: bool) -> Look {
        self.on = on;
        self
    }
    pub fn enabled(mut self, e: bool) -> Look {
        self.enabled = e;
        self
    }
    pub fn left(mut self, c: Option<Color32>) -> Look {
        self.left = c;
        self
    }
    pub fn fg(mut self, c: Color32) -> Look {
        self.fg = c;
        self
    }
    pub fn on_fill(mut self, c: Color32) -> Look {
        self.on_fill = c;
        self
    }
    pub fn no_tab(mut self) -> Look {
        self.tab = false;
        self
    }
    pub fn own_ring(mut self) -> Look {
        self.ring = false;
        self
    }
}

pub fn button_sense(enabled: bool, tab: bool) -> Sense {
    match (enabled, tab) {
        (false, _) => Sense::hover(),
        (true, true) => Sense::click(),
        (true, false) => Sense::CLICK,
    }
}

pub const OUTLINE_W: f32 = 2.0;
pub const OUTLINE_IN: f32 = -2.0;
pub const OUTLINE_OUT: f32 = 2.0;

pub fn outline_rect(rect: Rect, offset: f32) -> Rect {
    let most_in = -rect.width().min(rect.height()).max(0.0) / 2.0;
    rect.expand((offset + OUTLINE_W).max(most_in))
}

pub fn outline_outside(offset: f32) -> bool {
    offset + OUTLINE_W > 0.0
}

fn outline_slot() -> egui::Id {
    egui::Id::unique("outline_offset")
}

pub fn set_outline_offset(ctx: &egui::Context, offset: f32) {
    ctx.data_mut(|d| d.insert_temp(outline_slot(), offset));
}

pub fn outline(ui: &Ui, focused: bool, rect: Rect) {
    if !focused {
        return;
    }
    let offset = ui.ctx().data(|d| d.get_temp::<f32>(outline_slot())).unwrap_or(OUTLINE_IN);
    let at = outline_rect(rect, offset);
    let stroke = Stroke::new(OUTLINE_W, theme::FG);
    if outline_outside(offset) {
        let over = match ui.layer_id().order {
            egui::Order::Background => egui::Order::Middle,
            egui::Order::Middle => egui::Order::Foreground,
            _ => egui::Order::Tooltip,
        };
        let p = ui.ctx().layer_painter(egui::LayerId::new(over, egui::Id::unique("focus_outline")));
        p.with_clip_rect(ui.clip_rect().expand(offset + OUTLINE_W)).rect_stroke(at, 0.0, stroke, StrokeKind::Inside);
    } else {
        ui.painter().rect_stroke(at, 0.0, stroke, StrokeKind::Inside);
    }
}

pub fn check_click(clicked: bool, focused: bool, enter: bool, space: bool) -> bool {
    clicked && !(focused && enter && !space)
}

pub fn check_clicked(ui: &Ui, r: &egui::Response) -> bool {
    let (enter, space) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Space)));
    check_click(r.clicked(), r.has_focus(), enter, space)
}

pub fn number_text(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E')).collect()
}

pub fn number_event(e: egui::Event) -> Option<egui::Event> {
    let keep = |s: String| Some(number_text(&s)).filter(|t| !t.is_empty());
    match e {
        egui::Event::Text(s) => keep(s).map(egui::Event::Text),
        egui::Event::Paste(s) => keep(s).map(egui::Event::Paste),
        egui::Event::Ime(egui::ImeEvent::Commit(s)) => keep(s).map(|t| egui::Event::Ime(egui::ImeEvent::Commit(t))),
        egui::Event::Ime(egui::ImeEvent::Preedit { .. }) => None,
        other => Some(other),
    }
}

pub fn ends_selection(e: &egui::Event) -> bool {
    use egui::Key::{A, ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Backspace, Delete, End, Home};
    match e {
        egui::Event::Cut => true,
        egui::Event::Key { key, pressed: true, modifiers, .. } => {
            matches!(key, Backspace | Delete | ArrowLeft | ArrowRight | ArrowUp | ArrowDown | Home | End) || ((modifiers.ctrl || modifiers.command || modifiers.mac_cmd) && *key != A)
        }
        _ => false,
    }
}

pub fn number_events(events: Vec<egui::Event>, selected: bool) -> Vec<egui::Event> {
    let mut selected = selected;
    events
        .into_iter()
        .filter_map(|e| {
            let typed = matches!(e, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Ime(egui::ImeEvent::Commit(_)));
            let erase = typed && selected;
            selected &= !typed && !ends_selection(&e);
            number_event(e).or_else(|| erase.then(|| egui::Event::Key { key: egui::Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }))
        })
        .collect()
}

pub fn button(ui: &mut Ui, rect: Rect, text: &str, look: &Look) -> egui::Response {
    button_with(ui, rect, look, |ui, inner, color| {
        let f = if look.on && look.bold_on { theme::bold(look.font.size) } else { look.font.clone() };
        label(ui, inner, text, f, color, Align2::CENTER_CENTER);
    })
}

pub fn button_with(ui: &mut Ui, rect: Rect, look: &Look, draw: impl FnOnce(&mut Ui, Rect, Color32)) -> egui::Response {
    let r = ui.allocate_rect(rect, button_sense(look.enabled, look.tab));
    let hover = look.enabled && r.hovered();
    let (fill, color) = match (look.on, look.enabled) {
        (true, true) => (if hover && look.on_fill == theme::INV_BG { Color32::WHITE } else { look.on_fill }, theme::INV_FG),
        (true, false) => (if look.on_fill == theme::INV_BG { theme::HOVER } else { look.on_fill.gamma_multiply(0.6) }, if look.on_fill == theme::INV_BG { theme::FG } else { theme::INV_FG }),
        (false, true) => (if hover { theme::HOVER } else { theme::PANEL2 }, look.fg),
        (false, false) => (theme::PANEL2, theme::DIM),
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    let mut inner = rect;
    if let Some(c) = look.left {
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(6.0, rect.height())), 0.0, c);
        inner.min.x += 6.0;
    }
    draw(ui, inner, color);
    if r.clicked() {
        r.surrender_focus();
    }
    outline(ui, look.ring && ui.memory(|m| m.has_focus(r.id)), rect);
    r
}

pub fn option_color(selected: bool) -> Color32 {
    if selected { theme::INV_FG } else { theme::FG }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnChange {
    Stay,
    Blur,
}

#[allow(clippy::too_many_arguments)]
pub fn select(ui: &mut Ui, id: &str, rect: Rect, opts: &[(String, String)], at: usize, enabled: bool, size: f32, after: OnChange) -> Option<usize> {
    select_id(ui, id, rect, opts, at, enabled, size, after).0
}

#[allow(clippy::too_many_arguments)]
pub fn select_id(ui: &mut Ui, id: &str, rect: Rect, opts: &[(String, String)], at: usize, enabled: bool, size: f32, after: OnChange) -> (Option<usize>, Option<egui::Id>) {
    let mut chosen = None;
    let mut button = None;
    let shown = opts.get(at).map(|o| o.1.as_str()).unwrap_or("");
    ui.painter().rect_filled(rect, 0.0, theme::PANEL2);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            let st = ui.style_mut();
            st.spacing.interact_size.y = rect.height();
            st.spacing.button_padding = vec2(8.0, (rect.height() - size * 1.2).max(0.0) / 2.0);
            for w in [&mut st.visuals.widgets.inactive, &mut st.visuals.widgets.hovered, &mut st.visuals.widgets.active, &mut st.visuals.widgets.open] {
                w.weak_bg_fill = theme::PANEL2;
                w.bg_fill = theme::PANEL2;
                w.bg_stroke = Stroke::NONE;
                w.fg_stroke = Stroke::new(1.0, if enabled { theme::FG } else { theme::DIM });
            }
            st.visuals.widgets.hovered.weak_bg_fill = theme::HOVER;
            let color = if enabled { theme::FG } else { theme::DIM };
            let mut at_row = None;
            let mouse = ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released());
            let mut picked_by_key = false;
            let shown_box = egui::ComboBox::from_id_salt(id)
                .width(rect.width() - 16.0)
                .height(600.0)
                .selected_text(egui::RichText::new(shown).font(font(size)).color(color))
                .show_ui(ui, |ui| {
                    let mut rows = Vec::with_capacity(opts.len());
                    for (i, (_, t)) in opts.iter().enumerate() {
                        let row = ui.selectable_label(i == at, egui::RichText::new(t).font(font(size)).color(option_color(i == at)));
                        if i == at {
                            at_row = Some(row.id);
                        }
                        if row.clicked() {
                            if i != at {
                                chosen = Some(i);
                            }
                            row.surrender_focus();
                            ui.close();
                            picked_by_key = !mouse;
                        }
                        rows.push(row);
                    }
                    let (up, down) = ui.input(|i| (i.num_presses(egui::Key::ArrowUp), i.num_presses(egui::Key::ArrowDown)));
                    let on = rows.iter().position(|r| r.has_focus());
                    if let Some(to) = select_step(on, at, rows.len(), up, down).and_then(|i| rows.get(i)) {
                        to.request_focus();
                        to.scroll_to_me(None);
                    }
                });
            let slot = shown_box.response.id.with("was_open");
            let open = shown_box.inner.is_some();
            let pass = ui.ctx().cumulative_pass_nr();
            let blur = select_blurs(picked_by_key, chosen.is_some(), after);
            let (was, now) = ui.data_mut(|d| {
                let was = d.get_temp::<SelectWas>(slot).unwrap_or_default();
                let now = was.next(open, mouse, pass).blurred(blur);
                d.insert_temp(slot, now);
                (was, now)
            });
            match select_focus(was, now, picked_by_key) {
                SelectFocus::Row => {
                    if let Some(row) = at_row {
                        ui.memory_mut(|m| m.request_focus(row));
                    }
                }
                SelectFocus::Button => ui.memory_mut(|m| m.request_focus(shown_box.response.id)),
                SelectFocus::Keep => {}
            }
            button = Some(shown_box.response.id);
        });
    });
    underline(ui, rect);
    outline(ui, button.is_some_and(|b| ui.memory(|m| m.has_focus(b))), rect);
    (chosen, button)
}

pub fn select_opened(was: bool, open: bool) -> bool {
    open && !was
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectWas {
    pub open: bool,
    pub mouse: bool,
    pub pass: u64,
    pub blur: bool,
}

impl SelectWas {
    pub fn open_before(self, pass: u64) -> bool {
        self.open && self.pass + 1 >= pass
    }

    pub fn next(self, open: bool, mouse: bool, pass: u64) -> SelectWas {
        SelectWas { open, mouse: mouse && self.open_before(pass), pass, blur: false }
    }

    pub fn blurred(self, blur: bool) -> SelectWas {
        SelectWas { blur, ..self }
    }
}

pub fn select_blurs(picked_by_key: bool, changed: bool, after: OnChange) -> bool {
    picked_by_key && changed && after == OnChange::Blur
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectFocus {
    Keep,
    Row,
    Button,
}

pub fn select_focus(was: SelectWas, now: SelectWas, picked_by_key: bool) -> SelectFocus {
    let was_open = was.open_before(now.pass);
    if now.blur {
        SelectFocus::Keep
    } else if picked_by_key {
        SelectFocus::Button
    } else if select_opened(was_open, now.open) {
        SelectFocus::Row
    } else if was_open && !now.open && !was.mouse && !now.mouse && !was.blur {
        SelectFocus::Button
    } else {
        SelectFocus::Keep
    }
}

pub fn select_step(on: Option<usize>, at: usize, len: usize, up: usize, down: usize) -> Option<usize> {
    if len == 0 || up + down == 0 {
        return None;
    }
    let from = on.unwrap_or(at).min(len - 1);
    Some((from + down).saturating_sub(up).min(len - 1))
}

pub fn underline(ui: &Ui, rect: Rect) {
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::DIM));
}

pub fn input(ui: &mut Ui, id: &str, rect: Rect, text: &mut String, opt: InputOpt) -> egui::Response {
    ui.painter().rect_filled(rect, 0.0, theme::PANEL2);
    if text.is_empty() && !opt.hint.is_empty() {
        let g = galley(ui, &opt.hint, opt.font.clone(), theme::HINT, rect.width() - 16.0);
        ui.painter().galley(hint_pos(rect, g.size(), opt.align), g, theme::HINT);
    }
    let color = if opt.enabled { theme::FG } else { theme::DIM };
    if opt.number && ui.memory(|m| m.has_focus(egui::Id::unique(id))) {
        let selected = egui::TextEdit::load_state(ui.ctx(), egui::Id::unique(id)).and_then(|s| s.cursor.char_range()).is_some_and(|r| !r.is_empty());
        ui.input_mut(|i| i.events = number_events(std::mem::take(&mut i.events), selected));
    }
    let r = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.add_enabled_ui(opt.enabled, |ui| {
                let te = egui::TextEdit::singleline(text)
                    .id(egui::Id::unique(id))
                    .font(opt.font.clone())
                    .text_color(color)
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, ((rect.height() - opt.font.size * 1.25) / 2.0).max(0.0) as i8)))
                    .desired_width(rect.width() - 16.0)
                    .align(egui::Align2([opt.align, egui::Align::Center]))
                    .char_limit(opt.max);
                ui.add_sized(rect.size(), te)
            })
            .inner
        })
        .inner;
    underline(ui, rect);
    outline(ui, r.has_focus(), rect);
    r
}

pub fn hint_pos(rect: Rect, size: egui::Vec2, align: egui::Align) -> egui::Pos2 {
    let x = match align {
        egui::Align::Min => rect.left() + 8.0,
        egui::Align::Center => rect.center().x - size.x / 2.0,
        egui::Align::Max => rect.right() - 8.0 - size.x,
    };
    pos2(x, rect.center().y - size.y / 2.0)
}

#[derive(Clone, Debug)]
pub struct InputOpt {
    pub enabled: bool,
    pub font: FontId,
    pub hint: String,
    pub align: egui::Align,
    pub max: usize,
    pub number: bool,
}

impl Default for InputOpt {
    fn default() -> InputOpt {
        InputOpt { enabled: true, font: font(16.0), hint: String::new(), align: egui::Align::Min, max: usize::MAX, number: false }
    }
}

pub fn checkbox(ui: &mut Ui, rect: Rect, checked: bool, text: &str, enabled: bool, size: f32) -> bool {
    let r = ui.allocate_rect(rect, if enabled { Sense::click() } else { Sense::hover() });
    let b = Rect::from_min_size(pos2(rect.left(), rect.center().y - 9.0), vec2(18.0, 18.0));
    let accent = if enabled { theme::INV_BG } else { Color32::from_gray(150) };
    if checked {
        ui.painter().rect_filled(b, 2.0, accent);
        let pts = [pos2(b.left() + 4.0, b.center().y), pos2(b.left() + 7.5, b.bottom() - 4.5), pos2(b.right() - 3.5, b.top() + 4.5)];
        ui.painter().line(pts.to_vec(), Stroke::new(2.2, theme::INV_FG));
    } else {
        ui.painter().rect_stroke(b, 2.0, Stroke::new(1.0, if enabled { theme::MUTED } else { theme::DIM }), StrokeKind::Inside);
    }
    let t = Rect::from_min_max(pos2(b.right() + 10.0, rect.top()), rect.max);
    label(ui, t, text, font(size), if enabled { theme::FG } else { theme::MUTED }, Align2::LEFT_CENTER);
    let clicked = check_clicked(ui, &r);
    if clicked {
        r.surrender_focus();
    }
    outline(ui, ui.memory(|m| m.has_focus(r.id)), b);
    enabled && clicked
}

#[allow(clippy::too_many_arguments)]
pub fn slider(ui: &mut Ui, id: &str, rect: Rect, value: f64, min: f64, max: f64, step: f64, enabled: bool, keys: &[BarKey]) -> (f64, bool) {
    let wid = egui::Id::unique(id);
    let r = ui.interact(rect, wid, if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let track = Rect::from_min_max(pos2(rect.left() + 2.0, rect.center().y - 2.0), pos2(rect.right() - 2.0, rect.center().y + 2.0));
    let frac = |v: f64| (((v - min) / (max - min)).clamp(0.0, 1.0)) as f32;
    let mut v = value;
    let focused = enabled && r.has_focus();
    let by_key = focused && ui.input(|i| i.key_pressed(egui::Key::Space) || i.key_pressed(egui::Key::Enter));
    let clicked = r.clicked() && !by_key;
    if enabled && (r.dragged() || clicked) {
        if let Some(p) = r.interact_pointer_pos() {
            let t = knob_t(track.left(), track.width(), p.x, KNOB) as f64;
            v = snap(min + t * (max - min), min, max, step);
        }
    }
    let mut keyed = false;
    if focused {
        ui.memory_mut(|m| m.set_focus_lock_filter(wid, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        let before = v;
        v = keys.iter().fold(v, |v, k| key_step(v, min, max, step, *k));
        keyed = range_changed(before, v, step);
    }
    let x = knob_x(track.left(), track.width(), frac(v), KNOB);
    let fg = if enabled { theme::FG } else { theme::FG.gamma_multiply(0.5) };
    ui.painter().rect_filled(track, 2.0, if enabled { Color32::from_gray(0x55) } else { Color32::from_gray(0x55).gamma_multiply(0.5) });
    ui.painter().rect_filled(Rect::from_min_max(track.min, pos2(x, track.max.y)), 2.0, fg);
    ui.painter().circle_filled(pos2(x, rect.center().y), KNOB / 2.0, fg);
    let released = enabled && (r.drag_stopped() || (clicked && !r.dragged()));
    if released {
        r.surrender_focus();
    }
    outline(ui, enabled && ui.memory(|m| m.has_focus(wid)), rect);
    (v, released || keyed)
}

pub const KNOB: f32 = 16.0;

pub fn knob_x(left: f32, width: f32, t: f32, knob: f32) -> f32 {
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
    let knob = knob.max(0.0).min(width.max(0.0));
    left + knob / 2.0 + (width.max(0.0) - knob) * t
}

pub fn knob_t(left: f32, width: f32, x: f32, knob: f32) -> f32 {
    let run = width - knob.max(0.0);
    let t = (x - left - knob.max(0.0) / 2.0) / run;
    if run > 0.0 && t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 }
}

pub fn range_changed(a: f64, b: f64, step: f64) -> bool {
    let tol = if step.is_finite() && step > 0.0 { step * 1e-6 } else { 0.0 };
    !((a - b).abs() <= tol)
}

pub fn key_step(value: f64, min: f64, max: f64, step: f64, key: BarKey) -> f64 {
    if !(step.is_finite() && step > 0.0 && min.is_finite() && max.is_finite() && min <= max) {
        return value;
    }
    let v = if value.is_finite() { value } else { min };
    let page = (((max - min) / 10.0) / step).round().max(1.0) * step;
    let to = match key {
        BarKey::Less => v - step,
        BarKey::More => v + step,
        BarKey::PageLess => v - page,
        BarKey::PageMore => v + page,
        BarKey::Min => min,
        BarKey::Max => max,
    };
    snap(to, min, max, step)
}

pub fn snap(v: f64, min: f64, max: f64, step: f64) -> f64 {
    if !v.is_finite() || step <= 0.0 {
        return min;
    }
    let n = ((v - min) / step).round();
    (min + n * step).clamp(min, max)
}

pub fn heading(ui: &Ui, rect: Rect, text: &str) {
    label(ui, Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 7.0)), text, font(13.0), theme::MUTED, Align2::LEFT_CENTER);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::LINE));
}

pub fn contain(rect: Rect, w: f32, h: f32) -> Rect {
    if w <= 0.0 || h <= 0.0 {
        return rect;
    }
    let s = (rect.width() / w).min(rect.height() / h);
    Rect::from_center_size(rect.center(), vec2(w * s, h * s))
}

pub fn bgr(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[2], c[1], c[0])
}

pub fn paint_shapes(ui: &Ui, at: Rect, w: f32, shapes: &[Shape]) {
    let s = if w > 0.0 { at.width() / w } else { 1.0 };
    let p = ui.painter().with_clip_rect(at);
    let pt = |x: f64, y: f64| pos2(at.left() + x as f32 * s, at.top() + y as f32 * s);
    for sh in shapes {
        match sh {
            Shape::Circle { center, radius, color, thickness } => {
                p.circle_stroke(pt(center[0] as f64, center[1] as f64), *radius as f32 * s, Stroke::new((*thickness as f32 * s).max(1.0), bgr(*color)));
            }
            Shape::Line { a, b, color, thickness, .. } => {
                p.line_segment([pt(a[0] as f64, a[1] as f64), pt(b[0] as f64, b[1] as f64)], Stroke::new((*thickness as f32 * s).max(1.0), bgr(*color)));
            }
            Shape::Rect { x0, y0, x1, y1, fill } => {
                p.rect_filled(Rect::from_min_max(pt(*x0, *y0), pt(*x1 + 1.0, *y1 + 1.0)), 0.0, bgr(*fill));
            }
            Shape::Text { x, y, text, size, color } => {
                p.text(pt(*x, *y), Align2::LEFT_TOP, text, theme::bold(*size as f32 * s), bgr(*color));
            }
            Shape::Hershey { org, text, scale, color, .. } => {
                p.text(pt(org[0] as f64, org[1] as f64), Align2::LEFT_BOTTOM, text, font((*scale * 30.0) as f32 * s), bgr(*color));
            }
        }
    }
}

pub fn modal(ui: &Ui) {
    let layer = ui.layer_id();
    ui.memory_mut(|m| m.set_modal_layer(layer));
    let ctx = ui.ctx();
    if let Some(id) = ctx.memory(|m| m.focused()) {
        let under = ctx.read_response(id).is_some_and(|r| !ctx.memory(|m| m.is_above_modal_layer(r.layer_id)));
        if under {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
    }
}

fn confirm_slot() -> egui::Id {
    egui::Id::unique("confirm_buttons")
}

pub fn confirm_buttons(ctx: &egui::Context) -> Option<(egui::Id, egui::Id)> {
    ctx.data(|d| d.get_temp(confirm_slot()))
}

pub fn focus_ring(rect: Rect, light: bool) -> (Rect, Stroke) {
    if light { (rect.shrink(3.0), Stroke::new(2.0, theme::INV_FG)) } else { (rect, Stroke::new(2.0, theme::FG)) }
}

pub fn confirm(ctx: &egui::Context, id: &str, text: &str) -> Option<bool> {
    confirm_with(ctx, id, text, "확인", Some("취소"))
}

pub fn confirm_with(ctx: &egui::Context, id: &str, text: &str, yes_text: &str, no_text: Option<&str>) -> Option<bool> {
    let screen = ctx.content_rect();
    let mut out = None;
    egui::Area::new(egui::Id::unique(id)).order(egui::Order::Tooltip).fixed_pos(screen.min).show(ctx, |ui| {
        modal(ui);
        ui.allocate_rect(screen, Sense::CLICK);
        ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
        let yw0 = (ui.painter().layout_no_wrap(yes_text.to_string(), font(14.0), theme::FG).size().x + 32.0).max(114.0);
        let w = if text.is_empty() { 20.0 + yw0 + no_text.map_or(0.0, |_| 2.0 + 114.0) + 20.0 } else { 480.0 };
        let g = (!text.is_empty()).then(|| galley_wrap(ui, text, font(15.0), theme::FG, w - 40.0));
        let h = g.as_ref().map_or(0.0, |g| g.size().y + 20.0) + 20.0 + 40.0 + 20.0;
        let b = Rect::from_center_size(screen.center(), vec2(w, h));
        ui.painter().rect_filled(b, 0.0, theme::PANEL);
        ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
        if let Some(g) = g {
            ui.painter().galley(b.min + vec2(20.0, 20.0), g, theme::FG);
        }
        let by = b.bottom() - 20.0 - 40.0;
        let yw = (ui.painter().layout_no_wrap(yes_text.to_string(), font(14.0), theme::FG).size().x + 32.0).max(114.0);
        let no = Rect::from_min_size(pos2(b.right() - 20.0 - 114.0, by), vec2(114.0, 40.0));
        let yes = match no_text {
            Some(_) => Rect::from_min_size(pos2(no.left() - 2.0 - yw, by), vec2(yw, 40.0)),
            None => Rect::from_min_size(pos2(b.right() - 20.0 - yw, by), vec2(yw, 40.0)),
        };
        let ry = button(ui, yes, yes_text, &Look::default().on(true).own_ring());
        let rn = no_text.map(|t| button(ui, no, t, &Look::default().own_ring()));
        if ry.clicked() {
            out = Some(true);
        }
        if rn.as_ref().is_some_and(|r| r.clicked()) {
            out = Some(false);
        }
        for (r, light) in [(Some(&ry), true), (rn.as_ref(), false)] {
            if let Some(r) = r.filter(|r| r.has_focus()) {
                let (at, stroke) = focus_ring(r.rect, light);
                ui.painter().rect_stroke(at, 0.0, stroke, StrokeKind::Inside);
            }
        }
        ctx.data_mut(|d| d.insert_temp(confirm_slot(), (ry.id, rn.as_ref().map_or(ry.id, |r| r.id))));
    });
    out
}

pub fn choose_layout(screen: Rect, title_w: f32, n: usize, close_w: f32) -> (Rect, Pos2, Vec<Rect>, Rect) {
    const PAD: f32 = 20.0;
    const BW: f32 = 114.0;
    const BH: f32 = 40.0;
    const GAP: f32 = 2.0;
    const SPLIT: f32 = 24.0;
    const TITLE_H: f32 = 22.0;
    let row = n as f32 * BW + n.saturating_sub(1) as f32 * GAP + SPLIT + close_w;
    let w = (PAD + title_w.max(row) + PAD).max(320.0);
    let h = PAD + TITLE_H + 16.0 + BH + PAD;
    let b = Rect::from_center_size(screen.center(), vec2(w, h));
    let by = b.bottom() - PAD - BH;
    let faces = (0..n).map(|i| Rect::from_min_size(pos2(b.left() + PAD + i as f32 * (BW + GAP), by), vec2(BW, BH))).collect();
    let close = Rect::from_min_size(pos2(b.right() - PAD - close_w, by), vec2(close_w, BH));
    (b, b.min + vec2(PAD, PAD), faces, close)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chose {
    Pick(usize),
    Close,
}

pub fn choose_with(ctx: &egui::Context, id: &str, title: &str, choices: &[String], close_text: &str) -> Option<Chose> {
    let screen = ctx.content_rect();
    let mut out = None;
    egui::Area::new(egui::Id::unique(id)).order(egui::Order::Tooltip).fixed_pos(screen.min).show(ctx, |ui| {
        modal(ui);
        ui.allocate_rect(screen, Sense::CLICK);
        ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
        let g = ui.painter().layout_no_wrap(title.to_string(), font(15.0), theme::FG);
        let close_w = (ui.painter().layout_no_wrap(close_text.to_string(), font(14.0), theme::FG).size().x + 32.0).max(114.0);
        let (b, at, faces, close) = choose_layout(screen, g.size().x, choices.len(), close_w);
        ui.painter().rect_filled(b, 0.0, theme::PANEL);
        ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
        ui.painter().galley(at, g, theme::FG);
        let picks: Vec<egui::Response> = faces.iter().zip(choices).map(|(r, t)| button(ui, *r, t, &Look::default().on(true).own_ring())).collect();
        let rc = button(ui, close, close_text, &Look::default().own_ring());
        if let Some(i) = picks.iter().position(|r| r.clicked()) {
            out = Some(Chose::Pick(i));
        }
        if rc.clicked() {
            out = Some(Chose::Close);
        }
        if picks.iter().any(egui::Response::has_focus) {
            ctx.memory_mut(|m| m.request_focus(rc.id));
        }
        if rc.has_focus() {
            let (at, stroke) = focus_ring(rc.rect, false);
            ui.painter().rect_stroke(at, 0.0, stroke, StrokeKind::Inside);
        }
        ctx.data_mut(|d| d.insert_temp(confirm_slot(), (rc.id, rc.id)));
    });
    out
}

pub fn image(ui: &Ui, rect: Rect, tex: &egui::TextureHandle, uv: Rect) -> Rect {
    let [w, h] = tex.resolution();
    let at = contain(rect, w as f32 * uv.width(), h as f32 * uv.height());
    ui.painter().image(tex.id(), at, uv, Color32::WHITE);
    at
}

#[derive(Default)]
pub struct Keep {
    prev: std::collections::HashSet<String>,
    now: std::collections::HashSet<String>,
}

impl Keep {
    pub fn mark(&mut self, path: &str) {
        if !self.now.contains(path) {
            self.now.insert(path.to_string());
        }
    }

    pub fn sweep(&mut self) -> Vec<String> {
        let gone = self.prev.difference(&self.now).cloned().collect();
        self.prev = std::mem::take(&mut self.now);
        gone
    }
}

pub struct Stack {
    pub x: std::ops::RangeInclusive<f32>,
    pub y: f32,
    pub gap: f32,
}

impl Stack {
    pub fn new(rect: Rect, gap: f32) -> Stack {
        Stack { x: rect.left()..=rect.right(), y: rect.top(), gap }
    }

    pub fn take(&mut self, h: f32) -> Rect {
        let r = Rect::from_min_max(pos2(*self.x.start(), self.y), pos2(*self.x.end(), self.y + h));
        self.y += h + self.gap;
        r
    }

    pub fn width(&self) -> f32 {
        self.x.end() - self.x.start()
    }
}

pub fn tip(r: egui::Response, text: &str) -> egui::Response {
    if text.is_empty() { r } else { r.on_hover_text(text) }
}

pub fn pos_in(rect: Rect, p: Pos2) -> Option<Vec2> {
    rect.contains(p).then(|| vec2((p.x - rect.left()) / rect.width(), (p.y - rect.top()) / rect.height()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_layout_puts_the_choices_left_in_order_and_close_right() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 600.0));
        let (b, title, faces, close) = choose_layout(screen, 60.0, 2, 114.0);
        assert_eq!(b.center(), screen.center(), "창은 가운데");
        assert_eq!((b.width(), b.height()), (20.0 + 114.0 + 2.0 + 114.0 + 24.0 + 114.0 + 20.0, 20.0 + 22.0 + 16.0 + 40.0 + 20.0));
        assert_eq!(title, b.min + vec2(20.0, 20.0));
        assert_eq!(faces.len(), 2);
        assert!(faces[0].right() < faces[1].left() && faces[1].right() + 24.0 <= close.left(), "고를 것 → 닫기 차례");
        assert_eq!((faces[0].left(), close.right()), (b.left() + 20.0, b.right() - 20.0));
        assert!(faces.iter().chain([&close]).all(|r| b.contains_rect(*r) && r.height() == 40.0 && r.bottom() == b.bottom() - 20.0));
        assert_eq!(choose_layout(screen, 10.0, 1, 114.0).0.width(), 320.0, "버튼 둘 (292) 보다 넓게");
        assert_eq!(choose_layout(screen, 10.0, 0, 114.0).0.width(), 320.0);
        assert_eq!(choose_layout(screen, 600.0, 2, 114.0).0.width(), 640.0);
    }

    #[test]
    fn focus_ring_is_two_wide_on_the_button_and_stands_out_from_its_fill() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(114.0, 40.0));
        let (at, light) = focus_ring(rect, true);
        let (at2, dark) = focus_ring(rect, false);
        assert_eq!((at, at2), (rect.shrink(3.0), rect));
        assert!(rect.contains_rect(at) && at.width() > 100.0);
        assert_eq!((light.width, dark.width), (2.0, 2.0));
        assert_eq!((light.color, dark.color), (theme::INV_FG, theme::FG));
        assert!(light.color != theme::INV_BG && dark.color != theme::PANEL2 && dark.color != theme::HOVER);
    }

    #[test]
    fn outline_rect_follows_the_css_offset() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(114.0, 40.0));
        assert_eq!(outline_rect(rect, OUTLINE_IN), rect);
        assert!(!outline_outside(OUTLINE_IN));
        assert_eq!(outline_rect(rect, OUTLINE_OUT), rect.expand(4.0));
        assert!(outline_outside(OUTLINE_OUT));
        assert_eq!(outline_rect(rect, 0.0), rect.expand(2.0));
        assert_eq!(outline_rect(rect, -1.0), rect.expand(1.0));
        assert!(outline_outside(0.0) && outline_outside(-1.0) && !outline_outside(-3.0));
        assert_eq!(outline_rect(rect, -6.0), rect.shrink(4.0));
        let tiny = Rect::from_min_size(pos2(0.0, 0.0), vec2(6.0, 30.0));
        let at = outline_rect(tiny, -10.0);
        assert!(at.width() >= 0.0 && at.height() >= 0.0, "{at:?}");
        assert_eq!(at, tiny.shrink(3.0));
        assert_eq!((OUTLINE_W, OUTLINE_IN, OUTLINE_OUT), (2.0, -2.0, 2.0));
    }

    #[test]
    fn button_sense_takes_focus_only_when_it_is_a_tab_stop() {
        assert_eq!(button_sense(true, true), Sense::click());
        assert!(button_sense(true, true).is_focusable());
        assert!(button_sense(true, false).senses_click() && !button_sense(true, false).is_focusable());
        for tab in [true, false] {
            assert!(!button_sense(false, tab).senses_click() && !button_sense(false, tab).is_focusable());
        }
        assert!(Look::default().tab && !Look::default().no_tab().tab);
        assert!(Look::default().ring && !Look::default().own_ring().ring);
    }

    #[test]
    fn check_click_drops_the_enter_key() {
        assert!(check_click(true, false, false, false));
        assert!(check_click(true, false, true, false));
        assert!(check_click(true, true, false, true));
        assert!(!check_click(true, true, true, false));
        assert!(check_click(true, true, true, true));
        for (f, e, s) in [(false, false, false), (true, true, true), (true, false, true), (false, true, false)] {
            assert!(!check_click(false, f, e, s));
        }
    }

    #[test]
    fn number_text_keeps_what_a_number_box_takes() {
        assert_eq!(number_text("1dbnu 2"), "12");
        assert_eq!(number_text("dbnu"), "");
        assert_eq!(number_text(""), "");
        assert_eq!(number_text("0123456789"), "0123456789");
        assert_eq!(number_text("-1.5e+3E"), "-1.5e+3E");
        assert_eq!(number_text("한글 12 가"), "12");
        assert_eq!(number_text("１２"), "", "전각 숫자는 받지 않는다");
        assert_eq!(number_text(" \t\n,"), "");
    }

    #[test]
    fn number_event_filters_only_typed_text() {
        use egui::{Event, ImeEvent};
        assert_eq!(number_event(Event::Text("1d 2".into())), Some(Event::Text("12".into())));
        assert_eq!(number_event(Event::Text("d".into())), None);
        assert_eq!(number_event(Event::Text(" ".into())), None);
        assert_eq!(number_event(Event::Paste("부품 30개".into())), Some(Event::Paste("30".into())));
        assert_eq!(number_event(Event::Paste("없음".into())), None);
        assert_eq!(number_event(Event::Ime(ImeEvent::Commit("ㅂ7".into()))), Some(Event::Ime(ImeEvent::Commit("7".into()))));
        assert_eq!(number_event(Event::Ime(ImeEvent::Commit("가".into()))), None);
        assert_eq!(number_event(Event::Ime(ImeEvent::Preedit { text: "ㄱ".into(), active_range_chars: None })), None);
        let key = Event::Key { key: egui::Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        assert_eq!(number_event(key.clone()), Some(key));
        assert_eq!(number_event(Event::PointerMoved(pos2(1.0, 2.0))), Some(Event::PointerMoved(pos2(1.0, 2.0))));
    }

    #[test]
    fn number_events_erase_the_selection_once() {
        use egui::Event;
        let back = Event::Key { key: egui::Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let text = |s: &str| Event::Text(s.into());
        assert_eq!(number_events(vec![text("d"), text("1"), text(" "), text("2")], false), vec![text("1"), text("2")]);
        assert_eq!(number_events(vec![text("1"), text("d")], true), vec![text("1")]);
        assert_eq!(number_events(vec![text("d"), text("b"), text("7")], true), vec![back.clone(), text("7")]);
        assert_eq!(number_events(vec![Event::Paste("없음".into()), Event::Paste("x".into())], true), vec![back.clone()]);
        let moved = Event::PointerMoved(pos2(1.0, 2.0));
        assert_eq!(number_events(vec![moved.clone()], true), vec![moved]);
        assert_eq!(number_events(vec![], true), vec![]);
    }

    #[test]
    fn select_step_stays_inside_the_rows() {
        assert_eq!(select_step(Some(1), 0, 4, 0, 0), None);
        assert_eq!(select_step(None, 0, 4, 0, 0), None);
        assert_eq!(select_step(None, 0, 0, 1, 1), None, "줄이 없다");
        assert_eq!(select_step(Some(1), 0, 4, 0, 1), Some(2));
        assert_eq!(select_step(Some(1), 0, 4, 1, 0), Some(0));
        assert_eq!(select_step(Some(0), 0, 4, 1, 0), Some(0));
        assert_eq!(select_step(Some(3), 0, 4, 0, 1), Some(3));
        assert_eq!(select_step(Some(2), 0, 4, 0, 12), Some(3));
        assert_eq!(select_step(Some(2), 0, 4, 12, 0), Some(0));
        assert_eq!(select_step(Some(0), 0, 1, 0, 1), Some(0));
        assert_eq!(select_step(None, 2, 4, 0, 1), Some(3));
        assert_eq!(select_step(None, 2, 4, 1, 0), Some(1));
        assert_eq!(select_step(None, 9, 4, 1, 0), Some(2), "고른 줄이 목록 밖이면 끝 줄에서");
    }

    #[test]
    fn select_focus_goes_to_the_row_on_open_and_back_to_the_select_after_a_key() {
        let f = |open, mouse, pass| SelectWas { open, mouse, pass, blur: false };
        use SelectFocus::{Button, Keep, Row};
        assert_eq!(select_focus(f(false, false, 4), f(true, true, 5), false), Row);
        assert_eq!(f(false, false, 4).next(true, true, 5), f(true, false, 5));
        assert_eq!(f(true, false, 5).next(true, true, 6), f(true, true, 6));
        assert_eq!(f(true, false, 5).next(false, true, 6), f(false, true, 6));
        assert_eq!(f(true, false, 5).next(true, true, 9), f(true, false, 9));
        let opened = f(false, false, 4).next(true, true, 5);
        assert_eq!(select_focus(opened, opened.next(false, false, 6), false), Button);
        assert_eq!(select_focus(f(false, false, 4), f(true, false, 5), false), Row);
        assert_eq!(select_focus(SelectWas::default(), f(true, false, 1), false), Row);
        assert_eq!(select_focus(f(true, false, 5), f(true, false, 6), false), Keep);
        assert_eq!(select_focus(f(true, true, 5), f(true, true, 6), false), Keep);
        assert_eq!(select_focus(f(true, false, 5), f(true, false, 6), true), Button);
        assert_eq!(select_focus(f(true, false, 5), f(false, false, 6), false), Button);
        assert_eq!(select_focus(f(true, true, 5), f(false, false, 6), false), Keep);
        assert_eq!(select_focus(f(true, false, 5), f(false, true, 6), false), Keep);
        assert_eq!(select_focus(f(false, false, 5), f(false, false, 6), false), Keep);
        assert_eq!(select_focus(f(true, false, 5), f(false, false, 9), false), Keep);
        assert_eq!(select_focus(f(true, false, 5), f(false, false, 5), false), Button);
    }

    #[test]
    fn select_focus_is_dropped_after_a_key_change_on_the_selects_that_blur() {
        let f = |open, mouse, pass| SelectWas { open, mouse, pass, blur: false };
        use SelectFocus::{Button, Keep, Row};
        assert!(select_blurs(true, true, OnChange::Blur));
        assert!(!select_blurs(true, false, OnChange::Blur), "같은 줄을 다시 골랐다: change 가 없다");
        assert!(!select_blurs(false, true, OnChange::Blur), "마우스로 골랐다: 고른 줄이 초점을 버리는 것으로 끝");
        assert!(!select_blurs(true, true, OnChange::Stay), "인식 모델, 펜 색: 초점이 남는다");
        assert!(!select_blurs(false, false, OnChange::Blur) && !select_blurs(false, false, OnChange::Stay));
        assert!(!f(true, false, 5).blurred(true).next(false, false, 6).blur);
        assert_eq!(f(true, false, 5).blurred(true), SelectWas { open: true, mouse: false, pass: 5, blur: true });
        let picked = f(true, false, 5).next(true, false, 6).blurred(true);
        assert_eq!(select_focus(f(true, false, 5), picked, true), Keep);
        assert_eq!(select_focus(picked, picked.next(false, false, 7), false), Keep);
        let closed = picked.next(false, false, 7);
        assert_eq!(select_focus(closed, closed.next(true, false, 8), false), Row);
        let open = closed.next(true, false, 8);
        assert_eq!(select_focus(open, open.next(false, false, 9), false), Button);
        let stay = f(true, false, 5).next(true, false, 6).blurred(select_blurs(true, true, OnChange::Stay));
        assert_eq!(select_focus(f(true, false, 5), stay, true), Button);
        assert_eq!(select_focus(stay, stay.next(false, false, 7), false), Button);
        let same = f(true, false, 5).next(true, false, 6).blurred(select_blurs(true, false, OnChange::Blur));
        assert_eq!(select_focus(f(true, false, 5), same, true), Button);
    }

    #[test]
    fn select_opened_only_on_the_first_open_frame() {
        assert!(select_opened(false, true));
        assert!(!select_opened(true, true), "펼쳐진 채 있는 동안에는 초점을 다시 옮기지 않는다");
        assert!(!select_opened(false, false) && !select_opened(true, false));
    }

    fn rings(shapes: &[egui::epaint::ClippedShape]) -> Vec<Rect> {
        fn walk(s: &egui::Shape, v: &mut Vec<Rect>) {
            match s {
                egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, v)),
                egui::Shape::Rect(r) if r.stroke == Stroke::new(OUTLINE_W, theme::FG) && r.fill == Color32::TRANSPARENT && r.stroke_kind == StrokeKind::Inside => v.push(r.rect),
                _ => {}
            }
        }
        let mut v = vec![];
        shapes.iter().for_each(|c| walk(&c.shape, &mut v));
        v
    }

    fn tab_key(pressed: bool) -> egui::Event {
        egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed, repeat: false, modifiers: Default::default() }
    }

    fn rings_before_and_after_tab(offset: Option<f32>, mut draw: impl FnMut(&mut Ui)) -> (Vec<Rect>, Vec<Rect>) {
        let ctx = egui::Context::default();
        theme::style(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        let mut run = |events: Vec<egui::Event>| {
            let raw = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let out = ctx.run_ui(raw, |ui| {
                if let Some(o) = offset {
                    set_outline_offset(ui.ctx(), o);
                }
                draw(ui);
            });
            rings(&out.shapes)
        };
        let before = run(vec![]);
        run(vec![tab_key(true)]);
        run(vec![tab_key(false)]);
        (before, run(vec![]))
    }

    #[test]
    fn outline_is_drawn_only_on_the_focused_widget() {
        let rect = Rect::from_min_size(pos2(30.0, 40.0), vec2(120.0, 40.0));
        let (before, after) = rings_before_and_after_tab(None, |ui| {
            button(ui, rect, "버튼", &Look::default());
        });
        assert_eq!((before, after), (vec![], vec![rect]), "버튼");
        let (_, after) = rings_before_and_after_tab(None, |ui| {
            button(ui, rect, "버튼", &Look::default().on(true));
        });
        assert_eq!(after, vec![rect], "고른 버튼");
        for look in [Look::default().no_tab(), Look::default().enabled(false)] {
            let (before, after) = rings_before_and_after_tab(None, |ui| {
                button(ui, rect, "버튼", &look);
            });
            assert_eq!((before, after), (vec![], vec![]), "{look:?}");
        }
        let (before, after) = rings_before_and_after_tab(None, |ui| {
            checkbox(ui, rect, true, "글", true, 15.0);
        });
        assert_eq!((before, after), (vec![], vec![Rect::from_min_size(pos2(30.0, 51.0), vec2(18.0, 18.0))]), "체크 칸");
        let mut text = String::from("가");
        let (before, after) = rings_before_and_after_tab(None, |ui| {
            input(ui, "outline_input", rect, &mut text, InputOpt::default());
        });
        assert_eq!((before, after), (vec![], vec![rect]), "글 칸");
        let opts = vec![("a".to_string(), "하나".to_string()), ("b".to_string(), "둘".to_string())];
        let (before, after) = rings_before_and_after_tab(None, |ui| {
            select(ui, "outline_select", rect, &opts, 0, true, 15.0, OnChange::Stay);
        });
        assert_eq!((before, after), (vec![], vec![rect]), "고르기 칸");
        let (before, after) = rings_before_and_after_tab(None, |ui| {
            slider(ui, "outline_bar", rect, 0.5, 0.0, 1.0, 0.1, true, &[]);
        });
        assert_eq!((before, after), (vec![], vec![rect]), "막대");
    }

    #[test]
    fn outline_sits_outside_the_widget_with_the_debug_offset() {
        let rect = Rect::from_min_size(pos2(30.0, 40.0), vec2(120.0, 40.0));
        let (before, after) = rings_before_and_after_tab(Some(OUTLINE_OUT), |ui| {
            button(ui, rect, "버튼", &Look::default());
        });
        assert_eq!((before, after), (vec![], vec![rect.expand(4.0)]));
        let (_, after) = rings_before_and_after_tab(Some(OUTLINE_IN), |ui| {
            button(ui, rect, "버튼", &Look::default());
        });
        assert_eq!(after, vec![rect]);
    }

    #[test]
    fn a_mouse_click_shows_no_outline_on_a_button_but_does_on_a_text_box() {
        let click = |draw: &mut dyn FnMut(&mut Ui), at: Pos2| {
            let ctx = egui::Context::default();
            theme::style(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let mut last = vec![];
            for events in [vec![], vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![], vec![]] {
                let raw = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
                last = rings(&ctx.run_ui(raw, |ui| draw(ui)).shapes);
            }
            last
        };
        let rect = Rect::from_min_size(pos2(30.0, 40.0), vec2(120.0, 40.0));
        let mut clicks = 0;
        let after = click(
            &mut |ui| {
                if button(ui, rect, "버튼", &Look::default()).clicked() {
                    clicks += 1;
                }
            },
            rect.center(),
        );
        assert_eq!((clicks, after), (1, vec![]), "버튼");
        let mut text = String::new();
        let after = click(&mut |ui| drop(input(ui, "outline_click_input", rect, &mut text, InputOpt::default())), rect.center());
        assert_eq!(after, vec![rect], "글 칸");
    }

    #[test]
    fn a_number_box_takes_only_number_characters() {
        let typed = |number: bool| {
            let ctx = egui::Context::default();
            theme::style(&ctx);
            let rect = Rect::from_min_size(pos2(30.0, 40.0), vec2(120.0, 40.0));
            let mut text = String::new();
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("number_box")));
            for events in [vec![], vec![egui::Event::Text("1".into())], vec![egui::Event::Text("d".into()), egui::Event::Text(" ".into())], vec![egui::Event::Paste("b2n".into())], vec![]] {
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
                let _ = ctx.run_ui(raw, |ui| drop(input(ui, "number_box", rect, &mut text, InputOpt { number, ..Default::default() })));
            }
            text
        };
        assert_eq!(typed(true), "12");
        assert_eq!(typed(false), "1d b2n");
        let over = |typed: &str| {
            let ctx = egui::Context::default();
            theme::style(&ctx);
            let rect = Rect::from_min_size(pos2(30.0, 40.0), vec2(120.0, 40.0));
            let mut text = String::from("8");
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("number_box")));
            let all = |pressed| egui::Event::Key { key: egui::Key::A, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::COMMAND };
            for events in [vec![], vec![all(true)], vec![all(false)], vec![egui::Event::Text(typed.into())], vec![egui::Event::Text(typed.into())], vec![]] {
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
                let _ = ctx.run_ui(raw, |ui| drop(input(ui, "number_box", rect, &mut text, InputOpt { number: true, ..Default::default() })));
            }
            text
        };
        assert_eq!(over("d"), "");
        assert_eq!(over("3"), "33");
    }

    #[test]
    fn selected_option_is_readable_on_its_light_row() {
        assert_eq!(option_color(true), theme::INV_FG);
        assert_eq!(option_color(false), theme::FG);
        assert_ne!(option_color(true), theme::INV_BG, "바탕과 같은 색이면 읽을 수 없다");
        let ctx = egui::Context::default();
        theme::style(&ctx);
        assert_eq!(ctx.global_style().visuals.selection.bg_fill, theme::INV_BG, "고른 줄 바탕");
    }

    #[test]
    fn knob_stays_inside_the_track() {
        assert_eq!(knob_x(100.0, 400.0, 0.0, 16.0), 108.0);
        assert_eq!(knob_x(100.0, 400.0, 1.0, 16.0), 492.0);
        assert_eq!(knob_x(100.0, 400.0, 0.5, 16.0), 300.0);
        assert_eq!(knob_x(100.0, 400.0, 0.25, 16.0), 204.0);
        assert_eq!(knob_x(100.0, 400.0, -1.0, 16.0), 108.0);
        assert_eq!(knob_x(100.0, 400.0, 7.0, 16.0), 492.0);
        assert_eq!(knob_x(100.0, 400.0, f32::NAN, 16.0), 108.0);
        assert_eq!(knob_x(100.0, 10.0, 0.0, 16.0), 105.0);
        assert_eq!(knob_x(100.0, 10.0, 1.0, 16.0), 105.0);
        assert_eq!(knob_x(100.0, 0.0, 0.5, 16.0), 100.0);
        assert_eq!(knob_x(100.0, -5.0, 0.5, 16.0), 100.0);
        assert_eq!(knob_x(100.0, 400.0, 0.25, 0.0), 200.0);
    }

    #[test]
    fn knob_t_is_the_inverse_of_knob_x() {
        for t in [0.0f32, 0.1, 0.25, 0.5, 0.9, 1.0] {
            let x = knob_x(100.0, 400.0, t, KNOB);
            assert!((knob_t(100.0, 400.0, x, KNOB) - t).abs() < 1e-5, "{t}");
        }
        assert_eq!(knob_t(100.0, 400.0, 100.0, 16.0), 0.0);
        assert_eq!(knob_t(100.0, 400.0, 107.9, 16.0), 0.0);
        assert_eq!(knob_t(100.0, 400.0, 500.0, 16.0), 1.0);
        assert_eq!(knob_t(100.0, 400.0, 492.5, 16.0), 1.0);
        assert_eq!(knob_t(100.0, 400.0, -9999.0, 16.0), 0.0);
        assert_eq!(knob_t(100.0, 400.0, 9999.0, 16.0), 1.0);
        assert_eq!(knob_t(100.0, 16.0, 108.0, 16.0), 0.0);
        assert_eq!(knob_t(100.0, 10.0, 105.0, 16.0), 0.0);
        assert_eq!(knob_t(100.0, 400.0, f32::NAN, 16.0), 0.0);
        assert_eq!(knob_t(f32::NAN, 400.0, 200.0, 16.0), 0.0);
    }

    #[test]
    fn hint_sits_where_the_typed_text_would() {
        let r = Rect::from_min_size(pos2(100.0, 50.0), vec2(96.0, 40.0));
        let size = vec2(10.0, 20.0);
        assert_eq!(hint_pos(r, size, egui::Align::Min), pos2(108.0, 60.0));
        assert_eq!(hint_pos(r, size, egui::Align::Max), pos2(178.0, 60.0));
        assert_eq!(hint_pos(r, size, egui::Align::Center), pos2(143.0, 60.0));
        assert_eq!(hint_pos(r, vec2(10.0, 50.0), egui::Align::Min), pos2(108.0, 45.0));
    }

    fn color_of(shapes: &[egui::epaint::ClippedShape], text: &str) -> Option<Color32> {
        fn find(s: &egui::Shape, text: &str) -> Option<Color32> {
            match s {
                egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
                egui::Shape::Text(t) if t.galley.text() == text => {
                    let own = t.galley.job.sections.first().map(|s| s.format.color).filter(|c| *c != Color32::PLACEHOLDER);
                    Some(t.override_text_color.or(own).unwrap_or(t.fallback_color))
                }
                _ => None,
            }
        }
        shapes.iter().find_map(|c| find(&c.shape, text))
    }

    #[test]
    fn input_hint_is_drawn_in_the_placeholder_grey() {
        let draw = |text: &str, enabled: bool| {
            let ctx = egui::Context::default();
            theme::style(&ctx);
            let mut value = text.to_string();
            let out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let r = Rect::from_min_size(pos2(10.0, 10.0), vec2(96.0, 37.0));
                input(ui, "hint_test", r, &mut value, InputOpt { enabled, hint: "6".into(), ..Default::default() });
            });
            out.shapes
        };
        assert_eq!(color_of(&draw("", true), "6"), Some(theme::HINT));
        assert_eq!(color_of(&draw("", false), "6"), Some(theme::HINT), "꺼진 칸에서도 같은 색");
        assert_eq!(color_of(&draw("3", true), "6"), None, "값이 있으면 귀띔 글은 없다");
        assert_eq!(color_of(&draw("3", true), "3"), Some(theme::FG));
        assert_ne!(theme::HINT, theme::FG);
    }

    #[test]
    fn snap_to_step_like_html_range() {
        assert!((snap(0.153, 0.01, 0.95, 0.01) - 0.15).abs() < 1e-12);
        assert_eq!(snap(5.0, 0.1, 3.0, 0.1), 3.0, "범위 밖은 끝으로");
        assert_eq!(snap(-1.0, 0.1, 3.0, 0.1), 0.1);
        assert_eq!(snap(f64::NAN, 0.1, 3.0, 0.1), 0.1, "수가 아니면 처음 값");
        assert_eq!(snap(1.0, 0.0, 2.0, 0.0), 0.0, "눈금이 0 이면 처음 값 (나누지 않는다)");
    }

    #[test]
    fn key_step_moves_like_an_html_range() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(near(key_step(0.15, 0.01, 0.95, 0.01, BarKey::More), 0.16));
        assert!(near(key_step(0.15, 0.01, 0.95, 0.01, BarKey::Less), 0.14));
        assert!(near(key_step(0.15, 0.01, 0.95, 0.01, BarKey::PageMore), 0.24));
        assert!(near(key_step(0.15, 0.01, 0.95, 0.01, BarKey::PageLess), 0.06));
        assert!(near(key_step(0.15, 0.01, 0.95, 0.01, BarKey::Min), 0.01));
        assert!(near(key_step(0.15, 0.01, 0.95, 0.01, BarKey::Max), 0.95));
        assert!(near(key_step(0.95, 0.01, 0.95, 0.01, BarKey::More), 0.95));
        assert!(near(key_step(0.01, 0.01, 0.95, 0.01, BarKey::PageLess), 0.01));
        assert!(near(key_step(0.6, 0.1, 3.0, 0.1, BarKey::PageMore), 0.9));
        assert!(near(key_step(1.0, 0.0, 2.0, 1.0, BarKey::PageMore), 2.0));
        assert_eq!(key_step(0.5, 0.0, 1.0, 0.0, BarKey::More), 0.5);
        assert_eq!(key_step(0.5, 0.0, 1.0, f64::NAN, BarKey::More), 0.5);
        assert_eq!(key_step(0.5, 1.0, 0.0, 0.1, BarKey::More), 0.5, "거꾸로 된 범위");
        assert!(near(key_step(f64::NAN, 0.1, 3.0, 0.1, BarKey::More), 0.2));
    }

    #[test]
    fn range_changed_ignores_float_dust() {
        assert!(!range_changed(0.15, 0.15 + 1e-12, 0.01));
        assert!(range_changed(0.15, 0.16, 0.01));
        assert!(range_changed(0.15, f64::NAN, 0.01), "수가 아니면 바뀐 것으로 본다");
        assert!(range_changed(0.15, 0.16, 0.0));
        assert!(!range_changed(0.15, 0.15, 0.0));
    }

    #[test]
    fn contain_keeps_ratio() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 100.0));
        let c = contain(r, 400.0, 400.0);
        assert_eq!((c.width(), c.height()), (100.0, 100.0));
        assert_eq!(c.center(), r.center());
        assert_eq!(contain(r, 0.0, 10.0), r, "크기가 없는 그림은 칸 그대로 (0 으로 나누지 않는다)");
        let c = contain(r, 1280.0, 800.0);
        assert!((c.width() - 160.0).abs() < 1e-3 && (c.height() - 100.0).abs() < 1e-3);
    }

    #[test]
    fn bgr_swaps() {
        assert_eq!(bgr([255, 200, 80]), Color32::from_rgb(80, 200, 255));
    }

    #[test]
    fn stack_takes_with_gap() {
        let mut s = Stack::new(Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 500.0)), 8.0);
        let a = s.take(40.0);
        let b = s.take(10.0);
        assert_eq!((a.top(), a.bottom(), b.top()), (20.0, 60.0, 68.0));
        assert_eq!(s.width(), 100.0);
    }

    #[test]
    fn keep_releases_unused() {
        let mut k = Keep::default();
        k.mark("a");
        k.mark("b");
        assert!(k.sweep().is_empty(), "처음 화면은 놓을 것이 없다");
        k.mark("b");
        k.mark("c");
        assert_eq!(k.sweep(), vec!["a".to_string()]);
        let mut g = k.sweep();
        g.sort();
        assert_eq!(g, vec!["b".to_string(), "c".to_string()], "아무것도 안 그리면 모두 놓는다");
    }

    #[test]
    fn pos_in_rect() {
        let r = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 50.0));
        assert_eq!(pos_in(r, pos2(60.0, 35.0)), Some(vec2(0.5, 0.5)));
        assert_eq!(pos_in(r, pos2(5.0, 35.0)), None);
    }

    #[test]
    fn number_events_add_no_backspace_after_a_key_already_took_the_selection() {
        use egui::Event;
        let text = |s: &str| Event::Text(s.into());
        let key = |k| Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let back = key(egui::Key::Backspace);
        assert_eq!(number_events(vec![back.clone(), text("d")], true), vec![back.clone()]);
        assert_eq!(number_events(vec![key(egui::Key::ArrowRight), text("d")], true), vec![key(egui::Key::ArrowRight)]);
        assert_eq!(number_events(vec![key(egui::Key::Delete), Event::Paste("없음".into())], true), vec![key(egui::Key::Delete)]);
        assert_eq!(number_events(vec![Event::Cut, text("d")], true), vec![Event::Cut]);
        let up = Event::Key { key: egui::Key::A, physical_key: None, pressed: false, repeat: false, modifiers: Default::default() };
        assert_eq!(number_events(vec![up.clone(), text("d")], true), vec![up, back.clone()]);
        assert_eq!(number_events(vec![key(egui::Key::D), text("d")], true), vec![key(egui::Key::D), back.clone()]);
        assert_eq!(number_events(vec![key(egui::Key::D), text("d"), key(egui::Key::F), text("f")], true), vec![key(egui::Key::D), back.clone(), key(egui::Key::F)]);
        let ctrl = |k| Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::CTRL };
        assert_eq!(number_events(vec![ctrl(egui::Key::K), text("d")], true), vec![ctrl(egui::Key::K)]);
        assert_eq!(number_events(vec![ctrl(egui::Key::A), text("d")], true), vec![ctrl(egui::Key::A), back.clone()]);
        let shift = Event::Key { key: egui::Key::ArrowLeft, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::SHIFT };
        assert_eq!(number_events(vec![shift.clone(), text("d")], true), vec![shift]);
        assert_eq!(number_events(vec![key(egui::Key::D), text("d"), text("5")], false), vec![key(egui::Key::D), text("5")]);
    }
}
