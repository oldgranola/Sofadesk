//! A tiny "who is there?" service over UDP.
//!
//! Connecting needs the other device's ID as well as its address. mDNS finds
//! both on most networks, but some networks block it. This service covers
//! those cases: a device asks by UDP broadcast ("everyone on this Wi-Fi") or
//! by sending straight to one IP address, and each listening SofaDesk device
//! answers with its ID, name and connection port.
//!
//! The answer is public information (like a Bluetooth device name). It grants
//! nothing: connections are still encrypted to the ID, and only paired devices
//! are trusted.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;

use crate::identity::DeviceId;
use crate::message::DeviceKind;

/// What an asking device sends.
pub const QUERY: &[u8] = b"SOFADESK?1";

/// What a listening device answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Announce {
    pub id: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    /// The UDP port its encrypted connections listen on.
    pub quic_port: u16,
}

/// A device that answered, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub announce: Announce,
    /// The answering device's connection address (its IP and `quic_port`).
    pub addr: SocketAddr,
}

/// Starts answering queries on `port` (all interfaces). Stops when the
/// returned task is aborted or dropped by its owner.
pub async fn serve(port: u16, announce: Announce) -> std::io::Result<JoinHandle<()>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).await?;
    let reply = encode(&announce);
    Ok(tokio::spawn(async move {
        let mut buf = [0u8; 64];
        loop {
            match socket.recv_from(&mut buf).await {
                Ok((n, from)) if &buf[..n] == QUERY => {
                    let _ = socket.send_to(&reply, from).await;
                }
                Ok(_) => {}
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }))
}

/// Asks `targets` (broadcast or single addresses, each with the discovery
/// port) and collects answers for `wait`. A device that answers from
/// several addresses appears once per address.
pub async fn query(targets: &[SocketAddr], wait: Duration) -> std::io::Result<Vec<Answer>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.set_broadcast(true)?;
    for target in targets {
        // A failed send (for example no route to a broadcast address) just
        // means no answers from there.
        let _ = socket.send_to(QUERY, target).await;
    }
    let mut found: HashMap<(DeviceId, IpAddr), Answer> = HashMap::new();
    let deadline = tokio::time::Instant::now() + wait;
    let mut buf = [0u8; 1024];
    loop {
        let recv = tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await;
        let Ok(Ok((n, from))) = recv else { break };
        if let Some(announce) = decode(&buf[..n]) {
            let addr = SocketAddr::new(from.ip(), announce.quic_port);
            found
                .entry((announce.id, from.ip()))
                .or_insert(Answer { announce, addr });
        }
    }
    Ok(found.into_values().collect())
}

/// The broadcast target for `port`: every device on the local network.
pub fn broadcast_target(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), port)
}

fn encode(announce: &Announce) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(announce, &mut out).expect("announce always encodes");
    out
}

fn decode(bytes: &[u8]) -> Option<Announce> {
    ciborium::from_reader(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn answers_a_direct_query() {
        // Pick a free port by binding and releasing it.
        let port = std::net::UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let announce = Announce {
            id: DeviceId([3; 32]),
            name: "Mint desktop".into(),
            kind: DeviceKind::Desktop,
            quic_port: 47020,
        };
        let task = serve(port, announce.clone()).await.unwrap();
        let target: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let answers = query(&[target], Duration::from_millis(500)).await.unwrap();
        task.abort();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].announce, announce);
        assert_eq!(answers[0].addr, "127.0.0.1:47020".parse().unwrap());
    }

    #[test]
    fn garbage_is_ignored() {
        assert_eq!(decode(b"hello"), None);
    }
}
