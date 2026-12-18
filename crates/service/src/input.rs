//! Turning input messages into real mouse and keyboard actions.
//!
//! [`Planner`] converts each [`InputEvent`] into simple [`Action`]s (press a
//! key, move the mouse ...). It keeps track of held modifiers and buttons so
//! they can all be released when a device disconnects. [`EnigoOutput`]
//! performs the actions on the desktop through the `enigo` library (X11 on
//! Linux, which Linux Mint Cinnamon uses; Windows and macOS natively).

use sofadesk_core::message::{ButtonAction, InputEvent, MagnifierAction, MouseButton};
use sofadesk_core::shortcut::{Key, Modifiers, NamedKey, Shortcut};

/// One modifier key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Super,
}

impl Modifier {
    const ALL: [Modifier; 4] = [
        Modifier::Ctrl,
        Modifier::Alt,
        Modifier::Shift,
        Modifier::Super,
    ];

    fn is_set(self, m: &Modifiers) -> bool {
        match self {
            Modifier::Ctrl => m.ctrl,
            Modifier::Alt => m.alt,
            Modifier::Shift => m.shift,
            Modifier::Super => m.super_key,
        }
    }
}

/// A basic action for the desktop to perform.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    ModifierDown(Modifier),
    ModifierUp(Modifier),
    /// Press and release one key.
    KeyTap(Key),
    Text(String),
    MoveBy {
        dx: i32,
        dy: i32,
    },
    /// Whole scroll steps; positive `dy` is down, positive `dx` is right.
    Scroll {
        dx: i32,
        dy: i32,
    },
    ButtonDown(MouseButton),
    ButtonUp(MouseButton),
    /// Control the screen magnifier (done by the service, not by `Output`).
    Magnifier(MagnifierAction),
}

/// How many scroll units make one wheel step.
const SCROLL_STEP: f32 = 1.0;

/// Converts input events into actions, remembering what is held down.
#[derive(Debug, Default)]
pub struct Planner {
    held_modifiers: Modifiers,
    held_buttons: Vec<MouseButton>,
    move_rest: (f32, f32),
    scroll_rest: (f32, f32),
}

impl Planner {
    pub fn plan(&mut self, event: &InputEvent) -> Vec<Action> {
        match event {
            InputEvent::MouseMove { dx, dy } => {
                let (x, y) = take_whole(&mut self.move_rest, *dx, *dy, 1.0);
                if x == 0 && y == 0 {
                    vec![]
                } else {
                    vec![Action::MoveBy { dx: x, dy: y }]
                }
            }
            InputEvent::Scroll { dx, dy } => {
                let (x, y) = take_whole(&mut self.scroll_rest, *dx, *dy, SCROLL_STEP);
                if x == 0 && y == 0 {
                    vec![]
                } else {
                    vec![Action::Scroll { dx: x, dy: y }]
                }
            }
            InputEvent::MouseButton { button, action } => self.button(*button, *action),
            InputEvent::Shortcut(s) => self.shortcut(s),
            InputEvent::Modifiers(m) => self.set_modifiers(*m),
            InputEvent::Text(t) if !t.is_empty() => vec![Action::Text(t.clone())],
            InputEvent::Text(_) => vec![],
            InputEvent::Magnifier(a) => vec![Action::Magnifier(*a)],
        }
    }

    /// Releases everything still held (used when a device disconnects).
    pub fn release_all(&mut self) -> Vec<Action> {
        let mut actions: Vec<Action> = self.held_buttons.drain(..).map(Action::ButtonUp).collect();
        actions.extend(self.set_modifiers(Modifiers::NONE));
        actions
    }

    fn button(&mut self, button: MouseButton, action: ButtonAction) -> Vec<Action> {
        match action {
            ButtonAction::Click => vec![Action::ButtonDown(button), Action::ButtonUp(button)],
            ButtonAction::DoubleClick => vec![
                Action::ButtonDown(button),
                Action::ButtonUp(button),
                Action::ButtonDown(button),
                Action::ButtonUp(button),
            ],
            ButtonAction::Press => {
                if self.held_buttons.contains(&button) {
                    return vec![];
                }
                self.held_buttons.push(button);
                vec![Action::ButtonDown(button)]
            }
            ButtonAction::Release => {
                self.held_buttons.retain(|b| *b != button);
                vec![Action::ButtonUp(button)]
            }
        }
    }

    /// Presses the shortcut's modifiers (those not already held), taps the
    /// key, then releases those modifiers in reverse order.
    fn shortcut(&self, s: &Shortcut) -> Vec<Action> {
        let extra: Vec<Modifier> = Modifier::ALL
            .into_iter()
            .filter(|m| m.is_set(&s.modifiers) && !m.is_set(&self.held_modifiers))
            .collect();
        let mut actions: Vec<Action> = extra.iter().copied().map(Action::ModifierDown).collect();
        actions.push(Action::KeyTap(s.key));
        actions.extend(extra.iter().rev().copied().map(Action::ModifierUp));
        actions
    }

