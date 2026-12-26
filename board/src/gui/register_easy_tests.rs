//! 쉬운 부품 등록 화면을 창 없이 그려 보는 시험.
//! 검사기를 대신하는 작은 Backend 가 요청에 답한다.

use super::model::Circle;
use super::*;
use crate::gui::fake::Fake;
use crate::gui::{Backend, Textures, View};
use crate::store::{Dict, loads};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

const FULL: (f32, f32) = (1920.0, 1080.0);
const NAME: &str = "Basler a2A2048-114ucBAS";

fn c(x: f64, y: f64, r: f64) -> Circle {
    [x / 1024.0, y / 768.0, r / 1024.0]
}

fn two() -> Vec<Circle> {
    vec![c(612.0, 470.0, 40.0), c(350.0, 395.0, 40.0)]
}

#[derive(Default)]
struct Srv {
    products: Vec<(String, usize)>,
    current: String,
    defs: HashMap<(String, usize), Vec<Circle>>,
    cam: bool,
    holding: bool,
    found: Vec<Circle>,
    drafts: i128,
    refuse_save: Option<String>,
    unit: Option<Py>,
    seen: Vec<Action>,
}

struct Mini {
    fake: Fake,
    s: Mutex<Srv>,
}

fn py_circles(cs: &[Circle]) -> Py {
    Py::List(cs.iter().map(|c| Py::List(c.iter().map(|v| Py::Float(*v)).collect())).collect())
}

fn err(text: &str) -> Py {
    Py::Dict(Dict::new().with("error", Py::from(text)))
}

fn ok() -> Py {
    Py::Dict(Dict::new().with("ok", Py::Bool(true)))
}

fn product_py(p: &(String, usize)) -> Py {
    Py::Dict(Dict::new().with("code", Py::from(p.0.as_str())).with("name", Py::from(p.0.as_str())).with("note", Py::from("")).with("faces", Py::from(p.1)))
}

impl Srv {
    fn act(&mut self, a: &Action) -> Py {
        let path = a.path.split('?').next().unwrap();
        let b = &a.body;
        let text = |k: &str| b.at(k).as_str().unwrap_or("").to_string();
        let int = |k: &str| b.at(k).as_int().unwrap_or(0) as usize;
        match path {
            model::LIST => {
                let code = a.path.split_once("product=").map_or("", |x| x.1.split('&').next().unwrap());
                let Some(p) = self.products.iter().find(|p| p.0 == code) else { return err(&format!("부품이 없습니다: {code}")) };
                let defs = (1..=p.1)
                    .map(|k| match self.defs.get(&(code.to_string(), k)) {
                        None => Py::Null,
                        Some(cs) => Py::Dict(
                            Dict::new()
                                .with("face", Py::from(k))
                                .with("count", Py::from(cs.len()))
                                .with("photo", Py::Bool(false))
                                .with("photo_v", Py::from(0usize))
                                .with("size", Py::List(vec![Py::from(1024usize), Py::from(768usize)]))
                                .with("circles", py_circles(cs)),
                        ),
                    })
                    .collect();
                Py::Dict(Dict::new().with("product", product_py(p)).with("definitions", Py::List(defs)))
            }
            model::DRAFT => {
                if !self.cam {
                    return err(register::model::REG_NO_CAM);
                }
                self.drafts += 1;
                Py::Dict(
                    Dict::new()
                        .with("ok", Py::Bool(true))
                        .with("draft", Py::Int(self.drafts))
                        .with("size", Py::List(vec![Py::from(1024usize), Py::from(768usize)]))
                        .with("circles", py_circles(&self.found))
                        .with("photo", Py::from(format!("/api/define/draft.jpg?id={}", self.drafts))),
                )
            }
            model::SAVE => {
                if let Some(e) = self.refuse_save.take() {
                    return err(&e);
                }
                let cs = b.at("circles").as_list().unwrap().iter().map(|c| std::array::from_fn(|i| c.as_list().unwrap()[i].finite_num().unwrap())).collect();
                self.defs.insert((text("product"), int("face")), cs);
                ok()
            }
            model::CLEAR => {
                self.defs.remove(&(text("product"), int("face")));
                ok()
            }
            model::PRODUCTS => {
                let (code, faces) = (text("code"), int("faces"));
                match self.products.iter_mut().find(|p| p.0 == code) {
                    Some(_) if b.at("new") == &Py::Bool(true) => return Py::Dict(Dict::new().with("error", Py::from(format!("{}: {code}", crate::store::EXISTS_TEXT))).with("exists", Py::Bool(true))),
                    Some(p) => p.1 = faces,
                    None => self.products.push((code, faces)),
                }
                ok()
            }
            _ => ok(),
        }
    }
}

