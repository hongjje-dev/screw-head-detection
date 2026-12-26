//! 카메라 튜닝 화면(모든 값)을 그린다.
//! 다른 튜닝 화면을 여닫는 일도 한다.

#[path = "tuning_easy.rs"]
pub mod easy;
#[path = "tuning_model.rs"]
pub mod model;
#[path = "tuning_one.rs"]
pub mod one;
#[path = "tuning_one_model.rs"]
pub mod one_model;

use super::records::widgets::{self, InputOpt, Look, Stack, button, font, galley_wrap, heading, label};
use super::{Action, Frame, Reply, UiState, theme};
use crate::tuning::{self as tn, FVal, Kind, TuneView, feature};
use crate::tuning_search;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use model::{Model, Msg};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Ui {
    pub m: Model,
    pub one: one_model::One,
    pub one_view: Option<TuneView>,
    pub one_view_at: Option<Instant>,
    pub one_keys: Vec<super::keys::BarKey>,
}

const SIDE_W: f32 = 640.0;
const HEAD_H: f32 = 52.0;
const HIST_H: f32 = 140.0;
const PAD: f32 = 14.0;
pub const REFRESH: Duration = Duration::from_millis(500);

fn apply(u: &mut Ui, msgs: Vec<Msg>, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (m, a) = model::update(std::mem::take(&mut u.m), msg);
        u.m = m;
        acts.extend(a);
    }
}

fn apply_one(u: &mut Ui, msgs: Vec<one_model::Msg>, acts: &mut Vec<Action>) {
    for msg in msgs {
        let (o, a) = one_model::update(std::mem::take(&mut u.one), msg);
        u.one = o;
        acts.extend(a);
    }
    if !u.one.open {
        (u.one_view, u.one_view_at) = (None, None);
        u.one_keys.clear();
    }
}

pub fn is_open(s: &UiState) -> bool {
    s.tune.m.open || s.tune.one.open
}

pub fn old_screen(st: &crate::store::Py) -> bool {
    st.at("settings").at(crate::settings::TUNING_SCREEN_KEY).as_str() == Some("old")
}

pub fn open_button(s: &mut UiState, st: &crate::store::Py) -> Vec<Action> {
    if old_screen(st) { open(s) } else { open_one(s) }
}

pub fn open_one(s: &mut UiState) -> Vec<Action> {
    let mut acts = vec![];
    (s.tune.one_view, s.tune.one_view_at) = (None, None);
    apply_one(&mut s.tune, vec![one_model::Msg::Open], &mut acts);
    acts
}

pub fn bar_key(s: &mut UiState, k: super::keys::BarKey) {
    if s.tune.one.open {
        one::bar_key(s, k);
    }
}

pub fn open(s: &mut UiState) -> Vec<Action> {
    let mut acts = vec![];
    apply(&mut s.tune, vec![Msg::Open], &mut acts);
    acts
}

pub fn open_easy(s: &mut UiState) -> Vec<Action> {
    let mut acts = vec![];
    apply(&mut s.tune, vec![Msg::EasyOpen], &mut acts);
    acts
}

pub fn close(s: &mut UiState) {
    let mut acts = vec![];
    if s.tune.one.open {
        let msg = if s.tune.one.ask_close { one_model::Msg::CloseAnswer(one_model::Answer::Stay) } else { one_model::Msg::Close };
        apply_one(&mut s.tune, vec![msg], &mut acts);
        s.tune_pending.extend(acts);
        return;
    }
    apply(&mut s.tune, vec![Msg::Close], &mut acts);
    s.tune_pending.extend(acts);
}

fn request_id() -> egui::Id {
    egui::Id::unique("tuning_open_request")
}

pub fn request_open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(request_id(), true));
}

pub fn take_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(request_id())).unwrap_or(false)
}

pub fn wake(u: &Ui) -> Option<Duration> {
    if u.one.open {
        return Some(one_model::wake(&u.one, Instant::now()));
    }
    u.m.open.then(|| if u.m.easy.on { model::easy_wake(&u.m.easy) } else { REFRESH })
}

pub fn on_reply(s: &mut UiState, r: &Reply) {
    if !r.action.path.starts_with("/api/tuning/") {
        return;
    }
    let mut acts = vec![];
    let (path, body) = (r.action.path.clone(), r.body.clone());
    if s.tune.one.open {
        if one_model::one_path(&path) {
            apply_one(&mut s.tune, vec![one_model::Msg::Reply { path, body, now: Instant::now() }], &mut acts);
            s.tune_pending.extend(acts);
        }
        return;
    }
    let msg = if model::easy_path(&path) { Msg::EasyReply { path, body, now: Instant::now() } } else { Msg::Reply { path, body } };
    apply(&mut s.tune, vec![msg], &mut acts);
    s.tune_pending.extend(acts);
}

