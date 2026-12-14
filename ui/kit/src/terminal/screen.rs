//! The widget that shows the terminal, and takes the keys and the mouse for it. It fills the
//! space it is given, in the font, size and colours of the terminal's `Look`.

use std::sync::Arc;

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
use iced::keyboard::key::Named as Key;
use iced::keyboard::{self, Modifiers};
use iced::{Color, Element, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme, alignment, window};

use super::emulator::{self, Shared};
use super::glyphs;
use super::keys::{self, Act, Button};
use super::look::Look;

/// Lines for one step of a wheel.
const WHEEL_LINES: f32 = 3.0;

fn color(look: &Look, color: Named, changed: &Colors) -> Color {
    match color {
        Named::Named(name) => look.color_number(name as usize, changed),
        Named::Indexed(number) => look.color_number(number.into(), changed),
        Named::Spec(rgb) => Color::from_rgb8(rgb.r, rgb.g, rgb.b),
    }
}

/// How the cursor is drawn: a block that doesn't have the keyboard is an outline.
fn cursor_shape(shape: CursorShape, focused: bool) -> CursorShape {
    match shape {
        CursorShape::Block if !focused => CursorShape::HollowBlock,
        shape => shape,
    }
}

/// What a program that asked to be told of the focus is sent when it changes.
fn focus_report(focused: bool, mode: TermMode) -> Option<&'static str> {
    mode.contains(TermMode::FOCUS_IN_OUT).then_some(if focused { "\x1b[I" } else { "\x1b[O" })
}

pub struct Screen<'a, M> {
    pub terminal: &'a Shared,
    /// Pixels of the screen to one of the design's.
    pub scale: f32,
    /// The bell has just rung.
    pub flash: bool,
    /// Only a terminal that has the focus takes keys, and shows a block cursor as a block.
    pub focused: bool,
    /// What a press of the mouse on it publishes, so that the program can focus it.
    pub on_focus: Option<M>,
    /// Key presses that are the program's own and not the terminal's, such as one that
    /// switches between terminals. They are neither sent nor captured.
    pub reserved: Option<fn(&keyboard::Key, Modifiers) -> bool>,
    /// What is published when it is scrolled from here.
    pub on_scroll: Option<M>,
    /// The right button was pressed, and no program on the machine wants to know.
    pub on_menu: Option<fn(Point) -> M>,
    /// What the person typed, or a program asked for of the mouse.
    pub on_type: fn(String) -> M,
    pub on_size: fn(emulator::Size) -> M,
}

#[derive(Default)]
struct State {
    held: Modifiers,
    /// Whether it had the focus when last looked at.
    focused: Option<bool>,
    click: Option<Click>,
    /// The button that is down, and whether the program on the machine was told so. If not,
    /// the pointer is selecting.
    down: Option<(Button, bool)>,
    /// Where the pointer was last, for telling of moves.
    over: Option<(usize, usize)>,
    /// Part of a line the wheel has turned.
    turned: f32,
}

