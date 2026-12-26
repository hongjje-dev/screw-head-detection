//! 설정 파일을 실제 임시 폴더에서 읽고 쓰는 시험.
//! 파일이 없으면 기본값으로 만드는지, 깨진 JSON 을 옆으로 옮기는지,
//! UTF-8 이 아니면 오류를 내는지, 모델 목록의 순서가 맞는지 본다.

use screw_rs::settings::{Settings, SettingsFile};
use std::fs;
use std::path::{Path, PathBuf};

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(format!("tmp_settings_{name}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn here() -> &'static Path {
    Path::new("/opt/screw-rs")
}

#[test]
fn missing_file_is_created_with_defaults() {
    let t = Tmp::new("missing");
    let p = t.0.join("settings.json");
    let f = SettingsFile::open(&p, here()).unwrap();
    assert_eq!(f.warning, "");
    assert_eq!(fs::read_to_string(&p).unwrap(), Settings::defaults(here()).to_text());
    assert!(!t.0.join("settings.json.tmp").exists(), "임시 파일이 남지 않는다");
}

#[test]
fn valid_file_is_read_and_not_rewritten() {
    let t = Tmp::new("valid");
    let p = t.0.join("settings.json");
    let text = "{\"conf\": \"0.3\", \"rust_only\": [1, NaN], \"port\": \"x\"}";
    fs::write(&p, text).unwrap();
    let f = SettingsFile::open(&p, here()).unwrap();
    assert_eq!(f.data.conf, 0.3);
    assert_eq!(f.warning, "설정 'port' 값이 잘못돼 기본값을 씁니다. ");
    assert_eq!(fs::read_to_string(&p).unwrap(), text, "읽기만 하고 쓰지 않는다 (파이썬과 같이)");
    f.save().unwrap();
    let saved = fs::read_to_string(&p).unwrap();
    assert!(saved.contains("\n \"conf\": 0.3,\n") && saved.ends_with(" \"rust_only\": [\n  1,\n  NaN\n ]\n}\n"), "{saved}");
    let again = SettingsFile::open(&p, here()).unwrap();
    assert_eq!(again.data.to_text(), f.data.to_text(), "쓴 것을 다시 읽으면 같은 값 (모르는 칸 포함. NaN 이 있어 글로 비교)");
}

#[test]
fn bad_json_is_moved_aside_and_defaults_written() {
    let t = Tmp::new("bad");
    let p = t.0.join("settings.json");
    fs::write(&p, "{\n \"conf\": 0.2,\n}").unwrap();
    let f = SettingsFile::open_with(&p, here(), || "20241006_101500".into()).unwrap();
    assert_eq!(f.warning, "설정 파일 형식 오류(3번째 줄). 기본값으로 시작하고 원래 파일은 settings.json.bad-20241006_101500로 옮겼습니다. ");
    assert_eq!(fs::read_to_string(t.0.join("settings.json.bad-20241006_101500")).unwrap(), "{\n \"conf\": 0.2,\n}", "원래 글은 그대로 옮긴다");
    assert_eq!(fs::read_to_string(&p).unwrap(), Settings::defaults(here()).to_text());
}

#[test]
fn crlf_file_counts_lines_like_python_text_mode() {
    let t = Tmp::new("crlf");
    let p = t.0.join("settings.json");
    fs::write(&p, "{\r\"conf\": 0.2,\r}").unwrap();
    let f = SettingsFile::open_with(&p, here(), || "x".into()).unwrap();
    assert!(f.warning.starts_with("설정 파일 형식 오류(3번째 줄)"), "{}", f.warning);
}

#[test]
fn not_utf8_or_not_object_is_an_error_and_file_kept() {
    let t = Tmp::new("fatal");
    let p = t.0.join("settings.json");
    fs::write(&p, b"{\"pen\": \"\xff\"}").unwrap();
    assert!(SettingsFile::open(&p, here()).is_err());
    assert_eq!(fs::read(&p).unwrap(), b"{\"pen\": \"\xff\"}");
    fs::write(&p, "[1]").unwrap();
    assert!(SettingsFile::open(&p, here()).is_err());
    assert_eq!(fs::read_to_string(&p).unwrap(), "[1]");
    assert_eq!(fs::read_dir(&t.0).unwrap().count(), 1, "옮기거나 만든 파일이 없다");
}

#[test]
fn models_tier_and_ci_from_real_files() {
    let t = Tmp::new("models");
    let md = t.0.join("models");
    fs::create_dir_all(md.join("dir.rknn")).unwrap();
    for (n, body) in [("b.rknn", ""), ("a.rknn", ""), ("z.rknn", ""), ("z.json", "{\"tier\": \"기본\"}"), ("a.json", "{\"tier\": \"비교\"}"), ("m.onnx", ""), ("x.txt", "")] {
        fs::write(md.join(n), body).unwrap();
    }
    let p = t.0.join("settings.json");
    fs::write(&p, format!("{{\"models_dir\": \"{}\"}}", md.display())).unwrap();
    let f = SettingsFile::open(&p, here()).unwrap();
    assert_eq!(f.models(), vec!["z.rknn", "b.rknn", "dir.rknn", "a.rknn", "m.onnx"]);
    assert_eq!(f.tier("z.rknn"), "기본");
    assert_eq!(f.tier("m.onnx"), "CPU");
    assert_eq!(f.tier("none.rknn"), "");
    assert_eq!(f.model_path(None), Some(md.join("z.rknn")));
    assert_eq!(f.ci_file(), None);
    assert_eq!(f.ci_url(), "");
    fs::write(t.0.join("ci.webp"), b"x").unwrap();
    fs::write(t.0.join("ci.svg"), b"<svg/>").unwrap();
    assert_eq!(f.ci_file(), Some(t.0.join("ci.svg")), "svg 가 webp 보다 앞");
    assert!(f.ci_url().starts_with("/ci?v=1"), "{}", f.ci_url());
}
