use gpui::prelude::FluentBuilder;
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};

use async_channel::Sender;
use gpui::*;
use gpui_component::input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_component::tooltip::Tooltip;
use roomie_linux::{Activity, Controls, Room};

use crate::backend::{Command, Update, config_path, connect};
use crate::icons::{Icon, Icons};

#[derive(Clone, Copy, PartialEq)]
struct Palette {
    panel: u32,
    surface: u32,
    text: u32,
    dim: u32,
    line: u32,
    accent: u32,
    dark: u32,
    selected: u32,
    warning: u32,
}

impl Palette {
    fn load() -> Self {
        let theme = std::env::var_os("HOME")
            .map(PathBuf::from)
            .and_then(|home| {
                std::fs::read_to_string(home.join(".local/state/omarchy/current/theme/colors.toml"))
                    .ok()
            })
            .and_then(|source| source.parse::<toml::Table>().ok());
        let color = |key, fallback| {
            theme
                .as_ref()
                .and_then(|theme| theme.get(key))
                .and_then(toml::Value::as_str)
                .and_then(|value| value.strip_prefix('#'))
                .filter(|value| value.len() == 6)
                .and_then(|value| u32::from_str_radix(value, 16).ok())
                .unwrap_or(fallback)
        };
        Self {
            panel: color("dark_background", 0x222730),
            surface: color("background", 0x2e3440),
            text: color("foreground", 0xd8dee9),
            dim: color("light_foreground", 0xadb5c4),
            line: color("lighter_background", 0x434c5e),
            accent: color("accent", 0x98bcdf),
            dark: color("darker_background", 0x191c23),
            selected: color("selection", 0x37465b),
            warning: color("color1", 0xff9599),
        }
    }
}

