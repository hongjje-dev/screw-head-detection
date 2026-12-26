//! 카메라, 사진 폴더, 영상에서 화면을 받는 스레드.
//! 입력: 소스 글자(auto, 번호, 주소, basler, aravis, 폴더). 출력: 최신 화면 한 장과 번호, 상태 글.
//! 1) 소스 글자를 풀어 어떤 방법으로 열지 정한다.
//! 2) 열고 계속 읽으며 최신 한 장만 보관한다.
//! 3) 끊기면 잠시 뒤 다시 연다. 끊긴 단계(Loss)를 화면에 알린다.
//! 4) 멈춘 Basler 카메라는 시간과 횟수의 제한 안에서 전원을 다시 켜 달라는 요청 파일을 쓴다.
//! 5) 요청 방식(basler:req)은 앞 화면이 그려진 뒤에 다음 장을 달라고 한다.
//! 6) 튜닝 값은 화면 사이에 걸고, 사진 크기가 바뀌면 다시 연다.
//! 7) 따로 도는 스레드가 밝기, 초점(라플라시안 분산), 초당 장수를 측정한다.
//! 8) 주소에서 비밀번호로 보이는 곳(첫 : 부터 마지막 @ 까지, pwd= 나 token= 같은 칸의 값)은 화면과 기록에 *** 로 적는다(shown_source).
//! 여는 데는 원래 글자를 쓴다. 이 모양이 아닌 비밀 값은 그대로 보인다.
//! 사진 파일은 JPEG, EXIF, XMP 의 방향을 읽어 바로 세운다.
//! OpenCV 와 pylon 은 Frames 트레잇 뒤에 있다.

use crate::cv::Image;
use crate::tuning::{self, FVal, Knobs, OpenOver, Reading, Tick, Tuner, Tuning};
use serde_json::Value;
use std::collections::VecDeque;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_uchar, c_void};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const IMG_EXT: [&str; 4] = [".jpg", ".jpeg", ".png", ".bmp"];

pub const CONNECTING: &str = "연결 중";

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub folder_interval: Duration,
    pub size: (u32, u32),
    pub retry: Duration,
    pub reopen_camera: Duration,
    pub reopen_file: Duration,
    pub default_fps: f64,
    pub buffer_size: i32,
    pub draw_wait: Duration,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            folder_interval: Duration::from_secs(3),
            size: (1920, 1080),
            retry: Duration::from_secs(2),
            reopen_camera: Duration::from_secs(1),
            reopen_file: Duration::from_millis(500),
            default_fps: 30.0,
            buffer_size: 1,
            draw_wait: Duration::from_millis(500),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    Dir,
    File,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Auto,
    Device(u32),
    Stream(String),
    Basler(u32, Option<Roi>),
    Aravis(u32),
    BaslerReq(Option<u32>, Option<Roi>),
    Folder(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub source: Source,
    pub raw: String,
    pub file: bool,
}

impl Plan {
    pub fn still(&self) -> bool {
        matches!(self.source, Source::Folder(_))
    }

    pub fn request(&self) -> bool {
        matches!(self.source, Source::BaslerReq(..))
    }
}

pub fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

pub fn parse_source(raw: &str, kind: PathKind) -> Result<Plan, String> {
    let plan = |source| Ok(Plan { source, raw: raw.to_string(), file: kind == PathKind::File });
    match kind {
        PathKind::Dir => Ok(Plan { source: Source::Folder(PathBuf::from(if raw.is_empty() { "." } else { raw })), raw: raw.to_string(), file: false }),
        _ if raw == "auto" => plan(Source::Auto),
        _ if let Some(source) = basler_source(raw) => plan(source?),
        _ if let Some(fps) = aravis_fps(raw) => plan(Source::Aravis(fps?)),
        _ if is_digits(raw) => plan(Source::Device(device_number(raw)? as u32)),
        _ => plan(Source::Stream(raw.to_string())),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Index(i32),
    Url(String),
    Bayer(String),
    Pylon(u32, Option<Roi>),
    PylonReq { cap: Option<u32>, roi: Option<Roi> },
}

pub const BASLER_FPS: u32 = 5;
pub const BASLER_FPS_MAX: u32 = 30;

pub const BASLER_SENSOR_W: u32 = 2064;
pub const BASLER_SENSOR_H: u32 = 1552;
pub const BASLER_ROI_MIN: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Roi {
    pub w: u32,
    pub h: u32,
}

impl Roi {
    pub fn ok(&self) -> bool {
        (BASLER_ROI_MIN..=BASLER_SENSOR_W).contains(&self.w) && (BASLER_ROI_MIN..=BASLER_SENSOR_H).contains(&self.h) && self.w % 2 == 0 && self.h % 2 == 0
    }
}

pub fn parse_roi(size: &str, raw: &str) -> Result<Roi, String> {
    let shape = || format!("Basler 카메라에서 잘라 받을 크기는 \"@가로x세로\" (예: @1600x1216) 로 적어야 합니다: {raw}");
    let (w, h) = size.split_once('x').filter(|(w, h)| is_digits(w) && is_digits(h)).ok_or_else(shape)?;
    let range = || format!("Basler 카메라에서 잘라 받을 크기는 가로 {BASLER_ROI_MIN} ~ {BASLER_SENSOR_W}, 세로 {BASLER_ROI_MIN} ~ {BASLER_SENSOR_H} 의 짝수여야 합니다: {raw}");
    let roi = Roi { w: w.parse().map_err(|_| range())?, h: h.parse().map_err(|_| range())? };
    if roi.ok() { Ok(roi) } else { Err(range()) }
}

pub fn basler_source(raw: &str) -> Option<Result<Source, String>> {
    let (word, size) = match raw.split_once('@') {
        Some((word, size)) => (word, Some(size)),
        None => (raw, None),
    };
    let roi = || size.map(|s| parse_roi(s, raw)).transpose();
    if let Some(cap) = req_cap(word, raw) {
        return Some(cap.and_then(|cap| Ok(Source::BaslerReq(cap, roi()?))));
    }
    let fps = word_fps(word, "basler", raw)?;
    Some(fps.and_then(|fps| Ok(Source::Basler(fps, roi()?))))
}

pub fn basler_fps(raw: &str) -> Option<Result<u32, String>> {
    word_fps(raw, "basler", raw)
}

pub fn aravis_fps(raw: &str) -> Option<Result<u32, String>> {
    word_fps(raw, "aravis", raw)
}

pub fn basler_req(raw: &str) -> Option<Result<Option<u32>, String>> {
    req_cap(raw, raw)
}

fn req_cap(word: &str, raw: &str) -> Option<Result<Option<u32>, String>> {
    let rest = word.strip_prefix("basler:req")?;
    if rest.is_empty() {
        return Some(Ok(None));
    }
    let bad = || Err(format!("Basler 요청 모드의 1초 요청 수는 1 ~ {BASLER_FPS_MAX} 이어야 합니다: {raw}"));
    let Some(n) = rest.strip_prefix(':') else { return Some(bad()) };
    Some(match n.parse::<u32>() {
        Ok(f) if (1..=BASLER_FPS_MAX).contains(&f) && is_digits(n) => Ok(Some(f)),
        _ => bad(),
    })
}

fn word_fps(word_part: &str, name: &str, raw: &str) -> Option<Result<u32, String>> {
    let rest = word_part.strip_prefix(name)?;
    if rest.is_empty() {
        return Some(Ok(BASLER_FPS));
    }
    let n = rest.strip_prefix(':')?;
    Some(match n.parse::<u32>() {
        Ok(f) if (1..=BASLER_FPS_MAX).contains(&f) && is_digits(n) => Ok(f),
        _ => Err(format!("Basler 카메라의 1초 장수는 1 ~ {BASLER_FPS_MAX} 이어야 합니다: {raw}")),
    })
}

pub fn basler_pipeline(fps: u32) -> String {
    format!(
        "aravissrc exposure-auto=on gain-auto=on features=\"BalanceWhiteAuto=Continuous\" \
         ! video/x-bayer,format=rggb,width=2048,height=1536,framerate={fps}/1 \
         ! appsink drop=true max-buffers=1 sync=false"
    )
}

pub fn target_for(source: &Source, src: &str) -> Result<Target, String> {
    match source {
        Source::Basler(fps, roi) => Ok(Target::Pylon(*fps, *roi)),
        Source::BaslerReq(cap, roi) => Ok(Target::PylonReq { cap: *cap, roi: *roi }),
        Source::Aravis(fps) => Ok(Target::Bayer(basler_pipeline(*fps))),
        _ => target_of(src),
    }
}

fn device_number(src: &str) -> Result<i32, String> {
    src.parse::<i32>().map_err(|_| format!("카메라 번호가 너무 큽니다: {src}"))
}

pub fn target_of(src: &str) -> Result<Target, String> {
    if is_digits(src) { device_number(src).map(Target::Index) } else { Ok(Target::Url(src.to_string())) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub buffer_size: Option<i32>,
    pub mjpg: Option<(u32, u32)>,
}

pub fn setup_for(target: &Target, file: bool, p: &Params) -> Setup {
    if file || matches!(target, Target::Bayer(_) | Target::Pylon(..) | Target::PylonReq { .. }) {
        return Setup { buffer_size: None, mjpg: None };
    }
    let (w, h) = p.size;
    let index = matches!(target, Target::Index(_));
    Setup { buffer_size: Some(p.buffer_size), mjpg: (index && w > 0 && h > 0).then_some((w, h)) }
}

pub fn py_path(s: &str) -> String {
    let root = if s.starts_with("//") && !s.starts_with("///") {
        "//"
    } else if s.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    match (root, parts.is_empty()) {
        ("", true) => ".".to_string(),
        (r, _) => format!("{r}{}", parts.join("/")),
    }
}

pub fn py_name(s: &str) -> String {
    s.split('/').filter(|p| !p.is_empty() && *p != ".").next_back().unwrap_or("").to_string()
}

pub fn py_suffix(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[i..],
        _ => "",
    }
}

pub fn is_photo_name(name: &str) -> bool {
    !name.starts_with('.') && IMG_EXT.contains(&py_suffix(name).to_lowercase().as_str())
}

pub fn folder_files(names: Vec<String>) -> Vec<String> {
    let mut files: Vec<String> = names.into_iter().filter(|n| is_photo_name(n)).collect();
    files.sort();
    files
}

pub fn folder_tick<R>(source: &str, files: &[String], i: u64, read: R) -> (Event, u64)
where
    R: FnOnce(&str) -> Option<Image>,
{
    if files.is_empty() {
        return (Event::FolderEmpty { source: source.to_string() }, i);
    }
    let n = files.len();
    let idx = (i % n as u64) as usize;
    let name = files[idx].clone();
    let ev = match read(&name) {
        Some(img) => Event::FolderFrame { img: Arc::new(img), pos: idx + 1, n, name },
        None => Event::FolderSkip { name },
    };
    (ev, i.wrapping_add(1))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub i: u64,
    pub skips: usize,
}

pub fn folder_step<R>(source: &str, names: Vec<String>, cur: Cursor, read: R, p: &Params) -> (Event, Cursor, Duration)
where
    R: FnOnce(&str) -> Option<Image>,
{
    let files = folder_files(names);
    let (ev, i) = folder_tick(source, &files, cur.i, read);
    let skips = if matches!(ev, Event::FolderSkip { .. }) { cur.skips + 1 } else { 0 };
    let wait = pause_after(&ev, p).max(skip_guard(skips, files.len(), p));
    (ev, Cursor { i, skips }, wait)
}

pub fn skip_guard(skips: usize, n: usize, p: &Params) -> Duration {
    if skips > 0 && n > 0 && skips % n == 0 { p.folder_interval } else { Duration::ZERO }
}

pub fn usb_candidates(nodes: &[(String, String)]) -> Vec<String> {
    let mut v: Vec<(&str, &str)> = nodes
        .iter()
        .filter_map(|(name, driver)| name.strip_prefix("video").map(|d| (d, driver.as_str())))
        .filter(|(d, driver)| is_digits(d) && driver.ends_with("uvcvideo"))
        .collect();
    v.sort_by(|a, b| {
        let key = |s: &str| {
            let t = s.trim_start_matches('0');
            (t.len(), t.to_string())
        };
        key(a.0).cmp(&key(b.0))
    });
    v.into_iter().map(|(d, _)| d.to_string()).collect()
}

pub fn first_working<F>(cands: &[String], mut works: F) -> Option<String>
where
    F: FnMut(&str) -> bool,
{
    cands.iter().find(|c| works(c)).cloned()
}

#[derive(Clone, Debug)]
pub enum Event {
    FolderEmpty { source: String },
    FolderSkip { name: String },
    FolderFrame { img: Arc<Image>, pos: usize, n: usize, name: String },
    NoUsbCamera,
    OpenFailed { src: String },
    Opened { video: Option<String> },
    Frame { img: Arc<Image> },
    Connected { src: String, w: usize, h: usize },
    Broken,
    Crashed { why: String },
}

const HIDE_WORDS: [&str; 6] = ["pas", "pw", "token", "secret", "key", "auth"];

fn hidden_parts(source: &str) -> Vec<(usize, usize)> {
    let mut hide = vec![];
    let word = |w: &str| source.get(..w.len()).is_some_and(|s| s.eq_ignore_ascii_case(w));
    let ours = (word("basler") || word("aravis")) && !source.contains("://");
    if let Some(at) = source.rfind('@').filter(|_| !ours) {
        let scheme = source.find("://");
        let colon = source[..at].match_indices(':').map(|(i, _)| i).find(|&i| Some(i) != scheme);
        if let Some(i) = colon {
            hide.push((i + 1, at));
        }
    }
    for (eq, _) in source.match_indices('=') {
        let key = source[..eq].rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).next().unwrap_or("").to_ascii_lowercase();
        if HIDE_WORDS.iter().any(|w| key.contains(w)) {
            hide.push((eq + 1, source[eq..].find('&').map_or(source.len(), |i| eq + i)));
        }
    }
    hide.sort_unstable();
    hide
}

pub fn shown_source(source: &str) -> String {
    let (mut out, mut done) = (String::new(), 0);
    for (from, to) in hidden_parts(source) {
        if from > done {
            out += &source[done..from];
            out += "***";
        }
        done = done.max(to);
    }
    out + &source[done..]
}

pub fn message(ev: &Event) -> Option<String> {
    Some(match ev {
        Event::FolderEmpty { source } => format!("사진 폴더가 비어 있습니다: {}", shown_source(source)),
        Event::FolderSkip { name } => format!("읽을 수 없는 사진을 건너뜁니다: {name}"),
        Event::FolderFrame { pos, n, name, .. } => format!("사진 폴더 {pos}/{n}: {name}"),
        Event::NoUsbCamera => "USB 카메라를 찾지 못했습니다 (2초 뒤 다시 찾음)".to_string(),
        Event::OpenFailed { src } => format!("카메라를 열 수 없습니다: {} (2초 뒤 다시 시도)", shown_source(src)),
        Event::Opened { video: None } => "카메라 연결 중".to_string(),
        Event::Opened { video: Some(name) } => format!("영상 파일: {name}"),
        Event::Frame { .. } => return None,
        Event::Connected { src, w, h } => format!("카메라 {} 연결됨 ({w}x{h})", shown_source(src)),
        Event::Broken => "카메라 화면이 끊겼습니다. 다시 연결합니다".to_string(),
        Event::Crashed { why } => format!("카메라 처리 오류: {}", shown_source(why)),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    FolderEmpty,
    Folder,
    NoUsb,
    OpenFailed,
    Video,
    Connected,
    Broken,
    Crashed,
}

pub fn log_kind(ev: &Event) -> Option<LogKind> {
    Some(match ev {
        Event::FolderEmpty { .. } => LogKind::FolderEmpty,
        Event::FolderFrame { .. } => LogKind::Folder,
        Event::NoUsbCamera => LogKind::NoUsb,
        Event::OpenFailed { .. } => LogKind::OpenFailed,
        Event::Opened { video: Some(_) } => LogKind::Video,
        Event::Connected { .. } => LogKind::Connected,
        Event::Broken => LogKind::Broken,
        Event::Crashed { .. } => LogKind::Crashed,
        Event::FolderSkip { .. } | Event::Opened { video: None } | Event::Frame { .. } => return None,
    })
}

pub fn log_line(last: Option<LogKind>, ev: &Event) -> Option<(LogKind, String)> {
    let kind = log_kind(ev)?;
    if last == Some(kind) {
        return None;
    }
    Some((kind, format!("카메라 상태: {}", message(ev)?)))
}

pub fn pause_after(ev: &Event, p: &Params) -> Duration {
    match ev {
        Event::FolderEmpty { .. } | Event::NoUsbCamera | Event::OpenFailed { .. } => p.retry,
        Event::FolderFrame { .. } => p.folder_interval,
        _ => Duration::ZERO,
    }
}

pub fn frame_wait(fps: f64, p: &Params) -> Duration {
    let per = |f: f64| Duration::try_from_secs_f64(1.0 / f).ok();
    let fallback = per(p.default_fps).unwrap_or(Duration::from_millis(33));
    if fps > 0.0 { per(fps).unwrap_or(fallback) } else { fallback }
}

pub fn reopen_wait(file: bool, p: &Params) -> Duration {
    if file { p.reopen_file } else { p.reopen_camera }
}

pub fn req_pace(cap: Option<u32>, since_request: Duration) -> Duration {
    match cap {
        Some(n) if n > 0 => (Duration::from_secs(1) / n).saturating_sub(since_request),
        _ => Duration::ZERO,
    }
}

pub const REQ_LOG_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReqStats {
    pub since: Instant,
    pub frames: u32,
    pub waited: Duration,
    pub timeouts: u32,
}

impl ReqStats {
    pub fn new(now: Instant) -> ReqStats {
        ReqStats { since: now, frames: 0, waited: Duration::ZERO, timeouts: 0 }
    }

    pub fn add(self, waited: Duration, timed_out: bool, now: Instant) -> (ReqStats, Option<String>) {
        let s = ReqStats { frames: self.frames.saturating_add(1), waited: self.waited.saturating_add(waited), timeouts: self.timeouts + u32::from(timed_out), ..self };
        let span = now.saturating_duration_since(s.since);
        if span < REQ_LOG_EVERY {
            return (s, None);
        }
        (ReqStats::new(now), Some(req_line(s.frames, span, s.waited, s.timeouts)))
    }
}

pub fn req_line(frames: u32, span: Duration, waited: Duration, timeouts: u32) -> String {
    let secs = span.as_secs_f64();
    let rate = if secs > 0.0 { f64::from(frames) / secs } else { 0.0 };
    let avg = if frames > 0 { waited.as_secs_f64() * 1000.0 / f64::from(frames) } else { 0.0 };
    format!("[pylon] 요청 모드: 최근 {}초 {frames}장 (초당 {rate:.1}장), 그리기 기다림 평균 {avg:.0} ms, 기다림 시간 넘김 {timeouts}번", secs.round() as u64)
}

#[derive(Debug, Default)]
pub struct Drawn {
    inner: Mutex<(u64, bool)>,
    cv: Condvar,
}

impl Drawn {
    pub fn mark(&self, k: u64) {
        let mut g = lock(&self.inner);
        g.0 = g.0.max(k);
        self.cv.notify_all();
    }

    pub fn get(&self) -> u64 {
        lock(&self.inner).0
    }

    pub fn close(&self) {
        lock(&self.inner).1 = true;
        self.cv.notify_all();
    }

    pub fn wait(&self, k: u64, timeout: Duration) -> bool {
        let g = lock(&self.inner);
        let (g, _) = self.cv.wait_timeout_while(g, timeout, |(d, closed)| *d < k && !*closed).unwrap_or_else(|e| e.into_inner());
        g.0 >= k
    }
}

#[derive(Clone, Debug)]
pub struct DrawMark {
    pub k: u64,
    pub gate: Arc<Drawn>,
}

impl DrawMark {
    pub fn pending(&self) -> bool {
        self.gate.get() < self.k
    }

    pub fn done(&self) {
        self.gate.mark(self.k);
    }
}

#[derive(Clone, Debug)]
pub struct State {
    pub frame: Option<Arc<Image>>,
    pub k: u64,
    pub t: Option<Instant>,
    pub status: String,
    pub ok: bool,
}

impl Default for State {
    fn default() -> Self {
        State { frame: None, k: 0, t: None, status: CONNECTING.to_string(), ok: false }
    }
}

impl State {
    pub fn put(self, img: Arc<Image>, now: Instant) -> State {
        State { frame: Some(img), k: self.k + 1, t: Some(now), ok: true, ..self }
    }

    pub fn lost(self, msg: String) -> State {
        State { frame: None, ok: false, status: msg, ..self }
    }

    pub fn say(self, msg: String) -> State {
        State { status: msg, ..self }
    }

    pub fn apply(self, ev: Event, now: Instant) -> State {
        let msg = message(&ev);
        match ev {
            Event::FolderFrame { img, .. } => self.put(img, now).say(msg.unwrap_or_default()),
            Event::Frame { img } => self.put(img, now),
            Event::FolderSkip { .. } | Event::Opened { .. } | Event::Connected { .. } => self.say(msg.unwrap_or_default()),
            Event::FolderEmpty { .. } | Event::NoUsbCamera | Event::OpenFailed { .. } | Event::Broken | Event::Crashed { .. } => {
                self.lost(msg.unwrap_or_default())
            }
        }
    }

    pub fn latest(&self, since_k: u64) -> Option<(Arc<Image>, u64)> {
        match self.latest_at(since_k) {
            (Some(f), k, _) => Some((f, k)),
            _ => None,
        }
    }

    pub fn latest_at(&self, since_k: u64) -> (Option<Arc<Image>>, u64, Option<Instant>) {
        let frame = self.frame.as_ref().filter(|_| self.k != since_k).map(Arc::clone);
        (frame, self.k, self.t)
    }

    pub fn peek(&self) -> (Option<Arc<Image>>, u64) {
        let (f, k, _) = self.peek_at();
        (f, k)
    }

    pub fn peek_at(&self) -> (Option<Arc<Image>>, u64, Option<Instant>) {
        (self.frame.clone(), self.k, self.t)
    }
}

pub const REVIVE_FILE: &str = "/run/screw-camera/revive";
pub const REVIVE_FILE_ENV: &str = "SCREW_CAMERA_REVIVE_FILE";
pub const REVIVE_SWITCH_ENV: &str = "SCREW_CAMERA_REVIVE";

pub const REVIVE_AFTER: Duration = Duration::from_secs(10);
pub const REVIVE_WAIT: Duration = Duration::from_secs(40);
pub const REVIVE_GAP: Duration = Duration::from_secs(60);
pub const REVIVE_HOUR: Duration = Duration::from_secs(3600);
pub const REVIVE_MAX_PER_HOUR: usize = 6;

pub const REVIVING_TEXT: &str = "카메라를 다시 켜는 중입니다";
pub const REPLUG_TEXT: &str = "카메라가 계속 멈춥니다. 카메라 선을 뽑았다 다시 꽂아 주세요";
pub const ABSENT_TEXT: &str = "카메라가 USB 에 보이지 않습니다. 선을 확인해 주세요";

pub const USB_DEVICES: &str = "/sys/bus/usb/devices";
pub const BASLER_USB_VENDOR: &str = "2676";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviveHist {
    pub last_good: Option<Instant>,
    pub failing_since: Option<Instant>,
    pub failed_opens: u32,
    pub breaks: u32,
    pub present_since: Option<Instant>,
    pub last_request: Option<Instant>,
    pub recent: Vec<Instant>,
    pub total: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviveStep {
    Retry,
    Request,
    Wait,
    GiveUp,
    Absent,
}

pub fn revive_on(source: &Source, switch: bool) -> bool {
    switch && matches!(source, Source::Basler(..) | Source::BaslerReq(..))
}

pub fn revive_switch(v: Option<&str>) -> bool {
    !matches!(v.map(|s| s.trim().to_ascii_lowercase()).as_deref(), Some("0" | "off" | "false" | "no"))
}

pub fn revive_path(env: Option<&str>) -> PathBuf {
    PathBuf::from(env.filter(|s| !s.trim().is_empty()).unwrap_or(REVIVE_FILE))
}

pub fn revive_tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

pub fn revive_request_text(time: &str, reason: &str) -> String {
    format!("{time} {reason}\n")
}

impl ReviveHist {
    pub fn good(self, now: Instant) -> (ReviveHist, Option<Duration>) {
        let back = match (self.failing_since, self.last_request) {
            (Some(f), Some(r)) if r >= f => Some(now.saturating_duration_since(r)),
            _ => None,
        };
        (ReviveHist { last_good: Some(now), failing_since: None, failed_opens: 0, breaks: 0, present_since: None, ..self }, back)
    }

    pub fn bad(self, now: Instant, open_failed: bool) -> ReviveHist {
        ReviveHist {
            failing_since: Some(self.failing_since.unwrap_or(now)),
            failed_opens: self.failed_opens + u32::from(open_failed),
            breaks: self.breaks + u32::from(!open_failed),
            ..self
        }
    }

    pub fn seen(self, now: Instant, present: bool) -> ReviveHist {
        ReviveHist { present_since: if present { Some(self.present_since.unwrap_or(now)) } else { None }, ..self }
    }

    pub fn requested(self, now: Instant) -> ReviveHist {
        let mut recent = self.recent;
        recent.retain(|t| now.saturating_duration_since(*t) < REVIVE_HOUR);
        recent.push(now);
        ReviveHist { last_request: Some(now), recent, total: self.total + 1, ..self }
    }

    pub fn in_last_hour(&self, now: Instant) -> usize {
        self.recent.iter().filter(|t| now.saturating_duration_since(**t) < REVIVE_HOUR).count()
    }

    pub fn down_for(&self, now: Instant) -> Duration {
        self.failing_since.map(|f| now.saturating_duration_since(f)).unwrap_or_default()
    }

    pub fn reason(&self) -> String {
        format!("카메라가 멈춤 (끊김 {}번, 다시 열기 실패 {}번)", self.breaks, self.failed_opens)
    }
}

pub fn revive_step(on: bool, present: bool, h: &ReviveHist, now: Instant) -> ReviveStep {
    let (true, Some(since)) = (on, h.failing_since) else {
        return ReviveStep::Retry;
    };
    let since_request = h.last_request.map(|r| now.saturating_duration_since(r));
    if h.last_request.is_some_and(|r| r >= since) && since_request.is_some_and(|d| d < REVIVE_WAIT) {
        return ReviveStep::Wait;
    }
    if !present {
        return ReviveStep::Absent;
    }
    let counted = h.present_since.map_or(since, |p| p.max(since));
    if now.saturating_duration_since(counted) < REVIVE_AFTER {
        return ReviveStep::Retry;
    }
    if h.in_last_hour(now) >= REVIVE_MAX_PER_HOUR {
        return ReviveStep::GiveUp;
    }
    if since_request.is_some_and(|d| d < REVIVE_GAP) {
        return ReviveStep::Retry;
    }
    ReviveStep::Request
}

pub fn revive_text(step: ReviveStep) -> Option<&'static str> {
    match step {
        ReviveStep::Request | ReviveStep::Wait => Some(REVIVING_TEXT),
        ReviveStep::GiveUp => Some(REPLUG_TEXT),
        ReviveStep::Absent => Some(ABSENT_TEXT),
        ReviveStep::Retry => None,
    }
}

pub fn revive_request_line(n: u32, down: Duration, reason: &str) -> String {
    format!("[카메라 살리기] {n}번째 요청 (멈춘 지 {:.0}초): {reason}", down.as_secs_f64())
}

pub fn revive_back_line(after: Duration) -> String {
    format!("[카메라 살리기] 다시 받음 (요청 뒤 {:.0}초)", after.as_secs_f64())
}

pub fn revive_give_up_line(n: usize) -> String {
    format!("[카메라 살리기] 그만 둠: 지난 한 시간에 {n}번 요청했습니다. 카메라 선을 뽑았다 다시 꽂아야 합니다 (다시 열기는 계속합니다)")
}

pub fn revive_absent_line() -> String {
    "[카메라 살리기] 카메라가 USB 에 보이지 않아 요청하지 않습니다 (선이 빠졌나 확인. 다시 열기는 계속합니다)".to_string()
}

pub fn is_basler_vendor(id: &str) -> bool {
    id.trim().eq_ignore_ascii_case(BASLER_USB_VENDOR)
}

pub fn revive_write_failed_line(path: &Path, why: &str) -> String {
    format!("[카메라 살리기] 요청 파일을 쓸 수 없어 살리기 없이 다시 열기만 합니다: {}: {why}", path.display())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossStep {
    Check,
    Restart,
    Picture,
    Replug,
    Absent,
    Stopped,
}

impl LossStep {
    pub const ALL: [LossStep; 6] = [LossStep::Check, LossStep::Restart, LossStep::Picture, LossStep::Replug, LossStep::Absent, LossStep::Stopped];

    pub fn as_str(self) -> &'static str {
        match self {
            LossStep::Check => "check",
            LossStep::Restart => "restart",
            LossStep::Picture => "picture",
            LossStep::Replug => "replug",
            LossStep::Absent => "absent",
            LossStep::Stopped => "stopped",
        }
    }

    pub fn parse(s: &str) -> Option<LossStep> {
        LossStep::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loss {
    pub step: LossStep,
    pub down_ms: u64,
    pub dark_ms: u64,
    pub requests: u32,
    pub start: bool,
    pub revive: bool,
    pub k: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ReviveNow<'a> {
    pub hist: &'a ReviveHist,
    pub last: ReviveStep,
    pub on: bool,
    pub can_cut: bool,
}

pub fn loss_step(on: bool, last: ReviveStep, h: &ReviveHist) -> LossStep {
    let (true, Some(since)) = (on, h.failing_since) else {
        return LossStep::Check;
    };
    match last {
        ReviveStep::GiveUp => return LossStep::Replug,
        ReviveStep::Absent => return LossStep::Absent,
        ReviveStep::Retry | ReviveStep::Request | ReviveStep::Wait => {}
    }
    let asked = h.last_request.filter(|r| *r >= since);
    if h.present_since.is_some_and(|p| p > asked.unwrap_or(since)) {
        LossStep::Picture
    } else if asked.is_some() {
        LossStep::Restart
    } else {
        LossStep::Check
    }
}

pub fn loss_of(st: &State, dead: bool, rv: Option<ReviveNow>, born: Instant, now: Instant) -> Option<Loss> {
    if st.ok {
        return None;
    }
    let ms = |from: Instant| now.saturating_duration_since(from).as_millis() as u64;
    let dark_ms = ms(st.t.unwrap_or(born));
    let base = Loss { step: LossStep::Check, down_ms: dark_ms, dark_ms, requests: 0, start: st.t.is_none(), revive: false, k: st.k };
    Some(match rv {
        _ if dead => Loss { step: LossStep::Stopped, ..base },
        None => base,
        Some(r) => Loss {
            step: loss_step(r.on, r.last, r.hist),
            down_ms: r.hist.failing_since.map_or(dark_ms, ms),
            requests: r.hist.failing_since.map_or(0, |f| r.hist.recent.iter().filter(|t| **t >= f).count() as u32),
            revive: r.on && r.can_cut,
            ..base
        },
    })
}

pub fn watch_loss(plan: &Result<Plan, String>) -> bool {
    match plan {
        Ok(p) => !p.file && !matches!(p.source, Source::Folder(_)),
        Err(_) => true,
    }
}

pub const STATS_EVERY: Duration = Duration::from_secs(1);
pub const FPS_WINDOW: Duration = Duration::from_secs(2);
pub const FPS_KEEP: usize = 512;
pub const WATCH_EVERY: Duration = Duration::from_millis(500);
pub const WATCH_REVIVE_TICKS: u64 = 2;
pub const FOCUS_MAX_W: usize = 320;
pub const BRIGHT_SAMPLES: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CamStats {
    pub exposure_ms: Option<f64>,
    pub gain_db: Option<f64>,
    pub temp_c: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CamInfo {
    pub focus: Option<f64>,
    pub brightness: Option<f64>,
    pub fps: Option<f64>,
    pub basler: bool,
    pub stats: CamStats,
}

pub fn gray_of(b: u8, g: u8, r: u8) -> u32 {
    (29 * u32::from(b) + 150 * u32::from(g) + 77 * u32::from(r) + 128) >> 8
}

fn whole(img: &Image) -> bool {
    img.w > 0 && img.h > 0 && img.w.checked_mul(img.h).and_then(|n| n.checked_mul(3)).is_some_and(|n| img.bgr.len() >= n)
}

pub fn brightness(img: &Image) -> Option<f64> {
    if !whole(img) {
        return None;
    }
    let step = (img.w.min(img.h) / BRIGHT_SAMPLES).max(1);
    let (mut sum, mut n) = (0u64, 0u64);
    for y in (0..img.h).step_by(step) {
        let row = &img.bgr[y * img.w * 3..(y + 1) * img.w * 3];
        for px in row.chunks_exact(3).step_by(step) {
            sum += u64::from(gray_of(px[0], px[1], px[2]));
            n += 1;
        }
    }
    (n > 0).then(|| sum as f64 / n as f64)
}

pub fn focus_score(img: &Image) -> Option<f64> {
    focus_plane(img).map(|p| lap_var(&p))
}

#[derive(Clone, Debug, PartialEq)]
pub struct FocusPlane {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f64>,
}

pub fn focus_plane(img: &Image) -> Option<FocusPlane> {
    if !whole(img) {
        return None;
    }
    let (cw, ch) = (img.w / 2, img.h / 2);
    let (x0, y0) = ((img.w - cw) / 2, (img.h - ch) / 2);
    let s = cw.div_ceil(FOCUS_MAX_W).max(1);
    let (dw, dh) = (cw / s, ch / s);
    if dw < 3 || dh < 3 {
        return None;
    }
    let mut small = vec![0f64; dw * dh];
    let area = (s * s) as f64;
    for j in 0..dh {
        for i in 0..dw {
            let mut sum = 0u32;
            for y in y0 + j * s..y0 + (j + 1) * s {
                let at = (y * img.w + x0 + i * s) * 3;
                for px in img.bgr[at..at + s * 3].chunks_exact(3) {
                    sum += gray_of(px[0], px[1], px[2]);
                }
            }
            small[j * dw + i] = f64::from(sum) / area;
        }
    }
    Some(FocusPlane { w: dw, h: dh, v: small })
}

pub fn lap_var(p: &FocusPlane) -> f64 {
    let (dw, dh, small) = (p.w, p.h, &p.v);
    if dw < 3 || dh < 3 || small.len() < dw * dh {
        return 0.0;
    }
    let (mut sum, mut sq, mut n) = (0f64, 0f64, 0f64);
    for j in 1..dh - 1 {
        for i in 1..dw - 1 {
            let c = j * dw + i;
            let l = small[c - dw] + small[c + dw] + small[c - 1] + small[c + 1] - 4.0 * small[c];
            sum += l;
            sq += l * l;
            n += 1.0;
        }
    }
    let mean = sum / n;
    (sq / n - mean * mean).max(0.0)
}

pub fn fps_of(times: &VecDeque<Instant>, now: Instant) -> f64 {
    let inside: Vec<Instant> = times.iter().copied().filter(|t| now.saturating_duration_since(*t) <= FPS_WINDOW).collect();
    let n = inside.len() as f64;
    let plain = n / FPS_WINDOW.as_secs_f64();
    match (inside.first(), inside.last()) {
        (Some(a), Some(b)) if inside.len() >= 2 && b > a => plain.min((n - 1.0) / b.saturating_duration_since(*a).as_secs_f64()),
        _ => plain,
    }
}

pub fn push_time(times: &mut VecDeque<Instant>, now: Instant) {
    times.push_back(now);
    while times.front().is_some_and(|t| now.saturating_duration_since(*t) > FPS_WINDOW) || times.len() > FPS_KEEP {
        times.pop_front();
    }
}

pub fn due(last: Option<Instant>, now: Instant, every: Duration) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) >= every)
}

#[derive(Clone, Debug, PartialEq)]
pub struct CameraSettings {
    pub source: String,
    pub camera_width: i64,
    pub camera_height: i64,
    pub folder_interval: f64,
}

impl Default for CameraSettings {
    fn default() -> Self {
        CameraSettings { source: "auto".to_string(), camera_width: 1920, camera_height: 1080, folder_interval: 3.0 }
    }
}

pub fn bad_setting_warning(key: &str) -> String {
    format!("설정 '{key}' 값이 잘못돼 기본값을 씁니다. ")
}

impl CameraSettings {
    pub fn from_json(v: &Value) -> (CameraSettings, Vec<&'static str>) {
        let d = CameraSettings::default();
        let source = v.get("source").map(py_str).unwrap_or(d.source);
        let w = v.get("camera_width").map(py_int);
        let h = v.get("camera_height").map(py_int);
        let f = v.get("folder_interval").map(py_float);
        let bad = [("camera_width", w == Some(None)), ("camera_height", h == Some(None)), ("folder_interval", f == Some(None))]
            .into_iter()
            .filter_map(|(k, b)| b.then_some(k))
            .collect();
        let s = CameraSettings {
            source,
            camera_width: w.flatten().unwrap_or(d.camera_width),
            camera_height: h.flatten().unwrap_or(d.camera_height),
            folder_interval: f.flatten().unwrap_or(d.folder_interval),
        };
        (s, bad)
    }

    pub fn size(&self) -> (u32, u32) {
        let u = |x: i64| u32::try_from(x).unwrap_or(0);
        (u(self.camera_width), u(self.camera_height))
    }

    pub fn interval(&self) -> Result<Duration, String> {
        py_sleep_length(self.folder_interval)
    }
}

pub fn py_sleep_length(s: f64) -> Result<Duration, String> {
    if s.is_nan() {
        Err("Invalid value NaN (not a number)".to_string())
    } else if s < 0.0 {
        Err("sleep length must be non-negative".to_string())
    } else if s * 1e9 >= 9.223_372_036_854_775_807e18 {
        Err("timestamp too large to convert to C _PyTime_t".to_string())
    } else {
        Duration::try_from_secs_f64(s).map_err(|e| e.to_string())
    }
}

pub fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(*b as i64),
        Value::Number(n) => n.as_i64().or_else(|| {
            let f = n.as_f64()?;
            let t = f.trunc();
            (f.is_finite() && t >= -9.223_372_036_854_775_808e18 && t < 9.223_372_036_854_775_808e18).then_some(t as i64)
        }),
        Value::String(s) => parse_py_int(s),
        _ => None,
    }
}

