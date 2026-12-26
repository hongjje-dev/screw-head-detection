//! 순서 안내 점검 창의 자리와 움직임의 셈을 보는 시험.

use super::super::doctor_flow_model::Tune;
use super::*;
use crate::doctor::flow::lens;
use crate::store::loads;

const SIZES: [(f32, f32); 6] = [(1920.0, 1080.0), (1280.0, 720.0), (1024.0, 600.0), (3440.0, 1440.0), (1366.0, 768.0), (1280.0, 1024.0)];

fn lay(w: f32, h: f32) -> Lay {
    popup_layout(Rect::from_min_size(Pos2::ZERO, vec2(w, h)))
}

const NONE: [usize; 5] = [0; 5];
const FOUR: [usize; 5] = [0, 0, 0, 0, 4];

#[test]
fn flow_side_rows_and_buttons_never_meet() {
    for (w, h) in SIZES {
        let l = lay(w, h);
        for subs in [NONE, [4, 0, 0, 0, 0], FOUR] {
            for (main, skip) in [(true, true), (true, false), (false, true), (false, false)] {
                let s = side_layout(&l, &subs, main, skip);
                assert!(s.rows.windows(2).all(|r| r[0].bg.bottom() < r[1].bg.top()), "{w}x{h}: 줄이 겹친다");
                assert!(s.rows.iter().all(|r| r.subs.iter().all(|y| r.bg.y_range().contains(*y))), "{w}x{h}");
                let last = s.rows.last().unwrap().bg.bottom();
                assert!(last < s.main.top() && last < s.skip.top(), "{w}x{h} {subs:?}: 줄이 버튼에 닿는다 ({last} {:?})", s.main);
                assert!(s.skip.height() >= 38.0 && s.main.height() >= 44.0, "{w}x{h}: 누르기에 작다");
                assert!(!skip || s.main.right() < s.skip.left());
                assert!(l.side.expand(0.5).contains_rect(s.main) && l.side.expand(0.5).contains_rect(s.skip) && l.side.expand(0.5).contains_rect(s.body), "{w}x{h}: {s:?}");
                assert!(!main || s.body.bottom() <= s.main.top());
            }
        }
    }
}

#[test]
fn flow_lens_fits_and_its_digits_can_be_read() {
    let mut forms = vec![];
    for (w, h) in SIZES {
        let l = lay(w, h);
        for (big, hints, main) in [(true, 1, true), (false, 2, false), (false, 3, false)] {
            let s = side_layout(&l, &NONE, main, true);
            let a = aperture_at(&l, s.body, big, hints);
            let bottom = a.hint + (hints - 1) as f32 * a.pitch + 8.0;
            assert!(bottom <= s.body.bottom() + 0.5, "{w}x{h} {big} {hints}: 글이 버튼에 닿는다 ({bottom} > {})", s.body.bottom());
            assert!(a.top >= s.body.top() && a.top + a.r * paint::lens_height(Which::Aperture, a.form) < a.hint - 6.0);
            assert!(a.caption.is_none_or(|y| y < a.top - 4.0));
            assert!(a.cx - 1.03 * a.r >= l.side.left() && a.cx + 1.42 * a.r <= l.side.right(), "{w}x{h}: 렌즈가 칸 밖이다 {a:?}");
            for d in ["4", "2.8", "2"] {
                assert!(paint::shown_digit(d, a.r));
            }
            assert!(a.r >= 60.0, "{w}x{h}: {a:?}");
            forms.push(a.form);
        }
        let s = side_layout(&l, &NONE, false, true);
        let q = loupe_rect(&l);
        assert!(q.bottom() <= s.skip.top() && q.top() > s.body.top() + 60.0, "{w}x{h}: {q:?}");
        let room = Rect::from_min_max(s.body.min, pos2(s.body.right(), q.top() - 24.0));
        let (form, r, cx, top) = focus_at(&l, room);
        assert!(r >= 40.0 && top >= room.top() && top + r * paint::lens_height(Which::Focus, form) <= room.bottom() + 0.5, "{w}x{h}: {form:?} {r}");
        assert!(cx + paint::NAME_X * r + 10.0 * l.f(17.0, 13.0) <= room.right() + 0.5, "{w}x{h}: 이름 글이 칸 밖이다");
    }
    assert!(forms.contains(&Form::Full) && forms.contains(&Form::Short), "큰 창은 렌즈 전체, 작은 창은 짧은 그림");
    let full = aperture_at(&lay(1920.0, 1080.0), side_layout(&lay(1920.0, 1080.0), &NONE, true, true).body, true, 1);
    assert_eq!(full.form, Form::Full);
    assert!((full.r - 160.0).abs() < 6.0, "정한 크기: {full:?}");
}

