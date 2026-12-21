use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;

type Log = Arc<Mutex<Vec<String>>>;

/// A local mock controller that logs each request as "METHOD path [button]".
fn mock(listener: TcpListener, press_delay: Duration) -> Log {
    let log = Log::default();
    let requests = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                let header = header.trim();
                if header.is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':')
                    && name.eq_ignore_ascii_case("Content-Length")
                {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next().unwrap(), parts.next().unwrap());
            let path = path.split('?').next().unwrap();
            let data = match path {
                "/api/v1/rooms" => json!([{
                    "roomuuid": "room-1", "roomname": "Room One", "currentactivityuuid": "watch",
                    "activities": [{ "activityuuid": "watch", "name": "Watch" }]
                }]),
                "/api/v1/remote/capabilities" => json!({ "buttons": { "VolumeUp": {} } }),
                "/api/v1/remote/press" => {
                    std::thread::sleep(press_delay);
                    json!({ "dispatched": true })
                }
                _ => json!({}),
            };
            let button = body["button"].as_str().unwrap_or_default();
            requests
                .lock()
                .unwrap()
                .push(format!("{method} {path} {button}").trim().to_owned());
            let response = json!({ "st": "success", "co": 200, "da": data }).to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .ok();
        }
    });
    log
}

fn start(host: String) -> (Commands, Receiver<Update>) {
    let (commands, rx) = async_channel::bounded(QUEUE);
    let (tx, updates) = async_channel::unbounded();
    std::thread::spawn(move || worker(rx, tx, Some(host)));
    (Commands(commands), updates)
}

/// Wait for an update that `want` accepts, returning the updates before it.
fn wait_for(updates: &Receiver<Update>, want: impl Fn(&Update) -> bool) -> Vec<Update> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut before = Vec::new();
    while Instant::now() < deadline {
        match updates.try_recv() {
            Ok(update) if want(&update) => return before,
            Ok(update) => before.push(update),
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    panic!("timed out waiting for an update");
}

fn count(log: &Log, request: &str) -> usize {
    log.lock().unwrap().iter().filter(|r| *r == request).count()
}

#[test]
fn repeats_are_dropped_instead_of_queued_behind_a_slow_press() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::from_millis(300));
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));

    let press = |command: fn(String, String) -> Command| {
        assert!(commands.try_send(command("room-1".into(), "VolumeUp".into())));
    };
    press(Command::Press);
    std::thread::sleep(Duration::from_millis(80));
    for _ in 0..3 {
        press(Command::Repeat);
    }
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(count(&log, "POST /api/v1/remote/press VolumeUp"), 1);

    // An idle worker sends a repeat straight away.
    press(Command::Repeat);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(count(&log, "POST /api/v1/remote/press VolumeUp"), 2);
}

#[test]
fn presses_are_never_dropped() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::from_millis(100));
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));
    for _ in 0..3 {
        assert!(commands.try_send(Command::Press("room-1".into(), "VolumeUp".into())));
    }
    for _ in 0..3 {
        wait_for(
            &updates,
            |u| matches!(u, Update::Sent { room, button } if room == "room-1" && button == "VolumeUp"),
        );
    }
    assert_eq!(count(&log, "POST /api/v1/remote/press VolumeUp"), 3);
}

#[test]
fn failed_commands_name_what_failed_with_a_plain_reason() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    mock(listener, Duration::ZERO);
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));
    // The mock answers runactivity with an empty map but a press of an empty
    // room id is refused locally, before any request.
    assert!(commands.try_send(Command::Press(" ".into(), "Play".into())));
    wait_for(
        &updates,
        |u| matches!(u, Update::Failed { what, reason, not_sent: true } if what == "Play" && !reason.is_empty()),
    );
}

