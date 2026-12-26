//! 카메라 끊김 창의 그리기 셈을 보는 시험.
//! 창의 자리, 막대의 채움, 다른 창이 떠 있을 때를 본다.

use super::*;
use crate::store::loads;
use std::time::Duration;

fn screen(w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))
}

#[test]
fn cover_reads_every_other_window() {
    let plain = loads(r#"{"camera_ok": false}"#).unwrap();
    assert!(cover(&UiState::default(), &plain, false).clear(), "아무것도 없으면 뜰 수 있다");
    let none = Cover::default();
    let table: Vec<(&str, Box<dyn Fn(&mut UiState)>, Cover)> = vec![
        ("기록 탭", Box::new(|s| s.tab = Tab::Records), Cover { other_tab: true, ..none }),
        ("찍는 중", Box::new(|s| s.inspect.capturing = true), Cover { capturing: true, ..none }),
        ("찍은 뒤", Box::new(|s| s.inspect.after_capture = Some(inspect::view::AfterCapture { reply: Py::Null, frames: 0 })), Cover { after_capture: true, ..none }),
        ("묻는 창", Box::new(|s| s.inspect.ask = Some("물음".into())), Cover { ask: true, ..none }),
        ("크게 본 사진", Box::new(|s| s.inspect.photo = Some(inspect::view::PhotoBig { url: "/x".into(), caption: String::new() })), Cover { photo: true, ..none }),
        ("설정 서랍", Box::new(|s| s.drawer = true), Cover { drawer: true, ..none }),
        ("등록 창", Box::new(|s| s.register = true), Cover { register: true, ..none }),
        ("쉬운 등록", Box::new(|s| s.reg_easy.m.open = true), Cover { register_easy: true, ..none }),
        ("튜닝", Box::new(|s| s.tune.m.open = true), Cover { tuning: true, ..none }),
        ("한 화면 튜닝", Box::new(|s| s.tune.one.open = true), Cover { tuning: true, ..none }),
        ("설치 점검", Box::new(|s| s.doctor.m.open = true), Cover { doctor: true, ..none }),
        ("디버그", Box::new(|s| s.debug.m.open = true), Cover { debug: true, ..none }),
    ];
    for (name, set, want) in table {
        let mut s = UiState::default();
        set(&mut s);
        let got = cover(&s, &plain, false);
        assert_eq!(got, want, "{name}");
        assert!(!got.clear(), "{name}");
    }
    let s = UiState::default();
    assert_eq!(cover(&s, &plain, true), Cover { popup: true, ..none });
    assert_eq!(cover(&s, &loads(r#"{"holding": true}"#).unwrap(), false), Cover { holding: true, ..none });
    assert_eq!(cover(&s, &loads(r#"{"busy": true}"#).unwrap(), false), Cover { busy: true, ..none });
}

#[test]
fn layout_follows_the_picture_in_four_sizes() {
    for (w, h, size, k) in [(1920.0, 1080.0, (560.0, 366.0), 1.0), (1280.0, 720.0, (403.0, 264.0), 0.72), (1024.0, 600.0, (403.0, 264.0), 0.72), (3440.0, 1440.0, (700.0, 458.0), 1.25)] {
        let (r, l) = (screen(w, h), popup_layout(screen(w, h)));
        let what = format!("{w}x{h}");
        assert_eq!((l.popup.width(), l.popup.height()), size, "{what}");
        assert!((l.k - k).abs() < 1e-6 && (l.popup.center() - r.center()).length() <= 1.0, "{what}");
        let close = l.close(70.0);
        for (name, c) in [("제목", l.title), ("표시 있는 제목", l.title_marked), ("줄 글", l.line), ("줄 1", l.rows[0]), ("줄 3", l.rows[2]), ("막대", l.bar), ("초", l.under), ("닫기", close)] {
            assert!(l.popup.shrink(8.0).contains_rect(c) && c.is_positive(), "{what}: {name} {c:?}");
        }
        for pair in [l.title, l.line, l.rows[0], l.rows[1], l.rows[2], l.bar, l.under].windows(2) {
            assert!(pair[0].bottom() <= pair[1].top() + 1.0, "{what}: {pair:?}");
        }
        assert!(l.rows[2].bottom() < close.top(), "{what}: 닫기는 줄 밑에");
        assert!(l.title_marked.left() > l.head.x + l.head_r && l.name(0).left() > l.mark(0).x + l.mark_r, "{what}: 글은 표시 오른쪽");
        assert!(l.bar.height() >= 4.0 && l.bar.left() < l.usual_x && l.usual_x < l.bar.right(), "{what}");
        assert!((l.usual_x - l.bar.left() - 0.9 * l.bar.width()).abs() <= 1.0, "{what}: 눈금은 열에 아홉 자리");
    }
    let l = popup_layout(screen(1920.0, 1080.0));
    assert_eq!((l.popup.min, l.x0, l.x1), (pos2(680.0, 357.0), 712.0, 1208.0));
    assert_eq!((l.rows[0].top(), l.bar.top(), l.bar.height()), (481.0, 645.0, 7.0));
    assert_eq!(l.close(70.0), Rect::from_min_max(pos2(1076.0, 653.0), pos2(1208.0, 695.0)));
    assert_eq!(l.close(150.0).width(), 174.0);
    assert!(popup_layout(screen(300.0, 200.0)).popup.is_positive());
}

#[test]
fn light_stays_inside_the_filled_part() {
    let full = Rect::from_min_max(pos2(100.0, 10.0), pos2(300.0, 17.0));
    let mut centers = vec![];
    for ms in (0..1600).step_by(40) {
        let m = light(full, ms as f64, 40.0);
        assert!(m.vertices.iter().all(|v| full.contains(v.pos)), "{ms}");
        assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()));
        if let Some(v) = m.vertices.iter().max_by_key(|v| v.color.a()).filter(|v| v.color.a() > 200) {
            centers.push(v.pos.x);
        }
    }
    assert!(centers.len() > 20 && centers.windows(2).all(|w| w[1] >= w[0]) && centers[centers.len() - 1] - centers[0] > 150.0, "{centers:?}");
    assert!(light(Rect::from_min_max(full.min, pos2(100.0, 17.0)), 800.0, 40.0).vertices.is_empty(), "빈 막대");
}

#[test]
fn filled_part_reaches_the_end_only_when_back() {
    let r = Rect::from_min_max(pos2(100.0, 10.0), pos2(600.0, 17.0));
    let w = |at: f64, back: bool| filled(r, &Bar { at, back }).width();
    assert_eq!((w(0.0, false), w(0.5, false), w(0.5, true)), (0.0, 250.0, 250.0));
    assert_eq!((w(0.996, true), w(0.99, true), w(1.0, true)), (500.0, 495.0, 500.0));
    assert!(w(0.996, false) < 499.0, "기다리는 막대는 그대로");
    assert_eq!((w(-1.0, true), w(7.0, false)), (0.0, 500.0));
}

#[test]
fn no_camera_text_goes_when_the_picture_is_back() {
    let ctx = egui::Context::default();
    let now = Instant::now() + Duration::from_secs(3600);
    let (ok, lost) = (loads(r#"{"camera_ok": true}"#).unwrap(), loads(r#"{"camera_ok": false}"#).unwrap());
    let no_camera = crate::inspector::NO_CAMERA_TEXT;
    let after = |first: &Py, then: &Py, msg: &str| {
        let mut s = UiState::default();
        tick(&ctx, &mut s, first, now);
        s.inspect.msg = msg.into();
        tick(&ctx, &mut s, then, now + Duration::from_millis(40));
        s.inspect.msg
    };
    assert_eq!(after(&lost, &ok, no_camera), "", "돌아왔다");
    assert_eq!(after(&ok, &ok, no_camera), no_camera, "끊긴 것을 알기 전의 답은 보인다");
    assert_eq!(after(&lost, &lost, no_camera), no_camera);
    assert_eq!(after(&lost, &ok, "지우지 못했습니다"), "지우지 못했습니다");
}

#[test]
fn wake_is_set_before_the_popup_shows() {
    let ctx = egui::Context::default();
    let now = Instant::now() + Duration::from_secs(3600);
    let st = loads(r#"{"camera_ok": false, "camera_loss": {"step": "check", "down_ms": 0, "dark_ms": 200, "requests": 0, "start": false, "revive": true, "k": 1}}"#).unwrap();
    let mut s = UiState::default();
    tick(&ctx, &mut s, &st, now);
    assert!(!blocks(&s));
    assert_eq!(crate::gui::wake(&s, now), Some(Duration::from_millis(1300)));
    let later = now + Duration::from_millis(1300);
    tick(&ctx, &mut s, &st, later);
    assert!(blocks(&s));
    assert_eq!(crate::gui::wake(&s, later), Some(motion::FRAME));
    s.drawer = true;
    tick(&ctx, &mut s, &st, later);
    assert!(!blocks(&s));
    assert_eq!(crate::gui::wake(&s, later), None);
}
