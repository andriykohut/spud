//! The settings screen, over the whole window: every setting in
//! `spud_core`'s table, a page at a time or, with something typed in the
//! search, every match grouped by page. It opens in the search; Down moves
//! into the list of settings, where the keys change the selected one. Each
//! change goes through [`Store::set`], so it applies at once and lands in
//! the settings file.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, h_flex,
        input::{Input, InputEvent, InputState, MoveDown},
        v_flex,
    },
    *,
};
use spud_core::settings::{self as core, Page, Setting};

use crate::{palette, settings::Store, theme as ink};

actions!(
    settings_screen,
    [
        OpenSettings,
        OpenSettingsFile,
        CloseSettings,
        IntoList,
        Up,
        Down,
        Flip,
        StepBack,
        StepForward,
        Reset,
        NextPage,
        PreviousPage
    ]
);

/// The search field and the list of settings, each with its own keys.
const SEARCH: &str = "SettingsSearch";
const LIST: &str = "SettingsList";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", IntoList, Some(SEARCH)),
        KeyBinding::new("escape", CloseSettings, Some(SEARCH)),
        KeyBinding::new("up", Up, Some(LIST)),
        KeyBinding::new("down", Down, Some(LIST)),
        KeyBinding::new("space", Flip, Some(LIST)),
        KeyBinding::new("enter", Flip, Some(LIST)),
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

pub struct SettingsScreen {
    search: Entity<InputState>,
    list: FocusHandle,
    /// The page shown while nothing is typed, by its place in [`Page::ALL`].
    page: usize,
    /// The selected setting, by its place among those shown.
    selected: usize,
}

