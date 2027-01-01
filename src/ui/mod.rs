// The remote window. Each submodule adds an `impl Remote` block for one part of the window:
// header.rs, sidebar.rs, panel.rs, footer.rs and overlays.rs draw, keymap.rs owns the keyboard
// table and dispatch, theme.rs, glyphs.rs and widgets.rs are shared building blocks.
use gpui::prelude::FluentBuilder;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui::*;
use gpui_component::input::{Enter, Escape, InputEvent, InputState, MoveDown, MoveUp};
use roomie_linux::{Controls, Room, RoomVolume, Volume};

use crate::backend::{Command, Commands, Found, Update, config_path, connect};
use crate::icons::Icons;

mod footer;
mod glyphs;
mod header;
mod keymap;
mod now_playing;
mod offline;
mod overlays;
mod panel;
mod search;
mod setup;
mod shortcuts;
mod sidebar;
mod theme;
mod widgets;
mod window;

use theme::Theme;
pub use theme::{probe, probe_fonts, probed};

#[derive(Clone)]
enum Intent {
    Room(String),
    Start(String, String),
    /// Start an activity even when it already runs (Shift+click in the sidebar).
    StartAgain(String, String),
    Press(&'static str),
    Refresh,
    Controller,
    Discover,
    SelectController(usize),
    ConnectController,
    Compact,
    Search,
    Help,
    Integrations,
    Close,
    CloseWindow,
    Quit,
    More(bool),
    Dismiss,
    Player(now_playing::Action),
}

#[derive(Clone, Copy, PartialEq)]
enum Overlay {
    Controller,
    Search,
    Help,
    Integrations,
    AppleTvPin,
    AppleTvForget,
}

/// After a dialog closes on a click, pointer presses are ignored this long, so the second click
/// of a double-click does not land on whatever was under the dialog.
const CLICK_THROUGH: Duration = Duration::from_millis(350);

pub struct Remote {
    tx: Commands,
    rooms: Vec<Room>,
    room_id: Option<String>,
    capabilities: HashMap<String, Controls>,
    /// Each room's volume, by room id, where the controller reports it.
    volumes: HashMap<String, Volume>,
    online: bool,
    connected_once: bool,
    compact: bool,
    overlay: Option<Overlay>,
    focus: FocusHandle,
    search: Entity<InputState>,
    cursor: usize,
    controller: Option<String>,
    controller_input: Entity<InputState>,
    player: now_playing::NowPlaying,
    controllers: Vec<Found>,
    controller_cursor: Option<usize>,
    controller_scroll: ScrollHandle,
    controller_message: String,
    discovering: bool,
    connecting: bool,
    search_scroll: ScrollHandle,
    icons: Icons,
    theme: Theme,
    feedback: String,
    feedback_until: Option<Instant>,
    /// The compositor left decorations to the app (e.g. GNOME on Wayland).
    csd: bool,
    /// The desktop's dark preference; None until known, which counts as dark.
    system_dark: Option<bool>,
    drag_armed: bool,
    /// Which key is down, to tell a new press from auto-repeat (keymap.rs).
    keys: keymap::KeyState,
    /// Keyboard hold-to-repeat: button, first press, last tap. Ended on key up; the button is
    /// drawn pressed meanwhile.
    key_repeat: Option<(&'static str, Instant, Instant)>,
    /// The window has keyboard focus; holds end when it loses it.
    active: bool,
    /// Pointer presses are ignored until then (see CLICK_THROUGH).
    pointer_guard: Option<Instant>,
    /// The Full size to return to after Mini.
    restore_size: Option<Size<Pixels>>,
    /// The window was maximised or fullscreen at the last render.
    maximized: bool,
    tiling: bool,
    /// The window has grown once by the client-side decoration frame (see `fit_frame`).
    framed: bool,
    /// Pressed look, hold-to-repeat, More panel and the pending start (panel.rs).
    pressed: Option<(String, Instant)>,
    held: Option<(String, Instant)>,
    /// A key that is down and can be held on the device (panel.rs).
    long_press: Option<panel::LongPress>,
    /// The click that ends a pointer hold is not a tap.
    swallow_click: bool,
    more_open: bool,
    pending_start: Option<(String, String, Instant)>,
    /// Footer messages and the offline panel.
    failure: Option<(String, Instant)>,
    sent: Option<(String, Instant)>,
    offline_since: Option<Instant>,
    offline_clock: String,
    retry_at: Option<Instant>,
    last_error: String,
}

impl Remote {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tx, updates) = connect();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search rooms, activities and buttons")
        });
        cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.cursor = 0;
                this.search_scroll.set_offset(point(px(0.0), px(0.0)));
                cx.notify();
            }
        })
        .detach();
        let controller_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("controller.local or an IP address"));
        let player = now_playing::NowPlaying::new(window, cx);
        cx.subscribe_in(
            &controller_input,
            window,
            |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value();
                    this.controller_cursor = this
                        .controllers
                        .iter()
                        .position(|found| found.host == value.trim());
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
                            Update::Setup => {
                                this.controller_message.clear();
                                this.discovering = true;
                                this.overlay = Some(Overlay::Controller);
                                this.controller_input
                                    .update(cx, |input, cx| input.focus(window, cx));
                            }
                            // The list only grows during a scan, so the cursor stays valid.
                            Update::Discovered(controllers) if this.discovering => {
                                this.controllers = controllers
                            }
                            Update::Discovered(_) => {}
                            Update::DiscoveryDone => this.discovering = false,
                            Update::Controller(address) => {
                                if this.controller.as_ref() != Some(&address) {
                                    this.capabilities.clear();
                                    this.volumes.clear();
                                    this.rooms.clear();
                                    this.room_id = None;
                                    this.online = false;
                                }
                                this.rooms.clear();
                                this.controller = Some(address);
                                this.connecting = false;
                                if this.overlay == Some(Overlay::Controller) {
                                    this.overlay = None;
                                    this.guard_pointer();
                                    window.focus(&this.focus, cx);
                                }
                            }
                            // A scan may still run: only DiscoveryDone ends it.
                            Update::SetupError(error) => {
                                this.controller_message = error;
                                this.connecting = false;
                            }

                            Update::Rooms(rooms) => {
                                if !rooms.iter().any(|r| Some(&r.id) == this.room_id.as_ref()) {
                                    this.room_id = rooms.first().map(|room| room.id.clone());
                                }
                                if !this.online {
                                    this.feedback.clear();
                                }
                                // A hold means "this key in this state": any change ends it.
                                let state = |rooms: &[Room]| {
                                    rooms
                                        .iter()
                                        .map(|r| (r.id.clone(), r.current.clone()))
                                        .collect::<Vec<_>>()
                                };
                                if state(&rooms) != state(&this.rooms) {
                                    this.end_holds();
                                }
                                this.rooms = rooms;
                                this.online = true;
                                this.offline_since = None;
                                this.retry_at = None;
                                this.connected_once = true;
                                this.resolve_pending();
                            }
                            Update::Capabilities(activity, buttons) => {
                                this.capabilities.insert(activity, buttons);
                            }
                            Update::Volumes(volumes) => {
                                this.volumes = this.by_room(volumes);
                            }
                            Update::VolumeChanged(volumes) => {
                                // An event may carry only what changed: what it leaves out
                                // stays as it was (the next poll corrects it if need be).
                                for (room, change) in this.by_room(volumes) {
                                    let volume = this.volumes.entry(room).or_default();
                                    if change.level.is_some() || change.text.is_some() {
                                        volume.level = change.level;
                                        volume.text = change.text;
                                    }
                                    if change.muted.is_some() {
                                        volume.muted = change.muted;
                                    }
                                }
                            }
                            Update::Offline { error, retry_in } => {
                                this.online = false;
                                this.volumes.clear();
                                this.end_holds();
                                this.connected_once = true;
                                if this.offline_since.is_none() {
                                    // The offline panel says it all; an old failure would only compete.
                                    this.failure = None;
                                    this.sent = None;
                                    this.offline_since = Some(Instant::now());
                                    this.offline_clock = offline::clock();
                                }
                                this.retry_at = Some(Instant::now() + retry_in);
                                this.last_error = error;
                            }
                            Update::Sent { room, button } => {
                                this.failure = None;
                                if let Some(room) = this.rooms.iter().find(|r| r.id == room) {
                                    let label = roomie_linux::lexicon::label(&button);
                                    this.sent = Some((
                                        format!("Sent to {}: {label}", room.name),
                                        Instant::now(),
                                    ));
                                }
                            }
                            Update::Failed {
                                what,
                                reason,
                                not_sent,
                            } => {
                                // A failed start ends the Starting state.
                                if this
                                    .pending_start
                                    .as_ref()
                                    .is_some_and(|(_, activity, _)| *activity == what)
                                {
                                    this.pending_start = None;
                                }
                                let name = this
                                    .rooms
                                    .iter()
                                    .flat_map(|room| &room.activities)
                                    .find(|activity| activity.id == what)
                                    .map_or_else(
                                        || roomie_linux::lexicon::label(&what).to_owned(),
                                        |activity| activity.name.clone(),
                                    );
                                let verb = if not_sent {
                                    "wasn't sent"
                                } else {
                                    "may not have been sent"
                                };
                                this.sent = None;
                                this.failure =
                                    Some((format!("{name} {verb}. {reason}"), Instant::now()));
                            }
                            Update::Dropped { count, reason } => {
                                let line = match count {
                                    1 => format!("A press wasn't sent. {reason}"),
                                    n => format!("{n} presses weren't sent. {reason}"),
                                };
                                // Follows the failure that held them up, if there was one.
                                let line = match this.failure.take() {
                                    Some((before, at)) if at.elapsed() < Duration::from_secs(1) => {
                                        format!("{before} {line}")
                                    }
                                    _ => line,
                                };
                                this.sent = None;
                                this.failure = Some((line, Instant::now()));
                            }
                            Update::Notice(message) if this.online => this.notice(message),
                            Update::Notice(_) => {}
                        }
                        this.select_player(window, cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // Keys and buttons held down when the window loses focus never see their release.
        cx.observe_window_activation(window, |this, window, cx| {
            this.active = window.is_window_active();
            if !this.active {
                this.keys.clear();
                this.end_holds();
                cx.notify();
            }
        })
        .detach();
        // GPUI starts at Light and moves only when the portal reports a scheme. It also calls this
        // for decoration changes, so only a changed value counts as the user's preference.
        let mut seen = window.appearance();
        cx.observe_window_appearance(window, move |this, window, cx| {
            if window.appearance() != seen {
                seen = window.appearance();
                this.system_dark = Some(seen == WindowAppearance::Dark);
                this.refresh_theme(cx);
            }
        })
        .detach();
        let system_dark = theme::system()
            .and_then(|system| system.dark)
            .or((window.appearance() == WindowAppearance::Dark).then_some(true));
        let theme = Theme::load(system_dark.unwrap_or(true));
        theme.apply_to_components(cx);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_secs(2)).await;
                if view
                    .update(cx, |this, cx| {
                        // A slow portal answers after the window opened.
                        if this.system_dark.is_none() {
                            this.system_dark = theme::system().and_then(|system| system.dark);
                        }
                        this.refresh_theme(cx);
                        if this
                            .feedback_until
                            .is_some_and(|deadline| Instant::now() >= deadline)
                        {
                            this.feedback.clear();
                            this.feedback_until = None;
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
        // A twice-a-second tick for playback, the offline countdown and footer timeouts.
        let ticker = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            loop {
                ticker.timer(Duration::from_millis(500)).await;
                if view
                    .update_in(cx, |this, window, cx| {
                        this.select_player(window, cx);
                        this.refresh_player(window, cx);
                        this.footer_tick(cx);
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
            volumes: HashMap::new(),
            online: false,
            connected_once: false,
            compact: false,
            overlay: None,
            focus,
            search,
            cursor: 0,
            controller: None,
            controller_input,
            player,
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
            theme,
            feedback: String::new(),
            feedback_until: None,
            csd: false,
            system_dark,
            drag_armed: false,
            keys: keymap::KeyState::new(cx.compositor_name() == "X11"),
            key_repeat: None,
            active: window.is_window_active(),
            pointer_guard: None,
            restore_size: None,
            maximized: false,
            tiling: window::tiling_compositor(),
            framed: false,
            pressed: None,
            held: None,
            long_press: None,
            swallow_click: false,
            more_open: false,
            failure: None,
            sent: None,
            offline_since: None,
            offline_clock: String::new(),
            retry_at: None,
            last_error: String::new(),
            pending_start: None,
        }
    }

    fn room(&self) -> Option<&Room> {
        self.rooms
            .iter()
            .find(|room| Some(&room.id) == self.room_id.as_ref())
    }

    fn supports(&self, room: &Room, button: &str) -> bool {
        button == "ActivityOff"
            || room
                .current
                .as_ref()
                .and_then(|id| self.capabilities.get(id))
                .is_none_or(|set| set.buttons.contains(button))
    }

    /// Volumes by the id of the room they belong to. The controller names the room by its id,
    /// or by its name when it sends no id. Left out: a room this app does not list, and a room
    /// named twice (two answers for one room say nothing certain about either).
    fn by_room(&self, volumes: Vec<RoomVolume>) -> HashMap<String, Volume> {
        let mut rooms = HashMap::new();
        let mut twice = Vec::new();
        for entry in volumes {
            let room = match (&entry.room_id, &entry.room_name) {
                (Some(id), _) => self.rooms.iter().find(|room| &room.id == id),
                (None, Some(name)) => self
                    .rooms
                    .iter()
                    .find(|room| room.name.eq_ignore_ascii_case(name)),
                (None, None) => None,
            };
            if let Some(room) = room
                && rooms.insert(room.id.clone(), entry.volume).is_some()
            {
                twice.push(room.id.clone());
            }
        }
        for room in twice {
            rooms.remove(&room);
        }
        rooms
    }

    fn notice(&mut self, message: String) {
        self.feedback = message;
        self.feedback_until = Some(Instant::now() + Duration::from_secs(4));
    }

    fn send(&mut self, command: Command) {
        if !self.tx.try_send(command) {
            self.notice("Controller request could not be queued".into());
        }
    }

    /// Ends any mouse or keyboard hold (a repeat, or a button held on the device) and its
    /// pressed look.
    fn end_holds(&mut self) {
        self.held = None;
        self.key_repeat = None;
        self.drop_press();
    }

    /// One tap of `button` in the selected room, if it can be sent now.
    fn tap(&mut self, button: &str) {
        if let Some((room, button)) = self.target(button) {
            // Off during a start: the start is over, whatever Roomie does with it.
            if button == "ActivityOff"
                && self
                    .pending_start
                    .as_ref()
                    .is_some_and(|(r, _, _)| *r == room)
            {
                self.pending_start = None;
            }
            self.send(Command::Press(room, button));
        }
    }

    /// Ignore pointer presses for a moment: a dialog just closed under the pointer.
    fn guard_pointer(&mut self) {
        self.pointer_guard = Some(Instant::now() + CLICK_THROUGH);
    }

    fn pointer_blocked(&self) -> bool {
        self.pointer_guard
            .is_some_and(|until| Instant::now() < until)
    }

    /// Why starting `activity` in `room` is refused, if it is: a start is already pending there,
    /// or the activity already runs (unless `again`, Shift+click).
    fn start_refused(&self, room: &str, activity: &str, again: bool) -> Option<String> {
        let room = self.rooms.iter().find(|r| r.id == room)?;
        let pending = self
            .pending_start
            .as_ref()
            .filter(|(r, _, _)| *r == room.id)
            .map(|(_, pending, _)| pending.as_str());
        start_refusal(room, pending, activity, again)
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
        let again = matches!(intent, Intent::StartAgain(..));
        match intent {
            Intent::Room(id) => {
                if self.room_id.as_ref() != Some(&id) {
                    self.more_open = false;
                    self.end_holds();
                }
                self.room_id = Some(id);
                self.overlay = None;
            }
            Intent::Start(..) | Intent::StartAgain(..) if !self.online => {}
            Intent::Start(room, activity) | Intent::StartAgain(room, activity) => {
                if let Some(refused) = self.start_refused(&room, &activity, again) {
                    self.overlay = None;
                    self.notice(refused);
                } else {
                    self.room_id = Some(room.clone());
                    self.overlay = None;
                    self.send(Command::Start(activity.clone()));
                    self.start_pending(&room, &activity, cx);
                }
            }
            Intent::Press(button) => self.tap(button),
            Intent::Controller => {
                self.end_holds();
                self.overlay = Some(Overlay::Controller);
                self.controller_cursor = None;
                self.controller_message.clear();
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
                if let Some(Found { host: address, .. }) = self.controllers.get(index) {
                    self.controller_cursor = Some(index);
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
                } else if self.tx.try_send(Command::Connect(address)) {
                    self.connecting = true;
                    self.controller_message.clear();
                } else {
                    self.controller_message = "Controller request could not be queued.".into();
                }
            }
            Intent::ConnectController => {}
            Intent::Refresh => self.send(Command::Refresh),
            Intent::Compact => self.toggle_compact(window),
            Intent::CloseWindow => window.remove_window(),
            Intent::Quit => cx.quit(),
            Intent::More(open) => self.more_open = open,
            Intent::Search => {
                self.end_holds();
                self.overlay = Some(Overlay::Search);
                self.cursor = 0;
                self.search_scroll.set_offset(point(px(0.0), px(0.0)));
                // The full hint does not fit the dialog in a narrow window.
                let hint = if window.viewport_size().width < px(480.0) {
                    "Search"
                } else {
                    "Search rooms, activities and buttons"
                };
                self.search.update(cx, |input, cx| {
                    input.set_placeholder(hint, window, cx);
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
            }
            Intent::Help => {
                self.end_holds();
                self.overlay = Some(Overlay::Help);
            }
            Intent::Integrations => {
                if !self.compact && self.overlay.is_none() {
                    self.end_holds();
                    self.overlay = Some(Overlay::Integrations);
                }
            }
            Intent::Dismiss => self.failure = None,
            Intent::Player(action) => self.player_action(action, window, cx),
            Intent::Close => {
                if self.overlay == Some(Overlay::AppleTvPin) {
                    self.player_action(now_playing::Action::Cancel, window, cx);
                } else if self.overlay != Some(Overlay::Controller) || self.can_close_controller() {
                    self.overlay = None;
                }
            }
        }
        self.select_player(window, cx);
        if !matches!(
            self.overlay,
            Some(Overlay::Search | Overlay::Controller | Overlay::AppleTvPin)
        ) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Reloads the theme (Omarchy file, system preference) and follows it when it changed.
    fn refresh_theme(&mut self, cx: &mut Context<Self>) {
        let theme = Theme::load(self.system_dark.unwrap_or(true));
        if theme != self.theme {
            theme.apply_to_components(cx);
            self.theme = theme;
            cx.notify();
        }
    }

    fn can_close_controller(&self) -> bool {
        self.controller.is_some() && !self.connecting
    }

    fn discover(&mut self) {
        if !self.discovering && !self.connecting {
            if self.tx.try_send(Command::Discover) {
                self.discovering = true;
                self.controllers.clear();
                self.controller_cursor = None;
                self.controller_scroll.set_offset(point(px(0.0), px(0.0)));
                self.controller_message.clear();
            } else {
                self.controller_message = "Discovery request could not be queued.".into();
            }
        }
    }
}

impl Remote {
    fn footer_tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let expired = |message: &Option<(String, Instant)>, after: u64| {
            message
                .as_ref()
                .is_some_and(|(_, at)| now >= *at + Duration::from_secs(after))
        };
        let mut changed = self.offline_since.is_some();
        if expired(&self.sent, 2) {
            self.sent = None;
            changed = true;
        }
        if expired(&self.failure, 10) {
            self.failure = None;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }
}

/// Why starting `activity` in `room` is refused, if it is. One rule for every way to start
/// (sidebar, tiles, Alt+digit, search): never while that room has a start `pending`, and never
/// an activity the controller reports running unless `again` (Shift+click).
fn start_refusal(
    room: &Room,
    pending: Option<&str>,
    activity: &str,
    again: bool,
) -> Option<String> {
    let name = |id: &str| {
        room.activities
            .iter()
            .find(|a| a.id == id)
            .map_or(id.to_owned(), |a| a.name.clone())
    };
    if let Some(pending) = pending {
        return Some(format!(
            "Starting {}. Wait until Roomie reports it running.",
            name(pending)
        ));
    }
    (!again && room.running().is_some_and(|a| a.id == activity)).then(|| {
        format!(
            "{} is already on. Shift+click it in the list to run it again.",
            name(activity)
        )
    })
}

impl Render for Remote {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.csd = matches!(window.window_decorations(), Decorations::Client { .. });
        self.fit_frame(window);
        self.follow_maximize(window);
        let wide = !self.compact && window.viewport_size().width >= px(681.0);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(self.theme.chrome)
            .text_color(self.theme.text)
            .text_size(px(13.0))
            // A tighter line height; GPUI's default (1.618) spreads wrapped text too far apart.
            .line_height(relative(1.35))
            .font_family(self.theme.font.clone())
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key_down))
            .capture_key_up(cx.listener(Self::key_up))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                if this.overlay == Some(Overlay::Search) {
                    this.search_select(window, cx);
                } else if this.overlay == Some(Overlay::Controller) {
                    cx.stop_propagation();
                    this.perform(Intent::ConnectController, window, cx);
                } else if this.overlay == Some(Overlay::AppleTvPin) {
                    cx.stop_propagation();
                    this.perform(Intent::Player(now_playing::Action::SubmitPin), window, cx);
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
            .child(self.header(window, cx))
            // The choose-controller page takes the place of the body and footer.
            .when(self.setup_open(), |root| root.child(self.setup_page(cx)))
            .when(!self.setup_open(), |root| {
                root.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        // A tiling compositor keeps Mini at the tile's size: centre the controls
                        // on the panel colour, so the tile reads as one surface.
                        .when(self.compact && self.tiling, |body| {
                            body.items_center().bg(self.theme.surface)
                        })
                        .when(wide, |body| body.child(self.sidebar(cx)))
                        .map(|body| {
                            if self.offline_since.is_some() {
                                body.child(self.offline(cx))
                            } else {
                                body.child(self.article(window, cx))
                            }
                        }),
                )
                .when(!self.compact, |root| root.child(self.footer(wide, cx)))
            })
            .children(self.overlay.map(|overlay| self.overlay(overlay, cx)))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/state.rs"]
mod tests;
