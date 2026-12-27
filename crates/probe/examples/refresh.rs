//! Measures how long it takes to look at everything, and prints it as one line of JSON.

use std::{
    error::Error,
    fmt,
    net::{TcpListener, TcpStream},
    thread::sleep,
    time::{Duration, Instant},
};

use kennel_core::{
    ProjectId,
    traits::{Probe, VisitSensor},
};
use kennel_probe::{KernelProbe, KernelVisitSensor};

const ROUNDS: usize = 200;

/// What was measured. Times are in milliseconds.
pub struct Numbers {
    /// Processes on this machine.
    pub processes: usize,
    /// Ports that something listens on.
    pub listeners: usize,
    /// Getting ready and looking for the first time.
    pub cold: f64,
    /// Half of the later looks were faster than this.
    pub warm_median: f64,
    /// All but one in twenty of the later looks were faster than this.
    pub warm_p95: f64,
    /// One look for visitors of three sleeping projects with two open connections each.
    pub visited: f64,
}

impl fmt::Display for Numbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{{\"processes\":{},\"listeners\":{},\"cold_ms\":{:.3},\"warm_median_ms\":{:.3},\"warm_p95_ms\":{:.3},\"visited_ms\":{:.4}}}",
            self.processes, self.listeners, self.cold, self.warm_median, self.warm_p95, self.visited
        )
    }
}

/// Look 200 times, with short breaks.
///
/// With breaks of a second, as in the app, each look takes two to three times as long, because other programs
/// have used the processor's caches in between.
pub fn measure() -> Result<Numbers, Box<dyn Error>> {
    let server = TcpListener::bind(("127.0.0.1", 0))?;
    let address = server.local_addr()?;
    let _visitors = [TcpStream::connect(address)?, TcpStream::connect(address)?];
    let _answered = [server.accept()?, server.accept()?];

    let start = Instant::now();
    let mut probe = KernelProbe::new()?;
    probe.refresh()?;
    let cold = milliseconds(start);
    let warm = rounds(|| Ok(probe.refresh()?))?;

    let snapshot = probe.snapshot();
    let own = snapshot.listeners.iter().find(|listener| listener.port.get() == address.port());
    let cgroup_id = own.ok_or("the kernel did not list our port")?.cgroup_id;
    let mut sensor = KernelVisitSensor::new()?;
    for name in ["one", "two", "three"] {
        sensor.attend(&ProjectId::from_name(name), cgroup_id)?;
    }
    let visited = rounds(|| {
        sensor.visited()?;
        Ok(())
    })?;

    Ok(Numbers {
        processes: snapshot.processes.len(),
        listeners: snapshot.listeners.len(),
        cold,
        warm_median: warm[ROUNDS / 2],
        warm_p95: warm[ROUNDS * 95 / 100],
        visited: visited[ROUNDS / 2],
    })
}

/// How long each round took, fastest first.
fn rounds(mut round: impl FnMut() -> Result<(), Box<dyn Error>>) -> Result<Vec<f64>, Box<dyn Error>> {
    let mut times = Vec::with_capacity(ROUNDS);
    for _ in 0..ROUNDS {
        sleep(Duration::from_millis(5));
        let start = Instant::now();
        round()?;
        times.push(milliseconds(start));
    }
    times.sort_by(f64::total_cmp);
    Ok(times)
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

#[allow(dead_code, reason = "the speed test uses this file without its main")]
fn main() -> Result<(), Box<dyn Error>> {
    println!("{}", measure()?);
    Ok(())
}
