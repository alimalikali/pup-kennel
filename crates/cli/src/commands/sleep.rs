//! Putting projects to sleep, and waking them.

use std::{
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use kennel_core::{
    ProjectId,
    traits::{Supervisor, SupervisorError},
    words::one_line,
};

use super::{find, show::look_at};
use crate::{
    exit::{Exit, Failure},
    output::page::Page,
    wiring::Parts,
};

/// systemd waits 5 seconds for `kennel wake --all` when the service that wakes projects has ended.
const TIME_TO_WAKE: Duration = Duration::from_secs(4);

/// `kennel sleep <project>`
pub fn sleep(parts: &Parts, typed: &str, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = find(&kennel, typed)?;
    kennel.sleep(&project.id)?;
    let name = one_line(&project.name);
    // It may listen on another port than the saved one. It sleeps already, so nothing is wrong when the look
    // fails.
    let view = look_at(parts, &project.id).unwrap_or_default();
    page.line(match view.as_ref().and_then(|view| view.ports.first()) {
        Some(port) => format!("{name} is asleep. It wakes when somebody opens http://localhost:{port}"),
        None => format!("{name} is asleep. To wake it, run: kennel wake {}", project.id),
    });
    Ok(())
}

/// `kennel wake <project>`
pub fn wake(parts: &Parts, typed: &str, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = find(&kennel, typed)?;
    kennel.wake(&project.id)?;
    page.line(format!("{} is awake", one_line(&project.name)));
    Ok(())
}

/// `kennel wake --all`. It asks nobody but systemd, so that it also works when little else does.
pub fn wake_all(supervisor: &Arc<dyn Supervisor>, page: &mut Page) -> Result<(), Failure> {
    let units = supervisor.units()?.into_iter();
    let sleeping: Vec<ProjectId> = units.filter(|unit| unit.frozen).map(|unit| unit.project).collect();
    if sleeping.is_empty() {
        page.line("Nothing sleeps.");
        return Ok(());
    }
    let supervisor = Arc::clone(supervisor);
    wake_each(sleeping, TIME_TO_WAKE, move |project| supervisor.wake(project), page)
}

/// Wake them at the same time, so that one that doesn't answer keeps nobody else asleep.
fn wake_each(
    mut sleeping: Vec<ProjectId>,
    limit: Duration,
    wake: impl Fn(&ProjectId) -> Result<(), SupervisorError> + Clone + Send + 'static,
    page: &mut Page,
) -> Result<(), Failure> {
    let deadline = Instant::now() + limit;
    let (sender, answers) = mpsc::channel();
    for project in sleeping.iter().cloned() {
        let (sender, wake) = (sender.clone(), wake.clone());
        thread::spawn(move || {
            let woken = wake(&project);
            sender.send((project, woken))
        });
    }
    let mut problems = Vec::new();
    while !sleeping.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok((project, woken)) = answers.recv_timeout(left) else { break };
        sleeping.retain(|other| *other != project);
        match woken {
            Ok(()) => page.line(format!("{project} is awake")),
            Err(problem) => problems.push(problem.into()),
        }
    }
    let late = |project| Failure::new(Exit::Failed, format!("\"{project}\" did not wake in time"));
    problems.extend(sleeping.iter().map(late));
    Failure::all(problems)
}

#[cfg(test)]
mod tests {
    use kennel_core::testing::{FakeLinux, project};

    use super::*;

    #[test]
    fn everybody_wakes_also_when_nobody_sleeps() {
        let linux = Arc::new(FakeLinux::new());
        for (name, port) in [("web", 3000), ("api", 3001)] {
            let project = project(name, "npm run dev", port);
            linux.start(&project).unwrap();
            linux.sleep(&project.id).unwrap();
        }
        let supervisor: Arc<dyn Supervisor> = Arc::clone(&linux) as _;
        for lines in [["api is awake", "web is awake"].as_slice(), &["Nothing sleeps."]] {
            let mut page = Page::default();
            wake_all(&supervisor, &mut page).unwrap();
            let mut said: Vec<&str> = page.text().lines().collect();
            said.sort_unstable();
            assert_eq!(said, lines);
            assert!(linux.units().unwrap().iter().all(|unit| !unit.frozen));
        }
    }

    #[test]
    fn one_that_does_not_answer_keeps_nobody_else_asleep() {
        let ids = ["web", "api", "docs"].map(|id| id.parse().unwrap()).to_vec();
        let wake = |project: &ProjectId| match project.as_str() {
            "web" => {
                thread::sleep(Duration::from_secs(60));
                Ok(())
            }
            "docs" => Err(SupervisorError::NotRunning(project.clone())),
            _ => Ok(()),
        };
        let (mut page, start) = (Page::default(), Instant::now());
        let failure = wake_each(ids, Duration::from_millis(100), wake, &mut page).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
        assert_eq!(page.text(), "api is awake\n");
        assert_eq!(failure.to_string(), "\"docs\" is not running\n\"web\" did not wake in time");
    }
}
