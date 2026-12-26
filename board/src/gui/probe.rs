//! 그리기 시험 창.
//! 사진 한 장을 띄우고 그리는 장치의 이름, 메모리, 그린 화면 수를 적는다.

use eframe::egui;
use std::time::{Duration, Instant};

fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmRSS:")).map(|l| l.to_string()))
        .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()))
        .map(|kb| kb / 1024.0)
        .unwrap_or(0.0)
}

struct App {
    img: egui::ColorImage,
    tex: Option<egui::TextureHandle>,
    start: Instant,
    quit_after: Option<Duration>,
    reupload: bool,
    frames: u64,
    last_report: Instant,
    renderer: String,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.renderer.is_empty() {
            if let Some(gl) = frame.gl() {
                use eframe::glow::HasContext;
                let r = unsafe { gl.get_parameter_string(eframe::glow::RENDERER) };
                let v = unsafe { gl.get_parameter_string(eframe::glow::VERSION) };
                self.renderer = format!("{r} / {v}");
                println!("GL_RENDERER {}", self.renderer);
            }
        }
        if self.tex.is_none() || self.reupload {
            match &mut self.tex {
                Some(t) => t.set(self.img.clone(), egui::TextureOptions::LINEAR),
                None => self.tex = Some(ctx.load_texture("camera", self.img.clone(), egui::TextureOptions::LINEAR)),
            }
        }
        self.frames += 1;
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("나사 검사기 (그리기 시험 창)");
            ui.label(format!("그리는 곳: {}", self.renderer));
            ui.label(format!("메모리 {:.0} MB · 화면 {} 장", rss_mb(), self.frames));
            if let Some(t) = &self.tex {
                let avail = ui.available_size();
                let s = (avail.x / 1280.0).min(avail.y / 800.0).max(0.05);
                ui.image((t.id(), egui::vec2(1280.0 * s, 800.0 * s)));
            }
        });
        if self.last_report.elapsed() >= Duration::from_secs(5) {
            println!("t={:.0}s frames={} rss={:.1}MB", self.start.elapsed().as_secs_f64(), self.frames, rss_mb());
            self.last_report = Instant::now();
        }
        if let Ok(path) = std::env::var("SCREW_SHOT") {
            if self.frames == 60 {
                let cb = egui::ScreenshotCallback::new(move |im: std::sync::Arc<egui::ColorImage>| {
                    let [w, h] = im.resolution();
                    let rgb: Vec<u8> = im.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
                    match image::RgbImage::from_raw(w as u32, h as u32, rgb).map(|b| b.save(&path)) {
                        Some(Ok(())) => println!("창 그림 저장: {path} ({w}x{h})"),
                        other => eprintln!("창 그림 저장 실패: {other:?}"),
                    }
                    if std::env::var("SCREW_SHOT_QUIT").is_ok() {
                        std::process::exit(0);
                    }
                });
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
            }
        }
        if let Some(q) = self.quit_after {
            if self.start.elapsed() >= q {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

pub fn run(args: &[String]) -> eframe::Result<()> {
    let Some(path) = args.first().cloned() else {
        eprintln!("쓰는 법: screw-rs gui <사진> [초] [0|1]");
        std::process::exit(2);
    };
    let secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let reupload = args.get(2).map(|s| s == "1").unwrap_or(false);
    let rgb = image::open(&path).expect("사진을 열 수 없습니다").to_rgb8();
    let (w, h) = rgb.dimensions();
    let img = egui::ColorImage::from_rgb([w as usize, h as usize], rgb.as_raw());
    println!("사진 {w}x{h}, 시작 rss={:.1}MB", rss_mb());

    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([std::env::var("SCREW_W").ok().and_then(|v| v.parse().ok()).unwrap_or(1280.0), std::env::var("SCREW_H").ok().and_then(|v| v.parse().ok()).unwrap_or(860.0)]).with_title("나사 검사기 (그리기 시험 창)"),
        ..Default::default()
    };
    eframe::run_native(
        "screw-rs",
        opts,
        Box::new(move |cc| {
            let mut fonts = egui::FontDefinitions::default();
            if let Ok(bytes) = std::fs::read("/usr/share/fonts/truetype/nanum/NanumGothic.ttf") {
                fonts.font_data.insert("nanum".into(), egui::FontData::from_owned(bytes).into());
                fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "nanum".into());
                fonts.families.get_mut(&egui::FontFamily::Monospace).unwrap().push("nanum".into());
            }
            cc.egui_ctx.set_fonts(fonts);
            Ok(Box::new(App {
                img,
                tex: None,
                start: Instant::now(),
                quit_after: if secs > 0 { Some(Duration::from_secs(secs)) } else { None },
                reupload,
                frames: 0,
                last_report: Instant::now(),
                renderer: String::new(),
            }))
        }),
    )
}
