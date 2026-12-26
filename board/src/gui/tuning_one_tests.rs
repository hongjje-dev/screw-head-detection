//! 한 화면 튜닝을 가짜 Backend 로 창 없이 그려 보는 시험.

use super::super::model::Run;
use super::super::one_model::tests::view as cam_view;
use super::*;
use crate::camera::CamInfo;
use crate::gui::fake::Fake;
use crate::gui::{Backend, Reply, Textures, View};
use crate::store::{Py, dumps, loads};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Canned {
    fake: Fake,
    replies: Vec<(&'static str, String)>,
    seen: Mutex<Vec<(String, String)>>,
    view: Mutex<Option<TuneView>>,
    rows: AtomicUsize,
    holding: bool,
    lost: bool,
    screw: bool,
    bright: Option<f64>,
}

impl Backend for Canned {
    fn state(&self) -> std::sync::Arc<Py> {
        let st = self.fake.state();
        let Py::Dict(d) = &*st else { return st };
        let mut d = d.clone().with("holding", Py::Bool(self.holding));
        if self.lost {
            d = d.with("camera_ok", Py::Bool(false)).with("camera", Py::Str("Basler: 카메라가 끊겼습니다. 다시 찾는 중".into()));
        }
        if self.screw {
            let Py::Dict(set) = d.at("settings").clone() else { panic!() };
            d = d.with("settings", Py::Dict(set.with(crate::settings::RECOGNIZE_KEY, Py::Str(crate::recognize::SCREW.into()))));
        }
        std::sync::Arc::new(Py::Dict(d))
    }
    fn act(&self, a: &Action) -> Py {
        self.seen.lock().unwrap().push((a.path.clone(), dumps(&a.body)));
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
    fn cam_info(&self) -> Option<CamInfo> {
        Some(CamInfo { brightness: self.bright, fps: Some(19.6), basler: true, ..CamInfo::default() })
    }
    fn tuning(&self) -> Option<TuneView> {
        panic!("한 화면 튜닝은 tuning() 을 부르지 않는다 (카메라 스레드가 모든 값을 거듭 읽게 된다)");
    }
    fn tuning_rows(&self) -> Option<TuneView> {
        self.rows.fetch_add(1, Ordering::SeqCst);
        self.view.lock().unwrap().clone()
    }
}

impl Canned {
    fn paths(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().map(|(p, _)| p.clone()).collect()
    }
    fn sent(&self, path: &str) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|(p, _)| p == path).map(|(_, d)| d.clone()).collect()
    }
}

const STATE_IDLE: &str = r#"{"ok": true, "running": false, "phase": "idle", "done": 0, "total": 0, "outcome": null, "undo": true, "start": null, "steps": []}"#;
const STATE_RUN: &str = r#"{"ok": true, "running": true, "phase": "fit", "done": 6, "total": 12, "outcome": null, "undo": true,
    "start": {"exposure_us": 12000.0, "gain_db": 4.0, "gamma": 0.9}, "steps": [{"phase": "fit", "exposure_us": 16667.0, "gain_db": 1.2, "gamma": 0.9}]}"#;
const CHECK_GOOD: &str = r#"{"ok": true, "found": 4, "expected": 4, "missing": 0, "read": 3, "unread": 1, "clipped": 0.4, "w": 1024, "h": 768,
    "shapes": [{"op": "circle", "center": [512, 384], "radius": 20, "color": [255, 200, 80], "thickness": 4}], "undo": true}"#;

