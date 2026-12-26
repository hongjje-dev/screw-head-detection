//! 부품 등록 창(고급)의 상태와 규칙.
//! 부품 정보와 면 고르기, 나사 원 빼기와 더하기, 저장 요청.

use crate::gui::Action;
use crate::gui::records::js::{self, error_of, is_num, list, num, text, truthy, val};
use crate::gui::records::view::{FaceCell, code_name};
use crate::store::{Dict, Py};

pub const REG_LEAVE: &str = "저장하지 않은 것이 있습니다. 버릴까요?";
pub const REG_NO_CAM: &str = "카메라 화면이 없습니다. 카메라 연결을 확인하세요";
pub const REG_MAX: usize = 99;
pub const REG_R: f64 = 0.03;
pub const REG_TOUCH: f64 = 14.0;
pub const REG_CAM_MS: u64 = 400;
pub const HINT: &str = "원을 누르면 빠지고, 사진에서 나사를 누르면 원이 생깁니다.";

pub type Circle = [f64; 3];

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProdForm {
    pub code: String,
    pub name: String,
    pub note: String,
    pub faces: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Open,
    Close { ok: u8 },
    PickProduct { code: String, ok: u8 },
    New { ok: u8 },
    Typed(ProdForm),
    SaveProduct { ok: u8 },
    DeleteProduct { ok: u8 },
    Face { k: usize, ok: u8 },
    Count(String),
    Press { fx: f64, fy: f64, near: f64 },
    Reset,
    Cam,
    CamFrame(Option<[f64; 2]>),
    PickFile,
    PickClose,
    Path(String),
    Upload { ok: u8 },
    Shoot { ok: u8 },
    SaveFace { ok: u8 },
    ClearFace { ok: u8 },
    Confirm(bool),
    PhotoFailed(String),
    Reply { path: String, req: Py, body: Py },
}

