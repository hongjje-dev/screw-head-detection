//! 창과 화면 전체.
//! 탭(검사, 기록), 설정 서랍, 뜨는 창을 차례로 그린다.
//! 화면이 낸 요청(Action)을 일하는 스레드로 보내고, 답을 그 화면에 나눠 준다.
//! 환경 변수로 키와 누름을 넣고 화면을 저장하는 시험 기능도 있다.

pub mod backend;
pub mod camera_lost;
pub mod camera_lost_model;
pub mod debug;
pub mod doctor;
pub mod doctor_flow;
pub mod doctor_flow_model;
pub mod doctor_flow_paint;
pub mod doctor_model;
pub mod doctor_size;
pub mod doctor_size_model;
pub mod fake;
pub mod filepick;
pub mod folderpick;
pub mod frame_log;
pub mod inspect;
pub mod keys;
pub mod loader;
pub mod motion;
pub mod probe;
pub mod records;
pub mod register;
pub mod register_easy;
pub mod screen;
pub mod settings;
pub mod textures;
pub mod theme;
pub mod tuning;

pub use backend::{Action, Backend, View};
pub use probe::run;
pub use textures::{Textures, decode, to_color_image};

use crate::store::Py;
use eframe::egui;
use raw_window_handle::HasWindowHandle as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use textures::lock;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_action_reads_query_as_body() {
        let a = script_action("/api/face?face=2&x=ab");
        assert_eq!(a.path, "/api/face");
        assert_eq!(crate::store::dumps(&a.body), r#"{"face": 2, "x": "ab"}"#);
        assert_eq!(script_action("/api/capture"), Action::bare("/api/capture"));
    }

    #[test]
    fn script_keys_press_and_release_on_their_frame() {
        let ev = script_keys("100:ArrowDown, 160:N,100:nokey", 100);
        assert_eq!(ev.len(), 2);
        assert!(matches!(ev[0], egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. }));
        assert!(matches!(ev[1], egui::Event::Key { key: egui::Key::ArrowDown, pressed: false, .. }));
        assert!(script_keys("100:ArrowDown", 101).is_empty());
    }

    #[test]
    fn live_plan_orders_keys_and_clicks_by_time() {
        let plan = live_plan("3000:1868x30, 1500:ArrowDown,2000:nokey,x:Space,3020:N");
        let times: Vec<u64> = plan.iter().map(|(t, _)| *t).collect();
        assert_eq!(times, vec![1500, 3000, 3020, 3060], "때 차례. 모르는 키와 수가 아닌 때는 버린다. 누름은 60 ms 뒤에 뗀다");
        assert!(matches!(plan[0].1[..], [egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. }, egui::Event::Key { key: egui::Key::ArrowDown, pressed: false, .. }]));
        assert!(matches!(plan[1].1[..], [egui::Event::PointerMoved(p), egui::Event::PointerButton { pressed: true, .. }] if p == egui::pos2(1868.0, 30.0)));
        assert!(matches!(plan[2].1[..], [egui::Event::Key { key: egui::Key::N, pressed: true, .. }, _]));
        assert!(matches!(plan[3].1[..], [egui::Event::PointerButton { pressed: false, pos, .. }] if pos == egui::pos2(1868.0, 30.0)));
        assert!(live_plan("").is_empty());
        assert!(live_plan("12:,:Space,abc").is_empty());
        assert_eq!(live_plan(&format!("{}:10x10", u64::MAX)).last().map(|(t, _)| *t), Some(u64::MAX));
    }

    #[test]
    fn live_wait_counts_down_to_zero() {
        assert_eq!(live_wait(10_000, 1500, 10_000), 1500);
        assert_eq!(live_wait(10_000, 1500, 11_400), 100);
        assert_eq!(live_wait(10_000, 1500, 11_500), 0);
        assert_eq!(live_wait(10_000, 1500, 99_999), 0, "지난 것은 바로");
        assert_eq!(live_wait(u128::MAX, u64::MAX, 0), u64::MAX, "넘쳐도 죽지 않는다");
    }

    #[test]
    fn live_input_does_not_make_the_screen_steady() {
        assert!(!SCRIPT_VARS.contains(&"SCREW_LIVE") && !SCRIPT_VARS.contains(&"SCREW_START"));
        assert!(SCRIPT_VARS.contains(&"SCREW_KEYS") && SCRIPT_VARS.contains(&"SCREW_SHOTS"));
    }

    #[test]
    fn script_clicks_press_then_release_next_frame() {
        let ev = script_clicks("50:1500x30", 50);
        assert!(matches!(ev[0], egui::Event::PointerMoved(p) if p == egui::pos2(1500.0, 30.0)));
        assert!(matches!(ev[1], egui::Event::PointerButton { pressed: true, .. }));
        let ev = script_clicks("50:1500x30", 51);
        assert!(matches!(ev[..], [egui::Event::PointerButton { pressed: false, .. }]));
        assert!(script_clicks("50:1500x30", 52).is_empty());
    }

    #[test]
    fn steady_only_for_scripts_or_without_threads() {
        assert!(!steady(false, true), "보통은 바뀐 것이 있을 때만 그린다");
        assert!(steady(true, true), "적어 둔 키와 그림 찍기는 화면 번호를 세므로 고르게 그린다");
        assert!(steady(false, false), "지켜보는 스레드가 없으면 스스로 때맞춰 그린다");
    }

    #[test]
    fn died_reply_reads_as_an_error() {
        let r = died_reply();
        assert_eq!(inspect::view::reply_error(&r).as_deref(), Some("요청 실패 (500)"));
        assert_eq!(r.at("ok"), &Py::Bool(false));
    }

    #[test]
    fn wake_is_the_nearest_timer() {
        let now = Instant::now();
        let mut s = UiState::default();
        assert_eq!(wake(&s, now), None, "기다리는 것이 없으면 깨우지 않는다");
        s.inspect.epoch = Some(now - Duration::from_millis(5000));
        s.inspect.auto_note = Some(("저장".into(), 4000.0));
        assert_eq!(wake(&s, now), Some(Duration::from_millis(2000)));
        s.register = true;
        s.reg.m.cam = true;
        s.reg.set_cam_poll(loader::Poll { seen: 1, next_ms: Some(300.0) }, now - Duration::from_millis(100));
        assert_eq!(wake(&s, now), Some(Duration::from_millis(200)));
        s.register = false;
        assert_eq!(wake(&s, now), Some(Duration::from_millis(2000)));
        s.debug.m.open = true;
        assert_eq!(wake(&s, now), Some(Duration::ZERO));
        s.debug.m.open = false;
        assert_eq!(wake(&s, now), Some(Duration::from_millis(2000)));
    }

    #[test]
    fn wake_ignores_the_screens_under_the_debug_page() {
        let now = Instant::now();
        let mut s = UiState::default();
        s.debug.m.open = true;
        debug::begin(&mut s.debug, now);
        let quiet = debug::wake(&s.debug, now);
        assert!(quiet.is_some_and(|d| d > Duration::from_secs(1)), "{quiet:?}");
        assert_eq!(wake(&s, now), quiet);
        s.inspect.epoch = Some(now - Duration::from_millis(5000));
        s.inspect.after_capture = Some(inspect::view::AfterCapture { reply: Py::Null, frames: 0 });
        assert_eq!(inspect::wake(&s.inspect, now), Some(Duration::from_millis(33)));
        assert_eq!(wake(&s, now), quiet, "사진 찍은 뒤의 시계(33ms)가 디버그 화면을 깨우지 않는다");
        s.inspect.after_capture = None;
        s.inspect.auto_note = Some(("저장".into(), 1000.0));
        assert_eq!(inspect::wake(&s.inspect, now), Some(Duration::ZERO));
        assert_eq!(wake(&s, now), quiet, "지난 자동 저장 알림이 디버그 화면을 쉬지 않고 그리게 하지 않는다");
        s.register = true;
        s.reg.m.cam = true;
        s.reg.set_cam_poll(loader::Poll { seen: 1, next_ms: Some(300.0) }, now - Duration::from_millis(100));
        assert_eq!(wake(&s, now), quiet);
        s.debug.m.open = false;
        assert_eq!(wake(&s, now), Some(Duration::ZERO));
    }

    struct Boom;

    impl Backend for Boom {
        fn state(&self) -> Arc<Py> {
            Arc::new(Py::Null)
        }
        fn act(&self, a: &Action) -> Py {
            if a.path == "/boom" {
                panic!("시험: 요청을 처리하다 죽는다");
            }
            Py::Str(a.path.clone())
        }
        fn bytes(&self, _path: &str) -> Option<Vec<u8>> {
            None
        }
        fn view(&self) -> View {
            View::default()
        }
    }

    #[test]
    fn a_panic_in_the_backend_becomes_an_error_reply() {
        assert_eq!(reply_of(&Boom, &Action::bare("/boom")), died_reply());
        assert_eq!(reply_of(&Boom, &Action::bare("/api/state")), Py::Str("/api/state".into()), "죽지 않은 요청의 답은 그대로");
    }

    #[test]
    fn worker_answers_every_request_and_survives_a_panic() {
        let (tx, rx) = mpsc::channel();
        let replies = Mutex::new(Vec::new());
        let woke = std::sync::atomic::AtomicUsize::new(0);
        for p in ["/a", "/boom", "/b"] {
            tx.send(Action::bare(p)).unwrap();
        }
        drop(tx);
        work(&Boom, rx, &replies, || {
            woke.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let got = lock(&replies);
        assert_eq!(got.iter().map(|r| r.action.path.as_str()).collect::<Vec<_>>(), ["/a", "/boom", "/b"], "차례대로, 하나도 빠짐없이");
        assert_eq!(got[0].body, Py::Str("/a".into()));
        assert_eq!(got[1].body, died_reply(), "죽은 요청은 오류 답");
        assert_eq!(got[2].body, Py::Str("/b".into()), "죽은 다음 요청도 처리한다");
        assert_eq!(woke.load(std::sync::atomic::Ordering::SeqCst), 3, "답마다 화면을 깨운다");
    }

    #[test]
    fn a_died_request_shows_like_any_failed_request() {
        let mut s = UiState::default();
        s.inspect.capturing = true;
        s.inspect.msg = "검사 중...".into();
        let a = Action::bare("/api/capture");
        let body = reply_of(&Boom, &Action::bare("/boom"));
        inspect::on_reply(&mut s, &Reply { action: a, body });
        assert!(!s.inspect.capturing);
        assert!(s.inspect.msg.contains("요청 실패 (500)"), "{}", s.inspect.msg);
    }

    #[test]
    fn refused_while_busy_lists_what_python_refuses() {
        for p in [
            "/api/face",
            "/api/unit/new",
            "/api/define/save",
            "/api/define/count",
            "/api/define/clear",
            "/api/products/delete",
            "/api/define/draft/camera",
            "/api/define/draft/upload",
            "/api/define/draft/upload?name=%EC%82%AC%EC%A7%84%201.jpg",
        ] {
            assert!(refused_while_busy(p), "{p}");
        }
        for p in [
            "/api/capture",
            "/api/release",
            "/api/settings",
            "/api/mode",
            "/api/product",
            "/api/products",
            "/api/define/list",
            "/api/records",
            "/api/records/mark",
            "/api/records/delete",
            "/api/records/days",
            "/api/compare",
            "/api/compare/upload?name=a.jpg",
            "/api/faces",
            "",
        ] {
            assert!(!refused_while_busy(p), "{p}");
        }
    }

    #[test]
    fn gate_refuses_only_behind_a_capture() {
        let a = |p: &str| Action::bare(p);
        let paths = |v: &[Action]| v.iter().map(|a| a.path.clone()).collect::<Vec<_>>();
        let all = || vec![a("/api/settings"), a("/api/face"), a("/api/define/save"), a("/api/records/mark"), a("/api/unit/new")];
        let (pass, refused) = gate(all(), false, false);
        assert_eq!(pass, all());
        assert!(refused.is_empty());
        let (pass, refused) = gate(all(), true, false);
        assert_eq!(paths(&pass), ["/api/settings", "/api/records/mark"]);
        assert_eq!(paths(&refused), ["/api/face", "/api/define/save", "/api/unit/new"]);
        let (pass, refused) = gate(vec![a("/api/face"), a("/api/capture"), a("/api/face"), a("/api/mode")], false, false);
        assert_eq!(paths(&pass), ["/api/face", "/api/capture", "/api/mode"]);
        assert_eq!(paths(&refused), ["/api/face"]);
        let (pass, refused) = gate(vec![a("/api/capture")], true, false);
        assert_eq!((paths(&pass), refused.len()), (vec!["/api/capture".to_string()], 0));
        assert_eq!(gate(vec![], true, false), (vec![], vec![]));
        assert_eq!(gate(vec![a("/api/release"), a("/api/mode")], true, false), (vec![a("/api/mode")], vec![]));
        assert_eq!(gate(vec![a("/api/capture"), a("/api/release")], false, false), (vec![a("/api/capture")], vec![]));
        assert_eq!(gate(vec![a("/api/release"), a("/api/capture")], false, false), (vec![a("/api/release"), a("/api/capture")], vec![]));
        assert_eq!(gate(vec![a("/api/release")], false, true), (vec![a("/api/release")], vec![]));
    }

    #[test]
    fn gate_refuses_behind_a_draft_too_and_the_capture_with_it() {
        let a = |p: &str| Action::bare(p);
        let paths = |v: &[Action]| v.iter().map(|a| a.path.clone()).collect::<Vec<_>>();
        let all = || vec![a("/api/release"), a("/api/face"), a("/api/capture"), a("/api/settings"), a("/api/unit/new"), a("/api/define/draft/upload?name=a.jpg"), a("/api/records/mark")];
        let (pass, refused) = gate(all(), false, true);
        assert_eq!(paths(&pass), ["/api/release", "/api/settings", "/api/records/mark"]);
        assert_eq!(paths(&refused), ["/api/face", "/api/capture", "/api/unit/new", "/api/define/draft/upload?name=a.jpg"]);
        for draft in ["/api/define/draft/camera", "/api/define/draft/upload?name=%EC%82%AC%EC%A7%84.jpg"] {
            let (pass, refused) = gate(vec![a("/api/face"), a(draft), a("/api/face"), a("/api/capture"), a("/api/mode")], false, false);
            assert_eq!(paths(&pass), ["/api/face", draft, "/api/mode"], "{draft}");
            assert_eq!(paths(&refused), ["/api/face", "/api/capture"], "{draft}");
        }
        let (pass, refused) = gate(vec![a("/api/capture"), a("/api/define/draft/camera"), a("/api/unit/new")], false, false);
        assert_eq!(paths(&pass), ["/api/capture"]);
        assert_eq!(paths(&refused), ["/api/define/draft/camera", "/api/unit/new"]);
        let (pass, refused) = gate(all(), true, true);
        assert_eq!((paths(&pass).len(), paths(&refused).len()), (2, 4));
        assert_eq!(gate(vec![], false, true), (vec![], vec![]));
    }

    #[test]
    fn refusal_says_what_the_server_says() {
        let text = |p: &str| crate::store::dumps(&refusal(p));
        assert_eq!(text("/api/capture"), r#"{"error": "검사 중입니다"}"#);
        for p in ["/api/face", "/api/unit/new", "/api/define/save", "/api/define/draft/upload?name=a.jpg", "/api/products/delete"] {
            assert_eq!(text(p), r#"{"error": "검사 중입니다. 검사가 끝난 뒤에 다시 눌러 주세요"}"#, "{p}");
        }
        let mut s = UiState::default();
        s.inspect.capturing = true;
        s.inspect.msg = "검사 중...".into();
        inspect::on_reply(&mut s, &Reply { action: Action::bare("/api/capture"), body: refusal("/api/capture") });
        assert!(!s.inspect.capturing && s.inspect.after_capture.is_none());
        assert_eq!(s.inspect.msg, "검사 중입니다");
    }

    #[test]
    fn worker_keeps_going_with_a_poisoned_reply_lock() {
        let replies = Arc::new(Mutex::new(Vec::new()));
        let r2 = replies.clone();
        let _ = std::thread::spawn(move || {
            let _g = r2.lock().unwrap();
            panic!("시험: 자물쇠를 쥔 채 죽는다");
        })
        .join();
        assert!(replies.is_poisoned());
        let (tx, rx) = mpsc::channel();
        tx.send(Action::bare("/a")).unwrap();
        drop(tx);
        work(&Boom, rx, &replies, || {});
        assert_eq!(lock(&replies).len(), 1, "답은 그대로 쌓인다");
    }

    #[test]
    fn worker_ends_and_is_joined_when_stopped() {
        let ctx = egui::Context::default();
        let mut w = Worker::start(Arc::new(Boom), ctx);
        w.send(Action::bare("/boom"));
        w.send(Action::bare("/a"));
        w.stop(Duration::from_secs(5));
        assert!(w.handle.is_none() && w.tx.is_none(), "일꾼을 거뒀다");
        let got = w.take();
        assert_eq!(got.len(), 2, "하던 요청은 끝내고 멈춘다");
        assert_eq!(got[0].body, died_reply());
        w.send(Action::bare("/b"));
        w.stop(Duration::ZERO);
        assert!(w.take().is_empty());
    }

    #[test]
    fn quit_step_joins_waits_or_leaves() {
        let (ms, limit) = (Duration::from_millis, Duration::from_secs(5));
        assert_eq!(quit_step(true, ms(0), limit), Quit::Join);
        assert_eq!(quit_step(true, ms(9000), limit), Quit::Join, "끝났으면 늦었어도 거둔다");
        assert_eq!(quit_step(false, ms(0), limit), Quit::Wait);
        assert_eq!(quit_step(false, ms(4999), limit), Quit::Wait);
        assert_eq!(quit_step(false, ms(5000), limit), Quit::Leave, "기다릴 만큼 기다렸다");
        assert_eq!(quit_step(false, ms(0), Duration::ZERO), Quit::Leave, "기다리지 않기로 했으면 바로");
        assert_eq!(quit_step(false, Duration::MAX, Duration::MAX), Quit::Leave);
    }

    #[test]
    fn where_of_reads_the_open_layers() {
        let none = keys::Focus::default();
        let typing = keys::Focus { typing: true, bar: false, field: false, ask: None };
        let button = keys::Focus::default();
        let field = keys::Focus { typing: false, bar: false, field: true, ask: None };
        let mut s = UiState::default();
        assert_eq!(where_of(&s, none, false), keys::Where::default(), "검사 탭, 아무것도 안 열림");
        assert!(where_of(&s, typing, false).typing);
        assert!(!where_of(&s, button, false).typing, "검사 화면에서 탭 키로 고른 버튼은 적는 중이 아니다");
        assert!(!where_of(&s, field, false).typing, "체크 칸과 고르기 칸은 디버그 화면에서만 센다");
        assert!(where_of(&s, none, true).popup && !where_of(&s, none, false).popup, "펼친 고르기 칸은 어느 화면에서든 센다");
        assert_eq!(keys::route(&where_of(&s, none, true), keys::Key::Space, false, false), keys::To::Nobody, "펼친 칸이 키를 갖는다: 사진을 찍지 않는다");
        s.inspect.photo = Some(inspect::view::PhotoBig { url: "/x".into(), caption: String::new() });
        assert!(where_of(&s, none, false).photo);
        s.tab = Tab::Records;
        let w = where_of(&s, none, false);
        assert!(w.records && !w.photo);
        s.tab = Tab::Inspect;
        s.inspect.photo = None;
        s.settings.m.ask = Some((settings::model::Ask::Product("A".into()), "바꿀까요?".into()));
        assert!(!where_of(&s, none, false).ask, "서랍이 닫혀 있으면 서랍의 묻는 창은 세지 않는다");
        s.drawer = true;
        let w = where_of(&s, none, false);
        assert!(w.ask && w.drawer);
        s.settings.m.ask = None;
        s.inspect.ask = Some("새 부품?".into());
        assert!(where_of(&s, none, false).ask);
        let on_no = keys::Focus { ask: Some(false), ..none };
        assert_eq!(where_of(&s, on_no, false).ask_on, Some(false));
        assert_eq!(where_of(&s, keys::Focus { ask: Some(true), ..none }, false).ask_on, Some(true));
        assert_eq!(where_of(&s, none, false).ask_on, None);
        assert!(!where_of(&s, on_no, false).tabbed);
        s.inspect.ask = None;
        assert_eq!(where_of(&s, on_no, false).ask_on, None, "묻는 창이 없다");
        s.inspect.ask = Some("새 부품?".into());
        s.reg.m.path_open = true;
        assert!(!where_of(&s, none, false).chooser, "등록 창이 닫혀 있으면 고르기도 없다");
        s.register = true;
        let w = where_of(&s, none, false);
        assert!(w.register && w.chooser && !w.debug);
        s.debug.m.open = true;
        let w = where_of(&s, none, true);
        assert!(w.debug && !w.ask && !w.chooser && !w.zoom && w.popup && !w.typing && !w.photo);
        assert!(!where_of(&s, button, false).typing, "디버그 화면에서도 탭 키로 고른 버튼은 적는 중이 아니다: B 와 스페이스가 듣는다");
        assert!(where_of(&s, field, false).typing, "체크 칸이나 고르기 칸에 초점이 있으면 Esc 만 듣는다");
        assert_eq!(keys::route(&where_of(&s, button, false), keys::Key::B, false, false), keys::To::Debug(keys::DebugKey::Bench));
        assert_eq!(keys::route(&where_of(&s, field, false), keys::Key::B, false, false), keys::To::Field);
        s.debug.m.zoom = Some(debug::model::Zoom { key: "orig".into(), url: "/x".into(), caption: String::new() });
        assert!(where_of(&s, none, false).zoom);
        s.debug.m.pick_open = true;
        let w = where_of(&s, field, false);
        assert!(w.chooser && !w.typing, "고르기에서는 글 칸만 적는 중이다");
        assert!(where_of(&s, typing, false).typing);
        s.debug.m.open = false;
        let w = where_of(&s, none, true);
        assert!(!w.debug && !w.zoom && w.popup && w.chooser && w.ask, "아래 화면의 겹이 다시 보인다");
    }

    #[test]
    fn shot_plan_many_or_one() {
        assert_eq!(shot_plan(Some("120:/a.jpg,300:/b.jpg"), None, 60, 120), Some(("/a.jpg".into(), false)));
        assert_eq!(shot_plan(Some("120:/a.jpg,300:/b.jpg"), Some("/x.jpg"), 60, 300), Some(("/b.jpg".into(), true)));
        assert_eq!(shot_plan(Some("120:/a.jpg"), None, 60, 60), None);
        assert_eq!(shot_plan(None, Some("/x.jpg"), 60, 60), Some(("/x.jpg".into(), true)));
        assert_eq!(shot_plan(None, None, 60, 60), None);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Inspect,
    Records,
}

#[derive(Default)]
pub struct UiState {
    pub tab: Tab,
    pub drawer: bool,
    pub register: bool,
    pub inspect: inspect::Ui,
    pub records: records::Ui,
    pub settings: settings::Ui,
    pub reg: register::Ui,
    pub reg_easy: register_easy::Ui,
    pub focus: keys::Focus,
    pub focus_id: Option<egui::Id>,
    pub debug: debug::Ui,
    pub tune: tuning::Ui,
    pub tune_pending: Vec<Action>,
    pub doctor: doctor::Ui,
    pub lost: camera_lost::Ui,
    pub window_flips: u32,
    pub last_f11: Option<Instant>,
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub action: Action,
    pub body: Py,
}

pub struct Frame<'a> {
    pub st: &'a Py,
    pub backend: &'a dyn Backend,
    pub tex: &'a mut Textures,
    pub now: Instant,
}

pub fn died_reply() -> Py {
    Py::Dict(crate::pydict![("ok", false), ("error", "요청 실패 (500)")])
}

pub fn reply_of(backend: &dyn Backend, a: &Action) -> Py {
    catch_unwind(AssertUnwindSafe(|| backend.act(a))).unwrap_or_else(|_| died_reply())
}

pub fn work(backend: &dyn Backend, rx: mpsc::Receiver<Action>, replies: &Mutex<Vec<Reply>>, woke: impl Fn()) {
    for a in rx {
        let body = reply_of(backend, &a);
        lock(replies).push(Reply { action: a, body });
        woke();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quit {
    Join,
    Wait,
    Leave,
}

pub const QUIT_WAIT: Duration = Duration::from_secs(5);

pub fn quit_step(finished: bool, waited: Duration, limit: Duration) -> Quit {
    if finished {
        Quit::Join
    } else if waited >= limit {
        Quit::Leave
    } else {
        Quit::Wait
    }
}

struct Worker {
    tx: Option<mpsc::Sender<Action>>,
    replies: Arc<Mutex<Vec<Reply>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    fn start(backend: Arc<dyn Backend>, ctx: egui::Context) -> Worker {
        let (tx, rx) = mpsc::channel::<Action>();
        let replies = Arc::new(Mutex::new(Vec::new()));
        let r2 = replies.clone();
        let job = move || {
            work(backend.as_ref(), rx, &r2, || {
                frame_log::changed();
                ctx.request_repaint();
            })
        };
        let handle = std::thread::Builder::new().name("worker".into()).spawn(job).ok();
        Worker { tx: Some(tx), replies, handle }
    }

    fn send(&self, a: Action) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(a);
        }
    }

    fn take(&self) -> Vec<Reply> {
        std::mem::take(&mut *lock(&self.replies))
    }

    fn stop(&mut self, limit: Duration) {
        self.tx = None;
        let Some(h) = self.handle.take() else { return };
        let t0 = Instant::now();
        loop {
            match quit_step(h.is_finished(), t0.elapsed(), limit) {
                Quit::Join => {
                    let _ = h.join();
                    return;
                }
                Quit::Leave => return,
                Quit::Wait => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop(QUIT_WAIT);
    }
}

pub const SCRIPT_VARS: [&str; 5] = ["SCREW_KEYS", "SCREW_CLICKS", "SCREW_ACTIONS", "SCREW_SHOTS", "SCREW_SHOT"];

pub fn steady(scripted: bool, threaded: bool) -> bool {
    scripted || !threaded
}

pub fn wake(s: &UiState, now: Instant) -> Option<Duration> {
    if doctor::is_open(s) {
        let rec = if s.tab == Tab::Records { records::model::wake(&s.records.m, now) } else { None };
        return [doctor::wake(s, now), inspect::wake(&s.inspect, now), rec].into_iter().flatten().min();
    }
    if debug::is_open(s) {
        return debug::wake(&s.debug, now);
    }
    if tuning::is_open(s) {
        return tuning::wake(&s.tune);
    }
    if register_easy::is_open(s) {
        let reg = if s.register { s.reg.wake(now) } else { None };
        return [register_easy::wake(&s.reg_easy, now), reg].into_iter().flatten().min();
    }
    let rec = if s.tab == Tab::Records { records::model::wake(&s.records.m, now) } else { None };
    let reg = if s.register { s.reg.wake(now) } else { None };
    [inspect::wake(&s.inspect, now), rec, reg, camera_lost_model::wake(&s.lost.m, now), doctor_flow::wake(s, now)].into_iter().flatten().min()
}

pub struct App {
    backend: Arc<dyn Backend>,
    worker: Worker,
    ui: UiState,
    tex: Textures,
    frames: u64,
    frame_log: frame_log::FrameLog,
    scripted: bool,
    live: Live,
    screen: screen::Follower,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, backend: Arc<dyn Backend>) -> App {
        theme::style(&cc.egui_ctx);
        let worker = Worker::start(backend.clone(), cc.egui_ctx.clone());
        let mut ui = UiState::default();
        ui.inspect.keep_live = std::env::var("SCREW_KEEP_LIVE").as_deref() == Ok("1");
        match std::env::var("SCREW_START").as_deref() {
            Ok("records") => ui.tab = Tab::Records,
            Ok("drawer") => ui.drawer = true,
            Ok("register") => ui.register = true,
            Ok("register_easy") => ui.reg_easy.start = true,
            Ok("debug") => ui.debug.m.open = true,
            Ok("doctor") => ui.doctor.start = true,
            _ => {}
        }
        let scripted = SCRIPT_VARS.iter().any(|k| std::env::var_os(k).is_some());
        let tex = Textures::threaded(backend.clone(), &cc.egui_ctx);
        let live = Live::from_env(&cc.egui_ctx);
        App { backend, worker, ui, tex, frames: 0, frame_log: frame_log::FrameLog::from_env(), scripted, live, screen: screen::Follower::none() }
    }

    pub fn fill_screen(mut self, follower: screen::Follower) -> App {
        self.screen = follower;
        self
    }

    fn flip_window(&mut self, ctx: &egui::Context, window: Option<u32>) {
        let Some(want) = screen::on_f11(self.screen.live(), self.screen.want()) else {
            eprintln!("화면 채우기: F11: 정한 크기의 창(SCREW_W, SCREW_H)이거나 X 서버에 잇지 못해 창의 모양을 바꾸지 않습니다");
            return;
        };
        self.screen.set_want(want);
        let _ = self.screen.tick(window, Instant::now());
        match want {
            screen::Want::Window => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
                self.place_window(ctx);
            }
            screen::Want::Full => ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false)),
        }
    }

    fn place_window(&self, ctx: &egui::Context) {
        let (size, pos) = screen::window_rect(self.screen.root_size());
        let ppp = Some(ctx.pixels_per_point()).filter(|p| p.is_finite() && *p > 0.0).unwrap_or(1.0);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(size[0], size[1]) / ppp));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(pos[0], pos[1]) / ppp));
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        let frame = self.frames + 1;
        if let Ok(spec) = std::env::var("SCREW_KEYS") {
            raw.events.extend(script_keys(&spec, frame));
        }
        if let Ok(spec) = std::env::var("SCREW_CLICKS") {
            raw.events.extend(script_clicks(&spec, frame));
        }
        raw.events.extend(self.live.take());
        if std::env::var_os("SCREW_KEY_LOG").is_some() {
            for e in &raw.events {
                if matches!(e, egui::Event::Key { .. } | egui::Event::WindowFocused(_)) {
                    eprintln!("키 기록: 화면 {frame} {:?} {e:?}", raw.time);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        let ctx = ui.ctx().clone();
        let window = frame.window_handle().ok().and_then(|h| screen::window_id(h.as_raw()));
        if self.screen.tick(window, t0) {
            self.place_window(&ctx);
        }
        self.frame_log.begin();
        let st = self.backend.state();
        let replies = self.worker.take();
        self.tex.begin_frame();
        for r in replies {
            deliver(&mut self.ui, r);
        }
        let mut acts = {
            let mut f = Frame { st: &st, backend: self.backend.as_ref(), tex: &mut self.tex, now: t0 };
            draw(ui, &mut self.ui, &mut f)
        };
        acts.extend(scripted(self.frames + 1));
        if std::mem::take(&mut self.ui.window_flips) % 2 == 1 {
            self.flip_window(&ctx, window);
        }
        for a in acts {
            self.worker.send(a);
        }
        self.frames += 1;
        self.frame_log.frame(self.frames, t0);
        shot(&ctx, self.frames);
        if steady(self.scripted, self.tex.is_threaded()) {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else {
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_millis());
            ctx.request_repaint_after(Duration::from_millis(loader::to_next_second(ms)));
            if let Some(d) = wake(&self.ui, Instant::now()) {
                ctx.request_repaint_after(d);
            }
        }
    }
}

fn deliver(s: &mut UiState, r: Reply) {
    if doctor::on_reply(s, &r) {
        return;
    }
    if register_easy::on_reply(s, &r) {
        return;
    }
    inspect::on_reply(s, &r);
    settings::on_reply(s, &r);
    register::on_reply(s, &r);
    debug::on_reply(s, &r);
    tuning::on_reply(s, &r);
    records::take_reply(s, r);
}

pub fn refused_while_busy(path: &str) -> bool {
    let p = path.split('?').next().unwrap_or(path);
    matches!(p, "/api/face" | "/api/face/delete" | "/api/unit/clear" | "/api/unit/new" | "/api/define/save" | "/api/define/count" | "/api/define/clear" | "/api/products/delete" | "/api/define/draft/camera" | "/api/define/draft/upload" | "/api/records/dir")
}

pub fn gate(acts: Vec<Action>, capturing: bool, drafting: bool) -> (Vec<Action>, Vec<Action>) {
    let (mut capture, mut draft) = (capturing, drafting);
    let (mut pass, mut refused) = (vec![], vec![]);
    for a in acts {
        let is_capture = inspect::is_capture(&a.path);
        if capture && (a.path == "/api/release" || a.path == "/api/capture/cancel") {
            continue;
        }
        if ((capture || draft) && refused_while_busy(&a.path)) || (draft && is_capture) {
            refused.push(a);
        } else {
            capture |= is_capture;
            draft |= register::model::is_draft(&a.path);
            pass.push(a);
        }
    }
    (pass, refused)
}

pub fn refusal(path: &str) -> Py {
    let text = if inspect::is_capture(path) { crate::inspector::CAPTURE_BUSY_TEXT } else { crate::inspector::BUSY_TEXT };
    Py::Dict(crate::pydict![("error", text)])
}

pub fn draw(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    let ctx = ui.ctx().clone();
    use frame_log::part;
    camera_lost::tick(&ctx, s, f.st, f.now);
    let (capturing, drafting) = (s.inspect.capturing, register::drafting(s));
    let mut acts = part("keys", || keys(&ctx, s, f.st));
    records::widgets::set_outline_offset(&ctx, if debug::is_open(s) { records::widgets::OUTLINE_OUT } else { records::widgets::OUTLINE_IN });
    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(theme::BG).inner_margin(theme::GAP)).show(ui, |ui| {
        if tuning::is_open(s) {
            acts.extend(part("tuning", || tuning::show(ui, s, f)));
            return;
        }
        if debug::is_open(s) {
            acts.extend(part("debug", || debug::show(ui, s, f)));
            return;
        }
        if register_easy::is_open(s) {
            acts.extend(part("register_easy", || register_easy::show(ui, s, f)));
            return;
        }
        acts.extend(part("top", || top_bar(ui, s, f)));
        ui.add_space(theme::GAP - ui.spacing().item_spacing.y);
        acts.extend(part("tab", || match s.tab {
            Tab::Inspect => inspect::show(ui, s, f),
            Tab::Records => records::show(ui, s, f),
        }));
    });
    if s.drawer {
        acts.extend(part("drawer", || settings::show(&ctx, s, f)));
    }
    if s.register {
        acts.extend(part("register", || register::show(&ctx, s, f)));
    }
    if doctor::is_open(s) {
        acts.extend(part("doctor", || doctor::show(&ctx, s, f)));
    } else {
        part("doctor_flow", || doctor_flow::show(&ctx, s, f));
    }
    part("camera_lost", || camera_lost::show(&ctx, s, f));
    if debug::take_request(&ctx) {
        acts.extend(settings::close(s, f.st));
        acts.extend(debug::open(s));
    }
    if tuning::take_request(&ctx) {
        acts.extend(settings::close(s, f.st));
        acts.extend(tuning::open_button(s, f.st));
    }
    let (asked, start) = (doctor::take_request(&ctx), std::mem::take(&mut s.doctor.start));
    if (asked || start) && doctor::entry(f.st).is_some() {
        acts.extend(settings::close(s, f.st));
        acts.extend(doctor::open(s, f.st));
        ctx.request_repaint();
    }
    if register_easy::take_request(&ctx) || std::mem::take(&mut s.reg_easy.start) {
        acts.extend(register_easy::open(s, f.st));
        ctx.request_repaint();
    }
    s.focus = focus_now(&ctx, s);
    s.focus_id = ctx.memory(|m| m.focused());
    let (mut acts, refused) = gate(acts, capturing, drafting);
    if !refused.is_empty() {
        ctx.request_repaint();
    }
    for action in refused {
        let body = refusal(&action.path);
        deliver(s, Reply { action, body });
    }
    acts.extend(settings::take_pending(s));
    acts.extend(records::take_pending(s));
    acts.extend(std::mem::take(&mut s.tune_pending));
    acts
}

