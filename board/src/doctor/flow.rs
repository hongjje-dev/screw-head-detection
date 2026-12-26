//! 순서 안내 점검의 단계와 규칙.
//! 단계: 준비 확인, 부품 놓기, 조리개, 초점, 밝기 자동 튜닝.
//! 입력: 단계마다의 상태. 출력: 단계 표시, 준비 줄, 끝낼 수 있는지.

pub mod aperture;
pub mod focus;
pub mod glare;
pub mod lens;
pub mod light;
pub mod line;
pub mod place;

use super::{Item, Light, Verdict, guide, worst};
use crate::store::pyjson::Py;

pub const GUIDED: &str = "guided";

pub fn guided(setup_check: Option<&str>, setup_flow: &Py, size_guide: &Py, product: &str) -> Option<[f64; 4]> {
    if setup_flow.as_str() != Some(GUIDED) {
        return None;
    }
    guide::box_for(setup_check, size_guide, product)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowStep {
    Prepare,
    Place,
    Aperture,
    Focus,
    Tune,
}

pub const FLOW: [FlowStep; 5] = [FlowStep::Prepare, FlowStep::Place, FlowStep::Aperture, FlowStep::Focus, FlowStep::Tune];

impl FlowStep {
    pub fn key(self) -> &'static str {
        match self {
            FlowStep::Prepare => "prepare",
            FlowStep::Place => "place",
            FlowStep::Aperture => "aperture",
            FlowStep::Focus => "focus",
            FlowStep::Tune => "tune",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            FlowStep::Prepare => "준비 확인",
            FlowStep::Place => "부품 놓기",
            FlowStep::Aperture => "조리개",
            FlowStep::Focus => "초점",
            FlowStep::Tune => "밝기 자동 튜닝",
        }
    }

    pub fn from_key(s: &str) -> Option<FlowStep> {
        FLOW.iter().copied().find(|x| x.key() == s)
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn by_hand(self) -> bool {
        matches!(self, FlowStep::Place | FlowStep::Aperture | FlowStep::Focus)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    Todo,
    Done,
    Skipped,
}

pub type Marks = [Mark; 5];

pub fn lit(marks: &Marks) -> Option<FlowStep> {
    FLOW.into_iter().zip(marks).find(|(_, m)| **m == Mark::Todo).map(|(s, _)| s)
}

pub const ROWS: [&str; 4] = ["카메라", "저장 공간", "등록된 부품", "검사 프로그램"];

pub fn prepare_rows(items: &[(Item, Verdict)]) -> [(&'static str, Verdict); 4] {
    let of = |i: Item| items.iter().find(|(k, _)| *k == i).map_or_else(|| Verdict::of(Light::Grey, "waiting", None), |(_, v)| v.clone());
    let (model, board) = (of(Item::Model), of(Item::Board));
    let program = if worst(&[model.light, board.light]) == model.light { model } else { board };
    [(ROWS[0], of(Item::Camera)), (ROWS[1], of(Item::Storage)), (ROWS[2], of(Item::Product)), (ROWS[3], program)]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prepare {
    Wait,
    Blocked(usize),
    Pass,
}

pub fn prepare(rows: &[(&'static str, Verdict); 4]) -> Prepare {
    if let Some(i) = rows.iter().position(|(_, v)| v.light == Light::Red) {
        Prepare::Blocked(i)
    } else if rows.iter().any(|(_, v)| v.light == Light::Grey) {
        Prepare::Wait
    } else {
        Prepare::Pass
    }
}

pub fn can_finish(camera: Light, storage: Light, marks: &Marks) -> bool {
    camera == Light::Green && matches!(storage, Light::Green | Light::Yellow) && marks[0] == Mark::Done && marks[1..].iter().all(|m| *m != Mark::Todo)
}

#[cfg(test)]
#[path = "flow/tests.rs"]
mod tests;
