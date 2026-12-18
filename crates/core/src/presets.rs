//! The default remote-control buttons.
//!
//! The first seven match the extra Remote input buttons of the KDE Connect
//! fork (layout and behaviour only; no KDE Connect code is used). The rest are
//! for driving a web browser. Every shortcut can be changed in settings.

use crate::message::{InputEvent, MagnifierAction};
use crate::shortcut::Shortcut;

/// One button on the phone's remote screen.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ButtonPreset {
    /// Stable name used in settings files, such as `zoom-in`.
    pub id: String,
    /// Short label shown on the button.
    pub label: String,
    /// The keys the PC presses.
    pub shortcut: Shortcut,
    /// For the Lens and zoom buttons: control the magnifier directly. The
    /// PC presses `shortcut` instead only if it cannot control its
    /// magnifier directly.
    #[serde(default)]
    pub magnifier: Option<MagnifierAction>,
}

impl ButtonPreset {
    /// The input event this button sends.
    pub fn event(&self) -> InputEvent {
        match self.magnifier {
            Some(action) => InputEvent::Magnifier(action),
            None => InputEvent::Shortcut(self.shortcut),
        }
    }
}

/// The shortcut to press for a magnifier action when the PC cannot control
/// its magnifier directly (the default button's keys).
pub fn magnifier_fallback(action: MagnifierAction) -> Shortcut {
    default_buttons()
        .into_iter()
        .find(|b| b.magnifier == Some(action))
        .map(|b| b.shortcut)
        .expect("every magnifier action has a default button")
}

/// `(id, label, shortcut)` for each default button, in screen order.
const DEFAULTS: &[(&str, &str, &str)] = &[
    // From the KDE Connect fork
    ("back", "←", "alt+left"),
    ("forward", "→", "alt+right"),
    ("escape", "Esc", "esc"),
    ("full-screen", "F11", "f11"),
    ("zoom-out", "Z-", "alt+super+minus"),
    ("zoom-in", "Z+", "alt+super+equals"),
    ("lens", "Lens", "alt+super+8"),
    // Browser control
    ("new-tab", "New tab", "ctrl+t"),
    ("close-tab", "Close tab", "ctrl+w"),
    ("next-tab", "Next tab", "ctrl+tab"),
    ("previous-tab", "Prev tab", "ctrl+shift+tab"),
    ("reload", "Reload", "f5"),
    ("address-bar", "Address", "ctrl+l"),
    ("page-up", "Pg Up", "pageup"),
    ("page-down", "Pg Dn", "pagedown"),
];

/// The default buttons, in screen order.
pub fn default_buttons() -> Vec<ButtonPreset> {
    DEFAULTS
        .iter()
        .map(|(id, label, keys)| ButtonPreset {
            id: (*id).to_string(),
            label: (*label).to_string(),
            shortcut: keys.parse().expect("built-in shortcuts are valid"),
            magnifier: match *id {
                "lens" => Some(MagnifierAction::Toggle),
                "zoom-in" => Some(MagnifierAction::ZoomIn),
                "zoom-out" => Some(MagnifierAction::ZoomOut),
                _ => None,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn defaults_parse_and_ids_are_unique() {
        let buttons = default_buttons();
        assert_eq!(buttons.len(), DEFAULTS.len());
        let ids: HashSet<_> = buttons.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids.len(), buttons.len());
    }

    #[test]
    fn lens_and_zoom_control_the_magnifier_directly() {
        let find = |id: &str| default_buttons().into_iter().find(|b| b.id == id).unwrap();
        assert_eq!(
            find("lens").event(),
            InputEvent::Magnifier(MagnifierAction::Toggle)
        );
        assert_eq!(
            find("zoom-in").event(),
            InputEvent::Magnifier(MagnifierAction::ZoomIn)
        );
        assert!(matches!(find("reload").event(), InputEvent::Shortcut(_)));
        assert_eq!(
            magnifier_fallback(MagnifierAction::Toggle).to_string(),
            "alt+super+8"
        );
    }

    #[test]
    fn fork_buttons_send_the_same_keys_as_the_fork() {
        let find = |id: &str| {
            default_buttons()
                .into_iter()
                .find(|b| b.id == id)
                .unwrap()
                .shortcut
                .to_string()
        };
        assert_eq!(find("lens"), "alt+super+8");
        assert_eq!(find("zoom-in"), "alt+super+=");
        assert_eq!(find("zoom-out"), "alt+super+-");
        assert_eq!(find("back"), "alt+left");
        assert_eq!(find("full-screen"), "f11");
    }
}
