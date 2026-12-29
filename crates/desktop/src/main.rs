//! `sofadesk-desktop`: the SofaDesk window for the PC.
//!
//! Runs the PC service (the same one as `sofadeskd`) inside the window, so no
//! terminal is needed. Shows this PC's name, asks about pairing in a popup
//! with the 6-digit code, lists paired devices (with Forget) and recent
//! activity. Closing the window stops the service.

// No black console window behind the SofaDesk window on Windows (release builds).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Instant;

mod picker;
mod tabs;

use clap::Parser;
use eframe::egui;
use picker::{Picked, Picker};
use sofadesk_core::identity::{self, DeviceId};
use sofadesk_core::message::DeviceKind;
use sofadesk_core::net::{
    DEFAULT_DISCOVERY_PORT, DEFAULT_QUIC_PORT, NetError, NodeConfig, PeerInfo,
};
use sofadesk_service::{
    Event, Host, HostConfig, PairPrompt, SaveRules, human_size, untested_wayland_note,
};

/// How many activity lines to keep.
const ACTIVITY_LINES: usize = 100;

#[derive(Parser)]
#[command(
    name = "sofadesk-desktop",
    version,
    about = "SofaDesk window: lets paired devices control this PC"
)]
struct Args {
    /// Settings folder (default: ~/.config/sofadesk).
    #[arg(long, value_name = "FOLDER")]
    config_dir: Option<PathBuf>,
    /// This PC's name as others see it (default: the computer's name).
    #[arg(long)]
    name: Option<String>,
    /// Port for encrypted connections.
    #[arg(long, default_value_t = DEFAULT_QUIC_PORT)]
    port: u16,
    /// Port for the "who is there?" search.
    #[arg(long, default_value_t = DEFAULT_DISCOVERY_PORT)]
    discovery_port: u16,
    /// Folder for received files (default: ~/Downloads/SofaDesk).
    #[arg(long, value_name = "FOLDER")]
    downloads: Option<PathBuf>,
    /// Show received input instead of performing it (for testing).
    #[arg(long)]
    dry_run: bool,
}

fn main() -> eframe::Result {
    let args = Args::parse();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SofaDesk")
            .with_app_id("sofadesk")
            .with_inner_size([520.0, 640.0])
            .with_min_inner_size([380.0, 420.0])
            // Title bar, taskbar and Alt+Tab icon. (On Wayland the desktop
            // takes it from the installed sofadesk.desktop entry instead.)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../assets/icon/png/256.png"
                ))
                .expect("built-in icon is a valid PNG"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "SofaDesk",
        options,
        Box::new(|cc| Ok(Box::new(App::new(args, cc.egui_ctx.clone())))),
    )
}

/// Files on their way to a device, sent one after another.
struct Batch {
    who: String,
    count: usize,
    /// Files started so far (1 while the first is sending).
    index: usize,
    /// The file sending now, its size, and bytes of it sent.
    name: String,
    file_size: u64,
    file_sent: u64,
    /// Every byte of the current file is out; the device is checking it.
    waiting: bool,
    total_bytes: u64,
    /// Bytes of the files already finished.
    done_bytes: u64,
    arrived: usize,
    /// "name: reason" for each file that did not arrive.
    failed: Vec<String>,
}

impl Batch {
    fn file_fraction(&self) -> f32 {
        fraction(self.file_sent, self.file_size)
    }

    fn total_fraction(&self) -> f32 {
        fraction(self.done_bytes + self.file_sent, self.total_bytes)
    }

    fn finished(&self) -> bool {
        self.arrived + self.failed.len() >= self.count
    }
}

/// How the last batch of files went, shown at the top of every tab until
/// closed.
struct Banner {
    text: String,
    /// Files that did not arrive, and why.
    details: Vec<String>,
    ok: bool,
}

/// `part` of `whole`, from 0 to 1 (1 when `whole` is 0).
fn fraction(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        1.0
    } else {
        (part as f64 / whole as f64).clamp(0.0, 1.0) as f32
    }
}

/// Whether files can be dragged onto the window. The window library does not
/// support that yet when it runs directly on Wayland.
fn can_drop_files() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    !cfg!(target_os = "linux") || !(set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET"))
}

