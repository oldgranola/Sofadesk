//! The SofaDesk PC service as a library, shared by the terminal program
//! (`sofadeskd`) and the desktop window (`sofadesk-desktop`).
//!
//! [`Host::start`] starts networking and the input thread, then serves every
//! device that connects. What happens is reported as [`Event`]s on a
//! channel; a pairing request arrives as [`Event::PairRequest`] carrying a
//! [`PairPrompt`] that the program answers (terminal question or popup).

pub mod input;
pub mod magnifier;
pub mod windows_magnifier;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use input::{Action, EnigoOutput, NoOutput, Output, Planner, PrintOutput};
use iroh::endpoint::Connection;
use sofadesk_core::identity::DeviceId;
use sofadesk_core::message::{DeviceKind, InputEvent, MagnifierAction, Message};
use sofadesk_core::net::transfer::{self, Offer, Outgoing, SendOutcome};
use sofadesk_core::net::{
    MessageSender, NetError, Node, NodeConfig, PeerInfo, Session, parse_target,
};
use sofadesk_core::presets;
pub use sofadesk_core::save_rules::SaveRules;
use sofadesk_core::shortcut::Shortcut;
use sofadesk_core::trust::PairedDevice;
use tokio::sync::{Mutex, mpsc::UnboundedSender, oneshot};

/// How long [`Host::search`] listens for answers.
pub const SEARCH_TIME: Duration = Duration::from_secs(3);
/// How long [`Host::pair_with`] waits for the other device's person.
pub const PAIR_WAIT: Duration = Duration::from_secs(120);

/// Settings for the service.
#[derive(Clone, Debug)]
pub struct HostConfig {
    pub node: NodeConfig,
    /// Where received files are saved.
    pub save: SaveRules,
    /// Report input instead of performing it (for testing).
    pub dry_run: bool,
}

/// Something that happened, for the terminal or the window to show.
#[derive(Debug)]
pub enum Event {
    Connected {
        who: String,
        paired: bool,
    },
    Disconnected {
        who: String,
        /// Which device, for reconnecting.
        id: DeviceId,
    },
    /// A device wants to pair; answer with [`PairPrompt::answer`].
    PairRequest(PairPrompt),
    Paired {
        who: String,
    },
    Declined {
        who: String,
    },
    /// The other device gave up waiting for an answer.
    PairCancelled {
        who: String,
    },
    Receiving {
        who: String,
        name: String,
        size: u64,
    },
    /// Progress of a file being received, at most a few times a second.
    ReceiveProgress {
        who: String,
        name: String,
        received: u64,
        total: u64,
    },
    Saved {
        who: String,
        path: PathBuf,
    },
    NotSaved {
        who: String,
        error: String,
    },
    Opened {
        who: String,
        url: String,
    },
    /// Sending a file to a device (started from [`Host::send_files`]).
    Sending {
        who: String,
        name: String,
        size: u64,
    },
    /// Progress of a file being sent, at most a few times a second.
    SendProgress {
        who: String,
        name: String,
        sent: u64,
        total: u64,
    },
    Sent {
        who: String,
        name: String,
    },
    NotSent {
        who: String,
        name: String,
        reason: String,
    },
    /// Dry run: input that would have been performed.
    DryRunInput {
        who: String,
        description: String,
    },
    /// Results of [`Host::search`]: devices on the network and paired ones.
    Found(Vec<PeerInfo>),
    /// [`Host::pair_with`] reached the device: show `code` until it answers.
    PairingStarted {
        who: String,
        code: String,
    },
    /// The other device accepted pairing started here.
    PairedWith {
        who: String,
    },
    /// Pairing started here did not happen (declined, no answer, or an error).
    PairingFailed {
        who: String,
        reason: String,
    },
    Problem(String),
}

