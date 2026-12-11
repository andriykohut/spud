//! What the user can change and the file that holds it. Every setting is
//! declared once in [`ALL`]: its key in the file, its label and page on the
//! settings screen, its kind and default. Loading, writing, the screen and
//! its search all work from that table, so a new setting is one entry there
//! plus whatever reads it.
//!
//! The file is TOML, one table per page (`[files]`), and holds only the
//! settings that differ from their defaults. Writes edit it in place, so the
//! user's comments and layout survive. Two tables hold no settings: `[keys]`
//! gives commands their own keys, and `[bookmarks]` lists the folders kept
//! to go to, one `name = "path"` line each, in the order they're listed.
//! `[find]` also holds `skip`, the finder's own lines to leave out, which the
//! screen doesn't show.

use std::{
    collections::HashMap,
    fmt,
    path::{MAIN_SEPARATOR, Path, PathBuf},
};

use ignore::gitignore::GitignoreBuilder;
use toml_edit::{DocumentMut, Item};

use crate::{
    find::Skip,
    i18n::{self, Language},
    scheme, t,
};

/// A group of settings, shown as one page of the settings screen and
/// written as one table of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Files,
    Look,
    Find,
    /// The commands' keys; it holds no settings of its own.
    Keys,
}

impl Page {
    pub const ALL: [Page; 5] = [
        Page::General,
        Page::Files,
        Page::Look,
        Page::Find,
        Page::Keys,
    ];

    /// The page's name on the screen.
    pub fn title(self) -> String {
        self.title_in(i18n::language())
    }

    /// The page's name in `language`.
    pub fn title_in(self, language: Language) -> String {
        let id = match self {
            Page::General => "page-general",
            Page::Files => "page-files",
            Page::Look => "page-look",
            Page::Find => "page-find",
            Page::Keys => "page-keys",
        };
        i18n::text(language, id, None)
    }

    /// The page's table in the file.
    pub fn table(self) -> &'static str {
        match self {
            Page::General => "general",
            Page::Files => "files",
            Page::Look => "look",
            Page::Find => "find",
            Page::Keys => KEYS,
        }
    }
}

/// What values a setting takes.
#[derive(Debug)]
pub enum Kind {
    /// On or off.
    Switch { default: bool },
    /// One of `options`, each its value in the file and the message naming it on the screen.
    Choice {
        options: &'static [(&'static str, &'static str)],
        default: usize,
    },
    /// A whole number from `min` to `max`.
    Number { min: i64, max: i64, default: i64 },
    /// A font, by its family's name.
    Font { default: &'static str },
}

/// One setting.
#[derive(Debug)]
pub struct Setting {
    /// Its key within its page's table.
    pub key: &'static str,
    pub page: Page,
    /// The message naming it on the screen; the message's `words` attribute
    /// holds more words the screen's search finds it by.
    pub label: &'static str,
    pub kind: Kind,
}

pub const REOPEN: Setting = Setting {
    key: "reopen",
    page: Page::General,
    label: "setting-reopen",
    kind: Kind::Switch { default: true },
};

/// Which keys spud answers to: its own, or a set that works like LazyVim.
pub const KEY_SET: Setting = Setting {
    key: "keys",
    page: Page::General,
    label: "setting-keys",
    kind: Kind::Choice {
        options: &[
            ("default", "setting-keys-default"),
            ("vim", "setting-keys-vim"),
        ],
        default: 0,
    },
};

/// Whether spud asks GitHub for its latest release at launch and every day.
pub const CHECK_UPDATES: Setting = Setting {
    key: "check_updates",
    page: Page::General,
    label: "setting-check-updates",
    kind: Kind::Switch { default: true },
};

/// Whether Windows and Linux draw the menu bar in the window. The Mac's is
/// the system's, which always shows.
pub const MENU_BAR: Setting = Setting {
    key: "menu_bar",
    page: Page::General,
    label: "setting-menu-bar",
    kind: Kind::Switch { default: true },
};

/// The language spud speaks: the OS's, or one picked here.
pub const LANGUAGE: Setting = Setting {
    key: "language",
    page: Page::General,
    label: "setting-language",
    kind: Kind::Choice {
        options: &[
            ("system", "setting-language-system"),
            ("en", "language-en"),
            ("uk", "language-uk"),
        ],
        default: 0,
    },
};
pub const SHOW_HIDDEN: Setting = Setting {
    key: "show_hidden",
    page: Page::Files,
    label: "setting-show-hidden",
    kind: Kind::Switch { default: false },
};

pub const FOLDERS_ON_TOP: Setting = Setting {
    key: "folders_on_top",
    page: Page::Files,
    label: "setting-folders-on-top",
    kind: Kind::Switch { default: true },
};

pub const DEFAULT_SORT: Setting = Setting {
    key: "default_sort",
    page: Page::Files,
    label: "setting-default-sort",
    kind: Kind::Choice {
        options: &[
            ("name", "setting-default-sort-name"),
            ("name-reversed", "setting-default-sort-name-reversed"),
            ("size", "setting-default-sort-size"),
            ("size-reversed", "setting-default-sort-size-reversed"),
            ("modified", "setting-default-sort-modified"),
            (
                "modified-reversed",
                "setting-default-sort-modified-reversed",
            ),
        ],
        default: 0,
    },
};

/// Whether each pane can hold several folders as tabs.
pub const TABS: Setting = Setting {
    key: "tabs",
    page: Page::Files,
    label: "setting-tabs",
    kind: Kind::Switch { default: true },
};

/// The font spud comes with, which both font settings start at.
pub const BUNDLED_FONT: &str = "JetBrains Mono NL";

/// What names, labels and menus are drawn in.
pub const FONT: Setting = Setting {
    key: "font",
    page: Page::Look,
    label: "setting-font",
    kind: Kind::Font {
        default: BUNDLED_FONT,
    },
};

/// What sizes, dates, the status line, key hints and code are drawn in.
pub const MONO_FONT: Setting = Setting {
    key: "mono_font",
    page: Page::Look,
    label: "setting-mono-font",
    kind: Kind::Font {
        default: BUNDLED_FONT,
    },
};

/// The size of spud's text in pixels; everything spud draws scales with it.
pub const TEXT_SIZE: Setting = Setting {
    key: "text_size",
    page: Page::Look,
    label: "setting-text-size",
    kind: Kind::Number {
        min: 10,
        max: 20,
        default: 12,
    },
};

/// The colours spud is drawn in.
pub const SCHEME: Setting = Setting {
    key: "scheme",
    page: Page::Look,
    label: "setting-scheme",
    kind: Kind::Choice {
        options: &scheme::OPTIONS,
        default: 0,
    },
};

/// Whether the file list draws an icon for each item's kind before its name.
pub const ICONS: Setting = Setting {
    key: "icons",
    page: Page::Look,
    label: "setting-icons",
    kind: Kind::Switch { default: true },
};

/// Whether the file list draws each name in the colour of its kind.
pub const COLOUR_BY_KIND: Setting = Setting {
    key: "colour_by_kind",
    page: Page::Look,
    label: "setting-colour-by-kind",
    kind: Kind::Switch { default: false },
};

/// Whether quick preview numbers the lines of text and code.
pub const LINE_NUMBERS: Setting = Setting {
    key: "line_numbers",
    page: Page::Look,
    label: "setting-line-numbers",
    kind: Kind::Switch { default: true },
};

/// Whether the finder leaves out what `.gitignore` files skip.
pub const USE_GITIGNORE: Setting = Setting {
    key: "use_gitignore",
    page: Page::Find,
    label: "setting-use-gitignore",
    kind: Kind::Switch { default: true },
};

/// The key in `[find]` for the finder's own lines to leave out.
pub const SKIP: &str = "skip";

/// What the finder leaves out when the file has no `find.skip`.
pub const DEFAULT_SKIP: [&str; 4] = [".git", ".hg", ".svn", "node_modules"];

/// Every setting, in the order the screen lists them within a page.
pub const ALL: [&Setting; 17] = [
    &REOPEN,
    &KEY_SET,
    &CHECK_UPDATES,
    &MENU_BAR,
    &LANGUAGE,
    &SHOW_HIDDEN,
    &FOLDERS_ON_TOP,
    &DEFAULT_SORT,
    &TABS,
    &FONT,
    &MONO_FONT,
    &TEXT_SIZE,
    &SCHEME,
    &ICONS,
    &COLOUR_BY_KIND,
    &LINE_NUMBERS,
    &USE_GITIGNORE,
];

/// A setting's value: a switch's state, the index of a choice's option, a
/// number or a font's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Switch(bool),
    Choice(usize),
    Number(i64),
    Font(String),
}

