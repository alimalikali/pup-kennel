use super::*;
use crate::{Stray, engine::Monitor};

impl Laptop {
    fn monitor(&self, projects: &[Project]) -> Monitor {
        Monitor::new(
            Box::new(self.linux.probe()),
            Arc::new(self.linux.clone()),
            self.save(projects),
            UID,
            self.home.path().to_owned(),
        )
        .with_clock(self.clock.clone())
    }

    /// The only dev server outside Kennel, as the window sees it.
    pub fn stray(&self) -> Stray {
        self.monitor(&[]).look().unwrap().strays.remove(0)
    }
}
