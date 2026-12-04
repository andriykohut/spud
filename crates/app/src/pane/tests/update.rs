//! The update check, as someone running spud meets it: the notice in the
//! footer, hiding it, the setting and the palette command.

use super::*;
use crate::update::{CheckForUpdates, EVERY, Latest, Source, running};
use spud_core::settings::{CHECK_UPDATES, REOPEN, Value};
use spud_core::update::Version;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// A stand-in for GitHub that answers what it's told and counts the requests.
struct Github {
    answer: Arc<Mutex<Result<Latest, String>>>,
    asked: Arc<AtomicUsize>,
}

impl Github {
    /// Installs itself as where spud asks, by itself too, answering that
    /// `version` is the latest. Call it before the window opens.
    fn install(cx: &mut TestAppContext, version: Version) -> Github {
        let github = Github {
            answer: Arc::new(Mutex::new(Ok(release(version)))),
            asked: Arc::default(),
        };
        let (answer, asked) = (github.answer.clone(), github.asked.clone());
        cx.update(|cx| {
            cx.set_global(Source {
                fetch: Arc::new(move || {
                    asked.fetch_add(1, Ordering::SeqCst);
                    answer.lock().unwrap().clone()
                }),
                automatic: true,
            })
        });
        github
    }

    fn answer(&self, version: Version) {
        *self.answer.lock().unwrap() = Ok(release(version));
    }

    fn fail(&self, reason: &str) {
        *self.answer.lock().unwrap() = Err(reason.into());
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

fn release(version: Version) -> Latest {
    Latest {
        version,
        url: url(version).into(),
    }
}

/// The running version with its minor part raised by `by`.
fn newer(by: u64) -> Version {
    let running = running();
    Version {
        minor: running.minor + by,
        patch: 0,
        ..running
    }
}

fn url(version: Version) -> String {
    format!("https://github.com/andriykohut/spud/releases/tag/v{version}")
}

/// Lets `time` pass, and whatever it set off run.
fn let_pass(ui: &mut Ui, time: Duration) {
    ui.cx.executor().advance_clock(time);
    ui.wait();
}

/// A workspace on two fresh sample folders that remembers to `state.toml`,
/// started as if it had hidden `hidden_update` before.
fn remembering<'a>(cx: &'a mut TestAppContext, name: &str, hidden_update: Option<&str>) -> Ui<'a> {
    let dir = sample_dir(name);
    let other = sample_dir(&format!("{name}-other"));
    let start = Start {
        panes: [one(tab_state(&dir)), one(tab_state(&other))],
        focused: 0,
        window: None,
        hidden_update: hidden_update.map(str::to_owned),
    };
    Ui::open_started(cx, dir, other, start, true, "")
}

/// What spud wrote to `state.toml`.
fn saved_state(ui: &Ui) -> State {
    State::read(&fs::read_to_string(ui.config.join("state.toml")).unwrap()).unwrap()
}

#[gpui_kit::test]
fn a_hidden_update_survives_a_save(cx: &mut TestAppContext) {
    let mut ui = remembering(cx, "update-survives", Some("0.3.0"));

    ui.press("down");
    assert!(ui.close_window());

    assert_eq!(saved_state(&ui).hidden_update.as_deref(), Some("0.3.0"));
}

#[gpui_kit::test]
fn a_newer_release_shows_in_the_footer(cx: &mut TestAppContext) {
    Github::install(cx, newer(1));
    let mut ui = Ui::open(cx, "update-shows");

    assert_eq!(
        ui.label_of("update-notice"),
        format!("spud {} is out, open the release page", newer(1))
    );
}

#[gpui_kit::test]
fn the_running_version_shows_nothing(cx: &mut TestAppContext) {
    Github::install(cx, running());
    let mut ui = Ui::open(cx, "update-running");

    assert!(!ui.shows("update-notice"));
}

#[gpui_kit::test]
fn clicking_the_notice_opens_the_release_page(cx: &mut TestAppContext) {
    Github::install(cx, newer(1));
    let mut ui = Ui::open(cx, "update-click");

    let notice = ui.bounds_of("update-notice").unwrap();
    ui.click_at(notice.center());

    assert_eq!(ui.cx.opened_url(), Some(url(newer(1))));
}

