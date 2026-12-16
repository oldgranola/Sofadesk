//! Sending files between two paired devices on this computer.

use std::path::PathBuf;
use std::time::Duration;

use sofadesk_core::message::{DeviceKind, Message};
use sofadesk_core::net::transfer::{Offer, SendOutcome, accept_and_receive};
use sofadesk_core::net::{Node, NodeConfig, Session};
use tokio::sync::mpsc;

type Received = Result<PathBuf, String>;

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Starts a "PC" that accepts pairing and saves offered files into `downloads`.
async fn start_pc(
    dir: PathBuf,
    downloads: PathBuf,
) -> (u16, mpsc::Receiver<Received>, tokio::task::JoinHandle<()>) {
    let port = free_udp_port();
    let mut config = NodeConfig::listener(dir, "Test PC".into(), DeviceKind::Desktop);
    config.quic_port = 0;
    config.discovery_port = port;
    config.mdns = false;
    let pc = Node::start(config).await.unwrap();
    let (tx, rx) = mpsc::channel(8);
    let task = tokio::spawn(async move {
        while let Some(session) = pc.accept().await {
            tokio::spawn(serve(session.unwrap(), downloads.clone(), tx.clone()));
        }
    });
    (port, rx, task)
}

async fn serve(mut session: Session, downloads: PathBuf, tx: mpsc::Sender<Received>) {
    while let Ok(Some(message)) = session.recv().await {
        match message {
            Message::PairRequest => session.accept_pairing().await.unwrap(),
            Message::Ping(n) => session.send(&Message::Pong(n)).await.unwrap(),
            other => {
                if let Some(offer) = Offer::from_message(&other) {
                    let (sender, conn, dir, tx) = (
                        session.sender(),
                        session.connection(),
                        downloads.clone(),
                        tx.clone(),
                    );
                    tokio::spawn(async move {
                        let result = accept_and_receive(sender, conn, offer, dir)
                            .await
                            .map_err(|e| e.to_string());
                        tx.send(result).await.unwrap();
                    });
                }
            }
        }
    }
}

async fn paired_phone(dir: &std::path::Path, port: u16) -> (Node, Session) {
    let mut config = NodeConfig::client(dir.to_path_buf(), "Test phone".into(), DeviceKind::Phone);
    config.mdns = false;
    let phone = Node::start(config).await.unwrap();
    let peer = phone
        .find(&format!("127.0.0.1:{port}"), Duration::from_millis(500))
        .await
        .unwrap();
    let mut session = phone.connect(&peer).await.unwrap();
    assert!(
        session
            .request_pairing(Duration::from_secs(5))
            .await
            .unwrap()
    );
    (phone, session)
}

#[tokio::test(flavor = "multi_thread")]
async fn files_arrive_intact_and_are_never_overwritten() {
    let (pc_dir, phone_dir, downloads, src) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let (port, mut received, pc_task) =
        start_pc(pc_dir.path().into(), downloads.path().into()).await;
    let (phone, mut session) = paired_phone(phone_dir.path(), port).await;

    // A 3 MB file with varied content, and an empty file.
    let big: Vec<u8> = (0..3_000_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let big_path = src.path().join("holiday photo.jpg");
    std::fs::write(&big_path, &big).unwrap();
    let empty_path = src.path().join("empty.txt");
    std::fs::write(&empty_path, b"").unwrap();

    let mut last = (0, 0);
    let outcome = session
        .send_file(&big_path, |sent, total| last = (sent, total))
        .await
        .unwrap();
    assert_eq!(outcome, SendOutcome::Delivered);
    assert_eq!(last, (3_000_000, 3_000_000));
    let saved = received.recv().await.unwrap().unwrap();
    assert_eq!(saved, downloads.path().join("holiday photo.jpg"));
    assert_eq!(std::fs::read(&saved).unwrap(), big);

    // The same name again gets a new name instead of replacing the first.
    assert_eq!(
        session.send_file(&big_path, |_, _| {}).await.unwrap(),
        SendOutcome::Delivered
    );
    let saved = received.recv().await.unwrap().unwrap();
    assert_eq!(saved, downloads.path().join("holiday photo (1).jpg"));

    assert_eq!(
        session.send_file(&empty_path, |_, _| {}).await.unwrap(),
        SendOutcome::Delivered
    );
    assert_eq!(
        std::fs::read(received.recv().await.unwrap().unwrap()).unwrap(),
        b""
    );

    // Input still works on the same connection afterwards.
    let rtt = session.ping().await.unwrap();
    assert!(rtt < Duration::from_secs(2));

    // A folder is refused before anything is sent.
    assert!(session.send_file(src.path(), |_, _| {}).await.is_err());

    session.close().await;
    phone.shutdown().await;
    pc_task.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_file_is_discarded_and_reported() {
    let (pc_dir, phone_dir, downloads) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let (port, mut received, pc_task) =
        start_pc(pc_dir.path().into(), downloads.path().into()).await;
    let (phone, mut session) = paired_phone(phone_dir.path(), port).await;

    // Offer a checksum that does not match the bytes sent.
    let data = b"these bytes do not match the checksum";
    let transfer_id = 42u64;
    session
        .send(&Message::FileOffer {
            transfer_id,
            name: "report.pdf".into(),
            size: data.len() as u64,
            blake3: blake3::hash(b"something else").to_hex().to_string(),
        })
        .await
        .unwrap();
    assert_eq!(
        session.recv().await.unwrap(),
        Some(Message::FileAccept { transfer_id })
    );
    let mut stream = session.connection().open_uni().await.unwrap();
    stream.write_all(&transfer_id.to_be_bytes()).await.unwrap();
    stream.write_all(data).await.unwrap();
    stream.finish().unwrap();
    assert_eq!(
        session.recv().await.unwrap(),
        Some(Message::FileDone {
            transfer_id,
            ok: false
        })
    );

    assert!(
        received
            .recv()
            .await
            .unwrap()
            .unwrap_err()
            .contains("checksum")
    );
    let leftovers: Vec<_> = std::fs::read_dir(downloads.path()).unwrap().collect();
    assert!(leftovers.is_empty(), "nothing should be left behind");

    session.close().await;
    phone.shutdown().await;
    pc_task.abort();
}
