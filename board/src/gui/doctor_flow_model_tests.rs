//! 순서 안내 점검 창의 규칙을 보는 시험. 흉내 낸 답과 시각을 넣는다.

use super::*;
use crate::store::loads;

fn sample(name: &str) -> Py {
    let p = format!("{}/tests/data/gui_flow/{name}.json", env!("CARGO_MANIFEST_DIR"));
    loads(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))).unwrap()
}

fn js(s: &str) -> Py {
    loads(s).unwrap()
}

const OPENED: &str = r#"{"ok": true, "product": {"code": "PART-01", "name": "Part 01", "faces": 5}, "date": "2024-10-25", "flow": true}"#;

fn look(state: &str, k: u64) -> Py {
    js(&format!(
        r#"{{"ok": true, "k": {k}, "w": 1024, "h": 768, "height": {{"light": "green"}}, "place": {{"state": "{state}", "dx": 200.0, "dy": 90.0,
        "goal": [[60,40],[900,40],[900,640],[60,640]], "live": [[100,80],[940,80],[940,680],[100,680]], "zoom": {{"x": 206.7, "y": 167.3, "r": 27.4}}}}}}"#
    ))
}

fn focus(k: u64, clean: f64) -> Py {
    js(&format!(r#"{{"ok": true, "k": {k}, "score": {}, "noise": 20.0, "clean": {clean}, "brightness": 100.0}}"#, clean + 20.0))
}

fn state(phase: &str, done: usize, total: usize) -> Py {
    js(&format!(r#"{{"ok": true, "running": true, "phase": "{phase}", "done": {done}, "total": {total}, "outcome": null, "error": ""}}"#))
}

fn ended(outcome: &str) -> Py {
    js(&format!(r#"{{"ok": true, "running": false, "phase": "done", "done": 12, "total": 12, "outcome": "{outcome}", "error": "", "saved": true, "before": {{"brightness": 72.0}}, "candidates": [{{"brightness": 103.0}}], "chosen": 0}}"#))
}

const IDLE: &str = r#"{"ok": true, "running": false, "phase": "idle", "outcome": null, "error": ""}"#;
const LOST_ROWS: &str = r#"{"ok": true, "rows": [{"light": "red", "reason": "absent"}, {"light": "green"}, {"light": "green"}, {"light": "green"}]}"#;

struct Run2 {
    f: Flow,
    t0: Instant,
    t: Instant,
    out: Vec<Action>,
    b: Option<f64>,
    fps: f64,
}

impl Run2 {
    fn new() -> Run2 {
        let t = Instant::now();
        let mut r = Run2 { f: Flow::default(), t0: t, t, out: vec![], b: Some(104.0), fps: 30.0 };
        r.msg(Msg::Open { now: t });
        r
    }

    fn at(step: FlowStep) -> Run2 {
        let mut r = Run2::new();
        r.reply(OPEN, js(OPENED));
        r.f.rows = vec![Row { light: Light::Green, ..Row::default() }; 4];
        r.f.shown = 4;
        for s in flow::FLOW.iter().take(step.index()) {
            r.f.marks[s.index()] = Mark::Done;
        }
        let t = r.t;
        enter(&mut r.f, t, false);
        r.out.clear();
        r.f.auto_at = Some(t);
        r
    }

    fn msg(&mut self, m: Msg) {
        let (f, acts) = update(std::mem::take(&mut self.f), m);
        self.f = f;
        self.out.extend(acts);
    }

    fn step(&mut self, ms: u64) {
        self.t += Duration::from_millis(ms);
        let cam = Cam { brightness: self.b, fps: Some(self.fps) };
        self.msg(Msg::Tick { now: self.t, cam });
    }

    fn wait(&mut self, ms: u64) {
        for _ in 0..ms.div_ceil(50) {
            self.step(50);
        }
    }

    fn count(&self, path: &str) -> usize {
        self.out.iter().filter(|a| a.path == path).count()
    }

    fn take(&mut self, path: &str) -> Action {
        let i = self.out.iter().position(|a| a.path == path).unwrap_or_else(|| panic!("{path} 를 보내지 않았다: {:?}", self.out.iter().map(|a| &a.path).collect::<Vec<_>>()));
        self.out.remove(i)
    }

    fn answer(&mut self, a: Action, body: Py) {
        self.msg(Msg::Reply { path: a.path, sent: a.body, body, now: self.t });
    }

    fn reply(&mut self, path: &str, body: Py) {
        let a = self.take(path);
        self.answer(a, body);
    }

    fn serve(&mut self, ms: u64, host: &mut dyn FnMut(&str, u64) -> Option<Py>) {
        for _ in 0..ms.div_ceil(50) {
            self.step(50);
            let t = self.t.duration_since(self.t0).as_millis() as u64;
            for a in std::mem::take(&mut self.out) {
                match host(&a.path, t) {
                    Some(body) => self.answer(a, body),
                    None => self.out.push(a),
                }
            }
        }
    }

    fn mark(&self, s: FlowStep) -> Mark {
        self.f.marks[s.index()]
    }

    fn main(&self) -> String {
        say(&self.f, self.t).main
    }
}

fn good(path: &str, t: u64) -> Option<Py> {
    Some(match path {
        AUTO => sample("auto_pass"),
        EASY_STATE => js(IDLE),
        "/api/doctor/flow/light" => sample("light_day"),
        "/api/doctor/flow/look" => look("in", t),
        "/api/doctor/flow/aperture" => sample("aperture_ok"),
        "/api/doctor/flow/glare" => js(r#"{"ok": true, "sure": true, "reach": false, "areas": []}"#),
        "/api/doctor/flow/finish" => sample("finish"),
        _ => js(r#"{"ok": true}"#),
    })
}

#[test]
fn flow_runs_through_by_itself_with_one_press() {
    let mut r = Run2::new();
    r.reply(OPEN, js(OPENED));
    let (mut ticked, mut fits, mut polls, mut pressed) = (vec![], 0, 0, 0);
    let mut ring: Option<u64> = None;
    for _ in 0..1200 {
        let f0 = &r.f;
        let hold = f0.hold.map(|(s, _)| s);
        if let Some(s) = hold
            && ticked.last() != Some(&s)
        {
            ticked.push(s);
        }
        if let Some(b) = buttons(f0).main.filter(|b| b.enabled && b.msg == Msg::Confirm) {
            assert_eq!(b.text, "4 에 맞췄습니다");
            pressed += 1;
            r.msg(b.msg);
        }
        r.serve(50, &mut |p, t| match p {
            "/api/doctor/flow/focus" => {
                let q = (t - *ring.get_or_insert(t)) as f64 / 1000.0;
                let v = match q {
                    q if q < 4.0 => 20.0 + 45.0 * q,
                    q if q < 6.0 => 200.0 - 50.0 * (q - 4.0),
                    q if q < 8.0 => 100.0 + 50.0 * (q - 6.0),
                    _ => 200.0,
                };
                Some(focus(t, v))
            }
            "/api/doctor/flow/fit" => {
                fits += 1;
                Some(js(r#"{"ok": true, "total": 12, "temporary": true}"#))
            }
            EASY_STATE if fits > 0 => {
                polls += 1;
                Some(if polls < 12 { state(if polls < 4 { "check_before" } else if polls < 9 { "fit" } else { "check" }, polls, 12) } else { ended("changed") })
            }
            _ => good(p, t),
        });
        if r.f.phase == Phase::End {
            break;
        }
    }
    assert_eq!(r.f.phase, Phase::End, "{:?}", r.f);
    assert_eq!(ticked, flow::FLOW, "단계마다 체크가 보인다");
    assert_eq!((fits, pressed), (1, 1));
    assert_eq!(r.f.tuned, Some((Some(103.0), true)));
    assert_eq!(say(&r.f, r.t).main, WELCOME_TEXT);
    assert!(matches!(say(&r.f, r.t).kind, Kind::Done(_)));
    let end = lines(&r.f, r.t);
    assert!(end.iter().all(|l| l.dot == Dot::Done));
    assert_eq!(end[1].right, Right::Text("틀 안".into()));
    assert_eq!(end[2].right, Right::Text("4".into()));
    assert_eq!(end[4].right, Right::Bright { v: 103.0, saved: true });
    let start = buttons(&r.f).main.unwrap();
    assert!(matches!(start.msg, Msg::Close { .. }) && start.text == "완료");
}

#[test]
fn flow_tick_one_second() {
    let mut r = Run2::at(FlowStep::Place);
    let mut host = |p: &str, t: u64| good(p, t);
    let mut n = 0;
    while r.f.hold.is_none() {
        r.serve(50, &mut host);
        n += 1;
        assert!(n < 100, "부품이 틀 안에 있으면 체크된다");
    }
    assert!(n * 50 >= PLACE_HOLD.as_millis() as usize, "손을 떼는 동안 1.5 초는 본다");
    assert_eq!(lines(&r.f, r.t)[1].right, Right::Text(TICKED.into()));
    assert_eq!(say(&r.f, r.t).main, "부품 놓기 완료");
    assert_eq!(say(&r.f, r.t).post, "다음은 조리개입니다");
    let from = r.t;
    while r.f.hold.is_some() {
        assert_eq!(r.f.cur(), Some(FlowStep::Place));
        r.step(10);
    }
    assert_eq!(r.t - from, TICK_HOLD);
    assert_eq!(r.f.cur(), Some(FlowStep::Aperture));
}

#[test]
fn flow_buttons_dead_in_hold() {
    for s in flow::FLOW {
        let mut r = Run2::at(s);
        let t = r.t;
        done(&mut r.f, s, t);
        r.step(10);
        assert_eq!(buttons(&r.f), Buttons::default(), "{s:?}");
        let before = r.f.marks;
        for m in [Msg::Confirm, Msg::Skip, Msg::Again, Msg::Seen] {
            r.msg(m);
        }
        assert_eq!((r.f.marks, r.f.hold.is_some()), (before, true), "{s:?}: 체크를 보이는 동안 누른 것은 아무 일도 없다");
        if s != FlowStep::Focus {
            let epoch = r.f.epoch;
            let sent = crate::pydict![("seq", Py::from(epoch as i64)), ("open", Py::from(r.f.open_no as i64))];
            r.msg(Msg::Reply { path: Route::Look.path().into(), sent: Py::from(sent), body: look("none", 99), now: t });
            assert_eq!(r.f.marks, before);
        }
        r.msg(Msg::Close { now: t });
        assert!(!r.f.open);
    }
    let mut r = Run2::at(FlowStep::Aperture);
    r.step(10);
    r.msg(Msg::Skip);
    assert_eq!(r.mark(FlowStep::Aperture), Mark::Skipped);
}

#[test]
fn flow_stale_seq_dropped() {
    let mut r = Run2::at(FlowStep::Place);
    r.step(50);
    r.reply(Route::Light.path(), sample("light_day"));
    r.wait(100);
    let old = r.take(Route::Look.path());
    r.msg(Msg::Skip);
    assert_eq!(r.f.cur(), Some(FlowStep::Aperture));
    let again = old.clone();
    r.answer(old, look("in", 1));
    assert!(r.f.look.is_none(), "앞 단계의 답은 버린다");
    assert_eq!(r.f.step_out, None, "그래도 보냄 표시는 지워진다: 다음 요청이 막히지 않는다");
    r.step(50);
    assert_eq!(r.count(Route::Light.path()), 1);
    let mut q = Run2::at(FlowStep::Place);
    q.step(50);
    q.reply(Route::Light.path(), sample("light_day"));
    q.wait(100);
    q.reply(&again.path, look("in", 1));
    assert_eq!(q.f.look.as_ref().unwrap().placed, Placed::In);
}

#[test]
fn flow_reply_of_previous_open_dropped() {
    let mut r = Run2::new();
    let first = r.take(OPEN);
    r.msg(Msg::Close { now: r.t });
    r.msg(Msg::Open { now: r.t });
    let second = r.take(OPEN);
    r.answer(first, js(OPENED));
    assert!(!r.f.ready, "닫기 앞의 여는 답으로는 열리지 않는다");
    r.answer(second, js(OPENED));
    assert!(r.f.ready);
    r.step(50);
    let auto = r.take(AUTO);
    r.msg(Msg::Close { now: r.t });
    r.msg(Msg::Open { now: r.t });
    r.answer(auto, sample("auto_pass"));
    assert!(r.f.rows.is_empty());
    assert!(r.f.epoch > 2 && r.f.open_no == 3);
}

#[test]
fn flow_place_asks_for_the_light_again_after_refusals() {
    for state in ["none", "shift"] {
        let mut r = Run2::at(FlowStep::Place);
        r.b = Some(31.0);
        let (mut lights, mut looks) = (0, 0);
        r.serve(9000, &mut |p, t| match p {
            "/api/doctor/flow/light" => {
                lights += 1;
                Some(if lights <= FAILS { js(r#"{"error": "튜닝이 돌고 있습니다", "why": "running"}"#) } else { sample("light_dark") })
            }
            "/api/doctor/flow/look" => {
                looks += 1;
                Some(look(state, t))
            }
            _ => good(p, t),
        });
        assert!(looks > 3, "{state}: {looks}");
        assert_eq!((lights, r.f.dark_place()), if state == "none" { (FAILS + 1, true) } else { (FAILS, false) }, "{state}");
    }
}

#[test]
fn flow_product_change_opens_again() {
    let mut r = Run2::at(FlowStep::Focus);
    r.step(50);
    let no = r.f.open_no;
    r.reply(Route::Focus.path(), sample("err_product"));
    assert!(r.f.open && !r.f.ready && r.f.open_no == no + 1);
    assert_eq!(r.count(OPEN), 1);
    assert_eq!(r.f.marks, Marks::default());
    let mut q = Run2::at(FlowStep::Focus);
    q.step(50);
    q.reply(Route::Focus.path(), js(r#"{"error": "화면이 없습니다"}"#));
    assert!(q.f.ready && q.mark(FlowStep::Aperture) == Mark::Done);
}

#[test]
fn flow_open_without_flag_falls_back() {
    let mut r = Run2::new();
    r.reply(OPEN, js(&OPENED.replace(r#", "flow": true"#, "")));
    assert!(!r.f.open);
    assert_eq!(r.f.fallback.as_ref().unwrap().at("product").at("code").as_str(), Some("PART-01"));
    r.out.clear();
    r.wait(500);
    assert!(r.out.is_empty(), "더 보내지 않는다: 닫기도 (열린 점검은 지금까지의 화면이 잇는다)");
    let mut q = Run2::new();
    q.reply(OPEN, js(OPENED));
    assert!(q.f.open && q.f.ready && q.f.fallback.is_none());
    assert_eq!((q.f.name.as_str(), q.f.date.as_str()), ("Part 01", "2024-10-25"));
}

#[test]
fn flow_open_refusal_is_asked_again_and_then_shown() {
    let mut r = Run2::new();
    for i in 0..FAILS {
        assert!(r.f.err.is_empty(), "{i}");
        r.reply(OPEN, js(r#"{"error": "열 수 없습니다"}"#));
        r.wait(ERROR_GAP.as_millis() as u64 + 50);
    }
    assert_eq!(say(&r.f, r.t), say_of(Kind::Error, "", "열 수 없습니다", ""));
    r.reply(OPEN, js(OPENED));
    assert!(r.f.ready && r.f.err.is_empty());
}

#[test]
fn flow_prepare_shows_the_rows_one_by_one() {
    let mut r = Run2::new();
    r.reply(OPEN, js(OPENED));
    r.step(50);
    r.reply(AUTO, sample("auto_pass"));
    let mut seen = vec![];
    while r.f.hold.is_none() {
        r.step(10);
        if seen.last() != Some(&r.f.shown) {
            seen.push(r.f.shown);
            let l = &lines(&r.f, r.t)[0];
            if r.f.hold.is_none() {
                assert_eq!(l.right, Right::Text(format!("4개 중 {}번째", r.f.shown + 1)));
                assert_eq!(l.sub.iter().filter(|s| s.dot == Dot::Run).count(), 1);
            }
        }
        assert!(r.t - r.t0 < Duration::from_secs(5));
    }
    assert_eq!(seen, [0, 1, 2, 3, 4]);
    assert!(r.t - r.t0 >= 4 * ROW_SHOW);
    assert!(lines(&r.f, r.t)[0].sub.iter().all(|s| s.dot == Dot::Done));
    assert_eq!(lines(&r.f, r.t)[0].sub[2].fact, "Part 01");
}

#[test]
fn flow_prepare_waits_on_a_missing_camera_and_goes_on() {
    let mut r = Run2::new();
    r.reply(OPEN, js(OPENED));
    r.step(50);
    r.reply(AUTO, sample("auto_blocked"));
    r.wait(3000);
    assert_eq!(r.f.cur(), Some(FlowStep::Prepare));
    let s = say(&r.f, r.t);
    assert_eq!((s.kind, s.pre.as_str(), s.main.as_str()), (Kind::Error, "카메라가 연결되지 않았습니다", "카메라 선을 뺐다가 다시 꽂으세요"));
    assert_eq!(lines(&r.f, r.t)[0].sub[0].fact, NO_LINK);
    assert!(moving(&r.f, r.t), "기다리는 고리가 돈다");
    r.serve(5000, &mut good);
    assert_eq!(r.mark(FlowStep::Prepare), Mark::Done);
    let mut q = Run2::new();
    q.reply(OPEN, js(OPENED));
    q.step(50);
    q.reply(AUTO, sample("auto_wait"));
    q.wait(2000);
    assert_eq!((say(&q.f, q.t).kind, q.main()), (Kind::Auto, LINE_START.to_string()));
}

#[test]
fn flow_camera_loss_keeps_ticks() {
    let mut r = Run2::at(FlowStep::Focus);
    r.step(50);
    let old = r.take(Route::Focus.path());
    r.wait(AUTO_EVERY.as_millis() as u64);
    r.reply(AUTO, js(LOST_ROWS));
    assert_eq!(r.f.lost.as_ref().map(|l| l.wait), Some(false));
    assert_eq!(say(&r.f, r.t).kind, Kind::Error);
    assert_eq!(buttons(&r.f), Buttons::default());
    assert_eq!([0, 1, 2].map(|i| r.f.marks[i]), [Mark::Done; 3], "끝난 것은 남는다");
    let e = r.f.epoch;
    r.answer(old, focus(1, 100.0));
    assert!(r.f.peak.v().is_none() && r.f.epoch == e, "끊기기 앞의 답은 버린다");
    r.wait(500);
    assert_eq!(r.count(Route::Focus.path()), 0, "끊긴 동안에는 묻지 않는다");
    r.serve(AUTO_EVERY.as_millis() as u64 + 200, &mut |p, t| if p == AUTO { good(p, t) } else { None });
    assert!(r.f.lost.is_none());
    assert_eq!(r.f.cur(), Some(FlowStep::Focus));
    assert_eq!(r.count(Route::Focus.path()), 1);
    assert_eq!([0, 1, 2].map(|i| r.f.marks[i]), [Mark::Done; 3]);
}

#[test]
fn flow_still_picture_counts_as_a_lost_camera() {
    let mut r = Run2::at(FlowStep::Aperture);
    r.fps = 0.0;
    r.wait(1900);
    assert!(r.f.lost.is_none(), "잠깐 멈춘 것은 아니다");
    r.wait(200);
    assert_eq!(r.f.lost.as_ref().map(|l| l.wait), Some(true));
    assert_eq!(say(&r.f, r.t).main, RECONNECT_MAIN);
    r.fps = 30.0;
    r.wait(100);
    assert!(r.f.lost.is_none());
}

#[test]
fn flow_camera_back_keeps_the_advice() {
    let mut r = Run2::at(FlowStep::Aperture);
    r.step(50);
    r.reply(Route::Light.path(), sample("light_evening"));
    assert_eq!(r.f.advice, Some(Advice::Set { n: 2.8, low: true }));
    r.fps = 0.0;
    r.wait(2200);
    r.fps = 30.0;
    r.out.clear();
    r.wait(100);
    r.reply(Route::Light.path(), sample("light_day"));
    assert_eq!(r.f.advice, Some(Advice::Set { n: 2.8, low: true }), "이미 돌리고 있는 수를 바꾸지 않는다");
}

#[test]
fn flow_place_needs_two_new_looks_and_the_wait() {
    let mut r = Run2::at(FlowStep::Place);
    r.serve(6000, &mut |p, t| if p == Route::Look.path() { Some(look("in", 7)) } else { good(p, t) });
    assert!(r.f.hold.is_none() && r.mark(FlowStep::Place) == Mark::Todo);
    assert!(matches!(say(&r.f, r.t).kind, Kind::Hold(q) if q == 1.0));
    assert!(!buttons(&r.f).skip, "맞은 동안에는 건너뛰기가 없다");
    let mut q = Run2::at(FlowStep::Place);
    let mut n = 0;
    q.serve(6000, &mut |p, t| if p == Route::Look.path() { n += 1; Some(look(if n % 3 == 0 { "shift" } else { "in" }, t)) } else { good(p, t) });
    assert_eq!(q.mark(FlowStep::Place), Mark::Todo, "1.5 초를 채우지 못했다");
    assert!(n > 5);
}

#[test]
fn flow_place_words_for_every_state() {
    let mut r = Run2::at(FlowStep::Place);
    let t = r.t;
    let mut seen = std::collections::HashSet::new();
    for (state, main) in [
        ("none", PLACE_MAIN),
        ("other_face", PLACE_MAIN),
        ("not_all", "부품을 가린 것을 치우세요"),
        ("turn", "사진과 같은 방향으로 돌리세요"),
        ("big", "카메라를 조금 올리세요"),
        ("small", "카메라를 조금 낮추세요"),
        ("shift", "부품을 화살표 쪽으로 조금 옮기세요"),
        ("in", "이대로 고정하고 손을 떼세요"),
    ] {
        look_reply(&mut r.f, look_of(&look(state, 1)), t);
        let s = say(&r.f, t);
        assert_eq!(s.main, main, "{state}");
        assert_eq!(matches!(s.kind, Kind::Hold(_)), state == "in");
        seen.insert(s.pre + &s.main);
    }
    assert_eq!(seen.len(), 7);
}

#[test]
fn flow_dark_place_asks_for_light_and_goes_on_when_brighter() {
    let mut r = Run2::at(FlowStep::Place);
    r.b = Some(31.0);
    let mut lights = 0;
    r.serve(6000, &mut |p, t| match p {
        "/api/doctor/flow/light" => {
            lights += 1;
            Some(sample("light_dark_ring4"))
        }
        "/api/doctor/flow/look" => Some(look("none", t)),
        _ => good(p, t),
    });
    assert_eq!(lights, 1, "어두운 채로는 되풀이하지 않는다");
    assert_eq!((say(&r.f, r.t).pre.as_str(), r.main()), ("어두워서 부품을 알아볼 수 없습니다", LIGHT_MAIN.to_string()));
    assert_eq!(lens_ring(&r.f), Some((2.8, 4.0)), "링이 4 인 것을 알 때만 렌즈를 보인다");
    assert_eq!(hints(&r.f), ["조명으로 안 되면 조리개 링을 한 칸 작은 수로 돌립니다 (4 → 2.8)", SCREW_HINT]);
    assert!(buttons(&r.f).skip);
    r.b = Some(60.0);
    r.serve(4000, &mut good);
    assert!(!r.f.dark_place());
    assert_eq!(r.mark(FlowStep::Place), Mark::Done);
}

#[test]
fn flow_aperture_advice_frozen() {
    let mut r = Run2::at(FlowStep::Aperture);
    r.step(50);
    assert_eq!((say(&r.f, r.t).kind, r.main()), (Kind::Auto, MEASURE_MAIN.into()));
    assert!(buttons(&r.f).main.is_none() && buttons(&r.f).skip);
    assert_eq!((lines(&r.f, r.t)[2].dot, &lines(&r.f, r.t)[2].right), (Dot::Run, &Right::Text(AUTO_TEXT.into())), "측정하는 동안은 프로그램의 일이다");
    r.reply(Route::Light.path(), sample("light_day"));
    assert_eq!((lines(&r.f, r.t)[2].dot, &lines(&r.f, r.t)[2].right), (Dot::Hand, &Right::Text(HAND.into())));
    assert_eq!((r.main(), say(&r.f, r.t).post), ("조리개는 4 를 권장합니다".into(), "링을 돌려 흰 표시선에 맞추세요".into()));
    assert_eq!(skip_text(&r.f), KEEP_TEXT);
    assert_eq!((lens_ring(&r.f), hints(&r.f)), (Some((4.0, 2.0)), vec![SCREW_HINT.to_string()]));
    r.b = Some(31.0);
    r.wait(6000);
    assert_eq!(r.count(Route::Light.path()), 0, "다시 맞춰 보지 않는다");
    assert_eq!(r.main(), "조리개는 4 를 권장합니다");
    assert_eq!(r.count(Route::Aperture.path()), 0);
    r.msg(Msg::Confirm);
    r.msg(Msg::Confirm);
    r.step(50);
    assert!(!buttons(&r.f).main.unwrap().enabled);
    let a = r.take(Route::Aperture.path());
    assert_eq!(a.body.at("set").finite_num(), Some(4.0));
    r.answer(a, sample("aperture_ok"));
    assert_eq!((r.mark(FlowStep::Aperture), r.f.set, r.f.hold.is_some()), (Mark::Done, Some(4.0), true));
}

#[test]
fn flow_aperture_dark_after_the_press_goes_one_open() {
    let mut r = Run2::at(FlowStep::Aperture);
    r.step(50);
    r.reply(Route::Light.path(), sample("light_day"));
    r.msg(Msg::Confirm);
    r.step(50);
    assert_eq!((say(&r.f, r.t).kind, r.main()), (Kind::Auto, MEASURE_MAIN.to_string()));
    let line = &lines(&r.f, r.t)[2];
    assert_eq!((line.dot, &line.right, moving(&r.f, r.t)), (Dot::Run, &Right::Text(AUTO_TEXT.into()), true));
    assert!(!buttons(&r.f).main.unwrap().enabled);
    r.reply(Route::Aperture.path(), sample("aperture_dark"));
    assert_eq!((lines(&r.f, r.t)[2].dot, hints(&r.f)), (Dot::Hand, vec![SCREW_HINT.to_string()]));
    assert_eq!(r.mark(FlowStep::Aperture), Mark::Todo);
    assert_eq!((r.main(), say(&r.f, r.t).pre), ("조리개는 2.8 을 권장합니다".into(), "빛이 모자랍니다".into()));
    assert_eq!(lens_ring(&r.f), Some((2.8, 4.0)));
    r.msg(Msg::Confirm);
    r.step(50);
    r.reply(Route::Aperture.path(), sample("aperture_dark_open"));
    assert_eq!((r.f.advice, r.main()), (Some(Advice::MoreLight), LIGHT_MAIN.into()));
    assert!(buttons(&r.f).main.is_none() && buttons(&r.f).skip);
    assert_eq!(hints(&r.f), [RESUME_LIGHT], "누를 것이 없다: 밝아지면 이어진다고 말한다");
    r.b = Some(80.0);
    r.wait(2300);
    r.reply(Route::Light.path(), sample("light_day"));
    assert_eq!(r.f.advice, Some(Advice::Set { n: 4.0, low: false }));
}

fn turn(r: &mut Run2, k: &mut u64, vals: impl IntoIterator<Item = f64>) {
    for v in vals {
        *k += 1;
        r.t += Duration::from_millis(150);
        let (t, body) = (r.t, focus(*k, v));
        let s = Focus { score: 0.0, noise: 20.0, clean: body.at("clean").finite_num().unwrap(), brightness: 100.0 };
        focus_reply(&mut r.f, *k, s, t);
    }
}

#[test]
fn flow_focus_words_follow_the_ring() {
    let mut r = Run2::at(FlowStep::Focus);
    let mut k = 0;
    assert_eq!(r.main(), "초점 링을 천천히 돌리세요");
    let (mut len, mut grew) = (0.0, 0);
    for i in 0..20 {
        turn(&mut r, &mut k, [20.0 + 9.0 * i as f64]);
        let m = r.f.focus_meter();
        assert!(m.1.is_none(), "꼭대기를 확인하기 앞에는 ▼ 가 없다");
        grew += usize::from(m.0 > len + 0.005);
        len = m.0;
    }
    assert!(grew > 12, "선명해지면 막대가 길어진다 ({grew})");
    for i in 0..10 {
        turn(&mut r, &mut k, [191.0 - 9.0 * i as f64]);
        let m = r.f.focus_meter();
        assert!(i == 0 || m.0 <= len + 0.005, "흐려지는데 막대가 길어진다: {len} → {m:?}");
        len = m.0;
    }
    assert_eq!(r.main(), "반대로 조금 돌려 막대를 ▼ 에 맞추세요");
    let m = r.f.focus_meter();
    assert!(!m.2 && m.1.is_some_and(|at| m.0 < 0.7 * at && at < 0.95), "{m:?}");
    assert!(buttons(&r.f).skip);
    turn(&mut r, &mut k, (0..10).map(|i| 110.0 + 9.0 * i as f64));
    assert_eq!(r.main(), "고정 나사를 다시 조이고 손을 떼세요");
    assert!(matches!(say(&r.f, r.t).kind, Kind::Hold(q) if q < 1.0));
    let m = r.f.focus_meter();
    assert!(m.2 && m.1.is_some_and(|at| m.0 > 0.85 * at) && !buttons(&r.f).skip, "{m:?}");
    turn(&mut r, &mut k, [190.0; 24]);
    assert_eq!((r.mark(FlowStep::Focus), r.f.hold.map(|h| h.0)), (Mark::Done, Some(FlowStep::Focus)));
    turn(&mut r, &mut k, [100.0; 5]);
    assert_eq!((r.mark(FlowStep::Focus), r.f.hold), (Mark::Todo, None));
    assert_eq!(r.main(), "반대로 조금 돌려 막대를 ▼ 에 맞추세요");
}

#[test]
fn focus_bar_is_linear_and_leaves_room() {
    let mark = focus_bar(100.0, 100.0, 10.0);
    assert!((focus_bar(50.0, 100.0, 10.0) - 0.5 * mark).abs() < 1e-9 && mark < 0.95);
    let up: Vec<f64> = (0..40).map(|i| 10.0 * 1.12f64.powi(i)).map(|v| focus_bar(v, v, 10.0)).collect();
    assert!(up[..25].windows(2).all(|w| w[1] > w[0] + 0.004) && up.iter().all(|l| *l < 0.95), "{up:?}");
    assert!(focus_bar(80.0, 100.0, 10.0) < mark - 0.02);
    assert!(focus_bar(100.0, 100.0, 0.0) < 0.95, "처음 값이 0 이어도 가득 차지 않는다");
    for first in [20.0, 90.0] {
        assert!((focus_bar(20.0, 20.0, first) - 1.0 / 3.0).abs() < 1e-9);
    }
    assert_eq!((focus_bar(1.0, 0.0, 0.0), focus_bar(0.0, 0.0, 0.0)), (0.0, 0.0));
}

fn to_fit(r: &mut Run2) {
    r.serve(2000, &mut |p, t| if p == Route::Fit.path() { None } else { good(p, t) });
    assert_eq!(r.count(Route::Fit.path()), 1);
}

#[test]
fn flow_fit_never_sent_twice() {
    let mut r = Run2::at(FlowStep::Tune);
    to_fit(&mut r);
    r.wait(8000);
    assert_eq!(r.count(Route::Fit.path()), 1);
    r.reply(Route::Fit.path(), js(r#"{"ok": true, "total": 12, "temporary": false}"#));
    let mut fits = 0;
    r.serve(8000, &mut |p, t| match p {
        EASY_STATE => Some(state("fit", 5, 12)),
        "/api/doctor/flow/fit" => {
            fits += 1;
            None
        }
        _ => good(p, t),
    });
    assert_eq!((fits, r.f.tune.run), (0, Run::Running));
    r.fps = 0.0;
    r.wait(2300);
    r.fps = 30.0;
    r.serve(3000, &mut |p, t| match p {
        EASY_STATE => Some(state("fit", 6, 12)),
        "/api/doctor/flow/fit" => {
            fits += 1;
            None
        }
        _ => good(p, t),
    });
    assert_eq!((fits, r.f.tune.doing), (0, Doing::Wait));
    r.serve(3000, &mut |p, t| if p == Route::Fit.path() { None } else { good(p, t) });
    assert_eq!(r.count(Route::Fit.path()), 1, "끝난 것을 본 뒤 한 번");
}

#[test]
fn flow_fit_409_running_polls() {
    let mut r = Run2::at(FlowStep::Tune);
    to_fit(&mut r);
    r.reply(Route::Fit.path(), sample("err_running"));
    assert_eq!(r.f.tune.doing, Doing::Wait);
    assert_eq!((say(&r.f, r.t).kind, r.f.err.as_str()), (Kind::Auto, ""), "오류가 아니다");
    let mut n = 0;
    r.serve(4000, &mut |p, t| match p {
        EASY_STATE => {
            n += 1;
            Some(if n < 3 { state("fit", 4, 12) } else { js(IDLE) })
        }
        "/api/doctor/flow/fit" => None,
        _ => good(p, t),
    });
    assert!(n >= 3);
    assert_eq!(r.count(Route::Fit.path()), 1, "끝나면 처음부터 다시 한다");
}

#[test]
fn flow_trouble_after_two_failures() {
    let mut r = Run2::at(FlowStep::Tune);
    let (mut fits, mut on) = (0, false);
    let mut host = |p: &str, t: u64| match p {
        "/api/doctor/flow/fit" => {
            (fits, on) = (fits + 1, true);
            Some(sample("fit"))
        }
        EASY_STATE if on => {
            on = false;
            Some(js(r#"{"ok": true, "running": false, "phase": "done", "outcome": "failed", "error": "카메라가 값을 받지 않습니다"}"#))
        }
        _ => good(p, t),
    };
    r.serve(30_000, &mut host);
    assert_eq!((r.f.tune.doing, r.f.tune.retries), (Doing::Trouble, 1));
    let s = say(&r.f, r.t);
    assert!(s.kind == Kind::Error && !s.main.is_empty());
    let b = buttons(&r.f);
    assert_eq!((b.main.as_ref().map(|m| m.text.as_str()), b.skip), (Some(RETRY_TEXT), true));
    r.msg(b.main.unwrap().msg);
    assert_eq!((r.f.tune.doing, r.f.tune.retries), (Doing::Wait, 0));
    r.serve(3000, &mut host);
    assert_eq!(fits, 4, "두 번 안 되면 멈춘다. 버튼을 누른 뒤에도 두 번");
    assert_eq!(r.f.tune.doing, Doing::Trouble, "끝없이 되풀이하지 않는다");
}

#[test]
fn flow_no_product_with_skipped_place_no_loop() {
    for (skipped, doing) in [(true, Some(Doing::Trouble)), (false, None)] {
        let mut r = Run2::at(FlowStep::Tune);
        if skipped {
            r.f.marks[FlowStep::Place.index()] = Mark::Skipped;
        }
        let mut n = 0;
        r.serve(3000, &mut |p, t| match p {
            "/api/doctor/flow/look" if skipped => Some(look("none", t)),
            "/api/doctor/flow/fit" => {
                n += 1;
                Some(sample("fit"))
            }
            EASY_STATE if n > 0 => Some(ended("no_product")),
            _ => good(p, t),
        });
        assert_eq!(n, 1, "되풀이하지 않는다");
        match doing {
            Some(d) => assert_eq!((r.f.tune.doing, r.main()), (d, NO_PRODUCT_MAIN.to_string())),
            None => assert!(r.f.cur() == Some(FlowStep::Place) || r.f.hold.is_some() || r.f.cur() == Some(FlowStep::Tune)),
        }
    }
    let mut r = Run2::at(FlowStep::Tune);
    to_fit(&mut r);
    r.reply(Route::Fit.path(), sample("fit"));
    r.wait(700);
    r.reply(EASY_STATE, ended("no_product"));
    assert_eq!((r.f.cur(), r.mark(FlowStep::Focus)), (Some(FlowStep::Place), Mark::Done));
}

#[test]
fn flow_skip_in_dark_tune_reaches_end() {
    let mut r = Run2::at(FlowStep::Tune);
    r.b = Some(31.0);
    r.serve(3000, &mut |p, t| if p == Route::Light.path() { Some(sample("light_dark")) } else { good(p, t) });
    assert_eq!((r.f.tune.doing, r.main()), (Doing::Dark, LIGHT_MAIN.to_string()));
    assert_eq!(lines(&r.f, r.t)[4].dot, Dot::Hand);
    assert_eq!((lens_ring(&r.f), hints(&r.f)), (None, vec![RESUME_TUNE.to_string()]), "링의 수를 모르면 렌즈가 없다");
    r.msg(Msg::Skip);
    r.serve(5000, &mut good);
    assert_eq!(r.f.phase, Phase::End);
    let l = &lines(&r.f, r.t)[4];
    assert_eq!((l.dot, &l.right), (Dot::Skipped, &Right::Text(SKIPPED_TEXT.into())));
    assert_eq!(say(&r.f, r.t).kind, Kind::Hand, "건너뛴 것이 있으면 초록 체크가 없다");
}

#[test]
fn flow_dark_tune_goes_on_by_itself_and_checks_the_focus() {
    for (clean, back) in [(190.0, false), (80.0, true)] {
        let mut r = Run2::at(FlowStep::Tune);
        r.f.focus_best = Some(200.0);
        r.b = Some(31.0);
        r.serve(2500, &mut |p, t| if p == Route::Light.path() { Some(sample("light_dark")) } else { good(p, t) });
        assert_eq!(r.f.tune.doing, Doing::Dark);
        r.b = Some(90.0);
        r.serve(3500, &mut |p, t| match p {
            "/api/doctor/flow/focus" => Some(focus(t, clean)),
            "/api/doctor/flow/fit" => None,
            _ => good(p, t),
        });
        assert_eq!(r.f.cur(), Some(if back { FlowStep::Focus } else { FlowStep::Tune }));
        assert_eq!(r.count(Route::Fit.path()), usize::from(!back));
    }
}

#[test]
fn flow_product_gone_before_tuning_goes_back_after_two_looks() {
    let mut r = Run2::at(FlowStep::Tune);
    let mut n = 0;
    r.serve(1500, &mut |p, t| if p == Route::Look.path() { n += 1; Some(look(if n == 1 { "shift" } else { "in" }, t)) } else if p == Route::Fit.path() { None } else { good(p, t) });
    assert_eq!(r.f.cur(), Some(FlowStep::Tune), "한 번 놓친 것으로는 돌아가지 않는다");
    let mut q = Run2::at(FlowStep::Tune);
    q.serve(1500, &mut |p, t| if p == Route::Look.path() { Some(look("shift", t)) } else if p == Route::Fit.path() { None } else { good(p, t) });
    assert_eq!((q.f.cur(), q.mark(FlowStep::Focus)), (Some(FlowStep::Place), Mark::Done), "높이가 그대로면 초점은 남는다");
}

#[test]
fn flow_kept_counts_only_on_saved_light() {
    for (temporary, ends) in [(false, true), (true, false)] {
        let mut r = Run2::at(FlowStep::Tune);
        to_fit(&mut r);
        r.reply(Route::Fit.path(), js(&format!(r#"{{"ok": true, "total": 12, "temporary": {temporary}}}"#)));
        r.wait(700);
        let mut kept = ended("kept");
        if let Py::Dict(d) = &mut kept {
            *d = d.clone().with("chosen", Py::Null);
        }
        r.reply(EASY_STATE, kept);
        assert_eq!(r.mark(FlowStep::Tune) == Mark::Done, ends);
        if ends {
            assert_eq!(r.f.tuned, Some((Some(72.0), false)), "저장하지 않았으면 그렇게 적지 않는다");
        }
    }
}

#[test]
fn flow_tune_rows_never_go_back() {
    let mut r = Run2::at(FlowStep::Tune);
    to_fit(&mut r);
    r.reply(Route::Fit.path(), sample("fit"));
    let (mut last, mut frac) = (0, 0.0f32);
    for (phase, done) in [("check_before", 1), ("check_before", 2), ("fit", 3), ("fit", 5), ("fit", 7), ("check", 9), ("fit_dark", 11), ("check_dark", 12), ("finish", 15)] {
        r.wait(700);
        r.reply(EASY_STATE, state(phase, done, 16));
        let t = &r.f.tune;
        assert!(t.row > last || (t.row == last && t.bar.frac >= frac), "{phase}: {} {}", t.row, t.bar.frac);
        (last, frac) = (t.row, t.bar.frac);
        assert_eq!(lines(&r.f, r.t)[4].right, Right::Text(format!("4개 중 {}번째", t.row + 1)));
        assert_eq!(lines(&r.f, r.t)[4].sub.iter().filter(|s| s.bar.is_some()).count(), 1);
    }
    assert_eq!(last, 3);
    assert_eq!((tune_row("check_before", 12), tune_row("check", 12), tune_row("finish", 12)), (Some((0, 0, 3)), Some((2, 8, 11)), Some((3, 11, 12))));
    assert_eq!((tune_row("idle", 12), tune_row("fit", 0).is_some()), (None, true));
}

#[test]
fn flow_close_stops_a_running_tuning_first() {
    let mut r = Run2::at(FlowStep::Tune);
    to_fit(&mut r);
    r.out.clear();
    r.msg(Msg::Close { now: r.t });
    assert_eq!(r.out.iter().map(|a| a.path.as_str()).collect::<Vec<_>>(), [EASY_STOP, CLOSE], "시작을 보낸 튜닝도 멈춘다");
    let mut q = Run2::at(FlowStep::Focus);
    q.msg(Msg::Close { now: q.t });
    assert_eq!(q.out.iter().map(|a| a.path.as_str()).collect::<Vec<_>>(), [CLOSE]);
    q.out.clear();
    q.wait(500);
    assert!(q.out.is_empty(), "닫힌 뒤에는 아무것도 보내지 않는다");
}

#[test]
fn flow_glare_card_only_when_it_reaches() {
    let mut r = Run2::at(FlowStep::Tune);
    r.msg(Msg::Skip);
    let t = r.t;
    r.f.marks[4] = Mark::Done;
    enter(&mut r.f, t, false);
    assert_eq!(r.f.phase, Phase::Glare);
    r.serve(200, &mut |p, t| if p == Route::Glare.path() { Some(sample("glare_reach")) } else if p == Route::Finish.path() { None } else { good(p, t) });
    assert_eq!(r.f.phase, Phase::Card);
    assert!(!r.f.areas.is_empty() && say(&r.f, r.t).kind == Kind::Warn);
    assert_eq!(buttons(&r.f).main.unwrap().text, OK_TEXT);
    r.serve(1500, &mut |p, t| if p == Route::Glare.path() { Some(js(r#"{"ok": true, "sure": true, "reach": false, "areas": []}"#)) } else { good(p, t) });
    assert_eq!((r.f.phase, r.f.areas.len()), (Phase::Card, 0));
    assert!(matches!(say(&r.f, r.t).kind, Kind::Done(_)) && !moving(&r.f, r.t));
    assert_eq!((r.main(), buttons(&r.f).main.unwrap().msg), (GLARE_GONE.to_string(), Msg::Seen));
    for (reply, kind, n) in [("glare_unsure", None, 0), ("glare_reach", Some(Kind::Warn), 1)] {
        r.serve(1500, &mut |p, t| if p == Route::Glare.path() { Some(sample(reply)) } else { good(p, t) });
        assert_eq!(r.f.areas.len().min(1), n);
        assert_eq!(kind.unwrap_or(Kind::Done(1e9)), say(&r.f, r.t).kind, "{reply}");
    }
    r.serve(1500, &mut |p, t| if p == Route::Glare.path() { Some(sample("glare_unsure")) } else { good(p, t) });
    assert_eq!((say(&r.f, r.t).kind, r.f.areas.is_empty()), (Kind::Warn, false), "손이 가린 동안 앞의 테두리가 남는다");
    r.serve(1500, &mut |p, t| if p == AUTO { Some(js(LOST_ROWS)) } else { good(p, t) });
    assert_eq!((r.f.phase, say(&r.f, r.t).kind), (Phase::Card, Kind::Error));
    r.serve(1500, &mut |p, t| if p == Route::Glare.path() { Some(sample("glare_reach")) } else { good(p, t) });
    assert_eq!(say(&r.f, r.t).kind, Kind::Warn);
    r.msg(Msg::Seen);
    r.serve(500, &mut good);
    assert_eq!(r.f.phase, Phase::End);
    for unsure in [false, true] {
        let mut q = Run2::at(FlowStep::Tune);
        q.f.marks[4] = Mark::Done;
        let t = q.t;
        enter(&mut q.f, t, false);
        let mut n = 0;
        q.serve(4000, &mut |p, t| if p == Route::Glare.path() { n += 1; if unsure { Some(sample("glare_unsure")) } else { good(p, t) } } else { good(p, t) });
        assert_eq!((q.f.phase, n), (Phase::End, if unsure { GLARE_TRIES } else { 1 }));
    }
}

#[test]
fn flow_finish_refused_can_be_asked_again() {
    let mut r = Run2::at(FlowStep::Tune);
    for s in [2usize, 4] {
        r.f.marks[s] = Mark::Skipped;
    }
    let t = r.t;
    enter(&mut r.f, t, false);
    r.serve(300, &mut |p, t| if p == Route::Finish.path() { None } else { good(p, t) });
    let a = r.take(Route::Finish.path());
    let skipped: Vec<_> = a.body.at("skipped").as_list().unwrap().iter().filter_map(|v| v.as_str().map(String::from)).collect();
    assert_eq!(skipped, [FlowStep::Aperture.key(), FlowStep::Tune.key()]);
    r.answer(a, js(r#"{"error": "저장 공간이 모자랍니다", "why": "storage"}"#));
    assert_eq!((say(&r.f, r.t).kind, r.main()), (Kind::Error, "저장 공간이 모자랍니다".into()));
    assert_eq!(buttons(&r.f).main.unwrap().text, RETRY_TEXT);
    r.wait(500);
    assert_eq!(r.count(Route::Finish.path()), 0);
    r.f.rows[1] = Row { light: Light::Red, reason: "disk_low".into(), num: Some(0.44) };
    let s = say(&r.f, r.t);
    assert_eq!((s.kind, s.pre.as_str(), s.main.as_str()), (Kind::Error, flow::ROWS[1], "남은 용량 0.4 GB"));
    r.f.rows[1].light = Light::Green;
    r.msg(Msg::Again);
    r.step(50);
    r.reply(Route::Finish.path(), sample("finish"));
    assert_eq!((r.f.phase, r.f.name.as_str()), (Phase::End, "Part 01"));
}

#[test]
fn flow_every_state_has_an_exit() {
    let check = |r: &Run2, what: &str| {
        let s = say(&r.f, r.t);
        assert!(!s.main.is_empty(), "{what}: 할 말이 없다");
        let b = buttons(&r.f);
        let press = b.skip || b.main.is_some_and(|m| m.enabled);
        let going = r.f.step_out.is_some() || r.f.hold.is_some() || wanted(&r.f).is_some() || polls(&r.f) || r.f.lost.is_some() || r.f.cur() == Some(FlowStep::Prepare) || !r.f.ready;
        assert!(press || going, "{what}: 나갈 길이 없다 ({s:?})");
        let mut q = r.f.clone();
        q.open = true;
        assert!(!update(q, Msg::Close { now: r.t }).0.open, "{what}: 닫기는 언제나 된다");
    };
    for s in flow::FLOW {
        for (name, mode) in [("거절", 0), ("어두움", 1), ("부품 없음", 2), ("답 없음", 3), ("다 됨", 4)] {
            let mut r = Run2::at(s);
            r.b = Some(if mode == 1 { 31.0 } else { 104.0 });
            for _ in 0..60 {
                r.serve(500, &mut |p, t| match (mode, p) {
                    (3, _) => None,
                    (0, p) if p.starts_with(FLOW_PREFIX) && p != AUTO => Some(js(r#"{"error": "안 됩니다", "why": "other"}"#)),
                    (1, "/api/doctor/flow/light") => Some(sample("light_dark")),
                    (1, "/api/doctor/flow/aperture") => Some(sample("aperture_dark_open")),
                    (1 | 2, "/api/doctor/flow/look") => Some(look("none", t)),
                    (_, "/api/doctor/flow/fit") => Some(sample("fit")),
                    (_, "/api/doctor/flow/focus") => Some(focus(t, 100.0)),
                    _ => good(p, t),
                });
                check(&r, &format!("{s:?} {name}"));
            }
        }
    }
}

#[test]
fn flow_aperture_left_as_it_is_is_not_a_skip() {
    for advised in [true, false] {
        let mut r = Run2::at(FlowStep::Aperture);
        r.step(50);
        if advised {
            r.reply(Route::Light.path(), sample("light_day"));
        }
        assert_eq!(skip_text(&r.f), if advised { KEEP_TEXT } else { SKIP_TEXT });
        r.msg(Msg::Skip);
        assert_eq!((r.mark(FlowStep::Aperture), r.f.cur(), r.f.set), (Mark::Skipped, Some(FlowStep::Focus), None));
        assert_eq!(skip_text(&r.f), SKIP_TEXT);
        let t = r.t;
        for s in [FlowStep::Focus, FlowStep::Tune] {
            r.f.marks[s.index()] = Mark::Done;
        }
        r.f.phase = Phase::End;
        let l = &lines(&r.f, t)[2];
        let want = if advised { (Dot::Done, KEPT_TEXT) } else { (Dot::Skipped, SKIPPED_TEXT) };
        assert_eq!((l.dot, &l.right), (want.0, &Right::Text(want.1.into())));
        assert_eq!(matches!(say(&r.f, t).kind, Kind::Done(_)), advised);
    }
}

#[test]
fn flow_can_be_skipped_to_the_end() {
    let mut r = Run2::at(FlowStep::Place);
    for _ in 0..200 {
        if buttons(&r.f).skip {
            r.msg(Msg::Skip);
        }
        r.serve(100, &mut |p, t| match p {
            "/api/doctor/flow/light" => Some(sample("light_dark")),
            "/api/doctor/flow/look" => Some(look("none", t)),
            "/api/doctor/flow/focus" => Some(focus(t, 100.0)),
            _ => good(p, t),
        });
    }
    assert_eq!(r.f.phase, Phase::End);
    assert_eq!(r.f.marks.iter().filter(|m| **m == Mark::Skipped).count(), 4);
}

#[test]
fn flow_held_photo_is_released_once_a_second() {
    let mut r = Run2::at(FlowStep::Place);
    for _ in 0..40 {
        r.step(50);
        r.msg(Msg::Held);
    }
    let n = r.count(EASY_RELEASE);
    assert!((1..=4).contains(&n), "{n}");
}

#[test]
fn replies_are_read_as_the_host_writes_them() {
    let l = look_of(&sample("look_in"));
    assert_eq!((l.k, l.w, l.placed, l.height), (Some(7), 1024.0, Placed::In, true));
    assert!(l.goal.is_some() && l.live.is_some() && l.zoom.is_some());
    assert!(matches!(look_of(&sample("look_shift")).placed, Placed::Shift { .. }));
    assert_eq!(look_of(&sample("look_none")).placed, Placed::None);
    assert!(look_of(&sample("look_none")).goal.is_some(), "틀은 늘 보인다");
    assert_eq!(look_of(&sample("look_other_face")).placed, Placed::OtherFace);
    assert_eq!(look_of(&js("{}")).placed, Placed::None, "모르는 답은 못 본 것이다");
    assert_eq!(advice_of(sample("light_day").at("advice")), Some(Advice::Set { n: 4.0, low: false }));
    assert_eq!(advice_of(sample("light_evening").at("advice")), Some(Advice::Set { n: 2.8, low: true }));
    assert_eq!(advice_of(sample("light_dark").at("advice")), Some(Advice::MoreLight));
    assert_eq!((advice_of(&Py::Null), advice_of(&js(r#"{"set": 3.3}"#))), (None, None));
}

#[test]
fn only_our_paths_are_ours() {
    for r in Route::ALL {
        assert!(mine(r.path()) && r.path().starts_with(FLOW_PREFIX));
    }
    assert!([OPEN, CLOSE, AUTO, EASY_STATE, EASY_STOP, EASY_RELEASE].iter().all(|p| mine(p)));
    assert!(!mine("/api/capture") && !mine("/api/settings"));
}

#[test]
fn flow_wake_and_moving() {
    let mut r = Run2::at(FlowStep::Aperture);
    r.step(50);
    assert!(moving(&r.f, r.t), "측정하는 동안 고리가 돈다");
    r.reply(Route::Light.path(), sample("light_day"));
    r.step(50);
    assert!(!moving(&r.f, r.t), "손이 할 일이면 멈춰 있다");
    assert_eq!(wake(&r.f, r.t), IDLE_WAKE);
    let t = r.t;
    done(&mut r.f, FlowStep::Aperture, t);
    assert!(moving(&r.f, t));
    assert!(!moving(&r.f, t + Duration::from_millis(600)), "다 그은 체크는 멈춘다");
    assert!(wake(&r.f, t + Duration::from_millis(950)) <= Duration::from_millis(50), "체크가 끝날 때 그린다");
}

#[test]
fn flow_words_have_no_banned_ones() {
    let all = [SUB_TITLE, RESUME_TEXT, PLACE_MAIN, LIGHT_MAIN, RECONNECT_MAIN, MEASURE_MAIN, CLOSING_MAIN, TROUBLE_MAIN, NO_PRODUCT_MAIN, SCREW_HINT, RESUME_TUNE, RING_HEAD, RING_NOTE, LATER_NOTE];
    for t in all.iter().chain(TUNE_ROWS.iter()) {
        assert!(!["저절로", "마우스", "Mac", "시험 검사", "되돌리기"].iter().any(|w| t.contains(w)), "{t}");
    }
}