#[gpui_kit::test]
fn the_cross_hides_the_notice_and_remembers_the_version(cx: &mut TestAppContext) {
    Github::install(cx, newer(1));
    let mut ui = remembering(cx, "update-hide", None);

    let cross = ui.bounds_of("update-hide").unwrap();
    ui.click_at(cross.center());

    assert!(!ui.shows("update-notice"));
    assert!(ui.close_window());
    assert_eq!(saved_state(&ui).hidden_update, Some(newer(1).to_string()));
}

#[gpui_kit::test]
fn a_hidden_version_stays_hidden_after_a_restart(cx: &mut TestAppContext) {
    Github::install(cx, newer(1));
    let mut ui = remembering(cx, "update-stays-hidden", Some(&newer(1).to_string()));

    assert!(!ui.shows("update-notice"));
}

#[gpui_kit::test]
fn a_hidden_version_stays_hidden_without_reopening(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "update-hidden-no-reopen");
    ui.edit_settings("[general]\nreopen = false\n");
    assert!(ui.until(|ui| ui.cx.read(|cx| !Store::get(cx).switch(&REOPEN))));
    let state = ui.config.join("state.toml");
    fs::write(&state, "focused = 1\nhidden_update = \"0.3.0\"\n").unwrap();
    let dir = ui.dir.clone();

    let start = ui
        .cx
        .read(|cx| crate::settings::start(&[], &dir, Some(&state), cx));

    assert_eq!(start.hidden_update.as_deref(), Some("0.3.0"));
    assert_eq!(start.focused, 0, "no panes remembered");
}

#[gpui_kit::test]
fn a_release_newer_than_the_hidden_one_shows(cx: &mut TestAppContext) {
    Github::install(cx, newer(2));
    let mut ui = remembering(cx, "update-newer-than-hidden", Some(&newer(1).to_string()));

    assert!(
        ui.label_of("update-notice")
            .starts_with(&format!("spud {} is out", newer(2)))
    );
}

#[gpui_kit::test]
fn spud_asks_again_a_day_later(cx: &mut TestAppContext) {
    let github = Github::install(cx, running());
    let mut ui = Ui::open(cx, "update-daily");
    github.answer(newer(1));

    let_pass(&mut ui, EVERY - Duration::from_secs(1));
    assert_eq!(github.asked(), 1);
    assert!(!ui.shows("update-notice"));

    let_pass(&mut ui, Duration::from_secs(1));
    assert_eq!(github.asked(), 2);
    assert!(ui.shows("update-notice"));
}

#[gpui_kit::test]
fn a_failed_check_keeps_the_notice(cx: &mut TestAppContext) {
    let github = Github::install(cx, newer(1));
    let mut ui = Ui::open(cx, "update-failed");
    github.fail("couldn't reach GitHub");

    let_pass(&mut ui, EVERY);

    assert_eq!(github.asked(), 2);
    assert!(ui.shows("update-notice"));
}

#[gpui_kit::test]
fn the_notice_follows_the_vim_mode_word(cx: &mut TestAppContext) {
    Github::install(cx, newer(1));
    let mut ui = Ui::open_in_set(cx, sample_dir("update-vim"), "[general]\nkeys = \"vim\"\n");

    ui.press("v");

    let mode = ui.bounds_of("mode-word").unwrap();
    assert!(mode.right() <= ui.bounds_of("update-notice").unwrap().left());
}

#[gpui_kit::test]
fn the_key_hints_make_room_for_the_notice(cx: &mut TestAppContext) {
    Github::install(cx, newer(1));
    let mut ui = Ui::open(cx, "update-room");

    for width in (300..=1000).rev().step_by(20) {
        let shown = ui.resize(width as f32).hints();
        let Some(cross) = ui.bounds_of("update-hide") else {
            continue;
        };
        for hint in shown {
            let left = ui.bounds_of(("hint", hint)).unwrap().left();
            assert!(
                left >= cross.right(),
                "window {width}: hint {hint} starts at {left:?}, the notice ends at {:?}",
                cross.right()
            );
        }
    }
}

/// Settings with the automatic check off.
const OFF: &str = "[general]\ncheck_updates = false\n";

/// Turns the automatic check on or off, as the settings screen does.
fn check_updates(ui: &mut Ui, on: bool) {
    ui.cx
        .update(|cx| Store::set(&CHECK_UPDATES, Value::Switch(on), cx));
    ui.wait();
}

