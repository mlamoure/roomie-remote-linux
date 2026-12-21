//! Roomie's Universal Remote button lexicon (lexicon_version 1): the symbolic
//! names `remote/press` accepts, their capability category and a human label.

use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Power,
    Activity,
    Volume,
    Channel,
    Transport,
    Cursor,
    Numeric,
    Color,
    Extended,
}

use Category::*;

/// Every lexicon button in Roomie's order, with its category and label.
pub const BUTTONS: &[(&str, Category, &str)] = &[
    ("Power", Power, "Power"),
    ("PowerOff", Power, "Power off"),
    ("PowerToggle", Power, "Power toggle"),
    ("ActivityOff", Activity, "Off"),
    ("ActivityPowerOff", Activity, "Power off"),
    ("Activity1", Activity, "Activity 1"),
    ("Activity2", Activity, "Activity 2"),
    ("Activity3", Activity, "Activity 3"),
    ("Activity4", Activity, "Activity 4"),
    ("Activity5", Activity, "Activity 5"),
    ("Activity6", Activity, "Activity 6"),
    ("Activity7", Activity, "Activity 7"),
    ("Activity8", Activity, "Activity 8"),
    ("VolumeUp", Volume, "Volume up"),
    ("VolumeDown", Volume, "Volume down"),
    ("VolumeMute", Volume, "Mute on"),
    ("VolumeMuteToggle", Volume, "Mute"),
    ("ChannelUp", Channel, "Channel up"),
    ("ChannelDown", Channel, "Channel down"),
    ("ChannelPrevious", Channel, "Previous channel"),
    ("ChannelEnter", Channel, "Channel enter"),
    ("Channel", Channel, "Channel"),
    ("Play", Transport, "Play"),
    ("Pause", Transport, "Pause"),
    ("PlayPause", Transport, "Play or pause"),
    ("Stop", Transport, "Stop"),
    ("Record", Transport, "Record"),
    ("FastForward", Transport, "Fast forward"),
    ("Rewind", Transport, "Rewind"),
    ("SkipForward", Transport, "Skip forward"),
    ("SkipBackward", Transport, "Skip back"),
    ("NextTrack", Transport, "Next track"),
    ("PreviousTrack", Transport, "Previous track"),
    ("Replay", Transport, "Replay"),
    ("Advance", Transport, "Advance"),
    ("Up", Cursor, "Up"),
    ("Down", Cursor, "Down"),
    ("Left", Cursor, "Left"),
    ("Right", Cursor, "Right"),
    ("Select", Cursor, "OK"),
    ("Back", Cursor, "Back"),
    ("Menu", Cursor, "Menu"),
    ("Home", Cursor, "Home"),
    ("Exit", Cursor, "Exit"),
    ("Info", Cursor, "Info"),
    ("Guide", Cursor, "Guide"),
    ("Digit0", Numeric, "0"),
    ("Digit1", Numeric, "1"),
    ("Digit2", Numeric, "2"),
    ("Digit3", Numeric, "3"),
    ("Digit4", Numeric, "4"),
    ("Digit5", Numeric, "5"),
    ("Digit6", Numeric, "6"),
    ("Digit7", Numeric, "7"),
    ("Digit8", Numeric, "8"),
    ("Digit9", Numeric, "9"),
    ("Dash", Numeric, "Dash"),
    ("Clear", Numeric, "Clear"),
    ("Enter", Numeric, "Enter"),
    ("Red", Color, "Red"),
    ("Green", Color, "Green"),
    ("Yellow", Color, "Yellow"),
    ("Blue", Color, "Blue"),
    ("PageUp", Extended, "Page up"),
    ("PageDown", Extended, "Page down"),
    ("DVR", Extended, "DVR"),
    ("OnDemand", Extended, "On demand"),
    ("Live", Extended, "Live"),
    ("Audio", Extended, "Audio"),
    ("CC", Extended, "Captions"),
    ("Subtitle", Extended, "Subtitles"),
    ("AspectRatio", Extended, "Aspect ratio"),
    ("PictureMode", Extended, "Picture mode"),
    ("InputToggle", Extended, "Input"),
    ("A", Extended, "A"),
    ("B", Extended, "B"),
    ("C", Extended, "C"),
    ("D", Extended, "D"),
];

/// Buttons with a fixed key on the main remote panel.
pub const MAIN_PANEL: &[&str] = &[
    "Up",
    "Down",
    "Left",
    "Right",
    "Select",
    "Back",
    "Home",
    "Menu",
    "PreviousTrack",
    "Rewind",
    "PlayPause",
    "FastForward",
    "NextTrack",
    "VolumeDown",
    "VolumeUp",
    "VolumeMuteToggle",
    "ActivityOff",
];

/// Candidates for the quick row under the main keys, in priority order.
pub const QUICK_ROW: &[&str] = &[
    "ChannelDown",
    "ChannelUp",
    "Guide",
    "Info",
    "Exit",
    "Stop",
    "Record",
    "SkipBackward",
    "SkipForward",
    "Replay",
    "Advance",
];
const QUICK_ROW_SIZE: usize = 4;

fn entry(button: &str) -> Option<&'static (&'static str, Category, &'static str)> {
    BUTTONS.iter().find(|(name, ..)| *name == button)
}

pub fn category(button: &str) -> Option<Category> {
    entry(button).map(|&(_, category, _)| category)
}

/// The human label of a button; a name outside the lexicon is shown as is.
pub fn label(button: &str) -> &str {
    entry(button).map_or(button, |&(_, _, label)| label)
}

/// Up to four supported extras for the quick row, in priority order.
pub fn quick_row(supported: &HashSet<String>) -> Vec<&'static str> {
    QUICK_ROW
        .iter()
        .copied()
        .filter(|button| supported.contains(*button))
        .take(QUICK_ROW_SIZE)
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub struct Group {
    pub title: &'static str,
    pub buttons: Vec<&'static str>,
}

const NUMBERS: &[&str] = &[
    "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9",
    "Dash", "Digit0", "Enter", "Clear",
];

/// The More panel: every supported button that has no key on the main panel
/// or quick row, grouped and ordered for display. Power and activity buttons
/// are never listed; empty groups are omitted.
pub fn more_groups(supported: &HashSet<String>) -> Vec<Group> {
    let quick = quick_row(supported);
    let listed = |button: &&str| {
        supported.contains(*button) && !MAIN_PANEL.contains(button) && !quick.contains(button)
    };
    let of = |category: Category| -> Vec<&'static str> {
        BUTTONS
            .iter()
            .filter(|&&(_, c, _)| c == category)
            .map(|&(name, ..)| name)
            .filter(listed)
            .collect()
    };
    let numbers = NUMBERS.iter().copied().filter(listed).collect();
    // The More panel lists every supported button that has no key elsewhere: a discrete
    // VolumeMute needs a Volume group.
    [
        ("Channel", of(Channel)),
        ("Volume", of(Volume)),
        ("Playback", of(Transport)),
        ("Navigation", of(Cursor)),
        ("Numbers", numbers),
        ("Color", of(Color)),
        ("More", of(Extended)),
    ]
    .into_iter()
    .filter(|(_, buttons)| !buttons.is_empty())
    .map(|(title, buttons)| Group { title, buttons })
    .collect()
}

#[cfg(test)]
#[path = "../tests/unit/lexicon.rs"]
mod tests;
