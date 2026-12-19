use std::collections::BTreeSet;
use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

use super::{candidate, listen, verify_candidates};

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

#[test]
fn returns_only_verified_senders_in_address_order() {
    let first = Ipv4Addr::new(192, 168, 10, 10);
    let second = Ipv4Addr::new(192, 168, 10, 12);
    let unrelated = Ipv4Addr::new(192, 168, 10, 11);
    let candidates = BTreeSet::from([second, unrelated, first, first]);
    let results = verify_candidates(candidates, |address| match address {
        ip if ip == first => Ok(2),
        ip if ip == second => Ok(0),
        _ => anyhow::bail!("Unrelated service"),
    });
    assert_eq!(results, [(first.to_string(), 2), (second.to_string(), 0)]);
}

#[test]
fn loopback_listener_times_out_without_usable_beacons() {
    let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    sender
        .send_to(b"beacon", listener.local_addr().unwrap())
        .unwrap();
    assert!(
        listen(&listener, Duration::from_millis(20))
            .unwrap()
            .is_empty()
    );
}
