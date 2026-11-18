mod jobs;
mod palette;
mod pane;
mod workspace;

use std::path::PathBuf;

use gpui_kit::*;
use workspace::Workspace;

fn main() {
    // Usage: spud-fm [left-dir] [right-dir]; both default to the current directory.
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let cwd = std::env::current_dir().expect("current directory");
    let left = args.first().cloned().unwrap_or_else(|| cwd.clone());
    let right = args.get(1).cloned().unwrap_or_else(|| left.clone());
    let dirs = [left, right].map(|d| std::path::absolute(&d).unwrap_or(d));

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        pane::bind_keys(cx);
        workspace::bind_keys(cx);
        jobs::bind_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("spud.fm".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1200.), px(760.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Workspace::new(dirs, window, cx))
        })
        .expect("failed to open window");
        cx.activate(true);
    });
}
