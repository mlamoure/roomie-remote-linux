use std::io::Cursor;

use serde_json::json;

use super::*;

fn one(data: Value) -> RoomVolume {
    let rooms = parse(&data);
    assert_eq!(rooms.len(), 1, "{data}");
    rooms.into_iter().next().unwrap()
}

#[test]
fn reads_a_nested_volume_object() {
    let room = one(json!([{
        "roomuuid": "R1", "roomname": "Living Room", "activityuuid": "A1",
        "volume": { "level": 42, "display": "-38 dB", "mute": true, "canSetLevel": true }
    }]));
    assert_eq!(room.room_id.as_deref(), Some("R1"));
    assert_eq!(room.room_name.as_deref(), Some("Living Room"));
    assert_eq!(room.volume.level, Some(42.0));
    assert_eq!(room.volume.label().as_deref(), Some("-38 dB"));
    assert_eq!(room.volume.muted, Some(true));
}

#[test]
fn reads_flat_fields_in_any_spelling() {
    let room = one(json!({
        "roomUUID": "R1", "volumeLevel": 17.6, "volume_text": "17.5", "isMuted": 0
    }));
    assert_eq!(room.volume.level, Some(17.6));
    assert_eq!(room.volume.text.as_deref(), Some("17.5"));
    assert_eq!(room.volume.muted, Some(false));
    // Without Roomie's own text the level itself is shown, rounded.
    let room = one(json!({ "roomuuid": "R1", "volume": 17.6 }));
    assert_eq!(room.volume.label().as_deref(), Some("18"));
}

#[test]
fn accepts_a_list_under_rooms_and_rooms_keyed_by_id() {
    let rooms = parse(&json!({ "rooms": [
        { "roomuuid": "R1", "volume": { "level": 1 } },
        { "roomname": "Den", "volume": { "level": 2 } }
    ]}));
    assert_eq!(rooms.len(), 2);
    assert_eq!(rooms[1].room_name.as_deref(), Some("Den"));
    let rooms = parse(&json!({ "R1": { "volume": { "level": 3, "muted": false } } }));
    assert_eq!(rooms[0].room_id.as_deref(), Some("R1"));
    assert_eq!(rooms[0].volume.level, Some(3.0));
}

#[test]
fn what_is_missing_or_not_understood_stays_unknown() {
    // Not reported yet: the keys are absent or null.
    let room = one(json!({ "roomuuid": "R1", "volume": { "level": null, "canMute": true } }));
    assert_eq!(room.volume, Volume::default());
    assert!(!room.volume.is_known());
    assert_eq!(room.volume.label(), None);
    // A capability flag is not a mute state, an out-of-range level is not a level, and a
    // room's own name is not the level's text.
    let room = one(json!({
        "roomuuid": "R1", "name": "Den", "text": "hello", "canMute": true, "level": 250,
        "mute": "yes"
    }));
    assert_eq!(room.volume, Volume::default());
    // Beside the room's own fields, a bare level or display could be about anything.
    let room = one(json!({ "roomuuid": "R1", "level": 30, "percent": 30, "display": "on" }));
    assert_eq!(room.volume, Volume::default());
    // A fraction below 1 is more likely a 0-to-1 scale than a level.
    let room = one(json!({ "roomuuid": "R1", "volume": { "level": 0.4, "mute": false } }));
    assert_eq!(room.volume.level, None);
    assert_eq!(room.volume.muted, Some(false));
    // Names this version does not know show nothing.
    let room = one(json!({ "roomuuid": "R1", "vol": 30, "silenced": true }));
    assert!(!room.volume.is_known());
    // A room that cannot be told apart is left out, and so is anything that is not a room.
    assert!(parse(&json!([{ "volume": { "level": 5 } }, 7, "x"])).is_empty());
    assert!(parse(&json!("nothing")).is_empty());
}

#[test]
fn answers_come_with_or_without_the_envelope() {
    let state = r#"[{"roomuuid":"R1","volume":{"level":9}}]"#;
    assert_eq!(answer(state).unwrap().len(), 1);
    let wrapped = format!(r#"{{"st":"success","co":200,"da":{state}}}"#);
    assert_eq!(answer(&wrapped).unwrap()[0].volume.level, Some(9.0));
    assert_eq!(answer(r#"{"st":"fail","co":404,"da":null}"#), None);
    assert_eq!(answer("not json"), None);
}

#[test]
fn events_are_read_one_at_a_time() {
    let mut stream = Cursor::new(
        ": keepalive\n\nevent: state\ndata: {\"a\":\r\ndata: 1}\n\nretry: 5\n\ndata:x\n\ndata: cut",
    );
    // A keepalive comes back at once, as an event without data.
    assert_eq!(read_event(&mut stream).unwrap().as_deref(), Some(""));
    assert_eq!(
        read_event(&mut stream).unwrap().as_deref(),
        Some("{\"a\":\n1}")
    );
    assert_eq!(read_event(&mut stream).unwrap().as_deref(), Some("x"));
    // The stream ended inside an event: nothing more.
    assert_eq!(read_event(&mut stream).unwrap(), None);
}
