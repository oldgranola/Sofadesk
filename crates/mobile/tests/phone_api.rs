//! The Android app's API against a test PC on this computer: search by IP,
//! pair, send input, and reconnect after the PC drops the connection.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use sofadesk_core::message::{DeviceKind, InputEvent, Message};
use sofadesk_core::net::transfer::{Offer, Outgoing, accept_and_receive};
use sofadesk_core::net::{Node, NodeConfig};
use sofadesk_mobile::{PhoneEvent, RemoteEvent, SendProgress, SendResult, SofaDesk};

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
                    let outgoing = Outgoing::default();
                    loop {
                        let message = session.recv().await;
                        if let Ok(Some(m)) = &message
                            && outgoing.route(m)
                        {
                            continue;
                        }
                        match message {
                            Ok(Some(Message::PairRequest)) => {
                                session.accept_pairing().await.unwrap()
                            }
                            Ok(Some(Message::Ping(n))) => {
                                session.send(&Message::Pong(n)).await.unwrap()
                            }
                            Ok(Some(Message::Input(event))) => {
                                if event == InputEvent::Text("send me a file".into()) {
                                    let (o, sender, conn) =
                                        (outgoing.clone(), session.sender(), session.connection());
                                    let file = downloads.join("for the phone.txt");
                                    std::fs::write(&file, b"hello phone").unwrap();
                                    tokio::spawn(async move {
                                        o.send_file(&sender, &conn, &file, |_, _| {}).await
                                    });
                                }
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
    assert_eq!(
        next(&input),
        InputEvent::Magnifier(sofadesk_core::message::MagnifierAction::Toggle)
    );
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

    // The PC sends a file; the phone hears about it and accepts it.
    remote.type_text("send me a file".into()).unwrap();
    assert_eq!(next(&input), InputEvent::Text("send me a file".into()));
    // (The earlier "bye" left a Disconnected event in the queue first.)
    let event = std::iter::from_fn(|| remote.next_event(10_000))
        .find(|e| *e != RemoteEvent::Disconnected)
        .expect("an offer");
    let RemoteEvent::FileOffered {
        transfer_id,
        name,
        size,
    } = event
    else {
        panic!("expected a file offer, got {event:?}");
    };
    assert_eq!((name.as_str(), size), ("for the phone.txt", 11));
    let phone_downloads = tempfile::tempdir().unwrap();
    let progress = Arc::new(Mutex::new((0u64, 0u64)));
    let saved = remote
        .accept_file(
            transfer_id,
            phone_downloads.path().to_string_lossy().into_owned(),
            Box::new(Recorder(progress.clone())),
        )
        .unwrap();
    assert_eq!(std::fs::read(saved).unwrap(), b"hello phone");
    assert_eq!(*progress.lock().unwrap(), (11, 11));

    remote.disconnect();
    assert!(phone.unpair(pc_id).unwrap());
    assert!(phone.paired().is_empty());
}

#[test]
fn a_pc_finds_the_phone_and_pairs_with_it() {
    let phone_dir = tempfile::tempdir().unwrap();
    let pc_dir = tempfile::tempdir().unwrap();
    let port = free_udp_port();
    let mut config = NodeConfig::listener(
        phone_dir.path().into(),
        "Test phone".into(),
        DeviceKind::Phone,
    );
    config.quic_port = 0;
    config.discovery_port = port;
    config.mdns = false;
    let phone = SofaDesk::start(config).unwrap();
    assert!(phone.is_findable());

    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut pc_config =
        NodeConfig::client(pc_dir.path().into(), "Test PC".into(), DeviceKind::Desktop);
    pc_config.mdns = false;
    let pc = rt.block_on(Node::start(pc_config)).unwrap();
    let found = rt
        .block_on(pc.find(&format!("127.0.0.1:{port}"), Duration::from_millis(700)))
        .unwrap();
    assert_eq!(found.kind, Some(DeviceKind::Phone));
    assert_eq!(found.id.to_string(), phone.id());

    // The PC asks; the phone shows the same code and accepts.
    let mut session = rt.block_on(pc.connect(&found)).unwrap();
    let code = session.pairing_code();
    let ask = rt.spawn(async move {
        let ok = session.request_pairing(Duration::from_secs(10)).await;
        (ok, session)
    });
    let Some(PhoneEvent::PairRequest {
        request_id,
        name,
        code: shown,
    }) = phone.next_event(10_000)
    else {
        panic!("expected a pairing question");
    };
    assert_eq!(name, "Test PC");
    assert_eq!(shown, code);
    phone.answer_pairing(request_id, true);
    let (ok, session) = rt.block_on(ask).unwrap();
    assert!(ok.unwrap());
    assert_eq!(
        phone.next_event(5_000),
        Some(PhoneEvent::Paired {
            name: "Test PC".into()
        })
    );
    assert!(phone.paired().iter().any(|d| d.name == "Test PC"));
    rt.block_on(session.close());

    // Asked again after forgetting, the PC gives up: the question closes.
    let pc_id = pc.id().to_string();
    phone.unpair(pc_id).unwrap();
    let mut session = rt.block_on(pc.connect(&found)).unwrap();
    rt.block_on(session.send(&Message::PairRequest)).unwrap();
    let Some(PhoneEvent::PairRequest { request_id, .. }) = phone.next_event(10_000) else {
        panic!("expected a pairing question");
    };
    rt.block_on(session.close());
    assert_eq!(
        phone.next_event(10_000),
        Some(PhoneEvent::PairCancelled { request_id })
    );
}
