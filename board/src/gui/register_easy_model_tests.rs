//! 쉬운 부품 등록의 규칙을 보는 시험. 시각을 만들어 넣는다.

use super::*;
use crate::store::{dumps, loads};

const SIZE: [f64; 2] = [1024.0, 768.0];

fn c(x: f64, y: f64, r: f64) -> Circle {
    [x / 1024.0, y / 768.0, r / 1024.0]
}

fn two() -> Vec<Circle> {
    vec![c(612.0, 470.0, 40.0), c(350.0, 395.0, 40.0)]
}

fn two_moved() -> Vec<Circle> {
    vec![c(212.0, 170.0, 40.0), c(750.0, 195.0, 40.0)]
}

fn py_circles(cs: &[Circle]) -> Py {
    Py::List(cs.iter().map(|c| Py::List(c.iter().map(|v| Py::Float(*v)).collect())).collect())
}

fn poll_body(id: i128, cs: &[Circle]) -> Py {
    let mut d = Dict::new();
    d.set("ok", Py::Bool(true));
    d.set("draft", Py::Int(id));
    d.set("size", Py::List(vec![Py::from(1024usize), Py::from(768usize)]));
    d.set("circles", py_circles(cs));
    d.set("photo", Py::from(format!("/api/define/draft.jpg?id={id}")));
    Py::Dict(d)
}

fn err_body(e: &str) -> Py {
    Py::Dict(Dict::new().with("error", Py::from(e)))
}

fn ok_body() -> Py {
    Py::Dict(Dict::new().with("ok", Py::Bool(true)))
}

fn list_body(code: &str, faces: &[Option<usize>]) -> Py {
    let defs = faces
        .iter()
        .enumerate()
        .map(|(i, n)| match n {
            None => Py::Null,
            Some(n) => {
                let cs: Vec<Circle> = (0..*n).map(|j| c(100.0 + 90.0 * j as f64, 300.0, 30.0)).collect();
                let mut d = Dict::new();
                d.set("face", Py::from(i + 1));
                d.set("count", Py::from(*n));
                d.set("photo", Py::Bool(true));
                d.set("photo_v", Py::from(7usize));
                d.set("size", Py::List(vec![Py::from(1024usize), Py::from(768usize)]));
                d.set("circles", py_circles(&cs));
                Py::Dict(d)
            }
        })
        .collect();
    let mut p = Dict::new();
    p.set("code", Py::from(code));
    p.set("name", Py::from("Part"));
    p.set("faces", Py::from(faces.len()));
    Py::Dict(Dict::new().with("product", Py::Dict(p)).with("definitions", Py::List(defs)))
}