    fn set_modifiers(&mut self, wanted: Modifiers) -> Vec<Action> {
        let mut actions = Vec::new();
        for m in Modifier::ALL {
            match (m.is_set(&self.held_modifiers), m.is_set(&wanted)) {
                (false, true) => actions.push(Action::ModifierDown(m)),
                (true, false) => actions.push(Action::ModifierUp(m)),
                _ => {}
            }
        }
        self.held_modifiers = wanted;
        actions
    }
}

/// Adds `(dx, dy)` to the leftover fractions and takes out whole steps.
fn take_whole(rest: &mut (f32, f32), dx: f32, dy: f32, step: f32) -> (i32, i32) {
    let clamp = |v: f32| {
        if v.is_finite() {
            v.clamp(-10_000.0, 10_000.0)
        } else {
            0.0
        }
    };
    rest.0 += clamp(dx) / step;
    rest.1 += clamp(dy) / step;
    let x = rest.0.trunc();
    let y = rest.1.trunc();
    rest.0 -= x;
    rest.1 -= y;
    (x as i32, y as i32)
}

/// Something that can perform actions.
pub trait Output {
    fn perform(&mut self, action: &Action) -> Result<(), String>;

    /// True if actions are only reported, not performed (`--dry-run`).
    fn is_dry_run(&self) -> bool {
        false
    }
}

/// Ignores actions, when the desktop cannot be controlled (the problem is
/// reported once at start).
pub struct NoOutput;

impl Output for NoOutput {
    fn perform(&mut self, _action: &Action) -> Result<(), String> {
        Ok(())
    }
}

/// Prints actions instead of performing them (`--dry-run`).
pub struct PrintOutput;

impl Output for PrintOutput {
    fn perform(&mut self, action: &Action) -> Result<(), String> {
        println!("  would do: {action:?}");
        Ok(())
    }

    fn is_dry_run(&self) -> bool {
        true
    }
}

/// Performs actions on the real desktop.
pub struct EnigoOutput {
    enigo: enigo::Enigo,
}

impl EnigoOutput {
    pub fn new() -> Result<Self, String> {
        let enigo = enigo::Enigo::new(&enigo::Settings::default()).map_err(|e| {
            format!("could not connect to the desktop to control the mouse and keyboard: {e}")
        })?;
        Ok(Self { enigo })
    }
}

impl Output for EnigoOutput {
    fn perform(&mut self, action: &Action) -> Result<(), String> {
        use enigo::{Axis, Coordinate, Direction, Keyboard, Mouse};
        let e = &mut self.enigo;
        let result = match action {
            Action::ModifierDown(m) => e.key(modifier_key(*m), Direction::Press),
            Action::ModifierUp(m) => e.key(modifier_key(*m), Direction::Release),
            Action::KeyTap(k) => e.key(enigo_key(*k), Direction::Click),
            Action::Text(t) => e.text(t),
            Action::MoveBy { dx, dy } => e.move_mouse(*dx, *dy, Coordinate::Rel),
            Action::Scroll { dx, dy } => {
                let r = if *dy != 0 {
                    e.scroll(*dy, Axis::Vertical)
                } else {
                    Ok(())
                };
                r.and_then(|_| {
                    if *dx != 0 {
                        e.scroll(*dx, Axis::Horizontal)
                    } else {
                        Ok(())
                    }
                })
            }
            Action::ButtonDown(b) => e.button(enigo_button(*b), Direction::Press),
            Action::ButtonUp(b) => e.button(enigo_button(*b), Direction::Release),
            // Handled by the service (see `magnifier`), never sent here.
            Action::Magnifier(_) => Ok(()),
        };
        result.map_err(|e| e.to_string())
    }
}

fn modifier_key(m: Modifier) -> enigo::Key {
    match m {
        Modifier::Ctrl => enigo::Key::Control,
        Modifier::Alt => enigo::Key::Alt,
        Modifier::Shift => enigo::Key::Shift,
        Modifier::Super => enigo::Key::Meta,
    }
}

fn enigo_button(b: MouseButton) -> enigo::Button {
    match b {
        MouseButton::Left => enigo::Button::Left,
        MouseButton::Middle => enigo::Button::Middle,
        MouseButton::Right => enigo::Button::Right,
    }
}

