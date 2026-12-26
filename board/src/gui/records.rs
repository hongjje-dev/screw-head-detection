//! 기록 탭을 그린다.

#[path = "records_js.rs"]
pub mod js;
#[path = "records_model.rs"]
pub mod model;
#[path = "records_view.rs"]
pub mod view;
#[path = "records_widgets.rs"]
pub mod widgets;

use super::loader::{self, Shown};
use super::{Action, Frame, Reply, UiState, folderpick, theme};
use crate::draw::{self, Shape};
use crate::store::Py;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use model::{Env, Msg, Screen};
use view::{Filter, ListRow, Mark};
use widgets::{Look, button, button_with, font, label, mono};

#[derive(Default)]
pub struct Ui {
    pub m: model::Model,
    last_pass: Option<u64>,
    pending: Vec<Action>,
    shapes: Option<(String, usize, Vec<Shape>)>,
    detail_offset: Option<f32>,
    keep: widgets::Keep,
    epoch: Option<std::time::Instant>,
    last: loader::Last,
    last_shapes: bool,
    pub place: folderpick::Ui,
}

const MEMO_ID: &str = "records_memo";

pub fn mark_color(m: Mark) -> Color32 {
    match m {
        Mark::Normal => theme::NORMAL,
        Mark::Error => theme::ERROR,
        Mark::None => theme::NONE,
    }
}

fn apply(r: &mut Ui, msgs: Vec<Msg>, env: Env, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (m, a) = model::update(std::mem::take(&mut r.m), msg, env);
        r.m = m;
        acts.extend(a);
    }
}

fn env_of(st: &Py, now: std::time::Instant) -> Env {
    Env { ctl: js::truthy(st.at("can_control")), now }
}

pub fn show(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let ctx = ui.ctx().clone();
    let st = f.st;
    let env = env_of(st, f.now);
    let over = super::doctor::is_open(s);
    let r = &mut s.records;
    let mut acts = std::mem::take(&mut r.pending);
    let pass = ctx.cumulative_pass_nr();
    let opened = r.last_pass.is_none_or(|p| p + 1 < pass);
    r.last_pass = Some(pass);
    let mut first = vec![];
    if opened {
        first.push(Msg::MemoCommit);
        first.push(Msg::Open { seen: model::seen_of(st) });
    }
    first.push(Msg::Tick { seen: model::seen_of(st), today: model::today_of(st) });
    first.push(Msg::MemoSync { focused: ctx.memory(|m| m.has_focus(egui::Id::unique(MEMO_ID))) });
    super::frame_log::part("rec_msgs", || apply(r, first, env, &mut acts));
    let sc = super::frame_log::part("rec_screen", || model::screen(&r.m, st));
    let mut out = vec![];
    paint(ui, &sc, r, f, &mut out);
    for p in r.keep.sweep() {
        f.tex.forget(&p);
    }
    if let Some((_, q)) = r.m.ask.clone().filter(|_| !over) {
        if let Some(yes) = widgets::confirm(&ctx, "records_confirm", &q) {
            out.push(Msg::Confirm(yes));
        }
    }
    apply(r, model::memo_first(out), env, &mut acts);
    if std::mem::take(&mut r.m.place_req) {
        r.place.open(&ctx, &sc.top.place);
    }
    let sent = if r.place.is_open() { r.place.show_over(&ctx, "records_place") } else { r.place.drain(&ctx) };
    if let Some(p) = sent {
        acts.push(model::place_action(&p));
    }
    acts
}

pub fn place_open(s: &UiState) -> bool {
    s.records.place.is_open()
}

pub fn place_key(s: &mut UiState, nav: super::keys::Nav) {
    s.records.place.key(nav);
}

pub fn place_walk(s: &mut UiState, w: super::keys::Walk) {
    s.records.place.walk(w);
}

pub fn place_close(s: &mut UiState) {
    s.records.place.close();
}

pub fn key(s: &mut UiState, k: super::keys::RecKey, st: &Py) -> Vec<Action> {
    let msg = match k {
        super::keys::RecKey::Move { d, repeat } => Msg::Move { d: d.into(), repeat },
        super::keys::RecKey::Mark(m) => Msg::SetMark(m),
        super::keys::RecKey::Delete => Msg::DeleteRecord,
    };
    let mut acts = vec![];
    apply(&mut s.records, vec![msg], env_of(st, std::time::Instant::now()), &mut acts);
    acts
}

pub fn answer(s: &mut UiState, yes: bool, st: &Py) -> Vec<Action> {
    let mut acts = vec![];
    apply(&mut s.records, vec![Msg::Confirm(yes)], env_of(st, std::time::Instant::now()), &mut acts);
    acts
}

