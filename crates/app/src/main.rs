// A release exe is a Windows GUI program: as a console one, Windows opens a terminal beside it and
// closing that terminal ends spud. Debug builds stay console programs, so `cargo run` shows panics.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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

mod bookmarks;
mod clipboard;
mod compare;
mod drives;
mod finder;
mod fonts;
mod icon;
mod jobs;
mod key_menu;
mod keys;
mod language;
mod layout;
mod menu;
mod menu_bar;
mod open_with;
mod opener;
mod palette;
mod pane;
mod rename_list;
mod settings;
mod settings_screen;
mod text_search;
mod theme;
mod update;
mod viewer;
mod vim_keys;
mod watch;
mod workspace;

use std::path::PathBuf;

use gpui_kit::{component::TitleBar, *};
use settings::Store;
use spud_core::state::Place;
use workspace::Workspace;

/// The ID desktops know spud by: Wayland's app ID and X11's `WM_CLASS` for
/// its window, the name of its Linux desktop entry and icon, and its Mac
/// bundle identifier. It must never change, since macOS keeps the folder
/// access a user grants under it and desktops keep pinned launchers under it.
const APP_ID: &str = "io.github.andriykohut.spud";

fn main() {
    // Usage: spud [left-dir] [right-dir]; without them, spud reopens where it was left, or
    // in the current directory.
    let args: Vec<PathBuf> = spud_core::state::folder_args(std::env::args_os().skip(1))
        .into_iter()
        .map(|d| std::path::absolute(&d).unwrap_or_else(|_| PathBuf::from(d)))
        .collect();
    let cwd = spud_core::state::launch_folder(std::env::current_dir().expect("current directory"));
    let state_file = spud_core::settings::state_dir().map(|d| d.join("state.toml"));

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            #[cfg(target_os = "macos")]
            icon::show_in_dock();
            Store::init(spud_core::settings::dir(), cx);
            language::follow(cx);
            update::init(cx);
            theme::follow_settings(cx);
            pane::bind_keys(cx);
            workspace::bind_keys(cx);
            jobs::bind_keys(cx);
            viewer::bind_keys(cx);
            compare::bind_keys(cx);
            rename_list::bind_keys(cx);
            settings_screen::bind_keys(cx);
            #[cfg(target_os = "macos")]
            menu::bind_keys(cx);
            // After every default key, which the settings file's keys build on.
            keys::follow(cx);
            cx.background_executor()
                .spawn(async { spud_core::archive::clear_stale_temp() })
                .detach();
            // Outside macOS, GPUI quits as the last window closes, before the temporary folder
            // below is cleared.
            cx.set_quit_mode(QuitMode::Explicit);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    // Off the UI thread, which would otherwise keep the closed window on screen,
                    // frozen, while it waits.
                    // shortcut: waits, with the window already gone, for a copy still being
                    // extracted to open or preview, which nothing can cancel; cancel it instead
                    // once extracting runs as a job.
                    let cleared = cx
                        .background_executor()
                        .spawn(async { spud_core::archive::clear_temp() });
                    cx.spawn(async move |cx| {
                        cleared.await;
                        cx.update(|cx| cx.quit());
                    })
                    .detach();
                }
            })
            .detach();
            let start = settings::start(&args, &cwd, state_file.as_deref(), cx);
            let placed = start.window.as_ref().map(|place| placed(place, cx));
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("spud".into()),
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
                icon: Some(icon::window_icon()),
                app_id: Some(APP_ID.into()),
                ..TitleBar::window_options()
            };
            let state_file = state_file.clone();
            let opened = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Workspace::new(start, state_file, window, cx))
            });
            cx.spawn(async move |cx| {
                let (window, workspace) = opened.await.expect("failed to open window");
                cx.update(|cx| {
                    // The workspace hears Quit only through what has the focus inside it, and the
                    // quit key and the Mac's menu work with nothing focused too.
                    cx.on_action(move |_: &workspace::Quit, cx| {
                        let workspace = workspace.clone();
                        // An action runs while its window is being updated, which can't be updated
                        // again until that ends.
                        cx.defer(move |cx| {
                            let _ = window.update(cx, |_, window, cx| {
                                workspace
                                    .update(cx, |this, cx| this.quit(&workspace::Quit, window, cx))
                            });
                        });
                    });
                    cx.activate(true);
                });
            })
            .detach();
        });
}

