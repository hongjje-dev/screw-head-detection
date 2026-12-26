//! 화면에 쓸 그림을 받아 텍스처로 보관한다.
//! 따로 도는 스레드가 그림을 받아 풀고, 카메라 화면이 바뀌면 다시 그리게 한다.

use super::frame_log;
use super::loader::{self, Cache, State};
use super::{Backend, View};
use crate::store::Py;
use eframe::egui;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

const WATCH_EVERY: Duration = Duration::from_millis(8);

type Pic = egui::TextureHandle;

struct Arrival {
    path: String,
    ticket: u64,
    pic: Option<(Pic, usize)>,
}

struct Shared {
    queue: Mutex<VecDeque<loader::Request>>,
    wake: Condvar,
    cam: Mutex<Option<(View, Option<egui::ColorImage>)>>,
    cam_wanted: AtomicBool,
    cam_gap_ms: AtomicU32,
    stop: AtomicBool,
}

struct Remote {
    shared: Arc<Shared>,
    rx: mpsc::Receiver<Arrival>,
}

#[derive(Default)]
pub struct Textures {
    cache: Cache<Pic>,
    camera: Option<(View, Option<Pic>)>,
    camera_used: bool,
    remote: Option<Remote>,
}

pub fn to_color_image(img: &crate::cv::Image) -> egui::ColorImage {
    let n = img.w.saturating_mul(img.h);
    let mut px: Vec<egui::Color32> = img.bgr.chunks_exact(3).take(n).map(|p| egui::Color32::from_rgb(p[2], p[1], p[0])).collect();
    px.resize(n, egui::Color32::BLACK);
    egui::ColorImage::new([img.w, img.h], px)
}

pub fn drawn_hook(p: &egui::Painter, rect: egui::Rect, mark: Option<&crate::camera::DrawMark>) {
    let Some(m) = mark.filter(|m| m.pending()).cloned() else { return };
    let cb = eframe::egui_glow::CallbackFn::new(move |_info, painter| {
        if m.pending() {
            use eframe::glow::HasContext;
            unsafe { painter.gl().finish() };
            m.done();
        }
    });
    p.ctx().debug_painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
}

pub fn decode(bytes: &[u8]) -> Option<egui::ColorImage> {
    match image::load_from_memory(bytes) {
        Ok(im) => {
            let im = im.to_rgb8();
            let (w, h) = im.dimensions();
            Some(egui::ColorImage::from_rgb([w as usize, h as usize], im.as_raw()))
        }
        Err(_) => crate::camera::decode_photo(bytes).filter(|im| im.w > 0 && im.h > 0).map(|im| to_color_image(&im)),
    }
}

fn fetch(ctx: &egui::Context, backend: &dyn Backend, path: &str) -> Option<(Pic, usize)> {
    let ci = decode(&backend.bytes(path)?)?;
    let bytes = ci.width().saturating_mul(ci.height()).saturating_mul(4);
    Some((ctx.load_texture(path, ci, egui::TextureOptions::LINEAR), bytes))
}

