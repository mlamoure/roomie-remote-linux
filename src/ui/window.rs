// Window-level behaviour: the header as a title bar when the app draws its own decorations, and
// the Mini/Full size switch.
use gpui::*;

use super::Remote;

/// The Mini remote's content size.
const MINI: Size<Pixels> = Size {
    width: px(380.0),
    height: px(208.0),
};

/// True on compositors that tile windows. There a client resize leaves a black tile, so Mini only
/// changes the title and a compositor rule (packaging/hyprland) may float the window.
pub(super) fn tiling_compositor() -> bool {
    const TILING: &[&str] = &["hyprland", "sway", "niri", "i3", "river"];
    let desktop = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .collect::<Vec<_>>()
        .join(":")
        .to_lowercase();
    desktop.split(':').any(|name| TILING.contains(&name.trim()))
        || [
            "HYPRLAND_INSTANCE_SIGNATURE",
            "SWAYSOCK",
            "I3SOCK",
            "NIRI_SOCKET",
        ]
        .iter()
        .any(|name| std::env::var_os(name).is_some())
}

impl Remote {
    /// Makes `header` the title bar while the compositor leaves decorations to the app: dragging
    /// moves the window, a double click maximises or restores it, a right click opens the window
    /// menu. The move starts on the first motion with the button down, so a click stays a click;
    /// controls inside the header call `window.prevent_default()` on mouse down to never start one.
    pub(super) fn window_drag(&self, header: Div, _window: &Window, cx: &Context<Self>) -> Div {
        if !self.csd {
            return header;
        }
        header
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, _| {
                    if window.default_prevented() {
                        return;
                    }
                    if event.click_count == 2 {
                        this.drag_armed = false;
                        window.zoom_window();
                    } else {
                        this.drag_armed = true;
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.drag_armed = false),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                if this.drag_armed && event.pressed_button == Some(MouseButton::Left) {
                    this.drag_armed = false;
                    window.start_window_move();
                } else if event.pressed_button.is_none() {
                    this.drag_armed = false;
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, event: &MouseDownEvent, window, _| {
                    if !window.default_prevented() {
                        window.show_window_menu(event.position);
                    }
                }),
            )
    }

    /// With client-side decorations the surface also holds the shadow around the content, so the
    /// window opened at the design size shows less. Grow it once by that frame, as soon as it is
    /// known, unless the compositor already decides the size.
    pub(super) fn fit_frame(&mut self, window: &mut Window) {
        if !self.csd
            || self.framed
            || self.tiling
            || window.is_maximized()
            || window.is_fullscreen()
        {
            return;
        }
        let surface = window.viewport_size();
        let content = window.inner_window_bounds().get_bounds().size;
        if content.width < surface.width {
            self.framed = true;
            window.resize(size(
                surface.width * 2.0 - content.width,
                surface.height * 2.0 - content.height,
            ));
        }
    }

    /// Switches Mini and Full. The title always follows (a compositor rule may key off it); the
    /// window resizes itself only on a stacking desktop and never while maximised or fullscreen,
    /// and Full returns to the size it had before Mini.
    pub(super) fn toggle_compact(&mut self, window: &mut Window) {
        self.compact = !self.compact;
        window.set_window_title(if self.compact {
            "Roomie — Mini"
        } else {
            "Roomie"
        });
        if self.tiling {
            self.restore_size = None;
            return;
        }
        // Maximised: the compositor decides the size. A remembered Full size waits for the
        // window to leave that state (follow_maximize).
        if window.is_maximized() || window.is_fullscreen() {
            return;
        }
        // resize() sets the whole surface, which with client-side decorations includes the
        // shadow inset around the content; keep that frame so the content is exactly Mini.
        let surface = window.viewport_size();
        let content = window.inner_window_bounds().get_bounds().size;
        if self.compact {
            self.restore_size = Some(surface);
            window.resize(size(
                MINI.width + (surface.width - content.width),
                MINI.height + (surface.height - content.height),
            ));
        } else if let Some(size) = self.restore_size.take() {
            window.resize(size);
        }
    }

    /// Notices the window leaving the maximised or fullscreen state. If Full was chosen while
    /// it was maximised, the compositor now returns it to the Mini size it had before; restore
    /// the Full size remembered when Mini began instead.
    pub(super) fn follow_maximize(&mut self, window: &mut Window) {
        let maximized = window.is_maximized() || window.is_fullscreen();
        let left = self.maximized && !maximized;
        self.maximized = maximized;
        if left
            && !self.compact
            && !self.tiling
            && let Some(size) = self.restore_size.take()
        {
            window.resize(size);
        }
    }
}
