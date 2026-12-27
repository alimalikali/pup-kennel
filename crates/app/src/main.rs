//! The Pup Kennel window.

#![allow(dead_code)] // Only while the parts are put together.

mod messages;
mod present;
mod window;

#[allow(clippy::all, clippy::pedantic, missing_docs)]
mod ui {
    slint::include_modules!();
}

use slint::ComponentHandle as _;

fn main() -> Result<(), slint::PlatformError> {
    let app = ui::AppWindow::new()?;
    app.run()
}
