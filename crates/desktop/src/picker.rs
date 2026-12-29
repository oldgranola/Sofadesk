//! Asks the desktop for its file or folder window without freezing SofaDesk.
//!
//! The window belongs to the desktop (on Linux, the XDG portal service). If
//! that service breaks it may never answer, so the wait can be stopped.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::tabs::SaveSlot;

/// An empty answer sooner than this means the window never opened: nobody
/// can see it and press Cancel that fast.
const TOO_FAST: Duration = Duration::from_millis(400);

/// What came back from the file or folder window.
#[derive(Debug, PartialEq)]
pub(crate) enum Picked {
    Files(Vec<PathBuf>),
    Folder(SaveSlot, PathBuf),
    /// Closed without choosing.
    Nothing,
    /// The window did not open.
    Failed,
}

struct Answer {
    id: u64,
    picked: Picked,
}

/// At most one file or folder window at a time.
pub(crate) struct Picker {
    tx: mpsc::Sender<Answer>,
    rx: mpsc::Receiver<Answer>,
    last_id: u64,
    waiting: Option<u64>,
}

impl Picker {
    pub(crate) fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            last_id: 0,
            waiting: None,
        }
    }

    pub(crate) fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Runs `ask`, which opens the window and waits for the person, on its
    /// own thread. Does nothing while another window is awaited.
    pub(crate) fn open(
        &mut self,
        ctx: &egui::Context,
        ask: impl FnOnce() -> Picked + Send + 'static,
    ) {
        if self.is_waiting() {
            return;
        }
        self.last_id += 1;
        let id = self.last_id;
        self.waiting = Some(id);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let asked = Instant::now();
            let picked = judge(ask(), asked.elapsed());
            let _ = tx.send(Answer { id, picked });
            ctx.request_repaint();
        });
    }

    /// Gives up on the window, so another can be opened.
    pub(crate) fn stop_waiting(&mut self) {
        self.waiting = None;
    }

    /// The next answer, if one came in. A choice made after
    /// [`Picker::stop_waiting`] still counts (the window was only slow or
    /// hidden), but a late "nothing" or failure is dropped.
    pub(crate) fn answer(&mut self) -> Option<Picked> {
        while let Ok(Answer { id, picked }) = self.rx.try_recv() {
            let current = self.waiting == Some(id);
            if current {
                self.waiting = None;
            }
            if current || !matches!(picked, Picked::Nothing | Picked::Failed) {
                return Some(picked);
            }
        }
        None
    }
}

/// Tells a window that never opened from one closed without choosing.
fn judge(picked: Picked, took: Duration) -> Picked {
    if picked == Picked::Nothing && took < TOO_FAST {
        Picked::Failed
    } else {
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for_answer(picker: &mut Picker) -> Option<Picked> {
        for _ in 0..200 {
            if let Some(picked) = picker.answer() {
                return Some(picked);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn a_window_that_never_answers_can_be_given_up() {
        let ctx = egui::Context::default();
        let mut picker = Picker::new();
        let (release, stuck) = mpsc::channel::<()>();
        picker.open(&ctx, move || {
            let _ = stuck.recv();
            Picked::Nothing
        });
        assert!(picker.is_waiting());
        assert_eq!(picker.answer(), None);

        picker.stop_waiting();
        assert!(!picker.is_waiting());

        // The next window works, and the old one's late answer is ignored.
        let files = vec![PathBuf::from("/tmp/a.apk")];
        let chosen = files.clone();
        picker.open(&ctx, move || Picked::Files(chosen));
        assert_eq!(wait_for_answer(&mut picker), Some(Picked::Files(files)));
        drop(release);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(picker.answer(), None);
    }

    #[test]
    fn a_late_choice_counts_but_does_not_end_the_newer_wait() {
        let ctx = egui::Context::default();
        let mut picker = Picker::new();
        let (first_go, first) = mpsc::channel::<()>();
        let (second_go, second) = mpsc::channel::<()>();
        let files = vec![PathBuf::from("/tmp/late.txt")];
        let chosen = files.clone();
        picker.open(&ctx, move || {
            let _ = first.recv();
            Picked::Files(chosen)
        });
        picker.stop_waiting();
        picker.open(&ctx, move || {
            let _ = second.recv();
            Picked::Nothing
        });
        drop(first_go);
        assert_eq!(wait_for_answer(&mut picker), Some(Picked::Files(files)));
        assert!(picker.is_waiting());
        drop(second_go);
    }

    #[test]
    fn an_instant_empty_answer_is_a_failure_and_a_slow_one_a_cancel() {
        let fast = Duration::from_millis(20);
        let slow = Duration::from_secs(2);
        assert_eq!(judge(Picked::Nothing, fast), Picked::Failed);
        assert_eq!(judge(Picked::Nothing, slow), Picked::Nothing);
        let files = Picked::Files(vec![PathBuf::from("/tmp/a")]);
        assert!(matches!(judge(files, fast), Picked::Files(_)));
    }
}
