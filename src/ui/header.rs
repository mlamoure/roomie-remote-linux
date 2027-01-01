use gpui::prelude::FluentBuilder;
use gpui::*;

use super::glyphs::{Glyph, glyph, glyph_stroke};
use super::widgets::{kbd, with_tooltip};
use super::{Intent, Remote};

impl Remote {
    /// The one header bar: mark and name, the search field, then status, the Mini/Full toggle and
    /// the window controls. `window_drag` (window.rs) makes it the title bar when the app draws
    /// its own decorations.
    pub(super) fn header(&self, window: &Window, cx: &Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let setup = self.setup_open();
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .pl(px(14.0))
            .pr(px(10.0))
            .h(px(if self.compact { 40.0 } else { 46.0 }))
            .bg(self.theme.chrome)
            .border_b_1()
            .border_color(self.theme.line)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .when(!self.compact && !setup, |brand| brand.min_w_0())
                    .items_center()
                    .gap(px(9.0))
                    .child(glyph_stroke(Glyph::Logo, 20.0, 2.2, self.theme.accent))
                    .child(
                        div()
                            .text_size(px(if self.compact { 13.0 } else { 14.0 }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .when(!self.compact && !setup, |name| name.truncate())
                            .child("Roomie Remote"),
                    ),
            )
            .when(!self.compact && !setup, |header| {
                header.child(self.search_field(width < px(592.0), cx))
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_end()
                    .gap(px(4.0))
                    .when(!setup, |right| {
                        right
                            .child(self.status_button(self.compact || width < px(472.0), cx))
                            .when(!self.compact, |right| {
                                right.child(self.integrations_button(cx))
                            })
                            .child(self.mode_toggle(!self.compact && width < px(360.0), cx))
                    })
                    .children(self.window_controls(self.csd, cx)),
            );
        self.window_drag(header, window, cx)
    }

    /// The search field is a button that opens Search; in narrow windows it is just the icon.
    fn search_field(&self, icon_only: bool, cx: &Context<Self>) -> Stateful<Div> {
        let field = header_button(self, "header-search", Intent::Search, cx)
            .h(px(30.0))
            .border_1()
            .border_color(self.theme.line)
            .rounded(px(8.0))
            .bg(self.theme.surface)
            .text_color(self.theme.dim)
            .aria_label("Search rooms and activities")
            .child(glyph(Glyph::Search, 15.0, self.theme.dim));
        if icon_only {
            return field.flex_none().w(px(30.0)).justify_center();
        }
        field
            .w(px(364.0))
            .min_w(px(150.0))
            .gap(px(8.0))
            .pl(px(10.0))
            .pr(px(6.0))
            .text_size(px(12.5))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child("Search rooms and activities"),
            )
            .child(kbd(&self.theme, "/"))
            .child(kbd(&self.theme, "Ctrl K"))
    }

    /// Connection status; a click opens the controller chooser. `dot_only` in Mini and when tight.
    fn status_button(&self, dot_only: bool, cx: &Context<Self>) -> Stateful<Div> {
        let (text, color) = if self.online {
            ("Connected", self.theme.accent)
        } else if self.offline_since.is_some() {
            ("Offline", self.theme.warn)
        } else {
            ("Connecting", self.theme.dim)
        };
        header_button(self, "status", Intent::Controller, cx)
            .h(px(28.0))
            .gap(px(7.0))
            .px(px(8.0))
            .text_color(color)
            .aria_label(format!(
                "Controller {}. Change controller",
                text.to_lowercase()
            ))
            .child(div().flex_none().size(px(7.0)).rounded_full().bg(color))
            .when(!dot_only, |button| button.child(text))
    }

    fn integrations_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        header_button(self, "integrations", Intent::Integrations, cx)
            .size(px(28.0))
            .flex_none()
            .justify_center()
            .aria_label("Integrations")
            .child(glyph(Glyph::Gear, 16.0, self.theme.text))
    }

    fn mode_toggle(&self, icon_only: bool, cx: &Context<Self>) -> Stateful<Div> {
        let (icon, text, label) = if self.compact {
            (Glyph::Full, "Full", "Show full remote")
        } else {
            (Glyph::Mini, "Mini", "Show mini remote")
        };
        header_button(self, "compact", Intent::Compact, cx)
            .h(px(28.0))
            .gap(px(6.0))
            .px(px(8.0))
            .aria_label(label)
            .child(glyph(icon, 15.0, self.theme.text))
            .when(!icon_only, |button| button.child(text))
    }

    /// The window controls part: only a close button, and only when the app draws its own
    /// decorations (`csd`); when the compositor draws them it has its own close button.
    fn window_controls(&self, csd: bool, cx: &Context<Self>) -> Option<Stateful<Div>> {
        csd.then(|| {
            header_button(self, "close-window", Intent::CloseWindow, cx)
                .flex_none()
                .size(px(26.0))
                .ml(px(4.0))
                .justify_center()
                .rounded_full()
                .bg(self.theme.raised)
                .aria_label("Close")
                .child(glyph_stroke(Glyph::Close, 12.0, 2.2, self.theme.text))
        })
    }
}

/// A flat header button that performs `intent`. It keeps the mouse-down to itself so that a
/// click on it never starts a window move in the title bar.
fn header_button(
    remote: &Remote,
    id: &'static str,
    intent: Intent,
    cx: &Context<Remote>,
) -> Stateful<Div> {
    let hover = remote.theme.selected;
    let hint = remote.hint(&intent);
    let button = div()
        .id(id)
        .flex()
        .items_center()
        .rounded(px(7.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .role(Role::Button)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| this.perform(intent.clone(), window, cx)));
    with_tooltip(button, hint)
}
