//! The phone's Lens and zoom buttons on Windows, using Windows' own
//! Magnifier (no AutoHotkey or PowerToys needed).
//!
//! Windows has no public way for one program to steer the built-in
//! Magnifier, so SofaDesk combines three things that are always there:
//!
//! - Lens: if Magnifier is closed, it is started; if it is open, the
//!   Windows+Esc shortcut closes it.
//! - Zoom in / out while Magnifier is open: Windows+Plus / Windows+Minus.
//! - Zoom in / out while Magnifier is closed: the zoom it will open with is
//!   changed in its settings, so zoom never turns the lens on by itself
//!   (the same as on Linux Mint).
//!
//! Magnifier's full-screen view follows the mouse pointer by itself, also
//! when SofaDesk moves the pointer, so no extra script is needed for that.

use std::process::Command;

use sofadesk_core::message::MagnifierAction;
use sofadesk_core::shortcut::Shortcut;

/// Where Magnifier keeps its settings, under HKEY_CURRENT_USER.
const SETTINGS_KEY: &str = r"HKCU\Software\Microsoft\ScreenMagnifier";
/// Magnifier's zoom when it has never been changed, in percent.
pub const DEFAULT_ZOOM: u32 = 200;
/// Magnifier's own zoom step when it has never been changed, in percent.
pub const DEFAULT_STEP: u32 = 100;
/// The least zoom, in percent (100 = normal size).
pub const ZOOM_MIN: u32 = 100;
/// The most zoom Magnifier allows, in percent.
pub const ZOOM_MAX: u32 = 1600;

/// What the caller should do after [`apply`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Already done; a short description such as "lens on".
    Done(String),
    /// Press this shortcut on the PC.
    Press(Shortcut),
}

/// The parts of Windows this module needs (the real system, or a fake in
/// tests).
pub trait System {
    /// Is Magnifier open right now?
    fn magnifier_running(&mut self) -> Result<bool, String>;
    /// Opens Magnifier.
    fn start_magnifier(&mut self) -> Result<(), String>;
    /// Reads one of Magnifier's number settings (None if never set).
    fn get_setting(&mut self, name: &str) -> Result<Option<u32>, String>;
    /// Writes one of Magnifier's number settings.
    fn set_setting(&mut self, name: &str, value: u32) -> Result<(), String>;
}

/// Performs a magnifier action.
pub fn apply(action: MagnifierAction, system: &mut impl System) -> Result<Outcome, String> {
    let running = system.magnifier_running()?;
    let press = |text: &str| Outcome::Press(text.parse().expect("valid built-in shortcut"));
    match (action, running) {
        (MagnifierAction::Toggle, true) => Ok(press("super+esc")),
        (MagnifierAction::Toggle, false) => {
            system.start_magnifier()?;
            Ok(Outcome::Done("lens on".into()))
        }
        (MagnifierAction::ZoomIn, true) => Ok(press("super+equal")),
        (MagnifierAction::ZoomOut, true) => Ok(press("super+minus")),
        (MagnifierAction::ZoomIn | MagnifierAction::ZoomOut, false) => {
            let zoom = system.get_setting("Magnification")?.unwrap_or(DEFAULT_ZOOM);
            let step = system
                .get_setting("ZoomIncrement")?
                .filter(|s| *s > 0)
                .unwrap_or(DEFAULT_STEP);
            let next = if action == MagnifierAction::ZoomIn {
                zoom.saturating_add(step)
            } else {
                zoom.saturating_sub(step)
            }
            .clamp(ZOOM_MIN, ZOOM_MAX);
            system.set_setting("Magnification", next)?;
            Ok(Outcome::Done(format!("zoom {next}% (used next time)")))
        }
    }
}

/// The real Windows, through its built-in `tasklist`, `reg` and `cmd`
/// programs.
pub struct RealSystem;

