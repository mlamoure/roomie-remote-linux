use super::{Activity, Group, HashSet, Intent, Match, Room, find};

fn activity(id: &str, name: &str) -> Activity {
    Activity {
        id: id.into(),
        name: name.into(),
        icon: None,
    }
}

fn rooms() -> Vec<Room> {
    vec![
        Room {
            id: "R1".into(),
            name: "Lounge".into(),
            current: Some("A1".into()),
            activities: vec![activity("A1", "Watch Films"), activity("A2", "Play Games")],
        },
        Room {
            id: "R2".into(),
            name: "Loft".into(),
            current: None,
            activities: vec![activity("A3", "Listen to Records")],
        },
    ]
}

fn supported() -> HashSet<String> {
    ["Guide", "Record", "PowerOn", "ActivityOff", "VolumeUp"]
        .map(String::from)
        .into()
}

fn summary(matches: &[Match]) -> Vec<(&str, &str)> {
    matches.iter().map(|m| (m.title.as_str(), m.verb)).collect()
}

#[test]
fn empty_query_lists_rooms_then_activities_without_buttons() {
    let rooms = rooms();
    let found = find(&rooms, true, rooms.first(), Some(&supported()), " ");
    assert_eq!(
        summary(&found),
        [
            ("Lounge", "Switch"),
            ("Loft", "Switch"),
            ("Watch Films", "Show"),
            ("Play Games", "Start"),
            ("Listen to Records", "Start"),
        ]
    );
    assert!(found[2].on && !found[3].on);
    assert!(matches!(&found[2].intent, Intent::Room(id) if id == "R1"));
}

#[test]
fn rooms_come_first_and_buttons_match_by_label() {
    let rooms = rooms();
    let found = find(&rooms, true, rooms.first(), Some(&supported()), "re");
    let groups: Vec<_> = found.iter().map(|m| m.group).collect();
    assert!(groups.is_sorted_by_key(|group| *group as u8));
    assert_eq!(
        summary(&found),
        [("Listen to Records", "Start"), ("Record", "Press")]
    );
    assert!(matches!(found[1].intent, Intent::Press("Record")));
    assert_eq!(found[1].context, "Watch Films");
}

#[test]
fn power_and_activity_buttons_are_never_listed() {
    let rooms = rooms();
    for query in ["power", "off", "on"] {
        let found = find(&rooms, true, rooms.first(), Some(&supported()), query);
        assert!(found.iter().all(|m| m.group != Group::Buttons), "{query}");
    }
}

#[test]
fn offline_lists_only_rooms() {
    let rooms = rooms();
    let found = find(&rooms, false, rooms.first(), Some(&supported()), "");
    assert_eq!(summary(&found), [("Lounge", "Switch"), ("Loft", "Switch")]);
}

#[test]
fn a_room_without_a_running_activity_has_no_buttons() {
    let rooms = rooms();
    let found = find(&rooms, true, rooms.get(1), None, "guide");
    assert!(found.is_empty());
}