#[derive(Clone)]
enum Intent {
    Room(String),
    Start(String, String),
    Press(&'static str),
    Refresh,
    Controller,
    Discover,
    SelectController(usize),
    ConnectController,
    Compact,
    Search,
    Help,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum Overlay {
    Controller,
    Search,
    Help,
}

pub struct Remote {
    tx: Sender<Command>,
    rooms: Vec<Room>,
    room_id: Option<String>,
    capabilities: HashMap<String, Controls>,
    online: bool,
    connected_once: bool,
    compact: bool,
    overlay: Option<Overlay>,
    focus: FocusHandle,
    search: Entity<InputState>,
    cursor: usize,
    controller: Option<String>,
    controller_input: Entity<InputState>,
    controllers: Vec<(String, usize)>,
    controller_cursor: Option<usize>,
    controller_scroll: ScrollHandle,
    controller_message: String,
    discovering: bool,
    connecting: bool,
    search_scroll: ScrollHandle,
    icons: Icons,
    colors: Palette,
    feedback: String,
    feedback_until: Option<Instant>,
}

impl Remote {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tx, updates) = connect();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search rooms or activities…"));
        cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.cursor = 0;
                this.search_scroll.set_offset(point(px(0.0), px(0.0)));
                cx.notify();
            }
        })
        .detach();
        let controller_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("controller.local:47147"));
        cx.subscribe_in(
            &controller_input,
            window,
            |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value();
                    this.controller_cursor = this
                        .controllers
                        .iter()
                        .position(|(host, _)| host == value.trim());
                    cx.notify();
                }
            },
        )
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(update) = updates.recv().await {
                if view
                    .update_in(cx, |this, window, cx| {
                        match update {
                            Update::Setup(message) => {
                                this.controller_message = message;
                                this.discovering = true;
                                this.overlay = Some(Overlay::Controller);
                                this.controller_input
                                    .update(cx, |input, cx| input.focus(window, cx));
                            }
                            Update::Discovered(controllers) => {
                                this.controllers = controllers;
                                this.controller_cursor = None;
                                this.controller_scroll.set_offset(point(px(0.0), px(0.0)));
                                this.discovering = false;
                                if !this.connecting {
                                    this.controller_message = if this.controllers.is_empty() {
                                        "No controllers found. Enter an address or scan again."
                                            .into()
                                    } else {
                                        "Choose a controller below or enter its address.".into()
                                    };
                                }
                            }
                            Update::Controller(address) => {
                                if this.controller.as_ref() != Some(&address) {
                                    this.capabilities.clear();
                                    this.rooms.clear();
                                    this.room_id = None;
                                    this.online = false;
                                }
                                this.rooms.clear();
                                this.controller = Some(address);
                                this.connecting = false;
                                if this.overlay == Some(Overlay::Controller) {
                                    this.overlay = None;
                                    window.focus(&this.focus, cx);
                                }
                            }
                            Update::SetupError(error) => {
                                this.controller_message = error;
                                this.discovering = false;
                                this.connecting = false;
                            }

                            Update::Rooms(rooms) => {
                                if !rooms.iter().any(|r| Some(&r.id) == this.room_id.as_ref()) {
                                    this.room_id = rooms.first().map(|room| room.id.clone());
                                }
                                if !this.online {
                                    this.feedback.clear();
                                }
                                this.rooms = rooms;
                                this.online = true;
                                this.connected_once = true;
                            }
                            Update::Capabilities(activity, buttons) => {
                                this.capabilities.insert(activity, buttons);
                            }
                            Update::Error(error) => {
                                this.online = false;
                                this.connected_once = true;
                                this.feedback = error;
                                this.feedback_until = None;
                            }
                            Update::Notice(message) if this.online => this.notice(message),
                            Update::Notice(_) => {}
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_secs(2)).await;
                let palette = Palette::load();
                if view
                    .update(cx, |this, cx| {
                        if this
                            .feedback_until
                            .is_some_and(|deadline| Instant::now() >= deadline)
                        {
                            this.feedback.clear();
                            this.feedback_until = None;
                            cx.notify();
                        }
                        if palette != this.colors {
                            this.colors = palette;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            tx,
            rooms: Vec::new(),
            room_id: None,
            capabilities: HashMap::new(),
            online: false,
            connected_once: false,
            compact: false,
            overlay: None,
            focus,
            search,
            cursor: 0,
            controller: None,
            controller_input,
            controllers: Vec::new(),
            controller_cursor: None,
            controller_scroll: ScrollHandle::new(),
            controller_message: String::new(),
            discovering: false,
            connecting: false,
            search_scroll: ScrollHandle::new(),
            icons: Icons::load(
                config_path()
                    .ok()
                    .map(|p| p.with_file_name("icons"))
                    .as_deref(),
            ),
            colors: Palette::load(),
            feedback: String::new(),
            feedback_until: None,
        }
    }

    fn room(&self) -> Option<&Room> {
        self.rooms
            .iter()
            .find(|room| Some(&room.id) == self.room_id.as_ref())
    }

    fn active(room: &Room) -> Option<&Activity> {
        room.activities
            .iter()
            .find(|activity| Some(&activity.id) == room.current.as_ref())
    }

    fn supports(&self, room: &Room, button: &str) -> bool {
        button == "ActivityOff"
            || room
                .current
                .as_ref()
                .and_then(|id| self.capabilities.get(id))
                .is_none_or(|set| set.buttons.contains(button))
    }

    fn notice(&mut self, message: String) {
        self.feedback = message;
        self.feedback_until = Some(Instant::now() + Duration::from_secs(4));
    }

    fn send(&mut self, command: Command) {
        if self.tx.try_send(command).is_err() {
            self.notice("Controller request could not be queued".into());
        }
    }

    fn perform(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay == Some(Overlay::Controller)
            && !matches!(
                intent,
                Intent::Discover
                    | Intent::SelectController(_)
                    | Intent::ConnectController
                    | Intent::Close
            )
        {
            return;
        }
        match intent {
            Intent::Room(id) => {
                self.room_id = Some(id);
                self.overlay = None;
            }
            Intent::Start(room, activity) if self.online => {
                self.room_id = Some(room);
                self.overlay = None;
                self.send(Command::Start(activity));
            }
            Intent::Start(_, _) => {}
            Intent::Press(button) => {
                if let Some(room) = self.room().filter(|room| {
                    self.online && room.current.is_some() && self.supports(room, button)
                }) {
                    let button = room
                        .current
                        .as_ref()
                        .and_then(|id| self.capabilities.get(id))
                        .map_or(button, |controls| controls.resolve(button));
                    self.send(Command::Press(room.id.clone(), button.into()));
                }
            }
            Intent::Controller => {
                self.overlay = Some(Overlay::Controller);
                self.controller_cursor = None;
                let address = self.controller.clone().unwrap_or_default();
                self.controller_input.update(cx, |input, cx| {
                    input.set_value(address, window, cx);
                    input.focus(window, cx);
                });
                if self.controllers.is_empty() && !self.discovering {
                    self.discover();
                }
            }
            Intent::Discover => self.discover(),
            Intent::SelectController(index) if !self.connecting => {
                if let Some((address, _)) = self.controllers.get(index) {
                    self.controller_cursor = Some(index);
                    self.controller_scroll.scroll_to_item(index);
                    self.controller_input.update(cx, |input, cx| {
                        input.set_value(address.clone(), window, cx);
                        input.focus(window, cx);
                    });
                }
            }
            Intent::SelectController(_) => {}
            Intent::ConnectController if !self.connecting => {
                let address = self.controller_input.read(cx).value().trim().to_owned();
                if address.is_empty() {
                    self.controller_message = "Choose a controller or enter its address.".into();
                } else if self.tx.try_send(Command::Connect(address)).is_ok() {
                    self.connecting = true;
                    self.controller_message = "Checking controller…".into();
                } else {
                    self.controller_message = "Controller request could not be queued.".into();
                }
            }
            Intent::ConnectController => {}
            Intent::Refresh => self.send(Command::Refresh),
            Intent::Compact => {
                self.compact = !self.compact;
                window.set_window_title(if self.compact {
                    "Roomie — Mini"
                } else {
                    "Roomie"
                });
                // A Wayland tile must keep its configured size until the compositor
                // floats it. Forcing the client buffer smaller leaves a black tile.
                if std::env::var_os("WAYLAND_DISPLAY").is_none() {
                    let dimensions = if self.compact {
                        size(px(378.0), px(262.0))
                    } else {
                        size(px(792.0), px(650.0))
                    };
                    window.resize(dimensions);
                }
            }
            Intent::Search => {
                self.overlay = Some(Overlay::Search);
                self.cursor = 0;
                self.search_scroll.set_offset(point(px(0.0), px(0.0)));
                self.search.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
            }
            Intent::Help => self.overlay = Some(Overlay::Help),
            Intent::Close => {
                if self.overlay != Some(Overlay::Controller) || self.can_close_controller() {
                    self.overlay = None;
                }
            }
        }
        if !matches!(self.overlay, Some(Overlay::Search | Overlay::Controller)) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn can_close_controller(&self) -> bool {
        self.controller.is_some() && !self.connecting
    }

    fn discover(&mut self) {
        if !self.discovering && !self.connecting {
            if self.tx.try_send(Command::Discover).is_ok() {
                self.discovering = true;
                self.controller_message = "Looking for Roomie controllers…".into();
            } else {
                self.controller_message = "Discovery request could not be queued.".into();
            }
        }
    }

    fn controller_move(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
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

    fn matches(&self, cx: &App) -> Vec<(String, String, Intent)> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let mut matches = Vec::new();
        for room in &self.rooms {
            if room.name.to_lowercase().contains(&query) {
                matches.push((
                    room.name.clone(),
                    "Room".into(),
                    Intent::Room(room.id.clone()),
                ));
            }
            if self.online {
                for activity in &room.activities {
                    let searchable = format!("{} {}", activity.name, room.name).to_lowercase();
                    if searchable.contains(&query) {
                        matches.push((
                            activity.name.clone(),
                            room.name.clone(),
                            Intent::Start(room.id.clone(), activity.id.clone()),
                        ));
                    }
                }
            }
        }
        matches
    }

    fn search_move(&mut self, up: bool, cx: &mut Context<Self>) {
        let last = self.matches(cx).len().saturating_sub(1);
        self.cursor = if up {
            self.cursor.saturating_sub(1)
        } else {
            (self.cursor + 1).min(last)
        };
        self.search_scroll.scroll_to_item(self.cursor);
        cx.notify();
        cx.stop_propagation();
    }

    fn search_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, _, intent)) = self.matches(cx).into_iter().nth(self.cursor) {
            self.perform(intent, window, cx);
        }
        cx.stop_propagation();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.is_held && self.overlay.is_none() {
            return;
        }
        let key = &event.keystroke;
        let name = key.key.as_str();
        if key.modifiers.alt || key.modifiers.platform {
            return;
        }
        let intent = if self.overlay == Some(Overlay::Controller) {
            match (key.modifiers.control, name) {
                (true, "r") => Intent::Discover,
                (false, "enter") => Intent::ConnectController,
                (false, "escape") => Intent::Close,
                (false, "up" | "down") => {
                    self.controller_move(name == "up", window, cx);
                    return;
                }
                _ => return,
            }
        } else if key.modifiers.control && name == "," && self.overlay.is_none() {
            Intent::Controller
        } else if key.modifiers.control && name == "k" {
            if self.overlay == Some(Overlay::Search) {
                Intent::Close
            } else {
                Intent::Search
            }
        } else if let Some(overlay) = self.overlay {
            match (overlay, name) {
                (_, "escape") => Intent::Close,
                (Overlay::Search, "enter") => {
                    self.search_select(window, cx);
                    return;
                }
                (Overlay::Search, "up" | "down") => {
                    self.search_move(name == "up", cx);
                    return;
                }
                _ => return,
            }
        } else if let Some(index) = name
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=9).contains(n))
            .map(|n| n - 1)
        {
            if key.modifiers.control {
                let Some(room) = self.rooms.get(index) else {
                    return;
                };
                Intent::Room(room.id.clone())
            } else {
                let Some(room) = self.room() else { return };
                let Some(activity) = room.activities.get(index) else {
                    return;
                };
                Intent::Start(room.id.clone(), activity.id.clone())
            }
        } else if key.modifiers.control {
            return;
        } else {
            match name {
                "t" => Intent::Compact,
                "?" => Intent::Help,
                "/" if key.modifiers.shift => Intent::Help,
                name => {
                    let Some(binding) = REMOTE_KEYS.iter().find(|key| key.inputs.contains(&name))
                    else {
                        return;
                    };
                    Intent::Press(binding.button)
                }
            }
        };
        if event.is_held {
            return;
        }
        cx.stop_propagation();
        self.perform(intent, window, cx);
    }
}

