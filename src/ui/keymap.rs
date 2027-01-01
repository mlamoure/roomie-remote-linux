// One table drives keyboard dispatch, key legends, tooltips and the Shortcuts overlay.
use std::time::{Duration, Instant};

use gpui::*;

use super::panel::{HOLD_LIMIT, HOLDABLE, REPEATABLE};
use super::{Intent, Overlay, Remote};
use crate::backend::Command;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Act {
    /// Send this button to the selected room.
    Press(&'static str),
    /// A bare digit: DigitN, only when the running activity supports it.
    Digit,
    /// Ctrl+digit: switch to room N.
    Room,
    /// Alt+digit: start activity N of the selected room.
    Start,
    Search,
    Integrations,
    Compact,
    Controller,
    Help,
    Quit,
}

pub(super) struct Shortcut {
    /// Overlay heading.
    pub group: &'static str,
    /// Overlay row text.
    pub label: &'static str,
    /// The keycaps the overlay draws; entries starting with `~` are words between them.
    pub caps: &'static [&'static str],
    /// Keystrokes as GPUI names them ("ctrl-k", "shift-escape"); `#` stands for a digit.
    pub keys: &'static [(&'static str, Act)],
}

use Act::*;

const fn row(
    group: &'static str,
    label: &'static str,
    caps: &'static [&'static str],
    keys: &'static [(&'static str, Act)],
) -> Shortcut {
    Shortcut {
        group,
        label,
        caps,
        keys,
    }
}

const NAVIGATE: &str = "Navigate";
const PLAYBACK: &str = "Playback";
const VOLUME: &str = "Volume and channel";
const ROOMS: &str = "Rooms and activities";
const APP: &str = "App";
/// Headings drawn in the overlay's right column; the rest go left.
pub(super) const RIGHT_COLUMN: &[&str] = &[ROOMS, APP];

pub(super) const SHORTCUTS: &[Shortcut] = &[
    row(
        NAVIGATE,
        "Move",
        &["Arrows", "~or", "H", "J", "K", "L"],
        &[
            ("up", Press("Up")),
            ("down", Press("Down")),
            ("left", Press("Left")),
            ("right", Press("Right")),
            ("k", Press("Up")),
            ("j", Press("Down")),
            ("h", Press("Left")),
            ("l", Press("Right")),
        ],
    ),
    row(
        NAVIGATE,
        "Select",
        &["Enter"],
        &[("enter", Press("Select"))],
    ),
    row(
        NAVIGATE,
        "Back",
        &["Backspace"],
        &[("backspace", Press("Back"))],
    ),
    row(
        NAVIGATE,
        "Home",
        &["Home", "~or", "Shift Esc"],
        &[("home", Press("Home")), ("shift-escape", Press("Home"))],
    ),
    row(
        NAVIGATE,
        "Menu",
        &["C", "~or", "Menu key"],
        &[("c", Press("Menu")), ("menu", Press("Menu"))],
    ),
    row(
        PLAYBACK,
        "Play or pause",
        &["Space"],
        &[("space", Press("PlayPause"))],
    ),
    row(
        PLAYBACK,
        "Rewind, fast forward",
        &["R", "F"],
        &[("r", Press("Rewind")), ("f", Press("FastForward"))],
    ),
    row(
        PLAYBACK,
        "Previous, next track",
        &["P", "N"],
        &[("p", Press("PreviousTrack")), ("n", Press("NextTrack"))],
    ),
    row(
        VOLUME,
        "Volume, hold to repeat",
        &["+", "\u{2212}"],
        &[
            ("+", Press("VolumeUp")),
            ("=", Press("VolumeUp")),
            ("add", Press("VolumeUp")),
            ("-", Press("VolumeDown")),
            ("subtract", Press("VolumeDown")),
        ],
    ),
    row(VOLUME, "Mute", &["M"], &[("m", Press("VolumeMuteToggle"))]),
    row(
        VOLUME,
        "Channel up, down",
        &["PgUp", "PgDn"],
        &[
            ("pageup", Press("ChannelUp")),
            ("pagedown", Press("ChannelDown")),
        ],
    ),
    row(
        VOLUME,
        "Guide, Info",
        &["G", "I"],
        &[("g", Press("Guide")), ("i", Press("Info"))],
    ),
    row(
        VOLUME,
        "Channel digits",
        &["0", "~to", "9"],
        &[("#", Digit)],
    ),
    row(
        ROOMS,
        "Switch room",
        &["Ctrl 1", "~to", "Ctrl 9"],
        &[("ctrl-#", Room)],
    ),
    row(
        ROOMS,
        "Start an activity",
        &["Alt 1", "~to", "Alt 9"],
        &[("alt-#", Start)],
    ),
    row(
        ROOMS,
        "Search",
        &["/", "~or", "Ctrl K"],
        &[("/", Search), ("ctrl-k", Search)],
    ),
    row(APP, "Mini or full remote", &["T"], &[("t", Compact)]),
    row(
        APP,
        "Integrations (full remote)",
        &["Ctrl I"],
        &[("ctrl-i", Integrations)],
    ),
    row(
        APP,
        "Choose controller",
        &["Ctrl ,"],
        &[("ctrl-,", Controller)],
    ),
    row(APP, "These shortcuts", &["?"], &[("?", Help)]),
    row(APP, "Quit", &["Ctrl Q"], &[("ctrl-q", Quit)]),
];

