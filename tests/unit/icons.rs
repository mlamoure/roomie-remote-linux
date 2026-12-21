use super::*;

#[test]
fn exact_ids_choose_artwork_badges_or_default() {
    let icons = Icons::load(None);
    assert_eq!(icons.bundled.len(), 386);
    for id in [
        "logo-appletv",
        "logo-zidoo",
        "logo-plex",
        "logo-netflix",
        "logo-xbox",
        "ch-espn",
    ] {
        let (icon, _) = icons.lookup(Some(id));
        assert!(matches!(icon, Icon::Artwork(_)));
        assert!(!std::ptr::eq(icon, &icons.default));
    }
    for id in [
        " logo-disney+ ",
        "logo-lg-d",
        "ch-a&e",
        "logo-lea professional",
    ] {
        assert!(matches!(icons.lookup(Some(id)).0, Icon::Badge(_)));
    }
    for id in [None, Some(" "), Some("logo-AppleTV"), Some("../logo-plex")] {
        assert!(std::ptr::eq(icons.lookup(id).0, &icons.default));
    }
}

#[test]
fn overrides_only_resolve_local_files_by_exact_stem() {
    let dir = std::env::temp_dir().join(format!("roomie-icons-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("logo-plex.png");
    fs::write(&path, []).unwrap();
    std::os::unix::fs::symlink(&path, dir.join("linked.png")).unwrap();
    let icons = Icons::load(Some(&dir));
    assert_eq!(icons.lookup(Some("logo-plex")).1, Some(path.as_path()));
    assert!(icons.lookup(Some("linked")).1.is_none());
    assert!(icons.lookup(Some("../logo-plex")).1.is_none());
    fs::remove_dir_all(dir).unwrap();
}
