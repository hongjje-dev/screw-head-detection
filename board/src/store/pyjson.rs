//! 파이썬과 같은 방식으로 움직이는 JSON 값(Py)과 순서를 지키는 사전(Dict).
//! 읽기와 쓰기, 같은지 비교, 참과 거짓, 수와 글의 변환을 맡는다.

use crate::inspect::py_repr;
use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub enum Py {
    Null,
    Bool(bool),
    Int(i128),
    BigInt(String),
    Float(f64),
    Str(String),
    List(Vec<Py>),
    Dict(Dict),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dict(pub Vec<(String, Py)>);

impl Dict {
    pub fn new() -> Dict {
        Dict(Vec::new())
    }

    pub fn get(&self, k: &str) -> Option<&Py> {
        self.0.iter().find(|(key, _)| key == k).map(|(_, v)| v)
    }

    pub fn at(&self, k: &str) -> &Py {
        self.get(k).unwrap_or(&Py::Null)
    }

    pub fn contains(&self, k: &str) -> bool {
        self.get(k).is_some()
    }

    pub fn set(&mut self, k: &str, v: Py) {
        match self.0.iter_mut().find(|(key, _)| key == k) {
            Some(slot) => slot.1 = v,
            None => self.0.push((k.to_string(), v)),
        }
    }

    pub fn with(mut self, k: &str, v: Py) -> Dict {
        self.set(k, v);
        self
    }

    pub fn remove(&mut self, k: &str) -> Option<Py> {
        let i = self.0.iter().position(|(key, _)| key == k)?;
        Some(self.0.remove(i).1)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(k, _)| k.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Py)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn from_pairs<I: IntoIterator<Item = (String, Py)>>(pairs: I) -> Dict {
        pairs.into_iter().fold(Dict::new(), |d, (k, v)| d.with(&k, v))
    }
}

impl From<&str> for Py {
    fn from(s: &str) -> Py {
        Py::Str(s.to_string())
    }
}
impl From<String> for Py {
    fn from(s: String) -> Py {
        Py::Str(s)
    }
}
impl From<i64> for Py {
    fn from(v: i64) -> Py {
        Py::Int(v.into())
    }
}
impl From<usize> for Py {
    fn from(v: usize) -> Py {
        Py::Int(v as i128)
    }
}
impl From<bool> for Py {
    fn from(v: bool) -> Py {
        Py::Bool(v)
    }
}
impl From<f64> for Py {
    fn from(v: f64) -> Py {
        Py::Float(v)
    }
}
impl From<Dict> for Py {
    fn from(d: Dict) -> Py {
        Py::Dict(d)
    }
}
impl<T: Into<Py>> From<Option<T>> for Py {
    fn from(v: Option<T>) -> Py {
        v.map_or(Py::Null, Into::into)
    }
}

#[macro_export]
macro_rules! pydict {
    ($(($k:expr, $v:expr)),* $(,)?) => {
        $crate::store::Dict(vec![$(($k.to_string(), $crate::store::Py::from($v))),*])
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PyErr {
    Type,
    Value,
    Overflow,
}

impl Py {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Py::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Py::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Py]> {
        match self {
            Py::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i128> {
        match self {
            Py::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Py::Null)
    }

    pub fn at(&self, k: &str) -> &Py {
        self.as_dict().map_or(&Py::Null, |d| d.at(k))
    }

    pub fn truthy(&self) -> bool {
        match self {
            Py::Null => false,
            Py::Bool(b) => *b,
            Py::Int(i) => *i != 0,
            Py::BigInt(_) => true,
            Py::Float(f) => *f != 0.0,
            Py::Str(s) => !s.is_empty(),
            Py::List(l) => !l.is_empty(),
            Py::Dict(d) => !d.is_empty(),
        }
    }

    pub fn or<'a>(&'a self, w: &'a Py) -> &'a Py {
        if self.truthy() { self } else { w }
    }

    fn num(&self) -> Option<f64> {
        match self {
            Py::Bool(b) => Some(*b as i32 as f64),
            Py::Int(i) => Some(*i as f64),
            Py::BigInt(s) => s.parse().ok(),
            Py::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn finite_num(&self) -> Option<f64> {
        match self {
            Py::Int(_) | Py::BigInt(_) | Py::Float(_) => self.num().filter(|f| f.is_finite()),
            _ => None,
        }
    }
}

pub fn py_eq(a: &Py, b: &Py) -> bool {
    use Py::*;
    match (a, b) {
        (Null, Null) => true,
        (Str(x), Str(y)) => x == y,
        (List(x), List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Dict(x), Dict(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w))),
        (BigInt(x), BigInt(y)) => x == y,
        (BigInt(_), Int(_) | Bool(_)) | (Int(_) | Bool(_), BigInt(_)) => false,
        (Float(f), x @ (Int(_) | Bool(_))) | (x @ (Int(_) | Bool(_)), Float(f)) => f.fract() == 0.0 && f.abs() < 1.7e38 && int_or_bool(x) == Some(*f as i128),
        (Float(f), BigInt(s)) | (BigInt(s), Float(f)) => f.is_finite() && f.fract() == 0.0 && format!("{f:.0}") == *s,
        (Float(x), Float(y)) => x == y,
        (Int(_) | Bool(_), Int(_) | Bool(_)) => int_or_bool(a) == int_or_bool(b),
        _ => false,
    }
}

fn int_or_bool(v: &Py) -> Option<i128> {
    match v {
        Py::Int(i) => Some(*i),
        Py::Bool(b) => Some(*b as i128),
        _ => None,
    }
}

pub fn py_str(v: &Py) -> String {
    match v {
        Py::Str(s) => s.clone(),
        _ => py_repr_value(v),
    }
}

pub fn py_repr_value(v: &Py) -> String {
    match v {
        Py::Null => "None".into(),
        Py::Bool(true) => "True".into(),
        Py::Bool(false) => "False".into(),
        Py::Int(i) => i.to_string(),
        Py::BigInt(s) => s.clone(),
        Py::Float(f) => py_repr(*f),
        Py::Str(s) => py_repr_str(s),
        Py::List(l) => format!("[{}]", l.iter().map(py_repr_value).collect::<Vec<_>>().join(", ")),
        Py::Dict(d) => format!("{{{}}}", d.iter().map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr_value(v))).collect::<Vec<_>>().join(", ")),
    }
}

pub fn py_repr_str(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if !py_printable(c) => {
                let n = c as u32;
                let _ = if n < 0x100 { write!(out, "\\x{n:02x}") } else if n < 0x10000 { write!(out, "\\u{n:04x}") } else { write!(out, "\\U{n:08x}") };
            }
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

fn py_printable(c: char) -> bool {
    !matches!(c as u32,
        0x00..=0x1f | 0x7f..=0xa0 | 0xad | 0x1680 | 0x2000..=0x200f | 0x2028..=0x202f | 0x205f..=0x2064 | 0x3000 | 0xfeff | 0xd800..=0xdfff | 0xe000..=0xf8ff | 0xfff9..=0xfffb)
}

pub fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_space)
}

fn strip_underscores(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let ok = b.iter().enumerate().all(|(i, &c)| c != b'_' || (i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit()));
    ok.then(|| s.replace('_', ""))
}

pub fn py_float(v: &Py) -> Result<f64, PyErr> {
    match v {
        Py::Bool(_) | Py::Int(_) | Py::Float(_) => Ok(v.num().unwrap_or(0.0)),
        Py::BigInt(s) => s.parse::<f64>().ok().filter(|f| f.is_finite()).ok_or(PyErr::Overflow),
        Py::Str(s) => {
            let t = py_strip(s);
            let body = t.trim_start_matches(['+', '-']);
            let named = ["inf", "infinity", "nan"].iter().any(|n| body.eq_ignore_ascii_case(n));
            let shape = !body.is_empty()
                && body.len() + 1 >= t.len()
                && body.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-' | b'_'))
                && body.bytes().any(|c| c.is_ascii_digit());
            if named {
                return t.parse::<f64>().map_err(|_| PyErr::Value);
            }
            if !shape {
                return Err(PyErr::Value);
            }
            let clean = strip_underscores(t).ok_or(PyErr::Value)?;
            clean.parse::<f64>().map_err(|_| PyErr::Value)
        }
        _ => Err(PyErr::Type),
    }
}

pub fn py_int(v: &Py) -> Result<i128, PyErr> {
    match v {
        Py::Bool(b) => Ok(*b as i128),
        Py::Int(i) => Ok(*i),
        Py::BigInt(s) => Ok(if s.starts_with('-') { i128::MIN } else { i128::MAX }),
        Py::Float(f) if f.is_nan() => Err(PyErr::Value),
        Py::Float(f) if f.is_infinite() => Err(PyErr::Overflow),
        Py::Float(f) => Ok(f.trunc() as i128),
        Py::Str(s) => {
            let t = py_strip(s);
            let (neg, digits) = match t.as_bytes().first() {
                Some(b'-') => (true, &t[1..]),
                Some(b'+') => (false, &t[1..]),
                _ => (false, t),
            };
            if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit() || c == b'_') {
                return Err(PyErr::Value);
            }
            let clean = strip_underscores(digits).ok_or(PyErr::Value)?;
            Ok(match clean.parse::<i128>() {
                Ok(n) => if neg { -n } else { n },
                Err(_) => if neg { i128::MIN } else { i128::MAX },
            })
        }
        _ => Err(PyErr::Type),
    }
}

pub const MAX_DEPTH: usize = 990;

pub fn loads(s: &str) -> Result<Py, String> {
    let mut p = Parser { s: s.as_bytes(), src: s, i: 0 };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(format!("Extra data: {}", p.i));
    }
    Ok(v)
}

