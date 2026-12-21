use gpui::rgb;

use super::{Theme, contrast, kde_family, strip_size};

fn check(theme: &Theme) {
    for (name, fg, bg) in [
        ("text/surface", theme.text, theme.surface),
        ("text/raised", theme.text, theme.raised),
        ("dim/chrome", theme.dim, theme.chrome),
        ("dim/surface", theme.dim, theme.surface),
        ("seltext/selected", theme.seltext, theme.selected),
        ("onaccent/accent", theme.onaccent, theme.accent),
        ("warn/warnbg", theme.warn, theme.warnbg),
    ] {
        assert!(contrast(fg, bg) >= 4.5, "{name}: {:.2}", contrast(fg, bg));
    }
}

#[test]
fn tables_are_readable() {
    check(&Theme::dark());
    check(&Theme::light());
    assert!(Theme::dark().dark && !Theme::light().dark);
}

#[test]
fn omarchy_maps_and_stays_readable() {
    let table: toml::Table = include_str!("../fixtures/omarchy-colors.toml")
        .parse()
        .unwrap();
    let theme = Theme::omarchy(&table);
    assert_eq!(theme.surface, rgb(0x1a1b26));
    assert_eq!(theme.chrome, rgb(0x16161e));
    assert_eq!(theme.accent, rgb(0x7aa2f7));
    assert!(theme.dark);
    check(&theme);
}

#[test]
fn omarchy_light_and_sparse_themes() {
    // A light theme with poor contrast and no optional keys.
    let table: toml::Table =
        "background = \"#fafafa\"\nforeground = \"#aaaaaa\"\naccent = \"#88ccff\""
            .parse()
            .unwrap();
    let theme = Theme::omarchy(&table);
    assert!(!theme.dark);
    check(&theme);
}

#[test]
fn font_names_lose_their_size() {
    assert_eq!(strip_size("Adwaita Sans 11"), "Adwaita Sans");
    assert_eq!(strip_size("Cantarell 10.5"), "Cantarell");
    assert_eq!(strip_size("Inter"), "Inter");
    assert_eq!(kde_family("Noto Sans,10,-1,5,50,0,0,0,0,0"), "Noto Sans");
    assert_eq!(kde_family("Inter"), "Inter");
}
