// Search: one list of rooms, activities and the selected room's buttons.
use std::collections::HashSet;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::Sizable;
use gpui_component::input::Input;
use roomie_linux::lexicon::{self, Category};
use roomie_linux::{Activity, Room, RoomState};

use super::glyphs::{Glyph, glyph, glyph_stroke};
use super::widgets::{kbd, status_dot, tile};
use super::{Intent, Remote};

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Rooms,
    Activities,
    Buttons,
}

enum Mark {
    Room(bool),
    Activity(Activity),
    Button,
}

pub(super) struct Match {
    group: Group,
    mark: Mark,
    title: String,
    context: String,
    on: bool,
    verb: &'static str,
    intent: Intent,
}

/// Rooms first, so Enter on the top result never powers anything on; buttons only once typed.
fn find(
    rooms: &[Room],
    online: bool,
    selected: Option<&Room>,
    supported: Option<&HashSet<String>>,
    query: &str,
) -> Vec<Match> {
    let query = query.trim().to_lowercase();
    let hit = |text: &str| text.to_lowercase().contains(&query);
    let mut matches = Vec::new();
    for room in rooms {
        if hit(&room.name) {
            let (on, context) = match room.state() {
                RoomState::Off => (false, "Off".to_owned()),
                RoomState::Running(activity) => (true, activity.name.clone()),
                RoomState::Unlisted(_) => (true, "On".to_owned()),
            };
            matches.push(Match {
                group: Group::Rooms,
                mark: Mark::Room(on),
                title: room.name.clone(),
                context,
                on: false,
                verb: "Switch",
                intent: Intent::Room(room.id.clone()),
            });
        }
    }
    if online {
        for room in rooms {
            for activity in &room.activities {
                if !hit(&format!("{} {}", activity.name, room.name)) {
                    continue;
                }
                let on = room.running() == Some(activity);
                matches.push(Match {
                    group: Group::Activities,
                    mark: Mark::Activity(activity.clone()),
                    title: activity.name.clone(),
                    context: room.name.clone(),
                    on,
                    // A running activity is only shown, never started again.
                    verb: if on { "Show" } else { "Start" },
                    intent: if on {
                        Intent::Room(room.id.clone())
                    } else {
                        Intent::Start(room.id.clone(), activity.id.clone())
                    },
                });
            }
        }
    }
    let running = selected
        .zip(supported)
        .filter(|_| online && !query.is_empty());
    if let Some((room, supported)) = running {
        let context = room.running().map_or("On", |activity| &activity.name);
        for (button, category, label) in lexicon::BUTTONS {
            // Powering things on or off stays with the activity controls.
            if matches!(category, Category::Power | Category::Activity)
                || !supported.contains(*button)
                || !hit(label)
            {
                continue;
            }
            matches.push(Match {
                group: Group::Buttons,
                mark: Mark::Button,
                title: (*label).to_owned(),
                context: context.to_owned(),
                on: false,
                verb: "Press",
                intent: Intent::Press(button),
            });
        }
    }
    matches
}

impl Remote {
    pub(super) fn matches(&self, cx: &App) -> Vec<Match> {
        let query = self.search.read(cx).value();
        let room = self.room();
        // Buttons of the selected room's running activity, as the controller reports them.
        let supported = room
            .and_then(|room| self.capabilities.get(room.current.as_ref()?))
            .map(|controls| &controls.buttons);
        find(&self.rooms, self.online, room, supported, &query)
    }

    pub(super) fn search_move(&mut self, up: bool, cx: &mut Context<Self>) {
        let matches = self.matches(cx);
        let last = matches.len().saturating_sub(1);
        self.cursor = if up {
            self.cursor.saturating_sub(1)
        } else {
            (self.cursor + 1).min(last)
        };
        // The list's children include a heading before each group.
        let headings = matches
            .iter()
            .take(self.cursor + 1)
            .enumerate()
            .filter(|(i, m)| *i == 0 || matches[i - 1].group != m.group)
            .count();
        self.search_scroll.scroll_to_item(self.cursor + headings);
        cx.notify();
        cx.stop_propagation();
    }

