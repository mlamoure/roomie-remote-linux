pub mod discovery;
pub mod lexicon;
pub mod volume;
use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use reqwest::blocking::RequestBuilder;
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

pub use volume::{RoomVolume, Volume};

pub struct Client {
    apple_tvs: OnceLock<HashSet<String>>,
    base: Url,
    http: reqwest::blocking::Client,
}

/// The controller's event stream, apart from the `Client` so it can be read on its own thread.
pub struct EventSource {
    url: Url,
    http: reqwest::blocking::Client,
}

/// An open event stream.
pub struct Events(std::io::BufReader<reqwest::blocking::Response>);

/// The stream is opened again when nothing arrived for this long: a connection that went silent
/// is then found out, and the controller sends every room's state again on connect.
const EVENTS_QUIET: Duration = Duration::from_secs(60);

impl EventSource {
    /// Opens the stream. Ok(None) when the controller does not offer one (an older Roomie
    /// answers 404); Err when it could not be reached.
    pub fn open(&self) -> Result<Option<Events>> {
        let response = self
            .http
            .get(self.url.clone())
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .send()
            .context("Could not reach the Roomie controller")?;
        let stream = response.status().is_success()
            && response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|kind| kind.to_str().ok())
                .is_some_and(|kind| kind.starts_with("text/event-stream"));
        Ok(stream.then(|| Events(std::io::BufReader::new(response))))
    }
}

impl Events {
    /// Waits for the next event and returns the room volumes in it (none when it is a keepalive,
    /// about something else, or written in a way this version does not know). Err when the
    /// stream ended or stayed quiet too long: open it again.
    pub fn wait(&mut self) -> Result<Vec<RoomVolume>> {
        let data = volume::read_event(&mut self.0)
            .context("The event stream stopped")?
            .context("The event stream ended")?;
        Ok(volume::answer(&data).unwrap_or_default())
    }
}

#[derive(Clone, Debug)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub current: Option<String>,
    pub activities: Vec<Activity>,
}

/// What a room is doing, as the controller reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RoomState<'a> {
    Off,
    /// Running one of the room's listed activities.
    Running(&'a Activity),
    /// Running an activity that is not in the room's list (by its reported id).
    Unlisted(&'a str),
}

impl Room {
    pub fn state(&self) -> RoomState<'_> {
        let Some(current) = self.current.as_deref() else {
            return RoomState::Off;
        };
        // Only an exact id names a listed activity. A toggle pair (`X+`, `X-`) shares its base
        // id, so a bare or differently-suffixed report could mean either half: the room is on,
        // but which listed activity runs is not something the controller said.
        self.activities
            .iter()
            .find(|activity| activity.id == current)
            .map_or(RoomState::Unlisted(current), RoomState::Running)
    }

    /// The listed activity the room is running, if any.
    pub fn running(&self) -> Option<&Activity> {
        match self.state() {
            RoomState::Running(activity) => Some(activity),
            _ => None,
        }
    }
}

/// Toggle activities carry a `+` (on) or `-` (off) suffix that the controller
/// may or may not repeat when it reports the current activity.
pub fn base_id(id: &str) -> &str {
    id.strip_suffix(['+', '-']).unwrap_or(id)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Activity {
    #[serde(rename = "activityuuid")]
    pub id: String,
    pub name: String,
    #[serde(default, rename = "ic", alias = "icon")]
    pub icon: Option<String>,
}

#[derive(Deserialize)]
struct RoomResponse {
    roomuuid: String,
    roomname: String,
    currentactivityuuid: Option<String>,
    currentactivityoff: Option<bool>,
    activities: Vec<Activity>,
}

#[derive(Deserialize)]
struct CapabilitiesResponse {
    buttons: HashMap<String, Option<Map<String, Value>>>,
}

pub struct Controls {
    pub buttons: HashSet<String>,
    back_uses_menu: bool,
}

impl Controls {
    pub fn resolve<'a>(&self, button: &'a str) -> &'a str {
        if button == "Back" && self.back_uses_menu {
            "Menu"
        } else {
            button
        }
    }
}

/// The Apple TV an activity's playback keys control, as the controller describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleTvTarget {
    /// The controller's id for the device.
    pub id: String,
    pub address: Ipv4Addr,
    /// For display: the device's name, with its room unless the name already says it.
    pub name: String,
}