// Shortcut hints and keyboard dispatch share the same button definitions.
struct RemoteKey {
    button: &'static str,
    label: &'static str,
    inputs: &'static [&'static str],
    shortcut: &'static str,
}

const fn key(
    button: &'static str,
    label: &'static str,
    inputs: &'static [&'static str],
    shortcut: &'static str,
) -> RemoteKey {
    RemoteKey {
        button,
        label,
        inputs,
        shortcut,
    }
}

const REMOTE_KEYS: &[RemoteKey] = &[
    key("Left", "Move left", &["left", "h"], "← or H"),
    key("Down", "Move down", &["down", "j"], "↓ or J"),
    key("Up", "Move up", &["up", "k"], "↑ or K"),
    key("Right", "Move right", &["right", "l"], "→ or L"),
    key("Select", "Select", &["enter"], "Enter"),
    key("Back", "Go back", &["escape"], "Esc"),
    key("Home", "Go home", &["home"], "Home"),
    key("Menu", "Open menu", &["f"], "F"),
    key("PlayPause", "Play or pause", &["space"], "Space"),
    key("VolumeMuteToggle", "Mute or unmute", &["m"], "M"),
    key("VolumeUp", "Volume up", &["+", "="], "+ or ="),
    key("VolumeDown", "Volume down", &["-"], "−"),
    key("PreviousTrack", "Previous track", &[], "Click only"),
    key("Rewind", "Rewind", &[], "Click only"),
    key("FastForward", "Fast forward", &[], "Click only"),
    key("NextTrack", "Next track", &[], "Click only"),
    key("ActivityOff", "Turn off this room", &[], "Click only"),
];

