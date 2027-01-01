// One window per desktop session: a second launch asks the running app to bring its window
// forward, then exits. A lock file says whether an instance runs (the kernel drops the lock when
// the process ends, however it ends); a socket beside it carries the request.
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

pub enum Launch {
    /// The only instance. The channel yields once for every later launch.
    First(Receiver<Shown>),
    /// Another instance runs and has shown its window.
    Second,
}

/// A later launch, waiting to hear that the window came forward.
pub struct Shown(mpsc::Sender<()>, pub String);

pub fn request() -> String {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--quit") => "quit".into(),
        Some("--settings") => "settings".into(),
        Some("--room") => format!("room {}", args.next().unwrap_or_default()),
        _ => "show".into(),
    }
}

pub fn window_open() -> bool {
    directory()
        .and_then(|dir| File::open(dir.join(format!("{}.lock", name()))).ok())
        .is_some_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock)))
}

impl Shown {
    /// The window came forward: the other launch can end.
    pub fn done(self) {
        self.0.send(()).ok();
    }
}

/// A later launch waits this long for the running app to show its window, then opens its own:
/// a second window beats none when the first is hung or on its way out.
const WAIT: Duration = Duration::from_secs(2);

/// Where the lock and the socket live: a directory every instance of the app in this login
/// shares. A Flatpak's XDG_RUNTIME_DIR is private to each instance; `app/<id>` in it is shared.
fn directory() -> Option<PathBuf> {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    Some(match std::env::var_os("FLATPAK_ID") {
        Some(id) => runtime.join("app").join(id),
        None => runtime,
    })
}

/// One instance per display: a window on another display cannot come forward on this one.
fn name() -> String {
    let display = ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default();
    let display: String = display
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("roomie-linux-{display}")
}

/// Decides whether this launch is the app or a request to the app that already runs. Without a
/// runtime directory, or when the lock cannot be used, every launch is its own app, as before.
pub fn claim() -> Launch {
    match directory() {
        Some(directory) => claim_in(&directory, &name(), WAIT),
        None => alone(),
    }
}

fn alone() -> Launch {
    Launch::First(async_channel::unbounded().1)
}

fn claim_in(directory: &Path, name: &str, wait: Duration) -> Launch {
    let socket = directory.join(format!("{name}.sock"));
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join(format!("{name}.lock")));
    let Ok(lock) = lock else { return alone() };
    let deadline = Instant::now() + wait;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                // A socket left by an instance that is gone: its lock is ours now.
                fs::remove_file(&socket).ok();
                let Ok(listener) = UnixListener::bind(&socket) else {
                    return alone();
                };
                let (tx, rx) = async_channel::unbounded();
                std::thread::spawn(move || listen(listener, lock, tx, wait));
                return Launch::First(rx);
            }
            Err(TryLockError::WouldBlock) => {
                if ask(&socket, deadline) {
                    return Launch::Second;
                }
            }
            Err(TryLockError::Error(_)) => return alone(),
        }
        // The other instance may still be binding its socket, or be gone by the next look.
        if Instant::now() >= deadline {
            return alone();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Answers every later launch once the window has come forward. Keeps the lock for as long as
/// it runs.
fn listen(listener: UnixListener, _lock: File, shows: Sender<Shown>, wait: Duration) {
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        stream.set_read_timeout(Some(Duration::from_secs(1))).ok();
        let mut line = String::new();
        if BufReader::new(&stream)
            .take(1024)
            .read_line(&mut line)
            .is_ok()
            && line.ends_with('\n')
            && (matches!(line.trim(), "show" | "settings" | "quit") || line.starts_with("room "))
        {
            let (shown, done) = mpsc::channel();
            if shows
                .send_blocking(Shown(shown, line.trim().to_string()))
                .is_err()
            {
                break;
            }
            // No answer when the window did not come forward: that launch then opens its own.
            if done.recv_timeout(wait).is_ok() {
                stream.write_all(b"ok\n").ok();
            }
        }
    }
}

/// Asks the running instance to show its window: true once it said it did, false when it did
/// not by `deadline`.
fn ask(socket: &Path, deadline: Instant) -> bool {
    let Ok(mut stream) = UnixStream::connect(socket) else {
        return false;
    };
    let left = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(100));
    stream.set_read_timeout(Some(left)).ok();
    let mut answer = String::new();
    writeln!(stream, "{}", request()).is_ok()
        && BufReader::new(&stream).read_line(&mut answer).is_ok()
        && answer.trim() == "ok"
}

#[cfg(test)]
#[path = "../tests/unit/instance.rs"]
mod tests;
