//! 여러 모듈이 같이 쓰는 자료형.
//! Det: 찾은 나사 원(중심, 반지름, 신뢰도).
//! Measure: 나사 하나의 선 읽기 결과(머리와 몸의 화소 수, 돌아간 각도, 축).
//! Status: ok, none, partial, unclear. 펜 색 이름과 반올림 함수도 있다.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Det {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub conf: f64,
}

impl Det {
    pub fn dist(&self, o: &Det) -> f64 {
        (self.x - o.x).hypot(self.y - o.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    #[default]
    None,
    Partial,
    Unclear,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub status: Status,
    pub head_px: u32,
    pub body_px: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_axis: Option<f64>,
    #[serde(default, rename = "head_R", skip_serializing_if = "Option::is_none")]
    pub head_r: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_dir: Option<f64>,
    #[serde(default, rename = "body_R", skip_serializing_if = "Option::is_none")]
    pub body_r: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub est: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<[f64; 2]>,
}

pub const PEN_NAMES: [&str; 7] = ["흰색", "노랑", "초록", "분홍", "파랑", "주황", "빨강"];

pub fn round_to(v: f64, n: usize) -> f64 {
    if !v.is_finite() {
        return v;
    }
    format!("{v:.n$}").parse().unwrap_or(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn det_dist_is_euclidean() {
        let a = Det { x: 0.0, y: 0.0, r: 1.0, conf: 0.5 };
        let b = Det { x: 3.0, y: 4.0, r: 1.0, conf: 0.5 };
        assert_eq!(a.dist(&b), 5.0);
        assert_eq!(b.dist(&a), 5.0);
    }

    #[test]
    fn measure_json_uses_python_keys_and_skips_missing() {
        let m = Measure { status: Status::Ok, head_px: 3, body_px: 4, turn: Some(12.5), head_r: Some(0.9), ..Default::default() };
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v["status"], "ok");
        assert_eq!(v["head_R"], 0.9);
        assert!(v.get("body_R").is_none());
        assert!(v.get("line").is_none());
        let back: Measure = serde_json::from_value(v).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn measure_off_is_skipped_when_missing_and_old_json_still_reads() {
        let old = Measure { status: Status::Ok, turn: Some(1.0), ..Default::default() };
        assert!(serde_json::to_value(&old).unwrap().get("off").is_none());
        let back: Measure = serde_json::from_str(r#"{"status": "ok", "head_px": 1, "body_px": 2, "turn": 1.5}"#).unwrap();
        assert_eq!((back.off, back.turn), (None, Some(1.5)));
        let new = Measure { off: Some([1.5, -2.0]), ..old };
        let v = serde_json::to_value(&new).unwrap();
        assert_eq!(v["off"], serde_json::json!([1.5, -2.0]));
        assert_eq!(serde_json::from_value::<Measure>(v).unwrap(), new);
    }

    #[test]
    fn round_to_matches_python_round() {
        assert_eq!(round_to(12.34567, 1), 12.3);
        assert_eq!(round_to(-7.06, 1), -7.1);
        assert_eq!(round_to(0.15, 1), 0.1);
        assert_eq!(round_to(0.3125, 3), 0.312);
        assert_eq!(round_to(2.675, 2), 2.67);
        assert!(round_to(f64::NAN, 1).is_nan());
        assert_eq!(round_to(f64::INFINITY, 1), f64::INFINITY);
    }
}
