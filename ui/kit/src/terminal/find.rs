//! Looking for words in what a terminal shows and has above it.

use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Point};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

use super::Shared;

/// How many places there are, and which of them is being looked at, counted from the top and
/// from 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Found {
    pub count: usize,
    pub at: usize,
}

/// What is looked for, and where it is.
pub struct Finding {
    pattern: RegexSearch,
    /// From the top. Their lines count from the top of the screen, so they are only good until
    /// something more is printed.
    places: Vec<Match>,
    at: usize,
}

impl Finding {
    fn new<T>(words: &str, is_exact: bool, term: &Term<T>) -> Finding {
        let mut pattern = String::from(if is_exact { "(?-i)" } else { "(?i)" });
        for letter in words.chars() {
            // What a pattern gives a meaning to.
            if r"\.+*?()|[]{}^$#&-~".contains(letter) {
                pattern.push('\\');
            }
            pattern.push(letter);
        }
        let pattern = RegexSearch::new(&pattern).unwrap_or_else(|e| panic!("{words:?} can't be looked for: {e}"));
        let mut finding = Finding { pattern, places: Vec::new(), at: 0 };
        finding.again(term);
        // What was printed last is wanted most often.
        finding.at = finding.places.len().saturating_sub(1);
        finding
    }

    /// Looks again. More is printed at the end, so the same one keeps its number.
    pub fn again<T>(&mut self, term: &Term<T>) {
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        self.places = RegexIter::new(start, end, Direction::Right, term, &mut self.pattern).collect();
        self.at = self.at.min(self.places.len().saturating_sub(1));
    }

    /// Whether something that was found is there, and then whether it is the one looked at.
    pub fn covers(&self, point: Point) -> Option<bool> {
        let at = self.places.partition_point(|place| *place.end() < point);
        self.places.get(at).filter(|place| place.contains(&point)).map(|_| at == self.at)
    }

    fn found(&self) -> Found {
        let count = self.places.len();
        Found { count, at: if count == 0 { 0 } else { self.at + 1 } }
    }
}

impl Shared {
    /// Looks for words, and shows the last place they are in. Nothing is looked for any more
    /// when there are none.
    pub fn find(&self, words: &str, is_exact: bool) {
        let emulator = &mut *self.lock();
        emulator.finding = (!words.is_empty()).then(|| Finding::new(words, is_exact, &emulator.term));
        self.show_found(emulator);
    }

    /// Shows the next place, or the one before, and round.
    pub fn find_next(&self, back: bool) {
        let emulator = &mut *self.lock();
        let Some(finding) = &mut emulator.finding else { return };
        if let Some(last) = finding.places.len().checked_sub(1) {
            finding.at = match (finding.at, back) {
                (0, true) => last,
                (at, true) => at - 1,
                (at, false) if at == last => 0,
                (at, false) => at + 1,
            };
        }
        self.show_found(emulator);
    }

    fn show_found(&self, emulator: &mut super::emulator::Emulator) {
        if let Some(place) = emulator.finding.as_ref().and_then(|finding| finding.places.get(finding.at)) {
            emulator.term.scroll_to_point(*place.start());
        }
    }

    pub fn found(&self) -> Found {
        self.lock().finding.as_ref().map(Finding::found).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use iced::futures::channel::mpsc::unbounded;

    use super::*;
    use crate::terminal::remote::Screen;
    use crate::terminal::{Look, Size};

    fn with(text: &str, cols: u16) -> Shared {
        let terminal = Shared::new(unbounded().0, Look::sunday());
        terminal.lock().resize(Size { cols, rows: 4 });
        terminal.show(text, false);
        terminal
    }

    fn at(terminal: &Shared) -> (usize, usize) {
        let Found { count, at } = terminal.found();
        (at, count)
    }

    #[test]
    fn finds_words_as_they_are_written() {
        let terminal = with("a.b A.B axb\r\n$x {1} (a|b) \\d ~", 40);
        for (words, is_exact, count) in
            [("a.b", false, 2), ("a.b", true, 1), ("A.B", false, 2), ("{1}", true, 1), ("(a|b)", true, 1), ("\\d", true, 1), ("$x", true, 1), ("~", true, 1), ("none", false, 0), ("", false, 0)]
        {
            terminal.find(words, is_exact);
            assert_eq!(terminal.found().count, count, "{words}");
        }
    }

    #[test]
    fn goes_from_the_last_one_up_and_round() {
        let terminal = with(&"one\r\ntwo\r\n".repeat(10), 20);
        terminal.find("one", false);
        assert_eq!((at(&terminal), terminal.scrolled().below), ((10, 10), 0));
        terminal.find_next(true);
        assert_eq!(at(&terminal), (9, 10));
        for _ in 0..8 {
            terminal.find_next(true);
        }
        assert_eq!((at(&terminal), terminal.scrolled().above), ((1, 10), 0), "it is in view");
        terminal.find_next(true);
        assert_eq!((at(&terminal), terminal.scrolled().below), ((10, 10), 2));
        terminal.find_next(false);
        assert_eq!(at(&terminal), (1, 10));
    }

    #[test]
    fn keeps_to_the_same_one_while_more_is_printed() {
        let terminal = with("one\r\none\r\n", 20);
        terminal.find("one", false);
        assert!(terminal.lock().finding.as_ref().and_then(|it| it.covers(Point::new(1.into(), Column(2)))) == Some(true));
        terminal.show("one\r\n\n\n", false);
        terminal.noticed();
        assert_eq!(at(&terminal), (2, 3));
        let emulator = terminal.lock();
        let covers = |line: i32, column| emulator.finding.as_ref().and_then(|it| it.covers(Point::new(line.into(), Column(column))));
        assert_eq!((covers(-2, 0), covers(-1, 0), covers(-1, 3), covers(0, 0)), (Some(false), Some(true), None, Some(false)));
    }

    #[test]
    fn finds_what_goes_on_in_the_next_line() {
        let terminal = with("12345678needle", 10);
        terminal.find("needle", false);
        assert_eq!(at(&terminal), (1, 1));
    }
}
