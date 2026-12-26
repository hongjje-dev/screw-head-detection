//! 창의 크기와 전체 화면.
//! X11 로 화면 크기와 창 상태를 읽고, 전체 화면을 켜거나 끄라고 요청한다(F11).

use raw_window_handle::RawWindowHandle;
use std::time::{Duration, Instant};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, MapState, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_fills_the_screen_unless_a_size_is_given() {
        assert_eq!(window_mode(None, None), WindowMode::Fill);
        assert_eq!(window_mode(Some("1920"), Some("1080")), WindowMode::Fixed(1920.0, 1080.0));
        assert_eq!(window_mode(Some("1280"), Some("800")), WindowMode::Fixed(1280.0, 800.0));
        assert_eq!(window_mode(Some("640.5"), Some("480")), WindowMode::Fixed(640.5, 480.0));
    }

    #[test]
    fn one_given_size_keeps_the_old_default_for_the_other() {
        assert_eq!(window_mode(Some("800"), None), WindowMode::Fixed(800.0, 1080.0));
        assert_eq!(window_mode(None, Some("600")), WindowMode::Fixed(1920.0, 600.0));
        assert_eq!(window_mode(Some("넓게"), Some("600")), WindowMode::Fixed(1920.0, 600.0));
        assert_eq!(window_mode(Some(""), None), WindowMode::Fixed(1920.0, 1080.0));
        assert_eq!(window_mode(Some("abc"), Some("")), WindowMode::Fixed(1920.0, 1080.0));
    }

    #[test]
    fn first_size_is_the_given_size_or_the_screen() {
        assert_eq!(first_size(WindowMode::Fixed(1920.0, 1080.0), Some((320, 200))), [1920.0, 1080.0]);
        assert_eq!(first_size(WindowMode::Fixed(1280.0, 800.0), None), [1280.0, 800.0]);
        assert_eq!(first_size(WindowMode::Fill, Some((320, 200))), [320.0, 200.0]);
        assert_eq!(first_size(WindowMode::Fill, Some((1366, 768))), [1366.0, 768.0]);
        assert_eq!(first_size(WindowMode::Fill, None), [1920.0, 1080.0]);
        assert_eq!(first_size(WindowMode::Fill, Some((0, 0))), [1.0, 1.0]);
    }

    #[test]
    fn follows_only_when_filling() {
        assert!(follows(WindowMode::Fill));
        assert!(!follows(WindowMode::Fixed(1920.0, 1080.0)));
    }

    #[test]
    fn asks_until_the_window_is_fullscreen() {
        assert_eq!(ask(Seen { mapped: false, fullscreen: false }, Want::Full), Ask::Property);
        assert_eq!(ask(Seen { mapped: true, fullscreen: false }, Want::Full), Ask::Message);
        assert_eq!(ask(Seen { mapped: true, fullscreen: true }, Want::Full), Ask::Nothing);
        assert_eq!(ask(Seen { mapped: false, fullscreen: true }, Want::Full), Ask::Nothing);
    }

    #[test]
    fn in_window_mode_only_takes_full_screen_away() {
        assert_eq!(ask(Seen { mapped: true, fullscreen: true }, Want::Window), Ask::Remove);
        assert_eq!(ask(Seen { mapped: true, fullscreen: false }, Want::Window), Ask::Nothing);
        assert_eq!(ask(Seen { mapped: false, fullscreen: true }, Want::Window), Ask::Nothing);
        assert_eq!(ask(Seen { mapped: false, fullscreen: false }, Want::Window), Ask::Nothing);
    }

    #[test]
    fn f11_flips_only_a_window_that_the_follower_looks_after() {
        assert_eq!(on_f11(true, Want::Full), Some(Want::Window));
        assert_eq!(on_f11(true, Want::Window), Some(Want::Full));
        assert_eq!(on_f11(false, Want::Full), None);
        assert_eq!(on_f11(false, Want::Window), None);
    }

    #[test]
    fn every_start_is_full_screen() {
        assert_eq!(Want::default(), Want::Full);
        let f = Follower::none();
        assert_eq!(f.want(), Want::Full);
        assert!(!f.live(), "정한 크기의 창의 껍데기는 X 서버에 잇지 않는다: F11 이 아무 일도 하지 않는다");
        assert_eq!(on_f11(f.live(), f.want()), None);
    }

    #[test]
    fn window_is_three_quarters_of_the_screen_in_the_middle() {
        assert_eq!(window_rect(Some((3440, 1440))), ([2580.0, 1080.0], [425.0, 163.0]));
        assert_eq!(window_rect(Some((1920, 1080))), ([1440.0, 810.0], [235.0, 118.0]));
        assert_eq!(window_rect(Some((1280, 800))), ([1024.0, 640.0], [123.0, 63.0]));
        assert_eq!(window_rect(Some((1366, 768))), ([1025.0, 640.0], [165.0, 47.0]));
        assert_eq!(window_rect(Some((1024, 768))), ([1014.0, 640.0], [0.0, 47.0]));
        assert_eq!(window_rect(Some((1024, 600))), ([1014.0, 566.0], [0.0, 0.0]));
        assert_eq!(window_rect(Some((320, 200))), ([310.0, 166.0], [0.0, 0.0]));
        for (rw, rh) in [(3440, 1440), (1920, 1080), (1366, 768), (1280, 800), (1024, 768), (1024, 600), (800, 600), (320, 200)] {
            let ([w, h], [x, y]) = window_rect(Some((rw, rh)));
            assert!(x + w + FRAME.0 as f32 <= rw as f32 && y + h + FRAME.1 as f32 <= rh as f32, "{rw}x{rh}: 테두리까지 화면 안");
        }
        assert_eq!(window_rect(None), ([1440.0, 810.0], [235.0, 118.0]));
        assert_eq!(window_rect(Some((0, 0))), ([1.0, 1.0], [0.0, 0.0]));
    }

    #[test]
    fn places_the_window_once_when_full_screen_has_gone() {
        assert!(place_now(Want::Window, Some(true), false));
        assert!(!place_now(Want::Window, Some(true), true));
        assert!(!place_now(Want::Window, Some(false), false));
        assert!(!place_now(Want::Window, None, false));
        assert!(!place_now(Want::Full, Some(true), false));
        assert!(!place_now(Want::Full, Some(false), false));
    }

    #[test]
    fn looks_every_half_second() {
        let t = Instant::now();
        let every = Duration::from_millis(500);
        assert!(due(None, t, every), "처음에는 바로 본다");
        assert!(!due(Some(t), t, every));
        assert!(!due(Some(t), t + Duration::from_millis(499), every));
        assert!(due(Some(t), t + Duration::from_millis(500), every), "딱 그 시간이면 본다");
        assert!(due(Some(t), t + Duration::from_secs(3), every));
        assert!(!due(Some(t + Duration::from_secs(1)), t, every));
    }

    #[test]
    fn with_atom_adds_once_and_keeps_the_rest() {
        assert_eq!(with_atom(&[], 7), vec![7]);
        assert_eq!(with_atom(&[3, 5], 7), vec![3, 5, 7]);
        assert_eq!(with_atom(&[3, 7, 5], 7), vec![3, 7, 5], "이미 있으면 그대로");
    }

    #[test]
    fn state_message_adds_or_removes_fullscreen_as_an_application() {
        assert_eq!(state_message(STATE_ADD, 321), [1, 321, 0, 1, 0]);
        assert_eq!(state_message(STATE_REMOVE, 321), [0, 321, 0, 1, 0]);
        assert_eq!((STATE_REMOVE, STATE_ADD), (0, 1));
    }

    #[test]
    fn message_action_follows_what_to_do() {
        assert_eq!(message_action(Ask::Message), Some(STATE_ADD));
        assert_eq!(message_action(Ask::Remove), Some(STATE_REMOVE));
        assert_eq!(message_action(Ask::Nothing), None);
        assert_eq!(message_action(Ask::Property), None, "띄우기 전의 창은 속성에 적는다 (요청을 보내지 않는다)");
    }

    #[test]
    fn window_id_reads_both_x11_handles_only() {
        use raw_window_handle::{WaylandWindowHandle, XcbWindowHandle, XlibWindowHandle};
        assert_eq!(window_id(RawWindowHandle::Xlib(XlibWindowHandle::new(0x3400005))), Some(0x3400005));
        assert_eq!(window_id(RawWindowHandle::Xcb(XcbWindowHandle::new(std::num::NonZeroU32::new(77).unwrap()))), Some(77));
        assert_eq!(window_id(RawWindowHandle::Xlib(XlibWindowHandle::new(0x1_0000_0001))), None);
        assert_eq!(window_id(RawWindowHandle::Xlib(XlibWindowHandle::new(0))), None);
        let mut any = 0u8;
        let surface = std::ptr::NonNull::new(&mut any as *mut u8 as *mut std::ffi::c_void).unwrap();
        assert_eq!(window_id(RawWindowHandle::Wayland(WaylandWindowHandle::new(surface))), None);
    }

    #[test]
    fn change_text_only_when_the_action_or_the_screen_changes() {
        let full = Some((1920, 1080));
        let f = |a| Some((Want::Full, a));
        assert_eq!(change_text(None, Want::Full, Ask::Property, None, Some((320, 200))).as_deref(), Some("띄우기 전의 창에 전체 화면을 적어 둡니다 (화면 320x200)"));
        assert_eq!(change_text(f(Ask::Property), Want::Full, Ask::Nothing, Some((320, 200)), Some((320, 200))).as_deref(), Some("창이 전체 화면입니다 (화면 320x200)"));
        assert_eq!(change_text(f(Ask::Nothing), Want::Full, Ask::Nothing, Some((320, 200)), Some((320, 200))), None, "같은 것은 되풀이해 적지 않는다");
        assert_eq!(change_text(f(Ask::Nothing), Want::Full, Ask::Nothing, Some((320, 200)), full).as_deref(), Some("창이 전체 화면입니다 (화면 1920x1080)"));
        assert_eq!(change_text(f(Ask::Nothing), Want::Full, Ask::Message, full, full).as_deref(), Some("창 관리자에 전체 화면을 청합니다 (화면 1920x1080)"));
        assert_eq!(change_text(f(Ask::Message), Want::Full, Ask::Message, full, full), None);
        assert_eq!(change_text(None, Want::Full, Ask::Message, None, None).as_deref(), Some("창 관리자에 전체 화면을 청합니다 (화면 모름)"));
    }

    #[test]
    fn change_text_in_window_mode() {
        let full = Some((3440, 1440));
        assert_eq!(change_text(Some((Want::Full, Ask::Nothing)), Want::Window, Ask::Remove, full, full).as_deref(), Some("창 관리자에 전체 화면을 풀어 달라고 청합니다 (화면 3440x1440)"));
        assert_eq!(change_text(Some((Want::Window, Ask::Remove)), Want::Window, Ask::Nothing, full, full).as_deref(), Some("창 모드입니다 (F11 로 전체 화면) (화면 3440x1440)"));
        assert_eq!(change_text(Some((Want::Window, Ask::Nothing)), Want::Window, Ask::Nothing, full, full), None);
        assert_eq!(change_text(Some((Want::Window, Ask::Nothing)), Want::Full, Ask::Nothing, full, full).as_deref(), Some("창이 전체 화면입니다 (화면 3440x1440)"));
    }

    #[test]
    fn a_follower_without_a_connection_does_nothing() {
        let mut f = Follower::none();
        assert!(!f.tick(Some(5), Instant::now()));
        assert!(!f.tick(None, Instant::now()));
        assert!(f.last.is_none(), "연결이 없으면 보지도 않는다");
        f.set_want(Want::Window);
        assert_eq!(f.want(), Want::Window);
        assert!(!f.tick(Some(5), Instant::now()));
        assert!(f.last.is_none() && f.was_full.is_none());
        assert_eq!(f.root_size(), None);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WindowMode {
    Fixed(f32, f32),
    Fill,
}

pub fn window_mode(w: Option<&str>, h: Option<&str>) -> WindowMode {
    if w.is_none() && h.is_none() {
        return WindowMode::Fill;
    }
    let num = |v: Option<&str>, default: f32| v.and_then(|v| v.parse().ok()).unwrap_or(default);
    WindowMode::Fixed(num(w, 1920.0), num(h, 1080.0))
}

pub fn first_size(mode: WindowMode, root: Option<(u32, u32)>) -> [f32; 2] {
    match (mode, root) {
        (WindowMode::Fixed(w, h), _) => [w, h],
        (WindowMode::Fill, Some((w, h))) => [w.max(1) as f32, h.max(1) as f32],
        (WindowMode::Fill, None) => [1920.0, 1080.0],
    }
}

pub fn follows(mode: WindowMode) -> bool {
    mode == WindowMode::Fill
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub mapped: bool,
    pub fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ask {
    Nothing,
    Property,
    Message,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Want {
    #[default]
    Full,
    Window,
}

pub fn ask(seen: Seen, want: Want) -> Ask {
    match (want, seen.fullscreen, seen.mapped) {
        (Want::Full, true, _) => Ask::Nothing,
        (Want::Full, false, false) => Ask::Property,
        (Want::Full, false, true) => Ask::Message,
        (Want::Window, true, true) => Ask::Remove,
        (Want::Window, _, _) => Ask::Nothing,
    }
}

pub fn on_f11(live: bool, want: Want) -> Option<Want> {
    if !live {
        return None;
    }
    Some(match want {
        Want::Full => Want::Window,
        Want::Window => Want::Full,
    })
}

pub const FRAME: (u32, u32) = (10, 34);

pub fn window_rect(root: Option<(u32, u32)>) -> ([f32; 2], [f32; 2]) {
    let (rw, rh) = root.unwrap_or((1920, 1080));
    let (rw, rh) = (rw.max(1), rh.max(1));
    let room = |r: u32, frame: u32| r.saturating_sub(frame).max(1);
    let side = |r: u32, frame: u32, least: u32| ((r as f32 * 0.75).round() as u32).max(least).min(room(r, frame));
    let (w, h) = (side(rw, FRAME.0, 1024), side(rh, FRAME.1, 640));
    let corner = |r: u32, inner: u32, frame: u32| (r.saturating_sub(inner + frame) / 2) as f32;
    ([w as f32, h as f32], [corner(rw, w, FRAME.0), corner(rh, h, FRAME.1)])
}

pub fn place_now(want: Want, was_full: Option<bool>, full: bool) -> bool {
    want == Want::Window && was_full == Some(true) && !full
}

pub fn due(last: Option<Instant>, now: Instant, every: Duration) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) >= every)
}

