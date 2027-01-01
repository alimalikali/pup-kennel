//! What comes from the window system: the first size, keys that work everywhere, and whether somebody looks at
//! the window.

use std::{env, rc::Rc, time::Duration};

use slint::{
    ComponentHandle as _, LogicalSize, PhysicalSize, PlatformError, Timer,
    winit_030::{
        EventResult, WinitWindowAccessor as _,
        winit::{
            event::{ElementState, WindowEvent},
            keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey},
            raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
            window::{Theme, UserAttentionType, Window},
        },
    },
};

use super::{screen::Screen, state::State};
use crate::ui::{AppWindow, Page};

/// What a panel and the title bar take from the height of a screen, with a little air.
const PANEL_AND_TITLE: f32 = 88.0;

/// Left free beside a window that is as wide as the screen.
const BESIDE: f32 = 32.0;

/// A desktop that puts a window in front does it faster than this.
const SOON: Duration = Duration::from_millis(250);

/// A key that does the same wherever the keyboard focus is, also when nothing has it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shortcut {
    /// Put the cursor into the search box.
    Search,
    /// Close what is open.
    Escape,
    /// Go to a page.
    Page(Page),
}

/// Show the window for the first time, no larger than its screen has room for.
pub fn open(app: &AppWindow) -> Result<(), PlatformError> {
    // Wayland makes the window only when it is shown, and tells it how much room there is.
    if ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|name| env::var_os(name).is_some()) {
        return app.show();
    }
    let app = app.clone_strong();
    let opening = slint::spawn_local(async move {
        // It is there now, on a screen that it knows, and nobody has seen it yet.
        if let Ok(window) = app.window().winit_window().await {
            let own = LogicalSize::new(app.get_own_width(), app.get_own_height());
            app.window().set_size(fitting(own, screen_of(&window)));
        }
        // It fails only when the connection to the screen is lost, and then the app ends anyway.
        let _ = app.show();
    });
    opening.map(drop).map_err(|error| error.to_string().into())
}

/// How large the screen is that the window is on, in the units of the window.
fn screen_of(window: &Window) -> LogicalSize {
    let size = window.current_monitor().map(|screen| screen.size()).unwrap_or_default();
    PhysicalSize::new(size.width, size.height).to_logical(window.scale_factor() as f32)
}

/// The size for a window that would like its `own` one, on a screen of this size. It may be less than the window
/// allows, but then the window manager doesn't go below that.
fn fitting(own: LogicalSize, screen: LogicalSize) -> LogicalSize {
    // Some virtual screens say nothing about themselves.
    if screen.width <= 1.0 || screen.height <= 1.0 {
        return own;
    }
    LogicalSize::new(own.width.min(screen.width - BESIDE), own.height.min(screen.height - PANEL_AND_TITLE))
}

