//! Columns that line up, also with Urdu, Chinese and emoji, and that fit the terminal.

use std::borrow::Cow;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::page::{Page, Tone};

/// Columns between two cells.
const GAP: usize = 2;
/// A cell is never cut shorter than this.
const SHORTEST: usize = 8;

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
            shrink(&mut widths, width.saturating_sub(self.indent));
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

/// Make the widest columns narrower until the row fits.
fn shrink(widths: &mut [usize], room: usize) {
    let gaps = GAP * widths.iter().filter(|width| **width > 0).count().saturating_sub(1);
    let mut excess = (widths.iter().sum::<usize>() + gaps).saturating_sub(room);
    while excess > 0 {
        let Some(widest) = widths.iter_mut().max().filter(|width| **width > SHORTEST) else { return };
        *widest -= 1;
        excess -= 1;
    }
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
