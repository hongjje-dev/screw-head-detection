//! 설정 파일(JSON)을 읽고 쓴다.
//! 설정 칸마다 이름, 종류, 기본값, 범위를 두고 검사한다. 값의 순서와 모르는 칸을 지킨다.
//! 깨진 파일은 옆으로 옮기고 기본값으로 시작한다. 저장은 임시 파일을 바꿔 넣는다.
//! 모델 폴더의 파일 목록과 순서도 정한다.

use crate::camera::CameraSettings;
use crate::inspect::{py_format_g, py_repr};
use crate::model::PEN_NAMES;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(String),
    Float(f64),
    Str(String),
    List(Vec<Json>),
    Dict(Vec<(String, Json)>),
}

impl Json {
    pub fn int(i: i64) -> Json {
        Json::Int(i.to_string())
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Dict(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Json::Null => false,
            Json::Bool(b) => *b,
            Json::Int(s) => s != "0",
            Json::Float(f) => *f != 0.0,
            Json::Str(s) => !s.is_empty(),
            Json::List(a) => !a.is_empty(),
            Json::Dict(o) => !o.is_empty(),
        }
    }

    pub fn num(&self) -> Option<f64> {
        match self {
            Json::Bool(b) => Some(*b as i64 as f64),
            Json::Int(s) => s.parse::<f64>().ok().filter(|f| f.is_finite()),
            Json::Float(f) => Some(*f),
            _ => None,
        }
    }
}

impl From<&serde_json::Value> for Json {
    fn from(v: &serde_json::Value) -> Json {
        use serde_json::Value as V;
        match v {
            V::Null => Json::Null,
            V::Bool(b) => Json::Bool(*b),
            V::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => Json::Int(i.to_string()),
                (None, Some(u)) => Json::Int(u.to_string()),
                _ => Json::Float(n.as_f64().unwrap_or(f64::NAN)),
            },
            V::String(s) => Json::Str(s.clone()),
            V::Array(a) => Json::List(a.iter().map(Json::from).collect()),
            V::Object(o) => Json::Dict(o.iter().map(|(k, v)| (k.clone(), Json::from(v))).collect()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct JsonError {
    pub msg: String,
    pub pos: usize,
    pub lineno: usize,
    pub colno: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParseError {
    Decode(JsonError),
    TooDeep,
}

pub const MAX_DEPTH: usize = 992;

fn json_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

struct Reader<'a> {
    s: &'a [char],
}

enum Fail {
    NoValue(usize),
    Err(&'static str, usize),
    Deep,
}

impl Reader<'_> {
    fn skip_ws(&self, mut i: usize) -> usize {
        while i < self.s.len() && json_ws(self.s[i]) {
            i += 1;
        }
        i
    }

    fn at(&self, i: usize) -> Option<char> {
        self.s.get(i).copied()
    }

    fn word(&self, i: usize, w: &str) -> bool {
        let n = w.chars().count();
        i + n <= self.s.len() && self.s[i..i + n].iter().copied().eq(w.chars())
    }

    fn value(&self, i: usize, depth: usize) -> Result<(Json, usize), Fail> {
        let Some(c) = self.at(i) else { return Err(Fail::NoValue(i)) };
        match c {
            '"' => self.string(i + 1).map(|(s, e)| (Json::Str(s), e)),
            '{' => self.object(i + 1, depth + 1),
            '[' => self.array(i + 1, depth + 1),
            'n' if self.word(i, "null") => Ok((Json::Null, i + 4)),
            't' if self.word(i, "true") => Ok((Json::Bool(true), i + 4)),
            'f' if self.word(i, "false") => Ok((Json::Bool(false), i + 5)),
            'N' if self.word(i, "NaN") => Ok((Json::Float(f64::NAN), i + 3)),
            'I' if self.word(i, "Infinity") => Ok((Json::Float(f64::INFINITY), i + 8)),
            '-' if self.word(i, "-Infinity") => Ok((Json::Float(f64::NEG_INFINITY), i + 9)),
            _ => self.number(i),
        }
    }

    fn number(&self, start: usize) -> Result<(Json, usize), Fail> {
        let digit = |i: usize| self.at(i).is_some_and(|c| c.is_ascii_digit());
        let mut i = start;
        if self.at(i) == Some('-') {
            i += 1;
        }
        match self.at(i) {
            Some('1'..='9') => {
                while digit(i) {
                    i += 1;
                }
            }
            Some('0') => i += 1,
            _ => return Err(Fail::NoValue(start)),
        }
        let mut float = false;
        if self.at(i) == Some('.') && digit(i + 1) {
            float = true;
            i += 2;
            while digit(i) {
                i += 1;
            }
        }
        if matches!(self.at(i), Some('e' | 'E')) && i + 1 < self.s.len() {
            let e = i;
            i += 1;
            if matches!(self.at(i), Some('-' | '+')) && i + 1 < self.s.len() {
                i += 1;
            }
            while digit(i) {
                i += 1;
            }
            if digit(i - 1) { float = true } else { i = e }
        }
        let text: String = self.s[start..i].iter().collect();
        let v = if float { Json::Float(text.parse().unwrap_or(f64::NAN)) } else { Json::Int(normalize_int(&text)) };
        Ok((v, i))
    }

    fn string(&self, mut end: usize) -> Result<(String, usize), Fail> {
        let begin = end - 1;
        let n = self.s.len();
        let mut out = String::new();
        loop {
            let mut next = end;
            while next < n && !matches!(self.s[next], '"' | '\\') {
                if (self.s[next] as u32) <= 0x1f {
                    return Err(Fail::Err("Invalid control character at", next));
                }
                next += 1;
            }
            if next >= n {
                return Err(Fail::Err("Unterminated string starting at", begin));
            }
            out.extend(&self.s[end..next]);
            let c = self.s[next];
            next += 1;
            if c == '"' {
                return Ok((out, next));
            }
            if next == n {
                return Err(Fail::Err("Unterminated string starting at", begin));
            }
            let e = self.s[next];
            if e != 'u' {
                end = next + 1;
                let ch = match e {
                    '"' | '\\' | '/' => e,
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    _ => return Err(Fail::Err("Invalid \\escape", end - 2)),
                };
                out.push(ch);
                continue;
            }
            next += 1;
            end = next + 4;
            if end >= n {
                return Err(Fail::Err("Invalid \\uXXXX escape", next - 1));
            }
            let hex4 = |from: usize| -> Option<u32> { self.s[from..from + 4].iter().try_fold(0u32, |acc, c| c.to_digit(16).map(|d| acc * 16 + d)) };
            let Some(mut c) = hex4(next) else { return Err(Fail::Err("Invalid \\uXXXX escape", end - 5)) };
            if (0xd800..0xdc00).contains(&c) && end + 6 < n && self.s[end] == '\\' && self.s[end + 1] == 'u' {
                let Some(c2) = hex4(end + 2) else { return Err(Fail::Err("Invalid \\uXXXX escape", end + 1)) };
                if (0xdc00..0xe000).contains(&c2) {
                    c = 0x10000 + (((c - 0xd800) << 10) | (c2 - 0xdc00));
                    end += 6;
                }
            }
            out.push(char::from_u32(c).unwrap_or('\u{fffd}'));
        }
    }

    fn object(&self, start: usize, depth: usize) -> Result<(Json, usize), Fail> {
        if depth > MAX_DEPTH {
            return Err(Fail::Deep);
        }
        let mut kv: Vec<(String, Json)> = vec![];
        let mut i = self.skip_ws(start);
        if self.at(i) == Some('}') {
            return Ok((Json::Dict(kv), i + 1));
        }
        loop {
            if self.at(i) != Some('"') {
                return Err(Fail::Err("Expecting property name enclosed in double quotes", i));
            }
            let (key, e) = self.string(i + 1)?;
            i = self.skip_ws(e);
            if self.at(i) != Some(':') {
                return Err(Fail::Err("Expecting ':' delimiter", i));
            }
            i = self.skip_ws(i + 1);
            let (v, e) = self.value(i, depth)?;
            match kv.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = v,
                None => kv.push((key, v)),
            }
            i = self.skip_ws(e);
            match self.at(i) {
                Some('}') => return Ok((Json::Dict(kv), i + 1)),
                Some(',') => i = self.skip_ws(i + 1),
                _ => return Err(Fail::Err("Expecting ',' delimiter", i)),
            }
        }
    }

    fn array(&self, start: usize, depth: usize) -> Result<(Json, usize), Fail> {
        if depth > MAX_DEPTH {
            return Err(Fail::Deep);
        }
        let mut items = vec![];
        let mut i = self.skip_ws(start);
        if self.at(i) == Some(']') {
            return Ok((Json::List(items), i + 1));
        }
        loop {
            let (v, e) = self.value(i, depth)?;
            items.push(v);
            i = self.skip_ws(e);
            match self.at(i) {
                Some(']') => return Ok((Json::List(items), i + 1)),
                Some(',') => i = self.skip_ws(i + 1),
                _ => return Err(Fail::Err("Expecting ',' delimiter", i)),
            }
        }
    }
}

fn normalize_int(t: &str) -> String {
    let (neg, digits) = t.strip_prefix('-').map_or((false, t), |d| (true, d));
    let d = digits.trim_start_matches('0');
    match (neg, d) {
        (_, "") => "0".into(),
        (true, d) => format!("-{d}"),
        (false, d) => d.into(),
    }
}

fn decode_error(chars: &[char], msg: &str, pos: usize) -> ParseError {
    let before = &chars[..pos.min(chars.len())];
    let lineno = before.iter().filter(|&&c| c == '\n').count() + 1;
    let colno = pos - before.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1) + 1;
    ParseError::Decode(JsonError { msg: msg.to_string(), pos, lineno, colno })
}

pub fn parse_json(text: &str) -> Result<Json, ParseError> {
    let chars: Vec<char> = text.chars().collect();
    if chars.first() == Some(&'\u{feff}') {
        return Err(decode_error(&chars, "Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let r = Reader { s: &chars };
    let start = r.skip_ws(0);
    let (v, end) = r.value(start, 0).map_err(|f| match f {
        Fail::NoValue(p) => decode_error(&chars, "Expecting value", p),
        Fail::Err(m, p) => decode_error(&chars, m, p),
        Fail::Deep => ParseError::TooDeep,
    })?;
    let end = r.skip_ws(end);
    if end != chars.len() {
        return Err(decode_error(&chars, "Extra data", end));
    }
    Ok(v)
}

pub fn py_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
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
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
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

fn dump_into(v: &Json, level: usize, indent: usize, out: &mut String) {
    let nl = |out: &mut String, lv: usize| {
        out.push('\n');
        out.push_str(&" ".repeat(lv * indent));
    };
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Int(s) => out.push_str(s),
        Json::Float(f) => out.push_str(&dump_float(*f)),
        Json::Str(s) => dump_str(s, out),
        Json::List(a) if a.is_empty() => out.push_str("[]"),
        Json::Dict(o) if o.is_empty() => out.push_str("{}"),
        Json::List(a) => {
            out.push('[');
            for (k, x) in a.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                nl(out, level + 1);
                dump_into(x, level + 1, indent, out);
            }
            nl(out, level);
            out.push(']');
        }
        Json::Dict(o) => {
            out.push('{');
            for (k, (key, x)) in o.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                nl(out, level + 1);
                dump_str(key, out);
                out.push_str(": ");
                dump_into(x, level + 1, indent, out);
            }
            nl(out, level);
            out.push('}');
        }
    }
}

pub fn dumps(v: &Json, indent: usize) -> String {
    let mut out = String::new();
    dump_into(v, 0, indent, &mut out);
    out
}

pub fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_space)
}

