use super::*;

const WAIT: Duration = Duration::from_millis(600);

fn scratch(test: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("roomie-instance-{}-{test}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    directory
}

#[test]
fn a_second_launch_asks_the_first_and_does_not_start() {
    let directory = scratch("second");
    let Launch::First(shows) = claim_in(&directory, "app", WAIT) else {
        panic!("the first launch must be the app");
    };
    assert!(shows.try_recv().is_err());
    // The app's window: comes forward for each later launch, and says so.
    let (count, counted) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(shown) = shows.recv_blocking() {
            count.send(()).ok();
            shown.done();
        }
    });
    for _ in 0..2 {
        assert!(matches!(claim_in(&directory, "app", WAIT), Launch::Second));
        counted.recv_timeout(WAIT).unwrap();
    }
    // Another display is another app.
    assert!(matches!(
        claim_in(&directory, "other", WAIT),
        Launch::First(_)
    ));
    fs::remove_dir_all(directory).ok();
}

#[test]
fn a_first_instance_that_does_not_show_its_window_does_not_swallow_the_launch() {
    let directory = scratch("hung");
    // Its window never answers (the receiver is kept, and never read).
    let Launch::First(_shows) = claim_in(&directory, "app", WAIT) else {
        panic!("the first launch must be the app");
    };
    let started = Instant::now();
    assert!(matches!(
        claim_in(&directory, "app", WAIT),
        Launch::First(_)
    ));
    assert!(
        started.elapsed() < WAIT * 3,
        "waited {:?}",
        started.elapsed()
    );
    fs::remove_dir_all(directory).ok();
}

#[test]
fn a_socket_left_behind_does_not_block_the_next_launch() {
    let directory = scratch("stale");
    drop(UnixListener::bind(directory.join("app.sock")).unwrap());
    assert!(directory.join("app.sock").exists());
    assert!(matches!(
        claim_in(&directory, "app", WAIT),
        Launch::First(_)
    ));
    fs::remove_dir_all(directory).ok();
}

#[test]
fn without_a_usable_directory_every_launch_is_the_app() {
    let missing = Path::new("/nonexistent/roomie-linux");
    assert!(matches!(claim_in(missing, "app", WAIT), Launch::First(_)));
    assert!(matches!(claim_in(missing, "app", WAIT), Launch::First(_)));
}
