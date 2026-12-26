//! 점검하는 동안 화면 밝기를 목표에 맞춘다.
//! 입력: 지금 밝기와 노출, 게인. 출력: 다음에 걸 노출과 게인, 끝난 상태.
//! 1) 밝기를 유지하면서 노출을 길게, 게인을 낮게 바꾼 값에서 시작한다.
//! 2) 화면의 밝기를 측정하고 다음 값을 셈한다. 정해진 횟수까지만 되풀이한다.
//! 3) 목표에 가장 가까웠던 값으로 돌아가 다시 확인한다.
//! 4) 더 바꿀 수 없으면 막힘(stuck)으로 끝낸다.
//! Rise 는 밝기가 뚜렷이 올라 머물 때 다시 해 볼 때라고 알린다.

use crate::tuning_fit::{BAND, Limits, Move, TARGET, TOLERANCE, next_move};
use crate::tuning_search::{Combo, snap};
use std::time::{Duration, Instant};

pub const GOAL: f64 = TARGET;
pub const OK_LOW: f64 = BAND.0;
pub const ROUNDS: usize = 5;
pub const RETRY: f64 = 1.15;
pub const RETRY_MIN: f64 = 2.0;

pub fn exposure_db(a: f64, b: f64) -> f64 {
    20.0 * (a / b).log10()
}

pub fn start(cur: &Combo, lim: &Limits) -> Combo {
    let of = |e: f64| {
        let g = cur.gain_db + exposure_db(cur.exposure_us, e);
        (g >= lim.gain.lo - 1e-9 && g <= lim.gain.hi + 1e-9).then(|| snap(g, &lim.gain)).flatten().map(|gain_db| Combo { exposure_us: e, gain_db, gamma: lim.gamma })
    };
    lim.exposures.iter().rev().find_map(|&e| of(e)).unwrap_or(Combo { gamma: lim.gamma, ..*cur })
}

pub fn fine(brightness: f64, autos_off: bool) -> bool {
    autos_off && (brightness - GOAL).abs() <= TOLERANCE
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub combo: Combo,
    pub brightness: f64,
    pub reached: bool,
    pub stuck: bool,
}

impl Light {
    pub fn as_is(combo: Combo, brightness: f64) -> Light {
        Light { combo, brightness, reached: (brightness - GOAL).abs() <= TOLERANCE, stuck: false }
    }

    pub fn ok(&self) -> bool {
        self.brightness >= OK_LOW
    }
}

pub fn bring<E>(cur: &Combo, lim: &Limits, shot: &mut dyn FnMut(&Combo) -> Result<(Combo, f64), E>) -> Result<Light, E> {
    let (mut last, mut b) = shot(&start(cur, lim))?;
    let mut best = (last, b);
    let mut stuck = false;
    for _ in 1..ROUNDS {
        let next = match next_move(&last, b, GOAL, lim) {
            Move::Hold => break,
            Move::Stuck => {
                stuck = true;
                break;
            }
            Move::Set(n) => n,
        };
        let (got, seen) = shot(&next)?;
        stuck = got == last;
        (last, b) = (got, seen);
        if (b - GOAL).abs() < (best.1 - GOAL).abs() {
            best = (last, b);
        }
        if stuck {
            break;
        }
    }
    if best.0 != last {
        best = shot(&best.0)?;
    }
    let stuck = stuck || matches!(next_move(&best.0, best.1, GOAL, lim), Move::Stuck);
    Ok(Light { stuck, ..Light::as_is(best.0, best.1) })
}

pub fn retry(b_now: f64, b_ref: f64) -> bool {
    b_now >= RETRY * b_ref && b_now - b_ref >= RETRY_MIN
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rise {
    base: f64,
    hold: Duration,
    since: Option<Instant>,
}

impl Rise {
    pub fn new(base: f64, hold: Duration) -> Rise {
        Rise { base, hold, since: None }
    }

    pub fn push(&mut self, b: f64, now: Instant) -> bool {
        if !retry(b, self.base) {
            self.since = None;
            return false;
        }
        if now.saturating_duration_since(*self.since.get_or_insert(now)) < self.hold {
            return false;
        }
        (self.base, self.since) = (b, None);
        true
    }
}
