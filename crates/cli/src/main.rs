//! `sofadesk`: the SofaDesk command-line tool.
//!
//! Commands: show this device's ID, find devices, pair, ping, list and unpair,
//! and send input to a paired PC running `sofadeskd` (keys, text, clicks,
//! mouse moves, scrolling, links and the default remote buttons).

use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand};
use sofadesk_core::identity::{self, DeviceIdentity};
use sofadesk_core::message::{ButtonAction, DeviceKind, InputEvent, Message, MouseButton};
use sofadesk_core::net::transfer::SendOutcome;
use sofadesk_core::net::{
    DEFAULT_DISCOVERY_PORT, FoundVia, NetError, Node, NodeConfig, PeerInfo, Session,
};
use sofadesk_core::presets;
use sofadesk_core::shortcut::Shortcut;
use sofadesk_core::trust::TrustStore;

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
    /// Press a shortcut on the PC, for example `alt+super+8` or `f11`.
    Key {
        shortcut: String,
        #[command(flatten)]
        to: To,
    },
    /// Type text on the PC.
    Type {
        text: String,
        #[command(flatten)]
        to: To,
    },
    /// Click a mouse button on the PC: left (default), middle or right.
    Click {
        #[arg(default_value = "left")]
        button: String,
        /// Double-click.
        #[arg(long)]
        double: bool,
        #[command(flatten)]
        to: To,
    },
    /// Move the PC's mouse pointer by this many pixels (negative = left/up).
    Move {
        #[arg(allow_hyphen_values = true)]
        dx: f32,
        #[arg(allow_hyphen_values = true)]
        dy: f32,
        #[command(flatten)]
        to: To,
    },
    /// Scroll on the PC: positive = down, negative = up.
    Scroll {
        #[arg(allow_hyphen_values = true)]
        steps: f32,
        #[command(flatten)]
        to: To,
    },
    /// Open a web link in the PC's browser.
    Open {
        url: String,
        #[command(flatten)]
        to: To,
    },
    /// Send one or more files to a paired device.
    Send {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        to: To,
    },
    /// List the default remote buttons and the keys they send.
    Buttons,
    /// Press one of the default remote buttons, for example `lens` or `next-tab`.
    Press {
        button: String,
        #[command(flatten)]
        to: To,
    },
}

/// Which paired device to send to.
#[derive(clap::Args)]
struct To {
    /// Device name or ID (needed only if more than one device is paired).
    #[arg(long)]
    to: Option<String>,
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
                println!("No devices found. Is `sofadeskd` running on the other device?");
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
        Command::Send { files, to } => {
            send_files(client(), &to, &files).await?;
        }
        Command::Buttons => {
            for b in presets::default_buttons() {
                println!("{:<14} {:<10} {}", b.id, b.label, b.shortcut);
            }
        }
        Command::Key { shortcut, to } => {
            let shortcut: Shortcut = shortcut.parse()?;
            send(
                client(),
                &to,
                Message::Input(InputEvent::Shortcut(shortcut)),
            )
            .await?;
        }
        Command::Press { button, to } => {
            let preset = presets::default_buttons()
                .into_iter()
                .find(|b| b.id.eq_ignore_ascii_case(&button))
                .ok_or_else(|| format!("no button called \"{button}\"; see `sofadesk buttons`"))?;
            send(
                client(),
                &to,
                Message::Input(InputEvent::Shortcut(preset.shortcut)),
            )
            .await?;
        }
        Command::Type { text, to } => {
            send(client(), &to, Message::Input(InputEvent::Text(text))).await?;
        }
        Command::Click { button, double, to } => {
            let button = match button.to_lowercase().as_str() {
                "left" | "l" => MouseButton::Left,
                "middle" | "m" => MouseButton::Middle,
                "right" | "r" => MouseButton::Right,
                other => {
                    return Err(format!(
                        "\"{other}\" is not a mouse button (left, middle or right)"
                    )
                    .into());
                }
            };
            let action = if double {
                ButtonAction::DoubleClick
            } else {
                ButtonAction::Click
            };
            send(
                client(),
                &to,
                Message::Input(InputEvent::MouseButton { button, action }),
            )
            .await?;
        }
        Command::Move { dx, dy, to } => {
            send(
                client(),
                &to,
                Message::Input(InputEvent::MouseMove { dx, dy }),
            )
            .await?;
        }
        Command::Scroll { steps, to } => {
            send(
                client(),
                &to,
                Message::Input(InputEvent::Scroll { dx: 0.0, dy: steps }),
            )
            .await?;
        }
        Command::Open { url, to } => {
            send(client(), &to, Message::OpenUrl(url)).await?;
        }
    }
    Ok(())
}

/// Connects to a paired device (the only one, or the one named with --to).
async fn connect_paired(node: &Node, to: &To) -> Result<Session, Box<dyn std::error::Error>> {
    let target = match &to.to {
        Some(t) => t.clone(),
        None => match node.paired().as_slice() {
            [only] => only.id.clone(),
            [] => {
                return Err(
                    "no paired devices yet; pair one with: sofadesk pair <name or IP address>"
                        .into(),
                );
            }
            _ => return Err("more than one device is paired; choose one with --to <name>".into()),
        },
    };
    let peer = node.find(&target, SEARCH).await?;
    let session = node.connect(&peer).await?;
    if !session.is_paired() {
        let label = peer.label();
        session.close().await;
        return Err(
            format!("{label} is not paired; pair first with: sofadesk pair {target}").into(),
        );
    }
    Ok(session)
}

/// Sends files one after another, showing progress.
async fn send_files(
    config: NodeConfig,
    to: &To,
    files: &[PathBuf],
) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write;
    let node = Node::start(config).await?;
    let mut session = connect_paired(&node, to).await?;
    let mut failures = 0;
    for path in files {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let result = session
            .send_file(path, |sent, total| {
                let percent = (sent * 100).checked_div(total).unwrap_or(100);
                print!("\rSending {name}: {percent}%   ");
                let _ = std::io::stdout().flush();
            })
            .await;
        println!();
        match result {
            Ok(SendOutcome::Delivered) => println!("  {name} arrived safely."),
            Ok(SendOutcome::Rejected(reason)) => {
                failures += 1;
                println!("  {} declined {name}: {reason}", session.peer_name());
            }
            Ok(SendOutcome::Damaged) => {
                failures += 1;
                println!("  {name} was damaged on the way and was discarded; try again.");
            }
            Err(e) => {
                failures += 1;
                println!("  {name} was not sent: {e}");
            }
        }
    }
    session.close().await;
    node.shutdown().await;
    if failures > 0 {
        return Err(format!("{failures} of {} files were not delivered", files.len()).into());
    }
    Ok(())
}

/// Connects to a paired device, sends one message and closes.
async fn send(
    config: NodeConfig,
    to: &To,
    message: Message,
) -> Result<(), Box<dyn std::error::Error>> {
    let node = Node::start(config).await?;
    let mut session = connect_paired(&node, to).await?;
    session.send(&message).await?;
    println!("Sent to {}.", session.peer_name());
    session.close().await;
    node.shutdown().await;
    Ok(())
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
