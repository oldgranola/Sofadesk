//! `sofadesk`: the SofaDesk command-line tool.
//!
//! Step 2 commands: show this device's ID, find devices, pair, ping, list and
//! unpair. `listen` stands in for the PC service until step 3.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};
use sofadesk_core::identity::{self, DeviceIdentity};
use sofadesk_core::message::{DeviceKind, Message};
use sofadesk_core::net::{
    DEFAULT_DISCOVERY_PORT, DEFAULT_QUIC_PORT, FoundVia, NetError, Node, NodeConfig, PeerInfo,
    Session,
};
use sofadesk_core::trust::TrustStore;
use tokio::sync::Mutex;

#[derive(Parser)]
#[command(
    name = "sofadesk",
    version,
    about = "SofaDesk: control and share between your phone and PCs"
)]
struct Cli {
    /// Settings folder (default: ~/.config/sofadesk). Use a different folder
    /// to run a second, separate device on the same computer for testing.
    #[arg(long, global = true, value_name = "FOLDER")]
    config_dir: Option<PathBuf>,

    /// This device's name as others see it (default: the computer's name).
    #[arg(long, global = true)]
    name: Option<String>,

    /// Turn off mDNS (use only the UDP search and typed addresses).
    #[arg(long, global = true)]
    no_mdns: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show this device's name and ID.
    Id,
    /// Wait for other devices: approve pairing requests and answer pings.
    /// (The PC service will take over this job in step 3.)
    Listen {
        /// Port for encrypted connections.
        #[arg(long, default_value_t = DEFAULT_QUIC_PORT)]
        port: u16,
        /// Port for the "who is there?" search.
        #[arg(long, default_value_t = DEFAULT_DISCOVERY_PORT)]
        discovery_port: u16,
    },
    /// List devices on the network, plus paired devices.
    Find {
        /// How long to search, in seconds.
        #[arg(long, default_value_t = 3)]
        seconds: u64,
        /// Also ask these addresses directly (for example 192.168.1.20).
        addresses: Vec<String>,
    },
    /// Pair with a device, by name, ID or IP address.
    Pair { target: String },
    /// Check the connection to a device and show the round-trip time.
    Ping { target: String },
    /// List paired devices.
    Devices,
    /// Forget a paired device, by name or ID.
    Unpair { target: String },
}

const SEARCH: Duration = Duration::from_secs(3);

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let dir = match &cli.config_dir {
        Some(d) => d.clone(),
        None => identity::default_settings_dir()?,
    };
    let name = cli
        .name
        .clone()
        .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
    let client = || {
        let mut c = NodeConfig::client(dir.clone(), name.clone(), DeviceKind::Desktop);
        c.mdns = !cli.no_mdns;
        c
    };

    match cli.command {
        Command::Id => {
            let identity = DeviceIdentity::load_or_create(&dir)?;
            println!("Name:      {name}");
            println!("Short ID:  {}", identity.id().short());
            println!("Full ID:   {}", identity.id());
            println!("Settings:  {}", dir.display());
        }
        Command::Devices => {
            let store = TrustStore::load(&dir)?;
            if store.devices().is_empty() {
                println!(
                    "No paired devices yet. Pair one with: sofadesk pair <name or IP address>"
                );
            }
            for d in store.devices() {
                let short = d.device_id().map(|i| i.short()).unwrap_or_default();
                println!("{:<24} {short}", d.name);
            }
        }
        Command::Unpair { target } => {
            let mut store = TrustStore::load(&dir)?;
            let wanted = target.to_lowercase().replace('-', "");
            let matches: Vec<_> = store
                .devices()
                .iter()
                .filter(|d| {
                    d.name.eq_ignore_ascii_case(&target)
                        || (wanted.len() >= 4 && d.id.starts_with(&wanted))
                })
                .filter_map(|d| d.device_id().map(|id| (id, d.name.clone())))
                .collect();
            match matches.as_slice() {
                [] => return Err(NetError::NotFound(target).into()),
                [(id, name)] => {
                    store.remove(id)?;
                    println!("Forgot {name}. It will need to pair again.");
                }
                _ => return Err(NetError::Ambiguous(target).into()),
            }
        }
        Command::Find { seconds, addresses } => {
            let node = Node::start(client()).await?;
            let targets = addresses
                .iter()
                .map(|a| parse_discovery_target(a))
                .collect::<Result<Vec<_>, _>>()?;
            println!("Searching for {seconds} seconds...");
            let peers = node.discover(Duration::from_secs(seconds), &targets).await;
            if peers.is_empty() {
                println!("No devices found. Is `sofadesk listen` running on the other device?");
            }
            for p in &peers {
                print_peer(p);
            }
            node.shutdown().await;
        }
        Command::Pair { target } => {
            let node = Node::start(client()).await?;
            let peer = node.find(&target, SEARCH).await?;
            let mut session = node.connect(&peer).await?;
            if session.is_paired() {
                println!("Already paired with {}.", session.peer_name());
            } else {
                println!(
                    "Connected to {} ({}).",
                    session.peer_name(),
                    peer.id.short()
                );
                println!();
                println!("    Pairing code:  {}", session.pairing_code());
                println!();
                if ask("Does the other device show the same code? [y/N] ").await {
                    println!(
                        "Waiting for {} to accept (up to 2 minutes)...",
                        session.peer_name()
                    );
                    if session.request_pairing(Duration::from_secs(120)).await? {
                        println!("Paired with {}.", session.peer_name());
                    } else {
                        println!("{} declined pairing.", session.peer_name());
                    }
                } else {
                    session.reject_pairing("codes did not match").await.ok();
                    println!(
                        "Not paired. If the codes differ, someone else may be on the network."
                    );
                }
            }
            session.close().await;
            node.shutdown().await;
        }
        Command::Ping { target } => {
            let node = Node::start(client()).await?;
            let peer = node.find(&target, SEARCH).await?;
            let mut session = node.connect(&peer).await?;
            let rtt = session.ping().await?;
            let state = if session.is_paired() {
                "paired"
            } else {
                "not paired"
            };
            println!(
                "{} answered in {:.1} ms ({state}).",
                session.peer_name(),
                rtt.as_secs_f64() * 1000.0
            );
            session.close().await;
            node.shutdown().await;
        }
        Command::Listen {
            port,
            discovery_port,
        } => {
            let mut config = NodeConfig::listener(dir.clone(), name.clone(), DeviceKind::Desktop);
            config.quic_port = port;
            config.discovery_port = discovery_port;
            config.mdns = !cli.no_mdns;
            let node = Arc::new(Node::start(config).await?);
            println!("Listening as \"{}\" ({}).", node.name(), node.id().short());
            for addr in node.local_addrs() {
                println!("  connections on {addr}, search on port {discovery_port}");
            }
            println!("Press Ctrl+C to stop.");
            let prompt_lock = Arc::new(Mutex::new(()));
            let accept_loop = {
                let node = node.clone();
                async move {
                    while let Some(result) = node.accept().await {
                        match result {
                            Ok(session) => {
                                tokio::spawn(serve(session, prompt_lock.clone()));
                            }
                            Err(e) => eprintln!("A connection failed: {e}"),
                        }
                    }
                }
            };
            tokio::select! {
                _ = accept_loop => {}
                _ = tokio::signal::ctrl_c() => println!("\nStopping."),
            }
            if let Ok(node) = Arc::try_unwrap(node) {
                node.shutdown().await;
            }
        }
    }
    Ok(())
}