#[test]
fn flow_photo_stays_over_the_button() {
    for (w, h) in SIZES {
        let l = lay(w, h);
        let s = side_layout(&l, &NONE, false, true);
        let r = photo_rect(&l, s.body, 4.0 / 3.0);
        assert!(r.bottom() <= s.skip.top() - 4.0 && r.top() > s.body.top() && r.width() >= 180.0, "{w}x{h}: {r:?}");
        assert!((r.width() / r.height() - 4.0 / 3.0).abs() < 0.02);
        assert!(r.right() + STAND_W * l.k <= l.side.right() + 1.0, "{w}x{h}: 사진과 거치대가 칸 밖이다 {r:?}");
    }
}

#[test]
fn flow_loupe_stays_inside_the_photo() {
    for c in [None, Some([0.0, 0.0]), Some([1024.0, 768.0]), Some([500.0, 300.0])] {
        let uv = loupe_uv(c, 1024.0, 768.0, 560.0 / 156.0);
        assert!(uv.min.x >= 0.0 && uv.min.y >= 0.0 && uv.max.x <= 1.0001 && uv.max.y <= 1.0001, "{uv:?}");
        assert!((uv.width() * 1024.0 - 280.0).abs() < 0.01 && (uv.height() * 768.0 - 78.0).abs() < 0.01);
    }
    let mid = loupe_uv(Some([500.0, 300.0]), 1024.0, 768.0, 560.0 / 156.0).center();
    assert!((mid.x * 1024.0 - 500.0).abs() < 0.01 && (mid.y * 768.0 - 300.0).abs() < 0.01);
}

#[test]
fn flow_corner_arrows_never_cross() {
    let goal: Quad = [[0.0, 0.0], [100.0, 0.0], [100.0, 60.0], [0.0, 60.0]];
    let small: Quad = [[20.0, 15.0], [80.0, 15.0], [80.0, 45.0], [20.0, 45.0]];
    let turned: Quad = [small[2], small[3], small[0], small[1]];
    for live in [small, turned] {
        for (a, b) in pair(&live, &goal) {
            assert!((a[0] < 50.0) == (b[0] < 50.0) && (a[1] < 30.0) == (b[1] < 30.0), "{a:?} → {b:?}");
        }
    }
}

#[test]
fn flow_line_shrinks_then_drops_the_soft_parts() {
    let w = |a: f32, b: f32, c: f32| move |s: f32| (a * s, b * s, c * s);
    assert_eq!(fit_line(1000.0, 34.0, 18.0, w(5.0, 10.0, 5.0)), (34.0, true, true));
    let (s, pre, post) = fit_line(500.0, 34.0, 18.0, w(5.0, 10.0, 5.0));
    assert!(s < 34.0 && s >= 18.0 && pre && post);
    assert_eq!(fit_line(330.0, 34.0, 18.0, w(5.0, 10.0, 5.0)).2, false, "덧붙임부터 뺀다");
    assert_eq!(fit_line(210.0, 34.0, 18.0, w(5.0, 10.0, 5.0)), (21.0, false, false), "할 일만 남는다");
    assert_eq!(fit_line(10.0, 34.0, 18.0, w(5.0, 10.0, 5.0)), (18.0, false, false));
    assert_eq!(fit_line(340.0, 34.0, 18.0, w(0.0, 10.0, 0.0)).0, 34.0);
}