impl Backend for Mini {
    fn state(&self) -> std::sync::Arc<Py> {
        let s = self.s.lock().unwrap();
        let Py::Dict(d) = (*self.fake.state()).clone() else { panic!("state.json") };
        let d = d
            .with("camera_ok", Py::Bool(s.cam))
            .with("holding", Py::Bool(s.holding))
            .with("product", s.products.iter().find(|p| p.0 == s.current).map_or(Py::Null, product_py))
            .with("products", Py::List(s.products.iter().map(product_py).collect()))
            .with("unit", s.unit.clone().unwrap_or(Py::Null));
        std::sync::Arc::new(Py::Dict(d))
    }
    fn act(&self, a: &Action) -> Py {
        let mut s = self.s.lock().unwrap();
        s.seen.push(a.clone());
        s.act(a)
    }
    fn bytes(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn view(&self) -> View {
        if self.s.lock().unwrap().cam { self.fake.view() } else { View { img: None, k: 2, shapes: Default::default(), mark: None } }
    }
    fn cam_name(&self) -> Option<String> {
        Some(NAME.into())
    }
}

impl Mini {
    fn empty() -> Mini {
        let fake = Fake::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gui_a/scenes/preview")).unwrap();
        Mini { fake, s: Mutex::new(Srv { cam: true, found: two(), ..Srv::default() }) }
    }

    fn two_products() -> Mini {
        let b = Mini::part_01();
        {
            let mut s = b.s.lock().unwrap();
            s.products.push(("PART-02".into(), 2));
            for k in 1..=2 {
                s.defs.insert(("PART-02".into(), k), (0..3).map(|j| c(200.0 + 100.0 * j as f64, 400.0, 30.0)).collect());
            }
        }
        b
    }

    fn part_01() -> Mini {
        let b = Mini::empty();
        {
            let mut s = b.s.lock().unwrap();
            s.products.push(("PART-01".into(), 5));
            s.current = "PART-01".into();
            for (k, n) in [5, 3, 6, 4, 1].into_iter().enumerate() {
                s.defs.insert(("PART-01".into(), k + 1), (0..n).map(|j| c(100.0 + 100.0 * j as f64, 300.0, 30.0)).collect());
            }
        }
        b
    }

    fn writes(&self) -> Vec<String> {
        self.paths().into_iter().filter(|p| p != model::RELEASE && p != model::DRAFT).collect()
    }

    fn paths(&self) -> Vec<String> {
        self.s.lock().unwrap().seen.iter().filter(|a| model::is_mine(a)).map(|a| a.path.split('?').next().unwrap().to_string()).collect()
    }

    fn all_paths(&self) -> Vec<String> {
        self.s.lock().unwrap().seen.iter().map(|a| a.path.clone()).collect()
    }

    fn count(&self, path: &str) -> usize {
        self.paths().iter().filter(|p| *p == path).count()
    }

    fn faces(&self, code: &str) -> Vec<Option<usize>> {
        let s = self.s.lock().unwrap();
        let n = s.products.iter().find(|p| p.0 == code).map_or(0, |p| p.1);
        (1..=n).map(|k| s.defs.get(&(code.to_string(), k)).map(Vec::len)).collect()
    }
}

struct Run<'a> {
    b: &'a Mini,
    ctx: egui::Context,
    tex: Textures,
    s: UiState,
    t0: Instant,
    ms: u64,
    size: (f32, f32),
    l: Lay,
    texts: Vec<String>,
    rings: usize,
    said: Vec<String>,
    lines: Vec<(String, bool, usize, Rect)>,
    hold: u64,
    held: Vec<(Action, u64)>,
}

fn lay(size: (f32, f32)) -> Lay {
    layout(Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1)).shrink(theme::GAP))
}

impl<'a> Run<'a> {
    fn new(b: &'a Mini, size: (f32, f32)) -> Run<'a> {
        let ctx = egui::Context::default();
        theme::style(&ctx);
        Run { b, ctx, tex: Textures::default(), s: UiState::default(), t0: Instant::now(), ms: 0, size, l: lay(size), texts: vec![], rings: 0, said: vec![], lines: vec![], hold: 0, held: vec![] }
    }

    fn open(b: &'a Mini, size: (f32, f32)) -> Run<'a> {
        let mut r = Run::new(b, size);
        r.s.reg_easy.start = true;
        r.run(1000);
        assert!(r.m().open);
        r
    }

    fn frame(&mut self, step: u64, events: Vec<egui::Event>) {
        self.ms += step;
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
        let mut due = vec![];
        self.held.retain_mut(|(a, left)| {
            *left -= 1;
            if *left == 0 {
                due.push(a.clone());
            }
            *left > 0
        });
        let waiting = !self.held.is_empty() || !due.is_empty() || acts.iter().any(|a| a.path == model::DRAFT);
        for a in acts {
            let write = [model::SAVE, model::CLEAR, model::PRODUCTS].contains(&a.path.as_str());
            assert!(!(write && waiting), "검사의 답을 기다리는 중에 나간 요청: {}", a.path);
            if self.hold > 0 && a.path == model::DRAFT { self.held.push((a, self.hold)) } else { due.push(a) }
        }
        for a in due {
            let body = self.b.act(&a);
            crate::gui::deliver(&mut self.s, Reply { action: a, body });
        }
        self.texts.clear();
        self.lines.clear();
        self.rings = 0;
        fn walk(sh: &egui::Shape, texts: &mut Vec<String>, lines: &mut Vec<(String, bool, usize, Rect)>, rings: &mut usize) {
            match sh {
                egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, texts, lines, rings)),
                egui::Shape::Text(t) => {
                    texts.push(t.galley.text().to_string());
                    lines.push((t.galley.text().to_string(), t.galley.elided, t.galley.rows.len(), t.visual_bounding_rect()));
                }
                egui::Shape::Circle(c) if c.fill == Color32::TRANSPARENT && c.stroke.color == Color32::WHITE && c.stroke.width == 2.0 => *rings += 1,
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut self.texts, &mut self.lines, &mut self.rings));
        for t in [self.m().err.clone(), self.m().poll_err.clone()] {
            if !t.is_empty() && !self.said.contains(&t) {
                self.said.push(t);
            }
        }
    }

