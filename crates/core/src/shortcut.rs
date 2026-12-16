//! Keyboard shortcuts, written as text like `alt+super+8` or `ctrl+shift+tab`.
//!
//! Buttons on the phone send a [`Shortcut`]; the PC service presses it. Text
//! form is used in settings files and on the command line, so people can edit
//! which keys a button sends.
//!
//! Rules: parts are joined with `+`, case does not matter, modifiers come
//! first, and the last part is the key. Use `plus` for the `+` key itself.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Which modifier keys are held down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows / Super / Command key.
    pub super_key: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        super_key: false,
    };

    pub fn is_empty(&self) -> bool {
        *self == Self::NONE
    }
}

/// Keys that are not a single printable character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NamedKey {
    Escape,
    Enter,
    Tab,
    Backspace,
    Delete,
    Insert,
    Space,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// F1 to F24.
    F(u8),
    VolumeUp,
    VolumeDown,
    Mute,
    PlayPause,
    BrowserBack,
    BrowserForward,
}

/// One key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Key {
    /// A printable character, such as `8`, `=` or `t`. Letters are stored lower case.
    Char(char),
    Named(NamedKey),
}

/// A key plus the modifiers held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Shortcut {
    pub modifiers: Modifiers,
    pub key: Key,
}

/// Why a shortcut could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShortcutError {
    #[error("the shortcut is empty")]
    Empty,
    #[error("\"{0}\" is not a key name SofaDesk knows")]
    UnknownKey(String),
    #[error("\"{0}\" is a modifier and cannot be the last part; add a key after it")]
    ModifierAsKey(String),
    #[error("\"{0}\" appears more than once")]
    Repeated(String),
    #[error("an empty part was found; use \"plus\" for the + key")]
    EmptyPart,
}

const NAMED: &[(&str, NamedKey)] = &[
    ("esc", NamedKey::Escape),
    ("escape", NamedKey::Escape),
    ("enter", NamedKey::Enter),
    ("return", NamedKey::Enter),
    ("tab", NamedKey::Tab),
    ("backspace", NamedKey::Backspace),
    ("delete", NamedKey::Delete),
    ("del", NamedKey::Delete),
    ("insert", NamedKey::Insert),
    ("space", NamedKey::Space),
    ("left", NamedKey::Left),
    ("right", NamedKey::Right),
    ("up", NamedKey::Up),
    ("down", NamedKey::Down),
    ("home", NamedKey::Home),
    ("end", NamedKey::End),
    ("pageup", NamedKey::PageUp),
    ("pagedown", NamedKey::PageDown),
    ("volumeup", NamedKey::VolumeUp),
    ("volumedown", NamedKey::VolumeDown),
    ("mute", NamedKey::Mute),
    ("playpause", NamedKey::PlayPause),
    ("browserback", NamedKey::BrowserBack),
    ("browserforward", NamedKey::BrowserForward),
];

const CHAR_NAMES: &[(&str, char)] = &[
    ("plus", '+'),
    ("minus", '-'),
    ("equals", '='),
    ("equal", '='),
    ("comma", ','),
    ("period", '.'),
    ("slash", '/'),
];

fn named_key_text(k: NamedKey) -> String {
    match k {
        NamedKey::F(n) => format!("f{n}"),
        NamedKey::Escape => "esc".into(),
        other => NAMED
            .iter()
            .find(|(_, v)| *v == other)
            .map(|(n, _)| (*n).to_string())
            .unwrap_or_default(),
    }
}

impl FromStr for Key {
    type Err = ShortcutError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.trim().to_lowercase();
        if lower.is_empty() {
            return Err(ShortcutError::EmptyPart);
        }
        if let Some((_, k)) = NAMED.iter().find(|(n, _)| *n == lower) {
            return Ok(Key::Named(*k));
        }
        if let Some((_, c)) = CHAR_NAMES.iter().find(|(n, _)| *n == lower) {
            return Ok(Key::Char(*c));
        }
        if let Some(num) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
            if (1..=24).contains(&num) {
                return Ok(Key::Named(NamedKey::F(num)));
            }
        }
        let mut chars = lower.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if !c.is_control() && c != '+' => Ok(Key::Char(c)),
            _ => Err(ShortcutError::UnknownKey(s.trim().to_string())),
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Char('+') => f.write_str("plus"),
            Key::Char(c) => write!(f, "{c}"),
            Key::Named(k) => f.write_str(&named_key_text(*k)),
        }
    }
}

