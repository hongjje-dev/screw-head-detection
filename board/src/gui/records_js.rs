//! 기록 값을 자바스크립트와 같은 방식으로 읽고 수를 글자로 적는 도움 함수.

use crate::store::Py;

pub fn truthy(v: &Py) -> bool {
    match v {
        Py::Null => false,
        Py::Bool(b) => *b,
        Py::Int(i) => *i != 0,
        Py::BigInt(_) => true,
        Py::Float(f) => *f != 0.0 && !f.is_nan(),
        Py::Str(s) => !s.is_empty(),
        Py::List(_) | Py::Dict(_) => true,
    }
}

pub fn is_null(v: &Py) -> bool {
    matches!(v, Py::Null)
}

pub fn is_num(v: &Py) -> Option<f64> {
    match v {
        Py::Int(i) => Some(*i as f64),
        Py::BigInt(s) => s.parse::<f64>().ok(),
        Py::Float(f) => Some(*f),
        _ => None,
    }
    .filter(|f| f.is_finite())
}

pub fn num(v: &Py) -> f64 {
    match v {
        Py::Null => 0.0,
        Py::Bool(b) => *b as i32 as f64,
        Py::Int(i) => *i as f64,
        Py::BigInt(s) => s.parse().unwrap_or(f64::NAN),
        Py::Float(f) => *f,
        Py::Str(s) => str_num(s),
        Py::List(l) => match l.as_slice() {
            [] => 0.0,
            [one] if !matches!(one, Py::List(_) | Py::Dict(_)) => num(&Py::Str(text(one))),
            _ => f64::NAN,
        },
        Py::Dict(_) => f64::NAN,
    }
}

fn str_num(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"));
    if let Some(h) = hex {
        return u64::from_str_radix(h, 16).map(|v| v as f64).unwrap_or(f64::NAN);
    }
    if t.chars().any(|c| c.is_ascii_alphabetic() && c != 'e' && c != 'E') {
        return f64::NAN;
    }
    t.parse().unwrap_or(f64::NAN)
}

pub fn text(v: &Py) -> String {
    match v {
        Py::Null => "null".into(),
        Py::Bool(b) => b.to_string(),
        Py::Int(i) if i.unsigned_abs() <= 1u128 << 53 => i.to_string(),
        Py::Int(i) => number(*i as f64),
        Py::BigInt(s) => number(s.parse().unwrap_or(f64::NAN)),
        Py::Float(f) => number(*f),
        Py::Str(s) => s.clone(),
        Py::List(l) => l.iter().map(|x| if is_null(x) { String::new() } else { text(x) }).collect::<Vec<_>>().join(","),
        Py::Dict(_) => "[object Object]".into(),
    }
}

pub fn val(v: &Py) -> String {
    if is_null(v) { "-".into() } else { text(v) }
}

pub fn cell(v: &Py) -> String {
    match v {
        Py::Null => "-".into(),
        Py::Str(s) if s.is_empty() => "-".into(),
        _ => text(v),
    }
}

pub fn same(a: &Py, b: &Py) -> bool {
    match (a, b) {
        (Py::Str(x), Py::Str(y)) => x == y,
        (Py::Null, Py::Null) => true,
        (Py::Bool(x), Py::Bool(y)) => x == y,
        (Py::Int(_) | Py::BigInt(_) | Py::Float(_), Py::Int(_) | Py::BigInt(_) | Py::Float(_)) => num(a) == num(b),
        _ => false,
    }
}

pub fn is_str(v: &Py, s: &str) -> bool {
    v.as_str() == Some(s)
}

pub fn list(v: &Py) -> &[Py] {
    v.as_list().unwrap_or(&[])
}

pub fn number(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x < 0.0 {
        return format!("-{}", number(-x));
    }
    if x.is_infinite() {
        return "Infinity".into();
    }
    let e = format!("{x:e}");
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let digits: String = mant.chars().filter(char::is_ascii_digit).collect();
    let k = digits.len() as i64;
    let n = exp.parse::<i64>().unwrap_or(0) + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let sign = if n - 1 < 0 { "-" } else { "+" };
        let rest = if k == 1 { String::new() } else { format!(".{}", &digits[1..]) };
        format!("{}{rest}e{sign}{}", &digits[..1], (n - 1).abs())
    }
}