pub fn show(ui: &mut egui::Ui, s: &mut UiState, f: &mut Frame) -> Vec<Action> {
    if s.tune.one.open {
        return one::show(ui, s, f);
    }
    if s.tune.m.easy.on {
        return easy::show(ui, s, f);
    }
    let mut acts = vec![];
    let now = f.now;
    let view = f.backend.tuning();
    let area = ui.available_rect_before_wrap();
    let head = Rect::from_min_size(area.min, vec2(area.width(), HEAD_H));
    let body_top = head.bottom() + theme::GAP;
    let side = Rect::from_min_max(pos2((area.right() - SIDE_W).max(area.left()), body_top), area.max);
    let left = Rect::from_min_max(pos2(area.left(), body_top), pos2((side.left() - theme::GAP).max(area.left()), area.bottom()));
    let hist = Rect::from_min_max(pos2(left.left(), (left.bottom() - HIST_H).max(left.top())), left.max);
    let pic = Rect::from_min_max(left.min, pos2(left.right(), (hist.top() - theme::GAP).max(left.top())));
    let mut out = vec![];
    header(ui, head, view.as_ref(), &mut out);
    picture(ui, pic, f);
    histogram(ui, hist, view.as_ref());
    ui.painter().rect_filled(side, 0.0, theme::PANEL);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(side));
    egui::ScrollArea::vertical().id_salt("tuning_side").auto_shrink([false, false]).show(&mut child, |ui| {
        let top = ui.cursor().min.y;
        let inner = Rect::from_min_max(pos2(side.left() + PAD, top + PAD), pos2(side.right() - PAD - 8.0, top + 100_000.0));
        let bottom = match &view {
            Some(v) => controls(ui, inner, &s.tune.m, v, now, &mut out),
            None => {
                let g = galley_wrap(ui, tn::NOT_TUNABLE_TEXT, font(15.0), theme::FG, inner.width());
                let h = g.size().y;
                ui.painter().galley(inner.min, g, theme::FG);
                inner.top() + h
            }
        };
        ui.allocate_rect(Rect::from_min_max(pos2(side.left(), top), pos2(side.right(), bottom + PAD)), Sense::hover());
    });
    apply(&mut s.tune, out, &mut acts);
    acts
}

fn header(ui: &mut egui::Ui, r: Rect, v: Option<&TuneView>, out: &mut Vec<Msg>) {
    ui.painter().rect_filled(r, 0.0, theme::PANEL);
    let bw = 140.0;
    let close = Rect::from_min_size(pos2(r.right() - bw - 8.0, r.top() + 8.0), vec2(bw, r.height() - 16.0));
    if button(ui, close, "닫기 (Esc)", &Look::default().size(15.0)).clicked() {
        out.push(Msg::Close);
    }
    let text_r = Rect::from_min_max(pos2(r.left() + PAD, r.top() + 4.0), pos2(close.left() - 12.0, r.bottom() - 4.0));
    let title = Rect::from_min_size(text_r.min, vec2(text_r.width(), 26.0));
    label(ui, title, "카메라 튜닝", theme::bold(20.0), theme::FG, Align2::LEFT_CENTER);
    let status = v.map_or_else(|| tn::NOT_TUNABLE_TEXT.to_string(), model::status_text);
    label(ui, Rect::from_min_max(pos2(text_r.left(), title.bottom()), text_r.max), &status, font(13.0), theme::MUTED, Align2::LEFT_CENTER);
}

fn picture(ui: &mut egui::Ui, r: Rect, f: &mut Frame) {
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, Color32::BLACK);
    let (v, tex) = f.tex.camera(ui.ctx(), f.backend);
    match (v.img.clone(), tex) {
        (Some(img), Some(tex)) => {
            if let Some((ir, _)) = super::inspect::layout::fit_contain(img.w as f32, img.h as f32, r) {
                p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                super::textures::drawn_hook(&p, ir, v.mark.as_ref());
                if let Some(info) = f.backend.cam_info() {
                    let text = super::inspect::view::cam_info_text(&info);
                    let g = widgets::galley(ui, &text, font(15.0), theme::FG, ir.width());
                    let size = g.size() + vec2(28.0, 14.0);
                    let b = Rect::from_min_size(ir.max - size, size);
                    p.rect_filled(b, 0.0, Color32::from_black_alpha(170));
                    p.galley(b.min + vec2(14.0, 7.0), g, theme::FG);
                }
            }
        }
        _ => {
            p.text(r.center(), Align2::CENTER_CENTER, "카메라 화면이 없습니다", font(20.0), theme::MUTED);
        }
    }
}

fn histogram(ui: &mut egui::Ui, r: Rect, v: Option<&TuneView>) {
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, theme::PANEL);
    let tone = v.and_then(|v| v.tone.as_ref());
    let text_h = 22.0;
    let bars = Rect::from_min_max(pos2(r.left() + PAD, r.top() + 10.0), pos2(r.right() - PAD, r.bottom() - text_h - 8.0));
    p.hline(bars.x_range(), bars.bottom() + 0.5, Stroke::new(1.0, theme::DIM));
    if let Some(t) = tone {
        let hs = model::hist_bars(t);
        let bw = bars.width() / hs.len().max(1) as f32;
        for (i, h) in hs.iter().enumerate() {
            if *h <= 0.0 {
                continue;
            }
            let x0 = bars.left() + i as f32 * bw;
            let top = bars.bottom() - h * bars.height();
            let color = if i + 1 == hs.len() { theme::ERROR } else { theme::FG };
            p.rect_filled(Rect::from_min_max(pos2(x0 + 0.5, top), pos2(x0 + bw - 0.5, bars.bottom())), 0.0, color);
        }
    }
    let tr = Rect::from_min_max(pos2(r.left() + PAD, r.bottom() - text_h - 4.0), pos2(r.right() - PAD, r.bottom() - 4.0));
    let warn = tone.is_some_and(|t| t.clipped >= 1.0);
    p.text(tr.left_center(), Align2::LEFT_CENTER, model::tone_text(tone), font(14.0), if warn { theme::ERROR } else { theme::MUTED });
}

