//! The window's tabs: Devices, Remote, Send, Activity and Settings.

use eframe::egui;
use sofadesk_core::identity::DeviceId;
use sofadesk_core::message::{ButtonAction, DeviceKind, InputEvent, MouseButton};
use sofadesk_core::net::{FoundVia, PeerInfo};
use sofadesk_core::presets::default_buttons;
use sofadesk_service::{Connected, SaveRules, human_size};

use crate::picker::Picked;
use crate::{App, ago, can_drop_files, kind_label};

/// Which tab is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Devices,
    Remote,
    Send,
    Activity,
    Settings,
}

/// Which save folder the folder picker is choosing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveSlot {
    Main,
    Pictures,
    Videos,
    Music,
    Documents,
}

impl SaveSlot {
    fn label(self) -> &'static str {
        match self {
            Self::Main => "Received files",
            Self::Pictures => "Pictures",
            Self::Videos => "Videos",
            Self::Music => "Music",
            Self::Documents => "Documents",
        }
    }

    fn folder(self, rules: &mut SaveRules) -> &mut std::path::PathBuf {
        match self {
            Self::Main => &mut rules.folder,
            Self::Pictures => &mut rules.pictures,
            Self::Videos => &mut rules.videos,
            Self::Music => &mut rules.music,
            Self::Documents => &mut rules.documents,
        }
    }
}

/// How far the pointer moves per point dragged on the touchpad.
const POINTER_SPEED: f32 = 1.5;
/// Points of mouse-wheel scrolling per scroll step sent.
const SCROLL_POINTS_PER_STEP: f32 = 40.0;

