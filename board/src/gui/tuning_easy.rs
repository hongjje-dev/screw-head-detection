//! 쉬운 튜닝 화면을 그린다.
//! 큰 카메라 화면, 상태 점, 자동 튜닝 버튼이 있다.

use super::model::{self, Easy, EasyButtons, Msg};
use crate::gui::inspect::{layout as cam, view};
use crate::gui::records::widgets::{self, Look, button, font, label};
use crate::gui::{Action, Frame, UiState, theme};
use crate::tuning_fit::Dot;
use eframe::egui::{self, Align2, Color32, Rect, Stroke, pos2, vec2};

const BASE_H: f32 = 1064.0;
const MIN_SCALE: f32 = 0.6;
const HEAD_H: f32 = 52.0;
const PAD: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lay {
    pub k: f32,
    pub head: Rect,
    pub close: Rect,
    pub pic: Rect,
    pub panel: Rect,
    pub dots: Rect,
    pub slot: Rect,
    pub big: Rect,
    pub undo: Rect,
    pub expert: Rect,
}

pub fn layout(area: Rect) -> Lay {
    let k = (area.height() / BASE_H).clamp(MIN_SCALE, 1.0);
    let gap = theme::GAP;
    let head = Rect::from_min_size(area.min, vec2(area.width(), (HEAD_H * k).max(40.0).min(area.height())));
    let close_w = 140.0f32.min(area.width() * 0.3);
    let close = Rect::from_min_max(pos2(head.right() - 8.0 - close_w, head.top() + 8.0), pos2(head.right() - 8.0, head.bottom() - 8.0));
    let pad = PAD * k;
    let (dots_h, slot_h, big_h, row_h) = ((40.0 * k).max(26.0), (22.0 * k).max(16.0), (68.0 * k).max(42.0), (40.0 * k).max(30.0));
    let (g1, g2) = (6.0 * k, 12.0 * k);
    let panel_h = pad + dots_h + g1 + slot_h + g1 + big_h + g2 + row_h + pad;
    let body_top = (head.bottom() + gap).min(area.bottom());
    let panel = Rect::from_min_max(pos2(area.left(), (area.bottom() - panel_h).max(body_top)), area.max);
    let pic = Rect::from_min_max(pos2(area.left(), body_top), pos2(area.right(), (panel.top() - gap).max(body_top)));
    let inner = Rect::from_min_max(pos2(panel.left() + pad, panel.top() + pad), pos2(panel.right() - pad, panel.bottom() - pad));
    let dots = Rect::from_min_size(inner.min, vec2(inner.width(), dots_h));
    let slot = Rect::from_min_size(pos2(inner.left(), dots.bottom() + g1), vec2(inner.width(), slot_h));
    let big_w = (area.width() * 0.36).clamp(240.0, 700.0).min(inner.width());
    let big = Rect::from_min_size(pos2(inner.center().x - big_w / 2.0, slot.bottom() + g1), vec2(big_w, big_h));
    let row_w = (170.0 * k).max(120.0).min((inner.width() - gap) / 2.0);
    let row_top = big.bottom() + g2;
    let undo = Rect::from_min_size(pos2(inner.left(), row_top), vec2(row_w, row_h));
    let expert = Rect::from_min_size(pos2(inner.right() - row_w, row_top), vec2(row_w, row_h));
    Lay { k, head, close, pic, panel, dots, slot, big, undo, expert }
}

pub fn dot_cells(l: &Lay) -> [Rect; 3] {
    let cell_w = (300.0 * l.k).max(170.0).min(l.dots.width() / 3.0);
    let left = l.dots.center().x - 1.5 * cell_w;
    std::array::from_fn(|i| Rect::from_min_size(pos2(left + i as f32 * cell_w, l.dots.top()), vec2(cell_w, l.dots.height())))
}

pub fn dot_color(d: Dot) -> Color32 {
    match d {
        Dot::Green => theme::NORMAL,
        Dot::Yellow => theme::NONE,
        Dot::Red => theme::ERROR,
        Dot::Grey => theme::DIM,
    }
}

fn text_w(ui: &egui::Ui, text: &str, f: egui::FontId) -> f32 {
    widgets::galley(ui, text, f, theme::FG, f32::INFINITY).size().x
}

