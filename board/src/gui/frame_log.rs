//! 화면 한 장을 그리는 데 걸린 시간을 파일에 적는 측정 기능.
//! 환경 변수 SCREW_FRAME_LOG 가 있을 때만 켜진다.

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

static LOG_ON: AtomicBool = AtomicBool::new(false);
static CHANGED_US: AtomicU64 = AtomicU64::new(0);
static START: OnceLock<Instant> = OnceLock::new();

fn now_us() -> u64 {
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_micros()).unwrap_or(u64::MAX - 1).saturating_add(1)
}

pub fn changed() {
    if LOG_ON.load(Ordering::Relaxed) {
        let _ = CHANGED_US.compare_exchange(0, now_us(), Ordering::SeqCst, Ordering::SeqCst);
    }
}

pub fn wait_ms(changed_us: u64, now_us: u64) -> Option<f64> {
    (changed_us != 0).then(|| now_us.saturating_sub(changed_us) as f64 / 1000.0)
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static PARTS: RefCell<Vec<(&'static str, f64)>> = const { RefCell::new(Vec::new()) };
}

pub fn part<T>(name: &'static str, f: impl FnOnce() -> T) -> T {
    if !ON.get() {
        return f();
    }
    let t = Instant::now();
    let out = f();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    PARTS.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            p.push((name, ms));
        }
    });
    out
}

pub fn parts_text(parts: &[(&str, f64)]) -> String {
    let mut sums: Vec<(&str, f64)> = vec![];
    for (name, ms) in parts {
        let ms = if ms.is_finite() { ms.max(0.0) } else { 0.0 };
        match sums.iter_mut().find(|(n, _)| n == name) {
            Some((_, s)) => *s += ms,
            None => sums.push((name, ms)),
        }
    }
    let shown: Vec<String> = sums.iter().filter(|(_, ms)| *ms >= 1.0).map(|(n, ms)| format!("{n}:{ms:.1}")).collect();
    if shown.is_empty() { String::new() } else { format!(" parts={}", shown.join(",")) }
}

pub const SLOW_MS: f64 = 50.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub sec: u64,
    pub frames: u64,
    pub ui_sum: f64,
    pub ui_max: f64,
    pub wait_max: f64,
}

pub fn note(s: &Stats, frame: u64, at_ms: f64, ui_ms: f64, gap_ms: f64, waited: Option<f64>) -> (Stats, Vec<String>) {
    let num = |x: f64| if x.is_finite() { x.max(0.0) } else { 0.0 };
    let (at_ms, ui_ms, gap_ms) = (num(at_ms), num(ui_ms), num(gap_ms));
    let sec = (at_ms / 1000.0) as u64;
    let mut lines = vec![];
    let mut next = s.clone();
    if sec != s.sec {
        if s.frames > 0 {
            lines.push(sec_line(s));
        }
        next = Stats { sec, ..Stats::default() };
    }
    next.frames += 1;
    next.ui_sum += ui_ms;
    next.ui_max = next.ui_max.max(ui_ms);
    if ui_ms > SLOW_MS {
        lines.push(format!("slow frame={frame} at={at_ms:.0} ui={ui_ms:.1} gap={gap_ms:.1}"));
    }
    if let Some(w) = waited.map(num) {
        next.wait_max = next.wait_max.max(w);
        if w > SLOW_MS {
            lines.push(format!("late frame={frame} at={at_ms:.0} waited={w:.1}"));
        }
    }
    (next, lines)
}

fn sec_line(s: &Stats) -> String {
    format!("sec t={} frames={} ui_sum={:.1} ui_max={:.1} wait_max={:.1}", s.sec, s.frames, s.ui_sum, s.ui_max, s.wait_max)
}

pub struct FrameLog {
    file: Option<std::fs::File>,
    stats: Stats,
    opened: Instant,
    last: Option<Instant>,
    waited: Option<f64>,
    all: bool,
}

impl FrameLog {
    pub fn from_env() -> FrameLog {
        let mut file = std::env::var("SCREW_FRAME_LOG").ok().filter(|p| !p.is_empty()).and_then(|p| std::fs::File::create(p).ok());
        if let Some(f) = file.as_mut() {
            let unix_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let _ = writeln!(f, "open unix_ms={unix_ms}");
        }
        ON.set(file.is_some());
        LOG_ON.store(file.is_some(), Ordering::Relaxed);
        FrameLog { file, stats: Stats::default(), opened: Instant::now(), last: None, waited: None, all: std::env::var_os("SCREW_FRAME_LOG_ALL").is_some() }
    }

    pub fn begin(&mut self) {
        if self.file.is_some() {
            self.waited = wait_ms(CHANGED_US.swap(0, Ordering::SeqCst), now_us());
        }
    }

