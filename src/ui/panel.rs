// The remote panel: title row, key bank, the More panel, room states (off, no activities,
// starting, unlisted) and the Mini layout. Key presses, the keyboard flash and mouse
// hold-to-repeat live here too, so every key draws its pressed look from one place.
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::*;
use roomie_linux::{Activity, Room, RoomState, base_id, lexicon};

use super::glyphs::{Glyph, glyph, glyph_stroke};
use super::keymap::{button_hint, legend};
use super::widgets::{KeyLook, icon_label, kbd, keycap, tile, with_tooltip};
use super::{Intent, Remote};
use crate::backend::Command;

/// Buttons that repeat while the key or mouse button is held.
pub(super) const REPEATABLE: &[&str] = &[
    "Up",
    "Down",
    "Left",
    "Right",
    "VolumeUp",
    "VolumeDown",
    "ChannelUp",
    "ChannelDown",
];
const FLASH: Duration = Duration::from_millis(140);
const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(180);
/// The longest one hold repeats, mouse or keyboard: a last safety net against a release that
/// never arrives.
pub(super) const HOLD_LIMIT: Duration = Duration::from_secs(8);
const START_TIMEOUT: Duration = Duration::from_secs(45);
/// Below this panel width the More panel and the activity tiles use one column.
const NARROW: f32 = 480.0;
/// The window width from which the sidebar shows, and the sidebar's width (sidebar.rs).
const SIDEBAR_FROM: f32 = 681.0;
const SIDEBAR: f32 = 264.0;

/// What the panel shows for the selected room.
enum View<'a> {
    Remote {
        activity: Option<&'a Activity>,
        starting: Option<&'a Activity>,
    },
    Off,
    Empty,
}

