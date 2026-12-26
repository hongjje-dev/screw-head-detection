//! 기록 저장 폴더가 사라졌다가 다시 나타나는지 지켜보는 상태.
//! 입력: 폴더가 있는지와 지금 시각. 출력: 다음 상태와 알릴 일(Seen).

use std::path::{Path, PathBuf};

pub const EVERY_SEC: f64 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct RootWatch {
    pub root: PathBuf,
    pub present: bool,
    pub next: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Same,
    Appeared,
    Vanished,
}

impl RootWatch {
    pub fn new(root: &Path, present: bool) -> RootWatch {
        RootWatch { root: root.to_path_buf(), present, next: 0.0 }
    }

    pub fn due(&self, now: f64) -> bool {
        now >= self.next
    }

    pub fn seen(&self, root: &Path, present: bool, now: f64) -> (RootWatch, Seen) {
        let next = now + EVERY_SEC;
        let what = if root != self.root {
            Seen::Same
        } else {
            match (self.present, present) {
                (false, true) => Seen::Appeared,
                (true, false) => Seen::Vanished,
                _ => Seen::Same,
            }
        };
        (RootWatch { root: root.to_path_buf(), present, next }, what)
    }

    pub fn retry(&self, now: f64) -> RootWatch {
        RootWatch { next: now + EVERY_SEC, ..self.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_appears_is_seen_once() {
        let a = Path::new("/media/tester/USB/기록");
        let w = RootWatch::new(a, false);
        assert!(w.due(0.0));
        let (w, s) = w.seen(a, false, 0.0);
        assert_eq!(s, Seen::Same);
        assert!(!w.due(0.5) && w.due(1.0), "1초마다 본다");
        let (w, s) = w.seen(a, true, 1.0);
        assert_eq!(s, Seen::Appeared);
        let (w, s) = w.seen(a, true, 2.0);
        assert_eq!(s, Seen::Same, "한 번만");
        let (w, s) = w.seen(a, false, 3.0);
        assert_eq!(s, Seen::Vanished);
        let (_, s) = w.seen(a, true, 4.0);
        assert_eq!(s, Seen::Appeared);
    }

    #[test]
    fn retry_keeps_it_missing_and_a_switch_is_not_an_appearance() {
        let a = Path::new("/a");
        let w = RootWatch::new(a, false);
        let w = w.retry(5.0);
        assert!(!w.present && !w.due(5.5) && w.due(6.0));
        let (_, s) = w.seen(a, true, 6.0);
        assert_eq!(s, Seen::Appeared);
        let (w, s) = RootWatch::new(a, false).seen(Path::new("/b"), true, 1.0);
        assert_eq!((s, w.root.as_path(), w.present), (Seen::Same, Path::new("/b"), true));
    }
}
