//! cpp 폴더의 C++ 파일을 모아 bridge 라이브러리로 묶고 OpenCV 를 연결한다.
//! /opt/pylon 의 pylon-config 가 있으면 SB_HAVE_PYLON 을 켜고 pylon 도 연결한다.
//! 없으면 경고만 내고 Basler 카메라 기능 없이 빌드한다.

const PYLON_CONFIG: &str = "/opt/pylon/bin/pylon-config";

fn main() {
    println!("cargo:rerun-if-changed=cpp");
    if std::path::Path::new(PYLON_CONFIG).exists() {
        println!("cargo:rerun-if-changed={PYLON_CONFIG}");
    }
    let out = std::process::Command::new("pkg-config").args(["--cflags", "opencv4"]).output().expect("pkg-config");
    let cflags = String::from_utf8_lossy(&out.stdout).to_string();
    let mut files: Vec<_> = std::fs::read_dir("cpp").expect("cpp 폴더").filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "cpp")).collect();
    files.sort();
    let mut b = cc::Build::new();
    b.cpp(true).files(&files).flag("-std=c++14").flag("-O2");
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
    }
    for f in cflags.split_whitespace() {
        if let Some(inc) = f.strip_prefix("-I") {
            b.include(inc);
        }
    }
    let pylon = pylon_flags();
    if let Some((incs, _, _)) = &pylon {
        b.define("SB_HAVE_PYLON", None);
        for inc in incs {
            b.include(inc);
        }
    }
    b.compile("bridge");
    for lib in ["opencv_dnn", "opencv_calib3d", "opencv_features2d", "opencv_flann", "opencv_videoio", "opencv_imgcodecs", "opencv_imgproc", "opencv_core"] {
        println!("cargo:rustc-link-lib={lib}");
    }
    if let Some((_, dirs, libs)) = pylon {
        for d in &dirs {
            println!("cargo:rustc-link-search=native={d}");
            println!("cargo:rustc-link-arg=-Wl,-rpath,{d}");
        }
        for lib in libs {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}

fn pylon_flags() -> Option<(Vec<String>, Vec<String>, Vec<String>)> {
    if !std::path::Path::new(PYLON_CONFIG).exists() {
        println!("cargo:warning=pylon 이 없어 Basler(pylon) 카메라는 열 수 없게 빌드합니다 ({PYLON_CONFIG} 없음)");
        return None;
    }
    let out = std::process::Command::new(PYLON_CONFIG).args(["--cflags", "--libs"]).output().ok()?;
    if !out.status.success() {
        println!("cargo:warning={PYLON_CONFIG} 가 실패해 Basler(pylon) 카메라는 열 수 없게 빌드합니다");
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let (mut incs, mut dirs, mut libs) = (vec![], vec![], vec![]);
    for f in text.split_whitespace() {
        if let Some(v) = f.strip_prefix("-I") {
            incs.push(v.to_string());
        } else if let Some(v) = f.strip_prefix("-L") {
            dirs.push(v.to_string());
        } else if let Some(v) = f.strip_prefix("-l") {
            libs.push(v.to_string());
        }
    }
    (!libs.is_empty()).then_some((incs, dirs, libs))
}
