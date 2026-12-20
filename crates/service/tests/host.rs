//! The shared service against a phone on this computer: the pairing prompt,
//! input reports in dry-run mode, and a received file.

use std::time::Duration;

use sofadesk_core::message::{DeviceKind, InputEvent, Message};
use sofadesk_core::net::transfer::{Offer, SendOutcome, accept_and_receive};
use sofadesk_core::net::{Node, NodeConfig};
use sofadesk_service::{Event, Host, HostConfig, SaveRules};
use tokio::sync::mpsc::UnboundedReceiver;

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// The next event that `want` picks, skipping others.
async fn next<T>(events: &mut UnboundedReceiver<Event>, want: impl Fn(Event) -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(t) = want(events.recv().await.expect("events open")) {
                return t;
            }
        }
    })
    .await
    .expect("event in time")
}

#[tokio::test(flavor = "multi_thread")]
async fn pair_with_prompt_then_input_and_file() {
    let pc_dir = tempfile::tempdir().unwrap();
    let downloads = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let port = free_udp_port();

    let mut node =
        NodeConfig::listener(pc_dir.path().into(), "Test PC".into(), DeviceKind::Desktop);
    node.quic_port = 0;
    node.discovery_port = port;
    node.mdns = false;
    let (tx, mut events) = tokio::sync::mpsc::unbounded_channel();
    let host = Host::start(
        HostConfig {
            node,
            save: SaveRules {
                folder: downloads.path().into(),
                ..SaveRules::default()
            },
            dry_run: true,
        },
        tx,
    )
    .await
    .unwrap();

    let mut phone_config = NodeConfig::client(
        phone_dir.path().into(),
        "Test phone".into(),
        DeviceKind::Phone,
    );
    phone_config.mdns = false;
    let phone = Node::start(phone_config).await.unwrap();
    let pc = phone
        .find(&format!("127.0.0.1:{port}"), Duration::from_millis(700))
        .await
        .unwrap();
    let mut session = phone.connect(&pc).await.unwrap();
    let paired = next(&mut events, |e| match e {
        Event::Connected { paired, .. } => Some(paired),
        _ => None,
    })
    .await;
    assert!(!paired);

    // The phone asks; the prompt shows the same code; accept it.
    let code = session.pairing_code();
    let ask = tokio::spawn(async move {
        let ok = session
            .request_pairing(Duration::from_secs(10))
            .await
            .unwrap();
        (ok, session)
    });
    let prompt = next(&mut events, |e| match e {
        Event::PairRequest(p) => Some(p),
        _ => None,
    })
    .await;
    assert_eq!(prompt.code, code);
    assert!(prompt.who.starts_with("Test phone"));
    prompt.answer(true);
    let (ok, mut session) = ask.await.unwrap();
    assert!(ok);
    next(&mut events, |e| {
        matches!(e, Event::Paired { .. }).then_some(())
    })
    .await;
    assert_eq!(host.paired().len(), 1);

    // Input is reported (dry run).
    session
        .send(&Message::Input(InputEvent::Text("hi".into())))
        .await
        .unwrap();
    let description = next(&mut events, |e| match e {
        Event::DryRunInput { description, .. } => Some(description),
        _ => None,
    })
    .await;
    assert!(description.contains("hi"), "{description}");

    // A file is saved.
    let file = phone_dir.path().join("note.txt");
    std::fs::write(&file, b"hello from the phone").unwrap();
    assert_eq!(
        session.send_file(&file, |_, _| {}).await.unwrap(),
        SendOutcome::Delivered
    );
    // The window can show a bar while it arrives: the last report is "all of it".
    let (received, total) = next(&mut events, |e| match e {
        Event::ReceiveProgress {
            received, total, ..
        } if received == total => Some((received, total)),
        _ => None,
    })
    .await;
    assert_eq!((received, total), (20, 20));
    let path = next(&mut events, |e| match e {
        Event::Saved { path, .. } => Some(path),
        _ => None,
    })
    .await;
    assert_eq!(std::fs::read(&path).unwrap(), b"hello from the phone");
    assert_eq!(path.parent().unwrap(), downloads.path());

    // New save folders apply to the next file: documents by type, per device.
    let docs = tempfile::tempdir().unwrap();
    host.set_save_rules(SaveRules {
        folder: downloads.path().into(),
        sort_by_type: true,
        documents: docs.path().into(),
        per_device: true,
        ..SaveRules::default()
    });
    session.send_file(&file, |_, _| {}).await.unwrap();
    let path = next(&mut events, |e| match e {
        Event::Saved { path, .. } => Some(path),
        _ => None,
    })
    .await;
    assert_eq!(path.parent().unwrap(), docs.path().join("Test phone"));
    host.set_save_rules(SaveRules {
        folder: downloads.path().into(),
        ..SaveRules::default()
    });

    // The PC sends a file to the phone; the phone accepts it.
    let connected = host.connected();
    assert_eq!(connected.len(), 1);
    assert!(connected[0].paired);
    let pc_file = pc_dir.path().join("from pc.pdf");
    std::fs::write(&pc_file, vec![7u8; 400_000]).unwrap();
    assert!(host.send_files(connected[0].session_id, vec![pc_file]));
    let offer = match tokio::time::timeout(Duration::from_secs(10), session.recv())
        .await
        .unwrap()
        .unwrap()
    {
        Some(m) => Offer::from_message(&m).expect("a file offer"),
        None => panic!("closed"),
    };
    assert_eq!(offer.name, "from pc.pdf");
    let phone_downloads = tempfile::tempdir().unwrap();
    let saved = accept_and_receive(
        session.sender(),
        session.connection(),
        offer,
        phone_downloads.path().into(),
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(saved).unwrap(), vec![7u8; 400_000]);
    let name = next(&mut events, |e| match e {
        Event::Sent { name, .. } => Some(name),
        Event::NotSent { reason, .. } => panic!("not sent: {reason}"),
        _ => None,
    })
    .await;
    assert_eq!(name, "from pc.pdf");

    // Forget the phone.
    let phone_id = phone.id();
    assert!(host.unpair(&phone_id).unwrap());
    assert!(host.paired().is_empty());
    session.close().await;
    host.shutdown().await;
}

