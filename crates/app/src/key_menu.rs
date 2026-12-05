//! The key popup of the vim keys: after a key that starts longer ones, such
//! as Space or `g`, has waited a moment, a box at the window's bottom right
//! lists what each next key does, as LazyVim's which-key does. A next key
//! that starts longer keys again shows the group's name, such as "+find".

use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{ActiveTheme as _, h_flex, v_flex},
    *,
};

use spud_core::t;

use crate::{keys, theme as ink, vim_keys::GROUPS};

/// How long keys wait before the popup shows what can follow them.
pub const DELAY: Duration = Duration::from_millis(200);

/// One row of the popup: a next key and what it does, or the name of the
/// group of keys it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub key: String,
    pub label: String,
    pub group: bool,
}

/// The rows for the keys that can follow `pending`, from `bindings`, the
/// ones that start with it: one per next key, commands first, then groups,
/// as which-key lists them. Within each, Space comes first, then single
/// keys in letter order with each lowercase before its capital, then named
/// keys such as Tab. A next key that ends a binding shows its command's
/// label; one that starts longer bindings shows its group's name from
/// [`GROUPS`]. Bindings of commands without a label, such as Esc, which
/// drops the keys, are left out.
pub fn entries(pending: &[Keystroke], bindings: &[KeyBinding]) -> Vec<Entry> {
    let mut found: Vec<Entry> = Vec::new();
    for binding in bindings {
        let strokes = binding.keystrokes();
        let Some(next) = strokes.get(pending.len()).map(|s| s.as_keystroke()) else {
            continue;
        };
        let entry = if strokes.len() == pending.len() + 1 {
            let Some(label) = keys::label_of(binding.action()) else {
                continue;
            };
            Entry {
                key: shown(next),
                label,
                group: false,
            }
        } else {
            let start: Vec<&Keystroke> = pending.iter().chain([next]).collect();
            Entry {
                key: shown(next),
                label: t!(group_name(&start).unwrap_or("keys-group-more")),
                group: true,
            }
        };
        if !found.iter().any(|e| e.key == entry.key) {
            found.push(entry);
        }
    }
    found.sort_by_key(|entry| {
        let kind = match entry.key.chars().count() {
            _ if entry.key == SPACE => 0,
            1 => 1,
            _ => 2,
        };
        let capital = entry.key.chars().any(char::is_uppercase);
        (entry.group, kind, entry.key.to_lowercase(), capital)
    });
    found
}

/// The message [`GROUPS`] names the keys `start` by.
fn group_name(start: &[&Keystroke]) -> Option<&'static str> {
    let same = |keys: &'static str| {
        let keys: Vec<Keystroke> = (keys.split_whitespace())
            .filter_map(|key| Keystroke::parse(key).ok())
            .collect();
        keys.len() == start.len()
            && (keys.iter().zip(start)).all(|(a, b)| a.key == b.key && a.modifiers == b.modifiers)
    };
    GROUPS
        .iter()
        .find(|(keys, _)| same(keys))
        .map(|(_, name)| *name)
}

/// How the popup writes Space.
const SPACE: &str = "\u{2423}";

/// `stroke` as the popup writes it: as everywhere else, but Space as `␣`.
fn shown(stroke: &Keystroke) -> String {
    if stroke.key == "space" && stroke.modifiers == Modifiers::none() {
        SPACE.to_owned()
    } else {
        keys::show(stroke)
    }
}

/// The popup's title: the keys typed so far, in capitals, such as "SPACE F".
pub fn title(pending: &[Keystroke]) -> String {
    let typed: Vec<String> = pending.iter().map(keys::show).collect();
    typed.join(" ").to_uppercase()
}

/// The popup, titled `title`, listing `entries`.
pub fn view(title: &str, entries: &[Entry], cx: &App) -> AnyElement {
    let theme = cx.theme();
    let rows = entries.iter().enumerate().map(|(ix, entry)| {
        h_flex()
            .id(("key-menu-row", ix))
            .aria_label(format!("{} {}", entry.key, entry.label))
            .gap(ink::scaled(10.))
            .child(
                div()
                    .flex_none()
                    .w(ink::scaled(34.))
                    .flex()
                    .justify_end()
                    .text_color(theme.blue)
                    .child(entry.key.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(entry.group, |label| label.text_color(theme.blue))
                    .child(entry.label.clone()),
            )
            .test_support()
    });
    v_flex()
        .id("key-menu")
        .aria_label(title.to_owned())
        .w(ink::scaled(300.))
        .p(ink::scaled(10.))
        .gap(ink::scaled(3.))
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .rounded(ink::scaled(7.))
        .shadow_lg()
        .font_family(theme.mono_font_family.clone())
        .text_size(theme.mono_font_size)
        .text_color(theme.popover_foreground)
        .child(
            div()
                .pb(ink::scaled(4.))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(title.to_owned()),
        )
        .children(rows)
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pane, workspace};
    // `gpui_kit::*` brings GPUI's `test` macro into scope; plain tests need the built-in one.
    use ::core::prelude::v1::test;

    #[test]
    fn entries_are_commands_then_groups_each_in_letter_order() {
        let bindings = [
            KeyBinding::new("space q q", workspace::Quit, None),
            KeyBinding::new("space tab tab", pane::NewTab, None),
            KeyBinding::new("space shift-t", pane::PreviousTab, None),
            KeyBinding::new("space m", pane::BookmarkThisFolder, None),
            KeyBinding::new("space f f", workspace::FindAFile, None),
            KeyBinding::new("space t", pane::NextTab, None),
            KeyBinding::new("space space", workspace::FindAFile, None),
        ];
        let space = Keystroke::parse("space").unwrap();
        let entries = entries(&[space], &bindings);
        let keys: Vec<&str> = entries.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["\u{2423}", "m", "t", "T", "f", "q", "Tab"]);
        let groups: Vec<bool> = entries.iter().map(|e| e.group).collect();
        assert_eq!(groups, [false, false, false, false, true, true, true]);
        assert_eq!(entries[4].label, "+find");
        assert_eq!(entries[0].label, "Find a file");
    }
}
