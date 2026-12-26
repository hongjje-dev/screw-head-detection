//! 비교 작업 하나의 상태(Job).
//! 화면과 기록에 쓸 JSON, 단계를 알리는 글, 그림의 주소를 만든다.

use super::calc;
use crate::store::{Dict, Py};

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: u64,
    pub kind: String,
    pub label: String,
    pub models: Vec<String>,
    pub repeat: i64,
    pub conf: f64,
    pub status: String,
    pub step: String,
    pub done: usize,
    pub total: usize,
    pub results: Vec<Py>,
    pub error: String,
    pub base: String,
    pub started: String,
    pub seconds: Option<f64>,
    pub size: Option<[usize; 2]>,
    pub photos: Vec<String>,
    pub image: String,
    pub save_error: String,
    pub reference: String,
    pub ref_of: Option<[Py; 2]>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Begin {
    pub kind: String,
    pub label: String,
    pub models: Vec<String>,
    pub repeat: i64,
    pub conf: f64,
    pub started: String,
    pub image: String,
    pub ref_of: Option<[Py; 2]>,
}

impl Job {
    pub fn new(id: u64, b: Begin) -> Job {
        Job {
            id,
            kind: b.kind,
            label: b.label,
            total: b.models.len(),
            models: b.models,
            repeat: b.repeat,
            conf: b.conf,
            status: "running".into(),
            step: "준비 중".into(),
            done: 0,
            results: vec![],
            error: String::new(),
            base: String::new(),
            started: b.started,
            seconds: None,
            size: None,
            photos: vec![],
            image: b.image,
            save_error: String::new(),
            reference: String::new(),
            ref_of: b.ref_of,
        }
    }

    pub fn to_py(&self) -> Py {
        let strs = |v: &[String]| Py::List(v.iter().map(|s| Py::from(s.as_str())).collect());
        Py::Dict(Dict(vec![
            ("id".into(), Py::Int(self.id as i128)),
            ("kind".into(), self.kind.as_str().into()),
            ("label".into(), self.label.as_str().into()),
            ("models".into(), strs(&self.models)),
            ("repeat".into(), self.repeat.into()),
            ("conf".into(), self.conf.into()),
            ("status".into(), self.status.as_str().into()),
            ("step".into(), self.step.as_str().into()),
            ("done".into(), self.done.into()),
            ("total".into(), self.total.into()),
            ("results".into(), Py::List(self.results.clone())),
            ("error".into(), self.error.as_str().into()),
            ("base".into(), self.base.as_str().into()),
            ("started".into(), self.started.as_str().into()),
            ("seconds".into(), self.seconds.into()),
            ("size".into(), self.size_py()),
            ("photos".into(), strs(&self.photos)),
            ("image".into(), self.image.as_str().into()),
            ("save_error".into(), self.save_error.as_str().into()),
            ("reference".into(), self.reference.as_str().into()),
            ("ref_of".into(), self.ref_of.as_ref().map_or(Py::Null, |r| Py::List(r.to_vec()))),
        ]))
    }

    fn size_py(&self) -> Py {
        self.size.map_or(Py::Null, |s| Py::List(vec![s[0].into(), s[1].into()]))
    }

    pub fn line(&self, time: &str, image: &str) -> Py {
        Py::Dict(Dict(vec![
            ("time".into(), time.into()),
            ("image".into(), image.into()),
            ("status".into(), if self.error.is_empty() { "done" } else { "error" }.into()),
            ("kind".into(), self.kind.as_str().into()),
            ("label".into(), self.label.as_str().into()),
            ("error".into(), self.error.as_str().into()),
            ("repeat".into(), self.repeat.into()),
            ("conf".into(), self.conf.into()),
            ("base".into(), self.base.as_str().into()),
            ("seconds".into(), self.seconds.into()),
            ("size".into(), self.size_py()),
            ("photos".into(), Py::List(self.photos.iter().map(|s| Py::from(s.as_str())).collect())),
            ("reference".into(), self.reference.as_str().into()),
            ("results".into(), Py::List(self.results.iter().map(clean).collect())),
        ]))
    }

    pub fn keeps_photo(&self, save_images: bool) -> bool {
        save_images && (self.kind == "current" || self.kind == "upload")
    }

    pub fn with_base(mut self, active: &str, is_prod: impl Fn(&str) -> bool, tol: f64, w: usize) -> Job {
        let ok: Vec<String> = self.results.iter().filter(|r| has_dets(r)).map(|r| crate::store::py_str(r.at("model"))).collect();
        let name = calc::base_name(&ok, active, is_prod);
        let Some(base) = self.results.iter().find(|r| r.at("model").as_str() == Some(name.as_str())).and_then(dets_of) else { return self };
        for r in self.results.iter_mut() {
            if let (Some(d), Py::Dict(dict)) = (dets_of(r), &mut *r) {
                dict.set("vs_base", calc::vs_base(&base, &d, tol, w));
            }
        }
        self.base = name;
        self
    }

