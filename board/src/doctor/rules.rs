//! 측정값을 신호 색으로 바꾸는 규칙. 파일이나 카메라를 직접 읽지 않는다.
//! 입력: 측정값. 출력: 판정(신호 색과 이유 열쇠).
//! 보는 것: 카메라의 USB 속도와 포트와 사진 크기, 모델, 등록된 부품, 저장 폴더와 남은 용량,
//! 보드 절전 설정, 시계, 카메라 높이(등록 사진과의 크기 비), 밝기, 시험 검사.
//! 점검을 끝낼 수 있는지와 이유 열쇠에 맞는 화면 글자도 정한다.

use super::{
    worst, Item, Light, Verdict, AUTOSUSPEND, BRIGHT_BAND, BRIGHT_HI, BRIGHT_LO, CAMERA_WAIT_S, EPS, FOCUS_CROP, FOCUS_CROP_MIN, FREE_MIN, FREE_WARN, GIB, GOVERNOR, HEIGHT_BAND,
    HEIGHT_EDGE, HEIGHT_FACE, HEIGHT_FALLBACK_E, USB_CONTROL, USB_SPEED, USB_VENDOR,
};
use crate::camera::{ABSENT_TEXT, REPLUG_TEXT, REVIVING_TEXT};

fn red(reason: &str, num: Option<f64>) -> Verdict {
    Verdict::of(Light::Red, reason, num)
}

fn yellow(reason: &str, num: Option<f64>) -> Verdict {
    Verdict::of(Light::Yellow, reason, num)
}

fn grey(reason: &str, num: Option<f64>) -> Verdict {
    Verdict::of(Light::Grey, reason, num)
}

