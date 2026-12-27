//! What the worker asks the desktop for.

use std::path::{Path, PathBuf};

use kennel_core::Port;

use crate::shell::{
    folder_picker::{self, NoDialog},
    launch::{self, LaunchError},
};

/// The desktop. Tests bring their own, so that nothing opens on the screen of whoever runs them.
pub trait Desktop: Send + Sync {
    fn pick_folder(&self, window: &str) -> Result<Option<PathBuf>, NoDialog>;
    fn open_page(&self, port: Port) -> Result<(), LaunchError>;
    fn open_folder(&self, path: &Path) -> Result<(), LaunchError>;
    fn open_file(&self, path: &Path) -> Result<(), LaunchError>;
}

pub struct RealDesktop;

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
}