impl Remote {
    /// Shows `button` pressed for a moment, as when its keyboard key is pressed.
    pub(super) fn flash(&mut self, button: &str, cx: &mut Context<Self>) {
        let until = Instant::now() + FLASH;
        self.pressed = Some((button.to_owned(), until));
        cx.notify();
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(FLASH).await;
            view.update(cx, |this, cx| {
                if this.pressed.as_ref().is_some_and(|(_, at)| *at == until) {
                    this.pressed = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn is_pressed(&self, button: &str) -> bool {
        self.held.as_ref().is_some_and(|(held, _)| held == button)
            // A repeatable key stays pressed while its keyboard key is held down.
            || self.key_repeat.is_some_and(|(key, _, _)| key == button)
            || self
                .pressed
                .as_ref()
                .is_some_and(|(pressed, until)| pressed == button && Instant::now() < *until)
    }

    /// What a hold-to-repeat depends on: the selected room, what it runs, and which keys are on
    /// screen. None while a repeat must not go out at all (offline, a dialog or the setup page
    /// open, the window not focused, a start pending).
    pub(super) fn hold_context(&self) -> Option<(String, Option<String>, bool, bool)> {
        let room = self.room()?;
        (self.online
            && self.offline_since.is_none()
            && self.overlay.is_none()
            && self.active
            && !self.starting(room))
        .then(|| {
            (
                room.id.clone(),
                room.current.clone(),
                self.more_open,
                self.compact,
            )
        })
    }

    /// Mouse down on a key: drawn pressed until release. A repeatable key is pressed now and then
    /// repeated (one tap per tick, never queued behind a slow controller) while it stays held
    /// and nothing it depends on changed.
    pub(super) fn hold(
        &mut self,
        button: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pointer_blocked() {
            return;
        }
        let started = Instant::now();
        self.held = Some((button.to_owned(), started));
        cx.notify();
        if !REPEATABLE.contains(&button) {
            return;
        }
        self.perform(Intent::Press(button), window, cx);
        let Some(context) = self.hold_context() else {
            return;
        };
        cx.spawn(async move |view, cx| {
            let mut wait = REPEAT_DELAY;
            loop {
                cx.background_executor().timer(wait).await;
                wait = REPEAT_EVERY;
                let held = view.update(cx, |this, cx| {
                    if this.held.as_ref().is_none_or(|(_, at)| *at != started) {
                        return false;
                    }
                    // Every tick re-checks the hold: the key must still be on screen and mean
                    // what it meant when the button went down. Otherwise stop, never resume.
                    let target = this.target(button);
                    if started.elapsed() >= HOLD_LIMIT
                        || this.hold_context().as_ref() != Some(&context)
                        || target.is_none()
                    {
                        this.release(cx);
                        return false;
                    }
                    if let Some((room, button)) = target {
                        this.send(Command::Repeat(room, button));
                    }
                    true
                });
                if !held.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn release(&mut self, cx: &mut Context<Self>) {
        if self.held.take().is_some() {
            cx.notify();
        }
    }

    /// The room and the controller's button name for a press of `button`, if it can be sent now.
    pub(super) fn target(&self, button: &str) -> Option<(String, String)> {
        let off = button == "ActivityOff";
        let room = self.room().filter(|room| {
            self.online
                // Off also works while a start is pending in a room that was off.
                && (room.current.is_some() || off && self.starting(room))
                && self.supports(room, button)
                && (off || !self.starting(room))
        })?;
        let resolved = room
            .current
            .as_ref()
            .and_then(|id| self.capabilities.get(id))
            .map_or(button, |controls| controls.resolve(button));
        Some((room.id.clone(), resolved.to_owned()))
    }

    /// Records a sent start so the panel shows Starting until the controller reports the activity
    /// running, the start fails, or 45 s pass.
    pub(super) fn start_pending(&mut self, room: &str, activity: &str, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.pending_start = Some((room.to_owned(), activity.to_owned(), started));
        self.more_open = false;
        self.held = None;
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(START_TIMEOUT).await;
            view.update(cx, |this, cx| {
                let Some((room, activity, at)) = this.pending_start.take() else {
                    return;
                };
                if at != started {
                    this.pending_start = Some((room, activity, at));
                    return;
                }
                let name = this
                    .rooms
                    .iter()
                    .find(|r| r.id == room)
                    .and_then(|r| r.activities.iter().find(|a| a.id == activity))
                    .map_or(activity.clone(), |a| a.name.clone());
                this.notice(format!("Roomie has not reported {name} running yet."));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ends the Starting state once the controller reports that activity running. A toggle
    /// activity (`X+`) may be reported bare or with either suffix: any of them acknowledges the
    /// start, and the panel then shows what the controller reported (room.state()).
    pub(super) fn resolve_pending(&mut self) {
        let Some((room, activity, _)) = &self.pending_start else {
            return;
        };
        let running = self
            .rooms
            .iter()
            .find(|r| &r.id == room)
            .and_then(|r| r.current.as_deref())
            .is_some_and(|current| base_id(current) == base_id(activity));
        if running {
            self.pending_start = None;
        }
    }

    fn starting(&self, room: &Room) -> bool {
        self.pending_start
            .as_ref()
            .is_some_and(|(id, _, _)| *id == room.id)
    }

    fn view<'a>(&'a self, room: &'a Room) -> View<'a> {
        if let Some((_, id, _)) = self.pending_start.as_ref().filter(|_| self.starting(room)) {
            let starting = room.activities.iter().find(|a| &a.id == id);
            return View::Remote {
                activity: starting,
                starting,
            };
        }
        match room.state() {
            RoomState::Running(activity) => View::Remote {
                activity: Some(activity),
                starting: None,
            },
            RoomState::Unlisted(_) => View::Remote {
                activity: None,
                starting: None,
            },
            RoomState::Off if room.activities.is_empty() => View::Empty,
            RoomState::Off => View::Off,
        }
    }

    /// A keycap for `button`, with its legend, pressed look, tooltip and handlers. `content` gets
    /// the ink colour (icons do not inherit text colour). `inert` keys (Starting) do nothing.
    #[allow(clippy::too_many_arguments)]
    fn remote_key(
        &self,
        room: &Room,
        button: &'static str,
        aria: &str,
        mut look: KeyLook,
        legends: bool,
        content: impl FnOnce(Rgba) -> AnyElement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let inert = self.starting(room);
        let supported = self.supports(room, button);
        look.disabled = !supported;
        look.pressed = supported && !inert && self.is_pressed(button);
        if legends {
            look.legend = legend(button).map(Into::into);
        }
        let ink = if look.pressed || look.primary {
            self.theme.onaccent
        } else {
            self.theme.text
        };
        let key = keycap(&self.theme, button, look, content(ink))
            .role(Role::Button)
            .aria_label(aria.to_owned());
        if inert {
            return key;
        }
        let key = with_tooltip(key, button_hint(button, supported));
        if !supported {
            return key;
        }
        self.press_handlers(key, button, cx)
    }

    fn press_handlers(
        &self,
        element: Stateful<Div>,
        button: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        element
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.hold(button, window, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.release(cx)),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !hovered && this.held.as_ref().is_some_and(|(held, _)| held == button) {
                    this.release(cx);
                }
            }))
            .when(!REPEATABLE.contains(&button), |element| {
                element.on_click(cx.listener(move |this, _, window, cx| {
                    if !this.pointer_blocked() {
                        this.perform(Intent::Press(button), window, cx)
                    }
                }))
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn icon_key(
        &self,
        room: &Room,
        button: &'static str,
        aria: &str,
        icon: Glyph,
        size: f32,
        look: KeyLook,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let legends = !self.compact;
        self.remote_key(
            room,
            button,
            aria,
            look,
            legends,
            |ink| glyph(icon, size, ink).into_any_element(),
            cx,
        )
    }

    fn labelled_key(
        &self,
        room: &Room,
        button: &'static str,
        aria: &str,
        icon: Glyph,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let legends = !self.compact;
        self.remote_key(
            room,
            button,
            aria,
            KeyLook::default(),
            legends,
            |ink| icon_label(icon, 17.0, label, ink).into_any_element(),
            cx,
        )
    }

    fn transport(&self, room: &Room, height: f32, cx: &Context<Self>) -> Div {
        let keys = [
            ("PreviousTrack", "Previous track", Glyph::Prev),
            ("Rewind", "Rewind", Glyph::Rewind),
            ("PlayPause", "Play or pause", Glyph::PlayPause),
            ("FastForward", "Fast forward", Glyph::FastForward),
            ("NextTrack", "Next track", Glyph::Next),
        ];
        // The pill keeps a fixed share of the row (136 of 380 full, 92 of 352 in Mini).
        let pill = if self.compact { 0.26 } else { 0.36 };
        div()
            .flex()
            .flex_none()
            .w_full()
            .gap(px(10.0))
            .children(keys.into_iter().map(|(button, aria, icon)| {
                let primary = button == "PlayPause";
                let look = KeyLook {
                    primary,
                    pill: primary,
                    height,
                    ..KeyLook::default()
                };
                let size = if primary { 24.0 } else { 18.0 };
                self.icon_key(room, button, aria, icon, size, look, cx)
                    .when(primary, |key| key.flex_none().w(relative(pill)))
            }))
    }

    fn volume_row(&self, room: &Room, height: f32, cx: &Context<Self>) -> Div {
        let look = KeyLook {
            height,
            ..KeyLook::default()
        };
        let mute = self.remote_key(
            room,
            "VolumeMuteToggle",
            "Mute or unmute",
            look.clone(),
            !self.compact,
            |ink| icon_label(Glyph::Mute, 17.0, "Mute", ink).into_any_element(),
            cx,
        );
        let step = |button, aria, icon| {
            self.remote_key(
                room,
                button,
                aria,
                look.clone(),
                !self.compact,
                |ink| glyph_stroke(icon, 20.0, 2.2, ink).into_any_element(),
                cx,
            )
        };
        div()
            .flex()
            .flex_none()
            .w_full()
            .gap(px(10.0))
            .child(step("VolumeDown", "Volume down", Glyph::Minus))
            .child(step("VolumeUp", "Volume up", Glyph::Plus))
            // 104 of 380 in the full panel, of 352 in Mini.
            .child(
                mute.flex_none()
                    .w(relative(if self.compact { 0.3 } else { 0.274 })),
            )
    }

    fn pad(&self, room: &Room, cx: &Context<Self>) -> Div {
        let mut pad = div()
            .relative()
            .flex_none()
            .size(px(204.0))
            .mt(px(6.0))
            .mb(px(10.0))
            .rounded_full()
            .bg(self.theme.pad)
            // GPUI paints shadows in order, so the drop shadow goes first and the well ring on top.
            .shadow(vec![
                BoxShadow {
                    color: hsla(0.0, 0.0, 0.0, 0.28),
                    offset: point(px(0.0), px(10.0)),
                    blur_radius: px(22.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
                BoxShadow {
                    color: self.theme.well.into(),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(6.0),
                    inset: false,
                },
            ]);
        let inert = self.starting(room);
        for (button, aria, icon, x, y) in [
            ("Up", "Move up", Some(Glyph::Up), 74.0, 6.0),
            ("Right", "Move right", Some(Glyph::Right), 142.0, 74.0),
            ("Down", "Move down", Some(Glyph::Down), 74.0, 142.0),
            ("Left", "Move left", Some(Glyph::Left), 6.0, 74.0),
            ("Select", "Select", None, 60.0, 60.0),
        ] {
            let supported = self.supports(room, button);
            let pressed = supported && !inert && self.is_pressed(button);
            let ok = icon.is_none();
            let ink = if pressed || ok {
                self.theme.onaccent
            } else {
                self.theme.text
            };
            let content = match icon {
                Some(icon) => glyph_stroke(icon, 26.0, 2.4, ink).into_any_element(),
                None => "OK".into_any_element(),
            };
            let size = if ok { 84.0 } else { 56.0 };
            let (accent, hover) = (self.theme.accent, self.theme.raised);
            let control = div()
                .id(button)
                .absolute()
                .left(px(x))
                .top(px(y))
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .child(content)
                .role(Role::Button)
                .aria_label(aria)
                .when(ok, |control| {
                    control
                        .border(px(5.0))
                        .border_color(self.theme.well)
                        .bg(self.theme.accent)
                        .text_color(self.theme.onaccent)
                        .text_size(px(16.0))
                        .font_weight(FontWeight::BOLD)
                })
                .when(!supported, |control| control.opacity(0.4))
                .when(supported && !inert, |control| {
                    control
                        .cursor_pointer()
                        .when(!ok, |control| control.hover(move |style| style.bg(hover)))
                        .active(move |style| style.bg(accent))
                })
                .when(pressed, |control| control.bg(accent));
            let control = if inert {
                control
            } else if supported {
                self.press_handlers(with_tooltip(control, button_hint(button, true)), button, cx)
            } else {
                with_tooltip(control, button_hint(button, false))
            };
            pad = pad.child(control);
        }
        pad
    }

    /// Up to four extras the activity supports, then More when it has anything to show.
    fn quick_row(&self, room: &Room, cx: &Context<Self>) -> Option<Div> {
        let controls = room
            .current
            .as_ref()
            .and_then(|id| self.capabilities.get(id))?;
        let extras = lexicon::quick_row(&controls.buttons);
        let more = !lexicon::more_groups(&controls.buttons).is_empty();
        if extras.is_empty() && !more {
            return None;
        }
        let look = KeyLook {
            height: 36.0,
            font_size: 12.0,
            ..KeyLook::default()
        };
        let keys = extras.into_iter().map(|button| {
            let label = lexicon::label(button);
            self.remote_key(
                room,
                button,
                label,
                look.clone(),
                false,
                |ink| match button {
                    "ChannelDown" => icon_label(Glyph::Down, 14.0, "CH", ink).into_any_element(),
                    "ChannelUp" => icon_label(Glyph::Up, 14.0, "CH", ink).into_any_element(),
                    _ => div().truncate().child(label).into_any_element(),
                },
                cx,
            )
        });
        let more = more.then(|| {
            let key = keycap(
                &self.theme,
                "more",
                look.clone(),
                icon_label(Glyph::Grid, 14.0, "More", self.theme.text),
            )
            .role(Role::Button)
            .aria_label("More buttons");
            if self.starting(room) {
                key
            } else {
                with_tooltip(key, "More buttons for this activity").on_click(
                    cx.listener(|this, _, window, cx| this.perform(Intent::More(true), window, cx)),
                )
            }
        });
        Some(
            div()
                .flex()
                .flex_none()
                .w_full()
                .gap(px(8.0))
                .children(keys)
                .children(more),
        )
    }

    fn bank(&self, room: &Room, cx: &Context<Self>) -> Div {
        let quick = self.quick_row(room, cx);
        let nav = div()
            .flex()
            .flex_none()
            .w_full()
            .gap(px(10.0))
            .child(self.labelled_key(room, "Back", "Go back", Glyph::Back, "Back", cx))
            .child(self.labelled_key(room, "Home", "Go home", Glyph::Home, "Home", cx))
            .child(self.labelled_key(room, "Menu", "Open menu", Glyph::Menu, "Menu", cx));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .w_full()
            .max_w(px(380.0))
            .mx_auto()
            .when(self.starting(room), |bank| bank.opacity(0.45))
            .child(self.pad(room, cx))
            .child(nav)
            .child(self.transport(room, 44.0, cx))
            .child(self.volume_row(room, 44.0, cx))
            .when_some(quick, |bank, quick| {
                bank.child(div().flex_none().w_full().h(px(1.0)).bg(self.theme.line))
                    .child(quick)
            })
    }

    fn more_key(&self, room: &Room, button: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        let label = lexicon::label(button);
        let look = KeyLook {
            height: 38.0,
            font_size: 12.5,
            ..KeyLook::default()
        };
        let swatch = match button {
            "Red" => Some(rgb(0xe5484d)),
            "Green" => Some(rgb(0x46a758)),
            "Yellow" => Some(rgb(0xe2b100)),
            "Blue" => Some(rgb(0x3e82f7)),
            _ => None,
        };
        self.remote_key(
            room,
            button,
            label,
            look,
            true,
            |ink| match button {
                "ChannelDown" => glyph_stroke(Glyph::Down, 17.0, 2.2, ink).into_any_element(),
                "ChannelUp" => glyph_stroke(Glyph::Up, 17.0, 2.2, ink).into_any_element(),
                "Dash" => "–".into_any_element(),
                _ => div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(7.0))
                    .when_some(swatch, |key, swatch| {
                        key.child(div().flex_none().size(px(9.0)).rounded_full().bg(swatch))
                    })
                    .child(div().truncate().child(label))
                    .into_any_element(),
            },
            cx,
        )
    }

    /// Every supported button not already on the remote, grouped as the lexicon orders them.
    fn more(&self, room: &Room, name: &str, panel_width: f32, cx: &Context<Self>) -> Div {
        let narrow = panel_width < NARROW;
        let supported = room
            .current
            .as_ref()
            .and_then(|id| self.capabilities.get(id))
            .map(|controls| lexicon::more_groups(&controls.buttons))
            .unwrap_or_default();
        let section = |title: &str, cols: usize, buttons: Vec<Option<&'static str>>| {
            let rows = buttons.chunks(cols).map(|row| {
                div()
                    .flex()
                    .gap(px(8.0))
                    .children(row.iter().map(|button| match button {
                        Some(button) => self.more_key(room, button, cx).into_any_element(),
                        None => div().flex_1().into_any_element(),
                    }))
                    .children((row.len()..cols).map(|_| div().flex_1()))
            });
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .h(px(16.0))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(self.theme.dim)
                        .child(title.to_uppercase()),
                )
                .children(rows)
        };
        let has_numbers = supported.iter().any(|group| group.title == "Numbers");
        // The left column's width, so a group whose labels would not fit uses fewer columns.
        let left_width = panel_width
            - if narrow { 32.0 } else { 56.0 }
            - if has_numbers && !narrow { 210.0 } else { 0.0 };
        let mut left = div().flex().flex_col().flex_1().min_w_0().gap(px(14.0));
        let mut numbers = None;
        for group in supported {
            if group.title == "Numbers" {
                // Keep the keypad shape: a missing digit leaves a gap instead of shifting the rest.
                let slots = [
                    "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
                    "Digit9", "Dash", "Digit0", "Enter", "Clear",
                ];
                let mut cells: Vec<_> = slots
                    .iter()
                    .map(|slot| group.buttons.contains(slot).then_some(*slot))
                    .collect();
                while cells.last() == Some(&None) {
                    cells.pop();
                }
                numbers = Some(section(group.title, 3, cells));
            } else {
                let cols = fit_columns(
                    &group.buttons,
                    if group.title == "Color" { 4 } else { 3 },
                    left_width,
                );
                let cells = group.buttons.into_iter().map(Some).collect();
                left = left.child(section(group.title, cols, cells));
            }
        }
        let back = keycap(
            &self.theme,
            "more-close",
            KeyLook {
                height: 32.0,
                font_size: 12.5,
                ..KeyLook::default()
            },
            icon_label(Glyph::Back, 15.0, "Remote", self.theme.text),
        )
        // On this short key the legend sits level with the label.
        .children(legend("Back").map(|legend| {
            div()
                .absolute()
                .top(px(9.0))
                .right(px(10.0))
                .text_size(px(10.0))
                .line_height(px(12.0))
                .text_color(self.theme.dim)
                .child(legend)
        }))
        .flex_none()
        .w(px(150.0))
        .role(Role::Button)
        .aria_label("Back to the remote");
        let back = with_tooltip(back, "Back to the remote").on_click(
            cx.listener(|this, _, window, cx| this.perform(Intent::More(false), window, cx)),
        );
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(px(32.0))
                    .my(px(14.0))
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(back)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(self.theme.dim)
                            .child(format!("Only what {name} supports is listed")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .when(narrow, |cols| cols.flex_col())
                    .items_start()
                    .gap(px(20.0))
                    .child(left.when(narrow, |left| left.w_full()))
                    .children(numbers.map(|numbers| {
                        if narrow {
                            numbers.w_full()
                        } else {
                            numbers.flex_none().w(px(190.0))
                        }
                    })),
            )
    }

    /// The tile, room name, activity name and chevron (a button that opens Search), and Off.
    fn title_row(
        &self,
        room: &Room,
        tile: Div,
        title: String,
        off: bool,
        cx: &Context<Self>,
    ) -> Div {
        let (size, big, off_h) = if self.compact {
            (40.0, 15.0, 32.0)
        } else {
            (44.0, 18.0, 36.0)
        };
        let failure = self
            .failure
            .as_ref()
            .filter(|_| self.compact)
            .map(|(line, _)| line.clone());
        let small = div()
            .text_size(px(12.0))
            .truncate()
            .text_color(if failure.is_some() {
                self.theme.warn
            } else {
                self.theme.dim
            })
            .child(failure.unwrap_or_else(|| room.name.clone()));
        let picker = div()
            .id("activity-picker")
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(12.0))
            .pr(px(10.0))
            .rounded(px(11.0))
            .cursor_pointer()
            .hover(|style| style.opacity(0.85))
            .role(Role::Button)
            .aria_label(format!("{}, {title}. Switch room or activity", room.name))
            .child(tile)
            .child(
                div().flex().flex_col().min_w_0().child(small).child(
                    div()
                        .text_size(px(big))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(relative(1.25))
                        .truncate()
                        .child(title),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .child(glyph_stroke(Glyph::Down, 16.0, 2.0, self.theme.dim)),
            )
            .on_click(cx.listener(|this, _, window, cx| this.perform(Intent::Search, window, cx)));
        let picker = with_tooltip(picker, self.hint(&Intent::Search));
        div()
            .flex()
            .flex_none()
            .h(px(size))
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(picker)
            .when(off, |row| {
                let (warn, hover) = (self.theme.warn, self.theme.warn);
                let button = div()
                    .id("power")
                    .flex()
                    .flex_none()
                    .h(px(off_h))
                    .items_center()
                    .gap(px(7.0))
                    .px(px(14.0))
                    .border_1()
                    .border_color(transparent_black())
                    .rounded(px(9.0))
                    .bg(self.theme.warnbg)
                    .text_color(warn)
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(move |style| style.border_color(hover))
                    .role(Role::Button)
                    .aria_label(format!("Turn off {}", room.name))
                    .child(glyph_stroke(Glyph::Power, 16.0, 2.0, warn))
                    .child("Off")
                    .on_click(cx.listener(|this, _, window, cx| {
                        if !this.pointer_blocked() {
                            this.perform(Intent::Press("ActivityOff"), window, cx)
                        }
                    }));
                row.child(with_tooltip(button, button_hint("ActivityOff", true)))
            })
    }

    /// The tile used when no listed activity matches: the default activity icon.
    fn default_tile(&self, size: f32) -> Div {
        let unknown = Activity {
            id: String::new(),
            name: String::new(),
            icon: None,
        };
        self.brand(&unknown, size)
    }

    fn power_tile(&self, size: f32) -> Div {
        tile(&self.theme, size).child(glyph_stroke(Glyph::Power, size / 2.0, 2.0, self.theme.dim))
    }

    /// Room off or without activities: the room name and its state.
    fn room_head(&self, room: &Room, state: &str) -> Div {
        let size = if self.compact { 40.0 } else { 44.0 };
        div()
            .flex()
            .flex_none()
            .h(px(size))
            .items_center()
            .gap(px(12.0))
            .child(self.power_tile(size))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(if self.compact { 15.0 } else { 18.0 }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(relative(1.25))
                            .truncate()
                            .child(room.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(self.theme.dim)
                            .child(state.to_owned()),
                    ),
            )
    }

    /// A room that is off: its activities as tiles that start them.
    fn start_tiles(&self, room: &Room, narrow: bool, cx: &Context<Self>) -> Div {
        let (height, size, gap) = if self.compact {
            (48.0, 28.0, 8.0)
        } else {
            (76.0, 44.0, 12.0)
        };
        let edge = vec![BoxShadow {
            color: self.theme.edge.into(),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.0),
            inset: false,
        }];
        let (accent, onaccent, hover) =
            (self.theme.accent, self.theme.onaccent, self.theme.selected);
        let tiles: Vec<_> = room
            .activities
            .iter()
            .enumerate()
            .map(|(index, activity)| {
                let intent = Intent::Start(room.id.clone(), activity.id.clone());
                let hint = self.hint(&intent);
                let tile = div()
                    .id(SharedString::from(format!("start-{}", activity.id)))
                    .relative()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h(px(height))
                    .items_center()
                    .gap(px(14.0))
                    .px(px(if self.compact { 10.0 } else { 14.0 }))
                    .border_1()
                    .border_color(self.theme.line)
                    .rounded(px(12.0))
                    .bg(self.theme.raised)
                    .shadow(edge.clone())
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .active(move |style| {
                        style
                            .top(px(2.0))
                            .shadow(vec![])
                            .bg(accent)
                            .text_color(onaccent)
                    })
                    .role(Role::Button)
                    .aria_label(format!("Start {}", activity.name))
                    .child(self.brand(activity, size))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(activity.name.clone()),
                    )
                    .when(index < 9, |tile| {
                        tile.child(kbd(&self.theme, format!("Alt {}", index + 1)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.pointer_blocked() {
                            this.perform(intent.clone(), window, cx)
                        }
                    }));
                with_tooltip(tile, hint).into_any_element()
            })
            .collect();
        let cols = if narrow { 1 } else { 2 };
        let mut grid = div().flex().flex_col().gap(px(gap));
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            let row: Vec<_> = tiles.by_ref().take(cols).collect();
            let missing = cols - row.len();
            grid = grid.child(
                div()
                    .flex()
                    .gap(px(gap))
                    .children(row)
                    .children((0..missing).map(|_| div().flex_1())),
            );
        }
        grid
    }

    fn note(&self, text: &str) -> Div {
        div()
            .text_size(px(12.0))
            .text_color(self.theme.dim)
            .child(text.to_owned())
    }

    fn section(&self, text: &str) -> Div {
        div()
            .flex_none()
            .h(px(16.0))
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.theme.dim)
            .child(text.to_owned())
    }

    /// Thin indeterminate bar under the title while a start is pending.
    fn progress(&self, name: &str) -> impl IntoElement {
        div()
            .id("starting-progress")
            .relative()
            .flex_none()
            .h(px(3.0))
            .mt(px(10.0))
            .mb(px(5.0))
            .rounded(px(2.0))
            .bg(self.theme.line)
            .overflow_hidden()
            .role(Role::ProgressIndicator)
            .aria_label(format!("Starting {name}"))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .h(px(3.0))
                    .w(relative(0.38))
                    .rounded(px(2.0))
                    .bg(self.theme.accent)
                    .with_animation(
                        "starting",
                        Animation::new(Duration::from_millis(1400)).repeat(),
                        |bar, delta| bar.left(relative(delta * 1.38 - 0.38)),
                    ),
            )
    }

    pub(super) fn article(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let width = f32::from(window.viewport_size().width);
        let panel_width = if width >= SIDEBAR_FROM && !self.compact {
            width - SIDEBAR
        } else {
            width
        };
        let narrow = panel_width < NARROW;
        let article = div()
            .id("remote-panel")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .bg(self.theme.surface)
            .map(|article| {
                if self.compact {
                    article.gap(px(10.0)).px(px(14.0)).py(px(12.0))
                } else if narrow {
                    article.px(px(16.0)).py(px(16.0))
                } else {
                    article.px(px(28.0)).py(px(20.0))
                }
            });
        let Some(room) = self.room().filter(|_| self.online) else {
            return self.placeholder(article, cx);
        };
        match self.view(room) {
            View::Remote { activity, starting } => {
                let name = activity.map_or("On", |activity| &activity.name);
                let tile = match activity {
                    Some(activity) => self.brand(activity, if self.compact { 40.0 } else { 44.0 }),
                    None => self.default_tile(if self.compact { 40.0 } else { 44.0 }),
                };
                let title = match starting {
                    Some(_) => format!("Starting {name}"),
                    None => name.to_owned(),
                };
                let head = div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w_full()
                    .child(self.title_row(room, tile, title, true, cx))
                    .when(starting.is_some(), |head| head.child(self.progress(name)));
                if self.compact {
                    // Mini centres its controls in a taller (tiled) window, at a readable width.
                    return article.items_center().child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .w_full()
                            .max_w(px(520.0))
                            .my_auto()
                            .child(head)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .when(starting.is_some(), |keys| keys.opacity(0.45))
                                    .child(self.transport(room, 42.0, cx))
                                    .child(self.volume_row(room, 42.0, cx)),
                            ),
                    );
                }
                let article = article.child(head);
                if self.more_open && starting.is_none() {
                    article.child(self.more(room, name, panel_width, cx))
                } else {
                    article
                        .when(starting.is_none(), |article| article.child(div().h(px(18.0))))
                        .child(self.bank(room, cx))
                }
            }
            View::Off => article
                .child(self.room_head(room, "Off"))
                .child(self.section("START AN ACTIVITY").mt(px(if self.compact { 8.0 } else { 22.0 })).mb(px(8.0)))
                .child(self.start_tiles(room, narrow || self.compact, cx))
                .when(!self.compact, |article| {
                    article.child(self.note(
                        "Starting an activity powers on its equipment. Hold Alt and press its number, or click a tile.",
                    ).mt(px(16.0)))
                }),
            View::Empty => article
                .child(self.room_head(room, "No activities configured"))
                .child(
                    self.note("Add activities to this room in the Roomie app. They appear here once Roomie reports them.")
                        .mt(px(16.0)),
                ),
        }
    }

    /// Connecting, offline and no rooms. The offline panel (offline.rs) replaces the offline case.
    fn placeholder(&self, article: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let (title, detail, button, intent) = match (self.online, self.connected_once) {
            (false, false) => (
                "Connecting to controller",
                "Looking for rooms",
                "Refresh",
                Intent::Refresh,
            ),
            (false, true) => (
                "Controller offline",
                "Controls paused until reconnection",
                "Choose controller",
                Intent::Controller,
            ),
            _ => (
                "No rooms found",
                "Set up a room in Roomie Remote",
                "Refresh",
                Intent::Refresh,
            ),
        };
        article.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .size_full()
                .gap(px(10.0))
                .child(glyph(
                    if self.online {
                        Glyph::Tv
                    } else {
                        Glyph::Offline
                    },
                    30.0,
                    self.theme.accent,
                ))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(19.0))
                        .child(title),
                )
                .child(div().text_color(self.theme.dim).child(detail))
                .child(
                    self.clickable("empty-action", button, intent, cx)
                        .bg(self.theme.accent)
                        .text_color(self.theme.onaccent)
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        )
    }
}

/// How many columns of More keys fit in `width` (at most `max`), judged by the longest label at
/// roughly 7.5 px a character (enough for a monospace font) plus the key's padding and swatch,
/// and the 8 px gap.
fn fit_columns(buttons: &[&str], max: usize, width: f32) -> usize {
    let longest = buttons
        .iter()
        .map(|button| lexicon::label(button).chars().count())
        .max()
        .unwrap_or(0);
    let key = longest as f32 * 7.5 + 24.0;
    (((width + 8.0) / (key + 8.0)) as usize).clamp(1, max)
}
