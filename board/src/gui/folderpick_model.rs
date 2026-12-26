//! 폴더 고르는 창의 상태와 규칙.
//! 뒤로 가기, 상위 폴더로 가기, 고르기.

use crate::gui::filepick::model::{clean, join, move_sel, natural_cmp, parent};
use crate::gui::keys::Nav;

pub const KEEP_MAX: usize = 5000;
pub const BACK_TEXT: &str = "뒤로";
pub const UP_TEXT: &str = "상위 폴더";
pub const TITLE_TEXT: &str = "저장 위치";
pub const CHOOSE_TEXT: &str = "이 폴더";
pub const CLOSE_TEXT: &str = "닫기";

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Model {
    pub open: bool,
    pub dir: String,
    pub typed: String,
    pub rows: Vec<String>,
    pub loading: bool,
    pub unread: bool,
    pub past: Vec<String>,
    pub came: Option<String>,
    pub sel: Option<usize>,
    pub seq: u64,
    pub scroll: bool,
    pub home: String,
    pub roots: Vec<String>,
    pub error: String,
    pub sending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Open { start: String, home: String, roots: Vec<String> },
    Up,
    Back,
    Root(usize),
    Nav(Nav),
    Select(usize),
    Activate(usize),
    Typed(String),
    Submit,
    Listed { seq: u64, path: String, read: Result<Vec<String>, String> },
    Choose,
    Close,
    Answer(Result<String, String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Read { path: String, seq: u64 },
    Send(String),
}

pub fn roots(home: &str, exists: impl Fn(&str) -> bool) -> Vec<String> {
    let home = home.trim_end_matches('/');
    let user = home.rsplit('/').next().unwrap_or("");
    let media = format!("/media/{user}");
    let mut out = vec![];
    if !user.is_empty() && exists(&media) {
        out.push(media);
    }
    if home.starts_with('/') && exists(home) {
        out.push(home.to_string());
    }
    out
}

pub fn dirs_of(raw: Vec<(String, bool)>) -> Vec<String> {
    let mut v: Vec<String> = raw.into_iter().filter(|(n, d)| *d && !n.is_empty() && !n.starts_with('.')).map(|(n, _)| n).collect();
    v.sort_by(|a, b| natural_cmp(a, b));
    v.truncate(KEEP_MAX);
    v
}

fn read(mut m: Model, path: &str) -> (Model, Vec<Out>) {
    m.seq += 1;
    m.dir = path.to_string();
    m.typed = path.to_string();
    m.loading = true;
    m.unread = false;
    m.rows.clear();
    m.sel = None;
    m.came = None;
    m.error.clear();
    let out = Out::Read { path: m.dir.clone(), seq: m.seq };
    (m, vec![out])
}

fn go(mut m: Model, path: &str) -> (Model, Vec<Out>) {
    if m.dir != path && !m.unread {
        m.past.push(m.dir.clone());
    }
    read(m, path)
}

pub fn back_to(m: &Model) -> Option<&str> {
    m.past.iter().rev().find(|p| **p != m.dir).map(String::as_str)
}

pub fn up_to(m: &Model) -> Option<String> {
    parent(&m.dir).filter(|p| *p != m.dir)
}

fn up(m: Model) -> (Model, Vec<Out>) {
    let Some(to) = up_to(&m) else { return (m, vec![]) };
    let from = m.dir.clone();
    let (mut m, out) = go(m, &to);
    m.came = Some(from);
    (m, out)
}

fn back(mut m: Model) -> (Model, Vec<Out>) {
    let Some(to) = back_to(&m).map(str::to_string) else { return (m, vec![]) };
    while m.past.pop().is_some_and(|p| p != to) {}
    let from = m.dir.clone();
    let (mut m, out) = read(m, &to);
    m.came = Some(from);
    (m, out)
}

fn activate(m: Model, i: usize) -> (Model, Vec<Out>) {
    match m.rows.get(i) {
        Some(name) => {
            let to = join(&m.dir, name);
            go(m, &to)
        }
        None => (m, vec![]),
    }
}

fn show_sel(mut m: Model) -> Model {
    if let Some(name) = m.sel.and_then(|i| m.rows.get(i)) {
        m.typed = join(&m.dir, name);
        m.error.clear();
    }
    m
}

pub fn sel_is_chosen(m: &Model) -> bool {
    m.sel.and_then(|i| m.rows.get(i)).is_some_and(|name| m.typed == join(&m.dir, name))
}

pub fn chosen(m: &Model) -> String {
    if m.typed.trim().is_empty() { m.dir.clone() } else { clean(&m.typed, &m.dir, &m.home) }
}

pub fn update(mut m: Model, msg: Msg) -> (Model, Vec<Out>) {
    match msg {
        Msg::Open { start, home, roots } => {
            m.open = true;
            m.error.clear();
            m.sending = false;
            m.home = home;
            m.roots = roots;
            let to = clean(if start.trim().is_empty() { "/" } else { &start }, "/", &m.home);
            m.past.clear();
            read(m, &to)
        }
        _ if !m.open && !matches!(msg, Msg::Listed { .. } | Msg::Answer(_)) => (m, vec![]),
        Msg::Up => up(m),
        Msg::Back => back(m),
        Msg::Root(i) => match m.roots.get(i).cloned() {
            Some(r) => go(m, &r),
            None => (m, vec![]),
        },
        Msg::Nav(Nav::Open) => match m.sel {
            Some(i) => activate(m, i),
            None => (m, vec![]),
        },
        Msg::Nav(nav) => {
            m.sel = move_sel(m.sel, m.rows.len(), nav);
            m.scroll = m.sel.is_some();
            (show_sel(m), vec![])
        }
        Msg::Select(i) => {
            if i < m.rows.len() {
                m.sel = Some(i);
            }
            (show_sel(m), vec![])
        }
        Msg::Activate(i) => activate(m, i),
        Msg::Typed(t) => {
            m.typed = t;
            m.sel = None;
            m.came = None;
            m.error.clear();
            (m, vec![])
        }
        Msg::Submit => {
            if m.typed.trim().is_empty() {
                return (m, vec![]);
            }
            let to = clean(&m.typed, &m.dir, &m.home);
            go(m, &to)
        }
        Msg::Listed { seq, path, read } => {
            if read.is_err() {
                m.past.retain(|p| *p != path);
            }
            if seq != m.seq || path != m.dir {
                return (m, vec![]);
            }
            m.loading = false;
            m.unread = read.is_err();
            m.rows = read.unwrap_or_default();
            let came = m.came.take();
            m.sel = came.and_then(|c| m.rows.iter().position(|n| join(&m.dir, n) == c));
            m.scroll = m.sel.is_some();
            (m, vec![])
        }
        Msg::Choose => {
            if m.sending {
                return (m, vec![]);
            }
            m.sending = true;
            m.error.clear();
            let p = chosen(&m);
            (m, vec![Out::Send(p)])
        }
        Msg::Close => {
            m.open = false;
            m.sending = false;
            m.error.clear();
            (m, vec![])
        }
        Msg::Answer(r) => {
            m.sending = false;
            match r {
                Ok(_) => {
                    m.open = false;
                    m.error.clear();
                }
                Err(e) if m.open => m.error = e,
                Err(_) => {}
            }
            (m, vec![])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(start: &str) -> Model {
        let (m, out) = update(Model::default(), Msg::Open { start: start.into(), home: "/home/tester".into(), roots: vec!["/media/tester".into(), "/home/tester".into()] });
        assert_eq!(out, vec![Out::Read { path: clean(start, "/", "/home/tester"), seq: 1 }]);
        m
    }

    fn listed(m: Model, names: &[&str]) -> Model {
        let (seq, path) = (m.seq, m.dir.clone());
        update(m, Msg::Listed { seq, path, read: Ok(names.iter().map(|s| s.to_string()).collect()) }).0
    }

    #[test]
    fn roots_are_the_media_folder_when_it_exists_and_home() {
        let all = |_: &str| true;
        assert_eq!(roots("/home/tester", all), ["/media/tester", "/home/tester"]);
        assert_eq!(roots("/home/tester/", |p: &str| p != "/media/tester"), ["/home/tester"], "USB 가 꽂힌 적이 없으면 /media/tester 가 없다");
        assert!(roots("", all).is_empty());
        assert!(roots("/home/tester", |_: &str| false).is_empty());
    }

    #[test]
    fn dirs_only_sorted_without_hidden() {
        let raw = vec![("b".into(), true), ("a.jpg".into(), false), (".hidden".into(), true), ("2024-10-10".into(), true), ("2024-10-9".into(), true), ("A".into(), true)];
        assert_eq!(dirs_of(raw), ["2024-10-9", "2024-10-10", "A", "b"]);
    }

    #[test]
    fn opens_at_the_current_folder_with_only_folder_rows() {
        let m = opened("/opt/screw-rs/records");
        assert!(m.open && m.loading);
        assert_eq!((m.dir.as_str(), m.typed.as_str()), ("/opt/screw-rs/records", "/opt/screw-rs/records"));
        assert!(m.rows.is_empty());
        assert_eq!((up_to(&m).as_deref(), back_to(&m)), (Some("/opt/screw-rs"), None), "읽는 동안에도 위로 갈 수 있다. 처음에는 뒤로 갈 곳이 없다");
        let m = listed(m, &["2024-10-21", "2024-10-22"]);
        assert!(!m.loading);
        assert_eq!(m.rows, ["2024-10-21", "2024-10-22"], "\"..\" 줄은 없다");
        let m = listed(opened("/"), &["home"]);
        assert_eq!((m.rows.len(), up_to(&m)), (1, None));
        let (m2, out) = update(m.clone(), Msg::Up);
        assert!(out.is_empty() && m2 == m);
        assert_eq!(opened("").dir, "/");
    }

    #[test]
    fn walking_with_rows_keys_up_and_roots() {
        let m = listed(opened("/home/tester"), &["work", "기록"]);
        let (m, out) = update(m, Msg::Activate(1));
        assert_eq!(out, vec![Out::Read { path: "/home/tester/기록".into(), seq: 2 }]);
        let m = listed(m, &[]);
        let (m, out) = update(m, Msg::Up);
        assert_eq!(out, vec![Out::Read { path: "/home/tester".into(), seq: 3 }]);
        let m = listed(m, &["work", "기록"]);
        assert_eq!(m.sel, Some(1));
        let (m, _) = update(m, Msg::Nav(Nav::Up));
        assert_eq!((m.sel, m.scroll), (Some(0), true));
        let (m, out) = update(m, Msg::Nav(Nav::Open));
        assert_eq!(out, vec![Out::Read { path: "/home/tester/work".into(), seq: 4 }]);
        let (m, out) = update(m, Msg::Up);
        assert_eq!(out, vec![Out::Read { path: "/home/tester".into(), seq: 5 }]);
        let (m, out) = update(m, Msg::Root(0));
        assert_eq!(out, vec![Out::Read { path: "/media/tester".into(), seq: 6 }]);
        let (_, out) = update(m, Msg::Root(9));
        assert!(out.is_empty());
    }

    #[test]
    fn late_listings_are_dropped() {
        let m = opened("/a");
        let (m, _) = update(m, Msg::Up);
        let (m, _) = update(m, Msg::Listed { seq: 1, path: "/a".into(), read: Ok(vec!["x".into()]) });
        assert!(m.loading && m.rows.is_empty());
        let m = listed(m, &["a", "b"]);
        assert_eq!(m.rows.len(), 2);
    }

    #[test]
    fn unreadable_folder_shows_an_empty_list_and_no_text() {
        let m = opened("/media/tester/USB/기록");
        let (m, _) = update(m, Msg::Listed { seq: 1, path: "/media/tester/USB/기록".into(), read: Err("없다".into()) });
        assert!(m.rows.is_empty() && m.unread && !m.loading);
        assert_eq!(up_to(&m).as_deref(), Some("/media/tester/USB"), "상위 폴더로는 나갈 수 있다");
        assert!(m.error.is_empty(), "읽지 못한 것은 글로 보이지 않는다 (이름만)");
    }

    #[test]
    fn typed_path_is_what_this_folder_sends() {
        let m = listed(opened("/home/tester"), &["work"]);
        let (m, _) = update(m, Msg::Typed("/media/tester/USB/새 기록 ".into()));
        let (m, out) = update(m, Msg::Choose);
        assert_eq!(out, vec![Out::Send("/media/tester/USB/새 기록".into())]);
        assert!(m.sending);
        let (m, out) = update(m, Msg::Choose);
        assert!(out.is_empty());
        let (m, _) = update(m, Msg::Answer(Err("쓸 수 없는 폴더".into())));
        assert!(m.open && !m.sending);
        assert_eq!(m.error, "쓸 수 없는 폴더");
        let (m, _) = update(m, Msg::Typed("~/기록".into()));
        assert!(m.error.is_empty());
        let (m, out) = update(m, Msg::Choose);
        assert_eq!(out, vec![Out::Send("/home/tester/기록".into())], "~ 는 집 폴더");
        let (m, _) = update(m, Msg::Answer(Ok("/home/tester/기록".into())));
        assert!(!m.open && m.error.is_empty());
        let m = opened("/home/tester");
        assert_eq!(chosen(&Model { typed: "기록".into(), ..m.clone() }), "/home/tester/기록");
        assert_eq!(chosen(&Model { typed: "  ".into(), ..m }), "/home/tester");
    }

    #[test]
    fn a_selected_row_is_what_this_folder_sends() {
        let m = listed(opened("/home/tester"), &["work", "기록"]);
        let (m, out) = update(m, Msg::Select(1));
        assert!(out.is_empty(), "한 번 누르면 들어가지 않는다");
        assert_eq!((m.dir.as_str(), m.typed.as_str()), ("/home/tester", "/home/tester/기록"), "경로 칸이 고른 폴더를 보인다");
        let (m, out) = update(m, Msg::Choose);
        assert_eq!(out, vec![Out::Send("/home/tester/기록".into())]);
        let (m, _) = update(m, Msg::Answer(Err("쓸 수 없는 폴더".into())));
        let (m, _) = update(m, Msg::Nav(Nav::Up));
        assert_eq!((m.sel, m.typed.as_str(), m.error.as_str()), (Some(0), "/home/tester/work", ""), "다른 줄을 고르면 빨간 줄은 사라진다");
        let (m, out) = update(m, Msg::Choose);
        assert_eq!(out, vec![Out::Send("/home/tester/work".into())]);
        let (m, _) = update(m, Msg::Answer(Err("x".into())));
        let (m, _) = update(m, Msg::Select(0));
        let (m, _) = update(m, Msg::Typed("/media/tester/USB".into()));
        assert_eq!(m.sel, None);
        let (m, out) = update(m, Msg::Choose);
        assert_eq!(out, vec![Out::Send("/media/tester/USB".into())]);
        let (m, _) = update(m, Msg::Answer(Err("x".into())));
        let m = listed(update(m, Msg::Root(1)).0, &["work", "기록"]);
        let (m, _) = update(m, Msg::Select(0));
        let (m, _) = update(m, Msg::Activate(0));
        assert_eq!((m.dir.as_str(), m.typed.as_str(), m.sel), ("/home/tester/work", "/home/tester/work", None));
        let m = listed(m, &[]);
        let (_, out) = update(m, Msg::Choose);
        assert_eq!(out, vec![Out::Send("/home/tester/work".into())]);
    }

    #[test]
    fn enter_in_the_path_field_goes_there() {
        let m = listed(opened("/home/tester"), &[]);
        let (m, _) = update(m, Msg::Typed("/media//tester/".into()));
        let (m, out) = update(m, Msg::Submit);
        assert_eq!(out, vec![Out::Read { path: "/media/tester".into(), seq: 2 }]);
        assert_eq!(m.typed, "/media/tester");
        let (_, out) = update(Model { typed: " ".into(), ..m }, Msg::Submit);
        assert!(out.is_empty());
    }

    #[test]
    fn close_drops_the_error_and_a_late_refusal_stays_silent() {
        let m = listed(opened("/home/tester"), &[]);
        let (m, _) = update(m, Msg::Choose);
        let (m, _) = update(m, Msg::Close);
        assert!(!m.open && !m.sending);
        let (m, _) = update(m, Msg::Answer(Err("쓸 수 없는 폴더".into())));
        assert!(!m.open && m.error.is_empty(), "닫은 뒤의 거절은 다음에 열 때 보이지 않는다");
        let (m2, out) = update(m.clone(), Msg::Nav(Nav::Open));
        assert!(out.is_empty() && m2 == m);
        let (_, out) = update(m, Msg::Choose);
        assert!(out.is_empty());
    }

    fn failed(m: Model) -> Model {
        let (seq, path) = (m.seq, m.dir.clone());
        update(m, Msg::Listed { seq, path, read: Err("없다".into()) }).0
    }

    fn went(m: Model, msg: Msg) -> Model {
        let (m, out) = update(m, msg);
        assert_eq!(out, vec![Out::Read { path: m.dir.clone(), seq: m.seq }]);
        m
    }

    #[test]
    fn back_goes_through_the_folders_you_were_in() {
        let m = listed(opened("/home/tester"), &["work", "기록"]);
        assert_eq!(back_to(&m), None);
        let (same, out) = update(m.clone(), Msg::Back);
        assert!(out.is_empty() && same == m);
        let m = listed(went(m, Msg::Activate(1)), &["2026"]);
        let m = listed(went(m, Msg::Root(0)), &["USB"]);
        let m = listed(went(m, Msg::Up), &["tester"]);
        assert_eq!((m.dir.as_str(), back_to(&m)), ("/media", Some("/media/tester")), "올라간 뒤의 뒤로는 떠나온 폴더");
        let m = listed(went(m, Msg::Back), &["USB"]);
        assert_eq!(m.dir, "/media/tester");
        let m = listed(went(m, Msg::Back), &["2026"]);
        assert_eq!(m.dir, "/home/tester/기록");
        let m = listed(went(m, Msg::Back), &["work", "기록"]);
        assert_eq!((m.dir.as_str(), back_to(&m)), ("/home/tester", None), "뒤로 간 것은 지나온 곳에 다시 적히지 않는다");
        let m = listed(went(m, Msg::Activate(0)), &[]);
        assert_eq!(back_to(&m), Some("/home/tester"));
        let (m, _) = update(m, Msg::Close);
        let (m, _) = update(m, Msg::Open { start: "/a".into(), home: "/home/tester".into(), roots: vec![] });
        assert_eq!(back_to(&m), None);
    }

    #[test]
    fn a_failed_read_does_not_spoil_the_history() {
        let m = listed(opened("/home/tester"), &["work"]);
        let (m, _) = update(m, Msg::Typed("/없는/곳".into()));
        let m = failed(went(m, Msg::Submit));
        assert_eq!((m.dir.as_str(), back_to(&m)), ("/없는/곳", Some("/home/tester")));
        let m = listed(went(m, Msg::Root(0)), &["USB"]);
        assert_eq!(back_to(&m), Some("/home/tester"));
        let m = listed(went(m, Msg::Back), &["work"]);
        assert_eq!((m.dir.as_str(), back_to(&m)), ("/home/tester", None));
        let m = went(m, Msg::Activate(0));
        let late = m.seq;
        let m = listed(went(m, Msg::Up), &["work"]);
        assert_eq!(back_to(&m), Some("/home/tester/work"));
        let (m, _) = update(m, Msg::Listed { seq: late, path: "/home/tester/work".into(), read: Err("x".into()) });
        assert_eq!((m.dir.as_str(), m.rows.len(), m.unread), ("/home/tester", 1, false));
        assert_eq!(back_to(&m), None);
        let m = listed(went(m, Msg::Root(0)), &["USB"]);
        let m = listed(went(m, Msg::Activate(0)), &[]);
        let m = failed(went(m, Msg::Back));
        assert_eq!((m.dir.as_str(), back_to(&m)), ("/media/tester", Some("/home/tester")));
    }

    #[test]
    fn typed_path_and_enter_enter_the_history_once() {
        let m = listed(opened("/home/tester"), &["work"]);
        let (m, _) = update(m, Msg::Typed("/media/tester".into()));
        let m = listed(went(m, Msg::Submit), &["USB"]);
        assert_eq!(m.past, ["/home/tester"]);
        let m = listed(went(m, Msg::Submit), &["USB"]);
        assert_eq!(m.past, ["/home/tester"]);
        let m = went(m, Msg::Back);
        assert_eq!((m.dir.as_str(), m.typed.as_str()), ("/home/tester", "/home/tester"));
    }

    #[test]
    fn going_up_selects_the_folder_you_came_from() {
        let m = listed(opened("/home/tester/기록"), &[]);
        let m = listed(went(m, Msg::Up), &["work", "기록", "사진"]);
        assert_eq!((m.sel, m.scroll), (Some(1), true), "떠나온 줄을 고르고 보이게 굴린다");
        assert_eq!((m.typed.as_str(), chosen(&m).as_str(), sel_is_chosen(&m)), ("/home/tester", "/home/tester", false));
        let (hit, _) = update(m.clone(), Msg::Select(1));
        assert_eq!((chosen(&hit).as_str(), sel_is_chosen(&hit)), ("/home/tester/기록", true));
        let (down, _) = update(m.clone(), Msg::Nav(Nav::Down));
        assert_eq!((down.sel, chosen(&down).as_str()), (Some(2), "/home/tester/사진"));
        let m = went(went(m, Msg::Activate(0)), Msg::Up);
        let m = listed(went(m, Msg::Up), &["tester"]);
        assert_eq!((m.dir.as_str(), m.sel), ("/home", Some(0)));
        let m = listed(went(listed(opened("/home/tester/.cache"), &[]), Msg::Up), &["work"]);
        assert_eq!((m.sel, m.scroll), (None, false));
        assert_eq!(listed(went(m, Msg::Activate(0)), &["a"]).sel, None);
        let (m, _) = update(listed(opened("/a/b"), &[]), Msg::Answer(Err("쓸 수 없는 폴더".into())));
        assert!(went(m, Msg::Up).error.is_empty());
    }
}