pub fn sysfs_value(text: &str) -> String {
    text.trim().to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsbDev {
    pub path: String,
    pub speed: String,
    pub control: String,
}

pub fn usb_dev(path: &str, id_vendor: &str, speed: Option<&str>, control: Option<&str>) -> Option<UsbDev> {
    id_vendor.trim().eq_ignore_ascii_case(USB_VENDOR).then(|| UsbDev { path: path.to_string(), speed: sysfs_value(speed.unwrap_or("")), control: sysfs_value(control.unwrap_or("")) })
}

pub fn usb_sorted(mut v: Vec<UsbDev>) -> Vec<UsbDev> {
    v.sort_by(|a, b| a.path.cmp(&b.path));
    v
}

pub fn board_of(autosuspend: Option<&str>, cam_control: Option<&str>, governors: &[String]) -> BoardIn {
    BoardIn { autosuspend: autosuspend.map(sysfs_value), cam_control: cam_control.map(sysfs_value), governors: governors.iter().map(|g| sysfs_value(g)).collect() }
}

pub fn newest_day<S: AsRef<str>>(names: &[S]) -> Option<String> {
    names.iter().map(|s| s.as_ref()).filter(|s| crate::store::calc::date_ok(s)).max().map(str::to_string)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CamState {
    Normal,
    Reviving,
    Replug,
    Absent,
}

pub fn cam_state(status: &str) -> CamState {
    if status.contains(REVIVING_TEXT) {
        CamState::Reviving
    } else if status.contains(REPLUG_TEXT) {
        CamState::Replug
    } else if status.contains(ABSENT_TEXT) {
        CamState::Absent
    } else {
        CamState::Normal
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CameraIn {
    pub ok: bool,
    pub fresh: bool,
    pub state: CamState,
    pub down_s: f64,
    pub basler: bool,
    pub usb: Vec<UsbDev>,
    pub ref_usb: Option<String>,
    pub frame: Option<(u32, u32)>,
    pub face_sizes: Vec<(u32, u32)>,
}

pub fn camera(i: &CameraIn) -> Verdict {
    if !(i.ok && i.fresh) {
        return match i.state {
            CamState::Replug => red("replug", None),
            CamState::Absent => red("absent", None),
            CamState::Reviving if i.down_s < CAMERA_WAIT_S => grey("waiting", Some(i.down_s)),
            _ if i.basler && i.usb.is_empty() => red("absent", None),
            _ if i.down_s < CAMERA_WAIT_S => grey("waiting", Some(i.down_s)),
            _ => red("no_frames", None),
        };
    }
    let Some(dev) = i.usb.first().filter(|_| i.basler) else {
        return red("absent", None);
    };
    if dev.speed.trim() != USB_SPEED {
        return red("usb2", None);
    }
    if i.ref_usb.as_ref().is_some_and(|p| *p != dev.path) {
        return red("other_port", None);
    }
    match i.frame {
        None => red("no_frames", None),
        Some(f) if i.face_sizes.iter().any(|s| *s != f) => red("size", None),
        Some(_) => Verdict::green(None),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelIn {
    pub error: String,
    pub npu: bool,
    pub model: String,
    pub face_models: Vec<String>,
    pub ref_model: Option<String>,
}

pub fn model(i: &ModelIn) -> Verdict {
    if !i.error.is_empty() {
        red("model_error", None)
    } else if !i.npu {
        red("no_npu", None)
    } else if i.face_models.iter().any(|m| !m.is_empty() && *m != i.model) {
        yellow("model_differs", None)
    } else if i.ref_model.as_ref().is_some_and(|m| *m != i.model) {
        yellow("model_ref", None)
    } else {
        Verdict::green(None)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceIn {
    pub face: u32,
    pub spots: usize,
    pub photo: bool,
    pub size: Option<(u32, u32)>,
    pub turned_missing: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProductIn {
    pub code: String,
    pub faces_n: u32,
    pub faces: Vec<FaceIn>,
    pub auto_face: bool,
    pub matcher_new: bool,
}

pub fn product(i: &ProductIn) -> Verdict {
    if i.code.is_empty() || i.faces_n == 0 {
        return red("no_product", None);
    }
    let whole = |k: u32| i.faces.iter().any(|f| f.face == k && f.spots > 0 && f.photo && f.size.is_some());
    if let Some(k) = (1..=i.faces_n).find(|k| !whole(*k)) {
        return red("face_missing", Some(k as f64));
    }
    if !i.auto_face || !i.matcher_new {
        return red("auto_off", None);
    }
    match i.faces.iter().find(|f| f.turned_missing > 0) {
        Some(f) => red("turned_missing", Some(f.face as f64)),
        None => Verdict::green(None),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirKind {
    Dir,
    Missing,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StorageIn {
    pub kind: DirKind,
    pub writable: Option<bool>,
    pub free: Option<u64>,
}

fn gib(free: Option<u64>) -> Option<f64> {
    free.map(|b| b as f64 / GIB as f64)
}

pub fn storage(i: &StorageIn) -> Verdict {
    let num = gib(i.free);
    match (i.kind, i.writable, i.free) {
        (DirKind::Missing, _, _) => red("no_folder", num),
        (DirKind::Other, _, _) => red("not_folder", num),
        (_, Some(false), _) => red("not_writable", num),
        (_, None, _) => grey("waiting", num),
        (_, _, None) => red("free_unknown", None),
        (_, _, Some(b)) if b < FREE_MIN => red("disk_low", num),
        (_, _, Some(b)) if b < FREE_WARN => yellow("disk_warn", num),
        _ => Verdict::green(num),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoardIn {
    pub autosuspend: Option<String>,
    pub cam_control: Option<String>,
    pub governors: Vec<String>,
}

pub fn board(i: &BoardIn) -> Verdict {
    let is = |v: &Option<String>, want: &str| v.as_deref().map(str::trim) == Some(want);
    if !is(&i.autosuspend, AUTOSUSPEND) {
        yellow("autosuspend", None)
    } else if !is(&i.cam_control, USB_CONTROL) {
        yellow("usb_power", None)
    } else if i.governors.is_empty() || i.governors.iter().any(|g| g.trim() != GOVERNOR) {
        yellow("governor", None)
    } else {
        Verdict::green(None)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClockIn {
    pub today: String,
    pub newest_day: Option<String>,
}

pub fn clock(i: &ClockIn) -> Verdict {
    match &i.newest_day {
        Some(d) if i.today.as_str() < d.as_str() => yellow("clock", None),
        _ => Verdict::green(None),
    }
}

pub fn auto_light(items: &[(Item, Verdict)]) -> Light {
    let l: Vec<Light> = items.iter().map(|(_, v)| v.light).collect();
    worst(&l)
}

pub fn item_shown(item: Item, light: Light) -> bool {
    !item.quiet() || light != Light::Green
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeightIn {
    pub face: Option<u32>,
    pub sure: bool,
    pub found: usize,
    pub expected: usize,
    pub e: Option<f64>,
    pub ref_e: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    None,
    Lower,
    Raise,
}

impl Move {
    pub fn key(self) -> &'static str {
        match self {
            Move::None => "none",
            Move::Lower => "lower",
            Move::Raise => "raise",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeightOut {
    pub v: Verdict,
    pub mv: Move,
    pub target: f64,
}

pub fn height(i: &HeightIn) -> HeightOut {
    let target = i.ref_e.unwrap_or(HEIGHT_FALLBACK_E);
    let out = |v: Verdict, mv: Move| HeightOut { v, mv, target };
    let e = match (i.face, i.sure, i.e) {
        (None, _, _) | (_, false, _) => return out(grey("unknown", i.e), Move::None),
        (Some(f), _, _) if f != HEIGHT_FACE => return out(grey("other_face", i.e), Move::None),
        (_, _, Some(e)) if i.expected > 0 && i.found >= i.expected => e,
        _ => return out(grey("not_all", Some(i.found as f64)), Move::None),
    };
    let d = e - target;
    if d.abs() <= HEIGHT_BAND + EPS {
        return out(Verdict::green(Some(e)), Move::None);
    }
    if d.abs() <= HEIGHT_BAND + HEIGHT_EDGE + EPS {
        out(yellow("replace", Some(e)), Move::None)
    } else if d < 0.0 {
        out(red("low", Some(e)), Move::Lower)
    } else {
        out(red("high", Some(e)), Move::Raise)
    }
}

pub fn keep_height(prev: Option<&Verdict>, new: &Verdict) -> Verdict {
    match prev {
        Some(p) if p.light != Light::Grey && new.light == Light::Grey => p.clone(),
        _ => new.clone(),
    }
}

pub fn keep_bright(prev: Option<&(Verdict, bool)>, new: &Verdict, on_face: bool) -> (Verdict, bool) {
    match prev {
        Some(p) if p.1 && !on_face => p.clone(),
        _ => (new.clone(), on_face),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BrightIn {
    pub brightness: Option<f64>,
    pub ref_b: Option<f64>,
}

pub fn bright(i: &BrightIn) -> Verdict {
    let Some(b) = i.brightness else {
        return grey("waiting", None);
    };
    let (lo, hi) = match i.ref_b {
        Some(r) => (r - BRIGHT_BAND, r + BRIGHT_BAND),
        None => (BRIGHT_LO, BRIGHT_HI),
    };
    if b < lo - EPS {
        yellow("dark", Some(b))
    } else if b > hi + EPS {
        yellow("bright", Some(b))
    } else {
        Verdict::green(Some(b))
    }
}

pub fn tick(ticked: bool) -> Light {
    if ticked { Light::Green } else { Light::Grey }
}

pub fn focus_half(r: f64) -> f64 {
    (FOCUS_CROP * r).max(FOCUS_CROP_MIN)
}

#[derive(Clone, Debug, PartialEq)]
pub struct TestIn {
    pub asked: u32,
    pub face: Option<u32>,
    pub sure: bool,
    pub picked: bool,
    pub found: usize,
    pub expected: usize,
    pub read: usize,
    pub low_found: usize,
    pub id: String,
    pub line: bool,
    pub photo: bool,
    pub decoded: bool,
    pub free: Option<u64>,
    pub brightness: Option<f64>,
    pub ref_b: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TestOut {
    pub v: Verdict,
    pub notes: Vec<String>,
}

pub fn test_face(i: &TestIn) -> TestOut {
    let v = if !i.sure && !i.picked {
        red("unknown", None)
    } else if i.face != Some(i.asked) {
        red("other_face", i.face.map(|f| f as f64))
    } else if i.expected == 0 || i.found < i.expected {
        red("not_all", Some(i.found as f64))
    } else if i.id.is_empty() || !i.line || !i.photo || !i.decoded {
        red("not_saved", None)
    } else if !i.free.is_some_and(|b| b >= FREE_MIN) {
        red("disk_low", gib(i.free))
    } else {
        Verdict::green(Some(i.read as f64))
    };
    let mut notes = vec![];
    if i.picked {
        notes.push("picked".to_string());
    }
    if i.low_found > 0 {
        notes.push("low_conf".to_string());
    }
    if bright(&BrightIn { brightness: i.brightness, ref_b: i.ref_b }).light == Light::Yellow {
        notes.push("bright".to_string());
    }
    TestOut { v, notes }
}

pub fn test_light(faces: &[Light]) -> Light {
    if faces.is_empty() {
        Light::Grey
    } else if faces.iter().all(|l| *l == Light::Green) {
        Light::Green
    } else if faces.contains(&Light::Red) {
        Light::Red
    } else {
        Light::Grey
    }
}

pub fn next_face(faces: &[Light]) -> Option<u32> {
    faces.iter().position(|l| *l != Light::Green).map(|i| i as u32 + 1)
}

pub fn can_finish(camera: Light, storage: Light, test: Light) -> bool {
    camera == Light::Green && matches!(storage, Light::Green | Light::Yellow) && test == Light::Green
}

pub const REASONS: [&str; 35] = [
    "waiting",
    "replug",
    "absent",
    "no_frames",
    "usb2",
    "other_port",
    "size",
    "model_error",
    "no_npu",
    "model_differs",
    "model_ref",
    "no_product",
    "face_missing",
    "auto_off",
    "turned_missing",
    "no_folder",
    "not_folder",
    "not_writable",
    "free_unknown",
    "disk_low",
    "disk_warn",
    "autosuspend",
    "usb_power",
    "governor",
    "clock",
    "unknown",
    "other_face",
    "face3",
    "not_all",
    "replace",
    "low",
    "high",
    "dark",
    "bright",
    "not_saved",
];

pub fn text(reason: &str, num: Option<f64>, total: Option<f64>) -> String {
    let n = |v: f64| format!("{}", v.round() as i64);
    let s = match reason {
        "waiting" => "카메라 기다림",
        "replug" => "카메라 선 다시 꽂기",
        "absent" => "카메라 선 확인",
        "no_frames" => "카메라 화면 없음",
        "usb2" => "USB3 포트 · 선 확인",
        "other_port" => "다른 USB 포트",
        "size" => "화면 크기 다름",
        "model_error" => "모델 오류",
        "no_npu" => "모델 준비 안 됨",
        "model_differs" => "등록 때와 다른 모델",
        "model_ref" => "기준과 다른 모델",
        "no_product" => "부품 없음",
        "face_missing" => return format!("{}면 등록 없음", num.map(n).unwrap_or_default()),
        "auto_off" => "면 자동 인식 꺼짐",
        "turned_missing" => return format!("{}면 돌린 사진 없음", num.map(n).unwrap_or_default()),
        "no_folder" => "저장 폴더 없음",
        "not_folder" => "저장 폴더 아님",
        "not_writable" => "저장 폴더 쓰기 안 됨",
        "free_unknown" => "남은 용량 모름",
        "disk_low" | "disk_warn" => match num {
            Some(g) => return format!("남은 용량 {g:.1} GB"),
            None => "남은 용량 모름",
        },
        "autosuspend" => "USB 절전 켜짐",
        "usb_power" => "카메라 USB 절전 켜짐",
        "governor" => "CPU 절전 켜짐",
        "clock" => "시계 확인",
        "unknown" => "알아보지 못함",
        "other_face" => "다른 면",
        "face3" => return format!("{HEIGHT_FACE}면 놓기"),
        "not_all" => {
            return match (num, total) {
                (Some(f), Some(t)) => format!("{}곳 중 {}곳 찾음", n(t), n(f)),
                (Some(f), None) => format!("{}곳 찾음", n(f)),
                _ => String::new(),
            }
        }
        "replace" => "부품 다시 놓기",
        "low" => "카메라 내리기",
        "high" => "카메라 올리기",
        "dark" => "어두움",
        "bright" => "밝음",
        "not_saved" => "저장 안 됨",
        _ => "",
    };
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::super::{STEPS, ITEMS};
    use super::*;
    use Light::*;

    fn lr(v: &Verdict) -> (Light, &str) {
        (v.light, v.reason.as_str())
    }

    #[test]
    fn doctor_sysfs_texts_are_trimmed_and_only_basler_counts() {
        assert_eq!(sysfs_value("performance\n"), "performance");
        assert_eq!(sysfs_value(" -1 \n"), "-1");
        let d = usb_dev("3-1.4", "2676\n", Some("5000\n"), Some("on\n")).expect("Basler");
        assert_eq!(d, UsbDev { path: "3-1.4".into(), speed: "5000".into(), control: "on".into() });
        assert_eq!(usb_dev("1-1", "2676", Some("480\n"), None), Some(UsbDev { path: "1-1".into(), speed: "480".into(), control: String::new() }));
        for id in ["1d6b\n", "8086", "", "26760", "267"] {
            assert_eq!(usb_dev("3-1", id, Some("5000"), Some("on")), None, "{id:?}");
        }
        let v = usb_sorted(vec![usb_dev("3-1.4.1", "2676", Some("5000"), None).unwrap(), usb_dev("2-1", "2676", Some("480"), None).unwrap(), usb_dev("3-1.4", "2676", Some("5000"), None).unwrap()]);
        let paths: Vec<&str> = v.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(paths, ["2-1", "3-1.4", "3-1.4.1"]);
    }

    #[test]
    fn doctor_board_texts_become_board_in() {
        let b = board_of(Some("-1\n"), Some("on\n"), &["performance\n".to_string()]);
        assert_eq!(b, BoardIn { autosuspend: Some("-1".into()), cam_control: Some("on".into()), governors: vec!["performance".into()] });
        assert_eq!(board(&b), Verdict::green(None));
        let b = board_of(None, None, &[]);
        assert_eq!(b, BoardIn { autosuspend: None, cam_control: None, governors: vec![] });
        assert_eq!(lr(&board(&b)), (Yellow, "autosuspend"));
    }

    #[test]
    fn doctor_newest_day_takes_only_date_names() {
        assert_eq!(newest_day(&["2024-10-09", "2024-10-23", "2024-09-30", "ci.png", ".screw-write-test-1", "2024-10-24x", "9999"]), Some("2024-10-23".to_string()));
        assert_eq!(newest_day(&["settings.json".to_string()]), None);
        assert_eq!(newest_day::<&str>(&[]), None);
    }

    fn cam_good() -> CameraIn {
        CameraIn {
            ok: true,
            fresh: true,
            state: CamState::Normal,
            down_s: 0.0,
            basler: true,
            usb: vec![UsbDev { path: "3-1.4".into(), speed: "5000".into(), control: "on".into() }],
            ref_usb: None,
            frame: Some((1024, 768)),
            face_sizes: vec![(1024, 768); 5],
        }
    }

    #[test]
    fn doctor_cam_state_reads_the_three_revive_texts() {
        assert_eq!(cam_state(""), CamState::Normal);
        assert_eq!(cam_state("카메라 5 을 열 수 없습니다"), CamState::Normal);
        assert_eq!(cam_state(REVIVING_TEXT), CamState::Reviving);
        assert_eq!(cam_state(REPLUG_TEXT), CamState::Replug);
        assert_eq!(cam_state(ABSENT_TEXT), CamState::Absent);
        assert_eq!(cam_state(&format!("카메라가 멈췄습니다. {REVIVING_TEXT}")), CamState::Reviving);
    }

    #[test]
    fn doctor_camera_green_needs_usb3_same_port_and_face_size() {
        assert_eq!(camera(&cam_good()), Verdict::green(None));
        assert_eq!(camera(&CameraIn { ref_usb: Some("3-1.4".into()), ..cam_good() }), Verdict::green(None));
        assert_eq!(lr(&camera(&CameraIn { ref_usb: Some("3-1.3".into()), ..cam_good() })), (Red, "other_port"));
        assert_eq!(lr(&camera(&CameraIn { ref_usb: Some("3-1.4.1".into()), ..cam_good() })), (Red, "other_port"));
        let usb2 = vec![UsbDev { path: "3-1.4".into(), speed: "480".into(), control: "on".into() }];
        assert_eq!(lr(&camera(&CameraIn { usb: usb2.clone(), ..cam_good() })), (Red, "usb2"));
        assert_eq!(lr(&camera(&CameraIn { usb: usb2, ref_usb: Some("1-1".into()), ..cam_good() })), (Red, "usb2"));
        assert_eq!(lr(&camera(&CameraIn { basler: false, ..cam_good() })), (Red, "absent"));
        assert_eq!(lr(&camera(&CameraIn { usb: vec![], ..cam_good() })), (Red, "absent"));
        assert_eq!(lr(&camera(&CameraIn { frame: Some((2048, 1536)), ..cam_good() })), (Red, "size"));
        let mut sizes = vec![(1024, 768); 5];
        sizes[3] = (768, 1024);
        assert_eq!(lr(&camera(&CameraIn { face_sizes: sizes, ..cam_good() })), (Red, "size"));
        assert_eq!(camera(&CameraIn { face_sizes: vec![], ..cam_good() }), Verdict::green(None));
        assert_eq!(lr(&camera(&CameraIn { frame: None, ..cam_good() })), (Red, "no_frames"));
    }

    #[test]
    fn doctor_camera_waits_grey_up_to_the_revive_time() {
        let down = |ok: bool, fresh: bool, state: CamState, down_s: f64| CameraIn { ok, fresh, state, down_s, ..cam_good() };
        for (s, want) in [(0.0, (Grey, "waiting")), (49.9, (Grey, "waiting")), (50.0, (Red, "no_frames")), (600.0, (Red, "no_frames"))] {
            let v = camera(&down(false, false, CamState::Reviving, s));
            assert_eq!(lr(&v), want, "{s}");
            assert_eq!(v.num, (want.0 == Grey).then_some(s));
            assert_eq!(lr(&camera(&down(false, false, CamState::Normal, s))), want, "{s}");
        }
        assert_eq!(lr(&camera(&down(true, false, CamState::Normal, 3.0))), (Grey, "waiting"));
        assert_eq!(lr(&camera(&down(false, true, CamState::Normal, 3.0))), (Grey, "waiting"));
        assert_eq!(lr(&camera(&down(false, false, CamState::Replug, 0.0))), (Red, "replug"));
        assert_eq!(lr(&camera(&down(false, false, CamState::Absent, 0.0))), (Red, "absent"));
        for (s, want) in [(0.0, (Grey, "waiting")), (12.0, (Grey, "waiting")), (49.9, (Grey, "waiting")), (50.0, (Red, "absent"))] {
            let v = camera(&CameraIn { usb: vec![], ..down(false, false, CamState::Reviving, s) });
            assert_eq!(lr(&v), want, "다시 켜는 중, USB 에 없음, {s}");
            assert_eq!(v.num, (want.0 == Grey).then_some(s));
        }
        assert_eq!(lr(&camera(&CameraIn { usb: vec![], ..down(false, false, CamState::Normal, 0.0) })), (Red, "absent"));
        assert_eq!(lr(&camera(&CameraIn { usb: vec![], basler: false, ..down(false, false, CamState::Normal, 1.0) })), (Grey, "waiting"));
        assert_eq!(camera(&down(true, true, CamState::Replug, 0.0)), Verdict::green(None));
    }

    fn model_good() -> ModelIn {
        ModelIn { error: String::new(), npu: true, model: "screw".into(), face_models: vec!["screw".into(); 5], ref_model: None }
    }

    #[test]
    fn doctor_model_rule_lines_in_order() {
        assert_eq!(model(&model_good()), Verdict::green(None));
        assert_eq!(model(&ModelIn { ref_model: Some("screw".into()), ..model_good() }), Verdict::green(None));
        assert_eq!(lr(&model(&ModelIn { error: "모델 파일이 없습니다".into(), npu: false, ..model_good() })), (Red, "model_error"));
        assert_eq!(lr(&model(&ModelIn { npu: false, ..model_good() })), (Red, "no_npu"));
        let mut other = vec!["screw".to_string(); 5];
        other[4] = "rot-variant".into();
        assert_eq!(lr(&model(&ModelIn { face_models: other.clone(), ..model_good() })), (Yellow, "model_differs"));
        assert_eq!(model(&ModelIn { face_models: vec![String::new(); 5], ..model_good() }), Verdict::green(None));
        assert_eq!(model(&ModelIn { face_models: vec![], ..model_good() }), Verdict::green(None));
        assert_eq!(lr(&model(&ModelIn { ref_model: Some("rot-variant".into()), ..model_good() })), (Yellow, "model_ref"));
        assert_eq!(lr(&model(&ModelIn { face_models: other, ref_model: Some("x".into()), ..model_good() })), (Yellow, "model_differs"));
    }

    fn product_good() -> ProductIn {
        let spots = [5, 3, 6, 4, 1];
        let faces = (1..=5).map(|k| FaceIn { face: k, spots: spots[k as usize - 1], photo: true, size: Some((1024, 768)), turned_missing: 0 }).collect();
        ProductIn { code: "PART-01".into(), faces_n: 5, faces, auto_face: true, matcher_new: true }
    }

    #[test]
    fn doctor_product_rule_lines_in_order() {
        assert_eq!(product(&product_good()), Verdict::green(None));
        assert_eq!(lr(&product(&ProductIn { code: String::new(), ..product_good() })), (Red, "no_product"));
        assert_eq!(lr(&product(&ProductIn { faces_n: 0, faces: vec![], ..product_good() })), (Red, "no_product"));
        let with = |k: usize, f: &dyn Fn(&mut FaceIn)| {
            let mut p = product_good();
            f(&mut p.faces[k - 1]);
            p
        };
        let v = product(&with(2, &|f| f.spots = 0));
        assert_eq!((lr(&v), v.num), ((Red, "face_missing"), Some(2.0)));
        let v = product(&with(4, &|f| f.photo = false));
        assert_eq!((lr(&v), v.num), ((Red, "face_missing"), Some(4.0)));
        let v = product(&with(5, &|f| f.size = None));
        assert_eq!((lr(&v), v.num), ((Red, "face_missing"), Some(5.0)));
        let mut p = product_good();
        p.faces.remove(2);
        let v = product(&p);
        assert_eq!((lr(&v), v.num), ((Red, "face_missing"), Some(3.0)));
        let mut p = product_good();
        p.faces[4].photo = false;
        p.faces[1].photo = false;
        assert_eq!(product(&p).num, Some(2.0));
        assert_eq!(lr(&product(&ProductIn { auto_face: false, ..product_good() })), (Red, "auto_off"));
        assert_eq!(lr(&product(&ProductIn { matcher_new: false, ..product_good() })), (Red, "auto_off"));
        let v = product(&with(5, &|f| f.turned_missing = 1));
        assert_eq!((lr(&v), v.num), ((Red, "turned_missing"), Some(5.0)));
        let mut p = with(3, &|f| f.turned_missing = 3);
        p.auto_face = false;
        assert_eq!(lr(&product(&p)), (Red, "auto_off"));
        p.faces[0].spots = 0;
        assert_eq!(lr(&product(&p)), (Red, "face_missing"));
    }

    #[test]
    fn doctor_storage_rule_lines_and_the_free_space_edges() {
        let s = |kind, writable, free| storage(&StorageIn { kind, writable, free });
        for (free, want) in [(0, (Red, "disk_low")), (GIB - 1, (Red, "disk_low")), (GIB, (Yellow, "disk_warn")), (2 * GIB - 1, (Yellow, "disk_warn")), (2 * GIB, (Green, "")), (20 * GIB, (Green, ""))] {
            let v = s(DirKind::Dir, Some(true), Some(free));
            assert_eq!(lr(&v), want, "{free}");
            assert_eq!(v.num, Some(free as f64 / GIB as f64), "수 = GiB");
        }
        assert_eq!(s(DirKind::Dir, Some(true), Some(3 * GIB / 2)).num, Some(1.5));
        assert_eq!(lr(&s(DirKind::Missing, Some(true), Some(9 * GIB))), (Red, "no_folder"));
        assert_eq!(lr(&s(DirKind::Missing, None, None)), (Red, "no_folder"));
        assert_eq!(lr(&s(DirKind::Other, Some(true), Some(9 * GIB))), (Red, "not_folder"));
        assert_eq!(lr(&s(DirKind::Dir, Some(false), Some(9 * GIB))), (Red, "not_writable"));
        assert_eq!(lr(&s(DirKind::Dir, None, Some(9 * GIB))), (Grey, "waiting"));
        assert_eq!(lr(&s(DirKind::Dir, None, Some(1))), (Grey, "waiting"));
        assert_eq!(lr(&s(DirKind::Dir, Some(true), None)), (Red, "free_unknown"));
        assert_eq!(s(DirKind::Dir, Some(false), Some(GIB)).num, Some(1.0));
        assert_eq!(s(DirKind::Dir, Some(true), None).num, None);
    }

    #[test]
    fn doctor_board_is_yellow_at_most() {
        let good = BoardIn { autosuspend: Some("-1".into()), cam_control: Some("on".into()), governors: vec!["performance".into()] };
        assert_eq!(board(&good), Verdict::green(None));
        assert_eq!(board(&BoardIn { autosuspend: Some("-1\n".into()), ..good.clone() }), Verdict::green(None));
        assert_eq!(lr(&board(&BoardIn { autosuspend: Some("2".into()), ..good.clone() })), (Yellow, "autosuspend"));
        assert_eq!(lr(&board(&BoardIn { autosuspend: None, ..good.clone() })), (Yellow, "autosuspend"));
        assert_eq!(lr(&board(&BoardIn { cam_control: Some("auto".into()), ..good.clone() })), (Yellow, "usb_power"));
        assert_eq!(lr(&board(&BoardIn { cam_control: None, ..good.clone() })), (Yellow, "usb_power"));
        assert_eq!(lr(&board(&BoardIn { governors: vec![], ..good.clone() })), (Yellow, "governor"));
        assert_eq!(lr(&board(&BoardIn { governors: vec!["performance".into(), "ondemand".into()], ..good.clone() })), (Yellow, "governor"));
        assert_eq!(board(&BoardIn { governors: vec!["performance".into(), "performance".into()], ..good.clone() }), Verdict::green(None));
        assert_eq!(lr(&board(&BoardIn { autosuspend: Some("2".into()), cam_control: Some("auto".into()), governors: vec![] })), (Yellow, "autosuspend"));
    }

    #[test]
    fn doctor_clock_is_yellow_when_today_is_before_the_newest_record_day() {
        let c = |today: &str, newest: Option<&str>| clock(&ClockIn { today: today.into(), newest_day: newest.map(str::to_string) });
        assert_eq!(c("2024-10-23", None), Verdict::green(None));
        assert_eq!(c("2024-10-23", Some("2024-10-23")), Verdict::green(None));
        assert_eq!(c("2024-10-23", Some("2024-10-22")), Verdict::green(None));
        assert_eq!(lr(&c("2024-10-23", Some("2024-10-24"))), (Yellow, "clock"));
        assert_eq!(lr(&c("1970-01-01", Some("2024-10-23"))), (Yellow, "clock"));
        assert_eq!(c("2025-01-01", Some("2024-12-31")), Verdict::green(None));
    }

    #[test]
    fn doctor_auto_row_is_the_worst_item_and_quiet_items_show_only_when_not_green() {
        let all = |l: Light| -> Vec<(Item, Verdict)> { ITEMS.iter().map(|i| (*i, Verdict::of(l, "", None))).collect() };
        assert_eq!(auto_light(&all(Green)), Green);
        assert_eq!(auto_light(&[]), Grey);
        let mut v = all(Green);
        v[4].1.light = Yellow;
        assert_eq!(auto_light(&v), Yellow);
        v[0].1.light = Grey;
        assert_eq!(auto_light(&v), Grey);
        v[3].1.light = Red;
        assert_eq!(auto_light(&v), Red);
        for i in ITEMS {
            assert_eq!(item_shown(i, Green), !i.quiet(), "{i:?}");
            for l in [Yellow, Red, Grey] {
                assert!(item_shown(i, l), "{i:?} {l:?}");
            }
        }
    }

    fn h(e: f64, ref_e: Option<f64>) -> HeightOut {
        height(&HeightIn { face: Some(3), sure: true, found: 6, expected: 6, e: Some(e), ref_e })
    }

    #[test]
    fn doctor_height_band_edges_on_both_sides() {
        for target in [None, Some(1.0), Some(0.94)] {
            let t = target.unwrap_or(HEIGHT_FALLBACK_E);
            for (d, light, reason) in [(0.0, Green, ""), (0.03, Green, ""), (0.05, Green, ""), (0.0501, Yellow, "replace"), (0.07, Yellow, "replace"), (0.0701, Red, ""), (0.2, Red, "")] {
                for sign in [-1.0, 1.0] {
                    let e = t + sign * d;
                    let o = h(e, target);
                    let reason = if light == Red { if sign < 0.0 { "low" } else { "high" } } else { reason };
                    assert_eq!(lr(&o.v), (light, reason), "target {t} d {d} sign {sign}");
                    assert_eq!(o.v.num, Some(e));
                    assert_eq!(o.target, t);
                    let mv = if light != Red { Move::None } else if sign < 0.0 { Move::Lower } else { Move::Raise };
                    assert_eq!(o.mv, mv, "target {t} d {d} sign {sign}");
                }
            }
        }
        for e in [0.95, 0.97, 1.02] {
            assert_eq!(h(e, None).v.light, Green, "{e}");
        }
    }

    #[test]
    fn doctor_height_is_grey_unless_face_three_is_sure_and_all_found() {
        let base = HeightIn { face: Some(3), sure: true, found: 6, expected: 6, e: Some(0.80), ref_e: None };
        let g = |i: HeightIn| {
            let o = height(&i);
            assert_eq!((o.v.light, o.mv, o.target), (Grey, Move::None, 0.98));
            (o.v.reason, o.v.num)
        };
        assert_eq!(g(HeightIn { face: None, e: None, ..base.clone() }), ("unknown".to_string(), None));
        assert_eq!(g(HeightIn { sure: false, e: None, ..base.clone() }), ("unknown".to_string(), None));
        assert_eq!(g(HeightIn { face: Some(5), sure: false, e: None, ..base.clone() }).0, "unknown");
        assert_eq!(g(HeightIn { face: Some(5), e: None, ..base.clone() }), ("other_face".to_string(), None));
        assert_eq!(g(HeightIn { found: 5, ..base.clone() }), ("not_all".to_string(), Some(5.0)));
        assert_eq!(g(HeightIn { found: 0, expected: 0, ..base.clone() }), ("not_all".to_string(), Some(0.0)));
        assert_eq!(g(HeightIn { e: None, ..base.clone() }), ("not_all".to_string(), Some(6.0)));
        assert_eq!(lr(&height(&base).v), (Red, "low"));
        assert_eq!(height(&HeightIn { found: 7, ..base }).v.light, Red, "더 찾아도 된다");
        assert_eq!((Move::None.key(), Move::Lower.key(), Move::Raise.key()), ("none", "lower", "raise"));
    }

    #[test]
    fn doctor_kept_height_is_the_last_one_with_a_light() {
        let green = Verdict::green(Some(0.981));
        let low = Verdict::of(Red, "low", Some(0.90));
        let unknown = Verdict::of(Grey, "unknown", None);
        let other = Verdict::of(Grey, "other_face", None);
        assert_eq!(keep_height(None, &unknown), unknown);
        assert_eq!(keep_height(None, &green), green);
        assert_eq!(keep_height(Some(&unknown), &other), other);
        assert_eq!(keep_height(Some(&unknown), &green), green);
        for grey in [&unknown, &other, &Verdict::of(Grey, "not_all", Some(5.0))] {
            assert_eq!(keep_height(Some(&green), grey), green);
            assert_eq!(keep_height(Some(&low), grey), low);
        }
        assert_eq!(keep_height(Some(&low), &green), green);
        assert_eq!(keep_height(Some(&green), &low), low);
    }

    #[test]
    fn doctor_kept_brightness_prefers_looks_sure_of_the_height_face() {
        let green = Verdict::green(Some(104.0));
        let dark = Verdict::of(Yellow, "dark", Some(52.0));
        let bright = Verdict::of(Yellow, "bright", Some(150.0));
        assert_eq!(keep_bright(None, &dark, false), (dark.clone(), false));
        assert_eq!(keep_bright(None, &green, true), (green.clone(), true));
        assert_eq!(keep_bright(Some(&(dark.clone(), false)), &bright, false), (bright.clone(), false));
        assert_eq!(keep_bright(Some(&(dark.clone(), false)), &green, true), (green.clone(), true));
        assert_eq!(keep_bright(Some(&(green.clone(), true)), &dark, false), (green.clone(), true));
        assert_eq!(keep_bright(Some(&(dark.clone(), true)), &green, true), (green.clone(), true));
        assert_eq!(keep_bright(Some(&(green, true)), &dark, true), (dark, true));
    }

    #[test]
    fn doctor_brightness_band_edges_with_and_without_a_reference() {
        let b = |brightness: f64, ref_b: Option<f64>| bright(&BrightIn { brightness: Some(brightness), ref_b });
        for (v, want) in [(100.0, (Green, "")), (125.0, (Green, "")), (75.0, (Green, "")), (125.01, (Yellow, "bright")), (74.99, (Yellow, "dark")), (200.0, (Yellow, "bright")), (0.0, (Yellow, "dark"))] {
            let o = b(v, Some(100.0));
            assert_eq!(lr(&o), want, "{v}");
            assert_eq!(o.num, Some(v));
        }
        assert_eq!(b(50.0, Some(50.0)).light, Green);
        assert_eq!(lr(&b(100.0, Some(140.0))), (Yellow, "dark"));
        for (v, want) in [(60.0, (Green, "")), (59.9, (Yellow, "dark")), (132.0, (Green, "")), (132.1, (Yellow, "bright")), (100.0, (Green, "")), (170.0, (Yellow, "bright"))] {
            assert_eq!(lr(&b(v, None)), want, "{v}");
        }
        assert_eq!(bright(&BrightIn { brightness: None, ref_b: Some(100.0) }), Verdict::of(Grey, "waiting", None));
        assert_eq!(bright(&BrightIn { brightness: None, ref_b: None }).light, Grey);
    }

    #[test]
    fn doctor_ticks_are_green_or_grey_and_the_focus_crop_has_a_floor() {
        assert_eq!((tick(true), tick(false)), (Green, Grey));
        assert_eq!(focus_half(30.0), 90.0);
        assert_eq!(focus_half(16.0), 48.0);
        assert_eq!(focus_half(10.0), 48.0);
        assert_eq!(focus_half(0.0), 48.0);
    }

    fn test_good() -> TestIn {
        TestIn {
            asked: 3,
            face: Some(3),
            sure: true,
            picked: false,
            found: 6,
            expected: 6,
            read: 1,
            low_found: 0,
            id: "20241023-140000_ab12".into(),
            line: true,
            photo: true,
            decoded: true,
            free: Some(2 * GIB),
            brightness: Some(100.0),
            ref_b: None,
        }
    }

    #[test]
    fn doctor_test_face_rule_lines_in_order() {
        let o = test_face(&test_good());
        assert_eq!(o, TestOut { v: Verdict::green(Some(1.0)), notes: vec![] });
        assert_eq!(test_face(&TestIn { read: 0, ..test_good() }).v, Verdict::green(Some(0.0)));
        assert_eq!(lr(&test_face(&TestIn { sure: false, ..test_good() }).v), (Red, "unknown"));
        assert_eq!(lr(&test_face(&TestIn { sure: false, face: None, ..test_good() }).v), (Red, "unknown"));
        let o = test_face(&TestIn { sure: false, picked: true, ..test_good() });
        assert_eq!((o.v.light, o.notes), (Green, vec!["picked".to_string()]));
        let o = test_face(&TestIn { face: Some(5), ..test_good() });
        assert_eq!((lr(&o.v), o.v.num), ((Red, "other_face"), Some(5.0)));
        let o = test_face(&TestIn { face: None, ..test_good() });
        assert_eq!((lr(&o.v), o.v.num), ((Red, "other_face"), None));
        assert_eq!(lr(&test_face(&TestIn { face: Some(5), picked: true, sure: false, ..test_good() }).v), (Red, "other_face"));
        let o = test_face(&TestIn { found: 5, ..test_good() });
        assert_eq!((lr(&o.v), o.v.num), ((Red, "not_all"), Some(5.0)));
        assert_eq!(lr(&test_face(&TestIn { found: 0, expected: 0, ..test_good() }).v), (Red, "not_all"));
        assert_eq!(test_face(&TestIn { found: 7, ..test_good() }).v.light, Green);
        assert_eq!(lr(&test_face(&TestIn { id: String::new(), ..test_good() }).v), (Red, "not_saved"));
        assert_eq!(lr(&test_face(&TestIn { line: false, ..test_good() }).v), (Red, "not_saved"));
        assert_eq!(lr(&test_face(&TestIn { photo: false, ..test_good() }).v), (Red, "not_saved"));
        assert_eq!(lr(&test_face(&TestIn { decoded: false, ..test_good() }).v), (Red, "not_saved"));
        let o = test_face(&TestIn { free: Some(GIB - 1), ..test_good() });
        assert_eq!(lr(&o.v), (Red, "disk_low"));
        assert!(o.v.num.is_some_and(|g| g < 1.0 && g > 0.999));
        assert_eq!(test_face(&TestIn { free: Some(GIB), ..test_good() }).v.light, Green);
        let o = test_face(&TestIn { free: None, ..test_good() });
        assert_eq!((lr(&o.v), o.v.num), ((Red, "disk_low"), None));
        let all_bad = TestIn { face: Some(5), found: 0, line: false, free: Some(0), ..test_good() };
        assert_eq!(lr(&test_face(&all_bad).v), (Red, "other_face"));
        assert_eq!(lr(&test_face(&TestIn { face: Some(3), ..all_bad.clone() }).v), (Red, "not_all"));
        assert_eq!(lr(&test_face(&TestIn { face: Some(3), found: 6, ..all_bad.clone() }).v), (Red, "not_saved"));
        assert_eq!(lr(&test_face(&TestIn { face: Some(3), found: 6, line: true, ..all_bad }).v), (Red, "disk_low"));
    }

    #[test]
    fn doctor_test_notes_never_change_the_light() {
        let o = test_face(&TestIn { picked: true, low_found: 1, brightness: Some(150.0), ..test_good() });
        assert_eq!(o.v, Verdict::green(Some(1.0)));
        assert_eq!(o.notes, ["picked", "low_conf", "bright"]);
        assert_eq!(test_face(&TestIn { brightness: Some(126.0), ref_b: Some(100.0), ..test_good() }).notes, ["bright"]);
        assert!(test_face(&TestIn { brightness: Some(125.0), ref_b: Some(100.0), ..test_good() }).notes.is_empty());
        assert_eq!(test_face(&TestIn { brightness: Some(59.0), ..test_good() }).notes, ["bright"]);
        assert!(test_face(&TestIn { brightness: None, ..test_good() }).notes.is_empty());
        let o = test_face(&TestIn { found: 5, low_found: 2, ..test_good() });
        assert_eq!((o.v.light, o.notes), (Red, vec!["low_conf".to_string()]));
    }

    #[test]
    fn doctor_test_row_light_and_the_next_face() {
        assert_eq!(test_light(&[]), Grey);
        assert_eq!(test_light(&[Green; 5]), Green);
        assert_eq!(test_light(&[Green, Grey, Grey, Grey, Grey]), Grey);
        assert_eq!(test_light(&[Green, Red, Grey, Grey, Grey]), Red);
        assert_eq!(test_light(&[Green, Green, Green, Green, Red]), Red);
        assert_eq!(test_light(&[Green, Yellow]), Grey);
        assert_eq!(next_face(&[Grey; 5]), Some(1));
        assert_eq!(next_face(&[Green, Green, Grey, Grey, Grey]), Some(3));
        assert_eq!(next_face(&[Green, Red, Green, Grey, Grey]), Some(2));
        assert_eq!(next_face(&[Green; 5]), None);
        assert_eq!(next_face(&[]), None);
    }

    #[test]
    fn doctor_can_finish_over_all_64_light_triples() {
        let all = [Green, Yellow, Red, Grey];
        let mut yes = vec![];
        for c in all {
            for s in all {
                for t in all {
                    if can_finish(c, s, t) {
                        yes.push((c, s, t));
                    }
                }
            }
        }
        assert_eq!(yes, [(Green, Green, Green), (Green, Yellow, Green)]);
    }

    #[test]
    fn doctor_texts_are_pinned_for_every_reason() {
        let want: [(&str, Option<f64>, Option<f64>, &str); 36] = [
            ("waiting", None, None, "카메라 기다림"),
            ("replug", None, None, "카메라 선 다시 꽂기"),
            ("absent", None, None, "카메라 선 확인"),
            ("no_frames", None, None, "카메라 화면 없음"),
            ("usb2", None, None, "USB3 포트 · 선 확인"),
            ("other_port", None, None, "다른 USB 포트"),
            ("size", None, None, "화면 크기 다름"),
            ("model_error", None, None, "모델 오류"),
            ("no_npu", None, None, "모델 준비 안 됨"),
            ("model_differs", None, None, "등록 때와 다른 모델"),
            ("model_ref", None, None, "기준과 다른 모델"),
            ("no_product", None, None, "부품 없음"),
            ("face_missing", Some(4.0), None, "4면 등록 없음"),
            ("auto_off", None, None, "면 자동 인식 꺼짐"),
            ("turned_missing", Some(3.0), None, "3면 돌린 사진 없음"),
            ("no_folder", None, None, "저장 폴더 없음"),
            ("not_folder", None, None, "저장 폴더 아님"),
            ("not_writable", None, None, "저장 폴더 쓰기 안 됨"),
            ("free_unknown", None, None, "남은 용량 모름"),
            ("disk_low", Some(0.44), None, "남은 용량 0.4 GB"),
            ("disk_warn", Some(1.5), None, "남은 용량 1.5 GB"),
            ("autosuspend", None, None, "USB 절전 켜짐"),
            ("usb_power", None, None, "카메라 USB 절전 켜짐"),
            ("governor", None, None, "CPU 절전 켜짐"),
            ("clock", None, None, "시계 확인"),
            ("unknown", None, None, "알아보지 못함"),
            ("other_face", Some(4.0), None, "다른 면"),
            ("face3", None, None, "3면 놓기"),
            ("not_all", Some(5.0), Some(6.0), "6곳 중 5곳 찾음"),
            ("not_all", Some(0.0), Some(7.0), "7곳 중 0곳 찾음"),
            ("replace", Some(1.04), None, "부품 다시 놓기"),
            ("low", Some(0.9), None, "카메라 내리기"),
            ("high", Some(1.1), None, "카메라 올리기"),
            ("dark", Some(40.0), None, "어두움"),
            ("bright", Some(160.0), None, "밝음"),
            ("not_saved", None, None, "저장 안 됨"),
        ];
        for (reason, num, total, t) in want {
            assert_eq!(text(reason, num, total), t, "{reason}");
        }
        for r in REASONS {
            assert!(want.iter().any(|w| w.0 == r), "{r}");
            assert!(!text(r, Some(1.0), Some(2.0)).is_empty(), "{r}");
        }
        assert_eq!(want.iter().filter(|w| !REASONS.contains(&w.0)).count(), 0);
        assert_eq!(text("", None, None), "");
        assert_eq!(text("something", Some(1.0), None), "");
        assert_eq!(text("disk_low", None, None), "남은 용량 모름");
        assert_eq!(text("not_all", Some(5.0), None), "5곳 찾음");
        assert_eq!(text("not_all", None, Some(6.0)), "");
        assert_eq!(text("face_missing", None, None), "면 등록 없음");
        assert_eq!(text("turned_missing", None, None), "면 돌린 사진 없음");
    }

    #[test]
    fn doctor_every_reason_a_rule_gives_has_a_text() {
        let mut seen: Vec<String> = vec![];
        let mut add = |v: &Verdict| {
            assert_eq!(v.reason.is_empty(), v.light == Green, "초록만 까닭이 없다: {v:?}");
            if !v.reason.is_empty() {
                assert!(REASONS.contains(&v.reason.as_str()), "{v:?}");
                assert!(!text(&v.reason, v.num, Some(6.0)).is_empty(), "{v:?}");
                seen.push(v.reason.clone());
            }
        };
        let states = [CamState::Normal, CamState::Reviving, CamState::Replug, CamState::Absent];
        for ok in [true, false] {
            for state in states {
                for down_s in [0.0, 60.0] {
                    for speed in ["5000", "480"] {
                        for usb_n in [0, 1] {
                            for frame in [(1024, 768), (640, 480)] {
                                for ref_usb in [None, Some("1-1".to_string())] {
                                    let usb = vec![UsbDev { path: "3-1.4".into(), speed: speed.into(), control: "on".into() }; usb_n];
                                    add(&camera(&CameraIn { ok, fresh: ok, state, down_s, basler: true, usb, ref_usb, frame: Some(frame), face_sizes: vec![(1024, 768)] }));
                                }
                            }
                        }
                    }
                }
            }
        }
        for (error, npu, face, rf) in [("", true, "m", None), ("x", true, "m", None), ("", false, "m", None), ("", true, "other", None), ("", true, "m", Some("other".to_string()))] {
            add(&model(&ModelIn { error: error.into(), npu, model: "m".into(), face_models: vec![face.into()], ref_model: rf }));
        }
        for (code, spots, auto, turned) in [("A", 2, true, 0), ("", 2, true, 0), ("A", 0, true, 0), ("A", 2, false, 0), ("A", 2, true, 1)] {
            let faces = vec![FaceIn { face: 1, spots, photo: true, size: Some((1, 1)), turned_missing: turned }];
            add(&product(&ProductIn { code: code.into(), faces_n: 1, faces, auto_face: auto, matcher_new: true }));
        }
        for kind in [DirKind::Dir, DirKind::Missing, DirKind::Other] {
            for writable in [None, Some(true), Some(false)] {
                for free in [None, Some(0), Some(GIB), Some(3 * GIB)] {
                    add(&storage(&StorageIn { kind, writable, free }));
                }
            }
        }
        for (a, c, g) in [("-1", "on", "performance"), ("2", "on", "performance"), ("-1", "auto", "performance"), ("-1", "on", "ondemand")] {
            add(&board(&board_of(Some(a), Some(c), &[g.to_string()])));
        }
        add(&clock(&ClockIn { today: "2024-10-23".into(), newest_day: Some("2024-10-24".into()) }));
        for (face, sure, found, e) in [(None, false, 0, None), (Some(1), true, 6, None), (Some(3), true, 5, None), (Some(3), true, 6, Some(0.98)), (Some(3), true, 6, Some(0.92)), (Some(3), true, 6, Some(1.04)), (Some(3), true, 6, Some(0.8)), (Some(3), true, 6, Some(1.2))] {
            add(&height(&HeightIn { face, sure, found, expected: 6, e, ref_e: None }).v);
        }
        for b in [None, Some(10.0), Some(100.0), Some(200.0)] {
            add(&bright(&BrightIn { brightness: b, ref_b: None }));
        }
        for i in [
            test_good(),
            TestIn { sure: false, ..test_good() },
            TestIn { face: Some(1), ..test_good() },
            TestIn { found: 0, ..test_good() },
            TestIn { line: false, ..test_good() },
            TestIn { free: Some(0), ..test_good() },
        ] {
            add(&test_face(&i).v);
        }
        for r in REASONS {
            assert!(r == "face3" || seen.iter().any(|s| s == r), "{r} 를 내는 규칙이 없다");
        }
        assert_eq!(STEPS.len(), 6);
    }
}
