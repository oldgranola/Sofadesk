//! Controlling the desktop's screen magnifier directly, for the phone's Lens
//! and zoom buttons.
//!
//! On Linux Mint (Cinnamon) and GNOME the magnifier is driven by two desktop
//! settings: whether it is on, and how much it magnifies. Changing them with
//! `gsettings` works the same on X11 and Wayland, and needs no keyboard
//! shortcut or script. Lens turns the magnifier on and off (raising the zoom
//! to 1.5x if it is at normal size, so the lens shows); zoom in and out change
//! how much it magnifies (also while it is off, ready for next time).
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
/// The magnification Lens starts with when the zoom is at normal size.
pub const LENS_START_ZOOM: f64 = ZOOM_MIN + ZOOM_STEP;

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
            if settings.get(apps, "screen-magnifier-enabled")? == "true" {
                settings.set(apps, "screen-magnifier-enabled", "false")?;
                return Ok("lens off".into());
            }
            let raised = raise_from_normal_size(mag, settings);
            settings.set(apps, "screen-magnifier-enabled", "true")?;
            Ok(if raised {
                format!("lens on, zoom {LENS_START_ZOOM}x")
            } else {
                "lens on".into()
            })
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

/// At normal size the lens would be on but nothing would look different (and
/// 1x is Cinnamon's default), so raise the zoom one step. A higher zoom is the
/// user's choice and stays. Returns whether the zoom was raised; if the setting
/// can't be read or changed, Lens should still work, so that is not an error.
fn raise_from_normal_size(mag: &str, settings: &mut impl Settings) -> bool {
    let at_normal_size = settings
        .get(mag, "mag-factor")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .is_some_and(|zoom| zoom <= ZOOM_MIN);
    at_normal_size
        && settings
            .set(mag, "mag-factor", &format!("{LENS_START_ZOOM:.2}"))
            .is_ok()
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

    fn zoom(s: &mut Fake) -> f64 {
        s.get("org.cinnamon.desktop.a11y.magnifier", "mag-factor")
            .unwrap()
            .parse()
            .unwrap()
    }

    fn lens_is_on(s: &mut Fake) -> bool {
        s.get(
            "org.cinnamon.desktop.a11y.applications",
            "screen-magnifier-enabled",
        )
        .unwrap()
            == "true"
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
    fn lens_on_at_normal_size_raises_the_zoom_so_it_shows() {
        let mut s = cinnamon(false, "1.0");
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::Toggle, &mut s).unwrap(),
            "lens on, zoom 1.5x"
        );
        assert_eq!(zoom(&mut s), 1.5);
        assert!(lens_is_on(&mut s));
    }

    #[test]
    fn lens_on_keeps_a_zoom_that_is_already_higher() {
        for factor in ["1.25", "1.5", "3.0"] {
            let mut s = cinnamon(false, factor);
            apply(Desktop::Cinnamon, MagnifierAction::Toggle, &mut s).unwrap();
            assert_eq!(zoom(&mut s), factor.parse::<f64>().unwrap());
        }
    }

    #[test]
    fn lens_off_leaves_the_zoom_alone() {
        let mut s = cinnamon(true, "1.0");
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::Toggle, &mut s).unwrap(),
            "lens off"
        );
        assert_eq!(zoom(&mut s), 1.0);
    }

    #[test]
    fn lens_still_turns_on_when_the_zoom_cannot_be_read() {
        let mut s = cinnamon(false, "unknown");
        assert_eq!(
            apply(Desktop::Cinnamon, MagnifierAction::Toggle, &mut s).unwrap(),
            "lens on"
        );
        assert!(lens_is_on(&mut s));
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
