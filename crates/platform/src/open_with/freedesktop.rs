//! Linux's record of which apps open which file types, as the freedesktop.org
//! specifications lay it out: each app has a desktop entry, a `.desktop` file
//! under an `applications` folder that names it and says how to start it;
//! `mimeinfo.cache` there lists the entries that open each MIME type; and
//! `mimeapps.list` files, the user's first, pick each type's default and add
//! or remove apps for it.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::App;

/// Where the records are, highest priority first.
struct Dirs {
    /// The `mimeapps.list` files.
    lists: Vec<PathBuf>,
    /// The folders desktop entries are in.
    applications: Vec<PathBuf>,
}

impl Dirs {
    /// The places the XDG Base Directory specification gives, from its
    /// environment variables or their defaults.
    fn from_env() -> Self {
        let home = std::env::home_dir().unwrap_or_default();
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let config_home =
            var("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
        let data_home =
            var("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
        let config_dirs: Vec<PathBuf> =
            std::env::split_paths(&var("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into()))
                .collect();
        let data_dirs: Vec<PathBuf> = std::env::split_paths(
            &var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
        )
        .collect();
        let applications: Vec<PathBuf> = [data_home]
            .into_iter()
            .chain(data_dirs)
            .map(|dir| dir.join("applications"))
            .collect();
        let lists = [config_home]
            .into_iter()
            .chain(config_dirs)
            .chain(applications.iter().cloned())
            .map(|dir| dir.join("mimeapps.list"))
            .collect();
        Self {
            lists,
            applications,
        }
    }
}

pub fn apps(path: &Path) -> Vec<App> {
    apps_in(&Dirs::from_env(), &mime_type(path))
}

pub fn open(paths: &[PathBuf], id: &str) -> Result<(), String> {
    let program = Path::new(id);
    let runs = match fs::read_to_string(program) {
        Ok(text) if id.ends_with(".desktop") => {
            let entry = Entry::parse(&text).ok_or_else(|| spud_core::t!("open-with-unreadable"))?;
            entry.commands(program, paths)
        }
        _ => vec![
            std::iter::once(id.to_owned())
                .chain(paths.iter().map(|p| p.to_string_lossy().into_owned()))
                .collect(),
        ],
    };
    for argv in runs {
        let Some((program, args)) = argv.split_first() else {
            continue;
        };
        let mut child = Command::new(program)
            .args(args)
            .spawn()
            .map_err(|e| format!("{program}: {}", spud_core::i18n::error_text(&e)))?;
        // Waited for, so it doesn't linger as a zombie once it exits.
        std::thread::spawn(move || child.wait());
    }
    Ok(())
}

/// `path`'s MIME type as its name says, or `inode/directory` for a folder.
/// One without a known extension is `application/octet-stream`, as the
/// specification has it for data of an unknown type.
fn mime_type(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".into();
    }
    mime_guess::from_path(path)
        .first_raw()
        .unwrap_or("application/octet-stream")
        .into()
}

/// The apps `dirs` say open `mime`, the default one marked.
fn apps_in(dirs: &Dirs, mime: &str) -> Vec<App> {
    let lists: Vec<Ini> = dirs
        .lists
        .iter()
        .filter_map(|list| Some(Ini::parse(&fs::read_to_string(list).ok()?)))
        .collect();
    let named = |section: &str| -> Vec<String> {
        lists
            .iter()
            .flat_map(|list| list.list(section, mime))
            .collect()
    };
    let caches = dirs.applications.iter().filter_map(|dir| {
        let cache = Ini::parse(&fs::read_to_string(dir.join("mimeinfo.cache")).ok()?);
        Some(cache.list("MIME Cache", mime))
    });
    let removed = named("Removed Associations");
    let defaults = named("Default Applications");
    let mut ids: Vec<String> = (defaults.iter().cloned())
        .chain(named("Added Associations"))
        .chain(caches.flatten().filter(|id| !removed.contains(id)))
        .collect();
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let found: Vec<(String, PathBuf, Entry)> = ids
        .into_iter()
        .filter_map(|id| {
            let path = dirs
                .applications
                .iter()
                .map(|dir| dir.join(&id))
                .find(|p| p.is_file())?;
            let entry = Entry::parse(&fs::read_to_string(&path).ok()?)?;
            Some((id, path, entry))
        })
        .collect();
    // The default is the first one named that's there.
    let default = defaults
        .iter()
        .find(|id| found.iter().any(|(found, ..)| found == *id));
    found
        .into_iter()
        .map(|(id, path, entry)| App {
            default: default == Some(&id),
            name: entry.name,
            id: path.to_string_lossy().into_owned(),
        })
        .collect()
}

/// The groups of `key=value` lines that desktop entries and the lists are
/// made of, by group and key.
struct Ini(HashMap<String, HashMap<String, String>>);

impl Ini {
    fn parse(text: &str) -> Self {
        let mut groups: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut group = String::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                group = name.to_owned();
            } else if let Some((key, value)) = line.split_once('=') {
                // The first of a key repeated in a group counts.
                (groups.entry(group.clone()).or_default())
                    .entry(key.trim().to_owned())
                    .or_insert_with(|| value.trim().to_owned());
            }
        }
        Self(groups)
    }

    fn get(&self, group: &str, key: &str) -> Option<&str> {
        self.0.get(group)?.get(key).map(String::as_str)
    }

    /// The `;`-separated items under `key` in `group`.
    fn list(&self, group: &str, key: &str) -> Vec<String> {
        (self.get(group, key).unwrap_or_default().split(';'))
            .filter(|item| !item.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

/// What spud needs of a desktop entry.
#[derive(Debug, PartialEq)]
struct Entry {
    name: String,
    exec: String,
    icon: Option<String>,
}

impl Entry {
    /// The entry in `text`; `None` unless it's an app that starts outside a
    /// terminal and isn't hidden.
    fn parse(text: &str) -> Option<Self> {
        let ini = Ini::parse(text);
        let get = |key| ini.get("Desktop Entry", key);
        let yes = |key| get(key) == Some("true");
        if get("Type") != Some("Application") || yes("Hidden") || yes("Terminal") {
            return None;
        }
        Some(Self {
            name: unescape(get("Name")?),
            exec: unescape(get("Exec")?),
            icon: get("Icon").map(unescape),
        })
    }

    /// The command lines that open `paths` in this app, whose entry is at
    /// `file`: one, unless its `Exec` takes a single file (`%f` or `%u`),
    /// which makes one for each path.
    fn commands(&self, file: &Path, paths: &[PathBuf]) -> Vec<Vec<String>> {
        let args = split(&self.exec);
        let codes: Vec<&str> = args.iter().flat_map(|a| field_codes(a)).collect();
        let one_each = codes.iter().any(|c| matches!(*c, "f" | "u"))
            && !codes.iter().any(|c| matches!(*c, "F" | "U"));
        let batches: Vec<&[PathBuf]> = if one_each {
            paths.chunks(1).collect()
        } else {
            vec![paths]
        };
        let takes_files = codes.iter().any(|c| matches!(*c, "f" | "F" | "u" | "U"));
        batches
            .into_iter()
            .map(|batch| {
                let mut argv: Vec<String> = args
                    .iter()
                    .flat_map(|arg| self.expand(arg, file, batch))
                    .collect();
                // An entry that names no files to take gets them at the end, as file managers do.
                if !takes_files {
                    argv.extend(batch.iter().map(|p| p.to_string_lossy().into_owned()));
                }
                argv
            })
            .collect()
    }

    /// `arg` with its field codes filled in; a `%F` or `%U` standing alone
    /// becomes one argument for each path, and an `%i` without an icon or a
    /// deprecated code none.
    fn expand(&self, arg: &str, file: &Path, paths: &[PathBuf]) -> Vec<String> {
        let path = |p: &PathBuf| p.to_string_lossy().into_owned();
        match arg {
            "%F" | "%f" => return paths.iter().map(path).collect(),
            "%U" | "%u" => return paths.iter().map(|p| url(p)).collect(),
            "%i" => {
                return self
                    .icon
                    .iter()
                    .flat_map(|icon| ["--icon".to_owned(), icon.clone()])
                    .collect();
            }
            "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => return Vec::new(),
            _ => {}
        }
        let mut out = String::new();
        let mut chars = arg.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('%') => out.push('%'),
                Some('f' | 'F') => out.push_str(&paths.first().map(path).unwrap_or_default()),
                Some('u' | 'U') => out.push_str(&paths.first().map(|p| url(p)).unwrap_or_default()),
                Some('c') => out.push_str(&self.name),
                Some('k') => out.push_str(&file.to_string_lossy()),
                // `%i` inside an argument, and the deprecated codes, drop out.
                _ => {}
            }
        }
        vec![out]
    }
}

/// The field codes in `arg`, such as `f` for `%f`; `%%` is a percent sign.
fn field_codes(arg: &str) -> Vec<&str> {
    let mut codes = Vec::new();
    let mut rest = arg;
    while let Some(at) = rest.find('%') {
        let code = &rest[at + 1..];
        let len = code.chars().next().map_or(0, char::len_utf8);
        if len > 0 && !code.starts_with('%') {
            codes.push(&code[..len]);
        }
        rest = &code[len..];
    }
    codes
}

/// A desktop entry's value with its escapes undone: `\s`, `\n`, `\t`, `\r`
/// and `\\`. Others stay, for `Exec`'s own quoting to read.
fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `exec` split into arguments: at spaces, except within double quotes,
/// where a backslash keeps the `"`, `` ` ``, `$` or `\` after it.
fn split(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut arg: Option<String> = None;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                arg.get_or_insert_default();
            }
            '\\' if quoted => {
                if let Some(next) = chars.next() {
                    arg.get_or_insert_default().push(next);
                }
            }
            ' ' | '\t' if !quoted => args.extend(arg.take()),
            c => arg.get_or_insert_default().push(c),
        }
    }
    args.extend(arg);
    args
}

