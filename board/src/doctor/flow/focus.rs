//! 초점 맞추기 안내.
//! 입력: 이어진 화면 여러 장. 출력: 선명도, 가장 좋았던 값과의 비, 맞았는지.
//! 1) 라플라시안의 분산에서 이웃 화면의 차이로 구한 잡음을 빼고 밝기로 나눠 선명도를 만든다.
//! 2) 최근 값의 중앙값을 따라가며 가장 높은 값을 기억한다.
//! 3) 봉우리의 양쪽에서 값이 떨어지는 것을 봐야 진짜 최고점으로 받는다.
//! 4) 최고점 가까이에 일정 시간 머물면 맞은 것으로 한다.
//! 5) 밝기가 바뀌거나 화면이 흔들리면 세던 시간을 버린다.

use super::super::scale::median;
use crate::camera::{FocusPlane, brightness, focus_plane, lap_var};
use crate::cv::Image;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const FRAMES: usize = 3;
pub const FALL: f64 = 0.80;
pub const NOISE_PART: f64 = 0.30;
pub const AT: f64 = 0.90;
pub const LEAVE: f64 = 0.85;
pub const NEW_BEST: f64 = 1.03;
pub const SAME_PEAK: f64 = 1.15;
pub const MOVING: f64 = 1.6;
pub const NOISE_KEEP: usize = 20;
pub const SHADE: f64 = 0.10;
pub const SHADE_STEADY: f64 = 0.05;
pub const SHADE_HOLD: Duration = Duration::from_secs(2);
pub const HOLD: Duration = Duration::from_secs(3);
pub const HOLD_COUNT: u32 = 4;
pub const GAP: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Focus {
    pub score: f64,
    pub noise: f64,
    pub clean: f64,
    pub brightness: f64,
}

impl Focus {
    fn noise_part(&self) -> f64 {
        self.noise / self.brightness.max(1.0) * 100.0
    }
}

