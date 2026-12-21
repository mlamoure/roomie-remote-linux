// First run / choose a controller: a full-window page under the header.
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::input::Input;

use super::glyphs::{Glyph, glyph, glyph_stroke};
use super::widgets::{kbd, tile, with_tooltip};
use super::{Intent, Overlay, Remote};

/// "4 rooms: Living Room, Kitchen, Office, Bedroom", or the first three names and "+K more".
fn rooms_summary(rooms: &[String]) -> String {
    let count = match rooms.len() {
        0 => return "No rooms".into(),
        1 => "1 room".to_owned(),
        n => format!("{n} rooms"),
    };
    let shown = if rooms.len() <= 4 { rooms.len() } else { 3 };
    let mut names = rooms[..shown].join(", ");
    if shown < rooms.len() {
        names.push_str(&format!(", +{} more", rooms.len() - shown));
    }
    format!("{count}: {names}")
}

impl Remote {
    pub(super) fn setup_open(&self) -> bool {
        self.overlay == Some(Overlay::Controller)
    }

    pub(super) fn controller_move(
        &mut self,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(last) = self.controllers.len().checked_sub(1) {
            let index = match (self.controller_cursor, up) {
                (Some(index), true) => index.saturating_sub(1),
                (Some(index), false) => (index + 1).min(last),
                (None, true) => last,
                (None, false) => 0,
            };
            self.perform(Intent::SelectController(index), window, cx);
        }
        cx.stop_propagation();
    }

