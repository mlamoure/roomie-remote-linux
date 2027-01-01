use crate::apple_tv_preferences::Preferences;
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::input::{Input, InputEvent, InputState};

use super::glyphs::{Glyph, glyph};
use super::{Intent, Overlay, Remote};
use crate::now_playing::{Phase, Player, Snapshot};

#[derive(Clone, Copy)]
pub(super) enum Action {
    SettingsDone,
    Toggle,
    DismissSession,
    DismissAlways,
    Pair,
    Reconnect,
    OpenPin,
    SubmitPin,
    Cancel,
    OpenForget,
    Forget,
}

impl Action {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::SettingsDone => "Close integrations",
            Self::Toggle => "Toggle Apple TV Now Playing",
            Self::DismissSession => "Hide until Roomie Linux closes",
            Self::DismissAlways => "Hide the pairing prompt for this Apple TV",
            Self::Pair => "Pair Apple TV",
            Self::Reconnect => "Retry Apple TV connection",
            Self::OpenPin => "Enter PIN",
            Self::SubmitPin => "Connect",
            Self::Cancel => "Cancel pairing",
            Self::OpenForget => "Disconnect",
            Self::Forget => "Forget pairing",
        }
    }
}

pub(super) struct NowPlaying {
    prefs: Preferences,
    prefs_path: Option<std::path::PathBuf>,
    prefs_error: bool,
    backend: Player,
    target: Option<(String, String, String)>,
    snapshot: Snapshot,
    artwork: Option<Arc<Image>>,
    pin: Entity<InputState>,
    submitting_pin: bool,
    pairing: bool,
    forgetting: bool,
    seek_preview: Option<u64>,
    media_revision: usize,
    previous_fill: Option<f32>,
}

impl NowPlaying {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Remote>) -> Self {
        let pin = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("4-digit PIN")
                .validate(|pin, _| {
                    pin.len() <= 4 && pin.bytes().all(|digit| digit.is_ascii_digit())
                })
        });
        cx.subscribe_in(&pin, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let path = crate::backend::config_path()
            .ok()
            .map(|p| p.with_file_name("apple-tv.json"));
        let loaded = path.as_deref().map(Preferences::read).transpose();
        // Never overwrite a file we could not read.
        let prefs_error = loaded.is_err() || path.is_none();
        Self {
            prefs: loaded.ok().flatten().unwrap_or_default(),
            prefs_path: path.filter(|_| !prefs_error),
            prefs_error,
            backend: Player::new(),
            target: None,
            snapshot: Snapshot::default(),
            artwork: None,
            pin,
            submitting_pin: false,
            pairing: false,
            forgetting: false,
            seek_preview: None,
            media_revision: 0,
            previous_fill: None,
        }
    }
}

fn valid_pin(pin: &str) -> bool {
    pin.len() == 4 && pin.bytes().all(|digit| digit.is_ascii_digit())
}

fn clock(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes >= 60 {
        format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60)
    } else {
        format!("{minutes}:{:02}", seconds % 60)
    }
}