fn drop_underscores(s: &str) -> Option<String> {
    let b: Vec<char> = s.chars().collect();
    let ok = b.iter().enumerate().all(|(i, &c)| c != '_' || (i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit()));
    ok.then(|| s.replace('_', ""))
}

fn num_strip(s: &str) -> &str {
    s.trim_matches(char::is_whitespace)
}

pub fn py_int_str(s: &str) -> Option<String> {
    let t = drop_underscores(num_strip(s))?;
    let (sign, digits) = match t.strip_prefix(['+', '-']) {
        Some(d) => (&t[..1], d),
        None => ("", t.as_str()),
    };
    (!digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())).then(|| normalize_int(&format!("{}{digits}", if sign == "-" { "-" } else { "" })))
}

pub fn py_float_str(s: &str) -> Option<f64> {
    let t = drop_underscores(num_strip(s))?;
    if t.is_empty() || t.chars().any(py_space) {
        return None;
    }
    t.parse::<f64>().ok()
}

pub fn exact_int_text(f: f64) -> Option<String> {
    if !f.is_finite() || f.fract() != 0.0 {
        return None;
    }
    if f.abs() < 9.0e15 {
        return Some(normalize_int(&format!("{}", f as i64)));
    }
    let bits = f.abs().to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32 - 1075;
    let mant = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let mut digits: Vec<u8> = mant.to_string().bytes().rev().map(|b| b - b'0').collect();
    for _ in 0..exp.max(0) {
        let mut carry = 0;
        for d in digits.iter_mut() {
            let v = *d * 2 + carry;
            *d = v % 10;
            carry = v / 10;
        }
        if carry > 0 {
            digits.push(carry);
        }
    }
    let s: String = digits.iter().rev().map(|d| (b'0' + d) as char).collect();
    Some(if f < 0.0 { format!("-{s}") } else { s })
}

pub fn py_repr_str(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let hidden = |c: char| {
        let u = c as u32;
        u < 0x20
            || (0x7f..=0xa0).contains(&u)
            || u == 0xad
            || u == 0x061c
            || u == 0x1680
            || u == 0x180e
            || (0x2000..=0x200f).contains(&u)
            || (0x2028..=0x202f).contains(&u)
            || (0x205f..=0x206f).contains(&u)
            || u == 0x3000
            || (0xe000..=0xf8ff).contains(&u)
            || u == 0xfeff
            || (0xfff9..=0xfffb).contains(&u)
    };
    let body: String = s
        .chars()
        .map(|c| match c {
            '\\' => "\\\\".to_string(),
            '\n' => "\\n".to_string(),
            '\r' => "\\r".to_string(),
            '\t' => "\\t".to_string(),
            c if c == q => format!("\\{c}"),
            c if hidden(c) && (c as u32) < 0x100 => format!("\\x{:02x}", c as u32),
            c if hidden(c) => format!("\\u{:04x}", c as u32),
            c => c.to_string(),
        })
        .collect();
    format!("{q}{body}{q}")
}

fn py_repr_json(v: &Json) -> String {
    match v {
        Json::Str(s) => py_repr_str(s),
        _ => py_str(v),
    }
}

pub fn py_str(v: &Json) -> String {
    match v {
        Json::Null => "None".into(),
        Json::Bool(b) => if *b { "True" } else { "False" }.into(),
        Json::Int(s) => s.clone(),
        Json::Float(f) => py_repr(*f),
        Json::Str(s) => s.clone(),
        Json::List(a) => format!("[{}]", a.iter().map(py_repr_json).collect::<Vec<_>>().join(", ")),
        Json::Dict(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr_json(v))).collect::<Vec<_>>().join(", ")),
    }
}

pub fn py_int(v: &Json) -> Option<i64> {
    match v {
        Json::Bool(b) => Some(*b as i64),
        Json::Int(s) => s.parse().ok(),
        Json::Float(f) => exact_int_text(f.trunc()).and_then(|t| t.parse().ok()),
        Json::Str(s) => py_int_str(s).and_then(|t| t.parse().ok()),
        _ => None,
    }
}

pub fn py_float(v: &Json) -> Option<f64> {
    match v {
        Json::Str(s) => py_float_str(s),
        Json::Float(f) => Some(*f),
        _ => v.num(),
    }
}