fn drop_underscores(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let ok = b.iter().enumerate().all(|(i, &c)| {
        c != b'_' || (i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit())
    });
    ok.then(|| s.replace('_', ""))
}

pub fn parse_py_int(s: &str) -> Option<i64> {
    let t = s.trim();
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit() || c == b'_') {
        return None;
    }
    drop_underscores(t)?.parse::<i64>().ok()
}

pub fn py_float(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => parse_py_float(s),
        _ => None,
    }
}

pub fn parse_py_float(s: &str) -> Option<f64> {
    let t = drop_underscores(s.trim())?;
    if t.is_empty() || t.bytes().any(|c| c.is_ascii_whitespace()) {
        return None;
    }
    t.parse::<f64>().ok()
}

pub fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let e = format!("{x:e}");
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let (sign, mant) = mant.strip_prefix('-').map_or(("", mant), |m| ("-", m));
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let n = digits.len() as i32;
    let decpt = exp + 1;
    if (-4..16).contains(&exp) {
        let body = if decpt <= 0 {
            format!("0.{}{digits}", "0".repeat((-decpt) as usize))
        } else if decpt >= n {
            format!("{digits}{}.0", "0".repeat((decpt - n) as usize))
        } else {
            format!("{}.{}", &digits[..decpt as usize], &digits[decpt as usize..])
        };
        format!("{sign}{body}")
    } else {
        let frac = if n > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        let es = if exp < 0 { '-' } else { '+' };
        format!("{sign}{}{frac}e{es}{:02}", &digits[..1], exp.abs())
    }
}

pub fn py_repr_str(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let body: String = s
        .chars()
        .map(|c| match c {
            '\\' => "\\\\".to_string(),
            '\n' => "\\n".to_string(),
            '\r' => "\\r".to_string(),
            '\t' => "\\t".to_string(),
            c if c == q => format!("\\{c}"),
            c if (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32)) => format!("\\x{:02x}", c as u32),
            c => c.to_string(),
        })
        .collect();
    format!("{q}{body}{q}")
}

fn py_repr(v: &Value) -> String {
    match v {
        Value::String(s) => py_repr_str(s),
        _ => py_str(v),
    }
}

pub fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.to_string(),
            (None, Some(u)) => u.to_string(),
            _ => py_float_repr(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => s.clone(),
        Value::Array(a) => format!("[{}]", a.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr(v))).collect::<Vec<_>>().join(", ")),
    }
}