#[test]
fn flow_wanted_only_with_the_word_and_the_box() {
    let st = |set: &str| loads(&format!(r#"{{"settings": {set}, "product": {{"code": "PART-01"}}}}"#)).unwrap();
    let all = r#"{"setup_check": "on", "setup_flow": "guided", "size_guide": {"PART-01": [112, 84, 912, 684]}}"#;
    assert!(wanted(&st(all)));
    assert!(wanted(&st(&all.replace("\"on\"", "\"reference\""))));
    for (from, to) in [("guided", "on"), (r#""setup_flow": "guided", "#, ""), (r#""setup_check": "on", "#, ""), ("PART-01", "OTHER"), ("[112, 84, 912, 684]", "[112, 84]"), ("\"guided\"", "true")] {
        assert!(!wanted(&st(&all.replace(from, to))), "{from} → {to}");
    }
}

#[test]
fn flow_needle_and_bar_ease_and_rest() {
    let t = Instant::now();
    let mut m = Flow::default();
    m.cam = Cam { brightness: Some(50.0), fps: None };
    let mut a = step(&Anim::default(), &m, t);
    assert_eq!((a.needle, a.moving), (Some(50.0), false), "처음에는 그 자리에서 시작한다");
    m.cam.brightness = Some(100.0);
    let mut n = 0;
    let mut now = t;
    loop {
        now += motion::FRAME;
        let b = step(&a, &m, now);
        assert!(b.needle > a.needle && b.needle <= Some(100.0));
        (a, n) = (b, n + 1);
        if !a.moving {
            break;
        }
        assert!(n < 60, "2 초 안에 멈춘다");
    }
    assert!(n > 10 && a.needle == Some(100.0), "{n}");
    m.tune = Tune { bar_no: 1, ..Tune::default() };
    m.tune.bar.frac = 1.0;
    let one = step(&Anim { bar: (0, 0.9), ..a }, &m, now + motion::FRAME);
    assert_eq!(one.bar, (1, 0.0));
    let two = step(&one, &m, now + 2 * motion::FRAME);
    assert!(two.bar.1 > 0.0 && two.bar.1 < 0.5 && two.moving);
}

#[test]
fn flow_window_fades_after_closing_and_then_rests() {
    let mut s = UiState::default();
    assert!(wake(&s, Instant::now()).is_none(), "연 적이 없으면 깨우지 않는다");
    assert_eq!(open(&mut s, Mode::On).len(), 1);
    assert!(is_open(&s) && wake(&s, Instant::now()).is_some());
    close(&mut s);
    let t = s.doctor.flow.m.closed_at.unwrap();
    assert!(!is_open(&s) && fading(&s.doctor.flow.m, t + Duration::from_millis(100)));
    assert_eq!(wake(&s, t + Duration::from_millis(100)), Some(motion::FRAME));
    assert_eq!(wake(&s, t + Duration::from_millis(250)), None, "다 사라지면 쉰다");
}

#[test]
fn flow_track_places() {
    for (w, h) in SIZES {
        let pic = lay(w, h).pic;
        let t = paint::track(pic);
        assert!(t.x0 > pic.left() && t.x1 < pic.right() && t.y + 42.0 * t.k <= pic.bottom() + 0.5, "{w}x{h}: 밑의 글이 화면 밖이다");
        assert!((t.bright(0.0) - t.x0).abs() < 0.01 && (t.bright(paint::B_MAX) - t.x1).abs() < 0.01 && (t.bright(900.0) - t.x1).abs() < 0.01);
        assert!((t.bright(100.0) - (t.x0 + t.x1) / 2.0).abs() < 0.01, "목표 100 은 가운데다");
        assert!((t.focus(0.0) - t.x0).abs() < 0.01 && (t.focus(1.0) - t.x1).abs() < 0.01 && (t.focus(7.0) - t.x1).abs() < 0.01);
    }
}

#[test]
fn flow_trail_only_after_a_real_move() {
    assert!(paint::trail(None, 50.0).is_empty() && paint::trail(Some(55.0), 50.0).is_empty());
    let q = paint::trail(Some(100.0), 50.0);
    assert_eq!((q.len(), q[0]), (3, 100.0));
    assert!(q.windows(2).all(|w| w[1] < w[0]) && q[2] > 50.0);
}

#[test]
fn flow_lens_bands_follow_the_table() {
    let full = paint::bands(Which::Aperture, Form::Full);
    assert_eq!(full.len(), lens::BANDS.len());
    let sum: f64 = lens::BANDS.iter().map(|b| b.1).sum();
    assert!((paint::lens_height(Which::Aperture, Form::Full) as f64 - sum).abs() < 1e-5);
    for which in [Which::Aperture, Which::Focus] {
        let short = paint::bands(which, Form::Short);
        assert!(short.windows(2).all(|b| (b[0].2 - b[1].1).abs() < 1e-6), "띠 사이가 비지 않는다");
        let hot = if which == Which::Aperture { "aperture" } else { "focus" };
        let (a, b) = (short.iter().find(|b| b.0 == hot).unwrap(), full.iter().find(|b| b.0 == hot).unwrap());
        assert!(((a.2 - a.1) - (b.2 - b.1)).abs() < 1e-6, "밝힌 링은 짧은 그림에서도 온전하다");
        assert!(paint::lens_height(which, Form::Short) < 0.5 * paint::lens_height(which, Form::Full));
    }
    assert!(paint::too_small(90.0) && !paint::too_small(110.0));
    assert!(paint::shown_digit("11", 160.0) && !paint::shown_digit("11", 80.0));
}

#[test]
fn flow_lens_arrow_turns_the_way_of_the_ring() {
    assert_eq!(paint::spin_to(2.0, 4.0), Spin::One(lens::direction(2.0, 4.0).unwrap()));
    assert_ne!(paint::spin_to(2.0, 4.0), paint::spin_to(4.0, 2.0));
    assert_eq!(paint::spin_to(4.0, 4.0), Spin::No);
}
