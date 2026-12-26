use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use roomie_linux::{Client, RoomState};
use serde_json::{Value, json};

fn mock(status: &str, response: Value) -> (Client, JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(&listener.local_addr().unwrap().to_string()).unwrap();
    let status = status.to_owned();
    let request = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut request_line = String::new();
        reader.read_line(&mut request_line).unwrap();
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            assert!(!header.is_empty(), "Unexpected end of request headers");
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
        let body = if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        };
        let response = response.to_string();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        )
        .unwrap();
        (request_line.trim().to_owned(), body)
    });
    (client, request)
}

fn success(data: Value) -> Value {
    json!({ "st": "success", "co": 200, "da": data })
}

#[test]
fn rooms_preserve_activity_order_and_treat_off_rooms_as_inactive() {
    let (client, request) = mock(
        "200 OK",
        success(json!([
            {
                "roomuuid": "room-1",
                "roomname": "Living Room",
                "currentactivityoff": true,
                "currentactivityuuid": "off",
                "activities": [
                    { "activityuuid": "watch-tv", "name": "Watch TV", "ic": "logo-zidoo" },
                    { "activityuuid": "listen", "name": "Watch TV", "icon": "ch-espn" }
                ]
            },
            {
                "roomuuid": "room-2",
                "roomname": "Den",
                "currentactivityuuid": "hidden-activity",
                "activities": []
            },
            {
                "roomuuid": "room-3",
                "roomname": "Kitchen",
                "activities": []
            }
        ])),
    );
    let rooms = client.rooms().unwrap();
    assert_eq!(rooms[0].current, None);
    assert_eq!(rooms[0].activities[0].id, "watch-tv");
    assert_eq!(rooms[0].activities[1].id, "listen");
    assert_eq!(rooms[0].activities[0].icon.as_deref(), Some("logo-zidoo"));
    assert_eq!(rooms[0].activities[1].icon.as_deref(), Some("ch-espn"));
    assert_eq!(rooms[1].current.as_deref(), Some("hidden-activity"));
    assert_eq!(rooms[2].current, None);
    assert_eq!(request.join().unwrap().0, "GET /api/v1/rooms HTTP/1.1");
}

#[test]
fn capabilities_encode_the_activity_and_omit_unsupported_buttons() {
    let (client, request) = mock(
        "200 OK",
        success(json!({
            "buttons": { "VolumeUp": { "role": "volume" }, "Play": null }
        })),
    );
    let controls = client.capabilities("toggle+").unwrap();
    assert_eq!(
        controls.buttons.into_iter().collect::<Vec<_>>(),
        ["VolumeUp"]
    );
    assert_eq!(
        request.join().unwrap().0,
        "GET /api/v1/remote/capabilities?activityuuid=toggle%2B HTTP/1.1"
    );
}

#[test]
fn start_and_power_off_use_the_documented_command_bodies() {
    let (client, request) = mock("200 OK", success(json!({})));
    client.start("watch-tv").unwrap();
    assert_eq!(
        request.join().unwrap(),
        (
            "POST /api/v1/runactivity HTTP/1.1".into(),
            json!({ "au": "watch-tv" })
        )
    );

    let (client, request) = mock("200 OK", success(json!({ "dispatched": true })));
    client.press("room-1", "ActivityOff").unwrap();
    assert_eq!(
        request.join().unwrap(),
        (
            "POST /api/v1/remote/press HTTP/1.1".into(),
            json!({ "roomuuid": "room-1", "button": "ActivityOff", "action": "tap" })
        )
    );
}

#[test]
fn rejects_http_errors_failed_envelopes_and_malformed_data() {
    let (client, request) = mock("409 Conflict", json!({}));
    assert!(
        client
            .press("room-1", "Play")
            .unwrap_err()
            .to_string()
            .contains("409")
    );
    request.join().unwrap();

    let (client, request) = mock("200 OK", json!({ "st": "fail", "co": 400, "da": {} }));
    assert!(
        client
            .start("watch-tv")
            .unwrap_err()
            .to_string()
            .contains("400")
    );
    request.join().unwrap();

    let (client, request) = mock("200 OK", success(json!({"buttons": {"Play": true}})));
    assert!(client.capabilities("watch-tv").is_err());
    request.join().unwrap();
}

#[test]
fn rejects_invalid_controller_addresses() {
    for host in [
        "",
        "https://example.com",
        "user@host",
        "host/path",
        "host:0",
        "host:",
    ] {
        assert!(Client::new(host).is_err(), "{host}");
    }
}

#[test]
fn volume_controls_use_the_roomie_remote_endpoint() {
    for button in ["VolumeUp", "VolumeDown", "VolumeMuteToggle"] {
        let (client, request) = mock("200 OK", success(json!({"dispatched": true})));
        client.press("room-1", button).unwrap();
        assert_eq!(
            request.join().unwrap(),
            (
                "POST /api/v1/remote/press HTTP/1.1".into(),
                json!({"roomuuid": "room-1", "button": button, "action": "tap"})
            )
        );
    }
}