impl Msg {
    fn passed(&self) -> Msg {
        let inc = |ok: &u8| ok + 1;
        match self {
            Msg::Close { ok } => Msg::Close { ok: inc(ok) },
            Msg::PickProduct { code, ok } => Msg::PickProduct { code: code.clone(), ok: inc(ok) },
            Msg::New { ok } => Msg::New { ok: inc(ok) },
            Msg::SaveProduct { ok } => Msg::SaveProduct { ok: inc(ok) },
            Msg::DeleteProduct { ok } => Msg::DeleteProduct { ok: inc(ok) },
            Msg::Face { k, ok } => Msg::Face { k: *k, ok: inc(ok) },
            Msg::Upload { ok } => Msg::Upload { ok: inc(ok) },
            Msg::Shoot { ok } => Msg::Shoot { ok: inc(ok) },
            Msg::SaveFace { ok } => Msg::SaveFace { ok: inc(ok) },
            Msg::ClearFace { ok } => Msg::ClearFace { ok: inc(ok) },
            other => other.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum After {
    List { prod: bool, face: bool, say: Option<String>, note: Option<String> },
    SaveProduct { new: bool, code: String },
    DeleteProduct { code: String },
    Draft,
    SaveFace { k: usize, count: i64, n: usize },
    ClearFace { k: usize },
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Model {
    pub open: bool,
    pub code: String,
    pub face: usize,
    pub info: Option<Py>,
    pub circles: Vec<Circle>,
    pub draft: Option<Py>,
    pub cam: bool,
    pub cam_size: Option<[f64; 2]>,
    pub cam_err: String,
    pub busy: bool,
    pub seq: u64,
    pub note: String,
    pub err: String,
    pub form: ProdForm,
    pub count: String,
    pub msg: String,
    pub path_open: bool,
    pub path: String,
    pub bad: String,
    pub ask: Option<(String, Box<Msg>)>,
    pub wait: Vec<(String, u64, After)>,
    pub focus_code: bool,
}

pub fn defs(m: &Model) -> &[Py] {
    match &m.info {
        Some(i) if !m.code.is_empty() => list(i.at("definitions")),
        _ => &[],
    }
}

pub fn def(m: &Model) -> Option<&Py> {
    m.face.checked_sub(1).and_then(|i| defs(m).get(i)).filter(|d| truthy(d))
}

pub fn circles_of(d: Option<&Py>) -> Vec<Circle> {
    d.map(|d| list(d.at("circles")).iter().map(|c| [0, 1, 2].map(|i| list(c).get(i).map_or(f64::NAN, num))).collect()).unwrap_or_default()
}

pub fn same_circles(a: &[Circle], b: &[Circle]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x[0] == y[0] && x[1] == y[1] && x[2] == y[2])
}

pub fn size(m: &Model) -> Option<[f64; 2]> {
    let s = match &m.draft {
        Some(d) => Some(d.at("size")),
        None => def(m).map(|d| d.at("size")),
    }?;
    let l = s.as_list()?;
    let (w, h) = (num(l.first()?), num(l.get(1)?));
    (w > 0.0 && h > 0.0).then_some([w, h])
}

fn valid_float(t: &str) -> bool {
    let t = t.strip_prefix('-').unwrap_or(t);
    let (mant, exp) = match t.find(['e', 'E']) {
        Some(i) => (&t[..i], Some(&t[i + 1..])),
        None => (t, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mant_ok = match mant.split_once('.') {
        Some((a, b)) => (a.is_empty() || digits(a)) && digits(b),
        None => digits(mant),
    };
    let exp_ok = exp.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)));
    mant_ok && exp_ok
}

pub fn count_text(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    if !valid_float(t) {
        return "?".into();
    }
    if t.len() <= 2 && t.bytes().all(|b| b.is_ascii_digit()) { t.parse::<u32>().map(|n| n.to_string()).unwrap_or_default() } else { t.to_string() }
}

pub fn base(m: &Model) -> (Vec<Circle>, String) {
    match &m.draft {
        Some(d) => {
            let c = circles_of(Some(d));
            let n = c.len().to_string();
            (c, n)
        }
        None => {
            let d = def(m);
            (circles_of(d), d.and_then(|d| is_num(d.at("count")).map(|_| text(d.at("count")))).unwrap_or_default())
        }
    }
}

pub fn changed(m: &Model) -> bool {
    let (c, n) = base(m);
    !same_circles(&m.circles, &c) || count_text(&m.count) != n
}

pub fn face_dirty(m: &Model) -> bool {
    !m.code.is_empty() && m.info.is_some() && (m.draft.is_some() || changed(m))
}

pub fn form_values(f: &ProdForm) -> ProdForm {
    ProdForm { code: f.code.trim().to_uppercase(), name: f.name.trim().into(), note: f.note.trim().into(), faces: f.faces.trim().into() }
}

fn product(m: &Model) -> Option<&Py> {
    m.info.as_ref().map(|i| i.at("product")).filter(|p| truthy(p))
}

fn or_empty(v: &Py) -> String {
    if truthy(v) { text(v) } else { String::new() }
}

pub fn prod_dirty(m: &Model) -> bool {
    let v = form_values(&m.form);
    if m.code.is_empty() {
        return !(v.code.is_empty() && v.name.is_empty() && v.note.is_empty() && v.faces.is_empty());
    }
    product(m).is_some_and(|p| v.name != or_empty(p.at("name")) || v.note != or_empty(p.at("note")) || (!v.faces.is_empty() && v.faces != or_empty(p.at("faces"))))
}

pub fn dirty(m: &Model) -> bool {
    face_dirty(m) || prod_dirty(m)
}

pub fn photo_url(code: &str, k: usize, d: &Py) -> String {
    let v = if d.at("photo_v").is_null() { String::new() } else { text(d.at("photo_v")) };
    format!("/api/define/photo?product={}&face={k}&v={}", js::uri(code), js::uri(&v))
}

pub fn short_time(t: &Py) -> String {
    let s = if truthy(t) { text(t) } else { String::new() };
    s.replacen('T', " ", 1).chars().skip(5).take(11).collect()
}

fn js_round(x: f64) -> f64 {
    crate::gui::records::view::js_round(x)
}

pub fn press(circles: &[Circle], size: [f64; 2], fx: f64, fy: f64, near: f64) -> Result<Vec<Circle>, String> {
    let [w, h] = size;
    let hit = circles
        .iter()
        .enumerate()
        .map(|(i, c)| (i, ((fx - c[0]).powi(2) + ((fy - c[1]) * h / w).powi(2)).sqrt(), c[2]))
        .filter(|(_, d, r)| *d <= r.max(near))
        .fold(None, |best: Option<(usize, f64)>, (i, d, _)| if best.is_none_or(|b| d < b.1) { Some((i, d)) } else { best });
    let mut out = circles.to_vec();
    if let Some((i, _)) = hit {
        out.remove(i);
        return Ok(out);
    }
    if circles.len() >= REG_MAX {
        return Err(format!("원은 {REG_MAX}개까지 넣을 수 있습니다"));
    }
    let mut rs: Vec<f64> = circles.iter().map(|c| c[2]).collect();
    rs.sort_by(|a, b| a.total_cmp(b));
    let m = rs.len() / 2;
    let r = if rs.is_empty() { REG_R } else if rs.len() % 2 == 1 { rs[m] } else { (rs[m - 1] + rs[m]) / 2.0 };
    out.push([js_round(fx * w) / w, js_round(fy * h) / h, js_round(r * w).max(1.0) / w]);
    Ok(out)
}

fn get_list(mut m: Model, prod: bool, face: bool, say: Option<String>, note: Option<String>) -> (Model, Vec<Action>) {
    let path = format!("/api/define/list?product={}", js::uri(&m.code));
    m.wait.push(("/api/define/list".into(), m.seq, After::List { prod, face, say, note }));
    (m, vec![Action::bare(&path)])
}

fn post(mut m: Model, path: &str, body: Py, after: After) -> (Model, Vec<Action>) {
    let base = path.split('?').next().unwrap_or(path).to_string();
    m.wait.push((base, m.seq, after));
    (m, vec![Action::new(path, body)])
}

fn dict(pairs: Vec<(&str, Py)>) -> Py {
    Py::Dict(Dict::from_pairs(pairs.into_iter().map(|(k, v)| (k.to_string(), v))))
}

fn fill_product(mut m: Model) -> Model {
    let p = if m.code.is_empty() { None } else { product(&m).cloned() };
    m.form = match p {
        Some(p) => ProdForm { code: or_empty(p.at("code")), name: or_empty(p.at("name")), note: or_empty(p.at("note")), faces: or_empty(p.at("faces")) },
        None => ProdForm { code: m.code.clone(), ..Default::default() },
    };
    m
}

fn show_face(mut m: Model, k: usize) -> Model {
    m.face = k;
    m.draft = None;
    m.cam = false;
    let d = def(&m).cloned();
    m.circles = circles_of(d.as_ref());
    m.count = d.and_then(|d| is_num(d.at("count")).map(|_| text(d.at("count")))).unwrap_or_default();
    m
}

fn go(mut m: Model, code: String, face: usize) -> (Model, Vec<Action>) {
    m.seq += 1;
    m.code = code;
    m.face = face;
    m.info = None;
    m.draft = None;
    m.circles.clear();
    m.note.clear();
    m.err.clear();
    m.cam = false;
    m.count.clear();
    m.path_open = false;
    m = fill_product(m);
    if m.code.is_empty() { (m, vec![]) } else { get_list(m, true, true, None, None) }
}

fn ask(mut m: Model, q: impl Into<String>, then: Msg) -> (Model, Vec<Action>) {
    m.ask = Some((q.into(), Box::new(then.passed())));
    (m, vec![])
}

fn cur_code(st: &Py) -> String {
    let p = st.at("product");
    if truthy(p) { or_empty(p.at("code")) } else { String::new() }
}

fn open_unit(st: &Py) -> Option<&Py> {
    crate::gui::settings::model::open_unit(st)
}

pub fn update(m: Model, msg: Msg, st: &Py) -> (Model, Vec<Action>) {
    let mut m = m;
    let ctl = truthy(st.at("can_control"));
    let off = !ctl || m.busy;
    match msg {
        Msg::Open => {
            if m.open {
                return (m, vec![]);
            }
            m.open = true;
            m.msg.clear();
            go(m, cur_code(st), 1)
        }
        Msg::Close { ok } => {
            if !m.open {
                return (m, vec![]);
            }
            if ok < 1 && dirty(&m) {
                return ask(m, REG_LEAVE, Msg::Close { ok });
            }
            let seq = m.seq + 1;
            (Model { seq, wait: m.wait, ..Model::default() }, vec![])
        }
        Msg::PickProduct { code, ok } => {
            if code == m.code {
                return (m, vec![]);
            }
            if ok < 1 && dirty(&m) {
                return ask(m, REG_LEAVE, Msg::PickProduct { code, ok });
            }
            m.msg.clear();
            go(m, code, 1)
        }
        Msg::New { ok } => {
            if off || m.code.is_empty() {
                return (m, vec![]);
            }
            if ok < 1 && dirty(&m) {
                return ask(m, REG_LEAVE, Msg::New { ok });
            }
            m.msg.clear();
            m.focus_code = true;
            go(m, String::new(), 1)
        }
        Msg::Typed(f) => {
            if !off {
                m.note.clear();
                m.form = f;
            }
            (m, vec![])
        }
        Msg::SaveProduct { ok } => save_product(m, st, ok),
        Msg::DeleteProduct { ok } => {
            let code = m.code.clone();
            if off || code.is_empty() || !m.info.as_ref().is_some_and(|i| matches!(i.at("removable"), Py::Bool(true))) {
                return (m, vec![]);
            }
            if ok < 1 {
                let q = format!("{code} 부품을 지울까요? 이 부품의 정의(면 사진, 나사 수, 나사 자리)가 지워집니다. 검사 기록과 검사 사진은 그대로 남습니다.");
                return ask(m, q, Msg::DeleteProduct { ok });
            }
            m.busy = true;
            post(m, "/api/products/delete", dict(vec![("code", Py::from(code.as_str()))]), After::DeleteProduct { code })
        }
        Msg::Face { k, ok } => {
            if m.busy || m.info.is_none() || k == m.face || !(1..=defs(&m).len()).contains(&k) {
                return (m, vec![]);
            }
            if ok < 1 && face_dirty(&m) {
                return ask(m, REG_LEAVE, Msg::Face { k, ok });
            }
            m.msg.clear();
            (show_face(m, k), vec![])
        }
        Msg::Count(t) => {
            if !off && m.info.is_some() {
                m.count = t;
            }
            (m, vec![])
        }
        Msg::Press { fx, fy, near } => {
            let Some(sz) = size(&m) else { return (m, vec![]) };
            if !m.open || m.busy || m.cam || m.info.is_none() || !ctl || !(0.0..=1.0).contains(&fx) || !(0.0..=1.0).contains(&fy) {
                return (m, vec![]);
            }
            match press(&m.circles, sz, fx, fy, near) {
                Ok(c) => {
                    m.circles = c;
                    m.msg.clear();
                    m.count = m.circles.len().to_string();
                }
                Err(e) => m.msg = e,
            }
            (m, vec![])
        }
        Msg::Reset => {
            if off || m.info.is_none() {
                return (m, vec![]);
            }
            let (c, n) = base(&m);
            m.circles = c;
            m.count = n;
            m.msg = if m.draft.is_some() { "넣은 사진에서 모델이 찾은 그대로 되돌렸습니다".into() } else { "저장된 정의로 되돌렸습니다".into() };
            (m, vec![])
        }
        Msg::Cam => {
            if m.busy || m.info.is_none() {
                return (m, vec![]);
            }
            m.cam = !m.cam;
            if m.cam {
                m.cam_size = None;
                m.cam_err.clear();
            }
            (m, vec![])
        }
        Msg::CamFrame(sz) => {
            if m.cam {
                match sz {
                    Some(s) => {
                        m.cam_size = Some(s);
                        m.cam_err.clear();
                    }
                    None => m.cam_err = REG_NO_CAM.into(),
                }
            }
            (m, vec![])
        }
        Msg::PickFile => {
            if !off && m.info.is_some() {
                m.path_open = !m.path_open;
            }
            (m, vec![])
        }
        Msg::PickClose => {
            m.path_open = false;
            (m, vec![])
        }
        Msg::Path(p) => {
            m.path = p;
            (m, vec![])
        }
        Msg::Upload { ok } => {
            let path = m.path.trim().to_string();
            if off || m.info.is_none() || path.is_empty() {
                return (m, vec![]);
            }
            if ok < 1 && face_dirty(&m) {
                return ask(m, REG_LEAVE, Msg::Upload { ok });
            }
            let name: String = path.rsplit('/').next().unwrap_or(&path).chars().take(80).collect();
            m.path_open = false;
            m.busy = true;
            m.msg = format!("사진에서 나사를 찾는 중: {name}");
            let p = format!("/api/define/draft/upload?name={}", js::uri(&name));
            post(m, &p, dict(vec![("path", Py::from(path.as_str()))]), After::Draft)
        }
        Msg::Shoot { ok } => {
            if off || m.info.is_none() {
                return (m, vec![]);
            }
            if ok < 1 && face_dirty(&m) {
                return ask(m, REG_LEAVE, Msg::Shoot { ok });
            }
            m.busy = true;
            m.msg = "카메라 화면에서 나사를 찾는 중...".into();
            post(m, "/api/define/draft/camera", Py::Dict(Dict::new()), After::Draft)
        }
        Msg::SaveFace { ok } => save_face(m, ctl, ok),
        Msg::ClearFace { ok } => {
            let (code, k) = (m.code.clone(), m.face);
            if off || def(&m).is_none() {
                return (m, vec![]);
            }
            if ok < 1 {
                let q = format!("{code} {k}면 정의를 지울까요? 등록해 둔 면 사진, 나사 수, 나사 자리가 지워집니다. 검사 기록은 그대로 남습니다.");
                return ask(m, q, Msg::ClearFace { ok });
            }
            m.busy = true;
            post(m, "/api/define/clear", dict(vec![("product", Py::from(code.as_str())), ("face", Py::from(k))]), After::ClearFace { k })
        }
        Msg::Confirm(yes) => match m.ask.take() {
            Some((_, then)) if yes => update(m, *then, st),
            _ => (m, vec![]),
        },
        Msg::PhotoFailed(u) => {
            m.bad = u;
            (m, vec![])
        }
        Msg::Reply { path, req: _, body } => on_reply(m, &path, &body, st),
    }
}

fn save_product(m: Model, st: &Py, ok: u8) -> (Model, Vec<Action>) {
    let mut m = m;
    if !truthy(st.at("can_control")) || m.busy {
        return (m, vec![]);
    }
    let is_new = m.code.is_empty();
    let v = form_values(&m.form);
    let code = if is_new { v.code.clone() } else { m.code.clone() };
    let valid_code = (1..=12).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
    if is_new && !valid_code {
        m.note = "부품 코드는 영문 대문자·숫자·하이픈 1~12자로 적어 주세요".into();
        return (m, vec![]);
    }
    if v.name.is_empty() {
        m.note = "부품 이름을 넣으세요 (1~40자)".into();
        return (m, vec![]);
    }
    let mut body = vec![("code", Py::from(code.as_str())), ("name", Py::from(v.name.as_str())), ("note", Py::from(v.note.as_str())), ("new", Py::Bool(is_new))];
    let mut faces = None;
    if !v.faces.is_empty() {
        match v.faces.parse::<usize>() {
            Ok(n) if v.faces.len() == 1 && (1..=6).contains(&n) => {
                faces = Some(n);
                body.push(("faces", Py::from(n)));
            }
            _ => {
                m.note = "면 수는 1~6 사이 정수로 넣으세요".into();
                return (m, vec![]);
            }
        }
    }
    if let (false, Some(u), Some(n)) = (is_new, open_unit(st), faces) {
        if ok < 1 && code == cur_code(st) && num(u.at("n")) != n as f64 {
            let q = format!(
                "지금 부품은 {}면 가운데 {}면을 검사했습니다. 면 수를 {n}면으로 바꾸면 여기서 닫히고 1면부터 다시 시작합니다. 바꿀까요? 저장된 기록과 사진은 그대로 남습니다.",
                text(u.at("n")),
                text(u.at("done"))
            );
            return ask(m, q, Msg::SaveProduct { ok });
        }
    }
    if let Some(n) = faces {
        if !is_new && ok < 2 && m.face > n && face_dirty(&m) {
            return ask(m, REG_LEAVE, Msg::SaveProduct { ok: ok.max(1) });
        }
    }
    m.busy = true;
    post(m, "/api/products", dict(body), After::SaveProduct { new: is_new, code })
}

fn save_face(m: Model, ctl: bool, ok: u8) -> (Model, Vec<Action>) {
    let mut m = m;
    if !ctl || m.busy || !face_dirty(&m) {
        return (m, vec![]);
    }
    let (code, k, n) = (m.code.clone(), m.face, m.circles.len());
    let t = count_text(&m.count);
    let count = if !t.is_empty() {
        match t.parse::<i64>() {
            Ok(c) if t.len() <= 2 && t.bytes().all(|b| b.is_ascii_digit()) => c,
            _ => {
                m.msg = "나사 수는 0~99 사이 정수로 넣으세요".into();
                return (m, vec![]);
            }
        }
    } else if size(&m).is_none() {
        m.msg = "나사 수는 0~99 사이 정수로 넣으세요".into();
        return (m, vec![]);
    } else {
        n as i64
    };
    if ok < 1 && m.draft.is_some() && def(&m).is_some() {
        return ask(m, format!("{code} {k}면 정의를 바꿉니다. 등록해 둔 사진도 바뀝니다. 바꿀까요?"), Msg::SaveFace { ok });
    }
    let only = m.draft.is_none() && same_circles(&m.circles, &circles_of(def(&m)));
    m.busy = true;
    m.msg = "저장하는 중...".into();
    let after = After::SaveFace { k, count, n };
    if only {
        post(m, "/api/define/count", dict(vec![("product", Py::from(code.as_str())), ("face", Py::from(k)), ("count", Py::Int(count as i128))]), after)
    } else {
        let circles = Py::List(m.circles.iter().map(|c| Py::List(c.iter().map(|v| Py::Float(*v)).collect())).collect());
        let mut body = vec![("product", Py::from(code.as_str())), ("face", Py::from(k)), ("circles", circles), ("count", Py::Int(count as i128))];
        if let Some(d) = &m.draft {
            body.push(("draft", d.at("draft").clone()));
        }
        post(m, "/api/define/save", dict(body), after)
    }
}

pub fn is_draft(path: &str) -> bool {
    matches!(path.split('?').next().unwrap_or(path), "/api/define/draft/camera" | "/api/define/draft/upload")
}

pub fn drafting(m: &Model, inbox: &[Msg]) -> bool {
    let sent = m.wait.iter().filter(|w| is_draft(&w.0)).count();
    let got = inbox.iter().filter(|x| matches!(x, Msg::Reply { path, .. } if is_draft(path))).count();
    sent > got
}

fn on_reply(m: Model, path: &str, body: &Py, st: &Py) -> (Model, Vec<Action>) {
    let mut m = m;
    let base = path.split('?').next().unwrap_or(path);
    let Some(i) = m.wait.iter().position(|w| w.0 == base) else { return (m, vec![]) };
    let (_, seq, after) = m.wait.remove(i);
    let stale = !m.open || seq != m.seq;
    let err = error_of(body);
    match after {
        After::List { prod, face, say, note } => {
            if stale {
                return (m, vec![]);
            }
            m.busy = false;
            match err {
                Some(e) => {
                    m.info = None;
                    m.err = e;
                }
                None => {
                    m.info = Some(body.clone());
                    m.err.clear();
                    let mut face = face;
                    if m.face > defs(&m).len() {
                        m.face = 1;
                        face = true;
                    }
                    if prod {
                        m = fill_product(m);
                    }
                    if face {
                        let k = m.face;
                        m = show_face(m, k);
                    }
                }
            }
            if let Some(t) = say {
                m.msg = t;
            }
            if let Some(t) = note {
                m.note = t;
            }
            (m, vec![])
        }
        After::SaveProduct { new, code } => {
            if stale {
                return (m, vec![]);
            }
            match err {
                Some(e) => {
                    m.busy = false;
                    m.note = e;
                    (m, vec![])
                }
                None if new => {
                    let (mut m, a) = go(m, code.clone(), 1);
                    m.busy = true;
                    patch_list(&mut m, None, Some(format!("부품 {code}: 저장했습니다. 1면부터 사진을 넣으세요")));
                    (m, a)
                }
                None => {
                    m.busy = true;
                    get_list(m, true, false, None, Some(format!("부품 {code}: 저장했습니다")))
                }
            }
        }
        After::DeleteProduct { code } => {
            if stale {
                return (m, vec![]);
            }
            match err {
                Some(e) => {
                    m.busy = false;
                    m.note = e;
                    (m, vec![])
                }
                None => {
                    m.msg.clear();
                    let (mut m, a) = go(m, cur_code(st), 1);
                    let t = format!("{code} 부품을 지웠습니다. 검사 기록과 검사 사진은 그대로 남습니다");
                    if a.is_empty() {
                        m.busy = false;
                        m.note = t;
                    } else {
                        m.busy = true;
                        patch_list(&mut m, None, Some(t));
                    }
                    (m, a)
                }
            }
        }
        After::Draft => {
            if stale {
                return (m, vec![]);
            }
            m.busy = false;
            match err {
                Some(e) => m.msg = e,
                None => {
                    m.cam = false;
                    m.circles = circles_of(Some(body));
                    m.draft = Some(body.clone());
                    m.count = m.circles.len().to_string();
                    m.msg = if m.circles.is_empty() {
                        "나사를 찾지 못했습니다. 사진에서 나사를 눌러 원을 넣을 수 있습니다".into()
                    } else {
                        format!("나사 {}개를 찾았습니다. 원을 확인하고 이 면 저장을 누르세요", m.circles.len())
                    };
                }
            }
            (m, vec![])
        }
        After::SaveFace { k, count, n } => {
            if stale {
                return (m, vec![]);
            }
            match err {
                Some(e) => {
                    m.busy = false;
                    m.msg = e;
                    (m, vec![])
                }
                None => {
                    let t = format!("{k}면을 저장했습니다 · 나사 수 {count}개{}", if n > 0 && count != n as i64 { " · 나사 자리 수와 달라 나사 수로만 비교합니다" } else { "" });
                    get_list(m, false, true, Some(t), None)
                }
            }
        }
        After::ClearFace { k } => {
            if stale {
                return (m, vec![]);
            }
            match err {
                Some(e) => {
                    m.busy = false;
                    m.msg = e;
                    (m, vec![])
                }
                None => get_list(m, false, true, Some(format!("{k}면 정의를 지웠습니다")), None),
            }
        }
    }
}

fn patch_list(m: &mut Model, say: Option<String>, note: Option<String>) {
    if let Some((_, _, After::List { say: s, note: n, .. })) = m.wait.last_mut() {
        *s = say;
        *n = note;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub src: String,
    pub note: String,
    pub badge: String,
    pub fit: Option<[f64; 2]>,
    pub draw: bool,
    pub can: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub ctl: bool,
    pub is_new: bool,
    pub products: Vec<(String, String)>,
    pub product_at: usize,
    pub product_enabled: bool,
    pub new_enabled: bool,
    pub code_enabled: bool,
    pub fields_enabled: bool,
    pub faces_hint: String,
    pub save_product: bool,
    pub save_product_big: bool,
    pub del_product: bool,
    pub del_why: String,
    pub note: String,
    pub note_say: bool,
    pub faces: Vec<FaceCell>,
    pub sum: String,
    pub face_name: String,
    pub dirty: bool,
    pub count_enabled: bool,
    pub spots: String,
    pub diff: bool,
    pub info: String,
    pub info_tip: String,
    pub cam_enabled: bool,
    pub cam_on: bool,
    pub shoot_enabled: bool,
    pub reset_enabled: bool,
    pub save_enabled: bool,
    pub save_big: bool,
    pub clear_enabled: bool,
    pub stage: Stage,
}

pub fn info_text(m: &Model, d: Option<&Py>, sz: Option<[f64; 2]>) -> String {
    if m.code.is_empty() || m.info.is_none() {
        return String::new();
    }
    let wh = sz.map(|s| format!("{}x{}", js::number(s[0]), js::number(s[1]))).unwrap_or_default();
    if let Some(dr) = &m.draft {
        let src = if truthy(dr.at("file")) { text(dr.at("file")) } else if truthy(dr.at("source")) { text(dr.at("source")) } else { String::new() };
        let parts = [format!("넣은 사진 · {src}").trim().to_string(), wh, format!("모델이 찾은 나사 {}개", val(dr.at("found"))), "저장 전".into()];
        return parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ");
    }
    let Some(d) = d else { return "정의 없음".into() };
    let size = if sz.is_some() { format!("등록한 사진 크기 {wh}") } else { "나사 수만 등록".into() };
    let created = if truthy(d.at("created")) { format!(" · {} 등록", short_time(d.at("created"))) } else { String::new() };
    format!("{size}{created}")
}

pub fn stage(m: &Model, ctl: bool) -> Stage {
    let d = def(m);
    let sz = size(m);
    let mut s = Stage { src: String::new(), note: String::new(), badge: String::new(), fit: None, draw: false, can: false };
    if m.code.is_empty() {
        s.note = "새 부품: 위 칸에 코드, 이름, 면 수를 적고 부품 저장을 누르세요".into();
    } else if m.info.is_none() {
        s.note = if m.err.is_empty() { "불러오는 중...".into() } else { m.err.clone() };
    } else if m.cam {
        s.badge = "카메라 화면".into();
        s.fit = if m.cam_err.is_empty() { m.cam_size } else { None };
        s.note = if !m.cam_err.is_empty() {
            m.cam_err.clone()
        } else if m.cam_size.is_none() {
            "카메라 화면을 받는 중...".into()
        } else {
            String::new()
        };
    } else if let Some(dr) = &m.draft {
        s.src = if truthy(dr.at("photo")) { text(dr.at("photo")) } else { String::new() };
        s.fit = sz;
        s.badge = "넣은 사진 · 저장 전".into();
    } else if sz.is_some() {
        s.src = d.filter(|d| truthy(d.at("photo"))).map(|d| photo_url(&m.code, m.face, d)).unwrap_or_default();
        s.fit = sz;
    } else {
        s.note = "사진 찍기 또는 사진 파일로 이 면의 사진을 넣으세요".into();
    }
    if !m.cam && !s.src.is_empty() && m.bad == s.src {
        s.badge = "면 사진을 불러오지 못했습니다".into();
    }
    s.draw = !m.cam && sz.is_some();
    s.can = s.draw && !m.busy && ctl;
    s
}

pub fn screen(m: &Model, st: &Py) -> Screen {
    let ctl = truthy(st.at("can_control"));
    let is_new = m.code.is_empty();
    let info = if is_new { None } else { m.info.as_ref() };
    let p = info.map(|i| i.at("product")).filter(|p| truthy(p));
    let cur = cur_code(st);
    let off = !ctl || m.busy;
    let fd = face_dirty(m);
    let pd = prod_dirty(m);
    let sz = size(m);
    let n = m.circles.len();
    let t = count_text(&m.count);
    let mut lst: Vec<Py> = list(st.at("products")).to_vec();
    if !is_new && !lst.iter().any(|q| js::is_str(q.at("code"), &m.code)) {
        lst.push(p.cloned().unwrap_or_else(|| dict(vec![("code", Py::from(m.code.as_str()))])));
    }
    let mut products: Vec<(String, String)> = lst
        .iter()
        .map(|q| {
            let faces = if truthy(q.at("faces")) { format!(" · {}면", text(q.at("faces"))) } else { String::new() };
            let now = if js::is_str(q.at("code"), &cur) { " (지금 부품)" } else { "" };
            (text(q.at("code")), format!("{}{faces}{now}", code_name(q)))
        })
        .collect();
    if is_new {
        products.insert(0, (String::new(), "새 부품".into()));
    }
    let product_at = products.iter().position(|o| o.0 == m.code).unwrap_or(0);
    let can_del = info.is_some_and(|i| matches!(i.at("removable"), Py::Bool(true)));
    let why = match info {
        Some(i) if !can_del => or_empty(i.at("remove_note")),
        _ => String::new(),
    };
    let note = if !m.note.is_empty() {
        m.note.clone()
    } else if is_new {
        "코드는 영문 대문자·숫자·하이픈 1~12자, 이름은 1~40자입니다. 면 수를 비우면 6면입니다".into()
    } else if info.is_none() {
        String::new()
    } else if !why.is_empty() {
        why.clone()
    } else {
        format!("지금 부품은 {cur} 입니다. 여기서 부품을 골라도 검사할 부품은 바뀌지 않습니다 (설정의 지금 부품에서 고릅니다)")
    };
    let faces = defs(m)
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let c = if truthy(x) { is_num(x.at("count")).map(|_| text(x.at("count"))) } else { None };
            FaceCell {
                k: i + 1,
                label: format!("{}면", i + 1),
                tip: format!("{}면{}", i + 1, c.as_ref().map(|c| format!(" · 나사 수 {c}")).unwrap_or_else(|| " · 정의 없음".into())),
                text: c.unwrap_or_else(|| "-".into()),
                small: false,
                on: i + 1 == m.face,
                none: !truthy(x),
                gap: false,
                disabled: false,
            }
        })
        .collect();
    let d = def(m);
    Screen {
        ctl,
        is_new,
        products,
        product_at,
        product_enabled: !m.busy,
        new_enabled: !off,
        code_enabled: !off && is_new,
        fields_enabled: !off && (is_new || p.is_some()),
        faces_hint: if is_new { "6".into() } else { String::new() },
        save_product: !off && (is_new || (p.is_some() && pd)),
        save_product_big: pd,
        del_product: !off && can_del,
        del_why: why,
        note_say: !m.note.is_empty(),
        note,
        faces,
        sum: info.map(|i| format!("나사 수 합계 {}", is_num(i.at("total")).map(js::number).unwrap_or_else(|| "0".into()))).unwrap_or_default(),
        face_name: if is_new { "새 부품".into() } else { format!("{} {}면", m.code, m.face) },
        dirty: fd,
        count_enabled: !off && info.is_some(),
        spots: if info.is_none() {
            String::new()
        } else if sz.is_some() {
            format!("나사 자리 {n}곳")
        } else {
            "나사 자리 없음 (면 사진 없음)".into()
        },
        diff: info.is_some() && n > 0 && !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) && t.parse::<f64>().ok() != Some(n as f64),
        info: info_text(m, d, sz),
        info_tip: if sz.is_some() { "나사 자리는 검사하는 사진의 크기가 이 크기와 같을 때만 비교에 쓰입니다".into() } else { String::new() },
        cam_enabled: !m.busy && info.is_some(),
        cam_on: m.cam,
        shoot_enabled: !off && info.is_some(),
        reset_enabled: !off && info.is_some() && changed(m),
        save_enabled: !off && fd,
        save_big: fd,
        clear_enabled: !off && d.is_some(),
        stage: stage(m, ctl),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::loads;

    fn p(s: &str) -> Py {
        loads(s).unwrap()
    }

    fn st() -> Py {
        p(r#"{"can_control": true, "product": {"code": "PART-01"}, "products": [{"code": "PART-01", "name": "Part 01", "faces": 6}],
              "unit": {"n": 6, "done": 0, "fresh": false, "faces": []}}"#)
    }

    const LIST: &str = r#"{"product": {"code": "PART-01", "name": "Part 01", "note": "sample", "faces": 6}, "current": "PART-01",
        "definitions": [
            {"face": 1, "count": 7, "photo": true, "photo_v": 17, "size": [5712, 4284], "created": "2026-01-02T03:04:05",
             "circles": [[0.3, 0.5, 0.026], [0.75, 0.2, 0.024]]},
            {"face": 2, "count": 3, "photo": false, "size": null, "circles": []},
            null],
        "total": 10, "removable": false, "remove_note": "부품이 하나뿐이라 지울 수 없습니다"}"#;