    pub fn frame(&mut self, frame: u64, start: Instant) {
        let Some(file) = self.file.as_mut() else { return };
        let ms = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f64() * 1000.0;
        let gap = self.last.map_or(0.0, |l| ms(l, start));
        self.last = Some(start);
        let (at, ui) = (ms(self.opened, start), ms(start, Instant::now()));
        let (stats, lines) = note(&self.stats, frame, at, ui, gap, self.waited.take());
        self.stats = stats;
        if self.all {
            let _ = writeln!(file, "draw frame={frame} at={at:.1} ui={ui:.1}");
        }
        let parts = PARTS.with(|p| p.try_borrow_mut().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default());
        for l in lines {
            let tail = if l.starts_with("slow") { parts_text(&parts) } else { String::new() };
            let _ = writeln!(file, "{l}{tail}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_frame_makes_a_line_only_over_the_limit() {
        let (s, lines) = note(&Stats::default(), 7, 120.0, 50.0, 33.0, None);
        assert!(lines.is_empty(), "딱 50 ms 는 느린 화면이 아니다");
        assert_eq!(s, Stats { sec: 0, frames: 1, ui_sum: 50.0, ui_max: 50.0, wait_max: 0.0 });
        let (s, lines) = note(&s, 8, 170.0, 183.44, 216.0, None);
        assert_eq!(lines, vec!["slow frame=8 at=170 ui=183.4 gap=216.0".to_string()]);
        assert_eq!((s.frames, s.ui_max), (2, 183.44));
    }

    #[test]
    fn a_new_second_writes_the_last_one_and_starts_over() {
        let (s, _) = note(&Stats::default(), 1, 100.0, 3.0, 0.0, None);
        let (s, _) = note(&s, 2, 900.0, 5.5, 800.0, Some(4.04));
        let (s, lines) = note(&s, 3, 1001.0, 2.0, 101.0, None);
        assert_eq!(lines, vec!["sec t=0 frames=2 ui_sum=8.5 ui_max=5.5 wait_max=4.0".to_string()]);
        assert_eq!(s, Stats { sec: 1, frames: 1, ui_sum: 2.0, ui_max: 2.0, wait_max: 0.0 });
        let (s, lines) = note(&s, 4, 5200.0, 60.0, 4199.0, None);
        assert_eq!(lines, vec!["sec t=1 frames=1 ui_sum=2.0 ui_max=2.0 wait_max=0.0".to_string(), "slow frame=4 at=5200 ui=60.0 gap=4199.0".to_string()]);
        assert_eq!(s.sec, 5);
    }

    #[test]
    fn a_late_frame_makes_a_line_and_the_longest_wait_is_kept() {
        let (s, lines) = note(&Stats::default(), 1, 100.0, 2.0, 0.0, Some(50.0));
        assert!(lines.is_empty());
        let (s, lines) = note(&s, 2, 200.0, 2.0, 100.0, Some(12.5));
        assert!(lines.is_empty());
        assert_eq!(s.wait_max, 50.0);
        let (s, lines) = note(&s, 3, 990.0, 2.0, 790.0, Some(410.26));
        assert_eq!(lines, vec!["late frame=3 at=990 waited=410.3".to_string()]);
        assert_eq!(s.wait_max, 410.26);
        let (s, lines) = note(&s, 4, 995.0, 2.0, 5.0, Some(f64::NAN));
        assert!(lines.is_empty());
        assert_eq!(s.wait_max, 410.26);
    }

    #[test]
    fn wait_is_counted_from_the_change() {
        assert_eq!(wait_ms(0, 5_000), None, "기다리던 것이 없다");
        assert_eq!(wait_ms(2_000, 5_500), Some(3.5));
        assert_eq!(wait_ms(9_000, 5_000), Some(0.0), "시각이 거꾸로여도 음수가 아니다");
    }

    #[test]
    fn changed_is_kept_only_while_measuring_and_only_the_first() {
        LOG_ON.store(false, Ordering::Relaxed);
        CHANGED_US.store(0, Ordering::SeqCst);
        changed();
        assert_eq!(CHANGED_US.load(Ordering::SeqCst), 0, "꺼져 있으면 적지 않는다");
        LOG_ON.store(true, Ordering::Relaxed);
        changed();
        let first = CHANGED_US.load(Ordering::SeqCst);
        assert!(first > 0);
        std::thread::sleep(std::time::Duration::from_millis(2));
        changed();
        assert_eq!(CHANGED_US.load(Ordering::SeqCst), first, "먼저 온 것이 남는다 (가장 오래 기다린 것)");
        LOG_ON.store(false, Ordering::Relaxed);
        CHANGED_US.store(0, Ordering::SeqCst);
    }

    #[test]
    fn parts_add_up_by_name_and_small_ones_are_left_out() {
        assert_eq!(parts_text(&[]), "");
        assert_eq!(parts_text(&[("keys", 0.2), ("tab", 0.99)]), "", "1 ms 가 안 되면 적지 않는다");
        assert_eq!(parts_text(&[("tab", 60.04), ("keys", 0.2), ("row", 0.6), ("row", 0.6), ("bad", f64::NAN)]), " parts=tab:60.0,row:1.2");
    }

    #[test]
    fn part_gives_the_result_back_and_measures_only_when_on() {
        ON.set(false);
        assert_eq!(part("a", || 7), 7);
        assert!(PARTS.with(|p| p.borrow().is_empty()));
        ON.set(true);
        assert_eq!(part("b", || { std::thread::sleep(std::time::Duration::from_millis(3)); "x" }), "x");
        let got = PARTS.with(|p| std::mem::take(&mut *p.borrow_mut()));
        ON.set(false);
        assert_eq!(got.len(), 1);
        assert_eq!(got.first().map(|g| g.0), Some("b"));
        assert!(got.first().is_some_and(|g| g.1 >= 3.0), "{got:?}");
    }

    #[test]
    fn odd_numbers_do_not_break_it() {
        let (s, lines) = note(&Stats::default(), 1, f64::NAN, f64::INFINITY, -5.0, Some(f64::INFINITY));
        assert!(lines.is_empty(), "수가 아닌 값은 0 으로 본다");
        assert_eq!(s, Stats { sec: 0, frames: 1, ui_sum: 0.0, ui_max: 0.0, wait_max: 0.0 });
    }
}
