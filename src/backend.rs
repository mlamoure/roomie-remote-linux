// A single worker keeps blocking HTTP off the window thread and serializes key presses.
use anyhow::{Context, Result};
use async_channel::{Receiver, Sender};
use roomie_linux::{Client, Controls, Room, RoomVolume};
use std::{
    collections::{HashSet, VecDeque},
    env, fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

pub enum Command {
    Discover,
    Connect(String),
    Start(String),
    Press(String, String),
    /// One auto-repeat tap while a key is held. Dropped rather than queued
    /// when anything else is waiting or was in flight, so holds never backlog.
    Repeat(String, String),
    /// A key held down past a tap: the controller holds the button (room, button) until
    /// `Release`, and lets go by itself after HOLD_LIMIT.
    Hold(String, String),
    /// Lets go of the button the last `Hold` holds. Never dropped as stale: it waits its turn
    /// behind that Hold, and does nothing when the Hold was not sent.
    Release,
    Refresh,
}
pub use roomie_linux::discovery::Found;

pub enum Update {
    /// No saved controller, or the saved address is not valid: show the setup page.
    Setup,
    /// Every controller verified so far in this scan; sent again as more answer.
    Discovered(Vec<Found>),
    DiscoveryDone,
    Controller(String),
    SetupError(String),
    Rooms(Vec<Room>),
    Capabilities(String, Controls),
    /// Every room's volume as the controller reports it now. Empty when it reports none (an
    /// older Roomie): the remote then looks as it always did.
    Volumes(Vec<RoomVolume>),
    /// The rooms whose volume the event stream just reported.
    VolumeChanged(Vec<RoomVolume>),
    /// A poll failed (`error` is the root cause, short enough to show); the worker tries again
    /// after `retry_in` (or on Refresh).
    Offline {
        error: String,
        retry_in: Duration,
    },
    /// The controller accepted a Press, Repeat or Hold (`room` is the room id).
    Sent {
        room: String,
        button: String,
    },
    /// A Start or Press failed: `what` is the activity id or button name, `reason` a sentence
    /// for the user. `not_sent`: certainly not acted on; otherwise the controller may have.
    Failed {
        what: String,
        reason: String,
        not_sent: bool,
    },
    /// Presses dropped instead of sent late (they waited too long, or the controller is
    /// offline): reported once per batch, with the reason.
    Dropped {
        count: usize,
        reason: &'static str,
    },
    Notice(String),
}

pub(crate) fn config_path() -> Result<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .context("Set ROOMIE_HOST to the primary controller hostname")?;
    Ok(base.join("roomie-linux/controller"))
}