impl AppleTvTarget {
    /// None unless the device is an Apple TV at a private IPv4 address: the address is connected
    /// to, so a hostname or an address outside the home is never followed.
    fn from_device(device: &Value) -> Option<Self> {
        let text = |key: &str| device[key].as_str().map_or("", str::trim);
        let address: Ipv4Addr = text("address").parse().ok()?;
        if !is_apple_tv_device(device) || !address.is_private() {
            return None;
        }
        let name = match text("name") {
            "" => "Apple TV",
            name => name,
        };
        let room = text("roomname");
        Some(Self {
            id: device["uuid"].as_str()?.to_owned(),
            address,
            name: if name.to_lowercase().contains(&room.to_lowercase()) {
                name.to_owned()
            } else {
                format!("{name} ({room})")
            },
        })
    }
}

impl CapabilitiesResponse {
    /// The one device Play and PlayPause go to. None when neither goes to a device, or when they
    /// go to different ones: what is playing is then not something the controller said.
    fn playback_target(&self) -> Option<&str> {
        let mut ids = ["Play", "PlayPause"]
            .into_iter()
            .filter_map(|key| self.buttons.get(key)?.as_ref()?.get("deviceuuid")?.as_str())
            .filter(|id| !id.trim().is_empty());
        let id = ids.next()?;
        ids.all(|other| other == id).then_some(id)
    }

    // Apple TV uses Menu for one level back. Never redirect to another device.
    fn back_target(&self) -> Option<&str> {
        let mapping = |key: &str| self.buttons.get(key)?.as_ref();
        let back = mapping("Back")?;
        let menu = mapping("Menu")?;
        let id = back.get("deviceuuid")?.as_str()?;
        (!id.is_empty()
            && back.get("command")? == "BACK"
            && menu.get("command")? == "MENU"
            && menu.get("deviceuuid")? == id)
            .then_some(id)
    }
}

#[derive(Deserialize)]
struct Envelope {
    st: String,
    co: u16,
    da: Value,
}

impl Client {
    pub fn new(host: &str) -> Result<Self> {
        let host = host.trim();
        ensure!(
            !host.is_empty()
                && !host.contains(['/', '\\', '?', '#', '@', '%'])
                && !host.chars().any(char::is_whitespace)
                && !host.chars().any(char::is_control),
            "Enter a controller hostname or IP address, optionally followed by a port"
        );
        let authority = if host.parse::<Ipv6Addr>().is_ok() {
            format!("[{host}]:47147")
        } else {
            let has_port = host
                .split_once(']')
                .map_or_else(|| host.contains(':'), |(_, suffix)| suffix.starts_with(':'));
            if has_port {
                let (_, port) = host.rsplit_once(':').context("Missing controller port")?;
                ensure!(
                    port.parse::<u16>().is_ok_and(|port| port > 0),
                    "Invalid controller port"
                );
                host.to_owned()
            } else {
                format!("{host}:47147")
            }
        };
        let base = Url::parse(&format!("http://{authority}/"))
            .context("Invalid controller hostname, IP address or port")?;
        let http = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .context("Could not initialize the Roomie HTTP client")?;
        Ok(Self {
            base,
            http,
            apple_tvs: OnceLock::new(),
        })
    }

    pub fn rooms(&self) -> Result<Vec<Room>> {
        let rooms: Vec<RoomResponse> = self.send(self.http.get(self.endpoint("rooms")))?;
        rooms
            .into_iter()
            .map(|room| {
                check_identifier(&room.roomuuid, "room UUID")?;
                for activity in &room.activities {
                    check_identifier(&activity.id, "activity UUID")?;
                }
                let current = match room.currentactivityoff {
                    Some(true) => None,
                    _ => room.currentactivityuuid.filter(|id| !id.trim().is_empty()),
                };
                Ok(Room {
                    id: room.roomuuid,
                    name: room.roomname,
                    current,
                    activities: room.activities,
                })
            })
            .collect()
    }

    fn is_apple_tv(&self, id: &str) -> bool {
        if let Some(ids) = self.apple_tvs.get() {
            return ids.contains(id);
        }
        // Metadata is optional. Keep the standard mapping and retry on the next lookup.
        let Ok(devices) = self.send::<Vec<Value>>(self.http.get(self.endpoint("devices"))) else {
            return false;
        };
        self.apple_tvs
            .get_or_init(|| apple_tv_ids(&devices))
            .contains(id)
    }

    fn button_mappings(&self, activity_uuid: &str) -> Result<CapabilitiesResponse> {
        check_identifier(activity_uuid, "activity UUID")?;
        let mut url = self.endpoint("remote/capabilities");
        url.query_pairs_mut()
            .append_pair("activityuuid", activity_uuid);
        self.send(self.http.get(url))
    }

