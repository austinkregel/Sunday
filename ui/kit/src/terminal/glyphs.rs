//! Characters that have to fill their cell, or meet the ones beside it: lines, blocks,
//! braille and the arrows of prompts. They are drawn from rectangles, because no font fits a
//! cell that well.
//!
//! Everything here is in pixels of the screen, and every rectangle covers whole ones. A part
//! of a pixel would be blended, and show as a seam between two cells.

use iced::{Color, Rectangle};

use super::boxes::ARMS;

/// Whether `draw` does something with the character, but for the three diagonal lines.
pub fn is_drawn(character: char) -> bool {
    matches!(character, '\u{2500}'..='\u{259f}' | '\u{2800}'..='\u{28ff}' | '\u{e0b0}' | '\u{e0b2}')
}

/// Draws a character into its cell with `fill`. `thin` is how thick a thin line is. False if
/// the character is one for a font.
pub fn draw(character: char, cell: Rectangle, thin: f32, color: Color, mut fill: impl FnMut(Rectangle, Color)) -> bool {
    // A part of the cell, from 0 to 1 each way.
    let part = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let (left, top) = ((cell.width * x0).round(), (cell.height * y0).round());
        let (right, bottom) = ((cell.width * x1).round(), (cell.height * y1).round());
        Rectangle { x: cell.x + left, y: cell.y + top, width: right - left, height: bottom - top }
    };
    match character {
        '\u{2500}'..='\u{257f}' => {
            let Some(arms) = ARMS[character as usize - 0x2500] else { return false };
            lines(arms, cell, thin, |part| fill(part, color));
        }
        '▀' => fill(part(0.0, 0.0, 1.0, 0.5), color),
        '▁'..='█' => fill(part(0.0, 1.0 - eighths(character, '▁'), 1.0, 1.0), color),
        // From seven eighths down to one.
        '▉'..='▏' => fill(part(0.0, 0.0, 1.0 - eighths(character, '▉'), 1.0), color),
        '▐' => fill(part(0.5, 0.0, 1.0, 1.0), color),
        '░' | '▒' | '▓' => fill(cell, Color { a: color.a * (character as u32 - 0x2590) as f32 / 4.0, ..color }),
        '▔' => fill(part(0.0, 0.0, 1.0, 0.125), color),
        '▕' => fill(part(0.875, 0.0, 1.0, 1.0), color),
        '▖'..='▟' => {
            // Upper left, upper right, lower left, lower right.
            const QUARTERS: [u8; 10] = [0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111];
            let quarters = QUARTERS[character as usize - '▖' as usize];
            for (bit, x, y) in [(0b1000, 0.0, 0.0), (0b0100, 0.5, 0.0), (0b0010, 0.0, 0.5), (0b0001, 0.5, 0.5)] {
                if quarters & bit != 0 {
                    fill(part(x, y, x + 0.5, y + 0.5), color);
                }
            }
        }
        '\u{2800}'..='\u{28ff}' => {
            let dots = character as u32 - 0x2800;
            let size = (cell.width / 5.0).round().max(1.0);
            // Dots 1 to 8, by column and row.
            for (bit, (column, row)) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)].into_iter().enumerate() {
                if dots & 1 << bit != 0 {
                    let middle = part(0.25 + 0.5 * column as f32, 0.125 + 0.25 * row as f32, 0.0, 0.0);
                    let (x, y) = ((middle.x - size / 2.0).round(), (middle.y - size / 2.0).round());
                    fill(Rectangle { x, y, width: size, height: size }, color);
                }
            }
        }
        // The solid arrows of Powerline prompts, a row of pixels at a time.
        '\u{e0b0}' | '\u{e0b2}' => {
            let slices = cell.height;
            for slice in 0..slices as u32 {
                let (top, bottom) = (slice as f32 / slices, (slice + 1) as f32 / slices);
                let width = 1.0 - ((top + bottom) - 1.0).abs();
                fill(if character == '\u{e0b0}' { part(0.0, top, width, bottom) } else { part(1.0 - width, top, 1.0, bottom) }, color);
            }
        }
        _ => return false,
    }
    true
}

fn eighths(character: char, first: char) -> f32 {
    (character as u32 - first as u32 + 1) as f32 / 8.0
}

/// The strokes of a line, by weight: where each starts beside the middle stroke, and its
/// thickness, both in thin lines.
fn strokes(weight: u8) -> &'static [(f32, f32)] {
    match weight {
        0 => &[],
        1 => &[(0.0, 1.0)],
        2 => &[(-0.5, 2.0)],
        _ => &[(-1.0, 1.0), (1.0, 1.0)],
    }
}