fn scene(replies: Vec<(&'static str, &str)>) -> Canned {
    let fake = Fake::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gui_a/scenes/preview")).unwrap();
    Canned {
        fake,
        replies: replies.into_iter().map(|(p, j)| (p, j.to_string())).collect(),
        seen: Mutex::new(vec![]),
        view: Mutex::new(Some(cam_view())),
        rows: AtomicUsize::new(0),
        holding: false,
        lost: false,
        screw: false,
        bright: Some(90.0),
    }
}

fn good() -> Canned {
    scene(vec![(old::EASY_STATE, STATE_IDLE), (old::EASY_CHECK, CHECK_GOOD)])
}

enum In {
    Click(egui::Pos2),
    Key(egui::Key),
    Request,
    Wheel(egui::Pos2),
    Idle,
    Press(egui::Pos2),
    Release(egui::Pos2),
}

fn run_at(b: &Canned, size: (f32, f32), s: UiState, ins: &[In], step_ms: u64) -> (Vec<String>, UiState, Vec<(String, Rect)>) {
    let ctx = egui::Context::default();
    theme::style(&ctx);
    let mut tex = Textures::default();
    let mut s = s;
    let mut texts = vec![];
    let frames = 3 + ins.len() * 2 + 2;
    thread_local! {
        static BASE: Instant = Instant::now();
        static USED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    let t0 = BASE.with(|b| *b) + Duration::from_millis(USED.with(|u| u.replace(u.get() + step_ms * frames as u64)));
    for i in 0..frames {
        let st = b.state();
        tex.begin_frame();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1));
        let mut events = vec![];
        let step = if i >= 3 { ins.get((i - 3) / 2) } else { None };
        let first = i >= 3 && (i - 3) % 2 == 0;
        let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let key = |key: egui::Key, pressed: bool| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        match step {
            Some(In::Click(p)) if first => events = vec![egui::Event::PointerMoved(*p), button(*p, true)],
            Some(In::Click(p)) => events = vec![button(*p, false), egui::Event::PointerGone],
            Some(In::Key(k)) => events = vec![key(*k, first)],
            Some(In::Press(p)) if first => events = vec![egui::Event::PointerMoved(*p), button(*p, true)],
            Some(In::Release(p)) if first => events = vec![button(*p, false), egui::Event::PointerGone],
            Some(In::Request) if first => crate::gui::tuning::request_open(&ctx),
            Some(In::Wheel(p)) if first => events = vec![egui::Event::PointerMoved(*p), egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: vec2(0.0, -1.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Default::default() }],
            _ => {}
        }
        let raw = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut acts = vec![];
        let out = ctx.run_ui(raw, |ui| {
            let mut f = Frame { st: &st, backend: b, tex: &mut tex, now: t0 + Duration::from_millis(step_ms * i as u64) };
            acts.extend(crate::gui::draw(ui, &mut s, &mut f));
        });
        for a in acts {
            let body = b.act(&a);
            crate::gui::tuning::on_reply(&mut s, &Reply { action: a, body });
        }
        texts.clear();
        fn walk(sh: &egui::Shape, at: Rect, texts: &mut Vec<(String, Rect)>) {
            match sh {
                egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, at, texts)),
                egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), t.visual_bounding_rect().intersect(at))),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, c.clip_rect, &mut texts));
    }
    (texts.iter().map(|(t, _)| t.clone()).collect(), s, texts)
}

fn run(b: &Canned, size: (f32, f32), s: UiState, ins: &[In]) -> (Vec<String>, UiState) {
    let (t, s, _) = run_at(b, size, s, ins, 400);
    (t, s)
}

fn opened_on(b: &Canned) -> UiState {
    let mut s = UiState::default();
    for a in crate::gui::tuning::open_one(&mut s) {
        let body = b.act(&a);
        crate::gui::tuning::on_reply(&mut s, &Reply { action: a, body });
    }
    s
}

const FULL: (f32, f32) = (1920.0, 1080.0);
const SMALL: (f32, f32) = (1024.0, 600.0);

fn lay(size: (f32, f32)) -> Lay {
    layout(Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1)).shrink(theme::GAP))
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn bar_at(l: &Lay, g: usize, line: usize) -> Rect {
    bar_rect(l, group_lays(l, l.list.top())[g].lines[line])
}

fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

fn near(a: Rect, b: Rect) -> bool {
    (a.min - b.min).length() < 0.01 && (a.max - b.max).length() < 0.01
}

