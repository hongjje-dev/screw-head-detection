//! 그림 받기의 상태(안 물음, 받는 중, 있음, 없음)를 정하는 순수 함수.
//! 보관할 한도와 화면을 다시 그릴 때도 정한다.

use crate::store::{Dict, Py};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    NotAsked,
    Loading,
    Ready,
    Missing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry<T> {
    pub pic: Option<T>,
    pub loading: bool,
    pub missing: bool,
    pub ticket: u64,
    pub arrived: u64,
    pub used: u64,
    pub bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub path: String,
    pub ticket: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cache<T> {
    pub map: HashMap<String, Entry<T>>,
    pub frame: u64,
    pub tickets: u64,
}

impl<T> Default for Cache<T> {
    fn default() -> Cache<T> {
        Cache { map: HashMap::new(), frame: 0, tickets: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub bytes: usize,
    pub count: usize,
}

pub const LIMITS: Limits = Limits { bytes: 96 << 20, count: 64 };

fn fresh<T>(c: &mut Cache<T>, path: &str) -> Request {
    c.tickets += 1;
    Request { path: path.to_string(), ticket: c.tickets }
}

pub fn want<T>(mut c: Cache<T>, path: &str) -> (Cache<T>, Option<Request>) {
    let frame = c.frame;
    if let Some(e) = c.map.get_mut(path) {
        e.used = frame;
        return (c, None);
    }
    let req = fresh(&mut c, path);
    c.map.insert(path.to_string(), Entry { pic: None, loading: true, missing: false, ticket: req.ticket, arrived: 0, used: frame, bytes: 0 });
    (c, Some(req))
}

pub fn refresh<T>(mut c: Cache<T>, path: &str) -> (Cache<T>, Option<Request>) {
    let frame = c.frame;
    match c.map.get(path).map(|e| e.loading) {
        None => want(c, path),
        Some(true) => {
            if let Some(e) = c.map.get_mut(path) {
                e.used = frame;
            }
            (c, None)
        }
        Some(false) => {
            let req = fresh(&mut c, path);
            if let Some(e) = c.map.get_mut(path) {
                e.loading = true;
                e.ticket = req.ticket;
                e.used = frame;
            }
            (c, Some(req))
        }
    }
}

pub fn arrive<T>(mut c: Cache<T>, path: &str, ticket: u64, pic: Option<T>, bytes: usize) -> (Cache<T>, bool) {
    let Some(e) = c.map.get_mut(path).filter(|e| e.loading && e.ticket == ticket) else { return (c, false) };
    e.loading = false;
    e.arrived += 1;
    e.missing = pic.is_none();
    e.bytes = if pic.is_some() { bytes } else { 0 };
    e.pic = pic;
    (c, true)
}

pub fn forget<T>(mut c: Cache<T>, path: &str) -> Cache<T> {
    c.map.remove(path);
    c
}

pub fn state<T>(c: &Cache<T>, path: &str) -> State {
    match c.map.get(path) {
        None => State::NotAsked,
        Some(e) if e.loading => State::Loading,
        Some(e) if e.missing || e.pic.is_none() => State::Missing,
        Some(_) => State::Ready,
    }
}

pub fn pic<'a, T>(c: &'a Cache<T>, path: &str) -> Option<&'a T> {
    c.map.get(path).and_then(|e| e.pic.as_ref())
}

pub fn arrived<T>(c: &Cache<T>, path: &str) -> u64 {
    c.map.get(path).map_or(0, |e| e.arrived)
}

pub fn victims(items: &[(String, u64, usize)], frame: u64, lim: Limits) -> Vec<String> {
    let mut bytes: usize = items.iter().fold(0usize, |a, x| a.saturating_add(x.2));
    let mut count = items.len();
    let mut old: Vec<&(String, u64, usize)> = items.iter().filter(|x| x.1.saturating_add(1) < frame).collect();
    old.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let mut out = vec![];
    for x in old {
        if bytes <= lim.bytes && count <= lim.count {
            break;
        }
        bytes = bytes.saturating_sub(x.2);
        count -= 1;
        out.push(x.0.clone());
    }
    out
}

pub fn next_frame<T>(mut c: Cache<T>, lim: Limits) -> (Cache<T>, Vec<String>) {
    c.frame += 1;
    let items: Vec<(String, u64, usize)> = c.map.iter().map(|(k, e)| (k.clone(), e.used, e.bytes)).collect();
    let gone = victims(&items, c.frame, lim);
    for k in &gone {
        c.map.remove(k);
    }
    (c, gone)
}

pub const STAND_IN_MS: f64 = 250.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Pic(String),
    Blank,
    Missing,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Last {
    pub want: String,
    pub since_ms: f64,
    pub shown: String,
}

pub fn follow(last: &Last, want: &str, st: State, now_ms: f64) -> (Last, Shown) {
    let since_ms = if last.want == want { last.since_ms } else { now_ms };
    let mut next = Last { want: want.to_string(), since_ms, shown: last.shown.clone() };
    let waited = now_ms - since_ms;
    let shown = match st {
        State::Ready => {
            next.shown = want.to_string();
            Shown::Pic(want.to_string())
        }
        State::Missing => {
            next.shown.clear();
            Shown::Missing
        }
        State::Loading | State::NotAsked => {
            if !last.shown.is_empty() && last.shown != want && waited <= STAND_IN_MS {
                Shown::Pic(last.shown.clone())
            } else {
                Shown::Blank
            }
        }
    };
    (next, shown)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Watch {
    pub k: Option<u64>,
    pub state_at: Option<f64>,
    pub pic_at: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatchStep {
    pub new_picture: bool,
    pub look_state: bool,
}

pub const UNSEEN_STATE: [&str; 1] = ["result_age"];

pub const UNSEEN_LOSS: [&str; 2] = ["down_ms", "dark_ms"];

fn same_dict(a: &Dict, b: &Dict, skip: &[&str], eq: impl Fn(&str, &Py, &Py) -> bool) -> bool {
    let seen = |kv: &&(String, Py)| !skip.contains(&kv.0.as_str());
    let (mut x, mut y) = (a.0.iter().filter(seen), b.0.iter().filter(seen));
    loop {
        match (x.next(), y.next()) {
            (None, None) => return true,
            (Some((ka, va)), Some((kb, vb))) if ka == kb && eq(ka, va, vb) => {}
            _ => return false,
        }
    }
}

pub fn same_state(a: &Py, b: &Py) -> bool {
    match (a.as_dict(), b.as_dict()) {
        (Some(x), Some(y)) => same_dict(x, y, &UNSEEN_STATE, |k, va, vb| match (k, va.as_dict(), vb.as_dict()) {
            ("camera_loss", Some(p), Some(q)) => same_dict(p, q, &UNSEEN_LOSS, |_, v, w| v == w),
            _ => va == vb,
        }),
        _ => a == b,
    }
}

pub const STATE_EVERY_MS: f64 = 250.0;

pub fn watch(w: &Watch, k: u64, wanted: bool, gap_ms: f64, now_ms: f64) -> (Watch, WatchStep) {
    let due = w.pic_at.is_none_or(|t| !(now_ms - t < gap_ms && now_ms >= t));
    let new_picture = wanted && w.k != Some(k) && due;
    let look_state = w.state_at.is_none_or(|t| !(now_ms - t < STATE_EVERY_MS && now_ms >= t));
    let seen = if new_picture { Some(k) } else { w.k.filter(|_| wanted) };
    let next = Watch { k: seen, state_at: if look_state { Some(now_ms) } else { w.state_at }, pic_at: if new_picture { Some(now_ms) } else { w.pic_at } };
    (next, WatchStep { new_picture, look_state })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Poll {
    pub seen: u64,
    pub next_ms: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollDo {
    Nothing,
    Got(bool),
    Ask,
}

pub fn poll(p: &Poll, arrived: u64, st: State, now_ms: f64, every_ms: f64, retry_ms: f64) -> (Poll, PollDo) {
    if arrived != p.seen {
        let ok = st == State::Ready;
        let wait = if ok { every_ms } else { retry_ms };
        return (Poll { seen: arrived, next_ms: Some(now_ms + wait) }, PollDo::Got(ok));
    }
    let due = p.next_ms.is_none_or(|t| !(now_ms < t));
    if st != State::Loading && due { (*p, PollDo::Ask) } else { (*p, PollDo::Nothing) }
}

pub fn to_next_second(ms_in_second: u32) -> u64 {
    1000 - (ms_in_second.min(999) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    type C = Cache<&'static str>;

    fn st(text: &str) -> Py {
        crate::store::loads(text).unwrap()
    }

    #[test]
    fn same_state_ignores_only_what_the_screen_does_not_draw() {
        let a = st(r#"{"mode": "capture", "result": {"id": "a"}, "result_age": 3.0, "stale": false, "sys": {"cpu": 12.5}}"#);
        assert!(same_state(&a, &st(r#"{"mode": "capture", "result": {"id": "a"}, "result_age": 3.3, "stale": false, "sys": {"cpu": 12.5}}"#)));
        assert!(same_state(&a, &st(r#"{"mode": "capture", "result": {"id": "a"}, "result_age": null, "stale": false, "sys": {"cpu": 12.5}}"#)));
        assert!(same_state(&a, &a));
        assert!(!same_state(&a, &st(r#"{"mode": "capture", "result": {"id": "a"}, "result_age": 3.3, "stale": true, "sys": {"cpu": 12.5}}"#)));
        assert!(!same_state(&a, &st(r#"{"mode": "capture", "result": {"id": "b"}, "result_age": 3.0, "stale": false, "sys": {"cpu": 12.5}}"#)));
        assert!(!same_state(&a, &st(r#"{"mode": "capture", "result": {"id": "a"}, "result_age": 3.0, "stale": false, "sys": {"cpu": 12.6}}"#)));
        assert!(!same_state(&a, &st(r#"{"mode": "capture", "result": {"id": "a"}, "result_age": 3.0, "stale": false}"#)));
        assert!(!same_state(&st(r#"{"result": {"result_age": 1}}"#), &st(r#"{"result": {"result_age": 2}}"#)));
        assert!(same_state(&Py::Null, &Py::Null));
        assert!(!same_state(&Py::Null, &a));
        assert!(!same_state(&st("[1]"), &st("[2]")));
    }

    #[test]
    fn same_state_ignores_loss_milliseconds_but_not_the_step() {
        let of = |step: &str, down: u64, dark: u64, requests: u64, start: bool, revive: bool, k: u64| {
            st(&format!(
                r#"{{"camera_ok": false, "camera_loss": {{"step": "{step}", "down_ms": {down}, "dark_ms": {dark}, "requests": {requests}, "start": {start}, "revive": {revive}, "k": {k}}}}}"#
            ))
        };
        let a = of("check", 1000, 4000, 0, false, true, 7);
        assert!(same_state(&a, &of("check", 1250, 4250, 0, false, true, 7)), "지난 시간만 다르다");
        for (b, what) in [
            (of("restart", 1000, 4000, 0, false, true, 7), "단계"),
            (of("check", 1000, 4000, 1, false, true, 7), "요청 수"),
            (of("check", 1000, 4000, 0, true, true, 7), "켤 때"),
            (of("check", 1000, 4000, 0, false, false, 7), "살리기"),
            (of("check", 1000, 4000, 0, false, true, 8), "번호"),
            (st(r#"{"camera_ok": false}"#), "칸이 없어짐"),
            (st(r#"{"camera_ok": false, "camera_loss": null}"#), "칸이 비었음"),
        ] {
            assert!(!same_state(&a, &b) && !same_state(&b, &a), "{what}");
        }
        assert!(!same_state(&st(r#"{"sys": {"down_ms": 1}}"#), &st(r#"{"sys": {"down_ms": 2}}"#)));
        assert!(!same_state(&st(r#"{"down_ms": 1}"#), &st(r#"{"down_ms": 2}"#)));
    }

    #[test]
    fn first_want_asks_once_and_then_waits() {
        let (c, r) = want(C::default(), "/a");
        assert_eq!(r, Some(Request { path: "/a".into(), ticket: 1 }));
        assert_eq!(state(&c, "/a"), State::Loading);
        assert_eq!(pic(&c, "/a"), None);
        let (c, r) = want(c, "/a");
        assert_eq!(r, None, "받는 중인 것을 또 달라고 하지 않는다");
        assert_eq!(state(&c, "/b"), State::NotAsked);
    }

    #[test]
    fn answer_makes_ready_or_missing() {
        let (c, r) = want(C::default(), "/a");
        let (c, ok) = arrive(c, "/a", r.unwrap().ticket, Some("그림"), 400);
        assert!(ok);
        assert_eq!((state(&c, "/a"), pic(&c, "/a"), arrived(&c, "/a")), (State::Ready, Some(&"그림"), 1));
        assert_eq!(c.map["/a"].bytes, 400);
        let (c, r) = want(c, "/b");
        let (c, _) = arrive(c, "/b", r.unwrap().ticket, None, 999);
        assert_eq!((state(&c, "/b"), pic(&c, "/b")), (State::Missing, None));
        assert_eq!(c.map["/b"].bytes, 0, "없는 그림은 자리를 차지하지 않는다");
        let (_, r) = want(c, "/b");
        assert_eq!(r, None, "없다고 답한 주소를 화면마다 다시 묻지 않는다");
    }

    #[test]
    fn refresh_keeps_the_old_picture_until_the_new_one() {
        let (c, r) = want(C::default(), "/cam");
        let (c, _) = arrive(c, "/cam", r.unwrap().ticket, Some("1번 장"), 10);
        let (c, r2) = refresh(c, "/cam");
        let r2 = r2.unwrap();
        assert_eq!((state(&c, "/cam"), pic(&c, "/cam")), (State::Loading, Some(&"1번 장")), "받는 동안 앞 장이 보인다");
        let (c, again) = refresh(c, "/cam");
        assert_eq!(again, None, "받는 중에 또 보내지 않는다");
        let (c, _) = arrive(c, "/cam", r2.ticket, Some("2번 장"), 10);
        assert_eq!((state(&c, "/cam"), pic(&c, "/cam"), arrived(&c, "/cam")), (State::Ready, Some(&"2번 장"), 2));
        let (c, r3) = refresh(c, "/cam");
        let (c, _) = arrive(c, "/cam", r3.unwrap().ticket, None, 0);
        assert_eq!((state(&c, "/cam"), pic(&c, "/cam"), arrived(&c, "/cam")), (State::Missing, None, 3));
        let (c, r) = refresh(c, "/new");
        assert!(r.is_some());
        assert_eq!(state(&c, "/new"), State::Loading);
    }

    #[test]
    fn late_answers_are_dropped() {
        let (c, r1) = want(C::default(), "/a");
        let c = forget(c, "/a");
        let (c, ok) = arrive(c, "/a", r1.clone().unwrap().ticket, Some("늦은 답"), 1);
        assert!(!ok, "놓은 주소의 답");
        assert_eq!(state(&c, "/a"), State::NotAsked);
        let (c, r2) = want(c, "/a");
        assert_ne!(r1, r2, "다시 물으면 번호가 새로 붙는다");
        let (c, ok) = arrive(c, "/a", r1.unwrap().ticket, Some("늦은 답"), 1);
        assert!(!ok, "옛 번호의 답");
        assert_eq!(state(&c, "/a"), State::Loading);
        let (c, ok) = arrive(c, "/a", r2.unwrap().ticket, Some("맞는 답"), 1);
        assert!(ok);
        let (c, ok) = arrive(c, "/a", 2, Some("두 번 온 답"), 1);
        assert!(!ok, "이미 받은 답이 또 오면 버린다");
        assert_eq!(pic(&c, "/a"), Some(&"맞는 답"));
    }

    fn items(v: &[(&str, u64, usize)]) -> Vec<(String, u64, usize)> {
        v.iter().map(|(p, u, b)| (p.to_string(), *u, *b)).collect()
    }

    #[test]
    fn victims_oldest_first_until_under_the_limit() {
        let lim = Limits { bytes: 100, count: 10 };
        let it = items(&[("a", 1, 40), ("b", 5, 40), ("c", 3, 40), ("d", 9, 40)]);
        assert_eq!(victims(&it, 10, lim), vec!["a".to_string(), "c".to_string()]);
        assert!(victims(&it, 10, Limits { bytes: 160, count: 10 }).is_empty(), "딱 한도면 놓지 않는다");
        assert_eq!(victims(&it, 10, Limits { bytes: 1000, count: 3 }), vec!["a".to_string()]);
        let same = items(&[("z", 1, 60), ("y", 1, 60), ("x", 9, 10)]);
        assert_eq!(victims(&same, 10, lim), vec!["y".to_string()]);
    }

    #[test]
    fn victims_never_take_what_is_on_screen() {
        let lim = Limits { bytes: 10, count: 1 };
        let it = items(&[("now", 10, 500), ("prev", 9, 500), ("old", 8, 500)]);
        assert_eq!(victims(&it, 10, lim), vec!["old".to_string()]);
        assert!(victims(&items(&[("now", 10, 500), ("prev", 9, 500)]), 10, lim).is_empty());
        assert!(victims(&[], 10, lim).is_empty());
        let big = items(&[("a", u64::MAX, usize::MAX), ("b", 0, usize::MAX)]);
        assert_eq!(victims(&big, u64::MAX, lim), vec!["b".to_string()]);
    }

    #[test]
    fn next_frame_evicts_and_a_later_want_asks_again() {
        let lim = Limits { bytes: 100, count: 10 };
        let mut c = C::default();
        for p in ["/a", "/b", "/c"] {
            let (c2, r) = want(c, p);
            let (c2, _) = arrive(c2, p, r.unwrap().ticket, Some("그림"), 60);
            c = c2;
        }
        let (c, gone) = next_frame(c, lim);
        assert!(gone.is_empty());
        let (c, _) = want(c, "/c");
        let (c, gone) = next_frame(c, lim);
        assert_eq!(gone, vec!["/a".to_string(), "/b".to_string()]);
        assert_eq!((state(&c, "/a"), state(&c, "/c")), (State::NotAsked, State::Ready));
        let (_, r) = want(c, "/a");
        assert!(r.is_some(), "놓은 그림을 다시 쓰면 다시 받는다");
    }

    #[test]
    fn follow_shows_the_old_picture_only_briefly() {
        let l0 = Last::default();
        let (l, s) = follow(&l0, "/1", State::Loading, 0.0);
        assert_eq!(s, Shown::Blank);
        let (l, s) = follow(&l, "/1", State::Ready, 80.0);
        assert_eq!((s, l.shown.as_str()), (Shown::Pic("/1".into()), "/1"));
        let (l, s) = follow(&l, "/2", State::Loading, 1000.0);
        assert_eq!(s, Shown::Pic("/1".into()));
        let (l, s) = follow(&l, "/2", State::Loading, 1250.0);
        assert_eq!(s, Shown::Pic("/1".into()), "딱 0.25초까지");
        let (l, s) = follow(&l, "/2", State::Loading, 1251.0);
        assert_eq!(s, Shown::Blank, "오래 걸리면 다른 기록의 사진을 남기지 않는다");
        let (l, s) = follow(&l, "/2", State::Ready, 1300.0);
        assert_eq!((s, l.shown.as_str()), (Shown::Pic("/2".into()), "/2"));
        let (l, s) = follow(&l, "/3", State::Missing, 2000.0);
        assert_eq!((s, l.shown.as_str()), (Shown::Missing, ""));
        let (_, s) = follow(&l, "/4", State::Loading, 2010.0);
        assert_eq!(s, Shown::Blank);
    }

    #[test]
    fn follow_counts_the_wait_from_the_newest_choice() {
        let l = Last { want: "/1".into(), since_ms: 0.0, shown: "/1".into() };
        let (l, _) = follow(&l, "/2", State::Loading, 100.0);
        let (l, s) = follow(&l, "/3", State::Loading, 300.0);
        assert_eq!((s, l.since_ms), (Shown::Pic("/1".into()), 300.0));
        let (_, s) = follow(&l, "/1", State::Loading, 320.0);
        assert_eq!(s, Shown::Blank);
        let (_, s) = follow(&l, "/9", State::Loading, f64::NAN);
        assert_eq!(s, Shown::Blank);
    }

    #[test]
    fn watch_sees_new_pictures_and_looks_at_state_every_quarter_second() {
        let (w, s) = watch(&Watch::default(), 7, true, 0.0, 0.0);
        assert_eq!(s, WatchStep { new_picture: true, look_state: true }, "처음에는 둘 다");
        let (w, s) = watch(&w, 7, true, 0.0, 100.0);
        assert_eq!(s, WatchStep { new_picture: false, look_state: false });
        let (w, s) = watch(&w, 8, true, 0.0, 249.0);
        assert_eq!(s, WatchStep { new_picture: true, look_state: false });
        let (w, s) = watch(&w, 8, true, 0.0, 250.0);
        assert_eq!(s, WatchStep { new_picture: false, look_state: true });
        assert_eq!(w.state_at, Some(250.0));
        let (_, s) = watch(&w, 1, true, 0.0, 10.0);
        assert_eq!(s, WatchStep { new_picture: true, look_state: true });
        let (_, s) = watch(&w, 8, true, 0.0, f64::NAN);
        assert!(s.look_state, "시각이 수가 아니어도 멈추지 않는다");
    }

    #[test]
    fn watch_takes_a_picture_at_most_once_per_gap() {
        let mut w = Watch::default();
        let mut taken = vec![];
        for i in 0..100u64 {
            let now = i as f64 * 33.0;
            let (next, s) = watch(&w, i + 1, true, 1000.0, now);
            if s.new_picture {
                taken.push((i + 1, now));
            }
            w = next;
        }
        assert_eq!(taken, vec![(1, 0.0), (32, 1023.0), (63, 2046.0), (94, 3069.0)], "처음 것은 바로, 그 뒤로는 1초가 지난 뒤의 그림");
        let (w0, _) = watch(&Watch::default(), 1, true, 0.0, 0.0);
        let (w0, s) = watch(&w0, 2, true, 0.0, 8.0);
        assert!(s.new_picture);
        let (w1, s) = watch(&w0, 3, true, 1000.0, 41.0);
        assert!(!s.new_picture);
        assert_eq!(w1.k, Some(2), "넘긴 그림은 본 것이 아니다");
        let (w1, s) = watch(&w1, 3, true, 1000.0, 1007.9);
        assert!(!s.new_picture);
        let (w1, s) = watch(&w1, 3, true, 1000.0, 1008.0);
        assert!(s.new_picture);
        assert_eq!((w1.k, w1.pic_at), (Some(3), Some(1008.0)));
        let (_, s) = watch(&w1, 3, true, 1000.0, 5000.0);
        assert!(!s.new_picture);
        assert!(watch(&w1, 4, true, 1000.0, 10.0).1.new_picture);
        assert!(watch(&w1, 4, true, 1000.0, f64::NAN).1.new_picture);
        assert!(watch(&w1, 4, true, f64::NAN, 1100.0).1.new_picture);
        assert!(watch(&w1, 4, true, -5.0, 1100.0).1.new_picture);
        assert!(!watch(&w1, 4, false, 1000.0, 9000.0).1.new_picture);
    }

    #[test]
    fn watch_skips_pictures_while_the_camera_cell_is_not_drawn() {
        let (w, _) = watch(&Watch::default(), 7, true, 0.0, 0.0);
        let (w, s) = watch(&w, 8, false, 0.0, 300.0);
        assert_eq!(s, WatchStep { new_picture: false, look_state: true });
        let (w, s) = watch(&w, 9, false, 0.0, 310.0);
        assert_eq!(s, WatchStep { new_picture: false, look_state: false });
        let (w, s) = watch(&w, 9, true, 0.0, 320.0);
        assert!(s.new_picture);
        let (_, s) = watch(&w, 9, true, 0.0, 330.0);
        assert!(!s.new_picture);
    }

    #[test]
    fn poll_asks_again_only_after_the_answer_and_the_wait() {
        let p = Poll::default();
        assert_eq!(poll(&p, 0, State::NotAsked, 0.0, 400.0, 1000.0), (p, PollDo::Ask));
        assert_eq!(poll(&p, 0, State::Loading, 5000.0, 400.0, 1000.0), (p, PollDo::Nothing));
        let (p, d) = poll(&p, 1, State::Ready, 5100.0, 400.0, 1000.0);
        assert_eq!((p, d), (Poll { seen: 1, next_ms: Some(5500.0) }, PollDo::Got(true)));
        assert_eq!(poll(&p, 1, State::Ready, 5499.0, 400.0, 1000.0).1, PollDo::Nothing);
        assert_eq!(poll(&p, 1, State::Ready, 5500.0, 400.0, 1000.0).1, PollDo::Ask);
        let (p, d) = poll(&p, 2, State::Missing, 6000.0, 400.0, 1000.0);
        assert_eq!((p, d), (Poll { seen: 2, next_ms: Some(7000.0) }, PollDo::Got(false)));
        assert_eq!(poll(&p, 2, State::Missing, 6999.0, 400.0, 1000.0).1, PollDo::Nothing);
        assert_eq!(poll(&p, 2, State::Missing, 7000.0, 400.0, 1000.0).1, PollDo::Ask);
        assert_eq!(poll(&p, 2, State::Missing, f64::NAN, 400.0, 1000.0).1, PollDo::Ask);
    }

    #[test]
    fn next_second() {
        assert_eq!(to_next_second(0), 1000);
        assert_eq!(to_next_second(250), 750);
        assert_eq!(to_next_second(999), 1);
        assert_eq!(to_next_second(5000), 1, "1초를 넘는 값이 와도 0 이 되지 않는다");
    }
}
