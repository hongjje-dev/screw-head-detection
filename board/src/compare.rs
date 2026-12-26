//! 모델 비교 기능의 모듈 묶음.
//! calc 는 셈, job 은 작업 상태, run 은 실행, ui 는 화면이 기억할 값이다.

pub mod calc;
pub mod job;
pub mod run;
pub mod ui;

pub use run::{Comparer, Config, Front, Host, Looked, Model, Pic, Source};