fn top_bar(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    inspect::top_bar(ui, s, f)
}

fn focus_now(ctx: &egui::Context, s: &UiState) -> keys::Focus {
    keys::Focus {
        typing: ctx.text_edit_focused(),
        bar: settings::bar_focused(ctx).is_some(),
        field: debug::field_focused(&s.debug, ctx),
        ask: keys::ask_focus(records::widgets::confirm_buttons(ctx), ctx.memory(|m| m.focused())),
    }
}

pub fn where_of(s: &UiState, focus: keys::Focus, popup: bool) -> keys::Where {
    let dbg = debug::is_open(s);
    let pick = dbg && s.debug.m.pick_open;
    let ask = !dbg
        && ((s.register && s.reg.m.ask.is_some())
            || (s.drawer && s.settings.m.ask.is_some())
            || match s.tab {
                Tab::Inspect => s.inspect.ask.is_some(),
                Tab::Records => s.records.m.ask.is_some(),
            });
    keys::Where {
        ask,
        ask_on: focus.ask.filter(|_| ask),
        tabbed: false,
        chooser: if dbg { pick } else { (s.register && s.reg.m.path_open) || records_place(s) },
        folder: !dbg && !(s.register && s.reg.m.path_open) && records_place(s),
        debug: dbg,
        zoom: dbg && s.debug.m.zoom.is_some(),
        popup,
        photo: !dbg && s.tab == Tab::Inspect && s.inspect.photo.is_some(),
        register: s.register,
        drawer: s.drawer,
        typing: focus.typing || (dbg && !pick && focus.field),
        bar: focus.bar,
        records: s.tab == Tab::Records,
        button: false,
    }
}