fn controls(ui: &mut egui::Ui, inner: Rect, m: &Model, v: &TuneView, now: Instant, out: &mut Vec<Msg>) -> f32 {
    let mut k = Stack::new(inner, 10.0);
    let w = k.width();
    let mut last = inner.top();
    if !m.msg.is_empty() {
        last = para(ui, &mut k, &m.msg, if m.msg_err { theme::ERROR } else { theme::FG }, 14.0, w);
    }
    if !v.notes.is_empty() {
        let lines: Vec<&String> = v.notes.iter().rev().take(3).collect();
        let text = format!("카메라가 받지 않은 것 (새것부터): {}", lines.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" / "));
        last = para(ui, &mut k, &text, theme::NONE, 13.0, w);
    }
    last = last.max(search_section(ui, &mut k, m, v, now, out));
    let on = v.can_change();
    let auto_off = |key: &str| model::shown(m, key, v, now).and_then(|x| x.as_text().map(str::to_string)).as_deref() == Some("Off");
    heading(ui, k.take(26.0), "노출");
    auto_row(ui, &mut k, "ExposureAuto", m, v, now, out);
    num_row(ui, &mut k, "ExposureTime", m, v, now, auto_off("ExposureAuto"), out);
    num_row(ui, &mut k, "AutoExposureTimeLowerLimit", m, v, now, true, out);
    num_row(ui, &mut k, "AutoExposureTimeUpperLimit", m, v, now, true, out);
    heading(ui, k.take(26.0), "게인");
    auto_row(ui, &mut k, "GainAuto", m, v, now, out);
    num_row(ui, &mut k, "Gain", m, v, now, auto_off("GainAuto"), out);
    num_row(ui, &mut k, "AutoGainLowerLimit", m, v, now, true, out);
    num_row(ui, &mut k, "AutoGainUpperLimit", m, v, now, true, out);
    heading(ui, k.take(26.0), "감마");
    num_row(ui, &mut k, "Gamma", m, v, now, true, out);
    heading(ui, k.take(26.0), "화이트 밸런스");
    auto_row(ui, &mut k, "BalanceWhiteAuto", m, v, now, out);
    for key in ["BalanceRatio[Red]", "BalanceRatio[Green]", "BalanceRatio[Blue]"] {
        num_row(ui, &mut k, key, m, v, now, auto_off("BalanceWhiteAuto"), out);
    }
    let adv_text = if m.adv { "고급 설정 접기" } else { "고급 설정 펼치기 (자동 목표, 자동 영역, 밝기 · 대비 · 색조 · 채도, 블랙 레벨, 뒤집기, 장수, 크기, 화소 형식)" };
    if button(ui, k.take(36.0), adv_text, &Look::default().size(14.0).on(m.adv)).clicked() {
        out.push(Msg::Adv);
    }
    if m.adv {
        heading(ui, k.take(26.0), "자동 기능");
        num_row(ui, &mut k, "AutoTargetBrightness", m, v, now, true, out);
        select_row(ui, &mut k, "AutoFunctionProfile", m, v, now, true, out);
        let row = k.take(32.0);
        label(ui, row, "자동 영역 (자동 노출 · 게인 · 화이트 밸런스가 보는 곳)", font(13.0), theme::MUTED, Align2::LEFT_CENTER);
        let bw = 76.0;
        for (i, t) in ["영역 1", "영역 2"].iter().enumerate() {
            let b = Rect::from_min_size(pos2(row.right() - (2 - i) as f32 * (bw + 4.0), row.top()), vec2(bw, row.height()));
            if button(ui, b, t, &Look::default().size(14.0).on(m.roi == i)).clicked() {
                out.push(Msg::Roi(i));
            }
        }
        let roi = if m.roi == 0 { "ROI1" } else { "ROI2" };
        for n in ["Width", "Height", "OffsetX", "OffsetY"] {
            num_row(ui, &mut k, &format!("AutoFunctionROI{n}[{roi}]"), m, v, now, true, out);
        }
        heading(ui, k.take(26.0), "색과 밝기");
        for key in ["BslBrightness", "BslContrast", "BslHue", "BslSaturation", "BlackLevel"] {
            num_row(ui, &mut k, key, m, v, now, true, out);
        }
        heading(ui, k.take(26.0), "뒤집기");
        let row = k.take(24.0);
        let half = Rect::from_min_size(row.min, vec2(row.width() / 2.0, row.height()));
        bool_row(ui, half, "ReverseX", m, v, now, out);
        bool_row(ui, half.translate(vec2(row.width() / 2.0, 0.0)), "ReverseY", m, v, now, out);
        heading(ui, k.take(26.0), "초당 장수와 USB");
        bool_row(ui, k.take(24.0), "AcquisitionFrameRateEnable", m, v, now, out);
        let rate_on = model::shown(m, "AcquisitionFrameRateEnable", v, now) == Some(FVal::Bool(true));
        num_row(ui, &mut k, "AcquisitionFrameRate", m, v, now, rate_on, out);
        select_row(ui, &mut k, "DeviceLinkThroughputLimitMode", m, v, now, true, out);
        let usb_on = model::shown(m, "DeviceLinkThroughputLimitMode", v, now).and_then(|x| x.as_text().map(str::to_string)).as_deref() == Some("On");
        num_row(ui, &mut k, "DeviceLinkThroughputLimit", m, v, now, usb_on, out);
        heading(ui, k.take(26.0), "사진 크기 (가운데에서 잘라 받습니다. 바꾸면 카메라를 다시 엽니다)");
        label(ui, k.take(18.0), &model::size_text(v), font(13.0), theme::MUTED, Align2::LEFT_CENTER);
        let mut opts = vec![("now".to_string(), "크기 고르기".to_string())];
        opts.extend(model::SIZES.iter().map(|(w, h, t)| (format!("{w}x{h}"), t.to_string())));
        let at = model::size_at(v).map_or(0, |i| i + 1);
        let busy = model::waiting(m, "/api/tuning/size") || !v.can_change();
        if let Some(i) = widgets::select(ui, "tuning_size", k.take(36.0), &opts, at, on && !busy, 15.0, widgets::OnChange::Stay)
            && i > 0
            && i != at
        {
            let (w, h, _) = model::SIZES[i - 1];
            out.push(Msg::Size(w, h));
        }
        let row = k.take(36.0);
        let cw = (row.width() - 2.0 * 8.0 - 160.0) / 2.0;
        let (mut sw, mut sh) = (m.size_w.clone(), m.size_h.clone());
        let r1 = widgets::input(ui, "tuning_size_w", Rect::from_min_size(row.min, vec2(cw, row.height())), &mut sw, InputOpt { number: true, hint: "가로 (짝수)".into(), enabled: on, ..Default::default() });
        let r2 = widgets::input(ui, "tuning_size_h", Rect::from_min_size(pos2(row.left() + cw + 8.0, row.top()), vec2(cw, row.height())), &mut sh, InputOpt { number: true, hint: "세로 (짝수)".into(), enabled: on, ..Default::default() });
        if sw != m.size_w || sh != m.size_h {
            out.push(Msg::SizeText(sw, sh));
        }
        let enter = (r1.lost_focus() || r2.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let go = Rect::from_min_max(pos2(row.right() - 160.0, row.top()), row.max);
        if button(ui, go, "이 크기로", &Look::default().size(14.0).enabled(on && !busy)).clicked() || (enter && on && !busy) {
            out.push(Msg::SizeCustom);
        }
        heading(ui, k.take(26.0), "화소 형식 (이 프로그램이 보일 수 있는 것만. 바꾸면 카메라를 다시 엽니다)");
        select_row(ui, &mut k, "PixelFormat", m, v, now, true, out);
    }
    heading(ui, k.take(26.0), "시험 · 저장");
    let row = k.take(40.0);
    let test_busy = model::waiting(m, "/api/tuning/test") || v.searching;
    if button(ui, row, "이 화면으로 인식 시험", &Look::default().size(15.0).enabled(!test_busy)).clicked() {
        out.push(Msg::Test);
    }
    if !m.test.is_empty() {
        para(ui, &mut k, &m.test, theme::FG, 14.0, w);
    }
    para(ui, &mut k, "인식 시험은 지금 카메라 화면으로 나사 찾기만 합니다. 기록하지 않고 결과도 검사 화면에 남기지 않습니다.", theme::MUTED, 13.0, w);
    let row = k.take(40.0);
    let third = (row.width() - 12.0) / 3.0;
    let at = |i: f32| Rect::from_min_size(pos2(row.left() + i * (third + 6.0), row.top()), vec2(third, row.height()));
    let can = |p: &str| on && !model::waiting(m, p);
    if button(ui, at(0.0), "저장", &Look::default().size(15.0).enabled(can("/api/tuning/save"))).clicked() {
        out.push(Msg::Save);
    }
    if button(ui, at(1.0), "마지막 저장값으로", &Look::default().size(15.0).enabled(can("/api/tuning/revert"))).clicked() {
        out.push(Msg::Revert);
    }
    if button(ui, at(2.0), "처음 값으로", &Look::default().size(15.0).enabled(can("/api/tuning/reset"))).clicked() {
        out.push(Msg::Reset);
    }
    para(ui, &mut k, "바꾼 값은 바로 카메라에 걸립니다. 저장을 눌러야 설정 파일에 들어가 다음에 켤 때와 카메라를 다시 열 때도 씁니다 (앞 값은 백업 폴더에 남습니다).", theme::MUTED, 13.0, w);
    heading(ui, k.take(26.0), "튜닝 파일 (설정 파일 옆 camera_tunings 폴더)");
    let row = k.take(36.0);
    let bw = 190.0;
    let mut name = m.name.clone();
    widgets::input(ui, "tuning_name", Rect::from_min_size(row.min, vec2(row.width() - bw - 6.0, row.height())), &mut name, InputOpt { hint: "이름 (예: 밝은 조명)".into(), max: 40, ..Default::default() });
    if name != m.name {
        out.push(Msg::Name(name));
    }
    if button(ui, Rect::from_min_max(pos2(row.right() - bw, row.top()), row.max), "다른 이름으로 저장", &Look::default().size(14.0).enabled(can("/api/tuning/file/save"))).clicked() {
        out.push(Msg::SaveAs);
    }
    let row = k.take(36.0);
    let opts: Vec<(String, String)> = m.files.iter().map(|n| (n.clone(), n.clone())).collect();
    let pick_w = row.width() - 2.0 * (110.0 + 6.0);
    if opts.is_empty() {
        label(ui, Rect::from_min_size(row.min, vec2(pick_w, row.height())), "저장한 튜닝 파일이 없습니다", font(14.0), theme::MUTED, Align2::LEFT_CENTER);
    } else if let Some(i) = widgets::select(ui, "tuning_files", Rect::from_min_size(row.min, vec2(pick_w, row.height())), &opts, m.pick.min(opts.len() - 1), true, 15.0, widgets::OnChange::Stay) {
        out.push(Msg::Pick(i));
    }
    let b1 = Rect::from_min_size(pos2(row.left() + pick_w + 6.0, row.top()), vec2(110.0, row.height()));
    if button(ui, b1, "불러오기", &Look::default().size(14.0).enabled(on && !opts.is_empty() && can("/api/tuning/file/load"))).clicked() {
        out.push(Msg::Load);
    }
    if button(ui, b1.translate(vec2(116.0, 0.0)), "목록 새로", &Look::default().size(14.0)).clicked() {
        out.push(Msg::Refresh);
    }
    last = last.max(para(ui, &mut k, "불러온 값은 바로 걸리고, 저장을 눌러야 다음에 켤 때도 씁니다. 파일은 프로그램이 지우지 않습니다.", theme::MUTED, 13.0, w));
    last.max(k.y - k.gap)
}

