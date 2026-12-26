//! 검사기의 상태 값을 자바스크립트와 같은 방식으로 읽는 도움 함수.

use crate::store::Py;
use crate::sysmon::js_number_str;

pub fn get<'a>(v: Option<&'a Py>, k: &str) -> Option<&'a Py> {
    v?.as_dict()?.get(k)
}

pub fn truthy(v: Option<&Py>) -> bool {
    match v {
        None | Some(Py::Null) => false,
        Some(Py::Bool(b)) => *b,
        Some(Py::Int(i)) => *i != 0,
        Some(Py::BigInt(_)) => true,
        Some(Py::Float(f)) => *f != 0.0 && !f.is_nan(),
        Some(Py::Str(s)) => !s.is_empty(),
        Some(Py::List(_) | Py::Dict(_)) => true,
    }
}

fn number_of(v: &Py) -> Option<f64> {
    match v {
        Py::Int(i) => Some(*i as f64),
        Py::BigInt(s) => s.parse().ok(),
        Py::Float(f) => Some(*f),
        _ => None,
    }
}

pub fn is_num(v: Option<&Py>) -> Option<f64> {
    number_of(v?).filter(|f| f.is_finite())
}

pub fn number(v: Option<&Py>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Py::Null) => 0.0,
        Some(Py::Bool(b)) => f64::from(u8::from(*b)),
        Some(Py::Str(s)) => js_number_str(s),
        Some(l @ Py::List(_)) => js_number_str(&string(Some(l))),
        Some(Py::Dict(_)) => f64::NAN,
        Some(n) => number_of(n).unwrap_or(f64::NAN),
    }
}

pub fn number_str(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    let e = format!("{:e}", x.abs());
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let k = digits.len() as i64;
    let n = exp.parse::<i64>().unwrap_or(0) + 1;
    let body = if k <= n && n <= 21 {
        digits.clone() + &"0".repeat((n - k) as usize)
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{}", "0".repeat((-n) as usize), digits)
    } else {
        let sign = if n - 1 < 0 { '-' } else { '+' };
        let m = if k == 1 { digits.clone() } else { format!("{}.{}", &digits[..1], &digits[1..]) };
        format!("{m}e{sign}{}", (n - 1).abs())
    };
    if x < 0.0 { format!("-{body}") } else { body }
}

pub fn string(v: Option<&Py>) -> String {
    match v {
        None => "undefined".into(),
        Some(Py::Null) => "null".into(),
        Some(Py::Bool(b)) => b.to_string(),
        Some(Py::Int(i)) if i.unsigned_abs() <= 1u128 << 53 => i.to_string(),
        Some(Py::Str(s)) => s.clone(),
        Some(Py::List(l)) => l.iter().map(|x| if x.is_null() { String::new() } else { string(Some(x)) }).collect::<Vec<_>>().join(","),
        Some(Py::Dict(_)) => "[object Object]".into(),
        Some(n) => number_str(number_of(n).unwrap_or(f64::NAN)),
    }
}

pub fn esc(v: Option<&Py>) -> String {
    match v {
        None | Some(Py::Null) => String::new(),
        _ => string(v),
    }
}

pub fn val(v: Option<&Py>) -> String {
    match v {
        None | Some(Py::Null) => "-".into(),
        _ => string(v),
    }
}

pub fn or_str(v: Option<&Py>, b: &str) -> String {
    if truthy(v) { string(v) } else { b.to_string() }
}

pub fn strict_eq(a: Option<&Py>, b: Option<&Py>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(Py::Null), Some(Py::Null)) => true,
        (Some(Py::Bool(x)), Some(Py::Bool(y))) => x == y,
        (Some(Py::Str(x)), Some(Py::Str(y))) => x == y,
        (Some(x), Some(y)) => match (number_of(x), number_of(y)) {
            (Some(p), Some(q)) => p == q,
            _ => false,
        },
        _ => false,
    }
}

pub fn is_integer(v: Option<&Py>) -> bool {
    is_num(v).is_some_and(|f| f.fract() == 0.0)
}

