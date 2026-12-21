use super::*;

fn set(buttons: &[&str]) -> HashSet<String> {
    buttons.iter().map(|b| (*b).to_owned()).collect()
}

#[test]
fn every_button_is_unique_and_labelled() {
    let names: HashSet<_> = BUTTONS.iter().map(|(name, ..)| *name).collect();
    assert_eq!(names.len(), BUTTONS.len());
    assert_eq!(BUTTONS.len(), 78);
    assert!(BUTTONS.iter().all(|(_, _, label)| !label.is_empty()));
    for button in MAIN_PANEL.iter().chain(QUICK_ROW) {
        assert!(names.contains(button), "{button}");
    }
}

#[test]
fn labels_and_categories() {
    assert_eq!(label("VolumeMuteToggle"), "Mute");
    assert_eq!(label("ChannelUp"), "Channel up");
    assert_eq!(label("Digit5"), "5");
    assert_eq!(label("SomethingNew"), "SomethingNew");
    assert_eq!(category("Digit5"), Some(Category::Numeric));
    assert_eq!(category("Guide"), Some(Category::Cursor));
    assert_eq!(category("PowerToggle"), Some(Category::Power));
    assert_eq!(category("SomethingNew"), None);
}

#[test]
fn quick_row_takes_four_supported_extras_in_priority_order() {
    assert!(quick_row(&set(&["Up", "VolumeUp"])).is_empty());
    assert_eq!(
        quick_row(&set(&[
            "Advance",
            "Info",
            "ChannelUp",
            "Stop",
            "Guide",
            "Exit",
            "Up"
        ])),
        ["ChannelUp", "Guide", "Info", "Exit"]
    );
}

#[test]
fn more_groups_list_only_what_has_no_key_elsewhere() {
    assert!(more_groups(&set(&["Up", "PlayPause", "ChannelUp", "PowerOff"])).is_empty());
    let supported = set(&[
        "Up",
        "PlayPause",
        "ChannelUp",
        "ChannelDown",
        "Guide",
        "Info",
        "Exit",
        "ChannelPrevious",
        "Play",
        "Pause",
        "VolumeMute",
        "Digit0",
        "Digit1",
        "Enter",
        "Dash",
        "Blue",
        "Red",
        "PageUp",
        "Power",
        "Activity1",
        "ActivityOff",
        "Unknown",
    ]);
    let groups = more_groups(&supported);
    let summary: Vec<_> = groups
        .iter()
        .map(|g| (g.title, g.buttons.clone()))
        .collect();
    assert_eq!(
        summary,
        [
            ("Channel", vec!["ChannelPrevious"]),
            ("Volume", vec!["VolumeMute"]),
            ("Playback", vec!["Play", "Pause"]),
            ("Navigation", vec!["Exit"]),
            ("Numbers", vec!["Digit1", "Dash", "Digit0", "Enter"]),
            ("Color", vec!["Red", "Blue"]),
            ("More", vec!["PageUp"]),
        ]
    );
}