impl Setting {
    /// The setting's full name, as messages name it: `files.folders_on_top`.
    pub fn name(&self) -> String {
        format!("{}.{}", self.page.table(), self.key)
    }

    pub fn default_value(&self) -> Value {
        match self.kind {
            Kind::Switch { default } => Value::Switch(default),
            Kind::Choice { default, .. } => Value::Choice(default),
            Kind::Number { default, .. } => Value::Number(default),
            Kind::Font { default } => Value::Font(default.into()),
        }
    }

    /// How the screen shows `value`: `on`, `off`, the option's label, the
    /// number or the font's name.
    pub fn show(&self, value: Value) -> String {
        match (&self.kind, value) {
            (_, Value::Switch(on)) => t!(if on { "setting-on" } else { "setting-off" }),
            (Kind::Choice { options, .. }, Value::Choice(ix)) => t!(options[ix].1),
            (_, Value::Number(n)) => n.to_string(),
            (_, Value::Font(name)) => name,
            (_, Value::Choice(_)) => String::new(),
        }
    }

    /// The value after Space or a step: a switch flipped, a choice's next
    /// option (the previous one when `back`), wrapping around, or a number
    /// one up (down when `back`), stopping at its ends. A font stays: it's
    /// picked from a list.
    pub fn next(&self, value: Value, back: bool) -> Value {
        match (&self.kind, value) {
            (_, Value::Switch(on)) => Value::Switch(!on),
            (Kind::Choice { options, .. }, Value::Choice(ix)) => {
                let n = options.len();
                Value::Choice(if back { (ix + n - 1) % n } else { (ix + 1) % n })
            }
            (Kind::Number { min, max, .. }, Value::Number(n)) => {
                Value::Number(if back { n - 1 } else { n + 1 }.clamp(*min, *max))
            }
            (Kind::Font { .. }, font) => font,
            _ => self.default_value(),
        }
    }

    /// The value `item` gives the setting, or what values it takes; a font
    /// is one that `installed` says is there.
    fn read(&self, item: &Item, installed: &dyn Fn(&str) -> bool) -> Result<Value, String> {
        match &self.kind {
            Kind::Switch { .. } => item
                .as_bool()
                .map(Value::Switch)
                .ok_or_else(|| t!("setting-is-switch", name = self.name())),
            Kind::Choice { options, .. } => item
                .as_str()
                .and_then(|text| options.iter().position(|(value, _)| *value == text))
                .map(Value::Choice)
                .ok_or_else(|| {
                    let values: Vec<&str> = options.iter().map(|(value, _)| *value).collect();
                    t!(
                        "setting-is-choice",
                        name = self.name(),
                        values = values.join(", ")
                    )
                }),
            Kind::Number { min, max, .. } => item
                .as_integer()
                .filter(|n| (min..=max).contains(&n))
                .map(Value::Number)
                .ok_or_else(|| {
                    t!(
                        "setting-is-number",
                        name = self.name(),
                        min = *min,
                        max = *max
                    )
                }),
            Kind::Font { .. } => match item.as_str() {
                Some(name) if installed(name) => Ok(Value::Font(name.into())),
                Some(font) => Err(t!("setting-font-missing", name = self.name(), font = font)),
                None => Err(t!("setting-is-font", name = self.name())),
            },
        }
    }

    /// `value` as the file writes it.
    fn item(&self, value: Value) -> Item {
        match (&self.kind, value) {
            (Kind::Choice { options, .. }, Value::Choice(ix)) => toml_edit::value(options[ix].0),
            (_, Value::Switch(on)) => toml_edit::value(on),
            (_, Value::Number(n)) => toml_edit::value(n),
            (_, Value::Font(name)) => toml_edit::value(name),
            (_, Value::Choice(_)) => toml_edit::value(false),
        }
    }
}

/// A problem with the settings file: where it is and what's wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let line = t!(
            "setting-problem-line",
            line = self.line,
            message = self.message.as_str()
        );
        f.write_str(&line)
    }
}

/// The table of the settings file that gives commands their own keys in
/// the default set.
pub const KEYS: &str = "keys";

/// The table of the settings file that gives commands their own keys in
/// the vim set.
pub const VIM_KEYS: &str = "vim_keys";

/// A set of keys spud can answer to, as [`KEY_SET`] picks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySet {
    Default,
    Vim,
}

impl KeySet {
    /// The settings file's table of the commands' own keys in this set.
    pub fn table(self) -> &'static str {
        match self {
            KeySet::Default => KEYS,
            KeySet::Vim => VIM_KEYS,
        }
    }
}

/// The keys the settings file gives a command, which replace its default ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandKeys {
    /// The command's name, as in `rename = "F2"`; whether spud has such a
    /// command is for the app to say.
    pub command: String,
    /// In GPUI's spelling (see [`crate::keys::gpui`]); none for a command
    /// given no key.
    pub keys: Vec<String>,
    /// The same keys as the file writes them, such as "Mod+D", which can
    /// mean another key on another OS.
    pub written: Vec<String>,
    /// Where it's given, counted from 1.
    pub line: usize,
}

/// The table of the settings file that lists bookmarks.
pub const BOOKMARKS: &str = "bookmarks";

/// A folder kept to go to, by the name it's listed under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub name: String,
    pub path: PathBuf,
}

/// The value of every setting.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    /// The values that differ from their defaults, by [`Setting::name`].
    values: HashMap<String, Value>,
    /// The commands given their own keys in the default set, in the file's order.
    keys: Vec<CommandKeys>,
    /// The same for the vim set.
    vim_keys: Vec<CommandKeys>,
    /// In the file's order.
    bookmarks: Vec<Bookmark>,
    /// The file's `find.skip` lines; `None` without it.
    skip: Option<Vec<String>>,
}

impl Settings {
    /// The commands the file gives their own keys in the set that's on,
    /// in the file's order.
    pub fn keys(&self) -> &[CommandKeys] {
        self.keys_in(self.key_set())
    }

    /// The commands the file gives their own keys in `set`, in the file's order.
    pub fn keys_in(&self, set: KeySet) -> &[CommandKeys] {
        match set {
            KeySet::Default => &self.keys,
            KeySet::Vim => &self.vim_keys,
        }
    }

