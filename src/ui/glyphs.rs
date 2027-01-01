// Every icon is an embedded SVG path on a 24 x 24 grid, so nothing depends on the fonts a
// system happens to have. GPUI uses an SVG only as a mask, so the colour comes from the caller.
use gpui::{Hsla, Styled, Svg, px, svg};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Logo,
    Search,
    Close,
    Mini,
    Full,
    Gear,
    Power,
    Up,
    Down,
    Left,
    Right,
    Back,
    Home,
    Menu,
    Minus,
    Plus,
    Mute,
    Check,
    Grid,
    Tv,
    Offline,
    Alert,
    Spinner,
    Prev,
    Rewind,
    PlayPause,
    FastForward,
    Next,
}

impl Glyph {
    #[cfg(test)]
    pub const ALL: [Glyph; 28] = [
        Glyph::Logo,
        Glyph::Search,
        Glyph::Close,
        Glyph::Mini,
        Glyph::Full,
        Glyph::Gear,
        Glyph::Power,
        Glyph::Up,
        Glyph::Down,
        Glyph::Left,
        Glyph::Right,
        Glyph::Back,
        Glyph::Home,
        Glyph::Menu,
        Glyph::Minus,
        Glyph::Plus,
        Glyph::Mute,
        Glyph::Check,
        Glyph::Grid,
        Glyph::Tv,
        Glyph::Offline,
        Glyph::Alert,
        Glyph::Spinner,
        Glyph::Prev,
        Glyph::Rewind,
        Glyph::PlayPause,
        Glyph::FastForward,
        Glyph::Next,
    ];

    /// The SVG path and whether it is filled (otherwise it is a round-capped stroke).
    fn path(self) -> (&'static str, bool) {
        match self {
            Glyph::Logo => ("M3 7v10M9 3v18M15 7v10M21 10v4", false),
            Glyph::Search => ("M11 4a7 7 0 1 0 0 14a7 7 0 0 0 0-14zM20 20l-4-4", false),
            Glyph::Close => ("M5 5l14 14M19 5L5 19", false),
            Glyph::Mini => ("M2 4h20v16H2zM11 11h8v6h-8z", false),
            Glyph::Full => ("M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6", false),
            Glyph::Gear => (
                "M10 3h4l.7 2.6 1.4.8 2.6-.7 2 3.5-1.9 1.9v1.8l1.9 1.9-2 3.5-2.6-.7-1.4.8L14 21h-4l-.7-2.6-1.4-.8-2.6.7-2-3.5 1.9-1.9v-1.8L3.3 9.2l2-3.5 2.6.7 1.4-.8L10 3zM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
                false,
            ),
            Glyph::Power => ("M12 2v10M6 5a9 9 0 1 0 12 0", false),
            Glyph::Up => ("M6 15l6-6 6 6", false),
            Glyph::Down => ("M6 9l6 6 6-6", false),
            Glyph::Left => ("M15 6l-6 6 6 6", false),
            Glyph::Right => ("M9 6l6 6-6 6", false),
            Glyph::Back => ("M10 5l-7 7 7 7M3 12h17", false),
            Glyph::Home => ("M3 10l9-8 9 8v11h-6v-7H9v7H3z", false),
            Glyph::Menu => ("M4 6h16M4 12h16M4 18h16", false),
            Glyph::Minus => ("M5 12h14", false),
            Glyph::Plus => ("M5 12h14M12 5v14", false),
            Glyph::Mute => ("M3 9h4l5-5v16l-5-5H3zM16 10l6 6m0-6-6 6", false),
            Glyph::Check => ("M4 12l5 5L20 6", false),
            Glyph::Grid => ("M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z", false),
            Glyph::Tv => ("M3 5h18v12H3zM8 21h8", false),
            Glyph::Offline => (
                "M3 3l18 18M2 9q2-2 5-2M10 5q7-1 12 4M5 13q3-3 7-2M9 17q3-2 6 0M12 20h.1",
                false,
            ),
            Glyph::Alert => ("M12 4l9 16H3zM12 10v4M12 17.5v.5", false),
            Glyph::Spinner => ("M12 3a9 9 0 1 0 9 9", false),
            Glyph::Prev => ("M4 4h2.5v16H4z M20 4v16L8 12z", true),
            Glyph::Rewind => ("M11 5v14L1 12z M22 5v14l-10-7z", true),
            Glyph::PlayPause => ("M2 4v16l11-8z M15 5h2.6v14H15z M20 5h2.6v14H20z", true),
            Glyph::FastForward => ("M2 5v14l10-7z M13 5v14l10-7z", true),
            Glyph::Next => ("M17.5 4H20v16h-2.5z M4 4v16l12-8z", true),
        }
    }

    /// The standalone SVG document for this glyph with the given stroke width.
    pub fn svg_source(self, stroke: f32) -> String {
        let (path, filled) = self.path();
        let paint = if filled {
            r#"fill="black""#.to_owned()
        } else {
            format!(
                r#"fill="none" stroke="black" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round""#
            )
        };
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path {paint} d="{path}"/></svg>"#
        )
    }
}

/// A glyph `size` px square in `color`, with the design's default 1.8 px stroke.
pub fn glyph(glyph: Glyph, size: f32, color: impl Into<Hsla>) -> Svg {
    glyph_stroke(glyph, size, 1.8, color)
}

/// A glyph with an explicit stroke width (in 24-unit grid units; ignored by filled glyphs).
pub fn glyph_stroke(glyph: Glyph, size: f32, stroke: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .data(glyph.svg_source(stroke).as_bytes())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

#[cfg(test)]
#[path = "../../tests/unit/glyphs.rs"]
mod tests;
