//! 비교 화면이 기억할 값(고른 모델, 되풀이 횟수).
//! debug_ui.json 형식으로 읽고, 새 값을 앞 값에 합친다.

use crate::store::{Dict, Py, dumps, loads};

pub const FILE: &str = "debug_ui.json";
pub const REPEATS: [i64; 4] = [1, 3, 5, 10];
pub const REPEAT_DEFAULT: i64 = 3;
pub const KEY_MODELS: &str = "cmp.models";
pub const KEY_REPEAT: &str = "cmp.repeat";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    pub models: Option<Vec<String>>,
    pub repeat: i64,
}

impl Default for Ui {
    fn default() -> Ui {
        Ui { models: None, repeat: REPEAT_DEFAULT }
    }
}

pub fn models_of(v: &Py) -> Option<Vec<String>> {
    Some(v.as_list()?.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
}

pub fn repeat_of(v: &Py) -> Option<i64> {
    let n = match v {
        Py::Str(s) => s.parse::<i64>().ok()?,
        Py::Int(n) => i64::try_from(*n).ok()?,
        _ => return None,
    };
    REPEATS.contains(&n).then_some(n)
}

pub fn parse(text: Option<&str>) -> Ui {
    let v = text.and_then(|t| loads(t).ok()).unwrap_or(Py::Null);
    Ui { models: models_of(v.at(KEY_MODELS)), repeat: repeat_of(v.at(KEY_REPEAT)).unwrap_or(REPEAT_DEFAULT) }
}

pub fn reply(ui: &Ui) -> Py {
    let models = ui.models.as_ref().map_or(Py::Null, |m| Py::List(m.iter().map(|x| Py::from(x.as_str())).collect()));
    Py::Dict(Dict(vec![("models".into(), models), ("repeat".into(), ui.repeat.into())]))
}

pub fn merged(text: Option<&str>, change: &Py) -> Option<String> {
    let models = models_of(change.at("models")).filter(|m| change.at("models").as_list().is_some_and(|l| l.len() == m.len()));
    let repeat = repeat_of(change.at("repeat"));
    if models.is_none() && repeat.is_none() {
        return None;
    }
    let mut d = match text.and_then(|t| loads(t).ok()) {
        Some(Py::Dict(d)) => d,
        _ => Dict::default(),
    };
    if let Some(m) = models {
        d.set(KEY_MODELS, Py::List(m.iter().map(|x| Py::from(x.as_str())).collect()));
    }
    if let Some(n) = repeat {
        d.set(KEY_REPEAT, Py::from(n.to_string().as_str()));
    }
    Some(dumps(&Py::Dict(d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Option<Vec<String>> {
        Some(v.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn missing_or_broken_file_gives_defaults() {
        let d = Ui { models: None, repeat: 3 };
        assert_eq!(Ui::default(), d);
        assert_eq!(parse(None), d, "파일이 없다");
        for text in ["", "   ", "{깨진", "[1, 2]", "3", "null", "\"글\"", "{}", r#"{"다른 이름": 1}"#] {
            assert_eq!(parse(Some(text)), d, "{text}");
        }
    }

    #[test]
    fn parse_reads_what_the_browser_would_store() {
        let ui = parse(Some(r#"{"cmp.models": ["a.rknn", "b.onnx"], "cmp.repeat": "5"}"#));
        assert_eq!(ui, Ui { models: names(&["a.rknn", "b.onnx"]), repeat: 5 });
        assert_eq!(parse(Some(r#"{"cmp.models": []}"#)), Ui { models: Some(vec![]), repeat: 3 });
        assert_eq!(parse(Some(r#"{"cmp.models": ["없어진 모델.rknn", "a.rknn"]}"#)).models, names(&["없어진 모델.rknn", "a.rknn"]));
        assert_eq!(parse(Some(r#"{"cmp.models": ["a.rknn", 3, null, ["b"], {"c": 1}, "d.rknn"]}"#)).models, names(&["a.rknn", "d.rknn"]));
        for bad in [r#""a.rknn""#, "3", "null", "true", r#"{"a.rknn": true}"#] {
            assert_eq!(parse(Some(&format!(r#"{{"cmp.models": {bad}, "cmp.repeat": "10"}}"#))), Ui { models: None, repeat: 10 }, "{bad}");
        }
    }

    #[test]
    fn repeat_outside_the_choices_falls_back_to_three() {
        for (text, want) in [(r#""1""#, 1), (r#""3""#, 3), (r#""5""#, 5), (r#""10""#, 10), ("1", 1), ("10", 10)] {
            assert_eq!(parse(Some(&format!(r#"{{"cmp.repeat": {text}}}"#))).repeat, want, "{text}");
        }
        for text in [r#""0""#, r#""2""#, r#""7""#, r#""11""#, r#""-1""#, r#""""#, r#""셋""#, r#"" 3""#, r#""3.0""#, "0", "2", "11", "-3", "3.5", "99999999999999999999999999", "null", "true", "[3]", r#"{"n": 3}"#] {
            assert_eq!(parse(Some(&format!(r#"{{"cmp.models": ["a.rknn"], "cmp.repeat": {text}}}"#))), Ui { models: names(&["a.rknn"]), repeat: 3 }, "{text}");
        }
        assert_eq!(repeat_of(&Py::from("5")), Some(5));
        assert_eq!(repeat_of(&Py::Int(i128::MAX)), None);
        assert_eq!(repeat_of(&Py::Float(3.0)), None, "소수로 적힌 것은 받지 않는다");
    }

    #[test]
    fn reply_shape() {
        assert_eq!(dumps(&reply(&Ui::default())), r#"{"models": null, "repeat": 3}"#);
        assert_eq!(dumps(&reply(&Ui { models: Some(vec![]), repeat: 10 })), r#"{"models": [], "repeat": 10}"#);
        assert_eq!(dumps(&reply(&Ui { models: names(&["a.rknn", "b.rknn"]), repeat: 1 })), r#"{"models": ["a.rknn", "b.rknn"], "repeat": 1}"#);
    }

    #[test]
    fn merged_writes_like_the_browser_and_round_trips() {
        let ch = |t: &str| loads(t).unwrap();
        let a = merged(None, &ch(r#"{"models": ["b.rknn", "a.rknn"]}"#)).unwrap();
        assert_eq!(a, r#"{"cmp.models": ["b.rknn", "a.rknn"]}"#);
        assert_eq!(parse(Some(&a)), Ui { models: names(&["b.rknn", "a.rknn"]), repeat: 3 });
        let b = merged(Some(&a), &ch(r#"{"repeat": 10}"#)).unwrap();
        assert_eq!(b, r#"{"cmp.models": ["b.rknn", "a.rknn"], "cmp.repeat": "10"}"#);
        assert_eq!(parse(Some(&b)), Ui { models: names(&["b.rknn", "a.rknn"]), repeat: 10 });
        let c = merged(Some(&b), &ch(r#"{"models": []}"#)).unwrap();
        assert_eq!(parse(Some(&c)), Ui { models: Some(vec![]), repeat: 10 });
        let d = merged(Some(&c), &ch(r#"{"models": ["기준 모델.rknn"], "repeat": 1}"#)).unwrap();
        assert_eq!(parse(Some(&d)), Ui { models: names(&["기준 모델.rknn"]), repeat: 1 });
        let e = merged(Some(r#"{"다른 것": [1, 2], "cmp.repeat": "5"}"#), &ch(r#"{"repeat": 3}"#)).unwrap();
        assert_eq!(e, r#"{"다른 것": [1, 2], "cmp.repeat": "3"}"#);
        for broken in ["{깨진", "[1]", "", "7"] {
            assert_eq!(merged(Some(broken), &ch(r#"{"repeat": 5}"#)).as_deref(), Some(r#"{"cmp.repeat": "5"}"#), "{broken}");
        }
    }

    #[test]
    fn merged_refuses_changes_it_cannot_read() {
        let ch = |t: &str| loads(t).unwrap();
        let old = r#"{"cmp.models": ["a.rknn"], "cmp.repeat": "5"}"#;
        for bad in ["null", "{}", "[]", "3", r#"{"repeat": 7}"#, r#"{"repeat": 0}"#, r#"{"repeat": "많이"}"#, r#"{"models": "a.rknn"}"#, r#"{"models": null}"#, r#"{"models": ["a.rknn", 3]}"#, r#"{"다른 것": 1}"#] {
            assert_eq!(merged(Some(old), &ch(bad)), None, "{bad}");
        }
        assert_eq!(merged(Some(old), &ch(r#"{"models": ["b.rknn"], "repeat": 7}"#)).as_deref(), Some(r#"{"cmp.models": ["b.rknn"], "cmp.repeat": "5"}"#));
        assert_eq!(merged(Some(old), &ch(r#"{"models": 3, "repeat": "10"}"#)).as_deref(), Some(r#"{"cmp.models": ["a.rknn"], "cmp.repeat": "10"}"#));
    }
}
