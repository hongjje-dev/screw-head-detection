//! 카메라 끊김 창의 규칙을 보는 시험.
//! 언제 뜨고 닫히는지, 어떤 줄과 막대가 나오는지 본다.

use super::*;
use Row::{Done, Run, Wait, Warn};

struct Play {
    m: Model,
    t0: Instant,
    clear: bool,
}

fn py(text: &str) -> Py {
    crate::store::loads(text).unwrap()
}

fn lost(s: Seen) -> Py {
    py(&format!(
        r#"{{"camera_ok": false, "camera_loss": {{"step": "{}", "down_ms": {}, "dark_ms": {}, "requests": {}, "start": {}, "revive": {}, "k": {}}}}}"#,
        s.step.as_str(),
        s.down_ms,
        s.dark_ms,
        s.requests,
        s.start,
        s.revive,
        s.k
    ))
}

fn basler(step: LossStep, t: u64, requests: u32) -> Seen {
    Seen { step, down_ms: t, dark_ms: t + 3000, requests, start: false, revive: true, k: 7 }
}

fn usual(t: u64) -> Seen {
    match t {
        0..10_000 => basler(LossStep::Check, t, 0),
        10_000..18_000 => basler(LossStep::Restart, t, 1),
        _ => basler(LossStep::Picture, t, 1),
    }
}