/// The note under the right column of the overlay.
pub(super) const OFF_NOTE: &str = "Turning a room off has no single key on purpose. \
    Use the Off button, or search for the room.";

const DIGITS: [&str; 10] = [
    "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
    "Digit9",
];

/// Hold-to-repeat timing: the first repeat after this delay, then at most one tap per interval.
const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_INTERVAL: Duration = Duration::from_millis(180);
/// A press of a key this soon after its release is auto-repeat: X11 may deliver repeats as
/// release and press pairs a few milliseconds apart.
const REPEAT_GAP: Duration = Duration::from_millis(40);

/// Tells a new physical press from the OS's auto-repeat by itself: GPUI's `is_held` is never set
/// on X11, where every repeat arrives as a fresh press. A press of the key that is still down is
/// a repeat; on X11, so is one right after its release. Only the key pressed last auto-repeats,
/// so tracking that one key is enough.
pub(super) struct KeyState {
    /// The last key pressed (GPUI's key name), whether it is still down, and when it last
    /// went down or up.
    last: Option<(String, bool, Instant)>,
    /// Keys that went down before `last` and have not come up yet. Their release is their own:
    /// it does not mean `last` came up under another name.
    earlier: Vec<String>,
    /// How soon after a release a press still counts as a repeat: REPEAT_GAP on X11. Wayland
    /// repeats never come as release and press pairs, so there a new press is always new.
    gap: Duration,
}

impl KeyState {
    pub(super) fn new(x11: bool) -> Self {
        Self {
            last: None,
            earlier: Vec::new(),
            gap: if x11 { REPEAT_GAP } else { Duration::ZERO },
        }
    }

    /// `key` went down: true when this is auto-repeat, not a new press.
    pub(super) fn down(&mut self, key: &str, now: Instant) -> bool {
        let gap = self.gap;
        let repeat = self.last.as_ref().is_some_and(|(last, down, at)| {
            last == key && (*down || now.saturating_duration_since(*at) < gap)
        });
        if let Some((last, true, _)) = &self.last
            && last != key
            && !self.earlier.contains(last)
        {
            self.earlier.push(last.clone());
        }
        self.earlier.retain(|earlier| earlier != key);
        self.last = Some((key.to_owned(), true, now));
        repeat
    }

    /// `key` went up. A release under another name (Shift let go first turns `+` into `=`)
    /// forgets the key, so it can never stay down and swallow its next press. The release of
    /// a key that went down earlier and was still held leaves the last key as it is.
    pub(super) fn up(&mut self, key: &str, now: Instant) {
        let earlier = self.earlier.len();
        self.earlier.retain(|earlier| earlier != key);
        self.last = match self.last.take() {
            Some((last, true, _)) if last == key => Some((last, false, now)),
            last if self.earlier.len() < earlier => last,
            _ => None,
        };
    }

