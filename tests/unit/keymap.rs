use std::collections::HashSet;

use gpui::Keystroke;

use super::Act::*;
use super::{SHORTCUTS, button_hint, legend, lookup, stroke};

#[test]
fn every_key_is_bound_once() {
    let mut seen = HashSet::new();
    for (key, _) in SHORTCUTS.iter().flat_map(|shortcut| shortcut.keys) {
        assert!(seen.insert(*key), "{key} is bound twice");
    }
}

#[test]
fn documented_bindings() {
    for (stroke, action) in [
        ("h", Press("Left")),
        ("j", Press("Down")),
        ("k", Press("Up")),
        ("l", Press("Right")),
        ("backspace", Press("Back")),
        ("home", Press("Home")),
        ("shift-escape", Press("Home")),
        ("c", Press("Menu")),
        ("menu", Press("Menu")),
        ("space", Press("PlayPause")),
        ("r", Press("Rewind")),
        ("f", Press("FastForward")),
        ("p", Press("PreviousTrack")),
        ("n", Press("NextTrack")),
        ("+", Press("VolumeUp")),
        ("=", Press("VolumeUp")),
        ("-", Press("VolumeDown")),
        ("m", Press("VolumeMuteToggle")),
        ("pageup", Press("ChannelUp")),
        ("pagedown", Press("ChannelDown")),
        ("g", Press("Guide")),
        ("i", Press("Info")),
        ("#", Digit),
        ("ctrl-#", Room),
        ("alt-#", Start),
        ("/", Search),
        ("ctrl-k", Search),
        ("ctrl-i", Integrations),
        ("t", Compact),
        ("ctrl-,", Controller),
        ("?", Help),
        ("ctrl-q", Quit),
    ] {
        assert_eq!(lookup(stroke), Some(action), "{stroke}");
    }
    // Turning a room off has no key, and a bare digit never starts an activity.
    assert!(
        SHORTCUTS
            .iter()
            .flat_map(|shortcut| shortcut.keys)
            .all(|(_, action)| *action != Press("ActivityOff"))
    );
    assert_eq!(lookup("#"), Some(Digit));
    // Esc is not a remote key: it only closes dialogs and the More panel.
    assert_eq!(lookup("escape"), None);
}

#[test]
fn strokes_use_gpui_names() {
    fn parse(text: &'static str) -> (String, Option<usize>) {
        stroke(&Keystroke::parse(text).unwrap())
    }
    assert_eq!(parse("alt-3"), ("alt-#".to_owned(), Some(3)));
    assert_eq!(parse("ctrl-1"), ("ctrl-#".to_owned(), Some(1)));
    assert_eq!(parse("0"), ("#".to_owned(), Some(0)));
    assert_eq!(parse("shift-escape"), ("shift-escape".to_owned(), None));
    assert_eq!(parse("pageup"), ("pageup".to_owned(), None));
}

#[test]
fn legends_and_hints_come_from_the_table() {
    assert_eq!(legend("Back"), Some("Bksp"));
    assert_eq!(legend("Menu"), Some("C"));
    assert_eq!(legend("ChannelUp"), Some("PgUp"));
    assert_eq!(legend("VolumeMuteToggle"), Some("M"));
    assert_eq!(legend("Up"), None);
    assert_eq!(legend("VolumeUp"), None);
    assert_eq!(legend("Red"), None);
    assert_eq!(button_hint("Back", true), "Back  ·  Backspace");
    assert_eq!(button_hint("VolumeUp", true), "Volume up  ·  + or =");
    assert_eq!(button_hint("Home", true), "Home  ·  Home or Shift Esc");
    assert_eq!(
        button_hint("Guide", false),
        "Guide  ·  Unavailable for this activity"
    );
}

