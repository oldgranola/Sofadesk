//! Finding, connecting to and pairing with other SofaDesk devices.
//!
//! - Connections are QUIC (through the `iroh` library), encrypted with TLS 1.3
//!   and authenticated by each device's identity key. They stay on the local
//!   network: no relay servers and nothing published to the internet.
//! - Devices are found two ways at once: mDNS (the standard "what's on this
//!   network" protocol) and a small UDP query ([`lan`]) that also works by
//!   typing an IP address.
//! - Pairing: both screens show the same 6-digit code ([`pairing_code`]); the
//!   person checks it and accepts. Paired devices are remembered in
//!   [`crate::trust`]. Until then a device may only ping and ask to pair.

pub mod lan;
pub mod transfer;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh::endpoint::{Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, RelayMode, TransportAddr};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use n0_future::StreamExt;
use tokio::task::JoinHandle;

use crate::identity::{DeviceId, DeviceIdentity, IdentityError};
use crate::message::{CodecError, DeviceKind, Message};
use crate::trust::{TrustError, TrustStore};

/// Protocol name agreed during the connection handshake.
pub const ALPN: &[u8] = b"sofadesk/1";
/// Default UDP port for encrypted connections.
pub const DEFAULT_QUIC_PORT: u16 = 47020;
/// Default UDP port for the "who is there?" service.
pub const DEFAULT_DISCOVERY_PORT: u16 = 47021;
/// mDNS service name.
pub const MDNS_SERVICE: &str = "sofadesk";
/// How long to wait for a connection or a handshake step.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Errors from the network layer.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error(transparent)]
    Identity(#[from] IdentityError),
    #[error(transparent)]
    Trust(#[from] TrustError),
    #[error(transparent)]
    Codec(#[from] CodecError),
    #[error("could not start networking: {0}")]
    Start(String),
    /// The QUIC port could not be bound, most likely because another copy of
    /// SofaDesk (window, `sofadeskd` or `sofadesk listen`) is already running.
    #[error(
        "could not start networking: {detail}; is port {port} already in use, for example by another `sofadesk listen`?"
    )]
    PortInUse { port: u16, detail: String },
    #[error("could not connect: {0}")]
    Connect(String),
    #[error("the connection failed: {0}")]
    Stream(String),
    #[error("timed out waiting for the other device")]
    Timeout,
    #[error("the other device sent {0} before saying hello")]
    NoHello(String),
    #[error("{0} is not paired, so it may only ping or ask to pair")]
    NotPaired(String),
    #[error("no device matching \"{0}\" was found")]
    NotFound(String),
    #[error("more than one device matches \"{0}\"; use more of its ID")]
    Ambiguous(String),
    #[error("file transfer failed: {0}")]
    File(String),
}

fn err<E: std::fmt::Display>(f: fn(String) -> NetError) -> impl Fn(E) -> NetError {
    move |e| f(e.to_string())
}