fn secondary_text(snapshot: &Snapshot) -> String {
    let episode = match (snapshot.season, snapshot.episode) {
        (Some(season), Some(episode)) => format!("S{season} E{episode}"),
        (None, Some(episode)) => format!("Episode {episode}"),
        (Some(season), None) => format!("Season {season}"),
        (None, None) => String::new(),
    };
    let series = if snapshot.series == snapshot.title {
        ""
    } else {
        &snapshot.series
    };
    let context = [series, episode.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    if context.is_empty() {
        snapshot.artist.clone()
    } else {
        context
    }
}

fn has_media(snapshot: &Snapshot) -> bool {
    snapshot.phase == Phase::Connected
        && (snapshot.playing
            || snapshot.live
            || !snapshot.title.is_empty()
            || !snapshot.series.is_empty()
            || !snapshot.artist.is_empty()
            || snapshot.position.is_some_and(|seconds| seconds > 0)
            || snapshot.duration.is_some_and(|seconds| seconds > 0)
            || snapshot.artwork.is_some())
}

fn same_media(a: &Snapshot, b: &Snapshot) -> bool {
    (
        a.phase, &a.app, &a.title, &a.series, &a.artist, a.season, a.episode, a.duration,
    ) == (
        b.phase, &b.app, &b.title, &b.series, &b.artist, b.season, b.episode, b.duration,
    )
}

fn playback_fill(snapshot: &Snapshot) -> Option<f32> {
    let total = snapshot.duration.filter(|&seconds| seconds > 0)?;
    Some(snapshot.position?.min(total) as f32 / total as f32)
}

fn finish_time(now: &jiff::Zoned, remaining: u64) -> Option<String> {
    let end = now.checked_add(Duration::from_secs(remaining)).ok()?;
    Some(end.strftime("%-I:%M %p").to_string())
}

// The helper can send arbitrary text. Only published, fixed messages are displayed.
fn diagnostic(message: &str) -> &'static str {
    match message {
        "Make sure your desktop keyring is available and unlocked, then try again." => {
            "Unlock your desktop keyring, then reconnect."
        }
        "Apple TV is unavailable. Check that it is awake and on your local network." => {
            "Check that the Apple TV is awake and on your local network. Roomie is retrying."
        }
        "Apple TV rejected the saved pairing. Pair it again."
        | "The Apple TV at this address has changed. Pair it again." => {
            "The saved pairing was rejected. Pair this Apple TV again."
        }
        "The PIN expired. Start pairing again." => "The PIN expired. Start pairing again.",
        "Pairing failed. Check Apple TV’s AirPlay settings and try pairing again." => {
            "Check Apple TV’s AirPlay access settings, then pair again."
        }
        "This Apple TV does not provide an AirPlay PIN."
        | "This Apple TV does not offer Now Playing over AirPlay." => {
            "This Apple TV did not offer the AirPlay services needed for Now Playing."
        }
        "The Apple TV connection stopped. Trying again…" => {
            "The connection stopped. Roomie is retrying."
        }
        _ => "Apple TV Now Playing is unavailable. Try reconnecting or pairing again.",
    }
}

fn same_text(a: &Snapshot, b: &Snapshot) -> bool {
    a.device_key == b.device_key
        && (
            a.phase, &a.device, &a.message, &a.app, &a.title, &a.series, &a.artist,
        ) == (
            b.phase, &b.device, &b.message, &b.app, &b.title, &b.series, &b.artist,
        )
        && (
            a.season, a.episode, a.playing, a.position, a.duration, a.can_seek, a.live,
        ) == (
            b.season, b.episode, b.playing, b.position, b.duration, b.can_seek, b.live,
        )
}