/// Starts a PC service on its own ports, without mDNS.
async fn start_host(
    dir: &std::path::Path,
    name: &str,
    port: u16,
) -> (Host, UnboundedReceiver<Event>) {
    let mut node = NodeConfig::listener(dir.into(), name.into(), DeviceKind::Desktop);
    node.quic_port = 0;
    node.discovery_port = port;
    node.mdns = false;
    let (tx, events) = tokio::sync::mpsc::unbounded_channel();
    let host = Host::start(
        HostConfig {
            node,
            save: SaveRules {
                folder: dir.join("downloads"),
                ..SaveRules::default()
            },
            dry_run: true,
        },
        tx,
    )
    .await
    .unwrap();
    (host, events)
}

#[tokio::test(flavor = "multi_thread")]
async fn one_pc_finds_and_pairs_with_another() {
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (a_port, b_port) = (free_udp_port(), free_udp_port());
    let (a, mut a_events) = start_host(a_dir.path(), "PC A", a_port).await;
    let (b, mut b_events) = start_host(b_dir.path(), "PC B", b_port).await;

    // A searches at B's address and finds it.
    a.search(vec![format!("127.0.0.1:{b_port}")]);
    let found = next(&mut a_events, |e| match e {
        Event::Found(list) => Some(list),
        _ => None,
    })
    .await;
    let peer = found
        .into_iter()
        .find(|p| p.id == b.id())
        .expect("B was found");
    assert_eq!(peer.name.as_deref(), Some("PC B"));
    assert_eq!(peer.kind, Some(DeviceKind::Desktop));
    assert!(!peer.paired);

    // A asks; both show the same code; B accepts.
    a.pair_with(peer.clone());
    let code = next(&mut a_events, |e| match e {
        Event::PairingStarted { code, .. } => Some(code),
        _ => None,
    })
    .await;
    let prompt = next(&mut b_events, |e| match e {
        Event::PairRequest(p) => Some(p),
        _ => None,
    })
    .await;
    assert_eq!(prompt.code, code);
    assert!(prompt.who.starts_with("PC A"));
    prompt.answer(true);
    next(&mut a_events, |e| match e {
        Event::PairedWith { .. } => Some(()),
        Event::PairingFailed { reason, .. } => panic!("pairing failed: {reason}"),
        _ => None,
    })
    .await;
    assert!(a.paired().iter().any(|d| d.device_id() == Some(b.id())));
    assert!(b.paired().iter().any(|d| d.device_id() == Some(a.id())));

    // A connects to B and controls it: input and a link arrive on B.
    a.connect_to(peer.clone());
    next(&mut a_events, |e| match e {
        Event::Connected { paired: true, .. } => Some(()),
        _ => None,
    })
    .await;
    let link = a
        .connected()
        .into_iter()
        .find(|c| c.device_id == b.id())
        .expect("B is connected");
    assert_eq!(link.kind, Some(DeviceKind::Desktop));
    a.send_input(link.session_id, InputEvent::Text("hello B".into()));
    a.open_url_on(link.session_id, "https://example.com/".into());
    // (Typing goes through B's input thread, so the two may arrive in either order.)
    let mut seen = Vec::new();
    for _ in 0..2 {
        seen.push(
            next(&mut b_events, |e| match e {
                Event::DryRunInput { description, .. } => Some(description),
                _ => None,
            })
            .await,
        );
    }
    assert!(seen.iter().any(|d| d.contains("hello B")), "{seen:?}");
    assert!(
        seen.iter().any(|d| d == "open https://example.com/"),
        "{seen:?}"
    );

    // Searching (what the Devices tab does) keeps the connection on both sides.
    a.search(vec![format!("127.0.0.1:{b_port}")]);
    b.search(vec![format!("127.0.0.1:{a_port}")]);
    for events in [&mut a_events, &mut b_events] {
        next(events, |e| match e {
            Event::Found(_) => Some(()),
            Event::Disconnected { who, .. } => panic!("{who} disconnected during a search"),
            _ => None,
        })
        .await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        a.connected()
            .iter()
            .any(|c| c.device_id == b.id() && c.paired)
    );
    assert!(
        b.connected()
            .iter()
            .any(|c| c.device_id == a.id() && c.paired)
    );
    while let Ok(e) = a_events.try_recv() {
        assert!(
            !matches!(e, Event::Disconnected { .. }),
            "A saw a disconnect"
        );
    }
    while let Ok(e) = b_events.try_recv() {
        assert!(
            !matches!(e, Event::Disconnected { .. }),
            "B saw a disconnect"
        );
    }

    // Both forget; A asks again but cancels: B's question is withdrawn.
    b.unpair(&a.id()).unwrap();
    a.unpair(&b.id()).unwrap();
    a.pair_with(peer);
    // Keep the question open (dropping it would decline).
    let _question = next(&mut b_events, |e| match e {
        Event::PairRequest(p) => Some(p),
        _ => None,
    })
    .await;
    a.cancel_pairing();
    next(&mut b_events, |e| match e {
        Event::PairCancelled { .. } => Some(()),
        _ => None,
    })
    .await;

    a.shutdown().await;
    b.shutdown().await;
}
