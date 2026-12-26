use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;

type Log = Arc<Mutex<Vec<String>>>;

/// A local mock controller that logs each request as "METHOD path [button]"; a hold as
/// "... hold button" and its release as "... release session". Like a Roomie without volume
/// feedback, it answers 404 for the room state and the event stream.
fn mock(listener: TcpListener, press_delay: Duration) -> Log {
    mock_with(listener, press_delay, None)
}

/// The same, answering the room state with `state` when there is one.
fn mock_with(listener: TcpListener, press_delay: Duration, state: Option<Value>) -> Log {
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
            // A state of "hang up" closes the connection without an answer.
            if path == "/api/v1/remote/state" && state == Some(json!("hang up")) {
                requests.lock().unwrap().push(format!("{method} {path}"));
                continue;
            }
            let mut status = "200 OK";
            let data = match path {
                "/api/v1/remote/state" | "/api/v1/remote/events" => match (path, &state) {
                    ("/api/v1/remote/state", Some(state)) => state.clone(),
                    _ => {
                        status = "404 Not Found";
                        Value::Null
                    }
                },
                "/api/v1/rooms" => json!([{
                    "roomuuid": "room-1", "roomname": "Room One", "currentactivityuuid": "watch",
                    "activities": [{ "activityuuid": "watch", "name": "Watch" }]
                }]),
                "/api/v1/remote/capabilities" => json!({ "buttons": { "VolumeUp": {} } }),
                "/api/v1/remote/press" if body["action"] == "release" => json!({}),
                "/api/v1/remote/press" => {
                    std::thread::sleep(press_delay);
                    if body["action"] == "press" {
                        json!({ "dispatched": true, "session": "session-1" })
                    } else {
                        json!({ "dispatched": true })
                    }
                }
                _ => json!({}),
            };
            let button = body["button"].as_str().unwrap_or_default();
            let what = match body["action"].as_str() {
                Some("press") => format!("hold {button}"),
                Some("release") => format!("release {}", body["session"].as_str().unwrap()),
                _ => button.to_owned(),
            };
            requests
                .lock()
                .unwrap()
                .push(format!("{method} {path} {what}").trim().to_owned());
            let response = json!({ "st": "success", "co": 200, "da": data }).to_string();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .ok();
        }
    });
    log
}

fn start(host: String) -> (Commands, Receiver<Update>) {
    let (commands, rx) = async_channel::unbounded();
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

#[test]
fn a_hold_is_released_with_its_session() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::ZERO);
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));

    assert!(commands.try_send(Command::Hold("room-1".into(), "Select".into())));
    wait_for(
        &updates,
        |u| matches!(u, Update::Sent { room, button } if room == "room-1" && button == "Select"),
    );
    assert!(commands.try_send(Command::Release));
    // A second Release has nothing left to let go of.
    assert!(commands.try_send(Command::Release));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(presses(&log), ["hold Select", "release session-1"]);
}

#[test]
fn a_release_waits_for_a_slow_hold_and_is_not_dropped_as_stale() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    // The hold takes longer to answer than a press may wait (MAX_WAIT).
    let log = mock(listener, MAX_WAIT + Duration::from_millis(300));
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));

    assert!(commands.try_send(Command::Hold("room-1".into(), "Rewind".into())));
    std::thread::sleep(Duration::from_millis(100));
    assert!(commands.try_send(Command::Release));
    wait_for(&updates, |u| matches!(u, Update::Sent { .. }));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(presses(&log), ["hold Rewind", "release session-1"]);
}

#[test]
fn a_release_without_a_hold_sends_nothing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::ZERO);
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));

    assert!(commands.try_send(Command::Release));
    press(&commands, "VolumeUp");
    wait_for(&updates, |u| matches!(u, Update::Sent { .. }));
    assert_eq!(presses(&log), ["VolumeUp"]);
}

