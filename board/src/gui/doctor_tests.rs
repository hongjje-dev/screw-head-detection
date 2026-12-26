//! 설치 점검 창을 가짜 Backend 로 창 없이 그려 보는 시험.

use super::super::doctor_model::tests::{START_JSON, STATE_END, STATE_RUN, WELCOME_JSON, auto_green, auto_json, auto_red, auto_wait, look_json, open_json, test_json};
use super::*;
use crate::gui::fake::Fake;
use crate::gui::{Backend, Textures, View};
use crate::store::{dumps, loads};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

struct Canned {
    fake: Fake,
    setup: Option<&'static str>,
    replies: Mutex<HashMap<String, String>>,
    seen: Mutex<Vec<(String, String)>>,
    holding: Mutex<bool>,
}

impl Backend for Canned {
    fn state(&self) -> Arc<Py> {
        let st = self.fake.state();
        let Py::Dict(d) = &*st else { return st };
        let mut d = d.clone().with("holding", Py::Bool(*self.holding.lock().unwrap()));
        if let (Some(v), Py::Dict(set)) = (self.setup, d.at("settings").clone()) {
            d = d.with("settings", Py::Dict(set.with(crate::settings::SETUP_CHECK_KEY, Py::Str(v.into()))));
        }
        Arc::new(Py::Dict(d))
    }
    fn act(&self, a: &Action) -> Py {
        self.seen.lock().unwrap().push((a.path.clone(), dumps(&a.body)));
        match self.replies.lock().unwrap().get(&a.path) {
            Some(json) => loads(json).unwrap(),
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

impl Canned {
    fn set(&self, path: &str, json: &str) {
        self.replies.lock().unwrap().insert(path.to_string(), json.to_string());
    }
    fn paths(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().map(|(p, _)| p.clone()).collect()
    }
    fn sent(&self, path: &str) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|(p, _)| p == path).map(|(_, d)| d.clone()).collect()
    }
    fn doctor_paths(&self) -> Vec<String> {
        self.paths().into_iter().filter(|p| p.starts_with(model::PREFIX)).collect()
    }
}

fn scene(setup: Option<&'static str>, auto: &str) -> Canned {
    let fake = Fake::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gui_a/scenes/preview")).unwrap();
    let b = Canned { fake, setup, replies: Mutex::new(HashMap::new()), seen: Mutex::new(vec![]), holding: Mutex::new(false) };
    b.set(model::OPEN, &open_json(auto));
    b.set(model::AUTO, auto);
    b.set(model::LOOK, &look_json(None, None, true));
    b.set(model::TEST_START, START_JSON);
    b
}

const FULL: (f32, f32) = (1920.0, 1080.0);
const SMALL: (f32, f32) = (1024.0, 600.0);

struct Stage<'a> {
    b: &'a Canned,
    ctx: egui::Context,
    tex: Textures,
    s: UiState,
    t0: Instant,
    ms: u64,
    size: (f32, f32),
    texts: Vec<(String, Rect)>,
    under: Vec<(String, Rect)>,
}

impl<'a> Stage<'a> {
    fn new(b: &'a Canned, size: (f32, f32)) -> Stage<'a> {
        let ctx = egui::Context::default();
        theme::style(&ctx);
        let mut st = Stage { b, ctx, tex: Textures::default(), s: UiState::default(), t0: Instant::now(), ms: 0, size, texts: vec![], under: vec![] };
        st.run(3);
        st
    }

    fn opened(b: &'a Canned, size: (f32, f32)) -> Stage<'a> {
        let mut st = Stage::new(b, size);
        request_open(&st.ctx);
        st.run(5);
        assert!(is_open(&st.s), "설치 점검 화면이 열린다");
        st
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.ms += 100;
        self.ms = self.ms.max(self.t0.elapsed().as_millis() as u64);
        let st = self.b.state();
        self.tex.begin_frame();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(self.size.0, self.size.1));
        let raw = egui::RawInput { screen_rect: Some(screen), events, time: Some(self.ms as f64 / 1000.0), ..Default::default() };
        let mut acts = vec![];
        let (b, s, tex, now) = (self.b, &mut self.s, &mut self.tex, self.t0 + Duration::from_millis(self.ms));
        let out = self.ctx.run_ui(raw, |ui| {
            let mut f = Frame { st: &st, backend: b, tex: &mut *tex, now };
            acts.extend(crate::gui::draw(ui, &mut *s, &mut f));
        });
        for a in acts {
            let body = self.b.act(&a);
            crate::gui::deliver(&mut self.s, Reply { action: a, body });
        }
        fn walk(sh: &egui::Shape, at: Rect, screen: Rect, texts: &mut Vec<(String, Rect)>, shade: &mut Option<usize>) {
            match sh {
                egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, at, screen, texts, shade)),
                egui::Shape::Rect(r) if r.fill == SHADE && r.rect == screen => *shade = Some(texts.len()),
                egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), t.visual_bounding_rect().intersect(at))),
                _ => {}
            }
        }
        let (mut all, mut shade) = (vec![], None);
        out.shapes.iter().for_each(|c| walk(&c.shape, c.clip_rect, screen, &mut all, &mut shade));
        self.texts = all[shade.unwrap_or(0)..].to_vec();
        self.under = all;
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(vec![]);
        }
    }

    fn click(&mut self, p: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![egui::Event::PointerMoved(p), button(true)]);
        self.frame(vec![button(false), egui::Event::PointerGone]);
        self.run(2);
    }

    fn key(&mut self, k: egui::Key) {
        let key = |pressed| egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        self.frame(vec![key(true)]);
        self.frame(vec![key(false)]);
        self.run(1);
    }

    fn all(&self) -> Vec<String> {
        self.texts.iter().map(|(t, _)| t.clone()).filter(|t| !t.is_empty()).collect()
    }

    fn has(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t == text)
    }

    fn rect(&self, text: &str) -> Rect {
        let v: Vec<Rect> = self.texts.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).collect();
        assert_eq!(v.len(), 1, "\"{text}\" 가 화면에 하나 있어야 한다: {:?}", self.all());
        v[0]
    }

    fn press(&mut self, text: &str) {
        let p = self.rect(text).center();
        self.click(p);
    }

    fn doc(&self) -> &Doc {
        &self.s.doctor.m
    }

    fn area(&self) -> Rect {
        Rect::from_min_size(egui::Pos2::ZERO, vec2(self.size.0, self.size.1))
    }

    fn lay(&self) -> Lay {
        popup_layout(self.area())
    }

    fn go(&mut self, step: Step) {
        let p = self.lay().cells[step.index()].center();
        self.click(p);
        assert_eq!(self.doc().cur(), step);
    }

    fn sub(&self, step: Step) -> Option<String> {
        let l = self.lay();
        self.texts.iter().find(|(_, r)| l.cells[step.index()].contains(r.center()) && (r.center().y - l.sub_y).abs() < 6.0).map(|(t, _)| t.clone())
    }

    fn under_has(&self, text: &str) -> bool {
        self.under.iter().any(|(t, _)| t == text)
    }

    fn count(&self, text: &str) -> usize {
        self.texts.iter().filter(|(t, _)| t == text).count()
    }
}

