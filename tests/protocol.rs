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
