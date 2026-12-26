//! 라이브러리의 모듈 목록.
//! 인식(detect, angle, penline, inspect), 면 맞춤(face, face_match), 카메라, 저장,
//! 카메라 값 튜닝, 설치 점검(doctor), 화면(gui)을 묶는다.

extern crate self as screw_rs;
pub mod model;
pub mod cv;
pub mod rknn;
pub mod detect;
pub mod angle;
pub mod penline;
pub mod inspect;
pub mod recognize;
pub mod camera;
pub mod store;
pub mod face;
pub mod face_match;
pub mod settings;
pub mod tuning;
pub mod tuning_search;
pub mod tuning_fit;
pub mod sysmon;
pub mod doctor;
pub mod draw;
pub mod compare;
pub mod gui;
pub mod inspector;
