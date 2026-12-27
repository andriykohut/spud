//! Keys from the settings file. Every command in the palette has a name
//! there, and the keys a `[keys]` line gives it replace its default ones:
//! `rename = ["F2", "Ctrl+R"]`. Whenever those lines change, the keymap is
//! built again from the default keys, kept from start, with the file's keys
//! on top.

use std::rc::Rc;

use gpui_kit::{component::kbd::Kbd, *};
use spud_core::{
    i18n::{self, Language},
    settings::{CommandKeys, KeySet},
    t,
};

use crate::{
    compare, jobs, palette, pane, settings::Store, settings_screen, theme, update, viewer,
    vim_keys, workspace,
};

/// Every command keys can be given to, by its name in the settings file.
/// The names stay as they are: people's files use them.
pub const COMMANDS: &[(&str, &dyn Action)] = &[
    ("open", &pane::Open),
    ("open_with", &workspace::OpenWith),
    ("quick_preview", &workspace::QuickView),
    ("compare_files", &workspace::CompareFiles),
    ("go_to_the_parent_folder", &pane::Parent),
    ("go_back", &pane::GoBack),
    ("go_forward", &pane::GoForward),
    ("bookmark_this_folder", &pane::BookmarkThisFolder),
    ("go_to_a_bookmark", &workspace::GoToABookmark),
    ("go_to_a_drive", &workspace::GoToADrive),
    ("find_a_file", &workspace::FindAFile),
    ("search_inside_files", &workspace::SearchInsideFiles),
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
    ("extract", &workspace::Extract),
    ("extract_here", &pane::ExtractHere),
    ("pack", &workspace::Pack),
    ("copy", &workspace::CopyFiles),
    ("cut", &workspace::CutFiles),
    ("paste", &workspace::PasteFiles),
    #[cfg(target_os = "macos")]
    ("move_copied_items_here", &workspace::MoveHere),
    ("copy_full_paths", &workspace::CopyPaths),
    ("reveal_in_file_manager", &pane::RevealInFileManager),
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
    ("show_keys", &settings_screen::ShowKeys),
    ("open_the_settings_file", &settings_screen::OpenSettingsFile),
    ("check_for_updates", &update::CheckForUpdates),
    ("quit", &workspace::Quit),
    ("new_tab", &pane::NewTab),
    ("open_in_a_new_tab", &pane::OpenInNewTab),
    ("close_tab", &pane::CloseTab),
    ("next_tab", &pane::NextTab),
    ("previous_tab", &pane::PreviousTab),
    ("move_tab_left", &pane::MoveTabLeft),
    ("move_tab_right", &pane::MoveTabRight),
    ("go_to_tab_1", &pane::GoToTab1),
    ("go_to_tab_2", &pane::GoToTab2),
    ("go_to_tab_3", &pane::GoToTab3),
    ("go_to_tab_4", &pane::GoToTab4),
    ("go_to_tab_5", &pane::GoToTab5),
    ("go_to_tab_6", &pane::GoToTab6),
    ("go_to_tab_7", &pane::GoToTab7),
    ("go_to_tab_8", &pane::GoToTab8),
    ("go_to_the_last_tab", &pane::GoToLastTab),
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

/// The commands only the vim set has, by their names in `[vim_keys]`.
pub const VIM_COMMANDS: &[(&str, &dyn Action)] = &[
    ("down", &pane::vim::Down),
    ("up", &pane::vim::Up),
    ("half_page_down", &pane::vim::HalfPageDown),
    ("half_page_up", &pane::vim::HalfPageUp),
    ("page_down", &pane::vim::PageDown),
    ("page_up", &pane::vim::PageUp),
    ("first_item", &pane::vim::First),
    ("last_item", &pane::vim::Last),
    ("visual_mode", &pane::vim::Visual),
    ("mark_or_unmark_and_move_up", &pane::vim::ToggleMarkUp),
    ("left_pane", &workspace::LeftPane),
    ("right_pane", &workspace::RightPane),
    ("find_in_this_folder", &pane::vim::Find),
    ("next_match", &pane::vim::NextMatch),
    ("previous_match", &pane::vim::PreviousMatch),
];

/// The commands `set`'s table of the settings file can name.
fn commands(set: KeySet) -> impl Iterator<Item = &'static (&'static str, &'static dyn Action)> {
    let vim = match set {
        KeySet::Default => &[],
        KeySet::Vim => VIM_COMMANDS,
    };
    COMMANDS.iter().chain(vim)
}