pub(super) fn take_pending(s: &mut UiState) -> Vec<Action> {
    std::mem::take(&mut s.records.pending)
}

pub fn on_reply(s: &mut UiState, r: &Reply) {
    if r.action.path.starts_with("/api/records") {
        take_reply(s, r.clone());
    }
}

pub fn take_reply(s: &mut UiState, r: Reply) {
    if !r.action.path.starts_with("/api/records") {
        return;
    }
    if r.action.path == model::PLACE_PATH {
        let answer = model::place_answer(&r.body);
        let changed = answer.is_ok();
        s.records.place.answer(answer);
        if changed {
            let env = Env { ctl: true, now: std::time::Instant::now() };
            let mut acts = vec![];
            apply(&mut s.records, vec![Msg::PlaceChanged], env, &mut acts);
            s.records.pending.extend(acts);
        }
        return;
    }
    let msg = Msg::Reply { path: r.action.path, req: r.action.body, body: r.body };
    let env = Env { ctl: true, now: std::time::Instant::now() };
    let mut acts = vec![];
    apply(&mut s.records, vec![msg], env, &mut acts);
    s.records.pending.extend(acts);
}

const COLS: [f32; 9] = [58.0, 76.0, 96.0, 40.0, 58.0, 72.0, 72.0, 88.0, 80.0];
const HEAD_H: f32 = 33.0;
const ROW_H: f32 = 33.0;

fn paint(ui: &mut egui::Ui, sc: &Screen, r: &mut Ui, f: &mut Frame, out: &mut Vec<Msg>) {
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let vw = ui.ctx().content_rect().width();
    let vh = ui.ctx().content_rect().height();
    let top = Rect::from_min_size(full.min, vec2(full.width(), 40.0));
    let pl = Rect::from_min_size(pos2(full.left(), top.bottom() + 2.0), vec2(full.width(), PLACE_H));
    let rw = (0.36 * vw).clamp(360.0, 720.0);
    let det = Rect::from_min_max(pos2(full.right() - rw, pl.bottom() + theme::GAP), full.max);
    let lst = Rect::from_min_max(pos2(full.left(), pl.bottom() + theme::GAP), pos2(det.left() - theme::GAP, full.bottom()));
    use super::frame_log::part;
    part("rec_top", || paint_top(ui, top, sc, out));
    part("rec_place", || paint_place(ui, pl, sc, out));
    part("rec_list", || paint_list(ui, lst, sc, r, out));
    part("rec_detail", || paint_detail(ui, det, vh, sc, r, f, out));
}

pub const PLACE_H: f32 = 36.0;

fn paint_place(ui: &mut egui::Ui, rect: Rect, sc: &Screen, out: &mut Vec<Msg>) {
    ui.painter().rect_filled(rect, 0.0, theme::PANEL);
    let t = &sc.top;
    let name = Rect::from_min_size(pos2(rect.left() + 12.0, rect.top()), vec2(text_w(ui, model::PLACE_TEXT, 13.0), rect.height()));
    label(ui, name, model::PLACE_TEXT, font(13.0), theme::MUTED, Align2::LEFT_CENTER);
    let bw = 28.0 + text_w(ui, model::CHANGE_TEXT, 15.0);
    let x0 = name.right() + 14.0;
    let room = (rect.right() - 12.0 - bw - 12.0 - x0).max(0.0);
    let width = |s: &str| widgets::galley(ui, s, mono(14.0), theme::FG, f32::INFINITY).size().x;
    let shown = super::filepick::model::tail_text(&t.place, |s| width(s) <= room);
    let path = Rect::from_min_size(pos2(x0, rect.top()), vec2(width(&shown).min(room), rect.height()));
    label(ui, path, &shown, mono(14.0), theme::FG, Align2::LEFT_CENTER);
    let btn = Rect::from_min_size(pos2(path.right() + 12.0, rect.top()), vec2(bw, rect.height()));
    if button(ui, btn, model::CHANGE_TEXT, &Look::default().size(15.0).enabled(t.place_enabled).no_tab()).clicked() {
        out.push(Msg::ChangePlace);
    }
}

fn text_w(ui: &egui::Ui, t: &str, size: f32) -> f32 {
    widgets::galley(ui, t, font(size), theme::FG, f32::INFINITY).size().x
}