impl App {
    /// The tab buttons along the top.
    pub(crate) fn tab_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Devices, "Devices"),
                (Tab::Remote, "Remote"),
                (Tab::Send, "Send"),
                (Tab::Activity, "Activity"),
                (Tab::Settings, "Settings"),
            ] {
                ui.selectable_value(&mut self.tab, tab, egui::RichText::new(label).size(16.0));
            }
        });
    }

    /// Devices: paired and nearby devices together, with search.
    pub(crate) fn devices_tab(&mut self, ui: &mut egui::Ui) {
        let Some(host) = &self.host else { return };
        let mut search = false;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.searching, egui::Button::new("Search"))
                .on_hover_text("Look for PCs and phones running SofaDesk on this network")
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
        ui.add_space(6.0);

        let paired = host.paired();
        let connected = host.connected();
        let found: Vec<PeerInfo> = self.found.clone().unwrap_or_default();
        let mut action = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if paired.is_empty() && found.iter().all(|p| p.via == FoundVia::PairedList) {
                    ui.label(if self.found.is_none() {
                        "No devices yet. Click Search to find PCs and phones running SofaDesk, \
                         or open SofaDesk on your phone and tap this PC."
                    } else {
                        "Nothing found. Check that SofaDesk is open on the other device and \
                         that it is on the same network, or type its IP address."
                    });
                }
                for device in &paired {
                    let Some(id) = device.device_id() else {
                        continue;
                    };
                    let link = connected.iter().find(|c| c.device_id == id && c.paired);
                    let seen = found
                        .iter()
                        .find(|p| p.id == id && p.via != FoundVia::PairedList);
                    let kind = link
                        .and_then(|l| l.kind)
                        .or(seen.and_then(|p| p.kind))
                        .or(device.kind);
                    let is_phone = matches!(kind, Some(DeviceKind::Phone | DeviceKind::Tablet));
                    device_row(ui, &device.name, kind, |ui| {
                        if ui.button("Forget").clicked() {
                            action = Some(DeviceAction::Forget(id, device.name.clone()));
                        }
                        match link {
                            Some(_) => {
                                if ui.button("Send").clicked() {
                                    action = Some(DeviceAction::Open(id, Tab::Send));
                                }
                                if !is_phone && ui.button("Remote").clicked() {
                                    action = Some(DeviceAction::Open(id, Tab::Remote));
                                }
                                ui.label("connected");
                            }
                            None if is_phone => {
                                ui.label("paired; open SofaDesk on the phone to connect");
                            }
                            None => {
                                if ui.button("Connect").clicked() {
                                    let peer = seen.cloned().unwrap_or(PeerInfo {
                                        id,
                                        name: Some(device.name.clone()),
                                        kind: device.kind,
                                        addrs: device.last_addrs.clone(),
                                        via: FoundVia::PairedList,
                                        paired: true,
                                    });
                                    action = Some(DeviceAction::Connect(peer));
                                }
                                ui.label(if seen.is_some() {
                                    "paired, nearby"
                                } else {
                                    "paired"
                                });
                            }
                        }
                    });
                }
                for peer in found
                    .iter()
                    .filter(|p| !p.paired && p.via != FoundVia::PairedList)
                {
                    device_row(ui, &peer.label(), peer.kind, |ui| {
                        if ui
                            .add_enabled(self.outgoing.is_none(), egui::Button::new("Pair"))
                            .clicked()
                        {
                            action = Some(DeviceAction::Pair(peer.clone()));
                        }
                        ui.label("not paired");
                    });
                }
            });

        if search && !self.searching {
            self.search();
        }
        match action {
            Some(DeviceAction::Forget(id, name)) => self.confirm_forget = Some((id, name)),
            Some(DeviceAction::Open(id, tab)) => {
                self.target = Some(id);
                self.tab = tab;
            }
            Some(DeviceAction::Connect(peer)) => {
                if let Some(host) = &self.host {
                    let _runtime = self.runtime.enter();
                    self.target = Some(peer.id);
                    self.reconnect = Some(peer.clone());
                    self.retried = false;
                    host.connect_to(peer);
                }
            }
            Some(DeviceAction::Pair(peer)) => {
                if let Some(host) = &self.host {
                    let _runtime = self.runtime.enter();
                    self.outgoing = Some((peer.label(), None));
                    host.pair_with(peer);
                }
            }
            None => {}
        }
    }

    /// Picks which connected device the Remote or Send tab uses. Returns it.
    fn device_picker(&mut self, ui: &mut egui::Ui, pcs_only: bool) -> Option<Connected> {
        let host = self.host.as_ref()?;
        let choices: Vec<Connected> = host
            .connected()
            .into_iter()
            .filter(|c| c.paired)
            .filter(|c| {
                !pcs_only || !matches!(c.kind, Some(DeviceKind::Phone | DeviceKind::Tablet))
            })
            .collect();
        if !choices.iter().any(|c| Some(c.device_id) == self.target) {
            self.target = choices.first().map(|c| c.device_id);
        }
        let current = choices
            .iter()
            .find(|c| Some(c.device_id) == self.target)
            .cloned();
        ui.horizontal(|ui| {
            ui.label("Device:");
            egui::ComboBox::from_id_salt(if pcs_only {
                "remote-device"
            } else {
                "send-device"
            })
            .selected_text(
                current
                    .as_ref()
                    .map_or("none connected", |c| c.who.as_str()),
            )
            .show_ui(ui, |ui| {
                for c in &choices {
                    ui.selectable_value(&mut self.target, Some(c.device_id), &c.who);
                }
            });
        });
        current
    }

    /// Remote: control another PC with a touchpad, typing and buttons.
    pub(crate) fn remote_tab(&mut self, ui: &mut egui::Ui) {
        let Some(link) = self.device_picker(ui, true) else {
            ui.add_space(8.0);
            ui.label(
                "Connect to a paired PC on the Devices tab first (click Connect next to it). \
                 That PC needs SofaDesk open.",
            );
            return;
        };
        let session = link.session_id;
        let mut events: Vec<InputEvent> = Vec::new();
        let mut open = None;

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for button in default_buttons() {
                // The window's font has no arrow symbols; use words.
                let label = match button.id.as_str() {
                    "back" => "Back",
                    "forward" => "Forward",
                    _ => button.label.as_str(),
                };
                if ui
                    .button(label)
                    .on_hover_text(format!("{} ({})", button.id, button.shortcut))
                    .clicked()
                {
                    events.push(button.event());
                }
            }
        });

        ui.add_space(6.0);
        let height = (ui.available_height() - 80.0).clamp(140.0, 360.0);
        let (rect, pad) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        let visuals = ui.visuals();
        ui.painter()
            .rect_filled(rect, 8.0, visuals.extreme_bg_color);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Touchpad: drag to move, click, right-click, scroll",
            egui::FontId::proportional(14.0),
            visuals.weak_text_color(),
        );
        if pad.dragged_by(egui::PointerButton::Primary) {
            let d = pad.drag_delta() * POINTER_SPEED;
            if d != egui::Vec2::ZERO {
                events.push(InputEvent::MouseMove { dx: d.x, dy: d.y });
            }
        }
        for (clicked, button) in [
            (pad.clicked(), MouseButton::Left),
            (pad.secondary_clicked(), MouseButton::Right),
            (pad.middle_clicked(), MouseButton::Middle),
        ] {
            if clicked {
                events.push(InputEvent::MouseButton {
                    button,
                    action: ButtonAction::Click,
                });
            }
        }
        if pad.hovered() {
            let d = ui.input(|i| i.smooth_scroll_delta);
            if d != egui::Vec2::ZERO {
                events.push(InputEvent::Scroll {
                    dx: -d.x / SCROLL_POINTS_PER_STEP,
                    dy: -d.y / SCROLL_POINTS_PER_STEP,
                });
            }
        }

        ui.add_space(6.0);
        // Buttons are laid out first, from the right edge, so they always fit;
        // the typing box then takes whatever width is left.
        let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(
            row,
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                for (label, keys) in [("Backspace", "backspace"), ("Enter", "enter")] {
                    if ui.button(label).clicked()
                        && let Ok(shortcut) = keys.parse()
                    {
                        events.push(InputEvent::Shortcut(shortcut));
                    }
                }
                let send = ui.button("Send").clicked();
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.typing)
                        .hint_text("Type here; a web link opens in its browser")
                        .desired_width(ui.available_width()),
                );
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (send || enter) && !self.typing.trim().is_empty() {
                    let text = std::mem::take(&mut self.typing);
                    if is_web_link(&text) {
                        open = Some(text.trim().to_string());
                    } else {
                        events.push(InputEvent::Text(text));
                    }
                }
            },
        );

        if let Some(host) = &self.host {
            for event in events {
                host.send_input(session, event);
            }
            if let Some(url) = &open {
                host.open_url_on(session, url.clone());
            }
        }
        if let Some(url) = open {
            self.note(format!("Opened {url} on {}", link.who), false);
        }
    }

    /// Send: files, text and links to the chosen device.
    pub(crate) fn send_tab(&mut self, ui: &mut egui::Ui) {
        let link = self.device_picker(ui, false);
        if link.is_none() {
            ui.add_space(8.0);
            ui.label(
                "No paired device is connected. Connect to a PC on the Devices tab, or open \
                 SofaDesk on your phone so it connects.",
            );
        }
        let busy = self.picker.is_waiting() || self.batch.is_some();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let label = if self.to_send.is_empty() {
                "Add files..."
            } else {
                "Add more files..."
            };
            if ui
                .add_enabled(!busy, egui::Button::new(label))
                .on_hover_text("Choose files on this PC (any folder or mounted drive)")
                .clicked()
            {
                self.pick_files();
            }
        });
        self.waiting_for_window(ui);
        ui.label(
            egui::RichText::new(
                "Tip: hold Ctrl or Shift in the file window to pick several at once. \
                 You can also drag files onto this window.",
            )
            .small(),
        );
        self.files_to_send(ui, link.as_ref(), busy);
        self.batch_progress(ui);

        let Some(link) = link else {
            self.transfer_list(ui);
            return;
        };
        let is_phone = matches!(link.kind, Some(DeviceKind::Phone | DeviceKind::Tablet));
        ui.add_space(8.0);
        ui.label("Text or a web link:");
        ui.add(
            egui::TextEdit::multiline(&mut self.note_text)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        let text = self.note_text.trim().to_string();
        let link_text = is_web_link(&text);
        let mut send_text = false;
        let mut open_link = false;
        ui.horizontal(|ui| {
            send_text = ui
                .add_enabled(!text.is_empty() && !busy, egui::Button::new("Send text"))
                .on_hover_text("Arrives as a text file in its downloads")
                .clicked();
            if !is_phone {
                open_link = ui
                    .add_enabled(link_text, egui::Button::new("Open link"))
                    .on_hover_text("Opens the link in that PC's browser")
                    .clicked();
            }
        });
        if send_text {
            match write_text_file(&text) {
                Ok(path) => {
                    if self.start_send(link.session_id, &link.who, vec![path]) {
                        self.note_text.clear();
                    }
                }
                Err(e) => self.note(format!("Could not prepare the text: {e}"), true),
            }
        }
        if open_link {
            if let Some(host) = &self.host {
                host.open_url_on(link.session_id, text.clone());
            }
            self.note(format!("Opened {text} on {}", link.who), false);
            self.note_text.clear();
        }
        ui.add_space(8.0);
        self.transfer_list(ui);
    }

    /// The "Files to send" list, with remove buttons and Send.
    fn files_to_send(&mut self, ui: &mut egui::Ui, link: Option<&Connected>, busy: bool) {
        if self.to_send.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Files to send").strong());
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("files-to-send")
            .max_height(150.0)
            .show(ui, |ui| {
                for (i, (path, size)) in self.to_send.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!busy, egui::Button::new("\u{2715}").small())
                            .on_hover_text("Take this file off the list")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string());
                        ui.label(format!("{name}  ({})", human_size(*size)))
                            .on_hover_text(path.display().to_string());
                    });
                }
            });
        if let Some(i) = remove {
            self.to_send.remove(i);
        }
        let n = self.to_send.len();
        let mut send = false;
        let mut clear = false;
        ui.horizontal(|ui| {
            let label = if n == 1 {
                "Send 1 file".to_string()
            } else {
                format!("Send {n} files")
            };
            let hover = match link {
                Some(l) => format!("Send to {}", l.who),
                None => "Connect a device first".to_string(),
            };
            send = ui
                .add_enabled(!busy && link.is_some(), egui::Button::new(label))
                .on_hover_text(hover)
                .on_disabled_hover_text("Connect a device first, or wait for this batch")
                .clicked();
            clear = ui.add_enabled(!busy, egui::Button::new("Clear")).clicked();
        });
        if clear {
            self.to_send.clear();
        }
        if let (true, Some(link)) = (send, link) {
            let files: Vec<_> = self.to_send.iter().map(|(p, _)| p.clone()).collect();
            if self.start_send(link.session_id, &link.who, files) {
                self.to_send.clear();
            }
        }
    }

    /// "File 2 of 5" with a bar for the file and one for the whole batch.
    fn batch_progress(&self, ui: &mut egui::Ui) {
        let Some(b) = &self.batch else { return };
        ui.add_space(6.0);
        if b.index == 0 {
            ui.label(format!("Starting to send to {}...", b.who));
            return;
        }
        ui.label(format!("File {} of {}: {}", b.index, b.count, b.name));
        ui.add(egui::ProgressBar::new(b.file_fraction()).show_percentage());
        if b.waiting {
            ui.label(
                egui::RichText::new(format!("Waiting for {} to confirm it arrived...", b.who))
                    .small(),
            );
        }
        if b.count > 1 {
            ui.label(egui::RichText::new("All files").small());
            ui.add(egui::ProgressBar::new(b.total_fraction()).show_percentage());
        }
    }

    /// Under the tabs on every tab: how the last batch went (until closed),
    /// a small bar while sending, and one while receiving.
    pub(crate) fn status_strips(&mut self, ui: &mut egui::Ui) {
        let mut close = false;
        if let Some(banner) = &self.banner {
            let (fill, text) = if banner.ok {
                (
                    egui::Color32::from_rgb(0xDF, 0xF3, 0xE0),
                    egui::Color32::from_rgb(0x1B, 0x5E, 0x20),
                )
            } else {
                (ui.visuals().extreme_bg_color, ui.visuals().error_fg_color)
            };
            egui::Frame::new()
                .fill(fill)
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&banner.text).color(text).strong());
                            for line in &banner.details {
                                ui.label(egui::RichText::new(line).color(text).small());
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            close = ui
                                .add(
                                    egui::Button::new(egui::RichText::new("\u{2715}").color(text))
                                        .frame(false),
                                )
                                .on_hover_text("Close")
                                .clicked();
                        });
                    });
                });
        }
        if close {
            self.banner = None;
        }
        if let Some(b) = &self.batch
            && self.tab != Tab::Send
            && b.index > 0
        {
            ui.label(
                egui::RichText::new(format!(
                    "Sending file {} of {} to {}",
                    b.index, b.count, b.who
                ))
                .small(),
            );
            ui.add(egui::ProgressBar::new(b.total_fraction()).desired_height(6.0));
        }
        if let Some((name, who, fraction)) = &self.receiving {
            ui.label(egui::RichText::new(format!("Receiving {name} from {who}")).small());
            ui.add(egui::ProgressBar::new(*fraction).show_percentage());
        }
    }

    /// Files dragged onto the window go on the "Files to send" list; while
    /// they hover, says so.
    pub(crate) fn dropped_files(&mut self, ctx: &egui::Context) {
        let (hovering, dropped): (bool, Vec<std::path::PathBuf>) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .filter(|p| !p.as_os_str().is_empty())
                    .collect(),
            )
        });
        if !dropped.is_empty() {
            self.add_files(dropped);
            self.tab = Tab::Send;
        }
        if hovering {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("drop-files"),
            ));
            let rect = ctx.content_rect();
            painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha(160));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drop to add to Files to send",
                egui::FontId::proportional(20.0),
                egui::Color32::WHITE,
            );
        }
    }

    /// Files sent and received, newest first.
    fn transfer_list(&self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label(egui::RichText::new("Sent and received").strong());
        if self.transfers.is_empty() {
            ui.label("Nothing yet.");
        }
        lines(ui, &self.transfers);
    }

    /// Activity: everything that happened, newest first.
    pub(crate) fn activity_tab(&self, ui: &mut egui::Ui) {
        if self.activity.is_empty() {
            ui.label("Nothing yet.");
        }
        lines(ui, &self.activity);
    }
}