/// Where the window goes back to from `place`: its bounds, maximized or not
/// as it was, and the screen it was on. When that screen is gone, as when X11
/// and Wayland name screens differently, or the bounds are off every
/// connected screen, the window keeps only its size, shrunk to fit the main
/// screen if need be, and is centred there.
fn placed(place: &Place, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let bounds = Bounds {
        origin: point(px(place.x), px(place.y)),
        size: size(px(place.width), px(place.height)),
    };
    let displays = cx.displays();
    let display = place.display.as_ref().and_then(|uuid| {
        displays
            .iter()
            .find(|d| d.uuid().is_ok_and(|u| u.to_string() == *uuid))
    });
    let fits = match display {
        Some(display) => display.bounds().intersects(&bounds),
        None => place.display.is_none() && displays.iter().any(|d| d.bounds().intersects(&bounds)),
    };
    let (bounds, display) = if fits {
        (bounds, display.map(|d| d.id()))
    } else {
        (Bounds::centered(None, bounds.size, cx), None)
    };
    let bounds = if place.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    (bounds, display)
}

/// Runs the ignored test `test`, named by its full path, alone in a process of its own, and
/// fails if it fails. A test that changes what the whole process shares, such as the language,
/// runs this way, so the tests running beside it don't see the change.
#[cfg(test)]
pub(crate) fn run_alone(test: &str) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            test,
            "--ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    print!("{said}");
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{test} failed");
    assert!(said.contains("1 passed"), "no test {test}");
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; the expansion of
    // `#[gpui_kit::test]` needs the built-in `#[test]` instead.
    use ::core::prelude::v1::test;

    /// A window at `x`, `y` sized `width` x `height`, on the screen `display`.
    fn place(x: f32, y: f32, width: f32, height: f32, display: Option<String>) -> Place {
        Place {
            x,
            y,
            width,
            height,
            maximized: false,
            display,
        }
    }

    /// `x`, `y`, width and height of `bounds`.
    fn corners(bounds: Bounds<Pixels>) -> [f32; 4] {
        [
            bounds.origin.x,
            bounds.origin.y,
            bounds.size.width,
            bounds.size.height,
        ]
        .map(f32::from)
    }

    /// The test platform's one screen, 1920 x 1080, by its id.
    fn screen(cx: &App) -> String {
        cx.primary_display().unwrap().uuid().unwrap().to_string()
    }

    #[gpui_kit::test]
    fn a_window_goes_back_where_it_was_on_its_screen(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let (bounds, display) = placed(&place(100., 50., 800., 600., Some(screen(cx))), cx);
            assert_eq!(corners(bounds.get_bounds()), [100., 50., 800., 600.]);
            assert!(display.is_some());
        });
    }

    #[gpui_kit::test]
    fn a_window_whose_screen_is_gone_keeps_its_size_centred(cx: &mut TestAppContext) {
        cx.update(|cx| {
            // Where the main screen would show it, as X11 and Wayland screens overlap.
            let gone = Some("8d8e1b44-0000-0000-0000-000000000000".to_owned());
            let (bounds, display) = placed(&place(100., 50., 1600., 900., gone), cx);
            assert!(matches!(bounds, WindowBounds::Windowed(_)));
            assert_eq!(corners(bounds.get_bounds()), [160., 90., 1600., 900.]);
            assert_eq!(display, None);
        });
    }

    #[gpui_kit::test]
    fn a_window_off_every_screen_keeps_its_size_centred(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let (bounds, _) = placed(&place(5000., 100., 800., 600., None), cx);
            assert_eq!(corners(bounds.get_bounds()), [560., 240., 800., 600.]);
        });
    }

    #[gpui_kit::test]
    fn a_maximized_window_whose_screen_is_gone_opens_maximized(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let gone = Some("8d8e1b44-0000-0000-0000-000000000000".to_owned());
            let maximized = Place {
                maximized: true,
                ..place(2400., 100., 1600., 900., gone)
            };
            assert!(matches!(
                placed(&maximized, cx).0,
                WindowBounds::Maximized(_)
            ));
        });
    }

    #[gpui_kit::test]
    fn a_window_bigger_than_the_main_screen_shrinks_to_fit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let gone = Some("8d8e1b44-0000-0000-0000-000000000000".to_owned());
            let (bounds, _) = placed(&place(0., 0., 2560., 1440., gone), cx);
            assert_eq!(corners(bounds.get_bounds()), [0., 0., 1920., 1080.]);
        });
    }
}
