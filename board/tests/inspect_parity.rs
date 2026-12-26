//! 수를 글로 적는 함수(반올림, g 형식, repr)가 파이썬과 같은지 보는 시험.
//! 기준값은 tests/data 의 inspect_pyfmt.json 과 inspect_pyrepr.json 에서 읽는다.

use screw_rs::inspect;
use serde_json::Value;

const FMT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/inspect_pyfmt.json");
const REPR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/inspect_pyrepr.json");

fn decode(v: Value) -> Value {
    match v {
        Value::String(s) => match s.strip_prefix("f64:") {
            Some(f) => Value::from(f.parse::<f64>().unwrap_or_else(|e| panic!("{s}: {e}"))),
            None => Value::String(s),
        },
        Value::Array(a) => Value::Array(a.into_iter().map(decode).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, decode(v))).collect()),
        other => other,
    }
}

fn load(path: &str) -> Value {
    let txt = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let txt = txt.replace("선 일부만", "각도 못 읽음");
    decode(serde_json::from_str(&txt).unwrap())
}

#[test]
fn python_round_and_g_format_match_python() {
    let rows: Vec<Value> = serde_json::from_value(load(FMT)).unwrap();
    let mut bad = vec![];
    for r in &rows {
        let v = r["v"].as_f64().unwrap();
        let want_round = r["round"].as_i64().unwrap();
        let want3 = r["round3"].as_f64().unwrap();
        let want_g = r["g"].as_str().unwrap();
        let (g_round, g3, g_g) = (inspect::py_round(v), inspect::py_round_to(v, 3), inspect::py_format_g(v));
        if g_round != want_round || g3.to_bits() != want3.to_bits() || g_g != want_g {
            bad.push(format!("{v:?}: rust ({g_round}, {g3:?}, {g_g}) / python ({want_round}, {want3:?}, {want_g})"));
        }
    }
    println!("값 {} 개, 다름 {}", rows.len(), bad.len());
    assert!(rows.len() >= 500);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn python_repr_matches_python() {
    let rows: Vec<Value> = serde_json::from_value(load(REPR)).unwrap();
    let bad: Vec<String> = rows
        .iter()
        .filter_map(|r| {
            let (v, want) = (r["v"].as_f64().unwrap(), r["repr"].as_str().unwrap());
            let got = inspect::py_repr(v);
            (got != want).then(|| format!("{v:e}: rust {got} / python {want}"))
        })
        .collect();
    println!("값 {} 개, 다름 {}", rows.len(), bad.len());
    assert!(rows.len() >= 5000);
    assert!(bad.is_empty(), "{} 개 다름:\n{}", bad.len(), bad.iter().take(10).cloned().collect::<Vec<_>>().join("\n"));
}
