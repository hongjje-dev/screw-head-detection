//! 부품 목록 파일(코드, 이름, 메모, 면 수, 지금 부품).
//! 읽기, 고르기, 더하기와 고치기, 지우기의 규칙과 저장을 맡는다.
//! 쓸 수 없는 줄은 경고로 알리고, 형식이 깨진 파일은 옆으로 옮긴다.

use super::clock::DateTime;
use super::calc::{FACES_MAX, code_ok, face_no, plain_error};
use super::pyjson::{Dict, Py, dumps_indent, loads_utf8, py_eq, py_str, py_strip};
use super::{WriteError, log_error, mtime_ns, write_atomic};
use std::path::PathBuf;

pub const EXISTS_TEXT: &str = "이미 있는 코드입니다";
pub const ONLY_TEXT: &str = "부품이 하나뿐이라 지울 수 없습니다";
pub const CURRENT_TEXT: &str = "지금 부품입니다. 설정에서 다른 부품을 고른 뒤에 지울 수 있습니다";

pub fn default_products() -> ProductList {
    ProductList { current: "PART-01".into(), products: vec![Dict(vec![("code".into(), "PART-01".into()), ("name".into(), "Part 01".into()), ("note".into(), "sample".into())])], extra: vec![] }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProductList {
    pub current: String,
    pub products: Vec<Dict>,
    pub extra: Vec<Py>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub good: Vec<Dict>,
    pub extra: Vec<Py>,
    pub current: String,
    pub odd: usize,
}

fn code(p: &Dict) -> &str {
    p.at("code").as_str().unwrap_or("")
}

pub fn parse_products(raw: &Py) -> Option<Parsed> {
    let d = raw.as_dict()?;
    let current = py_str(d.get("current").unwrap_or(&Py::from("")));
    let list = d.get("products")?.as_list()?;
    Some(list.iter().fold(Parsed { good: vec![], extra: vec![], current, odd: 0 }, |mut acc, p| {
        let ok = p.as_dict().and_then(|q| q.at("code").as_str().filter(|c| code_ok(c) && !acc.good.iter().any(|g| code(g) == *c)).map(|c| (q, c)));
        match ok {
            Some((q, c)) => {
                let mut g = Dict(vec![
                    ("code".into(), c.into()),
                    ("name".into(), py_str(q.get("name").unwrap_or(&Py::from(""))).into()),
                    ("note".into(), py_str(q.get("note").unwrap_or(&Py::from(""))).into()),
                ]);
                if face_no(q.at("faces"), FACES_MAX).is_some() {
                    g.set("faces", q.at("faces").clone());
                } else if q.contains("faces") {
                    acc.odd += 1;
                }
                acc.good.push(g);
            }
            None => acc.extra.push(p.clone()),
        }
        acc
    }))
}

pub fn parse_warning(extra: usize, odd: usize) -> String {
    let mut w = String::new();
    if extra > 0 {
        w += &format!("부품 목록에 쓸 수 없는 줄이 {extra}개 있습니다(코드는 영문 대문자·숫자·하이픈 1~12자, 겹치면 안 됨). ");
    }
    if odd > 0 {
        w += &format!("부품 목록에 면 수가 잘못된 부품이 {odd}개 있습니다(1~{FACES_MAX} 정수여야 합니다. {FACES_MAX}면으로 씁니다). ");
    }
    w
}

pub fn settle(good: Vec<Dict>, extra: Vec<Py>, current: String) -> ProductList {
    let (products, current) = if good.is_empty() { (default_products().products, default_products().current) } else { (good, current) };
    let current = if products.iter().any(|p| code(p) == current) { current } else { code(&products[0]).to_string() };
    ProductList { current, products, extra }
}

pub fn dump_products(l: &ProductList) -> String {
    let products = l.products.iter().cloned().map(Py::Dict).chain(l.extra.iter().cloned()).collect();
    dumps_indent(&Py::Dict(Dict(vec![("current".into(), l.current.as_str().into()), ("products".into(), Py::List(products))])), 1) + "\n"
}

fn norm_code(code: &Py) -> String {
    code.as_str().map(|c| py_strip(c).to_uppercase()).unwrap_or_default()
}

fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

impl ProductList {
    pub fn current(&self) -> Dict {
        self.products.iter().find(|p| code(p) == self.current).cloned().unwrap_or_default()
    }

    pub fn select(&self, code_v: &Py) -> Result<ProductList, String> {
        let c = norm_code(code_v);
        if !self.products.iter().any(|p| code(p) == c) {
            return Err(format!("부품이 없습니다: {}", head(&c, 20)));
        }
        Ok(ProductList { current: c, ..self.clone() })
    }

    pub fn upsert(&self, code_v: &Py, name: &Py, note: &Py, faces: &Py, new: &Py) -> Result<ProductList, String> {
        check_upsert(code_v, name, note, faces, new)?;
        let c = py_strip(code_v.as_str().unwrap_or("")).to_uppercase();
        let strip = |v: &Py| v.as_str().map(|s| py_strip(s).to_string());
        let (name, note) = (strip(name), strip(note));
        let mut l = self.clone();
        let at = l.products.iter().position(|p| code(p) == c);
        match (at, new) {
            (Some(_), Py::Bool(true)) => return Err(format!("{EXISTS_TEXT}: {c}. 다른 코드를 넣거나, 그 부품을 골라서 고치세요")),
            (None, Py::Bool(false)) => return Err(format!("부품이 없습니다: {c}")),
            (None, _) => {
                let Some(name) = name.filter(|n| !n.is_empty()) else { return Err("부품 이름을 넣으세요".into()) };
                let mut p = Dict(vec![("code".into(), c.as_str().into()), ("name".into(), name.into()), ("note".into(), note.unwrap_or_default().into())]);
                if !faces.is_null() {
                    p.set("faces", faces.clone());
                }
                l.products.push(p);
            }
            (Some(i), _) => {
                let p = &mut l.products[i];
                for (k, v) in [("name", name.map(Py::from)), ("note", note.map(Py::from)), ("faces", (!faces.is_null()).then(|| faces.clone()))] {
                    if let Some(v) = v {
                        p.set(k, v);
                    }
                }
            }
        }
        Ok(l)
    }

    pub fn remove(&self, code_v: &Py, dry: bool) -> Result<Option<ProductList>, String> {
        let c = norm_code(code_v);
        if c.is_empty() {
            return Err("지울 부품의 코드를 보내세요".into());
        }
        if !self.products.iter().any(|p| code(p) == c) {
            return Err(format!("부품이 없습니다: {}", head(&c, 20)));
        }
        if self.products.len() <= 1 {
            return Err(ONLY_TEXT.into());
        }
        if c == self.current {
            return Err(CURRENT_TEXT.into());
        }
        Ok((!dry).then(|| ProductList { products: self.products.iter().filter(|p| code(p) != c).cloned().collect(), ..self.clone() }))
    }
}

fn check_upsert(code_v: &Py, name: &Py, note: &Py, faces: &Py, new: &Py) -> Result<(), String> {
    if [code_v, name, note].iter().any(|v| !v.is_null() && v.as_str().is_none()) {
        return Err("부품 코드, 이름, 메모는 글로 넣으세요".into());
    }
    if !new.is_null() && !matches!(new, Py::Bool(_)) {
        return Err("새 부품인지는 참(true) 또는 거짓(false)으로 보내세요".into());
    }
    if !faces.is_null() && face_no(faces, FACES_MAX).is_none() {
        return Err(format!("면 수는 1~{FACES_MAX} 사이 정수로 넣으세요"));
    }
    if !code_ok(&py_strip(code_v.as_str().unwrap_or("")).to_uppercase()) {
        return Err("부품 코드는 영문 대문자·숫자·하이픈으로 1~12자입니다(언더바는 쓸 수 없습니다)".into());
    }
    if let Some(n) = name.as_str().map(py_strip)
        && !(1..=40).contains(&n.chars().count())
    {
        return Err("부품 이름은 1~40자로 넣으세요".into());
    }
    if note.as_str().map(py_strip).is_some_and(|n| n.chars().count() > 100) {
        return Err("부품 메모는 100자까지입니다".into());
    }
    Ok(())
}

pub struct Products {
    pub path: PathBuf,
    pub warning: String,
    pub wall: fn() -> DateTime,
    data: Option<ProductList>,
    mtime: Option<i128>,
    broken: bool,
}

impl Products {
    pub fn new(path: impl Into<PathBuf>) -> Products {
        Self::with_clock(path, DateTime::now_local)
    }

    pub fn with_clock(path: impl Into<PathBuf>, wall: fn() -> DateTime) -> Products {
        let mut p = Products { path: path.into(), warning: String::new(), wall, data: None, mtime: None, broken: false };
        p.load();
        p
    }

    fn bad_path(&self) -> PathBuf {
        self.path.with_file_name(format!("{}.bad-{}", self.path.file_name().unwrap_or_default().to_string_lossy(), (self.wall)().bad_stamp()))
    }

    fn write(&mut self, l: &ProductList) -> Result<(), WriteError> {
        if self.broken {
            let _ = std::fs::rename(&self.path, self.bad_path());
            (self.broken, self.warning) = (false, String::new());
        }
        write_atomic(&self.path, dump_products(l).as_bytes(), false)?;
        self.mtime = mtime_ns(&self.path);
        Ok(())
    }

    fn load(&mut self) {
        let mut m = mtime_ns(&self.path);
        if self.data.is_some() && m.is_some() && m == self.mtime {
            return;
        }
        self.warning.clear();
        let mut got = Parsed { good: vec![], extra: vec![], current: String::new(), odd: 0 };
        if m.is_some() {
            let parsed = std::fs::read(&self.path).ok().and_then(|b| loads_utf8(&b).ok()).and_then(|v| parse_products(&v));
            match parsed {
                Some(p) => got = p,
                None if self.data.is_some() => {
                    (self.mtime, self.broken) = (m, true);
                    self.warning = "부품 목록 파일 형식 오류. 고치기 전의 목록을 그대로 씁니다(파일을 바로잡으면 다시 읽습니다). ".into();
                    return;
                }
                None => {
                    let bad = self.bad_path();
                    self.warning = match std::fs::rename(&self.path, &bad) {
                        Ok(()) => format!("부품 목록 파일 형식 오류. 기본 목록으로 시작하고 원래 파일은 {}로 옮겼습니다. ", bad.file_name().unwrap_or_default().to_string_lossy()),
                        Err(_) => "부품 목록 파일을 읽을 수 없습니다. ".into(),
                    };
                    m = None;
                }
            }
        }
        self.warning += &parse_warning(got.extra.len(), got.odd);
        let l = settle(got.good, got.extra, got.current);
        (self.data, self.mtime, self.broken) = (Some(l.clone()), m, false);
        if m.is_none() && self.write(&l).is_err() {
            self.warning += "부품 목록 파일을 쓸 수 없습니다. ";
        }
    }

    pub fn list(&mut self) -> ProductList {
        self.load();
        self.data.clone().unwrap_or_else(default_products)
    }

    pub fn all(&mut self) -> Vec<Dict> {
        self.list().products
    }

    pub fn current(&mut self) -> Dict {
        self.list().current()
    }

    fn commit(&mut self, l: ProductList) -> Result<(), WriteError> {
        self.data = Some(l.clone());
        self.write(&l)
    }

    pub fn select(&mut self, code_v: &Py) -> String {
        match self.list().select(code_v) {
            Err(e) => e,
            Ok(l) => self.commit(l).err().map(|e| format!("부품 목록을 저장하지 못했습니다: {}", e.py_text())).unwrap_or_default(),
        }
    }

    pub fn upsert(&mut self, code_v: &Py, name: &Py, note: &Py, faces: &Py, new: &Py) -> String {
        if let Err(e) = check_upsert(code_v, name, note, faces, new) {
            return e;
        }
        match self.list().upsert(code_v, name, note, faces, new) {
            Err(e) => e,
            Ok(l) => self.commit(l).err().map(|e| format!("부품 목록을 저장하지 못했습니다: {}", e.py_text())).unwrap_or_default(),
        }
    }

    pub fn remove(&mut self, code_v: &Py, dry: bool) -> String {
        if norm_code(code_v).is_empty() {
            return "지울 부품의 코드를 보내세요".into();
        }
        match self.list().remove(code_v, dry) {
            Err(e) => e,
            Ok(None) => String::new(),
            Ok(Some(l)) => match self.write(&l) {
                Ok(()) => {
                    self.data = Some(l);
                    String::new()
                }
                Err(e) => {
                    log_error("부품 지우기(부품 목록)", &e.err);
                    format!("부품 목록을 저장하지 못했습니다 ({})", plain_error(&e.err))
                }
            },
        }
    }
}

pub fn same_code(p: &Dict, c: &str) -> bool {
    py_eq(p.at("code"), &Py::from(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::pyjson::loads;

    fn s(v: &str) -> Py {
        Py::from(v)
    }

    #[test]
    fn parse_keeps_bad_lines_and_dedups() {
        let raw = loads(r#"{"current": "B", "products": [{"code": "A", "name": "a"}, {"code": "A", "name": "dup"}, {"code": "bad_code"}, {"code": 123}, "x",
            {"code": "B", "name": 5, "note": null, "faces": 4}, {"code": "C", "faces": 7}, {"code": "D", "faces": true}]}"#).unwrap();
        let p = parse_products(&raw).unwrap();
        assert_eq!(p.good.iter().map(|g| code(g).to_string()).collect::<Vec<_>>(), ["A", "B", "C", "D"]);
        assert_eq!((p.extra.len(), p.odd, p.current.as_str()), (4, 2, "B"));
        assert_eq!(p.good[1], Dict(vec![("code".into(), s("B")), ("name".into(), s("5")), ("note".into(), s("None")), ("faces".into(), Py::Int(4))]));
        assert_eq!(p.good[0].at("note"), &s(""));
        for bad in ["[1]", r#"{"current": "A"}"#, r#"{"products": {}}"#, "3"] {
            assert!(parse_products(&loads(bad).unwrap()).is_none(), "{bad}");
        }
        assert_eq!(parse_products(&loads(r#"{"current": null, "products": []}"#).unwrap()).unwrap().current, "None");
        assert_eq!(parse_warning(1, 0), "부품 목록에 쓸 수 없는 줄이 1개 있습니다(코드는 영문 대문자·숫자·하이픈 1~12자, 겹치면 안 됨). ");
        assert!(parse_warning(0, 2).contains("면 수가 잘못된 부품이 2개"));
    }

    #[test]
    fn settle_defaults_and_current() {
        assert_eq!(settle(vec![], vec![Py::Int(1)], "X".into()), ProductList { extra: vec![Py::Int(1)], ..default_products() });
        let a = Dict(vec![("code".into(), s("A"))]);
        let b = Dict(vec![("code".into(), s("B"))]);
        assert_eq!(settle(vec![a.clone(), b.clone()], vec![], "Z".into()).current, "A");
        assert_eq!(settle(vec![a, b], vec![], "B".into()).current, "B");
    }

    #[test]
    fn dump_like_python() {
        let l = ProductList { extra: vec![loads(r#"{"code": "bad_code", "x": 1.0}"#).unwrap()], ..default_products() };
        assert_eq!(dump_products(&l), "{\n \"current\": \"PART-01\",\n \"products\": [\n  {\n   \"code\": \"PART-01\",\n   \"name\": \"Part 01\",\n   \"note\": \"sample\"\n  },\n  {\n   \"code\": \"bad_code\",\n   \"x\": 1.0\n  }\n ]\n}\n");
    }

    #[test]
    fn upsert_rules() {
        let l = default_products();
        let n = Py::Null;
        let l = l.upsert(&s("B-02"), &s("부품 둘째"), &s(""), &n, &n).unwrap();
        let l = l.upsert(&s("PART-01"), &n, &s("고친 메모"), &n, &n).unwrap();
        assert_eq!(l.products.iter().map(|p| code(p).to_string()).collect::<Vec<_>>(), ["PART-01", "B-02"]);
        assert_eq!((l.current().at("note"), l.current().at("name")), (&s("고친 메모"), &s("Part 01")));
        for bad in ["", "B_02", "가나", "TOOLONGCODE13", "A 1"] {
            assert!(l.upsert(&s(bad), &s("이름"), &n, &n, &n).is_err(), "{bad}");
        }
        assert_eq!(l.upsert(&s("C03"), &n, &n, &n, &n), Err("부품 이름을 넣으세요".into()));
        assert_eq!(l.upsert(&s("C03"), &s(""), &n, &n, &n), Err("부품 이름은 1~40자로 넣으세요".into()));
        assert!(l.upsert(&s("C03"), &s(&"가".repeat(41)), &n, &n, &n).is_err() && l.upsert(&s("C03"), &s(&"가".repeat(40)), &n, &n, &n).is_ok());
        assert_eq!(l.upsert(&s("C03"), &Py::Int(123), &n, &n, &n), Err("부품 코드, 이름, 메모는 글로 넣으세요".into()));
        assert_eq!(l.upsert(&s("C03"), &s("x"), &n, &n, &s("yes")), Err("새 부품인지는 참(true) 또는 거짓(false)으로 보내세요".into()));
        assert_eq!(l.upsert(&s("C03"), &s("x"), &s(&"가".repeat(101)), &n, &n), Err("부품 메모는 100자까지입니다".into()));
        let l2 = l.upsert(&s(" b-02 "), &s(" 부품 둘째 "), &n, &n, &n).unwrap();
        assert_eq!((l2.products.len(), l2.products[1].at("name")), (2, &s("부품 둘째")));
        let l3 = l.upsert(&s("PART-01"), &n, &n, &Py::Int(4), &n).unwrap();
        assert_eq!(l3.products[0].keys().collect::<Vec<_>>(), ["code", "name", "note", "faces"]);
        for bad in [Py::Int(0), Py::Int(7), Py::from("4"), Py::Float(2.5), Py::Bool(true)] {
            assert_eq!(l.upsert(&s("PART-01"), &n, &n, &bad, &n), Err("면 수는 1~6 사이 정수로 넣으세요".into()));
        }
        assert!(l.upsert(&s("PART-01"), &s("x"), &n, &n, &Py::Bool(true)).unwrap_err().starts_with(EXISTS_TEXT));
        assert_eq!(l.upsert(&s("Z9"), &s("x"), &n, &n, &Py::Bool(false)), Err("부품이 없습니다: Z9".into()));
        let l4 = l.upsert(&s("Z9"), &s("x"), &n, &Py::Int(2), &Py::Bool(true)).unwrap();
        assert_eq!(l4.products[2], Dict(vec![("code".into(), s("Z9")), ("name".into(), s("x")), ("note".into(), s("")), ("faces".into(), Py::Int(2))]));
    }

    #[test]
    fn select_and_remove_rules() {
        let n = Py::Null;
        let l = default_products().upsert(&s("B-02"), &s("b"), &n, &n, &n).unwrap();
        assert_eq!(l.select(&s("Z99")), Err("부품이 없습니다: Z99".into()));
        assert_eq!(l.select(&Py::List(vec![])), Err("부품이 없습니다: ".into()));
        assert_eq!(l.select(&s(" b-02")).unwrap().current, "B-02");
        assert_eq!(l.remove(&s(""), false), Err("지울 부품의 코드를 보내세요".into()));
        assert_eq!(l.remove(&s("PART-01"), false), Err(CURRENT_TEXT.into()));
        assert_eq!(l.remove(&s("NOPE"), false), Err("부품이 없습니다: NOPE".into()));
        assert_eq!(l.remove(&s("B-02"), true), Ok(None));
        assert_eq!(l.remove(&s("b-02"), false).unwrap().unwrap().products.len(), 1);
        assert_eq!(default_products().remove(&s("PART-01"), false), Err(ONLY_TEXT.into()));
        assert!(same_code(&l.products[1], "B-02"));
    }
}