/// The 6-digit code both devices show while pairing, such as `"482 913"`.
///
/// It is computed from both device IDs, so it only matches if each device
/// really is talking to the other (no one in the middle).
pub fn pairing_code(a: &DeviceId, b: &DeviceId) -> String {
    let (lo, hi) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sofadesk pairing code v1");
    hasher.update(&lo.0);
    hasher.update(&hi.0);
    let hash = hasher.finalize();
    let n = u32::from_be_bytes(hash.as_bytes()[..4].try_into().expect("4 bytes")) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// Reads an address someone typed, such as `192.168.1.20` or
/// `192.168.1.20:47021`, as a place to send the "who is there?" question.
/// Without a port, the default discovery port is used.
pub fn parse_target(s: &str) -> Option<SocketAddr> {
    let s = s.trim();
    if let Ok(addr) = s.parse::<SocketAddr>() {
        return Some(addr);
    }
    s.parse::<IpAddr>()
        .ok()
        .map(|ip| SocketAddr::new(ip, DEFAULT_DISCOVERY_PORT))
}

/// Settings for starting a [`Node`].
#[derive(Clone, Debug)]
pub struct NodeConfig {
    /// Where the identity and paired list live.
    pub settings_dir: PathBuf,
    pub device_name: String,
    pub device_kind: DeviceKind,
    /// Accept incoming connections and answer "who is there?" queries.
    /// The PC service does; a one-off command does not.
    pub listen: bool,
    /// Port for encrypted connections (0 = any free port).
    pub quic_port: u16,
    /// Port for the "who is there?" service, used when listening.
    pub discovery_port: u16,
    /// Use mDNS to find devices and to be found.
    pub mdns: bool,
}

impl NodeConfig {
    /// Settings for a device that listens on the default ports.
    pub fn listener(settings_dir: PathBuf, device_name: String, device_kind: DeviceKind) -> Self {
        Self {
            settings_dir,
            device_name,
            device_kind,
            listen: true,
            quic_port: DEFAULT_QUIC_PORT,
            discovery_port: DEFAULT_DISCOVERY_PORT,
            mdns: true,
        }
    }

    /// Settings for a device that only makes outgoing connections.
    pub fn client(settings_dir: PathBuf, device_name: String, device_kind: DeviceKind) -> Self {
        Self {
            listen: false,
            quic_port: 0,
            ..Self::listener(settings_dir, device_name, device_kind)
        }
    }
}

/// How a device was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundVia {
    Mdns,
    Udp,
    PairedList,
}

/// A device found on the network (or remembered from pairing).
#[derive(Clone, Debug, PartialEq)]
pub struct PeerInfo {
    pub id: DeviceId,
    pub name: Option<String>,
    pub kind: Option<DeviceKind>,
    pub addrs: Vec<SocketAddr>,
    pub via: FoundVia,
    pub paired: bool,
}

impl PeerInfo {
    /// The name if known, otherwise the short ID.
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.short())
    }
}

type Trust = Arc<Mutex<TrustStore>>;

/// This device on the network.
pub struct Node {
    endpoint: Endpoint,
    identity: DeviceIdentity,
    config: NodeConfig,
    trust: Trust,
    mdns: Option<MdnsAddressLookup>,
    lan_task: Option<JoinHandle<()>>,
}