fn paint_top(ui: &mut egui::Ui, top: Rect, sc: &Screen, out: &mut Vec<Msg>) {
    ui.painter().rect_filled(top, 0.0, theme::PANEL);
    let t = &sc.top;
    let mut x = top.left();
    let w = t.dates.iter().map(|d| text_w(ui, &d.1, 15.0)).fold(0.0, f32::max) + 46.0;
    let rect = Rect::from_min_size(pos2(x, top.top()), vec2(w, top.height()));
    if let Some(i) = widgets::select(ui, "records_date", rect, &t.dates, t.date_at, t.date_enabled, 15.0, widgets::OnChange::Blur) {
        out.push(Msg::PickDate(t.dates[i].0.clone()));
    }
    x = rect.right() + 8.0;
    for fl in Filter::BUTTONS {
        let n = t.counts.of(fl).to_string();
        let w = 6.0 + 14.0 + text_w(ui, fl.name(), 15.0) + 6.0 + text_w(ui, &n, 15.0) + 14.0;
        let rect = Rect::from_min_size(pos2(x, top.top()), vec2(w, top.height()));
        let on = t.filter == fl;
        let left = match fl {
            Filter::All => None,
            Filter::Only(m) => Some(mark_color(m)),
        };
        let look = Look::default().size(15.0).on(on).left(left);
        let rsp = button_with(ui, rect, &look, |ui, inner, color| {
            let inner = if left.is_none() { Rect::from_min_max(pos2(inner.left() + 6.0, inner.top()), inner.max) } else { inner };
            let name = if on { theme::bold(15.0) } else { font(15.0) };
            let g = widgets::galley(ui, fl.name(), name, color, f32::INFINITY);
            let gw = g.size().x;
            let y = inner.center().y - g.size().y / 2.0;
            ui.painter().galley(pos2(inner.left() + 14.0, y), g, color);
            let c = widgets::galley(ui, &n, font(15.0), color.gamma_multiply(0.6), f32::INFINITY);
            ui.painter().galley(pos2(inner.left() + 14.0 + gw + 6.0, y), c, color);
        });
        if rsp.clicked() {
            out.push(Msg::SetFilter(fl));
        }
        x = rect.right() + 2.0;
    }
    x += 6.0;
    if let Some(opts) = &t.products {
        let w = opts.iter().map(|d| text_w(ui, &d.1, 15.0)).fold(0.0, f32::max) + 46.0;
        let rect = Rect::from_min_size(pos2(x, top.top()), vec2(w, top.height()));
        if let Some(i) = widgets::select(ui, "records_product", rect, opts, t.product_at, true, 15.0, widgets::OnChange::Blur) {
            out.push(Msg::PickProduct(opts[i].0.clone()));
        }
        x = rect.right() + 8.0;
    }
    let w = 28.0 + text_w(ui, view::DELETE_LIST_TEXT, 15.0);
    let rect = Rect::from_min_size(pos2(x, top.top()), vec2(w, top.height()));
    if button(ui, rect, view::DELETE_LIST_TEXT, &Look::default().size(15.0).enabled(t.del_list).no_tab()).clicked() {
        out.push(Msg::DeleteList);
    }
    x = rect.right() + 8.0;
    let sw = text_w(ui, &t.storage, 13.0).min(top.right() - x);
    let sto = Rect::from_min_max(pos2(top.right() - 12.0 - sw, top.top()), pos2(top.right() - 12.0, top.bottom()));
    label(ui, sto, &t.storage, font(13.0), theme::MUTED, Align2::RIGHT_CENTER);
    if !t.msg.is_empty() {
        let m = Rect::from_min_max(pos2(x, top.top()), pos2(sto.left() - 8.0, top.bottom()));
        let rsp = ui.interact(m, egui::Id::unique("records_top_msg"), Sense::hover());
        label(ui, m, &t.msg, font(13.0), theme::FG, Align2::LEFT_CENTER);
        widgets::tip(rsp, &t.msg);
    }
}

fn paint_list(ui: &mut egui::Ui, rect: Rect, sc: &Screen, r: &mut Ui, out: &mut Vec<Msg>) {
    ui.painter().rect_filled(rect, 0.0, theme::PANEL);
    let cols = col_rects(rect.left(), rect.width());
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD_H));
    for (i, (x0, x1)) in cols.iter().enumerate() {
        let c = Rect::from_min_max(pos2(*x0, head.top()), pos2(*x1, head.bottom()));
        let (inner, align) = cell_inner(c, i);
        label(ui, inner, view::HEADS[i], font(12.0), theme::MUTED, align);
    }
    ui.painter().hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, theme::LINE));
    let body = Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    let mut sa = egui::ScrollArea::vertical().id_salt("records_list").auto_shrink([false, false]);
    if r.m.scroll_top {
        sa = sa.vertical_scroll_offset(0.0);
        r.m.scroll_top = false;
    }
    let scroll_sel = std::mem::take(&mut r.m.scroll_sel);
    sa.show(&mut child, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let w = body.width();
        for row in &sc.rows {
            let (rr, rsp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::CLICK);
            paint_row(ui, rr, row, &cols_at(rr.left(), w));
            if rsp.clicked() {
                out.push(Msg::Select(row.id.clone()));
            }
            if scroll_sel && row.sel {
                ui.scroll_to_rect(rr, None);
            }
        }
        if let Some(more) = &sc.more {
            let (rr, _) = ui.allocate_exact_size(vec2(w, 52.0), Sense::hover());
            let b = Rect::from_min_size(rr.min + vec2(8.0, 8.0), vec2(28.0 * 2.0 + text_w(ui, "더 보기", 14.0) + 20.0, 36.0));
            if button(ui, b, "더 보기", &Look::default().size(14.0)).clicked() {
                out.push(Msg::ShowMore);
            }
            label(ui, Rect::from_min_max(pos2(b.right() + 12.0, rr.top()), rr.max), more, font(13.0), theme::MUTED, Align2::LEFT_CENTER);
        }
        if !sc.note.is_empty() {
            let g = widgets::galley_wrap(ui, &sc.note, font(14.0), theme::MUTED, w - 24.0);
            let (rr, _) = ui.allocate_exact_size(vec2(w, g.size().y + 24.0), Sense::hover());
            ui.painter().galley(rr.min + vec2(12.0, 12.0), g, theme::MUTED);
        }
    });
}

