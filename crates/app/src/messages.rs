//! What the window asks for, and what it hears back.
//!
//! The window never waits: it sends a [`Request`] to the worker and draws whatever
//! [`Event`]s come back.

use std::path::PathBuf;

use kennel_core::{
    Draft, Overview, Port, ProcessKey, ProjectId, autostart::StartupProgram, detect::Suggestion,
    store::Settings, traits::Stop,
};

/// Something the window asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Look at the laptop this often from now on.
    Pace(Pace),
    /// Do something that takes a moment. Answered by [`Event::Began`] and [`Event::Ended`].
    Do(Task),
    /// Look into a folder that somebody wants to add. Answered by [`Event::Suggested`].
    Suggest(PathBuf),
    /// Open the desktop's folder dialog in front of the window with this name. Answered by
    /// [`Event::Picked`].
    PickFolder(String),
    /// Follow this project's output from now on, or stop following. Answered by [`Event::Log`] now and
    /// whenever there are new lines.
    FollowLog(Option<ProjectId>),
    /// Look up which programs start at login. Answered by [`Event::Startup`].
    ListStartup,
    /// Change the settings.
    SetSettings(Settings),
    /// Open the project's page in the browser. A sleeping project wakes by itself on the visit.
    OpenPage(Port),
    /// Open a folder in the file manager.
    OpenFolder(PathBuf),
    /// Open the file with everything a project printed, in the program that shows text files.
    OpenLog(ProjectId),
}

/// How often the worker looks at the laptop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Every second, while somebody looks at the window.
    Watching,
    /// Every three seconds, while the window is open behind others.
    Background,
    /// Not at all, while the window is minimised or closed to the panel.
    Paused,
}

/// Something that takes a moment.
#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    /// Start a project. With `take_port`, stop whoever holds its port first.
    Start {
        /// The project.
        id: ProjectId,
        /// The person agreed to stop the program on its port.
        take_port: bool,
    },
    /// Stop a project.
    Stop {
        /// The project.
        id: ProjectId,
        /// Gently, or at once.
        how: Stop,
    },
    /// Stop a project and start it again.
    Restart(ProjectId),
    /// Put a project to sleep.
    Sleep(ProjectId),
    /// Wake a project.
    Wake(ProjectId),
    /// Close a port.
    ClosePort {
        /// The port.
        port: Port,
        /// The person agreed to stop a program that is not a dev server.
        sure: bool,
    },
    /// Stop dev servers that run outside Kennel, by the key of each.
    StopStrays(Vec<ProcessKey>),
    /// Quit an app.
    QuitApp {
        /// Its name, as the overview lists it.
        name: String,
        /// Ask it, or end it at once.
        how: Stop,
    },
    /// Let a program start at login, or not.
    SwitchStartup {
        /// The name of its file.
        id: String,
        /// Whether it starts from now on.
        is_on: bool,
    },
    /// Save a new project.
    Add(Draft),
    /// Change a saved project.
    Update(ProjectId, Draft),
    /// Remove a saved project.
    Remove(ProjectId),
}

impl Task {
    /// The saved project that the task names.
    pub fn project(&self) -> Option<&ProjectId> {
        match self {
            Self::Start { id, .. }
            | Self::Stop { id, .. }
            | Self::Restart(id)
            | Self::Sleep(id)
            | Self::Wake(id)
            | Self::Update(id, _)
            | Self::Remove(id) => Some(id),
            Self::ClosePort { .. }
            | Self::StopStrays(_)
            | Self::QuitApp { .. }
            | Self::SwitchStartup { .. }
            | Self::Add(_) => None,
        }
    }
}

/// Something the window hears.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A new picture of the laptop.
    Looked(Box<Overview>),
    /// The laptop could not be read. The last picture stays.
    LookFailed(String),
    /// The file of the saved projects has a mistake, and the text says where. `None` when it is repaired.
    /// Until then, pictures show the projects from before.
    Mistake(Option<String>),
    /// A task started. Its row shows that it is busy.
    Began(Task),
    /// A task ended. A fresh [`Event::Looked`] always comes right before it.
    Ended(Task, Outcome),
    /// What a folder says about itself.
    Suggested(PathBuf, Suggestion),
    /// The folder somebody picked, or `None` when they closed the dialog.
    Picked(Option<PathBuf>),
    /// There is no folder dialog on this desktop, so the path must be typed.
    NoFolderDialog,
    /// The last lines a project printed, oldest first.
    Log(ProjectId, Vec<String>),
    /// The programs that start at login, by name.
    Startup(Vec<StartupProgram>),
    /// The settings, once at the start and after every change.
    Settings(Settings),
    /// Something that has no [`Event::Ended`] did not work, such as opening a page. The text says why.
    Problem(String),
    /// The app was started a second time, so the window should come to the front.
    Show,
}

/// How a task ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// It worked. The text says what happened, such as `Ledgerly listens on port 3000`. `None` when the
    /// change in the window says enough.
    Done(Option<String>),
    /// It did not work.
    Failed {
        /// What went wrong and what to do.
        message: String,
        /// The last lines the project printed, if that helps.
        last_lines: Vec<String>,
        /// A way out that needs a decision or a copied command.
        offer: Option<Offer>,
    },
}

/// A way out of a problem, as one button.
#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    /// Do this instead, such as starting with `take_port`. The text names the button, such as
    /// `Stop debate-lab and start`.
    Instead(String, Task),
    /// Copy a command that needs the person's password.
    Copy(String),
}
