//! 기록 계산의 순수 함수.
//! 점수, 있어야 할 수와 빠진 수, 기록 번호 만들기와 검사, 기록 한 줄 읽기,
//! 용량 한도, 오류 글.

use super::clock::DateTime;
use super::pyjson::{Dict, Py, PyErr, loads_lossy, py_eq, py_float, py_int, py_str};
use crate::inspect::py_round;

pub const FACES_MAX: i64 = 6;
pub const COUNT_MAX: i64 = 99;
pub const R_MAX: f64 = 0.5;
pub const FACE_PHOTO_SIDE: i64 = 1280;
pub const FACE_PHOTO_QUALITY: i64 = 85;
pub const MARKS: [&str; 3] = ["normal", "error", "none"];
pub const NOT_SAVED: [&str; 2] = ["crops", "hint"];
pub const ITEM_KEYS: [&str; 15] = ["time", "found", "expected", "missing", "read", "unread", "max_angle", "ms", "angle_ms", "source", "file", "model", "pen", "saved_size", "face_by"];

#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub value: i64,
    pub basis: String,
    pub low: Option<i64>,
}

fn round_clamp(v: f64) -> Result<i64, PyErr> {
    if v.is_nan() {
        return Err(PyErr::Value);
    }
    if v.is_infinite() {
        return Err(PyErr::Overflow);
    }
    Ok(py_round(v).clamp(0, 100))
}

fn py_min_all(v: &[f64]) -> Option<f64> {
    v.iter().copied().reduce(|m, x| if x < m { x } else { m })
}

fn positive(expected: &Py) -> Result<Option<f64>, PyErr> {
    if !expected.truthy() {
        return Ok(None);
    }
    let v = match expected {
        Py::Bool(b) => *b as i32 as f64,
        Py::Int(i) => *i as f64,
        Py::BigInt(s) if s.starts_with('-') => return Ok(None),
        Py::BigInt(s) => return s.parse::<f64>().ok().filter(|v| v.is_finite()).map(Some).ok_or(PyErr::Overflow),
        Py::Float(f) => *f,
        _ => return Err(PyErr::Type),
    };
    Ok((v > 0.0).then_some(v))
}

pub fn score(screws: &[Py], expected: &Py, by_count: bool) -> Result<Score, PyErr> {
    let confs = screws.iter().try_fold(Vec::new(), |mut acc, sc| {
        let d = sc.as_dict().ok_or(PyErr::Type)?;
        if !py_eq(d.at("status"), &Py::from("missing")) {
            acc.push(py_float(d.at("conf").or(&Py::Float(0.0)))?);
        }
        Ok::<_, PyErr>(acc)
    })?;
    let sum = confs.iter().fold(0.0, |a, c| a + c);
    let n = confs.len() as f64;
    let (value, basis) = match positive(expected)? {
        Some(e) if by_count => (100.0 * sum / if n > e { n } else { e }, format!("나사 수 {}개 기준, 못 찾은 나사는 0점", py_str(expected))),
        Some(e) => (100.0 * sum / e, format!("나사 자리 {}곳 기준, 못 찾은 자리는 0점", py_str(expected))),
        None => (if confs.is_empty() { 0.0 } else { 100.0 * sum / n }, "나사 인식 신뢰도 평균".to_string()),
    };
    let value = round_clamp(value)?;
    let low = py_min_all(&confs).map(|m| round_clamp(100.0 * m)).transpose()?;
    Ok(Score { value, basis, low })
}

pub fn expect_count(found: i64, expected: i64, count: &Py) -> (i64, Option<i64>, bool) {
    match count_no(count) {
        Some(c) if expected == 0 && c > 0 => (c, Some((c - found).max(0)), true),
        _ => (expected, None, false),
    }
}

pub fn safe_code(code: &Py) -> String {
    let s: String = py_str(code.or(&Py::from(""))).to_uppercase().chars().filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '-').take(12).collect();
    if s.is_empty() { "X".into() } else { s }
}

pub fn face_no(v: &Py, n: i64) -> Option<i64> {
    v.as_int().filter(|i| (1..=n as i128).contains(i)).map(|i| i as i64)
}

pub fn count_no(v: &Py) -> Option<i64> {
    v.as_int().filter(|i| (0..=COUNT_MAX as i128).contains(i)).map(|i| i as i64)
}

