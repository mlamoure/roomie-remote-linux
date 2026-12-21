// A single worker keeps blocking HTTP off the window thread and serializes key presses.
use anyhow::{Context, Result};
use async_channel::{Receiver, Sender};
use roomie_linux::{Client, Controls, Room};
use std::{
    collections::HashSet,
    env, fs,
    path::PathBuf,
    time::{Duration, Instant},
};

pub enum Command {
    Discover,
    Connect(String),
    Start(String),
    Press(String, String),
    Refresh,
}
pub enum Update {
    Setup(String),
    Discovered(Vec<(String, usize)>),
    Controller(String),
    SetupError(String),
    Rooms(Vec<Room>),
    Capabilities(String, Controls),
    Error(String),
    Notice(String),
}

pub(crate) fn config_path() -> Result<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .context("Set ROOMIE_HOST to the primary controller hostname")?;
    Ok(base.join("roomie-linux/controller"))
}

fn configured() -> Result<String> {
    if let Ok(host) = env::var("ROOMIE_HOST") {
        return Ok(host);
    }
    Ok(fs::read_to_string(config_path()?)
        .context("Choose a controller in the app first")?
        .trim()
        .to_owned())
}

fn save(host: &str) -> Result<()> {
    let path = config_path()?;
    fs::create_dir_all(path.parent().context("Invalid configuration path")?)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, format!("{host}\n"))?;
    fs::rename(tmp, path).context("Could not save the controller")
}

fn publish(client: &Client, rooms: Vec<Room>, tx: &Sender<Update>, seen: &mut HashSet<String>) {
    let current: HashSet<_> = rooms.iter().filter_map(|r| r.current.clone()).collect();
    tx.send_blocking(Update::Rooms(rooms)).ok();
    seen.retain(|id| current.contains(id));
    for id in current.difference(seen).cloned().collect::<Vec<_>>() {
        match client.capabilities(&id) {
            Ok(keys) => {
                seen.insert(id.clone());
                tx.send_blocking(Update::Capabilities(id, keys)).ok();
            }
            Err(e) => {
                tx.send_blocking(Update::Notice(format!("Button lookup failed: {e}")))
                    .ok();
            }
        }
    }
}
fn scan(tx: Sender<Update>) {
    // Manual connection stays available even when multicast is blocked.
    std::thread::spawn(move || {
        let results = roomie_linux::discovery::discover().unwrap_or_default();
        tx.send_blocking(Update::Discovered(results)).ok();
    });
}

fn worker(rx: Receiver<Command>, tx: Sender<Update>) {
    let mut seen = HashSet::new();
    let mut active = None;
    let mut next = Instant::now();
    let mut online = false;
    let mut initial = configured().ok().filter(|s| !s.is_empty());
    if initial.is_none() {
        tx.send_blocking(Update::Setup(
            "Looking for controllers on this network…".into(),
        ))
        .ok();
        scan(tx.clone());
    }
    while !rx.is_closed() {
        let startup = initial.is_some();
        let action = initial
            .take()
            .map(Command::Connect)
            .or_else(|| rx.try_recv().ok());
        let mut poll = Instant::now() >= next;
        match action {
            Some(Command::Discover) => {
                scan(tx.clone());
                continue;
            }
            Some(Command::Connect(host)) => {
                let address = host.trim();
                let connected = Client::new(address).and_then(|client| {
                    let rooms = client.rooms()?;
                    if !startup {
                        save(address)?;
                    }
                    Ok((client, rooms))
                });
                match connected {
                    Ok((client, rooms)) => {
                        seen.clear();
                        tx.send_blocking(Update::Controller(address.to_owned()))
                            .ok();
                        publish(&client, rooms, &tx, &mut seen);
                        active = Some(client);
                        online = true;
                        next = Instant::now() + Duration::from_secs(3);
                    }
                    Err(e) => {
                        if startup {
                            tx.send_blocking(Update::Setup(
                                "Saved controller unavailable. Searching…".into(),
                            ))
                            .ok();
                            scan(tx.clone());
                        }
                        tx.send_blocking(Update::SetupError(e.to_string())).ok();
                    }
                }
                continue;
            }
            Some(Command::Refresh) => {
                poll = true;
                seen.clear();
            }
            command => {
                if let (Some(client), true, Some(cmd)) = (&active, online, command) {
                    let result = match cmd {
                        Command::Start(id) => {
                            poll = true;
                            client.start(&id)
                        }
                        Command::Press(room, button) => {
                            poll |= button == "ActivityOff";
                            client.press(&room, &button)
                        }
                        _ => unreachable!(),
                    };
                    if let Err(e) = result {
                        tx.send_blocking(Update::Notice(format!("Command failed: {e}")))
                            .ok();
                        poll = true;
                    }
                } else if !poll || active.is_none() {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        if poll && let Some(client) = &active {
            match client.rooms() {
                Ok(rooms) => {
                    publish(client, rooms, &tx, &mut seen);
                    online = true;
                }
                Err(e) => {
                    tx.send_blocking(Update::Error(e.to_string())).ok();
                    online = false;
                    seen.clear();
                }
            }
            next = Instant::now() + Duration::from_secs(if online { 3 } else { 5 });
        }
    }
}

pub fn connect() -> (Sender<Command>, Receiver<Update>) {
    let (commands, rx) = async_channel::bounded(4);
    let (tx, updates) = async_channel::unbounded();
    std::thread::spawn(move || worker(rx, tx));
    (commands, updates)
}

/// Verify the installed client's read path without dispatching any AV command.
pub fn check() -> Result<()> {
    let client = Client::new(&configured()?)?;
    let rooms = client.rooms()?;
    let mut count = 0;
    for room in &rooms {
        for activity in &room.activities {
            client.capabilities(&activity.id)?;
            count += 1;
        }
    }
    println!(
        "Connected. {} rooms, {count} activities checked.",
        rooms.len()
    );
    Ok(())
}
