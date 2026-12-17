//! The Android app's API against a test PC on this computer: search by IP,
//! pair, send input, and reconnect after the PC drops the connection.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use sofadesk_core::message::{DeviceKind, InputEvent, Message};
use sofadesk_core::net::transfer::{Offer, accept_and_receive};
use sofadesk_core::net::{Node, NodeConfig};
use sofadesk_mobile::{SendProgress, SendResult, SofaDesk};

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Starts a PC on its own runtime that accepts pairing and reports input.
/// It closes a connection after receiving the text "bye".
/// Received files are saved in `downloads`.
fn start_pc(
    dir: std::path::PathBuf,
    downloads: std::path::PathBuf,
    port: u16,
) -> (String, mpsc::Receiver<InputEvent>) {
    let (id_tx, id_rx) = mpsc::channel();
    let (input_tx, input_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let mut config = NodeConfig::listener(dir, "Test PC".into(), DeviceKind::Desktop);
            config.quic_port = 0;
            config.discovery_port = port;
            config.mdns = false;
            let pc = Node::start(config).await.unwrap();
            id_tx.send(pc.id().to_string()).unwrap();
            while let Some(session) = pc.accept().await {
                let mut session = session.unwrap();
                let input_tx = input_tx.clone();
                let downloads = downloads.clone();
                tokio::spawn(async move {
                    loop {
                        match session.recv().await {
                            Ok(Some(Message::PairRequest)) => {
                                session.accept_pairing().await.unwrap()
                            }
                            Ok(Some(Message::Ping(n))) => {
                                session.send(&Message::Pong(n)).await.unwrap()
                            }
                            Ok(Some(Message::Input(event))) => {
                                let bye = event == InputEvent::Text("bye".into());
                                let _ = input_tx.send(event);
                                if bye {
                                    session.close().await;
                                    break;
                                }
                            }
                            Ok(Some(message)) => {
                                if let Some(offer) = Offer::from_message(&message) {
                                    let (sender, conn) = (session.sender(), session.connection());
                                    let dir = downloads.clone();
                                    tokio::spawn(accept_and_receive(sender, conn, offer, dir));
                                }
                            }
                            Ok(None) | Err(_) => break,
                        }
                    }
                });
            }
        });
    });
    (id_rx.recv().unwrap(), input_rx)
}

struct Recorder(Arc<Mutex<(u64, u64)>>);

impl SendProgress for Recorder {
    fn progress(&self, sent: u64, total: u64) {
        *self.0.lock().unwrap() = (sent, total);
    }
}

fn next(rx: &mpsc::Receiver<InputEvent>) -> InputEvent {
    rx.recv_timeout(Duration::from_secs(10)).unwrap()
}

#[test]
fn search_pair_send_and_reconnect() {
    let pc_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let downloads = tempfile::tempdir().unwrap();
    let port = free_udp_port();
    let (pc_id, input) = start_pc(
        pc_dir.path().to_path_buf(),
        downloads.path().to_path_buf(),
        port,
    );

    let phone = SofaDesk::new(
        phone_dir.path().to_string_lossy().into_owned(),
        "Test phone".into(),
    )
    .unwrap();

    // Find the PC by typing its address.
    let found = phone.search(1, vec![format!("127.0.0.1:{port}")]);
    let pc = found.iter().find(|d| d.id == pc_id).expect("PC found");
    assert_eq!(pc.name, "Test PC");
    assert!(!pc.paired && pc.seen);

    // Pair.
    let remote = phone.connect(pc_id.clone()).unwrap();
    assert!(!remote.is_paired());
    assert_eq!(remote.pairing_code().len(), 7);
    assert!(remote.request_pairing(10).unwrap());
    assert!(remote.is_paired());
    assert_eq!(phone.paired().len(), 1);
    remote.ping().unwrap();

    // Input arrives.
    remote.move_pointer(5.0, -3.0).unwrap();
    assert_eq!(next(&input), InputEvent::MouseMove { dx: 5.0, dy: -3.0 });
    remote.press_button("lens".into()).unwrap();
    match next(&input) {
        InputEvent::Shortcut(s) => assert_eq!(s.to_string(), "alt+super+8"),
        other => panic!("expected a shortcut, got {other:?}"),
    }
    remote.click("left".into(), false).unwrap();
    assert!(matches!(next(&input), InputEvent::MouseButton { .. }));
    assert!(remote.click("sideways".into(), false).is_err());

    // The PC drops the connection; the next input reconnects by itself.
    remote.type_text("bye".into()).unwrap();
    assert_eq!(next(&input), InputEvent::Text("bye".into()));
    std::thread::sleep(Duration::from_millis(500));
    remote.scroll(0.0, 2.0).unwrap();
    assert_eq!(next(&input), InputEvent::Scroll { dx: 0.0, dy: 2.0 });

    // Send a file, as when sharing from another app.
    let shared = phone_dir.path().join("Shared photo.jpg");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&shared, &data).unwrap();
    let progress = Arc::new(Mutex::new((0u64, 0u64)));
    let result = remote
        .send_file(
            shared.to_string_lossy().into_owned(),
            Box::new(Recorder(progress.clone())),
        )
        .unwrap();
    assert_eq!(result, SendResult::Delivered);
    assert_eq!(*progress.lock().unwrap(), (300_000, 300_000));
    let received = downloads.path().join("Shared photo.jpg");
    assert_eq!(std::fs::read(received).unwrap(), data);

    remote.disconnect();
    assert!(phone.unpair(pc_id).unwrap());
    assert!(phone.paired().is_empty());
}