impl Node {
    /// Loads (or creates) the identity and paired list, then starts networking.
    pub async fn start(config: NodeConfig) -> Result<Self, NetError> {
        let identity = DeviceIdentity::load_or_create(&config.settings_dir)?;
        let trust = Arc::new(Mutex::new(TrustStore::load(&config.settings_dir)?));

        let mut builder = Endpoint::builder(presets::Minimal)
            .secret_key(identity.secret_key().clone())
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                config.quic_port,
            ))
            .map_err(err(NetError::Start))?;
        if config.listen {
            builder = builder.alpns(vec![ALPN.to_vec()]);
        }
        let endpoint = builder.bind().await.map_err(|e| {
            if config.quic_port == 0 {
                NetError::Start(e.to_string())
            } else {
                NetError::PortInUse {
                    port: config.quic_port,
                    detail: e.to_string(),
                }
            }
        })?;

        let mdns = if config.mdns {
            let user_data = truncate(&config.device_name, 200).parse().ok();
            endpoint.set_user_data_for_address_lookup(user_data);
            let mdns = MdnsAddressLookup::builder()
                .service_name(MDNS_SERVICE)
                .advertise(config.listen)
                .build(endpoint.id())
                .map_err(err(NetError::Start))?;
            endpoint
                .address_lookup()
                .map_err(err(NetError::Start))?
                .add(mdns.clone());
            Some(mdns)
        } else {
            None
        };

        let lan_task = if config.listen {
            let quic_port = endpoint
                .bound_sockets()
                .first()
                .map(|a| a.port())
                .unwrap_or(config.quic_port);
            let announce = lan::Announce {
                id: identity.id(),
                name: config.device_name.clone(),
                kind: config.device_kind,
                quic_port,
            };
            Some(
                lan::serve(config.discovery_port, announce)
                    .await
                    .map_err(|e| {
                        NetError::Start(format!("discovery port {}: {e}", config.discovery_port))
                    })?,
            )
        } else {
            None
        };

        Ok(Self {
            endpoint,
            identity,
            config,
            trust,
            mdns,
            lan_task,
        })
    }

    pub fn id(&self) -> DeviceId {
        self.identity.id()
    }

    pub fn name(&self) -> &str {
        &self.config.device_name
    }

    /// The local addresses this node listens on.
    pub fn local_addrs(&self) -> Vec<SocketAddr> {
        self.endpoint.bound_sockets()
    }

    /// A snapshot of the paired-device list.
    pub fn paired(&self) -> Vec<crate::trust::PairedDevice> {
        self.trust.lock().expect("trust lock").devices().to_vec()
    }

    /// Removes a device from the paired list.
    pub fn unpair(&self, id: &DeviceId) -> Result<bool, NetError> {
        Ok(self.trust.lock().expect("trust lock").remove(id)?)
    }

    /// Looks for devices for `wait`, using mDNS and a UDP broadcast, plus any
    /// extra `targets` (such as an IP address someone typed, with the
    /// discovery port). Paired devices not seen are listed with their last
    /// known addresses.
    pub async fn discover(&self, wait: Duration, targets: &[SocketAddr]) -> Vec<PeerInfo> {
        let mut found: HashMap<DeviceId, PeerInfo> = HashMap::new();
        let me = self.id();

        let mut udp_targets = vec![lan::broadcast_target(DEFAULT_DISCOVERY_PORT)];
        udp_targets.extend_from_slice(targets);
        let udp = lan::query(&udp_targets, wait);

        let mdns = async {
            let mut list = Vec::new();
            if let Some(mdns) = &self.mdns {
                let mut events = mdns.subscribe().await;
                let deadline = tokio::time::Instant::now() + wait;
                while let Ok(Some(event)) = tokio::time::timeout_at(deadline, events.next()).await {
                    if let DiscoveryEvent::Discovered { endpoint_info, .. } = event {
                        list.push(endpoint_info);
                    }
                }
            }
            list
        };

        let (udp, mdns) = tokio::join!(udp, mdns);
        for info in mdns {
            let id = DeviceId::from(info.endpoint_id);
            if id == me {
                continue;
            }
            let addrs: Vec<SocketAddr> = info.data.ip_addrs().copied().collect();
            let name = info.data.user_data().map(|u| u.to_string());
            found.insert(
                id,
                PeerInfo {
                    id,
                    name,
                    kind: None,
                    addrs,
                    via: FoundVia::Mdns,
                    paired: false,
                },
            );
        }
        for answer in udp.unwrap_or_default() {
            let a = answer.announce;
            if a.id == me {
                continue;
            }
            let entry = found.entry(a.id).or_insert(PeerInfo {
                id: a.id,
                name: None,
                kind: None,
                addrs: Vec::new(),
                via: FoundVia::Udp,
                paired: false,
            });
            entry.name = Some(a.name);
            entry.kind = Some(a.kind);
            if !entry.addrs.contains(&answer.addr) {
                entry.addrs.insert(0, answer.addr);
            }
        }

        let trust = self.trust.lock().expect("trust lock");
        for device in trust.devices() {
            let Some(id) = device.device_id() else {
                continue;
            };
            match found.get_mut(&id) {
                Some(peer) => {
                    peer.paired = true;
                    if peer.name.is_none() {
                        peer.name = Some(device.name.clone());
                    }
                    peer.kind = peer.kind.or(device.kind);
                }
                None => {
                    found.insert(
                        id,
                        PeerInfo {
                            id,
                            name: Some(device.name.clone()),
                            kind: device.kind,
                            addrs: device.last_addrs.clone(),
                            via: FoundVia::PairedList,
                            paired: true,
                        },
                    );
                }
            }
        }
        let mut list: Vec<PeerInfo> = found.into_values().collect();
        list.sort_by_key(|p| p.label().to_lowercase());
        list
    }

    /// Finds one device by name, ID (full or the start of it), or IP address.
    pub async fn find(&self, target: &str, wait: Duration) -> Result<PeerInfo, NetError> {
        let target = target.trim();
        let mut extra = Vec::new();
        let mut want_ip = None;
        if let Ok(addr) = target.parse::<SocketAddr>() {
            extra.push(addr);
            want_ip = Some(addr.ip());
        } else if let Ok(ip) = target.parse::<IpAddr>() {
            extra.push(SocketAddr::new(ip, DEFAULT_DISCOVERY_PORT));
            want_ip = Some(ip);
        }
        let peers = self.discover(wait, &extra).await;
        let wanted = target.to_lowercase().replace('-', "");
        let matches: Vec<PeerInfo> = peers
            .into_iter()
            .filter(|p| match want_ip {
                Some(ip) => p.addrs.iter().any(|a| a.ip() == ip),
                None => {
                    p.name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(target))
                        || (wanted.len() >= 4 && p.id.to_string().starts_with(&wanted))
                }
            })
            .collect();
        match matches.len() {
            0 => Err(NetError::NotFound(target.to_string())),
            1 => Ok(matches.into_iter().next().expect("one")),
            _ => Err(NetError::Ambiguous(target.to_string())),
        }
    }

    /// Connects to a device and says hello.
    pub async fn connect(&self, peer: &PeerInfo) -> Result<Session, NetError> {
        let key = peer
            .id
            .to_public_key()
            .ok_or_else(|| NetError::Connect("the device ID is not valid".into()))?;
        let addr = EndpointAddr::from_parts(key, peer.addrs.iter().copied().map(TransportAddr::Ip));
        let conn = tokio::time::timeout(CONNECT_TIMEOUT, self.endpoint.connect(addr, ALPN))
            .await
            .map_err(|_| NetError::Timeout)?
            .map_err(err(NetError::Connect))?;
        let (send, recv) = tokio::time::timeout(CONNECT_TIMEOUT, conn.open_bi())
            .await
            .map_err(|_| NetError::Timeout)?
            .map_err(err(NetError::Connect))?;
        let mut session = self.session(conn, send, recv);
        session.send(&self.hello()).await?;
        session.read_hello().await?;
        Ok(session)
    }

    /// Waits for the next incoming connection and says hello. Returns `None`
    /// once the node is shut down. Errors are about one connection only;
    /// keep accepting after them.
    pub async fn accept(&self) -> Option<Result<Session, NetError>> {
        let incoming = self.endpoint.accept().await?;
        Some(
            async {
                let conn = tokio::time::timeout(CONNECT_TIMEOUT, incoming)
                    .await
                    .map_err(|_| NetError::Timeout)?
                    .map_err(err(NetError::Connect))?;
                let (send, recv) = tokio::time::timeout(CONNECT_TIMEOUT, conn.accept_bi())
                    .await
                    .map_err(|_| NetError::Timeout)?
                    .map_err(err(NetError::Connect))?;
                let mut session = self.session(conn, send, recv);
                session.read_hello().await?;
                session.send(&self.hello()).await?;
                Ok(session)
            }
            .await,
        )
    }

    /// Closes all connections and stops networking.
    pub async fn shutdown(self) {
        if let Some(task) = &self.lan_task {
            task.abort();
        }
        self.endpoint.close().await;
    }

    fn hello(&self) -> Message {
        Message::Hello {
            device_name: self.config.device_name.clone(),
            device_kind: self.config.device_kind,
            app_version: crate::VERSION.to_string(),
        }
    }

    fn session(&self, conn: Connection, send: SendStream, recv: RecvStream) -> Session {
        let peer_id = DeviceId::from(conn.remote_id());
        Session {
            peer_id,
            my_id: self.id(),
            peer_name: peer_id.short(),
            peer_kind: None,
            conn,
            send: MessageSender(Arc::new(tokio::sync::Mutex::new(send))),
            recv,
            trust: self.trust.clone(),
        }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        if let Some(task) = &self.lan_task {
            task.abort();
        }
    }
}