pub(crate) fn configured() -> Result<String> {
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
/// Starts a scan unless one is running: two at once would send alternating lists. The running
/// scan's results answer the new request too.
fn scan(tx: Sender<Update>, scanning: &Arc<AtomicBool>) {
    if scanning.swap(true, Ordering::SeqCst) {
        return;
    }
    let scanning = scanning.clone();
    // Manual connection stays available even when multicast is blocked.
    std::thread::spawn(move || {
        let mut found = Vec::new();
        // A failed scan reports what it found so far; manual entry still works.
        roomie_linux::discovery::stream(|controller| {
            found.push(controller);
            tx.send_blocking(Update::Discovered(found.clone())).ok();
        })
        .ok();
        scanning.store(false, Ordering::SeqCst);
        tx.send_blocking(Update::DiscoveryDone).ok();
    });
}

/// The longest a button stays held, on screen and on the controller (`hold_ms`): the last safety
/// net against a release that never arrives.
pub const HOLD_LIMIT: Duration = Duration::from_secs(8);
/// A command waits at most this long behind a slow request; an older one is dropped, never
/// sent late.
const MAX_WAIT: Duration = Duration::from_secs(2);
/// At most this many presses and starts wait behind a request in flight.
const QUEUE: usize = 4;
const OFFLINE: &str = "The controller is offline.";
const STALE: &str = "They waited too long.";
const CHANGED: &str = "Another controller was chosen.";

/// The window's end of the command channel: stamps each command so the worker can tell its age.
#[derive(Clone)]
pub struct Commands(Sender<(Command, Instant)>);

impl Commands {
    /// Queues `command`; false when QUEUE commands already wait. A Release always queues: a
    /// full queue must never leave a button held.
    pub fn try_send(&self, command: Command) -> bool {
        if !matches!(command, Command::Release) && self.0.len() >= QUEUE {
            return false;
        }
        self.0.try_send((command, Instant::now())).is_ok()
    }
}

/// A command that operates equipment (and so may be dropped rather than sent late).
fn operates(command: &Command) -> bool {
    matches!(
        command,
        Command::Start(_) | Command::Press(..) | Command::Repeat(..) | Command::Hold(..)
    )
}

/// Drops a command that will not be sent. A Start is reported by itself (the window's Starting
/// state ends at once); presses are counted into one report; repeats go silently.
fn reject(command: Command, reason: &str, tx: &Sender<Update>, presses: &mut usize) {
    match command {
        Command::Start(what) => {
            tx.send_blocking(Update::Failed {
                what,
                reason: reason.to_owned(),
                not_sent: true,
            })
            .ok();
        }
        Command::Press(..) | Command::Hold(..) => *presses += 1,
        _ => {}
    }
}

/// Whether the controller reports volume. Asked again at every connect and reconnect, so a Roomie
/// that was upgraded in the meantime is picked up without restarting this app.
#[derive(PartialEq)]
enum Feedback {
    Unknown,
    Offered,
    Absent,
}

/// After a volume key, the level is read again this soon instead of at the next poll.
const VOLUME_SETTLE: Duration = Duration::from_millis(350);
const EVENTS_RETRY: Duration = Duration::from_secs(2);
const EVENTS_RETRY_MAX: Duration = Duration::from_secs(60);

/// The worker's side of volume feedback, for the connection it has now.
struct VolumeFeed {
    feedback: Feedback,
    /// The last state request got no answer. One is forgiven; a second in a row ends the asking.
    missed: bool,
    /// Moves on when the connection, or its volume feedback, is over: that ends the thread
    /// following its event stream.
    epoch: Arc<AtomicU64>,
    /// When to read the level again after a volume key.
    due: Option<Instant>,
}

impl VolumeFeed {
    fn new() -> Self {
        Self {
            feedback: Feedback::Unknown,
            missed: false,
            epoch: Arc::new(AtomicU64::new(0)),
            due: None,
        }
    }

    /// The connection is over (another controller, or this one went offline). The next one is
    /// asked afresh: it may be a newer Roomie by then.
    fn reset(&mut self) {
        self.feedback = Feedback::Unknown;
        self.missed = false;
        self.due = None;
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }

    /// A key was sent: after a volume key the level is read again soon, not at the next poll.
    fn sent(&mut self, button: &str) {
        if self.feedback == Feedback::Offered && button.starts_with("Volume") {
            self.due = Some(Instant::now() + VOLUME_SETTLE);
        }
    }

    /// Whether that reading is due now (asked once per reading).
    fn is_due(&mut self) -> bool {
        self.due.take_if(|due| Instant::now() >= *due).is_some()
    }

    /// Reads every room's volume and passes it on. The first answer on a connection also starts
    /// following the event stream, which reports a change sooner than the next poll does.
    fn report(&mut self, client: &Client, tx: &Sender<Update>) {
        if self.feedback == Feedback::Absent {
            return;
        }
        match client.volumes() {
            Ok(Some(volumes)) => {
                self.missed = false;
                if self.feedback == Feedback::Unknown {
                    self.feedback = Feedback::Offered;
                    follow(client, tx.clone(), self.epoch.clone());
                }
                tx.send_blocking(Update::Volumes(volumes)).ok();
            }
            // A controller that has answered before is forgiven one answer that did not come.
            Err(_) if self.feedback == Feedback::Offered && !self.missed => self.missed = true,
            // No volume on this controller. Answers that do not come count the same: the room
            // list just answered, so it is this request that hangs, and asking again with every
            // poll would hold up key presses. The stream ends with it, so no level is left on
            // screen with nothing to correct it. The next connection asks afresh.
            Ok(None) | Err(_) => {
                self.feedback = Feedback::Absent;
                self.due = None;
                self.epoch.fetch_add(1, Ordering::SeqCst);
                tx.send_blocking(Update::Volumes(Vec::new())).ok();
            }
        }
    }
}

/// Follows the controller's event stream on its own thread, so it never delays a key press,
/// until `epoch` moves on (another controller, or this one went offline). The stream only
/// brings volume changes sooner: the poll stays the source of truth, so a stream that says
/// nothing, or nothing this version understands, costs nothing. `ROOMIE_EVENTS=off` leaves the
/// stream closed.
fn follow(client: &Client, tx: Sender<Update>, epoch: Arc<AtomicU64>) {
    if env::var("ROOMIE_EVENTS").is_ok_and(|value| value == "off") {
        return;
    }
    let Ok(source) = client.event_source() else {
        return;
    };
    let mine = epoch.load(Ordering::SeqCst);
    std::thread::spawn(move || {
        let current = || epoch.load(Ordering::SeqCst) == mine;
        let mut wait = EVENTS_RETRY;
        while current() {
            match source.open() {
                Ok(Some(mut events)) => {
                    while let Ok(volumes) = events.wait() {
                        if !current() {
                            return;
                        }
                        wait = EVENTS_RETRY;
                        if !volumes.is_empty()
                            && tx.send_blocking(Update::VolumeChanged(volumes)).is_err()
                        {
                            return;
                        }
                    }
                }
                // This controller has no stream: the poll alone keeps the volume current.
                Ok(None) => return,
                Err(_) => {}
            }
            let again = Instant::now() + wait;
            while current() && Instant::now() < again {
                std::thread::sleep(Duration::from_millis(100));
            }
            wait = (wait * 2).min(EVENTS_RETRY_MAX);
        }
    });
}

const POLL: Duration = Duration::from_secs(3);
const OFFLINE_RETRY: Duration = Duration::from_secs(5);
// After a start, poll quickly so the UI's "starting" state resolves promptly.
const STARTING_POLL: Duration = Duration::from_secs(1);
const STARTING_WINDOW: Duration = Duration::from_secs(30);

fn worker(rx: Receiver<(Command, Instant)>, tx: Sender<Update>, mut initial: Option<String>) {
    let scanning = Arc::new(AtomicBool::new(false));
    let mut seen = HashSet::new();
    let mut active: Option<Client> = None;
    let mut next = Instant::now();
    let mut fast_until = Instant::now();
    let mut online = false;
    // Commands taken off the channel while the worker was busy, minus repeats.
    let mut pending: VecDeque<(Command, Instant)> = VecDeque::new();
    let mut busy = false;
    // The session of the button the controller holds for us, until its Release.
    let mut holding: Option<String> = None;
    let mut volume = VolumeFeed::new();
    if initial.is_none() {
        tx.send_blocking(Update::Setup).ok();
        scan(tx.clone(), &scanning);
    }
    while !rx.is_closed() {
        let (mut stale, mut offline) = (0, 0);
        if busy {
            // Repeats that arrived while a request was in flight are stale.
            while let Ok((command, at)) = rx.try_recv() {
                let waiting = pending.iter().filter(|(c, _)| operates(c)).count();
                match command {
                    Command::Repeat(..) => {}
                    command if operates(&command) && waiting >= QUEUE => {
                        reject(command, STALE, &tx, &mut stale);
                    }
                    command => pending.push_back((command, at)),
                }
            }
            busy = false;
        }
        let now = Instant::now();
        for (command, at) in std::mem::take(&mut pending) {
            if operates(&command) && now - at > MAX_WAIT {
                reject(command, STALE, &tx, &mut stale);
            } else {
                pending.push_back((command, at));
            }
        }
        let startup = initial.is_some();
        let mut action = initial
            .take()
            .map(Command::Connect)
            .or_else(|| pending.pop_front().map(|(command, _)| command))
            .or_else(|| match rx.try_recv() {
                Ok((command, at)) if operates(&command) && now - at > MAX_WAIT => {
                    reject(command, STALE, &tx, &mut stale);
                    None
                }
                Ok((command, _)) => Some(command),
                Err(_) => None,
            });
        // Nothing waits for the controller to come back.
        if action.as_ref().is_some_and(operates) && (!online || active.is_none()) {
            reject(action.take().unwrap(), OFFLINE, &tx, &mut offline);
        }
        for (count, reason) in [(stale, STALE), (offline, OFFLINE)] {
            if count > 0 {
                tx.send_blocking(Update::Dropped { count, reason }).ok();
            }
        }
        let mut poll = Instant::now() >= next;
        match action {
            Some(Command::Discover) => {
                scan(tx.clone(), &scanning);
                continue;
            }
            Some(Command::Connect(host)) => {
                busy = true;
                // Nothing stays held on the controller we leave.
                if let (Some(client), Some(session)) = (&active, holding.take()) {
                    client.release(&session).ok();
                }
                volume.reset();
                let mut dropped = 0;
                for (command, _) in pending.drain(..) {
                    reject(command, CHANGED, &tx, &mut dropped);
                }
                if dropped > 0 {
                    let (count, reason) = (dropped, CHANGED);
                    tx.send_blocking(Update::Dropped { count, reason }).ok();
                }
                let address = host.trim();
                let client = match Client::new(address) {
                    Ok(client) => client,
                    Err(e) => {
                        if startup {
                            tx.send_blocking(Update::Setup).ok();
                            scan(tx.clone(), &scanning);
                        }
                        tx.send_blocking(Update::SetupError(e.to_string())).ok();
                        continue;
                    }
                };
                let connected = client.rooms().and_then(|rooms| {
                    if !startup {
                        save(address)?;
                    }
                    Ok(rooms)
                });
                match connected {
                    Ok(rooms) => {
                        seen.clear();
                        tx.send_blocking(Update::Controller(address.to_owned()))
                            .ok();
                        publish(&client, rooms, &tx, &mut seen);
                        volume.report(&client, &tx);
                        active = Some(client);
                        online = true;
                        next = Instant::now() + POLL;
                    }
                    // A saved controller stays active while it is unreachable
                    // (laptops often start before the network is up).
                    Err(e) if startup => {
                        seen.clear();
                        tx.send_blocking(Update::Controller(address.to_owned()))
                            .ok();
                        tx.send_blocking(Update::Offline {
                            error: e.root_cause().to_string(),
                            retry_in: OFFLINE_RETRY,
                        })
                        .ok();
                        active = Some(client);
                        online = false;
                        next = Instant::now() + OFFLINE_RETRY;
                    }
                    Err(e) => {
                        tx.send_blocking(Update::SetupError(e.to_string())).ok();
                    }
                }
                continue;
            }
            Some(Command::Refresh) => {
                poll = true;
                seen.clear();
            }
            Some(Command::Repeat(..)) if !pending.is_empty() || !rx.is_empty() => {}
            Some(Command::Release) => {
                // Tried even when the controller looks offline: it costs nothing, and a button
                // that stays held is worse. The controller lets go at HOLD_LIMIT regardless.
                if let (Some(client), Some(session)) = (&active, holding.take()) {
                    busy = true;
                    if client.release(&session).is_err() {
                        tx.send_blocking(Update::Notice(format!(
                            "Roomie did not confirm the release. It lets go within {} seconds.",
                            HOLD_LIMIT.as_secs()
                        )))
                        .ok();
                    }
                }
            }
            command => {
                if let (Some(client), true, Some(cmd)) = (&active, online, command) {
                    busy = true;
                    let (what, result) = match cmd {
                        Command::Start(id) => {
                            poll = true;
                            fast_until = Instant::now() + STARTING_WINDOW;
                            let result = client.start(&id);
                            (id, result)
                        }
                        Command::Press(room, button) | Command::Repeat(room, button) => {
                            poll |= button == "ActivityOff";
                            let result = client.press(&room, &button);
                            if result.is_ok() {
                                volume.sent(&button);
                            }
                            if result.is_ok() {
                                tx.send_blocking(Update::Sent {
                                    room,
                                    button: button.clone(),
                                })
                                .ok();
                            }
                            (button, result)
                        }
                        Command::Hold(room, button) => {
                            // One button is held at a time.
                            if let Some(session) = holding.take() {
                                client.release(&session).ok();
                            }
                            let result = client.hold(&room, &button, HOLD_LIMIT).map(|session| {
                                holding = session;
                                tx.send_blocking(Update::Sent {
                                    room,
                                    button: button.clone(),
                                })
                                .ok();
                            });
                            (button, result)
                        }
                        _ => unreachable!(),
                    };
                    if let Err(e) = result {
                        let roomie_linux::Failure { reason, not_sent } = roomie_linux::failure(&e);
                        tx.send_blocking(Update::Failed {
                            what,
                            reason,
                            not_sent,
                        })
                        .ok();
                        poll = true;
                    }
                } else if !poll || active.is_none() {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        if !poll
            && online
            && let Some(client) = &active
            && volume.is_due()
        {
            busy = true;
            volume.report(client, &tx);
        }
        if poll && let Some(client) = &active {
            busy = true;
            volume.due = None;
            match client.rooms() {
                Ok(rooms) => {
                    publish(client, rooms, &tx, &mut seen);
                    online = true;
                    volume.report(client, &tx);
                }
                Err(e) => {
                    tx.send_blocking(Update::Offline {
                        error: e.root_cause().to_string(),
                        retry_in: OFFLINE_RETRY,
                    })
                    .ok();
                    online = false;
                    seen.clear();
                    volume.reset();
                }
            }
            let now = Instant::now();
            next = now
                + match (online, now < fast_until) {
                    (false, _) => OFFLINE_RETRY,
                    (true, true) => STARTING_POLL,
                    (true, false) => POLL,
                };
        }
    }
}

pub fn connect() -> (Commands, Receiver<Update>) {
    // Unbounded, so a Release is never refused: `Commands::try_send` keeps the limit for the rest.
    let (commands, rx) = async_channel::unbounded();
    let (tx, updates) = async_channel::unbounded();
    let initial = configured().ok().filter(|s| !s.is_empty());
    std::thread::spawn(move || worker(rx, tx, initial));
    (Commands(commands), updates)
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
    match client.volume_state()? {
        None => {
            println!("Volume feedback: not offered by this controller (a newer Roomie adds it).")
        }
        Some(body) => {
            let known = roomie_linux::volume::answer(&body)
                .unwrap_or_default()
                .iter()
                .filter(|room| room.volume.is_known())
                .count();
            if known > 0 {
                println!("Volume feedback: level or mute reported for {known} rooms.");
            } else {
                // Either no device has reported yet, or Roomie writes it in a way this version
                // does not read. The answer itself tells which, and is what to report.
                println!("Volume feedback: offered, but no level or mute was understood in:");
                println!("{body}");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/backend.rs"]
mod tests;

/// Volumes by the id of the room they belong to. The controller names the room by its id,
/// or by its name when it sends no id. Left out: a room this app does not list, and a room
/// named twice (two answers for one room say nothing certain about either).
pub fn by_room(
    available: &[Room],
    volumes: Vec<RoomVolume>,
) -> std::collections::HashMap<String, roomie_linux::Volume> {
    let mut rooms = std::collections::HashMap::new();
    let mut twice = Vec::new();
    for entry in volumes {
        let room = match (&entry.room_id, &entry.room_name) {
            (Some(id), _) => available.iter().find(|room| &room.id == id),
            (None, Some(name)) => available
                .iter()
                .find(|room| room.name.eq_ignore_ascii_case(name)),
            (None, None) => None,
        };
        if let Some(room) = room
            && rooms.insert(room.id.clone(), entry.volume).is_some()
        {
            twice.push(room.id.clone());
        }
    }
    for room in twice {
        rooms.remove(&room);
    }
    rooms
}