fn records_place(s: &UiState) -> bool {
    s.tab == Tab::Records && records::place_open(s)
}

fn answer(s: &mut UiState, yes: bool, st: &Py) -> Vec<Action> {
    if s.register && s.reg.m.ask.is_some() {
        register::answer(s, yes);
        vec![]
    } else if s.drawer && s.settings.m.ask.is_some() {
        settings::answer(s, yes, st)
    } else if s.tab == Tab::Records {
        records::answer(s, yes, st)
    } else {
        inspect::answer(s, yes, st)
    }
}

fn f11_repeat(s: &mut UiState, repeat: bool) -> bool {
    let now = Instant::now();
    let held = keys::f11_held(repeat, s.last_f11.map(|t| now.saturating_duration_since(t)));
    s.last_f11 = Some(now);
    held
}

fn f11(s: &mut UiState, repeat: bool) {
    if !f11_repeat(s, repeat) {
        s.window_flips += 1;
    }
}

pub fn keys(ctx: &egui::Context, s: &mut UiState, st: &Py) -> Vec<Action> {
    let pressed = keys::pressed(ctx);
    if doctor::is_open(s) {
        let popup = egui::Popup::is_any_open(ctx);
        let mut acts = vec![];
        for p in &pressed {
            match p.key {
                keys::Key::Escape if !popup => acts.extend(doctor::close(s)),
                keys::Key::F11 => f11(s, p.repeat),
                _ => {}
            }
        }
        return acts;
    }
    if camera_lost::blocks(s) {
        for p in &pressed {
            match p.key {
                keys::Key::Escape if !p.repeat => camera_lost::close(s),
                keys::Key::F11 => f11(s, p.repeat),
                _ => {}
            }
        }
        keys::eat(ctx, &[keys::Key::Space, keys::Key::Enter, keys::Key::Tab]);
        return vec![];
    }
    if tuning::is_open(s) {
        let popup = egui::Popup::is_any_open(ctx);
        for p in &pressed {
            match p.key {
                keys::Key::Escape if !popup => tuning::close(s),
                keys::Key::F11 => f11(s, p.repeat),
                k => {
                    if let Some(b) = keys::bar_key(k).filter(|_| !p.combo) {
                        tuning::bar_key(s, b);
                    }
                }
            }
        }
        return vec![];
    }
    let escape = pressed.iter().any(|p| p.key == keys::Key::Escape);
    if register_easy::is_open(s) && !s.register {
        let focus = keys::focus_for(focus_now(ctx, s), s.focus, escape);
        register_easy::on_keys(ctx, s, &pressed, focus);
        return vec![];
    }
    let popup = egui::Popup::is_any_open(ctx);
    if keys::tab_closes_popup(&pressed, popup) {
        egui::Popup::close_all(ctx);
    }
    let mut acts = vec![];
    let mut eaten = vec![];
    let mut tabbed = false;
    let mut ask_to = None;
    for &p in &pressed {
        let focus = keys::focus_for(focus_now(ctx, s), s.focus, escape);
        let button = ctx.memory(|m| m.focused()).is_some() && !ctx.text_edit_focused();
        let w = keys::Where { tabbed, button, ..where_of(s, focus, popup) };
        tabbed |= p.key == keys::Key::Tab;
        if keys::swallow(&w, p.key, p.combo) {
            eaten.push(p.key);
        }
        let repeat = if p.key == keys::Key::F11 {
            f11_repeat(s, p.repeat)
        } else {
            p.repeat
        };
        let to = keys::route(&w, p.key, repeat, p.combo);
        if p.key == keys::Key::F11 && std::env::var_os("SCREW_KEY_LOG").is_some() {
            eprintln!("키 기록: F11 egui 누르고있음={} 본것={repeat} 조합={} → {to:?}", p.repeat, p.combo);
        }
        if keys::esc_keeps_focus(to, p.key) && ctx.memory(|m| m.focused()).is_none() {
            if let Some(id) = s.focus_id {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        }
        if w.ask && p.key == keys::Key::Tab && !p.combo {
            if let (Some(yes), Some((ok, cancel))) = (keys::ask_wrap(w.ask_on), records::widgets::confirm_buttons(ctx)) {
                ask_to = Some(if yes { ok } else { cancel });
            }
        }
        match to {
            keys::To::Nobody | keys::To::Field => {}
            keys::To::Ask(yes) => acts.extend(answer(s, yes, st)),
            keys::To::Chooser(nav) if debug::is_open(s) => debug::chooser_key(s, nav),
            keys::To::Chooser(nav) if records_place(s) && !(s.register && s.reg.m.path_open) => records::place_key(s, nav),
            keys::To::Chooser(nav) => register::chooser_key(s, nav),
            keys::To::CloseChooser if debug::is_open(s) => debug::chooser_close(s),
            keys::To::CloseChooser if records_place(s) && !(s.register && s.reg.m.path_open) => records::place_close(s),
            keys::To::CloseChooser => register::chooser_close(s),
            keys::To::Folder(w) => records::place_walk(s, w),
            keys::To::CloseRegister => register::close_by_key(s),
            keys::To::CloseDrawer => acts.extend(settings::close(s, st)),
            keys::To::Bar(k) => settings::bar_key(s, k),
            keys::To::Tab(t) => s.tab = t,
            keys::To::Inspect(cmd) => acts.extend(inspect::press(s, cmd, st)),
            keys::To::Records(k) => acts.extend(records::key(s, k, st)),
            keys::To::Debug(k) => debug::key(s, k),
            keys::To::ClosePhoto => s.inspect.photo = None,
            keys::To::Window => s.window_flips += 1,
        }
    }
    keys::eat(ctx, &eaten);
    if let Some(to) = keys::focus_fix(&pressed, popup) {
        let direction = match to {
            keys::Move::Stay => egui::FocusDirection::None,
            keys::Move::Next => egui::FocusDirection::Next,
            keys::Move::Previous => egui::FocusDirection::Previous,
        };
        ctx.memory_mut(|m| m.move_focus(direction));
    }
    if let Some(id) = ask_to {
        ctx.memory_mut(|m| {
            m.move_focus(egui::FocusDirection::None);
            m.request_focus(id);
        });
    }
    acts
}

fn scripted(frame: u64) -> Vec<Action> {
    let Ok(spec) = std::env::var("SCREW_ACTIONS") else { return vec![] };
    spec.split(',')
        .filter_map(|item| {
            let (n, path) = item.split_once(':')?;
            (n.trim().parse::<u64>().ok()? == frame).then(|| script_action(path.trim()))
        })
        .collect()
}

pub fn script_action(path: &str) -> Action {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let mut d = crate::store::Dict::default();
    for kv in q.split('&').filter(|kv| !kv.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        let val = v.parse::<i128>().map(Py::Int).unwrap_or_else(|_| Py::Str(v.to_string()));
        d.set(k, val);
    }
    Action::new(p, Py::Dict(d))
}

fn script_items(spec: &str, frame: u64) -> Vec<&str> {
    spec.split(',')
        .filter_map(|item| {
            let (n, v) = item.split_once(':')?;
            (n.trim().parse::<u64>().ok()? == frame).then_some(v.trim())
        })
        .collect()
}

pub fn script_keys(spec: &str, frame: u64) -> Vec<egui::Event> {
    script_items(spec, frame)
        .into_iter()
        .filter_map(egui::Key::from_name)
        .flat_map(|key| [true, false].map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }))
        .collect()
}