/// `path` as a `file://` URL, with the bytes that can't go in one escaped.
fn url(path: &Path) -> String {
    let mut out = String::from("file://");
    for &byte in path.to_string_lossy().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(exec: &str) -> Entry {
        Entry {
            name: "Editor".into(),
            exec: exec.into(),
            icon: Some("editor".into()),
        }
    }

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    fn commands(exec: &str, names: &[&str]) -> Vec<Vec<String>> {
        entry(exec).commands(Path::new("/apps/editor.desktop"), &paths(names))
    }

    #[test]
    fn a_list_code_takes_every_file_at_once() {
        assert_eq!(
            commands("editor --new %F", &["/a", "/b"]),
            [["editor", "--new", "/a", "/b"]]
        );
    }

    #[test]
    fn a_single_file_code_starts_the_app_once_for_each_file() {
        assert_eq!(
            commands("editor %f", &["/a", "/b"]),
            [["editor", "/a"], ["editor", "/b"]]
        );
    }

    #[test]
    fn url_codes_give_file_urls_with_odd_bytes_escaped() {
        assert_eq!(
            commands("browser %U", &["/my notes/ü.md"]),
            [["browser", "file:///my%20notes/%C3%BC.md"]]
        );
    }

    #[test]
    fn an_entry_naming_no_files_gets_them_at_the_end() {
        assert_eq!(commands("viewer", &["/a", "/b"]), [["viewer", "/a", "/b"]]);
    }

    #[test]
    fn the_name_icon_entry_and_percent_codes_are_filled_in() {
        assert_eq!(
            commands("editor %i --title=%c --from=%k 100%% %f", &["/a"]),
            [[
                "editor",
                "--icon",
                "editor",
                "--title=Editor",
                "--from=/apps/editor.desktop",
                "100%",
                "/a"
            ]]
        );
    }

    #[test]
    fn deprecated_codes_drop_out() {
        assert_eq!(commands("old %d %m %f", &["/a"]), [["old", "/a"]]);
    }

    #[test]
    fn quotes_keep_spaces_and_backslashes_keep_what_follows() {
        assert_eq!(
            split(r#""/opt/My App/run" --say "a \"b\" \\ c" plain"#),
            ["/opt/My App/run", "--say", r#"a "b" \ c"#, "plain"]
        );
    }

    #[test]
    fn an_empty_quoted_argument_is_kept() {
        assert_eq!(split(r#"app "" x"#), ["app", "", "x"]);
    }

    #[test]
    fn values_have_their_escapes_undone() {
        assert_eq!(unescape(r"a\sb\\c\d"), r"a b\c\d");
    }

    #[test]
    fn terminal_hidden_and_non_app_entries_are_left_out() {
        let app = "[Desktop Entry]\nType=Application\nName=Vim\nExec=vim %F\n";
        assert!(Entry::parse(app).is_some());
        assert!(Entry::parse(&format!("{app}Terminal=true\n")).is_none());
        assert!(Entry::parse(&format!("{app}Hidden=true\n")).is_none());
        assert!(Entry::parse(&app.replace("Application", "Link")).is_none());
    }

    #[test]
    fn keys_of_other_groups_and_languages_are_not_mixed_in() {
        let text = "[Desktop Entry]\nType=Application\nName=Files\nName[de]=Dateien\nExec=files\n\
                    [Desktop Action new]\nName=New window\nExec=files --new\n";
        let entry = Entry::parse(text).unwrap();
        assert_eq!(
            (entry.name.as_str(), entry.exec.as_str()),
            ("Files", "files")
        );
    }

    /// The apps listed for a Markdown file, as (name, whether it's the
    /// default), from a folder of records made for `name`'s test: `lists` are
    /// `mimeapps.list` files, highest priority first, and `entries` desktop
    /// entries as (id, name), all in one `applications` folder with a
    /// `mimeinfo.cache` of `cache`.
    fn listed(
        name: &str,
        lists: &[&str],
        entries: &[(&str, &str)],
        cache: &str,
    ) -> Vec<(String, bool)> {
        let root =
            std::env::temp_dir().join(format!("spud-open-with-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let applications = root.join("applications");
        fs::create_dir_all(&applications).unwrap();
        for (id, name) in entries {
            let text = format!("[Desktop Entry]\nType=Application\nName={name}\nExec={id} %F\n");
            fs::write(applications.join(id), text).unwrap();
        }
        fs::write(
            applications.join("mimeinfo.cache"),
            format!("[MIME Cache]\n{cache}\n"),
        )
        .unwrap();
        let lists = lists
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let list = root.join(format!("{i}.list"));
                fs::write(&list, text).unwrap();
                list
            })
            .collect();
        let dirs = Dirs {
            lists,
            applications: vec![applications],
        };
        let apps = apps_in(&dirs, "text/markdown");
        fs::remove_dir_all(&root).unwrap();
        apps.into_iter()
            .map(|app| (app.name, app.default))
            .collect()
    }

    #[test]
    fn the_users_default_wins_over_the_systems() {
        let listed = listed(
            "default",
            &[
                "[Default Applications]\ntext/markdown=zed.desktop;\n",
                "[Default Applications]\ntext/markdown=gedit.desktop;\n",
            ],
            &[("gedit.desktop", "Text Editor"), ("zed.desktop", "Zed")],
            "text/markdown=gedit.desktop;zed.desktop;",
        );
        assert_eq!(
            listed,
            [("Zed".into(), true), ("Text Editor".into(), false)]
        );
    }

    #[test]
    fn a_default_thats_not_installed_gives_way_to_the_next_one_named() {
        let listed = listed(
            "default-gone",
            &["[Default Applications]\ntext/markdown=gone.desktop;zed.desktop;\n"],
            &[("zed.desktop", "Zed")],
            "",
        );
        assert_eq!(listed, [("Zed".into(), true)]);
    }

    #[test]
    fn added_apps_join_the_cached_ones_and_removed_ones_leave() {
        let listed = listed(
            "added-removed",
            &["[Added Associations]\ntext/markdown=zed.desktop;\n\
               [Removed Associations]\ntext/markdown=gedit.desktop;\n"],
            &[
                ("gedit.desktop", "Text Editor"),
                ("zed.desktop", "Zed"),
                ("kate.desktop", "Kate"),
            ],
            "text/markdown=gedit.desktop;kate.desktop;",
        );
        assert_eq!(listed, [("Zed".into(), false), ("Kate".into(), false)]);
    }

    #[test]
    fn folders_and_unknown_files_have_their_own_types() {
        assert_eq!(mime_type(&std::env::temp_dir()), "inode/directory");
        assert_eq!(mime_type(Path::new("/no/such/notes.md")), "text/markdown");
        assert_eq!(
            mime_type(Path::new("/no/such/blob")),
            "application/octet-stream"
        );
    }
}
