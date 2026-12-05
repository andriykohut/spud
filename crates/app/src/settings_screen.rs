//! The settings screen, over the whole window: every setting in
//! `spud_core`'s table, a page at a time or, with something typed in the
//! search, every match grouped by page. It opens in the search; Down moves
//! into the list of settings, where the keys change the selected one. Each
//! change goes through [`Store::set`], so it applies at once and lands in
//! the settings file.
//!
//! The last page, Keys, is also spud's key help: every command with the
//! keys that run it, then the keys that can't be changed. There Enter waits
//! for a command's new key and Shift+Enter for one more, which go to the
//! settings file's table of the set of keys that's on: `[keys]`, or
//! `[vim_keys]` with the vim keys, whose keys can be several, such as `g t`.

use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        ActiveTheme as _, h_flex,
        input::{InputEvent, InputState, MoveDown},
        v_flex,
    },
    *,
};
use spud_core::{
    i18n::{self, Language},
    settings::{self as core, Kind, Page, Setting},
    t,
};

use crate::{
    keys::{self, Listed},
    layout::{content_width, margin},
    settings::Store,
    theme as ink,
};

actions!(
    settings_screen,
    [
        OpenSettings,
        OpenSettingsFile,
        ShowKeys,
        CloseSettings,
        IntoList,
        Up,
        Down,
        Flip,
        AddKey,
        StepBack,
        StepForward,
        Reset,
        NextPage,
        PreviousPage,
        FirstSetting,
        LastSetting,
        BackToSearch,
        LeaveSettings
    ]
);

/// The search field and the list of settings, each with its own keys.
/// How wide the column the screen keeps to is, at the default text size.
const COLUMN: f32 = 820.;
const SEARCH: &str = "SettingsSearch";
pub(crate) const LIST: &str = "SettingsList";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", IntoList, Some(SEARCH)),
        KeyBinding::new("escape", CloseSettings, Some(SEARCH)),
        KeyBinding::new("up", Up, Some(LIST)),
        KeyBinding::new("down", Down, Some(LIST)),
        KeyBinding::new("space", Flip, Some(LIST)),
        KeyBinding::new("enter", Flip, Some(LIST)),
        KeyBinding::new("shift-enter", AddKey, Some(LIST)),
        KeyBinding::new("left", StepBack, Some(LIST)),
        KeyBinding::new("right", StepForward, Some(LIST)),
        KeyBinding::new("delete", Reset, Some(LIST)),
        KeyBinding::new("backspace", Reset, Some(LIST)),
        KeyBinding::new(secondary!("down"), NextPage, Some(LIST)),
        KeyBinding::new(secondary!("up"), PreviousPage, Some(LIST)),
        KeyBinding::new("escape", CloseSettings, Some(LIST)),
    ]);
}

/// Asks whoever opened the screen to close it.
pub struct Closed;

impl EventEmitter<Closed> for SettingsScreen {}