/// A command as the Keys page lists it.
#[derive(Clone, Copy)]
pub struct Listed {
    /// The message naming it.
    pub label: &'static str,
    pub action: &'static dyn Action,
    /// The message naming where it's offered, as the page's heading says.
    pub place: &'static str,
    /// Whether only the vim set has it, so it's listed only while that's on.
    pub vim_only: bool,
}

/// The keys that go to a tab by its number, which the Keys page lists but
/// the palette leaves out to stay short.
const TAB_JUMPS: &[(&str, &dyn Action)] = &[
    ("cmd-go-to-tab-1", &pane::GoToTab1),
    ("cmd-go-to-tab-2", &pane::GoToTab2),
    ("cmd-go-to-tab-3", &pane::GoToTab3),
    ("cmd-go-to-tab-4", &pane::GoToTab4),
    ("cmd-go-to-tab-5", &pane::GoToTab5),
    ("cmd-go-to-tab-6", &pane::GoToTab6),
    ("cmd-go-to-tab-7", &pane::GoToTab7),
    ("cmd-go-to-tab-8", &pane::GoToTab8),
    ("cmd-go-to-the-last-tab", &pane::GoToLastTab),
];

/// Every command, as the Keys page lists them: the palette's file list
/// commands with the tab commands and the vim set's own, then the jobs
/// drawer's.
pub fn listed() -> Vec<Listed> {
    let in_list = |vim_only| {
        move |&(label, action): &(&'static str, &'static dyn Action)| Listed {
            label,
            action,
            place: "keys-place-file-list",
            vim_only,
        }
    };
    let mut listed: Vec<Listed> = palette::LIST
        .iter()
        .chain(palette::TABS)
        .chain(TAB_JUMPS)
        .map(in_list(false))
        .collect();
    listed.push(Listed {
        label: "cmd-command-palette",
        action: &workspace::OpenPalette,
        place: "keys-place-file-list",
        vim_only: false,
    });
    listed.extend(palette::VIM.iter().map(in_list(true)));
    for &(label, action) in palette::JOBS {
        if !listed.iter().any(|l| l.action.partial_eq(action)) {
            listed.push(Listed {
                label,
                action,
                place: "keys-place-jobs-drawer",
                vim_only: false,
            });
        }
    }
    listed
}

/// The keys that run `action`, as spud shows them: for a command the
/// settings file gives keys, in the file's order.
pub fn keys_of(action: &dyn Action, cx: &App) -> Vec<String> {
    keys_shown(action, cx)
        .into_iter()
        .map(|k| k.shown)
        .collect()
}

/// A key as the Keys page shows it.
pub struct Key {
    pub shown: String,
    /// The name of the command that gets the key instead, wherever this
    /// one's keys work: two commands given one key in the settings file.
    pub lost_to: Option<String>,
}

/// The keys that run `action`, as [`keys_of`] gives them, each with the
/// command it's lost to, if any.
pub fn keys_shown(action: &dyn Action, cx: &App) -> Vec<Key> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let stacks = stacks();
    let mut keys: Vec<Key> = Vec::new();
    for binding in keymap
        .bindings_for_action(action)
        .filter(|b| !is_for_menu(b))
    {
        let shown = show_binding(binding);
        let lost_to = lost_to(binding, &keymap, &stacks);
        match keys.iter_mut().find(|k| k.shown == shown) {
            // Bound in two places, a key is lost only if it's lost in both.
            Some(key) if lost_to.is_none() => key.lost_to = None,
            Some(_) => {}
            None => keys.push(Key { shown, lost_to }),
        }
    }
    // The file's keys are bound last first, so the palette shows the first one.
    if given_keys(action, cx).is_some() {
        keys.reverse();
    }
    keys
}

/// The name of the command `binding`'s keystrokes run instead of its own
/// action, in every place where commands are used that `binding` works.
fn lost_to(binding: &KeyBinding, keymap: &Keymap, stacks: &[Vec<KeyContext>]) -> Option<String> {
    let mut lost_to = None;
    for stack in stacks
        .iter()
        .filter(|s| works_in(binding.predicate().as_deref(), s))
    {
        let (won, _) = keymap.bindings_for_input(binding.keystrokes(), stack);
        let won = won.first()?.action();
        if won.partial_eq(binding.action()) {
            return None;
        }
        lost_to = Some(label_of(won)?);
    }
    lost_to
}

