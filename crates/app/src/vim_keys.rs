//! The vim set of keys: spud's commands on LazyVim's keys, for people whose
//! hands know Neovim. It is a second default keymap, chosen by the Keys
//! setting; the settings file's `[vim_keys]` table changes it as `[keys]`
//! changes the default one.

use std::{collections::BTreeSet, rc::Rc};

use gpui_kit::*;

use crate::{
    keys,
    pane::{self, vim},
    settings_screen::ShowKeys,
    workspace::{self, LeftPane, RightPane, SwitchPane},
};

/// The names the key popup gives the keys that start groups of longer keys,
/// in GPUI's spelling.
pub const GROUPS: &[(&str, &str)] = &[
    ("space f", "+find"),
    ("space s", "+search"),
    ("space tab", "+tabs"),
    ("space w", "+panes"),
    ("space q", "+quit"),
    ("g", "+go to"),
    ("s", "+sort"),
    ("ctrl-w", "+panes"),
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
        ("space tab tab", Box::new(pane::NewTab)),
        ("space tab d", Box::new(pane::CloseTab)),
        ("space tab f", Box::new(pane::GoToTab1)),
        ("space tab l", Box::new(pane::GoToLastTab)),
        ("space w w", Box::new(SwitchPane)),
        ("space w h", Box::new(LeftPane)),
        ("space w l", Box::new(RightPane)),
        ("space f f", Box::new(workspace::FindAFile)),
        ("space space", Box::new(workspace::FindAFile)),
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

/// The whole vim set: the default bindings it keeps, then its own. A default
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
            guards.extend(KeyBinding::load(
                &key,
                Box::new(NoAction),
                field.clone(),
                false,
                None,
                cx,
            ));
        }
        own.push(binding);
    }
    let everywhere = context(workspace::CONTEXT);
    for (key, action) in with_cancels(window()) {
        own.extend(KeyBinding::load(
            &key,
            action,
            everywhere.clone(),
            false,
            None,
            cx,
        ));
    }
    let find_line = context(vim::FIND_LINE);
    let line_keys: [(&str, Box<dyn Action>); 2] = [
        ("enter", Box::new(vim::ConfirmFind)),
        ("escape", Box::new(vim::CancelFind)),
    ];
    for (key, action) in line_keys {
        own.extend(KeyBinding::load(
            key,
            action,
            find_line.clone(),
            false,
            None,
            cx,
        ));
    }
    let mut set: Vec<KeyBinding> = defaults
        .iter()
        .filter(|d| !own.iter().any(|v| keys::overrides(v, d)))
        .cloned()
        .collect();
    set.extend(own);
    set.extend(guards);
    set
}