fn col_rects(left: f32, width: f32) -> Vec<(f32, f32)> {
    cols_at(left, width)
}

fn cols_at(left: f32, width: f32) -> Vec<(f32, f32)> {
    let mut x = left;
    let mut v: Vec<(f32, f32)> = COLS.iter().map(|w| {
        let c = (x, x + w);
        x += w;
        c
    })
    .collect();
    v.push((x, (left + width).max(x)));
    v
}

fn cell_inner(c: Rect, i: usize) -> (Rect, Align2) {
    let left = if i == 0 { 6.0 + 8.0 } else { 8.0 };
    if view::RIGHT.contains(&i) {
        (Rect::from_min_max(pos2(c.left() + left, c.top()), pos2(c.right() - 16.0, c.bottom())), Align2::RIGHT_CENTER)
    } else {
        (Rect::from_min_max(pos2(c.left() + left, c.top()), pos2(c.right() - 8.0, c.bottom())), Align2::LEFT_CENTER)
    }
}

fn paint_row(ui: &egui::Ui, rr: Rect, row: &view::RecRow, cols: &[(f32, f32)]) {
    let mc = mark_color(row.mark);
    let p = ui.painter();
    p.rect_filled(rr, 0.0, Color32::from_rgba_unmultiplied(mc.r(), mc.g(), mc.b(), 23));
    p.rect_filled(Rect::from_min_size(rr.min, vec2(6.0, rr.height())), 0.0, mc);
    let line = if row.sel { theme::FG } else { theme::LINE };
    p.hline(rr.x_range(), rr.bottom() - 0.5, Stroke::new(1.0, line));
    if row.sel {
        p.hline(rr.x_range(), rr.top() + 0.5, Stroke::new(1.0, theme::FG));
        p.vline(rr.right() - 0.5, rr.y_range(), Stroke::new(1.0, theme::FG));
    }
    for (i, (x0, x1)) in cols.iter().enumerate() {
        let c = Rect::from_min_max(pos2(*x0, rr.top()), pos2(*x1, rr.bottom()));
        let (inner, align) = cell_inner(c, i);
        let (f, color) = match i {
            0 => (theme::bold(14.0), mc),
            9 => (mono(13.0), if row.gone { theme::MUTED } else { theme::FG }),
            _ => (font(14.0), theme::FG),
        };
        label(ui, inner, &row.cells[i], f, color, align);
    }
}