/// Draws the arms: left, up, right and down, by weight.
fn lines([left, up, right, down]: [u8; 4], cell: Rectangle, thin: f32, mut fill: impl FnMut(Rectangle)) {
    let middle_x = cell.x + ((cell.width - thin) / 2.0).floor();
    let middle_y = cell.y + ((cell.height - thin) / 2.0).floor();
    let px = |offset: f32| (offset * thin).floor();

    // Where a stroke has to begin and end beside the middle, to make a corner with the line
    // it meets, whose halves are `before` and `after` it: over the whole of that line, so
    // that the corner is closed. But it stops at the near stroke of a double line that goes
    // off on its side, so that the space within that stays open, and so does a single one
    // that doesn't go on beyond a double one.
    let reach = |offset: f32, thick: f32, before: u8, after: u8, beyond: u8| -> (f32, f32) {
        let single = strokes(1) == [(offset, thick)] || strokes(2) == [(offset, thick)];
        let stops = match single {
            true => before == 3 && after == 3 && beyond == 0,
            false => (if offset < 0.0 { before } else { after }) == 3,
        };
        if stops {
            return (px(1.0), px(0.0));
        }
        let crossed = strokes(before.max(after).max(1));
        let (first, last) = (crossed[0], crossed[crossed.len() - 1]);
        (px(first.0), px(last.0) + px(last.1))
    };
    for &(offset, thick) in strokes(left) {
        let (_, end) = reach(offset, thick, up, down, right);
        fill(Rectangle { x: cell.x, y: middle_y + px(offset), width: middle_x + end - cell.x, height: px(thick) });
    }
    for &(offset, thick) in strokes(right) {
        let x = middle_x + reach(offset, thick, up, down, left).0;
        fill(Rectangle { x, y: middle_y + px(offset), width: cell.x + cell.width - x, height: px(thick) });
    }
    for &(offset, thick) in strokes(up) {
        let (_, end) = reach(offset, thick, left, right, down);
        fill(Rectangle { x: middle_x + px(offset), y: cell.y, width: px(thick), height: middle_y + end - cell.y });
    }
    for &(offset, thick) in strokes(down) {
        let y = middle_y + reach(offset, thick, left, right, up).0;
        fill(Rectangle { x: middle_x + px(offset), y, width: px(thick), height: cell.y + cell.height - y });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: Rectangle = Rectangle { x: 0.0, y: 0.0, width: 11.0, height: 21.0 };
    /// The middle stroke is the sixth column and the eleventh row.
    const MIDDLE: (f32, f32) = (5.5, 10.5);

    fn parts(character: char) -> Vec<Rectangle> {
        let mut parts = Vec::new();
        assert!(draw(character, CELL, 1.0, Color::WHITE, |part, _| parts.push(part)), "{character}");
        parts
    }

    /// Whether a point is drawn.
    fn at(character: char, x: f32, y: f32) -> bool {
        parts(character).iter().any(|part| part.contains(iced::Point::new(x, y)))
    }

    #[test]
    fn lines_reach_the_edges_they_name() {
        // Left, up, right, down.
        for (character, reaches) in [
            ('─', [true, false, true, false]),
            ('┌', [false, false, true, true]),
            ('┘', [true, true, false, false]),
            ('┼', [true, true, true, true]),
            ('╭', [false, false, true, true]),
            ('┠', [false, true, true, true]),
        ] {
            let (x, y) = MIDDLE;
            let edges = [at(character, 0.1, y), at(character, x, 0.1), at(character, 10.9, y), at(character, x, 20.9)];
            assert_eq!(edges, reaches, "{character}");
            assert!(at(character, x, y), "{character} has a middle");
        }
    }

    #[test]
    fn double_lines_stay_open_within() {
        let (x, y) = MIDDLE;
        for character in ['╔', '╬', '╠', '═', '║', '╟', '╢', '╧'] {
            assert!(!at(character, x, y), "{character}");
        }
        assert!(at('╫', x, y) && at('╪', x, y));
        // The outer corner is closed.
        assert!(at('╔', x - 1.0, y - 1.0));
        assert!(!at('╔', x - 1.0, 5.0));
    }

    /// A part of a pixel would show as a seam.
    #[test]
    fn everything_is_whole_pixels() {
        for (width, thin) in [(9.0, 1.0), (10.0, 1.0), (14.0, 2.0), (15.0, 2.0), (19.0, 3.0)] {
            let cell = Rectangle { x: 28.0, y: 66.0, width, height: 33.0 };
            for character in (0x2500..=0x28ff).chain([0xe0b0, 0xe0b2]).filter_map(char::from_u32).filter(|c| is_drawn(*c)) {
                draw(character, cell, thin, Color::WHITE, |part, _| {
                    let sides = [part.x, part.y, part.width, part.height];
                    assert!(sides.iter().all(|side| side.fract() == 0.0), "{character}: {part:?} in {cell:?}");
                    assert!(part.is_within(&cell), "{character}: {part:?} in {cell:?}");
                });
            }
        }
    }

    #[test]
    fn blocks() {
        assert_eq!(parts('█'), [CELL]);
        assert_eq!(parts('▄'), [Rectangle { y: 11.0, height: 10.0, ..CELL }]);
        assert_eq!(parts('▌'), [Rectangle { width: 6.0, ..CELL }]);
        assert_eq!(parts('▏')[0].width, 1.0);
        assert_eq!(parts('▛').len(), 3);
        assert!(!at('▛', 7.0, 15.0));
        assert!(at('▞', 7.0, 5.0) && at('▞', 2.0, 15.0) && !at('▞', 2.0, 5.0));
        assert_eq!(parts('⠿').len(), 6);
        assert!(!draw('a', CELL, 1.0, Color::WHITE, |_, _| {}));
    }
}