#[test]
fn layout_at_1080_is_the_drawing() {
    let l = lay(FULL);
    assert_eq!(l.k, 1.0);
    for (name, got, want) in [
        ("제목 줄", l.head, r(8.0, 8.0, 1912.0, 60.0)),
        ("닫기", l.close, r(1764.0, 16.0, 1904.0, 52.0)),
        ("오른쪽 칸", l.side, r(1272.0, 68.0, 1912.0, 1072.0)),
        ("카메라 화면", l.pic, r(8.0, 68.0, 1264.0, 1000.0)),
        ("점", l.dots, r(8.0, 1008.0, 1264.0, 1072.0)),
        ("자동 튜닝", l.big, r(1286.0, 82.0, 1898.0, 146.0)),
        ("진행 막대", l.slot, r(1286.0, 152.0, 1898.0, 166.0)),
        ("값 묶음", l.list, r(1286.0, 174.0, 1898.0, 1002.0)),
        ("되돌리기", l.undo, r(1286.0, 1010.0, 1898.0, 1058.0)),
    ] {
        assert!(near(got, want), "{name}: {got:?} != {want:?}");
    }
    assert_eq!((l.g_head_big, l.row_big, l.g_head, l.row_h, l.g_pad, l.g_gap, l.g_in, l.name_w, l.val_w), (44.0, 48.0, 34.0, 44.0, 6.0, 9.0, 14.0, 132.0, 112.0));
    assert_eq!((l.f_name, l.f_val, l.f_val_big, l.f_head), (16.0, 18.0, 22.0, 16.0));
    assert_eq!(model::GROUPS.iter().map(group_lines).collect::<Vec<_>>(), [3, 5, 3, 2], "사진 묶음의 글 칸 넷은 두 줄이다");
    assert_eq!(model::GROUPS.iter().map(|g| group_h(&l, g)).collect::<Vec<_>>(), [194.0, 260.0, 172.0, 128.0]);
    assert_eq!(groups_height(&l), 781.0);
    assert!(!scrolls(&l));
    let g = group_lays(&l, l.list.top());
    assert!(near(g[0].card, r(1286.0, 174.0, 1898.0, 368.0)) && near(g[0].head, r(1300.0, 174.0, 1884.0, 218.0)));
    assert!(near(g[0].lines[1], r(1300.0, 266.0, 1884.0, 314.0)) && near(g[3].card, r(1286.0, 827.0, 1898.0, 955.0)));
    let bar = bar_at(&l, 0, 1);
    assert!(near(bar, r(1438.0, 266.0, 1766.0, 314.0)));
    assert_eq!((knob_at(bar, 0.0), knob_at(bar, 1.0)), (1448.0, 1756.0));
    let (top, bot) = mark_span(g[0].lines[1]);
    assert!(top >= bar.center().y + 8.0 && (bot - top - 9.0).abs() < 0.01 && bot <= g[0].lines[1].bottom());
    let (ir, _) = cam::fit_contain(1024.0, 768.0, l.pic).unwrap();
    assert_eq!((ir.width().round(), ir.height().round()), (1243.0, 932.0));
}

#[test]
fn layout_fits_smaller_windows_and_only_the_list_scrolls() {
    for (size, k, side_w, pic, list_h, need, scroll) in [
        ((1600.0, 900.0), 0.83, 532.0, (1029.0, 772.0), 687.0, 649.0, false),
        ((1280.0, 720.0), 0.66, 425.0, (808.0, 606.0), 539.0, 522.0, false),
        ((1024.0, 600.0), 0.60, 400.0, (600.0, 450.0), 422.0, 491.0, true),
        ((800.0, 480.0), 0.60, 400.0, (376.0, 282.0), 302.0, 491.0, true),
    ] {
        let l = lay(size);
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1)).shrink(theme::GAP);
        assert!((l.k - k).abs() < 0.006, "{size:?}: k {}", l.k);
        assert_eq!(l.side.width(), side_w, "{size:?}");
        let (ir, _) = cam::fit_contain(1024.0, 768.0, l.pic).unwrap();
        assert!((ir.width() - pic.0).abs() < 1.5 && (ir.height() - pic.1).abs() < 1.5, "{size:?}: {ir:?}");
        assert!((l.list.height() - list_h).abs() < 1.5 && (groups_height(&l) - need).abs() < 1.5, "{size:?}: {} / {}", l.list.height(), groups_height(&l));
        assert_eq!(scrolls(&l), scroll, "{size:?}");
        let parts = [l.head, l.pic, l.dots, l.big, l.slot, l.list, l.undo];
        for (i, a) in parts.iter().enumerate() {
            assert!(area.expand(0.01).contains_rect(*a) && a.width() > 0.0 && a.height() > 0.0, "{size:?}: {i} {a:?}");
            for b in &parts[i + 1..] {
                assert!(!a.shrink(0.01).intersects(b.shrink(0.01)), "{size:?}: {a:?} / {b:?}");
            }
        }
        assert!(l.head.contains_rect(l.close) && l.side.contains_rect(l.list) && l.side.contains_rect(l.big) && l.side.contains_rect(l.undo));
        assert!(l.pic.height() > area.height() / 2.0, "{size:?}");
        assert!(l.f_name >= 13.0 && l.f_val >= 14.0 && l.f_val_big >= 15.0);
        assert!(bar_at(&l, 0, 0).width() >= 150.0, "{size:?}: {}", bar_at(&l, 0, 0).width());
        let cells = dot_cells(&l);
        assert!(cells.iter().all(|c| l.dots.expand(0.01).contains_rect(*c)) && cells[0].right() <= cells[1].left() + 0.01 && cells[1].right() <= cells[2].left() + 0.01);
    }
    let l = lay(SMALL);
    let g = group_lays(&l, l.list.top());
    assert!(g[2].card.bottom() <= l.list.bottom() && g[3].card.top() < l.list.bottom() && g[3].card.bottom() > l.list.bottom());
    assert_eq!(g[0].card.right(), l.list.right() - 10.0);
}

