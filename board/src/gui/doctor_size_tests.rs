//! 크기 안내를 가짜 Backend 로 창 없이 그려 보는 시험.
//! 꺾쇠와 네모의 모양, 등록 사진의 자리, 신호 색에 따른 글을 본다.

use super::super::doctor::{SHADE, is_open, popup_layout, request_open};
use super::super::doctor_model::tests::{START_JSON, auto_green, look_json, open_json};
use super::super::doctor_model::{self as model, Tone};
use super::super::doctor_size_model::tests::{BOX, own_json, put, py};
use super::super::doctor_size_model::{self as size_model};
use super::*;
use crate::doctor::Step;
use crate::gui::fake::Fake;
use crate::gui::{Action, Backend, Reply, Textures, UiState, View};
use crate::store::{Py, loads};
use eframe::egui::epaint::{ColorMode, PathShape};
use eframe::egui::vec2;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FULL: (f32, f32) = (1920.0, 1080.0);
const MID: (f32, f32) = (1280.0, 720.0);
const SMALL: (f32, f32) = (1024.0, 600.0);
const WIDE: (f32, f32) = (3440.0, 1440.0);

fn rc(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

fn screen_of(size: (f32, f32)) -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(size.0, size.1))
}

fn path(s: &Shape) -> Line {
    let Shape::Path(PathShape { points, closed, stroke, .. }) = s else { panic!("선이 아니다: {s:?}") };
    let color = match stroke.color {
        ColorMode::Solid(c) => c,
        _ => Color32::TRANSPARENT,
    };
    (points.clone(), *closed, stroke.width, color)
}

fn near(a: Pos2, b: Pos2) -> bool {
    (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
}

type Line = (Vec<Pos2>, bool, f32, Color32);

fn same(a: &[Line], b: &[Line]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.0.len() == y.0.len() && x.0.iter().zip(&y.0).all(|(p, q)| near(*p, *q)) && (x.1, x.3) == (y.1, y.3) && (x.2 - y.2).abs() < 1e-4)
}

fn same_rect(a: Rect, b: Rect) -> bool {
    near(a.min, b.min) && near(a.max, b.max)
}

fn pic_of(l: &Lay) -> Rect {
    crate::gui::inspect::layout::fit_contain(1024.0, 768.0, l.pic).unwrap().0
}

#[test]
fn size_guide_widths_scale_with_the_picture() {
    assert_eq!(widths(1028.0), (5.0, 2.5, 8.0, 5.0));
    let close = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)| [(a.0, b.0), (a.1, b.1), (a.2, b.2), (a.3, b.3)].iter().all(|(x, y)| (x - y).abs() < 0.01);
    assert!(close(widths(716.0), (3.48, 1.74, 5.57, 3.48)), "{:?}", widths(716.0));
    assert!(close(widths(592.0), (3.0, 1.5, 4.73, 2.94)), "{:?}", widths(592.0));
    assert!(close(widths(1212.0), (5.89, 2.95, 9.43, 5.89)), "{:?}", widths(1212.0));
    for w in [120.0, 324.0, 592.0, 716.0, 1028.0, 1212.0, 2000.0] {
        let (thick, thin, thick_sh, thin_sh) = widths(w);
        assert!(thick >= 3.0 && thin >= 1.5 && thick >= 2.0 * thin - 1e-4, "{w}: 꺾쇠가 가는 선의 두 배 굵다");
        assert!(thick_sh > thick && thin_sh > thin, "{w}: 그림자가 선보다 굵다");
    }
}

