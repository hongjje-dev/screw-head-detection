# Third-party software

This file lists software by other people that is included in this folder (`board/`), that small parts of the code follow,
or that you need to build and run the program. The licence of this repository does not replace the licences below.
Licence texts are in `third_party/licenses/` unless another place is given.

## 1. Included in this repository, with changes

### eframe 0.38.0 (`vendor/eframe`)

- Source: https://github.com/emilk/egui/tree/main/crates/eframe (crates.io package, commit 21a8dcf42b84f2e8cbdcfd8b2b414488535d0d67)
- Author named in the package: Emil Ernerfeldt
- Licence: MIT OR Apache-2.0. Used here under Apache-2.0 (`vendor/eframe/LICENSE-APACHE`).
- `vendor/eframe/data/icon.png` comes from the same package.
- Changed file: `src/native/glow_integration.rs`. The OpenGL API preference is `PreferEgl` instead of `FallbackEgl`,
  because the GPU driver of the board offers hardware rendering only through EGL.

### glutin 0.32.3 (`vendor/glutin`)

- Source: https://github.com/rust-windowing/glutin (crates.io package, commit 20d1c103172aa4025f02cc94ca16a3169bea789c)
- Copyright 2022 Kirill Chibisov
- Licence: Apache-2.0 (`vendor/glutin/LICENSE`)
- Changed file: `src/api/egl/surface.rs`. Window surfaces on an EXT platform display are created with
  `eglCreateWindowSurface` instead of `eglCreatePlatformWindowSurfaceEXT`, because the latter fails on the board's driver.

## 2. Small parts of our code that follow other projects

- NumPy 1.26 (Copyright (c) 2005-2023, NumPy Developers; BSD-3-Clause, `NumPy-BSD-3-Clause.txt`):
  the order of pairwise summation in `src/angle.rs`, `src/face.rs`, `src/penline/num.rs` and `src/face_match/num.rs`, and the
  index sort `argsort_quick` in `src/face_match/num.rs`, rewritten in Rust. The table in `src/penline/trig.rs` holds
  values computed with NumPy.
- CPython 3.9 (Copyright (c) 2001 onwards, Python Software Foundation; PSF License Version 2, `Python-PSF-2.0.txt`):
  `hypot` in `src/angle.rs` and `py_hypot` in `src/doctor/wide.rs` follow `vector_norm` in `Modules/mathmodule.c`.
  Changes: rewritten in Rust for exactly two values.
- OpenCV 4.5 (Copyright 2000-2020 Intel Corporation, OpenCV Foundation, Itseez Inc. and others; Apache-2.0 AND BSD-3-Clause
  as stated by the Debian package, `Apache-2.0.txt`): the integer BGR to HSV conversion in `src/angle.rs` follows `RGB2HSV_b`.
  Changes: rewritten in Rust.
