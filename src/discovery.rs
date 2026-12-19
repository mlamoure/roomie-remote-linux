//! Passive discovery of Roomie controllers on the local IPv4 network.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use socket2::{Domain, Protocol, Socket, Type};

use crate::Client;

const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const BEACON_PORT: u16 = 47148;
const LISTEN_WINDOW: Duration = Duration::from_secs(5);
const MAX_CANDIDATES: usize = 8;

/// Listen for Roomie beacons, then confirm their senders via the rooms API.
pub fn discover() -> Result<Vec<(String, usize)>> {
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

    let candidates = listen(&socket.into(), LISTEN_WINDOW)?;
    Ok(verify_candidates(candidates, |ip| verify(&ip.to_string())))
}

/// Check whether a configured controller answers the Roomie rooms API.
pub fn verify(host: &str) -> Result<usize> {
    Ok(Client::new(host)?.rooms()?.len())
}

fn listen(socket: &UdpSocket, time_limit: Duration) -> Result<BTreeSet<Ipv4Addr>> {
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
                if let Some(ip) = candidate(size, source) {
                    candidates.insert(ip);
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                break;
            }
            Err(error) => return Err(error).context("Could not receive Roomie beacons"),
        }
    }
    Ok(candidates)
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

fn verify_candidates(
    candidates: BTreeSet<Ipv4Addr>,
    room_count: impl Fn(Ipv4Addr) -> Result<usize> + Sync,
) -> Vec<(String, usize)> {
    // Each candidate has its own controller timeout. Running them together
    // bounds the wait even when none of the senders answers.
    thread::scope(|scope| {
        let room_count = &room_count;
        let probes: Vec<_> = candidates
            .into_iter()
            .map(|ip| scope.spawn(move || room_count(ip).ok().map(|count| (ip.to_string(), count))))
            .collect();
        probes
            .into_iter()
            .filter_map(|probe| probe.join().ok().flatten())
            .collect()
    })
}

#[cfg(test)]
#[path = "../tests/unit/discovery.rs"]
mod tests;
