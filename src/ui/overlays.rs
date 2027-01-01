use gpui::*;

use super::{Overlay, Remote};

impl Remote {
    fn modal(&self, content: impl IntoElement) -> Div {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .p(px(14.0))
            .flex()
            .items_center()
            .justify_center()
            .bg(self.theme.scrim)
            .child(content)
    }

    pub(super) fn overlay(&self, overlay: Overlay, cx: &Context<Self>) -> Div {
        match overlay {
            // The choose-controller page replaces the window body instead (setup.rs).
            Overlay::Controller => div(),
            // Search sits near the top, so its list can grow downwards.
            Overlay::Search => self
                .modal(self.search_dialog(cx))
                .items_start()
                .pt(relative(0.1)),
            Overlay::Help => self.modal(self.help_dialog(cx)),
            Overlay::Integrations => self.modal(self.integrations_dialog(cx)),
            Overlay::AppleTvPin => self.modal(self.pin_dialog(cx)),
            Overlay::AppleTvForget => self.modal(self.forget_dialog(cx)),
        }
    }
}
