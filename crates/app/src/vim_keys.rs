//! The vim set of keys: spud's commands on LazyVim's keys, for people whose
//! hands know Neovim. It is a second default keymap, chosen by the Keys
//! setting; the settings file's `[vim_keys]` table changes it as `[keys]`
//! changes the default one.

use std::rc::Rc;

use gpui_kit::*;

use crate::{
    keys,
    pane::{self, vim},
    settings_screen::ShowKeys,
    workspace,
};

/// The file list's keys, in GPUI's spelling, and the commands they run.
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
        (":", Box::new(workspace::OpenPalette)),
        ("?", Box::new(ShowKeys)),
    ]
}

/// The whole vim set: the default bindings it keeps, then its own. A default
/// binding goes where a vim binding has the same keys, or keys that start
/// with it, in a place both work: Space stops previewing once Space starts
/// the leader keys.
pub fn set(defaults: &[KeyBinding], cx: &App) -> Vec<KeyBinding> {
    let context = |name| {
        Some(Rc::new(
            KeyBindingContextPredicate::parse(name).expect("a context"),
        ))
    };
    let (list, field) = (context(pane::LIST), context(keys::TEXT_FIELD));
    let mut own = Vec::new();
    let mut guards = Vec::new();
    for (key, action) in file_list() {
        let Ok(binding) = KeyBinding::load(key, action, list.clone(), false, None, cx) else {
            continue;
        };
        // The rename field sits inside the file list, where `r` would rename
        // again instead of typing an r, unless the field keeps its keys.
        guards.extend(KeyBinding::load(
            key,
            Box::new(NoAction),
            field.clone(),
            false,
            None,
            cx,
        ));
        own.push(binding);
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
