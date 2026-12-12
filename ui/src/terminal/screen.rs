//! The widget that shows the terminal, and takes the keys and the mouse for it. It fills the
//! window, at the design's size for terminals (`mono-body`), in its `term-*` colours.

use std::sync::LazyLock;

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Point as Cell, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color as Named, CursorShape, NamedColor};
use iced::advanced::mouse::{Click, click};
use iced::advanced::text::{self, LineHeight, Renderer as _, Shaping, Wrapping};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, clipboard, layout, mouse, renderer};
use iced::font::Weight;
use iced::keyboard::key::Named as Key;
use iced::keyboard::{self, Modifiers};
use iced::{Color, Element, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme, alignment, window};
use ttf_parser::Face;

use super::emulator::{self, Shared};
use super::keys::{self, Act, Button};
use super::glyphs;
use crate::style::tokens::{space as sp, text_style::MONO_BODY};
use crate::style::{FALLBACK, MONO, PALETTE, face};

pub const CELL_HEIGHT: f32 = MONO_BODY.line_height;
/// Around the text.
const MARGIN: f32 = sp::S2;
/// Lines for one step of a wheel.
const WHEEL_LINES: f32 = 3.0;

struct Fonts {
    main: Face<'static>,
    fallback: Face<'static>,
}

static FONTS: LazyLock<Fonts> = LazyLock::new(|| Fonts { main: face(MONO), fallback: face(FALLBACK) });

/// Every character of the font is this wide.
pub fn cell_width() -> f32 {
    static WIDTH: LazyLock<f32> = LazyLock::new(|| {
        let face = &FONTS.main;
        let advance = face.glyph_index('M').and_then(|m| face.glyph_hor_advance(m)).expect("the font has an M");
        f32::from(advance) / f32::from(face.units_per_em()) * MONO_BODY.size
    });
    *WIDTH
}

/// The font that has the character. One that neither has is drawn as the first's empty box.
fn font(character: char, bold: bool) -> Font {
    let has = |face: &Face<'_>| face.glyph_index(character).is_some();
    if !has(&FONTS.main) && has(&FONTS.fallback) {
        return Font::with_name(FALLBACK);
    }
    // The design has no heavier one for this family.
    Font { weight: if bold { Weight::Medium } else { Weight::Normal }, ..Font::with_name(MONO) }
}

/// A colour by its number, unless a program has changed it.
pub fn color_number(number: usize, changed: &Colors) -> Color {
    if let Some(rgb) = changed[number] {
        return Color::from_rgb8(rgb.r, rgb.g, rgb.b);
    }
    let p = PALETTE;
    let ansi = [
        p.term_ansi_0, p.term_ansi_1, p.term_ansi_2, p.term_ansi_3, p.term_ansi_4, p.term_ansi_5, p.term_ansi_6, p.term_ansi_7,
        p.term_ansi_8, p.term_ansi_9, p.term_ansi_10, p.term_ansi_11, p.term_ansi_12, p.term_ansi_13, p.term_ansi_14, p.term_ansi_15,
    ];
    const DIM_BLACK: usize = NamedColor::DimBlack as usize;
    const DIM_WHITE: usize = NamedColor::DimWhite as usize;
    const FOREGROUND: usize = NamedColor::Foreground as usize;
    const BACKGROUND: usize = NamedColor::Background as usize;
    const CURSOR: usize = NamedColor::Cursor as usize;
    const BRIGHT_FOREGROUND: usize = NamedColor::BrightForeground as usize;
    const DIM_FOREGROUND: usize = NamedColor::DimForeground as usize;
    match number {
        0..16 => ansi[number],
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
        FOREGROUND | BRIGHT_FOREGROUND => p.term_fg,
        BACKGROUND => p.term_bg,
        CURSOR => p.term_cursor,
        DIM_BLACK..=DIM_WHITE => dimmed(ansi[number - DIM_BLACK]),
        DIM_FOREGROUND => dimmed(p.term_fg),
        _ => unreachable!("there are {} colours", alacritty_terminal::term::color::COUNT),
    }
}

fn color(color: Named, changed: &Colors) -> Color {
    match color {
        Named::Named(name) => color_number(name as usize, changed),
        Named::Indexed(number) => color_number(number.into(), changed),
        Named::Spec(rgb) => Color::from_rgb8(rgb.r, rgb.g, rgb.b),
    }
}

/// Two thirds of the way from the background.
fn dimmed(color: Color) -> Color {
    let ground = PALETTE.term_bg;
    let mix = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
    Color::from_rgb(mix(ground.r, color.r), mix(ground.g, color.g), mix(ground.b, color.b))
}

