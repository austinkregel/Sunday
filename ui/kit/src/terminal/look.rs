//! How a terminal looks: its font, its size and its colours. The program says which; Sunday's
//! own is `Look::sunday`.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::NamedColor;
use iced::font::{Family, Weight};
use iced::{Color, Font};
use ttf_parser::Face;

use crate::style::tokens::{space as sp, text_style::MONO_BODY};
use crate::style::{FALLBACK, MONO, PALETTE, face};

/// A monospaced family of fonts. Its regular face says how wide a cell is and which
/// characters the family has a shape for.
#[derive(Clone)]
pub struct Typeface {
    name: &'static str,
    face: Face<'static>,
    /// What every character is wide, in ems.
    advance: f32,
}

impl Typeface {
    /// `name` is the family as the program registered it with iced, and `face` is its regular
    /// face. Panics if that is not monospaced, or has no M to measure.
    pub fn new(name: &'static str, face: Face<'static>) -> Typeface {
        assert!(face.is_monospaced(), "{name} is not monospaced");
        let advance = face.glyph_index('M').and_then(|m| face.glyph_hor_advance(m)).unwrap_or_else(|| panic!("{name} has no M"));
        Typeface { name, advance: f32::from(advance) / f32::from(face.units_per_em()), face }
    }

    fn has(&self, character: char) -> bool {
        self.face.glyph_index(character).is_some()
    }

    fn font(&self, weight: Weight) -> Font {
        Font { weight, ..Font::with_name(self.name) }
    }
}

/// What a terminal's text and colours are, in a program's own terms.
#[derive(Clone)]
pub struct Look {
    pub typeface: Typeface,
    /// The weight of bold text. The family has to have a face of it.
    pub bold: Weight,
    /// For the characters `typeface` has no shape for.
    pub fallback: Option<Typeface>,
    pub size: f32,
    pub line_height: f32,
    /// Around the text.
    pub margin: f32,
    pub foreground: Color,
    pub background: Color,
    pub cursor: Color,
    pub selection: Color,
    /// What was found, and the one of them that is being looked at.
    pub found: Color,
    pub found_here: Color,
    /// The colours of the numbers 0 to 15.
    pub ansi: [Color; 16],
}

impl Look {
    /// The design's: the `term-*` colours and `mono-body`.
    pub fn sunday() -> Look {
        let p = PALETTE;
        Look {
            typeface: Typeface::new(MONO, face(MONO)),
            // The design has no heavier face for this family.
            bold: Weight::Medium,
            fallback: Some(Typeface::new(FALLBACK, face(FALLBACK))),
            size: MONO_BODY.size,
            line_height: MONO_BODY.line_height,
            margin: sp::S2,
            foreground: p.term_fg,
            background: p.term_bg,
            cursor: p.term_cursor,
            selection: p.term_selection,
            // Nothing is looked for in Sunday's own terminals yet.
            found: p.term_selection,
            found_here: p.term_selection,
            ansi: [
                p.term_ansi_0, p.term_ansi_1, p.term_ansi_2, p.term_ansi_3, p.term_ansi_4, p.term_ansi_5, p.term_ansi_6, p.term_ansi_7,
                p.term_ansi_8, p.term_ansi_9, p.term_ansi_10, p.term_ansi_11, p.term_ansi_12, p.term_ansi_13, p.term_ansi_14, p.term_ansi_15,
            ],
        }
    }

    /// Every character of the font is this wide.
    pub(super) fn cell_width(&self) -> f32 {
        self.typeface.advance * self.size
    }

    /// The main family, regular.
    pub(super) fn main_font(&self) -> Font {
        self.typeface.font(Weight::Normal)
    }

    /// The font that has the character. One that neither has is drawn as the first's empty box.
    pub(super) fn font(&self, character: char, bold: bool) -> Font {
        if !self.typeface.has(character)
            && let Some(fallback) = self.fallback.as_ref().filter(|fallback| fallback.has(character))
        {
            return Font::with_name(fallback.name);
        }
        self.typeface.font(if bold { self.bold } else { Weight::Normal })
    }

    /// Whether the font is of the main family, whose characters are as wide as a cell.
    pub(super) fn is_main(&self, font: Font) -> bool {
        font.family == Family::Name(self.typeface.name)
    }

    /// A colour by its number, unless a program has changed it.
    pub(super) fn color_number(&self, number: usize, changed: &Colors) -> Color {
        if let Some(rgb) = changed[number] {
            return Color::from_rgb8(rgb.r, rgb.g, rgb.b);
        }
        const DIM_BLACK: usize = NamedColor::DimBlack as usize;
        const DIM_WHITE: usize = NamedColor::DimWhite as usize;
        const FOREGROUND: usize = NamedColor::Foreground as usize;
        const BACKGROUND: usize = NamedColor::Background as usize;
        const CURSOR: usize = NamedColor::Cursor as usize;
        const BRIGHT_FOREGROUND: usize = NamedColor::BrightForeground as usize;
        const DIM_FOREGROUND: usize = NamedColor::DimForeground as usize;
        match number {
            0..16 => self.ansi[number],
            // xterm's cube of 6 × 6 × 6, and its greys.
            16..232 => {
                let step = |n: usize| if n == 0 { 0 } else { 55 + 40 * n as u8 };
                let n = number - 16;
                Color::from_rgb8(step(n / 36), step(n / 6 % 6), step(n % 6))
            }
            232..256 => {
                let grey = 8 + 10 * (number - 232) as u8;
                Color::from_rgb8(grey, grey, grey)
            }
            FOREGROUND | BRIGHT_FOREGROUND => self.foreground,
            BACKGROUND => self.background,
            CURSOR => self.cursor,
            DIM_BLACK..=DIM_WHITE => self.dimmed(self.ansi[number - DIM_BLACK]),
            DIM_FOREGROUND => self.dimmed(self.foreground),
            _ => unreachable!("there are {} colours", alacritty_terminal::term::color::COUNT),
        }
    }

    /// Two thirds of the way from the background.
    pub(super) fn dimmed(&self, color: Color) -> Color {
        let ground = self.background;
        let mix = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
        Color::from_rgb(mix(ground.r, color.r), mix(ground.g, color.g), mix(ground.b, color.b))
    }
}
