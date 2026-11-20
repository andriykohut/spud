//! Keys as people write them in the settings file, such as "Ctrl+Shift+N"
//! or "Mod+D", and as GPUI binds them, such as `ctrl-shift-n`.

/// The key `written` in GPUI's spelling: modifiers in GPUI's order, then
/// the key, all lower case. `Mod` is Cmd on a Mac and Ctrl elsewhere.
///
/// # Errors
///
/// What's wrong with `written`, in words for the settings file's problem
/// line: no key, an unknown modifier or key, or more than one keystroke.
pub fn gpui(written: &str) -> Result<String, String> {
    let trimmed = written.trim();
    if trimmed.is_empty() {
        return Err("no key given".into());
    }
    // GPUI's own spelling joins with `-`, people's with `+`.
    let (modifiers, key) = match split(trimmed, '-') {
        (modifiers, key)
            if !modifiers.is_empty() && modifiers.iter().all(|m| modifier(m).is_some()) =>
        {
            (modifiers, key)
        }
        _ => split(trimmed, '+'),
    };
    let (mut ctrl, mut alt, mut cmd, mut shift) = (false, false, false, false);
    for written_modifier in &modifiers {
        if written_modifier.contains(char::is_whitespace) {
            return Err(format!("\"{written}\": one key at a time"));
        }
        match modifier(written_modifier) {
            Some(Modifier::Ctrl) => ctrl = true,
            Some(Modifier::Alt) => alt = true,
            Some(Modifier::Cmd) => cmd = true,
            Some(Modifier::Shift) => shift = true,
            None => {
                return Err(format!(
                    "\"{written}\": {written_modifier} isn't a modifier"
                ));
            }
        }
    }
    let lower = key.to_lowercase();
    let name = match lower.as_str() {
        "" => {
            let last = modifiers.last().copied().unwrap_or_default();
            return Err(format!("\"{written}\" has no key after {last}"));
        }
        "del" => "delete",
        "esc" => "escape",
        "return" => "enter",
        "ins" => "insert",
        "pgup" | "page up" => "pageup",
        "pgdn" | "page down" => "pagedown",
        name if NAMED.contains(&name) || is_function_key(name) || name.chars().count() == 1 => name,
        _ if key.contains(char::is_whitespace) => {
            return Err(format!("\"{written}\": one key at a time"));
        }
        _ => return Err(format!("\"{written}\": {key} isn't a key")),
    };
    let mut gpui = String::new();
    for (on, name) in [
        (ctrl, "ctrl-"),
        (alt, "alt-"),
        (cmd, "cmd-"),
        (shift, "shift-"),
    ] {
        if on {
            gpui.push_str(name);
        }
    }
    gpui.push_str(name);
    Ok(gpui)
}

/// `gpui`, a key in GPUI's spelling, as the settings file writes it:
/// "Mod+Shift+N". The modifier `Mod` stands for (Cmd on a Mac, Ctrl
/// elsewhere) is written as `Mod`, so the file means the same on every OS.
/// GPUI's names for the Windows or Super key, `win` and `super`, are
/// written as `Win`.
pub fn written(gpui: &str) -> String {
    let mut rest = gpui;
    let (mut ctrl, mut alt, mut cmd, mut shift) = (false, false, false, false);
    // A `-` at the end, or alone, is the key.
    while let Some((name, after)) = rest.split_once('-').filter(|(_, after)| !after.is_empty()) {
        match name {
            "ctrl" => ctrl = true,
            "alt" => alt = true,
            "cmd" | "win" | "super" => cmd = true,
            "shift" => shift = true,
            _ => break,
        }
        rest = after;
    }
    let key = match rest {
        "pageup" => "PageUp".to_owned(),
        "pagedown" => "PageDown".to_owned(),
        "escape" => "Esc".to_owned(),
        name if NAMED.contains(&name) || is_function_key(name) => {
            let mut letters = name.chars();
            letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect())
                .unwrap_or_default()
        }
        key => key.to_uppercase(),
    };
    let mac = cfg!(target_os = "macos");
    let mut written = String::new();
    for (on, name) in [
        (if mac { cmd } else { ctrl }, "Mod"),
        (mac && ctrl, "Ctrl"),
        (alt, "Alt"),
        (shift, "Shift"),
        (!mac && cmd, "Win"),
    ] {
        if on {
            written.push_str(name);
            written.push('+');
        }
    }
    written.push_str(&key);
    written
}

