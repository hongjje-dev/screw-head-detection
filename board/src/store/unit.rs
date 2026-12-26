//! 부품 한 개(여러 면)의 진행 상태 Unit.
//! 지금 면, 찍은 면, 다음 빈 면을 안다. 면 고르기와 놓기, 지운 뒤 되돌리기,
//! 기록에서 이어 가기를 한다. 면 하나의 요약도 만든다.

use super::clock::DateTime;
use super::calc::{FACES_MAX, face_no, score, unit_ok};
use super::pyjson::{Dict, Py, PyErr, py_eq, py_str};
use std::borrow::Borrow;
use std::collections::BTreeSet;

pub fn unit_name(v: &Py) -> Option<&str> {
    v.as_str().filter(|s| unit_ok(s))
}

pub fn face_summary(rec: &Dict, crops: &Py) -> Result<Dict, PyErr> {
    let screws: Vec<Py> = rec.at("screws").as_list().map(|l| l.iter().filter(|s| s.as_dict().is_some()).cloned().collect()).unwrap_or_default();
    let missing = |s: &Py| py_eq(s.at("status"), &Py::from("missing"));
    let found = screws.iter().filter(|s| !missing(s)).count() as i64;
    let expected = match rec.at("expected") {
        Py::Int(e) if *e > 0 => Py::Int(*e),
        Py::BigInt(e) if !e.starts_with('-') => Py::BigInt(e.clone()),
        _ => Py::Int(0),
    };
    let lacking = big_minus(&expected, screws.len());
    let given = |k: &str, or: Py| if rec.at(k).is_null() { or } else { rec.at(k).clone() };
    let score_v = if rec.at("score").is_null() { Py::from(score(&screws, &expected, false)?.value) } else { rec.at("score").clone() };
    let short: Vec<Py> = screws
        .iter()
        .filter_map(Py::as_dict)
        .map(|s| Py::Dict(Dict(["n", "status", "conf", "deg", "est"].iter().filter_map(|k| s.get(k).map(|v| (k.to_string(), v.clone()))).collect())))
        .collect();
    let crops = match crops {
        Py::Dict(c) if c.at("n").truthy() => Py::Dict(c.clone()),
        _ => Py::Null,
    };
    Ok(Dict(vec![
        ("face".into(), face_no(rec.at("face"), FACES_MAX).into()),
        ("id".into(), rec.at("id").clone()),
        ("time".into(), rec.at("time").clone()),
        ("score".into(), score_v),
        ("found".into(), given("found", found.into())),
        ("expected".into(), expected),
        ("missing".into(), given("missing", (screws.len() as i64 - found).into())),
        ("lacking".into(), lacking),
        ("read".into(), rec.at("read").clone()),
        ("screws".into(), Py::List(short)),
        ("crops".into(), crops),
    ]))
}

fn big_minus(expected: &Py, n: usize) -> Py {
    match expected {
        Py::Int(e) => Py::Int((*e - n as i128).max(0)),
        Py::BigInt(s) if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) => {
            let (digits, _) = s.bytes().rev().fold((Vec::with_capacity(s.len()), n as u128), |(mut out, carry), c| {
                let d = (c - b'0') as u128;
                let take = carry % 10;
                let (v, borrow) = if d >= take { (d - take, 0) } else { (d + 10 - take, 1) };
                out.push(b'0' + v as u8);
                (out, carry / 10 + borrow)
            });
            let text: String = digits.iter().rev().map(|c| *c as char).collect::<String>().trim_start_matches('0').to_string();
            text.parse::<i128>().map_or(Py::BigInt(text), Py::Int)
        }
        _ => Py::Int(0),
    }
}

pub fn next_face<T>(faces: &[Option<T>], face: i64, wrap: bool) -> Option<i64> {
    let empty = |k: &i64| faces.get((*k - 1) as usize).is_some_and(Option::is_none);
    let n = faces.len() as i64;
    ((face + 1).max(1)..=n).find(empty).or_else(|| if wrap { (1..=n).find(empty) } else { None })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub product: String,
    pub n: i64,
    pub id: Option<String>,
    pub face: i64,
    pub fresh: bool,
    pub faces: Vec<Option<Dict>>,
    pub chosen: bool,
    pub before: Option<(i64, bool)>,
    pub newest: Py,
    pub taken: BTreeSet<String>,
}

impl Unit {
    pub fn new(product: &str, n: &Py, taken: impl IntoIterator<Item = String>) -> Unit {
        let n = face_no(n, FACES_MAX).unwrap_or(FACES_MAX);
        Unit { product: product.to_string(), n, id: None, face: 1, fresh: false, faces: vec![None; n as usize], chosen: false, before: None, newest: Py::Null, taken: taken.into_iter().collect() }
    }