    /// The Apple TV that plays in this activity, whichever room it is set up in. Ok(None) when
    /// the playback keys go elsewhere or its address can't be used; Err when the controller
    /// could not say. Only asks the controller: it never contacts the Apple TV.
    pub fn apple_tv_target(&self, activity_uuid: &str) -> Result<Option<AppleTvTarget>> {
        let mappings = self.button_mappings(activity_uuid)?;
        let Some(id) = mappings.playback_target() else {
            return Ok(None);
        };
        // Read every time, unlike `is_apple_tv`: a device's address can change.
        let devices: Vec<Value> = self.send(self.http.get(self.endpoint("devices")))?;
        Ok(devices
            .iter()
            .find(|device| device["uuid"] == id)
            .and_then(AppleTvTarget::from_device))
    }

    pub fn capabilities(&self, activity_uuid: &str) -> Result<Controls> {
        let capabilities = self.button_mappings(activity_uuid)?;
        let back_uses_menu = capabilities
            .back_target()
            .is_some_and(|id| self.is_apple_tv(id));
        let buttons = capabilities
            .buttons
            .into_iter()
            .filter_map(|(button, resolution)| resolution.map(|_| button))
            .collect();
        Ok(Controls {
            buttons,
            back_uses_menu,
        })
    }

    /// Every room's volume, from a Roomie that reports it. Ok(None) when the controller does not
    /// (an older Roomie answers 404, and anything else that is not a readable answer counts the
    /// same); Err when it could not be reached.
    pub fn volumes(&self) -> Result<Option<Vec<RoomVolume>>> {
        Ok(self.volume_state()?.and_then(|body| volume::answer(&body)))
    }

    /// The raw answer of the volume endpoint (`--check` shows it when it is not understood).
    /// Ok(None) when the controller answers with an error status.
    pub fn volume_state(&self) -> Result<Option<String>> {
        let response = self
            .http
            .get(self.endpoint("remote/state"))
            // Read between key presses, on the same thread: it must not hold them up for long.
            .timeout(Duration::from_secs(2))
            .send()
            .context("Could not reach the Roomie controller")?;
        if !response.status().is_success() {
            return Ok(None);
        }
        Ok(Some(response.text().context(
            "Could not read the Roomie controller's answer",
        )?))
    }

    /// The event stream of this controller, to follow on another thread.
    pub fn event_source(&self) -> Result<EventSource> {
        let http = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(2))
            .timeout(EVENTS_QUIET)
            .build()
            .context("Could not initialize the Roomie HTTP client")?;
        Ok(EventSource {
            url: self.endpoint("remote/events"),
            http,
        })
    }

    pub fn start(&self, activity_uuid: &str) -> Result<()> {
        check_identifier(activity_uuid, "activity UUID")?;
        let _: Map<String, Value> = self.send(
            self.http
                .post(self.endpoint("runactivity"))
                .json(&json!({ "au": activity_uuid })),
        )?;
        Ok(())
    }

    pub fn press(&self, room_uuid: &str, button: &str) -> Result<()> {
        check_identifier(room_uuid, "room UUID")?;
        check_identifier(button, "button name")?;
        let response: Map<String, Value> = self.send(
            self.http
                .post(self.endpoint("remote/press"))
                .json(&json!({ "button": button, "roomuuid": room_uuid, "action": "tap" })),
        )?;
        dispatched(&response)
    }

    /// Holds `button` down: the controller repeats its command until `release`, and lets go by
    /// itself after `limit` whatever happens to this app or the network. Returns the session
    /// `release` ends; None when the controller named none (it then lets go at `limit`).
    pub fn hold(&self, room_uuid: &str, button: &str, limit: Duration) -> Result<Option<String>> {
        check_identifier(room_uuid, "room UUID")?;
        check_identifier(button, "button name")?;
        let response: Map<String, Value> =
            self.send(self.http.post(self.endpoint("remote/press")).json(&json!({
                "button": button,
                "roomuuid": room_uuid,
                "action": "press",
                "hold_ms": u64::try_from(limit.as_millis()).unwrap_or(u64::MAX),
            })))?;
        dispatched(&response)?;
        Ok(response
            .get("session")
            .and_then(Value::as_str)
            .filter(|session| !session.is_empty())
            .map(str::to_owned))
    }

    /// Lets go of a button held with `hold`.
    pub fn release(&self, session: &str) -> Result<()> {
        check_identifier(session, "hold session")?;
        let _: Map<String, Value> = self.send(
            self.http
                .post(self.endpoint("remote/press"))
                .json(&json!({ "action": "release", "session": session })),
        )?;
        Ok(())
    }

    fn endpoint(&self, path: &str) -> Url {
        let mut url = self.base.clone();
        url.set_path(&format!("/api/v1/{path}"));
        url
    }

    fn send<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        let response = request
            .send()
            .context("Could not reach the Roomie controller")?;
        let status = response.status();
        if !status.is_success() {
            return Err(HttpStatus(status).into());
        }

        let envelope: Envelope = response.json().context("Invalid Roomie API response")?;
        let code = StatusCode::from_u16(envelope.co).context("Invalid Roomie API status code")?;
        if envelope.st != "success" || !code.is_success() {
            return Err(Refused(format!(
                "Roomie rejected the request with API status {code}"
            ))
            .into());
        }
        serde_json::from_value(envelope.da).context("Invalid Roomie API response data")
    }
}

