//! 순서 안내 점검의 셈을 보는 시험. 만들어 낸 값을 쓴다.
//! 단계와 끝낼 조건, 놓기 판정, 밝기 맞추기, 조리개 권장, 렌즈 각도,
//! 초점 봉우리, 반사 영역, 기록 줄을 본다.

use super::super::rules::{self, HeightIn};
use super::super::scale::Fit;
use super::super::wide::tests::turned;
use super::super::{HEIGHT_FALLBACK_E, ITEMS};
use super::aperture::*;
use super::focus::{self, Focus, FocusState, Peak};
use super::glare::{self, glare};
use super::lens::{self, Turn};
use super::light::{self, Rise, bring};
use super::line::{FlowLine, last_aperture, steps};
use super::place::{LEAVE_PX, NEAR_PX, PlaceIn, Placed, place};
use super::*;
use crate::cv::Image;
use crate::face_match::num::apply;
use crate::store::pyjson::loads;
use crate::tuning_fit::{Limits, STEP_MAX_DB};
use crate::tuning_search::{Axis, Combo};
use std::time::{Duration, Instant};

const BOX: [f64; 4] = [112.0, 84.0, 912.0, 684.0];

fn py(s: &str) -> Py {
    loads(s).expect("JSON")
}

#[test]
fn flow_guided_only_with_key_check_and_box() {
    let (g, on) = (py(r#"{"PART-01": [112, 84, 912, 684]}"#), py("\"guided\""));
    assert_eq!(guided(Some("on"), &on, &g, "PART-01"), Some(BOX));
    assert_eq!(guided(Some("reference"), &on, &g, "PART-01"), Some(BOX));
    for v in ["null", "true", "1", "\"\"", "\"on\"", "\"Guided\"", "\"guided \"", "[\"guided\"]", "{\"guided\": true}"] {
        assert_eq!(guided(Some("on"), &py(v), &g, "PART-01"), None, "{v}");
    }
    for c in [None, Some(""), Some("old")] {
        assert_eq!(guided(c, &on, &g, "PART-01"), None, "{c:?}");
    }
    assert_eq!(guided(Some("on"), &on, &g, "PART-02"), None);
    assert_eq!(guided(Some("on"), &on, &Py::Null, "PART-01"), None);
    assert_eq!(guided(Some("on"), &on, &py(r#"{"PART-01": [112, 84, 912]}"#), "PART-01"), None);
}

#[test]
fn flow_steps_have_the_fixed_names() {
    assert_eq!(FLOW.map(FlowStep::name), ["준비 확인", "부품 놓기", "조리개", "초점", "밝기 자동 튜닝"]);
    assert_eq!(FLOW.map(FlowStep::key), ["prepare", "place", "aperture", "focus", "tune"]);
    assert_eq!(FLOW.map(FlowStep::by_hand), [false, true, true, true, false]);
    for (i, s) in FLOW.into_iter().enumerate() {
        assert_eq!((s.index(), FlowStep::from_key(s.key())), (i, Some(s)));
    }
    assert_eq!(FlowStep::from_key("glare"), None);
}

#[test]
fn flow_lit_is_first_todo() {
    let all = [Mark::Todo, Mark::Done, Mark::Skipped];
    for n in 0..243usize {
        let m: Marks = std::array::from_fn(|i| all[n / 3usize.pow(i as u32) % 3]);
        match lit(&m) {
            Some(s) => assert!(m[s.index()] == Mark::Todo && m[..s.index()].iter().all(|x| *x != Mark::Todo), "{m:?}"),
            None => assert!(m.iter().all(|x| *x != Mark::Todo), "{m:?}"),
        }
    }
    let mut m = [Mark::Done, Mark::Done, Mark::Skipped, Mark::Done, Mark::Todo];
    assert_eq!(lit(&m), Some(FlowStep::Tune));
    m[1] = Mark::Todo;
    assert_eq!(lit(&m), Some(FlowStep::Place));
    m[1] = Mark::Done;
    assert_eq!(lit(&m), Some(FlowStep::Tune), "조리개와 초점은 그대로");
    assert_eq!(lit(&Marks::default()), Some(FlowStep::Prepare));
}

#[test]
fn flow_prepare_red_blocks_yellow_passes_grey_waits() {
    let of = |l: [Light; 6]| -> Vec<(Item, Verdict)> { ITEMS.into_iter().zip(l).map(|(i, l)| (i, Verdict::of(l, i.key(), None))).collect() };
    use Light::*;
    let rows = prepare_rows(&of([Green, Yellow, Red, Grey, Green, Red]));
    assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), ["카메라", "저장 공간", "등록된 부품", "검사 프로그램"]);
    assert_eq!(rows.iter().map(|r| r.1.light).collect::<Vec<_>>(), [Green, Grey, Red, Yellow]);
    let ask = |l| prepare(&prepare_rows(&of(l)));
    assert_eq!(ask([Green; 6]), Prepare::Pass);
    assert_eq!(ask([Green, Yellow, Green, Yellow, Yellow, Green]), Prepare::Pass, "노랑은 지나간다");
    assert_eq!(ask([Green, Green, Green, Green, Green, Red]), Prepare::Pass, "시계는 줄이 없다");
    assert_eq!(ask([Green, Green, Green, Grey, Green, Green]), Prepare::Wait);
    assert_eq!(ask([Grey, Green, Red, Green, Green, Green]), Prepare::Blocked(2), "빨강이 기다림보다 먼저다");
    assert_eq!(ask([Red, Green, Red, Red, Green, Green]), Prepare::Blocked(0));
    assert_eq!(ask([Green, Red, Green, Green, Green, Green]), Prepare::Blocked(3));
    let why = |m, b| prepare_rows(&of([Green, m, Green, Green, b, Green]))[3].1.reason.clone();
    assert_eq!((why(Green, Yellow), why(Yellow, Yellow), why(Red, Yellow), why(Yellow, Green)), ("board".into(), "model".into(), "model".into(), "model".into()));
    assert_eq!(prepare(&prepare_rows(&[])), Prepare::Wait);
}

#[test]
fn flow_can_finish_allows_skips_but_not_prepare() {
    use Mark::*;
    let good = [Done; 5];
    assert!(can_finish(Light::Green, Light::Green, &good) && can_finish(Light::Green, Light::Yellow, &good));
    assert!(can_finish(Light::Green, Light::Green, &[Done, Skipped, Skipped, Skipped, Skipped]));
    assert!(!can_finish(Light::Green, Light::Green, &[Skipped, Done, Done, Done, Done]));
    for i in 0..5 {
        let mut m = good;
        m[i] = Todo;
        assert!(!can_finish(Light::Green, Light::Green, &m), "{i}");
    }
    for l in [Light::Yellow, Light::Red, Light::Grey] {
        assert!(!can_finish(l, Light::Green, &good), "카메라 {l:?}");
    }
    for l in [Light::Red, Light::Grey] {
        assert!(!can_finish(Light::Green, l, &good), "저장 {l:?}");
    }
}

fn fit_at(deg: f64, e: f64, dx: f64, dy: f64) -> Fit {
    let c = [(BOX[0] + BOX[2]) / 2.0, (BOX[1] + BOX[3]) / 2.0];
    let p = apply(&turned(deg, e, 0.0, 0.0), c);
    Fit { e, angle: deg.rem_euclid(360.0), rms: 0.0, n: 6, t: turned(deg, e, c[0] + dx - p[0], c[1] + dy - p[1]) }
}

fn own(f: &Fit, found: usize, was_in: bool) -> place::Place {
    let h = rules::height(&HeightIn { face: Some(3), sure: true, found, expected: 6, e: Some(f.e), ref_e: None });
    place(&PlaceIn { bx: &BOX, height: &h.v, target: h.target, sure: Some(3), found, expected: 6, own: Some(f), wide: None, frame_w: 1024.0, was_in })
}

fn unsure(wide: Option<&Fit>) -> place::Place {
    let h = rules::height(&HeightIn { face: None, sure: false, found: 0, expected: 0, e: None, ref_e: None });
    place(&PlaceIn { bx: &BOX, height: &h.v, target: h.target, sure: None, found: 6, expected: 6, own: None, wide, frame_w: 1024.0, was_in: false })
}

const E: f64 = HEIGHT_FALLBACK_E;

#[test]
fn place_in_needs_own_fit_height_and_all_screws() {
    let good = fit_at(0.0, E, 0.0, 0.0);
    let p = own(&good, 6, false);
    assert_eq!(p.placed, Placed::In);
    assert!(p.off.unwrap() < 1e-6 && p.goal == frame_goal());
    assert_eq!(own(&good, 5, false).placed, Placed::NotAll);
    let h = Verdict::green(Some(E));
    let none = PlaceIn { bx: &BOX, height: &h, target: E, sure: Some(3), found: 0, expected: 0, own: Some(&good), wide: None, frame_w: 1024.0, was_in: false };
    assert_eq!(place(&none).placed, Placed::NotAll);
    assert_eq!(own(&fit_at(0.0, E - 0.049, 0.0, 0.0), 6, false).placed, Placed::In);
    assert_eq!(own(&fit_at(0.0, E - 0.051, 0.0, 0.0), 6, false).placed, Placed::Small);
    assert_eq!(own(&fit_at(0.0, E + 0.051, 0.0, 0.0), 6, false).placed, Placed::Big);
    assert_eq!(own(&fit_at(0.0, 0.85, 90.0, 0.0), 6, false).placed, Placed::Small);
    assert_eq!(own(&fit_at(30.0, E, 90.0, 0.0), 6, false).placed, Placed::Turn);
    assert_eq!(own(&fit_at(30.0, 1.15, 0.0, 0.0), 5, false).placed, Placed::Big);
    let v = Verdict::of(Light::Grey, "other_face", None);
    let other = PlaceIn { bx: &BOX, height: &v, target: E, sure: Some(1), found: 5, expected: 5, own: None, wide: Some(&good), frame_w: 1024.0, was_in: false };
    assert_eq!((place(&other).placed, place(&other).live), (Placed::OtherFace, None));
    assert_eq!(place(&PlaceIn { sure: Some(3), wide: None, ..other }).placed, Placed::NotAll);
    assert_eq!((unsure(None).placed, unsure(None).off), (Placed::None, None));
}

fn frame_goal() -> crate::doctor::frame::Quad {
    crate::doctor::frame::no_fit(&BOX, E)
}

#[test]
fn place_40_in_55_out() {
    assert_eq!((NEAR_PX, LEAVE_PX), (40.0, 55.0));
    let at = |d: f64, was_in: bool| own(&fit_at(0.0, E, d, 0.0), 6, was_in).placed;
    assert_eq!(at(39.5, false), Placed::In);
    let Placed::Shift { dx, dy } = at(40.5, false) else { panic!("{:?}", at(40.5, false)) };
    assert!((dx + 40.5).abs() < 1e-6 && dy.abs() < 1e-6, "부품을 왼쪽으로 옮긴다: {dx} {dy}");
    assert_eq!(at(54.5, true), Placed::In);
    assert!(matches!(at(55.5, true), Placed::Shift { .. }));
    let f = fit_at(0.0, E, 0.0, 79.0);
    let h = Verdict::green(Some(E));
    let i = PlaceIn { bx: &BOX, height: &h, target: E, sure: Some(3), found: 6, expected: 6, own: Some(&f), wide: None, frame_w: 2048.0, was_in: false };
    assert_eq!(place(&i).placed, Placed::In);
    assert!(matches!(place(&PlaceIn { frame_w: 1024.0, ..i }).placed, Placed::Shift { .. }));
    let p = own(&fit_at(8.0, E, 3.0, 0.0), 6, false);
    assert!(p.off.unwrap() > 60.0);
    assert_eq!(p.placed, Placed::Turn);
    assert!(matches!(own(&fit_at(3.0, E, 90.0, 0.0), 6, false).placed, Placed::Shift { .. }));
}

#[test]
fn place_keys_read_back() {
    for p in [Placed::None, Placed::OtherFace, Placed::Turn, Placed::Shift { dx: 3.0, dy: -4.0 }, Placed::Small, Placed::Big, Placed::NotAll, Placed::In] {
        assert_eq!(Placed::of(p.key(), 3.0, -4.0), Some(p));
    }
    assert_eq!(Placed::of("", 0.0, 0.0), None);
}

fn lim() -> Limits {
    Limits { exposures: vec![8333.0, 16667.0, 33333.0], gain: Axis { lo: 0.0, hi: 18.0, inc: 0.0 }, gain_soft: 12.0, gamma: 0.9 }
}

const NOW: Combo = Combo { exposure_us: 12_000.0, gain_db: 4.0, gamma: 0.9 };

fn scene(at_now: f64, stops: f64) -> impl Fn(&Combo) -> f64 {
    move |c| (at_now * 10f64.powf((light::exposure_db(c.exposure_us, NOW.exposure_us) + c.gain_db - NOW.gain_db - STOP_DB * stops) / 20.0 * 0.45)).min(255.0)
}

fn lit_up(s: &dyn Fn(&Combo) -> f64) -> (light::Light, usize) {
    let mut n = 0;
    let l = bring::<()>(&NOW, &lim(), &mut |c| {
        n += 1;
        Ok((*c, s(c)))
    });
    (l.unwrap(), n)
}

#[test]
fn light_day_and_evening_from_a_made_up_table() {
    let day = scene(90.0, 0.0);
    for (e, g, b) in [(3_000.0, 6.0, 55.0), (8_333.0, 9.0, 100.0), (33_333.0, 3.0, 130.0), (16_667.0, 0.0, 80.0)] {
        let got = day(&Combo { exposure_us: e, gain_db: g, gamma: 0.9 });
        assert!((got / b - 1.0).abs() < 0.10, "{e} {g}: 흉내 {got:.1} 만들어 낸 표 {b}");
    }
    let s = light::start(&NOW, &lim());
    assert!(s.exposure_us == 16_667.0 && (s.gain_db - 1.146).abs() < 0.01, "{s:?}");
    assert_eq!(light::start(&Combo { gain_db: 12.0, ..NOW }, &lim()).exposure_us, 33_333.0);
    assert_eq!(light::start(&Combo { exposure_us: 100.0, gain_db: 0.0, gamma: 1.0 }, &lim()), Combo { exposure_us: 100.0, gain_db: 0.0, gamma: 0.9 });
    let (l, n) = lit_up(&day);
    assert!(l.reached && l.ok() && !l.stuck && n <= 2, "{l:?} {n}");
    assert!((left_db(&l.combo, &lim()) - 21.9).abs() < 2.0, "{l:?}");
    let (l, n) = lit_up(&scene(39.0, 0.0));
    assert!(l.reached && n <= light::ROUNDS, "{l:?} {n}");
    let left = left_db(&l.combo, &lim());
    assert!(left > 2.0 && left < STOP_DB, "{left} {l:?}");
    let (l, _) = lit_up(&scene(16.0, 0.0));
    assert!(!l.reached && l.stuck && !l.ok(), "{l:?}");
    assert_eq!((l.combo.exposure_us, l.combo.gain_db), (33_333.0, 18.0));
    let (l, _) = lit_up(&|_| 250.0);
    assert!(!l.reached && l.stuck && l.ok(), "{l:?}");
}

#[test]
fn light_leaves_the_reported_values_on_the_camera() {
    let seen = std::cell::RefCell::new(vec![]);
    let l = bring::<()>(&NOW, &lim(), &mut |c| {
        seen.borrow_mut().push(*c);
        Ok((*c, [60.0, 92.0, 70.0, 60.0, 65.0, 91.0][seen.borrow().len() - 1]))
    })
    .unwrap();
    let seen = seen.into_inner();
    assert_eq!(seen.len(), light::ROUNDS + 1);
    assert_eq!((seen[5], l.combo, l.brightness, l.reached), (seen[1], seen[1], 91.0, false));
    assert_eq!(bring(&NOW, &lim(), &mut |_| Err("끊김")), Err("끊김"));
    let mut n = 0;
    let l = bring::<()>(&NOW, &lim(), &mut |c| {
        n += 1;
        let got = Combo { exposure_us: c.exposure_us.min(16_667.0), gain_db: c.gain_db.min(8.0), ..*c };
        Ok((got, 50.0))
    })
    .unwrap();
    assert!(l.stuck && !l.ok() && n <= light::ROUNDS, "{l:?} {n}");
    assert!(light::fine(94.0, true) && light::fine(106.0, true));
    assert!(!light::fine(93.9, true) && !light::fine(106.1, true) && !light::fine(100.0, false));
    assert!(light::Light::as_is(NOW, 95.0).reached && !light::Light::as_is(NOW, 90.0).reached);
}

#[test]
fn light_retry_needs_15_percent() {
    assert!(light::retry(46.0, 40.0) && !light::retry(45.9, 40.0) && !light::retry(30.0, 40.0));
    assert!(!light::retry(1.0, 0.0) && !light::retry(1.5, 1.0) && light::retry(3.0, 1.0));
    assert!(!light::retry(f64::NAN, 40.0));
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let mut r = Rise::new(40.0, Duration::ZERO);
    assert!((0..100).all(|i| !r.push(40.0 + f64::from(i % 5), at(u64::from(i as u32) * 250))));
    assert!(r.push(50.0, at(30_000)));
    assert!((0..100).all(|i| !r.push(50.0 + f64::from(i % 7), at(31_000 + u64::from(i as u32) * 250))));
    assert!(r.push(58.0, at(60_000)));
    let mut r = Rise::new(40.0, Duration::from_secs(2));
    assert!(!r.push(50.0, at(0)) && !r.push(50.0, at(1_500)) && !r.push(41.0, at(1_900)));
    assert!(!r.push(50.0, at(2_000)) && !r.push(50.0, at(3_900)));
    assert!(r.push(51.0, at(4_000)));
}

fn advise(at_f2: f64, ring: f64, believed: f64) -> Advice {
    let (l, _) = lit_up(&scene(at_f2, need_db(2.0, ring) / STOP_DB));
    recommend(&l, &lim(), believed)
}

#[test]
fn aperture_day_4_evening_2_8() {
    assert_eq!(advise(90.0, 2.0, 2.0), Advice::Set { n: 4.0, low: false });
    assert_eq!(advise(39.0, 2.0, 2.0), Advice::Set { n: 2.8, low: true });
    assert_eq!(advise(31.0, 2.0, 2.0), Advice::Set { n: 2.0, low: true });
    assert_eq!(advise(16.0, 2.0, 2.0), Advice::MoreLight);
    for (b, n) in [(90.0, 4.0), (39.0, 2.8), (31.0, 2.0)] {
        assert!(lit_up(&scene(b, need_db(2.0, n) / STOP_DB)).0.ok(), "{b} {n}");
    }
    assert_eq!(recommend(&lit_up(&|_| 250.0).0, &lim(), 2.0), Advice::Set { n: 4.0, low: false });
}

#[test]
fn aperture_second_check_with_ring_at_4_stays_4() {
    assert_eq!(advise(90.0, 4.0, ring_now(None, Some(4.0))), Advice::Set { n: 4.0, low: false });
    assert_eq!(advise(90.0, 4.0, ring_now(None, None)), Advice::Set { n: 2.8, low: true });
    for ring in [5.6, 8.0, 11.0] {
        assert!(matches!(advise(90.0, ring, ring), Advice::Set { n: 4.0, .. }), "{ring}");
    }
    assert_eq!(advise(39.0, 4.0, 4.0), Advice::Set { n: 2.8, low: true });
    assert_eq!((ring_now(Some(2.8), Some(4.0)), ring_now(Some(3.0), Some(4.0)), ring_now(None, Some(9.0))), (2.8, 4.0, 2.0));
}

#[test]
fn aperture_never_below_2() {
    for ring in RING {
        for b in [5.0, 16.0, 31.0, 39.0, 60.0, 90.0, 200.0] {
            if let Advice::Set { n, .. } = advise(b, ring, ring) {
                assert!(RING.contains(&n), "{ring} {b}: {n}");
            }
        }
    }
    assert_eq!(RING.map(open_one), [None, Some(2.0), Some(2.8), Some(4.0), Some(5.6), Some(8.0)]);
    assert_eq!((lower(2.0), lower(2.8), open_one(3.0)), (Advice::MoreLight, Advice::Set { n: 2.0, low: true }, None));
    assert_eq!((dark_ring(Some(4.0)), dark_ring(Some(2.0)), dark_ring(None), dark_ring(Some(3.3))), (Some((4.0, 2.8)), None, None, None));
    assert_eq!(RING.map(text), ["2", "2.8", "4", "5.6", "8", "11"]);
    assert_eq!(RING.map(particle), ["를", "을", "를", "을", "을", "을"]);
    assert!((need_db(2.0, 4.0) - 12.04).abs() < 1e-9 && (need_db(4.0, 2.8) + 6.02).abs() < 1e-9);
    assert!((left_db(&NOW, &lim()) - 22.87).abs() < 0.01);
    assert!(STEP_MAX_DB > STOP_DB);
}

#[test]
fn lens_number_order_and_ticks() {
    assert_eq!(lens::DIGITS.map(|d| d.text), ["C", "11", "8", "5.6", "4", "2.8", "2"]);
    for d in lens::DIGITS {
        assert_eq!(d.n.map(text), (d.text != "C").then(|| d.text.to_string()));
    }
    for ring in RING {
        let at = lens::digits(ring);
        assert!(at.windows(2).all(|p| p[0].num < p[1].num && p[0].tick < p[1].tick), "왼쪽부터 {ring}");
        assert!(at.iter().all(|d| d.num.abs() < 90.0 && d.tick.abs() < 90.0), "보이는 쪽에 있다 {ring}");
    }
    assert_eq!(lens::DIGITS.map(|d| d.tick > d.num), [true, true, true, false, false, false, false]);
    let l = lens::leader(&lens::DIGITS[6]);
    assert!((l[0][0] - 23.1f64.to_radians().sin()).abs() < 1e-12 && (l[3][0] - 7.4f64.to_radians().sin()).abs() < 1e-12);
    assert!(l.windows(2).all(|p| p[0][1] > p[1][1]));
    assert!((lens::BANDS.iter().map(|b| b.1).sum::<f64>() - 1.96).abs() < 1e-9);
}

#[test]
fn lens_2_to_4_right_4_to_2_8_left() {
    assert_eq!(lens::direction(2.0, 4.0), Some(Turn::Right));
    assert_eq!(lens::direction(2.0, 2.8), Some(Turn::Right));
    assert_eq!(lens::direction(4.0, 2.8), Some(Turn::Left));
    for a in RING {
        for b in RING {
            let want = if a == b { None } else if b > a { Some(Turn::Right) } else { Some(Turn::Left) };
            assert_eq!(lens::direction(a, b), want, "{a} {b}");
        }
    }
}

#[test]
fn lens_target_tick_on_white_line() {
    for n in RING {
        let hit: Vec<f64> = lens::digits(n).iter().filter(|d| (d.tick - lens::MARK).abs() < 1e-9).filter_map(|d| d.n).collect();
        assert_eq!(hit, [n]);
    }
    for (n, r) in [(2.0, 0.0), (2.8, 7.7), (4.0, 22.4), (5.6, 28.0), (8.0, 30.7), (11.0, 32.8), (3.0, 0.0)] {
        assert!((lens::rot(n) - r).abs() < 1e-9, "{n}");
    }
}

const BLUR: [(f64, f64); 5] = [(0.0, 280.0), (1.0, 80.0), (1.5, 35.0), (2.0, 15.0), (3.0, 1.0)];
const NOISES: [f64; 3] = [75.0, 150.0, 400.0];

fn clean_at(sigma: f64) -> f64 {
    let s = sigma.abs();
    if s <= 1.0 {
        return BLUR[0].1 * (BLUR[1].1 / BLUR[0].1).powf(s * s);
    }
    let i = BLUR.iter().rposition(|b| b.0 <= s).unwrap_or(0).min(BLUR.len() - 2);
    let ((a, x), (b, y)) = (BLUR[i], BLUR[i + 1]);
    x * (y / x).powf((s - a) / (b - a))
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        let mut u = || {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 40) as f64 / (1u64 << 24) as f64
        };
        (0..12).map(|_| u()).sum::<f64>() - 6.0
    }
}

struct Sim {
    peak: Peak,
    rng: Rng,
    noise: f64,
    t0: Instant,
    ms: u64,
    b: f64,
}

impl Sim {
    fn new(noise: f64, seed: u64) -> Sim {
        Sim { peak: Peak::new(), rng: Rng(seed.wrapping_mul(7919).wrapping_add(17)), noise, t0: Instant::now(), ms: 0, b: 95.0 }
    }

    fn now(&self) -> Instant {
        self.t0 + Duration::from_millis(self.ms)
    }

    fn shot(&mut self, x: f64) -> FocusState {
        self.ms += 250;
        let clean = (clean_at(x) + self.rng.next() * 0.02 * self.noise).max(0.0);
        let noise = self.noise * (1.0 + 0.03 * self.rng.next()) * self.b / 100.0;
        let f = Focus { score: clean * self.b / 100.0 + noise, noise, clean, brightness: self.b };
        self.peak.push(self.ms / 250, &f, self.now())
    }

    fn turn(&mut self, from: f64, to: f64) -> Vec<FocusState> {
        let n = ((to - from).abs() / 0.125).round() as i32;
        (1..=n).map(|i| self.shot(from + (to - from) * f64::from(i) / f64::from(n))).collect()
    }

    fn stay(&mut self, x: f64, secs: usize) -> Vec<FocusState> {
        (0..secs * 4).map(|_| self.shot(x)).collect()
    }
}

impl Sim {
    fn held_by(&mut self, x: f64, secs: usize) -> bool {
        (0..secs * 4).any(|_| self.shot(x) == FocusState::Held)
    }
}

#[test]
fn focus_still_noise_never_proves() {
    for x in [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0] {
        for noise in NOISES {
            for seed in 0..40 {
                let mut s = Sim::new(noise, seed);
                s.stay(x, 120);
                assert!(!s.peak.proven() && s.peak.state() == FocusState::Turning, "흐림 {x} 잡음 {noise} 씨앗 {seed}");
            }
        }
    }
}

#[test]
fn focus_wrong_way_first() {
    for noise in NOISES {
        for seed in 0..200 {
            let mut s = Sim::new(noise, seed);
            let tag = format!("잡음 {noise} 씨앗 {seed}");
            let way: Vec<FocusState> = [(1.5, 2.5), (2.5, 0.0), (0.0, -1.5)].into_iter().flat_map(|(a, b)| s.turn(a, b)).collect();
            assert!(!way.contains(&FocusState::Held) && s.peak.state() == FocusState::Passed && s.peak.proven(), "{tag}: {:?}", s.peak);
            let back = s.turn(-1.5, 0.0);
            assert!(!back.contains(&FocusState::Held), "{tag}");
            assert!(s.held_by(0.0, 12), "{tag}: {:?}", s.peak);
            assert!(s.peak.meter() > 0.9 && s.peak.best().unwrap() > 250.0, "{tag}");
        }
    }
}

#[test]
fn focus_following_the_words_ends_at_the_sharp_place() {
    for noise in NOISES {
        for speed in [0.5, 1.0, 2.0] {
            for seed in 0..60 {
                let mut s = Sim::new(noise, seed);
                let (mut x, mut way, mut speed) = (1.5, if seed % 2 == 0 { 1.0 } else { -1.0 }, speed);
                let mut last = FocusState::Waiting;
                loop {
                    let now = s.shot(x);
                    assert!(s.ms < 120_000, "2 분 안에 끝나지 않는다: 잡음 {noise} 빠르기 {speed} 씨앗 {seed} {:?}", s.peak);
                    match now {
                        FocusState::Held => break,
                        FocusState::AtBest => {}
                        _ => {
                            if now == FocusState::Passed && last != FocusState::Passed {
                                (way, speed) = (-way, f64::max(speed / 2.0, 0.25));
                            }
                            x += way * speed * 0.25;
                            if x.abs() > 3.0 {
                                (x, way) = (x.clamp(-3.0, 3.0), -way);
                            }
                        }
                    }
                    last = now;
                }
                assert!(x.abs() <= 0.4, "잡음 {noise} 빠르기 {speed} 씨앗 {seed}: 흐림 {x} 에서 체크");
            }
        }
    }
}

#[test]
fn focus_a_little_higher_is_the_same_peak() {
    let t0 = Instant::now();
    let mut k = 0;
    let mut give = |p: &mut Peak, clean: f64, n: usize| {
        for _ in 0..n {
            k += 1;
            p.push(k, &Focus { score: 0.0, noise: 60.0, clean, brightness: 95.0 }, t0 + Duration::from_millis(k * 250));
        }
        p.state()
    };
    let mut p = Peak::new();
    for v in [50.0, 200.0] {
        assert_eq!(give(&mut p, v, 4), FocusState::Turning);
    }
    assert_eq!(give(&mut p, 50.0, 4), FocusState::Passed);
    let mut same = p.clone();
    assert_eq!(give(&mut same, 200.0, 8), FocusState::AtBest);
    assert_eq!((give(&mut same, 215.0, 8), same.best(), same.proven()), (FocusState::AtBest, Some(215.0), true));
    assert_eq!(give(&mut same, 215.0, 8), FocusState::Held);
    assert_eq!((give(&mut same, 228.0, 4), same.best()), (FocusState::Held, Some(228.0)));
    assert_eq!((give(&mut same, 240.0, 20), same.proven()), (FocusState::Turning, false));
    assert_eq!((give(&mut p, 300.0, 20), p.proven()), (FocusState::Turning, false));
    assert_eq!(give(&mut p, 50.0, 4), FocusState::Passed);
}

#[test]
fn focus_hesitating_on_the_slope_does_not_tick_there() {
    for way in [&[1.2, 0.74, 0.95, 0.53][..], &[0.95, 1.25, 0.96, 1.25, 0.6]] {
        for step in [0.02, 0.05, 0.10, 0.20] {
            let mut n_fooled = 0;
            for seed in 0..100 {
                let mut s = Sim::new(75.0, seed);
                let tag = format!("{way:?} 걸음 {step} 씨앗 {seed}");
                let mut fooled = false;
                let mut go = |s: &mut Sim, a: f64, b: f64| {
                    let n = ((b - a).abs() / step).ceil() as i32;
                    for x in (1..=n).map(|i| a + (b - a) * f64::from(i) / f64::from(n)) {
                        assert!(s.shot(x) != FocusState::Held || x.abs() < 0.35, "{tag}: 흐림 {x} 를 지나며 체크");
                        fooled |= s.peak.proven() && x > 0.5;
                    }
                };
                way.windows(2).for_each(|w| go(&mut s, w[0], w[1]));
                let stop = way[way.len() - 1];
                assert!(!s.stay(stop, 10).contains(&FocusState::Held), "{tag}: {:?}", s.peak);
                go(&mut s, stop, -0.9);
                go(&mut s, -0.9, 0.0);
                n_fooled += usize::from(fooled);
                assert!(s.held_by(0.0, 12), "{tag}: {:?}", s.peak);
            }
            assert!(n_fooled > 50 || step > 0.05, "{way:?} 걸음 {step}: 낮은 곳을 꼭대기로 본 적이 있어야 시험이 된다 ({n_fooled})");
        }
    }
}

#[test]
fn focus_wrong_way_back_to_start_does_not_tick() {
    for noise in NOISES {
        for seed in 0..100 {
            let mut s = Sim::new(noise, seed);
            s.turn(1.0, 2.5);
            s.turn(2.5, 1.0);
            let all = s.stay(1.0, 60);
            assert!(!s.peak.proven() && !all.contains(&FocusState::Held), "잡음 {noise} 씨앗 {seed}: {:?}", s.peak);
        }
    }
}

#[test]
fn focus_start_sharp_needs_both_sides() {
    for noise in NOISES {
        for seed in 0..100 {
            let mut s = Sim::new(noise, seed);
            s.stay(0.0, 2);
            s.turn(0.0, 1.5);
            s.turn(1.5, 0.0);
            s.stay(0.0, 30);
            assert!(!s.peak.proven(), "잡음 {noise} 씨앗 {seed}: {:?}", s.peak);
            s.turn(0.0, -1.5);
            s.turn(-1.5, 0.0);
            assert!(s.held_by(0.0, 12), "잡음 {noise} 씨앗 {seed}: {:?}", s.peak);
        }
    }
}

fn at_best() -> Sim {
    let mut s = Sim::new(75.0, 1);
    s.turn(2.0, -1.0);
    s.turn(-1.0, 0.0);
    while s.peak.state() != FocusState::AtBest {
        assert!(s.ms < 60_000, "{:?}", s.peak);
        s.shot(0.0);
    }
    s
}

#[test]
fn focus_hold_is_three_seconds_and_a_fall_restarts_it() {
    let mut s = at_best();
    let from = s.ms;
    while s.shot(0.0) != FocusState::Held {
        assert!(s.ms - from < 10_000);
    }
    assert!((2_750..=3_250).contains(&(s.ms - from)), "{}", s.ms - from);
    assert_eq!(s.peak.waited(s.now()), 1.0);
    assert!(s.stay(1.0, 1).contains(&FocusState::Passed));
    assert_eq!(s.peak.waited(s.now()), 0.0);
    let mut s = at_best();
    assert!(!s.stay(0.0, 2).contains(&FocusState::Held));
    assert!(s.peak.waited(s.now()) > 0.5);
    s.stay(1.0, 1);
    assert_eq!(s.peak.state(), FocusState::Passed);
    assert!(!s.stay(0.0, 3).contains(&FocusState::Held));
    assert!(s.stay(0.0, 2).contains(&FocusState::Held));
    let mut s = at_best();
    s.stay(0.0, 2);
    let quiet = std::mem::replace(&mut s.noise, 200.0);
    s.shot(0.0);
    assert_eq!((s.peak.state(), s.peak.waited(s.now())), (FocusState::AtBest, 0.0));
    s.noise = quiet;
    assert!(!s.stay(0.0, 2).contains(&FocusState::Held));
    assert!(s.stay(0.0, 2).contains(&FocusState::Held));
    s.noise = 200.0;
    assert_eq!(s.shot(0.0), FocusState::Held);
    let mut s = at_best();
    s.stay(0.0, 2);
    s.ms += 2_000;
    assert_eq!(s.shot(0.0), FocusState::AtBest);
    assert!(s.peak.waited(s.now()) < 0.1);
}

#[test]
fn focus_hand_shadow_is_ignored() {
    let mut s = Sim::new(75.0, 3);
    s.turn(2.0, -1.0);
    let (best, state) = (s.peak.best(), s.peak.state());
    assert_eq!(state, FocusState::Passed);
    s.b = 70.0;
    for _ in 0..6 {
        assert_eq!((s.shot(0.0), s.peak.best()), (state, best));
    }
    s.b = 95.0;
    s.shot(-1.0);
    assert_eq!((s.peak.state(), s.peak.best()), (state, best));
    for i in 0..40 {
        s.b = if i % 2 == 0 { 60.0 } else { 75.0 };
        assert_eq!(s.shot(-1.0), state);
    }
    s.b = 70.0;
    let seen = s.stay(-1.0, 4);
    assert_eq!(seen[..7], [state; 7]);
    assert_eq!((s.peak.state(), s.peak.proven()), (FocusState::Turning, false));
    assert!(s.peak.best().unwrap() < best.unwrap());
}

#[test]
fn focus_same_frame_not_counted() {
    let t0 = Instant::now();
    let f = |clean: f64| Focus { score: 0.0, noise: 60.0, clean, brightness: 95.0 };
    let run = |step: u64| {
        let mut p = Peak::new();
        for i in 0..40u64 {
            p.push(1 + i * step, &f(100.0), t0 + Duration::from_millis(i * 100));
        }
        p.state()
    };
    assert_eq!((run(0), run(1)), (FocusState::Waiting, FocusState::Turning));
    let mut p = Peak::new();
    for k in 0..9 {
        p.push(k, &f(f64::NAN), t0);
    }
    assert_eq!((p.state(), p.meter(), p.best()), (FocusState::Waiting, 0.0, None));
}

#[test]
fn focus_measure_takes_the_noise_out() {
    let (w, h) = (256, 192);
    let picture = |amp: f64, seed: u64| {
        let mut r = Rng(seed);
        let bgr = (0..w * h)
            .flat_map(|i| {
                let base = if (i % w / 8 + i / w / 8) % 2 == 0 { 80.0 } else { 120.0 };
                [(base + amp * r.next()).clamp(0.0, 255.0) as u8; 3]
            })
            .collect();
        Image { w, h, bgr }
    };
    let clear = picture(0.0, 0);
    let a = focus::measure(&[&clear, &clear, &clear]).unwrap();
    assert!(a.noise == 0.0 && (a.score - crate::camera::focus_score(&clear).unwrap()).abs() < 1e-9, "{a:?}");
    assert!((a.clean - a.score / a.brightness * 100.0).abs() < 1e-9 && (a.brightness - 100.0).abs() < 1.0);
    let n = [picture(8.0, 1), picture(8.0, 2), picture(8.0, 3)];
    let b = focus::measure(&[&n[0], &n[1], &n[2]]).unwrap();
    assert!(b.score > 1.5 * a.score, "{a:?} {b:?}");
    assert!((b.clean / a.clean - 1.0).abs() < 0.05, "{a:?} {b:?}");
    assert_eq!(focus::measure(&[&clear]), None);
    assert_eq!(focus::measure(&[]), None);
    assert_eq!(focus::measure(&[&clear, &Image { w: 128, h: 96, bgr: vec![0; 128 * 96 * 3] }]), None);
    assert_eq!(focus::measure(&[&clear, &Image { w, h, bgr: vec![0; 10] }]), None);
    let dark = Image { w, h, bgr: vec![0; w * h * 3] };
    assert_eq!(focus::measure(&[&dark, &dark, &dark]).unwrap().clean, 0.0);
}

fn plain(w: usize, h: usize, v: u8) -> Image {
    Image { w, h, bgr: vec![v; w * h * 3] }
}

fn paint(img: &mut Image, x: std::ops::Range<usize>, y: std::ops::Range<usize>, bgr: [u8; 3]) {
    for y in y {
        for x in x.clone() {
            img.bgr[(y * img.w + x) * 3..][..3].copy_from_slice(&bgr);
        }
    }
}

#[test]
fn glare_white_frame_is_bounded() {
    let s = [[500.0, 300.0, 20.0], [5.0, 5.0, 20.0], [9000.0, -50.0, 20.0], [f64::NAN, 0.0, 20.0]];
    let t0 = Instant::now();
    let g = glare(&plain(2048, 1536, 255), &s).unwrap();
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    assert_eq!(g.areas, [vec![[0.0, 0.0], [2047.0, 0.0], [2047.0, 1535.0], [0.0, 1535.0]]]);
    assert_eq!(g.shares, [1.0, 1.0, 0.0, 0.0]);
    assert!(g.reach && g.white > 99.5 && g.white <= 100.0);
    assert_eq!(glare(&plain(1024, 768, 249), &s[..2]).unwrap(), glare::Glare { areas: vec![], shares: vec![0.0, 0.0], white: 0.0, reach: false });
    let mut many = plain(1024, 768, 0);
    for y in 0..19 {
        for x in 0..25 {
            paint(&mut many, x * 40..x * 40 + 21, y * 40..y * 40 + 21, [0, 0, 250]);
        }
    }
    let g = glare(&many, &[]).unwrap();
    assert_eq!((g.areas.len(), g.reach), (glare::AREAS_MAX, false));
    assert!((g.white - 475.0 * 400.0 / (1024.0 * 768.0) * 100.0).abs() < 1e-9, "{}", g.white);
    assert_eq!(glare(&Image { w: 10, h: 10, bgr: vec![255; 10] }, &[]), None);
    assert_eq!(glare(&Image { w: 0, h: 0, bgr: vec![] }, &[]), None);
}

#[test]
fn glare_joins_near_parts_and_drops_small_ones() {
    let two = |gap: usize, w: usize| {
        let mut i = plain(w, 200, 0);
        paint(&mut i, 50..70, 50..70, [255, 0, 0]);
        paint(&mut i, 70 + gap..90 + gap, 50..70, [0, 255, 0]);
        glare(&i, &[]).unwrap()
    };
    assert_eq!((two(8, 1024).areas.len(), two(9, 1024).areas.len()), (1, 2));
    assert_eq!(two(8, 1024).areas[0], [[50.0, 50.0], [97.0, 50.0], [97.0, 69.0], [50.0, 69.0]]);
    assert_eq!(two(9, 2048).areas.len(), 0);
    let cover = |from: usize| {
        let mut i = plain(400, 400, 0);
        paint(&mut i, from..400, 0..400, [255; 3]);
        glare(&i, &[[200.0, 200.0, 20.0]]).unwrap()
    };
    assert!(cover(200).reach && (cover(200).shares[0] - 0.5).abs() < 0.03);
    assert!(!cover(240).reach && cover(240).shares[0] > 0.02, "{:?}", cover(240).shares);
}

#[test]
fn flow_line_steps_and_last_aperture() {
    use Mark::*;
    let s = steps(&[Done, Skipped, Done, Todo, Done]);
    assert_eq!(s.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["prepare", "place", "aperture", "focus", "tune"]);
    assert_eq!(s.iter().map(|e| (e.light, e.reason.as_str())).collect::<Vec<_>>(), [(Light::Green, ""), (Light::Grey, "skipped"), (Light::Green, ""), (Light::Grey, ""), (Light::Green, "")]);
    let row = |product: &str, aperture: Option<f64>| {
        let flow = Some(FlowLine { flow: GUIDED.into(), aperture, ..FlowLine::default() });
        super::super::store::line_text(&super::super::store::CheckLine { product: product.into(), flow, ..Default::default() })
    };
    let old = r#"{"time":"2024-10-24 10:00:00","mode":"on","product":"PART-01"}"#.to_string();
    let log = [row("PART-01", Some(2.8)), row("PART-01", Some(4.0)), row("PART-02", Some(8.0)), row("PART-01", None), row("PART-01", Some(3.0)), old.clone(), "{깨진 줄".into(), String::new()].join("\n");
    assert_eq!(last_aperture(&log, "PART-01"), Some(4.0));
    assert_eq!(last_aperture(&log, "PART-02"), Some(8.0));
    assert_eq!((last_aperture(&log, "PART-03"), last_aperture(&old, "PART-01"), last_aperture("", "PART-01")), (None, None, None));
}
