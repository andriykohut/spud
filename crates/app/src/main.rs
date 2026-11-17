mod pane;

use std::path::PathBuf;

use gpui_kit::{
    component::{ActiveTheme as _, h_flex},
    *,
};
use pane::Pane;

actions!(workspace, [SwitchPane]);

/// The window's root view: two panes side by side, with Tab moving focus between them.
struct Workspace {
    panes: [Entity<Pane>; 2],
}

impl Workspace {
    fn new(dirs: [PathBuf; 2], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let panes = dirs.map(|dir| cx.new(|cx| Pane::new(dir, window, cx)));
        panes[0].focus_handle(cx).focus(window, cx);
        Self { panes }
    }

    fn switch_pane(&mut self, _: &SwitchPane, window: &mut Window, cx: &mut Context<Self>) {
        let left_active = self.panes[0].focus_handle(cx).contains_focused(window, cx);
        let target = &self.panes[usize::from(left_active)];
        target.focus_handle(cx).focus(window, cx);
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .key_context("Workspace")
            .on_action(cx.listener(Self::switch_pane))
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.panes[0].clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .border_l_1()
                    .border_color(theme.border)
                    .child(self.panes[1].clone()),
            )
    }
}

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
        cx.bind_keys([KeyBinding::new("tab", SwitchPane, Some("Workspace"))]);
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