#[test]
fn the_screen_shows_names_and_numbers_only() {
    let b = good();
    let (texts, s) = run(&b, FULL, opened_on(&b), &[]);
    let want = [
        "카메라 튜닝", "연결됨 · Basler a2A2048-114ucBAS", "닫기", "자동 튜닝", "되돌리기", "빛 반사", "나사 4/4", "선 3/4",
        "밝기", "90", "노출 시간", "12.0 ms", "게인", "4.0 dB", "감마", "0.90",
        "색", "화이트 밸런스 자동", "빨강 비율", "1.00", "초록 비율", "1.20", "파랑 비율", "1.55", "채도", "1.00", "색조", "0 도",
        "화질", "밝기 보정", "0.00", "대비", "0.00", "블랙 레벨", "0",
        "사진", "사진 크기", "1024 × 768", "초당 장수", "20", "좌우 뒤집기", "끔", "상하 뒤집기", "끔",
    ];
    assert_eq!(sorted(texts.clone()), sorted(want.iter().map(|t| t.to_string()).collect()), "{texts:?}");
    assert!(s.tune.one.open && crate::gui::tuning::is_open(&s) && !s.tune.m.open);
    assert_eq!(b.paths()[..3], [old::EASY_RELEASE, old::EASY_STATE, old::EASY_CHECK], "열 때: 고정 풀기, 상태, 검사");
    assert!(!b.paths().iter().any(|p| p == "/api/tuning/files"), "예전 화면의 요청은 보내지 않는다");
    let n = b.rows.load(Ordering::SeqCst);
    let (_, s, _) = run_at(&b, FULL, s, &[], 50);
    let more = b.rows.load(Ordering::SeqCst) - n;
    assert!((1..=2).contains(&more), "화면 5장 (0.2초) 에 {more} 번");
    assert!(!s.tune.one.unsaved);
}

