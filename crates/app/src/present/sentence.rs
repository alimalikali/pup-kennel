//! Sentences that may begin with somebody else's words.

use kennel_core::words::one_line;

/// Tells the screen to begin at the left. Nobody sees it.
const FROM_THE_LEFT: char = '\u{200e}';

/// A sentence in one line.
///
/// The first letter decides on which side the whole line begins. So a project with a name in Urdu would
/// turn the sentence around that begins with it.
pub fn sentence(text: &str) -> String {
    let line = one_line(text);
    if line.chars().find(|letter| letter.is_alphabetic()).is_some_and(is_from_the_right) {
        format!("{FROM_THE_LEFT}{line}")
    } else {
        line
    }
}

/// Whether a letter belongs to a script like Arabic or Hebrew.
fn is_from_the_right(letter: char) -> bool {
    matches!(
        letter,
        '\u{590}'..='\u{8ff}'
            | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefe}'
            | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begins_at_the_left_also_with_a_name_in_urdu() {
        assert_eq!(sentence("\"میرا منصوبہ\"\n is off"), "\u{200e}\"میرا منصوبہ\" is off");
        assert_eq!(sentence("3 کام"), "\u{200e}3 کام");
        for text in ["Ledgerly is off", "Stop میرا منصوبہ", "", "3000"] {
            assert_eq!(sentence(text), text);
        }
    }
}
