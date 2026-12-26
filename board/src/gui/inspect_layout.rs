//! 검사 탭의 자리 셈.
//! 입력: 창 크기와 그림 크기. 출력: 칸의 자리, 카메라 그림의 자리, 모양의 화면 좌표.

use crate::draw::Shape;
use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

pub fn clamp(lo: f32, v: f32, hi: f32) -> f32 {
    v.max(lo).min(hi)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub right_w: f32,
    pub band_h: f32,
    pub res_gap: f32,
    pub res_pad_y: f32,
    pub unit_btn_h: f32,
    pub face_num: f32,
    pub big_num: f32,
    pub go_h: f32,
    pub go_font: f32,
    pub band_t: f32,
    pub band_n: f32,
    pub alert_max: f32,
    pub alert_font: f32,
    pub alert_lh: f32,
    pub alert_pad_x: f32,
    pub face_pad_top: f32,
    pub face_pad_bot: f32,
    pub face_span_lh: f32,
    pub extra_mt: f32,
    pub extra_lh: f32,
    pub row_h: f32,
    pub big_lh: f32,
    pub low: bool,
}

impl Metrics {
    pub fn new(w: f32, h: f32) -> Metrics {
        let (vw, vh) = (w / 100.0, h / 100.0);
        let low = h <= 800.0;
        let big_num = if low { 28.0 } else { clamp(30.0, (3.4 * vw).min(5.2 * vh), 56.0) };
        Metrics {
            right_w: clamp(380.0, 27.0 * vw, 860.0),
            band_h: clamp(176.0, 25.0 * vh, 360.0),
            res_gap: if low { 4.0 } else { clamp(4.0, 0.7 * vh, 8.0) },
            res_pad_y: clamp(8.0, 1.3 * vh, 12.0),
            unit_btn_h: clamp(26.0, 3.9 * vh, 30.0),
            face_num: clamp(15.0, 2.2 * vh, 20.0),
            big_num,
            go_h: clamp(38.0, 5.6 * vh, 44.0),
            go_font: clamp(17.0, 2.6 * vh, 20.0),
            band_t: clamp(11.0, 1.55 * vh, 15.0),
            band_n: clamp(24.0, 3.5 * vh, 38.0),
            alert_max: if h >= 960.0 { 76.0 } else if h <= 800.0 { 52.0 } else { 56.0 },
            alert_font: if low { 13.0 } else { 14.0 },
            alert_lh: if low { 18.0 } else { 20.0 },
            alert_pad_x: if low { 10.0 } else { 12.0 },
            face_pad_top: if low { 2.0 } else { 3.0 },
            face_pad_bot: if low { 3.0 } else { 4.0 },
            face_span_lh: if low { 14.0 } else { 15.0 },
            extra_mt: if low { 0.0 } else { 2.0 },
            extra_lh: if low { 13.0 } else { 14.0 },
            row_h: if low { 25.0 } else { 40.0 },
            big_lh: if low { 30.0 } else { big_num * 1.1 },
            low,
        }
    }

    pub fn alert_rows(&self) -> usize {
        ((self.alert_max - 16.0) / self.alert_lh).floor().max(1.0) as usize
    }

    pub fn face_num_lh(&self) -> f32 {
        (self.face_num * 1.15).round()
    }

    pub fn face_h(&self) -> f32 {
        self.face_pad_top + self.face_span_lh + 1.0 + self.face_num_lh() + self.face_pad_bot
    }
}

pub fn list_bar(room: Rect, h: f32) -> Option<Rect> {
    (room.height() >= h).then(|| Rect::from_min_size(room.min, vec2(room.width(), h)))
}

pub const PAD: f32 = 8.0;
pub const TOP_H: f32 = 48.0;
pub const TAB_W: f32 = 104.0;
pub const SET_W: f32 = 88.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub top: Rect,
    pub tabs: [Rect; 2],
    pub settings: Rect,
    pub info: Rect,
    pub view: Rect,
    pub res: Rect,
    pub band: Rect,
    pub zones: [Rect; 3],
    pub ci: Rect,
}