    fn run(&mut self, ms: u64) {
        for _ in 0..(ms / 50).max(1) {
            self.frame(50, vec![]);
        }
    }

    fn click(&mut self, p: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(50, vec![egui::Event::PointerMoved(p)]);
        self.frame(50, vec![egui::Event::PointerMoved(p), button(true)]);
        self.frame(50, vec![button(false), egui::Event::PointerGone]);
    }

    fn key_event(key: egui::Key, pressed: bool, repeat: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed, repeat, modifiers: Default::default() }
    }

    fn key(&mut self, key: egui::Key) {
        self.frame(50, vec![Self::key_event(key, true, false)]);
        self.frame(50, vec![Self::key_event(key, false, false)]);
    }

    fn type_code(&mut self, text: &str) {
        self.click(self.l.field.center());
        self.frame(50, vec![egui::Event::Text(text.to_string())]);
    }

    fn retype_code(&mut self, text: &str) {
        self.click(self.l.field.center());
        self.key(egui::Key::End);
        for _ in 0..12 {
            self.key(egui::Key::Backspace);
        }
        assert_eq!(self.m().field, "", "칸을 비웠다");
        self.frame(50, vec![egui::Event::Text(text.to_string())]);
    }

    fn m(&self) -> &model::Model {
        &self.s.reg_easy.m
    }

    fn has(&self, text: &str) -> bool {
        self.texts.iter().any(|t| t == text)
    }

    fn tile(&mut self, k: usize) {
        self.click(self.l.tiles[k - 1].center());
    }

    fn buttons(&self) -> model::Buttons {
        model::buttons(self.m(), true, self.t0 + Duration::from_millis(self.ms))
    }

    fn press_photo(&mut self, x: f32, y: f32) {
        let (w, h) = match (&self.m().sel, self.b.fake.view().img) {
            (model::Sel::Still { .. }, _) | (_, None) => (1024.0, 768.0),
            (_, Some(img)) => (img.w as f32, img.h as f32),
        };
        let ir = if matches!(self.m().sel, model::Sel::Still { .. }) { widgets::contain(self.l.pic.shrink(12.0 * self.l.k), w, h) } else { cam::fit_contain(w, h, self.l.pic).unwrap().0 };
        self.click(pos2(ir.left() + x / 1024.0 * ir.width(), ir.top() + y / 768.0 * ir.height()));
    }
}

fn sorted(v: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
    v.sort();
    v.dedup();
    v
}

fn words(texts: &[String]) -> Vec<String> {
    let mut v: Vec<String> = texts.iter().filter(|t| !t.trim().is_empty()).cloned().collect();
    v.sort();
    v.dedup();
    v
}

fn inside(outer: Rect, r: Rect) -> bool {
    r.width() > 0.0 && r.height() > 0.0 && outer.expand(0.01).contains_rect(r)
}

fn apart(a: Rect, b: Rect) -> bool {
    !a.shrink(0.01).intersects(b.shrink(0.01))
}