/// Who has a key where a command's keys work.
pub enum Holder {
    /// No one: the key is free there.
    Free,
    /// The command itself.
    Itself,
    /// Another command, which loses it if the key is taken.
    Command(&'static dyn Action),
    /// Something that can't be changed, such as moving the cursor.
    Fixed,
}

/// Who has `key`, in GPUI's spelling and maybe several keys such as
/// `g t`, where `action`'s keys work. Where more than one has it, a key
/// that can't be changed comes first, then another command.
pub fn holder(action: &dyn Action, key: &str, cx: &App) -> Holder {
    let rank = |h: &Holder| match h {
        Holder::Free => 0,
        Holder::Itself => 1,
        Holder::Command(_) => 2,
        Holder::Fixed => 3,
    };
    let mut holder = Holder::Free;
    for here in holders(action, key, cx) {
        if rank(&here) > rank(&holder) {
            holder = here;
        }
    }
    holder
}

/// Everyone with `key`, as [`holder`] reads it, where `action`'s keys work,
/// each once: whoever has the same keys there, keys that `key` starts or
/// keys that start `key`, since GPUI can run only one of two such. Empty
/// when the key is free.
pub fn holders(action: &dyn Action, key: &str, cx: &App) -> Vec<Holder> {
    let os = cx.platform_info().os;
    let Ok(strokes) = (key.split(' '))
        .map(|k| Keystroke::parse_with_os(k, os))
        .collect::<Result<Vec<_>, _>>()
    else {
        return vec![Holder::Fixed];
    };
    let places = places(action, cx.global::<Keys>().base(cx));
    let set = Store::get(cx).key_set();
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let mut holders: Vec<Holder> = Vec::new();
    let mut found = |won: &dyn Action| {
        let here = match commands(set).find(|(_, a)| a.partial_eq(won)) {
            _ if won.partial_eq(action) => Holder::Itself,
            Some(&(_, command)) => Holder::Command(command),
            None => Holder::Fixed,
        };
        let seen = holders.iter().any(|h| match (h, &here) {
            (Holder::Command(a), Holder::Command(b)) => a.partial_eq(*b),
            (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
        });
        if !seen {
            holders.push(here);
        }
    };
    for stack in stacks()
        .iter()
        .filter(|s| places.iter().any(|p| works_in(p.as_deref(), s)))
    {
        for len in 1..=strokes.len() {
            let (won, _) = keymap.bindings_for_input(&strokes[..len], stack);
            if let Some(won) = won.first() {
                found(won.action());
            }
        }
        for binding in keymap.bindings() {
            let longer = binding.keystrokes().len() > strokes.len()
                && (binding.keystrokes().iter().zip(&strokes)).all(|(b, s)| {
                    let b = b.as_keystroke();
                    b.modifiers == s.modifiers && b.key == s.key
                });
            // Esc after the first keys only drops them.
            let action = binding.action().as_any();
            if longer
                && works_in(binding.predicate().as_deref(), stack)
                && !action.is::<NoAction>()
                && !action.is::<Swallow>()
                && !action.is::<pane::vim::CancelKeys>()
            {
                found(binding.action());
            }
        }
    }
    holders
}

/// Whether `a` and `b`, keys in GPUI's spelling, can't both work in one
/// place: they're the same, or one starts the other.
pub fn clash(a: &str, b: &str) -> bool {
    a.split(' ').zip(b.split(' ')).all(|(a, b)| a == b)
}

/// The keys `action` has, each in GPUI's spelling and as the settings file
/// writes it: the file's own words for a command it gives keys, so a key
/// written for another OS stays as it is.
pub fn written_keys(action: &dyn Action, cx: &App) -> Vec<(String, String)> {
    if let Some(given) = given_keys(action, cx) {
        return given
            .keys
            .iter()
            .cloned()
            .zip(given.written.iter().cloned())
            .collect();
    }
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let mut keys: Vec<(String, String)> = Vec::new();
    for binding in keymap
        .bindings_for_action(action)
        .filter(|b| !is_for_menu(b))
    {
        let strokes: Vec<String> = (binding.keystrokes().iter())
            .map(|stroke| stroke.unparse(cx.platform_info().os))
            .collect();
        let written = spud_core::keys::written(&strokes.join(" "));
        if let Ok(gpui) = spud_core::keys::gpui(&written)
            && !keys.iter().any(|(k, _)| *k == gpui)
        {
            keys.push((gpui, written));
        }
    }
    keys
}

/// The keys the settings file gives `action`, if it gives any.
fn given_keys<'a>(action: &dyn Action, cx: &'a App) -> Option<&'a CommandKeys> {
    let settings = Store::get(cx);
    settings
        .keys()
        .iter()
        .find(|k| command(settings.key_set(), &k.command).is_some_and(|a| a.partial_eq(action)))
}