#[test]
fn size_guide_frame_shapes_are_brackets_and_a_thin_frame_with_shadows() {
    let goal: Quad = [[100.0, 100.0], [900.0, 100.0], [900.0, 700.0], [100.0, 700.0]];
    let live: Quad = [[150.0, 140.0], [850.0, 140.0], [850.0, 660.0], [150.0, 660.0]];
    let (at, scale, pic_w) = (pos2(154.0, 225.0), 1028.0 / 1024.0, 1028.0);
    let to = |v: [f64; 2]| pos2(at.x + v[0] as f32 * scale, at.y + v[1] as f32 * scale);
    for (green, tone, want_goal, want_live) in [
        (false, Tone::Light(Light::Red), theme::FG, light_color(Light::Red)),
        (true, Tone::Light(Light::Green), light_color(Light::Green), light_color(Light::Green)),
        (false, Tone::Light(Light::Yellow), theme::FG, light_color(Light::Yellow)),
        (false, Tone::Muted, theme::FG, theme::MUTED),
    ] {
        let shapes = frame_shapes(&Paint { goal, goal_green: green, live: Some((live, tone)) }, at, scale, pic_w);
        assert_eq!(shapes.len(), 10);
        assert!(shapes.iter().all(|s| matches!(s, Shape::Path(p) if p.fill == Color32::TRANSPARENT)));
        let p: Vec<_> = shapes.iter().map(path).collect();
        for (i, width, color) in [(0, 5.0, SHADOW), (5, 2.5, want_live)] {
            assert_eq!((p[i].1, p[i].2, p[i].3, p[i].0.len()), (true, width, color, 4), "{i}");
            assert!(p[i].0.iter().zip(live).all(|(a, b)| near(*a, to(b))), "{i}");
        }
        for (from, width, color) in [(1, 8.0, SHADOW), (6, 5.0, want_goal)] {
            for (k, corner) in goal.iter().enumerate() {
                let q = &p[from + k];
                assert_eq!((q.1, q.2, q.3, q.0.len()), (false, width, color, 3), "{from} {k}");
                assert!(near(q.0[1], to(*corner)), "{from} {k}");
                for end in [q.0[0], q.0[2]] {
                    assert!(((end - q.0[1]).length() - 62.0 * scale).abs() < 0.01, "{from} {k}");
                }
            }
        }
        let frame = Rect::from_min_max(to(goal[0]), to(goal[2])).expand(0.01);
        assert!(p[6..].iter().all(|q| q.0.iter().all(|v| frame.contains(*v))));
    }
    let shapes = frame_shapes(&Paint { goal, goal_green: false, live: None }, at, scale, pic_w);
    let p: Vec<_> = shapes.iter().map(path).collect();
    assert_eq!(p.len(), 8);
    assert!(p[..4].iter().all(|q| !q.1 && q.2 == 8.0 && q.3 == SHADOW) && p[4..].iter().all(|q| !q.1 && q.2 == 5.0 && q.3 == theme::FG));
    assert_eq!(SHADOW, Color32::from_black_alpha(120));
    let small = frame_shapes(&Paint { goal, goal_green: false, live: Some((live, Tone::Muted)) }, pos2(29.0, 129.0), 592.0 / 1024.0, 592.0);
    let p: Vec<_> = small.iter().map(path).collect();
    assert_eq!((p[5].2, p[6].2), (1.5, 3.0));
    assert!(((p[6].0[0] - p[6].0[1]).length() - 62.0 * 592.0 / 1024.0).abs() < 0.01);
    let turned: Quad = [[700.0, 80.0], [700.0, 880.0], [100.0, 880.0], [100.0, 80.0]];
    let p: Vec<_> = frame_shapes(&Paint { goal: turned, goal_green: false, live: None }, Pos2::ZERO, 1.0, 1028.0).iter().map(path).collect();
    assert!(near(p[4].0[0], pos2(100.0 + 62.0, 80.0)) || near(p[4].0[0], pos2(700.0 - 62.0, 80.0)) || near(p[4].0[0], pos2(700.0, 80.0 + 62.0)), "{:?}", p[4].0);
    assert!(near(p[4].0[1], pos2(700.0, 80.0)));
}

