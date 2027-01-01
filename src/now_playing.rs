// Optional Apple TV Now Playing. One worker resolves the player through the Roomie controller and
// runs the packaged pyatv helper for it, so neither ever delays the window or a key press.
use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use roomie_linux::{AppleTvTarget, Client};
use serde::{Deserialize, Deserializer};
use serde_json::json;

/// Where the Flatpak installs the helper. ROOMIE_ATV_HELPER names another one (an absolute path).
const HELPER: &str = "/app/bin/roomie-atv";
const MAX_ARTWORK: usize = 2 * 1024 * 1024;
/// One event: the largest artwork in base64, and its text.
const MAX_LINE: usize = 3 * 1024 * 1024;
const MAX_KEY: usize = 512;
/// Wait before asking the controller, or starting a helper that ended, again.
const RETRY: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(60);
/// How long a helper may take to disconnect before it is killed.
const GRACE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Nothing to offer: no Apple TV in this activity, no helper, or not known yet.
    #[default]
    Hidden,
    Available,
    Pairing,
    Pin,
    Connected,
    Error,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub phase: Phase,
    pub device: String,
    pub device_key: String,
    pub message: String,
    pub app: String,
    pub title: String,
    pub series: String,
    pub artist: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub playing: bool,
    pub live: bool,
    pub position: Option<u64>,
    pub duration: Option<u64>,
    pub can_seek: bool,
    pub artwork: Option<Arc<Vec<u8>>>,
}

type Resolve = Box<dyn Fn(&str, &str) -> Result<Option<AppleTvTarget>> + Send>;

/// The window's end. Every call returns at once.
pub struct Player {
    tx: Sender<Message>,
    state: Arc<Mutex<State>>,
    target: Option<(String, String)>,
    generation: u64,
}

impl Player {
    pub fn new() -> Self {
        Self::with(
            installed_helper(),
            Box::new(|host, activity| Client::new(host)?.apple_tv_target(activity)),
        )
    }

    /// Without a helper there is no worker either: nothing is asked and the phase stays Hidden.
    fn with(helper: Option<PathBuf>, resolve: Resolve) -> Self {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::new()));
        if let Some(helper) = helper {
            let mut worker = Worker {
                helper,
                resolve,
                state: state.clone(),
                tx: tx.clone(),
                rx,
                session: 0,
            };
            thread::spawn(move || worker.run());
        }
        Self {
            tx,
            state,
            target: None,
            generation: 0,
        }
    }

    /// Follows the player of (controller host, current activity); None when there is none to
    /// follow. Repeating the same target changes nothing.
    pub fn select(&mut self, target: Option<(&str, &str)>) {
        let target = target.map(|(host, activity)| (host.to_owned(), activity.to_owned()));
        if target == self.target {
            return;
        }
        self.generation += 1;
        // Cleared here, not by the worker: the old player's media must be gone at once, and
        // whatever its helper still reports carries an old generation.
        *lock(&self.state) = State {
            generation: self.generation,
            ..State::new()
        };
        self.target.clone_from(&target);
        self.send(Message::Select(target.map(|(host, activity)| Selection {
            generation: self.generation,
            host,
            activity,
        })));
    }

    /// What to show now. The position advances by itself while playing.
    pub fn snapshot(&self) -> Snapshot {
        let state = lock(&self.state);
        Snapshot {
            position: state.position(),
            ..state.snapshot.clone()
        }
    }

    pub fn pair(&self) {
        self.request(Request::Pair);
    }

    pub fn pin(&self, pin: &str) {
        if pin.len() == 4 && pin.bytes().all(|digit| digit.is_ascii_digit()) {
            self.request(Request::Pin(pin.to_owned()));
        }
    }

    pub fn cancel(&self) {
        self.request(Request::Cancel);
    }

    /// Disconnects and removes the saved pairing.
    pub fn forget(&self) {
        self.request(Request::Forget);
    }

    pub fn seek(&self, seconds: u64) {
        let state = lock(&self.state);
        let snapshot = &state.snapshot;
        if snapshot.phase == Phase::Connected && snapshot.can_seek {
            let seconds = snapshot.duration.map_or(seconds, |end| seconds.min(end));
            self.request(Request::Seek(seconds));
        }
    }

    fn request(&self, request: Request) {
        self.send(Message::Request(self.generation, request));
    }

    fn send(&self, message: Message) {
        // Nobody listens when there is no helper.
        self.tx.send(message).ok();
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // If the process ends before the worker is done, the helper's stdin closes with it and
        // the helper leaves by itself.
        self.send(Message::Quit);
    }
}

