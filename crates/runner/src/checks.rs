//! What `kennel doctor` says about running projects on this laptop.

use std::{env, path::Path};

use kennel_core::{Check, Verdict, paths::Paths};
use rustix::fs::statfs;

use crate::{bus::Bus, cgroup, environment::ShellQuestion, shell};

/// The number of the file system that shows cgroups in version 2.
const CGROUP_V2: i64 = 0x6367_7270;
/// The first version of systemd that can freeze a unit.
const FIRST_WITH_SLEEP: u32 = 246;

/// Whether this laptop can run projects and put them to sleep: cgroups, systemd, sleep, giving memory
/// back, and the user's shell.
pub fn checks(paths: &Paths) -> Vec<Check> {
    let session = paths.runtime.parent().unwrap_or(Path::new("/"));
    let version = Bus::connect(session).map_err(|error| error.to_string());
    let version = version.and_then(|bus| bus.version().map_err(|refusal| refusal.to_string()));
    let folder = cgroup::folder_of_user();
    let chosen = shell::of_user();
    let shell = shell::usable(chosen.clone());
    let answer = ShellQuestion::new(shell.clone(), paths).ask(&paths.home, env::vars_os());
    vec![
        groups(Path::new("/sys/fs/cgroup")),
        systemd(version.as_deref().map_err(Clone::clone)),
        sleep(version.as_deref().ok(), &folder),
        memory(&folder),
        login_shell(&chosen, &shell, answer.problem),
    ]
}

fn groups(root: &Path) -> Check {
    let is_new = statfs(root).is_ok_and(|facts| facts.f_type == CGROUP_V2);
    let (verdict, note) = if is_new {
        (Verdict::Good, "Linux keeps the processes of each project together (cgroup v2).")
    } else {
        (
            Verdict::Missing,
            "Linux uses an old way to group processes (cgroup v1), so projects can't be started. Remove \
             systemd.unified_cgroup_hierarchy=0 from the kernel's start options, or update the system.",
        )
    };
    Check { what: "Groups of processes", verdict, note: note.to_owned() }
}

fn systemd(version: Result<&str, String>) -> Check {
    let (verdict, note) = match version {
        Ok(version) => (Verdict::Good, format!("systemd {version} starts and stops projects for you.")),
        Err(error) => (
            Verdict::Missing,
            format!(
                "systemd does not answer for this user, so projects can't be started. Start Kennel from a \
                 normal login session. ({error})"
            ),
        ),
    };
    Check { what: "systemd", verdict, note }
}

/// `user` is the cgroup folder of the user's systemd.
fn sleep(version: Option<&str>, user: &Path) -> Check {
    let number = version.map(|text| text.trim_start_matches('v').split(|c: char| !c.is_ascii_digit()).next());
    let number = number.flatten().and_then(|number| number.parse::<u32>().ok());
    let (verdict, note) = match number {
        Some(number) if number < FIRST_WITH_SLEEP => (
            Verdict::Limited,
            format!(
                "Projects can't sleep, because systemd {number} is too old. It needs {FIRST_WITH_SLEEP}."
            ),
        ),
        Some(_) if user.join("cgroup.freeze").exists() => {
            (Verdict::Good, "Projects can sleep and wake on a visit.".to_owned())
        }
        Some(_) => (Verdict::Limited, "Projects can't sleep, because Linux is older than 5.2.".to_owned()),
        None => (Verdict::Limited, "Projects can't sleep without systemd.".to_owned()),
    };
    Check { what: "Sleep", verdict, note }
}

fn memory(user: &Path) -> Check {
    let (verdict, note) = if user.join("memory.reclaim").exists() {
        (Verdict::Good, "Linux can move the memory of a sleeping project to swap.")
    } else if user.join("memory.current").exists() {
        (
            Verdict::Limited,
            "A sleeping project keeps its memory, because Linux is older than 5.19. Everything else works.",
        )
    } else {
        (
            Verdict::Limited,
            "Linux does not count memory per project here, so Kennel can't show it, and a sleeping project \
             keeps it. Everything else works.",
        )
    };
    Check { what: "Give memory back", verdict, note: note.to_owned() }
}

/// `chosen` is the user's own shell and `used` the one that runs the commands.
fn login_shell(chosen: &Path, used: &Path, problem: Option<String>) -> Check {
    let (chosen, used) = (chosen.display(), used.display());
    let (verdict, note) = match problem {
        Some(problem) => (Verdict::Limited, problem),
        None if chosen.to_string() == used.to_string() => {
            (Verdict::Good, format!("Commands run with {used} and its settings."))
        }
        None => (Verdict::Limited, format!("Kennel does not know {chosen}, so commands run with {used}.")),
    };
    Check { what: "Shell", verdict, note }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_laptop_with_everything_gets_good_marks() {
        let user = tempfile::tempdir().unwrap();
        fs::write(user.path().join("cgroup.freeze"), "0\n").unwrap();
        fs::write(user.path().join("memory.reclaim"), "").unwrap();
        for check in [
            systemd(Ok("255.4-1ubuntu8")),
            sleep(Some("255.4-1ubuntu8"), user.path()),
            sleep(Some("v249"), user.path()),
            memory(user.path()),
            login_shell(Path::new("/bin/bash"), Path::new("/bin/bash"), None),
        ] {
            assert_eq!(check.verdict, Verdict::Good, "{check:?}");
        }
    }

    #[test]
    fn says_what_an_older_or_broken_laptop_lacks() {
        let nothing = tempfile::tempdir().unwrap();
        assert_eq!(groups(nothing.path()).verdict, Verdict::Missing);
        assert_eq!(groups(&nothing.path().join("missing")).verdict, Verdict::Missing);
        let refused = systemd(Err("no such file".into()));
        assert_eq!(refused.verdict, Verdict::Missing);
        assert!(refused.note.contains("no such file"), "{refused:?}");
        assert_eq!(sleep(Some("245.4-4ubuntu3"), nothing.path()).verdict, Verdict::Limited);
        assert_eq!(sleep(Some("255"), nothing.path()).verdict, Verdict::Limited);
        assert_eq!(sleep(None, nothing.path()).verdict, Verdict::Limited);
        let uncounted = memory(nothing.path());
        fs::write(nothing.path().join("memory.current"), "1\n").unwrap();
        let old = memory(nothing.path());
        assert_eq!((uncounted.verdict, old.verdict), (Verdict::Limited, Verdict::Limited));
        assert!(!uncounted.note.contains("5.19") && old.note.contains("5.19"), "{uncounted:?} {old:?}");
    }

    #[test]
    fn says_what_is_odd_about_the_shell() {
        let unknown = login_shell(Path::new("/usr/bin/nu"), Path::new("/bin/sh"), None);
        assert_eq!(unknown.verdict, Verdict::Limited);
        assert!(unknown.note.contains("/usr/bin/nu") && unknown.note.contains("/bin/sh"), "{unknown:?}");
        let slow = login_shell(Path::new("/bin/bash"), Path::new("/bin/bash"), Some("It hangs.".into()));
        assert_eq!((slow.verdict, slow.note.as_str()), (Verdict::Limited, "It hangs."));
    }

    #[test]
    fn looks_at_five_things_on_this_machine() {
        let folder = tempfile::tempdir().unwrap();
        let paths = Paths::resolve(|name| Some(folder.path().join(name))).unwrap();
        let found = checks(&paths);
        let what: Vec<&str> = found.iter().map(|check| check.what).collect();
        assert_eq!(what, ["Groups of processes", "systemd", "Sleep", "Give memory back", "Shell"]);
        assert!(found.iter().all(|check| !check.note.is_empty()));
    }
}
