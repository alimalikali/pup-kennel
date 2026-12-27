use std::{
    collections::HashMap,
    fs::File,
    io,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    time::Duration,
};

use kennel_core::{Machine, Pressure, Throughput, Usage};
use rustix::fs::{AtFlags, CWD, statat, statvfs};

use crate::files::{number, open_file, open_folder, read_again};

/// `/proc/diskstats` counts in sectors of this size, whatever the disk itself uses.
const SECTOR: u64 = 512;

/// Reads the numbers of the laptop as a whole. Its files stay open, because the same ones are read each
/// time.
pub struct MachineReader {
    stat: File,
    memory: File,
    pressure: [Option<File>; 3],
    disks: Option<File>,
    networks: Option<File>,
    hardware: Hardware,
    home: PathBuf,
    processor: Meter,
    disk: Meter,
    network: Meter,
    text: Vec<u8>,
}

impl MachineReader {
    pub fn new(proc: &Path, sys: &Path, home: PathBuf) -> io::Result<Self> {
        let proc = open_folder(CWD, proc)?;
        let open = |name: &str| open_file(&proc, name).ok();
        Ok(Self {
            stat: open_file(&proc, "stat")?,
            memory: open_file(&proc, "meminfo")?,
            pressure: ["pressure/cpu", "pressure/memory", "pressure/io"].map(open),
            disks: open("diskstats"),
            networks: open("net/dev"),
            hardware: Hardware {
                sys: open_folder(CWD, sys).ok(),
                known: HashMap::new(),
                path: String::new(),
            },
            home,
            processor: Meter::default(),
            disk: Meter::default(),
            network: Meter::default(),
            text: Vec::new(),
        })
    }

    /// Bring the numbers up to date. `elapsed` is the time since the rates were last taken. Without it,
    /// the rates stay as they are. Temperature and battery are not touched, see [`crate::sensors`].
    pub fn refresh(&mut self, machine: &mut Machine, elapsed: Option<Duration>) -> io::Result<()> {
        let (cores, times) = processor_times(read_again(&self.stat, &mut self.text)?);
        machine.cores = cores;
        if let Some([busy, total]) = self.processor.growth(times, elapsed) {
            // The time without work can fall a little, and then the busy part is more than the whole.
            machine.cpu = 100.0 * busy.min(total) as f32 / total.max(1) as f32;
        }
        (machine.memory, machine.swap) = memory(read_again(&self.memory, &mut self.text)?);
        let [cpu, memory, io] = self.pressure.each_ref().map(|file| {
            file.as_ref().and_then(|file| read_again(file, &mut self.text).ok()).map_or(0.0, waiting)
        });
        machine.pressure = Pressure { cpu, memory, io };
        machine.disk = disk_space(&self.home);

        if let Some(text) = self.disks.as_ref().and_then(|file| read_again(file, &mut self.text).ok()) {
            let sectors =
                sum(text, |line| disk_line(line).filter(|(name, _)| self.hardware.has("block", name)));
            if let Some(rate) = self.disk.rate(sectors.map(|sectors| sectors * SECTOR), elapsed) {
                machine.disk_traffic = rate;
            }
        }
        if let Some(text) = self.networks.as_ref().and_then(|file| read_again(file, &mut self.text).ok()) {
            let bytes =
                sum(text, |line| network_line(line).filter(|(name, _)| self.hardware.has("class/net", name)));
            if let Some(rate) = self.network.rate(bytes, elapsed) {
                machine.network = rate;
            }
        }
        Ok(())
    }
}

/// Two counters that only grow.
#[derive(Default)]
struct Meter(Option<[u64; 2]>);

impl Meter {
    /// How much both grew since the rates were last taken. `None` without anything to compare with, or
    /// when it is too soon.
    fn growth(&mut self, now: [u64; 2], elapsed: Option<Duration>) -> Option<[u64; 2]> {
        if elapsed.is_none() && self.0.is_some() {
            return None;
        }
        let before = self.0.replace(now)?;
        // A counter falls when a disk or network card was unplugged.
        Some([now[0].saturating_sub(before[0]), now[1].saturating_sub(before[1])])
    }

    fn rate(&mut self, now: [u64; 2], elapsed: Option<Duration>) -> Option<Throughput> {
        let growth = self.growth(now, elapsed)?;
        let seconds = elapsed?.as_secs_f64();
        let [incoming, outgoing] = growth.map(|bytes| (bytes as f64 / seconds) as u64);
        Some(Throughput { incoming, outgoing })
    }
}

/// Knows which disks and network cards are real. Partitions, loop devices, `zram`, encrypted volumes on top
/// of a disk, bridges and tunnels have no `device` link, and counting them would count traffic twice.
struct Hardware {
    sys: Option<OwnedFd>,
    known: HashMap<String, bool>,
    path: String,
}