/// An open connection to one device.
pub struct Session {
    peer_id: DeviceId,
    my_id: DeviceId,
    peer_name: String,
    peer_kind: Option<DeviceKind>,
    conn: Connection,
    send: MessageSender,
    recv: RecvStream,
    trust: Trust,
}

/// Sends messages on a session from any task (for example a background file
/// transfer reporting that it finished). Cheap to clone.
#[derive(Clone)]
pub struct MessageSender(Arc<tokio::sync::Mutex<SendStream>>);

impl MessageSender {
    /// Sends one message.
    pub async fn send(&self, message: &Message) -> Result<(), NetError> {
        let frame = message.to_frame()?;
        self.0
            .lock()
            .await
            .write_all(&frame)
            .await
            .map_err(err(NetError::Stream))
    }
}

impl Session {
    pub fn peer_id(&self) -> DeviceId {
        self.peer_id
    }

    pub fn peer_name(&self) -> &str {
        &self.peer_name
    }

    pub fn peer_kind(&self) -> Option<DeviceKind> {
        self.peer_kind
    }

    /// Whether the other device is on the paired list.
    pub fn is_paired(&self) -> bool {
        self.trust
            .lock()
            .expect("trust lock")
            .is_paired(&self.peer_id)
    }

    /// The code both screens should show while pairing.
    pub fn pairing_code(&self) -> String {
        pairing_code(&self.my_id, &self.peer_id)
    }

