//! The update check: asking GitHub for spud's latest release, so the footer
//! can tell the user when a newer version is out, until they hide that
//! version.

use std::{sync::Arc, time::Duration};

use crate::settings::Store;
use gpui_kit::{
    component::{ActiveTheme as _, h_flex},
    *,
};
use spud_core::{
    settings::CHECK_UPDATES,
    t,
    update::{self, Version},
};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

actions!(update, [CheckForUpdates]);

/// spud's latest published release: drafts and pre-releases never count.
#[derive(Debug, Clone, PartialEq)]
pub struct Latest {
    pub version: Version,
    /// Its page on GitHub, with the release notes and the downloads: always
    /// under spud's own releases, whatever the answer names.
    pub url: SharedString,
}

/// Asks for the latest release, waiting for the answer: `Err` holds the
/// reason to show the user.
pub type Fetch = Arc<dyn Fn() -> Result<Latest, String> + Send + Sync>;

/// Where the update check asks, and whether it asks by itself. Without one,
/// as in tests that don't set it, spud never asks anyone.
pub struct Source {
    pub fetch: Fetch,
    /// Whether spud checks at launch and every day, as the setting allows;
    /// otherwise only the palette's command asks.
    pub automatic: bool,
}

impl Global for Source {}

/// Has the update check ask GitHub, by itself only in release builds, so
/// that `cargo run` never reaches GitHub uninvited.
pub fn init(cx: &mut App) {
    cx.set_global(Source {
        fetch: Arc::new(fetch_github),
        automatic: !cfg!(debug_assertions),
    });
}

/// The version of the spud that's running.
pub fn running() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the workspace version is MAJOR.MINOR.PATCH")
}

/// How often spud asks again while it stays open.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// GitHub's answer to "which is spud's latest release?"; it never names a
/// draft or a pre-release.
const LATEST: &str = "https://api.github.com/repos/andriykohut/spud/releases/latest";

/// How long the whole request may take.
const TIMEOUT: Duration = Duration::from_secs(15);

/// Asks GitHub for spud's latest release, checking its certificate against
/// the system's own.
fn fetch_github() -> Result<Latest, String> {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        // rustls deprecates ring for lacking post-quantum key exchange, which guards nothing
        // here: the answer is a public list of releases.
        .unversioned_rustls_crypto_provider(Arc::new(
            #[allow(deprecated)]
            rustls::crypto::ring::default_provider(),
        ))
        .build();
    let agent: Agent = Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(TIMEOUT))
        .build()
        .into();
    let body = agent
        .get(LATEST)
        // GitHub refuses requests without one.
        .header("User-Agent", format!("spud/{}", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(reason)?
        .body_mut()
        .read_to_string()
        .map_err(reason)?;
    latest_from_json(&body)
}

/// Why the request failed, in words for the status line.
fn reason(error: ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => t!("update-timed-out"),
        ureq::Error::StatusCode(code) => t!("update-answered", code = code),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            t!("update-unreachable")
        }
        other => other.to_string(),
    }
}

/// What spud knows of its releases: the latest one GitHub named and the one
/// whose notice the user hid. While [`Source::automatic`] and the
/// [`CHECK_UPDATES`] setting is on, it asks at once and then every [`EVERY`];
/// turning the setting on asks at once.
pub struct Updates {
    latest: Option<Latest>,
    hidden: Option<Version>,
    /// The checks it makes by itself, while it makes them.
    automatic: Option<Task<()>>,
}

impl Updates {
    /// `hidden` is the version the user hid before, as remembered; one that
    /// doesn't read as a version hides nothing.
    pub fn new(hidden: Option<&str>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            latest: None,
            hidden: hidden.and_then(Version::parse),
            automatic: None,
        };
        this.follow_setting(cx);
        cx.observe_global::<Store>(Self::follow_setting).detach();
        this
    }

    /// Starts or stops the checks it makes by itself as the setting says.
    fn follow_setting(&mut self, cx: &mut Context<Self>) {
        let on = cx
            .try_global::<Source>()
            .is_some_and(|source| source.automatic)
            && Store::get(cx).switch(&CHECK_UPDATES);
        if on && self.automatic.is_none() {
            self.automatic = Some(Self::keep_checking(cx));
        } else if !on {
            self.automatic = None;
        }
    }

    /// Checks now, then again every [`EVERY`], for as long as the task lives.
    fn keep_checking(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(check) = this.update(cx, |this, cx| this.check(cx)) else {
                    return;
                };
                // A failed check says nothing; the next one may get through.
                check.await.ok();
                cx.background_executor().timer(EVERY).await;
            }
        })
    }

    /// Asks for the latest release off the UI thread. What it names becomes
    /// the latest known; a failure leaves what was known before. Without a
    /// [`Source`], fails without asking anyone.
    pub fn check(&mut self, cx: &mut Context<Self>) -> Task<Result<Latest, String>> {
        let Some(source) = cx.try_global::<Source>() else {
            return Task::ready(Err(t!("update-no-way")));
        };
        let fetch = source.fetch.clone();
        let asked = cx.background_spawn(async move { fetch() });
        cx.spawn(async move |this, cx| {
            let latest = asked.await?;
            this.update(cx, |this, cx| {
                this.latest = Some(latest.clone());
                cx.notify();
            })
            .ok();
            Ok(latest)
        })
    }

    /// The release the footer tells of: the latest known, when it's newer
    /// than the running spud and than the hidden version.
    pub fn shown(&self) -> Option<&Latest> {
        (self.latest.as_ref())
            .filter(|latest| update::shows(latest.version, running(), self.hidden))
    }

    /// The version whose notice the user hid.
    pub fn hidden(&self) -> Option<Version> {
        self.hidden
    }

    /// Hides the notice until a newer release than the one it tells of.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        if let Some(latest) = self.shown() {
            self.hidden = Some(latest.version);
            cx.notify();
        }
    }
}