impl SettingsScreen {
    /// The screen on its first page, with the focus in the search.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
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
        }
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_owned()
    }

    /// The settings shown, in order: the page's, or with something typed,
    /// every match, page by page.
    fn shown(&self, cx: &App) -> Vec<&'static Setting> {
        let query = self.query(cx);
        if query.is_empty() {
            let page = Page::ALL[self.page];
            return core::ALL.into_iter().filter(|s| s.page == page).collect();
        }
        // Each extra word on its own: letters in order across a run of words find too much.
        let found = |s: &&Setting| {
            [s.label, s.page.title()]
                .into_iter()
                .chain(s.words.split_whitespace())
                .any(|text| palette::score(&query, text).is_some())
        };
        Page::ALL
            .iter()
            .flat_map(|page| core::ALL.into_iter().filter(move |s| s.page == *page))
            .filter(found)
            .collect()
    }

    fn selected(&self, cx: &App) -> Option<&'static Setting> {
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
        let Some(setting) = self.selected(cx) else {
            return;
        };
        let value = change(setting, Store::get(cx).get(setting));
        Store::set(setting, value, cx);
        cx.notify();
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
            .unwrap_or_else(|| "no place for a settings file".into());
        let warning = store
            .broken
            .as_ref()
            .map(|why| {
                format!("{why}. Changes made here aren't saved, and fixing the file replaces them")
            })
            .or_else(|| store.problems.first().cloned());

        let sidebar = v_flex()
            .flex_none()
            .w(ink::scaled(160.))
            .pt(ink::scaled(4.))
            .children(Page::ALL.iter().enumerate().map(|(ix, page)| {
                let current = !searching && ix == self.page;
                let has_matches = shown.iter().any(|s| s.page == *page);
                h_flex()
                    .id(("settings-page", ix))
                    .relative()
                    .h(ink::scaled(24.))
                    .px(ink::scaled(14.))
                    .cursor_pointer()
                    .text_color(rgb(if current {
                        ink::BRIGHT
                    } else if searching && !has_matches {
                        ink::FAINT
                    } else {
                        ink::QUIET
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
                        this.search
                            .update(cx, |search, cx| search.set_value("", window, cx));
                        this.page = ix;
                        this.selected = 0;
                        cx.notify();
                    }))
                    .child(page.title())
            }));

        let mut rows = v_flex().flex_1().min_w_0().pt(ink::scaled(4.));
        let mut heading = None;
        for (ix, setting) in shown.iter().copied().enumerate() {
            if searching && heading != Some(setting.page) {
                heading = Some(setting.page);
                rows = rows.child(
                    div()
                        .id(("settings-heading", ix))
                        .test_support()
                        .h(ink::scaled(24.))
                        .px(ink::scaled(14.))
                        .pt(ink::scaled(6.))
                        .text_size(ink::scaled(10.5))
                        .text_color(rgb(ink::FAINT))
                        .child(setting.page.title().to_uppercase()),
                );
            }
            let value = store.settings.get(setting);
            let changed = value != setting.default_value();
            let selected = ix == self.selected;
            let lit = selected && in_list;
            rows = rows.child(
                h_flex()
                    .id(("setting", ix))
                    .aria_label(format!("{}: {}", setting.label, setting.show(value)))
                    .test_support()
                    .relative()
                    .h(ink::scaled(24.))
                    .px(ink::scaled(14.))
                    .gap_2()
                    .when(selected, |row| {
                        row.child(div().absolute().inset_0().bg(rgb(if in_list {
                            ink::CURSOR
                        } else {
                            ink::CURSOR_INACTIVE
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
                        this.selected = ix;
                        this.list.focus(window, cx);
                        let back = ev.modifiers().shift;
                        this.change(|s, v| s.next(v, back), cx);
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
                            .text_color(rgb(if lit { ink::BRIGHT } else { ink::FILE }))
                            .child(setting.label),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(mono.clone())
                            .text_size(theme.mono_font_size)
                            .text_color(if lit {
                                rgb(ink::BRIGHT).into()
                            } else {
                                theme.muted_foreground
                            })
                            .child(setting.show(value)),
                    ),
            );
        }
        if shown.is_empty() {
            rows = rows.child(
                div()
                    .px(ink::scaled(22.))
                    .pt(ink::scaled(6.))
                    .text_color(rgb(ink::FAINT))
                    .child("No settings match"),
            );
        }

        v_flex()
            .id("settings")
            .test_support()
            .size_full()
            .rounded_t(ink::scaled(6.))
            .bg(rgb(ink::PANE))
            .text_size(ink::scaled(13.))
            .on_action(cx.listener(Self::close))
            .child(
                h_flex()
                    .id("settings-title")
                    .test_support()
                    .flex_none()
                    .h(ink::scaled(32.))
                    .px(ink::scaled(14.))
                    .text_size(ink::scaled(11.))
                    .text_color(rgb(ink::FAINT))
                    .child(div().flex_1().child("SETTINGS"))
                    .child("Esc"),
            )
            .child(
                div()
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
                    .child(Input::new(&self.search).small()),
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
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(sidebar)
                    .child(
                        div()
                            .id("settings-list")
                            .flex_1()
                            .min_w_0()
                            .key_context(LIST)
                            .track_focus(&self.list)
                            .on_action(cx.listener(Self::up))
                            .on_action(cx.listener(Self::down))
                            .on_action(cx.listener(|this, _: &Flip, _, cx| {
                                this.change(|s, v| s.next(v, false), cx)
                            }))
                            .on_action(cx.listener(|this, _: &StepBack, _, cx| {
                                this.change(|s, v| s.next(v, true), cx)
                            }))
                            .on_action(cx.listener(|this, _: &StepForward, _, cx| {
                                this.change(|s, v| s.next(v, false), cx)
                            }))
                            .on_action(cx.listener(|this, _: &Reset, _, cx| {
                                this.change(|s, _| s.default_value(), cx)
                            }))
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
                    .text_color(rgb(ink::QUIET))
                    .child(
                        div()
                            .id("settings-file")
                            .aria_label(file.clone())
                            .test_support()
                            .child(file),
                    )
                    .child(div().text_color(rgb(ink::SEPARATOR)).child("·"))
                    .child(
                        div()
                            .id("open-settings-file")
                            .cursor_pointer()
                            .hover(|d| d.text_color(rgb(ink::FILE)))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(OpenSettingsFile.boxed_clone(), cx)
                            })
                            .child("open in editor"),
                    ),
            )
    }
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
