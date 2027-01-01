use super::*;
use roomie_linux::Activity;
#[test]
fn equipment_commands_require_an_online_matching_target() {
    let mut state = State::default();
    state.update(Update::Rooms(vec![Room {
        id: "a".into(),
        name: "A".into(),
        current: Some("one".into()),
        activities: vec![Activity {
            id: "two".into(),
            name: "Two".into(),
            icon: None,
        }],
    }]));
    let start = json!({"op":"start","room":"a","activity":"two"});
    assert!(matches!(state.command(&start),Some(Command::Start(id)) if id=="two"));
    for invalid in [
        json!({"op":"start","room":"b","activity":"two"}),
        json!({"op":"start","room":"a","activity":"other"}),
        json!({"op":"press","room":"a","button":"PlayPause"}),
    ] {
        assert!(state.command(&invalid).is_none());
    }
    state.online = false;
    assert!(state.command(&start).is_none());
}
#[test]
fn idle_and_offline_sessions_do_not_publish_media() {
    let mut state = State {
        online: true,
        ..State::default()
    };
    let mut s = Snapshot {
        phase: Phase::Connected,
        app: "Video".into(),
        ..Snapshot::default()
    };
    assert!(state.snapshot(false, &s)["media"].is_null());
    s.title = "Movie".into();
    assert_eq!(state.snapshot(false, &s)["media"]["title"], "Movie");
    state.online = false;
    assert!(state.snapshot(false, &s)["media"].is_null());
}
