//! The terminal itself: what programs print goes in, and comes out as a grid of characters
//! to draw. The work is alacritty's (`alacritty_terminal`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{ClipboardType, Config, TermMode};
use alacritty_terminal::vte::ansi::{Processor, Rgb};
use iced::advanced::clipboard;
use iced::futures::channel::mpsc::UnboundedSender;

use super::find::Finding;
use super::remote::{self, State};
use super::{Look, keys};

/// Lines kept above the screen. The machine keeps the last megabyte or more.
const SCROLLBACK: usize = 10_000;

/// Something for the screen's own thread.
#[derive(Debug, Clone)]
pub enum Happening {
    /// There is something new to draw.
    Changed,
    Bell,
    /// A program on the machine put this on the clipboard.
    Copied(clipboard::Kind, String),
    /// A new terminal is there, with this session id.
    Opened(String),
    State(State),
    /// The terminal is gone for good: there is nothing to go back to.
    Gone,
    /// The session is over.
    Over,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.rows.into()
    }

    fn columns(&self) -> usize {
        self.cols.into()
    }
}

/// Before the window says how large it is.
const FIRST_SIZE: Size = Size { cols: 80, rows: 24 };

/// What the terminal wants done, until `show` returns it.
#[derive(Clone, Default)]
pub struct Wants(Arc<Mutex<Vec<Event>>>);

impl EventListener for Wants {
    fn send_event(&self, event: Event) {
        self.0.lock().expect("no thread panics with it").push(event);
    }
}

pub struct Emulator {
    pub term: Term<Wants>,
    parser: Processor,
    wants: Wants,
    size: Size,
    /// The machine was told the size.
    is_sized: bool,
    pub(super) finding: Option<Finding>,
}

impl Emulator {
    fn new(size: Size) -> Emulator {
        let wants = Wants::default();
        let config = Config { scrolling_history: SCROLLBACK, ..Config::default() };
        Emulator { term: Term::new(config, &size, wants.clone()), parser: Processor::new(), wants, size, is_sized: false, finding: None }
    }

    /// True if it has another size now, or the first that is more than a guess.
    pub fn resize(&mut self, size: Size) -> bool {
        if std::mem::replace(&mut self.is_sized, true) && size == self.size {
            return false;
        }
        self.size = size;
        self.term.resize(size);
        true
    }
}

/// How far a terminal is scrolled, in lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scrolled {
    /// Lines that can't be seen, above and below.
    pub above: usize,
    pub below: usize,
    pub shown: usize,
}

/// The terminal, shared by the thread that hears from the machine and the one that draws.
#[derive(Clone)]
pub struct Shared {
    emulator: Arc<Mutex<Emulator>>,
    happenings: UnboundedSender<Happening>,
    look: Arc<Mutex<Arc<Look>>>,
    /// A `Changed` is on its way, so another would be no use.
    told: Arc<AtomicBool>,
}

impl Shared {
    pub fn new(happenings: UnboundedSender<Happening>, look: Look) -> Shared {
        Shared { emulator: Arc::new(Mutex::new(Emulator::new(FIRST_SIZE))), happenings, look: Arc::new(Mutex::new(Arc::new(look))), told: Arc::default() }
    }

    /// How it looks, which is also how it answers a program that asks for its colours.
    pub fn look(&self) -> Arc<Look> {
        self.look.lock().expect("no thread panics with it").clone()
    }

    /// Gives it another look from now on. The screen finds out with its next frame how many
    /// lines and columns that leaves room for.
    pub fn set_look(&self, look: Look) {
        *self.look.lock().expect("no thread panics with it") = Arc::new(look);
    }