    pub fn reset(&self, product: Option<&str>, n: Option<&Py>) -> Unit {
        let product = product.unwrap_or(&self.product);
        let n = n.map_or(Py::from(self.n), Py::clone);
        Unit::new(product, &n, self.taken.iter().cloned())
    }

    pub fn sync(&self, product: &str, n: &Py) -> Option<Unit> {
        let n2 = face_no(n, FACES_MAX).unwrap_or(FACES_MAX);
        (product != self.product || n2 != self.n).then(|| self.reset(Some(product), Some(n)))
    }

    pub fn select(&self, face: &Py) -> Result<Unit, String> {
        let face = face_no(face, self.n).ok_or_else(|| format!("면 번호는 1~{} 사이 정수로 넣으세요", self.n))?;
        let before = if self.chosen { self.before } else { Some((self.face, self.fresh)) };
        Ok(Unit { face, fresh: false, chosen: true, before, ..self.clone() })
    }

    pub fn release(&self) -> Unit {
        let (face, fresh) = match (self.chosen, self.before) {
            (true, Some(b)) => b,
            _ => (self.face, self.fresh),
        };
        Unit { face, fresh, chosen: false, before: None, ..self.clone() }
    }

    fn same(&self, product: &Py, n: &Py) -> bool {
        py_str(product) == self.product && py_eq(n, &Py::from(self.n))
    }

    pub fn plan(&self, product: &Py, n: &Py, face: &Py, when: DateTime) -> Option<String> {
        if !self.same(product, n) || face_no(face, self.n).is_none() {
            return None;
        }
        if let (Some(id), false) = (&self.id, self.fresh) {
            return Some(id.clone());
        }
        let base = format!("U{}", when.compact());
        (1..).map(|k| if k == 1 { base.clone() } else { format!("{base}-{k}") }).find(|u| !self.taken.contains(u))
    }

    fn advance(mut self, face: i64, wrap: bool) -> Unit {
        (self.face, self.fresh) = match next_face(&self.faces, face, wrap) {
            None => (1, true),
            Some(k) => (k, false),
        };
        self
    }

    pub fn commit(&self, uid: Option<&str>, product: &Py, n: &Py, summary: &Dict, wrap: bool) -> Option<Unit> {
        let face = face_no(summary.at("face"), self.n)?;
        let uid = uid?;
        if !self.same(product, n) {
            return None;
        }
        let mut u = self.clone();
        if u.id.as_deref() != Some(uid) {
            u.id = Some(uid.to_string());
            u.faces = vec![None; u.n as usize];
            u.taken.insert(uid.to_string());
        }
        *u.faces.get_mut((face - 1) as usize)? = Some(summary.clone());
        u.newest = summary.at("id").clone();
        (u.chosen, u.before) = (false, None);
        Some(u.advance(face, wrap))
    }

    pub fn stay(&self) -> Unit {
        let at = self.faces.iter().position(|f| f.as_ref().is_some_and(|f| !self.newest.is_null() && py_eq(f.at("id"), &self.newest)));
        match at {
            Some(k) => Unit { face: k as i64 + 1, fresh: self.faces.iter().all(Option::is_some), ..self.clone() },
            None => self.clone(),
        }
    }

    pub fn open_if_gap(&self) -> Unit {
        if self.faces.iter().all(Option::is_some) || self.id.is_none() {
            return self.clone();
        }
        Unit { fresh: false, before: self.before.map(|(f, _)| (f, false)), ..self.clone() }
    }

    pub fn remove(&self, ids: &[String], recs: &[Py]) -> (Unit, usize) {
        let gone = |v: &Py| v.as_str().is_some_and(|s| ids.iter().any(|i| i == s));
        let hit: Vec<usize> = self.faces.iter().enumerate().filter(|(_, f)| f.as_ref().is_some_and(|f| gone(f.at("id")))).map(|(k, _)| k).collect();
        if hit.is_empty() {
            return (self.clone(), 0);
        }
        let mut u = self.clone();
        let newest = gone(&u.newest);
        for &k in &hit {
            u.faces[k] = None;
        }
        let my_id = Py::from(u.id.clone());
        for r in recs.iter().filter_map(Py::as_dict) {
            if let Some(face) = face_no(r.at("face"), u.n)
                && hit.contains(&((face - 1) as usize))
                && py_eq(r.at("unit"), &my_id)
                && !gone(r.at("id"))
            {
                if let (Ok(s), Some(slot)) = (face_summary(r, &Py::Null), u.faces.get_mut((face - 1) as usize)) {
                    *slot = Some(s);
                }
            }
        }
        let empty: Vec<i64> = hit.iter().filter(|&&k| u.faces[k].is_none()).map(|&k| k as i64 + 1).collect();
        let rewind = |face: i64, fresh: bool| empty.first().is_some_and(|&e| if fresh { newest } else { e < face });
        if let (true, Some((bf, bfresh))) = (u.chosen, u.before)
            && rewind(bf, bfresh)
        {
            u.before = Some((empty[0], false));
        }
        if rewind(u.face, u.fresh) {
            (u.face, u.fresh) = (empty[0], false);
            (u.chosen, u.before) = (false, None);
        }
        if newest {
            u.newest = Py::Null;
        }
        if u.faces.iter().all(Option::is_none) {
            (u.id, u.fresh, u.newest, u.chosen, u.before) = (None, false, Py::Null, false, None);
        }
        (u, hit.len())
    }