#[test]
fn layout_fits_every_window() {
    for size in [(1920.0, 1080.0), (3440.0, 1440.0), (1600.0, 900.0), (1280.0, 720.0), (1024.0, 600.0), (800.0, 480.0)] {
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1)).shrink(theme::GAP);
        let l = layout(area);
        let head = [("title", l.title), ("field", l.field), ("expert", l.expert), ("close", l.close)];
        let mut low = vec![("slot", l.slot), ("big", l.big), ("retake", l.retake), ("delete", l.delete)];
        low.extend(l.tiles.iter().map(|t| ("tile", *t)));
        for (name, r) in [("head", l.head), ("pic", l.pic), ("panel", l.panel)] {
            assert!(inside(area, r), "{size:?} {name}: {r:?}");
        }
        for (name, r) in &head {
            assert!(inside(l.head, *r), "{size:?} {name}: {r:?}");
        }
        for (name, r) in &low {
            assert!(inside(l.panel, *r) && inside(l.inner, *r), "{size:?} {name}: {r:?}");
        }
        assert!(l.cam.width() < 40.0 || inside(l.head, l.cam), "{size:?} cam: {:?}", l.cam);
        for group in [&head[..], &low[..]] {
            for (i, a) in group.iter().enumerate() {
                for b in &group[i + 1..] {
                    assert!(apart(a.1, b.1), "{size:?}: {} 와 {} 가 겹친다 ({:?}, {:?})", a.0, b.0, a.1, b.1);
                }
            }
        }
        if l.cam.width() >= 40.0 {
            assert!(apart(l.cam, l.field) && apart(l.cam, l.expert), "{size:?}");
        }
        assert!(apart(l.head, l.pic) && apart(l.pic, l.panel));
        assert!(l.pic.height() > size.1 / 2.0, "{size:?}: {}", l.pic.height());
        assert!(l.big.width() >= 300.0 - 0.01 && l.big.height() >= 76.0 - 0.01, "{size:?}: {:?}", l.big.size());
        assert!(l.big.left() - l.delete.right() >= 24.0 - 0.01, "{size:?}: {}", l.big.left() - l.delete.right());
        assert!(l.delete.bottom() <= l.big.bottom() + 0.01 && l.delete.right() <= l.big.left());
        assert!(l.retake.bottom() <= l.delete.top());
    }
}

#[test]
fn layout_values_of_the_design_table() {
    let at = |w: f32, h: f32| lay((w, h));
    let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
    let l = at(1920.0, 1080.0);
    assert!((l.k - 1.0).abs() < 1e-6 && near(l.head.height(), 52.0));
    assert_eq!((l.pic.left(), l.pic.top(), l.pic.width(), l.pic.height()), (8.0, 68.0, 1904.0, 836.0));
    assert!(cam::fit_contain(1024.0, 768.0, l.pic).is_some_and(|(r, _)| r.width() / 1024.0 >= 1.0));
    assert!(near(l.tiles[0].width(), 176.0) && near(l.tiles[0].height(), 132.0));
    assert!(near(l.retake.width(), 150.0) && near(l.retake.height(), 62.0));
    assert!(near(l.big.width(), 420.0) && near(l.big.height(), 106.0));
    assert!(near(l.big.left() - l.delete.right(), 194.0), "{}", l.big.left() - l.delete.right());
    let l = at(3440.0, 1440.0);
    assert!((l.k - 1.338).abs() < 0.002, "{}", l.k);
    assert!(near(l.inner.width(), 2511.0) && near(l.inner.center().x, 1720.0), "{:?}", l.inner);
    let l = at(1280.0, 720.0);
    assert!(near(l.tiles[0].width(), 125.0) && near(l.tiles[0].height(), 96.0), "{:?}", l.tiles[0].size());
    assert!(near(l.retake.width(), 110.0) && near(l.retake.height(), 44.0));
    assert!(near(l.big.width(), 300.0) && near(l.big.height(), 76.0), "{:?}", l.big.size());
    assert!(near(l.big.left() - l.delete.right(), 24.0), "{}", l.big.left() - l.delete.right());
    let l = at(1024.0, 600.0);
    assert!(near(l.tiles[0].width(), 84.0) && near(l.tiles[0].height(), 96.0), "{:?}", l.tiles[0].size());
    let l = at(800.0, 480.0);
    assert!(near(l.tiles[0].width(), 46.0) && near(l.tiles[0].height(), 96.0), "{:?}", l.tiles[0].size());
}

#[test]
fn keep_key_drops_only_held_enter_and_space() {
    let k = |key, pressed, repeat| Run::key_event(key, pressed, repeat);
    assert!(!keep_key(&k(egui::Key::Enter, true, true)) && !keep_key(&k(egui::Key::Space, true, true)));
    assert!(keep_key(&k(egui::Key::Enter, true, false)) && keep_key(&k(egui::Key::Space, false, false)));
    assert!(keep_key(&k(egui::Key::Tab, true, true)) && keep_key(&k(egui::Key::Backspace, true, true)));
    assert!(keep_key(&egui::Event::Text("a".into())));
}

#[test]
fn the_screen_shows_names_only() {
    let b = Mini::empty();
    let r = Run::open(&b, FULL);
    let cam = format!("연결됨 · {NAME}");
    assert_eq!(words(&r.texts), sorted(&["대상 부품 등록", "코드", &cam, "고급", "닫기", "다시 찍기", "지우기", "등록"]));
    let b = Mini::part_01();
    let r = Run::open(&b, FULL);
    assert_eq!(words(&r.texts), sorted(&["대상 부품 등록", "PART-01", &cam, "고급", "닫기", "다시 찍기", "지우기", "등록", "1면", "2면", "3면", "4면", "5면", "6면", "5", "3", "6", "4", "1"]));
    assert_eq!(r.texts.iter().filter(|t| *t == "4").count() + r.texts.iter().filter(|t| *t == "1").count(), 2);
    for size in [(1280.0, 720.0), (1024.0, 600.0)] {
        let r = Run::open(&b, size);
        for t in ["대상 부품 등록", "PART-01", "고급", "닫기", "다시 찍기", "지우기", "등록", "1면", "6면", "5"] {
            assert!(r.has(t), "{size:?} {t}: {:?}", r.texts);
        }
    }
}