fn paint_detail(ui: &mut egui::Ui, rect: Rect, vh: f32, sc: &Screen, r: &mut Ui, f: &mut Frame, out: &mut Vec<Msg>) {
    ui.painter().rect_filled(rect, 0.0, theme::PANEL);
    let Some(d) = &sc.detail else {
        let g = widgets::galley_wrap(ui, "목록에서 기록을 고르면 여기에 자세히 나옵니다", font(14.0), theme::MUTED, rect.width() - 24.0);
        ui.painter().galley(rect.min + vec2(12.0, 12.0), g, theme::MUTED);
        return;
    };
    let img = Rect::from_min_size(rect.min, vec2(rect.width(), (0.38 * vh).clamp(180.0, 520.0)));
    super::frame_log::part("rec_image", || paint_image(ui, img, d, r, f, out));
    let mut y = img.bottom() + 12.0;
    let inner_x = (rect.left() + 12.0)..=(rect.right() - 12.0);
    let row_rect = |y: f32, h: f32| Rect::from_min_max(pos2(*inner_x.start(), y), pos2(*inner_x.end(), y + h));
    if sc.view_only {
        let t = row_rect(y, 18.0);
        label(ui, t, "보기 전용 (표시와 지우기는 장치 화면에서)", font(13.0), theme::MUTED, Align2::LEFT_CENTER);
        y += 18.0 + 8.0;
    }
    let marks = row_rect(y, 40.0);
    let bw = (marks.width() - 4.0) / 3.0;
    for (i, mk) in [Mark::Normal, Mark::Error, Mark::None].into_iter().enumerate() {
        let b = Rect::from_min_size(pos2(marks.left() + i as f32 * (bw + 2.0), marks.top()), vec2(bw, 40.0));
        let name = format!("{} ({})", mk.name(), ["N", "E", "U"][i]);
        let look = Look::default().size(16.0).on(d.mark == mk).enabled(d.marks_enabled).left(Some(mark_color(mk))).on_fill(mark_color(mk));
        let look = Look { bold_on: false, ..look };
        if button(ui, b, &name, &look).clicked() {
            out.push(Msg::SetMark(mk));
        }
    }
    y += 40.0 + 8.0;
    let memo = row_rect(y, 37.0);
    let opt = widgets::InputOpt { enabled: d.marks_enabled, hint: "메모 (엔터를 누르거나 칸을 벗어나면 저장)".into(), max: 200, ..Default::default() };
    let mut text = r.m.memo.clone();
    let rsp = widgets::input(ui, MEMO_ID, memo, &mut text, opt);
    if text != r.m.memo {
        out.push(Msg::MemoInput(text));
    }
    if rsp.lost_focus() {
        out.push(Msg::MemoCommit);
    }
    y += 37.0 + 8.0;
    if !d.msg.is_empty() {
        let g = widgets::galley_wrap(ui, &d.msg, font(13.0), theme::FG, memo.width());
        let h = g.size().y.max(18.0);
        ui.painter().galley(pos2(memo.left(), y), g, theme::FG);
        y += h + 8.0;
    }
    let dw = 24.0 + text_w(ui, view::DELETE_ONE_TEXT, 14.0);
    let del = Rect::from_min_size(pos2(memo.right() - dw, y), vec2(dw, 32.0));
    if button(ui, del, view::DELETE_ONE_TEXT, &Look::default().size(14.0).enabled(d.del_enabled).no_tab()).clicked() {
        out.push(Msg::DeleteRecord);
    }
    y += 32.0 + 12.0;
    ui.painter().hline(rect.x_range(), y - 0.5, Stroke::new(1.0, theme::LINE));
    let mut body = Rect::from_min_max(pos2(rect.left(), y), rect.max);
    if let Some(u) = &d.unit {
        let h = 12.0 + 20.0 + 6.0 + 46.0 + 6.0;
        let ur = Rect::from_min_size(body.min, vec2(body.width(), h));
        label(ui, Rect::from_min_size(ur.min + vec2(12.0, 12.0), vec2(ur.width() - 24.0, 20.0)), &u.done, font(15.0), theme::FG, Align2::LEFT_CENTER);
        let rsp = ui.interact(Rect::from_min_size(ur.min + vec2(12.0, 12.0), vec2(ur.width() - 24.0, 20.0)), egui::Id::unique("records_udone"), Sense::hover());
        widgets::tip(rsp, &u.title);
        let fr = Rect::from_min_size(ur.min + vec2(12.0, 38.0), vec2(ur.width() - 24.0, 46.0));
        if let Some(k) = faces_row(ui, fr, &u.faces, None) {
            out.push(Msg::GotoFace(k));
        }
        body.min.y = ur.bottom();
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    let scroll_now = std::mem::take(&mut r.m.scroll_detail);
    let mut sa = egui::ScrollArea::vertical().id_salt("records_detail").auto_shrink([false, false]);
    if let Some(o) = r.detail_offset.take() {
        sa = sa.vertical_scroll_offset(o);
    }
    let o = sa.show(&mut child, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let w = body.width();
        let top = ui.cursor().top();
        ui.add_space(if d.unit.is_some() { 0.0 } else { 12.0 });
        let now_rect = super::frame_log::part("rec_screws", || screw_list(ui, w, &d.head, &d.rows, d.kv.iter().any(|k| k.key == "각도"), f, &mut r.keep));
        ui.add_space(12.0);
        super::frame_log::part("rec_kv", || kv_table(ui, w, &d.kv));
        ui.add_space(12.0);
        now_rect.map(|nr| (nr.top() - top, nr.bottom() - top))
    });
    if scroll_now {
        let first = matches!(d.rows.first(), Some(ListRow::Screw { now: true, .. }) | Some(ListRow::Note { now: true, .. }));
        r.detail_offset = show_now(if first { None } else { o.inner }, o.state.clamped_offset().y, o.inner_rect.height());
    }
}

