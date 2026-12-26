//! 검사기가 쓰는 사진 도움 함수.
//! 줄이기, JPEG 부호화, 화면용 크기, PNG 와 JPEG 의 머리에서 크기 읽기, 글자 상자의 크기 어림.

use screw_rs::cv::Image;
use screw_rs::inspect::py_round;
use std::os::raw::{c_int, c_uchar, c_void};

unsafe extern "C" {
    fn sb_inspector_resize_area(src: *const c_uchar, w: c_int, h: c_int, ow: c_int, oh: c_int, out: *mut c_uchar) -> c_int;
    fn sb_inspector_imencode_jpg(bgr: *const c_uchar, w: c_int, h: c_int, quality: c_int, out: *mut *mut c_uchar, len: *mut usize) -> c_int;
    fn sb_inspector_free(p: *mut c_void);
}

fn whole(img: &Image) -> bool {
    img.w > 0 && img.h > 0 && img.bgr.len() == img.w * img.h * 3 && c_int::try_from(img.w).is_ok() && c_int::try_from(img.h).is_ok()
}

pub fn resize_area(img: &Image, ow: usize, oh: usize) -> Option<Image> {
    if !whole(img) || ow == 0 || oh == 0 {
        return None;
    }
    let mut out = vec![0u8; ow.checked_mul(oh)?.checked_mul(3)?];
    let ci = |v: usize| c_int::try_from(v).ok();
    let rc = unsafe { sb_inspector_resize_area(img.bgr.as_ptr(), ci(img.w)?, ci(img.h)?, ci(ow)?, ci(oh)?, out.as_mut_ptr()) };
    (rc == 0).then_some(Image { w: ow, h: oh, bgr: out })
}

pub fn encode_jpg(img: &Image, quality: i64) -> Option<Vec<u8>> {
    if !whole(img) {
        return None;
    }
    let q = c_int::try_from(quality.clamp(0, 100)).ok()?;
    let (mut p, mut len): (*mut c_uchar, usize) = (std::ptr::null_mut(), 0);
    let rc = unsafe { sb_inspector_imencode_jpg(img.bgr.as_ptr(), img.w as c_int, img.h as c_int, q, &mut p, &mut len) };
    if rc != 0 || p.is_null() {
        return None;
    }
    let out = unsafe { std::slice::from_raw_parts(p, len).to_vec() };
    unsafe { sb_inspector_free(p as *mut c_void) };
    Some(out)
}

pub fn stream_size(w: usize, h: usize, sw: i64) -> (usize, usize) {
    if sw > 0 && w as i64 > sw {
        (sw as usize, py_round(h as f64 * sw as f64 / w as f64).max(1) as usize)
    } else {
        (w, h)
    }
}

pub fn stream_jpg(img: &Image, sw: i64, quality: i64) -> Option<Vec<u8>> {
    let (w, h) = stream_size(img.w, img.h, sw);
    if (w, h) == (img.w, img.h) { encode_jpg(img, quality) } else { encode_jpg(&resize_area(img, w, h)?, quality) }
}

pub fn photo_size(b: &[u8]) -> Option<(u64, u64)> {
    let be16 = |i: usize| -> Option<u64> { Some(u64::from(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]))) };
    let be32 = |i: usize| -> Option<u64> { Some(u64::from(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))) };
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (b.get(12..16)? == b"IHDR").then_some((be32(16)?, be32(20)?));
    }
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut i = 2;
    loop {
        if *b.get(i)? != 0xff {
            return None;
        }
        while *b.get(i)? == 0xff {
            i += 1;
        }
        let m = *b.get(i)?;
        i += 1;
        match m {
            0x01 | 0xd0..=0xd8 => continue,
            0xd9 | 0xda => return None,
            0xc0..=0xcf if !matches!(m, 0xc4 | 0xc8 | 0xcc) => return Some((be16(i + 5)?, be16(i + 3)?)),
            _ => {
                let len = be16(i)? as usize;
                if len < 2 {
                    return None;
                }
                i += len;
            }
        }
    }
}

