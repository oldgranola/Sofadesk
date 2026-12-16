//! `sofadeskd`: the SofaDesk PC service.
//!
//! Waits for other devices, asks you to approve pairing (in this terminal for
//! now; the desktop window in step 7 will take over), and for paired devices
//! moves the mouse, presses keys, types text and opens links.

mod input;

use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use clap::Parser;
use input::{EnigoOutput, Output, Planner, PrintOutput};
use sofadesk_core::identity;
use sofadesk_core::message::{DeviceKind, InputEvent, Message};
use sofadesk_core::net::transfer::{self, Offer};
use sofadesk_core::net::{DEFAULT_DISCOVERY_PORT, DEFAULT_QUIC_PORT, Node, NodeConfig, Session};
use tokio::sync::Mutex;

#[derive(Parser)]
#[command(
    name = "sofadeskd",
    version,
    about = "SofaDesk PC service: lets paired devices control this PC"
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
    /// Turn off mDNS.
    #[arg(long)]
    no_mdns: bool,
    /// Folder for received files (default: ~/Downloads/SofaDesk).
    #[arg(long, value_name = "FOLDER")]
    downloads: Option<PathBuf>,
    /// Print received input instead of performing it (for testing).
    #[arg(long)]
    dry_run: bool,
}

/// A job for the input thread.
enum Job {
    Input(u64, InputEvent),
    /// A device disconnected: release anything it was holding.
    Release(u64),
}

#[tokio::main]
async fn main() {
    if let Err(e) = run(Args::parse()).await {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

async fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let dir = match args.config_dir {
        Some(d) => d,
        None => identity::default_settings_dir()?,
    };
    let name = args
        .name
        .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());

    if std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("wayland"))
        && !args.dry_run
    {
        eprintln!("Note: this desktop uses Wayland. Remote mouse and keyboard may not work yet;");
        eprintln!("      Linux Mint Cinnamon's normal (X11) session is supported.");
    }

    let output: Box<dyn Output + Send> = if args.dry_run {
        Box::new(PrintOutput)
    } else {
        Box::new(EnigoOutput::new()?)
    };
    let jobs = start_input_thread(output);

    let mut config = NodeConfig::listener(dir, name, DeviceKind::Desktop);
    config.quic_port = args.port;
    config.discovery_port = args.discovery_port;
    config.mdns = !args.no_mdns;
    let node = Arc::new(Node::start(config).await?);
    println!(
        "SofaDesk is running as \"{}\" ({}).",
        node.name(),
        node.id().short()
    );
    println!("Paired devices: {}", node.paired().len());
    if args.dry_run {
        println!("Dry run: input will be printed, not performed.");
    }
    println!("Press Ctrl+C to stop.");

    let dry_run = args.dry_run;
    let downloads = Arc::new(
        args.downloads
            .clone()
            .unwrap_or_else(transfer::default_download_dir),
    );
    println!("Received files go to {}", downloads.display());
    let prompt_lock = Arc::new(Mutex::new(()));
    let accept_loop = {
        let node = node.clone();
        async move {
            let mut next_id = 0u64;
            while let Some(result) = node.accept().await {
                match result {
                    Ok(session) => {
                        next_id += 1;
                        tokio::spawn(serve(
                            session,
                            next_id,
                            prompt_lock.clone(),
                            jobs.clone(),
                            dry_run,
                            downloads.clone(),
                        ));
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
    Ok(())
}

/// Input runs on its own thread: the desktop connection is not thread-safe,
/// and this keeps events from different devices in order.
fn start_input_thread(mut output: Box<dyn Output + Send>) -> mpsc::Sender<Job> {
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        let mut planners: std::collections::HashMap<u64, Planner> = Default::default();
        for job in rx {
            let actions = match job {
                Job::Input(session, event) => planners.entry(session).or_default().plan(&event),
                Job::Release(session) => planners
                    .remove(&session)
                    .map(|mut p| p.release_all())
                    .unwrap_or_default(),
            };
            for action in &actions {
                if let Err(e) = output.perform(action) {
                    eprintln!("Could not perform {action:?}: {e}");
                }
            }
        }
    });
    tx
}

/// Handles one connected device.
async fn serve(
    mut session: Session,
    session_id: u64,
    prompt_lock: Arc<Mutex<()>>,
    jobs: mpsc::Sender<Job>,
    dry_run: bool,
    downloads: Arc<PathBuf>,
) {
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
            }
            Ok(Some(Message::Input(event))) => {
                if jobs.send(Job::Input(session_id, event)).is_err() {
                    break;
                }
            }
            Ok(Some(Message::OpenUrl(url))) if dry_run => println!("  would open: {url}"),
            Ok(Some(Message::OpenUrl(url))) => match open_url(&url) {
                Ok(()) => println!("{who} opened {url}"),
                Err(e) => eprintln!("{who}: {e}"),
            },
            Ok(Some(message @ Message::FileOffer { .. })) => {
                let offer = Offer::from_message(&message).expect("is an offer");
                println!(
                    "Receiving \"{}\" ({}) from {who}...",
                    offer.name,
                    human_size(offer.size)
                );
                let (sender, conn, dir, who) = (
                    session.sender(),
                    session.connection(),
                    (*downloads).clone(),
                    who.clone(),
                );
                tokio::spawn(async move {
                    match transfer::accept_and_receive(sender, conn, offer, dir).await {
                        Ok(path) => println!("Saved {} (from {who})", path.display()),
                        Err(e) => eprintln!("A file from {who} was not saved: {e}"),
                    }
                });
            }
            Ok(Some(Message::PairReject { .. })) => println!("{who} cancelled pairing."),
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(e) => {
                eprintln!("{who}: {e}");
                break;
            }
        }
    }
    let _ = jobs.send(Job::Release(session_id));
    println!("{who} disconnected.");
}

/// A size such as "3.2 MB".
fn human_size(bytes: u64) -> String {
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

#[cfg(test)]
mod tests {
    use super::{human_size, is_web_url};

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
