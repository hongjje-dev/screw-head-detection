//! 보드의 상태를 읽는다.
//! /proc, /sys, statvfs 에서 CPU, 메모리, 온도, NPU 사용률, 디스크의 남은 양을 읽는다.
//! Monitor 는 스레드로 돌며 값을 새로 고친다. 화면에 적을 글을 만드는 함수도 있다.

use crate::model::round_to;
use crate::settings::{Json, py_int_str};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub stat: PathBuf,
    pub meminfo: PathBuf,
    pub temp: PathBuf,
    pub npu_load: PathBuf,
    pub npu_distinct: usize,
    pub interval: Duration,
    pub times_keep: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            stat: "/proc/stat".into(),
            meminfo: "/proc/meminfo".into(),
            temp: "/sys/class/thermal/thermal_zone0/temp".into(),
            npu_load: "/sys/class/devfreq/fde40000.npu/load".into(),
            npu_distinct: 2,
            interval: Duration::from_secs(1),
            times_keep: 30,
        }
    }
}

pub type CpuTimes = Vec<(String, (i128, i128))>;

pub fn py_splitlines(s: &str) -> Vec<&str> {
    let is_break = |c: char| matches!(c, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let mut out = vec![];
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if is_break(c) {
            out.push(&s[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r' && it.peek().is_some_and(|&(_, n)| n == '\n') {
                it.next();
                end += 1;
            }
            start = end;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

pub fn py_split(s: &str) -> Vec<&str> {
    s.split(crate::settings::py_space).filter(|t| !t.is_empty()).collect()
}

fn py_int128(s: &str) -> Option<i128> {
    py_int_str(s)?.parse().ok()
}

pub fn cpu_times(text: Option<&str>) -> CpuTimes {
    let Some(text) = text else { return vec![] };
    let rows: Option<Vec<(String, (i128, i128))>> = py_splitlines(text)
        .into_iter()
        .map(py_split)
        .filter(|f| f.first().is_some_and(|n| n.starts_with("cpu")))
        .map(|f| {
            let v: Vec<i128> = f[1..f.len().min(9)].iter().map(|x| py_int128(x)).collect::<Option<_>>()?;
            let (idle, iowait) = (*v.get(3)?, *v.get(4)?);
            let total = v.iter().try_fold(0i128, |a, b| a.checked_add(*b))?;
            Some((f[0].to_string(), (idle.checked_add(iowait)?, total)))
        })
        .collect();
    rows.map(|rows| {
        rows.into_iter().fold(CpuTimes::new(), |mut out, (k, t)| {
            match out.iter_mut().find(|(n, _)| *n == k) {
                Some(slot) => slot.1 = t,
                None => out.push((k, t)),
            }
            out
        })
    })
    .unwrap_or_default()
}

fn lookup(t: &CpuTimes, k: &str) -> Option<(i128, i128)> {
    t.iter().find(|(n, _)| n == k).map(|(_, v)| *v)
}

pub fn cpu_percent(a: Option<(i128, i128)>, b: Option<(i128, i128)>) -> Option<f64> {
    let (a, b) = (a?, b?);
    if b.1 <= a.1 {
        return None;
    }
    let busy = 100.0 * (1.0 - b.0.checked_sub(a.0)? as f64 / b.1.checked_sub(a.1)? as f64);
    let clamped = if busy > 0.0 { busy } else { 0.0 };
    Some(round_to(if clamped < 100.0 { clamped } else { 100.0 }, 1))
}

fn py_round(v: f64) -> i64 {
    v.round_ties_even() as i64
}

pub fn memory(text: Option<&str>) -> (Option<i64>, Option<i64>) {
    let parse = |text: &str| -> Option<(i64, i64)> {
        let kb: Vec<(&str, i128)> = py_splitlines(text)
            .into_iter()
            .filter(|ln| ln.contains(':'))
            .map(|ln| Some((ln.split(':').next().unwrap_or(""), py_int128(py_split(ln).get(1)?)?)))
            .collect::<Option<_>>()?;
        let get = |k: &str| kb.iter().rev().find(|(n, _)| *n == k).map(|(_, v)| *v);
        let (total, avail) = (get("MemTotal")?, get("MemAvailable")?);
        Some((py_round(total.checked_sub(avail)? as f64 / 1024.0), py_round(total as f64 / 1024.0)))
    };
    match text.and_then(parse) {
        Some((u, t)) => (Some(u), Some(t)),
        None => (None, None),
    }
}

pub fn temperature(text: Option<&str>) -> Option<f64> {
    let v = py_int128(crate::settings::py_strip(text?))?;
    Some(round_to(v as f64 / 1000.0, 1))
}

pub fn npu_load(text: Option<&str>) -> Option<i64> {
    let head = crate::settings::py_strip(text?).split('@').next().unwrap_or("");
    let v = py_int128(head.trim_end_matches('%'))?;
    (0..=100).contains(&v).then_some(v as i64)
}

pub fn disk_gb(free_bytes: u64, total_bytes: u64) -> (f64, f64) {
    let gb = |b: u64| round_to(b as f64 / 1073741824.0, 1);
    (gb(free_bytes), gb(total_bytes))
}

fn py_parent(p: &Path) -> PathBuf {
    match p.parent() {
        Some(q) if q.as_os_str().is_empty() => PathBuf::from("."),
        Some(q) => q.to_path_buf(),
        None if p.has_root() => p.to_path_buf(),
        None => PathBuf::from("."),
    }
}

pub fn disk_probe(path: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let mut p = if path.as_os_str().is_empty() { PathBuf::from(".") } else { path.to_path_buf() };
    while !exists(&p) && p != py_parent(&p) {
        p = py_parent(&p);
    }
    p
}

pub fn core_order(now: &CpuTimes) -> Vec<String> {
    let key = |k: &str| -> (usize, String) {
        let tail = k.get(3..).unwrap_or("");
        if !tail.is_empty() && tail.bytes().all(|c| c.is_ascii_digit()) {
            let d = tail.trim_start_matches('0');
            (d.len(), d.to_string())
        } else {
            (0, String::new())
        }
    };
    let mut cores: Vec<&String> = now.iter().map(|(k, _)| k).filter(|k| *k != "cpu").collect();
    cores.sort_by_cached_key(|k| key(k));
    cores.into_iter().cloned().collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Sys {
    pub cpu: Option<f64>,
    pub cores: Vec<Option<f64>>,
    pub mem_used: Option<i64>,
    pub mem_total: Option<i64>,
    pub temp: Option<f64>,
    pub disk_free: Option<f64>,
    pub disk_total: Option<f64>,
    pub npu: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings {
    pub stat: Option<String>,
    pub meminfo: Option<String>,
    pub temp: Option<String>,
    pub npu: Option<String>,
    pub disk: Option<(u64, u64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonState {
    pub prev: CpuTimes,
    pub npu_seen: BTreeSet<i64>,
}

impl MonState {
    pub fn start(stat: Option<&str>) -> MonState {
        MonState { prev: cpu_times(stat), npu_seen: BTreeSet::new() }
    }
}

pub fn measure(p: &Params, st: &MonState, r: &Readings) -> (Sys, MonState) {
    let now = cpu_times(r.stat.as_deref());
    let (mem_used, mem_total) = memory(r.meminfo.as_deref());
    let (disk_free, disk_total) = match r.disk.map(|(f, t)| disk_gb(f, t)) {
        Some((f, t)) => (Some(f), Some(t)),
        None => (None, None),
    };
    let npu = npu_load(r.npu.as_deref());
    let npu_seen: BTreeSet<i64> = st.npu_seen.iter().copied().chain(npu).collect();
    let sys = Sys {
        cpu: cpu_percent(lookup(&st.prev, "cpu"), lookup(&now, "cpu")),
        cores: core_order(&now).iter().map(|k| cpu_percent(lookup(&st.prev, k), lookup(&now, k))).collect(),
        mem_used,
        mem_total,
        temp: temperature(r.temp.as_deref()),
        disk_free,
        disk_total,
        npu: npu.filter(|_| npu_seen.len() >= p.npu_distinct),
    };
    let prev = if now.is_empty() { st.prev.clone() } else { now };
    (sys, MonState { prev, npu_seen })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Time {
    pub ms: f64,
    pub angle_ms: f64,
}

pub fn push_time(times: &[Time], t: Time, keep: usize) -> Vec<Time> {
    let all: Vec<Time> = times.iter().copied().chain(std::iter::once(t)).collect();
    all[all.len().saturating_sub(keep)..].to_vec()
}

fn time_value(v: Option<&Json>) -> f64 {
    let x = v.map_or(0.0, js_number);
    if x == 0.0 || x.is_nan() { 0.0 } else { x }
}

pub fn js_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}')
        || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

pub fn js_number_str(s: &str) -> f64 {
    let s = s.trim_matches(js_space);
    if s.is_empty() {
        return 0.0;
    }
    let radix = match s.get(..2) {
        Some("0x" | "0X") => 16,
        Some("0o" | "0O") => 8,
        Some("0b" | "0B") => 2,
        _ => 10,
    };
    if radix != 10 {
        let digits = &s[2..];
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return f64::NAN;
        }
        return u128::from_str_radix(digits, radix)
            .map_or_else(|_| digits.chars().fold(0.0, |a, c| a * radix as f64 + c.to_digit(radix).unwrap_or(0) as f64), |v| v as f64);
    }
    let (neg, body) = match s.as_bytes()[0] {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let v = if body == "Infinity" {
        f64::INFINITY
    } else {
        let (mant, exp) = body.split_once(['e', 'E']).map_or((body, None), |(m, e)| (m, Some(e)));
        let (int, frac) = mant.split_once('.').map_or((mant, None), |(i, f)| (i, Some(f)));
        let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        let mant_ok = digits(int) && frac.is_none_or(digits) && !(int.is_empty() && frac.is_none_or(str::is_empty));
        let exp_ok = exp.is_none_or(|e| {
            let e = e.strip_prefix(['+', '-']).unwrap_or(e);
            !e.is_empty() && digits(e)
        });
        if !(mant_ok && exp_ok) {
            return f64::NAN;
        }
        body.parse::<f64>().unwrap_or(f64::NAN)
    };
    if neg { -v } else { v }
}

pub fn js_number(v: &Json) -> f64 {
    match v {
        Json::Null => 0.0,
        Json::Bool(b) => f64::from(u8::from(*b)),
        Json::Int(t) => t.parse().unwrap_or(f64::NAN),
        Json::Float(f) => *f,
        Json::Str(s) => js_number_str(s),
        Json::List(items) => match items.as_slice() {
            [] => 0.0,
            [Json::Null] => 0.0,
            [Json::Bool(_) | Json::Dict(_)] => f64::NAN,
            [one] => js_number(one),
            _ => f64::NAN,
        },
        Json::Dict(_) => f64::NAN,
    }
}

pub fn times_from_items(items: &[Json], keep: usize) -> Vec<Time> {
    items.iter().take(keep).rev().map(|it| Time { ms: time_value(it.get("ms")), angle_ms: time_value(it.get("angle_ms")) }).collect()
}

pub fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

pub fn js_to_fixed(x: f64, d: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return js_int(x);
    }
    let a = x.abs();
    let exact = format!("{a:.1100}");
    let frac = exact.split_once('.').map_or("", |(_, f)| f);
    let tie = frac.get(d..d + 1) == Some("5") && frac.get(d + 1..).is_some_and(|rest| rest.bytes().all(|c| c == b'0'));
    let s = if tie { format!("{:.*}", d, a + 0.5 * 10f64.powi(-(d as i32))) } else { format!("{a:.*}", d) };
    if x < 0.0 { format!("-{s}") } else { s }
}

fn is_num(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite())
}

pub fn cpu_text(cpu: Option<f64>) -> (String, &'static str) {
    match is_num(cpu) {
        Some(c) => (js_to_fixed(c, 0), "%"),
        None => ("-".into(), ""),
    }
}

pub fn mem_text(used: Option<i64>, total: Option<i64>) -> (String, Option<f64>) {
    match (used, total) {
        (Some(u), Some(t)) => (format!("{} / {} GB", js_to_fixed(u as f64 / 1024.0, 1), js_to_fixed(t as f64 / 1024.0, 1)), (t != 0).then(|| u as f64 / t as f64 * 100.0)),
        _ => ("-".into(), None),
    }
}

pub fn temp_text(temp: Option<f64>) -> String {
    is_num(temp).map_or_else(|| "-".into(), |t| format!("{} °C", js_to_fixed(t, 1)))
}

pub fn npu_text(npu: Option<i64>) -> Option<String> {
    npu.map(|n| format!("{n} %"))
}

pub fn disk_text(free: Option<f64>, total: Option<f64>) -> String {
    match is_num(free) {
        Some(f) => format!("{} GB", js_to_fixed(f, 1)) + &is_num(total).map_or_else(String::new, |t| format!(" (전체 {} GB)", js_to_fixed(t, 1))),
        None => "-".into(),
    }
}

pub fn disk_space(free: Option<f64>, total: Option<f64>) -> (String, f64) {
    match (is_num(free), is_num(total).filter(|t| *t > 0.0)) {
        (Some(f), Some(t)) => {
            let used = (t - f).max(0.0);
            (format!("{} / {} GB · 남음 {} GB", js_to_fixed(used, 1), js_to_fixed(t, 1), js_to_fixed(f, 1)), (used / t * 100.0).clamp(0.0, 100.0))
        }
        (Some(f), None) => (format!("남음 {} GB", js_to_fixed(f, 1)), 0.0),
        _ => ("-".into(), 0.0),
    }
}

pub fn fmt_mb(mb: Option<f64>) -> String {
    match is_num(mb) {
        None => "-".into(),
        Some(m) if m >= 1000.0 => format!("{} GB", js_to_fixed(m / 1024.0, 1)),
        Some(m) => format!("{} MB", js_to_fixed(m, if m < 100.0 { 1 } else { 0 })),
    }
}

pub fn storage_text(used_mb: Option<f64>, limit_mb: Option<f64>) -> (String, Option<f64>) {
    match is_num(used_mb) {
        Some(u) => {
            let lim = limit_mb.filter(|l| *l != 0.0 && !l.is_nan());
            (format!("{} / {}", fmt_mb(Some(u)), lim.map_or_else(|| "한도 없음".into(), |l| fmt_mb(Some(l)))), lim.map(|l| u / l * 100.0))
        }
        None => ("-".into(), None),
    }
}

pub fn duration_text(sec: f64) -> String {
    let s = sec.floor();
    let (d, h, m) = ((s / 86400.0).floor(), ((s % 86400.0) / 3600.0).floor(), ((s % 3600.0) / 60.0).floor());
    let truthy = |v: f64| v != 0.0 && !v.is_nan();
    if truthy(d) {
        format!("{}일 {}시간", js_int(d), js_int(h))
    } else if truthy(h) {
        format!("{}시간 {}분", js_int(h), js_int(m))
    } else if truthy(m) {
        format!("{}분", js_int(m))
    } else {
        format!("{}초", js_int(s))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimesPanel {
    pub all: String,
    pub det: String,
    pub ang: String,
    pub bars: (f64, f64),
    pub totals: Vec<f64>,
    pub caption: String,
}

fn or0(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v }
}

fn js_int(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if v.abs() >= 1e21 {
        let e = format!("{v:e}");
        return e.replacen('e', "e+", 1);
    }
    format!("{}", if v == 0.0 { 0.0 } else { v })
}

pub fn times_panel(times: &[Time], live: bool) -> TimesPanel {
    let last = times.last();
    let (det, ang) = last.map_or((0.0, 0.0), |t| (or0(t.ms), or0(t.angle_ms)));
    let all = det + ang;
    let pct = |v: f64| if all != 0.0 && !all.is_nan() { v / all * 100.0 } else { 0.0 };
    let totals: Vec<f64> = times.iter().map(|t| or0(t.ms) + or0(t.angle_ms)).collect();
    let totals = totals[totals.len().saturating_sub(30)..].to_vec();
    let top = totals.iter().copied().fold(f64::NEG_INFINITY, |a, b| if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) });
    let head = if totals.is_empty() { "최근 30번".to_string() } else { format!("최근 {}번 · 최대 {} ms", totals.len(), js_int(js_round(top))) };
    let fps = if live && all != 0.0 && !all.is_nan() { format!(" · 초당 약 {}장", js_to_fixed(1000.0 / all, 1)) } else { String::new() };
    TimesPanel {
        all: last.map_or_else(|| "-".into(), |_| js_int(js_round(all))),
        det: last.map_or_else(|| "-".into(), |_| format!("{} ms", js_int(js_round(det)))),
        ang: last.map_or_else(|| "-".into(), |_| format!("{} ms", js_int(js_round(ang)))),
        bars: (pct(det), pct(ang)),
        totals,
        caption: head + &fps,
    }
}

fn read_text(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

pub fn statvfs_bytes(path: &Path) -> Option<(u64, u64)> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let f = st.f_frsize as u64;
    Some((st.f_bavail as u64 * f, st.f_blocks as u64 * f))
}

pub fn read_now(p: &Params, disk_path: &Path) -> Readings {
    Readings {
        stat: read_text(&p.stat),
        meminfo: read_text(&p.meminfo),
        temp: read_text(&p.temp),
        npu: read_text(&p.npu_load),
        disk: statvfs_bytes(&disk_probe(disk_path, Path::exists)),
    }
}

pub struct Monitor {
    data: Arc<Mutex<Sys>>,
    disk: Arc<Mutex<PathBuf>>,
    t0: Instant,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    pub fn start(disk_path: &Path) -> Monitor {
        Self::start_with(disk_path, Params::default())
    }

    pub fn start_with(disk_path: &Path, p: Params) -> Monitor {
        let t0 = Instant::now();
        let first = MonState::start(read_text(&p.stat).as_deref());
        let (sys, st) = measure(&p, &first, &read_now(&p, disk_path));
        let data = Arc::new(Mutex::new(sys));
        let (tx, rx): (Sender<()>, Receiver<()>) = channel();
        let shared = Arc::clone(&data);
        let disk = Arc::new(Mutex::new(disk_path.to_path_buf()));
        let disk_now = Arc::clone(&disk);
        let thread = std::thread::Builder::new()
            .name("sysmon".into())
            .spawn(move || {
                let mut st = st;
                while let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(p.interval) {
                    let disk_path = disk_now.lock().map(|g| g.clone()).unwrap_or_else(|e| e.into_inner().clone());
                    let (sys, next) = measure(&p, &st, &read_now(&p, &disk_path));
                    st = next;
                    if let Ok(mut g) = shared.lock() {
                        *g = sys;
                    }
                }
            })
            .ok();
        Monitor { data, disk, t0, stop: Some(tx), thread }
    }

    pub fn set_disk(&self, path: &Path) {
        let mut g = self.disk.lock().unwrap_or_else(|e| e.into_inner());
        *g = path.to_path_buf();
    }

    pub fn disk_path(&self) -> PathBuf {
        self.disk.lock().map(|g| g.clone()).unwrap_or_else(|e| e.into_inner().clone())
    }

    pub fn read(&self) -> (Sys, u64) {
        let sys = self.data.lock().map(|g| g.clone()).unwrap_or_default();
        (sys, self.t0.elapsed().as_secs())
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  10 0 10 70 10 0 0 0 0 0\ncpu1 5 0 5 30 5 0 0 0\ncpu0 5 0 5 40 5 0 0 0\nintr 1 2 3\n";
    const STAT2: &str = "cpu  20 0 20 140 20 0 0 0 0 0\ncpu1 5 0 5 30 5 0 0 0\ncpu0 15 0 5 40 5 0 0 0\n";

    #[test]
    fn cpu_times_sums_first_eight_and_idle_plus_iowait() {
        let t = cpu_times(Some(STAT));
        assert_eq!(t, vec![("cpu".to_string(), (80, 100)), ("cpu1".to_string(), (35, 45)), ("cpu0".to_string(), (45, 55))]);
        assert_eq!(cpu_times(Some("cpu 1 2 3 4 5 6 7 8 9 10 11")), vec![("cpu".to_string(), (9, 36))], "9번째부터는 더하지 않는다");
    }

    #[test]
    fn cpu_times_fails_whole_text_like_python() {
        assert!(cpu_times(Some("cpu 1 2 3 4 5\ncpu0 1 2 3\n")).is_empty(), "칸이 모자란 줄 하나로 전체를 버린다");
        assert!(cpu_times(Some("cpu 1 2 x 4 5")).is_empty());
        assert!(cpu_times(None).is_empty());
        let huge = format!("cpu {0} {0} {0} {0} {0}", "9".repeat(38));
        assert!(cpu_times(Some(&huge)).is_empty(), "i128 을 넘는 합은 못 읽은 것으로");
        assert_eq!(cpu_times(Some("cpu 1 2 3 4 5\ncpu 1 1 1 1 1")), vec![("cpu".to_string(), (2, 5))], "같은 이름은 나중 값");
    }

    #[test]
    fn cpu_percent_rounds_and_clamps() {
        assert_eq!(cpu_percent(Some((80, 100)), Some((150, 200))), Some(30.0));
        assert_eq!(cpu_percent(Some((0, 0)), Some((1, 3))), Some(66.7));
        assert_eq!(cpu_percent(Some((0, 0)), Some((5, 3))), Some(0.0), "쉰 시간이 더 늘면 0");
        assert_eq!(cpu_percent(Some((0, 0)), Some((-5, 3))), Some(100.0));
        assert_eq!(cpu_percent(Some((0, 10)), Some((0, 10))), None);
        assert_eq!(cpu_percent(None, Some((0, 10))), None);
        assert_eq!(cpu_percent(Some((i128::MIN, 0)), Some((i128::MAX, 10))), None, "넘치면 None (멈추지 않는다)");
    }

    #[test]
    fn memory_uses_mem_available() {
        let t = "MemTotal:        4096400 kB\nMemFree: 1 kB\nMemAvailable:    1024100 kB\n";
        assert_eq!(memory(Some(t)), (Some(3000), Some(4000)));
        assert_eq!(memory(Some("MemTotal: 1024 kB\n")), (None, None));
        assert_eq!(memory(Some("MemTotal: 1024 kB\nBad:\nMemAvailable: 0 kB")), (None, None), "값 없는 줄은 전체 실패");
        assert_eq!(memory(Some("MemTotal: 1536 kB\nMemAvailable: 0 kB")), (Some(2), Some(2)), "1.5 → 2 (짝수 쪽)");
        assert_eq!(memory(Some("MemTotal: 2560 kB\nMemAvailable: 0 kB")), (Some(2), Some(2)), "2.5 → 2 (짝수 쪽)");
    }

    #[test]
    fn temperature_and_npu() {
        assert_eq!(temperature(Some("43125\n")), Some(43.1));
        assert_eq!(temperature(Some("-5050")), Some(-5.0), "-5.05 는 2진수로 -5.0499.. 라 -5.0");
        assert_eq!(temperature(Some("x")), None);
        assert_eq!(temperature(None), None);
        assert_eq!(npu_load(Some("100@600000000Hz\n")), Some(100));
        assert_eq!(npu_load(Some("37%@1Hz")), Some(37));
        assert_eq!(npu_load(Some(" 7 ")), Some(7));
        assert_eq!(npu_load(Some("101@1")), None);
        assert_eq!(npu_load(Some("-1")), None);
        assert_eq!(npu_load(Some("")), None);
    }

    #[test]
    fn disk_gb_rounds_to_tenth() {
        assert_eq!(disk_gb(1073741824 * 3 / 2, 1073741824 * 30), (1.5, 30.0));
        assert_eq!(disk_gb(0, 0), (0.0, 0.0));
    }

    #[test]
    fn disk_probe_climbs_to_existing_parent() {
        let exists = |p: &Path| p == Path::new("/opt");
        assert_eq!(disk_probe(Path::new("/opt/x/records"), exists), PathBuf::from("/opt"));
        assert_eq!(disk_probe(Path::new("/nope/a"), |_| false), PathBuf::from("/"));
        assert_eq!(disk_probe(Path::new("rel/a"), |_| false), PathBuf::from("."));
    }

    #[test]
    fn core_order_numeric_not_text() {
        let t: CpuTimes = ["cpu", "cpu10", "cpu2", "cpux", "cpu1"].iter().map(|k| (k.to_string(), (0, 0))).collect();
        assert_eq!(core_order(&t), vec!["cpux", "cpu1", "cpu2", "cpu10"], "번호 없는 것은 0");
    }

    #[test]
    fn measure_keeps_prev_when_stat_unreadable_and_hides_constant_npu() {
        let p = Params::default();
        let st = MonState::start(Some(STAT));
        let r = Readings { stat: Some(STAT2.into()), npu: Some("100@1".into()), disk: Some((0, 1073741824)), ..Default::default() };
        let (sys, st2) = measure(&p, &st, &r);
        assert_eq!(sys.cpu, Some(20.0), "쉰 시간 80 / 전체 100 늘어남");
        assert_eq!(sys.cores, vec![Some(100.0), None], "cpu0 는 쉬지 않음, cpu1 은 그대로라 None");
        assert_eq!(sys.npu, None, "한 가지 값만 보였다");
        assert_eq!((sys.disk_free, sys.disk_total), (Some(0.0), Some(1.0)));
        assert_eq!(sys.mem_used, None);
        let (sys3, st3) = measure(&p, &st2, &Readings { stat: None, npu: Some("37@1".into()), ..Default::default() });
        assert_eq!(sys3.npu, Some(37), "두 가지가 보인 뒤부터");
        assert_eq!(sys3.cpu, None);
        assert_eq!(st3.prev, st2.prev, "못 읽으면 앞 값 그대로");
        let v = serde_json::to_value(&sys3).unwrap();
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 8);
    }

    #[test]
    fn push_time_keeps_last_n() {
        let t = |m: f64| Time { ms: m, angle_ms: 0.0 };
        let v = (0..5).fold(vec![], |acc, i| push_time(&acc, t(i as f64), 3));
        assert_eq!(v, vec![t(2.0), t(3.0), t(4.0)]);
    }

    #[test]
    fn times_from_items_newest_first_input() {
        let items = crate::settings::parse_json(r#"[{"ms": 3, "angle_ms": 1}, {"ms": null}, {"ms": "x", "angle_ms": 2.5}, {"ms": 9}]"#).unwrap();
        let Json::List(items) = items else { panic!() };
        let v = times_from_items(&items, 3);
        assert_eq!(v, vec![Time { ms: 0.0, angle_ms: 2.5 }, Time { ms: 0.0, angle_ms: 0.0 }, Time { ms: 3.0, angle_ms: 1.0 }]);
        let Json::List(items) = crate::settings::parse_json(r#"[{"ms": "12.5", "angle_ms": " 3 "}, {"ms": true, "angle_ms": -0.0}]"#).unwrap() else { panic!() };
        assert_eq!(times_from_items(&items, 5), vec![Time { ms: 1.0, angle_ms: 0.0 }, Time { ms: 12.5, angle_ms: 3.0 }]);
        let p = times_panel(&times_from_items(&items[..1], 5), false);
        assert_eq!(p.all, "16");
        let inf = times_panel(&[Time { ms: f64::INFINITY, angle_ms: 0.0 }], false);
        assert_eq!((inf.all.as_str(), inf.caption.as_str()), ("Infinity", "최근 1번 · 최대 Infinity ms"));
    }

    #[test]
    fn js_number_like_javascript() {
        assert_eq!(js_number_str(" 12.5\n"), 12.5);
        assert_eq!(js_number_str(""), 0.0);
        assert_eq!(js_number_str("\u{a0}\u{feff}"), 0.0);
        assert_eq!(js_number_str("1e3"), 1000.0);
        assert_eq!(js_number_str(".5"), 0.5);
        assert_eq!(js_number_str("5."), 5.0);
        assert_eq!(js_number_str("-Infinity"), f64::NEG_INFINITY);
        assert_eq!(js_number_str("0x1F"), 31.0);
        assert_eq!(js_number_str("0b101"), 5.0);
        assert_eq!(js_number_str("1e400"), f64::INFINITY);
        for bad in ["inf", "NaN", "infinity", ".", "1_000", "-0x10", "1e", "e5", "12px", "0x", "1.2.3", "+-1"] {
            assert!(js_number_str(bad).is_nan(), "{bad}");
        }
        let j = |t: &str| crate::settings::parse_json(t).unwrap();
        assert_eq!(js_number(&j("true")), 1.0);
        assert_eq!(js_number(&j("null")), 0.0);
        assert_eq!(js_number(&j("[]")), 0.0);
        assert_eq!(js_number(&j("[\"7\"]")), 7.0);
        assert_eq!(js_number(&j("[[8]]")), 8.0);
        assert!(js_number(&j("[1, 2]")).is_nan());
        assert!(js_number(&j("[true]")).is_nan());
        assert!(js_number(&j("{}")).is_nan());
        assert_eq!(js_number(&j("9007199254740993")), 9007199254740992.0);
    }

    #[test]
    fn js_int_text_like_javascript_string() {
        assert_eq!(js_int(-0.0), "0");
        assert_eq!(js_int(185.0), "185");
        assert_eq!(js_int(1e20), "100000000000000000000");
        assert_eq!(js_int(1e21), "1e+21");
        assert_eq!(js_int(-1.5e21), "-1.5e+21");
        assert_eq!(js_int(f64::INFINITY), "Infinity");
        assert_eq!(js_int(f64::NAN), "NaN");
        assert_eq!(js_to_fixed(1e21, 1), "1e+21");
        assert_eq!(js_to_fixed(-2e22, 0), "-2e+22");
    }

    #[test]
    fn js_round_and_to_fixed() {
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_to_fixed(0.25, 1), "0.3", "딱 반은 위로 (Rust 는 0.2)");
        assert_eq!(js_to_fixed(-0.25, 1), "-0.3");
        assert_eq!(js_to_fixed(0.35, 1), "0.3", "0.35 는 2진수로 0.34999..");
        assert_eq!(js_to_fixed(2.5, 0), "3");
        assert_eq!(js_to_fixed(-0.04, 1), "-0.0");
        assert_eq!(js_to_fixed(-0.0, 1), "0.0");
        assert_eq!(js_to_fixed(1.005, 2), "1.00");
    }

    #[test]
    fn panel_texts() {
        assert_eq!(cpu_text(Some(37.4)), ("37".into(), "%"));
        assert_eq!(cpu_text(None), ("-".into(), ""));
        assert_eq!(mem_text(Some(3000), Some(4000)), ("2.9 / 3.9 GB".into(), Some(3000.0 / 4000.0 * 100.0)));
        assert_eq!(mem_text(Some(1), Some(0)).1, None);
        assert_eq!(temp_text(Some(43.1)), "43.1 °C");
        assert_eq!(temp_text(None), "-");
        assert_eq!(npu_text(Some(37)).as_deref(), Some("37 %"));
        assert_eq!(disk_text(Some(20.45), Some(30.0)), "20.4 GB (전체 30.0 GB)");
        assert_eq!(disk_text(Some(1.0), None), "1.0 GB");
        assert_eq!(fmt_mb(Some(99.95)), "100.0 MB");
        assert_eq!(fmt_mb(Some(150.5)), "151 MB");
        assert_eq!(fmt_mb(Some(3072.0)), "3.0 GB");
        assert_eq!(storage_text(Some(50.0), Some(0.0)), ("50.0 MB / 한도 없음".into(), None));
        assert_eq!(storage_text(Some(512.0), Some(1024.0)), ("512 MB / 1.0 GB".into(), Some(50.0)));
        assert_eq!(duration_text(59.9), "59초");
        assert_eq!(duration_text(3660.0), "1시간 1분");
        assert_eq!(duration_text(90061.0), "1일 1시간");
        assert_eq!(duration_text(120.0), "2분");
        assert_eq!(duration_text(f64::NAN), "NaN초", "자바스크립트: NaN 은 거짓");
        assert_eq!(duration_text(-0.5), "-1일 -1시간", "자바스크립트 % 처럼 음수 나머지");
    }

    #[test]
    fn times_panel_like_render_times() {
        let empty = times_panel(&[], true);
        assert_eq!((empty.all.as_str(), empty.caption.as_str()), ("-", "최근 30번"));
        let ts: Vec<Time> = (0..35).map(|i| Time { ms: 100.0 + i as f64, angle_ms: 50.5 }).collect();
        let p = times_panel(&ts, true);
        assert_eq!(p.totals.len(), 30);
        assert_eq!(p.all, "185", "134 + 50.5 = 184.5 → 185");
        assert_eq!((p.det.as_str(), p.ang.as_str()), ("134 ms", "51 ms"));
        assert_eq!(p.caption, "최근 30번 · 최대 185 ms · 초당 약 5.4장");
        assert_eq!(times_panel(&ts, false).caption, "최근 30번 · 최대 185 ms");
        let z = times_panel(&[Time { ms: f64::NAN, angle_ms: 0.0 }], true);
        assert_eq!((z.all.as_str(), z.bars), ("0", (0.0, 0.0)));
    }
}
