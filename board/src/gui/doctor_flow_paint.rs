//! 순서 안내 점검 창에 쓰는 모양을 그린다.
//! 표시, 화살표, 렌즈, 밝기 막대, 초점 막대, 카메라 거치대.

use super::doctor_size::SHADOW;
use super::motion;
use super::records::widgets::font;
use super::theme;
use crate::doctor::flow::aperture;
use crate::doctor::flow::lens::{self, Turn};
use eframe::egui::{self, Align2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

pub const SOFT: Color32 = Color32::from_gray(200);
pub const RING: Color32 = Color32::from_gray(70);
pub const LATER: Color32 = Color32::from_gray(118);
pub const GREEN_TEXT: Color32 = Color32::from_rgb(110, 205, 150);
pub const TICK_BG: Color32 = Color32::from_rgb(30, 58, 43);
pub const RED_TEXT: Color32 = Color32::from_rgb(226, 120, 112);
pub const GLARE: Color32 = Color32::from_rgb(255, 196, 60);
pub const CARD: Color32 = Color32::from_rgb(42, 37, 24);
const DARK_TEXT: Color32 = Color32::from_gray(20);
const NOTE: Color32 = Color32::from_gray(205);

fn gray(v: u8) -> Color32 {
    Color32::from_gray(v)
}

pub fn line(p: &Painter, pts: Vec<Pos2>, w: f32, c: Color32) {
    if c.a() == 255 {
        for q in [pts.first(), pts.last()].into_iter().flatten() {
            p.circle_filled(*q, w / 2.0, c);
        }
    }
    p.add(Shape::line(pts, Stroke::new(w, c)));
}

pub fn arrow(p: &Painter, a: Pos2, b: Pos2, w: f32, head: f32, c: Color32) {
    let d = b - a;
    if d.length() < 1.0 {
        return;
    }
    let u = d / d.length();
    let n = vec2(-u.y, u.x);
    p.line_segment([a, b - u * head * 0.8], Stroke::new(w, c));
    p.add(Shape::convex_polygon(vec![b, b - u * head + n * head * 0.62, b - u * head - n * head * 0.62], c, Stroke::NONE));
}

pub fn arrow_shadowed(p: &Painter, a: Pos2, b: Pos2, w: f32, head: f32) {
    arrow(p, a, b, w + 4.0 * w / 7.0 + 1.0, head + 3.0, SHADOW);
    arrow(p, a, b, w, head, Color32::WHITE);
}

pub fn ring(p: &Painter, c: Pos2, r: f32, w: f32, col: Color32) {
    p.circle_stroke(c, r - w, Stroke::new(w, col));
}

pub fn arc(p: &Painter, c: Pos2, r: f32, w: f32, from: f64, sweep: f64, col: Color32) {
    let mid = (r - w / 2.0) as f64;
    let pts = motion::arc(from, sweep, 36).iter().map(|q| c + vec2((q[0] * mid) as f32, (q[1] * mid) as f32)).collect();
    p.add(Shape::line(pts, Stroke::new(w, col)));
}

pub fn spinner(p: &Painter, c: Pos2, r: f32, w: f32, ms: f64) {
    ring(p, c, r, w, RING);
    arc(p, c, r, w, motion::turn(ms), motion::ARC_DEG, Color32::WHITE);
}

pub fn tick(p: &Painter, c: Pos2, r: f32, q: f64) {
    p.circle_filled(c, r, theme::NORMAL);
    let pts: Vec<Pos2> = motion::stroke(q).iter().map(|v| c + vec2(v[0] as f32, v[1] as f32) * r).collect();
    if !pts.is_empty() {
        line(p, pts, (r * 0.225).max(1.8), Color32::WHITE);
    }
}

pub fn bad(p: &Painter, c: Pos2, r: f32) {
    p.circle_filled(c, r, theme::ERROR);
    p.text(c, Align2::CENTER_CENTER, "!", theme::bold((1.42 * r).max(9.0)), Color32::WHITE);
}

pub fn warn(p: &Painter, c: Pos2, r: f32) {
    let pts = vec![c + vec2(0.0, -r), c + vec2(1.13 * r, 0.93 * r), c + vec2(-1.13 * r, 0.93 * r)];
    p.add(Shape::convex_polygon(pts, theme::NONE, Stroke::NONE));
    p.text(c + vec2(0.0, 0.25 * r), Align2::CENTER_CENTER, "!", theme::bold((1.25 * r).max(9.0)), DARK_TEXT);
}

pub fn skipped(p: &Painter, c: Pos2, r: f32) {
    p.circle_filled(c, r, RING);
    line(p, vec![c - vec2(0.42 * r, 0.0), c + vec2(0.42 * r, 0.0)], (r * 0.2).max(1.8), gray(170));
}

pub fn sheen(p: &Painter, full: Rect, ms: f64, half: f32) {
    const N: u32 = 16;
    let (a, b, half) = (full.left() as f64, full.right() as f64, half as f64);
    if b - a < 2.0 {
        return;
    }
    let center = motion::sheen(ms, a, b, half);
    let (from, to) = ((center - half).clamp(a, b), (center + half).clamp(a, b));
    if to <= from {
        return;
    }
    let mut mesh = Mesh::default();
    for i in 0..=N {
        let x = from + (to - from) * f64::from(i) / f64::from(N);
        let c = Color32::from_black_alpha((motion::glow(x, center, half, a, b) * 110.0).round() as u8);
        mesh.colored_vertex(pos2(x as f32, full.top()), c);
        mesh.colored_vertex(pos2(x as f32, full.bottom()), c);
    }
    strip(&mut mesh, N);
    p.add(mesh);
}

fn strip(mesh: &mut Mesh, n: u32) {
    for i in 0..n {
        let v = 2 * i;
        mesh.add_triangle(v, v + 1, v + 2);
        mesh.add_triangle(v + 1, v + 2, v + 3);
    }
}

pub fn shade(p: &Painter, pic: Rect, h: f32) {
    let mut m = Mesh::default();
    for (y, a) in [(pic.bottom() - h, 0), (pic.bottom(), 178)] {
        m.colored_vertex(pos2(pic.left(), y), Color32::from_black_alpha(a));
        m.colored_vertex(pos2(pic.right(), y), Color32::from_black_alpha(a));
    }
    strip(&mut m, 1);
    p.add(m);
}

pub fn tag(p: &Painter, area: Rect, at: Pos2, text: &str, size: f32, right: bool) {
    let g = p.layout_no_wrap(text.into(), theme::bold(size), Color32::WHITE);
    let (w, h) = (g.size().x + 1.2 * size, 1.74 * size);
    let x = (if right { at.x - w } else { at.x }).clamp(area.left() + 2.0, (area.right() - w - 2.0).max(area.left() + 2.0));
    let y = at.y.clamp(area.top() + h / 2.0 + 2.0, (area.bottom() - h / 2.0 - 2.0).max(area.top() + h / 2.0 + 2.0));
    let r = Rect::from_min_size(pos2(x, y - h / 2.0), vec2(w, h));
    p.rect_filled(r, 5.0, Color32::from_black_alpha(235));
    p.galley(Align2::CENTER_CENTER.align_size_within_rect(g.size(), r).min, g, Color32::WHITE);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub k: f32,
}

pub fn track(pic: Rect) -> Track {
    let k = pic.width() / super::doctor_size::BASE_W;
    let g = k.max(0.75);
    Track { x0: pic.left() + 96.0 * k, x1: pic.right() - 96.0 * k, y: pic.bottom() - 52.0 * g, k: g }
}

pub const B_MAX: f64 = 200.0;
pub const B_OK: (f64, f64) = crate::tuning_fit::BAND;

impl Track {
    pub fn bright(&self, v: f64) -> f32 {
        self.x0 + (self.x1 - self.x0) * (v.clamp(0.0, B_MAX) / B_MAX) as f32
    }

    pub fn focus(&self, v: f64) -> f32 {
        self.x0 + (self.x1 - self.x0) * v.clamp(0.0, 1.0) as f32
    }
}

pub fn trail(from: Option<f64>, v: f64) -> Vec<f64> {
    from.filter(|a| (v - a).abs() > 8.0).map_or(vec![], |a| vec![a, a + (v - a) * 0.36, a + (v - a) * 0.70])
}

pub fn photo_note(p: &Painter, t: &Track, text: &str) {
    p.text(pos2(t.bright(100.0), t.y + 33.0 * t.k), Align2::CENTER_CENTER, text, font((16.0 * t.k).max(12.0)), gray(225));
}

pub fn bright_gauge(p: &Painter, t: &Track, v: f64, from: Option<f64>, aim: bool) {
    let (k, y) = (t.k, t.y);
    let ok = (B_OK.0..=B_OK.1).contains(&v);
    let bar = |a: f32, b: f32, h: f32, c: Color32| p.rect_filled(Rect::from_min_max(pos2(a, y - h / 2.0), pos2(b, y + h / 2.0)), h / 2.0, c);
    bar(t.x0 - 3.0 * k, t.x1 + 3.0 * k, 6.0 * k, Color32::from_white_alpha(95));
    bar(t.bright(B_OK.0) - 7.0 * k, t.bright(B_OK.1) + 7.0 * k, 14.0 * k, theme::NORMAL);
    let x = t.bright(v);
    let way = trail(from, v);
    for (i, q) in way.iter().enumerate() {
        let qx = t.bright(*q);
        p.line_segment([pos2(qx, y - 13.0 * k), pos2(qx, y + 13.0 * k)], Stroke::new(3.0 * k, Color32::from_white_alpha(70 + 40 * i as u8)));
    }
    if let Some(a) = way.first().map(|q| t.bright(*q)).filter(|a| (x - a).abs() > 44.0 * k) {
        arrow(p, pos2(a, y - 26.0 * k), pos2(if x > a { x - 34.0 * k } else { x + 34.0 * k }, y - 26.0 * k), 2.2 * k, 9.0 * k, Color32::from_white_alpha(170));
    }
    if !ok && way.is_empty() {
        let (sign, edge) = if v < B_OK.0 { (1.0, t.bright(B_OK.0)) } else { (-1.0, t.bright(B_OK.1)) };
        let n = (((edge - x).abs() / (46.0 * k)) as usize).clamp(1, 5);
        for i in 0..n {
            let cx = x + sign * (34.0 + 26.0 * i as f32) * k;
            if (edge - cx) * sign < 14.0 * k {
                break;
            }
            let pts = vec![pos2(cx - sign * 5.0 * k, y - 6.0 * k), pos2(cx + sign * 3.0 * k, y), pos2(cx - sign * 5.0 * k, y + 6.0 * k)];
            p.add(Shape::line(pts, Stroke::new(2.6 * k, Color32::from_white_alpha(255 - 38 * i as u8))));
        }
    }
    let col = if ok { theme::NORMAL } else { Color32::WHITE };
    let needle = |w: f32, c: Color32| p.rect_filled(Rect::from_min_max(pos2(x - w / 2.0, y - 19.0 * k - w / 2.0), pos2(x + w / 2.0, y + 16.0 * k + w / 2.0)), w / 2.0, c);
    needle(10.0 * k, Color32::from_black_alpha(170));
    needle(5.0 * k, Color32::WHITE);
    p.rect_filled(Rect::from_min_max(pos2(x - 27.0 * k, y - 62.0 * k), pos2(x + 27.0 * k, y - 32.0 * k)), 15.0 * k, col);
    p.add(Shape::convex_polygon(vec![pos2(x - 6.0 * k, y - 33.0 * k), pos2(x + 6.0 * k, y - 33.0 * k), pos2(x, y - 24.0 * k)], col, Stroke::NONE));
    p.text(pos2(x, y - 47.0 * k), Align2::CENTER_CENTER, format!("{}", v.round() as i64), theme::bold(18.0 * k), if ok { Color32::WHITE } else { DARK_TEXT });
    let under = y + 33.0 * k;
    let small = (15.0 * k).max(12.0);
    p.text(pos2(t.x0, under), Align2::LEFT_CENTER, "어두움", font(small), NOTE);
    p.text(pos2(t.x1, under), Align2::RIGHT_CENTER, "밝음", font(small), NOTE);
    let mid = pos2(t.bright(100.0), under);
    if aim {
        line(p, vec![pos2(mid.x, y + 10.0 * k), pos2(mid.x, y + 20.0 * k)], 3.0 * k, GREEN_TEXT);
        p.text(mid, Align2::CENTER_CENTER, "목표 100", theme::bold(small), GREEN_TEXT);
    } else {
        p.text(mid, Align2::CENTER_CENTER, "알맞음 80~120", theme::bold(small), GREEN_TEXT);
    }
}

pub fn focus_meter(p: &Painter, t: &Track, len: f64, mark: Option<f64>, at_best: bool) {
    let (k, y) = (t.k, t.y);
    let mut m = Mesh::default();
    for (x, a) in [(t.x0, 95), (t.x0 + 0.7 * (t.x1 - t.x0), 95), (t.x1, 0)] {
        m.colored_vertex(pos2(x, y - 3.0 * k), Color32::from_white_alpha(a));
        m.colored_vertex(pos2(x, y + 3.0 * k), Color32::from_white_alpha(a));
    }
    strip(&mut m, 2);
    p.add(m);
    let col = if at_best { theme::NORMAL } else { Color32::WHITE };
    let x = t.focus(len);
    let h = 7.0 * k;
    let under = y + 33.0 * k;
    let small = (15.0 * k).max(12.0);
    p.rect_filled(Rect::from_min_max(pos2(t.x0 - h, y - h), pos2(x + h, y + h)), h, col);
    if let Some(bx) = mark.map(|m| t.focus(m)) {
        let foot = (22.0 * k).min(under - y - 0.75 * small - 1.0);
        p.line_segment([pos2(bx, y - 24.0 * k), pos2(bx, y + foot + 2.0 * k)], Stroke::new(8.0 * k, Color32::from_black_alpha(150)));
        p.line_segment([pos2(bx, y - 22.0 * k), pos2(bx, y + foot)], Stroke::new(4.0 * k, col));
        p.add(Shape::convex_polygon(vec![pos2(bx - 10.0 * k, y - 36.0 * k), pos2(bx + 10.0 * k, y - 36.0 * k), pos2(bx, y - 22.0 * k)], col, Stroke::NONE));
        p.text(pos2(bx, y - 52.0 * k), Align2::CENTER_CENTER, "가장 선명했던 곳", font((15.0 * k).max(12.0)), gray(230));
        if !at_best && bx - x > 70.0 * k {
            arrow(p, pos2(x + 16.0 * k, y - 28.0 * k), pos2(bx - 22.0 * k, y - 28.0 * k), 3.0 * k, 11.0 * k, Color32::WHITE);
        }
    }
    p.text(pos2(t.x0, under), Align2::LEFT_CENTER, "흐림", font(small), NOTE);
    p.text(pos2(t.x1 - 16.0 * k, under), Align2::RIGHT_CENTER, "더 선명", font(small), NOTE);
    p.add(Shape::line(vec![pos2(t.x1 - 9.0 * k, under - 6.0 * k), pos2(t.x1 - 2.0 * k, under), pos2(t.x1 - 9.0 * k, under + 6.0 * k)], Stroke::new(1.8 * k, NOTE)));
}

pub fn mini_bright(p: &Painter, x1: f32, y: f32, w: f32, v: f64) {
    let x0 = x1 - w;
    let at = |b: f64| x0 + w * (b.clamp(0.0, B_MAX) / B_MAX) as f32;
    p.rect_filled(Rect::from_min_max(pos2(x0, y - 3.0), pos2(x1, y + 3.0)), 3.0, RING);
    p.rect_filled(Rect::from_min_max(pos2(at(B_OK.0), y - 3.0), pos2(at(B_OK.1), y + 3.0)), 0.0, theme::NORMAL);
    p.rect_filled(Rect::from_min_max(pos2(at(v) - 2.0, y - 9.0), pos2(at(v) + 2.0, y + 9.0)), 1.0, theme::FG);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Aperture,
    Focus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Full,
    Short,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spin {
    No,
    One(Turn),
    Both,
}

pub const DIGIT_MIN: f32 = 12.0;
pub const DIGIT: f32 = 0.118;
const DIGIT_HIT: f32 = 0.145;
pub const NAME_X: f32 = 1.62;

pub fn bands(which: Which, form: Form) -> Vec<(&'static str, f32, f32, f32)> {
    let part = |name: &str| match (form, which, name) {
        (Form::Full, ..) => Some((0.0, 1.0)),
        (_, Which::Aperture, "mount" | "aperture") => Some((0.0, 1.0)),
        (_, Which::Aperture, "fixed") => Some((0.0, 0.22 / 0.32)),
        (_, Which::Focus, "fixed") => Some((0.5, 1.0)),
        (_, Which::Focus, "focus" | "front") => Some((0.0, 1.0)),
        _ => None,
    };
    let mut y = 0.0;
    lens::BANDS
        .iter()
        .filter_map(|(name, h, half)| {
            let (a, b) = part(name)?;
            let top = y;
            y += (b - a) as f32 * *h as f32;
            Some((*name, top, y, *half as f32))
        })
        .collect()
}

pub fn lens_height(which: Which, form: Form) -> f32 {
    bands(which, form).last().map_or(0.0, |b| b.2)
}

pub fn shown_digit(text: &str, r: f32) -> bool {
    !too_small(r) || matches!(text, "4" | "2.8" | "2")
}

#[derive(Clone, Copy, Debug)]
pub struct Lens<'a> {
    pub cx: f32,
    pub top: f32,
    pub r: f32,
    pub k: f32,
    pub which: Which,
    pub form: Form,
    pub ring: f64,
    pub spin: Spin,
    pub note: &'a str,
}

fn barrel(p: &Painter, r: Rect, base: f32) {
    const N: u32 = 32;
    let mut m = Mesh::default();
    for i in 0..=N {
        let u = -1.0 + 2.0 * i as f32 / N as f32;
        let c = gray((base * (0.62 + 0.38 * (1.0 - u * u).max(0.0).sqrt())) as u8);
        let x = r.center().x + u * r.width() / 2.0;
        m.colored_vertex(pos2(x, r.top()), c);
        m.colored_vertex(pos2(x, r.bottom()), c);
    }
    strip(&mut m, N);
    p.add(m);
}

fn knob(p: &Painter, cx: f32, yc: f32, rr: f32, deg: f64, hot: bool) -> f32 {
    let (s, c) = (lens::x(deg) as f32, deg.to_radians().cos().abs() as f32);
    let r = 0.135 * rr;
    let (x0, x1) = (cx + 0.97 * s * rr, cx + 1.42 * s * rr);
    p.rect_filled(Rect::from_min_max(pos2(x0, yc - r), pos2(x1, yc + r)), 1.0, gray(if hot { 236 } else { 96 }));
    for i in -3..=3 {
        let y = yc + r * i as f32 / 3.8;
        p.line_segment([pos2(x0 + 2.0, y), pos2(x1 - 1.0, y)], Stroke::new(1.0, gray(if hot { 150 } else { 60 })));
    }
    let e = (r * c).max(2.0);
    let oval = (0..32).map(|i| i as f32 / 32.0 * std::f32::consts::TAU).map(|t| pos2(x1 + e * t.cos(), yc + r * t.sin())).collect();
    p.add(Shape::convex_polygon(oval, gray(if hot { 255 } else { 120 }), Stroke::NONE));
    x1 + e
}

pub fn draw_lens(p: &Painter, l: &Lens) {
    let (cx, rr) = (l.cx, l.r);
    let list = bands(l.which, l.form);
    let y = |name: &str| list.iter().find(|b| b.0 == name).map(|b| (l.top + b.1 * rr, l.top + b.2 * rr));
    let lit = |w: Which| l.which == w;
    let (hot_a, hot_f) = (lit(Which::Aperture), lit(Which::Focus));
    for (name, a, b, half) in &list {
        let r = Rect::from_min_max(pos2(cx - half * rr, l.top + a * rr), pos2(cx + half * rr, l.top + b * rr));
        if *name == "body" {
            p.rect(r, 0.05 * rr, gray(50), Stroke::new(1.2, gray(84)), StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, "카메라", font((0.10 * rr).max(11.0)), gray(165));
            continue;
        }
        let base = match *name {
            "mount" => 84.0,
            "aperture" if hot_a => 66.0,
            "focus" if hot_f => 66.0,
            _ => 44.0,
        };
        barrel(p, r, base);
        p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new((0.012 * rr).max(1.2), gray(14)));
    }
    let turned = lens::rot(l.ring);
    let hot_w = (0.015 * rr).clamp(2.0, 2.4);
    let mut knob_at = None;

    if let Some((a, b)) = y("aperture") {
        let h = b - a;
        let yc = a + 0.52 * h;
        let deg = lens::APERTURE_SCREW + turned;
        if !hot_a {
            knob(p, cx, yc, rr, deg, false);
        }
        for d in lens::digits(l.ring).iter().filter(|d| if hot_a { shown_digit(d.text, rr) } else { !too_small(rr) }) {
            let hit = hot_a && d.n.is_some_and(|n| (n - l.ring).abs() < 1e-6);
            let col = gray(if hit { 255 } else if hot_a { 178 } else { 104 });
            let pts = lens::leader(d).map(|q| pos2(cx + q[0] as f32 * rr, b - q[1] as f32 * h));
            line(p, pts.to_vec(), if hit { 0.024 } else { 0.013 } * rr.max(80.0), col);
            let at = pos2(cx + lens::x(d.num) as f32 * rr, b - 0.66 * h);
            let size = (if hit { DIGIT_HIT } else { DIGIT } * rr).max(DIGIT_MIN);
            if hit {
                let g = p.layout_no_wrap(d.text.into(), theme::bold(size), DARK_TEXT);
                let half = vec2(g.size().x / 2.0 + 0.024 * rr.max(100.0), (0.105 * rr).max(0.6 * size));
                p.rect_filled(Rect::from_center_size(at, 2.0 * half), 0.035 * rr, Color32::WHITE);
                p.galley(at - g.size() / 2.0, g, DARK_TEXT);
            } else {
                p.text(at, Align2::CENTER_CENTER, d.text, theme::bold(size), col);
            }
        }
        let mx = cx + lens::x(lens::MARK) as f32 * rr;
        p.rect_filled(Rect::from_min_max(pos2(mx - 0.030 * rr, b + 0.02 * rr), pos2(mx + 0.030 * rr, b + 0.17 * rr)), 0.0, gray(if hot_a { 255 } else { 120 }));
        if hot_a {
            p.rect_stroke(Rect::from_min_max(pos2(cx - rr, a), pos2(cx + rr, b)), 1.0, Stroke::new(hot_w, Color32::WHITE), StrokeKind::Middle);
            knob_at = Some((knob(p, cx, yc, rr, deg, true), yc));
        }
    }

    if let Some((a, b)) = y("focus") {
        let h = b - a;
        let thin = a + 0.76 * h;
        p.line_segment([pos2(cx - rr, thin), pos2(cx + rr, thin)], Stroke::new(1.0, gray(34)));
        let yk = a + 0.52 * h;
        if !hot_f {
            knob(p, cx, yk, rr, lens::FOCUS_SCREW, false);
        }
        let (yc, col, t) = (a + 0.40 * h, gray(if hot_f { 240 } else { 104 }), 0.062 * rr);
        for (x, text) in [(-0.13, "NEAR"), (0.56, "FAR")] {
            p.text(pos2(cx + x * rr, yc), Align2::CENTER_CENTER, text, theme::bold(0.165 * rr), col);
        }
        for (tip, back) in [(-0.62, -0.47), (0.89, 0.78)] {
            p.add(Shape::convex_polygon(vec![pos2(cx + tip * rr, yc), pos2(cx + back * rr, yc - t), pos2(cx + back * rr, yc + t)], col, Stroke::NONE));
        }
        if hot_f {
            p.rect_stroke(Rect::from_min_max(pos2(cx - 1.015 * rr, a), pos2(cx + 1.015 * rr, b)), 1.0, Stroke::new(hot_w, Color32::WHITE), StrokeKind::Middle);
            knob_at = Some((knob(p, cx, yk, rr, lens::FOCUS_SCREW, true), yk));
        }
    }

    if let Some((a, b)) = y(if hot_a { "mount" } else { "front" }).filter(|_| l.spin != Spin::No) {
        let (left, right) = (matches!(l.spin, Spin::Both | Spin::One(Turn::Left)), matches!(l.spin, Spin::Both | Spin::One(Turn::Right)));
        let head = 0.092 * rr;
        let ym = (a + b) / 2.0 + 0.02 * rr;
        let at = |i: usize| {
            let u = -1.0 + 2.0 * i as f32 / 24.0;
            pos2(cx + u * 0.60 * rr, ym - 0.045 * rr * (1.0 - u * u))
        };
        let (lo, hi) = (if left { 3 } else { 0 }, if right { 21 } else { 24 });
        line(p, (lo..=hi).map(at).collect(), (0.028 * rr).max(2.6), Color32::WHITE);
        for (on, tip, s) in [(right, at(24), 1.0), (left, at(0), -1.0)] {
            if on {
                let x = tip.x - s * 1.5 * head;
                p.add(Shape::convex_polygon(vec![pos2(tip.x, tip.y + 0.008 * rr), pos2(x, tip.y - 0.8 * head - 0.008 * rr), pos2(x, tip.y + 0.8 * head - 0.008 * rr)], Color32::WHITE, Stroke::NONE));
            }
        }
    }

    if hot_a && l.form == Form::Short {
        return;
    }
    let lx = cx + NAME_X * rr;
    let name = |text: &str, y1: f32, mut pts: Vec<Pos2>, f: egui::FontId, col: Color32| {
        pts.push(pos2(lx - 8.0 * l.k, y1));
        p.add(Shape::line(pts, Stroke::new(1.4, gray(150))));
        p.text(pos2(lx, y1), Align2::LEFT_CENTER, text, f, col);
    };
    let (big, small) = (theme::bold((21.0 * l.k).max(14.0)), theme::bold((17.0 * l.k).max(13.0)));
    let note = |col: Color32| {
        if let Some((kx, ky)) = knob_at {
            name(l.note, ky, vec![pos2(kx + 3.0, ky)], small.clone(), col);
        }
    };
    if let (true, Some((a, b)), Some((m, _))) = (hot_a, y("aperture"), y("mount")) {
        let yt = m + 0.06 * rr;
        name("조리개 링", yt, vec![pos2(cx + 0.985 * rr, a + 0.03 * rr), pos2(cx + 1.10 * rr, yt)], big, theme::FG);
        note(SOFT);
        let yl = b + 0.095 * rr;
        name("흰 표시선", yl, vec![pos2(cx + (lens::x(lens::MARK) as f32 + 0.05) * rr, yl)], small.clone(), SOFT);
    } else if let (true, Some((a, _))) = (hot_f, y("focus")) {
        let yt = a - 0.10 * rr;
        name("초점 링", yt, vec![pos2(cx + rr, a + 0.03 * rr), pos2(cx + 1.10 * rr, yt)], big, theme::FG);
        note(if l.spin == Spin::No { SOFT } else { theme::FG });
    }
}

