use super::laptops::LEDGERLY;
use crate::{
    rules::guests,
    testing::{FakeLinux, project},
    traits::{Probe, Supervisor},
};

/// The numbers of the guests in a running project that started these programs: number, parent, name and
/// command line.
fn found(programs: &[(u32, u32, &str, &str)], port: Option<u16>) -> Vec<u32> {
    let linux = FakeLinux::new();
    linux.start(&project("Ledgerly", "npm run dev", 3000)).unwrap();
    for &(pid, parent, name, line) in programs {
        linux.process(pid, parent, name).args(&line.split(' ').collect::<Vec<_>>()).cwd(LEDGERLY);
        linux.state().units[0].pids.push(pid);
        if let Some(port) = port {
            linux.listen(pid, port);
        }
    }
    // Somebody else's.
    linux.process(6000, 900, "firefox").args(&["/usr/lib/firefox/firefox"]);
    let mut probe = linux.probe();
    probe.refresh().unwrap();
    let unit = linux.state().units[0].clone();
    guests(&probe, &unit).iter().map(|key| key.pid).collect()
}

#[test]
fn a_browser_or_an_editor_is_a_guest_with_everything_it_started() {
    let firefox = (5010, 900, "firefox", "/usr/lib/firefox/firefox http://localhost:3000");
    let page = (5011, 5010, "Web Content", "/usr/lib/firefox/firefox -contentproc");
    assert_eq!(found(&[firefox, page], None), [5010, 5011]);
    assert_eq!(found(&[(5010, 900, "code", "/usr/share/code/code app/page.tsx")], None), [5010]);
}

#[test]
fn what_works_for_the_project_is_no_guest() {
    for (name, line, port) in [
        ("node", "node worker.js", None),
        ("chrome", "/opt/google/chrome/chrome --headless=new", None),
        ("code-server", "code-server --port 8080", Some(8080)),
    ] {
        assert_eq!(found(&[(5010, 900, name, line)], port), [0; 0], "{line}");
    }
}
