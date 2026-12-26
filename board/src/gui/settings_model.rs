//! 설정 서랍의 상태와 규칙.
//! 막대의 값, 부품 고르기, 저장 요청과 답 처리.

use crate::gui::Action;
use crate::gui::records::js::{self, error_of, is_null, is_num, list, text, truthy};
use crate::gui::records::view::code_name;
use crate::recognize;
use crate::store::{Dict, Py};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    pub key: &'static str,
    pub name: &'static str,
    pub label: &'static str,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

pub const PARAM_NOTES: [&str; 2] = ["이 값보다 낮으면 나사 인식 실패", "등록한 자리에서 이보다 멀면 인식 실패"];

pub const PARAMS: [Param; 2] = [
    Param { key: "conf", name: "나사 인식 기준", label: "신뢰도 하한 (0.01~0.95)", min: 0.01, max: 0.95, step: 0.01 },
    Param { key: "tolerance", name: "자리 허용 범위", label: "나사 자리 허용 거리 (나사 반지름의 0.1~3배)", min: 0.1, max: 3.0, step: 0.1 },
];

pub fn range_text(v: f64, p: &Param) -> String {
    let d = decimals(p.step);
    let unit = 10f64.powi(d);
    let n = if v.is_finite() { ((v - p.min) / p.step).round() } else { 0.0 };
    let max_n = ((p.max - p.min) / p.step).round();
    let units = (p.min * unit).round() + n.clamp(0.0, max_n) * (p.step * unit).round();
    js::number(units / unit)
}