fn button_hint(button: &str, available: bool) -> String {
    let Some(key) = REMOTE_KEYS.iter().find(|key| key.button == button) else {
        return button.to_owned();
    };
    let hint = if available {
        key.shortcut
    } else {
        "Unavailable for this activity"
    };
    format!("{}  ·  {hint}", key.label)
}

fn with_hint(button: Stateful<Div>, text: String) -> Stateful<Div> {
    button
        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        .tooltip_show_delay(Duration::from_millis(700))
}

impl Remote {
    fn hint(&self, intent: &Intent) -> String {
        match intent {
            Intent::Press(button) => button_hint(button, true),
            Intent::Room(_) | Intent::Start(_, _) if self.overlay == Some(Overlay::Search) => {
                "Choose with ↑ or ↓, then Enter".into()
            }
            Intent::Room(id) => match self.rooms.iter().take(9).position(|room| room.id == *id) {
                Some(i) => format!("Switch room  ·  Ctrl+{}", i + 1),
                None => "Find room  ·  Ctrl+K".into(),
            },
            Intent::Start(_, id) => match self
                .room()
                .and_then(|room| room.activities.iter().take(9).position(|a| a.id == *id))
            {
                Some(i) => format!("Start activity  ·  {}", i + 1),
                None => "Find activity  ·  Ctrl+K".into(),
            },
            Intent::Refresh => "Refresh rooms  ·  Click only".into(),
            Intent::Controller => "Choose controller  ·  Ctrl+,".into(),
            Intent::Discover => "Scan for controllers  ·  Ctrl+R".into(),
            Intent::SelectController(_) => "Choose controller  ·  ↑ or ↓".into(),
            Intent::ConnectController => "Connect  ·  Enter".into(),
            Intent::Compact if self.compact => "Show full remote  ·  T".into(),
            Intent::Compact => "Show mini remote  ·  T".into(),
            Intent::Search => "Find rooms and activities  ·  Ctrl+K".into(),
            Intent::Help => "Keyboard shortcuts  ·  ?".into(),
            Intent::Close => "Close  ·  Esc".into(),
        }
    }

    fn clickable(
        &self,
        id: impl Into<ElementId>,
        label: impl IntoElement,
        intent: Intent,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let primary = matches!(intent, Intent::Press("PlayPause"));
        let hover = if primary {
            self.colors.text
        } else {
            self.colors.selected
        };
        let pressed = if primary {
            self.colors.dim
        } else {
            self.colors.line
        };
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
            .hover(|style| style.bg(rgb(hover)))
            .active(|style| style.bg(rgb(pressed)))
            .on_click(
                cx.listener(move |this, _, window, cx| this.perform(intent.clone(), window, cx)),
            );
        with_hint(button, hint)
    }

