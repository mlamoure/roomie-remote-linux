// The Shortcuts overlay, drawn from keymap::SHORTCUTS.
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::glyphs::{Glyph, glyph_stroke};
use super::keymap::{OFF_NOTE, RIGHT_COLUMN, SHORTCUTS, Shortcut};
use super::widgets::kbd;
use super::{Intent, Remote};

impl Remote {
    pub(super) fn help_dialog(&self, cx: &Context<Self>) -> Div {
        let theme = &self.theme;
        let head = div()
            .flex()
            .flex_none()
            .h(px(48.0))
            .items_center()
            .justify_between()
            .pl(px(18.0))
            .pr(px(12.0))
            .border_b_1()
            .border_color(theme.line)
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Keyboard shortcuts"),
            )
            .child(
                div()
                    .id("close-shortcuts")
                    .role(Role::Button)
                    .aria_label("Close")
                    .flex()
                    .size(px(26.0))
                    .items_center()
                    .justify_center()
                    .rounded(px(13.0))
                    .bg(theme.raised)
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.line))
                    .child(glyph_stroke(Glyph::Close, 12.0, 2.2, theme.text))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.guard_pointer();
                        this.perform(Intent::Close, window, cx)
                    })),
            );
        let column = |right: bool| {
            let mut column = div().flex_1().min_w(px(250.0)).flex().flex_col();
            let mut group = "";
            for shortcut in SHORTCUTS
                .iter()
                .filter(|shortcut| RIGHT_COLUMN.contains(&shortcut.group) == right)
            {
                if shortcut.group != group {
                    column = column.child(self.shortcut_group(shortcut.group, group.is_empty()));
                    group = shortcut.group;
                }
                column = column.child(self.shortcut_row(shortcut));
            }
            column
        };
        let body = div()
            .id("shortcuts-content")
            .flex()
            .flex_wrap()
            .gap_x(px(36.0))
            .gap_y(px(12.0))
            .pt(px(16.0))
            .px(px(18.0))
            .pb(px(18.0))
            .overflow_y_scroll()
            .child(column(false))
            .child(
                column(true).child(
                    div()
                        .mt(px(16.0))
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(theme.dim)
                        .child(OFF_NOTE),
                ),
            );
        let dialog = div()
            .id("shortcuts")
            .role(Role::Dialog)
            .aria_label("Keyboard shortcuts")
            .w(px(640.0))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.surface)
            .border_1()
            .border_color(theme.line)
            .rounded(px(12.0))
            .shadow_lg()
            .child(head)
            .child(body);
        // The modal frame takes a plain Div.
        div().flex().max_w_full().max_h_full().child(dialog)
    }

    fn shortcut_group(&self, title: &str, first: bool) -> Div {
        div()
            .h(px(16.0))
            .when(!first, |group| group.mt(px(12.0)))
            .mb(px(4.0))
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.theme.dim)
            .child(title.to_uppercase())
    }

    fn shortcut_row(&self, shortcut: &Shortcut) -> Div {
        let mut keys = div().flex().flex_none().items_center().gap(px(5.0));
        for cap in shortcut.caps {
            keys = keys.child(match cap.strip_prefix('~') {
                Some(word) => div()
                    .text_size(px(11.5))
                    .text_color(self.theme.dim)
                    .child(word.to_owned()),
                None => kbd(&self.theme, *cap),
            });
        }
        div()
            .h(px(30.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .text_size(px(12.5))
            .child(div().whitespace_nowrap().child(shortcut.label))
            .child(keys)
    }
}
