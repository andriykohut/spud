//! Keys from the settings file. Every command in the palette has a name
//! there, and the keys a `[keys]` line gives it replace its default ones:
//! `rename = ["F2", "Ctrl+R"]`. Whenever those lines change, the keymap is
//! built again from the default keys, kept from start, with the file's keys
//! on top.

use std::rc::Rc;

use gpui_kit::{component::kbd::Kbd, *};
use spud_core::settings::CommandKeys;

use crate::{jobs, pane, settings::Store, settings_screen, theme, workspace};

/// Every command keys can be given to, by its name in the settings file.
/// The names stay as they are: people's files use them.
pub const COMMANDS: &[(&str, &dyn Action)] = &[
    ("open", &pane::Open),
    ("quick_preview", &workspace::QuickView),
    ("go_to_the_parent_folder", &pane::Parent),
    ("refresh", &pane::Refresh),
    ("sort_by_name", &pane::SortByName),
    ("sort_by_size", &pane::SortBySize),
    ("sort_by_modified", &pane::SortByModified),
    ("reverse_sort", &pane::ReverseSort),
    ("show_or_hide_hidden_files", &pane::ToggleHidden),
    ("bigger_text", &theme::BiggerText),
    ("smaller_text", &theme::SmallerText),
    ("default_text_size", &theme::DefaultTextSize),
    ("go_to_a_folder", &pane::GoToPath),
    ("copy_to_the_other_pane", &workspace::CopyTo),
    ("move_to_the_other_pane", &workspace::MoveTo),
    ("copy", &workspace::CopyFiles),
    ("cut", &workspace::CutFiles),
    ("paste", &workspace::PasteFiles),
    #[cfg(target_os = "macos")]
    ("move_copied_items_here", &workspace::MoveHere),
    ("copy_full_paths", &workspace::CopyPaths),
    ("rename", &pane::Rename),
    ("new_folder", &pane::NewFolder),
    ("delete", &pane::Delete),
    ("delete_permanently", &pane::DeletePermanently),
    ("undo", &workspace::Undo),
    ("mark_or_unmark", &pane::ToggleMark),
    ("mark_all", &pane::MarkAll),
    ("invert_marks", &pane::InvertMarks),
    ("clear_marks", &pane::ClearMarks),
    ("mark_and_move_up", &pane::MarkUp),
    ("mark_and_move_down", &pane::MarkDown),
    ("mark_to_the_top", &pane::MarkToStart),
    ("mark_to_the_bottom", &pane::MarkToEnd),
    ("switch_to_the_other_pane", &workspace::SwitchPane),
    ("show_jobs", &jobs::ToggleJobs),
    ("settings", &settings_screen::OpenSettings),
    ("open_the_settings_file", &settings_screen::OpenSettingsFile),
    ("command_palette", &workspace::OpenPalette),
    ("pause_or_resume_the_job", &jobs::PauseJob),
    ("cancel_or_dismiss_the_job", &jobs::CancelJob),
    ("overwrite", &jobs::Overwrite),
    ("overwrite_if_newer", &jobs::OverwriteOlder),
    ("keep_both", &jobs::KeepBoth),
    ("skip", &jobs::Skip),
    ("overwrite_all", &jobs::OverwriteAll),
    ("overwrite_all_if_newer", &jobs::OverwriteOlderAll),
    ("keep_both_for_all", &jobs::KeepBothAll),
    ("skip_all", &jobs::SkipAll),
    ("close_jobs", &jobs::CloseJobs),
];

/// Text fields, whose own keys stay theirs.
const TEXT_FIELD: &str = "Input";

/// The command named `name` in the settings file.
pub fn command(name: &str) -> Option<&'static dyn Action> {
    COMMANDS.iter().find(|(n, _)| *n == name).map(|&(_, a)| a)
}

/// The key that runs `action`, as the palette shows it; `None` without one.
pub fn shown(action: &dyn Action, cx: &App) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let binding = keymap.bindings_for_action(action).last()?;
    Some(Kbd::format(binding.keystrokes().first()?.as_keystroke()))
}

/// The default keys, and the file's keys the keymap was last built with.
struct Keys {
    defaults: Vec<KeyBinding>,
    applied: Option<Vec<CommandKeys>>,
}

impl Global for Keys {}

/// Keeps the keys bound so far as the defaults, then binds the settings
/// file's keys on top, now and whenever they change. Call once every
/// default key is bound.
pub fn follow(cx: &mut App) {
    let defaults = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(Keys {
        defaults,
        applied: None,
    });
    apply(cx);
    cx.observe_global::<Store>(apply).detach();
}

