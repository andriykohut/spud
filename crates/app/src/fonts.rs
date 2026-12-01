//! The font picker. Enter on a font's setting opens a list of the installed
//! fonts, each drawn in itself, over the panes, which are drawn in the
//! highlighted one as the highlight moves; only picking one writes it to the
//! settings file. Typing matches as in the palette.

use std::cmp::Reverse;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        ActiveTheme as _,
        command::{Command, CommandItem, CommandState},
        h_flex,
    },
    *,
};
use spud_core::settings::{BUNDLED_FONT, MONO_FONT, Setting, Value};

use crate::{palette, settings::Store, theme as ink, workspace::Workspace};

/// Whether text can be drawn in the font called `name`.
pub(crate) fn installed(name: &str, text_system: &TextSystem) -> bool {
    // Asked for a font that isn't there, or that has no Latin letters on a Mac, GPUI gives
    // another one.
    let given = text_system.resolve_font(&font(name.to_string()));
    text_system
        .get_font_for_id(given)
        .is_some_and(|given| given.family.eq_ignore_ascii_case(name))
}

/// Whether the installed font called `name` draws every letter equally wide.
fn fixed_width(name: &str, text_system: &TextSystem) -> bool {
    let id = text_system.resolve_font(&font(name.to_string()));
    let width = |letter| {
        let advance = text_system.advance(id, px(100.), letter).ok()?;
        Some(advance.width)
    };
    let narrow = width('i');
    narrow.is_some() && ['W', 'm', '.', '0'].map(width) == [narrow; 4]
}