/// A pairing request waiting for the person's answer.
#[derive(Debug)]
pub struct PairPrompt {
    pub who: String,
    /// The 6-digit code, such as `482 913`, to compare with the other screen.
    pub code: String,
    reply: oneshot::Sender<bool>,
}

impl PairPrompt {
    /// Accepts (`true`) or declines (`false`). Dropping it declines.
    pub fn answer(self, accept: bool) {
        let _ = self.reply.send(accept);
    }
}

/// A device connected right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connected {
    /// Identifies this connection, for [`Host::send_files`].
    pub session_id: u64,
    pub device_id: DeviceId,
    /// Name and short ID, such as `Pixel 8 (91e3-fc7a)`.
    pub who: String,
    pub paired: bool,
    /// PC, phone and so on, as the device said when connecting.
    pub kind: Option<DeviceKind>,
}

/// What the service keeps about each connection, to send files on it.
struct Peer {
    info: Connected,
    sender: MessageSender,
    conn: Connection,
    outgoing: Outgoing,
}

/// The running service.
pub struct Host {
    node: Arc<Node>,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
    /// Sends queued messages in order.
    outbox_task: tokio::task::JoinHandle<()>,
    /// Pairing started from this PC, if any.
    pairing: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Host {
    /// Starts the service. Must be called inside a tokio runtime.
    pub async fn start(
        config: HostConfig,
        events: UnboundedSender<Event>,
    ) -> Result<Self, NetError> {
        let output: Box<dyn Output + Send> = if config.dry_run {
            Box::new(PrintOutput)
        } else {
            match EnigoOutput::new() {
                Ok(o) => Box::new(o),
                Err(e) => {
                    let _ = events.send(Event::Problem(format!(
                        "remote mouse and keyboard are unavailable: {e}"
                    )));
                    Box::new(NoOutput)
                }
            }
        };
        let jobs = start_input_thread(output, events.clone());
        let node = Arc::new(Node::start(config.node).await?);
        let (outbox, mut outbox_rx) =
            tokio::sync::mpsc::unbounded_channel::<(MessageSender, Message)>();
        let outbox_task = tokio::spawn(async move {
            while let Some((sender, message)) = outbox_rx.recv().await {
                // A failure means the connection closed; `serve` reports that.
                let _ = sender.send(&message).await;
            }
        });
        let shared = Arc::new(Shared {
            last_session_id: std::sync::atomic::AtomicU64::new(0),
            outbox,
            events,
            jobs,
            dry_run: config.dry_run,
            save: std::sync::Mutex::new(config.save),
            prompt_lock: Mutex::new(()),
            peers: std::sync::Mutex::new(Vec::new()),
        });
        let task = {
            let shared = shared.clone();
            let node = node.clone();
            tokio::spawn(async move {
                while let Some(result) = node.accept().await {
                    match result {
                        Ok(session) => {
                            let id = shared.new_session_id();
                            tokio::spawn(serve(session, id, shared.clone()));
                        }
                        Err(e) => {
                            let _ = shared
                                .events
                                .send(Event::Problem(format!("a connection failed: {e}")));
                        }
                    }
                }
            })
        };
        Ok(Self {
            node,
            shared,
            task,
            outbox_task,
            pairing: std::sync::Mutex::new(None),
        })
    }

    /// This PC's name as others see it.
    pub fn name(&self) -> String {
        self.node.name().to_string()
    }

    pub fn id(&self) -> DeviceId {
        self.node.id()
    }

    /// The main folder for received files.
    pub fn downloads(&self) -> PathBuf {
        self.save_rules().folder
    }

    /// Where received files are saved.
    pub fn save_rules(&self) -> SaveRules {
        self.shared.save.lock().expect("save lock").clone()
    }

    /// Changes where received files are saved, from the next file on.
    pub fn set_save_rules(&self, rules: SaveRules) {
        *self.shared.save.lock().expect("save lock") = rules;
    }

    pub fn paired(&self) -> Vec<PairedDevice> {
        self.node.paired()
    }

    /// Forgets a paired device. It must pair again to connect.
    pub fn unpair(&self, id: &DeviceId) -> Result<bool, NetError> {
        self.node.unpair(id)
    }

    /// The devices connected right now.
    pub fn connected(&self) -> Vec<Connected> {
        let paired = self.node.paired();
        self.shared
            .peers
            .lock()
            .expect("peers lock")
            .iter()
            .map(|p| {
                let mut info = p.info.clone();
                info.paired = paired.iter().any(|d| d.device_id() == Some(info.device_id));
                info
            })
            .collect()
    }

    /// Sends files, one after another, to a connected paired device. Returns
    /// at once; progress and results arrive as events, one
    /// [`Event::Sending`] and one [`Event::Sent`] or [`Event::NotSent`] per
    /// file. Returns false (after an [`Event::Problem`]) if nothing will be
    /// sent because the device is not connected or not paired. Must be called
    /// inside the tokio runtime.
    pub fn send_files(&self, session_id: u64, files: Vec<PathBuf>) -> bool {
        let shared = self.shared.clone();
        let peer = shared
            .peers
            .lock()
            .expect("peers lock")
            .iter()
            .find(|p| p.info.session_id == session_id)
            .map(|p| {
                (
                    p.info.clone(),
                    p.sender.clone(),
                    p.conn.clone(),
                    p.outgoing.clone(),
                )
            });
        let Some((info, sender, conn, outgoing)) = peer else {
            let _ = shared
                .events
                .send(Event::Problem("that device is no longer connected".into()));
            return false;
        };
        if !self
            .node
            .paired()
            .iter()
            .any(|d| d.device_id() == Some(info.device_id))
        {
            let _ = shared.events.send(Event::Problem(format!(
                "{} is not paired, so files cannot be sent to it",
                info.who
            )));
            return false;
        }
        tokio::spawn(async move {
            let send = |e: Event| {
                let _ = shared.events.send(e);
            };
            for path in files {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                send(Event::Sending {
                    who: info.who.clone(),
                    name: name.clone(),
                    size,
                });
                let mut last = std::time::Instant::now();
                let result = outgoing
                    .send_file(&sender, &conn, &path, |sent, total| {
                        if last.elapsed().as_millis() >= 250 || sent == total {
                            last = std::time::Instant::now();
                            send(Event::SendProgress {
                                who: info.who.clone(),
                                name: name.clone(),
                                sent,
                                total,
                            });
                        }
                    })
                    .await;
                let who = info.who.clone();
                send(match result {
                    Ok(SendOutcome::Delivered) => Event::Sent { who, name },
                    Ok(SendOutcome::Rejected(reason)) => Event::NotSent {
                        who,
                        name,
                        reason: format!("declined ({reason})"),
                    },
                    Ok(SendOutcome::Damaged) => Event::NotSent {
                        who,
                        name,
                        reason: "it arrived damaged".into(),
                    },
                    Err(e) => Event::NotSent {
                        who,
                        name,
                        reason: e.to_string(),
                    },
                });
            }
        });
        true
    }

    /// Searches the network for a few seconds; results arrive as
    /// [`Event::Found`]. `addresses` are extra places to ask, such as an IP
    /// address the person typed. Must be called inside the tokio runtime.
    pub fn search(&self, addresses: Vec<String>) {
        let node = self.node.clone();
        let events = self.shared.events.clone();
        let targets: Vec<SocketAddr> = addresses.iter().filter_map(|a| parse_target(a)).collect();
        tokio::spawn(async move {
            let found = node.discover(SEARCH_TIME, &targets).await;
            let _ = events.send(Event::Found(found));
        });
    }

    /// Asks a device found by [`Host::search`] to pair. Reports
    /// [`Event::PairingStarted`] with the code to show, then
    /// [`Event::PairedWith`] or [`Event::PairingFailed`]. Only one at a time;
    /// a new one cancels the last. Must be called inside the tokio runtime.
    pub fn pair_with(&self, peer: PeerInfo) {
        let node = self.node.clone();
        let events = self.shared.events.clone();
        let task = tokio::spawn(async move {
            let who = peer.label();
            let send = |e: Event| {
                let _ = events.send(e);
            };
            let mut session = match node.connect(&peer).await {
                Ok(s) => s,
                Err(e) => {
                    send(Event::PairingFailed {
                        who,
                        reason: format!("could not reach it ({e})"),
                    });
                    return;
                }
            };
            let who = format!("{} ({})", session.peer_name(), session.peer_id().short());
            if session.is_paired() {
                session.close().await;
                send(Event::PairedWith { who });
                return;
            }
            send(Event::PairingStarted {
                who: who.clone(),
                code: session.pairing_code(),
            });
            let result = session.request_pairing(PAIR_WAIT).await;
            session.close().await;
            send(match result {
                Ok(true) => Event::PairedWith { who },
                Ok(false) => Event::PairingFailed {
                    who,
                    reason: "it declined".into(),
                },
                Err(NetError::Timeout) => Event::PairingFailed {
                    who,
                    reason: "nobody answered on it in time".into(),
                },
                Err(e) => Event::PairingFailed {
                    who,
                    reason: e.to_string(),
                },
            });
        });
        if let Some(old) = self.pairing.lock().expect("pairing lock").replace(task) {
            old.abort();
        }
    }

    /// Connects to a paired device (such as another PC to control). Once
    /// connected it appears in [`Host::connected`] like a device that
    /// connected here, with [`Event::Connected`]; problems arrive as
    /// [`Event::Problem`]. Must be called inside the tokio runtime.
    pub fn connect_to(&self, peer: PeerInfo) {
        let node = self.node.clone();
        let shared = self.shared.clone();
        tokio::spawn(async move {
            let who = peer.label();
            match node.connect(&peer).await {
                Ok(session) if session.is_paired() => {
                    let id = shared.new_session_id();
                    serve(session, id, shared).await;
                }
                Ok(session) => {
                    session.close().await;
                    let _ = shared
                        .events
                        .send(Event::Problem(format!("{who} is not paired; pair first")));
                }
                Err(e) => {
                    let _ = shared
                        .events
                        .send(Event::Problem(format!("could not connect to {who}: {e}")));
                }
            }
        });
    }

    /// Sends input to a connected, paired device (another PC to control).
    pub fn send_input(&self, session_id: u64, event: InputEvent) {
        self.send_message(session_id, Message::Input(event));
    }

    /// Opens a web link in a connected, paired PC's browser.
    pub fn open_url_on(&self, session_id: u64, url: String) {
        self.send_message(session_id, Message::OpenUrl(url));
    }

    /// Queues a message for a connected, paired device; messages go out in
    /// the order they were queued. Problems arrive as [`Event::Problem`].
    pub fn send_message(&self, session_id: u64, message: Message) {
        match self.shared.paired_sender(session_id, &self.node) {
            Ok(sender) => {
                let _ = self.shared.outbox.send((sender, message));
            }
            Err(e) => {
                let _ = self.shared.events.send(Event::Problem(e));
            }
        }
    }

    /// Stops pairing started with [`Host::pair_with`]; the other device's
    /// question closes.
    pub fn cancel_pairing(&self) {
        if let Some(task) = self.pairing.lock().expect("pairing lock").take() {
            task.abort();
        }
    }

    /// Stops accepting connections and closes networking.
    pub async fn shutdown(self) {
        self.cancel_pairing();
        self.outbox_task.abort();
        self.task.abort();
        let _ = self.task.await;
        if let Ok(node) = Arc::try_unwrap(self.node) {
            node.shutdown().await;
        }
    }
}

impl Shared {
    fn new_session_id(&self) -> u64 {
        self.last_session_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1
    }

