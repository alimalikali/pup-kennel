//! What the worker asks the desktop for.

use std::path::{Path, PathBuf};

use kennel_core::{
    Port,
    autostart::{Autostart, AutostartError, StartupProgram},
};

use crate::shell::{
    folder_picker::{self, NoDialog},
    launch::{self, LaunchError},
    notify,
};

/// The desktop. Tests bring their own, so that nothing opens on the screen of whoever runs them.
pub trait Desktop: Send + Sync {
    fn pick_folder(&self, window: &str) -> Result<Option<PathBuf>, NoDialog>;
    fn open_page(&self, port: Port) -> Result<(), LaunchError>;
    fn open_folder(&self, path: &Path) -> Result<(), LaunchError>;
    fn open_file(&self, path: &Path) -> Result<(), LaunchError>;
    /// The programs that start at login.
    fn startup(&self) -> Vec<StartupProgram>;
    fn switch_startup(&self, id: &str, is_on: bool) -> Result<(), AutostartError>;
    /// Show a message, also when the window is closed. Returns at once.
    fn warn(&self, text: &str, is_urgent: bool);
}

pub struct RealDesktop(pub Autostart);

impl Desktop for RealDesktop {
    fn pick_folder(&self, window: &str) -> Result<Option<PathBuf>, NoDialog> {
        folder_picker::pick(window)
    }

    fn open_page(&self, port: Port) -> Result<(), LaunchError> {
        launch::open_page(port)
    }

    fn open_folder(&self, path: &Path) -> Result<(), LaunchError> {
        launch::open_folder(path)
    }

    fn open_file(&self, path: &Path) -> Result<(), LaunchError> {
        launch::open_file(path)
    }

    fn startup(&self) -> Vec<StartupProgram> {
        self.0.programs()
    }

    fn switch_startup(&self, id: &str, is_on: bool) -> Result<(), AutostartError> {
        self.0.switch(id, is_on)
    }

    fn warn(&self, text: &str, is_urgent: bool) {
        let text = text.to_owned();
        // A desktop without messages is no reason to trouble anybody, and the window says the same.
        let show = move || drop(notify::show("Your laptop needs a look", &text, is_urgent));
        let _ = std::thread::Builder::new().name("message".into()).spawn(show);
    }
}
