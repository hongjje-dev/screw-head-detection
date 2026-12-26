//! 움직임에 쓰는 셈.
//! 도는 고리, 체크 획, 서서히 나타나기, 진행 막대, 지나가는 빛의 시간별 값을 준다.

use std::time::{Duration, Instant};

pub const TURN_MS: f64 = 1100.0;
pub const ARC_DEG: f64 = 110.0;
pub const CHECK_MS: f64 = 250.0;
pub const FADE_MS: f64 = 200.0;
pub const SHEEN_MS: f64 = 1600.0;
pub const BAR_TAU_S: f64 = 0.25;
pub const FRAME: Duration = Duration::from_millis(40);

pub fn ms_since(from: Instant, now: Instant) -> f64 {
    now.saturating_duration_since(from).as_secs_f64() * 1000.0
}

fn unit(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

pub fn ease_out(q: f64) -> f64 {
    1.0 - (1.0 - unit(q)).powi(3)
}

pub fn turn(ms: f64) -> f64 {
    360.0 * phase(ms, TURN_MS)
}

fn phase(ms: f64, every: f64) -> f64 {
    let p = ms.rem_euclid(every) / every;
    if p < 1.0 { p } else { 0.0 }
}

pub fn arc(start: f64, sweep: f64, n: usize) -> Vec<[f64; 2]> {
    let n = n.max(1);
    (0..=n)
        .map(|i| {
            let a = (start + sweep * i as f64 / n as f64).to_radians();
            [a.cos(), a.sin()]
        })
        .collect()
}

pub fn check(ms: f64) -> f64 {
    ease_out(ms / CHECK_MS)
}

pub const CHECK_LINE: [[f64; 2]; 3] = [[-0.45, 0.02], [-0.10, 0.36], [0.48, -0.32]];

pub fn stroke(q: f64) -> Vec<[f64; 2]> {
    let q = unit(q);
    if q <= 0.0 {
        return vec![];
    }
    if q >= 1.0 {
        return CHECK_LINE.to_vec();
    }
    let len = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
    let total: f64 = CHECK_LINE.windows(2).map(|w| len(w[0], w[1])).sum();
    let mut left = q * total;
    let mut out = vec![CHECK_LINE[0]];
    for w in CHECK_LINE.windows(2) {
        let n = len(w[0], w[1]);
        if left < n {
            let g = left / n;
            out.push([w[0][0] + (w[1][0] - w[0][0]) * g, w[0][1] + (w[1][1] - w[0][1]) * g]);
            break;
        }
        out.push(w[1]);
        left -= n;
    }
    out
}

pub fn fade(ms: f64) -> f64 {
    unit(ms / FADE_MS)
}

pub fn bar_goal(t_s: f64, usual_s: f64, at: f64) -> f64 {
    let (t, at) = (if t_s.is_nan() { 0.0 } else { t_s.max(0.0) }, unit(at));
    if t <= usual_s { unit(at * t / usual_s) } else { at + (1.0 - at) * 0.7 * (1.0 - (-(t - usual_s) / usual_s).exp()) }
}

pub fn bar(shown: f64, goal: f64, dt_s: f64) -> f64 {
    if goal <= shown {
        return shown;
    }
    let step = unit(1.0 - (-dt_s.max(0.0) / BAR_TAU_S).exp());
    (shown + (goal - shown) * step).min(goal)
}

pub fn toward(shown: f64, goal: f64, dt_s: f64, near: f64) -> f64 {
    let v = shown + (goal - shown) * unit(1.0 - (-dt_s.max(0.0) / BAR_TAU_S).exp());
    if (goal - v).abs() <= near || v.is_nan() { goal } else { v }
}

pub fn sheen(ms: f64, a: f64, b: f64, half: f64) -> f64 {
    a - half + (b - a + 2.0 * half) * phase(ms, SHEEN_MS)
}

pub fn glow(x: f64, center: f64, half: f64, a: f64, b: f64) -> f64 {
    if x < a || x > b || half <= 0.0 { 0.0 } else { unit(1.0 - (x - center).abs() / half) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: f64 = 25.0;
    const AT: f64 = 0.90;

    #[test]
    fn bar_never_full_and_never_back() {
        let mut last = -1.0;
        for i in 0..=36_000 {
            let t = i as f64 / 10.0;
            let g = bar_goal(t, USUAL, AT);
            assert!(g >= last, "t={t}: 뒤로 가지 않는다");
            assert!((0.0..=0.97 + 1e-9).contains(&g), "t={t}: 끝까지 차지 않는다 ({g})");
            last = g;
        }
        assert_eq!(bar_goal(0.0, USUAL, AT), 0.0);
        assert!((bar_goal(12.5, USUAL, AT) - 0.45).abs() < 1e-9);
        assert!((bar_goal(25.0, USUAL, AT) - 0.90).abs() < 1e-9, "보통 걸리는 시간에 눈금 자리");
        assert!((bar_goal(25.0001, USUAL, AT) - 0.90).abs() < 1e-4, "눈금에서 튀지 않는다");
        assert!((bar_goal(50.0, USUAL, AT) - (0.90 + 0.07 * (1.0 - (-1f64).exp()))).abs() < 1e-9);
        assert!(bar_goal(3600.0, USUAL, AT) > 0.969, "그래도 계속 간다");
        assert_eq!((bar_goal(-5.0, USUAL, AT), bar_goal(f64::NAN, USUAL, AT)), (0.0, 0.0));
    }

    #[test]
    fn bar_eases_and_never_passes_the_goal() {
        assert!((bar(0.0, 1.0, 0.25) - 0.632).abs() < 0.001);
        assert!(bar(0.0, 1.0, 1.1) > 0.98);
        let split = (0..10).fold(0.2, |v, _| bar(v, 0.9, 0.04));
        assert!((split - bar(0.2, 0.9, 0.4)).abs() < 1e-9);
        let mut v = 0.0;
        for i in 0..2000 {
            let goal = bar_goal(i as f64 * 0.04, USUAL, AT);
            let next = bar(v, goal, 0.04);
            assert!(next >= v && next <= goal, "{i}: {v} → {next} (갈 자리 {goal})");
            v = next;
        }
        assert!(v > 0.9);
        assert_eq!(bar(0.5, 0.3, 1.0), 0.5, "갈 자리가 뒤에 있으면 선다");
        assert_eq!(bar(0.5, 0.9, 0.0), 0.5);
        assert_eq!(bar(0.5, 0.9, -1.0), 0.5);
        assert_eq!(bar(0.5, 0.9, 1e9), 0.9);
    }

    #[test]
    fn toward_goes_both_ways_and_stops() {
        for (from, goal) in [(20.0, 100.0), (100.0, 20.0)] {
            let mut v = from;
            let mut n = 0;
            while v != goal {
                let next = toward(v, goal, 0.04, 0.3);
                assert!((goal - next).abs() < (goal - v).abs(), "늘 가까워진다: {v} → {next}");
                assert!((from.min(goal)..=from.max(goal)).contains(&next), "넘지 않는다");
                (v, n) = (next, n + 1);
                assert!(n < 60, "2 초 안에 닿는다");
            }
            assert!(n > 10, "한 번에 튀지 않는다 ({n})");
        }
        assert_eq!((toward(5.0, 9.0, 0.0, 0.1), toward(5.0, 9.0, -1.0, 0.1), toward(5.0, 9.0, 1e9, 0.1)), (5.0, 5.0, 9.0));
        assert_eq!(toward(f64::NAN, 9.0, 0.1, 0.1), 9.0);
    }

    #[test]
    fn check_and_fade_end_exactly() {
        assert_eq!((check(0.0), check(CHECK_MS), check(CHECK_MS * 9.0)), (0.0, 1.0, 1.0));
        assert_eq!((fade(0.0), fade(FADE_MS / 2.0), fade(FADE_MS), fade(1e9)), (0.0, 0.5, 1.0, 1.0));
        assert_eq!((check(-5.0), fade(-5.0), fade(f64::NAN)), (0.0, 0.0, 0.0));
        assert!(check(60.0) > 60.0 / CHECK_MS, "처음에 빠르다");
        assert!((1..=250).all(|i| check(i as f64) > check(i as f64 - 1.0)));
        assert!(stroke(0.0).is_empty());
        assert_eq!(stroke(1.0), CHECK_LINE);
        assert_eq!((stroke(0.2).len(), stroke(0.7).len()), (2, 3));
        assert_eq!((stroke(0.7)[0], stroke(0.7)[1]), (CHECK_LINE[0], CHECK_LINE[1]));
        let len = |p: &[[f64; 2]]| p.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>();
        for i in 1..=20 {
            let q = i as f64 / 20.0;
            assert!((len(&stroke(q)) - q * len(&CHECK_LINE)).abs() < 1e-9, "{q}");
        }
    }

    #[test]
    fn sheen_stays_inside() {
        let (a, b, half) = (100.0, 180.0, 40.0);
        let mut lit = 0;
        for ms in 0..3200 {
            let c = sheen(ms as f64, a, b, half);
            assert!((a - half..=b + half).contains(&c), "{ms}: {c}");
            for x in 0..300 {
                let g = glow(x as f64, c, half, a, b);
                assert!((0.0..=1.0).contains(&g));
                assert!(g == 0.0 || (a..=b).contains(&(x as f64)), "{ms}: 찬 부분 밖 {x} 에 빛이 있다");
                lit += usize::from(g > 0.5);
            }
        }
        assert!(lit > 0, "찬 부분에는 빛이 있다");
        assert!([0.0, SHEEN_MS - 0.001].iter().all(|ms| glow(140.0, sheen(*ms, a, b, half), half, a, b) == 0.0));
        assert_eq!(glow(140.0, 140.0, 0.0, a, b), 0.0);
        assert_eq!(glow(100.0, 100.0, half, 100.0, 100.0), 1.0, "빈 막대에서도 죽지 않는다");
    }

    #[test]
    fn ring_turns_all_the_way_around() {
        assert_eq!((turn(0.0), turn(TURN_MS / 4.0), turn(TURN_MS)), (0.0, 90.0, 0.0));
        assert!((0..5000).all(|ms| (0.0..360.0).contains(&turn(ms as f64))));
        assert!((0.0..360.0).contains(&turn(-1e-20)) && (0.0..360.0).contains(&turn(f64::INFINITY)));
        let p = arc(0.0, 90.0, 9);
        assert_eq!(p.len(), 10);
        assert!((p[0][0] - 1.0).abs() < 1e-9 && (p[9][1] - 1.0).abs() < 1e-9, "오른쪽에서 아래로 (시계 방향)");
        assert!(p.iter().all(|q| (q[0].hypot(q[1]) - 1.0).abs() < 1e-9));
        assert_eq!(arc(0.0, 90.0, 0).len(), 2);
    }

    #[test]
    fn ms_since_never_goes_below_zero() {
        let t = Instant::now();
        assert_eq!(ms_since(t, t + Duration::from_millis(250)), 250.0);
        assert_eq!(ms_since(t + Duration::from_secs(1), t), 0.0);
    }
}