pub fn show(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let mut acts = vec![];
    let mut tick = vec![Msg::EasyTick(f.now)];
    if view::holding(f.st) && !s.inspect.capturing {
        tick.push(Msg::EasyHeld(f.now));
    }
    super::apply(&mut s.tune, tick, &mut acts);
    let l = layout(ui.available_rect_before_wrap());
    let (cam_ok, cam_text) = view::camera_label(f.st, f.backend.cam_name().as_deref());
    let e = &s.tune.m.easy;
    let b = model::easy_buttons(e, cam_ok);
    let mut out = vec![];
    ui.painter().rect_filled(l.head, 0.0, theme::PANEL);
    ui.painter().rect_filled(l.panel, 0.0, theme::PANEL);
    picture(ui, l.pic, e, f);
    dots(ui, &l, e, f.st);
    slot(ui, &l, e, &b);
    let mut big = Look::default().size((26.0 * l.k).max(18.0)).on(b.start && b.fit).enabled(b.fit);
    big.font = theme::bold(big.font.size);
    if button(ui, l.big, b.fit_text, &big).clicked() {
        out.push(Msg::EasyFit);
    }
    let row = Look::default().size((16.0 * l.k).max(14.0));
    if button(ui, l.undo, model::EASY_UNDO_TEXT, &row.clone().enabled(b.undo)).clicked() {
        out.push(Msg::EasyUndo);
    }
    if button(ui, l.expert, model::EASY_EXPERT_TEXT, &row.clone().enabled(b.expert)).clicked() {
        out.push(Msg::EasyExpert);
    }
    header(ui, &l, cam_ok, &cam_text, &b, &mut out);
    super::apply(&mut s.tune, out, &mut acts);
    acts
}

fn header(ui: &mut egui::Ui, l: &Lay, cam_ok: bool, cam_text: &str, b: &EasyButtons, out: &mut Vec<Msg>) {
    let r = l.head;
    if button(ui, l.close, model::EASY_CLOSE_TEXT, &Look::default().size(15.0).enabled(b.close)).clicked() {
        out.push(Msg::Close);
    }
    let x0 = r.left() + PAD;
    let room = (l.close.left() - 12.0 - x0).max(0.0);
    let tw = text_w(ui, model::EASY_TITLE, theme::bold(20.0)).min(room);
    label(ui, Rect::from_min_max(pos2(x0, r.top()), pos2(x0 + tw, r.bottom())), model::EASY_TITLE, theme::bold(20.0), theme::FG, Align2::LEFT_CENTER);
    let dot = pos2(x0 + tw + 30.0, r.center().y);
    let text_r = Rect::from_min_max(pos2(dot.x + 14.0, r.top()), pos2(l.close.left() - 12.0, r.bottom()));
    if text_r.width() > 0.0 {
        ui.painter().circle_filled(dot, 6.0, if cam_ok { theme::NORMAL } else { theme::ERROR });
        label(ui, text_r, cam_text, font(15.0), theme::FG, Align2::LEFT_CENTER);
    }
}

fn paint_ops(p: &egui::Painter, ops: &[cam::Op]) {
    let c = |v: [u8; 3]| Color32::from_rgb(v[0], v[1], v[2]);
    for op in ops {
        match op {
            cam::Op::Ring { center, radius, width, rgb } => {
                p.circle_stroke(*center, *radius, Stroke::new(*width, c(*rgb)));
            }
            cam::Op::Seg { a, b, width, rgb } => {
                p.line_segment([*a, *b], Stroke::new(*width, c(*rgb)));
            }
            cam::Op::Fill { rect, rgb } => {
                p.rect_filled(*rect, 0.0, c(*rgb));
            }
            cam::Op::Text { pos, size, text, rgb, top } => {
                p.text(*pos, if *top { Align2::LEFT_TOP } else { Align2::LEFT_BOTTOM }, text, theme::bold(size.max(1.0)), c(*rgb));
            }
        }
    }
}

fn picture(ui: &mut egui::Ui, r: Rect, e: &Easy, f: &mut Frame) {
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
    if let Some(c) = model::easy_shown(e).filter(|c| c.w > 0) {
        paint_ops(&p, &cam::shape_ops(&c.shapes, ir.min, ir.width() / c.w as f32));
    }
}

