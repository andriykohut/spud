/// A key binding's keystroke with the platform's main modifier: `secondary!("z")` is
/// Cmd+Z on a Mac and Ctrl+Z elsewhere, as Mac shortcuts use Cmd where PC ones use Ctrl.
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

mod clipboard;
mod jobs;
mod keys;
mod layout;
mod palette;
mod pane;
mod settings;
mod settings_screen;
mod theme;
mod viewer;
mod watch;
mod workspace;

use std::path::PathBuf;

use gpui_kit::{component::TitleBar, *};
use settings::Store;
use spud_core::state::Place;
use workspace::Workspace;

fn main() {
    // Usage: spud-fm [left-dir] [right-dir]; without them, spud reopens where it was left, or
    // in the current directory.
    let args: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(|d| std::path::absolute(&d).unwrap_or_else(|_| PathBuf::from(d)))
        .collect();
    let cwd = std::env::current_dir().expect("current directory");
    let state_file = spud_core::settings::state_dir().map(|d| d.join("state.toml"));

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            Store::init(spud_core::settings::dir(), cx);
            theme::follow_text_size(cx);
            pane::bind_keys(cx);
            workspace::bind_keys(cx);
            jobs::bind_keys(cx);
            viewer::bind_keys(cx);
            settings_screen::bind_keys(cx);
            // After every default key, which the settings file's keys build on.
            keys::follow(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let start = settings::start(&args, &cwd, state_file.as_deref(), cx);
            let placed = start.window.as_ref().and_then(|place| placed(place, cx));
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("spud.fm".into()),
                    // Centres the Mac's traffic lights in the 28px bar the workspace draws.
                    traffic_light_position: Some(point(px(9.), px(6.))),
                    ..TitleBar::title_bar_options()
                }),
                // X11 keeps the window manager's frame: GPUI's own frame there has an
                // invisible shadow ring that takes clicks meant for the windows below.
                window_decorations: (cx.compositor_name() == "Wayland")
                    .then_some(WindowDecorations::Client),
                window_bounds: Some(placed.as_ref().map_or_else(
                    || {
                        WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(1200.), px(760.)),
                            cx,
                        ))
                    },
                    |(bounds, _)| *bounds,
                )),
                display_id: placed.as_ref().and_then(|(_, display)| *display),
                ..TitleBar::window_options()
            };
            let state_file = state_file.clone();
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Workspace::new(start, state_file, window, cx))
            })
            .expect("failed to open window");
            cx.activate(true);
        });
}

/// Where the window goes back to from `place`: its bounds, and the screen
/// it was on. `None` when that screen is gone or the bounds are off every
/// connected screen, so the window opens at its default place instead.
fn placed(place: &Place, cx: &App) -> Option<(WindowBounds, Option<DisplayId>)> {
    let bounds = Bounds {
        origin: point(px(place.x), px(place.y)),
        size: size(px(place.width), px(place.height)),
    };
    let displays = cx.displays();
    let display = match &place.display {
        Some(uuid) => Some(
            displays
                .iter()
                .find(|d| d.uuid().is_ok_and(|u| u.to_string() == *uuid))?,
        ),
        None => None,
    };
    let fits = match display {
        Some(display) => display.bounds().intersects(&bounds),
        None => displays.iter().any(|d| d.bounds().intersects(&bounds)),
    };
    fits.then(|| {
        let bounds = if place.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        };
        (bounds, display.map(|d| d.id()))
    })
}
