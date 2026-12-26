//! 자동 저장을 할 때인지 정한다.
//! 입력: 화면마다 찾은 나사. 출력: 지금 저장할지.
//! 나사들이 몇 화면 동안 같은 자리에 있으면 한 번 저장하고, 화면이 비면 다시 준비한다.

use super::pyjson::{Py, py_eq, py_float};

#[derive(Clone, Debug, PartialEq)]
pub struct AutoParams {
    pub min_conf: f64,
    pub exit_conf: f64,
    pub still_frames: u32,
    pub move_frac: f64,
    pub empty_frames: u32,
    pub same_sec: f64,
}

impl Default for AutoParams {
    fn default() -> Self {
        AutoParams { min_conf: 0.5, exit_conf: 0.3, still_frames: 3, move_frac: 0.02, empty_frames: 3, same_sec: 10.0 }
    }
}

pub fn same_place(a: &[(f64, f64)], b: &[(f64, f64)], limit: f64) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let d2 = |p: (f64, f64), x: f64, y: f64| (p.0 - x).powi(2) + (p.1 - y).powi(2);
    let mut left = a.to_vec();
    for &(x, y) in b {
        let j = (1..left.len()).fold(0, |j, i| if d2(left[i], x, y) < d2(left[j], x, y) { i } else { j });
        if d2(left[j], x, y) > limit * limit {
            return false;
        }
        left.remove(j);
    }
    true
}

fn items(v: &Py) -> Option<Vec<Py>> {
    match v {
        Py::List(l) => Some(l.clone()),
        Py::Str(s) => Some(s.chars().map(|c| Py::Str(c.to_string())).collect()),
        Py::Dict(d) => Some(d.keys().map(Py::from).collect()),
        _ => None,
    }
}

fn py_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}
fn py_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