#[test]
fn a_hold_is_a_press_with_an_auto_release_and_ends_with_its_session() {
    let (client, request) = mock(
        "200 OK",
        success(json!({"dispatched": true, "session": "session-1"})),
    );
    let session = client
        .hold("room-1", "Select", Duration::from_secs(8))
        .unwrap();
    assert_eq!(session.as_deref(), Some("session-1"));
    assert_eq!(
        request.join().unwrap(),
        (
            "POST /api/v1/remote/press HTTP/1.1".into(),
            json!({"roomuuid": "room-1", "button": "Select", "action": "press", "hold_ms": 8000})
        )
    );

    // The release names only the session, as in Roomie's documentation.
    let (client, request) = mock("200 OK", success(json!({"dispatched": true})));
    client.release("session-1").unwrap();
    assert_eq!(
        request.join().unwrap(),
        (
            "POST /api/v1/remote/press HTTP/1.1".into(),
            json!({"action": "release", "session": "session-1"})
        )
    );

    // A controller that names no session lets go by itself; a refused hold is an error.
    let (client, request) = mock("200 OK", success(json!({"dispatched": true})));
    assert_eq!(
        client
            .hold("room-1", "Select", Duration::from_secs(8))
            .unwrap(),
        None
    );
    request.join().unwrap();
    let (client, request) = mock("200 OK", success(json!({"dispatched": false})));
    assert!(
        client
            .hold("room-1", "Select", Duration::from_secs(8))
            .is_err()
    );
    request.join().unwrap();
}

#[test]
fn volume_comes_from_the_room_state_and_an_older_roomie_has_none() {
    let (client, request) = mock(
        "200 OK",
        success(json!([{
            "roomuuid": "room-1",
            "volume": { "level": 35, "display": "-45 dB", "mute": true }
        }])),
    );
    let volumes = client.volumes().unwrap().unwrap();
    assert_eq!(
        request.join().unwrap().0,
        "GET /api/v1/remote/state HTTP/1.1"
    );
    assert_eq!(volumes.len(), 1);
    assert_eq!(volumes[0].room_id.as_deref(), Some("room-1"));
    assert_eq!(volumes[0].volume.label().as_deref(), Some("-45 dB"));
    assert_eq!(volumes[0].volume.muted, Some(true));

    // An older Roomie answers 404: no volume, and not an error.
    let (client, request) = mock("404 Not Found", Value::Null);
    assert_eq!(client.volumes().unwrap(), None);
    request.join().unwrap();
    // A failed envelope or something that is not JSON counts the same.
    let (client, request) = mock("200 OK", json!({ "st": "fail", "co": 404, "da": null }));
    assert_eq!(client.volumes().unwrap(), None);
    request.join().unwrap();
}

/// A one-shot server that answers the next request with `response`, verbatim, and closes.
fn raw(response: &'static str) -> (Client, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(&listener.local_addr().unwrap().to_string()).unwrap();
    let request = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut request_line = String::new();
        reader.read_line(&mut request_line).unwrap();
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            if header.trim().is_empty() {
                break;
            }
        }
        stream.write_all(response.as_bytes()).unwrap();
        request_line.trim().to_owned()
    });
    (client, request)
}

#[test]
fn the_event_stream_yields_room_volumes_until_it_ends() {
    let (client, request) = raw(concat!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        ": hello\n\n",
        "event: state\ndata: {\"roomuuid\":\"room-1\",\"volume\":{\"level\":12,\"mute\":false}}\n\n",
        "event: other\ndata: {\"something\":\"else\"}\n\n",
    ));
    let mut events = client.event_source().unwrap().open().unwrap().unwrap();
    assert_eq!(
        request.join().unwrap(),
        "GET /api/v1/remote/events HTTP/1.1"
    );
    // The keepalive comes back as an event without volumes.
    assert!(events.wait().unwrap().is_empty());
    let volumes = events.wait().unwrap();
    assert_eq!(volumes[0].room_id.as_deref(), Some("room-1"));
    assert_eq!(volumes[0].volume.level, Some(12.0));
    // An event about something else carries no volume, and the end of the stream is an error.
    assert!(events.wait().unwrap().is_empty());
    assert!(events.wait().is_err());

    // Anything that is not an event stream means the controller has none.
    let (client, request) =
        raw("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}");
    assert!(client.event_source().unwrap().open().unwrap().is_none());
    request.join().unwrap();
    let (client, request) = raw("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
    assert!(client.event_source().unwrap().open().unwrap().is_none());
    request.join().unwrap();
}

