//! Putting projects to sleep, and waking them.

use std::{
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use kennel_core::{traits::Supervisor, words::one_line};

use super::find;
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
    page.line(match project.port {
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

/// `kennel wake --all`. It asks nobody but systemd, so that it also works when little else does, and one
/// project that doesn't answer keeps no other one asleep.
pub fn wake_all(supervisor: &Arc<dyn Supervisor>, page: &mut Page) -> Result<(), Failure> {
    wake_within(TIME_TO_WAKE, supervisor, page)
}

fn wake_within(limit: Duration, supervisor: &Arc<dyn Supervisor>, page: &mut Page) -> Result<(), Failure> {
    let deadline = Instant::now() + limit;
    let units = supervisor.units()?;
    let sleeping: Vec<_> = units.into_iter().filter(|unit| unit.frozen).map(|unit| unit.project).collect();
    if sleeping.is_empty() {
        page.line("Nothing sleeps.");
        return Ok(());
    }
    let (sender, answers) = mpsc::channel();
    for project in sleeping.iter().cloned() {
        let (sender, supervisor) = (sender.clone(), Arc::clone(supervisor));
        thread::spawn(move || {
            let woken = supervisor.wake(&project);
            let _ = sender.send((project, woken));
        });
    }
    let mut waiting = sleeping;
    let mut problems = Vec::new();
    while !waiting.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok((project, woken)) = answers.recv_timeout(left) else { break };
        waiting.retain(|other| *other != project);
        match woken {
            Ok(()) => page.line(format!("{project} is awake")),
            Err(problem) => problems.push(Failure::from(problem)),
        }
    }
    let late = |project| Failure::new(Exit::Failed, format!("\"{project}\" did not wake in time"));
    problems.extend(waiting.iter().map(late));
    Failure::all(problems)
}

#[cfg(test)]
mod tests {
    use kennel_core::{
        Project, ProjectId, Unit,
        testing::{FakeLinux, project},
        traits::{Stop, SupervisorError},
    };

    use super::*;

    /// A pretend systemd that never answers about one project.
    struct Stuck(Arc<FakeLinux>, ProjectId);

    impl Supervisor for Stuck {
        fn wake(&self, project: &ProjectId) -> Result<(), SupervisorError> {
            if *project == self.1 {
                thread::sleep(Duration::from_secs(60));
            }
            self.0.wake(project)
        }
        fn units(&self) -> Result<Vec<Unit>, SupervisorError> {
            self.0.units()
        }
        fn start(&self, _: &Project) -> Result<(), SupervisorError> {
            unreachable!()
        }
        fn stop(&self, _: &ProjectId, _: Stop) -> Result<(), SupervisorError> {
            unreachable!()
        }
        fn sleep(&self, _: &ProjectId) -> Result<(), SupervisorError> {
            unreachable!()
        }
        fn ensure_watcher(&self) -> Result<(), SupervisorError> {
            unreachable!()
        }
        fn reclaim(&self, _: &ProjectId) -> Result<(), SupervisorError> {
            unreachable!()
        }
        fn failures(&self) -> Result<Vec<kennel_core::Exit>, SupervisorError> {
            unreachable!()
        }
        fn log_tail(&self, _: &ProjectId, _: usize) -> Result<Vec<String>, SupervisorError> {
            unreachable!()
        }
        fn log_path(&self, _: &ProjectId) -> std::path::PathBuf {
            unreachable!()
        }
        fn forget(&self, _: &ProjectId) -> Result<(), SupervisorError> {
            unreachable!()
        }
    }

    fn asleep(names: &[&str]) -> Arc<FakeLinux> {
        let linux = Arc::new(FakeLinux::new());
        for (name, port) in names.iter().zip(3000..) {
            let project = project(name, "npm run dev", port);
            linux.start(&project).unwrap();
            linux.sleep(&project.id).unwrap();
        }
        linux
    }

    fn sleeping(linux: &FakeLinux) -> Vec<String> {
        let units = linux.units().unwrap().into_iter();
        units.filter(|unit| unit.frozen).map(|unit| unit.project.to_string()).collect()
    }

    #[test]
    fn everybody_wakes_also_when_nobody_sleeps() {
        let linux = asleep(&["web", "api"]);
        let supervisor: Arc<dyn Supervisor> = Arc::clone(&linux) as _;
        let mut page = Page::default();
        wake_all(&supervisor, &mut page).unwrap();
        assert_eq!(sleeping(&linux), [""; 0]);
        assert!(page.text().contains("web is awake\n") && page.text().contains("api is awake\n"));
        let mut page = Page::default();
        wake_all(&supervisor, &mut page).unwrap();
        assert_eq!(page.text(), "Nothing sleeps.\n");
    }

    #[test]
    fn one_that_does_not_answer_keeps_nobody_else_asleep() {
        let linux = asleep(&["web", "api", "docs"]);
        linux.state().failing.insert("wake docs".into(), 1);
        let supervisor: Arc<dyn Supervisor> = Arc::new(Stuck(Arc::clone(&linux), "web".parse().unwrap()));
        let (mut page, start) = (Page::default(), Instant::now());
        let failure = wake_within(Duration::from_millis(100), &supervisor, &mut page).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        assert_eq!(page.text(), "api is awake\n");
        assert_eq!(sleeping(&linux), ["web", "docs"]);
        let text = failure.to_string();
        assert!(text.contains("docs") && text.ends_with("\n\"web\" did not wake in time"), "{text}");
    }
}