- Ultralytics (https://github.com/ultralytics/ultralytics, AGPL-3.0): the letterbox step in `cpp/bridge.cpp` and `src/detect.rs`
  (keep the ratio, fill with grey 114, centre) is the same common method as in Ultralytics YOLO. No model file is in this folder.
- Rockchip RKNN interface (`rknn_api.h`, Rockchip Electronics Co., Ltd.): `src/rknn.rs` declares 4 structs, 8 constants and 8
  function types of this header again in Rust, so that it can call `librknnrt.so`. The header itself, its comments and the library
  are not included.
  - Written after the header of version 2.0.0b0. That header is marked confidential and names no licence.
  - Compared on 2026-12-25 with `3rdparty/rknpu2/include/rknn_api.h` of https://github.com/airockchip/rknn_model_zoo, commit
    837db8e992815ff8647eadb709f07067f4bc3a71 (2026-10-13, V2.5.0): names (`typ` here is `type` there), order, offsets and sizes of the fields, values of the
    constants and the parameters of the functions are equal (checked with a C compiler on aarch64).
  - That repository is published under Apache-2.0 (its `LICENSE` file; text here in `Apache-2.0.txt`). The header itself says only
    "Copyright (c) 2026 by Rockchip Electronics Co., Ltd. All rights reserved." and does not name a licence.
  - In the five earlier commits of that repository that hold the file (2023-12-13 to 2025-04-09) the header still has the notice
    that calls it confidential. The declarations we use are the same there.
  - We did not ask Rockchip which of these statements applies.

## 3. Needed to build and run, installed separately, not included

### OpenCV 4.5.1

- System package of Debian 11 (`libopencv-dev` 4.5.1+dfsg-5), dynamically linked: dnn, calib3d, features2d, flann, videoio,
  imgcodecs, imgproc, core.
- Licence as stated by the Debian package: Apache-2.0 AND BSD-3-Clause, with parts under other licences
  (see `/usr/share/doc/libopencv-core4.5/copyright`). https://opencv.org

### Basler pylon (optional)

- Only needed for Basler cameras. Tested with pylon Software Suite 26.11.2 for Linux aarch64.
- Proprietary software of Basler AG under the pylon End-User License Agreement. Not included, and may not be passed on by us.
  Get it from https://www.baslerweb.com and read the agreement (`/opt/pylon/Licenses/License.txt` after installation).
- If `/opt/pylon/bin/pylon-config` is absent, the program is built without this camera source.

### Rockchip RKNN runtime (`librknnrt.so`)

- Loaded at run time from `/usr/lib/librknnrt.so`. The code follows the interface of version 2.0.0b0. For the declarations see section 2.
- Proprietary software of Rockchip Electronics Co., Ltd. under the RKNN SDK License. Not included.
  Get it, with its licence, from https://github.com/airockchip/rknn-toolkit2/tree/v2.0.0-beta0/rknpu2/runtime/Linux/librknn_api/aarch64.

### Nanum fonts (optional)

- Read at run time from `/usr/share/fonts/truetype/nanum/` (Debian package `fonts-nanum`). Not included.
- Copyright (c) 2010, NAVER Corporation; SIL Open Font License 1.1.

## 4. Fonts inside the built program

The crate `epaint_default_fonts` 0.38.0 puts these fonts into the binary. They are not files of this repository.

| font | licence |
|---|---|
| Hack-Regular.ttf | MIT (Copyright (c) 2018 Source Foundry Authors), Bitstream Vera License (Copyright (c) 2003 Bitstream, Inc.), DejaVu changes in the public domain |
| Ubuntu-Light.ttf | Ubuntu Font Licence 1.0 |
| egui-icons.ttf (subset of emoji-icon-font.ttf) | MIT (Copyright (c) 2014 John Slegers) |

## 5. Rust crates downloaded by cargo

Not part of this repository. cargo downloads them from crates.io when you build. The list is for
aarch64-unknown-linux-gnu with the features in `Cargo.toml` and the versions in `Cargo.lock`.
If you distribute a built binary, you must also pass on the licence texts and notices of the crates in the first table.

Compiled into the program (109):

| crate | version | licence field | source |
|---|---|---|---|
| accesskit | 0.25.2 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| ahash | 0.8.16 | MIT OR Apache-2.0 | https://github.com/tkaitchuck/ahash |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 | https://github.com/bluss/arrayvec |
| as-raw-xcb-connection | 1.0.1 | MIT OR Apache-2.0 | https://github.com/psychon/as-raw-xcb-connection |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite |
| calloop | 0.13.0 | MIT | https://github.com/Smithay/calloop |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| color | 0.3.3 | Apache-2.0 OR MIT | https://github.com/linebender/color |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| cursor-icon | 1.2.0 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/cursor-icon |
| dlib | 0.5.3 | MIT | https://github.com/elinorbgr/dlib |
| dpi | 0.1.2 | Apache-2.0 AND MIT | https://github.com/rust-windowing/winit |
| ecolor | 0.38.0 | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| eframe | 0.38.0 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/eframe |
| egui | 0.38.0 | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| egui-winit | 0.38.0 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/egui-winit |
| egui_glow | 0.38.0 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/egui_glow |
| either | 1.19.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/either |
| emath | 0.38.0 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/emath |
| env_filter | 2.1.0 | MIT OR Apache-2.0 | https://github.com/rust-cli/env_logger |
| env_logger | 0.11.12 | MIT OR Apache-2.0 | https://github.com/rust-cli/env_logger |
| epaint | 0.38.0 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/epaint |
| epaint_default_fonts | 0.38.0 | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | https://github.com/emilk/egui/tree/main/crates/epaint_default_fonts |
| euclid | 0.22.14 | MIT OR Apache-2.0 | https://github.com/servo/euclid |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | https://github.com/image-rs/fdeflate |
| fearless_simd | 1.3.0 | Apache-2.0 OR MIT | https://github.com/linebender/fearless_simd |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| foldhash | 0.2.0 | Zlib | https://github.com/orlp/foldhash |
| font-types | 0.12.7 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| gethostname | 1.1.0 | Apache-2.0 | https://codeberg.org/swsnr/gethostname.rs.git |
| glow | 0.17.0 | MIT OR Apache-2.0 OR Zlib | https://github.com/grovesNL/glow |
| glutin | 0.32.3 | Apache-2.0 | https://github.com/rust-windowing/glutin |
| glutin-winit | 0.5.0 | MIT | https://github.com/rust-windowing/glutin |
| glutin_egl_sys | 0.7.1 | Apache-2.0 | https://github.com/rust-windowing/glutin |
| glutin_glx_sys | 0.6.1 | Apache-2.0 | https://github.com/rust-windowing/glutin |
| guillotiere | 0.7.0 | MIT/Apache-2.0 | https://github.com/nical/guillotiere |
| harfrust | 0.15.0 | MIT | https://github.com/harfbuzz/harfrust |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| image | 0.25.10 | MIT OR Apache-2.0 | https://github.com/image-rs/image |
| itertools | 0.15.0 | MIT OR Apache-2.0 | https://github.com/rust-itertools/itertools |
| itoa | 1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa |
| kurbo | 0.13.1 | Apache-2.0 OR MIT | https://github.com/linebender/kurbo |
| libc | 0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| libloading | 0.8.9 | ISC | https://github.com/nagisa/rust_libloading/ |
| libloading | 0.9.1 | ISC | https://github.com/nagisa/rust_libloading/ |
| linebender_resource_handle | 0.1.1 | Apache-2.0 OR MIT | https://github.com/linebender/raw_resource_handle |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| linux-raw-sys | 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| log | 0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log |
| memchr | 2.8.3 | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| moxcms | 0.8.1 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git |
| nohash-hasher | 0.2.0 | Apache-2.0 OR MIT | https://github.com/paritytech/nohash-hasher |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| peniko | 0.6.1 | Apache-2.0 OR MIT | https://github.com/linebender/peniko |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite |
| png | 0.18.1 | MIT OR Apache-2.0 | https://github.com/image-rs/image-png |
| polling | 3.12.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/polling |
| polycool | 0.4.0 | MIT OR Apache-2.0 | https://github.com/linebender/kurbo |
| profiling | 1.0.18 | MIT OR Apache-2.0 | https://github.com/aclysma/profiling |
| pxfm | 0.1.30 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/raw-window-handle |
| read-fonts | 0.46.0 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| rustix | 0.38.44 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard |
| self_cell | 1.3.0 | Apache-2.0 OR GPL-2.0-only | https://github.com/Voultapher/self_cell |
| serde | 1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | https://github.com/serde-rs/json |
| simd-adler32 | 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 |
| skrifa | 0.49.0 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| slab | 0.4.12 | MIT | https://github.com/tokio-rs/slab |
| smallvec | 1.16.6 | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec |
| smol_str | 0.2.2 | MIT OR Apache-2.0 | https://github.com/rust-analyzer/smol_str |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 | https://github.com/nvzqz/static-assertions-rs |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| tracing | 0.1.44 | MIT | https://github.com/tokio-rs/tracing |
| tracing-core | 0.1.36 | MIT | https://github.com/tokio-rs/tracing |
| unicode-general-category | 1.1.0 | Apache-2.0 | https://github.com/yeslogic/unicode-general-category |
| unicode-properties | 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/unicode-rs/unicode-properties |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation |
| uuid | 1.29.3 | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid |
| vello_common | 0.4.0 | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| vello_cpu | 0.4.0 | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| web-time | 1.1.0 | MIT OR Apache-2.0 | https://github.com/daxpedda/web-time |
| winit | 0.30.13 | Apache-2.0 | https://github.com/rust-windowing/winit |
| x11-dl | 2.21.0 | MIT | https://github.com/AltF02/x11-rs.git |
| x11rb | 0.13.2 | MIT OR Apache-2.0 | https://github.com/psychon/x11rb |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 | https://github.com/psychon/x11rb |
| xkbcommon-dl | 0.4.2 | MIT | https://github.com/rust-windowing/xkbcommon-dl |
| xkeysym | 0.2.1 | MIT OR Apache-2.0 OR Zlib | https://github.com/notgull/xkeysym |
| yoke | 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerocopy | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy |
| zerofrom | 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zmij | 1.0.23 | MIT | https://github.com/dtolnay/zmij |
| zune-core | 0.5.4 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg |

Used only while building, including procedural macros (25):

| crate | version | licence field | source |
|---|---|---|---|
| autocfg | 1.5.1 | Apache-2.0 OR MIT | https://github.com/cuviper/autocfg |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| cc | 1.13.0 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs |
| cfg_aliases | 0.2.2 | MIT | https://github.com/katharostech/cfg_aliases |
| document-features | 0.2.12 | MIT OR Apache-2.0 | https://github.com/slint-ui/document-features |
| fearless_simd_macros | 0.1.0 | Apache-2.0 OR MIT | https://github.com/linebender/fearless_simd |
| find-msvc-tools | 0.1.17 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs |
| gl_generator | 0.14.0 | Apache-2.0 | https://github.com/brendanzab/gl-rs/ |
| khronos_api | 3.1.0 | Apache-2.0 | https://github.com/brendanzab/gl-rs/ |
| litrs | 1.1.0 | MIT OR Apache-2.0 | https://github.com/LukasKalbertodt/litrs |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/pkg-config-rs |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| quote | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| shlex | 2.0.1 | MIT OR Apache-2.0 | https://github.com/comex/rust-shlex |
| syn | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| syn | 3.0.10 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| synstructure | 0.14.0 | MIT | https://github.com/mystor/synstructure |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| version_check | 0.9.5 | MIT/Apache-2.0 | https://github.com/SergioBenitez/version_check |
| xml-rs | 0.8.29 | MIT | https://github.com/kornelski/xml-rs |
| yoke-derive | 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