    fn controller_row(&self, index: usize, cx: &Context<Self>) -> Stateful<Div> {
        let theme = &self.theme;
        let found = &self.controllers[index];
        let selected = self.controller_cursor == Some(index);
        let radio = div()
            .flex()
            .flex_none()
            .size(px(16.0))
            .items_center()
            .justify_center()
            .rounded_full()
            .border(px(1.5))
            .border_color(if selected { theme.accent } else { theme.dim })
            .when(selected, |radio| {
                radio.child(div().size(px(8.0)).rounded_full().bg(theme.accent))
            });
        let summary = rooms_summary(&found.rooms);
        let row = div()
            .id(("controller", index))
            .flex()
            .flex_none()
            .w_full()
            .h(px(56.0))
            .items_center()
            .gap(px(12.0))
            .px(px(14.0))
            .cursor_pointer()
            .role(Role::RadioButton)
            .aria_label(format!("{}, {summary}", found.host))
            .when(index > 0, |row| row.border_t_1().border_color(theme.line))
            .when(selected, |row| row.bg(theme.selected))
            .when(!selected, |row| {
                let hover = theme.raised;
                row.hover(move |style| style.bg(hover))
            })
            .child(radio)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(found.host.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(theme.dim)
                            .child(summary),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.perform(Intent::SelectController(index), window, cx)
            }));
        with_tooltip(row, self.hint(&Intent::SelectController(index)))
    }

    fn found_list(&self, cx: &Context<Self>) -> Stateful<Div> {
        let theme = &self.theme;
        let status = if self.discovering {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(glyph(Glyph::Spinner, 13.0, theme.accent).with_animation(
                    "setup-spinner",
                    Animation::new(Duration::from_secs(1)).repeat(),
                    |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
                ))
                .child("Still listening")
                .into_any_element()
        } else if self.connecting {
            div().into_any_element()
        } else {
            let label = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child("Scan again")
                .child(kbd(theme, "Ctrl R"));
            self.clickable("scan-controllers", label, Intent::Discover, cx)
                .px(px(4.0))
                .py(px(0.0))
                .into_any_element()
        };
        let heading = div()
            .flex()
            .flex_none()
            .h(px(22.0))
            .items_center()
            .justify_between()
            .px(px(2.0))
            .mb(px(6.0))
            .text_size(px(11.0))
            .text_color(theme.dim)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("FOUND ON THIS NETWORK"),
            )
            .child(div().font_weight(FontWeight::MEDIUM).child(status));
        let mut list = div()
            .flex()
            .flex_col()
            .border_1()
            .border_color(theme.line)
            .rounded(px(10.0))
            .bg(theme.chrome)
            .overflow_hidden();
        if self.controllers.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .h(px(56.0))
                    .items_center()
                    .px(px(14.0))
                    .text_color(theme.dim)
                    .child(if self.discovering {
                        "Listening for Roomie controllers…"
                    } else {
                        "No controllers found on this network."
                    }),
            );
        }
        for index in 0..self.controllers.len() {
            list = list.child(self.controller_row(index, cx));
        }
        div()
            .flex()
            .flex_col()
            .id("found-controllers")
            .role(Role::RadioGroup)
            .aria_label("Controllers found on this network")
            .child(heading)
            .child(list)
    }

    fn address_field(&self, cx: &Context<Self>) -> Div {
        let theme = &self.theme;
        let empty = self.controller_input.read(cx).value().trim().is_empty();
        let (fill, ink) = (theme.accent, theme.onaccent);
        let connect = div()
            .id("connect-controller")
            .flex()
            .flex_none()
            .h(px(38.0))
            .px(px(20.0))
            .items_center()
            .rounded(px(9.0))
            .bg(fill)
            .text_color(ink)
            .font_weight(FontWeight::SEMIBOLD)
            .role(Role::Button)
            .child(if self.connecting {
                "Connecting…"
            } else {
                "Connect"
            });
        let connect = if self.connecting || empty {
            with_tooltip(
                connect.opacity(0.5),
                if self.connecting {
                    "Connecting to controller"
                } else {
                    "Choose a controller or enter its address"
                },
            )
        } else {
            with_tooltip(
                connect
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.perform(Intent::ConnectController, window, cx)
                    })),
                self.hint(&Intent::ConnectController),
            )
        };
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .mt(px(18.0))
                    .mb(px(6.0))
                    .text_size(px(12.0))
                    .text_color(theme.dim)
                    .child("Or enter its address"),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(38.0))
                            .items_center()
                            .px(px(6.0))
                            .border_1()
                            .border_color(if self.controller_message.is_empty() {
                                theme.line
                            } else {
                                theme.warn
                            })
                            .rounded(px(9.0))
                            .bg(theme.chrome)
                            .child(
                                Input::new(&self.controller_input)
                                    .appearance(false)
                                    .text_size(px(13.0))
                                    .aria_label(
                                        "Controller hostname or IP address and optional port",
                                    ),
                            ),
                    )
                    .child(connect),
            )
            .when(!self.controller_message.is_empty(), |field| {
                field.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .mt(px(8.0))
                        .text_size(px(12.5))
                        .text_color(theme.warn)
                        .id("setup-error")
                        .role(Role::Alert)
                        .child(glyph(Glyph::Alert, 14.0, theme.warn))
                        .child(div().min_w_0().child(self.controller_message.clone())),
                )
            })
    }

    fn setup_help(&self) -> Div {
        let theme = &self.theme;
        let mut causes = div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .mt(px(6.0))
            .text_color(theme.dim);
        for cause in [
            "Turn on Local Network Control in Roomie's settings on the controller.",
            "Use the same network. Guest Wi-Fi and separate VLANs hide it.",
            "Allow UDP port 47148 through this computer's firewall, or type the address.",
        ] {
            causes = causes.child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(div().flex_none().pl(px(4.0)).child("•"))
                    .child(div().min_w_0().child(cause)),
            );
        }
        div()
            .mt(px(20.0))
            .px(px(14.0))
            .py(px(12.0))
            .border_1()
            .border_color(theme.line)
            .rounded(px(10.0))
            .text_size(px(12.5))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Don't see your controller?"),
            )
            .child(causes)
    }

    pub(super) fn setup_page(&self, cx: &Context<Self>) -> Stateful<Div> {
        let theme = &self.theme;
        let back = self.can_close_controller().then(|| {
            let label = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(glyph(Glyph::Left, 14.0, theme.text))
                .child("Back")
                .child(kbd(theme, "Esc"));
            self.clickable("close-controller", label, Intent::Close, cx)
                .px(px(6.0))
                .mb(px(14.0))
                .role(Role::Button)
                .aria_label("Back to the remote")
        });
        let column =
            div()
                .flex()
                .flex_col()
                .w(px(480.0))
                .max_w_full()
                .children(back.map(|back| div().flex().child(back)))
                .child(tile(theme, 44.0).bg(theme.onaccent).child(glyph_stroke(
                    Glyph::Logo,
                    22.0,
                    2.2,
                    theme.accent,
                )))
                .child(
                    div()
                        .mt(px(14.0))
                        .mb(px(6.0))
                        .text_size(px(20.0))
                        .line_height(relative(1.3))
                        .font_weight(FontWeight::SEMIBOLD)
                        .id("setup-heading")
                        .role(Role::Heading)
                        .child(if self.controller.is_some() {
                            "Change controller"
                        } else {
                            "Connect to your Roomie controller"
                        }),
                )
                .child(div().mb(px(20.0)).text_color(theme.dim).child(
                    if self.controller.is_some() {
                        "Every command goes through a Roomie Primary Controller on your network. \
                     Pick the one this remote should use."
                    } else {
                        "Every command goes through a Roomie Primary Controller on your network. \
                     Pick yours to get started."
                    },
                ))
                .child(self.found_list(cx))
                .child(self.address_field(cx))
                .child(self.setup_help());
        div()
            .id("setup-page")
            .flex()
            .flex_1()
            .min_h_0()
            .justify_center()
            .px(px(16.0))
            .py(px(34.0))
            .bg(theme.surface)
            .overflow_y_scroll()
            .track_scroll(&self.controller_scroll)
            .child(column)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/setup.rs"]
mod tests;