fn enigo_key(k: Key) -> enigo::Key {
    use enigo::Key as E;
    match k {
        Key::Char(c) => E::Unicode(c),
        Key::Named(n) => match n {
            NamedKey::Escape => E::Escape,
            NamedKey::Enter => E::Return,
            NamedKey::Tab => E::Tab,
            NamedKey::Backspace => E::Backspace,
            NamedKey::Delete => E::Delete,
            NamedKey::Insert => E::Insert,
            NamedKey::Space => E::Space,
            NamedKey::Left => E::LeftArrow,
            NamedKey::Right => E::RightArrow,
            NamedKey::Up => E::UpArrow,
            NamedKey::Down => E::DownArrow,
            NamedKey::Home => E::Home,
            NamedKey::End => E::End,
            NamedKey::PageUp => E::PageUp,
            NamedKey::PageDown => E::PageDown,
            NamedKey::F(n) => function_key(n),
            NamedKey::VolumeUp => E::VolumeUp,
            NamedKey::VolumeDown => E::VolumeDown,
            NamedKey::Mute => E::VolumeMute,
            NamedKey::PlayPause => E::MediaPlayPause,
            NamedKey::BrowserBack => browser_key(false),
            NamedKey::BrowserForward => browser_key(true),
        },
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn browser_key(forward: bool) -> enigo::Key {
    if forward {
        enigo::Key::BrowserForward
    } else {
        enigo::Key::BrowserBack
    }
}

/// X11 has no named key for these in enigo; use the XF86Back / XF86Forward keysyms.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn browser_key(forward: bool) -> enigo::Key {
    enigo::Key::Other(if forward { 0x1008_FF27 } else { 0x1008_FF26 })
}

fn function_key(n: u8) -> enigo::Key {
    use enigo::Key as E;
    const KEYS: [E; 24] = [
        E::F1,
        E::F2,
        E::F3,
        E::F4,
        E::F5,
        E::F6,
        E::F7,
        E::F8,
        E::F9,
        E::F10,
        E::F11,
        E::F12,
        E::F13,
        E::F14,
        E::F15,
        E::F16,
        E::F17,
        E::F18,
        E::F19,
        E::F20,
        E::F21,
        E::F22,
        E::F23,
        E::F24,
    ];
    KEYS.get(usize::from(n.saturating_sub(1)))
        .copied()
        .unwrap_or(E::F1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sc(s: &str) -> InputEvent {
        InputEvent::Shortcut(s.parse().unwrap())
    }

    #[test]
    fn lens_shortcut_presses_and_releases_in_order() {
        let mut p = Planner::default();
        assert_eq!(
            p.plan(&sc("alt+super+8")),
            vec![
                Action::ModifierDown(Modifier::Alt),
                Action::ModifierDown(Modifier::Super),
                Action::KeyTap(Key::Char('8')),
                Action::ModifierUp(Modifier::Super),
                Action::ModifierUp(Modifier::Alt),
            ]
        );
        assert_eq!(
            p.plan(&sc("f11")),
            vec![Action::KeyTap(Key::Named(NamedKey::F(11)))]
        );
    }

    #[test]
    fn held_modifiers_are_not_pressed_twice_and_are_released_at_the_end() {
        let mut p = Planner::default();
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        };
        assert_eq!(
            p.plan(&InputEvent::Modifiers(ctrl)),
            vec![Action::ModifierDown(Modifier::Ctrl)]
        );
        assert_eq!(
            p.plan(&sc("ctrl+shift+tab")),
            vec![
                Action::ModifierDown(Modifier::Shift),
                Action::KeyTap(Key::Named(NamedKey::Tab)),
                Action::ModifierUp(Modifier::Shift),
            ]
        );
        p.plan(&InputEvent::MouseButton {
            button: MouseButton::Left,
            action: ButtonAction::Press,
        });
        assert_eq!(
            p.release_all(),
            vec![
                Action::ButtonUp(MouseButton::Left),
                Action::ModifierUp(Modifier::Ctrl)
            ]
        );
        assert_eq!(p.release_all(), vec![]);
    }

    #[test]
    fn small_moves_add_up() {
        let mut p = Planner::default();
        assert_eq!(p.plan(&InputEvent::MouseMove { dx: 0.4, dy: -0.6 }), vec![]);
        assert_eq!(
            p.plan(&InputEvent::MouseMove { dx: 0.7, dy: -0.6 }),
            vec![Action::MoveBy { dx: 1, dy: -1 }]
        );
        assert_eq!(
            p.plan(&InputEvent::Scroll { dx: 0.0, dy: 2.5 }),
            vec![Action::Scroll { dx: 0, dy: 2 }]
        );
        assert_eq!(
            p.plan(&InputEvent::MouseMove {
                dx: f32::NAN,
                dy: 0.0
            }),
            vec![]
        );
    }

    #[test]
    fn clicks() {
        let mut p = Planner::default();
        let click = |a| InputEvent::MouseButton {
            button: MouseButton::Right,
            action: a,
        };
        assert_eq!(p.plan(&click(ButtonAction::Click)).len(), 2);
        assert_eq!(p.plan(&click(ButtonAction::DoubleClick)).len(), 4);
    }

    #[test]
    fn every_default_button_maps_to_a_key() {
        for b in sofadesk_core::presets::default_buttons() {
            let _ = enigo_key(b.shortcut.key);
        }
        assert_eq!(function_key(24), enigo::Key::F24);
    }
}
