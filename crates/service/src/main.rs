//! `sofadeskd`: the SofaDesk PC service, in a terminal.
//!
//! Waits for other devices, asks you to approve pairing in this terminal,
//! and for paired devices moves the mouse, presses keys, types text, opens
//! links and saves files. The desktop window (`sofadesk-desktop`) runs the
//! same service with a popup for pairing instead.

use std::path::PathBuf;

use clap::Parser;
use sofadesk_core::identity;
use sofadesk_core::message::DeviceKind;
use sofadesk_core::net::{DEFAULT_DISCOVERY_PORT, DEFAULT_QUIC_PORT, NodeConfig};
use sofadesk_service::{Event, Host, HostConfig, SaveRules, human_size, is_wayland};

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

    if is_wayland() && !args.dry_run {
        eprintln!("Note: this desktop uses Wayland. Remote mouse and keyboard may not work yet;");
        eprintln!("      Linux Mint Cinnamon's normal (X11) session is supported.");
    }

    // The same save folders as the window's Settings tab; --downloads wins.
    let mut save = SaveRules::load(&dir);
    if let Some(folder) = args.downloads {
        save.folder = folder;
    }
    let mut node = NodeConfig::listener(dir, name, DeviceKind::Desktop);
    node.quic_port = args.port;
    node.discovery_port = args.discovery_port;
    node.mdns = !args.no_mdns;
    let config = HostConfig {
        node,
        save,
        dry_run: args.dry_run,
    };
    let (tx, mut events) = tokio::sync::mpsc::unbounded_channel();
    let host = Host::start(config, tx).await?;
    println!(
        "SofaDesk is running as \"{}\" ({}).",
        host.name(),
        host.id().short()
    );
    println!("Paired devices: {}", host.paired().len());
    if args.dry_run {
        println!("Dry run: input will be printed, not performed.");
    }
    println!("Received files go to {}", host.downloads().display());
    println!("Press Ctrl+C to stop.");

    loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(event) => show(event).await,
                None => break,
            },
            _ = tokio::signal::ctrl_c() => {
                println!("\nStopping.");
                break;
            }
        }
    }
    host.shutdown().await;
    Ok(())
}

/// Prints an event; asks in the terminal for pairing requests.
async fn show(event: Event) {
    match event {
        Event::Connected { who, paired } => {
            println!(
                "{who} connected{}.",
                if paired { "" } else { " (not paired)" }
            )
        }
        Event::Disconnected { who, .. } => println!("{who} disconnected."),
        Event::PairRequest(prompt) => {
            println!();
            println!("{} wants to pair.", prompt.who);
            println!();
            println!("    Pairing code:  {}", prompt.code);
            println!();
            let accepted = ask("Does the other device show the same code? Accept? [y/N] ").await;
            prompt.answer(accepted);
        }
        Event::Paired { who } => println!("Paired with {who}."),
        Event::Declined { who } => println!("Declined {who}."),
        Event::PairCancelled { who } => println!("{who} cancelled pairing."),
        Event::Receiving { who, name, size } => {
            println!("Receiving \"{name}\" ({}) from {who}...", human_size(size))
        }
        Event::ReceiveProgress { .. } => {}
        Event::Saved { who, path } => println!("Saved {} (from {who})", path.display()),
        Event::NotSaved { who, error } => eprintln!("A file from {who} was not saved: {error}"),
        Event::Opened { who, url } => println!("{who} opened {url}"),
        Event::DryRunInput { description, .. } => println!("  would do: {description}"),
        Event::Sending { who, name, size } => {
            println!("Sending \"{name}\" ({}) to {who}...", human_size(size))
        }
        Event::SendProgress { .. } => {}
        Event::Sent { who, name } => println!("{name} arrived on {who}."),
        Event::NotSent { who, name, reason } => eprintln!("{name} was not sent to {who}: {reason}"),
        // The terminal service does not search or start pairing itself.
        Event::Found(_) => {}
        Event::PairingStarted { who, code } => println!("Pairing with {who}, code {code}."),
        Event::PairedWith { who } => println!("Paired with {who}."),
        Event::PairingFailed { who, reason } => eprintln!("Not paired with {who}: {reason}"),
        Event::Problem(message) => eprintln!("{message}"),
    }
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