pub struct Screen<'a, M> {
    pub terminal: &'a Shared,
    /// Pixels of the screen to one of the design's.
    pub scale: f32,
    /// The bell has just rung.
    pub flash: bool,
    /// What the person typed, or a program asked for of the mouse.
    pub on_type: fn(String) -> M,
    pub on_size: fn(emulator::Size) -> M,
}

#[derive(Default)]
struct State {
    held: Modifiers,
    size: Option<emulator::Size>,
    click: Option<Click>,
    /// The button that is down, and whether the program on the machine was told so. If not,
    /// the pointer is selecting.
    down: Option<(Button, bool)>,
    /// Where the pointer was last, for telling of moves.
    over: Option<(usize, usize)>,
    /// Part of a line the wheel has turned.
    turned: f32,
}

impl<M> Screen<'_, M> {
    fn size(bounds: Rectangle) -> emulator::Size {
        let fit = |room: f32, one: f32| ((room - 2.0 * MARGIN) / one).floor().max(2.0) as u16;
        emulator::Size { cols: fit(bounds.width, cell_width()), rows: fit(bounds.height, CELL_HEIGHT) }
    }

    /// The column and line on the screen under a point, and on which side of the middle of
    /// the character it is.
    fn under(bounds: Rectangle, point: Point) -> (usize, usize, Side) {
        let size = Self::size(bounds);
        let x = ((point.x - bounds.x - MARGIN) / cell_width()).max(0.0);
        let y = ((point.y - bounds.y - MARGIN) / CELL_HEIGHT).max(0.0);
        let column = (x as usize).min(usize::from(size.cols) - 1);
        let side = if x - column as f32 > 0.5 { Side::Right } else { Side::Left };
        (column, (y as usize).min(usize::from(size.rows) - 1), side)
    }

    /// What a person types belongs to the bottom of the screen, where the cursor is.
    fn send(&self, text: String, shell: &mut Shell<'_, M>) {
        let mut emulator = self.terminal.lock();
        emulator.term.selection = None;
        emulator.term.scroll_display(Scroll::Bottom);
        drop(emulator);
        shell.publish((self.on_type)(text));
    }

    /// True if the key is for this screen, and not for the machine.
    fn own_key(&self, key: &keyboard::Key, held: Modifiers, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>) -> bool {
        let letter = |letter: &str| matches!(key, keyboard::Key::Character(c) if c.eq_ignore_ascii_case(letter));
        let named = |named: Key| *key == keyboard::Key::Named(named);
        let shift = held == Modifiers::SHIFT;
        let both = held == Modifiers::SHIFT | Modifiers::CTRL;
        if both && letter("c") {
            if let Some(text) = self.terminal.lock().term.selection_to_string() {
                clipboard.write(clipboard::Kind::Standard, text);
            }
            return true;
        }
        if both && letter("v") {
            self.paste(clipboard::Kind::Standard, clipboard, shell);
            return true;
        }
        if shift && named(Key::Insert) {
            self.paste(clipboard::Kind::Primary, clipboard, shell);
            return true;
        }
        let scroll = match key {
            keyboard::Key::Named(Key::PageUp) => Scroll::PageUp,
            keyboard::Key::Named(Key::PageDown) => Scroll::PageDown,
            keyboard::Key::Named(Key::Home) => Scroll::Top,
            keyboard::Key::Named(Key::End) => Scroll::Bottom,
            _ => return false,
        };
        let mut emulator = self.terminal.lock();
        // A program that fills the screen has nothing above it, and can use the keys.
        if !shift || emulator.term.mode().contains(TermMode::ALT_SCREEN) {
            return false;
        }
        emulator.term.scroll_display(scroll);
        drop(emulator);
        shell.request_redraw();
        true
    }

    fn paste(&self, kind: clipboard::Kind, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>) {
        if let Some(text) = clipboard.read(kind) {
            let mode = *self.terminal.lock().term.mode();
            self.send(keys::paste(&text, mode), shell);
        }
    }

    fn wheel(&self, state: &mut State, delta: mouse::ScrollDelta, (column, line): (usize, usize), shell: &mut Shell<'_, M>) {
        state.turned += match delta {
            mouse::ScrollDelta::Lines { y, .. } => y * WHEEL_LINES,
            mouse::ScrollDelta::Pixels { y, .. } => y / CELL_HEIGHT,
        };
        let lines = state.turned.trunc();
        state.turned -= lines;
        let count = lines.abs() as usize;
        if count == 0 {
            return;
        }
        let up = lines > 0.0;
        let mut emulator = self.terminal.lock();
        let mode = *emulator.term.mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !state.held.shift() {
            let button = if up { Button::WheelUp } else { Button::WheelDown };
            if let Some(turn) = keys::mouse(button, Act::Press, column, line, state.held, mode) {
                shell.publish((self.on_type)(turn.repeat(count)));
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // A pager or editor that doesn't know of the mouse gets arrow keys.
            let arrow = keyboard::Key::Named(if up { Key::ArrowUp } else { Key::ArrowDown });
            let arrow = keys::key(&arrow, None, Modifiers::empty(), mode).expect("arrows have a sequence");
            shell.publish((self.on_type)(arrow.repeat(count)));
        } else {
            emulator.term.scroll_display(Scroll::Delta(lines as i32));
            shell.request_redraw();
        }
    }

    fn press(&self, state: &mut State, button: mouse::Button, bounds: Rectangle, at: Point, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>) {
        let (column, line, side) = Self::under(bounds, at);
        let which = match button {
            mouse::Button::Left => Button::Left,
            mouse::Button::Middle => Button::Middle,
            mouse::Button::Right => Button::Right,
            _ => return,
        };
        let mut emulator = self.terminal.lock();
        // With Shift, the mouse selects even where a program wants it.
        if !state.held.shift()
            && let Some(press) = keys::mouse(which, Act::Press, column, line, state.held, *emulator.term.mode())
        {
            state.down = Some((which, true));
            shell.publish((self.on_type)(press));
            return;
        }
        match which {
            Button::Left => {
                let click = Click::new(at, mouse::Button::Left, state.click);
                let kind = match click.kind() {
                    click::Kind::Single => SelectionType::Simple,
                    click::Kind::Double => SelectionType::Semantic,
                    click::Kind::Triple => SelectionType::Lines,
                };
                state.click = Some(click);
                state.down = Some((which, false));
                let start = viewport_to_point(emulator.term.grid().display_offset(), Cell::new(line, Column(column)));
                emulator.term.selection = Some(Selection::new(kind, start, side));
                shell.request_redraw();
            }
            Button::Middle => {
                drop(emulator);
                self.paste(clipboard::Kind::Primary, clipboard, shell);
            }
            _ => {}
        }
    }

    fn moved(&self, state: &mut State, bounds: Rectangle, at: Point, shell: &mut Shell<'_, M>) {
        let (column, line, side) = Self::under(bounds, at);
        let mut emulator = self.terminal.lock();
        if let Some((Button::Left, false)) = state.down {
            let point = viewport_to_point(emulator.term.grid().display_offset(), Cell::new(line, Column(column)));
            if let Some(selection) = &mut emulator.term.selection {
                selection.update(point, side);
            }
            shell.request_redraw();
            return;
        }
        if state.over.replace((column, line)) == Some((column, line)) {
            return;
        }
        let button = state.down.map_or(Button::None, |(button, _)| button);
        if let Some(moved) = keys::mouse(button, Act::Move, column, line, state.held, *emulator.term.mode()) {
            shell.publish((self.on_type)(moved));
        }
    }

    fn release(&self, state: &mut State, bounds: Rectangle, at: Point, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>) {
        let Some((button, told)) = state.down.take() else { return };
        let emulator = self.terminal.lock();
        if told {
            let (column, line, _) = Self::under(bounds, at);
            if let Some(release) = keys::mouse(button, Act::Release, column, line, state.held, *emulator.term.mode()) {
                shell.publish((self.on_type)(release));
            }
        } else if let Some(text) = emulator.term.selection_to_string().filter(|text| !text.is_empty()) {
            clipboard.write(clipboard::Kind::Primary, text);
        }
    }
}

