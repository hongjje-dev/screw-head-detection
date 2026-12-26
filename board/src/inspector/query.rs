//! 요청 주소의 ? 뒤 값을 읽는다.
//! % 글자를 풀고 짧은 숫자를 읽는다.

pub fn split(path: &str) -> (&str, Query) {
    match path.split_once('?') {
        Some((p, q)) => (p, parse_qs(q)),
        None => (path, Query::default()),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query(pub Vec<(String, String)>);

impl Query {
    pub fn first(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

pub fn unquote_plus(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => match (hex(b[i + 1]), hex(b[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h * 16 + l);
                    i += 3;
                }
                _ => {
                    out.push(b'%');
                    i += 1;
                }
            },
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_qs(q: &str) -> Query {
    Query(
        q.split('&')
            .filter_map(|field| {
                let (k, v) = field.split_once('=')?;
                (!v.is_empty()).then(|| (unquote_plus(k), unquote_plus(v)))
            })
            .collect(),
    )
}

pub fn small_digits(s: &str, n: usize) -> Option<i64> {
    (!s.is_empty() && s.len() <= n && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_first_value() {
        let (p, q) = split("/api/records/view?date=2024-10-03&id=abc&id=def");
        assert_eq!(p, "/api/records/view");
        assert_eq!(q.first("date"), Some("2024-10-03"));
        assert_eq!(q.first("id"), Some("abc"), "같은 이름은 첫 값");
        assert_eq!(q.first("x"), None);
        assert_eq!(split("/api/state"), ("/api/state", Query::default()));
    }

    #[test]
    fn blank_and_bare_fields_are_dropped_like_parse_qs() {
        let q = parse_qs("date=&id&k=1&=2");
        assert_eq!(q.0, vec![("k".to_string(), "1".to_string()), (String::new(), "2".to_string())]);
    }

    #[test]
    fn unquote_plus_decodes_utf8_and_keeps_bad_escapes() {
        assert_eq!(unquote_plus("PART-01+%EB%A9%B4"), "PART-01 면");
        assert_eq!(unquote_plus("100%"), "100%");
        assert_eq!(unquote_plus("%zz%4"), "%zz%4");
        assert_eq!(unquote_plus("%ff"), "\u{fffd}");
        assert_eq!(unquote_plus(""), "");
    }

    #[test]
    fn small_digits_limits_length_and_ascii() {
        assert_eq!(small_digits("12", 2), Some(12));
        assert_eq!(small_digits("123", 2), None);
        assert_eq!(small_digits("", 2), None);
        assert_eq!(small_digits("-1", 2), None);
        assert_eq!(small_digits("１", 2), None, "전각 숫자는 isascii 가 아니다");
        assert_eq!(small_digits("999999999999999999", 18), Some(999999999999999999));
    }
}
