use super::{
    Phase, Snapshot, clock, diagnostic, finish_time, has_media, secondary_text, seek_seconds,
    valid_pin,
};

#[test]
fn pairing_pin_accepts_leading_zero_and_only_four_ascii_digits() {
    assert!(valid_pin("0123"));
    for invalid in ["123", "01234", "1 23", "１２３４", "12ab"] {
        assert!(!valid_pin(invalid));
    }
}

#[test]
fn seek_uses_the_visible_track_bounds() {
    assert_eq!(seek_seconds(0.0, 300.0, 120), Some(0));
    assert_eq!(seek_seconds(75.0, 300.0, 120), Some(30));
    assert_eq!(seek_seconds(300.0, 300.0, 120), Some(120));
    assert_eq!(seek_seconds(301.0, 300.0, 120), None);
    assert_eq!(seek_seconds(-1.0, 300.0, 120), None);
    assert_eq!(seek_seconds(0.0, 0.0, 120), None);
}

#[test]
fn metadata_omits_missing_or_repeated_parts() {
    let mut snapshot = Snapshot {
        title: "Episode title".into(),
        series: "Series title".into(),
        season: Some(2),
        episode: Some(3),
        artist: "Artist name".into(),
        ..Snapshot::default()
    };
    assert_eq!(secondary_text(&snapshot), "Series title · S2 E3");
    snapshot.series.clone_from(&snapshot.title);
    snapshot.season = None;
    assert_eq!(secondary_text(&snapshot), "Episode 3");
    snapshot.episode = None;
    assert_eq!(secondary_text(&snapshot), "Artist name");
}

#[test]
fn playback_time_includes_hours_when_needed() {
    assert_eq!(clock(9), "0:09");
    assert_eq!(clock(67), "1:07");
    assert_eq!(clock(3665), "1:01:05");
}

#[test]
fn idle_and_disconnected_players_do_not_show_media() {
    let mut snapshot = Snapshot {
        phase: Phase::Connected,
        app: "TV".into(),
        position: Some(0),
        ..Snapshot::default()
    };
    assert!(!has_media(&snapshot));
    snapshot.title = "A paused programme".into();
    assert!(has_media(&snapshot));
    snapshot.title.clear();
    snapshot.live = true;
    assert!(has_media(&snapshot));
    snapshot.phase = Phase::Error;
    assert!(!has_media(&snapshot));
}

#[test]
fn finish_time_uses_local_clock_across_midnight() {
    let now: jiff::Zoned = "2027-01-01T23:45:00-05:00[America/New_York]"
        .parse()
        .expect("valid date");
    assert_eq!(finish_time(&now, 1800).as_deref(), Some("12:15 AM"));
}

#[test]
fn diagnostic_never_displays_raw_helper_errors() {
    let raw = "Broken pipe while connecting to 192.168.0.5 using PIN 3842";
    let shown = diagnostic(raw);
    assert!(!shown.contains("192.168") && !shown.contains("3842"));
    assert!(diagnostic("The PIN expired. Start pairing again.").contains("expired"));
}
