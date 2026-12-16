//! The default remote-control buttons.
//!
//! The first seven match the extra Remote input buttons of the KDE Connect
//! fork (layout and behaviour only; no KDE Connect code is used). The rest are
//! for driving a web browser. Every shortcut can be changed in settings.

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
