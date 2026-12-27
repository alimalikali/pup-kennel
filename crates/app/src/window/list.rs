//! A list in the window that changes only where its content changed.

use std::rc::Rc;

use slint::{Model as _, ModelRc, VecModel};

/// The rows of one list. Rows are told apart by their key, so a row keeps its place in the window, its
/// focus and its hover while others come and go.
pub struct List<T: Clone + 'static> {
    model: Rc<VecModel<T>>,
}

impl<T: Clone + PartialEq + 'static> List<T> {
    pub fn new() -> Self {
        Self { model: Rc::new(VecModel::default()) }
    }

    /// What the window reads from.
    pub fn model(&self) -> ModelRc<T> {
        self.model.clone().into()
    }

    /// Show these rows.
    pub fn show<K: PartialEq>(&self, rows: Vec<T>, key: impl Fn(&T) -> K) {
        for change in changes(self.model.iter().collect(), rows, key) {
            match change {
                Change::Insert(index, row) => self.model.insert(index, row),
                Change::Set(index, row) => self.model.set_row_data(index, row),
                Change::Remove(index) => {
                    self.model.remove(index);
                }
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Change<T> {
    Insert(usize, T),
    Set(usize, T),
    Remove(usize),
}

/// The steps that turn `rows` into `wanted`. None when they are the same, so an idle window draws nothing.
fn changes<T: Clone + PartialEq, K: PartialEq>(
    mut rows: Vec<T>,
    wanted: Vec<T>,
    key: impl Fn(&T) -> K,
) -> Vec<Change<T>> {
    let mut changes = Vec::new();
    let count = wanted.len();
    for (index, row) in wanted.into_iter().enumerate() {
        match rows.iter().skip(index).position(|old| key(old) == key(&row)) {
            Some(gone) => {
                rows.drain(index..index + gone);
                changes.extend((0..gone).map(|_| Change::Remove(index)));
                if rows.get(index) != Some(&row) {
                    changes.push(Change::Set(index, row));
                }
            }
            None => {
                rows.insert(index, row.clone());
                changes.push(Change::Insert(index, row));
            }
        }
    }
    changes.extend((count..rows.len()).map(|_| Change::Remove(count)));
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    type Row = (&'static str, u32);

    const ROWS: [Row; 3] = [("a", 1), ("b", 2), ("c", 3)];

    fn to(wanted: &[Row]) -> Vec<Change<Row>> {
        changes(ROWS.to_vec(), wanted.to_vec(), |row| row.0)
    }

    #[test]
    fn ends_with_the_rows_it_was_given() {
        for wanted in [
            ROWS.to_vec(),
            vec![("b", 2)],
            vec![],
            vec![("x", 9), ("a", 1), ("b", 5), ("y", 7), ("c", 3), ("z", 8)],
            vec![("c", 3), ("b", 2), ("a", 1)],
            vec![("a", 1), ("a", 2)],
        ] {
            let list = List::new();
            list.show(ROWS.to_vec(), |row| row.0);
            list.show(wanted.clone(), |row| row.0);
            assert_eq!(list.model().iter().collect::<Vec<_>>(), wanted);
        }
    }

    #[test]
    fn touches_only_what_changed() {
        assert_eq!(to(&ROWS), []);
        assert_eq!(to(&[("a", 1), ("b", 7), ("c", 3)]), [Change::Set(1, ("b", 7))]);
        assert_eq!(to(&[("a", 1), ("c", 3)]), [Change::Remove(1)]);
        assert_eq!(to(&[("a", 1), ("n", 0), ("b", 2), ("c", 3)]), [Change::Insert(1, ("n", 0))]);
        assert_eq!(to(&[("a", 1)]), [Change::Remove(1), Change::Remove(1)]);
    }
}
