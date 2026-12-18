//! Controlling the desktop's screen magnifier directly, for the phone's Lens
//! and zoom buttons.
//!
//! On Linux Mint (Cinnamon) and GNOME the magnifier is driven by two desktop
//! settings: whether it is on, and how much it magnifies. Changing them with
//! `gsettings` works the same on X11 and Wayland, and needs no keyboard
//! shortcut or script. Lens turns the magnifier on and off; zoom in and out
//! change how much it magnifies (also while it is off, ready for next time).
//!
//! Other Linux desktops get the old keyboard shortcuts instead; see
//! [`sofadesk_core::presets::magnifier_fallback`]. Windows has its own
//! module, [`crate::windows_magnifier`].

use std::process::Command;

use sofadesk_core::message::MagnifierAction;

/// How much one zoom press changes the magnification.
pub const ZOOM_STEP: f64 = 0.5;
/// The least magnification (1 = normal size).
pub const ZOOM_MIN: f64 = 1.0;
/// The most magnification.
pub const ZOOM_MAX: f64 = 10.0;

/// A desktop whose magnifier SofaDesk can control directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desktop {
    Cinnamon,
    Gnome,
}

impl Desktop {
    /// The desktop this program runs in, if its magnifier can be controlled.
    pub fn detect() -> Option<Self> {
        let current = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        Self::from_xdg(&current)
    }

    /// Reads `XDG_CURRENT_DESKTOP`, such as `X-Cinnamon` or `ubuntu:GNOME`.
    pub fn from_xdg(value: &str) -> Option<Self> {
        let names: Vec<String> = value.split(':').map(|n| n.to_ascii_lowercase()).collect();
        if names.iter().any(|n| n.ends_with("cinnamon")) {
            Some(Desktop::Cinnamon)
        } else if names.iter().any(|n| n == "gnome") {
            Some(Desktop::Gnome)
        } else {
            None
        }
    }

    /// Settings group holding "is the magnifier on".
    fn applications_schema(self) -> &'static str {
        match self {
            Desktop::Cinnamon => "org.cinnamon.desktop.a11y.applications",
            Desktop::Gnome => "org.gnome.desktop.a11y.applications",
        }
    }

    /// Settings group holding the magnification.
    fn magnifier_schema(self) -> &'static str {
        match self {
            Desktop::Cinnamon => "org.cinnamon.desktop.a11y.magnifier",
            Desktop::Gnome => "org.gnome.desktop.a11y.magnifier",
        }
    }
}

/// A place to read and write desktop settings (gsettings, or a fake in tests).
pub trait Settings {
    fn get(&mut self, schema: &str, key: &str) -> Result<String, String>;
    fn set(&mut self, schema: &str, key: &str, value: &str) -> Result<(), String>;
}

/// The real desktop settings, through the `gsettings` program.
pub struct GSettings;

impl Settings for GSettings {
    fn get(&mut self, schema: &str, key: &str) -> Result<String, String> {
        let out = Command::new("gsettings")
            .args(["get", schema, key])
            .output()
            .map_err(|e| format!("could not run gsettings: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn set(&mut self, schema: &str, key: &str, value: &str) -> Result<(), String> {
        let out = Command::new("gsettings")
            .args(["set", schema, key, value])
            .output()
            .map_err(|e| format!("could not run gsettings: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(())
    }
}

/// Performs a magnifier action. Returns a short description of what changed,
/// such as "lens on" or "zoom 2.5x".
pub fn apply(
    desktop: Desktop,
    action: MagnifierAction,
    settings: &mut impl Settings,
) -> Result<String, String> {
    let apps = desktop.applications_schema();
    let mag = desktop.magnifier_schema();
    match action {
        MagnifierAction::Toggle => {
            let on = settings.get(apps, "screen-magnifier-enabled")? == "true";
            settings.set(
                apps,
                "screen-magnifier-enabled",
                if on { "false" } else { "true" },
            )?;
            Ok(if on { "lens off" } else { "lens on" }.into())
        }
        MagnifierAction::ZoomIn | MagnifierAction::ZoomOut => {
            let current: f64 = settings
                .get(mag, "mag-factor")?
                .parse()
                .map_err(|_| "the desktop's zoom setting is not a number".to_string())?;
            let step = if action == MagnifierAction::ZoomIn {
                ZOOM_STEP
            } else {
                -ZOOM_STEP
            };
            // Round to the step so odd starting values line up.
            let next =
                (((current + step) / ZOOM_STEP).round() * ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX);
            settings.set(mag, "mag-factor", &format!("{next:.2}"))?;
            Ok(format!("zoom {next}x"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake(HashMap<(String, String), String>);

    impl Settings for Fake {
        fn get(&mut self, schema: &str, key: &str) -> Result<String, String> {
            self.0
                .get(&(schema.into(), key.into()))
                .cloned()
                .ok_or_else(|| format!("no key {key}"))
        }
        fn set(&mut self, schema: &str, key: &str, value: &str) -> Result<(), String> {
            self.0.insert((schema.into(), key.into()), value.into());
            Ok(())
        }
    }

    fn cinnamon(on: bool, factor: &str) -> Fake {
        let mut f = Fake::default();
        f.set(
            "org.cinnamon.desktop.a11y.applications",
            "screen-magnifier-enabled",
            if on { "true" } else { "false" },
        )
        .unwrap();
        f.set("org.cinnamon.desktop.a11y.magnifier", "mag-factor", factor)
            .unwrap();
        f
    }

    #[test]
    fn desktops_are_recognised() {
        assert_eq!(Desktop::from_xdg("X-Cinnamon"), Some(Desktop::Cinnamon));
        assert_eq!(Desktop::from_xdg("ubuntu:GNOME"), Some(Desktop::Gnome));
        assert_eq!(Desktop::from_xdg("KDE"), None);
        assert_eq!(Desktop::from_xdg(""), None);
    }

    #[test]
    fn lens_toggles_on_and_off() {
        let mut s = cinnamon(false, "2.0");
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::Toggle, &mut s).unwrap(),
            "lens on"
        );
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::Toggle, &mut s).unwrap(),
            "lens off"
        );
    }

    #[test]
    fn zoom_changes_magnification_without_turning_the_lens_on() {
        let mut s = cinnamon(false, "2.0");
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::ZoomIn, &mut s).unwrap(),
            "zoom 2.5x"
        );
        assert_eq!(
            s.get(
                "org.cinnamon.desktop.a11y.applications",
                "screen-magnifier-enabled"
            )
            .unwrap(),
            "false"
        );
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::ZoomOut, &mut s).unwrap(),
            "zoom 2x"
        );
    }

    #[test]
    fn zoom_stays_within_limits() {
        let mut s = cinnamon(true, "1.0");
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::ZoomOut, &mut s).unwrap(),
            "zoom 1x"
        );
        let mut s = cinnamon(true, "9.8");
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::ZoomIn, &mut s).unwrap(),
            "zoom 10x"
        );
    }
}
