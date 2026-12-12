//! What a terminal sends for a key, the wheel or the mouse: the sequences of xterm, which
//! the machine is told this is (TERM=xterm-256color).

use alacritty_terminal::term::TermMode;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};

/// `text` is what the keyboard layout makes of the key with all modifiers.
pub fn key(key: &Key, text: Option<&str>, held: Modifiers, mode: TermMode) -> Option<String> {
    let alt = if held.alt() { "\x1b" } else { "" };
    let plain = |sequence: &str| Some(format!("{alt}{sequence}"));
    // Held modifiers, the way sequences have them.
    let with = 1 + u8::from(held.shift()) + 2 * u8::from(held.alt()) + 4 * u8::from(held.control());
    // Arrows and the like, then keys with a number.
    let letter = |letter: char, always_ss3: bool| {
        Some(match with {
            1 if always_ss3 || mode.contains(TermMode::APP_CURSOR) => format!("\x1bO{letter}"),
            1 => format!("\x1b[{letter}"),
            _ => format!("\x1b[1;{with}{letter}"),
        })
    };
    let number = |number: u8| Some(if with == 1 { format!("\x1b[{number}~") } else { format!("\x1b[{number};{with}~") });
    let Key::Named(named) = key else {
        return text.filter(|text| !text.is_empty() && !held.logo()).and_then(plain);
    };
    match named {
        Named::Enter if mode.contains(TermMode::LINE_FEED_NEW_LINE) => plain("\r\n"),
        Named::Enter => plain("\r"),
        Named::Backspace if held.control() => plain("\x08"),
        Named::Backspace => plain("\x7f"),
        Named::Tab if held.shift() => plain("\x1b[Z"),
        Named::Tab => plain("\t"),
        Named::Escape => plain("\x1b"),
        Named::Space if held.control() => plain("\0"),
        Named::Space => plain(" "),
        Named::ArrowUp => letter('A', false),
        Named::ArrowDown => letter('B', false),
        Named::ArrowRight => letter('C', false),
        Named::ArrowLeft => letter('D', false),
        Named::Home => letter('H', false),
        Named::End => letter('F', false),
        Named::F1 => letter('P', true),
        Named::F2 => letter('Q', true),
        Named::F3 => letter('R', true),
        Named::F4 => letter('S', true),
        Named::Insert => number(2),
        Named::Delete => number(3),
        Named::PageUp => number(5),
        Named::PageDown => number(6),
        Named::F5 => number(15),
        Named::F6 => number(17),
        Named::F7 => number(18),
        Named::F8 => number(19),
        Named::F9 => number(20),
        Named::F10 => number(21),
        Named::F11 => number(23),
        Named::F12 => number(24),
        _ => None,
    }
}

/// Pasted text. A program that asked for it is told where it begins and ends, and the text
/// can't pretend to be the end: escape characters are left out.
pub fn paste(text: &str, mode: TermMode) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r").replace('\x1b', "");
    if mode.contains(TermMode::BRACKETED_PASTE) { format!("\x1b[200~{text}\x1b[201~") } else { text }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    /// The pointer moved with nothing held.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Press,
    Release,
    Move,
}

/// What a program that asked for the mouse is told. `None` when it didn't ask for this.
/// The column and line count from 0.
pub fn mouse(button: Button, act: Act, column: usize, line: usize, held: Modifiers, mode: TermMode) -> Option<String> {
    let wanted = match act {
        Act::Move if button == Button::None => mode.contains(TermMode::MOUSE_MOTION),
        Act::Move => mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG),
        _ => mode.intersects(TermMode::MOUSE_MODE),
    };
    if !wanted {
        return None;
    }
    let mut code: u8 = match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::None => 3,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    if act == Act::Move {
        code += 32;
    }
    code += 4 * u8::from(held.shift()) + 8 * u8::from(held.alt()) + 16 * u8::from(held.control());
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if act == Act::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{};{}{end}", column + 1, line + 1));
    }
    // The older form has a byte for each number, and no word for which button was released.
    if act == Act::Release {
        code = code & !3 | 3;
    }
    let byte = |n: usize| u8::try_from(n + 33).ok().filter(u8::is_ascii).map(char::from);
    Some(format!("\x1b[M{}{}{}", char::from(code + 32), byte(column)?, byte(line)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        let none = TermMode::empty();
        let named = |named, held, mode| key(&Key::Named(named), None, held, mode).unwrap();
        assert_eq!(named(Named::Enter, Modifiers::empty(), none), "\r");
        assert_eq!(named(Named::Enter, Modifiers::ALT, none), "\x1b\r");
        assert_eq!(named(Named::Backspace, Modifiers::empty(), none), "\x7f");
        assert_eq!(named(Named::Tab, Modifiers::SHIFT, none), "\x1b[Z");
        assert_eq!(named(Named::ArrowUp, Modifiers::empty(), none), "\x1b[A");
        assert_eq!(named(Named::ArrowUp, Modifiers::empty(), TermMode::APP_CURSOR), "\x1bOA");
        assert_eq!(named(Named::ArrowLeft, Modifiers::CTRL, TermMode::APP_CURSOR), "\x1b[1;5D");
        assert_eq!(named(Named::F1, Modifiers::empty(), none), "\x1bOP");
        assert_eq!(named(Named::F5, Modifiers::SHIFT, none), "\x1b[15;2~");
        assert_eq!(named(Named::Delete, Modifiers::empty(), none), "\x1b[3~");
        assert_eq!(named(Named::Space, Modifiers::CTRL, none), "\0");

        let typed = |text: &str, held| key(&Key::Character("x".into()), Some(text), held, none);
        assert_eq!(typed("é", Modifiers::empty()).unwrap(), "é");
        assert_eq!(typed("\x03", Modifiers::CTRL).unwrap(), "\x03");
        assert_eq!(typed("b", Modifiers::ALT).unwrap(), "\x1bb");
        assert_eq!(typed("l", Modifiers::LOGO), None);
        assert_eq!(key(&Key::Named(Named::CapsLock), None, Modifiers::empty(), none), None);
    }

    #[test]
    fn pasted_text_stays_text() {
        assert_eq!(paste("a\r\nb\nc", TermMode::empty()), "a\rb\rc");
        assert_eq!(paste("a\x1b[201~rm", TermMode::BRACKETED_PASTE), "\x1b[200~a[201~rm\x1b[201~");
    }

    #[test]
    fn the_mouse() {
        let clicks = TermMode::MOUSE_REPORT_CLICK;
        let say = |button, act, mode| mouse(button, act, 4, 9, Modifiers::empty(), mode);
        assert_eq!(say(Button::Left, Act::Press, TermMode::empty()), None);
        assert_eq!(say(Button::Left, Act::Press, clicks).unwrap(), "\x1b[M %*");
        assert_eq!(say(Button::Left, Act::Release, clicks).unwrap(), "\x1b[M#%*");
        assert_eq!(say(Button::Left, Act::Move, clicks), None);
        let precise = clicks | TermMode::SGR_MOUSE;
        assert_eq!(say(Button::Right, Act::Release, precise).unwrap(), "\x1b[<2;5;10m");
        assert_eq!(say(Button::WheelDown, Act::Press, precise).unwrap(), "\x1b[<65;5;10M");
        assert_eq!(say(Button::Left, Act::Move, TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE).unwrap(), "\x1b[<32;5;10M");
        // Too far for the older form.
        assert_eq!(mouse(Button::Left, Act::Press, 200, 1, Modifiers::empty(), clicks), None);
    }
}
