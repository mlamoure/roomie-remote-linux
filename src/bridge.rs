// Headless desktop session. Keep all controller access behind the same bounded
// command queue, capability lookup and Apple TV worker as the full remote.
use crate::{
    backend::{self, Command, Update},
    instance,
    now_playing::{Phase, Player, Snapshot},
};
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use roomie_linux::{Controls, Room, Volume};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    io::{self, BufRead, Write},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

fn save(name: &str, contents: &[u8]) -> Result<()> {
    let path = backend::config_path()?.with_file_name(name);
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, contents)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn read(name: &str) -> Option<String> {
    fs::read_to_string(backend::config_path().ok()?.with_file_name(name)).ok()
}

pub fn selected_room() -> Option<String> {
    read("selected-room")
}

pub fn select_room(id: &str) -> Result<()> {
    save("selected-room", id.as_bytes())
}
pub fn pairing_changed() {
    let _ = save(
        "pairing-change",
        format!("{:?}", std::time::SystemTime::now()).as_bytes(),
    );
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    scroll: bool,
    mpris: bool,
    background: bool,
    autostart: bool,
    pinned: BTreeSet<String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            scroll: false,
            mpris: false,
            background: true,
            autostart: false,
            pinned: BTreeSet::new(),
        }
    }
}

#[derive(Default)]
struct State {
    online: bool,
    rooms: Vec<Room>,
    room: String,
    controls: HashMap<String, Controls>,
    volumes: HashMap<String, Volume>,
    prefs: Preferences,
    notice: Option<(Instant, String)>,
}

impl State {
    fn notify(&mut self, msg: impl Into<String>) {
        self.notice = Some((Instant::now(), msg.into()));
    }
    fn update(&mut self, update: Update) {
        match update {
            Update::Rooms(rooms) => {
                self.online = true;
                self.controls
                    .retain(|id, _| rooms.iter().any(|r| r.current.as_ref() == Some(id)));
                self.rooms = rooms;
                if self.selected().is_none() {
                    self.room = self
                        .rooms
                        .iter()
                        .find(|r| r.current.is_some())
                        .or(self.rooms.first())
                        .map(|r| r.id.clone())
                        .unwrap_or_default();
                }
            }
            Update::Capabilities(id, keys) => {
                self.controls.insert(id, keys);
            }
            Update::Volumes(v) => self.volumes = backend::by_room(&self.rooms, v),
            Update::VolumeChanged(v) => {
                for (id, change) in backend::by_room(&self.rooms, v) {
                    let vol = self.volumes.entry(id).or_default();
                    if change.level.is_some() || change.text.is_some() {
                        vol.level = change.level;
                        vol.text = change.text;
                    }
                    if change.muted.is_some() {
                        vol.muted = change.muted;
                    }
                }
            }
            Update::Setup | Update::SetupError(_) => self.notify("Choose a controller in Roomie."),
            Update::Offline { .. } => {
                self.online = false;
                self.volumes.clear();
            }
            Update::Failed { reason, .. } | Update::Notice(reason) => self.notify(reason),
            Update::Dropped { reason, .. } => self.notify(reason),
            _ => (),
        }
    }

    fn selected(&self) -> Option<&Room> {
        self.rooms.iter().find(|r| r.id == self.room)
    }
    fn activity(&self) -> Option<&str> {
        self.selected()?.current.as_deref()
    }
    fn keys(&self) -> Option<&Controls> {
        self.controls.get(self.activity()?)
    }

    // Menu items for Start and Off name their room explicitly. Transport
    // actions always belong to the current selection, including MPRIS.
    fn command(&self, msg: &Value) -> Option<Command> {
        if !self.online {
            return None;
        }
        let room = self
            .rooms
            .iter()
            .find(|r| Some(r.id.as_str()) == msg["room"].as_str())?;
        match msg["op"].as_str()? {
            "start" => {
                let id = msg["activity"].as_str()?;
                (room.current.as_deref() != Some(id) && room.activities.iter().any(|a| a.id == id))
                    .then(|| Command::Start(id.into()))
            }
            "off" if room.current.is_some() => {
                Some(Command::Press(room.id.clone(), "ActivityOff".into()))
            }
            "press" if self.room == room.id => {
                let button = msg["button"].as_str()?;
                let keys = self.keys()?;
                (keys.buttons.contains(button) && button != "ActivityOff")
                    .then(|| Command::Press(room.id.clone(), keys.resolve(button).into()))
            }
            _ => None,
        }
    }

    fn action(&mut self, msg: Value, player: &Player) -> Result<Option<Command>> {
        let room = msg["room"].as_str().unwrap_or_default();
        let valid = self.rooms.iter().any(|r| r.id == room);
        match msg["op"].as_str() {
            Some("select") if valid => {
                self.room = room.into();
                select_room(room)?;
                return Ok(None);
            }
            Some("pin") if valid => {
                if !self.prefs.pinned.remove(room) {
                    self.prefs.pinned.insert(room.into());
                }
            }
            Some("setting") if msg["value"].is_boolean() => {
                let value = msg["value"] == true;
                match msg["name"].as_str() {
                    Some("background") => self.prefs.background = value,
                    Some("scroll") => self.prefs.scroll = value,
                    Some("mpris") => self.prefs.mpris = value,
                    Some("autostart") => self.prefs.autostart = value,
                    _ => return Ok(None),
                }
            }
            Some("seek") if self.online && self.room == room => {
                if let Some(seconds) = msg["seconds"].as_u64() {
                    player.seek(seconds)
                }
                return Ok(None);
            }
            _ => return Ok(self.command(&msg)),
        }
        save("tray.json", &serde_json::to_vec(&self.prefs)?)?;
        Ok(None)
    }