/// Builds the keymap again if the settings file's keys changed.
fn apply(cx: &mut App) {
    let wanted: Vec<CommandKeys> = Store::get(cx)
        .keys()
        .iter()
        .filter(|k| command(&k.command).is_some())
        .cloned()
        .collect();
    if cx.global::<Keys>().applied.as_ref() == Some(&wanted) {
        return;
    }
    let defaults = cx.global::<Keys>().defaults.clone();
    let text_field = Some(Rc::new(
        KeyBindingContextPredicate::parse(TEXT_FIELD).expect("a context"),
    ));
    let (mut own, mut guards) = (Vec::new(), Vec::new());
    for entry in &wanted {
        let Some(action) = command(&entry.command) else {
            continue;
        };
        let places = places(action, &defaults);
        // Bound last, the first key listed is the one the palette shows.
        for key in entry.keys.iter().rev() {
            for place in &places {
                if let Ok(binding) =
                    KeyBinding::load(key, action.boxed_clone(), place.clone(), false, None, cx)
                {
                    own.push(binding);
                }
            }
            // Bound for the list or the window, the key would also fire while typing,
            // unless the field binds it itself.
            let field_has_it = defaults.iter().any(|d| {
                same_keys(d, key, cx)
                    && d.predicate()
                        .is_some_and(|p| p.to_string().contains(TEXT_FIELD))
            });
            if !field_has_it
                && let Ok(guard) =
                    KeyBinding::load(key, Box::new(NoAction), text_field.clone(), false, None, cx)
            {
                guards.push(guard);
            }
        }
    }
    let kept: Vec<KeyBinding> = defaults
        .into_iter()
        .filter(|d| {
            let is_command = COMMANDS.iter().any(|(_, a)| a.partial_eq(d.action()));
            let given_keys = wanted
                .iter()
                .any(|e| command(&e.command).is_some_and(|a| a.partial_eq(d.action())));
            let taken = own
                .iter()
                .any(|o| same_strokes(o, d) && o.predicate() == d.predicate());
            !(given_keys || is_command && taken)
        })
        .collect();
    cx.clear_key_bindings();
    cx.bind_keys(kept);
    cx.bind_keys(own);
    cx.bind_keys(guards);
    cx.global_mut::<Keys>().applied = Some(wanted);
}

/// Where keys given to `action` work: where its default keys do, or for a
/// command without any, the file list, where all such commands are offered.
fn places(
    action: &dyn Action,
    defaults: &[KeyBinding],
) -> Vec<Option<Rc<KeyBindingContextPredicate>>> {
    let mut places = Vec::new();
    for binding in defaults.iter().filter(|d| action.partial_eq(d.action())) {
        let place = binding.predicate();
        if !places.contains(&place) {
            places.push(place);
        }
    }
    if places.is_empty() {
        places.push(Some(Rc::new(
            KeyBindingContextPredicate::parse(pane::LIST).expect("a context"),
        )));
    }
    places
}

/// Whether `a` and `b` are bound to the same keystrokes.
fn same_strokes(a: &KeyBinding, b: &KeyBinding) -> bool {
    let strokes = |binding: &KeyBinding| -> Vec<(Modifiers, String)> {
        binding
            .keystrokes()
            .iter()
            .map(|s| (s.as_keystroke().modifiers, s.as_keystroke().key.clone()))
            .collect()
    };
    strokes(a) == strokes(b)
}

/// Whether `binding` is one keystroke, `key` in GPUI's spelling.
fn same_keys(binding: &KeyBinding, key: &str, cx: &App) -> bool {
    match (
        binding.keystrokes(),
        Keystroke::parse_with_os(key, cx.platform_info().os),
    ) {
        ([stroke], Ok(key)) => {
            let stroke = stroke.as_keystroke();
            stroke.modifiers == key.modifiers && stroke.key == key.key
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette;
    use core::prelude::v1::test;

    #[test]
    fn every_palette_command_can_be_given_keys() {
        for (label, action) in palette::LIST.iter().chain(palette::JOBS) {
            assert!(
                COMMANDS.iter().any(|(_, a)| a.partial_eq(*action)),
                "{label} has no name in the settings file"
            );
        }
    }

    #[test]
    fn command_names_are_unique() {
        for (ix, (name, _)) in COMMANDS.iter().enumerate() {
            assert!(
                !COMMANDS[ix + 1..].iter().any(|(n, _)| n == name),
                "{name} twice"
            );
        }
    }
}