#[test]
fn room_state_distinguishes_off_listed_unlisted_and_toggle_activities() {
    let (client, request) = mock(
        "200 OK",
        success(json!([
            {
                "roomuuid": "room-1", "roomname": "Room One", "currentactivityoff": true,
                "currentactivityuuid": "watch", "activities": [{ "activityuuid": "watch", "name": "Watch" }]
            },
            {
                "roomuuid": "room-2", "roomname": "Room Two", "currentactivityuuid": "listen",
                "activities": [{ "activityuuid": "watch", "name": "Watch" }, { "activityuuid": "listen", "name": "Listen" }]
            },
            {
                "roomuuid": "room-3", "roomname": "Room Three", "currentactivityuuid": "hidden",
                "activities": [{ "activityuuid": "watch", "name": "Watch" }]
            },
            {
                "roomuuid": "room-4", "roomname": "Room Four", "currentactivityuuid": "lamp",
                "activities": [{ "activityuuid": "lamp+", "name": "Lamp" }]
            },
            {
                "roomuuid": "room-5", "roomname": "Room Five", "currentactivityuuid": "fan+",
                "activities": [{ "activityuuid": "fan", "name": "Fan" }]
            },
            {
                "roomuuid": "room-6", "roomname": "Room Six", "currentactivityuuid": "fan-",
                "activities": [{ "activityuuid": "fan-", "name": "Fan" }]
            },
            {
                "roomuuid": "room-7", "roomname": "Room Seven", "currentactivityuuid": "fan-",
                "activities": [
                    { "activityuuid": "fan+", "name": "Fan on" },
                    { "activityuuid": "fan-", "name": "Fan off" }
                ]
            },
            {
                "roomuuid": "room-8", "roomname": "Room Eight", "currentactivityuuid": "fan",
                "activities": [
                    { "activityuuid": "fan+", "name": "Fan on" },
                    { "activityuuid": "fan-", "name": "Fan off" }
                ]
            }
        ])),
    );
    let rooms = client.rooms().unwrap();
    request.join().unwrap();
    assert_eq!(rooms[0].state(), RoomState::Off);
    assert_eq!(rooms[0].running(), None);
    assert_eq!(rooms[1].running().unwrap().id, "listen");
    assert_eq!(rooms[2].state(), RoomState::Unlisted("hidden"));
    assert_eq!(rooms[2].running(), None);
    // Only an exact id names a listed activity; anything else is "on" without a claim of which.
    assert_eq!(rooms[3].state(), RoomState::Unlisted("lamp"));
    assert_eq!(rooms[4].state(), RoomState::Unlisted("fan+"));
    assert_eq!(rooms[5].running().unwrap().id, "fan-");
    assert_eq!(rooms[6].running().unwrap().id, "fan-");
    assert_eq!(rooms[7].state(), RoomState::Unlisted("fan"));
    assert_eq!(roomie_linux::base_id("fan+"), "fan");
    assert_eq!(roomie_linux::base_id("fan"), "fan");
}

#[test]
fn failures_become_plain_sentences() {
    let (client, request) = mock("422 Unprocessable Entity", json!({}));
    let error = client.press("room-1", "Record").unwrap_err();
    request.join().unwrap();
    assert!(error.to_string().contains("422"));
    assert_eq!(
        roomie_linux::reason(&error),
        "This activity doesn't support it."
    );

    let (client, request) = mock("409 Conflict", json!({}));
    let error = client.press("room-1", "Play").unwrap_err();
    request.join().unwrap();
    assert_eq!(
        roomie_linux::reason(&error),
        "The room has no running activity."
    );

    let (client, request) = mock("200 OK", success(json!({ "dispatched": false })));
    let error = client.press("room-1", "Play").unwrap_err();
    request.join().unwrap();
    assert_eq!(
        roomie_linux::reason(&error),
        "The controller didn't accept it."
    );

    let (client, request) = mock("200 OK", json!({ "st": "error", "co": 500, "da": {} }));
    let error = client.press("room-1", "Play").unwrap_err();
    request.join().unwrap();
    assert!(roomie_linux::failure(&error).not_sent);

    // An answer that cannot be read: the controller may have acted.
    let (client, request) = mock("200 OK", json!("not an envelope"));
    let error = client.press("room-1", "Play").unwrap_err();
    request.join().unwrap();
    assert_eq!(
        roomie_linux::failure(&error),
        roomie_linux::Failure {
            reason: "The controller's answer couldn't be read.".into(),
            not_sent: false
        }
    );

    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(&closed.local_addr().unwrap().to_string()).unwrap();
    drop(closed);
    let error = client.press("room-1", "Play").unwrap_err();
    assert_eq!(
        roomie_linux::reason(&error),
        "The controller couldn't be reached."
    );
    assert!(roomie_linux::failure(&error).not_sent);
}

#[test]
fn a_timeout_says_the_command_may_have_been_sent() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(&listener.local_addr().unwrap().to_string()).unwrap();
    // Accept and read, never answer: the request reached the controller.
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_secs(6));
        drop(stream);
    });
    let error = client.press("room-1", "Play").unwrap_err();
    assert_eq!(
        roomie_linux::failure(&error),
        roomie_linux::Failure {
            reason: "The controller didn't answer within 5 seconds.".into(),
            not_sent: false
        }
    );
    server.join().unwrap();
}
