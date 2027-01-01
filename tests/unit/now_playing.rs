use std::{
    fs,
    net::Ipv4Addr,
    os::unix::fs::PermissionsExt,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage";

/// Logs its arguments and every request, and answers like the real helper. "cancel" makes it
/// end by itself.
const MOCK: &str = r#"#!/bin/sh
log="${0%/*}/log"
echo "start $1 $2" >>"$log"
echo '{"phase":"available","message":null}'
while read -r line; do
  echo "$line" >>"$log"
  case $line in
    *'"pair"'*) echo '{"phase":"pin","message":"Enter the PIN"}' ;;
    *'"pin"'*) echo '{"phase":"connected","title":"Film","position":5,"duration":60,"can_seek":true}' ;;
    *'"forget"'*) echo '{"phase":"available"}' ;;
    *'"cancel"'*) exit 1 ;;
  esac
done
echo closed >>"$log"
"#;

struct Mock(PathBuf);

impl Mock {
    fn new(test: &str) -> Self {
        let directory =
            env::temp_dir().join(format!("roomie-now-playing-{}-{test}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let mock = Self(directory);
        fs::write(mock.helper(), MOCK).unwrap();
        fs::set_permissions(mock.helper(), fs::Permissions::from_mode(0o700)).unwrap();
        mock
    }

    fn helper(&self) -> PathBuf {
        self.0.join("helper")
    }

    fn log(&self) -> String {
        fs::read_to_string(self.0.join("log")).unwrap_or_default()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn target(id: &str) -> AppleTvTarget {
    AppleTvTarget {
        id: id.into(),
        address: Ipv4Addr::new(192, 168, 99, 9),
        name: "Test player".into(),
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < limit, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn until_phase(player: &Player, phase: Phase) -> Snapshot {
    until(&format!("{phase:?}"), || player.snapshot().phase == phase);
    player.snapshot()
}

/// The state after these lines from a helper.
fn after(lines: &[String]) -> State {
    let state = Mutex::new(State::new());
    read_events(lines.join("\n").as_bytes(), &state, 0, "Player");
    state.into_inner().unwrap()
}

fn connected(fields: serde_json::Value) -> String {
    let mut event = json!({ "phase": "connected" });
    let fields = fields.as_object().unwrap().clone();
    event.as_object_mut().unwrap().extend(fields);
    event.to_string()
}

fn earlier(seconds: u64) -> Instant {
    Instant::now()
        .checked_sub(Duration::from_secs(seconds))
        .unwrap()
}

#[test]
fn a_connected_event_fills_the_snapshot() {
    let state = after(&[connected(json!({
        "message": null, "app": "Cinema", "title": "Pilot", "series": "Night Trains",
        "artist": null, "season": 2, "episode": 4, "playing": true, "position": 30,
        "duration": 3600, "can_seek": true, "artwork": STANDARD.encode(PNG),
    }))]);
    let snapshot = state.snapshot;
    assert_eq!(snapshot.phase, Phase::Connected);
    assert_eq!(snapshot.device, "Player");
    assert_eq!(snapshot.message, "");
    assert_eq!(snapshot.app, "Cinema");
    assert_eq!(snapshot.title, "Pilot");
    assert_eq!(snapshot.series, "Night Trains");
    assert_eq!(snapshot.artist, "");
    assert_eq!((snapshot.season, snapshot.episode), (Some(2), Some(4)));
    assert!(snapshot.playing && snapshot.can_seek);
    assert_eq!(
        (snapshot.position, snapshot.duration),
        (Some(30), Some(3600))
    );
    assert_eq!(snapshot.artwork.unwrap().as_slice(), PNG);
}

#[test]
fn unknown_lines_are_skipped() {
    let state = after(&[
        connected(json!({ "title": "Film" })),
        "not json".into(),
        "[]".into(),
        r#"{"phase":"dancing"}"#.into(),
        r#"{"title":"No phase"}"#.into(),
    ]);
    assert_eq!(state.snapshot.phase, Phase::Connected);
    assert_eq!(state.snapshot.title, "Film");
}

#[test]
fn artwork_stays_until_replaced_cleared_or_disconnected() {
    let first = connected(json!({ "title": "Film", "artwork": STANDARD.encode(PNG) }));
    let state = Mutex::new(after(std::slice::from_ref(&first)));
    let feed = |line: &str| {
        read_events(line.as_bytes(), &state, 0, "Player");
        lock(&state).snapshot.artwork.clone()
    };
    let art = lock(&state).snapshot.artwork.clone().unwrap();
    // The very same picture, so the window does not decode it again.
    let kept = feed(&connected(json!({ "title": "Film" }))).unwrap();
    assert!(Arc::ptr_eq(&art, &kept));
    assert!(feed(&connected(json!({ "artwork": null }))).is_none());
    assert!(feed(&first).is_some());
    assert!(feed(r#"{"phase":"error","message":"Asleep"}"#).is_none());
    assert!(feed(&connected(json!({ "title": "Film" }))).is_none());
}

#[test]
fn artwork_must_be_a_bounded_png_or_jpeg() {
    assert!(decode_artwork(&STANDARD.encode(PNG)).is_some());
    assert!(decode_artwork(&STANDARD.encode(b"\xff\xd8\xffimage")).is_some());
    assert!(decode_artwork(&STANDARD.encode(b"<svg/>")).is_none());
    assert!(decode_artwork("not base64!").is_none());
    let mut image = PNG.to_vec();
    image.resize(MAX_ARTWORK, 0);
    assert!(decode_artwork(&STANDARD.encode(&image)).is_some());
    image.push(0);
    assert!(decode_artwork(&STANDARD.encode(&image)).is_none());
}

#[test]
fn leaving_connected_clears_the_media() {
    let state = after(&[
        connected(json!({ "title": "Film", "position": 5, "duration": 60, "can_seek": true })),
        r#"{"phase":"error","message":"Asleep"}"#.into(),
    ]);
    let snapshot = state.snapshot;
    assert_eq!(snapshot.phase, Phase::Error);
    assert_eq!(snapshot.message, "Asleep");
    assert_eq!(snapshot.title, "");
    assert_eq!((snapshot.position, snapshot.duration), (None, None));
    assert!(!snapshot.can_seek);
}

#[test]
fn position_advances_only_while_playing_and_stops_at_the_end() {
    let mut state = after(&[connected(
        json!({ "playing": true, "position": 50, "duration": 60 }),
    )]);
    state.since = earlier(4);
    assert_eq!(state.position(), Some(54));
    state.since = earlier(30);
    assert_eq!(state.position(), Some(60));
    state.snapshot.duration = None;
    assert_eq!(state.position(), Some(80));
    state.snapshot.playing = false;
    assert_eq!(state.position(), Some(50));
    state.snapshot.position = None;
    assert_eq!(state.position(), None);
}

#[test]
fn rounding_never_moves_the_clock_back_but_a_seek_does() {
    let report = |position: u64| {
        connected(json!({ "title": "Film", "playing": true, "position": position }))
    };
    let mut start = after(&[report(10)]);
    start.since = earlier(3);
    let state = Mutex::new(start);
    read_events(report(12).as_bytes(), &state, 0, "Player");
    assert_eq!(lock(&state).position(), Some(13));
    read_events(report(5).as_bytes(), &state, 0, "Player");
    assert_eq!(lock(&state).position(), Some(5));
}

#[test]
fn events_of_another_selection_are_ignored() {
    let state = Mutex::new(State::new());
    lock(&state).generation = 2;
    let line = connected(json!({ "title": "Old film" }));
    read_events(line.as_bytes(), &state, 1, "Old player");
    assert_eq!(lock(&state).snapshot.phase, Phase::Hidden);
}

#[test]
fn an_endless_line_ends_the_reading() {
    let long = " ".repeat(MAX_LINE + 1);
    let state = after(&[long, connected(json!({ "title": "Film" }))]);
    assert_eq!(state.snapshot.phase, Phase::Hidden);
}

#[test]
fn pairing_keys_are_scoped_stable_and_printable() {
    let key = pairing_key("controller.test", "tv-1").unwrap();
    assert_eq!(key, "controller.test/tv-1");
    assert_eq!(pairing_key(" Controller.test:47147 ", "tv-1").unwrap(), key);
    assert_eq!(
        pairing_key("[::1]:47147", "tv-1"),
        pairing_key("::1", "tv-1")
    );
    assert_ne!(pairing_key("controller.test:8080", "tv-1").unwrap(), key);
    assert_ne!(pairing_key("other.test", "tv-1").unwrap(), key);
    assert_ne!(pairing_key("controller.test", "tv-2").unwrap(), key);
    assert_ne!(pairing_key("a/b", "c"), pairing_key("a", "b/c"));
    let odd = pairing_key("contrôleur", "tv 1\n").unwrap();
    assert!(odd.bytes().all(|byte| byte.is_ascii_graphic()), "{odd}");
    assert!(pairing_key("controller.test", &"x".repeat(MAX_KEY)).is_none());
}

#[test]
fn pairs_seeks_and_disconnects_through_the_helper() {
    let mock = Mock::new("session");
    let mut player = Player::with(
        Some(mock.helper()),
        Box::new(|host, activity| {
            assert_eq!(host, "controller.test");
            Ok((activity == "watch").then(|| target("tv-1")))
        }),
    );
    player.select(Some(("controller.test", "watch")));
    assert_eq!(until_phase(&player, Phase::Available).device, "Test player");
    player.select(Some(("controller.test", "watch")));
    assert_eq!(player.snapshot().phase, Phase::Available);
    player.pair();
    assert_eq!(until_phase(&player, Phase::Pin).message, "Enter the PIN");
    player.seek(10); // Nothing is connected yet.
    player.pin("12");
    player.pin("0123");
    assert_eq!(until_phase(&player, Phase::Connected).title, "Film");
    player.seek(42);
    player.seek(600);
    player.forget();
    until_phase(&player, Phase::Available);

    // Gone at once, without waiting for the helper.
    player.select(Some(("controller.test", "music")));
    assert_eq!(player.snapshot().phase, Phase::Hidden);
    until("the helper to leave", || mock.log().ends_with("closed\n"));
    assert_eq!(
        mock.log().lines().collect::<Vec<_>>(),
        [
            "start 192.168.99.9 controller.test/tv-1",
            r#"{"cmd":"pair"}"#,
            r#"{"cmd":"pin","pin":"0123"}"#,
            r#"{"cmd":"seek","seconds":42}"#,
            r#"{"cmd":"seek","seconds":60}"#,
            r#"{"cmd":"forget"}"#,
            "closed",
        ]
    );
    assert_eq!(player.snapshot().phase, Phase::Hidden);
}

#[test]
fn dropping_the_player_ends_the_helper() {
    let mock = Mock::new("drop");
    let mut player = Player::with(Some(mock.helper()), Box::new(|_, _| Ok(Some(target("tv")))));
    player.select(Some(("controller.test", "watch")));
    until_phase(&player, Phase::Available);
    drop(player);
    until("the helper to leave", || mock.log().ends_with("closed\n"));
}

#[test]
fn tries_again_after_a_failed_lookup_and_a_stopped_helper() {
    let mock = Mock::new("retry");
    let lookups = Arc::new(AtomicUsize::new(0));
    let count = lookups.clone();
    let mut player = Player::with(
        Some(mock.helper()),
        Box::new(move |_, _| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                anyhow::bail!("no answer");
            }
            Ok(Some(target("tv")))
        }),
    );
    player.select(Some(("controller.test", "watch")));
    until_phase(&player, Phase::Available);
    player.cancel(); // The mock ends by itself.
    let stopped = until_phase(&player, Phase::Error);
    assert_eq!(stopped.device, "Test player");
    assert!(!stopped.message.is_empty());
    until_phase(&player, Phase::Available);
    assert!(lookups.load(Ordering::SeqCst) >= 3);
}

#[test]
fn stays_hidden_when_the_helper_cannot_run() {
    let lookups = Arc::new(AtomicUsize::new(0));
    let count = lookups.clone();
    let mut player = Player::with(
        Some("/nonexistent/roomie-atv".into()),
        Box::new(move |_, _| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(Some(target("tv")))
        }),
    );
    player.select(Some(("controller.test", "watch")));
    until("a second try", || lookups.load(Ordering::SeqCst) >= 2);
    assert_eq!(player.snapshot().phase, Phase::Hidden);
}

#[test]
fn without_a_helper_nothing_is_looked_up() {
    let lookups = Arc::new(AtomicUsize::new(0));
    let count = lookups.clone();
    let mut player = Player::with(
        None,
        Box::new(move |_, _| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(None)
        }),
    );
    player.select(Some(("controller.test", "watch")));
    player.pair();
    thread::sleep(Duration::from_millis(50));
    assert_eq!(lookups.load(Ordering::SeqCst), 0);
    assert_eq!(player.snapshot().phase, Phase::Hidden);
}
