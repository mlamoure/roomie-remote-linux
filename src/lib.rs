pub mod discovery;
use std::collections::{HashMap, HashSet};
use std::net::Ipv6Addr;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use reqwest::blocking::RequestBuilder;
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

pub struct Client {
    base: Url,
    http: reqwest::blocking::Client,
}

#[derive(Clone, Debug)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub current: Option<String>,
    pub activities: Vec<Activity>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Activity {
    #[serde(rename = "activityuuid")]
    pub id: String,
    pub name: String,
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
        Ok(Self { base, http })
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

    pub fn capabilities(&self, activity_uuid: &str) -> Result<HashSet<String>> {
        check_identifier(activity_uuid, "activity UUID")?;
        let mut url = self.endpoint("remote/capabilities");
        url.query_pairs_mut()
            .append_pair("activityuuid", activity_uuid);
        let capabilities: CapabilitiesResponse = self.send(self.http.get(url))?;
        Ok(capabilities
            .buttons
            .into_iter()
            .filter_map(|(button, resolution)| resolution.map(|_| button))
            .collect())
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
        if let Some(dispatched) = response.get("dispatched") {
            ensure!(
                dispatched.as_bool() == Some(true),
                "Roomie did not dispatch the button press"
            );
        }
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
            match status {
                StatusCode::NOT_FOUND => {
                    bail!(
                        "Roomie returned HTTP 404. Check the controller version and the room or activity."
                    )
                }
                StatusCode::CONFLICT => {
                    bail!("Roomie returned HTTP 409. The room has no running activity.")
                }
                StatusCode::UNPROCESSABLE_ENTITY => {
                    bail!("Roomie returned HTTP 422. The activity does not support this command.")
                }
                _ => bail!("Roomie returned HTTP {status}"),
            }
        }

        let envelope: Envelope = response.json().context("Invalid Roomie API response")?;
        let code = StatusCode::from_u16(envelope.co).context("Invalid Roomie API status code")?;
        ensure!(
            envelope.st == "success" && code.is_success(),
            "Roomie rejected the request with API status {code}"
        );
        serde_json::from_value(envelope.da).context("Invalid Roomie API response data")
    }
}

fn check_identifier(value: &str, label: &str) -> Result<()> {
    ensure!(!value.trim().is_empty(), "Missing {label}");
    Ok(())
}
