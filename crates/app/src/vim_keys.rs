//! The vim set of keys: spud's commands on LazyVim's keys, for people whose
//! hands know Neovim. It is a second default keymap, chosen by the Keys
//! setting; the settings file's `[vim_keys]` table changes it as `[keys]`
//! changes the default one.

use std::{collections::BTreeSet, rc::Rc};

use gpui_kit::*;

use gpui_kit::base::actions::{SelectDown, SelectUp};
use gpui_kit::component::input::{MoveDown, MoveUp};

use crate::{
    jobs, keys,
    pane::{self, vim},
    settings_screen::{self, ShowKeys},
    viewer,
    workspace::{self, LeftPane, RightPane, SwitchPane},
};

/// The key context of GPUI Kit's command list, which the command palette,
/// the file finder and the bookmark, drive and font pickers are drawn with.
const PICKER: &str = "Command";

/// The messages naming, in the key popup, the keys that start groups of longer
/// keys, which are in GPUI's spelling.
pub const GROUPS: &[(&str, &str)] = &[
    ("space f", "keys-group-find"),
    ("space s", "keys-group-search"),
    ("space tab", "keys-group-tabs"),
    ("space w", "keys-group-panes"),
    ("space q", "keys-group-quit"),
    ("space z", "keys-group-archive"),
    ("g", "keys-group-go-to"),
    ("s", "keys-group-sort"),
    ("ctrl-w", "keys-group-panes"),
];

/// The file list's keys, in GPUI's spelling, and the commands they run.
/// Of a command's keys, the palette and the footer show the one listed last.
fn file_list() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("j", Box::new(vim::Down)),
        ("k", Box::new(vim::Up)),
        ("ctrl-d", Box::new(vim::HalfPageDown)),
        ("ctrl-u", Box::new(vim::HalfPageUp)),
        ("ctrl-f", Box::new(vim::PageDown)),
        ("ctrl-b", Box::new(vim::PageUp)),
        ("g g", Box::new(vim::First)),
        ("shift-g", Box::new(vim::Last)),
        ("h", Box::new(pane::Parent)),
        ("-", Box::new(pane::Parent)),
        ("tab", Box::new(pane::ToggleMark)),
        ("shift-tab", Box::new(vim::ToggleMarkUp)),
        ("shift-v", Box::new(vim::Visual)),
        ("v", Box::new(vim::Visual)),
        ("ctrl-o", Box::new(pane::GoBack)),
        ("ctrl-i", Box::new(pane::GoForward)),
        ("a", Box::new(pane::NewFolder)),
        ("d", Box::new(pane::Delete)),
        ("shift-d", Box::new(pane::DeletePermanently)),
        ("r", Box::new(pane::Rename)),
        ("c", Box::new(workspace::CopyTo)),
        ("m", Box::new(workspace::MoveTo)),
        ("space z x", Box::new(workspace::Extract)),
        ("space z h", Box::new(pane::ExtractHere)),
        ("space z p", Box::new(workspace::Pack)),
        ("y", Box::new(workspace::CopyFiles)),
        ("x", Box::new(workspace::CutFiles)),
        ("p", Box::new(workspace::PasteFiles)),
        ("shift-y", Box::new(workspace::CopyPaths)),
        ("u", Box::new(workspace::Undo)),
        ("shift-r", Box::new(pane::Refresh)),
        ("shift-p", Box::new(workspace::QuickView)),
        ("o", Box::new(pane::Open)),
        ("l", Box::new(pane::Open)),
        ("t", Box::new(pane::OpenInNewTab)),
        ("shift-h", Box::new(pane::ToggleHidden)),
        ("s n", Box::new(pane::SortByName)),
        ("s s", Box::new(pane::SortBySize)),
        ("s m", Box::new(pane::SortByModified)),
        ("s r", Box::new(pane::ReverseSort)),
        ("escape", Box::new(vim::Escape)),
        ("/", Box::new(vim::Find)),
        ("n", Box::new(vim::NextMatch)),
        ("shift-n", Box::new(vim::PreviousMatch)),
        ("space tab ]", Box::new(pane::NextTab)),
        ("g t", Box::new(pane::NextTab)),
        ("space tab [", Box::new(pane::PreviousTab)),
        ("g shift-t", Box::new(pane::PreviousTab)),
        ("space tab <", Box::new(pane::MoveTabLeft)),
        ("space tab >", Box::new(pane::MoveTabRight)),
        ("space tab tab", Box::new(pane::NewTab)),
        ("space tab d", Box::new(pane::CloseTab)),
        ("space tab f", Box::new(pane::GoToTab1)),
        ("space tab l", Box::new(pane::GoToLastTab)),
        ("space w w", Box::new(SwitchPane)),
        ("space w h", Box::new(LeftPane)),
        ("space w l", Box::new(RightPane)),
        ("space f f", Box::new(workspace::FindAFile)),
        ("space space", Box::new(workspace::FindAFile)),
        ("space s g", Box::new(workspace::SearchInsideFiles)),
        ("space /", Box::new(workspace::SearchInsideFiles)),
        ("g l", Box::new(pane::GoToPath)),
        ("space f d", Box::new(workspace::GoToADrive)),
        ("g d", Box::new(workspace::GoToADrive)),
        ("space s m", Box::new(workspace::GoToABookmark)),
        ("'", Box::new(workspace::GoToABookmark)),
        ("space m", Box::new(pane::BookmarkThisFolder)),
        ("space q q", Box::new(workspace::Quit)),
        ("space s shift-c", Box::new(workspace::OpenPalette)),
        (":", Box::new(workspace::OpenPalette)),
        ("space s k", Box::new(ShowKeys)),
        ("?", Box::new(ShowKeys)),
    ]
}

