// Shared pieces with fixed sizes. Each returns an element the caller can extend
// (`.on_click`, `.aria_label`, sizes), so one look serves every part of the window.
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::tooltip::Tooltip;
use roomie_linux::Activity;

use super::glyphs::{Glyph, glyph, glyph_stroke};
use super::theme::Theme;
use super::{Intent, Remote};
use crate::icons::Icon;

/// How a keycap key looks. `KeyLook::default()` is a 44 px full-size key.
#[derive(Clone, Default)]
pub struct KeyLook {
    /// The keyboard shortcut drawn small in the top-right corner.
    pub legend: Option<SharedString>,
    /// Accent fill (Play/Pause, OK).
    pub primary: bool,
    /// Fully rounded ends.
    pub pill: bool,
    /// Height in px; 0 means 44.
    pub height: f32,
    /// Label size in px; 0 means 13.
    pub font_size: f32,
    /// Dimmed to 0.4; the caller attaches no click handler and uses the "Unavailable" tooltip.
    pub disabled: bool,
    /// Draw it pressed now. Mouse-down already gives the fill, offset and text colour, but an icon
    /// inside keeps the colour it was made with (GPUI SVGs do not inherit text colour), so for a
    /// full pressed look track mouse-down yourself and set this, choosing the icon colour to match.
    pub pressed: bool,
}

/// A keycap: `raised` fill, 1 px `line` border, radius 9, a 2 px `edge` under it, and the pressed
/// look (down 2 px, no edge, `accent`) while the mouse is down or `look.pressed` is set.
/// Width is `flex_1`; chain `.flex_none().w(..)` for a fixed width.
pub fn keycap(
    theme: &Theme,
    id: impl Into<ElementId>,
    look: KeyLook,
    content: impl IntoElement,
) -> Stateful<Div> {
    let height = if look.height > 0.0 { look.height } else { 44.0 };
    let edge = vec![BoxShadow {
        color: theme.edge.into(),
        offset: point(px(0.0), px(2.0)),
        blur_radius: px(0.0),
        spread_radius: px(0.0),
        inset: false,
    }];
    let (fill, ink, legend_ink) = if look.primary {
        (theme.accent, theme.onaccent, theme.onaccent)
    } else {
        (theme.raised, theme.text, theme.dim)
    };
    let (accent, onaccent) = (theme.accent, theme.onaccent);
    let pressed = |style: StyleRefinement| style.top(px(2.0)).shadow(vec![]).bg(accent);
    div()
        .id(id)
        .relative()
        .flex()
        .flex_1()
        .min_w_0()
        .h(px(height))
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .px(px(6.0))
        .border_1()
        .border_color(theme.line)
        .rounded(px(if look.pill { height / 2.0 } else { 9.0 }))
        .bg(fill)
        .text_color(ink)
        .text_size(px(if look.font_size > 0.0 {
            look.font_size
        } else {
            13.0
        }))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .shadow(edge)
        .child(content)
        .when_some(look.legend, |key, legend| {
            key.child(
                div()
                    .absolute()
                    .top(px(if look.pill { 5.0 } else { 3.0 }))
                    .right(px(if look.pill { 17.0 } else { 6.0 }))
                    .text_size(px(10.0))
                    .line_height(px(12.0))
                    .text_color(legend_ink)
                    .child(legend),
            )
        })
        .when(look.disabled, |key| key.opacity(0.4))
        .when(!look.disabled, |key| {
            key.cursor_pointer()
                .active(move |style| pressed(style).text_color(onaccent))
        })
        .when(look.pressed, |key| {
            key.top(px(2.0))
                .shadow(vec![])
                .bg(accent)
                .text_color(onaccent)
        })
}

/// An icon followed by a label, as inside the Back / Home / Menu keys.
pub fn icon_label(icon: Glyph, size: f32, text: impl Into<SharedString>, color: Rgba) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(7.0))
        .child(glyph(icon, size, color))
        .child(text.into())
}

/// The small keycap chip that names a key in text ("Ctrl K", "Alt 2", "?").
pub fn kbd(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .px(px(5.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(theme.line)
        .bg(theme.chrome)
        .text_color(theme.dim)
        .text_size(px(11.0))
        .line_height(px(16.0))
        .whitespace_nowrap()
        .child(text.into())
}

/// The rounded square behind an activity icon: radius 7 up to 30 px, 11 above.
pub fn tile(theme: &Theme, size: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .size(px(size))
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(if size <= 30.0 { 7.0 } else { 11.0 }))
        .bg(theme.well)
}

/// The 8 px room status dot: filled `ok` when on, a hollow `dim` ring when off. Always pair it with
/// text: colour must never be the only signal.
pub fn status_dot(theme: &Theme, on: bool) -> Div {
    let dot = div().flex_none().size(px(8.0)).rounded_full();
    if on {
        dot.bg(theme.ok)
    } else {
        dot.border(px(1.5)).border_color(theme.dim)
    }
}

/// The small-caps section heading ("ROOMS"), with optional text on the right.
pub fn heading(theme: &Theme, text: impl Into<SharedString>, right: Option<SharedString>) -> Div {
    div()
        .flex()
        .flex_none()
        .h(px(16.0))
        .items_center()
        .justify_between()
        .px(px(9.0))
        .mb(px(6.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.dim)
        .child(text.into())
        .when_some(right, |heading, right| {
            heading.child(div().font_weight(FontWeight::MEDIUM).child(right))
        })
}

/// The rotating progress ring, one turn every 0.9 s.
pub fn spinner(
    id: impl Into<ElementId>,
    size: f32,
    color: impl Into<Hsla>,
) -> AnimationElement<Svg> {
    glyph_stroke(Glyph::Spinner, size, 2.4, color).with_animation(
        id,
        Animation::new(Duration::from_millis(900)).repeat(),
        |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
    )
}

/// Show `text` after the pointer rests 0.7 s on `element`.
pub fn with_tooltip(element: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    element
        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        .tooltip_show_delay(Duration::from_millis(700))
}

impl Remote {
    /// A flat hover button that performs `intent`, with its shortcut tooltip.
    pub(super) fn clickable(
        &self,
        id: impl Into<ElementId>,
        label: impl IntoElement,
        intent: Intent,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (hover, pressed) = (self.theme.selected, self.theme.line);
        let hint = self.hint(&intent);
        let button = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.0))
            .px(px(10.0))
            .py(px(6.0))
            .child(label)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .on_click(cx.listener(move |this, _, window, cx| {
                // A dialog closing under the pointer must not take a double-click's second click.
                if matches!(intent, Intent::Close) {
                    this.guard_pointer();
                }
                this.perform(intent.clone(), window, cx)
            }));
        with_tooltip(button, hint)
    }

    /// The activity's icon in a tile: a local PNG override, else the bundled artwork or badge.
    pub(super) fn brand(&self, activity: &Activity, size: f32) -> Div {
        let (icon, local) = self.icons.lookup(activity.icon.as_deref());
        let px_size = px(size);
        let icon = icon.clone();
        let bundled = move || match &icon {
            Icon::Artwork(image) => img(image.clone()).size(px_size).into_any_element(),
            Icon::Badge(text) => div().child(*text).into_any_element(),
        };
        let content = match local {
            Some(path) => img(path)
                .size(px_size)
                .with_fallback(bundled)
                .into_any_element(),
            None => bundled(),
        };
        tile(&self.theme, size)
            .text_color(self.theme.text)
            .font_weight(FontWeight::BOLD)
            .text_size(px(if size > 30.0 { 15.0 } else { 10.0 }))
            .child(content)
    }
}
