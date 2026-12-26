//! 설치 점검이 같이 쓰는 정의.
//! 신호 색(Light), 단계(Step), 자동 점검 항목(Item), 판정(Verdict), 문턱값.

pub mod flow;
pub mod frame;
pub mod guide;
pub mod rules;
pub mod scale;
pub mod size;
pub mod store;
pub mod wide;

use serde::{Deserialize, Serialize};

pub const SETUP_REF_FILE: &str = "setup-reference.json";
pub const SETUP_LOG_FILE: &str = "setup-checks.jsonl";
pub const REF_VERSION: u32 = 1;

pub const HEIGHT_FACE: u32 = 3;
pub const HEIGHT_FALLBACK_E: f64 = 0.98;
pub const HEIGHT_BAND: f64 = 0.05;
pub const HEIGHT_EDGE: f64 = 0.02;

pub const SCALE_MIN: f64 = 1e-6;

pub const BRIGHT_BAND: f64 = 25.0;
pub const BRIGHT_LO: f64 = 60.0;
pub const BRIGHT_HI: f64 = 132.0;

pub const GIB: u64 = 1 << 30;
pub const FREE_MIN: u64 = GIB;
pub const FREE_WARN: u64 = 2 * GIB;

pub const USB_VENDOR: &str = "2676";
pub const USB_SPEED: &str = "5000";
pub const CAMERA_WAIT_S: f64 = 50.0;

pub const AUTOSUSPEND: &str = "-1";
pub const USB_CONTROL: &str = "on";
pub const GOVERNOR: &str = "performance";

pub const AUTO_EVERY_MS: u64 = 1000;
pub const LOOK_EVERY_MS: u64 = 3000;
pub const PROBE_EVERY_S: f64 = 30.0;

pub const FOCUS_CROP: f64 = 3.0;
pub const FOCUS_CROP_MIN: f64 = 48.0;

pub const EPS: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    On,
    Reference,
}

impl Mode {
    pub fn key(self) -> &'static str {
        match self {
            Mode::On => "on",
            Mode::Reference => "reference",
        }
    }
}