fn dots(ui: &egui::Ui, l: &Lay, e: &Easy, st: &crate::store::Py) {
    let items = model::easy_dots(model::easy_shown(e));
    let lines = crate::recognize::lines_on(st);
    let size = (20.0 * l.k).max(15.0);
    let rad = (9.0 * l.k).max(6.5);
    let gap = 12.0 * l.k;
    let p = ui.painter();
    for ((d, text), cell) in items.iter().zip(dot_cells(l)).take(if lines { 3 } else { 2 }) {
        let cell = if lines { cell } else { cell.translate(vec2(cell.width() / 2.0, 0.0)) };
        let tw = text_w(ui, text, font(size)).min((cell.width() - 2.0 * rad - gap).max(0.0));
        let x = cell.center().x - (2.0 * rad + gap + tw) / 2.0;
        p.circle_filled(pos2(x + rad, cell.center().y), rad, dot_color(*d));
        label(ui, Rect::from_min_max(pos2(x + 2.0 * rad + gap, cell.top()), pos2(x + 2.0 * rad + gap + tw + 1.0, cell.bottom())), text, font(size), theme::FG, Align2::LEFT_CENTER);
    }
}

fn slot(ui: &egui::Ui, l: &Lay, e: &Easy, b: &EasyButtons) {
    if let Some(frac) = b.bar {
        let bar = Rect::from_center_size(l.slot.center(), vec2(l.big.width(), (8.0 * l.k).max(6.0)));
        ui.painter().rect_filled(bar, 0.0, theme::HOVER);
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height())), 0.0, theme::INV_BG);
    } else if !e.err.is_empty() {
        label(ui, l.slot, &e.err, font((15.0 * l.k).max(13.0)), theme::ERROR, Align2::CENTER_CENTER);
    }
}

#[cfg(test)]
mod tests {
    use super::model::Run;
    use super::*;
    use crate::gui::fake::Fake;
    use crate::gui::{Backend, Reply, Textures, View};
    use crate::store::{Py, loads};
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    struct Canned {
        fake: Fake,
        replies: Vec<(&'static str, String)>,
        seen: Mutex<Vec<String>>,
        holding: bool,
    }

    impl Backend for Canned {
        fn state(&self) -> std::sync::Arc<Py> {
            let st = self.fake.state();
            match (&*st, self.holding) {
                (Py::Dict(d), true) => std::sync::Arc::new(Py::Dict(d.clone().with("holding", Py::Bool(true)))),
                _ => st,
            }
        }
        fn act(&self, a: &Action) -> Py {
            self.seen.lock().unwrap().push(a.path.clone());
            match self.replies.iter().find(|(p, _)| *p == a.path) {
                Some((_, json)) => loads(json).unwrap(),
                None => loads(r#"{"ok": true}"#).unwrap(),
            }
        }
        fn bytes(&self, p: &str) -> Option<Vec<u8>> {
            self.fake.bytes(p)
        }
        fn view(&self) -> View {
            self.fake.view()
        }
        fn cam_name(&self) -> Option<String> {
            Some("Basler a2A2048-114ucBAS".into())
        }
    }

    const STATE_IDLE: &str = r#"{"ok": true, "running": false, "phase": "idle", "done": 0, "total": 0, "outcome": null, "undo": true}"#;
    const STATE_RUN: &str = r#"{"ok": true, "running": true, "phase": "fit", "done": 6, "total": 12, "outcome": null, "undo": true}"#;
    const CHECK_GOOD: &str = r#"{"ok": true, "found": 6, "expected": 6, "missing": 0, "read": 6, "unread": 0, "clipped": 0.4, "w": 1024, "h": 768,
        "shapes": [{"op": "circle", "center": [512, 384], "radius": 20, "color": [255, 200, 80], "thickness": 4}], "undo": true}"#;

    fn scene(name: &str, replies: Vec<(&'static str, &str)>) -> Canned {
        let fake = Fake::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gui_a/scenes").join(name)).unwrap();
        Canned { fake, replies: replies.into_iter().map(|(p, j)| (p, j.to_string())).collect(), seen: Mutex::new(vec![]), holding: false }
    }

    fn good() -> Canned {
        scene("preview", vec![(model::EASY_STATE, STATE_IDLE), (model::EASY_CHECK, CHECK_GOOD)])
    }

    enum In {
        Click(egui::Pos2),
        Key(egui::Key),
        Request,
    }

    fn run(b: &Canned, size: (f32, f32), s: UiState, ins: &[In]) -> (Vec<String>, UiState) {
        let ctx = egui::Context::default();
        theme::style(&ctx);
        let mut tex = Textures::default();
        let mut s = s;
        let mut texts = vec![];
        let t0 = Instant::now();
        let frames = 3 + ins.len() * 2 + 2;
        for i in 0..frames {
            let st = b.state();
            tex.begin_frame();
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1));
            let mut events = vec![];
            let step = if i >= 3 { ins.get((i - 3) / 2) } else { None };
            let first = i >= 3 && (i - 3) % 2 == 0;
            match step {
                Some(In::Click(p)) if first => events = vec![egui::Event::PointerMoved(*p), egui::Event::PointerButton { pos: *p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }],
                Some(In::Click(p)) => events = vec![egui::Event::PointerButton { pos: *p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }, egui::Event::PointerGone],
                Some(In::Key(k)) if first => events = vec![egui::Event::Key { key: *k, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }],
                Some(In::Key(k)) => events = vec![egui::Event::Key { key: *k, physical_key: None, pressed: false, repeat: false, modifiers: Default::default() }],
                Some(In::Request) if first => crate::gui::tuning::request_open(&ctx),
                _ => {}
            }
            let raw = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut acts = vec![];
            let out = ctx.run_ui(raw, |ui| {
                let mut f = Frame { st: &st, backend: b, tex: &mut tex, now: t0 + Duration::from_millis(400 * i as u64) };
                acts.extend(crate::gui::draw(ui, &mut s, &mut f));
            });
            for a in acts {
                let body = b.act(&a);
                crate::gui::tuning::on_reply(&mut s, &Reply { action: a, body });
            }
            texts.clear();
            fn walk(sh: &egui::Shape, texts: &mut Vec<String>) {
                match sh {
                    egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, texts)),
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        }
        (texts, s)
    }

