use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use super::{
    super::{Facts, assemble},
    laptops,
};
use crate::{
    Port, ProcessDetails, ProcessKey, Snapshot,
    testing::{FakeFolders, FakeLinux, HOME, UID, project},
    traits::{Probe, ProbeError},
};

/// Remembers command lines like the real probe, and counts how often it is asked for a new one.
struct StillProbe {
    snapshot: Snapshot,
    details: HashMap<ProcessKey, Arc<ProcessDetails>>,
    asked: Cell<usize>,
}

impl Probe for StillProbe {
    fn refresh(&mut self) -> Result<(), ProbeError> {
        Ok(())
    }

    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    fn details(&self, process: ProcessKey) -> Option<Arc<ProcessDetails>> {
        self.asked.set(self.asked.get() + 1);
        self.details.get(&process).cloned()
    }

    fn visitors(&self, _ports: &[Port]) -> Result<BTreeMap<Port, u32>, ProbeError> {
        Ok(BTreeMap::new())
    }
}

/// A busy laptop with 450 processes: the desktop, VS Code, Claude Code, four dev servers and services.
fn busy_laptop() -> FakeLinux {
    let linux = laptops::desktop();
    for pid in 40..190 {
        linux.process(pid, 2, "kworker/u16:3").uid(0).uses(0, 0, 0.0);
    }
    for pid in 200..260 {
        linux.process(pid, 1, "some-service").uid(0).uses(9, 6, 0.0);
    }
    for pid in 1300..1370 {
        linux.process(pid, 900, "gvfsd-something").uses(9, 6, 0.0);
    }
    linux.process(2500, 900, "code").exe("/usr/share/code/code").uses(300, 100, 1.0);
    for pid in 2501..2540 {
        linux.process(pid, 2500, "code").exe("/usr/share/code/code").uses(200, 100, 1.0);
    }
    laptops::shell(&linux, 2600, 2510);
    linux.process(2700, 2001, "claude").uses(500, 50, 3.0);
    for (number, first) in [(1, 3000), (2, 3100), (3, 3200), (4, 3300)] {
        let parent = [900, 2600, 2700, 2001][number - 1];
        laptops::next_js(
            &linux,
            first,
            parent,
            &format!("/home/ali/Dev/project-{number}"),
            3000 + number as u16,
        );
    }
    for port in [22, 53, 631, 3306, 5432, 6379, 8080] {
        linux.listen_as_service(port, 0, &format!("/system.slice/service-{port}.service"));
    }
    let count = linux.state().snapshot.processes.len();
    for pid in 0..450 - count as u32 {
        linux.process(9000 + pid, 1001, &format!("helper-{pid}")).uses(9, 6, 0.0);
    }
    linux
}

/// Run it with `cargo test --release -p kennel-core speed -- --ignored --nocapture`.
#[test]
#[ignore = "only means something in a release build on a quiet machine"]
fn a_look_at_450_processes_takes_less_than_0_7_ms() {
    let linux = busy_laptop();
    let state = linux.state();
    let details = state.details.iter().map(|(key, details)| (*key, Arc::new(details.clone()))).collect();
    let probe = StillProbe { snapshot: state.snapshot.clone(), details, asked: Cell::new(0) };
    assert_eq!(probe.snapshot.processes.len(), 450);
    let projects: Vec<_> =
        (1..9).map(|number| project(&format!("project-{number}"), "npm start", 3000 + number)).collect();
    let facts = Facts {
        probe: &probe,
        folders: &FakeFolders,
        projects: &projects,
        port_names: &BTreeMap::new(),
        units: &[],
        unit_cpu: &HashMap::new(),
        failures: &[],
        visitors: &BTreeMap::new(),
        uid: UID,
        home: Path::new(HOME),
    };
    let mut times: Vec<Duration> = (0..2000)
        .map(|_| {
            let start = Instant::now();
            assert_eq!(assemble(&facts).strays.len(), 4);
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    let (median, slow) = (times[1000], times[1900]);
    println!(
        "median {median:?}, 95% under {slow:?}, details asked {} times per look",
        probe.asked.get() / 2000
    );
    assert!(median < Duration::from_micros(700), "{median:?}");
}
