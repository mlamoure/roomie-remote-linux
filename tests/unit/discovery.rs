use std::net::{Ipv4Addr, UdpSocket};
use std::sync::mpsc;
use std::time::Duration;

use super::{Found, candidate, listen, verify_as_heard};

#[test]
fn ignores_empty_packets_and_unsuitable_beacon_sources() {
    for address in [
        "0.0.0.0:47148",
        "192.168.10.10:9999",
        "203.0.113.1:47148",
        "127.0.0.1:47148",
        "239.255.255.250:47148",
        "255.255.255.255:47148",
        "[::1]:47148",
    ] {
        assert_eq!(candidate(1, address.parse().unwrap()), None);
    }

    let roomie = "192.168.10.10:47148".parse().unwrap();
    assert_eq!(candidate(0, roomie), None);
    assert_eq!(candidate(1, roomie), Some(Ipv4Addr::new(192, 168, 10, 10)));
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn reports_only_verified_senders_with_their_room_names() {
    let first = Ipv4Addr::new(192, 168, 10, 10);
    let second = Ipv4Addr::new(192, 168, 10, 12);
    let unrelated = Ipv4Addr::new(192, 168, 10, 11);
    let mut found = Vec::new();
    verify_as_heard(
        |heard| {
            for ip in [second, unrelated, first] {
                heard(ip);
            }
            Ok(())
        },
        |address| match address {
            ip if ip == first => Ok(names(&["Room A", "Room B"])),
            ip if ip == second => Ok(Vec::new()),
            _ => anyhow::bail!("Unrelated service"),
        },
        |controller| found.push(controller),
    )
    .unwrap();
    found.sort_by_key(|controller| controller.host.clone());
    assert_eq!(
        found,
        [
            Found {
                host: first.to_string(),
                rooms: names(&["Room A", "Room B"])
            },
            Found {
                host: second.to_string(),
                rooms: Vec::new()
            },
        ]
    );
}

#[test]
fn reports_a_controller_while_still_listening() {
    let (reported, wait) = mpsc::channel();
    let mut found = Vec::new();
    verify_as_heard(
        move |heard| {
            heard(Ipv4Addr::new(192, 168, 10, 10));
            // The listener only finishes once the first controller was reported.
            wait.recv_timeout(Duration::from_secs(5))
                .map_err(|_| anyhow::anyhow!("not reported while listening"))
        },
        |_| Ok(names(&["Room A"])),
        |controller| {
            found.push(controller);
            reported.send(()).ok();
        },
    )
    .unwrap();
    assert_eq!(found.len(), 1);
}

#[test]
fn listener_errors_are_returned() {
    let result = verify_as_heard(
        |_| anyhow::bail!("socket failed"),
        |_| Ok(Vec::new()),
        |_| {},
    );
    assert!(result.is_err());
}

#[test]
fn loopback_listener_times_out_without_usable_beacons() {
    let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    sender
        .send_to(b"beacon", listener.local_addr().unwrap())
        .unwrap();
    let mut heard = Vec::new();
    listen(&listener, Duration::from_millis(20), &mut |ip| {
        heard.push(ip)
    })
    .unwrap();
    assert!(heard.is_empty());
}
