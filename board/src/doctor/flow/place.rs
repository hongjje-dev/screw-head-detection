//! 부품이 안내 틀 안에 놓였는지 판정한다.
//! 입력: 틀 상자, 높이 판정, 확신한 면, 찾은 나사 수, 자리 맞춤.
//! 출력: 다른 면, 작음, 큼, 돌리기, 옮기기, 다 안 보임, 들어옴 가운데 하나.
//! 1) 지금 틀과 목표 틀을 만들고 꼭짓점의 차이를 측정한다. 180도 돌려 놓은 것도 받는다.
//! 2) 위의 순서로 걸리는 첫 이유를 답으로 한다.
//! 3) 들어올 때보다 나갈 때의 한도를 크게 두어 답이 깜빡이지 않게 한다.

use super::super::frame::{self, Quad};
use super::super::scale::Fit;
use super::super::size::wants_wide;
use super::super::wide;
use super::super::{EPS, HEIGHT_BAND, HEIGHT_EDGE, HEIGHT_FACE, Light, Verdict};

pub const NEAR_PX: f64 = 40.0;
pub const LEAVE_PX: f64 = 55.0;
pub const BASE_W: f64 = 1024.0;
pub const TURN_DEG: f64 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placed {
    None,
    OtherFace,
    Turn,
    Shift { dx: f64, dy: f64 },
    Small,
    Big,
    NotAll,
    In,
}

impl Placed {
    pub fn key(&self) -> &'static str {
        match self {
            Placed::None => "none",
            Placed::OtherFace => "other_face",
            Placed::Turn => "turn",
            Placed::Shift { .. } => "shift",
            Placed::Small => "small",
            Placed::Big => "big",
            Placed::NotAll => "not_all",
            Placed::In => "in",
        }
    }

    pub fn of(key: &str, dx: f64, dy: f64) -> Option<Placed> {
        [Placed::None, Placed::OtherFace, Placed::Turn, Placed::Shift { dx, dy }, Placed::Small, Placed::Big, Placed::NotAll, Placed::In].into_iter().find(|p| p.key() == key)
    }
}

#[derive(Clone, Debug)]
pub struct PlaceIn<'a> {
    pub bx: &'a [f64; 4],
    pub height: &'a Verdict,
    pub target: f64,
    pub sure: Option<u32>,
    pub found: usize,
    pub expected: usize,
    pub own: Option<&'a Fit>,
    pub wide: Option<&'a Fit>,
    pub frame_w: f64,
    pub was_in: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub placed: Placed,
    pub off: Option<f64>,
    pub goal: Quad,
    pub live: Option<Quad>,
}

pub fn wide_fit(height: &Verdict, spots: Option<&[[f64; 3]]>, dets: &[[f64; 4]], frame_w: f64) -> Option<Fit> {
    if wants_wide(height) { wide::fit(spots?, dets, frame_w) } else { None }
}

fn centre(q: &Quad) -> [f64; 2] {
    [q.iter().map(|p| p[0]).sum::<f64>() / 4.0, q.iter().map(|p| p[1]).sum::<f64>() / 4.0]
}

pub fn corner_off(live: &Quad, goal: &Quad) -> f64 {
    let far = |turn: usize| (0..4).map(|i| (live[i][0] - goal[(i + turn) % 4][0]).hypot(live[i][1] - goal[(i + turn) % 4][1])).fold(0.0, f64::max);
    far(0).min(far(2))
}

pub fn turned_by(angle: f64) -> f64 {
    let a = angle.rem_euclid(180.0);
    a.min(180.0 - a)
}

pub fn place(i: &PlaceIn) -> Place {
    let goal = frame::no_fit(i.bx, i.target);
    let other = i.sure.is_some_and(|f| f != HEIGHT_FACE);
    let fit = if other { None } else { i.own.or(i.wide.filter(|_| i.sure.is_none())) };
    let Some(fit) = fit else {
        let placed = match i.sure {
            Some(_) if other => Placed::OtherFace,
            Some(_) => Placed::NotAll,
            None => Placed::None,
        };
        return Place { placed, off: None, goal, live: None };
    };
    let live = frame::carried(i.bx, &fit.t);
    let off = corner_off(&live, &goal);
    Place { placed: judge(i, fit, &live, &goal, off), off: Some(off), goal, live: Some(live) }
}

fn judge(i: &PlaceIn, fit: &Fit, live: &Quad, goal: &Quad, off: f64) -> Placed {
    let edge = if i.own.is_some() { 0.0 } else { HEIGHT_EDGE };
    let band = HEIGHT_BAND + edge + EPS;
    let d = fit.e - i.target;
    if d < -band {
        return Placed::Small;
    }
    if d > band {
        return Placed::Big;
    }
    let turned = turned_by(fit.angle);
    if turned > TURN_DEG {
        return Placed::Turn;
    }
    let near = if i.was_in { LEAVE_PX } else { NEAR_PX };
    if off > near * i.frame_w / BASE_W {
        let (c, g) = (centre(live), centre(goal));
        let (dx, dy) = (g[0] - c[0], g[1] - c[1]);
        let half = (goal[0][0] - goal[2][0]).hypot(goal[0][1] - goal[2][1]) / 2.0;
        let by_turn = 2.0 * half * (turned / 2.0).to_radians().sin();
        return if by_turn > dx.hypot(dy) { Placed::Turn } else { Placed::Shift { dx, dy } };
    }
    match i.own {
        None => Placed::None,
        Some(_) if i.height.light == Light::Green && i.expected > 0 && i.found >= i.expected => Placed::In,
        Some(_) => Placed::NotAll,
    }
}
