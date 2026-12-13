//! Fonts, colour schemes and file icons.

use super::*;

/// A fresh folder holding one item of each kind the file list tells apart, which it
/// lists as: album, clip.mkv, code.rs, data.bin, pack.zip, photo.png, song.mp3, text.md.
fn kinds_dir(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("spud-pane-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("album")).unwrap();
    for file in [
        "clip.mkv",
        "code.rs",
        "data.bin",
        "pack.zip",
        "photo.png",
        "song.mp3",
        "text.md",
    ] {
        fs::write(root.join(file), "").unwrap();
    }
    root
}

impl Ui<'_> {
    /// The background spud is drawn on, in UI Kit's parts and in its own.
    fn background(&self) -> [Hsla; 2] {
        self.cx.update(|cx| {
            let own: Hsla = rgb(ink::tones(cx).background).into();
            [cx.theme().background, own]
        })
    }
}

impl Ui<'_> {
    /// Opens the font picker for the setting whose search `words` finds it alone.
    fn pick_font(&mut self, words: &str) -> &mut Self {
        self.press("secondary-,")
            .type_text(words)
            .press("down enter")
    }

    /// The fonts the open picker lists.
    fn fonts_listed(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                (0usize..)
                    .map_while(|ix| window.try_find(("font", ix)))
                    .map(|row| row.label().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap()
    }

    /// The fonts spud is drawn in: of names, and of sizes and dates.
    fn fonts(&self) -> [String; 2] {
        self.cx.read(|cx| {
            [&cx.theme().font_family, &cx.theme().mono_font_family].map(ToString::to_string)
        })
    }
}

#[test]
fn a_font_is_picked_from_those_that_draw_text_and_a_monospaced_one_from_the_fixed_width() {
    with_fonts(|cx| {
        let mut ui = Ui::open(cx, "fonts-listed");
        ui.pick_font("menus");
        assert_eq!(
            ui.fonts_listed(),
            [BUNDLED_FONT, "Broad Serif", "Typewriter"],
            "the one in use first"
        );
        ui.press("escape")
            .press("escape escape")
            .pick_font("monospaced");
        assert_eq!(ui.fonts_listed(), [BUNDLED_FONT, "Typewriter"]);
    });
}

#[test]
fn the_font_in_use_is_listed_even_when_it_isnt_fixed_width() {
    with_fonts(|cx| {
        let text = "[look]\nmono_font = \"Broad Serif\"\n";
        let mut ui = Ui::open_in_set(cx, sample_dir("fonts-by-hand"), text);
        ui.pick_font("monospaced");
        assert_eq!(
            ui.fonts_listed(),
            ["Broad Serif", BUNDLED_FONT, "Typewriter"]
        );
        assert_eq!(ui.fonts(), [BUNDLED_FONT, "Broad Serif"]);
    });
}

#[test]
fn the_highlighted_font_is_drawn_at_once_and_esc_goes_back() {
    with_fonts(|cx| {
        let mut ui = Ui::open(cx, "fonts-tried");
        ui.pick_font("monospaced").press("down");
        assert_eq!(ui.fonts(), [BUNDLED_FONT, "Typewriter"]);
        assert!(!ui.shows("settings"), "the panes show it");
        ui.press("escape");
        assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
        assert!(!ui.shows("font-picker"));
        assert_eq!(ui.settings_rows(), ["Monospaced font: JetBrains Mono NL"]);
        assert_eq!(ui.settings_file(), "");
        // The settings have the keyboard again.
        ui.press("enter");
        assert!(ui.shows("font-picker"));
    });
}

#[test]
fn enter_sets_the_highlighted_font_and_delete_puts_the_bundled_one_back() {
    with_fonts(|cx| {
        let mut ui = Ui::open(cx, "fonts-picked");
        ui.pick_font("monospaced").press("down enter");
        assert_eq!(ui.fonts(), [BUNDLED_FONT, "Typewriter"]);
        assert_eq!(ui.settings_rows(), ["Monospaced font: Typewriter"]);
        assert!(
            ui.settings_file()
                .contains("[look]\nmono_font = \"Typewriter\"\n"),
            "{}",
            ui.settings_file()
        );
        ui.press("delete");
        assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
        assert!(!ui.settings_file().contains("mono_font"));
    });
}

#[test]
fn typing_in_the_font_picker_draws_the_best_match_and_clearing_it_the_current_font() {
    with_fonts(|cx| {
        let mut ui = Ui::open(cx, "fonts-typed");
        ui.pick_font("menus").type_text("serif");
        assert_eq!(ui.fonts_listed(), ["Broad Serif"]);
        assert_eq!(ui.fonts(), ["Broad Serif", BUNDLED_FONT]);
        ui.type_text("zzz");
        assert_eq!(ui.label_of("fonts-none"), "No fonts match");
        assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
        ui.press("escape").press("down");
        assert_eq!(ui.fonts(), ["Broad Serif", BUNDLED_FONT]);
        ui.press("up");
        assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
    });
}

#[test]
fn a_click_beside_the_font_picker_goes_back_to_the_settings() {
    with_fonts(|cx| {
        let mut ui = Ui::open(cx, "fonts-click");
        let row = ui.label_bounds(("size", 2usize)).center().y;
        let before = ui.targets();
        ui.pick_font("monospaced").press("down");
        ui.cx
            .update_window(ui.window, |_, window, cx| {
                window.render_frame(cx);
                let position = point(px(60.), row);
                for event in [
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: NONE,
                        click_count: 1,
                        first_mouse: false,
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: NONE,
                        click_count: 1,
                    }),
                ] {
                    window.dispatch_event(event, cx);
                }
            })
            .unwrap();
        ui.cx.run_until_parked();
        assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
        assert!(ui.shows("settings"));
        assert_eq!(ui.targets(), before, "the click stays out of the pane");
        ui.press("enter");
        assert!(ui.shows("font-picker"), "the settings have the keyboard");
    });
}

