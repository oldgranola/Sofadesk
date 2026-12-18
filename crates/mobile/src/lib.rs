//! The SofaDesk core packaged for the Android app.
//!
//! UniFFI turns the types and functions marked `#[uniffi::...]` here into
//! Kotlin code (package `app.sofadesk.core`), so the app can find PCs, pair
//! and send mouse, keyboard and button input without reimplementing the
//! protocol.
//!
//! Every call blocks until it is done, so the app calls them from a
//! background thread (Kotlin `Dispatchers.IO`). Input calls are quick.
//!
//! - [`SofaDesk`]: this phone on the network (one per app).
//! - [`Remote`]: a connection to one PC.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh::endpoint::Connection;
use sofadesk_core::identity::DeviceId;
use sofadesk_core::message::{ButtonAction, DeviceKind, InputEvent, Message, MouseButton};
use sofadesk_core::net::transfer::{
    Offer, Outgoing, SendOutcome, accept_and_receive_with_progress, safe_file_name,
};
use sofadesk_core::net::{
    DEFAULT_DISCOVERY_PORT, FoundVia, MessageSender, NetError, Node, NodeConfig, PeerInfo, Session,
};
use sofadesk_core::presets::default_buttons;
use sofadesk_core::shortcut::Shortcut;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

uniffi::setup_scaffolding!();

/// How long to wait for the PC to answer a ping.
const PING_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a reconnect may search for the PC before giving up.
const RECONNECT_SEARCH: Duration = Duration::from_secs(2);

/// Something went wrong; `message` is written for people.
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum SofaError {
    #[error("{message}")]
    Failed { message: String },
}

impl SofaError {
    fn new(message: impl Into<String>) -> Self {
        Self::Failed {
            message: message.into(),
        }
    }
}

impl From<NetError> for SofaError {
    fn from(e: NetError) -> Self {
        Self::new(e.to_string())
    }
}

/// A PC (or other device) found on the network or remembered from pairing.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Device {
    /// The device ID as 64 hex characters.
    pub id: String,
    /// Its name, or the short ID if it has not said its name.
    pub name: String,
    /// Network addresses, such as `192.168.1.20:47020`.
    pub addresses: Vec<String>,
    pub paired: bool,
    /// Whether it answered just now (false = only remembered from pairing).
    pub seen: bool,
}

impl Device {
    fn from_peer(p: &PeerInfo) -> Self {
        Self {
            id: p.id.to_string(),
            name: p.label(),
            addresses: p.addrs.iter().map(|a| a.to_string()).collect(),
            paired: p.paired,
            seen: p.via != FoundVia::PairedList,
        }
    }
}

/// One button on the remote screen.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Button {
    /// Stable name, such as `zoom-in`.
    pub id: String,
    /// Short label for the button.
    pub label: String,
    /// The keys the PC presses, such as `alt+super+=`.
    pub keys: String,
}

/// How sending a file ended.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SendResult {
    /// Arrived complete, and the checksum matched.
    Delivered,
    /// The PC declined it.
    Rejected { reason: String },
    /// Arrived damaged; the PC threw it away.
    Damaged,
}

/// Told how far a file transfer has got.
#[uniffi::export(callback_interface)]
pub trait SendProgress: Send + Sync {
    /// `sent` of `total` bytes have been sent.
    fn progress(&self, sent: u64, total: u64);
}

/// The default remote-control buttons, in screen order.
#[uniffi::export]
pub fn buttons() -> Vec<Button> {
    default_buttons()
        .into_iter()
        .map(|b| Button {
            id: b.id,
            label: b.label,
            keys: b.shortcut.to_string(),
        })
        .collect()
}

/// The SofaDesk version.
#[uniffi::export]
pub fn version() -> String {
    sofadesk_core::VERSION.to_string()
}

/// This phone on the network.
#[derive(uniffi::Object)]
pub struct SofaDesk {
    runtime: Arc<Runtime>,
    node: Arc<Node>,
    /// Devices from the last search, to connect to by ID.
    found: Mutex<HashMap<DeviceId, PeerInfo>>,
}

