//! 한 화면 튜닝의 규칙을 보는 시험.

use super::*;
use crate::store::loads;
use crate::tuning::{FEATURES, ROW_KEYS, Tuning, When};

fn t0() -> Instant {
    Instant::now()
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

pub fn saved() -> Tuning {
    let mut t = Tuning { name: "예시 튜닝".into(), values: vec![] };
    for (k, v) in [("ExposureAuto", "Off"), ("GainAuto", "Off"), ("BalanceWhiteAuto", "Continuous")] {
        t.set(k, FVal::text(v));
    }
    for (k, v) in [
        ("ExposureTime", 12000.0),
        ("Gain", 4.000020001),
        ("Gamma", 0.9000020001),
        ("BalanceRatio[Red]", 1.0),
        ("BalanceRatio[Green]", 1.200030001),
        ("BalanceRatio[Blue]", 1.550030001),
        ("BslBrightness", 0.0),
        ("BslContrast", 0.0),
        ("BslHue", 0.0),
        ("BslSaturation", 1.0),
        ("BlackLevel", 0.0),
        ("AcquisitionFrameRate", 20.0),
        ("Width", 1024.0),
        ("Height", 768.0),
    ] {
        t.set(k, FVal::Num(v));
    }
    for k in ["ReverseX", "ReverseY"] {
        t.set(k, FVal::Bool(false));
    }
    t.set("AcquisitionFrameRateEnable", FVal::Bool(true));
    t
}

pub fn view() -> TuneView {
    let live = saved();
    let readings = live
        .values
        .iter()
        .map(|(k, v)| {
            let f = tuning::feature(k).unwrap();
            let (min, max) = match k.as_str() {
                "ExposureTime" => (9.0, 1e7),
                "Gain" => (0.0, 48.0),
                "Gamma" => (0.0, 3.99998),
                _ => f.lim,
            };
            Reading { key: k.clone(), kind: Some(f.kind), readable: true, writable: true, value: v.num().or(match v {
                FVal::Bool(b) => Some(f64::from(u8::from(*b))),
                _ => None,
            }), text: v.as_text().map(str::to_string), min, max, inc: 0.0, entries: vec![] }
        })
        .collect();
    TuneView { readings, live: live.clone(), active: live, connected: true, ..TuneView::default() }
}

fn seen() -> Seen {
    seen_of(Some(&view()), Some(90.0))
}

fn up(o: One, m: Msg) -> (One, Vec<Action>) {
    update(o, m)
}

fn paths(a: &[Action]) -> Vec<&str> {
    a.iter().map(|a| a.path.as_str()).collect()
}

fn rep(o: One, path: &str, json: &str, now: Instant) -> One {
    let (o, a) = up(o, Msg::Reply { path: path.into(), body: loads(json).unwrap(), now });
    assert!(a.is_empty(), "답은 요청을 보내지 않는다: {:?}", paths(&a));
    o
}

const OK: &str = r#"{"ok": true}"#;
const STATE_IDLE: &str = r#"{"ok": true, "running": false, "phase": "idle", "done": 0, "total": 0, "outcome": null, "undo": false, "start": null, "steps": []}"#;
const CHECK: &str = r#"{"ok": true, "found": 4, "expected": 4, "missing": 0, "read": 3, "unread": 1, "clipped": 0.4, "w": 1024, "h": 768, "shapes": [], "undo": false}"#;

fn opened(now: Instant) -> One {
    let (o, a) = up(One::default(), Msg::Open);
    assert_eq!(paths(&a), [old::EASY_RELEASE, old::EASY_STATE, old::EASY_CHECK]);
    let o = rep(o, old::EASY_STATE, STATE_IDLE, now);
    let o = rep(o, old::EASY_CHECK, CHECK, now);
    let (o, a) = up(o, Msg::Tick { now, seen: seen() });
    assert!(a.is_empty());
    o
}

fn tick(o: One, now: Instant, seen: Seen) -> (One, Vec<Action>) {
    up(o, Msg::Tick { now, seen })
}

fn hand(o: One, key: &str, v: f64, now: Instant) -> (One, Vec<Action>) {
    let (mut o, a) = hand_out(o, key, v, now);
    for _ in &a {
        o = rep(o, SET, OK, now);
    }
    (o, a)
}

fn hand_out(o: One, key: &str, v: f64, now: Instant) -> (One, Vec<Action>) {
    up(o, Msg::Hand { key: key.into(), v: FVal::Num(v), auto_on: false, now })
}

#[test]
fn the_table_accounts_for_every_saved_value_once() {
    let mut drawn: Vec<&str> = GROUPS.iter().flat_map(|g| g.rows.iter().map(|r| r.key)).collect();
    drawn.push(SIZE_PAIR);
    let mut all: Vec<&str> = drawn.iter().chain(FOLDED.iter()).chain(HIDDEN.iter()).copied().collect();
    all.sort_unstable();
    let n = all.len();
    all.dedup();
    assert_eq!(all.len(), n, "두 번 나온 값이 있다");
    let mut writable: Vec<&str> = FEATURES.iter().filter(|f| f.when != When::Read).map(|f| f.key).collect();
    writable.sort_unstable();
    assert_eq!(all, writable, "그린 것 + 접은 것 + 그리지 않는 것 = 저장하는 값 37개");
    assert_eq!((drawn.len(), FOLDED.len(), HIDDEN.len(), n), (17, 3, 17, 37));
    let mut rows: Vec<&str> = drawn.iter().chain(FOLDED.iter()).copied().collect();
    rows.sort_unstable();
    let mut keys = ROW_KEYS.to_vec();
    keys.sort_unstable();
    assert_eq!(rows, keys);
    assert_eq!(GROUPS.iter().map(|g| g.title).collect::<Vec<_>>(), ["밝기", "색", "화질", "사진"]);
    let count = |k: RowKind| GROUPS.iter().flat_map(|g| g.rows.iter()).filter(|r| r.kind == k).count();
    assert_eq!((count(RowKind::Bar), count(RowKind::Check), count(RowKind::Text)), (BARS, 1, 4));
    assert_eq!(bar_defs().iter().map(|r| r.key).collect::<Vec<_>>(), tuning::BAR_KEYS, "journal 에 범위를 적는 막대와 같은 차례");
    assert!(GROUPS[3].rows.iter().all(|r| r.kind == RowKind::Text), "사진 묶음은 보기만 한다");
    assert!(GROUPS[0].big && GROUPS[1..].iter().all(|g| !g.big));
    assert_eq!((bar_index("Gain"), bar_index("BlackLevel"), bar_index("Width"), bar_index("BalanceWhiteAuto")), (Some(1), Some(10), None, None));
}

#[test]
fn names_are_the_feature_labels_but_two() {
    for r in GROUPS.iter().flat_map(|g| g.rows.iter()) {
        let label = tuning::feature(r.key).unwrap().label;
        match r.key {
            "BslBrightness" => assert_eq!((r.name, label), ("밝기 보정", "밝기"), "묶음 이름 밝기와 겹치지 않게"),
            "Width" => assert_eq!(r.name, "사진 크기"),
            _ => assert_eq!(r.name, label, "{}", r.key),
        }
    }
}

#[test]
fn bar_ranges_are_fixed_and_steps_are_fine() {
    let d = bar_defs();
    let get = |k: &str| **d.iter().find(|r| r.key == k).unwrap();
    assert_eq!((get("ExposureTime").lo, get("ExposureTime").hi, get("ExposureTime").log), (2000.0, 40000.0, true), "노출 2 ~ 40 ms, 로그 눈금");
    assert_eq!((get("Gain").lo, get("Gain").hi, get("Gain").step), (0.0, 18.0, 0.1));
    assert_eq!((get("Gamma").lo, get("Gamma").hi, get("Gamma").step), (0.4, 1.6, 0.01));
    for k in ["BalanceRatio[Red]", "BalanceRatio[Green]", "BalanceRatio[Blue]"] {
        assert_eq!((get(k).lo, get(k).hi, get(k).step), (0.5, 3.0, 0.01));
    }
    assert_eq!((get("BslSaturation").lo, get("BslSaturation").hi), (0.0, 2.0));
    assert_eq!((get("BslHue").lo, get("BslHue").hi, get("BslHue").step), (-180.0, 180.0, 1.0));
    assert_eq!((get("BslBrightness").lo, get("BslBrightness").hi, get("BslContrast").lo, get("BslContrast").hi), (-1.0, 1.0, -1.0, 1.0));
    assert_eq!((get("BlackLevel").lo, get("BlackLevel").hi, get("BlackLevel").step), (0.0, 64.0, 1.0));
    assert!(d.iter().all(|r| r.log == (r.key == "ExposureTime")));
}

#[test]
fn row_range_is_the_table_cut_to_the_camera() {
    let d = bar_defs();
    let gain = d[1];
    let r = |min: f64, max: f64| Reading { key: gain.key.into(), kind: Some(Kind::Float), readable: true, writable: true, value: Some(4.0), min, max, ..Reading::default() };
    assert_eq!(row_range(gain, None), Spec { min: 0.0, max: 18.0, step: 0.1, log: false });
    assert_eq!(row_range(gain, Some(&r(0.0, 48.0))), Spec { min: 0.0, max: 18.0, step: 0.1, log: false });
    assert_eq!(row_range(gain, Some(&r(1.0, 12.0))), Spec { min: 1.0, max: 12.0, step: 0.1, log: false });
    assert_eq!(row_range(gain, Some(&Reading { readable: false, ..r(1.0, 12.0) })).max, 18.0);
    assert_eq!(row_range(gain, Some(&r(f64::NAN, 12.0))).max, 18.0);
    assert_eq!(row_range(gain, Some(&r(30.0, 48.0))), Spec { min: 0.0, max: 18.0, step: 0.1, log: false });
    let s = row_range(d[0], None);
    assert_eq!((s.min, s.max, s.log, s.step), (2000.0, 40000.0, true, 1.0));
    assert_eq!((bar_pos(&s, 100.0), bar_pos(&s, 2000.0), bar_pos(&s, 40000.0), bar_pos(&s, 1e6), bar_pos(&s, f64::NAN)), (0.0, 0.0, 1.0, 1.0, 0.0));
    assert!((bar_pos(&s, (2000.0f64 * 40000.0).sqrt()) - 0.5).abs() < 1e-9);
    let g = row_range(gain, None);
    assert_eq!((bar_pos(&g, -3.0), bar_pos(&g, 9.0), bar_pos(&g, 30.0)), (0.0, 0.5, 1.0));
    let px = |s: &Spec, a: f64, b: f64| (bar_pos(s, b) - bar_pos(s, a)) * 308.0;
    assert!(px(&s, 12000.0, 16667.0) > 33.0 && px(&g, 4.0, 1.2) < -47.0 && px(&g, 1.2, 4.6) > 58.0);
}

#[test]
fn numbers_are_plain() {
    let n = |k: &str, x: f64| plain_text(k, &FVal::Num(x));
    assert_eq!(n("ExposureTime", 12000.0), "12.0 ms");
    assert_eq!(n("ExposureTime", 16667.0), "16.7 ms");
    assert_eq!(n("ExposureTime", 250.0), "0.25 ms");
    assert_eq!(n("ExposureTime", 999.0), "1.0 ms");
    assert_eq!(n("Gain", 4.000020001), "4.0 dB");
    assert_eq!(n("Gamma", 0.9000020001), "0.90");
    assert_eq!(n("BalanceRatio[Green]", 1.200030001), "1.20");
    assert_eq!(n("BalanceRatio[Blue]", 1.550030001), "1.55");
    assert_eq!(n("BslSaturation", 1.0), "1.00");
    assert_eq!(n("BslBrightness", -0.0001), "0.00", "-0.00 으로 적지 않는다");
    assert_eq!(n("BslContrast", -0.25), "-0.25");
    assert_eq!(n("BslHue", 0.0), "0 도");
    assert_eq!(n("BslHue", -12.4), "-12 도");
    assert_eq!(n("BlackLevel", 0.0), "0");
    assert_eq!(n("AcquisitionFrameRate", 20.0), "20");
    assert_eq!(n("Gain", f64::NAN), "-");
    assert_eq!((plain_text("ReverseX", &FVal::Bool(false)), plain_text("ReverseY", &FVal::Bool(true)), n("ReverseX", 1.0)), ("끔".into(), "켬".into(), "켬".into()));
    assert_eq!(size_text(Some(1024.0), Some(768.0)), "1024 × 768");
    assert_eq!(size_text(Some(1024.0), None), "-");
    assert_eq!(rate_text(Some(true), Some(20.0), Some(19.6)), "20");
    assert_eq!(rate_text(Some(false), Some(20.0), Some(19.6)), "20");
    assert_eq!(rate_text(Some(false), Some(60.0), Some(41.4)), "41");
    assert_eq!(rate_text(None, None, Some(14.6)), "15");
    assert_eq!(rate_text(Some(true), None, None), "-");
}

#[test]
fn a_hand_move_turns_the_cameras_auto_off_first_and_leaves_ratios_to_the_camera() {
    let v = FVal::Num(12000.0);
    assert_eq!(hand_cmds("ExposureTime", &v, false), [("ExposureTime".to_string(), v.clone())]);
    assert_eq!(hand_cmds("ExposureTime", &v, true), [("ExposureAuto".to_string(), FVal::text("Off")), ("ExposureTime".to_string(), v.clone())]);
    assert_eq!(hand_cmds("Gain", &v, true)[0], ("GainAuto".to_string(), FVal::text("Off")));
    assert_eq!(hand_cmds("BalanceRatio[Red]", &v, true), []);
    assert_eq!(hand_cmds("BalanceRatio[Red]", &v, false).len(), 1);
    assert_eq!(hand_cmds("Gamma", &v, true).len(), 1, "자동이 없는 줄");
    assert_eq!((wb_value(true), wb_value(false)), (FVal::text("Continuous"), FVal::text("Off")));
    assert!(auto_text_on(Some("Continuous")) && auto_text_on(Some("Once")) && !auto_text_on(Some("Off")) && !auto_text_on(None));
}

#[test]
fn seen_takes_the_cameras_values_or_the_values_to_write() {
    let mut v = view();
    let s = seen_of(Some(&v), Some(90.0));
    assert!(s.view && s.have && s.connected && !s.dirty && s.wb_auto && cam_ready(&s));
    assert_eq!((s.vals[0], s.vals[1], s.vals[10], s.vals[NEEDLE]), (Some(12000.0), Some(4.000020001), Some(0.0), Some(90.0)));
    v.readings.iter_mut().find(|r| r.key == "Gain").unwrap().value = Some(7.5);
    assert_eq!(seen_of(Some(&v), None).vals[1], Some(7.5));
    v.connected = false;
    let s = seen_of(Some(&v), None);
    assert_eq!((s.vals[1], s.vals[NEEDLE], cam_ready(&s)), (Some(4.000020001), None, false));
    let v2 = TuneView { readings: vec![], ..view() };
    let s = seen_of(Some(&v2), None);
    assert!(!s.have && !cam_ready(&s) && s.vals[0] == Some(12000.0));
    let s = seen_of(None, Some(90.0));
    assert!(!s.view && s.vals.iter().all(Option::is_none));
    let mut v = view();
    assert_eq!(saved_mark("Gain", &v), None);
    v.live.set("Gain", FVal::Num(9.0));
    assert_eq!((saved_mark("Gain", &v), saved_mark("Gamma", &v), saved_mark("BalanceWhiteAuto", &v)), (Some(4.000020001), None, None));
}

#[test]
fn a_hand_move_is_sent_at_once_and_checked_only_after_it_has_settled() {
    let t = t0();
    let o = opened(t);
    let (o, a) = hand(o, "Gain", 9.0, t + ms(100));
    assert_eq!(paths(&a), [SET]);
    assert_eq!(crate::store::dumps(&a[0].body), r#"{"key": "Gain", "value": 9.0}"#);
    assert!(o.unsaved, "움직이자마자 저장하지 않은 값이다");
    assert_eq!(slot_value(&o, 1, t + ms(200)), Some(9.0), "HOLD 동안 손의 값을 보인다");
    let mut o = o;
    for i in 0..40u64 {
        let now = t + ms(100 + i * 100);
        let (o2, a) = hand(o, "Gain", 9.0 + i as f64 * 0.1, now);
        assert_eq!(paths(&a), [SET]);
        let (o2, a) = tick(o2, now, Seen { pending: 1, dirty: true, ..seen() });
        assert!(a.is_empty(), "{i}");
        o = o2;
    }
    let last = t + ms(4000);
    let dirty = Seen { dirty: true, ..seen() };
    let (o, a) = tick(o, last + ms(800), Seen { pending: 1, ..dirty });
    assert!(a.is_empty());
    let (o, a) = tick(o, last + ms(900), dirty);
    assert!(a.is_empty() && o.settled_at == Some(last + ms(900)));
    let (o, a) = tick(o, last + ms(1000), dirty);
    assert!(a.is_empty());
    let (o, a) = tick(o, last + ms(1050), dirty);
    assert_eq!(paths(&a), [old::EASY_CHECK]);
    assert!(o.check_out && o.hand_at.is_none() && o.unsaved);
    let o = rep(o, old::EASY_CHECK, CHECK, last + ms(1700));
    let (o, a) = tick(o, last + ms(4600), dirty);
    assert!(a.is_empty());
    let (_, a) = tick(o, last + ms(4700), dirty);
    assert_eq!(paths(&a), [old::EASY_CHECK]);
}

#[test]
fn a_check_waits_700_ms_after_the_last_move_even_when_all_is_written() {
    let t = t0();
    let (o, _) = hand(opened(t), "Gamma", 1.0, t);
    let dirty = Seen { dirty: true, ..seen() };
    let (o, a) = tick(o, t + ms(10), dirty);
    assert!(a.is_empty());
    let (o, a) = tick(o, t + ms(690), dirty);
    assert!(a.is_empty());
    let (_, a) = tick(o, t + ms(700), dirty);
    assert_eq!(paths(&a), [old::EASY_CHECK]);
}

#[test]
fn unsaved_does_not_flicker_while_values_are_being_written() {
    let t = t0();
    let o = opened(t);
    assert!(!o.unsaved);
    let (o, _) = tick(o, t + ms(10), Seen { dirty: true, pending: 2, ..seen() });
    assert!(!o.unsaved);
    let (o, _) = tick(o, t + ms(20), Seen { dirty: true, ..seen() });
    assert!(o.unsaved);
    let (o, _) = tick(o, t + ms(30), Seen { dirty: false, pending: 3, ..seen() });
    assert!(o.unsaved, "거는 중에는 앞의 것을 그대로 둔다");
    let (o, _) = tick(o, t + ms(40), seen());
    assert!(!o.unsaved);
    let (o, _) = hand(o, "Gain", 7.0, t + ms(100));
    let (o, _) = tick(o, t + ms(110), seen());
    assert!(o.unsaved);
    let (o, _) = tick(o, t + ms(650), seen());
    assert!(!o.unsaved, "카메라가 같은 값이라고 하면 저장할 것이 없다");
}

#[test]
fn a_set_still_waiting_behind_a_check_keeps_the_value_unsaved_and_the_buttons_waiting() {
    let t = t0();
    let o = opened(t);
    let (o, a) = hand_out(o, "Gain", 9.0, t + ms(100));
    assert_eq!(paths(&a), [SET]);
    assert_eq!(o.sets_out, 1);
    let (o, a) = tick(o, t + ms(650), seen());
    assert!(a.is_empty());
    assert!(o.unsaved, "답이 오기 전의 깨끗한 값에 속지 않는다");
    let b = buttons(&o, true);
    assert!(!b.close && !b.undo && !b.save && !b.fit, "{b:?}");
    let (o, a) = up(o, Msg::Close);
    assert!(o.open && !o.ask_close && a.is_empty());
    let (o, a) = up(One { undo: true, ..o }, Msg::Undo);
    assert!(a.is_empty() && !o.undo_out && !o.revert_out, "앞 저장값으로 가지 않는다");
    let (o, a) = tick(o, t + ms(1500), seen());
    assert!(a.is_empty() && o.unsaved);
    let o = rep(o, SET, OK, t + ms(2000));
    assert_eq!((o.sets_out, o.set_at), (0, Some(t + ms(2000))));
    let (o, _) = tick(o, t + ms(2100), seen());
    assert!(o.unsaved, "답 바로 뒤의 값은 답 앞에 읽은 것일 수 있다");
    let (o, _) = tick(o, t + ms(2200), Seen { pending: 1, ..seen() });
    assert!(o.unsaved);
    let dirty = Seen { dirty: true, ..seen() };
    let (o, _) = tick(o, t + ms(2600), dirty);
    assert!(o.unsaved && buttons(&o, true).save && buttons(&o, true).close);
    let (saving, a) = up(o.clone(), Msg::Close);
    assert!(!saving.ask_close && saving.close_after_save && saving.open);
    assert_eq!(paths(&a), [SAVE]);
    let (o, a) = up(o, Msg::Undo);
    assert_eq!(paths(&a), [REVERT]);
    assert_eq!(crate::store::dumps(&a[0].body), r#"{"changed_only": true}"#);
    assert!(o.revert_out);
}

#[test]
fn several_sets_are_counted_and_a_set_without_an_answer_is_given_up_after_ten_seconds() {
    let t = t0();
    let (o, a) = up(opened(t), Msg::Hand { key: "ExposureTime".into(), v: FVal::Num(14000.0), auto_on: true, now: t });
    assert_eq!((paths(&a), o.sets_out), (vec![SET, SET], 2));
    let (o, _) = hand_out(o, "Gain", 7.0, t + ms(50));
    assert_eq!(o.sets_out, 3);
    let o = rep(o, SET, OK, t + ms(60));
    let o = rep(o, SET, r#"{"error": "게인: 지금은 바꿀 수 없습니다"}"#, t + ms(70));
    assert_eq!(o.sets_out, 1, "거절된 답도 답이다");
    assert!(out(&o));
    let o = rep(o, SET, OK, t + ms(80));
    assert!(!out(&o));
    let o = rep(o, SET, OK, t + ms(90));
    assert_eq!(o.sets_out, 0);
    let (o, _) = hand_out(o, "Gain", 8.0, t + ms(1000));
    let (o, _) = tick(o, t + ms(10_900), seen());
    assert!(out(&o) && !buttons(&o, true).close);
    let (o, _) = tick(o, t + ms(11_000), seen());
    assert!(!out(&o) && buttons(&o, true).close);
}

#[test]
fn a_hand_value_queued_for_a_lost_camera_stays_unsaved() {
    let t = t0();
    let (o, _) = hand(opened(t), "Gain", 9.0, t + ms(100));
    let lost = Seen { connected: false, pending: 1, ..seen() };
    let (o, _) = tick(o, t + ms(1000), lost);
    assert!(o.unsaved, "닫을 때 줄을 비운다");
    let (gone, a) = up(o.clone(), Msg::Close);
    assert!(!gone.open && !gone.ask_close);
    assert_eq!(paths(&a), [REVERT]);
    let (o, _) = tick(o, t + ms(1100), Seen { connected: false, ..seen() });
    assert!(!o.unsaved);
    let (o, _) = tick(o, t + ms(1200), Seen { dirty: true, ..seen() });
    let (o, a) = up(o, Msg::Undo);
    assert_eq!(paths(&a), [REVERT]);
    let o = rep(o, REVERT, r#"{"ok": true, "applied": false, "commands": 1}"#, t + ms(1300));
    let (o, _) = tick(o, t + ms(2000), lost);
    assert!(!o.unsaved);
}

#[test]
fn a_bar_held_still_gives_no_new_value() {
    let exp = row_range(bar_defs()[0], None);
    assert!(exp.log);
    assert_eq!(hand_value(&exp, 500.0, 12000.0), Some(8944.0));
    assert_eq!(hand_value(&exp, 500.0, 8944.0), None);
    let off = (0..=1000).filter(|b| (old::to_bar(&exp, old::from_bar(&exp, f64::from(*b)).round()) - f64::from(*b)).abs() > 1e-6).count();
    assert!(off > 900, "{off}");
    for b in 0..=1000 {
        let x = hand_value(&exp, f64::from(b), 1.0).unwrap();
        assert_eq!(x, x.round());
        assert_eq!(hand_value(&exp, f64::from(b), x), None, "{b}");
    }
    assert_eq!(hand_value(&exp, 501.0, 8944.0), Some(old::from_bar(&exp, 501.0).round()));
    let gain = row_range(bar_defs()[1], None);
    assert_eq!((hand_value(&gain, 9.0, 6.0), hand_value(&gain, 9.0, 9.0)), (Some(9.0), Some(9.0)));
}

#[test]
fn rows_take_the_hand_only_when_idle_and_connected() {
    let t = t0();
    let o = opened(t);
    assert_eq!(row_look(&o, 0, "Gain", false), RowLook { hand: true, lit: true });
    assert_eq!(row_look(&o, 1, "BalanceRatio[Red]", true), RowLook { hand: false, lit: false }, "화이트 밸런스 자동이 켜진 동안의 비율");
    assert_eq!(row_look(&o, 1, "BalanceRatio[Red]", false), RowLook { hand: true, lit: true });
    assert_eq!(row_look(&o, 1, "BslHue", true), RowLook { hand: true, lit: true });
    let (o, a) = up(o, Msg::Hand { key: "BalanceRatio[Red]".into(), v: FVal::Num(2.0), auto_on: true, now: t });
    assert!(a.is_empty() && !o.unsaved && o.hand_at.is_none());
    let (o2, a) = up(o.clone(), Msg::Hand { key: "BalanceWhiteAuto".into(), v: wb_value(false), auto_on: true, now: t });
    assert_eq!(crate::store::dumps(&a[0].body), r#"{"key": "BalanceWhiteAuto", "value": "Off"}"#);
    assert!(!wb_on(&o2, &seen(), t + ms(100)) && wb_on(&o2, &seen(), t + ms(2000)), "HOLD 동안은 손의 값, 그 뒤에는 카메라 값");
    let (_, a) = up(o.clone(), Msg::Hand { key: "ExposureTime".into(), v: FVal::Num(8000.0), auto_on: true, now: t });
    assert_eq!(a.iter().map(|a| crate::store::dumps(&a.body)).collect::<Vec<_>>(), [r#"{"key": "ExposureAuto", "value": "Off"}"#, r#"{"key": "ExposureTime", "value": 8000.0}"#]);
    for k in ["Width", "ReverseX", "AcquisitionFrameRate", "PixelFormat", "ExposureAuto"] {
        assert!(hand(o.clone(), k, 1.0, t).1.is_empty(), "{k}");
    }
    let (o, a) = up(o, Msg::Fit);
    assert_eq!(paths(&a), [old::EASY_START]);
    assert_eq!(o.run, Run::Starting);
    assert_eq!((row_look(&o, 0, "Gain", false), row_look(&o, 1, "BslHue", false)), (RowLook { hand: false, lit: true }, RowLook { hand: false, lit: false }));
    assert!(hand(o.clone(), "Gain", 3.0, t).1.is_empty());
    for s in [Seen { connected: false, ..seen() }, Seen { reopening: true, ..seen() }, Seen { have: false, ..seen() }, seen_of(None, None)] {
        let (o, _) = tick(opened(t), t + ms(10), s);
        assert_eq!(row_look(&o, 0, "Gain", false), RowLook { hand: false, lit: false });
        assert!(hand(o, "Gain", 3.0, t).1.is_empty());
    }
}

fn unsaved(t: Instant) -> One {
    let (o, _) = tick(opened(t), t + ms(10), Seen { dirty: true, ..seen() });
    assert!(o.unsaved);
    o
}

#[test]
fn buttons_follow_the_state() {
    let t = t0();
    let o = opened(t);
    let b = buttons(&o, true);
    assert_eq!((b.fit_text, b.fit, b.start, b.undo, b.save, b.close, b.bar), ("자동 튜닝", true, true, false, false, true, None), "쉬는 중, 저장할 것도 되돌릴 것도 없다");
    assert!(!buttons(&o, false).fit, "카메라 점이 빨갛다");
    assert!(buttons(&One { undo: true, ..o.clone() }, true).undo);
    let u = unsaved(t);
    let b = buttons(&u, true);
    assert!(b.save && b.undo && b.close && b.fit);
    for busy in [
        One { seen: Seen { pending: 1, ..u.seen }, ..u.clone() },
        One { save_out: true, ..u.clone() },
        One { revert_out: true, ..u.clone() },
        One { undo_out: true, ..u.clone() },
    ] {
        let b = buttons(&busy, true);
        assert_eq!((b.save, b.undo, b.close, b.fit), (false, false, false, false));
    }
    let b = buttons(&One { ask_close: true, ..u.clone() }, true);
    assert_eq!((b.save, b.undo, b.fit), (false, false, false));
    assert!(!buttons(&One { lock: Lock::Replied, ..u.clone() }, true).undo);
    let b = buttons(&One { run: Run::Running, bar: Bar { frac: 0.5, ..Bar::default() }, ..u.clone() }, true);
    assert_eq!((b.fit_text, b.fit, b.start, b.undo, b.save, b.close, b.bar), ("멈춤", true, false, false, false, false, Some(0.5)));
    assert!(!buttons(&One { run: Run::Running, finishing: true, ..u.clone() }, true).fit, "마무리 중에는 멈춤이 늦었다");
    assert!(!buttons(&One { run: Run::Stopping, ..u.clone() }, true).fit && !buttons(&One { run: Run::Starting, ..u.clone() }, true).fit);
    let lost = One { seen: Seen { connected: false, pending: 4, ..u.seen }, ..u.clone() };
    let b = buttons(&lost, false);
    assert_eq!((b.fit, b.save, b.undo, b.close), (false, false, true, true));
    let b = buttons(&One { blocked: true, seen: seen_of(None, None), ..One::fresh() }, true);
    assert_eq!((b.fit, b.save, b.undo, b.close), (false, false, false, true));
    let b = buttons(&One::fresh(), true);
    assert_eq!((b.fit, b.save, b.undo, b.close), (false, false, false, true));
}

#[test]
fn save_keeps_the_hand_values_and_lights_undo() {
    let t = t0();
    let o = unsaved(t);
    let (o, a) = up(o, Msg::Save);
    assert_eq!(paths(&a), [SAVE]);
    assert_eq!(crate::store::dumps(&a[0].body), r#"{"hand": true}"#, "이름이 손 튜닝 ... 이 된다");
    assert!(o.save_out);
    assert!(up(o.clone(), Msg::Save).1.is_empty());
    assert!(tick(o.clone(), t + ms(5000), Seen { dirty: true, ..seen() }).1.is_empty());
    let o = rep(o, SAVE, r#"{"ok": true, "undo": true}"#, t + ms(300));
    assert!(!o.save_out && !o.unsaved && o.undo && o.refetch && o.open);
    let b = buttons(&o, true);
    assert!(!b.save && b.undo);
    assert!(up(o, Msg::Save).1.is_empty());
    let (o, _) = up(unsaved(t), Msg::Save);
    let o = rep(o, SAVE, r#"{"error": "설정 파일을 쓰지 못했습니다"}"#, t + ms(300));
    assert!(o.unsaved && !o.save_out && o.err == "설정 파일을 쓰지 못했습니다");
    let (o, _) = up(o, Msg::Save);
    assert!(o.err.is_empty());
}

#[test]
fn undo_with_unsaved_values_reverts_and_without_goes_one_save_back() {
    let t = t0();
    let (o, _) = hand(opened(t), "Gain", 9.0, t);
    let (o, _) = tick(o, t + ms(600), Seen { dirty: true, ..seen() });
    let (o, a) = up(o, Msg::Undo);
    assert_eq!(paths(&a), [REVERT]);
    assert!(o.revert_out && o.lock == Lock::Out);
    assert!(up(o.clone(), Msg::Undo).1.is_empty(), "답이 올 때까지 다시 받지 않는다");
    let o = rep(o, REVERT, r#"{"ok": true, "applied": true, "commands": 1}"#, t + ms(700));
    assert!(!o.revert_out && !o.unsaved && o.local.is_empty() && o.check.is_none() && o.refetch && o.lock == Lock::Replied);
    let o = One { undo: true, ..o };
    assert!(!buttons(&o, true).undo && up(o.clone(), Msg::Undo).1.is_empty());
    let (o, a) = tick(o, t + ms(800), seen());
    assert!(a.is_empty());
    let (o, a) = tick(o, t + ms(1400), seen());
    assert_eq!(paths(&a), [old::EASY_CHECK]);
    assert_eq!(o.lock, Lock::Checking);
    let o = rep(o, old::EASY_CHECK, r#"{"ok": true, "found": 4, "expected": 4, "missing": 0, "read": 4, "clipped": 0.1, "w": 1024, "h": 768, "shapes": [], "undo": true}"#, t + ms(2100));
    assert!(o.lock == Lock::Free && buttons(&o, true).undo);
    let (o, a) = up(o, Msg::Undo);
    assert_eq!(paths(&a), [old::EASY_UNDO]);
    assert!(o.undo_out);
    let o = rep(o, old::EASY_UNDO, r#"{"ok": true, "applied": true, "undo": true}"#, t + ms(2300));
    assert!(!o.undo_out && o.undo && o.lock == Lock::Replied && o.check.is_none());
    let o2 = rep(One { check_out: true, ..o.clone() }, old::EASY_CHECK, CHECK, t + ms(2350));
    assert_eq!(o2.lock, Lock::Replied);
    let (o, _) = up(One { lock: Lock::Free, ..o }, Msg::Undo);
    let o = rep(o, old::EASY_UNDO, r#"{"error": "되돌릴 앞 저장값이 없습니다"}"#, t + ms(2500));
    assert!(o.err == "되돌릴 앞 저장값이 없습니다" && o.lock == Lock::Free && !o.undo_out);
    assert!(up(opened(t), Msg::Undo).1.is_empty());
}

#[test]
fn closing_with_unsaved_values_saves_without_asking() {
    let t = t0();
    let (o, a) = up(opened(t), Msg::Close);
    assert!(!o.open && a.is_empty() && o == One::default());
    let (saving, a) = up(unsaved(t), Msg::Close);
    assert_eq!(paths(&a), [SAVE]);
    assert_eq!(crate::store::dumps(&a[0].body), r#"{"hand": true}"#);
    assert!(saving.open && saving.save_out && saving.close_after_save && !saving.ask_close);
    assert!(up(saving.clone(), Msg::Close).1.is_empty() && up(saving.clone(), Msg::Close).0.open, "저장의 답을 기다리는 동안에는 닫지 않는다");
    let closed = rep(saving.clone(), SAVE, r#"{"ok": true, "undo": true}"#, t);
    assert!(!closed.open && closed == One::default());
    let failed = rep(saving, SAVE, r#"{"error": "카메라 값을 읽지 못해 저장하지 못했습니다"}"#, t);
    assert!(failed.open && failed.unsaved && failed.close_failed && !failed.close_after_save && failed.err.contains("저장하지 못했습니다"));
    let (gone, a) = up(failed.clone(), Msg::Close);
    assert!(!gone.open);
    assert_eq!(paths(&a), [REVERT]);
    let (again, _) = up(failed.clone(), Msg::Save);
    let ok = rep(again, SAVE, r#"{"ok": true, "undo": true}"#, t);
    assert!(ok.open && !ok.close_failed && !ok.unsaved);
    let (changed, _) = hand(failed, "Gain", 5.0, t + ms(50));
    assert!(!changed.close_failed);
    assert!(!saving_flag_ever_asks(t));
    let (o, _) = up(opened(t), Msg::Fit);
    let (o, a) = up(o, Msg::Close);
    assert!(o.open && !o.ask_close && a.is_empty());
}

fn saving_flag_ever_asks(t: Instant) -> bool {
    [opened(t), unsaved(t)].into_iter().any(|o| up(o, Msg::Close).0.ask_close)
}

#[test]
fn the_overlay_is_circles_and_lines_only() {
    let fx = loads(&std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gui_easy/a.json")).unwrap()).unwrap();
    let ctx = eframe::egui::Context::default();
    crate::gui::theme::style(&ctx);
    let mut shapes = vec![];
    let _ = ctx.run_ui(eframe::egui::RawInput::default(), |ui| shapes = crate::gui::records::record_shapes(ui, fx.at("record"), 1024, 768));
    assert!(shapes.iter().any(|s| matches!(s, Shape::Text { .. })) && shapes.iter().any(|s| matches!(s, Shape::Rect { .. })), "기록에는 글과 글 바탕이 있다");
    let body = loads(&format!(r#"{{"ok": true, "found": 4, "expected": 4, "missing": 0, "read": 4, "clipped": 1.2, "w": 1024, "h": 768, "shapes": {}}}"#, serde_json::to_string(&shapes).unwrap())).unwrap();
    let all = old::check_of(&body);
    let c = check_of(&body);
    assert_eq!(all.shapes.len(), shapes.len());
    let rings = shapes.iter().filter(|s| matches!(s, Shape::Circle { .. })).count();
    let lines = shapes.iter().filter(|s| matches!(s, Shape::Line { .. })).count();
    assert!(rings >= 4 && lines >= 4);
    assert_eq!(c.shapes.len(), rings + lines, "원과 선은 다 남는다");
    assert!(c.shapes.iter().all(|s| matches!(s, Shape::Circle { .. } | Shape::Line { .. })), "글과 글 바탕은 없다");
    assert_eq!((c.found, c.expected, c.read, c.w, c.h), (4, 4, 4, 1024, 768));
    let t = t0();
    let o = One { check: Some(c), ..opened(t) };
    assert_eq!(dots(&o).map(|(d, t)| (d, t)), old::easy_dots(o.check.as_ref()));
    assert_eq!(dots(&o)[1], (Dot::Green, "나사 4/4".to_string()));
    let (o, _) = up(o, Msg::Fit);
    assert!(shown_check(&o).is_none() && dots(&o).iter().all(|(d, _)| *d == Dot::Grey));
}

const START: &str = r#""start": {"exposure_us": 12000.0, "gain_db": 4.0, "gamma": 0.9}"#;
const STEP1: &str = r#"{"phase": "fit", "exposure_us": 16667.0, "gain_db": 1.2, "gamma": 0.9}"#;
const STEP2: &str = r#"{"phase": "fit", "exposure_us": 16667.0, "gain_db": 4.6, "gamma": 0.9}"#;

fn state(running: bool, phase: &str, done: usize, steps: &[&str], extra: &str) -> String {
    format!(r#"{{"ok": true, "running": {running}, "phase": "{phase}", "done": {done}, "total": 12, "outcome": null, "undo": false{extra}, {START}, "steps": [{}]}}"#, steps.join(", "))
}

fn running(t: Instant) -> One {
    let (o, a) = up(opened(t), Msg::Fit);
    assert_eq!(paths(&a), [old::EASY_START]);
    let o = rep(o, old::EASY_START, OK, t);
    assert_eq!(o.run, Run::Running);
    o
}

#[test]
fn steps_and_start_are_read_from_the_state_reply() {
    let body = loads(&state(true, "fit", 5, &[STEP1, STEP2, r#"{"phase": "check", "exposure_us": null, "gain_db": 1, "gamma": 1}"#], "")).unwrap();
    assert_eq!(steps_of(&body), [Step { phase: "fit".into(), v: [16667.0, 1.2, 0.9] }, Step { phase: "fit".into(), v: [16667.0, 4.6, 0.9] }], "수가 아닌 칸이 있는 걸음은 버린다");
    assert_eq!(start_of(&body), [Some(12000.0), Some(4.0), Some(0.9)]);
    let none = loads(STATE_IDLE).unwrap();
    assert_eq!((steps_of(&none), start_of(&none)), (vec![], [None; 3]));
    let part = loads(r#"{"start": {"exposure_us": 12000.0, "gain_db": null, "gamma": 0.9}}"#).unwrap();
    assert_eq!(start_of(&part), [Some(12000.0), None, Some(0.9)], "읽지 못한 값의 줄에는 금이 없다");
}

#[test]
fn play_shows_each_step_for_a_while_and_glides() {
    let t = t0();
    let steps = [Step { phase: "fit".into(), v: [16667.0, 1.2, 0.9] }, Step { phase: "fit".into(), v: [16667.0, 4.6, 0.9] }];
    let p0 = Play::rest([12000.0, 4.0, 0.9], 0);
    assert_eq!(play_shown(&p0, t), [12000.0, 4.0, 0.9]);
    assert!(play_done(&p0, 0, t) && !play_done(&p0, 2, t));
    let p1 = play_next(p0, &steps, t);
    assert_eq!((p1.started, p1.at, p1.from, p1.to), (1, Some(t), [12000.0, 4.0, 0.9], [16667.0, 1.2, 0.9]));
    let mut last = play_shown(&p1, t);
    assert_eq!(last, [12000.0, 4.0, 0.9]);
    for i in 1..=45u64 {
        let v = play_shown(&p1, t + ms(i * 10));
        assert!(v[0] >= last[0] && v[1] <= last[1] && v[2] == 0.9, "{i}: {v:?}");
        last = v;
    }
    assert_eq!(last, [16667.0, 1.2, 0.9]);
    assert!(play_shown(&p1, t + ms(100))[1] < 3.0, "처음에 빠르다");
    assert_eq!(play_next(p1, &steps, t + ms(699)), p1);
    let p2 = play_next(p1, &steps, t + ms(700));
    assert_eq!((p2.started, p2.at, p2.from, p2.to), (2, Some(t + ms(700)), [16667.0, 1.2, 0.9], [16667.0, 4.6, 0.9]));
    assert_eq!(play_next(p2, &steps, t + ms(5000)), p2);
    assert!(!play_done(&p2, 2, t + ms(1100)) && play_done(&p2, 2, t + ms(1150)));
    let three = [steps[0].clone(), steps[1].clone(), Step { phase: "check".into(), v: [16667.0, 2.0, 0.9] }];
    let q1 = play_next(p0, &three, t);
    assert_eq!(play_next(q1, &three, t + ms(349)), q1);
    let q2 = play_next(q1, &three, t + ms(350));
    assert_eq!(q2.started, 2);
    assert!(q2.from[1] > 1.2 && q2.from[1] < 1.5, "{:?}", q2.from);
    assert_eq!(play_next(q2, &three, t + ms(1049)).started, 2, "마지막 하나는 700 ms 뒤에");
    assert_eq!(play_next(q2, &three, t + ms(1050)).started, 3);
    let n = play_next(Play::rest([f64::NAN; 3], 0), &steps, t);
    assert_eq!(play_shown(&n, t), [16667.0, 1.2, 0.9]);
}

#[test]
fn a_fit_moves_the_bars_step_by_step_and_back() {
    let t = t0();
    let o = running(t);
    assert_eq!((o.start, o.bright0), ([Some(12000.0), Some(4.000020001), Some(0.9000020001)], Some(90.0)));
    assert_eq!(slot_value(&o, 0, t), Some(12000.0));
    let (o, a) = tick(o, t + ms(10), seen());
    assert_eq!(paths(&a), [old::EASY_STATE]);
    let o = rep(o, old::EASY_STATE, &state(true, "check_before", 2, &[], ""), t + ms(300));
    assert_eq!((o.start, slot_value(&o, 1, t + ms(300))), ([Some(12000.0), Some(4.0), Some(0.9)], Some(4.0)), "답으로 받은 시작 값");
    assert!(o.bar.frac > 0.1 && o.play.is_some_and(|p| p.started == 0));
    assert_eq!(mark_value(&o, 1, None), Some(4.0));
    let t4 = t + ms(4300);
    let o = rep(o, old::EASY_STATE, &state(true, "check", 6, &[STEP1, STEP2], ""), t4);
    let (o, _) = tick(o, t4, seen());
    assert_eq!(o.play.map(|p| (p.started, p.to)), Some((1, [16667.0, 1.2, 0.9])));
    assert_eq!(wake(&o, t4 + ms(100)), GLIDE_WAKE, "미끄러지는 동안에는 화면마다 그린다");
    let (o, _) = tick(o, t4 + ms(450), seen());
    assert_eq!([slot_value(&o, 0, t4 + ms(450)), slot_value(&o, 1, t4 + ms(450)), slot_value(&o, 2, t4 + ms(450))], [Some(16667.0), Some(1.2), Some(0.9)]);
    assert_eq!(wake(&o, t4 + ms(460)), old::POLL_EVERY.min(SETTLE_WAIT));
    let (o, _) = tick(o, t4 + ms(690), seen());
    assert_eq!(o.play.map(|p| p.started), Some(1));
    let (o, _) = tick(o, t4 + ms(700), seen());
    assert_eq!(o.play.map(|p| (p.started, p.to[1])), Some((2, 4.6)));
    let (o, _) = tick(o, t4 + ms(1200), seen());
    assert_eq!(slot_value(&o, 1, t4 + ms(1200)), Some(4.6));
    assert_eq!((mark_value(&o, 0, None), mark_value(&o, 1, None), mark_value(&o, 2, None), mark_value(&o, NEEDLE, None), mark_value(&o, 5, Some(1.0))), (Some(12000.0), Some(4.0), Some(0.9), Some(90.0), None));
    let (o, _) = tick(o, t4 + ms(1300), Seen { vals: { let mut v = seen().vals; v[NEEDLE] = Some(95.0); v }, ..seen() });
    assert!(o.glides.iter().any(|g| g.slot == NEEDLE && g.to == 95.0));
    let mid = slot_value(&o, NEEDLE, t4 + ms(1400)).unwrap();
    assert!(mid > 90.0 && mid < 95.0);
    let t7 = t + ms(7200);
    let o = rep(o, old::EASY_STATE, &state(false, "done", 12, &[STEP1, STEP2], r#", "outcome": "kept", "restored": true"#), t7);
    assert!(o.run == Run::Idle && o.err.is_empty() && o.play.is_some() && busy(&o), "마지막 걸음을 보일 때까지는 쉬는 중이 아니다");
    assert!(!view_wanted(&o));
    let (o, a) = tick(o, t7 + ms(10), seen());
    assert!(a.is_empty() && o.play.is_none() && o.refetch && !busy(&o) && view_wanted(&o));
    assert_eq!((o.target[0], o.target[1], o.start, o.bright0), (Some(16667.0), Some(4.6), [None; 3], None));
    let (o, a) = tick(o, t7 + ms(30), seen());
    assert_eq!(paths(&a), [old::EASY_CHECK]);
    assert!(!o.refetch);
    let g: Vec<_> = o.glides.iter().filter(|g| g.slot < BARS).map(|g| (g.slot, g.from, g.to)).collect();
    assert_eq!(g, [(0, 16667.0, 12000.0), (1, 4.6, 4.000020001)], "감마는 움직이지 않았다 (0.9 → 0.90000200: 바로 놓는다)");
    let back = slot_value(&o, 1, t7 + ms(200)).unwrap();
    assert!(back < 4.6 && back > 4.0);
    assert_eq!(slot_value(&o, 1, t7 + ms(500)), Some(4.000020001));
    assert_eq!(mark_value(&o, 1, None), None);
    assert!(!o.unsaved);
}

#[test]
fn a_changed_fit_keeps_the_bars_where_the_camera_is() {
    let t = t0();
    let o = rep(running(t), old::EASY_STATE, &state(true, "fit", 4, &[STEP1], ""), t);
    let (o, _) = tick(o, t + ms(10), seen());
    let o = rep(o, old::EASY_STATE, &state(false, "done", 12, &[STEP1], r#", "outcome": "changed", "undo": true"#).replace(r#""undo": false, "#, ""), t + ms(1000));
    assert!(o.undo, "앞 저장값이 생겼다: 되돌리기가 켜진다");
    let (o, _) = tick(o, t + ms(1010), seen());
    assert!(o.play.is_none());
    let mut vals = seen().vals;
    (vals[0], vals[1]) = (Some(16667.0), Some(1.2));
    let (o, _) = tick(o, t + ms(1030), Seen { vals, ..seen() });
    assert!(o.glides.iter().all(|g| g.slot >= BARS) && slot_value(&o, 1, t + ms(1030)) == Some(1.2));
    let b = buttons(&One { check_out: false, ..o }, true);
    assert!(b.undo && !b.save);
}

#[test]
fn stop_drops_the_steps_not_yet_shown() {
    let t = t0();
    let o = rep(running(t), old::EASY_STATE, &state(true, "fit", 4, &[STEP1, STEP2], ""), t);
    let (o, _) = tick(o, t + ms(10), seen());
    assert_eq!(o.play.map(|p| p.started), Some(1));
    let (o, a) = up(o, Msg::Fit);
    assert_eq!(paths(&a), [old::EASY_STOP]);
    assert_eq!(o.run, Run::Stopping);
    let o = rep(o, old::EASY_STOP, OK, t + ms(50));
    let o = rep(o, old::EASY_STATE, &state(false, "done", 5, &[STEP1, STEP2], r#", "outcome": "stopped", "restored": true"#), t + ms(100));
    assert_eq!((o.run, o.steps.len()), (Run::Idle, 1), "아직 보이지 않은 걸음은 버린다");
    let (o, _) = tick(o, t + ms(300), seen());
    assert!(o.play.is_some());
    let (o, _) = tick(o, t + ms(470), seen());
    assert!(o.play.is_none() && o.refetch);
    let (o, _) = tick(o, t + ms(490), seen());
    assert!(o.glides.iter().any(|g| g.slot == 1 && g.to == 4.000020001));
    let (o2, _) = up(running(t), Msg::Fit);
    assert_eq!(rep(o2, old::EASY_STOP, r#"{"error": "늦었습니다"}"#, t).run, Run::Running);
}

#[test]
fn steps_of_an_earlier_run_are_not_played_and_a_running_fit_is_joined_at_its_last_step() {
    let t = t0();
    let (o, _) = up(One::default(), Msg::Open);
    let o = rep(o, old::EASY_STATE, &state(false, "done", 12, &[STEP1, STEP2], r#", "outcome": "kept""#), t);
    assert!(o.run == Run::Idle && o.play.is_none() && o.steps.is_empty() && !busy(&o));
    let (o, _) = up(One::default(), Msg::Open);
    let o = rep(o, old::EASY_STATE, &state(true, "check", 7, &[STEP1, STEP2], ""), t);
    assert_eq!(o.run, Run::Running);
    assert_eq!(o.play, Some(Play::rest([16667.0, 4.6, 0.9], 2)));
    assert_eq!((slot_value(&o, 1, t), mark_value(&o, 1, None), mark_value(&o, NEEDLE, None)), (Some(4.6), Some(4.0), None));
    let step3 = r#"{"phase": "check", "exposure_us": 16667.0, "gain_db": 3.9, "gamma": 0.9}"#;
    let o = rep(o, old::EASY_STATE, &state(true, "check", 8, &[STEP1, STEP2, step3], ""), t + ms(300));
    let (o, _) = tick(o, t + ms(310), seen());
    assert_eq!(o.play.map(|p| (p.started, p.from[1], p.to[1])), Some((3, 4.6, 3.9)));
    let (o, _) = up(One::default(), Msg::Open);
    let o = rep(o, old::EASY_STATE, &state(true, "check_before", 1, &[], ""), t);
    assert_eq!(o.play, Some(Play::rest([12000.0, 4.0, 0.9], 0)));
}

#[test]
fn a_refused_start_moves_nothing_and_a_failed_fit_says_why() {
    let t = t0();
    let (o, _) = up(opened(t), Msg::Fit);
    let o = rep(o, old::EASY_START, r#"{"error": "부품이 선택되지 않았습니다"}"#, t);
    assert!(o.run == Run::Idle && o.play.is_none() && o.start == [None; 3] && o.err == "부품이 선택되지 않았습니다" && !busy(&o));
    assert!(o.check.is_some(), "앞 검사의 점과 원은 그대로다");
    let o = rep(running(t), old::EASY_STATE, &state(false, "done", 3, &[], r#", "outcome": "failed", "error": "카메라 화면이 오지 않습니다", "restored": true"#), t);
    assert!(o.run == Run::Idle && o.err == "카메라 화면이 오지 않습니다" && o.check.is_none());
    let (o, _) = tick(o, t + ms(10), seen());
    assert!(o.play.is_none() && o.refetch);
    let mut o = running(t);
    for i in 0..old::POLL_FAILS {
        assert_eq!(o.run, Run::Running, "{i}");
        o = rep(o, old::EASY_STATE, r#"{"error": "요청 실패"}"#, t);
    }
    assert!(o.run == Run::Idle && o.err == "요청 실패");
    let (o, _) = up(One::default(), Msg::Open);
    let o = rep(o, old::EASY_STATE, &format!(r#"{{"error": "{}"}}"#, tuning::NOT_TUNABLE_TEXT), t);
    assert!(o.blocked && o.err == tuning::NOT_TUNABLE_TEXT);
    let (o, a) = tick(o, t + ms(5000), seen_of(None, None));
    assert!(a.is_empty(), "검사를 보내지 않는다");
    assert!(up(o, Msg::Fit).1.is_empty());
}

#[test]
fn a_bar_glides_when_the_camera_value_changes_without_the_hand() {
    let t = t0();
    let o = opened(t);
    let with = |i: usize, x: f64| {
        let mut s = seen();
        s.vals[i] = Some(x);
        s
    };
    let (o, _) = tick(o, t + ms(100), with(1, 9.0));
    assert_eq!(o.glides, [Glide { slot: 1, from: 4.000020001, to: 9.0, at: t + ms(100) }]);
    assert_eq!(wake(&o, t + ms(110)), GLIDE_WAKE);
    let (o, _) = tick(o, t + ms(600), with(1, 9.0));
    assert!(o.glides.is_empty() && slot_value(&o, 1, t + ms(600)) == Some(9.0));
    assert_eq!(wake(&o, t + ms(600)), old::EASY_IDLE_WAKE);
    let (o, _) = tick(o, t + ms(700), { let mut s = with(1, 9.0); s.vals[4] = Some(1.19); s });
    assert!(o.glides.is_empty() && slot_value(&o, 4, t + ms(700)) == Some(1.19));
    let (o, _) = hand(o, "Gamma", 1.2, t + ms(800));
    let (o, _) = tick(o, t + ms(900), { let mut s = with(1, 9.0); s.vals[2] = Some(1.2); s.vals[4] = Some(1.19); s });
    assert!(o.glides.is_empty() && slot_value(&o, 2, t + ms(900)) == Some(1.2));
    let (o, _) = tick(o, t + ms(3000), Seen { connected: false, ..seen() });
    let (o, _) = tick(o, t + ms(3100), with(1, 3.0));
    assert!(o.glides.is_empty() && slot_value(&o, 1, t + ms(3100)) == Some(3.0));
    let (o, _) = tick(o, t + ms(3200), { let mut s = with(NEEDLE, 89.2); s.vals[1] = Some(3.0); s });
    assert!(o.glides.is_empty() && slot_value(&o, NEEDLE, t + ms(3200)) == Some(89.2));
    let (o, _) = tick(o, t + ms(3300), { let mut s = with(NEEDLE, 97.0); s.vals[1] = Some(3.0); s });
    assert_eq!(o.glides.len(), 1);
    assert_eq!(o.glides[0].slot, NEEDLE);
    let (o, _) = tick(o, t + ms(3350), { let mut s = with(NEEDLE, 97.0); s.vals[NEEDLE] = None; s.vals[1] = Some(3.0); s });
    assert!(o.glides.is_empty() && slot_value(&o, NEEDLE, t + ms(3350)).is_none());
}

#[test]
fn marks_show_the_saved_value_only_while_unsaved() {
    let t = t0();
    let o = opened(t);
    assert_eq!(mark_value(&o, 1, Some(4.0)), None, "저장한 그대로면 금이 없다");
    let u = unsaved(t);
    assert_eq!((mark_value(&u, 1, Some(4.0)), mark_value(&u, 2, None), mark_value(&u, NEEDLE, Some(1.0))), (Some(4.0), None, None));
}

#[test]
fn held_capture_results_are_released_at_most_once_a_second() {
    let t = t0();
    let (o, a) = up(opened(t), Msg::Held(t));
    assert_eq!(paths(&a), [old::EASY_RELEASE]);
    let (o, a) = up(o, Msg::Held(t + ms(500)));
    assert!(a.is_empty());
    assert_eq!(paths(&up(o, Msg::Held(t + ms(1000))).1), [old::EASY_RELEASE]);
    assert!(up(One::default(), Msg::Held(t)).1.is_empty() && up(One::default(), Msg::Tick { now: t, seen: seen() }).1.is_empty());
    assert!(one_path(SAVE) && one_path(REVERT) && one_path(SET) && one_path(old::EASY_CHECK) && !one_path("/api/tuning/files"));
}