fn installed_helper() -> Option<PathBuf> {
    let path = env::var_os("ROOMIE_ATV_HELPER").map_or_else(|| HELPER.into(), PathBuf::from);
    (path.is_absolute() && path.is_file()).then_some(path)
}

struct State {
    /// The selection the snapshot belongs to. Anything reported for another one is stale.
    generation: u64,
    snapshot: Snapshot,
    /// When the snapshot's position was true.
    since: Instant,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn new() -> Self {
        Self {
            generation: 0,
            snapshot: Snapshot::default(),
            since: Instant::now(),
        }
    }

    fn position(&self) -> Option<u64> {
        let Snapshot {
            playing, duration, ..
        } = self.snapshot;
        let mut position = self.snapshot.position?;
        if playing {
            position = position.saturating_add(self.since.elapsed().as_secs());
        }
        Some(duration.map_or(position, |end| position.min(end)))
    }

    fn apply(&mut self, device: &str, event: Event) {
        let mut next = Snapshot {
            phase: event.phase,
            device_key: self.snapshot.device_key.clone(),
            device: device.to_owned(),
            message: event.message.unwrap_or_default(),
            ..Snapshot::default()
        };
        let mut since = Instant::now();
        if event.phase == Phase::Connected {
            let old = &self.snapshot;
            next.app = event.app.unwrap_or_default();
            next.title = event.title.unwrap_or_default();
            next.series = event.series.unwrap_or_default();
            next.artist = event.artist.unwrap_or_default();
            next.season = event.season;
            next.episode = event.episode;
            next.playing = event.playing.unwrap_or_default();
            next.live = event.live.unwrap_or_default();
            next.position = event.position;
            next.duration = event.duration.filter(|&seconds| seconds > 0);
            next.can_seek = event.can_seek.unwrap_or_default();
            next.artwork = match event.artwork {
                Some(artwork) => artwork.as_deref().and_then(decode_artwork),
                // Not mentioned: unchanged. Empty unless it was connected before.
                None => old.artwork.clone(),
            };
            // Reports are in whole seconds. Keep counting over a difference that is only
            // rounding, or the clock would now and then step back.
            if old.playing
                && next.playing
                && old.title == next.title
                && let (Some(shown), Some(reported)) = (self.position(), next.position)
                && shown.abs_diff(reported) <= 1
            {
                next.position = old.position;
                since = self.since;
            }
        }
        self.snapshot = next;
        self.since = since;
    }

    /// The helper ended by itself. One that never reported anything stays out of sight, and an
    /// error it reported says more than this one.
    fn stopped(&mut self) {
        if !matches!(self.snapshot.phase, Phase::Hidden | Phase::Error) {
            self.snapshot = Snapshot {
                phase: Phase::Error,
                device: std::mem::take(&mut self.snapshot.device),
                device_key: self.snapshot.device_key.clone(),
                message: "The Apple TV connection stopped. Trying again…".into(),
                ..Snapshot::default()
            };
        }
    }
}

