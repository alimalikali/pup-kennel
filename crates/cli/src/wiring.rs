//! Puts the parts together.

use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    sync::Arc,
};

use kennel_core::{
    engine::{Kennel, Monitor},
    paths::Paths,
    store::ProjectStore,
    traits::{Supervisor, SystemClock},
};
use kennel_probe::{KernelProbe, current_uid};
use kennel_runner::{PidfdTerminator, SystemdSupervisor};

use crate::exit::Failure;

/// What the commands work with. Every part is made only when a command needs it.
pub struct Parts {
    /// This program.
    pub program: PathBuf,
    pub paths: Paths,
    pub store: ProjectStore,
    pub supervisor: Arc<dyn Supervisor>,
}

impl Parts {
    /// systemd starts `program`, too, to look after sleeping projects.
    pub fn new(program: PathBuf) -> Result<Self, Failure> {
        let paths = Paths::from_env()?;
        let supervisor = Arc::new(SystemdSupervisor::new(&paths, program.clone()));
        Ok(Self { program, store: ProjectStore::new(&paths.store), supervisor, paths })
    }

    pub fn kennel(&self) -> Result<Kennel, Failure> {
        Ok(Kennel::new(
            self.store.clone(),
            Arc::clone(&self.supervisor),
            Arc::new(PidfdTerminator),
            Box::new(KernelProbe::new()?),
            Box::new(SystemClock::default()),
            current_uid(),
            self.home(),
        ))
    }

    pub fn monitor(&self) -> Result<Monitor, Failure> {
        let probe = Box::new(KernelProbe::new()?);
        Ok(Monitor::new(probe, Arc::clone(&self.supervisor), self.store.clone(), current_uid(), self.home()))
    }

    /// The home folder as the kernel names it, without links, because it is compared with the folders
    /// that programs run in.
    fn home(&self) -> PathBuf {
        self.paths.home.canonicalize().unwrap_or_else(|_| self.paths.home.clone())
    }
}

/// Linux adds a mark to the path of a running program when its file was replaced. The new one is there.
pub fn without_mark(program: PathBuf) -> PathBuf {
    match program.as_os_str().as_bytes().strip_suffix(b" (deleted)") {
        Some(path) => OsString::from_vec(path.to_owned()).into(),
        None => program,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_new_program_after_an_update() {
        for path in ["/usr/bin/kennel (deleted)", "/usr/bin/kennel"] {
            assert_eq!(without_mark(path.into()), PathBuf::from("/usr/bin/kennel"));
        }
    }
}