#[test]
fn size_guide_photo_rects_sit_above_next_inside_the_side_column() {
    let table = [
        (FULL, rc(1206.0, 478.0, 1766.0, 898.0), rc(1206.0, 898.0, 1766.0, 932.0)),
        (MID, rc(810.0, 314.0, 1202.0, 608.0), rc(810.0, 608.0, 1202.0, 632.0)),
        (SMALL, rc(635.0, 235.0, 995.0, 505.0), rc(635.0, 505.0, 995.0, 527.0)),
        (WIDE, rc(2058.0, 727.0, 2618.0, 1147.0), rc(2058.0, 1147.0, 2618.0, 1181.0)),
    ];
    for (size, photo, cap) in table {
        let l = popup_layout(screen_of(size));
        assert_eq!(photo_rects(&l, 1024.0 / 768.0), Some((photo, cap)), "{size:?}");
    }
    for size in [FULL, MID, SMALL, WIDE, (1024.0, 768.0), (800.0, 600.0), (1024.0, 480.0), (800.0, 400.0)] {
        let l = popup_layout(screen_of(size));
        for aspect in [1024.0 / 768.0, 1600.0 / 1200.0, 16.0 / 9.0, 1.0, 0.75, 3.0] {
            let (photo, cap) = photo_rects(&l, aspect).unwrap_or_else(|| panic!("{size:?} {aspect}"));
            assert!(l.side.contains_rect(photo) && l.side.contains_rect(cap), "{size:?} {aspect} {photo:?}");
            assert!(photo.top() >= l.line.bottom() && photo.bottom() == cap.top() && cap.bottom() < l.next.top(), "{size:?} {aspect} {photo:?} {cap:?}");
            assert!(cap.height() >= 22.0 && (cap.left(), cap.right()) == (l.side.left(), l.side.right()), "{size:?}");
            assert!((photo.width() - photo.height() * aspect).abs() <= 1.0 + aspect, "{size:?} {aspect} {photo:?}");
            assert!((photo.center().x - l.side.center().x).abs() <= 0.5, "{size:?} {aspect}");
            assert!(photo.height() >= PHOTO_MIN_H);
            for v in [photo.left(), photo.top(), photo.right(), photo.bottom(), cap.top(), cap.bottom()] {
                assert_eq!(v.fract(), 0.0, "{size:?} {aspect}: 픽셀에 맞춘 수");
            }
        }
    }
    let l = popup_layout(screen_of(FULL));
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(photo_rects(&l, bad), None, "{bad}");
    }
    let low = Lay { next: Rect::from_min_max(pos2(l.next.left(), l.c.top() + 60.0), pos2(l.next.right(), l.c.top() + 116.0)), ..l };
    assert_eq!(photo_rects(&low, 4.0 / 3.0), None);
}

#[test]
fn size_guide_thumb_shapes_are_white_brackets_on_the_box() {
    let at = rc(1206.0, 478.0, 1766.0, 898.0);
    let p: Vec<_> = thumb_shapes(&BOX, at, 1024.0).iter().map(path).collect();
    assert_eq!(p.len(), 8);
    let scale = 560.0 / 1024.0;
    let to = |x: f64, y: f64| pos2(at.left() + x as f32 * scale, at.top() + y as f32 * scale);
    let corners = [to(112.0, 84.0), to(912.0, 84.0), to(912.0, 684.0), to(112.0, 684.0)];
    for (from, width, color) in [(0, 6.0, SHADOW), (4, 3.0, theme::FG)] {
        for (k, c) in corners.iter().enumerate() {
            let q = &p[from + k];
            assert_eq!((q.1, q.2, q.3, q.0.len()), (false, width, color, 3), "{from} {k}");
            assert!(near(q.0[1], *c), "{from} {k}: {:?} {c:?}", q.0[1]);
            assert!(((q.0[0] - q.0[1]).length() - 62.0 * scale).abs() < 0.01 && ((q.0[2] - q.0[1]).length() - 62.0 * scale).abs() < 0.01);
            assert!(q.0.iter().all(|v| at.contains(*v)), "사진 안에");
        }
    }
    assert!(3.0 < widths(1028.0).0);
    let small: Vec<_> = thumb_shapes(&BOX, rc(635.0, 235.0, 995.0, 505.0), 1024.0).iter().map(path).collect();
    assert_eq!(small[4].2, 2.0);
    assert!((small[0].2 - (2.0 + 3.0 * 360.0 / 560.0)).abs() < 1e-4);
    assert!(thumb_shapes(&BOX, at, 0.0).is_empty());
    assert!(thumb_shapes(&BOX, Rect::from_min_max(at.min, at.min), 1024.0).is_empty());
}

struct Canned {
    fake: Fake,
    edit: Box<dyn Fn(&Py) -> Py + Send + Sync>,
    replies: Mutex<HashMap<String, String>>,
}

