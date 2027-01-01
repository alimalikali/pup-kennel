//! What Kennel does: look at the laptop ([`Monitor`]), act on it ([`Kennel`]) and look after sleeping
//! projects ([`Watcher`]).

mod eyes;
mod folders;
mod idle;
mod kennel;
mod monitor;
mod processor;
mod saved;
mod steady;
mod watcher;

#[cfg(test)]
mod tests;

pub use kennel::{
    CloseError, Closed, FindError, Kennel, QuitError, Ready, RemoveError, StartError, StartOptions, StopError,
};
pub use monitor::{LookError, Monitor};
pub use watcher::{WatchError, Watcher, WatcherTiming};
