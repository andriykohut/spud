//! spud's words in each language it speaks. The text lives in one Fluent file per language
//! (`crates/core/locales/<code>.ftl`), built into the binary; code asks for a message by its id,
//! and plural forms and word order are the file's business, following the language's own rules.
//! A message a language's file lacks shows in English.

use fluent_bundle::FluentResource;
use fluent_bundle::concurrent::FluentBundle;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

pub use fluent_bundle::FluentArgs;

/// A language spud's text can be shown in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    English,
    Ukrainian,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Ukrainian];

    /// The language's code, as the settings file and the message files name it.
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Ukrainian => "uk",
        }
    }

    /// The language a locale tag such as `uk-UA` or `uk_UA.UTF-8` names: one of spud's own,
    /// or English for a language spud doesn't speak.
    pub fn from_tag(tag: &str) -> Language {
        let subtag = tag.split(['-', '_', '.', '@']).next().unwrap_or_default();
        Language::ALL
            .into_iter()
            .find(|l| subtag.eq_ignore_ascii_case(l.code()))
            .unwrap_or(Language::English)
    }
}

/// The OS's locale tag, such as `uk-UA`, or on Linux maybe `uk_UA.UTF-8`; `None` when it names
/// none.
pub fn os_locale() -> Option<String> {
    sys_locale::get_locale()
}

static LANGUAGE: AtomicU8 = AtomicU8::new(Language::English as u8);

/// Makes `language` the one [`t!`](crate::t) shows, for the whole process.
pub fn set_language(language: Language) {
    LANGUAGE.store(language as u8, Ordering::Relaxed);
}

/// The language [`t!`](crate::t) shows: English until [`set_language`] picks another.
pub fn language() -> Language {
    Language::ALL[LANGUAGE.load(Ordering::Relaxed) as usize]
}

fn source(language: Language) -> &'static str {
    match language {
        Language::English => include_str!("../locales/en.ftl"),
        Language::Ukrainian => include_str!("../locales/uk.ftl"),
    }
}

static BUNDLES: LazyLock<Vec<FluentBundle<FluentResource>>> = LazyLock::new(|| {
    Language::ALL
        .map(|language| {
            let resource = FluentResource::try_new(source(language).to_string())
                .unwrap_or_else(|(_, errors)| panic!("{}.ftl: {errors:?}", language.code()));
            let mut bundle = FluentBundle::new_concurrent(vec![language.code().parse().unwrap()]);
            // Fluent wraps each argument in bidi isolation marks by default; they'd end up in
            // copied text and in what a screen reader says.
            bundle.set_use_isolating(false);
            bundle
                .add_resource(resource)
                .expect("message ids are unique");
            bundle
        })
        .into()
});

/// Returns message `id` in `language`, with `args` filled in. `id` names a message, or one of its
/// attributes as `message.attribute`. Every message also gets `$os`, the OS spud runs on
/// (`windows`, `macos`, `linux`), so it can say Recycle Bin on Windows and Trash elsewhere.
/// A message `language` lacks shows in English; one English lacks too is a bug: it fails
/// debug builds and shows as its id in release builds.
pub fn text(language: Language, id: &str, args: Option<&FluentArgs>) -> String {
    let mut all = FluentArgs::new();
    all.set("os", std::env::consts::OS);
    for (name, value) in args.into_iter().flat_map(FluentArgs::iter) {
        all.set(name, value.clone());
    }
    let (message, attribute) = match id.split_once('.') {
        Some((message, attribute)) => (message, Some(attribute)),
        None => (id, None),
    };
    for language in [language, Language::English] {
        let bundle = &BUNDLES[language as usize];
        let Some(found) = bundle.get_message(message) else {
            continue;
        };
        let pattern = match attribute {
            Some(attribute) => found.get_attribute(attribute).map(|a| a.value()),
            None => found.value(),
        };
        if let Some(pattern) = pattern {
            return bundle
                .format_pattern(pattern, Some(&all), &mut Vec::new())
                .into_owned();
        }
    }
    debug_assert!(false, "en.ftl has no message {id}");
    id.to_string()
}

