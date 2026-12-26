//! 사진 파일을 고르는 창.
//! 폴더는 따로 도는 스레드가 읽고, 목록과 버튼을 그린다.

#[path = "filepick_model.rs"]
pub mod model;

use super::keys::Nav;
use super::records::widgets::{self, InputOpt, Look, button, font, label, mono};
use super::theme;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use model::{Listing, Msg, Out, Read};
use std::panic::catch_unwind;
use std::sync::mpsc;

pub const SCAN_MAX: usize = 50_000;
const ROW_H: f32 = 34.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Picked(String),
    Cancel,
}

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

pub fn why(kind: std::io::ErrorKind) -> String {
    match kind {
        std::io::ErrorKind::NotFound => "그런 폴더나 파일이 없습니다".to_string(),
        std::io::ErrorKind::PermissionDenied => "이 폴더를 볼 권한이 없습니다".to_string(),
        k => format!("폴더를 읽지 못했습니다 ({k})"),
    }
}

pub fn read_path(path: &str, scan_max: usize) -> Read {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return Read::Failed(why(e.kind())),
    };
    if meta.is_file() {
        return Read::File;
    }
    if !meta.is_dir() {
        return Read::Failed("폴더나 사진 파일이 아닙니다".to_string());
    }
    let it = match std::fs::read_dir(path) {
        Ok(it) => it,
        Err(e) => return Read::Failed(why(e.kind())),
    };
    let (mut rows, mut cut) = (vec![], false);
    for e in it.flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        if name.starts_with('.') {
            continue;
        }
        let dir = match e.file_type() {
            Ok(t) if t.is_dir() => true,
            Ok(t) if t.is_symlink() => std::fs::metadata(e.path()).map(|m| m.is_dir()).unwrap_or(false),
            _ => false,
        };
        if !model::wanted(&name, dir) {
            continue;
        }
        if rows.len() >= scan_max {
            cut = true;
            break;
        }
        rows.push((name, dir));
    }
    model::read_of(rows, cut)
}

fn start_read(tx: &mpsc::Sender<Msg>, ctx: &egui::Context, path: &str, seq: u64) {
    let (tx2, ctx2, p2) = (tx.clone(), ctx.clone(), path.to_string());
    let job = move || {
        let read = catch_unwind(|| read_path(&p2, SCAN_MAX)).unwrap_or_else(|_| Read::Failed("폴더를 읽지 못했습니다".to_string()));
        let _ = tx2.send(Msg::Listed { seq, path: p2, read });
        super::frame_log::changed();
        ctx2.request_repaint();
    };
    if std::thread::Builder::new().name("folder".into()).spawn(job).is_err() {
        let _ = tx.send(Msg::Listed { seq, path: path.to_string(), read: read_path(path, SCAN_MAX) });
    }
}

fn first_dir(home: &str) -> String {
    let scripted = std::env::var("SCREW_PICK_DIR").unwrap_or_default();
    model::start_dir(&scripted, home)
}

impl Ui {
    fn apply(&mut self, ctx: &egui::Context, msg: Msg, done: &mut Option<Done>) {
        let (m, out) = model::update(std::mem::take(&mut self.m), msg);
        self.m = m;
        for o in out {
            match o {
                Out::Read { path, seq } => start_read(&self.tx, ctx, &path, seq),
                Out::Pick(p) => *done = Some(Done::Picked(p)),
            }
        }
    }

    pub fn open(&mut self, ctx: &egui::Context) {
        let home = std::env::var("HOME").unwrap_or_default();
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        self.inbox.clear();
        let mut done = None;
        self.apply(ctx, Msg::Open { start: first_dir(&home), home }, &mut done);
    }

    pub fn key(&mut self, nav: Nav) {
        self.inbox.push(Msg::Nav(nav));
    }