impl<M: Clone> Screen<'_, M> {
    fn look(&self) -> Arc<Look> {
        self.terminal.look()
    }

    fn size(&self, bounds: Rectangle) -> emulator::Size {
        let look = self.look();
        let fit = |room: f32, one: f32| ((room - 2.0 * look.margin) / one).floor().max(2.0) as u16;
        emulator::Size { cols: fit(bounds.width, look.cell_width()), rows: fit(bounds.height, look.line_height) }
    }

    /// The column and line on the screen under a point, and on which side of the middle of
    /// the character it is.
    fn under(&self, bounds: Rectangle, point: Point) -> (usize, usize, Side) {
        let look = self.look();
        let size = self.size(bounds);
        let x = ((point.x - bounds.x - look.margin) / look.cell_width()).max(0.0);
        let y = ((point.y - bounds.y - look.margin) / look.line_height).max(0.0);
        let column = (x as usize).min(usize::from(size.cols) - 1);
        let side = if x - column as f32 > 0.5 { Side::Right } else { Side::Left };
        (column, (y as usize).min(usize::from(size.rows) - 1), side)
    }

    /// What a person types belongs to the bottom of the screen, where the cursor is.
    fn send(&self, text: String, shell: &mut Shell<'_, M>) {
        self.terminal.lock().term.selection = None;
        self.scroll(Scroll::Bottom, shell);
        shell.publish((self.on_type)(text));
    }

    fn scroll(&self, scroll: Scroll, shell: &mut Shell<'_, M>) {
        let mut emulator = self.terminal.lock();
        let before = emulator.term.grid().display_offset();
        emulator.term.scroll_display(scroll);
        if emulator.term.grid().display_offset() == before {
            return;
        }
        shell.request_redraw();
        if let Some(scrolled) = &self.on_scroll {
            shell.publish(scrolled.clone());
        }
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
        // A program that fills the screen has nothing above it, and can use the keys.
        if !shift || self.terminal.lock().term.mode().contains(TermMode::ALT_SCREEN) {
            return false;
        }
        self.scroll(scroll, shell);
        true
    }

    fn paste(&self, kind: clipboard::Kind, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>) {
        if let Some(text) = clipboard.read(kind) {
            self.send(self.terminal.pasted(&text), shell);
        }
    }

    fn wheel(&self, state: &mut State, delta: mouse::ScrollDelta, (column, line): (usize, usize), shell: &mut Shell<'_, M>) {
        state.turned += match delta {
            mouse::ScrollDelta::Lines { y, .. } => y * WHEEL_LINES,
            mouse::ScrollDelta::Pixels { y, .. } => y / self.look().line_height,
        };
        let lines = state.turned.trunc();
        state.turned -= lines;
        let count = lines.abs() as usize;
        if count == 0 {
            return;
        }
        let up = lines > 0.0;
        let mode = *self.terminal.lock().term.mode();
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
            self.scroll(Scroll::Delta(lines as i32), shell);
        }
    }

    fn press(&self, state: &mut State, button: mouse::Button, bounds: Rectangle, at: Point, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>) {
        let (column, line, side) = self.under(bounds, at);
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
            Button::Right => {
                if let Some(menu) = self.on_menu {
                    shell.publish(menu(at));
                }
            }
            Button::WheelUp | Button::WheelDown | Button::None => {}
        }
    }

    fn moved(&self, state: &mut State, bounds: Rectangle, at: Point, shell: &mut Shell<'_, M>) {
        let (column, line, side) = self.under(bounds, at);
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
            let (column, line, _) = self.under(bounds, at);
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
    fn is_plain(&self) -> bool {
        self.text.ends_with(|last: char| last.is_ascii())
    }

    fn draw(self, renderer: &mut Renderer, look: &Look, origin: Point, clip: Rectangle) {
        let trimmed = self.text.trim_end();
        if trimmed.is_empty() {
            return;
        }
        let position = Point::new(origin.x + self.column as f32 * look.cell_width(), origin.y + self.line as f32 * look.line_height);
        renderer.fill_text(
            text::Text {
                content: trimmed.to_owned(),
                bounds: Size::new(f32::INFINITY, look.line_height),
                size: look.size.into(),
                line_height: LineHeight::Absolute(look.line_height.into()),
                font: self.font,
                align_x: text::Alignment::Left,
                align_y: alignment::Vertical::Top,
                // Plain text needs no shaping, and so letters don't join into other signs.
                shaping: Shaping::Auto,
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
    fn cell(self, x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        let [left, right] = [x, x + width].map(|x| (x * self.0).round());
        let [top, bottom] = [y, y + height].map(|y| (y * self.0).round());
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

impl<M: Clone> Screen<'_, M> {
    fn handle(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        match event {
            Event::Window(window::Event::RedrawRequested(_)) => {
                let size = self.size(bounds);
                // It goes by what the terminal has: another can be shown here than before.
                if self.terminal.lock().resize(size) {
                    shell.publish((self.on_size)(size));
                }
                let before = state.focused.replace(self.focused);
                if before.is_some_and(|before| before != self.focused)
                    && let Some(report) = focus_report(self.focused, *self.terminal.lock().term.mode())
                {
                    shell.publish((self.on_type)(report.to_owned()));
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(held)) => state.held = *held,
            Event::Keyboard(keyboard::Event::KeyPressed { key, text, modifiers, .. })
                if self.focused && !self.reserved.is_some_and(|reserved| reserved(key, *modifiers)) =>
            {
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
                    mouse::Event::ButtonPressed(button) if cursor.is_over(bounds) => {
                        if let Some(focus) = &self.on_focus {
                            shell.publish(focus.clone());
                        }
                        self.press(state, *button, bounds, at, clipboard, shell);
                    }
                    // What was begun here goes on beside it.
                    mouse::Event::CursorMoved { .. } if state.down.is_some() || cursor.is_over(bounds) => self.moved(state, bounds, at, shell),
                    mouse::Event::ButtonReleased(_) => self.release(state, bounds, at, clipboard, shell),
                    mouse::Event::WheelScrolled { delta } if cursor.is_over(bounds) => {
                        let (column, line, _) = self.under(bounds, at);
                        self.wheel(state, *delta, (column, line), shell);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Screen<'_, M> {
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
        self.handle(tree.state.downcast_mut::<State>(), event, layout.bounds(), cursor, clipboard, shell);
    }

    fn mouse_interaction(&self, _: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, _: &Rectangle, _: &Renderer) -> mouse::Interaction {
        match cursor.is_over(layout.bounds()) {
            true if self.terminal.lock().term.mode().intersects(TermMode::MOUSE_MODE) => mouse::Interaction::Idle,
            true => mouse::Interaction::Text,
            false => mouse::Interaction::None,
        }
    }

    fn draw(&self, _: &Tree, renderer: &mut Renderer, _: &Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, _: &Rectangle) {
        let look = self.look();
        let bounds = layout.bounds();
        let origin = bounds.position() + iced::Vector::new(look.margin, look.margin);
        let (width, height) = (look.cell_width(), look.line_height);
        let emulator = self.terminal.lock();
        let content = emulator.term.renderable_content();
        let changed = content.colors;
        let found = emulator.finding.as_ref();
        fill(renderer, bounds, look.color_number(NamedColor::Background as usize, changed));

        let pixels = Pixels(self.scale);
        let (thin, thick) = (pixels.of(1.0), pixels.of(2.0));
        let shape = cursor_shape(content.cursor.shape, self.focused);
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
            let place = pixels.cell(origin.x + column as f32 * width, origin.y + line as f32 * height, width * wide, height);
            let bottom = place.y + place.height;

            let mut ink = color(&look, cell.fg, changed);
            let mut under = color(&look, cell.bg, changed);
            let mut filled = cell.bg != Named::Named(NamedColor::Background);
            if flags.contains(Flags::DIM) {
                ink = look.dimmed(ink);
            }
            if flags.contains(Flags::INVERSE) {
                (ink, under, filled) = (under, ink, true);
            }
            if let Some(is_here) = found.and_then(|found| found.covers(cell.point)) {
                (under, filled) = (if is_here { look.found_here } else { look.found }, true);
            }
            if content.selection.is_some_and(|selection| selection.contains(cell.point)) {
                (under, filled) = (look.selection, true);
            }
            let here = cell.point == content.cursor.point;
            let cursor = look.color_number(NamedColor::Cursor as usize, changed);
            if here && shape == CursorShape::Block {
                (ink, under, filled) = (look.background, cursor, true);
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
                match shape {
                    CursorShape::Beam => pixels.fill(renderer, Rectangle { width: thick, ..place }, cursor),
                    CursorShape::Underline => pixels.fill(renderer, Rectangle { y: bottom - thick, height: thick, ..place }, cursor),
                    CursorShape::HollowBlock => {
                        pixels.fill(renderer, Rectangle { height: thin, ..place }, cursor);
                        pixels.fill(renderer, Rectangle { y: bottom - thin, height: thin, ..place }, cursor);
                        pixels.fill(renderer, Rectangle { width: thin, ..place }, cursor);
                        pixels.fill(renderer, Rectangle { x: place.x + place.width - thin, width: thin, ..place }, cursor);
                    }
                    CursorShape::Block | CursorShape::Hidden => {}
                }
            }
            if flags.intersects(Flags::ALL_UNDERLINES) {
                let color = cell.underline_color().map_or(ink, |c| self::color(&look, c, changed));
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
            let font = if blank { run.as_ref().map_or(look.main_font(), |run| run.font) } else { look.font(character, flags.contains(Flags::BOLD)) };
            let ink = if blank { run.as_ref().map_or(ink, |run| run.color) } else { ink };
            // Only characters as wide as a cell can follow each other in one piece of text.
            let alone = !look.is_main(font) || wide > 1.0 || cell.zerowidth().is_some();
            match &mut run {
                Some(run) if !alone && run.line == line && run.color == ink && run.font == font && run.is_plain() == character.is_ascii() => run.text.push(character),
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
            run.draw(renderer, &look, origin, bounds);
        }
        if self.flash {
            fill(renderer, bounds, Color { a: 0.12, ..look.foreground });
        }
    }
}

impl<'a, M: Clone + 'a> From<Screen<'a, M>> for Element<'a, M> {
    fn from(screen: Screen<'a, M>) -> Self {
        Element::new(screen)
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::clipboard::Null;
    use iced::futures::channel::mpsc::unbounded;
    use iced::keyboard::key::{NativeCode, Physical};
    use iced::keyboard::Location;

    use super::*;
    use crate::terminal::remote::Screen as _;

    #[derive(Debug, Clone, PartialEq)]
    enum Said {
        Typed(String),
        Sized(emulator::Size),
        Focused,
        Scrolled,
        Menu(Point),
    }

    type Reserved = Option<fn(&keyboard::Key, Modifiers) -> bool>;

    const BOUNDS: Rectangle = Rectangle { x: 0.0, y: 0.0, width: 800.0, height: 600.0 };

    /// A terminal and what its screen keeps between events.
    struct Rig {
        terminal: Shared,
        state: State,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { terminal: Shared::new(unbounded().0, Look::sunday()), state: State::default() }
        }

        /// What the screen publishes for an event, and whether it captured it.
        fn deliver(&mut self, focused: bool, reserved: Reserved, event: Event, cursor: mouse::Cursor) -> (Vec<Said>, bool) {
            let screen = Screen {
                terminal: &self.terminal,
                scale: 1.0,
                flash: false,
                focused,
                on_focus: Some(Said::Focused),
                reserved,
                on_scroll: Some(Said::Scrolled),
                on_menu: Some(Said::Menu),
                on_type: Said::Typed,
                on_size: Said::Sized,
            };
            let mut said = Vec::new();
            let mut shell = Shell::new(&mut said);
            screen.handle(&mut self.state, &event, BOUNDS, cursor, &mut Null, &mut shell);
            let captured = shell.is_event_captured();
            (said, captured)
        }
    }

    fn pressed(key: keyboard::Key, text: Option<&str>, modifiers: Modifiers) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        })
    }

    fn typed(text: &str) -> Event {
        pressed(keyboard::Key::Character(text.into()), Some(text), Modifiers::empty())
    }

    const NOWHERE: mouse::Cursor = mouse::Cursor::Unavailable;

    #[test]
    fn only_a_terminal_with_the_focus_takes_keys() {
        let mut rig = Rig::new();
        assert_eq!(rig.deliver(true, None, typed("a"), NOWHERE), (vec![Said::Typed("a".into())], true));
        // What it doesn't take is left for the program: it may be for another terminal.
        assert_eq!(rig.deliver(false, None, typed("a"), NOWHERE), (vec![], false));
    }

    #[test]
    fn a_press_of_the_mouse_asks_for_the_focus() {
        let mut rig = Rig::new();
        let press = || Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let over = mouse::Cursor::Available(Point::new(100.0, 100.0));
        assert_eq!(rig.deliver(false, None, press(), over), (vec![Said::Focused], false));
        let outside = mouse::Cursor::Available(Point::new(900.0, 100.0));
        assert_eq!(rig.deliver(false, None, press(), outside), (vec![], false));
    }

    #[test]
    fn reserved_keys_are_neither_sent_nor_captured() {
        let mut rig = Rig::new();
        let tab = || pressed(keyboard::Key::Named(Key::Tab), None, Modifiers::CTRL);
        let switching: fn(&keyboard::Key, Modifiers) -> bool = |key, held| held.control() && *key == keyboard::Key::Named(Key::Tab);
        assert_eq!(rig.deliver(true, Some(switching), tab(), NOWHERE), (vec![], false));
        // Other keys are the terminal's still.
        assert_eq!(rig.deliver(true, Some(switching), typed("a"), NOWHERE), (vec![Said::Typed("a".into())], true));
        // Without a predicate, all of them are.
        assert_eq!(rig.deliver(true, None, tab(), NOWHERE), (vec![Said::Typed("\t".into())], true));
    }

    #[test]
    fn a_block_cursor_without_the_focus_is_an_outline() {
        assert_eq!(cursor_shape(CursorShape::Block, true), CursorShape::Block);
        assert_eq!(cursor_shape(CursorShape::Block, false), CursorShape::HollowBlock);
        // The others are as thin as they were, and a hidden one stays so.
        for shape in [CursorShape::Beam, CursorShape::Underline, CursorShape::Hidden, CursorShape::HollowBlock] {
            assert_eq!(cursor_shape(shape, false), shape);
        }
    }

    #[test]
    fn a_program_that_asked_is_told_when_the_focus_changes() {
        let mut rig = Rig::new();
        let redraw = || Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
        let size = rig.deliver(true, None, redraw(), NOWHERE).0;
        assert!(matches!(size[..], [Said::Sized(_)]), "{size:?}");
        // Nobody asked yet.
        assert_eq!(rig.deliver(false, None, redraw(), NOWHERE).0, []);
        rig.terminal.show("\x1b[?1004h", false);
        assert_eq!(rig.deliver(false, None, redraw(), NOWHERE).0, []);
        assert_eq!(rig.deliver(true, None, redraw(), NOWHERE).0, [Said::Typed("\x1b[I".into())]);
        assert_eq!(rig.deliver(true, None, redraw(), NOWHERE).0, []);
        assert_eq!(rig.deliver(false, None, redraw(), NOWHERE).0, [Said::Typed("\x1b[O".into())]);
    }

    #[test]
    fn another_terminal_in_the_same_place_hears_its_size() {
        let mut rig = Rig::new();
        let redraw = || Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
        let [Said::Sized(size)] = rig.deliver(true, None, redraw(), NOWHERE).0[..] else { panic!("no size") };
        assert_eq!(rig.deliver(true, None, redraw(), NOWHERE).0, []);
        rig.terminal = Rig::new().terminal;
        assert_eq!(rig.deliver(true, None, redraw(), NOWHERE).0, [Said::Sized(size)]);
        // What the machine forgot the start of has its size still.
        rig.terminal.clear();
        assert_eq!(rig.deliver(true, None, redraw(), NOWHERE).0, []);
    }

    #[test]
    fn a_program_hears_of_the_pointer_only_over_the_terminal() {
        let mut rig = Rig::new();
        rig.terminal.show("\x1b[?1003h\x1b[?1006h", false);
        let to = |x: f32| (Event::Mouse(mouse::Event::CursorMoved { position: Point::new(x, 50.0) }), mouse::Cursor::Available(Point::new(x, 50.0)));
        let typed = |said: Vec<Said>| matches!(said[..], [Said::Typed(_)]);
        let (event, cursor) = to(100.0);
        assert!(typed(rig.deliver(true, None, event, cursor).0));
        let (event, cursor) = to(900.0);
        assert_eq!(rig.deliver(true, None, event, cursor).0, []);
        // A button that was pressed over it is the program's until it is let go.
        let over = to(100.0).1;
        assert_eq!(rig.deliver(true, None, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), over).0.len(), 2);
        let (event, cursor) = to(900.0);
        assert!(typed(rig.deliver(true, None, event, cursor).0));
        assert!(typed(rig.deliver(true, None, Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), cursor).0));
    }

    #[test]
    fn a_menu_is_only_for_who_has_no_use_for_the_button() {
        let mut rig = Rig::new();
        let at = Point::new(100.0, 50.0);
        let press = || Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
        assert_eq!(rig.deliver(true, None, press(), mouse::Cursor::Available(at)).0, [Said::Focused, Said::Menu(at)]);
        rig.terminal.show("\x1b[?1000h", false);
        assert!(matches!(rig.deliver(true, None, press(), mouse::Cursor::Available(at)).0[..], [Said::Focused, Said::Typed(_)]));
    }

    #[test]
    fn scrolling_is_told_when_there_is_something_to_see() {
        let mut rig = Rig::new();
        let over = mouse::Cursor::Available(Point::new(100.0, 50.0));
        let wheel = |y| Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y } });
        assert_eq!(rig.deliver(true, None, wheel(1.0), over).0, []);
        rig.terminal.show(&"line\r\n".repeat(100), false);
        assert_eq!(rig.deliver(true, None, wheel(1.0), over).0, [Said::Scrolled]);
        assert_eq!(rig.terminal.scrolled().below, 3);
        // Whoever types wants to see what.
        assert_eq!(rig.deliver(true, None, typed("a"), NOWHERE).0, [Said::Scrolled, Said::Typed("a".into())]);
        assert_eq!(rig.terminal.scrolled().below, 0);
    }
}