/// The key `keystroke` as the settings file can give it, in GPUI's
/// spelling; `None` for a key the file can't name, such as a modifier
/// pressed alone. A key typed with Shift as another character, such as ?
/// for Shift+/, is that character, as it's bound; a letter typed on a
/// layout that isn't Latin, such as Ukrainian, is its Latin key.
pub fn pressed(keystroke: &Keystroke, cx: &App) -> Option<String> {
    let mut key = keystroke.clone();
    if let Some(typed) = &keystroke.key_char
        && keystroke.key.chars().count() == 1
        && typed.chars().count() == 1
        && typed.is_ascii()
        && !keystroke.modifiers.alt
        && typed.to_lowercase() != keystroke.key
    {
        key.key = typed.clone();
        key.modifiers.shift = false;
    }
    let written = spud_core::keys::written(&key.unparse(cx.platform_info().os));
    spud_core::keys::gpui(&written).ok()
}

/// The name the settings file gives the command `action`.
pub fn name_of(action: &dyn Action) -> Option<&'static str> {
    commands(KeySet::Vim)
        .find(|(_, a)| a.partial_eq(action))
        .map(|&(n, _)| n)
}

/// The name the Keys page gives the command `action`, in the language shown.
pub fn label_of(action: &dyn Action) -> Option<String> {
    listed()
        .into_iter()
        .find(|l| l.action.partial_eq(action))
        .map(|l| t!(l.label))
}

/// Whether `query` finds the message `id` by its words in the language shown or in English,
/// as `found` says of the words.
pub fn found_in_either(id: &str, found: impl Fn(&str) -> bool) -> bool {
    found(&t!(id)) || found(&i18n::text(Language::English, id, None))
}

/// The places where commands are used, as GPUI sees them: the file list
/// and the jobs drawer, each inside the window.
fn stacks() -> Vec<Vec<KeyContext>> {
    let file_list = pane::LIST.split(" > ");
    [file_list.collect::<Vec<_>>(), vec![jobs::CONTEXT]]
        .into_iter()
        .map(|contexts| {
            std::iter::once(workspace::CONTEXT)
                .chain(contexts)
                .filter_map(|c| KeyContext::parse(c).ok())
                .collect()
        })
        .collect()
}

/// Whether a key bound with `predicate`, or everywhere without one, works in `stack`.
fn works_in(predicate: Option<&KeyBindingContextPredicate>, stack: &[KeyContext]) -> bool {
    predicate.is_none_or(|p| p.depth_of(stack).is_some())
}

/// Keys that can't be changed: the messages naming where they work and what they do there,
/// and the keys.
pub type FixedKeys = (&'static str, &'static str, Fixed);

/// The keys that add a cursor above and below in a text field, as GPUI Kit
/// binds them on this OS.
pub(crate) const ADD_CURSOR: [&str; 2] = if cfg!(target_os = "macos") {
    ["cmd-alt-up", "cmd-alt-down"]
} else if cfg!(windows) {
    ["ctrl-alt-up", "ctrl-alt-down"]
} else {
    ["shift-alt-up", "shift-alt-down"]
};

