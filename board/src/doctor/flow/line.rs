//! 순서 안내 점검의 기록 한 줄(FlowLine).
//! 담는 것: 조리개, 앞뒤 밝기, 초점, 튜닝, 건너뛴 단계, 반사.
//! 단계 표시를 점검 항목으로 바꾸고, 기록에서 그 부품의 마지막 조리개 숫자를 찾는다.

use super::aperture::ring_of;
use super::{FLOW, Mark, Marks};
use crate::doctor::store::{CheckLine, Entry};
use crate::doctor::{Light, Verdict};
use serde::{Deserialize, Serialize};

pub const FROM_USER: &str = "user";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlowLine {
    pub flow: String,
    pub aperture: Option<f64>,
    pub aperture_from: String,
    pub light_before: Option<f64>,
    pub light_after: Option<f64>,
    pub focus_best: Option<f64>,
    pub focus_end: Option<f64>,
    pub tuning: String,
    pub tuning_name: String,
    pub brightness: Option<f64>,
    pub skipped: Vec<String>,
    pub glare: Option<bool>,
}

pub fn steps(marks: &Marks) -> Vec<Entry> {
    FLOW.iter()
        .zip(marks)
        .map(|(s, m)| Entry::of(s.key(), &if *m == Mark::Done { Verdict::green(None) } else { Verdict::of(Light::Grey, if *m == Mark::Skipped { "skipped" } else { "" }, None) }))
        .collect()
}

pub fn last_aperture(log: &str, product: &str) -> Option<f64> {
    log.lines().rev().filter_map(|l| serde_json::from_str::<CheckLine>(l).ok()).filter(|l| l.product == product).find_map(|l| l.flow?.aperture.and_then(ring_of))
}