#[test]
fn an_unreachable_saved_controller_stays_active_and_recovers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let (_commands, updates) = start(address.to_string());

    let host = address.to_string();
    let before = wait_for(
        &updates,
        |u| matches!(u, Update::Controller(h) if *h == host),
    );
    assert!(before.is_empty(), "setup must not open first");
    let before = wait_for(
        &updates,
        |u| matches!(u, Update::Offline { retry_in, .. } if *retry_in == OFFLINE_RETRY),
    );
    assert!(before.is_empty());

    // The controller comes up later: the worker reconnects by itself.
    let log = mock(TcpListener::bind(address).unwrap(), Duration::ZERO);
    let before = wait_for(&updates, |u| matches!(u, Update::Rooms(_)));
    assert!(!before.iter().any(|u| matches!(u, Update::Setup)));
    assert!(count(&log, "GET /api/v1/rooms") >= 1);
}

#[test]
fn rooms_are_polled_every_second_after_a_start() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::ZERO);
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));
    let polls = count(&log, "GET /api/v1/rooms");

    assert!(commands.try_send(Command::Start("watch".into())));
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(count(&log, "POST /api/v1/runactivity"), 1);
    // One poll right after the start, then one each second.
    assert!(count(&log, "GET /api/v1/rooms") - polls >= 3);
}

fn presses(log: &Log) -> Vec<String> {
    log.lock()
        .unwrap()
        .iter()
        .filter_map(|r| r.strip_prefix("POST /api/v1/remote/press "))
        .map(str::to_owned)
        .collect()
}

fn press(commands: &Commands, button: &str) {
    assert!(commands.try_send(Command::Press("room-1".into(), button.into())));
}

#[test]
fn presses_held_up_too_long_are_dropped_and_reported_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::from_millis(2600));
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));

    press(&commands, "B1");
    std::thread::sleep(Duration::from_millis(100));
    for button in ["B2", "B3", "B4"] {
        press(&commands, button);
    }
    let before = wait_for(
        &updates,
        |u| matches!(u, Update::Dropped { count: 3, reason } if *reason == STALE),
    );
    assert!(!before.iter().any(|u| matches!(u, Update::Dropped { .. })));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(presses(&log), ["B1"]);
}

#[test]
fn at_most_four_presses_wait_behind_a_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::from_millis(400));
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));

    press(&commands, "A");
    std::thread::sleep(Duration::from_millis(50));
    for button in ["B", "C", "D", "E"] {
        press(&commands, button);
    }
    // The channel itself holds no more than four.
    assert!(!commands.try_send(Command::Press("room-1".into(), "X".into())));
    // A is done, B in flight, C D E waiting: one more fits.
    std::thread::sleep(Duration::from_millis(450));
    for button in ["F", "G", "H", "I"] {
        press(&commands, button);
    }
    wait_for(
        &updates,
        |u| matches!(u, Update::Dropped { count: 3, reason } if *reason == STALE),
    );
    wait_for(
        &updates,
        |u| matches!(u, Update::Sent { button, .. } if button == "F"),
    );
    assert_eq!(presses(&log), ["A", "B", "C", "D", "E", "F"]);
}

#[test]
fn commands_while_offline_are_reported_not_kept() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let (commands, updates) = start(address.to_string());
    wait_for(&updates, |u| matches!(u, Update::Offline { .. }));

    // A start must come back at once so the window's Starting state ends.
    assert!(commands.try_send(Command::Start("watch".into())));
    wait_for(&updates, |u| {
        matches!(u, Update::Failed { what, reason, not_sent: true }
            if what == "watch" && reason == OFFLINE)
    });
    press(&commands, "VolumeUp");
    wait_for(
        &updates,
        |u| matches!(u, Update::Dropped { count: 1, reason } if *reason == OFFLINE),
    );

    // Nothing is replayed when the controller comes back.
    let log = mock(TcpListener::bind(address).unwrap(), Duration::ZERO);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));
    std::thread::sleep(Duration::from_millis(300));
    assert!(presses(&log).is_empty());
    assert_eq!(count(&log, "POST /api/v1/runactivity"), 0);
}

#[test]
fn a_second_scan_does_not_start_while_one_runs() {
    let scanning = Arc::new(AtomicBool::new(true));
    let (tx, updates) = async_channel::unbounded();
    scan(tx, &scanning);
    std::thread::sleep(Duration::from_millis(200));
    assert!(updates.try_recv().is_err(), "a second scan started");
}
