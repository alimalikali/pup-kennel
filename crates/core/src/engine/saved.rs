use crate::store::{Fingerprint, ProjectStore, Saved, StoreError};

/// The saved projects, read again only when their file changed.
pub struct SavedProjects {
    store: ProjectStore,
    seen: Option<Fingerprint>,
    last: Saved,
}

impl SavedProjects {
    pub fn new(store: ProjectStore) -> Self {
        Self { store, seen: None, last: Saved::default() }
    }

    /// Look whether the file changed. When it can't be read, [`Self::last`] stays as it was.
    pub fn refresh(&mut self) -> Result<(), StoreError> {
        match self.store.load_if_changed(&mut self.seen) {
            Ok(Some(saved)) => self.last = saved,
            Ok(None) => {}
            Err(error) => {
                // Read it again next time, so that a mistake is told for as long as it is there.
                self.seen = None;
                return Err(error);
            }
        }
        Ok(())
    }

    /// What the file said when it could be read last.
    pub fn last(&self) -> &Saved {
        &self.last
    }
}