pub fn stand(p: &Painter, at: Pos2, k: f32, down: bool) {
    let r = |x0: f32, y0: f32, x1: f32, y1: f32, c: Color32, round: f32| {
        p.rect_filled(Rect::from_min_max(at + vec2(x0, y0) * k, at + vec2(x1, y1) * k), round, c);
    };
    let cy = if down { 30.0 } else { 62.0 };
    let dim = gray(66);
    r(6.0, 0.0, 11.0, 190.0, dim, 0.0);
    r(-6.0, 190.0, 100.0, 194.0, dim, 0.0);
    r(11.0, cy - 3.0, 30.0, cy + 3.0, dim, 0.0);
    r(26.0, cy - 15.0, 72.0, cy + 13.0, theme::FG, 4.0);
    r(38.0, cy + 13.0, 60.0, cy + 27.0, theme::FG, 2.0);
    r(22.0, 160.0, 76.0, 190.0, gray(120), 3.0);
    let (a, b) = if down { (cy - 12.0, cy + 44.0) } else { (cy + 20.0, cy - 36.0) };
    arrow(p, at + vec2(90.0, a) * k, at + vec2(90.0, b) * k, 3.2 * k, 12.0 * k, theme::FG);
}

pub fn spin_to(ring_now: f64, to: f64) -> Spin {
    lens::direction(ring_now, to).map_or(Spin::No, Spin::One)
}

pub fn too_small(r: f32) -> bool {
    DIGIT * r < DIGIT_MIN
}

pub fn digit_text(n: f64) -> String {
    aperture::text(n)
}
