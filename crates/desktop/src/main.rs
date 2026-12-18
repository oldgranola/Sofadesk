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

use clap::Parser;
use eframe::egui;
use sofadesk_core::identity::{self, DeviceId};
use sofadesk_core::message::DeviceKind;
use sofadesk_core::net::transfer;
use sofadesk_core::net::{
    DEFAULT_DISCOVERY_PORT, DEFAULT_QUIC_PORT, FoundVia, NodeConfig, PeerInfo,
};
use sofadesk_service::{Event, Host, HostConfig, PairPrompt, human_size, is_wayland};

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
            .with_min_inner_size([380.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SofaDesk",
        options,
        Box::new(|cc| Ok(Box::new(App::new(args, cc.egui_ctx.clone())))),
    )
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
    start_error: Option<String>,
    dry_run: bool,
    events: mpsc::Receiver<Event>,
    prompts: VecDeque<PairPrompt>,
    activity: VecDeque<Line>,
    /// Devices connected right now, by their "name (id)" label.
    connected: Vec<String>,
    /// A paired device waiting for "Forget?" to be confirmed.
    confirm_forget: Option<(DeviceId, String)>,
    /// Files chosen in the file picker, for a connection.
    picked_tx: mpsc::Sender<(u64, Vec<PathBuf>)>,
    picked_rx: mpsc::Receiver<(u64, Vec<PathBuf>)>,
    /// The file picker is open.
    picking: bool,
    /// The file being sent now: (name, device, fraction sent).
    sending: Option<(String, String, f32)>,
    /// Devices from the last search (None before the first one).
    found: Option<Vec<PeerInfo>>,
    searching: bool,
    /// An IP address typed into the search box.
    address: String,
    /// Pairing started from this PC: who, and the code once connected.
    outgoing: Option<(String, Option<String>)>,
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
        let (picked_tx, picked_rx) = mpsc::channel();
        let mut app = Self {
            picked_tx,
            picked_rx,
            picking: false,
            sending: None,
            found: None,
            searching: false,
            address: String::new(),
            outgoing: None,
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
            Ok(host) => app.host = Some(host),
            Err(e) => app.start_error = Some(e),
        }
        if is_wayland() && !app.dry_run {
            app.note(
                "This desktop uses Wayland: remote mouse and keyboard may not work yet. \
                 Linux Mint Cinnamon's normal (X11) session is supported.",
                true,
            );
        }
        app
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
                }
                Event::Disconnected { who } => {
                    if let Some(i) = self.connected.iter().position(|w| *w == who) {
                        self.connected.remove(i);
                    }
                    self.note(format!("{who} disconnected"), false);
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
                Event::Receiving { who, name, size } => self.note(
                    format!("Receiving {name} ({}) from {who}", human_size(size)),
                    false,
                ),
                Event::Saved { who, path } => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    self.note(
                        format!("Saved {} from {who}", name.unwrap_or_default()),
                        false,
                    );
                }
                Event::NotSaved { who, error } => {
                    self.note(format!("A file from {who} was not saved: {error}"), true)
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
                    self.sending = Some((name, who, 0.0));
                }
                Event::SendProgress {
                    who,
                    name,
                    sent,
                    total,
                } => {
                    let fraction = if total == 0 {
                        1.0
                    } else {
                        sent as f32 / total as f32
                    };
                    self.sending = Some((name, who, fraction));
                }
                Event::Sent { who, name } => {
                    self.sending = None;
                    self.note(format!("{name} arrived on {who}"), false);
                }
                Event::NotSent { who, name, reason } => {
                    self.sending = None;
                    self.note(format!("{name} was not sent to {who}: {reason}"), true);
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
        while let Ok((session_id, files)) = self.picked_rx.try_recv() {
            self.picking = false;
            if files.is_empty() {
                continue;
            }
            if let Some(host) = &self.host {
                let _runtime = self.runtime.enter();
                host.send_files(session_id, files);
            }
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

    /// "Find devices": search the network and pair with what is found.
    fn find_devices(&mut self, ui: &mut egui::Ui) {
        if self.host.is_none() {
            return;
        }
        ui.heading("Find devices");
        let mut search = false;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.searching, egui::Button::new("Search"))
                .clicked()
            {
                search = true;
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.address)
                    .hint_text("IP address (optional)")
                    .desired_width(160.0),
            );
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                search = true;
            }
            if self.searching {
                ui.spinner();
                ui.label("Searching...");
            }
        });
        if search && !self.searching {
            self.search();
        }
        let mut pair = None;
        match &self.found {
            None => {
                ui.label("Search for PCs and phones running SofaDesk on this network.");
            }
            Some(list) => {
                let seen: Vec<&PeerInfo> = list
                    .iter()
                    .filter(|p| p.via != FoundVia::PairedList)
                    .collect();
                if seen.is_empty() && !self.searching {
                    ui.label(
                        "Nothing found. Check that SofaDesk is open on the other device and \
                         that it is on the same network, or type its IP address.",
                    );
                }
                for peer in seen {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(peer.label()).strong());
                        ui.label(kind_label(peer.kind));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if peer.paired {
                                ui.label("paired");
                            } else if ui
                                .add_enabled(self.outgoing.is_none(), egui::Button::new("Pair"))
                                .clicked()
                            {
                                pair = Some(peer.clone());
                            }
                        });
                    });
                }
            }
        }
        if let Some(peer) = pair
            && let Some(host) = &self.host
        {
            let _runtime = self.runtime.enter();
            self.outgoing = Some((peer.label(), None));
            host.pair_with(peer);
        }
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
    /// person); the chosen files come back through `picked_rx`.
    fn pick_files(&mut self, session_id: u64, who: &str) {
        if self.picking {
            return;
        }
        self.picking = true;
        let tx = self.picked_tx.clone();
        let ctx = self.ctx.clone();
        let title = format!("Send files to {who}");
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new()
                .set_title(title)
                .pick_files()
                .unwrap_or_default();
            let _ = tx.send((session_id, files));
            ctx.request_repaint();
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
                        "Received files go to {}",
                        host.downloads().display()
                    ));
                });
                if ui.button("Open downloads folder").clicked() {
                    let dir = host.downloads().clone();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = open::that_detached(dir);
                }
            }
            (None, Some(error)) => {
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

    fn devices(&mut self, ui: &mut egui::Ui) {
        let Some(host) = &self.host else { return };
        ui.heading("Paired devices");
        let paired = host.paired();
        if paired.is_empty() {
            ui.label(
                "None yet. Use Find devices below, or open SofaDesk on your phone and tap this PC.",
            );
        }
        let connected = host.connected();
        let mut forget = None;
        let mut send_to = None;
        for device in &paired {
            let Some(id) = device.device_id() else {
                continue;
            };
            let link = connected.iter().find(|c| c.device_id == id && c.paired);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&device.name).strong());
                ui.label(if link.is_some() {
                    "connected"
                } else {
                    "not connected"
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Forget").clicked() {
                        forget = Some((id, device.name.clone()));
                    }
                    if let Some(link) = link {
                        let busy = self.picking || self.sending.is_some();
                        if ui
                            .add_enabled(!busy, egui::Button::new("Send files..."))
                            .on_hover_text("Choose files on this PC to send to the phone")
                            .clicked()
                        {
                            send_to = Some((link.session_id, device.name.clone()));
                        }
                    }
                });
            });
        }
        if !paired.is_empty() && connected.iter().all(|c| !c.paired) {
            ui.label("To send files to a phone, open SofaDesk on it so it connects.");
        }
        if let Some((name, who, fraction)) = &self.sending {
            ui.label(format!("Sending {name} to {who}"));
            ui.add(egui::ProgressBar::new(*fraction).show_percentage());
        }
        if forget.is_some() {
            self.confirm_forget = forget;
        }
        if let Some((session_id, name)) = send_to {
            self.pick_files(session_id, &name);
        }
    }

    fn activity_list(&self, ui: &mut egui::Ui) {
        ui.heading("Activity");
        if self.activity.is_empty() {
            ui.label("Nothing yet.");
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for line in &self.activity {
                    let text = format!("{}  {}", ago(line.at), line.text);
                    if line.problem {
                        ui.colored_label(ui.visuals().error_fg_color, text);
                    } else {
                        ui.label(text);
                    }
                }
            });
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
        egui::CentralPanel::default().show(ui, |ui| {
            self.header(ui);
            ui.separator();
            self.devices(ui);
            ui.separator();
            self.find_devices(ui);
            ui.separator();
            self.activity_list(ui);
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
async fn start(args: Args, ui_tx: mpsc::Sender<Event>, ctx: egui::Context) -> Result<Host, String> {
    let dir = match args.config_dir {
        Some(d) => d,
        None => identity::default_settings_dir().map_err(|e| e.to_string())?,
    };
    let name = args
        .name
        .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
    let mut node = NodeConfig::listener(dir, name, DeviceKind::Desktop);
    node.quic_port = args.port;
    node.discovery_port = args.discovery_port;
    let config = HostConfig {
        node,
        downloads: args
            .downloads
            .unwrap_or_else(transfer::default_download_dir),
        dry_run: args.dry_run,
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let host = Host::start(config, tx).await.map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if ui_tx.send(event).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    Ok(host)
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