pub fn face_count(product: &Py) -> i64 {
    face_no(product.at("faces"), FACES_MAX).unwrap_or(FACES_MAX)
}

pub fn record_id(when: DateTime, product: &Py, score_value: &Py, found: &Py, read: &Py, face: &Py) -> Result<String, PyErr> {
    let int = |v: &Py| py_int(v.or(&Py::Int(0)));
    Ok(format!(
        "{}_{}_f{}_{:03}_n{:02}_a{:02}_{:03}",
        when.compact(),
        safe_code(product),
        face_no(face, 9).unwrap_or(1),
        int(score_value)?.clamp(0, 999),
        int(found)?.clamp(0, 99),
        int(read)?.clamp(0, 99),
        when.micro / 1000
    ))
}

pub fn parse_hms(s: &str) -> Option<(u32, u32, u32)> {
    fn alts(b: &[u8], field: u8) -> Vec<(u32, usize)> {
        let d = |i: usize| b.get(i).filter(|c| c.is_ascii_digit()).map(|c| (c - b'0') as u32);
        let two = |lo: u32, hi: u32| match (d(0), d(1)) {
            (Some(a), Some(x)) if (lo..=hi).contains(&a) => Some((a * 10 + x, 2)),
            _ => None,
        };
        let first = |a: u32, lo: u32, hi: u32| match (d(0), d(1)) {
            (Some(x), Some(y)) if x == a && (lo..=hi).contains(&y) => Some((x * 10 + y, 2)),
            _ => None,
        };
        let one = d(0).map(|x| (x, 1));
        match field {
            b'H' => [first(2, 0, 3), two(0, 1), one].into_iter().flatten().collect(),
            b'M' => [two(0, 5), one].into_iter().flatten().collect(),
            _ => [first(6, 0, 1), two(0, 5), one].into_iter().flatten().collect(),
        }
    }
    let b = s.as_bytes();
    for (h, lh) in alts(b, b'H') {
        if b.get(lh) != Some(&b':') {
            continue;
        }
        let rest = &b[lh + 1..];
        for (m, lm) in alts(rest, b'M') {
            if rest.get(lm) != Some(&b':') {
                continue;
            }
            let tail = &rest[lm + 1..];
            if let Some(&(sec, ls)) = alts(tail, b'S').first() {
                return (ls == tail.len() && sec < 60).then_some((h, m, sec));
            }
        }
    }
    None
}

pub fn stamp(hms: &Py, now: DateTime) -> DateTime {
    let Some((h, m, s)) = parse_hms(&py_str(hms)) else { return now };
    let mut at = DateTime { hour: h, minute: m, second: s, ..now };
    if at > now {
        at = at.add_micros(-86_400_000_000);
    }
    if now.minus(at) <= 300_000_000 { at } else { now }
}

fn chars(s: &str, a: usize, b: usize) -> String {
    s.chars().skip(a).take(b.saturating_sub(a)).collect()
}

pub fn id_day(rid: &str) -> String {
    format!("{}-{}-{}", chars(rid, 0, 4), chars(rid, 4, 6), chars(rid, 6, 8))
}

pub fn date_ok(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

pub fn id_ok(s: &str) -> bool {
    (1..=80).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

pub fn code_ok(s: &str) -> bool {
    (1..=12).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-')
}

pub fn unit_ok(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|x| x.iter().all(u8::is_ascii_digit));
    let head = b.len() >= 16 && b[0] == b'U' && digits(1..9) && b[9] == b'-' && digits(10..16);
    head && (b.len() == 16 || (b[16] == b'-' && (18..=21).contains(&b.len()) && digits(17..b.len())))
}

pub fn path_name(s: &str) -> &str {
    s.split('/').filter(|p| !p.is_empty() && *p != ".").next_back().unwrap_or("")
}

pub fn path_stem(s: &str) -> &str {
    let name = path_name(s);
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[..i],
        _ => name,
    }
}

pub fn rec_id(rec: &Dict) -> Option<String> {
    let id = rec.at("id");
    let rid = if id.truthy() {
        id.clone()
    } else if rec.at("image").truthy() {
        Py::from(path_stem(&py_str(rec.at("image"))))
    } else {
        Py::from("")
    };
    rid.as_str().filter(|s| id_ok(s)).map(str::to_string)
}

pub fn photo_id(name: &str) -> String {
    let n = name.chars().count();
    let stem = chars(name, 0, n.saturating_sub(4));
    ["_t", "_result"].iter().find_map(|t| stem.strip_suffix(t).map(str::to_string)).unwrap_or(stem)
}