fn decimals(step: f64) -> i32 {
    (0..10).find(|d| ((step * 10f64.powi(*d)).round() - step * 10f64.powi(*d)).abs() < 1e-9).unwrap_or(10)
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Form {
    pub model: String,
    pub pen: String,
    pub use_ref: bool,
    pub save: bool,
    pub auto: bool,
    pub max: String,
    pub model_at_fill: String,
    pub has_max: bool,
    pub screws_only: bool,
    pub screws_only_at_fill: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    ZeroLimit(Py),
    Product(String),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Model {
    pub editing: bool,
    pub form: Form,
    pub msg: String,
    pub shown: [Option<String>; 2],
    pub held: Option<usize>,
    pub from: Option<String>,
    pub sending: Option<(usize, String)>,
    pub queued: Vec<(usize, String)>,
    pub auto_sending: Option<bool>,
    pub tol_sending: Option<bool>,
    pub ask: Option<(Ask, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open,
    Close,
    Drag { k: usize, v: String },
    Release { k: usize, v: String },
    ConfAuto(bool),
    TolAuto(bool),
    Edit(Form),
    Save,
    Cancel,
    PickProduct(String),
    Confirm(bool),
    Reply { path: String, req: Py, body: Py },
}

pub fn fill(st: &Py) -> Form {
    let set = st.at("settings");
    let models = model_options(st);
    let cur = if truthy(set.at("model")) { text(set.at("model")) } else { String::new() };
    let model = models.iter().find(|o| o.0 == cur).or(models.first()).map(|o| o.0.clone()).unwrap_or_default();
    let pens = pen_options(st);
    let pen_v = text(set.at("pen"));
    let pen = pens.iter().find(|o| o.0 == pen_v).or(pens.first()).map(|o| o.0.clone()).unwrap_or_default();
    let has_max = set.as_dict().is_some_and(|d| d.contains("records_max_gb"));
    let screws_only = !recognize::lines_on(st);
    Form {
        model_at_fill: model.clone(),
        model,
        pen,
        use_ref: truthy(set.at("use_reference")),
        save: truthy(set.at("save_images")),
        auto: truthy(set.at("auto_save")),
        max: if is_null(set.at("records_max_gb")) { String::new() } else { text(set.at("records_max_gb")) },
        has_max,
        screws_only,
        screws_only_at_fill: screws_only,
    }
}

pub fn model_options(st: &Py) -> Vec<(String, String)> {
    let tiers = st.at("model_tiers");
    std::iter::once((String::new(), "자동 (기본 모델)".to_string()))
        .chain(list(st.at("models")).iter().map(|m| {
            let name = text(m);
            let t = tiers.as_dict().and_then(|d| d.get(&name)).filter(|t| truthy(t));
            (name.clone(), t.map(|t| format!("[{}] {name}", text(t))).unwrap_or(name))
        }))
        .collect()
}

pub fn pen_options(st: &Py) -> Vec<(String, String)> {
    st.at("pens").as_dict().map(|d| d.iter().map(|(p, note)| (p.to_string(), if truthy(note) { format!("{p} ({})", text(note)) } else { p.to_string() })).collect()).unwrap_or_default()
}

pub fn read(f: &Form) -> Py {
    let mut d = Dict::new();
    d.set("pen", Py::from(f.pen.as_str()));
    d.set("use_reference", Py::Bool(f.use_ref));
    d.set("save_images", Py::Bool(f.save));
    if f.model != f.model_at_fill {
        d.set("model", Py::from(f.model.as_str()));
    }
    if f.screws_only != f.screws_only_at_fill {
        d.set(crate::settings::RECOGNIZE_KEY, Py::from(if f.screws_only { recognize::SCREW } else { recognize::LINE }));
    }
    if f.has_max {
        let t = f.max.trim();
        d.set("records_max_gb", if t.is_empty() { Py::Null } else { js_number_value(js::num(&Py::from(t))) });
    }
    Py::Dict(d)
}

fn js_number_value(x: f64) -> Py {
    if !x.is_finite() {
        Py::Null
    } else if x.fract() == 0.0 && x.abs() < 9e15 {
        Py::Int(x as i128)
    } else {
        Py::Float(x)
    }
}

pub fn open_unit(st: &Py) -> Option<&Py> {
    let u = st.at("unit");
    (u.at("faces").as_list().is_some() && js::num(u.at("done")) > 0.0 && !truthy(u.at("fresh"))).then_some(u)
}

fn say(mut m: Model, t: impl Into<String>) -> Model {
    m.msg = t.into();
    m
}

fn param_action(k: usize, v: &str) -> Action {
    let mut d = Dict::new();
    d.set(PARAMS[k].key, Py::from(v));
    Action::new("/api/settings", Py::Dict(d))
}

fn next_param(mut m: Model) -> (Model, Vec<Action>) {
    if m.sending.is_some() || m.queued.is_empty() {
        return (m, vec![]);
    }
    let (k, v) = m.queued.remove(0);
    let a = param_action(k, &v);
    m.sending = Some((k, v));
    (m, vec![a])
}

pub fn update(m: Model, msg: Msg, st: &Py) -> (Model, Vec<Action>) {
    let mut m = m;
    let ctl = truthy(st.at("can_control"));
    match msg {
        Msg::Open => {
            if m.editing {
                m.editing = false;
                m.msg.clear();
            }
            m.held = None;
            m.from = None;
            (m, vec![])
        }
        Msg::Close => {
            m.held = None;
            m.from = None;
            if m.editing {
                m.editing = false;
                m.msg.clear();
            }
            m.ask = None;
            (m, vec![])
        }
        Msg::Drag { k, v } => {
            if ctl && k < 2 {
                if m.held != Some(k) {
                    m.from = Some(param_view(&m, st, k).text);
                }
                m.held = Some(k);
                m.shown[k] = Some(v);
            }
            (m, vec![])
        }
        Msg::Release { k, v } => {
            if !ctl || k >= 2 {
                return (m, vec![]);
            }
            let from = m.from.take().filter(|_| m.held == Some(k)).unwrap_or_else(|| param_view(&m, st, k).text);
            m.held = None;
            if v == from {
                if m.sending.is_none() && m.queued.is_empty() {
                    m.shown = [None, None];
                }
                return (m, vec![]);
            }
            m.shown[k] = Some(v.clone());
            m.queued.retain(|(q, _)| *q != k);
            m.queued.push((k, v));
            next_param(m)
        }
        Msg::ConfAuto(on) => {
            if !ctl || m.auto_sending.is_some() {
                return (m, vec![]);
            }
            m.auto_sending = Some(on);
            let mut d = Dict::new();
            d.set("conf_auto", Py::Bool(on));
            (m, vec![Action::new("/api/settings", Py::Dict(d))])
        }
        Msg::TolAuto(on) => {
            if !ctl || m.tol_sending.is_some() {
                return (m, vec![]);
            }
            m.tol_sending = Some(on);
            let mut d = Dict::new();
            d.set(TOL_AUTO_KEY, Py::Bool(on));
            (m, vec![Action::new("/api/settings", Py::Dict(d))])
        }
        Msg::Edit(f) => {
            if ctl {
                m.editing = true;
                m.form = f;
            }
            (m, vec![])
        }
        Msg::Save => {
            if !ctl {
                return (m, vec![]);
            }
            let body = read(&if m.editing { m.form.clone() } else { fill(st) });
            if let Some(max) = body.as_dict().and_then(|d| d.get("records_max_gb")).cloned() {
                let v = is_num(&max);
                if !v.is_some_and(|v| (0.0..=2000.0).contains(&v)) {
                    return (say(m, "저장 한도는 0~2000 사이 숫자(GB)로 넣으세요"), vec![]);
                }
                let old = st.at("settings").at("records_max_gb");
                if v == Some(0.0) && is_num(old) != Some(0.0) {
                    m.ask = Some((Ask::ZeroLimit(body), "저장 한도를 0으로 하면 한도가 없어져 사진이 디스크가 찰 때까지 쌓입니다. 한도 없이 저장할까요?".into()));
                    return (m, vec![]);
                }
            }
            (m, vec![Action::new("/api/settings", body)])
        }
        Msg::Cancel => {
            m.editing = false;
            m.form = fill(st);
            (say(m, ""), vec![])
        }
        Msg::PickProduct(code) => {
            let cur = text(st.at("product").at("code"));
            if !ctl || code == cur {
                return (m, vec![]);
            }
            if let Some(u) = open_unit(st) {
                let q = format!(
                    "지금 부품은 {}면 가운데 {}면을 검사했습니다. {code} 부품으로 바꾸면 여기서 닫히고 1면부터 시작합니다. 바꿀까요? 저장된 기록과 사진은 그대로 남습니다.",
                    text(u.at("n")),
                    text(u.at("done"))
                );
                m.ask = Some((Ask::Product(code), q));
                return (m, vec![]);
            }
            (m, vec![product_action(&code)])
        }
        Msg::Confirm(yes) => match (m.ask.take(), yes) {
            (Some((Ask::ZeroLimit(body), _)), true) => (m, vec![Action::new("/api/settings", body)]),
            (Some((Ask::Product(code), _)), true) => (m, vec![product_action(&code)]),
            _ => (m, vec![]),
        },
        Msg::Reply { path, req, body } => on_reply(m, &path, &req, &body),
    }
}

fn product_action(code: &str) -> Action {
    let mut d = Dict::new();
    d.set("code", Py::from(code));
    Action::new("/api/product", Py::Dict(d))
}

fn on_reply(m: Model, path: &str, req: &Py, body: &Py) -> (Model, Vec<Action>) {
    let mut m = m;
    let err = error_of(body);
    match path {
        "/api/settings" => {
            let keys: Vec<&str> = req.as_dict().map(|d| d.keys().collect()).unwrap_or_default();
            if keys == ["model"] {
                return (m, vec![]);
            }
            if keys == ["conf_auto"] {
                let on = truthy(req.at("conf_auto"));
                m.auto_sending = None;
                let t = err.unwrap_or_else(|| if on { "나사 인식 기준 자동 켬".into() } else { "나사 인식 기준 자동 끔".into() });
                return (say(m, t), vec![]);
            }
            if keys == [TOL_AUTO_KEY] {
                let on = truthy(req.at(TOL_AUTO_KEY));
                m.tol_sending = None;
                let t = err.unwrap_or_else(|| if on { "자리 허용 범위 자동 켬".into() } else { "자리 허용 범위 자동 끔".into() });
                return (say(m, t), vec![]);
            }
            if let Some(k) = PARAMS.iter().position(|p| keys == [p.key]) {
                let v = text(req.at(PARAMS[k].key));
                m.sending = None;
                let t = match err {
                    None => format!("{} {v}: 다음 검사부터 쓰입니다", PARAMS[k].name),
                    Some(e) => {
                        if !m.queued.iter().any(|(q, _)| *q == k) && m.held != Some(k) {
                            m.shown[k] = None;
                        }
                        e
                    }
                };
                if m.queued.is_empty() && m.held.is_none() {
                    m.shown = [None, None];
                }
                let m = say(m, t);
                return next_param(m);
            }
            match err {
                None => {
                    m.editing = false;
                    (say(m, "설정을 저장했습니다"), vec![])
                }
                Some(e) => (say(m, e), vec![]),
            }
        }
        "/api/product" => match err {
            None => (say(m, format!("지금 부품: {}", text(req.at("code")))), vec![]),
            Some(e) => (say(m, e), vec![]),
        },
        _ => (m, vec![]),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParamView {
    pub label: &'static str,
    pub text: String,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub ctl: bool,
    pub msg: String,
    pub params: [ParamView; 2],
    pub conf_auto: bool,
    pub tol_auto: bool,
    pub form: Form,
    pub models: Vec<(String, String)>,
    pub pens: Vec<(String, String)>,
    pub products: Option<Vec<(String, String)>>,
    pub product: String,
    pub def_sum: String,
}

fn param_view(m: &Model, st: &Py, k: usize) -> ParamView {
    let p = &PARAMS[k];
    let server = st.at("settings").at(p.key);
    let local = if m.held.is_some() || m.sending.is_some() || !m.queued.is_empty() { m.shown[k].clone() } else { None };
    let text = local.unwrap_or_else(|| text(server));
    let value = js::num(&Py::Str(text.clone()));
    ParamView { label: p.label, value: if value.is_finite() { value } else { p.min }, text }
}

pub fn def_sum(st: &Py) -> String {
    let counts: Vec<Option<f64>> = list(st.at("definitions")).iter().map(|d| if truthy(d) { is_num(d.at("count")) } else { None }).collect();
    if !counts.iter().any(Option::is_some) {
        return "정의 없음".into();
    }
    let parts: Vec<String> = counts.iter().enumerate().map(|(i, c)| format!("{}면 {}", i + 1, c.map(js::number).unwrap_or_else(|| "-".into()))).collect();
    format!("{} · 나사 수 합계 {}", parts.join(" · "), js::number(counts.iter().flatten().sum()))
}

pub fn product_options(st: &Py) -> Option<Vec<(String, String)>> {
    let l = st.at("products").as_list()?;
    Some(l.iter().map(|p| (text(p.at("code")), format!("{}{}", code_name(p), if truthy(p.at("faces")) { format!(" · {}면", text(p.at("faces"))) } else { String::new() }))).collect())
}

pub const TOL_AUTO_KEY: &str = crate::settings::TOLERANCE_AUTO_KEY;

pub fn tol_auto_of(st: &Py) -> bool {
    !matches!(st.at("settings").at(TOL_AUTO_KEY), Py::Bool(false))
}

impl Screen {
    pub fn auto(&self, k: usize) -> bool {
        if k == 0 { self.conf_auto } else { self.tol_auto }
    }
}

pub fn screen(m: &Model, st: &Py) -> Screen {
    let form = if m.editing { m.form.clone() } else { fill(st) };
    Screen {
        ctl: truthy(st.at("can_control")),
        msg: m.msg.clone(),
        params: [param_view(m, st, 0), param_view(m, st, 1)],
        conf_auto: m.auto_sending.unwrap_or_else(|| truthy(st.at("settings").at("conf_auto"))),
        tol_auto: m.tol_sending.unwrap_or_else(|| tol_auto_of(st)),
        models: model_options(st),
        pens: pen_options(st),
        form,
        products: product_options(st),
        product: if truthy(st.at("product")) { text(st.at("product").at("code")) } else { String::new() },
        def_sum: def_sum(st),
    }
}

pub const PRODUCT_HEAD: &str = "대상 부품";
pub const CAMERA_HEAD: &str = "카메라";
pub const TUNING_TEXT: &str = "카메라 튜닝";

pub fn short_options(opts: &[(String, String)]) -> Vec<(String, String)> {
    opts.iter().map(|(k, t)| (k.clone(), t.split(" (").next().unwrap_or(t).to_string())).collect()
}

pub fn pick_product(opts: &[(String, String)]) -> bool {
    opts.len() > 1
}

pub const KEYS: &str = "키: 1 = 검사 탭 · 2 = 기록 탭 · 스페이스 = 사진 찍기, 결과가 떠 있으면 확정 · ← → = 이전 면, 다음 면 · 0 = 새 부품 · Esc = 방금 찍은 것 취소(지우기) · Delete = 밝게 표시된 면 지우기 · D = 모델 비교(디버그)\n기록 탭: ↑↓ = 줄 옮기기 · N = 정상 · E = 오류 · U = 미정";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawer_shows_short_names_and_hides_a_single_product() {
        let pens = vec![("흰색".to_string(), "흰색".to_string()), ("주황".to_string(), "주황 (권하지 않음: 손 피부·녹과 겹침)".to_string())];
        assert_eq!(short_options(&pens), vec![("흰색".to_string(), "흰색".to_string()), ("주황".to_string(), "주황".to_string())]);
        let one = vec![("A".to_string(), "A · 5면".to_string())];
        assert!(!pick_product(&one) && !pick_product(&[]));
        assert!(pick_product(&[one[0].clone(), ("B".to_string(), "B".to_string())]));
    }
    use crate::store::loads;

    fn p(s: &str) -> Py {
        loads(s).unwrap()
    }

    fn st() -> Py {
        p(r#"{"can_control": true, "settings": {"model": "screw.rknn", "pen": "흰색", "conf": 0.15, "tolerance": 0.6, "use_reference": true, "save_images": true,
            "records_max_gb": 3.0, "conf_auto": false, "auto_save": true},
            "models": ["variant.rknn", "screw.rknn", "variant.onnx"], "model_tiers": {"variant.rknn": "기본", "screw.rknn": "비교", "variant.onnx": "CPU"},
            "pens": {"흰색": "", "주황": "권하지 않음: 손 피부·녹과 겹침"},
            "products": [{"code": "PART-01", "name": "Part 01", "faces": 6}], "product": {"code": "PART-01"},
            "definitions": [{"count": 5}, {"count": 3}, null, {"count": 6}, {"count": null}, {"count": 1}],
            "unit": {"n": 6, "done": 0, "fresh": false, "faces": [null, null, null, null, null, null]}}"#)
    }

    #[test]
    fn range_text_like_html() {
        assert_eq!(range_text(0.15, &PARAMS[0]), "0.15");
        assert_eq!(range_text(0.1 + 0.2, &PARAMS[0]), "0.3", "10진 눈금이라 0.30000000000000004 가 아니다");
        assert_eq!(range_text(2.0, &PARAMS[0]), "0.95", "최대에서 멈춘다");
        assert_eq!(range_text(-3.0, &PARAMS[0]), "0.01");
        assert_eq!(range_text(3.0, &PARAMS[1]), "3");
        assert_eq!(range_text(0.649, &PARAMS[1]), "0.6");
        assert_eq!(range_text(f64::NAN, &PARAMS[1]), "0.1");
    }

    #[test]
    fn fill_from_state() {
        let f = fill(&st());
        assert_eq!(f, Form { model: "screw.rknn".into(), pen: "흰색".into(), use_ref: true, save: true, auto: true, max: "3".into(), model_at_fill: "screw.rknn".into(), has_max: true, screws_only: false, screws_only_at_fill: false });
        let s = p(r#"{"settings": {"model": "gone.rknn", "pen": "x"}, "models": [], "pens": {"흰색": ""}}"#);
        let f = fill(&s);
        assert_eq!((f.model.as_str(), f.pen.as_str(), f.has_max, f.max.as_str()), ("", "흰색", false, ""), "목록에 없는 값이면 첫 줄, 한도 칸이 없는 상태");
    }

    #[test]
    fn option_texts() {
        assert_eq!(
            model_options(&st()),
            vec![
                (String::new(), "자동 (기본 모델)".to_string()),
                ("variant.rknn".into(), "[기본] variant.rknn".into()),
                ("screw.rknn".into(), "[비교] screw.rknn".into()),
                ("variant.onnx".into(), "[CPU] variant.onnx".into())
            ]
        );
        assert_eq!(pen_options(&st())[1].1, "주황 (권하지 않음: 손 피부·녹과 겹침)");
        assert_eq!(product_options(&st()).unwrap(), vec![("PART-01".to_string(), "PART-01 Part 01 · 6면".to_string())]);
        assert_eq!(product_options(&p("{}")), None, "부품 목록이 없으면 묶음을 숨긴다");
        assert_eq!(def_sum(&st()), "1면 5 · 2면 3 · 3면 - · 4면 6 · 5면 - · 6면 1 · 나사 수 합계 15");
        assert_eq!(def_sum(&p(r#"{"definitions": [null, {"count": null}]}"#)), "정의 없음");
    }

    #[test]
    fn read_sends_model_only_when_changed() {
        let f = fill(&st());
        assert_eq!(read(&f), p(r#"{"pen": "흰색", "use_reference": true, "save_images": true, "records_max_gb": 3}"#));
        let f2 = Form { model: String::new(), max: " 2.5 ".into(), ..f.clone() };
        assert_eq!(read(&f2), p(r#"{"pen": "흰색", "use_reference": true, "save_images": true, "model": "", "records_max_gb": 2.5}"#));
        let f3 = Form { max: "".into(), ..f.clone() };
        assert!(read(&f3).at("records_max_gb").is_null());
        let f4 = Form { max: "abc".into(), ..f };
        assert!(read(&f4).at("records_max_gb").is_null(), "JSON.stringify(NaN) 은 null");
    }

    #[test]
    fn recognize_is_sent_only_when_changed() {
        let s = st();
        assert!(!fill(&s).screws_only, "칸이 없으면 선 인식");
        let (m, a) = update(Model::default(), Msg::Edit(Form { screws_only: true, ..fill(&s) }), &s);
        assert!(a.is_empty() && screen(&m, &s).form.screws_only, "설정 저장을 누르기 전에는 보내지 않는다 (펜 색과 같다)");
        let (m, a) = update(m, Msg::Save, &s);
        assert_eq!(a, vec![Action::new("/api/settings", p(r#"{"pen": "흰색", "use_reference": true, "save_images": true, "recognize": "screw", "records_max_gb": 3}"#))]);
        let (bad, _) = update(m.clone(), Msg::Reply { path: "/api/settings".into(), req: a[0].body.clone(), body: p(r#"{"error": "x"}"#) }, &s);
        assert!(bad.editing && screen(&bad, &s).form.screws_only);
        let (m, _) = update(m, Msg::Reply { path: "/api/settings".into(), req: a[0].body.clone(), body: p(r#"{"ok": true}"#) }, &s);
        assert!(!m.editing);
        let on = p(r#"{"can_control": true, "settings": {"model": "", "pen": "흰색", "use_reference": true, "save_images": true, "recognize": "screw"}, "models": [], "pens": {"흰색": ""}}"#);
        assert!(screen(&m, &on).form.screws_only);
        let (_, a) = update(Model::default(), Msg::Save, &on);
        assert!(a[0].body.at("recognize").is_null());
        let (m, _) = update(Model::default(), Msg::Edit(Form { screws_only: false, ..fill(&on) }), &on);
        let (_, a) = update(m.clone(), Msg::Save, &on);
        assert_eq!(a[0].body.at("recognize"), &Py::from("line"));
        let (m, _) = update(m, Msg::Cancel, &on);
        assert!(screen(&m, &on).form.screws_only);
    }

    #[test]
    fn save_checks_limit() {
        let s = st();
        let (m, _) = update(Model::default(), Msg::Edit(Form { max: "3000".into(), ..fill(&s) }), &s);
        let (m, a) = update(m, Msg::Save, &s);
        assert!(a.is_empty());
        assert_eq!(m.msg, "저장 한도는 0~2000 사이 숫자(GB)로 넣으세요");
        let (m, _) = update(m, Msg::Edit(Form { max: "".into(), ..fill(&s) }), &s);
        let (m, a) = update(m, Msg::Save, &s);
        assert!(a.is_empty() && m.msg.starts_with("저장 한도는"), "빈 칸도 막는다");
        let (m, _) = update(m, Msg::Edit(Form { max: "0".into(), ..fill(&s) }), &s);
        let (m, a) = update(m, Msg::Save, &s);
        assert!(a.is_empty() && matches!(m.ask, Some((Ask::ZeroLimit(_), _))), "0 으로 바꾸면 먼저 묻는다");
        let (m, a) = update(m, Msg::Confirm(true), &s);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].body.at("records_max_gb"), &Py::Int(0));
        let (m, _) = update(m, Msg::Reply { path: "/api/settings".into(), req: a[0].body.clone(), body: p(r#"{"ok": true}"#) }, &s);
        assert_eq!(m.msg, "설정을 저장했습니다");
        assert!(!m.editing);
    }

    #[test]
    fn a_model_change_from_the_debug_page_leaves_the_drawer_alone() {
        let s = st();
        let reply = |m: Model, req: &str, body: &str| update(m, Msg::Reply { path: "/api/settings".into(), req: p(req), body: p(body) }, &s);
        for req in [r#"{"model": "b.rknn"}"#, r#"{"model": ""}"#] {
            let (m, a) = reply(Model::default(), req, r#"{"ok": true}"#);
            assert!(a.is_empty());
            assert_eq!(m.msg, "", "{req}");
            let (m, _) = reply(Model::default(), req, r#"{"error": "모델 파일이 없습니다"}"#);
            assert_eq!(m.msg, "", "{req}");
        }
        let (m, _) = update(Model::default(), Msg::Edit(Form { pen: "주황".into(), ..fill(&s) }), &s);
        let before = m.clone();
        let (m, _) = reply(m, r#"{"model": ""}"#, r#"{"ok": true}"#);
        assert!(m.editing);
        assert_eq!(m, before);
        let (m, _) = update(Model::default(), Msg::Edit(Form { model: "variant.rknn".into(), ..fill(&s) }), &s);
        let (m, a) = update(m, Msg::Save, &s);
        assert!(a[0].body.as_dict().is_some_and(|d| d.keys().count() > 1 && d.keys().any(|k| k == "model")), "{:?}", a[0].body);
        let (m, _) = update(m, Msg::Reply { path: "/api/settings".into(), req: a[0].body.clone(), body: p(r#"{"ok": true}"#) }, &s);
        assert_eq!(m.msg, "설정을 저장했습니다");
        assert!(!m.editing);
    }

    #[test]
    fn save_without_edit_sends_server_values() {
        let s = st();
        let want = Action::new("/api/settings", p(r#"{"pen": "흰색", "use_reference": true, "save_images": true, "records_max_gb": 3}"#));
        let (m, a) = update(Model::default(), Msg::Save, &s);
        assert_eq!(a, vec![want.clone()]);
        let (m, _) = update(m, Msg::Edit(Form { pen: "주황".into(), ..fill(&s) }), &s);
        let (m, a) = update(m, Msg::Save, &s);
        assert_eq!(a[0].body.at("pen"), &Py::from("주황"));
        let (m, _) = update(m, Msg::Reply { path: "/api/settings".into(), req: a[0].body.clone(), body: p(r#"{"ok": true}"#) }, &s);
        let (_, a) = update(m, Msg::Save, &s);
        assert_eq!(a, vec![want], "고치지 않았으면 지금 설정 값");
    }

    #[test]
    fn view_only_sends_nothing() {
        let s = p(r#"{"can_control": false, "settings": {"conf": 0.15}}"#);
        for msg in [Msg::Save, Msg::ConfAuto(true), Msg::Release { k: 0, v: "0.2".into() }, Msg::PickProduct("B".into())] {
            let (_, a) = update(Model::default(), msg, &s);
            assert!(a.is_empty());
        }
    }

    #[test]
    fn params_send_one_at_a_time() {
        let s = st();
        let (m, _) = update(Model::default(), Msg::Drag { k: 0, v: "0.2".into() }, &s);
        assert_eq!(screen(&m, &s).params[0].text, "0.2", "누르고 있는 동안 화면 값");
        assert_eq!(screen(&m, &s).params[1].text, "0.6");
        let (m, a) = update(m, Msg::Release { k: 0, v: "0.2".into() }, &s);
        assert_eq!(a, vec![Action::new("/api/settings", p(r#"{"conf": "0.2"}"#))], "막대 글 그대로 보낸다 (JS el.value)");
        let (m, a) = update(m, Msg::Release { k: 1, v: "1.2".into() }, &s);
        assert!(a.is_empty(), "보내는 동안은 기다린다");
        let (m, a) = update(m, Msg::Reply { path: "/api/settings".into(), req: p(r#"{"conf": "0.2"}"#), body: p(r#"{"ok": true}"#) }, &s);
        assert_eq!(m.msg, "나사 인식 기준 0.2: 다음 검사부터 쓰입니다");
        assert_eq!(a, vec![Action::new("/api/settings", p(r#"{"tolerance": "1.2"}"#))]);
        let (m, a) = update(m, Msg::Reply { path: "/api/settings".into(), req: p(r#"{"tolerance": "1.2"}"#), body: p(r#"{"error": "설정 값이 잘못됐습니다"}"#) }, &s);
        assert!(a.is_empty());
        assert_eq!(m.msg, "설정 값이 잘못됐습니다");
        assert_eq!(screen(&m, &s).params[1].text, "0.6", "실패하면 설정 값으로");
    }

    #[test]
    fn release_without_change_sends_nothing() {
        let s = st();
        let (m, a) = update(Model::default(), Msg::Release { k: 0, v: "0.15".into() }, &s);
        assert!(a.is_empty() && m.msg.is_empty(), "누르기만 하고 놓음");
        let (m, _) = update(m, Msg::Drag { k: 1, v: "0.9".into() }, &s);
        assert_eq!(m.from.as_deref(), Some("0.6"));
        let (m, _) = update(m, Msg::Drag { k: 1, v: "0.7".into() }, &s);
        assert_eq!(m.from.as_deref(), Some("0.6"), "끄는 동안 처음 값을 지킨다");
        let (m, a) = update(m, Msg::Release { k: 1, v: "0.6".into() }, &s);
        assert!(a.is_empty(), "제자리로 돌아와 놓음");
        assert_eq!(screen(&m, &s).params[1].text, "0.6");
        let (_, a) = update(m, Msg::Release { k: 1, v: "0.7".into() }, &s);
        assert_eq!(a, vec![Action::new("/api/settings", p(r#"{"tolerance": "0.7"}"#))], "누르기만 해도 값이 바뀌면 보낸다");
    }

    #[test]
    fn tol_auto_defaults_on_and_sends_its_own_key() {
        let s = st();
        assert!(screen(&Model::default(), &s).tol_auto, "설정에 칸이 없으면 켬");
        let (m, a) = update(Model::default(), Msg::TolAuto(false), &s);
        assert_eq!(a, vec![Action::new("/api/settings", p(r#"{"tolerance_auto": false}"#))]);
        let sc = screen(&m, &s);
        assert!(!sc.tol_auto && !sc.auto(1), "보내는 동안은 고른 값");
        let (m2, a2) = update(m.clone(), Msg::TolAuto(true), &s);
        assert!(a2.is_empty() && m2.tol_sending == Some(false), "답을 기다리는 동안은 다시 보내지 않는다");
        let (m, _) = update(m, Msg::Reply { path: "/api/settings".into(), req: p(r#"{"tolerance_auto": false}"#), body: p(r#"{"ok": true}"#) }, &s);
        assert_eq!(m.msg, "자리 허용 범위 자동 끔");
        assert!(m.tol_sending.is_none() && screen(&m, &s).tol_auto, "답 뒤에는 설정 값");
        let off = p(r#"{"can_control": true, "settings": {"conf": 0.15, "tolerance": 0.6, "conf_auto": true, "tolerance_auto": false}}"#);
        let sc = screen(&Model::default(), &off);
        assert!(sc.auto(0) && !sc.auto(1));
    }

    #[test]
    fn conf_auto_reply_text() {
        let s = st();
        let (m, a) = update(Model::default(), Msg::ConfAuto(true), &s);
        assert_eq!(a, vec![Action::new("/api/settings", p(r#"{"conf_auto": true}"#))]);
        assert!(screen(&m, &s).conf_auto, "보내는 동안은 고른 값");
        let (m, _) = update(m, Msg::Reply { path: "/api/settings".into(), req: p(r#"{"conf_auto": true}"#), body: p(r#"{"ok": true}"#) }, &s);
        assert_eq!(m.msg, "나사 인식 기준 자동 켬");
        assert!(!screen(&m, &s).conf_auto, "답 뒤에는 설정 값 (이 상태는 아직 false)");
    }

    #[test]
    fn product_change_asks_when_unit_open() {
        let s = st();
        let (_, a) = update(Model::default(), Msg::PickProduct("PART-01".into()), &s);
        assert!(a.is_empty(), "같은 부품이면 아무것도");
        let (m, a) = update(Model::default(), Msg::PickProduct("B".into()), &s);
        assert_eq!(a, vec![Action::new("/api/product", p(r#"{"code": "B"}"#))]);
        let (m, _) = update(m, Msg::Reply { path: "/api/product".into(), req: a[0].body.clone(), body: p(r#"{"ok": true}"#) }, &s);
        assert_eq!(m.msg, "지금 부품: B");
        let s2 = p(r#"{"can_control": true, "product": {"code": "A"}, "unit": {"n": 6, "done": 2, "fresh": false, "faces": []}}"#);
        let (m, a) = update(Model::default(), Msg::PickProduct("B".into()), &s2);
        assert!(a.is_empty());
        assert_eq!(m.ask.as_ref().unwrap().1, "지금 부품은 6면 가운데 2면을 검사했습니다. B 부품으로 바꾸면 여기서 닫히고 1면부터 시작합니다. 바꿀까요? 저장된 기록과 사진은 그대로 남습니다.");
        let (_, a) = update(m.clone(), Msg::Confirm(false), &s2);
        assert!(a.is_empty());
        let (_, a) = update(m, Msg::Confirm(true), &s2);
        assert_eq!(a, vec![Action::new("/api/product", p(r#"{"code": "B"}"#))]);
    }

    #[test]
    fn editing_keeps_form_until_cancel_or_close() {
        let s = st();
        let f = Form { pen: "주황".into(), ..fill(&s) };
        let (m, _) = update(Model::default(), Msg::Edit(f.clone()), &s);
        assert_eq!(screen(&m, &s).form.pen, "주황");
        let (m, _) = update(m, Msg::Cancel, &s);
        assert_eq!(screen(&m, &s).form.pen, "흰색");
        let (m, _) = update(m, Msg::Edit(f), &s);
        let (m, _) = update(m, Msg::Close, &s);
        assert!(!m.editing, "닫으면 저장하지 않은 설정은 버린다");
    }
}