/// A non-success HTTP status from the controller.
#[derive(Debug)]
struct HttpStatus(StatusCode);

impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            StatusCode::NOT_FOUND => f.write_str(
                "Roomie returned HTTP 404. Check the controller version and the room or activity.",
            ),
            StatusCode::CONFLICT => {
                f.write_str("Roomie returned HTTP 409. The room has no running activity.")
            }
            StatusCode::UNPROCESSABLE_ENTITY => {
                f.write_str("Roomie returned HTTP 422. The activity does not support this command.")
            }
            status => write!(f, "Roomie returned HTTP {status}"),
        }
    }
}

impl std::error::Error for HttpStatus {}

/// A request the controller (or this client, before sending) refused outright, so nothing ran.
#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Why a command failed, for the user.
#[derive(Debug, PartialEq)]
pub struct Failure {
    /// A plain sentence.
    pub reason: String,
    /// The controller certainly did not act on it: it could not be reached, or it answered
    /// with an error. Otherwise (no answer in time, an unreadable answer) it may have acted.
    pub not_sent: bool,
}

/// A plain sentence for the user explaining why a command failed.
pub fn reason(error: &anyhow::Error) -> String {
    failure(error).reason
}

pub fn failure(error: &anyhow::Error) -> Failure {
    let certain = |reason: &str| Failure {
        reason: reason.into(),
        not_sent: true,
    };
    for cause in error.chain() {
        if let Some(error) = cause.downcast_ref::<reqwest::Error>() {
            // A connect timeout is also a timeout: check connect first.
            if error.is_connect() {
                return certain("The controller couldn't be reached.");
            }
            return Failure {
                reason: if error.is_timeout() {
                    "The controller didn't answer within 5 seconds."
                } else {
                    "The controller's answer couldn't be read."
                }
                .into(),
                not_sent: false,
            };
        }
        if cause.downcast_ref::<Refused>().is_some() {
            return certain("The controller didn't accept it.");
        }
        if let Some(HttpStatus(status)) = cause.downcast_ref() {
            return certain(&match *status {
                StatusCode::NOT_FOUND => {
                    "The controller doesn't know this room or activity.".into()
                }
                StatusCode::CONFLICT => "The room has no running activity.".into(),
                StatusCode::UNPROCESSABLE_ENTITY => "This activity doesn't support it.".into(),
                status => format!(
                    "The controller answered with an error (HTTP {}).",
                    status.as_u16()
                ),
            });
        }
    }
    // Anything else happened while reading the answer (invalid data): the request went out.
    Failure {
        reason: "The controller's answer couldn't be read.".into(),
        not_sent: false,
    }
}

/// A press the controller answered without dispatching it is a refusal.
fn dispatched(response: &Map<String, Value>) -> Result<()> {
    if let Some(dispatched) = response.get("dispatched")
        && dispatched.as_bool() != Some(true)
    {
        return Err(Refused("Roomie did not dispatch the button press".into()).into());
    }
    Ok(())
}

fn check_identifier(value: &str, label: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Refused(format!("Missing {label}")).into());
    }
    Ok(())
}

fn is_apple_tv_device(device: &Value) -> bool {
    device["brand"] == "Apple"
        && device["model"]
            .as_str()
            .is_some_and(|model| model == "Apple TV" || model.starts_with("Apple TV "))
}

fn apple_tv_ids(devices: &[Value]) -> HashSet<String> {
    devices
        .iter()
        .filter(|device| is_apple_tv_device(device))
        .filter_map(|d| d["uuid"].as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
#[path = "../tests/unit/controls.rs"]
mod controls_tests;