    /// The network address the other device is using.
    pub fn peer_addrs(&self) -> Vec<SocketAddr> {
        self.conn
            .paths()
            .iter()
            .filter_map(|p| match p.remote_addr() {
                TransportAddr::Ip(a) => Some(*a),
                _ => None,
            })
            .collect()
    }

    /// Sends one message.
    pub async fn send(&mut self, message: &Message) -> Result<(), NetError> {
        self.send.send(message).await
    }

    /// A sender for this session that other tasks can use.
    pub fn sender(&self) -> MessageSender {
        self.send.clone()
    }

    /// The underlying connection (for file streams).
    pub fn connection(&self) -> Connection {
        self.conn.clone()
    }

    /// Receives the next message. `Ok(None)` means the other side closed the
    /// connection. An unpaired device that sends anything except ping or
    /// pairing messages gets [`NetError::NotPaired`].
    pub async fn recv(&mut self) -> Result<Option<Message>, NetError> {
        let Some(message) = self.recv_raw().await? else {
            return Ok(None);
        };
        let allowed_unpaired = matches!(
            message,
            Message::Ping(_)
                | Message::Pong(_)
                | Message::PairRequest
                | Message::PairAccept
                | Message::PairReject { .. }
        );
        if !allowed_unpaired && !self.is_paired() {
            return Err(NetError::NotPaired(self.peer_name.clone()));
        }
        Ok(Some(message))
    }

    /// Asks the other device to pair and waits up to `wait` for its person to
    /// decide. On acceptance the device is saved as paired. Returns whether it
    /// was accepted.
    pub async fn request_pairing(&mut self, wait: Duration) -> Result<bool, NetError> {
        self.send(&Message::PairRequest).await?;
        loop {
            let message = tokio::time::timeout(wait, self.recv())
                .await
                .map_err(|_| NetError::Timeout)??;
            match message {
                Some(Message::PairAccept) => {
                    self.remember()?;
                    return Ok(true);
                }
                Some(Message::PairReject { .. }) | None => return Ok(false),
                Some(Message::Ping(n)) => self.send(&Message::Pong(n)).await?,
                Some(_) => {}
            }
        }
    }

