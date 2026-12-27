//! Programs that start containers. The containers run outside the project's unit, so they end only when
//! such a program is asked to end and gets the time to stop them.

use std::fs;

use kennel_core::ProcessKey;

use crate::stat::Stat;

/// The programs of Docker and Podman among these processes.
///
/// `docker compose` runs a second program that does the work. Only that one is listed, because it takes two
/// requests at once as an order to force everything.
pub fn clients(pids: &[u32]) -> Vec<ProcessKey> {
    let clients: Vec<Stat> =
        pids.iter().filter(|pid| is_client(**pid)).filter_map(|pid| Stat::read(*pid)).collect();
    let works = |client: &&Stat| clients.iter().all(|other| other.parent != client.key.pid);
    clients.iter().filter(works).map(|client| client.key).collect()
}

fn is_client(pid: u32) -> bool {
    let name = fs::read(format!("/proc/{pid}/comm")).unwrap_or_default();
    matches!(name.trim_ascii_end(), b"docker" | b"docker-compose" | b"podman" | b"podman-compose")
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        os::unix::fs::symlink,
        process::{Child, Command, Stdio},
    };

    use super::*;

    /// The numbers of the clients in this program and everything it started, once it answers.
    fn clients_in(command: &mut Command) -> (Child, Vec<u32>) {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.as_mut().unwrap().write_all(b"?").unwrap();
        child.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
        let is_below = |stat: &Stat| stat.parent == child.id() || stat.key.pid == child.id();
        let pids: Vec<u32> =
            Stat::all().iter().filter(|stat| is_below(stat)).map(|stat| stat.key.pid).collect();
        (child, clients(&pids).iter().map(|key| key.pid).collect())
    }

    #[test]
    fn finds_the_program_that_does_the_work() {
        let folder = tempfile::tempdir().unwrap();
        let link = |name: &str, program: &str| {
            let path = folder.path().join(name);
            symlink(program, &path).unwrap();
            path
        };
        let compose = link("docker-compose", "/bin/cat");

        let (mut alone, found) = clients_in(&mut Command::new(&compose));
        assert_eq!(found, [alone.id()]);
        drop(alone.stdin.take());
        alone.wait().unwrap();

        // The shell must stay, so that it is the parent.
        let mut docker = Command::new(link("docker", "/bin/sh"));
        let (mut docker, found) = clients_in(docker.arg("-c").arg(format!("{}; :", compose.display())));
        assert!(matches!(found[..], [pid] if pid != docker.id()), "{found:?}, not {}", docker.id());
        drop(docker.stdin.take());
        docker.wait().unwrap();

        let (mut other, found) = clients_in(&mut Command::new("cat"));
        assert_eq!(found, [0; 0]);
        drop(other.stdin.take());
        other.wait().unwrap();
    }
}
