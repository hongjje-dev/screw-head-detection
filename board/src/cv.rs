//! C++ 로 적은 OpenCV 함수를 부르는 얇은 층.
//! 사진 읽기: 파일 -> BGR 사진(Image). 사진 쓰기: Image -> 파일.
//! letterbox: 비율을 지켜 줄이고 남는 곳을 회색으로 채운 주어진 크기의 RGB 사진을 만든다.
//! nms: 많이 겹친 상자 가운데 신뢰도가 높은 것만 남긴다.
//! C++ 쪽의 음수 답은 오류(Err)로 바꾼다.

use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_uchar, c_void};

unsafe extern "C" {
    fn sb_imread(path: *const c_char, out: *mut *mut c_uchar, w: *mut c_int, h: *mut c_int) -> c_int;
    fn sb_free(p: *mut c_void);
    fn sb_imwrite(path: *const c_char, bgr: *const c_uchar, w: c_int, h: c_int, quality: c_int) -> c_int;
    fn sb_letterbox(bgr: *const c_uchar, w: c_int, h: c_int, ow: c_int, oh: c_int, out_rgb: *mut c_uchar, scale: *mut f64, left: *mut c_int, top: *mut c_int) -> c_int;
    fn sb_nms(boxes: *const f32, scores: *const f32, n: c_int, score_th: f32, nms_th: f32, keep: *mut c_int, keep_cap: c_int) -> c_int;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub bgr: Vec<u8>,
}

fn bytes(w: usize, h: usize) -> Option<usize> {
    w.checked_mul(h)?.checked_mul(3)
}

fn side(v: usize) -> Option<c_int> {
    c_int::try_from(v).ok().filter(|v| *v > 0)
}

pub fn imread(path: &str) -> Result<Image, String> {
    let c = CString::new(path).map_err(|_| "경로에 NUL 이 있습니다".to_string())?;
    let mut p: *mut c_uchar = std::ptr::null_mut();
    let (mut w, mut h) = (0, 0);
    let r = unsafe { sb_imread(c.as_ptr(), &mut p, &mut w, &mut h) };
    if r != 0 || p.is_null() {
        return Err(format!("사진을 열 수 없습니다: {path}"));
    }
    let size = usize::try_from(w).ok().zip(usize::try_from(h).ok()).and_then(|(w, h)| Some((w, h, bytes(w, h)?)));
    let img = size.map(|(w, h, n)| Image { w, h, bgr: unsafe { std::slice::from_raw_parts(p, n) }.to_vec() });
    unsafe { sb_free(p as *mut c_void) };
    img.ok_or_else(|| format!("사진을 열 수 없습니다: {path}"))
}

pub fn imwrite(path: &str, img: &Image) -> Result<(), String> {
    let (Some(w), Some(h), true) = (side(img.w), side(img.h), bytes(img.w, img.h) == Some(img.bgr.len())) else {
        return Err(format!("그림 크기가 맞지 않습니다: {}x{}, {} 바이트", img.w, img.h, img.bgr.len()));
    };
    let c = CString::new(path).map_err(|_| "경로에 NUL 이 있습니다".to_string())?;
    match unsafe { sb_imwrite(c.as_ptr(), img.bgr.as_ptr(), w, h, 90) } {
        0 => Ok(()),
        r => Err(format!("사진을 쓸 수 없습니다({r}): {path}")),
    }
}

pub fn letterbox(img: &Image, ow: usize, oh: usize, out: &mut [u8]) -> Result<(f64, i32, i32), String> {
    let bad = || format!("사진을 모델 입력 크기에 맞출 수 없습니다: 사진 {}x{}, 입력 {ow}x{oh}", img.w, img.h);
    if bytes(img.w, img.h) != Some(img.bgr.len()) || bytes(ow, oh) != Some(out.len()) {
        return Err(bad());
    }
    let (Some(w), Some(h), Some(cw), Some(ch)) = (side(img.w), side(img.h), side(ow), side(oh)) else { return Err(bad()) };
    let (mut s, mut l, mut t) = (0.0, 0, 0);
    match unsafe { sb_letterbox(img.bgr.as_ptr(), w, h, cw, ch, out.as_mut_ptr(), &mut s, &mut l, &mut t) } {
        0 => Ok((s, l, t)),
        r => Err(format!("{} ({r})", bad())),
    }
}

pub fn nms(boxes: &[f32], scores: &[f32], score_th: f32, nms_th: f32) -> Result<Vec<usize>, String> {
    if scores.len().checked_mul(4) != Some(boxes.len()) {
        return Err(format!("상자 수와 신뢰도 수가 다릅니다: 상자 값 {}개, 신뢰도 {}개", boxes.len(), scores.len()));
    }
    let n = c_int::try_from(scores.len()).map_err(|_| format!("상자가 너무 많습니다: {}개", scores.len()))?;
    let mut keep = vec![0 as c_int; scores.len().max(1)];
    let r = unsafe { sb_nms(boxes.as_ptr(), scores.as_ptr(), n, score_th, nms_th, keep.as_mut_ptr(), n) };
    let kept = usize::try_from(r).map_err(|_| format!("겹친 상자를 지울 수 없습니다({r}): 신뢰도 하한 {score_th}, 겹침 한도 {nms_th}"))?;
    Ok(keep.iter().take(kept).map(|&i| i as usize).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn very_long_pictures_are_written_and_read_back() {
        let dir = std::env::temp_dir().join(format!("screw-rs-cv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (w, h) in [(4000usize, 1usize), (1, 4000)] {
            let img = Image { w, h, bgr: (0..w * h * 3).map(|i| (i % 251) as u8).collect() };
            let path = dir.join(format!("{w}x{h}.png")).to_string_lossy().into_owned();
            imwrite(&path, &img).unwrap();
            assert!(imread(&path).unwrap() == img, "{w}x{h}");
        }
        std::fs::write(dir.join("broken.png"), b"not a picture").unwrap();
        assert!(imread(&dir.join("broken.png").to_string_lossy()).is_err());
        assert!(imread(&dir.join("none.png").to_string_lossy()).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn letterbox_refuses_sizes_that_do_not_fit_the_bytes() {
        let img = |w: usize, h: usize, n: usize| Image { w, h, bgr: vec![0; n] };
        let mut out = vec![0u8; 8 * 6 * 3];
        assert!(letterbox(&img(4, 4, 48), 8, 6, &mut out).is_ok());
        for bad in [img(0, 4, 0), img(4, 0, 0), img(4, 4, 47), img(usize::MAX, 2, 6)] {
            assert!(letterbox(&bad, 8, 6, &mut out).is_err(), "{}x{}", bad.w, bad.h);
        }
        assert!(letterbox(&img(4, 4, 48), 8, 7, &mut out).is_err());
        assert!(letterbox(&img(4, 4, 48), 0, 6, &mut []).is_err());
    }

    #[test]
    fn nms_error_code_is_an_error_not_a_length() {
        let boxes = [0.0, 0.0, 10.0, 10.0];
        assert_eq!(nms(&boxes, &[0.5], 0.15, 0.7), Ok(vec![0]));
        assert_eq!(nms(&[], &[], 0.15, 0.7), Ok(vec![]));
        assert!(nms(&boxes, &[0.5], -1.0, 0.7).is_err());
        assert!(nms(&boxes, &[0.5], 0.15, -1.0).is_err());
        assert!(nms(&boxes, &[0.5, 0.4], 0.15, 0.7).is_err());
    }
}