/// Characters side by side that look alike, drawn at once.
struct Run {
    text: String,
    column: usize,
    line: usize,
    color: Color,
    font: Font,
}

impl Run {
    fn draw(self, renderer: &mut Renderer, origin: Point, clip: Rectangle) {
        let trimmed = self.text.trim_end();
        if trimmed.is_empty() {
            return;
        }
        let position = Point::new(origin.x + self.column as f32 * cell_width(), origin.y + self.line as f32 * CELL_HEIGHT);
        renderer.fill_text(
            text::Text {
                content: trimmed.to_owned(),
                bounds: Size::new(f32::INFINITY, CELL_HEIGHT),
                size: MONO_BODY.size.into(),
                line_height: LineHeight::Absolute(CELL_HEIGHT.into()),
                font: self.font,
                align_x: text::Alignment::Left,
                align_y: alignment::Vertical::Top,
                shaping: Shaping::Advanced,
                wrapping: Wrapping::None,
            },
            position,
            self.color,
            clip,
        );
    }
}

/// The pixels of the screen, in which cells and the lines in them have to be whole, so that
/// they meet.
#[derive(Clone, Copy)]
struct Pixels(f32);

impl Pixels {
    /// The cell from here, in whole pixels.
    fn cell(self, x: f32, y: f32, width: f32) -> Rectangle {
        let [left, right] = [x, x + width].map(|x| (x * self.0).round());
        let [top, bottom] = [y, y + CELL_HEIGHT].map(|y| (y * self.0).round());
        Rectangle { x: left, y: top, width: right - left, height: bottom - top }
    }