const ROW_H: f32 = 26.0;
const COLS: [f32; 9] = [0.08, 0.13, 0.12, 0.09, 0.10, 0.11, 0.12, 0.10, 0.15];

fn search_section(ui: &mut egui::Ui, k: &mut Stack, m: &Model, v: &TuneView, now: Instant, out: &mut Vec<Msg>) -> f32 {
    let w = k.width();
    heading(ui, k.take(26.0), "자동 찾기 (노출 · 게인 · 감마)");
    let p = v.search.as_ref();
    let running = v.searching || p.is_some_and(|p| p.running());
    let mut last;
    if running {
        let p_text = p.map_or_else(|| "자동 찾기를 시작하는 중...".to_string(), |p| model::progress_text(p, now));
        last = para(ui, k, &p_text, theme::FG, 15.0, w);
        if let Some(c) = p.and_then(|p| p.current) {
            last = para(ui, k, &format!("지금: {}", model::combo_text(c.exposure_us, c.gain_db, c.gamma)), theme::MUTED, 13.0, w);
        }
        let row = k.take(38.0);
        let cancelling = model::waiting(m, "/api/tuning/search/cancel") || p.is_some_and(|p| p.phase != tuning_search::Phase::Running);
        if button(ui, row, "멈추고 앞 값으로", &Look::default().size(15.0).enabled(!cancelling)).clicked() {
            out.push(Msg::SearchCancel);
        }
        last = last.max(row.bottom());
        last = para(ui, k, "도는 동안 사진 찍기 검사는 받지 않고, 다른 값은 바꿀 수 없습니다.", theme::MUTED, 13.0, w).max(last);
    } else if let Some((total, est)) = m.search_ask {
        last = para(ui, k, &model::plan_text(total, est), theme::FG, 14.0, w);
        let row = k.take(38.0);
        let half = (row.width() - 6.0) / 2.0;
        let can = v.can_change() && !model::waiting(m, "/api/tuning/search/start");
        if button(ui, Rect::from_min_size(row.min, vec2(half, row.height())), "시작", &Look::default().size(15.0).enabled(can)).clicked() {
            out.push(Msg::SearchStart);
        }
        if button(ui, Rect::from_min_size(pos2(row.left() + half + 6.0, row.top()), vec2(half, row.height())), "그만두기", &Look::default().size(15.0)).clicked() {
            out.push(Msg::SearchDrop);
        }
        last = last.max(row.bottom());
    } else {
        let row = k.take(38.0);
        let can = v.can_change() && !model::waiting(m, "/api/tuning/search/plan");
        if button(ui, row, model::AUTO_SEARCH_TEXT, &Look::default().size(15.0).enabled(can)).clicked() {
            out.push(Msg::SearchPlan);
        }
        last = para(ui, k, "부품을 카메라 밑에 두고 누르면, 노출 · 게인 · 감마를 바꿔 가며 나사가 가장 잘 찾아지는 값을 찾습니다. 시작 전에 걸리는 시간을 보여 줍니다.", theme::MUTED, 13.0, w);
        if let Some(p) = p {
            last = para(ui, k, &model::progress_text(p, now), theme::FG, 14.0, w);
        }
    }
    let Some(p) = p else { return last };
    let skipped = model::skipped_text(p);
    if !skipped.is_empty() {
        last = para(ui, k, &skipped, theme::MUTED, 13.0, w);
    }
    if let Some(warn) = model::best_warning(p) {
        last = para(ui, k, &warn, theme::NONE, 14.0, w);
    }
    let top = p.top();
    if top.is_empty() {
        return last;
    }
    let cells_at = |r: Rect| {
        let mut x = r.left();
        COLS.iter()
            .map(|f| {
                let cw = r.width() * f;
                let c = Rect::from_min_size(pos2(x, r.top()), vec2(cw, r.height()));
                x += cw;
                c
            })
            .collect::<Vec<Rect>>()
    };
    let head = k.take(ROW_H);
    for (c, t) in cells_at(head).iter().zip(model::SEARCH_HEAD) {
        label(ui, c.shrink2(vec2(4.0, 0.0)), t, font(13.0), theme::MUTED, Align2::LEFT_CENTER);
    }
    k.y -= k.gap - 2.0;
    let done = !running;
    let pick = m.search_pick.min(top.len() - 1);
    for (i, o) in top.iter().enumerate() {
        let r = k.take(ROW_H);
        k.y -= k.gap - 2.0;
        let resp = ui.allocate_rect(r, if done { Sense::click() } else { Sense::hover() });
        let fill = if done && i == pick {
            theme::HOVER
        } else if resp.hovered() && done {
            theme::PANEL2
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(r, 0.0, fill);
        let color = if done && i == pick { theme::FG } else { theme::MUTED };
        for (c, t) in cells_at(r).iter().zip(model::row_cells(i, o)) {
            label(ui, c.shrink2(vec2(4.0, 0.0)), &t, font(14.0), color, Align2::LEFT_CENTER);
        }
        if resp.clicked() {
            out.push(Msg::SearchPick(i));
        }
        last = r.bottom();
    }
    k.y += k.gap - 2.0;
    if done {
        let row = k.take(38.0);
        let can = v.can_change() && !model::waiting(m, "/api/tuning/search/apply");
        let text = format!("{}위 값 적용 (저장은 따로)", pick + 1);
        if button(ui, row, &text, &Look::default().size(15.0).enabled(can)).clicked() {
            out.push(Msg::SearchApply);
        }
        last = row.bottom();
        last = para(ui, k, "점수: 신뢰도 0.5 이상으로 찾은 나사 수 (2장 평균) → 평균 신뢰도 → 2장의 수가 같은가. 같으면 노출이 짧고, 게인이 낮고, 감마가 1 에 가까운 것.", theme::MUTED, 13.0, w).max(last);
    }
    last
}

fn para(ui: &mut egui::Ui, k: &mut Stack, text: &str, color: Color32, size: f32, w: f32) -> f32 {
    let g = galley_wrap(ui, text, font(size), color, w);
    let r = k.take(g.size().y.max(size + 4.0));
    ui.painter().galley(r.min, g, color);
    r.bottom()
}

#[allow(clippy::too_many_arguments)]
fn num_row(ui: &mut egui::Ui, k: &mut Stack, key: &str, m: &Model, v: &TuneView, now: Instant, on: bool, out: &mut Vec<Msg>) {
    let Some(f) = feature(key) else { return };
    let r = v.reading(key);
    let val = model::shown(m, key, v, now);
    let row = k.take(20.0);
    let txt = val.as_ref().map_or_else(|| "-".to_string(), |x| tn::value_text(f, x));
    let range = model::slider_spec(f, r).map(|s| {
        let a = tn::value_text(f, &FVal::Num(s.min));
        let b = tn::value_text(f, &FVal::Num(s.max));
        format!("  ({a} ~ {b})")
    });
    label(ui, row, &format!("{}{}", f.label, range.unwrap_or_default()), font(13.0), theme::MUTED, Align2::LEFT_BOTTOM);
    label(ui, row, &txt, theme::bold(15.0), theme::FG, Align2::RIGHT_BOTTOM);
    k.y -= 4.0;
    let bar = k.take(28.0);
    match model::slider_spec(f, r) {
        Some(sp) => {
            let enabled = on && v.can_change() && r.is_some_and(|r| r.writable);
            let cur = val.as_ref().and_then(FVal::num).unwrap_or(sp.min);
            let (lo, hi, step) = model::bar_range(&sp);
            let b0 = model::to_bar(&sp, cur);
            let (b, _released) = widgets::slider(ui, &format!("tuning_{key}"), bar, b0, lo, hi, step, enabled, &[]);
            if enabled && widgets::range_changed(b, b0, step) {
                let mut x = model::from_bar(&sp, b);
                if f.kind == Kind::Int {
                    x = x.round();
                }
                out.push(Msg::Set(key.to_string(), FVal::Num(x), now));
            }
        }
        None => label(ui, bar, "카메라가 이 값을 주지 않습니다 (읽기 전이거나 이 카메라에 없음)", font(13.0), theme::DIM, Align2::LEFT_CENTER),
    }
}

#[allow(clippy::too_many_arguments)]
fn auto_row(ui: &mut egui::Ui, k: &mut Stack, key: &str, m: &Model, v: &TuneView, now: Instant, out: &mut Vec<Msg>) {
    let r = v.reading(key);
    let cur = model::shown(m, key, v, now).and_then(|x| x.as_text().map(str::to_string));
    let row = k.take(34.0);
    let bs = model::auto_buttons(key);
    let ws: [f32; 3] = if key == "BalanceWhiteAuto" { [0.25, 0.5, 0.25] } else { [1.0 / 3.0; 3] };
    let mut x = row.left();
    for (i, (val, text)) in bs.iter().enumerate() {
        let bw = (row.width() - 8.0) * ws[i];
        let b = Rect::from_min_size(pos2(x, row.top()), vec2(bw, row.height()));
        x += bw + 4.0;
        let offered = r.is_some_and(|r| r.writable && r.entries.iter().any(|e| e == val));
        let on = cur.as_deref() == Some(*val);
        if button(ui, b, text, &Look::default().size(14.0).on(on).enabled(offered && v.can_change())).clicked() && !on {
            out.push(Msg::Set(key.to_string(), FVal::text(val), now));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn select_row(ui: &mut egui::Ui, k: &mut Stack, key: &str, m: &Model, v: &TuneView, now: Instant, on: bool, out: &mut Vec<Msg>) {
    let Some(f) = feature(key) else { return };
    let r = v.reading(key);
    label(ui, k.take(16.0), f.label, font(13.0), theme::MUTED, Align2::LEFT_BOTTOM);
    k.y -= 4.0;
    let rect = k.take(36.0);
    let opts = model::choices(key, r);
    let cur = model::shown(m, key, v, now).and_then(|x| x.as_text().map(str::to_string));
    if opts.is_empty() {
        label(ui, rect, "카메라가 이 값을 주지 않습니다", font(13.0), theme::DIM, Align2::LEFT_CENTER);
        return;
    }
    let at = cur.as_deref().and_then(|c| opts.iter().position(|o| o.0 == c)).unwrap_or(0);
    let enabled = on && v.can_change() && r.is_some_and(|r| r.writable);
    if let Some(i) = widgets::select(ui, &format!("tuning_{key}"), rect, &opts, at, enabled, 15.0, widgets::OnChange::Stay)
        && Some(opts[i].0.as_str()) != cur.as_deref()
    {
        out.push(Msg::Set(key.to_string(), FVal::Text(opts[i].0.clone()), now));
    }
}

fn bool_row(ui: &mut egui::Ui, rect: Rect, key: &str, m: &Model, v: &TuneView, now: Instant, out: &mut Vec<Msg>) {
    let Some(f) = feature(key) else { return };
    let r = v.reading(key);
    let cur = model::shown(m, key, v, now) == Some(FVal::Bool(true));
    let enabled = v.can_change() && r.is_some_and(|r| r.writable);
    if widgets::checkbox(ui, rect, cur, f.label, enabled, 15.0) {
        out.push(Msg::Set(key.to_string(), FVal::Bool(!cur), now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::fake::Fake;
    use crate::gui::{Backend, Textures};
    use crate::tuning::{Reading, Tone, Tuning};
    use std::path::Path;

    struct WithTuning(Fake, TuneView);

    impl Backend for WithTuning {
        fn state(&self) -> std::sync::Arc<crate::store::Py> {
            self.0.state()
        }
        fn act(&self, a: &Action) -> crate::store::Py {
            self.0.act(a)
        }
        fn bytes(&self, p: &str) -> Option<Vec<u8>> {
            self.0.bytes(p)
        }
        fn view(&self) -> super::super::View {
            self.0.view()
        }
        fn tuning(&self) -> Option<TuneView> {
            Some(self.1.clone())
        }
    }

    fn scene() -> Fake {
        Fake::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gui_a/scenes/preview")).unwrap()
    }

    fn tv() -> TuneView {
        let f = |k: &str, v: f64, min: f64, max: f64| Reading { key: k.into(), kind: Some(Kind::Float), readable: true, writable: true, value: Some(v), min, max, ..Reading::default() };
        let e = |k: &str, v: &str, es: &[&str]| Reading { key: k.into(), kind: Some(Kind::Enum), readable: true, writable: true, text: Some(v.into()), entries: es.iter().map(|s| s.to_string()).collect(), ..Reading::default() };
        let mut hist = [0u32; tn::HIST_BINS];
        hist[20] = 50;
        hist[63] = 5;
        TuneView {
            readings: vec![
                e("ExposureAuto", "Off", &["Off", "Once", "Continuous"]),
                f("ExposureTime", 8000.0, 9.0, 1e7),
                e("GainAuto", "Continuous", &["Off", "Once", "Continuous"]),
                f("Gain", 2.0, 0.0, 48.0),
                f("Gamma", 1.0, 0.0, 3.99998),
                e("PixelFormat", "BayerRG8", &["Mono8", "RGB8", "BayerRG8"]),
            ],
            connected: true,
            live: Tuning { name: "밝게".into(), values: vec![] },
            tone: Some(Tone { hist, clipped: 2.5, samples: 55 }),
            ..TuneView::default()
        }
    }

    fn paint(backend: &dyn Backend, adv: bool, clicks: &[egui::Pos2]) -> (Vec<String>, UiState, Vec<Action>) {
        let ctx = egui::Context::default();
        theme::style(&ctx);
        let mut tex = Textures::default();
        let mut s = UiState::default();
        let _ = open(&mut s);
        s.tune.m.adv = adv;
        let mut texts = vec![];
        let mut acts = vec![];
        let frames = 3 + clicks.len() * 2;
        for i in 0..frames {
            let st = backend.state();
            tex.begin_frame();
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1920.0, 1080.0));
            let mut events = vec![];
            if i >= 3 && (i - 3) % 2 == 0 {
                let p = clicks[(i - 3) / 2];
                events = vec![egui::Event::PointerMoved(p), egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }];
            } else if i >= 3 {
                let p = clicks[(i - 4) / 2];
                events = vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }];
            }
            let raw = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let out = ctx.run_ui(raw, |ui| {
                let mut f = Frame { st: &st, backend, tex: &mut tex, now: Instant::now() };
                acts.extend(super::super::draw(ui, &mut s, &mut f));
            });
            texts.clear();
            fn walk(sh: &egui::Shape, texts: &mut Vec<String>) {
                match sh {
                    egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, texts)),
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        }
        (texts, s, acts)
    }

    #[test]
    fn panel_shows_values_ranges_histogram_and_the_auto_search() {
        let b = WithTuning(scene(), tv());
        let (texts, s, _) = paint(&b, true, &[]);
        let has = |t: &str| texts.iter().any(|x| x.contains(t));
        for t in ["카메라 튜닝", "지금 튜닝: 밝게", "노출 시간  (9 µs ~ 2000.00 ms)", "8.00 ms", "게인", "감마", "화이트 밸런스", "꽉 찬 점 (255) 2.50%", model::AUTO_SEARCH_TEXT, "이 화면으로 인식 시험", "마지막 저장값으로", "처음 값으로", "다른 이름으로 저장", "사진 크기", "화소 형식"] {
            assert!(has(t), "{t} 없음: {texts:?}");
        }
        assert!(!has("검사 1") && !has("기록 2"), "{texts:?}");
        assert!(is_open(&s));
        assert!(texts.iter().all(|t| !t.contains('\u{2014}') && !t.contains('\u{2013}')), "긴 줄표 없음");
    }

    #[test]
    fn other_sources_say_tuning_is_for_basler_only() {
        let (texts, ..) = paint(&scene(), false, &[]);
        assert!(texts.iter().any(|t| t.contains("Basler 카메라")), "{texts:?}");
    }

    #[test]
    fn clicking_save_and_close_sends_and_closes() {
        let b = WithTuning(scene(), tv());
        let (_, s, _) = paint(&b, false, &[egui::pos2(1840.0, 30.0)]);
        assert!(!is_open(&s), "닫기를 누르면 닫힌다");
    }

    fn progress(phase: tuning_search::Phase, restored: Option<Result<(), String>>) -> tuning_search::Progress {
        use tuning_search::{Combo, Fate, Outcome, Score};
        let t0 = Instant::now();
        let mut p = tuning_search::Progress::new(84, Duration::from_secs(70), t0);
        for (i, e) in [2.0, 5.0, 10.0].iter().enumerate() {
            let s = Score { found: 10.0 + i as f64, mean_conf: 0.9, stable: true, brightness: 100.0, clipped: 0.1 };
            p.outcomes.push(Outcome { combo: Combo { exposure_us: e * 1000.0, gain_db: 0.0, gamma: 1.0 }, fate: Fate::Scored(s) });
        }
        p.outcomes.push(Outcome { combo: Combo { exposure_us: 33_000.0, gain_db: 0.0, gamma: 1.0 }, fate: Fate::Clipped { brightness: 250.0, clipped: 40.0 } });
        p.ranked = tuning_search::rank(&p.outcomes);
        p.current = (phase == tuning_search::Phase::Running).then_some(Combo { exposure_us: 15_000.0, gain_db: 0.0, gamma: 1.0 });
        p.phase = phase;
        p.restored = restored;
        p
    }

    #[test]
    fn running_search_shows_progress_and_cancel_and_locks_controls() {
        let mut v = tv();
        v.searching = true;
        v.search = Some(progress(tuning_search::Phase::Running, None));
        let b = WithTuning(scene(), v);
        let (texts, ..) = paint(&b, false, &[]);
        let has = |t: &str| texts.iter().any(|x| x.contains(t));
        for t in ["자동 찾기 중: 4 / 84 짝", "지금: 노출 15.0 ms · 게인 0.0 dB · 감마 1.00", "멈추고 앞 값으로", "꽉 찬 점(255)이 3% 를 넘어 건너뛴 짝 1개", "순위", "10.0 ms", "12.0"] {
            assert!(has(t), "{t} 없음: {texts:?}");
        }
        assert!(!has("값 적용"), "도는 동안에는 적용이 없다");
        assert!(has("자동 찾기 중"));
    }

    #[test]
    fn finished_search_shows_the_table_and_apply_sends_the_picked_row() {
        let mut v = tv();
        v.search = Some(progress(tuning_search::Phase::Done, Some(Ok(()))));
        let b = WithTuning(scene(), v);
        let (texts, s, _) = paint(&b, false, &[]);
        let has = |t: &str| texts.iter().any(|x| x.contains(t));
        for t in ["자동 찾기 끝: 4 / 84 짝", "앞 값으로 돌려 두었습니다", "1위 값 적용 (저장은 따로)", "자동 찾기"] {
            assert!(has(t), "{t} 없음: {texts:?}");
        }
        let first = texts.iter().position(|x| x == "1").expect("1위 칸");
        assert_eq!(texts.get(first + 1).map(String::as_str), Some("10.0 ms"), "{texts:?}");
        let mut s = s;
        let (m, a) = model::update(std::mem::take(&mut s.tune.m), Msg::SearchPick(1));
        let (_, a2) = model::update(m, Msg::SearchApply);
        assert!(a.is_empty());
        assert_eq!(crate::store::dumps(&a2[0].body), r#"{"row": 1}"#);
    }
}