/// The window's keys, which work wherever the keys are: picking a pane.
fn window() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("ctrl-w ctrl-w", Box::new(SwitchPane)),
        ("ctrl-w w", Box::new(SwitchPane)),
        ("ctrl-w ctrl-h", Box::new(LeftPane)),
        ("ctrl-w h", Box::new(LeftPane)),
        ("ctrl-h", Box::new(LeftPane)),
        ("ctrl-w ctrl-l", Box::new(RightPane)),
        ("ctrl-w l", Box::new(RightPane)),
        ("ctrl-l", Box::new(RightPane)),
    ]
}

/// The `/` line's keys.
fn find_line() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("enter", Box::new(vim::ConfirmFind)),
        ("escape", Box::new(vim::CancelFind)),
    ]
}

/// The quick preview's keys; Esc, Space and Tab keep their default ones.
fn preview() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("j", Box::new(viewer::LineDown)),
        ("k", Box::new(viewer::LineUp)),
        ("ctrl-d", Box::new(viewer::HalfPageDown)),
        ("ctrl-u", Box::new(viewer::HalfPageUp)),
        ("ctrl-f", Box::new(viewer::PageDown)),
        ("ctrl-b", Box::new(viewer::PageUp)),
        ("g g", Box::new(viewer::Top)),
        ("shift-g", Box::new(viewer::Bottom)),
        ("h", Box::new(viewer::PreviousItem)),
        ("l", Box::new(viewer::NextItem)),
        ("shift-p", Box::new(viewer::CloseViewer)),
        ("q", Box::new(viewer::CloseViewer)),
    ]
}

/// The jobs drawer's keys. Keep both moves from `k`, which moves up here,
/// to `b`; Shift+K goes with it.
fn jobs_drawer() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("j", Box::new(jobs::NextJob)),
        ("k", Box::new(jobs::PreviousJob)),
        ("d", Box::new(jobs::CancelJob)),
        ("q", Box::new(jobs::CloseJobs)),
        ("b", Box::new(jobs::KeepBoth)),
        ("shift-b", Box::new(jobs::KeepBothAll)),
        ("shift-k", Box::new(NoAction)),
    ]
}

/// The pickers' keys, as LazyVim's pickers have them.
fn picker() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("ctrl-j", Box::new(SelectDown)),
        ("ctrl-n", Box::new(SelectDown)),
        ("ctrl-k", Box::new(SelectUp)),
        ("ctrl-p", Box::new(SelectUp)),
    ]
}

/// The path bar's keys for its suggestions, which take the field's own Up
/// and Down.
fn path_bar() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("ctrl-j", Box::new(MoveDown)),
        ("ctrl-n", Box::new(MoveDown)),
        ("ctrl-k", Box::new(MoveUp)),
        ("ctrl-p", Box::new(MoveUp)),
    ]
}

/// The settings list's keys.
fn settings_list() -> Vec<(&'static str, Box<dyn Action>)> {
    vec![
        ("j", Box::new(settings_screen::Down)),
        ("k", Box::new(settings_screen::Up)),
        ("h", Box::new(settings_screen::StepBack)),
        ("l", Box::new(settings_screen::StepForward)),
        ("g g", Box::new(settings_screen::FirstSetting)),
        ("shift-g", Box::new(settings_screen::LastSetting)),
        ("/", Box::new(settings_screen::BackToSearch)),
        ("q", Box::new(settings_screen::LeaveSettings)),
    ]
}

