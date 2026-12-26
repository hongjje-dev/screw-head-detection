//! angle::py 의 계산이 numpy, 파이썬의 값과 같은지 보는 시험.
//! 합, 평균, 중앙값, 반올림, 나머지, hypot, arange, argmin 을 본다.
//! 기준값은 tests/data/angle_numpy.json 에서 읽는다.

use screw_rs::angle::py;
use serde_json::Value;

fn golden() -> Value {
    let txt = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/angle_numpy.json")).expect("angle_numpy.json");
    serde_json::from_str(&txt).expect("json")
}

fn f(v: &Value) -> f64 {
    v.as_str().and_then(|s| s.parse().ok()).unwrap_or_else(|| panic!("소수 글자가 아님: {v}"))
}

fn fs(v: &Value) -> Vec<f64> {
    v.as_array().expect("배열").iter().map(f).collect()
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

#[test]
fn sum_and_mean_match_numpy_bit_for_bit() {
    let g = golden();
    let cases = g["sums"].as_array().unwrap();
    assert!(cases.len() >= 15);
    for c in cases {
        let a = fs(&c["a"]);
        assert!(same(py::sum(&a), f(&c["sum"])), "합 n={}: {} / {}", a.len(), py::sum(&a), f(&c["sum"]));
        if !a.is_empty() {
            assert!(same(py::mean(&a), f(&c["mean"])), "평균 n={}", a.len());
        }
    }
}

#[test]
fn median_matches_numpy() {
    for c in golden()["medians"].as_array().unwrap() {
        let a: Vec<i32> = c["a"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap() as i32).collect();
        assert_eq!(py::median(&a), Some(f(&c["median"])), "{a:?}");
    }
}

#[test]
fn round_matches_python_round() {
    let g = golden();
    let cases = g["rounds"].as_array().unwrap();
    assert!(cases.len() > 200);
    for c in cases {
        let v = f(&c["v"]);
        for (n, k) in [(1, "r1"), (2, "r2"), (3, "r3")] {
            assert!(same(py::round(v, n), f(&c[k])), "round({v}, {n}) = {} / 파이썬 {}", py::round(v, n), f(&c[k]));
        }
    }
}

#[test]
fn modulo_matches_python_percent() {
    for c in golden()["mods"].as_array().unwrap() {
        let (a, b) = (f(&c["a"]), f(&c["b"]));
        assert!(same(py::fmod(a, b), f(&c["py"])), "{a} % {b} = {} / 파이썬 {}", py::fmod(a, b), f(&c["py"]));
    }
}

#[test]
fn hypot_matches_python_math_hypot() {
    let g = golden();
    let cases = g["hypot"].as_array().unwrap();
    let libm_differs = cases.iter().filter(|c| f(&c["x"]).hypot(f(&c["y"])) != f(&c["h"])).count();
    for c in cases {
        let (x, y) = (f(&c["x"]), f(&c["y"]));
        assert!(same(py::hypot(x, y), f(&c["h"])), "hypot({x}, {y})");
    }
    assert!(libm_differs > 0, "libm hypot 과 다른 경우가 있어야 이 시험이 뜻이 있다");
}

#[test]
fn arange_matches_numpy() {
    let g = golden();
    for c in g["arange"].as_array().unwrap() {
        let got = py::arange(f(&c["start"]), f(&c["stop"]), f(&c["step"]));
        let want = fs(&c["v"]);
        assert_eq!(got.len(), want.len());
        assert!(got.iter().zip(&want).all(|(a, b)| same(*a, *b)), "{c}");
    }
    for c in g["fine"].as_array().unwrap() {
        let best = f(&c["best"]);
        let got: Vec<f64> = py::arange(-0.5, 0.5, 0.02).iter().map(|v| best + v).collect();
        assert!(got.iter().zip(&fs(&c["v"])).all(|(a, b)| same(*a, *b)), "best {best}");
    }
}

#[test]
fn argmin_matches_numpy() {
    for c in golden()["argmin"].as_array().unwrap() {
        assert_eq!(py::argmin(&fs(&c["a"])), c["argmin"].as_u64().map(|i| i as usize), "{c}");
    }
}