impl Hardware {
    fn has(&mut self, class: &str, name: &[u8]) -> bool {
        let (Ok(name), Some(sys)) = (str::from_utf8(name), &self.sys) else { return false };
        self.path.clear();
        self.path.extend([class, "/", name]);
        if let Some(&real) = self.known.get(&self.path) {
            return real;
        }
        let is_there = |file: &str| statat(sys, format!("{}/{file}", self.path), AtFlags::empty()).is_ok();
        // A disk that is reached in several ways shows each way as a hidden disk of its own.
        let hidden = || {
            let file = open_file(sys, format!("{}/hidden", self.path)).ok();
            file.is_some_and(|file| {
                read_again(&file, &mut Vec::new()).is_ok_and(|text| text.starts_with(b"1"))
            })
        };
        let real = is_there("device") && !hidden();
        self.known.insert(self.path.clone(), real);
        real
    }
}

fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(|&byte| byte == b'\n')
}

fn words(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|&byte| byte == b' ').filter(|word| !word.is_empty())
}

fn sum<'a>(text: &'a [u8], read: impl FnMut(&'a [u8]) -> Option<(&'a [u8], [u64; 2])>) -> [u64; 2] {
    lines(text).filter_map(read).fold([0, 0], |sum, (_, two)| [sum[0] + two[0], sum[1] + two[1]])
}

/// Number of cores, and busy and total time of all of them, from `/proc/stat`.
fn processor_times(text: &[u8]) -> (u16, [u64; 2]) {
    let mut lines = lines(text).take_while(|line| line.starts_with(b"cpu"));
    // user, nice, system, idle, waiting for the disk, two kinds of interrupts, stolen by a host
    let mut times = [0; 8];
    for (time, word) in times.iter_mut().zip(words(lines.next().unwrap_or_default()).skip(1)) {
        *time = number(word);
    }
    let total: u64 = times.iter().sum();
    (lines.count() as u16, [total - times[3] - times[4], total])
}

/// Memory and swap from `/proc/meminfo`.
pub fn memory(text: &[u8]) -> (Usage, Usage) {
    let value = |name: &[u8]| {
        let rest = lines(text).find_map(|line| line.strip_prefix(name)?.strip_prefix(b":"))?;
        Some(number(rest.trim_ascii_start()) * 1024)
    };
    let get = |name: &[u8]| value(name).unwrap_or(0);
    let total = get(b"MemTotal");
    // Some kernels don't say what is available. This is close to what the others work out.
    let available = value(b"MemAvailable").unwrap_or_else(|| {
        let cache = get(b"Buffers") + get(b"Cached") + get(b"SReclaimable");
        get(b"MemFree") + cache.saturating_sub(get(b"Shmem"))
    });
    let swap = get(b"SwapTotal");
    (
        Usage { used: total.saturating_sub(available), total },
        Usage { used: swap.saturating_sub(get(b"SwapFree")), total: swap },
    )
}

/// Percent of the last ten seconds, from a line such as `some avg10=0.40 avg60=…`.
fn waiting(text: &[u8]) -> f32 {
    let some = lines(text).find_map(|line| line.strip_prefix(b"some avg10="));
    let number = some.and_then(|rest| words(rest).next()).and_then(|word| str::from_utf8(word).ok());
    number.and_then(|number| number.parse().ok()).unwrap_or(0.0)
}

/// The disk that holds this folder. The part that only root may fill does not count, so the free space is
/// what is really left for the user, as in `df`.
fn disk_space(folder: &Path) -> Usage {
    let Ok(disk) = statvfs(folder) else { return Usage::default() };
    let used = disk.f_blocks.saturating_sub(disk.f_bfree).saturating_mul(disk.f_frsize);
    Usage { used, total: used.saturating_add(disk.f_bavail.saturating_mul(disk.f_frsize)) }
}

/// Name, and sectors read and written, from a line of `/proc/diskstats`.
fn disk_line(line: &[u8]) -> Option<(&[u8], [u64; 2])> {
    let mut words = words(line).skip(2);
    Some((words.next()?, [number(words.nth(2)?), number(words.nth(3)?)]))
}