/// Keys the Keys page lists that can't be changed, by place.
pub const FIXED: &[FixedKeys] = &[
    (
        "keys-place-file-list",
        "keys-move-cursor",
        Fixed::Keys(&["up", "down", "home", "end", "pageup", "pagedown"]),
    ),
    (
        "keys-place-file-list",
        "keys-find-item",
        Fixed::Words("keys-type-name"),
    ),
    (
        "keys-place-file-list",
        "keys-mark-mouse",
        Fixed::Words("keys-modifier-click"),
    ),
    (
        "keys-place-file-list",
        "keys-open-mouse",
        Fixed::Words("keys-double-click"),
    ),
    (
        "keys-place-file-list",
        "keys-menu-of-commands",
        Fixed::Words("keys-right-click"),
    ),
    (
        "keys-place-bars",
        "keys-confirm",
        Fixed::Actions(&[&pane::ConfirmField]),
    ),
    (
        "keys-place-bars",
        "keys-cancel",
        Fixed::Actions(&[&pane::CancelField]),
    ),
    (
        "keys-place-bars",
        "keys-clash-rule",
        Fixed::Actions(&[&pane::NextClash, &pane::PreviousClash]),
    ),
    (
        "keys-place-bars",
        "keys-format",
        Fixed::Actions(&[&pane::NextFormat, &pane::PreviousFormat]),
    ),
    (
        "keys-place-bars",
        "keys-fill-in",
        Fixed::Actions(&[&pane::FillIn]),
    ),
    (
        "keys-place-bars",
        "keys-pick-suggested",
        Fixed::Keys(&["up", "down"]),
    ),
    (
        "keys-place-preview",
        "keys-close-preview",
        Fixed::Actions(&[&viewer::CloseViewer]),
    ),
    (
        "keys-place-preview",
        "keys-previous-next-item",
        Fixed::Actions(&[&viewer::PreviousItem, &viewer::NextItem]),
    ),
    (
        "keys-place-preview",
        "keys-rendered-source",
        Fixed::Actions(&[&viewer::ToggleSource]),
    ),
    (
        "keys-place-preview",
        "keys-scroll",
        Fixed::Actions(&[
            &viewer::LineUp,
            &viewer::LineDown,
            &viewer::PageUp,
            &viewer::PageDown,
        ]),
    ),
    (
        "keys-place-preview",
        "keys-top-bottom",
        Fixed::Actions(&[&viewer::Top, &viewer::Bottom]),
    ),
    (
        "keys-place-compare",
        "keys-close-comparison",
        Fixed::Actions(&[&compare::CloseCompare]),
    ),
    (
        "keys-place-compare",
        "keys-next-previous-change",
        Fixed::Actions(&[&compare::NextChange, &compare::PreviousChange]),
    ),
    (
        "keys-place-rename-list",
        "keys-rename-items",
        Fixed::Keys(&["enter"]),
    ),
    (
        "keys-place-rename-list",
        "keys-leave-without-renaming",
        Fixed::Keys(&["escape"]),
    ),
    (
        "keys-place-rename-list",
        "keys-add-cursor",
        Fixed::Keys(&ADD_CURSOR),
    ),
    (
        "keys-place-rename-list",
        "keys-find-replace",
        Fixed::Keys(if cfg!(target_os = "macos") {
            &["cmd-f", "cmd-shift-f"]
        } else {
            &["ctrl-f", "ctrl-h"]
        }),
    ),
    (
        "keys-place-jobs-drawer",
        "keys-previous-next-job",
        Fixed::Actions(&[&jobs::PreviousJob, &jobs::NextJob]),
    ),
    (
        "keys-place-jobs-drawer",
        "keys-quit-or-stay",
        Fixed::Actions(&[&jobs::ConfirmQuit, &jobs::StayOpen]),
    ),
    (
        "keys-place-settings",
        "keys-into-list",
        Fixed::Actions(&[&settings_screen::IntoList]),
    ),
    (
        "keys-place-settings",
        "keys-change-setting",
        Fixed::Actions(&[
            &settings_screen::Flip,
            &settings_screen::StepBack,
            &settings_screen::StepForward,
        ]),
    ),
    (
        "keys-place-settings",
        "keys-wait-new-key",
        Fixed::Actions(&[&settings_screen::Flip]),
    ),
    (
        "keys-place-settings",
        "keys-wait-one-more",
        Fixed::Actions(&[&settings_screen::AddKey]),
    ),
    (
        "keys-place-settings",
        "keys-back-to-default",
        Fixed::Actions(&[&settings_screen::Reset]),
    ),
    (
        "keys-place-settings",
        "keys-previous-next-page",
        Fixed::Actions(&[&settings_screen::PreviousPage, &settings_screen::NextPage]),
    ),
    (
        "keys-place-settings",
        "keys-close-settings",
        Fixed::Actions(&[&settings_screen::CloseSettings]),
    ),
];

/// How a key that can't be changed is given.
pub enum Fixed {
    /// The keys bound to these actions.
    Actions(&'static [&'static dyn Action]),
    /// These keys, in GPUI's spelling, which the parts spud is built from bind.
    Keys(&'static [&'static str]),
    /// The message in words for what isn't a key, such as a click.
    Words(&'static str),
}