impl RealSystem {
    fn run(program: &str, args: &[&str]) -> Result<String, String> {
        let mut command = Command::new(program);
        command.args(args);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Don't flash a black console window.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let out = command
            .output()
            .map_err(|e| format!("could not run {program}: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

impl System for RealSystem {
    fn magnifier_running(&mut self) -> Result<bool, String> {
        let out = Self::run(
            "tasklist",
            &["/FI", "IMAGENAME eq Magnify.exe", "/FO", "CSV", "/NH"],
        )?;
        Ok(out.to_ascii_lowercase().contains("magnify.exe"))
    }

    fn start_magnifier(&mut self) -> Result<(), String> {
        // Magnifier must be opened through the shell ("start"); starting it
        // directly is refused because it is allowed to control other windows.
        Self::run("cmd", &["/C", "start", "", "magnify.exe"]).map(|_| ())
    }

    fn get_setting(&mut self, name: &str) -> Result<Option<u32>, String> {
        match Self::run("reg", &["query", SETTINGS_KEY, "/v", name]) {
            Ok(out) => Ok(parse_reg_dword(&out)),
            // `reg query` fails when the value was never set.
            Err(_) => Ok(None),
        }
    }

    fn set_setting(&mut self, name: &str, value: u32) -> Result<(), String> {
        let value = value.to_string();
        Self::run(
            "reg",
            &[
                "add",
                SETTINGS_KEY,
                "/v",
                name,
                "/t",
                "REG_DWORD",
                "/d",
                &value,
                "/f",
            ],
        )
        .map(|_| ())
    }
}

/// Reads the number from `reg query` output such as
/// `    Magnification    REG_DWORD    0xc8`.
fn parse_reg_dword(out: &str) -> Option<u32> {
    out.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let _name = parts.next()?;
        if parts.next()? != "REG_DWORD" {
            return None;
        }
        let value = parts.next()?;
        u32::from_str_radix(value.trim_start_matches("0x"), 16).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake {
        running: bool,
        started: bool,
        settings: HashMap<String, u32>,
    }

    impl System for Fake {
        fn magnifier_running(&mut self) -> Result<bool, String> {
            Ok(self.running)
        }
        fn start_magnifier(&mut self) -> Result<(), String> {
            self.started = true;
            Ok(())
        }
        fn get_setting(&mut self, name: &str) -> Result<Option<u32>, String> {
            Ok(self.settings.get(name).copied())
        }
        fn set_setting(&mut self, name: &str, value: u32) -> Result<(), String> {
            self.settings.insert(name.into(), value);
            Ok(())
        }
    }

    fn pressed(outcome: Outcome) -> String {
        match outcome {
            Outcome::Press(s) => s.to_string(),
            other => panic!("expected a key press, got {other:?}"),
        }
    }

    #[test]
    fn lens_opens_and_closes_magnifier() {
        let mut closed = Fake::default();
        assert_eq!(
            apply(MagnifierAction::Toggle, &mut closed).unwrap(),
            Outcome::Done("lens on".into())
        );
        assert!(closed.started);

        let mut open = Fake {
            running: true,
            ..Fake::default()
        };
        assert_eq!(
            pressed(apply(MagnifierAction::Toggle, &mut open).unwrap()),
            "super+esc"
        );
        assert!(!open.started);
    }

    #[test]
    fn zoom_uses_magnifiers_shortcuts_while_open() {
        let mut open = Fake {
            running: true,
            ..Fake::default()
        };
        assert_eq!(
            pressed(apply(MagnifierAction::ZoomIn, &mut open).unwrap()),
            "super+="
        );
        assert_eq!(
            pressed(apply(MagnifierAction::ZoomOut, &mut open).unwrap()),
            "super+-"
        );
        assert!(open.settings.is_empty());
    }

    #[test]
    fn zoom_while_closed_changes_the_next_zoom_without_opening() {
        let mut closed = Fake::default();
        apply(MagnifierAction::ZoomIn, &mut closed).unwrap();
        assert_eq!(closed.settings["Magnification"], 300);
        assert!(!closed.started);

        closed.settings.insert("ZoomIncrement".into(), 50);
        apply(MagnifierAction::ZoomOut, &mut closed).unwrap();
        assert_eq!(closed.settings["Magnification"], 250);
    }

    #[test]
    fn zoom_stays_within_limits() {
        let mut closed = Fake::default();
        closed.settings.insert("Magnification".into(), 100);
        apply(MagnifierAction::ZoomOut, &mut closed).unwrap();
        assert_eq!(closed.settings["Magnification"], ZOOM_MIN);
        closed.settings.insert("Magnification".into(), 1600);
        apply(MagnifierAction::ZoomIn, &mut closed).unwrap();
        assert_eq!(closed.settings["Magnification"], ZOOM_MAX);
    }

    #[test]
    fn reads_reg_query_output() {
        let out = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\ScreenMagnifier\r\n    Magnification    REG_DWORD    0xc8\r\n\r\n";
        assert_eq!(parse_reg_dword(out), Some(200));
        assert_eq!(parse_reg_dword("nothing here"), None);
    }
}