pub fn to_fixed(x: f64, d: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return number(x);
    }
    let neg = x < 0.0;
    let a = x.abs();
    let mut s = format!("{a:.d$}");
    let exact = format!("{a:.1100}");
    let frac = exact.split_once('.').map(|(_, f)| f.trim_end_matches('0')).unwrap_or("");
    if frac.len() == d + 1 && frac.ends_with('5') {
        let cut = format!("{a:.1100}");
        let (ip, fp) = cut.split_once('.').unwrap_or((&cut, ""));
        let base = if d == 0 { ip.to_string() } else { format!("{ip}.{}", &fp[..d]) };
        s = inc_last(&base);
    }
    if neg { format!("-{s}") } else { s }
}

fn inc_last(s: &str) -> String {
    let mut c: Vec<char> = s.chars().collect();
    let mut i = c.len();
    loop {
        if i == 0 {
            c.insert(0, '1');
            break;
        }
        i -= 1;
        match c[i] {
            '.' => continue,
            '9' => c[i] = '0',
            d => {
                c[i] = (d as u8 + 1) as char;
                break;
            }
        }
    }
    c.into_iter().collect()
}

pub fn fmt_mb(v: &Py) -> String {
    match is_num(v) {
        None => "-".into(),
        Some(mb) if mb >= 1000.0 => format!("{} GB", to_fixed(mb / 1024.0, 1)),
        Some(mb) => format!("{} MB", to_fixed(mb, if mb < 100.0 { 1 } else { 0 })),
    }
}

pub fn error_of(reply: &Py) -> Option<String> {
    let e = reply.at("error");
    truthy(e).then(|| text(e))
}

pub fn slice16(s: &str, n: usize) -> String {
    let mut used = 0;
    s.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= n
        })
        .collect()
}