/// `written` split at `joiner` into the modifiers and the key; a `joiner`
/// alone, or doubled at the end, is the key itself, and one at the end
/// leaves the key empty.
fn split(written: &str, joiner: char) -> (Vec<&str>, &str) {
    if written.len() == 1 && written.starts_with(joiner) {
        return (Vec::new(), written);
    }
    let doubled = format!("{joiner}{joiner}");
    if let Some(rest) = written.strip_suffix(doubled.as_str()) {
        return (rest.split(joiner).collect(), &written[rest.len() + 1..]);
    }
    if let Some(rest) = written.strip_suffix(joiner) {
        return (rest.split(joiner).collect(), "");
    }
    match written.rsplit_once(joiner) {
        Some((modifiers, key)) => (modifiers.split(joiner).collect(), key),
        None => (Vec::new(), written),
    }
}

enum Modifier {
    Ctrl,
    Alt,
    Cmd,
    Shift,
}

/// The modifier `written` names, in any case; `Mod` is Cmd on a Mac and Ctrl elsewhere.
fn modifier(written: &str) -> Option<Modifier> {
    Some(match written.to_lowercase().as_str() {
        "ctrl" | "control" => Modifier::Ctrl,
        "alt" | "option" | "opt" => Modifier::Alt,
        "cmd" | "command" | "super" | "win" | "meta" => Modifier::Cmd,
        "shift" => Modifier::Shift,
        "mod" | "secondary" if cfg!(target_os = "macos") => Modifier::Cmd,
        "mod" | "secondary" => Modifier::Ctrl,
        _ => return None,
    })
}

/// The keys known by name, besides F1 to F35 and single characters.
const NAMED: &[&str] = &[
    "enter",
    "tab",
    "space",
    "backspace",
    "delete",
    "insert",
    "escape",
    "left",
    "right",
    "up",
    "down",
    "home",
    "end",
    "pageup",
    "pagedown",
];