    /// The set of keys that's on.
    pub fn key_set(&self) -> KeySet {
        match self.choice(&KEY_SET) {
            "vim" => KeySet::Vim,
            _ => KeySet::Default,
        }
    }

    /// The bookmarks, in the file's order.
    pub fn bookmarks(&self) -> &[Bookmark] {
        &self.bookmarks
    }

    /// What the finder leaves out: what `.gitignore` files skip while
    /// [`USE_GITIGNORE`] is on, hidden items while [`SHOW_HIDDEN`] is off,
    /// and the file's `find.skip` lines, or [`DEFAULT_SKIP`] without them.
    pub fn find_skip(&self) -> Skip {
        Skip {
            gitignore: self.switch(&USE_GITIGNORE),
            hidden: !self.switch(&SHOW_HIDDEN),
            patterns: self
                .skip
                .clone()
                .unwrap_or_else(|| DEFAULT_SKIP.iter().map(|line| line.to_string()).collect()),
        }
    }

    /// The bookmark on `dir`, under whatever name, comparing names as the OS
    /// does: whatever the case of their letters on Windows and macOS.
    pub fn bookmarked(&self, dir: &Path) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|b| same_folder(&b.path, dir))
    }

    /// `name`, or the first of "`name` 2", "`name` 3", ... that no bookmark has.
    pub fn free_bookmark_name(&self, name: &str) -> String {
        let taken = |name: &str| self.bookmarks.iter().any(|b| b.name == name);
        (1..)
            .map(|n| match n {
                1 => name.to_owned(),
                n => format!("{name} {n}"),
            })
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// Lists `dir` as bookmark `name` after the others, or with `None`
    /// takes bookmark `name` out, as a `[bookmarks]` line would.
    pub fn set_bookmark(&mut self, name: &str, dir: Option<&Path>) {
        self.bookmarks.retain(|b| b.name != name);
        if let Some(dir) = dir {
            self.bookmarks.push(Bookmark {
                name: name.into(),
                path: dir.into(),
            });
        }
    }

    pub fn get(&self, setting: &Setting) -> Value {
        self.values
            .get(&setting.name())
            .cloned()
            .unwrap_or_else(|| setting.default_value())
    }

    /// A switch's state; `false` for a setting that isn't a switch.
    pub fn switch(&self, setting: &Setting) -> bool {
        matches!(self.get(setting), Value::Switch(true))
    }

    /// A choice's value as the file writes it; empty for a setting that isn't a choice.
    pub fn choice(&self, setting: &Setting) -> &'static str {
        match (&setting.kind, self.get(setting)) {
            (Kind::Choice { options, .. }, Value::Choice(ix)) => options[ix].0,
            _ => "",
        }
    }

    /// A number's value; 0 for a setting that isn't a number.
    pub fn number(&self, setting: &Setting) -> i64 {
        match self.get(setting) {
            Value::Number(n) => n,
            _ => 0,
        }
    }

    /// A font's name; empty for a setting that isn't a font.
    pub fn font(&self, setting: &Setting) -> String {
        match self.get(setting) {
            Value::Font(name) => name,
            _ => String::new(),
        }
    }

    pub fn set(&mut self, setting: &Setting, value: Value) {
        if value == setting.default_value() {
            self.values.remove(&setting.name());
        } else {
            self.values.insert(setting.name(), value);
        }
    }

    /// Gives `command` the keys `written` as the file writes them, as a
    /// line in the table of the set that's on would, or with `None` takes
    /// its line out so its default keys apply. A key that can't be read is
    /// left out.
    pub fn set_keys(&mut self, command: &str, written: Option<&[String]>) {
        let own = match self.key_set() {
            KeySet::Default => &mut self.keys,
            KeySet::Vim => &mut self.vim_keys,
        };
        let at = own.iter().position(|k| k.command == command);
        let Some(written) = written else {
            if let Some(at) = at {
                own.remove(at);
            }
            return;
        };
        let written: Vec<String> = written
            .iter()
            .filter(|key| crate::keys::gpui(key).is_ok())
            .cloned()
            .collect();
        let keys = written
            .iter()
            .filter_map(|key| crate::keys::gpui(key).ok())
            .collect();
        match at {
            Some(at) => {
                own[at].keys = keys;
                own[at].written = written;
            }
            None => own.push(CommandKeys {
                command: command.into(),
                keys,
                written,
                line: 0,
            }),
        }
    }

    /// Reads the settings file's `text`. Settings it doesn't mention take
    /// their defaults. A value that isn't one the setting takes, or a key
    /// that isn't a setting, is a problem: that setting keeps its value in
    /// `previous` and the rest still apply. A bookmark that isn't a full
    /// folder path is a problem too, and isn't listed; so is a `find.skip`
    /// line that isn't a pattern, and the other lines still apply. A font's
    /// name is one the setting takes when `installed` says so.
    ///
    /// # Errors
    ///
    /// When `text` isn't TOML, with where; then nothing in it applies.
    pub fn load(
        text: &str,
        previous: &Settings,
        installed: &dyn Fn(&str) -> bool,
    ) -> Result<(Settings, Vec<Problem>), Problem> {
        let doc = toml_edit::Document::parse(text).map_err(|e| problem(text, e))?;
        let mut settings = Settings::default();
        let mut problems = Vec::new();
        let line =
            |span: Option<std::ops::Range<usize>>| line_at(text, span.map_or(0, |s| s.start));
        for (table_name, item) in doc.iter() {
            let Some(table) = item.as_table_like() else {
                let span = doc.as_table().key(table_name).and_then(|k| k.span());
                problems.push(Problem {
                    line: line(span),
                    message: t!("setting-unknown", name = table_name),
                });
                continue;
            };
            if let Some(set) = [KeySet::Default, KeySet::Vim]
                .into_iter()
                .find(|set| set.table() == table_name)
            {
                let (own, kept) = match set {
                    KeySet::Default => (&mut settings.keys, &previous.keys),
                    KeySet::Vim => (&mut settings.vim_keys, &previous.vim_keys),
                };
                for (command, item) in table.iter() {
                    let line = line(
                        table
                            .key(command)
                            .and_then(|k| k.span())
                            .or_else(|| item.span()),
                    );
                    match read_keys(table_name, command, item) {
                        Ok((keys, written)) => own.push(CommandKeys {
                            command: command.into(),
                            keys,
                            written,
                            line,
                        }),
                        Err(message) => {
                            problems.push(Problem { line, message });
                            own.extend(kept.iter().find(|k| k.command == command).cloned());
                        }
                    }
                }
                continue;
            }
            if table_name == BOOKMARKS {
                for (name, item) in table.iter() {
                    let line = line(
                        table
                            .key(name)
                            .and_then(|k| k.span())
                            .or_else(|| item.span()),
                    );
                    match read_bookmark(name, item) {
                        Ok(path) => settings.bookmarks.push(Bookmark {
                            name: name.into(),
                            path,
                        }),
                        Err(message) => problems.push(Problem { line, message }),
                    }
                }
                continue;
            }
            for (key, item) in table.iter() {
                let line = line(
                    table
                        .key(key)
                        .and_then(|k| k.span())
                        .or_else(|| item.span()),
                );
                if table_name == Page::Find.table() && key == SKIP {
                    let lines = item.as_array().filter(|a| a.iter().all(|v| v.is_str()));
                    let Some(lines) = lines else {
                        problems.push(Problem {
                            line,
                            message: t!("setting-skip-list", name = format!("find.{SKIP}")),
                        });
                        settings.skip.clone_from(&previous.skip);
                        continue;
                    };
                    let mut kept = Vec::new();
                    for value in lines {
                        let pattern = value.as_str().unwrap_or_default();
                        if GitignoreBuilder::new("").add_line(None, pattern).is_ok() {
                            kept.push(pattern.to_string());
                        } else {
                            problems.push(Problem {
                                line: line_at(text, value.span().map_or(0, |s| s.start)),
                                message: t!(
                                    "setting-skip-pattern",
                                    name = format!("find.{SKIP}"),
                                    pattern = pattern
                                ),
                            });
                        }
                    }
                    settings.skip = Some(kept);
                    continue;
                }
                let found = ALL
                    .iter()
                    .find(|s| s.page.table() == table_name && s.key == key);
                let Some(setting) = found else {
                    problems.push(Problem {
                        line,
                        message: t!("setting-unknown", name = format!("{table_name}.{key}")),
                    });
                    continue;
                };
                match setting.read(item, installed) {
                    Ok(value) => settings.set(setting, value),
                    Err(message) => {
                        problems.push(Problem { line, message });
                        settings.set(setting, previous.get(setting));
                    }
                }
            }
        }
        Ok((settings, problems))
    }
}