#[test]
fn opening_sends_release_the_list_and_then_polls() {
    let b = Mini::part_01();
    let mut r = Run::new(&b, FULL);
    r.s.reg_easy.start = true;
    r.frame(50, vec![]);
    r.frame(50, vec![]);
    assert_eq!(b.paths(), [model::RELEASE, model::LIST, model::DRAFT]);
    r.run(250);
    assert_eq!(b.count(model::DRAFT), 1);
    r.run(150);
    assert_eq!(b.count(model::DRAFT), 2);
    r.frame(50, vec![]);
    assert_eq!(r.rings, 2);
    assert!(!r.buttons().save);
    r.click(r.l.big.center());
    r.run(300);
    assert!(b.writes() == [model::LIST], "{:?}", b.writes());
}

#[test]
fn the_entry_button_opens_this_screen_on_the_inspected_product() {
    let b = Mini::part_01();
    let mut r = Run::new(&b, FULL);
    r.run(200);
    assert!(!is_open(&r.s) && r.has(view::REGISTER_TEXT));
    request_open(&r.ctx);
    r.run(600);
    assert!(is_open(&r.s) && !r.s.register, "지금까지의 등록 창이 아니라 쉬운 화면이 열린다");
    assert_eq!((r.m().code.as_str(), r.m().kind, r.m().sel.clone()), ("PART-01", model::Kind::Known, model::Sel::Live { face: None }));
    assert!(r.has("대상 부품 등록") && !r.has(view::REGISTER_TEXT), "검사 화면은 그리지 않는다");
}

#[test]
fn typing_a_new_code_and_one_press_sends_the_four_requests_in_order() {
    let b = Mini::empty();
    let mut r = Run::open(&b, FULL);
    assert_eq!(b.count(model::DRAFT), 0, "코드가 없으면 검사하지 않는다");
    r.type_code("part-02");
    assert_eq!((r.m().field.as_str(), r.m().code.as_str()), ("PART-02", ""));
    assert!(b.writes().is_empty(), "적는 동안에는 아무것도 보내지 않는다");
    r.key(egui::Key::Enter);
    assert_eq!((r.m().code.as_str(), r.m().kind, r.m().sel.clone()), ("PART-02", model::Kind::New, model::Sel::Live { face: Some(1) }));
    r.run(100);
    assert!(r.has("PART-02") && r.has("1면") && !r.has("2면"));
    r.key(egui::Key::Enter);
    assert!(b.writes().is_empty());
    r.run(800);
    assert_eq!(r.rings, 2);
    assert!(r.buttons().save);
    r.click(r.l.big.center());
    r.run(400);
    assert_eq!(b.writes(), [model::PRODUCTS, model::LIST, model::SAVE, model::LIST]);
    assert_eq!(b.faces("PART-02"), [Some(2)]);
    r.run(100);
    assert!(r.has("2면") && r.has("2"), "{:?}", r.texts);
    assert_eq!(r.m().sel, model::Sel::Live { face: Some(2) });
    r.run(3000);
    assert!(!r.buttons().save && r.rings == 2);
    r.click(r.l.big.center());
    r.run(400);
    assert_eq!(b.count(model::SAVE), 1);
    assert!(r.said.is_empty(), "{:?}", r.said);
}

#[test]
fn a_refused_save_shows_exactly_one_red_line() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.tile(6);
    r.run(800);
    b.s.lock().unwrap().refuse_save = Some("부품 정의를 저장하지 못했습니다 (디스크가 가득 찼습니다)".into());
    r.click(r.l.big.center());
    r.run(600);
    assert_eq!(r.texts.iter().filter(|t| t.contains("저장하지 못했습니다")).count(), 1, "{:?}", r.texts);
    assert_eq!(b.writes(), [model::LIST, model::PRODUCTS, model::LIST, model::SAVE, model::PRODUCTS, model::LIST]);
    assert_eq!(b.faces("PART-01").len(), 5);
    r.tile(1);
    r.run(100);
    assert!(!r.texts.iter().any(|t| t.contains("저장하지 못했습니다")));
}

const LONG_REASONS: [&str; 6] = [
    "부품 정의를 저장하지 못했습니다 (디스크가 가득 찼습니다)",
    "사진에서 나사를 찾는 중에 오류가 났습니다. 다시 해 주세요",
    "이 부품의 코드로는 정의를 저장할 수 없습니다. 부품 코드를 확인하세요",
    "카메라 자동 찾기 중이라 검사하지 않습니다. 튜닝 화면에서 자동 찾기가 끝나거나 멈춘 뒤에 다시 눌러 주세요",
    "3면 정의는 지웠지만 면 사진 파일은 지우지 못했습니다 (디스크가 가득 찼습니다). 남은 사진은 화면에 나오지 않습니다",
    "부품 정의를 지우지 못했습니다 (디스크가 가득 찼습니다)",
];