/// Listen to the window system from now on.
pub fn connect(screen: &Rc<Screen>) {
    let screen_of = Rc::downgrade(screen);
    let mut modifiers = ModifiersState::empty();
    screen.app.window().on_winit_window_event(move |window, event| {
        let Some(screen) = screen_of.upgrade() else { return EventResult::Propagate };
        match event {
            WindowEvent::ModifiersChanged(now) => modifiers = now.state(),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                match shortcut(&event.logical_key, event.physical_key, modifiers) {
                    Some(Shortcut::Search) => {
                        screen.app.invoke_focus_search();
                        return EventResult::PreventDefault;
                    }
                    Some(Shortcut::Escape) => screen.did(State::escape),
                    Some(Shortcut::Page(page)) => screen.did(|state| state.go_to(page)),
                    None => {}
                }
            }
            WindowEvent::Focused(_) | WindowEvent::Occluded(_) | WindowEvent::Resized(_) => {
                window.with_winit_window(darken_title_bar);
                screen.look_around();
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

fn shortcut(key: &Key, place: PhysicalKey, modifiers: ModifiersState) -> Option<Shortcut> {
    if modifiers.is_empty() {
        return (*key == Key::Named(NamedKey::Escape)).then_some(Shortcut::Escape);
    }
    if modifiers == ModifiersState::CONTROL {
        let page = match place {
            PhysicalKey::Code(KeyCode::Digit1) => Some(Page::Overview),
            PhysicalKey::Code(KeyCode::Digit2) => Some(Page::Projects),
            PhysicalKey::Code(KeyCode::Digit3) => Some(Page::Ports),
            PhysicalKey::Code(KeyCode::Digit4) => Some(Page::Apps),
            PhysicalKey::Code(KeyCode::Digit5) => Some(Page::Laptop),
            _ => None,
        };
        if page.is_some() {
            return page.map(Shortcut::Page);
        }
    }
    let is_k = match key {
        // Urdu and other scripts have another letter on this key, so there its place counts.
        Key::Character(letter) if letter.is_ascii() => letter.eq_ignore_ascii_case("k"),
        _ => place == PhysicalKey::Code(KeyCode::KeyK),
    };
    (is_k && modifiers == ModifiersState::CONTROL).then_some(Shortcut::Search)
}

/// The window is dark, so its title bar is dark too, whatever the desktop prefers.
fn darken_title_bar(window: &Window) {
    if window.theme() != Some(Theme::Dark) {
        window.set_theme(Some(Theme::Dark));
    }
}

/// End the app. The projects keep running.
pub fn quit() {
    // It fails only when there is no event loop, and then there is nothing to end.
    let _ = slint::quit_event_loop();
}

/// What the desktop calls the window, for a dialog that belongs to it. Empty when nobody knows.
pub fn name(app: &AppWindow) -> String {
    let name = |window: &Window| window.window_handle().map(|handle| name_of(handle.as_raw()));
    app.window().with_winit_window(name).and_then(Result::ok).unwrap_or_default()
}

fn name_of(window: RawWindowHandle) -> String {
    match window {
        RawWindowHandle::Xlib(window) => format!("x11:{:x}", window.window),
        // On Wayland a window has to ask for its name, and nothing here can do that.
        _ => String::new(),
    }
}

/// Whether the keyboard goes to the window. True as long as nobody knows.
pub fn has_focus(app: &AppWindow) -> bool {
    app.window().with_winit_window(Window::has_focus).unwrap_or(true)
}

/// Put the window in front of the others, wherever it was. With an open dialog of its own it stays behind that.
pub fn raise(app: &AppWindow, has_dialog: bool) -> Result<(), PlatformError> {
    app.show()?;
    app.window().set_minimized(false);
    app.window().with_winit_window(|window| {
        window.focus_window();
        // Wayland is the one that doesn't tell this. There no app can raise itself, so it asks for attention.
        if window.is_minimized().is_none() {
            window.request_user_attention(Some(UserAttentionType::Informational));
        } else if !has_dialog {
            let app = app.as_weak();
            Timer::single_shot(SOON, move || {
                if let Some(app) = app.upgrade() {
                    bring_here(&app);
                }
            });
        }
    });
    Ok(())
}

/// A window on another workspace stays there, and Cinnamon only marks it. But a window that opens comes to the
/// workspace that the person looks at.
fn bring_here(app: &AppWindow) {
    if app.window().is_visible() && !has_focus(app) {
        // It fails only when the connection to the screen is lost, and then the app ends anyway.
        let _ = app.hide().and_then(|()| app.show());
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::NonNull;

    use slint::winit_030::winit::raw_window_handle::{WaylandWindowHandle, XlibWindowHandle};

    use super::*;

    const K: PhysicalKey = PhysicalKey::Code(KeyCode::KeyK);
    const T: PhysicalKey = PhysicalKey::Code(KeyCode::KeyT);
    const CONTROL: ModifiersState = ModifiersState::CONTROL;

    fn letter(letter: &str) -> Key {
        Key::Character(letter.into())
    }

    #[test]
    fn knows_the_key_for_the_search_box_on_every_keyboard() {
        assert_eq!(shortcut(&letter("k"), K, CONTROL), Some(Shortcut::Search));
        assert_eq!(shortcut(&letter("ک"), K, CONTROL), Some(Shortcut::Search), "Urdu");
        assert_eq!(shortcut(&letter("k"), T, CONTROL), Some(Shortcut::Search), "Dvorak");
        assert_eq!(shortcut(&letter("t"), K, CONTROL), None, "Dvorak");
    }

    #[test]
    fn opens_no_larger_than_its_screen_has_room_for() {
        let own = LogicalSize::new(1000.0, 780.0);
        let opens = |width, height| fitting(own, LogicalSize::new(width, height));
        assert_eq!(opens(1920.0, 1080.0), own);
        assert_eq!(opens(1366.0, 768.0), LogicalSize::new(1000.0, 680.0), "a cheaper laptop");
        assert_eq!(opens(960.0, 540.0), LogicalSize::new(928.0, 452.0), "full HD at twice the size");
        assert_eq!(opens(1024.0, 1280.0), LogicalSize::new(992.0, 780.0), "only too wide");
        assert_eq!(opens(1.0, 1.0), own, "a screen that says nothing about itself");
    }

    #[test]
    fn tells_a_dialog_which_window_it_belongs_to() {
        let x11 = RawWindowHandle::Xlib(XlibWindowHandle::new(0x0280_0003));
        assert_eq!(name_of(x11), "x11:2800003");
        let wayland = RawWindowHandle::Wayland(WaylandWindowHandle::new(NonNull::dangling()));
        assert_eq!(name_of(wayland), "");
    }

    #[test]
    fn leaves_other_keys_alone() {
        assert_eq!(shortcut(&letter("k"), K, ModifiersState::empty()), None);
        assert_eq!(shortcut(&letter("k"), K, CONTROL | ModifiersState::ALT), None);
        let escape = Key::Named(NamedKey::Escape);
        let place = PhysicalKey::Code(KeyCode::Escape);
        assert_eq!(shortcut(&escape, place, ModifiersState::empty()), Some(Shortcut::Escape));
        assert_eq!(shortcut(&escape, place, ModifiersState::ALT), None);
    }
}
