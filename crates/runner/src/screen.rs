//! Turns raw output into the text a terminal would show.

use std::str::Chars;

/// The widest column a cursor can be sent to. No terminal is wider, and a wrong number must not make
/// the line fill the memory.
const LAST_COLUMN: usize = 1000;

/// The text of one line, without colours and other control codes.
///
/// Progress bars draw over themselves with a carriage return, so only the last drawing is left.
pub fn shown(line: &str) -> String {
    if !line.contains(char::is_control) {
        return line.trim_end_matches(' ').to_owned();
    }
    let mut cells: Vec<char> = Vec::with_capacity(line.len());
    let mut column = 0_usize;
    let mut rest = line.chars();
    while let Some(character) = rest.next() {
        match character {
            '\r' => column = 0,
            '\x08' => column = column.saturating_sub(1),
            '\t' => column = (column / 8 + 1) * 8,
            '\x1b' => escape(&mut rest, &mut cells, &mut column),
            _ if character.is_control() => {}
            _ => {
                match cells.get_mut(column) {
                    Some(cell) => *cell = character,
                    None => {
                        cells.resize(column, ' ');
                        cells.push(character);
                    }
                }
                column += 1;
            }
        }
    }
    cells.into_iter().collect::<String>().trim_end_matches(' ').to_owned()
}

/// Skip the sequence that starts here, and do what it says when it moves or erases in the line.
fn escape(rest: &mut Chars<'_>, cells: &mut Vec<char>, column: &mut usize) {
    match rest.next() {
        Some('[') => {
            let mut number = String::new();
            // The first character from @ to ~ ends the sequence and says what to do.
            let action = rest.find(|character| {
                let ends = matches!(character, '@'..='~');
                if !ends {
                    number.push(*character);
                }
                ends
            });
            match (action, number.as_str()) {
                (Some('K'), "" | "0") => cells.truncate(*column),
                (Some('K'), "2") => cells.clear(),
                (Some('G'), number) => {
                    *column = number.parse().unwrap_or(1_usize).clamp(1, LAST_COLUMN) - 1;
                }
                _ => {}
            }
        }
        // A title or a link, which ends with a bell or with an escape and a backslash.
        Some(']' | 'P' | 'X' | '^' | '_') => {
            while let Some(character) = rest.next() {
                if character == '\x07' {
                    break;
                }
                if character == '\x1b' {
                    rest.next();
                    break;
                }
            }
        }
        // A character set and the like: some characters from space to slash, and then one more.
        Some(' '..='/') => {
            rest.find(|c| !matches!(c, ' '..='/'));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn shows_what_a_terminal_shows() {
        for (raw, text) in [
            ("ready in 300 ms", "ready in 300 ms"),
            ("windows line\r", "windows line"),
            (
                "\x1b[32m  ➜\x1b[39m  Local:   \x1b[36mhttp://localhost:5173/\x1b[39m",
                "  ➜  Local:   http://localhost:5173/",
            ),
            // Drawn over, with and without erasing first.
            ("10%\r50%\r100%", "100%"),
            ("downloading\rdone", "doneloading"),
            ("downloading\r\x1b[Kdone", "done"),
            ("downloading\x1b[2K\rdone", "done"),
            ("downloading\r           \r", ""),
            ("abc\x08\x08X", "aXc"),
            ("10%\x1b[2K\x1b[1G100%", "100%"),
            ("a\x1b[6Gb", "a    b"),
            // A window title and a link, ended in both allowed ways.
            ("\x1b]0;title\x07text", "text"),
            ("\x1b]8;;http://a.b/\x1b\\link\x1b]8;;\x1b\\", "link"),
            // Other sequences: character set, cursor, and one that the end of the line cut off.
            ("\x1b(Bplain\x1b7", "plain"),
            ("cut off\x1b[3", "cut off"),
            ("cut off\x1b", "cut off"),
            ("a\tb", "a       b"),
            ("bell\x07 null\0 c1\u{9b}", "bell null c1"),
            ("سلام \x1b[1m你好\x1b[0m", "سلام 你好"),
            ("", ""),
        ] {
            assert_eq!(shown(raw), text, "{raw:?}");
        }
    }
    #[test]
    fn a_wrong_column_does_not_fill_the_memory() {
        assert_eq!(shown("a\x1b[99999999999Gc").len(), 1000);
    }
}
