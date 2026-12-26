//! 폴더를 고르는 창을 그린다.

#[path = "folderpick_model.rs"]
pub mod model;

use super::filepick::model::{scroll_to, tail_text};
use super::keys::{Nav, Walk};
use super::records::widgets::{self, InputOpt, Look, button, font, label, mono};
use super::theme;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use model::{Msg, Out};
use std::panic::catch_unwind;
use std::sync::mpsc;

pub const SCAN_MAX: usize = 50_000;
const ROW_H: f32 = 34.0;
const BAR_H: f32 = 37.0;

pub struct Ui {
    pub m: model::Model,
    inbox: Vec<Msg>,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    offset: f32,
    view_h: f32,
    shown_seq: u64,
}

impl Default for Ui {
    fn default() -> Ui {
        let (tx, rx) = mpsc::channel();
        Ui { m: model::Model::default(), inbox: vec![], tx, rx, offset: 0.0, view_h: 0.0, shown_seq: 0 }
    }
}

pub fn read_dirs(path: &str, scan_max: usize) -> Result<Vec<String>, String> {
    let it = std::fs::read_dir(path).map_err(|e| e.kind().to_string())?;
    let mut raw = vec![];
    for e in it.flatten() {
        if raw.len() >= scan_max {
            break;
        }
        let Ok(name) = e.file_name().into_string() else { continue };
        let dir = match e.file_type() {
            Ok(t) if t.is_dir() => true,
            Ok(t) if t.is_symlink() => std::fs::metadata(e.path()).map(|m| m.is_dir()).unwrap_or(false),
            _ => false,
        };
        raw.push((name, dir));
    }
    Ok(model::dirs_of(raw))
}

fn start_read(tx: &mpsc::Sender<Msg>, ctx: &egui::Context, path: &str, seq: u64) {
    let (tx2, ctx2, p2) = (tx.clone(), ctx.clone(), path.to_string());
    let job = move || {
        let read = catch_unwind(|| read_dirs(&p2, SCAN_MAX)).unwrap_or_else(|_| Err("panic".to_string()));
        let _ = tx2.send(Msg::Listed { seq, path: p2, read });
        super::frame_log::changed();
        ctx2.request_repaint();
    };
    if std::thread::Builder::new().name("folders".into()).spawn(job).is_err() {
        let _ = tx.send(Msg::Listed { seq, path: path.to_string(), read: read_dirs(path, SCAN_MAX) });
    }
}

impl Ui {
    fn apply(&mut self, ctx: &egui::Context, msg: Msg, sent: &mut Option<String>) {
        let (m, out) = model::update(std::mem::take(&mut self.m), msg);
        self.m = m;
        for o in out {
            match o {
                Out::Read { path, seq } => start_read(&self.tx, ctx, &path, seq),
                Out::Send(p) => *sent = Some(p),
            }
        }
    }

    pub fn open(&mut self, ctx: &egui::Context, start: &str) {
        let home = std::env::var("HOME").unwrap_or_default();
        let roots = model::roots(&home, |p| std::path::Path::new(p).is_dir());
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        self.inbox.clear();
        let mut sent = None;
        self.apply(ctx, Msg::Open { start: start.to_string(), home, roots }, &mut sent);
    }

    pub fn is_open(&self) -> bool {
        self.m.open
    }

    pub fn key(&mut self, nav: Nav) {
        self.inbox.push(Msg::Nav(nav));
    }

    pub fn walk(&mut self, w: Walk) {
        self.inbox.push(match w {
            Walk::Back => Msg::Back,
            Walk::Up => Msg::Up,
        });
    }

    pub fn close(&mut self) {
        self.inbox.push(Msg::Close);
    }

    pub fn answer(&mut self, r: Result<String, String>) {
        self.inbox.push(Msg::Answer(r));
    }

