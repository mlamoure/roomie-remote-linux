mod backend;
mod icons;
mod ui;

use gpui::{
    App, AppContext as _, Bounds, TaskExt, WindowBounds, WindowDecorations, WindowOptions, px, size,
};
use gpui_component::{Root, TitleBar};

fn main() {
    if std::env::args().skip(1).eq(["--discover"]) {
        match roomie_linux::discovery::discover() {
            Ok(found) if found.is_empty() => {
                println!("No beacons verified. Enter a controller address in the app.")
            }
            Ok(found) => {
                for (host, count) in found {
                    println!("{host}  ({count} rooms)");
                }
            }
            Err(e) => {
                eprintln!("Discovery failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if std::env::args().skip(1).eq(["--check"]) {
        if let Err(error) = backend::check() {
            eprintln!("Controller check failed: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    gpui_platform::application().run(|cx: &mut App| {
        gpui_component::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(792.0), px(650.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_decorations: Some(WindowDecorations::Server),
            app_id: Some("io.github.mlamoure.RoomieLinux".into()),
            ..TitleBar::window_options()
        };
        cx.open_window(options, |window, cx| {
            window.set_window_title("Roomie");
            let remote = cx.new(|cx| ui::Remote::new(window, cx));
            cx.new(|cx| Root::new(remote, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