/// Returns what went wrong in `error`, in the current language: spud's own words for an
/// archive's [`Problem`](crate::archive::Problem), naming the archive by its file name, and for
/// the system's most common errors (not there, access denied, disk full, already there,
/// read-only, in use), and the system's own text for the rest. An error made with a message of
/// its own shows that message.
pub fn error_text(error: &std::io::Error) -> String {
    use crate::archive::Problem;
    use std::io::ErrorKind::*;
    let name = |archive: &std::path::Path| {
        let name = archive.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    match crate::archive::problem(error) {
        Some(Problem::NeedsPassword(archive)) => {
            return crate::t!("archive-needs-password", name = name(archive));
        }
        Some(Problem::WrongPassword(_)) => return crate::t!("archive-wrong-password"),
        Some(Problem::Unreadable(archive, reason)) => {
            return crate::t!(
                "archive-unreadable",
                name = name(archive),
                reason = reason.clone()
            );
        }
        None => {}
    }
    if error.get_ref().is_some() {
        return error.to_string();
    }
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION, which std leaves uncategorized.
    let in_use = cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33));
    // ERROR_PATH_NOT_FOUND, ERROR_INVALID_DRIVE, ERROR_BAD_NETPATH and ERROR_BAD_NET_NAME are
    // NotFound too, but miss a folder, drive or share on the way, not the item itself.
    let on_the_way = cfg!(windows) && matches!(error.raw_os_error(), Some(3 | 15 | 53 | 67));
    let id = match error.kind() {
        _ if in_use => "error-in-use",
        NotFound if !on_the_way => "error-not-found",
        PermissionDenied => "error-access-denied",
        StorageFull | QuotaExceeded => "error-disk-full",
        AlreadyExists => "error-already-exists",
        ReadOnlyFilesystem => "error-read-only",
        ResourceBusy | ExecutableFileBusy => "error-in-use",
        _ => return error.to_string(),
    };
    text(language(), id, None)
}

