//! Quitting apps, such as a browser.

use std::{sync::PoisonError, time::Duration};

use super::{Kennel, QuitError};
use crate::traits::Stop;

impl Kennel {
    /// How long an app gets to save its work and quit.
    pub const APP_PATIENCE: Duration = Duration::from_secs(5);

    /// Quit an app by the name that [`crate::Overview::groups`] gives it.
    ///
    /// Gently, only its topmost processes are asked, so that it can save its work and end its helpers
    /// itself. Nothing is ever forced then, and [`QuitError::StillOpen`] says that it did not quit.
    /// [`Stop::Now`] ends all its processes at once, and unsaved work is lost.
    ///
    /// What belongs to the desktop or to the system is no app, so it can't be quit.
    pub fn quit_app(&self, name: &str, how: Stop) -> Result<(), QuitError> {
        let saved = self.store().load()?;
        let (app, own_line) = {
            let mut eyes = self.eyes.lock().unwrap_or_else(PoisonError::into_inner);
            eyes.refresh(self.clock.now())?;
            let units = self.supervisor.units()?;
            (eyes.app(&saved, &units, name), self.own_line(eyes.probe.snapshot()))
        };
        let app = app.ok_or_else(|| QuitError::NotOpen(name.to_owned()))?;
        if app.all.iter().any(|process| own_line.contains(&process.pid)) {
            return Err(QuitError::RunsKennel(name.to_owned()));
        }
        match how {
            Stop::Now => Ok(self.terminator.terminate(&app.all, Duration::ZERO)?),
            Stop::Gently if self.terminator.ask(&app.tops, Self::APP_PATIENCE)? => Ok(()),
            Stop::Gently => Err(QuitError::StillOpen(name.to_owned())),
        }
    }
}