enum DeviceAction {
    Forget(DeviceId, String),
    Open(DeviceId, Tab),
    Connect(PeerInfo),
    Pair(PeerInfo),
}

impl App {
    /// Settings: where received files are saved.
    pub(crate) fn settings_tab(&mut self, ui: &mut egui::Ui) {
        let Some(host) = &self.host else { return };
        let mut rules = host.save_rules();
        let before = rules.clone();
        let mut choose = None;

        ui.heading("Received files");
        self.waiting_for_window(ui);
        let picking = self.picker.is_waiting();
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .show(ui, |ui| {
                folder_row(ui, SaveSlot::Main, &rules.folder, picking, &mut choose);
                ui.label(
                    egui::RichText::new("Files go here unless a rule below sends them elsewhere.")
                        .weak(),
                );
                ui.add_space(8.0);

                ui.checkbox(&mut rules.sort_by_type, "Sort by type")
                    .on_hover_text(
                        "Put pictures, videos, music and documents in their own folders",
                    );
                if rules.sort_by_type {
                    ui.indent("by-type", |ui| {
                        for slot in [
                            SaveSlot::Pictures,
                            SaveSlot::Videos,
                            SaveSlot::Music,
                            SaveSlot::Documents,
                        ] {
                            let folder = slot.folder(&mut rules).clone();
                            folder_row(ui, slot, &folder, picking, &mut choose);
                        }
                        ui.label(
                            egui::RichText::new("Anything else goes to the Received files folder.")
                                .weak(),
                        );
                    });
                }
                ui.add_space(8.0);

                ui.checkbox(&mut rules.per_device, "Separate folder for each device")
                    .on_hover_text("Adds a folder named after the device that sent the file");
                ui.add_space(12.0);

                ui.label(egui::RichText::new("Examples").strong());
                for (file, what) in [("photo.jpg", "A photo"), ("notes.pdf", "A PDF")] {
                    ui.label(format!(
                        "{what} from Pixel 8 goes to {}",
                        rules.folder_for(file, "Pixel 8").display()
                    ));
                }
            });

        if rules != before {
            self.apply_save_rules(rules);
        }
        if let Some(slot) = choose {
            self.pick_folder(slot);
        }
    }