/// The keys `item` gives `command` in the settings file's table `table`,
/// in GPUI's spelling and as written.
fn read_keys(
    table: &str,
    command: &str,
    item: &Item,
) -> Result<(Vec<String>, Vec<String>), String> {
    let name = format!("{table}.{command}");
    let not_keys = || t!("setting-is-keys", name = name.as_str());
    let written: Vec<&str> = match (item.as_str(), item.as_array()) {
        (Some(key), _) => vec![key],
        (_, Some(keys)) => keys
            .iter()
            .map(|key| key.as_str().ok_or_else(not_keys))
            .collect::<Result<_, _>>()?,
        _ => return Err(not_keys()),
    };
    let keys = written
        .iter()
        .map(|key| {
            crate::keys::gpui(key)
                .map_err(|why| t!("setting-keys-wrong", name = name.as_str(), why = why))
        })
        .collect::<Result<_, _>>()?;
    Ok((keys, written.into_iter().map(Into::into).collect()))
}

/// The folder a bookmark's line in the settings file names: its text, in
/// which a leading `~` stands for the home folder.
fn read_bookmark(name: &str, item: &Item) -> Result<PathBuf, String> {
    let written = item.as_str().ok_or_else(|| {
        t!(
            "setting-bookmark-folder",
            name = format!("{BOOKMARKS}.{name}")
        )
    })?;
    let under_home = written
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(['/', MAIN_SEPARATOR]));
    let path = match under_home {
        Some(rest) => std::env::home_dir()
            .map(
                |home| match rest.trim_start_matches(['/', MAIN_SEPARATOR]) {
                    "" => home,
                    rest => home.join(rest),
                },
            )
            .unwrap_or_default(),
        None => PathBuf::from(written),
    };
    if !path.is_absolute() {
        return Err(t!(
            "setting-bookmark-not-full",
            name = format!("{BOOKMARKS}.{name}")
        ));
    }
    Ok(path)
}

/// `dir` as bookmarks show and write it: under the home folder, starting with `~`.
pub fn short_path(dir: &Path) -> String {
    let under_home =
        std::env::home_dir().and_then(|home| Some(dir.strip_prefix(home).ok()?.to_owned()));
    match under_home {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        None => dir.display().to_string(),
    }
}

/// Whether `a` and `b` name one folder as the OS compares names: whatever
/// the case of their letters on Windows and macOS.
fn same_folder(a: &Path, b: &Path) -> bool {
    if !cfg!(any(windows, target_os = "macos")) {
        return a == b;
    }
    // shortcut: a folder that tells names apart by case (a case-sensitive APFS volume, or a
    // Windows folder marked so) counts two such names as one; ask the volume if that matters.
    let folded = |path: &Path| {
        path.components()
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    };
    folded(a) == folded(b)
}

/// The first line of a settings file spud creates.
pub const HEADER: &str = if cfg!(target_os = "macos") {
    "# spud settings: only what differs from the defaults. Cmd+, shows them all.\n"
} else {
    "# spud settings: only what differs from the defaults. Ctrl+, shows them all.\n"
};

/// The settings file's `text` with `setting` set to `value`, changing only
/// that line: a value back at its default takes its line out, and its
/// table's header too once the table is empty. Empty `text` (no file yet)
/// starts with [`HEADER`].
///
/// # Errors
///
/// When `text` isn't TOML, with where; a file that can't be read can't be
/// changed without losing what's in it.
pub fn write(text: &str, setting: &Setting, value: Value) -> Result<String, Problem> {
    let item = (value != setting.default_value()).then(|| setting.item(value));
    write_item(text, setting.page.table(), setting.key, item)
}

/// The settings file's `text` with `command` given the keys `written` in
/// `set`'s table (`[keys]` or `[vim_keys]`), as in `rename = "F3"`,
/// `rename = ["F3", "Mod+R"]` or `quick_preview = []`, changing only that
/// line and keeping its comment. With `None` the line goes, and the
/// table's header too once the table is empty, so the
/// command's default keys apply. Empty `text` (no file yet) starts with
/// [`HEADER`].
///
/// # Errors
///
/// When `text` isn't TOML, with where.
pub fn write_keys(
    text: &str,
    set: KeySet,
    command: &str,
    written: Option<&[String]>,
) -> Result<String, Problem> {
    let item = written.map(|keys| match keys {
        [key] => toml_edit::value(key.as_str()),
        keys => toml_edit::value(
            keys.iter()
                .map(String::as_str)
                .collect::<toml_edit::Array>(),
        ),
    });
    write_item(text, set.table(), command, item)
}

/// The settings file's `text` with bookmark `name` listed on `dir` after
/// the others, written as [`short_path`] shows it, or with `None` its line
/// taken out. The comments above a line taken out stay where they were, and
/// so does the `[bookmarks]` header of a table left empty, which may head
/// comments of the user's own. Empty `text` (no file yet) starts with
/// [`HEADER`].
///
/// # Errors
///
/// When `text` isn't TOML, with where.
pub fn write_bookmark(text: &str, name: &str, dir: Option<&Path>) -> Result<String, Problem> {
    if let Some(dir) = dir {
        return write_item(
            text,
            BOOKMARKS,
            name,
            Some(toml_edit::value(short_path(dir))),
        );
    }
    let doc = toml_edit::Document::parse(text).map_err(|e| problem(text, e))?;
    let Some(table) = doc.get(BOOKMARKS) else {
        return Ok(text.into());
    };
    let spans = table
        .as_table_like()
        .and_then(|table| Some((table.key(name)?.span()?, table.get(name)?.span()?)));
    let (Some((key, value)), false) = (spans, table.is_inline_table()) else {
        // An inline table holds its bookmarks on one line, so only that entry goes.
        return write_item(text, BOOKMARKS, name, None);
    };
    let start = text[..key.start].rfind('\n').map_or(0, |at| at + 1);
    let end = text[value.end..]
        .find('\n')
        .map_or(text.len(), |at| value.end + at + 1);
    Ok(format!("{}{}", &text[..start], &text[end..]))
}

