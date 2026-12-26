//! 사진에서 나사를 찾는다(한 종류만 찾는 YOLO 계열 모델).
//! 입력: BGR 사진. 출력: 나사 원(중심, 반지름, 신뢰도) 목록과 걸린 시간.
//! 1) letterbox 로 모델 입력 크기에 맞춘다(크기는 모델 옆 json 의 imgsz).
//! 2) NPU 로 모델을 돌린다.
//! 3) 출력(cx, cy, w, h, 신뢰도)에서 신뢰도 하한을 넘는 것만 고른다.
//! 4) 겹친 상자를 지운다(NMS).
//! 5) 원래 사진 좌표의 원으로 바꾼다. 반지름 = (w + h) / 4.
//! 6) 신뢰도가 높은 순서로 보며, 이미 고른 나사와 너무 가까운 것(반지름의 1.5배 안)은 버린다.

use crate::cv;
use crate::model::Det;
use crate::rknn::Rknn;
use std::time::Instant;

pub const CONF: f32 = 0.15;
pub const IOU: f32 = 0.7;
pub const MAX_DET: usize = 300;
pub const SAME_SCREW: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cand {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub conf: f32,
}

impl Cand {
    pub fn xywh(&self) -> [f32; 4] {
        [self.cx - self.w / 2.0, self.cy - self.h / 2.0, self.w, self.h]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letterbox {
    pub scale: f64,
    pub left: i32,
    pub top: i32,
}

impl Letterbox {
    pub fn fit(w: usize, h: usize, ow: usize, oh: usize) -> Letterbox {
        let s = (oh as f64 / h as f64).min(ow as f64 / w as f64);
        let fit = |v: usize, most: usize| ((v as f64 * s).round() as i32).min(most as i32).max(1);
        let (nw, nh) = (fit(w, ow), fit(h, oh));
        Letterbox { scale: s, left: (ow as i32 - nw) / 2, top: (oh as i32 - nh) / 2 }
    }

    pub fn to_det(&self, c: &Cand) -> Det {
        let s = self.scale;
        Det {
            x: (c.cx as f64 - self.left as f64) / s,
            y: (c.cy as f64 - self.top as f64) / s,
            r: (c.w as f64 + c.h as f64) / 4.0 / s,
            conf: c.conf as f64,
        }
    }
}

pub fn candidates(out: &[f32], conf: f32) -> Result<Vec<Cand>, String> {
    if out.len() % 5 != 0 {
        return Err(format!("나사 1종 모델이 아닙니다(출력 {} 개)", out.len()));
    }
    let n = out.len() / 5;
    Ok((0..n)
        .map(|i| Cand { cx: out[i], cy: out[n + i], w: out[2 * n + i], h: out[3 * n + i], conf: out[4 * n + i] })
        .filter(|c| c.conf >= conf)
        .collect())
}

pub fn keep_best(dets: Vec<Det>) -> Vec<Det> {
    let mut sorted = dets;
    sorted.sort_by(|a, b| b.conf.total_cmp(&a.conf));
    sorted.into_iter().fold(Vec::new(), |mut keep, d| {
        if keep.iter().all(|k: &Det| d.dist(k) > SAME_SCREW * k.r) {
            keep.push(d);
        }
        keep
    })
}

pub fn postprocess<F>(cands: &[Cand], lb: Letterbox, conf: f32, iou: f32, nms: F) -> Result<Vec<Det>, String>
where
    F: Fn(&[f32], &[f32], f32, f32) -> Result<Vec<usize>, String>,
{
    if cands.is_empty() {
        return Ok(vec![]);
    }
    let boxes: Vec<f32> = cands.iter().flat_map(|c| c.xywh()).collect();
    let scores: Vec<f32> = cands.iter().map(|c| c.conf).collect();
    let kept = nms(&boxes, &scores, conf, iou)?;
    Ok(keep_best(kept.into_iter().take(MAX_DET).map(|k| lb.to_det(&cands[k])).collect()))
}

#[derive(Default, Debug, serde::Serialize)]
pub struct Timing {
    pub pre: f64,
    pub infer: f64,
    pub post: f64,
}

pub struct Detector {
    pub rk: Rknn,
    pub h: usize,
    pub w: usize,
    pub conf: f32,
    pub iou: f32,
    pub timing: Timing,
    buf: Vec<u8>,
}

pub fn parse_model_size(json: &str) -> Result<(usize, usize), String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let s = v.get("imgsz").and_then(|a| a.as_array()).ok_or("imgsz 가 없습니다")?;
    match (s.first().and_then(|x| x.as_u64()), s.get(1).and_then(|x| x.as_u64())) {
        (Some(h), Some(w)) if h > 0 && w > 0 => Ok((h as usize, w as usize)),
        _ => Err(format!("imgsz 가 [세로, 가로] 가 아닙니다: {s:?}")),
    }
}

impl Detector {
    pub fn new(model_path: &str, conf: f32) -> Result<Self, String> {
        let meta = std::path::Path::new(model_path).with_extension("json");
        let txt = std::fs::read_to_string(&meta).map_err(|e| format!("입력 크기를 모릅니다({}): {e}", meta.display()))?;
        let (h, w) = parse_model_size(&txt).map_err(|e| format!("{}: {e}", meta.display()))?;
        let rk = Rknn::load(model_path)?;
        Ok(Detector { rk, h, w, conf, iou: IOU, timing: Timing::default(), buf: vec![0; h * w * 3] })
    }

