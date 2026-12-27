//! Lines that a project printed.

/// Letters of a line that are kept. The widest window shows fewer.
const LONGEST: usize = 400;
/// How far a tab goes.
const TAB: usize = 4;

/// The last lines as one text, at most `count` of them. Empty lines at the end say nothing.
///
/// Names lose their extra spaces, but these lines keep them, because the way they are set in helps to
/// read them. Marks that can't be seen or that turn the reading direction around are left out.
pub fn last_lines(lines: &[String], count: usize) -> String {
    let end = lines.iter().rposition(|line| !line.trim().is_empty()).map_or(0, |last| last + 1);
    let shown = lines.iter().take(end).skip(end.saturating_sub(count));
    shown.map(|line| clean(line)).collect::<Vec<_>>().join("\n")
}

fn clean(line: &str) -> String {
    let mut clean = String::with_capacity(line.len().min(LONGEST));
    let mut length = 0;
    for letter in line.trim_end().chars() {
        if length >= LONGEST {
            clean.push('…');
            break;
        }
        match letter {
            '\t' => {
                let spaces = TAB - length % TAB;
                clean.extend(std::iter::repeat_n(' ', spaces));
                length += spaces;
            }
            _ if is_hidden(letter) => {}
            _ => {
                clean.push(letter);
                length += 1;
            }
        }
    }
    clean
}

fn is_hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(letter, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn last(count: usize, lines: &[&str]) -> String {
        last_lines(&lines.iter().map(|line| (*line).to_owned()).collect::<Vec<_>>(), count)
    }

    #[test]
    fn shows_the_last_lines_and_their_indentation() {
        assert_eq!(
            last(2, &["one", "Error: x", "    at main  (a.js)", "", " "]),
            "Error: x\n    at main  (a.js)"
        );
        assert_eq!(last(6, &["one"]), "one");
        assert_eq!(last(6, &["", ""]), "");
        assert_eq!(last(6, &["one", "", "two"]), "one\n\ntwo");
    }

    #[test]
    fn leaves_out_what_could_fake_or_hide_something() {
        assert_eq!(last(1, &["a\u{202e}b\u{1b}[31mc\u{7}\u{feff}"]), "ab[31mc");
        assert_eq!(last(1, &["a\tb\t\tc"]), "a   b       c");
    }

    #[test]
    fn cuts_endless_lines() {
        let line = last(1, &["ü".repeat(10_000).as_str()]);
        assert_eq!(line.chars().count(), LONGEST + 1);
        assert!(line.ends_with('…'));
    }
}