#[test]
fn screw_recognition_leaves_two_dots_in_the_middle() {
    let line = good();
    let (all, _) = run(&line, FULL, opened_on(&line), &[]);
    let check = CHECK_GOOD.replace(r#""read": 3, "unread": 1"#, r#""read": null, "unread": null"#);
    let b = Canned { screw: true, ..scene(vec![(old::EASY_STATE, STATE_IDLE), (old::EASY_CHECK, &check)]) };
    let (texts, _, at) = run_at(&b, FULL, opened_on(&b), &[], 400);
    assert_eq!(sorted(texts.clone()), sorted(all.into_iter().filter(|t| t != "선 3/4").collect()), "{texts:?}");
    let l = lay(FULL);
    let x = |t: &str| at.iter().find(|a| a.0 == t).unwrap().1.center().x;
    let cells = dot_cells(&l);
    let (step, a, c) = (cells[1].center().x - cells[0].center().x, x("빛 반사"), x("나사 4/4"));
    assert!((c - a - step).abs() < 12.0, "칸 사이는 그대로: {a} {c}");
    assert!(((a + c) / 2.0 - l.dots.center().x).abs() < 25.0, "가운데 (점의 폭만큼 오른쪽): {a} {c} {:?}", l.dots);
}

#[test]
fn the_settings_button_opens_the_one_screen_and_the_old_key_opens_the_old_screen() {
    let b = good();
    let (texts, s) = run(&b, FULL, UiState { drawer: true, ..UiState::default() }, &[In::Request]);
    assert!(crate::gui::tuning::is_open(&s) && s.tune.one.open && !s.tune.m.open && !s.tune.m.easy.on && !s.drawer, "서랍이 닫히고 한 화면 튜닝이 열린다");
    assert!(texts.iter().any(|t| t == "자동 튜닝") && texts.iter().any(|t| t == "화질") && !texts.iter().any(|t| t == "고급"), "{texts:?}");
    assert!(s.tune.one.check.is_some(), "열자마자 검사한 답이 왔다");
    let n = b.paths().len();
    let (_, s) = run(&b, FULL, s, &[In::Key(egui::Key::Escape)]);
    assert!(!crate::gui::tuning::is_open(&s) && s.tune.one_view.is_none());
    assert!(b.paths()[n..].iter().all(|p| p == old::EASY_CHECK), "{:?}", &b.paths()[n..]);
    let st = b.fake.state();
    let Py::Dict(d) = &*st else { panic!() };
    let Py::Dict(set) = d.get("settings").unwrap().clone() else { panic!() };
    let old_st = Py::Dict(d.clone().with("settings", Py::Dict(set.with(crate::settings::TUNING_SCREEN_KEY, Py::Str("old".into())))));
    assert!(crate::gui::tuning::old_screen(&old_st) && !crate::gui::tuning::old_screen(&st));
    let mut s = UiState::default();
    let acts = crate::gui::tuning::open_button(&mut s, &old_st);
    assert_eq!(acts.iter().map(|a| a.path.as_str()).collect::<Vec<_>>(), ["/api/tuning/files"]);
    assert!(crate::gui::tuning::is_open(&s) && s.tune.m.open && !s.tune.m.easy.on && !s.tune.m.easy.under && !s.tune.one.open);
    crate::gui::tuning::close(&mut s);
    assert!(!crate::gui::tuning::is_open(&s), "쉬운 화면으로 돌아가지 않고 닫힌다");
    let mut s = UiState::default();
    let _ = crate::gui::tuning::open_button(&mut s, &st);
    assert!(s.tune.one.open && !s.tune.m.open);
}

#[test]
fn a_click_on_a_bar_sends_the_rows_value_and_the_box_sends_white_balance() {
    let b = good();
    let l = lay(FULL);
    let bar = bar_at(&l, 0, 1);
    let (_, s, _) = run_at(&b, FULL, opened_on(&b), &[In::Click(bar.center())], 100);
    assert_eq!(b.sent(model::SET), [r#"{"key": "Gain", "value": 9.0}"#]);
    assert!(s.tune.one.unsaved && s.tune.one.hand_at.is_some());
    let b = good();
    let (_, _) = run(&b, FULL, opened_on(&b), &[In::Click(bar_at(&l, 1, 0).center())]);
    assert!(b.sent(model::SET).is_empty(), "{:?}", b.sent(model::SET));
    let b = good();
    let head = group_lays(&l, l.list.top())[1].head;
    let (_, s) = run(&b, FULL, opened_on(&b), &[In::Click(pos2(head.right() - 60.0, head.center().y))]);
    assert_eq!(b.sent(model::SET), [r#"{"key": "BalanceWhiteAuto", "value": "Off"}"#]);
    b.view.lock().unwrap().as_mut().unwrap().readings.iter_mut().find(|r| r.key == "BalanceWhiteAuto").unwrap().text = Some("Off".into());
    let (_, _) = run(&b, FULL, s, &[In::Click(bar_at(&l, 1, 0).center())]);
    assert_eq!(b.sent(model::SET)[1..], [r#"{"key": "BalanceRatio[Red]", "value": 1.75}"#]);
    let b = good();
    let (texts, _) = run(&b, FULL, opened_on(&b), &[In::Click(bar_at(&l, 0, 0).center())]);
    assert_eq!(b.sent(model::SET), [r#"{"key": "ExposureTime", "value": 8944.0}"#]);
    assert!(texts.iter().any(|t| t == "8.9 ms"), "손의 값을 바로 보인다: {texts:?}");
    let b = good();
    let photo = &group_lays(&l, l.list.top())[3];
    let (_, _) = run(&b, FULL, opened_on(&b), &[In::Click(photo.lines[0].center()), In::Click(photo.lines[1].right_center() - vec2(20.0, 0.0))]);
    assert!(b.sent(model::SET).is_empty());
}

#[test]
fn a_bar_held_down_without_moving_sends_its_value_once() {
    let l = lay(FULL);
    let b = good();
    let p = bar_at(&l, 0, 0).center();
    let hold = |p: egui::Pos2| vec![In::Press(p), In::Idle, In::Idle, In::Idle, In::Idle, In::Idle, In::Release(p)];
    let (texts, s, _) = run_at(&b, FULL, opened_on(&b), &hold(p), 100);
    assert_eq!(b.sent(model::SET), [r#"{"key": "ExposureTime", "value": 8944.0}"#]);
    assert!(texts.iter().any(|t| t == "8.9 ms"), "{texts:?}");
    assert_eq!(s.tune.one.sets_out, 0, "답을 다 받았다");
    let b = good();
    let (_, _, _) = run_at(&b, FULL, opened_on(&b), &hold(bar_at(&l, 0, 1).center()), 100);
    assert_eq!(b.sent(model::SET), [r#"{"key": "Gain", "value": 9.0}"#]);
}

#[test]
fn arrow_keys_move_the_focused_bar_one_step() {
    let b = good();
    let tabs = [In::Key(egui::Key::Tab), In::Key(egui::Key::Tab), In::Key(egui::Key::Tab)];
    let (_, s) = run(&b, FULL, opened_on(&b), &[In::Key(egui::Key::Tab), In::Key(egui::Key::Tab), In::Key(egui::Key::Tab), In::Key(egui::Key::ArrowRight)]);
    let sent = b.sent(model::SET);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let body = loads(&sent[0]).unwrap();
    assert_eq!(body.at("key").as_str(), Some("Gain"));
    assert!((body.at("value").finite_num().unwrap() - 4.1).abs() < 1e-6, "{sent:?}");
    assert!(crate::gui::tuning::is_open(&s) && s.tune.one_keys.is_empty());
    let b = good();
    let ins: Vec<In> = tabs.into_iter().chain([In::Key(egui::Key::End)]).collect();
    let (_, _) = run(&b, FULL, opened_on(&b), &ins);
    let sent = b.sent(model::SET);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!((loads(&sent[0]).unwrap().at("value").finite_num().unwrap() - 18.0).abs() < 1e-6, "{sent:?}");
}

#[test]
fn a_tab_to_a_row_below_the_view_scrolls_it_in() {
    let tiny = (800.0, 480.0);
    let b = good();
    let l = lay(tiny);
    assert!(scrolls(&l) && group_lays(&l, l.list.top())[2].lines[2].top() > l.list.bottom());
    let keys: Vec<In> = (0..10).map(|_| In::Key(egui::Key::Tab)).chain([In::Key(egui::Key::ArrowRight)]).collect();
    let (_, _, at) = run_at(&b, tiny, opened_on(&b), &keys, 400);
    assert_eq!(b.sent(model::SET), [r#"{"key": "BlackLevel", "value": 1.0}"#]);
    let name = at.iter().find(|(t, _)| t == "블랙 레벨").expect("블랙 레벨");
    assert!(l.list.expand(1.0).contains_rect(name.1) && name.1.height() > 8.0, "굴러 들어와 다 보인다: {:?} / {:?}", name.1, l.list);
    let l = lay(SMALL);
    let b = good();
    let wheel: Vec<In> = (0..8).map(|_| In::Wheel(l.list.center())).chain((0..15).map(|_| In::Idle)).collect();
    let (texts, _, at) = run_at(&b, SMALL, opened_on(&b), &wheel, 400);
    let flip = at.iter().find(|(t, _)| t == "상하 뒤집기").expect("상하 뒤집기");
    assert!(l.list.expand(1.0).contains_rect(flip.1) && flip.1.height() > 8.0, "{:?}", flip.1);
    for t in ["자동 튜닝", "되돌리기", "닫기", "빛 반사"] {
        assert!(texts.iter().any(|x| x == t), "{t}");
    }
}

#[test]
fn a_running_fit_locks_the_rows_and_does_not_read_the_camera_values() {
    let b = scene(vec![(old::EASY_STATE, STATE_RUN), (old::EASY_CHECK, r#"{"error": "자동 튜닝 중입니다. 끝나거나 멈춘 뒤에 다시 해 주세요"}"#)]);
    let l = lay(FULL);
    let ins = [In::Click(bar_at(&l, 0, 1).center()), In::Click(bar_at(&l, 2, 0).center()), In::Click(l.close.center()), In::Click(l.undo.center()), In::Key(egui::Key::Escape)];
    let (texts, s) = run(&b, FULL, opened_on(&b), &ins);
    assert!(texts.iter().any(|t| t == "멈춤") && !texts.iter().any(|t| t == "자동 튜닝"), "{texts:?}");
    assert!(crate::gui::tuning::is_open(&s) && s.tune.one.run == Run::Running, "닫기, Esc 를 눌러도 그대로다");
    assert!((s.tune.one.bar.frac - 0.5).abs() < 1e-6);
    let paths = b.paths();
    assert!(!paths.iter().any(|p| p == model::SET || p == model::SAVE || p == model::REVERT || p == old::EASY_UNDO), "{paths:?}");
    assert!(paths.iter().filter(|p| *p == old::EASY_STATE).count() >= 3, "도는 동안 상태를 거듭 묻는다");
    assert_eq!(paths.iter().filter(|p| *p == old::EASY_CHECK).count(), 1, "도는 동안 검사는 보내지 않는다");
    assert_eq!(b.rows.load(Ordering::SeqCst), 0, "도는 동안 카메라 값을 읽지 않는다");
    for t in ["16.7 ms", "1.2 dB", "0.90", "나사", "선"] {
        assert!(texts.iter().any(|x| x == t), "{t} 없음: {texts:?}");
    }
    let b = scene(vec![(old::EASY_STATE, STATE_RUN)]);
    let (_, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.big.center())]);
    assert!(b.paths().iter().any(|p| p == old::EASY_STOP));
    assert_eq!(s.tune.one.run, Run::Stopping);
}

#[test]
fn unsaved_values_light_save_and_closing_asks() {
    let b = good();
    let l = lay(FULL);
    let (texts, _) = run(&b, FULL, opened_on(&b), &[]);
    assert!(!texts.iter().any(|t| t == "저장"), "{texts:?}");
    assert!(b.sent(model::SAVE).is_empty());
    let dirty = |b: &Canned| {
        let mut g = b.view.lock().unwrap();
        let v = g.as_mut().unwrap();
        v.live.set("Gain", FVal::Num(9.0));
        v.readings.iter_mut().find(|r| r.key == "Gain").unwrap().value = Some(9.0);
        v.dirty = true;
    };
    dirty(&b);
    let (texts, s) = run(&b, FULL, opened_on(&b), &[]);
    assert!(s.tune.one.unsaved && texts.iter().any(|t| t == "9.0 dB"));
    let (texts, s) = run(&b, FULL, s, &[In::Click(l.close.center())]);
    assert!(!s.tune.one.ask_close && !texts.iter().any(|t| t == "버리기"), "{texts:?}");
    let (_, s) = run(&b, FULL, s, &[In::Idle]);
    assert!(!crate::gui::tuning::is_open(&s));
    assert_eq!((b.sent(model::SAVE), b.sent(model::REVERT).len()), (vec![r#"{"hand": true}"#.to_string()], 0));
    let b = good();
    dirty(&b);
    let (_, s) = run(&b, FULL, opened_on(&b), &[In::Key(egui::Key::Escape), In::Idle]);
    assert!(!crate::gui::tuning::is_open(&s));
    assert_eq!(b.sent(model::SAVE).len(), 1);
    let b = good();
    dirty(&b);
    let (_, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.undo.center())]);
    assert_eq!((b.sent(model::REVERT).len(), b.sent(old::EASY_UNDO).len()), (1, 0));
    assert!(s.tune.one.open);
    let b = good();
    let (_, _) = run(&b, FULL, opened_on(&b), &[In::Click(l.undo.center())]);
    assert_eq!((b.sent(model::REVERT).len(), b.sent(old::EASY_UNDO).len()), (0, 1));
    let b = good();
    dirty(&b);
    let (texts, s) = run(&b, FULL, opened_on(&b), &[]);
    assert!(s.tune.one.unsaved && !texts.iter().any(|t| t == "저장"), "{texts:?}");
}

#[test]
fn a_lost_camera_dims_the_rows_and_hides_the_needle() {
    let mut b = good();
    b.lost = true;
    {
        let mut g = b.view.lock().unwrap();
        let v = g.as_mut().unwrap();
        v.connected = false;
        v.readings.iter_mut().find(|r| r.key == "Gain").unwrap().value = Some(11.0);
    }
    let l = lay(FULL);
    let (texts, s) = run(&b, FULL, opened_on(&b), &[In::Click(bar_at(&l, 0, 1).center()), In::Click(l.big.center()), In::Idle]);
    assert!(!model::cam_ready(&s.tune.one.seen) && s.tune.one.seen.vals[model::NEEDLE].is_none());
    assert!(texts.iter().any(|t| t == "4.0 dB") && texts.iter().any(|t| t == "-") && !texts.iter().any(|t| t == "90" || t == "11.0 dB"), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("끊겼습니다")), "제목 줄에 까닭: {texts:?}");
    let paths = b.paths();
    assert!(!paths.iter().any(|p| p == model::SET || p == old::EASY_START || p == model::SAVE), "{paths:?}");
    assert_eq!(s.tune.one.run, Run::Idle);
    let b = scene(vec![(old::EASY_STATE, &format!(r#"{{"error": "{}"}}"#, crate::tuning::NOT_TUNABLE_TEXT))]);
    *b.view.lock().unwrap() = None;
    let (texts, s) = run(&b, FULL, opened_on(&b), &[In::Click(l.big.center())]);
    assert!(s.tune.one.blocked && texts.iter().any(|t| t == crate::tuning::NOT_TUNABLE_TEXT), "{texts:?}");
    assert!(texts.iter().filter(|t| *t == "-").count() >= 15 && !b.paths().iter().any(|p| p == old::EASY_START));
    let (_, s) = run(&b, FULL, s, &[In::Click(l.close.center())]);
    assert!(!crate::gui::tuning::is_open(&s));
}

#[test]
fn the_red_line_sits_on_the_picture_inside_the_window() {
    let long = "카메라 값을 읽지 못해 저장하지 못했습니다 (카메라가 연결돼 있는지 확인하세요)";
    for size in [SMALL, FULL] {
        let b = scene(vec![(old::EASY_STATE, STATE_IDLE), (old::EASY_CHECK, CHECK_GOOD), (old::EASY_START, &format!(r#"{{"error": "{long}"}}"#))]);
        let l = lay(size);
        let (_, s, at) = run_at(&b, size, opened_on(&b), &[In::Click(l.big.center())], 400);
        assert_eq!((s.tune.one.run, s.tune.one.err.as_str()), (Run::Idle, long));
        let (_, rect) = at.iter().find(|(t, _)| t == long).expect("빨간 글");
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1));
        assert!(l.pic.expand(0.5).contains_rect(*rect) && screen.contains_rect(*rect), "{size:?}: {rect:?} / {:?}", l.pic);
        assert!(rect.bottom() > l.pic.bottom() - 40.0 && rect.height() <= 2.0 * 24.0, "칸의 아래쪽에, 두 줄까지: {rect:?}");
        assert!(l.pic.contains_rect(err_rect(&l, rect.height())));
    }
}

#[test]
fn a_capture_result_held_while_opening_is_released_once_the_capture_has_ended() {
    let mut b = good();
    b.holding = true;
    let mut s0 = UiState { drawer: true, ..UiState::default() };
    s0.inspect.capturing = true;
    let (_, mut s) = run(&b, FULL, s0, &[In::Request]);
    assert!(s.tune.one.open);
    assert!(!b.paths().iter().any(|p| p == old::EASY_RELEASE), "찍는 중에는 풀기를 보내지 않는다: {:?}", b.paths());
    s.inspect.capturing = false;
    b.seen.lock().unwrap().clear();
    let (_, s) = run(&b, FULL, s, &[]);
    let n = b.paths().iter().filter(|p| *p == old::EASY_RELEASE).count();
    assert!((1..=2).contains(&n), "{n}: {:?}", b.paths());
    b.holding = false;
    b.seen.lock().unwrap().clear();
    let _ = run(&b, FULL, s, &[]);
    assert!(!b.paths().iter().any(|p| p == old::EASY_RELEASE));
}