pub fn limit_bytes(limit_gb: &Py) -> f64 {
    match py_float(limit_gb.or(&Py::Int(0))) {
        Ok(v) if v.is_finite() && v > 0.0 => v * 1073741824.0,
        _ => 0.0,
    }
}

pub fn usable(rec: &Dict) -> bool {
    let screws = match rec.at("screws") {
        Py::Null => Vec::new(),
        Py::List(l) if l.iter().all(|s| s.as_dict().is_some()) => l.clone(),
        _ => return false,
    };
    score(&screws, rec.at("expected").or(&Py::Int(0)), false).is_ok() && rec_id(rec).is_some()
}

fn parse_line(line: &[u8]) -> Option<Dict> {
    match loads_lossy(line) {
        Ok(Py::Dict(r)) if usable(&r) => {
            let id = rec_id(&r)?;
            Some(r.with("id", Py::Str(id)))
        }
        _ => None,
    }
}

pub fn parse_lines(data: &[u8]) -> Vec<Dict> {
    data.split(|c| *c == b'\n').filter_map(parse_line).collect()
}

pub fn line_id(line: &[u8]) -> Option<String> {
    parse_line(line).and_then(|r| r.at("id").as_str().map(str::to_string))
}

pub fn plain_error(e: &std::io::Error) -> &'static str {
    match e.raw_os_error() {
        Some(libc::EACCES | libc::EPERM) => "파일을 지우거나 고칠 권한이 없습니다",
        Some(libc::ENOSPC) => "디스크에 남은 공간이 없습니다",
        Some(libc::EROFS) => "디스크가 읽기 전용입니다",
        _ if e.kind() == std::io::ErrorKind::PermissionDenied => "파일을 지우거나 고칠 권한이 없습니다",
        _ => "파일 오류",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OsStep {
    Open(std::path::PathBuf),
    Write,
    Replace(std::path::PathBuf, std::path::PathBuf),
}

pub fn py_os_text(e: &std::io::Error, step: &OsStep) -> String {
    let Some(n) = e.raw_os_error() else { return e.to_string() };
    let msg = unsafe { std::ffi::CStr::from_ptr(libc::strerror(n)) }.to_string_lossy().into_owned();
    let q = |p: &std::path::Path| super::pyjson::py_repr_str(&p.to_string_lossy());
    match step {
        OsStep::Open(p) => format!("[Errno {n}] {msg}: {}", q(p)),
        OsStep::Write => format!("[Errno {n}] {msg}"),
        OsStep::Replace(a, b) => format!("[Errno {n}] {msg}: {} -> {}", q(a), q(b)),
    }
}

pub fn py_os_error(e: &std::io::Error, path: &std::path::Path) -> String {
    py_os_text(e, &OsStep::Open(path.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pydict;

    fn screw(n: i64, conf: Option<f64>, status: &str) -> Py {
        let mut d = pydict![("n", n), ("x", 100 * n), ("y", 50i64), ("r", 20i64), ("status", status)];
        if let Some(c) = conf {
            d.set("conf", Py::Float(c));
        }
        Py::Dict(d)
    }

    fn sc(v: i64, basis: &str, low: Option<i64>) -> Result<Score, PyErr> {
        Ok(Score { value: v, basis: basis.into(), low })
    }

    #[test]
    fn score_mean_and_slots() {
        let avg = "나사 인식 신뢰도 평균";
        assert_eq!(score(&[screw(1, Some(0.9), "ok"), screw(2, Some(0.8), "ok")], &Py::Int(0), false), sc(85, avg, Some(80)));
        assert_eq!(score(&[], &Py::Int(0), false), sc(0, avg, None));
        let four = [screw(1, Some(0.9), "ok"), screw(2, None, "missing"), screw(3, Some(0.7), "ok"), screw(4, None, "missing")];
        assert_eq!(score(&four, &Py::Int(4), false), sc(40, "나사 자리 4곳 기준, 못 찾은 자리는 0점", Some(70)));
        assert_eq!(score(&[screw(1, None, "missing")], &Py::Int(1), false), sc(0, "나사 자리 1곳 기준, 못 찾은 자리는 0점", None));
        assert_eq!(score(&[screw(1, Some(1.0), "ok"), screw(2, Some(1.0), "ok")], &Py::Int(2), false).unwrap().value, 100);
        assert_eq!(score(&[screw(1, None, "ok"), screw(2, Some(0.5), "ok")], &Py::Int(0), false), sc(25, avg, Some(0)));
    }

    #[test]
    fn score_by_count() {
        let two = [screw(1, Some(0.9), "ok"), screw(2, Some(0.7), "ok")];
        assert_eq!(score(&two, &Py::Int(4), true), sc(40, "나사 수 4개 기준, 못 찾은 나사는 0점", Some(70)));
        assert_eq!(score(&two, &Py::Int(2), true), sc(80, "나사 수 2개 기준, 못 찾은 나사는 0점", Some(70)));
        assert_eq!(score(&two, &Py::Int(1), true).unwrap().value, 80);
        assert_eq!(score(&[], &Py::Int(3), true), sc(0, "나사 수 3개 기준, 못 찾은 나사는 0점", None));
        assert_eq!(score(&two, &Py::Int(0), true), score(&two, &Py::Int(0), false));
        let eight: Vec<Py> = (1..=8).map(|i| screw(i, Some(0.87), "ok")).collect();
        assert_eq!(score(&eight, &Py::Int(9), true).unwrap().value, 77);
        assert_eq!(score(&eight, &Py::Int(0), false).unwrap().value, 87);
    }

    #[test]
    fn score_rounds_half_to_even_like_python() {
        assert_eq!(score(&[screw(1, Some(0.125), "ok")], &Py::Int(0), false).unwrap().value, 12);
        assert_eq!(score(&[screw(1, Some(0.375), "ok")], &Py::Int(0), false).unwrap().value, 38);
        assert_eq!(score(&[screw(1, Some(1.5), "ok")], &Py::Int(0), false).unwrap().value, 100);
        assert_eq!(score(&[screw(1, Some(-0.5), "ok")], &Py::Int(0), false).unwrap().low, Some(0));
    }

    #[test]
    fn score_odd_values_like_python() {
        let one = [screw(1, Some(0.5), "ok")];
        assert_eq!(score(&one, &Py::from("3"), false), Err(PyErr::Type));
        assert_eq!(score(&one, &Py::Bool(true), false), sc(50, "나사 자리 True곳 기준, 못 찾은 자리는 0점", Some(50)));
        assert_eq!(score(&one, &Py::Float(2.5), false), sc(20, "나사 자리 2.5곳 기준, 못 찾은 자리는 0점", Some(50)));
        assert_eq!(score(&one, &Py::Int(-3), false).unwrap().basis, "나사 인식 신뢰도 평균");
        assert_eq!(score(&one, &Py::Float(f64::NAN), false).unwrap().basis, "나사 인식 신뢰도 평균");
        let mut d = screw(1, None, "ok").as_dict().unwrap().clone();
        d.set("conf", Py::from(" 0.5 "));
        assert_eq!(score(&[Py::Dict(d.clone())], &Py::Int(0), false).unwrap().value, 50);
        d.set("conf", Py::from("높음"));
        assert_eq!(score(&[Py::Dict(d.clone())], &Py::Int(0), false), Err(PyErr::Value));
        d.set("conf", Py::Float(f64::INFINITY));
        assert_eq!(score(&[Py::Dict(d)], &Py::Int(0), false), Err(PyErr::Overflow));
        assert_eq!(score(&[Py::Int(1)], &Py::Int(0), false), Err(PyErr::Type));
    }

    #[test]
    fn expect_count_only_when_no_slots() {
        assert_eq!(expect_count(8, 0, &Py::Int(9)), (9, Some(1), true));
        assert_eq!(expect_count(8, 0, &Py::Int(8)), (8, Some(0), true));
        assert_eq!(expect_count(8, 0, &Py::Int(5)), (5, Some(0), true));
        assert_eq!(expect_count(0, 0, &Py::Int(3)), (3, Some(3), true));
        assert_eq!(expect_count(8, 0, &Py::Int(0)), (0, None, false));
        assert_eq!(expect_count(8, 0, &Py::Null), (0, None, false));
        assert_eq!(expect_count(6, 8, &Py::Int(8)), (8, None, false));
        for bad in [Py::Int(-1), Py::Int(100), Py::from("8"), Py::Float(2.0), Py::Bool(true), Py::List(vec![Py::Int(8)])] {
            assert_eq!(expect_count(8, 0, &bad), (0, None, false), "{bad:?}");
            assert_eq!(count_no(&bad), None);
        }
        assert_eq!((count_no(&Py::Int(0)), count_no(&Py::Int(99))), (Some(0), Some(99)));
    }

    fn when() -> DateTime {
        DateTime::new(2026, 1, 2, 3, 4, 5, 100000).unwrap()
    }

    #[test]
    fn record_id_like_python() {
        let rid = |p: &str, s: i64, f: i64, r: i64, face: Py| record_id(when(), &Py::from(p), &Py::Int(s.into()), &Py::Int(f.into()), &Py::Int(r.into()), &face).unwrap();
        assert_eq!(rid("PART-01", 61, 5, 2, Py::Null), "20260102-030405_PART-01_f1_061_n05_a02_100");
        assert_eq!(rid("PART-01", 42, 5, 1, Py::Int(3)), "20260102-030405_PART-01_f3_042_n05_a01_100");
        assert_eq!(rid("PART-01", 100, 0, 0, Py::Int(6)), "20260102-030405_PART-01_f6_100_n00_a00_100");
        assert_eq!(rid("b_2", 7, 120, 3, Py::Null), "20260102-030405_B2_f1_007_n99_a03_100");
        assert_eq!(rid("", 7, 1, 1, Py::Null).split('_').nth(1), Some("X"));
        assert_eq!(rid("M", 1000, -3, 1, Py::Int(9)), "20260102-030405_M_f9_999_n00_a01_100");
        for bad in [Py::Null, Py::Int(0), Py::Int(-1), Py::Int(10), Py::from("3"), Py::Bool(true), Py::Float(2.0)] {
            assert_eq!(rid("M-12", 87, 5, 2, bad.clone()).split('_').nth(2), Some("f1"), "{bad:?}");
        }
        assert_eq!(record_id(when(), &Py::from("A"), &Py::Float(61.9), &Py::from("5"), &Py::Null, &Py::Null).unwrap(), "20260102-030405_A_f1_061_n05_a00_100");
        assert_eq!(record_id(when(), &Py::from("A"), &Py::from("높음"), &Py::Null, &Py::Null, &Py::Null), Err(PyErr::Value));
        assert!(id_ok(&rid("M-12", 87, 5, 2, Py::Int(4))));
        assert_eq!(safe_code(&Py::List(vec![Py::from("ab"), Py::Bool(true)])), "ABTRUE");
        assert_eq!(safe_code(&Py::Int(0)), "X");
        assert_eq!(safe_code(&Py::from("part-01-very-long-code")), "PART-01-VERY");
    }

    #[test]
    fn ids_days_and_photo_names() {
        assert_eq!(id_day("20260102-030405_PART-01_f3_061_n05_a02_100"), "2026-01-02");
        assert_eq!(id_day("2026"), "2026--");
        assert_eq!(photo_id("20260102-030405_PART-01_f3_061_n05_a02_100.jpg"), "20260102-030405_PART-01_f3_061_n05_a02_100");
        assert_eq!(photo_id("20260102-030405_PART-01_061_n05_a02_100_t.jpg"), "20260102-030405_PART-01_061_n05_a02_100");
        assert_eq!(photo_id("030405_100_result.jpg"), "030405_100");
        assert_eq!(photo_id("030405_100.jpg"), "030405_100");
        assert_eq!(photo_id("가.jpg"), "가");
        assert_eq!(photo_id("ab"), "");
        assert!(date_ok("2024-09-20") && !date_ok("2024-09-20\n") && !date_ok("2024-9-20") && !date_ok("２０２４-09-20") && !date_ok("../.."));
        assert!(id_ok("abc_-9") && !id_ok("abc\n") && !id_ok("") && !id_ok(&"a".repeat(81)) && id_ok(&"a".repeat(80)) && !id_ok("../x"));
        assert!(code_ok("PART-01") && !code_ok("PART-01\n") && !code_ok("B_02") && !code_ok("TOOLONGCODE13") && !code_ok("a"));
        assert!(unit_ok("U20240921-080001") && unit_ok("U20240921-080001-2") && unit_ok("U20240921-080001-1234"));
        assert!(!unit_ok("U20240921-080001-12345") && !unit_ok("U20240921-080001-") && !unit_ok("가짜") && !unit_ok("U2024092-080001") && !unit_ok("U20240921-080001\n"));
    }

    #[test]
    fn path_name_and_stem_like_purepath() {
        assert_eq!(path_stem("030405_100.jpg"), "030405_100");
        assert_eq!(path_stem("a/b.c.jpg"), "b.c");
        assert_eq!(path_stem(".jpg"), ".jpg");
        assert_eq!(path_stem("x."), "x.");
        assert_eq!(path_stem("a/./"), "a");
        assert_eq!(path_stem(".."), "..");
        assert_eq!(path_name("/"), "");
        assert_eq!(path_name("../../etc/x.jpg"), "x.jpg");
    }

    #[test]
    fn stamp_like_python() {
        let now = DateTime::new(2024, 9, 20, 18, 15, 31, 5000).unwrap();
        assert_eq!(stamp(&Py::from("18:15:30"), now), DateTime::new(2024, 9, 20, 18, 15, 30, 5000).unwrap());
        let midnight = DateTime::new(2024, 9, 21, 0, 0, 0, 100000).unwrap();
        assert_eq!(stamp(&Py::from("23:59:59"), midnight), DateTime::new(2024, 9, 20, 23, 59, 59, 100000).unwrap());
        assert_eq!(stamp(&Py::Null, now), now);
        assert_eq!(stamp(&Py::from("09:00:00"), now), now);
        assert_eq!(stamp(&Py::from("18:15:32"), now), now);
        assert_eq!(stamp(&Py::from("18:10:31"), now), DateTime::new(2024, 9, 20, 18, 10, 31, 5000).unwrap());
        assert_eq!(stamp(&Py::from("18:10:30"), now), now);
        assert_eq!(stamp(&Py::from("18:15:3"), now), DateTime::new(2024, 9, 20, 18, 15, 3, 5000).unwrap());
    }

    #[test]
    fn parse_hms_like_strptime() {
        assert_eq!(parse_hms("18:15:30"), Some((18, 15, 30)));
        assert_eq!(parse_hms("9:5:3"), Some((9, 5, 3)));
        assert_eq!(parse_hms("23:59:59"), Some((23, 59, 59)));
        for bad in ["24:00:00", "18:60:00", "18:15:60", "18:15:61", "18:15:30 ", " 18:15:30", "18:15", "18-15-30", "", "None", "181530", "18:15:300", "１８:15:30"] {
            assert_eq!(parse_hms(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn rec_id_from_id_or_image() {
        assert_eq!(rec_id(&pydict![("id", "abc")]).as_deref(), Some("abc"));
        assert_eq!(rec_id(&pydict![("image", "030405_100.jpg")]).as_deref(), Some("030405_100"));
        assert_eq!(rec_id(&pydict![("id", ""), ("image", "dir/x.jpg")]).as_deref(), Some("x"));
        assert_eq!(rec_id(&pydict![("id", Py::List(vec![Py::from("x")]))]), None);
        assert_eq!(rec_id(&pydict![("id", "../x")]), None);
        assert_eq!(rec_id(&pydict![("image", "a b.jpg")]), None);
        assert_eq!(rec_id(&Dict::new()), None);
    }

    #[test]
    fn limit_bytes_like_python() {
        assert_eq!(limit_bytes(&Py::Float(1.0)), 1073741824.0);
        assert_eq!(limit_bytes(&Py::from("0.5")), 536870912.0);
        assert_eq!(limit_bytes(&Py::Bool(true)), 1073741824.0);
        for zero in [Py::Null, Py::Int(0), Py::Int(-1), Py::from("x"), Py::Float(f64::INFINITY), Py::Float(f64::NAN), Py::List(vec![Py::Int(1)])] {
            assert_eq!(limit_bytes(&zero), 0.0, "{zero:?}");
        }
    }

    #[test]
    fn usable_and_parse_lines_skip_odd_lines() {
        let data = b"{\"image\": \"a1.jpg\", \"screws\": [1, 2], \"expected\": 0}\n{\"image\": \"a2.jpg\", \"screws\": [], \"expected\": \"\xec\x85\x8b\"}\n{\"image\": \"a3.jpg\", \"screws\": [{\"conf\": \"high\"}]}\n[1, 2]\n{\"id\": [\"x\"]}\n{bad\n{\"image\": \"ok.jpg\", \"screws\": [{\"conf\": 0.5}]}\n\n{\"id\": \"b\", \"screws\": null}\n{\"id\": \"c\", \"screws\": [{\"conf\": 1e999, \"status\": \"ok\"}]}\n{\"id\": \"d\", \"screws\": [{\"conf\": 1e999, \"status\": \"missing\"}]}";
        let got: Vec<_> = parse_lines(data).iter().map(|r| r.at("id").as_str().unwrap().to_string()).collect();
        assert_eq!(got, ["ok", "b", "d"]);
        assert_eq!(parse_lines(b"{\"image\": \"x.jpg\"}")[0].keys().collect::<Vec<_>>(), ["image", "id"]);
        assert_eq!(line_id(b"{\"image\": \"x.jpg\"}\n").as_deref(), Some("x"));
        assert_eq!(line_id(b"{\"image\": \"x.jpg\", \"screws\": 3}\n"), None);
        assert!(!usable(&pydict![("id", "030405_100"), ("screws", Py::List(vec![Py::Dict(pydict![("conf", f64::INFINITY)])]))]));
    }

    #[test]
    fn huge_expected_is_overflow_like_python() {
        let huge = Py::BigInt(format!("1{}", "0".repeat(400)));
        assert_eq!(score(&[], &huge, false), Err(PyErr::Overflow));
        assert_eq!(score(&[], &huge, true), Err(PyErr::Overflow));
        assert!(!usable(&pydict![("id", "a"), ("expected", huge.clone())]));
        assert!(parse_lines(format!("{{\"id\": \"a\", \"expected\": 1{}}}\n", "0".repeat(400)).as_bytes()).is_empty());
        assert_eq!(score(&[], &Py::BigInt(format!("1{}", "0".repeat(40))), false).map(|s| s.value), Ok(0));
        assert_eq!(score(&[], &Py::BigInt(format!("-1{}", "0".repeat(400))), false).map(|s| s.basis), Ok("나사 인식 신뢰도 평균".to_string()));
        assert_eq!(score(&[], &Py::BigInt("179769313486231580793728971405303415079934132710037826936173778980444968292764750946649017977587207096330286416692887910946555547851940402630657488671505820681908902000708383676273854845817711531764475730270069855571366959622842914819860834936475292719074168444365510704342711559699508093042880177904174497792".into()), false), Err(PyErr::Overflow));
        assert_eq!(score(&[], &Py::BigInt("179769313486231570814527423731704356798070567525844996598917476803157260780028538760589558632766878171540458953514382464234321326889464182768467546703537516986049910576551282076245490090389328944075868508455133942304583236903222948165808559332123348274797826204144723168738177180919299881250404026184124858368".into()), false).map(|s| s.value), Ok(0));
        assert!(usable(&pydict![("id", "a"), ("expected", Py::BigInt(format!("1{}", "0".repeat(40))))]));
    }

    #[test]
    fn plain_error_texts() {
        use std::io::Error;
        assert_eq!(plain_error(&Error::from_raw_os_error(libc::EACCES)), "파일을 지우거나 고칠 권한이 없습니다");
        assert_eq!(plain_error(&Error::from_raw_os_error(libc::EPERM)), "파일을 지우거나 고칠 권한이 없습니다");
        assert_eq!(plain_error(&Error::from_raw_os_error(libc::ENOSPC)), "디스크에 남은 공간이 없습니다");
        assert_eq!(plain_error(&Error::from_raw_os_error(libc::EROFS)), "디스크가 읽기 전용입니다");
        assert_eq!(plain_error(&Error::from_raw_os_error(libc::EIO)), "파일 오류");
        assert_eq!(py_os_error(&Error::from_raw_os_error(libc::EACCES), std::path::Path::new("/a/b.tmp")), "[Errno 13] Permission denied: '/a/b.tmp'");
    }

    #[test]
    fn os_error_text_per_step_like_python() {
        use std::io::Error;
        use std::path::PathBuf;
        let e = |n| Error::from_raw_os_error(n);
        assert_eq!(py_os_text(&e(libc::ENOSPC), &OsStep::Write), "[Errno 28] No space left on device");
        assert_eq!(py_os_text(&e(libc::ENOENT), &OsStep::Replace(PathBuf::from("a"), PathBuf::from("b"))), "[Errno 2] No such file or directory: 'a' -> 'b'");
        assert_eq!(py_os_text(&e(libc::EISDIR), &OsStep::Open(PathBuf::from("/x/it's"))), "[Errno 21] Is a directory: \"/x/it's\"");
        assert_eq!(py_os_text(&Error::other("가짜"), &OsStep::Write), "가짜");
    }
}
