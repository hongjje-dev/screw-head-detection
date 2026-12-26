//! Rockchip NPU 런타임(librknnrt.so)을 실행할 때 열어 쓰는 층.
//! 입력: 모델 파일과 RGB uint8 사진 한 장(NHWC). 출력: 모델의 첫 출력(f32).
//! 1) load: 모델 파일을 읽어 초기화하고, 코어는 자동으로 두고, 입력과 출력의 모양을 묻는다.
//!    초기화가 바꾼 스레드 우선순위는 원래대로 돌린다.
//! 2) infer: 사진을 넣고 실행한 뒤 첫 출력을 f32 로 받는다.
//! 3) 버릴 때 런타임의 자원을 돌려준다.
//! 구조체의 칸과 순서, 상수, 함수의 모양은 rknn_api.h 를 보고 적었다. 2.0.0b0 의 것과 같고,
//! airockchip/rknn_model_zoo 의 커밋 837db8e(2026-10-13, V2.5.0)에 든 것과도 같다.
//! 헤더와 라이브러리는 들어 있지 않다. 이 선언에 어떤 라이선스가 맞는지는 정해지지 않았다. 확인한 사실은 THIRD_PARTY.md 에 적었다.

use libloading::{Library, Symbol};
use std::ffi::c_void;

pub type Ctx = u64;

const MAX_DIMS: usize = 16;
const MAX_NAME: usize = 256;
const QUERY_IN_OUT_NUM: u32 = 0;
const QUERY_INPUT_ATTR: u32 = 1;
const QUERY_OUTPUT_ATTR: u32 = 2;
const TENSOR_UINT8: u32 = 3;
const TENSOR_NHWC: u32 = 1;
const CORE_AUTO: u32 = 0;

#[repr(C)]
#[derive(Default)]
struct IoNum {
    n_input: u32,
    n_output: u32,
}

#[repr(C)]
pub struct TensorAttr {
    pub index: u32,
    pub n_dims: u32,
    pub dims: [u32; MAX_DIMS],
    pub name: [u8; MAX_NAME],
    pub n_elems: u32,
    pub size: u32,
    pub fmt: u32,
    pub typ: u32,
    pub qnt_type: u32,
    pub fl: i8,
    pub zp: i32,
    pub scale: f32,
    pub w_stride: u32,
    pub size_with_stride: u32,
    pub pass_through: u8,
    pub h_stride: u32,
}

impl TensorAttr {
    fn new(index: u32) -> Self {
        let mut a: TensorAttr = unsafe { std::mem::zeroed() };
        a.index = index;
        a
    }
    pub fn dims(&self) -> Vec<u32> {
        self.dims[..self.n_dims as usize].to_vec()
    }
}

#[repr(C)]
struct Input {
    index: u32,
    buf: *mut c_void,
    size: u32,
    pass_through: u8,
    typ: u32,
    fmt: u32,
}

#[repr(C)]
struct Output {
    want_float: u8,
    is_prealloc: u8,
    index: u32,
    buf: *mut c_void,
    size: u32,
}

type FInit = unsafe extern "C" fn(*mut Ctx, *mut c_void, u32, u32, *mut c_void) -> i32;
type FDestroy = unsafe extern "C" fn(Ctx) -> i32;
type FQuery = unsafe extern "C" fn(Ctx, u32, *mut c_void, u32) -> i32;
type FInputsSet = unsafe extern "C" fn(Ctx, u32, *mut Input) -> i32;
type FRun = unsafe extern "C" fn(Ctx, *mut c_void) -> i32;
type FOutputsGet = unsafe extern "C" fn(Ctx, u32, *mut Output, *mut c_void) -> i32;
type FOutputsRelease = unsafe extern "C" fn(Ctx, u32, *mut Output) -> i32;
type FCoreMask = unsafe extern "C" fn(Ctx, u32) -> i32;

pub struct Rknn {
    lib: Library,
    ctx: Ctx,
    pub n_in: u32,
    pub n_out: u32,
    pub input: Vec<u32>,
    pub outputs: Vec<Vec<u32>>,
    _model: Vec<u8>,
}

unsafe impl Send for Rknn {}

fn sym<'a, T>(lib: &'a Library, name: &[u8]) -> Result<Symbol<'a, T>, String> {
    unsafe { lib.get::<T>(name) }.map_err(|e| format!("librknnrt 에 {} 가 없습니다: {e}", String::from_utf8_lossy(&name[..name.len() - 1])))
}

