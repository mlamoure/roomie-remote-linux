use super::*;

#[test]
fn dismissals_are_per_device_and_only_permanent_choices_survive_restart() {
    let mut prefs = Preferences::default();
    prefs.dismiss("one/a", "Shared player", true);
    prefs.dismiss("one/b", "Shared player", false);
    assert!(!prefs.dismissed("two/a"));
    assert_eq!(prefs.dismissed_devices().count(), 2);
    let mut reopened: Preferences =
        serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert!(reopened.dismissed("one/a"));
    assert!(!reopened.dismissed("one/b"));
    reopened.restore("one/a");
    assert!(!reopened.dismissed("one/a"));
}

#[test]
fn toggle_preserves_hidden_devices_and_session_restore_is_immediate() {
    let path = std::env::temp_dir().join(format!("roomie-prefs-{}.json", std::process::id()));
    let mut prefs = Preferences::read(&path).unwrap();
    prefs.dismiss("device", "TV", true);
    prefs.dismiss("other", "TV", false);
    prefs.restore("other");
    assert!(!prefs.dismissed("other"));
    prefs.disabled = true;
    prefs.write(&path).unwrap();
    let saved = Preferences::read(&path).unwrap();
    assert!(saved.disabled && saved.dismissed("device"));
    fs::remove_file(path).unwrap();
}
