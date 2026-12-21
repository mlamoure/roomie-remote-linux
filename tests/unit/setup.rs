use super::rooms_summary;

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

#[test]
fn room_summary_lists_up_to_four_names_then_counts_the_rest() {
    assert_eq!(rooms_summary(&[]), "No rooms");
    assert_eq!(rooms_summary(&names(&["Studio"])), "1 room: Studio");
    assert_eq!(
        rooms_summary(&names(&["A", "B", "C", "D"])),
        "4 rooms: A, B, C, D"
    );
    assert_eq!(
        rooms_summary(&names(&["A", "B", "C", "D", "E", "F"])),
        "6 rooms: A, B, C, +3 more"
    );
}
