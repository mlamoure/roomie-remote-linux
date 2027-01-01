mod backend;
mod icons;
mod instance;
mod now_playing;
mod ui;

use std::time::Duration;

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
    // Launched while the app runs: its window comes forward and this launch ends here.
    let shows = match instance::claim() {
        instance::Launch::First(shows) => shows,
        instance::Launch::Second => return,
    };
    gpui_platform::application().run(|cx: &mut App| {
        gpui_component::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // Ask the desktop for its colour scheme and fonts, and give it a moment before the
        // first frame so a light desktop does not flash dark. A slow or broken portal (one that
        // only answers after D-Bus times out) must not hold the window: the theme follows later.
        // Fonts come from kdeglobals and fontconfig in their own task, never behind the portal.
        let fonts = cx.text_system().all_font_names();
        let executor = cx.background_executor().clone();
        let installed = fonts.clone();
        executor
            .spawn(async move { ui::probe_fonts(&installed) })
            .detach();
        executor.spawn(ui::probe(fonts)).detach();
        cx.spawn(async move |cx| {
            for _ in 0..30 {
                if ui::probed() {
                    break;
                }
                executor.timer(Duration::from_millis(10)).await;
            }
            cx.update(|cx| open_window(shows, cx))
        })
        .detach();
        cx.activate(true);
    });
}

/// Opens the window. `shows` yields whenever the app is launched again: the window then comes
/// forward (the compositor decides how far: focused, or marked as wanting attention).
fn open_window(shows: async_channel::Receiver<instance::Shown>, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(840.0), px(680.0)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // Compositors that ignore the request (GNOME) leave decorations to the app; the header
        // then acts as the title bar (ui/window.rs). ROOMIE_DECORATIONS=client asks for that
        // everywhere (for people who prefer it, and to test it on a compositor that would draw).
        window_decorations: Some(
            if std::env::var("ROOMIE_DECORATIONS").is_ok_and(|value| value == "client") {
                WindowDecorations::Client
            } else {
                WindowDecorations::Server
            },
        ),
        app_id: Some("io.github.mlamoure.RoomieLinux".into()),
        ..TitleBar::window_options()
    };
    let opened = cx.open_window(options, |window, cx| {
        window.set_window_title("Roomie");
        let remote = cx.new(|cx| ui::Remote::new(window, cx));
        cx.new(|cx| Root::new(remote, window, cx))
    });
    cx.spawn(async move |cx| {
        let window = opened.await?;
        while let Ok(shown) = shows.recv().await {
            window.update(cx, |_, window, _| window.activate_window())?;
            shown.done();
        }
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}