    fn snapshot(&self, open: bool, s: &Snapshot) -> Value {
        let rooms:Vec<_>=self.rooms.iter().map(|r|json!({
            "id":r.id,"name":r.name,"pinned":self.prefs.pinned.contains(&r.id),"activity":r.current,
            "activities":r.activities.iter().map(|a|json!({"id":a.id,"name":a.name})).collect::<Vec<_>>()
        })).collect();
        let buttons: BTreeSet<_> = self
            .keys()
            .into_iter()
            .flat_map(|k| k.buttons.iter())
            .collect();
        let v = self.volumes.get(&self.room);
        let notice = self
            .notice
            .as_ref()
            .filter(|(when, _)| when.elapsed() < Duration::from_secs(5))
            .map_or("", |(_, s)| s);
        let media = (self.online
            && s.phase == Phase::Connected
            && (s.playing
                || s.live
                || !s.title.is_empty()
                || !s.series.is_empty()
                || !s.artist.is_empty()
                || s.duration.is_some()
                || s.position.is_some()
                || s.artwork.is_some()))
        .then(|| {
            json!({
                "app":s.app,"title":s.title,"series":s.series,"artist":s.artist,"season":s.season,
                "episode":s.episode,"playing":s.playing,"position":s.position,"duration":s.duration,
                "can_seek":s.can_seek&&!s.live,"live":s.live
            })
        });
        json!({"rooms":rooms,"room":self.room,"online":self.online,"window_open":open,
            "buttons":buttons,"settings":self.prefs,"notice":notice,"media":media,
            "volume":v.and_then(|v|v.level).map(|v|v.round() as i64),
            "volume_text":v.and_then(|v|v.text.as_deref()).unwrap_or(""),"muted":v.and_then(|v|v.muted)})
    }
}

pub fn run() {
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(msg) = serde_json::from_str::<Value>(&line)
                && tx.send((Instant::now(), msg)).is_err()
            {
                break;
            }
        }
    });
    let mut state = State {
        prefs: read("tray.json")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default(),
        ..Default::default()
    };
    let mut connection = None;
    let mut host = None;
    let mut selection = None;
    let mut marker = None;
    let mut media_enabled = false;
    let mut open = false;
    let mut next = Instant::now();
    let mut last = Value::Null;
    let mut artwork: Option<Arc<Vec<u8>>> = None;
    let mut player = Player::new();
    loop {
        if Instant::now() >= next {
            next = Instant::now() + Duration::from_millis(500);
            open = instance::window_open();
            let current = backend::configured()
                .ok()
                .filter(|_| open || state.prefs.background);
            if host != current {
                state.online = false;
                state.rooms.clear();
                state.controls.clear();
                state.volumes.clear();
                connection = current.as_ref().map(|_| backend::connect());
                host = current;
                selection = None;
            }
            let selected = selected_room();
            if selection != selected {
                if let Some(id) = &selected
                    && (state.rooms.is_empty() || state.rooms.iter().any(|r| r.id == *id))
                {
                    state.room.clone_from(id);
                }
                selection = selected;
            }
            media_enabled = backend::config_path()
                .ok()
                .and_then(|path| {
                    crate::apple_tv_preferences::Preferences::read(
                        &path.with_file_name("apple-tv.json"),
                    )
                    .ok()
                })
                .is_some_and(|prefs| !prefs.disabled);
            let changed = read("pairing-change");
            if marker != changed {
                player.select(None);
                marker = changed;
            }
        }
        if let Some((_, updates)) = &connection {
            while let Ok(update) = updates.try_recv() {
                state.update(update);
            }
        }
        player.select(
            host.as_deref()
                .zip(state.activity())
                .filter(|_| state.online && media_enabled),
        );
        let s = player.snapshot();
        let snapshot = state.snapshot(open, &s);
        let changed = match (&s.artwork, &artwork) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        if last != snapshot || changed {
            last = snapshot.clone();
            let mut output = snapshot;
            if changed && output["media"].is_object() {
                output["media"]["artwork"] =
                    json!(s.artwork.as_ref().map(|a| STANDARD.encode(a.as_slice())));
            }
            artwork = s.artwork;
            if writeln!(io::stdout().lock(), "{output}").is_err() {
                return;
            }
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Ok((at, msg)) if at.elapsed() < Duration::from_secs(1) => {
                match state.action(msg, &player) {
                    Ok(Some(command)) => {
                        if let Some((commands, _)) = &connection
                            && !commands.try_send(command)
                        {
                            state.notify("Controller busy. Try again.")
                        }
                    }
                    Err(_) => state.notify("Could not save preferences."),
                    _ => (),
                }
                next = Instant::now();
            }
            _ => (),
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/bridge.rs"]
mod tests;
