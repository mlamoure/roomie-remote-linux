use gpui::prelude::FluentBuilder;
use gpui::*;
use roomie_linux::{Room, RoomState};

use super::glyphs::{Glyph, glyph_stroke};
use super::widgets::{heading, kbd, spinner, status_dot, with_tooltip};
use super::{Intent, Remote};

impl Remote {
    /// Rooms, then the selected room's activities. Each list scrolls by itself; rooms take at most
    /// 40% of the height so a large setup never pushes the activities out of view.
    pub(super) fn sidebar(&self, cx: &Context<Self>) -> Stateful<Div> {
        let selected = self.room();
        let rooms = div()
            .id("rooms")
            .flex()
            .flex_col()
            .flex_none()
            .max_h(relative(0.4))
            .gap(px(2.0))
            .overflow_y_scroll()
            .when(!self.online, |list| list.opacity(0.6))
            .children(self.rooms.iter().map(|room| self.room_row(room, cx)));
        let activities = div()
            .id("activities")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(2.0))
            .overflow_y_scroll();
        let activities = match selected {
            _ if self.offline_since.is_some() => {
                activities.child(note(self, "Unavailable while offline"))
            }
            Some(room) if room.activities.is_empty() => {
                activities.child(note(self, "No activities configured"))
            }
            Some(room) => activities.children(
                room.activities
                    .iter()
                    .enumerate()
                    .map(|(index, activity)| self.activity_row(room, index, cx, activity)),
            ),
            None => activities,
        };
        div()
            .id("sidebar")
            .flex()
            .flex_col()
            .w(px(264.0))
            .flex_none()
            .overflow_hidden()
            .bg(self.theme.chrome)
            .border_r_1()
            .border_color(self.theme.line)
            .px(px(10.0))
            .py(px(14.0))
            .child(heading(&self.theme, "ROOMS", None))
            .child(rooms)
            .child(
                div()
                    .flex_none()
                    .mx(px(9.0))
                    .my(px(12.0))
                    .h(px(1.0))
                    .bg(self.theme.line),
            )
            .child(
                heading(&self.theme, "ACTIVITIES", None)
                    .gap(px(12.0))
                    .children(selected.map(|room| {
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(room.name.clone())
                    })),
            )
            .child(activities)
    }

    /// One room: status dot, name, and what it runs ("Off", an activity, "On" for one that is not
    /// in its list, or "Starting"). Offline rooms keep only the hollow dot and the name.
    fn room_row(&self, room: &Room, cx: &Context<Self>) -> Stateful<Div> {
        let starting = self
            .pending_start
            .as_ref()
            .is_some_and(|(id, _, _)| *id == room.id);
        let state = room.state();
        let on = self.online && !matches!(state, RoomState::Off);
        let text = if !self.online {
            ""
        } else if starting {
            "Starting"
        } else {
            match state {
                RoomState::Off => "Off",
                RoomState::Running(activity) => activity.name.as_str(),
                RoomState::Unlisted(_) => "On",
            }
        };
        let is_selected = Some(&room.id) == self.room_id.as_ref();
        let (ink, dim) = if is_selected {
            (self.theme.seltext, self.theme.seltext)
        } else {
            (self.theme.text, self.theme.dim)
        };
        let label = if text.is_empty() {
            room.name.clone()
        } else {
            format!("{}, {text}", room.name)
        };
        row(self, format!("room-{}", room.id), is_selected)
            .h(px(34.0))
            .px(px(9.0))
            .rounded(px(7.0))
            .text_color(ink)
            .aria_label(label)
            .child(status_dot(&self.theme, on))
            .child(name(room.name.clone()))
            .child(
                div()
                    .flex_none()
                    .max_w(px(104.0))
                    .truncate()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(dim)
                    .child(text.to_owned()),
            )
            .on_click(self.clicked(Intent::Room(room.id.clone()), cx))
            .map(|row| with_tooltip(row, self.hint(&Intent::Room(room.id.clone()))))
    }

    /// One activity: icon tile, name, and `Alt n`, a check and "On", or a spinner and "Starting".
    fn activity_row(
        &self,
        room: &Room,
        index: usize,
        cx: &Context<Self>,
        activity: &roomie_linux::Activity,
    ) -> Stateful<Div> {
        let pending = self
            .pending_start
            .as_ref()
            .filter(|(r, _, _)| *r == room.id);
        let starting = pending.is_some_and(|(_, a, _)| activity.id == *a);
        // While another activity starts, the one it replaces is no longer shown as on.
        let running = pending.is_none() && room.running() == Some(activity);
        let highlighted = running || starting;
        let ink = if highlighted {
            self.theme.seltext
        } else {
            self.theme.text
        };
        let state = |icon: AnyElement, text: &'static str| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(if starting { 6.0 } else { 5.0 }))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon)
                .child(text)
        };
        let right = if starting {
            Some(state(
                spinner(format!("starting-{}", activity.id), 13.0, ink).into_any_element(),
                "Starting",
            ))
        } else if running {
            Some(state(
                glyph_stroke(Glyph::Check, 14.0, 2.4, ink).into_any_element(),
                "On",
            ))
        } else if index < 9 {
            Some(kbd(&self.theme, format!("Alt {}", index + 1)))
        } else {
            None
        };
        let intent = Intent::Start(room.id.clone(), activity.id.clone());
        let label = match (starting, running) {
            (true, _) => format!("{}, starting", activity.name),
            (_, true) => format!("{}, on", activity.name),
            _ => activity.name.clone(),
        };
        row(self, format!("activity-{}", activity.id), highlighted)
            .h(px(40.0))
            .pl(px(6.0))
            .pr(px(9.0))
            .rounded(px(8.0))
            .text_color(ink)
            .aria_label(label)
            .child(self.brand(activity, 28.0))
            .child(name(activity.name.clone()))
            .children(right)
            .on_click(self.clicked(intent.clone(), cx))
            .map(|row| with_tooltip(row, self.hint(&intent)))
    }

    /// Performs `intent` on click. Shift+click on an activity runs it even when it is already on;
    /// otherwise perform() refuses that with a notice, as it refuses a second start.
    fn clicked(
        &self,
        intent: Intent,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, event: &ClickEvent, window, cx| {
            if this.pointer_blocked() {
                return;
            }
            let intent = match &intent {
                Intent::Start(room, activity) if event.modifiers().shift => {
                    Intent::StartAgain(room.clone(), activity.clone())
                }
                intent => intent.clone(),
            };
            this.perform(intent, window, cx);
        })
    }
}

/// A sidebar row: one line, hover and selected fills.
fn row(remote: &Remote, id: String, selected: bool) -> Stateful<Div> {
    let hover = remote.theme.selected;
    div()
        .id(ElementId::Name(id.into()))
        .flex()
        .flex_none()
        .w_full()
        .items_center()
        .gap(px(10.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .role(Role::Button)
        .hover(move |style| style.bg(hover))
        .when(selected, |row| row.bg(remote.theme.selected))
}

fn name(text: String) -> Div {
    div().flex_1().min_w_0().truncate().child(text)
}

fn note(remote: &Remote, text: &'static str) -> Div {
    div()
        .px(px(9.0))
        .py(px(4.0))
        .text_size(px(12.0))
        .text_color(remote.theme.dim)
        .child(text)
}