impl Fixed {
    /// Its keys as spud shows them, joined.
    pub fn shown(&self, cx: &App) -> String {
        match self {
            Fixed::Actions(actions) => {
                let mut keys: Vec<String> = Vec::new();
                for key in actions.iter().flat_map(|a| keys_of(*a, cx)) {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
                keys.join(", ")
            }
            Fixed::Keys(keys) => keys
                .iter()
                .filter_map(|k| Keystroke::parse_with_os(k, cx.platform_info().os).ok())
                .map(|k| show(&k))
                .collect::<Vec<_>>()
                .join(", "),
            Fixed::Words(words) => t!(words),
        }
    }
}

/// Text fields, whose own keys stay theirs.
pub(crate) const TEXT_FIELD: &str = "Input";

actions!(keys, [Swallow]);

/// A guard: `key` bound in `context` so that in a text field it ends there,
/// never reaching the file list or the workspace. [`swallows`] says what it
/// runs.
pub(crate) fn guard(key: &'static str, context: &str) -> KeyBinding {
    let binding = KeyBinding::new(key, NoAction, Some(context));
    if swallows(binding.keystrokes()) {
        KeyBinding::new(key, Swallow, Some(context))
    } else {
        binding
    }
}

/// [`guard`] for a key loaded at run time, from `context`; `None` for a key
/// that doesn't parse.
pub(crate) fn load_guard(
    key: &str,
    context: Option<Rc<KeyBindingContextPredicate>>,
    cx: &App,
) -> Option<KeyBinding> {
    let binding =
        KeyBinding::load(key, Box::new(NoAction), context.clone(), false, None, cx).ok()?;
    if swallows(binding.keystrokes()) {
        KeyBinding::load(key, Box::new(Swallow), context, false, None, cx).ok()
    } else {
        Some(binding)
    }
}

/// Whether a guard binds `strokes` to [`Swallow`], which uses the key up,
/// rather than to [`NoAction`], which leaves it unused: for a single key that
/// types nothing. Left unused, such a key goes on to the Mac's menu bar, which
/// would run the file list's command for it from inside the field. A key that
/// types text stays unused so that the field gets it, and so does a sequence,
/// whose guard would otherwise hold back the key after its first.
fn swallows(strokes: &[KeybindingKeystroke]) -> bool {
    let [stroke] = strokes else {
        return false;
    };
    let stroke = stroke.as_keystroke();
    let held = &stroke.modifiers;
    // Option and Shift type characters too.
    held.platform
        || held.control
        || held.function
        || (stroke.key.chars().count() > 1 && stroke.key != "space")
}

/// The command named `name` in `set`'s table of the settings file.
pub fn command(set: KeySet, name: &str) -> Option<&'static dyn Action> {
    commands(set).find(|(n, _)| *n == name).map(|&(_, a)| a)
}

/// The key that runs `action`, as the palette shows it; `None` without one.
pub fn shown(action: &dyn Action, cx: &App) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    Some(show_binding(keymap.bindings_for_action(action).last()?))
}

/// `stroke` as spud shows it: a letter typed alone as typed, `j` or `G`, as
/// vim writes keys; any other key as a key cap, such as "⌘D" or "Ctrl+D".
pub fn show(stroke: &Keystroke) -> String {
    let modifiers = stroke.modifiers;
    let mut letter = stroke.key.chars();
    match (letter.next(), letter.next()) {
        (Some(letter), None)
            if letter.is_alphabetic()
                && !(modifiers.control
                    || modifiers.alt
                    || modifiers.platform
                    || modifiers.function) =>
        {
            if modifiers.shift {
                letter.to_uppercase().collect()
            } else {
                letter.into()
            }
        }
        _ => Kbd::format(stroke),
    }
}