pub fn encode_uri(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

pub fn trim(s: &str) -> &str {
    s.trim_matches(crate::sysmon::js_space)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;

    fn p(s: &str) -> Py {
        loads(s).unwrap()
    }

    #[test]
    fn truthy_follows_javascript_not_python() {
        assert!(truthy(Some(&p("[]"))), "빈 목록은 자바스크립트에서 참");
        assert!(truthy(Some(&p("{}"))));
        assert!(!truthy(Some(&p("0.0"))));
        assert!(!truthy(Some(&p("\"\""))));
        assert!(!truthy(None));
        assert!(!truthy(Some(&Py::Null)));
        assert!(truthy(Some(&p("\"0\""))), "글 \"0\" 은 참");
    }

    #[test]
    fn number_str_matches_javascript_formatting() {
        assert_eq!(number_str(62.0), "62");
        assert_eq!(number_str(0.5), "0.5");
        assert_eq!(number_str(-0.0), "0");
        assert_eq!(number_str(1e21), "1e+21");
        assert_eq!(number_str(1.5e21), "1.5e+21");
        assert_eq!(number_str(1e20), "100000000000000000000");
        assert_eq!(number_str(1e-7), "1e-7");
        assert_eq!(number_str(1.25e-7), "1.25e-7");
        assert_eq!(number_str(0.000001), "0.000001");
        assert_eq!(number_str(123.456), "123.456");
        assert_eq!(number_str(-3.0), "-3");
        assert_eq!(number_str(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(number_str(f64::NAN), "NaN");
        assert_eq!(number_str(f64::NEG_INFINITY), "-Infinity");
    }

    #[test]
    fn string_of_values() {
        assert_eq!(string(None), "undefined");
        assert_eq!(string(Some(&Py::Null)), "null");
        assert_eq!(string(Some(&p("4"))), "4");
        assert_eq!(string(Some(&p("4.0"))), "4", "JSON 의 4.0 도 자바스크립트에서는 4");
        assert_eq!(string(Some(&p("[1, null, \"a\"]"))), "1,,a");
        assert_eq!(string(Some(&p("{\"a\": 1}"))), "[object Object]");
        assert_eq!(string(Some(&p("true"))), "true");
        assert_eq!(string(Some(&p("9007199254740993"))), "9007199254740992", "2^53 + 1 은 가장 가까운 소수");
    }

    #[test]
    fn number_of_values() {
        assert_eq!(number(Some(&Py::Null)), 0.0);
        assert!(number(None).is_nan());
        assert_eq!(number(Some(&p("\" 12 \""))), 12.0);
        assert_eq!(number(Some(&p("[7]"))), 7.0);
        assert!(number(Some(&p("[1, 2]"))).is_nan());
        assert_eq!(number(Some(&p("true"))), 1.0);
        assert!(number(Some(&p("\"abc\""))).is_nan());
    }

    #[test]
    fn is_num_needs_a_finite_number() {
        assert_eq!(is_num(Some(&p("3"))), Some(3.0));
        assert_eq!(is_num(Some(&p("\"3\""))), None, "글은 수가 아니다");
        assert_eq!(is_num(Some(&p("true"))), None);
        assert_eq!(is_num(None), None);
        assert_eq!(is_num(Some(&Py::Float(f64::INFINITY))), None);
    }

    #[test]
    fn strict_equality() {
        assert!(strict_eq(Some(&p("1")), Some(&p("1.0"))), "정수와 소수는 같은 number");
        assert!(!strict_eq(Some(&p("1")), Some(&p("\"1\""))));
        assert!(!strict_eq(None, Some(&Py::Null)), "undefined !== null");
        assert!(strict_eq(Some(&p("\"PART-01\"")), Some(&p("\"PART-01\""))));
        assert!(!strict_eq(Some(&p("[]")), Some(&p("[]"))), "목록은 서로 다른 것");
    }

    #[test]
    fn encode_uri_component() {
        assert_eq!(encode_uri("PART-01"), "PART-01");
        assert_eq!(encode_uri("a b/c?d=e&f"), "a%20b%2Fc%3Fd%3De%26f");
        assert_eq!(encode_uri("부품"), "%EB%B6%80%ED%92%88");
        assert_eq!(encode_uri("(x)*!~'"), "(x)*!~'");
        assert_eq!(encode_uri(""), "");
    }

    #[test]
    fn get_esc_val_or_str() {
        let v = p("{\"a\": null, \"b\": 0, \"c\": \"x\"}");
        assert_eq!(get(Some(&v), "a"), Some(&Py::Null));
        assert_eq!(get(Some(&v), "z"), None);
        assert_eq!(get(Some(&p("[1]")), "a"), None);
        assert_eq!(esc(get(Some(&v), "a")), "");
        assert_eq!(val(get(Some(&v), "z")), "-");
        assert_eq!(val(get(Some(&v), "b")), "0");
        assert_eq!(or_str(get(Some(&v), "b"), "-"), "-", "0 은 거짓이라 뒤의 값");
        assert_eq!(or_str(get(Some(&v), "c"), "-"), "x");
        assert_eq!(trim("  a b \n"), "a b");
        assert!(is_integer(Some(&p("4.0"))));
        assert!(!is_integer(Some(&p("4.5"))));
        assert!(!is_integer(Some(&p("\"4\""))));
    }

    #[test]
    fn trim_uses_javascript_whitespace_not_rust() {
        assert_eq!(trim("한도\u{85}"), "한도\u{85}");
        assert_eq!(trim("\u{85}x"), "\u{85}x");
        assert_eq!(trim("\u{feff}\u{3000}한도\u{2028}\u{a0}"), "한도");
        assert_eq!(trim("\u{200b}x"), "\u{200b}x", "폭 없는 공백(U+200B)은 공백이 아니다");
        assert_eq!(trim(" \t\r\n"), "");
        assert_eq!(trim(""), "");
    }
}
