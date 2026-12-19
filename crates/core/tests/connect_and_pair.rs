//! Two devices on this computer: find by IP, pair, ping, reconnect, and check
//! that an unpaired device cannot send input.

use std::time::Duration;

use sofadesk_core::message::{DeviceKind, InputEvent, Message};
use sofadesk_core::net::{NetError, Node, NodeConfig};

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn start_pc(dir: &std::path::Path, discovery_port: u16) -> Node {
    let mut config = NodeConfig::listener(dir.to_path_buf(), "Test PC".into(), DeviceKind::Desktop);
    config.quic_port = 0;
    config.discovery_port = discovery_port;
    config.mdns = false;
    Node::start(config).await.unwrap()
}

async fn start_phone(dir: &std::path::Path) -> Node {
    let mut config = NodeConfig::client(dir.to_path_buf(), "Test phone".into(), DeviceKind::Phone);
    config.mdns = false;
    Node::start(config).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn find_pair_ping_and_reconnect() {
    let pc_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let port = free_udp_port();
    let pc = start_pc(pc_dir.path(), port).await;
    let phone = start_phone(phone_dir.path()).await;
    let pc_id = pc.id();

    // The PC: accept connections; approve pairing; answer pings; report the
    // first input it receives.
    let (input_tx, mut input_rx) = tokio::sync::mpsc::channel(4);
    let pc_task = tokio::spawn(async move {
        while let Some(session) = pc.accept().await {
            let mut session = session.unwrap();
            let input_tx = input_tx.clone();
            tokio::spawn(async move {
                loop {
                    match session.recv().await {
                        Ok(Some(Message::PairRequest)) => session.accept_pairing().await.unwrap(),
                        Ok(Some(Message::Ping(n))) => {
                            session.send(&Message::Pong(n)).await.unwrap()
                        }
                        Ok(Some(Message::Input(event))) => {
                            input_tx.send(Ok(event)).await.unwrap();
                        }
                        Ok(Some(_)) => {}
                        Ok(None) => break,
                        Err(e) => {
                            input_tx.send(Err(e.to_string())).await.unwrap();
                            break;
                        }
                    }
                }
            });
        }
        pc
    });

    // Find the PC by typing its address.
    let target = format!("127.0.0.1:{port}");
    let found = phone
        .find(&target, Duration::from_millis(700))
        .await
        .unwrap();
    assert_eq!(found.id, pc_id);
    assert_eq!(found.name.as_deref(), Some("Test PC"));
    assert!(!found.paired);

    // Before pairing: ping works, input is refused.
    let mut session = phone.connect(&found).await.unwrap();
    assert_eq!(session.peer_name(), "Test PC");
    assert!(!session.is_paired());
    session.ping().await.unwrap();
    session
        .send(&Message::Input(InputEvent::Text("hi".into())))
        .await
        .unwrap();
    let refused = tokio::time::timeout(Duration::from_secs(5), input_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(refused.unwrap_err().contains("not paired"));
    session.close().await;

    // Pair. Both sides show the same code.
    let mut session = phone.connect(&found).await.unwrap();
    let code = session.pairing_code();
    assert_eq!(code, sofadesk_core::net::pairing_code(&phone.id(), &pc_id));
    assert!(
        session
            .request_pairing(Duration::from_secs(5))
            .await
            .unwrap()
    );
    assert!(session.is_paired());
    session.close().await;
    assert_eq!(phone.paired().len(), 1);

    // Reconnect: both sides remember each other, and input now gets through.
    let found = phone
        .find(&target, Duration::from_millis(700))
        .await
        .unwrap();
    assert!(found.paired);
    let mut session = phone.connect(&found).await.unwrap();
    assert!(session.is_paired());
    let rtt = session.ping().await.unwrap();
    assert!(rtt < Duration::from_secs(2));
    session
        .send(&Message::Input(InputEvent::Text("hello".into())))
        .await
        .unwrap();
    let got = tokio::time::timeout(Duration::from_secs(5), input_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.unwrap(), InputEvent::Text("hello".into()));
    session.close().await;

    // Unpair on the phone side.
    assert!(phone.unpair(&pc_id).unwrap());
    assert!(phone.paired().is_empty());

    phone.shutdown().await;
    pc_task.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_target_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let phone = start_phone(dir.path()).await;
    let err = phone
        .find("no-such-device", Duration::from_millis(300))
        .await
        .unwrap_err();
    assert!(matches!(err, NetError::NotFound(_)));
    phone.shutdown().await;
}

/// A second copy on the same port reports PortInUse (the desktop window shows
/// "SofaDesk is already running" for it).
#[tokio::test(flavor = "multi_thread")]
async fn second_copy_on_same_port_reports_port_in_use() {
    let first_dir = tempfile::tempdir().unwrap();
    let second_dir = tempfile::tempdir().unwrap();
    let quic_port = free_udp_port();
    let config = |dir: &std::path::Path| {
        let mut config =
            NodeConfig::listener(dir.to_path_buf(), "Test PC".into(), DeviceKind::Desktop);
        config.quic_port = quic_port;
        config.discovery_port = free_udp_port();
        config.mdns = false;
        config
    };
    let _first = Node::start(config(first_dir.path())).await.unwrap();
    match Node::start(config(second_dir.path())).await {
        Err(NetError::PortInUse { port, .. }) => assert_eq!(port, quic_port),
        Err(other) => panic!("expected PortInUse, got {other}"),
        Ok(_) => panic!("the second copy started on a port that was already taken"),
    }
}