fn good() -> Py {
    py(r#"{"camera_ok": true}"#)
}

impl Play {
    fn new() -> Play {
        Play { m: Model::default(), t0: Instant::now() + Duration::from_secs(100_000), clear: true }
    }
    fn at(&self, t: u64) -> Instant {
        self.t0 + Duration::from_millis(t)
    }
    fn draw(&mut self, t: u64, st: &Py) -> Phase {
        self.m = step(self.m, st, self.clear, self.at(t));
        self.m.phase
    }
    fn run(&mut self, from: u64, to: u64, st: impl Fn(u64) -> Py) {
        let mut t = from;
        while t < to {
            self.draw(t, &st(t));
            t += 40;
        }
        self.draw(to, &st(to));
    }
    fn card(&self, t: u64) -> Card {
        card(&self.m, self.at(t), Some("Basler X"))
    }
    fn rows(&self, t: u64) -> Vec<Row> {
        self.card(t).rows.iter().map(|l| l.row).collect()
    }
    fn wake(&self, t: u64) -> Option<Duration> {
        wake(&self.m, self.at(t))
    }
}

fn is_amber(c: &Card) -> bool {
    let a = c.title == TITLE_HAND;
    assert_eq!((c.strong, c.head == Head::Warn, c.rows.iter().any(|l| l.row == Warn)), (a, a, a), "{c:?}");
    if a {
        assert!(c.close && c.bar.is_none() && c.seconds.is_none(), "{c:?}");
    }
    a
}

#[test]
fn glitch_under_1500ms_shows_nothing() {
    let v4l = |t| lost(Seen { step: LossStep::Check, down_ms: t, dark_ms: t, requests: 0, start: false, revive: false, k: 3 });
    let mut p = Play::new();
    p.run(0, 1480, v4l);
    assert_eq!(p.m.phase, Phase::Off);
    p.run(1490, 3000, |_| good());
    assert_eq!((p.m.phase, p.wake(3000)), (Phase::Off, None), "돌아왔으면 연결됨도 보이지 않는다");
    let mut p = Play::new();
    p.run(0, 1499, v4l);
    assert_eq!(p.m.phase, Phase::Off);
    assert_eq!(p.draw(1500, &v4l(1500)), Phase::Up);
    let mut p = Play::new();
    assert_eq!(p.draw(0, &lost(usual(0))), Phase::Up);
    let c = p.card(0);
    assert_eq!((c.title, c.line.as_str(), c.seconds, c.close), (TITLE_WAIT, LINE_AGAIN, Some(0), false));
}

fn starting(step: LossStep, t: u64, requests: u32) -> Seen {
    Seen { step, down_ms: t, dark_ms: t, requests, start: true, revive: true, k: 0 }
}

#[test]
fn normal_start_shows_nothing() {
    let st = |t| lost(starting(LossStep::Check, t, 0));
    let mut p = Play::new();
    p.run(0, 2000, st);
    p.run(2010, 5000, |_| good());
    assert_eq!(p.m.phase, Phase::Off);
    let mut p = Play::new();
    p.run(0, 2999, st);
    assert_eq!(p.m.phase, Phase::Off);
    assert_eq!(p.draw(3000, &st(3000)), Phase::Up, "오래 걸리는 켜기에는 뜬다");
    let c = p.card(3000);
    assert_eq!((c.title, c.line.as_str(), c.seconds), (TITLE_WAIT, LINE_START, Some(3)));
}

#[test]
fn steps_tick_one_after_another() {
    let mut p = Play::new();
    let st = |t| lost(usual(t));
    p.run(0, 9990, st);
    assert_eq!(p.rows(9990), [Run, Wait, Wait]);
    p.draw(10_000, &st(10_000));
    let c = p.card(10_000);
    assert_eq!(p.rows(10_000), [Done, Run, Wait]);
    assert_eq!((c.rows[0].check, c.head, c.line.as_str()), (0.0, Head::None, LINE_AGAIN), "끝난 때부터 체크를 긋는다");
    assert!((0.1..0.9).contains(&p.card(10_060).rows[0].check));
    assert_eq!(p.card(10_250).rows[0].check, 1.0);
    p.run(10_000, 17_990, st);
    assert_eq!(p.rows(17_990), [Done, Run, Wait]);
    p.draw(18_000, &st(18_000));
    let c = p.card(18_000);
    assert_eq!(p.rows(18_000), [Done, Done, Run]);
    assert_eq!((c.rows[0].check, c.rows[1].check, c.seconds), (1.0, 0.0, Some(18)));
    p.run(18_000, 20_990, st);
    p.draw(21_000, &good());
    let c = p.card(21_000);
    assert_eq!(p.rows(21_000), [Done, Done, Done]);
    assert_eq!((c.rows[1].check, c.rows[2].check, c.head, c.head_check), (1.0, 0.0, Head::Tick, 0.0));
    assert_eq!((c.title, c.line.as_str(), c.strong, c.seconds, c.close), (TITLE_BACK, "Basler X", false, None, false));
    assert_eq!(p.card(21_250).head_check, 1.0);
    assert_eq!(card(&p.m, p.at(21_000), None).line, "", "이름이 없으면 비운다");
}

#[test]
fn not_restarted_is_not_ticked() {
    let st = |t| lost(basler(if t < 4000 { LossStep::Check } else { LossStep::Picture }, t, 0));
    let mut p = Play::new();
    p.run(0, 6000, st);
    assert_eq!(p.rows(6000), [Done, Wait, Run]);
    p.draw(6500, &good());
    assert_eq!(p.rows(6500), [Done, Wait, Done]);
    let mut p = Play::new();
    p.draw(0, &lost(basler(LossStep::Picture, 6000, 1)));
    assert_eq!(p.rows(0), [Done, Done, Run]);
    p.draw(10, &good());
    assert_eq!(p.rows(10), [Done, Done, Done]);
}

#[test]
fn gave_up_is_amber_with_close() {
    let mut p = Play::new();
    p.run(0, 9990, |t| lost(basler(LossStep::Check, t, 0)));
    assert!(!is_amber(&p.card(9990)));
    p.draw(10_000, &lost(basler(LossStep::Replug, 10_000, 0)));
    let c = p.card(10_000);
    assert!(is_amber(&c));
    assert_eq!((p.rows(10_000), c.line.as_str()), (vec![Done, Warn, Wait], LINE_REPLUG));
    p.draw(15_000, &lost(basler(LossStep::Picture, 15_000, 0)));
    let c = p.card(15_000);
    assert!(!is_amber(&c) && !c.close);
    assert_eq!((c.seconds, c.bar), (Some(15), Some(Bar { at: motion::bar_goal(15.0, USUAL_S, USUAL_AT), back: false })));
}

#[test]
fn absent_needs_3_seconds() {
    let st = |t| lost(basler(if t < 2000 { LossStep::Check } else { LossStep::Absent }, t, 0));
    let mut p = Play::new();
    p.run(0, 4990, st);
    assert_eq!(p.rows(4990), [Run, Wait, Wait], "3초 전에는 앞 단계 그대로");
    p.draw(5000, &st(5000));
    let c = p.card(5000);
    assert!(is_amber(&c));
    assert_eq!((p.rows(5000), c.line.as_str()), (vec![Warn, Wait, Wait], LINE_REPLUG));
    p.draw(5040, &lost(basler(LossStep::Picture, 5040, 0)));
    assert!(!is_amber(&p.card(5040)));
    p.draw(6000, &lost(basler(LossStep::Absent, 6000, 0)));
    assert_eq!(p.rows(6000), [Done, Wait, Run]);
}

#[test]
fn check_for_60_seconds_turns_amber() {
    let st = |t| lost(basler(LossStep::Check, t, 0));
    let mut p = Play::new();
    p.run(0, 59_990, st);
    assert!(!is_amber(&p.card(59_990)));
    p.draw(60_000, &st(60_000));
    assert!(is_amber(&p.card(60_000)));
    assert_eq!(p.rows(60_000), [Warn, Wait, Wait]);
}

#[test]
fn long_loss_gets_close() {
    let st = |t| lost(usual(t));
    let mut p = Play::new();
    p.run(0, 59_990, st);
    let c = p.card(59_990);
    assert!(!c.close && c.bar.is_some());
    let same = close(p.m, p.at(59_990));
    assert_eq!(same, p.m, "닫기가 없는 창은 닫히지 않는다");
    p.draw(60_000, &st(60_000));
    let c = p.card(60_000);
    assert!(!is_amber(&c));
    assert_eq!((c.close, c.bar, c.seconds), (true, None, Some(60)));
    p.m = close(p.m, p.at(60_010));
    assert_eq!(p.m.phase, Phase::Leaving(p.at(60_010)));
    p.run(60_010, 60_210, st);
    assert_eq!(p.m.phase, Phase::Off);
}

#[test]
fn close_is_for_this_loss_only() {
    let st = |t| lost(basler(LossStep::Replug, t, 0));
    let mut p = Play::new();
    p.run(0, 1000, st);
    p.m = close(p.m, p.at(1000));
    p.run(1000, 100_000, st);
    assert_eq!((p.m.phase, p.wake(100_000)), (Phase::Off, None), "같은 끊김에서는 다시 뜨지 않는다");
    p.clear = false;
    p.draw(100_100, &lost(basler(LossStep::Picture, 100_100, 0)));
    p.clear = true;
    assert_eq!(p.draw(100_200, &lost(basler(LossStep::Picture, 100_200, 0))), Phase::Off);
    p.draw(101_000, &good());
    assert_eq!(p.draw(110_000, &lost(Seen { k: 9, ..basler(LossStep::Check, 0, 0) })), Phase::Up);
}

#[test]
fn back_shows_1100ms_then_leaves() {
    let mut p = Play::new();
    p.run(0, 21_000, |t| lost(usual(t)));
    assert_eq!(p.draw(21_100, &good()), Phase::Back(p.at(21_100)));
    let from = p.card(21_100).bar.unwrap();
    assert!(from.back && from.at < 0.9, "막대는 있던 자리에서 끝까지 간다: {from:?}");
    p.run(21_100, 22_190, |_| good());
    assert_eq!(p.m.phase, Phase::Back(p.at(21_100)));
    assert!(p.card(22_190).bar.unwrap().at > 0.98);
    assert_eq!(p.draw(22_200, &good()), Phase::Leaving(p.at(22_200)));
    assert_eq!((p.card(22_300).title, opacity(&p.m, p.at(22_300))), (TITLE_BACK, 0.5), "사라지는 동안에도 같은 창");
    assert!(blocks(&p.m));
    assert_eq!(p.draw(22_400, &good()), Phase::Off);
    assert!(!blocks(&p.m) && p.wake(22_400).is_none() && opacity(&p.m, p.at(22_400)) == 0.0);
}

#[test]
fn back_after_close_shows_nothing() {
    let run = |closing: bool| {
        let mut p = Play::new();
        p.run(0, 1000, |t| lost(basler(LossStep::Replug, t, 0)));
        if closing {
            p.m = close(p.m, p.at(1000));
        }
        p.run(1000, 200_000, |t| lost(basler(LossStep::Replug, t, 0)));
        matches!(p.draw(200_040, &good()), Phase::Back(_))
    };
    assert_eq!((run(true), run(false)), (false, true));
}

#[test]
fn held_result_waits_then_true_seconds() {
    let st = |t| lost(usual(t));
    let mut p = Play::new();
    p.clear = false;
    p.run(0, 14_000, st);
    assert_eq!((p.m.phase, p.wake(14_000)), (Phase::Off, None));
    p.clear = true;
    assert_eq!(p.draw(14_040, &st(14_040)), Phase::Up);
    let c = p.card(14_040);
    assert_eq!((c.seconds, p.rows(14_040)), (Some(14), vec![Done, Run, Wait]));
    assert_eq!(c.rows[0].check, 1.0, "보이기 전에 끝난 줄은 다 그은 체크");
    assert_eq!(c.bar.unwrap().at, motion::bar_goal(14.04, USUAL_S, USUAL_AT), "막대는 아는 자리에서 시작한다");
    p.clear = false;
    assert_eq!(p.draw(15_000, &st(15_000)), Phase::Off);
    p.draw(21_000, &good());
    p.clear = true;
    assert_eq!(p.draw(21_040, &good()), Phase::Off);
}

#[test]
fn picture_for_a_moment_does_not_blink() {
    for ok_for in [300, 1200] {
        let mut p = Play::new();
        p.run(0, 21_000, |t| lost(usual(t)));
        let again = 21_000 + ok_for;
        let mut t = 21_040;
        while t < again {
            assert_ne!(p.draw(t, &good()), Phase::Off, "{t}");
            t += 20;
        }
        let faint = opacity(&p.m, p.at(again));
        let next = |t: u64| lost(Seen { k: 8, dark_ms: t - again, ..basler(LossStep::Check, t - again, 0) });
        assert_eq!(p.draw(again, &next(again)), Phase::Up);
        assert!((opacity(&p.m, p.at(again)) - faint).abs() < 1e-6, "있던 진하기에서 이어진다");
        let c = p.card(again);
        assert_eq!((c.title, c.seconds, p.rows(again)), (TITLE_WAIT, Some(0), vec![Run, Wait, Wait]));
        assert_eq!(c.bar, Some(Bar { at: 0.0, back: false }));
    }
}

#[test]
fn new_k_is_a_new_loss() {
    let mut p = Play::new();
    p.run(0, 61_000, |t| lost(usual(t)));
    assert!(p.card(61_000).close);
    p.draw(61_250, &lost(Seen { k: 8, ..basler(LossStep::Check, 100, 0) }));
    let c = p.card(61_250);
    assert_eq!((p.m.phase, c.seconds, p.rows(61_250)), (Phase::Up, Some(0), vec![Run, Wait, Wait]));
    assert_eq!((c.close, c.bar), (true, None), "나온 닫기는 없어지지 않는다");
    p.draw(70_000, &lost(Seen { k: 8, ..basler(LossStep::Check, 100, 0) }));
    assert_eq!(p.card(70_000).seconds, Some(8));
}

fn flapping(every: u64, ok_for: u64) -> impl Fn(u64) -> Py {
    move |t| {
        let at = t % every;
        if at >= every - ok_for { good() } else { lost(Seen { k: 7 + t / every, dark_ms: at, ..basler(LossStep::Check, at, 0) }) }
    }
}

#[test]
fn flapping_camera_still_gets_close() {
    for ok_for in [0, 300, 1200] {
        let mut p = Play::new();
        p.run(0, 58_480, flapping(3000, ok_for));
        assert_eq!((p.m.phase, p.card(58_480).close), (Phase::Up, false), "{ok_for}: 60초 전에는 닫기가 없다");
        let t = 60_200;
        p.run(58_520, t, flapping(3000, ok_for));
        let c = p.card(t);
        assert_eq!((p.m.phase, c.title, c.seconds, c.close, c.bar), (Phase::Up, TITLE_WAIT, Some(0), true, None), "{ok_for}");
        p.m = close(p.m, p.at(t));
        p.run(t, t + 300, flapping(3000, ok_for));
        for i in 0..3000 {
            let t = t + 300 + i * 40;
            assert_eq!(p.draw(t, &flapping(3000, ok_for)(t)), Phase::Off, "{ok_for}: {t}");
            assert_eq!(p.wake(t), None);
        }
    }
}

#[test]
fn steady_picture_ends_the_trouble() {
    let run = |ok_for: u64, closing: bool| {
        let mut p = Play::new();
        p.run(0, 61_000, |t| lost(usual(t)));
        if closing {
            p.m = close(p.m, p.at(61_000));
            p.run(61_000, 61_300, |t| lost(usual(t)));
        }
        p.run(61_340, 61_340 + ok_for, |_| good());
        let from = 61_340 + ok_for;
        p.run(from, from + 2000, |t| lost(Seen { k: 9, dark_ms: t - from, ..basler(LossStep::Check, t - from, 0) }));
        (blocks(&p.m), p.card(from + 2000).close)
    };
    assert_eq!(run(STEADY_MS - 10, false), (true, true), "잠깐 온 화면: 닫기가 그대로 있다");
    assert_eq!(run(STEADY_MS, false), (true, false), "이어서 온 화면: 새 끊김이라 60초를 새로 센다");
    assert!(!run(STEADY_MS - 10, true).0, "잠깐 온 화면: 닫은 창은 닫힌 채다");
    assert_eq!(run(STEADY_MS, true), (true, false), "이어서 온 화면: 새 끊김은 뜬다");
}

#[test]
fn loose_cable_changes_at_most_every_3_s() {
    let flip = |every: u64| move |t: u64| lost(basler(if t / every % 2 == 0 { LossStep::Absent } else { LossStep::Picture }, t, 0));
    let run = |every: u64| {
        let (mut p, st) = (Play::new(), flip(every));
        let mut turns = vec![];
        let mut last = false;
        for i in 0..1000 {
            let t = i * 40;
            p.draw(t, &st(t));
            let now = is_amber(&p.card(t));
            if now && !last {
                turns.push(t);
            }
            last = now;
        }
        turns
    };
    assert!(run(520).is_empty());
    let slow = run(4000);
    assert!(slow.len() > 2, "길게 빠져 있으면 노란 창이 된다: {slow:?}");
    assert!(slow.windows(2).all(|w| w[1] - w[0] >= 3000), "{slow:?}");
}

#[test]
fn cannot_restart_turns_amber_at_20_s_and_has_two_rows() {
    let st = |t| lost(Seen { revive: false, ..basler(LossStep::Check, t, 0) });
    let mut p = Play::new();
    p.run(0, 19_990, st);
    let c = p.card(19_990);
    assert!(!is_amber(&c));
    assert_eq!(c.rows.iter().map(|l| l.name).collect::<Vec<_>>(), [ROW_NAMES[0], ROW_NAMES[2]]);
    p.draw(20_000, &st(20_000));
    assert!(is_amber(&p.card(20_000)));
    assert_eq!(p.rows(20_000), [Warn, Wait]);
    p.draw(20_500, &good());
    assert_eq!(p.rows(20_500), [Done, Done]);
    let mut p = Play::new();
    p.run(0, 20_000, |t| lost(basler(LossStep::Check, t, 0)));
    assert!(!is_amber(&p.card(20_000)) && p.card(20_000).rows.len() == 3);
    let back = |t| lost(Seen { revive: false, ..basler(LossStep::Picture, t, 0) });
    let mut p = Play::new();
    p.run(0, 25_000, st);
    p.run(25_040, 45_000, back);
    assert!(!is_amber(&p.card(45_000)));
    p.draw(45_040, &back(45_040));
    assert!(is_amber(&p.card(45_040)));
    assert_eq!(p.rows(45_040), [Done, Warn]);
}

#[test]
fn stopped_is_amber_at_once() {
    let mut p = Play::new();
    let st = lost(Seen { revive: false, ..starting(LossStep::Stopped, 0, 0) });
    assert_eq!(p.draw(0, &st), Phase::Up);
    let c = p.card(0);
    assert!(is_amber(&c));
    assert_eq!((c.line.as_str(), p.rows(0)), (LINE_STOPPED, vec![Warn, Wait, Wait]));
    assert_eq!(Play::new().draw(0, &lost(starting(LossStep::Check, 0, 0))), Phase::Off);
    let mut p = Play::new();
    p.run(0, 12_000, |t| lost(usual(t)));
    p.draw(12_040, &lost(Seen { revive: false, ..basler(LossStep::Stopped, 12_040, 0) }));
    assert_eq!((is_amber(&p.card(12_040)), p.card(12_040).line.as_str()), (true, LINE_STOPPED));
}

#[test]
fn frozen_state_still_gets_close() {
    let st = lost(usual(12_000));
    let mut p = Play::new();
    p.run(0, 47_990, |_| st.clone());
    assert!(!p.card(47_990).close);
    p.draw(48_000, &st);
    assert_eq!((p.card(48_000).close, p.card(48_000).seconds), (true, Some(60)));
    p.m = close(p.m, p.at(48_000));
    p.run(48_000, 48_200, |_| st.clone());
    assert!(!blocks(&p.m));
}

#[test]
fn second_loss_waiting_47_s_is_not_amber() {
    let st = |t: u64| {
        let s = if t < 47_000 { LossStep::Check } else { LossStep::Restart };
        lost(basler(s, t, u32::from(t >= 47_000)))
    };
    let mut p = Play::new();
    for i in 0..1375 {
        let t = i * 40;
        p.draw(t, &st(t));
        assert!(!is_amber(&p.card(t)) && !p.card(t).close, "{t}");
    }
    assert_eq!(p.rows(54_960), [Done, Run, Wait]);
}

#[test]
fn wake_is_set_before_the_popup_shows() {
    let st = lost(starting(LossStep::Check, 200, 0));
    let mut p = Play::new();
    p.draw(200, &st);
    assert_eq!((p.m.phase, p.wake(200)), (Phase::Off, Some(Duration::from_millis(2800))));
    assert_eq!(p.wake(1200), Some(Duration::from_millis(1800)));
    p.draw(3000, &st);
    assert_eq!((p.m.phase, p.wake(3000)), (Phase::Up, Some(motion::FRAME)));
    let mut p = Play::new();
    p.draw(0, &lost(basler(LossStep::Replug, 0, 0)));
    assert_eq!((p.wake(0), p.wake(199), p.wake(200)), (Some(motion::FRAME), Some(motion::FRAME), None));
    p.draw(5000, &lost(basler(LossStep::Absent, 5000, 0)));
    assert_eq!((p.wake(5000), p.wake(7000)), (Some(Duration::from_secs(3)), Some(Duration::from_secs(1))));
    p.draw(8000, &lost(basler(LossStep::Absent, 8000, 0)));
    assert_eq!(p.rows(8000), [Warn, Wait, Wait]);
    assert_eq!(p.wake(8000), None);
    let mut p = Play::new();
    p.run(0, 9990, |t| lost(basler(LossStep::Check, t, 0)));
    p.draw(10_000, &lost(basler(LossStep::Replug, 10_000, 0)));
    assert_eq!((p.wake(10_100), p.wake(10_250)), (Some(motion::FRAME), None));
}

#[test]
fn no_usual_time_without_a_restart() {
    let bar = |s: Seen| {
        let mut p = Play::new();
        p.draw(0, &lost(s));
        let c = p.card(0);
        assert_eq!((p.m.phase, c.seconds), (Phase::Up, Some(5)));
        c.bar.is_some()
    };
    assert!(bar(basler(LossStep::Check, 5000, 0)));
    assert!(!bar(Seen { revive: false, ..basler(LossStep::Check, 5000, 0) }), "다시 켤 수 없다");
    assert!(!bar(starting(LossStep::Check, 5000, 0)), "켤 때는 얼마나 걸릴지 모른다");
    assert!(bar(starting(LossStep::Restart, 5000, 1)), "켤 때라도 다시 켜기를 하면 안다");
    assert_eq!((usual_text().as_str(), seconds_text(14).as_str()), ("보통 25초", "14초"));
}

#[test]
fn bar_follows_and_never_passes_what_is_known() {
    let mut p = Play::new();
    let mut last = 0.0;
    for i in 0..1499 {
        let t = i * 40;
        p.draw(t, &lost(usual(t)));
        let at = p.card(t).bar.unwrap().at;
        assert!(at >= last && at <= motion::bar_goal(t as f64 / 1000.0, USUAL_S, USUAL_AT) + 1e-9, "{t}: {last} → {at}");
        last = at;
    }
    assert!((0.9..0.97).contains(&last), "{last}");
}

#[test]
fn every_other_window_hides_it() {
    let none = Cover::default();
    let covers = [
        ("기록 탭", Cover { other_tab: true, ..none }),
        ("고정한 결과", Cover { holding: true, ..none }),
        ("사진 찍는 중", Cover { capturing: true, ..none }),
        ("찍은 바로 뒤", Cover { after_capture: true, ..none }),
        ("일하는 중", Cover { busy: true, ..none }),
        ("묻는 창", Cover { ask: true, ..none }),
        ("사진 크게", Cover { photo: true, ..none }),
        ("설정 서랍", Cover { drawer: true, ..none }),
        ("등록 창", Cover { register: true, ..none }),
        ("쉬운 등록", Cover { register_easy: true, ..none }),
        ("튜닝", Cover { tuning: true, ..none }),
        ("설치 점검", Cover { doctor: true, ..none }),
        ("디버그", Cover { debug: true, ..none }),
        ("고르기 칸", Cover { popup: true, ..none }),
    ];
    for (what, c) in covers {
        let mut p = Play::new();
        assert_eq!(p.draw(0, &lost(usual(0))), Phase::Up);
        p.clear = c.clear();
        assert_eq!(p.draw(40, &lost(usual(40))), Phase::Off, "{what}");
        assert!(!blocks(&p.m) && p.wake(40).is_none(), "{what}");
        let mut p = Play::new();
        p.clear = c.clear();
        p.run(0, 30_000, |t| lost(usual(t)));
        assert_eq!(p.m.phase, Phase::Off, "{what}");
        p.clear = none.clear();
        assert_eq!(p.draw(30_040, &lost(usual(30_040))), Phase::Up, "{what}");
    }
}

#[test]
fn broken_or_missing_key_is_no_popup() {
    let good_one = r#"{"step": "check", "down_ms": 9000, "dark_ms": 12000, "requests": 0, "start": false, "revive": true, "k": 7}"#;
    let of = |loss: &str| py(&format!(r#"{{"camera_ok": false, "camera_loss": {loss}}}"#));
    assert!(read(&of(good_one)).is_some());
    assert_eq!(Play::new().draw(0, &of(good_one)), Phase::Up);
    let broken = [
        good_one.replace("check", "nope"),
        good_one.replace("\"check\"", "3"),
        good_one.replace("9000", "-1"),
        good_one.replace("12000", "\"x\""),
        good_one.replace("12000", "1.5"),
        good_one.replace("\"requests\": 0, ", ""),
        good_one.replace("false", "0"),
        good_one.replace("true", "null"),
        good_one.replace("\"k\": 7", "\"k\": null"),
        "null".into(),
        "[]".into(),
        "\"check\"".into(),
    ];
    for b in &broken {
        assert_ne!(b, good_one);
        assert_eq!(read(&of(b)), None, "{b}");
        assert_eq!(Play::new().draw(0, &of(b)), Phase::Off, "{b}");
    }
    assert_eq!(Play::new().draw(0, &py(r#"{"camera_ok": false}"#)), Phase::Off);
    assert_eq!(Play::new().draw(0, &Py::Null), Phase::Off);
    assert_eq!(Play::new().draw(0, &py(&format!(r#"{{"camera_ok": true, "camera_loss": {good_one}}}"#))), Phase::Off);
    let mut p = Play::new();
    p.draw(0, &of(good_one));
    assert_eq!(p.draw(1000, &py(r#"{"camera_ok": false}"#)), Phase::Leaving(p.at(1000)));
    assert_eq!(p.card(1000).title, TITLE_WAIT);
    assert_eq!(p.draw(1200, &py(r#"{"camera_ok": false}"#)), Phase::Off);
    Play::new().draw(0, &of(&good_one.replace("9000", "18446744073709551615").replace("12000", "18446744073709551615")));
}

#[test]
fn wake_is_none_when_off() {
    assert_eq!(wake(&Model::default(), Instant::now()), None);
    let mut p = Play::new();
    p.run(0, 1000, |_| good());
    assert_eq!(p.wake(1000), None);
    let early = lost(starting(LossStep::Check, 100, 0));
    p.clear = false;
    p.draw(1100, &early);
    assert_eq!(p.wake(1100), None);
    p.clear = true;
    p.draw(1140, &early);
    assert!(p.wake(1140).is_some());
}

#[test]
fn close_needs_the_button_and_fades() {
    let mut p = Play::new();
    p.draw(0, &lost(usual(0)));
    assert_eq!(close(p.m, p.at(0)), p.m, "하얀 창에는 닫기가 없다");
    p.run(40, 1000, |t| lost(basler(LossStep::Replug, t, 0)));
    let m = close(p.m, p.at(1000));
    assert_eq!((m.phase, blocks(&m)), (Phase::Leaving(p.at(1000)), true));
    assert_eq!(close(m, p.at(1100)), m, "사라지는 동안 한 번 더 눌러도 같다");
    assert_eq!((opacity(&m, p.at(1000)), opacity(&m, p.at(1100)), opacity(&m, p.at(1200))), (1.0, 0.5, 0.0));
    assert!(is_amber(&card(&m, p.at(1100), None)), "사라지는 동안에도 같은 창");
}

#[test]
fn words_are_the_agreed_ones() {
    let all = [TITLE_WAIT, TITLE_HAND, TITLE_BACK, LINE_AGAIN, LINE_START, LINE_REPLUG, LINE_STOPPED, CLOSE_TEXT, ROW_NAMES[0], ROW_NAMES[1], ROW_NAMES[2]];
    assert!(all.iter().all(|t| !t.contains("저절로") && !t.contains("마우스")), "{all:?}");
    assert!(LINE_AGAIN.starts_with("자동으로") && LINE_START.starts_with("자동으로"));
}