impl Backend for Canned {
    fn state(&self) -> Arc<Py> {
        Arc::new((self.edit)(&self.fake.state()))
    }
    fn act(&self, a: &Action) -> Py {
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

fn scene(guide: Option<&str>, look: &str) -> Canned {
    let guide = guide.map(py);
    scene_with(Box::new(move |st| match &guide { Some(g) => put(st, &["settings", "size_guide"], Some(g.clone())), None => st.clone() }), look)
}

fn scene_with(edit: Box<dyn Fn(&Py) -> Py + Send + Sync>, look: &str) -> Canned {
    let fake = Fake::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gui_doctor/height")).unwrap();
    let b = Canned { fake, edit, replies: Mutex::new(HashMap::new()) };
    for (path, json) in [(model::OPEN, open_json(&auto_green())), (model::AUTO, auto_green()), (model::LOOK, look.to_string()), (model::TEST_START, START_JSON.to_string())] {
        b.replies.lock().unwrap().insert(path.to_string(), json);
    }
    b
}

const ON: &str = r#"{"PART-01": [112, 84, 912, 684]}"#;

struct Stage<'a> {
    b: &'a Canned,
    ctx: egui::Context,
    tex: Textures,
    s: UiState,
    t0: Instant,
    ms: u64,
    size: (f32, f32),
    texts: Vec<(String, Rect)>,
    paths: Vec<(Shape, Rect)>,
    rings: Vec<Pos2>,
    segs: usize,
    images: Vec<Rect>,
}

impl<'a> Stage<'a> {
    fn opened(b: &'a Canned, size: (f32, f32)) -> Stage<'a> {
        let ctx = egui::Context::default();
        theme::style(&ctx);
        let mut st = Stage { b, ctx, tex: Textures::default(), s: UiState::default(), t0: Instant::now(), ms: 0, size, texts: vec![], paths: vec![], rings: vec![], segs: 0, images: vec![] };
        st.run(3);
        request_open(&st.ctx);
        st.run(10);
        assert!(is_open(&st.s), "설치 점검 화면이 열린다");
        st
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.ms += 100;
        self.ms = self.ms.max(self.t0.elapsed().as_millis() as u64);
        let st = self.b.state();
        self.tex.begin_frame();
        let screen = screen_of(self.size);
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
        fn walk(sh: &Shape, at: Rect, screen: Rect, st: &mut Stage) {
            match sh {
                Shape::Vec(x) => x.iter().for_each(|s| walk(s, at, screen, st)),
                Shape::Rect(r) if r.fill == SHADE && r.rect == screen => {
                    st.texts.clear();
                    st.paths.clear();
                    st.rings.clear();
                    st.images.clear();
                    st.segs = 0;
                }
                Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => st.images.push(m.calc_bounds()),
                Shape::Text(t) => st.texts.push((t.galley.text().to_string(), t.visual_bounding_rect().intersect(at))),
                Shape::Path(_) => st.paths.push((sh.clone(), at)),
                Shape::Circle(c) if c.fill == Color32::TRANSPARENT => st.rings.push(c.center),
                Shape::LineSegment { .. } => st.segs += 1,
                _ => {}
            }
        }
        self.texts.clear();
        self.paths.clear();
        self.rings.clear();
        self.images.clear();
        self.segs = 0;
        for c in &out.shapes {
            walk(&c.shape, c.clip_rect, screen, self);
        }
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(vec![]);
        }
    }

    fn click(&mut self, p: Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![egui::Event::PointerMoved(p), button(true)]);
        self.frame(vec![button(false), egui::Event::PointerGone]);
        self.run(2);
    }

    fn lay(&self) -> Lay {
        popup_layout(screen_of(self.size))
    }

    fn go(&mut self, step: Step) {
        let p = self.lay().cells[step.index()].center();
        self.click(p);
        assert_eq!(self.s.doctor.m.cur(), step);
    }

    fn count(&self, text: &str) -> usize {
        self.texts.iter().filter(|(t, _)| t == text).count()
    }

    fn rect(&self, text: &str) -> Rect {
        let v: Vec<Rect> = self.texts.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).collect();
        assert_eq!(v.len(), 1, "\"{text}\" 가 화면에 하나 있어야 한다: {:?}", self.all());
        v[0]
    }

    fn all(&self) -> Vec<String> {
        self.texts.iter().map(|(t, _)| t.clone()).filter(|t| !t.is_empty()).collect()
    }

    fn sub(&self, step: Step) -> Option<String> {
        let l = self.lay();
        self.texts.iter().find(|(_, r)| l.cells[step.index()].contains(r.center()) && (r.center().y - l.sub_y).abs() < 6.0).map(|(t, _)| t.clone())
    }

    fn frames_in(&self, r: Rect) -> Vec<Line> {
        self.paths.iter().filter(|(_, clip)| r.expand(0.5).contains_rect(*clip)).map(|(s, _)| path(s)).collect()
    }

    fn dump(&self) -> String {
        format!("{:?}\n{:?}\n{:?}\n{}\n{:?}", self.texts, self.paths.iter().map(|(s, c)| (path(s), *c)).collect::<Vec<_>>(), self.rings, self.segs, self.images)
    }
}