    fn opened() -> Model {
        let (m, a) = update(Model::default(), Msg::Open, &st());
        assert_eq!(a, vec![Action::bare("/api/define/list?product=PART-01")]);
        let (m, a) = update(m, Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(LIST) }, &st());
        assert!(a.is_empty());
        m
    }

    #[test]
    fn drafting_from_the_request_to_its_reply_even_with_the_window_closed() {
        assert!(is_draft("/api/define/draft/camera") && is_draft("/api/define/draft/upload") && is_draft("/api/define/draft/upload?name=a%20b.jpg"));
        for other in ["/api/define/draft.jpg?id=1", "/api/define/draft", "/api/define/save", "/api/capture", "/api/define/draft/camera/x", ""] {
            assert!(!is_draft(other), "{other}");
        }
        let m = opened();
        assert!(!drafting(&m, &[]));
        let (m, a) = update(m, Msg::Shoot { ok: 0 }, &st());
        assert_eq!(a, vec![Action::bare("/api/define/draft/camera")]);
        assert!(drafting(&m, &[]));
        let other = Msg::Reply { path: "/api/define/list?product=PART-01".into(), req: Py::Null, body: p(LIST) };
        assert!(drafting(&m, &[other.clone(), Msg::Confirm(true), Msg::Close { ok: 0 }]));
        let (closed, _) = update(m.clone(), Msg::Close { ok: 1 }, &st());
        assert!(!closed.open && !closed.busy);
        assert!(drafting(&closed, &[]) && drafting(&closed, &[other.clone()]));
        let reply = Msg::Reply { path: "/api/define/draft/camera".into(), req: Py::Null, body: p(r#"{"error": "카메라 화면이 없습니다"}"#) };
        assert!(!drafting(&closed, &[other, reply.clone()]));
        let (m2, _) = update(closed, Msg::Open, &st());
        let (m2, a) = update(m2, reply.clone(), &st());
        assert!(a.is_empty() && !drafting(&m2, &[]));
        assert!(!drafting(&m, &[reply.clone()]));
        let (m, _) = update(m, reply, &st());
        assert!(!drafting(&m, &[]) && !m.busy);
        let mut m = m;
        m.path = "/tmp/사진 1.jpg".into();
        let (m, a) = update(m, Msg::Upload { ok: 0 }, &st());
        assert!(a.len() == 1 && a[0].path.starts_with("/api/define/draft/upload?name="), "{a:?}");
        assert!(drafting(&m, &[]));
        assert!(!drafting(&m, &[Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(r#"{"error": "x"}"#) }]));
        let (m, a) = update(opened(), Msg::ClearFace { ok: 1 }, &st());
        assert_eq!(a.len(), 1);
        assert!(m.busy && !drafting(&m, &[]));
    }

    #[test]
    fn late_list_reply_after_reopen_is_dropped() {
        let s = p(r#"{"can_control": true, "product": {"code": "PART-01"}, "products": [{"code": "PART-01", "name": "Part 01", "faces": 6}, {"code": "B", "name": "b", "faces": 1}],
              "unit": {"n": 6, "done": 0, "fresh": false, "faces": []}}"#);
        let (m, _) = update(Model::default(), Msg::Open, &s);
        let (m, _) = update(m, Msg::Reply { path: "/api/define/list?product=PART-01".into(), req: Py::Null, body: p(LIST) }, &s);
        let (m, a) = update(m, Msg::PickProduct { code: "B".into(), ok: 0 }, &s);
        assert_eq!(a, vec![Action::bare("/api/define/list?product=B")]);
        let (m, _) = update(m, Msg::Close { ok: 0 }, &s);
        assert!(!m.open);
        let (m, a) = update(m, Msg::Open, &s);
        assert_eq!(a, vec![Action::bare("/api/define/list?product=PART-01")]);
        let lb = r#"{"product": {"code": "B", "name": "b", "faces": 1}, "definitions": [{"face": 1, "count": 3, "circles": []}], "total": 3}"#;
        let (m, _) = update(m, Msg::Reply { path: "/api/define/list?product=B".into(), req: Py::Null, body: p(lb) }, &s);
        assert!(m.info.is_none(), "B 의 옛 답은 버린다");
        let (m, _) = update(m, Msg::Reply { path: "/api/define/list?product=PART-01".into(), req: Py::Null, body: p(LIST) }, &s);
        assert_eq!(m.code, "PART-01");
        assert_eq!(text(m.info.as_ref().unwrap().at("product").at("code")), "PART-01");
        assert_eq!(m.count, "7");
        assert!(m.wait.is_empty());
    }

    #[test]
    fn open_shows_current_product_face1() {
        let m = opened();
        assert_eq!(m.form, ProdForm { code: "PART-01".into(), name: "Part 01".into(), note: "sample".into(), faces: "6".into() });
        assert_eq!(m.count, "7");
        assert_eq!(m.circles.len(), 2);
        let s = screen(&m, &st());
        assert_eq!(s.products, vec![("PART-01".to_string(), "PART-01 Part 01 · 6면 (지금 부품)".to_string())]);
        assert_eq!(s.note, "부품이 하나뿐이라 지울 수 없습니다");
        assert!(!s.del_product && !s.save_product && !s.dirty && !s.reset_enabled && !s.save_enabled && s.clear_enabled);
        assert_eq!(s.faces.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["7", "3", "-"]);
        assert!(s.faces[0].on && s.faces[2].none);
        assert_eq!(s.faces[2].tip, "3면 · 정의 없음");
        assert_eq!(s.sum, "나사 수 합계 10");
        assert_eq!(s.face_name, "PART-01 1면");
        assert_eq!(s.spots, "나사 자리 2곳");
        assert_eq!(s.info, "등록한 사진 크기 5712x4284 · 01-02 03:04 등록");
        assert_eq!(s.stage.src, "/api/define/photo?product=PART-01&face=1&v=17");
        assert!(s.stage.draw && s.stage.can);
    }

    #[test]
    fn face_without_photo_and_without_definition() {
        let m = opened();
        let (m, _) = update(m, Msg::Face { k: 2, ok: 0 }, &st());
        let s = screen(&m, &st());
        assert_eq!((s.spots.as_str(), s.info.as_str()), ("나사 자리 없음 (면 사진 없음)", "나사 수만 등록"));
        assert_eq!(s.stage.note, "사진 찍기 또는 사진 파일로 이 면의 사진을 넣으세요");
        let (m, _) = update(m, Msg::Face { k: 3, ok: 0 }, &st());
        let s = screen(&m, &st());
        assert_eq!(s.info, "정의 없음");
        assert!(!s.clear_enabled);
        let (m2, _) = update(m.clone(), Msg::Face { k: 4, ok: 0 }, &st());
        assert_eq!(m2.face, 3, "없는 면은 열지 않는다");
    }

    #[test]
    fn press_removes_or_adds_like_js() {
        let c = vec![[0.3, 0.25, 0.031], [0.7, 0.3, 0.028], [0.5, 0.5, 0.03], [0.25, 0.75, 0.031]];
        let size = [4284.0, 5712.0];
        let fit = [445.75, 210.0, 616.5, 822.0];
        let near = REG_TOUCH / fit[2];
        let c2 = press(&c, size, (631.0 - fit[0]) / fit[2], (416.0 - fit[1]) / fit[3], near).unwrap();
        assert_eq!(c2, c[1..].to_vec());
        let c3 = press(&c2, size, (754.0 - fit[0]) / fit[2], (908.0 - fit[1]) / fit[3], near).unwrap();
        assert_eq!(c3[3], [0.5, 0.8490896358543417, 0.03011204481792717]);
    }

    #[test]
    fn press_edge_cases() {
        let size = [100.0, 50.0];
        let one = press(&[], size, 0.5, 0.5, 0.01).unwrap();
        assert_eq!(one, vec![[0.5, 0.5, 0.03]], "원이 없으면 사진 너비의 3%");
        let two = vec![[0.5, 0.5, 0.2], [0.55, 0.5, 0.2]];
        assert_eq!(press(&two, size, 0.56, 0.5, 0.0).unwrap(), vec![[0.5, 0.5, 0.2]]);
        let c = vec![[0.5, 0.5, 0.3]];
        assert_eq!(press(&c, size, 0.5, 1.0, 0.0).unwrap(), Vec::<Circle>::new(), "0.5 × 50/100 = 0.25 ≤ 0.3: 원 안");
        let tiny = vec![[0.5, 0.5, 0.001]];
        assert!(press(&tiny, size, 0.505, 0.5, 0.01).unwrap().is_empty());
        let ev = vec![[0.1, 0.1, 0.02], [0.9, 0.9, 0.04]];
        assert_eq!(press(&ev, size, 0.5, 0.2, 0.0).unwrap()[2], [0.5, 0.2, 0.03]);
        let small = vec![[0.1, 0.1, 0.001]];
        assert_eq!(press(&small, size, 0.5, 0.5, 0.0).unwrap()[1][2], 0.01, "1px 밑은 1px (1/100)");
        let full: Vec<Circle> = (0..REG_MAX).map(|i| [i as f64 / 1000.0, 0.0, 0.0001]).collect();
        assert_eq!(press(&full, size, 0.9, 0.9, 0.0), Err("원은 99개까지 넣을 수 있습니다".into()));
        let nan = vec![[f64::NAN, 0.1, f64::NAN], [0.2, 0.2, 0.05]];
        assert_eq!(press(&nan, size, 0.9, 0.9, 0.0).unwrap().len(), 3);
    }

    #[test]
    fn edit_circles_makes_face_dirty_and_reset() {
        let m = opened();
        let (m, _) = update(m, Msg::Press { fx: 0.3, fy: 0.5, near: 0.0 }, &st());
        assert_eq!(m.circles.len(), 1);
        assert_eq!(m.count, "1", "원을 빼면 나사 수 칸이 원의 수로");
        let s = screen(&m, &st());
        assert!(s.dirty && s.save_enabled && s.save_big && s.reset_enabled);
        assert_eq!(s.spots, "나사 자리 1곳");
        let (m, _) = update(m, Msg::Reset, &st());
        assert_eq!((m.circles.len(), m.count.as_str(), m.msg.as_str()), (2, "7", "저장된 정의로 되돌렸습니다"));
        assert!(!screen(&m, &st()).dirty);
    }

    #[test]
    fn count_text_like_number_input() {
        assert_eq!(count_text("08"), "8");
        assert_eq!(count_text(" 7 "), "7");
        assert_eq!(count_text(""), "");
        assert_eq!(count_text("abc"), "?", "숫자가 아닌 글은 badInput");
        assert_eq!(count_text("1e1"), "1e1", "맞는 소수 글은 그대로 (저장할 때 막는다)");
        assert_eq!(count_text("100"), "100");
        assert_eq!(count_text("+3"), "?", "+ 로 시작하면 맞지 않는 글");
        assert_eq!(count_text(".5"), ".5");
        assert_eq!(count_text("5."), "?");
        assert_eq!(count_text("-2"), "-2");
    }

    #[test]
    fn count_differs_from_spots() {
        let m = opened();
        let (m, _) = update(m, Msg::Count("5".into()), &st());
        let s = screen(&m, &st());
        assert!(s.diff && s.dirty);
        let (m, a) = update(m, Msg::SaveFace { ok: 0 }, &st());
        assert_eq!(a, vec![Action::new("/api/define/count", p(r#"{"product": "PART-01", "face": 1, "count": 5}"#))], "원은 그대로면 나사 수만");
        assert_eq!(m.msg, "저장하는 중...");
        assert!(m.busy);
        let (m, a) = update(m, Msg::Reply { path: "/api/define/count".into(), req: a[0].body.clone(), body: p(r#"{"ok": true}"#) }, &st());
        assert_eq!(a, vec![Action::bare("/api/define/list?product=PART-01")]);
        let (m, _) = update(m, Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(LIST) }, &st());
        assert_eq!(m.msg, "1면을 저장했습니다 · 나사 수 5개 · 나사 자리 수와 달라 나사 수로만 비교합니다");
        assert!(!m.busy);
    }

    #[test]
    fn save_face_checks_count() {
        let m = opened();
        let (m, _) = update(m, Msg::Count("abc".into()), &st());
        let (m, a) = update(m, Msg::SaveFace { ok: 0 }, &st());
        assert!(a.is_empty());
        assert_eq!(m.msg, "나사 수는 0~99 사이 정수로 넣으세요");
        let (m, _) = update(m, Msg::Count("100".into()), &st());
        let (m, a) = update(m, Msg::SaveFace { ok: 0 }, &st());
        assert!(a.is_empty() && m.msg.starts_with("나사 수는"));
        let (m, _) = update(m, Msg::Count("7".into()), &st());
        let (m, _) = update(m, Msg::Face { k: 2, ok: 0 }, &st());
        let (m, _) = update(m, Msg::Count("".into()), &st());
        let (m, a) = update(m, Msg::SaveFace { ok: 0 }, &st());
        assert!(a.is_empty() && m.msg.starts_with("나사 수는"));
    }

    #[test]
    fn leaving_dirty_face_asks_first() {
        let m = opened();
        let (m, _) = update(m, Msg::Count("3".into()), &st());
        let (m, a) = update(m, Msg::Face { k: 2, ok: 0 }, &st());
        assert!(a.is_empty());
        assert_eq!(m.ask.as_ref().map(|q| q.0.as_str()), Some(REG_LEAVE));
        assert_eq!(m.face, 1);
        let (m2, _) = update(m.clone(), Msg::Confirm(false), &st());
        assert_eq!((m2.face, m2.count.as_str()), (1, "3"), "아니오면 그대로");
        let (m3, _) = update(m, Msg::Confirm(true), &st());
        assert_eq!((m3.face, m3.count.as_str()), (2, "3"), "예면 버리고 연다");
        let (m4, _) = update(m3.clone(), Msg::Count("9".into()), &st());
        let (m5, _) = update(m4, Msg::Close { ok: 0 }, &st());
        assert!(m5.open && m5.ask.is_some(), "닫기도 먼저 묻는다");
        let (m6, _) = update(m5, Msg::Confirm(true), &st());
        assert!(!m6.open);
    }

    #[test]
    fn draft_from_camera_then_save() {
        let m = opened();
        let (m, a) = update(m, Msg::Shoot { ok: 0 }, &st());
        assert_eq!(a, vec![Action::new("/api/define/draft/camera", Py::Dict(Dict::new()))]);
        assert_eq!(m.msg, "카메라 화면에서 나사를 찾는 중...");
        let draft = r#"{"ok": true, "draft": 99, "size": [1280, 800], "count": 1, "found": 1, "photo": "/api/define/draft.jpg?id=99", "source": "사진 찍기", "circles": [[0.5, 0.5, 0.02]]}"#;
        let (m, _) = update(m, Msg::Reply { path: "/api/define/draft/camera".into(), req: Py::Null, body: p(draft) }, &st());
        assert_eq!(m.msg, "나사 1개를 찾았습니다. 원을 확인하고 이 면 저장을 누르세요");
        let s = screen(&m, &st());
        assert_eq!(s.info, "넣은 사진 · 사진 찍기 · 1280x800 · 모델이 찾은 나사 1개 · 저장 전");
        assert_eq!((s.stage.src.as_str(), s.stage.badge.as_str()), ("/api/define/draft.jpg?id=99", "넣은 사진 · 저장 전"));
        assert!(s.dirty && s.save_enabled && !s.reset_enabled, "넣은 사진은 저장 전까지 늘 저장 안 됨");
        let (m, a) = update(m, Msg::SaveFace { ok: 0 }, &st());
        assert!(a.is_empty());
        assert_eq!(m.ask.as_ref().unwrap().0, "PART-01 1면 정의를 바꿉니다. 등록해 둔 사진도 바뀝니다. 바꿀까요?");
        let (_, a) = update(m, Msg::Confirm(true), &st());
        assert_eq!(a, vec![Action::new("/api/define/save", p(r#"{"product": "PART-01", "face": 1, "circles": [[0.5, 0.5, 0.02]], "count": 1, "draft": 99}"#))]);
    }

    #[test]
    fn upload_by_path() {
        let m = opened();
        let (m, a) = update(m, Msg::Upload { ok: 0 }, &st());
        assert!(a.is_empty(), "경로가 없으면 보내지 않는다");
        let (m, _) = update(m, Msg::PickFile, &st());
        assert!(m.path_open);
        let (m, _) = update(m, Msg::Path("/home/u/사진 1.jpg".into()), &st());
        let (m, a) = update(m, Msg::Upload { ok: 0 }, &st());
        assert_eq!(a, vec![Action::new("/api/define/draft/upload?name=%EC%82%AC%EC%A7%84%201.jpg", p(r#"{"path": "/home/u/사진 1.jpg"}"#))]);
        assert_eq!(m.msg, "사진에서 나사를 찾는 중: 사진 1.jpg");
        assert!(!m.path_open, "보내면 고르기는 닫힌다");
        let (m, _) = update(m, Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(r#"{"error": "사진을 읽을 수 없습니다"}"#) }, &st());
        assert_eq!(m.msg, "사진을 읽을 수 없습니다");
        assert!(!m.busy);
    }

    #[test]
    fn chooser_closes_on_cancel_and_stays_while_asked() {
        let m = opened();
        let (m, _) = update(m, Msg::PickFile, &st());
        let (m, a) = update(m, Msg::PickClose, &st());
        assert!(!m.path_open && a.is_empty());
        let (m, _) = update(m, Msg::PickClose, &st());
        assert!(!m.path_open);
        let (m, _) = update(m, Msg::PickFile, &st());
        let (m, _) = update(m, Msg::Press { fx: 0.9, fy: 0.9, near: 0.01 }, &st());
        let (m, _) = update(m, Msg::Path("/a/b.jpg".into()), &st());
        let (m, a) = update(m, Msg::Upload { ok: 0 }, &st());
        assert!(a.is_empty() && m.ask.is_some() && m.path_open);
        let (m, a) = update(m.clone(), Msg::Confirm(false), &st());
        assert!(a.is_empty() && m.ask.is_none() && m.path_open);
        let (m, _) = update(m, Msg::Upload { ok: 0 }, &st());
        let (m, a) = update(m, Msg::Confirm(true), &st());
        assert_eq!(a.len(), 1);
        assert!(!m.path_open);
    }

    #[test]
    fn new_product_flow() {
        let m = opened();
        let (m, a) = update(m, Msg::New { ok: 0 }, &st());
        assert!(a.is_empty() && m.code.is_empty() && m.focus_code);
        let s = screen(&m, &st());
        assert_eq!(s.products[0], (String::new(), "새 부품".to_string()));
        assert_eq!(s.note, "코드는 영문 대문자·숫자·하이픈 1~12자, 이름은 1~40자입니다. 면 수를 비우면 6면입니다");
        assert_eq!(s.stage.note, "새 부품: 위 칸에 코드, 이름, 면 수를 적고 부품 저장을 누르세요");
        assert!(s.save_product && s.code_enabled && !s.save_product_big && !s.cam_enabled);
        assert_eq!((s.face_name.as_str(), s.faces_hint.as_str(), s.spots.as_str(), s.info.as_str()), ("새 부품", "6", "", ""));
        let (m, a) = update(m, Msg::SaveProduct { ok: 0 }, &st());
        assert!(a.is_empty());
        assert_eq!(m.note, "부품 코드는 영문 대문자·숫자·하이픈 1~12자로 적어 주세요");
        let (m, _) = update(m, Msg::Typed(ProdForm { code: " part-02 ".into(), name: "".into(), note: "".into(), faces: "".into() }), &st());
        assert!(m.note.is_empty(), "적으면 안내를 지운다");
        assert!(screen(&m, &st()).save_product_big);
        let (m, _) = update(m, Msg::SaveProduct { ok: 0 }, &st());
        assert_eq!(m.note, "부품 이름을 넣으세요 (1~40자)");
        let (m, _) = update(m, Msg::Typed(ProdForm { code: "part-02".into(), name: "B".into(), note: "".into(), faces: "7".into() }), &st());
        let (m, _) = update(m, Msg::SaveProduct { ok: 0 }, &st());
        assert_eq!(m.note, "면 수는 1~6 사이 정수로 넣으세요");
        let (m, _) = update(m, Msg::Typed(ProdForm { code: "part-02".into(), name: "B".into(), note: "x".into(), faces: "2".into() }), &st());
        let (m, a) = update(m, Msg::SaveProduct { ok: 0 }, &st());
        assert_eq!(a, vec![Action::new("/api/products", p(r#"{"code": "PART-02", "name": "B", "note": "x", "new": true, "faces": 2}"#))]);
        let (m, a) = update(m, Msg::Reply { path: "/api/products".into(), req: a[0].body.clone(), body: p(r#"{"ok": true}"#) }, &st());
        assert_eq!(a, vec![Action::bare("/api/define/list?product=PART-02")]);
        assert_eq!(m.code, "PART-02");
        let lb = r#"{"product": {"code": "PART-02", "name": "B", "note": "x", "faces": 2}, "definitions": [null, null], "total": 0, "removable": true}"#;
        let (m, _) = update(m, Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(lb) }, &st());
        assert_eq!(m.note, "부품 PART-02: 저장했습니다. 1면부터 사진을 넣으세요");
        assert!(!m.busy);
        let s = screen(&m, &st());
        assert!(s.del_product && s.note_say);
        assert_eq!(s.products.last().unwrap().1, "PART-02 B · 2면", "상태에 아직 없는 부품도 고르기 칸에");
        assert_eq!(s.sum, "나사 수 합계 0");
    }

    #[test]
    fn delete_product_goes_to_current() {
        let m = opened();
        let (m, a) = update(m, Msg::DeleteProduct { ok: 0 }, &st());
        assert!(a.is_empty() && m.ask.is_none(), "지울 수 없는 부품은 묻지도 않는다");
        let lb = r#"{"product": {"code": "B", "name": "B"}, "definitions": [null], "total": 0, "removable": true}"#;
        let m = Model { code: "B".into(), info: Some(p(lb)), ..m };
        let (m, _) = update(m, Msg::DeleteProduct { ok: 0 }, &st());
        assert!(m.ask.as_ref().unwrap().0.starts_with("B 부품을 지울까요?"));
        let (m, a) = update(m, Msg::Confirm(true), &st());
        assert_eq!(a, vec![Action::new("/api/products/delete", p(r#"{"code": "B"}"#))]);
        let (m, a) = update(m, Msg::Reply { path: "/api/products/delete".into(), req: Py::Null, body: p(r#"{"ok": true}"#) }, &st());
        assert_eq!(a, vec![Action::bare("/api/define/list?product=PART-01")]);
        let (m, _) = update(m, Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(LIST) }, &st());
        assert_eq!(m.note, "B 부품을 지웠습니다. 검사 기록과 검사 사진은 그대로 남습니다");
    }

    #[test]
    fn changing_faces_of_open_unit_asks() {
        let s = p(r#"{"can_control": true, "product": {"code": "PART-01"}, "unit": {"n": 6, "done": 2, "fresh": false, "faces": []}}"#);
        let (m, a) = update(Model::default(), Msg::Open, &s);
        let (m, _) = update(m, Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(LIST) }, &s);
        let f = ProdForm { faces: "4".into(), ..m.form.clone() };
        let (m, _) = update(m, Msg::Typed(f), &s);
        let (m, a) = update(m, Msg::SaveProduct { ok: 0 }, &s);
        assert!(a.is_empty());
        assert!(m.ask.as_ref().unwrap().0.starts_with("지금 부품은 6면 가운데 2면을 검사했습니다. 면 수를 4면으로 바꾸면"));
        let (_, a) = update(m, Msg::Confirm(true), &s);
        assert_eq!(a, vec![Action::new("/api/products", p(r#"{"code": "PART-01", "name": "Part 01", "note": "sample", "new": false, "faces": 4}"#))]);
    }

    #[test]
    fn stale_reply_is_dropped() {
        let (m, a) = update(Model::default(), Msg::Open, &st());
        let (m, _) = update(m, Msg::PickProduct { code: "B".into(), ok: 0 }, &st());
        let (m, _) = update(m, Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(LIST) }, &st());
        assert!(m.info.is_none(), "앞 부품의 늦은 답은 버린다");
        assert_eq!(screen(&m, &st()).stage.note, "불러오는 중...");
    }

    #[test]
    fn camera_view() {
        let m = opened();
        let (m, _) = update(m, Msg::Cam, &st());
        let s = screen(&m, &st());
        assert_eq!((s.stage.badge.as_str(), s.stage.note.as_str()), ("카메라 화면", "카메라 화면을 받는 중..."));
        assert!(!s.stage.draw && s.cam_on);
        let (m, _) = update(m, Msg::CamFrame(Some([1280.0, 800.0])), &st());
        assert_eq!(screen(&m, &st()).stage.fit, Some([1280.0, 800.0]));
        let (m, _) = update(m, Msg::CamFrame(None), &st());
        let s = screen(&m, &st());
        assert_eq!((s.stage.note.as_str(), s.stage.fit), (REG_NO_CAM, None));
        let (m, _) = update(m, Msg::Press { fx: 0.5, fy: 0.5, near: 0.1 }, &st());
        assert_eq!(m.circles.len(), 2, "카메라 보기 중에는 원을 고치지 않는다");
    }

    #[test]
    fn view_only_window() {
        let s = p(r#"{"can_control": false, "product": {"code": "PART-01"}, "products": [{"code": "PART-01", "name": "Part 01", "faces": 6}]}"#);
        let (m, a) = update(Model::default(), Msg::Open, &s);
        let (m, _) = update(m, Msg::Reply { path: a[0].path.clone(), req: Py::Null, body: p(LIST) }, &s);
        let sc = screen(&m, &s);
        assert!(!sc.new_enabled && !sc.fields_enabled && !sc.shoot_enabled && !sc.clear_enabled && !sc.stage.can);
        assert!(sc.cam_enabled && sc.product_enabled, "카메라 보기와 부품 고르기는 보기 전용에서도 된다");
        let (m, _) = update(m, Msg::Press { fx: 0.5, fy: 0.5, near: 0.1 }, &s);
        assert_eq!(m.circles.len(), 2);
    }

    #[test]
    fn short_time_and_urls() {
        assert_eq!(short_time(&p("\"2024-09-21T10:20:30\"")), "09-21 10:20");
        assert_eq!(short_time(&Py::Null), "");
        assert_eq!(photo_url("A B", 2, &p(r#"{"photo_v": null}"#)), "/api/define/photo?product=A%20B&face=2&v=");
    }

    #[test]
    fn product_save_reply_that_came_while_closed_does_not_move_the_reopened_window() {
        let m = opened();
        let (m, _) = update(m, Msg::New { ok: 0 }, &st());
        let (m, _) = update(m, Msg::Typed(ProdForm { code: "part-02".into(), name: "B".into(), note: "".into(), faces: "2".into() }), &st());
        let (m, a) = update(m, Msg::SaveProduct { ok: 0 }, &st());
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].path, "/api/products");
        assert!(m.busy, "답을 기다린다");
        let (m, _) = update(m, Msg::Close { ok: 1 }, &st());
        assert!(!m.open);
        let (m, a) = update(m, Msg::Open, &st());
        assert_eq!(a, vec![Action::bare("/api/define/list?product=PART-01")]);
        let (m, a) = update(m, Msg::Reply { path: "/api/products".into(), req: Py::Null, body: p(r#"{"ok": true}"#) }, &st());
        assert!(a.is_empty(), "닫기 전 창이 보낸 요청의 답으로 새 요청을 보냈다: {a:?}");
        assert_eq!(m.code, "PART-01", "다시 연 창이 지금 부품이 아니라 닫기 전에 저장한 부품으로 넘어갔다");
        assert!(m.note.is_empty(), "닫기 전 창의 안내가 나왔다: {}", m.note);
        let (m, _) = update(m, Msg::Reply { path: "/api/define/list?product=PART-01".into(), req: Py::Null, body: p(LIST) }, &st());
        assert_eq!(m.code, "PART-01");
        assert!(!m.busy);
        assert_eq!(m.count, "7");
    }
}