/// One line in the activity list.
struct Line {
    at: Instant,
    text: String,
    problem: bool,
}

struct App {
    runtime: tokio::runtime::Runtime,
    host: Option<Host>,
    /// Why the service did not start, if it did not.
    start_error: Option<StartError>,
    dry_run: bool,
    events: mpsc::Receiver<Event>,
    prompts: VecDeque<PairPrompt>,
    activity: VecDeque<Line>,
    /// Devices connected right now, by their "name (id)" label.
    connected: Vec<String>,
    /// A paired device waiting for "Forget?" to be confirmed.
    confirm_forget: Option<(DeviceId, String)>,
    /// The desktop's file or folder window, for the Send and Settings tabs.
    picker: Picker,
    /// The Send tab's "Files to send" list, with each file's size.
    to_send: Vec<(PathBuf, u64)>,
    /// Files being sent now.
    batch: Option<Batch>,
    /// How the last batch went, until closed.
    banner: Option<Banner>,
    /// The file arriving now: (name, from whom, fraction received).
    receiving: Option<(String, String, f32)>,
    /// Devices from the last search (None before the first one).
    found: Option<Vec<PeerInfo>>,
    searching: bool,
    /// An IP address typed into the search box.
    address: String,
    /// Pairing started from this PC: who, and the code once connected.
    outgoing: Option<(String, Option<String>)>,
    tab: tabs::Tab,
    /// The device the Remote and Send tabs use.
    target: Option<DeviceId>,
    /// The Remote tab's typing box.
    typing: String,
    /// The Send tab's text box.
    note_text: String,
    /// Files sent and received, for the Send tab.
    transfers: VecDeque<Line>,
    /// The paired device last connected with Connect, to reconnect once if
    /// the link drops by itself.
    reconnect: Option<PeerInfo>,
    /// A reconnect was already tried since the last good connection.
    retried: bool,
    /// The settings folder, where the Settings tab saves.
    settings_dir: Option<PathBuf>,
    ctx: egui::Context,
}

