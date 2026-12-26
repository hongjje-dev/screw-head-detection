//! 설치 점검이 남기는 파일의 형식.
//! 점검 기준(Reference)과 점검 기록 한 줄(CheckLine)을 JSON 글자로 바꾸고 다시 읽는다.
//! 초록이 아닌 항목의 목록도 만든다.

use super::flow::line::FlowLine;
use super::{Light, Mode, Verdict, REF_VERSION};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RefCamera {
    pub name: String,
    pub usb_path: String,
    pub speed: String,
    pub frame: [u32; 2],
    pub values: serde_json::Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RefFace {
    pub face: u32,
    pub e: Option<f64>,
    pub brightness: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reference {
    pub version: u32,
    pub time: String,
    pub product: String,
    pub model: String,
    pub camera: RefCamera,
    pub height_face: u32,
    pub height_e: Option<f64>,
    pub e_median: Option<f64>,
    pub faces: Vec<RefFace>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub key: String,
    pub light: Light,
    pub reason: String,
    pub num: Option<f64>,
}

impl Entry {
    pub fn of(key: &str, v: &Verdict) -> Entry {
        Entry { key: key.to_string(), light: v.light, reason: v.reason.clone(), num: v.num }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceLine {
    pub face: u32,
    pub light: Light,
    pub reason: String,
    pub id: String,
    pub e: Option<f64>,
    pub brightness: Option<f64>,
    pub found: usize,
    pub expected: usize,
    pub read: usize,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckLine {
    pub time: String,
    pub mode: String,
    pub product: String,
    pub model: String,
    pub camera: RefCamera,
    pub reference: bool,
    pub items: Vec<Entry>,
    pub steps: Vec<Entry>,
    pub height_e: Option<f64>,
    pub e_median: Option<f64>,
    pub faces: Vec<FaceLine>,
    pub focus: bool,
    pub glare: bool,
    pub records: Vec<String>,
    pub not_green: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow: Option<FlowLine>,
}

pub fn reference_text(r: &Reference) -> String {
    serde_json::to_string_pretty(r).unwrap_or_default() + "\n"
}

pub fn reference_of(text: &str) -> Option<Reference> {
    let v = serde_json::from_str::<serde_json::Value>(text).ok().filter(|v| v.is_object())?;
    serde_json::from_value::<Reference>(v).ok().filter(|r| r.version == REF_VERSION)
}

pub fn line_text(l: &CheckLine) -> String {
    serde_json::to_string(l).unwrap_or_default()
}

pub fn reference_for(r: Option<Reference>, mode: Mode, product: &str) -> Option<Reference> {
    r.filter(|r| mode == Mode::On && r.product == product)
}

pub fn ref_brightness(r: Option<&Reference>, face: Option<u32>) -> Option<f64> {
    let f = face?;
    r?.faces.iter().find(|x| x.face == f)?.brightness
}

pub fn ref_height(r: Option<&Reference>) -> Option<f64> {
    r?.height_e
}

pub fn ref_usb(r: Option<&Reference>) -> Option<String> {
    r.map(|r| r.camera.usb_path.clone()).filter(|p| !p.is_empty())
}

pub fn ref_model(r: Option<&Reference>) -> Option<String> {
    r.map(|r| r.model.clone()).filter(|m| !m.is_empty())
}

pub fn not_green(items: &[Entry], steps: &[Entry]) -> Vec<String> {
    items.iter().chain(steps).filter(|e| e.light != Light::Green).map(|e| e.key.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::{ITEMS, STEPS};

    fn reference() -> Reference {
        Reference {
            version: REF_VERSION,
            time: "2024-10-23 10:20:30".into(),
            product: "PART-01".into(),
            model: "screw".into(),
            camera: RefCamera { name: "Basler a2A2048-114ucBAS".into(), usb_path: "3-1.4".into(), speed: "5000".into(), frame: [1024, 768], values: serde_json::json!({"exposure": 8000.0, "gain": 2.5}) },
            height_face: 3,
            height_e: Some(0.9871),
            e_median: Some(0.97),
            faces: vec![RefFace { face: 1, e: Some(0.99), brightness: Some(77.25) }, RefFace { face: 2, e: None, brightness: Some(101.0) }],
        }
    }

    fn line() -> CheckLine {
        let items: Vec<Entry> = ITEMS.iter().map(|i| Entry::of(i.key(), &Verdict::green(None))).collect();
        let mut steps: Vec<Entry> = STEPS.iter().map(|s| Entry::of(s.key(), &Verdict::green(None))).collect();
        steps[1] = Entry::of("height", &Verdict::of(Light::Yellow, "replace", Some(1.04)));
        steps[2] = Entry::of("focus", &Verdict::of(Light::Grey, "", None));
        CheckLine {
            time: "2024-10-23 10:20:30".into(),
            mode: "on".into(),
            product: "PART-01".into(),
            model: "screw".into(),
            camera: reference().camera,
            reference: true,
            not_green: not_green(&items, &steps),
            items,
            steps,
            height_e: Some(1.04),
            e_median: Some(0.97),
            faces: vec![FaceLine { face: 1, light: Light::Green, reason: String::new(), id: "20241023-102030_ab12".into(), e: Some(0.99), brightness: Some(77.25), found: 5, expected: 5, read: 4, notes: vec!["low_conf".into()] }],
            focus: false,
            glare: true,
            records: vec!["20241023-102030_ab12".into()],
            flow: None,
        }
    }

    #[test]
    fn store_old_line_same_bytes() {
        let text = line_text(&line());
        assert!(!text.contains("flow"), "{text}");
        assert!(text.ends_with(r#""records":["20241023-102030_ab12"],"not_green":["height","focus"]}"#), "{text}");
        let back: CheckLine = serde_json::from_str(&text).unwrap();
        assert_eq!((back.flow.clone(), line_text(&back)), (None, text));
        let with = CheckLine { flow: Some(FlowLine::default()), ..line() };
        assert_ne!(line_text(&with), line_text(&line()));
    }

    #[test]
    fn store_flow_line_reads_back() {
        let f = FlowLine {
            flow: "guided".into(),
            aperture: Some(2.8),
            aperture_from: "user".into(),
            light_before: Some(97.5),
            light_after: Some(71.0),
            focus_best: Some(274.5),
            focus_end: Some(270.0),
            tuning: "saved".into(),
            tuning_name: "자동 튜닝 10-25 10:20".into(),
            brightness: Some(98.25),
            skipped: vec!["focus".into()],
            glare: Some(false),
        };
        let l = CheckLine { flow: Some(f.clone()), ..line() };
        let text = line_text(&l);
        assert!(!text.contains('\n'));
        let tail = concat!(
            r#""not_green":["height","focus"],"flow":{"flow":"guided","aperture":2.8,"aperture_from":"user","light_before":97.5,"light_after":71.0,"#,
            r#""focus_best":274.5,"focus_end":270.0,"tuning":"saved","tuning_name":"자동 튜닝 10-25 10:20","brightness":98.25,"skipped":["focus"],"glare":false}}"#
        );
        assert!(text.ends_with(tail), "{text}");
        assert_eq!(serde_json::from_str::<CheckLine>(&text).unwrap(), l);
        let part: CheckLine = serde_json::from_str(r#"{"mode":"on","flow":{"flow":"guided","later":1}}"#).unwrap();
        assert_eq!(part.flow, Some(FlowLine { flow: "guided".into(), ..FlowLine::default() }));
        assert!(line_text(&part).ends_with(r#""glare":null}}"#));
    }

    #[test]
    fn doctor_reference_text_is_pinned_and_reads_back() {
        let r = reference();
        let text = reference_text(&r);
        let want = r#"{
  "version": 1,
  "time": "2024-10-23 10:20:30",
  "product": "PART-01",
  "model": "screw",
  "camera": {
    "name": "Basler a2A2048-114ucBAS",
    "usb_path": "3-1.4",
    "speed": "5000",
    "frame": [
      1024,
      768
    ],
    "values": {
      "exposure": 8000.0,
      "gain": 2.5
    }
  },
  "height_face": 3,
  "height_e": 0.9871,
  "e_median": 0.97,
  "faces": [
    {
      "face": 1,
      "e": 0.99,
      "brightness": 77.25
    },
    {
      "face": 2,
      "e": null,
      "brightness": 101.0
    }
  ]
}
"#;
        assert_eq!(text, want);
        assert_eq!(reference_of(&text), Some(r));
    }

    #[test]
    fn doctor_reference_reading_is_lenient_but_checks_the_version() {
        let r = reference_of(r#"{"version": 1, "product": "PART-01", "later": {"a": 1}, "faces": [{"face": 3, "extra": true}]}"#).expect("읽기");
        assert_eq!(r.product, "PART-01");
        assert_eq!((r.height_e, r.e_median, r.camera.clone()), (None, None, RefCamera::default()));
        assert_eq!(r.faces, [RefFace { face: 3, e: None, brightness: None }]);
        assert_eq!(r.camera.values, serde_json::Value::Null);
        assert_eq!(reference_of(r#"{"version": 2, "product": "PART-01"}"#), None);
        assert_eq!(reference_of(r#"{"product": "PART-01"}"#), None, "모양 번호가 없다");
        assert_eq!(reference_of(""), None);
        assert_eq!(reference_of("{\"version\": 1"), None);
        assert_eq!(reference_of("[1]"), None, "목록은 기준이 아니다");
        assert_eq!(reference_of("1"), None);
        assert_eq!(reference_of("null"), None);
        assert_eq!(reference_of(r#"{"version": "1"}"#), None);
    }

    #[test]
    fn doctor_reference_is_used_only_in_check_and_for_the_same_product() {
        let r = reference();
        assert_eq!(reference_for(Some(r.clone()), Mode::On, "PART-01"), Some(r.clone()));
        assert_eq!(reference_for(Some(r.clone()), Mode::Reference, "PART-01"), None);
        assert_eq!(reference_for(Some(r.clone()), Mode::On, "PART-02"), None);
        assert_eq!(reference_for(Some(r), Mode::On, ""), None);
        assert_eq!(reference_for(None, Mode::On, "PART-01"), None);
    }

    #[test]
    fn doctor_reference_values_by_face_and_empty_means_none() {
        let r = reference();
        assert_eq!(ref_brightness(Some(&r), Some(1)), Some(77.25));
        assert_eq!(ref_brightness(Some(&r), Some(2)), Some(101.0));
        assert_eq!(ref_brightness(Some(&r), Some(3)), None);
        assert_eq!(ref_brightness(Some(&r), None), None);
        assert_eq!(ref_brightness(None, Some(1)), None);
        assert_eq!((ref_height(Some(&r)), ref_height(None)), (Some(0.9871), None));
        assert_eq!((ref_usb(Some(&r)), ref_usb(None)), (Some("3-1.4".to_string()), None));
        assert_eq!((ref_model(Some(&r)), ref_model(None)), (Some("screw".to_string()), None));
        let empty = Reference { version: 1, ..Default::default() };
        assert_eq!((ref_height(Some(&empty)), ref_usb(Some(&empty)), ref_model(Some(&empty))), (None, None, None));
    }

    #[test]
    fn doctor_check_line_is_one_pinned_line_and_reads_back() {
        let l = line();
        let text = line_text(&l);
        assert!(!text.contains('\n'));
        let want = concat!(
            r#"{"time":"2024-10-23 10:20:30","mode":"on","product":"PART-01","model":"screw","#,
            r#""camera":{"name":"Basler a2A2048-114ucBAS","usb_path":"3-1.4","speed":"5000","frame":[1024,768],"values":{"exposure":8000.0,"gain":2.5}},"#,
            r#""reference":true,"#,
            r#""items":[{"key":"camera","light":"green","reason":"","num":null},{"key":"model","light":"green","reason":"","num":null},"#,
            r#"{"key":"product","light":"green","reason":"","num":null},{"key":"storage","light":"green","reason":"","num":null},"#,
            r#"{"key":"board","light":"green","reason":"","num":null},{"key":"clock","light":"green","reason":"","num":null}],"#,
            r#""steps":[{"key":"auto","light":"green","reason":"","num":null},{"key":"height","light":"yellow","reason":"replace","num":1.04},"#,
            r#"{"key":"focus","light":"grey","reason":"","num":null},{"key":"bright","light":"green","reason":"","num":null},"#,
            r#"{"key":"glare","light":"green","reason":"","num":null},{"key":"test","light":"green","reason":"","num":null}],"#,
            r#""height_e":1.04,"e_median":0.97,"#,
            r#""faces":[{"face":1,"light":"green","reason":"","id":"20241023-102030_ab12","e":0.99,"brightness":77.25,"found":5,"expected":5,"read":4,"notes":["low_conf"]}],"#,
            r#""focus":false,"glare":true,"records":["20241023-102030_ab12"],"not_green":["height","focus"]}"#
        );
        assert_eq!(text, want);
        assert_eq!(serde_json::from_str::<CheckLine>(&text).unwrap(), l);
        let odd = CheckLine { product: "A\nB".into(), ..line() };
        assert!(!line_text(&odd).contains('\n'));
        assert_eq!(serde_json::from_str::<CheckLine>(&line_text(&odd)).unwrap(), odd);
    }

    #[test]
    fn doctor_check_line_reads_older_and_newer_lines() {
        let old: CheckLine = serde_json::from_str(r#"{"time":"2024-10-23 10:20:30","mode":"reference"}"#).unwrap();
        assert_eq!(old, CheckLine { time: "2024-10-23 10:20:30".into(), mode: "reference".into(), ..Default::default() });
        let new: CheckLine = serde_json::from_str(r#"{"mode":"on","later":[1,2],"items":[{"key":"camera","light":"blue","why":"x"}],"faces":[{"face":2,"light":"red","reason":"not_all","turned":90}]}"#).unwrap();
        assert_eq!(new.items, [Entry { key: "camera".into(), light: Light::Grey, reason: String::new(), num: None }]);
        assert_eq!(new.faces, [FaceLine { face: 2, light: Light::Red, reason: "not_all".into(), ..Default::default() }]);
        assert_eq!(serde_json::from_str::<CheckLine>("{}").unwrap(), CheckLine::default());
    }

    #[test]
    fn doctor_not_green_lists_items_first_then_steps() {
        let e = |key: &str, light: Light| Entry { key: key.into(), light, ..Default::default() };
        let items = [e("camera", Light::Green), e("model", Light::Yellow), e("board", Light::Yellow)];
        let steps = [e("auto", Light::Yellow), e("height", Light::Red), e("focus", Light::Grey), e("test", Light::Green)];
        assert_eq!(not_green(&items, &steps), ["model", "board", "auto", "height", "focus"]);
        assert!(not_green(&[e("camera", Light::Green)], &[e("test", Light::Green)]).is_empty());
        assert!(not_green(&[], &[]).is_empty());
        let v = Entry::of("storage", &Verdict::of(Light::Yellow, "disk_warn", Some(1.5)));
        assert_eq!(v, Entry { key: "storage".into(), light: Light::Yellow, reason: "disk_warn".into(), num: Some(1.5) });
    }
}