pub fn loads_lossy(b: &[u8]) -> Result<Py, String> {
    loads(&String::from_utf8_lossy(b))
}

pub fn loads_utf8(b: &[u8]) -> Result<Py, String> {
    std::str::from_utf8(b).map_err(|e| e.to_string()).and_then(loads)
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what}: {}", self.i))
    }

    fn eat(&mut self, lit: &str) -> bool {
        if self.s[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: usize) -> Result<Py, String> {
        let Some(&c) = self.s.get(self.i) else { return self.err("Expecting value") };
        match c {
            b'"' => self.string().map(Py::Str),
            b'{' => self.object(depth + 1),
            b'[' => self.array(depth + 1),
            b'n' if self.eat("null") => Ok(Py::Null),
            b't' if self.eat("true") => Ok(Py::Bool(true)),
            b'f' if self.eat("false") => Ok(Py::Bool(false)),
            b'N' if self.eat("NaN") => Ok(Py::Float(f64::NAN)),
            b'I' if self.eat("Infinity") => Ok(Py::Float(f64::INFINITY)),
            b'-' if self.s[self.i..].starts_with(b"-Infinity") => {
                self.i += 9;
                Ok(Py::Float(f64::NEG_INFINITY))
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => self.err("Expecting value"),
        }
    }

    fn number(&mut self) -> Result<Py, String> {
        let start = self.i;
        let digits = |p: &mut Self| {
            let a = p.i;
            while p.i < p.s.len() && p.s[p.i].is_ascii_digit() {
                p.i += 1;
            }
            p.i - a
        };
        if self.s[self.i] == b'-' {
            self.i += 1;
        }
        match self.s.get(self.i) {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => {
                digits(self);
            }
            _ => {
                self.i = start;
                return self.err("Expecting value");
            }
        }
        let mut float = false;
        if self.s.get(self.i) == Some(&b'.') && self.s.get(self.i + 1).is_some_and(u8::is_ascii_digit) {
            self.i += 1;
            digits(self);
            float = true;
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            let save = self.i;
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if digits(self) > 0 {
                float = true;
            } else {
                self.i = save;
            }
        }
        let text = &self.src[start..self.i];
        if float {
            return text.parse::<f64>().map(Py::Float).or_else(|_| self.err("Bad number"));
        }
        Ok(match text.parse::<i128>() {
            Ok(n) => Py::Int(n),
            Err(_) => Py::BigInt(text.to_string()),
        })
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.i..self.i + 4).and_then(|b| std::str::from_utf8(b).ok()).filter(|t| t.bytes().all(|c| c.is_ascii_hexdigit()));
        match h.and_then(|t| u32::from_str_radix(t, 16).ok()) {
            Some(v) => {
                self.i += 4;
                Ok(v)
            }
            None => self.err("Invalid \\uXXXX escape"),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out = String::new();
        loop {
            let a = self.i;
            while self.i < self.s.len() && !matches!(self.s[self.i], b'"' | b'\\') && self.s[self.i] >= 0x20 {
                self.i += 1;
            }
            out.push_str(&self.src[a..self.i]);
            match self.s.get(self.i) {
                None => return self.err("Unterminated string"),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let Some(&e) = self.s.get(self.i) else { return self.err("Unterminated string") };
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut c = self.hex4()?;
                            if (0xd800..0xdc00).contains(&c) && self.s[self.i..].starts_with(b"\\u") {
                                let save = self.i;
                                self.i += 2;
                                let lo = self.hex4()?;
                                if (0xdc00..0xe000).contains(&lo) {
                                    c = 0x10000 + ((c - 0xd800) << 10) + (lo - 0xdc00);
                                } else {
                                    self.i = save;
                                }
                            }
                            out.push(char::from_u32(c).unwrap_or('\u{fffd}'));
                        }
                        _ => {
                            self.i -= 1;
                            return self.err("Invalid \\escape");
                        }
                    }
                }
                Some(_) => return self.err("Invalid control character"),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Py, String> {
        if depth > MAX_DEPTH {
            return self.err("너무 깊게 겹쳤습니다");
        }
        self.i += 1;
        let mut out = Vec::new();
        self.ws();
        if self.eat("]") {
            return Ok(Py::List(out));
        }
        loop {
            out.push(self.value(depth)?);
            self.ws();
            if self.eat("]") {
                return Ok(Py::List(out));
            }
            if !self.eat(",") {
                return self.err("Expecting ',' delimiter");
            }
            self.ws();
        }
    }

    fn object(&mut self, depth: usize) -> Result<Py, String> {
        if depth > MAX_DEPTH {
            return self.err("너무 깊게 겹쳤습니다");
        }
        self.i += 1;
        let mut out = Dict::new();
        let mut index: Option<std::collections::HashMap<String, usize>> = None;
        self.ws();
        if self.eat("}") {
            return Ok(Py::Dict(out));
        }
        loop {
            if self.s.get(self.i) != Some(&b'"') {
                return self.err("Expecting property name enclosed in double quotes");
            }
            let k = self.string()?;
            self.ws();
            if !self.eat(":") {
                return self.err("Expecting ':' delimiter");
            }
            self.ws();
            let v = self.value(depth)?;
            put_key(&mut out, &mut index, k, v);
            self.ws();
            if self.eat("}") {
                return Ok(Py::Dict(out));
            }
            if !self.eat(",") {
                return self.err("Expecting ',' delimiter");
            }
            self.ws();
        }
    }
}

fn put_key(out: &mut Dict, index: &mut Option<std::collections::HashMap<String, usize>>, k: String, v: Py) {
    const INDEX_FROM: usize = 16;
    if index.is_none() && out.len() >= INDEX_FROM {
        *index = Some(out.0.iter().enumerate().map(|(i, (key, _))| (key.clone(), i)).collect());
    }
    match index {
        Some(ix) => match ix.get(&k) {
            Some(&i) => out.0[i].1 = v,
            None => {
                ix.insert(k.clone(), out.0.len());
                out.0.push((k, v));
            }
        },
        None => out.set(&k, v),
    }
}

pub fn dumps(v: &Py) -> String {
    let mut out = String::new();
    dump(v, None, 0, &mut out);
    out
}

pub fn dumps_indent(v: &Py, n: usize) -> String {
    let mut out = String::new();
    dump(v, Some(n), 0, &mut out);
    out
}

fn dump_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn dump_float(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else {
        py_repr(f)
    }
}

fn dump(v: &Py, indent: Option<usize>, level: usize, out: &mut String) {
    let sep = |out: &mut String, lv: usize| match indent {
        Some(n) => {
            out.push('\n');
            out.push_str(&" ".repeat(n * lv));
        }
        None => {}
    };
    let item_sep = if indent.is_some() { "," } else { ", " };
    match v {
        Py::Null => out.push_str("null"),
        Py::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Py::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Py::BigInt(s) => out.push_str(s),
        Py::Float(f) => out.push_str(&dump_float(*f)),
        Py::Str(s) => dump_str(s, out),
        Py::List(l) if l.is_empty() => out.push_str("[]"),
        Py::Dict(d) if d.is_empty() => out.push_str("{}"),
        Py::List(l) => {
            out.push('[');
            for (k, x) in l.iter().enumerate() {
                if k > 0 {
                    out.push_str(item_sep);
                }
                sep(out, level + 1);
                dump(x, indent, level + 1, out);
            }
            sep(out, level);
            out.push(']');
        }
        Py::Dict(d) => {
            out.push('{');
            for (k, (key, x)) in d.0.iter().enumerate() {
                if k > 0 {
                    out.push_str(item_sep);
                }
                sep(out, level + 1);
                dump_str(key, out);
                out.push_str(": ");
                dump(x, indent, level + 1, out);
            }
            sep(out, level);
            out.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(s: &str) -> String {
        dumps(&loads(s).unwrap())
    }

    #[test]
    fn keeps_key_order_and_int_float_kind() {
        assert_eq!(rt(r#"{"b": 1, "a": 1.0, "c": [1e5, -0, -0.0, 1E-7]}"#), r#"{"b": 1, "a": 1.0, "c": [100000.0, 0, -0.0, 1e-07]}"#);
        assert_eq!(rt(r#"{"a": 1, "b": 2, "a": 3}"#), r#"{"a": 3, "b": 2}"#);
    }

    #[test]
    fn floats_like_python_repr() {
        assert_eq!(rt("[0.1, 1280.0, 1e16, 1e22, 12345678.9, 0.0001, 0.00001, 1e999, -1e999, NaN, -Infinity]"),
            "[0.1, 1280.0, 1e+16, 1e+22, 12345678.9, 0.0001, 1e-05, Infinity, -Infinity, NaN, -Infinity]");
    }

    #[test]
    fn strings_ensure_ascii_false() {
        assert_eq!(dumps(&Py::from("가\"\\\n\t\u{1}\u{7f}/é")), "\"가\\\"\\\\\\n\\t\\u0001\u{7f}/é\"");
        assert_eq!(loads(r#""\u00e9\ud83d\ude00\/""#).unwrap(), Py::from("é😀/"));
        assert_eq!(loads(r#""\ud800x""#).unwrap(), Py::from("\u{fffd}x"));
    }

    #[test]
    fn indent_one_like_python() {
        let v = loads(r#"{"current": "A", "products": [{"code": "A", "n": []}, {}]}"#).unwrap();
        assert_eq!(dumps_indent(&v, 1), "{\n \"current\": \"A\",\n \"products\": [\n  {\n   \"code\": \"A\",\n   \"n\": []\n  },\n  {}\n ]\n}");
    }

    #[test]
    fn rejects_what_python_rejects() {
        for bad in ["", " ", "{", "[1,]", "{\"a\" 1}", "{'a': 1}", "01", "1.", ".5", "+1", "tru", "\"a\nb\"", "\"\\x\"", "[1] x", "\u{feff}1", "{1: 2}", "\"\\u12\""] {
            assert!(loads(bad).is_err(), "{bad:?}");
        }
        assert_eq!(loads(" \t\r\n[ 1 , {\"a\" : null} ]\n ").unwrap(), Py::List(vec![Py::Int(1), Py::Dict(pydict![("a", Py::Null)])]));
        let keys: Vec<String> = (0..40).map(|i| format!("k{i}")).collect();
        let text = format!("{{{}, \"k3\": \"끝\", \"k39\": 0, \"new\": 1, \"k20\": [], \"k0\": null}}", keys.iter().enumerate().map(|(i, k)| format!("\"{k}\": {i}")).collect::<Vec<_>>().join(", "));
        let d = loads(&text).unwrap();
        let d = d.as_dict().unwrap();
        assert_eq!(d.len(), 41);
        assert_eq!(d.keys().collect::<Vec<_>>(), keys.iter().map(String::as_str).chain(["new"]).collect::<Vec<_>>());
        assert_eq!((d.at("k3"), d.at("k39"), d.at("k20"), d.at("k0"), d.at("k5")), (&Py::from("끝"), &Py::Int(0), &Py::List(vec![]), &Py::Null, &Py::Int(5)));
        assert_eq!(dumps(&loads("{\"a\": 1, \"b\": 2, \"a\": 3}").unwrap()), "{\"a\": 3, \"b\": 2}");
        assert_eq!(loads("1e5").unwrap(), Py::Float(1e5));
        assert_eq!(loads("-0").unwrap(), Py::Int(0));
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        assert!(loads(&"[".repeat(100_000)).is_err());
        assert!(loads(&format!("{}{}", "[".repeat(MAX_DEPTH + 1), "]".repeat(MAX_DEPTH + 1))).is_err());
        assert!(loads(&format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH))).is_ok());
    }

    #[test]
    fn big_ints_kept_as_text() {
        let s = "[123456789012345678901234567890123456789012, -170141183460469231731687303715884105729]";
        assert_eq!(rt(s), s);
        assert_eq!(py_float(&loads("1234567890123456789012345678901234567890").unwrap()), Ok(1.2345678901234568e39));
    }

    #[test]
    fn invalid_utf8_lossy_vs_strict() {
        assert_eq!(loads_lossy(b"\"a\xffb\"").unwrap(), Py::from("a\u{fffd}b"));
        assert!(loads_utf8(b"\"a\xffb\"").is_err());
    }

    #[test]
    fn truthy_and_eq_like_python() {
        let falsy = [Py::Null, Py::Bool(false), Py::Int(0), Py::Float(0.0), Py::Float(-0.0), Py::from(""), Py::List(vec![]), Py::Dict(Dict::new())];
        assert!(falsy.iter().all(|v| !v.truthy()));
        assert!(Py::Float(f64::NAN).truthy() && Py::from(" ").truthy());
        assert!(py_eq(&Py::Int(1), &Py::Float(1.0)) && py_eq(&Py::Bool(true), &Py::Int(1)) && py_eq(&Py::Float(1.0), &Py::Bool(true)));
        assert!(!py_eq(&Py::Int(1), &Py::from("1")) && !py_eq(&Py::Float(f64::NAN), &Py::Float(f64::NAN)) && !py_eq(&Py::Int(1), &Py::Float(1.5)));
        assert!(py_eq(&Py::Dict(pydict![("a", 1i64), ("b", 2i64)]), &Py::Dict(pydict![("b", 2.0), ("a", true)])));
        assert!(!py_eq(&Py::Null, &Py::Bool(false)));
    }

    #[test]
    fn float_and_int_conversion_like_python() {
        assert_eq!(py_float(&Py::from(" 1_000.5 ")), Ok(1000.5));
        assert_eq!(py_float(&Py::from("-iNF")), Ok(f64::NEG_INFINITY));
        assert!(py_float(&Py::from("nan")).unwrap().is_nan());
        for bad in ["", "1__0", "_1", "1_", "abc", "1e", "0x10", "높음", "1 2"] {
            assert_eq!(py_float(&Py::from(bad)), Err(PyErr::Value), "{bad:?}");
        }
        assert_eq!(py_float(&Py::List(vec![])), Err(PyErr::Type));
        assert_eq!(py_float(&Py::Null), Err(PyErr::Type));
        assert_eq!(py_float(&Py::Bool(true)), Ok(1.0));
        assert_eq!(py_int(&Py::Float(-2.9)), Ok(-2));
        assert_eq!(py_int(&Py::from(" +0_7 ")), Ok(7));
        assert_eq!(py_int(&Py::from("2.5")), Err(PyErr::Value));
        assert_eq!(py_int(&Py::Float(f64::INFINITY)), Err(PyErr::Overflow));
        assert_eq!(py_int(&Py::Float(f64::NAN)), Err(PyErr::Value));
        assert_eq!(py_int(&Py::from("99999999999999999999999999999999999999999")), Ok(i128::MAX));
    }

    #[test]
    fn str_and_repr_like_python() {
        assert_eq!(py_str(&Py::Null), "None");
        assert_eq!(py_str(&Py::Float(2.0)), "2.0");
        assert_eq!(py_str(&Py::Bool(true)), "True");
        assert_eq!(py_str(&loads(r#"["a", 1, null, {"k": "it's"}]"#).unwrap()), r#"['a', 1, None, {'k': "it's"}]"#);
        assert_eq!(py_repr_str("a\n\u{1}\u{a0}가"), "'a\\n\\x01\\xa0가'");
        assert_eq!(py_strip("\u{1c} 가 \u{3000}"), "가");
    }
}