/// One line from the helper. Everything but the phase may be missing or null.
#[derive(Deserialize)]
struct Event {
    phase: Phase,
    message: Option<String>,
    app: Option<String>,
    title: Option<String>,
    series: Option<String>,
    artist: Option<String>,
    season: Option<u32>,
    episode: Option<u32>,
    playing: Option<bool>,
    live: Option<bool>,
    position: Option<u64>,
    duration: Option<u64>,
    can_seek: Option<bool>,
    /// None when missing (keep the last one), Some(None) when null (there is none).
    #[serde(default, deserialize_with = "present")]
    artwork: Option<Option<String>>,
}

fn present<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(value).map(Some)
}

fn decode_artwork(encoded: &str) -> Option<Arc<Vec<u8>>> {
    if encoded.len() > MAX_ARTWORK.div_ceil(3) * 4 {
        return None;
    }
    let bytes = STANDARD.decode(encoded).ok()?;
    let image = bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(b"\xff\xd8\xff");
    (image && bytes.len() <= MAX_ARTWORK).then(|| Arc::new(bytes))
}

/// Applies the helper's events until it closes its output or writes an endless line.
/// Lines that are not a known event are skipped.
fn read_events(output: impl Read, state: &Mutex<State>, generation: u64, device: &str) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        line.clear();
        let limit = MAX_LINE as u64 + 1;
        match output.by_ref().take(limit).read_until(b'\n', &mut line) {
            Ok(1..=MAX_LINE) => {}
            _ => return,
        }
        let Ok(event) = serde_json::from_slice(&line) else {
            continue;
        };
        let mut state = lock(state);
        if state.generation == generation {
            state.apply(device, event);
        }
    }
}