    /// The sender of a connected, paired device.
    fn paired_sender(&self, session_id: u64, node: &Node) -> Result<MessageSender, String> {
        let peers = self.peers.lock().expect("peers lock");
        let peer = peers
            .iter()
            .find(|p| p.info.session_id == session_id)
            .ok_or("that device is no longer connected")?;
        if !node
            .paired()
            .iter()
            .any(|d| d.device_id() == Some(peer.info.device_id))
        {
            return Err(format!("{} is not paired", peer.info.who));
        }
        Ok(peer.sender.clone())
    }
}

struct Shared {
    events: UnboundedSender<Event>,
    jobs: mpsc::Sender<Job>,
    dry_run: bool,
    save: std::sync::Mutex<SaveRules>,
    /// One pairing question at a time.
    prompt_lock: Mutex<()>,
    /// Numbers connections, for [`Host::send_files`] and [`Host::send_message`].
    last_session_id: std::sync::atomic::AtomicU64,
    /// Messages to send, in order (see [`Host::send_message`]).
    outbox: UnboundedSender<(MessageSender, Message)>,
    /// Devices connected right now.
    peers: std::sync::Mutex<Vec<Peer>>,
}

/// A job for the input thread.
enum Job {
    Input(u64, String, InputEvent),
    /// A device disconnected: release anything it was holding.
    Release(u64),
}

/// Input runs on its own thread: the desktop connection is not thread-safe,
/// and this keeps events from different devices in order.
fn start_input_thread(
    mut output: Box<dyn Output + Send>,
    events: UnboundedSender<Event>,
) -> mpsc::Sender<Job> {
    let (tx, rx) = mpsc::channel::<Job>();
    let desktop = magnifier::Desktop::detect();
    std::thread::spawn(move || {
        let mut planners: std::collections::HashMap<u64, Planner> = Default::default();
        for job in rx {
            let (who, actions) = match job {
                Job::Input(session, who, event) => {
                    (who, planners.entry(session).or_default().plan(&event))
                }
                Job::Release(session) => (
                    String::new(),
                    planners
                        .remove(&session)
                        .map(|mut p| p.release_all())
                        .unwrap_or_default(),
                ),
            };
            for action in &actions {
                if let Action::Magnifier(m) = action
                    && !output.is_dry_run()
                {
                    magnify(*m, desktop, output.as_mut(), &events);
                    continue;
                }
                if output.is_dry_run() {
                    let _ = events.send(Event::DryRunInput {
                        who: who.clone(),
                        description: format!("{action:?}"),
                    });
                } else if let Err(e) = output.perform(action) {
                    let _ =
                        events.send(Event::Problem(format!("could not perform {action:?}: {e}")));
                }
            }
        }
    });
    tx
}

/// Performs a magnifier action: directly where the desktop allows it,
/// otherwise by pressing the button's old keyboard shortcut.
fn magnify(
    action: MagnifierAction,
    desktop: Option<magnifier::Desktop>,
    output: &mut dyn Output,
    events: &UnboundedSender<Event>,
) {
    if cfg!(windows) {
        match windows_magnifier::apply(action, &mut windows_magnifier::RealSystem) {
            Ok(windows_magnifier::Outcome::Done(_)) => {}
            Ok(windows_magnifier::Outcome::Press(shortcut)) => press(shortcut, output, events),
            Err(e) => {
                let _ = events.send(Event::Problem(format!(
                    "could not control Windows Magnifier: {e}"
                )));
            }
        }
        return;
    }
    if let Some(desktop) = desktop {
        match magnifier::apply(desktop, action, &mut magnifier::GSettings) {
            Ok(_) => return,
            Err(e) => {
                let _ = events.send(Event::Problem(format!(
                    "could not change the magnifier directly ({e}); pressing its shortcut instead"
                )));
            }
        }
    }
    press(presets::magnifier_fallback(action), output, events);
}

/// Presses a shortcut on the PC.
fn press(shortcut: Shortcut, output: &mut dyn Output, events: &UnboundedSender<Event>) {
    for step in Planner::default().plan(&InputEvent::Shortcut(shortcut)) {
        if let Err(e) = output.perform(&step) {
            let _ = events.send(Event::Problem(format!("could not perform {step:?}: {e}")));
        }
    }
}

/// Handles one connected device.
async fn serve(mut session: Session, session_id: u64, shared: Arc<Shared>) {
    let who = format!("{} ({})", session.peer_name(), session.peer_id().short());
    let session_id_device = session.peer_id();
    let peer_name = session.peer_name().to_string();
    let send = |e: Event| {
        let _ = shared.events.send(e);
    };
    let outgoing = Outgoing::default();
    shared.peers.lock().expect("peers lock").push(Peer {
        info: Connected {
            session_id,
            device_id: session.peer_id(),
            who: who.clone(),
            paired: session.is_paired(),
            kind: session.peer_kind(),
        },
        sender: session.sender(),
        conn: session.connection(),
        outgoing: outgoing.clone(),
    });
    // Announced only once listed, so `Host::connected` already has it.
    send(Event::Connected {
        who: who.clone(),
        paired: session.is_paired(),
    });
    loop {
        let message = session.recv().await;
        if let Ok(Some(m)) = &message
            && outgoing.route(m)
        {
            continue;
        }
        match message {
            Ok(Some(Message::PairRequest)) => {
                let _guard = shared.prompt_lock.lock().await;
                let (reply, answer) = oneshot::channel();
                send(Event::PairRequest(PairPrompt {
                    who: who.clone(),
                    code: session.pairing_code(),
                    reply,
                }));
                // Meanwhile, notice if the other device gives up or leaves.
                let mut answer = answer;
                let accepted = loop {
                    tokio::select! {
                        a = &mut answer => break Some(a.unwrap_or(false)),
                        m = session.recv() => match m {
                            Ok(Some(Message::Ping(n))) => {
                                let _ = session.send(&Message::Pong(n)).await;
                            }
                            Ok(Some(Message::PairReject { .. })) | Ok(None) | Err(_) => break None,
                            Ok(Some(_)) => {}
                        },
                    }
                };
                let Some(accepted) = accepted else {
                    send(Event::PairCancelled { who: who.clone() });
                    break;
                };
                let result = if accepted {
                    session
                        .accept_pairing()
                        .await
                        .map(|_| Event::Paired { who: who.clone() })
                } else {
                    session
                        .reject_pairing("declined")
                        .await
                        .map(|_| Event::Declined { who: who.clone() })
                };
                match result {
                    Ok(event) => send(event),
                    Err(e) => send(Event::Problem(format!("pairing with {who} failed: {e}"))),
                }
            }
            Ok(Some(Message::Ping(n))) => {
                if session.send(&Message::Pong(n)).await.is_err() {
                    break;
                }
            }
            Ok(Some(Message::Input(event))) => {
                if shared
                    .jobs
                    .send(Job::Input(session_id, who.clone(), event))
                    .is_err()
                {
                    break;
                }
            }
            Ok(Some(Message::OpenUrl(url))) if shared.dry_run => send(Event::DryRunInput {
                who: who.clone(),
                description: format!("open {url}"),
            }),
            Ok(Some(Message::OpenUrl(url))) => match open_url(&url) {
                Ok(()) => send(Event::Opened {
                    who: who.clone(),
                    url,
                }),
                Err(e) => send(Event::Problem(format!("{who}: {e}"))),
            },
            Ok(Some(message @ Message::FileOffer { .. })) => {
                let offer = Offer::from_message(&message).expect("is an offer");
                send(Event::Receiving {
                    who: who.clone(),
                    name: offer.name.clone(),
                    size: offer.size,
                });
                let (sender, conn, dir, who, events) = (
                    session.sender(),
                    session.connection(),
                    shared
                        .save
                        .lock()
                        .expect("save lock")
                        .folder_for(&offer.name, &peer_name),
                    who.clone(),
                    shared.events.clone(),
                );
                tokio::spawn(async move {
                    let name = offer.name.clone();
                    let mut last = std::time::Instant::now();
                    let progress = |received: u64, total: u64| {
                        if last.elapsed().as_millis() >= 250 || received == total {
                            last = std::time::Instant::now();
                            let _ = events.send(Event::ReceiveProgress {
                                who: who.clone(),
                                name: name.clone(),
                                received,
                                total,
                            });
                        }
                    };
                    let result = transfer::accept_and_receive_with_progress(
                        sender, conn, offer, dir, progress,
                    )
                    .await;
                    let event = match result {
                        Ok(path) => Event::Saved { who, path },
                        Err(e) => Event::NotSaved {
                            who,
                            error: e.to_string(),
                        },
                    };
                    let _ = events.send(event);
                });
            }
            Ok(Some(Message::PairReject { .. })) => send(Event::PairCancelled { who: who.clone() }),
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(e) => {
                send(Event::Problem(format!("{who}: {e}")));
                break;
            }
        }
    }
    let _ = shared.jobs.send(Job::Release(session_id));
    shared
        .peers
        .lock()
        .expect("peers lock")
        .retain(|p| p.info.session_id != session_id);
    send(Event::Disconnected {
        who,
        id: session_id_device,
    });
}

/// A size such as "3.2 MB".
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} bytes")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// A note for people on a Wayland desktop where remote mouse and keyboard have
/// not been tested. `None` where they are known to work: X11, and Wayland on
/// Cinnamon (confirmed on Linux Mint 27).
pub fn untested_wayland_note() -> Option<&'static str> {
    let var = |name| std::env::var(name).unwrap_or_default();
    untested_wayland(&var("XDG_SESSION_TYPE"), &var("XDG_CURRENT_DESKTOP")).then_some(
        "Remote mouse and keyboard have not been tested on this Wayland desktop. \
         If they don't work, log in with an X11 session instead.",
    )
}

