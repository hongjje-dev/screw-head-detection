//! 설치 점검 창의 규칙을 보는 시험. 흉내 낸 답과 시각을 넣는다.

use super::*;
use crate::doctor::rules::{BrightIn, HeightIn};
use crate::doctor::scale;
use crate::store::{dumps, loads};

pub const SPOTS: [[f64; 3]; 5] = [[200.0, 160.0, 28.0], [560.0, 150.0, 28.0], [420.0, 330.0, 28.0], [860.0, 560.0, 28.0], [240.0, 560.0, 28.0]];
pub const SCREWS: [[f64; 3]; 5] = [[206.65, 167.27, 27.41], [560.13, 160.49, 27.42], [422.18, 337.07, 27.71], [851.30, 566.32, 27.32], [242.99, 560.42, 27.55]];
pub const BRIGHT: f64 = 104.6;
pub const SCALE: f64 = 0.981913682319409;
pub const PHOTO: &str = "/api/define/photo?product=PART-01&face=3&v=7";

pub fn look_json(ref_e: Option<f64>, ref_b: Option<f64>, sure: bool) -> String {
    let seen: Vec<Option<(f64, f64)>> = SCREWS.iter().map(|q| Some((q[0], q[1]))).collect();
    let fit = if sure { scale::fit(&SPOTS, &seen) } else { None };
    let e = fit.map(|f| f.e);
    let h = rules::height(&HeightIn { face: sure.then_some(3), sure, found: if sure { 5 } else { 0 }, expected: if sure { 5 } else { 0 }, e, ref_e });
    let b = rules::bright(&BrightIn { brightness: Some(BRIGHT), ref_b });
    let num = |v: Option<f64>| v.map_or("null".to_string(), |x| dumps(&Py::Float(x)));
    let targets: Vec<String> = scale::targets(&SPOTS, fit.as_ref(), h.target, (1024.0, 768.0)).iter().map(|t| format!("[{:.2}, {:.2}, {:.2}]", t[0], t[1], t[2])).collect();
    let screws: Vec<String> = if sure { SCREWS.iter().enumerate().map(|(i, q)| format!(r#"{{"n": {}, "x": {}, "y": {}, "r": {}, "found": true, "read": false}}"#, i + 1, q[0], q[1], q[2])).collect() } else { vec![] };
    let focus = if sure { format!(r#"{{"n": 1, "x": {}, "y": {}, "r": {}, "photo": "{PHOTO}", "px": 200.0, "py": 160.0, "pr": 28.0}}"#, SCREWS[0][0], SCREWS[0][1], SCREWS[0][2]) } else { "null".to_string() };
    format!(
        concat!(
            r#"{{"ok": true, "k": 7, "w": 1024, "h": 768, "face": {face}, "sure": {sure}, "found": {n}, "expected": {n}, "missing": 0, "read": 0, "unread": {n}, "#,
            r#""brightness": {bright}, "clipped": 0.2, "screws": [{screws}], "e": {e}, "targets": [{targets}], "#,
            r#""height": {{"light": "{hl}", "reason": "{hr}", "num": {hn}, "move": "{mv}", "target": {target}}}, "#,
            r#""bright": {{"light": "{bl}", "reason": "{br}", "num": {bn}, "target": {bt}}}, "unread_screws": [{unread}], "focus": {focus}, "undo": false}}"#
        ),
        face = if sure { "3" } else { "null" },
        sure = sure,
        n = if sure { 5 } else { 0 },
        bright = BRIGHT,
        screws = screws.join(", "),
        e = num(e),
        targets = targets.join(", "),
        hl = h.v.light.key(),
        hr = h.v.reason,
        hn = num(h.v.num),
        mv = h.mv.key(),
        target = h.target,
        bl = b.light.key(),
        br = b.reason,
        bn = num(b.num),
        bt = num(ref_b),
        unread = if sure { "1, 2, 3, 4, 5" } else { "" },
        focus = focus,
    )
}

fn item(key: &str, light: &str, reason: &str, num: &str) -> String {
    format!(r#"{{"key": "{key}", "light": "{light}", "reason": "{reason}", "num": {num}}}"#)
}

pub fn auto_json(camera: (&str, &str), storage: (&str, &str, &str), board: (&str, &str), can_finish: bool) -> String {
    let items = [
        item("camera", camera.0, camera.1, "null"),
        item("model", "green", "", "null"),
        item("product", "green", "", "null"),
        item("storage", storage.0, storage.1, storage.2),
        item("board", board.0, board.1, "null"),
        item("clock", "green", "", "null"),
    ];
    let lights: Vec<Light> = [camera.0, "green", "green", storage.0, board.0, "green"].iter().map(|l| Light::from_key(l)).collect();
    format!(r#"{{"ok": true, "items": [{}], "light": "{}", "waiting": {}, "cam_text": "", "can_finish": {can_finish}}}"#, items.join(", "), doctor::worst(&lights).key(), camera.0 == "grey")
}

pub fn auto_green() -> String {
    auto_json(("green", ""), ("green", "", "21.4"), ("green", ""), false)
}

pub fn auto_red() -> String {
    auto_json(("red", "replug"), ("yellow", "disk_warn", "1.5"), ("yellow", "governor"), false)
}

pub fn auto_wait() -> String {
    auto_json(("grey", "waiting"), ("green", "", "21.4"), ("green", ""), false)
}

pub fn open_json(auto: &str) -> String {
    format!(r#"{{"ok": true, "mode": "on", "product": {{"code": "PART-01", "name": "Part 01", "faces": 5}}, "reference": false, "date": "2024-10-23", "height_face": 3, {}"#, &auto[r#"{"ok": true, "#.len()..])
}

pub fn test_json(face: u32, result: (&str, &str, &str), lights: [&str; 5], can_finish: bool) -> String {
    let faces: Vec<String> = lights.iter().enumerate().map(|(i, l)| format!(r#"{{"face": {}, "light": "{}", "reason": "{}", "notes": []}}"#, i + 1, if l.is_empty() { "grey" } else { l }, if i as u32 + 1 == face { result.1 } else { "" })).collect();
    let next = lights.iter().position(|l| *l != "green").map_or("null".to_string(), |i| (i + 1).to_string());
    format!(
        r#"{{"ok": true, "result": {{"face": {face}, "light": "{}", "reason": "{}", "num": {}, "id": "20241023-101500_PART-01_f{face}_001_n05_a00_000", "got": {face}, "found": 5, "expected": 5, "read": 0, "notes": [], "e": 0.98, "brightness": 100.0}}, "faces": [{}], "next": {next}, "e_median": 0.98, "can_finish": {can_finish}}}"#,
        result.0,
        result.1,
        result.2,
        faces.join(", ")
    )
}

pub const START_JSON: &str = r#"{"ok": true, "faces": [{"face": 1, "light": "grey", "reason": "", "notes": []}, {"face": 2, "light": "grey", "reason": "", "notes": []}, {"face": 3, "light": "grey", "reason": "", "notes": []}, {"face": 4, "light": "grey", "reason": "", "notes": []}, {"face": 5, "light": "grey", "reason": "", "notes": []}], "next": 1}"#;
pub const WELCOME_JSON: &str = concat!(
    r#"{"ok": true, "welcome": {"name": "Part 01", "code": "PART-01", "date": "2024-10-23", "faces": ["#,
    r#"{"face": 1, "light": "green", "photo": "/api/define/photo?product=PART-01&face=1&v=5"}, {"face": 2, "light": "green", "photo": "/api/define/photo?product=PART-01&face=2&v=5"}, "#,
    r#"{"face": 3, "light": "green", "photo": "/api/define/photo?product=PART-01&face=3&v=7"}, {"face": 4, "light": "green", "photo": "/api/define/photo?product=PART-01&face=4&v=5"}, "#,
    r#"{"face": 5, "light": "green", "photo": "/api/define/photo?product=PART-01&face=5&v=5"}], "#,
    r#""steps": [{"key": "auto", "light": "green"}, {"key": "height", "light": "green"}, {"key": "focus", "light": "green"}, {"key": "bright", "light": "yellow"}, "#,
    r#"{"key": "glare", "light": "green"}, {"key": "test", "light": "green"}]}, "reference_written": false}"#
);
pub const STATE_RUN: &str = r#"{"ok": true, "running": true, "phase": "fit", "done": 6, "total": 12, "outcome": null, "error": "", "undo": true}"#;
pub const STATE_END: &str = r#"{"ok": true, "running": false, "phase": "idle", "done": 12, "total": 12, "outcome": "changed", "error": "", "saved": true, "undo": true}"#;

fn with_height(json: &str, light: &str, reason: &str, num: &str) -> String {
    let i = json.find(r#""height": {"#).unwrap();
    let j = i + json[i..].find(r#""move""#).unwrap();
    format!(r#"{}"height": {{"light": "{light}", "reason": "{reason}", "num": {num}, {}"#, &json[..i], &json[j..])
}

fn at(t: Instant, ms: u64) -> Instant {
    t + Duration::from_millis(ms)
}

fn re(d: Doc, path: &str, json: &str, now: Instant) -> Doc {
    let (d, a) = update(d, Msg::Reply { path: path.to_string(), body: loads(json).unwrap(), now });
    assert!(a.is_empty(), "답은 요청을 내지 않는다: {a:?}");
    d
}

fn paths(a: &[Action]) -> Vec<&str> {
    a.iter().map(|a| a.path.as_str()).collect()
}

fn tick(d: Doc, now: Instant) -> (Doc, Vec<Action>) {
    update(d, Msg::Tick { now })
}

pub fn opened(auto: &str, t: Instant) -> Doc {
    let (d, a) = update(Doc::default(), Msg::Open { mode: Mode::On, now: t });
    assert_eq!(a, vec![Action::bare(OPEN)]);
    re(d, OPEN, &open_json(auto), t)
}

fn looked(json: &str, t: Instant) -> Doc {
    let (d, a) = tick(opened(&auto_green(), t), at(t, 50));
    assert_eq!(paths(&a), [LOOK]);
    re(d, LOOK, json, at(t, 100))
}

fn row(d: &Doc, step: Step) -> Row {
    rows(d)[step.index()].clone()
}

fn testing(t: Instant) -> Doc {
    let (d, _) = update(opened(&auto_green(), t), Msg::Go(Step::Test));
    let (d, a) = tick(d, at(t, 50));
    assert_eq!(paths(&a), [TEST_START]);
    re(d, TEST_START, START_JSON, at(t, 60))
}

#[test]
fn doctor_model_open_asks_once_and_reads_the_product_and_the_first_auto() {
    let t = Instant::now();
    let (d, a) = update(Doc::default(), Msg::Open { mode: Mode::Reference, now: t });
    assert_eq!(a, vec![Action::bare(OPEN)]);
    assert!(d.open && d.mode == Some(Mode::Reference) && d.auto_out && !d.ready);
    let (d, a) = tick(d, at(t, 5000));
    assert!(a.is_empty());
    let d = re(d, OPEN, &open_json(&auto_red()), at(t, 5100));
    assert_eq!((d.code.as_str(), d.name.as_str(), d.faces_n, d.date.as_str()), ("PART-01", "Part 01", 5, "2024-10-23"));
    assert_eq!((d.auto, d.waiting, d.can_finish, d.cur()), (Some(Light::Red), false, false, Step::Auto));
    assert_eq!(d.items.len(), 6);
    let (c, a) = update(Doc::default(), Msg::Tick { now: t });
    assert!(a.is_empty() && c == Doc::default());
    let (c, a) = update(Doc::default(), Msg::Reply { path: AUTO.into(), body: loads(&auto_green()).unwrap(), now: t });
    assert!(a.is_empty() && c == Doc::default());
    let (d, _) = update(Doc::default(), Msg::Open { mode: Mode::On, now: t });
    let d = re(d, OPEN, r#"{"error": "없는 주소입니다: /api/doctor/open"}"#, t);
    assert_eq!(d.err, "없는 주소입니다: /api/doctor/open");
    let (d, a) = update(d, Msg::Close);
    assert!(!d.open && paths(&a) == [CLOSE]);
}

#[test]
fn doctor_model_auto_is_asked_every_second_one_at_a_time() {
    let t = Instant::now();
    let d = opened(&auto_red(), t);
    let (d, a) = tick(d, at(t, 500));
    assert!(a.is_empty(), "1초가 안 됐다");
    let (d, a) = tick(d, at(t, 1000));
    assert_eq!(a, vec![Action::bare(AUTO)]);
    let (d, a) = tick(d, at(t, 9000));
    assert!(a.is_empty(), "답을 기다리는 동안에는 또 보내지 않는다");
    let d = re(d, AUTO, &auto_red(), at(t, 9100));
    let (d, a) = tick(d, at(t, 10_000));
    assert!(a.is_empty(), "앞 답을 받은 때부터 센다");
    let (d, a) = tick(d, at(t, 10_100));
    assert_eq!(paths(&a), [AUTO]);
    let d = re(d, AUTO, r#"{"error": "설치 점검이 닫혀 있습니다"}"#, at(t, 10_200));
    assert_eq!((d.auto, d.items.len(), d.auto_out), (Some(Light::Red), 6, false));
    assert_eq!(wake(&d, at(t, 10_700)), Some(Duration::from_millis(500)));
    assert_eq!(wake(&d, at(t, 11_150)), Some(Duration::from_millis(50)));
    assert_eq!(wake(&Doc::default(), t), None);
}

#[test]
fn doctor_model_auto_green_moves_to_height_once() {
    let t = Instant::now();
    let d = opened(&auto_green(), t);
    assert_eq!((d.cur(), d.advanced), (Step::Height, true));
    let (d, _) = update(d, Msg::Go(Step::Auto));
    let d = re(d, AUTO, &auto_green(), at(t, 1000));
    assert_eq!(d.cur(), Step::Auto);
    let d = opened(&auto_red(), t);
    assert_eq!((d.cur(), d.advanced), (Step::Auto, false));
    let d = re(d, AUTO, &auto_green(), at(t, 1000));
    assert_eq!((d.cur(), d.advanced), (Step::Height, true));
    let (d, _) = update(opened(&auto_red(), t), Msg::Go(Step::Bright));
    let d = re(d, AUTO, &auto_green(), at(t, 1000));
    assert_eq!((d.cur(), d.advanced), (Step::Bright, false));
}

#[test]
fn doctor_model_look_runs_every_three_seconds_only_in_steps_two_to_five() {
    let t = Instant::now();
    let d = looked(&look_json(None, None, true), t);
    assert!(d.seen.is_some() && !d.look_out);
    let (d, a) = tick(d, at(t, 3000));
    assert!(a.iter().all(|a| a.path != LOOK), "3초가 안 됐다 (답은 100 ms 에 왔다)");
    let d = re(d, AUTO, &auto_green(), at(t, 3050));
    let (d, a) = tick(d, at(t, 3100));
    assert_eq!(paths(&a), [LOOK]);
    let (d, a) = tick(d, at(t, 9000));
    assert!(a.iter().all(|a| a.path != LOOK), "답을 기다리는 동안에는 또 보내지 않는다");
    let d = re(d, LOOK, &look_json(None, None, true), at(t, 9100));
    for step in [Step::Focus, Step::Bright, Step::Glare] {
        let (d, _) = update(d.clone(), Msg::Go(step));
        let (_, a) = tick(d, at(t, 9200));
        assert_eq!(paths(&a), [LOOK], "{step:?}");
    }
    for step in [Step::Auto, Step::Test] {
        let (d, _) = update(d.clone(), Msg::Go(step));
        let (_, a) = tick(d, at(t, 20_000));
        assert!(a.iter().all(|a| a.path != LOOK), "{step:?}: {:?}", paths(&a));
    }
    let (d, _) = tick(d, at(t, 12_100));
    let d = re(d, LOOK, r#"{"error": "카메라 프레임이 없습니다"}"#, at(t, 12_200));
    assert!(d.seen.is_none() && d.look_failed);
    assert_eq!(row(&d, Step::Height).line, "알아보지 못함");
    let (_, a) = tick(d, at(t, 15_200));
    assert!(paths(&a).contains(&LOOK));
}

#[test]
fn doctor_model_next_walks_the_six_steps_in_order() {
    let t = Instant::now();
    let mut d = opened(&auto_red(), t);
    let mut seen = vec![d.cur()];
    for _ in 0..7 {
        d = update(d, Msg::Next).0;
        seen.push(d.cur());
    }
    assert_eq!(seen, [Step::Auto, Step::Height, Step::Focus, Step::Bright, Step::Glare, Step::Test, Step::Test, Step::Test]);
    assert_eq!(rows(&d).iter().filter(|r| r.open).map(|r| r.step).collect::<Vec<_>>(), [Step::Test], "펼친 줄은 하나뿐이다");
    assert_eq!(bottom(&d), Bottom { text: FINISH_TEXT, enabled: false, finish: true, on: false });
    assert_eq!(bottom(&opened(&auto_red(), t)), Bottom { text: NEXT_TEXT, enabled: true, finish: false, on: false });
    let (d, _) = update(d, Msg::Go(Step::Focus));
    assert_eq!((d.cur(), bottom(&d).text), (Step::Focus, NEXT_TEXT));
}

#[test]
fn doctor_model_waiting_greys_every_row_and_keeps_ticks_and_results() {
    let t = Instant::now();
    let d = looked(&look_json(None, None, true), t);
    let (d, _) = update(d, Msg::Check(Step::Focus, true));
    let (d, _) = update(d, Msg::Check(Step::Glare, true));
    let lights = |d: &Doc| rows(d).map(|r| r.light);
    assert_eq!(lights(&d), [Light::Green, Light::Green, Light::Green, Light::Green, Light::Green, Light::Grey]);
    let w = re(d.clone(), AUTO, &auto_wait(), at(t, 1200));
    assert!(w.waiting);
    assert_eq!(lights(&w), [Light::Grey; 6]);
    assert_eq!(rows(&w).iter().map(|r| r.line.as_str()).collect::<Vec<_>>(), ["", "카메라 기다림", "", "", "", ""]);
    assert_eq!(rows(&d).map(|r| r.num), ["", "", "", "105", "5", "0/5"].map(String::from));
    assert_eq!(rows(&w).map(|r| r.num), [""; 6].map(String::from));
    let long = crate::camera::REVIVING_TEXT;
    assert_eq!(head_camera(&w, false, long), (Light::Grey, String::new()));
    assert_eq!(head_camera(&w, true, "연결됨 · Basler"), (Light::Grey, String::new()));
    assert_eq!(head_camera(&d, true, "연결됨 · Basler"), (Light::Green, "연결됨 · Basler".to_string()));
    assert_eq!(head_camera(&d, false, crate::camera::REPLUG_TEXT), (Light::Red, String::new()));
    assert!(overlay(&w).is_empty() && !can_check(&w, Step::Focus));
    let (w, a) = tick(w, at(t, 10_000));
    assert_eq!(paths(&a), [AUTO], "보기는 쉰다");
    let (w, _) = update(w, Msg::Go(Step::Test));
    assert_eq!(row(&w, Step::Test).line, "카메라 기다림");
    let (w, a) = tick(w, at(t, 10_050));
    assert!(a.is_empty(), "기다리는 동안에는 시험 검사도 시작하지 않는다");
    assert!(!shot(&w).enabled && !bottom(&w).enabled);
    let (w, a) = update(w, Msg::Shoot);
    assert!(a.is_empty());
    assert!(w.focus && w.glare && w.seen == d.seen);
    let (w, _) = update(w, Msg::Go(Step::Height));
    let w = re(w, AUTO, &auto_green(), at(t, 11_000));
    assert_eq!(lights(&w), lights(&d));
    let (_, a) = tick(w, at(t, 11_010));
    assert_eq!(paths(&a), [LOOK]);
}

#[test]
fn doctor_model_rows_show_numbers_and_one_line_only_while_not_green() {
    let t = Instant::now();
    let d = looked(&look_json(None, None, true), t);
    let h = row(&d, Step::Height);
    assert_eq!((h.light, h.num.as_str(), h.line.as_str(), h.open), (Light::Green, "", "", true));
    assert!((d.seen.as_ref().unwrap().e.unwrap() - SCALE).abs() < 1e-3, "소수 둘째 자리로 적어 둔 자리에서 다시 셈한 크기");
    assert_eq!((row(&d, Step::Bright).light, row(&d, Step::Bright).num.as_str()), (Light::Green, "105"));
    assert_eq!(row(&d, Step::Glare).num, "5", "선을 읽지 못한 나사 다섯");
    assert_eq!(row(&d, Step::Test).num, "0/5");
    assert_eq!((row(&d, Step::Auto).num.as_str(), row(&d, Step::Focus).num.as_str()), ("", ""));
    let d = looked(&look_json(Some(1.06), Some(140.0), true), t);
    let h = row(&d, Step::Height);
    assert_eq!((h.light, h.line.as_str(), h.num.as_str()), (Light::Red, "카메라 내리기", ""));
    assert_eq!(overlay(&d).iter().filter(|m| matches!(m, Mark::Seg { .. })).count(), 3, "빨강: 화살표 (선 셋)");
    assert_eq!(d.seen.as_ref().unwrap().mv, Move::Lower);
    assert_eq!((row(&d, Step::Bright).light, row(&d, Step::Bright).line.as_str()), (Light::Yellow, ""));
    let (b, _) = update(d.clone(), Msg::Go(Step::Bright));
    assert_eq!(row(&b, Step::Bright).line, "어두움");
    assert_eq!(row(&b, Step::Height).line, "", "닫힌 줄");
    let d = looked(&look_json(Some(0.93), None, true), t);
    assert_eq!((row(&d, Step::Height).light, row(&d, Step::Height).line.as_str(), d.seen.as_ref().unwrap().mv), (Light::Yellow, "부품 다시 놓기", Move::None));
    let marks = overlay(&d);
    assert_eq!(marks.len(), 5, "{marks:?}");
    assert!(marks.iter().all(|m| matches!(m, Mark::Ring { tone: Tone::Light(Light::Yellow), .. })), "{marks:?}");
    let d = looked(&look_json(Some(0.90), None, true), t);
    assert_eq!((row(&d, Step::Height).light, row(&d, Step::Height).line.as_str()), (Light::Red, "카메라 올리기"));
    let d = looked(&look_json(None, None, false), t);
    let h = row(&d, Step::Height);
    assert_eq!((h.light, h.num.as_str(), h.line.as_str()), (Light::Grey, "", "알아보지 못함"));
    let (f, _) = update(d.clone(), Msg::Go(Step::Focus));
    assert_eq!(row(&f, Step::Focus).line, "알아보지 못함");
    assert!(!can_check(&f, Step::Focus) && !can_check(&f, Step::Glare));
    let (g, _) = update(d, Msg::Go(Step::Glare));
    assert_eq!((row(&g, Step::Glare).line.as_str(), row(&g, Step::Glare).num.as_str()), ("알아보지 못함", ""));
    let other = with_height(&look_json(None, None, true), "grey", "other_face", "null");
    assert_eq!(row(&looked(&other, t), Step::Height).line, "3면 놓기");
    let part = with_height(&look_json(None, None, true), "grey", "not_all", "3");
    assert_eq!(row(&looked(&part, t), Step::Height).line, "5곳 중 3곳 찾음");
    let d = looked(&look_json(None, None, true), t);
    assert_eq!((row(&d, Step::Focus).light, row(&d, Step::Glare).light), (Light::Grey, Light::Grey));
    assert!(can_check(&d, Step::Focus) && can_check(&d, Step::Glare) && !can_check(&d, Step::Height));
    let (d, a) = update(d, Msg::Check(Step::Focus, true));
    assert!(a.is_empty());
    assert_eq!((row(&d, Step::Focus).light, row(&d, Step::Glare).light), (Light::Green, Light::Grey));
    let (d, _) = update(d, Msg::Check(Step::Focus, false));
    assert_eq!(row(&d, Step::Focus).light, Light::Grey);
}

#[test]
fn doctor_model_auto_items_open_only_while_not_green() {
    let t = Instant::now();
    let d = opened(&auto_red(), t);
    assert_eq!(
        items(&d),
        vec![
            (Light::Red, "카메라", "카메라 선 다시 꽂기".to_string()),
            (Light::Green, "모델", String::new()),
            (Light::Green, "부품", String::new()),
            (Light::Yellow, "저장", "남은 용량 1.5 GB".to_string()),
            (Light::Yellow, "보드 설정", "CPU 절전 켜짐".to_string()),
        ],
        "시계는 초록이라 끼지 않는다"
    );
    assert_eq!(row(&d, Step::Auto).light, Light::Red);
    let (g, _) = update(opened(&auto_green(), t), Msg::Go(Step::Auto));
    assert!(items(&g).is_empty() && row(&g, Step::Auto).line.is_empty());
    let w = opened(&auto_json(("grey", "waiting"), ("grey", "waiting", "null"), ("green", ""), false), t);
    assert_eq!(items(&w), vec![(Light::Grey, "카메라", "카메라 기다림".to_string()), (Light::Grey, "모델", String::new()), (Light::Grey, "부품", String::new()), (Light::Grey, "저장", String::new())]);
}

#[test]
fn doctor_model_overlay_is_rings_and_segments_per_step() {
    let t = Instant::now();
    let d = looked(&look_json(None, None, true), t);
    let o = overlay(&d);
    assert_eq!(o.len(), 5);
    assert!(o.iter().all(|m| matches!(m, Mark::Ring { tone: Tone::Light(Light::Green), .. })));
    for (m, q) in o.iter().zip(SCREWS) {
        let Mark::Ring { x, y, .. } = *m else { panic!() };
        assert!((x - q[0]).abs() < 15.0 && (y - q[1]).abs() < 15.0, "{m:?} {q:?}");
    }
    let low = looked(&look_json(Some(1.06), None, true), t);
    let o = overlay(&low);
    assert_eq!(o.len(), 8);
    let segs: Vec<&Mark> = o.iter().filter(|m| matches!(m, Mark::Seg { .. })).collect();
    assert_eq!(segs.len(), 3);
    assert_eq!(&o[5..], &arrow(1024.0, 768.0, true, Tone::Light(Light::Red)));
    let Mark::Seg { a, b, .. } = *segs[0] else { panic!() };
    assert!((b.1 - a.1 - 0.25 * 768.0).abs() < 1e-9 && a.0 == b.0 && a.0 > 0.9 * 1024.0, "사진 높이의 25 %, 오른쪽 끝, 아래로");
    let [Mark::Seg { a, b, .. }, ..] = arrow(1024.0, 768.0, false, Tone::Muted) else { panic!() };
    assert!(b.1 < a.1);
    let lost = looked(&look_json(None, None, false), t);
    let o = overlay(&lost);
    assert_eq!(o.len(), 5);
    assert!(o.iter().all(|m| matches!(m, Mark::Ring { tone: Tone::Muted, .. })));
    let (f, _) = update(d.clone(), Msg::Go(Step::Focus));
    assert_eq!(overlay(&f), vec![Mark::Ring { x: SCREWS[0][0], y: SCREWS[0][1], r: SCREWS[0][2] * 1.6, width: 2.0, tone: Tone::Plain }]);
    let (g, _) = update(d.clone(), Msg::Go(Step::Glare));
    assert_eq!(overlay(&g), SCREWS.iter().map(|q| Mark::Ring { x: q[0], y: q[1], r: q[2] * 1.6, width: 3.0, tone: Tone::Note }).collect::<Vec<_>>());
    let some = look_json(None, None, true).replace(r#""unread_screws": [1, 2, 3, 4, 5]"#, r#""unread_screws": [2, 4]"#);
    let (g, _) = update(looked(&some, t), Msg::Go(Step::Glare));
    assert_eq!(overlay(&g).len(), 2);
    assert_eq!(row(&g, Step::Glare).num, "2");
    let off = look_json(None, None, true).replace(r#""unread_screws": [1, 2, 3, 4, 5]"#, r#""unread_screws": null"#);
    let (g, _) = update(looked(&off, t), Msg::Go(Step::Glare));
    assert!(overlay(&g).is_empty());
    assert_eq!((row(&g, Step::Glare).num.as_str(), sub(&g, &row(&g, Step::Glare))), ("", Sub::None));
    for step in [Step::Auto, Step::Bright, Step::Test] {
        assert!(overlay(&update(d.clone(), Msg::Go(step)).0).is_empty(), "{step:?}");
    }
}

#[test]
fn doctor_model_crop_is_a_square_inside_the_picture() {
    let v = crop_uv(206.65, 167.27, 27.41, 1024.0, 768.0).unwrap();
    let (w, h) = ((v[2] - v[0]) * 1024.0, (v[3] - v[1]) * 768.0);
    assert!((w - 164.46).abs() < 0.01 && (h - 164.46).abs() < 0.01, "{w} {h}");
    assert!(((v[0] + v[2]) / 2.0 * 1024.0 - 206.65).abs() < 0.01);
    let v = crop_uv(500.0, 400.0, 5.0, 1024.0, 768.0).unwrap();
    assert!(((v[2] - v[0]) * 1024.0 - 96.0).abs() < 0.01);
    let v = crop_uv(10.0, 760.0, 20.0, 1024.0, 768.0).unwrap();
    assert!(v[0] == 0.0 && (v[3] - 1.0).abs() < 1e-6 && ((v[2] - v[0]) * 1024.0 - 120.0).abs() < 0.01 && ((v[3] - v[1]) * 768.0 - 120.0).abs() < 0.01);
    let v = crop_uv(50.0, 40.0, 200.0, 100.0, 80.0).unwrap();
    assert!(((v[3] - v[1]) - 1.0).abs() < 1e-6 && ((v[2] - v[0]) * 100.0 - 80.0).abs() < 1e-3);
    assert_eq!(crop_uv(1.0, 1.0, 1.0, 0.0, 80.0), None);
    assert_eq!(crop_uv(f64::NAN, 1.0, 1.0, 100.0, 80.0), None);
}

#[test]
fn doctor_model_test_step_starts_once_shoots_asks_and_retakes() {
    let t = Instant::now();
    let d = testing(t);
    assert!(d.test_started && d.next == Some(1) && d.faces.len() == 5);
    let (d, _) = update(d, Msg::Go(Step::Glare));
    let (d, _) = update(d, Msg::Go(Step::Test));
    let (d, a) = tick(d, at(t, 100));
    assert!(a.iter().all(|a| a.path != TEST_START), "{:?}", paths(&a));
    assert_eq!(chips(&d).iter().map(|c| (c.face, c.light, c.asked)).collect::<Vec<_>>(), [(1, Light::Grey, true), (2, Light::Grey, false), (3, Light::Grey, false), (4, Light::Grey, false), (5, Light::Grey, false)]);
    let (d, a) = update(d, Msg::Shoot);
    assert_eq!(a.iter().map(|a| (a.path.as_str(), dumps(&a.body))).collect::<Vec<_>>(), [(TEST, r#"{"face": 1}"#.to_string())]);
    assert!(!shot(&d).enabled);
    let (d, a) = update(d, Msg::Shoot);
    assert!(a.is_empty());
    let (d, a) = update(d, Msg::Held);
    assert!(a.is_empty());
    let d = re(d, TEST, &test_json(1, ("green", "", "0.0"), ["green", "", "", "", ""], false), at(t, 2000));
    assert_eq!((d.next, d.failed, row(&d, Step::Test).num.as_str(), row(&d, Step::Test).light), (Some(2), None, "1/5", Light::Grey));
    let (d, _) = update(d, Msg::Shoot);
    let d = re(d, TEST, r#"{"ok": true, "ask": {"face": 2}}"#, at(t, 4000));
    assert_eq!(shot(&d), Shot { ask: Some(2), enabled: true });
    assert!(chips(&d)[1].asked);
    let (h, a) = update(d.clone(), Msg::Held);
    assert!(a.is_empty() && h == d, "물은 사진을 들고 있는 동안에는 풀지 않는다");
    let (h, a) = update(d.clone(), Msg::Shoot);
    assert!(a.is_empty() && h == d, "묻는 동안에는 사진 찍기가 없다");
    let (r, a) = update(d.clone(), Msg::Retake);
    assert_eq!(a.iter().map(|a| (a.path.as_str(), dumps(&a.body))).collect::<Vec<_>>(), [(DROP, "{}".to_string()), (TEST, r#"{"face": 2}"#.to_string())]);
    assert!(r.ask.is_none() && r.shot_out);
    let (d, a) = update(d, Msg::Pick);
    assert_eq!(a.iter().map(|a| (a.path.as_str(), dumps(&a.body))).collect::<Vec<_>>(), [(PICK, r#"{"face": 2}"#.to_string())]);
    let picked = test_json(2, ("green", "", "0.0"), ["green", "green", "", "", ""], false).replace(r#"{"face": 2, "light": "green", "reason": "", "notes": []}"#, r#"{"face": 2, "light": "green", "reason": "", "notes": ["picked"]}"#);
    let d = re(d, PICK, &picked, at(t, 6000));
    assert_eq!((d.ask, d.next), (None, Some(3)));
    assert!(chips(&d)[1].note && !chips(&d)[0].note, "고른 면에는 알림 점");
    let (d, _) = update(d, Msg::Shoot);
    let d = re(d, TEST, &test_json(3, ("red", "other_face", "5"), ["green", "green", "red", "", ""], false), at(t, 8000));
    let r = row(&d, Step::Test);
    assert_eq!((r.light, r.line.as_str(), r.num.as_str(), d.next, d.failed), (Light::Red, "다른 면", "2/5", Some(3), Some(3)));
    let (d, _) = update(d, Msg::Shoot);
    let d = re(d, TEST, &test_json(3, ("red", "not_all", "3"), ["green", "green", "red", "", ""], false), at(t, 9000));
    assert_eq!(row(&d, Step::Test).line, "5곳 중 3곳 찾음");
    let (d, _) = update(d, Msg::Shoot);
    let d = re(d, TEST, r#"{"error": "카메라 프레임이 없습니다"}"#, at(t, 10_000));
    assert_eq!((row(&d, Step::Test).line.as_str(), d.shot_out, d.next), ("카메라 프레임이 없습니다", false, Some(3)));
    let (d, a) = tick(d, at(t, 10_500));
    assert!(a.iter().all(|a| a.path != TEST));
    let (d, a) = update(d, Msg::Shoot);
    assert_eq!(paths(&a), [TEST]);
    assert!(d.test_err.is_empty());
    let d = re(d, TEST, &test_json(3, ("green", "", "0.0"), ["green", "green", "green", "", ""], false), at(t, 11_000));
    assert_eq!((row(&d, Step::Test).line.as_str(), d.failed), ("", None));
    let (d, _) = update(d, Msg::Shoot);
    let d = re(d, TEST, &test_json(4, ("green", "", "0.0"), ["green", "green", "green", "green", ""], false), at(t, 12_000));
    assert!(!bottom(&d).enabled);
    let (d, _) = update(d, Msg::Shoot);
    let blocked = re(d.clone(), TEST, &test_json(5, ("green", "", "0.0"), ["green"; 5], false), at(t, 13_000));
    assert_eq!((row(&blocked, Step::Test).light, bottom(&blocked).enabled), (Light::Green, false), "면이 다 초록이어도 카메라나 저장이 초록이 아니면 끝낼 수 없다");
    let d = re(d, TEST, &test_json(5, ("green", "", "0.0"), ["green"; 5], true), at(t, 13_000));
    assert_eq!((row(&d, Step::Test).light, row(&d, Step::Test).num.as_str(), d.next, bottom(&d)), (Light::Green, "5/5", None, Bottom { text: FINISH_TEXT, enabled: true, finish: true, on: true }));
    assert!(!shot(&d).enabled, "찍을 면이 없다");
    let d = re(d, AUTO, &auto_red(), at(t, 14_000));
    assert!(!bottom(&d).enabled);
}

#[test]
fn doctor_model_test_start_refused_is_retried_by_the_button() {
    let t = Instant::now();
    let (d, _) = update(opened(&auto_green(), t), Msg::Go(Step::Test));
    let (d, a) = tick(d, at(t, 50));
    assert_eq!(paths(&a), [TEST_START]);
    let d = re(d, TEST_START, r#"{"error": "검사 중입니다..."}"#, at(t, 60));
    assert!(!d.test_started);
    assert_eq!(row(&d, Step::Test).line, "검사 중입니다...");
    let (d, a) = tick(d, at(t, 200));
    assert!(a.is_empty(), "스스로 다시 보내지 않는다");
    assert!(shot(&d).enabled);
    let (d, a) = update(d, Msg::Shoot);
    assert!(a.is_empty() && d.test_err.is_empty());
    let (_, a) = tick(d, at(t, 300));
    assert_eq!(paths(&a), [TEST_START]);
}

#[test]
fn doctor_model_fit_follows_the_tuning_requests() {
    let t = Instant::now();
    let (d, _) = update(looked(&look_json(None, Some(140.0), true).replace(r#""undo": false"#, r#""undo": true"#), t), Msg::Go(Step::Bright));
    assert_eq!(fit(&d), Some(Fit { button: true, start: true, enabled: true, bar: None, undo: true }));
    let (g, _) = update(looked(&look_json(None, None, true), t), Msg::Go(Step::Bright));
    assert_eq!(fit(&g), None);
    let (d, a) = update(d, Msg::Fit);
    assert_eq!(a, vec![Action::bare(EASY_START)]);
    assert_eq!((d.run, fit(&d).map(|f| (f.start, f.enabled, f.bar, f.undo))), (Run::Starting, Some((false, false, Some(0.0), false))));
    let (d, a) = tick(d, at(t, 5000));
    assert_eq!(paths(&a), [AUTO], "시작의 답 전에는 상태도 보기도 묻지 않는다");
    let d = re(d, EASY_START, r#"{"ok": true}"#, at(t, 5100));
    assert_eq!(d.run, Run::Running);
    let (d, a) = tick(d, at(t, 5110));
    assert_eq!(paths(&a), [EASY_STATE]);
    let d = re(d, EASY_STATE, STATE_RUN, at(t, 5200));
    assert_eq!(fit(&d), Some(Fit { button: true, start: false, enabled: true, bar: Some(0.5), undo: false }));
    assert!(overlay(&update(d.clone(), Msg::Go(Step::Height)).0).is_empty(), "도는 동안에는 앞 화면의 원을 그리지 않는다");
    let (d, a) = tick(d, at(t, 5300));
    assert!(a.is_empty(), "250 ms 마다");
    let (d, a) = tick(d, at(t, 5450));
    assert_eq!(paths(&a), [EASY_STATE]);
    assert_eq!(wake(&d, at(t, 5450)), Some(POLL_EVERY));
    let (d, a) = update(d, Msg::Stop);
    assert_eq!(a, vec![Action::bare(EASY_STOP)]);
    assert_eq!(d.run, Run::Stopping);
    let d = re(d, EASY_STOP, r#"{"error": "늦었습니다"}"#, at(t, 5500));
    assert_eq!(d.run, Run::Running);
    let d = re(d, EASY_STATE, STATE_END, at(t, 5600));
    assert_eq!((d.run, d.seen.is_none(), d.undo, d.fit_err.as_str()), (Run::Idle, true, true, ""));
    let (d, a) = tick(d, at(t, 5610));
    assert_eq!(paths(&a), [LOOK]);
    let d = re(d, LOOK, &look_json(None, Some(140.0), true).replace(r#""undo": false"#, r#""undo": true"#), at(t, 6000));
    let (d, a) = update(d, Msg::Undo);
    assert_eq!(a, vec![Action::bare(EASY_UNDO)]);
    assert!(d.undo_out && !fit(&d).unwrap().undo && !fit(&d).unwrap().enabled);
    let (d, a) = update(d, Msg::Undo);
    assert!(a.is_empty());
    let d = re(d, EASY_UNDO, r#"{"ok": true, "undo": false}"#, at(t, 6100));
    assert!(!d.undo && !d.undo_out && d.seen.is_none() && d.look_at.is_none());
    let (d, _) = update(looked(&look_json(None, Some(140.0), true), t), Msg::Go(Step::Bright));
    let (d, _) = update(d, Msg::Fit);
    let d = re(d, EASY_START, r#"{"error": "Basler 카메라에서만 됩니다"}"#, at(t, 200));
    assert_eq!((d.run, row(&d, Step::Bright).line.as_str()), (Run::Idle, "Basler 카메라에서만 됩니다"));
    let (d, _) = update(d, Msg::Fit);
    assert!(d.fit_err.is_empty());
    let d = re(d, EASY_START, r#"{"ok": true}"#, at(t, 300));
    let failed = re(d.clone(), EASY_STATE, r#"{"ok": true, "running": false, "outcome": "failed", "error": "카메라가 끊겼습니다", "undo": false}"#, at(t, 400));
    assert_eq!((failed.run, failed.fit_err.as_str()), (Run::Idle, "카메라가 끊겼습니다"));
    let mut d = d;
    for i in 0..POLL_FAILS {
        assert_eq!(d.run, Run::Running);
        d = re(d, EASY_STATE, r#"{"error": "요청 실패 (500)"}"#, at(t, 400 + i as u64));
    }
    assert_eq!((d.run, d.fit_err.as_str()), (Run::Idle, "요청 실패 (500)"));
    let d = testing(t);
    let (d, _) = update(d, Msg::Shoot);
    let (d, a) = update(d, Msg::Fit);
    assert!(a.is_empty() && d.run == Run::Idle);
}

#[test]
fn doctor_model_undo_stays_after_a_fit_turned_brightness_green() {
    let t = Instant::now();
    let dark = look_json(None, Some(140.0), true);
    let green_undo = look_json(None, None, true).replace(r#""undo": false"#, r#""undo": true"#);
    let (g, _) = update(looked(&green_undo, t), Msg::Go(Step::Bright));
    assert!(g.undo && !g.fitted);
    assert_eq!(fit(&g), None);
    let (d, _) = update(looked(&dark, t), Msg::Go(Step::Bright));
    let (d, _) = update(d, Msg::Fit);
    let d = re(d, EASY_START, r#"{"ok": true}"#, at(t, 100));
    assert!(!d.fitted, "끝나기 전에는 아직 바꾼 것이 없다");
    let d = re(d, EASY_STATE, STATE_END, at(t, 200));
    assert!(d.fitted && d.undo && d.run == Run::Idle);
    let d = re(d, LOOK, &green_undo, at(t, 300));
    let r = row(&d, Step::Bright);
    assert_eq!((r.light, r.line.as_str()), (Light::Green, ""));
    assert_eq!(fit(&d), Some(Fit { button: false, start: true, enabled: true, bar: None, undo: true }));
    let (d, _) = update(d, Msg::Go(Step::Glare));
    let (d, _) = update(d, Msg::Go(Step::Bright));
    assert_eq!(fit(&d).map(|f| (f.button, f.undo)), Some((false, true)));
    let w = re(d.clone(), AUTO, &auto_wait(), at(t, 400));
    assert_eq!(fit(&w).map(|f| (f.button, f.undo)), Some((false, false)));
    let (d, a) = update(d, Msg::Undo);
    assert_eq!(a, vec![Action::bare(EASY_UNDO)]);
    let d = re(d, EASY_UNDO, r#"{"error": "검사 중입니다"}"#, at(t, 500));
    assert_eq!((row(&d, Step::Bright).light, row(&d, Step::Bright).line.as_str()), (Light::Green, "검사 중입니다"));
    let (d, a) = update(d, Msg::Undo);
    assert_eq!(a, vec![Action::bare(EASY_UNDO)]);
    assert_eq!(row(&d, Step::Bright).line, "");
    let d = re(d, EASY_UNDO, r#"{"ok": true, "undo": true}"#, at(t, 600));
    assert!(d.seen.is_none() && d.look_at.is_none());
    assert_eq!(fit(&d).map(|f| (f.button, f.undo)), Some((false, true)), "보기 전");
    let d = re(d, LOOK, &dark.replace(r#""undo": false"#, r#""undo": true"#), at(t, 700));
    assert_eq!(fit(&d), Some(Fit { button: true, start: true, enabled: true, bar: None, undo: true }));
    let (k, _) = update(looked(&dark, t), Msg::Go(Step::Bright));
    let (k, _) = update(k, Msg::Fit);
    let k = re(k, EASY_START, r#"{"ok": true}"#, at(t, 100));
    let k = re(k, EASY_STATE, r#"{"ok": true, "running": false, "phase": "done", "outcome": "kept", "error": "", "saved": false, "undo": true}"#, at(t, 200));
    let k = re(k, LOOK, &green_undo, at(t, 300));
    assert!(!k.fitted && k.undo);
    assert_eq!(fit(&k), None);
    let (c, _) = update(d, Msg::Close);
    assert!(!c.fitted);
}

#[test]
fn doctor_model_look_replies_during_a_fit_are_dropped() {
    let t = Instant::now();
    let d = looked(&look_json(None, Some(140.0), true), t);
    let (d, a) = tick(d, at(t, 3100));
    assert!(paths(&a).contains(&LOOK));
    let (d, _) = update(d, Msg::Fit);
    let seen = d.seen.clone();
    let d = re(d, LOOK, &look_json(None, None, false), at(t, 3500));
    assert!(d.seen == seen && !d.look_out, "자동 튜닝이 바꾸는 중의 화면은 받지 않는다");
}

#[test]
fn doctor_model_finish_sends_the_ticks_and_a_refusal_stays_on_the_screen() {
    let t = Instant::now();
    let d = testing(t);
    let (d, a) = update(d, Msg::Finish);
    assert!(a.is_empty());
    let (d, _) = update(d, Msg::Check(Step::Focus, true));
    let d = re(d, AUTO, &auto_json(("green", ""), ("green", "", "21.4"), ("green", ""), true), at(t, 1000));
    let (d, a) = update(d, Msg::Finish);
    assert_eq!(a.iter().map(|a| (a.path.as_str(), dumps(&a.body))).collect::<Vec<_>>(), [(FINISH, r#"{"focus": true, "glare": false}"#.to_string())]);
    assert!(!bottom(&d).enabled, "답을 기다리는 동안");
    let (d, a) = update(d, Msg::Finish);
    assert!(a.is_empty());
    let d = re(d, FINISH, r#"{"error": "끝낼 수 없습니다"}"#, at(t, 1100));
    assert_eq!((d.err.as_str(), d.welcome.is_none(), d.open, bottom(&d).enabled), ("끝낼 수 없습니다", true, true, true));
    let (d, a) = update(d, Msg::Finish);
    assert_eq!(paths(&a), [FINISH]);
    assert!(d.err.is_empty());
    let d = re(d, FINISH, WELCOME_JSON, at(t, 1200));
    let w = d.welcome.clone().unwrap();
    assert_eq!((w.name.as_str(), w.date.as_str(), w.faces.len()), ("Part 01", "2024-10-23", 5));
    assert_eq!(w.steps, vec![(Step::Auto, Light::Green), (Step::Height, Light::Green), (Step::Focus, Light::Green), (Step::Bright, Light::Yellow), (Step::Glare, Light::Green), (Step::Test, Light::Green)]);
    assert_eq!(w.faces[2], (3, Light::Green, PHOTO.to_string()));
    let (d, a) = tick(d, at(t, 60_000));
    assert!(a.is_empty());
    assert_eq!(wake(&d, at(t, 60_000)), None);
    let (d, a) = update(d, Msg::Next);
    assert!(a.is_empty() && d.cur() == Step::Test);
    let (d, a) = update(d, Msg::Start);
    assert_eq!(a, vec![Action::bare(CLOSE)]);
    assert_eq!(d, Doc::default());
}

#[test]
fn doctor_model_close_always_closes_and_stops_a_running_fit() {
    let t = Instant::now();
    for d in [opened(&auto_red(), t), testing(t), looked(&look_json(None, None, true), t), re(opened(&auto_green(), t), AUTO, &auto_wait(), at(t, 1000))] {
        let (c, a) = update(d, Msg::Close);
        assert_eq!(a, vec![Action::bare(CLOSE)]);
        assert_eq!(c, Doc::default());
    }
    let (d, _) = update(testing(t), Msg::Shoot);
    let (c, a) = update(d, Msg::Close);
    assert!(!c.open && paths(&a) == [CLOSE]);
    let (d, _) = update(looked(&look_json(None, Some(140.0), true), t), Msg::Fit);
    let (c, a) = update(d, Msg::Close);
    assert!(!c.open);
    assert_eq!(paths(&a), [EASY_STOP, CLOSE]);
    let c = re(c, TEST, &test_json(1, ("green", "", "0.0"), ["green", "", "", "", ""], false), at(t, 5000));
    assert_eq!(c, Doc::default());
}

#[test]
fn doctor_model_held_result_is_released_at_most_once_a_second() {
    let t = Instant::now();
    let (d, _) = tick(opened(&auto_red(), t), at(t, 10));
    let (d, a) = update(d, Msg::Held);
    assert_eq!(a, vec![Action::bare(EASY_RELEASE)]);
    let (d, _) = tick(d, at(t, 500));
    let (d, a) = update(d, Msg::Held);
    assert!(a.is_empty());
    let (d, _) = tick(d, at(t, 1010));
    let (_, a) = update(d, Msg::Held);
    assert_eq!(paths(&a), [EASY_RELEASE]);
}

#[test]
fn doctor_model_bare_ok_replies_do_not_panic() {
    let t = Instant::now();
    let ok = r#"{"ok": true}"#;
    let (mut d, _) = update(Doc::default(), Msg::Open { mode: Mode::On, now: t });
    for (i, path) in [OPEN, AUTO, LOOK, TEST_START, TEST, PICK, DROP, FINISH, CLOSE, EASY_START, EASY_STATE, EASY_STOP, EASY_UNDO, EASY_RELEASE, "/api/doctor/none"].iter().enumerate() {
        for step in STEPS {
            let (g, _) = update(d.clone(), Msg::Go(step));
            let g = re(g, path, ok, at(t, i as u64 * 10));
            let _ = (rows(&g), items(&g), overlay(&g), chips(&g), shot(&g), fit(&g), bottom(&g), wake(&g, t));
        }
        d = re(d, path, ok, at(t, i as u64 * 10));
        for msg in [Msg::Tick { now: at(t, 9000) }, Msg::Held, Msg::Next, Msg::Shoot, Msg::Pick, Msg::Retake, Msg::Fit, Msg::Stop, Msg::Undo, Msg::Finish, Msg::Check(Step::Auto, true)] {
            d = update(d, msg).0;
        }
    }
    assert!(d.open);
    let d = Doc { welcome: None, ..d };
    let d = re(d, FINISH, ok, t);
    let w = d.welcome.unwrap();
    assert_eq!(w.steps.len(), 6);
    let odd = r#"{"ok": true, "w": "x", "h": null, "face": -3, "sure": 1, "screws": [1, "a", {"n": -1}], "targets": [[1, 2], "x", [1, 2, 3]], "height": 5, "bright": [], "unread_screws": {"a": 1}, "focus": [1]}"#;
    let s = seen_of(&loads(odd).unwrap());
    assert_eq!((s.w, s.face, s.sure, s.screws.len(), s.targets.len(), s.focus.is_none(), s.height.light), (0.0, None, false, 3, 1, true, Light::Grey));
}

#[test]
fn doctor_model_texts_are_the_fixed_names() {
    assert_eq!(TITLE, "설치 점검");
    assert_eq!(STEPS.map(|s| s.name()), ["자동 점검", "높이", "초점", "밝기", "빛 반사", "시험 검사"]);
    assert_eq!((WELCOME_TEXT, START_TEXT), ("점검이 끝났습니다", "검사 시작"));
    assert_eq!((face_text(3), pick_text(2)), ("3면".to_string(), "2면 맞음".to_string()));
    assert_eq!(SHOOT_TEXT, crate::gui::inspect::view::CAPTURE_TEXT, "검사 탭의 버튼과 같은 이름");
    assert!(OPEN.starts_with(PREFIX) && CLOSE.starts_with(PREFIX));
}

#[test]
fn doctor_model_next_is_white_only_on_a_green_step_and_finish_when_it_can_be_pressed() {
    let t = Instant::now();
    let red = bottom(&opened(&auto_red(), t));
    assert_eq!((red.enabled, red.on, red.finish), (true, false, false));
    let green = looked(&look_json(None, None, true), t);
    assert_eq!((green.cur(), bottom(&green).on), (Step::Height, true));
    assert!(!bottom(&looked(&look_json(Some(1.06), None, true), t)).on);
    let (focus, _) = update(green.clone(), Msg::Go(Step::Focus));
    assert!(!bottom(&focus).on);
    let (focus, _) = update(focus, Msg::Check(Step::Focus, true));
    assert!(bottom(&focus).on);
    let wait = re(green.clone(), AUTO, &auto_wait(), at(t, 1200));
    assert_eq!((bottom(&wait).enabled, bottom(&wait).on), (true, false));
    let (run, _) = update(green.clone(), Msg::Fit);
    assert_eq!((run.run, bottom(&run).enabled, bottom(&run).on), (Run::Starting, true, false));
    let test = testing(t);
    assert_eq!((bottom(&test).finish, bottom(&test).enabled, bottom(&test).on), (true, false, false));
    let mut done = test.clone();
    done.can_finish = true;
    assert_eq!((bottom(&done).enabled, bottom(&done).on), (true, true));
    done.shot_out = true;
    assert_eq!((bottom(&done).enabled, bottom(&done).on), (false, false));
}

#[test]
fn doctor_model_progress_counts_the_green_steps_of_six() {
    let t = Instant::now();
    let greens = |d: &Doc| rows(d).iter().filter(|r| r.light == Light::Green).count();
    let red = opened(&auto_red(), t);
    for step in STEPS {
        let (d, _) = update(red.clone(), Msg::Go(step));
        assert_eq!(progress(&d), (0, 6), "{step:?}");
    }
    let d = looked(&look_json(None, None, true), t);
    assert_eq!((progress(&d), greens(&d)), ((3, 6), 3));
    let (last, _) = update(d.clone(), Msg::Go(Step::Test));
    assert_eq!((last.cur(), progress(&last)), (Step::Test, (3, 6)));
    let (d, _) = update(d, Msg::Check(Step::Focus, true));
    assert_eq!(progress(&d), (4, 6));
    let (d, _) = update(d, Msg::Check(Step::Glare, true));
    assert_eq!((progress(&d), greens(&d)), ((5, 6), 5));
    let (back, _) = update(d.clone(), Msg::Check(Step::Focus, false));
    assert_eq!(progress(&back), (4, 6));
    let off = looked(&look_json(Some(1.06), Some(140.0), true), t);
    assert_eq!((progress(&off), greens(&off)), ((1, 6), 1));
    let wait = re(d.clone(), AUTO, &auto_wait(), at(t, 1200));
    assert_eq!((wait.waiting, progress(&wait), greens(&wait)), (true, (0, 6), 0));
    assert_eq!(progress(&Doc::default()), (0, 6));
    assert_eq!((count_text(0, 6), count_text(2, 6), count_text(6, 6)), ("0 / 6".to_string(), "2 / 6".to_string(), "6 / 6".to_string()));
}

#[test]
fn doctor_model_sub_line_is_a_number_or_small_lights() {
    let t = Instant::now();
    let sub_of = |d: &Doc, step: Step| sub(d, &row(d, step));
    let red = opened(&auto_red(), t);
    assert_eq!(sub_of(&red, Step::Auto), Sub::Dots(vec![Light::Red, Light::Green, Light::Green, Light::Yellow, Light::Yellow]));
    let d = looked(&look_json(None, None, true), t);
    assert_eq!((sub_of(&d, Step::Auto), sub_of(&d, Step::Height), sub_of(&d, Step::Focus)), (Sub::None, Sub::None, Sub::None));
    assert_eq!((sub_of(&d, Step::Bright), sub_of(&d, Step::Glare)), (Sub::Num("105".into()), Sub::Num("5".into())));
    assert_eq!(sub_of(&d, Step::Test), Sub::Dots(vec![Light::Grey; 5]));
    let shot = re(testing(t), TEST, &test_json(1, ("green", "", "0.0"), ["green", "", "", "", ""], false), at(t, 500));
    assert_eq!(sub_of(&shot, Step::Test), Sub::Dots(vec![Light::Green, Light::Grey, Light::Grey, Light::Grey, Light::Grey]));
    let w = re(shot, AUTO, &auto_wait(), at(t, 1200));
    assert_eq!((sub_of(&w, Step::Bright), sub_of(&w, Step::Glare)), (Sub::None, Sub::None));
    assert_eq!(sub_of(&w, Step::Test), Sub::Dots(vec![Light::Grey; 5]));
    assert!(matches!(sub_of(&w, Step::Auto), Sub::Dots(v) if !v.is_empty() && v.iter().all(|l| *l == Light::Grey)));
    assert_eq!(sub_of(&Doc { open: true, ..Doc::default() }, Step::Test), Sub::None);
}
