//! 화면의 색, 글꼴, 기본 모양.
//! 나눔 글꼴 파일을 읽어 egui 에 넣는다.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily};

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const BG: Color32 = hex(0x111111);
pub const PANEL: Color32 = hex(0x1b1b1b);
pub const PANEL2: Color32 = hex(0x252525);
pub const HOVER: Color32 = hex(0x2f2f2f);
pub const LINE: Color32 = hex(0x2e2e2e);
pub const FG: Color32 = hex(0xf0f0f0);
pub const MUTED: Color32 = hex(0x8c8c8c);
pub const DIM: Color32 = hex(0x5a5a5a);
pub const HINT: Color32 = hex(0x757575);
pub const INV_BG: Color32 = hex(0xf0f0f0);
pub const INV_FG: Color32 = hex(0x111111);
pub const NORMAL: Color32 = hex(0x3f9d6b);
pub const ERROR: Color32 = hex(0xd2504a);
pub const NONE: Color32 = hex(0xb8922e);

pub const GAP: f32 = 8.0;
pub const TOP_H: f32 = 48.0;

pub const SQUARE_B: &str = "square_b";
pub const MONO_B: &str = "mono_b";

pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let dir = "/usr/share/fonts/truetype/nanum/";
    for (name, file) in [("square", "NanumSquareR.ttf"), (SQUARE_B, "NanumSquareB.ttf"), ("coding", "NanumGothicCoding.ttf"), (MONO_B, "NanumGothicCodingBold.ttf")] {
        if let Ok(b) = std::fs::read(format!("{dir}{file}")) {
            f.font_data.insert(name.into(), FontData::from_owned(b).into());
        }
    }
    let has = |n: &str| f.font_data.contains_key(n);
    if has("square") {
        f.families.entry(FontFamily::Proportional).or_default().insert(0, "square".into());
    }
    if has("coding") {
        f.families.entry(FontFamily::Monospace).or_default().insert(0, "coding".into());
    }
    if has(SQUARE_B) {
        f.families.insert(FontFamily::Name(SQUARE_B.into()), vec![SQUARE_B.into(), "square".into()]);
    } else {
        f.families.insert(FontFamily::Name(SQUARE_B.into()), f.families[&FontFamily::Proportional].clone());
    }
    let mono_b = if has(MONO_B) { vec![MONO_B.into(), SQUARE_B.into()] } else { f.families[&FontFamily::Name(SQUARE_B.into())].clone() };
    f.families.insert(FontFamily::Name(MONO_B.into()), mono_b);
    f
}

pub fn mono_bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name(MONO_B.into()))
}

pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name(SQUARE_B.into()))
}

pub fn style(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = PANEL2;
    v.override_text_color = Some(FG);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
        w.corner_radius = egui::CornerRadius::ZERO;
        w.bg_stroke = egui::Stroke::NONE;
    }
    v.widgets.inactive.weak_bg_fill = PANEL2;
    v.widgets.inactive.bg_fill = PANEL2;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.noninteractive.bg_fill = PANEL;
    v.selection.bg_fill = INV_BG;
    v.selection.stroke = egui::Stroke::new(1.0, INV_FG);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(16.0));
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        s.spacing.item_spacing = egui::vec2(2.0, 2.0);
        s.spacing.button_padding = egui::vec2(12.0, 10.0);
    });
}
