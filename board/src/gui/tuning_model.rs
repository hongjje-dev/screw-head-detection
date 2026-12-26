//! 카메라 튜닝 화면의 상태와 규칙.
//! 값 바꾸기, 저장, 되돌리기 요청과 쉬운 튜닝 화면의 상태 바뀜을 정한다.

use crate::draw::Shape;
use crate::gui::Action;
use crate::store::{Dict, Py};
use crate::tuning::{self, FVal, Feature, Kind, Reading, Tone, TuneView};
use crate::tuning_fit::{self as fit, Dot};
use crate::tuning_search::{self as ts, Outcome, Phase, Progress};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const HOLD: Duration = Duration::from_millis(1500);
pub const LOG_STEPS: f64 = 1000.0;
pub const SIZES: [(u32, u32, &str); 6] = [
    (2064, 1552, "2064x1552 (센서 전체)"),
    (2048, 1536, "2048x1536"),
    (1600, 1216, "1600x1216"),
    (1280, 960, "1280x960"),
    (1024, 768, "1024x768"),
    (800, 608, "800x608 (모델 입력 크기)"),
];
pub const AUTO_SEARCH_TEXT: &str = "자동 찾기";
pub const SEARCH_HEAD: [&str; 9] = ["순위", "노출", "게인", "감마", "나사", "신뢰도", "같은 수", "밝기", "꽉 참"];

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub open: bool,
    pub adv: bool,
    pub roi: usize,
    pub local: Vec<(String, FVal, Instant)>,
    pub msg: String,
    pub msg_err: bool,
    pub name: String,
    pub files: Vec<String>,
    pub pick: usize,
    pub size_w: String,
    pub size_h: String,
    pub test: String,
    pub waiting: Vec<String>,
    pub search_ask: Option<(usize, f64)>,
    pub search_pick: usize,
    pub easy: Easy,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open,
    Close,
    Adv,
    Roi(usize),
    Set(String, FVal, Instant),
    Size(u32, u32),
    SizeText(String, String),
    SizeCustom,
    Save,
    Revert,
    Reset,
    Name(String),
    SaveAs,
    Pick(usize),
    Load,
    Refresh,
    Test,
    SearchPlan,
    SearchStart,
    SearchDrop,
    SearchCancel,
    SearchPick(usize),
    SearchApply,
    Reply { path: String, body: Py },
    EasyOpen,
    EasyTick(Instant),
    EasyFit,
    EasyUndo,
    EasyExpert,
    EasyReply { path: String, body: Py, now: Instant },
    EasyHeld(Instant),
}

fn act(path: &str, items: Vec<(&str, Py)>) -> Action {
    Action::new(path, Py::Dict(Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())))
}

fn fval_py(v: &FVal) -> Py {
    match v {
        FVal::Num(x) => Py::Float(*x),
        FVal::Text(s) => Py::Str(s.clone()),
        FVal::Bool(b) => Py::Bool(*b),
    }
}

fn error_of(body: &Py) -> Option<String> {
    body.at("error").as_str().map(str::to_string)
}

const SLOW: [&str; 10] = [
    "/api/tuning/save",
    "/api/tuning/revert",
    "/api/tuning/reset",
    "/api/tuning/file/save",
    "/api/tuning/file/load",
    "/api/tuning/test",
    "/api/tuning/size",
    "/api/tuning/search/plan",
    "/api/tuning/search/start",
    "/api/tuning/search/apply",
];

pub fn waiting(m: &Model, path: &str) -> bool {
    m.waiting.iter().any(|w| w == path)
}

fn ask(mut m: Model, a: Action, note: &str) -> (Model, Vec<Action>) {
    if SLOW.contains(&a.path.as_str()) {
        if waiting(&m, &a.path) {
            return (m, vec![]);
        }
        m.waiting.push(a.path.clone());
    }
    if !note.is_empty() {
        m.msg = note.to_string();
        m.msg_err = false;
    }
    (m, vec![a])
}

pub fn update(mut m: Model, msg: Msg) -> (Model, Vec<Action>) {
    match msg {
        Msg::Open => {
            m = Model { open: true, adv: m.adv, roi: m.roi, name: m.name, files: m.files, pick: m.pick, ..Model::default() };
            (m, vec![Action::bare("/api/tuning/files")])
        }
        Msg::Close => {
            if m.easy.on && m.easy.run != Run::Idle {
                return (m, vec![]);
            }
            m.local.clear();
            m.waiting.clear();
            if !m.easy.on && m.easy.under {
                m.easy = Easy::fresh();
                return (m, vec![Action::bare(EASY_STATE), Action::bare(EASY_CHECK)]);
            }
            m.open = false;
            m.easy = Easy::default();
            (m, vec![])
        }
        Msg::Adv => {
            m.adv = !m.adv;
            (m, vec![])
        }
        Msg::Roi(i) => {
            m.roi = i.min(1);
            (m, vec![])
        }
        Msg::Set(key, v, at) => {
            m.local.retain(|(k, _, _)| *k != key);
            m.local.push((key.clone(), v.clone(), at));
            (m, vec![act("/api/tuning/set", vec![("key", Py::Str(key)), ("value", fval_py(&v))])])
        }
        Msg::Size(w, h) => ask(m, act("/api/tuning/size", vec![("w", Py::from(w as usize)), ("h", Py::from(h as usize))]), "사진 크기를 바꾸려고 카메라를 다시 여는 중..."),
        Msg::SizeText(w, h) => {
            (m.size_w, m.size_h) = (w, h);
            (m, vec![])
        }
        Msg::SizeCustom => match (m.size_w.trim().parse::<u32>(), m.size_h.trim().parse::<u32>()) {
            (Ok(w), Ok(h)) if tuning::size_ok(w, h) => update(m, Msg::Size(w, h)),
            _ => {
                m.msg = format!("사진 크기는 가로 {} ~ {}, 세로 {} ~ {} 의 짝수로 적어 주세요", tuning::SIZE_MIN, tuning::SENSOR_W, tuning::SIZE_MIN, tuning::SENSOR_H);
                m.msg_err = true;
                (m, vec![])
            }
        },
        Msg::Save => ask(m, Action::bare("/api/tuning/save"), "카메라에서 값을 읽어 저장하는 중..."),
        Msg::Revert => {
            m.local.clear();
            ask(m, Action::bare("/api/tuning/revert"), "마지막 저장값을 거는 중...")
        }
        Msg::Reset => {
            m.local.clear();
            ask(m, Action::bare("/api/tuning/reset"), "처음 값을 거는 중...")
        }
        Msg::Name(n) => {
            m.name = n;
            (m, vec![])
        }
        Msg::SaveAs => match tuning::valid_name(&m.name) {
            Ok(n) => ask(m, act("/api/tuning/file/save", vec![("name", Py::Str(n))]), "카메라에서 값을 읽어 파일로 저장하는 중..."),
            Err(e) => {
                m.msg = e;
                m.msg_err = true;
                (m, vec![])
            }
        },
        Msg::Pick(i) => {
            m.pick = i.min(m.files.len().saturating_sub(1));
            (m, vec![])
        }
        Msg::Load => match m.files.get(m.pick).cloned() {
            Some(n) => {
                m.local.clear();
                ask(m, act("/api/tuning/file/load", vec![("name", Py::Str(n))]), "튜닝 파일을 거는 중...")
            }
            None => {
                m.msg = "불러올 튜닝 파일이 없습니다".into();
                m.msg_err = true;
                (m, vec![])
            }
        },
        Msg::Refresh => (m, vec![Action::bare("/api/tuning/files")]),
        Msg::Test => {
            m.test = "인식 시험 중...".into();
            ask(m, Action::bare("/api/tuning/test"), "")
        }
        Msg::SearchPlan => {
            m.search_ask = None;
            ask(m, Action::bare("/api/tuning/search/plan"), "카메라에서 범위를 읽어 자동 찾기를 계획하는 중...")
        }
        Msg::SearchStart => {
            m.search_ask = None;
            m.search_pick = 0;
            m.local.clear();
            ask(m, Action::bare("/api/tuning/search/start"), "자동 찾기를 시작하는 중...")
        }
        Msg::SearchDrop => {
            m.search_ask = None;
            m.msg.clear();
            (m, vec![])
        }
        Msg::SearchCancel => ask(m, Action::bare("/api/tuning/search/cancel"), "자동 찾기를 멈추는 중 (지금 짝을 마치고 앞 값으로 돌려 둡니다)..."),
        Msg::SearchPick(i) => {
            m.search_pick = i.min(ts::TOP - 1);
            (m, vec![])
        }
        Msg::SearchApply => {
            m.local.clear();
            let row = m.search_pick;
            ask(m, act("/api/tuning/search/apply", vec![("row", Py::from(row))]), "고른 값을 거는 중...")
        }
        Msg::Reply { path, body } => on_reply(m, &path, &body),
        Msg::EasyOpen => {
            m = Model { open: true, adv: m.adv, roi: m.roi, name: m.name, files: m.files, pick: m.pick, easy: Easy::fresh(), ..Model::default() };
            (m, vec![Action::bare(EASY_RELEASE), Action::bare(EASY_STATE), Action::bare(EASY_CHECK)])
        }
        Msg::EasyTick(now) => easy_tick(m, now),
        Msg::EasyFit => easy_fit(m),
        Msg::EasyUndo => {
            let e = &mut m.easy;
            if !(e.on && e.run == Run::Idle && e.undo && !e.undo_out && !e.blocked) {
                return (m, vec![]);
            }
            e.undo_out = true;
            e.err.clear();
            (m, vec![Action::bare(EASY_UNDO)])
        }
        Msg::EasyExpert => {
            if !(m.easy.on && m.easy.run == Run::Idle && !m.easy.undo_out) {
                return (m, vec![]);
            }
            let (mut m, a) = update(m, Msg::Open);
            m.easy = Easy { under: true, ..Easy::default() };
            (m, a)
        }
        Msg::EasyReply { path, body, now } => easy_reply(m, &path, &body, now),
        Msg::EasyHeld(now) => {
            let e = &mut m.easy;
            if !(m.open && e.on) || !due(e.release_at, now, RELEASE_EVERY) {
                return (m, vec![]);
            }
            e.release_at = Some(now);
            (m, vec![Action::bare(EASY_RELEASE)])
        }
    }
}