    /// Uses new save rules from now on and keeps them for next time.
    pub(crate) fn apply_save_rules(&mut self, rules: SaveRules) {
        let Some(host) = &self.host else { return };
        host.set_save_rules(rules.clone());
        if let Some(dir) = &self.settings_dir
            && let Err(e) = rules.save(dir)
        {
            self.note(format!("Could not save the folder settings: {e}"), true);
        }
    }

    /// A folder chosen in the picker for one of the save folders.
    pub(crate) fn set_save_folder(&mut self, slot: SaveSlot, folder: std::path::PathBuf) {
        let Some(host) = &self.host else { return };
        let mut rules = host.save_rules();
        *slot.folder(&mut rules) = folder.clone();
        self.apply_save_rules(rules);
        self.note(
            format!("{} now go to {}", slot.label(), folder.display()),
            false,
        );
    }

    /// Opens the desktop's folder picker on its own thread.
    fn pick_folder(&mut self, slot: SaveSlot) {
        let Some(host) = &self.host else { return };
        let mut rules = host.save_rules();
        let start = slot.folder(&mut rules).clone();
        self.picker.open(&self.ctx, move || {
            let mut dialog =
                rfd::FileDialog::new().set_title(format!("Folder for {}", slot.label()));
            // Start in the current folder, or the nearest one that exists.
            if let Some(existing) = start.ancestors().find(|p| p.is_dir()) {
                dialog = dialog.set_directory(existing);
            }
            dialog
                .pick_folder()
                .map_or(Picked::Nothing, |folder| Picked::Folder(slot, folder))
        });
    }