    pub fn lock(&self) -> MutexGuard<'_, Emulator> {
        self.emulator.lock().expect("no thread panics with it")
    }

    /// The program ends when its window does, so a missing one needs no word.
    pub fn tell(&self, happening: Happening) {
        let _ = self.happenings.unbounded_send(happening);
    }

    fn changed(&self) {
        if !self.told.swap(true, Ordering::SeqCst) {
            self.tell(Happening::Changed);
        }
    }

    /// A `Changed` has arrived, and what there is now will be drawn.
    pub fn noticed(&self) {
        self.told.store(false, Ordering::SeqCst);
        let emulator = &mut *self.lock();
        if let Some(finding) = &mut emulator.finding {
            finding.again(&emulator.term);
        }
    }

    /// Whether a shell waits for a command: it says that pasted text may come, as bash, zsh and
    /// fish do at their prompt, and only there. Other shells are never seen to wait.
    pub fn is_at_prompt(&self) -> bool {
        let mode = *self.lock().term.mode();
        mode.contains(TermMode::BRACKETED_PASTE) && !mode.contains(TermMode::ALT_SCREEN)
    }

    pub fn selected(&self) -> Option<String> {
        self.lock().term.selection_to_string().filter(|text| !text.is_empty())
    }

    pub fn select_all(&self) {
        let term = &mut self.lock().term;
        let mut all = Selection::new(SelectionType::Simple, Point::new(term.topmost_line(), Column(0)), Side::Left);
        all.update(Point::new(term.bottommost_line(), term.last_column()), Side::Right);
        term.selection = Some(all);
    }

    /// What to type for text that is pasted.
    pub fn pasted(&self, text: &str) -> String {
        keys::paste(text, *self.lock().term.mode())
    }

    pub fn scrolled(&self) -> Scrolled {
        let emulator = self.lock();
        let grid = emulator.term.grid();
        Scrolled { above: grid.history_size() - grid.display_offset(), below: grid.display_offset(), shown: grid.screen_lines() }
    }

    /// Leaves this many lines below what is seen, or as many as there are.
    pub fn scroll_to(&self, below: usize) {
        let term = &mut self.lock().term;
        let (below, now) = (below.min(term.grid().history_size()), term.grid().display_offset());
        term.scroll_display(Scroll::Delta(below as i32 - now as i32));
    }

    /// Takes away everything but the line with the cursor, which comes to the top. A program
    /// that fills the screen has that drawn itself, and nothing above it: false then.
    pub fn clear_away(&self) -> bool {
        let mut emulator = self.lock();
        let term = &mut emulator.term;
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return false;
        }
        term.selection = None;
        let (line, end) = (term.grid().cursor.point.line, Line(term.screen_lines() as i32));
        let grid = term.grid_mut();
        grid.scroll_up(&(Line(0)..end), line.0 as usize);
        grid.cursor.point.line = Line(0);
        grid.clear_history();
        drop(emulator);
        self.changed();
        true
    }

    /// Does what the terminal wants, and returns its answers to the program. Nothing that was
    /// wanted by `old` text is done: it was at the time, or nobody was there.
    fn serve(&self, emulator: &mut Emulator, old: bool) -> Vec<String> {
        let wants = std::mem::take(&mut *emulator.wants.0.lock().expect("no thread panics with it"));
        if old {
            return Vec::new();
        }
        let mut answers = Vec::new();
        for want in wants {
            match want {
                Event::PtyWrite(answer) => answers.push(answer),
                Event::ColorRequest(index, format) => {
                    let [r, g, b, _] = self.look().color_number(index, emulator.term.colors()).into_rgba8();
                    answers.push(format(Rgb { r, g, b }));
                }
                Event::TextAreaSizeRequest(format) => answers.push(format(WindowSize {
                    num_lines: emulator.size.rows,
                    num_cols: emulator.size.cols,
                    cell_width: self.look().cell_width().round() as u16,
                    cell_height: self.look().line_height as u16,
                })),
                Event::ClipboardStore(which, text) => self.tell(Happening::Copied(kind(which), text)),
                Event::Bell => self.tell(Happening::Bell),
                // Reading the clipboard is switched off (Osc52::OnlyCopy): a machine has no
                // business knowing what was copied elsewhere.
                Event::ClipboardLoad(..) => {}
                Event::Title(_) | Event::ResetTitle | Event::MouseCursorDirty | Event::CursorBlinkingChange => {}
                Event::Wakeup | Event::Exit | Event::ChildExit(_) => {}
            }
        }
        answers
    }
}

fn kind(which: ClipboardType) -> clipboard::Kind {
    match which {
        ClipboardType::Clipboard => clipboard::Kind::Standard,
        ClipboardType::Selection => clipboard::Kind::Primary,
    }
}

impl remote::Screen for Shared {
    fn show(&self, text: &str, old: bool) -> Vec<String> {
        let mut emulator = self.lock();
        let Emulator { term, parser, .. } = &mut *emulator;
        parser.advance(term, text.as_bytes());
        let answers = self.serve(&mut emulator, old);
        drop(emulator);
        self.changed();
        answers
    }

    fn clear(&self) {
        let mut emulator = self.lock();
        let (is_sized, finding) = (emulator.is_sized, emulator.finding.take());
        *emulator = Emulator { is_sized, finding, ..Emulator::new(emulator.size) };
        drop(emulator);
        self.changed();
    }

