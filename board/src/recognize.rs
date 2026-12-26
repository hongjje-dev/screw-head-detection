//! 무엇을 인식할지 고르는 값과 규칙: 나사만, 또는 나사와 선.
//! 설정이나 요청에서 값을 읽는다.
//! 나사만일 때는 각도를 측정하지 않고 결과에서 선에 관한 칸을 비운다.

use crate::inspect::{Mark, ScrewStatus, Summary};
use crate::model::{Det, Measure};
use crate::settings::{Json, RECOGNIZE_KEY};
use crate::store::{Dict, Py};

pub const SCREW: &str = "screw";
pub const LINE: &str = "line";
pub const BAD_TEXT: &str = "설정 값이 잘못됐습니다: 인식은 나사 인식, 선 인식 가운데 하나여야 합니다";
pub const LINE_NAME: &str = "선 인식";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Recognize {
    #[default]
    Line,
    Screw,
}

impl Recognize {
    pub fn from_setting(v: Option<&str>) -> Recognize {
        if v == Some(SCREW) { Recognize::Screw } else { Recognize::Line }
    }

    pub fn lines(self) -> bool {
        self == Recognize::Line
    }

    pub fn count<R: Fn(&Det) -> Measure>(self, read: R, run: impl FnOnce(&dyn Fn(&Det) -> Measure) -> (Vec<Mark>, Summary)) -> (Vec<Mark>, Summary) {
        if self.lines() {
            return run(&read);
        }
        let (marks, summary) = run(&|_| Measure::default());
        (marks, screws_only(summary))
    }
}

pub fn from_request(data: &Json) -> Result<Option<Recognize>, String> {
    match data.get(RECOGNIZE_KEY) {
        None => Ok(None),
        Some(Json::Str(s)) if s == LINE => Ok(Some(Recognize::Line)),
        Some(Json::Str(s)) if s == SCREW => Ok(Some(Recognize::Screw)),
        Some(_) => Err(BAD_TEXT.to_string()),
    }
}

pub fn lines_on(st: &Py) -> bool {
    Recognize::from_setting(st.at("settings").at(RECOGNIZE_KEY).as_str()).lines()
}

fn screws_only(s: Summary) -> Summary {
    let screws: Vec<_> = s
        .screws
        .into_iter()
        .map(|q| if q.status == ScrewStatus::Missing { q } else { crate::inspect::Screw { status: ScrewStatus::Found, vl: None, turn: None, deg: None, est: None, vo: None, ..q } })
        .collect();
    let labels = s.labels.into_iter().enumerate().map(|(k, l)| match screws.get(k) {
        Some(q) if q.status == ScrewStatus::Found => Some(format!("{}번", q.n)),
        _ => l,
    });
    Summary {
        labels: labels.collect(),
        lines: vec![None; s.lines.len()],
        read: 0,
        unread: 0,
        max_angle: None,
        basis: s.basis.find(&format!(" · {} 펜", s.pen)).map_or(s.basis.clone(), |i| s.basis[..i].to_string()),
        screws,
        ..s
    }
}

pub fn blank(res: &mut Dict) {
    for k in ["read", "unread", "max_angle", "angle_ms", "pen"] {
        if res.contains(k) {
            res.set(k, Py::Null);
        }
    }
}

pub fn no_lines(rec: &Py) -> bool {
    let has_null = |k: &str| rec.as_dict().and_then(|d| d.get(k)).is_some_and(Py::is_null);
    has_null("read") && !rec.at("found").is_null()
}