pub fn same_screws(a: &Py, b: &Py) -> bool {
    let (Some(a), Some(b)) = (items(a), items(b)) else { return false };
    if a.len() != b.len() {
        return false;
    }
    let missing = |d: &super::pyjson::Dict| py_eq(d.at("status"), &Py::from("missing"));
    let num = |d: &super::pyjson::Dict, k: &str| d.get(k).ok_or(()).and_then(|v| py_float(v).map_err(|_| ()));
    a.iter().zip(&b).all(|(p, q)| {
        let (Some(p), Some(q)) = (p.as_dict(), q.as_dict()) else { return false };
        if !py_eq(p.at("n"), q.at("n")) || missing(p) != missing(q) {
            return false;
        }
        let check = || -> Result<bool, ()> {
            let limit = py_max(2.0, 0.25 * py_min(num(p, "r")?, num(q, "r")?));
            let dx = (num(p, "x")? - num(q, "x")?).abs();
            if !(dx <= limit) {
                return Ok(false);
            }
            let dy = (num(p, "y")? - num(q, "y")?).abs();
            Ok(dy <= limit)
        };
        check().unwrap_or(false)
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoSave {
    pub last: Option<Vec<(f64, f64)>>,
    pub last_t: f64,
    pub left: bool,
    pub prev: Option<(Option<Vec<(f64, f64)>>, f64, bool)>,
    pub armed: bool,
    pub still: u32,
    pub empty: u32,
    pub anchor: Option<Vec<(f64, f64)>>,
}

impl Default for AutoSave {
    fn default() -> Self {
        AutoSave { last: None, last_t: 0.0, left: true, prev: None, armed: true, still: 0, empty: 0, anchor: None }
    }
}

impl AutoSave {
    pub fn new() -> AutoSave {
        AutoSave::default()
    }

    pub fn reset(&self) -> AutoSave {
        AutoSave { armed: true, still: 0, empty: 0, anchor: None, ..self.clone() }
    }

    pub fn retry(&self) -> AutoSave {
        let mut s = self.clone();
        if let Some((last, t, left)) = s.prev.take() {
            (s.last, s.last_t, s.left) = (last, t, left);
        }
        s.armed = true;
        s
    }

    pub fn feed(&self, dets: &[(f64, f64, f64, f64)], width: f64, now: f64, p: &AutoParams) -> (AutoSave, bool) {
        let mut s = self.clone();
        let pts: Vec<(f64, f64)> = dets.iter().filter(|d| d.3 >= p.min_conf).map(|d| (d.0, d.1)).collect();
        if pts.is_empty() {
            s.still = 0;
            s.anchor = None;
            s.empty = if dets.iter().any(|d| d.3 >= p.exit_conf) { 0 } else { s.empty.saturating_add(1) };
            if s.empty >= p.empty_frames {
                s.armed = true;
                s.left = true;
            }
            return (s, false);
        }
        s.empty = 0;
        if !s.armed {
            return (s, false);
        }
        match &s.anchor {
            Some(a) if same_place(a, &pts, p.move_frac * width) => s.still = s.still.saturating_add(1),
            _ => (s.anchor, s.still) = (Some(pts.clone()), 1),
        }
        if s.still < p.still_frames {
            return (s, false);
        }
        (s.armed, s.still, s.anchor) = (false, 0, None);
        let w = py_max(1.0, width);
        let spot: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| (x / w, y / w)).collect();
        if let Some(last) = &s.last
            && same_place(last, &spot, p.move_frac)
            && (!s.left || now - s.last_t < p.same_sec)
        {
            return (s, false);
        }
        s.prev = Some((s.last.take(), s.last_t, s.left));
        (s.last, s.last_t, s.left) = (Some(spot), now, false);
        (s, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pydict;
    use crate::store::Dict;

    const W: f64 = 1920.0;
    const EMPTY: &[(f64, f64, f64, f64)] = &[];

    fn run(a: &mut AutoSave, frames: &[&[(f64, f64, f64, f64)]], t0: f64) -> Vec<bool> {
        frames
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let (s, got) = a.feed(d, W, t0 + i as f64, &AutoParams::default());
                *a = s;
                got
            })
            .collect()
    }

    const ONE: [(f64, f64, f64, f64); 2] = [(500.0, 400.0, 30.0, 0.9), (900.0, 420.0, 30.0, 0.8)];
    const OTHER: [(f64, f64, f64, f64); 2] = [(700.0, 600.0, 30.0, 0.9), (1100.0, 620.0, 30.0, 0.8)];

    #[test]
    fn saves_once_when_still_and_rearms_after_empty() {
        let mut a = AutoSave::new();
        assert_eq!(run(&mut a, &[&ONE[..]; 5], 0.0), [false, false, true, false, false]);
        assert_eq!(run(&mut a, &[EMPTY; 2], 5.0), [false, false]);
        assert!(!a.armed);
        assert_eq!(run(&mut a, &[&ONE[..]; 4], 7.0), [false; 4]);
        assert_eq!(run(&mut a, &[EMPTY; 3], 11.0), [false; 3]);
        assert!(a.armed);
        assert_eq!(run(&mut a, &[&OTHER[..]; 3], 14.0), [false, false, true]);
    }

    #[test]
    fn moving_is_not_still() {
        let mut a = AutoSave::new();
        let moving: Vec<[(f64, f64, f64, f64); 1]> = (0..4).map(|i| [(500.0 + 58.0 * i as f64, 400.0, 30.0, 0.9)]).collect();
        let frames: Vec<&[(f64, f64, f64, f64)]> = moving.iter().map(|m| &m[..]).collect();
        assert_eq!(run(&mut a, &frames, 0.0), [false; 4]);
        assert_eq!(run(&mut a, &[&moving[3][..]; 2], 4.0), [false, true]);
        let mut a = AutoSave::new();
        let slow: Vec<[(f64, f64, f64, f64); 1]> = (0..8).map(|i| [(500.0 + 29.0 * i as f64, 400.0, 30.0, 0.9)]).collect();
        let frames: Vec<&[(f64, f64, f64, f64)]> = slow.iter().map(|m| &m[..]).collect();
        assert_eq!(run(&mut a, &frames, 0.0), [false; 8]);
    }

    #[test]
    fn jitter_and_order_do_not_matter_but_count_does() {
        let mut a = AutoSave::new();
        let b = [(905.0, 425.0, 30.0, 0.8), (495.0, 398.0, 30.0, 0.9)];
        let c = [(510.0, 410.0, 30.0, 0.9), (890.0, 415.0, 30.0, 0.8)];
        assert_eq!(run(&mut a, &[&ONE[..], &b[..], &c[..]], 0.0), [false, false, true]);
        let mut a = AutoSave::new();
        assert_eq!(run(&mut a, &[&ONE[..], &ONE[..], &ONE[..1], &ONE[..1], &ONE[..1]], 0.0), [false, false, false, false, true]);
    }

    #[test]
    fn weak_detections_count_as_present_but_not_as_product() {
        let mut a = AutoSave::new();
        let weak = [(500.0, 400.0, 30.0, 0.49)];
        assert_eq!(run(&mut a, &[&weak[..]; 5], 0.0), [false; 5]);
        assert_eq!(run(&mut a, &[&ONE[..]; 3], 5.0), [false, false, true]);
        assert_eq!(run(&mut a, &[&weak[..]; 6], 8.0), [false; 6]);
        assert!(!a.armed);
        assert_eq!(run(&mut a, &[&ONE[..]; 5], 14.0), [false; 5]);
        let gone = [(500.0, 400.0, 30.0, 0.29)];
        assert_eq!(run(&mut a, &[EMPTY, &gone[..], &weak[..], EMPTY, &gone[..]], 19.0), [false; 5]);
        assert!(!a.armed);
        assert_eq!(run(&mut a, &[&gone[..]; 3], 24.0), [false; 3]);
        assert!(a.armed);
    }

    #[test]
    fn same_place_waits_same_sec_after_leaving() {
        let (mut a, mut t, mut saved) = (AutoSave::new(), 0.0, vec![]);
        let p = AutoParams::default();
        for _ in 0..100 {
            for d in [&ONE[..], &ONE, &ONE, &[], &[], &[]] {
                t += 0.7;
                let (s, got) = a.feed(d, W, t, &p);
                a = s;
                if got {
                    saved.push(t);
                }
            }
        }
        assert!((saved[0] - 2.1).abs() < 1e-9 && saved.len() <= 1 + (600.0 * 0.7 / p.same_sec) as usize, "{saved:?}");
        assert!(saved.windows(2).all(|w| w[1] - w[0] >= p.same_sec), "{saved:?}");
        let mut a = AutoSave::new();
        assert_eq!(run(&mut a, &[&ONE[..]; 3], 0.0), [false, false, true]);
        assert_eq!(run(&mut a, &[EMPTY; 3], 3.0), [false; 3]);
        assert_eq!(run(&mut a, &[&ONE[..]; 3], 6.0), [false; 3]);
        assert_eq!(run(&mut a, &[EMPTY; 3], 9.0), [false; 3]);
        assert_eq!(run(&mut a, &[&ONE[..]; 3], 12.0), [false, false, true]);
        a = a.reset();
        assert!(a.armed);
        assert_eq!(run(&mut a, &[&ONE[..]; 3], 1000.0), [false; 3]);
        a = a.reset();
        assert_eq!(run(&mut a, &[&OTHER[..]; 3], 2000.0), [false, false, true]);
    }

    #[test]
    fn reset_and_retry() {
        let mut a = AutoSave::new();
        run(&mut a, &[&ONE[..], &ONE[..]], 0.0);
        a = a.reset();
        assert_eq!(run(&mut a, &[&ONE[..]; 3], 2.0), [false, false, true]);
        a = a.retry();
        assert!(a.armed && a.last.is_none());
        assert_eq!(run(&mut a, &[&ONE[..]; 3], 5.0), [false, false, true]);
        let b = a.retry();
        assert!(b.last.is_none() && b.prev.is_none());
        let mut c = a.clone();
        c.prev = None;
        assert_eq!(c.retry().last, a.last);
    }

    #[test]
    fn same_place_edges() {
        assert!(same_place(&[], &[], 1.0));
        assert!(!same_place(&[(0.0, 0.0)], &[], 1.0));
        assert!(same_place(&[(0.0, 0.0)], &[(1.0, 0.0)], 1.0));
        assert!(!same_place(&[(0.0, 0.0)], &[(1.0, 0.1)], 1.0));
        assert!(!same_place(&[(0.0, 0.0), (10.0, 0.0)], &[(0.5, 0.0), (0.6, 0.0)], 1.0));
        assert!(same_place(&[(f64::NAN, 0.0)], &[(5.0, 5.0)], 1.0));
    }

    fn sc(n: i64, x: f64, status: &str) -> Py {
        Py::Dict(pydict![("n", n), ("x", x), ("y", 50.0), ("r", 20.0), ("status", status)])
    }

    #[test]
    fn same_screws_like_python() {
        let a = Py::List(vec![sc(1, 100.0, "ok"), sc(2, 200.0, "ok"), sc(3, 300.0, "missing")]);
        assert!(same_screws(&a, &a.clone()) && same_screws(&Py::List(vec![]), &Py::List(vec![])));
        let near = Py::List(vec![
            Py::Dict(pydict![("n", 1i64), ("x", 105.0), ("y", 45.0), ("r", 20.0), ("status", "none"), ("conf", 0.5), ("deg", Py::Null)]),
            sc(2, 200.0, "ok"),
            sc(3, 300.0, "missing"),
        ]);
        assert!(same_screws(&a, &near));
        assert!(!same_screws(&a, &Py::List(vec![sc(1, 106.0, "ok"), sc(2, 200.0, "ok"), sc(3, 300.0, "missing")])));
        assert!(!same_screws(&a, &Py::List(vec![sc(1, 100.0, "ok"), sc(2, 200.0, "ok")])));
        assert!(!same_screws(&a, &Py::List(vec![sc(1, 100.0, "ok"), sc(2, 200.0, "ok"), sc(3, 300.0, "ok")])));
        assert!(!same_screws(&a, &Py::List(vec![sc(2, 200.0, "ok"), sc(1, 100.0, "ok"), sc(3, 300.0, "missing")])));
        let small = |x: f64| Py::List(vec![Py::Dict(pydict![("n", 1i64), ("x", x), ("y", 10.0), ("r", 2.0), ("status", "ok")])]);
        assert!(same_screws(&small(10.0), &small(12.0)) && !same_screws(&small(10.0), &small(13.0)));
        let one = Py::List(vec![Py::Dict(pydict![("n", 1i64), ("x", 1i64), ("y", 1i64), ("r", 1i64)])]);
        for bad in [Py::Null, Py::from("글"), Py::List(vec![Py::Null]), Py::List(vec![Py::Dict(pydict![("n", 1i64)])]), Py::List(vec![Py::Dict(pydict![("n", 1i64), ("x", "가"), ("y", 1i64), ("r", 1i64)])])] {
            assert!(!same_screws(&bad, &one), "{bad:?}");
        }
        assert!(same_screws(&Py::Dict(Dict::new()), &Py::List(vec![])) && same_screws(&Py::from(""), &Py::List(vec![])));
        let float_n = Py::List(vec![Py::Dict(pydict![("n", 1.0), ("x", "1"), ("y", 1i64), ("r", 1i64)])]);
        assert!(same_screws(&float_n, &one));
    }
}
