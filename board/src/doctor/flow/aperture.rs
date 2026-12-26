//! 렌즈 조리개를 몇으로 맞출지 정한다.
//! 입력: 지금 밝기, 노출, 게인, 카메라 한도, 지금 조리개 숫자.
//! 출력: 맞출 조리개 숫자, 또는 조명을 더 밝게 하라는 답.
//! 1) 노출과 게인을 더 올릴 수 있는 여유를 dB 로 셈한다.
//! 2) 조리개를 한 칸 조일 때 드는 빛을 여유에서 뺀다.
//! 3) 여유가 되면 더 조인 숫자, 조금 모자라면 한 칸 연 숫자를 권한다.
//! 4) 여유가 없어도 밝기가 되면 지금 숫자, 어두우면 한 칸 열기를 권한다.

use super::light::{GOAL, Light, exposure_db};
use crate::tuning_fit::{Limits, TOLERANCE};
use crate::tuning_search::Combo;

pub const RING: [f64; 6] = [2.0, 2.8, 4.0, 5.6, 8.0, 11.0];
pub const RECOMMEND: f64 = 4.0;
pub const RECOMMEND_LOW: f64 = 2.8;
pub const RING_NOW: f64 = 2.0;
pub const STOP_DB: f64 = 6.02;
pub const SLACK_DB: f64 = 4.0;

pub fn ring_of(n: f64) -> Option<f64> {
    index(n).map(|i| RING[i])
}

fn index(n: f64) -> Option<usize> {
    RING.iter().position(|r| (r - n).abs() < 1e-6)
}

pub fn ring_now(confirmed: Option<f64>, logged: Option<f64>) -> f64 {
    confirmed.and_then(ring_of).or_else(|| logged.and_then(ring_of)).unwrap_or(RING_NOW)
}

pub fn text(n: f64) -> String {
    if n.fract() == 0.0 { format!("{n:.0}") } else { format!("{n:.1}") }
}

pub fn particle(n: f64) -> &'static str {
    if n == 2.0 || n == 4.0 { "를" } else { "을" }
}

pub fn left_db(c: &Combo, lim: &Limits) -> f64 {
    let longest = lim.exposures.last().copied().unwrap_or(c.exposure_us);
    exposure_db(longest, c.exposure_us) + lim.gain.hi - c.gain_db
}

pub fn need_db(from: f64, to: f64) -> f64 {
    let at = |n: f64| index(n).unwrap_or(0) as f64;
    STOP_DB * (at(to) - at(from))
}

pub fn open_one(n: f64) -> Option<f64> {
    RING.get(index(n)?.checked_sub(1)?).copied()
}

pub fn dark_ring(known: Option<f64>) -> Option<(f64, f64)> {
    let n = known.and_then(ring_of)?;
    Some((n, open_one(n)?))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Advice {
    Set { n: f64, low: bool },
    MoreLight,
}

pub fn recommend(light: &Light, lim: &Limits, ring: f64) -> Advice {
    let ring = ring_of(ring).unwrap_or(RING_NOW);
    if need_db(ring, RECOMMEND) < 0.0 {
        return Advice::Set { n: RECOMMEND, low: !light.ok() };
    }
    let bright = light.reached || light.brightness > GOAL + TOLERANCE;
    let left = left_db(&light.combo, lim);
    if bright && left >= need_db(ring, RECOMMEND) {
        Advice::Set { n: RECOMMEND, low: false }
    } else if bright && left + SLACK_DB >= need_db(ring, RECOMMEND_LOW) {
        Advice::Set { n: RECOMMEND_LOW, low: true }
    } else if light.ok() {
        Advice::Set { n: ring, low: true }
    } else {
        lower(ring)
    }
}

pub fn lower(n: f64) -> Advice {
    open_one(n).map_or(Advice::MoreLight, |n| Advice::Set { n, low: true })
}