    /// Accepts a pairing request: saves the device and tells it.
    pub async fn accept_pairing(&mut self) -> Result<(), NetError> {
        self.remember()?;
        self.send(&Message::PairAccept).await
    }

    /// Declines a pairing request.
    pub async fn reject_pairing(&mut self, reason: &str) -> Result<(), NetError> {
        self.send(&Message::PairReject {
            reason: reason.to_string(),
        })
        .await
    }

    /// Sends a ping and returns the round-trip time.
    pub async fn ping(&mut self) -> Result<Duration, NetError> {
        let n = u64::from(getrandom::u32().unwrap_or(1));
        let start = tokio::time::Instant::now();
        self.send(&Message::Ping(n)).await?;
        loop {
            match tokio::time::timeout(CONNECT_TIMEOUT, self.recv())
                .await
                .map_err(|_| NetError::Timeout)??
            {
                Some(Message::Pong(m)) if m == n => return Ok(start.elapsed()),
                Some(Message::Ping(m)) => self.send(&Message::Pong(m)).await?,
                Some(_) => {}
                None => return Err(NetError::Stream("closed before answering".into())),
            }
        }
    }

    /// Closes the connection politely, after sent data has been delivered.
    pub async fn close(self) {
        let mut send = self.send.0.lock().await;
        let _ = send.finish();
        let _ = tokio::time::timeout(Duration::from_secs(2), send.stopped()).await;
        self.conn.close(0u32.into(), b"bye");
    }

    fn remember(&mut self) -> Result<(), NetError> {
        let addrs = self.peer_addrs();
        self.trust.lock().expect("trust lock").add(
            &self.peer_id,
            &self.peer_name,
            self.peer_kind,
            addrs,
        )?;
        Ok(())
    }

    async fn read_hello(&mut self) -> Result<(), NetError> {
        let message = tokio::time::timeout(CONNECT_TIMEOUT, self.recv_raw())
            .await
            .map_err(|_| NetError::Timeout)??;
        match message {
            Some(Message::Hello {
                device_name,
                device_kind,
                ..
            }) => {
                self.peer_name = truncate(&device_name, 64);
                self.peer_kind = Some(device_kind);
                let addrs = self.peer_addrs();
                self.trust
                    .lock()
                    .expect("trust lock")
                    .update_addrs(&self.peer_id, addrs)?;
                Ok(())
            }
            Some(other) => Err(NetError::NoHello(format!("{other:?}"))),
            None => Err(NetError::Stream("closed during hello".into())),
        }
    }

    async fn recv_raw(&mut self) -> Result<Option<Message>, NetError> {
        use iroh::endpoint::ReadExactError;
        let mut header = [0u8; 4];
        match self.recv.read_exact(&mut header).await {
            Ok(()) => {}
            Err(ReadExactError::FinishedEarly(0)) => return Ok(None),
            Err(e) => return Err(NetError::Stream(e.to_string())),
        }
        let len = Message::frame_len(header)?;
        let mut body = vec![0u8; len];
        self.recv
            .read_exact(&mut body)
            .await
            .map_err(err(NetError::Stream))?;
        Ok(Some(Message::from_body(&body)?))
    }
}

fn truncate(s: &str, max_bytes: usize) -> String {
    let mut end = s.len().min(max_bytes);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_code_is_the_same_on_both_sides_and_six_digits() {
        let a = DeviceId([1; 32]);
        let b = DeviceId([2; 32]);
        let code = pairing_code(&a, &b);
        assert_eq!(code, pairing_code(&b, &a));
        assert_eq!(code.len(), 7);
        assert!(code.chars().enumerate().all(|(i, c)| if i == 3 {
            c == ' '
        } else {
            c.is_ascii_digit()
        }));
        assert_ne!(code, pairing_code(&a, &DeviceId([3; 32])));
    }

    #[test]
    fn truncate_respects_characters() {
        assert_eq!(truncate("héllo", 2), "h");
        assert_eq!(truncate("abc", 10), "abc");
    }
}