/// The settings file's `text` with `key` in table `table_name` set to
/// `item`, or taken out with `None`, with the table's header once it's
/// empty. A value replaced keeps the spacing and comment around it.
fn write_item(
    text: &str,
    table_name: &str,
    key: &str,
    item: Option<Item>,
) -> Result<String, Problem> {
    let text = if text.is_empty() { HEADER } else { text };
    let mut doc: DocumentMut = text.parse().map_err(|e| problem(text, e))?;
    match item {
        None => {
            if let Some(table) = doc.get_mut(table_name).and_then(Item::as_table_like_mut) {
                table.remove(key);
                if table.is_empty() {
                    doc.remove(table_name);
                }
            }
        }
        Some(mut item) => {
            // A blank line between tables, as people write them.
            let mut prefix = String::from("\n");
            if doc.is_empty() {
                // In a file with no settings yet, its comments are the document's trailing text,
                // which prints after the tables; they stay above the first one instead.
                prefix.insert_str(0, doc.trailing().as_str().unwrap_or(""));
                doc.set_trailing("");
            }
            let table = doc.entry(table_name).or_insert_with(|| {
                let mut table = toml_edit::Table::new();
                table.decor_mut().set_prefix(prefix);
                Item::Table(table)
            });
            let Some(table) = table.as_table_like_mut() else {
                return Err(Problem {
                    line: 0,
                    message: t!("setting-not-table", name = table_name),
                });
            };
            // Replaced in place, the line keeps the comments above it.
            match table.get_mut(key) {
                Some(old) => {
                    if let (Some(old), Some(new)) = (old.as_value(), item.as_value_mut()) {
                        *new.decor_mut() = old.decor().clone();
                    }
                    *old = item;
                }
                None => {
                    table.insert(key, item);
                }
            }
        }
    }
    // A table taken out from the top leaves the blank line that was before the next one.
    Ok(doc.to_string().trim_start_matches('\n').to_owned())
}

/// What a TOML error says, at its line.
fn problem(text: &str, error: toml_edit::TomlError) -> Problem {
    Problem {
        line: line_at(text, error.span().map_or(0, |s| s.start)),
        message: error.message().to_owned(),
    }
}

/// The line, counted from 1, that byte `offset` of `text` is on.
fn line_at(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

/// The folder holding the settings file: `~/.config/spud` on Linux and
/// macOS (`$XDG_CONFIG_HOME` when it's set), `%APPDATA%\spud` on Windows.
/// `None` when the OS doesn't say where the home folder is.
pub fn dir() -> Option<PathBuf> {
    let config = if cfg!(target_os = "macos") {
        // `dirs` would say ~/Library/Application Support; techies' dotfiles live in ~/.config.
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| Some(std::env::home_dir()?.join(".config")))
    } else {
        dirs::config_dir()
    };
    Some(config?.join("spud"))
}