    /// A length of the design's, as whole pixels: at least one.
    fn of(self, length: f32) -> f32 {
        (length * self.0).round().max(1.0)
    }

    /// Fills an area of whole pixels.
    fn fill(self, renderer: &mut Renderer, area: Rectangle, color: Color) {
        fill(renderer, area * (1.0 / self.0), color);
    }
}

fn fill(renderer: &mut Renderer, bounds: Rectangle, color: Color) {
    renderer.fill_quad(renderer::Quad { bounds, ..renderer::Quad::default() }, color);
}

impl<M> Widget<M, Theme, Renderer> for Screen<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match event {
            Event::Window(window::Event::RedrawRequested(_)) => {
                let size = Self::size(bounds);
                if state.size.replace(size) != Some(size) {
                    self.terminal.lock().resize(size);
                    shell.publish((self.on_size)(size));
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(held)) => state.held = *held,
            Event::Keyboard(keyboard::Event::KeyPressed { key, text, modifiers, .. }) => {
                if !self.own_key(key, *modifiers, clipboard, shell) {
                    let mode = *self.terminal.lock().term.mode();
                    if let Some(typed) = keys::key(key, text.as_deref(), *modifiers, mode) {
                        self.send(typed, shell);
                    }
                }
                shell.capture_event();
            }
            Event::Mouse(event) => {
                let Some(at) = cursor.position() else { return };
                match event {
                    mouse::Event::ButtonPressed(button) if cursor.is_over(bounds) => self.press(state, *button, bounds, at, clipboard, shell),
                    mouse::Event::CursorMoved { .. } => self.moved(state, bounds, at, shell),
                    mouse::Event::ButtonReleased(_) => self.release(state, bounds, at, clipboard, shell),
                    mouse::Event::WheelScrolled { delta } if cursor.is_over(bounds) => {
                        let (column, line, _) = Self::under(bounds, at);
                        self.wheel(state, *delta, (column, line), shell);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(&self, _: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, _: &Rectangle, _: &Renderer) -> mouse::Interaction {
        match cursor.is_over(layout.bounds()) {
            true if self.terminal.lock().term.mode().intersects(TermMode::MOUSE_MODE) => mouse::Interaction::Idle,
            true => mouse::Interaction::Text,
            false => mouse::Interaction::None,
        }
    }

    fn draw(&self, _: &Tree, renderer: &mut Renderer, _: &Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, _: &Rectangle) {
        let p = PALETTE;
        let bounds = layout.bounds();
        let origin = bounds.position() + iced::Vector::new(MARGIN, MARGIN);
        let width = cell_width();
        let emulator = self.terminal.lock();
        let content = emulator.term.renderable_content();
        let changed = content.colors;
        fill(renderer, bounds, color_number(NamedColor::Background as usize, changed));

        let pixels = Pixels(self.scale);
        let (thin, thick) = (pixels.of(1.0), pixels.of(2.0));
        let mut run: Option<Run> = None;
        let mut text = Vec::new();
        // Cells side by side with the same background, as one rectangle.
        let mut ground: Option<(Rectangle, Color)> = None;
        for cell in content.display_iter {
            let line = (cell.point.line + content.display_offset).0;
            let Ok(line) = usize::try_from(line) else { continue };
            let column = cell.point.column.0;
            let flags = cell.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue; // the character before it is drawn over this cell too
            }
            let wide = if flags.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };
            let place = pixels.cell(origin.x + column as f32 * width, origin.y + line as f32 * CELL_HEIGHT, width * wide);
            let bottom = place.y + place.height;

            let mut ink = color(cell.fg, changed);
            let mut under = color(cell.bg, changed);
            let mut filled = cell.bg != Named::Named(NamedColor::Background);
            if flags.contains(Flags::DIM) {
                ink = dimmed(ink);
            }
            if flags.contains(Flags::INVERSE) {
                (ink, under, filled) = (under, ink, true);
            }
            if content.selection.is_some_and(|selection| selection.contains(cell.point)) {
                (under, filled) = (p.term_selection, true);
            }
            let here = cell.point == content.cursor.point;
            let cursor = color_number(NamedColor::Cursor as usize, changed);
            if here && content.cursor.shape == CursorShape::Block {
                (ink, under, filled) = (p.term_bg, cursor, true);
            }

            if filled {
                match &mut ground {
                    Some((area, color)) if *color == under && area.y == place.y && area.x + area.width == place.x => {
                        area.width = place.x + place.width - area.x;
                    }
                    _ => {
                        if let Some((area, color)) = ground.replace((place, under)) {
                            pixels.fill(renderer, area, color);
                        }
                    }
                }
            }

            // What follows is drawn over the ground, which has to be there first.
            let ornate = flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT) || glyphs::is_drawn(cell.c) || here;
            if ornate && let Some((area, color)) = ground.take() {
                pixels.fill(renderer, area, color);
            }
            if here {
                match content.cursor.shape {
                    CursorShape::Beam => pixels.fill(renderer, Rectangle { width: thick, ..place }, cursor),
                    CursorShape::Underline => pixels.fill(renderer, Rectangle { y: bottom - thick, height: thick, ..place }, cursor),
                    CursorShape::Block | CursorShape::HollowBlock | CursorShape::Hidden => {}
                }
            }
            if flags.intersects(Flags::ALL_UNDERLINES) {
                let color = cell.underline_color().map_or(ink, |c| self::color(c, changed));
                pixels.fill(renderer, Rectangle { y: bottom - 3.0 * thin, height: thin, ..place }, color);
                if flags.contains(Flags::DOUBLE_UNDERLINE) {
                    pixels.fill(renderer, Rectangle { y: bottom - thin, height: thin, ..place }, color);
                }
            }
            if flags.contains(Flags::STRIKEOUT) {
                pixels.fill(renderer, Rectangle { y: place.y + (place.height / 2.0).round(), height: thin, ..place }, ink);
            }

            let blank = flags.contains(Flags::HIDDEN) || matches!(cell.c, ' ' | '\t');
            if !blank && glyphs::draw(cell.c, place, thin, ink, |part, color| pixels.fill(renderer, part, color)) {
                text.extend(run.take());
                continue;
            }
            let character = if blank { ' ' } else { cell.c };
            let font = if blank { run.as_ref().map_or(Font::with_name(MONO), |run| run.font) } else { font(character, flags.contains(Flags::BOLD)) };
            let ink = if blank { run.as_ref().map_or(ink, |run| run.color) } else { ink };
            // Only characters as wide as a cell can follow each other in one piece of text.
            let alone = font.family != Font::with_name(MONO).family || wide > 1.0 || cell.zerowidth().is_some();
            match &mut run {
                Some(run) if !alone && run.line == line && run.color == ink && run.font == font => run.text.push(character),
                _ => {
                    text.extend(run.take());
                    let mut content = String::from(character);
                    content.extend(cell.zerowidth().into_iter().flatten());
                    let piece = Run { text: content, column, line, color: ink, font };
                    if alone {
                        text.push(piece);
                    } else {
                        run = Some(piece);
                    }
                }
            }
        }
        if let Some((area, color)) = ground {
            pixels.fill(renderer, area, color);
        }
        text.extend(run);
        drop(emulator);
        for run in text {
            run.draw(renderer, origin, bounds);
        }
        if self.flash {
            fill(renderer, bounds, Color { a: 0.12, ..p.term_fg });
        }
    }
}

impl<'a, M: 'a> From<Screen<'a, M>> for Element<'a, M> {
    fn from(screen: Screen<'a, M>) -> Self {
        Element::new(screen)
    }
}

/// The lines of the screen as they are now, for tests.
#[cfg(test)]
pub fn lines(terminal: &Shared) -> Vec<String> {
    let emulator = terminal.lock();
    let grid = emulator.term.grid();
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::Line;
    (0..grid.screen_lines() as i32)
        .map(|line| {
            let row = &grid[Line(line)];
            (0..grid.columns()).map(|column| row[Column(column)].c).collect::<String>().trim_end().to_owned()
        })
        .collect()
}
