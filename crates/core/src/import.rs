//! Names saved by pup-portman.

use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{Port, words};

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
pub fn portman_names(candidates: &[impl AsRef<Path>]) -> Result<Option<BTreeMap<Port, String>>, ImportError> {
    for path in candidates.iter().map(AsRef::as_ref) {
        match fs::read(path) {
            Ok(bytes) => {
                return names(&bytes).map(Some).ok_or_else(|| ImportError::NotPortman(path.to_owned()));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(source) => return Err(ImportError::File { path: path.to_owned(), source }),
        }
    }
    Ok(None)
}

/// `None` when this is no list at all.
fn names(bytes: &[u8]) -> Option<BTreeMap<Port, String>> {
    let Ok(Value::Array(entries)) = serde_json::from_slice(bytes) else { return None };
    let mut names = BTreeMap::new();
    for (port, name, saved_at) in entries.iter().filter_map(usable) {
        // The times are written so that later ones also come later in the alphabet.
        let newest = names.entry(port).or_insert((saved_at, String::new()));
        if saved_at >= newest.0 {
            *newest = (saved_at, name);
        }
    }
    Some(names.into_iter().map(|(port, (_, name))| (port, name)).collect())
}

fn usable(entry: &Value) -> Option<(Port, String, &str)> {
    let port = u16::try_from(entry.get("port")?.as_u64()?).ok()?;
    let name = words::one_line(entry.get("name")?.as_str()?);
    let saved_at = entry.get("savedAt").and_then(Value::as_str).unwrap_or_default();
    (!name.is_empty()).then_some((port.try_into().ok()?, name, saved_at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::port;

    /// What Kennel reads from a file with this text.
    fn read(text: &str) -> Result<Option<BTreeMap<Port, String>>, ImportError> {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("projects.json");
        fs::write(&file, text).unwrap();
        portman_names(&[folder.path().join("missing.json"), file])
    }

    fn names(list: &[(u16, &str)]) -> BTreeMap<Port, String> {
        list.iter().map(|(number, name)| (port(*number), (*name).to_owned())).collect()
    }

    #[test]
    fn reads_what_portman_saved() {
        let text = r#"[
            {"port": 5432, "name": "database", "savedAt": "2026-11-02T10:00:00.000Z"},
            {"port": 3000, "name": "web", "savedAt": "2026-11-01T10:00:00.000Z", "command": "x"}
        ]"#;
        assert_eq!(read(text).unwrap(), Some(names(&[(3000, "web"), (5432, "database")])));
        assert_eq!(read("[]").unwrap(), Some(names(&[])));
    }

    #[test]
    fn the_name_saved_last_wins() {
        let text = r#"[
            {"port": 3000, "name": "undated"},
            {"port": 3000, "name": "new", "savedAt": "2026-11-02T10:00:00.000Z"},
            {"port": 3000, "name": "old", "savedAt": "2026-11-01T10:00:00.000Z"},
            {"port": 80, "name": "first"},
            {"port": 80, "name": "second"}
        ]"#;
        assert_eq!(read(text).unwrap(), Some(names(&[(80, "second"), (3000, "new")])));
    }

    #[test]
    fn entries_without_a_port_or_a_name_are_skipped() {
        let text = r#"[
            null, 5, "x", [], {},
            {"port": 0, "name": "a"}, {"port": 65536, "name": "a"}, {"port": -1, "name": "a"},
            {"port": "80", "name": "a"}, {"port": 80.5, "name": "a"}, {"port": 80}, {"name": "a"},
            {"port": 80, "name": " \n"}, {"port": 80, "name": 5},
            {"port": 81, "name": "we\u001b[31mb\n", "savedAt": 7}
        ]"#;
        assert_eq!(read(text).unwrap(), Some(names(&[(81, "we [31mb")])));
    }

    #[test]
    fn the_first_file_that_exists_counts() {
        let folder = tempfile::tempdir().unwrap();
        let [new, old] = ["new.json", "old.json"].map(|name| folder.path().join(name));
        assert_eq!(portman_names(&[&new, &old]).unwrap(), None);
        fs::write(&old, r#"[{"port": 1, "name": "old"}]"#).unwrap();
        assert_eq!(portman_names(&[&new, &old]).unwrap(), Some(names(&[(1, "old")])));
        fs::write(&new, r#"[{"port": 1, "name": "new"}]"#).unwrap();
        assert_eq!(portman_names(&[&new, &old]).unwrap(), Some(names(&[(1, "new")])));
    }

    #[test]
    fn other_files_are_refused() {
        for text in ["", "{}", "null", "[{\"port\": 3000", "port,name\n3000,web"] {
            let result = read(text);
            assert!(matches!(result, Err(ImportError::NotPortman(_))), "{text:?}: {result:?}");
        }
        let folder = tempfile::tempdir().unwrap();
        let result = portman_names(&[folder.path()]);
        assert!(matches!(result, Err(ImportError::File { .. })), "{result:?}");
    }
}