/// The folder for what spud remembers between launches:
/// `$XDG_STATE_HOME/spud` (`~/.local/state/spud`) on Linux,
/// `~/Library/Application Support/spud` on macOS and `%LOCALAPPDATA%\spud`
/// on Windows. `None` when the OS doesn't say.
pub fn state_dir() -> Option<PathBuf> {
    let base = if cfg!(target_os = "linux") {
        dirs::state_dir()
    } else if cfg!(target_os = "macos") {
        dirs::data_dir()
    } else {
        dirs::data_local_dir()
    };
    Some(base?.join("spud"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str) -> (Settings, Vec<Problem>) {
        Settings::load(text, &Settings::default(), &|_| true).unwrap()
    }

    #[test]
    fn vim_keys_are_their_own_table_and_apply_only_in_vim_mode() {
        let (s, problems) = load("[keys]\nrename = \"F3\"\n[vim_keys]\nrename = \"R\"\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(s.key_set(), KeySet::Default);
        assert_eq!(s.keys()[0].keys, ["f3"]);
        let (s, _) = load(
            "[general]\nkeys = \"vim\"\n[keys]\nrename = \"F3\"\n[vim_keys]\nrename = \"R\"\n",
        );
        assert_eq!(s.key_set(), KeySet::Vim);
        assert_eq!(s.keys()[0].keys, ["shift-r"]);
        assert_eq!(s.keys_in(KeySet::Default)[0].keys, ["f3"]);
    }

    #[test]
    fn a_bad_vim_keys_line_names_its_table() {
        let (_, problems) = load("[vim_keys]\nrename = 3\n");
        assert!(
            problems[0]
                .message
                .starts_with("`vim_keys.rename` is a key"),
            "{problems:?}"
        );
    }

    #[test]
    fn set_keys_writes_the_active_sets_table() {
        let mut s = load("[general]\nkeys = \"vim\"\n").0;
        s.set_keys("rename", Some(&["g r".into()]));
        assert_eq!(s.keys_in(KeySet::Vim)[0].keys, ["g r"]);
        assert!(s.keys_in(KeySet::Default).is_empty());
    }

    #[test]
    fn write_keys_writes_into_the_sets_table() {
        let text = write_keys("", KeySet::Vim, "rename", Some(&["r".into()])).unwrap();
        assert!(text.contains("[vim_keys]\nrename = \"r\""), "{text}");
        assert!(!text.contains("[keys]"), "{text}");
    }

    #[test]
    fn settings_start_at_their_defaults() {
        let settings = Settings::default();

        assert!(settings.switch(&REOPEN));
        assert!(settings.switch(&FOLDERS_ON_TOP));
        assert_eq!(settings.choice(&DEFAULT_SORT), "name");
        assert_eq!(settings.number(&TEXT_SIZE), 12);
        assert!(settings.switch(&ICONS));
        assert!(!settings.switch(&COLOUR_BY_KIND));
    }

    fn lines(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    }

    #[test]
    fn with_no_find_table_the_defaults_skip() {
        assert_eq!(
            Settings::default().find_skip(),
            Skip {
                gitignore: true,
                hidden: true,
                patterns: lines(&[".git", ".hg", ".svn", "node_modules"]),
            }
        );
    }

    #[test]
    fn find_settings_are_read_from_the_file() {
        let text =
            "[find]\nuse_gitignore = false\nskip = [\"dist\"]\n[files]\nshow_hidden = true\n";
        let (settings, problems) = load(text);
        assert_eq!(problems, []);
        assert_eq!(
            settings.find_skip(),
            Skip {
                gitignore: false,
                hidden: false,
                patterns: lines(&["dist"]),
            }
        );
    }

    #[test]
    fn an_empty_skip_list_skips_nothing_more() {
        let (settings, problems) = load("[find]\nskip = []\n");
        assert_eq!(problems, []);
        assert_eq!(settings.find_skip().patterns, Vec::<String>::new());
    }

    #[test]
    fn a_skip_that_isnt_a_list_keeps_the_previous_one_with_its_line() {
        let (previous, _) = load("[find]\nskip = [\"dist\"]\n");
        let (settings, problems) =
            Settings::load("[find]\nskip = \"dist\"\n", &previous, &|_| true).unwrap();
        assert_eq!(
            problems,
            [Problem {
                line: 2,
                message: "`find.skip` is a list of patterns, such as [\"node_modules\", \"*.log\"]"
                    .into(),
            }]
        );
        assert_eq!(settings.find_skip().patterns, lines(&["dist"]));
    }

    #[test]
    fn a_bad_skip_line_is_dropped_with_its_line() {
        let (settings, problems) = load("[find]\nskip = [\n  \"ok\",\n  \"[z-a]\",\n]\n");
        assert_eq!(
            problems,
            [Problem {
                line: 4,
                message: "`find.skip`: \"[z-a]\" isn't a pattern".into(),
            }]
        );
        assert_eq!(settings.find_skip().patterns, lines(&["ok"]));
    }

    #[test]
    fn an_unknown_find_key_is_reported() {
        let (_, problems) = load("[find]\nwhatever = 1\n");
        assert_eq!(
            problems,
            [Problem {
                line: 2,
                message: "unknown setting `find.whatever`".into(),
            }]
        );
    }

    #[test]
    fn a_file_gives_commands_their_own_keys() {
        let text =
            "[keys]\nrename = \"Ctrl+R\"\ndelete = [\"Delete\", \"Mod+D\"]\nquick_preview = []\n";
        let (settings, problems) = load(text);

        assert_eq!(problems, []);
        let command = |command: &str, keys: &[&str], written: &[&str], line| CommandKeys {
            command: command.into(),
            keys: keys.iter().map(|k| k.to_string()).collect(),
            written: written.iter().map(|k| k.to_string()).collect(),
            line,
        };
        let mod_d = if cfg!(target_os = "macos") {
            "cmd-d"
        } else {
            "ctrl-d"
        };
        assert_eq!(
            settings.keys(),
            [
                command("rename", &["ctrl-r"], &["Ctrl+R"], 2),
                command("delete", &["delete", mod_d], &["Delete", "Mod+D"], 3),
                command("quick_preview", &[], &[], 4),
            ]
        );
    }

    #[test]
    fn a_key_that_cant_be_read_keeps_the_last_good_ones() {
        let (previous, _) = load("[keys]\nrename = \"Ctrl+R\"\n");
        let text = "# mine\n[keys]\nrename = [\"F2\", \"Ctrl+Foo\"]\n";

        let (settings, problems) = Settings::load(text, &previous, &|_| true).unwrap();

        assert_eq!(settings.keys()[0].keys, ["ctrl-r"]);
        assert_eq!(
            problems,
            [Problem {
                line: 3,
                message: "`keys.rename`: \"Ctrl+Foo\": Foo isn't a key".into()
            }]
        );
    }

    #[test]
    fn a_command_newly_given_a_bad_key_keeps_its_defaults() {
        let (settings, problems) = load("[keys]\nrename = \"Hyper+R\"\n");

        assert_eq!(settings.keys(), []);
        assert_eq!(problems.len(), 1);
    }

    #[test]
    fn keys_are_text() {
        let wanted =
            "`keys.rename` is a key or a list of keys, such as \"F2\" or [\"F2\", \"Ctrl+R\"]";
        for text in ["[keys]\nrename = 5\n", "[keys]\nrename = [\"F2\", 5]\n"] {
            let (settings, problems) = load(text);

            assert_eq!(settings.keys(), [], "{text}");
            assert_eq!(
                problems,
                [Problem {
                    line: 2,
                    message: wanted.into()
                }]
            );
        }
    }

    #[test]
    fn writing_keys_gives_a_command_its_line() {
        let text = "[files]\nfolders_on_top = false\n";

        let written = write_keys(text, KeySet::Default, "rename", Some(&["F3".into()])).unwrap();

        assert_eq!(
            written,
            "[files]\nfolders_on_top = false\n\n[keys]\nrename = \"F3\"\n"
        );
        assert_eq!(load(&written).0.keys()[0].keys, ["f3"]);
    }

    #[test]
    fn several_keys_are_written_as_a_list_and_none_as_an_empty_one() {
        let written = write_keys(
            "",
            KeySet::Default,
            "rename",
            Some(&["F3".into(), "Mod+R".into()]),
        )
        .unwrap();
        let written = write_keys(&written, KeySet::Default, "quick_preview", Some(&[])).unwrap();

        assert_eq!(
            written,
            format!("{HEADER}\n[keys]\nrename = [\"F3\", \"Mod+R\"]\nquick_preview = []\n")
        );
    }

    #[test]
    fn writing_keys_changes_only_that_line_and_keeps_comments() {
        let text = "# mine\n[keys]\n# why\nrename = \"F2\"   # mine\ndelete = \"Del\"\n";

        let written = write_keys(text, KeySet::Default, "rename", Some(&["F3".into()])).unwrap();

        assert_eq!(
            written,
            "# mine\n[keys]\n# why\nrename = \"F3\"   # mine\ndelete = \"Del\"\n"
        );
    }

    #[test]
    fn taking_a_commands_keys_out_takes_its_line_and_an_emptied_table() {
        let text = "[general]\nreopen = false\n\n[keys]\nrename = \"F3\"\n";

        let written = write_keys(text, KeySet::Default, "rename", None).unwrap();

        assert_eq!(written, "[general]\nreopen = false\n");
    }

    #[test]
    fn a_file_that_is_not_toml_gets_no_keys_written() {
        assert!(write_keys("[keys\n", KeySet::Default, "rename", None).is_err());
    }

    #[test]
    fn keys_set_in_spud_apply_as_the_file_would_give_them() {
        let (mut settings, _) = load("[keys]\ndelete = \"Ctrl+D\"\n");

        settings.set_keys("rename", Some(&["F3".into(), "Shift+F2".into()]));
        settings.set_keys("delete", Some(&[]));

        let (wanted, _) = load("[keys]\ndelete = []\nrename = [\"F3\", \"Shift+F2\"]\n");
        let without_lines = |s: &Settings| -> Vec<(String, Vec<String>, Vec<String>)> {
            s.keys()
                .iter()
                .map(|k| (k.command.clone(), k.keys.clone(), k.written.clone()))
                .collect()
        };
        assert_eq!(without_lines(&settings), without_lines(&wanted));

        settings.set_keys("rename", None);

        assert_eq!(settings.keys().len(), 1);
    }

    #[test]
    fn writing_a_setting_keeps_the_keys() {
        let text = "[keys]\nrename = \"Ctrl+R\"\n";

        let written = write(text, &SHOW_HIDDEN, Value::Switch(true)).unwrap();

        assert!(
            written.contains("[keys]\nrename = \"Ctrl+R\"\n"),
            "{written}"
        );
        assert_eq!(load(&written).0.keys().len(), 1);
    }

    #[test]
    fn a_file_sets_a_number() {
        let (settings, problems) = load("[look]\ntext_size = 16\n");

        assert_eq!(problems, []);
        assert_eq!(settings.number(&TEXT_SIZE), 16);
    }

    #[test]
    fn a_number_out_of_range_or_not_whole_keeps_the_last_good_one() {
        let mut previous = Settings::default();
        previous.set(&TEXT_SIZE, Value::Number(15));
        let wanted = "`look.text_size` is a whole number from 10 to 20";

        for text in ["[look]\ntext_size = 40\n", "[look]\ntext_size = 15.5\n"] {
            let (settings, problems) = Settings::load(text, &previous, &|_| true).unwrap();

            assert_eq!(settings.number(&TEXT_SIZE), 15, "{text}");
            assert_eq!(
                problems,
                [Problem {
                    line: 2,
                    message: wanted.into()
                }]
            );
        }
    }

    #[test]
    fn a_file_names_fonts() {
        let (settings, problems) = load("[look]\nfont = \"Inter\"\nmono_font = \"Menlo\"\n");

        assert_eq!(problems, []);
        assert_eq!(settings.font(&FONT), "Inter");
        assert_eq!(settings.font(&MONO_FONT), "Menlo");
    }

    #[test]
    fn a_font_that_isnt_installed_keeps_the_last_good_one() {
        let installed = |name: &str| name == "Inter";
        let (previous, _) = load("[look]\nfont = \"Inter\"\n");

        for (text, message) in [
            ("font = \"Intre\"", "`look.font`: \"Intre\" isn't installed"),
            ("font = 5", "`look.font` is a font's name"),
        ] {
            let text = format!("[look]\n{text}\n");
            for (previous, kept) in [
                (&previous, "Inter"),
                (&Settings::default(), "JetBrains Mono NL"),
            ] {
                let (settings, problems) = Settings::load(&text, previous, &installed).unwrap();

                assert_eq!(settings.font(&FONT), kept, "{text}");
                assert_eq!(
                    problems,
                    [Problem {
                        line: 2,
                        message: message.into()
                    }]
                );
            }
        }
    }

    #[test]
    fn a_font_is_written_by_its_name_and_the_bundled_one_takes_the_line_out() {
        let written = write("", &MONO_FONT, Value::Font("PT Mono".into())).unwrap();
        assert!(
            written.ends_with("\n[look]\nmono_font = \"PT Mono\"\n"),
            "{written}"
        );
        let written = write(&written, &MONO_FONT, Value::Font(BUNDLED_FONT.into())).unwrap();
        assert!(!written.contains("mono_font"), "{written}");
    }

    #[test]
    fn a_file_sets_switches_and_choices() {
        let (settings, problems) = load(
            "[general]\nreopen = false\n\n[files]\nfolders_on_top = false\ndefault_sort = \"size-reversed\"\n",
        );

        assert_eq!(problems, []);
        assert!(!settings.switch(&REOPEN));
        assert!(!settings.switch(&FOLDERS_ON_TOP));
        assert_eq!(settings.choice(&DEFAULT_SORT), "size-reversed");
    }

    #[test]
    fn dotted_keys_and_inline_tables_count_too() {
        let (settings, problems) =
            load("general.reopen = false\nfiles = { folders_on_top = false }\n");

        assert_eq!(problems, []);
        assert!(!settings.switch(&REOPEN));
        assert!(!settings.switch(&FOLDERS_ON_TOP));
    }

    #[test]
    fn a_file_that_is_not_toml_says_where() {
        let problem = Settings::load(
            "[files]\nfolders_on_top true\n",
            &Settings::default(),
            &|_| true,
        )
        .unwrap_err();

        assert_eq!(problem.line, 2);
    }

    #[test]
    fn an_unknown_key_is_named_with_its_line_and_the_rest_apply() {
        let (settings, problems) =
            load("[general]\nreopen = false\nwhatever = 1\n\n[look]\ntheme = \"x\"\n");

        assert!(!settings.switch(&REOPEN));
        assert_eq!(
            problems,
            [
                Problem {
                    line: 3,
                    message: "unknown setting `general.whatever`".into()
                },
                Problem {
                    line: 6,
                    message: "unknown setting `look.theme`".into()
                },
            ]
        );
    }

    #[test]
    fn a_bad_value_keeps_the_last_good_one() {
        let mut previous = Settings::default();
        previous.set(&FOLDERS_ON_TOP, Value::Switch(false));

        let (settings, problems) = Settings::load(
            "[files]\nfolders_on_top = \"yes\"\ndefault_sort = \"sideways\"\n",
            &previous,
            &|_| true,
        )
        .unwrap();

        assert!(!settings.switch(&FOLDERS_ON_TOP), "kept from before");
        assert_eq!(settings.choice(&DEFAULT_SORT), "name");
        assert_eq!(
            problems,
            [
                Problem { line: 2, message: "`files.folders_on_top` is true or false".into() },
                Problem {
                    line: 3,
                    message: "`files.default_sort` is one of name, name-reversed, size, size-reversed, modified, modified-reversed".into()
                },
            ]
        );
    }

    #[test]
    fn writing_changes_only_that_setting_and_keeps_comments() {
        let text = "# mine\n[files]\n# why\nfolders_on_top = false   # keep\n\n[general]\nreopen = false\n";

        let written = write(text, &DEFAULT_SORT, Value::Choice(2)).unwrap();

        assert_eq!(
            written,
            "# mine\n[files]\n# why\nfolders_on_top = false   # keep\ndefault_sort = \"size\"\n\n[general]\nreopen = false\n"
        );
    }

    #[test]
    fn a_setting_written_again_keeps_the_comments_on_its_line() {
        let text = "[files]\n# why\ndefault_sort = \"size\"   # keep\n";

        let written = write(text, &DEFAULT_SORT, Value::Choice(4)).unwrap();

        assert_eq!(
            written,
            "[files]\n# why\ndefault_sort = \"modified\"   # keep\n"
        );
    }

    #[test]
    fn writing_a_default_takes_its_line_out_and_an_emptied_table() {
        let text = "[files]\nfolders_on_top = false\n\n[general]\nreopen = false\n";

        let written = write(text, &FOLDERS_ON_TOP, Value::Switch(true)).unwrap();

        assert_eq!(written, "[general]\nreopen = false\n");
    }

    #[test]
    fn writing_without_a_file_starts_one_with_the_header() {
        let written = write("", &REOPEN, Value::Switch(false)).unwrap();

        assert_eq!(written, format!("{HEADER}\n[general]\nreopen = false\n"));
        assert!(!load(&written).0.switch(&REOPEN));
    }

    #[test]
    fn a_file_that_is_not_toml_is_not_written() {
        assert!(write("[files\n", &REOPEN, Value::Switch(false)).is_err());
    }

    #[test]
    fn switches_flip_and_choices_step_round() {
        assert_eq!(
            REOPEN.next(Value::Switch(true), false),
            Value::Switch(false)
        );
        assert_eq!(DEFAULT_SORT.next(Value::Choice(5), false), Value::Choice(0));
        assert_eq!(DEFAULT_SORT.next(Value::Choice(0), true), Value::Choice(5));
        assert_eq!(DEFAULT_SORT.next(Value::Choice(1), false), Value::Choice(2));
    }

    #[test]
    fn numbers_step_by_one_and_stop_at_their_ends() {
        assert_eq!(TEXT_SIZE.next(Value::Number(13), false), Value::Number(14));
        assert_eq!(TEXT_SIZE.next(Value::Number(13), true), Value::Number(12));
        assert_eq!(TEXT_SIZE.next(Value::Number(20), false), Value::Number(20));
        assert_eq!(TEXT_SIZE.next(Value::Number(10), true), Value::Number(10));
    }

    #[test]
    fn a_number_is_written_as_one() {
        let written = write("", &TEXT_SIZE, Value::Number(16)).unwrap();

        assert!(written.ends_with("\n[look]\ntext_size = 16\n"), "{written}");
        assert_eq!(load(&written).0.number(&TEXT_SIZE), 16);
    }

    #[test]
    fn values_show_as_on_off_or_their_label() {
        assert_eq!(REOPEN.show(Value::Switch(true)), "on");
        assert_eq!(REOPEN.show(Value::Switch(false)), "off");
        assert_eq!(DEFAULT_SORT.show(Value::Choice(4)), "Modified newest first");
        assert_eq!(TEXT_SIZE.show(Value::Number(13)), "13");
    }

    #[test]
    fn every_setting_has_a_page_table_and_a_unique_name() {
        let names: std::collections::HashSet<String> = ALL.iter().map(|s| s.name()).collect();
        assert_eq!(names.len(), ALL.len());
        for setting in ALL {
            assert!(Page::ALL.contains(&setting.page));
        }
    }

    fn home() -> PathBuf {
        std::env::home_dir().unwrap()
    }

    /// `path` as a TOML string holds it on this OS.
    fn quoted(path: &str) -> String {
        if cfg!(windows) {
            format!("'{path}'")
        } else {
            format!("\"{path}\"")
        }
    }

    /// The root of absolute paths on this OS.
    const ROOT: &str = if cfg!(windows) { r"C:\" } else { "/" };

    #[test]
    fn a_file_lists_bookmarks_in_its_order_with_home_as_a_tilde() {
        let text = format!(
            "[bookmarks]\nspud = {}\n\"spud specs\" = {}\nhome = \"~\"\n",
            quoted(&format!("~{}code", std::path::MAIN_SEPARATOR)),
            quoted(&format!("{ROOT}srv")),
        );
        let (settings, problems) = load(&text);

        assert_eq!(problems, []);
        let listed: Vec<(&str, &Path)> = settings
            .bookmarks()
            .iter()
            .map(|b| (b.name.as_str(), b.path.as_path()))
            .collect();
        let (code, srv) = (home().join("code"), PathBuf::from(ROOT).join("srv"));
        assert_eq!(
            listed,
            [
                ("spud", code.as_path()),
                ("spud specs", srv.as_path()),
                ("home", home().as_path())
            ]
        );
    }

    #[test]
    fn a_bookmark_that_isnt_a_full_folder_path_is_skipped_with_its_line() {
        let text = format!(
            "[bookmarks]\nmedia = 5\nnotes = \"notes\"\nsrv = {}\n",
            quoted(&format!("{ROOT}srv"))
        );
        let (settings, problems) = load(&text);

        let names: Vec<&str> = settings
            .bookmarks()
            .iter()
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, ["srv"]);
        assert_eq!(
            problems,
            [
                Problem {
                    line: 2,
                    message: "`bookmarks.media` is a folder, such as \"~/Downloads\"".into()
                },
                Problem {
                    line: 3,
                    message: "`bookmarks.notes` isn't a full path".into()
                },
            ]
        );
    }

    #[test]
    fn a_bookmark_under_home_is_written_with_a_tilde_after_the_others() {
        let text = "[bookmarks]\n# mine\nsrv = \"/srv\"   # keep\n\n[keys]\nrename = \"F3\"\n";

        let written = write_bookmark(text, "spud specs", Some(&home().join("code"))).unwrap();

        let tilde = quoted(&format!("~{}code", std::path::MAIN_SEPARATOR));
        assert_eq!(
            written,
            format!(
                "[bookmarks]\n# mine\nsrv = \"/srv\"   # keep\n\"spud specs\" = {tilde}\n\n[keys]\nrename = \"F3\"\n"
            )
        );
    }

    #[test]
    fn the_first_bookmark_starts_its_table_at_the_end() {
        let written = write_bookmark("", "home", Some(&home())).unwrap();

        assert_eq!(written, format!("{HEADER}\n[bookmarks]\nhome = \"~\"\n"));
        assert_eq!(load(&written).0.bookmarks()[0].path, home());
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_path_is_written_as_a_literal_string() {
        let written = write_bookmark("", "media", Some(Path::new(r"Y:\media"))).unwrap();

        assert!(
            written.ends_with("[bookmarks]\nmedia = 'Y:\\media'\n"),
            "{written}"
        );
    }

    #[test]
    fn removing_a_bookmark_keeps_the_comments_above_it_and_the_table() {
        let text = "[bookmarks]\n# Work\nspud = \"/a\"   # mine\n# Media\nmedia = \"/b\"\n\n[keys]\nrename = \"F3\"\n";

        let written = write_bookmark(text, "spud", None).unwrap();
        assert_eq!(
            written,
            "[bookmarks]\n# Work\n# Media\nmedia = \"/b\"\n\n[keys]\nrename = \"F3\"\n"
        );
        let written = write_bookmark(&written, "media", None).unwrap();
        assert_eq!(
            written,
            "[bookmarks]\n# Work\n# Media\n\n[keys]\nrename = \"F3\"\n"
        );
    }

    #[test]
    fn removing_a_bookmark_from_an_inline_table_keeps_the_others() {
        let text = format!(
            "bookmarks = {{ a = {}, b = {} }}\n",
            quoted(&format!("{ROOT}a")),
            quoted(&format!("{ROOT}b")),
        );
        let written = write_bookmark(&text, "a", None).unwrap();

        let names: Vec<String> = load(&written)
            .0
            .bookmarks()
            .iter()
            .map(|b| b.name.clone())
            .collect();
        assert_eq!(names, ["b"]);
    }

    #[test]
    fn a_folder_is_bookmarked_under_any_name_as_the_os_compares_names() {
        let (settings, _) = load("[bookmarks]\nspud = \"~/Code\"\n");

        let found = |dir: PathBuf| settings.bookmarked(&dir).map(|b| b.name.as_str());
        assert_eq!(found(home().join("Code")), Some("spud"));
        assert_eq!(found(home().join("Code").join("x")), None);
        let any_case = cfg!(any(windows, target_os = "macos"));
        assert_eq!(found(home().join("code")).is_some(), any_case);
    }

    #[test]
    fn a_name_taken_by_another_folder_gets_the_next_free_number() {
        let text = format!(
            "[bookmarks]\ncrates = {}\n\"crates 2\" = {}\n",
            quoted(&format!("{ROOT}a")),
            quoted(&format!("{ROOT}b")),
        );
        let (settings, _) = load(&text);

        assert_eq!(settings.free_bookmark_name("crates"), "crates 3");
        assert_eq!(settings.free_bookmark_name("docs"), "docs");
    }

    #[test]
    fn bookmarks_set_in_spud_apply_as_the_file_would_give_them() {
        let (mut settings, _) = load("[bookmarks]\na = \"/a\"\n");

        settings.set_bookmark("b", Some(Path::new("/b")));
        settings.set_bookmark("a", None);

        let names: Vec<&str> = settings
            .bookmarks()
            .iter()
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, ["b"]);
        assert_eq!(settings.bookmarks()[0].path, Path::new("/b"));
    }

    #[test]
    fn a_folder_shows_under_home_with_a_tilde() {
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(short_path(&home()), "~");
        assert_eq!(short_path(&home().join("code")), format!("~{sep}code"));
        let srv = PathBuf::from(ROOT).join("srv");
        assert_eq!(short_path(&srv), srv.display().to_string());
    }

    #[test]
    fn the_folders_are_named_spud() {
        assert!(dir().is_some_and(|d| d.ends_with("spud")));
        assert!(state_dir().is_some_and(|d| d.ends_with("spud")));
        if cfg!(target_os = "macos") && std::env::var_os("XDG_CONFIG_HOME").is_none() {
            assert_eq!(
                dir(),
                Some(std::env::home_dir().unwrap().join(".config").join("spud"))
            );
        }
    }
}