#[gpui_kit::test]
fn with_the_check_off_spud_doesnt_ask(cx: &mut TestAppContext) {
    let github = Github::install(cx, newer(1));
    let mut ui = Ui::open_in_set(cx, sample_dir("update-off"), OFF);

    let_pass(&mut ui, EVERY);

    assert_eq!(github.asked(), 0);
    assert!(!ui.shows("update-notice"));
}

#[gpui_kit::test]
fn turning_the_check_on_asks_at_once(cx: &mut TestAppContext) {
    let github = Github::install(cx, newer(1));
    let mut ui = Ui::open_in_set(cx, sample_dir("update-on"), OFF);

    check_updates(&mut ui, true);

    assert_eq!(github.asked(), 1);
    assert!(ui.shows("update-notice"));
}

#[gpui_kit::test]
fn turning_the_check_off_keeps_the_notice_and_stops_asking(cx: &mut TestAppContext) {
    let github = Github::install(cx, newer(1));
    let mut ui = Ui::open(cx, "update-turned-off");

    check_updates(&mut ui, false);
    let_pass(&mut ui, EVERY);

    assert_eq!(github.asked(), 1);
    assert!(ui.shows("update-notice"));
}

/// Runs Check for updates from the command palette.
fn check_from_the_palette(ui: &mut Ui) {
    ui.press("secondary-shift-p")
        .type_text("check for upd")
        .press("enter");
}

/// Sends Check for updates without letting the request run.
fn check_now(ui: &mut Ui) {
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.dispatch_action(Box::new(CheckForUpdates), cx)
        })
        .unwrap();
}

#[gpui_kit::test]
fn check_for_updates_opens_a_newer_release(cx: &mut TestAppContext) {
    Github::install(cx, newer(1));
    let mut ui = Ui::open_in_set(cx, sample_dir("update-palette-newer"), OFF);

    check_from_the_palette(&mut ui);

    assert_eq!(ui.note(), format!("spud {} is out", newer(1)));
    assert_eq!(ui.cx.opened_url(), Some(url(newer(1))));
}

#[gpui_kit::test]
fn check_for_updates_says_when_spud_is_the_latest(cx: &mut TestAppContext) {
    Github::install(cx, running());
    let mut ui = Ui::open_in_set(cx, sample_dir("update-palette-latest"), OFF);

    check_from_the_palette(&mut ui);

    assert_eq!(ui.note(), format!("spud {} is the latest", running()));
    assert_eq!(ui.cx.opened_url(), None);
}

#[gpui_kit::test]
fn check_for_updates_says_why_it_failed(cx: &mut TestAppContext) {
    let github = Github::install(cx, newer(1));
    github.fail("couldn't reach GitHub");
    let mut ui = Ui::open_in_set(cx, sample_dir("update-palette-failed"), OFF);

    check_from_the_palette(&mut ui);

    assert_eq!(
        ui.note(),
        "Couldn't check for updates: couldn't reach GitHub"
    );
}

#[gpui_kit::test]
fn check_for_updates_opens_a_hidden_version_too(cx: &mut TestAppContext) {
    Github::install(cx, newer(1));
    let dir = sample_dir("update-palette-hidden");
    let other = sample_dir("update-palette-hidden-other");
    let start = Start {
        panes: [one(tab_state(&dir)), one(tab_state(&other))],
        focused: 0,
        window: None,
        hidden_update: Some(newer(1).to_string()),
    };
    let mut ui = Ui::open_started(cx, dir, other, start, false, OFF);

    check_from_the_palette(&mut ui);

    assert_eq!(ui.cx.opened_url(), Some(url(newer(1))));
    assert!(!ui.shows("update-notice"));
}

#[gpui_kit::test]
fn check_for_updates_says_it_is_checking_and_asks_once(cx: &mut TestAppContext) {
    let github = Github::install(cx, running());
    let mut ui = Ui::open_in_set(cx, sample_dir("update-palette-twice"), OFF);

    check_now(&mut ui);
    check_now(&mut ui);
    assert_eq!(ui.note(), "Checking for updates...");

    ui.wait();
    assert_eq!(github.asked(), 1);
}