/// Asks whoever opened the screen to open the font picker for a setting.
pub struct PickFont(pub &'static Setting);

impl EventEmitter<PickFont> for SettingsScreen {}

pub struct SettingsScreen {
    pub(crate) search: Entity<InputState>,
    list: FocusHandle,
    /// The page shown while nothing is typed, by its place in [`Page::ALL`].
    page: usize,
    /// The selected row, by its place among those shown.
    selected: usize,
    /// Scrolls the rows, keeping the selected one in view.
    scroll: ScrollHandle,
    /// The row last scrolled into view, by its place among the list's children.
    scrolled_to: Option<usize>,
    /// The command waiting for a key, if one is.
    waiting: Option<Waiting>,
}

/// How long a pause ends the keys typed for a command with the vim keys on,
/// where a command's key can be several, such as `g t`.
const KEYS_PAUSE: Duration = Duration::from_secs(1);

/// A command waiting for the key that changes its keys. Every key pressed
/// while the list has the focus comes here first.
struct Waiting {
    command: Listed,
    /// Whether the key goes with the command's keys instead of replacing them.
    adding: bool,
    asked: Asked,
    /// The keys typed so far, in GPUI's spelling, until a pause ends them.
    typed: Vec<String>,
    /// Ends the keys typed after [`KEYS_PAUSE`]; each key starts it again.
    _pause: Task<()>,
    _keys: Subscription,
}

/// What a command waiting for a key makes of the last one pressed.
enum Asked {
    /// Nothing pressed yet.
    Nothing,
    /// A key that can't be changed where the command works, as shown.
    Refused(String),
    /// A key other commands have there, or keys it starts or that start
    /// it, in GPUI's spelling: Enter takes it from them all.
    Taken {
        key: String,
        from: Vec<&'static dyn Action>,
    },
}

/// A row of the list: a setting, a command and its keys, or keys that
/// can't be changed, which the selection passes through.
#[derive(Clone, Copy)]
enum Row {
    Setting(&'static Setting),
    Command(Listed),
    Fixed(&'static keys::FixedKeys),
}

impl Row {
    fn page(self) -> Page {
        match self {
            Row::Setting(setting) => setting.page,
            Row::Command(_) | Row::Fixed(_) => Page::Keys,
        }
    }
}

impl Waiting {
    /// What the command's row says instead of its keys, and in what colour.
    fn prompt(&self, cx: &App) -> (String, Hsla) {
        let theme = cx.theme();
        match &self.asked {
            Asked::Nothing if !self.typed.is_empty() => {
                (shown_key(&self.typed.join(" "), cx), theme.blue)
            }
            Asked::Nothing if self.adding => (t!("settings-press-key-to-add"), theme.blue),
            Asked::Nothing => (t!("settings-press-new-key"), theme.blue),
            Asked::Refused(key) => (
                t!("settings-key-fixed-here", key = key.as_str()),
                theme.warning,
            ),
            Asked::Taken { key, from } => {
                let first = from.first().and_then(|&f| keys::label_of(f));
                (
                    t!(
                        "settings-key-taken",
                        key = shown_key(key, cx),
                        command = first.unwrap_or_default(),
                        more = from.len().saturating_sub(1)
                    ),
                    theme.warning,
                )
            }
        }
    }
}

impl SettingsScreen {
    /// The screen on its first page, with the focus in the search.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("settings-search")));
        search.update(cx, |search, cx| search.focus(window, cx));
        // The field also redraws on its own, as its caret blinks; only a change to the text
        // starts the selection over.
        cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                this.selected = 0;
                cx.notify();
            }
        })
        .detach();
        Self {
            search,
            list: cx.focus_handle(),
            page: 0,
            selected: 0,
            scroll: ScrollHandle::new(),
            scrolled_to: None,
            waiting: None,
        }
    }

    /// Turns to the Keys page, with nothing typed in the search.
    pub fn show_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.page = Page::ALL
            .iter()
            .position(|p| *p == Page::Keys)
            .unwrap_or_default();
        self.selected = 0;
        cx.notify();
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_owned()
    }

    /// The rows shown, in order: the page's, or with something typed,
    /// every match, page by page.
    fn shown(&self, cx: &App) -> Vec<Row> {
        let query = self.query(cx);
        let settings = |page: Page| {
            core::ALL
                .into_iter()
                .filter(move |s| s.page == page)
                // The Mac's menu bar is the system's; spud can't hide it.
                .filter(|s| !(cfg!(target_os = "macos") && s.key == core::MENU_BAR.key))
                .map(Row::Setting)
        };
        let vim = keys::vim(cx);
        let commands = keys::listed()
            .into_iter()
            .filter(move |l| vim || !l.vim_only)
            .map(Row::Command)
            .chain(keys::FIXED.iter().map(Row::Fixed));
        if query.is_empty() {
            return match Page::ALL[self.page] {
                Page::Keys => commands.collect(),
                page => settings(page).collect(),
            };
        }
        let found = |row: &Row| match row {
            // By its words in the language shown or in English.
            Row::Setting(s) => [i18n::language(), Language::English].iter().any(|&l| {
                let words = format!(
                    "{} {} {}",
                    i18n::text(l, s.label, None),
                    s.page.title_in(l),
                    i18n::text(l, &format!("{}.words", s.label), None)
                );
                found_by(&query, &words, &[])
            }),
            Row::Command(c) => {
                let keys = keys::keys_of(c.action, cx);
                keys::found_in_either(c.label, |label| found_by(&query, label, &keys))
            }
            Row::Fixed((_, label, fixed)) => {
                let keys = [fixed.shown(cx)];
                keys::found_in_either(label, |label| found_by(&query, label, &keys))
            }
        };
        Page::ALL
            .iter()
            .filter(|page| **page != Page::Keys)
            .flat_map(|page| settings(*page))
            .chain(commands)
            .filter(found)
            .collect()
    }

    fn selected(&self, cx: &App) -> Option<Row> {
        self.shown(cx).get(self.selected).copied()
    }

    fn enter_list(&mut self, _: &IntoList, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shown(cx).is_empty() {
            self.list.focus(window, cx);
            cx.notify();
        }
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected == 0 {
            self.search
                .update(cx, |search, cx| search.focus(window, cx));
        } else {
            self.selected -= 1;
        }
        cx.notify();
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.shown(cx).len().saturating_sub(1);
        self.selected = (self.selected + 1).min(last);
        cx.notify();
    }

    fn first(&mut self, _: &FirstSetting, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0;
        cx.notify();
    }

    fn last(&mut self, _: &LastSetting, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.shown(cx).len().saturating_sub(1);
        cx.notify();
    }

    fn back_to_search(&mut self, _: &BackToSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
        cx.notify();
    }

    fn page_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let pages = Page::ALL.len() as isize;
        self.page = (self.page as isize + step).rem_euclid(pages) as usize;
        self.selected = 0;
        cx.notify();
    }

    /// Sets the selected setting to what `change` makes of its value.
    fn change(
        &mut self,
        change: impl FnOnce(&Setting, core::Value) -> core::Value,
        cx: &mut Context<Self>,
    ) {
        let Some(Row::Setting(setting)) = self.selected(cx) else {
            return;
        };
        let value = change(setting, Store::get(cx).get(setting));
        Store::set(setting, value, cx);
        cx.notify();
    }

    /// Steps the selected setting, backwards with `back`, or asks for its
    /// font to be picked.
    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        match self.selected(cx) {
            Some(Row::Setting(setting)) if matches!(setting.kind, Kind::Font { .. }) => {
                cx.emit(PickFont(setting));
            }
            _ => self.change(|s, v| s.next(v, back), cx),
        }
    }

    /// Enter or Space: steps the selected setting, or waits for the
    /// selected command's new key, or one more with `adding`.
    fn flip(&mut self, adding: bool, cx: &mut Context<Self>) {
        match self.selected(cx) {
            Some(Row::Setting(_)) if !adding => self.step(false, cx),
            Some(Row::Command(command)) => {
                let screen = cx.entity().downgrade();
                let keys = cx.intercept_keystrokes(move |ev, window, cx| {
                    screen
                        .update(cx, |this, cx| this.key_pressed(ev, window, cx))
                        .ok();
                });
                self.waiting = Some(Waiting {
                    command,
                    adding,
                    asked: Asked::Nothing,
                    typed: Vec::new(),
                    _pause: Task::ready(()),
                    _keys: keys,
                });
                cx.notify();
            }
            _ => {}
        }
    }

    /// A key pressed while a command waits for one. Esc cancels; a key
    /// another command has asks first, and then Enter takes it. With the
    /// vim keys, keys typed with no pause of [`KEYS_PAUSE`] between them
    /// make one key, such as `g t`.
    fn key_pressed(&mut self, ev: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(waiting) = &mut self.waiting else {
            return;
        };
        // The focus went elsewhere, to the search say: the key is for there.
        if !self.list.is_focused(window) {
            self.waiting = None;
            cx.notify();
            return;
        }
        cx.stop_propagation();
        let keystroke = &ev.keystroke;
        let plain = keystroke.modifiers == Modifiers::none();
        match (&waiting.asked, keystroke.key.as_str()) {
            (_, "escape") if plain => self.waiting = None,
            (Asked::Taken { key, from }, "enter") if plain => {
                let (key, from) = (key.clone(), from.clone());
                self.give(&key, &from, cx);
            }
            _ => {
                let Some(key) = keys::pressed(keystroke, cx) else {
                    return;
                };
                if waiting.typed.is_empty() {
                    waiting.asked = Asked::Nothing;
                }
                waiting.typed.push(key);
                if keys::vim(cx) {
                    waiting._pause = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(KEYS_PAUSE).await;
                        this.update(cx, |this, cx| this.end_keys(cx)).ok();
                    });
                } else {
                    self.end_keys(cx);
                }
            }
        }
        cx.notify();
    }

    /// Ends the keys typed for the waiting command: gives them to it, or
    /// asks first when others have them.
    fn end_keys(&mut self, cx: &mut Context<Self>) {
        let Some(waiting) = &mut self.waiting else {
            return;
        };
        let key = std::mem::take(&mut waiting.typed).join(" ");
        let action = waiting.command.action;
        match keys::holder(action, &key, cx) {
            keys::Holder::Free | keys::Holder::Itself => self.give(&key, &[], cx),
            keys::Holder::Command(_) => {
                let from = (keys::holders(action, &key, cx).into_iter())
                    .filter_map(|h| match h {
                        keys::Holder::Command(from) => Some(from),
                        _ => None,
                    })
                    .collect();
                waiting.asked = Asked::Taken { key, from };
            }
            keys::Holder::Fixed => waiting.asked = Asked::Refused(shown_key(&key, cx)),
        }
        cx.notify();
    }

    /// Gives the waiting command `key`, in GPUI's spelling, taking it from
    /// the commands `from` first, with their keys it starts or that start
    /// it, and stops waiting.
    fn give(&mut self, key: &str, from: &[&'static dyn Action], cx: &mut Context<Self>) {
        let Some(waiting) = self.waiting.take() else {
            return;
        };
        for &from in from {
            let Some(name) = keys::name_of(from) else {
                continue;
            };
            let left: Vec<String> = keys::written_keys(from, cx)
                .into_iter()
                .filter(|(gpui, _)| !keys::clash(gpui, key))
                .map(|(_, written)| written)
                .collect();
            Store::set_keys(name, Some(&left), cx);
        }
        let Some(name) = keys::name_of(waiting.command.action) else {
            return;
        };
        let had = keys::written_keys(waiting.command.action, cx);
        let mut keys: Vec<(String, String)> = if waiting.adding {
            had.clone()
        } else {
            Vec::new()
        };
        if !keys.iter().any(|(gpui, _)| gpui == key) {
            keys.push((key.into(), spud_core::keys::written(key)));
        }
        if keys != had {
            let written: Vec<String> = keys.into_iter().map(|(_, written)| written).collect();
            Store::set_keys(name, Some(&written), cx);
        }
    }

    /// Delete: puts the selected setting, or the selected command's keys, back to the default.
    fn reset(&mut self, cx: &mut Context<Self>) {
        match self.selected(cx) {
            Some(Row::Setting(_)) => self.change(|s, _| s.default_value(), cx),
            Some(Row::Command(command)) => {
                if let Some(name) = keys::name_of(command.action) {
                    Store::set_keys(name, None, cx);
                }
                cx.notify();
            }
            _ => {}
        }
    }

    /// Esc: clears the search if anything is typed, otherwise closes the screen.
    fn close(&mut self, _: &CloseSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.query(cx).is_empty() {
            cx.emit(Closed);
            return;
        }
        self.search.update(cx, |search, cx| {
            search.set_value("", window, cx);
            search.focus(window, cx);
        });
        self.selected = 0;
        cx.notify();
    }

    /// A letter typed in the list goes to the search.
    fn on_list_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // With the vim keys, letters are the list's own keys and `/` goes to the search.
        if keys::vim(cx) {
            return;
        }
        let keystroke = &ev.keystroke;
        let plain = !keystroke.modifiers.control
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.platform;
        let Some(text) = keystroke
            .key_char
            .as_ref()
            .filter(|t| plain && t.trim() == t.as_str())
        else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let text = text.clone();
        self.search.update(cx, |search, cx| {
            search.focus(window, cx);
            search.insert(text, window, cx);
        });
        self.selected = 0;
        cx.notify();
        cx.stop_propagation();
    }
}