fn on_reply(mut m: Model, path: &str, body: &Py) -> (Model, Vec<Action>) {
    m.waiting.retain(|w| w != path);
    let mut acts = vec![];
    if let Some(e) = error_of(body) {
        if path == "/api/tuning/test" {
            m.test = format!("인식 시험을 하지 못했습니다: {e}");
        } else {
            m.msg = e;
            m.msg_err = true;
        }
        return (m, acts);
    }
    let n = |k: &str| body.at(k).finite_num().map_or(0, |v| v as i64);
    let text = |k: &str| body.at(k).as_str().unwrap_or("").to_string();
    let ok = |m: &mut Model, s: String| {
        m.msg = s;
        m.msg_err = false;
    };
    match path {
        "/api/tuning/files" => {
            m.files = body.at("names").as_list().unwrap_or(&[]).iter().filter_map(|p| p.as_str().map(str::to_string)).collect();
            m.pick = m.pick.min(m.files.len().saturating_sub(1));
        }
        "/api/tuning/save" => {
            let b = text("backup");
            let tail = if b.is_empty() { String::new() } else { format!(". 앞 값은 {b} 에 남겼습니다") };
            ok(&mut m, format!("저장했습니다 (값 {}개). 다음에 켤 때와 카메라를 다시 열 때 이 값을 겁니다{tail}", n("saved")));
        }
        "/api/tuning/file/save" => {
            let b = text("backup");
            let tail = if b.is_empty() { String::new() } else { format!(". 같은 이름의 앞 파일은 {b} 에 남겼습니다") };
            ok(&mut m, format!("'{}' 파일로 저장했습니다 (값 {}개){tail}", text("name"), n("saved")));
            acts.push(Action::bare("/api/tuning/files"));
        }
        "/api/tuning/file/load" => {
            let warns: Vec<String> = body.at("warnings").as_list().unwrap_or(&[]).iter().filter_map(|p| p.as_str().map(str::to_string)).collect();
            let tail = if warns.is_empty() { String::new() } else { format!(" 뺀 값: {}", warns.join(" / ")) };
            ok(&mut m, format!("'{}' 을 걸었습니다 (값 {}개). 다음에 켤 때도 쓰려면 저장을 누르세요.{tail}", text("name"), n("values")));
        }
        "/api/tuning/revert" => ok(&mut m, "마지막 저장값을 걸었습니다".into()),
        "/api/tuning/reset" => ok(&mut m, "처음 값을 걸었습니다 (자동 노출, 자동 게인, 자동 화이트 밸런스. 크기는 설정의 소스 글대로). 저장은 따로 누르세요".into()),
        "/api/tuning/size" => ok(&mut m, "사진 크기를 바꿨습니다 (카메라를 다시 엽니다)".into()),
        "/api/tuning/test" => m.test = test_text(body),
        "/api/tuning/search/plan" => {
            let total = n("total").max(0) as usize;
            let est = body.at("estimate_s").finite_num().unwrap_or(0.0);
            m.search_ask = Some((total, est));
            m.msg.clear();
        }
        "/api/tuning/search/start" => ok(&mut m, "자동 찾기를 시작했습니다".into()),
        "/api/tuning/search/cancel" => {}
        "/api/tuning/search/apply" => {
            let num = |k: &str| body.at(k).finite_num().unwrap_or(0.0);
            let text = format!("{}위 값을 걸었습니다 ({}). 다음에 켤 때도 쓰려면 저장을 누르세요", m.search_pick + 1, combo_text(num("exposure_us"), num("gain_db"), num("gamma")));
            ok(&mut m, text);
        }
        _ => {}
    }
    (m, acts)
}

pub fn test_text(body: &Py) -> String {
    let found = body.at("found").finite_num().unwrap_or(0.0) as i64;
    let conf = body.at("conf").finite_num().unwrap_or(0.0);
    let ms = body.at("ms").finite_num().unwrap_or(0.0);
    let confs: Vec<String> = body.at("confs").as_list().unwrap_or(&[]).iter().filter_map(Py::finite_num).map(|c| format!("{c:.2}")).collect();
    let size = body.at("size").as_list().map(|s| s.iter().filter_map(Py::finite_num).map(|v| format!("{v:.0}")).collect::<Vec<_>>().join("x")).unwrap_or_default();
    let mut parts = vec![format!("찾은 나사 {found}개 (신뢰도 {conf:.2} 이상)")];
    if !confs.is_empty() {
        parts.push(format!("신뢰도 {}", confs.join(" ")));
    }
    parts.push(format!("{ms:.0} ms"));
    if !size.is_empty() {
        parts.push(size);
    }
    if let Some(model) = body.at("model").as_str().filter(|s| !s.is_empty()) {
        parts.push(model.to_string());
    }
    parts.join(" · ")
}

pub fn dur_text(secs: f64) -> String {
    let s = if secs.is_finite() { secs.max(0.0).round() as u64 } else { 0 };
    match (s / 60, s % 60) {
        (0, x) => format!("{x}초"),
        (m, 0) => format!("{m}분"),
        (m, x) => format!("{m}분 {x}초"),
    }
}

pub fn combo_text(exposure_us: f64, gain_db: f64, gamma: f64) -> String {
    format!("노출 {:.1} ms · 게인 {gain_db:.1} dB · 감마 {gamma:.2}", exposure_us / 1000.0)
}

pub fn plan_text(total: usize, est_s: f64) -> String {
    format!(
        "노출 · 게인 · 감마의 짝 {total}개를 차례로 걸어 보고, 짝마다 화면 2장으로 기본 모델이 나사를 찾습니다. 약 {} 걸립니다. 부품을 카메라 밑에 두고 시작을 누르세요. 그동안 사진 찍기 검사는 받지 않고, 끝나면 앞 값으로 돌려 둡니다.",
        dur_text(est_s)
    )
}

pub fn progress_text(p: &Progress, now: Instant) -> String {
    let (done, total) = (p.done(), p.total);
    let spent = p.ended.unwrap_or(now).saturating_duration_since(p.started).as_secs_f64();
    if p.phase == Phase::Running {
        return format!("자동 찾기 중: {done} / {total} 짝 · 지난 {} · 남은 약 {}", dur_text(spent), dur_text(p.remaining(now).as_secs_f64()));
    }
    let back = match &p.restored {
        None => return format!("자동 찾기를 마치고 앞 값으로 돌려 두는 중... ({done} / {total} 짝)"),
        Some(Ok(())) => "앞 값으로 돌려 두었습니다".to_string(),
        Some(Err(e)) => format!("앞 값으로 다 돌려 두지 못했습니다: {e}"),
    };
    match &p.phase {
        Phase::Done => format!("자동 찾기 끝: {done} / {total} 짝, {} 걸림. {back}. 표에서 줄을 고르고 적용을 누르세요 (저장은 따로).", dur_text(spent)),
        Phase::Cancelled => format!("자동 찾기를 멈췄습니다 ({done} / {total} 짝). {back}."),
        Phase::Failed(e) => format!("자동 찾기를 멈췄습니다: {e} ({done} / {total} 짝). {back}."),
        Phase::Running => String::new(),
    }
}

pub fn skipped_text(p: &Progress) -> String {
    let (clip, refused) = p.skipped();
    let mut parts = vec![];
    if clip > 0 {
        parts.push(format!("꽉 찬 점(255)이 {:.0}% 를 넘어 건너뛴 짝 {clip}개", ts::CLIP_MAX));
    }
    if refused > 0 {
        parts.push(format!("카메라가 받지 않은 짝 {refused}개"));
    }
    parts.join(" · ")
}

pub fn best_warning(p: &Progress) -> Option<String> {
    if p.running() {
        return None;
    }
    match p.top().first().and_then(|o| o.score()) {
        None => Some("점수를 매긴 짝이 없습니다".into()),
        Some(s) if s.found <= 0.0 => Some(format!("어느 짝에서도 신뢰도 {:.1} 이상의 나사를 찾지 못했습니다. 부품이 카메라 밑에 있는지, 조명이 켜져 있는지 보세요", ts::SCORE_CONF)),
        Some(_) => None,
    }
}

pub fn row_cells(rank: usize, o: &Outcome) -> [String; 9] {
    let c = &o.combo;
    let (found, conf, stable, bright, clip) = match o.score() {
        Some(s) => (format!("{:.1}", s.found), format!("{:.2}", s.mean_conf), (if s.stable { "예" } else { "아니오" }).to_string(), format!("{:.0}", s.brightness), format!("{:.1}%", s.clipped)),
        None => ("-".into(), "-".into(), "-".into(), "-".into(), "-".into()),
    };
    [format!("{}", rank + 1), format!("{:.1} ms", c.exposure_us / 1000.0), format!("{:.1} dB", c.gain_db), format!("{:.2}", c.gamma), found, conf, stable, bright, clip]
}

pub fn shown(m: &Model, key: &str, v: &TuneView, now: Instant) -> Option<FVal> {
    if let Some((_, val, at)) = m.local.iter().find(|(k, _, _)| k == key)
        && now.saturating_duration_since(*at) < HOLD
    {
        return Some(val.clone());
    }
    v.reading(key).and_then(Reading::fval)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub log: bool,
}

pub fn slider_spec(f: &Feature, r: Option<&Reading>) -> Option<Spec> {
    let r = r.filter(|r| r.readable && matches!(r.kind, Some(Kind::Int | Kind::Float)))?;
    let (min, max) = tuning::safe_range(f.key, r.min, r.max);
    if !(min.is_finite() && max.is_finite() && min < max) {
        return None;
    }
    let log = f.unit == "µs" && max > 0.0;
    let step = if log {
        1.0
    } else if r.inc > 0.0 {
        r.inc
    } else if f.kind == Kind::Int {
        1.0
    } else {
        (max - min) / 1000.0
    };
    Some(Spec { min, max, step, log })
}

pub fn to_bar(s: &Spec, v: f64) -> f64 {
    if s.log { tuning::log_pos(v, s.min, s.max) * LOG_STEPS } else { v }
}

pub fn from_bar(s: &Spec, b: f64) -> f64 {
    if s.log { tuning::log_val(b / LOG_STEPS, s.min, s.max) } else { b }
}