/// Returns message `id` in the current language: `t!("id")`, or with arguments,
/// `t!("id", count = n, name = name)`. Argument names are the message's variables.
#[macro_export]
macro_rules! t {
    ($id:expr) => {
        $crate::i18n::text($crate::i18n::language(), $id, None)
    };
    ($id:expr, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::i18n::FluentArgs::new();
        $(args.set(stringify!($name), $value);)+
        $crate::i18n::text($crate::i18n::language(), $id, Some(&args))
    }};
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluent_syntax::ast;
    use std::collections::{BTreeMap, BTreeSet};

    fn count(language: Language, id: &str, count: u32) -> String {
        let mut args = FluentArgs::new();
        args.set("count", count);
        text(language, id, Some(&args))
    }

    #[test]
    fn language_tags_map_to_spuds_languages() {
        for tag in ["uk", "uk-UA", "uk_UA.UTF-8", "UK"] {
            assert_eq!(Language::from_tag(tag), Language::Ukrainian, "{tag}");
        }
        for tag in ["en-US", "ru-UA", "C", "POSIX", ""] {
            assert_eq!(Language::from_tag(tag), Language::English, "{tag}");
        }
    }

    #[test]
    fn ukrainian_counts_take_three_forms() {
        let shown = [1, 2, 5, 11, 21, 22].map(|n| count(Language::Ukrainian, "test-files", n));
        assert_eq!(
            shown,
            [
                "1 файл",
                "2 файли",
                "5 файлів",
                "11 файлів",
                "21 файл",
                "22 файли"
            ]
        );
    }

    #[test]
    fn a_message_can_name_the_os() {
        let os = text(Language::English, "test-os", None);
        assert_eq!(os, std::env::consts::OS);
    }

    #[test]
    fn arguments_show_as_written() {
        let mut args = FluentArgs::new();
        args.set("name", "{ $count }.txt");
        let shown = text(Language::English, "test-named", Some(&args));
        assert!(shown.contains("{ $count }.txt"), "{shown}");
        assert!(!shown.contains(['\u{2068}', '\u{2069}']), "{shown:?}");
    }

    #[cfg(windows)]
    #[test]
    fn in_use_on_windows() {
        let shown = error_text(&std::io::Error::from_raw_os_error(32));
        assert_eq!(shown, text(Language::English, "error-in-use", None));
    }

    /// A missing folder, drive or share on the way says which; "it isn't there" would point
    /// at the item being copied.
    #[cfg(windows)]
    #[test]
    fn a_missing_path_drive_or_share_keeps_the_systems_words() {
        for code in [3, 15, 53, 67] {
            let error = std::io::Error::from_raw_os_error(code);
            assert_eq!(error_text(&error), error.to_string(), "{code}");
        }
    }

    #[test]
    fn an_archive_problem_names_the_archive_by_its_name() {
        let archive = std::path::Path::new("backup").join("photos.zip");
        let error = std::io::Error::other(crate::archive::Problem::NeedsPassword(archive));
        assert_eq!(error_text(&error), "photos.zip needs a password");
    }

    /// Each message's attribute names and the variables it uses anywhere.
    type Shape = (BTreeSet<String>, BTreeSet<String>);

    fn shapes(file: &str, source: &str) -> BTreeMap<String, Shape> {
        let resource = fluent_syntax::parser::parse(source)
            .unwrap_or_else(|(_, errors)| panic!("{file} doesn't parse: {errors:?}"));
        let mut shapes = BTreeMap::new();
        for entry in resource.body {
            match entry {
                ast::Entry::Message(message) => {
                    let mut variables = BTreeSet::new();
                    message
                        .value
                        .iter()
                        .for_each(|p| pattern(p, &mut variables));
                    let attributes = message.attributes.iter().map(|a| {
                        pattern(&a.value, &mut variables);
                        a.id.name.to_string()
                    });
                    let attributes = attributes.collect();
                    shapes.insert(message.id.name.to_string(), (attributes, variables));
                }
                ast::Entry::Junk { content } => panic!("{file} doesn't parse: {content}"),
                _ => {}
            }
        }
        shapes
    }

    fn pattern(pattern: &ast::Pattern<&str>, variables: &mut BTreeSet<String>) {
        for element in &pattern.elements {
            if let ast::PatternElement::Placeable { expression } = element {
                self::expression(expression, variables);
            }
        }
    }

    fn expression(expression: &ast::Expression<&str>, variables: &mut BTreeSet<String>) {
        match expression {
            ast::Expression::Select { selector, variants } => {
                inline(selector, variables);
                variants.iter().for_each(|v| pattern(&v.value, variables));
            }
            ast::Expression::Inline(e) => inline(e, variables),
        }
    }

    fn inline(expression: &ast::InlineExpression<&str>, variables: &mut BTreeSet<String>) {
        match expression {
            ast::InlineExpression::VariableReference { id } => {
                variables.insert(id.name.to_string());
            }
            ast::InlineExpression::Placeable { expression } => {
                self::expression(expression, variables)
            }
            ast::InlineExpression::FunctionReference { arguments, .. }
            | ast::InlineExpression::TermReference {
                arguments: Some(arguments),
                ..
            } => {
                arguments
                    .positional
                    .iter()
                    .for_each(|e| inline(e, variables));
                arguments
                    .named
                    .iter()
                    .for_each(|a| inline(&a.value, variables));
            }
            _ => {}
        }
    }

    #[test]
    fn every_language_has_every_message() {
        let english = shapes("en.ftl", source(Language::English));
        for language in Language::ALL {
            let file = format!("{}.ftl", language.code());
            let other = shapes(&file, source(language));
            let missing: Vec<_> = english
                .keys()
                .filter(|id| !other.contains_key(*id))
                .collect();
            let extra: Vec<_> = other
                .keys()
                .filter(|id| !english.contains_key(*id))
                .collect();
            assert!(missing.is_empty(), "{file} lacks {missing:?}");
            assert!(extra.is_empty(), "{file} has ids en.ftl lacks: {extra:?}");
            for (id, (attributes, variables)) in &other {
                let (english_attributes, english_variables) = &english[id];
                let mut english_variables = english_variables.clone();
                english_variables.insert("os".into());
                assert_eq!(attributes, english_attributes, "{file}: {id}'s attributes");
                let unknown: Vec<_> = variables.difference(&english_variables).collect();
                assert!(
                    unknown.is_empty(),
                    "{file}: {id} uses {unknown:?}, which en.ftl doesn't pass"
                );
            }
        }
    }
}