fn untested_wayland(session_type: &str, desktop: &str) -> bool {
    session_type.eq_ignore_ascii_case("wayland")
        && magnifier::Desktop::from_xdg(desktop) != Some(magnifier::Desktop::Cinnamon)
}

/// Opens a web address in the default browser. Only http and https links are
/// allowed, so a device cannot open files or run programs this way.
fn open_url(url: &str) -> Result<(), String> {
    if !is_web_url(url) {
        return Err(format!(
            "refused to open \"{url}\": only http:// and https:// links are allowed"
        ));
    }
    open::that_detached(url).map_err(|e| format!("could not open {url}: {e}"))
}

fn is_web_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && url.len() <= 4096
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::{human_size, is_web_url, untested_wayland};

    #[test]
    fn wayland_note_only_shows_on_untested_desktops() {
        assert!(!untested_wayland("wayland", "X-Cinnamon"));
        assert!(untested_wayland("wayland", "ubuntu:GNOME"));
        assert!(untested_wayland("Wayland", ""));
        assert!(!untested_wayland("x11", "ubuntu:GNOME"));
        assert!(!untested_wayland("", ""));
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(human_size(5), "5 bytes");
        assert_eq!(human_size(3_200_000), "3.2 MB");
    }

    #[test]
    fn only_plain_web_links_open() {
        assert!(is_web_url("https://example.com/page?q=1"));
        assert!(is_web_url("HTTP://example.com"));
        assert!(!is_web_url("file:///etc/passwd"));
        assert!(!is_web_url("javascript:alert(1)"));
        assert!(!is_web_url("https://example.com/a b"));
        assert!(!is_web_url("https://example.com/\n--flag"));
        assert!(!is_web_url("ftp://example.com"));
    }
}