pub fn bar_range(s: &Spec) -> (f64, f64, f64) {
    if s.log { (0.0, LOG_STEPS, 1.0) } else { (s.min, s.max, s.step) }
}

pub fn choices(key: &str, r: Option<&Reading>) -> Vec<(String, String)> {
    let Some(r) = r else { return vec![] };
    let pixfmt = key == "PixelFormat";
    r.entries.iter().filter(|e| !pixfmt || tuning::DISPLAYABLE.contains(&e.as_str())).map(|e| (e.clone(), tuning::choice_text(e).to_string())).collect()
}

pub fn status_text(v: &TuneView) -> String {
    let name = if v.live.name.is_empty() { "이름 없음".to_string() } else { v.live.name.clone() };
    let mut parts = vec![format!("지금 튜닝: {name}"), (if v.dirty { "저장하지 않은 바꿈이 있습니다" } else { "저장한 값 그대로" }).to_string()];
    if v.searching {
        parts.push("자동 찾기 중".into());
    }
    if v.reopening {
        parts.push("카메라를 다시 여는 중".into());
    } else if !v.connected {
        parts.push("카메라가 열려 있지 않습니다".into());
    }
    if v.pending > 0 {
        parts.push(format!("걸 것 {}개", v.pending));
    }
    parts.join(" · ")
}

pub fn size_text(v: &TuneView) -> String {
    let n = |k: &str| v.reading(k).and_then(|r| r.value).map(|x| format!("{x:.0}"));
    match (n("Width"), n("Height")) {
        (Some(w), Some(h)) => match (n("OffsetX"), n("OffsetY")) {
            (Some(x), Some(y)) => format!("지금 {w}x{h} (시작 {x},{y})"),
            _ => format!("지금 {w}x{h}"),
        },
        _ => "지금 크기를 아직 읽지 못했습니다".into(),
    }
}

pub fn size_at(v: &TuneView) -> Option<usize> {
    let n = |k: &str| v.reading(k).and_then(|r| r.value);
    let (w, h) = (n("Width")?, n("Height")?);
    SIZES.iter().position(|(sw, sh, _)| f64::from(*sw) == w && f64::from(*sh) == h)
}

pub fn hist_bars(t: &Tone) -> Vec<f32> {
    let most = t.hist.iter().copied().max().unwrap_or(0).max(1);
    t.hist.iter().map(|&n| n as f32 / most as f32).collect()
}

pub fn tone_text(t: Option<&Tone>) -> String {
    match t {
        Some(t) => format!("밝기 막대그림 (왼쪽 어두움, 오른쪽 밝음) · 꽉 찬 점 (255) {:.2}%", t.clipped),
        None => "밝기 막대그림: 아직 측정하지 못했습니다".into(),
    }
}

pub fn auto_buttons(key: &str) -> [(&'static str, &'static str); 3] {
    if key == "BalanceWhiteAuto" { [("Continuous", "자동"), ("Once", "지금 한 번 맞추고 고정"), ("Off", "수동")] } else { [("Continuous", "자동"), ("Once", "한 번"), ("Off", "수동")] }
}

pub const EASY_TITLE: &str = "카메라 튜닝";
pub const EASY_FIT_TEXT: &str = "자동 튜닝";
pub const EASY_STOP_TEXT: &str = "멈춤";
pub const EASY_UNDO_TEXT: &str = "되돌리기";
pub const EASY_EXPERT_TEXT: &str = "고급";
pub const EASY_CLOSE_TEXT: &str = "닫기";
pub const EASY_SCREWS_LABEL: &str = "나사";
pub const EASY_LINES_LABEL: &str = "선";

pub const EASY_RELEASE: &str = "/api/release";
pub const EASY_CHECK: &str = "/api/tuning/check";
pub const EASY_START: &str = "/api/tuning/fit/start";
pub const EASY_STATE: &str = "/api/tuning/fit/state";
pub const EASY_STOP: &str = "/api/tuning/fit/stop";
pub const EASY_UNDO: &str = "/api/tuning/undo";

pub const CHECK_EVERY: Duration = Duration::from_secs(3);
pub const POLL_EVERY: Duration = Duration::from_millis(250);
pub const POLL_FAILS: u32 = 3;
pub const EASY_IDLE_WAKE: Duration = Duration::from_millis(500);
pub const RELEASE_EVERY: Duration = Duration::from_secs(1);