pub fn show_now(group: Option<(f32, f32)>, o: f32, h: f32) -> Option<f32> {
    match group {
        None => Some(0.0),
        Some((a, z)) if a < o || z - a > h => Some(a),
        Some((_, z)) if z > o + h => Some(z - h),
        _ => None,
    }
}

fn paint_image(ui: &mut egui::Ui, img: Rect, d: &model::Detail, r: &mut Ui, f: &mut Frame, out: &mut Vec<Msg>) {
    let rsp = ui.interact(img, egui::Id::unique("records_image"), Sense::CLICK);
    ui.painter().rect_filled(img, 0.0, Color32::BLACK);
    if rsp.clicked() {
        out.push(Msg::ToggleOriginal);
    }
    let gone = |ui: &egui::Ui, t: &str| {
        let g = widgets::galley_wrap(ui, t, font(15.0), theme::MUTED, img.width() - 32.0);
        let p = Align2::CENTER_CENTER.align_size_within_rect(g.size(), img).min;
        ui.painter().galley(p, g, theme::MUTED);
    };
    if d.image.src.is_empty() {
        gone(ui, &d.image.gone);
        return;
    }
    let ctx = ui.ctx().clone();
    let src = d.image.src.as_str();
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    r.keep.mark(src);
    let got = f.tex.get(&ctx, f.backend, src);
    let epoch = *r.epoch.get_or_insert(f.now);
    let now_ms = f.now.saturating_duration_since(epoch).as_secs_f64() * 1000.0;
    let (last, shown) = loader::follow(&r.last, src, f.tex.state(src), now_ms);
    let waited = now_ms - last.since_ms;
    r.last = last;
    match shown {
        Shown::Missing => {
            gone(ui, view::IMAGE_FAILED);
            return;
        }
        Shown::Blank => {}
        Shown::Pic(p) if p == src => {
            if let Some(tex) = got {
                let at = widgets::image(ui, img, &tex, full);
                r.last_shapes = d.draw.is_some();
                if let Some(rec) = &d.draw {
                    let [w, h] = tex.resolution();
                    let ok = matches!(&r.shapes, Some((id, ww, _)) if *id == d.id && *ww == w);
                    if !ok {
                        r.shapes = Some((d.id.clone(), w, record_shapes(ui, rec, w, h)));
                    }
                    if let Some((_, _, sh)) = &r.shapes {
                        widgets::paint_shapes(ui, at, w as f32, sh);
                    }
                }
            }
        }
        Shown::Pic(old) => {
            r.keep.mark(&old);
            if let Some(tex) = f.tex.peek(&old) {
                let at = widgets::image(ui, img, &tex, full);
                let [w, _] = tex.resolution();
                if let (true, Some((_, ww, sh))) = (r.last_shapes, &r.shapes) {
                    if *ww == w {
                        widgets::paint_shapes(ui, at, w as f32, sh);
                    }
                }
            }
            let left = (loader::STAND_IN_MS - waited).max(0.0) + 1.0;
            if let Ok(d) = std::time::Duration::try_from_secs_f64(left / 1000.0) {
                ctx.request_repaint_after(d);
            }
        }
    }
    if !d.image.cap.is_empty() {
        let g = widgets::galley(ui, &d.image.cap, font(13.0), theme::FG, img.width());
        let cr = Rect::from_min_size(pos2(img.left(), img.bottom() - g.size().y - 10.0), g.size() + vec2(24.0, 10.0));
        ui.painter().rect_filled(cr, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 184));
        ui.painter().galley(cr.min + vec2(12.0, 5.0), g, theme::FG);
    }
}

pub fn record_shapes(ui: &egui::Ui, rec: &Py, w: usize, h: usize) -> Vec<Shape> {
    let Ok(json) = crate::settings::parse_json(&crate::store::dumps(rec)) else { return vec![] };
    let Ok(d) = draw::marks_from_record(&json, w).map(draw::RecordDrawing::shown) else { return vec![] };
    let painter = ui.painter().clone();
    let measure = move |t: &str, size: i64| -> [f64; 4] {
        let g = painter.layout_no_wrap(t.to_string(), theme::bold(size as f32), Color32::WHITE);
        [0.0, 0.08 * size as f64, g.size().x as f64, 1.04 * size as f64]
    };
    draw::scene(&draw::Params::default(), &d.marks, &d.labels, &d.lines, w, h, Some(&measure)).unwrap_or_default()
}

