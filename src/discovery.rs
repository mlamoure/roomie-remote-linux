//! Passive discovery of Roomie controllers on the local IPv4 network.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use socket2::{Domain, Protocol, Socket, Type};

use crate::Client;

const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const BEACON_PORT: u16 = 47148;
const LISTEN_WINDOW: Duration = Duration::from_secs(5);
const MAX_CANDIDATES: usize = 8;

/// A controller that answered the rooms API, with its room names in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub host: String,
    pub rooms: Vec<String>,
}

/// Listen for Roomie beacons, then confirm their senders via the rooms API.
pub fn discover() -> Result<Vec<(String, usize)>> {
    let mut found = Vec::new();
    stream(|controller| found.push(controller))?;
    found.sort_by_key(|controller| controller.host.parse::<Ipv4Addr>().ok());
    Ok(found
        .into_iter()
        .map(|controller| (controller.host, controller.rooms.len()))
        .collect())
}

/// Listen for Roomie beacons for the discovery window and report each sender
/// as soon as it answers the rooms API, while still listening. Returns when
/// the window has closed and every candidate has answered or timed out.
pub fn stream(found: impl FnMut(Found)) -> Result<()> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
        .context("Could not open the discovery socket")?;
    socket
        .set_reuse_address(true)
        .context("Could not share the discovery port")?;
    // Binding to the group filters out unicast traffic to the same UDP port.
    socket
        .bind(&SocketAddrV4::new(GROUP, BEACON_PORT).into())
        .context("Could not bind to the Roomie multicast group")?;
    socket
        .join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)
        .context("Could not join the Roomie multicast group")?;
    let socket: UdpSocket = socket.into();

    verify_as_heard(
        |heard| listen(&socket, LISTEN_WINDOW, heard),
        |ip| room_names(&ip.to_string()),
        found,
    )
}

/// Check whether a configured controller answers the Roomie rooms API.
pub fn verify(host: &str) -> Result<usize> {
    Ok(room_names(host)?.len())
}

fn room_names(host: &str) -> Result<Vec<String>> {
    Ok(Client::new(host)?
        .rooms()?
        .into_iter()
        .map(|room| room.name)
        .collect())
}

/// Report each new beacon source once, up to `MAX_CANDIDATES`.
fn listen(socket: &UdpSocket, time_limit: Duration, heard: &mut dyn FnMut(Ipv4Addr)) -> Result<()> {
    let deadline = Instant::now() + time_limit;
    let mut candidates = BTreeSet::new();
    let mut datagram = [0; 1];

    while candidates.len() < MAX_CANDIDATES {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        socket
            .set_read_timeout(Some(remaining))
            .context("Could not set the discovery socket timeout")?;
        match socket.recv_from(&mut datagram) {
            Ok((size, source)) => {
                if let Some(ip) = candidate(size, source)
                    && candidates.insert(ip)
                {
                    heard(ip);
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                break;
            }
            Err(error) => return Err(error).context("Could not receive Roomie beacons"),
        }
    }
    Ok(())
}

fn candidate(size: usize, source: SocketAddr) -> Option<Ipv4Addr> {
    let SocketAddr::V4(source) = source else {
        return None;
    };
    let ip = *source.ip();
    if source.port() != BEACON_PORT || !(ip.is_private() || ip.is_link_local()) {
        return None;
    }
    if size == 0
        || ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || ip.is_broadcast()
    {
        return None;
    }
    Some(ip)
}

fn verify_as_heard(
    listen: impl FnOnce(&mut dyn FnMut(Ipv4Addr)) -> Result<()> + Send,
    room_names: impl Fn(Ipv4Addr) -> Result<Vec<String>> + Sync,
    mut found: impl FnMut(Found),
) -> Result<()> {
    // Each candidate has its own controller timeout. Verifying them while
    // still listening bounds the wait even when none of the senders answers.
    thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        let room_names = &room_names;
        let listener = scope.spawn(move || {
            listen(&mut |ip| {
                let tx = tx.clone();
                scope.spawn(move || {
                    if let Ok(rooms) = room_names(ip) {
                        tx.send(Found {
                            host: ip.to_string(),
                            rooms,
                        })
                        .ok();
                    }
                });
            })
        });
        // Ends once the listener and every verifier have dropped their sender.
        for controller in rx {
            found(controller);
        }
        listener
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Discovery stopped unexpectedly")))
    })
}

#[cfg(test)]
#[path = "../tests/unit/discovery.rs"]
mod tests;
