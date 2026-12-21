use std::time::Instant;

use gpui::*;

use super::glyphs::{Glyph, glyph};
use super::widgets::spinner;
use super::{Intent, Remote};

/// The local wall-clock time, as "9:42 PM".
pub(super) fn clock() -> String {
    jiff::Zoned::now().strftime("%-I:%M %p").to_string()
}

impl Remote {
    /// Shown in place of the remote while the controller does not answer. The worker keeps
    /// retrying by itself and never replays commands; this only explains that and counts down.
    pub(super) fn offline(&self, cx: &Context<Self>) -> Div {
        let host = self.controller.as_deref().unwrap_or("The controller");
        let seconds = self
            .retry_at
            .map(|at| {
                at.saturating_duration_since(Instant::now())
                    .as_secs_f32()
                    .ceil() as u64
            })
            .unwrap_or(0);
        let countdown = match seconds {
            0 => "Trying again now".to_owned(),
            1 => "Trying again in 1 second".to_owned(),
            n => format!("Trying again in {n} seconds"),
        };
        let button =
            |id: &'static str, label: &'static str, intent: Intent, primary: bool| {
                let (fill, border, ink) = if primary {
                    (self.theme.accent, self.theme.accent, self.theme.onaccent)
                } else {
                    (self.theme.raised, self.theme.line, self.theme.text)
                };
                let pressed = self.theme.accent;
                let onaccent = self.theme.onaccent;
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .h(px(38.0))
                    .px(px(if primary { 18.0 } else { 16.0 }))
                    .border_1()
                    .border_color(border)
                    .rounded(px(9.0))
                    .bg(fill)
                    .text_color(ink)
                    .font_weight(if primary {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(label)
                    .active(move |style| style.top(px(2.0)).bg(pressed).text_color(onaccent))
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.perform(intent.clone(), window, cx)
                    }))
            };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .px(px(28.0))
            .py(px(20.0))
            .bg(self.theme.surface)
            .text_center()
            .child(glyph(Glyph::Offline, 38.0, self.theme.warn))
            .child(
                div()
                    .mt(px(6.0))
                    .text_size(px(19.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Can't reach the controller"),
            )
            .child(
                div()
                    .max_w(px(380.0))
                    .text_color(self.theme.dim)
                    .child(format!(
                        // No rooms yet means it has not answered since the app started.
                        "{host} {} {}. Controls are paused and nothing is queued.",
                        if self.rooms.is_empty() {
                            "hasn't answered since"
                        } else {
                            "stopped answering at"
                        },
                        self.offline_clock
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .mt(px(6.0))
                    .text_size(px(12.0))
                    .child(spinner("offline-spinner", 14.0, self.theme.accent))
                    .child(countdown),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(10.0))
                    .mt(px(10.0))
                    .child(button("offline-retry", "Retry now", Intent::Refresh, true))
                    .child(button(
                        "offline-change",
                        "Change controller",
                        Intent::Controller,
                        false,
                    )),
            )
            .child(
                div()
                    .mt(px(14.0))
                    .max_w(px(420.0))
                    .text_size(px(11.5))
                    .text_color(self.theme.dim)
                    .child(format!("Last error: {}", self.last_error)),
            )
    }
}