/// The name a pairing is saved under: this controller and this device, in printable ASCII.
/// None when it would be too long for the helper.
fn pairing_key(host: &str, device: &str) -> Option<String> {
    let host = host.trim().to_ascii_lowercase();
    // The same controller with and without the default port is one controller.
    let host = host.strip_suffix(":47147").unwrap_or(&host);
    let mut key = String::new();
    for (separator, part) in [("", host.trim_matches(['[', ']'])), ("/", device)] {
        key.push_str(separator);
        for byte in part.bytes() {
            if byte.is_ascii_alphanumeric() || b".-_:".contains(&byte) {
                key.push(char::from(byte));
            } else {
                key.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    (key.len() <= MAX_KEY).then_some(key)
}

// No Debug on these: a request can hold a PIN.
enum Request {
    Pair,
    Pin(String),
    Cancel,
    Forget,
    Seek(u64),
}

impl Request {
    fn write(&self, helper: &mut ChildStdin) -> std::io::Result<()> {
        let request = match self {
            Self::Pair => json!({ "cmd": "pair" }),
            Self::Pin(pin) => json!({ "cmd": "pin", "pin": pin }),
            Self::Cancel => json!({ "cmd": "cancel" }),
            Self::Forget => json!({ "cmd": "forget" }),
            Self::Seek(seconds) => json!({ "cmd": "seek", "seconds": seconds }),
        };
        helper.write_all(format!("{request}\n").as_bytes())
    }
}

struct Selection {
    generation: u64,
    host: String,
    activity: String,
}

enum Message {
    Select(Option<Selection>),
    /// A request, and the selection it was made for.
    Request(u64, Request),
    /// The helper of this session closed its output.
    Ended(u64),
    Quit,
}

struct Worker {
    helper: PathBuf,
    resolve: Resolve,
    state: Arc<Mutex<State>>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    session: u64,
}

impl Worker {
    fn run(&mut self) {
        let mut next = self.next();
        loop {
            next = match next {
                Message::Quit => return,
                Message::Select(Some(selection)) => self.follow(&selection),
                _ => self.next(),
            };
        }
    }

    fn next(&self) -> Message {
        self.rx.recv().unwrap_or(Message::Quit)
    }

    /// Runs the helper for one selection, again after a failure. Returns the message that ended
    /// the selection (a Select or Quit).
    fn follow(&mut self, selection: &Selection) -> Message {
        let mut delay = RETRY;
        let mut request = None;
        // Skips a selection that was replaced while the worker was busy.
        while lock(&self.state).generation == selection.generation {
            let started = Instant::now();
            // Resolved again for every start: the player's address may have changed.
            match (self.resolve)(&selection.host, &selection.activity) {
                Ok(Some(target)) => {
                    if let Some(message) = self.serve(selection, &target, request) {
                        return message;
                    }
                }
                Ok(None) => {
                    let mut state = lock(&self.state);
                    if state.generation == selection.generation {
                        state.snapshot = Snapshot::default();
                    }
                    break;
                }
                // The remote itself reports an unreachable controller.
                Err(_) => {}
            }
            if started.elapsed() >= RETRY_MAX {
                delay = RETRY;
            }
            // A request that could not be delivered is dropped: pairing must not start by
            // itself later.
            request = match self.pause(selection.generation, delay) {
                None => None,
                Some(Message::Request(_, request)) => Some(request),
                Some(message) => return message,
            };
            delay = (delay * 2).min(RETRY_MAX);
        }
        loop {
            let message = self.next();
            if matches!(message, Message::Select(_) | Message::Quit) {
                return message;
            }
        }
    }

    /// Waits before the next try. A Select, a Quit, or a request worth trying at once (pair or
    /// forget) cuts it short.
    fn pause(&self, generation: u64, delay: Duration) -> Option<Message> {
        let until = Instant::now() + delay;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(message @ (Message::Select(_) | Message::Quit)) => return Some(message),
                Ok(Message::Request(made_for, request @ (Request::Pair | Request::Forget)))
                    if made_for == generation =>
                {
                    return Some(Message::Request(made_for, request));
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => return Some(Message::Quit),
            }
        }
    }

    /// Runs one helper. Returns the message that ended the selection, or None when the helper
    /// could not start or ended by itself.
    fn serve(
        &mut self,
        selection: &Selection,
        target: &AppleTvTarget,
        request: Option<Request>,
    ) -> Option<Message> {
        let generation = selection.generation;
        let key = pairing_key(&selection.host, &target.id)?;
        {
            let mut state = lock(&self.state);
            if state.generation != generation {
                return None;
            }
            state.snapshot.device_key.clone_from(&key);
        }
        let mut child = Command::new(&self.helper)
            .arg(target.address.to_string())
            .arg(key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Library output could hold pairing data.
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let (mut input, output) = child.stdin.take().zip(child.stdout.take())?;
        self.session += 1;
        let session = self.session;
        let (state, tx, device) = (self.state.clone(), self.tx.clone(), target.name.clone());
        thread::spawn(move || {
            read_events(output, &state, generation, &device);
            tx.send(Message::Ended(session)).ok();
        });

        // A failed write means the helper is gone: Ended follows.
        if let Some(request) = request {
            request.write(&mut input).ok();
        }
        let ended_by = loop {
            match self.next() {
                Message::Request(made_for, request) if made_for == generation => {
                    request.write(&mut input).ok();
                }
                Message::Ended(ended) if ended == session => break None,
                message @ (Message::Select(_) | Message::Quit) => break Some(message),
                Message::Request(..) | Message::Ended(_) => {}
            }
        };
        if ended_by.is_none() {
            let mut state = lock(&self.state);
            if state.generation == generation {
                state.stopped();
            }
        }
        // Before the next helper starts: the two could be for the same player, and this one may
        // still be removing its pairing.
        finish(child, input);
        ended_by
    }
}

/// Closes the helper's input, which tells it to disconnect, and reaps it.
fn finish(mut child: Child, input: ChildStdin) {
    drop(input);
    let until = Instant::now() + GRACE;
    while Instant::now() < until {
        match child.try_wait() {
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            _ => return,
        }
    }
    child.kill().ok();
    child.wait().ok();
}

#[cfg(test)]
#[path = "../tests/unit/now_playing.rs"]
mod tests;
