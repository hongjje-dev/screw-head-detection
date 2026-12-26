//! 화면과 검사기 사이의 약속(Backend 트레잇).
//! 상태 읽기, 요청 보내기, 그림 바이트 받기, 지금 화면 받기.

use crate::camera::{CamInfo, DrawMark};
use crate::cv::Image;
use crate::draw::Shape;
use crate::store::Py;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub path: String,
    pub body: Py,
}

impl Action {
    pub fn new(path: &str, body: Py) -> Action {
        Action { path: path.to_string(), body }
    }
    pub fn bare(path: &str) -> Action {
        Action::new(path, Py::Dict(Default::default()))
    }
}

#[derive(Clone, Default)]
pub struct View {
    pub img: Option<Arc<Image>>,
    pub k: u64,
    pub shapes: Arc<Vec<Shape>>,
    pub mark: Option<DrawMark>,
}

pub trait Backend: Send + Sync {
    fn state(&self) -> Arc<Py>;
    fn act(&self, a: &Action) -> Py;
    fn bytes(&self, path: &str) -> Option<Vec<u8>>;
    fn view(&self) -> View;
    fn cam_info(&self) -> Option<CamInfo> {
        None
    }
    fn cam_name(&self) -> Option<String> {
        None
    }
    fn tuning(&self) -> Option<crate::tuning::TuneView> {
        None
    }
    fn tuning_rows(&self) -> Option<crate::tuning::TuneView> {
        self.tuning()
    }
}