/// The installed fonts to pick `setting` from, in order of name: all of them,
/// or for the monospaced font the fixed-width ones, and the `current` one in
/// any case. Looking at them all takes a while: each one is loaded.
fn choices(setting: &Setting, current: &str, text_system: &TextSystem) -> Vec<SharedString> {
    let any = setting.key != MONO_FONT.key;
    let mut names: Vec<SharedString> = (text_system.all_font_names().into_iter())
        .filter(|name| installed(name, text_system))
        .filter(|name| any || fixed_width(name, text_system))
        .map(SharedString::from)
        .collect();
    if !names.iter().any(|name| name.eq_ignore_ascii_case(current)) {
        names.push(current.to_string().into());
    }
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// An open picker.
pub struct Picker {
    state: Entity<CommandState>,
    setting: &'static Setting,
    /// The font the setting had when the picker opened.
    current: String,
    /// The fonts to pick from; `None` while they're looked for.
    fonts: Option<Vec<SharedString>>,
    query: String,
    /// The fonts as listed, so a picked row maps back to its font.
    shown: Vec<SharedString>,
    /// Where the focus was when it opened, and goes back to.
    pub origin: FocusHandle,
    pub window: AnyWindowHandle,
    _looking: Task<()>,
    _focus_out: Subscription,
}

impl Picker {
    /// Opens a picker, focused, for `setting`, which is a font; it closes
    /// itself when focus moves elsewhere. The fonts are looked for off the
    /// UI thread.
    pub fn open(
        setting: &'static Setting,
        origin: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let field = state.focus_handle(cx);
        field.focus(window, cx);
        let focus_out = Workspace::close_on_focus_out(&field, Workspace::close_fonts, window, cx);
        let current = Store::get(cx).font(setting);
        let found = cx.background_executor().spawn({
            let (current, text_system) = (current.clone(), cx.text_system().clone());
            async move { choices(setting, &current, &text_system) }
        });
        let looking = cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                if let Some(picker) = &mut this.fonts {
                    picker.fonts = Some(found);
                    picker.list(cx);
                    cx.notify();
                }
            })
            .ok();
        });
        Self {
            state,
            setting,
            current,
            fonts: None,
            query: String::new(),
            shown: Vec::new(),
            origin,
            window: window.window_handle(),
            _looking: looking,
            _focus_out: focus_out,
        }
    }

    /// Lists the fonts matching what's typed, and draws spud in the first,
    /// which the list highlights.
    fn list(&mut self, cx: &mut App) {
        let fonts = self.fonts.as_deref().unwrap_or_default();
        self.shown = ranked(fonts, &self.query, &self.current);
        self.draw_in(0, cx);
    }

    /// Draws spud in the font in `row`; with none there, in the settings' one.
    fn draw_in(&self, row: usize, cx: &mut App) {
        let font = self.shown.get(row).cloned();
        ink::try_font(font.map(|font| (self.setting, font)), cx);
    }

    /// Sets the setting to the font in `row`.
    pub fn pick(&self, row: usize, cx: &mut App) {
        if let Some(font) = self.shown.get(row) {
            Store::set(self.setting, Value::Font(font.to_string()), cx);
        }
    }

    /// The picker, listing the fonts matching what's typed, best first, with
    /// a line under them naming its keys.
    pub fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> impl IntoElement + use<> {
        let tones = ink::tones(cx);
        let background = cx.theme().background;
        let items = self.shown.iter().enumerate().map(|(i, name)| {
            let name = name.clone();
            let bundled = name.as_str() == BUNDLED_FONT;
            CommandItem::new().label(name.clone()).child(move |_, _| {
                h_flex()
                    .id(("font", i))
                    .aria_label(name.clone())
                    .w_full()
                    .gap(ink::scaled(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(name.clone())
                            .child(name.clone()),
                    )
                    .when(bundled, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .text_color(rgb(tones.faint))
                                .child("default"),
                        )
                    })
                    .test_support()
            })
        });
        let none = match self.fonts {
            None => "Looking for fonts…",
            Some(_) => "No fonts match",
        };
        let keys = if cfg!(target_os = "macos") {
            "⏎ use · Esc cancel"
        } else {
            "Enter use · Esc cancel"
        };
        let placeholder = if self.setting.key == MONO_FONT.key {
            "Font for sizes, dates, keys and code"
        } else {
            "Font for names, labels and menus"
        };
        let this = cx.entity().downgrade();
        let (on_query, on_select, on_confirm, on_cancel) =
            (this.clone(), this.clone(), this.clone(), this);
        ink::popup_layer(
            div()
                .id("font-picker")
                .aria_label(placeholder)
                .occlude()
                .w(ink::scaled(420.))
                .min_w_0()
                .map(|picker| ink::popup_over(picker, self.setting.label, background, cx))
                .child(
                    ink::popup_list(Command::new(&self.state), window, cx)
                        .filterable(false)
                        .placeholder(placeholder)
                        .items(items)
                        .empty(move |_, _, _| {
                            div()
                                .id("fonts-none")
                                .aria_label(none)
                                // In line with the rows' text.
                                .px(ink::scaled(6.))
                                .text_color(rgb(tones.faint))
                                .child(none)
                                .test_support()
                        })
                        .footer(move |_, _, cx| {
                            div()
                                .px(ink::scaled(12.))
                                .pt(ink::scaled(6.))
                                .child(ink::hints(keys, cx))
                        })
                        .on_query(move |query, _, cx| {
                            let query = query.to_string();
                            on_query
                                .update(cx, |this, cx| {
                                    if let Some(picker) = &mut this.fonts {
                                        picker.query = query;
                                        picker.list(cx);
                                        cx.notify();
                                    }
                                })
                                .ok();
                        })
                        .on_select(move |row, _, cx| {
                            on_select
                                .update(cx, |this, cx| {
                                    if let Some(picker) = &this.fonts {
                                        picker.draw_in(row.row, cx);
                                    }
                                })
                                .ok();
                        })
                        .on_confirm(move |row, _, cx| {
                            on_confirm
                                .update(cx, |this, cx| {
                                    if let Some(picker) = &this.fonts {
                                        picker.pick(row.row, cx);
                                    }
                                    this.close_fonts(cx);
                                })
                                .ok();
                        })
                        .on_cancel(move |window, cx| {
                            let this = on_cancel.clone();
                            // The picker is mid-update here; it goes once that's over.
                            window.defer(cx, move |_, cx| {
                                this.update(cx, |this, cx| this.close_fonts(cx)).ok();
                            });
                        }),
                )
                .test_support(),
            cx,
        )
        // What's behind shows the font, so it isn't dimmed; a click there closes the picker.
        .bg(transparent_black())
        .occlude()
        .on_any_mouse_down(cx.listener(|this, _, _, cx| this.close_fonts(cx)))
    }
}

