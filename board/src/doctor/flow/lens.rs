//! 렌즈 그림에 쓰는 숫자.
//! 입력: 조리개 숫자. 출력: 눈금과 숫자의 각도, 고정 나사의 각도, 띠의 폭.
//! 지금 숫자에서 맞출 숫자까지 돌릴 각도와 방향도 셈한다.

use super::aperture::RING_NOW;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Digit {
    pub text: &'static str,
    pub n: Option<f64>,
    pub num: f64,
    pub tick: f64,
}

const fn d(text: &'static str, n: Option<f64>, num: f64, tick: f64) -> Digit {
    Digit { text, n, num, tick }
}

pub const DIGITS: [Digit; 7] = [
    d("C", None, -50.5, -35.8),
    d("11", Some(11.0), -36.1, -25.4),
    d("8", Some(8.0), -25.7, -23.3),
    d("5.6", Some(5.6), -13.6, -20.6),
    d("4", Some(4.0), -1.8, -15.0),
    d("2.8", Some(2.8), 10.2, -0.3),
    d("2", Some(2.0), 23.1, 7.4),
];
pub const MARK: f64 = 7.4;
pub const APERTURE_SCREW: f64 = 46.5;
pub const FOCUS_SCREW: f64 = 80.0;

pub const BANDS: [(&str, f64, f64); 6] = [("body", 0.24, 1.06), ("mount", 0.22, 0.98), ("aperture", 0.50, 1.00), ("fixed", 0.32, 1.00), ("focus", 0.44, 1.015), ("front", 0.24, 1.00)];

pub fn x(deg: f64) -> f64 {
    deg.to_radians().sin()
}

fn tick(n: f64) -> f64 {
    let of = |n: f64| DIGITS.iter().find(|d| d.n.is_some_and(|m| (m - n).abs() < 1e-6)).map(|d| d.tick);
    of(n).or_else(|| of(RING_NOW)).unwrap_or(MARK)
}

pub fn rot(n: f64) -> f64 {
    MARK - tick(n)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Left,
    Right,
}

pub fn direction(now: f64, to: f64) -> Option<Turn> {
    let (a, b) = (rot(now), rot(to));
    if (a - b).abs() < 1e-9 { None } else { Some(if b > a { Turn::Right } else { Turn::Left }) }
}

pub fn digits(ring: f64) -> [Digit; 7] {
    let r = rot(ring);
    DIGITS.map(|d| Digit { num: d.num + r, tick: d.tick + r, ..d })
}

pub fn leader(d: &Digit) -> [[f64; 2]; 4] {
    [[x(d.num), 0.40], [x(d.num), 0.32], [x(d.tick), 0.14], [x(d.tick), 0.01]]
}