pub fn uri(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn query(path: &str, key: &str) -> Option<String> {
    let q = path.split_once('?')?.1;
    q.split('&').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| unescape(v))
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;

    fn p(s: &str) -> Py {
        loads(s).unwrap()
    }

    #[test]
    fn truthy_is_js_not_python() {
        assert!(truthy(&p("[]")) && truthy(&p("{}")), "빈 목록, 빈 객체는 JS 에서 참");
        assert!(!truthy(&p("0")) && !truthy(&p("0.0")) && !truthy(&p("\"\"")) && !truthy(&p("null")) && !truthy(&p("false")));
        assert!(!truthy(&Py::Float(f64::NAN)));
        assert!(truthy(&p("\"0\"")), "글 \"0\" 은 참");
    }

    #[test]
    fn num_coerces_like_js() {
        assert_eq!(num(&p("null")), 0.0);
        assert_eq!(num(&p("true")), 1.0);
        assert_eq!(num(&p("\" 3 \"")), 3.0);
        assert_eq!(num(&p("\"\"")), 0.0);
        assert!(num(&p("\"3a\"")).is_nan());
        assert!(num(&p("\"inf\"")).is_nan(), "러스트는 inf 를 읽지만 JS 는 못 읽는다");
        assert_eq!(num(&p("\"Infinity\"")), f64::INFINITY);
        assert_eq!(num(&p("[5]")), 5.0);
        assert_eq!(num(&p("[]")), 0.0);
        assert!(num(&p("[1,2]")).is_nan());
        assert!(num(&p("{}")).is_nan());
    }

    #[test]
    fn is_num_rejects_bool_and_text() {
        assert_eq!(is_num(&p("3")), Some(3.0));
        assert_eq!(is_num(&p("true")), None);
        assert_eq!(is_num(&p("\"3\"")), None);
        assert_eq!(is_num(&Py::Float(f64::INFINITY)), None);
    }

    #[test]
    fn number_to_string_matches_js() {
        assert_eq!(number(0.15), "0.15");
        assert_eq!(number(3.0), "3");
        assert_eq!(number(-0.0), "0");
        assert_eq!(number(1e21), "1e+21");
        assert_eq!(number(1e20), "100000000000000000000");
        assert_eq!(number(1.5e-7), "1.5e-7");
        assert_eq!(number(0.000001), "0.000001");
        assert_eq!(number(1e-7), "1e-7");
        assert_eq!(number(123456.789), "123456.789");
        assert_eq!(number(-2.5), "-2.5");
        assert_eq!(number(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(number(f64::NAN), "NaN");
        assert_eq!(number(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(number(1.2345e25), "1.2345e+25");
    }

    #[test]
    fn text_of_values() {
        assert_eq!(text(&p("null")), "null");
        assert_eq!(text(&p("3.0")), "3", "JSON 3.0 은 JS 에서 수 3");
        assert_eq!(text(&p("[1,null,\"a\"]")), "1,,a");
        assert_eq!(text(&p("{\"a\":1}")), "[object Object]");
        assert_eq!(text(&p("true")), "true");
        assert_eq!(text(&p("9007199254740993")), "9007199254740992", "2^53 을 넘는 정수는 JS 수로 읽혀 끝자리가 바뀐다");
    }

    #[test]
    fn cell_and_val() {
        assert_eq!(cell(&p("\"\"")), "-");
        assert_eq!(cell(&p("null")), "-");
        assert_eq!(cell(&p("0")), "0", "0 은 빈 칸이 아니다");
        assert_eq!(val(&p("\"\"")), "", "val 은 빈 글을 그대로 둔다");
        assert_eq!(val(&p("null")), "-");
    }

    #[test]
    fn to_fixed_ties_go_up() {
        assert_eq!(to_fixed(0.25, 1), "0.3");
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(1.005, 2), "1.00");
        assert_eq!(to_fixed(0.05, 1), "0.1", "0.05 는 0.05000000000000000277 이라 위로");
        assert_eq!(to_fixed(9.95, 1), "9.9", "9.95 는 9.949999... 라 아래로");
        assert_eq!(to_fixed(-0.25, 1), "-0.3");
        assert_eq!(to_fixed(-0.001, 2), "-0.00");
        assert_eq!(to_fixed(0.0, 1), "0.0");
        assert_eq!(to_fixed(99.95, 1), "100.0", "99.95 는 99.9500000000000028 이라 위로 (가운데가 아니다)");
        assert_eq!(to_fixed(9.5, 0), "10", "올림이 자리를 넘는다");
        assert_eq!(to_fixed(1e21, 2), "1e+21");
    }

    #[test]
    fn fmt_mb_matches_js() {
        assert_eq!(fmt_mb(&p("0.7")), "0.7 MB");
        assert_eq!(fmt_mb(&p("3072")), "3.0 GB");
        assert_eq!(fmt_mb(&p("999.9")), "1000 MB", "100 MB 부터는 소수 없이: 999.9 → 1000");
        assert_eq!(fmt_mb(&p("100")), "100 MB");
        assert_eq!(fmt_mb(&p("99.95")), "100.0 MB", "99.95 는 99.950000000000003 이라 위로");
        assert_eq!(fmt_mb(&p("null")), "-");
        assert_eq!(fmt_mb(&p("\"5\"")), "-", "글은 수가 아니다");
    }

    #[test]
    fn error_of_reply() {
        assert_eq!(error_of(&p(r#"{"error": "날짜가 잘못됐습니다"}"#)).as_deref(), Some("날짜가 잘못됐습니다"));
        assert_eq!(error_of(&p(r#"{"error": ""}"#)), None);
        assert_eq!(error_of(&p(r#"{"ok": true}"#)), None);
        assert_eq!(error_of(&p("[]")), None);
    }

    #[test]
    fn slice16_counts_utf16_units() {
        assert_eq!(slice16("가나다", 2), "가나");
        assert_eq!(slice16("a😀b", 2), "a", "이모지는 두 칸: 반만 들어가면 뺀다");
        assert_eq!(slice16("a😀b", 3), "a😀");
        assert_eq!(slice16("", 5), "");
    }

    #[test]
    fn uri_and_query() {
        assert_eq!(uri("2024-10-05"), "2024-10-05");
        assert_eq!(uri("A B&C"), "A%20B%26C");
        assert_eq!(uri("가"), "%EA%B0%80");
        assert_eq!(query("/api/records?date=2024-10-05&id=x", "id").as_deref(), Some("x"));
        assert_eq!(query("/api/records?date=2024-10-05", "date").as_deref(), Some("2024-10-05"));
        assert_eq!(query("/api/define/list?product=%EA%B0%80", "product").as_deref(), Some("가"));
        assert_eq!(query("/api/records", "date"), None);
        assert_eq!(query("/x?a=%G1", "a").as_deref(), Some("%G1"), "깨진 퍼센트 글은 그대로");
    }

    #[test]
    fn same_is_strict() {
        assert!(same(&p("\"a\""), &p("\"a\"")));
        assert!(!same(&p("1"), &p("\"1\"")), "=== 는 종류가 다르면 다르다");
        assert!(same(&p("1"), &p("1.0")), "JS 에서는 둘 다 수 1");
        assert!(!same(&p("null"), &p("false")));
    }
}