pub fn to_bool(v: &Json) -> bool {
    match v {
        Json::Bool(b) => *b,
        _ => matches!(py_strip(&py_str(v)).to_lowercase().as_str(), "1" | "true" | "yes" | "on" | "예"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Str,
    Int,
    Float,
    Bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl Val {
    fn to_json(&self) -> Json {
        match self {
            Val::Str(s) => Json::Str(s.clone()),
            Val::Int(i) => Json::int(*i),
            Val::Float(f) => Json::Float(*f),
            Val::Bool(b) => Json::Bool(*b),
        }
    }
}

pub fn convert(kind: Kind, v: &Json) -> Option<Val> {
    match kind {
        Kind::Str => Some(Val::Str(py_str(v))),
        Kind::Int => py_int(v).map(Val::Int),
        Kind::Float => py_float(v).map(Val::Float),
        Kind::Bool => Some(Val::Bool(to_bool(v))),
    }
}

macro_rules! settings_struct {
    ($( $(#[$doc:meta])* $name:ident : $ty:ty = $kind:ident ),* $(,)?) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct Settings {
            $( $(#[$doc])* pub $name: $ty, )*
            pub extra: Vec<(String, Json)>,
        }

        pub const KEYS: &[(&str, Kind)] = &[ $( (stringify!($name), Kind::$kind), )* ];

        impl Settings {
            pub fn get(&self, key: &str) -> Option<Val> {
                match key {
                    $( stringify!($name) => Some(val_of!($kind, self.$name)), )*
                    _ => None,
                }
            }

            pub fn set(&mut self, key: &str, v: Val) -> bool {
                match (key, v) {
                    $( (stringify!($name), set_of!($kind, x)) => { self.$name = x; true } )*
                    _ => false,
                }
            }
        }
    };
}

macro_rules! val_of {
    (Str, $e:expr) => {
        Val::Str($e.clone())
    };
    (Int, $e:expr) => {
        Val::Int($e)
    };
    (Float, $e:expr) => {
        Val::Float($e)
    };
    (Bool, $e:expr) => {
        Val::Bool($e)
    };
}

macro_rules! set_of {
    (Str, $x:ident) => {
        Val::Str($x)
    };
    (Int, $x:ident) => {
        Val::Int($x)
    };
    (Float, $x:ident) => {
        Val::Float($x)
    };
    (Bool, $x:ident) => {
        Val::Bool($x)
    };
}

settings_struct! {
    source: String = Str,
    camera_width: i64 = Int,
    camera_height: i64 = Int,
    model: String = Str,
    models_dir: String = Str,
    mode: String = Str,
    conf: f64 = Float,
    use_reference: bool = Bool,
    tolerance: f64 = Float,
    save_images: bool = Bool,
    records_dir: String = Str,
    folder_interval: f64 = Float,
    port: i64 = Int,
    jpeg_quality: i64 = Int,
    stream_width: i64 = Int,
    remote_control: bool = Bool,
    max_frame_age: f64 = Float,
    pen: String = Str,
    auto_save: bool = Bool,
    save_max_side: i64 = Int,
    save_quality: i64 = Int,
    records_max_gb: f64 = Float,
    conf_auto: bool = Bool,
    conf_spot: f64 = Float,
    auto_face: bool = Bool,
}

pub const TOLERANCE_AUTO_KEY: &str = "tolerance_auto";

pub const LINE_READER_KEY: &str = "line_reader";

pub const RECOGNIZE_KEY: &str = "recognize";

pub const FACE_MATCHER_KEY: &str = "face_matcher";

pub const FACE_PHOTOS_KEY: &str = "face_photos";

pub const TUNING_SCREEN_KEY: &str = "tuning_screen";

pub const SETUP_CHECK_KEY: &str = "setup_check";

pub const SIZE_GUIDE_KEY: &str = "size_guide";

pub const SETUP_FLOW_KEY: &str = "setup_flow";

pub const REGISTER_SCREEN_KEY: &str = "register_screen";

pub const HISTORY_KEYS: [&str; 14] = ["time", "found", "expected", "missing", "read", "unread", "max_angle", "ms", "source", "score", "product", "id", "face", "unit"];

pub const NAMES: [(&str, &str); 4] = [("conf", "신뢰도 하한"), ("conf_spot", "나사 자리 안 신뢰도 하한"), ("tolerance", "나사 자리 허용 거리"), ("records_max_gb", "저장 한도(GB)")];

pub const CI_TYPES: [(&str, &str); 4] = [("png", "image/png"), ("jpg", "image/jpeg"), ("svg", "image/svg+xml"), ("webp", "image/webp")];

pub const RULES: [(&str, f64, f64); 4] = [("conf", 0.01, 0.95), ("conf_spot", 0.01, 0.95), ("tolerance", 0.1, 3.0), ("records_max_gb", 0.0, 2000.0)];

pub const BOOL_KEYS: [&str; 4] = ["use_reference", "save_images", "auto_save", "conf_auto"];

pub const RECORDS_MAX_GB: (f64, f64) = (0.0, 2000.0);

fn name_of(key: &str) -> &str {
    NAMES.iter().find(|(k, _)| *k == key).map_or(key, |(_, n)| n)
}

impl Settings {
    pub fn defaults(here: &Path) -> Settings {
        let parent = here.parent().unwrap_or(here);
        Settings {
            source: "auto".into(),
            camera_width: 1920,
            camera_height: 1080,
            model: String::new(),
            models_dir: parent.to_string_lossy().into_owned(),
            mode: "capture".into(),
            conf: 0.15,
            use_reference: true,
            tolerance: 0.6,
            save_images: true,
            records_dir: here.join("records").to_string_lossy().into_owned(),
            folder_interval: 3.0,
            port: 8080,
            jpeg_quality: 80,
            stream_width: 1280,
            remote_control: false,
            max_frame_age: 2.0,
            pen: "흰색".into(),
            auto_save: true,
            save_max_side: 1920,
            save_quality: 88,
            records_max_gb: 3.0,
            conf_auto: false,
            conf_spot: 0.03,
            auto_face: true,
            extra: vec![],
        }
    }

    pub fn to_json(&self) -> Json {
        let known = KEYS.iter().filter_map(|(k, _)| self.get(k).map(|v| (k.to_string(), v.to_json())));
        Json::Dict(known.chain(self.extra.iter().cloned()).collect())
    }

    pub fn to_text(&self) -> String {
        dumps(&self.to_json(), 1) + "\n"
    }

    pub fn inspect(&self) -> crate::inspect::Settings {
        crate::inspect::Settings { conf: self.conf, use_reference: self.use_reference, tolerance: self.tolerance, pen: self.pen.clone() }
    }

    pub fn tolerance_auto(&self) -> bool {
        self.extra_get(TOLERANCE_AUTO_KEY) != Some(&Json::Bool(false))
    }

    pub fn line_reader(&self) -> crate::penline::Reader {
        crate::penline::Reader::from_setting(match self.extra_get(LINE_READER_KEY) {
            Some(Json::Str(s)) => Some(s.as_str()),
            _ => None,
        })
    }

    pub fn recognize(&self) -> crate::recognize::Recognize {
        crate::recognize::Recognize::from_setting(match self.extra_get(RECOGNIZE_KEY) {
            Some(Json::Str(s)) => Some(s.as_str()),
            _ => None,
        })
    }

    pub fn with_recognize(&self, r: crate::recognize::Recognize) -> Settings {
        if r.lines() {
            Settings { extra: self.extra.iter().filter(|(k, _)| k != RECOGNIZE_KEY).cloned().collect(), ..self.clone() }
        } else {
            self.with_extra(RECOGNIZE_KEY, Json::Str(crate::recognize::SCREW.into()))
        }
    }

    pub fn face_matcher(&self) -> crate::face_match::Matcher {
        crate::face_match::Matcher::from_setting(match self.extra_get(FACE_MATCHER_KEY) {
            Some(Json::Str(s)) => Some(s.as_str()),
            _ => None,
        })
    }

    pub fn face_photos(&self) -> crate::face_match::turned::FacePhotos {
        crate::face_match::turned::FacePhotos::from_setting(match self.extra_get(FACE_PHOTOS_KEY) {
            Some(Json::Str(s)) => Some(s.as_str()),
            _ => None,
        })
    }

    pub fn tuning_screen_old(&self) -> bool {
        matches!(self.extra_get(TUNING_SCREEN_KEY), Some(Json::Str(s)) if s == "old")
    }

    pub fn setup_check(&self) -> Option<&str> {
        match self.extra_get(SETUP_CHECK_KEY) {
            Some(Json::Str(s)) if s == "on" || s == "reference" => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn size_guide(&self) -> Option<&Json> {
        self.extra_get(SIZE_GUIDE_KEY)
    }

    pub fn setup_flow(&self) -> Option<&Json> {
        self.extra_get(SETUP_FLOW_KEY)
    }

    pub fn register_screen_easy(&self) -> bool {
        matches!(self.extra_get(REGISTER_SCREEN_KEY), Some(Json::Str(s)) if s == "easy")
    }

    pub fn inspect_params(&self, p: &crate::inspect::Params) -> crate::inspect::Params {
        if self.tolerance_auto() { p.clone() } else { crate::inspect::Params { face_near: 0.0, ..p.clone() } }
    }

    pub fn camera(&self) -> CameraSettings {
        CameraSettings { source: self.source.clone(), camera_width: self.camera_width, camera_height: self.camera_height, folder_interval: self.folder_interval }
    }

    pub fn extra_get(&self, key: &str) -> Option<&Json> {
        self.extra.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn with_extra(&self, key: &str, v: Json) -> Settings {
        let mut s = self.clone();
        if KEYS.iter().any(|(k, _)| *k == key) {
            return s;
        }
        match s.extra.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = v,
            None => s.extra.push((key.to_string(), v)),
        }
        s
    }

    pub fn with(&self, changes: &[(String, Val)]) -> Settings {
        changes.iter().fold(self.clone(), |mut s, (k, v)| {
            s.set(k, v.clone());
            s
        })
    }
}

pub fn bad_key_warning(key: &str) -> String {
    format!("설정 '{key}' 값이 잘못돼 기본값을 씁니다. ")
}

#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    BadJson(JsonError),
    Fatal(String),
}

pub fn load_text(text: &str, defaults: &Settings) -> Result<(Settings, String), LoadError> {
    let doc = parse_json(text).map_err(|e| match e {
        ParseError::Decode(j) => LoadError::BadJson(j),
        ParseError::TooDeep => LoadError::Fatal("설정 파일이 너무 깊게 겹쳐 있습니다".into()),
    })?;
    let Json::Dict(items) = doc else {
        return Err(LoadError::Fatal("설정 파일이 { } 객체가 아닙니다".into()));
    };
    let (mut s, mut warning) = items.into_iter().fold((defaults.clone(), String::new()), |(mut s, mut w), (k, v)| {
        match KEYS.iter().find(|(name, _)| *name == k) {
            Some(&(name, kind)) => match convert(kind, &v) {
                Some(val) => {
                    s.set(name, val);
                }
                None => w += &bad_key_warning(&k),
            },
            None => s.extra.push((k, v)),
        }
        (s, w)
    });
    let (lo, hi) = RECORDS_MAX_GB;
    if !(lo <= s.records_max_gb && s.records_max_gb <= hi) {
        s.records_max_gb = defaults.records_max_gb;
        warning += &format!("설정 'records_max_gb' 값이 잘못돼 기본값({} GB)을 씁니다. ", py_format_g(defaults.records_max_gb));
    }
    Ok((s, warning))
}

pub fn bad_json_warning(e: &JsonError, bad_name: &str) -> String {
    format!("설정 파일 형식 오류({}번째 줄). 기본값으로 시작하고 원래 파일은 {bad_name}로 옮겼습니다. ", e.lineno)
}

pub fn bad_file_name(file_name: &str, stamp: &str) -> String {
    format!("{file_name}.bad-{stamp}")
}

pub const BAD_REQUEST: &str = "잘못된 요청입니다";

pub fn validate_update(data: &Json) -> Result<Vec<(String, Val)>, String> {
    let wrap = |e: String| format!("설정 값이 잘못됐습니다: {e}");
    let Json::Dict(items) = data else { return Err(BAD_REQUEST.into()) };
    items.iter().try_fold(Vec::new(), |mut new, (k, v)| {
        if let Some(&(key, lo, hi)) = RULES.iter().find(|(r, _, _)| r == k) {
            let name = name_of(key);
            let f = py_float(v).ok_or_else(|| wrap(format!("{name}에 숫자를 넣으세요")))?;
            if !(lo <= f && f <= hi) {
                return Err(wrap(format!("{name}: {}~{} 사이 값을 넣으세요", py_format_g(lo), py_format_g(hi))));
            }
            new.push((k.clone(), Val::Float(f)));
        } else if BOOL_KEYS.contains(&k.as_str()) {
            new.push((k.clone(), Val::Bool(to_bool(v))));
        } else if k == "pen" {
            let p = py_str(v);
            if !PEN_NAMES.contains(&p.as_str()) {
                return Err(wrap(format!("펜 색은 {} 가운데 하나여야 합니다", PEN_NAMES.join(", "))));
            }
            new.push((k.clone(), Val::Str(p)));
        } else if k == "model" {
            new.push((k.clone(), Val::Str(py_str(v))));
        }
        Ok(new)
    })
}

pub fn validate_mode(data: &Json) -> Result<String, String> {
    if !matches!(data, Json::Dict(_)) {
        return Err(BAD_REQUEST.into());
    }
    match data.get("mode") {
        Some(Json::Str(m)) if m == "live" || m == "capture" => Ok(m.clone()),
        _ => Err("모드는 실시간(live) 또는 사진 찍기(capture)입니다".into()),
    }
}

pub fn history_row(item: &Json) -> Json {
    Json::Dict(HISTORY_KEYS.iter().map(|k| (k.to_string(), item.get(k).cloned().unwrap_or(Json::Null))).collect())
}

pub fn json_name(name: &str) -> Option<String> {
    let (dir, file) = match name.rfind('/') {
        Some(p) => (&name[..=p], &name[p + 1..]),
        None => ("", name),
    };
    if file.is_empty() || file == "." {
        return None;
    }
    let stem = match file.rfind('.') {
        Some(p) if p > 0 && p + 1 < file.len() => &file[..p],
        _ => file,
    };
    Some(format!("{dir}{stem}.json"))
}

pub fn tier_of(name: &str, json_text: Option<&str>) -> String {
    if name.ends_with(".onnx") {
        return "CPU".into();
    }
    match json_text.map(|t| parse_json(&py_newlines(t))) {
        Some(Ok(doc @ Json::Dict(_))) => doc.get("tier").map_or_else(String::new, py_str),
        _ => String::new(),
    }
}

pub fn order_models(names: &[String], tier: impl Fn(&str) -> String) -> Vec<String> {
    let rank = |t: &str| match t {
        "기본" => 0,
        "" => 1,
        _ => 2,
    };
    let mut rknn: Vec<(u8, &String)> = names.iter().filter(|n| n.ends_with(".rknn")).map(|n| (rank(&tier(n)), n)).collect();
    rknn.sort();
    let mut onnx: Vec<&String> = names.iter().filter(|n| n.ends_with(".onnx")).collect();
    onnx.sort();
    rknn.into_iter().map(|(_, n)| n.clone()).chain(onnx.into_iter().cloned()).collect()
}

pub fn model_path(s: &Settings, models: &[String], name: Option<&str>) -> Option<PathBuf> {
    let name = name.map(str::to_string).unwrap_or_else(|| if s.model.is_empty() { models.first().cloned().unwrap_or_default() } else { s.model.clone() });
    (!name.is_empty()).then(|| Path::new(&s.models_dir).join(name))
}

pub fn ci_candidates(settings_path: &Path) -> Vec<PathBuf> {
    CI_TYPES.iter().map(|(ext, _)| settings_path.with_file_name(format!("ci.{ext}"))).collect()
}

pub fn ci_url(mtime: Option<f64>) -> String {
    match mtime {
        Some(t) if t.is_finite() => format!("/ci?v={}", exact_int_text(t.trunc()).unwrap_or_default()),
        _ => String::new(),
    }
}

#[derive(Clone, Debug)]
pub struct SettingsFile {
    pub path: PathBuf,
    pub data: Settings,
    pub warning: String,
}

pub fn local_stamp() -> String {
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return "00000000_000000".into();
    }
    format!("{:04}{:02}{:02}_{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    std::fs::write(&tmp, text.as_bytes())?;
    std::fs::rename(&tmp, path)
}

impl SettingsFile {
    pub fn open(path: &Path, here: &Path) -> Result<SettingsFile, String> {
        Self::open_with(path, here, local_stamp)
    }

    pub fn open_with(path: &Path, here: &Path, stamp: impl FnOnce() -> String) -> Result<SettingsFile, String> {
        let defaults = Settings::defaults(here);
        let fresh = |warning: String| SettingsFile { path: path.to_path_buf(), data: defaults.clone(), warning };
        if !path.exists() {
            let f = fresh(String::new());
            f.save().map_err(|e| format!("설정 파일을 만들 수 없습니다({}): {e}", path.display()))?;
            return Ok(f);
        }
        let bytes = std::fs::read(path).map_err(|e| format!("설정 파일을 읽을 수 없습니다({}): {e}", path.display()))?;
        let text = String::from_utf8(bytes).map_err(|_| format!("설정 파일이 UTF-8 글이 아닙니다: {}", path.display()))?;
        match load_text(&py_newlines(&text), &defaults) {
            Ok((data, warning)) => Ok(SettingsFile { path: path.to_path_buf(), data, warning }),
            Err(LoadError::BadJson(e)) => {
                let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let bad = path.with_file_name(bad_file_name(&file_name, &stamp()));
                std::fs::rename(path, &bad).map_err(|e| format!("형식이 틀린 설정 파일을 옮길 수 없습니다({}): {e}", path.display()))?;
                let bad_name = bad.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let f = fresh(bad_json_warning(&e, &bad_name));
                f.save().map_err(|e| format!("설정 파일을 쓸 수 없습니다({}): {e}", path.display()))?;
                Ok(f)
            }
            Err(LoadError::Fatal(why)) => Err(format!("{why}: {}", path.display())),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        write_atomic(&self.path, &self.data.to_text())
    }

    fn model_names(&self) -> Vec<String> {
        std::fs::read_dir(&self.data.models_dir)
            .map(|rd| rd.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
            .unwrap_or_default()
    }

    pub fn tier(&self, name: &str) -> String {
        let text = json_name(name).and_then(|j| std::fs::read_to_string(Path::new(&self.data.models_dir).join(j)).ok());
        tier_of(name, text.as_deref())
    }

    pub fn models(&self) -> Vec<String> {
        order_models(&self.model_names(), |n| self.tier(n))
    }

    pub fn model_path(&self, name: Option<&str>) -> Option<PathBuf> {
        model_path(&self.data, &self.models(), name)
    }

    pub fn ci_file(&self) -> Option<PathBuf> {
        ci_candidates(&self.path).into_iter().find(|f| f.is_file())
    }

    pub fn ci_url(&self) -> String {
        let mtime = self.ci_file().and_then(|f| f.metadata().ok()).and_then(|m| m.modified().ok()).map(|t| match t.duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_secs_f64(),
            Err(e) => -e.duration().as_secs_f64(),
        });
        ci_url(mtime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> PathBuf {
        PathBuf::from("/opt/screw-rs")
    }

    fn d() -> Settings {
        Settings::defaults(&here())
    }

    fn j(text: &str) -> Json {
        parse_json(text).unwrap()
    }

    fn err(text: &str) -> JsonError {
        match parse_json(text) {
            Err(ParseError::Decode(e)) => e,
            other => panic!("{text:?}: {other:?}"),
        }
    }

    #[test]
    fn defaults_follow_python_here_layout() {
        let s = d();
        assert_eq!(s.models_dir, "/opt");
        assert_eq!(s.records_dir, "/opt/screw-rs/records");
        assert_eq!(KEYS.len(), 25);
        assert_eq!(KEYS[0], ("source", Kind::Str));
        assert_eq!(KEYS[24], ("auto_face", Kind::Bool));
        let root = Settings::defaults(Path::new("/"));
        assert_eq!((root.models_dir.as_str(), root.records_dir.as_str()), ("/", "/records"));
    }

    #[test]
    fn get_set_by_name_checks_kind() {
        let mut s = d();
        assert!(s.set("conf", Val::Float(0.3)));
        assert_eq!(s.get("conf"), Some(Val::Float(0.3)));
        assert!(!s.set("conf", Val::Int(1)), "종류가 다르면 바꾸지 않는다");
        assert!(!s.set("nope", Val::Int(1)));
        assert_eq!(s.get("nope"), None);
        assert_eq!(s.get("pen"), Some(Val::Str("흰색".into())));
    }

    #[test]
    fn to_text_matches_python_layout() {
        let t = d().to_text();
        assert!(t.starts_with("{\n \"source\": \"auto\",\n \"camera_width\": 1920,"));
        assert!(t.contains("\n \"conf\": 0.15,\n"));
        assert!(t.contains("\n \"folder_interval\": 3.0,\n"));
        assert!(t.contains("\n \"pen\": \"흰색\",\n"));
        assert!(t.ends_with("\n \"auto_face\": true\n}\n"));
    }

    #[test]
    fn dumps_nested_and_empty_like_python() {
        let v = j(r#"{"a": [1, {"b": []}, {}], "c": "x\"y\\\n\u0001\u007f"}"#);
        assert_eq!(dumps(&v, 1), "{\n \"a\": [\n  1,\n  {\n   \"b\": []\n  },\n  {}\n ],\n \"c\": \"x\\\"y\\\\\\n\\u0001\u{7f}\"\n}");
        assert_eq!(dumps(&Json::List(vec![]), 1), "[]");
    }

    #[test]
    fn dump_float_uses_python_repr_and_js_literals() {
        assert_eq!(dump_float(0.15), "0.15");
        assert_eq!(dump_float(3.0), "3.0");
        assert_eq!(dump_float(1e16), "1e+16");
        assert_eq!(dump_float(1e-5), "1e-05");
        assert_eq!(dump_float(f64::NAN), "NaN");
        assert_eq!(dump_float(f64::INFINITY), "Infinity");
        assert_eq!(dump_float(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(dump_float(-0.0), "-0.0");
    }

    #[test]
    fn parse_reads_python_extras() {
        assert!(matches!(j("NaN"), Json::Float(f) if f.is_nan()));
        assert_eq!(j("[Infinity, -Infinity]"), Json::List(vec![Json::Float(f64::INFINITY), Json::Float(f64::NEG_INFINITY)]));
        assert_eq!(j("-0"), Json::Int("0".into()));
        assert_eq!(j("123456789012345678901234567890"), Json::Int("123456789012345678901234567890".into()));
        assert_eq!(j("1E2"), Json::Float(100.0));
        assert_eq!(j("1e400"), Json::Float(f64::INFINITY));
        assert_eq!(j(r#""😀é""#), Json::Str("😀é".into()));
        assert_eq!(j(r#""\ud800""#), Json::Str("\u{fffd}".into()));
    }

    #[test]
    fn parse_duplicate_key_keeps_first_place_last_value() {
        assert_eq!(j(r#"{"a": 1, "b": 2, "a": 3}"#), Json::Dict(vec![("a".into(), Json::int(3)), ("b".into(), Json::int(2))]));
    }

    #[test]
    fn parse_errors_point_where_python_does() {
        let e = err("{\n \"a\": 1,\n}");
        assert_eq!((e.msg.as_str(), e.lineno, e.colno, e.pos), ("Expecting property name enclosed in double quotes", 3, 1, 11));
        assert_eq!(err("").msg, "Expecting value");
        assert_eq!(err("[1,]").pos, 3);
        assert_eq!(err("1 2").msg, "Extra data");
        assert_eq!(err("01").pos, 1);
        assert_eq!(err("\u{feff}{}").msg, "Unexpected UTF-8 BOM (decode using utf-8-sig)");
        assert_eq!(err("\"ab").msg, "Unterminated string starting at");
        assert_eq!(err("\"a\nb\"").pos, 2);
        assert_eq!(err(r#""\x""#).pos, 1);
        assert_eq!(err(r#""\ud800\uzzzz""#).pos, 8, "둘째 \\u 의 자리");
        assert_eq!(err("[1 2]").msg, "Expecting ',' delimiter");
        assert_eq!(err("{\"a\" 1}").msg, "Expecting ':' delimiter");
        assert_eq!(err("-").pos, 0);
        assert_eq!(err("nul").msg, "Expecting value");
    }

    #[test]
    fn parse_refuses_deep_nesting_without_overflow() {
        let deep = "[".repeat(MAX_DEPTH + 1) + &"]".repeat(MAX_DEPTH + 1);
        assert_eq!(parse_json(&deep), Err(ParseError::TooDeep));
        let ok = "[".repeat(MAX_DEPTH) + &"]".repeat(MAX_DEPTH);
        assert!(parse_json(&ok).is_ok());
        let mixed = |n: usize| "{\"a\": [".repeat(n / 2) + "1" + &"]}".repeat(n / 2);
        assert!(parse_json(&mixed(MAX_DEPTH)).is_ok());
        assert_eq!(parse_json(&mixed(MAX_DEPTH + 2)), Err(ParseError::TooDeep));
    }

    #[test]
    fn parse_depth_fits_small_thread_stack() {
        let deep = "{\"x\": ".repeat(MAX_DEPTH) + "1" + &"}".repeat(MAX_DEPTH);
        let ok = std::thread::Builder::new().stack_size(1 << 20).spawn(move || parse_json(&deep).is_ok()).unwrap().join().unwrap();
        assert!(ok);
    }

    #[test]
    fn py_conversions_follow_python() {
        assert_eq!(py_int(&j("true")), Some(1));
        assert_eq!(py_int(&j("3.9")), Some(3));
        assert_eq!(py_int(&j("-3.9")), Some(-3));
        assert_eq!(py_int(&j("\" 1_280 \"")), Some(1280));
        assert_eq!(py_int(&j("\"12.0\"")), None);
        assert_eq!(py_int(&j("\"1__0\"")), None);
        assert_eq!(py_int(&j("NaN")), None);
        assert_eq!(py_int(&j("Infinity")), None);
        assert_eq!(py_int(&j("null")), None);
        assert_eq!(py_int(&j("99999999999999999999")), None, "i64 를 넘음");
        assert_eq!(py_float(&Json::Str("\u{b}2.5\u{85}".into())), Some(2.5));
        assert_eq!(py_float(&Json::Str("\u{1c}2.5".into())), None, "float() 은 \\x1c 를 지우지 않는다 (str.strip 은 지운다)");
        assert_eq!(py_int(&Json::Str("3\u{1f}".into())), None);
        assert!(to_bool(&Json::Str("\u{1c}1\u{1f}".into())), "to_bool 은 str.strip 이라 \\x1c 도 지운다");
        assert_eq!(py_float(&j("\"-inf\"")), Some(f64::NEG_INFINITY));
        assert!(py_float(&j("\"nan\"")).is_some_and(f64::is_nan));
        assert_eq!(py_float(&j("\"1_0.5\"")), Some(10.5));
        assert_eq!(py_float(&j("\"1 0\"")), None);
        assert_eq!(py_float(&j("[1]")), None);
        let huge = format!("1{}", "0".repeat(400));
        assert_eq!(py_float(&Json::Int(huge)), None, "파이썬 OverflowError");
    }

    #[test]
    fn py_str_matches_python() {
        assert_eq!(py_str(&j("null")), "None");
        assert_eq!(py_str(&j("1.0")), "1.0");
        assert_eq!(py_str(&j("1e16")), "1e+16");
        assert_eq!(py_str(&j(r#"[1, "a'b", "x", null, true, {"k": 2.5}]"#)), r#"[1, "a'b", 'x', None, True, {'k': 2.5}]"#);
        assert_eq!(py_repr_str("a\u{ad}\n"), "'a\\xad\\n'");
        assert_eq!(py_repr_str("\u{200b}"), "'\\u200b'");
    }

    #[test]
    fn to_bool_matches_python() {
        for (t, want) in [("true", true), ("1", true), ("1.0", false), ("\" Yes \"", true), ("\"예\"", true), ("\"ON\"", true), ("0", false), ("null", false), ("\"false\"", false), ("[1]", false)] {
            assert_eq!(to_bool(&j(t)), want, "{t}");
        }
    }

    #[test]
    fn exact_int_text_expands_big_floats() {
        assert_eq!(exact_int_text(1e20).unwrap(), "100000000000000000000");
        assert_eq!(exact_int_text(-2f64.powi(70)).unwrap(), "-1180591620717411303424");
        assert_eq!(exact_int_text(12.0).unwrap(), "12");
        assert_eq!(exact_int_text(-0.0).unwrap(), "0");
        assert_eq!(exact_int_text(1.5), None);
        assert_eq!(exact_int_text(f64::NAN), None);
    }

    #[test]
    fn load_text_converts_types_and_keeps_unknown() {
        let (s, w) = load_text(r#"{"zz": {"a": [1]}, "conf": "0.3", "port": 80.9, "save_images": "no", "pen": 5, "camera_width": "abc"}"#, &d()).unwrap();
        assert_eq!(s.conf, 0.3);
        assert_eq!(s.port, 80);
        assert!(!s.save_images);
        assert_eq!(s.pen, "5");
        assert_eq!(s.camera_width, 1920);
        assert_eq!(w, "설정 'camera_width' 값이 잘못돼 기본값을 씁니다. ");
        assert_eq!(s.extra, vec![("zz".to_string(), j(r#"{"a": [1]}"#))]);
        assert!(s.to_text().ends_with("\n \"auto_face\": true,\n \"zz\": {\n  \"a\": [\n   1\n  ]\n }\n}\n"));
    }

    #[test]
    fn load_text_resets_bad_records_limit() {
        for bad in ["-1", "2000.5", "NaN", "Infinity"] {
            let (s, w) = load_text(&format!("{{\"records_max_gb\": {bad}}}"), &d()).unwrap();
            assert_eq!(s.records_max_gb, 3.0, "{bad}");
            assert_eq!(w, "설정 'records_max_gb' 값이 잘못돼 기본값(3 GB)을 씁니다. ");
        }
        let (s, w) = load_text("{\"records_max_gb\": 2000}", &d()).unwrap();
        assert_eq!((s.records_max_gb, w.as_str()), (2000.0, ""), "끝 값은 받는다");
    }

    #[test]
    fn load_text_errors() {
        assert!(matches!(load_text("{\n\"a\": 1,\n}", &d()), Err(LoadError::BadJson(JsonError { lineno: 3, .. }))));
        assert!(matches!(load_text("[1]", &d()), Err(LoadError::Fatal(_))));
        let e = JsonError { msg: String::new(), pos: 0, lineno: 4, colno: 1 };
        assert_eq!(bad_json_warning(&e, "settings.json.bad-20241006_101500"), "설정 파일 형식 오류(4번째 줄). 기본값으로 시작하고 원래 파일은 settings.json.bad-20241006_101500로 옮겼습니다. ");
    }

    #[test]
    fn validate_update_like_api_settings() {
        let ok = validate_update(&j(r#"{"conf": "0.2", "use_reference": "no", "pen": "노랑", "model": "", "other": 1}"#)).unwrap();
        assert_eq!(ok, vec![("conf".into(), Val::Float(0.2)), ("use_reference".into(), Val::Bool(false)), ("pen".into(), Val::Str("노랑".into())), ("model".into(), Val::Str(String::new()))]);
        assert_eq!(validate_update(&j(r#"{"conf": 0.96}"#)).unwrap_err(), "설정 값이 잘못됐습니다: 신뢰도 하한: 0.01~0.95 사이 값을 넣으세요");
        assert_eq!(validate_update(&j(r#"{"records_max_gb": -1}"#)).unwrap_err(), "설정 값이 잘못됐습니다: 저장 한도(GB): 0~2000 사이 값을 넣으세요");
        assert_eq!(validate_update(&j(r#"{"tolerance": null}"#)).unwrap_err(), "설정 값이 잘못됐습니다: 나사 자리 허용 거리에 숫자를 넣으세요");
        assert_eq!(validate_update(&j(r#"{"conf_spot": NaN}"#)).unwrap_err(), "설정 값이 잘못됐습니다: 나사 자리 안 신뢰도 하한: 0.01~0.95 사이 값을 넣으세요");
        assert!(validate_update(&j(r#"{"pen": "검정"}"#)).unwrap_err().contains("흰색, 노랑, 초록, 분홍, 파랑, 주황, 빨강"));
        assert_eq!(validate_update(&j("[1]")), Err(BAD_REQUEST.into()));
        assert_eq!(validate_update(&j("null")), Err(BAD_REQUEST.into()));
        let s = d().with(&ok);
        assert_eq!((s.conf, s.use_reference, s.pen.as_str()), (0.2, false, "노랑"));
    }

    #[test]
    fn validate_mode_only_live_or_capture() {
        assert_eq!(validate_mode(&j(r#"{"mode": "live"}"#)), Ok("live".into()));
        assert!(validate_mode(&j(r#"{"mode": "Live"}"#)).is_err());
        assert_eq!(validate_mode(&j("[]")), Err(BAD_REQUEST.into()));
        assert_eq!(validate_mode(&j("\"live\"")), Err(BAD_REQUEST.into()));
    }

    #[test]
    fn history_row_fills_missing_with_null() {
        let r = history_row(&j(r#"{"time": "10:00:00", "found": 3, "extra": 1}"#));
        let Json::Dict(kv) = &r else { panic!() };
        assert_eq!(kv.len(), 14);
        assert_eq!(r.get("found"), Some(&Json::int(3)));
        assert_eq!(r.get("unit"), Some(&Json::Null));
        assert_eq!(r.get("extra"), None);
    }

    #[test]
    fn json_name_like_with_suffix() {
        assert_eq!(json_name("a.rknn").as_deref(), Some("a.json"));
        assert_eq!(json_name("a.b.rknn").as_deref(), Some("a.b.json"));
        assert_eq!(json_name("a").as_deref(), Some("a.json"));
        assert_eq!(json_name(".rknn").as_deref(), Some(".rknn.json"));
        assert_eq!(json_name("sub/m.rknn").as_deref(), Some("sub/m.json"));
        assert_eq!(json_name(""), None);
    }

    #[test]
    fn tier_and_model_order() {
        assert_eq!(tier_of("x.onnx", None), "CPU");
        assert_eq!(tier_of("x.rknn", Some(r#"{"tier": "기본"}"#)), "기본");
        assert_eq!(tier_of("x.rknn", Some(r#"{"tier": null}"#)), "None");
        assert_eq!(tier_of("x.rknn", Some("[1]")), "");
        assert_eq!(tier_of("x.rknn", Some("{bad")), "");
        assert_eq!(tier_of("x.rknn", None), "");
        let names: Vec<String> = ["c.rknn", "b.onnx", "a.rknn", "z.rknn", "a.onnx", "x.txt"].iter().map(|s| s.to_string()).collect();
        let tier = |n: &str| match n {
            "z.rknn" => "기본".to_string(),
            "c.rknn" => "비교".to_string(),
            _ => String::new(),
        };
        assert_eq!(order_models(&names, tier), vec!["z.rknn", "a.rknn", "c.rknn", "a.onnx", "b.onnx"]);
    }

    #[test]
    fn model_path_picks_given_then_setting_then_first() {
        let mut s = d();
        s.models_dir = "/m".into();
        let models = vec!["first.rknn".to_string()];
        assert_eq!(model_path(&s, &models, None), Some(PathBuf::from("/m/first.rknn")));
        assert_eq!(model_path(&s, &[], None), None);
        s.model = "set.rknn".into();
        assert_eq!(model_path(&s, &models, None), Some(PathBuf::from("/m/set.rknn")));
        assert_eq!(model_path(&s, &models, Some("given.onnx")), Some(PathBuf::from("/m/given.onnx")));
        assert_eq!(model_path(&s, &models, Some("")), None);
    }

    #[test]
    fn ci_names_and_url() {
        let c = ci_candidates(Path::new("/a/settings.json"));
        assert_eq!(c[0], PathBuf::from("/a/ci.png"));
        assert_eq!(c[3], PathBuf::from("/a/ci.webp"));
        assert_eq!(ci_url(Some(1700000000.9)), "/ci?v=1700000000");
        assert_eq!(ci_url(Some(-1.5)), "/ci?v=-1");
        assert_eq!(ci_url(None), "");
    }

    #[test]
    fn py_newlines_like_text_mode() {
        assert_eq!(py_newlines("a\r\nb\rc\n"), "a\nb\nc\n");
    }

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 33
    }

    #[test]
    fn parse_never_panics_and_dumps_round_trips() {
        let alphabet: Vec<char> = "{}[]\",:.-+eE0123456789 \n\tabnultrfsINaify\\u\u{1}\u{feff}가".chars().collect();
        let mut seed = 7u64;
        let mut parsed = 0;
        for _ in 0..20000 {
            let n = (lcg(&mut seed) % 24) as usize;
            let t: String = (0..n).map(|_| alphabet[(lcg(&mut seed) % alphabet.len() as u64) as usize]).collect();
            match parse_json(&t) {
                Ok(v) => {
                    parsed += 1;
                    let once = dumps(&v, 1);
                    assert_eq!(dumps(&parse_json(&once).unwrap(), 1), once, "{t:?}");
                    let _ = (py_str(&v), py_int(&v), py_float(&v), to_bool(&v));
                }
                Err(ParseError::Decode(e)) => assert!(e.pos <= t.chars().count() && e.lineno >= 1, "{t:?} {e:?}"),
                Err(ParseError::TooDeep) => panic!("{t:?}"),
            }
        }
        assert!(parsed > 100, "읽힌 글도 꽤 있어야 시험이 된다: {parsed}");
    }

    #[test]
    fn inspect_and_camera_views() {
        let mut s = d();
        s.pen = "노랑".into();
        assert_eq!(s.inspect().pen, "노랑");
        assert_eq!(s.camera().camera_width, 1920);
    }

    #[test]
    fn line_reader_defaults_to_new_and_old_survives_a_rewrite() {
        use crate::penline::Reader;
        let here = Path::new("/x/app");
        let s = Settings::defaults(here);
        assert_eq!(s.line_reader(), Reader::New);
        assert!(!s.to_text().contains("line_reader"), "칸이 없으면 파일에 적지 않는다 (파이썬과 같은 바이트)");
        let old = s.with_extra(LINE_READER_KEY, Json::Str("old".into()));
        assert_eq!(old.line_reader(), Reader::Old);
        let text = old.to_text();
        assert!(text.ends_with(",\n \"line_reader\": \"old\"\n}\n"), "{text}");
        let (back, _) = load_text(&text, &Settings::defaults(here)).expect("읽기");
        assert_eq!((back.line_reader(), back.extra_get(LINE_READER_KEY)), (Reader::Old, Some(&Json::Str("old".into()))));
        for v in [Json::Str("new".into()), Json::Str("OLD".into()), Json::Bool(false), Json::Null] {
            assert_eq!(s.with_extra(LINE_READER_KEY, v).line_reader(), Reader::New);
        }
    }

    #[test]
    fn face_matcher_defaults_to_new_and_old_survives_a_rewrite() {
        use crate::face_match::Matcher;
        let here = Path::new("/x/app");
        let s = Settings::defaults(here);
        assert_eq!(s.face_matcher(), Matcher::New);
        assert!(!s.to_text().contains("face_matcher"));
        let old = s.with_extra(FACE_MATCHER_KEY, Json::Str("old".into()));
        assert_eq!(old.face_matcher(), Matcher::Old);
        let (back, _) = load_text(&old.to_text(), &Settings::defaults(here)).expect("읽기");
        assert_eq!(back.face_matcher(), Matcher::Old);
        for v in [Json::Str("new".into()), Json::Str("OLD".into()), Json::Bool(false), Json::Null] {
            assert_eq!(s.with_extra(FACE_MATCHER_KEY, v).face_matcher(), Matcher::New);
        }
    }

    #[test]
    fn face_photos_defaults_to_turned_and_one_survives_a_rewrite() {
        use crate::face_match::turned::FacePhotos;
        let here = Path::new("/x/app");
        let s = Settings::defaults(here);
        assert_eq!(s.face_photos(), FacePhotos::Turned);
        assert!(!s.to_text().contains("face_photos"), "칸이 없으면 파일에 적지 않는다 (파이썬과 같은 바이트)");
        let one = s.with_extra(FACE_PHOTOS_KEY, Json::Str("one".into()));
        assert_eq!(one.face_photos(), FacePhotos::One);
        let (back, _) = load_text(&one.to_text(), &Settings::defaults(here)).expect("읽기");
        assert_eq!(back.face_photos(), FacePhotos::One);
        assert_eq!(back.face_matcher(), crate::face_match::Matcher::New, "면 고르기 방법과는 따로");
        for v in [Json::Str("turned".into()), Json::Str("ONE".into()), Json::Bool(false), Json::Null] {
            assert_eq!(s.with_extra(FACE_PHOTOS_KEY, v).face_photos(), FacePhotos::Turned);
        }
    }

    #[test]
    fn tuning_screen_defaults_to_the_one_screen_and_old_survives_a_rewrite() {
        let here = Path::new("/x/app");
        let s = Settings::defaults(here);
        assert!(!s.tuning_screen_old());
        assert!(!s.to_text().contains("tuning_screen"), "칸이 없으면 파일에 적지 않는다 (파이썬과 같은 바이트)");
        let old = s.with_extra(TUNING_SCREEN_KEY, Json::Str("old".into()));
        assert!(old.tuning_screen_old());
        let text = old.to_text();
        assert!(text.ends_with(",\n \"tuning_screen\": \"old\"\n}\n"), "{text}");
        let (back, _) = load_text(&text, &Settings::defaults(here)).expect("읽기");
        assert!(back.tuning_screen_old());
        for v in [Json::Str("new".into()), Json::Str("OLD".into()), Json::Bool(true), Json::Null] {
            assert!(!s.with_extra(TUNING_SCREEN_KEY, v).tuning_screen_old());
        }
    }

    #[test]
    fn setup_check_for_the_doctor_is_off_without_the_key_and_on_or_reference_survive_a_rewrite() {
        use crate::doctor::{mode_of, Mode};
        let here = Path::new("/x/app");
        let s = Settings::defaults(here);
        assert_eq!(s.setup_check(), None);
        assert_eq!(mode_of(s.setup_check()), None);
        let plain = s.to_text();
        assert!(!plain.contains("setup_check"));
        let (back, _) = load_text(&plain, &Settings::defaults(here)).expect("읽기");
        assert_eq!(back.to_text(), plain);
        assert_eq!(back.to_json(), s.to_json());
        assert_eq!(back.setup_check(), None);
        for (v, mode) in [("on", Mode::On), ("reference", Mode::Reference)] {
            let on = s.with_extra(SETUP_CHECK_KEY, Json::Str(v.into()));
            assert_eq!(on.setup_check(), Some(v));
            assert_eq!(mode_of(on.setup_check()), Some(mode));
            let text = on.to_text();
            assert!(text.ends_with(&format!(",\n \"setup_check\": \"{v}\"\n}}\n")), "{text}");
            let (back, _) = load_text(&text, &Settings::defaults(here)).expect("읽기");
            assert_eq!(back.setup_check(), Some(v));
            assert_eq!(back.to_text(), text);
        }
        for v in [Json::Str("old".into()), Json::Str("ON".into()), Json::Str(String::new()), Json::int(1), Json::Bool(true), Json::Null] {
            let off = s.with_extra(SETUP_CHECK_KEY, v);
            assert_eq!(off.setup_check(), None);
            assert_eq!(mode_of(off.setup_check()), None);
        }
    }

    #[test]
    fn size_guide_key_is_absent_by_default_and_an_object_survives_a_rewrite() {
        use crate::doctor::guide::box_for;
        use crate::inspector::py_from_json;
        use crate::store::Py;
        let here = Path::new("/x/app");
        let s = Settings::defaults(here);
        assert_eq!(SIZE_GUIDE_KEY, "size_guide");
        assert_eq!(s.size_guide(), None);
        let plain = s.to_text();
        assert!(!plain.contains("size_guide"));
        let (back, _) = load_text(&plain, &Settings::defaults(here)).expect("읽기");
        assert_eq!((back.to_text(), back.size_guide()), (plain.clone(), None));
        let on = s.with_extra(SETUP_CHECK_KEY, Json::Str("on".into()));
        assert!(!on.to_text().contains("size_guide"));
        assert_eq!(box_for(on.setup_check(), &on.size_guide().map_or(Py::Null, py_from_json), "PART-01"), None, "칸이 없으면 꺼짐");
        let text = format!("{},\n \"setup_check\": \"on\",\n \"size_guide\": {{\n  \"PART-01\": [\n   112,\n   84,\n   912,\n   684\n  ]\n }}\n}}\n", plain.trim_end().trim_end_matches('}').trim_end());
        let (got, w) = load_text(&text, &Settings::defaults(here)).expect("읽기");
        assert_eq!(w, "");
        assert_eq!(got.to_text(), text, "읽고 다시 적어도 같은 바이트");
        let v = j(r#"{"PART-01": [112, 84, 912, 684]}"#);
        assert_eq!(got.size_guide(), Some(&v));
        let py = got.size_guide().map_or(Py::Null, py_from_json);
        assert_eq!(box_for(got.setup_check(), &py, "PART-01"), Some([112.0, 84.0, 912.0, 684.0]));
        assert_eq!(box_for(got.setup_check(), &py, "PART-02"), None);
        let more = got.with(&[("conf".to_string(), Val::Float(0.3))]);
        assert_eq!(more.size_guide(), Some(&v));
        let alone = s.with_extra(SIZE_GUIDE_KEY, v.clone());
        assert_eq!(box_for(alone.setup_check(), &alone.size_guide().map_or(Py::Null, py_from_json), "PART-01"), None);
        let st = py_from_json(&got.to_json());
        assert_eq!(box_for(st.at(SETUP_CHECK_KEY).as_str(), st.at(SIZE_GUIDE_KEY), "PART-01"), Some([112.0, 84.0, 912.0, 684.0]));
    }

    #[test]
    fn setup_flow_key_is_absent_by_default_and_survives_a_rewrite() {
        use crate::doctor::flow::guided;
        use crate::inspector::py_from_json;
        use crate::store::Py;
        let here = Path::new("/x/app");
        let s = Settings::defaults(here);
        assert_eq!(SETUP_FLOW_KEY, "setup_flow");
        assert_eq!(s.setup_flow(), None);
        assert!(!s.to_text().contains("setup_flow"));
        let py = |v: Option<&Json>| v.map_or(Py::Null, py_from_json);
        let on = |s: &Settings| guided(s.setup_check(), &py(s.setup_flow()), &py(s.size_guide()), "PART-01");
        let old = s.with_extra(SETUP_CHECK_KEY, Json::Str("on".into())).with_extra(SIZE_GUIDE_KEY, j(r#"{"PART-01": [112, 84, 912, 684]}"#));
        let plain = old.to_text();
        assert_eq!(on(&old), None, "칸이 없으면 지금까지의 점검");
        let text = old.with_extra(SETUP_FLOW_KEY, Json::Str("guided".into())).to_text();
        assert_eq!(text, format!("{},\n \"setup_flow\": \"guided\"\n}}\n", plain.trim_end().trim_end_matches('}').trim_end()));
        let (got, w) = load_text(&text, &Settings::defaults(here)).expect("읽기");
        assert_eq!((w.as_str(), got.to_text()), ("", text));
        assert_eq!(on(&got), Some([112.0, 84.0, 912.0, 684.0]));
        assert_eq!(on(&got.with(&[("conf".to_string(), Val::Float(0.3))])), Some([112.0, 84.0, 912.0, 684.0]));
        assert_eq!(py_from_json(&got.to_json()).at(SETUP_FLOW_KEY).as_str(), Some("guided"));
        assert_eq!(on(&s.with_extra(SETUP_FLOW_KEY, Json::Str("guided".into()))), None);
    }

    #[test]
    fn register_screen_defaults_to_the_present_window_and_easy_survives_a_rewrite() {
        let here = Path::new("/x/app");
        let s = Settings::defaults(here);
        assert!(!s.register_screen_easy());
        assert!(!s.to_text().contains("register_screen"), "칸이 없으면 파일에 적지 않는다 (파이썬과 같은 바이트)");
        let easy = s.with_extra(REGISTER_SCREEN_KEY, Json::Str("easy".into()));
        assert!(easy.register_screen_easy());
        let text = easy.to_text();
        assert!(text.ends_with(",\n \"register_screen\": \"easy\"\n}\n"), "{text}");
        let (back, _) = load_text(&text, &Settings::defaults(here)).expect("읽기");
        assert!(back.register_screen_easy());
        for v in [Json::Str("old".into()), Json::Str("EASY".into()), Json::Bool(true), Json::Null] {
            assert!(!s.with_extra(REGISTER_SCREEN_KEY, v).register_screen_easy());
        }
    }

    #[test]
    fn recognize_is_line_by_default_and_going_back_restores_the_bytes() {
        use crate::recognize::Recognize;
        let plain = d().to_text();
        let (s, _) = load_text(&plain, &d()).unwrap();
        assert_eq!((s.recognize(), s.to_text()), (Recognize::Line, plain.clone()));
        assert_eq!(s.with_recognize(Recognize::Line).to_text(), plain, "선 인식을 골라도 칸을 적지 않는다");
        let screw = s.with_recognize(Recognize::Screw);
        let text = screw.to_text();
        assert!(text.ends_with(",\n \"recognize\": \"screw\"\n}\n"), "{text}");
        let (back, w) = load_text(&text, &d()).unwrap();
        assert_eq!((back.recognize(), w.as_str(), back.to_text()), (Recognize::Screw, "", text));
        assert_eq!(back.with(&[("pen".to_string(), Val::Str("노랑".into()))]).recognize(), Recognize::Screw, "다른 설정을 바꿔도 남는다");
        assert_eq!(back.with_recognize(Recognize::Line).to_text(), plain);
        let many = s.with_extra("camera_tuning", j(r#"{"name": "a"}"#)).with_recognize(Recognize::Screw).with_extra(SIZE_GUIDE_KEY, j(r#"{"PART-01": [112, 84, 912, 684]}"#));
        let line = many.with_recognize(Recognize::Line);
        assert_eq!(line.extra.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["camera_tuning", "size_guide"]);
        assert_eq!(line.size_guide(), many.size_guide());
        for v in [Json::Str("line".into()), Json::Str("SCREW".into()), Json::Bool(true), Json::Null] {
            assert_eq!(s.with_extra(RECOGNIZE_KEY, v).recognize(), Recognize::Line);
        }
    }

    #[test]
    fn camera_tuning_rides_in_extra_and_keeps_python_bytes() {
        assert_eq!(KEYS.len(), 25, "파이썬 DEFAULTS 와 같은 칸 수 (튜닝 칸을 넣지 않는다)");
        assert!(!KEYS.iter().any(|(k, _)| *k == crate::tuning::SETTINGS_KEY));
        let plain = d().to_text();
        let (s, w) = load_text(&plain, &d()).unwrap();
        assert_eq!((s.to_text(), w.as_str()), (plain.clone(), ""));
        assert!(s.extra_get("camera_tuning").is_none());
        let tuning = j(r#"{"format": "screw-rs camera-tuning 1", "name": "밝게", "values": {"Gamma": 0.8, "Width": 1600}}"#);
        let s2 = s.with_extra("camera_tuning", tuning.clone());
        let text = s2.to_text();
        assert!(text.starts_with(plain.trim_end().trim_end_matches('}').trim_end()), "앞부분은 같다");
        assert!(text.contains("\n \"camera_tuning\": {\n  \"format\": \"screw-rs camera-tuning 1\","), "{text}");
        let (back, _) = load_text(&text, &d()).unwrap();
        assert_eq!(back.extra_get("camera_tuning"), Some(&tuning));
        assert_eq!(back.to_text(), text);
        let s3 = back.with_extra("camera_tuning", Json::Dict(vec![]));
        assert_eq!(s3.extra.len(), 1);
        assert_eq!(s3.extra_get("camera_tuning"), Some(&Json::Dict(vec![])));
        assert_eq!(back.with_extra("conf", Json::Null), back);
        let s4 = back.with(&[("conf".to_string(), Val::Float(0.3))]);
        assert_eq!(s4.extra_get("camera_tuning"), Some(&tuning));
    }
}
