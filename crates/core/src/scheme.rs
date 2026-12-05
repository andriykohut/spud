//! spud's colour schemes. A scheme is a few base colours, its [`Palette`];
//! every colour spud draws, its [`Tones`], is worked out from them. The tones
//! of text and surfaces keep, in every scheme, the contrast against the
//! background that Ink, the default scheme, gives them, so none is harder to
//! read than another.
//!
//! Colours are `0xrrggbb`.

/// What a scheme is made of.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub background: u32,
    /// The brightest text but the cursor row's: folder names.
    pub foreground: u32,
    /// Where the focus is: the cursor, the frame, keys, folders' icons.
    pub accent: u32,
    /// Marked names, and nothing else in the file list.
    pub marked: u32,
    /// Errors and what can't be undone.
    pub danger: u32,
    /// The kinds of files that have a colour; code's is also strings' in a preview.
    pub code: u32,
    pub media: u32,
    pub picture: u32,
    pub archive: u32,
    /// Types and attributes in a code preview.
    pub types: u32,
    pub attributes: u32,
}

/// A scheme, by its name in the settings file and on the settings screen.
pub struct Scheme {
    pub name: &'static str,
    /// The message naming it on the settings screen.
    pub label: &'static str,
    pub palette: Palette,
}

macro_rules! tones {
    ($($(#[$doc:meta])* $tone:ident: $ink:literal,)*) => {
        /// Every colour spud draws in a scheme.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Tones {
            $($(#[$doc])* pub $tone: u32,)*
            /// Whether the background is lighter than the text.
            pub light: bool,
        }

        /// Ink's tones, which every other scheme's are modelled on.
        const INK: Tones = Tones { $($tone: $ink,)* light: false };

        impl Tones {
            /// Each colour with its name, as `theme.json` in the app calls it.
            pub fn named(&self) -> Vec<(&'static str, u32)> {
                vec![$((stringify!($tone), self.$tone),)*]
            }
        }
    };
}

tones! {
    background: 0x08090a,
    /// Folder names and headings.
    foreground: 0xe4e6ea,
    /// The cursor row's text.
    bright: 0xffffff,
    /// File names.
    file: 0xb9bdc5,
    /// Folder and file names in the pane without the focus.
    folder_inactive: 0x8a9099,
    file_inactive: 0x7b818b,
    /// Sizes and dates.
    figures: 0x6d737d,
    /// Text that should stay out of the way: a path's parents, the status.
    quiet: 0x5b616b,
    /// Fainter still: column labels, the slash after a folder's name.
    faint: 0x4d525b,
    /// The separators between a path's parts.
    separator: 0x33373e,
    /// The cursor's tick in the pane without the focus.
    tick_inactive: 0x3a3f4a,
    /// The frame around a surface without the focus.
    frame: 0x262a32,
    /// Lines inside a surface.
    line: 0x1b1e25,
    /// What's under the pointer, and code blocks in a preview.
    hover: 0x15171b,
    /// The fill of a text field: a step away from the background it is set in.
    field: 0x101114,
    /// The cursor row's fill: the accent, thinned out over the background.
    cursor: 0x1d2131,
    /// The cursor row's fill in the pane without the focus.
    cursor_inactive: 0x131519,
    accent: 0x8b9cff,
    accent_hover: 0x9daaff,
    accent_pressed: 0x7a8cf5,
    marked: 0xf0b46a,
    danger: 0xf47a85,
    code: 0x9ec9a3,
    media: 0x7fcbd4,
    picture: 0xc3a6f2,
    archive: 0xe59aa8,
    types: 0x8fcfd6,
    attributes: 0xb3a4f5,
}

/// The default scheme's name.
pub const DEFAULT: &str = "ink";

/// Every scheme, the default one first. The published ones keep their
/// authors' colours, but for Tokyo Night's and Rosé Pine's archives and Rosé
/// Pine's media, which they have no free colour for, and Nord's danger, which
/// is too dim to read as text.
pub const ALL: [Scheme; 11] = [
    Scheme {
        name: DEFAULT,
        label: "scheme-ink",
        palette: Palette {
            background: INK.background,
            foreground: INK.foreground,
            accent: INK.accent,
            marked: INK.marked,
            danger: INK.danger,
            code: INK.code,
            media: INK.media,
            picture: INK.picture,
            archive: INK.archive,
            types: INK.types,
            attributes: INK.attributes,
        },
    },
    Scheme {
        name: "graphite",
        label: "scheme-graphite",
        palette: Palette {
            background: 0x0a0a0b,
            foreground: 0xe6e6e6,
            accent: 0xd9dde4,
            marked: 0xf0b46a,
            danger: 0xf47a85,
            code: 0xa9b8ab,
            media: 0xa3b8bb,
            picture: 0xb7aebf,
            archive: 0xc2a9ac,
            types: 0xa3b8bb,
            attributes: 0xb7aebf,
        },
    },
    Scheme {
        name: "jade",
        label: "scheme-jade",
        palette: Palette {
            background: 0x080a0a,
            foreground: 0xe3e8e6,
            accent: 0x6fd6b5,
            marked: 0xf0b46a,
            danger: 0xf47a85,
            code: 0xb5d48a,
            media: 0x7fc4e0,
            picture: 0xc3a6f2,
            archive: 0xe59aa8,
            types: 0x7fc4e0,
            attributes: 0xb3a4f5,
        },
    },
    Scheme {
        name: "tokyo-night",
        label: "scheme-tokyo-night",
        palette: Palette {
            background: 0x1a1b26,
            foreground: 0xc0caf5,
            accent: 0x7aa2f7,
            marked: 0xe0af68,
            danger: 0xf7768e,
            code: 0x9ece6a,
            media: 0x7dcfff,
            picture: 0xbb9af7,
            archive: 0xe68fa8,
            types: 0x2ac3de,
            attributes: 0xbb9af7,
        },
    },
    Scheme {
        name: "catppuccin-mocha",
        label: "scheme-catppuccin-mocha",
        palette: Palette {
            background: 0x1e1e2e,
            foreground: 0xcdd6f4,
            accent: 0xcba6f7,
            marked: 0xfab387,
            danger: 0xf38ba8,
            code: 0xa6e3a1,
            media: 0x94e2d5,
            picture: 0xf5c2e7,
            archive: 0xeba0ac,
            types: 0x89dceb,
            attributes: 0xf5c2e7,
        },
    },
    Scheme {
        name: "rose-pine",
        label: "scheme-rose-pine",
        palette: Palette {
            background: 0x191724,
            foreground: 0xe0def4,
            accent: 0xc4a7e7,
            marked: 0xf6c177,
            danger: 0xeb6f92,
            code: 0x9ccfd8,
            media: 0x5fa8c0,
            picture: 0xebbcba,
            archive: 0xd98aa5,
            types: 0x9ccfd8,
            attributes: 0xebbcba,
        },
    },
    Scheme {
        name: "kanagawa",
        label: "scheme-kanagawa",
        palette: Palette {
            background: 0x1f1f28,
            foreground: 0xdcd7ba,
            accent: 0x7e9cd8,
            marked: 0xffa066,
            danger: 0xe46876,
            code: 0x98bb6c,
            media: 0x7fb4ca,
            picture: 0x957fb8,
            archive: 0xd27e99,
            types: 0x7aa89f,
            attributes: 0x957fb8,
        },
    },
    Scheme {
        name: "gruvbox",
        label: "scheme-gruvbox",
        palette: Palette {
            background: 0x1d2021,
            foreground: 0xebdbb2,
            accent: 0x83a598,
            marked: 0xfabd2f,
            danger: 0xfb4934,
            code: 0xb8bb26,
            media: 0x8ec07c,
            picture: 0xd3869b,
            archive: 0xfe8019,
            types: 0x8ec07c,
            attributes: 0xd3869b,
        },
    },
    Scheme {
        name: "everforest",
        label: "scheme-everforest",
        palette: Palette {
            background: 0x272e33,
            foreground: 0xd3c6aa,
            accent: 0xa7c080,
            marked: 0xe69875,
            danger: 0xe67e80,
            code: 0x83c092,
            media: 0x7fbbb3,
            picture: 0xd699b6,
            archive: 0xdbbc7f,
            types: 0x7fbbb3,
            attributes: 0xd699b6,
        },
    },
    Scheme {
        name: "nord",
        label: "scheme-nord",
        palette: Palette {
            background: 0x2e3440,
            foreground: 0xe5e9f0,
            accent: 0x88c0d0,
            marked: 0xebcb8b,
            danger: 0xd06f79,
            code: 0xa3be8c,
            media: 0x8fbcbb,
            picture: 0xb48ead,
            archive: 0xd08770,
            types: 0x8fbcbb,
            attributes: 0xb48ead,
        },
    },
    Scheme {
        name: "paper",
        label: "scheme-paper",
        palette: Palette {
            background: 0xf6f4ef,
            foreground: 0x24262b,
            accent: 0x4453c4,
            marked: 0xb45f06,
            danger: 0xc0303c,
            code: 0x2f7d4a,
            media: 0x1b7a86,
            picture: 0x8a46b8,
            archive: 0xb0475e,
            types: 0x1b7a86,
            attributes: 0x7b4cc2,
        },
    },
];

/// The schemes as a setting's options: their names and labels.
pub const OPTIONS: [(&str, &str); ALL.len()] = {
    let mut options = [("", ""); ALL.len()];
    let mut ix = 0;
    while ix < ALL.len() {
        options[ix] = (ALL[ix].name, ALL[ix].label);
        ix += 1;
    }
    options
};

impl Tones {
    /// The tones of the scheme called `name`; Ink's if there's none.
    pub fn of(name: &str) -> Tones {
        match ALL.iter().find(|scheme| scheme.name == name) {
            Some(scheme) if scheme.name != DEFAULT => Tones::from(scheme.palette),
            _ => INK,
        }
    }
}

impl From<Palette> for Tones {
    fn from(palette: Palette) -> Tones {
        let Palette {
            background,
            foreground,
            accent,
            ..
        } = palette;
        let range = contrast(foreground, background);
        // As far from the background as Ink has it, but short of the foreground, which Ink's
        // file names would pass where a scheme's text is soft.
        let like = |ink: u32| {
            let wanted = contrast(ink, INK.background).min(0.8 * range);
            let (mut near, mut far) = (0., 1.);
            for _ in 0..24 {
                let middle = (near + far) / 2.;
                if contrast(between(background, foreground, middle), background) < wanted {
                    near = middle;
                } else {
                    far = middle;
                }
            }
            between(background, foreground, far)
        };
        let light = luminance(background) > luminance(foreground);
        let extreme = if light { 0x000000 } else { 0xffffff };
        Tones {
            background,
            foreground,
            bright: between(foreground, extreme, 0.6),
            file: like(INK.file),
            folder_inactive: like(INK.folder_inactive),
            file_inactive: like(INK.file_inactive),
            figures: like(INK.figures),
            quiet: like(INK.quiet),
            faint: like(INK.faint),
            separator: like(INK.separator),
            tick_inactive: like(INK.tick_inactive),
            frame: like(INK.frame),
            line: like(INK.line),
            hover: like(INK.hover),
            field: like(INK.field),
            cursor: between(background, accent, 0.18),
            cursor_inactive: like(INK.cursor_inactive),
            accent,
            accent_hover: between(accent, foreground, 0.2),
            accent_pressed: between(accent, background, 0.15),
            marked: palette.marked,
            danger: palette.danger,
            code: palette.code,
            media: palette.media,
            picture: palette.picture,
            archive: palette.archive,
            types: palette.types,
            attributes: palette.attributes,
            light,
        }
    }
}

/// How well one colour is told from the other, from 1 (the same) to 21
/// (black and white), as WCAG reckons it.
fn contrast(one: u32, other: u32) -> f64 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

fn luminance(colour: u32) -> f64 {
    let [r, g, b] = linear(colour);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The colour `part` of the way from one to the other, in steps that look
/// even: mixed in the OKLab space.
fn between(from: u32, to: u32, part: f64) -> u32 {
    let (from, to) = (oklab(from), oklab(to));
    let mixed = [0, 1, 2].map(|ix| from[ix] + (to[ix] - from[ix]) * part);
    from_oklab(mixed)
}

/// A colour's red, green and blue as amounts of light, from 0 to 1.
fn linear(colour: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| {
        let value = f64::from(colour >> shift & 0xff) / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// A colour in OKLab, with the constants its author published.
fn oklab(colour: u32) -> [f64; 3] {
    let [r, g, b] = linear(colour);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn from_oklab([lightness, a, b]: [f64; 3]) -> u32 {
    let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (lightness - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    let light = [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ];
    light.into_iter().fold(0, |colour, value| {
        let value = if value <= 0.0031308 {
            12.92 * value
        } else {
            1.055 * value.powf(1. / 2.4) - 0.055
        };
        // `as` keeps what's out of range at the range's ends.
        colour << 8 | u32::from((value * 255.).round() as u8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dim_text_is_as_readable_in_every_scheme_as_in_ink() {
        for scheme in &ALL {
            let tones = Tones::of(scheme.name);
            for (ink, tone, what) in [
                (INK.figures, tones.figures, "figures"),
                (INK.quiet, tones.quiet, "quiet"),
                (INK.faint, tones.faint, "faint"),
            ] {
                let (wanted, got) = (
                    contrast(ink, INK.background),
                    contrast(tone, tones.background),
                );
                assert!(
                    (got - wanted).abs() < 0.1,
                    "{} {what}: {got:.2} for {wanted:.2}",
                    scheme.name
                );
            }
        }
    }

    #[test]
    fn coloured_text_is_readable_in_every_scheme() {
        for scheme in &ALL {
            let t = Tones::of(scheme.name);
            for colour in [
                t.accent, t.marked, t.danger, t.code, t.media, t.picture, t.archive,
            ] {
                let got = contrast(colour, t.background);
                assert!(got > 3.5, "{}: {colour:06x} at {got:.2}", scheme.name);
            }
        }
    }

    #[test]
    fn the_cursor_row_stands_out_and_its_text_is_readable_in_every_scheme() {
        for scheme in &ALL {
            let t = Tones::of(scheme.name);
            let fill = contrast(t.cursor, t.background);
            assert!(fill > 1.15, "{}: the fill at {fill:.2}", scheme.name);
            let text = contrast(t.bright, t.cursor);
            assert!(text > 7., "{}: its text at {text:.2}", scheme.name);
        }
    }

    #[test]
    fn a_scheme_spud_does_not_have_is_ink() {
        assert_eq!(Tones::of("solarised"), Tones::of(DEFAULT));
    }
}