#[uniffi::export]
impl SofaDesk {
    /// Starts networking. `settings_dir` keeps this phone's identity key and
    /// paired list (use the app's private files folder).
    #[uniffi::constructor]
    pub fn new(settings_dir: String, device_name: String) -> Result<Arc<Self>, SofaError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| SofaError::new(format!("could not start: {e}")))?;
        let config =
            NodeConfig::client(PathBuf::from(settings_dir), device_name, DeviceKind::Phone);
        let node = runtime.block_on(async {
            match Node::start(config.clone()).await {
                Ok(node) => Ok(node),
                // mDNS can be unavailable on some phones and networks; the
                // UDP search still works without it.
                Err(_) => {
                    Node::start(NodeConfig {
                        mdns: false,
                        ..config
                    })
                    .await
                }
            }
        })?;
        Ok(Arc::new(Self {
            runtime: Arc::new(runtime),
            node: Arc::new(node),
            found: Mutex::new(HashMap::new()),
        }))
    }

    /// This phone's device ID (64 hex characters).
    pub fn id(&self) -> String {
        self.node.id().to_string()
    }

    /// Searches the network for `seconds`. `addresses` are extra places to
    /// ask, such as an IP address the person typed. Paired devices that did
    /// not answer are included with `seen = false`.
    pub fn search(&self, seconds: u32, addresses: Vec<String>) -> Vec<Device> {
        let targets: Vec<SocketAddr> = addresses.iter().filter_map(|a| parse_target(a)).collect();
        let wait = Duration::from_secs(u64::from(seconds.clamp(1, 30)));
        let peers = self.runtime.block_on(self.node.discover(wait, &targets));
        let mut found = self.found.lock().expect("found lock");
        for p in &peers {
            found.insert(p.id, p.clone());
        }
        peers.iter().map(Device::from_peer).collect()
    }

    /// The paired devices.
    pub fn paired(&self) -> Vec<Device> {
        self.node
            .paired()
            .iter()
            .filter_map(|d| {
                Some(Device {
                    id: d.device_id()?.to_string(),
                    name: d.name.clone(),
                    addresses: d.last_addrs.iter().map(|a| a.to_string()).collect(),
                    paired: true,
                    seen: false,
                })
            })
            .collect()
    }

    /// Forgets a paired device. Returns whether it was paired.
    pub fn unpair(&self, device_id: String) -> Result<bool, SofaError> {
        let id = parse_id(&device_id)?;
        Ok(self.node.unpair(&id)?)
    }

    /// Connects to a device found by [`SofaDesk::search`] or on the paired
    /// list. The connection may not be paired yet: check
    /// [`Remote::is_paired`] and pair with [`Remote::request_pairing`].
    pub fn connect(&self, device_id: String) -> Result<Arc<Remote>, SofaError> {
        let id = parse_id(&device_id)?;
        let peer = self.peer(id)?;
        let session = self.runtime.block_on(self.node.connect(&peer))?;
        let _guard = self.runtime.enter();
        Ok(Arc::new(Remote::new(
            self.runtime.clone(),
            self.node.clone(),
            peer,
            session,
        )))
    }
}

impl SofaDesk {
    fn peer(&self, id: DeviceId) -> Result<PeerInfo, SofaError> {
        if let Some(p) = self.found.lock().expect("found lock").get(&id) {
            return Ok(p.clone());
        }
        let peers = self
            .runtime
            .block_on(self.node.discover(RECONNECT_SEARCH, &[]));
        peers
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| SofaError::new("that device was not found; search again"))
    }
}

/// Something the PC did, for the app to show. See [`Remote::next_event`].
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum RemoteEvent {
    /// The PC wants to send a file. Answer with [`Remote::accept_file`] or
    /// [`Remote::reject_file`].
    FileOffered {
        transfer_id: u64,
        name: String,
        size: u64,
    },
    /// The connection to the PC closed. The next input reconnects.
    Disconnected,
}