    pub fn resume<R: Borrow<Dict>>(recs: &[R], product: &str, n: &Py) -> Unit {
        let recs: Vec<&Dict> = recs.iter().map(Borrow::borrow).collect();
        let taken = recs.iter().filter_map(|r| unit_name(r.at("unit")).map(str::to_string));
        let unit = Unit::new(product, n, taken);
        let Some(last) = recs.iter().rev().find(|r| unit_name(r.at("unit")).is_some() && face_no(r.at("face"), FACES_MAX).is_some()) else { return unit };
        let last_face = face_no(last.at("face"), FACES_MAX).unwrap_or(1);
        if !py_eq(last.at("product"), &Py::from(unit.product.as_str())) || !py_eq(last.at("faces"), &Py::from(unit.n)) || last_face > unit.n {
            return unit;
        }
        let uid = last.at("unit");
        let faces = recs.iter().fold(unit.faces.clone(), |mut faces, r| {
            if py_eq(r.at("unit"), uid)
                && let Some(f) = face_no(r.at("face"), unit.n)
                && let Ok(s) = face_summary(r, &Py::Null)
                && let Some(slot) = faces.get_mut((f - 1) as usize)
            {
                *slot = Some(s);
            }
            faces
        });
        let u = Unit { faces, id: unit_name(uid).map(str::to_string), newest: last.at("id").clone(), ..unit };
        u.advance(last_face, last.at("face_by").truthy())
    }

    pub fn set_crops(&self, rid: &Py, crops: &Py) -> Option<Unit> {
        if rid.is_null() {
            return None;
        }
        let k = self.faces.iter().position(|f| f.as_ref().is_some_and(|f| py_eq(f.at("id"), rid)))?;
        let mut u = self.clone();
        let value = match crops {
            Py::Dict(c) if c.at("n").truthy() => Py::Dict(c.clone()),
            _ => Py::Null,
        };
        if let Some(f) = u.faces[k].as_mut() {
            f.set("crops", value);
        }
        Some(u)
    }

    pub fn crop_keys(&self) -> Vec<Py> {
        self.faces.iter().flatten().filter(|f| f.at("crops").truthy()).map(|f| f.at("crops").at("k").clone()).fold(Vec::new(), |mut acc, k| {
            if !acc.iter().any(|x| py_eq(x, &k)) {
                acc.push(k);
            }
            acc
        })
    }

    pub fn state(&self) -> Dict {
        let faces: Vec<Py> = self
            .faces
            .iter()
            .map(|f| match f {
                Some(f) => {
                    let crops = if f.at("crops").truthy() { f.at("crops").clone() } else { Py::Null };
                    Py::Dict(f.clone().with("crops", crops))
                }
                None => Py::Null,
            })
            .collect();
        let done = faces.iter().filter(|f| !f.is_null()).count();
        Dict(vec![
            ("id".into(), self.id.clone().into()),
            ("product".into(), self.product.as_str().into()),
            ("n".into(), self.n.into()),
            ("face".into(), self.face.into()),
            ("fresh".into(), self.fresh.into()),
            ("faces".into(), Py::List(faces)),
            ("done".into(), done.into()),
        ])
    }
}