impl Focusable for SettingsScreen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl Render for SettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The language may have changed since the field was made.
        let hint = t!("settings-search");
        if **self.search.read(cx).presentation().placeholder() != *hint {
            self.search
                .update(cx, |search, cx| search.set_placeholder(hint, window, cx));
        }
        let tones = ink::tones(cx);
        let theme = cx.theme();
        let store = cx.global::<Store>();
        let shown = self.shown(cx);
        let searching = !self.query(cx).is_empty();
        let in_list = self.list.is_focused(window);
        let mono = theme.mono_font_family.clone();
        let file = store
            .file
            .as_ref()
            .map(|f| tildes(f))
            .unwrap_or_else(|| t!("settings-no-file"));
        // On a command, how to change its keys; while it waits, its row says.
        let on_command = matches!(shown.get(self.selected), Some(Row::Command(_)));
        let hint = (in_list && on_command && self.waiting.is_none()).then(|| {
            let delete = if cfg!(target_os = "macos") {
                "backspace"
            } else {
                "delete"
            };
            t!(
                "settings-keys-hint",
                replace = shown_key("enter", cx),
                add = shown_key("shift-enter", cx),
                reset = shown_key(delete, cx)
            )
        });
        let warning = store
            .broken
            .as_ref()
            .map(|why| t!("settings-broken", why = why.as_str()))
            .or_else(|| store.problems.first().cloned());

        let sidebar = v_flex()
            .flex_none()
            .h_full()
            .w(ink::scaled(160.))
            .pt(ink::scaled(4.))
            .children(Page::ALL.iter().enumerate().map(|(ix, page)| {
                let current = !searching && ix == self.page;
                let has_matches = shown.iter().any(|row| row.page() == *page);
                h_flex()
                    .id(("settings-page", ix))
                    .aria_label(page.title())
                    .test_support()
                    .relative()
                    .h(ink::scaled(24.))
                    .px(ink::scaled(14.))
                    .cursor_pointer()
                    .text_color(rgb(if current {
                        tones.bright
                    } else if searching && !has_matches {
                        tones.faint
                    } else {
                        tones.quiet
                    }))
                    .when(current, |row| {
                        row.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(ink::scaled(5.))
                                .bottom(ink::scaled(5.))
                                .w(ink::scaled(2.))
                                .rounded(ink::scaled(1.))
                                .bg(theme.blue),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.waiting = None;
                        this.search
                            .update(cx, |search, cx| search.set_value("", window, cx));
                        this.page = ix;
                        this.selected = 0;
                        cx.notify();
                    }))
                    .child(page.title())
            }));

        let mut rows = v_flex()
            .id("settings-rows")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(ink::scaled(4.))
            .pb(ink::scaled(8.));
        // The list's children, headings included, and the selected row's place among them.
        let (mut children, mut selected_child) = (0, None);
        let heading = |id: ElementId, text: SharedString, note: Option<String>| {
            h_flex()
                .id(id)
                .test_support()
                .h(ink::scaled(24.))
                .px(ink::scaled(14.))
                .pt(ink::scaled(6.))
                .gap_2()
                .text_size(ink::scaled(10.5))
                .text_color(rgb(tones.faint))
                .child(text)
                .children(note.map(|note| div().text_color(rgb(tones.separator)).child(note)))
        };
        let mut last_heading: Option<String> = None;
        for (ix, row) in shown.iter().copied().enumerate() {
            let fixed = matches!(row, Row::Fixed(_));
            let group = match row {
                _ if searching => row.page().title(),
                Row::Command(command) => t!(command.place),
                Row::Fixed((group, ..)) => t!(group),
                Row::Setting(_) => String::new(),
            };
            if !group.is_empty() && last_heading.as_ref() != Some(&group) {
                rows = rows.child(heading(
                    ("settings-heading", ix).into(),
                    group.to_uppercase().into(),
                    (fixed && !searching).then(|| t!("settings-fixed")),
                ));
                last_heading = Some(group);
                children += 1;
            }
            let selected = ix == self.selected;
            if selected {
                selected_child = Some(children);
            }
            let lit = selected && in_list;
            // Keys and values in the mono font, dimmer when there's none or they can't be changed.
            let value_text = |text: String, set: bool| {
                div()
                    .flex_none()
                    .font_family(mono.clone())
                    .text_size(theme.mono_font_size)
                    .text_color(match () {
                        _ if lit => rgb(tones.bright).into(),
                        _ if set && !fixed => theme.muted_foreground,
                        _ => rgb(tones.faint).into(),
                    })
                    .child(text)
            };
            let (label, value, changed, aria) = match row {
                Row::Setting(setting) => {
                    let value = store.settings.get(setting);
                    let changed = value != setting.default_value();
                    let shown = setting.show(value);
                    let label = t!(setting.label);
                    let aria = format!("{label}: {shown}");
                    (
                        label,
                        value_text(shown, true).into_any_element(),
                        changed,
                        aria,
                    )
                }
                Row::Command(command) => {
                    let given = store.settings.keys().iter().any(|k| {
                        keys::command(store.settings.key_set(), &k.command)
                            .is_some_and(|a| a.partial_eq(command.action))
                    });
                    let waiting = self
                        .waiting
                        .as_ref()
                        .filter(|w| w.command.action.partial_eq(command.action));
                    let (value, aria) = match waiting {
                        Some(waiting) => {
                            let (prompt, color) = waiting.prompt(cx);
                            let aria = format!("{}: {prompt}", t!(command.label));
                            (div().flex_none().text_color(color).child(prompt), aria)
                        }
                        None => {
                            let keys = keys::keys_shown(command.action, cx);
                            let aria = keys
                                .iter()
                                .map(|k| match &k.lost_to {
                                    Some(winner) => {
                                        format!(
                                            "{} ({})",
                                            k.shown,
                                            t!("settings-key-now", command = winner)
                                        )
                                    }
                                    None => k.shown.clone(),
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            let aria = format!(
                                "{}: {}",
                                t!(command.label),
                                if aria.is_empty() {
                                    t!("settings-no-key")
                                } else {
                                    aria
                                }
                            );
                            let mut value = h_flex().flex_none();
                            if keys.is_empty() {
                                value = value.child(value_text(t!("settings-no-key"), false));
                            }
                            for (n, key) in keys.into_iter().enumerate() {
                                let comma = if n > 0 { ", " } else { "" };
                                value = match key.lost_to {
                                    Some(winner) => value
                                        .child(value_text(comma.into(), true))
                                        .child(value_text(key.shown, false).line_through())
                                        .child(
                                            div()
                                                .pl(ink::scaled(6.))
                                                .text_color(rgb(tones.faint))
                                                .child(t!("settings-key-now", command = winner)),
                                        ),
                                    None => value
                                        .child(value_text(format!("{comma}{}", key.shown), true)),
                                };
                            }
                            (value, aria)
                        }
                    };
                    (t!(command.label), value.into_any_element(), given, aria)
                }
                Row::Fixed((_, label, fixed)) => {
                    let keys = fixed.shown(cx);
                    let label = t!(label);
                    let aria = format!("{label}: {keys}");
                    (
                        label,
                        value_text(keys, true).into_any_element(),
                        false,
                        aria,
                    )
                }
            };
            let id = match row {
                Row::Setting(_) => ("setting", ix),
                Row::Command(_) => ("key", ix),
                Row::Fixed(_) => ("fixed", ix),
            };
            rows = rows.child(
                h_flex()
                    .id(id)
                    .aria_label(aria)
                    .test_support()
                    .relative()
                    .flex_none()
                    .h(ink::scaled(24.))
                    .px(ink::scaled(14.))
                    .gap_2()
                    .when(selected, |row| {
                        row.child(div().absolute().inset_0().bg(rgb(if in_list {
                            tones.cursor
                        } else {
                            tones.cursor_inactive
                        })))
                        .when(in_list, |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(ink::scaled(4.))
                                    .bottom(ink::scaled(4.))
                                    .w(ink::scaled(2.))
                                    .rounded(ink::scaled(1.))
                                    .bg(theme.blue),
                            )
                        })
                    })
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        this.waiting = None;
                        this.selected = ix;
                        this.list.focus(window, cx);
                        this.step(ev.modifiers().shift, cx);
                    }))
                    .child(
                        div()
                            .w(ink::scaled(8.))
                            .text_color(theme.blue)
                            .child(if changed { "•" } else { "" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(match () {
                                _ if lit => tones.bright,
                                _ if fixed => tones.quiet,
                                _ => tones.file,
                            }))
                            .child(label),
                    )
                    .child(value),
            );
            children += 1;
        }
        if shown.is_empty() {
            rows = rows.child(
                div()
                    .px(ink::scaled(22.))
                    .pt(ink::scaled(6.))
                    .text_color(rgb(tones.faint))
                    .child(t!("settings-none-match")),
            );
        }
        if !searching && Page::ALL[self.page] == Page::Find {
            // The skip list has no row: the screen doesn't edit lists.
            let note = t!("settings-skip-note");
            rows = rows.child(
                div()
                    .id("find-skip-note")
                    .aria_label(note.clone())
                    .px(ink::scaled(22.))
                    .pt(ink::scaled(6.))
                    .text_color(rgb(tones.faint))
                    .child(note)
                    .test_support(),
            );
        }
        if selected_child != self.scrolled_to {
            if let Some(child) = selected_child {
                self.scroll.scroll_to_item(child);
            }
            self.scrolled_to = selected_child;
        }

        // The screen's parts keep to a column in the middle of a wide window.
        let room = content_width(window) - margin(window) * 2. - ink::scaled_px(COLUMN, window);
        let side = (room / 2.).max(ink::scaled_px(8., window));
        v_flex()
            .id("settings")
            .test_support()
            .size_full()
            .map(|screen| ink::framed(screen, true, cx))
            .px(side)
            .text_size(ink::scaled(12.))
            .on_action(cx.listener(Self::close))
            .child(
                ink::on_top_line()
                    .id("settings-title")
                    .test_support()
                    .child(
                        ink::legend(cx)
                            .text_color(theme.blue)
                            .child(t!("settings-title")),
                    )
                    .child(div().flex_1())
                    .child(
                        ink::legend(cx)
                            .flex_none()
                            .child(ink::hints(&t!("settings-close-hint"), cx)),
                    ),
            )
            .child(
                div()
                    .id("settings-search")
                    .test_support()
                    .flex_none()
                    .px(ink::scaled(8.))
                    .pb(ink::scaled(6.))
                    .key_context(SEARCH)
                    .on_action(cx.listener(Self::enter_list))
                    // A one-line field does nothing with Down, so it moves into the list.
                    .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                        this.enter_list(&IntoList, window, cx);
                        cx.stop_propagation();
                    }))
                    .child(ink::field(&self.search, cx)),
            )
            .children(warning.map(|warning| {
                div()
                    .id("settings-warning")
                    .aria_label(warning.clone())
                    .test_support()
                    .flex_none()
                    .px(ink::scaled(14.))
                    .pb(ink::scaled(6.))
                    .text_color(theme.danger)
                    .child(warning)
            }))
            .child(
                h_flex().flex_1().min_h_0().child(sidebar).child(
                    div()
                        .id("settings-list")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .key_context(LIST)
                        .track_focus(&self.list)
                        .on_action(cx.listener(Self::up))
                        .on_action(cx.listener(Self::down))
                        .on_action(cx.listener(Self::first))
                        .on_action(cx.listener(Self::last))
                        .on_action(cx.listener(Self::back_to_search))
                        // Esc clears a search first; the vim keys' q closes at once.
                        .on_action(cx.listener(|_, _: &LeaveSettings, _, cx| cx.emit(Closed)))
                        .on_action(cx.listener(|this, _: &Flip, _, cx| this.flip(false, cx)))
                        .on_action(cx.listener(|this, _: &AddKey, _, cx| this.flip(true, cx)))
                        .on_action(cx.listener(|this, _: &StepBack, _, cx| {
                            this.change(|s, v| s.next(v, true), cx)
                        }))
                        .on_action(cx.listener(|this, _: &StepForward, _, cx| {
                            this.change(|s, v| s.next(v, false), cx)
                        }))
                        .on_action(cx.listener(|this, _: &Reset, _, cx| this.reset(cx)))
                        .on_action(cx.listener(|this, _: &NextPage, _, cx| this.page_by(1, cx)))
                        .on_action(
                            cx.listener(|this, _: &PreviousPage, _, cx| this.page_by(-1, cx)),
                        )
                        .on_key_down(cx.listener(Self::on_list_key))
                        .child(rows),
                ),
            )
            .child(
                h_flex()
                    .id("settings-footer")
                    .test_support()
                    .flex_none()
                    .h(ink::scaled(28.))
                    .px(ink::scaled(14.))
                    .gap_2()
                    .text_size(ink::scaled(12.))
                    .text_color(rgb(tones.quiet))
                    .child(
                        div()
                            .id("settings-file")
                            .aria_label(file.clone())
                            .test_support()
                            .child(file),
                    )
                    .child(div().text_color(rgb(tones.separator)).child("·"))
                    .child(
                        div()
                            .id("open-settings-file")
                            .cursor_pointer()
                            .hover(|d| d.text_color(rgb(tones.file)))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(OpenSettingsFile.boxed_clone(), cx)
                            })
                            .child(t!("settings-open-file")),
                    )
                    .child(div().flex_1())
                    .children(hint.map(|hint| {
                        div()
                            .id("settings-hint")
                            .aria_label(hint.clone())
                            .test_support()
                            .child(ink::hints(&hint, cx))
                    })),
            )
    }
}

/// Whether `query` finds what's labelled `label` and run by `keys`: each
/// word typed starts a word of the label, or what's typed starts one of the
/// keys. Letters spread over the label, as the palette takes them, find too
/// much: "font" would find "Folders on top".
fn found_by(query: &str, label: &str, keys: &[String]) -> bool {
    let query = query.to_lowercase();
    let label = label.to_lowercase();
    let in_label = query
        .split_whitespace()
        .all(|typed| label.split_whitespace().any(|word| word.starts_with(typed)));
    in_label
        || keys
            .iter()
            .flat_map(|k| k.split(", "))
            .any(|k| k.to_lowercase().starts_with(&query))
}

/// `key`, in GPUI's spelling, as spud shows it.
fn shown_key(key: &str, cx: &App) -> String {
    key.split(' ')
        .map(|stroke| {
            Keystroke::parse_with_os(stroke, cx.platform_info().os)
                .map(|k| keys::show(&k))
                .unwrap_or_else(|_| stroke.into())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `path` with the home folder written as `~`.
fn tildes(path: &std::path::Path) -> String {
    match std::env::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Into::into)) {
        Some(rest) => {
            let rest: std::path::PathBuf = rest;
            format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
        }
        None => path.display().to_string(),
    }
}