/// A connection to one PC.
///
/// Once paired, a background task reads everything the PC sends: answers to
/// pings and file transfers, and files the PC offers (see
/// [`Remote::next_event`]). Input calls reconnect once on their own if the
/// connection dropped (for example after the phone slept).
#[derive(uniffi::Object)]
pub struct Remote {
    runtime: Arc<Runtime>,
    node: Arc<Node>,
    peer: Mutex<PeerInfo>,
    /// The connection before pairing finishes (pairing reads it directly).
    unpaired: tokio::sync::Mutex<Option<Session>>,
    /// The connection once the background reader owns it.
    link: Mutex<Option<Link>>,
    shared: Arc<ReaderShared>,
    events: tokio::sync::Mutex<UnboundedReceiver<RemoteEvent>>,
}

/// A paired connection whose messages the background reader handles.
struct Link {
    sender: MessageSender,
    conn: Connection,
    reader: JoinHandle<()>,
    stop: Option<oneshot::Sender<()>>,
}

/// What the background reader shares with the [`Remote`].
struct ReaderShared {
    outgoing: Outgoing,
    pongs: Mutex<HashMap<u64, oneshot::Sender<()>>>,
    offers: Mutex<HashMap<u64, Offer>>,
    events: UnboundedSender<RemoteEvent>,
}

impl Remote {
    fn new(runtime: Arc<Runtime>, node: Arc<Node>, peer: PeerInfo, session: Session) -> Self {
        let (tx, rx) = unbounded_channel();
        let remote = Self {
            runtime,
            node,
            peer: Mutex::new(peer),
            unpaired: tokio::sync::Mutex::new(None),
            link: Mutex::new(None),
            shared: Arc::new(ReaderShared {
                outgoing: Outgoing::default(),
                pongs: Mutex::new(HashMap::new()),
                offers: Mutex::new(HashMap::new()),
                events: tx,
            }),
            events: tokio::sync::Mutex::new(rx),
        };
        if session.is_paired() {
            remote.start_reader(session);
        } else {
            *remote.unpaired.try_lock().expect("new") = Some(session);
        }
        remote
    }
}

#[uniffi::export]
impl Remote {
    /// The PC's name.
    pub fn name(&self) -> String {
        self.peer.lock().expect("peer lock").label()
    }

    /// Whether this PC is on the paired list.
    pub fn is_paired(&self) -> bool {
        let id = self.peer.lock().expect("peer lock").id;
        self.node.paired().iter().any(|d| d.device_id() == Some(id))
    }

    /// The 6-digit code to compare with the one on the PC, such as `482 913`.
    pub fn pairing_code(&self) -> String {
        let id = self.peer.lock().expect("peer lock").id;
        sofadesk_core::net::pairing_code(&self.node.id(), &id)
    }

