//! 폴더에 저장해 둔 상태, 그림, 답으로 움직이는 가짜 Backend.
//! 카메라와 모델 없이 화면을 보거나 시험할 때 쓴다.

use super::backend::{Action, Backend, View};
use crate::camera::CamInfo;
use crate::draw::Shape;
use crate::store::{Dict, Py, loads};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub struct Fake {
    pub dir: PathBuf,
    state: Mutex<Arc<Py>>,
    view: View,
    cam_info: Option<CamInfo>,
    pub acts: Mutex<Vec<Action>>,
}

pub fn file_name(path: &str) -> String {
    path.chars().map(|c| if matches!(c, '/' | '?' | '&' | '=') { '_' } else { c }).collect()
}

fn read_json(p: &Path) -> Option<Py> {
    loads(&std::fs::read_to_string(p).ok()?).ok()
}

impl Fake {
    pub fn open(dir: &Path) -> Result<Fake, String> {
        let st = read_json(&dir.join("state.json")).ok_or_else(|| format!("{}/state.json 을 읽을 수 없습니다", dir.display()))?;
        let img = crate::cv::imread(&dir.join("frame.jpg").to_string_lossy()).ok().map(Arc::new);
        let shapes: Vec<Shape> = match std::fs::read_to_string(dir.join("shapes.json")) {
            Ok(t) => super::inspect::layout::shapes_from_json(&t).map_err(|e| format!("{}/shapes.json: {e}", dir.display()))?,
            Err(_) => vec![],
        };
        Ok(Fake { dir: dir.to_path_buf(), state: Mutex::new(Arc::new(st)), view: View { img, k: 1, shapes: Arc::new(shapes), mark: None }, cam_info: None, acts: Mutex::new(vec![]) })
    }

    pub fn with_shapes(mut self, shapes: Vec<Shape>) -> Fake {
        self.view.shapes = Arc::new(shapes);
        self
    }

    pub fn with_cam_info(mut self, info: CamInfo) -> Fake {
        self.cam_info = Some(info);
        self
    }

    pub fn set_state(&self, st: Py) {
        *super::textures::lock(&self.state) = Arc::new(st);
    }
}

impl Backend for Fake {
    fn state(&self) -> Arc<Py> {
        super::textures::lock(&self.state).clone()
    }

    fn act(&self, a: &Action) -> Py {
        super::textures::lock(&self.acts).push(a.clone());
        let base = a.path.split('?').next().unwrap_or(&a.path);
        read_json(&self.dir.join("replies").join(format!("{}.json", file_name(base)))).unwrap_or_else(|| {
            let mut d = Dict::default();
            d.set("ok", Py::Bool(true));
            Py::Dict(d)
        })
    }

    fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir.join("bytes").join(file_name(path))).ok()
    }

    fn view(&self) -> View {
        self.view.clone()
    }

    fn cam_info(&self) -> Option<CamInfo> {
        self.cam_info
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_flattens_query() {
        assert_eq!(file_name("/api/records/view?date=2024-10-05&id=x"), "_api_records_view_date_2024-10-05_id_x");
    }

    #[test]
    fn fake_answers_ok_and_records_actions() {
        let dir = std::env::temp_dir().join(format!("screw_fake_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("state.json"), r#"{"mode": "capture", "today": {}}"#).unwrap();
        let f = Fake::open(&dir).unwrap();
        let r = f.act(&Action::bare("/api/capture"));
        assert_eq!(crate::store::dumps(&r), r#"{"ok": true}"#);
        assert_eq!(f.acts.lock().unwrap().len(), 1);
        assert!(f.view().img.is_none());
        assert!(f.bytes("/ci").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
