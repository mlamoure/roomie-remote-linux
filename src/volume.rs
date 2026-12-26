// Volume feedback: the level and mute a newer Roomie reports for each room, from
// `GET /api/v1/remote/state` and the `GET /api/v1/remote/events` stream.
//
// Roomie has described these endpoints but not published their JSON, so the reader
// below accepts the shapes and field names the description suggests and takes nothing else.
// What it does not recognise is left out: the remote then shows no level, never a guessed one.
// Once a real response is known, narrow the name lists below to the real names.
use std::io::BufRead;

use serde_json::{Map, Value};

/// What the controller says about a room's volume. A part is None until the device has reported
/// it, or when this version does not recognise how the controller writes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Volume {
    /// 0 to 100.
    pub level: Option<f64>,
    /// The level as Roomie's own remote shows it (dB where the receiver counts in dB).
    pub text: Option<String>,
    pub muted: Option<bool>,
}

impl Volume {
    /// The level to show: Roomie's own text when it sent one, otherwise the 0 to 100 level.
    pub fn label(&self) -> Option<String> {
        self.text
            .clone()
            .or_else(|| self.level.map(|level| format!("{}", level.round() as i64)))
    }

    pub fn is_known(&self) -> bool {
        self.level.is_some() || self.text.is_some() || self.muted.is_some()
    }
}

/// One room's volume, with whichever of the room's id and name the controller sent.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomVolume {
    pub room_id: Option<String>,
    pub room_name: Option<String>,
    pub volume: Volume,
}

const ROOM_ID: &[&str] = &["roomuuid", "roomid", "uuid"];
const ROOM_NAME: &[&str] = &["roomname", "name", "room"];
// Inside a `volume` object short names are enough. Beside a room's own fields only names that
// say "volume" count: a bare `level` or `display` there could be about anything.
const LEVEL: &[&str] = &["level", "volume", "volumelevel", "percent"];
const LEVEL_OF_ROOM: &[&str] = &["volume", "volumelevel"];
const TEXT: &[&str] = &[
    "display",
    "displaytext",
    "displaylevel",
    "displayvalue",
    "displayvolume",
    "leveltext",
    "leveldisplay",
    "volumetext",
    "volumedisplay",
    "text",
    "label",
];
const TEXT_OF_ROOM: &[&str] = &["volumetext", "volumedisplay", "displayvolume"];
const MUTED: &[&str] = &["mute", "muted", "ismuted", "volumemute", "volumemuted"];

/// Field names compare without case, `_` or `-`: `display_text` is `displayText` is `displaytext`.
fn field<'a>(object: &'a Map<String, Value>, names: &[&str]) -> Option<&'a Value> {
    names.iter().find_map(|name| {
        object.iter().find_map(|(key, value)| {
            let key: String = key
                .chars()
                .filter(|c| !matches!(c, '_' | '-'))
                .flat_map(char::to_lowercase)
                .collect();
            (key == *name && !value.is_null()).then_some(value)
        })
    })
}

fn text(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The volume in a room's state: under a `volume` object when there is one, otherwise beside
/// the room's own fields.
fn volume(room: &Map<String, Value>) -> Volume {
    let (source, level, words) = match field(room, &["volume"]).and_then(Value::as_object) {
        Some(volume) => (volume, LEVEL, TEXT),
        None => (room, LEVEL_OF_ROOM, TEXT_OF_ROOM),
    };
    Volume {
        // 0 to 100. A fraction below 1 is more likely a 0-to-1 scale, which would read as 0.
        level: field(source, level)
            .and_then(Value::as_f64)
            .filter(|level| *level == 0.0 || (1.0..=100.0).contains(level)),
        text: field(source, words).and_then(text),
        muted: field(source, MUTED)
            .or_else(|| field(room, MUTED))
            .and_then(|muted| {
                muted.as_bool().or_else(|| {
                    muted
                        .as_i64()
                        .filter(|n| (0..=1).contains(n))
                        .map(|n| n == 1)
                })
            }),
    }
}

fn room(state: &Map<String, Value>, id: Option<&str>) -> RoomVolume {
    RoomVolume {
        room_id: field(state, ROOM_ID)
            .and_then(text)
            .or_else(|| id.map(str::to_owned)),
        room_name: field(state, ROOM_NAME).and_then(text),
        volume: volume(state),
    }
}

/// The rooms in a state response or an event: one room, a list of rooms (bare or under
/// `rooms`), or rooms keyed by their id. Rooms without an id and a name are left out.
pub fn parse(data: &Value) -> Vec<RoomVolume> {
    let rooms: Vec<RoomVolume> = match data {
        Value::Array(list) => list
            .iter()
            .filter_map(Value::as_object)
            .map(|state| room(state, None))
            .collect(),
        Value::Object(object) => {
            if let Some(list) = field(object, &["rooms"]) {
                return parse(list);
            }
            if field(object, ROOM_ID).is_some() || field(object, &ROOM_NAME[..1]).is_some() {
                vec![room(object, None)]
            } else {
                object
                    .iter()
                    .filter_map(|(id, state)| Some(room(state.as_object()?, Some(id))))
                    .collect()
            }
        }
        _ => Vec::new(),
    };
    rooms
        .into_iter()
        .filter(|room| room.room_id.is_some() || room.room_name.is_some())
        .collect()
}

/// A response body or an event, with or without Roomie's `st`/`da`/`co` envelope around it.
/// None when the envelope says the request failed.
fn payload(body: &Value) -> Option<&Value> {
    match body.as_object() {
        Some(envelope) if envelope.contains_key("st") && envelope.contains_key("da") => {
            (envelope["st"] == "success").then(|| &envelope["da"])
        }
        _ => Some(body),
    }
}

/// The rooms in a response body or an event's data. None when it is not JSON, or the envelope
/// says the request failed.
pub fn answer(body: &str) -> Option<Vec<RoomVolume>> {
    let body: Value = serde_json::from_str(body).ok()?;
    payload(&body).map(parse)
}

/// Reads one server-sent event and returns its data (the `data:` lines, joined); the other
/// fields are skipped. A comment line (a keepalive) returns empty data at once, so the caller
/// gets a turn even on a stream that only sends keepalives. Ok(None) when the stream ended.
pub fn read_event(stream: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut data: Option<String> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if stream.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            if let Some(data) = data.take() {
                return Ok(Some(data));
            }
        } else if line.starts_with(':') {
            if data.is_none() {
                return Ok(Some(String::new()));
            }
        } else if let Some(value) = line.strip_prefix("data:") {
            let value = value.strip_prefix(' ').unwrap_or(value);
            match &mut data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => data = Some(value.to_owned()),
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/volume.rs"]
mod tests;
