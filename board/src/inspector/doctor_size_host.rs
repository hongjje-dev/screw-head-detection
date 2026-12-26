//! 설치 점검의 화면 보기 답에 크기 안내(size) 칸을 더한다.

use super::Looked;
use screw_rs::doctor::{HEIGHT_FACE, size};
use screw_rs::face_match::FaceLayout;
use screw_rs::model::Det;
use screw_rs::store::Py;

pub(super) fn with_size(out: Looked, bx: &[f64; 4], layouts: &[FaceLayout], dets: &[Det], frame_w: f64) -> Looked {
    let spots = layouts.iter().find(|l| l.face == HEIGHT_FACE).map(|l| l.spots.as_slice());
    let dets: Vec<[f64; 4]> = if size::wants_wide(&out.height) { dets.iter().map(|d| [d.x, d.y, d.r, d.conf]).collect() } else { vec![] };
    let s = size::look(bx, &out.height, out.fit.as_ref(), out.target, spots, &dets, frame_w);
    let reply = match out.reply {
        Py::Dict(d) => Py::Dict(d.with("size", size::to_py(&s))),
        other => other,
    };
    Looked { reply, ..out }
}
