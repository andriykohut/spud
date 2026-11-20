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
mod palette;
mod pane;
mod theme;
mod viewer;
mod watch;
mod workspace;

use std::path::PathBuf;

use gpui_kit::{component::TitleBar, *};
use workspace::Workspace;

fn main() {
    // Usage: spud-fm [left-dir] [right-dir]; both default to the current directory.
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let cwd = std::env::current_dir().expect("current directory");
    let left = args.first().cloned().unwrap_or_else(|| cwd.clone());
    let right = args.get(1).cloned().unwrap_or_else(|| left.clone());
    let dirs = [left, right].map(|d| std::path::absolute(&d).unwrap_or(d));

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            pane::bind_keys(cx);
            workspace::bind_keys(cx);
            jobs::bind_keys(cx);
            viewer::bind_keys(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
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
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1200.), px(760.)),
                    cx,
                ))),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Workspace::new(dirs, window, cx))
            })
            .expect("failed to open window");
            cx.activate(true);
        });
}