impl App {
    fn new(args: Args, ctx: egui::Context) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("start the background runtime");
        let (ui_tx, ui_rx) = mpsc::channel();
        let mut app = Self {
            picker: Picker::new(),
            to_send: Vec::new(),
            batch: None,
            banner: None,
            receiving: None,
            found: None,
            searching: false,
            address: String::new(),
            outgoing: None,
            tab: tabs::Tab::default(),
            target: None,
            typing: String::new(),
            note_text: String::new(),
            transfers: VecDeque::new(),
            reconnect: None,
            retried: false,
            settings_dir: None,
            ctx: ctx.clone(),
            runtime,
            host: None,
            start_error: None,
            dry_run: args.dry_run,
            events: ui_rx,
            prompts: VecDeque::new(),
            activity: VecDeque::new(),
            connected: Vec::new(),
            confirm_forget: None,
        };
        match app.runtime.block_on(start(args, ui_tx, ctx)) {
            Ok((host, dir)) => {
                app.settings_dir = Some(dir);
                app.host = Some(host);
            }
            Err(e) => app.start_error = Some(e),
        }
        if let Some(note) = untested_wayland_note()
            && !app.dry_run
        {
            app.note(note, true);
        }
        app
    }

    /// Adds a line to the Send tab's list (and to Activity).
    fn transfer(&mut self, text: impl Into<String>, problem: bool) {
        let text = text.into();
        self.transfers.push_front(Line {
            at: Instant::now(),
            text: text.clone(),
            problem,
        });
        self.transfers.truncate(ACTIVITY_LINES);
        self.note(text, problem);
    }

    fn note(&mut self, text: impl Into<String>, problem: bool) {
        self.activity.push_front(Line {
            at: Instant::now(),
            text: text.into(),
            problem,
        });
        self.activity.truncate(ACTIVITY_LINES);
    }

    /// Takes in what the service reported since the last frame.
    fn take_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Connected { who, paired } => {
                    self.note(
                        format!(
                            "{who} connected{}",
                            if paired { "" } else { " (not paired)" }
                        ),
                        false,
                    );
                    self.connected.push(who);
                    if let (Some(peer), Some(host)) = (&self.reconnect, &self.host)
                        && host
                            .connected()
                            .iter()
                            .any(|c| c.device_id == peer.id && c.paired)
                    {
                        // A good connection again: a later drop may retry once more.
                        self.retried = false;
                    }
                }
                Event::Disconnected { who, id } => {
                    if let Some(i) = self.connected.iter().position(|w| *w == who) {
                        self.connected.remove(i);
                    }
                    self.note(format!("{who} disconnected"), false);
                    self.reconnect_once(id, &who);
                }
                Event::PairRequest(prompt) => {
                    self.note(format!("{} asked to pair", prompt.who), false);
                    self.prompts.push_back(prompt);
                }
                Event::Paired { who } => self.note(format!("Paired with {who}"), false),
                Event::Declined { who } => self.note(format!("Declined pairing with {who}"), false),
                Event::PairCancelled { who } => {
                    // The device gave up: drop its popup if still showing.
                    self.prompts.retain(|p| p.who != who);
                    self.note(format!("{who} cancelled pairing"), false);
                }
                Event::Receiving { who, name, size } => {
                    self.note(
                        format!("Receiving {name} ({}) from {who}", human_size(size)),
                        false,
                    );
                    self.receiving = Some((name, who, 0.0));
                }
                Event::ReceiveProgress {
                    who,
                    name,
                    received,
                    total,
                } => self.receiving = Some((name, who, fraction(received, total))),
                Event::Saved { who, path } => {
                    self.receiving = None;
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    self.transfer(
                        format!("Received {} from {who}", name.unwrap_or_default()),
                        false,
                    );
                }
                Event::NotSaved { who, error } => {
                    self.receiving = None;
                    self.transfer(format!("A file from {who} was not saved: {error}"), true)
                }
                Event::Opened { who, url } => self.note(format!("{who} opened {url}"), false),
                Event::DryRunInput { description, .. } => {
                    self.note(format!("Would do: {description}"), false)
                }
                Event::Sending { who, name, size } => {
                    self.note(
                        format!("Sending {name} ({}) to {who}", human_size(size)),
                        false,
                    );
                    if let Some(b) = &mut self.batch {
                        b.index += 1;
                        b.name = name;
                        b.file_size = size;
                        b.file_sent = 0;
                        b.waiting = false;
                    }
                }
                Event::SendProgress { sent, total, .. } => {
                    if let Some(b) = &mut self.batch {
                        b.file_size = total;
                        b.file_sent = sent;
                        b.waiting = sent >= total;
                    }
                }
                Event::Sent { who, name } => {
                    self.transfer(format!("Sent {name} to {who}"), false);
                    if let Some(b) = &mut self.batch {
                        b.arrived += 1;
                    }
                    self.file_done();
                }
                Event::NotSent { who, name, reason } => {
                    self.transfer(format!("{name} was not sent to {who}: {reason}"), true);
                    if let Some(b) = &mut self.batch {
                        b.failed.push(format!("{name}: {reason}"));
                    }
                    self.file_done();
                }
                Event::Found(list) => {
                    self.searching = false;
                    self.found = Some(list);
                }
                Event::PairingStarted { who, code } => self.outgoing = Some((who, Some(code))),
                Event::PairedWith { who } => {
                    self.outgoing = None;
                    self.note(format!("Paired with {who}"), false);
                    self.search();
                }
                Event::PairingFailed { who, reason } => {
                    self.outgoing = None;
                    self.note(format!("Not paired with {who}: {reason}"), true);
                }
                Event::Problem(message) => self.note(message, true),
            }
        }
        while let Some(picked) = self.picker.answer() {
            match picked {
                Picked::Files(files) => self.add_files(files),
                Picked::Folder(slot, folder) => self.set_save_folder(slot, folder),
                Picked::Nothing => {}
                Picked::Failed => self.picker_failed(),
            }
        }
    }

    /// Adds files to the "Files to send" list, skipping ones already there.
    /// Folders are skipped with a note.
    fn add_files(&mut self, files: Vec<PathBuf>) {
        let mut folders = 0;
        for path in files {
            if path.is_dir() {
                folders += 1;
                continue;
            }
            if self.to_send.iter().any(|(p, _)| *p == path) {
                continue;
            }
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            self.to_send.push((path, size));
            self.banner = None;
        }
        if folders > 0 {
            self.note(
                "Folders can't be sent yet; add the files inside them instead.",
                true,
            );
        }
    }

    /// Starts sending files to a connected device, one after another.
    fn start_send(&mut self, session_id: u64, who: &str, files: Vec<PathBuf>) -> bool {
        let Some(host) = &self.host else { return false };
        if files.is_empty() || self.batch.is_some() {
            return false;
        }
        let total_bytes = files
            .iter()
            .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
            .sum();
        let count = files.len();
        let started = {
            let _runtime = self.runtime.enter();
            host.send_files(session_id, files)
        };
        if started {
            self.banner = None;
            self.batch = Some(Batch {
                who: who.to_string(),
                count,
                index: 0,
                name: String::new(),
                file_size: 0,
                file_sent: 0,
                waiting: false,
                total_bytes,
                done_bytes: 0,
                arrived: 0,
                failed: Vec::new(),
            });
        }
        started
    }

    /// One file of the batch finished (arrived or not); when it was the
    /// last, shows how the batch went.
    fn file_done(&mut self) {
        let Some(b) = &mut self.batch else { return };
        b.done_bytes += b.file_size;
        b.file_sent = 0;
        b.waiting = false;
        if !b.finished() {
            return;
        }
        let files = |n: usize| {
            if n == 1 {
                "1 file".to_string()
            } else {
                format!("{n} files")
            }
        };
        let text = if b.failed.is_empty() {
            format!("\u{2713} {} arrived on {}", files(b.count), b.who)
        } else if b.arrived == 0 {
            format!("Nothing arrived on {}", b.who)
        } else {
            format!("{} of {} arrived on {}", b.arrived, files(b.count), b.who)
        };
        self.banner = Some(Banner {
            text,
            details: std::mem::take(&mut b.failed),
            ok: b.arrived == b.count,
        });
        self.batch = None;
    }

    /// If a link started here with Connect dropped by itself, tries once to
    /// connect again.
    fn reconnect_once(&mut self, id: DeviceId, who: &str) {
        let Some(host) = &self.host else { return };
        let Some(peer) = self.reconnect.clone().filter(|p| p.id == id) else {
            return;
        };
        let still_connected = host.connected().iter().any(|c| c.device_id == id);
        let still_paired = host.paired().iter().any(|d| d.device_id() == Some(id));
        if self.retried || still_connected || !still_paired {
            return;
        }
        self.retried = true;
        {
            let _runtime = self.runtime.enter();
            host.connect_to(peer);
        }
        self.note(format!("Reconnecting to {who}..."), false);
    }

    /// One line under the tabs naming the connected devices, on every tab.
    fn connected_line(&self, ui: &mut egui::Ui) {
        let Some(host) = &self.host else { return };
        let names: Vec<String> = host
            .connected()
            .into_iter()
            .filter(|c| c.paired)
            .map(|c| c.who)
            .collect();
        if names.is_empty() {
            ui.label(egui::RichText::new("Not connected to any device").weak());
        } else {
            ui.horizontal_wrapped(|ui| {
                // Drawn as a circle: the built-in fonts have no "●" character.
                let size = ui.text_style_height(&egui::TextStyle::Body);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                ui.painter().circle_filled(
                    rect.center(),
                    size * 0.3,
                    egui::Color32::from_rgb(40, 160, 70),
                );
                ui.label(egui::RichText::new(format!("Connected: {}", names.join(", "))).strong());
            });
        }
    }

    /// Starts a search; results arrive as [`Event::Found`].
    fn search(&mut self) {
        let Some(host) = &self.host else { return };
        let _runtime = self.runtime.enter();
        let address = self.address.trim().to_string();
        host.search(if address.is_empty() {
            Vec::new()
        } else {
            vec![address]
        });
        self.searching = true;
    }

    /// The popup while pairing started from this PC waits for the other device.
    fn outgoing_popup(&mut self, ctx: &egui::Context) {
        let Some((who, code)) = self.outgoing.clone() else {
            return;
        };
        let mut cancel = false;
        egui::Modal::new(egui::Id::unique("sofadesk-outgoing")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(format!("Pairing with {who}"));
            match &code {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Connecting...");
                    });
                }
                Some(code) => {
                    ui.label("Accept on the other device if it shows this code:");
                    ui.label(egui::RichText::new(code).size(40.0).monospace().strong());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Waiting for an answer...");
                    });
                }
            }
            ui.add_space(8.0);
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
        if cancel {
            if let Some(host) = &self.host {
                host.cancel_pairing();
            }
            self.outgoing = None;
            self.note(format!("Cancelled pairing with {who}"), false);
        }
    }

    /// Opens the desktop's file picker on its own thread (it waits for the
    /// person); the chosen files come back through `picker`.
    fn pick_files(&mut self) {
        self.picker.open(&self.ctx, || {
            rfd::FileDialog::new()
                .set_title("Add files to send (Ctrl or Shift to pick several)")
                .pick_files()
                .filter(|files| !files.is_empty())
                .map_or(Picked::Nothing, Picked::Files)
        });
    }

    /// Says on every tab that the file or folder window did not open.
    fn picker_failed(&mut self) {
        let text = "The file window did not open";
        self.note(text, true);
        let hint = if can_drop_files() {
            "To send files, drag them from your file manager onto this window."
        } else {
            "Try again, or restart the PC if it keeps happening."
        };
        self.banner = Some(Banner {
            text: text.into(),
            details: vec![hint.into()],
            ok: false,
        });
    }

    fn header(&self, ui: &mut egui::Ui) {
        ui.heading("SofaDesk");
        match (&self.host, &self.start_error) {
            (Some(host), _) => {
                ui.label(format!(
                    "Running as \u{201c}{}\u{201d} ({}). Other devices on this network can find this PC.",
                    host.name(),
                    host.id().short()
                ));
                if self.dry_run {
                    ui.label("Test mode: input is listed below, not performed.");
                }
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "Received files go to {}{}",
                        host.downloads().display(),
                        if host.save_rules().sort_by_type {
                            " (sorted by type: see Settings)"
                        } else {
                            ""
                        }
                    ));
                });
                if ui.button("Open downloads folder").clicked() {
                    let dir = host.downloads().clone();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = open::that_detached(dir);
                }
            }
            (None, Some(StartError::AlreadyRunning(port))) => {
                ui.colored_label(ui.visuals().error_fg_color, "SofaDesk is already running.");
                ui.label(format!(
                    "Another SofaDesk (an open window, sofadeskd, or an older version still \
                     running after an update) is using its network port {port}. \
                     Close the other one, then open SofaDesk again."
                ));
                ui.label(ALREADY_RUNNING_HINT);
            }
            (None, Some(StartError::Other(error))) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("SofaDesk could not start: {error}"),
                );
                ui.label(
                    "If sofadeskd is running in a terminal, stop it there (Ctrl+C) and open this window again.",
                );
            }
            (None, None) => {}
        }
    }

    /// The pairing popup for the oldest waiting request.
    fn pairing_popup(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.prompts.front() else {
            return;
        };
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("sofadesk-pairing")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading("Pairing request");
            ui.label(format!("{} wants to pair with this PC.", prompt.who));
            ui.add_space(8.0);
            ui.label("Check that the other device shows this code:");
            ui.label(
                egui::RichText::new(&prompt.code)
                    .size(40.0)
                    .monospace()
                    .strong(),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Accept").clicked() {
                    answer = Some(true);
                }
                if ui.button("Decline").clicked() {
                    answer = Some(false);
                }
            });
        });
        if let Some(accept) = answer
            && let Some(prompt) = self.prompts.pop_front()
        {
            prompt.answer(accept);
        }
    }

    fn forget_popup(&mut self, ctx: &egui::Context) {
        let Some((id, name)) = self.confirm_forget.clone() else {
            return;
        };
        let mut done = false;
        egui::Modal::new(egui::Id::unique("sofadesk-forget")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.heading(format!("Forget {name}?"));
            ui.label("It will have to pair again before it can control this PC.");
            ui.horizontal(|ui| {
                if ui.button("Forget").clicked() {
                    if let Some(host) = &self.host
                        && let Err(e) = host.unpair(&id)
                    {
                        self.activity.push_front(Line {
                            at: Instant::now(),
                            text: format!("Could not forget {name}: {e}"),
                            problem: true,
                        });
                    }
                    done = true;
                }
                if ui.button("Cancel").clicked() {
                    done = true;
                }
            });
        });
        if done {
            self.confirm_forget = None;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.take_events();
        let ctx = ui.ctx().clone();
        self.dropped_files(&ctx);
        egui::CentralPanel::default().show(ui, |ui| {
            self.header(ui);
            if self.host.is_some() {
                ui.add_space(4.0);
                self.tab_bar(ui);
                self.connected_line(ui);
                self.status_strips(ui);
                ui.separator();
                match self.tab {
                    tabs::Tab::Devices => self.devices_tab(ui),
                    tabs::Tab::Remote => self.remote_tab(ui),
                    tabs::Tab::Send => self.send_tab(ui),
                    tabs::Tab::Activity => self.activity_tab(ui),
                    tabs::Tab::Settings => self.settings_tab(ui),
                }
            }
        });
        self.pairing_popup(&ctx);
        self.outgoing_popup(&ctx);
        self.forget_popup(&ctx);
        // Keep "2 min ago" labels fresh.
        ctx.request_repaint_after(std::time::Duration::from_secs(30));
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // Decline anything still waiting, then stop the service.
        for prompt in self.prompts.drain(..) {
            prompt.answer(false);
        }
        if let Some(host) = self.host.take() {
            self.runtime.block_on(host.shutdown());
        }
    }
}