    /// While the desktop's file or folder window is awaited: says so, with a
    /// way out in case it never opens.
    fn waiting_for_window(&mut self, ui: &mut egui::Ui) {
        if !self.picker.is_waiting() {
            return;
        }
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Waiting for the file window...");
            if ui
                .button("Stop waiting")
                .on_hover_text("Use this if no file window appears")
                .clicked()
            {
                self.picker.stop_waiting();
            }
        });
        if can_drop_files() && self.tab == Tab::Send {
            ui.label(
                egui::RichText::new(
                    "No window? Press Stop waiting, then drag the files onto this window.",
                )
                .small(),
            );
        }
    }
}

/// "Pictures: /home/john/Pictures/SofaDesk  [Change...] [Open]"
fn folder_row(
    ui: &mut egui::Ui,
    slot: SaveSlot,
    folder: &std::path::Path,
    picking: bool,
    choose: &mut Option<SaveSlot>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(format!("{}:", slot.label())).strong());
        ui.label(folder.display().to_string());
        if ui
            .add_enabled(!picking, egui::Button::new("Change..."))
            .clicked()
        {
            *choose = Some(slot);
        }
        if ui.button("Open").clicked() {
            let _ = std::fs::create_dir_all(folder);
            let _ = open::that_detached(folder);
        }
    });
}

