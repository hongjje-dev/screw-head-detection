//! Basler 카메라 값(노출, 게인, 감마 등)을 화면에서 바꾸는 일.
//! 입력: 화면의 요청. 출력: 카메라에 쓴 값, 읽은 값, 저장 파일의 JSON.
//! 1) 다룰 기능의 표에 이름, 종류, 단위, 범위, 바꿀 수 있는 때를 적어 둔다.
//! 2) 값을 카메라가 알려 준 범위에 맞춘다.
//! 3) 자동 끄기, 한도, 손으로 준 값, 자동 켜기의 순서로 쓴다.
//! 4) Tuner 가 요청을 줄에 모으고, 카메라 스레드가 화면 사이마다 몇 개씩 쓰고 읽는다.
//! 5) 사진 크기와 화소 형식은 카메라를 다시 열어 바꾼다. 실패하면 앞 값으로 돌린다.
//! 밝기 히스토그램과 포화 비율, 자동 튜닝과 탐색의 진행 상태도 여기 있다.

use crate::cv::Image;
use crate::settings::{Json, dumps, parse_json};
use crate::tuning_search::{Progress, RigError};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Int,
    Float,
    Enum,
    Bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Live,
    Open,
    Read,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feature {
    pub key: &'static str,
    pub kind: Kind,
    pub label: &'static str,
    pub when: When,
    pub unit: &'static str,
    pub lim: (f64, f64),
    pub choices: &'static [&'static str],
}

const fn num(key: &'static str, kind: Kind, label: &'static str, when: When, unit: &'static str, lo: f64, hi: f64) -> Feature {
    Feature { key, kind, label, when, unit, lim: (lo, hi), choices: &[] }
}

const fn pick(key: &'static str, label: &'static str, when: When, choices: &'static [&'static str]) -> Feature {
    Feature { key, kind: Kind::Enum, label, when, unit: "", lim: (0.0, 0.0), choices }
}

const fn flag(key: &'static str, label: &'static str) -> Feature {
    Feature { key, kind: Kind::Bool, label, when: When::Live, unit: "", lim: (0.0, 1.0), choices: &[] }
}

pub const AUTO_MODES: &[&str] = &["Off", "Once", "Continuous"];
pub const DISPLAYABLE: &[&str] = &["BayerRG8", "BayerBG8", "BayerGR8", "BayerGB8", "Mono8"];

pub const SENSOR_W: u32 = 2064;
pub const SENSOR_H: u32 = 1552;
pub const SIZE_MIN: u32 = 64;

pub const FEATURES: &[Feature] = &[
    pick("ExposureAuto", "노출 자동", When::Live, AUTO_MODES),
    num("ExposureTime", Kind::Float, "노출 시간", When::Live, "µs", 1.0, 1e8),
    num("AutoExposureTimeLowerLimit", Kind::Float, "자동 노출 아래 한도", When::Live, "µs", 1.0, 1e8),
    num("AutoExposureTimeUpperLimit", Kind::Float, "자동 노출 위 한도", When::Live, "µs", 1.0, 1e8),
    pick("GainAuto", "게인 자동", When::Live, AUTO_MODES),
    num("Gain", Kind::Float, "게인", When::Live, "dB", 0.0, 100.0),
    num("AutoGainLowerLimit", Kind::Float, "자동 게인 아래 한도", When::Live, "dB", 0.0, 100.0),
    num("AutoGainUpperLimit", Kind::Float, "자동 게인 위 한도", When::Live, "dB", 0.0, 100.0),
    num("Gamma", Kind::Float, "감마", When::Live, "", 0.0, 4.0),
    pick("BalanceWhiteAuto", "화이트 밸런스 자동", When::Live, AUTO_MODES),
    num("BalanceRatio[Red]", Kind::Float, "빨강 비율", When::Live, "", 0.0, 64.0),
    num("BalanceRatio[Green]", Kind::Float, "초록 비율", When::Live, "", 0.0, 64.0),
    num("BalanceRatio[Blue]", Kind::Float, "파랑 비율", When::Live, "", 0.0, 64.0),
    num("AutoTargetBrightness", Kind::Float, "자동 목표 밝기", When::Live, "", 0.0, 1.0),
    pick("AutoFunctionProfile", "자동 방식", When::Live, &["MinimizeGain", "MinimizeExposureTime"]),
    num("AutoFunctionROIWidth[ROI1]", Kind::Int, "자동 영역 1 가로", When::Live, "px", 0.0, 4096.0),
    num("AutoFunctionROIHeight[ROI1]", Kind::Int, "자동 영역 1 세로", When::Live, "px", 0.0, 4096.0),
    num("AutoFunctionROIOffsetX[ROI1]", Kind::Int, "자동 영역 1 시작 X", When::Live, "px", 0.0, 4096.0),
    num("AutoFunctionROIOffsetY[ROI1]", Kind::Int, "자동 영역 1 시작 Y", When::Live, "px", 0.0, 4096.0),
    num("AutoFunctionROIWidth[ROI2]", Kind::Int, "자동 영역 2 가로", When::Live, "px", 0.0, 4096.0),
    num("AutoFunctionROIHeight[ROI2]", Kind::Int, "자동 영역 2 세로", When::Live, "px", 0.0, 4096.0),
    num("AutoFunctionROIOffsetX[ROI2]", Kind::Int, "자동 영역 2 시작 X", When::Live, "px", 0.0, 4096.0),
    num("AutoFunctionROIOffsetY[ROI2]", Kind::Int, "자동 영역 2 시작 Y", When::Live, "px", 0.0, 4096.0),
    num("BslBrightness", Kind::Float, "밝기", When::Live, "", -1.0, 1.0),
    num("BslContrast", Kind::Float, "대비", When::Live, "", -1.0, 1.0),
    num("BslHue", Kind::Float, "색조", When::Live, "도", -180.0, 180.0),
    num("BslSaturation", Kind::Float, "채도", When::Live, "", 0.0, 2.0),
    num("BlackLevel", Kind::Float, "블랙 레벨", When::Live, "", 0.0, 4096.0),
    flag("ReverseX", "좌우 뒤집기"),
    flag("ReverseY", "상하 뒤집기"),
    flag("AcquisitionFrameRateEnable", "초당 장수 제한"),
    num("AcquisitionFrameRate", Kind::Float, "초당 장수", When::Live, "장/초", 0.01, 1000.0),
    pick("DeviceLinkThroughputLimitMode", "USB 전송 한도", When::Live, &["On", "Off"]),
    num("DeviceLinkThroughputLimit", Kind::Int, "USB 전송 한도 값", When::Live, "B/s", 0.0, 1e10),
    pick("PixelFormat", "화소 형식", When::Open, DISPLAYABLE),
    num("Width", Kind::Int, "사진 가로", When::Open, "px", SIZE_MIN as f64, SENSOR_W as f64),
    num("Height", Kind::Int, "사진 세로", When::Open, "px", SIZE_MIN as f64, SENSOR_H as f64),
    num("OffsetX", Kind::Int, "사진 시작 X", When::Read, "px", 0.0, SENSOR_W as f64),
    num("OffsetY", Kind::Int, "사진 시작 Y", When::Read, "px", 0.0, SENSOR_H as f64),
];

pub fn feature(key: &str) -> Option<&'static Feature> {
    FEATURES.iter().find(|f| f.key == key)
}

fn order_of(key: &str) -> Option<usize> {
    FEATURES.iter().position(|f| f.key == key)
}

pub fn split_key(key: &str) -> (&str, Option<&str>) {
    match key.strip_suffix(']').and_then(|k| k.split_once('[')) {
        Some((base, sel)) => (base, Some(sel)),
        None => (key, None),
    }
}