/// Starts the service and forwards its events to the window, waking it up.
/// Why the service could not start, as shown at the top of the window.
#[derive(Debug)]
enum StartError {
    /// The network port is taken, most likely by another copy of SofaDesk.
    AlreadyRunning(u16),
    Other(String),
}

impl From<String> for StartError {
    fn from(text: String) -> Self {
        StartError::Other(text)
    }
}

/// How to close the other copy, shown with [`StartError::AlreadyRunning`].
#[cfg(windows)]
const ALREADY_RUNNING_HINT: &str = "Find the other SofaDesk window in the taskbar and close it, \
     or end sofadesk-desktop.exe or sofadeskd.exe in Task Manager (Ctrl+Shift+Esc).";
#[cfg(not(windows))]
const ALREADY_RUNNING_HINT: &str = "If you can't find it, this closes every running copy \
     (type it in a terminal): pkill -f sofadesk-desktop";

async fn start(
    args: Args,
    ui_tx: mpsc::Sender<Event>,
    ctx: egui::Context,
) -> Result<(Host, PathBuf), StartError> {
    let dir = match args.config_dir {
        Some(d) => d,
        None => identity::default_settings_dir().map_err(|e| e.to_string())?,
    };
    let name = args
        .name
        .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
    // Save folders from the Settings tab; --downloads wins for the main one.
    let mut save = SaveRules::load(&dir);
    if let Some(folder) = args.downloads {
        save.folder = folder;
    }
    let mut node = NodeConfig::listener(dir.clone(), name, DeviceKind::Desktop);
    node.quic_port = args.port;
    node.discovery_port = args.discovery_port;
    let config = HostConfig {
        node,
        save,
        dry_run: args.dry_run,
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let host = Host::start(config, tx).await.map_err(|e| match e {
        NetError::PortInUse { port, .. } => StartError::AlreadyRunning(port),
        e => StartError::Other(e.to_string()),
    })?;
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if ui_tx.send(event).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    Ok((host, dir))
}

/// "PC", "phone" and so on, for the device list.
fn kind_label(kind: Option<DeviceKind>) -> &'static str {
    match kind {
        Some(DeviceKind::Desktop) => "PC",
        Some(DeviceKind::Laptop) => "laptop",
        Some(DeviceKind::Phone) => "phone",
        Some(DeviceKind::Tablet) => "tablet",
        None => "",
    }
}

/// "just now", "5 min ago", "2 h ago".
fn ago(at: Instant) -> String {
    let secs = at.elapsed().as_secs();
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        _ => format!("{} h ago", secs / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::ago;
    use std::time::{Duration, Instant};

    #[test]
    fn ages_read_well() {
        assert_eq!(ago(Instant::now()), "just now");
        let five = Instant::now() - Duration::from_secs(300);
        assert_eq!(ago(five), "5 min ago");
    }
}