    pub fn detect(&mut self, img: &cv::Image) -> Result<Vec<Det>, String> {
        let t0 = Instant::now();
        let (scale, left, top) = cv::letterbox(img, self.w, self.h, &mut self.buf)?;
        let t1 = Instant::now();
        let out = self.rk.infer(&mut self.buf)?;
        let t2 = Instant::now();
        let found = postprocess(&candidates(&out, self.conf)?, Letterbox { scale, left, top }, self.conf, self.iou, cv::nms)?;
        let t3 = Instant::now();
        let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
        self.timing = Timing { pre: ms(t0, t1), infer: ms(t1, t2), post: ms(t2, t3) };
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn det(x: f64, y: f64, r: f64, conf: f64) -> Det {
        Det { x, y, r, conf }
    }

    fn planar(c: &[Cand]) -> Vec<f32> {
        let rows: [fn(&Cand) -> f32; 5] = [|c| c.cx, |c| c.cy, |c| c.w, |c| c.h, |c| c.conf];
        rows.iter().flat_map(|f| c.iter().map(f)).collect()
    }

    fn cand(cx: f32, cy: f32, w: f32, h: f32, conf: f32) -> Cand {
        Cand { cx, cy, w, h, conf }
    }

    #[test]
    fn candidates_reads_planar_rows_and_filters_by_conf() {
        let cs = [cand(10., 20., 4., 6., 0.9), cand(1., 2., 3., 4., 0.1), cand(5., 6., 7., 8., 0.15)];
        let got = candidates(&planar(&cs), 0.15).unwrap();
        assert_eq!(got, vec![cs[0], cs[2]]);
    }

    #[test]
    fn candidates_rejects_multi_class_output() {
        assert!(candidates(&[0.0; 12], 0.1).is_err());
        assert_eq!(candidates(&[], 0.1).unwrap(), vec![]);
    }

    #[test]
    fn letterbox_fit_camera_frame_into_model_input() {
        let lb = Letterbox::fit(1280, 800, 608, 800);
        assert!((lb.scale - 0.475).abs() < 1e-12);
        assert_eq!((lb.left, lb.top), (0, 210));
    }

    #[test]
    fn to_det_undoes_letterbox() {
        let lb = Letterbox { scale: 0.5, left: 0, top: 100 };
        let d = lb.to_det(&cand(50., 150., 20., 40., 0.7));
        assert_eq!((d.x, d.y, d.r), (100.0, 100.0, 30.0));
        assert!((d.conf - 0.7).abs() < 1e-6);
    }

    #[test]
    fn keep_best_keeps_highest_of_overlapping_and_all_separate() {
        let a = det(100., 100., 10., 0.6);
        let b = det(110., 100., 10., 0.9);
        let c = det(200., 100., 10., 0.3);
        assert_eq!(keep_best(vec![a, b, c]), vec![b, c]);
    }

    #[test]
    fn keep_best_boundary_is_exclusive() {
        let a = det(0., 0., 10., 0.9);
        let b = det(15., 0., 10., 0.5);
        assert_eq!(keep_best(vec![a, b]), vec![a]);
    }

    #[test]
    fn keep_best_ignores_input_order() {
        let ds = vec![det(0., 0., 10., 0.2), det(5., 0., 10., 0.8), det(100., 0., 10., 0.5), det(104., 0., 10., 0.4)];
        let want = keep_best(ds.clone());
        let mut rev = ds.clone();
        rev.reverse();
        assert_eq!(keep_best(rev), want);
        assert_eq!(want.len(), 2);
    }

    #[test]
    fn postprocess_with_fake_nms_maps_and_dedups() {
        let lb = Letterbox { scale: 1.0, left: 0, top: 0 };
        let cs = [cand(10., 10., 4., 4., 0.9), cand(11., 10., 4., 4., 0.8), cand(50., 50., 4., 4., 0.5)];
        let keep_all = |_: &[f32], s: &[f32], _: f32, _: f32| Ok::<_, String>((0..s.len()).collect::<Vec<_>>());
        let got = postprocess(&cs, lb, 0.15, 0.7, keep_all).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].x, got[1].x), (10.0, 50.0));
        assert!(postprocess(&[], lb, 0.15, 0.7, keep_all).unwrap().is_empty());
        let fails = |_: &[f32], _: &[f32], _: f32, _: f32| Err::<Vec<usize>, _>("x".to_string());
        assert_eq!(postprocess(&cs, lb, 0.15, 0.7, fails), Err("x".to_string()));
    }

    #[test]
    fn postprocess_passes_boxes_as_left_top_width_height() {
        let cs = [cand(10., 20., 4., 6., 0.9)];
        let seen = std::cell::RefCell::new(vec![]);
        let spy = |b: &[f32], _: &[f32], _: f32, _: f32| {
            seen.borrow_mut().extend_from_slice(b);
            Ok::<_, String>(vec![0])
        };
        postprocess(&cs, Letterbox { scale: 1.0, left: 0, top: 0 }, 0.15, 0.7, spy).unwrap();
        assert_eq!(*seen.borrow(), vec![8., 17., 4., 6.]);
    }

    #[test]
    fn opencv_nms_drops_heavy_overlap() {
        let boxes = [0., 0., 10., 10., 1., 0., 10., 10., 50., 50., 10., 10.];
        let keep = cv::nms(&boxes, &[0.5, 0.9, 0.3], 0.15, 0.7).unwrap();
        assert_eq!(keep, vec![1, 2]);
    }

    #[test]
    fn opencv_letterbox_matches_fit_and_pads_grey() {
        let img = cv::Image { w: 40, h: 20, bgr: vec![200; 40 * 20 * 3] };
        let mut out = vec![0u8; 20 * 20 * 3];
        let (s, l, t) = cv::letterbox(&img, 20, 20, &mut out).unwrap();
        let want = Letterbox::fit(40, 20, 20, 20);
        assert_eq!((s, l, t), (want.scale, want.left, want.top));
        assert_eq!(&out[..3], &[114, 114, 114]);
        let mid = (10 * 20 + 10) * 3;
        assert_eq!(&out[mid..mid + 3], &[200, 200, 200]);
    }

    #[test]
    fn very_long_pictures_fit_into_the_model_input() {
        for (w, h) in [(4000, 1), (1, 4000), (3000, 2), (1, 1)] {
            let img = cv::Image { w, h, bgr: vec![200; w * h * 3] };
            let mut out = vec![0u8; 608 * 800 * 3];
            let (s, l, t) = cv::letterbox(&img, 608, 800, &mut out).unwrap();
            let want = Letterbox::fit(w, h, 608, 800);
            assert_eq!((s, l, t), (want.scale, want.left, want.top), "{w}x{h}");
            let picture = out.chunks_exact(3).filter(|p| *p == [200, 200, 200]).count();
            let grey = out.chunks_exact(3).filter(|p| *p == [114, 114, 114]).count();
            assert!(picture > 0 && picture + grey == 608 * 800, "{w}x{h}: {picture} {grey}");
        }
    }

    #[test]
    fn parse_model_size_reads_imgsz() {
        assert_eq!(parse_model_size(r#"{"imgsz": [800, 608]}"#).unwrap(), (800, 608));
        assert!(parse_model_size(r#"{"imgsz": [800]}"#).is_err());
        assert!(parse_model_size(r#"{}"#).is_err());
        assert!(parse_model_size("not json").is_err());
    }
}
