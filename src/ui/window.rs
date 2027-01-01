// Window-level behaviour: the header as a title bar when the app draws its own decorations, and
// the initial decoration inset.
use gpui::*;

use super::Remote;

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
}