/// `keys` with, for each key that starts a longer one there, that key
/// then Esc, which drops what was typed towards a command.
fn with_cancels(keys: Vec<(&'static str, Box<dyn Action>)>) -> Vec<(String, Box<dyn Action>)> {
    let mut starts = BTreeSet::new();
    for (key, _) in &keys {
        let strokes: Vec<&str> = key.split_whitespace().collect();
        for end in 1..strokes.len() {
            starts.insert(strokes[..end].join(" "));
        }
    }
    let cancels = starts.into_iter().map(|start| {
        let cancel: Box<dyn Action> = Box::new(vim::CancelKeys);
        (format!("{start} escape"), cancel)
    });
    keys.into_iter()
        .map(|(key, action)| (key.to_owned(), action))
        .chain(cancels)
        .collect()
}

/// The whole vim set: the default bindings it keeps, then its own, after the
/// text-field guards that must rank below the defaults. A default
/// binding goes where a vim binding has the same keys, or keys that start
/// with it, in a place both work: Space stops previewing once Space starts
/// the leader keys.
pub fn set(defaults: &[KeyBinding], cx: &App) -> Vec<KeyBinding> {
    let context = |name: &str| {
        Some(Rc::new(
            KeyBindingContextPredicate::parse(name).expect("a context"),
        ))
    };
    let list = context(pane::LIST);
    let field = context(&format!("{} > {}", pane::LIST, keys::TEXT_FIELD));
    let mut own = Vec::new();
    let mut guards = Vec::new();
    for (key, action) in with_cancels(file_list()) {
        let Ok(binding) = KeyBinding::load(&key, action, list.clone(), false, None, cx) else {
            continue;
        };
        // The rename field sits inside the file list, where `r` would rename
        // again instead of typing an r, unless the field keeps its keys. Only
        // fields in the list get the guard: it would outrank other fields' own
        // keys, such as the path bar's Tab. A key the name field binds itself
        // never reaches the list from there, and its guard would outrank that
        // too: Esc cancels the rename.
        let field_binds = defaults.iter().any(|d| {
            keys::same_strokes(d, &binding)
                && d.predicate().is_some_and(|p| p.to_string() == pane::FIELD)
        });
        if !field_binds {
            guards.extend(keys::load_guard(&key, field.clone(), cx));
        }
        own.push(binding);
    }
    let everywhere = context(workspace::CONTEXT);
    let any_field = context(keys::TEXT_FIELD);
    let mut before_defaults = Vec::new();
    for (key, action) in with_cancels(window()) {
        let Ok(binding) = KeyBinding::load(&key, action, everywhere.clone(), false, None, cx)
        else {
            continue;
        };
        // From a field the pane keys would leave it open with a pane typed
        // into. A key the field binds itself, such as Ctrl+H (find and replace)
        // on Windows and Linux, gets its guard before the defaults: the field's
        // binding outranks it at the same depth and keeps the key, while a
        // field that can't search passes it on and the guard stops it there.
        let field_binds = defaults.iter().any(|d| {
            keys::same_strokes(d, &binding)
                && d.predicate()
                    .is_some_and(|p| p.to_string() == keys::TEXT_FIELD)
        });
        let cancels = binding.action().as_any().is::<vim::CancelKeys>();
        if !cancels {
            let guard = keys::load_guard(&key, any_field.clone(), cx);
            if field_binds {
                before_defaults.extend(guard);
            } else {
                guards.extend(guard);
            }
        }
        own.push(binding);
    }
    // The other places with keys of their own, each in its context; a text
    // field's own keys are bound at its depth so these outrank them.
    let input = keys::TEXT_FIELD;
    let places = [
        (vim::FIND_LINE.to_owned(), find_line()),
        (viewer::CONTEXT.to_owned(), preview()),
        (format!("{} > {input}", viewer::CONTEXT), preview()),
        (jobs::CONTEXT.to_owned(), jobs_drawer()),
        (PICKER.to_owned(), picker()),
        (format!("{PICKER} > {input}"), picker()),
        (
            format!("{} > {} > {input}", pane::PATH_BAR, pane::FIELD),
            path_bar(),
        ),
        (settings_screen::LIST.to_owned(), settings_list()),
    ];
    for (place, keys) in places {
        let place = context(&place);
        for (key, action) in with_cancels(keys) {
            own.extend(KeyBinding::load(
                &key,
                action,
                place.clone(),
                false,
                None,
                cx,
            ));
        }
    }
    let mut set = before_defaults;
    set.extend(
        defaults
            .iter()
            .filter(|d| !own.iter().any(|v| keys::overrides(v, d)))
            .cloned(),
    );
    set.extend(own);
    set.extend(guards);
    set
}