// The notice's gaps at the default text size, scaled with it: between its
// words, and before its `×`.
const WORD_GAP: f32 = 5.;
const CROSS_GAP: f32 = 8.;

/// The footer's notice of a newer release, `spud 0.3.0 is out ×`, drawn in
/// the font the footer gives it: clicking the words opens the release's
/// page, clicking `×` hides it. `None` while there's nothing to tell.
pub fn notice(updates: &Entity<Updates>, cx: &App) -> Option<AnyElement> {
    let latest = updates.read(cx).shown()?.clone();
    let theme = cx.theme();
    let foreground = theme.foreground;
    let version = latest.version.to_string();
    let words = h_flex()
        .id("update-notice")
        .aria_label(t!("update-notice", version = version.as_str()))
        .gap(crate::theme::scaled(WORD_GAP))
        .cursor_pointer()
        .text_color(theme.muted_foreground)
        .hover(move |this| this.text_color(foreground))
        .child("spud")
        .child(div().text_color(theme.blue).child(version))
        .child(t!("update-is-out"))
        .on_click(move |_, _, cx| cx.open_url(&latest.url))
        .test_support();
    let cross = div()
        .id("update-hide")
        .aria_label(t!("update-hide"))
        .cursor_pointer()
        .text_color(rgb(crate::theme::tones(cx).faint))
        .hover(move |this| this.text_color(foreground))
        .child("\u{d7}")
        .on_click({
            let updates = updates.clone();
            move |_, _, cx| updates.update(cx, |updates, cx| updates.hide(cx))
        })
        .test_support();
    Some(
        h_flex()
            .flex_none()
            .gap(crate::theme::scaled(CROSS_GAP))
            .child(words)
            .child(cross)
            .into_any_element(),
    )
}

/// How wide [`notice`] draws, given the width `text` takes in the footer's
/// font; `None` while there's nothing to tell.
pub fn notice_width(
    updates: &Entity<Updates>,
    text: impl Fn(&str) -> Pixels,
    window: &Window,
    cx: &App,
) -> Option<Pixels> {
    let latest = updates.read(cx).shown()?;
    let gaps =
        crate::theme::scaled_px(WORD_GAP, window) * 2. + crate::theme::scaled_px(CROSS_GAP, window);
    Some(
        text("spud")
            + text(&latest.version.to_string())
            + text(&t!("update-is-out"))
            + text("\u{d7}")
            + gaps,
    )
}

/// The latest release in the body of GitHub's `releases/latest` answer;
/// `Err` with the reason to show when the body isn't a release with a
/// version tag.
fn latest_from_json(body: &str) -> Result<Latest, String> {
    let read = || -> Option<Version> {
        let release: serde_json::Value = serde_json::from_str(body).ok()?;
        Version::from_tag(release.get("tag_name")?.as_str()?)
    };
    let version = read().ok_or_else(|| t!("update-unreadable"))?;
    // Made rather than read from the answer: `open_url` runs whatever it's
    // given on Windows, and a proxy with a root the system trusts can rewrite it.
    let url = format!("https://github.com/andriykohut/spud/releases/tag/v{version}");
    Ok(Latest {
        version,
        url: url.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_latest_release_reads_from_githubs_answer() {
        let body = r#"{"tag_name":"v0.3.0","html_url":"https://github.com/andriykohut/spud/releases/tag/v0.3.0","draft":false}"#;

        assert_eq!(
            latest_from_json(body),
            Ok(Latest {
                version: Version {
                    major: 0,
                    minor: 3,
                    patch: 0
                },
                url: "https://github.com/andriykohut/spud/releases/tag/v0.3.0".into(),
            })
        );
    }

    #[test]
    fn the_release_page_is_spuds_own_whatever_the_answer_names() {
        let body = r#"{"tag_name":"v0.3.0","html_url":"file:///C:/Windows/System32/calc.exe"}"#;

        assert_eq!(
            latest_from_json(body).map(|latest| latest.url),
            Ok("https://github.com/andriykohut/spud/releases/tag/v0.3.0".into())
        );
    }

    #[test]
    fn an_answer_that_isnt_a_release_is_an_error() {
        for body in [
            r#"{"html_url":"https://github.com/andriykohut/spud/releases/tag/v0.3.0"}"#,
            r#"{"tag_name":"nightly","html_url":"https://github.com/andriykohut/spud/releases/tag/nightly"}"#,
            r#"{"message":"API rate limit exceeded"}"#,
            "<html><body>Sign in to the Wi-Fi</body></html>",
        ] {
            assert_eq!(
                latest_from_json(body),
                Err("couldn't read the latest version".into()),
                "{body}"
            );
        }
    }
}