pub fn faces_row(ui: &mut egui::Ui, rect: Rect, cells: &[view::FaceCell], cell_w: Option<f32>) -> Option<usize> {
    let n = cells.len().max(1) as f32;
    let w = cell_w.unwrap_or((rect.width() - 2.0 * (n - 1.0)) / n);
    let mut hit = None;
    for (i, c) in cells.iter().enumerate() {
        let b = Rect::from_min_size(pos2(rect.left() + i as f32 * (w + 2.0), rect.top()), vec2(w, rect.height()));
        let look = Look::default().on(c.on).enabled(!c.disabled);
        let rsp = button_with(ui, b, &look, |ui, inner, color| {
            let sub = if c.on { theme::INV_FG } else if c.disabled { theme::DIM } else { theme::MUTED };
            label(ui, Rect::from_min_size(inner.min + vec2(5.0, 3.0), vec2(inner.width() - 10.0, 15.0)), &c.label, font(12.0), sub, Align2::LEFT_CENTER);
            let big = if c.none && !c.small { font(20.0) } else { theme::bold(20.0) };
            let col = if c.on { theme::INV_FG } else if c.small { theme::MUTED } else if c.none { theme::DIM } else { color };
            let f = if c.small { font(13.0) } else { big };
            label(ui, Rect::from_min_size(inner.min + vec2(5.0, 19.0), vec2(inner.width() - 10.0, 23.0)), &c.text, f, col, Align2::LEFT_CENTER);
        });
        let rsp = widgets::tip(rsp, &c.tip);
        if rsp.clicked() {
            hit = Some(c.k);
        }
    }
    hit
}

fn screw_list(ui: &mut egui::Ui, w: f32, head: &str, rows: &[ListRow], angles: bool, f: &mut Frame, keep: &mut widgets::Keep) -> Option<Rect> {
    let ctx = ui.ctx().clone();
    let x0 = ui.cursor().left() + 12.0;
    let iw = w - 24.0;
    let rest = iw - 40.0 - 28.0 - 44.0 - 4.0 * 8.0;
    let (c_nm, c_ang) = (rest * 1.7 / 2.7, rest / 2.7);
    let xs = [x0, x0 + 48.0, x0 + 48.0 + c_nm + 8.0, x0 + 48.0 + c_nm + 8.0 + c_ang + 8.0, x0 + iw - 44.0];
    let (hr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    label(ui, Rect::from_min_max(pos2(xs[0], hr.top()), pos2(xs[2], hr.bottom() - 2.0)), head, font(12.0), theme::FG, Align2::LEFT_CENTER);
    let cells = rows.iter().filter_map(|r| match r {
        ListRow::Screw { angle, status, .. } => Some(angle.as_deref().unwrap_or(status)),
        ListRow::Note { .. } => None,
    });
    if crate::recognize::angle_head(angles, cells) {
        let tip = ui.interact(Rect::from_min_max(pos2(xs[0], hr.top()), pos2(xs[2], hr.bottom())), egui::Id::unique("records_list_head"), Sense::hover());
        widgets::tip(tip, view::LIST_TIP);
        label(ui, Rect::from_min_max(pos2(xs[2], hr.top()), pos2(xs[3] - 8.0, hr.bottom() - 2.0)), "각도", font(12.0), theme::MUTED, Align2::LEFT_CENTER);
    }
    label(ui, Rect::from_min_max(pos2(xs[3], hr.top()), pos2(x0 + iw, hr.bottom() - 2.0)), "신뢰도", font(12.0), theme::MUTED, Align2::RIGHT_CENTER);
    ui.painter().hline(x0..=x0 + iw, hr.bottom() - 0.5, Stroke::new(1.0, theme::LINE));
    let mut first_now = None;
    for row in rows {
        let (rr, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
        let line = Rect::from_min_max(pos2(x0, rr.top()), pos2(x0 + iw, rr.bottom()));
        let (now, dim) = match row {
            ListRow::Screw { now, dim, .. } => (*now, *dim),
            ListRow::Note { now, .. } => (*now, true),
        };
        if now {
            ui.painter().rect_filled(line, 0.0, theme::HOVER);
            first_now = Some(first_now.map_or(rr, |a: Rect| a.union(rr)));
        }
        ui.painter().hline(line.x_range(), line.bottom() - 0.5, Stroke::new(1.0, if now { theme::BG } else { theme::LINE }));
        let cell = |a: f32, b: f32| Rect::from_min_max(pos2(a, line.top()), pos2(b, line.bottom()));
        let name_c = if dim { theme::MUTED } else { theme::FG };
        match row {
            ListRow::Screw { name, angle, status, conf, photo, .. } => {
                let ph = Rect::from_min_size(pos2(x0, line.top() + 1.0), vec2(38.0, 38.0));
                ui.painter().rect_filled(ph, 0.0, Color32::BLACK);
                if let Some((url, i, cells)) = photo {
                    keep.mark(url);
                    if let Some(tex) = f.tex.get(&ctx, f.backend, url) {
                        let n = *cells as f32;
                        let uv = Rect::from_min_max(pos2(*i as f32 / n, 0.0), pos2((*i as f32 + 1.0) / n, 1.0));
                        let tint = if dim { Color32::from_white_alpha(128) } else { Color32::WHITE };
                        ui.painter().image(tex.id(), ph, uv, tint);
                    }
                }
                label(ui, cell(xs[1], xs[2] - 8.0), name, font(14.0), name_c, Align2::LEFT_CENTER);
                match angle {
                    Some(a) => label(ui, cell(xs[2], xs[3] - 8.0), a, theme::bold(16.0), theme::FG, Align2::LEFT_CENTER),
                    None => label(ui, cell(xs[2], xs[3] - 8.0), status, font(13.0), theme::MUTED, Align2::LEFT_CENTER),
                }
                let ct = conf.map(|c| c.to_string()).unwrap_or_else(|| "-".into());
                label(ui, cell(xs[3] - 8.0, xs[4] - 8.0), &ct, font(14.0), name_c, Align2::RIGHT_CENTER);
                let bar = Rect::from_min_size(pos2(xs[4], line.center().y - 1.5), vec2(44.0, 3.0));
                ui.painter().rect_filled(bar, 0.0, theme::PANEL2);
                let pct = conf.unwrap_or(0) as f32 / 100.0;
                ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(44.0 * pct, 3.0)), 0.0, theme::FG);
            }
            ListRow::Note { tag, note, .. } => {
                label(ui, cell(xs[1], xs[2] - 8.0), tag, font(14.0), theme::MUTED, Align2::LEFT_CENTER);
                label(ui, cell(xs[2], x0 + iw), note, font(13.0), theme::MUTED, Align2::LEFT_CENTER);
            }
        }
    }
    first_now
}