/// One device: name and kind on the left, `buttons` from the right.
fn device_row(
    ui: &mut egui::Ui,
    name: &str,
    kind: Option<DeviceKind>,
    buttons: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(name).strong());
            ui.label(kind_label(kind));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons);
        });
    });
}

fn lines(ui: &mut egui::Ui, list: &std::collections::VecDeque<crate::Line>) {
    egui::ScrollArea::vertical()
        .id_salt(list.as_slices().0.as_ptr() as usize)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for line in list {
                let text = format!("{}  {}", ago(line.at), line.text);
                if line.problem {
                    ui.colored_label(ui.visuals().error_fg_color, text);
                } else {
                    ui.label(text);
                }
            }
        });
}

/// Whether text is a single http(s) link.
fn is_web_link(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with("https://") || t.starts_with("http://")) && !t.contains(char::is_whitespace)
}

/// Saves text as "Shared text <date time>.txt" in a temporary folder.
fn write_text_file(text: &str) -> std::io::Result<std::path::PathBuf> {
    let dir = std::env::temp_dir().join("sofadesk-text");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("Shared text {}.txt", utc_stamp()));
    std::fs::write(&path, text)?;
    Ok(path)
}

/// The current UTC date and time as `2026-12-18 06-40-12`.
fn utc_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}-{:02}-{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Days since 1970-01-01 to (year, month, day), from Howard Hinnant's
/// public-domain date algorithms.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_805), (2026, 12, 18));
    }

    #[test]
    fn web_links_are_recognised() {
        assert!(is_web_link(" https://example.com/a "));
        assert!(!is_web_link("hello"));
        assert!(!is_web_link("https://a b"));
    }
}