/// Whether `name` is F1 to F35.
fn is_function_key(name: &str) -> bool {
    name.strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=35).contains(&n))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOD: &str = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };

    #[test]
    fn keys_are_written_as_the_palette_shows_them() {
        assert_eq!(gpui("Ctrl+Shift+N").unwrap(), "ctrl-shift-n");
        assert_eq!(gpui("F2").unwrap(), "f2");
        assert_eq!(gpui("Alt+C").unwrap(), "alt-c");
        assert_eq!(gpui("Shift+Delete").unwrap(), "shift-delete");
    }

    #[test]
    fn any_case_will_do() {
        assert_eq!(gpui("ctrl+shift+n").unwrap(), "ctrl-shift-n");
        assert_eq!(gpui("CTRL+F5").unwrap(), "ctrl-f5");
    }

    #[test]
    fn mod_is_cmd_on_a_mac_and_ctrl_elsewhere() {
        assert_eq!(gpui("Mod+D").unwrap(), format!("{MOD}-d"));
        assert_eq!(gpui("Mod+Shift+P").unwrap(), format!("{MOD}-shift-p"));
    }

    #[test]
    fn modifiers_come_in_gpuis_order_whatever_the_order_written() {
        assert_eq!(gpui("Shift+Alt+Ctrl+X").unwrap(), "ctrl-alt-shift-x");
        assert_eq!(gpui("Shift+Cmd+G").unwrap(), "cmd-shift-g");
    }

    #[test]
    fn modifiers_have_their_other_names() {
        assert_eq!(gpui("Control+A").unwrap(), "ctrl-a");
        assert_eq!(gpui("Option+C").unwrap(), "alt-c");
        assert_eq!(gpui("Command+C").unwrap(), "cmd-c");
        assert_eq!(gpui("Win+E").unwrap(), "cmd-e");
        assert_eq!(gpui("Super+E").unwrap(), "cmd-e");
    }

    #[test]
    fn keys_have_their_short_names() {
        assert_eq!(gpui("Del").unwrap(), "delete");
        assert_eq!(gpui("Esc").unwrap(), "escape");
        assert_eq!(gpui("Return").unwrap(), "enter");
        assert_eq!(gpui("Ins").unwrap(), "insert");
        assert_eq!(gpui("PgUp").unwrap(), "pageup");
        assert_eq!(gpui("Page Down").unwrap(), "pagedown");
        assert_eq!(gpui("Space").unwrap(), "space");
        assert_eq!(gpui("Backspace").unwrap(), "backspace");
    }

    #[test]
    fn plus_and_minus_can_be_the_key() {
        assert_eq!(gpui("Ctrl++").unwrap(), "ctrl-+");
        assert_eq!(gpui("Ctrl+-").unwrap(), "ctrl--");
        assert_eq!(gpui("+").unwrap(), "+");
        assert_eq!(gpui("-").unwrap(), "-");
        assert_eq!(gpui("*").unwrap(), "*");
    }

    #[test]
    fn gpuis_own_spelling_is_taken_too() {
        assert_eq!(gpui("ctrl-shift-n").unwrap(), "ctrl-shift-n");
        assert_eq!(gpui("cmd-alt-c").unwrap(), "alt-cmd-c");
        assert_eq!(gpui("ctrl--").unwrap(), "ctrl--");
        assert_eq!(gpui("secondary-d").unwrap(), format!("{MOD}-d"));
    }

    #[test]
    fn keys_are_written_back_as_people_write_them() {
        assert_eq!(written("f2"), "F2");
        assert_eq!(written("alt-c"), "Alt+C");
        assert_eq!(written("shift-delete"), "Shift+Delete");
        assert_eq!(written("pageup"), "PageUp");
        assert_eq!(written("escape"), "Esc");
        assert_eq!(written("?"), "?");
        assert_eq!(written("space"), "Space");
    }

    #[test]
    fn the_main_modifier_is_written_as_mod_so_the_file_works_on_every_os() {
        assert_eq!(written(&format!("{MOD}-shift-n")), "Mod+Shift+N");
        assert_eq!(
            written(&format!("{MOD}-alt-backspace")),
            "Mod+Alt+Backspace"
        );
        if cfg!(target_os = "macos") {
            assert_eq!(written("ctrl-d"), "Ctrl+D");
        } else {
            assert_eq!(written("cmd-d"), "Win+D");
            assert_eq!(written("win-d"), "Win+D");
            assert_eq!(written("super-d"), "Win+D");
        }
    }

    #[test]
    fn written_keys_read_back_as_the_same_key() {
        for key in [
            "f2",
            "ctrl-shift-n",
            "ctrl-alt-cmd-shift-x",
            "alt-cmd-backspace",
            "ctrl-+",
            "ctrl--",
            "+",
            "-",
            "cmd->",
            "shift-pagedown",
            "?",
        ] {
            assert_eq!(gpui(&written(key)).unwrap(), key, "{}", written(key));
        }
    }

    #[test]
    fn what_cant_be_read_says_why() {
        assert_eq!(gpui("").unwrap_err(), "no key given");
        assert_eq!(
            gpui("Ctrl+").unwrap_err(),
            "\"Ctrl+\" has no key after Ctrl"
        );
        assert_eq!(
            gpui("Hyper+A").unwrap_err(),
            "\"Hyper+A\": Hyper isn't a modifier"
        );
        assert_eq!(
            gpui("Ctrl+Foo").unwrap_err(),
            "\"Ctrl+Foo\": Foo isn't a key"
        );
        assert_eq!(
            gpui("Ctrl+K Ctrl+C").unwrap_err(),
            "\"Ctrl+K Ctrl+C\": one key at a time"
        );
        assert_eq!(
            gpui("Ctrl+A+B").unwrap_err(),
            "\"Ctrl+A+B\": A isn't a modifier"
        );
    }
}