    /// The last key pressed is down right now.
    pub(super) fn is_down(&self) -> bool {
        matches!(self.last, Some((_, true, _)))
    }

    /// A key is down, or was released so recently that its next press may still be a repeat.
    pub(super) fn holding(&self, now: Instant) -> bool {
        self.last
            .as_ref()
            .is_some_and(|(_, down, at)| *down || now.saturating_duration_since(*at) < self.gap)
    }

    /// Forget every key (the window lost focus and will not see their releases).
    pub(super) fn clear(&mut self) {
        self.last = None;
        self.earlier.clear();
    }
}

/// The table key for a keystroke: modifiers as prefixes, a digit as `#` (returned separately).
fn stroke(key: &Keystroke) -> (String, Option<usize>) {
    let mut name = String::new();
    for (on, prefix) in [
        (key.modifiers.control, "ctrl-"),
        (key.modifiers.alt, "alt-"),
        (key.modifiers.shift, "shift-"),
    ] {
        if on {
            name.push_str(prefix);
        }
    }
    let digit = key.key.parse::<usize>().ok().filter(|digit| *digit <= 9);
    name.push_str(if digit.is_some() { "#" } else { &key.key });
    (name, digit)
}

pub(super) fn lookup(stroke: &str) -> Option<Act> {
    SHORTCUTS
        .iter()
        .flat_map(|shortcut| shortcut.keys)
        .find(|(key, _)| *key == stroke)
        .map(|(_, action)| *action)
}

/// How a table key is written on a keycap.
fn cap(key: &str) -> &'static str {
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    match key {
        "escape" => "Esc",
        "shift-escape" => "Shift Esc",
        "backspace" => "Backspace",
        "enter" => "Enter",
        "space" => "Space",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        "home" => "Home",
        "menu" => "Menu key",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "+" | "add" => "+",
        "=" => "=",
        "-" | "subtract" => "\u{2212}",
        "/" => "/",
        "?" => "?",
        "ctrl-k" => "Ctrl K",
        "ctrl-i" => "Ctrl I",
        "ctrl-," => "Ctrl ,",
        "ctrl-q" => "Ctrl Q",
        letter => letter
            .bytes()
            .next()
            .filter(|byte| letter.len() == 1 && byte.is_ascii_lowercase())
            .map_or("", |byte| LETTERS[(byte - b'a') as usize]),
    }
}

/// Every way to type an action `bound` accepts, deduplicated: "Home or Shift Esc".
fn keys_where(bound: impl Fn(Act) -> bool) -> String {
    let mut caps: Vec<&str> = Vec::new();
    for (key, _) in SHORTCUTS
        .iter()
        .flat_map(|shortcut| shortcut.keys)
        .filter(|(_, action)| bound(*action))
    {
        let cap = cap(key);
        if !cap.is_empty() && !caps.contains(&cap) {
            caps.push(cap);
        }
    }
    caps.join(" or ")
}

fn keys_for(action: Act) -> String {
    keys_where(|bound| bound == action)
}

/// The keycap legend for an on-screen key. The D-pad, OK and the volume keys carry none: their
/// face already shows the key. Backspace is shortened: the whole word runs into the key's label.
pub(super) fn legend(button: &str) -> Option<&'static str> {
    if matches!(
        button,
        "Up" | "Down" | "Left" | "Right" | "Select" | "VolumeUp" | "VolumeDown"
    ) {
        return None;
    }
    SHORTCUTS
        .iter()
        .flat_map(|shortcut| shortcut.keys)
        .find(|(_, action)| matches!(action, Press(bound) if *bound == button))
        .map(|(key, _)| match *key {
            "backspace" => "Bksp",
            key => cap(key),
        })
        .filter(|cap| !cap.is_empty())
}

/// Tooltip text for an on-screen button: "Home  ·  Home or Shift Esc".
pub(super) fn button_hint(button: &str, available: bool) -> String {
    let label = roomie_linux::lexicon::label(button);
    if !available {
        return format!("{label}  ·  Unavailable for this activity");
    }
    let keys = keys_where(|action| matches!(action, Press(bound) if bound == button));
    if keys.is_empty() {
        label.to_owned()
    } else {
        format!("{label}  ·  {keys}")
    }
}