impl Layout {
    pub fn new(size: Vec2) -> Layout {
        let m = Metrics::new(size.x, size.y);
        let (x0, x1) = (PAD, (size.x - PAD).max(PAD));
        let top = Rect::from_min_max(pos2(x0, PAD), pos2(x1, PAD + TOP_H));
        let tab = |i: f32| Rect::from_min_size(pos2(x0 + i * (TAB_W + 2.0), top.min.y), vec2(TAB_W, TOP_H));
        let settings = Rect::from_min_max(pos2((x1 - SET_W).max(x0), top.min.y), pos2(x1, top.max.y));
        let info_x0 = x0 + 2.0 * TAB_W + 2.0 + 16.0;
        let info = Rect::from_min_max(pos2(info_x0, top.min.y), pos2((settings.min.x - 16.0).max(info_x0), top.max.y));
        let y0 = top.max.y + PAD;
        let y1 = (size.y - PAD).max(y0);
        let left_w = (x1 - x0 - PAD - m.right_w).max(0.0);
        let top_h = (y1 - y0 - PAD - m.band_h).max(0.0);
        let lx1 = x0 + left_w;
        let rx0 = lx1 + PAD;
        let ty1 = y0 + top_h;
        let by0 = ty1 + PAD;
        let view = Rect::from_min_max(pos2(x0, y0), pos2(lx1, ty1));
        let res = Rect::from_min_max(pos2(rx0, y0), pos2(x1, ty1));
        let band = Rect::from_min_max(pos2(x0, by0), pos2(lx1, y1));
        let ci = Rect::from_min_max(pos2(rx0, by0), pos2(x1, y1));
        let fr = band.width() / (1.2 + 1.45 + 1.1);
        let (z0, z1) = (band.min.x + 1.2 * fr, band.min.x + (1.2 + 1.45) * fr);
        let zone = |a: f32, b: f32| Rect::from_min_max(pos2(a, band.min.y), pos2(b, band.max.y));
        Layout { top, tabs: [tab(0.0), tab(1.0)], settings, info, view, res, band, zones: [zone(band.min.x, z0), zone(z0, z1), zone(z1, band.max.x)], ci }
    }
}

pub fn go_split(go: Rect) -> (Rect, Rect) {
    let no_w = ((go.width() - PAD) / 3.0).max(0.0);
    let no_x = (go.max.x - no_w).round().clamp(go.min.x.min(go.max.x), go.max.x);
    let yes_x = (no_x - PAD).max(go.min.x);
    (Rect::from_min_max(go.min, pos2(yes_x, go.max.y)), Rect::from_min_max(pos2(no_x, go.min.y), go.max))
}

pub const GO_PAD_X: f32 = 8.0;
pub const GO_FONT_MIN: f32 = 11.0;

pub fn fit_font(base: f32, text_w: f32, button_w: f32) -> f32 {
    let room = button_w - 2.0 * GO_PAD_X;
    if !(text_w > room) || !(text_w > 0.0) {
        return base;
    }
    ((base * room / text_w * 2.0).floor() / 2.0).clamp(GO_FONT_MIN.min(base), base)
}

pub const TIME_GAP: f32 = 4.0;

pub fn time_head(base: f32, num_w: f32, unit_w: f32, room: f32) -> (f32, bool) {
    let room = room - TIME_GAP;
    if num_w + unit_w <= room {
        return (base, true);
    }
    (fit_font(base, num_w, room + 2.0 * GO_PAD_X), false)
}

pub fn screw_columns(width: f32, row_h: f32) -> [(f32, f32); 5] {
    let gap = 8.0;
    let free = width - row_h - 28.0 - 4.0 * gap;
    let last = clamp(20.0, free, 44.0);
    let fr = ((free - last) / 2.7).max(0.0);
    let xs = [0.0, row_h + gap, row_h + gap + 1.7 * fr + gap, row_h + 2.0 * gap + 2.7 * fr + gap];
    [(xs[0], row_h), (xs[1], 1.7 * fr), (xs[2], fr), (xs[3], 28.0), (xs[3] + 28.0 + gap, last)]
}

pub fn fit_contain(img_w: f32, img_h: f32, area: Rect) -> Option<(Rect, f32)> {
    if !(img_w > 0.0 && img_h > 0.0 && area.width() > 0.0 && area.height() > 0.0) {
        return None;
    }
    let s = (area.width() / img_w).min(area.height() / img_h);
    let size = vec2(img_w * s, img_h * s);
    Some((Rect::from_center_size(area.center(), size), s))
}

pub const CROSS_ARM: f32 = 0.03;
pub const CROSS_ARM_MIN: f32 = 6.0;