pub fn with_atom(list: &[u32], atom: u32) -> Vec<u32> {
    let mut out = list.to_vec();
    if !out.contains(&atom) {
        out.push(atom);
    }
    out
}

pub const STATE_REMOVE: u32 = 0;
pub const STATE_ADD: u32 = 1;

pub fn state_message(action: u32, atom: u32) -> [u32; 5] {
    [action, atom, 0, 1, 0]
}

pub fn message_action(todo: Ask) -> Option<u32> {
    match todo {
        Ask::Message => Some(STATE_ADD),
        Ask::Remove => Some(STATE_REMOVE),
        Ask::Nothing | Ask::Property => None,
    }
}

pub fn change_text(said: Option<(Want, Ask)>, want: Want, did: Ask, old: Option<(u32, u32)>, size: Option<(u32, u32)>) -> Option<String> {
    if said == Some((want, did)) && old == size {
        return None;
    }
    let screen = size.map_or("모름".to_string(), |(w, h)| format!("{w}x{h}"));
    Some(match (want, did) {
        (Want::Window, Ask::Nothing) => format!("창 모드입니다 (F11 로 전체 화면) (화면 {screen})"),
        (_, Ask::Nothing) => format!("창이 전체 화면입니다 (화면 {screen})"),
        (_, Ask::Property) => format!("띄우기 전의 창에 전체 화면을 적어 둡니다 (화면 {screen})"),
        (_, Ask::Message) => format!("창 관리자에 전체 화면을 청합니다 (화면 {screen})"),
        (_, Ask::Remove) => format!("창 관리자에 전체 화면을 풀어 달라고 청합니다 (화면 {screen})"),
    })
}