fn kv_table(ui: &mut egui::Ui, w: f32, rows: &[view::KvRow]) {
    let x0 = ui.cursor().left() + 12.0;
    let kw = rows.iter().map(|k| text_w(ui, &k.key, 14.0)).fold(0.0, f32::max);
    let vx = x0 + kw + 16.0;
    let vw = (x0 + w - 24.0 - vx).max(40.0);
    for (i, k) in rows.iter().enumerate() {
        let f = if k.mono { mono(13.0) } else { font(14.0) };
        let g = widgets::galley_wrap(ui, &k.val, f, theme::FG, vw);
        let h = g.size().y.max(20.0);
        let (rr, _) = ui.allocate_exact_size(vec2(w, h + if i + 1 < rows.len() { 6.0 } else { 0.0 }), Sense::hover());
        label(ui, Rect::from_min_size(pos2(x0, rr.top()), vec2(kw, 20.0)), &k.key, font(14.0), theme::MUTED, Align2::LEFT_CENTER);
        ui.painter().galley(pos2(vx, rr.top() + (20.0 - g.rows.first().map_or(20.0, |r| r.height())).max(0.0) / 2.0), g, theme::FG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_now_like_js() {
        assert_eq!(show_now(None, 120.0, 300.0), Some(0.0), "고른 면이 없거나 첫 면이면 맨 위");
        assert_eq!(show_now(Some((50.0, 210.0)), 100.0, 300.0), Some(50.0), "위로 벗어났으면 첫 줄을 맨 위에");
        assert_eq!(show_now(Some((350.0, 510.0)), 100.0, 300.0), Some(210.0), "아래로 벗어났으면 끝 줄이 보일 만큼만");
        assert_eq!(show_now(Some((150.0, 350.0)), 100.0, 300.0), None, "다 보이면 그대로");
        assert_eq!(show_now(Some((150.0, 500.0)), 100.0, 300.0), Some(150.0), "한 번에 다 들어가지 않으면 첫 줄을 맨 위에");
    }

    #[test]
    fn columns_follow_colgroup() {
        let c = cols_at(8.0, 1205.0);
        assert_eq!(c.len(), 10);
        assert_eq!(c[1], (66.0, 142.0), "표시 58 다음 시각 76");
        assert_eq!(c[9], (648.0, 1213.0), "파일 이름은 남는 폭");
        let narrow = cols_at(0.0, 100.0);
        assert_eq!(narrow[9], (640.0, 640.0), "좁아도 마지막 열 폭이 음수가 되지 않는다");
    }

    #[test]
    fn cell_text_alignment() {
        let c = Rect::from_min_max(pos2(0.0, 0.0), pos2(58.0, 33.0));
        let (inner, a) = cell_inner(c, 0);
        assert_eq!((inner.left(), a), (14.0, Align2::LEFT_CENTER), "첫 열은 6px 띠 + 8px");
        let (inner, a) = cell_inner(c, 4);
        assert_eq!((inner.right(), a), (42.0, Align2::RIGHT_CENTER), "숫자 열은 오른쪽 16px");
    }
}