pub fn py_os_error(code: Option<i32>, desc: &str, path: &str) -> String {
    match code {
        Some(c) => {
            let text = desc.strip_suffix(&format!(" (os error {c})")).unwrap_or(desc);
            format!("[Errno {c}] {text}: {}", py_repr_str(path))
        }
        None => desc.to_string(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JpegScan {
    pub complete: bool,
    pub refused: bool,
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
    pub dpi: bool,
}

const EXIF_HEAD: &[u8] = b"Exif\0\0";
const XMP_HEAD: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

fn segment_len(len: usize, header: bool) -> usize {
    if header { len.max(2) } else { len }
}

const ICC_HEAD: &[u8] = b"ICC_PROFILE\0";

fn is_sof(marker: u8) -> bool {
    matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xDE)
}

fn icc_refused(icc: &[&[u8]]) -> bool {
    icc.iter().min().is_some_and(|first| first.len() < 14)
}

pub fn scan_jpeg(b: &[u8]) -> Option<JpegScan> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut out = JpegScan::default();
    let mut pos = 2;
    let mut header = true;
    let mut icc: Vec<&[u8]> = vec![];
    loop {
        let Some(ff) = b.get(pos..).and_then(|r| r.iter().position(|&x| x == 0xFF)) else { return Some(out) };
        let at = pos + ff + 1 + b[pos + ff + 1..].iter().take_while(|&&x| x == 0xFF).count();
        let Some(&marker) = b.get(at) else { return Some(out) };
        pos = at + 1;
        match marker {
            0xD9 => {
                out.complete = true;
                return Some(out);
            }
            0x00 | 0xD0..=0xD8 => {}
            0x01..=0xBF if header => {
                out.refused = true;
                return Some(out);
            }
            0x01 => {}
            _ => {
                let Some(len) = b.get(pos..pos + 2).map(|l| usize::from(u16::from_be_bytes([l[0], l[1]]))) else { return Some(out) };
                let len = segment_len(len, header);
                let Some(body) = b.get(pos + 2..pos + len).filter(|_| len >= 2) else { return Some(out) };
                if header && marker == 0xE0 && body.starts_with(b"JFIF") && body.len() < 7 {
                    out.refused = true;
                    return Some(out);
                }
                if header && marker == 0xEE && body.starts_with(b"Adobe") && body.len() < 7 {
                    out.refused = true;
                    return Some(out);
                }
                if header && marker == 0xE2 && body.starts_with(ICC_HEAD) {
                    icc.push(body);
                }
                if header && is_sof(marker) {
                    if icc_refused(&icc) {
                        out.refused = true;
                        return Some(out);
                    }
                    icc.clear();
                }
                if header && marker == 0xE0 && body.starts_with(b"JFIF") && body.len() >= 12 && matches!(body[7], 1 | 2) {
                    out.dpi = true;
                }
                if header && marker == 0xE1 {
                    if body.starts_with(EXIF_HEAD) {
                        match &mut out.exif {
                            Some(e) => e.extend_from_slice(&body[EXIF_HEAD.len()..]),
                            None => out.exif = Some(body.to_vec()),
                        }
                    } else if let Some(x) = body.strip_prefix(XMP_HEAD) {
                        out.xmp = Some(x.to_vec());
                    }
                }
                header &= marker != 0xDA;
                pos += len;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExifTurn {
    Unreadable,
    Missing,
    Turn(u8),
}

fn uint(b: &[u8], le: bool) -> u64 {
    if le { b.iter().rev().fold(0, |a, &x| a << 8 | u64::from(x)) } else { b.iter().fold(0, |a, &x| a << 8 | u64::from(x)) }
}

fn tiff_unit(typ: u16) -> Option<usize> {
    match typ {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 | 16 => Some(8),
        _ => None,
    }
}

fn tiff_turn(typ: u16, d: &[u8], le: bool) -> u8 {
    let u = |at: usize, n: usize| d.get(at..at + n).map(|b| uint(b, le));
    let whole = |v: f64| (v.is_finite() && v.fract() == 0.0 && v.abs() < 1e9).then(|| v as i128);
    let ratio = |n: i128, m: i128| (m != 0 && n % m == 0).then(|| n / m);
    let v: Option<i128> = match typ {
        3 => u(0, 2).map(i128::from),
        4 | 13 => u(0, 4).map(i128::from),
        16 => u(0, 8).map(i128::from),
        6 => u(0, 1).map(|v| i128::from(v as u8 as i8)),
        8 => u(0, 2).map(|v| i128::from(v as u16 as i16)),
        9 => u(0, 4).map(|v| i128::from(v as u32 as i32)),
        11 => u(0, 4).and_then(|v| whole(f64::from(f32::from_bits(v as u32)))),
        12 => u(0, 8).and_then(|v| whole(f64::from_bits(v))),
        5 => u(0, 4).zip(u(4, 4)).and_then(|(n, m)| ratio(i128::from(n), i128::from(m))),
        10 => u(0, 4).zip(u(4, 4)).and_then(|(n, m)| ratio(i128::from(n as u32 as i32), i128::from(m as u32 as i32))),
        _ => None,
    };
    v.and_then(|v| u8::try_from(v).ok()).filter(|v| (2..=8).contains(v)).unwrap_or(1)
}

pub fn exif_turn(exif: &[u8]) -> ExifTurn {
    const MAGIC: [&[u8]; 6] = [b"MM\0*", b"II*\0", b"MM*\0", b"II\0*", b"MM\0+", b"II+\0"];
    let mut t = exif;
    while let Some(r) = t.strip_prefix(EXIF_HEAD) {
        t = r;
    }
    if t.is_empty() {
        return ExifTurn::Missing;
    }
    if !MAGIC.iter().any(|m| t.starts_with(m)) || t[2] == 43 || t.len() < 8 {
        return ExifTurn::Unreadable;
    }
    let le = t[0] == b'I';
    let at = |i: u64, n: u64| t.get(usize::try_from(i).ok()?..usize::try_from(i.checked_add(n)?).ok()?);
    let ifd = uint(&t[4..8], le);
    let n = at(ifd, 2).map_or(0, |c| uint(c, le));
    let mut found = None;
    for i in 0..n {
        let Some(e) = at(ifd + 2 + 12 * i, 12) else { break };
        let (tag, typ, count) = (uint(&e[..2], le), uint(&e[2..4], le) as u16, uint(&e[4..8], le));
        let Some(unit) = tiff_unit(typ) else { continue };
        let size = count * unit as u64;
        let data = if size > 4 {
            let Some(far) = at(uint(&e[8..12], le), size) else { break };
            far
        } else {
            &e[8..8 + size as usize]
        };
        if tag == 0x0112 && !data.is_empty() {
            found = Some(tiff_turn(typ, data, le));
        }
    }
    found.map_or(ExifTurn::Missing, ExifTurn::Turn)
}

pub fn xmp_orientation(xmp: &[u8]) -> Option<u8> {
    const KEY: &[u8] = b"tiff:Orientation";
    xmp.windows(KEY.len()).enumerate().filter(|(_, w)| *w == KEY).find_map(|(i, _)| {
        let rest = &xmp[i + KEY.len()..];
        let rest = rest.strip_prefix(b"=\"").or_else(|| rest.strip_prefix(b">"))?;
        rest.first().filter(|c| c.is_ascii_digit()).map(|c| c - b'0')
    })
}

pub fn pick_turn(exif: Option<ExifTurn>, xmp: Option<u8>, dpi: bool) -> Option<u8> {
    match exif {
        Some(ExifTurn::Unreadable) => (!dpi).then_some(1),
        Some(ExifTurn::Turn(t)) => Some(t),
        Some(ExifTurn::Missing) | None => Some(xmp.filter(|o| (2..=8).contains(o)).unwrap_or(1)),
    }
}

pub fn photo_turn(b: &[u8]) -> Option<u8> {
    let Some(s) = scan_jpeg(b) else { return Some(1) };
    if !s.complete || s.refused {
        return None;
    }
    pick_turn(s.exif.as_deref().map(exif_turn), s.xmp.as_deref().and_then(xmp_orientation), s.dpi)
}

unsafe extern "C" {
    fn sb_camera_imdecode(data: *const c_uchar, n: usize, turn: c_int, w: *mut c_int, h: *mut c_int) -> *mut c_void;
    fn sb_camera_take(mat: *mut c_void, dst: *mut c_uchar, n: usize) -> c_int;
    fn sb_camera_drop(mat: *mut c_void);
    fn sb_camera_open(index: c_int, url: *const c_char) -> *mut c_void;
    fn sb_camera_setup(cap: *mut c_void, buffer_size: c_int, width: c_int, height: c_int) -> c_int;
    fn sb_camera_fps(cap: *mut c_void) -> f64;
    fn sb_camera_read(cap: *mut c_void, w: *mut c_int, h: *mut c_int) -> *mut c_void;
    fn sb_camera_open_gst(pipeline: *const c_char) -> *mut c_void;
    fn sb_camera_read_bayer(cap: *mut c_void, w: *mut c_int, h: *mut c_int) -> *mut c_void;
    fn sb_camera_release(cap: *mut c_void);
}

unsafe extern "C" {
    fn sb_pylon_open(fps: c_int, serial: *const c_char, trigger: c_int, width: c_int, height: c_int) -> *mut c_void;
    fn sb_pylon_request(cam: *mut c_void) -> c_int;
    fn sb_pylon_read(cam: *mut c_void, w: *mut c_int, h: *mut c_int) -> *mut c_void;
    fn sb_pylon_close(cam: *mut c_void);
    fn sb_pylon_skipped(cam: *mut c_void) -> u64;
    fn sb_pylon_stats(cam: *mut c_void, exposure_us: *mut f64, gain_db: *mut f64, temp_c: *mut f64) -> c_int;
    fn sb_pylon_built() -> c_int;
    fn sb_pylon_name(cam: *mut c_void, text: *mut c_char, text_n: c_int) -> c_int;
    fn sb_pylon_open2(fps: c_int, serial: *const c_char, trigger: c_int, width: c_int, height: c_int, pixfmt: *const c_char, fps_over: f64) -> *mut c_void;
    fn sb_pylon_feature(cam: *mut c_void, name: *const c_char, out: *mut f64, text: *mut c_char, text_n: c_int) -> c_int;
    fn sb_pylon_set(cam: *mut c_void, name: *const c_char, num: f64, text: *const c_char, err: *mut c_char, err_n: c_int) -> c_int;
}

pub fn pylon_built() -> bool {
    unsafe { sb_pylon_built() == 1 }
}

pub const BASLER_SERIAL_ENV: &str = "SCREW_BASLER_SERIAL";

fn take_mat(mat: *mut c_void, w: c_int, h: c_int) -> Option<Image> {
    let p = NonNull::new(mat)?;
    let size = usize::try_from(w).ok().zip(usize::try_from(h).ok());
    let n = size.and_then(|(w, h)| w.checked_mul(h)?.checked_mul(3));
    match (size, n) {
        (Some((w, h)), Some(n)) => {
            let mut bgr = vec![0u8; n];
            let r = unsafe { sb_camera_take(p.as_ptr(), bgr.as_mut_ptr(), n) };
            (r == 0).then_some(Image { w, h, bgr })
        }
        _ => {
            unsafe { sb_camera_drop(p.as_ptr()) };
            None
        }
    }
}

pub fn decode_photo(b: &[u8]) -> Option<Image> {
    let turn = photo_turn(b)?;
    let (mut w, mut h) = (0, 0);
    let m = unsafe { sb_camera_imdecode(b.as_ptr(), b.len(), c_int::from(turn), &mut w, &mut h) };
    take_mat(m, w, h)
}

pub fn read_photo(path: &Path) -> Option<Image> {
    decode_photo(&std::fs::read(path).ok()?)
}

pub trait Frames {
    fn fps(&self) -> f64;
    fn read(&mut self) -> Option<Image>;
    fn request(&mut self) -> bool {
        true
    }
    fn stats(&mut self) -> Option<CamStats> {
        None
    }
    fn knobs(&mut self) -> Option<&mut dyn Knobs> {
        None
    }
    fn name(&mut self) -> Option<String> {
        None
    }
}

pub fn name_from(ok: bool, text: &[u8]) -> Option<String> {
    let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
    let s = String::from_utf8_lossy(&text[..end]).trim().to_string();
    (ok && !s.is_empty()).then_some(s)
}

pub fn stats_from(bits: c_int, exposure_us: f64, gain_db: f64, temp_c: f64) -> CamStats {
    let pick = |bit: c_int, v: f64| (bits & bit != 0 && v.is_finite()).then_some(v);
    CamStats { exposure_ms: pick(1, exposure_us).map(|us| us / 1000.0), gain_db: pick(2, gain_db), temp_c: pick(4, temp_c) }
}

pub fn roi_args(roi: Option<Roi>) -> Option<(c_int, c_int)> {
    match roi {
        None => Some((0, 0)),
        Some(r) if r.ok() => Some((c_int::try_from(r.w).ok()?, c_int::try_from(r.h).ok()?)),
        Some(_) => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Cv,
    Bayer,
    Pylon(u32),
    PylonReq,
}

pub struct Capture {
    h: NonNull<c_void>,
    kind: Kind,
}

impl Capture {
    pub fn open(t: &Target) -> Option<Capture> {
        let (p, kind) = match t {
            Target::Index(i) => (unsafe { sb_camera_open(*i, std::ptr::null()) }, Kind::Cv),
            Target::Url(u) => {
                let c = CString::new(u.as_bytes()).ok()?;
                (unsafe { sb_camera_open(-1, c.as_ptr()) }, Kind::Cv)
            }
            Target::Bayer(pipe) => {
                let c = CString::new(pipe.as_bytes()).ok()?;
                (unsafe { sb_camera_open_gst(c.as_ptr()) }, Kind::Bayer)
            }
            Target::Pylon(fps, roi) => {
                let serial = std::env::var(BASLER_SERIAL_ENV).unwrap_or_default();
                return Capture::open_pylon(*fps, *roi, &serial);
            }
            Target::PylonReq { roi, .. } => {
                let serial = std::env::var(BASLER_SERIAL_ENV).unwrap_or_default();
                return Capture::open_pylon_req(*roi, &serial);
            }
        };
        NonNull::new(p).map(|h| Capture { h, kind })
    }

    pub fn open_pylon(fps: u32, roi: Option<Roi>, serial: &str) -> Option<Capture> {
        let f = c_int::try_from(fps).ok()?;
        let (w, h) = roi_args(roi)?;
        let s = CString::new(serial).ok()?;
        let p = unsafe { sb_pylon_open(f, s.as_ptr(), 0, w, h) };
        NonNull::new(p).map(|h| Capture { h, kind: Kind::Pylon(fps) })
    }

    pub fn open_pylon_req(roi: Option<Roi>, serial: &str) -> Option<Capture> {
        let (w, h) = roi_args(roi)?;
        let s = CString::new(serial).ok()?;
        let p = unsafe { sb_pylon_open(0, s.as_ptr(), 1, w, h) };
        NonNull::new(p).map(|h| Capture { h, kind: Kind::PylonReq })
    }

    pub fn open_tuned(t: &Target, over: &OpenOver) -> Option<Capture> {
        let (fps, roi, trigger, kind) = match t {
            Target::Pylon(fps, roi) => (*fps, *roi, 0, Kind::Pylon(*fps)),
            Target::PylonReq { roi, .. } => (0, *roi, 1, Kind::PylonReq),
            _ => return Capture::open(t),
        };
        let roi = over.size.map(|(w, h)| Roi { w, h }).or(roi);
        let (w, h) = roi_args(roi)?;
        let serial = CString::new(std::env::var(BASLER_SERIAL_ENV).unwrap_or_default()).ok()?;
        let pixfmt = over.pixfmt.as_deref().map(CString::new).transpose().ok()?;
        let f = c_int::try_from(fps).ok()?;
        let p = unsafe { sb_pylon_open2(f, serial.as_ptr(), trigger, w, h, pixfmt.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()), over.fps.unwrap_or(0.0)) };
        NonNull::new(p).map(|h| Capture { h, kind })
    }

    pub fn skipped(&self) -> u64 {
        match self.kind {
            Kind::Pylon(_) | Kind::PylonReq => unsafe { sb_pylon_skipped(self.h.as_ptr()) },
            Kind::Cv | Kind::Bayer => 0,
        }
    }

    pub fn setup(&mut self, s: &Setup) {
        if let Kind::Pylon(_) | Kind::PylonReq = self.kind {
            return;
        }
        let (w, h) = s.mjpg.map_or((0, 0), |(w, h)| (c_int::try_from(w).unwrap_or(0), c_int::try_from(h).unwrap_or(0)));
        unsafe { sb_camera_setup(self.h.as_ptr(), s.buffer_size.unwrap_or(0), w, h) };
    }
}

impl Frames for Capture {
    fn fps(&self) -> f64 {
        match self.kind {
            Kind::Pylon(fps) => f64::from(fps),
            Kind::PylonReq => 0.0,
            Kind::Cv | Kind::Bayer => unsafe { sb_camera_fps(self.h.as_ptr()) },
        }
    }

    fn request(&mut self) -> bool {
        match self.kind {
            Kind::PylonReq => unsafe { sb_pylon_request(self.h.as_ptr()) == 1 },
            Kind::Cv | Kind::Bayer | Kind::Pylon(_) => true,
        }
    }

    fn stats(&mut self) -> Option<CamStats> {
        match self.kind {
            Kind::Pylon(_) | Kind::PylonReq => {
                let (mut e, mut g, mut t) = (f64::NAN, f64::NAN, f64::NAN);
                let bits = unsafe { sb_pylon_stats(self.h.as_ptr(), &mut e, &mut g, &mut t) };
                Some(stats_from(bits, e, g, t))
            }
            Kind::Cv | Kind::Bayer => None,
        }
    }

    fn name(&mut self) -> Option<String> {
        match self.kind {
            Kind::Pylon(_) | Kind::PylonReq => {
                let mut text = vec![0u8; 256];
                let ok = unsafe { sb_pylon_name(self.h.as_ptr(), text.as_mut_ptr() as *mut c_char, text.len() as c_int) } == 1;
                name_from(ok, &text)
            }
            Kind::Cv | Kind::Bayer => None,
        }
    }

    fn knobs(&mut self) -> Option<&mut dyn Knobs> {
        match self.kind {
            Kind::Pylon(_) | Kind::PylonReq => Some(self as &mut dyn Knobs),
            Kind::Cv | Kind::Bayer => None,
        }
    }

    fn read(&mut self) -> Option<Image> {
        let (mut w, mut h) = (0, 0);
        let m = unsafe {
            match self.kind {
                Kind::Cv => sb_camera_read(self.h.as_ptr(), &mut w, &mut h),
                Kind::Bayer => sb_camera_read_bayer(self.h.as_ptr(), &mut w, &mut h),
                Kind::Pylon(_) | Kind::PylonReq => sb_pylon_read(self.h.as_ptr(), &mut w, &mut h),
            }
        };
        take_mat(m, w, h)
    }
}

impl Knobs for Capture {
    fn knob_read(&mut self, name: &str) -> Option<Reading> {
        if !matches!(self.kind, Kind::Pylon(_) | Kind::PylonReq) {
            return None;
        }
        let n = CString::new(name).ok()?;
        let mut out = [0f64; 4];
        let mut text = vec![0u8; 1024];
        let flags = unsafe { sb_pylon_feature(self.h.as_ptr(), n.as_ptr(), out.as_mut_ptr(), text.as_mut_ptr() as *mut c_char, text.len() as c_int) };
        let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
        tuning::reading_from(name, flags, out, &String::from_utf8_lossy(&text[..end]))
    }

    fn knob_write(&mut self, name: &str, v: &FVal) -> Result<(), String> {
        if !matches!(self.kind, Kind::Pylon(_) | Kind::PylonReq) {
            return Err("이 카메라는 튜닝하지 않습니다".into());
        }
        let n = CString::new(name).map_err(|_| "이름이 틀림".to_string())?;
        let (num, text) = match v {
            FVal::Text(t) => (0.0, Some(CString::new(t.as_str()).map_err(|_| "값이 틀림".to_string())?)),
            other => (other.num().unwrap_or(0.0), None),
        };
        let mut err = vec![0u8; 512];
        let ok = unsafe { sb_pylon_set(self.h.as_ptr(), n.as_ptr(), num, text.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()), err.as_mut_ptr() as *mut c_char, err.len() as c_int) };
        if ok == 1 {
            return Ok(());
        }
        let end = err.iter().position(|b| *b == 0).unwrap_or(err.len());
        let why = String::from_utf8_lossy(&err[..end]).trim().to_string();
        Err(if why.is_empty() { "카메라가 받지 않았습니다".into() } else { why })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        match self.kind {
            Kind::Pylon(_) | Kind::PylonReq => unsafe { sb_pylon_close(self.h.as_ptr()) },
            Kind::Cv | Kind::Bayer => unsafe { sb_camera_release(self.h.as_ptr()) },
        }
    }
}

pub fn path_kind(raw: &str) -> PathKind {
    match std::fs::metadata(if raw.is_empty() { "." } else { raw }) {
        Ok(m) if m.is_dir() => PathKind::Dir,
        Ok(m) if m.is_file() => PathKind::File,
        _ => PathKind::Other,
    }
}

pub fn list_names(dir: &Path) -> std::io::Result<Vec<String>> {
    Ok(std::fs::read_dir(dir)?.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
}

pub fn find_usb_camera() -> Option<String> {
    let base = Path::new("/sys/class/video4linux");
    let nodes: Vec<(String, String)> = std::fs::read_dir(base)
        .map(|rd| {
            rd.filter_map(|e| {
                let e = e.ok()?;
                let name = e.file_name().into_string().ok()?;
                let driver = std::fs::canonicalize(e.path().join("device").join("driver")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                Some((name, driver))
            })
            .collect()
        })
        .unwrap_or_default();
    first_working(&usb_candidates(&nodes), |n| {
        target_of(n).ok().and_then(|t| Capture::open(&t)).and_then(|mut c| c.read()).is_some()
    })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
#[derive(Clone, Debug)]
enum Log {
    State(State),
    Sleep(Duration),
    Call(&'static str),
    WaitDrawn { k: u64, drawn: bool },
}

struct Shared {
    state: Mutex<State>,
    alive: Mutex<bool>,
    wake: Condvar,
    logged: Mutex<Option<LogKind>>,
    drawn: Arc<Drawn>,
    revive_file: Option<PathBuf>,
    usb_root: PathBuf,
    rv: Mutex<Option<Reviver>>,
    dead: AtomicBool,
    born: Instant,
    watch_loss: bool,
    look: Mutex<Look>,
    tuner: Arc<Tuner>,
    #[cfg(test)]
    said: Mutex<Vec<String>>,
    #[cfg(test)]
    noted: Mutex<Vec<String>>,
    #[cfg(test)]
    paints: Mutex<std::collections::VecDeque<bool>>,
    #[cfg(test)]
    trace: Mutex<Vec<Log>>,
    #[cfg(test)]
    instant: bool,
    #[cfg(test)]
    t0: Instant,
    #[cfg(test)]
    slept: Mutex<Duration>,
}

impl Shared {
    fn new() -> Shared {
        Shared {
            state: Mutex::new(State::default()),
            alive: Mutex::new(true),
            wake: Condvar::new(),
            logged: Mutex::new(None),
            drawn: Arc::new(Drawn::default()),
            revive_file: None,
            usb_root: PathBuf::from(USB_DEVICES),
            rv: Mutex::new(None),
            dead: AtomicBool::new(false),
            born: Instant::now(),
            watch_loss: true,
            look: Mutex::new(Look::default()),
            tuner: Arc::new(Tuner::default()),
            #[cfg(test)]
            said: Mutex::new(vec![]),
            #[cfg(test)]
            noted: Mutex::new(vec![]),
            #[cfg(test)]
            paints: Mutex::new(Default::default()),
            #[cfg(test)]
            trace: Mutex::new(vec![]),
            #[cfg(test)]
            instant: false,
            #[cfg(test)]
            t0: Instant::now(),
            #[cfg(test)]
            slept: Mutex::new(Duration::ZERO),
        }
    }

    fn apply(&self, ev: Event) {
        self.apply_shown(ev, None);
    }

    fn apply_shown(&self, ev: Event, shown: Option<&str>) {
        self.say(&ev);
        if matches!(ev, Event::Crashed { .. }) {
            self.dead.store(true, Ordering::SeqCst);
        }
        let mut g = lock(&self.state);
        let s = std::mem::take(&mut *g).apply(ev, Instant::now());
        *g = match shown {
            Some(t) => s.say(t.to_string()),
            None => s,
        };
        #[cfg(test)]
        lock(&self.trace).push(Log::State(g.clone()));
    }

    fn now(&self) -> Instant {
        #[cfg(test)]
        if self.instant {
            return self.t0 + *lock(&self.slept);
        }
        Instant::now()
    }

    fn say(&self, ev: &Event) {
        let mut last = lock(&self.logged);
        if let Some((kind, line)) = log_line(*last, ev) {
            *last = Some(kind);
            #[cfg(test)]
            lock(&self.said).push(line);
            #[cfg(not(test))]
            {
                use std::io::Write;
                let _ = writeln!(std::io::stdout(), "{line}");
            }
        }
    }

    fn alive(&self) -> bool {
        *lock(&self.alive)
    }

    fn k(&self) -> u64 {
        lock(&self.state).k
    }

    fn wait_drawn(&self, k: u64, timeout: Duration) -> bool {
        #[cfg(test)]
        if self.instant {
            if lock(&self.paints).pop_front() == Some(true) {
                self.drawn.mark(k);
            }
            let drawn = self.drawn.get() >= k;
            lock(&self.trace).push(Log::WaitDrawn { k, drawn });
            return drawn;
        }
        let drawn = self.drawn.wait(k, timeout);
        #[cfg(test)]
        lock(&self.trace).push(Log::WaitDrawn { k, drawn });
        drawn
    }

    fn note(&self, line: String) {
        #[cfg(test)]
        lock(&self.noted).push(line);
        #[cfg(not(test))]
        {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "{line}");
        }
    }

    fn pause(&self, d: Duration) -> bool {
        #[cfg(test)]
        {
            lock(&self.trace).push(Log::Sleep(d));
            if self.instant {
                *lock(&self.slept) += d;
                return self.alive();
            }
        }
        let g = lock(&self.alive);
        let (g, _) = self.wake.wait_timeout_while(g, d, |alive| *alive).unwrap_or_else(|e| e.into_inner());
        *g
    }

    fn stop(&self) {
        *lock(&self.alive) = false;
        self.wake.notify_all();
        self.drawn.close();
    }

    fn rest(&self, d: Duration) -> bool {
        let g = lock(&self.alive);
        let (g, _) = self.wake.wait_timeout_while(g, d, |alive| *alive).unwrap_or_else(|e| e.into_inner());
        *g
    }

    fn revive_bad(&self, ev: Event) {
        let mut g = lock(&self.rv);
        match g.as_mut() {
            Some(r) => r.bad(self, ev),
            None => {
                drop(g);
                self.apply(ev);
            }
        }
    }

    fn revive_good(&self) {
        if let Some(r) = lock(&self.rv).as_mut() {
            r.good(self);
        }
    }

    fn revive_tick(&self) {
        if let Some(r) = lock(&self.rv).as_mut() {
            r.tick(self);
        }
    }

    fn loss(&self) -> Option<Loss> {
        if !self.watch_loss {
            return None;
        }
        let rv = lock(&self.rv);
        let st = lock(&self.state);
        loss_of(&st, self.dead.load(Ordering::SeqCst), rv.as_ref().map(Reviver::peek), self.born, self.now())
    }

    fn show_down(&self, text: &str) {
        let mut g = lock(&self.state);
        if g.ok || g.status == text {
            return;
        }
        *g = std::mem::take(&mut *g).say(text.to_string());
        #[cfg(test)]
        lock(&self.trace).push(Log::State(g.clone()));
    }

    fn frame_seen(&self) {
        let now = self.now();
        push_time(&mut lock(&self.look).times, now);
    }

    fn info(&self) -> CamInfo {
        let now = self.now();
        let g = lock(&self.look);
        CamInfo {
            focus: g.focus,
            brightness: g.brightness,
            fps: g.counting.then(|| fps_of(&g.times, now)),
            basler: g.basler,
            stats: if g.basler { g.stats } else { CamStats::default() },
        }
    }

    fn measure(&self) {
        let (img, k) = lock(&self.state).peek();
        let Some(img) = img else { return };
        if lock(&self.look).measured_k == Some(k) {
            return;
        }
        let (focus, bright) = (focus_score(&img), brightness(&img));
        if self.tuner.watching(Instant::now()) {
            self.tuner.put_tone(tuning::tone(&img));
        }
        let mut g = lock(&self.look);
        g.focus = focus;
        g.brightness = bright;
        g.measured_k = Some(k);
    }

    fn tune_opened<C: Frames>(&self, cam: &mut C) {
        let Some(k) = cam.knobs() else { return };
        let live = self.tuner.live();
        let errs = self.tuner.opened(k, self.now());
        if !live.is_empty() {
            let name = if live.name.is_empty() { "이름 없음".to_string() } else { live.name.clone() };
            self.note(format!("[카메라 튜닝] 열 때 튜닝 '{name}' 을 걸었습니다 (값 {}개, 걸지 못한 것 {}개)", live.values.len(), errs.len()));
        }
        if !errs.is_empty() {
            self.note(format!("[카메라 튜닝] 걸지 못한 값: {}", errs.join(" / ")));
        }
        if let Some(line) = self.tuner.take_ranges_line() {
            self.note(line);
        }
    }

    fn tune_tick<C: Frames>(&self, cam: &mut C) -> bool {
        let Some(k) = cam.knobs() else { return false };
        if self.tuner.tick(k, self.now()) == Tick::Reopen {
            self.note("[카메라 튜닝] 사진 크기나 화소 형식을 바꾸려고 카메라를 다시 엽니다 (끊김으로 세지 않습니다)".to_string());
            return true;
        }
        false
    }
}

#[derive(Debug, Default)]
struct Look {
    times: VecDeque<Instant>,
    counting: bool,
    basler: bool,
    stats: CamStats,
    name: Option<String>,
    focus: Option<f64>,
    brightness: Option<f64>,
    measured_k: Option<u64>,
}

pub fn write_revive_request(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = revive_tmp_path(path);
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub fn basler_on_usb(root: &Path) -> bool {
    let Ok(dir) = std::fs::read_dir(root) else { return false };
    dir.flatten().any(|e| std::fs::read_to_string(e.path().join("idVendor")).is_ok_and(|id| is_basler_vendor(&id)))
}

pub fn revive_from_env() -> Option<PathBuf> {
    revive_switch(std::env::var(REVIVE_SWITCH_ENV).ok().as_deref()).then(|| revive_path(std::env::var(REVIVE_FILE_ENV).ok().as_deref()))
}

struct Reviver {
    on: bool,
    file: Option<PathBuf>,
    usb: PathBuf,
    hist: ReviveHist,
    last: ReviveStep,
    cut_failed: bool,
    told_write: bool,
    told_give_up: bool,
    told_absent: bool,
}

impl Reviver {
    fn new(sh: &Shared, source: &Source) -> Reviver {
        let on = revive_on(source, sh.revive_file.is_some());
        if let (true, Some(f)) = (on, &sh.revive_file) {
            sh.note(format!("[카메라 살리기] 켜짐: 끊긴 뒤 {}초 동안 화면이 없으면 {} 를 만들어 USB 전원을 끊었다 켭니다", REVIVE_AFTER.as_secs(), f.display()));
        }
        Reviver { on, file: sh.revive_file.clone(), usb: sh.usb_root.clone(), hist: ReviveHist::default(), last: ReviveStep::Retry, cut_failed: false, told_write: false, told_give_up: false, told_absent: false }
    }

    fn peek(&self) -> ReviveNow<'_> {
        ReviveNow { hist: &self.hist, last: self.last, on: self.on, can_cut: !self.cut_failed }
    }

    fn good(&mut self, sh: &Shared) {
        if !self.on {
            return;
        }
        let (hist, back) = std::mem::take(&mut self.hist).good(sh.now());
        self.hist = hist;
        self.last = ReviveStep::Retry;
        self.told_give_up = false;
        self.told_absent = false;
        if let Some(after) = back {
            sh.note(revive_back_line(after));
        }
    }

    fn bad(&mut self, sh: &Shared, ev: Event) {
        if !self.on {
            return sh.apply(ev);
        }
        let now = sh.now();
        let present = basler_on_usb(&self.usb);
        self.hist = std::mem::take(&mut self.hist).bad(now, matches!(ev, Event::OpenFailed { .. })).seen(now, present);
        let step = self.decide(sh, now, present);
        sh.apply_shown(ev, revive_text(step));
    }

    fn tick(&mut self, sh: &Shared) {
        if !self.on || self.hist.failing_since.is_none() {
            return;
        }
        if lock(&sh.state).ok {
            return;
        }
        let now = sh.now();
        let present = basler_on_usb(&self.usb);
        self.hist = std::mem::take(&mut self.hist).seen(now, present);
        if let Some(text) = revive_text(self.decide(sh, now, present)) {
            sh.show_down(text);
        }
    }

    fn decide(&mut self, sh: &Shared, now: Instant, present: bool) -> ReviveStep {
        let step = revive_step(true, present, &self.hist, now);
        self.last = step;
        match step {
            ReviveStep::Request => {
                if !self.request(sh, now) {
                    self.last = ReviveStep::Retry;
                    return ReviveStep::Retry;
                }
            }
            ReviveStep::GiveUp if !self.told_give_up => {
                self.told_give_up = true;
                sh.note(revive_give_up_line(self.hist.in_last_hour(now)));
            }
            ReviveStep::Absent if !self.told_absent => {
                self.told_absent = true;
                sh.note(revive_absent_line());
            }
            _ => {}
        }
        step
    }

    fn request(&mut self, sh: &Shared, now: Instant) -> bool {
        let Some(path) = &self.file else { return false };
        let reason = self.hist.reason();
        let text = revive_request_text(&crate::store::DateTime::now_local().iso_seconds(), &reason);
        match write_revive_request(path, &text) {
            Ok(()) => {
                let down = self.hist.down_for(now);
                self.hist = std::mem::take(&mut self.hist).requested(now);
                self.cut_failed = false;
                sh.note(revive_request_line(self.hist.total, down, &reason));
                true
            }
            Err(e) => {
                self.cut_failed = true;
                if !self.told_write {
                    self.told_write = true;
                    sh.note(revive_write_failed_line(path, &e.to_string()));
                }
                false
            }
        }
    }
}

fn run_folder(sh: &Shared, dir: &Path, source: &str, p: &Params) {
    let mut cur = Cursor::default();
    while sh.alive() {
        let names = match list_names(dir) {
            Ok(n) => n,
            Err(e) => return sh.apply(Event::Crashed { why: py_os_error(e.raw_os_error(), &e.to_string(), &py_path(source)) }),
        };
        let (ev, next, wait) = folder_step(source, names, cur, |name| read_photo(&dir.join(name)), p);
        cur = next;
        sh.apply(ev);
        if !wait.is_zero() {
            sh.pause(wait);
        }
    }
}

fn run_capture<C, O, U>(sh: &Shared, plan: &Plan, p: &Params, mut open: O, mut find_usb: U)
where
    C: Frames,
    O: FnMut(&Target, &Setup) -> Option<C>,
    U: FnMut() -> Option<String>,
{
    let file = plan.file;
    let rv = Reviver::new(sh, &plan.source);
    *lock(&sh.rv) = Some(rv);
    {
        let mut look = lock(&sh.look);
        look.counting = true;
        look.basler = matches!(plan.source, Source::Basler(..) | Source::BaslerReq(..));
    }
    while sh.alive() {
        let src = match &plan.source {
            Source::Auto => match find_usb() {
                Some(s) => s,
                None => {
                    sh.apply(Event::NoUsbCamera);
                    sh.pause(p.retry);
                    continue;
                }
            },
            Source::Device(_) | Source::Stream(_) | Source::Basler(..) | Source::BaslerReq(..) | Source::Aravis(_) => plan.raw.clone(),
            Source::Folder(_) => return,
        };
        let target = match target_for(&plan.source, &src) {
            Ok(t) => t,
            Err(why) => return sh.apply(Event::Crashed { why }),
        };
        let Some(mut cap) = open(&target, &setup_for(&target, file, p)) else {
            if let Some(line) = sh.tuner.open_failed() {
                sh.note(format!("[카메라 튜닝] {line}"));
                continue;
            }
            sh.revive_bad(Event::OpenFailed { src });
            sh.pause(p.retry);
            continue;
        };
        sh.apply(Event::Opened { video: file.then(|| py_name(&plan.raw)) });
        sh.tune_opened(&mut cap);
        if let Target::PylonReq { cap: most, .. } = target {
            let again = run_requests(sh, &mut cap, &src, most, p);
            drop(cap);
            sh.tuner.closed();
            if !again {
                sh.pause(reopen_wait(false, p));
            }
            continue;
        }
        let wait = frame_wait(cap.fps(), p);
        let mut first = true;
        let mut stats_at = None;
        let mut again = false;
        while sh.alive() {
            let Some(img) = cap.read() else {
                if !file {
                    sh.revive_bad(Event::Broken);
                }
                break;
            };
            let (w, h) = (img.w, img.h);
            sh.apply(Event::Frame { img: Arc::new(img) });
            sh.revive_good();
            got_frame(sh, &mut cap, &mut stats_at);
            if first && !file {
                sh.apply(Event::Connected { src: src.clone(), w, h });
                first = false;
            }
            if sh.tune_tick(&mut cap) {
                again = true;
                break;
            }
            if file {
                sh.pause(wait);
            }
        }
        drop(cap);
        sh.tuner.closed();
        if !again {
            sh.pause(reopen_wait(file, p));
        }
    }
}

fn run_requests<C: Frames>(sh: &Shared, cam: &mut C, src: &str, cap: Option<u32>, p: &Params) -> bool {
    let mut first = true;
    let mut stats = ReqStats::new(Instant::now());
    let mut stats_at = None;
    while sh.alive() {
        let asked = Instant::now();
        if !cam.request() {
            sh.revive_bad(Event::Broken);
            return false;
        }
        let Some(img) = cam.read() else {
            sh.revive_bad(Event::Broken);
            return false;
        };
        let (w, h) = (img.w, img.h);
        sh.apply(Event::Frame { img: Arc::new(img) });
        sh.revive_good();
        got_frame(sh, cam, &mut stats_at);
        let k = sh.k();
        if first {
            sh.apply(Event::Connected { src: src.to_string(), w, h });
            first = false;
        }
        let t = Instant::now();
        let drawn = sh.wait_drawn(k, p.draw_wait);
        let (next, line) = stats.add(t.elapsed(), !drawn, Instant::now());
        stats = next;
        if let Some(line) = line {
            sh.note(line);
        }
        if sh.tune_tick(cam) {
            return true;
        }
        let rest = req_pace(cap, asked.elapsed());
        if !rest.is_zero() {
            sh.pause(rest);
        }
    }
    false
}

fn got_frame<C: Frames>(sh: &Shared, cam: &mut C, stats_at: &mut Option<Instant>) {
    sh.frame_seen();
    let now = sh.now();
    if due(*stats_at, now, STATS_EVERY) {
        *stats_at = Some(now);
        if let Some(s) = cam.stats() {
            lock(&sh.look).stats = s;
        }
        let name = cam.name();
        let mut look = lock(&sh.look);
        if look.name != name {
            look.name = name;
        }
    }
}

fn run_watch(sh: &Shared, every: Duration) {
    let mut n: u64 = 0;
    while sh.rest(every) {
        n += 1;
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            sh.measure();
            if n.is_multiple_of(WATCH_REVIVE_TICKS) {
                sh.revive_tick();
            }
        }));
    }
}

fn run(sh: &Shared, plan: Result<Plan, String>, p: &Params) {
    let body = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &plan {
        Err(why) => sh.apply(Event::Crashed { why: why.clone() }),
        Ok(Plan { source: Source::Folder(dir), raw, .. }) => run_folder(sh, dir, raw, p),
        Ok(plan) => run_capture(
            sh,
            plan,
            p,
            |t, s| {
                let mut c = Capture::open_tuned(t, &sh.tuner.open_over())?;
                c.setup(s);
                Some(c)
            },
            find_usb_camera,
        ),
    }));
    if let Err(e) = body {
        let why = e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default();
        sh.apply(Event::Crashed { why });
    }
}

pub struct Camera {
    shared: Arc<Shared>,
    still: bool,
    request: bool,
    thread: Option<JoinHandle<()>>,
    watch: Option<JoinHandle<()>>,
    tunable: bool,
}

impl Camera {
    pub fn start(source: &str, folder_interval: Duration, size: (u32, u32)) -> Camera {
        Camera::start_with(source, Params { folder_interval, size, ..Params::default() })
    }

    pub fn start_with(source: &str, p: Params) -> Camera {
        Camera::start_tuned(source, p, Tuning::default())
    }

    pub fn start_tuned(source: &str, p: Params, tuning: Tuning) -> Camera {
        let plan = parse_source(source, path_kind(source));
        let still = plan.as_ref().is_ok_and(Plan::still);
        let request = plan.as_ref().is_ok_and(Plan::request);
        let tunable = plan.as_ref().is_ok_and(|pl| matches!(pl.source, Source::Basler(..) | Source::BaslerReq(..)));
        let shared = Arc::new(Shared { revive_file: revive_from_env(), tuner: Arc::new(Tuner::new(tuning)), watch_loss: watch_loss(&plan), ..Shared::new() });
        let sh = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("camera".into()).spawn(move || run(&sh, plan, &p));
        let thread = match thread {
            Ok(t) => Some(t),
            Err(e) => {
                shared.apply(Event::Crashed { why: e.to_string() });
                None
            }
        };
        let sh = Arc::clone(&shared);
        let watch = std::thread::Builder::new().name("camera-watch".into()).spawn(move || run_watch(&sh, WATCH_EVERY)).ok();
        Camera { shared, still, request, thread, watch, tunable }
    }

    pub fn tuner(&self) -> Option<Arc<Tuner>> {
        self.tunable.then(|| Arc::clone(&self.shared.tuner))
    }

    pub fn info(&self) -> CamInfo {
        self.shared.info()
    }

    pub fn name(&self) -> Option<String> {
        lock(&self.shared.look).name.clone()
    }

    pub fn latest(&self, since_k: u64) -> Option<(Arc<Image>, u64)> {
        lock(&self.shared.state).latest(since_k)
    }

    pub fn peek(&self) -> (Option<Arc<Image>>, u64) {
        lock(&self.shared.state).peek()
    }

    pub fn latest_at(&self, since_k: u64) -> (Option<Arc<Image>>, u64, Option<Instant>) {
        lock(&self.shared.state).latest_at(since_k)
    }

    pub fn peek_at(&self) -> (Option<Arc<Image>>, u64, Option<Instant>) {
        lock(&self.shared.state).peek_at()
    }

    pub fn frame_time(&self) -> Option<Instant> {
        lock(&self.shared.state).t
    }

    pub fn status(&self) -> String {
        lock(&self.shared.state).status.clone()
    }

    pub fn ok(&self) -> bool {
        lock(&self.shared.state).ok
    }

    pub fn loss(&self) -> Option<Loss> {
        self.shared.loss()
    }

    pub fn still(&self) -> bool {
        self.still
    }

    pub fn drawn(&self) -> Option<Arc<Drawn>> {
        self.request.then(|| Arc::clone(&self.shared.drawn))
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.shared.stop();
        if let Some(t) = self.watch.take() {
            let _ = t.join();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn img(w: usize, h: usize, v: u8) -> Image {
        Image { w, h, bgr: vec![v; w * h * 3] }
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn fast() -> Params {
        Params {
            folder_interval: Duration::from_millis(5),
            retry: Duration::from_millis(5),
            reopen_camera: Duration::from_millis(1),
            reopen_file: Duration::from_millis(1),
            ..Params::default()
        }
    }

    #[test]
    fn parse_source_follows_python_order() {
        let p = parse_source("auto", PathKind::Other).unwrap();
        assert_eq!((p.source, p.file), (Source::Auto, false));
        let p = parse_source("007", PathKind::Other).unwrap();
        assert_eq!((p.source, p.raw.as_str()), (Source::Device(7), "007"));
        assert_eq!(parse_source("rtsp://cam/1", PathKind::Other).unwrap().source, Source::Stream("rtsp://cam/1".into()));
        assert_eq!(parse_source("-1", PathKind::Other).unwrap().source, Source::Stream("-1".into()));
        assert_eq!(parse_source(" 1", PathKind::Other).unwrap().source, Source::Stream(" 1".into()));
    }

    #[test]
    fn parse_source_directory_wins_and_empty_is_cwd() {
        assert_eq!(parse_source("auto", PathKind::Dir).unwrap().source, Source::Folder("auto".into()));
        assert_eq!(parse_source("3", PathKind::Dir).unwrap().source, Source::Folder("3".into()));
        let p = parse_source("", PathKind::Dir).unwrap();
        assert_eq!(p.source, Source::Folder(".".into()));
        assert!(p.still() && !p.file);
    }

    #[test]
    fn parse_source_regular_file_is_video_with_its_own_rules() {
        let p = parse_source("clip.mp4", PathKind::File).unwrap();
        assert_eq!((p.source, p.file), (Source::Stream("clip.mp4".into()), true));
        let p = parse_source("5", PathKind::File).unwrap();
        assert_eq!((&p.source, p.file), (&Source::Device(5), true));
        assert!(!p.still());
    }

    #[test]
    fn parse_source_rejects_number_beyond_c_int() {
        assert_eq!(parse_source("2147483647", PathKind::Other).unwrap().source, Source::Device(2147483647));
        assert!(parse_source("2147483648", PathKind::Other).is_err());
        assert!(parse_source("99999999999999999999999", PathKind::Other).is_err());
    }

    #[test]
    fn is_digits_is_ascii_and_nonempty() {
        assert!(is_digits("0099"));
        assert!(!is_digits(""));
        assert!(!is_digits("1.0"));
        assert!(!is_digits("+1"));
        assert!(!is_digits("٣"));
    }

    #[test]
    fn target_of_digits_or_url() {
        assert_eq!(target_of("07"), Ok(Target::Index(7)));
        assert_eq!(target_of("a.mp4"), Ok(Target::Url("a.mp4".into())));
        assert_eq!(target_of(""), Ok(Target::Url("".into())));
        assert!(target_of("3000000000").is_err());
    }

    #[test]
    fn setup_for_matches_python_conditions() {
        let p = Params::default();
        assert_eq!(setup_for(&Target::Index(0), false, &p), Setup { buffer_size: Some(1), mjpg: Some((1920, 1080)) });
        assert_eq!(setup_for(&Target::Url("rtsp://x".into()), false, &p), Setup { buffer_size: Some(1), mjpg: None });
        assert_eq!(setup_for(&Target::Index(0), true, &p), Setup { buffer_size: None, mjpg: None });
        let half = Params { size: (1280, 0), ..Params::default() };
        assert_eq!(setup_for(&Target::Index(0), false, &half).mjpg, None);
    }

    #[test]
    fn py_path_and_name_like_purepath() {
        let cases = [("a.", "a.", "a."), ("x/", "x", "x"), ("//a//b/./c/", "//a/b/c", "c"), ("", ".", ""), ("/", "/", ""), ("a/..", "a/..", ".."), ("///x", "/x", "x"), ("./", ".", "")];
        for (s, p, n) in cases {
            assert_eq!((py_path(s), py_name(s)), (p.to_string(), n.to_string()), "{s:?}");
        }
    }

    #[test]
    fn py_suffix_rules() {
        assert_eq!(py_suffix("a.JPG"), ".JPG");
        assert_eq!(py_suffix("h.tar.jpg"), ".jpg");
        assert_eq!(py_suffix(".jpg"), "");
        assert_eq!(py_suffix("e."), "");
        assert_eq!(py_suffix("f"), "");
        assert_eq!(py_suffix("a..bmp"), ".bmp");
        assert_eq!(py_suffix("가.jpg"), ".jpg");
        assert_eq!(py_suffix(""), "");
    }

    #[test]
    fn folder_files_filters_and_sorts_like_python() {
        let got = folder_files(names(&["b.jpg", ".h.jpg", "10.jpg", "9.PNG", "x.gif", "A.jpeg", "j.JPEG ", "가.bmp", "a.jpg"]));
        assert_eq!(got, names(&["10.jpg", "9.PNG", "A.jpeg", "a.jpg", "b.jpg", "가.bmp"]));
        assert!(folder_files(vec![]).is_empty());
        assert!(folder_files(names(&[".jpg", "notes.txt"])).is_empty());
    }

    #[test]
    fn folder_tick_cycles_and_counts_like_python() {
        let files = names(&["a.jpg", "b.jpg", "c.jpg"]);
        let ok = |_: &str| Some(img(2, 1, 0));
        let mut i = 0;
        let mut seen = vec![];
        for _ in 0..4 {
            let (ev, next) = folder_tick("dir", &files, i, ok);
            seen.push(message(&ev).unwrap());
            i = next;
        }
        assert_eq!(seen, ["사진 폴더 1/3: a.jpg", "사진 폴더 2/3: b.jpg", "사진 폴더 3/3: c.jpg", "사진 폴더 1/3: a.jpg"]);
        assert_eq!(i, 4);
    }

    #[test]
    fn folder_tick_skip_still_advances_empty_does_not() {
        let files = names(&["a.jpg", "bad.jpg"]);
        let (ev, next) = folder_tick("dir", &files, 1, |n: &str| (n != "bad.jpg").then(|| img(1, 1, 0)));
        assert_eq!(message(&ev).unwrap(), "읽을 수 없는 사진을 건너뜁니다: bad.jpg");
        assert_eq!(next, 2);
        let (ev, next) = folder_tick("tests/x", &[], 5, |_: &str| -> Option<Image> { panic!("빈 폴더는 읽지 않는다") });
        assert_eq!(message(&ev).unwrap(), "사진 폴더가 비어 있습니다: tests/x");
        assert_eq!(next, 5);
    }

    #[test]
    fn folder_tick_list_shrinking_wraps_index() {
        let (ev, _) = folder_tick("d", &names(&["a.jpg"]), 7, |_: &str| Some(img(1, 1, 0)));
        assert_eq!(message(&ev).unwrap(), "사진 폴더 1/1: a.jpg");
        let (_, next) = folder_tick("d", &names(&["a.jpg"]), u64::MAX, |_: &str| Some(img(1, 1, 0)));
        assert_eq!(next, 0);
    }

    #[test]
    fn folder_step_counts_skips_and_picks_waits() {
        let p = fast();
        let all = names(&["b.jpg", "a.jpg", "x.txt"]);
        let bad = |_: &str| None;
        let (ev, cur, wait) = folder_step("d", all.clone(), Cursor::default(), bad, &p);
        assert_eq!((message(&ev).unwrap().as_str(), cur, wait), ("읽을 수 없는 사진을 건너뜁니다: a.jpg", Cursor { i: 1, skips: 1 }, Duration::ZERO));
        let (_, cur, wait) = folder_step("d", all.clone(), cur, bad, &p);
        assert_eq!((cur, wait), (Cursor { i: 2, skips: 2 }, p.folder_interval));
        let (ev, cur, wait) = folder_step("d", all.clone(), cur, |_: &str| Some(img(1, 1, 0)), &p);
        assert_eq!((message(&ev).unwrap().as_str(), cur, wait), ("사진 폴더 1/2: a.jpg", Cursor { i: 3, skips: 0 }, p.folder_interval));
        let (ev, cur2, wait) = folder_step("d", names(&["x.txt"]), cur, bad, &p);
        assert_eq!((message(&ev).unwrap().as_str(), cur2, wait), ("사진 폴더가 비어 있습니다: d", Cursor { i: 3, skips: 0 }, p.retry));
    }

    #[test]
    fn skip_guard_pauses_once_per_unreadable_round() {
        let p = fast();
        assert_eq!(skip_guard(0, 3, &p), Duration::ZERO);
        assert_eq!(skip_guard(2, 3, &p), Duration::ZERO);
        assert_eq!(skip_guard(3, 3, &p), p.folder_interval);
        assert_eq!(skip_guard(4, 3, &p), Duration::ZERO);
        assert_eq!(skip_guard(6, 3, &p), p.folder_interval);
        assert_eq!(skip_guard(1, 0, &p), Duration::ZERO);
    }

    #[test]
    fn usb_candidates_numeric_order_uvc_only() {
        let uvc = "/sys/bus/usb/drivers/uvcvideo".to_string();
        let nodes = vec![
            ("video10".to_string(), uvc.clone()),
            ("video2".to_string(), uvc.clone()),
            ("video0".to_string(), "/sys/bus/platform/drivers/rkisp_vir".to_string()),
            ("video07".to_string(), uvc.clone()),
            ("video-dec0".to_string(), uvc.clone()),
            ("video3".to_string(), "".to_string()),
            ("media0".to_string(), uvc.clone()),
            ("video7".to_string(), uvc.clone()),
        ];
        assert_eq!(usb_candidates(&nodes), names(&["2", "07", "7", "10"]));
        assert!(usb_candidates(&[]).is_empty());
    }

    #[test]
    fn usb_candidates_huge_numbers_do_not_overflow() {
        let uvc = "uvcvideo".to_string();
        let nodes = vec![("video100000000000000000000".to_string(), uvc.clone()), ("video99999999999999999999".to_string(), uvc)];
        assert_eq!(usb_candidates(&nodes), names(&["99999999999999999999", "100000000000000000000"]));
    }

    #[test]
    fn first_working_tries_in_order_and_stops() {
        let cands = names(&["1", "4", "6"]);
        let mut tried = vec![];
        let got = first_working(&cands, |c| {
            tried.push(c.to_string());
            c == "4"
        });
        assert_eq!(got.as_deref(), Some("4"));
        assert_eq!(tried, names(&["1", "4"]));
        assert_eq!(first_working(&cands, |_| false), None);
    }

    #[test]
    fn state_starts_connecting_without_frame() {
        let s = State::default();
        assert_eq!((s.status.as_str(), s.ok, s.k), ("연결 중", false, 0));
        assert!(s.latest(0).is_none() && s.peek().0.is_none());
    }

    #[test]
    fn put_counts_and_keeps_status_lost_clears_frame_keeps_k() {
        let now = Instant::now();
        let s = State::default().say("x".into()).put(Arc::new(img(1, 1, 7)), now);
        assert_eq!((s.k, s.ok, s.status.as_str(), s.t), (1, true, "x", Some(now)));
        let s = s.lost("끊김".into());
        assert_eq!((s.k, s.ok, s.status.as_str()), (1, false, "끊김"));
        assert!(s.frame.is_none());
        let s = s.put(Arc::new(img(1, 1, 8)), now);
        assert_eq!(s.k, 2);
    }

    #[test]
    fn latest_is_none_only_when_k_equals_since() {
        let a = Arc::new(img(2, 2, 1));
        let s = State::default().put(Arc::clone(&a), Instant::now());
        let (f, k) = s.latest(0).unwrap();
        assert_eq!(k, 1);
        assert!(Arc::ptr_eq(&f, &a));
        assert!(s.latest(1).is_none());
        assert!(s.latest(5).is_some());
        let (p, pk) = s.peek();
        assert!(p.is_some_and(|p| Arc::ptr_eq(&p, &a)) && pk == 1);
    }

    #[test]
    fn apply_sets_python_messages() {
        let now = Instant::now();
        let s = State::default().apply(Event::OpenFailed { src: "0099".into() }, now);
        assert_eq!((s.status.as_str(), s.ok), ("카메라를 열 수 없습니다: 0099 (2초 뒤 다시 시도)", false));
        let s = s.apply(Event::Opened { video: None }, now);
        assert_eq!(s.status, "카메라 연결 중");
        let s = s.apply(Event::Frame { img: Arc::new(img(4, 3, 0)) }, now);
        assert_eq!((s.status.as_str(), s.ok, s.k), ("카메라 연결 중", true, 1));
        let s = s.apply(Event::Connected { src: "0".into(), w: 4, h: 3 }, now);
        assert_eq!(s.status, "카메라 0 연결됨 (4x3)");
        let s = s.apply(Event::Broken, now);
        assert_eq!((s.status.as_str(), s.ok, s.frame.is_none()), ("카메라 화면이 끊겼습니다. 다시 연결합니다", false, true));
        let s = s.apply(Event::Opened { video: Some("a b.avi".into()) }, now);
        assert_eq!(s.status, "영상 파일: a b.avi");
        assert_eq!(State::default().apply(Event::NoUsbCamera, now).status, "USB 카메라를 찾지 못했습니다 (2초 뒤 다시 찾음)");
        assert_eq!(State::default().apply(Event::Crashed { why: "x".into() }, now).status, "카메라 처리 오류: x");
    }

    #[test]
    fn shown_source_hides_the_secret_of_an_address() {
        for (raw, want) in [
            ("rtsp://user:secret@cam/1", "rtsp://user:***@cam/1"),
            ("http://user:secret@cam:8080/a?b=c:d", "http://user:***@cam:8080/a?b=c:d"),
            ("rtsp://user:a@b:c@cam/1", "rtsp://user:***@cam/1"),
            ("rtsp://user:a/b?c@cam/1", "rtsp://user:***@cam/1"),
            ("rtsp://이름:비밀@cam/1", "rtsp://이름:***@cam/1"),
            ("rtsp://user:@cam/1", "rtsp://user:***@cam/1"),
            ("rtsp://user:secret@cam/1@2", "rtsp://user:***@2"),
            ("rtsp:/user:secret@cam/1", "rtsp:***@cam/1"),
            ("rtsp//user:secret@cam/1", "rtsp//user:***@cam/1"),
            ("user:secret@cam/1", "user:***@cam/1"),
            ("basler://user:secret@cam", "basler://user:***@cam"),
            ("http://cam/video?user=a&pwd=secret", "http://cam/video?user=a&pwd=***"),
            ("http://cam/video?Pass=secret&n=1&token=secret", "http://cam/video?Pass=***&n=1&token=***"),
            ("http://cam:80/video?pwd=sec@ret", "http://cam:***"),
            ("http://cam/video?user=a;pwd=secret", "http://cam/video?user=a;pwd=***"),
            ("rtsp://cam/user=a_pass=secret_channel=1", "rtsp://cam/user=a_pass=***"),
            ("rtsp://user:a?pwd=b@cam/1", "rtsp://user:***"),
            ("photos/a:b@c", "photos/a:***@c"),
            ("rtsp://user://pw@cam/1", "rtsp://user:***@cam/1"),
            ("rtsp://user://@cam/1", "rtsp://user:***@cam/1"),
            ("rtsp://user:a://b@cam/1", "rtsp://user:***@cam/1"),
            ("rtsp://user://a://b@cam/1", "rtsp://user:***@cam/1"),
            ("rtsp://://pw@cam/1", "rtsp://:***@cam/1"),
            ("user:://pw@cam/1", "user:***@cam/1"),
            ("basler://user://pw@cam", "basler://user:***@cam"),
            ("x rtsp://user://pw@cam/1", "x rtsp://user:***@cam/1"),
        ] {
            assert_eq!(shown_source(raw), want, "{raw}");
        }
        for raw in ["rtsp://cam/1", "rtsp://cam:554/1", "rtsp://user@cam:554/1", "basler:30@1024x768", "basler:req:15@1600x1216", "auto", "0", "", "photos/a@b", "clip.mp4", "http://cam/video?n=1&size=2", "Basler 카메라 (예: @1600x1216): basler:30@9x9", "://", "@", "a://@"] {
            assert_eq!(shown_source(raw), raw);
        }
    }

    #[test]
    fn address_is_opened_whole_but_shown_and_logged_without_the_secret() {
        let raw = "rtsp://user:secret@cam/1";
        let sh = Shared::new();
        let plan = parse_source(raw, PathKind::Other).unwrap();
        let mut opened = vec![];
        run_capture(
            &sh,
            &plan,
            &fast(),
            |t, _| {
                opened.push(t.clone());
                if opened.len() >= 2 {
                    sh.stop();
                    return None;
                }
                Some(fake(1, 0.0))
            },
            || panic!("주소를 줬으니 찾지 않는다"),
        );
        assert_eq!(opened, [Target::Url(raw.into()), Target::Url(raw.into())]);
        let shown: Vec<String> = statuses(&sh).into_iter().map(|s| s.0).chain(lock(&sh.said).iter().cloned()).collect();
        assert!(shown.iter().any(|s| s == "카메라 rtsp://user:***@cam/1 연결됨 (4x3)"), "{shown:?}");
        assert!(shown.iter().any(|s| s == "카메라 상태: 카메라를 열 수 없습니다: rtsp://user:***@cam/1 (2초 뒤 다시 시도)"), "{shown:?}");
        assert!(shown.iter().all(|s| !s.contains("secret")), "{shown:?}");
        let crashed = message(&Event::Crashed { why: format!("x {raw}") }).unwrap();
        assert_eq!(crashed, "카메라 처리 오류: x rtsp://user:***@cam/1");
    }

    #[test]
    fn log_kind_picks_what_the_output_keeps() {
        let frame = || Arc::new(img(1, 1, 0));
        assert_eq!(log_kind(&Event::Frame { img: frame() }), None);
        assert_eq!(log_kind(&Event::FolderSkip { name: "bad.jpg".into() }), None);
        assert_eq!(log_kind(&Event::Opened { video: None }), None);
        assert_eq!(log_kind(&Event::Opened { video: Some("a.avi".into()) }), Some(LogKind::Video));
        assert_eq!(log_kind(&Event::FolderEmpty { source: "d".into() }), Some(LogKind::FolderEmpty));
        assert_eq!(log_kind(&Event::FolderFrame { img: frame(), pos: 2, n: 6, name: "b.jpg".into() }), Some(LogKind::Folder));
        assert_eq!(log_kind(&Event::NoUsbCamera), Some(LogKind::NoUsb));
        assert_eq!(log_kind(&Event::OpenFailed { src: "5".into() }), Some(LogKind::OpenFailed));
        assert_eq!(log_kind(&Event::Connected { src: "5".into(), w: 4, h: 3 }), Some(LogKind::Connected));
        assert_eq!(log_kind(&Event::Broken), Some(LogKind::Broken));
        assert_eq!(log_kind(&Event::Crashed { why: "x".into() }), Some(LogKind::Crashed));
    }

    #[test]
    fn log_line_is_the_status_text_and_only_when_the_kind_changes() {
        let fail = Event::OpenFailed { src: "5".into() };
        let ok = Event::Connected { src: "5".into(), w: 1280, h: 800 };
        assert_eq!(log_line(None, &fail), Some((LogKind::OpenFailed, "카메라 상태: 카메라를 열 수 없습니다: 5 (2초 뒤 다시 시도)".to_string())));
        assert_eq!(log_line(Some(LogKind::OpenFailed), &fail), None);
        assert_eq!(log_line(Some(LogKind::OpenFailed), &ok), Some((LogKind::Connected, "카메라 상태: 카메라 5 연결됨 (1280x800)".to_string())));
        assert_eq!(log_line(Some(LogKind::Connected), &Event::Frame { img: Arc::new(img(1, 1, 0)) }), None);
        assert_eq!(log_line(Some(LogKind::Connected), &Event::Opened { video: None }), None);
        assert_eq!(log_line(Some(LogKind::Connected), &Event::Broken), Some((LogKind::Broken, "카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다".to_string())));
        for ev in [
            Event::FolderEmpty { source: "d".into() },
            Event::NoUsbCamera,
            Event::Opened { video: Some("a.avi".into()) },
            Event::Crashed { why: "x".into() },
            Event::FolderFrame { img: Arc::new(img(1, 1, 0)), pos: 1, n: 6, name: "a.jpg".into() },
        ] {
            let (kind, line) = log_line(None, &ev).unwrap();
            assert_eq!((Some(kind), line), (log_kind(&ev), format!("카메라 상태: {}", message(&ev).unwrap())));
            assert_eq!(log_line(Some(kind), &ev), None);
        }
    }

    #[test]
    fn capture_loop_says_each_camera_state_once() {
        let sh = Shared::new();
        let plan = parse_source("5", PathKind::Other).unwrap();
        let mut opens = 0;
        run_capture(
            &sh,
            &plan,
            &fast(),
            |_, _| {
                opens += 1;
                match opens {
                    1 | 2 => None,
                    3 | 4 => Some(fake(3, 0.0)),
                    _ => {
                        sh.stop();
                        None
                    }
                }
            },
            || panic!("번호를 줬으니 찾지 않는다"),
        );
        assert_eq!(
            *lock(&sh.said),
            [
                "카메라 상태: 카메라를 열 수 없습니다: 5 (2초 뒤 다시 시도)",
                "카메라 상태: 카메라 5 연결됨 (4x3)",
                "카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다",
                "카메라 상태: 카메라 5 연결됨 (4x3)",
                "카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다",
                "카메라 상태: 카메라를 열 수 없습니다: 5 (2초 뒤 다시 시도)",
            ]
        );
    }

    #[test]
    fn shared_says_the_photo_folder_once() {
        let sh = Shared::new();
        for (pos, name) in [(1, "a.jpg"), (2, "b.jpg"), (1, "a.jpg")] {
            sh.apply(Event::FolderFrame { img: Arc::new(img(1, 1, 0)), pos, n: 2, name: name.into() });
            sh.apply(Event::FolderSkip { name: "bad.jpg".into() });
        }
        assert_eq!(*lock(&sh.said), ["카메라 상태: 사진 폴더 1/2: a.jpg"]);
        sh.apply(Event::FolderEmpty { source: "d".into() });
        sh.apply(Event::FolderFrame { img: Arc::new(img(1, 1, 0)), pos: 1, n: 1, name: "c.jpg".into() });
        assert_eq!(lock(&sh.said)[1..], ["카메라 상태: 사진 폴더가 비어 있습니다: d", "카메라 상태: 사진 폴더 1/1: c.jpg"]);
    }

    #[test]
    fn folder_skip_keeps_previous_frame_and_ok() {
        let now = Instant::now();
        let s = State::default().apply(Event::FolderFrame { img: Arc::new(img(1, 1, 0)), pos: 1, n: 2, name: "a.jpg".into() }, now);
        let s = s.apply(Event::FolderSkip { name: "bad.jpg".into() }, now);
        assert_eq!((s.ok, s.k, s.frame.is_some()), (true, 1, true));
        let s = s.apply(Event::FolderEmpty { source: "d".into() }, now);
        assert_eq!((s.ok, s.frame.is_none()), (false, true));
    }

    #[test]
    fn pauses_match_python_sleeps() {
        let p = Params::default();
        assert_eq!(pause_after(&Event::FolderEmpty { source: "d".into() }, &p), Duration::from_secs(2));
        assert_eq!(pause_after(&Event::OpenFailed { src: "1".into() }, &p), Duration::from_secs(2));
        assert_eq!(pause_after(&Event::NoUsbCamera, &p), Duration::from_secs(2));
        assert_eq!(pause_after(&Event::FolderFrame { img: Arc::new(img(1, 1, 0)), pos: 1, n: 1, name: "a".into() }, &p), Duration::from_secs(3));
        assert_eq!(pause_after(&Event::FolderSkip { name: "a".into() }, &p), Duration::ZERO);
        assert_eq!(reopen_wait(true, &p), Duration::from_millis(500));
        assert_eq!(reopen_wait(false, &p), Duration::from_secs(1));
    }

    #[test]
    fn frame_wait_uses_fps_or_default_and_never_panics() {
        let p = Params::default();
        assert_eq!(frame_wait(25.0, &p), Duration::from_millis(40));
        let d30 = Duration::from_secs_f64(1.0 / 30.0);
        assert_eq!(frame_wait(0.0, &p), d30);
        assert_eq!(frame_wait(f64::NAN, &p), d30);
        assert_eq!(frame_wait(-5.0, &p), d30);
        assert_eq!(frame_wait(1e-300, &p), d30);
        assert_eq!(frame_wait(f64::INFINITY, &p), Duration::ZERO);
        let bad = Params { default_fps: 0.0, ..Params::default() };
        assert_eq!(frame_wait(0.0, &bad), Duration::from_millis(33));
    }

    #[test]
    fn camera_settings_defaults_are_python_defaults() {
        let (s, bad) = CameraSettings::from_json(&json!({}));
        assert_eq!(s, CameraSettings { source: "auto".into(), camera_width: 1920, camera_height: 1080, folder_interval: 3.0 });
        assert!(bad.is_empty());
        assert_eq!(s.size(), (1920, 1080));
        assert_eq!(s.interval(), Ok(Duration::from_secs(3)));
        assert_eq!(CameraSettings::from_json(&json!([1, 2])).0, CameraSettings::default());
    }

    #[test]
    fn camera_settings_coerce_like_python() {
        let (s, bad) = CameraSettings::from_json(&json!({"source": 5, "camera_width": true, "camera_height": null, "folder_interval": "abc"}));
        assert_eq!((s.source.as_str(), s.camera_width, s.camera_height, s.folder_interval), ("5", 1, 1080, 3.0));
        assert_eq!(bad, ["camera_height", "folder_interval"]);
        let (s, _) = CameraSettings::from_json(&json!({"camera_width": -640, "camera_height": 720.9}));
        assert_eq!((s.camera_width, s.camera_height), (-640, 720));
        assert_eq!(s.size(), (0, 720));
    }

    #[test]
    fn py_int_and_float_string_rules() {
        assert_eq!(parse_py_int(" +1_280 "), Some(1280));
        assert_eq!(parse_py_int("-0"), Some(0));
        assert_eq!(parse_py_int("\t7\n"), Some(7));
        for bad in ["12.0", "1e3", "", "_1", "1_", "1__0", "+-1", "12a", "+", "99999999999999999999"] {
            assert_eq!(parse_py_int(bad), None, "{bad:?}");
        }
        assert_eq!(parse_py_float("1_0.2_5"), Some(10.25));
        assert_eq!(parse_py_float(".5"), Some(0.5));
        assert_eq!(parse_py_float("5."), Some(5.0));
        assert_eq!(parse_py_float("+1e-2"), Some(0.01));
        assert!(parse_py_float(" nan ").unwrap().is_nan());
        assert_eq!(parse_py_float("-inf"), Some(f64::NEG_INFINITY));
        assert_eq!(parse_py_float("Infinity"), Some(f64::INFINITY));
        for bad in ["abc", "1_", "_1", "", "1 2", "1__0", "0x10"] {
            assert_eq!(parse_py_float(bad), None, "{bad:?}");
        }
        assert_eq!(py_int(&json!(-0.5)), Some(0));
        assert_eq!(py_int(&json!(1.5e300)), None);
        assert_eq!(py_float(&json!(false)), Some(0.0));
        assert_eq!(py_float(&json!([3])), None);
    }

    #[test]
    fn py_float_repr_matches_python() {
        let cases = [
            (3.0, "3.0"),
            (0.1, "0.1"),
            (1e-5, "1e-05"),
            (1e-4, "0.0001"),
            (1e16, "1e+16"),
            (9999999999999998.0, "9999999999999998.0"),
            (1.5e300, "1.5e+300"),
            (-0.0, "-0.0"),
            (123456.789, "123456.789"),
            (1e20, "1e+20"),
            (-2.5e-7, "-2.5e-07"),
            (0.0, "0.0"),
            (f64::NAN, "nan"),
            (f64::NEG_INFINITY, "-inf"),
        ];
        for (x, want) in cases {
            assert_eq!(py_float_repr(x), want);
        }
    }

    #[test]
    fn py_str_and_repr_of_json() {
        assert_eq!(py_str(&json!(null)), "None");
        assert_eq!(py_str(&json!(true)), "True");
        assert_eq!(py_str(&json!(["a", 1, null, 2.5, "it's"])), r#"['a', 1, None, 2.5, "it's"]"#);
        assert_eq!(py_str(&json!({"a": "b", "c": [true]})), "{'a': 'b', 'c': [True]}");
        assert_eq!(py_repr_str("x\"y'"), r#"'x"y\''"#);
        assert_eq!(py_repr_str("a\\b\n\u{1}"), r"'a\\b\n\x01'");
        assert_eq!(py_str(&json!(18446744073709551615u64)), "18446744073709551615");
    }

    #[test]
    fn py_sleep_length_python_errors() {
        assert_eq!(py_sleep_length(0.0), Ok(Duration::ZERO));
        assert_eq!(py_sleep_length(2.5), Ok(Duration::from_millis(2500)));
        assert_eq!(py_sleep_length(f64::NAN), Err("Invalid value NaN (not a number)".into()));
        assert_eq!(py_sleep_length(-1.0), Err("sleep length must be non-negative".into()));
        assert_eq!(py_sleep_length(f64::INFINITY), Err("timestamp too large to convert to C _PyTime_t".into()));
        assert!(py_sleep_length(1e10).is_err());
        assert!(py_sleep_length(9e9).is_ok());
    }

    #[test]
    fn py_os_error_formats_like_python() {
        assert_eq!(py_os_error(Some(2), "No such file or directory (os error 2)", "d/x"), "[Errno 2] No such file or directory: 'd/x'");
        assert_eq!(py_os_error(Some(20), "Not a directory (os error 20)", "it's"), "[Errno 20] Not a directory: \"it's\"");
        assert_eq!(py_os_error(None, "무엇", "p"), "무엇");
    }

    struct Fake {
        left: usize,
        fps: f64,
        w: usize,
        h: usize,
    }

    fn fake(left: usize, fps: f64) -> Fake {
        Fake { left, fps, w: 4, h: 3 }
    }

    impl Frames for Fake {
        fn fps(&self) -> f64 {
            self.fps
        }
        fn read(&mut self) -> Option<Image> {
            (self.left > 0).then(|| {
                self.left -= 1;
                img(self.w, self.h, self.left as u8)
            })
        }
    }

    fn statuses(sh: &Shared) -> Vec<(String, u64, bool, bool)> {
        lock(&sh.trace)
            .iter()
            .filter_map(|l| match l {
                Log::State(s) => Some((s.status.clone(), s.k, s.ok, s.frame.is_some())),
                Log::Sleep(_) | Log::Call(_) | Log::WaitDrawn { .. } => None,
            })
            .collect()
    }

    fn st(s: &str, k: u64, ok: bool, frame: bool) -> (String, u64, bool, bool) {
        (s.to_string(), k, ok, frame)
    }

    #[test]
    fn capture_loop_device_reconnects_after_broken() {
        let sh = Shared::new();
        let plan = parse_source("007", PathKind::Other).unwrap();
        let mut opens = vec![];
        run_capture(
            &sh,
            &plan,
            &fast(),
            |t, s| {
                opens.push((t.clone(), *s));
                if opens.len() >= 2 {
                    sh.stop();
                    return None;
                }
                Some(fake(2, 0.0))
            },
            || panic!("번호를 줬으니 찾지 않는다"),
        );
        assert_eq!(opens[0], (Target::Index(7), Setup { buffer_size: Some(1), mjpg: Some((1920, 1080)) }));
        assert_eq!(
            statuses(&sh),
            [
                st("카메라 연결 중", 0, false, false),
                st("카메라 연결 중", 1, true, true),
                st("카메라 007 연결됨 (4x3)", 1, true, true),
                st("카메라 007 연결됨 (4x3)", 2, true, true),
                st("카메라 화면이 끊겼습니다. 다시 연결합니다", 2, false, false),
                st("카메라를 열 수 없습니다: 007 (2초 뒤 다시 시도)", 2, false, false),
            ]
        );
    }

    #[test]
    fn basler_source_words() {
        assert_eq!(basler_fps("basler"), Some(Ok(5)));
        assert_eq!(basler_fps("basler:10"), Some(Ok(10)));
        assert_eq!(basler_fps("basler:1"), Some(Ok(1)));
        assert_eq!(basler_fps("basler:30"), Some(Ok(30)));
        for bad in ["basler:0", "basler:31", "basler:", "basler:x", "basler:+5", "basler: 5", "basler:5.0", "basler:99999999999"] {
            assert!(matches!(basler_fps(bad), Some(Err(_))), "{bad}");
        }
        assert_eq!(basler_fps("basler:0"), Some(Err("Basler 카메라의 1초 장수는 1 ~ 30 이어야 합니다: basler:0".into())));
        for other in ["5", "auto", "Basler", "baslerx", "basler_cam", "rtsp://basler", "", "aravis", "aravis:10"] {
            assert_eq!(basler_fps(other), None, "{other}");
        }
    }

    #[test]
    fn aravis_source_words_follow_the_basler_rules() {
        assert_eq!(aravis_fps("aravis"), Some(Ok(5)));
        assert_eq!(aravis_fps("aravis:10"), Some(Ok(10)));
        assert_eq!(aravis_fps("aravis:1"), Some(Ok(1)));
        assert_eq!(aravis_fps("aravis:30"), Some(Ok(30)));
        for bad in ["aravis:0", "aravis:31", "aravis:", "aravis:x", "aravis:+5", "aravis: 5", "aravis:5.0", "aravis:99999999999"] {
            assert!(matches!(aravis_fps(bad), Some(Err(_))), "{bad}");
        }
        assert_eq!(aravis_fps("aravis:31"), Some(Err("Basler 카메라의 1초 장수는 1 ~ 30 이어야 합니다: aravis:31".into())));
        for other in ["Aravis", "aravisx", "aravis_cam", "basler", "basler:5", "", "rtsp://aravis"] {
            assert_eq!(aravis_fps(other), None, "{other}");
        }
    }

    #[test]
    fn aravis_source_plan_target_and_setup() {
        let p = parse_source("aravis", PathKind::Other).unwrap();
        assert_eq!((p.source.clone(), p.raw.as_str(), p.file, p.still()), (Source::Aravis(5), "aravis", false, false));
        assert_eq!(parse_source("aravis:12", PathKind::Other).unwrap().source, Source::Aravis(12));
        assert_eq!(parse_source("aravis:0", PathKind::Other), Err("Basler 카메라의 1초 장수는 1 ~ 30 이어야 합니다: aravis:0".into()));
        assert_eq!(parse_source("aravis", PathKind::Dir).unwrap().source, Source::Folder(PathBuf::from("aravis")));
        let t = target_for(&Source::Aravis(12), "aravis:12").unwrap();
        assert_eq!(t, Target::Bayer(basler_pipeline(12)));
        assert_eq!(setup_for(&t, false, &Params::default()), Setup { buffer_size: None, mjpg: None });
    }

    #[test]
    fn basler_source_plan_target_and_setup() {
        let p = parse_source("basler", PathKind::Other).unwrap();
        assert_eq!((p.source.clone(), p.raw.as_str(), p.file, p.still()), (Source::Basler(5, None), "basler", false, false));
        assert_eq!(parse_source("basler:10", PathKind::Other).unwrap().source, Source::Basler(10, None));
        assert_eq!(parse_source("basler:0", PathKind::Other), Err("Basler 카메라의 1초 장수는 1 ~ 30 이어야 합니다: basler:0".into()));
        assert_eq!(parse_source("basler", PathKind::Dir).unwrap().source, Source::Folder(PathBuf::from("basler")));
        let t = target_for(&Source::Basler(5, None), "basler").unwrap();
        assert_eq!(t, Target::Pylon(5, None));
        assert_eq!(target_for(&Source::Basler(10, None), "basler:10"), Ok(Target::Pylon(10, None)));
        assert_eq!(target_for(&Source::Device(7), "007"), Ok(Target::Index(7)));
        assert_eq!(target_for(&Source::Stream("a.mp4".into()), "a.mp4"), Ok(Target::Url("a.mp4".into())));
        assert_eq!(setup_for(&t, false, &Params::default()), Setup { buffer_size: None, mjpg: None });
        let sized = Params { size: (1920, 1080), ..Params::default() };
        assert_eq!(setup_for(&Target::Pylon(10, None), false, &sized), Setup { buffer_size: None, mjpg: None });
    }

    #[test]
    fn basler_pipeline_asks_bayer_at_the_given_rate() {
        let p = basler_pipeline(5);
        assert!(p.starts_with("aravissrc "), "{p}");
        assert!(p.contains("exposure-auto=on gain-auto=on"), "{p}");
        assert!(p.contains("features=\"BalanceWhiteAuto=Continuous\""), "{p}");
        assert!(p.contains("! video/x-bayer,format=rggb,width=2048,height=1536,framerate=5/1 !"), "{p}");
        assert!(p.ends_with("! appsink drop=true max-buffers=1 sync=false"), "{p}");
        assert!(basler_pipeline(10).contains("framerate=10/1"));
        assert!(!p.contains("  ") && !p.contains('\n'), "줄바꿈과 겹친 빈칸 없이 한 줄: {p}");
    }

    #[test]
    fn capture_loop_basler_opens_pylon_and_names_basler() {
        let sh = Shared::new();
        let plan = parse_source("basler", PathKind::Other).unwrap();
        let mut opens = vec![];
        run_capture(
            &sh,
            &plan,
            &fast(),
            |t, s| {
                opens.push((t.clone(), *s));
                if opens.len() >= 2 {
                    sh.stop();
                    return None;
                }
                Some(fake(1, 0.0))
            },
            || panic!("Basler 는 USB 카메라 번호를 찾지 않는다"),
        );
        assert_eq!(opens[0], (Target::Pylon(5, None), Setup { buffer_size: None, mjpg: None }));
        assert_eq!(opens[0], opens[1]);
        assert_eq!(
            statuses(&sh),
            [
                st("카메라 연결 중", 0, false, false),
                st("카메라 연결 중", 1, true, true),
                st("카메라 basler 연결됨 (4x3)", 1, true, true),
                st("카메라 화면이 끊겼습니다. 다시 연결합니다", 1, false, false),
                st("카메라를 열 수 없습니다: basler (2초 뒤 다시 시도)", 1, false, false),
            ]
        );
    }

    #[test]
    fn capture_loop_aravis_opens_the_old_pipeline_and_names_aravis() {
        let sh = Shared::new();
        let plan = parse_source("aravis:10", PathKind::Other).unwrap();
        let mut opens = vec![];
        run_capture(
            &sh,
            &plan,
            &fast(),
            |t, s| {
                opens.push((t.clone(), *s));
                if opens.len() >= 2 {
                    sh.stop();
                    return None;
                }
                Some(fake(1, 0.0))
            },
            || panic!("aravis 는 USB 카메라 번호를 찾지 않는다"),
        );
        assert_eq!(opens[0], (Target::Bayer(basler_pipeline(10)), Setup { buffer_size: None, mjpg: None }));
        assert_eq!(opens[0], opens[1]);
        assert_eq!(
            statuses(&sh),
            [
                st("카메라 연결 중", 0, false, false),
                st("카메라 연결 중", 1, true, true),
                st("카메라 aravis:10 연결됨 (4x3)", 1, true, true),
                st("카메라 화면이 끊겼습니다. 다시 연결합니다", 1, false, false),
                st("카메라를 열 수 없습니다: aravis:10 (2초 뒤 다시 시도)", 1, false, false),
            ]
        );
    }

    #[test]
    fn pylon_bridge_is_built_when_pylon_is_installed() {
        assert_eq!(pylon_built(), Path::new("/opt/pylon/bin/pylon-config").exists());
    }

    #[test]
    fn pylon_open_refuses_bad_rates_without_touching_the_camera() {
        assert!(Capture::open_pylon(0, None, "").is_none());
        assert!(Capture::open_pylon(1001, None, "").is_none());
        assert!(Capture::open_pylon(u32::MAX, None, "").is_none());
        assert!(Capture::open_pylon(5, None, "bad\0serial").is_none());
        let (mut w, mut h) = (0, 0);
        assert!(unsafe { sb_pylon_read(std::ptr::null_mut(), &mut w, &mut h) }.is_null());
        assert_eq!(unsafe { sb_pylon_skipped(std::ptr::null_mut()) }, 0);
        unsafe { sb_pylon_close(std::ptr::null_mut()) };
    }

    #[test]
    #[ignore = "진짜 Basler 카메라가 있어야 한다 (서비스가 카메라를 쓰고 있으면 멈춘 뒤에). ./scripts/test.sh pylon_real -- --ignored"]
    fn pylon_real_camera_gives_bgr_2048x1536() {
        let serial = std::env::var(BASLER_SERIAL_ENV).unwrap_or_default();
        let mut cap = Capture::open_pylon(5, None, &serial).expect("pylon 으로 Basler 열기");
        assert_eq!(cap.fps(), 5.0);
        for _ in 0..3 {
            let img = cap.read().expect("한 장");
            assert_eq!((img.w, img.h, img.bgr.len()), (2048, 1536, 2048 * 1536 * 3));
        }
        drop(cap);
        let mut again = Capture::open_pylon(5, None, &serial).expect("다시 열기");
        assert!(again.read().is_some());
        eprintln!("건너뛴 실패한 화면: {}", again.skipped());
    }

    #[test]
    fn basler_req_source_words() {
        assert_eq!(basler_req("basler:req"), Some(Ok(None)));
        assert_eq!(basler_req("basler:req:1"), Some(Ok(Some(1))));
        assert_eq!(basler_req("basler:req:10"), Some(Ok(Some(10))));
        assert_eq!(basler_req("basler:req:30"), Some(Ok(Some(30))));
        for bad in ["basler:req:0", "basler:req:31", "basler:req:", "basler:req:x", "basler:req:+5", "basler:req: 5", "basler:req:5.0", "basler:req:99999999999", "basler:reqx", "basler:req5", "basler:request"] {
            assert!(matches!(basler_req(bad), Some(Err(_))), "{bad}");
        }
        assert_eq!(basler_req("basler:req:0"), Some(Err("Basler 요청 모드의 1초 요청 수는 1 ~ 30 이어야 합니다: basler:req:0".into())));
        for other in ["basler", "basler:5", "basler:30", "aravis", "aravis:10", "aravis:req", "Basler:req", "basler:REQ", "basler_req", "req", "", "5", "auto", "rtsp://basler:req"] {
            assert_eq!(basler_req(other), None, "{other}");
        }
    }

    #[test]
    fn basler_req_source_plan_target_and_setup() {
        let p = parse_source("basler:req", PathKind::Other).unwrap();
        assert_eq!((p.source.clone(), p.raw.as_str(), p.file, p.still()), (Source::BaslerReq(None, None), "basler:req", false, false));
        assert_eq!(parse_source("basler:req:8", PathKind::Other).unwrap().source, Source::BaslerReq(Some(8), None));
        assert_eq!(parse_source("basler:req:0", PathKind::Other), Err("Basler 요청 모드의 1초 요청 수는 1 ~ 30 이어야 합니다: basler:req:0".into()));
        assert_eq!(parse_source("basler:reqx", PathKind::Other), Err("Basler 요청 모드의 1초 요청 수는 1 ~ 30 이어야 합니다: basler:reqx".into()));
        assert_eq!(parse_source("basler", PathKind::Other).unwrap().source, Source::Basler(5, None));
        assert_eq!(parse_source("basler:10", PathKind::Other).unwrap().source, Source::Basler(10, None));
        assert_eq!(parse_source("aravis:10", PathKind::Other).unwrap().source, Source::Aravis(10));
        assert_eq!(parse_source("aravis:req", PathKind::Other), Err("Basler 카메라의 1초 장수는 1 ~ 30 이어야 합니다: aravis:req".into()));
        assert_eq!(parse_source("basler:req", PathKind::Dir).unwrap().source, Source::Folder(PathBuf::from("basler:req")));
        assert_eq!(parse_source("basler:req:5", PathKind::Dir).unwrap().source, Source::Folder(PathBuf::from("basler:req:5")));
        assert_eq!(target_for(&Source::BaslerReq(None, None), "basler:req"), Ok(Target::PylonReq { cap: None, roi: None }));
        assert_eq!(target_for(&Source::BaslerReq(Some(8), None), "basler:req:8"), Ok(Target::PylonReq { cap: Some(8), roi: None }));
        let sized = Params { size: (1920, 1080), ..Params::default() };
        assert_eq!(setup_for(&Target::PylonReq { cap: None, roi: None }, false, &sized), Setup { buffer_size: None, mjpg: None });
        assert_eq!(setup_for(&Target::PylonReq { cap: Some(3), roi: None }, false, &sized), Setup { buffer_size: None, mjpg: None });
        assert_eq!(Params::default().draw_wait, Duration::from_millis(500));
    }

    #[test]
    fn req_pace_keeps_requests_under_the_cap() {
        assert_eq!(req_pace(None, Duration::ZERO), Duration::ZERO);
        assert_eq!(req_pace(None, Duration::from_millis(3)), Duration::ZERO);
        assert_eq!(req_pace(Some(4), Duration::from_millis(100)), Duration::from_millis(150));
        assert_eq!(req_pace(Some(4), Duration::ZERO), Duration::from_millis(250));
        assert_eq!(req_pace(Some(4), Duration::from_millis(250)), Duration::ZERO);
        assert_eq!(req_pace(Some(4), Duration::from_secs(3)), Duration::ZERO);
        assert_eq!(req_pace(Some(30), Duration::ZERO), Duration::from_secs(1) / 30);
        assert_eq!(req_pace(Some(0), Duration::ZERO), Duration::ZERO, "0 은 한도 없음 (parse_source 가 받지 않는다)");
    }

    #[test]
    fn req_stats_writes_one_line_about_every_ten_seconds() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut s = ReqStats::new(t0);
        for i in 1..=33u64 {
            let (n, line) = s.add(ms(40), i % 11 == 0, t0 + ms(i * 300));
            assert_eq!(line, None, "{i}");
            s = n;
        }
        assert_eq!((s.frames, s.waited, s.timeouts), (33, ms(33 * 40), 3));
        let (n, line) = s.add(ms(70), true, t0 + ms(10_000));
        assert_eq!(line.as_deref(), Some("[pylon] 요청 모드: 최근 10초 34장 (초당 3.4장), 그리기 기다림 평균 41 ms, 기다림 시간 넘김 4번"));
        assert_eq!(n, ReqStats::new(t0 + ms(10_000)));
        assert_eq!(req_line(5, ms(12_400), ms(2500), 5), "[pylon] 요청 모드: 최근 12초 5장 (초당 0.4장), 그리기 기다림 평균 500 ms, 기다림 시간 넘김 5번");
        assert_eq!(req_line(0, Duration::ZERO, Duration::ZERO, 0), "[pylon] 요청 모드: 최근 0초 0장 (초당 0.0장), 그리기 기다림 평균 0 ms, 기다림 시간 넘김 0번");
    }

    #[test]
    fn drawn_gate_waits_for_the_frame_or_the_timeout() {
        let g = Arc::new(Drawn::default());
        assert_eq!(g.get(), 0);
        assert!(g.wait(0, Duration::ZERO), "0 번 장은 처음부터 그린 셈");
        let t0 = Instant::now();
        assert!(!g.wait(1, Duration::from_millis(60)));
        assert!(t0.elapsed() >= Duration::from_millis(60));
        let g2 = Arc::clone(&g);
        let painter = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            g2.mark(3);
        });
        let t0 = Instant::now();
        assert!(g.wait(3, Duration::from_secs(5)));
        assert!(t0.elapsed() < Duration::from_secs(4), "{:?}", t0.elapsed());
        painter.join().unwrap();
        g.mark(2);
        assert_eq!(g.get(), 3);
        assert!(g.wait(2, Duration::ZERO));
        let m = DrawMark { k: 4, gate: Arc::clone(&g) };
        assert!(m.pending());
        m.done();
        assert!(!m.pending());
        assert_eq!(g.get(), 4);
        let g3 = Arc::clone(&g);
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            g3.close();
        });
        let t0 = Instant::now();
        assert!(!g.wait(9, Duration::from_secs(5)));
        assert!(t0.elapsed() < Duration::from_secs(4));
        closer.join().unwrap();
    }

    #[test]
    fn only_request_mode_plans_want_the_drawn_gate() {
        for raw in ["basler:req", "basler:req:1", "basler:req:30"] {
            assert!(parse_source(raw, PathKind::Other).unwrap().request(), "{raw}");
        }
        for raw in ["basler", "basler:5", "aravis", "aravis:3", "auto", "0", "rtsp://x"] {
            assert!(!parse_source(raw, PathKind::Other).unwrap().request(), "{raw}");
        }
        assert!(!parse_source("basler:req", PathKind::Dir).unwrap().request(), "같은 이름의 폴더는 사진 폴더");
        assert!(!parse_source("v.mp4", PathKind::File).unwrap().request());
    }

    struct ReqFake<'a> {
        sh: &'a Shared,
        asks: std::collections::VecDeque<bool>,
        reads: std::collections::VecDeque<bool>,
    }

    impl Frames for ReqFake<'_> {
        fn fps(&self) -> f64 {
            0.0
        }
        fn read(&mut self) -> Option<Image> {
            lock(&self.sh.trace).push(Log::Call("read"));
            self.reads.pop_front().unwrap_or(false).then(|| img(4, 3, 7))
        }
        fn request(&mut self) -> bool {
            lock(&self.sh.trace).push(Log::Call("request"));
            self.asks.pop_front().unwrap_or(false)
        }
    }

    fn steps(sh: &Shared) -> Vec<String> {
        lock(&sh.trace)
            .iter()
            .map(|l| match l {
                Log::State(s) => format!("state k={} ok={} {}", s.k, s.ok, s.status),
                Log::Sleep(d) => format!("sleep {}ms", d.as_millis()),
                Log::Call(c) => c.to_string(),
                Log::WaitDrawn { k, drawn } => format!("wait k={k} {}", if *drawn { "drawn" } else { "timeout" }),
            })
            .collect()
    }

    fn run_req(sh: &Shared, raw: &str, fakes: Vec<(Vec<bool>, Vec<bool>)>, p: &Params) -> Vec<(Target, Setup)> {
        let plan = parse_source(raw, PathKind::Other).unwrap();
        let mut opens = vec![];
        let mut fakes = fakes.into_iter();
        run_capture(
            sh,
            &plan,
            p,
            |t, s| {
                opens.push((t.clone(), *s));
                match fakes.next() {
                    Some((asks, reads)) => Some(ReqFake { sh, asks: asks.into(), reads: reads.into() }),
                    None => {
                        sh.stop();
                        None
                    }
                }
            },
            || panic!("Basler 는 USB 카메라 번호를 찾지 않는다"),
        );
        opens
    }

    fn at(t0: Instant, s: u64) -> Instant {
        t0 + Duration::from_secs(s)
    }

    fn failing(t0: Instant, since: u64) -> ReviveHist {
        ReviveHist::default().good(t0).0.bad(at(t0, since), false)
    }

    #[test]
    fn revive_only_for_basler_sources_and_when_switched_on() {
        for raw in ["basler", "basler:10", "basler:req", "basler:req:5", "basler@1600x1216", "basler:req:15@1024x768"] {
            let src = parse_source(raw, PathKind::Other).unwrap().source;
            assert!(revive_on(&src, true), "{raw}");
            assert!(!revive_on(&src, false), "{raw}: 스위치를 끄면 쓰지 않는다");
        }
        for (raw, kind) in [("auto", PathKind::Other), ("0", PathKind::Other), ("rtsp://x", PathKind::Other), ("aravis", PathKind::Other), ("aravis:5", PathKind::Other), ("v.mp4", PathKind::File), ("basler", PathKind::Dir)] {
            let src = parse_source(raw, kind).unwrap().source;
            assert!(!revive_on(&src, true), "{raw}");
        }
        let t0 = Instant::now();
        let h = failing(t0, 1);
        for s in [0, 5, 11, 60, 1000, 10_000] {
            assert_eq!(revive_step(false, true, &h, at(t0, s)), ReviveStep::Retry, "{s}");
        }
    }

    #[test]
    fn revive_switch_and_path_from_env_values() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("yes"), Some("true"), Some("뭐든")] {
            assert!(revive_switch(on), "{on:?}");
        }
        for off in ["0", "off", "OFF", "false", "No", " 0 "] {
            assert!(!revive_switch(Some(off)), "{off}");
        }
        assert_eq!(revive_path(None), PathBuf::from("/run/screw-camera/revive"));
        assert_eq!(revive_path(Some("")), PathBuf::from(REVIVE_FILE));
        assert_eq!(revive_path(Some("  ")), PathBuf::from(REVIVE_FILE));
        assert_eq!(revive_path(Some("/tmp/x/req")), PathBuf::from("/tmp/x/req"));
        assert_eq!(revive_tmp_path(Path::new("/run/screw-camera/revive")), PathBuf::from("/run/screw-camera/revive.tmp"));
        assert_eq!(revive_request_text("2024-10-15T10:20:30", "까닭"), "2024-10-15T10:20:30 까닭\n");
    }

    #[test]
    fn revive_waits_ten_seconds_then_requests_once_then_waits() {
        let t0 = Instant::now();
        let fine = ReviveHist::default().good(t0).0;
        assert_eq!(revive_step(true, true, &fine, at(t0, 100)), ReviveStep::Retry);
        let h = failing(t0, 1).bad(at(t0, 3), true).bad(at(t0, 5), true);
        assert_eq!((h.failing_since, h.failed_opens, h.breaks), (Some(at(t0, 1)), 2, 1), "처음 끊긴 때가 남는다");
        assert_eq!(revive_step(true, true, &h, at(t0, 1)), ReviveStep::Retry);
        assert_eq!(revive_step(true, true, &h, at(t0, 10)), ReviveStep::Retry);
        assert_eq!(revive_step(true, true, &h, at(t0, 11) - Duration::from_millis(1)), ReviveStep::Retry);
        assert_eq!(revive_step(true, true, &h, at(t0, 11)), ReviveStep::Request);
        assert_eq!(h.down_for(at(t0, 11)), Duration::from_secs(10));
        assert_eq!(h.reason(), "카메라가 멈춤 (끊김 1번, 다시 열기 실패 2번)");
        let h = h.requested(at(t0, 11));
        assert_eq!((h.last_request, h.total, h.in_last_hour(at(t0, 11))), (Some(at(t0, 11)), 1, 1));
        for s in [11, 12, 30, 50] {
            assert_eq!(revive_step(true, true, &h, at(t0, s)), ReviveStep::Wait, "{s}");
        }
        for s in [51, 60, 70] {
            assert_eq!(revive_step(true, true, &h, at(t0, s)), ReviveStep::Retry, "{s}");
        }
        assert_eq!(revive_step(true, true, &h, at(t0, 71)), ReviveStep::Request);
        assert_eq!(revive_text(ReviveStep::Request), Some("카메라를 다시 켜는 중입니다"));
        assert_eq!(revive_text(ReviveStep::Wait), Some(REVIVING_TEXT));
        assert_eq!(revive_text(ReviveStep::GiveUp), Some("카메라가 계속 멈춥니다. 카메라 선을 뽑았다 다시 꽂아 주세요"));
        assert_eq!(revive_text(ReviveStep::Retry), None);
        assert_eq!(revive_text(ReviveStep::Absent), Some("카메라가 USB 에 보이지 않습니다. 선을 확인해 주세요"));
    }

    #[test]
    fn revive_never_requests_when_the_camera_is_not_on_usb() {
        let t0 = Instant::now();
        let mut h = failing(t0, 1);
        for s in 1..=4000 {
            h = h.bad(at(t0, s), true).seen(at(t0, s), false);
            assert_eq!(revive_step(true, false, &h, at(t0, s)), ReviveStep::Absent, "{s}");
        }
        assert_eq!((h.total, h.present_since), (0, None));
        let never = ReviveHist::default().bad(t0, true).seen(t0, false);
        assert_eq!(revive_step(true, false, &never, at(t0, 100)), ReviveStep::Absent);
        assert_eq!(revive_step(false, false, &never, at(t0, 100)), ReviveStep::Retry);
        assert_eq!(revive_step(true, false, &ReviveHist::default().good(t0).0, at(t0, 100)), ReviveStep::Retry);
    }

    #[test]
    fn revive_requests_for_a_camera_already_hung_at_start() {
        let t0 = Instant::now();
        let mut h = ReviveHist::default();
        let mut asked = vec![];
        for s in (0..=20).step_by(2) {
            let now = at(t0, s);
            h = h.bad(now, true).seen(now, true);
            if revive_step(true, true, &h, now) == ReviveStep::Request {
                asked.push(s);
                h = h.requested(now);
            }
        }
        assert_eq!(asked, [10]);
        assert_eq!(h.last_good, None);
        assert_eq!(h.present_since, Some(t0));
    }

    #[test]
    fn revive_unplug_during_a_failure_stops_requests_and_replug_counts_again() {
        let t0 = Instant::now();
        let mut h = failing(t0, 1).seen(at(t0, 1), true);
        assert_eq!(revive_step(true, true, &h, at(t0, 11)), ReviveStep::Request);
        h = h.requested(at(t0, 11));
        h = h.seen(at(t0, 15), false);
        assert_eq!(revive_step(true, false, &h, at(t0, 15)), ReviveStep::Wait);
        for s in [51, 71, 200, 1000] {
            h = h.bad(at(t0, s), true).seen(at(t0, s), false);
            assert_eq!(revive_step(true, false, &h, at(t0, s)), ReviveStep::Absent, "{s}");
        }
        h = h.seen(at(t0, 1000), true);
        assert_eq!(h.present_since, Some(at(t0, 1000)));
        for s in [1000, 1002, 1009] {
            h = h.bad(at(t0, s), true).seen(at(t0, s), true);
            assert_eq!(revive_step(true, true, &h, at(t0, s)), ReviveStep::Retry, "{s}");
        }
        assert_eq!(h.present_since, Some(at(t0, 1000)), "이어서 보이면 처음 보인 때가 남는다");
        assert_eq!(revive_step(true, true, &h, at(t0, 1010)), ReviveStep::Request);
        assert_eq!(h.down_for(at(t0, 1010)), Duration::from_secs(1009), "멈춘 시간은 끊긴 때부터");
        assert_eq!(h.good(at(t0, 1011)).0.present_since, None);
    }

    #[test]
    fn revive_good_frame_resets_the_failure_but_keeps_the_rate_limit() {
        let t0 = Instant::now();
        let h = failing(t0, 1).bad(at(t0, 3), true).requested(at(t0, 11));
        let (h, back) = h.good(at(t0, 20));
        assert_eq!(back, Some(Duration::from_secs(9)));
        assert_eq!((h.failing_since, h.failed_opens, h.breaks, h.last_good), (None, 0, 0, Some(at(t0, 20))));
        assert_eq!((h.last_request, h.total, h.recent.len()), (Some(at(t0, 11)), 1, 1), "요청 기록은 남는다");
        assert_eq!(revive_step(true, true, &h, at(t0, 21)), ReviveStep::Retry);
        assert_eq!(h.clone().good(at(t0, 21)).1, None);
        let h = h.bad(at(t0, 25), false);
        assert_eq!(revive_step(true, true, &h, at(t0, 26)), ReviveStep::Retry);
        assert_eq!(revive_step(true, true, &h, at(t0, 35)), ReviveStep::Retry);
        assert_eq!(revive_step(true, true, &h, at(t0, 70)), ReviveStep::Retry);
        assert_eq!(revive_step(true, true, &h, at(t0, 71)), ReviveStep::Request);
        let (_, back) = failing(t0, 1).good(at(t0, 5));
        assert_eq!(back, None);
    }

    #[test]
    fn revive_stops_after_six_requests_in_an_hour_and_resumes_when_the_hour_passes() {
        let t0 = Instant::now();
        let mut h = failing(t0, 1);
        let (mut asked, mut gave_up, mut waited) = (vec![], vec![], 0);
        for s in 1..=3700 {
            let now = at(t0, s);
            h = h.bad(now, true);
            match revive_step(true, true, &h, now) {
                ReviveStep::Request => {
                    asked.push(s);
                    h = h.requested(now);
                }
                ReviveStep::GiveUp => gave_up.push(s),
                ReviveStep::Wait => waited += 1,
                ReviveStep::Retry => {}
                ReviveStep::Absent => panic!("늘 보이는 카메라: {s}"),
            }
        }
        assert_eq!(asked, [11, 71, 131, 191, 251, 311, 3611, 3671]);
        assert_eq!(gave_up.first(), Some(&351), "6번째 요청을 40초 기다린 뒤 바로 그만 둔다");
        assert!(gave_up.contains(&3610) && !gave_up.contains(&3611));
        assert_eq!(gave_up.last(), Some(&3670));
        assert_eq!(gave_up.len(), (3610 - 351 + 1) + (3670 - 3651 + 1));
        assert_eq!(waited, 39 * 7 + 29, "요청 뒤 39초는 Wait (마지막 것은 3700 에서 끝남)");
        assert_eq!(h.total, 8);
        assert_eq!(h.recent.len(), 6, "한 시간이 지난 요청(11, 71)은 지운다");
        assert_eq!(h.in_last_hour(at(t0, 3700)), 6);
    }

    #[test]
    fn revive_journal_lines() {
        assert_eq!(
            revive_request_line(3, Duration::from_millis(11_400), "카메라가 멈춤 (끊김 1번, 다시 열기 실패 5번)"),
            "[카메라 살리기] 3번째 요청 (멈춘 지 11초): 카메라가 멈춤 (끊김 1번, 다시 열기 실패 5번)"
        );
        assert_eq!(revive_back_line(Duration::from_millis(10_600)), "[카메라 살리기] 다시 받음 (요청 뒤 11초)");
        assert_eq!(revive_give_up_line(6), "[카메라 살리기] 그만 둠: 지난 한 시간에 6번 요청했습니다. 카메라 선을 뽑았다 다시 꽂아야 합니다 (다시 열기는 계속합니다)");
        assert!(revive_write_failed_line(Path::new("/x/revive"), "No such file").ends_with(": /x/revive: No such file"));
    }

    fn revive_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("screw_rs_revive_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn fake_usb(d: &Path, present: bool) -> PathBuf {
        let root = d.join("usb");
        let _ = std::fs::remove_dir_all(&root);
        let mut devs = vec![("usb3", Some("1d6b\n")), ("3-1", Some("05e3\n")), ("3-1:1.0", None), ("2-1.4", Some("046d\n"))];
        if present {
            devs.extend([("3-1.4", Some("2676\n")), ("3-1.4:1.0", None)]);
        }
        for (name, vendor) in devs {
            std::fs::create_dir_all(root.join(name)).unwrap();
            if let Some(v) = vendor {
                std::fs::write(root.join(name).join("idVendor"), v).unwrap();
            }
        }
        root
    }

    #[test]
    fn basler_on_usb_reads_the_vendor_ids() {
        let d = revive_dir("usb");
        assert!(basler_on_usb(&fake_usb(&d, true)));
        assert!(!basler_on_usb(&fake_usb(&d, false)), "Basler 가 없는 목록");
        assert!(!basler_on_usb(&d.join("없는 폴더")), "목록을 읽을 수 없으면 없는 것으로");
        let root = fake_usb(&d, false);
        std::fs::create_dir_all(root.join("3-1.4")).unwrap();
        std::fs::write(root.join("3-1.4").join("idVendor"), "2676").unwrap();
        assert!(basler_on_usb(&root), "줄바꿈이 없어도");
        std::fs::remove_dir_all(root.join("3-1.4")).unwrap();
        assert!(!basler_on_usb(&root));
        for (id, want) in [("2676\n", true), ("2676", true), (" 2676 \n", true), ("26760", false), ("1d6b\n", false), ("", false)] {
            assert_eq!(is_basler_vendor(id), want, "{id:?}");
        }
        assert_eq!(USB_DEVICES, "/sys/bus/usb/devices");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn revive_request_file_is_written_whole_then_renamed() {
        let d = revive_dir("write");
        let f = revive_path(Some(d.join("revive").to_str().unwrap()));
        write_revive_request(&f, "2024-10-15T10:20:30 까닭\n").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "2024-10-15T10:20:30 까닭\n");
        assert!(!revive_tmp_path(&f).exists(), "임시 파일은 남지 않는다");
        write_revive_request(&f, "두 번째\n").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "두 번째\n");
        let gone = d.join("없는 폴더").join("revive");
        assert!(write_revive_request(&gone, "x").is_err());
        assert!(!d.join("없는 폴더").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn shown(sh: &Shared) -> Vec<String> {
        statuses(sh).into_iter().map(|s| s.0).collect()
    }

    fn run_scripted(sh: &Shared, raw: &str, script: Vec<Option<usize>>) {
        let plan = parse_source(raw, PathKind::Other).unwrap();
        let mut todo = script.into_iter();
        run_capture(
            sh,
            &plan,
            &Params::default(),
            |_, _| match todo.next() {
                Some(n) => n.map(|n| fake(n, 0.0)),
                None => {
                    sh.stop();
                    None
                }
            },
            || None,
        );
    }

    #[test]
    fn capture_loop_requests_one_revive_and_resets_when_frames_return() {
        let d = revive_dir("loop");
        let f = d.join("revive");
        let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        let mut script = vec![Some(3)];
        script.extend([None; 9]);
        script.push(Some(2));
        script.extend([None; 2]);
        run_scripted(&sh, "basler", script);
        let files: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).filter(|n| n != "usb").collect();
        assert_eq!(files, ["revive"], "요청 파일 하나뿐 (임시 파일 없음)");
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.ends_with(" 카메라가 멈춤 (끊김 1번, 다시 열기 실패 6번)\n"), "{text}");
        assert_eq!(
            *lock(&sh.noted),
            [
                format!("[카메라 살리기] 켜짐: 끊긴 뒤 10초 동안 화면이 없으면 {} 를 만들어 USB 전원을 끊었다 켭니다", f.display()),
                "[카메라 살리기] 1번째 요청 (멈춘 지 11초): 카메라가 멈춤 (끊김 1번, 다시 열기 실패 6번)".to_string(),
                "[카메라 살리기] 다시 받음 (요청 뒤 8초)".to_string(),
            ]
        );
        let open_failed = "카메라를 열 수 없습니다: basler (2초 뒤 다시 시도)";
        let mut want = vec!["카메라 연결 중", "카메라 연결 중", "카메라 basler 연결됨 (4x3)", "카메라 basler 연결됨 (4x3)", "카메라 basler 연결됨 (4x3)", "카메라 화면이 끊겼습니다. 다시 연결합니다"];
        want.extend([open_failed; 5]);
        want.extend([REVIVING_TEXT; 4]);
        want.extend(["카메라 연결 중", "카메라 연결 중", "카메라 basler 연결됨 (4x3)", "카메라 basler 연결됨 (4x3)", "카메라 화면이 끊겼습니다. 다시 연결합니다"]);
        want.extend([open_failed; 3]);
        assert_eq!(shown(&sh), want);
        assert_eq!(
            *lock(&sh.said),
            [
                "카메라 상태: 카메라 basler 연결됨 (4x3)",
                "카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다",
                "카메라 상태: 카메라를 열 수 없습니다: basler (2초 뒤 다시 시도)",
                "카메라 상태: 카메라 basler 연결됨 (4x3)",
                "카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다",
                "카메라 상태: 카메라를 열 수 없습니다: basler (2초 뒤 다시 시도)",
            ]
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn request_loop_also_requests_a_revive() {
        let d = revive_dir("req");
        let f = d.join("revive");
        let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        let mut fakes = vec![(vec![true, false], vec![true]); 2].into_iter();
        let mut opens = 0;
        let plan = parse_source("basler:req", PathKind::Other).unwrap();
        run_capture(
            &sh,
            &plan,
            &Params::default(),
            |_, _| {
                opens += 1;
                if (2..=8).contains(&opens) {
                    return None;
                }
                match fakes.next() {
                    Some((asks, reads)) => Some(ReqFake { sh: &sh, asks: asks.into(), reads: reads.into() }),
                    None => {
                        sh.stop();
                        None
                    }
                }
            },
            || None,
        );
        assert!(f.exists());
        let noted = lock(&sh.noted).clone();
        let lines: Vec<&String> = noted.iter().filter(|l| l.starts_with("[카메라 살리기]")).collect();
        assert_eq!(lines.len(), 3, "{noted:?}");
        assert_eq!(lines[1], "[카메라 살리기] 1번째 요청 (멈춘 지 11초): 카메라가 멈춤 (끊김 1번, 다시 열기 실패 6번)");
        assert_eq!(lines[2], "[카메라 살리기] 다시 받음 (요청 뒤 4초)");
        let s = shown(&sh);
        assert_eq!(s.iter().filter(|t| *t == REVIVING_TEXT).count(), 2, "{s:?}");
        assert_eq!(s.last().map(String::as_str), Some("카메라를 열 수 없습니다: basler:req (2초 뒤 다시 시도)"), "새 끊김은 기다림 글이 아니다");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn capture_loop_without_the_revive_folder_logs_once_and_keeps_retrying() {
        let d = revive_dir("nodir");
        let f = d.join("없는 폴더").join("revive");
        let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        let mut script = vec![Some(1)];
        script.extend([None; 40]);
        run_scripted(&sh, "basler:5", script);
        let noted = lock(&sh.noted).clone();
        assert_eq!(noted.len(), 2, "{noted:?}");
        assert!(noted[1].starts_with(&format!("[카메라 살리기] 요청 파일을 쓸 수 없어 살리기 없이 다시 열기만 합니다: {}: ", f.display())), "{noted:?}");
        let s = shown(&sh);
        assert!(!s.iter().any(|t| t == REVIVING_TEXT || t == REPLUG_TEXT), "요청하지 못했으면 늘 하던 글 그대로: {s:?}");
        assert_eq!(s.iter().filter(|t| t.starts_with("카메라를 열 수 없습니다: basler:5")).count(), 41, "멈추는 열기까지");
        assert!(!d.join("없는 폴더").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn capture_loop_never_requests_for_non_basler_or_when_off() {
        let d = revive_dir("other");
        let f = d.join("revive");
        for (raw, file) in [("007", Some(f.clone())), ("aravis", Some(f.clone())), ("basler", None)] {
            let sh = Shared { instant: true, revive_file: file, ..Shared::new() };
            let mut script = vec![Some(2)];
            script.extend([None; 30]);
            run_scripted(&sh, raw, script);
            assert!(lock(&sh.noted).is_empty(), "{raw}");
            assert!(!shown(&sh).iter().any(|t| t == REVIVING_TEXT), "{raw}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn capture_loop_never_requests_when_the_camera_is_not_on_usb() {
        let d = revive_dir("absent");
        let f = d.join("revive");
        for script in [vec![None; 60], [vec![Some(2)], vec![None; 60]].concat()] {
            let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, false), ..Shared::new() };
            run_scripted(&sh, "basler", script);
            assert!(!f.exists());
            let noted = lock(&sh.noted).clone();
            assert_eq!(noted.len(), 2, "{noted:?}");
            assert_eq!(noted[1], "[카메라 살리기] 카메라가 USB 에 보이지 않아 요청하지 않습니다 (선이 빠졌나 확인. 다시 열기는 계속합니다)");
            let s = shown(&sh);
            assert_eq!(s.last().map(String::as_str), Some(ABSENT_TEXT));
            assert!(!s.iter().any(|t| t == REVIVING_TEXT || t == REPLUG_TEXT), "{s:?}");
            assert_eq!(*lock(&sh.said).last().unwrap(), "카메라 상태: 카메라를 열 수 없습니다: basler (2초 뒤 다시 시도)");
            assert!(!lock(&sh.said).iter().any(|l| l.contains("USB 에 보이지")));
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn capture_loop_revives_a_camera_already_hung_at_start() {
        let d = revive_dir("hung");
        let f = d.join("revive");
        let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        let mut script = vec![None; 7];
        script.push(Some(1));
        run_scripted(&sh, "basler", script);
        assert!(f.exists());
        assert_eq!(
            lock(&sh.noted)[1..],
            [
                "[카메라 살리기] 1번째 요청 (멈춘 지 10초): 카메라가 멈춤 (끊김 0번, 다시 열기 실패 6번)".to_string(),
                "[카메라 살리기] 다시 받음 (요청 뒤 4초)".to_string(),
            ]
        );
        let s = shown(&sh);
        assert_eq!(s.iter().filter(|t| *t == REVIVING_TEXT).count(), 2, "{s:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn capture_loop_gives_up_after_the_hourly_cap() {
        let d = revive_dir("cap");
        let f = d.join("revive");
        let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        let mut script = vec![Some(1)];
        script.extend([None; 200]);
        run_scripted(&sh, "basler", script);
        let noted = lock(&sh.noted).clone();
        let asked = noted.iter().filter(|l| l.contains("번째 요청")).count();
        assert_eq!(asked, 6, "{noted:?}");
        assert_eq!(noted.iter().filter(|l| l.contains("그만 둠")).count(), 1, "그만 둔 것은 한 번만 적는다: {noted:?}");
        let s = shown(&sh);
        assert_eq!(s.last().map(String::as_str), Some(REPLUG_TEXT));
        assert_eq!(*lock(&sh.said).last().unwrap(), "카메라 상태: 카메라를 열 수 없습니다: basler (2초 뒤 다시 시도)", "journal 의 상태 줄은 그대로");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn request_loop_waits_for_the_screen_before_the_next_request() {
        let sh = Shared { instant: true, ..Shared::new() };
        lock(&sh.paints).extend([true, true, false]);
        let opens = run_req(&sh, "basler:req", vec![(vec![true, true, true, false], vec![true, true, true])], &fast());
        let one = (Target::PylonReq { cap: None, roi: None }, Setup { buffer_size: None, mjpg: None });
        assert_eq!(opens, [one.clone(), one]);
        assert_eq!(
            steps(&sh),
            [
                "state k=0 ok=false 카메라 연결 중",
                "request",
                "read",
                "state k=1 ok=true 카메라 연결 중",
                "state k=1 ok=true 카메라 basler:req 연결됨 (4x3)",
                "wait k=1 drawn",
                "request",
                "read",
                "state k=2 ok=true 카메라 basler:req 연결됨 (4x3)",
                "wait k=2 drawn",
                "request",
                "read",
                "state k=3 ok=true 카메라 basler:req 연결됨 (4x3)",
                "wait k=3 timeout",
                "request",
                "state k=3 ok=false 카메라 화면이 끊겼습니다. 다시 연결합니다",
                "sleep 1ms",
                "state k=3 ok=false 카메라를 열 수 없습니다: basler:req (2초 뒤 다시 시도)",
                "sleep 5ms",
            ]
        );
        assert_eq!(sh.drawn.get(), 2, "화면이 그린 장은 2 번까지");
        assert!(lock(&sh.noted).is_empty(), "10초가 지나지 않았으면 기록 줄이 없다");
        assert_eq!(*lock(&sh.said), ["카메라 상태: 카메라 basler:req 연결됨 (4x3)", "카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다", "카메라 상태: 카메라를 열 수 없습니다: basler:req (2초 뒤 다시 시도)"]);
    }

    #[test]
    fn request_loop_read_failure_is_broken_and_reopens() {
        let sh = Shared { instant: true, ..Shared::new() };
        lock(&sh.paints).extend([true]);
        let opens = run_req(&sh, "basler:req:5", vec![(vec![true, true], vec![true, false]), (vec![false], vec![])], &fast());
        assert_eq!(opens.len(), 3);
        assert!(opens.iter().all(|o| o.0 == Target::PylonReq { cap: Some(5), roi: None }));
        let s = steps(&sh);
        let calls: Vec<&str> = s.iter().map(String::as_str).filter(|l| matches!(*l, "request" | "read") || l.starts_with("wait") || l.contains("끊겼") || l.contains("연결됨")).collect();
        assert_eq!(
            calls,
            [
                "request",
                "read",
                "state k=1 ok=true 카메라 basler:req:5 연결됨 (4x3)",
                "wait k=1 drawn",
                "request",
                "read",
                "state k=1 ok=false 카메라 화면이 끊겼습니다. 다시 연결합니다",
                "request",
                "state k=1 ok=false 카메라 화면이 끊겼습니다. 다시 연결합니다",
            ]
        );
    }

    #[test]
    fn request_loop_paces_requests_to_the_cap() {
        let sh = Shared { instant: true, ..Shared::new() };
        lock(&sh.paints).extend([true, false]);
        run_req(&sh, "basler:req:4", vec![(vec![true, true, false], vec![true, true])], &fast());
        let s = steps(&sh);
        let order: Vec<&str> = s.iter().map(String::as_str).filter(|l| matches!(*l, "request" | "read") || l.starts_with("wait") || l.starts_with("sleep 2")).collect();
        assert_eq!(order.len(), 9, "{s:?}");
        assert_eq!(order[..3], ["request", "read", "wait k=1 drawn"]);
        assert!(order[3].starts_with("sleep 2"), "{s:?}");
        assert_eq!(order[4..7], ["request", "read", "wait k=2 timeout"]);
        assert!(order[7].starts_with("sleep 2"), "{s:?}");
        assert_eq!(order[8], "request");
        let paced: Vec<Duration> = lock(&sh.trace).iter().filter_map(|l| if let Log::Sleep(d) = l { (*d > Duration::from_millis(100)).then_some(*d) } else { None }).collect();
        assert_eq!(paced.len(), 2);
        for d in paced {
            assert!(d <= Duration::from_millis(250) && d > Duration::from_millis(150), "{d:?}");
        }
        let sh = Shared { instant: true, ..Shared::new() };
        lock(&sh.paints).extend([true, true]);
        run_req(&sh, "basler:req", vec![(vec![true, true, false], vec![true, true])], &fast());
        let s = steps(&sh);
        let i = s.iter().position(|l| l == "wait k=1 drawn").unwrap();
        assert_eq!(s[i + 1], "request", "{s:?}");
    }

    #[test]
    fn request_loop_waits_on_the_real_gate_and_stops_promptly() {
        let sh = Arc::new(Shared::new());
        let p = Params { draw_wait: Duration::from_millis(80), ..fast() };
        let screen = {
            let sh = Arc::clone(&sh);
            std::thread::spawn(move || {
                let t0 = Instant::now();
                while sh.alive() && t0.elapsed() < Duration::from_secs(10) {
                    let k = sh.k();
                    if k > sh.drawn.get() && k < 3 {
                        std::thread::sleep(Duration::from_millis(10));
                        sh.drawn.mark(k);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
        };
        let t0 = Instant::now();
        run_req(&sh, "basler:req", vec![(vec![true, true, true, true, false], vec![true, true, true, true])], &p);
        screen.join().unwrap();
        let s = steps(&sh);
        let waits: Vec<&str> = s.iter().map(String::as_str).filter(|l| l.starts_with("wait")).collect();
        assert_eq!(waits, ["wait k=1 drawn", "wait k=2 drawn", "wait k=3 timeout", "wait k=4 timeout"]);
        assert!(t0.elapsed() >= Duration::from_millis(160), "시간을 넘긴 두 장은 80 ms 씩 기다린다: {:?}", t0.elapsed());
        let sh = Arc::new(Shared::new());
        let p = Params { draw_wait: Duration::from_secs(30), ..fast() };
        let stopper = {
            let sh = Arc::clone(&sh);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                sh.stop();
            })
        };
        let t0 = Instant::now();
        run_req(&sh, "basler:req", vec![(vec![true; 9], vec![true; 9])], &p);
        stopper.join().unwrap();
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        assert_eq!(steps(&sh).iter().filter(|l| l.starts_with("wait")).count(), 1);
    }

    #[test]
    fn pylon_req_open_and_request_refuse_without_touching_the_camera() {
        assert!(Capture::open_pylon_req(None, "bad\0serial").is_none());
        assert_eq!(unsafe { sb_pylon_request(std::ptr::null_mut()) }, 0);
    }

    #[test]
    #[ignore = "진짜 Basler 카메라가 있어야 한다 (서비스가 카메라를 쓰고 있으면 멈춘 뒤에). ./scripts/test.sh pylon_req_real -- --ignored"]
    fn pylon_req_real_camera_sends_one_frame_per_request() {
        let serial = std::env::var(BASLER_SERIAL_ENV).unwrap_or_default();
        let mut cap = Capture::open_pylon_req(None, &serial).expect("pylon 요청 모드로 Basler 열기");
        assert_eq!(cap.fps(), 0.0);
        let t0 = Instant::now();
        for _ in 0..5 {
            assert!(cap.request(), "요청");
            let img = cap.read().expect("요청한 한 장");
            assert_eq!((img.w, img.h, img.bgr.len()), (2048, 1536, 2048 * 1536 * 3));
        }
        eprintln!("요청 5장: {:?}, 건너뛴 실패한 화면 {}", t0.elapsed(), cap.skipped());
        drop(cap);
        let mut cont = Capture::open_pylon(5, None, &serial).expect("이어 받기로 다시 열기");
        assert!(cont.read().is_some());
    }

    fn roi(w: u32, h: u32) -> Option<Roi> {
        Some(Roi { w, h })
    }

    #[test]
    fn basler_roi_source_words() {
        let cases = [
            ("basler@1600x1216", Source::Basler(5, roi(1600, 1216))),
            ("basler:15@1280x960", Source::Basler(15, roi(1280, 960))),
            ("basler:30@1024x768", Source::Basler(30, roi(1024, 768))),
            ("basler:30@1600x1216", Source::Basler(30, roi(1600, 1216))),
            ("basler:req@1600x1216", Source::BaslerReq(None, roi(1600, 1216))),
            ("basler:req:15@1024x768", Source::BaslerReq(Some(15), roi(1024, 768))),
            ("basler:req:30@1280x960", Source::BaslerReq(Some(30), roi(1280, 960))),
            ("basler@64x64", Source::Basler(5, roi(64, 64))),
            ("basler@2064x1552", Source::Basler(5, roi(2064, 1552))),
            ("basler@2048x1536", Source::Basler(5, roi(2048, 1536))),
            ("basler", Source::Basler(5, None)),
            ("basler:30", Source::Basler(30, None)),
            ("basler:req", Source::BaslerReq(None, None)),
            ("basler:req:15", Source::BaslerReq(Some(15), None)),
        ];
        for (raw, want) in cases {
            assert_eq!(basler_source(raw), Some(Ok(want.clone())), "{raw}");
            let p = parse_source(raw, PathKind::Other).unwrap();
            assert_eq!((p.source, p.raw.as_str(), p.file), (want, raw, false));
        }
        let shape = |raw: &str| Err(format!("Basler 카메라에서 잘라 받을 크기는 \"@가로x세로\" (예: @1600x1216) 로 적어야 합니다: {raw}"));
        for raw in [
            "basler@", "basler:15@", "basler:req@", "basler:req:15@", "basler@1600", "basler@x1216", "basler@1600x", "basler@x", "basler@1600X1216",
            "basler@ 1600x1216", "basler@1600x1216 ", "basler@+1600x1216", "basler@1600x-2", "basler@1600x1216@1", "basler@1600x1216x2", "basler@abc",
            "basler@1600.0x1216", "basler@@1600x1216",
        ] {
            assert_eq!(parse_source(raw, PathKind::Other), shape(raw), "{raw}");
        }
        let range = |raw: &str| Err(format!("Basler 카메라에서 잘라 받을 크기는 가로 64 ~ 2064, 세로 64 ~ 1552 의 짝수여야 합니다: {raw}"));
        for raw in [
            "basler@1601x1216", "basler@1600x1215", "basler:req@1023x768", "basler:30@2066x1216", "basler@1600x1554", "basler@2064x1554", "basler@62x64",
            "basler@64x62", "basler@0x0", "basler@2x2", "basler@99999999999x1216", "basler@1600x99999999999", "basler:req:15@4096x3072",
        ] {
            assert_eq!(parse_source(raw, PathKind::Other), range(raw), "{raw}");
        }
        assert_eq!(parse_source("basler:0@1600x1216", PathKind::Other), Err("Basler 카메라의 1초 장수는 1 ~ 30 이어야 합니다: basler:0@1600x1216".into()));
        assert_eq!(parse_source("basler:x@1601x1", PathKind::Other), Err("Basler 카메라의 1초 장수는 1 ~ 30 이어야 합니다: basler:x@1601x1".into()));
        assert_eq!(parse_source("basler:req:31@1600x1216", PathKind::Other), Err("Basler 요청 모드의 1초 요청 수는 1 ~ 30 이어야 합니다: basler:req:31@1600x1216".into()));
        assert_eq!(parse_source("basler:reqx@1600x1216", PathKind::Other), Err("Basler 요청 모드의 1초 요청 수는 1 ~ 30 이어야 합니다: basler:reqx@1600x1216".into()));
        for raw in ["baslerx@1600x1216", "Basler@1600x1216", "aravis@1600x1216", "rtsp://user@basler", "@1600x1216", "basler_cam@1600x1216"] {
            assert_eq!(basler_source(raw), None, "{raw}");
            assert_eq!(parse_source(raw, PathKind::Other).unwrap().source, Source::Stream(raw.into()), "{raw}");
        }
        assert_eq!(parse_source("aravis:10@1024x768", PathKind::Other), Err("Basler 카메라의 1초 장수는 1 ~ 30 이어야 합니다: aravis:10@1024x768".into()));
        assert_eq!(parse_source("basler@1600x1216", PathKind::Dir).unwrap().source, Source::Folder(PathBuf::from("basler@1600x1216")));
        assert!(parse_source("basler:req@1600x1216", PathKind::Other).unwrap().request());
        assert!(parse_source("basler:req:15@1024x768", PathKind::Other).unwrap().request());
        assert!(!parse_source("basler:30@1024x768", PathKind::Other).unwrap().request());
    }

    #[test]
    fn roi_ok_and_args_for_the_bridge() {
        assert!(Roi { w: 1600, h: 1216 }.ok());
        assert!(Roi { w: 64, h: 64 }.ok() && Roi { w: 2064, h: 1552 }.ok());
        for bad in [(1601, 1216), (1600, 1217), (62, 64), (64, 62), (2066, 1552), (2064, 1554), (0, 0), (u32::MAX - 1, 1216)] {
            assert!(!Roi { w: bad.0, h: bad.1 }.ok(), "{bad:?}");
            assert_eq!(roi_args(Some(Roi { w: bad.0, h: bad.1 })), None, "{bad:?}");
        }
        assert_eq!(roi_args(None), Some((0, 0)));
        assert_eq!(roi_args(roi(1280, 960)), Some((1280, 960)));
        assert_eq!(parse_roi("1024x768", "basler@1024x768"), Ok(Roi { w: 1024, h: 768 }));
    }

    #[test]
    fn basler_roi_plan_target_and_setup() {
        let sized = Params { size: (1920, 1080), ..Params::default() };
        let p = parse_source("basler:30@1024x768", PathKind::Other).unwrap();
        let t = target_for(&p.source, &p.raw).unwrap();
        assert_eq!(t, Target::Pylon(30, roi(1024, 768)));
        assert_eq!(setup_for(&t, false, &sized), Setup { buffer_size: None, mjpg: None });
        let p = parse_source("basler:req:15@1600x1216", PathKind::Other).unwrap();
        let t = target_for(&p.source, &p.raw).unwrap();
        assert_eq!(t, Target::PylonReq { cap: Some(15), roi: roi(1600, 1216) });
        assert_eq!(setup_for(&t, false, &sized), Setup { buffer_size: None, mjpg: None });
        assert_eq!(target_for(&Source::Basler(15, roi(1280, 960)), "basler:15@1280x960"), Ok(Target::Pylon(15, roi(1280, 960))));
        assert_eq!(target_for(&Source::BaslerReq(None, roi(1280, 960)), "basler:req@1280x960"), Ok(Target::PylonReq { cap: None, roi: roi(1280, 960) }));
    }

    #[test]
    fn capture_loop_basler_roi_reaches_the_opener_and_shows_the_frame_size() {
        let sh = Shared::new();
        let plan = parse_source("basler:30@1024x768", PathKind::Other).unwrap();
        let mut opens = vec![];
        run_capture(
            &sh,
            &plan,
            &fast(),
            |t, s| {
                opens.push((t.clone(), *s));
                if opens.len() >= 2 {
                    sh.stop();
                    return None;
                }
                Some(Fake { left: 1, fps: 0.0, w: 1024, h: 768 })
            },
            || panic!("Basler 는 USB 카메라 번호를 찾지 않는다"),
        );
        assert_eq!(opens[0], (Target::Pylon(30, roi(1024, 768)), Setup { buffer_size: None, mjpg: None }));
        assert_eq!(opens[0], opens[1], "다시 열 때도 같은 크기");
        assert_eq!(
            statuses(&sh),
            [
                st("카메라 연결 중", 0, false, false),
                st("카메라 연결 중", 1, true, true),
                st("카메라 basler:30@1024x768 연결됨 (1024x768)", 1, true, true),
                st("카메라 화면이 끊겼습니다. 다시 연결합니다", 1, false, false),
                st("카메라를 열 수 없습니다: basler:30@1024x768 (2초 뒤 다시 시도)", 1, false, false),
            ]
        );
        let sh = Shared { instant: true, ..Shared::new() };
        lock(&sh.paints).extend([true]);
        let opens = run_req(&sh, "basler:req:15@1024x768", vec![(vec![true, false], vec![true])], &fast());
        assert_eq!(opens.len(), 2);
        assert!(opens.iter().all(|o| *o == (Target::PylonReq { cap: Some(15), roi: roi(1024, 768) }, Setup { buffer_size: None, mjpg: None })), "{opens:?}");
        assert!(steps(&sh).contains(&"state k=1 ok=true 카메라 basler:req:15@1024x768 연결됨 (4x3)".to_string()), "{:?}", steps(&sh));
        assert!(parse_source("basler:req@1601x1216", PathKind::Other).is_err());
    }

    #[test]
    fn pylon_open_refuses_bad_sizes_without_touching_the_camera() {
        assert!(Capture::open_pylon(5, roi(1601, 1216), "").is_none());
        assert!(Capture::open_pylon(5, roi(4096, 3072), "").is_none());
        assert!(Capture::open_pylon_req(roi(1600, 1215), "").is_none());
        assert!(Capture::open_pylon_req(roi(0, 0), "").is_none());
        let s = CString::new("").unwrap();
        for (w, h) in [(1601, 1216), (1600, 1217), (0, 1216), (1600, 0), (-2, 1216), (1600, -2), (-1, -1)] {
            assert!(unsafe { sb_pylon_open(0, s.as_ptr(), 1, w, h) }.is_null(), "{w}x{h}");
        }
    }

    #[test]
    #[ignore = "진짜 Basler 카메라가 있어야 한다 (서비스가 카메라를 쓰고 있으면 멈춘 뒤에). ./scripts/test.sh pylon_roi_real -- --ignored"]
    fn pylon_roi_real_camera_gives_bgr_1280x960() {
        let serial = std::env::var(BASLER_SERIAL_ENV).unwrap_or_default();
        let mut cap = Capture::open_pylon(15, roi(1280, 960), &serial).expect("pylon 으로 Basler 를 1280x960 으로 열기");
        assert_eq!(cap.fps(), 15.0);
        for _ in 0..3 {
            let img = cap.read().expect("한 장");
            assert_eq!((img.w, img.h, img.bgr.len()), (1280, 960, 1280 * 960 * 3));
        }
        drop(cap);
        let mut req = Capture::open_pylon_req(roi(1280, 960), &serial).expect("요청 모드로 1280x960");
        assert!(req.request(), "요청");
        let img = req.read().expect("요청한 한 장");
        assert_eq!((img.w, img.h), (1280, 960));
        drop(req);
        let mut back = Capture::open_pylon(5, None, &serial).expect("기본 크기로 다시 열기");
        let img = back.read().expect("한 장");
        assert_eq!((img.w, img.h), (2048, 1536));
    }

    #[test]
    fn bayer_capture_turns_gstreamer_rggb_into_right_colours() {
        let pipe = "videotestsrc num-buffers=2 ! video/x-bayer,format=rggb,width=320,height=240,framerate=5/1 ! appsink";
        let mut cap = Capture::open(&Target::Bayer(pipe.into())).expect("GStreamer 로 열기");
        let img = cap.read().expect("한 장");
        assert_eq!((img.w, img.h, img.bgr.len()), (320, 240, 320 * 240 * 3));
        let at = |i: usize| {
            let (x, y) = ((img.w as f64 * (i as f64 + 0.5) / 7.0) as usize, img.h / 4);
            let o = (y * img.w + x) * 3;
            (img.bgr[o], img.bgr[o + 1], img.bgr[o + 2])
        };
        let bars = [(255, 255, 255), (0, 255, 255), (255, 255, 0), (0, 255, 0), (255, 0, 255), (0, 0, 255), (255, 0, 0)];
        for (i, want) in bars.into_iter().enumerate() {
            let got = at(i);
            let near = |a: u8, b: u8| a.abs_diff(b) <= 8;
            assert!(near(got.0, want.0) && near(got.1, want.1) && near(got.2, want.2), "막대 {i}: BGR {got:?}, 바라는 것 {want:?}");
        }
        let mut rgb = Capture::open(&Target::Bayer("videotestsrc num-buffers=1 ! video/x-raw,format=BGR,width=64,height=48 ! appsink".into())).expect("열기");
        assert!(rgb.read().is_none());
    }

    #[test]
    fn capture_loop_video_file_loops_without_lost() {
        let sh = Shared::new();
        let plan = parse_source("dir/clip.mp4", PathKind::File).unwrap();
        let mut n = 0;
        run_capture(
            &sh,
            &plan,
            &fast(),
            |t, s| {
                assert_eq!((t, s), (&Target::Url("dir/clip.mp4".into()), &Setup { buffer_size: None, mjpg: None }));
                n += 1;
                if n == 2 {
                    sh.stop();
                }
                Some(fake(2, 1000.0))
            },
            || None,
        );
        assert_eq!(
            statuses(&sh),
            [
                st("영상 파일: clip.mp4", 0, false, false),
                st("영상 파일: clip.mp4", 1, true, true),
                st("영상 파일: clip.mp4", 2, true, true),
                st("영상 파일: clip.mp4", 2, true, true),
            ]
        );
    }

    #[test]
    fn capture_loop_auto_without_camera_and_with_found_one() {
        let sh = Shared::new();
        let plan = parse_source("auto", PathKind::Other).unwrap();
        let (mut finds, mut opens) = (0, 0);
        run_capture(
            &sh,
            &plan,
            &fast(),
            |t, s| {
                assert_eq!(t, &Target::Index(3));
                assert!(s.mjpg.is_some());
                opens += 1;
                if opens == 2 {
                    sh.stop();
                    return None;
                }
                Some(fake(1, 0.0))
            },
            || {
                finds += 1;
                (finds > 1).then(|| "03".to_string())
            },
        );
        assert_eq!(
            statuses(&sh),
            [
                st("USB 카메라를 찾지 못했습니다 (2초 뒤 다시 찾음)", 0, false, false),
                st("카메라 연결 중", 0, false, false),
                st("카메라 연결 중", 1, true, true),
                st("카메라 03 연결됨 (4x3)", 1, true, true),
                st("카메라 화면이 끊겼습니다. 다시 연결합니다", 1, false, false),
                st("카메라를 열 수 없습니다: 03 (2초 뒤 다시 시도)", 1, false, false),
            ]
        );
    }

    #[test]
    fn shared_pause_wakes_on_stop() {
        let sh = Arc::new(Shared::new());
        let s2 = Arc::clone(&sh);
        let t = std::thread::spawn(move || {
            let t0 = Instant::now();
            let alive = s2.pause(Duration::from_secs(30));
            (alive, t0.elapsed())
        });
        std::thread::sleep(Duration::from_millis(50));
        sh.stop();
        let (alive, took) = t.join().unwrap();
        assert!(!alive);
        assert!(took < Duration::from_secs(5), "{took:?}");
        assert!(!sh.pause(Duration::from_secs(30)));
    }

    #[test]
    fn read_photo_missing_or_bad_path_is_none() {
        assert!(read_photo(Path::new("/nonexistent/x.jpg")).is_none());
        assert!(read_photo(Path::new("")).is_none());
        assert!(read_photo(Path::new("tests/data/cam_names/sub.jpg")).is_none());
        assert!(decode_photo(&[]).is_none());
        assert!(decode_photo(b"not an image").is_none());
    }

    #[test]
    fn latest_at_and_peek_at_give_frame_with_its_own_time() {
        let t0 = Instant::now();
        let (t1, t2) = (t0 + Duration::from_millis(10), t0 + Duration::from_millis(20));
        let (a, b) = (Arc::new(img(2, 2, 1)), Arc::new(img(2, 2, 2)));
        let s = State::default();
        assert!(matches!(s.latest_at(u64::MAX), (None, 0, None)));
        let s = s.put(Arc::clone(&a), t1);
        let (f, k, t) = s.latest_at(u64::MAX);
        assert!(f.is_some_and(|f| Arc::ptr_eq(&f, &a)) && k == 1 && t == Some(t1));
        let s = s.put(Arc::clone(&b), t2);
        let (f, k, t) = s.latest_at(1);
        assert!(f.is_some_and(|f| Arc::ptr_eq(&f, &b)) && k == 2 && t == Some(t2));
        let (f, k, t) = s.latest_at(2);
        assert!(f.is_none() && k == 2 && t == Some(t2));
        let (f, k, t) = s.peek_at();
        assert!(f.is_some_and(|f| Arc::ptr_eq(&f, &b)) && k == 2 && t == Some(t2));
        let s = s.lost("끊김".into());
        assert!(matches!(s.peek_at(), (None, 2, Some(t)) if t == t2));
    }

    fn seg(marker: u8, body: &[u8]) -> Vec<u8> {
        let len = (body.len() + 2) as u16;
        [&[0xFF, marker][..], &len.to_be_bytes(), body].concat()
    }

    const SOI: [u8; 2] = [0xFF, 0xD8];
    const EOI: [u8; 2] = [0xFF, 0xD9];

    fn jpeg_without_eoi(apps: &[Vec<u8>]) -> Vec<u8> {
        let scan = [0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD3, 0x56, 0xFF, 0x00];
        [SOI.to_vec(), apps.concat(), seg(0xDB, &[0; 5]), seg(0xDA, &[1, 2, 3]), scan.to_vec()].concat()
    }

    fn tiff(le: bool, tags: &[u16]) -> Vec<u8> {
        let u16b = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let u32b = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut t = if le { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        t.extend(u32b(8));
        t.extend(u16b(tags.len() as u16));
        for &tag in tags {
            t.extend(u16b(tag));
            t.extend(u16b(3));
            t.extend(u32b(1));
            t.extend(u16b(6));
            t.extend([0, 0]);
        }
        t.extend(u32b(0));
        t
    }

    fn exif_seg(tags: &[u16]) -> Vec<u8> {
        seg(0xE1, &[EXIF_HEAD.to_vec(), tiff(true, tags)].concat())
    }

    fn xmp_seg(text: &str) -> Vec<u8> {
        seg(0xE1, &[XMP_HEAD, text.as_bytes()].concat())
    }

    #[test]
    fn scan_jpeg_needs_end_marker_after_scan_data() {
        assert_eq!(scan_jpeg(&[]), None);
        assert_eq!(scan_jpeg(&[0xFF]), None);
        assert_eq!(scan_jpeg(b"\x89PNG\r\n\x1a\n"), None);
        assert!(!scan_jpeg(&SOI).unwrap().complete);
        assert!(scan_jpeg(&[SOI, EOI].concat()).unwrap().complete);
        let body = jpeg_without_eoi(&[]);
        assert!(!scan_jpeg(&body).unwrap().complete);
        assert!(scan_jpeg(&[body.clone(), EOI.to_vec()].concat()).unwrap().complete);
        assert!(scan_jpeg(&[body.clone(), vec![0xFF, 0xFF], EOI.to_vec(), b"trailer".to_vec()].concat()).unwrap().complete);
        assert!(!scan_jpeg(&[body, vec![0xFF]].concat()).unwrap().complete);
    }

    #[test]
    fn scan_jpeg_does_not_take_eoi_inside_a_segment() {
        let thumb = [EXIF_HEAD, &[0xFF, 0xD8, 0x00, 0xFF, 0xD9]].concat();
        let b = jpeg_without_eoi(&[seg(0xE1, &thumb)]);
        assert!(b.windows(2).any(|w| w == EOI));
        assert!(!scan_jpeg(&b).unwrap().complete);
    }

    #[test]
    fn scan_jpeg_broken_or_cut_segment_is_incomplete() {
        let app = seg(0xE0, b"JFIF\0abc");
        for cut in 1..app.len() {
            let b = [&SOI[..], &app[..cut]].concat();
            assert!(!scan_jpeg(&b).unwrap().complete, "cut {cut}");
        }
        for len in [0u8, 1] {
            let b = [&SOI[..], &[0xFF, 0xE0, 0, len], &EOI].concat();
            assert_eq!(scan_jpeg(&b).unwrap(), JpegScan { complete: true, ..Default::default() }, "len {len}");
            let b = [jpeg_without_eoi(&[]), vec![0xFF, 0xC4, 0, len], EOI.to_vec()].concat();
            assert!(!scan_jpeg(&b).unwrap().complete, "len {len}");
        }
        assert!(scan_jpeg(&[&SOI[..], b"junk", &EOI].concat()).unwrap().complete);
    }

    #[test]
    fn scan_jpeg_collects_exif_and_xmp_like_pil() {
        let b = [
            jpeg_without_eoi(&[exif_seg(&[0x0110]), exif_seg(&[0x0112]), xmp_seg("first"), xmp_seg("second")]),
            xmp_seg("after scan"),
            EOI.to_vec(),
        ]
        .concat();
        let s = scan_jpeg(&b).unwrap();
        assert!(s.complete);
        assert_eq!(s.exif.unwrap(), [EXIF_HEAD.to_vec(), tiff(true, &[0x0110]), tiff(true, &[0x0112])].concat());
        assert_eq!(s.xmp.as_deref(), Some(&b"second"[..]));
    }

    fn tiff_entry(le: bool, typ: u16, count: u32, four: &[u8; 4]) -> Vec<u8> {
        let u16b = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let u32b = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut t = if le { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        t.extend(u32b(8));
        t.extend(u16b(1));
        t.extend(u16b(0x0112));
        t.extend(u16b(typ));
        t.extend(u32b(count));
        t.extend(four);
        t.extend(u32b(0));
        t
    }

    #[test]
    fn uint_reads_both_byte_orders() {
        assert_eq!(uint(&[0x12, 0x34], true), 0x3412);
        assert_eq!(uint(&[0x12, 0x34], false), 0x1234);
        assert_eq!(uint(&[1, 2, 3, 4, 5, 6, 7, 8], false), 0x0102_0304_0506_0708);
        assert_eq!(uint(&[1, 2, 3, 4, 5, 6, 7, 8], true), 0x0807_0605_0403_0201);
        assert_eq!(uint(&[], true), 0);
    }

    #[test]
    fn segment_len_is_at_least_two_only_in_the_header() {
        for len in [0, 1, 2, 3, 16, 65535] {
            assert_eq!(segment_len(len, true), len.max(2), "머리 {len}");
            assert_eq!(segment_len(len, false), len, "그림 데이터 {len}");
        }
    }

    #[test]
    fn pick_turn_prefers_exif_and_keeps_only_2_to_8() {
        for o in 1..=8u8 {
            for dpi in [false, true] {
                assert_eq!(pick_turn(Some(ExifTurn::Turn(o)), None, dpi), Some(o));
                assert_eq!(pick_turn(Some(ExifTurn::Turn(o)), Some(3), dpi), Some(o), "EXIF 에 칸이 있으면 XMP 를 보지 않는다");
                assert_eq!(pick_turn(None, Some(o), dpi), Some(o));
                assert_eq!(pick_turn(Some(ExifTurn::Missing), Some(o), dpi), Some(o));
            }
        }
        for o in [0u8, 1, 9, 255] {
            assert_eq!(pick_turn(None, Some(o), false), Some(1));
            assert_eq!(pick_turn(Some(ExifTurn::Missing), Some(o), true), Some(1));
        }
        assert_eq!(pick_turn(None, None, true), Some(1));
        assert_eq!(pick_turn(Some(ExifTurn::Unreadable), Some(6), false), Some(1));
        assert_eq!(pick_turn(Some(ExifTurn::Unreadable), Some(6), true), None);
        assert_eq!(pick_turn(Some(ExifTurn::Unreadable), None, true), None);
    }

    #[test]
    fn xmp_orientation_matches_pil_pattern() {
        assert_eq!(xmp_orientation(br#"<rdf:Description tiff:Orientation="6"/>"#), Some(6));
        assert_eq!(xmp_orientation(b"<tiff:Orientation>8</tiff:Orientation>"), Some(8));
        assert_eq!(xmp_orientation(br#"tiff:Orientation="3" tiff:Orientation="6""#), Some(3));
        assert_eq!(xmp_orientation(br#"tiff:Orientation="x" <tiff:Orientation>5<"#), Some(5));
        assert_eq!(xmp_orientation(b"tiff:Orientation='6'"), None);
        assert_eq!(xmp_orientation(br#"tiff:Orientation = "6""#), None);
        assert_eq!(xmp_orientation(br#"tiff:Orientation=""#), None);
        assert_eq!(xmp_orientation(b"tiff:Orientation"), None);
        assert_eq!(xmp_orientation(b""), None);
        assert_eq!(xmp_orientation(br#"tiff:Orientation="12""#), Some(1));
    }

    #[test]
    fn photo_turn_skips_unfinished_jpeg_and_picks_xmp_only_when_exif_has_none() {
        let done = |apps: &[Vec<u8>]| [jpeg_without_eoi(apps), EOI.to_vec()].concat();
        assert_eq!(photo_turn(b"BM...."), Some(1));
        assert_eq!(photo_turn(&[]), Some(1));
        assert_eq!(photo_turn(&jpeg_without_eoi(&[])), None);
        assert_eq!(photo_turn(&done(&[])), Some(1));
        let x6 = xmp_seg(r#"tiff:Orientation="6""#);
        assert_eq!(photo_turn(&done(&[x6.clone()])), Some(6));
        assert_eq!(photo_turn(&done(&[exif_seg(&[0x0131]), x6.clone()])), Some(6));
        assert_eq!(photo_turn(&done(&[exif_seg(&[0x0112]), x6.clone()])), Some(6));
        let x8 = xmp_seg(r#"tiff:Orientation="8""#);
        assert_eq!(photo_turn(&done(&[exif_seg(&[0x0112]), x8.clone()])), Some(6));
        assert_eq!(photo_turn(&done(&[seg(0xE1, &[EXIF_HEAD.to_vec(), tiff_entry(true, 3, 1, &[1, 0, 0, 0])].concat()), x8.clone()])), Some(1));
        assert_eq!(photo_turn(&done(&[seg(0xE1, &[EXIF_HEAD.to_vec(), tiff_entry(true, 1, 1, &[6, 0, 0, 0])].concat()), x8])), Some(1));
        assert_eq!(photo_turn(&done(&[xmp_seg(r#"tiff:Orientation="9""#)])), Some(1));
        assert_eq!(photo_turn(&done(&[xmp_seg(r#"tiff:Orientation="0""#)])), Some(1));
        assert_eq!(photo_turn(&jpeg_without_eoi(&[x6])), None);
    }

    fn corner_jpeg(xmp: Option<u8>) -> Vec<u8> {
        let (w, h) = (32u32, 16u32);
        let rgb: Vec<u8> = (0..w * h).flat_map(|i| if i % w < 16 && i / w < 8 { [255; 3] } else { [0; 3] }).collect();
        let mut out = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode(&rgb, w, h, image::ExtendedColorType::Rgb8).unwrap();
        match xmp {
            Some(o) => [&out[..2], &xmp_seg(&format!(r#"<x tiff:Orientation="{o}"/>"#)), &out[2..]].concat(),
            None => out,
        }
    }

    fn white_corner(m: &Image) -> usize {
        let at = |x: usize, y: usize| m.bgr[(y * m.w + x) * 3] as u32;
        let (r, b) = (m.w - 2, m.h - 2);
        let v = [at(1, 1), at(r, 1), at(r, b), at(1, b)];
        (0..4).max_by_key(|&i| v[i]).unwrap_or(0)
    }

    #[test]
    fn decode_photo_applies_xmp_orientation_like_pil_exif_transpose() {
        let want = [(1, 0), (2, 1), (3, 2), (4, 3), (5, 0), (6, 1), (7, 2), (8, 3)];
        for (o, corner) in want {
            let m = decode_photo(&corner_jpeg(Some(o))).unwrap_or_else(|| panic!("방향 {o}"));
            let dims = if o >= 5 { (16, 32) } else { (32, 16) };
            assert_eq!((m.w, m.h), dims, "방향 {o}");
            assert_eq!(white_corner(&m), corner, "방향 {o}");
        }
        let plain = decode_photo(&corner_jpeg(None)).unwrap();
        assert_eq!(((plain.w, plain.h), white_corner(&plain)), ((32, 16), 0));
        assert_eq!(*decode_photo(&corner_jpeg(Some(1))).unwrap().bgr, *plain.bgr);
    }

    #[test]
    fn decode_photo_applies_exif_orientation_like_xmp_one() {
        let plain = corner_jpeg(None);
        for o in 1..=8u8 {
            let exif = seg(0xE1, &[EXIF_HEAD.to_vec(), tiff_entry(o % 2 == 0, 3, 1, &if o % 2 == 0 { [o, 0, 0, 0] } else { [0, o, 0, 0] })].concat());
            let a = decode_photo(&[&plain[..2], &exif, &plain[2..]].concat()).unwrap_or_else(|| panic!("방향 {o}"));
            let b = decode_photo(&corner_jpeg(Some(o))).unwrap();
            assert_eq!(((a.w, a.h), &*a.bgr), ((b.w, b.h), &*b.bgr), "방향 {o}");
        }
    }

    #[test]
    fn turned_pixels_land_where_the_orientation_says() {
        let (w, h) = (300usize, 275usize);
        let rgb: Vec<u8> = (0..w * h).flat_map(|i| [((i % w) * 7 % 256) as u8, ((i / w) * 5 % 256) as u8, ((i % w + i / w) % 256) as u8]).collect();
        let mut jpg = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 90).encode(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).unwrap();
        let with = |o: u8| [&jpg[..2], &xmp_seg(&format!(r#"<x tiff:Orientation="{o}"/>"#))[..], &jpg[2..]].concat();
        let base = decode_photo(&jpg).unwrap();
        assert_eq!((base.w, base.h), (w, h));
        let px = |m: &Image, x: usize, y: usize| -> [u8; 3] { [m.bgr[(y * m.w + x) * 3], m.bgr[(y * m.w + x) * 3 + 1], m.bgr[(y * m.w + x) * 3 + 2]] };
        for o in 2..=8u8 {
            let m = decode_photo(&with(o)).unwrap();
            assert_eq!((m.w, m.h), if o >= 5 { (h, w) } else { (w, h) }, "방향 {o}");
            for y in 0..m.h {
                for x in 0..m.w {
                    let (sx, sy) = match o {
                        2 => (w - 1 - x, y),
                        3 => (w - 1 - x, h - 1 - y),
                        4 => (x, h - 1 - y),
                        5 => (y, x),
                        6 => (y, h - 1 - x),
                        7 => (w - 1 - y, h - 1 - x),
                        _ => (w - 1 - y, x),
                    };
                    assert_eq!(px(&m, x, y), px(&base, sx, sy), "방향 {o} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn decode_photo_rejects_jpeg_without_end_even_though_opencv_would_fill_it() {
        let full = corner_jpeg(None);
        assert!(decode_photo(&full).is_some());
        let cut = &full[..full.len() * 2 / 3];
        assert_eq!(photo_turn(cut), None);
        assert!(decode_photo(cut).is_none());
    }

    #[test]
    fn photo_turn_refuses_short_icc_and_adobe_segments_like_pil() {
        let sof = seg(0xC0, &[8, 0, 1, 0, 1, 1, 1, 0x11, 0]);
        let whole = |app: Vec<u8>| [jpeg_without_eoi(&[app, sof.clone()]), EOI.to_vec()].concat();
        for (body, want) in [(&b"ICC_PROFILE\0"[..], None), (&b"ICC_PROFILE\0\x01"[..], None), (&b"ICC_PROFILE\0\x01\x01"[..], Some(1))] {
            assert_eq!(photo_turn(&whole(seg(0xE2, body))), want, "APP2 {} 바이트", body.len());
        }
        for (body, want) in [(&b"Adobe"[..], None), (&b"Adobe\0"[..], None), (&b"Adobe\0\x64"[..], Some(1))] {
            assert_eq!(photo_turn(&whole(seg(0xEE, body))), want, "APP14 {} 바이트", body.len());
        }
        assert_eq!(photo_turn(&whole(seg(0xE2, b"MPF\0xx"))), Some(1));
        assert_eq!(photo_turn(&whole(seg(0xEE, b"Ado"))), Some(1));
    }

    #[test]
    fn icc_refused_reads_the_first_piece_in_byte_order() {
        let (short, s13, one, two): (&[u8], &[u8], &[u8], &[u8]) = (b"ICC_PROFILE\0", b"ICC_PROFILE\0\x01", b"ICC_PROFILE\0\x01\x02data", b"ICC_PROFILE\0\x02\x02data");
        assert!(!icc_refused(&[]), "조각이 없으면 읽지 않는다");
        assert!(icc_refused(&[short]) && icc_refused(&[s13]));
        assert!(!icc_refused(&[one]) && !icc_refused(&[one, two]) && !icc_refused(&[two, one]));
        assert!(icc_refused(&[one, two, short]) && icc_refused(&[one, s13]));
        assert!(!icc_refused(&[one, b"ICC_PROFILE\0\x02"]), "번호 2 인 13 바이트 조각은 번호 1 인 긴 조각 뒤에 선다");
        assert!(is_sof(0xC0) && is_sof(0xC2) && is_sof(0xCF) && is_sof(0xDE));
        assert!(!is_sof(0xC4) && !is_sof(0xC8) && !is_sof(0xCC) && !is_sof(0xDA) && !is_sof(0xE0));
    }

    #[test]
    fn watchdog_requests_once_while_the_reopen_is_stuck() {
        let d = revive_dir("stuck");
        let f = d.join("revive");
        let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        let plan = parse_source("basler:30@1600x1216", PathKind::Other).unwrap();
        let mut opens = 0;
        let mut during = vec![];
        run_capture(
            &sh,
            &plan,
            &Params::default(),
            |_, _| {
                opens += 1;
                match opens {
                    1 => Some(fake(3, 0.0)),
                    2 => {
                        for _ in 0..20 {
                            *lock(&sh.slept) += Duration::from_secs(1);
                            sh.revive_tick();
                            during.push((sh.now().duration_since(sh.t0).as_secs(), f.exists(), lock(&sh.state).status.clone()));
                        }
                        None
                    }
                    3 => Some(fake(2, 0.0)),
                    _ => {
                        sh.stop();
                        None
                    }
                }
            },
            || None,
        );
        let broken = "카메라 화면이 끊겼습니다. 다시 연결합니다";
        for (t, exists, status) in &during {
            if *t < 10 {
                assert!(!exists && status == broken, "t={t}: 10초 전에는 요청하지 않고 늘 하던 글 ({status})");
            } else {
                assert!(*exists && status == REVIVING_TEXT, "t={t}: 끊긴 지 10초에 요청하고 열기가 멈춘 동안에도 살리기 글 ({status})");
            }
        }
        assert_eq!(during.len(), 20);
        let noted = lock(&sh.noted).clone();
        assert_eq!(
            noted[1..],
            [
                "[카메라 살리기] 1번째 요청 (멈춘 지 10초): 카메라가 멈춤 (끊김 1번, 다시 열기 실패 0번)".to_string(),
                "[카메라 살리기] 다시 받음 (요청 뒤 13초)".to_string(),
            ],
            "요청은 꼭 한 번 (열기 실패가 돌아온 t=21 은 기다림)"
        );
        assert!(std::fs::read_to_string(&f).unwrap().ends_with(" 카메라가 멈춤 (끊김 1번, 다시 열기 실패 0번)\n"));
        let s = shown(&sh);
        assert_eq!(s.iter().filter(|t| *t == REVIVING_TEXT).count(), 2, "{s:?}");
        let back = s.iter().rposition(|t| t == "카메라 basler:30@1600x1216 연결됨 (4x3)").unwrap();
        assert!(!s[back..].iter().any(|t| t == REVIVING_TEXT), "다시 받은 뒤의 새 끊김은 늘 하던 글: {s:?}");
        assert_eq!(
            *lock(&sh.said),
            [
                "카메라 상태: 카메라 basler:30@1600x1216 연결됨 (4x3)",
                "카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다",
                "카메라 상태: 카메라를 열 수 없습니다: basler:30@1600x1216 (2초 뒤 다시 시도)",
                "카메라 상태: 카메라 basler:30@1600x1216 연결됨 (4x3)",
                "카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다",
                "카메라 상태: 카메라를 열 수 없습니다: basler:30@1600x1216 (2초 뒤 다시 시도)",
            ]
        );
        *lock(&sh.slept) += Duration::from_secs(5);
        sh.revive_tick();
        assert_eq!(lock(&sh.noted).len(), noted.len());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn watch_thread_requests_alone_and_stops_at_once() {
        let d = revive_dir("watch");
        let f = d.join("revive");
        let sh = Arc::new(Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() });
        let rv = Reviver::new(&sh, &parse_source("basler", PathKind::Other).unwrap().source);
        *lock(&sh.rv) = Some(rv);
        sh.revive_bad(Event::Broken);
        *lock(&sh.slept) = Duration::from_secs(12);
        let s2 = Arc::clone(&sh);
        let t = std::thread::spawn(move || run_watch(&s2, Duration::from_millis(5)));
        let start = Instant::now();
        while !f.exists() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        let stopping = Instant::now();
        sh.stop();
        t.join().unwrap();
        assert!(stopping.elapsed() < Duration::from_millis(500), "멈추라고 하면 바로 끝난다: {:?}", stopping.elapsed());
        assert!(f.exists(), "지켜보는 스레드가 요청했다");
        let asked: Vec<String> = lock(&sh.noted).iter().filter(|l| l.contains("번째 요청")).cloned().collect();
        assert_eq!(asked, ["[카메라 살리기] 1번째 요청 (멈춘 지 12초): 카메라가 멈춤 (끊김 1번, 다시 열기 실패 0번)"]);
        assert_eq!(lock(&sh.state).status, REVIVING_TEXT);
        assert_eq!(*lock(&sh.said), ["카메라 상태: 카메라 화면이 끊겼습니다. 다시 연결합니다"], "journal 의 상태 줄은 카메라 스레드의 것뿐");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn watchdog_leaves_a_good_camera_and_other_sources_alone() {
        let d = revive_dir("calm");
        let f = d.join("revive");
        let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        *lock(&sh.rv) = Some(Reviver::new(&sh, &Source::Basler(30, None)));
        sh.apply(Event::Frame { img: Arc::new(img(4, 3, 1)) });
        sh.revive_good();
        *lock(&sh.slept) = Duration::from_secs(100);
        sh.revive_tick();
        assert!(!f.exists());
        sh.show_down(REVIVING_TEXT);
        assert_ne!(lock(&sh.state).status, REVIVING_TEXT);
        sh.revive_bad(Event::Broken);
        *lock(&sh.slept) = Duration::from_secs(120);
        sh.apply(Event::Frame { img: Arc::new(img(4, 3, 1)) });
        sh.revive_tick();
        assert!(!f.exists(), "화면이 온 뒤에는 요청하지 않는다");
        sh.revive_good();
        let other = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        *lock(&other.rv) = Some(Reviver::new(&other, &Source::Device(0)));
        other.revive_bad(Event::Broken);
        *lock(&other.slept) = Duration::from_secs(100);
        other.revive_tick();
        assert!(!f.exists() && lock(&other.noted).is_empty());
        assert_eq!(lock(&other.state).status, "카메라 화면이 끊겼습니다. 다시 연결합니다");
        let none = Shared::new();
        none.revive_tick();
        none.revive_bad(Event::Broken);
        assert!(!lock(&none.state).ok);
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn lost_basler(tag: &str) -> (Shared, PathBuf, PathBuf) {
        let d = revive_dir(tag);
        let f = d.join("revive");
        let sh = Shared { instant: true, revive_file: Some(f.clone()), usb_root: fake_usb(&d, true), ..Shared::new() };
        let rv = Reviver::new(&sh, &Source::Basler(30, None));
        *lock(&sh.rv) = Some(rv);
        sh.apply(Event::Frame { img: Arc::new(img(4, 3, 1)) });
        sh.revive_good();
        assert_eq!(sh.loss(), None, "화면이 있으면 끊김이 없다");
        sh.revive_bad(Event::Broken);
        (sh, d, f)
    }

    fn tick_at(sh: &Shared, t: u64) -> Loss {
        *lock(&sh.slept) = Duration::from_secs(t);
        sh.revive_tick();
        sh.loss().expect("끊긴 동안에는 늘 있다")
    }

    #[test]
    fn loss_step_follows_the_revive() {
        let (sh, d, f) = lost_basler("loss_usual");
        let mut seen = vec![sh.loss().unwrap()];
        for t in 1..=20 {
            match t {
                12 => drop(fake_usb(&d, false)),
                18 => drop(fake_usb(&d, true)),
                _ => {}
            }
            seen.push(tick_at(&sh, t));
            assert_eq!(f.exists(), t >= 10, "t={t}: 요청은 전과 같이 10초에");
        }
        for (t, l) in seen.iter().enumerate() {
            let want = match t {
                0..=9 => LossStep::Check,
                10..=17 => LossStep::Restart,
                _ => LossStep::Picture,
            };
            assert_eq!(l.step, want, "t={t}");
            assert_eq!((l.down_ms, l.requests, l.start, l.revive, l.k), (t as u64 * 1000, u32::from(t >= 10), false, true, 1), "t={t}");
        }
        *lock(&sh.slept) = Duration::from_secs(21);
        sh.apply(Event::Frame { img: Arc::new(img(4, 3, 1)) });
        assert_eq!(sh.loss(), None);
        sh.revive_good();
        assert_eq!(sh.loss(), None);
        *lock(&sh.slept) = Duration::from_secs(30);
        sh.revive_bad(Event::Broken);
        let l = sh.loss().unwrap();
        assert_eq!((l.step, l.down_ms, l.requests, l.k), (LossStep::Check, 0, 0, 2));
        assert_eq!(tick_at(&sh, 69).step, LossStep::Check);
        let l = tick_at(&sh, 70);
        assert_eq!((l.step, l.down_ms, l.requests), (LossStep::Restart, 40_000, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn loss_step_second_request_goes_back_to_restart() {
        let (sh, d, _) = lost_basler("loss_second");
        for t in 1..=69 {
            match t {
                12 => drop(fake_usb(&d, false)),
                18 => drop(fake_usb(&d, true)),
                _ => {}
            }
            let l = tick_at(&sh, t);
            if t >= 18 {
                assert_eq!((l.step, l.requests), (LossStep::Picture, 1), "t={t}: 카메라는 보이는데 화면이 오지 않는다");
            }
        }
        let l = tick_at(&sh, 70);
        assert_eq!((l.step, l.requests), (LossStep::Restart, 2), "요청 사이 60초가 지나 두 번째 요청");
        fake_usb(&d, false);
        assert_eq!(tick_at(&sh, 71).step, LossStep::Restart);
        fake_usb(&d, true);
        assert_eq!(tick_at(&sh, 80).step, LossStep::Picture);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn loss_step_cable_put_back_is_picture() {
        let (sh, d, _) = lost_basler("loss_cable");
        assert_eq!(tick_at(&sh, 1).step, LossStep::Check);
        fake_usb(&d, false);
        assert_eq!(tick_at(&sh, 2).step, LossStep::Absent);
        assert_eq!(tick_at(&sh, 30).step, LossStep::Absent);
        fake_usb(&d, true);
        let l = tick_at(&sh, 31);
        assert_eq!((l.step, l.requests), (LossStep::Picture, 0), "요청 없이 손으로 다시 꽂았다");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn loss_step_gave_up_and_absent() {
        let (sh, d, _) = lost_basler("loss_gave_up");
        let before = sh.t0;
        *lock(&sh.slept) = Duration::from_secs(100);
        sh.apply(Event::Frame { img: Arc::new(img(4, 3, 1)) });
        sh.revive_good();
        if let Some(r) = lock(&sh.rv).as_mut() {
            r.hist.recent = vec![before; REVIVE_MAX_PER_HOUR];
            r.hist.last_request = Some(before);
        }
        sh.revive_bad(Event::Broken);
        assert_eq!(tick_at(&sh, 109).step, LossStep::Check);
        let l = tick_at(&sh, 110);
        assert_eq!((l.step, l.requests, l.revive), (LossStep::Replug, 0, true), "이번 끊김에는 요청한 적이 없다");
        fake_usb(&d, false);
        assert_eq!(tick_at(&sh, 111).step, LossStep::Absent);
        fake_usb(&d, true);
        assert_eq!(tick_at(&sh, 115).step, LossStep::Picture);
        let (sh, d2, _) = lost_basler("loss_never_back");
        tick_at(&sh, 10);
        fake_usb(&d2, false);
        assert_eq!(tick_at(&sh, 49).step, LossStep::Restart);
        assert_eq!(tick_at(&sh, 50).step, LossStep::Absent);
        std::fs::remove_dir_all(&d).unwrap();
        std::fs::remove_dir_all(&d2).unwrap();
    }

    #[test]
    fn loss_is_none_when_ok_or_folder_or_file() {
        let t = Instant::now();
        let good = State::default().put(Arc::new(img(4, 3, 1)), t);
        assert_eq!(loss_of(&good, false, None, t, t + Duration::from_secs(9)), None);
        assert_eq!(loss_of(&good, true, None, t, t + Duration::from_secs(9)), None, "화면이 있는 동안에는");
        assert!(loss_of(&good.lost(String::new()), false, None, t, t).is_some());
        let watch = |raw: &str, kind| watch_loss(&parse_source(raw, kind));
        assert!(!watch("/x/photos", PathKind::Dir) && !watch("", PathKind::Dir));
        assert!(!watch("/x/a.mp4", PathKind::File));
        for raw in ["auto", "0", "rtsp://x/y", "basler", "basler:req", "aravis", "basler:999"] {
            assert!(watch(raw, PathKind::Other), "{raw}");
        }
        let of = |on: bool| {
            let sh = Shared { watch_loss: on, ..Shared::new() };
            sh.revive_bad(Event::Broken);
            sh.loss().map(|l| l.step)
        };
        assert_eq!((of(true), of(false)), (Some(LossStep::Check), None));
        let d = revive_dir("loss_folder");
        let wait = |cam: &Camera| {
            let t = Instant::now();
            while cam.status() == CONNECTING && t.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let folder = Camera::start_with(d.to_str().unwrap(), fast());
        wait(&folder);
        assert!(!folder.ok() && folder.status().contains("비어 있습니다"), "{}", folder.status());
        assert_eq!(folder.loss(), None);
        let bad = Camera::start_with("basler:999", fast());
        wait(&bad);
        assert_eq!(bad.loss().map(|l| (l.step, l.start, l.revive)), Some((LossStep::Stopped, true, false)));
        drop((folder, bad));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn loss_at_start_counts_from_born() {
        let born = Instant::now();
        let at = |ms: u64| born + Duration::from_millis(ms);
        let l = loss_of(&State::default(), false, None, born, at(4000)).unwrap();
        assert_eq!(l, Loss { step: LossStep::Check, down_ms: 4000, dark_ms: 4000, requests: 0, start: true, revive: false, k: 0 });
        let had = State::default().put(Arc::new(img(4, 3, 1)), at(10_000)).lost(String::new());
        let l = loss_of(&had, false, None, born, at(13_000)).unwrap();
        assert_eq!((l.start, l.dark_ms, l.k), (false, 3000, 1));
    }

    #[test]
    fn loss_with_revive_off_is_check() {
        for (source, file) in [(Source::Device(0), true), (Source::Basler(30, None), false)] {
            let d = revive_dir("loss_off");
            let sh = Shared { instant: true, revive_file: file.then(|| d.join("revive")), usb_root: fake_usb(&d, false), ..Shared::new() };
            let rv = Reviver::new(&sh, &source);
            *lock(&sh.rv) = Some(rv);
            sh.revive_bad(Event::Broken);
            let l = tick_at(&sh, 100);
            assert_eq!((l.step, l.revive, l.requests), (LossStep::Check, false, 0), "{source:?}");
            assert_eq!(l.down_ms, l.dark_ms);
            assert!(l.down_ms >= 99_000, "0 이 아니라 지난 시간: {}", l.down_ms);
            std::fs::remove_dir_all(&d).unwrap();
        }
        let h = ReviveHist::default().bad(Instant::now(), false);
        assert_eq!((loss_step(false, ReviveStep::GiveUp, &h), loss_step(true, ReviveStep::GiveUp, &h)), (LossStep::Check, LossStep::Replug));
    }

    #[test]
    fn loss_with_nothing_failed_yet_counts_dark_time() {
        let born = Instant::now();
        let at = |s: u64| born + Duration::from_secs(s);
        let empty = ReviveHist::default();
        let now = |h, t| loss_of(&State::default(), false, Some(ReviveNow { hist: h, last: ReviveStep::Retry, on: true, can_cut: true }), born, at(t)).unwrap();
        let l = now(&empty, 30);
        assert_eq!((l.step, l.down_ms, l.dark_ms, l.start, l.revive), (LossStep::Check, 30_000, 30_000, true, true));
        let failed = empty.clone().bad(at(80), true);
        let l = now(&failed, 84);
        assert_eq!((l.down_ms, l.dark_ms), (4000, 84_000));
    }

    #[test]
    fn loss_after_a_crash_is_stopped() {
        let (sh, d, _) = lost_basler("loss_crash");
        assert_eq!(tick_at(&sh, 12).step, LossStep::Restart);
        sh.apply(Event::Crashed { why: "x".into() });
        let l = sh.loss().unwrap();
        assert_eq!((l.step, l.revive, l.requests, l.k), (LossStep::Stopped, false, 0, 1), "살리기의 옛 일을 보지 않는다");
        std::fs::remove_dir_all(&d).unwrap();
        let sh = Shared::new();
        run(&sh, Err("알 수 없는 소스".into()), &fast());
        assert_eq!(sh.loss().map(|l| l.step), Some(LossStep::Stopped));
    }

    #[test]
    fn loss_without_the_request_folder_says_revive_false() {
        let (sh, d, f) = lost_basler("loss_nofolder");
        std::fs::remove_dir_all(&d).unwrap();
        std::fs::create_dir_all(&d).unwrap();
        fake_usb(&d, true);
        let gone = d.join("없음");
        lock(&sh.rv).as_mut().unwrap().file = Some(gone.join("revive"));
        assert!(tick_at(&sh, 9).revive, "아직 써 보지 않았다");
        let l = tick_at(&sh, 10);
        assert_eq!((l.step, l.revive, l.requests), (LossStep::Check, false, 0), "요청하지 못했다");
        assert!(!tick_at(&sh, 15).revive);
        assert_eq!(lock(&sh.noted).iter().filter(|t| t.contains("쓸 수 없어")).count(), 1, "journal 은 전과 같이 한 번");
        std::fs::create_dir_all(&gone).unwrap();
        let l = tick_at(&sh, 16);
        assert_eq!((l.step, l.revive, l.requests), (LossStep::Restart, true, 1));
        assert!(!f.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn loss_step_names_read_back() {
        for s in LossStep::ALL {
            assert_eq!(LossStep::parse(s.as_str()), Some(s));
        }
        assert_eq!((LossStep::parse(""), LossStep::parse("Check")), (None, None));
    }

    fn stripes(w: usize, h: usize, band: usize, blur: usize) -> Image {
        let v = |x: usize| if (x / band) % 2 == 0 { 0.0 } else { 255.0 };
        let mut bgr = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let lo = x.saturating_sub(blur);
                let hi = (x + blur).min(w - 1);
                let g = ((lo..=hi).map(v).sum::<f64>() / (hi - lo + 1) as f64) as u8;
                bgr[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[g, g, g]);
            }
        }
        Image { w, h, bgr }
    }

    #[test]
    fn gray_uses_bt601_weights() {
        assert_eq!(gray_of(0, 0, 0), 0);
        assert_eq!(gray_of(255, 255, 255), 255);
        assert_eq!(gray_of(77, 77, 77), 77);
        assert_eq!(gray_of(10, 20, 30), 22, "(29*10 + 150*20 + 77*30 + 128) / 256");
        assert_eq!(gray_of(255, 0, 0), 29, "파랑은 어둡다");
        assert_eq!(gray_of(0, 255, 0), 149, "초록이 가장 밝다 ((150 * 255 + 128) / 256 = 149.9 의 내림)");
    }

    #[test]
    fn brightness_is_the_mean_gray() {
        assert_eq!(brightness(&img(8, 6, 100)), Some(100.0));
        let mut half = img(64, 64, 0);
        half.bgr[64 * 32 * 3..].fill(255);
        assert_eq!(brightness(&half), Some(127.5), "위 반 검정, 아래 반 흰색");
        assert_eq!(brightness(&img(1600, 1216, 77)), Some(77.0));
        assert_eq!(brightness(&Image { w: 0, h: 0, bgr: vec![] }), None);
        assert_eq!(brightness(&Image { w: 4, h: 4, bgr: vec![0; 10] }), None, "바이트가 모자라면 측정하지 않는다");
    }

    #[test]
    fn focus_score_is_higher_for_sharper_pictures() {
        assert_eq!(focus_score(&img(64, 48, 120)), Some(0.0), "고른 그림은 0");
        let sharp = focus_score(&stripes(64, 48, 4, 0)).unwrap();
        let soft = focus_score(&stripes(64, 48, 4, 1)).unwrap();
        let softer = focus_score(&stripes(64, 48, 4, 2)).unwrap();
        assert!(sharp > soft && soft > softer && softer > 0.0, "{sharp} {soft} {softer}");
        let mut edge = stripes(64, 48, 4, 0);
        for y in 0..48 {
            for x in 12..52 {
                edge.bgr[(y * 64 + x) * 3..(y * 64 + x) * 3 + 3].fill(90);
            }
        }
        assert_eq!(focus_score(&edge), Some(0.0));
        let big_sharp = focus_score(&stripes(1600, 1216, 12, 0)).unwrap();
        let big_soft = focus_score(&stripes(1600, 1216, 12, 6)).unwrap();
        assert!(big_sharp > big_soft && big_soft > 0.0, "{big_sharp} {big_soft}");
        assert_eq!(focus_score(&img(4, 4, 9)), None, "가운데 조각이 3x3 보다 작다");
        assert_eq!(focus_score(&Image { w: 64, h: 48, bgr: vec![0; 100] }), None);
        assert_eq!(focus_score(&Image { w: 0, h: 10, bgr: vec![] }), None);
    }

    #[test]
    fn focus_split_keeps_score_bits() {
        fn before(img: &Image) -> Option<f64> {
            if !whole(img) {
                return None;
            }
            let (cw, ch) = (img.w / 2, img.h / 2);
            let (x0, y0) = ((img.w - cw) / 2, (img.h - ch) / 2);
            let s = cw.div_ceil(FOCUS_MAX_W).max(1);
            let (dw, dh) = (cw / s, ch / s);
            if dw < 3 || dh < 3 {
                return None;
            }
            let mut small = vec![0f64; dw * dh];
            let area = (s * s) as f64;
            for j in 0..dh {
                for i in 0..dw {
                    let mut sum = 0u32;
                    for y in y0 + j * s..y0 + (j + 1) * s {
                        let at = (y * img.w + x0 + i * s) * 3;
                        for px in img.bgr[at..at + s * 3].chunks_exact(3) {
                            sum += gray_of(px[0], px[1], px[2]);
                        }
                    }
                    small[j * dw + i] = f64::from(sum) / area;
                }
            }
            let (mut sum, mut sq, mut n) = (0f64, 0f64, 0f64);
            for j in 1..dh - 1 {
                for i in 1..dw - 1 {
                    let c = j * dw + i;
                    let l = small[c - dw] + small[c + dw] + small[c - 1] + small[c + 1] - 4.0 * small[c];
                    sum += l;
                    sq += l * l;
                    n += 1.0;
                }
            }
            let mean = sum / n;
            Some((sq / n - mean * mean).max(0.0))
        }
        let mut seed = 7u32;
        let mut noisy = |w: usize, h: usize| {
            let bgr = (0..w * h * 3)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (seed >> 24) as u8
                })
                .collect();
            Image { w, h, bgr }
        };
        let mut pictures = vec![img(64, 48, 120), stripes(64, 48, 4, 1), stripes(1600, 1216, 12, 6), img(4, 4, 9), Image { w: 64, h: 48, bgr: vec![0; 100] }];
        for (w, h) in [(1024, 768), (1600, 1216), (641, 479), (1283, 7), (7, 6)] {
            pictures.push(noisy(w, h));
        }
        let mut some = 0;
        for p in &pictures {
            let (a, b) = (focus_score(p), before(p));
            assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits), "{}x{}: {a:?} {b:?}", p.w, p.h);
            some += usize::from(a.is_some_and(|v| v > 0.0));
        }
        assert_eq!(some, 5, "점수가 0 이 아닌 그림: 줄무늬 둘과 잡음 셋");
        assert_eq!(lap_var(&FocusPlane { w: 2, h: 9, v: vec![1.0; 18] }), 0.0);
        assert_eq!(lap_var(&FocusPlane { w: 5, h: 5, v: vec![1.0; 3] }), 0.0);
    }

    #[test]
    fn fps_counts_frames_of_the_last_two_seconds() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let ten: VecDeque<Instant> = (0..=50).map(|k| at(k * 100)).collect();
        assert_eq!(fps_of(&ten, at(5000)), 10.0);
        assert_eq!(fps_of(&ten, at(6500)), 3.0, "멈추면 바로 줄어든다 (지난 2초에 6장)");
        assert_eq!(fps_of(&ten, at(8000)), 0.0);
        let one: VecDeque<Instant> = (0..=3).map(|k| at(k * 1000)).collect();
        assert_eq!(fps_of(&one, at(3000)), 1.0, "창 끝에 걸친 한 장 때문에 흔들리지 않는다");
        assert_eq!(fps_of(&one, at(3500)), 1.0);
        assert_eq!(fps_of(&VecDeque::new(), at(0)), 0.0);
        assert_eq!(fps_of(&[at(0)].into_iter().collect(), at(100)), 0.5, "한 장뿐");
        let mut times = VecDeque::new();
        for k in 0..=50 {
            push_time(&mut times, at(k * 100));
        }
        assert_eq!(times.len(), 21);
        assert_eq!(fps_of(&times, at(5000)), 10.0);
        let mut fast = VecDeque::new();
        for k in 0..2000 {
            push_time(&mut fast, at(0) + Duration::from_micros(k * 100));
        }
        assert_eq!(fast.len(), FPS_KEEP);
    }

    #[test]
    fn due_and_stats_from() {
        let t0 = Instant::now();
        assert!(due(None, t0, STATS_EVERY));
        assert!(!due(Some(t0), t0 + Duration::from_millis(999), STATS_EVERY));
        assert!(due(Some(t0), t0 + STATS_EVERY, STATS_EVERY));
        assert_eq!(stats_from(7, 8250.0, 3.5, 41.25), CamStats { exposure_ms: Some(8.25), gain_db: Some(3.5), temp_c: Some(41.25) }, "노출은 µs → ms");
        assert_eq!(stats_from(0, 8250.0, 3.5, 41.25), CamStats::default(), "읽지 못한 것은 비트가 없다");
        assert_eq!(stats_from(5, f64::NAN, 3.5, 40.0), CamStats { exposure_ms: None, gain_db: None, temp_c: Some(40.0) });
        assert_eq!(STATS_EVERY, Duration::from_secs(1));
        assert_eq!(WATCH_EVERY * WATCH_REVIVE_TICKS as u32, Duration::from_secs(1), "살리기 판단은 1초마다");
    }

    struct StatFake {
        left: usize,
        asked: Arc<Mutex<u32>>,
    }

    impl Frames for StatFake {
        fn fps(&self) -> f64 {
            0.0
        }
        fn read(&mut self) -> Option<Image> {
            (self.left > 0).then(|| {
                self.left -= 1;
                img(4, 3, 50)
            })
        }
        fn stats(&mut self) -> Option<CamStats> {
            *lock(&self.asked) += 1;
            Some(CamStats { exposure_ms: Some(8.0), gain_db: Some(1.5), temp_c: Some(40.5) })
        }
    }

    #[test]
    fn capture_loop_counts_frames_and_reads_stats_once_a_second() {
        for (raw, basler) in [("basler:30@1600x1216", true), ("basler:req", true), ("007", false)] {
            let sh = Shared { instant: true, ..Shared::new() };
            let asked = Arc::new(Mutex::new(0));
            let plan = parse_source(raw, PathKind::Other).unwrap();
            let mut opens = 0;
            run_capture(
                &sh,
                &plan,
                &Params::default(),
                |_, _| {
                    opens += 1;
                    if opens > 1 {
                        sh.stop();
                        return None;
                    }
                    let n = if plan.request() { 1 } else { 3 };
                    Some(StatFake { left: n, asked: Arc::clone(&asked) })
                },
                || None,
            );
            let info = sh.info();
            assert_eq!(info.basler, basler, "{raw}");
            if basler {
                assert_eq!(info.stats, CamStats { exposure_ms: Some(8.0), gain_db: Some(1.5), temp_c: Some(40.5) }, "{raw}");
            } else {
                assert_eq!(info.stats, CamStats::default(), "Basler 가 아니면 노출, 게인, 온도 칸이 없다");
            }
            assert_eq!(*lock(&asked), 1, "{raw}: 가짜 시계가 가지 않았으니 1초에 한 번 = 한 번만 읽는다");
            assert!(info.fps.is_some(), "{raw}: 카메라는 초당 장수를 센다");
            assert_eq!(lock(&sh.look).times.len(), if plan.request() { 1 } else { 3 });
        }
        assert_eq!(Shared::new().info().fps, None);
    }

    #[test]
    fn watch_thread_measures_the_latest_picture_once() {
        let sh = Arc::new(Shared::new());
        sh.apply(Event::Frame { img: Arc::new(stripes(64, 48, 4, 0)) });
        let s2 = Arc::clone(&sh);
        let t = std::thread::spawn(move || run_watch(&s2, Duration::from_millis(5)));
        let start = Instant::now();
        while lock(&sh.look).measured_k.is_none() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let stopping = Instant::now();
        sh.stop();
        t.join().unwrap();
        assert!(stopping.elapsed() < Duration::from_millis(500));
        let info = sh.info();
        assert_eq!(info.focus, focus_score(&stripes(64, 48, 4, 0)));
        assert_eq!(info.brightness, Some(127.5));
        assert_eq!(lock(&sh.look).measured_k, Some(1));
        assert_eq!(sh.state.lock().unwrap().frame.as_ref().unwrap().bgr, stripes(64, 48, 4, 0).bgr);
    }

    #[test]
    fn watch_thread_wakes_on_stop_even_with_a_long_rest() {
        let sh = Arc::new(Shared::new());
        let s2 = Arc::clone(&sh);
        let t = std::thread::spawn(move || run_watch(&s2, Duration::from_secs(60)));
        std::thread::sleep(Duration::from_millis(30));
        let stopping = Instant::now();
        sh.stop();
        t.join().unwrap();
        assert!(stopping.elapsed() < Duration::from_secs(5), "{:?}", stopping.elapsed());
    }

    #[test]
    fn camera_drop_stops_the_watch_thread_quickly() {
        let d = revive_dir("drop");
        std::fs::write(d.join("a.jpg"), b"not a photo").unwrap();
        let cam = Camera::start_with(d.to_str().unwrap(), Params { folder_interval: Duration::from_millis(10), ..Params::default() });
        std::thread::sleep(Duration::from_millis(50));
        let info = cam.info();
        assert_eq!(info.fps, None, "사진 폴더는 초당 장수가 없다");
        assert!(!info.basler);
        let t = Instant::now();
        drop(cam);
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        std::fs::remove_dir_all(&d).unwrap();
    }

    struct TuneFake {
        left: usize,
        gamma: f64,
        writes: Arc<Mutex<Vec<String>>>,
        ask: Option<(usize, Arc<Tuner>)>,
    }

    impl Knobs for TuneFake {
        fn knob_read(&mut self, name: &str) -> Option<Reading> {
            (name == "Gamma").then(|| Reading { key: name.into(), kind: Some(tuning::Kind::Float), readable: true, writable: true, value: Some(self.gamma), min: 0.0, max: 3.99998, ..Reading::default() })
        }
        fn knob_write(&mut self, name: &str, v: &FVal) -> Result<(), String> {
            lock(&self.writes).push(format!("{name}={v:?}"));
            match (name, v) {
                ("Gamma", FVal::Num(x)) => {
                    self.gamma = *x;
                    Ok(())
                }
                _ => Err("없는 기능".into()),
            }
        }
    }

    impl Frames for TuneFake {
        fn fps(&self) -> f64 {
            0.0
        }
        fn read(&mut self) -> Option<Image> {
            if let Some((at, t)) = &self.ask
                && self.left == *at
            {
                t.size(1280, 960).unwrap();
            }
            (self.left > 0).then(|| {
                self.left -= 1;
                img(4, 3, 1)
            })
        }
        fn knobs(&mut self) -> Option<&mut dyn Knobs> {
            Some(self as &mut dyn Knobs)
        }
    }

    fn gamma_tuning() -> Tuning {
        let mut t = Tuning { name: "시험".into(), values: vec![] };
        t.set("Gamma", FVal::Num(5.0));
        t
    }

    #[test]
    fn tuning_is_applied_on_every_open_and_a_size_reopen_is_not_a_break() {
        let tuner = Arc::new(Tuner::new(gamma_tuning()));
        let sh = Shared { instant: true, tuner: tuner.clone(), ..Shared::new() };
        let plan = parse_source("basler:30@1600x1216", PathKind::Other).unwrap();
        let writes = Arc::new(Mutex::new(vec![]));
        let mut overs = vec![];
        run_capture(
            &sh,
            &plan,
            &fast(),
            |_, _| {
                overs.push(sh.tuner.open_over());
                match overs.len() {
                    1 => Some(TuneFake { left: 5, gamma: 1.0, writes: writes.clone(), ask: Some((4, tuner.clone())) }),
                    2 => Some(TuneFake { left: 1, gamma: 1.0, writes: writes.clone(), ask: None }),
                    _ => {
                        sh.stop();
                        None
                    }
                }
            },
            || panic!("찾지 않는다"),
        );
        assert_eq!(overs[0], OpenOver::default());
        assert_eq!(overs[1].size, Some((1280, 960)), "바뀐 크기로 다시 열었다");
        assert_eq!(lock(&writes).iter().filter(|w| *w == "Gamma=Num(3.99998)").count(), 2, "{:?}", lock(&writes));
        let broken = statuses(&sh).iter().filter(|s| s.0.contains("끊겼습니다")).count();
        assert_eq!(broken, 1, "{:?}", statuses(&sh));
        let noted = lock(&sh.noted).clone();
        assert!(noted.iter().any(|l| l.contains("다시 엽니다 (끊김으로 세지 않습니다)")), "{noted:?}");
        assert!(noted.iter().any(|l| l.contains("열 때 튜닝 '시험' 을 걸었습니다")), "{noted:?}");
        let sleeps_before_second_open = lock(&sh.trace).iter().take_while(|l| !matches!(l, Log::State(s) if s.status.contains("끊겼습니다"))).filter(|l| matches!(l, Log::Sleep(_))).count();
        assert_eq!(sleeps_before_second_open, 0, "다시 열기 앞에서 쉬지 않았다");
    }

    #[test]
    fn a_refused_size_goes_back_without_counting_a_break() {
        let tuner = Arc::new(Tuner::new(Tuning::default()));
        let sh = Shared { instant: true, tuner: tuner.clone(), ..Shared::new() };
        let plan = parse_source("basler", PathKind::Other).unwrap();
        let writes = Arc::new(Mutex::new(vec![]));
        let mut overs = vec![];
        run_capture(
            &sh,
            &plan,
            &fast(),
            |_, _| {
                overs.push(sh.tuner.open_over());
                match overs.len() {
                    1 => Some(TuneFake { left: 3, gamma: 1.0, writes: writes.clone(), ask: Some((2, tuner.clone())) }),
                    2 => None,
                    _ => {
                        sh.stop();
                        None
                    }
                }
            },
            || panic!("찾지 않는다"),
        );
        assert_eq!(overs.len(), 3);
        assert_eq!(overs[1].size, Some((1280, 960)));
        assert_eq!(overs[2], OpenOver::default(), "앞 값으로 돌아가 바로 다시 열었다");
        let failed = statuses(&sh).iter().filter(|s| s.0.contains("열 수 없습니다")).count();
        assert_eq!(failed, 1, "새 크기의 실패는 세지 않고 그 뒤의 실패만 센다: {:?}", statuses(&sh));
        assert!(lock(&sh.noted).iter().any(|l| l.contains("앞 값으로 돌아갑니다")));
        assert!(tuner.live().get("Width").is_none());
    }

    #[test]
    fn cameras_without_knobs_are_not_tuned() {
        let tuner = Arc::new(Tuner::new(gamma_tuning()));
        let sh = Shared { instant: true, tuner: tuner.clone(), ..Shared::new() };
        let plan = parse_source("007", PathKind::Other).unwrap();
        let mut n = 0;
        run_capture(
            &sh,
            &plan,
            &fast(),
            |_, _| {
                n += 1;
                if n > 1 {
                    sh.stop();
                    return None;
                }
                Some(fake(2, 0.0))
            },
            || panic!("찾지 않는다"),
        );
        assert!(lock(&sh.noted).iter().all(|l| !l.contains("카메라 튜닝")));
        assert!(!tuner.view(Instant::now()).connected);
    }
}