    fn opened() -> UiState {
        let mut s = UiState::default();
        let _ = crate::gui::tuning::open_easy(&mut s);
        s
    }

    fn opened_on(b: &Canned) -> UiState {
        let mut s = UiState::default();
        for a in crate::gui::tuning::open_easy(&mut s) {
            let body = b.act(&a);
            crate::gui::tuning::on_reply(&mut s, &Reply { action: a, body });
        }
        s
    }

    const FULL: (f32, f32) = (1920.0, 1080.0);

    fn lay(size: (f32, f32)) -> Lay {
        layout(Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1)).shrink(theme::GAP))
    }

    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    #[test]
    fn the_screen_shows_names_only() {
        let b = good();
        let (texts, s) = run(&b, FULL, opened_on(&b), &[]);
        let want = ["카메라 튜닝", "연결됨 · Basler a2A2048-114ucBAS", "닫기", "빛 반사", "나사 6/6", "선 6/6", "자동 튜닝", "되돌리기", "고급"];
        assert_eq!(sorted(texts.clone()), sorted(want.iter().map(|t| t.to_string()).collect()), "{texts:?}");
        assert!(s.tune.m.easy.on && crate::gui::tuning::is_open(&s));
        assert_eq!(b.seen.lock().unwrap()[..3], [model::EASY_RELEASE, model::EASY_STATE, model::EASY_CHECK], "열 때: 고정 풀기, 상태, 검사");
        assert!(!b.seen.lock().unwrap().iter().any(|p| p == "/api/tuning/files"), "고급 화면의 요청은 보내지 않는다");
    }

    #[test]
    fn a_capture_result_held_while_opening_is_released_once_the_capture_has_ended() {
        let mut b = good();
        b.holding = true;
        let mut s0 = opened();
        s0.inspect.capturing = true;
        let (_, mut s) = run(&b, FULL, s0, &[]);
        assert!(s.tune.m.easy.on);
        assert!(!b.seen.lock().unwrap().iter().any(|p| p == model::EASY_RELEASE), "찍는 중에는 풀기를 보내지 않는다: {:?}", b.seen.lock().unwrap());
        s.inspect.capturing = false;
        b.seen.lock().unwrap().clear();
        let (_, s) = run(&b, FULL, s, &[]);
        let n = b.seen.lock().unwrap().iter().filter(|p| *p == model::EASY_RELEASE).count();
        assert!((1..=2).contains(&n), "{n}: {:?}", b.seen.lock().unwrap());
        assert_eq!(s.tune.m.easy.run, Run::Idle);
        b.holding = false;
        b.seen.lock().unwrap().clear();
        let _ = run(&b, FULL, s, &[]);
        assert!(!b.seen.lock().unwrap().iter().any(|p| p == model::EASY_RELEASE));
    }

    #[test]
    fn the_settings_button_no_longer_opens_the_easy_screen() {
        let b = good();
        let (texts, s) = run(&b, FULL, UiState { drawer: true, ..UiState::default() }, &[In::Request]);
        assert!(crate::gui::tuning::is_open(&s) && s.tune.one.open && !s.tune.m.open && !s.tune.m.easy.on && !s.drawer, "서랍이 닫히고 한 화면 튜닝이 열린다");
        assert!(texts.iter().any(|t| t == "자동 튜닝") && !texts.iter().any(|t| t == "고급" || t.contains("지금 튜닝")), "{texts:?}");
    }

    #[test]
    fn no_check_yet_shows_grey_names_without_numbers() {
        let b = scene("preview", vec![(model::EASY_CHECK, r#"{"error": "모델이 준비되지 않았습니다"}"#)]);
        let (texts, s) = run(&b, FULL, opened_on(&b), &[]);
        for t in ["빛 반사", "나사", "선", "자동 튜닝"] {
            assert!(texts.iter().any(|x| x == t), "{t} 없음: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t.contains("모델이")), "누르지 않은 검사의 거절 글은 띄우지 않는다: {texts:?}");
        assert!(s.tune.m.easy.check.is_none() && !s.tune.m.easy.undo);
    }

    #[test]
    fn a_running_fit_shows_stop_and_locks_close_expert_undo_and_escape() {
        let b = scene("preview", vec![(model::EASY_STATE, STATE_RUN), (model::EASY_CHECK, r#"{"error": "자동 튜닝 중입니다. 끝나거나 멈춘 뒤에 다시 해 주세요"}"#)]);
        let l = lay(FULL);
        let (texts, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.close.center()), In::Click(l.expert.center()), In::Click(l.undo.center()), In::Key(egui::Key::Escape)]);
        assert!(texts.iter().any(|t| t == "멈춤") && !texts.iter().any(|t| t == "자동 튜닝"), "{texts:?}");
        assert!(crate::gui::tuning::is_open(&s) && s.tune.m.easy.on, "닫기, 고급, Esc 를 눌러도 그대로다");
        assert_eq!(s.tune.m.easy.run, Run::Running);
        assert!((s.tune.m.easy.bar.frac - 0.5).abs() < 1e-6);
        let seen = b.seen.lock().unwrap().clone();
        assert!(!seen.iter().any(|p| p == model::EASY_UNDO || p == "/api/tuning/files"), "{seen:?}");
        assert!(seen.iter().filter(|p| *p == model::EASY_STATE).count() >= 3, "도는 동안 상태를 거듭 묻는다: {seen:?}");
        assert_eq!(seen.iter().filter(|p| *p == model::EASY_CHECK).count(), 1, "도는 동안 검사는 보내지 않는다: {seen:?}");
        let b = scene("preview", vec![(model::EASY_STATE, STATE_RUN)]);
        let (_, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.big.center())]);
        assert!(b.seen.lock().unwrap().iter().any(|p| p == model::EASY_STOP));
        assert_eq!(s.tune.m.easy.run, Run::Stopping);
    }

    #[test]
    fn the_big_button_starts_and_a_refusal_shows_its_reason() {
        let b = good();
        let l = lay(FULL);
        let (_, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.big.center())]);
        assert!(b.seen.lock().unwrap().iter().any(|p| p == model::EASY_START));
        assert_eq!(s.tune.m.easy.run, Run::Idle, "가짜 상태 답이 쉬는 중이라 곧 끝난 것으로 본다");
        let b = scene("preview", vec![(model::EASY_STATE, STATE_IDLE), (model::EASY_CHECK, CHECK_GOOD), (model::EASY_START, r#"{"error": "모델이 준비되지 않았습니다"}"#)]);
        let (texts, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.big.center())]);
        assert!(texts.iter().any(|t| t == "모델이 준비되지 않았습니다") && texts.iter().any(|t| t == "자동 튜닝"), "{texts:?}");
        assert_eq!(s.tune.m.easy.run, Run::Idle);
    }

    #[test]
    fn undo_sends_and_is_off_without_a_previous_block() {
        let b = good();
        let l = lay(FULL);
        let (_, _) = run(&b, FULL, opened_on(&b), &[In::Click(l.undo.center())]);
        assert_eq!(b.seen.lock().unwrap().iter().filter(|p| *p == model::EASY_UNDO).count(), 1);
        let b = scene("preview", vec![(model::EASY_STATE, r#"{"ok": true, "running": false, "undo": false}"#)]);
        let (_, _) = run(&b, FULL, opened_on(&b), &[In::Click(l.undo.center())]);
        assert!(!b.seen.lock().unwrap().iter().any(|p| p == model::EASY_UNDO), "앞 저장값이 없으면 눌리지 않는다");
    }

    #[test]
    fn expert_opens_the_old_screen_and_escape_comes_back_then_closes() {
        let b = good();
        let l = lay(FULL);
        let (texts, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.expert.center())]);
        assert!(crate::gui::tuning::is_open(&s) && !s.tune.m.easy.on && s.tune.m.easy.under);
        assert!(texts.iter().any(|t| t == "닫기 (Esc)") && !texts.iter().any(|t| t == "자동 튜닝"), "지금까지의 화면: {texts:?}");
        assert!(b.seen.lock().unwrap().iter().any(|p| p == "/api/tuning/files"));
        let (texts, s) = run(&b, FULL, s, &[In::Key(egui::Key::Escape)]);
        assert!(crate::gui::tuning::is_open(&s) && s.tune.m.easy.on && !s.tune.m.easy.under);
        assert!(texts.iter().any(|t| t == "자동 튜닝") && texts.iter().any(|t| t == "나사 6/6"), "{texts:?}");
        let (texts, s) = run(&b, FULL, s, &[In::Key(egui::Key::Escape)]);
        assert!(!crate::gui::tuning::is_open(&s));
        assert!(!texts.iter().any(|t| t == "자동 튜닝"), "{texts:?}");
        let (_, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.close.center())]);
        assert!(!crate::gui::tuning::is_open(&s));
    }

    #[test]
    fn a_lost_camera_shows_the_reason_and_turns_the_big_button_off() {
        let b = scene("nocam", vec![(model::EASY_STATE, STATE_IDLE), (model::EASY_CHECK, r#"{"error": "카메라 화면이 없습니다. 카메라 연결을 확인하세요"}"#)]);
        let l = lay(FULL);
        let (texts, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.big.center())]);
        let cam = view::top_camera(&b.state());
        assert!(!cam.is_empty() && texts.iter().any(|t| *t == cam), "끊긴 까닭 글 ({cam}): {texts:?}");
        assert!(texts.iter().any(|t| t == view::NO_PICTURE), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("연결됨")));
        assert!(!b.seen.lock().unwrap().iter().any(|p| p == model::EASY_START), "카메라가 없으면 자동 튜닝은 눌리지 않는다");
        assert!(s.tune.m.easy.check.is_none());
        assert_eq!(model::easy_dots(s.tune.m.easy.check.as_ref()).map(|d| d.0), [Dot::Grey; 3]);
    }

    #[test]
    fn a_camera_that_is_not_basler_says_so_once() {
        let no = r#"{"error": "카메라 튜닝은 Basler 카메라(소스 basler)에서만 됩니다"}"#;
        let b = scene("preview", vec![(model::EASY_STATE, no), (model::EASY_CHECK, no), (model::EASY_START, no)]);
        let l = lay(FULL);
        let (texts, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.big.center())]);
        assert_eq!(texts.iter().filter(|t| t.contains("Basler 카메라")).count(), 1, "{texts:?}");
        assert!(s.tune.m.easy.blocked);
        let seen = b.seen.lock().unwrap().clone();
        assert!(!seen.iter().any(|p| p == model::EASY_START) && seen.iter().filter(|p| *p == model::EASY_CHECK).count() == 1, "{seen:?}");
    }

    fn inside(outer: Rect, r: Rect) -> bool {
        r.width() > 0.0 && r.height() > 0.0 && outer.expand(0.01).contains_rect(r)
    }

    #[test]
    fn layout_fits_1920x1080_and_smaller_windows() {
        for size in [(1920.0, 1080.0), (1600.0, 900.0), (1280.0, 720.0), (1024.0, 600.0), (800.0, 480.0)] {
            let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1)).shrink(theme::GAP);
            let l = layout(area);
            for (name, r) in [("head", l.head), ("close", l.close), ("pic", l.pic), ("panel", l.panel), ("dots", l.dots), ("slot", l.slot), ("big", l.big), ("undo", l.undo), ("expert", l.expert)] {
                assert!(inside(area, r), "{size:?} {name} {r:?}");
            }
            for (name, r) in [("dots", l.dots), ("slot", l.slot), ("big", l.big), ("undo", l.undo), ("expert", l.expert)] {
                assert!(inside(l.panel, r), "{size:?} {name} 은 아래 칸 안에");
            }
            assert!(inside(l.head, l.close));
            let order = [l.head, l.pic, l.dots, l.slot, l.big, l.undo];
            for w in order.windows(2) {
                assert!(w[0].bottom() <= w[1].top() + 0.01, "{size:?} {:?} 가 {:?} 와 겹친다", w[0], w[1]);
            }
            assert_eq!(l.undo.y_range(), l.expert.y_range());
            assert!(l.undo.right() + theme::GAP <= l.expert.left() + 0.01, "{size:?} 되돌리기와 고급");
            assert!((l.big.center().x - area.center().x).abs() < 0.01);
            assert!((l.undo.left() - l.panel.left() - PAD * l.k).abs() < 0.01 && (l.panel.right() - l.expert.right() - PAD * l.k).abs() < 0.01, "왼쪽 아래와 오른쪽 아래");
            assert!(l.pic.height() > 0.5 * area.height(), "{size:?} 카메라 화면 높이 {}", l.pic.height());
        }
        let l = lay(FULL);
        assert_eq!((l.k, l.head.height()), (1.0, 52.0));
        let (ir, sc) = cam::fit_contain(1024.0, 768.0, l.pic).unwrap();
        assert!(sc >= 1.0 && ir.height() >= 768.0, "{ir:?} {sc}");
        assert!(l.big.width() >= 600.0 && l.big.height() >= 60.0);
    }

    #[test]
    fn smaller_windows_still_show_every_name_and_buttons_work() {
        for size in [(1280.0, 720.0), (1024.0, 600.0)] {
            let b = good();
            let l = lay(size);
            let (texts, s) = run(&b, size, opened_on(&b), &[In::Click(l.expert.center())]);
            assert!(!s.tune.m.easy.on && s.tune.m.easy.under, "{size:?} 고급이 눌린다: {texts:?}");
            let b = good();
            let (texts, _) = run(&b, size, opened_on(&b), &[]);
            for t in ["카메라 튜닝", "닫기", "빛 반사", "나사 6/6", "선 6/6", "자동 튜닝", "되돌리기", "고급"] {
                assert!(texts.iter().any(|x| x == t), "{size:?} {t} 없음: {texts:?}");
            }
        }
    }

    #[test]
    fn overlay_is_drawn_from_the_check_and_hidden_while_a_fit_runs() {
        fn rings(b: &Canned) -> usize {
            let ctx = egui::Context::default();
            theme::style(&ctx);
            let mut tex = Textures::default();
            let mut s = opened_on(b);
            let mut n = 0;
            for _ in 0..3 {
                let st = b.state();
                tex.begin_frame();
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(FULL.0, FULL.1))), ..Default::default() };
                let out = ctx.run_ui(raw, |ui| {
                    let mut f = Frame { st: &st, backend: b, tex: &mut tex, now: Instant::now() };
                    let _ = crate::gui::draw(ui, &mut s, &mut f);
                });
                fn walk(sh: &egui::Shape, n: &mut usize) {
                    match sh {
                        egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, n)),
                        egui::Shape::Circle(c) if c.fill == Color32::TRANSPARENT => *n += 1,
                        _ => {}
                    }
                }
                n = 0;
                out.shapes.iter().for_each(|c| walk(&c.shape, &mut n));
            }
            n
        }
        assert_eq!(rings(&good()), 1);
        let run = scene("preview", vec![(model::EASY_STATE, STATE_RUN), (model::EASY_CHECK, CHECK_GOOD)]);
        assert_eq!(rings(&run), 0);
    }

    #[test]
    fn opened_helper_matches_the_model() {
        let s = opened();
        assert!(s.tune.m.easy.on && s.tune.m.open && s.tune.m.easy.check_out && s.tune.m.easy.state_out);
        assert_eq!(dot_color(Dot::Green), theme::NORMAL);
        assert_eq!(dot_color(Dot::Yellow), theme::NONE);
        assert_eq!(dot_color(Dot::Red), theme::ERROR);
        assert_eq!(dot_color(Dot::Grey), theme::DIM);
    }
}
