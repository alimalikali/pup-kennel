//! What comes from the window system: keys that work everywhere, and whether somebody looks at the window.

use std::rc::Rc;

use slint::{
    ComponentHandle as _, PlatformError,
    winit_030::{
        EventResult, WinitWindowAccessor as _,
        winit::{
            event::{ElementState, WindowEvent},
            keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey},
            window::{Theme, UserAttentionType, Window},
        },
    },
};

use super::{screen::Screen, state::State};
use crate::ui::AppWindow;

/// A key that does the same wherever the keyboard focus is, also when nothing has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    /// Put the cursor into the search box.
    Search,
    /// Close what is open.
    Escape,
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

/// Whether the keyboard goes to the window. True as long as nobody knows.
pub fn has_focus(app: &AppWindow) -> bool {
    app.window().with_winit_window(Window::has_focus).unwrap_or(true)
}

/// Put the window in front of the others, wherever it was.
pub fn raise(app: &AppWindow) -> Result<(), PlatformError> {
    app.show()?;
    app.window().set_minimized(false);
    app.window().with_winit_window(|window| {
        window.focus_window();
        // Wayland is the one that doesn't tell this. There no app can raise itself, so it asks for attention.
        if window.is_minimized().is_none() {
            window.request_user_attention(Some(UserAttentionType::Informational));
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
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
    fn leaves_other_keys_alone() {
        assert_eq!(shortcut(&letter("k"), K, ModifiersState::empty()), None);
        assert_eq!(shortcut(&letter("k"), K, CONTROL | ModifiersState::ALT), None);
        let escape = Key::Named(NamedKey::Escape);
        let place = PhysicalKey::Code(KeyCode::Escape);
        assert_eq!(shortcut(&escape, place, ModifiersState::empty()), Some(Shortcut::Escape));
        assert_eq!(shortcut(&escape, place, ModifiersState::ALT), None);
    }
}