    pub(super) fn search_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(found) = self.matches(cx).into_iter().nth(self.cursor) {
            self.search_run(found.intent, window, cx);
        }
        cx.stop_propagation();
    }

    fn search_run(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        // Close first: perform() keeps a Press's dialog open and returns focus only without one.
        self.overlay = None;
        self.perform(intent, window, cx);
    }

    fn search_row(&self, index: usize, found: Match, cx: &Context<Self>) -> Stateful<Div> {
        let theme = &self.theme;
        let selected = index == self.cursor;
        let mark = match &found.mark {
            Mark::Room(on) => div()
                .flex()
                .flex_none()
                .w(px(26.0))
                .justify_center()
                .child(status_dot(theme, *on)),
            Mark::Activity(activity) => self.brand(activity, 26.0),
            Mark::Button => tile(theme, 26.0)
                .rounded(px(6.0))
                .border_1()
                .border_color(theme.line)
                .bg(theme.raised)
                .child(glyph(Glyph::Grid, 14.0, theme.dim)),
        };
        let small = |text: &str| {
            div()
                .flex_none()
                .text_size(px(12.0))
                .font_weight(FontWeight::NORMAL)
                .text_color(theme.dim)
                .child(text.to_owned())
        };
        let intent = found.intent;
        div()
            .id(("match", index))
            .flex()
            .flex_none()
            .w_full()
            .h(px(42.0))
            .items_center()
            .gap(px(11.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{} {}, {}", found.verb, found.title, found.context))
            .when(selected, |row| {
                row.bg(theme.selected).text_color(theme.seltext)
            })
            .when(!selected, |row| {
                let hover = theme.raised;
                row.hover(move |style| style.bg(hover))
            })
            .child(mark)
            .child(
                div()
                    .flex_shrink_1()
                    .min_w_0()
                    .truncate()
                    .child(found.title),
            )
            .child(small(&found.context).flex_1().min_w_0().truncate())
            .when(found.on, |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.ok)
                        .child("On"),
                )
            })
            .child(small(found.verb))
            .when(selected, |row| row.child(kbd(theme, "Enter")))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The dialog closes under the pointer: a double-click must not click through.
                this.guard_pointer();
                this.search_run(intent.clone(), window, cx)
            }))
    }

    pub(super) fn search_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let theme = &self.theme;
        let mut list = div()
            .id("dialog-content")
            .flex()
            .flex_col()
            .min_h_0()
            .flex_shrink_1()
            .px(px(6.0))
            .pb(px(8.0))
            .overflow_y_scroll()
            .track_scroll(&self.search_scroll);
        let matches = self.matches(cx);
        if matches.is_empty() {
            list = list.child(
                div()
                    .px(px(10.0))
                    .pt(px(14.0))
                    .pb(px(6.0))
                    .text_color(theme.dim)
                    .child("No matches"),
            );
        }
        let mut group = None;
        for (index, found) in matches.into_iter().enumerate() {
            if group != Some(found.group) {
                group = Some(found.group);
                let title = match found.group {
                    Group::Rooms => "ROOMS".to_owned(),
                    Group::Activities => "ACTIVITIES".to_owned(),
                    Group::Buttons => format!(
                        "BUTTONS IN {}",
                        self.room()
                            .map(|room| room.name.to_uppercase())
                            .unwrap_or_default()
                    ),
                };
                list = list.child(
                    div()
                        .flex_none()
                        .px(px(10.0))
                        .pt(px(10.0))
                        .pb(px(4.0))
                        .truncate()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.dim)
                        .child(title),
                );
            }
            list = list.child(self.search_row(index, found, cx));
        }
        let footer = div()
            .flex()
            .flex_none()
            .h(px(34.0))
            .items_center()
            .gap(px(7.0))
            .px(px(14.0))
            .border_t_1()
            .border_color(theme.line)
            .text_size(px(12.0))
            .text_color(theme.dim)
            .whitespace_nowrap()
            .overflow_hidden()
            .child(kbd(theme, "Up"))
            .child(kbd(theme, "Down"))
            .child("Choose")
            .child(kbd(theme, "Enter"))
            .child("Run")
            .child(div().flex_1())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child("Starting an activity powers equipment on"),
            );
        div()
            .id("search-dialog")
            .w(px(540.0))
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
            .role(Role::Dialog)
            .aria_label("Search")
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(px(50.0))
                    .items_center()
                    .gap(px(0.0))
                    .px(px(14.0))
                    .border_b_1()
                    .border_color(theme.line)
                    .child(glyph_stroke(Glyph::Search, 16.0, 1.8, theme.dim))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.search)
                                .appearance(false)
                                .large()
                                .text_size(px(15.0))
                                .aria_label("Search rooms, activities and buttons"),
                        ),
                    )
                    .child(kbd(theme, "Esc")),
            )
            .child(list)
            .child(footer)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/search.rs"]
mod tests;