pub fn window_id(raw: RawWindowHandle) -> Option<u32> {
    match raw {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok().filter(|id| *id != 0),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

pub const LOOK_EVERY: Duration = Duration::from_millis(500);

struct Link {
    conn: RustConnection,
    root: u32,
    net_wm_state: u32,
    fullscreen: u32,
}

type XResult<T> = Result<T, Box<dyn std::error::Error>>;

impl Link {
    fn open() -> XResult<Link> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots.get(screen).ok_or("화면 번호가 없습니다")?.root;
        let net_wm_state = conn.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom;
        let fullscreen = conn.intern_atom(false, b"_NET_WM_STATE_FULLSCREEN")?.reply()?.atom;
        Ok(Link { conn, root, net_wm_state, fullscreen })
    }

    fn root_size(&self) -> XResult<(u32, u32)> {
        let g = self.conn.get_geometry(self.root)?.reply()?;
        Ok((g.width as u32, g.height as u32))
    }

    fn states(&self, window: u32) -> XResult<Vec<u32>> {
        let p = self.conn.get_property(false, window, self.net_wm_state, AtomEnum::ATOM, 0, 64)?.reply()?;
        Ok(p.value32().map(|v| v.collect()).unwrap_or_default())
    }

    fn follow(&self, window: u32, want: Want) -> XResult<(Ask, bool)> {
        let mapped = self.conn.get_window_attributes(window)?.reply()?.map_state != MapState::UNMAPPED;
        let states = self.states(window)?;
        let fullscreen = states.contains(&self.fullscreen);
        let todo = ask(Seen { mapped, fullscreen }, want);
        if todo == Ask::Property {
            self.conn.change_property32(PropMode::REPLACE, window, self.net_wm_state, AtomEnum::ATOM, &with_atom(&states, self.fullscreen))?.check()?;
        }
        if let Some(action) = message_action(todo) {
            let event = ClientMessageEvent::new(32, window, self.net_wm_state, state_message(action, self.fullscreen));
            self.conn.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event)?.check()?;
        }
        Ok((todo, fullscreen))
    }
}

