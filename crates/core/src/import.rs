//! Names saved by pup-portman.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::Port;

/// The file is there but can't be read.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// Reading failed.
    #[error("Could not read {}: {source}", path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// The reason.
        #[source]
        source: std::io::Error,
    },
    /// It is not a list of saved ports.
    #[error("{} is not a pup-portman file", .0.display())]
    NotPortman(PathBuf),
}

/// Read the first of these files that exists. `None` when there is none.
///
/// pup-portman writes a JSON list of `{"port": 3000, "name": "web", "savedAt": "…"}`. It skips entries
/// it can't use, and so does this. When two names have the same port, the one saved last wins.
pub fn portman_names(
    _candidates: &[impl AsRef<Path>],
) -> Result<Option<BTreeMap<Port, String>>, ImportError> {
    todo!("import")
}
