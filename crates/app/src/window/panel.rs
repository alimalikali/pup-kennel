//! The icon in the desktop's panel, which keeps the app at hand while its window is closed.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use slint::PlatformError;
use zbus::{OwnedVariant, connection::Builder};

use super::{desktop, screen::Screen};
use crate::ui::PanelIcon;

/// Knows whether the desktop has a place for such icons.
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

/// A desktop that is there answers much faster.
const PATIENCE: Duration = Duration::from_secs(2);

/// The icon, while it is wanted and the desktop has a place for it.
#[derive(Default)]
pub struct Panel {
    is_wanted: Cell<bool>,
    icon: RefCell<Option<PanelIcon>>,
}

impl Panel {
    /// Have the icon or not. Says whether it should be hung up now.
    pub fn want(&self, is_wanted: bool) -> bool {
        let was_wanted = self.is_wanted.replace(is_wanted);
        if !is_wanted {
            self.icon.replace(None);
        }
        is_wanted && !was_wanted
    }

    /// Hang up the icon if it is wanted and not there yet. Says whether the desktop has a place for it.
    pub async fn hang_up(&self, screen: &Rc<Screen>) -> bool {
        // An icon that finds no place stays invisible for good, so it is made only when there is one.
        if !has_place().await {
            return false;
        }
        if self.is_wanted.get() && self.icon.borrow().is_none() {
            match make(screen) {
                Ok(icon) => drop(self.icon.replace(Some(icon))),
                Err(error) => {
                    eprintln!("No icon in the panel: {error}");
                    return false;
                }
            }
        }
        true
    }
}

fn make(screen: &Rc<Screen>) -> Result<PanelIcon, PlatformError> {
    let icon = PanelIcon::new()?;
    let screen = Rc::downgrade(screen);
    icon.on_open(move || {
        if let Some(screen) = screen.upgrade() {
            screen.come_forward();
        }
    });
    icon.on_quit(desktop::quit);
    icon.show()?;
    Ok(icon)
}

/// Whether the desktop shows such icons. GNOME does it only with an extension.
async fn has_place() -> bool {
    let ask = async {
        let bus = Builder::session().method_timeout(PATIENCE).build().await?;
        let question = (WATCHER, "IsStatusNotifierHostRegistered");
        let properties = Some("org.freedesktop.DBus.Properties");
        let answer = bus.call_method(Some(WATCHER), WATCHER_PATH, properties, "Get", &question).await?;
        answer.body().deserialize::<OwnedVariant>()
    };
    ask.await.is_ok_and(|answer| bool::try_from(answer).unwrap_or(false))
}