    fn brand(&self, activity: &Activity, large: bool) -> Div {
        let (icon, local) = self.icons.lookup(activity.icon.as_deref());
        let size = px(if large { 44.0 } else { 29.0 });
        let icon = icon.clone();
        let bundled = move || match &icon {
            Icon::Artwork(image) => img(image.clone()).size(size).into_any_element(),
            Icon::Badge(text) => div().child(*text).into_any_element(),
        };
        let content = match local {
            Some(path) => img(path)
                .size(size)
                .with_fallback(bundled)
                .into_any_element(),
            None => bundled(),
        };
        div()
            .flex()
            .size(size)
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(if large { 12.0 } else { 7.0 }))
            .bg(rgb(self.colors.dark))
            .text_color(rgb(self.colors.text))
            .font_weight(FontWeight::BOLD)
            .text_size(px(if large { 15.0 } else { 10.0 }))
            .child(content)
    }

    fn heading(&self, label: &'static str) -> Div {
        div()
            .px(px(10.0))
            .pb(px(9.0))
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(self.colors.dim))
            .child(label)
    }

    fn sidebar(&self, cx: &Context<Self>) -> Stateful<Div> {
        let mut sidebar = div()
            .id("sidebar")
            .w(px(285.0))
            .flex_shrink_0()
            .overflow_y_scroll()
            .bg(rgb(self.colors.panel))
            .border_r_1()
            .border_color(rgb(self.colors.line))
            .px(px(13.0))
            .py(px(19.0))
            .child(self.heading("ROOMS"));
        for room in &self.rooms {
            let description = if !self.online {
                "Unavailable"
            } else {
                Self::active(room)
                    .map(|activity| activity.name.as_str())
                    .unwrap_or(if room.activities.is_empty() {
                        "No activities"
                    } else {
                        "Off"
                    })
            };
            let label = div()
                .flex()
                .items_center()
                .gap(px(13.0))
                .child(div().text_size(px(18.0)).child("▱"))
                .child(
                    div().child(room.name.clone()).child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(self.colors.dim))
                            .child(description.to_owned()),
                    ),
                );
            let row = self
                .clickable(
                    format!("room-{}", room.id),
                    label,
                    Intent::Room(room.id.clone()),
                    cx,
                )
                .w_full()
                .justify_start()
                .py(px(10.0));
            sidebar = sidebar.child(if Some(&room.id) == self.room_id.as_ref() {
                row.bg(rgb(self.colors.selected))
                    .text_color(rgb(self.colors.accent))
            } else {
                row
            });
        }
        sidebar = sidebar
            .child(
                div()
                    .mx(px(10.0))
                    .my(px(15.0))
                    .h(px(1.0))
                    .bg(rgb(self.colors.line)),
            )
            .child(self.heading("ACTIVITIES"));
        if let Some(room) = self.room().filter(|_| self.online) {
            for (index, activity) in room.activities.iter().enumerate() {
                let active = Some(&activity.id) == room.current.as_ref();
                let label = div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(9.0))
                    .child(self.brand(activity, false))
                    .child(div().flex_1().child(activity.name.clone()))
                    .when(active || index < 9, |label| {
                        label.child(self.keycap(if active {
                            "✓".into()
                        } else {
                            (index + 1).to_string()
                        }))
                    });
                let row = self
                    .clickable(
                        format!("activity-{}", activity.id),
                        label,
                        Intent::Start(room.id.clone(), activity.id.clone()),
                        cx,
                    )
                    .w_full();
                sidebar = sidebar.child(if active {
                    row.bg(rgb(self.colors.selected))
                        .text_color(rgb(self.colors.accent))
                } else {
                    row
                });
            }
        }
        sidebar
    }

    fn keycap(&self, label: impl Into<SharedString>) -> Div {
        div()
            .rounded(px(4.0))
            .border_1()
            .border_color(rgb(self.colors.line))
            .bg(rgb(self.colors.panel))
            .text_color(rgb(self.colors.dim))
            .px(px(5.0))
            .text_size(px(11.0))
            .child(label.into())
    }

    fn remote_key(
        &self,
        room: &Room,
        id: &'static str,
        label: impl IntoElement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let supported = self.supports(room, id);
        let base = if supported {
            self.clickable(id, label, Intent::Press(id), cx)
        } else {
            with_hint(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(label)
                    .opacity(0.4),
                button_hint(id, false),
            )
        };
        base.flex_1()
            .h(px(43.0))
            .rounded(px(5.0))
            .border_1()
            .border_color(rgb(self.colors.line))
            .bg(rgb(self.colors.surface))
            .shadow_sm()
    }

    fn transport(&self, room: &Room, cx: &Context<Self>) -> Div {
        // Embedded paths keep the controls independent of system emoji fonts.
        let keys = [
            (
                "PreviousTrack",
                "Previous track",
                "M4 4h2.5v16H4z M20 4v16L8 12z",
            ),
            ("Rewind", "Rewind", "M11 5v14L1 12z M22 5v14l-10-7z"),
            (
                "PlayPause",
                "Play or pause",
                "M2 4v16l11-8z M15 5h2.6v14H15z M20 5h2.6v14H20z",
            ),
            (
                "FastForward",
                "Fast forward",
                "M2 5v14l10-7z M13 5v14l10-7z",
            ),
            (
                "NextTrack",
                "Next track",
                "M17.5 4H20v16h-2.5z M4 4v16l12-8z",
            ),
        ];
        let buttons = keys.into_iter().map(|(id, name, path)| {
            let primary = id == "PlayPause";
            let data = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="{path}"/></svg>"#
            );
            let icon = svg().data(data.as_bytes()).size(px(if primary { 24. } else { 19. }))
                .text_color(rgb(if primary { self.colors.dark } else { self.colors.text }));
            self.remote_key(room, id, icon, cx)
                .role(Role::Button)
                .aria_label(name)
                .rounded(px(12.))
                .h(px(44.))
                .when(primary, |key| {
                    key.flex_none().w(px(76.)).rounded_full()
                        .bg(rgb(self.colors.accent))
                        .text_color(rgb(self.colors.dark))
                })
        });
        div()
            .flex()
            .w_full()
            .gap(px(8.))
            .items_center()
            .children(buttons)
    }

    fn volume_row(&self, room: &Room, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                self.remote_key(room, "VolumeDown", "−", cx)
                    .aria_label("Volume down")
                    .text_size(px(20.)),
            )
            .child(
                self.remote_key(room, "VolumeUp", "+", cx)
                    .aria_label("Volume up")
                    .text_size(px(20.)),
            )
            .child(
                self.remote_key(room, "VolumeMuteToggle", "Mute", cx)
                    .flex_none()
                    .w(px(78.)),
            )
    }

    fn pad(&self, room: &Room, cx: &Context<Self>) -> Div {
        let mut pad = div()
            .relative()
            .size(px(218.0))
            .rounded_full()
            .bg(rgb(self.colors.line))
            .border(px(6.0))
            .border_color(rgb(self.colors.panel))
            .shadow_md();
        for (button, icon, x, y) in [
            ("Up", "⌃", 73.0, 2.0),
            ("Right", "›", 146.0, 73.0),
            ("Down", "⌄", 73.0, 146.0),
            ("Left", "‹", 2.0, 73.0),
            ("Select", "OK", 57.0, 57.0),
        ] {
            let central = button == "Select";
            let control = if self.supports(room, button) {
                self.clickable(button, icon, Intent::Press(button), cx)
            } else {
                with_hint(
                    div()
                        .id(button)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon)
                        .opacity(0.4),
                    button_hint(button, false),
                )
            };
            pad = pad.child(
                control
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .rounded_full()
                    .size(px(if central { 92.0 } else { 60.0 }))
                    .text_size(px(if central { 17.0 } else { 31.0 }))
                    .font_weight(FontWeight::BOLD)
                    .when(central, |control| {
                        control
                            .bg(rgb(self.colors.accent))
                            .text_color(rgb(self.colors.dark))
                            .border(px(5.0))
                            .border_color(rgb(self.colors.dark))
                            .shadow_sm()
                    }),
            );
        }
        pad
    }

    fn article(&self, cx: &Context<Self>) -> Stateful<Div> {
        let article = div()
            .id("remote-panel")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .bg(rgb(self.colors.surface))
            .px(px(if self.compact { 16.0 } else { 27.0 }))
            .py(px(if self.compact { 9.0 } else { 18.0 }));
        let room = self.room();
        if let Some((room, activity)) = room
            .filter(|_| self.online)
            .and_then(|room| Self::active(room).map(|activity| (room, activity)))
        {
            let title = div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(self.brand(activity, true))
                .child(
                    div()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(self.colors.dim))
                                .child(room.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(activity.name.clone()),
                        ),
                )
                .child("⌄");
            let row = |keys: &[(&'static str, &'static str)]| {
                div().flex().gap(px(10.0)).children(
                    keys.iter()
                        .map(|&(id, label)| self.remote_key(room, id, label, cx)),
                )
            };
            article
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            self.clickable("activity-picker", title, Intent::Search, cx)
                                .px_0(),
                        )
                        .child(
                            self.clickable("power", "⏻  Off", Intent::Press("ActivityOff"), cx)
                                .bg(rgb(self.colors.panel))
                                .text_color(rgb(self.colors.warning)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.0))
                        .mx_auto()
                        .w_full()
                        .max_w(px(370.0))
                        .when(!self.compact, |bank| {
                            bank.child(div().mt(px(11.0)).mb(px(3.0)).child(self.pad(room, cx)))
                                .child(
                                    row(&[
                                        ("Back", "← Back"),
                                        ("Home", "⌂ Home"),
                                        ("Menu", "☰ Menu"),
                                    ])
                                    .w_full(),
                                )
                        })
                        .child(self.transport(room, cx))
                        .child(
                            self.volume_row(room, cx)
                                .w_full()
                                .when(!self.compact, |row| {
                                    row.mt(px(5.0))
                                        .pt(px(14.0))
                                        .border_t_1()
                                        .border_color(rgb(self.colors.line))
                                }),
                        ),
                )
        } else {
            let (title, detail, button, intent) = match (self.online, self.connected_once, room) {
                (false, false, _) => (
                    "Connecting to controller",
                    "Looking for rooms",
                    "Refresh",
                    Intent::Refresh,
                ),
                (false, true, _) => (
                    "Controller offline",
                    "Controls paused until reconnection",
                    "Choose controller",
                    Intent::Controller,
                ),
                (true, _, Some(room)) if room.activities.is_empty() => (
                    &*room.name,
                    "No activities configured",
                    "Switch room",
                    Intent::Search,
                ),
                (true, _, Some(room)) => (
                    &*room.name,
                    "Room is off",
                    "Choose activity",
                    Intent::Search,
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
                    .child(
                        div()
                            .text_size(px(30.0))
                            .text_color(rgb(self.colors.accent))
                            .child("▣"),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(19.0))
                            .child(title.to_owned()),
                    )
                    .child(div().text_color(rgb(self.colors.dim)).child(detail))
                    .child(
                        self.clickable("empty-action", button, intent, cx)
                            .bg(rgb(self.colors.accent))
                            .text_color(rgb(self.colors.dark))
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
        }
    }

    fn controller_dialog(&self, cx: &Context<Self>) -> Div {
        let heading = if self.controller.is_some() {
            "Change controller"
        } else {
            "Choose a Roomie controller"
        };
        let mut list = div()
            .id("discovered-controllers")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.controller_scroll);
        for (index, (address, count)) in self.controllers.iter().enumerate() {
            let label = div()
                .flex()
                .gap(px(8.0))
                .justify_between()
                .w_full()
                .child(div().min_w_0().truncate().child(address.clone()))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(self.colors.dim))
                        .child(if *count == 1 {
                            "1 room".into()
                        } else {
                            format!("{count} rooms")
                        }),
                );
            let option = self
                .clickable(
                    ("controller", index),
                    label,
                    Intent::SelectController(index),
                    cx,
                )
                .w_full();
            list = list.child(
                option.when(self.controller_cursor == Some(index), |option| {
                    option.bg(rgb(self.colors.selected))
                }),
            );
        }
        let address = self.controller_input.read(cx).value();
        let connect_button = if self.connecting || address.trim().is_empty() {
            with_hint(
                div()
                    .id("connect-disabled")
                    .px(px(10.0))
                    .py(px(6.0))
                    .text_color(rgb(self.colors.dim))
                    .child(if self.connecting {
                        "Connecting…"
                    } else {
                        "Connect"
                    }),
                (if self.connecting {
                    "Connecting to controller"
                } else {
                    "Choose a controller or enter its address"
                })
                .into(),
            )
            .into_any_element()
        } else {
            self.clickable(
                "connect-controller",
                "Connect",
                Intent::ConnectController,
                cx,
            )
            .bg(rgb(self.colors.accent))
            .text_color(rgb(self.colors.dark))
            .font_weight(FontWeight::SEMIBOLD)
            .into_any_element()
        };
        let scan_button = if self.discovering || self.connecting {
            with_hint(
                div()
                    .id("scan-disabled")
                    .px(px(10.0))
                    .py(px(6.0))
                    .text_color(rgb(self.colors.dim))
                    .child(if self.discovering {
                        "Scanning…"
                    } else {
                        "Rescan"
                    }),
                (if self.discovering {
                    "Searching for controllers"
                } else {
                    "Wait for the connection to finish"
                })
                .into(),
            )
            .into_any_element()
        } else {
            self.clickable("scan-controllers", "Rescan", Intent::Discover, cx)
                .border_1()
                .border_color(rgb(self.colors.line))
                .into_any_element()
        };
        div()
            .w(px(470.0))
            .h(px(380.0))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .p(px(14.0))
            .gap(px(8.0))
            .bg(rgb(self.colors.surface))
            .border_1()
            .border_color(rgb(self.colors.line))
            .rounded(px(6.0))
            .shadow_md()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().font_weight(FontWeight::BOLD).child(heading))
                    .when(self.can_close_controller(), |header| {
                        header.child(self.clickable("close-controller", "×", Intent::Close, cx))
                    }),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(rgb(self.colors.dim))
                    .child(self.controller_message.clone()),
            )
            .child(
                Input::new(&self.controller_input)
                    .aria_label("Controller hostname or IP address and optional port"),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(px(8.0))
                    .child(scan_button)
                    .child(connect_button),
            )
    }

    fn modal(&self, content: Div) -> Div {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .p(px(14.0))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x060810ac))
            .child(content)
    }

    fn overlay(&self, overlay: Overlay, cx: &Context<Self>) -> Div {
        if overlay == Overlay::Controller {
            return self.modal(self.controller_dialog(cx));
        }
        let mut dialog = div()
            .w(px(420.0))
            .h(px(420.0))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .p(px(18.0))
            .gap(px(12.0))
            .bg(rgb(self.colors.surface))
            .border_1()
            .border_color(rgb(self.colors.line))
            .rounded(px(6.0))
            .shadow_md()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(FontWeight::BOLD).child(
                        if overlay == Overlay::Search {
                            "Rooms & activities"
                        } else {
                            "Keyboard shortcuts"
                        },
                    ))
                    .child(self.clickable("close-dialog", "×", Intent::Close, cx)),
            );
        let mut list = div().id("dialog-content").flex_1().overflow_y_scroll();
        if overlay == Overlay::Search {
            list = list.track_scroll(&self.search_scroll);
            dialog =
                dialog.child(Input::new(&self.search).aria_label("Search rooms or activities"));
            let matches = self.matches(cx);
            if matches.is_empty() {
                list = list.child(
                    div()
                        .p(px(8.0))
                        .text_color(rgb(self.colors.dim))
                        .child("No matches"),
                );
            }
            for (index, (title, context, intent)) in matches.into_iter().enumerate() {
                let label = div()
                    .flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(title)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(self.colors.dim))
                            .child(context),
                    );
                let row = self.clickable(("match", index), label, intent, cx).w_full();
                list = list.child(if index == self.cursor {
                    row.bg(rgb(self.colors.selected))
                } else {
                    row
                });
            }
        } else {
            for (label, key) in [
                ("Navigate", "Arrow keys"),
                ("Select / Back", "Enter / Esc"),
                ("Play or pause", "Space"),
                ("Volume / Mute", "− + / M"),
                ("Home / Menu", "Home / F"),
                ("Switch room / activity", "Ctrl 1–9 / 1–9"),
                ("Search rooms & activities", "Ctrl K"),
                ("Toggle mini remote", "T"),
                ("Choose controller", "Ctrl ,"),
            ] {
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .border_t_1()
                        .border_color(rgb(self.colors.line))
                        .py(px(8.0))
                        .child(label)
                        .child(self.keycap(key)),
                );
            }
        }
        self.modal(dialog.child(list))
    }
}