/// Name, and bytes received and sent, from a line of `/proc/net/dev`.
fn network_line(line: &[u8]) -> Option<(&[u8], [u64; 2])> {
    let colon = line.iter().position(|&byte| byte == b':')?;
    let mut words = words(line.get(colon + 1..)?);
    Some((line.get(..colon)?.trim_ascii(), [number(words.next()?), number(words.nth(7)?)]))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::fixture::tree;

    const NETWORK: &str =
        "Inter-|   Receive                      |  Transmit\n face |bytes    packets errs |bytes packets\n";

    fn write_counters(proc: &TempDir, step: u64) {
        let busy = 100 + 150 * step;
        let idle = 1000 + 50 * step;
        let stat = format!(
            "cpu  {busy} 0 0 {idle} 0 0 0 0 7 7\ncpu0 1 0 0 1\ncpu1 1 0 0 1\nintr 9 9\nctxt 1\ncpu9 0\n"
        );
        fs::write(proc.path().join("stat"), stat).unwrap();
        let line = |major: u32, name: &str| {
            format!(" {major} 0 {name} 9 9 {} 9 9 9 {} 9 0 9 9\n", 1000 + 200 * step, 50 + 10 * step)
        };
        let disks = [
            (259, "nvme0n1"),
            (259, "nvme0n1p1"),
            (253, "dm-0"),
            (7, "loop0"),
            (254, "zram0"),
            (259, "nvme0c0n1"),
        ];
        let disks: String = disks.map(|(major, name)| line(major, name)).concat();
        fs::write(proc.path().join("diskstats"), disks).unwrap();
        let line = |name: &str| {
            format!("{name:>6}: {} 1 0 0 0 0 0 0 {} 1 0 0 0 0 0 0\n", 5000 + 4000 * step, 100 + 600 * step)
        };
        let networks: String = ["lo", "wlan0", "docker0", "veth12", "tun0"].map(line).concat();
        fs::write(proc.path().join("net/dev"), format!("{NETWORK}{networks}")).unwrap();
    }

    fn laptop() -> (TempDir, TempDir) {
        let proc = tree(&[
            (
                "meminfo",
                "MemTotal: 1000 kB\nMemFree: 100 kB\nMemAvailable:   400 kB\nSwapTotal: 50 kB\nSwapFree: 20 kB\n",
            ),
            (
                "pressure/cpu",
                "some avg10=12.50 avg60=1.00 avg300=0.06 total=1\nfull avg10=99.00 avg60=0.00\n",
            ),
            ("pressure/memory", "some avg10=0.00 avg60=1.00 avg300=0.06 total=1\n"),
            ("net/dev", ""),
        ]);
        let sys = tree(&[
            ("block/nvme0n1/device/model", ""),
            ("block/nvme0n1/hidden", "0\n"),
            ("block/nvme0c0n1/device/model", ""),
            ("block/nvme0c0n1/hidden", "1\n"),
            ("block/dm-0/size", "1"),
            ("block/loop0/size", "1"),
            ("block/zram0/size", "1"),
            ("class/net/wlan0/device/vendor", ""),
            ("class/net/docker0/address", ""),
        ]);
        write_counters(&proc, 0);
        (proc, sys)
    }

    #[test]
    fn counts_real_disks_and_networks_once() {
        let (proc, sys) = laptop();
        let mut reader = MachineReader::new(proc.path(), sys.path(), "/".into()).unwrap();
        let mut machine = Machine::default();
        reader.refresh(&mut machine, None).unwrap();
        assert_eq!((machine.cores, machine.cpu), (2, 0.0));
        assert_eq!((machine.disk_traffic, machine.network), Default::default());

        write_counters(&proc, 1);
        reader.refresh(&mut machine, None).unwrap();
        assert_eq!(machine.cpu, 0.0, "too soon for a rate");
        reader.refresh(&mut machine, Some(Duration::from_secs(2))).unwrap();
        assert_eq!(machine.cpu, 75.0);
        assert_eq!(machine.disk_traffic, Throughput { incoming: 200 * 512 / 2, outgoing: 10 * 512 / 2 });
        assert_eq!(machine.network, Throughput { incoming: 2000, outgoing: 300 });

        write_counters(&proc, 0);
        reader.refresh(&mut machine, Some(Duration::from_secs(1))).unwrap();
        assert_eq!((machine.cpu, machine.network), (0.0, Throughput::default()), "never negative");
    }

    #[test]
    fn a_falling_counter_does_not_push_the_use_above_100_percent() {
        let (proc, sys) = laptop();
        let mut reader = MachineReader::new(proc.path(), sys.path(), "/".into()).unwrap();
        let mut machine = Machine::default();
        // The time spent waiting for the disk may fall, says the kernel's own documentation.
        for (times, elapsed) in [("100 0 0 1000 50", None), ("200 0 0 1000 20", Some(Duration::from_secs(1)))]
        {
            fs::write(proc.path().join("stat"), format!("cpu  {times} 0 0 0\ncpu0 1 0 0 1\n")).unwrap();
            reader.refresh(&mut machine, elapsed).unwrap();
        }
        assert_eq!(machine.cpu, 100.0);
    }

    #[test]
    fn reads_memory_swap_and_pressure() {
        let (proc, sys) = laptop();
        let mut reader = MachineReader::new(proc.path(), sys.path(), "/".into()).unwrap();
        let mut machine = Machine::default();
        reader.refresh(&mut machine, None).unwrap();
        assert_eq!(machine.memory, Usage { used: 600 << 10, total: 1000 << 10 });
        assert_eq!(machine.swap, Usage { used: 30 << 10, total: 50 << 10 });
        assert_eq!(machine.pressure, Pressure { cpu: 12.5, memory: 0.0, io: 0.0 });
        assert!(machine.disk.used > 0 && machine.disk.total > machine.disk.used);
    }

    #[test]
    fn works_out_what_is_available_when_the_kernel_does_not_say() {
        let text = b"MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 300 kB\nSReclaimable: 70 kB\nShmem: 20 kB\n";
        let (memory, swap) = memory(text);
        assert_eq!(memory, Usage { used: 500 << 10, total: 1000 << 10 });
        assert_eq!(swap, Usage::default());
    }

    #[test]
    fn a_missing_home_folder_is_no_disk() {
        assert_eq!(disk_space(Path::new("/no/such/folder")), Usage::default());
    }
}