fn state(unit: bool) -> Py {
    let u = if unit { r#"{"id": "U1", "product": "PART-01", "n": 5, "done": 2, "fresh": false, "faces": [1, 2]}"# } else { "null" };
    loads(&format!(r#"{{"can_control": true, "product": {{"code": "PART-01", "name": "Part 01", "faces": 5}}, "products": [{{"code": "PART-01", "name": "Part 01", "faces": 5}}], "unit": {u}}}"#)).unwrap()
}

const A5: [Option<usize>; 5] = [Some(5), Some(3), Some(6), Some(4), Some(1)];

struct T {
    m: Model,
    st: Py,
    now: Instant,
    draft: i128,
    sent: Vec<Action>,
}

impl T {
    fn msg(&mut self, msg: Msg) -> Vec<Action> {
        let (m, acts) = update(std::mem::take(&mut self.m), msg, &self.st);
        self.m = m;
        let write = |a: &Action| [SAVE, CLEAR, PRODUCTS].contains(&a.path.as_str());
        assert!(self.m.live_out.is_none() || !acts.iter().any(write), "검사 답을 기다리는 중에 나간 요청: {acts:?}");
        assert!(!(acts.iter().any(|a| a.path == DRAFT) && acts.iter().any(write)), "{acts:?}");
        assert!(acts.iter().all(is_mine), "표시 없는 요청: {acts:?}");
        self.sent.extend(acts.clone());
        acts
    }

    fn pass(&mut self, ms: u64) {
        self.now += Duration::from_millis(ms);
    }

    fn tick(&mut self, ms: u64) -> Vec<Action> {
        self.pass(ms);
        self.msg(Msg::Tick { now: self.now, cam_ok: true })
    }

    fn reply(&mut self, a: &Action, body: Py) -> Vec<Action> {
        self.msg(Msg::Reply { id: id_of(a).expect("번호"), body, now: self.now })
    }

    fn next_poll(&mut self) -> Action {
        for _ in 0..200 {
            if let Some(p) = self.tick(100).into_iter().find(|a| a.path == DRAFT) {
                return p;
            }
        }
        panic!("검사가 나가지 않는다: {:?}", self.m);
    }

    fn poll(&mut self, cs: &[Circle]) -> Vec<Action> {
        let p = self.next_poll();
        self.draft += 1;
        self.reply(&p, poll_body(self.draft, cs))
    }

    fn rest(&mut self, cs: &[Circle]) {
        self.poll(cs);
        self.poll(cs);
    }

    fn open(st: Py, code: &str) -> (T, Vec<Action>) {
        let mut t = T { m: Model::default(), st, now: Instant::now(), draft: 0, sent: vec![] };
        let acts = t.msg(Msg::Open { code: code.into() });
        (t, acts)
    }

    fn known(unit: bool) -> T {
        let (mut t, acts) = T::open(state(unit), "PART-01");
        t.reply(&acts[1], list_body("PART-01", &A5));
        t
    }

    fn fresh(code: &str) -> T {
        let st = loads(r#"{"can_control": true, "product": null, "products": [], "unit": null}"#).unwrap();
        let (mut t, _) = T::open(st, "");
        t.typed(code);
        t
    }

    fn typed(&mut self, code: &str) -> Vec<Action> {
        self.msg(Msg::CodeFocus(true));
        self.msg(Msg::CodeTyped(code.into()));
        self.msg(Msg::CodeDone)
    }

    fn b(&self) -> Buttons {
        buttons(&self.m, true, self.now)
    }

    fn save(&mut self) -> Vec<Action> {
        self.msg(Msg::Save { now: self.now, ok: false })
    }

    fn tile(&mut self, k: usize) -> Vec<Action> {
        self.msg(Msg::Tile(k, self.now))
    }

    fn pic(&mut self, x: f64, y: f64) -> Vec<Action> {
        self.msg(Msg::PicPress { fx: x / 1024.0, fy: y / 768.0, near: 14.0 / 1024.0, now: self.now })
    }

    fn delete(&mut self) -> Vec<Action> {
        self.msg(Msg::Delete { now: self.now, ok: false })
    }

    fn paths(acts: &[Action]) -> Vec<&str> {
        acts.iter().map(|a| a.path.split('?').next().unwrap()).collect()
    }
}

#[test]
fn code_typed_keeps_capitals_digits_and_hyphen_up_to_twelve() {
    assert_eq!(code_typed("part_b 1"), "PARTB1");
    assert_eq!(code_typed("Part-02"), "PART-02");
    assert_eq!(code_typed("한글ab"), "AB");
    assert_eq!(code_typed("abcdefghijklmnop"), "ABCDEFGHIJKL");
    assert_eq!(code_typed(""), "");
}

#[test]
fn kind_of_tells_empty_known_and_new() {
    let st = state(false);
    assert_eq!(kind_of("", &st), Kind::NoCode);
    assert_eq!(kind_of("PART-01", &st), Kind::Known);
    assert_eq!(kind_of("PART-02", &st), Kind::New);
    assert_eq!(cur_code(&st), "PART-01");
    assert_eq!(cur_code(&loads(r#"{"product": null}"#).unwrap()), "");
}

#[test]
fn draft_of_reads_a_whole_reply_and_refuses_broken_ones() {
    let d = draft_of(&poll_body(7, &two())).unwrap();
    assert_eq!((d.id, d.size, d.raw.len(), d.photo.as_str()), (7, SIZE, 2, "/api/define/draft.jpg?id=7"));
    assert!(draft_of(&poll_body(8, &[])).unwrap().raw.is_empty());
    for bad in [
        r#"{"error": "모델이 준비되지 않았습니다"}"#,
        r#"{"draft": "x", "size": [1024, 768], "circles": [], "photo": "/p"}"#,
        r#"{"draft": 1, "size": [0, 768], "circles": [], "photo": "/p"}"#,
        r#"{"draft": 1, "size": [1024, 768], "circles": [[0.1, "a", 0.1]], "photo": "/p"}"#,
        r#"{"draft": 1, "size": [1024, 768], "photo": "/p"}"#,
        r#"{"draft": 1, "size": [1024, 768], "circles": []}"#,
    ] {
        assert_eq!(draft_of(&loads(bad).unwrap()), None, "{bad}");
    }
}

#[test]
fn confirmed_keeps_only_circles_seen_in_both_polls() {
    let prev = vec![c(100.0, 100.0, 30.0), c(500.0, 400.0, 30.0)];
    let cur = vec![c(108.0, 100.0, 30.0), c(500.0, 412.0, 30.0), c(800.0, 600.0, 30.0)];
    assert_eq!(confirmed(&prev, &cur, SIZE), vec![cur[0]]);
    assert!(confirmed(&[], &cur, SIZE).is_empty());
    assert!(!steady(&prev, &cur, SIZE), "셋 가운데 하나만 짝이 있다");
    assert!(steady(&prev, &[cur[0], c(500.0, 405.0, 30.0)], SIZE));
    assert!(!steady(&[], &[], SIZE), "원이 하나도 없으면 가만히 있다고 하지 않는다");
    assert!(!moved(&prev, &cur, SIZE));
    assert!(moved(&prev, &[c(100.0, 100.0, 30.0)], SIZE) == false && moved(&prev, &[c(300.0, 300.0, 30.0)], SIZE));
    assert!(!moved(&[], &cur, SIZE));
}

#[test]
fn next_empty_and_faces_after_clear() {
    let d = |v: &[bool]| -> Vec<Py> { v.iter().map(|x| if *x { Py::Bool(true) } else { Py::Null }).collect() };
    assert_eq!(next_empty(&[], 0), Some(1), "새 코드");
    assert_eq!(next_empty(&d(&[true, false, true]), 3), Some(2), "가운데 빈 칸");
    assert_eq!(next_empty(&d(&[true, true, true]), 3), Some(4));
    assert_eq!(next_empty(&d(&[true; 6]), 6), None, "6면이 다 찼다");
    assert_eq!(faces_after_clear(&d(&[true, true, false]), 3, 3), Some(2));
    assert_eq!(faces_after_clear(&d(&[true, false, false]), 3, 3), Some(1));
    assert_eq!(faces_after_clear(&d(&[false, false, false]), 3, 3), Some(1));
    assert_eq!(faces_after_clear(&d(&[true, false, true]), 2, 3), None, "가운데 면");
    assert_eq!(faces_after_clear(&d(&[true, true, true]), 3, 3), None, "지워지지 않았다");
    assert_eq!(faces_after_clear(&d(&[false]), 1, 1), None, "1면만 있는 부품은 줄이지 않는다");
}

#[test]
fn quiet_errors_are_the_ones_this_screen_repairs_itself() {
    for e in [
        "넣은 사진이 남아 있지 않습니다. 사진을 다시 넣어 주세요",
        "면 번호는 1~5 사이 정수로 넣으세요",
        "부품이 없습니다: PART-02",
        "이미 있는 코드입니다: PART-02. 다른 코드를 넣거나, 그 부품을 골라서 고치세요",
        "등록된 정의가 없습니다",
        "이 면에는 면 사진이 없어 나사 자리를 넣을 수 없습니다. 사진을 먼저 넣어 주세요(나사 수만 적을 수는 있습니다)",
        "부품 이름을 넣으세요",
    ] {
        assert!(quiet(e), "{e}");
    }
    for e in [crate::inspector::BUSY_TEXT, "모델이 준비되지 않았습니다", "부품 정의를 저장하지 못했습니다 (디스크가 가득 찼습니다)", "요청 실패 (500)"] {
        assert!(!quiet(e), "{e}");
    }
}

#[test]
fn unit_question_is_the_register_windows_sentence() {
    let st = state(true);
    let mut r = rm::Model::default();
    for msg in [rm::Msg::Open, rm::Msg::Reply { path: "/api/define/list".into(), req: Py::Null, body: list_body("PART-01", &A5) }] {
        r = rm::update(r, msg, &st).0;
    }
    r.form.faces = "6".into();
    let (r, _) = rm::update(r, rm::Msg::SaveProduct { ok: 0 }, &st);
    let theirs = r.ask.expect("등록 창이 묻는다").0;
    assert_eq!(unit_question(&st, "PART-01", 6).as_deref(), Some(theirs.as_str()));
    assert!(theirs.contains("5면 가운데 2면") && theirs.contains("6면으로"));
    assert_eq!(unit_question(&st, "PART-01", 5), None);
    assert_eq!(unit_question(&st, "PART-02", 6), None);
    assert_eq!(unit_question(&state(false), "PART-01", 6), None);
}

#[test]
fn every_request_carries_the_mark_and_a_number() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    let acts = t.save();
    assert!(!acts.is_empty());
    for a in &t.sent {
        assert!(is_mine(a), "{a:?}");
        assert!(a.path == RELEASE || id_of(a).is_some(), "{a:?}");
    }
    let list = t.sent.iter().find(|a| a.path.starts_with(LIST)).unwrap();
    assert!(list.path.starts_with("/api/define/list?product=PART-01&by=easy&n="), "{}", list.path);
    let poll = t.sent.iter().find(|a| a.path == DRAFT).unwrap();
    assert_eq!(poll.body.at("by").as_str(), Some("easy"));
    assert!(!is_mine(&Action::bare("/api/define/draft/camera")));
    assert!(!is_mine(&Action::bare("/api/define/list?product=PART-01")));
    assert_eq!(id_of(&Action::bare("/api/define/list?product=N&by=easy&n=12")), Some(12));
}

#[test]
fn esc_goes_to_the_field_or_closes_and_a_held_key_does_nothing() {
    assert_eq!(esc_to(true, false, false, false), EscTo::Field);
    assert_eq!(esc_to(false, false, false, false), EscTo::Close);
    assert_eq!(esc_to(false, true, false, false), EscTo::Nothing);
    assert_eq!(esc_to(false, false, true, false), EscTo::Nothing, "누르고 있는 Esc");
    assert_eq!(esc_to(true, false, true, false), EscTo::Nothing);
    assert_eq!(esc_to(false, false, false, true), EscTo::Nothing);
}

#[test]
fn open_sends_release_and_the_list_then_one_poll() {
    let (mut t, acts) = T::open(state(false), "PART-01");
    assert_eq!(T::paths(&acts), [RELEASE, LIST]);
    assert_eq!((t.m.kind, t.m.sel.clone(), t.m.code.as_str()), (Kind::Known, Sel::Live { face: None }, "PART-01"));
    let a = t.tick(0);
    assert_eq!(T::paths(&a), [DRAFT]);
    assert!(t.tick(400).is_empty() && t.tick(400).is_empty());
    t.reply(&a[0], poll_body(1, &two()));
    assert!(t.tick(250).is_empty());
    assert_eq!(T::paths(&t.tick(100)), [DRAFT]);
}

#[test]
fn the_first_poll_after_any_stop_shows_no_circles_and_two_show_them() {
    let mut t = T::known(false);
    t.poll(&two());
    assert_eq!(shown(&t.m), &[] as &[Circle], "한 번 찾은 원은 보이지 않는다");
    t.poll(&two());
    assert_eq!(shown(&t.m).len(), 2);
    let mut ghost = two();
    ghost.push(c(800.0, 620.0, 22.0));
    t.poll(&ghost);
    assert_eq!(shown(&t.m).len(), 2);
    t.tile(2);
    t.tick(100);
    assert_eq!((t.m.live.clone(), t.m.prev.clone()), (Poll::None, None));
    t.tile(2);
    t.poll(&two());
    assert!(shown(&t.m).is_empty());
}

#[test]
fn a_failed_poll_is_silent_until_the_third_in_a_row() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    assert!(t.b().save);
    for n in 1..=3u32 {
        let p = t.next_poll();
        t.reply(&p, err_body("모델이 준비되지 않았습니다"));
        assert_eq!((t.m.fails, t.b().save, shown(&t.m).len()), (n, false, 0));
        assert_eq!(reason(&t.m), if n < 3 { "" } else { "모델이 준비되지 않았습니다" });
        assert!(t.tick(900).is_empty());
    }
    t.poll(&two());
    assert_eq!((reason(&t.m), t.m.fails), ("", 0));
}

#[test]
fn no_poll_while_still_busy_under_or_without_camera_and_no_pause_without_input() {
    let mut t = T::known(false);
    t.tile(1);
    assert!((0..20).all(|_| t.tick(200).is_empty()));
    let mut t = T::known(false);
    t.rest(&two());
    t.pass(400);
    let now = t.now;
    assert!(t.msg(Msg::Tick { now, cam_ok: false }).is_empty());
    assert_eq!((t.m.live.clone(), t.m.prev.clone()), (Poll::None, None));
    let mut t = T::known(false);
    t.rest(&two());
    let now = t.now;
    t.msg(Msg::Expert(now));
    assert!(t.m.under && t.m.live == Poll::None && t.m.prev.is_none());
    assert!((0..20).all(|_| t.tick(200).is_empty()));
    let (mut t, _) = T::open(state(false), "");
    assert!(t.m.focus_code && (0..20).all(|_| t.tick(200).is_empty()));
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    for _ in 0..1200 {
        t.poll(&two());
        assert!(t.b().save && shown(&t.m).len() == 2);
    }
    let a = t.save();
    assert_eq!(T::paths(&a), [PRODUCTS], "한참 뒤의 첫 누름도 바로 듣는다 (지금 화면을 저장한다)");
}

#[test]
fn a_frame_seen_long_ago_is_never_saved_by_a_late_press() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    assert!(t.b().save);
    for _ in 0..1800 {
        t.tick(100);
    }
    assert!(!t.b().save);
    assert!(t.save().is_empty());
    assert!(t.m.pend.is_none() && t.m.fails >= 3);
}

#[test]
fn a_good_poll_older_than_two_seconds_is_not_ready() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    let _out = t.next_poll();
    assert!(t.b().save);
    t.pass(2100);
    assert!(!t.b().save && !ready(&t.m, t.now));
}

#[test]
fn a_poll_without_an_answer_for_ten_seconds_counts_as_failed() {
    let mut t = T::known(false);
    t.rest(&two());
    let late = t.next_poll();
    assert!(t.tick(9000).is_empty());
    assert_eq!(t.m.fails, 0);
    t.tick(1100);
    assert_eq!((t.m.fails, t.m.live.clone(), t.m.live_out), (1, Poll::Failed, None));
    assert_eq!(reason(&t.m), "");
    let fresh = t.next_poll();
    t.reply(&late, poll_body(90, &two()));
    assert_eq!((t.m.live.clone(), t.m.live_out.is_some()), (Poll::Failed, true));
    t.reply(&fresh, poll_body(91, &two()));
    assert!(matches!(&t.m.live, Poll::Good { draft, .. } if draft.id == 91));
}

#[test]
fn typing_sends_nothing_and_enter_takes_the_code() {
    let mut t = T::known(false);
    t.msg(Msg::CodeFocus(true));
    assert!(t.msg(Msg::CodeTyped("par".into())).is_empty());
    assert_eq!((t.m.field.as_str(), t.m.code.as_str()), ("PAR", "PART-01"));
    t.tile(6);
    assert_eq!(t.m.sel, Sel::Live { face: None });
    assert!(!t.b().tiles && !t.b().save && !t.b().expert);
    t.msg(Msg::CodeTyped("part-02".into()));
    assert!(t.msg(Msg::CodeDone).is_empty());
    assert_eq!((t.m.code.as_str(), t.m.kind, t.m.sel.clone()), ("PART-02", Kind::New, Sel::Live { face: Some(1) }));
    let ts = tiles(&t.m);
    assert_eq!((ts.len(), ts[0].k, ts[0].empty, ts[0].edged), (1, 1, true, true));
    t.msg(Msg::CodeFocus(true));
    assert!(t.msg(Msg::CodeDone).is_empty());
    assert_eq!(t.m.sel, Sel::Live { face: Some(1) });
}

#[test]
fn a_known_code_lists_and_arms_nothing() {
    let mut t = T::fresh("PART-02");
    t.st = state(false);
    let acts = t.typed("part-01");
    assert_eq!(T::paths(&acts), [LIST]);
    assert_eq!((t.m.kind, t.m.sel.clone()), (Kind::Known, Sel::Live { face: None }));
    assert!(tiles(&t.m).is_empty(), "목록을 받기 전에는 면 칸이 없다");
    t.reply(&acts[0], list_body("PART-01", &A5));
    let ts = tiles(&t.m);
    assert_eq!(ts.iter().map(|x| (x.k, x.count.as_str(), x.empty)).collect::<Vec<_>>(), [(1, "5", false), (2, "3", false), (3, "6", false), (4, "4", false), (5, "1", false), (6, "", true)]);
    assert!(ts.iter().all(|x| !x.edged && !x.dim && !x.red), "아무 칸도 골라지지 않았다");
    assert!(ts[0].url.starts_with("/api/define/photo?product=PART-01&face=1&v=7"));
    t.rest(&two());
    assert!(!t.b().save && shown(&t.m).len() == 2);
    assert!(t.save().is_empty());
}

#[test]
fn esc_puts_the_old_code_back_and_an_emptied_field_shows_no_tiles() {
    let mut t = T::known(false);
    t.msg(Msg::CodeFocus(true));
    t.msg(Msg::CodeTyped("pa".into()));
    t.msg(Msg::CodeEsc);
    assert_eq!((t.m.field.as_str(), t.m.code.as_str(), t.m.field_focus), ("PART-01", "PART-01", false));
    assert_eq!(tiles(&t.m).len(), 6);
    assert!(t.typed("").is_empty());
    assert_eq!((t.m.kind, tiles(&t.m).len()), (Kind::NoCode, 0));
}

#[test]
fn a_late_reply_of_the_code_before_is_dropped() {
    let (mut t, acts) = T::open(state(false), "PART-01");
    let poll = t.tick(0);
    t.typed("part-02");
    t.reply(&acts[1], list_body("PART-01", &A5));
    t.reply(&poll[0], poll_body(1, &two()));
    assert_eq!((t.m.info.clone(), t.m.live.clone(), tiles(&t.m).len()), (None, Poll::None, 1));
}

#[test]
fn a_definition_without_photo_or_size_is_a_black_tile_that_cannot_be_edited() {
    let (mut t, acts) = T::open(state(false), "PART-01");
    let body = loads(r#"{"product": {"code": "PART-01", "faces": 2}, "definitions": [{"face": 1, "count": 5, "photo": false, "photo_v": 0, "size": null, "circles": []}, null]}"#).unwrap();
    t.reply(&acts[1], body);
    let ts = tiles(&t.m);
    assert_eq!((ts.len(), ts[0].url.as_str(), ts[0].count.as_str(), ts[0].empty), (3, "", "5", false));
    t.tile(1);
    assert_eq!(still(&t.m), Some((String::new(), None)));
    t.pic(500.0, 300.0);
    assert!(t.m.circles.is_empty() && !t.b().save, "크기를 모르는 면에는 원을 넣을 수 없다");
    assert!(t.b().retake && t.b().delete);
}

#[test]
fn a_new_code_is_made_listed_saved_and_listed_in_that_order() {
    let mut t = T::fresh("PART-02");
    t.rest(&two());
    assert!(t.b().save);
    let a = t.save();
    assert_eq!(T::paths(&a), [PRODUCTS]);
    assert_eq!(dumps(&a[0].body), format!(r#"{{"code": "PART-02", "name": "PART-02", "note": "", "faces": 1, "new": true, "by": "easy", "n": {}}}"#, id_of(&a[0]).unwrap()));
    assert!(t.b().saving && !t.b().save && !t.b().close && !t.b().expert && !t.b().tiles, "저장하는 동안 아무것도 눌리지 않는다");
    assert!(t.tick(400).is_empty(), "저장하는 동안 검사를 보내지 않는다");
    let b = t.reply(&a[0], ok_body());
    assert_eq!(T::paths(&b), [LIST]);
    assert_eq!((t.m.kind, t.m.fresh), (Kind::Known, true));
    let c2 = t.reply(&b[0], list_body("PART-02", &[None]));
    assert_eq!(T::paths(&c2), [SAVE]);
    assert_eq!(c2[0].body.at("product").as_str(), Some("PART-02"));
    assert_eq!((c2[0].body.at("face").as_int(), c2[0].body.at("count").as_int(), c2[0].body.at("draft").as_int()), (Some(1), Some(2), Some(2)));
    assert_eq!(list(c2[0].body.at("circles")).len(), 2);
    let d = t.reply(&c2[0], ok_body());
    assert_eq!(T::paths(&d), [LIST]);
    assert!(t.reply(&d[0], list_body("PART-02", &[Some(2)])).is_empty());
    assert_eq!((t.m.busy, t.m.sel.clone(), reason(&t.m)), (false, Sel::Live { face: Some(2) }, ""));
    assert_eq!(tiles(&t.m).iter().map(|x| (x.k, x.empty, x.edged)).collect::<Vec<_>>(), [(1, false, false), (2, true, true)]);
}

#[test]
fn an_empty_tile_inside_the_count_saves_at_once_and_an_older_product_stays_on_the_saved_tile() {
    let (mut t, acts) = T::open(state(false), "PART-01");
    t.reply(&acts[1], list_body("PART-01", &[Some(5), None, Some(6)]));
    t.tile(2);
    assert_eq!(t.m.sel, Sel::Live { face: Some(2) });
    t.rest(&two());
    let a = t.save();
    assert_eq!(T::paths(&a), [SAVE]);
    let b = t.reply(&a[0], ok_body());
    assert_eq!(T::paths(&b), [LIST]);
    t.reply(&b[0], list_body("PART-01", &[Some(5), Some(2), Some(6)]));
    assert_eq!((t.m.sel.clone(), t.m.circles.len(), t.m.busy), (Sel::Still { face: 2, src: Src::Saved }, 2, false));
}

#[test]
fn a_face_beyond_the_count_grows_the_product_first() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    let a = t.save();
    assert_eq!(T::paths(&a), [PRODUCTS]);
    assert_eq!(dumps(&a[0].body), format!(r#"{{"code": "PART-01", "faces": 6, "new": false, "by": "easy", "n": {}}}"#, id_of(&a[0]).unwrap()), "이름과 메모는 보내지 않는다 (그대로 남는다)");
    let b = t.reply(&a[0], ok_body());
    let mut six = A5.to_vec();
    six.push(None);
    let c2 = t.reply(&b[0], list_body("PART-01", &six));
    assert_eq!(T::paths(&c2), [SAVE]);
    assert_eq!(c2[0].body.at("face").as_int(), Some(6));
    assert!(!t.m.fresh, "있던 부품이다");
}

#[test]
fn an_old_definition_that_comes_back_is_shown_and_not_overwritten() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    let a = t.save();
    let b = t.reply(&a[0], ok_body());
    let mut six = A5.to_vec();
    six.push(Some(3));
    let c2 = t.reply(&b[0], list_body("PART-01", &six));
    assert!(c2.is_empty(), "저장하지 않는다: {c2:?}");
    assert_eq!((t.m.sel.clone(), t.m.busy, t.m.circles.len()), (Sel::Still { face: 6, src: Src::Saved }, false, 3));
    assert!(t.b().retake && t.b().delete);
}

fn made_b() -> T {
    let mut t = T::fresh("PART-02");
    t.rest(&two());
    let a = t.save();
    let b = t.reply(&a[0], ok_body());
    let c2 = t.reply(&b[0], list_body("PART-02", &[None]));
    let d = t.reply(&c2[0], ok_body());
    t.reply(&d[0], list_body("PART-02", &[Some(2)]));
    assert_eq!((t.m.fresh, t.m.sel.clone()), (true, Sel::Live { face: Some(2) }));
    t
}

#[test]
fn another_code_after_a_new_product_is_an_older_product_with_nothing_armed() {
    let mut t = made_b();
    t.st = loads(r#"{"can_control": true, "product": null, "products": [{"code": "PART-01", "faces": 5}, {"code": "PART-02", "faces": 1}], "unit": null}"#).unwrap();
    let acts = t.typed("part-01");
    assert_eq!(T::paths(&acts), [LIST]);
    assert!(!t.m.fresh);
    t.reply(&acts[0], list_body("PART-01", &A5));
    assert_eq!((t.m.kind, t.m.sel.clone()), (Kind::Known, Sel::Live { face: None }));
    t.tile(3);
    assert_eq!(t.m.sel, Sel::Still { face: 3, src: Src::Saved });
    t.tile(3);
    assert_eq!(t.m.sel, Sel::Live { face: None });
    t.rest(&two());
    assert!(!t.b().save && t.save().is_empty());
    t.tile(3);
    t.delete();
    t.pass(700);
    let a = t.delete();
    assert_eq!(T::paths(&a), [CLEAR]);
    let b = t.reply(&a[0], ok_body());
    t.reply(&b[0], list_body("PART-01", &[Some(5), Some(3), None, Some(4), Some(1)]));
    assert_eq!((t.m.sel.clone(), t.m.busy), (Sel::Live { face: None }, false));
    t.tile(3);
    t.rest(&two_moved());
    let a = t.save();
    assert_eq!(T::paths(&a), [SAVE]);
    let b = t.reply(&a[0], ok_body());
    t.reply(&b[0], list_body("PART-01", &[Some(5), Some(3), Some(2), Some(4), Some(1)]));
    assert_eq!(t.m.sel, Sel::Still { face: 3, src: Src::Saved });
    let mut t = made_b();
    t.msg(Msg::CodeFocus(true));
    t.msg(Msg::CodeDone);
    assert!(t.m.fresh);
    t.st = loads(r#"{"can_control": true, "product": null, "products": [{"code": "PART-02", "faces": 1}], "unit": null}"#).unwrap();
    let now = t.now;
    t.msg(Msg::Expert(now));
    t.msg(Msg::ExpertClosed);
    assert!(t.m.fresh && t.m.code == "PART-02");
}

fn one_frame(t: &mut T, replies: Vec<(Action, Py)>, press: Option<Msg>) -> Vec<Action> {
    let mut acts = vec![];
    for (a, body) in replies {
        acts.extend(t.reply(&a, body));
    }
    let now = t.now;
    acts.extend(t.msg(Msg::Tick { now, cam_ok: true }));
    if let Some(p) = press {
        acts.extend(t.msg(p));
    }
    let (pass, refused) = crate::gui::gate(acts.clone(), false, false);
    assert!(refused.is_empty(), "한 화면에 같이 나가 거절될 요청: {:?} (나간 것 {:?})", T::paths(&refused), T::paths(&pass));
    acts
}

#[test]
fn frames_never_hold_a_poll_together_with_a_save_or_a_clear() {
    let mut t = T::known(false);
    t.tile(6);
    t.poll(&two());
    let p = t.next_poll();
    let now = t.now;
    let a = one_frame(&mut t, vec![(p, poll_body(2, &two()))], Some(Msg::Save { now, ok: false }));
    assert_eq!(T::paths(&a), [PRODUCTS]);
    let mut six = A5.to_vec();
    six.push(None);
    let b = one_frame(&mut t, vec![(a[0].clone(), ok_body())], None);
    assert_eq!(T::paths(&b), [LIST]);
    let c2 = one_frame(&mut t, vec![(b[0].clone(), list_body("PART-01", &six))], None);
    assert_eq!(T::paths(&c2), [SAVE]);
    let d = one_frame(&mut t, vec![(c2[0].clone(), ok_body())], None);
    assert_eq!(T::paths(&d), [LIST]);
    six[5] = Some(2);
    let now = t.now;
    let e = one_frame(&mut t, vec![(d[0].clone(), list_body("PART-01", &six))], Some(Msg::Delete { now, ok: false }));
    assert!(e.is_empty(), "{:?}", T::paths(&e));
    assert_eq!(t.m.sel, Sel::Still { face: 6, src: Src::Saved });
    t.pass(700);
    let now = t.now;
    let f = one_frame(&mut t, vec![], Some(Msg::Delete { now, ok: false }));
    assert_eq!(T::paths(&f), [CLEAR]);
    let g = one_frame(&mut t, vec![(f[0].clone(), ok_body())], None);
    assert_eq!(T::paths(&g), [LIST]);
    six[5] = None;
    let h = one_frame(&mut t, vec![(g[0].clone(), list_body("PART-01", &six))], None);
    assert_eq!(T::paths(&h), [PRODUCTS]);
    let i = one_frame(&mut t, vec![(h[0].clone(), ok_body())], None);
    assert_eq!(T::paths(&i), [LIST]);
    let j = one_frame(&mut t, vec![(i[0].clone(), list_body("PART-01", &A5))], None);
    assert!(T::paths(&j).iter().all(|p| *p == DRAFT) && j.len() <= 1, "{:?}", T::paths(&j));
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    t.pass(300);
    let now = t.now;
    let a = one_frame(&mut t, vec![], Some(Msg::Save { now, ok: false }));
    assert_eq!(T::paths(&a), [DRAFT]);
    assert!(matches!(t.m.pend, Some(Pend::Save { .. })));
    let b = one_frame(&mut t, vec![(a[0].clone(), poll_body(3, &two()))], None);
    assert_eq!(T::paths(&b), [PRODUCTS]);
}

#[test]
fn expert_can_be_pressed_from_the_focused_field_when_nothing_was_typed() {
    let (mut t, _) = T::open(state(false), "");
    t.msg(Msg::CodeFocus(true));
    assert!(t.m.field_focus && t.b().expert);
    let now = t.now;
    t.msg(Msg::Expert(now));
    assert!(t.m.under && !t.m.field_focus);
    let mut t = T::known(false);
    t.msg(Msg::CodeFocus(true));
    assert!(t.b().expert, "글이 받아들인 코드 그대로다");
    t.msg(Msg::CodeTyped("par".into()));
    assert!(!t.b().expert);
    let now = t.now;
    t.msg(Msg::Expert(now));
    assert!(!t.m.under);
    assert!(!t.b().save && !t.b().tiles);
}

#[test]
fn exists_makes_the_product_known_lists_and_saves_nothing() {
    let mut t = T::fresh("PART-02");
    t.rest(&two());
    let a = t.save();
    let b = t.reply(&a[0], loads(r#"{"error": "이미 있는 코드입니다: PART-02. 다른 코드를 넣거나, 그 부품을 골라서 고치세요", "exists": true}"#).unwrap());
    assert_eq!(T::paths(&b), [LIST]);
    assert!(t.reply(&b[0], list_body("PART-02", &[Some(2), None])).is_empty());
    assert_eq!((t.m.kind, t.m.sel.clone(), reason(&t.m), t.m.busy, t.m.fresh), (Kind::Known, Sel::Live { face: None }, "", false, false));
    assert_eq!(tiles(&t.m).len(), 3);
}

#[test]
fn a_refused_save_after_a_grow_puts_the_count_back() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    let a = t.save();
    let b = t.reply(&a[0], ok_body());
    let mut six = A5.to_vec();
    six.push(None);
    let c2 = t.reply(&b[0], list_body("PART-01", &six));
    let d = t.reply(&c2[0], err_body("부품 정의를 저장하지 못했습니다 (디스크가 가득 찼습니다)"));
    assert_eq!(T::paths(&d), [PRODUCTS]);
    assert_eq!((d[0].body.at("faces").as_int(), d[0].body.at("new")), (Some(5), &Py::Bool(false)));
    let e = t.reply(&d[0], ok_body());
    assert_eq!(T::paths(&e), [LIST]);
    t.reply(&e[0], list_body("PART-01", &A5));
    assert_eq!((reason(&t.m), t.m.busy, tiles(&t.m).len()), ("부품 정의를 저장하지 못했습니다 (디스크가 가득 찼습니다)", false, 6));
    t.tile(1);
    assert_eq!(reason(&t.m), "");
}

#[test]
fn quiet_errors_leave_the_red_line_empty_and_a_lost_draft_goes_back_to_live() {
    let (mut t, acts) = T::open(state(false), "PART-01");
    t.reply(&acts[1], list_body("PART-01", &[Some(5), None]));
    t.tile(2);
    t.rest(&two());
    t.pic(900.0, 100.0);
    assert!(matches!(t.m.sel, Sel::Still { face: 2, src: Src::Draft(_) }));
    let a = t.save();
    let b = t.reply(&a[0], err_body("넣은 사진이 남아 있지 않습니다. 사진을 다시 넣어 주세요"));
    assert_eq!(T::paths(&b), [LIST]);
    t.reply(&b[0], list_body("PART-01", &[Some(5), None]));
    assert_eq!((reason(&t.m), t.m.sel.clone(), t.m.busy), ("", Sel::Live { face: Some(2) }, false));
    assert_eq!(t.next_poll().path, DRAFT, "새로 검사한다");
}

#[test]
fn a_press_with_a_poll_out_waits_and_saves_the_new_draft() {
    let (mut t, acts) = T::open(state(false), "PART-01");
    t.reply(&acts[1], list_body("PART-01", &[Some(5), None]));
    t.tile(2);
    t.rest(&two());
    let out = t.next_poll();
    assert!(t.b().save);
    assert!(t.save().is_empty(), "검사 답이 오는 중에는 저장을 보내지 않는다");
    assert!(t.b().saving && !t.b().save && !t.b().tiles);
    t.draft += 1;
    let a = t.reply(&out, poll_body(t.draft, &two()));
    assert_eq!(T::paths(&a), [SAVE]);
    assert_eq!(a[0].body.at("draft").as_int(), Some(3), "새 답의 화면을 저장한다");
}

#[test]
fn a_waiting_press_is_given_up_after_two_seconds_without_rest() {
    let (mut t, acts) = T::open(state(false), "PART-01");
    t.reply(&acts[1], list_body("PART-01", &[Some(5), None]));
    t.tile(2);
    t.rest(&two());
    let out = t.next_poll();
    t.save();
    assert!(t.reply(&out, poll_body(9, &two_moved())).is_empty());
    assert!(t.m.pend.is_some());
    t.tick(2100);
    assert!(t.m.pend.is_none() && !t.b().saving);
    assert!(!t.sent.iter().any(|a| a.path == SAVE));
}

#[test]
fn after_a_save_the_button_stays_dark_until_the_product_has_moved() {
    let saved = |t: &mut T| {
        t.tile(2);
        t.rest(&two());
        let a = t.save();
        let b = t.reply(&a[0], ok_body());
        t.reply(&b[0], list_body("PART-01", &[Some(5), Some(2), None]));
        t.tile(3);
        assert_eq!(t.m.sel, Sel::Live { face: Some(3) });
    };
    let start = || {
        let (mut t, acts) = T::open(state(false), "PART-01");
        t.reply(&acts[1], list_body("PART-01", &[Some(5), None, None]));
        t
    };
    let mut t = start();
    saved(&mut t);
    assert!(t.tick(1000).is_empty());
    for _ in 0..6 {
        t.poll(&two());
        assert!(!t.b().save && t.m.guard.is_some());
    }
    assert_eq!(shown(&t.m).len(), 2, "원은 보인다");
    let p = t.next_poll();
    t.reply(&p, err_body(crate::inspector::BUSY_TEXT));
    t.rest(&two());
    assert!(!t.b().save && t.m.guard.is_some());
    t.poll(&[]);
    assert!(t.m.guard.is_none());
    t.rest(&two());
    assert!(t.b().save);
    let mut t = start();
    saved(&mut t);
    t.poll(&two_moved());
    assert!(t.m.guard.is_none() && !t.b().save);
    t.poll(&two_moved());
    assert!(t.b().save);
    let mut t = start();
    saved(&mut t);
    t.poll(&two());
    let wob = |dx: f64| vec![c(612.0, 470.0, 40.0), c(350.0 + dx, 395.0, 40.0), c(200.0 + dx, 300.0, 40.0), c(300.0 + dx, 150.0, 40.0)];
    t.poll(&wob(0.0));
    t.poll(&wob(30.0));
    assert!(t.m.guard.is_some(), "한 번으로는 풀리지 않는다");
    t.poll(&wob(60.0));
    assert!(t.m.guard.is_none());
}

#[test]
fn the_unit_question_comes_only_when_the_inspected_products_count_would_change() {
    let mut t = T::known(true);
    t.tile(6);
    t.rest(&two());
    assert!(t.save().is_empty());
    assert!(t.m.ask.as_ref().is_some_and(|a| a.0.contains("6면으로")), "{:?}", t.m.ask);
    assert!(!t.b().save && !t.b().tiles && !t.b().expert);
    let now = t.now;
    assert!(t.msg(Msg::Confirm(false, now)).is_empty());
    assert!(t.m.ask.is_none() && !t.m.busy);
    t.save();
    t.rest(&two());
    let now = t.now;
    let a = t.msg(Msg::Confirm(true, now));
    assert_eq!(T::paths(&a), [PRODUCTS]);
    let (mut t, acts) = T::open(state(true), "PART-01");
    t.reply(&acts[1], list_body("PART-01", &[Some(5), None, Some(6), Some(4), Some(1)]));
    t.tile(2);
    t.rest(&two());
    assert_eq!(T::paths(&t.save()), [SAVE]);
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    assert_eq!(T::paths(&t.save()), [PRODUCTS]);
}

#[test]
fn a_press_on_the_live_picture_freezes_the_frame_and_edits_its_circles() {
    let mut t = T::known(false);
    t.rest(&two());
    t.pic(612.0, 470.0);
    assert_eq!(t.m.sel, Sel::Live { face: None });
    t.tile(6);
    t.tick(350);
    assert!(t.m.live_out.is_some());
    t.pic(612.0, 470.0);
    assert!(matches!(t.m.pend, Some(Pend::Freeze { .. })) && matches!(t.m.sel, Sel::Live { .. }));
    let p = t.sent.last().unwrap().clone();
    t.reply(&p, poll_body(5, &two()));
    assert!(matches!(&t.m.sel, Sel::Still { face: 6, src: Src::Draft(d) } if d.id == 5));
    assert_eq!(t.m.circles, vec![two()[1]], "누른 원이 빠졌다");
    assert_eq!((t.m.live.clone(), t.m.prev.clone()), (Poll::None, None));
    t.pic(200.0, 200.0);
    assert_eq!(t.m.circles.len(), 2);
    assert!((t.m.circles[1][2] * 1024.0 - 40.0).abs() < 1e-9);
    assert!(t.b().save && t.b().retake && !t.b().delete && !t.b().field && !t.b().expert);
    assert!(dirty(&t.m));
    let a = t.save();
    assert_eq!(T::paths(&a), [PRODUCTS]);
    assert_eq!(t.m.job.as_ref().map(|j| (j.face, j.circles.len(), j.draft, j.raw.as_ref().map(Vec::len))), Some((6, 2, Some(5), Some(2))));
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    t.pic(900.0, 100.0);
    assert!(matches!(&t.m.sel, Sel::Still { src: Src::Draft(d), .. } if d.id == 2));
    assert_eq!(t.m.circles.len(), 3);
}

#[test]
fn no_circles_on_the_table_then_a_tap_adds_the_first_one() {
    let mut t = T::fresh("PART-02");
    t.rest(&[]);
    assert!(!t.b().save);
    t.pic(512.0, 384.0);
    assert!(matches!(t.m.sel, Sel::Still { .. }));
    assert_eq!(t.m.circles.len(), 1);
    assert!((t.m.circles[0][2] - rm::REG_R).abs() < 1e-3, "첫 원: 사진 너비의 3%");
    assert!(t.b().save);
    t.pic(512.0, 384.0);
    assert!(t.m.circles.is_empty() && !t.b().save);
}

#[test]
fn edits_of_a_stored_face_are_saved_without_a_draft() {
    let mut t = T::known(false);
    t.tile(2);
    assert_eq!((t.m.sel.clone(), t.m.circles.len()), (Sel::Still { face: 2, src: Src::Saved }, 3));
    assert!(!t.b().save && !dirty(&t.m), "고친 것이 없으면 등록은 꺼져 있다");
    t.pic(700.0, 600.0);
    assert!(dirty(&t.m) && t.b().save && t.b().delete);
    let a = t.save();
    assert_eq!(T::paths(&a), [SAVE]);
    assert!(a[0].body.at("draft").is_null() && a[0].body.at("count").as_int() == Some(4));
    let b = t.reply(&a[0], ok_body());
    t.reply(&b[0], list_body("PART-01", &[Some(5), Some(4), Some(6), Some(4), Some(1)]));
    assert_eq!((t.m.sel.clone(), dirty(&t.m), t.m.guard.clone()), (Sel::Still { face: 2, src: Src::Saved }, false, None));
}

#[test]
fn retake_keeps_the_stored_face_until_the_new_one_is_saved() {
    let mut t = T::known(false);
    t.tile(3);
    let now = t.now;
    assert!(t.msg(Msg::Retake(now)).is_empty(), "다시 찍기는 아무것도 보내지 않는다 (지우지 않는다)");
    assert_eq!((t.m.sel.clone(), retake_of(&t.m)), (Sel::Live { face: Some(3) }, Some(3)));
    let ts = tiles(&t.m);
    assert!(ts[2].dim && ts[2].edged && !ts[2].empty && ts[2].count == "6", "면 칸은 흐리게, 저장된 것은 그대로");
    assert!(t.b().retake && t.b().retake_lit);
    t.msg(Msg::Retake(now));
    assert_eq!((t.m.sel.clone(), t.m.circles.len()), (Sel::Still { face: 3, src: Src::Saved }, 6));
    assert!(!t.b().retake_lit);
    t.msg(Msg::Retake(now));
    t.rest(&two());
    assert!(t.b().save);
    let a = t.save();
    assert_eq!(T::paths(&a), [SAVE]);
    assert_eq!((a[0].body.at("face").as_int(), a[0].body.at("draft").as_int()), (Some(3), Some(2)));
    assert!(!t.sent.iter().any(|a| a.path == CLEAR));
    let b = t.reply(&a[0], err_body("부품 정의를 저장하지 못했습니다 (x)"));
    t.reply(&b[0], list_body("PART-01", &A5));
    assert_eq!(tiles(&t.m)[2].count, "6");
}

#[test]
fn retake_from_a_frozen_frame_is_live_at_once() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    t.pic(900.0, 100.0);
    assert!(matches!(t.m.sel, Sel::Still { .. }) && dirty(&t.m));
    let now = t.now;
    t.msg(Msg::Retake(now));
    assert_eq!((t.m.sel.clone(), dirty(&t.m), t.m.circles.len()), (Sel::Live { face: Some(6) }, false, 0));
    assert!(!t.b().retake_lit, "빈 면이다: 다시 찍기가 켜진 것이 아니다");
}

#[test]
fn delete_needs_a_second_press_between_600_ms_and_5_s() {
    let mut t = T::known(false);
    t.tile(3);
    assert!(t.delete().is_empty());
    assert!(t.b().delete_red && tiles(&t.m)[2].red);
    t.pass(100);
    assert!(t.delete().is_empty() && t.b().delete_red);
    t.pass(600);
    let a = t.delete();
    assert_eq!(T::paths(&a), [CLEAR]);
    assert_eq!((a[0].body.at("product").as_str(), a[0].body.at("face").as_int()), (Some("PART-01"), Some(3)));
    assert!(t.b().saving && !t.b().delete);
    let mut t = T::known(false);
    t.tile(3);
    t.delete();
    t.tick(5100);
    assert!(!t.b().delete_red && t.m.arm.is_none());
    assert!(t.delete().is_empty() && t.b().delete_red);
    t.pass(700);
    t.tile(2);
    t.tile(3);
    assert!(!t.b().delete_red);
    t.pass(700);
    assert!(t.delete().is_empty(), "다시 첫 누름이다");
}

#[test]
fn a_middle_face_leaves_a_hole_and_the_list_comes_also_after_an_error() {
    let mut t = T::known(false);
    t.tile(3);
    t.delete();
    t.pass(700);
    let a = t.delete();
    let b = t.reply(&a[0], err_body("3면 정의는 지웠지만 면 사진 파일은 지우지 못했습니다 (x). 남은 사진은 화면에 나오지 않습니다"));
    assert_eq!(T::paths(&b), [LIST]);
    assert!(t.reply(&b[0], list_body("PART-01", &[Some(5), Some(3), None, Some(4), Some(1)])).is_empty(), "가운데 면: 면 수는 그대로");
    assert_eq!((t.m.sel.clone(), t.m.busy), (Sel::Live { face: None }, false));
    assert!(reason(&t.m).starts_with("3면 정의는 지웠지만"));
    let ts = tiles(&t.m);
    assert_eq!((ts.len(), ts[2].empty), (6, true));
    t.tile(3);
    assert_eq!(t.m.sel, Sel::Live { face: Some(3) });
}

#[test]
fn deleting_the_last_face_also_shrinks_the_count() {
    let mut t = T::known(false);
    t.tile(5);
    t.delete();
    t.pass(700);
    let a = t.delete();
    let b = t.reply(&a[0], ok_body());
    let c2 = t.reply(&b[0], list_body("PART-01", &[Some(5), Some(3), Some(6), Some(4), None]));
    assert_eq!(T::paths(&c2), [PRODUCTS]);
    assert_eq!(dumps(&c2[0].body), format!(r#"{{"code": "PART-01", "faces": 4, "new": false, "by": "easy", "n": {}}}"#, id_of(&c2[0]).unwrap()));
    assert!(t.m.busy);
    let d = t.reply(&c2[0], ok_body());
    assert_eq!(T::paths(&d), [LIST]);
    t.reply(&d[0], list_body("PART-01", &[Some(5), Some(3), Some(6), Some(4)]));
    assert_eq!((tiles(&t.m).len(), t.m.busy, t.m.sel.clone()), (5, false, Sel::Live { face: None }));
    let mut t = T::known(true);
    t.tile(5);
    t.delete();
    t.pass(700);
    assert!(t.delete().is_empty());
    assert!(t.m.ask.as_ref().is_some_and(|a| a.0.contains("4면으로")));
    let now = t.now;
    assert_eq!(T::paths(&t.msg(Msg::Confirm(true, now))), [CLEAR]);
    let mut t = T::known(true);
    t.tile(3);
    t.delete();
    t.pass(700);
    assert_eq!(T::paths(&t.delete()), [CLEAR]);
}

#[test]
fn close_with_a_frozen_frame_needs_two_presses_600_ms_apart() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    t.pic(900.0, 100.0);
    let now = t.now;
    t.msg(Msg::Close(now));
    assert!(t.m.open && t.b().close_red);
    t.pass(100);
    let now = t.now;
    t.msg(Msg::Close(now));
    assert!(t.m.open && t.b().close_red);
    t.tick(60_000);
    assert!(t.b().close_red);
    let now = t.now;
    t.msg(Msg::Close(now));
    assert!(!t.m.open);
    let n = t.m.next;
    assert!(t.tick(100).is_empty());
    let acts = t.msg(Msg::Open { code: "PART-01".into() });
    assert!(id_of(&acts[1]).unwrap() > n);
}

#[test]
fn another_press_disarms_close_and_a_dirty_tile_press_arms_first() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    t.pic(900.0, 100.0);
    let now = t.now;
    t.msg(Msg::Close(now));
    t.pass(700);
    t.pic(100.0, 100.0);
    assert!(!t.b().close_red);
    let now = t.now;
    t.msg(Msg::Close(now));
    assert!(t.m.open, "다시 첫 누름이다");
    t.tile(2);
    assert!(matches!(t.m.sel, Sel::Still { face: 6, .. }) && tiles(&t.m)[1].red && !t.b().close_red);
    t.pass(100);
    t.tile(2);
    assert!(matches!(t.m.sel, Sel::Still { face: 6, .. }));
    t.pass(600);
    t.tile(2);
    assert_eq!(t.m.sel, Sel::Still { face: 2, src: Src::Saved });
}

#[test]
fn without_edits_one_press_closes_and_busy_ignores_close_and_expert() {
    let mut t = T::known(false);
    let now = t.now;
    t.msg(Msg::Close(now));
    assert!(!t.m.open);
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    t.save();
    let now = t.now;
    t.msg(Msg::Close(now));
    t.msg(Msg::Expert(now));
    assert!(t.m.open && t.m.busy && !t.m.under);
}

#[test]
fn expert_hands_over_and_coming_back_looks_the_code_up_again() {
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    let now = t.now;
    assert!(t.msg(Msg::Expert(now)).is_empty());
    assert!(t.m.under && t.m.live == Poll::None);
    assert!(!t.b().save && !t.b().tiles && !t.b().close && !t.b().field, "고급 창 밑에서는 아무것도 눌리지 않는다");
    let a = t.msg(Msg::ExpertClosed);
    assert_eq!(T::paths(&a), [LIST]);
    t.reply(&a[0], list_body("PART-01", &A5[..4]));
    assert_eq!((t.m.under, t.m.sel.clone(), tiles(&t.m).len()), (false, Sel::Live { face: None }, 5));
    let now = t.now;
    t.msg(Msg::Expert(now));
    t.st = loads(r#"{"can_control": true, "product": null, "products": [], "unit": null}"#).unwrap();
    assert!(t.msg(Msg::ExpertClosed).is_empty());
    assert_eq!((t.m.kind, t.m.sel.clone(), tiles(&t.m).len()), (Kind::New, Sel::Live { face: None }, 1));
    let mut t = T::known(false);
    t.tile(6);
    t.rest(&two());
    t.pic(900.0, 100.0);
    let now = t.now;
    t.msg(Msg::Expert(now));
    assert!(!t.m.under);
}

#[test]
fn a_view_only_screen_sends_no_writes() {
    let mut t = T::known(false);
    t.st = loads(r#"{"can_control": false, "product": {"code": "PART-01"}, "products": [{"code": "PART-01"}], "unit": null}"#).unwrap();
    t.tile(6);
    t.rest(&two());
    let b = buttons(&t.m, false, t.now);
    assert!(!b.save && !b.retake && !b.delete && !b.field && !b.expert && b.close);
    assert!(t.save().is_empty());
    t.pic(900.0, 100.0);
    assert!(matches!(t.m.sel, Sel::Live { .. }));
}

#[test]
fn held_results_are_released_at_most_once_a_second() {
    let mut t = T::known(false);
    let now = t.now;
    assert_eq!(T::paths(&t.msg(Msg::Held(now))), [RELEASE]);
    assert!(t.msg(Msg::Held(now + Duration::from_millis(500))).is_empty());
    assert_eq!(T::paths(&t.msg(Msg::Held(now + Duration::from_millis(1000)))), [RELEASE]);
}

#[test]
fn wake_names_the_next_clock_event() {
    let mut t = T::known(false);
    t.tick(0);
    assert_eq!(wake(&t.m, t.now), Some(POLL_GIVE_UP));
    let p = t.sent.last().unwrap().clone();
    t.reply(&p, poll_body(1, &two()));
    assert_eq!(wake(&t.m, t.now), Some(LIVE_REST));
    t.tile(1);
    t.tick(100);
    assert_eq!(wake(&t.m, t.now), None);
    t.delete();
    assert_eq!(wake(&t.m, t.now), Some(DELETE_ARM + Duration::from_millis(1)));
    assert_eq!(wake(&Model::default(), t.now), None);
}
