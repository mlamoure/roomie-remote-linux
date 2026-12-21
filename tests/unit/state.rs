use roomie_linux::Activity;

use super::{Room, start_refusal};

fn room(current: Option<&str>) -> Room {
    let activity = |id: &str, name: &str| Activity {
        id: id.into(),
        name: name.into(),
        icon: None,
    };
    Room {
        id: "R1".into(),
        name: "Den".into(),
        current: current.map(Into::into),
        activities: vec![
            activity("A1", "Watch"),
            activity("fan+", "Fan on"),
            activity("fan-", "Fan off"),
        ],
    }
}

#[test]
fn a_start_is_refused_while_one_is_pending_in_that_room() {
    for again in [false, true] {
        assert_eq!(
            start_refusal(&room(None), Some("A1"), "A1", again).as_deref(),
            Some("Starting Watch. Wait until Roomie reports it running.")
        );
        assert!(start_refusal(&room(None), Some("A1"), "fan+", again).is_some());
    }
    assert_eq!(start_refusal(&room(None), None, "A1", false), None);
}

#[test]
fn a_running_activity_runs_again_only_on_request() {
    assert_eq!(
        start_refusal(&room(Some("A1")), None, "A1", false).as_deref(),
        Some("Watch is already on. Shift+click it in the list to run it again.")
    );
    assert_eq!(start_refusal(&room(Some("A1")), None, "A1", true), None);
    assert_eq!(start_refusal(&room(Some("A1")), None, "fan+", false), None);
}

#[test]
fn a_toggle_half_is_running_only_when_reported_exactly() {
    // The controller reports the off half: the on half is not running and may be started.
    assert!(start_refusal(&room(Some("fan-")), None, "fan-", false).is_some());
    assert_eq!(
        start_refusal(&room(Some("fan-")), None, "fan+", false),
        None
    );
    // A bare report names neither half.
    assert_eq!(start_refusal(&room(Some("fan")), None, "fan+", false), None);
    assert_eq!(start_refusal(&room(Some("fan")), None, "fan-", false), None);
}