impl Remote {
    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        // Every key counts here, so a repeat is known as one whatever the branch below.
        let held = self.keys.down(&key.key, Instant::now()) || event.is_held;
        if !held {
            // Another key went down: the one before it is up as far as a hold goes.
            self.finish_press(true, true, cx);
        }
        if key.modifiers.platform || key.modifiers.function {
            return;
        }
        let (stroke, digit) = stroke(key);
        let name = key.key.as_str();
        if stroke == "ctrl-q" {
            cx.stop_propagation();
            if !held {
                self.perform(Intent::Quit, window, cx);
            }
            return;
        }
        // Dialogs keep Esc, Enter and the arrows for themselves; text fields keep their typing.
        if let Some(overlay) = self.overlay {
            let intent = match (overlay, stroke.as_str()) {
                (Overlay::Controller, "ctrl-r") => Intent::Discover,
                (Overlay::Controller, "enter") => Intent::ConnectController,
                (Overlay::Controller, "up" | "down") => {
                    self.controller_move(name == "up", window, cx);
                    return;
                }
                (Overlay::Search, "ctrl-k") => Intent::Close,
                (Overlay::Integrations, "ctrl-i") => Intent::Close,
                (Overlay::Search, "enter") => {
                    if !held {
                        self.search_select(window, cx);
                    }
                    return;
                }
                (Overlay::Search, "up" | "down") => {
                    self.search_move(name == "up", cx);
                    return;
                }
                (Overlay::Help, "?") => Intent::Close,
                (Overlay::AppleTvPin, "enter") => {
                    Intent::Player(super::now_playing::Action::SubmitPin)
                }
                (_, "escape") => Intent::Close,
                _ => return,
            };
            cx.stop_propagation();
            if !held {
                self.perform(intent, window, cx);
            }
            return;
        }
        // Esc is not a remote key (Back is Backspace): it only leaves the More panel.
        if stroke == "escape" {
            if self.more_open {
                cx.stop_propagation();
                if !held {
                    self.perform(Intent::More(false), window, cx);
                }
            }
            return;
        }
        let Some(action) = lookup(&stroke) else {
            return;
        };
        cx.stop_propagation();
        if let Press(button) = action {
            self.key_press(button, held, window, cx);
            return;
        }
        if held {
            return;
        }
        let index = digit.map(|digit| digit.wrapping_sub(1));
        let intent = match action {
            Digit => {
                let Some(button) = digit.map(|digit| DIGITS[digit]) else {
                    return;
                };
                // Digits go to the device only when the activity is known to take them.
                let supported = self
                    .room()
                    .and_then(|room| room.current.as_ref())
                    .and_then(|id| self.capabilities.get(id))
                    .is_some_and(|controls| controls.buttons.contains(button));
                if !supported || self.target(button).is_none() {
                    return;
                }
                self.flash(button, cx);
                Intent::Press(button)
            }
            Room => {
                let Some(room) = index.and_then(|index| self.rooms.get(index)) else {
                    return;
                };
                Intent::Room(room.id.clone())
            }
            Start => {
                let Some(room) = self.room() else { return };
                let Some(activity) = index.and_then(|index| room.activities.get(index)) else {
                    return;
                };
                Intent::Start(room.id.clone(), activity.id.clone())
            }
            Search => Intent::Search,
            Integrations => Intent::Integrations,
            Compact => Intent::Compact,
            Controller => Intent::Controller,
            Help => Intent::Help,
            Quit => Intent::Quit,
            Press(_) => return,
        };
        self.perform(intent, window, cx);
    }

    /// A key went up. X11 may follow the release with a repeat press within REPEAT_GAP, so the
    /// hold (and the key's pressed look) ends only once that gap passed without one.
    pub(super) fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.keys.up(&event.keystroke.key, Instant::now());
        // No gap to wait for on Wayland: a short press of a holdable key taps at once.
        if !self.keys.holding(Instant::now()) {
            self.key_released(cx);
            return;
        }
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(REPEAT_GAP).await;
            view.update(cx, |this, cx| {
                if !this.keys.holding(Instant::now()) {
                    this.key_released(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The key that was down is up for good: its repeat ends, and a holdable key is tapped or
    /// let go.
    fn key_released(&mut self, cx: &mut Context<Self>) {
        if self.key_repeat.take().is_some() {
            cx.notify();
        }
        self.finish_press(true, true, cx);
    }

    /// A key bound to a remote button. A HOLDABLE one waits for its release (`arm_press`). For
    /// the others the first press goes out at once; while the key is held,
    /// repeatable buttons send one `Repeat` tap per OS key-repeat event, no sooner than
    /// REPEAT_DELAY after the press and REPEAT_INTERVAL after the last tap, for at most
    /// HOLD_LIMIT. The worker drops a tap while a request is in flight, so taps never queue up
    /// behind a slow controller. A hold ends for good when the room, its state, a dialog or the
    /// window focus changes (end_holds): only a new press starts another.
    fn key_press(
        &mut self,
        button: &'static str,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        if !held {
            if HOLDABLE.contains(&button) {
                self.key_repeat = None;
                self.arm_press(button, true, cx);
                return;
            }
            self.key_repeat = REPEATABLE.contains(&button).then_some((button, now, now));
            if self.target(button).is_some() {
                self.flash(button, cx);
            }
            self.perform(Intent::Press(button), window, cx);
            return;
        }
        let Some((repeating, first, last)) = self.key_repeat else {
            return;
        };
        if repeating != button || now < first + REPEAT_DELAY || now < last + REPEAT_INTERVAL {
            return;
        }
        if now >= first + HOLD_LIMIT || self.hold_context().is_none() {
            self.key_repeat = None;
            cx.notify();
            return;
        }
        self.key_repeat = Some((button, first, now));
        if let Some((room, button_name)) = self.target(button) {
            self.flash(button, cx);
            self.send(Command::Repeat(room, button_name));
        }
    }

    pub(super) fn hint(&self, intent: &Intent) -> String {
        let with = |label: &str, action: Act| format!("{label}  ·  {}", keys_for(action));
        match intent {
            Intent::Press(button) => button_hint(button, true),
            Intent::Room(_) | Intent::Start(..) | Intent::StartAgain(..)
                if self.overlay == Some(Overlay::Search) =>
            {
                "Choose with Up or Down, then Enter".into()
            }
            Intent::Room(id) => match self.rooms.iter().take(9).position(|room| room.id == *id) {
                Some(i) => format!("Switch room  ·  Ctrl {}", i + 1),
                None => with("Find room", Search),
            },
            Intent::Start(_, id) | Intent::StartAgain(_, id) => match self
                .room()
                .and_then(|room| room.activities.iter().take(9).position(|a| a.id == *id))
            {
                Some(i) => format!("Start activity  ·  Alt {}", i + 1),
                None => with("Find activity", Search),
            },
            Intent::Refresh => "Refresh rooms".into(),
            Intent::Controller => with("Choose controller", Controller),
            Intent::Discover => "Scan for controllers  ·  Ctrl R".into(),
            Intent::SelectController(_) => "Choose controller  ·  Up or Down".into(),
            Intent::ConnectController => "Connect  ·  Enter".into(),
            Intent::Compact if self.compact => with("Show full remote", Compact),
            Intent::Compact => with("Show mini remote", Compact),
            Intent::Search => with("Search rooms and activities", Search),
            Intent::Help => with("Keyboard shortcuts", Help),
            Intent::Integrations => with("Integrations", Integrations),
            Intent::Close => "Close  ·  Esc".into(),
            Intent::CloseWindow => "Close window".into(),
            Intent::Quit => with("Quit", Quit),
            Intent::More(true) => "More buttons for this activity".into(),
            Intent::More(false) => "Back to the remote  ·  Esc".into(),
            Intent::Dismiss => "Dismiss this message".into(),
            Intent::Player(action) => action.label().into(),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/keymap.rs"]
mod tests;