    /// A program can ask for several changes to show at once (mode 2026). If it doesn't say
    /// when, they show after a short time.
    fn settle(&self) -> (Vec<String>, Option<Instant>) {
        let mut emulator = self.lock();
        let Some(until) = emulator.parser.sync_timeout().sync_timeout() else { return (Vec::new(), None) };
        if until > Instant::now() {
            return (Vec::new(), Some(until));
        }
        let Emulator { term, parser, .. } = &mut *emulator;
        parser.stop_sync(term);
        let answers = self.serve(&mut emulator, false);
        drop(emulator);
        self.changed();
        (answers, None)
    }
}

#[cfg(test)]
mod tests {
    use iced::Color;
    use iced::futures::channel::mpsc::unbounded;

    use super::*;
    use crate::terminal::remote::Screen;

    fn terminal(look: Look) -> Shared {
        Shared::new(unbounded().0, look)
    }

    /// What a program that asks for the background, the foreground, the colour 1 and the size
    /// of the window in pixels is answered.
    fn answers(terminal: &Shared) -> Vec<String> {
        ["\x1b]11;?\x07", "\x1b]10;?\x07", "\x1b]4;1;?\x07", "\x1b[14t"].iter().flat_map(|ask| terminal.show(ask, false)).collect()
    }

    #[test]
    fn each_terminal_answers_with_the_look_it_has() {
        let sunday = Look::sunday();
        let mut other = Look::sunday();
        other.background = Color::from_rgb8(0x10, 0x20, 0x30);
        other.foreground = Color::from_rgb8(0xa0, 0xb0, 0xc0);
        other.ansi[1] = Color::from_rgb8(0xff, 0x00, 0x80);
        other.size = 20.0;
        other.line_height = 30.0;

        let rgb = |color: Color| {
            let [r, g, b, _] = color.into_rgba8();
            format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}")
        };
        let expected = |look: &Look| {
            vec![
                format!("\x1b]11;{}\x07", rgb(look.background)),
                format!("\x1b]10;{}\x07", rgb(look.foreground)),
                format!("\x1b]4;1;{}\x07", rgb(look.ansi[1])),
                // 24 lines and 80 columns, until the screen says what it has.
                format!("\x1b[4;{};{}t", 24 * look.line_height as u16, 80 * look.cell_width().round() as u16),
            ]
        };
        let (first, second) = (terminal(sunday.clone()), terminal(other.clone()));
        assert_eq!(answers(&first), expected(&sunday));
        assert_eq!(answers(&second), expected(&other));
        assert_ne!(expected(&sunday), expected(&other));
        // Another one later is everybody's who has the terminal.
        let same = first.clone();
        first.set_look(other.clone());
        assert_eq!(answers(&same), expected(&other));
    }

    #[test]
    fn a_prompt_is_where_a_shell_says_that_pasted_text_may_come() {
        let terminal = terminal(Look::sunday());
        terminal.show("login: ada\r\nPassword: ", false);
        assert!(!terminal.is_at_prompt());
        terminal.show("\r\n\x1b[?2004hada@den:~$ ", false);
        assert!(terminal.is_at_prompt());
        assert_eq!(terminal.pasted("a\nb"), "\x1b[200~a\rb\x1b[201~");
        // What runs switches it off, or fills the screen.
        terminal.show("\x1b[?2004l", false);
        assert!(!terminal.is_at_prompt());
        terminal.show("\x1b[?2004h\x1b[?1049h", false);
        assert!(!terminal.is_at_prompt());
    }

    #[test]
    fn clearing_leaves_the_line_with_the_cursor() {
        let terminal = terminal(Look::sunday());
        terminal.show(&"line\r\n".repeat(100), false);
        terminal.show("ada@den:~$ ls", false);
        terminal.scroll_to(5);
        assert_eq!(terminal.scrolled(), Scrolled { above: 72, below: 5, shown: 24 });
        assert!(terminal.clear_away());
        assert_eq!(terminal.scrolled(), Scrolled { above: 0, below: 0, shown: 24 });
        terminal.select_all();
        assert_eq!(terminal.selected().map(|text| text.trim_end().to_owned()), Some("ada@den:~$ ls".into()));
        // The cursor went along.
        terminal.show(" -l", false);
        terminal.select_all();
        assert_eq!(terminal.selected().map(|text| text.trim_end().to_owned()), Some("ada@den:~$ ls -l".into()));
        terminal.show("\x1b[?1049h", false);
        assert!(!terminal.clear_away());
    }
}
