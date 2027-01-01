//! What the window asks before it does something that can lose work or break something.

use kennel_core::{Holder, HolderKind, Overview, Port, traits::Stop, words::one_line};

use super::sentence::sentence;
use crate::{messages::Task, ui};

/// What a yes does.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// Do this task.
    Do(Task),
    /// Copy this command, which needs the person's password.
    Copy(String),
}

/// A question that waits for an answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    title: String,
    text: String,
    command: String,
    yes: String,
    /// Work can get lost, so the button is red and the keyboard starts on the other one.
    is_dangerous: bool,
    pub then: Then,
}

impl Question {
    /// What has to be asked before this task. `None` when it can't do any harm.
    pub fn before(task: &Task, overview: &Overview) -> Option<Self> {
        let then = Then::Do(task.clone());
        match task {
            Task::QuitApp { name, how } => Some(quit(name, *how, overview, then)),
            Task::Stop { id, how: Stop::Now } => {
                let view = overview.projects.iter().find(|view| view.project.id == *id)?;
                let name = one_line(&view.project.name);
                Some(Self {
                    title: format!("Force {name} to stop?"),
                    text: "It ends at once and can't finish what it is doing. A database inside it may lose \
                           its last changes."
                        .to_owned(),
                    command: String::new(),
                    yes: "Force stop".to_owned(),
                    is_dangerous: true,
                    then,
                })
            }
            Task::ClosePort { port, .. } => {
                let holder = overview.ports.iter().find(|row| row.port == *port).map(|row| &row.holder)?;
                close(*port, holder)
            }
            _ => None,
        }
    }

    /// Before a program of the system no longer starts at login.
    pub fn about_startup(name: &str, task: Task) -> Self {
        Self {
            title: format!("Stop {} from starting at login?", one_line(name)),
            text: "It came with your system, so something may stop working after the next login. You can \
                   switch it on again here."
                .to_owned(),
            command: String::new(),
            yes: "Switch off".to_owned(),
            is_dangerous: true,
            then: Then::Do(task),
        }
    }

    pub fn view(&self) -> ui::Question {
        ui::Question {
            title: sentence(&self.title).into(),
            text: sentence(&self.text).into(),
            command: one_line(&self.command).into(),
            yes: one_line(&self.yes).into(),
            dangerous: self.is_dangerous,
        }
    }
}

fn quit(app: &str, how: Stop, overview: &Overview, then: Then) -> Question {
    let name = one_line(app);
    let processes = overview.groups.iter().find(|group| group.name == app).map_or(0, |group| group.processes);
    let title = match how {
        Stop::Gently => format!("Quit {name}?"),
        Stop::Now => format!("Force {name} to quit?"),
    };
    let inside = match app {
        "Terminal" => " Every command in your terminal windows ends with it.",
        "Claude Code" | "Codex" | "Cursor" | "Gemini CLI" => " What it is working on stops.",
        "Node" | "Python" | "Java" | "Ruby" | "Perl" | "Electron" | "Bash" | "Sh" => {
            " Several programs can run under this name, also small parts of your desktop."
        }
        "Docker" | "Podman" | "Virtual machine" => " What runs inside it stops, too.",
        _ => "",
    };
    let (text, yes) = match how {
        Stop::Gently => (
            format!(
                "It closes as if you had closed it yourself, and can still ask about unsaved work.{inside}"
            ),
            format!("Quit {name}"),
        ),
        Stop::Now => {
            let all = if processes > 1 { format!(", with all {processes} processes") } else { String::new() };
            (
                format!("It ends at once{all}. Everything you have not saved is lost.{inside}"),
                "Force quit".to_owned(),
            )
        }
    };
    let is_dangerous = how == Stop::Now || !inside.is_empty();
    Question { title, text, command: String::new(), yes, is_dangerous, then }
}

/// Projects and dev servers can be started again, so closing their ports needs no question.
fn close(port: Port, holder: &Holder) -> Option<Question> {
    let name = one_line(&holder.name);
    match &holder.kind {
        HolderKind::Project(_) | HolderKind::Stray(_) => None,
        HolderKind::App(_) => Some(Question {
            title: format!("Close port {port}?"),
            text: format!(
                "This ends {name}, which is not a dev server. What is not saved in it may be lost."
            ),
            command: String::new(),
            yes: format!("End {name}"),
            is_dangerous: true,
            then: Then::Do(Task::ClosePort { port, sure: true }),
        }),
        HolderKind::System { stop_command } => {
            let command = stop_command.clone()?;
            Some(Question {
                title: format!("Port {port} belongs to your system"),
                text: format!(
                    "{name} holds it. Programs that need {name} stop working until it runs again. Kennel \
                     never asks for your password, so run this in a terminal if you are sure:"
                ),
                yes: "Copy command".to_owned(),
                is_dangerous: true,
                then: Then::Copy(command.clone()),
                command,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use kennel_core::{
        ProcessKey, ProjectId,
        testing::{demo_overview, port},
    };

    use super::*;

    fn before(task: &Task) -> Option<Question> {
        Question::before(task, &demo_overview())
    }

    #[test]
    fn what_can_be_started_again_needs_no_question() {
        let id = ProjectId::from_name("Ledgerly");
        for task in [
            Task::Stop { id: id.clone(), how: Stop::Gently },
            Task::Restart(id),
            Task::ClosePort { port: port(3000), sure: false },
            Task::ClosePort { port: port(3001), sure: false },
        ] {
            assert_eq!(before(&task), None, "{task:?}");
        }
    }

    #[test]
    fn what_can_lose_work_says_so() {
        let force = before(&Task::QuitApp { name: "Chrome".into(), how: Stop::Now }).unwrap();
        assert!(force.is_dangerous && force.text.contains("all 34 processes"), "{force:?}");
        let quit = before(&Task::QuitApp { name: "Chrome".into(), how: Stop::Gently }).unwrap();
        assert!(!quit.is_dangerous);
        let python = before(&Task::QuitApp { name: "Python".into(), how: Stop::Gently }).unwrap();
        assert!(python.is_dangerous && python.text.contains("Several programs"));
        let terminal = before(&Task::QuitApp { name: "Terminal".into(), how: Stop::Gently }).unwrap();
        assert!(terminal.is_dangerous && terminal.text.contains("Every command"));
        let stop = Task::Stop { id: ProjectId::from_name("Ledgerly"), how: Stop::Now };
        assert!(before(&stop).unwrap().is_dangerous);
    }

    #[test]
    fn a_port_of_an_app_is_closed_only_after_a_yes_and_one_of_the_system_never() {
        let mut overview = demo_overview();
        let task = Task::ClosePort { port: port(631), sure: false };
        let of_system = Question::before(&task, &overview).unwrap();
        assert_eq!(of_system.then, Then::Copy("sudo systemctl stop cups".into()));
        overview.ports[0].holder.kind = HolderKind::App(ProcessKey { pid: 1, start_ticks: 1 });
        let of_app = Question::before(&task, &overview).unwrap();
        assert_eq!(of_app.then, Then::Do(Task::ClosePort { port: port(631), sure: true }));
    }
}