fn allowed(t: &str) -> bool {
    const NAMES: [&str; 22] = [
        "설치 점검", "닫기", "자동 점검", "높이", "초점", "밝기", "빛 반사", "시험 검사", "다음", "끝내기", "카메라", "모델", "부품", "저장", "보드 설정", "시계", "선명함", "확인", "지금", "등록", "사진 찍기", "다시 찍기",
    ];
    const MORE: [&str; 6] = ["자동 튜닝", "멈춤", "되돌리기", "점검이 끝났습니다", "검사 시작", "연결됨 · Basler a2A2048-114ucBAS"];
    let number = !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '/');
    let face = t.strip_suffix("면").or_else(|| t.strip_suffix("면 맞음")).is_some_and(|n| n.parse::<u32>().is_ok());
    let line = crate::doctor::rules::REASONS.iter().any(|r| !crate::doctor::rules::text(r, Some(3.0), Some(5.0)).is_empty() && crate::doctor::rules::text(r, Some(3.0), Some(5.0)) == t) || t == "3면 놓기" || t == "남은 용량 1.5 GB";
    let count = (0..=6).any(|n| t == model::count_text(n, 6));
    NAMES.contains(&t) || MORE.contains(&t) || number || face || line || count || t == "Part 01" || t == "2024-10-23"
}

fn only_allowed(st: &Stage) {
    let bad: Vec<String> = st.all().into_iter().filter(|t| !allowed(t)).collect();
    assert!(bad.is_empty(), "이 화면에 없어야 할 글: {bad:?}");
}

const MID: (f32, f32) = (1280.0, 720.0);
const WIDE: (f32, f32) = (3440.0, 1440.0);

fn screen_of(size: (f32, f32)) -> Rect {
    Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1))
}