const NEW_WORDS: [&str; 3] = ["크기", "작음", "큼"];
const OLD_WORDS: [&str; 3] = ["높이", "카메라 내리기", "카메라 올리기"];

#[test]
fn size_guide_on_draws_the_frames_the_photo_and_the_name() {
    for size in [FULL, MID, SMALL, WIDE] {
        let b = scene(Some(ON), &own_json(None));
        let st = Stage::opened(&b, size);
        let (l, d) = (st.lay(), &st.s.doctor.m);
        assert_eq!(d.cur(), Step::Height);
        assert_eq!((st.count("크기"), st.count("높이"), st.count("등록")), (2, 0, 1), "{size:?} {:?}", st.all());
        assert!(OLD_WORDS.iter().all(|w| st.count(w) == 0) && st.count("작음") + st.count("큼") == 0, "{size:?}");
        assert_eq!(st.sub(Step::Height).as_deref(), Some("100"), "{size:?}");
        let paint = size_model::paint(d).expect("틀");
        assert!(paint.goal_green && paint.live.is_some_and(|l| l.1 == Tone::Light(Light::Green)));
        let ir = pic_of(&l);
        let want: Vec<_> = frame_shapes(&paint, ir.min, ir.width() / 1024.0, ir.width()).iter().map(path).collect();
        assert!(same(&st.frames_in(l.pic), &want), "{size:?}: {:?}\n{want:?}", st.frames_in(l.pic));
        assert_eq!(want.len(), 10);
        assert!(same_rect(ir, l.pic) && st.paths.iter().filter(|(_, c)| l.pic.expand(0.5).contains_rect(*c)).all(|(_, c)| same_rect(*c, l.pic)), "{size:?}: 카메라 그림으로 자른다");
        assert!(!st.rings.iter().any(|c| l.pic.contains(*c)) && st.segs == 0, "{size:?}: 원과 화살표가 없다");
        assert!(want[5..].iter().all(|q| q.3 == light_color(Light::Green)), "{size:?}");
        let (photo, cap) = photo_rects(&l, 1024.0 / 768.0).unwrap();
        assert!(st.images.iter().any(|r| same_rect(*r, photo)), "{size:?} {:?} {photo:?}", st.images);
        let thumb: Vec<_> = thumb_shapes(&BOX, photo, 1024.0).iter().map(path).collect();
        assert!(same(&st.frames_in(photo), &thumb), "{size:?}: {:?}\n{thumb:?}", st.frames_in(photo));
        assert!(thumb.len() == 8 && thumb[4..].iter().all(|q| q.3 == theme::FG));
        let reg = st.rect("등록");
        assert!(cap.expand(1.0).contains_rect(reg) && (reg.center().x - photo.center().x).abs() < 2.0, "{size:?} {reg:?} {cap:?}");
        assert!(reg.bottom() <= l.next.top() && photo.top() >= l.line.bottom(), "{size:?}");
        assert!(st.rect("다음").center().y > reg.bottom(), "{size:?}");
    }
}