#[test]
fn a_font_in_the_settings_file_is_drawn_from_the_start_and_in_any_scheme() {
    with_fonts(|cx| {
        let text = "[look]\nfont = \"Broad Serif\"\n";
        let mut ui = Ui::open_in_set(cx, sample_dir("fonts-start"), text);
        assert_eq!(ui.fonts(), ["Broad Serif", BUNDLED_FONT]);
        ui.edit_settings(&format!("{text}scheme = \"paper\"\n"));
        assert!(ui.until(|ui| ui.background() == [rgb(0xf6f4ef).into(); 2]));
        assert_eq!(ui.fonts(), ["Broad Serif", BUNDLED_FONT]);
    });
}

#[test]
fn a_font_in_the_settings_file_that_isnt_installed_is_told_of() {
    with_fonts(|cx| {
        let text = "[look]\nfont = \"Symbols\"\n";
        let mut ui = Ui::open_in_set(cx, sample_dir("fonts-missing"), text);
        assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
        assert_eq!(
            ui.note(),
            "settings.toml line 2: `look.font`: \"Symbols\" isn't installed"
        );
    });
}

#[gpui_kit::test]
fn the_settings_screen_steps_through_the_colour_schemes(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "schemes");
    ui.press("secondary-,")
        .type_text("colour scheme")
        .press("down");
    for scheme in &spud_core::scheme::ALL {
        assert_eq!(
            ui.settings_rows(),
            [format!("Colour scheme: {}", spud_core::t!(scheme.label))]
        );
        let wanted: Hsla = rgb(scheme.palette.background).into();
        assert_eq!(ui.background(), [wanted; 2], "{}", scheme.label);
        ui.press("right");
    }
}

#[gpui_kit::test]
fn a_colour_scheme_in_the_settings_file_is_drawn_from_the_start(cx: &mut TestAppContext) {
    let text = "[look]\nscheme = \"gruvbox\"\ntext_size = 20\n";
    let mut ui = Ui::open_in_set(cx, sample_dir("scheme-start"), text);
    assert_eq!(ui.background(), [rgb(0x1d2021).into(); 2]);
    let path = ui.left_bounds("pane-path").unwrap().size.height;
    assert!(
        (path - px(ink::LEGEND * 20. / 12.)).abs() < px(1.),
        "{path:?}"
    );
}

#[gpui_kit::test]
fn the_text_size_stays_when_the_colour_scheme_changes(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "scheme-size");
    // Nothing reads a broken file again, which would set the size once more.
    ui.edit_settings("[look\n");
    assert!(ui.until(|ui| ui.note().starts_with("settings.toml line 1")));
    ui.press("secondary-=")
        .press("secondary-,")
        .type_text("colour scheme")
        .press("down right");
    let size = ui.cx.read(|cx| cx.theme().font_size);
    assert_eq!(size, px(13.));
}

#[gpui_kit::test]
fn a_colour_scheme_put_in_the_settings_file_keeps_the_text_size(cx: &mut TestAppContext) {
    let size = "[look]\ntext_size = 20\n";
    let mut ui = Ui::open_in_set(cx, sample_dir("scheme-edit"), size);
    ui.edit_settings(&format!("{size}scheme = \"paper\"\n"));
    assert!(
        ui.until(|ui| ui.background() == [rgb(0xf6f4ef).into(); 2]),
        "{:?}",
        ui.background()
    );
    let path = ui.left_bounds("pane-path").unwrap().size.height;
    assert!(
        (path - px(ink::LEGEND * 20. / 12.)).abs() < px(1.),
        "{path:?}"
    );
}

#[gpui_kit::test]
fn the_command_list_ends_on_a_whole_row_at_any_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "palette-rows");
    ui.press("secondary-- secondary--");
    for size in 10..=20 {
        ui.press("secondary-shift-p");
        // The list ends where the room the frame keeps under it starts.
        let scale = size as f32 / ink::BASE;
        let end = ui.label_bounds("palette").bottom() - px((ink::LEGEND - 1.) * scale);
        let cut: Vec<_> = (0..12usize)
            .filter_map(|row| ui.bounds_of(("command", row)))
            .filter(|row| row.top() < end - px(1.) && row.bottom() > end + px(1.))
            .collect();
        assert!(
            cut.is_empty(),
            "text size {size}: the list ends at {end:?}, across {cut:?}"
        );
        ui.press("escape escape secondary-=");
    }
}

#[gpui_kit::test]
fn each_name_has_the_icon_of_its_kind(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, kinds_dir("icons"));
    assert_eq!(
        ui.icons(),
        [
            "folder", "video", "code", "file", "archive", "picture", "audio", "document"
        ]
    );
}

#[gpui_kit::test]
fn the_icons_go_once_the_settings_file_switches_them_off(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, kinds_dir("icons-off"));
    ui.edit_settings("[look]\nicons = false\n");
    assert!(
        ui.until(|ui| ui.icons().iter().all(String::is_empty)),
        "{:?}",
        ui.icons()
    );
    assert_eq!(ui.listed().len(), 8);
}