pub fn measure(frames: &[&Image]) -> Option<Focus> {
    let planes: Vec<FocusPlane> = frames.iter().map(|f| focus_plane(f)).collect::<Option<_>>()?;
    let bright: Vec<f64> = frames.iter().map(|f| brightness(f)).collect::<Option<_>>()?;
    if planes.len() < 2 || planes.iter().any(|p| (p.w, p.h) != (planes[0].w, planes[0].h)) {
        return None;
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let score = mean(&planes.iter().map(lap_var).collect::<Vec<_>>());
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let noise = mean(&planes.windows(2).map(|p| lap_var(&FocusPlane { w: p[0].w, h: p[0].h, v: p[0].v.iter().zip(&p[1].v).map(|(a, b)| (a - b) * half).collect() })).collect::<Vec<_>>());
    let b = mean(&bright);
    Some(Focus { score, noise, clean: (score - noise).max(0.0) / b.max(1.0) * 100.0, brightness: b })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusState {
    Waiting,
    Turning,
    Passed,
    AtBest,
    Held,
}

#[derive(Clone, Debug, Default)]
pub struct Peak {
    last_k: Option<u64>,
    last_at: Option<Instant>,
    noises: VecDeque<f64>,
    recent: VecDeque<f64>,
    ref_b: Option<f64>,
    other: Option<(f64, Instant)>,
    v: Option<f64>,
    best: Option<f64>,
    low: Option<f64>,
    low_before: f64,
    falls: u32,
    fallen: bool,
    proven: bool,
    proof: f64,
    at_best: bool,
    hold: Option<(Instant, u32)>,
    held: bool,
}

impl Peak {
    pub fn new() -> Peak {
        Peak::default()
    }

    pub fn push(&mut self, k: u64, f: &Focus, now: Instant) -> FocusState {
        if self.last_k == Some(k) || ![f.noise, f.clean, f.brightness].iter().all(|x| x.is_finite()) {
            return self.state();
        }
        self.last_k = Some(k);
        if self.last_at.is_some_and(|t| now.saturating_duration_since(t) > GAP) {
            self.disturbed();
        }
        self.last_at = Some(now);
        let noise = f.noise_part();
        let usual = median(self.noises.make_contiguous()).filter(|m| *m > 0.0);
        self.noises.push_back(noise);
        if self.noises.len() > NOISE_KEEP {
            self.noises.pop_front();
        }
        if usual.is_some_and(|m| noise > MOVING * m) || self.shaded(f.brightness, now) {
            self.disturbed();
            return self.state();
        }
        self.recent.push_back(f.clean);
        if self.recent.len() > 3 {
            self.recent.pop_front();
        }
        if self.recent.len() == 3
            && let Some(v) = median(self.recent.make_contiguous())
        {
            let part = NOISE_PART * median(self.noises.make_contiguous()).unwrap_or(0.0);
            self.step(v, part, now);
        }
        self.state()
    }

    fn shaded(&mut self, b: f64, now: Instant) -> bool {
        let r = *self.ref_b.get_or_insert(b);
        if (b - r).abs() <= SHADE * r {
            self.other = None;
            return false;
        }
        match self.other {
            Some((o, t)) if (b - o).abs() <= SHADE_STEADY * o => {
                if now.saturating_duration_since(t) < SHADE_HOLD {
                    return true;
                }
                *self = Peak { last_k: self.last_k, last_at: self.last_at, noises: std::mem::take(&mut self.noises), ref_b: Some(b), ..Peak::default() };
                false
            }
            _ => {
                self.other = Some((b, now));
                true
            }
        }
    }

    fn disturbed(&mut self) {
        self.hold = None;
    }

    fn step(&mut self, v: f64, part: f64, now: Instant) {
        self.v = Some(v);
        let low = self.low.map_or(v, |l| l.min(v));
        self.low = Some(low);
        let over = if self.proven { NEW_BEST } else { 1.0 };
        let best = match self.best {
            Some(b) if v <= over * b => b,
            Some(_) if self.proven && v <= SAME_PEAK * self.proof => {
                (self.best, self.hold) = (Some(v), None);
                v
            }
            _ => {
                (self.best, self.low_before, self.falls, self.fallen) = (Some(v), low, 0, false);
                (self.proven, self.at_best, self.hold, self.held) = (false, false, None, false);
                v
            }
        };
        if v <= FALL * best && best - v >= part {
            self.falls += u32::from(!self.fallen);
            self.fallen = true;
        } else if v >= AT * best {
            self.fallen = false;
        }
        let rise = self.low_before <= FALL * best && best - self.low_before >= part;
        if !self.proven {
            if best <= 0.0 || best < part || !((rise && self.falls >= 1) || self.falls >= 2) {
                return;
            }
            (self.proven, self.proof) = (true, best);
        }
        let edge = if self.at_best { LEAVE } else { AT };
        self.at_best = v >= edge * best;
        if !self.at_best {
            (self.hold, self.held) = (None, false);
        } else if v < AT * best {
            self.hold = None;
        } else {
            let (t, n) = self.hold.map_or((now, 1), |(t, n)| (t, n + 1));
            self.hold = Some((t, n));
            self.held |= n >= HOLD_COUNT && now.saturating_duration_since(t) >= HOLD;
        }
    }

    pub fn state(&self) -> FocusState {
        match self.v {
            None => FocusState::Waiting,
            Some(_) if !self.proven => FocusState::Turning,
            Some(_) if !self.at_best => FocusState::Passed,
            Some(_) if !self.held => FocusState::AtBest,
            Some(_) => FocusState::Held,
        }
    }

    pub fn v(&self) -> Option<f64> {
        self.v
    }

    pub fn best(&self) -> Option<f64> {
        self.best
    }

    pub fn proven(&self) -> bool {
        self.proven
    }

    pub fn meter(&self) -> f64 {
        match (self.v, self.best) {
            (Some(v), Some(b)) if b > 0.0 => (v / b).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    pub fn waited(&self, now: Instant) -> f64 {
        if self.held {
            return 1.0;
        }
        self.hold.map_or(0.0, |(t, _)| (now.saturating_duration_since(t).as_secs_f64() / HOLD.as_secs_f64()).min(1.0))
    }
}