#[test]
fn size_guide_absent_other_product_and_bad_value_draw_the_old_step() {
    for (look, old_line) in [(look_json(None, None, true), None), (look_json(Some(1.06), None, true), Some("카메라 내리기")), (look_json(Some(0.90), None, true), Some("카메라 올리기")), (look_json(None, None, false), Some("알아보지 못함"))] {
        let base = Stage::opened(&scene(None, &look), FULL).dump();
        let l = popup_layout(screen_of(FULL));
        for (name, guide, with_size) in [
            ("칸 없음, 답에 size", None, true),
            ("다른 부품의 칸", Some(r#"{"PART-02": [112, 84, 912, 684]}"#), false),
            ("수 셋", Some(r#"{"PART-01": [112, 84, 912]}"#), false),
            ("뒤집힌 상자", Some(r#"{"PART-01": [912, 84, 112, 684]}"#), true),
            ("글", Some(r#""on""#), false),
            ("목록", Some("[112, 84, 912, 684]"), false),
        ] {
            let own = own_json(None);
            let piece = &own[own.find(r#", "size": "#).unwrap()..];
            let look2 = if with_size { format!("{}{piece}", &look[..look.len() - 1]) } else { look.clone() };
            assert_eq!(loads(&look2).unwrap().at("size").as_dict().is_some(), with_size);
            let b = scene(guide, &look2);
            let st = Stage::opened(&b, FULL);
            assert_eq!(st.dump(), base, "{name}");
            assert_eq!((st.count("높이"), st.count("등록")), (2, 0), "{name}");
            assert!(NEW_WORDS.iter().all(|w| st.count(w) == 0), "{name}");
            assert_eq!(old_line.map_or(0, |w| st.count(w)), usize::from(old_line.is_some()), "{name}");
            assert_eq!(st.sub(Step::Height), None, "{name}");
            assert_eq!(st.rings.iter().filter(|c| l.pic.contains(**c)).count(), 5, "{name}");
            assert!(st.frames_in(l.pic).is_empty() && st.images.len() == 1, "{name}");
        }
    }
    let look = own_json(Some(1.06));
    let other = scene_with(Box::new(|st| put(&put(st, &["settings", "size_guide"], Some(py(ON))), &["product", "code"], Some(Py::from("PART-02")))), &look);
    let st = Stage::opened(&other, FULL);
    assert_eq!((st.count("높이"), st.count("크기"), st.count("카메라 내리기"), st.count("작음")), (2, 0, 1, 0));
    let reference = scene_with(Box::new(|st| put(&put(st, &["settings", "size_guide"], Some(py(ON))), &["settings", "setup_check"], Some(Py::from("reference")))), &look);
    let st = Stage::opened(&reference, FULL);
    assert_eq!((st.count("높이"), st.count("크기"), st.count("카메라 내리기"), st.count("작음")), (0, 2, 0, 1));
}

#[test]
fn size_guide_other_steps_and_missing_photo() {
    let b = scene(Some(ON), &own_json(None));
    let mut st = Stage::opened(&b, FULL);
    let l = st.lay();
    let (photo, _) = photo_rects(&l, 1024.0 / 768.0).unwrap();
    assert_eq!(st.images.len(), 2);
    let off = scene(None, &look_json(None, None, true));
    let mut st0 = Stage::opened(&off, FULL);
    let strip = |s: &Stage| {
        let texts: Vec<_> = s.texts.iter().filter(|(t, _)| t != "크기" && t != "높이" && t != "100").map(|(t, r)| (t.clone(), *r)).collect();
        format!("{texts:?}\n{:?}\n{}\n{:?}\n{:?}", s.rings, s.segs, s.images, s.paths.iter().map(|(p, c)| (path(p), *c)).collect::<Vec<_>>())
    };
    for step in [Step::Auto, Step::Focus, Step::Bright, Step::Glare, Step::Test, Step::Focus] {
        st.go(step);
        st.run(2);
        st0.go(step);
        st0.run(2);
        assert_eq!((st.count("크기"), st.count("높이")), (1, 0), "{step:?}: 진행 줄의 이름");
        assert_eq!((st0.count("크기"), st0.count("높이")), (0, 1), "{step:?}");
        assert_eq!((st.sub(Step::Height).as_deref(), st0.sub(Step::Height)), (Some("100"), None), "{step:?}");
        assert!(st.frames_in(l.pic).is_empty() && st.paths.iter().all(|(p, _)| path(p).3 != SHADOW), "{step:?}: 틀은 둘째 단계에서만");
        assert!(!st.images.iter().any(|r| same_rect(*r, photo)), "{step:?}");
        assert_eq!(strip(&st), strip(&st0), "{step:?}");
    }
    assert_eq!((st.s.doctor.m.cur(), st.count("등록"), st0.count("등록")), (Step::Focus, 1, 1));
    st.go(Step::Height);
    st.run(2);
    assert_eq!((st.frames_in(l.pic).len(), st.count("등록"), st.images.len()), (10, 1, 2));
    st.s.doctor.m.err = "저장하지 못했습니다".into();
    st.run(1);
    assert_eq!((st.count("등록"), st.count("저장하지 못했습니다"), st.images.len()), (0, 1, 2));
    let none = scene_with(
        Box::new(|st| {
            let on = put(st, &["settings", "size_guide"], Some(py(ON)));
            let mut defs = on.at("definitions").as_list().unwrap().to_vec();
            defs[2] = put(&defs[2], &["photo"], Some(Py::Bool(false)));
            put(&on, &["definitions"], Some(Py::List(defs)))
        }),
        &own_json(None),
    );
    let st = Stage::opened(&none, FULL);
    assert_eq!((st.count("크기"), st.count("등록"), st.images.len(), st.frames_in(l.pic).len(), st.frames_in(photo).len()), (2, 0, 1, 10, 0));
}