pub fn units(items: &[Dict]) -> Dict {
    let mut out = items.iter().fold(Dict::new(), |mut out, it| {
        let (Some(uid), Some(face)) = (unit_name(it.at("unit")), face_no(it.at("face"), FACES_MAX)) else { return out };
        if !out.contains(uid) {
            let n = face_no(it.at("faces"), FACES_MAX).unwrap_or(FACES_MAX);
            let product = it.at("product").or(&Py::from("")).clone();
            out.set(uid, Py::Dict(Dict(vec![("n".into(), n.into()), ("faces".into(), Py::List(vec![Py::Null; n as usize])), ("done".into(), 0i64.into()), ("product".into(), product)])));
        }
        if let Some(Py::Dict(u)) = out.0.iter_mut().find(|(k, _)| k == uid).map(|(_, v)| v) {
            let n = u.at("n").as_int().unwrap_or(0) as i64;
            if let Some(Py::List(faces)) = u.0.iter_mut().find(|(k, _)| k == "faces").map(|(_, v)| v)
                && face <= n
                && let Some(slot) = faces.get_mut((face - 1) as usize)
                && slot.is_null()
            {
                *slot = Py::Dict(Dict(vec![
                    ("face".into(), face.into()),
                    ("id".into(), it.at("id").clone()),
                    ("score".into(), it.at("score").clone()),
                    ("found".into(), it.at("found").clone()),
                    ("expected".into(), it.at("expected").or(&Py::Int(0)).clone()),
                ]));
            }
        }
        out
    });
    for (_, u) in out.0.iter_mut() {
        if let Py::Dict(u) = u {
            let done = u.at("faces").as_list().map_or(0, |f| f.iter().filter(|x| !x.is_null()).count());
            u.set("done", done.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pydict;

    fn screw(n: i64, conf: f64, status: &str) -> Py {
        Py::Dict(pydict![("n", n), ("x", 100 * n), ("y", 50i64), ("r", 20i64), ("status", status), ("conf", conf)])
    }

    fn gap(n: i64) -> Py {
        Py::Dict(pydict![("n", n), ("x", 100 * n), ("y", 50i64), ("r", 20i64), ("status", "missing")])
    }

    fn rec(id: &str, face: i64, unit: &str) -> Dict {
        pydict![("id", id), ("time", "08:00:00"), ("product", "PART-01"), ("face", face), ("faces", 6i64), ("unit", unit), ("read", 1i64),
            ("screws", Py::List(vec![screw(1, 0.9, "ok"), screw(2, 0.8, "partial")]))]
    }

    fn when(s: u32) -> DateTime {
        DateTime::new(2024, 9, 21, 8, 0, s, 100000).unwrap()
    }

    fn shoot(u: &Unit, id: &str, s: u32) -> (Unit, String) {
        let face = Py::from(u.face);
        let uid = u.plan(&Py::from("PART-01"), &Py::from(u.n), &face, when(s)).unwrap();
        let line = rec(id, u.face, &uid);
        (u.commit(Some(&uid), &Py::from("PART-01"), &Py::from(u.n), &face_summary(&line, &Py::Null).unwrap(), false).unwrap(), uid)
    }

    fn ids(u: &Unit) -> Vec<Option<String>> {
        u.faces.iter().map(|f| f.as_ref().and_then(|f| f.at("id").as_str().map(str::to_string))).collect()
    }

    #[test]
    fn face_summary_like_python() {
        let r = pydict![("face", 1i64), ("id", "a"), ("read", 1i64), ("screws", Py::List(vec![
            Py::Dict(pydict![("n", 1i64), ("x", 1i64), ("status", "ok"), ("conf", 0.9), ("deg", 12.5), ("mark", Py::List(vec![Py::Int(1)]))]),
            screw(2, 0.8, "partial")]))];
        let a = face_summary(&r, &Py::Null).unwrap();
        assert_eq!(a.keys().collect::<Vec<_>>(), ["face", "id", "time", "score", "found", "expected", "missing", "lacking", "read", "screws", "crops"]);
        assert_eq!((a.at("score"), a.at("found"), a.at("expected"), a.at("missing"), a.at("lacking")), (&Py::Int(85), &Py::Int(2), &Py::Int(0), &Py::Int(0), &Py::Int(0)));
        assert_eq!(a.at("screws"), &Py::List(vec![Py::Dict(pydict![("n", 1i64), ("status", "ok"), ("conf", 0.9), ("deg", 12.5)]), Py::Dict(pydict![("n", 2i64), ("status", "partial"), ("conf", 0.8)])]));
        let b = face_summary(&pydict![("face", 2i64), ("expected", 4i64), ("screws", Py::List(vec![screw(1, 0.9, "ok"), gap(2), screw(3, 0.7, "ok"), gap(4)]))], &Py::Null).unwrap();
        assert_eq!([b.at("score"), b.at("found"), b.at("missing"), b.at("lacking")], [&Py::Int(40), &Py::Int(2), &Py::Int(2), &Py::Int(0)]);
        let two = Py::List(vec![screw(1, 0.9, "ok"), screw(2, 0.7, "ok")]);
        let c = face_summary(&pydict![("face", 3i64), ("expected", 4i64), ("missing", 2i64), ("score", 40i64), ("screws", two.clone())], &Py::Null).unwrap();
        assert_eq!([c.at("score"), c.at("found"), c.at("missing"), c.at("lacking")], [&Py::Int(40), &Py::Int(2), &Py::Int(2), &Py::Int(2)]);
        let d = face_summary(&pydict![("expected", 1i64), ("screws", two)], &Py::Null).unwrap();
        assert_eq!(d.at("lacking"), &Py::Int(0));
        let crops = Py::Dict(pydict![("k", 7i64), ("tile", 128i64), ("n", 2i64)]);
        assert_eq!(face_summary(&r, &crops).unwrap().at("crops"), &crops);
        assert!(face_summary(&r, &Py::Dict(pydict![("k", 7i64), ("n", 0i64)])).unwrap().at("crops").is_null());
        assert!(face_summary(&r, &Py::from("x")).unwrap().at("crops").is_null());
        let odd = face_summary(&pydict![("face", "1"), ("screws", Py::List(vec![Py::from("x"), Py::Null, screw(1, 0.5, "ok")])), ("expected", "4")], &Py::Null).unwrap();
        assert_eq!((odd.at("found"), odd.at("lacking"), odd.at("face")), (&Py::Int(1), &Py::Int(0), &Py::Null));
        assert_eq!(face_summary(&pydict![("screws", "x")], &Py::Null).unwrap().at("screws"), &Py::List(vec![]));
        assert_eq!(face_summary(&Dict::new(), &Py::Null).unwrap().at("found"), &Py::Int(0));
        assert_eq!(face_summary(&pydict![("expected", true)], &Py::Null).unwrap().at("expected"), &Py::Int(0));
        assert!(face_summary(&pydict![("screws", Py::List(vec![Py::Dict(pydict![("conf", "높음")])]))], &Py::Null).is_err());
    }

    #[test]
    fn next_face_with_and_without_wrap() {
        let f = |v: &[bool]| v.iter().map(|&x| x.then_some(())).collect::<Vec<_>>();
        assert_eq!(next_face(&f(&[true, false, false]), 1, false), Some(2));
        assert_eq!(next_face(&f(&[true, false, true]), 3, false), None);
        assert_eq!(next_face(&f(&[true, false, true]), 3, true), Some(2));
        assert_eq!(next_face(&f(&[true, true, true]), 1, true), None);
        assert_eq!(next_face(&f(&[false, true, false]), 2, false), Some(3));
        assert_eq!(next_face::<()>(&[], 1, true), None);
        assert_eq!(next_face(&f(&[false]), 0, false), Some(1));
    }

    #[test]
    fn order_one_to_six_then_fresh_then_new_unit() {
        let mut u = Unit::new("PART-01", &Py::Int(6), []);
        assert_eq!(u.state(), pydict![("id", Py::Null), ("product", "PART-01"), ("n", 6i64), ("face", 1i64), ("fresh", false), ("faces", Py::List(vec![Py::Null; 6])), ("done", 0usize)]);
        for k in 1..=6 {
            assert_eq!((u.face, u.fresh), (k, false));
            let (v, uid) = shoot(&u, &format!("r{k}"), k as u32);
            assert_eq!(uid, "U20240921-080001");
            u = v;
        }
        let s = u.state();
        assert_eq!((s.at("id"), s.at("face"), s.at("fresh"), s.at("done")), (&Py::from("U20240921-080001"), &Py::Int(1), &Py::Bool(true), &Py::Int(6)));
        let (u, uid) = shoot(&u, "next", 30);
        assert_eq!(uid, "U20240921-080030");
        assert_eq!((u.face, u.fresh, ids(&u)[1..].iter().all(Option::is_none)), (2, false, true));
        let mut one = Unit::new("PART-01", &Py::Int(1), []);
        let mut got = vec![];
        for _ in 0..3 {
            let (v, uid) = shoot(&one, "x", 40);
            one = v;
            got.push(uid);
        }
        assert_eq!(got, ["U20240921-080040", "U20240921-080040-2", "U20240921-080040-3"]);
        assert!(one.fresh && one.face == 1);
    }

    #[test]
    fn plan_and_commit_refuse_other_product_or_face_count() {
        let u = Unit::new("PART-01", &Py::Int(6), []);
        let t = when(0);
        assert_eq!(u.plan(&Py::from("B-02"), &Py::Int(6), &Py::Int(1), t), None);
        assert_eq!(u.plan(&Py::from("PART-01"), &Py::Int(4), &Py::Int(1), t), None);
        assert_eq!(u.plan(&Py::from("PART-01"), &Py::Int(6), &Py::Int(7), t), None);
        assert_eq!(u.plan(&Py::from("PART-01"), &Py::Float(6.0), &Py::Int(1), t).as_deref(), Some("U20240921-080000"));
        let s = face_summary(&rec("a", 1, "U1"), &Py::Null).unwrap();
        assert!(u.commit(None, &Py::from("PART-01"), &Py::Int(6), &s, false).is_none());
        assert!(u.commit(Some("U1"), &Py::from("B-02"), &Py::Int(6), &s, false).is_none());
        assert!(u.commit(Some("U1"), &Py::from("PART-01"), &Py::Int(6), &face_summary(&rec("a", 9, "U1"), &Py::Null).unwrap(), false).is_none());
    }

    #[test]
    fn select_release_sync_reset() {
        let (u, _) = shoot(&Unit::new("PART-01", &Py::Int(6), []), "a", 0);
        let u = u.select(&Py::Int(3)).unwrap();
        assert_eq!((u.face, u.fresh, u.chosen, u.before), (3, false, true, Some((2, false))));
        for bad in [Py::Int(0), Py::Int(7), Py::Int(-1), Py::from("3"), Py::Null, Py::Bool(true), Py::Float(2.5)] {
            assert_eq!(u.select(&bad), Err("면 번호는 1~6 사이 정수로 넣으세요".to_string()), "{bad:?}");
        }
        let u2 = u.select(&Py::Int(5)).unwrap();
        assert_eq!(u2.before, Some((2, false)));
        let r = u2.release();
        assert_eq!((r.face, r.fresh, r.chosen, r.before), (2, false, false, None));
        assert_eq!(r.release(), r);
        let (u3, _) = shoot(&u2, "b", 1);
        assert_eq!((u3.face, u3.chosen, ids(&u3)[4].as_deref()), (6, false, Some("b")));
        assert!(u3.sync("PART-01", &Py::Int(6)).is_none());
        let s = u3.sync("PART-01", &Py::Int(4)).unwrap();
        assert_eq!((s.id.clone(), s.n, s.face, s.faces.len()), (None, 4, 1, 4));
        assert!(s.taken.contains("U20240921-080000"));
        assert_eq!(s.sync("B-02", &Py::Int(4)).unwrap().product, "B-02");
        assert_eq!(u3.reset(None, None).state(), Unit::new("PART-01", &Py::Int(6), []).state());
    }

    #[test]
    fn remove_rewinds_like_python() {
        let mut u = Unit::new("PART-01", &Py::Int(6), []);
        for (k, id) in ["a", "b", "c"].iter().enumerate() {
            u = shoot(&u, id, k as u32).0;
        }
        let (v, n) = u.remove(&["c".into()], &[]);
        assert_eq!((n, v.face, v.fresh, v.newest.clone()), (1, 3, false, Py::Null));
        let w = u.select(&Py::Int(1)).unwrap();
        let (w2, _) = w.remove(&["c".into()], &[]);
        assert_eq!((w2.face, w2.chosen), (1, true));
        let (v, _) = u.remove(&["b".into()], &[]);
        assert_eq!((v.face, ids(&v)[1].clone()), (2, None));
        assert_eq!(u.remove(&["nope".into()], &[]), (u.clone(), 0));
        let uid = u.id.clone().unwrap();
        let older = rec("b0", 2, &uid);
        let recs = vec![Py::Dict(older), Py::Dict(rec("x", 2, "U20990101-000000")), Py::from("글"), Py::Null, Py::Dict(pydict![("unit", uid.as_str()), ("face", "2")])];
        let (v, _) = u.remove(&["b".into()], &recs);
        assert_eq!(ids(&v)[1].as_deref(), Some("b0"));
        assert_eq!(v.face, 4);
        let (v, n) = u.remove(&["a".into(), "b".into(), "c".into()], &[]);
        assert_eq!((n, v.id.clone(), v.fresh, v.face), (3, None, false, 1));
    }

    #[test]
    fn stay_keeps_the_recorded_face_and_ends_only_when_all_faces_are_full() {
        let u = Unit::new("PART-01", &Py::Int(3), []);
        assert_eq!(u.stay(), u, "기록이 없으면 그대로");
        let put = |u: &Unit, id: &str, face: i64| {
            let uid = u.plan(&Py::from("PART-01"), &Py::from(u.n), &Py::from(face), when(0)).unwrap();
            u.commit(Some(&uid), &Py::from("PART-01"), &Py::from(u.n), &face_summary(&rec(id, face, &uid), &Py::Null).unwrap(), true).unwrap()
        };
        let a = put(&u, "a", 3);
        assert_eq!((a.face, a.fresh), (1, false), "파이썬 규칙: 앞쪽 빈 면(1면)으로 넘어간다");
        let a = a.stay();
        assert_eq!((a.face, a.fresh), (3, false), "찍은 3면에 머문다. 빈 면이 있으니 끝남이 아니다");
        let b = put(&a, "b", 1).stay();
        assert_eq!((b.face, b.fresh, b.id == a.id), (1, false, true), "같은 부품의 1면");
        let c = put(&b, "c", 2).stay();
        assert_eq!((c.face, c.fresh), (2, true), "모든 면이 찼을 때만 끝남");
        let (d, _) = c.remove(&["c".into()], &[]);
        assert_eq!((d.face, d.fresh, d.stay().face), (2, false, 2));
        let (e, _) = c.remove(&["a".into()], &[]);
        assert_eq!((e.face, e.fresh), (2, true));
        let e = e.open_if_gap();
        assert_eq!((e.face, e.fresh), (2, false));
        assert_eq!(c.open_if_gap(), c, "빈 면이 없으면 그대로");
        let w = c.select(&Py::Int(1)).unwrap();
        let w = w.remove(&["b".into()], &[]).0.open_if_gap();
        assert_eq!((w.face, w.chosen, w.release().fresh), (1, true, false));
        assert_eq!(Unit::new("PART-01", &Py::Int(3), []).open_if_gap().fresh, false);
    }

    #[test]
    fn remove_when_fresh_only_rewinds_for_newest() {
        let mut u = Unit::new("PART-01", &Py::Int(3), []);
        for (k, id) in ["a", "b", "c"].iter().enumerate() {
            u = shoot(&u, id, k as u32).0;
        }
        assert!(u.fresh);
        let (v, _) = u.remove(&["b".into()], &[]);
        assert_eq!((v.face, v.fresh), (1, true));
        let (v, _) = u.remove(&["c".into()], &[]);
        assert_eq!((v.face, v.fresh), (3, false));
        let w = u.select(&Py::Int(1)).unwrap();
        let (w2, _) = w.remove(&["c".into()], &[]);
        assert_eq!((w2.face, w2.chosen, w2.before), (1, true, Some((3, false))));
        assert_eq!((w2.release().face, w2.release().fresh), (3, false));
    }

    #[test]
    fn resume_rebuilds_newest_unit() {
        let u0 = "U20240921-110010";
        let recs = vec![
            rec("p1", 1, "U20240921-110000"),
            rec("a", 1, u0),
            rec("b", 2, u0),
            rec("c", 4, u0),
            rec("d", 2, u0).with("screws", Py::List(vec![screw(1, 0.4, "ok")])),
        ];
        let u = Unit::resume(&recs, "PART-01", &Py::Int(6));
        assert_eq!(u.id.as_deref(), Some(u0));
        assert_eq!(ids(&u), [Some("a".into()), Some("d".into()), None, Some("c".into()), None, None]);
        assert_eq!((u.face, u.fresh, u.newest.clone()), (3, false, Py::from("d")));
        assert_eq!(u.faces[1].as_ref().unwrap().at("score"), &Py::Int(40));
        assert!(u.taken.contains("U20240921-110000") && u.taken.contains(u0));
        assert_eq!(Unit::resume(&recs, "B-02", &Py::Int(6)).id, None);
        assert_eq!(Unit::resume(&recs, "PART-01", &Py::Int(4)).id, None);
        assert_eq!(Unit::resume::<Dict>(&[], "PART-01", &Py::Int(6)), Unit::new("PART-01", &Py::Int(6), []));
        let old = [pydict![("id", "030405_100"), ("product", "PART-01")], pydict![("id", "x"), ("unit", "가짜"), ("face", 2i64), ("faces", 6i64), ("product", "PART-01")]];
        assert_eq!(Unit::resume(&old, "PART-01", &Py::Int(6)).state(), Unit::new("PART-01", &Py::Int(6), []).state());
        let auto = vec![rec("a", 6, u0).with("face_by", "auto".into())];
        let u = Unit::resume(&auto, "PART-01", &Py::Int(6));
        assert_eq!((u.face, u.fresh), (1, false));
        let u = Unit::resume(&[rec("a", 6, u0)], "PART-01", &Py::Int(6));
        assert_eq!((u.face, u.fresh), (1, true));
    }

    #[test]
    fn crops_set_and_keys() {
        let u = Unit::new("PART-01", &Py::Int(6), []);
        let uid = u.plan(&Py::from("PART-01"), &Py::Int(6), &Py::Int(1), when(0)).unwrap();
        let c3 = Py::Dict(pydict![("k", 3i64), ("tile", 128i64), ("n", 2i64)]);
        let u = u.commit(Some(&uid), &Py::from("PART-01"), &Py::Int(6), &face_summary(&rec("a", 1, &uid), &c3).unwrap(), false).unwrap();
        let (u, _) = shoot(&u, "b", 1);
        assert_eq!(u.crop_keys(), [Py::Int(3)]);
        let u = u.set_crops(&Py::from("b"), &Py::Dict(pydict![("k", 9i64), ("tile", 128i64), ("n", 2i64)])).unwrap();
        assert_eq!(u.crop_keys(), [Py::Int(3), Py::Int(9)]);
        assert!(u.set_crops(&Py::from("없는 기록"), &c3).is_none() && u.set_crops(&Py::Null, &c3).is_none());
        let u = u.set_crops(&Py::from("a"), &Py::Null).unwrap();
        assert_eq!(u.crop_keys(), [Py::Int(9)]);
        assert!(u.state().at("faces").as_list().unwrap()[0].at("crops").is_null());
    }

    #[test]
    fn units_groups_newest_first_items() {
        let it = |id: &str, face: i64, unit: &str, score: i64| pydict![("id", id), ("face", face), ("faces", 3i64), ("unit", unit), ("score", score), ("found", 2i64), ("expected", Py::Null), ("product", "PART-01")];
        let items = [it("c", 2, "U20240921-080000", 70), it("b", 2, "U20240921-080000", 50), it("a", 1, "U20240921-080000", 90), it("z", 1, "U20240920-000000", 10), pydict![("id", "old"), ("face", 1i64)], it("w", 4, "U20240920-000000", 1)];
        let got = units(&items);
        assert_eq!(got.keys().collect::<Vec<_>>(), ["U20240921-080000", "U20240920-000000"]);
        let u = got.at("U20240921-080000");
        assert_eq!((u.at("n"), u.at("done"), u.at("product")), (&Py::Int(3), &Py::Int(2), &Py::from("PART-01")));
        let faces = u.at("faces").as_list().unwrap();
        assert_eq!((faces[0].at("id"), faces[1].at("id"), faces[1].at("score"), faces[1].at("expected")), (&Py::from("a"), &Py::from("c"), &Py::Int(70), &Py::Int(0)));
        assert!(faces[2].is_null());
        assert_eq!(got.at("U20240920-000000").at("done"), &Py::Int(1));
    }

    #[test]
    fn face_summary_keeps_big_expected_like_python() {
        let r = |e: Py, n: usize| face_summary(&pydict![("id", "a"), ("face", 1i64), ("expected", e), ("screws", Py::List(vec![screw(1, 0.5, "ok"); n]))], &Py::Null);
        let big = Py::Int(100_000_000_000_000_000_000);
        let s = r(big.clone(), 0).unwrap();
        assert_eq!((s.at("expected"), s.at("lacking")), (&big, &big));
        assert_eq!(r(big, 3).unwrap().at("lacking"), &Py::Int(99_999_999_999_999_999_997));
        let s = r(Py::BigInt(format!("1{}", "0".repeat(40))), 2).unwrap();
        assert_eq!(s.at("expected"), &Py::BigInt(format!("1{}", "0".repeat(40))));
        assert_eq!(s.at("lacking"), &Py::BigInt(format!("{}8", "9".repeat(39))));
        let just_over = (i128::MAX as u128 + 1).to_string();
        assert_eq!(r(Py::BigInt(just_over), 1).unwrap().at("lacking"), &Py::Int(i128::MAX));
        assert_eq!(r(Py::BigInt(format!("1{}", "0".repeat(400))), 0), Err(PyErr::Overflow));
        for e in [Py::Int(-5), Py::BigInt(format!("-1{}", "0".repeat(40))), Py::Float(3.0), Py::from("3"), Py::Bool(true)] {
            let s = r(e, 1).unwrap();
            assert_eq!((s.at("expected"), s.at("lacking")), (&Py::Int(0), &Py::Int(0)));
        }
        assert_eq!(r(Py::Int(5), 2).unwrap().at("lacking"), &Py::Int(3));
        assert_eq!(r(Py::Int(1), 2).unwrap().at("lacking"), &Py::Int(0));
        assert_eq!(big_minus(&Py::BigInt("12x".into()), 1), Py::Int(0));
    }

    #[test]
    fn hand_built_unit_with_short_faces_does_not_panic() {
        let u = Unit::new("PART-01", &Py::Int(6), []);
        let (u, uid) = shoot(&u, "a", 1);
        let short = Unit { faces: vec![None; 2], ..u.clone() };
        let summ = face_summary(&rec("b", 5, &uid), &Py::Null).unwrap();
        assert_eq!(short.commit(Some(&uid), &Py::from("PART-01"), &Py::Int(6), &summ, true), None);
        let summ2 = face_summary(&rec("c", 2, &uid), &Py::Null).unwrap();
        assert!(short.commit(Some(&uid), &Py::from("PART-01"), &Py::Int(6), &summ2, true).is_some_and(|v| v.faces[1].is_some()));
        let empty = Unit { faces: vec![], ..u };
        let _ = empty.remove(&["a".to_string()], &[Py::Dict(rec("a", 1, &uid))]);
        let _ = (empty.select(&Py::Int(3)).map(|v| v.release()), empty.state(), empty.crop_keys(), empty.set_crops(&Py::from("a"), &Py::Null));
    }
}