pub fn angle_head<'a>(on: bool, cells: impl IntoIterator<Item = &'a str>) -> bool {
    let (mut some, mut empty) = (false, false);
    for c in cells {
        some |= !c.is_empty() && c != "못 찾음";
        empty |= c.is_empty();
    }
    some || (!empty && on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect::{self, MarkKind, Reference, Settings};
    use crate::model::Status;
    use crate::store::{dumps, loads};
    use std::cell::Cell;

    fn j(s: &str) -> Json {
        crate::settings::parse_json(s).unwrap()
    }

    fn p(s: &str) -> Py {
        loads(s).unwrap()
    }

    fn det(x: f64, y: f64, conf: f64) -> Det {
        Det { x, y, r: 20.0, conf }
    }

    #[test]
    fn only_screw_turns_the_lines_off() {
        assert_eq!(Recognize::from_setting(Some("screw")), Recognize::Screw);
        for v in [None, Some("line"), Some(""), Some("Screw"), Some("off")] {
            assert_eq!(Recognize::from_setting(v), Recognize::Line, "{v:?}");
        }
        assert!(Recognize::default().lines() && !Recognize::Screw.lines());
    }

    #[test]
    fn a_request_gives_one_of_the_two_or_nothing() {
        assert_eq!(from_request(&j(r#"{"pen": "흰색"}"#)), Ok(None));
        assert_eq!(from_request(&j(r#"{"recognize": "screw"}"#)), Ok(Some(Recognize::Screw)));
        assert_eq!(from_request(&j(r#"{"recognize": "line"}"#)), Ok(Some(Recognize::Line)));
        for bad in [r#"{"recognize": "x"}"#, r#"{"recognize": null}"#, r#"{"recognize": true}"#, r#"{"recognize": ""}"#] {
            assert_eq!(from_request(&j(bad)), Err(BAD_TEXT.to_string()), "{bad}");
        }
        assert_eq!(from_request(&j("[1]")), Ok(None), "객체가 아닌 본문은 validate_update 가 거절한다");
    }

    #[test]
    fn the_screen_reads_the_setting_from_the_state() {
        assert!(lines_on(&p("{}")) && lines_on(&Py::Null), "상태가 아직 없어도 선 인식");
        assert!(lines_on(&p(r#"{"settings": {"pen": "흰색"}}"#)));
        assert!(lines_on(&p(r#"{"settings": {"recognize": "line"}}"#)));
        assert!(lines_on(&p(r#"{"settings": {"recognize": 1}}"#)));
        assert!(!lines_on(&p(r#"{"settings": {"recognize": "screw"}}"#)));
    }

    fn run(r: Recognize, calls: &Cell<usize>, pen: &str) -> (Vec<Mark>, Summary) {
        let s = Settings { pen: pen.into(), ..Settings::default() };
        let spots = Reference { points: vec![[0.1, 0.1, 0.02], [0.3, 0.1, 0.02], [0.5, 0.1, 0.02]], size: None, moved: false };
        let dets = [det(100.0, 100.0, 0.9), det(300.0, 100.0, 0.05), det(900.0, 900.0, 0.8)];
        let read = |d: &Det| {
            calls.set(calls.get() + 1);
            if d.x < 200.0 {
                Measure { status: Status::Ok, turn: Some(24.2), head_axis: Some(10.0), body_dir: Some(34.0), off: Some([1.0, 2.0]), ..Default::default() }
            } else {
                Measure { status: Status::Partial, head_axis: Some(10.0), ..Default::default() }
            }
        };
        r.count(read, |m| inspect::measure_screws(&dets, 1000, 1000, &s, Some(&spots), Some(0.03), m))
    }

    #[test]
    fn screw_recognition_never_calls_the_pen_reader() {
        let calls = Cell::new(0);
        run(Recognize::Screw, &calls, "흰색");
        assert_eq!(calls.get(), 0);
        let (marks, sum) = run(Recognize::Line, &calls, "흰색");
        assert_eq!(calls.get(), 2, "찾은 나사 둘");
        assert_eq!((sum.read, sum.unread, sum.max_angle, marks.len()), (1, 1, Some(24), 4));
        assert_eq!(serde_json::to_string(&sum.screws[1].status).unwrap(), r#""partial""#);
        let none = Recognize::Screw.count(|_| panic!("펜 선을 읽었다"), |m| inspect::measure_screws(&[det(1.0, 1.0, 0.9)], 10, 10, &Settings::default(), None, None, m));
        assert_eq!(none.1.found, 1);
    }

    #[test]
    fn screw_recognition_keeps_the_count_and_drops_the_lines() {
        let calls = Cell::new(0);
        let (lm, line) = run(Recognize::Line, &calls, "흰색");
        let (sm, screw) = run(Recognize::Screw, &calls, "흰색");
        assert_eq!(lm, sm, "원은 같다");
        assert_eq!(sm.iter().map(|m| m.kind).collect::<Vec<_>>(), [MarkKind::Screw, MarkKind::Screw, MarkKind::Absent, MarkKind::Ignored]);
        assert_eq!((screw.found, screw.expected, screw.ignored, screw.missing, screw.low_found, &screw.dets), (line.found, line.expected, line.ignored, line.missing, line.low_found, &line.dets));
        assert_eq!((screw.read, screw.unread, screw.max_angle), (0, 0, None));
        assert_eq!(screw.lines, vec![None; 4]);
        assert_eq!(line.labels, [Some("1번 +24°".to_string()), Some("2번 각도 못 읽음".into()), Some("3번 못 찾음".into()), None]);
        assert_eq!(screw.labels, [Some("1번".to_string()), Some("2번".into()), Some("3번 못 찾음".into()), None]);
        assert_eq!(
            serde_json::to_string(&screw.screws).unwrap(),
            r#"[{"n":1,"x":100,"y":100,"r":20,"conf":0.9,"status":""},{"n":2,"x":300,"y":100,"r":20,"conf":0.05,"status":""},{"n":3,"x":500,"y":100,"r":20,"status":"missing"}]"#
        );
        assert!(line.basis.ends_with(" · 흰색 펜"));
        assert_eq!(format!("{} · 흰색 펜", screw.basis), line.basis, "펜 글만 빠진다");
        let (_, odd) = run(Recognize::Screw, &calls, "검정 · 흰색 펜");
        assert_eq!(odd.basis, screw.basis);
        let (m, s) = Recognize::Screw.count(|_| panic!(), |m| inspect::measure_screws(&[], 10, 10, &Settings::default(), None, None, m));
        assert!(m.is_empty() && s.screws.is_empty() && s.labels.is_empty() && !s.basis.contains('펜'));
    }

    #[test]
    fn the_score_is_the_same_with_and_without_lines() {
        let calls = Cell::new(0);
        let list = |r: Recognize| p(&serde_json::to_string(&run(r, &calls, "흰색").1.screws).unwrap());
        let (line, screw) = (list(Recognize::Line), list(Recognize::Screw));
        for (expected, by_count) in [(3i64, false), (4, true), (0, false)] {
            let score = |v: &Py| crate::store::score(v.as_list().unwrap(), &Py::from(expected), by_count).unwrap();
            assert_eq!(score(&line), score(&screw), "{expected} {by_count}");
        }
        assert_eq!(crate::store::score(screw.as_list().unwrap(), &Py::from(3i64), false).unwrap().value, 32, "(0.9 + 0.05) / 3");
    }

    #[test]
    fn blank_keeps_the_keys_and_their_order() {
        let mut d = p(r#"{"found": 2, "read": 0, "unread": 0, "max_angle": null, "pen": "흰색", "screws": [], "angle_ms": 0, "score": 50}"#).as_dict().unwrap().clone();
        blank(&mut d);
        assert_eq!(dumps(&Py::Dict(d)), r#"{"found": 2, "read": null, "unread": null, "max_angle": null, "pen": null, "screws": [], "angle_ms": null, "score": 50}"#);
        let mut none = Dict::new();
        blank(&mut none);
        assert!(none.is_empty(), "없는 칸을 만들지 않는다");
    }

    #[test]
    fn a_record_tells_whether_it_was_made_without_lines() {
        assert!(no_lines(&p(r#"{"found": 2, "read": null}"#)));
        assert!(!no_lines(&p(r#"{"found": 2, "read": 0}"#)), "하나도 못 읽은 선 인식 기록");
        assert!(!no_lines(&p(r#"{"found": 2}"#)), "칸이 없는 기록");
        assert!(!no_lines(&p(r#"{"found": null, "read": null}"#)), "아주 예전 기록");
        assert!(!no_lines(&Py::Null));
    }

    #[test]
    fn the_angle_column_name_follows_what_the_rows_hold() {
        for on in [true, false] {
            assert!(angle_head(on, ["+24°", "못 찾음"]), "예전 기록은 설정과 상관없이");
            assert!(angle_head(on, ["선 없음"]));
            assert!(angle_head(on, ["", "+24°"]), "면마다 다르게 찍었다");
            assert!(!angle_head(on, ["", "못 찾음"]), "나사 인식의 줄");
            assert_eq!(angle_head(on, ["못 찾음"]), on);
            assert_eq!(angle_head(on, []), on);
        }
    }
}