    pub fn show_over(&mut self, ctx: &egui::Context, id: &str) -> Option<Done> {
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique(id)).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            widgets::modal(ui);
            self.show(ui, screen)
        })
        .inner
    }

    pub fn show(&mut self, ui: &mut egui::Ui, screen: Rect) -> Option<Done> {
        let ctx = ui.ctx().clone();
        let mut done = None;
        let mut msgs: Vec<Msg> = self.rx.try_iter().collect();
        msgs.append(&mut self.inbox);
        for msg in msgs {
            self.apply(&ctx, msg, &mut done);
        }
        ui.allocate_rect(screen, Sense::CLICK);
        ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
        let size = vec2((screen.width() - 64.0).clamp(240.0, 820.0), (screen.height() - 64.0).clamp(200.0, 640.0));
        let b = Rect::from_center_size(screen.center(), size);
        ui.painter().rect_filled(b, 0.0, theme::PANEL);
        ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, theme::DIM), StrokeKind::Inside);
        let r = b.shrink(16.0);
        let mut out = vec![];
        label(&*ui, Rect::from_min_size(r.min, vec2(r.width(), 28.0)), "사진 파일 고르기", theme::bold(18.0), theme::FG, Align2::LEFT_CENTER);
        let py = r.top() + 28.0 + 8.0;
        let uw = 28.0 + widgets::galley(&*ui, "위로", font(15.0), theme::FG, f32::INFINITY).size().x;
        let can_up = model::parent(&self.m.dir).is_some();
        if button(ui, Rect::from_min_size(pos2(r.left(), py), vec2(uw, 37.0)), "위로", &Look::default().size(15.0).enabled(can_up)).clicked() {
            out.push(Msg::Up);
        }
        let pr = Rect::from_min_max(pos2(r.left() + uw + 8.0, py), pos2(r.right(), py + 37.0));
        let path_id = egui::Id::unique("filepick_path");
        let editing = ui.memory(|m| m.has_focus(path_id));
        let room = pr.width() - 16.0;
        let mut typed = if editing { self.m.typed.clone() } else { model::tail_text(&self.m.typed, |t| widgets::galley(&*ui, t, mono(14.0), theme::FG, f32::INFINITY).size().x <= room) };
        let rsp = widgets::input(ui, "filepick_path", pr, &mut typed, InputOpt { font: mono(14.0), hint: "폴더나 사진 파일의 경로".into(), ..Default::default() });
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
        let cw = 28.0 + widgets::galley(&*ui, "취소 (Esc)", font(15.0), theme::FG, f32::INFINITY).size().x;
        let ow = 28.0 + widgets::galley(&*ui, "열기", font(15.0), theme::FG, f32::INFINITY).size().x + 24.0;
        let cancel = Rect::from_min_size(pos2(r.right() - cw, by), vec2(cw, 40.0));
        let open = Rect::from_min_size(pos2(cancel.left() - 8.0 - ow, by), vec2(ow, 40.0));
        let failed = matches!(self.m.listing, Listing::Failed(_));
        label(&*ui, Rect::from_min_max(pos2(r.left(), by), pos2(open.left() - 12.0, by + 40.0)), &model::status(&self.m.listing), font(13.0), if failed { theme::FG } else { theme::MUTED }, Align2::LEFT_CENTER);
        if button(ui, open, "열기", &Look::default().size(15.0).on(self.m.sel.is_some()).enabled(self.m.sel.is_some())).clicked() {
            out.push(Msg::OpenSelected);
        }
        if button(ui, cancel, "취소 (Esc)", &Look::default().size(15.0)).clicked() {
            done = Some(Done::Cancel);
        }
        let list = Rect::from_min_max(pos2(r.left(), py + 37.0 + 8.0), pos2(r.right(), by - 8.0));
        ui.painter().rect_filled(list, 0.0, theme::BG);
        self.rows(ui, list, &mut out);
        for msg in out {
            self.apply(&ctx, msg, &mut done);
        }
        done
    }

    fn rows(&mut self, ui: &mut egui::Ui, list: Rect, out: &mut Vec<Msg>) {
        let Listing::Ready { rows, .. } = &self.m.listing else { return };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut sa = egui::ScrollArea::vertical().id_salt("filepick_list").auto_shrink([false, false]);
        if self.shown_seq != self.m.seq {
            self.shown_seq = self.m.seq;
            self.offset = 0.0;
            sa = sa.vertical_scroll_offset(0.0);
        }
        if std::mem::take(&mut self.m.scroll) {
            if let Some(y) = self.m.sel.and_then(|i| model::scroll_to(i, ROW_H, self.offset, self.view_h)) {
                sa = sa.vertical_scroll_offset(y);
            }
        }
        let sel = self.m.sel;
        let res = sa.show_rows(&mut child, ROW_H, rows.len(), |ui, range| {
            for i in range {
                let Some(e) = rows.get(i) else { break };
                let (rr, rsp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::CLICK);
                let on = sel == Some(i);
                if on {
                    ui.painter().rect_filled(rr, 0.0, theme::INV_BG);
                } else if rsp.hovered() {
                    ui.painter().rect_filled(rr, 0.0, theme::HOVER);
                }
                let (fg, dim) = if on { (theme::INV_FG, theme::INV_FG) } else { (theme::FG, theme::MUTED) };
                if e.dir {
                    label(ui, Rect::from_min_size(rr.min + vec2(10.0, 0.0), vec2(44.0, ROW_H)), "폴더", font(13.0), dim, Align2::LEFT_CENTER);
                }
                label(ui, Rect::from_min_max(rr.min + vec2(60.0, 0.0), rr.max - vec2(8.0, 0.0)), &e.name, font(15.0), fg, Align2::LEFT_CENTER);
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
    use model::Entry;

    fn data() -> String {
        format!("{}/tests/data", env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn reads_a_real_folder_sorted_and_filtered() {
        let Read::Dir { rows, more } = read_path(&data(), SCAN_MAX) else { panic!("폴더로 읽혀야 한다") };
        assert!(!more);
        assert!(rows.contains(&Entry { name: "angle_자름_63.jpg".into(), dir: false }), "{rows:?}");
        assert!(rows.contains(&Entry { name: "angle_자름_42.png".into(), dir: false }));
        assert!(rows.iter().any(|e| e.dir), "하위 폴더가 보인다");
        assert!(rows.iter().all(|e| e.dir || model::is_image(&e.name)), "사진이 아닌 파일은 빠진다");
        assert!(rows.iter().all(|e| !e.name.starts_with('.')));
        let first_file = rows.iter().position(|e| !e.dir).unwrap_or(rows.len());
        assert!(rows.iter().skip(first_file).all(|e| !e.dir));
        assert!(rows.windows(2).all(|w| w[0].dir != w[1].dir || model::natural_cmp(&w[0].name, &w[1].name) != std::cmp::Ordering::Greater));
    }

    #[test]
    fn scan_limit_cuts_and_says_so() {
        let Read::Dir { rows, more } = read_path(&data(), 2) else { panic!("폴더로 읽혀야 한다") };
        assert_eq!(rows.len(), 2);
        assert!(more, "한도에서 그만두면 다 보이지 않는다고 알린다");
        let Read::Dir { rows, more } = read_path(&data(), 0) else { panic!("폴더로 읽혀야 한다") };
        assert!(rows.is_empty() && more);
    }

    #[test]
    fn a_file_a_missing_path_and_a_device_are_told_apart() {
        assert_eq!(read_path(&format!("{}/angle_자름_63.jpg", data()), SCAN_MAX), Read::File);
        assert_eq!(read_path(&format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR")), SCAN_MAX), Read::File);
        assert_eq!(read_path(&format!("{}/없는 폴더", data()), SCAN_MAX), Read::Failed("그런 폴더나 파일이 없습니다".into()));
        assert_eq!(read_path("", SCAN_MAX), Read::Failed("그런 폴더나 파일이 없습니다".into()));
        assert_eq!(read_path("/dev/null", SCAN_MAX), Read::Failed("폴더나 사진 파일이 아닙니다".into()));
    }

    #[test]
    fn unreadable_folder_gives_the_reason() {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(why(std::io::ErrorKind::PermissionDenied), "이 폴더를 볼 권한이 없습니다");
        assert_eq!(why(std::io::ErrorKind::NotFound), "그런 폴더나 파일이 없습니다");
        assert!(why(std::io::ErrorKind::TimedOut).starts_with("폴더를 읽지 못했습니다 ("));
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/gui_c/잠근 폴더 {}", std::process::id()));
        let unlock = |d: &std::path::Path| std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
        let _ = unlock(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("면 1.jpg"), b"x").unwrap();
        let path = dir.to_string_lossy().into_owned();
        assert!(matches!(read_path(&path, SCAN_MAX), Read::Dir { rows, .. } if rows.len() == 1), "잠그기 전에는 읽힌다");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let got = read_path(&path, SCAN_MAX);
        unlock(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let _ = dir.parent().map(std::fs::remove_dir);
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("건너뜀: root 로 돌려서 권한 없는 폴더를 만들 수 없다 (unreadable_folder_gives_the_reason)");
        } else {
            assert_eq!(got, Read::Failed("이 폴더를 볼 권한이 없습니다".into()));
        }
    }

    #[test]
    fn thread_answers_through_the_channel() {
        let ctx = egui::Context::default();
        let mut u = Ui::default();
        let mut done = None;
        u.apply(&ctx, Msg::Open { start: data(), home: "/".into() }, &mut done);
        assert_eq!(u.m.listing, Listing::Loading, "답이 올 때까지 읽는 중");
        let msg = u.rx.recv_timeout(std::time::Duration::from_secs(20)).expect("읽는 스레드의 답");
        u.apply(&ctx, msg, &mut done);
        assert!(matches!(&u.m.listing, Listing::Ready { rows, .. } if !rows.is_empty()));
        assert_eq!(done, None);
        u.apply(&ctx, Msg::Nav(Nav::Down), &mut done);
        u.apply(&ctx, Msg::Nav(Nav::Open), &mut done);
        assert_eq!(u.m.listing, Listing::Loading);
        assert!(u.m.dir.starts_with(&data()) && u.m.dir.len() > data().len(), "{}", u.m.dir);
    }
}