impl Remote {
    pub(super) fn select_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .controller
            .as_ref()
            .filter(|_| self.online && !self.connecting && !self.player.prefs.disabled)
            .zip(self.room())
            .and_then(|(host, room)| {
                let activity = room.current.as_ref().filter(|id| !id.is_empty())?;
                let starting = self
                    .pending_start
                    .as_ref()
                    .is_some_and(|(id, _, _)| *id == room.id);
                (!starting).then(|| (host.clone(), room.id.clone(), activity.clone()))
            });
        if target == self.player.target {
            return;
        }
        // The worker keys on controller/activity. A room switch still invalidates the UI.
        if let (Some((host, _, activity)), Some((old_host, _, old_activity))) =
            (&target, &self.player.target)
            && (host, activity) == (old_host, old_activity)
        {
            self.player.backend.select(None);
        }
        self.player.backend.select(
            target
                .as_ref()
                .map(|(host, _, activity)| (host.as_str(), activity.as_str())),
        );
        self.player.target = target;
        self.player.snapshot = Snapshot::default();
        self.player.artwork = None;
        self.player.submitting_pin = false;
        self.player.pairing = false;
        self.player.forgetting = false;
        self.player.seek_preview = None;
        self.player.previous_fill = None;
        self.close_player_dialog(window, cx);
        cx.notify();
    }

    pub(super) fn refresh_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player.target.is_none() {
            return;
        }
        let snapshot = self.player.backend.snapshot();
        let previous = &self.player.snapshot;
        let same_artwork = match (&previous.artwork, &snapshot.artwork) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if same_text(previous, &snapshot) && same_artwork {
            return;
        }
        let phase_changed = previous.phase != snapshot.phase;
        if !same_media(previous, &snapshot) {
            self.player.media_revision = self.player.media_revision.wrapping_add(1);
            self.player.seek_preview = None;
            self.player.previous_fill = None;
        } else if previous.position != snapshot.position {
            self.player.previous_fill = playback_fill(previous).filter(|_| {
                previous
                    .position
                    .zip(snapshot.position)
                    .is_some_and(|(old, new)| snapshot.playing && new >= old && new - old <= 3)
            });
        }
        if phase_changed {
            match snapshot.phase {
                Phase::Connected if self.player.pairing => {
                    self.player.pairing = false;
                    crate::bridge::pairing_changed();
                }
                Phase::Available if self.player.forgetting => {
                    self.player.forgetting = false;
                    crate::bridge::pairing_changed();
                }
                Phase::Error => {
                    self.player.forgetting = false;
                    if self.player.pairing {
                        self.notice(format!(
                            "{} Open Integrations to retry.",
                            diagnostic(&snapshot.message)
                        ));
                    }
                }
                _ => {}
            }
        }
        if !same_artwork {
            self.player.artwork = snapshot.artwork.as_ref().and_then(|bytes| {
                let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    ImageFormat::Png
                } else if bytes.starts_with(b"\xff\xd8\xff") {
                    ImageFormat::Jpeg
                } else {
                    return None;
                };
                Some(Arc::new(Image::from_bytes(format, bytes.as_ref().clone())))
            });
        }
        self.player.snapshot = snapshot;
        if phase_changed {
            self.player.submitting_pin = false;
            match self.player.snapshot.phase {
                Phase::Pin
                    if self.overlay == Some(Overlay::AppleTvPin) || self.overlay.is_none() =>
                {
                    self.open_pin(window, cx);
                }
                Phase::Pairing if self.overlay == Some(Overlay::AppleTvPin) => {
                    self.player.submitting_pin = true;
                    window.focus(&self.focus, cx);
                }
                _ if self.overlay == Some(Overlay::AppleTvPin) => {
                    self.close_player_dialog(window, cx)
                }
                _ => {}
            }
        }
        cx.notify();
    }

    fn open_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_holds();
        self.overlay = Some(Overlay::AppleTvPin);
        self.player.pin.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
    }

    fn close_player_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(
            self.overlay,
            Some(Overlay::AppleTvPin | Overlay::AppleTvForget)
        ) {
            return;
        }
        self.player
            .pin
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.overlay = None;
        self.guard_pointer();
        window.focus(&self.focus, cx);
    }

    pub(super) fn player_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let phase = self.player.snapshot.phase;
        let settings = self.overlay == Some(Overlay::Integrations);
        match action {
            Action::SettingsDone if settings => {
                self.overlay = None;
                self.guard_pointer();
            }
            Action::Toggle if settings => {
                self.player.prefs.disabled = !self.player.prefs.disabled;
                self.save_preferences();
            }
            Action::DismissSession | Action::DismissAlways
                if self.overlay.is_none() && phase == Phase::Available =>
            {
                let s = &self.player.snapshot;
                let permanent = matches!(action, Action::DismissAlways);
                self.player
                    .prefs
                    .dismiss(&s.device_key, &s.device, permanent);
                self.guard_pointer();
                self.notice(if permanent {
                    "Pairing hidden. Restore it in Integrations.".into()
                } else {
                    "Pairing hidden until you quit. Restore it in Integrations.".into()
                });
                if permanent {
                    self.save_preferences();
                }
            }
            Action::Pair
                if (settings || self.overlay.is_none())
                    && matches!(phase, Phase::Available | Phase::Error) =>
            {
                self.overlay = None;
                self.guard_pointer();
                self.player.pairing = true;
                self.player.backend.pair();
            }
            Action::Reconnect if settings && phase == Phase::Error => {
                self.player.backend.select(None);
                let target = self
                    .player
                    .target
                    .as_ref()
                    .map(|(host, _, activity)| (host.as_str(), activity.as_str()));
                self.player.backend.select(target);
                self.player.snapshot = Snapshot::default();
            }
            Action::OpenPin if (settings || self.overlay.is_none()) && phase == Phase::Pin => {
                self.open_pin(window, cx)
            }
            Action::SubmitPin
                if self.overlay == Some(Overlay::AppleTvPin)
                    && phase == Phase::Pin
                    && !self.player.submitting_pin =>
            {
                let pin = self.player.pin.read(cx).value();
                if valid_pin(&pin) {
                    self.player.backend.pin(&pin);
                    self.player.submitting_pin = true;
                    window.focus(&self.focus, cx);
                    self.player
                        .pin
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
            }
            Action::Cancel
                if self.overlay == Some(Overlay::AppleTvPin)
                    || (settings || self.overlay.is_none())
                        && matches!(phase, Phase::Pairing | Phase::Pin) =>
            {
                self.player.pairing = false;
                self.player.backend.cancel();
                self.close_player_dialog(window, cx);
            }
            Action::OpenForget if settings && matches!(phase, Phase::Connected | Phase::Error) => {
                self.end_holds();
                self.overlay = Some(Overlay::AppleTvForget);
            }
            Action::Forget if self.overlay == Some(Overlay::AppleTvForget) => {
                self.player.pairing = false;
                self.player.forgetting = true;
                self.player.backend.forget();
                self.close_player_dialog(window, cx);
            }
            _ => {}
        }
    }

    fn player_button(
        &self,
        id: &'static str,
        label: &'static str,
        action: Action,
        primary: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = &self.theme;
        let (bg, ink) = if primary {
            (theme.accent, theme.onaccent)
        } else {
            (theme.raised, theme.text)
        };
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(action.label())
            .flex_none()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .bg(bg)
            .text_color(ink)
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|style| style.opacity(0.85))
            .on_click(cx.listener(move |this, _, window, cx| {
                if !this.pointer_blocked() {
                    this.perform(Intent::Player(action), window, cx);
                }
            }))
            .child(label)
    }

    pub(super) fn transport_face(&self) -> (&'static str, Glyph) {
        let snapshot = &self.player.snapshot;
        if has_media(snapshot) {
            if snapshot.playing {
                ("Pause", Glyph::Pause)
            } else {
                ("Play", Glyph::Play)
            }
        } else {
            ("Play or pause", Glyph::PlayPause)
        }
    }

    pub(super) fn now_playing_card(&self, cx: &Context<Self>) -> Option<Div> {
        let s = &self.player.snapshot;
        let theme = &self.theme;
        let card = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.0))
            .w_full()
            .max_w(px(380.0))
            .mx_auto()
            .mt(px(14.0))
            .p(px(10.0))
            .bg(theme.chrome)
            .border_1()
            .border_color(theme.line)
            .rounded(px(10.0));
        if has_media(s) {
            return Some(card.child(self.playback_details(cx).with_animation(
                ("media", self.player.media_revision),
                Animation::new(Duration::from_millis(160)),
                |row, delta| row.opacity(0.65 + delta * 0.35),
            )));
        }
        let label = |text| div().text_size(px(12.0)).text_color(theme.dim).child(text);
        let cancel = || self.player_button("apple-tv-cancel", "Cancel", Action::Cancel, false, cx);
        match s.phase {
            Phase::Available if !self.player.prefs.dismissed(&s.device_key) => Some(
                card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(label("Show media from Apple TV"))
                        .child(self.player_button(
                            "apple-tv-pair",
                            "Pair Apple TV",
                            Action::Pair,
                            true,
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.dim)
                                .child(s.device.clone()),
                        )
                        .child(self.player_button(
                            "hide-pair",
                            "Don’t show again",
                            Action::DismissAlways,
                            false,
                            cx,
                        ))
                        .child(self.player_button(
                            "dismiss-pair",
                            "×",
                            Action::DismissSession,
                            false,
                            cx,
                        )),
                ),
            ),
            Phase::Pairing => Some(
                card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(label("Pairing Apple TV…"))
                        .child(cancel()),
                ),
            ),
            Phase::Pin => Some(
                card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(label("Apple TV is ready to pair"))
                        .child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .child(self.player_button(
                                    "apple-tv-pin",
                                    "Enter PIN",
                                    Action::OpenPin,
                                    true,
                                    cx,
                                ))
                                .child(cancel()),
                        ),
                ),
            ),
            _ => None,
        }
    }

    fn playback_details(&self, cx: &Context<Self>) -> Div {
        let s = &self.player.snapshot;
        let theme = &self.theme;
        let mut secondary = secondary_text(s);
        let title = if !s.title.is_empty() {
            s.title.clone()
        } else if !secondary.is_empty() {
            std::mem::take(&mut secondary)
        } else {
            "Apple TV".into()
        };
        let state = if s.live {
            "Live"
        } else if s.playing {
            "Playing"
        } else {
            "Paused"
        };
        let app_and_state = if s.app.is_empty() {
            state.to_owned()
        } else {
            format!("{} · {state}", s.app)
        };
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(2.0))
            .child(
                div()
                    .truncate()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(11.0))
                    .text_color(if s.live { theme.accent } else { theme.dim })
                    .child(app_and_state),
            )
            .when(!secondary.is_empty(), |text| {
                text.child(
                    div()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(theme.dim)
                        .child(secondary),
                )
            })
            .children(self.playback_timing(cx));
        let ink = theme.dim;
        let fallback = move || {
            div()
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(glyph(Glyph::Tv, 24.0, ink))
                .into_any_element()
        };
        let artwork = self
            .player
            .artwork
            .clone()
            .map_or_else(fallback, |artwork| {
                img(artwork)
                    .object_fit(ObjectFit::Cover)
                    .size_full()
                    .with_fallback(fallback)
                    .with_loading(fallback)
                    .into_any_element()
            });
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .size(px(60.0))
                    .flex_none()
                    .rounded(px(7.0))
                    .overflow_hidden()
                    .bg(theme.raised)
                    .child(artwork),
            )
            .child(text)
    }

    fn playback_timing(&self, cx: &Context<Self>) -> Option<Div> {
        let s = &self.player.snapshot;
        let duration = s.duration.filter(|&seconds| seconds > 0);
        if s.live || s.position.is_none() && duration.is_none() {
            return None;
        }
        let position = s
            .position
            .map(|position| duration.map_or(position, |duration| position.min(duration)));
        let theme = &self.theme;
        let remaining = position
            .zip(duration)
            .map(|(position, duration)| duration - position);
        let ends = remaining
            .filter(|&seconds| s.playing && seconds > 0)
            .and_then(|seconds| finish_time(&jiff::Zoned::now(), seconds));
        let preview = self
            .player
            .seek_preview
            .filter(|_| s.can_seek && self.overlay.is_none());
        let times = div()
            .flex()
            .justify_between()
            .gap(px(4.0))
            .text_size(px(10.0))
            .text_color(theme.dim)
            .child(div().truncate().child(if let Some(seconds) = preview {
                format!("Seek to {}", clock(seconds))
            } else {
                position.map(clock).unwrap_or_default()
            }))
            .child(div().truncate().child(match (remaining, duration, ends) {
                (Some(left), _, Some(end)) => format!("−{} · Ends {end}", clock(left)),
                (Some(left), _, None) => format!("−{}", clock(left)),
                (None, Some(total), _) => clock(total),
                _ => String::new(),
            }));
        let Some(duration) = duration else {
            return Some(times);
        };
        let fill = playback_fill(s).unwrap_or(0.0);
        let bar = div().h_full().bg(theme.accent);
        let bar = if let Some(previous) = self.player.previous_fill {
            bar.with_animation(
                ("playback-fill", position.unwrap_or_default() as usize),
                Animation::new(Duration::from_millis(220)),
                move |bar, delta| bar.w(relative(previous + (fill - previous) * delta)),
            )
            .into_any_element()
        } else {
            bar.w(relative(fill)).into_any_element()
        };
        let track = div()
            .id("apple-tv-progress")
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(duration as f64)
            .when_some(position, |track, position| {
                track.aria_numeric_value(position as f64)
            })
            .relative()
            .flex()
            .items_center()
            .h(px(14.0))
            .child(
                div()
                    .w_full()
                    .h(px(4.0))
                    .rounded_full()
                    .bg(theme.line)
                    .overflow_hidden()
                    .child(bar),
            )
            .when_some(preview, |track, preview| {
                track.child(
                    div()
                        .absolute()
                        .left(relative(preview as f32 / duration as f32))
                        .size(px(8.0))
                        .ml(px(-4.0))
                        .rounded_full()
                        .bg(theme.text),
                )
            });
        let track = if s.can_seek {
            let bounds = Rc::new(Cell::new(Bounds::default()));
            let measured = bounds.clone();
            let position_on_track = bounds.clone();
            let revision = self.player.media_revision;
            track
                .child(
                    canvas(move |bounds, _, _| measured.set(bounds), |_, (), _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .role(Role::Slider)
                .aria_label("Seek Apple TV playback")
                .cursor_pointer()
                .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    let bounds = position_on_track.get();
                    let preview = seek_seconds(
                        f32::from(event.position.x - bounds.origin.x),
                        f32::from(bounds.size.width),
                        duration,
                    );
                    if this.overlay.is_none() && this.player.seek_preview != preview {
                        this.player.seek_preview = preview;
                        cx.notify();
                    }
                }))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !hovered && this.player.seek_preview.take().is_some() {
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, _| {
                    let s = &this.player.snapshot;
                    if this.overlay.is_some()
                        || this.pointer_blocked()
                        || !s.can_seek
                        || s.phase != Phase::Connected
                        || s.duration != Some(duration)
                        || s.live
                        || this.player.media_revision != revision
                        || matches!(event, ClickEvent::Keyboard(_))
                    {
                        return;
                    }
                    let bounds = bounds.get();
                    if let Some(seconds) = seek_seconds(
                        f32::from(event.position().x - bounds.origin.x),
                        f32::from(bounds.size.width),
                        duration,
                    ) {
                        this.player.backend.seek(seconds);
                    }
                }))
        } else {
            track
                .role(Role::ProgressIndicator)
                .aria_label("Playback progress")
        };
        Some(div().mt(px(1.0)).child(track).child(times))
    }

    fn save_preferences(&mut self) {
        let player = &mut self.player;
        player.prefs_error = !player
            .prefs_path
            .as_deref()
            .is_some_and(|path| player.prefs.write(path).is_ok());
        if player.prefs_error {
            self.notice("Couldn’t save settings. Changes apply only to this session.".into());
        }
    }

    pub(super) fn integrations_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let prefs = &self.player.prefs;
        let s = &self.player.snapshot;
        let theme = &self.theme;
        let row = || div().flex().flex_none().items_center().gap(px(8.0));
        let name = |label: String| div().flex_1().min_w_0().truncate().child(label);
        let mut content = div()
            .id("integration-list")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .max_h(px(265.0))
            .overflow_y_scroll()
            .text_size(px(13.0))
            .child(
                row()
                    .child(name("Apple TV Now Playing".into()))
                    .child(self.player_button(
                        "toggle-now-playing",
                        if prefs.disabled { "Off" } else { "On" },
                        Action::Toggle,
                        !prefs.disabled,
                        cx,
                    )),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.dim)
                    .child(if prefs.disabled {
                        "Turn on to resume. Saved pairings are kept."
                    } else {
                        "Manage the current player or restore a hidden pairing prompt."
                    }),
            );
        if self.player.prefs_error {
            content = content.child(
                div()
                    .text_color(theme.warn)
                    .child("Settings unavailable. Changes apply only to this session."),
            );
        }
        if !prefs.disabled {
            if s.phase != Phase::Hidden
                && (s.phase != Phase::Available || !prefs.dismissed(&s.device_key))
            {
                let status = match s.phase {
                    Phase::Connected => "Connected",
                    Phase::Available => "Not paired",
                    Phase::Error => "Unavailable",
                    _ => "Pairing",
                };
                content = content.child(
                    row()
                        .child(name(if s.phase == Phase::Error {
                            "Current Apple TV".into()
                        } else {
                            s.device.clone()
                        }))
                        .child(
                            div()
                                .text_color(theme.dim)
                                .text_size(px(11.0))
                                .child(status),
                        ),
                );
                let actions = div().flex().flex_wrap().gap(px(6.0));
                content = match s.phase {
                    Phase::Available => content.child(actions.child(self.player_button(
                        "pair-current",
                        "Pair",
                        Action::Pair,
                        true,
                        cx,
                    ))),
                    Phase::Connected => content.child(actions.child(self.player_button(
                        "disconnect-current",
                        "Disconnect",
                        Action::OpenForget,
                        false,
                        cx,
                    ))),
                    Phase::Error => content
                        .child(
                            div()
                                .text_color(theme.warn)
                                .text_size(px(12.0))
                                .child(diagnostic(&s.message)),
                        )
                        .child(
                            actions
                                .child(self.player_button(
                                    "reconnect-current",
                                    "Reconnect",
                                    Action::Reconnect,
                                    true,
                                    cx,
                                ))
                                .child(self.player_button(
                                    "pair-current",
                                    "Pair again",
                                    Action::Pair,
                                    false,
                                    cx,
                                ))
                                .child(self.player_button(
                                    "disconnect-current",
                                    "Disconnect",
                                    Action::OpenForget,
                                    false,
                                    cx,
                                )),
                        ),
                    Phase::Pairing | Phase::Pin => content.child(
                        actions
                            .when(s.phase == Phase::Pin, |actions| {
                                actions.child(self.player_button(
                                    "pin-current",
                                    "Enter PIN",
                                    Action::OpenPin,
                                    true,
                                    cx,
                                ))
                            })
                            .child(self.player_button(
                                "cancel-current",
                                "Cancel",
                                Action::Cancel,
                                false,
                                cx,
                            )),
                    ),
                    Phase::Hidden => content,
                };
            } else if s.phase == Phase::Hidden {
                content = content.child(
                    div()
                        .text_color(theme.dim)
                        .text_size(px(12.0))
                        .child("Select a room with an active Apple TV to pair or manage it."),
                );
            }
            for (index, (key, label)) in prefs.dismissed_devices().enumerate() {
                let key = key.clone();
                let enable = div()
                    .id(("restore-player", index))
                    .role(Role::Button)
                    .aria_label(format!("Show pairing prompt for {label}"))
                    .bg(theme.raised)
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .child("Enable")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.overlay == Some(Overlay::Integrations) && !this.pointer_blocked() {
                            this.player.prefs.restore(&key);
                            this.save_preferences();
                            this.guard_pointer();
                            cx.notify();
                        }
                    }));
                content = content.child(
                    row()
                        .child(name(label.clone()))
                        .child(
                            div()
                                .text_color(theme.dim)
                                .text_size(px(11.0))
                                .child("Hidden"),
                        )
                        .child(enable),
                );
            }
        }
        self.player_dialog(
            "Integrations",
            content,
            self.player_button("settings-done", "Done", Action::SettingsDone, true, cx),
        )
        .max_w(px(470.0))
        .max_h(relative(1.0))
    }

    fn player_dialog(
        &self,
        title: &'static str,
        content: impl IntoElement,
        buttons: impl IntoElement,
    ) -> Stateful<Div> {
        let theme = &self.theme;
        div()
            .id("apple-tv-dialog")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .max_w(px(380.0))
            .p(px(16.0))
            .border_1()
            .border_color(theme.line)
            .rounded(px(12.0))
            .bg(theme.surface)
            .role(Role::Dialog)
            .aria_label(title)
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(content)
            .child(div().flex().justify_end().gap(px(8.0)).child(buttons))
    }

    pub(super) fn pin_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let valid = valid_pin(&self.player.pin.read(cx).value()) && !self.player.submitting_pin;
        let buttons = div()
            .flex()
            .gap(px(8.0))
            .child(self.player_button("apple-tv-pin-cancel", "Cancel", Action::Cancel, false, cx))
            .when(valid, |buttons| {
                buttons.child(self.player_button(
                    "apple-tv-pin-submit",
                    "Connect",
                    Action::SubmitPin,
                    true,
                    cx,
                ))
            });
        let content = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_color(self.theme.dim)
                    .child(if self.player.submitting_pin {
                        "Checking the PIN…"
                    } else {
                        "Enter the four-digit PIN displayed on your Apple TV."
                    }),
            )
            .when(!self.player.submitting_pin, |content| {
                content.child(Input::new(&self.player.pin).aria_label("Four-digit Apple TV PIN"))
            });
        self.player_dialog("Pair Apple TV", content, buttons)
    }

    pub(super) fn forget_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let buttons = div()
            .flex()
            .gap(px(8.0))
            .child(
                self.clickable("apple-tv-forget-cancel", "Cancel", Intent::Close, cx)
                    .role(Role::Button),
            )
            .child(self.player_button(
                "apple-tv-forget",
                "Forget pairing",
                Action::Forget,
                true,
                cx,
            ));
        self.player_dialog("Forget Apple TV pairing?",
            div().text_color(self.theme.dim).child("Remove the saved pairing for this Apple TV. You can pair it again in Integrations."),
            buttons)
    }
}

fn seek_seconds(offset: f32, width: f32, duration: u64) -> Option<u64> {
    (width > 0.0 && (0.0..=width).contains(&offset))
        .then(|| (f64::from(offset / width) * duration as f64).round() as u64)
}

#[cfg(test)]
#[path = "../../tests/unit/ui_atv.rs"]
mod tests;