pub struct Follower {
    link: Option<Link>,
    last: Option<Instant>,
    want: Want,
    said: Option<(Want, Ask)>,
    size: Option<(u32, u32)>,
    was_full: Option<bool>,
}

impl Follower {
    pub fn none() -> Follower {
        Follower { link: None, last: None, want: Want::Full, said: None, size: None, was_full: None }
    }

    pub fn open() -> Follower {
        match Link::open() {
            Ok(link) => Follower { link: Some(link), ..Follower::none() },
            Err(e) => {
                eprintln!("화면 채우기: X 서버에 잇지 못해 창 크기를 따라가지 않습니다: {e}");
                Follower::none()
            }
        }
    }

    pub fn live(&self) -> bool {
        self.link.is_some()
    }

    pub fn want(&self) -> Want {
        self.want
    }

    pub fn set_want(&mut self, want: Want) {
        self.want = want;
        self.last = None;
    }

    pub fn root_size(&self) -> Option<(u32, u32)> {
        self.link.as_ref().and_then(|l| l.root_size().ok())
    }

    pub fn tick(&mut self, window: Option<u32>, now: Instant) -> bool {
        let (Some(link), Some(window)) = (&self.link, window) else { return false };
        if !due(self.last, now, LOOK_EVERY) {
            return false;
        }
        self.last = Some(now);
        match link.follow(window, self.want) {
            Ok((did, full)) => {
                let size = link.root_size().ok();
                if let Some(text) = change_text(self.said, self.want, did, self.size, size) {
                    eprintln!("화면 채우기: {text}");
                }
                let place = place_now(self.want, self.was_full, full);
                self.said = Some((self.want, did));
                self.size = size;
                self.was_full = Some(full);
                place
            }
            Err(e) => {
                eprintln!("화면 채우기: 창 상태를 읽지 못해 그만둡니다: {e}");
                self.link = None;
                false
            }
        }
    }
}