pub fn selector_of(base: &str) -> Option<&'static str> {
    match base {
        "BalanceRatio" => Some("BalanceRatioSelector"),
        b if b.starts_with("AutoFunctionROI") => Some("AutoFunctionROISelector"),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FVal {
    Num(f64),
    Text(String),
    Bool(bool),
}

impl FVal {
    pub fn text(s: &str) -> FVal {
        FVal::Text(s.to_string())
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            FVal::Num(v) => Some(*v),
            FVal::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            FVal::Text(_) => None,
        }
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            FVal::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn fits(&self, kind: Kind) -> bool {
        matches!((self, kind), (FVal::Num(v), Kind::Int | Kind::Float) if v.is_finite()) || matches!((self, kind), (FVal::Text(_), Kind::Enum) | (FVal::Bool(_), Kind::Bool))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub key: String,
    pub kind: Option<Kind>,
    pub readable: bool,
    pub writable: bool,
    pub value: Option<f64>,
    pub text: Option<String>,
    pub min: f64,
    pub max: f64,
    pub inc: f64,
    pub entries: Vec<String>,
}

impl Reading {
    pub fn fval(&self) -> Option<FVal> {
        if !self.readable {
            return None;
        }
        match self.kind? {
            Kind::Enum => self.text.clone().filter(|t| !t.is_empty()).map(FVal::Text),
            Kind::Bool => self.value.map(|v| FVal::Bool(v != 0.0)),
            Kind::Int | Kind::Float => self.value.filter(|v| v.is_finite()).map(FVal::Num),
        }
    }
}

pub fn reading_from(key: &str, flags: i32, out: [f64; 4], text: &str) -> Option<Reading> {
    let kind = match flags & 15 {
        1 => Kind::Int,
        2 => Kind::Float,
        3 => Kind::Enum,
        4 => Kind::Bool,
        _ => return None,
    };
    let readable = flags & 16 != 0;
    let writable = flags & 32 != 0;
    let mut r = Reading { key: key.to_string(), kind: Some(kind), readable, writable, ..Reading::default() };
    match kind {
        Kind::Enum => {
            let mut lines = text.split('\n');
            r.text = lines.next().filter(|s| readable && !s.is_empty()).map(str::to_string);
            r.entries = lines.filter(|s| !s.is_empty()).map(str::to_string).collect();
        }
        Kind::Bool => r.value = readable.then_some(out[0]),
        Kind::Int | Kind::Float => {
            if readable {
                r.value = Some(out[0]);
                (r.min, r.max, r.inc) = (out[1], out[2], if out[3].is_finite() && out[3] > 0.0 { out[3] } else { 0.0 });
            }
        }
    }
    Some(r)
}

pub fn clamp_num(v: f64, r: &Reading) -> Option<f64> {
    let (lo, hi) = (r.min, r.max);
    if !v.is_finite() || !lo.is_finite() || !hi.is_finite() || lo > hi {
        return None;
    }
    let mut x = v.clamp(lo, hi);
    let int = r.kind == Some(Kind::Int);
    let inc = if int { r.inc.max(1.0) } else { r.inc };
    if inc > 0.0 {
        x = lo + ((x - lo) / inc).round() * inc;
        if x > hi {
            x -= inc;
        }
        if x < lo {
            x = lo;
        }
    }
    if int {
        x = x.round();
    }
    Some(x)
}

pub const EXPOSURE_MAX_US: f64 = 2_000_000.0;
pub const FPS_MIN: f64 = 0.5;

pub fn safe_range(key: &str, lo: f64, hi: f64) -> (f64, f64) {
    match key {
        "ExposureTime" | "AutoExposureTimeLowerLimit" | "AutoExposureTimeUpperLimit" => (lo.min(EXPOSURE_MAX_US), hi.min(EXPOSURE_MAX_US)),
        "AcquisitionFrameRate" => (lo.max(FPS_MIN).min(hi), hi),
        _ => (lo, hi),
    }
}

pub fn fit(r: &Reading, v: &FVal) -> Result<FVal, String> {
    let Some(kind) = r.kind else { return Err("이 카메라에 없는 기능입니다".into()) };
    if !r.writable {
        return Err("지금은 바꿀 수 없습니다 (자동이 켜져 있거나 받는 중에는 막힌 값)".into());
    }
    match (v, kind) {
        (FVal::Num(x), Kind::Int | Kind::Float) => {
            let (min, max) = safe_range(&r.key, r.min, r.max);
            let safe = Reading { min, max, ..r.clone() };
            clamp_num(*x, &safe).map(FVal::Num).ok_or_else(|| "값이나 카메라의 범위가 수가 아닙니다".into())
        }
        (FVal::Bool(b), Kind::Bool) => Ok(FVal::Bool(*b)),
        (FVal::Num(x), Kind::Bool) if x.is_finite() => Ok(FVal::Bool(*x != 0.0)),
        (FVal::Text(t), Kind::Enum) => {
            if r.entries.iter().any(|e| e == t) {
                Ok(v.clone())
            } else {
                Err(format!("카메라가 지금 받지 않는 값입니다: {t} (받는 값: {})", r.entries.join(", ")))
            }
        }
        _ => Err("값의 종류가 맞지 않습니다".into()),
    }
}

fn log_lo(lo: f64, hi: f64) -> f64 {
    if lo > 0.0 { lo } else { (hi * 1e-6).max(1e-9) }
}

pub fn log_pos(v: f64, lo: f64, hi: f64) -> f64 {
    let lo = log_lo(lo, hi);
    if !(hi > lo) || !v.is_finite() {
        return 0.0;
    }
    ((v.max(lo).ln() - lo.ln()) / (hi.ln() - lo.ln())).clamp(0.0, 1.0)
}

pub fn log_val(t: f64, lo: f64, hi: f64) -> f64 {
    let lo2 = log_lo(lo, hi);
    if !(hi > lo2) {
        return lo;
    }
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    if t >= 1.0 {
        return hi;
    }
    if t <= 0.0 {
        return lo2;
    }
    (lo2.ln() + t * (hi.ln() - lo2.ln())).exp().clamp(lo2, hi)
}

pub const MAX_WRITES: usize = 3;
pub const READS_PER_TICK: usize = 8;
pub const READ_EVERY: Duration = Duration::from_secs(1);
pub const WATCH_FOR: Duration = Duration::from_secs(3);
pub const NOTES_KEEP: usize = 6;
pub const ROW_KEYS: [&str; 20] = [
    "ExposureAuto",
    "ExposureTime",
    "GainAuto",
    "Gain",
    "Gamma",
    "BalanceWhiteAuto",
    "BalanceRatio[Red]",
    "BalanceRatio[Green]",
    "BalanceRatio[Blue]",
    "BslBrightness",
    "BslContrast",
    "BslHue",
    "BslSaturation",
    "BlackLevel",
    "ReverseX",
    "ReverseY",
    "AcquisitionFrameRateEnable",
    "AcquisitionFrameRate",
    "Width",
    "Height",
];
pub const ROWS_EVERY: Duration = Duration::from_secs(2);
pub const BAR_KEYS: [&str; 11] = ["ExposureTime", "Gain", "Gamma", "BalanceRatio[Red]", "BalanceRatio[Green]", "BalanceRatio[Blue]", "BslSaturation", "BslHue", "BslBrightness", "BslContrast", "BlackLevel"];

pub fn ranges_line(base: &[Reading]) -> Option<String> {
    let num = |v: f64| if v.fract() == 0.0 && v.abs() < 1e15 { format!("{v:.0}") } else { format!("{v}") };
    let parts: Vec<String> = BAR_KEYS
        .iter()
        .filter_map(|k| {
            let r = base.iter().find(|r| r.key == *k).filter(|r| r.readable && r.value.is_some())?;
            let f = feature(k)?;
            let unit = if f.unit.is_empty() { String::new() } else { format!(" {}", f.unit) };
            let inc = if r.inc > 0.0 { format!(" (눈금 {})", num(r.inc)) } else { String::new() };
            Some(format!("{} {} ~ {}{unit}{inc}", f.label, num(r.min), num(r.max)))
        })
        .collect();
    (!parts.is_empty()).then(|| format!("[카메라 튜닝] 카메라가 주는 범위: {}", parts.join(" · ")))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Queue(pub VecDeque<(String, FVal)>);

impl Queue {
    pub fn push(&mut self, key: &str, v: FVal) {
        self.0.retain(|(k, _)| k != key);
        self.0.push_back((key.to_string(), v));
    }
    pub fn push_plan(&mut self, plan: Vec<(String, FVal)>) {
        self.0.extend(plan);
    }
    pub fn take(&mut self, n: usize) -> Vec<(String, FVal)> {
        let n = n.min(self.0.len());
        self.0.drain(..n).collect()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub const FORMAT: &str = "screw-rs camera-tuning 1";
pub const SETTINGS_KEY: &str = "camera_tuning";
pub const SETTINGS_PREV_KEY: &str = "camera_tuning_prev";
pub const NOT_TUNABLE_TEXT: &str = "카메라 튜닝은 Basler 카메라(소스 basler)에서만 됩니다";
pub const FOLDER: &str = "camera_tunings";
pub const BACKUP_FOLDER: &str = "백업";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tuning {
    pub name: String,
    pub values: Vec<(String, FVal)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenOver {
    pub size: Option<(u32, u32)>,
    pub pixfmt: Option<String>,
    pub fps: Option<f64>,
}

pub fn size_ok(w: u32, h: u32) -> bool {
    (SIZE_MIN..=SENSOR_W).contains(&w) && (SIZE_MIN..=SENSOR_H).contains(&h) && w % 2 == 0 && h % 2 == 0
}

impl Tuning {
    pub fn get(&self, key: &str) -> Option<&FVal> {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(FVal::as_text)
    }
    pub fn num(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(FVal::num)
    }
    pub fn set(&mut self, key: &str, v: FVal) {
        let Some(at) = order_of(key) else { return };
        if let Some(slot) = self.values.iter_mut().find(|(k, _)| k == key) {
            slot.1 = v;
            return;
        }
        let pos = self.values.iter().position(|(k, _)| order_of(k).is_some_and(|o| o > at)).unwrap_or(self.values.len());
        self.values.insert(pos, (key.to_string(), v));
    }
    pub fn remove(&mut self, key: &str) {
        self.values.retain(|(k, _)| k != key);
    }
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn open_over(&self) -> OpenOver {
        let size = match (self.num("Width"), self.num("Height")) {
            (Some(w), Some(h)) if w >= 0.0 && h >= 0.0 && size_ok(w as u32, h as u32) && w.fract() == 0.0 && h.fract() == 0.0 => Some((w as u32, h as u32)),
            _ => None,
        };
        let pixfmt = self.text("PixelFormat").filter(|p| DISPLAYABLE.contains(p)).map(str::to_string);
        let fps = match (self.get("AcquisitionFrameRateEnable"), self.num("AcquisitionFrameRate")) {
            (Some(FVal::Bool(true)), Some(f)) if f > 0.0 && f <= 1000.0 => Some(f.max(FPS_MIN)),
            _ => None,
        };
        OpenOver { size, pixfmt, fps }
    }

    pub fn to_json(&self, saved_at: &str) -> Json {
        let values = self.values.iter().map(|(k, v)| (k.clone(), fval_json(k, v))).collect();
        Json::Dict(vec![
            ("format".into(), Json::Str(FORMAT.into())),
            ("name".into(), Json::Str(self.name.clone())),
            ("saved_at".into(), Json::Str(saved_at.into())),
            ("values".into(), Json::Dict(values)),
        ])
    }

    pub fn to_text(&self, saved_at: &str) -> String {
        dumps(&self.to_json(saved_at), 1) + "\n"
    }

    pub fn from_json(j: &Json) -> Result<(Tuning, Vec<String>), String> {
        let Json::Dict(_) = j else { return Err("튜닝 파일이 { } 객체가 아닙니다".into()) };
        match j.get("format") {
            None => {}
            Some(Json::Str(f)) if f == FORMAT => {}
            Some(other) => return Err(format!("튜닝 파일의 형식이 다릅니다: {}", dumps(other, 0).trim())),
        }
        let name = match j.get("name") {
            Some(Json::Str(s)) => s.clone(),
            _ => String::new(),
        };
        let mut t = Tuning { name, values: vec![] };
        let mut warn = vec![];
        let items = match j.get("values") {
            None => vec![],
            Some(Json::Dict(kv)) => kv.clone(),
            Some(_) => return Err("튜닝 파일의 values 가 { } 객체가 아닙니다".into()),
        };
        for (k, v) in items {
            let Some(f) = feature(&k) else {
                warn.push(format!("모르는 기능은 뺐습니다: {k}"));
                continue;
            };
            if f.when == When::Read {
                warn.push(format!("읽기만 하는 기능은 뺐습니다: {k}"));
                continue;
            }
            match json_fval(f, &v) {
                Ok(fv) => t.set(&k, fv),
                Err(why) => warn.push(format!("{} ({k}) 값을 뺐습니다: {why}", f.label)),
            }
        }
        if t.get("Width").is_some() != t.get("Height").is_some() {
            t.remove("Width");
            t.remove("Height");
            warn.push("사진 크기는 가로와 세로가 같이 있어야 해서 뺐습니다".into());
        } else if let (Some(w), Some(h)) = (t.num("Width"), t.num("Height"))
            && !size_ok(w as u32, h as u32)
        {
            t.remove("Width");
            t.remove("Height");
            warn.push(format!("사진 크기 {w}x{h} 는 짝수가 아니거나 범위 밖이라 뺐습니다"));
        }
        Ok((t, warn))
    }

    pub fn from_text(text: &str) -> Result<(Tuning, Vec<String>), String> {
        let j = parse_json(text).map_err(|e| match e {
            crate::settings::ParseError::Decode(d) => format!("튜닝 파일 형식 오류 ({}번째 줄)", d.lineno),
            crate::settings::ParseError::TooDeep => "튜닝 파일이 너무 깊게 겹쳐 있습니다".into(),
        })?;
        Tuning::from_json(&j)
    }
}

fn fval_json(key: &str, v: &FVal) -> Json {
    match v {
        FVal::Num(x) if feature(key).is_some_and(|f| f.kind == Kind::Int) && x.fract() == 0.0 && x.abs() < 9e15 => Json::int(*x as i64),
        FVal::Num(x) => Json::Float(*x),
        FVal::Text(s) => Json::Str(s.clone()),
        FVal::Bool(b) => Json::Bool(*b),
    }
}

fn json_fval(f: &Feature, v: &Json) -> Result<FVal, String> {
    match (f.kind, v) {
        (Kind::Int | Kind::Float, Json::Int(_) | Json::Float(_)) => {
            let x = v.num().filter(|x| x.is_finite()).ok_or("수가 아닙니다")?;
            if f.kind == Kind::Int && x.fract() != 0.0 {
                return Err(format!("정수가 아닙니다 ({x})"));
            }
            if x < f.lim.0 || x > f.lim.1 {
                return Err(format!("범위 {} ~ {} 밖입니다 ({x})", f.lim.0, f.lim.1));
            }
            Ok(FVal::Num(x))
        }
        (Kind::Enum, Json::Str(s)) => {
            if f.choices.is_empty() || f.choices.contains(&s.as_str()) {
                Ok(FVal::Text(s.clone()))
            } else {
                Err(format!("받는 값은 {} 입니다 ({s})", f.choices.join(", ")))
            }
        }
        (Kind::Bool, Json::Bool(b)) => Ok(FVal::Bool(*b)),
        _ => Err("값의 종류가 틀립니다".into()),
    }
}

pub fn parse_set(body: &Json) -> Result<(String, FVal), String> {
    let Some(Json::Str(key)) = body.get("key") else { return Err("바꿀 기능이 없습니다".into()) };
    let f = feature(key).ok_or_else(|| format!("바꿀 수 없는 기능입니다: {key}"))?;
    if f.when == When::Read {
        return Err(format!("읽기만 하는 기능입니다: {key}"));
    }
    let v = body.get("value").ok_or("값이 없습니다")?;
    let fv = match (f.kind, v) {
        (Kind::Int | Kind::Float, Json::Int(_) | Json::Float(_)) => FVal::Num(v.num().filter(|x| x.is_finite()).ok_or("수가 아닙니다")?),
        (Kind::Enum, Json::Str(s)) => FVal::Text(s.clone()),
        (Kind::Bool, Json::Bool(b)) => FVal::Bool(*b),
        _ => return Err(format!("{} 의 값 종류가 틀립니다", f.label)),
    };
    if f.kind == Kind::Enum && !f.choices.is_empty() && !fv.as_text().is_some_and(|t| f.choices.contains(&t)) {
        return Err(format!("{} 는 {} 가운데 하나여야 합니다", f.label, f.choices.join(", ")));
    }
    Ok((key.clone(), fv))
}

pub fn valid_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    let bad = n.is_empty()
        || n.chars().count() > 40
        || n.starts_with('.')
        || n == BACKUP_FOLDER
        || n.chars().any(|c| c == '/' || c == '\\' || c.is_control());
    if bad { Err("이름은 1 ~ 40 글자로, / \\ 없이, 점으로 시작하지 않게 적어 주세요".into()) } else { Ok(n.to_string()) }
}

pub fn list_names(files: Vec<String>) -> Vec<String> {
    let mut v: Vec<String> = files.into_iter().filter(|f| !f.starts_with('.')).filter_map(|f| f.strip_suffix(".json").map(str::to_string)).filter(|n| !n.is_empty()).collect();
    v.sort();
    v
}

pub fn backup_name(what: &str, stamp: &str) -> String {
    format!("{what}-{stamp}.json")
}

const AUTOS: [(&str, &[&str]); 3] = [
    ("ExposureAuto", &["ExposureTime"]),
    ("GainAuto", &["Gain"]),
    ("BalanceWhiteAuto", &["BalanceRatio[Red]", "BalanceRatio[Green]", "BalanceRatio[Blue]"]),
];

pub fn apply_plan(t: &Tuning) -> Vec<(String, FVal)> {
    let mut out: Vec<(String, FVal)> = vec![];
    let put = |out: &mut Vec<(String, FVal)>, k: &str| {
        if let Some(v) = t.get(k) {
            out.push((k.to_string(), v.clone()));
        }
    };
    let off = |a: &str| t.text(a) == Some("Off");
    for (a, _) in AUTOS {
        if off(a) {
            put(&mut out, a);
        }
    }
    put(&mut out, "AutoFunctionProfile");
    for roi in ["ROI1", "ROI2"] {
        let k = |n: &str| format!("AutoFunctionROI{n}[{roi}]");
        for n in ["OffsetX", "OffsetY"] {
            if t.get(&k(n)).is_some() {
                out.push((k(n), FVal::Num(0.0)));
            }
        }
        for n in ["Width", "Height", "OffsetX", "OffsetY"] {
            put(&mut out, &k(n));
        }
    }
    for (lo, hi) in [("AutoExposureTimeLowerLimit", "AutoExposureTimeUpperLimit"), ("AutoGainLowerLimit", "AutoGainUpperLimit")] {
        put(&mut out, lo);
        put(&mut out, hi);
        if t.get(hi).is_some() {
            put(&mut out, lo);
        }
    }
    put(&mut out, "AutoTargetBrightness");
    for (a, manual) in AUTOS {
        if off(a) {
            for m in manual {
                put(&mut out, m);
            }
        }
    }
    for k in ["Gamma", "BslBrightness", "BslContrast", "BslHue", "BslSaturation", "BlackLevel", "ReverseX", "ReverseY", "DeviceLinkThroughputLimitMode", "DeviceLinkThroughputLimit", "AcquisitionFrameRateEnable", "AcquisitionFrameRate"] {
        put(&mut out, k);
    }
    for (a, _) in AUTOS {
        if t.get(a).is_some() && !off(a) {
            put(&mut out, a);
        }
    }
    out
}

pub fn revert_plan(live: &Tuning, active: &Tuning) -> Vec<(String, FVal)> {
    let forced: Vec<&str> = AUTOS.iter().filter(|(a, _)| active.text(a) == Some("Off") && live.text(a) != Some("Off")).flat_map(|(_, m)| m.iter().copied()).collect();
    let mut out: Vec<(String, FVal)> = vec![];
    for (k, v) in apply_plan(active) {
        let differs = live.get(&k) != Some(&v) || forced.contains(&k.as_str());
        if active.get(&k) == Some(&v) && differs && out.last() != Some(&(k.clone(), v.clone())) {
            out.push((k, v));
        }
    }
    out
}

pub fn hands_after_off(key: &str, written: &FVal) -> &'static [&'static str] {
    if written.as_text() != Some("Off") {
        return &[];
    }
    AUTOS.iter().find(|(a, _)| *a == key).map_or(&[], |(_, m)| *m)
}

pub fn snapshot(readings: &[Reading], name: &str) -> Tuning {
    let mut t = Tuning { name: name.to_string(), values: vec![] };
    for f in FEATURES.iter().filter(|f| f.when != When::Read) {
        if let Some(v) = readings.iter().find(|r| r.key == f.key).and_then(Reading::fval).filter(|v| v.fits(f.kind)) {
            let ok = match (&v, f.key) {
                (FVal::Text(p), "PixelFormat") => DISPLAYABLE.contains(&p.as_str()),
                _ => true,
            };
            if ok {
                t.set(f.key, v);
            }
        }
    }
    t
}

pub fn factory(base: &[Reading]) -> Tuning {
    let mut t = Tuning::default();
    for (k, v) in [
        ("ExposureAuto", FVal::text("Continuous")),
        ("GainAuto", FVal::text("Continuous")),
        ("BalanceWhiteAuto", FVal::text("Continuous")),
        ("Gamma", FVal::Num(1.0)),
        ("BslBrightness", FVal::Num(0.0)),
        ("BslContrast", FVal::Num(0.0)),
        ("BslHue", FVal::Num(0.0)),
        ("BslSaturation", FVal::Num(1.0)),
        ("BlackLevel", FVal::Num(0.0)),
        ("ReverseX", FVal::Bool(false)),
        ("ReverseY", FVal::Bool(false)),
    ] {
        t.set(k, v);
    }
    let from_base = |k: &str| k.starts_with("AutoExposureTime") || k.starts_with("AutoGain") || k.starts_with("AutoFunction") || k == "AutoTargetBrightness" || k.starts_with("DeviceLinkThroughput");
    for f in FEATURES.iter().filter(|f| from_base(f.key)) {
        if let Some(v) = base.iter().find(|r| r.key == f.key).and_then(Reading::fval).filter(|v| v.fits(f.kind)) {
            t.set(f.key, v);
        }
    }
    t
}

pub fn record_json(live: &Tuning, saved: bool, exposure_us: Option<f64>, gain_db: Option<f64>) -> Json {
    let num = |v: Option<f64>| v.filter(|x| x.is_finite()).map_or(Json::Null, Json::Float);
    let values = live.values.iter().map(|(k, v)| (k.clone(), fval_json(k, v))).collect();
    Json::Dict(vec![
        ("name".into(), Json::Str(live.name.clone())),
        ("saved".into(), Json::Bool(saved)),
        ("values".into(), Json::Dict(values)),
        ("exposure_us".into(), num(exposure_us)),
        ("gain_db".into(), num(gain_db)),
    ])
}

pub fn value_text(f: &Feature, v: &FVal) -> String {
    match v {
        FVal::Text(s) => choice_text(s).to_string(),
        FVal::Bool(b) => (if *b { "켬" } else { "끔" }).to_string(),
        FVal::Num(x) if f.unit == "µs" => {
            if *x >= 1000.0 {
                format!("{:.2} ms", x / 1000.0)
            } else {
                format!("{x:.0} µs")
            }
        }
        FVal::Num(x) if f.kind == Kind::Int => format!("{x:.0}{}", unit_tail(f.unit)),
        FVal::Num(x) if f.unit == "dB" || f.unit == "장/초" || f.unit == "도" => format!("{x:.1}{}", unit_tail(f.unit)),
        FVal::Num(x) => format!("{x:.3}{}", unit_tail(f.unit)),
    }
}

fn unit_tail(u: &str) -> String {
    if u.is_empty() { String::new() } else { format!(" {u}") }
}

pub fn choice_text(s: &str) -> &str {
    match s {
        "Off" => "끔",
        "Once" => "한 번",
        "Continuous" => "계속",
        "On" => "켬",
        "MinimizeGain" => "게인을 낮게",
        "MinimizeExposureTime" => "노출을 짧게",
        _ => s,
    }
}

pub const HIST_BINS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub hist: [u32; HIST_BINS],
    pub clipped: f64,
    pub samples: u32,
}

pub fn tone(img: &Image) -> Option<Tone> {
    let n3 = img.w.checked_mul(img.h).and_then(|n| n.checked_mul(3))?;
    if img.w == 0 || img.h == 0 || img.bgr.len() < n3 {
        return None;
    }
    let step = (img.w.min(img.h) / crate::camera::BRIGHT_SAMPLES).max(1);
    let mut hist = [0u32; HIST_BINS];
    let (mut n, mut full) = (0u32, 0u32);
    for y in (0..img.h).step_by(step) {
        let row = &img.bgr[y * img.w * 3..(y + 1) * img.w * 3];
        for px in row.chunks_exact(3).step_by(step) {
            let g = crate::camera::gray_of(px[0], px[1], px[2]).min(255) as usize;
            hist[g * HIST_BINS / 256] += 1;
            if px.contains(&255) {
                full += 1;
            }
            n += 1;
        }
    }
    (n > 0).then(|| Tone { hist, clipped: f64::from(full) * 100.0 / f64::from(n), samples: n })
}

pub trait Knobs {
    fn knob_read(&mut self, name: &str) -> Option<Reading>;
    fn knob_write(&mut self, name: &str, v: &FVal) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Go,
    Reopen,
}

#[derive(Clone, Debug, Default)]
pub struct TuneView {
    pub readings: Vec<Reading>,
    pub read_age: Option<Duration>,
    pub notes: Vec<String>,
    pub notes_seq: u64,
    pub live: Tuning,
    pub active: Tuning,
    pub dirty: bool,
    pub over: OpenOver,
    pub reopening: bool,
    pub connected: bool,
    pub pending: usize,
    pub writes: u64,
    pub tone: Option<Tone>,
    pub searching: bool,
    pub search: Option<Progress>,
    pub fitting: bool,
    pub fit: Option<crate::tuning_fit::Progress>,
}

impl TuneView {
    pub fn reading(&self, key: &str) -> Option<&Reading> {
        self.readings.iter().find(|r| r.key == key)
    }
    pub fn can_change(&self) -> bool {
        self.connected && !self.reopening && !self.searching
    }
}

const RESULTS_KEEP: usize = 64;

#[derive(Default)]
struct TState {
    queue: Queue,
    active: Tuning,
    live: Tuning,
    over: OpenOver,
    prev: Option<(OpenOver, Tuning)>,
    reopen: bool,
    reopening: bool,
    connected: bool,
    watch_until: Option<Instant>,
    want_full: bool,
    readings: Vec<Reading>,
    read_at: Option<Instant>,
    partial: Vec<Reading>,
    cursor: usize,
    next_full: Option<Instant>,
    full_seq: u64,
    base: Option<Vec<Reading>>,
    notes: VecDeque<String>,
    notes_seq: u64,
    writes: u64,
    tone: Option<Tone>,
    results: Vec<(String, Result<FVal, String>)>,
    probe_gen: u64,
    search: Option<Progress>,
    fit: Option<crate::tuning_fit::Progress>,
    opens: u64,
    writing: bool,
    rows_until: Option<Instant>,
    next_rows: Option<Instant>,
    rows_at: Option<Instant>,
    pass: Pass,
    ranges_line: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pass {
    #[default]
    None,
    Full,
    Rows,
}

impl TState {
    fn note(&mut self, s: String) {
        self.notes.push_back(s);
        while self.notes.len() > NOTES_KEEP {
            self.notes.pop_front();
        }
        self.notes_seq += 1;
    }
    fn watching(&self, now: Instant) -> bool {
        self.watch_until.is_some_and(|t| now <= t)
    }
}

#[derive(Default)]
pub struct Tuner {
    st: Mutex<TState>,
    cv: Condvar,
    searching: AtomicBool,
    cancel: AtomicBool,
    fitting: AtomicBool,
    model_ms: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn read_keys() -> impl Iterator<Item = &'static str> {
    FEATURES.iter().map(|f| f.key)
}

pub fn read_key(cam: &mut dyn Knobs, key: &str) -> Option<Reading> {
    let (base, sel) = split_key(key);
    if let (Some(sel), Some(selector)) = (sel, selector_of(base)) {
        cam.knob_write(selector, &FVal::text(sel)).ok()?;
    }
    let mut r = cam.knob_read(base)?;
    r.key = key.to_string();
    Some(r)
}

pub fn write_key(cam: &mut dyn Knobs, key: &str, v: &FVal) -> Result<FVal, String> {
    let (base, sel) = split_key(key);
    if let (Some(sel), Some(selector)) = (sel, selector_of(base)) {
        cam.knob_write(selector, &FVal::text(sel)).map_err(|e| format!("{sel} 칸을 고르지 못함: {e}"))?;
    }
    let r = cam.knob_read(base).ok_or("카메라에서 읽지 못했습니다")?;
    let v = fit(&r, v)?;
    cam.knob_write(base, &v)?;
    Ok(v)
}

fn refusal(key: &str, why: &str) -> String {
    let label = feature(key).map_or(key, |f| f.label);
    format!("{label}: {why}")
}

impl Tuner {
    pub fn new(active: Tuning) -> Tuner {
        let over = active.open_over();
        Tuner { st: Mutex::new(TState { live: active.clone(), active, over, ..TState::default() }), ..Tuner::default() }
    }

    pub fn view(&self, now: Instant) -> TuneView {
        let mut s = lock(&self.st);
        s.watch_until = Some(now + WATCH_FOR);
        self.view_of(&s, now)
    }

    pub fn view_rows(&self, now: Instant) -> TuneView {
        let mut s = lock(&self.st);
        s.rows_until = Some(now + WATCH_FOR);
        self.view_of(&s, now)
    }

    fn view_of(&self, s: &TState, now: Instant) -> TuneView {
        TuneView {
            readings: s.readings.clone(),
            read_age: s.read_at.max(s.rows_at).map(|t| now.saturating_duration_since(t)),
            notes: s.notes.iter().cloned().collect(),
            notes_seq: s.notes_seq,
            dirty: s.live.values != s.active.values,
            live: s.live.clone(),
            active: s.active.clone(),
            over: s.over.clone(),
            reopening: s.reopen || s.reopening,
            connected: s.connected,
            pending: s.queue.len() + usize::from(s.writing),
            writes: s.writes,
            tone: s.tone,
            searching: self.searching(),
            search: s.search.clone(),
            fitting: self.fitting(),
            fit: s.fit.clone(),
        }
    }

    pub fn watching(&self, now: Instant) -> bool {
        lock(&self.st).watching(now)
    }

    pub fn put_tone(&self, t: Option<Tone>) {
        lock(&self.st).tone = t;
    }

    pub fn set(&self, key: &str, v: FVal) -> Result<(), String> {
        let f = feature(key).ok_or_else(|| format!("바꿀 수 없는 기능입니다: {key}"))?;
        if !v.fits(f.kind) {
            return Err(format!("{} 의 값 종류가 틀립니다", f.label));
        }
        let mut s = lock(&self.st);
        match f.when {
            When::Read => Err(format!("읽기만 하는 기능입니다: {key}")),
            When::Open => {
                let mut want = s.live.clone();
                want.set(key, v);
                Self::reopen_with(&mut s, want);
                Ok(())
            }
            When::Live => {
                s.queue.push(key, v);
                Ok(())
            }
        }
    }

    pub fn size(&self, w: u32, h: u32) -> Result<(), String> {
        if !size_ok(w, h) {
            return Err(format!("사진 크기는 가로 {SIZE_MIN} ~ {SENSOR_W}, 세로 {SIZE_MIN} ~ {SENSOR_H} 의 짝수여야 합니다 ({w}x{h})"));
        }
        let mut s = lock(&self.st);
        let mut want = s.live.clone();
        want.set("Width", FVal::Num(f64::from(w)));
        want.set("Height", FVal::Num(f64::from(h)));
        Self::reopen_with(&mut s, want);
        Ok(())
    }

    fn reopen_with(s: &mut TState, want: Tuning) {
        let over = want.open_over();
        if s.prev.is_none() {
            s.prev = Some((s.over.clone(), s.live.clone()));
        }
        let changed = over != s.over;
        s.live = want;
        s.over = over;
        if changed {
            s.reopen = true;
        } else if !s.reopen {
            s.prev = None;
        }
    }

    pub fn apply(&self, t: &Tuning) {
        let mut s = lock(&self.st);
        s.queue = Queue::default();
        s.queue.push_plan(apply_plan(t));
        Self::reopen_with(&mut s, t.clone());
    }

    pub fn reset(&self) {
        let base = lock(&self.st).base.clone().unwrap_or_default();
        self.apply(&factory(&base));
    }

    pub fn revert(&self) -> usize {
        let mut s = lock(&self.st);
        let active = s.active.clone();
        let plan = revert_plan(&s.live, &active);
        let n = plan.len();
        s.queue = Queue::default();
        s.queue.push_plan(plan);
        Self::reopen_with(&mut s, active);
        n
    }

    pub fn connected(&self) -> bool {
        lock(&self.st).connected
    }

    pub fn take_ranges_line(&self) -> Option<String> {
        lock(&self.st).ranges_line.take()
    }

    pub fn set_active(&self, t: Tuning) {
        let mut s = lock(&self.st);
        s.live = t.clone();
        s.active = t;
    }

    pub fn active(&self) -> Tuning {
        lock(&self.st).active.clone()
    }

    pub fn live(&self) -> Tuning {
        lock(&self.st).live.clone()
    }

    pub fn fresh(&self, timeout: Duration) -> Option<Vec<Reading>> {
        let mut s = lock(&self.st);
        let seq = s.full_seq;
        s.want_full = true;
        let (s, _) = self.cv.wait_timeout_while(s, timeout, |s| s.full_seq == seq).unwrap_or_else(|e| e.into_inner());
        (s.full_seq != seq).then(|| s.readings.clone())
    }

    pub fn saved(&self) -> bool {
        let s = lock(&self.st);
        s.live.values == s.active.values
    }

    pub fn open_over(&self) -> OpenOver {
        lock(&self.st).over.clone()
    }

    pub fn opened(&self, cam: &mut dyn Knobs, now: Instant) -> Vec<String> {
        let (live, need_base) = {
            let mut s = lock(&self.st);
            s.connected = true;
            s.opens += 1;
            s.reopen = false;
            s.reopening = false;
            s.prev = None;
            s.partial.clear();
            s.cursor = 0;
            s.pass = Pass::None;
            s.next_full = Some(now);
            s.next_rows = Some(now);
            (s.live.clone(), s.base.is_none())
        };
        if need_base {
            let base: Vec<Reading> = read_keys().filter_map(|k| read_key(cam, k)).collect();
            let mut s = lock(&self.st);
            s.ranges_line = ranges_line(&base);
            s.base = Some(base);
        }
        let mut errs = vec![];
        let mut done = vec![];
        for (k, v) in apply_plan(&live) {
            match write_key(cam, &k, &v) {
                Ok(w) => done.push((k, w)),
                Err(e) => errs.push(refusal(&k, &e)),
            }
        }
        let mut s = lock(&self.st);
        for (k, w) in done {
            s.live.set(&k, w);
        }
        s.writes += 1;
        for e in &errs {
            s.note(e.clone());
        }
        errs
    }

    pub fn closed(&self) {
        lock(&self.st).connected = false;
    }

    pub fn open_failed(&self) -> Option<String> {
        let mut s = lock(&self.st);
        if !s.reopening {
            return None;
        }
        match s.prev.take() {
            Some((over, live)) => {
                let msg = "새 크기나 화소 형식으로 카메라를 열지 못해 앞 값으로 돌아갑니다".to_string();
                s.over = over;
                s.live = live;
                s.note(msg.clone());
                Some(msg)
            }
            None => {
                s.reopening = false;
                None
            }
        }
    }

    pub fn tick(&self, cam: &mut dyn Knobs, now: Instant) -> Tick {
        let was_on: Vec<bool>;
        let (cmds, keys, took_gen, total) = {
            let mut s = lock(&self.st);
            s.connected = true;
            if s.reopen {
                s.reopen = false;
                s.reopening = true;
                s.connected = false;
                return Tick::Reopen;
            }
            let cmds = s.queue.take(MAX_WRITES);
            s.writing = !cmds.is_empty();
            was_on = cmds.iter().map(|(k, v)| !hands_after_off(k, v).is_empty() && s.live.text(k) != Some("Off")).collect();
            let rows_watch = s.rows_until.is_some_and(|t| now <= t);
            if !s.watching(now) && !s.want_full && !rows_watch && s.cursor > 0 {
                s.cursor = 0;
                s.partial.clear();
            }
            if s.cursor == 0 {
                let full = s.want_full || (s.watching(now) && s.next_full.is_none_or(|t| now >= t));
                let rows = !s.watching(now) && rows_watch && s.next_rows.is_none_or(|t| now >= t);
                s.pass = if full {
                    Pass::Full
                } else if rows {
                    Pass::Rows
                } else {
                    Pass::None
                };
            }
            let (keys, total): (Vec<&'static str>, usize) = match s.pass {
                Pass::None => (vec![], 0),
                Pass::Full => (read_keys().skip(s.cursor).take(READS_PER_TICK).collect(), FEATURES.len()),
                Pass::Rows => (ROW_KEYS.iter().copied().skip(s.cursor).take(READS_PER_TICK).collect(), ROW_KEYS.len()),
            };
            (cmds, keys, s.probe_gen, total)
        };
        let mut done = vec![];
        for (i, (k, v)) in cmds.iter().enumerate() {
            let r = write_key(cam, k, v);
            let back = read_key(cam, k);
            let hands: Vec<Reading> = match &r {
                Ok(w) if was_on.get(i) == Some(&true) => hands_after_off(k, w).iter().filter_map(|h| read_key(cam, h)).collect(),
                _ => vec![],
            };
            done.push((k.clone(), r, back, hands));
        }
        let got: Vec<Reading> = keys.iter().filter_map(|k| read_key(cam, k)).collect();
        let mut s = lock(&self.st);
        s.writing = false;
        let any = !done.is_empty();
        let same_probe = s.probe_gen == took_gen;
        let order: Vec<String> = done.iter().map(|d| d.0.clone()).collect();
        for (i, (k, r, back, hands)) in done.into_iter().enumerate() {
            if same_probe {
                s.results.push((k.clone(), r.clone()));
            }
            match r {
                Ok(w) => {
                    s.live.set(&k, w);
                    s.writes += 1;
                }
                Err(e) => s.note(refusal(&k, &e)),
            }
            for h in hands {
                let later = order[i + 1..].contains(&h.key) || s.queue.0.iter().any(|(q, _)| *q == h.key);
                let Some(v) = h.fval().filter(|_| !later) else { continue };
                s.live.set(&h.key, v);
                if let Some(slot) = s.partial.iter_mut().find(|r| r.key == h.key) {
                    *slot = h.clone();
                }
                if let Some(slot) = s.readings.iter_mut().find(|r| r.key == h.key) {
                    *slot = h;
                }
            }
            if let Some(b) = back {
                if let Some(slot) = s.partial.iter_mut().find(|r| r.key == b.key) {
                    *slot = b.clone();
                }
                match s.readings.iter_mut().find(|r| r.key == b.key) {
                    Some(slot) => *slot = b,
                    None => s.readings.push(b),
                }
            }
            if s.cursor == 0 {
                s.next_full = Some(now);
            }
        }
        if !keys.is_empty() {
            s.partial.extend(got);
            s.cursor += keys.len();
            if s.cursor >= total {
                let done = std::mem::take(&mut s.partial);
                s.cursor = 0;
                s.next_rows = Some(now + ROWS_EVERY);
                if s.pass == Pass::Rows {
                    for b in done {
                        match s.readings.iter_mut().find(|r| r.key == b.key) {
                            Some(slot) => *slot = b,
                            None => s.readings.push(b),
                        }
                    }
                    s.rows_at = Some(now);
                } else {
                    s.readings = done;
                    s.read_at = Some(now);
                    s.next_full = Some(now + READ_EVERY);
                    s.want_full = false;
                    s.full_seq += 1;
                    self.cv.notify_all();
                }
                s.pass = Pass::None;
            }
        }
        if any {
            let over = s.results.len().saturating_sub(RESULTS_KEEP);
            s.results.drain(..over);
            self.cv.notify_all();
        }
        Tick::Go
    }

    pub fn search_begin(&self) -> bool {
        if self.searching.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.cancel.store(false, Ordering::SeqCst);
        true
    }

    pub fn search_end(&self) {
        self.searching.store(false, Ordering::SeqCst);
    }

    pub fn searching(&self) -> bool {
        self.searching.load(Ordering::SeqCst)
    }

    pub fn search_cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn search_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn put_search(&self, p: Progress) {
        lock(&self.st).search = Some(p);
    }

    pub fn search(&self) -> Option<Progress> {
        lock(&self.st).search.clone()
    }

    pub fn note_model_ms(&self, ms: f64) {
        if ms.is_finite() && ms > 0.0 {
            self.model_ms.store(ms.to_bits(), Ordering::SeqCst);
        }
    }

    pub fn model_ms(&self) -> Option<f64> {
        let b = self.model_ms.load(Ordering::SeqCst);
        (b != 0).then(|| f64::from_bits(b))
    }

    pub fn probe(&self, cmds: Vec<(String, FVal)>, timeout: Duration) -> Result<Vec<(String, FVal)>, RigError> {
        let n = cmds.len();
        let mut s = lock(&self.st);
        s.queue = Queue::default();
        s.queue.push_plan(cmds);
        s.results.clear();
        s.probe_gen += 1;
        let (mut s, _) = self.cv.wait_timeout_while(s, timeout, |s| s.results.len() < n).unwrap_or_else(|e| e.into_inner());
        if s.results.len() < n {
            s.queue = Queue::default();
            s.results.clear();
            s.probe_gen += 1;
            return Err(RigError::Stop("카메라가 값을 걸지 않습니다 (카메라 화면이 오지 않습니다)".into()));
        }
        let res = std::mem::take(&mut s.results);
        drop(s);
        let mut ok = vec![];
        let mut errs = vec![];
        for (k, r) in res {
            match r {
                Ok(v) => ok.push((k, v)),
                Err(e) => errs.push(refusal(&k, &e)),
            }
        }
        if errs.is_empty() { Ok(ok) } else { Err(RigError::Refused(errs.join(" / "))) }
    }

    pub fn restore_live(&self, t: Tuning) {
        lock(&self.st).live = t;
    }

    pub fn search_restore(&self, before: &Tuning, live_before: Tuning, timeout: Duration) -> Result<(), String> {
        let plan = apply_plan(before);
        let r = self.probe(plan.clone(), timeout);
        if matches!(r, Err(RigError::Stop(_))) {
            lock(&self.st).queue.push_plan(plan);
        }
        self.restore_live(live_before);
        match r {
            Ok(_) => Ok(()),
            Err(RigError::Refused(e)) => Err(e),
            Err(RigError::Stop(e)) => Err(format!("{e}. 카메라가 다시 화면을 보내면 앞 값을 겁니다")),
        }
    }

    pub fn fit_begin(&self) -> bool {
        if !self.search_begin() {
            return false;
        }
        self.fitting.store(true, Ordering::SeqCst);
        true
    }

    pub fn fit_end(&self) {
        self.fitting.store(false, Ordering::SeqCst);
        self.search_end();
    }

    pub fn fitting(&self) -> bool {
        self.fitting.load(Ordering::SeqCst)
    }

    pub fn put_fit(&self, p: crate::tuning_fit::Progress) {
        lock(&self.st).fit = Some(p);
    }

    pub fn fit(&self) -> Option<crate::tuning_fit::Progress> {
        lock(&self.st).fit.clone()
    }

    pub fn opens(&self) -> u64 {
        lock(&self.st).opens
    }

    pub fn settle(&self, timeout: Duration) -> bool {
        let idle = |s: &TState| s.queue.is_empty() && !s.writing && !s.reopen && !s.reopening;
        let s = lock(&self.st);
        let (s, _) = self.cv.wait_timeout_while(s, timeout, |s| !idle(s)).unwrap_or_else(|e| e.into_inner());
        idle(&s)
    }

    pub fn record(&self, exposure_us: Option<f64>, gain_db: Option<f64>) -> Json {
        let s = lock(&self.st);
        record_json(&s.live, s.live.values == s.active.values, exposure_us, gain_db)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn rd(key: &str, kind: Kind, v: f64, min: f64, max: f64, inc: f64) -> Reading {
        Reading { key: key.into(), kind: Some(kind), readable: true, writable: true, value: Some(v), min, max, inc, ..Reading::default() }
    }

    #[test]
    fn whitelist_is_unique_and_has_what_the_camera_offers() {
        let mut keys: Vec<&str> = FEATURES.iter().map(|f| f.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), FEATURES.len(), "같은 이름이 두 번 없다");
        for k in ["ExposureAuto", "ExposureTime", "AutoExposureTimeLowerLimit", "GainAuto", "Gain", "Gamma", "BalanceWhiteAuto", "BalanceRatio[Blue]", "AutoTargetBrightness", "AutoFunctionProfile", "AutoFunctionROIOffsetY[ROI2]", "BslHue", "BlackLevel", "ReverseY", "AcquisitionFrameRate", "DeviceLinkThroughputLimit", "PixelFormat", "Width", "Height"] {
            assert!(feature(k).is_some(), "{k}");
        }
        for k in ["UserSetSelector", "UserSetLoad", "UserSetSave", "TriggerMode", "BinningHorizontal", "Width[ROI1]"] {
            assert!(feature(k).is_none(), "{k}");
        }
        assert!(FEATURES.iter().all(|f| !f.label.contains('\u{2014}') && !f.label.contains('\u{2013}')));
        assert_eq!(DISPLAYABLE, &["BayerRG8", "BayerBG8", "BayerGR8", "BayerGB8", "Mono8"]);
    }

    #[test]
    fn keys_with_a_selector_split() {
        assert_eq!(split_key("BalanceRatio[Red]"), ("BalanceRatio", Some("Red")));
        assert_eq!(split_key("AutoFunctionROIWidth[ROI2]"), ("AutoFunctionROIWidth", Some("ROI2")));
        assert_eq!(split_key("Gain"), ("Gain", None));
        assert_eq!(split_key("x]"), ("x]", None));
        assert_eq!(selector_of("BalanceRatio"), Some("BalanceRatioSelector"));
        assert_eq!(selector_of("AutoFunctionROIOffsetX"), Some("AutoFunctionROISelector"));
        assert_eq!(selector_of("Gain"), None);
    }

    #[test]
    fn reading_from_decodes_the_bridge_output() {
        let r = reading_from("ExposureTime", 2 | 16 | 32, [8000.0, 9.0, 1e7, 0.0], "").unwrap();
        assert_eq!((r.kind, r.readable, r.writable, r.value, r.min, r.max, r.inc), (Some(Kind::Float), true, true, Some(8000.0), 9.0, 1e7, 0.0));
        let r = reading_from("ExposureAuto", 3 | 16, [0.0; 4], "Continuous\nOff\nOnce\nContinuous").unwrap();
        assert_eq!((r.text.as_deref(), r.entries.len(), r.writable), (Some("Continuous"), 3, false));
        assert_eq!(r.fval(), Some(FVal::text("Continuous")));
        let r = reading_from("ReverseX", 4 | 16 | 32, [1.0, 0.0, 0.0, 0.0], "").unwrap();
        assert_eq!(r.fval(), Some(FVal::Bool(true)));
        let r = reading_from("Gain", 2 | 32, [5.0, 0.0, 48.0, 0.0], "").unwrap();
        assert_eq!((r.value, r.fval()), (None, None));
        assert!(reading_from("Nope", 0, [0.0; 4], "").is_none());
        assert!(reading_from("Odd", 7 | 16, [0.0; 4], "").is_none());
    }

    #[test]
    fn clamp_follows_the_cameras_range_and_step() {
        let e = rd("ExposureTime", Kind::Float, 0.0, 9.0, 1e7, 0.0);
        assert_eq!(clamp_num(1.0, &e), Some(9.0));
        assert_eq!(clamp_num(2e7, &e), Some(1e7));
        assert_eq!(clamp_num(1234.5, &e), Some(1234.5), "눈금이 없으면 그대로");
        assert_eq!(clamp_num(f64::NAN, &e), None);
        let w = rd("AutoFunctionROIWidth", Kind::Int, 0.0, 4.0, 2064.0, 4.0);
        assert_eq!(clamp_num(101.0, &w), Some(100.0));
        assert_eq!(clamp_num(103.0, &w), Some(104.0));
        assert_eq!(clamp_num(2063.0, &w), Some(2064.0));
        assert_eq!(clamp_num(1.0, &w), Some(4.0));
        let odd = rd("X", Kind::Int, 0.0, 0.0, 10.0, 4.0);
        assert_eq!(clamp_num(10.0, &odd), Some(8.0));
        let i = rd("X", Kind::Int, 0.0, 0.0, 10.0, 0.0);
        assert_eq!(clamp_num(3.4, &i), Some(3.0));
        assert_eq!(clamp_num(1.0, &rd("X", Kind::Float, 0.0, 5.0, 1.0, 0.0)), None);
        assert_eq!(clamp_num(0.37, &rd("G", Kind::Float, 0.0, 0.0, 4.0, 0.25)), Some(0.25));
    }

    #[test]
    fn fit_checks_writability_kind_and_entries() {
        let mut g = rd("Gain", Kind::Float, 0.0, 0.0, 48.0, 0.0);
        assert_eq!(fit(&g, &FVal::Num(60.0)), Ok(FVal::Num(48.0)));
        assert!(fit(&g, &FVal::text("x")).is_err());
        g.writable = false;
        assert!(fit(&g, &FVal::Num(1.0)).unwrap_err().contains("지금은 바꿀 수 없습니다"));
        let mut e = Reading { key: "ExposureAuto".into(), kind: Some(Kind::Enum), readable: true, writable: true, ..Reading::default() };
        e.entries = vec!["Off".into(), "Continuous".into()];
        assert_eq!(fit(&e, &FVal::text("Off")), Ok(FVal::text("Off")));
        assert!(fit(&e, &FVal::text("Once")).unwrap_err().contains("받지 않는"));
        let b = Reading { key: "ReverseX".into(), kind: Some(Kind::Bool), readable: true, writable: true, ..Reading::default() };
        assert_eq!(fit(&b, &FVal::Num(1.0)), Ok(FVal::Bool(true)));
        assert!(fit(&Reading::default(), &FVal::Num(1.0)).is_err(), "없는 기능");
    }

    #[test]
    fn long_frame_gaps_are_kept_under_the_read_budget() {
        let e = rd("ExposureTime", Kind::Float, 8000.0, 9.0, 1e7, 0.0);
        assert_eq!(fit(&e, &FVal::Num(1e7)), Ok(FVal::Num(EXPOSURE_MAX_US)));
        assert_eq!(fit(&e, &FVal::Num(8000.0)), Ok(FVal::Num(8000.0)));
        let up = rd("AutoExposureTimeUpperLimit", Kind::Float, 1e4, 9.0, 1e7, 0.0);
        assert_eq!(fit(&up, &FVal::Num(5e6)), Ok(FVal::Num(EXPOSURE_MAX_US)));
        let fps = rd("AcquisitionFrameRate", Kind::Float, 30.0, 0.01, 120.0, 0.0);
        assert_eq!(fit(&fps, &FVal::Num(0.05)), Ok(FVal::Num(FPS_MIN)));
        assert_eq!(fit(&fps, &FVal::Num(200.0)), Ok(FVal::Num(120.0)));
        assert_eq!(safe_range("Gain", 0.0, 48.0), (0.0, 48.0), "다른 기능은 그대로");
        assert_eq!(safe_range("ExposureTime", 9.0, 1000.0), (9.0, 1000.0), "좁은 범위는 그대로");
        let mut t = Tuning::default();
        t.set("AcquisitionFrameRateEnable", FVal::Bool(true));
        t.set("AcquisitionFrameRate", FVal::Num(0.01));
        assert_eq!(t.open_over().fps, Some(FPS_MIN));
    }

    #[test]
    fn saving_a_camera_snapshot_is_not_dirty() {
        let tu = Tuner::new(Tuning::default());
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, Instant::now());
        tu.set("Gamma", FVal::Num(0.7)).unwrap();
        tu.tick(&mut cam, Instant::now());
        assert!(!tu.saved());
        let mut snap = manual();
        snap.set("Gamma", FVal::Num(0.7));
        tu.set_active(snap.clone());
        assert!(tu.saved(), "저장한 뒤에는 저장한 값 그대로");
        assert!(tu.view(Instant::now()).dirty == false);
        assert!(dumps(&tu.record(None, None), 0).contains("\"saved\": true"));
        assert_eq!(tu.live(), snap);
    }

    #[test]
    fn log_slider_round_trips_and_spans_the_range() {
        let (lo, hi) = (9.0, 1e7);
        assert_eq!(log_pos(lo, lo, hi), 0.0);
        assert_eq!(log_pos(hi, lo, hi), 1.0);
        assert_eq!(log_pos(1.0, lo, hi), 0.0, "아래로 넘치면 0");
        assert_eq!(log_pos(1e9, lo, hi), 1.0);
        for v in [9.0, 10.0, 100.0, 8000.0, 33333.0, 1e6, 1e7] {
            let back = log_val(log_pos(v, lo, hi), lo, hi);
            assert!((back - v).abs() / v < 1e-9, "{v} → {back}");
        }
        assert!((log_val(0.5, 10.0, 1000.0) - 100.0).abs() < 1e-9);
        assert!(log_pos(0.0, 0.0, 48.0) == 0.0 && log_val(1.0, 0.0, 48.0) == 48.0);
        assert_eq!(log_val(f64::NAN, 9.0, 100.0), 9.0);
        assert_eq!(log_pos(5.0, 10.0, 10.0), 0.0, "범위가 없으면 0");
    }

    #[test]
    fn queue_coalesces_the_same_feature_and_keeps_plans() {
        let mut q = Queue::default();
        q.push("ExposureTime", FVal::Num(100.0));
        q.push("ExposureAuto", FVal::text("Off"));
        q.push("ExposureTime", FVal::Num(200.0));
        q.push("ExposureTime", FVal::Num(300.0));
        assert_eq!(q.0.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["ExposureAuto", "ExposureTime"], "자동을 끈 뒤에 마지막 값");
        assert_eq!(q.0[1].1, FVal::Num(300.0));
        let plan = vec![("AutoGainLowerLimit".to_string(), FVal::Num(1.0)), ("AutoGainUpperLimit".to_string(), FVal::Num(2.0)), ("AutoGainLowerLimit".to_string(), FVal::Num(1.0))];
        let mut q = Queue::default();
        q.push_plan(plan.clone());
        assert_eq!(q.len(), 3, "차례는 합치지 않는다");
        assert_eq!(q.take(2), plan[..2].to_vec());
        assert_eq!(q.take(5), plan[2..].to_vec());
        assert!(q.is_empty() && q.take(3).is_empty());
        let mut q = Queue::default();
        q.push_plan(plan);
        q.push("AutoGainLowerLimit", FVal::Num(5.0));
        assert_eq!(q.0.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["AutoGainUpperLimit", "AutoGainLowerLimit"]);
    }

    fn manual() -> Tuning {
        let mut t = Tuning { name: "밝은 조명".into(), values: vec![] };
        for (k, v) in [
            ("GainAuto", FVal::text("Continuous")),
            ("ExposureTime", FVal::Num(8000.0)),
            ("ExposureAuto", FVal::text("Off")),
            ("AutoGainUpperLimit", FVal::Num(12.0)),
            ("AutoGainLowerLimit", FVal::Num(1.0)),
            ("Gain", FVal::Num(3.0)),
            ("Gamma", FVal::Num(0.8)),
            ("BalanceWhiteAuto", FVal::text("Off")),
            ("BalanceRatio[Red]", FVal::Num(1.5)),
            ("AutoFunctionROIWidth[ROI1]", FVal::Num(800.0)),
            ("AutoFunctionROIOffsetX[ROI1]", FVal::Num(600.0)),
            ("Width", FVal::Num(1600.0)),
            ("Height", FVal::Num(1216.0)),
            ("PixelFormat", FVal::text("BayerRG8")),
            ("ReverseX", FVal::Bool(true)),
            ("AcquisitionFrameRateEnable", FVal::Bool(true)),
            ("AcquisitionFrameRate", FVal::Num(15.0)),
        ] {
            t.set(k, v);
        }
        t
    }

    #[test]
    fn tuning_keeps_whitelist_order_and_ignores_unknown() {
        let t = manual();
        let order: Vec<usize> = t.values.iter().map(|(k, _)| order_of(k).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "허용 목록 차례");
        let mut t2 = t.clone();
        t2.set("UserSetLoad", FVal::Bool(true));
        assert_eq!(t2, t, "허용 목록에 없는 것은 넣지 않는다");
        t2.set("Gamma", FVal::Num(1.2));
        assert_eq!(t2.num("Gamma"), Some(1.2));
        assert_eq!(t2.values.len(), t.values.len(), "있는 것은 바꾼다");
    }

    #[test]
    fn apply_plan_orders_modes_limits_and_values() {
        let plan = apply_plan(&manual());
        let keys: Vec<&str> = plan.iter().map(|(k, _)| k.as_str()).collect();
        let at = |k: &str| keys.iter().position(|x| *x == k).unwrap_or_else(|| panic!("{k} 없음: {keys:?}"));
        assert_eq!(keys[0], "ExposureAuto");
        assert_eq!(keys[1], "BalanceWhiteAuto");
        assert_eq!(*keys.last().unwrap(), "GainAuto");
        assert!(at("ExposureTime") > at("ExposureAuto") && at("BalanceRatio[Red]") > at("BalanceWhiteAuto"));
        assert!(!keys.contains(&"Gain"));
        let lims: Vec<usize> = keys.iter().enumerate().filter(|(_, k)| k.starts_with("AutoGain")).map(|(i, _)| i).collect();
        assert_eq!(lims.iter().map(|i| keys[*i]).collect::<Vec<_>>(), ["AutoGainLowerLimit", "AutoGainUpperLimit", "AutoGainLowerLimit"]);
        assert!(lims[2] < at("GainAuto"));
        let roi: Vec<(&str, FVal)> = plan.iter().filter(|(k, _)| k.starts_with("AutoFunctionROI")).map(|(k, v)| (k.as_str(), v.clone())).collect();
        assert_eq!(roi, vec![("AutoFunctionROIOffsetX[ROI1]", FVal::Num(0.0)), ("AutoFunctionROIWidth[ROI1]", FVal::Num(800.0)), ("AutoFunctionROIOffsetX[ROI1]", FVal::Num(600.0))]);
        assert!(!keys.contains(&"Width") && !keys.contains(&"Height") && !keys.contains(&"PixelFormat"));
        assert!(at("AcquisitionFrameRateEnable") < at("AcquisitionFrameRate"));
        assert!(at("Gamma") > at("ExposureTime") && at("ReverseX") > at("Gamma"));
        assert!(apply_plan(&Tuning::default()).is_empty());
    }

    #[test]
    fn open_over_takes_size_format_and_rate() {
        let o = manual().open_over();
        assert_eq!(o, OpenOver { size: Some((1600, 1216)), pixfmt: Some("BayerRG8".into()), fps: Some(15.0) });
        let mut t = manual();
        t.set("AcquisitionFrameRateEnable", FVal::Bool(false));
        t.set("Width", FVal::Num(1601.0));
        t.set("PixelFormat", FVal::text("RGB8"));
        assert_eq!(t.open_over(), OpenOver::default(), "홀수 크기, 보일 수 없는 형식, 제한 꺼짐");
        assert_eq!(Tuning::default().open_over(), OpenOver::default());
    }

    #[test]
    fn file_round_trips_exactly() {
        let t = manual();
        let text = t.to_text("2024-10-15T14:00:00");
        assert!(text.starts_with("{\n \"format\": \"screw-rs camera-tuning 1\",\n \"name\": \"밝은 조명\",\n \"saved_at\": \"2024-10-15T14:00:00\",\n \"values\": {\n  \"ExposureAuto\": \"Off\",\n  \"ExposureTime\": 8000.0,"), "{text}");
        assert!(text.contains("\"Width\": 1600,") && text.contains("\"AutoFunctionROIWidth[ROI1]\": 800,"), "정수 기능은 정수로");
        let (back, warn) = Tuning::from_text(&text).unwrap();
        assert_eq!(back, t);
        assert!(warn.is_empty(), "{warn:?}");
        assert_eq!(back.to_text("2024-10-15T14:00:00"), text, "다시 쓰면 같은 바이트");
    }

    #[test]
    fn hand_edited_files_are_checked() {
        let text = r#"{"name": "손", "values": {
            "ExposureTime": "빠르게", "Gain": 1e9, "Gamma": 1.1, "Nope": 3, "ExposureAuto": "Sometimes", "GainAuto": "Off",
            "Width": 1601, "Height": 1216, "PixelFormat": "RGB8", "OffsetX": 4, "ReverseX": 1, "AutoFunctionROIWidth[ROI1]": 10.5,
            "BslHue": -20, "AcquisitionFrameRate": NaN}}"#;
        let (t, warn) = Tuning::from_text(text).unwrap();
        assert_eq!(t.name, "손");
        assert_eq!(t.values, vec![("GainAuto".to_string(), FVal::text("Off")), ("Gamma".to_string(), FVal::Num(1.1)), ("BslHue".to_string(), FVal::Num(-20.0))]);
        let all = warn.join("\n");
        for w in ["노출 시간", "게인 (Gain)", "모르는 기능은 뺐습니다: Nope", "노출 자동", "화소 형식", "읽기만 하는 기능은 뺐습니다: OffsetX", "좌우 뒤집기", "정수가 아닙니다", "초당 장수", "사진 크기 1601x1216"] {
            assert!(all.contains(w), "{w} 알림이 없음: {all}");
        }
        let (t, warn) = Tuning::from_text(r#"{"values": {"Width": 1600}}"#).unwrap();
        assert!(t.is_empty() && warn[0].contains("같이"));
        assert!(Tuning::from_text(r#"{"format": "other 9"}"#).unwrap_err().contains("형식이 다릅니다"));
        assert!(Tuning::from_text("[1]").is_err());
        assert!(Tuning::from_text(r#"{"values": [1]}"#).is_err());
        assert!(Tuning::from_text("{\n\"values\": {,}").unwrap_err().contains("2번째 줄"));
        assert_eq!(Tuning::from_text("{}").unwrap(), (Tuning::default(), vec![]));
    }

    #[test]
    fn parse_set_checks_key_and_kind() {
        let j = |t: &str| parse_json(t).unwrap();
        assert_eq!(parse_set(&j(r#"{"key": "Gain", "value": 3}"#)), Ok(("Gain".into(), FVal::Num(3.0))));
        assert_eq!(parse_set(&j(r#"{"key": "ExposureAuto", "value": "Off"}"#)), Ok(("ExposureAuto".into(), FVal::text("Off"))));
        assert_eq!(parse_set(&j(r#"{"key": "ReverseY", "value": true}"#)), Ok(("ReverseY".into(), FVal::Bool(true))));
        assert!(parse_set(&j(r#"{"key": "ExposureAuto", "value": "Maybe"}"#)).is_err());
        assert!(parse_set(&j(r#"{"key": "UserSetLoad", "value": true}"#)).is_err());
        assert!(parse_set(&j(r#"{"key": "OffsetX", "value": 2}"#)).is_err());
        assert!(parse_set(&j(r#"{"key": "Gain", "value": "3"}"#)).is_err());
        assert!(parse_set(&j(r#"{"key": "Gain", "value": NaN}"#)).is_err());
        assert!(parse_set(&j(r#"{"value": 1}"#)).is_err());
    }

    #[test]
    fn names_lists_and_backups() {
        assert_eq!(valid_name("  밝은 조명 "), Ok("밝은 조명".into()));
        for bad in ["", "   ", "a/b", "a\\b", ".숨김", "백업", "줄\n바꿈", &"가".repeat(41)] {
            assert!(valid_name(bad).is_err(), "{bad:?}");
        }
        assert!(valid_name(&"가".repeat(40)).is_ok());
        assert_eq!(list_names(vec!["b.json".into(), "a.json".into(), "x.json.tmp".into(), ".h.json".into(), "백업".into(), ".json".into()]), ["a", "b"]);
        assert_eq!(backup_name("설정", "20241015_140000"), "설정-20241015_140000.json");
    }

    fn reading_of(key: &str, f: &FVal) -> Reading {
        match f {
            FVal::Text(s) => Reading { key: key.into(), kind: Some(Kind::Enum), readable: true, writable: true, text: Some(s.clone()), entries: vec![s.clone()], ..Reading::default() },
            FVal::Bool(b) => Reading { key: key.into(), kind: Some(Kind::Bool), readable: true, writable: true, value: Some(if *b { 1.0 } else { 0.0 }), ..Reading::default() },
            FVal::Num(x) => rd(key, Kind::Float, *x, -1e9, 1e9, 0.0),
        }
    }

    #[test]
    fn snapshot_and_factory_from_readings() {
        let t = manual();
        let mut rs: Vec<Reading> = t.values.iter().map(|(k, v)| reading_of(k, v)).collect();
        rs.push(reading_of("OffsetX", &FVal::Num(232.0)));
        rs.push(Reading { key: "Gain".into(), kind: Some(Kind::Float), readable: false, ..Reading::default() });
        rs.push(reading_of("AutoTargetBrightness", &FVal::Num(0.3)));
        let s = snapshot(&rs, "찍은 값");
        assert_eq!(s.name, "찍은 값");
        assert!(s.get("OffsetX").is_none(), "읽기만 하는 것은 저장하지 않는다");
        assert_eq!(s.get("Gain"), Some(&FVal::Num(3.0)), "읽을 수 없는 것은 빼고 앞서 읽은 것만 (여기서는 manual 의 값)");
        assert_eq!(s.num("AutoTargetBrightness"), Some(0.3));
        let s2 = snapshot(&[reading_of("PixelFormat", &FVal::text("RGB8"))], "");
        assert!(s2.is_empty());
        let f = factory(&rs);
        assert_eq!(f.text("ExposureAuto"), Some("Continuous"));
        assert_eq!(f.num("Gamma"), Some(1.0));
        assert_eq!(f.num("AutoGainUpperLimit"), Some(12.0), "자동 한도는 처음 연 때의 값");
        assert_eq!(f.num("AutoTargetBrightness"), Some(0.3));
        assert!(f.get("Width").is_none() && f.get("PixelFormat").is_none() && f.get("ExposureTime").is_none(), "크기, 형식, 손 값은 넣지 않는다");
        assert_eq!(f.open_over(), OpenOver::default());
    }

    #[test]
    fn record_and_texts() {
        let j = record_json(&manual(), false, Some(8000.0), None);
        let text = dumps(&j, 0);
        assert!(text.contains("\"name\": \"밝은 조명\"") && text.contains("\"saved\": false") && text.contains("\"gain_db\": null") && text.contains("\"exposure_us\": 8000.0"), "{text}");
        let f = feature("ExposureTime").unwrap();
        assert_eq!(value_text(f, &FVal::Num(8000.0)), "8.00 ms");
        assert_eq!(value_text(f, &FVal::Num(500.0)), "500 µs");
        assert_eq!(value_text(feature("Gain").unwrap(), &FVal::Num(3.25)), "3.2 dB");
        assert_eq!(value_text(feature("Width").unwrap(), &FVal::Num(1600.0)), "1600 px");
        assert_eq!(value_text(feature("Gamma").unwrap(), &FVal::Num(0.8)), "0.800");
        assert_eq!(value_text(feature("ExposureAuto").unwrap(), &FVal::text("Continuous")), "계속");
        assert_eq!(value_text(feature("ReverseX").unwrap(), &FVal::Bool(false)), "끔");
    }

    #[test]
    fn tone_counts_bins_and_clipped() {
        let mut img = Image { w: 8, h: 4, bgr: vec![0; 8 * 4 * 3] };
        for b in img.bgr[..8 * 2 * 3].iter_mut() {
            *b = 255;
        }
        let t = tone(&img).unwrap();
        assert_eq!(t.samples, 32);
        assert_eq!((t.hist[0], t.hist[HIST_BINS - 1]), (16, 16));
        assert_eq!(t.clipped, 50.0);
        let red = Image { w: 2, h: 1, bgr: vec![0, 0, 255, 10, 10, 10] };
        assert_eq!(tone(&red).unwrap().clipped, 50.0);
        assert!(tone(&Image { w: 0, h: 0, bgr: vec![] }).is_none());
        assert!(tone(&Image { w: 4, h: 4, bgr: vec![0; 3] }).is_none());
    }

    #[derive(Default)]
    struct FakeCam {
        vals: HashMap<String, Reading>,
        selected: HashMap<String, String>,
        locked: Vec<String>,
        log: Vec<String>,
        reads: usize,
        read_names: Vec<String>,
    }

    impl FakeCam {
        fn new() -> FakeCam {
            let mut c = FakeCam::default();
            let mut put = |r: Reading| {
                c.vals.insert(r.key.clone(), r);
            };
            put(rd("ExposureTime", Kind::Float, 5000.0, 9.0, 1e6, 0.0));
            put(rd("Gain", Kind::Float, 0.0, 0.0, 48.0, 0.0));
            put(rd("Gamma", Kind::Float, 1.0, 0.0, 3.99998, 0.0));
            put(rd("Width", Kind::Int, 1600.0, 64.0, 2064.0, 2.0));
            for roi in ["ROI1", "ROI2"] {
                put(rd(&format!("AutoFunctionROIWidth[{roi}]"), Kind::Int, 2064.0, 4.0, 2064.0, 4.0));
            }
            for (k, v) in [("ExposureAuto", "Continuous"), ("GainAuto", "Continuous")] {
                put(Reading { key: k.into(), kind: Some(Kind::Enum), readable: true, writable: true, text: Some(v.into()), entries: AUTO_MODES.iter().map(|s| s.to_string()).collect(), ..Reading::default() });
            }
            c
        }
        fn slot(&self, name: &str) -> String {
            match selector_of(name).and_then(|s| self.selected.get(s)) {
                Some(sel) => format!("{name}[{sel}]"),
                None => name.to_string(),
            }
        }
        fn val(&self, key: &str) -> Option<f64> {
            self.vals.get(key).and_then(|r| r.value)
        }
    }

    impl Knobs for FakeCam {
        fn knob_read(&mut self, name: &str) -> Option<Reading> {
            self.reads += 1;
            self.read_names.push(name.to_string());
            let mut r = self.vals.get(&self.slot(name)).cloned()?;
            let auto = match name {
                "ExposureTime" => self.vals.get("ExposureAuto"),
                "Gain" => self.vals.get("GainAuto"),
                _ => None,
            };
            if auto.is_some_and(|a| a.text.as_deref() != Some("Off")) {
                r.writable = false;
            }
            if self.locked.iter().any(|l| l == name) {
                r.writable = false;
            }
            Some(r)
        }
        fn knob_write(&mut self, name: &str, v: &FVal) -> Result<(), String> {
            self.log.push(format!("{name}={v:?}"));
            if name.ends_with("Selector") {
                self.selected.insert(name.to_string(), v.as_text().unwrap_or("").to_string());
                return Ok(());
            }
            let key = self.slot(name);
            let r = self.vals.get_mut(&key).ok_or("없는 기능")?;
            match v {
                FVal::Text(t) => r.text = Some(t.clone()),
                other => r.value = other.num(),
            }
            Ok(())
        }
    }

    #[test]
    fn tuner_writes_between_frames_with_coalescing_and_clamp() {
        let t0 = Instant::now();
        let tu = Tuner::new(Tuning::default());
        let mut cam = FakeCam::new();
        assert!(tu.opened(&mut cam, t0).is_empty());
        for v in [100.0, 200.0, 300.0] {
            tu.set("ExposureTime", FVal::Num(v)).unwrap();
        }
        tu.set("ExposureAuto", FVal::text("Off")).unwrap();
        tu.set("ExposureTime", FVal::Num(5e6)).unwrap();
        tu.set("Gamma", FVal::Num(0.7)).unwrap();
        tu.set("Gain", FVal::Num(10.0)).unwrap();
        tu.set("AutoFunctionROIWidth[ROI2]", FVal::Num(1001.0)).unwrap();
        assert_eq!(tu.view(t0).pending, 5, "노출 값은 하나로 합쳤다");
        cam.log.clear();
        assert_eq!(tu.tick(&mut cam, t0), Tick::Go);
        assert_eq!(tu.view(t0).pending, 2);
        assert_eq!(cam.val("ExposureTime"), Some(1e6), "자동을 끈 뒤 카메라 범위로 맞춰 걸었다");
        assert_eq!(cam.val("Gamma"), Some(0.7));
        tu.tick(&mut cam, t0);
        let v = tu.view(t0);
        assert_eq!(v.pending, 0);
        assert!(v.notes.iter().any(|n| n.starts_with("게인: 지금은 바꿀 수 없습니다")), "{:?}", v.notes);
        assert_eq!(cam.val("AutoFunctionROIWidth[ROI2]"), Some(1000.0));
        assert_eq!(cam.val("AutoFunctionROIWidth[ROI1]"), Some(2064.0), "ROI1 은 그대로");
        assert_eq!(v.live.num("ExposureTime"), Some(1e6));
        assert!(v.dirty && !tu.saved());
        assert!(v.live.get("Gain").is_none(), "못 건 값은 넣지 않는다");
    }

    #[test]
    fn tuner_reads_only_while_watched_and_in_slices() {
        let t0 = Instant::now();
        let tu = Tuner::new(Tuning::default());
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, t0);
        cam.log.clear();
        cam.reads = 0;
        for _ in 0..10 {
            tu.tick(&mut cam, t0);
        }
        assert!(cam.log.is_empty() && cam.reads == 0, "{:?}", cam.log);
        let _ = tu.view(t0);
        let ticks = FEATURES.len().div_ceil(READS_PER_TICK);
        for i in 0..ticks {
            assert!(tu.view(t0).readings.is_empty() || i == 0, "다 읽기 전에는 앞 값을 그대로 둔다");
            tu.tick(&mut cam, t0);
        }
        let v = tu.view(t0);
        assert_eq!(v.read_age, Some(Duration::ZERO));
        assert_eq!(v.reading("Gamma").and_then(|r| r.value), Some(1.0));
        assert_eq!(v.reading("AutoFunctionROIWidth[ROI2]").map(|r| r.key.as_str()), Some("AutoFunctionROIWidth[ROI2]"));
        cam.reads = 0;
        tu.tick(&mut cam, t0 + Duration::from_millis(500));
        assert_eq!(cam.reads, 0);
        tu.tick(&mut cam, t0 + READ_EVERY);
        assert_eq!(cam.reads, READS_PER_TICK, "한 화면 사이에 READS_PER_TICK 개");
        cam.log.clear();
        cam.reads = 0;
        let late = t0 + WATCH_FOR + Duration::from_secs(5);
        for _ in 0..10 {
            tu.tick(&mut cam, late);
        }
        assert!(cam.log.is_empty() && cam.reads == 0);
    }

    #[test]
    fn tuner_applies_the_saved_tuning_on_open_in_order() {
        let mut t = Tuning { name: "저장".into(), values: vec![] };
        t.set("ExposureAuto", FVal::text("Off"));
        t.set("ExposureTime", FVal::Num(8000.0));
        t.set("Gamma", FVal::Num(2.0));
        t.set("Width", FVal::Num(1600.0));
        t.set("Height", FVal::Num(1216.0));
        let tu = Tuner::new(t);
        assert_eq!(tu.open_over().size, Some((1600, 1216)), "크기는 열 때");
        let mut cam = FakeCam::new();
        cam.locked.push("Gamma".into());
        let errs = tu.opened(&mut cam, Instant::now());
        assert_eq!(cam.vals["ExposureAuto"].text.as_deref(), Some("Off"));
        assert_eq!(cam.val("ExposureTime"), Some(8000.0), "자동을 끈 뒤에 손 값");
        assert_eq!(errs, ["감마: 지금은 바꿀 수 없습니다 (자동이 켜져 있거나 받는 중에는 막힌 값)"]);
        let writes: Vec<&str> = cam.log.iter().filter(|l| !l.contains("Selector")).map(String::as_str).collect();
        let pos = |p: &str| writes.iter().position(|w| w.starts_with(p)).unwrap();
        assert!(pos("ExposureAuto") < pos("ExposureTime"));
        assert!(!writes.iter().any(|w| w.starts_with("Width")), "크기는 받는 중에 걸지 않는다");
        assert!(tu.saved(), "열 때 건 값은 저장한 값 그대로다 (못 건 감마는 저장한 값을 그대로 든다)");
    }

    #[test]
    fn tuner_reopens_for_size_and_falls_back_when_refused() {
        let t0 = Instant::now();
        let tu = Tuner::new(Tuning::default());
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, t0);
        assert!(tu.size(1601, 1216).is_err());
        tu.size(1280, 960).unwrap();
        assert!(tu.view(t0).reopening);
        assert_eq!(tu.tick(&mut cam, t0), Tick::Reopen);
        assert_eq!(tu.open_over().size, Some((1280, 960)));
        let msg = tu.open_failed().expect("튜닝 화면의 다시 열기");
        assert!(msg.contains("앞 값으로"));
        assert_eq!(tu.open_over(), OpenOver::default());
        assert!(tu.live().get("Width").is_none());
        assert_eq!(tu.open_failed(), None, "앞 값으로도 못 열면 늘 하던 대로 센다");
        assert_eq!(tu.open_failed(), None);
        tu.opened(&mut cam, t0);
        tu.size(1280, 960).unwrap();
        assert_eq!(tu.tick(&mut cam, t0), Tick::Reopen);
        tu.opened(&mut cam, t0);
        tu.size(1280, 960).unwrap();
        assert_eq!(tu.tick(&mut cam, t0), Tick::Go, "바뀐 것이 없다");
        assert_eq!(tu.open_failed(), None);
        tu.set("PixelFormat", FVal::text("Mono8")).unwrap();
        assert_eq!(tu.tick(&mut cam, t0), Tick::Reopen);
        assert_eq!(tu.open_over().pixfmt.as_deref(), Some("Mono8"));
        assert!(tu.set("OffsetX", FVal::Num(0.0)).is_err(), "읽기만");
        assert!(tu.set("Gain", FVal::text("x")).is_err(), "종류가 틀림");
        assert!(tu.set("TriggerMode", FVal::text("On")).is_err(), "허용 목록 밖");
    }

    #[test]
    fn tuner_apply_and_reset_and_save_state() {
        let t0 = Instant::now();
        let tu = Tuner::new(Tuning::default());
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, t0);
        let t = manual();
        tu.apply(&t);
        assert_eq!(tu.tick(&mut cam, t0), Tick::Reopen);
        assert_eq!(tu.open_over(), t.open_over());
        assert_eq!(tu.live().name, "밝은 조명");
        tu.opened(&mut cam, t0);
        for _ in 0..20 {
            tu.tick(&mut cam, t0);
        }
        assert_eq!(cam.val("ExposureTime"), Some(8000.0));
        assert_eq!(cam.vals["ExposureAuto"].text.as_deref(), Some("Off"));
        let live = tu.live();
        tu.set_active(live.clone());
        assert!(tu.saved());
        assert_eq!(tu.active(), live);
        tu.reset();
        assert_eq!(tu.tick(&mut cam, t0), Tick::Reopen);
        assert_eq!(tu.open_over(), OpenOver::default());
        tu.opened(&mut cam, t0);
        for _ in 0..20 {
            tu.tick(&mut cam, t0);
        }
        assert_eq!(cam.vals["ExposureAuto"].text.as_deref(), Some("Continuous"));
        assert_eq!(tu.live().name, "");
        assert!(!tu.saved());
        let rec = dumps(&tu.record(Some(1.0), Some(2.0)), 0);
        assert!(rec.contains("\"saved\": false"), "{rec}");
    }

    #[test]
    fn fresh_waits_for_a_full_read() {
        let tu = std::sync::Arc::new(Tuner::new(Tuning::default()));
        assert_eq!(tu.fresh(Duration::from_millis(30)), None, "카메라 스레드가 읽지 않으면 None");
        let tu2 = tu.clone();
        let h = std::thread::spawn(move || {
            let mut cam = FakeCam::new();
            let t0 = Instant::now();
            for _ in 0..200 {
                tu2.tick(&mut cam, t0);
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let got = tu.fresh(Duration::from_secs(5)).expect("다 읽음");
        assert!(got.iter().any(|r| r.key == "Gamma"));
        h.join().unwrap();
    }

    #[test]
    fn probe_waits_for_the_camera_thread_and_reports_refusals() {
        let tu = std::sync::Arc::new(Tuner::new(Tuning::default()));
        let t0 = Instant::now();
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, t0);
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (t2, s2) = (tu.clone(), stop.clone());
        let h = std::thread::spawn(move || {
            let mut cam = cam;
            while !s2.load(Ordering::SeqCst) {
                t2.tick(&mut cam, Instant::now());
                std::thread::sleep(Duration::from_millis(2));
            }
            cam
        });
        let cmds = crate::tuning_search::combo_cmds(&crate::tuning_search::Combo { exposure_us: 2e7, gain_db: 3.0, gamma: 0.8 }, true);
        let got = tu.probe(cmds, Duration::from_secs(5)).expect("다 걸었다");
        let keys: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["ExposureAuto", "GainAuto", "ExposureTime", "Gain", "Gamma"], "두 화면 사이에 걸쳐 차례대로");
        assert_eq!(got[2].1, FVal::Num(1e6), "카메라 범위로 맞춘 값을 돌려준다");
        let e = tu.probe(vec![("GainAuto".into(), FVal::text("Continuous")), ("Gain".into(), FVal::Num(1.0))], Duration::from_secs(5)).unwrap_err();
        assert!(matches!(&e, RigError::Refused(t) if t.starts_with("게인: 지금은 바꿀 수 없습니다")), "{e:?}");
        stop.store(true, Ordering::SeqCst);
        let cam = h.join().unwrap();
        assert_eq!(cam.val("Gamma"), Some(0.8));
        let e = tu.probe(vec![("Gamma".into(), FVal::Num(1.0))], Duration::from_millis(30)).unwrap_err();
        assert!(matches!(e, RigError::Stop(_)));
        assert_eq!(tu.view(Instant::now()).pending, 0);
    }

    #[test]
    fn search_flags_view_and_restored_live() {
        let mut saved = Tuning { name: "저장".into(), values: vec![] };
        saved.set("Gamma", FVal::Num(1.0));
        let tu = Tuner::new(saved.clone());
        assert!(!tu.searching() && !tu.view(Instant::now()).can_change(), "열리기 전에는 바꿀 수 없다");
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, Instant::now());
        assert!(tu.view(Instant::now()).can_change());
        assert!(tu.search_begin());
        assert!(!tu.search_begin(), "두 번 시작하지 않는다");
        assert!(tu.searching() && !tu.view(Instant::now()).can_change());
        tu.search_cancel();
        assert!(tu.search_cancelled());
        tu.put_search(Progress::new(3, Duration::from_secs(1), Instant::now()));
        assert_eq!(tu.view(Instant::now()).search.map(|p| p.total), Some(3));
        tu.set("Gamma", FVal::Num(0.6)).unwrap();
        tu.tick(&mut cam, Instant::now());
        assert!(!tu.saved());
        tu.restore_live(saved);
        assert!(tu.saved());
        tu.search_end();
        assert!(!tu.searching());
        assert!(tu.search_begin() && !tu.search_cancelled(), "새로 시작하면 멈춤 청을 지운다");
        assert_eq!(tu.model_ms(), None);
        tu.note_model_ms(f64::NAN);
        tu.note_model_ms(-1.0);
        assert_eq!(tu.model_ms(), None);
        tu.note_model_ms(231.5);
        assert_eq!(tu.model_ms(), Some(231.5));
    }

    #[test]
    fn fit_flags_share_the_search_flag_and_settle_waits_for_the_queue() {
        let tu = std::sync::Arc::new(Tuner::new(Tuning::default()));
        assert_eq!(tu.opens(), 0);
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, Instant::now());
        assert_eq!(tu.opens(), 1);
        assert!(tu.fit_begin());
        assert!(tu.fitting() && tu.searching());
        assert!(!tu.fit_begin() && !tu.search_begin(), "도는 중에는 둘 다 시작하지 않는다");
        let v = tu.view(Instant::now());
        assert!(v.fitting && v.searching && !v.can_change() && v.fit.is_none());
        tu.search_cancel();
        assert!(tu.search_cancelled());
        tu.put_fit(crate::tuning_fit::Progress::new(Instant::now()));
        assert_eq!(tu.view(Instant::now()).fit.map(|p| p.total), Some(crate::tuning_fit::steps_total(false)));
        tu.fit_end();
        assert!(!tu.fitting() && !tu.searching());
        assert!(tu.search_begin());
        assert!(!tu.fit_begin() && !tu.fitting());
        tu.search_end();
        assert!(tu.fit_begin() && !tu.search_cancelled(), "새로 시작하면 멈춤 청을 지운다");
        tu.fit_end();
        assert!(tu.settle(Duration::from_millis(1)));
        tu.set("Gamma", FVal::Num(0.7)).unwrap();
        assert!(!tu.settle(Duration::from_millis(20)));
        assert_eq!(tu.view(Instant::now()).pending, 1);
        let t2 = tu.clone();
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            t2.tick(&mut cam, Instant::now());
            cam
        });
        assert!(tu.settle(Duration::from_secs(5)));
        let cam = h.join().unwrap();
        assert_eq!(cam.val("Gamma"), Some(0.7));
        let mut cam = cam;
        tu.closed();
        tu.opened(&mut cam, Instant::now());
        assert_eq!(tu.opens(), 2);
    }

    struct SlowCam(FakeCam, Duration);

    impl Knobs for SlowCam {
        fn knob_read(&mut self, name: &str) -> Option<Reading> {
            self.0.knob_read(name)
        }
        fn knob_write(&mut self, name: &str, v: &FVal) -> Result<(), String> {
            std::thread::sleep(self.1);
            self.0.knob_write(name, v)
        }
    }

    #[test]
    fn a_new_probe_does_not_take_the_results_of_commands_still_being_written() {
        let tu = std::sync::Arc::new(Tuner::new(Tuning::default()));
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, Instant::now());
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (t2, s2) = (tu.clone(), stop.clone());
        let h = std::thread::spawn(move || {
            let mut cam = SlowCam(cam, Duration::from_millis(300));
            while !s2.load(Ordering::SeqCst) {
                t2.tick(&mut cam, Instant::now());
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let e = tu.probe(vec![("ExposureAuto".into(), FVal::text("Off"))], Duration::from_millis(60)).unwrap_err();
        assert!(matches!(e, RigError::Stop(_)));
        let got = tu.probe(vec![("Gamma".into(), FVal::Num(0.6))], Duration::from_secs(5)).expect("다 걸었다");
        assert_eq!(got, vec![("Gamma".to_string(), FVal::Num(0.6))]);
        stop.store(true, Ordering::SeqCst);
        h.join().unwrap();
    }

    #[test]
    fn search_restore_keeps_the_old_values_queued_while_the_camera_is_gone() {
        let tu = Tuner::new(Tuning::default());
        let now = Instant::now();
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, now);
        let combo = crate::tuning_search::Combo { exposure_us: 20_000.0, gain_db: 12.0, gamma: 0.6 };
        tu.apply(&crate::tuning_search::applied(&Tuning::default(), &combo));
        while tu.view(now).pending > 0 {
            tu.tick(&mut cam, now);
        }
        assert_eq!((cam.val("ExposureTime"), cam.val("Gamma")), (Some(20_000.0), Some(0.6)));
        let mut before = Tuning::default();
        before.set("ExposureAuto", FVal::text("Off"));
        before.set("ExposureTime", FVal::Num(7000.0));
        before.set("GainAuto", FVal::text("Continuous"));
        before.set("Gamma", FVal::Num(1.0));
        let live_before = Tuning { name: "앞".into(), values: vec![] };
        let e = tu.search_restore(&before, live_before.clone(), Duration::from_millis(30)).unwrap_err();
        assert!(e.contains("다시 화면을 보내면"), "{e}");
        assert_eq!(tu.live(), live_before);
        assert_eq!(tu.view(now).pending, apply_plan(&before).len());
        tu.opened(&mut cam, now);
        while tu.view(now).pending > 0 {
            tu.tick(&mut cam, now);
        }
        assert_eq!((cam.val("ExposureTime"), cam.val("Gamma")), (Some(7000.0), Some(1.0)));
        assert_eq!(cam.vals["GainAuto"].text.as_deref(), Some("Continuous"));
    }

    #[test]
    fn a_read_pass_keeps_a_value_written_during_it() {
        let t0 = Instant::now();
        let tu = Tuner::new(Tuning::default());
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, t0);
        tu.set("GainAuto", FVal::text("Off")).unwrap();
        tu.tick(&mut cam, t0);
        let _ = tu.view(t0);
        tu.tick(&mut cam, t0);
        assert!(tu.view(t0).read_age.is_none() && tu.view(t0).reading("Gain").is_none(), "읽기의 첫 걸음: 아직 다 읽지 않았다");
        tu.set("Gain", FVal::Num(10.0)).unwrap();
        let ticks = FEATURES.len().div_ceil(READS_PER_TICK);
        for _ in 1..ticks {
            tu.tick(&mut cam, t0);
        }
        let v = tu.view(t0);
        assert_eq!(v.read_age, Some(Duration::ZERO), "읽기가 끝났다");
        assert_eq!(cam.val("Gain"), Some(10.0));
        assert_eq!(v.reading("Gain").and_then(|r| r.value), Some(10.0), "읽는 중에 쓴 값이 남는다");
        assert_eq!(snapshot(&v.readings, "").num("Gain"), Some(10.0));
    }

    #[test]
    fn the_one_screen_reads_only_its_rows_every_two_seconds() {
        let t0 = Instant::now();
        let tu = Tuner::new(Tuning::default());
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, t0);
        cam.reads = 0;
        cam.read_names.clear();
        let v = tu.view_rows(t0);
        assert!(v.readings.is_empty() && v.connected);
        assert!(!tu.watching(t0), "밝기 막대그림은 측정하지 않는다 (옛 화면이 열려 있을 때만)");
        let ticks = ROW_KEYS.len().div_ceil(READS_PER_TICK);
        for _ in 0..ticks {
            tu.tick(&mut cam, t0);
        }
        let want: Vec<&str> = ROW_KEYS.iter().map(|k| split_key(k).0).collect();
        assert_eq!(cam.read_names, want);
        assert_eq!(cam.reads, 20);
        let v = tu.view_rows(t0);
        assert_eq!(v.read_age, Some(Duration::ZERO));
        assert_eq!(v.reading("Gamma").and_then(|r| r.value), Some(1.0));
        assert!(v.reading("AutoFunctionROIWidth[ROI2]").is_none(), "줄에 없는 기능은 읽지 않았다");
        cam.reads = 0;
        tu.set("Gamma", FVal::Num(0.7)).unwrap();
        tu.tick(&mut cam, t0 + Duration::from_millis(500));
        assert_eq!(cam.reads, 2, "쓰기 앞의 범위 읽기와 쓴 뒤의 읽기");
        assert_eq!(tu.view_rows(t0 + Duration::from_millis(500)).reading("Gamma").and_then(|r| r.value), Some(0.7));
        cam.reads = 0;
        tu.tick(&mut cam, t0 + Duration::from_millis(1900));
        assert_eq!(cam.reads, 0);
        tu.tick(&mut cam, t0 + ROWS_EVERY);
        assert_eq!(cam.reads, READS_PER_TICK);
        cam.reads = 0;
        let late = t0 + ROWS_EVERY + WATCH_FOR + Duration::from_secs(5);
        for _ in 0..10 {
            tu.tick(&mut cam, late);
        }
        assert_eq!(cam.reads, 0);
        let _ = (tu.view(late), tu.view_rows(late));
        cam.read_names.clear();
        for _ in 0..FEATURES.len().div_ceil(READS_PER_TICK) {
            tu.tick(&mut cam, late);
        }
        assert_eq!(cam.read_names.len(), FEATURES.len());
        assert!(tu.view(late).reading("AutoFunctionROIWidth[ROI2]").is_some());
        let later = late + WATCH_FOR + Duration::from_secs(1);
        let _ = tu.view_rows(later);
        for _ in 0..ticks {
            tu.tick(&mut cam, later);
        }
        let v = tu.view_rows(later);
        assert!(v.reading("AutoFunctionROIWidth[ROI2]").is_some() && v.reading("Gamma").and_then(|r| r.value) == Some(0.7));
        assert_eq!(v.readings.iter().filter(|r| r.key == "Gamma").count(), 1);
    }

    #[test]
    fn saving_still_reads_everything_while_the_one_screen_is_open() {
        let tu = std::sync::Arc::new(Tuner::new(Tuning::default()));
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (t2, s2) = (tu.clone(), stop.clone());
        let h = std::thread::spawn(move || {
            let mut cam = FakeCam::new();
            while !s2.load(Ordering::SeqCst) {
                let now = Instant::now();
                let _ = t2.view_rows(now);
                t2.tick(&mut cam, now);
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let got = tu.fresh(Duration::from_secs(5)).expect("다 읽음");
        stop.store(true, Ordering::SeqCst);
        h.join().unwrap();
        assert!(got.iter().any(|r| r.key == "AutoFunctionROIWidth[ROI2]") && got.iter().any(|r| r.key == "Gamma"));
    }

    #[test]
    fn row_keys_are_whitelisted_in_whitelist_order() {
        let at: Vec<usize> = ROW_KEYS.iter().map(|k| order_of(k).unwrap_or_else(|| panic!("{k}"))).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "허용 목록의 차례, 겹치지 않는다");
        assert!(ROW_KEYS.iter().all(|k| feature(k).is_some_and(|f| f.when != When::Read)));
        assert!(BAR_KEYS.iter().all(|k| ROW_KEYS.contains(k) && feature(k).is_some_and(|f| matches!(f.kind, Kind::Float | Kind::Int))));
    }

    #[test]
    fn revert_plan_writes_only_what_differs() {
        let mut active = manual();
        active.set("GainAuto", FVal::text("Off"));
        active.set("BslSaturation", FVal::Num(1.0));
        assert!(revert_plan(&active, &active).is_empty());
        let mut live = active.clone();
        live.set("Gain", FVal::Num(8.0));
        assert_eq!(revert_plan(&live, &active), vec![("Gain".to_string(), active.get("Gain").cloned().unwrap())]);
        live.set("BslSaturation", FVal::Num(1.5));
        live.set("Gamma", FVal::Num(1.2));
        let keys: Vec<String> = revert_plan(&live, &active).into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, ["Gain", "Gamma", "BslSaturation"]);
        let mut t = active.clone();
        for roi in ["ROI1", "ROI2"] {
            for n in ["Width", "Height"] {
                t.set(&format!("AutoFunctionROI{n}[{roi}]"), FVal::Num(1024.0));
            }
            for n in ["OffsetX", "OffsetY"] {
                t.set(&format!("AutoFunctionROI{n}[{roi}]"), FVal::Num(8.0));
            }
        }
        assert!(apply_plan(&t).iter().any(|(k, v)| k.contains("Offset") && *v == FVal::Num(0.0)), "다 거는 차례에는 그 걸음이 있다 (되돌리기 undo 는 이것을 쓴다)");
        let mut live = t.clone();
        live.set("Gain", FVal::Num(8.0));
        let plan = revert_plan(&live, &t);
        assert_eq!(plan.len(), 1);
        assert!(!plan.iter().any(|(k, _)| k.contains("Offset")));
        let mut auto = active.clone();
        auto.set("ExposureAuto", FVal::text("Continuous"));
        let mut live = auto.clone();
        live.set("ExposureAuto", FVal::text("Off"));
        live.set("ExposureTime", FVal::Num(20_000.0));
        assert_eq!(revert_plan(&live, &auto), vec![("ExposureAuto".to_string(), FVal::text("Continuous"))]);
    }

    #[test]
    fn tuner_revert_puts_back_only_the_changed_value_and_is_saved_at_once() {
        let t0 = Instant::now();
        let mut saved = Tuning { name: "저장".into(), values: vec![] };
        saved.set("ExposureAuto", FVal::text("Off"));
        saved.set("ExposureTime", FVal::Num(5000.0));
        saved.set("GainAuto", FVal::text("Off"));
        saved.set("Gain", FVal::Num(6.0));
        saved.set("Gamma", FVal::Num(0.8));
        let tu = Tuner::new(saved.clone());
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, t0);
        assert!(tu.saved() && tu.connected());
        tu.set("Gain", FVal::Num(9.0)).unwrap();
        tu.tick(&mut cam, t0);
        assert!(!tu.saved() && cam.val("Gain") == Some(9.0));
        tu.set("Gamma", FVal::Num(1.5)).unwrap();
        cam.log.clear();
        assert_eq!(tu.revert(), 1);
        let v = tu.view_rows(t0);
        assert!(!v.dirty && v.pending == 1 && tu.saved(), "지금 건 튜닝은 바로 저장한 튜닝이다");
        tu.tick(&mut cam, t0);
        let wrote: Vec<&String> = cam.log.iter().filter(|l| !l.contains("Selector")).collect();
        assert_eq!(wrote, ["Gain=Num(6.0)"], "{:?}", cam.log);
        assert_eq!((cam.val("Gain"), cam.val("Gamma")), (Some(6.0), Some(0.8)));
        let v = tu.view_rows(t0);
        assert!(!v.dirty && v.pending == 0 && !v.reopening);
        assert_eq!(tu.revert(), 0);
    }

    struct Peek<'a>(FakeCam, &'a Tuner, Vec<usize>);

    impl Knobs for Peek<'_> {
        fn knob_read(&mut self, name: &str) -> Option<Reading> {
            self.0.knob_read(name)
        }
        fn knob_write(&mut self, name: &str, v: &FVal) -> Result<(), String> {
            if name == "Gamma" {
                self.2.push(self.1.view_rows(Instant::now()).pending);
            }
            self.0.knob_write(name, v)
        }
    }

    #[test]
    fn pending_counts_a_command_that_is_being_written() {
        let tu = Tuner::new(Tuning::default());
        let mut cam = Peek(FakeCam::new(), &tu, vec![]);
        tu.opened(&mut cam, Instant::now());
        tu.set("Gamma", FVal::Num(0.7)).unwrap();
        assert_eq!(tu.view_rows(Instant::now()).pending, 1);
        tu.tick(&mut cam, Instant::now());
        assert_eq!(cam.2, [1], "줄에서 꺼내 거는 중에도 걸 것이 있다고 본다 (그 값은 아직 live 에 없다)");
        assert_eq!(tu.view_rows(Instant::now()).pending, 0);
    }

    #[test]
    fn ranges_line_lists_the_bars_the_camera_offers() {
        let base = vec![rd("ExposureTime", Kind::Float, 12000.0, 9.0, 1e7, 1.0), rd("Gain", Kind::Float, 4.0, 0.0, 48.0, 0.0), rd("BalanceRatio[Red]", Kind::Float, 1.0, 0.0, 15.99976, 0.0), rd("Width", Kind::Int, 1024.0, 64.0, 2064.0, 2.0)];
        assert_eq!(ranges_line(&base).unwrap(), "[카메라 튜닝] 카메라가 주는 범위: 노출 시간 9 ~ 10000000 µs (눈금 1) · 게인 0 ~ 48 dB · 빨강 비율 0 ~ 15.99976");
        assert_eq!(ranges_line(&[]), None);
        let tu = Tuner::new(Tuning::default());
        let mut cam = FakeCam::new();
        tu.opened(&mut cam, Instant::now());
        let line = tu.take_ranges_line().expect("처음 열 때");
        assert!(line.contains("게인 0 ~ 48 dB") && line.contains("감마 0 ~ 3.99998"), "{line}");
        assert_eq!(tu.take_ranges_line(), None);
        tu.opened(&mut cam, Instant::now());
        assert_eq!(tu.take_ranges_line(), None, "다시 열 때는 적지 않는다");
    }
    fn wb_world() -> (FakeCam, Tuning) {
        let mut cam = FakeCam::new();
        let mut saved = Tuning { name: "저장".into(), values: vec![] };
        saved.set("BalanceWhiteAuto", FVal::text("Off"));
        cam.vals.insert("BalanceWhiteAuto".into(), Reading { key: "BalanceWhiteAuto".into(), kind: Some(Kind::Enum), readable: true, writable: true, text: Some("Off".into()), entries: AUTO_MODES.iter().map(|s| s.to_string()).collect(), ..Reading::default() });
        for (c, v) in [("Red", 1.5), ("Green", 1.0), ("Blue", 2.0)] {
            let k = format!("BalanceRatio[{c}]");
            cam.vals.insert(k.clone(), rd(&k, Kind::Float, v, 0.0, 15.99976, 0.0));
            saved.set(&k, FVal::Num(v));
        }
        saved.set("Gamma", FVal::Num(1.0));
        (cam, saved)
    }

    fn auto_moves(cam: &mut FakeCam) {
        for (c, v) in [("Red", 1.9), ("Green", 1.1), ("Blue", 1.3)] {
            cam.vals.get_mut(&format!("BalanceRatio[{c}]")).unwrap().value = Some(v);
        }
    }

    fn ratios(cam: &FakeCam) -> [Option<f64>; 3] {
        ["Red", "Green", "Blue"].map(|c| cam.val(&format!("BalanceRatio[{c}]")))
    }

    #[test]
    fn revert_plan_writes_the_hand_values_of_an_auto_that_was_on_even_when_they_look_equal() {
        let (_, saved) = wb_world();
        let mut live = saved.clone();
        live.set("BalanceWhiteAuto", FVal::text("Continuous"));
        let plan = revert_plan(&live, &saved);
        let keys: Vec<&str> = plan.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["BalanceWhiteAuto", "BalanceRatio[Red]", "BalanceRatio[Green]", "BalanceRatio[Blue]"]);
        assert_eq!(plan[0].1, FVal::text("Off"));
        assert_eq!(plan[1..].iter().map(|(_, v)| v.num().unwrap()).collect::<Vec<_>>(), [1.5, 1.0, 2.0]);
        live.set("BalanceWhiteAuto", FVal::text("Once"));
        assert_eq!(revert_plan(&live, &saved).len(), 4);
        live.remove("BalanceWhiteAuto");
        assert_eq!(revert_plan(&live, &saved).len(), 4);
        assert!(revert_plan(&saved, &saved).is_empty());
        let mut both = saved.clone();
        both.set("ExposureAuto", FVal::text("Off"));
        both.set("ExposureTime", FVal::Num(8000.0));
        let mut live = both.clone();
        live.set("BalanceWhiteAuto", FVal::text("Continuous"));
        assert!(!revert_plan(&live, &both).iter().any(|(k, _)| k == "ExposureTime"));
    }

    #[test]
    fn hands_after_off_names_the_values_an_auto_held() {
        assert_eq!(hands_after_off("BalanceWhiteAuto", &FVal::text("Off")), ["BalanceRatio[Red]", "BalanceRatio[Green]", "BalanceRatio[Blue]"]);
        assert_eq!(hands_after_off("ExposureAuto", &FVal::text("Off")), ["ExposureTime"]);
        assert_eq!(hands_after_off("GainAuto", &FVal::text("Off")), ["Gain"]);
        assert!(hands_after_off("BalanceWhiteAuto", &FVal::text("Continuous")).is_empty());
        assert!(hands_after_off("Gamma", &FVal::Num(1.0)).is_empty() && hands_after_off("Gamma", &FVal::text("Off")).is_empty());
    }

    #[test]
    fn revert_after_the_white_balance_box_was_ticked_puts_the_saved_ratios_back() {
        let t0 = Instant::now();
        let (mut cam, saved) = wb_world();
        let tu = Tuner::new(saved.clone());
        tu.opened(&mut cam, t0);
        assert!(tu.saved());
        tu.set("BalanceWhiteAuto", FVal::text("Continuous")).unwrap();
        tu.tick(&mut cam, t0);
        auto_moves(&mut cam);
        assert!(!tu.saved());
        assert_eq!(tu.revert(), 4);
        assert!(tu.saved(), "지금 건 튜닝은 바로 저장한 튜닝이다");
        tu.tick(&mut cam, t0);
        tu.tick(&mut cam, t0);
        assert_eq!(cam.vals["BalanceWhiteAuto"].text.as_deref(), Some("Off"));
        assert_eq!(ratios(&cam), [Some(1.5), Some(1.0), Some(2.0)], "카메라가 찾은 비율이 남지 않는다");
        let v = tu.view_rows(t0);
        assert!(!v.dirty && v.pending == 0 && tu.saved());
        assert_eq!(v.live.num("BalanceRatio[Blue]"), Some(2.0));
    }

    #[test]
    fn unticking_the_white_balance_box_takes_the_ratios_the_camera_found() {
        let t0 = Instant::now();
        let (mut cam, saved) = wb_world();
        let tu = Tuner::new(saved.clone());
        tu.opened(&mut cam, t0);
        tu.view_rows(t0);
        for _ in 0..ROW_KEYS.len().div_ceil(READS_PER_TICK) {
            tu.tick(&mut cam, t0);
        }
        assert_eq!(tu.view_rows(t0).reading("BalanceRatio[Red]").and_then(|r| r.value), Some(1.5));
        tu.set("BalanceWhiteAuto", FVal::text("Continuous")).unwrap();
        tu.tick(&mut cam, t0);
        auto_moves(&mut cam);
        tu.set("BalanceWhiteAuto", FVal::text("Off")).unwrap();
        tu.tick(&mut cam, t0);
        let v = tu.view_rows(t0);
        assert!(v.dirty && !tu.saved() && v.pending == 0);
        assert_eq!(["Red", "Green", "Blue"].map(|c| v.live.num(&format!("BalanceRatio[{c}]"))), [Some(1.9), Some(1.1), Some(1.3)]);
        assert_eq!(v.reading("BalanceRatio[Red]").and_then(|r| r.value), Some(1.9), "화면이 보는 값도 바로 그 값이다");
        tu.closed();
        for c in ["Red", "Green", "Blue"] {
            cam.vals.get_mut(&format!("BalanceRatio[{c}]")).unwrap().value = Some(1.0);
        }
        tu.opened(&mut cam, t0);
        assert_eq!(ratios(&cam), [Some(1.9), Some(1.1), Some(1.3)]);
        assert_eq!(tu.revert(), 3);
        tu.tick(&mut cam, t0);
        assert_eq!(ratios(&cam), [Some(1.5), Some(1.0), Some(2.0)]);
        assert!(tu.saved());
    }

    #[test]
    fn a_hand_value_queued_behind_the_auto_off_wins_over_the_value_read() {
        let t0 = Instant::now();
        let (mut cam, saved) = wb_world();
        let tu = Tuner::new(saved.clone());
        tu.opened(&mut cam, t0);
        tu.set("BalanceWhiteAuto", FVal::text("Continuous")).unwrap();
        tu.tick(&mut cam, t0);
        auto_moves(&mut cam);
        tu.set("BalanceWhiteAuto", FVal::text("Off")).unwrap();
        tu.set("BalanceRatio[Red]", FVal::Num(1.2)).unwrap();
        tu.set("Gamma", FVal::Num(0.9)).unwrap();
        tu.set("BalanceRatio[Blue]", FVal::Num(1.7)).unwrap();
        tu.tick(&mut cam, t0);
        let v = tu.view_rows(t0);
        assert_eq!(v.pending, 1);
        assert_eq!((v.live.num("BalanceRatio[Red]"), v.live.num("BalanceRatio[Green]")), (Some(1.2), Some(1.1)), "건 값과 읽은 값");
        assert_eq!(v.live.num("BalanceRatio[Blue]"), Some(2.0), "곧 걸 값이 있는 비율은 읽은 값으로 바꾸지 않는다");
        tu.tick(&mut cam, t0);
        assert_eq!(tu.view_rows(t0).live.num("BalanceRatio[Blue]"), Some(1.7));
        auto_moves(&mut cam);
        tu.set("BalanceWhiteAuto", FVal::text("Off")).unwrap();
        tu.tick(&mut cam, t0);
        assert_eq!(tu.view_rows(t0).live.num("BalanceRatio[Red]"), Some(1.2));
    }
}
