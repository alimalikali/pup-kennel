//! Columns that line up, also with Urdu, Chinese and emoji, and that fit the terminal.

use std::borrow::Cow;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::page::{Page, Tone};

/// Columns between two cells.
const GAP: usize = 2;
/// Only longer texts are cut, and not below this. So no port and no size is ever cut: half a number is
/// another number.
const SHORTEST: usize = 16;

/// One piece of text in a table.
#[derive(Clone, Debug, Default)]
pub struct Cell {
    text: String,
    tone: Tone,
    is_number: bool,
}

/// Text that starts at the left of its column.
pub fn text(text: impl Into<String>, tone: Tone) -> Cell {
    Cell { text: text.into(), tone, is_number: false }
}

/// A number, which ends at the right of its column.
pub fn number(text: impl Into<String>, tone: Tone) -> Cell {
    Cell { text: text.into(), tone, is_number: true }
}

/// Rows with the same number of cells.
#[derive(Debug, Default)]
pub struct Table {
    rows: Vec<Vec<Cell>>,
    /// Empty columns on the left.
    indent: usize,
}

impl Table {
    pub fn indented(indent: usize) -> Self {
        Self { rows: Vec::new(), indent }
    }

    pub fn row(&mut self, cells: impl IntoIterator<Item = Cell>) {
        self.rows.push(cells.into_iter().collect());
    }

    /// Add the rows to the page. A column without any text takes no room.
    pub fn write(&self, page: &mut Page) {
        let columns = self.rows.iter().map(Vec::len).max().unwrap_or_default();
        let widest = |column| self.rows.iter().filter_map(|row| row.get(column)).map(Cell::width).max();
        let mut widths: Vec<usize> = (0..columns).map(|column| widest(column).unwrap_or_default()).collect();
        if let Some(width) = page.look.width {
            widths = fit(&widths, width.saturating_sub(self.indent));
        }
        for row in &self.rows {
            // Spaces wait until something follows, so no line ends with one.
            let mut spaces = self.indent;
            for (cell, &width) in row.iter().zip(&widths).filter(|(_, width)| **width > 0) {
                let shown = cut(&cell.text, width);
                let left = width - shown.width().min(width);
                spaces += if cell.is_number { left } else { 0 };
                if !shown.is_empty() {
                    page.add(&" ".repeat(spaces), Tone::Plain);
                    page.add(&shown, cell.tone);
                    spaces = 0;
                }
                spaces += GAP + if cell.is_number { 0 } else { left };
            }
            page.line("");
        }
    }
}

impl Cell {
    fn width(&self) -> usize {
        self.text.width()
    }
}

/// Make the widest columns narrower until the row fits. When that is not enough, leave out the last column.
fn fit(widths: &[usize], room: usize) -> Vec<usize> {
    let [others @ .., last] = widths else { return Vec::new() };
    if others.is_empty() {
        return vec![room.min(*last)];
    }
    let gaps = GAP * widths.iter().filter(|width| **width > 0).count().saturating_sub(1);
    let excess = (widths.iter().sum::<usize>() + gaps).saturating_sub(room);
    let mut fitting = widths.to_vec();
    for _ in 0..excess {
        match fitting.iter_mut().max().filter(|width| **width > SHORTEST) {
            Some(widest) => *widest -= 1,
            None => return fit(others, room),
        }
    }
    fitting
}

/// The beginning of a text that is too long, with an ellipsis.
pub fn cut(text: &str, width: usize) -> Cow<'_, str> {
    if text.width() <= width {
        return Cow::Borrowed(text);
    }
    let mut left = width.saturating_sub(1);
    let fits = |character: &char| {
        let width = character.width().unwrap_or_default();
        let fits = width <= left;
        left = left.saturating_sub(width);
        fits
    };
    let beginning: String = text.chars().take_while(fits).collect();
    Cow::Owned(format!("{}…", beginning.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::page::Look;

    fn written(rows: &[[&str; 3]], width: Option<usize>) -> Vec<String> {
        let mut table = Table::default();
        for [name, size, detail] in rows {
            table.row([text(*name, Tone::Plain), number(*size, Tone::Plain), text(*detail, Tone::Plain)]);
        }
        let mut page = Page::new(Look { colours: false, width });
        table.write(&mut page);
        page.text().lines().map(ToOwned::to_owned).collect()
    }

    /// Where a text begins, in columns that the eye sees.
    fn column_of(line: &str, part: &str) -> usize {
        line[..line.find(part).unwrap()].width()
    }

    #[test]
    fn columns_line_up_for_every_script() {
        let rows =
            [["web", "1", "a"], ["کام کی ایپ", "20", "b"], ["日本語", "300", "c"], ["🚀 app", "4", "d"]];
        let lines = written(&rows, None);
        let columns: Vec<usize> =
            lines.iter().zip(rows).map(|(line, [_, _, detail])| column_of(line, detail)).collect();
        assert_eq!(columns, [columns[0]; 4], "{lines:#?}");
    }

    #[test]
    fn long_text_is_cut_to_the_width_of_the_terminal() {
        let long = "日本語のとても長い名前のプロジェクト";
        for width in 4..90 {
            for line in written(
                &[[long, "12", "npm run dev -- --host 0.0.0.0 --port 3000"], ["a", "1", "b"]],
                Some(width),
            ) {
                assert!(line.width() <= width, "{width}: {line}");
            }
        }
        assert!(written(&[[long, "12", "b"]], None)[0].contains(long));
    }

    #[test]
    fn empty_columns_take_no_room_and_no_line_ends_with_spaces() {
        assert_eq!(written(&[["a", "", "b"], ["ab", "", ""]], None), ["a   b", "ab"]);
        assert_eq!(written(&[], Some(80)), [""; 0]);
    }

    #[test]
    fn shows_where_a_text_was_cut() {
        assert_eq!(cut("npm run dev", 11), "npm run dev");
        assert_eq!(cut("npm run dev", 9), "npm run…");
        assert_eq!(cut("日本語", 4), "日…");
        assert_eq!(cut("abc", 0), "…");
    }
}