#[test]
fn the_red_line_is_never_cut_and_sits_at_the_bottom_of_the_picture() {
    assert_eq!(LONG_REASONS[3], crate::tuning_search::BUSY_TEXT);
    for size in [(1024.0, 600.0), (1280.0, 720.0), FULL, (3440.0, 1440.0)] {
        let b = Mini::part_01();
        let mut r = Run::open(&b, size);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1));
        for text in LONG_REASONS {
            r.s.reg_easy.m.err = text.to_string();
            r.frame(50, vec![]);
            let found: Vec<_> = r.lines.iter().filter(|l| l.0 == text).collect();
            assert_eq!(found.len(), 1, "{size:?} {text}: 한 번만 그린다");
            let (_, cut, rows, rect) = found[0];
            assert!(!cut, "{size:?}: 끝이 잘렸다: {text}");
            assert!(*rows <= 2, "{size:?} {text}: {rows} 줄");
            assert!(r.l.pic.expand(0.5).contains_rect(*rect) && screen.contains_rect(*rect), "{size:?} {text}: {rect:?} / {:?}", r.l.pic);
            assert!(rect.bottom() > r.l.pic.bottom() - 40.0, "칸의 아래쪽에: {rect:?}");
            assert!(r.l.pic.contains_rect(reason_rect(&r.l, rect.height())));
            assert!(apart(*rect, r.l.panel) && apart(*rect, r.l.head));
        }
        let g = r.ctx.fonts_mut(|f| f.layout_job(reason_job(LONG_REASONS[4], reason_size(r.l.k), r.l.pic.width() - 28.0)));
        assert!(!g.elided && g.rows.len() <= 2);
    }
    let b = Mini::part_01();
    let mut r = Run::open(&b, (1024.0, 600.0));
    let long = LONG_REASONS[4].repeat(6);
    r.s.reg_easy.m.err = long.clone();
    r.frame(50, vec![]);
    let (_, cut, rows, rect) = r.lines.iter().find(|l| l.0 == long).expect("빨간 글");
    assert!(*cut && *rows == 2 && r.l.pic.expand(0.5).contains_rect(*rect), "{cut} {rows} {rect:?} / {:?}", r.l.pic);
}

#[test]
fn a_press_while_a_poll_is_still_out_waits_for_its_answer_and_nothing_is_refused() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.tile(6);
    r.run(800);
    assert!(r.buttons().save);
    r.hold = 6;
    let mut n = 0;
    while r.m().live_out.is_none() {
        r.frame(50, vec![]);
        n += 1;
        assert!(n < 40, "검사가 나가지 않는다");
    }
    r.click(r.l.big.center());
    assert!(r.m().live_out.is_some() && matches!(r.m().pend, Some(model::Pend::Save { .. })), "누름은 그 답을 기다린다: {:?}", r.m().pend);
    assert_eq!(b.writes(), [model::LIST], "아직 아무것도 보내지 않았다");
    r.run(2000);
    assert_eq!(b.writes(), [model::LIST, model::PRODUCTS, model::LIST, model::SAVE, model::LIST]);
    assert_eq!(b.faces("PART-01")[5], Some(2));
    r.click(r.l.delete.center());
    r.run(700);
    r.click(r.l.delete.center());
    r.run(1500);
    assert_eq!(b.faces("PART-01").len(), 5);
    r.run(3000);
    assert!(r.said.is_empty(), "거절 글이 하나도 없었다 (검사 중입니다 도): {:?}", r.said);
    assert_eq!((r.m().fails, register::inbox_len(&r.s)), (0, 0));
}

#[test]
fn expert_opens_the_window_on_the_product_of_this_screen_not_the_inspected_one() {
    let b = Mini::two_products();
    let mut r = Run::open(&b, FULL);
    assert_eq!(r.m().code, "PART-01");
    r.retype_code("part-02");
    r.key(egui::Key::Enter);
    r.run(300);
    assert_eq!((r.m().code.as_str(), r.m().kind), ("PART-02", model::Kind::Known));
    assert!(r.has("3면") && !r.has("4면"), "PART-02 의 면 칸 (2면 + 빈 칸): {:?}", r.texts);
    r.click(r.l.expert.center());
    r.run(400);
    assert!(r.s.register && r.m().under && r.s.reg.m.open);
    assert_eq!(r.s.reg.m.code, "PART-02", "쉬운 화면의 부품이다 (검사하는 부품이 아니다)");
    let b = Mini::two_products();
    let mut r = Run::open(&b, FULL);
    r.retype_code("part-03");
    r.key(egui::Key::Enter);
    r.run(200);
    assert_eq!((r.m().code.as_str(), r.m().kind), ("PART-03", model::Kind::New));
    r.click(r.l.expert.center());
    r.run(400);
    assert!(r.s.register && r.s.reg.m.open);
    assert_eq!((r.s.reg.m.code.as_str(), r.s.reg.m.form.code.as_str()), ("", "PART-03"));
}

