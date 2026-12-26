//! 누른 키 하나를 어느 화면이 받을지 정하는 규칙과 초점 옮기기.

use super::Tab;
use super::inspect::Cmd;
use super::records::view::Mark;
use eframe::egui;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Where {
    pub ask: bool,
    pub ask_on: Option<bool>,
    pub tabbed: bool,
    pub chooser: bool,
    pub folder: bool,
    pub debug: bool,
    pub zoom: bool,
    pub popup: bool,
    pub photo: bool,
    pub register: bool,
    pub drawer: bool,
    pub typing: bool,
    pub bar: bool,
    pub records: bool,
    pub button: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Escape,
    Enter,
    Space,
    Num0,
    Num1,
    Num2,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    N,
    E,
    U,
    D,
    B,
    Tab,
    F11,
    Delete,
    Backspace,
    AltLeft,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKey {
    Less,
    More,
    PageLess,
    PageMore,
    Min,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walk {
    Back,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecKey {
    Move { d: i32, repeat: bool },
    Mark(Mark),
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugKey {
    Current,
    Bench,
    CloseZoom,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Nobody,
    Field,
    Ask(bool),
    Chooser(Nav),
    CloseChooser,
    Folder(Walk),
    CloseRegister,
    CloseDrawer,
    Bar(BarKey),
    Tab(Tab),
    Inspect(Cmd),
    Records(RecKey),
    ClosePhoto,
    Debug(DebugKey),
    Window,
}

pub fn bar_key(key: Key) -> Option<BarKey> {
    match key {
        Key::Left | Key::Down => Some(BarKey::Less),
        Key::Right | Key::Up => Some(BarKey::More),
        Key::PageDown => Some(BarKey::PageLess),
        Key::PageUp => Some(BarKey::PageMore),
        Key::Home => Some(BarKey::Min),
        Key::End => Some(BarKey::Max),
        _ => None,
    }
}

fn nav_key(key: Key, repeat: bool) -> Option<Nav> {
    match key {
        Key::Up => Some(Nav::Up),
        Key::Down => Some(Nav::Down),
        Key::PageUp => Some(Nav::PageUp),
        Key::PageDown => Some(Nav::PageDown),
        Key::Home => Some(Nav::Home),
        Key::End => Some(Nav::End),
        Key::Enter if !repeat => Some(Nav::Open),
        _ => None,
    }
}

pub const F11_FRESH_AFTER: std::time::Duration = std::time::Duration::from_millis(700);

pub fn f11_held(repeat: bool, since_last: Option<std::time::Duration>) -> bool {
    repeat && since_last.is_some_and(|d| d < F11_FRESH_AFTER)
}

pub fn route(w: &Where, key: Key, repeat: bool, combo: bool) -> To {
    if key == Key::F11 {
        return if repeat || combo { To::Nobody } else { To::Window };
    }
    if w.popup && !w.ask {
        return To::Nobody;
    }
    if w.debug && !w.ask && !w.chooser {
        return debug_key(w, key, repeat);
    }
    if key == Key::AltLeft {
        return if w.chooser && w.folder && !w.ask && !repeat { To::Folder(Walk::Back) } else { To::Nobody };
    }
    if combo {
        return To::Nobody;
    }
    if w.photo {
        return if key == Key::Escape { To::ClosePhoto } else { To::Nobody };
    }
    if w.ask {
        return match key {
            Key::Escape if !repeat => To::Ask(false),
            Key::Enter | Key::Space if repeat || w.tabbed => To::Nobody,
            Key::Enter => To::Ask(w.ask_on.unwrap_or(true)),
            Key::Space => w.ask_on.map_or(To::Nobody, To::Ask),
            _ => To::Nobody,
        };
    }
    if w.chooser {
        return match key {
            Key::Escape if !repeat => To::CloseChooser,
            Key::Escape => To::Nobody,
            _ if w.typing => To::Field,
            Key::Enter if w.button => To::Nobody,
            Key::Backspace if w.folder && !repeat => To::Folder(Walk::Up),
            k => nav_key(k, repeat).map_or(To::Nobody, To::Chooser),
        };
    }
    if w.register {
        return match key {
            Key::Escape if !repeat => To::CloseRegister,
            Key::Escape => To::Nobody,
            _ if w.typing => To::Field,
            _ => To::Nobody,
        };
    }
    if w.drawer {
        return match key {
            Key::Escape => To::CloseDrawer,
            k if w.bar => bar_key(k).map_or(To::Nobody, To::Bar),
            _ if w.typing => To::Field,
            _ => To::Nobody,
        };
    }
    if w.typing {
        return To::Field;
    }
    if w.records {
        return match key {
            Key::Up => To::Records(RecKey::Move { d: -1, repeat }),
            Key::Down => To::Records(RecKey::Move { d: 1, repeat }),
            _ if repeat => To::Nobody,
            Key::N => To::Records(RecKey::Mark(Mark::Normal)),
            Key::E => To::Records(RecKey::Mark(Mark::Error)),
            Key::U => To::Records(RecKey::Mark(Mark::None)),
            Key::Delete => To::Records(RecKey::Delete),
            Key::Num1 => To::Tab(Tab::Inspect),
            Key::Num2 => To::Tab(Tab::Records),
            _ => To::Nobody,
        };
    }
    if repeat {
        return To::Nobody;
    }
    match key {
        Key::Num1 => To::Tab(Tab::Inspect),
        Key::Num2 => To::Tab(Tab::Records),
        Key::Space | Key::Enter => To::Inspect(Cmd::Capture),
        Key::Left => To::Inspect(Cmd::Face(-1)),
        Key::Right => To::Inspect(Cmd::Face(1)),
        Key::Num0 => To::Inspect(Cmd::NewUnit),
        Key::Escape => To::Inspect(Cmd::Cancel),
        Key::Delete => To::Inspect(Cmd::DeleteFace),
        _ => To::Nobody,
    }
}

fn debug_key(w: &Where, key: Key, repeat: bool) -> To {
    if w.typing && key != Key::Escape {
        return To::Field;
    }
    if repeat {
        return To::Nobody;
    }
    match key {
        Key::Escape if w.zoom => To::Debug(DebugKey::CloseZoom),
        Key::Escape => To::Debug(DebugKey::Back),
        Key::Space => To::Debug(DebugKey::Current),
        Key::B => To::Debug(DebugKey::Bench),
        _ => To::Nobody,
    }
}

pub fn swallow(w: &Where, key: Key, combo: bool) -> bool {
    matches!(key, Key::Space | Key::Enter) && (w.ask || matches!(route(w, key, false, combo), To::Inspect(Cmd::Capture) | To::Debug(DebugKey::Current)))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    pub typing: bool,
    pub bar: bool,
    pub field: bool,
    pub ask: Option<bool>,
}

pub fn ask_focus<T: PartialEq>(buttons: Option<(T, T)>, focused: Option<T>) -> Option<bool> {
    let ((yes, no), f) = (buttons?, focused?);
    if f == no {
        Some(false)
    } else if f == yes {
        Some(true)
    } else {
        None
    }
}

pub fn focus_for(live: Focus, before: Focus, escape: bool) -> Focus {
    if escape && live == Focus::default() { before } else { live }
}

pub fn esc_keeps_focus(to: To, key: Key) -> bool {
    key == Key::Escape && to == To::Field
}

pub fn ask_wrap(on: Option<bool>) -> Option<bool> {
    on.map(|yes| !yes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub key: Key,
    pub repeat: bool,
    pub combo: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Stay,
    Next,
    Previous,
}

pub fn focus_fix(presses: &[Press], popup: bool) -> Option<Move> {
    let plain = |p: &Press| !p.combo && !p.shift;
    let arrow = presses.iter().any(|p| plain(p) && matches!(p.key, Key::Left | Key::Right | Key::Up | Key::Down));
    if popup {
        return (arrow || tab_closes_popup(presses, popup)).then_some(Move::Stay);
    }
    arrow.then(|| {
        presses.iter().fold(Move::Stay, |m, p| match p.key {
            Key::Tab if plain(p) => Move::Next,
            Key::Tab if p.shift && !p.combo => Move::Previous,
            Key::Escape if plain(p) => Move::Stay,
            _ => m,
        })
    })
}

pub fn tab_closes_popup(presses: &[Press], popup: bool) -> bool {
    popup && presses.iter().any(|p| p.key == Key::Tab && !p.combo)
}

pub fn keep_event(e: &egui::Event, eaten: &[Key]) -> bool {
    !matches!(e, egui::Event::Key { key, pressed: true, repeat, .. } if eaten.contains(&key_of(*key)) || (*repeat && *key == egui::Key::Space))
}

pub fn eat(ctx: &egui::Context, eaten: &[Key]) {
    ctx.input_mut(|i| i.events.retain(|e| keep_event(e, eaten)));
}

pub fn key_of(k: egui::Key) -> Key {
    match k {
        egui::Key::Escape => Key::Escape,
        egui::Key::Enter => Key::Enter,
        egui::Key::Space => Key::Space,
        egui::Key::Num0 => Key::Num0,
        egui::Key::Num1 => Key::Num1,
        egui::Key::Num2 => Key::Num2,
        egui::Key::ArrowLeft => Key::Left,
        egui::Key::ArrowRight => Key::Right,
        egui::Key::ArrowUp => Key::Up,
        egui::Key::ArrowDown => Key::Down,
        egui::Key::Home => Key::Home,
        egui::Key::End => Key::End,
        egui::Key::PageUp => Key::PageUp,
        egui::Key::PageDown => Key::PageDown,
        egui::Key::N => Key::N,
        egui::Key::E => Key::E,
        egui::Key::U => Key::U,
        egui::Key::D => Key::D,
        egui::Key::B => Key::B,
        egui::Key::Tab => Key::Tab,
        egui::Key::F11 => Key::F11,
        egui::Key::Delete => Key::Delete,
        egui::Key::Backspace => Key::Backspace,
        _ => Key::Other,
    }
}

pub fn key_with(k: egui::Key, m: egui::Modifiers) -> Key {
    let only_alt = m.alt && !m.ctrl && !m.command && !m.mac_cmd && !m.shift;
    if k == egui::Key::ArrowLeft && only_alt { Key::AltLeft } else { key_of(k) }
}

pub fn pressed(ctx: &egui::Context) -> Vec<Press> {
    ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Key { key, pressed: true, repeat, modifiers, .. } => {
                    Some(Press { key: key_with(*key, *modifiers), repeat: *repeat, combo: modifiers.ctrl || modifiers.alt || modifiers.command || modifiers.mac_cmd, shift: modifiers.shift })
                }
                _ => None,
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key) -> Press {
        Press { key, repeat: false, combo: false, shift: false }
    }

    #[test]
    fn focus_fix_keeps_the_focus_on_arrow_keys_and_leaves_tab_alone() {
        assert_eq!(focus_fix(&[], false), None);
        assert_eq!(focus_fix(&[press(Key::Tab)], false), None);
        assert_eq!(focus_fix(&[press(Key::Escape), press(Key::Space), press(Key::N)], false), None);
        for k in [Key::Left, Key::Right, Key::Up, Key::Down] {
            assert_eq!(focus_fix(&[press(k)], false), Some(Move::Stay), "{k:?}");
            assert_eq!(focus_fix(&[Press { repeat: true, ..press(k) }], false), Some(Move::Stay), "{k:?} 누르고 있기");
            assert_eq!(focus_fix(&[press(k)], true), Some(Move::Stay), "{k:?}");
            assert_eq!(focus_fix(&[press(Key::Tab), press(k)], true), Some(Move::Stay), "{k:?} + 탭");
            assert_eq!(focus_fix(&[Press { shift: true, ..press(k) }], false), None, "{k:?}");
            assert_eq!(focus_fix(&[Press { combo: true, ..press(k) }], false), None, "{k:?}");
        }
        let back = Press { shift: true, ..press(Key::Tab) };
        assert_eq!(focus_fix(&[press(Key::Tab), press(Key::Down)], false), Some(Move::Next));
        assert_eq!(focus_fix(&[press(Key::Down), press(Key::Tab)], false), Some(Move::Next));
        assert_eq!(focus_fix(&[back, press(Key::Up)], false), Some(Move::Previous));
        assert_eq!(focus_fix(&[press(Key::Tab), back, press(Key::Up)], false), Some(Move::Previous));
        assert_eq!(focus_fix(&[back, press(Key::Tab), press(Key::Up)], false), Some(Move::Next));
        assert_eq!(focus_fix(&[press(Key::Tab), press(Key::Escape), press(Key::Left)], false), Some(Move::Stay));
        assert_eq!(focus_fix(&[press(Key::Escape), press(Key::Tab), press(Key::Left)], false), Some(Move::Next));
        assert_eq!(focus_fix(&[Press { combo: true, ..press(Key::Tab) }, press(Key::Left)], false), Some(Move::Stay));
        assert_eq!(focus_fix(&[Press { combo: true, ..back }, press(Key::Left)], false), Some(Move::Stay));
    }

    #[test]
    fn open_select_keeps_the_focus_and_tab_closes_it() {
        let back = Press { shift: true, ..press(Key::Tab) };
        for p in [press(Key::Tab), back, Press { repeat: true, ..press(Key::Tab) }] {
            assert!(tab_closes_popup(&[p], true), "{p:?}");
            assert!(!tab_closes_popup(&[p], false), "{p:?}: 펼친 칸이 없으면 탭은 초점만 옮긴다");
            assert_eq!(focus_fix(&[p], true), Some(Move::Stay), "{p:?}");
            assert_eq!(focus_fix(&[press(Key::N), p, press(Key::Enter)], true), Some(Move::Stay), "{p:?}");
        }
        let ctrl = Press { combo: true, ..press(Key::Tab) };
        assert!(!tab_closes_popup(&[ctrl], true));
        assert_eq!(focus_fix(&[ctrl], true), None);
        assert_eq!(focus_fix(&[press(Key::Enter), press(Key::Space), press(Key::Escape), press(Key::Home)], true), None);
        assert!(!tab_closes_popup(&[press(Key::Enter), press(Key::Down)], true));
        assert_eq!(focus_fix(&[], true), None);
    }

    #[test]
    fn chooser_enter_on_a_tabbed_button_is_the_buttons() {
        for under in [at(|w| (w.register, w.chooser) = (true, true)), at(|w| (w.debug, w.chooser) = (true, true))] {
            let on_button = Where { button: true, ..under };
            assert_eq!(route(&on_button, Key::Enter, false, false), To::Nobody);
            assert_eq!(route(&on_button, Key::Enter, true, false), To::Nobody);
            assert!(!swallow(&on_button, Key::Enter, false), "엔터는 초점 있는 버튼이 받는다");
            assert_eq!(route(&under, Key::Enter, false, false), To::Chooser(Nav::Open));
            assert_eq!(route(&on_button, Key::Down, false, false), To::Chooser(Nav::Down));
            assert_eq!(route(&on_button, Key::End, false, false), To::Chooser(Nav::End));
            assert_eq!(route(&on_button, Key::Escape, false, false), To::CloseChooser);
            assert_eq!(route(&on_button, Key::Space, false, false), To::Nobody);
            assert_eq!(route(&Where { typing: true, ..under }, Key::Enter, false, false), To::Field);
        }
    }

    fn at(f: impl Fn(&mut Where)) -> Where {
        let mut w = Where::default();
        f(&mut w);
        w
    }

    const ALL: [Key; 22] = [
        Key::Escape,
        Key::Enter,
        Key::Space,
        Key::Num0,
        Key::Num1,
        Key::Num2,
        Key::Left,
        Key::Right,
        Key::Up,
        Key::Down,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::N,
        Key::E,
        Key::U,
        Key::D,
        Key::B,
        Key::Tab,
        Key::Backspace,
        Key::Other,
    ];

    #[test]
    fn inspect_tab_keys() {
        let w = Where::default();
        assert_eq!(route(&w, Key::Space, false, false), To::Inspect(Cmd::Capture));
        assert_eq!(route(&w, Key::Enter, false, false), To::Inspect(Cmd::Capture));
        assert_eq!(route(&w, Key::Left, false, false), To::Inspect(Cmd::Face(-1)));
        assert_eq!(route(&w, Key::Right, false, false), To::Inspect(Cmd::Face(1)));
        assert_eq!(route(&w, Key::Num0, false, false), To::Inspect(Cmd::NewUnit));
        assert_eq!(route(&w, Key::Escape, false, false), To::Inspect(Cmd::Cancel));
        assert_eq!(route(&w, Key::Delete, false, false), To::Inspect(Cmd::DeleteFace));
        assert_eq!(route(&w, Key::Delete, true, false), To::Nobody, "누르고 있어도 한 번만");
        assert_eq!(route(&w, Key::Num2, false, false), To::Tab(Tab::Records));
        assert_eq!(route(&w, Key::Num1, false, false), To::Tab(Tab::Inspect));
        for k in [Key::Up, Key::Down, Key::N, Key::E, Key::U, Key::B, Key::Other, Key::Home] {
            assert_eq!(route(&w, k, false, false), To::Nobody, "{k:?}");
        }
        for k in ALL {
            assert_eq!(route(&w, k, true, false), To::Nobody, "거듭 {k:?}");
            assert_eq!(route(&w, k, false, true), To::Nobody, "조합 {k:?}");
        }
    }

    #[test]
    fn records_tab_keys() {
        let w = at(|w| w.records = true);
        assert_eq!(route(&w, Key::Up, false, false), To::Records(RecKey::Move { d: -1, repeat: false }));
        assert_eq!(route(&w, Key::Down, true, false), To::Records(RecKey::Move { d: 1, repeat: true }), "화살표는 누르고 있어도 줄을 옮긴다");
        assert_eq!(route(&w, Key::N, false, false), To::Records(RecKey::Mark(Mark::Normal)));
        assert_eq!(route(&w, Key::E, false, false), To::Records(RecKey::Mark(Mark::Error)));
        assert_eq!(route(&w, Key::U, false, false), To::Records(RecKey::Mark(Mark::None)));
        assert_eq!(route(&w, Key::Delete, false, false), To::Records(RecKey::Delete));
        assert_eq!(route(&w, Key::Delete, true, false), To::Nobody, "누르고 있어도 한 번만");
        assert_eq!(route(&w, Key::N, true, false), To::Nobody, "표시는 누르고 있어도 한 번만");
        assert_eq!(route(&w, Key::Num1, false, false), To::Tab(Tab::Inspect));
        assert_eq!(route(&w, Key::Num1, true, false), To::Nobody);
        for k in [Key::Space, Key::Enter, Key::Left, Key::Right, Key::Num0, Key::Escape, Key::D, Key::B] {
            assert_eq!(route(&w, k, false, false), To::Nobody, "{k:?}");
        }
    }

    #[test]
    fn d_opens_nothing_anywhere() {
        let w = Where::default();
        assert_eq!(route(&w, Key::D, false, false), To::Nobody);
        assert_eq!(route(&w, Key::Space, false, false), To::Inspect(Cmd::Capture), "같은 화면의 다른 키는 듣는다");
        assert_eq!(route(&w, Key::D, true, false), To::Nobody, "누르고 있는 D");
        assert_eq!(route(&w, Key::D, false, true), To::Nobody, "Ctrl+D, Alt+D");
        assert_eq!(route(&at(|w| w.typing = true), Key::D, false, false), To::Field);
        assert_eq!(route(&at(|w| w.records = true), Key::D, false, false), To::Nobody);
        let overlays = [
            at(|w| w.drawer = true),
            at(|w| w.register = true),
            at(|w| {
                w.register = true;
                w.chooser = true;
            }),
            at(|w| w.ask = true),
            at(|w| {
                w.drawer = true;
                w.bar = true;
            }),
        ];
        for w in overlays {
            assert_eq!(route(&w, Key::D, false, false), To::Nobody, "{w:?}");
            if !w.ask && !w.bar {
                assert_eq!(route(&Where { typing: true, ..w }, Key::D, false, false), To::Field, "{w:?}");
            }
        }
    }

    #[test]
    fn big_photo_takes_all_keys_and_escape_closes_it() {
        let w = at(|w| w.photo = true);
        assert_eq!(route(&w, Key::Escape, false, false), To::ClosePhoto);
        assert_eq!(route(&w, Key::Escape, true, false), To::ClosePhoto, "누르고 있는 Esc 도 닫는다 (자바스크립트가 repeat 를 보기 전이다)");
        for k in ALL {
            if k != Key::Escape {
                assert_eq!(route(&w, k, false, false), To::Nobody, "{k:?}");
                assert_eq!(route(&w, k, true, false), To::Nobody, "{k:?}");
            }
            assert_eq!(route(&w, k, false, true), To::Nobody, "조합 키는 사진을 닫지도 않는다 {k:?}");
        }
        let over = Where { drawer: true, typing: true, bar: true, ..w };
        assert_eq!(route(&over, Key::Escape, false, false), To::ClosePhoto);
        assert_eq!(route(&over, Key::Left, false, false), To::Nobody);
    }

    #[test]
    fn debug_page_keys() {
        let w = at(|w| w.debug = true);
        assert_eq!(route(&w, Key::Space, false, false), To::Debug(DebugKey::Current));
        assert_eq!(route(&w, Key::B, false, false), To::Debug(DebugKey::Bench));
        assert_eq!(route(&w, Key::Escape, false, false), To::Debug(DebugKey::Back));
        for k in [Key::D, Key::Enter, Key::Num0, Key::Num1, Key::Num2, Key::Left, Key::Right, Key::Up, Key::Down, Key::N, Key::E, Key::U, Key::Home, Key::Other] {
            assert_eq!(route(&w, k, false, false), To::Nobody, "{k:?}");
        }
        for k in ALL {
            assert_eq!(route(&w, k, true, false), To::Nobody, "거듭 {k:?}");
        }
        assert_eq!(route(&w, Key::Space, false, true), To::Debug(DebugKey::Current));
        assert_eq!(route(&w, Key::B, false, true), To::Debug(DebugKey::Bench));
        assert_eq!(route(&w, Key::Escape, false, true), To::Debug(DebugKey::Back));
        let over = Where { records: true, drawer: true, register: true, bar: true, ..w };
        assert_eq!(route(&over, Key::Space, false, false), To::Debug(DebugKey::Current));
        assert_eq!(route(&over, Key::Escape, false, false), To::Debug(DebugKey::Back));
        assert_eq!(route(&over, Key::Num2, false, false), To::Nobody);
        assert_eq!(route(&over, Key::Left, false, false), To::Nobody, "아래 서랍의 막대도 움직이지 않는다");
    }

    #[test]
    fn swallow_only_where_the_shortcut_took_space_or_enter() {
        let w = Where::default();
        assert!(swallow(&w, Key::Space, false) && swallow(&w, Key::Enter, false));
        for k in ALL.into_iter().filter(|k| !matches!(k, Key::Space | Key::Enter)) {
            assert!(!swallow(&w, k, false), "{k:?}");
        }
        assert!(!swallow(&w, Key::Space, true));
        let others = [
            at(|w| w.typing = true),
            at(|w| w.records = true),
            at(|w| w.drawer = true),
            at(|w| w.register = true),
            at(|w| {
                w.register = true;
                w.chooser = true;
            }),
        ];
        for w in others {
            assert!(!swallow(&w, Key::Space, false) && !swallow(&w, Key::Enter, false), "{w:?}");
        }
        let d = at(|w| w.debug = true);
        assert!(swallow(&d, Key::Space, false) && swallow(&d, Key::Space, true));
        assert!(!swallow(&d, Key::Enter, false));
        assert!(!swallow(&Where { typing: true, ..d }, Key::Space, false));
        assert!(!swallow(&Where { popup: true, ..d }, Key::Space, false));
        assert!(!swallow(&Where { chooser: true, ..d }, Key::Space, false));
    }

    #[test]
    fn swallow_takes_space_and_enter_from_the_buttons_of_a_confirm_dialog() {
        let asks = [
            at(|w| w.ask = true),
            at(|w| (w.ask, w.ask_on) = (true, Some(false))),
            at(|w| (w.ask, w.ask_on) = (true, Some(true))),
            at(|w| (w.ask, w.tabbed) = (true, true)),
            at(|w| (w.ask, w.records) = (true, true)),
            at(|w| (w.ask, w.register, w.drawer) = (true, true, true)),
            at(|w| (w.ask, w.debug, w.chooser) = (true, true, true)),
            at(|w| (w.ask, w.photo) = (true, true)),
        ];
        for w in asks {
            for combo in [false, true] {
                assert!(swallow(&w, Key::Space, combo) && swallow(&w, Key::Enter, combo), "{w:?} {combo}");
            }
            for k in ALL.into_iter().filter(|k| !matches!(k, Key::Space | Key::Enter)) {
                assert!(!swallow(&w, k, false), "{w:?} {k:?}");
            }
        }
    }

    #[test]
    fn confirm_dialog_keys_go_to_the_focused_button() {
        let none = at(|w| w.ask = true);
        assert_eq!(route(&none, Key::Enter, false, false), To::Ask(true));
        assert_eq!(route(&none, Key::Escape, false, false), To::Ask(false));
        assert_eq!(route(&none, Key::Space, false, false), To::Nobody);
        let no = Where { ask_on: Some(false), ..none };
        assert_eq!(route(&no, Key::Enter, false, false), To::Ask(false));
        assert_eq!(route(&no, Key::Space, false, false), To::Ask(false));
        assert_eq!(route(&no, Key::Escape, false, false), To::Ask(false));
        for k in ALL {
            for (repeat, combo) in [(false, false), (true, false), (false, true), (true, true)] {
                assert_ne!(route(&no, k, repeat, combo), To::Ask(true), "{k:?} {repeat} {combo}");
            }
        }
        let yes = Where { ask_on: Some(true), ..none };
        assert_eq!(route(&yes, Key::Enter, false, false), To::Ask(true));
        assert_eq!(route(&yes, Key::Space, false, false), To::Ask(true));
        assert_eq!(route(&yes, Key::Escape, false, false), To::Ask(false));
        for w in [none, no, yes] {
            for k in [Key::Enter, Key::Space, Key::Escape] {
                assert_eq!(route(&w, k, true, false), To::Nobody, "{w:?} {k:?}");
            }
            for k in ALL.into_iter().filter(|k| !matches!(k, Key::Enter | Key::Space | Key::Escape)) {
                assert_eq!(route(&w, k, false, false), To::Nobody, "{w:?} {k:?}");
            }
        }
        for w in [none, no, yes] {
            let t = Where { tabbed: true, ..w };
            assert_eq!(route(&t, Key::Enter, false, false), To::Nobody, "{w:?}");
            assert_eq!(route(&t, Key::Space, false, false), To::Nobody, "{w:?}");
            assert_eq!(route(&t, Key::Escape, false, false), To::Ask(false), "{w:?}");
        }
        for under in [at(|w| w.register = true), at(|w| w.drawer = true), at(|w| w.records = true), at(|w| (w.debug, w.chooser) = (true, true)), at(|w| w.typing = true)] {
            let w = Where { ask: true, ask_on: Some(false), ..under };
            assert_eq!(route(&w, Key::Enter, false, false), To::Ask(false), "{under:?}");
            assert_eq!(route(&w, Key::Space, false, false), To::Ask(false), "{under:?}");
            assert_eq!(route(&Where { ask_on: None, ..w }, Key::Enter, false, false), To::Ask(true), "{under:?}");
        }
        for k in ALL {
            assert_eq!(route(&at(|w| (w.ask_on, w.tabbed) = (Some(true), true)), k, false, false), route(&Where::default(), k, false, false), "{k:?}");
        }
    }

    #[test]
    fn ask_focus_names_the_focused_dialog_button() {
        assert_eq!(ask_focus(Some((1, 2)), Some(1)), Some(true));
        assert_eq!(ask_focus(Some((1, 2)), Some(2)), Some(false));
        assert_eq!(ask_focus(Some((1, 2)), Some(3)), None, "다른 것에 초점이 있다");
        assert_eq!(ask_focus(Some((1, 2)), None), None, "초점이 없다");
        assert_eq!(ask_focus(None, Some(1)), None, "묻는 창을 그리지 않았다");
        assert_eq!(ask_focus::<u8>(None, None), None);
        assert_eq!(ask_focus(Some((7, 7)), Some(7)), Some(false), "버튼 하나 (면 선택 창의 닫기): 취소로 본다");
        assert_eq!(ask_focus(Some((7, 7)), None), None);
    }

    #[test]
    fn keep_event_drops_only_the_eaten_presses() {
        let key = |key, pressed, repeat| egui::Event::Key { key, physical_key: None, pressed, repeat, modifiers: egui::Modifiers::NONE };
        let eaten = [Key::Space];
        assert!(!keep_event(&key(egui::Key::Space, true, false), &eaten));
        assert!(!keep_event(&key(egui::Key::Space, true, true), &eaten), "누르고 있어 거듭 온 것도 뺀다");
        assert!(keep_event(&key(egui::Key::Space, false, false), &eaten), "뗀 것은 둔다");
        assert!(keep_event(&key(egui::Key::Enter, true, false), &eaten));
        assert!(keep_event(&key(egui::Key::Tab, true, false), &eaten));
        assert!(keep_event(&egui::Event::Text(" ".into()), &eaten));
        assert!(keep_event(&key(egui::Key::Space, true, false), &[]));
        assert!(!keep_event(&key(egui::Key::Space, true, true), &[]));
        assert!(!keep_event(&key(egui::Key::Space, true, true), &[Key::Enter]));
        assert!(keep_event(&key(egui::Key::Enter, true, true), &[]));
        assert!(keep_event(&key(egui::Key::ArrowDown, true, true), &[]));
        assert!(keep_event(&key(egui::Key::Space, false, true), &[]));
        let ctx = egui::Context::default();
        let mut seen = (true, false);
        let raw = egui::RawInput { events: vec![key(egui::Key::Space, true, false), key(egui::Key::Enter, true, false)], ..Default::default() };
        let _ = ctx.run_ui(raw, |ui| {
            eat(ui.ctx(), &eaten);
            seen = ui.input(|i| (i.key_pressed(egui::Key::Space), i.key_pressed(egui::Key::Enter)));
        });
        assert_eq!(seen, (false, true));
    }

    #[test]
    fn debug_page_focus_in_a_field_leaves_only_escape() {
        let w = at(|w| {
            w.debug = true;
            w.typing = true;
        });
        for k in ALL {
            let want = if k == Key::Escape { To::Debug(DebugKey::Back) } else { To::Field };
            assert_eq!(route(&w, k, false, false), want, "{k:?}");
        }
        assert_eq!(route(&w, Key::Escape, true, false), To::Nobody, "누르고 있는 Esc");
        let open = Where { popup: true, typing: false, ..w };
        for k in ALL {
            assert_eq!(route(&open, k, false, false), To::Nobody, "{k:?}");
        }
        assert_eq!(route(&Where { typing: true, ..open }, Key::Escape, false, false), To::Nobody);
    }

    #[test]
    fn an_open_select_takes_every_key_on_every_page() {
        let pages: [(&str, Where); 7] = [
            ("검사 탭", Where::default()),
            ("기록 탭", at(|w| w.records = true)),
            ("서랍", at(|w| w.drawer = true)),
            ("서랍의 막대", at(|w| (w.drawer, w.bar) = (true, true))),
            ("등록 창", at(|w| w.register = true)),
            ("기록 탭 위의 서랍", at(|w| (w.records, w.drawer) = (true, true))),
            ("디버그 화면", at(|w| w.debug = true)),
        ];
        for (name, w) in pages {
            let open = Where { popup: true, ..w };
            for k in ALL {
                for (repeat, combo) in [(false, false), (true, false), (false, true)] {
                    assert_eq!(route(&open, k, repeat, combo), To::Nobody, "{name} {k:?} 거듭 {repeat} 조합 {combo}");
                }
                assert!(!swallow(&open, k, false), "{name} {k:?}");
            }
        }
        assert_eq!(route(&at(|w| w.drawer = true), Key::Escape, false, false), To::CloseDrawer);
        assert_eq!(route(&at(|w| w.register = true), Key::Escape, false, false), To::CloseRegister);
        assert_eq!(route(&at(|w| w.records = true), Key::N, false, false), To::Records(RecKey::Mark(Mark::Normal)));
        let ask = at(|w| (w.drawer, w.popup, w.ask) = (true, true, true));
        assert_eq!(route(&ask, Key::Escape, false, false), To::Ask(false));
        assert_eq!(route(&ask, Key::Enter, false, false), To::Ask(true));
    }

    #[test]
    fn esc_in_a_text_box_keeps_the_focus_only_on_the_tabs() {
        let typing = |f: fn(&mut Where)| {
            let mut w = at(f);
            w.typing = true;
            w
        };
        for w in [typing(|w| w.records = true), typing(|_| {})] {
            assert!(esc_keeps_focus(route(&w, Key::Escape, false, false), Key::Escape));
            assert!(esc_keeps_focus(route(&w, Key::Escape, true, false), Key::Escape), "누르고 있어도");
            assert!(!esc_keeps_focus(route(&w, Key::N, false, false), Key::N));
        }
        for w in [typing(|w| w.drawer = true), typing(|w| w.register = true), typing(|w| (w.register, w.chooser) = (true, true)), typing(|w| w.ask = true), typing(|w| w.debug = true), typing(|w| w.popup = true)] {
            assert!(!esc_keeps_focus(route(&w, Key::Escape, false, false), Key::Escape), "{w:?}");
        }
        assert!(!esc_keeps_focus(route(&at(|w| w.records = true), Key::Escape, false, false), Key::Escape));
    }

    #[test]
    fn tab_stays_between_the_two_dialog_buttons() {
        assert_eq!(ask_wrap(Some(false)), Some(true));
        assert_eq!(ask_wrap(Some(true)), Some(false));
        assert_eq!(ask_wrap(None), None);
    }

    #[test]
    fn escape_order_on_the_debug_page() {
        let all = at(|w| {
            w.debug = true;
            w.zoom = true;
            w.chooser = true;
            w.ask = true;
        });
        assert_eq!(route(&all, Key::Escape, false, false), To::Ask(false));
        assert_eq!(route(&all, Key::Enter, false, false), To::Ask(true));
        assert_eq!(route(&all, Key::Space, false, false), To::Nobody, "묻는 창 아래로 새지 않는다");
        let pick = Where { ask: false, ..all };
        assert_eq!(route(&pick, Key::Escape, false, false), To::CloseChooser, "고르기만 닫는다. 화면은 그대로");
        assert_eq!(route(&pick, Key::Escape, true, false), To::Nobody, "누르고 있는 Esc 가 그 아래까지 닫지 않는다");
        assert_eq!(route(&Where { typing: true, ..pick }, Key::Escape, false, false), To::CloseChooser);
        let zoom = Where { chooser: false, ..pick };
        assert_eq!(route(&zoom, Key::Escape, false, false), To::Debug(DebugKey::CloseZoom));
        assert_eq!(route(&zoom, Key::Escape, true, false), To::Nobody);
        assert_eq!(route(&zoom, Key::Space, false, false), To::Debug(DebugKey::Current));
        let page = Where { zoom: false, ..zoom };
        assert_eq!(route(&page, Key::Escape, false, false), To::Debug(DebugKey::Back));
    }

    #[test]
    fn chooser_on_the_debug_page_takes_all_keys() {
        let w = at(|w| {
            w.debug = true;
            w.chooser = true;
        });
        assert_eq!(route(&w, Key::Down, true, false), To::Chooser(Nav::Down));
        assert_eq!(route(&w, Key::Enter, false, false), To::Chooser(Nav::Open));
        assert_eq!(route(&w, Key::Home, false, false), To::Chooser(Nav::Home));
        for k in [Key::Space, Key::B, Key::D, Key::Num1, Key::Left, Key::Other] {
            assert_eq!(route(&w, k, false, false), To::Nobody, "{k:?}");
        }
        for k in ALL {
            assert_eq!(route(&w, k, false, true), To::Nobody, "{k:?}");
        }
        let typing = Where { typing: true, ..w };
        assert_eq!(route(&typing, Key::B, false, false), To::Field);
        assert_eq!(route(&typing, Key::Space, false, false), To::Field);
        assert_eq!(route(&typing, Key::Escape, false, false), To::CloseChooser);
    }

    #[test]
    fn escape_with_the_drawer_open_only_closes_the_drawer() {
        for records in [false, true] {
            let w = at(|w| {
                w.drawer = true;
                w.records = records;
            });
            assert_eq!(route(&w, Key::Escape, false, false), To::CloseDrawer);
            let typing = Where { typing: true, ..w };
            assert_eq!(route(&typing, Key::Escape, false, false), To::CloseDrawer);
            assert_eq!(route(&typing, Key::Space, false, false), To::Field);
        }
    }

    #[test]
    fn escape_with_the_register_window_over_the_drawer_closes_only_the_window() {
        let w = at(|w| {
            w.drawer = true;
            w.register = true;
        });
        assert_eq!(route(&w, Key::Escape, false, false), To::CloseRegister, "서랍은 그대로 남는다");
        assert_eq!(route(&w, Key::Escape, true, false), To::Nobody, "누르고 있는 Esc 가 아래의 서랍까지 닫지 않는다");
        assert_eq!(route(&Where { typing: true, ..w }, Key::Escape, false, false), To::CloseRegister);
        let pick = Where { chooser: true, ..w };
        assert_eq!(route(&pick, Key::Escape, false, false), To::CloseChooser);
        assert_eq!(route(&Where { typing: true, ..pick }, Key::Escape, false, false), To::CloseChooser);
        let ask = Where { ask: true, ..pick };
        assert_eq!(route(&ask, Key::Escape, false, false), To::Ask(false));
        assert_eq!(route(&ask, Key::Enter, false, false), To::Ask(true));
        assert_eq!(route(&ask, Key::Enter, true, false), To::Nobody, "누르고 있는 엔터가 다음 묻는 창까지 확인하지 않는다");
    }

    #[test]
    fn typing_on_the_main_screen_takes_escape_and_space() {
        for records in [false, true] {
            let w = at(|w| {
                w.typing = true;
                w.records = records;
            });
            for k in ALL {
                assert_eq!(route(&w, k, false, false), To::Field, "{k:?}");
            }
        }
    }

    #[test]
    fn tab_and_capture_keys_do_nothing_while_an_overlay_is_open() {
        let overlays = [
            at(|w| w.drawer = true),
            at(|w| w.register = true),
            at(|w| {
                w.register = true;
                w.drawer = true;
            }),
            at(|w| w.ask = true),
            at(|w| {
                w.register = true;
                w.chooser = true;
            }),
        ];
        for w in overlays {
            for records in [false, true] {
                let w = Where { records, ..w };
                for k in [Key::Num1, Key::Num2, Key::Space, Key::Num0, Key::N, Key::E, Key::U, Key::Left, Key::Right] {
                    let to = route(&w, k, false, false);
                    assert_eq!(to, To::Nobody, "{w:?} {k:?}");
                }
            }
        }
    }

    #[test]
    fn a_focused_bar_takes_arrows_only_in_the_drawer() {
        let w = at(|w| {
            w.drawer = true;
            w.bar = true;
        });
        assert_eq!(route(&w, Key::Left, false, false), To::Bar(BarKey::Less));
        assert_eq!(route(&w, Key::Down, false, false), To::Bar(BarKey::Less));
        assert_eq!(route(&w, Key::Right, true, false), To::Bar(BarKey::More), "누르고 있으면 계속 움직인다");
        assert_eq!(route(&w, Key::Up, false, false), To::Bar(BarKey::More));
        assert_eq!(route(&w, Key::Home, false, false), To::Bar(BarKey::Min));
        assert_eq!(route(&w, Key::End, false, false), To::Bar(BarKey::Max));
        assert_eq!(route(&w, Key::PageUp, false, false), To::Bar(BarKey::PageMore));
        assert_eq!(route(&w, Key::PageDown, false, false), To::Bar(BarKey::PageLess));
        assert_eq!(route(&w, Key::Space, false, false), To::Nobody);
        assert_eq!(route(&w, Key::Escape, false, false), To::CloseDrawer);
        assert_eq!(route(&Where { register: true, ..w }, Key::Left, false, false), To::Nobody);
    }

    #[test]
    fn chooser_list_keys() {
        let w = at(|w| {
            w.register = true;
            w.chooser = true;
        });
        assert_eq!(route(&w, Key::Down, true, false), To::Chooser(Nav::Down));
        assert_eq!(route(&w, Key::Up, false, false), To::Chooser(Nav::Up));
        assert_eq!(route(&w, Key::PageDown, false, false), To::Chooser(Nav::PageDown));
        assert_eq!(route(&w, Key::PageUp, false, false), To::Chooser(Nav::PageUp));
        assert_eq!(route(&w, Key::Home, false, false), To::Chooser(Nav::Home));
        assert_eq!(route(&w, Key::End, false, false), To::Chooser(Nav::End));
        assert_eq!(route(&w, Key::Enter, false, false), To::Chooser(Nav::Open));
        assert_eq!(route(&w, Key::Enter, true, false), To::Nobody);
        let typing = Where { typing: true, ..w };
        assert_eq!(route(&typing, Key::Down, false, false), To::Field);
        assert_eq!(route(&typing, Key::Enter, false, false), To::Field);
    }

    #[test]
    fn folder_chooser_walks_with_backspace_and_alt_left() {
        let w = at(|w| (w.records, w.chooser, w.folder) = (true, true, true));
        assert_eq!(route(&w, Key::Backspace, false, false), To::Folder(Walk::Up));
        assert_eq!(route(&w, Key::Backspace, true, false), To::Nobody, "누르고 있어도 한 칸만");
        assert_eq!(route(&w, Key::Backspace, false, true), To::Nobody, "Ctrl+Backspace 는 쓰지 않는다");
        assert_eq!(route(&w, Key::AltLeft, false, true), To::Folder(Walk::Back));
        assert_eq!(route(&w, Key::AltLeft, true, true), To::Nobody);
        assert_eq!(route(&w, Key::Left, false, false), To::Nobody, "← 만은 아니다");
        let on_button = Where { button: true, ..w };
        assert_eq!(route(&on_button, Key::Backspace, false, false), To::Folder(Walk::Up));
        let typing = Where { typing: true, ..w };
        assert_eq!(route(&typing, Key::Backspace, false, false), To::Field);
        assert_eq!(route(&typing, Key::AltLeft, false, true), To::Folder(Walk::Back));
        for other in [Where { ask: true, ..w }, Where { folder: false, ..w }, at(|w| (w.register, w.chooser) = (true, true)), at(|w| (w.debug, w.chooser) = (true, true)), at(|_| ()), at(|w| w.records = true), at(|w| w.debug = true)] {
            assert_eq!(route(&other, Key::Backspace, false, false), To::Nobody, "{other:?}");
            assert_eq!(route(&other, Key::AltLeft, false, true), To::Nobody, "{other:?}");
        }
    }

    #[test]
    fn alt_left_is_its_own_key_only_with_alt_alone() {
        use egui::Modifiers as M;
        assert_eq!(key_with(egui::Key::ArrowLeft, M::ALT), Key::AltLeft);
        assert_eq!(key_with(egui::Key::ArrowLeft, M::NONE), Key::Left);
        for m in [M::CTRL | M::ALT, M::SHIFT | M::ALT, M::CTRL, M::COMMAND] {
            assert_eq!(key_with(egui::Key::ArrowLeft, m), Key::Left, "{m:?}");
        }
        assert_eq!(key_with(egui::Key::ArrowRight, M::ALT), Key::Right);
        assert_eq!(key_with(egui::Key::Backspace, M::NONE), Key::Backspace);
    }

    #[test]
    fn escape_keeps_the_focus_it_was_pressed_in() {
        let typing = Focus { typing: true, bar: false, field: false, ask: None };
        let none = Focus::default();
        assert_eq!(focus_for(none, typing, true), typing);
        let w = Where { typing: focus_for(none, typing, true).typing, ..Where::default() };
        assert_eq!(route(&w, Key::Escape, false, false), To::Field);
        assert_eq!(focus_for(none, typing, false), none);
        assert_eq!(focus_for(Focus { typing: false, bar: true, field: false, ask: None }, typing, true), Focus { typing: false, bar: true, field: false, ask: None });
        let field = Focus { typing: false, bar: false, field: true, ask: None };
        assert_eq!(focus_for(none, field, true), field);
        let no = Focus { ask: Some(false), ..none };
        assert_eq!(focus_for(none, no, true), no);
    }

    #[test]
    fn key_names() {
        assert_eq!(key_of(egui::Key::Escape), Key::Escape);
        assert_eq!(key_of(egui::Key::ArrowDown), Key::Down);
        assert_eq!(key_of(egui::Key::Num2), Key::Num2);
        assert_eq!(key_of(egui::Key::D), Key::D);
        assert_eq!(key_of(egui::Key::B), Key::B);
        assert_eq!(key_of(egui::Key::L), Key::Other);
        assert_eq!(key_of(egui::Key::Tab), Key::Tab);
        assert_eq!(key_of(egui::Key::F11), Key::F11);
        assert_eq!(key_of(egui::Key::F10), Key::Other);
    }

    fn every_where() -> Vec<Where> {
        let mut out = vec![];
        for bits in 0u32..(1 << 16) {
            let b = |i: u32| bits & (1 << i) != 0;
            out.push(Where {
                ask: b(0),
                ask_on: if b(1) { Some(b(2)) } else { None },
                tabbed: b(3),
                chooser: b(4),
                debug: b(5),
                zoom: b(6),
                popup: b(7),
                photo: b(8),
                register: b(9),
                drawer: b(10),
                typing: b(11),
                bar: b(12),
                records: b(13),
                button: b(14),
                folder: b(15),
            });
        }
        out
    }

    #[test]
    fn f11_flips_the_window_from_every_layer() {
        for w in every_where() {
            assert_eq!(route(&w, Key::F11, false, false), To::Window, "{w:?}");
            assert_eq!(route(&w, Key::F11, true, false), To::Nobody, "누르고 있는 F11: {w:?}");
            assert_eq!(route(&w, Key::F11, false, true), To::Nobody, "Ctrl, Alt 와 함께: {w:?}");
            assert_eq!(route(&w, Key::F11, true, true), To::Nobody, "{w:?}");
            assert!(!swallow(&w, Key::F11, false) && !swallow(&w, Key::F11, true), "{w:?}");
            assert!(!esc_keeps_focus(route(&w, Key::F11, false, false), Key::F11), "초점을 건드리지 않는다: {w:?}");
        }
        assert_eq!(route(&Where::default(), Key::Space, false, false), To::Inspect(Cmd::Capture));
        for w in every_where() {
            for k in ALL {
                assert_ne!(route(&w, k, false, false), To::Window, "{k:?} {w:?}");
            }
        }
    }

    #[test]
    fn f11_held_only_when_repeats_come_close_together() {
        use std::time::Duration;
        let ms = |n| Some(Duration::from_millis(n));
        assert!(!f11_held(false, None) && !f11_held(false, ms(10)) && !f11_held(false, ms(5000)));
        assert!(f11_held(true, ms(500)) && f11_held(true, ms(50)) && f11_held(true, ms(699)));
        assert!(!f11_held(true, ms(700)) && !f11_held(true, ms(2500)));
        assert!(!f11_held(true, None));
    }

    #[test]
    fn f11_does_not_move_the_focus() {
        assert_eq!(focus_fix(&[press(Key::F11)], false), None);
        assert_eq!(focus_fix(&[press(Key::F11)], true), None);
        assert!(!tab_closes_popup(&[press(Key::F11)], true));
        assert_eq!(focus_fix(&[press(Key::Tab), press(Key::F11), press(Key::Left)], false), Some(Move::Next));
    }
}
