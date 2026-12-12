//! The terminal itself: what programs print goes in, and comes out as a grid of characters
//! to draw. The work is alacritty's (`alacritty_terminal`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{ClipboardType, Config};
use alacritty_terminal::vte::ansi::{Processor, Rgb};
use iced::futures::channel::mpsc::UnboundedSender;

use super::screen::{self, CELL_HEIGHT};
use crate::session::State;
use crate::session::remote;

/// Lines kept above the screen. The machine keeps the last megabyte or more.
const SCROLLBACK: usize = 10_000;

/// Something for the screen's own thread.
#[derive(Debug, Clone)]
pub enum Happening {
    /// There is something new to draw.
    Changed,
    Bell,
    /// A program on the machine put this on the clipboard.
    Copied(ClipboardType, String),
    State(State),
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
}

impl Emulator {
    fn new(size: Size) -> Emulator {
        let wants = Wants::default();
        let config = Config { scrolling_history: SCROLLBACK, ..Config::default() };
        Emulator { term: Term::new(config, &size, wants.clone()), parser: Processor::new(), wants, size }
    }

    /// True if it has another size now.
    pub fn resize(&mut self, size: Size) -> bool {
        if size == self.size {
            return false;
        }
        self.size = size;
        self.term.resize(size);
        true
    }
}

/// The terminal, shared by the thread that hears from the machine and the one that draws.
#[derive(Clone)]
pub struct Shared {
    emulator: Arc<Mutex<Emulator>>,
    happenings: UnboundedSender<Happening>,
    /// A `Changed` is on its way, so another would be no use.
    told: Arc<AtomicBool>,
}

impl Shared {
    pub fn new(happenings: UnboundedSender<Happening>) -> Shared {
        Shared { emulator: Arc::new(Mutex::new(Emulator::new(FIRST_SIZE))), happenings, told: Arc::default() }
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
                    let [r, g, b, _] = screen::color_number(index, emulator.term.colors()).into_rgba8();
                    answers.push(format(Rgb { r, g, b }));
                }
                Event::TextAreaSizeRequest(format) => answers.push(format(WindowSize {
                    num_lines: emulator.size.rows,
                    num_cols: emulator.size.cols,
                    cell_width: screen::cell_width().round() as u16,
                    cell_height: CELL_HEIGHT as u16,
                })),
                Event::ClipboardStore(which, text) => self.tell(Happening::Copied(which, text)),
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
        *emulator = Emulator::new(emulator.size);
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