impl Render for Remote {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = !self.compact && window.viewport_size().width >= px(681.0);
        let chrome = rgb(self.colors.panel);
        let status = if self.online {
            "Connected"
        } else if self.connected_once {
            "Offline"
        } else {
            "Connecting"
        };
        let status_color = rgb(if self.online {
            self.colors.accent
        } else {
            self.colors.warning
        });
        let narrow = window.viewport_size().width < px(420.0);
        let header = div()
            .flex()
            .items_center()
            .gap(px(if narrow { 4.0 } else { 10.0 }))
            .px(px(if narrow { 8.0 } else { 17.0 }))
            .flex_shrink_0()
            .h(px(if self.compact { 44.0 } else { 58.0 }))
            .bg(chrome)
            .border_b_1()
            .border_color(rgb(self.colors.line))
            .child(
                div()
                    .text_size(px(22.0))
                    .text_color(rgb(self.colors.accent))
                    .child("▥"),
            )
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(if narrow { 15.0 } else { 17.0 }))
                    .child("Roomie Remote"),
            )
            .child(div().flex_1())
            .child(
                self.clickable(
                    "status",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .child(div().size(px(7.0)).rounded_full().bg(status_color))
                        .child(status),
                    Intent::Controller,
                    cx,
                )
                .text_size(px(12.0))
                .text_color(status_color),
            )
            .child(self.clickable(
                "compact",
                if self.compact { "⛶ Full" } else { "▣ Mini" },
                Intent::Compact,
                cx,
            ));
        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(13.0))
            .flex_shrink_0()
            .h(px(if self.compact { 38.0 } else { 43.0 }))
            .bg(chrome)
            .border_t_1()
            .border_color(rgb(self.colors.line))
            .text_size(px(12.0))
            .text_color(rgb(self.colors.dim))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(if self.feedback.is_empty() {
                        "← ↑ ↓ → Navigate".into()
                    } else {
                        self.feedback.clone()
                    }),
            )
            .child(
                self.clickable(
                    "footer-search",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(self.keycap("Ctrl K"))
                        .when(wide, |label| label.child("Activities")),
                    Intent::Search,
                    cx,
                ),
            )
            .child(
                self.clickable(
                    "footer-help",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(self.keycap("?"))
                        .child("Keys"),
                    Intent::Help,
                    cx,
                ),
            );
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(chrome)
            .text_color(rgb(self.colors.text))
            .text_size(px(13.0))
            .font_family("monospace")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key_down))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                if this.overlay == Some(Overlay::Search) {
                    this.search_select(window, cx);
                } else if this.overlay == Some(Overlay::Controller) {
                    cx.stop_propagation();
                    this.perform(Intent::ConnectController, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.overlay.is_some() {
                    cx.stop_propagation();
                    this.perform(Intent::Close, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.overlay == Some(Overlay::Search) {
                    this.search_move(true, cx);
                } else if this.overlay == Some(Overlay::Controller) {
                    this.controller_move(true, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.overlay == Some(Overlay::Search) {
                    this.search_move(false, cx);
                } else if this.overlay == Some(Overlay::Controller) {
                    this.controller_move(false, window, cx);
                }
            }))
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(wide, |body| body.child(self.sidebar(cx)))
                    .child(self.article(cx)),
            )
            .child(footer)
            .children(self.overlay.map(|overlay| self.overlay(overlay, cx)))
    }
}