/// The fonts matching `query`, best match first, equal matches in their
/// order; with nothing typed, all of them with `current` first.
fn ranked(fonts: &[SharedString], query: &str, current: &str) -> Vec<SharedString> {
    let mut ranked: Vec<(i32, bool, &SharedString)> = fonts
        .iter()
        .filter_map(|font| {
            let is_current = query.is_empty() && font.eq_ignore_ascii_case(current);
            Some((palette::score(query, font)?, is_current, font))
        })
        .collect();
    ranked.sort_by_key(|&(score, is_current, _)| Reverse((score, is_current)));
    ranked
        .into_iter()
        .map(|(_, _, font)| font.clone())
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{borrow::Cow, sync::Arc};

    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; plain tests need the built-in one.
    use ::core::prelude::v1::test;

    /// The fonts [`with_fonts`] has, and whether each is fixed-width.
    const FONTS: [(&str, bool); 3] = [
        ("Broad Serif", false),
        (BUNDLED_FONT, true),
        ("Typewriter", true),
    ];

    /// A text system with [`FONTS`], a symbol font it lists but can't draw
    /// text in, and a stand-in for any font it hasn't.
    struct Fake;

    impl PlatformTextSystem for Fake {
        fn add_fonts(&self, _: Vec<Cow<'static, [u8]>>) -> Result<()> {
            Ok(())
        }

        fn all_font_names(&self) -> Vec<String> {
            let mut names = FONTS.map(|(name, _)| name.to_string()).to_vec();
            names.push("Symbols".into());
            names
        }

        fn font_id(&self, font: &Font) -> Result<FontId> {
            let at = FONTS.iter().position(|(name, _)| font.family == *name);
            match at {
                Some(at) => Ok(FontId(at)),
                None if font.family == "Helvetica" => Ok(FontId(FONTS.len())),
                None => Err(std::io::Error::other("no such font").into()),
            }
        }

        fn advance(&self, font: FontId, glyph: GlyphId) -> Result<Size<f32>> {
            let fixed = FONTS.get(font.0).is_some_and(|(_, fixed)| *fixed);
            Ok(size(if fixed { 600. } else { glyph.0 as f32 }, 0.))
        }

        fn glyph_for_char(&self, _: FontId, ch: char) -> Option<GlyphId> {
            Some(GlyphId(ch as u32))
        }

        fn font_metrics(&self, font: FontId) -> FontMetrics {
            NoopTextSystem.font_metrics(font)
        }

        fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> Result<Bounds<f32>> {
            NoopTextSystem.typographic_bounds(font, glyph)
        }

        fn glyph_raster_bounds(&self, glyph: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
            NoopTextSystem.glyph_raster_bounds(glyph)
        }

        fn rasterize_glyph(
            &self,
            glyph: &RenderGlyphParams,
            bounds: Bounds<DevicePixels>,
        ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
            NoopTextSystem.rasterize_glyph(glyph, bounds)
        }

        fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
            NoopTextSystem.layout_line(text, size, runs)
        }

        fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
            NoopTextSystem.recommended_rendering_mode(font, size)
        }
    }

    /// Runs `test` with [`FONTS`] installed.
    pub(crate) fn with_fonts(test: impl FnOnce(&mut TestAppContext)) {
        let dispatcher = TestDispatcher::new(0);
        let mut cx = TestAppContext::build_with_text_system(dispatcher, None, Arc::new(Fake));
        test(&mut cx);
        cx.run_until_parked();
        cx.quit();
    }

    fn names(fonts: Vec<SharedString>) -> Vec<String> {
        fonts.into_iter().map(Into::into).collect()
    }

    #[test]
    fn with_nothing_typed_the_current_font_comes_first() {
        let fonts = ["Avenir", "Inter", "Menlo"].map(SharedString::from);
        assert_eq!(
            names(ranked(&fonts, "", "inter")),
            ["Inter", "Avenir", "Menlo"]
        );
        assert_eq!(
            names(ranked(&fonts, "e", "Inter")),
            ["Avenir", "Inter", "Menlo"]
        );
    }
}
