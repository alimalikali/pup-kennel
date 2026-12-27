//! Keeps the promise that looking at everything is cheap. Run it with
//! `cargo test --release -p kennel-probe --test speed -- --ignored --nocapture`.

use std::{
    env, fs,
    process::{Child, Command},
    thread::sleep,
    time::Duration,
};

#[path = "../examples/refresh.rs"]
mod refresh;

/// A process that does nothing until the test is over.
struct Idle(Child);

impl Drop for Idle {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "speed"]
fn looking_at_400_processes_takes_less_than_3_ms() {
    let entries = fs::read_dir("/proc").unwrap().flatten();
    let running = entries.filter(|entry| entry.file_name().as_encoded_bytes()[0].is_ascii_digit()).count();
    let _idle: Vec<_> =
        (running..420).map(|_| Idle(Command::new("sleep").arg("300").spawn().unwrap())).collect();
    // Starting programs keep all cores busy for a moment.
    sleep(Duration::from_secs(1));
    let numbers = refresh::measure().unwrap();
    println!("{numbers}");
    // An emulated machine is about ten times slower, see tests/vm/run.sh.
    let factor = if env::var_os("KENNEL_SLOW").is_some_and(|slow| slow == "1") { 10.0 } else { 1.0 };
    assert!(numbers.processes >= 400);
    // This program has several threads, as the app does. That makes some calls to the kernel much slower.
    assert!(numbers.cold < 20.0 * factor, "{numbers}");
    assert!(numbers.warm_median < 3.0 * factor, "{numbers}");
    assert!(numbers.visited < 0.1 * factor, "{numbers}");
}