pub fn script_clicks(spec: &str, frame: u64) -> Vec<egui::Event> {
    let pos = |v: &str| {
        let (x, y) = v.split_once('x')?;
        Some(egui::pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let down = script_items(spec, frame).into_iter().filter_map(pos).flat_map(|p| [egui::Event::PointerMoved(p), button(p, true)]);
    let up = script_items(spec, frame.saturating_sub(1)).into_iter().filter_map(pos).map(|p| button(p, false));
    down.chain(up).collect()
}

pub const LIVE_CLICK_MS: u64 = 60;

pub fn live_plan(spec: &str) -> Vec<(u64, Vec<egui::Event>)> {
    let key = |key| [true, false].map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }).to_vec();
    let pos = |v: &str| {
        let (x, y) = v.split_once('x')?;
        Some(egui::pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let mut plan: Vec<(u64, Vec<egui::Event>)> = spec
        .split(',')
        .filter_map(|item| {
            let (n, v) = item.split_once(':')?;
            Some((n.trim().parse::<u64>().ok()?, v.trim()))
        })
        .flat_map(|(t, v)| match (egui::Key::from_name(v), pos(v)) {
            (Some(k), _) => vec![(t, key(k))],
            (None, Some(p)) => vec![(t, vec![egui::Event::PointerMoved(p), button(p, true)]), (t.saturating_add(LIVE_CLICK_MS), vec![button(p, false)])],
            (None, None) => vec![],
        })
        .collect();
    plan.sort_by_key(|(t, _)| *t);
    plan
}

pub fn live_wait(base_ms: u128, at_ms: u64, now_ms: u128) -> u64 {
    u64::try_from(base_ms.saturating_add(u128::from(at_ms)).saturating_sub(now_ms)).unwrap_or(u64::MAX)
}

#[derive(Default)]
struct Live {
    queue: Arc<Mutex<Vec<egui::Event>>>,
}

impl Live {
    fn from_env(ctx: &egui::Context) -> Live {
        let live = Live::default();
        let plan = live_plan(&std::env::var("SCREW_LIVE").unwrap_or_default());
        if plan.is_empty() {
            return live;
        }
        let unix_ms = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let base = std::env::var("SCREW_LIVE_T0").ok().and_then(|v| v.trim().parse::<u128>().ok()).unwrap_or_else(unix_ms);
        let (queue, ctx) = (live.queue.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("live".into()).spawn(move || {
            for (at, events) in plan {
                loop {
                    let wait = live_wait(base, at, unix_ms());
                    if wait == 0 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(wait.min(1000)));
                }
                lock(&queue).extend(events);
                frame_log::changed();
                println!("넣음 at={at} unix_ms={}", unix_ms());
                ctx.request_repaint();
            }
        });
        live
    }

    fn take(&self) -> Vec<egui::Event> {
        std::mem::take(&mut *lock(&self.queue))
    }
}

pub fn shot_plan(shots: Option<&str>, one: Option<&str>, one_frame: u64, frame: u64) -> Option<(String, bool)> {
    let plan: Vec<(u64, &str)> = match (shots, one) {
        (Some(spec), _) => spec.split(',').filter_map(|item| item.split_once(':')).filter_map(|(n, p)| Some((n.trim().parse().ok()?, p.trim()))).collect(),
        (None, Some(p)) => vec![(one_frame, p)],
        (None, None) => vec![],
    };
    let last = plan.iter().map(|(n, _)| *n).max()?;
    plan.iter().find(|(n, _)| *n == frame).map(|(n, p)| (p.to_string(), *n == last))
}

fn shot(ctx: &egui::Context, frames: u64) {
    let shots = std::env::var("SCREW_SHOTS").ok();
    let one = std::env::var("SCREW_SHOT").ok();
    let at: u64 = std::env::var("SCREW_SHOT_FRAME").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    let Some((path, is_last)) = shot_plan(shots.as_deref(), one.as_deref(), at, frames) else { return };
    let cb = egui::ScreenshotCallback::new(move |im: Arc<egui::ColorImage>| {
        let [w, h] = im.resolution();
        let rgb: Vec<u8> = im.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
        match image::RgbImage::from_raw(w as u32, h as u32, rgb).map(|b| b.save(&path)) {
            Some(Ok(())) => println!("창 그림 저장: {path} ({w}x{h})"),
            other => eprintln!("창 그림 저장 실패: {other:?}"),
        }
        if is_last && std::env::var("SCREW_SHOT_QUIT").is_ok() {
            unsafe { libc::_exit(0) };
        }
    });
    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
}

pub fn run_app(backend: Arc<dyn Backend>, title: &str) -> eframe::Result<()> {
    let given = |name: &str| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
    let mode = screen::window_mode(given("SCREW_W").as_deref(), given("SCREW_H").as_deref());
    let follower = if screen::follows(mode) { screen::Follower::open() } else { screen::Follower::none() };
    let size = screen::first_size(mode, follower.root_size());
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(size).with_position([0.0, 0.0]).with_decorations(false).with_title(title),
        ..Default::default()
    };
    eframe::run_native("screw-rs", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, backend).fill_screen(follower)))))
}
