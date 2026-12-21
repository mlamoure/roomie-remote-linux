use super::*;
use std::collections::HashSet;

#[test]
fn every_glyph_has_its_own_path() {
    let sources: HashSet<_> = Glyph::ALL.iter().map(|g| g.svg_source(1.8)).collect();
    assert_eq!(sources.len(), Glyph::ALL.len());
    for source in &sources {
        assert!(source.starts_with("<svg") && source.contains(r#"d="M"#));
    }
}

#[test]
fn strokes_only_apply_to_outline_glyphs() {
    assert!(
        Glyph::Back
            .svg_source(2.4)
            .contains(r#"stroke-width="2.4""#)
    );
    assert!(!Glyph::PlayPause.svg_source(2.4).contains("stroke"));
}