/// `binding`'s keys as spud shows them, each by [`show`], separated by spaces.
pub fn show_binding(binding: &KeyBinding) -> String {
    binding
        .keystrokes()
        .iter()
        .map(|k| show(k.as_keystroke()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Both sets' keys before the settings file's, and the set and the file's
/// keys the keymap was last built with.
struct Keys {
    defaults: Vec<KeyBinding>,
    vim: Vec<KeyBinding>,
    applied: Option<(KeySet, Vec<CommandKeys>)>,
}

impl Global for Keys {}

impl Keys {
    /// The keys of the set that's on, before the settings file's.
    fn base(&self, cx: &App) -> &[KeyBinding] {
        match Store::get(cx).key_set() {
            KeySet::Default => &self.defaults,
            KeySet::Vim => &self.vim,
        }
    }
}

/// Whether the vim set of keys is on.
pub fn vim(cx: &App) -> bool {
    Store::get(cx).key_set() == KeySet::Vim
}

/// Keeps the keys bound so far as the default set and makes the vim set
/// from them, then binds the set that's on with the settings file's keys
/// on top, now and whenever the setting or the keys change. Call once every
/// default key is bound.
pub fn follow(cx: &mut App) {
    let defaults: Vec<KeyBinding> = cx.key_bindings().borrow().bindings().cloned().collect();
    let vim = vim_keys::set(&defaults, cx);
    cx.set_global(Keys {
        defaults,
        vim,
        applied: None,
    });
    apply(cx);
    cx.observe_global::<Store>(apply).detach();
    cx.intercept_keystrokes(drop_stray_key).detach();
    // Running nothing, it still counts as used, which is the guard's job.
    cx.on_action(|_: &Swallow, _| {});
}

/// Drops a key that continues no binding after keys waiting for more, such
/// as `d` after Space, and the waiting keys with it; GPUI would run the
/// waiting keys and then the key on its own. In a text field they type as
/// usual.
fn drop_stray_key(event: &KeystrokeEvent, window: &mut Window, cx: &mut App) {
    let Some(pending) = window.pending_input_keystrokes() else {
        return;
    };
    if event.context_stack.iter().any(|c| c.contains(TEXT_FIELD)) {
        return;
    }
    let mut keys = pending.to_vec();
    keys.push(event.keystroke.clone());
    let (found, waits) =
        (cx.key_bindings().borrow()).bindings_for_input(&keys, &event.context_stack);
    if !found.is_empty() || waits {
        return;
    }
    cx.stop_propagation();
    // Moving the focus is GPUI's one public way to drop waiting keys; it's
    // back before the next frame, so no focus listener sees it move.
    if let Some(focused) = window.focused(cx) {
        window.blur(cx);
        window.focus(&focused, cx);
    }
}

/// Builds the keymap again if the set of keys or the settings file's keys changed.
fn apply(cx: &mut App) {
    let set = Store::get(cx).key_set();
    let wanted: Vec<CommandKeys> = Store::get(cx)
        .keys()
        .iter()
        .filter(|k| command(set, &k.command).is_some())
        .cloned()
        .collect();
    let wanted = (set, wanted);
    if cx.global::<Keys>().applied.as_ref() == Some(&wanted) {
        return;
    }
    let defaults = cx.global::<Keys>().base(cx).to_vec();
    let text_field = Some(Rc::new(
        KeyBindingContextPredicate::parse(TEXT_FIELD).expect("a context"),
    ));
    let (mut own, mut guards) = (Vec::new(), Vec::new());
    for entry in &wanted.1 {
        let Some(action) = command(set, &entry.command) else {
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
            // Bound for the list or the window, the key would also fire while typing.
            // Bound before the defaults, the guard loses to a field's own binding of
            // the key, such as Ctrl+A, at the same depth.
            guards.extend(load_guard(key, text_field.clone(), cx));
        }
    }
    // A field passes its own Ctrl+Z on once it has nothing left to undo (GPUI Kit
    // #4274); here it ends instead of undoing the last file operation.
    guards.push(guard(secondary!("z"), TEXT_FIELD));
    let kept: Vec<KeyBinding> = defaults
        .into_iter()
        .filter(|d| {
            let is_command = commands(set).any(|(_, a)| a.partial_eq(d.action()));
            let given_keys = wanted
                .1
                .iter()
                .any(|e| command(set, &e.command).is_some_and(|a| a.partial_eq(d.action())));
            let taken = own
                .iter()
                .any(|o| same_strokes(o, d) && o.predicate() == d.predicate());
            !(given_keys || is_command && taken)
        })
        .collect();
    // The palette shows a command's last key; the Mac's menu bar would show its first.
    let for_menu: Vec<KeyBinding> = commands(set)
        .filter_map(|(_, action)| {
            let shown = (kept.iter().chain(&own))
                .filter(|b| action.partial_eq(b.action()))
                .last()?;
            for_menu(shown, cx)
        })
        .collect();
    cx.clear_key_bindings();
    cx.bind_keys(for_menu);
    cx.bind_keys(guards);
    cx.bind_keys(kept);
    cx.bind_keys(own);
    cx.global_mut::<Keys>().applied = Some(wanted);
}

/// The key context of the bindings the Mac's menu bar shows. GPUI gives a
/// menu item the first key bound to its command that works in Zed's editor
/// (gpui-pre-macos's `set_menus`); spud has no editor, so a key bound here
/// first shows in the menu and never runs.
const MENU_ONLY: &str = "Editor";

/// `shown` bound again for the menu bar only, in [`MENU_ONLY`].
fn for_menu(shown: &KeyBinding, cx: &App) -> Option<KeyBinding> {
    let strokes: Vec<String> = (shown.keystrokes().iter())
        .map(|stroke| stroke.unparse(cx.platform_info().os))
        .collect();
    let menu_only = KeyBindingContextPredicate::parse(MENU_ONLY).expect("a context");
    let action = shown.action().boxed_clone();
    KeyBinding::load(
        &strokes.join(" "),
        action,
        Some(Rc::new(menu_only)),
        false,
        None,
        cx,
    )
    .ok()
}

/// Whether `binding` is one [`for_menu`] made, which no list of keys shows twice.
fn is_for_menu(binding: &KeyBinding) -> bool {
    binding
        .predicate()
        .is_some_and(|p| p.to_string() == MENU_ONLY)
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

/// Whether `vim`, a binding of the vim set, takes the place of `default`:
/// it has the same keystrokes or ones that start with `default`'s, and both
/// work in one place where commands are used.
pub(crate) fn overrides(vim: &KeyBinding, default: &KeyBinding) -> bool {
    let (vim_strokes, strokes) = (vim.keystrokes(), default.keystrokes());
    let starts = strokes.len() <= vim_strokes.len()
        && strokes.iter().zip(vim_strokes).all(|(d, v)| {
            let (d, v) = (d.as_keystroke(), v.as_keystroke());
            d.modifiers == v.modifiers && d.key == v.key
        });
    starts
        && stacks().iter().any(|stack| {
            works_in(vim.predicate().as_deref(), stack)
                && works_in(default.predicate().as_deref(), stack)
        })
}

/// Whether `a` and `b` are bound to the same keystrokes.
pub(crate) fn same_strokes(a: &KeyBinding, b: &KeyBinding) -> bool {
    let strokes = |binding: &KeyBinding| -> Vec<(Modifiers, String)> {
        binding
            .keystrokes()
            .iter()
            .map(|s| (s.as_keystroke().modifiers, s.as_keystroke().key.clone()))
            .collect()
    };
    strokes(a) == strokes(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_palette_command_can_be_given_keys() {
        for (label, action) in palette::LIST
            .iter()
            .chain(palette::TABS)
            .chain(palette::JOBS)
        {
            assert!(
                COMMANDS.iter().any(|(_, a)| a.partial_eq(*action)),
                "{label} has no name in the settings file"
            );
        }
        for (label, action) in palette::VIM {
            assert!(
                VIM_COMMANDS.iter().any(|(_, a)| a.partial_eq(*action)),
                "{label} has no name in [vim_keys]"
            );
        }
    }

    #[gpui_kit::test]
    fn a_key_typed_with_shift_as_another_character_is_that_character(cx: &mut TestAppContext) {
        let typed = |key: &str, shift, key_char: &str| Keystroke {
            key: key.into(),
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            key_char: Some(key_char.into()),
        };
        cx.update(|cx| {
            assert_eq!(pressed(&typed("/", true, "?"), cx).as_deref(), Some("?"));
            assert_eq!(
                pressed(&typed("r", true, "R"), cx).as_deref(),
                Some("shift-r")
            );
            assert_eq!(pressed(&typed("f6", false, ""), cx).as_deref(), Some("f6"));
            assert_eq!(pressed(&Keystroke::parse("shift").unwrap(), cx), None);
        });
    }

    #[gpui_kit::test]
    fn a_letter_typed_on_another_layout_is_taken_as_its_latin_key(cx: &mut TestAppContext) {
        let typed = |key: &str, shift, key_char: &str| Keystroke {
            key: key.into(),
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            key_char: Some(key_char.into()),
        };
        cx.update(|cx| {
            assert_eq!(
                pressed(&typed("j", false, "\u{43e}"), cx).as_deref(),
                Some("j")
            );
            assert_eq!(
                pressed(&typed("j", true, "\u{41e}"), cx).as_deref(),
                Some("shift-j")
            );
        });
    }

    #[test]
    fn the_keys_page_lists_every_tab_command() {
        let labels: Vec<String> = listed().iter().map(|l| t!(l.label)).collect();
        for label in [
            "New tab",
            "Close tab",
            "Go to tab 1",
            "Go to tab 8",
            "Go to the last tab",
        ] {
            assert!(labels.iter().any(|l| l == label), "{label}");
        }
    }

    #[test]
    fn command_names_are_unique() {
        let names: Vec<&str> = commands(KeySet::Vim).map(|&(n, _)| n).collect();
        for (ix, name) in names.iter().enumerate() {
            assert!(!names[ix + 1..].contains(name), "{name} twice");
        }
    }
}
