//! Shows a message on the desktop, for when nobody looks at the window.

use std::{collections::HashMap, time::Duration};

use zbus::{Variant, block_on, connection::Builder};

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const PATIENCE: Duration = Duration::from_secs(5);

/// Show a message. `is_urgent` keeps it on the screen until somebody closes it.
pub fn show(title: &str, text: &str, is_urgent: bool) -> Result<(), zbus::Error> {
    block_on(async {
        let bus = Builder::session().method_timeout(PATIENCE).build().await?;
        let urgency: u8 = if is_urgent { 2 } else { 1 };
        let hints = HashMap::from([
            ("urgency", Variant::from(urgency)),
            ("desktop-entry", Variant::from("pup-kennel")),
        ]);
        let actions: [&str; 0] = [];
        // No message is replaced, and the desktop decides how long it stays.
        let message = ("Pup Kennel", 0_u32, "pup-kennel", title, text, &actions[..], hints, -1_i32);
        bus.call_method(Some(NOTIFICATIONS), PATH, Some(NOTIFICATIONS), "Notify", &message).await?;
        Ok(())
    })
}