/// Handles one incoming connection for `listen`.
async fn serve(mut session: Session, prompt_lock: Arc<Mutex<()>>) {
    let who = format!("{} ({})", session.peer_name(), session.peer_id().short());
    println!(
        "{who} connected{}.",
        if session.is_paired() {
            ""
        } else {
            " (not paired)"
        }
    );
    loop {
        match session.recv().await {
            Ok(Some(Message::PairRequest)) => {
                let _guard = prompt_lock.lock().await;
                println!();
                println!("{who} wants to pair.");
                println!();
                println!("    Pairing code:  {}", session.pairing_code());
                println!();
                let accepted =
                    ask("Does the other device show the same code? Accept? [y/N] ").await;
                let result = if accepted {
                    session
                        .accept_pairing()
                        .await
                        .map(|_| println!("Paired with {who}."))
                } else {
                    session
                        .reject_pairing("declined")
                        .await
                        .map(|_| println!("Declined {who}."))
                };
                if let Err(e) = result {
                    eprintln!("Pairing with {who} failed: {e}");
                }
            }
            Ok(Some(Message::Ping(n))) => {
                if session.send(&Message::Pong(n)).await.is_err() {
                    break;
                }
                println!("Ping from {who}.");
            }
            Ok(Some(Message::PairReject { .. })) => println!("{who} cancelled pairing."),
            Ok(Some(other)) => println!("From {who}: {other:?}"),
            Ok(None) => break,
            Err(e) => {
                eprintln!("{who}: {e}");
                break;
            }
        }
    }
    println!("{who} disconnected.");
}

/// Asks a yes/no question on the terminal. Anything but y/yes is no.
async fn ask(question: &str) -> bool {
    use std::io::Write;
    print!("{question}");
    let _ = std::io::stdout().flush();
    tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).ok();
        matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
    })
    .await
    .unwrap_or(false)
}

fn parse_discovery_target(s: &str) -> Result<std::net::SocketAddr, String> {
    if let Ok(addr) = s.parse() {
        return Ok(addr);
    }
    s.parse::<std::net::IpAddr>()
        .map(|ip| std::net::SocketAddr::new(ip, DEFAULT_DISCOVERY_PORT))
        .map_err(|_| format!("\"{s}\" is not an IP address"))
}

fn print_peer(p: &PeerInfo) {
    let addr = p
        .addrs
        .first()
        .map(|a| a.to_string())
        .unwrap_or_else(|| "-".into());
    let how = match p.via {
        FoundVia::Mdns => "found by mDNS",
        FoundVia::Udp => "found by search",
        FoundVia::PairedList => "not seen now",
    };
    let paired = if p.paired { "paired" } else { "not paired" };
    println!(
        "{:<24} {}  {:<22} {paired}, {how}",
        p.label(),
        p.id.short(),
        addr
    );
}
