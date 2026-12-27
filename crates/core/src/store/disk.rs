//! Locking and replacing the file.

use std::{
    fs::{self, DirBuilder, File, OpenOptions, TryLockError},
    io::{self, ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use super::StoreError;

/// Most links in a row that Linux itself follows.
const MOST_LINKS: usize = 40;

/// Wait for the lock of this file. It is free again when the answer is dropped, or when Kennel ends.
///
/// The lock is a file of its own, because the file itself is replaced at every change.
pub(super) fn lock(file: &Path, wait: Duration) -> Result<File, StoreError> {
    let path = beside(file, ".lock");
    let failed = |source| StoreError::File { path: path.clone(), source };
    if let Some(folder) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(folder).map_err(failed)?;
    }
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)
        .map_err(failed)?;
    let end = Instant::now() + wait;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) if Instant::now() < end => thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::WouldBlock) => return Err(StoreError::Busy),
            Err(TryLockError::Error(source)) => return Err(failed(source)),
        }
    }
}

/// Replace the file in one step, so that nobody ever sees half of it.
pub(super) fn replace(file: &Path, text: &str) -> Result<(), StoreError> {
    let file = behind_links(file);
    let fresh = beside(&file, ".new");
    write_new(&fresh, text).and_then(|()| fs::rename(&fresh, &file)).map_err(|source| {
        // The disk may be full, so the unfinished file must not stay. The saved one is untouched.
        let _ = fs::remove_file(&fresh);
        StoreError::File { path: file, source }
    })
}

fn write_new(path: &Path, text: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// The file that links lead to. People keep their settings in one folder and link to them, and
/// replacing the link would cut that connection.
fn behind_links(file: &Path) -> PathBuf {
    let mut file = file.to_owned();
    for _ in 0..MOST_LINKS {
        let Ok(target) = fs::read_link(&file) else { break };
        file = file.parent().map_or_else(|| target.clone(), |folder| folder.join(&target));
    }
    file
}

fn beside(file: &Path, ending: &str) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(ending);
    path.into()
}
