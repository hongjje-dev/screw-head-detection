//! 검사 탭의 상태.
//! 누른 것을 요청(Action)으로 바꾸고, 돌아온 답을 상태에 넣는다.

#[path = "inspect_js.rs"]
pub mod js;
#[path = "inspect_layout.rs"]
pub mod layout;
#[path = "inspect_paint.rs"]
mod paint;
#[path = "inspect_view.rs"]
pub mod view;

use super::{Action, Frame, Reply, UiState};
use crate::store::Py;
use eframe::egui;
use std::time::Instant;

#[derive(Clone, Default)]
pub struct Ui {
    pub msg: String,
    pub capturing: bool,
    pub to_capture: bool,
    pub keep_live: bool,
    pub after_capture: Option<view::AfterCapture>,
    pub pending: Vec<(String, String)>,
    pub ask: Option<String>,
    pub ask_do: AskDo,
    pub auto_seen: view::AutoSeen,
    pub auto_note: Option<(String, f64)>,
    pub cpu: view::CpuHist,
    pub mem: view::CpuHist,
    pub temp: view::CpuHist,
    pub epoch: Option<Instant>,
    pub list_key: String,
    pub scroll_now: bool,
    pub photo: Option<view::PhotoBig>,
    pub cancel_click: Option<(f64, egui::Rect)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum AskDo {
    #[default]
    NewUnit,
    DeleteFace(String, String),
    ClearUnit,
    CaptureAs(String),
    Close,
    Pick(Vec<u32>),
}

impl AskDo {
    pub fn buttons(&self) -> (&str, Option<&str>) {
        match self {
            AskDo::NewUnit => ("확인", Some("취소")),
            AskDo::DeleteFace(..) => ("지우기", Some("취소")),
            AskDo::ClearUnit => (view::UNIT_CLEAR_TEXT, Some("취소")),
            AskDo::CaptureAs(yes) => (yes, Some("취소")),
            AskDo::Close => ("확인", None),
            AskDo::Pick(_) => (view::PICK_CLOSE, None),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Capture,
    Face(i32),
    NewUnit,
    Cancel,
    DeleteFace,
    ClearUnit,
}

pub fn run_cmd(ui: &Ui, cmd: Cmd, st: &Py) -> (Ui, Vec<Action>) {
    let mut next = ui.clone();
    let acts = match cmd {
        Cmd::Capture if !ui.capturing && !view::is_live(st) && (view::holding(st) || ui.after_capture.is_some()) => view::release_action(st).into_iter().collect(),
        Cmd::Capture => match view::capture_action(st, ui.capturing) {
            Some(a) => {
                next.capturing = true;
                next.msg = "검사 중...".into();
                vec![a]
            }
            None => vec![],
        },
        Cmd::Face(d) => match view::step_face(st, d) {
            Some(_) if ui.capturing => busy(&mut next),
            Some((a, m)) => send_with_msg(&mut next, a, m),
            None => vec![],
        },
        Cmd::NewUnit => match view::new_unit(st) {
            Some(_) if ui.capturing => busy(&mut next),
            Some(view::NewUnit::Ask(t)) => {
                (next.ask, next.ask_do) = (Some(t), AskDo::NewUnit);
                vec![]
            }
            Some(view::NewUnit::Go) => new_unit_now(&mut next, st),
            None => vec![],
        },
        Cmd::Cancel => match view::cancel_action(st) {
            Some((a, Some(m))) => send_with_msg(&mut next, a, m),
            Some((a, None)) => vec![a],
            None => vec![],
        },
        Cmd::DeleteFace => match view::face_delete(st) {
            Some(_) if ui.capturing => busy(&mut next),
            Some(d) => {
                (next.ask, next.ask_do) = (Some(d.ask), AskDo::DeleteFace(d.id, d.done));
                vec![]
            }
            None => vec![],
        },
        Cmd::ClearUnit => match view::unit_clear(st) {
            Some(_) if ui.capturing => busy(&mut next),
            Some(ask) => {
                (next.ask, next.ask_do) = (Some(ask), AskDo::ClearUnit);
                vec![]
            }
            None => vec![],
        },
    };
    (next, acts)
}

fn send_with_msg(ui: &mut Ui, a: Action, msg: String) -> Vec<Action> {
    ui.pending.push((a.path.clone(), view::guide(msg)));
    vec![a]
}

fn busy(ui: &mut Ui) -> Vec<Action> {
    ui.msg = crate::inspector::BUSY_TEXT.into();
    vec![]
}

fn new_unit_now(ui: &mut Ui, st: &Py) -> Vec<Action> {
    send_with_msg(ui, Action::bare("/api/unit/new"), view::new_unit_msg(st).to_string())
}

pub fn reply_effect(ui: &Ui, path: &str, body: &Py) -> (String, bool, Option<view::AfterCapture>, Vec<(String, String)>) {
    let mut pending = ui.pending.clone();
    let ok_msg = pending.iter().position(|(p, _)| p == path).map(|i| pending.remove(i).1);
    let err = view::reply_error(body);
    match path {
        p if is_capture(p) => (view::capture_msg(body), false, (err.is_none() && view::face_ask(body).is_none()).then(|| view::AfterCapture { reply: body.clone(), frames: 0 }), pending),
        "/api/face" | "/api/unit/new" | "/api/capture/cancel" | "/api/face/delete" | "/api/unit/clear" => (err.or(ok_msg).unwrap_or_default(), ui.capturing, ui.after_capture.clone(), pending),
        "/api/mode" => (err.unwrap_or_default(), ui.capturing, ui.after_capture.clone(), pending),
        _ => (ui.msg.clone(), ui.capturing, ui.after_capture.clone(), pending),
    }
}

pub fn is_capture(path: &str) -> bool {
    matches!(path, "/api/capture" | "/api/capture/as" | "/api/capture/pick")
}

pub const AUTO_NOTE_MS: f64 = 3000.0;

pub fn tick(ui: &Ui, st: &Py, now_ms: f64) -> (Ui, Vec<Action>) {
    let mut next = ui.clone();
    let mut acts = vec![];
    if let Some(a) = &ui.after_capture {
        match view::after_capture_step(a, st) {
            view::AfterStep::Wait(w) => next.after_capture = Some(w),
            view::AfterStep::Done(m) => {
                next.after_capture = None;
                if let Some(m) = m {
                    next.msg = m;
                }
            }
        }
    }
    let (seen, note) = view::auto_note(&ui.auto_seen, st);
    next.auto_seen = seen;
    if let Some(n) = note {
        next.auto_note = Some((n, now_ms));
    }
    if next.auto_note.as_ref().is_some_and(|(_, t)| now_ms - t >= AUTO_NOTE_MS) {
        next.auto_note = None;
    }
    next.cpu = view::cpu_hist_push(&ui.cpu, now_ms, js::is_num(js::get(js::get(Some(st), "sys"), "cpu")));
    next.mem = view::cpu_hist_push(&ui.mem, now_ms, view::mem_pct(st));
    next.temp = view::cpu_hist_push(&ui.temp, now_ms, js::is_num(js::get(js::get(Some(st), "sys"), "temp")));
    if view::controls(st, ui.capturing).back_to_capture && !ui.to_capture && !ui.keep_live {
        next.to_capture = true;
        acts.push(Action::new("/api/mode", Py::Dict(crate::pydict![("mode", "capture")])));
    }
    (next, acts)
}

pub(super) fn now_ms(s: &mut UiState, f: &Frame) -> f64 {
    let epoch = *s.inspect.epoch.get_or_insert(f.now);
    f.now.duration_since(epoch).as_secs_f64() * 1000.0
}

pub fn top_bar(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let t = now_ms(s, f);
    let (next, mut acts) = tick(&s.inspect, f.st, t);
    s.inspect = next;
    acts.extend(paint::top_bar(ui, s, f));
    acts
}

pub fn show(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let t = now_ms(s, f);
    paint::inspect_tab(ui, s, f, t)
}

pub fn wake_ms(ui: &Ui, now_ms: f64) -> Option<f64> {
    let after = ui.after_capture.as_ref().map(|_| 33.0);
    let note = ui.auto_note.as_ref().map(|(_, t)| {
        let left = t + AUTO_NOTE_MS - now_ms;
        if left.is_finite() { left.max(0.0) } else { 0.0 }
    });
    [after, note].into_iter().flatten().min_by(f64::total_cmp)
}

pub fn wake(ui: &Ui, now: Instant) -> Option<std::time::Duration> {
    let epoch = ui.epoch?;
    wake_ms(ui, now.saturating_duration_since(epoch).as_secs_f64() * 1000.0).and_then(|ms| std::time::Duration::try_from_secs_f64(ms / 1000.0).ok())
}

pub fn answer(s: &mut UiState, yes: bool, st: &Py) -> Vec<Action> {
    if yes && matches!(s.inspect.ask_do, AskDo::Pick(_)) && s.inspect.ask.is_some() {
        return vec![];
    }
    let what = std::mem::take(&mut s.inspect.ask_do);
    if s.inspect.ask.take().is_none() || !yes || what == AskDo::Close {
        return vec![];
    }
    if s.inspect.capturing {
        return busy(&mut s.inspect);
    }
    match what {
        AskDo::NewUnit => new_unit_now(&mut s.inspect, st),
        AskDo::DeleteFace(id, done) => send_with_msg(&mut s.inspect, Action::new("/api/face/delete", Py::Dict(crate::pydict![("id", id.as_str())])), done),
        AskDo::ClearUnit => send_with_msg(&mut s.inspect, Action::bare("/api/unit/clear"), view::UNIT_CLEAR_DONE.to_string()),
        AskDo::CaptureAs(_) => {
            s.inspect.capturing = true;
            s.inspect.msg = "검사 중...".into();
            vec![Action::bare("/api/capture/as")]
        }
        AskDo::Close | AskDo::Pick(_) => vec![],
    }
}

pub fn pick(s: &mut UiState, face: u32) -> Vec<Action> {
    let what = std::mem::take(&mut s.inspect.ask_do);
    let open = s.inspect.ask.take().is_some();
    match what {
        AskDo::Pick(faces) if open && faces.contains(&face) => {
            if s.inspect.capturing {
                return busy(&mut s.inspect);
            }
            s.inspect.capturing = true;
            s.inspect.msg = "검사 중...".into();
            vec![view::pick_action(face)]
        }
        _ => vec![],
    }
}

pub fn on_reply(s: &mut UiState, r: &Reply) {
    let (msg, capturing, after, pending) = reply_effect(&s.inspect, &r.action.path, &r.body);
    s.inspect.msg = msg;
    s.inspect.capturing = capturing;
    s.inspect.after_capture = after;
    s.inspect.pending = pending;
    if is_capture(&r.action.path)
        && let Some(a) = view::face_ask(&r.body)
    {
        s.inspect.ask_do = match (a.yes, a.picks.is_empty()) {
            (Some(yes), _) => AskDo::CaptureAs(yes),
            (None, false) => AskDo::Pick(a.picks),
            (None, true) => AskDo::Close,
        };
        s.inspect.ask = Some(a.text);
    }
    if r.action.path == "/api/mode" {
        s.inspect.to_capture = false;
    }
}

pub const CANCEL_GUARD_MS: f64 = 600.0;

pub fn click_ok(guard: Option<(f64, egui::Rect)>, now_ms: f64, at: Option<egui::Pos2>) -> bool {
    match (guard, at) {
        (Some((t, rect)), Some(p)) => !((0.0..CANCEL_GUARD_MS).contains(&(now_ms - t)) && rect.contains(p)),
        _ => true,
    }
}

pub(crate) fn press(s: &mut UiState, cmd: Cmd, st: &Py) -> Vec<Action> {
    let (next, a) = run_cmd(&s.inspect, cmd, st);
    s.inspect = next;
    a
}

pub(crate) fn press_face(s: &mut UiState, k: usize, st: &Py) -> Vec<Action> {
    match view::face_action(st, k as f64) {
        Some(_) if s.inspect.capturing => busy(&mut s.inspect),
        Some((a, m)) => send_with_msg(&mut s.inspect, a, m),
        None => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{dumps, loads};

    fn st(unit: &str) -> Py {
        loads(&format!(r#"{{"mode": "capture", "can_control": true, "unit": {unit}}}"#)).unwrap()
    }

    const OPEN: &str = r#"{"n": 6, "face": 2, "done": 1, "fresh": false, "auto": false, "faces": [{"found": 1}, null, null, null, null, null]}"#;

    #[test]
    fn wake_follows_the_capture_wait_and_the_auto_note() {
        let mut u = Ui::default();
        assert_eq!(wake_ms(&u, 100.0), None);
        u.auto_note = Some(("자동 저장".into(), 1000.0));
        assert_eq!(wake_ms(&u, 1500.0), Some(2500.0));
        assert_eq!(wake_ms(&u, 9000.0), Some(0.0), "때가 지났으면 바로");
        assert_eq!(wake_ms(&u, f64::NAN), Some(0.0), "시각이 수가 아니어도 멈추지 않는다");
        u.after_capture = Some(view::AfterCapture { reply: Py::Null, frames: 0 });
        assert_eq!(wake_ms(&u, 1500.0), Some(33.0), "사진 찍기 뒤에는 화면 수를 센다");
        assert_eq!(wake(&Ui::default(), Instant::now()), None);
    }

    #[test]
    fn answer_sends_new_unit_only_on_yes_and_only_when_asked() {
        let mut s = UiState::default();
        let state = st(OPEN);
        assert!(answer(&mut s, true, &state).is_empty(), "묻지 않았으면 아무 일도 없다");
        s.inspect.ask = Some("물음".into());
        assert!(answer(&mut s, false, &state).is_empty());
        assert!(s.inspect.ask.is_none());
        s.inspect.ask = Some("물음".into());
        let a = answer(&mut s, true, &state);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].path, "/api/unit/new");
        assert!(s.inspect.ask.is_none());
    }

    #[test]
    fn capture_sets_busy_and_message_once() {
        let s = st(OPEN);
        let (u, a) = run_cmd(&Ui::default(), Cmd::Capture, &s);
        assert_eq!(a, vec![Action::bare("/api/capture")]);
        assert!(u.capturing);
        assert_eq!(u.msg, "검사 중...");
        let (u2, a2) = run_cmd(&u, Cmd::Capture, &s);
        assert!(a2.is_empty(), "답을 받기 전에는 다시 보내지 않는다");
        assert!(u2.capturing);
    }

    #[test]
    fn new_unit_asks_then_sends_with_message() {
        let s = st(OPEN);
        let (u, a) = run_cmd(&Ui::default(), Cmd::NewUnit, &s);
        assert!(a.is_empty());
        assert!(u.ask.as_deref().unwrap().starts_with("지금 부품은 6면 가운데 1면을 검사했습니다"));
        let fresh = st(r#"{"n": 6, "face": 1, "done": 0, "fresh": false, "faces": [null, null, null, null, null, null]}"#);
        let (u2, a2) = run_cmd(&Ui::default(), Cmd::NewUnit, &fresh);
        assert_eq!(a2, vec![Action::bare("/api/unit/new")]);
        let (msg, _, _, pending) = reply_effect(&u2, "/api/unit/new", &loads(r#"{"ok": true}"#).unwrap());
        assert_eq!(msg, "", "안내 글은 내지 않는다");
        assert!(pending.is_empty());
    }

    #[test]
    fn face_keys_send_face_and_show_error_reply() {
        let s = st(OPEN);
        let (u, a) = run_cmd(&Ui::default(), Cmd::Face(1), &s);
        assert_eq!(dumps(&a[0].body), r#"{"face": 3}"#);
        let (msg, ..) = reply_effect(&u, "/api/face", &loads(r#"{"error": "검사 중입니다. 검사가 끝난 뒤에 다시 눌러 주세요"}"#).unwrap());
        assert_eq!(msg, "검사 중입니다. 검사가 끝난 뒤에 다시 눌러 주세요");
        let (msg2, ..) = reply_effect(&u, "/api/face", &loads(r#"{"ok": true}"#).unwrap());
        assert_eq!(msg2, "", "자동이 아니면 안내 없음");
    }

    #[test]
    fn capture_reply_clears_busy_and_keeps_reply_for_next_state() {
        let ui = Ui { capturing: true, msg: "검사 중...".into(), ..Ui::default() };
        let ok = loads(r#"{"score": 3, "save_error": "저장 한도가 차서"}"#).unwrap();
        let (msg, capturing, after, _) = reply_effect(&ui, "/api/capture", &ok);
        assert_eq!((msg.as_str(), capturing), ("저장 한도가 차서", false));
        assert_eq!(after, Some(view::AfterCapture { reply: ok, frames: 0 }), "답을 받은 화면부터 센다");
        let (msg2, _, after2, _) = reply_effect(&ui, "/api/capture", &loads(r#"{"error": "카메라 화면이 없습니다. 카메라 연결을 확인하세요"}"#).unwrap());
        assert_eq!(msg2, "카메라 화면이 없습니다. 카메라 연결을 확인하세요");
        assert_eq!(after2, None);
        let (msg3, ..) = reply_effect(&ui, "/api/release", &loads("{}").unwrap());
        assert_eq!(msg3, "검사 중...", "다른 답은 안내를 건드리지 않는다");
    }

    #[test]
    fn tick_tells_skipped_faces_only_once_the_state_shows_the_capture() {
        let before = loads(&format!(r#"{{"mode": "capture", "can_control": true, "result": {{"id": "old"}}, "unit": {OPEN}}}"#)).unwrap();
        let after = loads(
            r#"{"mode": "capture", "can_control": true, "result": {"id": "new"},
                "unit": {"n": 6, "face": 1, "done": 4, "fresh": true, "faces": [{"a": 1}, {"a": 1}, null, {"a": 1}, null, {"a": 1}]}}"#,
        )
        .unwrap();
        let ui = Ui { capturing: true, ..Ui::default() };
        let (msg, capturing, after_cap, pending) = reply_effect(&ui, "/api/capture", &loads(r#"{"id": "new", "score": 50}"#).unwrap());
        let ui = Ui { msg, capturing, after_capture: after_cap, pending, ..ui };
        let (u1, _) = tick(&ui, &before, 0.0);
        let (u2, _) = tick(&u1, &before, 33.0);
        assert_eq!(u2.msg, "");
        assert!(u2.after_capture.is_some(), "아직 기다린다");
        let (u3, _) = tick(&u2, &after, 66.0);
        assert_eq!(u3.msg, "3, 5면을 검사하지 않고 끝났습니다. 그 면 칸을 누르고 검사하면 이 부품에 들어갑니다");
        assert_eq!(u3.after_capture, None);
        let (u4, _) = tick(&Ui { msg: "다른 안내".into(), ..u3 }, &after, 99.0);
        assert_eq!(u4.msg, "다른 안내", "한 번만 알린다");
    }

    #[test]
    fn tick_keeps_cpu_history_auto_note_and_mode_fix_whatever_the_tab() {
        let st = |cpu: f64, auto_id: &str, mode: &str| {
            loads(&format!(
                r#"{{"mode": "{mode}", "can_control": true, "sys": {{"cpu": {cpu}}}, "auto": {{"last": {{"id": "{auto_id}", "time": "10:00:01", "score": 70, "photo_saved": true}}}}}}"#
            ))
            .unwrap()
        };
        let (u, a) = tick(&Ui::default(), &st(10.0, "a", "capture"), 0.0);
        assert!(a.is_empty() && u.auto_note.is_none());
        assert_eq!(u.cpu.points, vec![(0.0, 10.0)]);
        let (u, _) = tick(&u, &st(20.0, "b", "capture"), 1000.0);
        assert_eq!(u.auto_note, Some(("자동 저장 10:00:01 · 스코어 70".into(), 1000.0)));
        assert_eq!(u.cpu.points.len(), 2);
        let (u, _) = tick(&u, &st(20.0, "b", "capture"), 3999.0);
        assert!(u.auto_note.is_some());
        let (u, _) = tick(&u, &st(20.0, "b", "capture"), 4000.0);
        assert!(u.auto_note.is_none(), "3초가 지나면 지운다");
        let (u, a) = tick(&u, &st(20.0, "b", "live"), 4100.0);
        assert_eq!(a, vec![Action::new("/api/mode", Py::Dict(crate::pydict![("mode", "capture")]))]);
        let (_, a2) = tick(&u, &st(20.0, "b", "live"), 4200.0);
        assert!(a2.is_empty(), "답을 받기 전에는 다시 보내지 않는다");
        let keep = Ui { keep_live: true, ..Ui::default() };
        let (_, a3) = tick(&keep, &st(20.0, "b", "live"), 4300.0);
        assert!(a3.iter().all(|x| x.path != "/api/mode"), "SCREW_KEEP_LIVE 면 사진 찍기로 되돌리지 않는다");
    }

    const BUSY: &str = "검사 중입니다. 검사가 끝난 뒤에 다시 눌러 주세요";

    #[test]
    fn new_unit_is_not_sent_while_a_capture_is_in_flight() {
        let first = st(r#"{"n": 6, "face": 1, "done": 0, "fresh": false, "faces": [null, null, null, null, null, null]}"#);
        let (u, a) = run_cmd(&Ui::default(), Cmd::Capture, &first);
        assert_eq!(a, vec![Action::bare("/api/capture")]);
        assert!(u.capturing);
        let (u2, a2) = run_cmd(&u, Cmd::NewUnit, &first);
        assert!(a2.is_empty(), "사진 찍기 답을 기다리는 동안 새 부품을 보냈다: {a2:?}");
        assert!(u2.ask.is_none());
        assert!(u2.pending.is_empty());
        assert_eq!(u2.msg, BUSY);
        assert!(u2.capturing, "사진 찍기 기다림은 그대로");
    }

    #[test]
    fn new_unit_does_not_ask_with_the_count_from_before_the_capture() {
        let ui = Ui { capturing: true, msg: "검사 중...".into(), ..Ui::default() };
        let (u, a) = run_cmd(&ui, Cmd::NewUnit, &st(OPEN));
        assert!(a.is_empty());
        assert!(u.ask.is_none(), "사진 찍기 전 상태로 물었다: {:?}", u.ask);
        assert_eq!(u.msg, BUSY);
    }

    #[test]
    fn face_is_not_sent_while_a_capture_is_in_flight() {
        let ui = Ui { capturing: true, msg: "검사 중...".into(), ..Ui::default() };
        let (u, a) = run_cmd(&ui, Cmd::Face(1), &st(OPEN));
        assert!(a.is_empty(), "사진 찍기 답을 기다리는 동안 면 고르기를 보냈다: {a:?}");
        assert!(u.pending.is_empty());
        assert_eq!(u.msg, BUSY);
        let mut s = UiState::default();
        s.inspect = ui;
        let a = press_face(&mut s, 4, &st(OPEN));
        assert!(a.is_empty(), "면 칸 누르기: {a:?}");
        assert_eq!(s.inspect.msg, BUSY);
        assert!(s.inspect.pending.is_empty());
    }

    #[test]
    fn yes_to_the_question_is_not_sent_while_a_capture_is_in_flight() {
        let mut s = UiState::default();
        s.inspect = Ui { capturing: true, ask: Some("물음".into()), ..Ui::default() };
        assert!(answer(&mut s, true, &st(OPEN)).is_empty());
        assert!(s.inspect.ask.is_none() && s.inspect.pending.is_empty());
        assert_eq!(s.inspect.msg, BUSY);
        s.inspect = Ui { capturing: true, ask: Some("물음".into()), msg: "검사 중...".into(), ..Ui::default() };
        assert!(answer(&mut s, false, &st(OPEN)).is_empty());
        assert_eq!(s.inspect.msg, "검사 중...");
    }

    #[test]
    fn nothing_to_refuse_when_the_press_would_do_nothing() {
        let ui = Ui { capturing: true, msg: "검사 중...".into(), ..Ui::default() };
        let view_only = loads(r#"{"can_control": false}"#).unwrap();
        for cmd in [Cmd::NewUnit, Cmd::Face(1)] {
            let (u, a) = run_cmd(&ui, cmd, &view_only);
            assert!(a.is_empty());
            assert_eq!(u.msg, "검사 중...", "{cmd:?}");
        }
    }

    #[test]
    fn delete_face_asks_then_sends_the_record_of_the_lit_face() {
        let unit = r#""unit": {"n": 6, "face": 5, "fresh": true, "done": 2, "faces": [null, null, {"face": 3, "id": "20241018-101500_A_f3_010_n06_a01_101"}, null, {"face": 5, "id": "20241018-120000_A_f5_020_n01_a00_102"}, null]}"#;
        let state = loads(&format!(r#"{{"mode": "capture", "can_control": true, "holding": false, {unit}}}"#)).unwrap();
        let mut s = UiState::default();
        assert!(press(&mut s, Cmd::DeleteFace, &state).is_empty(), "먼저 묻는다");
        assert_eq!(s.inspect.ask.as_deref(), Some("5면 기록을 지울까요? 이 면의 사진과 나사 사진이 모두 지워지고, 면이 빈 칸으로 돌아갑니다."));
        assert_eq!(s.inspect.ask_do.buttons(), ("지우기", Some("취소")));
        let mut no = UiState::default();
        no.inspect = s.inspect.clone();
        assert!(answer(&mut no, false, &state).is_empty() && no.inspect.ask.is_none());
        let a = answer(&mut s, true, &state);
        assert_eq!(a, vec![Action::new("/api/face/delete", loads(r#"{"id": "20241018-120000_A_f5_020_n01_a00_102"}"#).unwrap())]);
        assert!(s.inspect.ask.is_none() && s.inspect.ask_do == AskDo::NewUnit);
        on_reply(&mut s, &Reply { action: a[0].clone(), body: loads(r#"{"ok": true, "records": 2}"#).unwrap() });
        assert_eq!(s.inspect.msg, "");
        let held = loads(&format!(r#"{{"mode": "capture", "can_control": true, "holding": true, "result": {{"id": "20241018-101500_A_f3_010_n06_a01_101", "face": 3, "faces": 6}}, {unit}}}"#)).unwrap();
        let mut s = UiState::default();
        press(&mut s, Cmd::DeleteFace, &held);
        assert!(s.inspect.ask.as_deref().unwrap().starts_with("3면 기록을 지울까요?"));
        let empty = loads(r#"{"mode": "capture", "can_control": true, "unit": {"n": 6, "face": 2, "faces": [null, null, null, null, null, null]}}"#).unwrap();
        let view_only = loads(&format!(r#"{{"mode": "capture", "can_control": false, {unit}}}"#)).unwrap();
        for st in [&empty, &view_only] {
            let mut s = UiState::default();
            assert!(press(&mut s, Cmd::DeleteFace, st).is_empty() && s.inspect.ask.is_none());
        }
        let mut s = UiState::default();
        s.inspect.capturing = true;
        assert!(press(&mut s, Cmd::DeleteFace, &state).is_empty());
        assert!(s.inspect.ask.is_none());
        assert_eq!(s.inspect.msg, BUSY);
    }

    #[test]
    fn clear_unit_asks_then_clears_every_face() {
        let unit = r#""unit": {"n": 6, "face": 5, "fresh": false, "done": 2, "faces": [null, null, {"face": 3, "id": "20241018-101500_A_f3_010_n06_a01_101"}, null, {"face": 5, "id": "20241018-120000_A_f5_020_n01_a00_102"}, null]}"#;
        let state = loads(&format!(r#"{{"mode": "capture", "can_control": true, "holding": false, {unit}}}"#)).unwrap();
        let mut s = UiState::default();
        assert!(press(&mut s, Cmd::ClearUnit, &state).is_empty(), "먼저 묻는다");
        assert_eq!(s.inspect.ask.as_deref(), Some("찍은 면 2개의 기록과 사진을 모두 지웁니다."));
        assert_eq!(s.inspect.ask_do.buttons(), ("다시 찍기", Some("취소")));
        let mut no = UiState::default();
        no.inspect = s.inspect.clone();
        assert!(answer(&mut no, false, &state).is_empty() && no.inspect.ask.is_none());
        let a = answer(&mut s, true, &state);
        assert_eq!(a, vec![Action::bare("/api/unit/clear")]);
        on_reply(&mut s, &Reply { action: a[0].clone(), body: loads(r#"{"ok": true, "records": 3}"#).unwrap() });
        assert_eq!(s.inspect.msg, "");
        let empty = loads(r#"{"mode": "capture", "can_control": true, "unit": {"n": 6, "face": 2, "faces": [null, null, null, null, null, null]}}"#).unwrap();
        let view_only = loads(&format!(r#"{{"mode": "capture", "can_control": false, {unit}}}"#)).unwrap();
        for st in [&empty, &view_only] {
            let mut s = UiState::default();
            assert!(press(&mut s, Cmd::ClearUnit, st).is_empty() && s.inspect.ask.is_none());
        }
        let mut s = UiState::default();
        s.inspect.capturing = true;
        assert!(press(&mut s, Cmd::ClearUnit, &state).is_empty() && s.inspect.ask.is_none());
        assert_eq!(s.inspect.msg, BUSY);
    }

    #[test]
    fn capture_reply_that_asks_the_face_opens_the_popup() {
        let state = st(OPEN);
        let mut s = UiState::default();
        s.inspect = Ui { capturing: true, msg: "검사 중...".into(), ..Ui::default() };
        on_reply(&mut s, &Reply { action: Action::bare("/api/capture"), body: loads(r#"{"ask_face": {"face": 1, "best": 5}}"#).unwrap() });
        assert!(!s.inspect.capturing && s.inspect.after_capture.is_none() && s.inspect.msg.is_empty());
        assert_eq!(s.inspect.ask.as_deref(), Some("1면이 아닌 것 같습니다. 사진은 5면으로 보입니다.\n기록하지 않았습니다. 5면으로 기록할까요?"));
        assert_eq!(s.inspect.ask_do.buttons(), ("5면으로 기록", Some("취소")));
        let mut no = UiState::default();
        no.inspect = s.inspect.clone();
        assert!(answer(&mut no, false, &state).is_empty() && no.inspect.ask.is_none() && !no.inspect.capturing);
        let a = answer(&mut s, true, &state);
        assert_eq!(a, vec![Action::bare("/api/capture/as")]);
        assert!(s.inspect.capturing && s.inspect.ask.is_none());
        assert_eq!(s.inspect.msg, "검사 중...");
        on_reply(&mut s, &Reply { action: a[0].clone(), body: loads(r#"{"id": "new", "score": 50}"#).unwrap() });
        assert!(!s.inspect.capturing && s.inspect.after_capture.is_some() && s.inspect.ask.is_none());
        let mut s = UiState::default();
        on_reply(&mut s, &Reply { action: Action::bare("/api/capture"), body: loads(r#"{"ask_face": {"face": 2, "best": null}}"#).unwrap() });
        assert_eq!(s.inspect.ask.as_deref(), Some("어느 면인지 알아보지 못해 기록하지 않았습니다.\n부품이 화면에 다 들어오게 놓고 다시 찍어 주세요."));
        assert_eq!((s.inspect.ask_do.clone(), s.inspect.ask_do.buttons()), (AskDo::Close, ("확인", None)));
        assert!(answer(&mut s, true, &state).is_empty());
        assert!(s.inspect.ask.is_none() && !s.inspect.capturing);
        for body in [r#"{"id": "new", "score": 50}"#, r#"{"error": "검사 중입니다"}"#] {
            let mut s = UiState::default();
            on_reply(&mut s, &Reply { action: Action::bare("/api/capture"), body: loads(body).unwrap() });
            assert!(s.inspect.ask.is_none(), "{body}");
        }
    }

    #[test]
    fn unsure_capture_with_choices_opens_the_face_pick_popup() {
        let state = st(OPEN);
        let open = || {
            let mut s = UiState::default();
            s.inspect = Ui { capturing: true, msg: "검사 중...".into(), ..Ui::default() };
            on_reply(&mut s, &Reply { action: Action::bare("/api/capture"), body: loads(r#"{"ask_face": {"face": 3, "best": null, "choices": [5, 3]}}"#).unwrap() });
            s
        };
        let mut s = open();
        assert!(!s.inspect.capturing && s.inspect.after_capture.is_none() && s.inspect.msg.is_empty());
        assert_eq!(s.inspect.ask.as_deref(), Some("면 선택"), "제목만 (안내 글 없음)");
        assert_eq!(s.inspect.ask_do, AskDo::Pick(vec![5, 3]), "나은 면 먼저");
        assert_eq!(s.inspect.ask_do.buttons(), ("닫기", None));
        assert!(answer(&mut s, true, &state).is_empty());
        assert_eq!((s.inspect.ask.as_deref(), s.inspect.ask_do.clone()), (Some("면 선택"), AskDo::Pick(vec![5, 3])));
        let a = pick(&mut s, 3);
        assert_eq!(a, vec![Action::new("/api/capture/pick", loads(r#"{"face": 3}"#).unwrap())]);
        assert!(s.inspect.capturing && s.inspect.ask.is_none() && s.inspect.ask_do == AskDo::default());
        assert_eq!(s.inspect.msg, "검사 중...");
        on_reply(&mut s, &Reply { action: a[0].clone(), body: loads(r#"{"id": "new", "face": 3, "face_by": "picked", "score": 50}"#).unwrap() });
        assert!(!s.inspect.capturing && s.inspect.after_capture.is_some() && s.inspect.ask.is_none());
        let mut s = open();
        assert!(answer(&mut s, false, &state).is_empty());
        assert!(s.inspect.ask.is_none() && !s.inspect.capturing);
        let mut s = open();
        assert!(pick(&mut s, 4).is_empty() && s.inspect.ask.is_none());
        assert!(pick(&mut s, 3).is_empty());
        let mut s = open();
        s.inspect.capturing = true;
        assert!(pick(&mut s, 5).is_empty());
        assert_eq!(s.inspect.msg, BUSY);
        let mut s = open();
        let a = pick(&mut s, 5);
        on_reply(&mut s, &Reply { action: a[0].clone(), body: loads(r#"{"error": "그 면으로 기록할 수 없습니다. 다시 찍어 주세요"}"#).unwrap() });
        assert_eq!(s.inspect.msg, "그 면으로 기록할 수 없습니다. 다시 찍어 주세요");
        assert!(!s.inspect.capturing && s.inspect.ask.is_none());
        let mut s = UiState::default();
        on_reply(&mut s, &Reply { action: Action::bare("/api/capture"), body: loads(r#"{"ask_face": {"face": 2, "best": null, "choices": []}}"#).unwrap() });
        assert_eq!(s.inspect.ask_do, AskDo::Close);
    }

    #[test]
    fn click_ok_ignores_a_second_click_where_the_cancel_button_was() {
        use egui::{Rect, pos2};
        let cancel = Rect::from_min_max(pos2(340.0, 500.0), pos2(456.0, 544.0));
        let (inside, left) = (pos2(400.0, 520.0), pos2(200.0, 520.0));
        assert!(click_ok(None, 1000.0, Some(inside)));
        assert!(click_ok(None, 1000.0, None));
        let guard = Some((1000.0, cancel));
        for now in [1000.0, 1033.0, 1150.0, 1300.0, 1599.9] {
            assert!(!click_ok(guard, now, Some(inside)), "{now}");
            assert!(click_ok(guard, now, Some(left)), "{now}: 왼쪽");
            assert!(click_ok(guard, now, None), "{now}: 키");
        }
        for now in [1600.0, 1700.0, 60_000.0] {
            assert!(click_ok(guard, now, Some(inside)), "{now}");
        }
        assert_eq!(CANCEL_GUARD_MS, 600.0);
        assert!(!click_ok(guard, 1100.0, Some(pos2(340.0, 500.0))));
        assert!(click_ok(guard, 1100.0, Some(pos2(339.5, 520.0))));
        assert!(click_ok(guard, 900.0, Some(inside)));
        assert!(click_ok(guard, f64::NAN, Some(inside)));
        assert!(click_ok(Some((f64::NAN, cancel)), 1100.0, Some(inside)));
    }

    #[test]
    fn cancel_button_is_shown_only_where_esc_has_something_to_send() {
        let states = [
            r#"{"mode": "capture", "can_control": true, "holding": true, "result": {"id": "20241024-101600_A_f2_050_n03_a00_300", "face": 2, "faces": 6}}"#,
            r#"{"mode": "capture", "can_control": true, "holding": true, "result": {"face": 2, "faces": 6}}"#,
            r#"{"mode": "capture", "can_control": true, "holding": true}"#,
            r#"{"mode": "capture", "can_control": true, "holding": true, "busy": true, "result": {"id": "20241024-1_A"}}"#,
            r#"{"mode": "capture", "can_control": false, "holding": true, "result": {"id": "20241024-1_A"}}"#,
            r#"{"mode": "live", "can_control": true, "holding": true, "result": {"id": "20241024-1_A"}}"#,
            r#"{"mode": "capture", "can_control": true, "holding": false, "result": {"id": "20241024-1_A"}}"#,
        ];
        let mut shown = 0;
        for text in states {
            let s = loads(text).unwrap();
            for capturing in [false, true] {
                let ui = Ui { capturing, ..Ui::default() };
                let c = view::controls(&s, capturing);
                if c.cancel_enabled {
                    shown += 1;
                    let (next, acts) = run_cmd(&ui, Cmd::Cancel, &s);
                    assert_eq!(acts.len(), 1, "{text}: 취소 버튼을 누르면 요청 하나");
                    assert!(matches!(acts[0].path.as_str(), "/api/capture/cancel" | "/api/release"), "{text}: {:?}", acts[0]);
                    assert!(!next.capturing, "{text}: 찍는 중이 되지 않는다");
                    assert!(c.capture_enabled && c.capture_text == view::CONFIRM_TEXT, "{text}");
                    assert_eq!(run_cmd(&ui, Cmd::Capture, &s).1, vec![Action::bare("/api/release")], "{text}: 확정");
                }
            }
        }
        assert_eq!(shown, 3, "기록된 결과, 기록되지 않은 결과, 결과 없이 고정된 상태에서만 (찍는 중이 아닐 때)");
    }

    #[test]
    fn cancel_without_a_recorded_result_only_releases() {
        let (_, a) = run_cmd(&Ui::default(), Cmd::Cancel, &st(OPEN));
        assert_eq!(a, vec![Action::bare("/api/release")]);
        let view_only = loads(r#"{"can_control": false}"#).unwrap();
        assert!(run_cmd(&Ui::default(), Cmd::Cancel, &view_only).1.is_empty());
    }

    #[test]
    fn held_result_esc_cancels_and_space_confirms() {
        let held = loads(r#"{"mode": "capture", "can_control": true, "holding": true, "result": {"id": "20241018-101500_A_f3_010_n06_a01_101", "face": 3, "faces": 6}}"#).unwrap();
        let (u, a) = run_cmd(&Ui::default(), Cmd::Cancel, &held);
        assert_eq!(a, vec![Action::new("/api/capture/cancel", loads(r#"{"id": "20241018-101500_A_f3_010_n06_a01_101"}"#).unwrap())]);
        assert_eq!(u.pending, vec![("/api/capture/cancel".to_string(), String::new())]);
        let (msg, ..) = reply_effect(&u, "/api/capture/cancel", &loads(r#"{"ok": true, "records": 1}"#).unwrap());
        assert_eq!(msg, "");
        let (msg, ..) = reply_effect(&u, "/api/capture/cancel", &loads(r#"{"error": "지우지 못했습니다"}"#).unwrap());
        assert_eq!(msg, "지우지 못했습니다");
        let (u, a) = run_cmd(&Ui::default(), Cmd::Capture, &held);
        assert_eq!(a, vec![Action::bare("/api/release")]);
        assert!(!u.capturing && u.msg.is_empty());
        let unsaved = loads(r#"{"mode": "capture", "can_control": true, "holding": true, "result": {"face": 3, "faces": 6}}"#).unwrap();
        assert_eq!(run_cmd(&Ui::default(), Cmd::Cancel, &unsaved).1, vec![Action::bare("/api/release")]);
        let one = loads(r#"{"mode": "capture", "can_control": true, "holding": true, "result": {"id": "20241018-1_A", "face": 1, "faces": 1}}"#).unwrap();
        assert_eq!(view::cancel_action(&one).unwrap().1.as_deref(), Some("기록을 지웠습니다. 다시 찍으세요"));
        let live = loads(r#"{"mode": "live", "can_control": true, "holding": true, "result": {"id": "20241018-1_A"}}"#).unwrap();
        assert_eq!(run_cmd(&Ui::default(), Cmd::Cancel, &live).1, vec![Action::bare("/api/release")]);
        assert!(run_cmd(&Ui::default(), Cmd::Capture, &live).1.is_empty());
        let idle = loads(r#"{"mode": "capture", "can_control": true, "holding": false}"#).unwrap();
        assert_eq!(run_cmd(&Ui::default(), Cmd::Capture, &idle).1, vec![Action::bare("/api/capture")]);
    }
}