fn rc(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

fn overlap(a: Rect, b: Rect) -> bool {
    let both = a.intersect(b);
    both.width() > 0.0 && both.height() > 0.0
}

#[test]
fn doctor_popup_sits_in_the_middle_with_the_planned_rects() {
    let table = [
        (FULL, 1.0, rc(130.0, 60.0, 1790.0, 1020.0), rc(154.0, 225.0, 1182.0, 996.0), rc(1206.0, 225.0, 1766.0, 996.0)),
        (MID, 0.7, rc(60.0, 24.0, 1219.0, 695.0), rc(77.0, 141.0, 793.0, 678.0), rc(810.0, 141.0, 1202.0, 678.0)),
        (SMALL, 0.6, rc(15.0, 12.0, 1009.0, 587.0), rc(29.0, 129.0, 621.0, 573.0), rc(635.0, 129.0, 995.0, 573.0)),
        (WIDE, 1.0, rc(798.0, 171.0, 2642.0, 1269.0), rc(822.0, 336.0, 2034.0, 1245.0), rc(2058.0, 336.0, 2618.0, 1245.0)),
    ];
    for (size, k, popup, pic, side) in table {
        let l = popup_layout(screen_of(size));
        assert!((l.k - k).abs() < 1e-6, "{size:?} {}", l.k);
        assert_eq!((l.popup, l.pic, l.side), (popup, pic, side), "{size:?}");
        assert_eq!(l.pic.width() * 3.0, l.pic.height() * 4.0, "{size:?}");
    }
    let wide = popup_layout(screen_of(WIDE));
    assert_eq!((wide.popup.width(), wide.popup.height()), (1844.0, 1098.0));
    assert_eq!(wide.popup.center().x, 1720.0);
    let (small, screen) = (popup_layout(screen_of(SMALL)), screen_of(SMALL));
    assert!((screen.area() - small.popup.area()) / screen.area() < 0.08);
    let moved = popup_layout(screen_of(FULL).translate(vec2(7.0, 3.0)));
    assert_eq!((moved.popup, moved.next), (rc(137.0, 63.0, 1797.0, 1023.0), popup_layout(screen_of(FULL)).next.translate(vec2(7.0, 3.0))));
    let narrow = popup_layout(screen_of((1024.0, 768.0)));
    assert_eq!((narrow.popup.size(), narrow.pic.size(), narrow.side.width()), (vec2(966.0, 710.0), vec2(552.0, 570.0), 360.0));
}

#[test]
fn doctor_popup_parts_are_inside_in_order_and_on_whole_pixels() {
    for size in [FULL, MID, SMALL, WIDE, (1024.0, 768.0), (800.0, 600.0)] {
        let screen = screen_of(size);
        let l = popup_layout(screen);
        assert!(screen.shrink(12.0).contains_rect(l.popup), "{size:?} {:?}", l.popup);
        assert!(l.popup.width() <= 1844.0 && l.popup.height() <= MAX_H, "{size:?}");
        for r in [l.head, l.close, l.rail, l.pic, l.side, l.count].into_iter().chain(l.cells) {
            assert!(l.popup.contains_rect(r), "{size:?} {r:?}");
        }
        assert_eq!((l.head.top(), l.rail.top(), l.pic.top(), l.popup.bottom()), (l.popup.top(), l.head.bottom() + 1.0, l.rail.bottom(), l.pic.bottom() + l.pad), "{size:?}");
        assert!(l.head.contains_rect(l.close) && l.close.width() >= 88.0 && l.close.height() >= 28.0, "{size:?}");
        let slots = [l.t, l.line, l.c, l.bar, l.a, l.err, l.next];
        for r in slots {
            assert!(l.side.contains_rect(r) && r.left() == l.side.left() && r.right() == l.side.right() && r.height() > 0.0, "{size:?} {r:?}");
        }
        assert!(slots.windows(2).all(|w| w[1].top() >= w[0].bottom()), "{size:?} {slots:?}");
        assert_eq!((l.t.top(), l.next.bottom()), (l.side.top(), l.side.bottom()));
        assert!(l.next.height() >= 40.0 && l.a.height() >= 44.0 && l.c.height() >= 200.0, "{size:?}");
        assert!(l.a.contains_rect(l.a_left) && l.a.contains_rect(l.a_right) && !overlap(l.a_left, l.a_right) && l.a_right.left() > l.a_left.right(), "{size:?}");
        assert!(l.a_right.width() > l.a_left.width(), "나아가는 쪽이 넓다");
        assert!(l.xin > l.side.left() + 2.0 * l.s(9.0, 6.0) && l.xin < l.side.center().x);
        assert_eq!((l.pic.left(), l.next.bottom(), l.side.right(), l.count.right()), (l.cells[0].left(), l.pic.bottom(), l.close.right(), l.close.right()), "{size:?}");
        assert!(!overlap(l.pic, l.side) && l.side.left() == l.pic.right() + l.pad);
        for (i, cell) in l.cells.iter().enumerate() {
            assert!(l.rail.contains_rect(*cell) && (cell.width() - l.cells[0].width()).abs() <= 1.0, "{size:?}");
            if i > 0 {
                assert_eq!(cell.left(), l.cells[i - 1].right());
            }
            let ring = Rect::from_center_size(l.nodes[i], egui::Vec2::splat(2.0 * (l.ring_r + 2.0)));
            assert!(cell.contains_rect(ring) && (l.nodes[i].x - cell.center().x).abs() <= 1.0, "{size:?} {i}");
            assert!(l.name_y - 9.0 >= ring.bottom() && l.sub_y - 6.0 >= l.name_y + 6.0 && l.sub_y + 6.0 <= l.rail.bottom(), "{size:?}");
        }
        assert!(l.ring_r >= l.node_r + 4.0 && l.node_r >= 11.0);
        assert!(l.count.left() > l.cells[5].right() && l.count.center().y == l.nodes[0].y && l.rail.contains_rect(l.count), "{size:?}");
        let mut all = vec![l.popup, l.head, l.close, l.rail, l.count, l.pic, l.side, l.a_left, l.a_right];
        all.extend(l.cells);
        all.extend(slots);
        all.extend(l.nodes.map(|n| Rect::from_min_max(n, n)));
        for r in all {
            assert!([r.left(), r.top(), r.right(), r.bottom()].iter().all(|v| v.fract() == 0.0), "{size:?} {r:?}");
        }
        assert!([l.pad, l.node_r, l.ring_r, l.name_y, l.sub_y, l.xin].iter().all(|v| v.fract() == 0.0));
    }
    let (full, small) = (popup_layout(screen_of(FULL)), popup_layout(screen_of(SMALL)));
    assert_eq!(full.nodes.map(|n| n.x), [276.0, 521.0, 766.0, 1010.0, 1255.0, 1500.0]);
    assert_eq!((full.nodes[0].y, full.node_r, full.ring_r, full.close), (151.0, 16.0, 22.0, rc(1646.0, 70.0, 1766.0, 106.0)));
    assert_eq!(small.nodes.map(|n| n.x), [101.0, 245.0, 389.0, 533.0, 677.0, 821.0]);
    assert_eq!((small.nodes[0].y, small.node_r, small.ring_r, small.close), (77.0, 11.0, 15.0, rc(907.0, 18.0, 995.0, 46.0)));
    assert_eq!([full.t, full.line, full.c, full.bar, full.a, full.err, full.next].map(|r| (r.top(), r.bottom())), [(225.0, 273.0), (273.0, 305.0), (321.0, 828.0), (828.0, 848.0), (848.0, 912.0), (912.0, 940.0), (940.0, 996.0)]);
    assert_eq!([small.t, small.line, small.c, small.bar, small.a, small.err, small.next].map(|r| (r.top(), r.bottom())), [(129.0, 159.0), (159.0, 181.0), (191.0, 457.0), (457.0, 471.0), (471.0, 515.0), (515.0, 533.0), (533.0, 573.0)]);
    assert_eq!((full.a_left.width(), full.a_right.width(), small.a_left.width(), small.a_right.width()), (168.0, 380.0, 110.0, 242.0));
}

#[test]
fn doctor_step_contents_fit_their_slot() {
    assert_eq!((check_parts(&popup_layout(screen_of(FULL))).0.width(), check_parts(&popup_layout(screen_of(SMALL))).0.width()), (26.0, 18.0));
    for (size, square) in [(FULL, 274.0), (MID, 192.0), (SMALL, 176.0), (WIDE, 274.0)] {
        let l = popup_layout(screen_of(size));
        let [(now, now_cap), (reg, reg_cap)] = focus_squares(&l);
        assert_eq!((now.size(), reg.size()), (vec2(square, square), vec2(square, square)), "{size:?}");
        for r in [now, now_cap, reg, reg_cap] {
            assert!(l.c.contains_rect(r), "{size:?} {r:?}");
        }
        assert_eq!((now.left(), reg.right(), now_cap.bottom(), now_cap.top(), reg_cap.left()), (l.side.left(), l.side.right(), l.c.bottom(), now.bottom(), reg.left()));
        assert!(!overlap(now, reg) && reg.left() - now.right() >= l.s(12.0, 8.0));
        let rows = item_rows(&l, 6);
        assert_eq!(rows.len(), 6, "{size:?}");
        assert!(rows.iter().all(|r| l.c.contains_rect(*r) && r.height() >= 28.0) && rows[0].top() == l.c.top());
        assert!(rows.windows(2).all(|w| w[1].top() == w[0].bottom()));
        let many = item_rows(&l, 12);
        assert!(many.len() == 12 && many.iter().all(|r| r.height() >= ITEM_MIN && r.height() <= rows[0].height()) && many.windows(2).all(|w| w[1].top() == w[0].bottom()), "{size:?}");
        assert_eq!(item_rows(&l, 100).len(), 100);
        assert!(item_rows(&l, 0).is_empty());
        let (mark, text) = check_parts(&l);
        assert!(l.a.contains_rect(mark) && l.a.contains_rect(text) && mark.width() == mark.height() && mark.width() >= 18.0 && text.left() >= mark.right() + 10.0 && text.width() > 150.0, "{size:?} {mark:?} {text:?}");
        assert!((mark.center().y - l.a.center().y).abs() <= 0.5 && [mark.left(), mark.top(), mark.right(), mark.bottom()].iter().all(|v| v.fract() == 0.0), "{size:?} {mark:?}");
        assert_eq!((undo_rect(&l, true), undo_rect(&l, false)), (l.a_left, l.a), "{size:?}");
        assert_eq!((undo_rect(&l, false).left(), undo_rect(&l, false).right()), (l.next.left(), l.next.right()), "{size:?}");
        let chips = chip_row(&l);
        assert!(l.c.contains_rect(chips) && chips.bottom() == l.c.bottom() && chips.height() >= 36.0 && chips.width() == l.side.width(), "{size:?}");
        let cells = chip_rects(chips, 5, l.s(8.0, 6.0));
        assert!(cells.len() == 5 && cells[0].left() == chips.left() && (cells[4].right() - chips.right()).abs() < 0.01 && cells[0].width() >= 60.0);
        for n in [1, 5, 6] {
            let dots = sub_dots(&l, 5, n);
            assert_eq!(dots.len(), n);
            assert!(((dots[0].x + dots[n - 1].x) / 2.0 - l.nodes[5].x).abs() < 0.01 && dots.iter().all(|d| d.y == l.sub_y && l.cells[5].shrink(l.s(4.0, 3.0)).contains(*d)), "{size:?} {dots:?}");
        }
        assert!(sub_dots(&l, 0, 1000).len() < 40 && sub_dots(&l, 0, 0).is_empty());
    }
    let r = Rect::from_min_size(pos2(100.0, 10.0), vec2(500.0, 40.0));
    let c = chip_rects(r, 5, 5.0);
    assert_eq!((c.len(), c[0].left(), c[4].right(), c[0].width()), (5, 100.0, 600.0, 96.0));
    assert!(chip_rects(r, 0, 5.0).is_empty());
}

#[test]
fn doctor_popup_survives_small_windows_and_keeps_every_item() {
    let rects = |l: &Lay| {
        let mut v = vec![l.popup, l.head, l.close, l.rail, l.count, l.pic, l.side, l.t, l.line, l.c, l.bar, l.a, l.a_left, l.a_right, l.err, l.next];
        v.extend(l.cells);
        v.extend(welcome_rail(l).cells);
        v.extend(focus_squares(l).iter().flat_map(|(a, b)| [*a, *b]));
        v.extend(item_rows(l, 6));
        v.push(chip_row(l));
        v.extend(chip_rects(chip_row(l), 5, l.s(8.0, 6.0)));
        let w = welcome_layout(l, 5);
        v.extend([w.title, w.name, w.date, w.start]);
        v.extend(w.faces.iter().flat_map(|(a, b)| [*a, *b]));
        let (mark, text) = check_parts(l);
        v.extend([mark, text]);
        v
    };
    for size in [(1024.0, 450.0), (800.0, 480.0), (640.0, 400.0), (320.0, 200.0), (0.0, 0.0)] {
        let screen = screen_of(size).translate(vec2(5.0, 9.0));
        let l = popup_layout(screen);
        let all = rects(&l);
        assert!(all.iter().all(|r| r.min.x.is_finite() && r.min.y.is_finite() && r.max.x.is_finite() && r.max.y.is_finite()), "{size:?} {all:?}");
        assert!(l.nodes.iter().chain(&sub_dots(&l, 5, 5)).all(|p| p.x.is_finite() && p.y.is_finite()) && l.k == 0.6, "{size:?}");
        assert!(green_runs(&l, [Light::Green; 6]).len() == 1);
        assert!(l.popup.top() >= screen.top() && l.popup.left() >= screen.left(), "{size:?} {:?}", l.popup);
        assert_eq!(item_rows(&l, 6).len(), 6, "{size:?}");
        if size.0 > 0.0 {
            assert!(all.iter().all(|r| r.width() >= 0.0 && r.height() >= 0.0), "{size:?} {all:?}");
            assert!(l.head.contains_rect(l.close) && l.close.top() >= screen.top() && l.close.height() >= 28.0, "{size:?}");
            let start = welcome_layout(&l, 5).start;
            assert!(l.popup.contains_rect(start) && welcome_area(&l).contains_rect(start), "{size:?} {start:?} {:?}", l.popup);
        }
    }
    for h in [440.0, 450.0, 469.0] {
        let l = popup_layout(screen_of((1024.0, h)));
        let (w, area) = (welcome_layout(&l, 5), welcome_area(&l));
        assert!(l.popup.contains_rect(w.start) && area.contains_rect(w.start), "{h} {:?} {:?}", w.start, l.popup);
        assert_eq!((w.start.bottom(), w.start.height(), w.title.top()), (area.bottom(), 44.0, area.top()), "{h}");
        assert!(w.faces.iter().all(|(pic, cap)| l.popup.contains_rect(*pic) && l.popup.contains_rect(*cap)), "{h}");
    }
    let l = popup_layout(screen_of((1024.0, 470.0)));
    let w = welcome_layout(&l, 5);
    assert!(welcome_area(&l).contains_rect(w.start) && w.start.top() >= w.faces[0].1.bottom() + l.s(40.0, 24.0), "{:?} {:?}", w.start, w.faces[0].1);
    let screen = screen_of((800.0, 480.0));
    let l = popup_layout(screen);
    assert!(screen.shrink(12.0).contains_rect(l.popup), "{:?}", l.popup);
    let rows = item_rows(&l, 6);
    assert!(l.c.height() < 6.0 * l.s(44.0, 28.0), "이 창에서는 제 높이로 여섯 줄이 들어가지 않는다: {}", l.c.height());
    assert!(rows.iter().all(|r| l.c.contains_rect(*r) && r.height() >= ITEM_MIN && r.height() < l.s(44.0, 28.0)) && rows.windows(2).all(|w| w[1].top() == w[0].bottom()), "{rows:?}");
    let low = popup_layout(screen_of((640.0, 400.0)));
    let rows = item_rows(&low, 6);
    assert!(rows.iter().all(|r| r.height() == ITEM_MIN) && rows[5].bottom() > low.c.bottom() && rows[5].bottom() <= low.a.bottom(), "{rows:?} {:?} {:?}", low.c, low.a);
}

#[test]
fn doctor_welcome_rail_is_centred_on_the_popup() {
    for size in [FULL, MID, SMALL, WIDE, (1024.0, 768.0), (800.0, 600.0)] {
        let l = popup_layout(screen_of(size));
        let w = welcome_rail(&l);
        assert_eq!(Lay { cells: l.cells, nodes: l.nodes, ..w }, l, "{size:?}");
        assert_eq!((w.cells[0].left(), w.cells[5].right()), (l.popup.left() + l.pad, l.popup.right() - l.pad), "{size:?}");
        for (i, cell) in w.cells.iter().enumerate() {
            assert!(l.rail.contains_rect(*cell) && (cell.width() - w.cells[0].width()).abs() <= 1.0 && cell.width() > l.cells[i].width(), "{size:?}");
            if i > 0 {
                assert_eq!(cell.left(), w.cells[i - 1].right());
            }
            assert!((w.nodes[i].x - cell.center().x).abs() <= 1.0 && w.nodes[i].y == l.nodes[i].y && w.nodes[i].x.fract() == 0.0, "{size:?} {i}");
        }
        let mean = w.nodes.iter().map(|n| n.x).sum::<f32>() / 6.0;
        assert!((mean - l.popup.center().x).abs() <= 1.0 && (mean - welcome_layout(&l, 5).start.center().x).abs() <= 1.0, "{size:?} {mean}");
        let step_mean = l.nodes.iter().map(|n| n.x).sum::<f32>() / 6.0;
        assert!(step_mean < mean - 40.0, "{size:?}");
    }
    assert_eq!(welcome_rail(&popup_layout(screen_of(FULL))).nodes.map(|n| n.x), [288.0, 557.0, 826.0, 1094.0, 1363.0, 1632.0]);
}

#[test]
fn doctor_green_line_joins_the_green_steps() {
    use Light::{Green as G, Grey as O, Red, Yellow};
    let l = popup_layout(screen_of(FULL));
    let (first, last) = (l.nodes[0].x, l.nodes[5].x);
    let x = |i: usize| l.nodes[i].x;
    assert!(green_runs(&l, [O; 6]).is_empty() && green_runs(&l, [Red, Yellow, O, O, Red, Yellow]).is_empty());
    assert_eq!(green_runs(&l, [G; 6]), [(first, last)]);
    assert_eq!(green_runs(&l, [G, G, O, G, O, O]), [(x(0), x(1))]);
    assert!(green_runs(&l, [G, O, O, G, O, G]).is_empty());
    assert_eq!(green_runs(&l, [O, Red, G, G, G, Yellow]), [(x(2), x(4))]);
    assert_eq!(green_runs(&l, [G, G, G, Yellow, G, G]), [(x(0), x(2)), (x(4), x(5))]);
}

#[test]
fn doctor_welcome_is_one_centred_stack_in_the_same_popup() {
    for (size, top, thumb) in [(FULL, Some(359.0), 240.0), (MID, None, 168.0), (SMALL, None, 144.0), (WIDE, None, 240.0)] {
        let l = popup_layout(screen_of(size));
        let area = welcome_area(&l);
        assert_eq!((area.min, area.max), (l.pic.min, l.side.max));
        for faces in [5, 1, 8] {
            let w = welcome_layout(&l, faces);
            assert_eq!(w.faces.len(), faces);
            let (pic0, cap0) = w.faces[0];
            let ys = [w.title, w.name, w.date, pic0, cap0, w.start];
            assert!(ys.windows(2).all(|p| p[1].top() >= p[0].bottom()), "{size:?} {faces} {ys:?}");
            assert!(ys.iter().all(|r| area.contains_rect(*r)), "{size:?} {faces}");
            assert!(((w.title.top() - area.top()) - (area.bottom() - w.start.bottom())).abs() <= 1.0, "{size:?} {faces}");
            for (i, (pic, cap)) in w.faces.iter().enumerate() {
                assert!(area.contains_rect(*pic) && area.contains_rect(*cap) && pic.width() * 3.0 == pic.height() * 4.0 && pic.size() == pic0.size(), "{size:?} {faces} {pic:?}");
                assert_eq!((cap.top(), cap.left(), cap.width()), (pic.bottom(), pic.left(), pic.width()));
                if i > 0 {
                    assert!(pic.left() >= w.faces[i - 1].0.right() + 8.0);
                }
            }
            let (left, right) = (pic0.left() - area.left(), area.right() - w.faces[faces - 1].0.right());
            assert!((left - right).abs() <= 1.0 && (w.start.center().x - area.center().x).abs() <= 0.5, "{size:?} {faces}: {left} {right}");
            assert!(w.start.height() >= 44.0 && w.start.width() >= 220.0);
            if faces == 5 {
                assert_eq!(pic0.width(), thumb, "{size:?}");
                if let Some(top) = top {
                    assert_eq!(w.title.top(), top);
                }
            }
        }
    }
}

#[test]
fn doctor_marks_become_rings_and_segments_on_the_picture() {
    let ops = mark_ops(&[Mark::Ring { x: 512.0, y: 384.0, r: 20.0, width: 3.0, tone: Tone::Note }, Mark::Seg { a: (0.0, 0.0), b: (1024.0, 768.0), width: 8.0, tone: Tone::Light(Light::Red) }], pos2(100.0, 50.0), 0.5);
    assert_eq!(ops.len(), 2);
    let n = theme::NONE;
    assert!(matches!(ops[0], cam::Op::Ring { center, radius, width, rgb } if center == pos2(356.0, 242.0) && radius == 10.0 && width == 3.0 && rgb == [n.r(), n.g(), n.b()]));
    let e = theme::ERROR;
    assert!(matches!(ops[1], cam::Op::Seg { a, b, width, rgb } if a == pos2(100.0, 50.0) && b == pos2(612.0, 434.0) && width == 4.0 && rgb == [e.r(), e.g(), e.b()]));
    assert_eq!((light_color(Light::Green), light_color(Light::Yellow), light_color(Light::Red), light_color(Light::Grey)), (theme::NORMAL, theme::NONE, theme::ERROR, theme::DIM));
    assert_eq!((tone_color(Tone::Muted), tone_color(Tone::Plain)), (theme::MUTED, theme::FG));
}

#[test]
fn doctor_entry_reads_only_on_and_reference() {
    let st = |v: &str| loads(&format!(r#"{{"settings": {{"mode": "capture", "setup_check": {v}}}}}"#)).unwrap();
    assert_eq!(entry(&st(r#""on""#)), Some(Mode::On));
    assert_eq!(entry(&st(r#""reference""#)), Some(Mode::Reference));
    for v in [r#""old""#, r#""ON""#, "true", "1", "null"] {
        assert_eq!(entry(&st(v)), None, "{v}");
    }
    assert_eq!(entry(&loads(r#"{"settings": {"mode": "capture"}}"#).unwrap()), None);
    assert_eq!(entry(&loads("{}").unwrap()), None);
}

#[test]
fn doctor_key_absent_no_button_no_request_and_the_drawer_is_as_before() {
    let none = scene(None, &auto_green());
    let mut st = Stage::new(&none, FULL);
    st.s.drawer = true;
    st.run(3);
    assert!(!st.has(model::TITLE), "{:?}", st.all());
    let tune = st.rect(crate::gui::settings::model::TUNING_TEXT).center().y;
    assert!(!st.has("디버그") && !st.has("모델 비교 (D)"), "{:?}", st.all());
    let rects_absent: Vec<(String, Rect)> = st.texts.clone();
    for tab in [Tab::Inspect, Tab::Records] {
        st.s.tab = tab;
        st.run(5);
        assert!(!is_open(&st.s));
    }
    assert!(none.doctor_paths().is_empty(), "{:?}", none.paths());
    request_open(&st.ctx);
    st.s.doctor.start = true;
    st.run(3);
    assert!(!is_open(&st.s) && !st.s.doctor.start && st.s.drawer, "서랍도 닫히지 않는다");
    assert!(none.doctor_paths().is_empty());
    assert_eq!(open(&mut st.s, &none.state()), Vec::<Action>::new(), "칸이 없으면 open 도 아무것도 하지 않는다");
    assert!(!is_open(&st.s));
    let odd = scene(Some("old"), &auto_green());
    let mut st = Stage::new(&odd, FULL);
    st.s.drawer = true;
    st.run(3);
    assert!(!st.has(model::TITLE));
    let on = scene(Some("on"), &auto_green());
    let mut st = Stage::new(&on, FULL);
    st.s.drawer = true;
    st.run(3);
    let button = st.rect(model::TITLE);
    assert!((button.center().y - tune - 47.0).abs() <= 3.0);
    assert!((st.rect(crate::gui::settings::model::TUNING_TEXT).center().y - tune).abs() <= 0.01);
    for (text, r) in &rects_absent {
        if r.bottom() < tune && st.texts.iter().filter(|(t, _)| t == text).count() == 1 && rects_absent.iter().filter(|(t, _)| t == text).count() == 1 {
            assert_eq!(st.rect(text), *r, "{text}");
        }
    }
}

#[test]
fn doctor_button_closes_the_drawer_and_opens_the_screen() {
    for mode in ["on", "reference"] {
        let b = scene(Some(mode), &auto_red());
        let mut st = Stage::new(&b, FULL);
        st.s.drawer = true;
        st.run(3);
        assert!(b.doctor_paths().is_empty(), "스스로 열리지 않는다");
        st.press(model::TITLE);
        st.run(3);
        assert!(is_open(&st.s) && !st.s.drawer, "{mode}");
        assert_eq!(b.sent(model::OPEN), ["{}"]);
        assert_eq!(st.doc().mode, entry(&b.state()));
        assert_eq!(st.doc().cur(), Step::Auto);
        for text in ["설치 점검", "닫기", "자동 점검", "높이", "초점", "밝기", "빛 반사", "시험 검사", "카메라", "카메라 선 다시 꽂기", "모델", "부품", "저장", "남은 용량 1.5 GB", "보드 설정", "CPU 절전 켜짐", "다음", "0 / 6"] {
            assert!(st.has(text), "{text}: {:?}", st.all());
        }
        assert!(!st.has("시계"), "초록인 조용한 항목은 없다");
        only_allowed(&st);
        let l = st.lay();
        assert!(st.texts.iter().all(|(t, r)| t.is_empty() || l.popup.contains_rect(*r)), "{:?}", st.texts);
        assert_eq!((st.count("자동 점검"), st.count("높이")), (2, 1));
        assert!(!st.has("사진 찍기") && !st.has("설정"));
        assert!(st.under_has("사진 찍기") && st.under_has("설정"), "{:?}", st.under);
    }
    let b = scene(Some("on"), &auto_green());
    let mut st = Stage::new(&b, FULL);
    st.s.doctor.start = true;
    st.run(2);
    assert!(is_open(&st.s) && !st.s.doctor.start);
}

#[test]
fn doctor_esc_closes_f11_flips_and_other_keys_do_nothing() {
    let b = scene(Some("on"), &auto_green());
    let mut st = Stage::opened(&b, FULL);
    assert_eq!(st.doc().cur(), Step::Height, "자동 점검이 초록이면 높이로 넘어간다");
    let n0 = b.paths().len();
    for k in [egui::Key::Space, egui::Key::Num2, egui::Key::D, egui::Key::N, egui::Key::Enter] {
        st.key(k);
    }
    assert!(is_open(&st.s) && st.s.tab == Tab::Inspect && !crate::gui::debug::is_open(&st.s));
    assert!(b.paths()[n0..].iter().all(|p| p.starts_with(model::PREFIX)), "{:?}", &b.paths()[n0..]);
    let flips = |st: &mut Stage| {
        let key = |pressed| egui::Event::Key { key: egui::Key::F11, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        st.s.last_f11 = None;
        let st0 = st.b.state();
        st.tex.begin_frame();
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(st.size.0, st.size.1))), events: vec![key(true)], ..Default::default() };
        let (b, s, tex, now) = (st.b, &mut st.s, &mut st.tex, st.t0);
        let _ = st.ctx.run_ui(raw, |ui| {
            let mut f = Frame { st: &st0, backend: b, tex: &mut *tex, now };
            let _ = crate::gui::draw(ui, &mut *s, &mut f);
        });
        std::mem::take(&mut st.s.window_flips)
    };
    assert_eq!(flips(&mut st), 1);
    assert!(is_open(&st.s));
    st.key(egui::Key::Escape);
    assert!(!is_open(&st.s));
    assert_eq!(b.sent(model::CLOSE), ["{}"]);
    assert!(st.has("사진 찍기"), "검사 탭이 다시 보인다: {:?}", st.all());
    let n = b.doctor_paths().len();
    st.run(20);
    assert_eq!(b.doctor_paths().len(), n, "닫힌 뒤에는 묻지 않는다");
    let mut st = Stage::opened(&b, FULL);
    st.press("닫기");
    assert!(!is_open(&st.s));
    assert_eq!(b.sent(model::CLOSE).len(), 2);
}

#[test]
fn doctor_replies_reach_only_the_doctor() {
    let b = scene(Some("on"), &auto_green());
    let mut st = Stage::opened(&b, FULL);
    let reply = |path: &str, json: &str| Reply { action: Action::bare(path), body: loads(json).unwrap() };
    assert!(on_reply(&mut st.s, &reply(model::TEST, r#"{"error": "카메라 프레임이 없습니다"}"#)));
    assert!(on_reply(&mut st.s, &reply("/api/doctor/none", "{}")));
    for path in [old::EASY_START, old::EASY_STATE, old::EASY_STOP, old::EASY_UNDO, old::EASY_RELEASE] {
        assert!(on_reply(&mut st.s, &reply(path, r#"{"ok": true}"#)), "{path}");
    }
    for path in ["/api/capture", "/api/tuning/check", "/api/settings", "/api/records"] {
        assert!(!on_reply(&mut st.s, &reply(path, r#"{"ok": true}"#)), "{path}");
    }
    let before = (st.s.inspect.capturing, st.s.inspect.msg.clone(), st.s.tune.m.open, st.s.tune.m.easy.clone(), st.s.tune.one.clone());
    crate::gui::deliver(&mut st.s, reply(model::TEST, r#"{"error": "카메라 프레임이 없습니다"}"#));
    crate::gui::deliver(&mut st.s, reply(old::EASY_STATE, STATE_RUN));
    assert_eq!((st.s.inspect.capturing, st.s.inspect.msg.clone(), st.s.tune.m.open, st.s.tune.m.easy.clone(), st.s.tune.one.clone()), before);
    assert_eq!(st.doc().test_err, "카메라 프레임이 없습니다");
    st.key(egui::Key::Escape);
    assert!(!is_open(&st.s));
    assert!(on_reply(&mut st.s, &reply(model::LOOK, &look_json(None, None, true))));
    assert_eq!(*st.doc(), Doc::default());
    assert!(!on_reply(&mut st.s, &reply(old::EASY_STATE, STATE_RUN)));
    assert!(!on_reply(&mut st.s, &reply(old::EASY_RELEASE, r#"{"ok": true}"#)));
}

#[test]
fn doctor_cells_jump_and_next_walks_the_steps() {
    let b = scene(Some("on"), &auto_green());
    b.set(model::LOOK, &look_json(Some(1.06), Some(140.0), true));
    let mut st = Stage::opened(&b, FULL);
    st.run(3);
    assert_eq!(st.doc().cur(), Step::Height);
    for text in ["카메라 내리기", "다음", "1 / 6"] {
        assert!(st.has(text), "{text}: {:?}", st.all());
    }
    assert!(!st.has("2 / 6"));
    assert_eq!((st.sub(Step::Bright), st.sub(Step::Glare), st.sub(Step::Height)), (Some("105".into()), Some("5".into()), None));
    assert!(!st.has("0.982") && !st.has("0/5"), "{:?}", st.all());
    assert!(!st.has("어두움"), "다른 단계의 글은 없다");
    only_allowed(&st);
    assert_eq!(b.sent(model::LOOK).len(), 1, "3초가 안 됐다");
    assert!(!model::bottom(st.doc()).on);
    st.press("다음");
    assert_eq!(st.doc().cur(), Step::Focus);
    for text in ["지금", "등록", "선명함", "1 / 6"] {
        assert!(st.has(text), "{text}: {:?}", st.all());
    }
    assert!(!st.has("카메라 내리기"));
    only_allowed(&st);
    assert!(!st.doc().focus);
    st.press("선명함");
    assert!(st.doc().focus && model::bottom(st.doc()).on, "표시 칸을 누르면 초록, 다음이 흰 버튼");
    assert!(st.has("2 / 6") && !st.has("1 / 6"), "초록이 하나 늘었다: {:?}", st.all());
    st.press("선명함");
    assert!(!st.doc().focus && st.has("1 / 6"));
    let l = st.lay();
    let (mark, text) = check_parts(&l);
    assert!(text.contains_rect(st.rect("선명함")) && st.rect("선명함").left() - mark.right() >= 10.0, "{:?}", st.rect("선명함"));
    st.click(pos2(l.a.right() - 6.0, l.a.bottom() - 6.0));
    assert!(st.doc().focus);
    st.click(mark.center());
    assert!(!st.doc().focus);
    st.click(pos2(l.a.center().x, l.bar.center().y));
    assert!(!st.doc().focus);
    st.go(Step::Height);
    assert!(st.has("카메라 내리기") && !st.has("선명함"));
    st.go(Step::Focus);
    st.press("다음");
    assert_eq!(st.doc().cur(), Step::Bright);
    for text in ["어두움", "자동 튜닝", "되돌리기", "1 / 6"] {
        assert!(st.has(text), "{text}: {:?}", st.all());
    }
    assert_eq!(st.count("105"), 2);
    only_allowed(&st);
    let l = st.lay();
    assert!(l.a_left.contains_rect(st.rect("되돌리기")) && l.a_right.contains_rect(st.rect("자동 튜닝")));
    st.press("되돌리기");
    assert!(b.sent(old::EASY_UNDO).is_empty(), "되돌릴 것이 없으면 눌리지 않는다");
    b.set(old::EASY_STATE, STATE_RUN);
    st.press("자동 튜닝");
    assert_eq!(b.sent(old::EASY_START).len(), 1);
    st.run(5);
    assert!(st.has("멈춤") && !st.has("자동 튜닝"), "{:?}", st.all());
    assert!(l.a_right.contains_rect(st.rect("멈춤")));
    assert!(!b.sent(old::EASY_STATE).is_empty());
    let looks = b.sent(model::LOOK).len();
    st.run(40);
    assert_eq!(b.sent(model::LOOK).len(), looks, "도는 동안에는 보지 않는다");
    assert!(b.sent("/api/tuning/check").is_empty(), "튜닝 화면의 검사는 보내지 않는다");
    only_allowed(&st);
    st.go(Step::Glare);
    assert!(st.has("확인") && !st.has("멈춤") && st.has("1 / 6"));
    st.go(Step::Auto);
    assert!(!st.has("카메라") && st.has("1 / 6"), "초록인 자동 점검에는 항목이 없다: {:?}", st.all());
}

#[test]
fn doctor_undo_stays_in_the_green_brightness_row_after_a_fit() {
    let b = scene(Some("on"), &auto_green());
    b.set(model::LOOK, &look_json(None, Some(140.0), true));
    let mut st = Stage::opened(&b, FULL);
    st.go(Step::Bright);
    assert!(st.has("어두움") && st.has("자동 튜닝"), "{:?}", st.all());
    b.set(old::EASY_STATE, STATE_END);
    b.set(model::LOOK, &look_json(None, None, true).replace(r#""undo": false"#, r#""undo": true"#));
    st.press("자동 튜닝");
    st.run(10);
    assert!(st.doc().fitted && st.doc().run == old::Run::Idle);
    assert_eq!(model::rows(st.doc())[Step::Bright.index()].light, Light::Green);
    assert!(st.has("되돌리기") && !st.has("자동 튜닝") && !st.has("멈춤") && !st.has("어두움"), "{:?}", st.all());
    only_allowed(&st);
    let (l, undo) = (st.lay(), st.rect("되돌리기"));
    assert!(l.a.contains_rect(undo) && !l.a_left.contains_rect(undo), "{undo:?}");
    assert!((undo.center().x - l.a.center().x).abs() <= 3.0 && (undo.center().x - st.rect("다음").center().x).abs() <= 3.0, "{undo:?} {:?}", st.rect("다음"));
    assert!(model::bottom(st.doc()).on);
    assert!(st.has("3 / 6"), "자동 점검, 높이, 밝기가 초록: {:?}", st.all());
    st.press("되돌리기");
    assert_eq!(b.sent(old::EASY_UNDO).len(), 1);
}

#[test]
fn doctor_waiting_shows_one_line_and_asks_nothing_but_auto() {
    let b = scene(Some("on"), &auto_green());
    let mut st = Stage::opened(&b, FULL);
    st.run(3);
    const CAM: &str = "연결됨 · Basler a2A2048-114ucBAS";
    assert!(st.sub(Step::Bright) == Some("105".into()) && st.sub(Step::Glare) == Some("5".into()) && st.has(CAM) && st.has("3 / 6"), "{:?}", st.all());
    b.set(model::AUTO, &auto_wait());
    st.run(15);
    assert!(st.doc().waiting);
    assert!(st.has("카메라 기다림"), "{:?}", st.all());
    assert!(st.sub(Step::Bright).is_none() && st.sub(Step::Glare).is_none() && !st.has("105") && !st.has(CAM) && st.has("0 / 6") && !st.has("3 / 6"), "{:?}", st.all());
    only_allowed(&st);
    let looks = b.sent(model::LOOK).len();
    st.run(60);
    assert_eq!(b.sent(model::LOOK).len(), looks, "기다리는 동안에는 보지 않는다");
    assert!(st.doc().seen.is_some(), "앞에 본 것은 들고 있다");
    st.go(Step::Test);
    assert!(!st.has("0/5") && st.has("카메라 기다림") && b.sent(model::TEST_START).is_empty(), "{:?}", st.all());
    only_allowed(&st);
    st.go(Step::Height);
    b.set(model::AUTO, &auto_green());
    st.run(15);
    assert!(!st.doc().waiting && !st.has("카메라 기다림"));
    assert!(st.sub(Step::Bright) == Some("105".into()) && st.has(CAM) && st.has("3 / 6"), "돌아오면 다시 보인다: {:?}", st.all());
    assert!(b.sent(model::LOOK).len() > looks);
    st.go(Step::Test);
    assert!(st.has("0/5"));
}

#[test]
fn doctor_test_step_shoots_asks_and_finishes_into_the_welcome_screen() {
    let b = scene(Some("on"), &auto_json(("green", ""), ("green", "", "21.4"), ("green", ""), false));
    let mut st = Stage::opened(&b, FULL);
    st.go(Step::Test);
    assert_eq!(b.sent(model::TEST_START), ["{}"], "처음 들어설 때 한 번");
    for text in ["1면", "2면", "3면", "4면", "5면", "사진 찍기", "끝내기", "0/5", "3 / 6"] {
        assert!(st.has(text), "{text}: {:?}", st.all());
    }
    assert!(!st.has("6 / 6"));
    only_allowed(&st);
    st.press("끝내기");
    assert!(b.sent(model::FINISH).is_empty());
    b.set(model::TEST, &test_json(1, ("green", "", "0.0"), ["green", "", "", "", ""], false));
    st.press("사진 찍기");
    assert_eq!(b.sent(model::TEST), [r#"{"face": 1}"#]);
    assert!(st.has("1/5"));
    b.set(model::TEST, r#"{"ok": true, "ask": {"face": 2}}"#);
    st.press("사진 찍기");
    assert!(st.has("2면 맞음") && st.has("다시 찍기") && !st.has("사진 찍기"), "{:?}", st.all());
    assert!(st.lay().a_left.contains_rect(st.rect("다시 찍기")) && st.lay().a_right.contains_rect(st.rect("2면 맞음")));
    only_allowed(&st);
    b.set(model::PICK, &test_json(2, ("green", "", "0.0"), ["green", "green", "", "", ""], false));
    st.press("2면 맞음");
    assert_eq!(b.sent(model::PICK), [r#"{"face": 2}"#]);
    assert!(st.has("2/5") && st.has("사진 찍기"));
    b.set(model::TEST, &test_json(3, ("red", "other_face", "5"), ["green", "green", "red", "", ""], false));
    st.press("사진 찍기");
    assert!(st.has("다른 면"), "{:?}", st.all());
    only_allowed(&st);
    for (n, lights) in [(3, ["green", "green", "green", "", ""]), (4, ["green", "green", "green", "green", ""]), (5, ["green"; 5])] {
        b.set(model::TEST, &test_json(n, ("green", "", "0.0"), lights, n == 5));
        st.press("사진 찍기");
    }
    assert_eq!(b.sent(model::TEST).len(), 6);
    assert!(st.has("5/5") && !st.has("다른 면"));
    assert!(st.has("4 / 6"), "다섯 면이 초록이면 시험 검사도 초록: {:?}", st.all());
    b.set(model::AUTO, &auto_json(("green", ""), ("green", "", "21.4"), ("green", ""), true));
    st.run(12);
    b.set(model::FINISH, r#"{"error": "끝낼 수 없습니다"}"#);
    st.press("끝내기");
    assert_eq!(b.sent(model::FINISH), [r#"{"focus": false, "glare": false}"#]);
    assert!(st.has("끝낼 수 없습니다") && is_open(&st.s));
    assert!(st.lay().err.contains_rect(st.rect("끝낼 수 없습니다")), "거절 글은 끝내기 바로 위에");
    b.set(model::FINISH, WELCOME_JSON);
    st.press("끝내기");
    assert!(st.doc().welcome.is_some());
    let mut texts = st.all();
    texts.sort();
    let mut want: Vec<String> = ["설치 점검", "닫기", "1", "2", "3", "4", "5", "6", "점검이 끝났습니다", "Part 01", "2024-10-23", "1면", "2면", "3면", "4면", "5면", "자동 점검", "높이", "초점", "밝기", "빛 반사", "시험 검사", "검사 시작"].iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(texts, want);
    let l = st.lay();
    assert!(st.texts.iter().all(|(t, r)| t.is_empty() || l.popup.contains_rect(*r)));
    let p = l.cells[1].center();
    st.click(p);
    assert!(st.doc().welcome.is_some() && is_open(&st.s));
    let asked = b.doctor_paths().len();
    st.run(30);
    assert_eq!(b.doctor_paths().len(), asked, "환영 화면에서는 묻지 않는다");
    st.s.tab = Tab::Records;
    st.press("검사 시작");
    assert!(!is_open(&st.s) && st.s.tab == Tab::Inspect);
    assert_eq!(b.sent(model::CLOSE), ["{}"]);
    let mut st = Stage::opened(&b, FULL);
    st.go(Step::Test);
    b.set(model::FINISH, WELCOME_JSON);
    st.run(12);
    st.press("끝내기");
    assert!(st.doc().welcome.is_some());
    st.s.tab = Tab::Records;
    st.key(egui::Key::Escape);
    assert!(!is_open(&st.s) && st.s.tab == Tab::Inspect);
    let closes = b.sent(model::CLOSE).len();
    let mut st = Stage::opened(&b, FULL);
    st.go(Step::Test);
    st.run(12);
    st.press("끝내기");
    assert!(st.doc().welcome.is_some());
    st.s.tab = Tab::Records;
    st.run(2);
    st.press("닫기");
    assert!(!is_open(&st.s) && st.s.tab == Tab::Inspect, "{:?}", st.s.tab);
    assert_eq!(b.sent(model::CLOSE).len(), closes + 1);
}

#[test]
fn doctor_held_result_is_released_and_small_windows_keep_every_step() {
    let b = scene(Some("on"), &auto_green());
    *b.holding.lock().unwrap() = true;
    let mut st = Stage::opened(&b, SMALL);
    st.run(25);
    let n = b.sent(old::EASY_RELEASE).len();
    assert!((1..=4).contains(&n), "1초에 한 번을 넘지 않는다: {n}");
    *b.holding.lock().unwrap() = false;
    let l = st.lay();
    for step in STEPS {
        st.go(step);
        let names: Vec<Rect> = STEPS.iter().map(|s| st.texts.iter().find(|(t, r)| t == s.name() && l.rail.contains_rect(*r)).unwrap_or_else(|| panic!("{step:?}: 진행 줄에 {s:?} 가 없다")).1).collect();
        for (r, cell) in names.iter().zip(l.cells) {
            assert!(cell.shrink(2.0).contains_rect(*r) && r.width() > 10.0, "{step:?} {r:?}");
        }
        assert!(names.windows(2).all(|w| w[1].left() > w[0].right() + 8.0), "{step:?} {names:?}");
        assert_eq!(model::progress(st.doc()), (3, 6), "{step:?}");
        assert!(l.count.contains_rect(st.rect("3 / 6")), "{step:?}");
        assert!(st.texts.iter().any(|(t, r)| t == step.name() && l.t.contains_rect(*r)), "{step:?}");
        let next = st.rect(if step == Step::Test { "끝내기" } else { "다음" });
        assert!(l.next.contains_rect(next) && l.popup.contains_rect(next), "{step:?}");
        assert!(st.texts.iter().all(|(t, r)| t.is_empty() || (l.popup.contains_rect(*r) && r.width() > 0.0 && r.height() > 0.0)), "{step:?}: {:?}", st.texts);
        only_allowed(&st);
    }
}

#[test]
fn doctor_popup_blocks_the_screen_under_it() {
    let b = scene(Some("on"), &auto_green());
    let mut st = Stage::new(&b, FULL);
    let at = |st: &Stage, text: &str| st.under.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text}: {:?}", st.all())).1.center();
    let (set, rec, shoot) = (at(&st, "설정"), at(&st, "기록"), at(&st, "사진 찍기"));
    request_open(&st.ctx);
    st.run(5);
    assert!(is_open(&st.s));
    let l = st.lay();
    assert!(!l.popup.contains(set) && !l.popup.contains(rec) && l.popup.contains(shoot));
    let n0 = b.paths().len();
    let cur = st.doc().cur();
    for p in [set, rec, pos2(40.0, 540.0), pos2(960.0, 1050.0), shoot] {
        st.click(p);
        assert!(is_open(&st.s) && !st.s.drawer && st.s.tab == Tab::Inspect && st.doc().cur() == cur && !st.s.inspect.capturing, "{p:?}");
    }
    assert!(b.paths()[n0..].iter().all(|p| p.starts_with(model::PREFIX)), "{:?}", &b.paths()[n0..]);
    st.key(egui::Key::Escape);
    st.click(set);
    assert!(!is_open(&st.s) && st.s.drawer);
}

#[test]
fn doctor_popup_keeps_the_screen_under_it_quiet() {
    let b = scene(Some("on"), &auto_green());
    *b.holding.lock().unwrap() = true;
    let mut st = Stage::opened(&b, FULL);
    let n0 = b.paths().len();
    st.run(30);
    let sent = b.paths()[n0..].to_vec();
    assert!(sent.iter().any(|p| p == model::AUTO) && sent.iter().any(|p| p == old::EASY_RELEASE), "{sent:?}");
    assert!(sent.iter().all(|p| p.starts_with(model::PREFIX) || p == old::EASY_RELEASE), "{sent:?}");
    for text in ["설정", "검사", "기록"] {
        assert!(st.under_has(text) && !st.has(text), "{text}");
    }
    let d = crate::gui::wake(&st.s, st.t0 + Duration::from_millis(st.ms)).unwrap();
    assert!(d <= model::IDLE_WAKE, "{d:?}");
}

#[test]
fn doctor_popup_hides_the_ask_window_of_the_screen_under_it() {
    let b = scene(Some("on"), &auto_green());
    let mut st = Stage::opened(&b, FULL);
    const Q: &str = "새 부품을 시작할까요?";
    st.s.inspect.ask = Some(Q.into());
    st.run(3);
    assert!(is_open(&st.s) && !st.under_has(Q), "{:?}", st.under);
    st.go(Step::Glare);
    st.key(egui::Key::Escape);
    assert!(!is_open(&st.s) && st.s.inspect.ask.is_some());
    assert!(st.has(Q), "닫으면 다시 보인다: {:?}", st.all());
}

#[test]
fn doctor_popup_opens_over_the_records_tab() {
    let b = scene(Some("on"), &auto_green());
    let mut st = Stage::new(&b, FULL);
    st.s.tab = Tab::Records;
    st.run(3);
    request_open(&st.ctx);
    st.run(5);
    assert!(is_open(&st.s) && st.s.tab == Tab::Records);
    assert_eq!(st.doc().cur(), Step::Height);
    st.run(3);
    assert!(st.has("설치 점검") && st.has("3 / 6") && st.under_has("설정"), "{:?}", st.all());
    only_allowed(&st);
    st.press("다음");
    assert_eq!(st.doc().cur(), Step::Focus);
    st.go(Step::Bright);
    assert!(crate::gui::wake(&st.s, st.t0 + Duration::from_millis(st.ms)).is_some());
    st.key(egui::Key::Escape);
    assert!(!is_open(&st.s) && st.s.tab == Tab::Records && !st.has("설치 점검"));
    assert_eq!(b.sent(model::CLOSE), ["{}"]);
    request_open(&st.ctx);
    st.run(5);
    assert!(is_open(&st.s) && st.doc().welcome.is_none());
    st.press("닫기");
    assert!(!is_open(&st.s) && st.s.tab == Tab::Records);
}