#[test]
fn a_controller_without_volume_feedback_is_asked_once_per_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::ZERO);
    let (commands, updates) = start(host);
    // No volume: the remote is told so once, and looks as it always did.
    wait_for(
        &updates,
        |u| matches!(u, Update::Volumes(v) if v.is_empty()),
    );
    for _ in 0..2 {
        assert!(commands.try_send(Command::Refresh));
        wait_for(&updates, |u| matches!(u, Update::Rooms(_)));
    }
    press(&commands, "VolumeUp");
    wait_for(&updates, |u| matches!(u, Update::Sent { .. }));
    std::thread::sleep(VOLUME_SETTLE + Duration::from_millis(300));
    assert_eq!(count(&log, "GET /api/v1/remote/state"), 1);
    assert_eq!(count(&log, "GET /api/v1/remote/events"), 0);
}

#[test]
fn volume_is_read_with_every_poll_and_soon_after_a_volume_key() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let state = json!([{
        "roomuuid": "room-1",
        "volume": { "level": 40, "display": "-40 dB", "mute": false }
    }]);
    let log = mock_with(listener, Duration::ZERO, Some(state));
    let (commands, updates) = start(host);
    let reported = |u: &Update| {
        matches!(u, Update::Volumes(v) if v.len() == 1
            && v[0].room_id.as_deref() == Some("room-1")
            && v[0].volume.label().as_deref() == Some("-40 dB")
            && v[0].volume.muted == Some(false))
    };
    wait_for(&updates, reported);
    // The stream is tried once; this controller has none, so the poll carries on alone.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(count(&log, "GET /api/v1/remote/events"), 1);

    assert!(commands.try_send(Command::Refresh));
    wait_for(&updates, reported);
    let before = count(&log, "GET /api/v1/remote/state");
    assert_eq!(before, 2);

    // A volume key: the level is read again shortly after, not at the next poll.
    press(&commands, "VolumeUp");
    wait_for(&updates, reported);
    assert_eq!(count(&log, "GET /api/v1/remote/state"), before + 1);
    // Any other key does not ask.
    press(&commands, "Select");
    wait_for(&updates, |u| matches!(u, Update::Sent { .. }));
    std::thread::sleep(VOLUME_SETTLE + Duration::from_millis(300));
    assert_eq!(count(&log, "GET /api/v1/remote/state"), before + 1);
}

#[test]
fn a_volume_request_that_fails_is_not_repeated_with_every_poll() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock_with(listener, Duration::ZERO, Some(json!("hang up")));
    let (commands, updates) = start(host);
    wait_for(
        &updates,
        |u| matches!(u, Update::Volumes(v) if v.is_empty()),
    );
    for _ in 0..2 {
        assert!(commands.try_send(Command::Refresh));
        wait_for(&updates, |u| matches!(u, Update::Rooms(_)));
    }
    assert_eq!(count(&log, "GET /api/v1/remote/state"), 1);
    // The remote itself is unaffected.
    press(&commands, "VolumeUp");
    wait_for(&updates, |u| matches!(u, Update::Sent { .. }));
}

#[test]
fn a_release_is_accepted_when_the_queue_is_full() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let log = mock(listener, Duration::from_millis(400));
    let (commands, updates) = start(host);
    wait_for(&updates, |u| matches!(u, Update::Rooms(_)));

    // A hold in flight and four presses waiting: nothing more fits, except the release.
    assert!(commands.try_send(Command::Hold("room-1".into(), "Select".into())));
    std::thread::sleep(Duration::from_millis(50));
    for button in ["B", "C", "D", "E"] {
        press(&commands, button);
    }
    assert!(!commands.try_send(Command::Press("room-1".into(), "X".into())));
    assert!(commands.try_send(Command::Release));
    std::thread::sleep(Duration::from_millis(2500));
    let sent = presses(&log);
    assert_eq!(sent[0], "hold Select");
    assert!(sent.contains(&"release session-1".to_owned()), "{sent:?}");
}