    pub fn finished(mut self) -> Job {
        let ok = self.error.is_empty();
        (self.status, self.step) = if ok { ("done".into(), "끝".into()) } else { ("error".into(), "오류".into()) };
        self
    }
}

fn has_dets(r: &Py) -> bool {
    r.as_dict().is_some_and(|d| d.contains("dets"))
}

fn dets_of(r: &Py) -> Option<Vec<[f64; 4]>> {
    r.as_dict()?
        .get("dets")?
        .as_list()?
        .iter()
        .map(|d| {
            let v = d.as_list()?;
            let f = |i: usize| v.get(i).and_then(Py::finite_num);
            Some([f(0)?, f(1)?, f(2)?, f(3)?])
        })
        .collect()
}

pub fn clean(r: &Py) -> Py {
    let Py::Dict(d) = r else { return r.clone() };
    let drop_img = |c: &Py| match c {
        Py::Dict(c) => Py::Dict(Dict(c.0.iter().filter(|(k, _)| k != "img").cloned().collect())),
        other => other.clone(),
    };
    Py::Dict(Dict(
        d.0.iter()
            .filter(|(k, _)| k != "img" && k != "info")
            .map(|(k, v)| match (k.as_str(), v) {
                ("cells", Py::List(cells)) => (k.clone(), Py::List(cells.iter().map(drop_img).collect())),
                _ => (k.clone(), v.clone()),
            })
            .collect(),
    ))
}

pub fn step_model(name: &str, i: usize, n: usize) -> String {
    format!("{name} 계산 중 ({}/{n})", i + 1)
}

pub fn step_read(code: &str, p: usize, n: usize) -> String {
    format!("사진 {code} 읽는 중 ({}/{n})", p + 1)
}

pub fn step_cell(code: &str, name: &str, done: usize, total: usize) -> String {
    format!("사진 {code} · {name} ({}/{total})", done + 1)
}

pub fn key_model(i: usize) -> String {
    format!("m{i}")
}

pub fn key_cell(p: usize, m: usize) -> String {
    format!("b{p}_{m}")
}

pub fn img_url(id: u64, key: &str) -> String {
    format!("/api/compare/img/{id}/{key}.jpg")
}