fn load_loop(shared: &Shared, backend: &dyn Backend, ctx: &egui::Context, tx: &mpsc::Sender<Arrival>) {
    loop {
        let req = {
            let mut q = lock(&shared.queue);
            loop {
                if shared.stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(r) = q.pop_front() {
                    break r;
                }
                q = shared.wake.wait_timeout(q, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
            }
        };
        let pic = catch_unwind(AssertUnwindSafe(|| fetch(ctx, backend, &req.path))).unwrap_or(None);
        if tx.send(Arrival { path: req.path, ticket: req.ticket, pic }).is_err() {
            return;
        }
        frame_log::changed();
        ctx.request_repaint();
    }
}

fn watch_loop(shared: &Shared, backend: &dyn Backend, ctx: &egui::Context) {
    let t0 = Instant::now();
    let mut w = loader::Watch::default();
    let mut last: Option<Arc<Py>> = None;
    while !shared.stop.load(Ordering::SeqCst) {
        let step = catch_unwind(AssertUnwindSafe(|| {
            let v = backend.view();
            let wanted = shared.cam_wanted.load(Ordering::SeqCst);
            let gap = shared.cam_gap_ms.load(Ordering::SeqCst) as f64;
            let (next, step) = loader::watch(&w, v.k, wanted, gap, t0.elapsed().as_secs_f64() * 1000.0);
            if step.new_picture {
                let ci = v.img.as_deref().map(to_color_image);
                *lock(&shared.cam) = Some((v, ci));
                frame_log::changed();
                ctx.request_repaint();
            }
            if step.look_state {
                let st = backend.state();
                if !last.as_ref().is_some_and(|a| Arc::ptr_eq(a, &st) || loader::same_state(a, &st)) {
                    frame_log::changed();
                    ctx.request_repaint();
                }
                last = Some(st);
            }
            next
        }));
        match step {
            Ok(next) => {
                w = next;
                std::thread::sleep(WATCH_EVERY);
            }
            Err(_) => std::thread::sleep(Duration::from_secs(1)),
        }
    }
}

impl Textures {
    pub fn threaded(backend: Arc<dyn Backend>, ctx: &egui::Context) -> Textures {
        let shared = Arc::new(Shared { queue: Mutex::new(VecDeque::new()), wake: Condvar::new(), cam: Mutex::new(None), cam_wanted: AtomicBool::new(false), cam_gap_ms: AtomicU32::new(0), stop: AtomicBool::new(false) });
        let (tx, rx) = mpsc::channel();
        let (s1, b1, c1) = (shared.clone(), backend.clone(), ctx.clone());
        let loader = std::thread::Builder::new().name("pictures".into()).spawn(move || load_loop(&s1, b1.as_ref(), &c1, &tx));
        let (s2, c2) = (shared.clone(), ctx.clone());
        let watcher = std::thread::Builder::new().name("watch".into()).spawn(move || watch_loop(&s2, backend.as_ref(), &c2));
        if loader.is_err() || watcher.is_err() {
            shared.stop.store(true, Ordering::SeqCst);
            shared.wake.notify_all();
            return Textures::default();
        }
        let mut t = Textures::default();
        t.remote = Some(Remote { shared, rx });
        t
    }

    pub fn is_threaded(&self) -> bool {
        self.remote.is_some()
    }

    pub fn begin_frame(&mut self) {
        if let Some(r) = &self.remote {
            for a in r.rx.try_iter() {
                let (pic, bytes) = match a.pic {
                    Some((p, b)) => (Some(p), b),
                    None => (None, 0),
                };
                self.cache = loader::arrive(std::mem::take(&mut self.cache), &a.path, a.ticket, pic, bytes).0;
            }
            r.shared.cam_wanted.store(self.camera_used, Ordering::SeqCst);
        }
        self.camera_used = false;
        let (c, gone) = loader::next_frame(std::mem::take(&mut self.cache), loader::LIMITS);
        self.cache = c;
        for p in &gone {
            self.unqueue(p);
        }
    }

    fn unqueue(&self, path: &str) {
        if let Some(r) = &self.remote {
            lock(&r.shared.queue).retain(|q| q.path != path);
        }
    }

    fn send(&mut self, ctx: &egui::Context, backend: &dyn Backend, req: Option<loader::Request>) {
        let Some(req) = req else { return };
        match &self.remote {
            Some(r) => {
                lock(&r.shared.queue).push_back(req);
                r.shared.wake.notify_one();
            }
            None => {
                let (pic, bytes) = match fetch(ctx, backend, &req.path) {
                    Some((p, b)) => (Some(p), b),
                    None => (None, 0),
                };
                self.cache = loader::arrive(std::mem::take(&mut self.cache), &req.path, req.ticket, pic, bytes).0;
            }
        }
    }

    pub fn get(&mut self, ctx: &egui::Context, backend: &dyn Backend, path: &str) -> Option<Pic> {
        let (c, req) = loader::want(std::mem::take(&mut self.cache), path);
        self.cache = c;
        self.send(ctx, backend, req);
        loader::pic(&self.cache, path).cloned()
    }

    pub fn peek(&mut self, path: &str) -> Option<Pic> {
        if loader::state(&self.cache, path) == State::NotAsked {
            return None;
        }
        self.cache = loader::want(std::mem::take(&mut self.cache), path).0;
        loader::pic(&self.cache, path).cloned()
    }

    pub fn state(&self, path: &str) -> State {
        loader::state(&self.cache, path)
    }

    pub fn refresh(&mut self, ctx: &egui::Context, backend: &dyn Backend, path: &str) {
        let (c, req) = loader::refresh(std::mem::take(&mut self.cache), path);
        self.cache = c;
        self.send(ctx, backend, req);
    }

    pub fn arrived(&self, path: &str) -> u64 {
        loader::arrived(&self.cache, path)
    }

    pub fn forget(&mut self, path: &str) {
        self.cache = loader::forget(std::mem::take(&mut self.cache), path);
        self.unqueue(path);
    }

    pub fn held(&self) -> (usize, usize) {
        (self.cache.map.len(), self.cache.map.values().fold(0usize, |a, e| a.saturating_add(e.bytes)))
    }

    pub fn camera(&mut self, ctx: &egui::Context, backend: &dyn Backend) -> (View, Option<Pic>) {
        self.camera_every(ctx, backend, 0)
    }

    pub fn camera_every(&mut self, ctx: &egui::Context, backend: &dyn Backend, gap_ms: u32) -> (View, Option<Pic>) {
        self.camera_used = true;
        let fresh = match &self.remote {
            Some(r) => {
                r.shared.cam_gap_ms.store(gap_ms, Ordering::SeqCst);
                r.shared.cam_wanted.store(true, Ordering::SeqCst);
                lock(&r.shared.cam).take()
            }
            None => {
                let v = backend.view();
                let same = self.camera.as_ref().is_some_and(|(old, _)| old.k == v.k);
                (!same).then(|| {
                    let ci = v.img.as_deref().map(to_color_image);
                    (v, ci)
                })
            }
        };
        if let Some((v, ci)) = fresh {
            let old = self.camera.take().and_then(|(_, t)| t);
            let tex = ci.map(|ci| match old {
                Some(mut t) => {
                    t.set(ci, egui::TextureOptions::LINEAR);
                    t
                }
                None => ctx.load_texture("camera", ci, egui::TextureOptions::LINEAR),
            });
            self.camera = Some((v, tex));
        }
        self.camera.clone().unwrap_or_default()
    }
}

impl Drop for Textures {
    fn drop(&mut self) {
        if let Some(r) = &self.remote {
            r.shared.stop.store(true, Ordering::SeqCst);
            r.shared.wake.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::Action;
    use std::sync::atomic::AtomicUsize;

    struct Slow {
        jpg: Vec<u8>,
        wait: Duration,
        calls: AtomicUsize,
        k: AtomicUsize,
        img: Arc<crate::cv::Image>,
    }

    fn slow(wait_ms: u64) -> Arc<Slow> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        let jpg = std::fs::read(dir.join("angle_자름_63.jpg")).unwrap();
        let img = Arc::new(crate::cv::Image { w: 2, h: 1, bgr: vec![1, 2, 3, 40, 50, 60] });
        Arc::new(Slow { jpg, wait: Duration::from_millis(wait_ms), calls: AtomicUsize::new(0), k: AtomicUsize::new(1), img })
    }

    impl Backend for Slow {
        fn state(&self) -> Arc<Py> {
            Arc::new(Py::Null)
        }
        fn act(&self, _: &Action) -> Py {
            Py::Null
        }
        fn bytes(&self, path: &str) -> Option<Vec<u8>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.wait);
            match path {
                "/none" => None,
                "/broken" => Some(b"not a picture".to_vec()),
                "/panic" => panic!("시험: 받다가 죽는다"),
                _ => Some(self.jpg.clone()),
            }
        }
        fn view(&self) -> View {
            View { img: Some(self.img.clone()), k: self.k.load(Ordering::SeqCst) as u64, shapes: Arc::new(vec![]), mark: None }
        }
    }

    fn wait_for(t: &mut Textures, path: &str) -> State {
        let t0 = Instant::now();
        while t.state(path) == State::Loading && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
            t.begin_frame();
        }
        t.state(path)
    }

    #[test]
    fn bgr_becomes_rgb_and_short_data_is_padded() {
        let ci = to_color_image(&crate::cv::Image { w: 2, h: 1, bgr: vec![1, 2, 3, 40, 50, 60] });
        assert_eq!([ci.width(), ci.height()], [2, 1]);
        assert_eq!(ci.pixels(), vec![egui::Color32::from_rgb(3, 2, 1), egui::Color32::from_rgb(60, 50, 40)]);
        let ci = to_color_image(&crate::cv::Image { w: 2, h: 2, bgr: vec![9, 9, 9] });
        assert_eq!(ci.pixels().len(), 4);
        assert_eq!(ci.pixels()[3], egui::Color32::BLACK);
        assert_eq!(to_color_image(&crate::cv::Image { w: 0, h: 0, bgr: vec![] }).pixels().len(), 0);
    }

    #[test]
    fn decode_reads_jpeg_and_png_and_refuses_the_rest() {
        let b = slow(0);
        let ci = decode(&b.jpg).unwrap();
        assert!(ci.width() > 8 && ci.height() > 8);
        assert_eq!(ci.pixels().len(), ci.width() * ci.height());
        let png = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/angle_자름_42.png")).unwrap();
        let ci = decode(&png).unwrap();
        assert!(ci.width() > 1 && ci.height() > 1);
        assert!(decode(b"not a picture").is_none());
        assert!(decode(&[]).is_none());
        assert!(decode(&b.jpg[..3]).is_none());
        assert!(decode(&png[..20]).is_none());
        let jpg_whole = decode(&b.jpg).map(|c| [c.width(), c.height()]);
        assert!(jpg_whole.is_some());
        assert_eq!(decode(&b.jpg[..b.jpg.len() / 2]).map(|c| [c.width(), c.height()]), jpg_whole);
        assert!(decode(&png[..png.len() / 2]).is_none());
    }

    #[test]
    fn inline_gets_the_picture_in_the_same_call() {
        let ctx = egui::Context::default();
        let b = slow(0);
        let mut t = Textures::default();
        assert!(!t.is_threaded());
        assert_eq!(t.state("/a"), State::NotAsked);
        assert!(t.get(&ctx, b.as_ref(), "/a").is_some());
        assert_eq!(t.state("/a"), State::Ready);
        assert!(t.get(&ctx, b.as_ref(), "/a").is_some());
        assert_eq!(b.calls.load(Ordering::SeqCst), 1, "두 번째는 들고 있는 것을 준다");
        assert!(t.get(&ctx, b.as_ref(), "/none").is_none());
        assert_eq!(t.state("/none"), State::Missing);
        assert!(t.get(&ctx, b.as_ref(), "/broken").is_none());
        assert_eq!(t.state("/broken"), State::Missing);
        t.forget("/a");
        assert_eq!(t.state("/a"), State::NotAsked);
        assert!(t.peek("/a").is_none(), "peek 은 받기 시작하지 않는다");
        assert_eq!(b.calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn threaded_get_does_not_wait_for_the_picture() {
        let ctx = egui::Context::default();
        let b = slow(150);
        let mut t = Textures::threaded(b.clone(), &ctx);
        assert!(t.is_threaded());
        t.begin_frame();
        let t0 = Instant::now();
        assert!(t.get(&ctx, b.as_ref(), "/a").is_none());
        let took = t0.elapsed();
        assert!(took < Duration::from_millis(50), "get 이 받기를 기다렸다: {took:?}");
        assert_eq!(t.state("/a"), State::Loading);
        assert_eq!(wait_for(&mut t, "/a"), State::Ready);
        assert!(t0.elapsed() >= Duration::from_millis(150));
        let pic = t.get(&ctx, b.as_ref(), "/a").unwrap();
        assert!(pic.resolution()[0] > 8);
        assert_eq!(t.arrived("/a"), 1);
        assert_eq!(t.held().0, 1);
        assert!(t.held().1 >= pic.resolution()[0] * pic.resolution()[1] * 4);
    }

    #[test]
    fn threaded_missing_broken_and_a_dying_fetch_all_end_as_missing() {
        let ctx = egui::Context::default();
        let b = slow(0);
        let mut t = Textures::threaded(b.clone(), &ctx);
        for p in ["/none", "/broken", "/panic"] {
            assert!(t.get(&ctx, b.as_ref(), p).is_none());
        }
        for p in ["/none", "/broken", "/panic"] {
            assert_eq!(wait_for(&mut t, p), State::Missing, "{p}");
        }
        assert!(t.get(&ctx, b.as_ref(), "/a").is_none());
        assert_eq!(wait_for(&mut t, "/a"), State::Ready);
    }

    #[test]
    fn refresh_keeps_showing_the_old_picture() {
        let ctx = egui::Context::default();
        let b = slow(60);
        let mut t = Textures::threaded(b.clone(), &ctx);
        t.get(&ctx, b.as_ref(), "/cam");
        assert_eq!(wait_for(&mut t, "/cam"), State::Ready);
        let old = t.get(&ctx, b.as_ref(), "/cam").unwrap();
        t.refresh(&ctx, b.as_ref(), "/cam");
        assert_eq!(t.state("/cam"), State::Loading);
        assert_eq!(t.get(&ctx, b.as_ref(), "/cam").map(|p| p.id()), Some(old.id()), "새 그림이 올 때까지 앞 그림");
        assert_eq!(wait_for(&mut t, "/cam"), State::Ready);
        assert_eq!(t.arrived("/cam"), 2);
        assert_ne!(t.get(&ctx, b.as_ref(), "/cam").map(|p| p.id()), Some(old.id()));
    }

    #[test]
    fn forgotten_requests_leave_the_queue() {
        let ctx = egui::Context::default();
        let b = slow(80);
        let mut t = Textures::threaded(b.clone(), &ctx);
        for p in ["/1", "/2", "/3"] {
            t.get(&ctx, b.as_ref(), p);
        }
        std::thread::sleep(Duration::from_millis(20));
        t.forget("/2");
        t.forget("/3");
        assert_eq!(wait_for(&mut t, "/1"), State::Ready);
        std::thread::sleep(Duration::from_millis(120));
        t.begin_frame();
        assert_eq!(b.calls.load(Ordering::SeqCst), 1, "놓은 주소는 받지 않는다");
        assert_eq!(t.state("/2"), State::NotAsked);
    }

    #[test]
    fn camera_inline_uploads_only_when_the_number_changes() {
        let ctx = egui::Context::default();
        let b = slow(0);
        let mut t = Textures::default();
        let (v, tex) = t.camera(&ctx, b.as_ref());
        assert_eq!(v.k, 1);
        let id = tex.unwrap().id();
        let (_, tex) = t.camera(&ctx, b.as_ref());
        assert_eq!(tex.unwrap().id(), id);
        b.k.store(2, Ordering::SeqCst);
        let (v, tex) = t.camera(&ctx, b.as_ref());
        assert_eq!((v.k, tex.unwrap().id()), (2, id), "같은 텍스처에 새 그림을 올린다");
    }

    #[test]
    fn camera_threaded_arrives_from_the_watcher() {
        let ctx = egui::Context::default();
        let b = slow(0);
        let mut t = Textures::threaded(b.clone(), &ctx);
        t.begin_frame();
        let t0 = Instant::now();
        let mut got = t.camera(&ctx, b.as_ref());
        while got.1.is_none() && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
            t.begin_frame();
            got = t.camera(&ctx, b.as_ref());
        }
        assert_eq!(got.0.k, 1);
        assert_eq!(got.1.as_ref().map(|p| p.resolution()), Some([2, 1]));
        b.k.store(5, Ordering::SeqCst);
        let t0 = Instant::now();
        while got.0.k != 5 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
            t.begin_frame();
            got = t.camera(&ctx, b.as_ref());
        }
        assert_eq!(got.0.k, 5);
    }

    #[test]
    fn camera_every_keeps_the_picture_for_the_gap() {
        let ctx = egui::Context::default();
        let b = slow(0);
        let mut t = Textures::threaded(b.clone(), &ctx);
        t.begin_frame();
        let t0 = Instant::now();
        let mut got = t.camera_every(&ctx, b.as_ref(), 1000);
        while got.1.is_none() && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
            t.begin_frame();
            got = t.camera_every(&ctx, b.as_ref(), 1000);
        }
        assert_eq!(got.0.k, 1, "처음 그림은 바로 온다");
        let t1 = Instant::now();
        let mut k = 1;
        while t1.elapsed() < Duration::from_millis(400) {
            k += 1;
            b.k.store(k, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            t.begin_frame();
            got = t.camera_every(&ctx, b.as_ref(), 1000);
            assert_eq!(got.0.k, 1, "1초가 지나지 않았는데 그림이 바뀌었다");
        }
        while got.0.k == 1 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
            t.begin_frame();
            got = t.camera_every(&ctx, b.as_ref(), 1000);
        }
        assert_eq!(got.0.k as usize, k, "그 사이 지나간 그림이 아니라 지금 그림");
        assert!(t0.elapsed() >= Duration::from_millis(1000), "{:?}", t0.elapsed());
        b.k.store(k + 1, Ordering::SeqCst);
        let t2 = Instant::now();
        while got.0.k as usize != k + 1 && t2.elapsed() < Duration::from_millis(600) {
            std::thread::sleep(Duration::from_millis(2));
            t.begin_frame();
            got = t.camera(&ctx, b.as_ref());
        }
        assert_eq!(got.0.k as usize, k + 1, "사이 0 이면 기다리지 않는다");
    }

    struct Aging {
        looks: AtomicUsize,
        mode: Mutex<&'static str>,
    }

    impl Backend for Aging {
        fn state(&self) -> Arc<Py> {
            let n = self.looks.fetch_add(1, Ordering::SeqCst);
            let mode = *lock(&self.mode);
            Arc::new(crate::store::loads(&format!(r#"{{"mode": "{mode}", "result": {{"id": "a"}}, "result_age": {n}.3, "stale": false}}"#)).unwrap())
        }
        fn act(&self, _: &Action) -> Py {
            Py::Null
        }
        fn bytes(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn view(&self) -> View {
            View { img: None, k: 1, shapes: Arc::new(vec![]), mark: None }
        }
    }

    #[test]
    fn watcher_asks_for_a_repaint_only_when_the_screen_would_change() {
        let ctx = egui::Context::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let a2 = asked.clone();
        ctx.set_repaint_observer(move |_| {
            a2.fetch_add(1, Ordering::SeqCst);
        });
        let b = Arc::new(Aging { looks: AtomicUsize::new(0), mode: Mutex::new("capture") });
        let t = Textures::threaded(b.clone(), &ctx);
        assert!(t.is_threaded());
        let t0 = Instant::now();
        while b.looks.load(Ordering::SeqCst) < 5 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(b.looks.load(Ordering::SeqCst) >= 5, "상태를 보지 않았다");
        assert_eq!(asked.load(Ordering::SeqCst), 1, "처음 본 상태로 한 번만 다시 그린다 (result_age 만 다른 것은 같은 화면)");
        *lock(&b.mode) = "live";
        let t1 = Instant::now();
        while asked.load(Ordering::SeqCst) < 2 && t1.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(asked.load(Ordering::SeqCst), 2, "모드가 바뀌었는데 다시 그리지 않았다");
    }

    #[test]
    fn a_poisoned_lock_is_still_usable() {
        let m = Arc::new(Mutex::new(3));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("시험: 잠금을 쥔 채 죽는다");
        })
        .join();
        assert!(m.is_poisoned());
        *lock(&m) += 1;
        assert_eq!(*lock(&m), 4);
    }
}