pub fn label_box(text: &str, size: i64) -> [f64; 4] {
    let metric = |c: char| -> (f64, f64, f64) {
        match c {
            '0'..='9' => (61.0, 15.0, 89.0),
            ' ' => (25.0, 85.0, 85.0),
            '+' => (60.0, 28.0, 85.0),
            '-' => (42.0, 47.0, 85.0),
            '°' => (31.2, 12.0, 85.0),
            '?' => (54.2, 15.0, 92.0),
            c if c.is_ascii() => (55.0, 15.0, 89.0),
            _ => (91.0, 6.0, 101.0),
        }
    };
    let k = size as f64 / 100.0;
    let ms: Vec<(f64, f64, f64)> = text.chars().map(metric).collect();
    if ms.is_empty() {
        return [0.0; 4];
    }
    let x1: f64 = ms.iter().map(|m| m.0).sum();
    let y0 = ms.iter().map(|m| m.1).fold(f64::INFINITY, f64::min);
    let y1 = ms.iter().map(|m| m.2).fold(f64::NEG_INFINITY, f64::max);
    [0.0, (y0 * k).round(), (x1 * k).round(), (y1 * k).round()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Image {
        let f = &f;
        Image { w, h, bgr: (0..h).flat_map(|y| (0..w).flat_map(move |x| f(x, y))).collect() }
    }

    #[test]
    fn stream_size_rounds_like_python() {
        assert_eq!(stream_size(1920, 1080, 1280), (1280, 720));
        assert_eq!(stream_size(1281, 801, 1280), (1280, 800), "800.375 → 800");
        assert_eq!(stream_size(1280, 800, 1280), (1280, 800), "같은 폭은 줄이지 않는다");
        assert_eq!(stream_size(640, 480, 1280), (640, 480));
        assert_eq!(stream_size(5000, 1, 1280), (1280, 1), "높이 0 이 되지 않게");
        assert_eq!(stream_size(1000, 1000, 0), (1000, 1000), "폭 0 은 줄이지 않는다");
    }

    #[test]
    fn resize_area_averages_blocks() {
        let src = img(4, 2, |x, _| if x < 2 { [10, 20, 30] } else { [30, 40, 50] });
        let out = resize_area(&src, 2, 1).unwrap();
        assert_eq!(out.bgr, vec![10, 20, 30, 30, 40, 50]);
        assert!(resize_area(&src, 0, 1).is_none());
        assert!(resize_area(&Image { w: 3, h: 3, bgr: vec![0; 5] }, 1, 1).is_none(), "크기가 안 맞는 그림");
    }

    #[test]
    fn jpeg_round_trips_size() {
        let src = img(16, 8, |x, y| [(x * 10) as u8, (y * 20) as u8, 100]);
        let jpg = encode_jpg(&src, 90).unwrap();
        assert_eq!(&jpg[..2], &[0xff, 0xd8]);
        let back = screw_rs::camera::decode_photo(&jpg).unwrap();
        assert_eq!((back.w, back.h), (16, 8));
        assert!(encode_jpg(&Image { w: 0, h: 0, bgr: vec![] }, 90).is_none());
        let small = stream_jpg(&img(40, 20, |_, _| [1, 2, 3]), 20, 80).unwrap();
        let back = screw_rs::camera::decode_photo(&small).unwrap();
        assert_eq!((back.w, back.h), (20, 10));
    }

    fn png_head(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&[8, 2, 0, 0, 0]);
        b
    }

    #[test]
    fn photo_size_reads_only_the_header() {
        assert_eq!(photo_size(&png_head(8000, 7000)), Some((8000, 7000)));
        assert_eq!(photo_size(&png_head(8000, 7000)[..20]), None, "IHDR 가 잘렸다");
        let mut not_ihdr = png_head(1, 1);
        not_ihdr[12..16].copy_from_slice(b"IDAT");
        assert_eq!(photo_size(&not_ihdr), None);
        let mut j = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10];
        j.extend_from_slice(&[0; 14]);
        j.extend_from_slice(&[0xff, 0xff, 0xc2, 0x00, 0x11, 0x08, 0x1b, 0x58, 0x2a, 0xf8]);
        assert_eq!(photo_size(&j), Some((11000, 7000)));
        let k = [0xff, 0xd8, 0xff, 0xc4, 0x00, 0x04, 0xaa, 0xbb, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x02, 0x00, 0x03];
        assert_eq!(photo_size(&k), Some((3, 2)));
        assert_eq!(photo_size(&k[..15]), None, "SOF 가 잘렸다");
        assert_eq!(photo_size(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), None, "SOF 전에 그림 자료");
        assert_eq!(photo_size(&[0xff, 0xd8, 0xff, 0xe1, 0x00, 0x01]), None, "길이 1 은 잘못");
        assert_eq!(photo_size(&[0xff, 0xd8, 0x12]), None);
        assert_eq!(photo_size(b"BM....."), None, "모르는 모양");
        assert_eq!(photo_size(&[]), None);
        let jpg = encode_jpg(&img(17, 9, |x, y| [x as u8, y as u8, 0]), 90).unwrap();
        assert_eq!(photo_size(&jpg), Some((17, 9)));
    }

    #[test]
    fn label_box_close_to_pil() {
        let b = label_box("1번 +17°", 26);
        assert!((b[2] - 101.0).abs() <= 1.0 && (b[3] - 27.0).abs() <= 1.5, "{b:?}");
        let b = label_box("12번 못 찾음", 40);
        assert!((b[2] - 214.0).abs() <= 1.0 && (b[3] - 41.0).abs() <= 1.5, "{b:?}");
        assert_eq!(label_box("", 30), [0.0; 4]);
        assert!(label_box("1", 100)[2] < label_box("번", 100)[2], "한글은 숫자보다 넓다");
    }
}