pub fn mode_of(v: Option<&str>) -> Option<Mode> {
    match v {
        Some("on") => Some(Mode::On),
        Some("reference") => Some(Mode::Reference),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Light {
    Green,
    Yellow,
    Red,
    #[default]
    #[serde(other)]
    Grey,
}

impl Light {
    pub fn key(self) -> &'static str {
        match self {
            Light::Green => "green",
            Light::Yellow => "yellow",
            Light::Red => "red",
            Light::Grey => "grey",
        }
    }

    pub fn from_key(s: &str) -> Light {
        match s {
            "green" => Light::Green,
            "yellow" => Light::Yellow,
            "red" => Light::Red,
            _ => Light::Grey,
        }
    }

    fn rank(self) -> u8 {
        match self {
            Light::Green => 0,
            Light::Yellow => 1,
            Light::Grey => 2,
            Light::Red => 3,
        }
    }
}

pub fn worst(l: &[Light]) -> Light {
    l.iter().copied().max_by_key(|x| x.rank()).unwrap_or(Light::Grey)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Auto,
    Height,
    Focus,
    Bright,
    Glare,
    Test,
}

pub const STEPS: [Step; 6] = [Step::Auto, Step::Height, Step::Focus, Step::Bright, Step::Glare, Step::Test];

impl Step {
    pub fn key(self) -> &'static str {
        match self {
            Step::Auto => "auto",
            Step::Height => "height",
            Step::Focus => "focus",
            Step::Bright => "bright",
            Step::Glare => "glare",
            Step::Test => "test",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Step::Auto => "자동 점검",
            Step::Height => "높이",
            Step::Focus => "초점",
            Step::Bright => "밝기",
            Step::Glare => "빛 반사",
            Step::Test => "시험 검사",
        }
    }

    pub fn from_key(s: &str) -> Option<Step> {
        STEPS.iter().copied().find(|x| x.key() == s)
    }

    pub fn index(self) -> usize {
        STEPS.iter().position(|x| *x == self).unwrap_or(0)
    }

    pub fn next(self) -> Option<Step> {
        STEPS.get(self.index() + 1).copied()
    }

    pub fn looks(self) -> bool {
        matches!(self, Step::Height | Step::Focus | Step::Bright | Step::Glare)
    }

    pub fn ticked(self) -> bool {
        matches!(self, Step::Focus | Step::Glare)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Camera,
    Model,
    Product,
    Storage,
    Board,
    Clock,
}

pub const ITEMS: [Item; 6] = [Item::Camera, Item::Model, Item::Product, Item::Storage, Item::Board, Item::Clock];

impl Item {
    pub fn key(self) -> &'static str {
        match self {
            Item::Camera => "camera",
            Item::Model => "model",
            Item::Product => "product",
            Item::Storage => "storage",
            Item::Board => "board",
            Item::Clock => "clock",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Item::Camera => "카메라",
            Item::Model => "모델",
            Item::Product => "부품",
            Item::Storage => "저장",
            Item::Board => "보드 설정",
            Item::Clock => "시계",
        }
    }

    pub fn from_key(s: &str) -> Option<Item> {
        ITEMS.iter().copied().find(|x| x.key() == s)
    }

    pub fn quiet(self) -> bool {
        matches!(self, Item::Board | Item::Clock)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub light: Light,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub num: Option<f64>,
}

impl Verdict {
    pub fn green(num: Option<f64>) -> Verdict {
        Verdict { light: Light::Green, reason: String::new(), num }
    }

    pub fn of(light: Light, reason: &str, num: Option<f64>) -> Verdict {
        Verdict { light, reason: reason.to_string(), num }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_mode_is_only_on_or_reference() {
        assert_eq!(mode_of(Some("on")), Some(Mode::On));
        assert_eq!(mode_of(Some("reference")), Some(Mode::Reference));
        for v in [None, Some(""), Some("old"), Some("ON"), Some("true"), Some("reference ")] {
            assert_eq!(mode_of(v), None, "{v:?}");
        }
        for m in [Mode::On, Mode::Reference] {
            assert_eq!(mode_of(Some(m.key())), Some(m));
        }
    }

    #[test]
    fn worst_light_order_is_red_grey_yellow_green() {
        use Light::*;
        assert_eq!(worst(&[]), Grey);
        assert_eq!(worst(&[Green]), Green);
        assert_eq!(worst(&[Green, Green]), Green);
        assert_eq!(worst(&[Green, Yellow]), Yellow);
        assert_eq!(worst(&[Yellow, Grey, Green]), Grey);
        assert_eq!(worst(&[Grey, Red, Yellow, Green]), Red);
        assert_eq!(worst(&[Red, Grey]), Red);
        for a in [Green, Yellow, Red, Grey] {
            for b in [Green, Yellow, Red, Grey] {
                assert_eq!(worst(&[a, b]), worst(&[b, a]), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn light_keys_round_trip_and_unknown_is_grey() {
        for l in [Light::Green, Light::Yellow, Light::Red, Light::Grey] {
            assert_eq!(Light::from_key(l.key()), l);
            assert_eq!(serde_json::to_string(&l).unwrap(), format!("\"{}\"", l.key()));
            assert_eq!(serde_json::from_str::<Light>(&format!("\"{}\"", l.key())).unwrap(), l);
        }
        assert_eq!(Light::from_key("blue"), Light::Grey);
        assert_eq!(Light::from_key(""), Light::Grey);
        assert_eq!(serde_json::from_str::<Light>("\"blue\"").unwrap(), Light::Grey);
        assert_eq!(Light::default(), Light::Grey);
    }

    #[test]
    fn steps_are_six_in_order_with_their_names() {
        let keys: Vec<&str> = STEPS.iter().map(|s| s.key()).collect();
        assert_eq!(keys, ["auto", "height", "focus", "bright", "glare", "test"]);
        let names: Vec<&str> = STEPS.iter().map(|s| s.name()).collect();
        assert_eq!(names, ["자동 점검", "높이", "초점", "밝기", "빛 반사", "시험 검사"]);
        for (i, s) in STEPS.iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(Step::from_key(s.key()), Some(*s));
            assert_eq!(s.next(), STEPS.get(i + 1).copied());
        }
        assert_eq!(Step::Test.next(), None);
        assert_eq!(Step::from_key("welcome"), None);
        let looks: Vec<Step> = STEPS.iter().copied().filter(|s| s.looks()).collect();
        assert_eq!(looks, [Step::Height, Step::Focus, Step::Bright, Step::Glare]);
        let ticked: Vec<Step> = STEPS.iter().copied().filter(|s| s.ticked()).collect();
        assert_eq!(ticked, [Step::Focus, Step::Glare]);
    }

    #[test]
    fn items_are_six_and_board_and_clock_are_quiet() {
        let keys: Vec<&str> = ITEMS.iter().map(|s| s.key()).collect();
        assert_eq!(keys, ["camera", "model", "product", "storage", "board", "clock"]);
        let names: Vec<&str> = ITEMS.iter().map(|s| s.name()).collect();
        assert_eq!(names, ["카메라", "모델", "부품", "저장", "보드 설정", "시계"]);
        let quiet: Vec<Item> = ITEMS.iter().copied().filter(|s| s.quiet()).collect();
        assert_eq!(quiet, [Item::Board, Item::Clock]);
        for i in ITEMS {
            assert_eq!(Item::from_key(i.key()), Some(i));
        }
        assert_eq!(Item::from_key("auto"), None);
    }

    #[test]
    fn doctor_constants_agree_with_the_camera_module() {
        let sum = crate::camera::REVIVE_AFTER + crate::camera::REVIVE_WAIT;
        assert_eq!(CAMERA_WAIT_S, sum.as_secs_f64());
        assert_eq!(CAMERA_WAIT_S, 50.0);
        assert_eq!(USB_VENDOR, crate::camera::BASLER_USB_VENDOR);
        assert_eq!((FREE_MIN, FREE_WARN), (1_073_741_824, 2_147_483_648));
        assert!(BRIGHT_LO < BRIGHT_HI && HEIGHT_EDGE < HEIGHT_BAND && EPS < 1e-6);
        assert_eq!((SETUP_REF_FILE, SETUP_LOG_FILE, REF_VERSION, HEIGHT_FACE), ("setup-reference.json", "setup-checks.jsonl", 1, 3));
    }

    #[test]
    fn verdict_json_has_light_reason_num() {
        let v = Verdict::of(Light::Red, "disk_low", Some(0.5));
        assert_eq!(serde_json::to_string(&v).unwrap(), r#"{"light":"red","reason":"disk_low","num":0.5}"#);
        assert_eq!(serde_json::to_string(&Verdict::green(None)).unwrap(), r#"{"light":"green","reason":"","num":null}"#);
        assert_eq!(serde_json::from_str::<Verdict>(r#"{"light":"yellow","more":1}"#).unwrap(), Verdict::of(Light::Yellow, "", None));
    }
}