#[test]
fn overlay_rows_are_grouped() {
    let groups: Vec<&str> = SHORTCUTS.iter().map(|shortcut| shortcut.group).collect();
    for (index, group) in groups.iter().enumerate() {
        // A heading is drawn when the group changes, so each group must be contiguous.
        assert!(
            !groups[index + 1..]
                .iter()
                .skip_while(|g| *g == group)
                .any(|g| g == group)
        );
    }
}

mod key_state {
    use std::time::{Duration, Instant};

    use super::super::KeyState;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn x11() -> KeyState {
        KeyState::new(true)
    }

    #[test]
    fn repeats_without_releases_are_repeats() {
        let (mut keys, t) = (x11(), Instant::now());
        assert!(!keys.down("m", t));
        assert!(keys.down("m", t + ms(500)));
        assert!(keys.down("m", t + ms(530)));
        keys.up("m", t + ms(600));
        // A real second press, well after the release.
        assert!(!keys.down("m", t + ms(800)));
    }

    #[test]
    fn x11_release_and_press_pairs_are_repeats() {
        let (mut keys, t) = (x11(), Instant::now());
        assert!(!keys.down("+", t));
        for n in 1..20 {
            let at = t + ms(400 + n * 33);
            keys.up("+", at);
            assert!(keys.holding(at + ms(1)));
            assert!(
                keys.down("+", at + ms(1)),
                "repeat {n} counted as a new press"
            );
        }
    }

    #[test]
    fn a_quick_but_human_second_press_is_a_new_press() {
        let (mut keys, t) = (x11(), Instant::now());
        assert!(!keys.down("t", t));
        keys.up("t", t + ms(60));
        assert!(!keys.holding(t + ms(120)));
        assert!(!keys.down("t", t + ms(120)));
    }

    #[test]
    fn another_key_is_a_new_press() {
        let (mut keys, t) = (x11(), Instant::now());
        assert!(!keys.down("up", t));
        assert!(!keys.down("down", t + ms(10)));
        keys.up("down", t + ms(50));
        assert!(!keys.down("up", t + ms(51)));
    }

    #[test]
    fn releasing_an_earlier_key_leaves_the_last_one_down() {
        let (mut keys, t) = (x11(), Instant::now());
        // Down is held, Enter goes down and stays down, Down comes up.
        assert!(!keys.down("down", t));
        assert!(!keys.down("enter", t + ms(100)));
        keys.up("down", t + ms(200));
        assert!(keys.is_down());
        assert!(keys.holding(t + ms(300)));
        // Enter's X11 repeats are still repeats, not new presses.
        keys.up("enter", t + ms(700));
        assert!(!keys.is_down());
        assert!(keys.down("enter", t + ms(701)));
        keys.up("enter", t + ms(900));
        assert!(!keys.holding(t + ms(1000)));
        // The earlier key pressed again is a new press.
        assert!(!keys.down("down", t + ms(1100)));
    }

    #[test]
    fn a_release_under_another_name_or_focus_loss_forgets_the_key() {
        let (mut keys, t) = (x11(), Instant::now());
        // Shift+= gives "+"; Shift let go first, the release says "=".
        assert!(!keys.down("+", t));
        keys.up("=", t + ms(100));
        assert!(!keys.holding(t + ms(101)));
        assert!(!keys.down("+", t + ms(300)));

        // Focus lost while the key was down: its release never comes.
        keys.clear();
        assert!(!keys.down("+", t + ms(900)));
    }
}

mod wayland_key_state {
    use std::time::{Duration, Instant};

    use super::super::KeyState;

    #[test]
    fn a_press_right_after_a_release_is_new_on_wayland() {
        let (mut keys, t) = (KeyState::new(false), Instant::now());
        assert!(!keys.down("m", t));
        keys.up("m", t + Duration::from_millis(80));
        assert!(!keys.holding(t + Duration::from_millis(81)));
        assert!(!keys.down("m", t + Duration::from_millis(81)));
        // A press of the key that is still down is still a repeat.
        assert!(keys.down("m", t + Duration::from_millis(600)));
    }
}
