# Changes to the vendored crates

`Cargo.toml` replaces two crates.io packages with the copies in this folder (`[patch.crates-io]`).
Each copy differs from the published package in one source file. The changed files carry a notice at the top.

| crate | version | licence | changed file | change |
|---|---|---|---|---|
| eframe | 0.38.0 | MIT OR Apache-2.0, used under Apache-2.0 (`eframe/LICENSE-APACHE`) | `eframe/src/native/glow_integration.rs` | the OpenGL API preference is `PreferEgl` instead of `FallbackEgl` |
| glutin | 0.32.3 | Apache-2.0 (`glutin/LICENSE`) | `glutin/src/api/egl/surface.rs` | window surfaces on an EXT platform display are created with `eglCreateWindowSurface` instead of `eglCreatePlatformWindowSurfaceEXT` |

Reason: the Mali driver of the test board gives hardware rendering only through EGL, and the newer surface call failed there with `EGL_BAD_ALLOC`.

Added: `eframe/LICENSE-APACHE` (the published package holds no licence file) and this file.
Left out: `.cargo-ok` and the `Cargo.lock` of each package. Everything else is as published.