pub fn photo_key(key: &str) -> String {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if key.strip_prefix('m').is_some_and(digits) {
        return "orig".into();
    }
    match key.strip_prefix('b').and_then(|k| k.split_once('_')) {
        Some((p, m)) if digits(p) && digits(m) => format!("b{p}"),
        _ => key.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{dumps, loads};

    fn begin() -> Begin {
        Begin { kind: "current".into(), label: "지금 화면 · 사진 폴더 1/6: cam_01.jpg".into(), models: vec!["a.rknn".into(), "b.rknn".into()], repeat: 3, conf: 0.15, started: "10:20:30".into(), image: String::new(), ref_of: None }
    }

    #[test]
    fn new_job_json_like_python() {
        let j = Job::new(7, begin());
        assert_eq!(
            dumps(&j.to_py()),
            r#"{"id": 7, "kind": "current", "label": "지금 화면 · 사진 폴더 1/6: cam_01.jpg", "models": ["a.rknn", "b.rknn"], "repeat": 3, "conf": 0.15, "status": "running", "step": "준비 중", "done": 0, "total": 2, "results": [], "error": "", "base": "", "started": "10:20:30", "seconds": null, "size": null, "photos": [], "image": "", "save_error": "", "reference": "", "ref_of": null}"#
        );
        let j = Job { size: Some([1280, 800]), seconds: Some(10.9), ref_of: Some([Py::from("PART-01"), Py::Int(3)]), ..j };
        let t = dumps(&j.to_py());
        assert!(t.contains(r#""seconds": 10.9, "size": [1280, 800]"#), "{t}");
        assert!(t.ends_with(r#""ref_of": ["PART-01", 3]}"#), "{t}");
    }

    fn result(model: &str, dets: &str) -> Py {
        loads(&format!(r#"{{"model": "{model}", "info": {{"tier": "비교"}}, "tier": "비교", "found": 1, "img": "/api/compare/img/7/m0.jpg", "dets": {dets}}}"#)).unwrap()
    }

    #[test]
    fn with_base_adds_vs_base() {
        let failed = loads(r#"{"model": "c.rknn", "info": {}, "tier": "", "error": "모델 오류"}"#).unwrap();
        let j = Job { results: vec![result("a.rknn", "[[100, 100, 20, 0.9], [300, 100, 20, 0.8]]"), failed.clone(), result("b.rknn", "[[101, 99, 20, 0.5]]")], ..Job::new(7, begin()) };
        let out = j.clone().with_base("b.rknn", |_| false, 0.6, 1280);
        assert_eq!(out.base, "b.rknn", "지금 검사 모델이 기준");
        assert_eq!(dumps(out.results[0].at("vs_base")), r#"{"same": 1, "extra": 1, "missing": 0}"#);
        assert_eq!(dumps(out.results[2].at("vs_base")), r#"{"same": 1, "extra": 0, "missing": 0}"#);
        assert_eq!(out.results[1], failed, "오류 난 모델에는 붙이지 않는다");
        assert!(dumps(&out.results[0]).ends_with(r#""vs_base": {"same": 1, "extra": 1, "missing": 0}}"#), "맨 끝 칸");
        let out = j.clone().with_base("x.rknn", |m| m == "c.rknn", 0.6, 1280);
        assert_eq!(out.base, "a.rknn", "오류 난 기본 모델은 기준이 못 된다");
        let none = Job { results: vec![failed.clone()], ..Job::new(7, begin()) }.with_base("c.rknn", |_| true, 0.6, 1280);
        assert_eq!((none.base.as_str(), &none.results[0]), ("", &failed), "나사 찾기가 된 모델이 없으면 기준도 없다");
    }

    #[test]
    fn line_and_clean() {
        let cells = loads(r#"{"model": "a", "info": {"note": "n"}, "hits": 1, "cells": [{"photo": "001", "ms": 3, "img": "/x.jpg"}], "tier": ""}"#).unwrap();
        assert_eq!(dumps(&clean(&cells)), r#"{"model": "a", "hits": 1, "cells": [{"photo": "001", "ms": 3}], "tier": ""}"#);
        assert_eq!(clean(&Py::Int(3)), Py::Int(3));
        let j = Job { results: vec![result("a.rknn", "[[1, 2, 3, 0.5]]")], size: Some([1280, 800]), seconds: Some(1.5), base: "a.rknn".into(), reference: "나사 자리: M 1면".into(), ..Job::new(7, begin()) };
        assert_eq!(
            dumps(&j.line("2024-10-06T10:11:12", "/records/2024-10-06/compare_101112_123.jpg")),
            r#"{"time": "2024-10-06T10:11:12", "image": "/records/2024-10-06/compare_101112_123.jpg", "status": "done", "kind": "current", "label": "지금 화면 · 사진 폴더 1/6: cam_01.jpg", "error": "", "repeat": 3, "conf": 0.15, "base": "a.rknn", "seconds": 1.5, "size": [1280, 800], "photos": [], "reference": "나사 자리: M 1면", "results": [{"model": "a.rknn", "tier": "비교", "found": 1, "dets": [[1, 2, 3, 0.5]]}]}"#
        );
        let bad = Job { error: "비교 오류: x".into(), ..j };
        assert_eq!(bad.line("t", "").at("status").as_str(), Some("error"));
    }

    #[test]
    fn finished_and_keeps_photo() {
        let j = Job::new(1, begin());
        let done = j.clone().finished();
        assert_eq!((done.status.as_str(), done.step.as_str()), ("done", "끝"));
        let bad = Job { error: "비교 오류: x".into(), ..j.clone() }.finished();
        assert_eq!((bad.status.as_str(), bad.step.as_str()), ("error", "오류"));
        assert!(j.keeps_photo(true));
        assert!(!j.keeps_photo(false));
        assert!(Job { kind: "upload".into(), ..j.clone() }.keeps_photo(true));
        assert!(!Job { kind: "last".into(), ..j.clone() }.keeps_photo(true), "마지막 검사 사진은 그 검사가 이미 남겼다");
        assert!(!Job { kind: "bench".into(), ..j }.keeps_photo(true));
    }

    #[test]
    fn texts_and_keys() {
        assert_eq!(step_model("a.rknn", 0, 3), "a.rknn 계산 중 (1/3)");
        assert_eq!(step_read("002", 1, 7), "사진 002 읽는 중 (2/7)");
        assert_eq!(step_cell("002", "a.rknn", 4, 21), "사진 002 · a.rknn (5/21)");
        assert_eq!(img_url(3, &key_cell(2, 1)), "/api/compare/img/3/b2_1.jpg");
        assert_eq!(img_url(3, &key_model(0)), "/api/compare/img/3/m0.jpg");
        assert_eq!(photo_key("m12"), "orig");
        assert_eq!(photo_key("b2_1"), "b2");
        assert_eq!(photo_key("orig"), "orig");
        assert_eq!(photo_key("b2"), "b2");
        assert_eq!(photo_key("m"), "m");
        assert_eq!(photo_key("bx_1"), "bx_1");
        assert_eq!(photo_key(""), "");
    }
}
