//! 프로그램 시작점. 첫 명령을 보고 할 일을 나눈다.
//! app: 검사 프로그램. 설정 파일 하나를 받아 카메라, 검사기, 모델을 준비하고 창을 띄운다.
//!      --fake 는 저장해 둔 장면 폴더로 화면만 띄운다.
//! detect: 모델과 사진들을 받아 찾은 나사를 JSON 으로 한 줄씩 적는다.
//! camera: 카메라를 몇 초 받아 장수와 속도를 적고 한 장을 저장한다.
//! gui: 그리기 시험 창.

use screw_rs::{camera, cv, detect, gui, inspector};

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppArgs {
    Fake(String),
    Real(String),
    Usage,
}

const APP_USAGE: &str = "쓰는 법: screw-rs app [settings.json] | screw-rs app --fake <장면 폴더>";

fn app_args(rest: &[String]) -> AppArgs {
    let opt = |s: &String| s.starts_with('-');
    match rest {
        [] => AppArgs::Real("settings.json".into()),
        [dd] if dd == "--" => AppArgs::Real("settings.json".into()),
        [dd, path, ..] if dd == "--" => AppArgs::Real(path.clone()),
        [fake, dir, more @ ..] if fake == "--fake" && !opt(dir) && !more.iter().any(opt) => AppArgs::Fake(dir.clone()),
        [path, more @ ..] if !opt(path) && !more.iter().any(opt) => AppArgs::Real(path.clone()),
        _ => AppArgs::Usage,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Cmd {
    Gui(Vec<String>),
    Detect { model: String, photos: Vec<String> },
    App(AppArgs),
    Camera(Vec<String>),
    Usage,
}

const USAGE: &str = "쓰는 법: screw-rs gui <사진> [초] [0|1] | screw-rs detect <모델.rknn> <사진...> | screw-rs app [settings.json] | screw-rs app --fake <장면 폴더> | screw-rs camera <소스> [초] [가로] [세로] [저장.jpg]";

fn command(args: &[String]) -> Cmd {
    match args {
        [c, rest @ ..] if c == "app" => Cmd::App(app_args(rest)),
        [_, rest @ ..] if rest.iter().any(|s| s.starts_with('-')) => Cmd::Usage,
        [c, rest @ ..] if c == "gui" => Cmd::Gui(rest.to_vec()),
        [c, model, photos @ ..] if c == "detect" && !photos.is_empty() => Cmd::Detect { model: model.clone(), photos: photos.to_vec() },
        [c, rest @ ..] if c == "camera" && !rest.is_empty() => Cmd::Camera(rest.to_vec()),
        _ => Cmd::Usage,
    }
}

fn main() {
    unsafe { libc::mallopt(libc::M_ARENA_MAX, 1) };
    env_logger::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match command(&args) {
        Cmd::Gui(rest) => {
            if let Err(e) = gui::run(&rest) {
                eprintln!("창 오류: {e}");
                std::process::exit(1);
            }
        }
        Cmd::Detect { model, photos } => {
            let mut det = match detect::Detector::new(&model, detect::CONF) {
                Ok(d) => d,
                Err(e) => { eprintln!("{e}"); std::process::exit(1) }
            };
            eprintln!("모델 입력 {:?}, 출력 {:?}", det.rk.input, det.rk.outputs);
            for p in &photos {
                let img = match cv::imread(p) { Ok(i) => i, Err(e) => { eprintln!("{e}"); continue } };
                match det.detect(&img) {
                    Ok(ds) => {
                        let line = serde_json::json!({"image": p, "w": img.w, "h": img.h, "dets": ds, "ms": det.timing});
                        println!("{line}");
                    }
                    Err(e) => eprintln!("{p}: {e}"),
                }
            }
        }
        Cmd::App(app) => {
            match app {
                AppArgs::Fake(dir) => match gui::fake::Fake::open(std::path::Path::new(&dir)) {
                    Ok(f) => {
                        if let Err(e) = gui::run_app(std::sync::Arc::new(f), "나사 검사") {
                            eprintln!("창 오류: {e}");
                            std::process::exit(1);
                        }
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                },
                AppArgs::Usage => {
                    eprintln!("{APP_USAGE}");
                    std::process::exit(2);
                }
                AppArgs::Real(path) => {
                    let r = run_app(&path);
                    if let Err(e) = &r {
                        eprintln!("{e}");
                    }
                    leave(if r.is_ok() { 0 } else { 1 });
                }
            }
        }
        Cmd::Camera(args) => {
            let secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
            let size = (args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1920), args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1080));
            let cam = camera::Camera::start(&args[0], std::time::Duration::from_secs(3), size);
            let t0 = std::time::Instant::now();
            let (mut k, mut n, mut first, mut last) = (0u64, 0u64, None, None);
            while t0.elapsed().as_secs() < secs {
                if let Some((img, k2)) = cam.latest(k) {
                    n += 1;
                    k = k2;
                    first.get_or_insert(t0.elapsed());
                    last = Some(img);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let el = t0.elapsed().as_secs_f64() - first.map(|d| d.as_secs_f64()).unwrap_or(0.0);
            let rss = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().find(|l| l.starts_with("VmRSS")).unwrap_or("").to_string();
            println!("상태: {} | 받은 화면 {n} 장, 첫 화면까지 {:?}, 초당 {:.1} 장 | {rss}", cam.status(), first, n as f64 / el.max(1e-9));
            if let (Some(img), Some(out)) = (last, args.get(4)) {
                println!("크기 {}x{}, 저장 {}", img.w, img.h, cv::imwrite(out, &img).map(|_| "됨".to_string()).unwrap_or_else(|e| e));
            }
        }
        Cmd::Usage => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

fn run_app(path: &str) -> Result<(), String> {
    let ins = open_app(path)?;
    let out = gui::run_app(ins.clone(), "나사 검사").map_err(|e| format!("창 오류: {e}"));
    if !ins.stop() {
        eprintln!("모델 비교가 제때 끝나지 않아 기다리지 않고 프로그램을 끝냅니다");
    }
    out
}

fn open_app(path: &str) -> Result<std::sync::Arc<inspector::Inspector>, String> {
    use std::sync::Arc;
    let p = std::path::Path::new(path);
    let here = std::path::absolute(p).map_err(|e| format!("설정 파일 경로를 알 수 없습니다({path}): {e}"))?.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let sf = screw_rs::settings::SettingsFile::open(p, &here)?;
    let cs = sf.data.camera();
    let tuning = match sf.data.extra_get(screw_rs::tuning::SETTINGS_KEY).map(screw_rs::tuning::Tuning::from_json) {
        None => screw_rs::tuning::Tuning::default(),
        Some(Ok((t, warn))) => {
            for w in warn {
                eprintln!("[카메라 튜닝] 설정 파일의 {}: {w}", screw_rs::tuning::SETTINGS_KEY);
            }
            t
        }
        Some(Err(e)) => {
            eprintln!("[카메라 튜닝] 설정 파일의 {} 을 쓰지 않습니다: {e}", screw_rs::tuning::SETTINGS_KEY);
            screw_rs::tuning::Tuning::default()
        }
    };
    let params = camera::Params { folder_interval: cs.interval().unwrap_or(std::time::Duration::from_secs(3)), size: cs.size(), ..camera::Params::default() };
    let cam = camera::Camera::start_tuned(&cs.source, params, tuning);
    let warning = sf.warning.clone();
    let source = camera::shown_source(&sf.data.source);
    let named = !sf.data.model.is_empty();
    let ins = Arc::new(inspector::Inspector::new(sf, Box::new(cam), Arc::new(inspector::SystemClock), inspector::Options::default()));
    let note = if warning.is_empty() { String::new() } else { format!(" 알림: {warning}") };
    println!("나사 검사 프로그램 (소스 {source}){note}");
    let e = if named { ins.load_model(None) } else { ins.load_auto() };
    let (name, _) = ins.model();
    println!("모델 {}{}", if name.is_empty() { "없음" } else { &name }, if e.is_empty() { " (rknn(NPU))".to_string() } else { format!(" 오류: {e}") });
    let st = ins.state_now();
    let show = |v: &screw_rs::store::Py| screw_rs::store::dumps(v);
    println!("오늘 기록 {} 건, 부품 {} 다음 면 {}, 카메라: {}", show(st.at("today").at("count")), show(st.at("unit").at("product")), show(st.at("unit").at("face")), show(st.at("camera")));
    ins.start();
    Ok(ins)
}

fn leave(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    unsafe { libc::_exit(code) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn app_args_refuse_unknown_options() {
        assert_eq!(app_args(&args(&[])), AppArgs::Real("settings.json".into()));
        assert_eq!(app_args(&args(&["/opt/x/settings.json"])), AppArgs::Real("/opt/x/settings.json".into()));
        assert_eq!(app_args(&args(&["a.json", "b"])), AppArgs::Real("a.json".into()));
        assert_eq!(app_args(&args(&["--fake", "tests/data/gui_a"])), AppArgs::Fake("tests/data/gui_a".into()));
        assert_eq!(app_args(&args(&["--fake", "d", "x"])), AppArgs::Fake("d".into()));
        assert_eq!(app_args(&args(&["--fake"])), AppArgs::Usage);
        assert_eq!(app_args(&args(&["--fake", "--help"])), AppArgs::Usage);
        for a in [&["--help"][..], &["-h"], &["-"], &["--fak", "d"], &["--version"], &["settings.json", "--help"], &["--fake", "d", "--help"], &["--help", "settings.json"], &["-x", "--fake", "d"]] {
            assert_eq!(app_args(&args(a)), AppArgs::Usage, "{a:?}");
        }
        assert!(APP_USAGE.contains("app [settings.json]") && APP_USAGE.contains("app --fake <장면 폴더>"));
    }

    #[test]
    fn app_args_take_a_dash_name_after_two_dashes() {
        assert_eq!(app_args(&args(&["./-x.json"])), AppArgs::Real("./-x.json".into()));
        assert_eq!(app_args(&args(&["--", "-x.json"])), AppArgs::Real("-x.json".into()));
        assert_eq!(app_args(&args(&["--"])), AppArgs::Real("settings.json".into()));
        assert_eq!(app_args(&args(&["--", "--help"])), AppArgs::Real("--help".into()));
        assert_eq!(app_args(&args(&["--help"])), AppArgs::Usage);
    }

    #[test]
    fn command_refuses_options_for_every_subcommand() {
        for c in ["gui", "detect", "camera"] {
            for bad in [&["--help"][..], &["-h"], &["x", "--help"], &["a.rknn", "b.jpg", "-v"], &["--"], &["-1"]] {
                assert_eq!(command(&args(&[&[c][..], bad].concat())), Cmd::Usage, "{c} {bad:?}");
            }
        }
        for bad in [&[][..], &["--help"], &["-h"], &["help"], &["--", "app"]] {
            assert_eq!(command(&args(bad)), Cmd::Usage, "{bad:?}");
        }
    }

    #[test]
    fn command_reads_each_subcommand() {
        assert_eq!(command(&args(&["gui"])), Cmd::Gui(vec![]));
        assert_eq!(command(&args(&["gui", "a.jpg", "3", "1"])), Cmd::Gui(args(&["a.jpg", "3", "1"])));
        assert_eq!(command(&args(&["detect", "m.rknn", "./-a.jpg", "b.jpg"])), Cmd::Detect { model: "m.rknn".into(), photos: args(&["./-a.jpg", "b.jpg"]) });
        assert_eq!(command(&args(&["detect", "m.rknn"])), Cmd::Usage, "사진이 없다");
        assert_eq!(command(&args(&["detect"])), Cmd::Usage);
        assert_eq!(command(&args(&["camera", "photos", "5", "1280", "720", "out.jpg"])), Cmd::Camera(args(&["photos", "5", "1280", "720", "out.jpg"])));
        assert_eq!(command(&args(&["camera"])), Cmd::Usage, "소스가 없다");
        assert_eq!(command(&args(&["app"])), Cmd::App(AppArgs::Real("settings.json".into())));
        assert_eq!(command(&args(&["app", "--help"])), Cmd::App(AppArgs::Usage));
        assert_eq!(command(&args(&["app", "--fake", "scene"])), Cmd::App(AppArgs::Fake("scene".into())));
        assert_eq!(command(&args(&["app", "--", "-x.json"])), Cmd::App(AppArgs::Real("-x.json".into())));
        assert!(USAGE.contains("gui") && USAGE.contains("detect") && USAGE.contains("camera") && USAGE.contains("app"));
    }
}