    pub fn show_over(&mut self, ctx: &egui::Context, id: &str) -> Option<String> {
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique(id)).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            widgets::modal(ui);
            self.show(ui, screen)
        })
        .inner
    }

    pub fn drain(&mut self, ctx: &egui::Context) -> Option<String> {
        let mut sent = None;
        let mut msgs: Vec<Msg> = self.rx.try_iter().collect();
        msgs.append(&mut self.inbox);
        for msg in msgs {
            self.apply(ctx, msg, &mut sent);
        }
        sent
    }

    pub fn show(&mut self, ui: &mut egui::Ui, screen: Rect) -> Option<String> {
        let ctx = ui.ctx().clone();
        let mut sent = self.drain(&ctx);
        if !self.m.open {
            return sent;
        }
        ui.allocate_rect(screen, Sense::CLICK);
        ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
        let size = vec2((screen.width() - 64.0).clamp(240.0, 820.0), (screen.height() - 64.0).clamp(200.0, 640.0));
        let b = Rect::from_center_size(screen.center(), size);
        ui.painter().rect_filled(b, 0.0, theme::PANEL);
        ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
        let r = b.shrink(16.0);
        let mut out = vec![];
        let head = Rect::from_min_size(r.min, vec2(r.width(), BAR_H));
        label(&*ui, head, model::TITLE_TEXT, theme::bold(18.0), theme::FG, Align2::LEFT_CENTER);
        let mut x = r.right();
        for (i, root) in self.m.roots.clone().iter().enumerate().rev() {
            let w = 28.0 + widgets::galley(&*ui, root, mono(14.0), theme::FG, f32::INFINITY).size().x;
            let rect = Rect::from_min_size(pos2(x - w, head.top()), vec2(w, BAR_H));
            let on = self.m.dir == *root;
            if button(ui, rect, root, &Look::default().size(14.0).on(on)).clicked() {
                out.push(Msg::Root(i));
            }
            x = rect.left() - 8.0;
        }
        let py = head.bottom() + 8.0;
        let mut px = r.left();
        for (text, on, msg) in [(model::BACK_TEXT, model::back_to(&self.m).is_some(), Msg::Back), (model::UP_TEXT, model::up_to(&self.m).is_some(), Msg::Up)] {
            let w = 28.0 + widgets::galley(&*ui, text, font(15.0), theme::FG, f32::INFINITY).size().x;
            let rect = Rect::from_min_size(pos2(px, py), vec2(w, BAR_H));
            if button(ui, rect, text, &Look::default().size(15.0).enabled(on)).clicked() {
                out.push(msg);
            }
            px = rect.right() + 8.0;
        }
        let pr = Rect::from_min_max(pos2(px, py), pos2(r.right(), py + BAR_H));
        let path_id = egui::Id::unique("folderpick_path");
        let editing = ui.memory(|m| m.has_focus(path_id));
        let room = pr.width() - 16.0;
        let mut typed = if editing { self.m.typed.clone() } else { tail_text(&self.m.typed, |t| widgets::galley(&*ui, t, mono(14.0), theme::FG, f32::INFINITY).size().x <= room) };
        let rsp = widgets::input(ui, "folderpick_path", pr, &mut typed, InputOpt { font: mono(14.0), ..Default::default() });
        if editing && typed != self.m.typed {
            out.push(Msg::Typed(typed));
        }
        if rsp.gained_focus() {
            if let Some(mut st) = egui::TextEdit::load_state(&ctx, path_id) {
                let end = egui::text::CCursor::new(self.m.typed.chars().count());
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                st.store(&ctx, path_id);
            }
            ctx.request_repaint();
        }
        if rsp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            out.push(Msg::Submit);
        }
        let by = r.bottom() - 40.0;
        let cw = 28.0 + widgets::galley(&*ui, model::CLOSE_TEXT, font(15.0), theme::FG, f32::INFINITY).size().x;
        let ow = 28.0 + widgets::galley(&*ui, model::CHOOSE_TEXT, font(15.0), theme::FG, f32::INFINITY).size().x + 24.0;
        let close = Rect::from_min_size(pos2(r.right() - cw, by), vec2(cw, 40.0));
        let choose = Rect::from_min_size(pos2(close.left() - 8.0 - ow, by), vec2(ow, 40.0));
        if !self.m.error.is_empty() {
            label(&*ui, Rect::from_min_max(pos2(r.left(), by), pos2(choose.left() - 12.0, by + 40.0)), &self.m.error, font(15.0), theme::ERROR, Align2::LEFT_CENTER);
        }
        if button(ui, choose, model::CHOOSE_TEXT, &Look::default().size(15.0).on(true).enabled(!self.m.sending)).clicked() {
            out.push(Msg::Choose);
        }
        if button(ui, close, model::CLOSE_TEXT, &Look::default().size(15.0)).clicked() {
            out.push(Msg::Close);
        }
        let list = Rect::from_min_max(pos2(r.left(), py + BAR_H + 8.0), pos2(r.right(), by - 8.0));
        ui.painter().rect_filled(list, 0.0, theme::BG);
        self.rows(ui, list, &mut out);
        for msg in out {
            self.apply(&ctx, msg, &mut sent);
        }
        sent
    }

    fn rows(&mut self, ui: &mut egui::Ui, list: Rect, out: &mut Vec<Msg>) {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut sa = egui::ScrollArea::vertical().id_salt("folderpick_list").auto_shrink([false, false]);
        if self.shown_seq != self.m.seq {
            self.shown_seq = self.m.seq;
            self.offset = 0.0;
            sa = sa.vertical_scroll_offset(0.0);
        }
        if std::mem::take(&mut self.m.scroll) {
            if let Some(y) = self.m.sel.and_then(|i| scroll_to(i, ROW_H, self.offset, self.view_h)) {
                sa = sa.vertical_scroll_offset(y);
            }
        }
        let sel = self.m.sel;
        let sent = model::sel_is_chosen(&self.m);
        let rows = &self.m.rows;
        let res = sa.show_rows(&mut child, ROW_H, rows.len(), |ui, range| {
            for i in range {
                let Some(e) = rows.get(i) else { break };
                let (rr, rsp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::CLICK);
                let on = sel == Some(i) && sent;
                if on {
                    ui.painter().rect_filled(rr, 0.0, theme::INV_BG);
                } else if sel == Some(i) || rsp.hovered() {
                    ui.painter().rect_filled(rr, 0.0, theme::HOVER);
                }
                let fg = if on { theme::INV_FG } else { theme::FG };
                label(ui, Rect::from_min_max(rr.min + vec2(12.0, 0.0), rr.max - vec2(8.0, 0.0)), e, font(15.0), fg, Align2::LEFT_CENTER);
                if rsp.clicked() {
                    out.push(Msg::Select(i));
                }
                if rsp.double_clicked() {
                    out.push(Msg::Activate(i));
                }
            }
        });
        self.offset = res.state.clamped_offset().y;
        self.view_h = res.inner_rect.height();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_folders_of_a_real_folder() {
        let data = format!("{}/tests/data", env!("CARGO_MANIFEST_DIR"));
        let dirs = read_dirs(&data, SCAN_MAX).unwrap();
        assert!(!dirs.is_empty());
        assert!(dirs.iter().all(|d| std::path::Path::new(&data).join(d).is_dir() && !d.starts_with('.')), "{dirs:?}");
        assert!(read_dirs(&format!("{data}/없는 폴더"), SCAN_MAX).is_err());
        assert!(read_dirs("/dev/null", SCAN_MAX).is_err());
    }

    #[test]
    fn thread_answers_through_the_channel() {
        let ctx = egui::Context::default();
        let mut u = Ui::default();
        let data = format!("{}/tests/data", env!("CARGO_MANIFEST_DIR"));
        u.open(&ctx, &data);
        assert!(u.is_open() && u.m.loading);
        let msg = u.rx.recv_timeout(std::time::Duration::from_secs(20)).expect("읽는 스레드의 답");
        u.inbox.push(msg);
        assert_eq!(u.drain(&ctx), None);
        assert!(!u.m.loading && !u.m.rows.is_empty());
        u.close();
        u.drain(&ctx);
        assert!(!u.is_open());
    }
}