pub fn easy_path(path: &str) -> bool {
    matches!(path, EASY_CHECK | EASY_START | EASY_STATE | EASY_STOP | EASY_UNDO)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Run {
    #[default]
    Idle,
    Starting,
    Running,
    Stopping,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Check {
    pub found: usize,
    pub expected: usize,
    pub missing: usize,
    pub read: usize,
    pub clipped: Option<f64>,
    pub w: usize,
    pub h: usize,
    pub shapes: Arc<Vec<Shape>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Easy {
    pub on: bool,
    pub under: bool,
    pub run: Run,
    pub finishing: bool,
    pub bar: Bar,
    pub check: Option<Check>,
    pub undo: bool,
    pub err: String,
    pub blocked: bool,
    pub check_out: bool,
    pub state_out: bool,
    pub undo_out: bool,
    pub check_at: Option<Instant>,
    pub state_at: Option<Instant>,
    pub poll_fails: u32,
    pub state_seen: bool,
    pub release_at: Option<Instant>,
}

impl Easy {
    pub fn fresh() -> Easy {
        Easy { on: true, check_out: true, state_out: true, ..Easy::default() }
    }
}

fn due(at: Option<Instant>, now: Instant, every: Duration) -> bool {
    at.is_none_or(|t| now.saturating_duration_since(t) >= every)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub frac: f32,
    pub total: usize,
    pub from: (f32, usize),
}

pub fn frac_next(prev: Bar, done: usize, total: usize) -> Bar {
    if total == 0 {
        return prev;
    }
    let had = prev.frac.clamp(0.0, 1.0);
    let from = if prev.total > 0 && total > prev.total { (had, done.min(total)) } else { prev.from };
    let (f0, d0) = from;
    let now = if total > d0 { f0 + (1.0 - f0) * (done.saturating_sub(d0) as f32 / (total - d0) as f32) } else { 1.0 };
    Bar { frac: now.clamp(0.0, 1.0).max(had), total, from }
}

pub fn easy_shown(e: &Easy) -> Option<&Check> {
    if e.run == Run::Idle { e.check.as_ref() } else { None }
}

pub fn check_of(body: &Py) -> Check {
    let n = |k: &str| body.at(k).finite_num().filter(|v| *v >= 0.0).map_or(0, |v| v as usize);
    let shapes = crate::gui::inspect::layout::shapes_from_json(&crate::store::dumps(body.at("shapes"))).unwrap_or_default();
    Check { found: n("found"), expected: n("expected"), missing: n("missing"), read: n("read"), clipped: body.at("clipped").finite_num(), w: n("w"), h: n("h"), shapes: Arc::new(shapes) }
}

pub fn easy_dots(c: Option<&Check>) -> [(Dot, String); 3] {
    match c {
        None => [(Dot::Grey, fit::GLARE_LABEL.to_string()), (Dot::Grey, EASY_SCREWS_LABEL.to_string()), (Dot::Grey, EASY_LINES_LABEL.to_string())],
        Some(c) => [
            (c.clipped.map_or(Dot::Grey, fit::glare_dot), fit::GLARE_LABEL.to_string()),
            (fit::screws_dot(c.found, c.missing), fit::screws_label(c.found, c.expected)),
            (fit::lines_dot(c.found, c.read), fit::lines_label(c.found, c.read)),
        ],
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EasyButtons {
    pub fit_text: &'static str,
    pub fit: bool,
    pub start: bool,
    pub undo: bool,
    pub expert: bool,
    pub close: bool,
    pub bar: Option<f32>,
}

pub fn easy_buttons(e: &Easy, cam_ok: bool) -> EasyButtons {
    let idle = e.run == Run::Idle;
    EasyButtons {
        fit_text: if idle { EASY_FIT_TEXT } else { EASY_STOP_TEXT },
        fit: match e.run {
            Run::Idle => cam_ok && !e.blocked,
            Run::Running => !e.finishing,
            Run::Starting | Run::Stopping => false,
        },
        start: idle,
        undo: idle && e.undo && !e.undo_out && !e.blocked,
        expert: idle && !e.undo_out,
        close: idle,
        bar: (!idle).then_some(e.bar.frac.clamp(0.0, 1.0)),
    }
}

pub fn easy_wake(e: &Easy) -> Duration {
    if e.run == Run::Idle { EASY_IDLE_WAKE } else { POLL_EVERY }
}

fn easy_tick(mut m: Model, now: Instant) -> (Model, Vec<Action>) {
    let e = &mut m.easy;
    if !m.open || !e.on {
        return (m, vec![]);
    }
    let mut acts = vec![];
    match e.run {
        Run::Idle => {
            if !e.blocked && !e.check_out && !e.undo_out && due(e.check_at, now, CHECK_EVERY) {
                e.check_out = true;
                acts.push(Action::bare(EASY_CHECK));
            }
        }
        Run::Starting => {}
        Run::Running | Run::Stopping => {
            if !e.state_out && due(e.state_at, now, POLL_EVERY) {
                e.state_out = true;
                acts.push(Action::bare(EASY_STATE));
            }
        }
    }
    (m, acts)
}

fn easy_fit(mut m: Model) -> (Model, Vec<Action>) {
    let e = &mut m.easy;
    if !e.on {
        return (m, vec![]);
    }
    match e.run {
        Run::Idle if !e.blocked => {
            e.run = Run::Starting;
            e.finishing = false;
            e.bar = Bar::default();
            e.err.clear();
            (m, vec![Action::bare(EASY_START)])
        }
        Run::Running if !e.finishing => {
            e.run = Run::Stopping;
            (m, vec![Action::bare(EASY_STOP)])
        }
        _ => (m, vec![]),
    }
}

pub fn end_error(body: &Py) -> String {
    let text = |k: &str| body.at(k).as_str().unwrap_or("").trim().to_string();
    let mut parts = vec![];
    if body.at("outcome").as_str() == Some("failed") {
        parts.push(text("error"));
    }
    if matches!(body.at("restored"), Py::Bool(false)) {
        parts.push(text("restore_error"));
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

pub fn easy_refusal(body: &Py) -> Option<String> {
    if matches!(body.at("ok"), Py::Bool(true)) {
        return None;
    }
    Some(error_of(body).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "요청 실패".to_string()))
}

fn easy_reply(mut m: Model, path: &str, body: &Py, now: Instant) -> (Model, Vec<Action>) {
    let e = &mut m.easy;
    if !m.open || !e.on {
        return (m, vec![]);
    }
    let error = easy_refusal(body);
    let undo_flag = |e: &mut Easy| {
        if let Py::Bool(u) = body.at("undo") {
            e.undo = *u;
        }
    };
    match path {
        EASY_CHECK => {
            e.check_out = false;
            e.check_at = Some(now);
            match error {
                Some(_) => e.check = None,
                None => {
                    e.check = Some(check_of(body));
                    undo_flag(e);
                }
            }
        }
        EASY_STATE => {
            e.state_out = false;
            e.state_at = Some(now);
            if let Some(text) = error {
                if e.run == Run::Idle {
                    if !e.state_seen {
                        e.blocked = true;
                        e.check = None;
                        e.err = text;
                    }
                } else {
                    e.poll_fails += 1;
                    if e.poll_fails >= POLL_FAILS {
                        (e.run, e.finishing, e.bar, e.check_at) = (Run::Idle, false, Bar::default(), None);
                        e.err = text;
                    }
                }
                return (m, vec![]);
            }
            e.state_seen = true;
            e.poll_fails = 0;
            undo_flag(e);
            let n = |k: &str| body.at(k).finite_num().filter(|v| *v >= 0.0).map_or(0, |v| v as usize);
            match (matches!(body.at("running"), Py::Bool(true)), e.run) {
                (_, Run::Starting) => {}
                (true, was) => {
                    if was == Run::Idle {
                        (e.run, e.bar) = (Run::Running, Bar::default());
                        e.err.clear();
                    }
                    e.finishing = body.at("phase").as_str() == Some("finish");
                    e.bar = frac_next(e.bar, n("done"), n("total"));
                }
                (false, Run::Running | Run::Stopping) => {
                    (e.run, e.finishing, e.bar, e.check_at, e.check) = (Run::Idle, false, Bar::default(), None, None);
                    e.err = end_error(body);
                }
                (false, Run::Idle) => {}
            }
        }
        EASY_START => {
            if e.run == Run::Starting {
                match error {
                    Some(text) => {
                        e.run = Run::Idle;
                        e.err = text;
                    }
                    None => {
                        (e.run, e.finishing, e.bar, e.state_at, e.poll_fails) = (Run::Running, false, Bar::default(), None, 0);
                    }
                }
            }
        }
        EASY_STOP => {
            if error.is_some() && e.run == Run::Stopping {
                e.run = Run::Running;
            }
        }
        EASY_UNDO => {
            e.undo_out = false;
            match error {
                Some(text) => e.err = text,
                None => {
                    undo_flag(e);
                    (e.check_at, e.check) = (None, None);
                }
            }
        }
        _ => {}
    }
    (m, vec![])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuning::{Tuning, feature};

    fn view_with(rs: Vec<Reading>) -> TuneView {
        TuneView { readings: rs, connected: true, ..TuneView::default() }
    }

    fn num(key: &str, v: f64, min: f64, max: f64, inc: f64) -> Reading {
        Reading { key: key.into(), kind: Some(Kind::Float), readable: true, writable: true, value: Some(v), min, max, inc, ..Reading::default() }
    }

    #[test]
    fn open_asks_for_files_and_close_forgets_local_values() {
        let (m, a) = update(Model { msg: "앞 글".into(), name: "이름".into(), ..Model::default() }, Msg::Open);
        assert!(m.open && m.msg.is_empty() && m.name == "이름");
        assert_eq!(a, vec![Action::bare("/api/tuning/files")]);
        let now = Instant::now();
        let (m, _) = update(m, Msg::Set("Gain".into(), FVal::Num(3.0), now));
        let (m, a) = update(m, Msg::Close);
        assert!(!m.open && m.local.is_empty() && a.is_empty());
    }

    #[test]
    fn set_sends_one_action_and_holds_the_value() {
        let t0 = Instant::now();
        let (m, a) = update(Model::default(), Msg::Set("ExposureTime".into(), FVal::Num(8000.0), t0));
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].path, "/api/tuning/set");
        assert_eq!(crate::store::dumps(&a[0].body), r#"{"key": "ExposureTime", "value": 8000.0}"#);
        let (m, a) = update(m, Msg::Set("ExposureAuto".into(), FVal::text("Off"), t0));
        assert_eq!(crate::store::dumps(&a[0].body), r#"{"key": "ExposureAuto", "value": "Off"}"#);
        let (m, _) = update(m, Msg::Set("ExposureTime".into(), FVal::Num(9000.0), t0));
        assert_eq!(m.local.len(), 2, "같은 기능은 하나만 든다");
        let v = view_with(vec![num("ExposureTime", 5000.0, 9.0, 1e7, 0.0)]);
        assert_eq!(shown(&m, "ExposureTime", &v, t0 + Duration::from_millis(100)), Some(FVal::Num(9000.0)));
        assert_eq!(shown(&m, "ExposureTime", &v, t0 + HOLD), Some(FVal::Num(5000.0)));
        assert_eq!(shown(&m, "Gain", &v, t0), None);
    }

    #[test]
    fn slow_requests_are_not_sent_twice_while_waiting() {
        let (m, a) = update(Model::default(), Msg::Save);
        assert_eq!((a.len(), m.msg.as_str()), (1, "카메라에서 값을 읽어 저장하는 중..."));
        let (m, a) = update(m, Msg::Save);
        assert!(a.is_empty(), "답을 기다리는 동안 다시 보내지 않는다");
        assert!(waiting(&m, "/api/tuning/save"));
        let body = crate::store::loads(r#"{"ok": true, "saved": 31, "backup": "백업/설정-20241015_140000.json"}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/tuning/save".into(), body });
        assert!(!waiting(&m, "/api/tuning/save"));
        assert!(m.msg.starts_with("저장했습니다 (값 31개)") && m.msg.contains("백업/설정-20241015_140000.json") && !m.msg_err, "{}", m.msg);
        let (_, a) = update(m, Msg::Save);
        assert_eq!(a.len(), 1, "답을 받은 뒤에는 다시 보낸다");
    }

    #[test]
    fn errors_show_as_errors() {
        let body = crate::store::loads(r#"{"error": "카메라에서 값을 읽지 못해 저장하지 않았습니다"}"#).unwrap();
        let (m, _) = update(Model::default(), Msg::Reply { path: "/api/tuning/save".into(), body: body.clone() });
        assert!(m.msg_err && m.msg.contains("읽지 못해"));
        let (m, _) = update(m, Msg::Reply { path: "/api/tuning/test".into(), body });
        assert!(m.test.starts_with("인식 시험을 하지 못했습니다"));
    }

    #[test]
    fn size_and_names_are_checked_before_sending() {
        let (m, a) = update(Model::default(), Msg::SizeText("1601".into(), "1216".into()));
        assert!(a.is_empty());
        let (m, a) = update(m, Msg::SizeCustom);
        assert!(a.is_empty() && m.msg_err);
        let (m, _) = update(m, Msg::SizeText(" 1280".into(), "960 ".into()));
        let (m, a) = update(m, Msg::SizeCustom);
        assert_eq!(crate::store::dumps(&a[0].body), r#"{"w": 1280, "h": 960}"#);
        assert!(waiting(&m, "/api/tuning/size"));
        let (m, a) = update(m, Msg::SaveAs);
        assert!(a.is_empty() && m.msg_err, "빈 이름");
        let (m, _) = update(m, Msg::Name(" 밝은 조명 ".into()));
        let (m, a) = update(m, Msg::SaveAs);
        assert_eq!(crate::store::dumps(&a[0].body), r#"{"name": "밝은 조명"}"#);
        let body = crate::store::loads(r#"{"ok": true, "name": "밝은 조명", "saved": 30, "backup": ""}"#).unwrap();
        let (_, a) = update(m, Msg::Reply { path: "/api/tuning/file/save".into(), body });
        assert_eq!(a, vec![Action::bare("/api/tuning/files")]);
        for (w, h, _) in SIZES {
            assert!(tuning::size_ok(w, h), "{w}x{h}");
        }
    }

    #[test]
    fn files_list_pick_and_load() {
        let (m, a) = update(Model::default(), Msg::Load);
        assert!(a.is_empty() && m.msg_err, "파일이 없다");
        let body = crate::store::loads(r#"{"ok": true, "names": ["가", "나"]}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/tuning/files".into(), body });
        assert_eq!(m.files, ["가", "나"]);
        let (m, _) = update(m, Msg::Pick(9));
        assert_eq!(m.pick, 1);
        let (m, a) = update(m, Msg::Load);
        assert_eq!(crate::store::dumps(&a[0].body), r#"{"name": "나"}"#);
        let body = crate::store::loads(r#"{"ok": true, "name": "나", "values": 3, "warnings": ["모르는 기능은 뺐습니다: X"]}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/tuning/file/load".into(), body });
        assert!(m.msg.contains("'나' 을 걸었습니다 (값 3개)") && m.msg.contains("모르는 기능은 뺐습니다: X"), "{}", m.msg);
        let body = crate::store::loads(r#"{"ok": true, "names": []}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/tuning/files".into(), body });
        assert_eq!(m.pick, 0);
    }

    #[test]
    fn test_result_text() {
        let body = crate::store::loads(r#"{"ok": true, "found": 2, "confs": [0.912, 0.796], "conf": 0.15, "ms": 300.6, "model": "m.rknn", "size": [1600, 1216]}"#).unwrap();
        assert_eq!(test_text(&body), "찾은 나사 2개 (신뢰도 0.15 이상) · 신뢰도 0.91 0.80 · 301 ms · 1600x1216 · m.rknn");
        let none = crate::store::loads(r#"{"ok": true, "found": 0, "confs": [], "conf": 0.15, "ms": 200}"#).unwrap();
        assert_eq!(test_text(&none), "찾은 나사 0개 (신뢰도 0.15 이상) · 200 ms");
        let (m, a) = update(Model::default(), Msg::Test);
        assert_eq!((m.test.as_str(), a[0].path.as_str()), ("인식 시험 중...", "/api/tuning/test"));
        assert!(!test_text(&body).contains('\u{2014}'));
    }

    #[test]
    fn slider_specs_follow_the_camera_and_log_for_exposure() {
        let e = feature("ExposureTime").unwrap();
        let s = slider_spec(e, Some(&num("ExposureTime", 8000.0, 9.0, 1e7, 0.0))).unwrap();
        assert!(s.log);
        assert_eq!(bar_range(&s), (0.0, LOG_STEPS, 1.0));
        assert!((from_bar(&s, to_bar(&s, 8000.0)) - 8000.0).abs() < 1e-6);
        let g = feature("Gain").unwrap();
        let s = slider_spec(g, Some(&num("Gain", 3.0, 0.0, 48.0, 0.0))).unwrap();
        assert!(!s.log);
        assert_eq!(bar_range(&s), (0.0, 48.0, 0.048));
        assert_eq!(to_bar(&s, 3.0), 3.0);
        let w = feature("AutoFunctionROIWidth[ROI1]").unwrap();
        let mut r = num("AutoFunctionROIWidth[ROI1]", 800.0, 4.0, 2064.0, 4.0);
        r.kind = Some(Kind::Int);
        assert_eq!(slider_spec(w, Some(&r)).unwrap().step, 4.0);
        assert_eq!(slider_spec(e, Some(&num("ExposureTime", 8000.0, 9.0, 1e7, 0.0))).unwrap().max, tuning::EXPOSURE_MAX_US);
        let fr = slider_spec(feature("AcquisitionFrameRate").unwrap(), Some(&num("AcquisitionFrameRate", 30.0, 0.01, 120.0, 0.0))).unwrap();
        assert_eq!((fr.min, fr.max), (tuning::FPS_MIN, 120.0));
        assert!(slider_spec(g, Some(&num("Gain", 3.0, 5.0, 5.0, 0.0))).is_none());
        assert!(slider_spec(g, None).is_none());
        let mut unread = num("Gain", 3.0, 0.0, 48.0, 0.0);
        unread.readable = false;
        assert!(slider_spec(g, Some(&unread)).is_none());
    }

    #[test]
    fn choices_offer_only_displayable_formats() {
        let r = Reading { key: "PixelFormat".into(), kind: Some(Kind::Enum), readable: true, entries: ["Mono8", "Mono10", "RGB8", "BayerRG8", "BayerRG12", "YCbCr422_8"].map(String::from).to_vec(), ..Reading::default() };
        assert_eq!(choices("PixelFormat", Some(&r)), vec![("Mono8".to_string(), "Mono8".to_string()), ("BayerRG8".to_string(), "BayerRG8".to_string())]);
        let a = Reading { key: "ExposureAuto".into(), kind: Some(Kind::Enum), readable: true, entries: ["Off", "Once", "Continuous"].map(String::from).to_vec(), ..Reading::default() };
        assert_eq!(choices("ExposureAuto", Some(&a))[2], ("Continuous".to_string(), "계속".to_string()));
        assert!(choices("X", None).is_empty());
        assert_eq!(auto_buttons("BalanceWhiteAuto")[1].1, "지금 한 번 맞추고 고정");
    }

    #[test]
    fn status_size_and_histogram_texts() {
        let mut v = view_with(vec![]);
        v.live = Tuning { name: "밝게".into(), values: vec![] };
        v.dirty = true;
        assert_eq!(status_text(&v), "지금 튜닝: 밝게 · 저장하지 않은 바꿈이 있습니다");
        v.dirty = false;
        v.connected = false;
        v.pending = 2;
        assert_eq!(status_text(&v), "지금 튜닝: 밝게 · 저장한 값 그대로 · 카메라가 열려 있지 않습니다 · 걸 것 2개");
        v.reopening = true;
        assert!(status_text(&v).contains("다시 여는 중") && !status_text(&v).contains("열려 있지 않습니다"));
        assert_eq!(size_text(&v), "지금 크기를 아직 읽지 못했습니다");
        let int = |k: &str, x: f64| Reading { kind: Some(Kind::Int), ..num(k, x, 0.0, 4096.0, 2.0) };
        let v = view_with(vec![int("Width", 1600.0), int("Height", 1216.0), int("OffsetX", 232.0), int("OffsetY", 168.0)]);
        assert_eq!(size_text(&v), "지금 1600x1216 (시작 232,168)");
        assert_eq!(size_at(&v), Some(2));
        let mut t = Tone { hist: [0; tuning::HIST_BINS], clipped: 1.234, samples: 10 };
        t.hist[3] = 4;
        t.hist[10] = 2;
        let bars = hist_bars(&t);
        assert_eq!((bars[3], bars[10], bars[0]), (1.0, 0.5, 0.0));
        assert_eq!(tone_text(Some(&t)), "밝기 막대그림 (왼쪽 어두움, 오른쪽 밝음) · 꽉 찬 점 (255) 1.23%");
        assert!(hist_bars(&Tone { hist: [0; tuning::HIST_BINS], clipped: 0.0, samples: 0 }).iter().all(|b| *b == 0.0));
    }

    fn outcome(e_ms: f64, found: f64, conf: f64) -> Outcome {
        Outcome { combo: ts::Combo { exposure_us: e_ms * 1000.0, gain_db: 3.0, gamma: 0.8 }, fate: ts::Fate::Scored(ts::Score { found, mean_conf: conf, stable: true, brightness: 118.4, clipped: 0.3 }) }
    }

    #[test]
    fn search_plan_start_drop_and_cancel() {
        let (m, a) = update(Model::default(), Msg::SearchPlan);
        assert_eq!(a, vec![Action::bare("/api/tuning/search/plan")]);
        assert!(waiting(&m, "/api/tuning/search/plan"));
        let body = crate::store::loads(r#"{"ok": true, "total": 84, "estimate_s": 70.4, "exposures_ms": [2.0], "gains_db": [0.0], "gammas": [1.0]}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/tuning/search/plan".into(), body });
        assert_eq!(m.search_ask, Some((84, 70.4)));
        let (m, a) = update(m, Msg::SearchDrop);
        assert!(a.is_empty() && m.search_ask.is_none(), "그만두기는 아무것도 보내지 않는다");
        let (m, _) = update(Model { search_ask: Some((84, 70.4)), search_pick: 4, ..m }, Msg::SearchStart);
        assert!(m.search_ask.is_none() && m.search_pick == 0);
        assert!(waiting(&m, "/api/tuning/search/start"));
        let (m, a) = update(m, Msg::SearchStart);
        assert!(a.is_empty(), "답을 기다리는 동안 두 번 시작하지 않는다");
        let body = crate::store::loads(r#"{"ok": true, "total": 84, "estimate_s": 70.4}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/tuning/search/start".into(), body });
        assert_eq!(m.msg, "자동 찾기를 시작했습니다");
        let (_, a) = update(m, Msg::SearchCancel);
        assert_eq!(a, vec![Action::bare("/api/tuning/search/cancel")]);
        let body = crate::store::loads(r#"{"error": "검사 중입니다. 검사가 끝난 뒤에 다시 눌러 주세요"}"#).unwrap();
        let (m, _) = update(Model::default(), Msg::Reply { path: "/api/tuning/search/start".into(), body });
        assert!(m.msg_err && m.msg.starts_with("검사 중입니다"));
    }

    #[test]
    fn search_pick_and_apply_send_the_row() {
        let (m, _) = update(Model::default(), Msg::SearchPick(99));
        assert_eq!(m.search_pick, ts::TOP - 1, "표의 줄 안으로");
        let (m, _) = update(m, Msg::SearchPick(2));
        let (m, a) = update(m, Msg::SearchApply);
        assert_eq!(crate::store::dumps(&a[0].body), r#"{"row": 2}"#);
        let body = crate::store::loads(r#"{"ok": true, "exposure_us": 10000.0, "gain_db": 3.0, "gamma": 0.8}"#).unwrap();
        let (m, _) = update(m, Msg::Reply { path: "/api/tuning/search/apply".into(), body });
        assert_eq!(m.msg, "3위 값을 걸었습니다 (노출 10.0 ms · 게인 3.0 dB · 감마 0.80). 다음에 켤 때도 쓰려면 저장을 누르세요");
    }

    #[test]
    fn search_texts() {
        assert_eq!(dur_text(0.4), "0초");
        assert_eq!(dur_text(45.0), "45초");
        assert_eq!(dur_text(70.4), "1분 10초");
        assert_eq!(dur_text(120.0), "2분");
        assert_eq!(dur_text(f64::NAN), "0초");
        let t = plan_text(84, 70.4);
        assert!(t.starts_with("노출 · 게인 · 감마의 짝 84개") && t.contains("약 1분 10초") && t.contains("부품을 카메라 밑에"), "{t}");
        let t0 = Instant::now();
        let mut p = Progress::new(10, Duration::from_secs(20), t0);
        assert_eq!(progress_text(&p, t0 + Duration::from_secs(1)), "자동 찾기 중: 0 / 10 짝 · 지난 1초 · 남은 약 20초");
        p.outcomes = vec![outcome(10.0, 12.0, 0.91), outcome(5.0, 12.0, 0.95)];
        p.outcomes.push(Outcome { combo: p.outcomes[0].combo, fate: ts::Fate::Clipped { brightness: 250.0, clipped: 12.0 } });
        p.outcomes.push(Outcome { combo: p.outcomes[0].combo, fate: ts::Fate::Pruned });
        p.ranked = ts::rank(&p.outcomes);
        assert_eq!(progress_text(&p, t0 + Duration::from_secs(4)), "자동 찾기 중: 4 / 10 짝 · 지난 4초 · 남은 약 6초");
        assert_eq!(skipped_text(&p), "꽉 찬 점(255)이 3% 를 넘어 건너뛴 짝 2개");
        p.phase = Phase::Done;
        p.ended = Some(t0 + Duration::from_secs(65));
        assert!(progress_text(&p, t0).contains("돌려 두는 중"));
        assert!(best_warning(&p).is_none(), "도는 중에는 알리지 않는다");
        p.restored = Some(Ok(()));
        assert_eq!(progress_text(&p, t0), "자동 찾기 끝: 4 / 10 짝, 1분 5초 걸림. 앞 값으로 돌려 두었습니다. 표에서 줄을 고르고 적용을 누르세요 (저장은 따로).");
        assert!(best_warning(&p).is_none());
        p.phase = Phase::Cancelled;
        assert_eq!(progress_text(&p, t0), "자동 찾기를 멈췄습니다 (4 / 10 짝). 앞 값으로 돌려 두었습니다.");
        p.phase = Phase::Failed("카메라 화면이 오지 않습니다".into());
        p.restored = Some(Err("게인: x".into()));
        assert_eq!(progress_text(&p, t0), "자동 찾기를 멈췄습니다: 카메라 화면이 오지 않습니다 (4 / 10 짝). 앞 값으로 다 돌려 두지 못했습니다: 게인: x.");
        let top = p.top();
        assert_eq!(row_cells(0, top[0]), ["1", "5.0 ms", "3.0 dB", "0.80", "12.0", "0.95", "예", "118", "0.3%"].map(String::from));
        assert_eq!(SEARCH_HEAD.len(), row_cells(0, top[0]).len());
        p.outcomes = vec![outcome(5.0, 0.0, 0.0)];
        p.ranked = ts::rank(&p.outcomes);
        assert!(best_warning(&p).unwrap().contains("신뢰도 0.5 이상의 나사를 찾지 못했습니다"));
        p.outcomes = vec![];
        p.ranked = vec![];
        assert_eq!(best_warning(&p).as_deref(), Some("점수를 매긴 짝이 없습니다"));
        for t in [plan_text(84, 70.0), progress_text(&p, t0), skipped_text(&p)] {
            assert!(!t.contains('\u{2014}') && !t.contains('\u{2013}'), "{t}");
        }
        let v = TuneView { searching: true, connected: true, ..TuneView::default() };
        assert!(status_text(&v).contains("자동 찾기 중"));
        assert!(!v.can_change());
    }
}

#[cfg(test)]
mod easy_tests {
    use super::*;
    use crate::store::loads;

    fn at(ms: u64) -> Instant {
        static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *T0.get_or_init(Instant::now) + Duration::from_millis(ms)
    }

    fn reply(m: Model, path: &str, json: &str, ms: u64) -> Model {
        update(m, Msg::EasyReply { path: path.into(), body: loads(json).unwrap(), now: at(ms) }).0
    }

    fn paths(a: &[Action]) -> Vec<&str> {
        a.iter().map(|x| x.path.as_str()).collect()
    }

    fn opened() -> Model {
        let (m, _) = update(Model::default(), Msg::EasyOpen);
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": false, "phase": "idle", "done": 0, "total": 0, "outcome": null, "undo": true}"#, 10);
        reply(m, EASY_CHECK, GOOD, 20)
    }

    const GOOD: &str = r#"{"ok": true, "found": 6, "expected": 6, "missing": 0, "read": 6, "unread": 0, "clipped": 0.4, "brightness": 101.0, "w": 1024, "h": 768, "k": 7,
        "shapes": [{"op": "circle", "center": [100, 200], "radius": 20, "color": [255, 200, 80], "thickness": 4}, {"op": "line", "a": [1, 2], "b": [3, 4], "color": [0, 210, 255], "thickness": 2, "aa": true}], "undo": true}"#;
    const RUNNING: &str = r#"{"ok": true, "running": true, "phase": "fit", "done": 5, "total": 12, "outcome": null, "error": "", "undo": true}"#;

    #[test]
    fn open_releases_the_hold_and_asks_state_and_check_once() {
        let (m, a) = update(Model { adv: true, name: "이름".into(), ..Model::default() }, Msg::EasyOpen);
        assert_eq!(paths(&a), [EASY_RELEASE, EASY_STATE, EASY_CHECK]);
        assert!(m.open && m.easy.on && !m.easy.under && m.adv && m.name == "이름");
        assert_eq!(m.easy.run, Run::Idle);
        let (m, a) = update(m, Msg::EasyTick(at(0)));
        assert!(a.is_empty(), "{a:?}");
        let (_, a) = update(m, Msg::EasyTick(at(10_000)));
        assert!(a.is_empty(), "답이 없으면 검사를 겹쳐 보내지 않는다: {a:?}");
    }

    #[test]
    fn check_reply_gives_dots_labels_shapes_and_the_undo_flag() {
        let m = opened();
        let c = m.easy.check.clone().unwrap();
        assert_eq!((c.found, c.expected, c.missing, c.read, c.clipped, c.w, c.h, c.shapes.len()), (6, 6, 0, 6, Some(0.4), 1024, 768, 2));
        assert!(m.easy.undo);
        let d = easy_dots(m.easy.check.as_ref());
        assert_eq!(d, [(Dot::Green, "빛 반사".to_string()), (Dot::Green, "나사 6/6".to_string()), (Dot::Green, "선 6/6".to_string())]);
        let dots = |json: &str| easy_dots(Some(&check_of(&loads(json).unwrap()))).map(|(d, t)| (d, t));
        assert_eq!(dots(r#"{"found": 5, "expected": 6, "missing": 1, "read": 3, "clipped": 1.0}"#), [(Dot::Yellow, "빛 반사".into()), (Dot::Red, "나사 5/6".into()), (Dot::Yellow, "선 3/5".into())]);
        assert_eq!(dots(r#"{"found": 4, "expected": 4, "missing": 0, "read": 0, "clipped": 3.0}"#)[0].0, Dot::Yellow);
        assert_eq!(dots(r#"{"found": 4, "expected": 4, "missing": 0, "read": 0, "clipped": 3.01}"#), [(Dot::Red, "빛 반사".into()), (Dot::Green, "나사 4/4".into()), (Dot::Red, "선 0/4".into())]);
        assert_eq!(dots(r#"{"found": 4, "expected": 4, "missing": 0, "read": 4, "clipped": 0.99}"#)[0].0, Dot::Green);
        assert_eq!(dots(r#"{"found": 0, "expected": 6, "missing": 6, "read": 0, "clipped": 0.2}"#), [(Dot::Green, "빛 반사".into()), (Dot::Grey, "나사 0/6".into()), (Dot::Grey, "선".into())]);
        assert_eq!(dots(r#"{"found": 3, "expected": 0, "missing": 0, "read": 3, "clipped": 0.2}"#)[1], (Dot::Green, "나사 3".into()));
        assert_eq!(dots(r#"{"ok": true}"#), [(Dot::Grey, "빛 반사".into()), (Dot::Grey, "나사 0".into()), (Dot::Grey, "선".into())]);
        assert_eq!(easy_dots(None), [(Dot::Grey, "빛 반사".to_string()), (Dot::Grey, "나사".to_string()), (Dot::Grey, "선".to_string())]);
        assert!(check_of(&loads(r#"{"found": 1, "shapes": [{"op": "star"}]}"#).unwrap()).shapes.is_empty());
    }

    #[test]
    fn idle_checks_every_few_seconds_after_the_last_reply() {
        let m = opened();
        let (m, a) = update(m, Msg::EasyTick(at(20 + 2_900)));
        assert!(a.is_empty(), "아직 3초가 안 됐다");
        let (m, a) = update(m, Msg::EasyTick(at(20 + 3_000)));
        assert_eq!(paths(&a), [EASY_CHECK]);
        assert!(m.easy.check_out);
        let (m, a) = update(m, Msg::EasyTick(at(20 + 9_000)));
        assert!(a.is_empty(), "답을 기다리는 동안에는 겹쳐 보내지 않는다");
        let m = reply(m, EASY_CHECK, GOOD, 9_500);
        let (m, a) = update(m, Msg::EasyTick(at(11_000)));
        assert!(a.is_empty());
        let (_, a) = update(m, Msg::EasyTick(at(12_500)));
        assert_eq!(paths(&a), [EASY_CHECK]);
    }

    #[test]
    fn a_refused_check_greys_the_dots_without_a_text_and_keeps_trying() {
        let m = opened();
        let (m, _) = update(m, Msg::EasyTick(at(4_000)));
        let m = reply(m, EASY_CHECK, r#"{"error": "카메라 화면이 없습니다. 카메라 연결을 확인하세요"}"#, 4_100);
        assert!(m.easy.check.is_none() && m.easy.err.is_empty(), "누른 것이 아니므로 글은 없다");
        assert_eq!(easy_dots(m.easy.check.as_ref()).map(|d| d.0), [Dot::Grey; 3]);
        assert!(m.easy.undo, "되돌리기는 앞에서 안 대로 남는다");
        let (m, a) = update(m, Msg::EasyTick(at(7_200)));
        assert_eq!(paths(&a), [EASY_CHECK]);
        let m = reply(m, EASY_CHECK, GOOD, 7_600);
        assert!(m.easy.check.is_some());
    }

    #[test]
    fn buttons_follow_the_state() {
        let m = opened();
        let b = easy_buttons(&m.easy, true);
        assert_eq!((b.fit_text, b.fit, b.start, b.undo, b.expert, b.close, b.bar), ("자동 튜닝", true, true, true, true, true, None));
        let b = easy_buttons(&m.easy, false);
        assert_eq!((b.fit, b.undo, b.expert, b.close), (false, true, true, true));
        let none = Easy { undo: false, ..m.easy.clone() };
        assert!(!easy_buttons(&none, true).undo);
        let (m, a) = update(m, Msg::EasyFit);
        assert_eq!(paths(&a), [EASY_START]);
        let b = easy_buttons(&m.easy, true);
        assert_eq!((b.fit_text, b.fit, b.start, b.undo, b.expert, b.close, b.bar), ("멈춤", false, false, false, false, false, Some(0.0)));
        let m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 100);
        let b = easy_buttons(&m.easy, true);
        assert_eq!((b.fit_text, b.fit, b.undo, b.expert, b.close), ("멈춤", true, false, false, false));
        assert!(easy_buttons(&m.easy, false).fit);
        let fin = Easy { finishing: true, ..m.easy.clone() };
        assert!(!easy_buttons(&fin, true).fit);
        let (m, a) = update(m, Msg::EasyFit);
        assert_eq!(paths(&a), [EASY_STOP]);
        assert_eq!(m.easy.run, Run::Stopping);
        assert!(!easy_buttons(&m.easy, true).fit);
        let (_, a) = update(m, Msg::EasyFit);
        assert!(a.is_empty(), "멈춤은 한 번만 보낸다");
    }

    #[test]
    fn a_fit_polls_the_state_and_ends_with_a_check() {
        let (m, _) = update(opened(), Msg::EasyFit);
        let (m, a) = update(m, Msg::EasyTick(at(50)));
        assert!(a.is_empty(), "{a:?}");
        let m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 100);
        assert_eq!(m.easy.run, Run::Running);
        let (m, a) = update(m, Msg::EasyTick(at(101)));
        assert_eq!(paths(&a), [EASY_STATE], "시작하면 바로 묻는다");
        let (m, a) = update(m, Msg::EasyTick(at(102)));
        assert!(a.is_empty(), "답을 기다리는 동안에는 겹쳐 묻지 않는다");
        let m = reply(m, EASY_STATE, RUNNING, 150);
        assert!((m.easy.bar.frac - 5.0 / 12.0).abs() < 1e-6);
        assert_eq!(easy_buttons(&m.easy, true).bar, Some(5.0 / 12.0));
        let (m, a) = update(m, Msg::EasyTick(at(300)));
        assert!(a.is_empty(), "250 ms 가 안 됐다");
        let (m, a) = update(m, Msg::EasyTick(at(400)));
        assert_eq!(paths(&a), [EASY_STATE]);
        assert!(!m.easy.check_out);
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": true, "phase": "check", "done": 11, "total": 12, "undo": true}"#, 440);
        assert!((m.easy.bar.frac - 11.0 / 12.0).abs() < 1e-6);
        let mut m = reply(m, EASY_STATE, r#"{"ok": true, "running": true, "phase": "fit_dark", "done": 11, "total": 20, "undo": true}"#, 450);
        assert!((m.easy.bar.frac - 11.0 / 12.0).abs() < 1e-6);
        let mut last = m.easy.bar.frac;
        for done in 12..=19 {
            let phase = if done < 17 { "fit_dark" } else { "check_dark" };
            m = reply(m, EASY_STATE, &format!(r#"{{"ok": true, "running": true, "phase": "{phase}", "done": {done}, "total": 20, "undo": true}}"#), 450 + done as u64);
            assert!(m.easy.bar.frac > last && m.easy.bar.frac < 1.0, "{done}: {} <= {last}", m.easy.bar.frac);
            last = m.easy.bar.frac;
        }
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": true, "phase": "finish", "done": 19, "total": 20, "undo": true}"#, 700);
        assert!(m.easy.finishing && !easy_buttons(&m.easy, true).fit);
        let (m, a) = update(m, Msg::EasyFit);
        assert!(a.is_empty() && m.easy.run == Run::Running, "마무리 중의 멈춤은 보내지 않는다");
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": false, "phase": "done", "done": 20, "total": 20, "outcome": "changed", "error": "", "name": "자동 튜닝 10-19 14:05", "saved": true, "restored": null, "restore_error": "", "undo": true}"#, 1_000);
        assert_eq!((m.easy.run, m.easy.finishing, m.easy.err.as_str()), (Run::Idle, false, ""));
        assert_eq!(easy_buttons(&m.easy, true).bar, None);
        let (m, a) = update(m, Msg::EasyTick(at(1_001)));
        assert_eq!(paths(&a), [EASY_CHECK], "끝나면 3초를 기다리지 않고 검사한다");
        assert!(m.easy.undo);
    }

    #[test]
    fn the_last_check_is_not_shown_during_a_fit_and_is_dropped_after_it_and_after_undo() {
        let m = opened();
        assert!(easy_shown(&m.easy).is_some());
        assert_eq!(easy_dots(easy_shown(&m.easy))[1].0, Dot::Green);
        let (m, _) = update(m, Msg::EasyFit);
        assert!(easy_shown(&m.easy).is_none(), "시작을 누르면 점은 회색, 원은 없다");
        let m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 100);
        let m = reply(m, EASY_STATE, RUNNING, 150);
        assert!(easy_shown(&m.easy).is_none() && m.easy.check.is_some());
        assert_eq!(easy_dots(easy_shown(&m.easy)).map(|d| d.0), [Dot::Grey; 3]);
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": false, "phase": "done", "done": 12, "total": 12, "outcome": "kept", "error": "", "undo": true}"#, 1_000);
        assert!(m.easy.check.is_none() && easy_shown(&m.easy).is_none());
        let m = reply(m, EASY_CHECK, GOOD, 1_500);
        assert!(easy_shown(&m.easy).is_some());
        let (m, _) = update(m, Msg::EasyUndo);
        assert!(easy_shown(&m.easy).is_some(), "답이 오기 전에는 그대로");
        let m = reply(m, EASY_UNDO, r#"{"ok": true, "name": "앞", "applied": true, "undo": true}"#, 2_000);
        assert!(m.easy.check.is_none());
        let (_, a) = update(m, Msg::EasyTick(at(2_001)));
        assert_eq!(paths(&a), [EASY_CHECK]);
    }

    #[test]
    fn a_held_capture_result_is_released_again_at_most_once_a_second() {
        let m = opened();
        let (m, a) = update(m, Msg::EasyHeld(at(5_000)));
        assert_eq!(paths(&a), [EASY_RELEASE]);
        let (m, a) = update(m, Msg::EasyHeld(at(5_500)));
        assert!(a.is_empty(), "1초 안에는 다시 보내지 않는다");
        let (m, a) = update(m, Msg::EasyHeld(at(6_000)));
        assert_eq!(paths(&a), [EASY_RELEASE]);
        let (m, _) = update(m, Msg::EasyFit);
        let (m, a) = update(m, Msg::EasyHeld(at(7_500)));
        assert_eq!(paths(&a), [EASY_RELEASE]);
        let (_, a) = update(Model::default(), Msg::EasyHeld(at(9_000)));
        assert!(a.is_empty());
        let m = Model { easy: Easy { run: Run::Idle, ..m.easy }, ..m };
        let (m, _) = update(m, Msg::EasyExpert);
        let (_, a) = update(m, Msg::EasyHeld(at(9_000)));
        assert!(a.is_empty());
    }

    #[test]
    fn end_texts_only_for_failures() {
        let end = |json: &str| end_error(&loads(json).unwrap());
        for quiet in ["changed", "kept", "no_product", "stopped"] {
            assert_eq!(end(&format!(r#"{{"outcome": "{quiet}", "error": "", "restored": true, "restore_error": ""}}"#)), "", "{quiet}");
        }
        assert_eq!(end(r#"{"outcome": "changed", "restored": null}"#), "");
        assert_eq!(end(r#"{"outcome": "failed", "error": "카메라 화면이 오지 않습니다", "restored": true, "restore_error": ""}"#), "카메라 화면이 오지 않습니다");
        assert_eq!(end(r#"{"outcome": "failed", "error": "자동 튜닝 중에 카메라가 끊겼다 다시 열렸습니다", "restored": false, "restore_error": "게인: 걸지 못함"}"#), "자동 튜닝 중에 카메라가 끊겼다 다시 열렸습니다 · 게인: 걸지 못함");
        assert_eq!(end(r#"{"outcome": "stopped", "error": "", "restored": false, "restore_error": "카메라가 답하지 않습니다"}"#), "카메라가 답하지 않습니다");
        let (m, _) = update(opened(), Msg::EasyFit);
        let m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 100);
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": false, "phase": "done", "outcome": "failed", "error": "카메라 화면이 오지 않습니다", "restored": true, "restore_error": "", "undo": true}"#, 900);
        assert_eq!((m.easy.run, m.easy.err.as_str()), (Run::Idle, "카메라 화면이 오지 않습니다"));
        let (m, _) = update(m, Msg::EasyFit);
        assert!(m.easy.err.is_empty());
    }

    #[test]
    fn a_refused_start_goes_back_to_idle_with_the_reason() {
        let (m, _) = update(opened(), Msg::EasyFit);
        let m = reply(m, EASY_START, r#"{"error": "모델이 준비되지 않았습니다"}"#, 100);
        assert_eq!((m.easy.run, m.easy.err.as_str()), (Run::Idle, "모델이 준비되지 않았습니다"));
        let b = easy_buttons(&m.easy, true);
        assert_eq!((b.fit_text, b.fit, b.close, b.bar), ("자동 튜닝", true, true, None));
        let (_, a) = update(m, Msg::EasyTick(at(5_000)));
        assert_eq!(paths(&a), [EASY_CHECK]);
    }

    #[test]
    fn a_refused_stop_can_be_pressed_again() {
        let (m, _) = update(opened(), Msg::EasyFit);
        let m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 100);
        let (m, _) = update(m, Msg::EasyFit);
        let m = reply(m, EASY_STOP, r#"{"error": "요청 실패 (500)"}"#, 200);
        assert_eq!(m.easy.run, Run::Running);
        let (m, a) = update(m, Msg::EasyFit);
        assert_eq!(paths(&a), [EASY_STOP]);
        let m = reply(m, EASY_STOP, r#"{"ok": true, "running": true}"#, 300);
        assert_eq!(m.easy.run, Run::Stopping);
        let (m, a) = update(m, Msg::EasyTick(at(301)));
        assert_eq!(paths(&a), [EASY_STATE]);
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": false, "phase": "done", "outcome": "stopped", "error": "", "restored": true, "restore_error": "", "undo": true}"#, 600);
        assert_eq!((m.easy.run, m.easy.err.as_str()), (Run::Idle, ""));
    }

    #[test]
    fn state_polls_that_keep_failing_give_up_so_the_screen_is_not_stuck() {
        let (m, _) = update(opened(), Msg::EasyFit);
        let mut m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 100);
        for i in 0..POLL_FAILS {
            assert_eq!(m.easy.run, Run::Running, "{i}번째 실패 앞");
            let (m2, a) = update(m, Msg::EasyTick(at(1_000 + 1_000 * u64::from(i))));
            assert_eq!(paths(&a), [EASY_STATE]);
            m = reply(m2, EASY_STATE, r#"{"ok": false, "error": "요청 실패 (500)"}"#, 1_100 + 1_000 * u64::from(i));
        }
        assert_eq!((m.easy.run, m.easy.err.as_str()), (Run::Idle, "요청 실패 (500)"));
        assert!(easy_buttons(&m.easy, true).close);
        let (m, _) = update(opened(), Msg::EasyFit);
        let m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 100);
        let m = reply(m, EASY_STATE, r#"{"error": "요청 실패 (500)"}"#, 200);
        let m = reply(m, EASY_STATE, RUNNING, 500);
        assert_eq!((m.easy.poll_fails, m.easy.run), (0, Run::Running));
    }

    #[test]
    fn a_camera_that_cannot_be_tuned_blocks_the_buttons() {
        let (m, _) = update(Model::default(), Msg::EasyOpen);
        let m = reply(m, EASY_STATE, r#"{"error": "카메라 튜닝은 Basler 카메라(소스 basler)에서만 됩니다"}"#, 10);
        let m = reply(m, EASY_CHECK, r#"{"error": "카메라 튜닝은 Basler 카메라(소스 basler)에서만 됩니다"}"#, 20);
        assert!(m.easy.blocked && m.easy.err.contains("Basler"));
        let b = easy_buttons(&m.easy, true);
        assert_eq!((b.fit, b.undo, b.expert, b.close), (false, false, true, true));
        let (m, a) = update(m, Msg::EasyFit);
        assert!(a.is_empty());
        let (m, a) = update(m, Msg::EasyUndo);
        assert!(a.is_empty());
        let (_, a) = update(m, Msg::EasyTick(at(60_000)));
        assert!(a.is_empty(), "검사도 보내지 않는다");
        let m = reply(opened(), EASY_STATE, r#"{"error": "요청 실패 (500)"}"#, 100);
        assert!(!m.easy.blocked && m.easy.err.is_empty());
    }

    #[test]
    fn opening_while_a_fit_runs_follows_it() {
        let (m, _) = update(Model::default(), Msg::EasyOpen);
        let m = reply(m, EASY_STATE, RUNNING, 10);
        assert_eq!(m.easy.run, Run::Running);
        let b = easy_buttons(&m.easy, true);
        assert_eq!((b.fit_text, b.fit, b.close), ("멈춤", true, false));
        let m = reply(m, EASY_CHECK, r#"{"error": "자동 튜닝 중입니다. 끝나거나 멈춘 뒤에 다시 해 주세요"}"#, 20);
        assert!(m.easy.check.is_none() && m.easy.err.is_empty());
        let (_, a) = update(m, Msg::EasyTick(at(400)));
        assert_eq!(paths(&a), [EASY_STATE]);
    }

    #[test]
    fn a_late_state_reply_does_not_end_a_fit_that_is_starting() {
        let (m, _) = update(Model::default(), Msg::EasyOpen);
        let (m, a) = update(m, Msg::EasyFit);
        assert_eq!(paths(&a), [EASY_START]);
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": false, "phase": "idle", "undo": false}"#, 10);
        assert_eq!(m.easy.run, Run::Starting);
        let m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 20);
        assert_eq!(m.easy.run, Run::Running);
    }

    #[test]
    fn undo_swaps_and_checks_at_once() {
        let m = opened();
        let (m, a) = update(m, Msg::EasyUndo);
        assert_eq!(paths(&a), [EASY_UNDO]);
        let b = easy_buttons(&m.easy, true);
        assert_eq!((b.undo, b.expert, b.close, b.fit), (false, false, true, true), "답을 기다리는 동안 되돌리기와 고급은 꺼진다");
        let (m, a) = update(m, Msg::EasyUndo);
        assert!(a.is_empty(), "두 번 보내지 않는다");
        let (m, a) = update(m, Msg::EasyTick(at(9_000)));
        assert!(a.is_empty(), "되돌리는 동안에는 검사를 보내지 않는다");
        let m = reply(m, EASY_UNDO, r#"{"ok": true, "name": "앞", "applied": true, "undo": true}"#, 9_100);
        assert!(m.easy.undo && m.easy.err.is_empty() && !m.easy.undo_out);
        let (m, a) = update(m, Msg::EasyTick(at(9_101)));
        assert_eq!(paths(&a), [EASY_CHECK], "바로 검사한다");
        let m = reply(m, EASY_CHECK, GOOD, 9_500);
        let (m, a) = update(m, Msg::EasyUndo);
        assert_eq!(paths(&a), [EASY_UNDO]);
        let m = reply(m, EASY_UNDO, r#"{"error": "되돌릴 앞 값이 없습니다"}"#, 9_600);
        assert_eq!(m.easy.err, "되돌릴 앞 값이 없습니다");
        let none = Model { easy: Easy { undo: false, ..m.easy.clone() }, ..m };
        assert!(update(none, Msg::EasyUndo).1.is_empty());
    }

    #[test]
    fn close_expert_and_back() {
        let (m, a) = update(opened(), Msg::Close);
        assert!(!m.open && !m.easy.on && a.is_empty());
        let (m, _) = update(opened(), Msg::EasyFit);
        let (m, _) = update(m, Msg::Close);
        assert!(m.open && m.easy.on);
        let m = reply(m, EASY_START, r#"{"ok": true, "total": 12}"#, 100);
        let (m, a) = update(m, Msg::Close);
        assert!(m.open && m.easy.on && a.is_empty());
        let (m, a) = update(m, Msg::EasyExpert);
        assert!(m.easy.on && a.is_empty(), "자동 튜닝 중에는 고급도 열지 않는다");
        let (m, _) = update(m, Msg::EasyFit);
        let (m, _) = update(m, Msg::Close);
        assert!(m.open && m.easy.run == Run::Stopping);
        let (m, a) = update(opened(), Msg::EasyExpert);
        assert_eq!(paths(&a), ["/api/tuning/files"]);
        assert!(m.open && !m.easy.on && m.easy.under);
        let (m, a) = update(m, Msg::EasyTick(at(60_000)));
        assert!(a.is_empty());
        let m = reply(m, EASY_CHECK, GOOD, 60_001);
        assert!(m.easy.check.is_none());
        let (m, a) = update(m, Msg::Close);
        assert_eq!(paths(&a), [EASY_STATE, EASY_CHECK]);
        assert!(m.open && m.easy.on && !m.easy.under && m.easy.check.is_none());
        let (m, a) = update(m, Msg::Close);
        assert!(!m.open && a.is_empty());
        let (m, _) = update(Model::default(), Msg::Open);
        assert!(!m.easy.on && !m.easy.under);
        let (m, _) = update(m, Msg::Close);
        assert!(!m.open);
        let m = reply(m, EASY_STATE, RUNNING, 70_000);
        assert_eq!(m.easy, Easy::default());
        assert!(update(m, Msg::EasyTick(at(80_000))).1.is_empty());
    }

    #[test]
    fn a_reply_is_refused_only_without_ok() {
        let r = |json: &str| easy_refusal(&loads(json).unwrap());
        assert_eq!(r(r#"{"ok": true}"#), None);
        assert_eq!(r(r#"{"ok": true, "error": ""}"#), None);
        assert_eq!(r(r#"{"ok": true, "outcome": "failed", "error": "카메라 화면이 오지 않습니다"}"#), None, "오류로 끝난 자동 튜닝의 상태도 받은 답이다");
        assert_eq!(r(r#"{"error": "검사 중입니다"}"#).as_deref(), Some("검사 중입니다"));
        assert_eq!(r(r#"{"ok": false, "error": "요청 실패 (500)"}"#).as_deref(), Some("요청 실패 (500)"));
        assert_eq!(r(r#"{}"#).as_deref(), Some("요청 실패"));
        assert_eq!(r(r#"{"error": ""}"#).as_deref(), Some("요청 실패"));
        let (m, _) = update(Model::default(), Msg::EasyOpen);
        let m = reply(m, EASY_STATE, r#"{"ok": true, "running": false, "phase": "idle", "error": "", "restore_error": "", "undo": true}"#, 10);
        assert!(!m.easy.blocked && m.easy.err.is_empty() && m.easy.state_seen && m.easy.undo);
        let m = reply(m, EASY_CHECK, r#"{"ok": true, "found": 1, "expected": 1, "missing": 0, "read": 1, "clipped": 0.1, "error": ""}"#, 20);
        assert!(m.easy.check.is_some());
    }

    #[test]
    fn progress_fraction_and_wake() {
        let f = |prev: Bar, done, total| frac_next(prev, done, total);
        let at = |frac: f32, total: usize| Bar { frac, total, from: (0.0, 0) };
        assert_eq!(f(Bar::default(), 0, 0), Bar::default());
        assert_eq!(f(Bar::default(), 3, 12).frac, 0.25);
        assert_eq!(f(at(0.5, 12), 3, 12).frac, 0.5, "뒤로 가지 않는다");
        assert_eq!(f(Bar::default(), 30, 12).frac, 1.0);
        assert_eq!(f(at(7.0, 12), 1, 12).frac, 1.0);
        let g = f(at(11.0 / 12.0, 12), 11, 20);
        assert_eq!((g.frac, g.total, g.from), (11.0 / 12.0, 20, (11.0 / 12.0, 11)));
        let h = f(g, 15, 20);
        assert!((h.frac - (11.0 / 12.0 + (1.0 / 12.0) * 4.0 / 9.0)).abs() < 1e-6, "{h:?}");
        assert_eq!(f(h, 20, 20).frac, 1.0);
        assert_eq!(f(Bar::default(), 10, 20).frac, 0.5);
        assert_eq!(easy_wake(&Easy::default()), EASY_IDLE_WAKE);
        assert_eq!(easy_wake(&Easy { run: Run::Running, ..Easy::default() }), POLL_EVERY);
        assert!(easy_path(EASY_CHECK) && easy_path(EASY_STATE) && easy_path(EASY_START) && easy_path(EASY_STOP) && easy_path(EASY_UNDO));
        assert!(!easy_path("/api/tuning/save") && !easy_path("/api/tuning/files") && !easy_path(EASY_RELEASE));
    }

    #[test]
    fn easy_texts_are_names_only() {
        for t in [EASY_TITLE, EASY_FIT_TEXT, EASY_STOP_TEXT, EASY_UNDO_TEXT, EASY_EXPERT_TEXT, EASY_CLOSE_TEXT, EASY_SCREWS_LABEL, EASY_LINES_LABEL, fit::GLARE_LABEL] {
            assert!(t.chars().count() <= 6 && !t.contains(['.', ',', '(', ':', '\u{2014}', '\u{2013}']), "{t}");
        }
    }
}
