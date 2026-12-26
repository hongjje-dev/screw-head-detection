//! 저장할 사진을 긴 변의 한도에 맞춰 줄이고 JPEG 으로 만든다.
//! 입력: BGR 사진, 긴 변의 한도, 품질. 출력: JPEG 바이트와 크기.

use crate::cv::Image;
use crate::inspect::py_round;
use std::os::raw::{c_int, c_uchar, c_void};

unsafe extern "C" {
    fn sb_store_encode(bgr: *const c_uchar, w: c_int, h: c_int, ow: c_int, oh: c_int, quality: c_int, out: *mut *mut c_uchar, out_len: *mut usize) -> c_int;
    fn sb_store_free(p: *mut c_void);
}

pub fn encode_size(w: usize, h: usize, max_side: i64) -> (usize, usize) {
    let k = if max_side > 0 { max_side as f64 / w.max(h).max(1) as f64 } else { 1.0 };
    if k >= 1.0 {
        return (w, h);
    }
    let side = |v: usize| py_round(v as f64 * k).max(1) as usize;
    (side(w), side(h))
}

pub fn encode_image(img: &Image, max_side: i64, quality: i64) -> Result<(Vec<u8>, [usize; 2]), String> {
    if img.w == 0 || img.h == 0 || img.w > c_int::MAX as usize || img.h > c_int::MAX as usize || img.w.checked_mul(img.h).and_then(|n| n.checked_mul(3)) != Some(img.bgr.len()) {
        return Err("사진을 JPEG 으로 만들지 못했습니다".into());
    }
    let (ow, oh) = encode_size(img.w, img.h, max_side);
    let q = quality.clamp(c_int::MIN as i64, c_int::MAX as i64) as c_int;
    let mut p: *mut c_uchar = std::ptr::null_mut();
    let mut n = 0usize;
    let r = unsafe { sb_store_encode(img.bgr.as_ptr(), img.w as c_int, img.h as c_int, ow as c_int, oh as c_int, q, &mut p, &mut n) };
    if r != 0 || p.is_null() {
        return Err("사진을 JPEG 으로 만들지 못했습니다".into());
    }
    let jpg = unsafe { std::slice::from_raw_parts(p, n).to_vec() };
    unsafe { sb_store_free(p as *mut c_void) };
    Ok((jpg, [ow, oh]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_size_like_python() {
        assert_eq!(encode_size(1920, 1080, 1920), (1920, 1080));
        assert_eq!(encode_size(4284, 5712, 1280), (960, 1280));
        assert_eq!(encode_size(3000, 2000, 1920), (1920, 1280));
        assert_eq!(encode_size(5, 3, 2), (2, 1));
        assert_eq!(encode_size(1000, 1, 10), (10, 1));
        assert_eq!(encode_size(640, 480, 0), (640, 480));
        assert_eq!(encode_size(640, 480, -5), (640, 480));
        assert_eq!(encode_size(10, 5, 5), (5, 2));
        assert_eq!(encode_size(10, 7, 5), (5, 4));
    }

    #[test]
    fn encode_image_makes_a_jpeg() {
        let img = Image { w: 40, h: 20, bgr: (0..40 * 20 * 3).map(|i| (i % 251) as u8).collect() };
        let (jpg, size) = encode_image(&img, 30, 88).unwrap();
        assert_eq!(size, [30, 15]);
        assert_eq!(&jpg[..3], &[0xff, 0xd8, 0xff]);
        let (jpg2, size2) = encode_image(&img, 1920, 88).unwrap();
        assert_eq!(size2, [40, 20]);
        assert!(jpg2.len() > 100);
        assert!(encode_image(&img, 1920, 10).unwrap().0.len() < jpg2.len());
    }

    #[test]
    fn bad_image_is_an_error_not_a_crash() {
        assert!(encode_image(&Image { w: 0, h: 0, bgr: vec![] }, 10, 88).is_err());
        assert!(encode_image(&Image { w: 4, h: 4, bgr: vec![0; 5] }, 10, 88).is_err());
    }
}