    /// Asks the PC to pair and waits up to `seconds` for its person to
    /// accept. Returns whether they accepted.
    pub fn request_pairing(&self, seconds: u32) -> Result<bool, SofaError> {
        let wait = Duration::from_secs(u64::from(seconds.clamp(5, 300)));
        let session = self.runtime.block_on(async {
            let mut guard = self.unpaired.lock().await;
            let session = guard
                .as_mut()
                .ok_or_else(|| SofaError::new("already paired, or not connected"))?;
            if !session.request_pairing(wait).await? {
                return Ok::<_, SofaError>(None);
            }
            Ok(guard.take())
        })?;
        match session {
            Some(session) => {
                self.start_reader(session);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Round-trip time in milliseconds; also checks the connection is alive.
    pub fn ping(&self) -> Result<u32, SofaError> {
        let (sender, _) = self.link_parts()?;
        let n = u64::from(getrandom_u32());
        let (tx, rx) = oneshot::channel();
        self.shared.pongs.lock().expect("pongs").insert(n, tx);
        self.runtime.block_on(async {
            let start = tokio::time::Instant::now();
            sender.send(&Message::Ping(n)).await?;
            tokio::time::timeout(PING_TIMEOUT, rx)
                .await
                .map_err(|_| SofaError::new("the PC did not answer"))?
                .map_err(|_| SofaError::new("the connection closed"))?;
            Ok(u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX))
        })
    }

    /// Moves the pointer by this many pixels.
    pub fn move_pointer(&self, dx: f32, dy: f32) -> Result<(), SofaError> {
        self.input(InputEvent::MouseMove { dx, dy })
    }

    /// Clicks a mouse button: `left`, `middle` or `right`.
    pub fn click(&self, button: String, double: bool) -> Result<(), SofaError> {
        let action = if double {
            ButtonAction::DoubleClick
        } else {
            ButtonAction::Click
        };
        self.mouse(&button, action)
    }

    /// Holds a mouse button down (`pressed = true`) or lets it go, for dragging.
    pub fn hold(&self, button: String, pressed: bool) -> Result<(), SofaError> {
        let action = if pressed {
            ButtonAction::Press
        } else {
            ButtonAction::Release
        };
        self.mouse(&button, action)
    }

    /// Scrolls; positive `dy` scrolls down, positive `dx` scrolls right.
    pub fn scroll(&self, dx: f32, dy: f32) -> Result<(), SofaError> {
        self.input(InputEvent::Scroll { dx, dy })
    }

    /// Presses keys written as text, such as `alt+left` or `ctrl+shift+tab`.
    pub fn press_keys(&self, keys: String) -> Result<(), SofaError> {
        let shortcut: Shortcut = keys
            .parse()
            .map_err(|e| SofaError::new(format!("\"{keys}\": {e}")))?;
        self.input(InputEvent::Shortcut(shortcut))
    }

    /// Presses one of the default buttons by its ID, such as `zoom-in`.
    pub fn press_button(&self, button_id: String) -> Result<(), SofaError> {
        let button = default_buttons()
            .into_iter()
            .find(|b| b.id == button_id)
            .ok_or_else(|| SofaError::new(format!("no button called \"{button_id}\"")))?;
        self.input(InputEvent::Shortcut(button.shortcut))
    }

    /// Types text on the PC.
    pub fn type_text(&self, text: String) -> Result<(), SofaError> {
        self.input(InputEvent::Text(text))
    }

    /// Opens a web address (http or https) in the PC's browser.
    pub fn open_url(&self, url: String) -> Result<(), SofaError> {
        self.send(Message::OpenUrl(url))
    }

    /// Sends a file to the PC, which saves it in its downloads folder
    /// (`~/Downloads/SofaDesk`). The PC sees the file's own name, so copy
    /// shared content to a file with a good name first. Reconnects once if
    /// the connection dropped.
    pub fn send_file(
        &self,
        path: String,
        progress: Box<dyn SendProgress>,
    ) -> Result<SendResult, SofaError> {
        self.ensure_link()?;
        let (sender, conn) = self.link_parts()?;
        let path = PathBuf::from(path);
        let outcome = self.runtime.block_on(self.shared.outgoing.send_file(
            &sender,
            &conn,
            &path,
            |sent, total| progress.progress(sent, total),
        ))?;
        Ok(match outcome {
            SendOutcome::Delivered => SendResult::Delivered,
            SendOutcome::Rejected(reason) => SendResult::Rejected { reason },
            SendOutcome::Damaged => SendResult::Damaged,
        })
    }

    /// Waits up to `timeout_ms` for something from the PC, such as a file it
    /// wants to send. Returns `None` if nothing came. The app calls this in a
    /// loop on its own background thread while connected.
    pub fn next_event(&self, timeout_ms: u32) -> Option<RemoteEvent> {
        self.runtime.block_on(async {
            let mut rx = self.events.lock().await;
            tokio::time::timeout(Duration::from_millis(u64::from(timeout_ms)), rx.recv())
                .await
                .ok()
                .flatten()
        })
    }

    /// Accepts a file the PC offered and saves it in `dir` (the PC's own
    /// file name, made unique). Returns the saved file's path once it has
    /// arrived and its checksum matched.
    pub fn accept_file(
        &self,
        transfer_id: u64,
        dir: String,
        progress: Box<dyn SendProgress>,
    ) -> Result<String, SofaError> {
        let offer = self
            .shared
            .offers
            .lock()
            .expect("offers")
            .remove(&transfer_id)
            .ok_or_else(|| SofaError::new("that file is no longer offered"))?;
        let (sender, conn) = self.link_parts()?;
        let path = self.runtime.block_on(accept_and_receive_with_progress(
            sender,
            conn,
            offer,
            PathBuf::from(dir),
            |received, total| progress.progress(received, total),
        ))?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// Declines a file the PC offered.
    pub fn reject_file(&self, transfer_id: u64, reason: String) -> Result<(), SofaError> {
        self.shared
            .offers
            .lock()
            .expect("offers")
            .remove(&transfer_id);
        self.send(Message::FileReject {
            transfer_id,
            reason,
        })
    }

    /// Closes the connection. Call this from a background thread before
    /// letting go of the object, since closing waits for sent input to arrive.
    pub fn disconnect(&self) {
        let link = self.link.lock().expect("link lock").take();
        self.runtime.block_on(async {
            if let Some(session) = self.unpaired.lock().await.take() {
                session.close().await;
            }
            if let Some(mut link) = link {
                if let Some(stop) = link.stop.take() {
                    let _ = stop.send(());
                }
                let _ = tokio::time::timeout(Duration::from_secs(3), &mut link.reader).await;
            }
        });
    }
}

impl Remote {
    fn mouse(&self, button: &str, action: ButtonAction) -> Result<(), SofaError> {
        let button = match button.to_ascii_lowercase().as_str() {
            "left" => MouseButton::Left,
            "middle" => MouseButton::Middle,
            "right" => MouseButton::Right,
            other => {
                return Err(SofaError::new(format!(
                    "no mouse button called \"{other}\""
                )));
            }
        };
        self.input(InputEvent::MouseButton { button, action })
    }

    fn input(&self, event: InputEvent) -> Result<(), SofaError> {
        self.send(Message::Input(event))
    }

    /// Sends a message, reconnecting once if the connection dropped.
    fn send(&self, message: Message) -> Result<(), SofaError> {
        if let Ok((sender, _)) = self.link_parts()
            && self.runtime.block_on(sender.send(&message)).is_ok()
        {
            return Ok(());
        }
        self.reconnect()?;
        let (sender, _) = self.link_parts()?;
        Ok(self.runtime.block_on(sender.send(&message))?)
    }

    /// The paired connection's sender and connection, if it is open.
    fn link_parts(&self) -> Result<(MessageSender, Connection), SofaError> {
        match self.link.lock().expect("link lock").as_ref() {
            Some(link) if !link.reader.is_finished() => {
                Ok((link.sender.clone(), link.conn.clone()))
            }
            Some(_) => Err(SofaError::new("the connection closed")),
            None if self.unpaired.try_lock().is_ok_and(|s| s.is_some()) => {
                Err(SofaError::new("not paired yet"))
            }
            None => Err(SofaError::new("not connected")),
        }
    }

    /// Reconnects if the paired connection closed.
    fn ensure_link(&self) -> Result<(), SofaError> {
        if self.link_parts().is_ok() {
            return Ok(());
        }
        self.reconnect()
    }

    /// Connects again (with fresh addresses if a quick search finds the PC)
    /// and starts reading from the new connection.
    fn reconnect(&self) -> Result<(), SofaError> {
        let old = self.link.lock().expect("link lock").take();
        let session = self.runtime.block_on(async {
            if let Some(mut old) = old {
                if let Some(stop) = old.stop.take() {
                    let _ = stop.send(());
                }
                let _ = tokio::time::timeout(Duration::from_secs(2), &mut old.reader).await;
            }
            let peer = self.refreshed_peer().await;
            self.node.connect(&peer).await
        })?;
        if !session.is_paired() {
            self.runtime.block_on(session.close());
            return Err(SofaError::new(
                "this PC no longer has this phone paired; pair again",
            ));
        }
        self.start_reader(session);
        Ok(())
    }

    /// Hands a paired session to a background reader task.
    fn start_reader(&self, session: Session) {
        let (sender, conn) = (session.sender(), session.connection());
        let (stop_tx, stop_rx) = oneshot::channel();
        let reader = self
            .runtime
            .spawn(read_loop(session, stop_rx, self.shared.clone()));
        *self.link.lock().expect("link lock") = Some(Link {
            sender,
            conn,
            reader,
            stop: Some(stop_tx),
        });
    }

    /// The PC's details, with fresh addresses if a quick search finds it
    /// (its address may have changed).
    async fn refreshed_peer(&self) -> PeerInfo {
        let current = self.peer.lock().expect("peer lock").clone();
        let peers = self.node.discover(RECONNECT_SEARCH, &[]).await;
        match peers
            .into_iter()
            .find(|p| p.id == current.id && !p.addrs.is_empty())
        {
            Some(fresh) => {
                *self.peer.lock().expect("peer lock") = fresh.clone();
                fresh
            }
            None => current,
        }
    }
}

/// Reads everything the PC sends on a paired connection until it closes or
/// `stop` fires.
async fn read_loop(
    mut session: Session,
    mut stop: oneshot::Receiver<()>,
    shared: Arc<ReaderShared>,
) {
    loop {
        let message = tokio::select! {
            m = session.recv() => m,
            _ = &mut stop => {
                session.close().await;
                return;
            }
        };
        match message {
            Ok(Some(message)) => {
                if shared.outgoing.route(&message) {
                    continue;
                }
                match message {
                    Message::Ping(n) => {
                        let _ = session.send(&Message::Pong(n)).await;
                    }
                    Message::Pong(n) => {
                        if let Some(tx) = shared.pongs.lock().expect("pongs").remove(&n) {
                            let _ = tx.send(());
                        }
                    }
                    message @ Message::FileOffer { .. } => {
                        let offer = Offer::from_message(&message).expect("is an offer");
                        let event = RemoteEvent::FileOffered {
                            transfer_id: offer.transfer_id,
                            name: safe_file_name(&offer.name),
                            size: offer.size,
                        };
                        shared
                            .offers
                            .lock()
                            .expect("offers")
                            .insert(offer.transfer_id, offer);
                        let _ = shared.events.send(event);
                    }
                    _ => {}
                }
            }
            Ok(None) | Err(_) => {
                let _ = shared.events.send(RemoteEvent::Disconnected);
                return;
            }
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.disconnect();
    }
}

fn getrandom_u32() -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(1);
    nanos ^ 0x5eed_5eed
}

fn parse_id(s: &str) -> Result<DeviceId, SofaError> {
    DeviceId::from_hex(s).ok_or_else(|| SofaError::new("that is not a valid device ID"))
}

/// Accepts `192.168.1.20` (search port assumed) or `192.168.1.20:47021`.
fn parse_target(s: &str) -> Option<SocketAddr> {
    let s = s.trim();
    if let Ok(addr) = s.parse::<SocketAddr>() {
        return Some(addr);
    }
    s.parse::<IpAddr>()
        .ok()
        .map(|ip| SocketAddr::new(ip, DEFAULT_DISCOVERY_PORT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_include_the_fork_buttons() {
        let list = buttons();
        let lens = list.iter().find(|b| b.id == "lens").unwrap();
        assert_eq!(lens.keys, "alt+super+8");
        assert!(list.iter().any(|b| b.id == "reload"));
    }

    #[test]
    fn targets_accept_ip_with_or_without_port() {
        assert_eq!(
            parse_target("192.168.1.20"),
            Some("192.168.1.20:47021".parse().unwrap())
        );
        assert_eq!(
            parse_target(" 10.0.0.5:9000 "),
            Some("10.0.0.5:9000".parse().unwrap())
        );
        assert_eq!(parse_target("my-pc"), None);
    }
}