#[test]
fn expert_takes_one_click_on_the_first_screen_with_the_field_focused() {
    let b = Mini::empty();
    let mut r = Run::open(&b, FULL);
    assert!(r.m().field_focus && r.m().code.is_empty());
    assert!(r.buttons().expert, "초점이 코드 칸에 있어도 적은 것이 없으면 눌린다");
    r.click(r.l.expert.center());
    r.run(300);
    assert!(r.s.register && r.m().under && !r.m().field_focus && r.s.reg.m.open);
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.type_code("zz");
    assert!(r.m().field_focus && !r.buttons().expert);
    let mut r = Run::open(&b, FULL);
    r.click(r.l.field.center());
    assert!(r.m().field_focus && r.buttons().expert);
    r.click(r.l.expert.center());
    r.run(300);
    assert!(r.s.register && r.m().under);
    assert_eq!(r.s.reg.m.code, "PART-01");
}

#[test]
fn a_lost_camera_shows_no_picture_and_nothing_can_be_registered() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.tile(6);
    r.run(800);
    assert!(r.buttons().save);
    b.s.lock().unwrap().cam = false;
    r.run(300);
    let polls = b.count(model::DRAFT);
    r.run(3000);
    assert_eq!(b.count(model::DRAFT), polls, "카메라가 없으면 검사를 보내지 않는다");
    assert!(r.has(view::NO_PICTURE) && !r.texts.iter().any(|t| t.contains("연결됨")), "{:?}", r.texts);
    assert_eq!(r.rings, 0);
    r.click(r.l.big.center());
    r.run(300);
    assert!(b.writes() == [model::LIST]);
    b.s.lock().unwrap().cam = true;
    r.run(1000);
    assert!(b.count(model::DRAFT) > polls && r.rings == 2);
}

#[test]
fn delete_needs_two_presses_that_are_not_a_double_click() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.tile(3);
    r.run(100);
    assert_eq!(r.rings, 6, "저장된 3면의 원");
    r.click(r.l.delete.center());
    r.click(r.l.delete.center());
    assert!(r.buttons().delete_red && b.count(model::CLEAR) == 0);
    r.run(600);
    r.click(r.l.delete.center());
    r.run(300);
    assert_eq!(b.count(model::CLEAR), 1);
    assert_eq!(b.faces("PART-01"), [Some(5), Some(3), None, Some(4), Some(1)]);
    r.tile(2);
    r.click(r.l.delete.center());
    r.run(5200);
    assert!(!r.buttons().delete_red);
    r.click(r.l.delete.center());
    r.run(300);
    assert_eq!(b.count(model::CLEAR), 1);
    let mut r = Run::open(&b, FULL);
    r.tile(2);
    r.click(r.l.delete.center());
    for _ in 0..40 {
        r.frame(50, vec![Run::key_event(egui::Key::Enter, true, true)]);
    }
    assert_eq!(b.count(model::CLEAR), 1);
}

#[test]
fn escape_leaves_the_field_first_and_then_closes() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.type_code("zz");
    assert!(r.m().field_focus && r.m().field.contains("ZZ"));
    r.key(egui::Key::Escape);
    r.run(100);
    assert!(is_open(&r.s), "코드 칸의 Esc 는 화면을 닫지 않는다");
    assert_eq!((r.m().field.as_str(), r.m().code.as_str(), r.m().field_focus), ("PART-01", "PART-01", false));
    r.key(egui::Key::Escape);
    r.run(100);
    assert!(!is_open(&r.s));
    assert!(r.has(view::REGISTER_TEXT), "검사 화면으로 돌아왔다");
}

#[test]
fn escape_with_a_frozen_frame_needs_a_second_press_and_a_held_key_is_not_one() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.tile(6);
    r.run(800);
    r.press_photo(612.0, 470.0);
    r.run(400);
    assert!(matches!(r.m().sel, model::Sel::Still { face: 6, src: model::Src::Draft(_) }), "{:?}", r.m().sel);
    assert_eq!(r.rings, 1);
    r.frame(50, vec![Run::key_event(egui::Key::Escape, true, false)]);
    r.frame(50, vec![]);
    assert!(is_open(&r.s) && r.buttons().close_red);
    for _ in 0..40 {
        r.frame(50, vec![Run::key_event(egui::Key::Escape, true, true)]);
    }
    assert!(is_open(&r.s) && r.buttons().close_red);
    r.frame(50, vec![Run::key_event(egui::Key::Escape, false, false)]);
    r.key(egui::Key::Escape);
    r.run(100);
    assert!(!is_open(&r.s));
    assert_eq!(b.writes(), [model::LIST], "아무것도 저장하지 않았다");
}