pub fn center_cross(ir: Rect) -> [[Pos2; 2]; 2] {
    let c = ir.center();
    let arm = (ir.width().min(ir.height()) * CROSS_ARM).max(CROSS_ARM_MIN);
    [[pos2(c.x - arm, c.y), pos2(c.x + arm, c.y)], [pos2(c.x, c.y - arm), pos2(c.x, c.y + arm)]]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhotoBig {
    pub img: Rect,
    pub bar: Rect,
    pub text: Rect,
}

pub fn photo_big(screen: Rect) -> PhotoBig {
    let bar_h = 40.0_f32.min(screen.height().max(0.0));
    let bar = Rect::from_min_max(pos2(screen.min.x, screen.max.y - bar_h), screen.max);
    let img = Rect::from_min_max(screen.min + vec2(16.0, 16.0), pos2(screen.max.x - 16.0, bar.min.y - 16.0));
    let text = Rect::from_min_max(pos2(bar.min.x + 16.0, bar.min.y + 10.0), pos2(bar.max.x - 16.0, bar.max.y - 10.0));
    PhotoBig { img, bar, text }
}

pub fn cover_uv(img_w: f32, img_h: f32, w: f32, h: f32) -> Rect {
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if !(img_w > 0.0 && img_h > 0.0 && w > 0.0 && h > 0.0) {
        return full;
    }
    let (ai, ar) = (img_w / img_h, w / h);
    if ai > ar {
        let k = ar / ai;
        Rect::from_min_max(pos2((1.0 - k) / 2.0, 0.0), pos2((1.0 + k) / 2.0, 1.0))
    } else {
        let k = ai / ar;
        Rect::from_min_max(pos2(0.0, (1.0 - k) / 2.0), pos2(1.0, (1.0 + k) / 2.0))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Ring { center: Pos2, radius: f32, width: f32, rgb: [u8; 3] },
    Seg { a: Pos2, b: Pos2, width: f32, rgb: [u8; 3] },
    Fill { rect: Rect, rgb: [u8; 3] },
    Text { pos: Pos2, size: f32, text: String, rgb: [u8; 3], top: bool },
}

fn rgb(bgr: [u8; 3]) -> [u8; 3] {
    [bgr[2], bgr[1], bgr[0]]
}

pub fn shape_ops(shapes: &[Shape], at: Pos2, s: f32) -> Vec<Op> {
    let p = |x: f32, y: f32| pos2(at.x + x * s, at.y + y * s);
    shapes
        .iter()
        .map(|sh| match sh {
            Shape::Circle { center, radius, color, thickness } => {
                Op::Ring { center: p(center[0] as f32 + 0.5, center[1] as f32 + 0.5), radius: *radius as f32 * s, width: (*thickness).max(1) as f32 * s, rgb: rgb(*color) }
            }
            Shape::Line { a, b, color, thickness, .. } => {
                Op::Seg { a: p(a[0] as f32 + 0.5, a[1] as f32 + 0.5), b: p(b[0] as f32 + 0.5, b[1] as f32 + 0.5), width: (*thickness).max(1) as f32 * s, rgb: rgb(*color) }
            }
            Shape::Rect { x0, y0, x1, y1, fill } => Op::Fill { rect: Rect::from_min_max(p(*x0 as f32, *y0 as f32), p(*x1 as f32 + 1.0, *y1 as f32 + 1.0)), rgb: rgb(*fill) },
            Shape::Text { x, y, text, size, color } => Op::Text { pos: p(*x as f32, *y as f32), size: *size as f32 * s, text: text.clone(), rgb: rgb(*color), top: true },
            Shape::Hershey { org, text, scale, color, .. } => Op::Text { pos: p(org[0] as f32, org[1] as f32), size: (*scale as f32) * 30.0 * s, text: text.clone(), rgb: rgb(*color), top: false },
        })
        .collect()
}

pub fn shapes_from_json(text: &str) -> Result<Vec<Shape>, String> {
    use serde_json::Value;
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let list = v.as_array().ok_or("목록이 아닙니다")?;
    let int = |o: &Value, k: &str| o.get(k).and_then(Value::as_i64).and_then(|i| i32::try_from(i).ok()).ok_or(format!("{k} 가 정수가 아닙니다"));
    let num = |o: &Value, k: &str| o.get(k).and_then(Value::as_f64).ok_or(format!("{k} 가 수가 아닙니다"));
    let pair = |o: &Value, k: &str| -> Result<[i32; 2], String> {
        let a = o.get(k).and_then(Value::as_array).filter(|a| a.len() == 2).ok_or(format!("{k} 가 [x, y] 가 아닙니다"))?;
        let c = |i: usize| a[i].as_i64().and_then(|v| i32::try_from(v).ok()).ok_or(format!("{k} 가 정수가 아닙니다"));
        Ok([c(0)?, c(1)?])
    };
    let color = |o: &Value, k: &str| -> Result<[u8; 3], String> {
        let a = o.get(k).and_then(Value::as_array).filter(|a| a.len() == 3).ok_or(format!("{k} 가 색이 아닙니다"))?;
        let c = |i: usize| a[i].as_u64().and_then(|v| u8::try_from(v).ok()).ok_or(format!("{k} 가 0~255 가 아닙니다"));
        Ok([c(0)?, c(1)?, c(2)?])
    };
    let text = |o: &Value| o.get("text").and_then(Value::as_str).map(str::to_string).ok_or("text 가 글이 아닙니다".to_string());
    list.iter()
        .map(|o| match o.get("op").and_then(Value::as_str) {
            Some("circle") => Ok(Shape::Circle { center: pair(o, "center")?, radius: int(o, "radius")?, color: color(o, "color")?, thickness: int(o, "thickness")? }),
            Some("line") => Ok(Shape::Line { a: pair(o, "a")?, b: pair(o, "b")?, color: color(o, "color")?, thickness: int(o, "thickness")?, aa: o.get("aa").and_then(Value::as_bool).unwrap_or(false) }),
            Some("rect") => Ok(Shape::Rect { x0: num(o, "x0")?, y0: num(o, "y0")?, x1: num(o, "x1")?, y1: num(o, "y1")?, fill: color(o, "fill")? }),
            Some("text") => Ok(Shape::Text { x: num(o, "x")?, y: num(o, "y")?, text: text(o)?, size: o.get("size").and_then(Value::as_i64).ok_or("size 가 정수가 아닙니다")?, color: color(o, "color")? }),
            Some("hershey") => Ok(Shape::Hershey { org: pair(o, "org")?, text: text(o)?, scale: num(o, "scale")?, color: color(o, "color")?, thickness: int(o, "thickness")? }),
            other => Err(format!("모르는 그리기: {other:?}")),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Rect, b: [f32; 4]) -> bool {
        [a.min.x, a.min.y, a.max.x, a.max.y].iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
    }

    #[test]
    fn layout_1920x1080_matches_fixed_numbers() {
        let l = Layout::new(vec2(1920.0, 1080.0));
        assert!(close(l.top, [8.0, 8.0, 1912.0, 56.0]));
        assert!(close(l.tabs[0], [8.0, 8.0, 112.0, 56.0]));
        assert!(close(l.tabs[1], [114.0, 8.0, 218.0, 56.0]));
        assert!(close(l.settings, [1824.0, 8.0, 1912.0, 56.0]));
        assert!(close(l.view, [8.0, 64.0, 1385.6, 794.0]), "{:?}", l.view);
        assert!(close(l.res, [1393.6, 64.0, 1912.0, 794.0]));
        assert!(close(l.band, [8.0, 802.0, 1385.6, 1072.0]));
        assert!(close(l.ci, [1393.6, 802.0, 1912.0, 1072.0]));
        assert!((l.zones[0].width() - 440.832).abs() < 0.01);
        assert!((l.zones[1].min.x - 448.832).abs() < 0.01);
        assert!((l.zones[2].max.x - 1385.6).abs() < 0.01);
    }

    fn go_of(w: f32, h: f32) -> Rect {
        let (l, m) = (Layout::new(vec2(w, h)), Metrics::new(w, h));
        let inner = l.res.shrink2(vec2(12.0, m.res_pad_y));
        Rect::from_min_max(pos2(inner.min.x, inner.max.y - m.go_h), inner.max)
    }

    #[test]
    fn go_split_gives_two_thirds_and_one_third_with_the_usual_gap() {
        let go = Rect::from_min_max(pos2(100.0, 500.0), pos2(456.0, 544.0));
        let (yes, no) = go_split(go);
        assert_eq!((yes.min, yes.max), (pos2(100.0, 500.0), pos2(332.0, 544.0)), "확정: 왼쪽 232");
        assert_eq!((no.min, no.max), (pos2(340.0, 500.0), pos2(456.0, 544.0)), "취소: 오른쪽 116");
        for (w, h) in [(1920.0, 1080.0), (1280.0, 720.0), (1024.0, 600.0), (3440.0, 1440.0)] {
            let go = go_of(w, h);
            let (yes, no) = go_split(go);
            assert_eq!((yes.min, no.max), (go.min, go.max), "{w}x{h}: 양 끝");
            assert_eq!((yes.min.y, yes.max.y, no.min.y, no.max.y), (go.min.y, go.max.y, go.min.y, go.max.y), "{w}x{h}: 높이");
            assert_eq!(no.min.x - yes.max.x, PAD, "{w}x{h}: 사이 8");
            assert_eq!((no.min.x.fract(), yes.max.x.fract()), (0.0, 0.0), "{w}x{h}: 나누는 자리는 픽셀에 맞는다");
            assert!((yes.width() - 2.0 * no.width()).abs() <= 1.5, "{w}x{h}: 확정 {} 취소 {}", yes.width(), no.width());
            assert!(no.width() >= 115.0, "{w}x{h}: 취소 버튼의 폭 {}", no.width());
        }
        let (yes, no) = go_split(go_of(1920.0, 1080.0));
        assert!((yes.width() - 324.4).abs() < 0.01 && no.width() == 162.0, "{yes:?} {no:?}");
        for w in [0.0, 5.0, 8.0, 9.0, 20.0] {
            let (yes, no) = go_split(Rect::from_min_size(pos2(10.0, 10.0), vec2(w, 40.0)));
            assert!(yes.width() >= 0.0 && no.width() >= 0.0 && yes.min.x >= 10.0 && no.max.x <= 10.0 + w, "폭 {w}: {yes:?} {no:?}");
        }
    }

    #[test]
    fn fit_font_shrinks_only_when_the_text_does_not_fit() {
        assert_eq!(fit_font(20.0, 90.0, 116.0), 20.0);
        assert_eq!(fit_font(20.0, 100.0, 116.0), 20.0, "딱 맞는다");
        assert_eq!(fit_font(17.0, 0.0, 116.0), 17.0, "빈 글");
        assert_eq!(fit_font(20.0, 120.0, 116.0), 16.5);
        let size = fit_font(20.0, 120.0, 116.0);
        assert!(120.0 * size / 20.0 <= 100.0, "줄인 글은 들어간다");
        assert_eq!(fit_font(20.0, 1000.0, 116.0), GO_FONT_MIN);
        assert_eq!(fit_font(20.0, 100.0, 10.0), GO_FONT_MIN, "버튼이 여백보다 좁다");
        assert_eq!(fit_font(9.0, 1000.0, 116.0), 9.0, "원래 글이 더 작으면 키우지 않는다");
        assert_eq!(fit_font(20.0, f32::NAN, 116.0), 20.0);
    }

    #[test]
    fn list_bar_needs_the_whole_height() {
        let room = |h: f32| Rect::from_min_size(pos2(10.0, 300.0), vec2(200.0, h));
        assert_eq!(list_bar(room(80.0), 26.0), Some(Rect::from_min_size(pos2(10.0, 300.0), vec2(200.0, 26.0))));
        assert_eq!(list_bar(room(26.0), 26.0), Some(room(26.0)), "딱 맞는다");
        assert_eq!(list_bar(room(25.0), 26.0), None);
        assert_eq!(list_bar(room(-10.0), 26.0), None, "위의 칸이 조작 칸까지 내려왔다");
    }

    #[test]
    fn time_head_keeps_the_number_clear_of_the_legend() {
        assert_eq!(time_head(37.8, 66.0, 24.0, 175.0), (37.8, true));
        assert_eq!(time_head(24.0, 40.0, 20.0, 64.0), (24.0, true), "딱 맞는다");
        assert_eq!(time_head(24.0, 40.0, 20.0, 63.0), (24.0, false));
        assert_eq!(time_head(24.0, 40.0, 20.0, 44.0), (24.0, false));
        let (size, unit) = time_head(27.0, 48.0, 20.0, 45.0);
        assert!(!unit && size < 27.0 && 48.0 * size / 27.0 <= 41.0, "{size}");
        assert_eq!(time_head(24.0, 40.0, 20.0, -5.0), (GO_FONT_MIN, false));
    }

    #[test]
    fn metrics_clamp_by_window_size() {
        let m = Metrics::new(1920.0, 1080.0);
        assert_eq!((m.right_w, m.band_h), (518.4, 270.0));
        assert_eq!((m.res_gap, m.res_pad_y, m.unit_btn_h, m.face_num), (7.56, 12.0, 30.0, 20.0));
        assert_eq!((m.big_num, m.go_h, m.go_font), (56.0, 44.0, 20.0));
        assert_eq!((m.band_t, m.band_n), (15.0, 37.8));
        assert_eq!((m.alert_max, m.row_h, m.low), (76.0, 40.0, false));
        assert!((m.big_lh - 61.6).abs() < 1e-4);
        let s = Metrics::new(1280.0, 720.0);
        assert_eq!((s.right_w, s.band_h), (380.0, 180.0), "27vw = 345.6 은 380 으로 올린다");
        assert_eq!((s.res_gap, s.res_pad_y, s.face_num), (4.0, 9.36, 15.84), "낮은 화면은 칸 사이 4");
        assert_eq!((s.big_num, s.big_lh, s.low), (28.0, 30.0, true), "낮은 화면은 큰 숫자 28px / 30px");
        assert_eq!((s.alert_max, s.row_h), (52.0, 25.0));
        let mid = Metrics::new(1280.0, 900.0);
        assert!((mid.big_num - 43.52).abs() < 1e-4, "min(3.4vw, 5.2vh) = min(43.52, 46.8)");
        assert!(!mid.low && (mid.big_lh - 47.872).abs() < 1e-4);
        let tiny = Metrics::new(100.0, 100.0);
        assert_eq!((tiny.right_w, tiny.band_h, tiny.big_num), (380.0, 176.0, 28.0), "낮은 화면 규칙이 clamp 보다 앞선다");
        assert_eq!(Metrics::new(2000.0, 900.0).big_num, 46.8, "높이 900: 5.2vh = 46.8");
    }

    #[test]
    fn low_screen_rules_for_alert_faces_and_extra_line() {
        let s = Metrics::new(1280.0, 720.0);
        assert_eq!((s.alert_font, s.alert_lh, s.alert_pad_x, s.alert_rows()), (13.0, 18.0, 10.0, 2));
        assert_eq!((s.face_pad_top, s.face_pad_bot, s.face_span_lh, s.face_h()), (2.0, 3.0, 14.0, 38.0));
        assert_eq!((s.extra_mt, s.extra_lh), (0.0, 13.0));
        assert_eq!(Metrics::new(1280.0, 800.0).alert_rows(), 2);
        let m801 = Metrics::new(1280.0, 801.0);
        assert_eq!((m801.alert_lh, m801.alert_rows()), (20.0, 2), "56 - 16 = 40 → 20px 두 줄");
        let big = Metrics::new(1920.0, 1080.0);
        assert_eq!((big.alert_font, big.alert_lh, big.alert_pad_x, big.alert_rows()), (14.0, 20.0, 12.0, 3), "높이 960 넘으면 76 → 세 줄");
        assert_eq!(big.face_h(), 3.0 + 15.0 + 1.0 + 23.0 + 4.0);
        assert_eq!((big.extra_mt, big.extra_lh), (2.0, 14.0));
        assert_eq!(Metrics::new(1280.0, 959.0).alert_rows(), 2, "960 아래는 56");
    }

    #[test]
    fn tiny_window_never_gives_negative_sizes() {
        let l = Layout::new(vec2(200.0, 150.0));
        for r in [l.view, l.res, l.band, l.ci, l.info, l.settings] {
            assert!(r.width() >= 0.0 && r.height() >= 0.0, "{r:?}");
        }
        let z = Layout::new(vec2(0.0, 0.0));
        assert!(z.view.width() >= 0.0 && z.zones[2].width() >= 0.0);
    }

    #[test]
    fn screw_columns_match_python() {
        let c = screw_columns(494.4, 40.0);
        assert!((c[1].0 - 48.0).abs() < 0.01);
        assert!((c[2].0 - 276.622).abs() < 0.01, "{c:?}");
        assert!((c[3].0 - 414.4).abs() < 0.01);
        assert!((c[4].0 - 450.4).abs() < 0.01 && (c[4].1 - 44.0).abs() < 0.01);
        let narrow = screw_columns(150.0, 40.0);
        assert!(narrow[4].1 >= 20.0 && narrow[1].1 >= 0.0, "좁아도 막대는 20 까지만 줄인다");
    }

    #[test]
    fn fit_contain_centers_and_scales() {
        let area = Rect::from_min_max(pos2(8.0, 64.0), pos2(1385.6, 794.0));
        let (r, s) = fit_contain(1280.0, 800.0, area).unwrap();
        assert!((s - 0.9125).abs() < 1e-6, "높이에 맞춘다: 730 / 800");
        assert!((r.width() - 1168.0).abs() < 0.01 && (r.min.x - 112.8).abs() < 0.01, "{r:?}");
        assert!(fit_contain(0.0, 800.0, area).is_none());
        assert!(fit_contain(10.0, 10.0, Rect::from_min_size(pos2(0.0, 0.0), vec2(0.0, 5.0))).is_none());
    }

    #[test]
    fn camera_picture_keeps_its_aspect_ratio() {
        let pane = Layout::new(vec2(1920.0, 1080.0)).view;
        for (w, h) in [(1600.0, 1216.0), (2048.0, 1536.0), (1280.0, 800.0), (1920.0, 1080.0), (1024.0, 768.0), (640.0, 480.0), (3024.0, 4032.0), (4000.0, 500.0)] {
            let (r, s) = fit_contain(w, h, pane).unwrap();
            assert!(((r.width() / r.height()) - (w / h)).abs() < 1e-3, "{w}x{h}: 비율 그대로 ({r:?})");
            assert!((r.width() - w * s).abs() < 0.01 && (r.height() - h * s).abs() < 0.01, "가로 세로 같은 배율");
            assert!(pane.contains_rect(r.shrink(0.01)), "{w}x{h}: 칸 밖으로 나가지 않는다");
            assert!((r.width() - pane.width()).abs() < 0.01 || (r.height() - pane.height()).abs() < 0.01, "{w}x{h}: 한쪽은 칸에 꼭 맞는다");
            assert!((r.center() - pane.center()).length() < 0.01, "가운데");
        }
        let (r, s) = fit_contain(1600.0, 1216.0, pane).unwrap();
        assert!((s - 730.0 / 1216.0).abs() < 1e-6 && (r.width() - 960.526).abs() < 0.01, "{r:?}");
        assert!((r.min.x - 216.537).abs() < 0.01 && (r.min.y - 64.0).abs() < 0.01, "{r:?}");
    }

    #[test]
    fn center_cross_sits_on_the_picture_center() {
        let ir = Rect::from_min_size(pos2(216.0, 64.0), vec2(960.0, 730.0));
        let near = |a: [Pos2; 2], b: [Pos2; 2]| a.iter().zip(b).all(|(p, q)| (*p - q).length() < 1e-3);
        let [hz, vt] = center_cross(ir);
        assert!(near(hz, [pos2(674.1, 429.0), pos2(717.9, 429.0)]), "가로: 짧은 변 730 의 3% = 21.9 씩 {hz:?}");
        assert!(near(vt, [pos2(696.0, 407.1), pos2(696.0, 450.9)]), "{vt:?}");
        let [hz, _] = center_cross(Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 30.0)));
        assert!(near(hz, [pos2(14.0, 15.0), pos2(26.0, 15.0)]), "{hz:?}");
    }

    #[test]
    fn photo_big_places_picture_over_a_caption_line() {
        let l = photo_big(Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0)));
        assert_eq!(l.bar, Rect::from_min_max(pos2(0.0, 1040.0), pos2(1920.0, 1080.0)));
        assert_eq!(l.img, Rect::from_min_max(pos2(16.0, 16.0), pos2(1904.0, 1024.0)));
        assert_eq!(l.text, Rect::from_min_max(pos2(16.0, 1050.0), pos2(1904.0, 1070.0)));
        let (at, _) = fit_contain(3024.0, 4032.0, l.img).unwrap();
        assert!((at.min.x - 582.0).abs() < 0.01 && (at.max.x - 1338.0).abs() < 0.01 && (at.min.y - 16.0).abs() < 0.01, "{at:?}");
        let tiny = photo_big(Rect::from_min_size(pos2(0.0, 0.0), vec2(20.0, 10.0)));
        assert!(tiny.bar.height() <= 10.0);
        assert!(fit_contain(3.0, 4.0, tiny.img).is_none());
    }

    #[test]
    fn cover_uv_crops_the_long_side() {
        let r = cover_uv(5712.0, 4284.0, 66.0, 60.0);
        assert!((r.min.x - 0.0875).abs() < 1e-4 && (r.max.x - 0.9125).abs() < 1e-4 && r.min.y == 0.0 && r.max.y == 1.0, "{r:?}");
        let t = cover_uv(100.0, 400.0, 50.0, 50.0);
        assert_eq!((t.min.x, t.max.x), (0.0, 1.0));
        assert!((t.min.y - 0.375).abs() < 1e-6 && (t.max.y - 0.625).abs() < 1e-6);
        assert_eq!(cover_uv(0.0, 10.0, 5.0, 5.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    }

    #[test]
    fn shape_ops_scale_and_swap_colors() {
        let shapes = vec![
            Shape::Circle { center: [100, 50], radius: 24, color: [255, 200, 80], thickness: 4 },
            Shape::Line { a: [0, 0], b: [10, 0], color: [0, 210, 255], thickness: 2, aa: true },
            Shape::Rect { x0: 10.0, y0: 20.0, x1: 19.0, y1: 29.0, fill: [17, 17, 17] },
            Shape::Text { x: 12.5, y: 22.0, text: "1번 +6°".into(), size: 26, color: [255, 200, 80] },
            Shape::Hershey { org: [5, 40], text: "1".into(), scale: 1.0, color: [1, 2, 3], thickness: 2 },
        ];
        let ops = shape_ops(&shapes, pos2(100.0, 10.0), 0.5);
        assert_eq!(ops[0], Op::Ring { center: pos2(150.25, 35.25), radius: 12.0, width: 2.0, rgb: [80, 200, 255] });
        assert_eq!(ops[1], Op::Seg { a: pos2(100.25, 10.25), b: pos2(105.25, 10.25), width: 1.0, rgb: [255, 210, 0] });
        assert_eq!(ops[2], Op::Fill { rect: Rect::from_min_max(pos2(105.0, 20.0), pos2(110.0, 25.0)), rgb: [17, 17, 17] });
        assert_eq!(ops[3], Op::Text { pos: pos2(106.25, 21.0), size: 13.0, text: "1번 +6°".into(), rgb: [80, 200, 255], top: true });
        assert!(matches!(ops[4], Op::Text { top: false, size, .. } if size == 15.0));
        assert!(shape_ops(&[], pos2(0.0, 0.0), 1.0).is_empty());
    }

    #[test]
    fn shapes_from_json_reads_python_shapes_and_rejects_bad_ones() {
        let t = r#"[{"op": "circle", "center": [640, 300], "radius": 24, "color": [255, 200, 80], "thickness": 4},
                    {"op": "line", "a": [1, 2], "b": [3, 4], "color": [0, 210, 255], "thickness": 2, "aa": true},
                    {"op": "rect", "x0": 1.5, "y0": 2, "x1": 3, "y1": 4, "fill": [17, 17, 17]},
                    {"op": "text", "x": 1, "y": 2, "text": "1번", "size": 26, "color": [255, 200, 80]},
                    {"op": "hershey", "org": [1, 2], "text": "1", "scale": 0.9, "color": [1, 2, 3], "thickness": 1}]"#;
        let s = shapes_from_json(t).unwrap();
        assert_eq!(s.len(), 5);
        assert_eq!(s[0], Shape::Circle { center: [640, 300], radius: 24, color: [255, 200, 80], thickness: 4 });
        assert_eq!(s[2], Shape::Rect { x0: 1.5, y0: 2.0, x1: 3.0, y1: 4.0, fill: [17, 17, 17] });
        assert!(shapes_from_json(r#"[{"op": "circle", "center": [1], "radius": 1, "color": [1, 2, 3], "thickness": 1}]"#).is_err());
        assert!(shapes_from_json(r#"[{"op": "line", "a": [1, 2], "b": [3, 4], "color": [1, 2, 300], "thickness": 1}]"#).is_err());
        assert!(shapes_from_json(r#"[{"op": "star"}]"#).is_err());
        assert!(shapes_from_json("{}").is_err());
        assert!(shapes_from_json("").is_err());
        assert_eq!(shapes_from_json("[]").unwrap(), vec![]);
    }
}
