use gpui::prelude::FluentBuilder;
use gpui::*;

use super::glyphs::{Glyph, glyph_stroke};
use super::widgets::{kbd, spinner, with_tooltip};
use super::{Intent, Remote};

impl Remote {
    /// The status line. The first that applies: a failed command (the whole bar turns `warn`, with
    /// Dismiss), offline, a start in progress, "Sent to ..." after an accepted press, a notice, and
    /// otherwise the key hints. `wide` adds the Back hint; without the room list (not `wide`)
    /// the hints start with how to reach the other rooms.
    pub(super) fn footer(&self, wide: bool, cx: &Context<Self>) -> Div {
        let failed = self.failure.as_ref().map(|(sentence, _)| sentence.clone());
        let (bg, ink) = if failed.is_some() {
            (self.theme.warnbg, self.theme.warn)
        } else {
            (self.theme.chrome, self.theme.dim)
        };
        let line = div()
            .id("footer-status")
            .role(Role::Status)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(7.0))
            .overflow_hidden()
            .whitespace_nowrap();
        let line = if let Some(sentence) = failed {
            line.child(glyph_stroke(Glyph::Alert, 15.0, 2.0, ink))
                .child(text(sentence).font_weight(FontWeight::MEDIUM))
        } else if self.offline_since.is_some() {
            line.child(glyph_stroke(Glyph::Offline, 14.0, 2.0, ink))
                .child(text(format!(
                    "Offline since {}. Reconnects by itself.",
                    self.offline_clock
                )))
        } else if let Some(name) = self.starting_name() {
            line.child(spinner("footer-spinner", 14.0, self.theme.accent))
                .child(
                    text(format!(
                        "Starting {name}. Controls return when Roomie reports it running."
                    ))
                    .text_color(self.theme.text),
                )
        } else if let Some((sent, _)) = &self.sent {
            line.child(glyph_stroke(Glyph::Check, 14.0, 2.4, self.theme.ok))
                .child(text(sent.clone()))
        } else if !self.feedback.is_empty() {
            line.child(text(self.feedback.clone()))
        } else {
            line.when(!wide, |line| {
                line.child(kbd(&self.theme, "/")).child("Rooms")
            })
            .child(kbd(&self.theme, "Arrows"))
            .child("Navigate")
            .child(kbd(&self.theme, "Enter"))
            .child("Select")
            .when(wide, |line| {
                line.child(kbd(&self.theme, "Backspace")).child("Back")
            })
        };
        let right = if self.failure.is_some() {
            footer_button(self, "footer-dismiss", Intent::Dismiss, ink, cx)
                .aria_label("Dismiss")
                .child("Dismiss")
        } else {
            footer_button(self, "footer-help", Intent::Help, ink, cx)
                .aria_label("Keyboard shortcuts")
                .child(kbd(&self.theme, "?"))
                .child("Shortcuts")
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .pl(px(14.0))
            .pr(px(8.0))
            .h(px(36.0))
            .bg(bg)
            .border_t_1()
            .border_color(self.theme.line)
            .text_size(px(12.0))
            .text_color(ink)
            .child(line)
            .child(right)
    }

    /// The name of the activity being started, while a start is pending.
    fn starting_name(&self) -> Option<String> {
        let (room, activity, _) = self.pending_start.as_ref()?;
        let name = self
            .rooms
            .iter()
            .find(|r| r.id == *room)
            .and_then(|r| r.activities.iter().find(|a| a.id == *activity))
            .map_or_else(|| activity.clone(), |a| a.name.clone());
        Some(name)
    }
}

fn text(content: String) -> Div {
    div().min_w_0().truncate().child(content)
}

fn footer_button(
    remote: &Remote,
    id: &'static str,
    intent: Intent,
    ink: Rgba,
    cx: &Context<Remote>,
) -> Stateful<Div> {
    let hover = remote.theme.selected;
    let hint = remote.hint(&intent);
    let button = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .h(px(26.0))
        .px(px(7.0))
        .rounded(px(6.0))
        .text_color(ink)
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .role(Role::Button)
        .hover(move |style| style.bg(hover))
        .on_click(cx.listener(move |this, _, window, cx| this.perform(intent.clone(), window, cx)));
    with_tooltip(button, hint)
}