#[test]
fn the_unit_question_takes_enter_as_yes_and_escape_as_no() {
    let b = Mini::part_01();
    b.s.lock().unwrap().unit = Some(loads(r#"{"id": "U1", "product": "PART-01", "n": 5, "done": 2, "fresh": false, "faces": [{"face": 1}, {"face": 2}]}"#).unwrap());
    let mut r = Run::open(&b, FULL);
    r.tile(6);
    r.run(800);
    r.click(r.l.big.center());
    r.run(300);
    assert!(r.m().ask.is_some() && r.texts.iter().any(|t| t.contains("6면으로")), "{:?}", r.texts);
    assert_eq!(b.writes(), [model::LIST]);
    r.key(egui::Key::Escape);
    r.run(200);
    assert!(r.m().ask.is_none() && is_open(&r.s));
    assert_eq!(b.writes(), [model::LIST]);
    r.click(r.l.big.center());
    r.run(300);
    assert!(r.m().ask.is_some());
    r.key(egui::Key::Enter);
    r.run(1500);
    assert_eq!(b.writes(), [model::LIST, model::PRODUCTS, model::LIST, model::SAVE, model::LIST]);
    assert_eq!(b.faces("PART-01")[5], Some(2));
}

#[test]
fn polls_never_reach_the_register_window_and_no_busy_text_reaches_the_screen() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.tile(6);
    r.run(800);
    r.click(r.l.big.center());
    r.run(600);
    assert_eq!(b.faces("PART-01")[5], Some(2));
    r.click(r.l.retake.center());
    r.run(2000);
    r.click(r.l.retake.center());
    r.click(r.l.delete.center());
    r.run(700);
    r.click(r.l.delete.center());
    r.run(600);
    assert_eq!(b.faces("PART-01").len(), 5, "마지막 면을 지우면 면 수도 줄어든다");
    while b.count(model::DRAFT) < 55 {
        r.run(1000);
        assert!(r.ms < 120_000);
    }
    assert_eq!(register::inbox_len(&r.s), 0, "이 화면의 답이 등록 창으로 새지 않는다");
    assert!(!register::drafting(&r.s) && !r.s.register && !r.s.reg.m.open);
    assert!(r.said.is_empty(), "거절 글이 하나도 없었다 (검사 중입니다 도): {:?}", r.said);
    assert_eq!(r.m().fails, 0);
}

#[test]
fn expert_opens_the_register_window_on_the_same_product_and_escape_comes_back() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    r.click(r.l.expert.center());
    r.run(400);
    assert!(r.s.register && r.m().under && r.s.reg.m.open);
    assert_eq!(r.s.reg.m.code, "PART-01");
    let polls = b.count(model::DRAFT);
    r.run(1500);
    assert_eq!(b.count(model::DRAFT), polls, "고급 창 밑에서는 검사하지 않는다");
    let lists = b.count(model::LIST);
    r.key(egui::Key::Escape);
    r.run(800);
    assert!(!r.s.register && is_open(&r.s) && !r.m().under);
    assert!(b.count(model::LIST) > lists && b.count(model::DRAFT) > polls);
    assert_eq!(r.m().sel, model::Sel::Live { face: None });
    let b = Mini::empty();
    let mut r = Run::open(&b, FULL);
    r.type_code("part-02");
    r.key(egui::Key::Enter);
    r.click(r.l.expert.center());
    r.run(400);
    assert!(r.s.register && r.s.reg.m.open);
    assert_eq!((r.s.reg.m.code.as_str(), r.s.reg.m.form.code.as_str()), ("", "PART-02"));
}

#[test]
fn the_inspect_shortcuts_are_off_and_a_held_result_is_released() {
    let b = Mini::part_01();
    let mut r = Run::open(&b, FULL);
    for k in [egui::Key::Space, egui::Key::Num2, egui::Key::S, egui::Key::D] {
        r.key(k);
    }
    r.run(200);
    assert!(is_open(&r.s) && !r.s.drawer && !crate::gui::debug::is_open(&r.s));
    assert!(!b.all_paths().iter().any(|p| p.starts_with("/api/capture") || p == "/api/settings"), "{:?}", b.all_paths());
    let flips = r.s.window_flips;
    r.key(egui::Key::F11);
    assert_eq!(r.s.window_flips, flips + 1);
    let before = b.count(model::RELEASE);
    b.s.lock().unwrap().holding = true;
    r.run(1500);
    let n = b.count(model::RELEASE) - before;
    assert!((1..=2).contains(&n), "{n}");
    b.s.lock().unwrap().holding = false;
    let before = b.count(model::RELEASE);
    r.run(1500);
    assert_eq!(b.count(model::RELEASE), before);
}

#[test]
fn a_view_only_screen_can_look_but_not_change() {
    let b = Mini::part_01();
    let mut r = Run::new(&b, FULL);
    r.s.reg_easy.start = true;
    r.run(1000);
    r.tile(3);
    let bt = model::buttons(r.m(), false, r.t0 + Duration::from_millis(r.ms));
    assert!(!bt.save && !bt.retake && !bt.delete && !bt.expert && !bt.field && bt.close);
}