impl Rknn {
    pub fn load(model_path: &str) -> Result<Self, String> {
        let lib = unsafe { Library::new("/usr/lib/librknnrt.so") }.map_err(|e| format!("NPU 런타임을 열 수 없습니다: {e}"))?;
        let mut model = std::fs::read(model_path).map_err(|e| format!("모델을 읽을 수 없습니다: {model_path}: {e}"))?;
        let mut ctx: Ctx = 0;
        let nice = thread_nice();
        unsafe {
            let init: Symbol<FInit> = sym(&lib, b"rknn_init\0")?;
            let r = init(&mut ctx, model.as_mut_ptr() as *mut c_void, model.len() as u32, 0, std::ptr::null_mut());
            if r != 0 {
                return Err(format!("rknn_init 실패({r}): {model_path}"));
            }
            let core: Symbol<FCoreMask> = sym(&lib, b"rknn_set_core_mask\0")?;
            core(ctx, CORE_AUTO);
        }
        set_thread_nice(nice);
        let mut me = Rknn { lib, ctx, n_in: 0, n_out: 0, input: vec![], outputs: vec![], _model: model };
        let mut io = IoNum::default();
        me.query(QUERY_IN_OUT_NUM, &mut io as *mut IoNum as *mut c_void, std::mem::size_of::<IoNum>() as u32)?;
        me.n_in = io.n_input;
        me.n_out = io.n_output;
        let mut a = TensorAttr::new(0);
        me.query(QUERY_INPUT_ATTR, &mut a as *mut TensorAttr as *mut c_void, std::mem::size_of::<TensorAttr>() as u32)?;
        me.input = a.dims();
        for i in 0..me.n_out {
            let mut a = TensorAttr::new(i);
            me.query(QUERY_OUTPUT_ATTR, &mut a as *mut TensorAttr as *mut c_void, std::mem::size_of::<TensorAttr>() as u32)?;
            me.outputs.push(a.dims());
        }
        Ok(me)
    }

    fn query(&self, cmd: u32, info: *mut c_void, size: u32) -> Result<(), String> {
        let q: Symbol<FQuery> = sym(&self.lib, b"rknn_query\0")?;
        let r = unsafe { q(self.ctx, cmd, info, size) };
        if r != 0 { Err(format!("rknn_query({cmd}) 실패({r})")) } else { Ok(()) }
    }

    pub fn infer(&self, rgb: &mut [u8]) -> Result<Vec<f32>, String> {
        unsafe {
            let set: Symbol<FInputsSet> = sym(&self.lib, b"rknn_inputs_set\0")?;
            let run: Symbol<FRun> = sym(&self.lib, b"rknn_run\0")?;
            let get: Symbol<FOutputsGet> = sym(&self.lib, b"rknn_outputs_get\0")?;
            let rel: Symbol<FOutputsRelease> = sym(&self.lib, b"rknn_outputs_release\0")?;
            let mut inp = Input { index: 0, buf: rgb.as_mut_ptr() as *mut c_void, size: rgb.len() as u32, pass_through: 0, typ: TENSOR_UINT8, fmt: TENSOR_NHWC };
            let r = set(self.ctx, 1, &mut inp);
            if r != 0 {
                return Err(format!("rknn_inputs_set 실패({r})"));
            }
            let r = run(self.ctx, std::ptr::null_mut());
            if r != 0 {
                return Err(format!("rknn_run 실패({r})"));
            }
            let mut out = Output { want_float: 1, is_prealloc: 0, index: 0, buf: std::ptr::null_mut(), size: 0 };
            let r = get(self.ctx, 1, &mut out, std::ptr::null_mut());
            if r != 0 {
                return Err(format!("rknn_outputs_get 실패({r})"));
            }
            let n = out.size as usize / 4;
            let v = std::slice::from_raw_parts(out.buf as *const f32, n).to_vec();
            rel(self.ctx, 1, &mut out);
            Ok(v)
        }
    }
}

impl Drop for Rknn {
    fn drop(&mut self) {
        if let Ok(d) = sym::<FDestroy>(&self.lib, b"rknn_destroy\0") {
            unsafe { d(self.ctx) };
        }
    }
}

fn thread_nice() -> i32 {
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        *libc::__errno_location() = 0;
        libc::getpriority(libc::PRIO_PROCESS, tid)
    }
}

fn set_thread_nice(v: i32) {
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, v);
    }
}