fn modifier_slot<'a>(m: &'a mut Modifiers, name: &str) -> Option<&'a mut bool> {
    match name {
        "ctrl" | "control" => Some(&mut m.ctrl),
        "alt" => Some(&mut m.alt),
        "shift" => Some(&mut m.shift),
        "super" | "win" | "meta" | "cmd" => Some(&mut m.super_key),
        _ => None,
    }
}

impl FromStr for Shortcut {
    type Err = ShortcutError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            return Err(ShortcutError::Empty);
        }
        let parts: Vec<&str> = s.split('+').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return Err(ShortcutError::EmptyPart);
        }
        let (last, mods) = parts.split_last().expect("not empty");
        let mut modifiers = Modifiers::NONE;
        for m in mods {
            let lower = m.to_lowercase();
            let slot = modifier_slot(&mut modifiers, &lower)
                .ok_or_else(|| ShortcutError::UnknownKey((*m).to_string()))?;
            if *slot {
                return Err(ShortcutError::Repeated((*m).to_string()));
            }
            *slot = true;
        }
        if modifier_slot(&mut Modifiers::default(), &last.to_lowercase()).is_some() {
            return Err(ShortcutError::ModifierAsKey((*last).to_string()));
        }
        Ok(Shortcut {
            modifiers,
            key: last.parse()?,
        })
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = self.modifiers;
        for (on, name) in [
            (m.ctrl, "ctrl"),
            (m.alt, "alt"),
            (m.shift, "shift"),
            (m.super_key, "super"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        write!(f, "{}", self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sc(s: &str) -> Shortcut {
        s.parse().unwrap()
    }

    #[test]
    fn parses_the_fork_buttons() {
        let lens = sc("Alt+Super+8");
        assert!(lens.modifiers.alt && lens.modifiers.super_key);
        assert!(!lens.modifiers.ctrl && !lens.modifiers.shift);
        assert_eq!(lens.key, Key::Char('8'));
        assert_eq!(sc("alt+super+=").key, Key::Char('='));
        assert_eq!(sc("alt+super+equals"), sc("alt+super+="));
        assert_eq!(sc("alt+super+minus").key, Key::Char('-'));
        assert_eq!(sc("alt+left").key, Key::Named(NamedKey::Left));
        assert_eq!(sc("esc").key, Key::Named(NamedKey::Escape));
        assert_eq!(sc("F11").key, Key::Named(NamedKey::F(11)));
    }

    #[test]
    fn text_round_trips_in_a_standard_order() {
        for (input, canonical) in [
            ("Super+Alt+8", "alt+super+8"),
            ("shift+ctrl+tab", "ctrl+shift+tab"),
            ("ctrl+plus", "ctrl+plus"),
            ("escape", "esc"),
            ("f5", "f5"),
            ("ctrl+T", "ctrl+t"),
            ("pageup", "pageup"),
        ] {
            let parsed = sc(input);
            assert_eq!(parsed.to_string(), canonical, "for {input}");
            assert_eq!(sc(canonical), parsed);
        }
    }

    #[test]
    fn rejects_bad_text() {
        assert_eq!("".parse::<Shortcut>(), Err(ShortcutError::Empty));
        assert_eq!("ctrl+".parse::<Shortcut>(), Err(ShortcutError::EmptyPart));
        assert_eq!(
            "ctrl+alt".parse::<Shortcut>(),
            Err(ShortcutError::ModifierAsKey("alt".into()))
        );
        assert_eq!(
            "alt+alt+x".parse::<Shortcut>(),
            Err(ShortcutError::Repeated("alt".into()))
        );
        assert_eq!(
            "hyper+x".parse::<Shortcut>(),
            Err(ShortcutError::UnknownKey("hyper".into()))
        );
        assert_eq!(
            "f25".parse::<Shortcut>(),
            Err(ShortcutError::UnknownKey("f25".into()))
        );
        assert_eq!(
            "banana".parse::<Shortcut>(),
            Err(ShortcutError::UnknownKey("banana".into()))
        );
    }
}
