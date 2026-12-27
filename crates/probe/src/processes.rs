use std::{
    borrow::Cow,
    fmt::Write as _,
    fs::File,
    io, mem,
    os::{fd::OwnedFd, unix::fs::FileExt},
    path::Path,
    time::{Duration, SystemTime},
};

use kennel_core::{Process, ProcessKey};
use rustix::{
    fs::{AtFlags, CWD, statat},
    param::{clock_ticks_per_second, page_size},
    process::{Resource, getrlimit},
    time::{ClockId, clock_gettime},
};

use crate::{
    files::{list_numbers, number, open_file, open_folder},
    stat::Stat,
};

/// `statm` is read again only when the memory of a process moved by more than this.
const NOTICEABLE: u64 = 1 << 20;

/// Reads the process table, and remembers what does not change.
pub struct ProcessTable {
    proc: OwnedFd,
    /// One for each process in the snapshot, in the same order.
    rows: Vec<Row>,
    /// How many more `stat` files may stay open.
    room: usize,
    most_open: usize,
    cores: u16,
    path: String,
    line: Vec<u8>,
    space: Vec<u8>,
    pids: Vec<u32>,
}

/// What the next refresh needs to know about a process.
struct Row {
    /// Stays open, because opening it costs as much as reading it.
    stat: Option<File>,
    /// Processor time when the rates were last taken.
    cpu_ticks: u64,
    /// Memory when `statm` was last read.
    resident_pages: u64,
}

impl ProcessTable {
    pub fn new(proc: &Path, cores: u16) -> io::Result<Self> {
        // A laptop allows 1024 open files per program, and Kennel needs some for other things.
        let limit = getrlimit(Resource::Nofile).current.unwrap_or(4096).min(16_384) as usize;
        Ok(Self {
            proc: open_folder(CWD, proc)?,
            rows: Vec::new(),
            room: 0,
            most_open: limit / 2,
            cores,
            path: String::new(),
            line: vec![0; 4096],
            space: Vec::new(),
            pids: Vec::new(),
        })
    }

    /// Bring the list up to date. `elapsed` is the time since the rates were last taken. Without it,
    /// the rates stay as they are.
    pub fn refresh(&mut self, processes: &mut Vec<Process>, elapsed: Option<Duration>) -> io::Result<()> {
        let mut pids = mem::take(&mut self.pids);
        list_numbers(&self.proc, &mut self.space, &mut pids)?;
        self.room = self.most_open.saturating_sub(self.rows.iter().filter(|row| row.stat.is_some()).count());
        // Both lists are sorted, so walking them side by side finds what came and what went.
        let mut known = mem::take(processes).into_iter().zip(mem::take(&mut self.rows)).peekable();
        processes.reserve(pids.len());
        self.rows.reserve(pids.len());
        for &pid in &pids {
            while known.next_if(|(process, _)| process.key.pid < pid).is_some() {}
            let entry = known
                .next_if(|(process, _)| process.key.pid == pid)
                .and_then(|(process, row)| self.update(process, row, elapsed))
                .or_else(|| self.first_sight(pid));
            if let Some((process, row)) = entry {
                processes.push(process);
                self.rows.push(row);
            }
        }
        self.pids = pids;
        Ok(())
    }

    /// `None` when the process ended, or when its number belongs to another one now.
    fn update(
        &mut self,
        mut process: Process,
        mut row: Row,
        elapsed: Option<Duration>,
    ) -> Option<(Process, Row)> {
        let pid = process.key.pid;
        let length = match &row.stat {
            Some(file) => file.read_at(&mut self.line, 0).ok()?,
            None => self.open(pid, "stat")?.read_at(&mut self.line, 0).ok()?,
        };
        let stat = Stat::parse(self.line.get(..length)?)?;
        if stat.start_ticks != process.key.start_ticks {
            return None;
        }
        process.parent = stat.parent;
        process.group = stat.group;
        process.session = stat.session;
        process.has_terminal = stat.has_terminal;
        if let Some(elapsed) = elapsed {
            let ticks = stat.cpu_ticks.saturating_sub(row.cpu_ticks);
            let seconds = ticks as f32 / clock_ticks_per_second() as f32;
            let most = 100.0 * f32::from(self.cores);
            process.cpu = (100.0 * seconds / elapsed.as_secs_f32()).min(most);
            row.cpu_ticks = stat.cpu_ticks;
        }
        let resident_pages = stat.resident_pages;
        let name = readable(stat.name);
        if *name != *process.name {
            process.name = name.into();
            // A service gets its final owner just before it starts its program.
            process.uid = self.owner(pid)?;
        }
        if resident_pages.abs_diff(row.resident_pages) * page_size() as u64 > NOTICEABLE {
            row.resident_pages = resident_pages;
            (process.resident, process.shared) = self.memory(pid)?;
        }
        Some((process, row))
    }

    fn first_sight(&mut self, pid: u32) -> Option<(Process, Row)> {
        let uid = self.owner(pid)?;
        let file = self.open(pid, "stat")?;
        let length = file.read_at(&mut self.line, 0).ok()?;
        let stat = Stat::parse(self.line.get(..length)?)?;
        let mut process = Process {
            key: ProcessKey { pid, start_ticks: stat.start_ticks },
            parent: stat.parent,
            group: stat.group,
            session: stat.session,
            has_terminal: stat.has_terminal,
            uid,
            name: readable(stat.name).into(),
            started_at: started_at(stat.start_ticks),
            cpu: 0.0,
            resident: 0,
            shared: 0,
        };
        let mut row = Row { stat: None, cpu_ticks: stat.cpu_ticks, resident_pages: stat.resident_pages };
        // Kernel threads have no memory of their own, so there is nothing to ask for.
        if row.resident_pages > 0 {
            (process.resident, process.shared) = self.memory(pid)?;
        }
        if self.room > 0 {
            self.room -= 1;
            row.stat = Some(file);
        }
        Some((process, row))
    }

    fn open(&mut self, pid: u32, file: &str) -> Option<File> {
        self.path.clear();
        write!(self.path, "{pid}/{file}").ok()?;
        open_file(&self.proc, &self.path).ok()
    }

    /// The owner of the folder is the owner of the process. The files in it can say root instead.
    fn owner(&mut self, pid: u32) -> Option<u32> {
        self.path.clear();
        write!(self.path, "{pid}").ok()?;
        Some(statat(&self.proc, &self.path, AtFlags::empty()).ok()?.st_uid)
    }

    /// Memory in RAM and the part of it that others may share, in bytes.
    fn memory(&mut self, pid: u32) -> Option<(u64, u64)> {
        let length = self.open(pid, "statm")?.read_at(&mut self.line, 0).ok()?;
        let mut fields = self.line.get(..length)?.split(|&byte| byte == b' ');
        let page = page_size() as u64;
        Some((number(fields.nth(1)?) * page, number(fields.next()?) * page))
    }
}

/// A name without bytes that would confuse a terminal.
fn readable(name: &[u8]) -> Cow<'_, str> {
    let name = String::from_utf8_lossy(name);
    if name.contains(char::is_control) {
        return name.replace(char::is_control, "\u{fffd}").into();
    }
    name
}

fn started_at(start_ticks: u64) -> SystemTime {
    let since_boot = clock_gettime(ClockId::Boottime);
    let since_boot = Duration::new(since_boot.tv_sec.max(0) as u64, since_boot.tv_nsec as u32);
    let start = Duration::from_millis(start_ticks.saturating_mul(1000) / clock_ticks_per_second().max(1));
    SystemTime::now() - since_boot.saturating_sub(start)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    const SECOND: Option<Duration> = Some(Duration::from_secs(1));

    /// A pretend `/proc`.
    struct Proc(TempDir);

    impl Proc {
        fn new() -> Self {
            Self(TempDir::new().unwrap())
        }

        fn set(&self, pid: u32, name: &[u8], start: u64, cpu: u64, pages: u64) {
            let folder = self.0.path().join(pid.to_string());
            fs::create_dir_all(&folder).unwrap();
            let rest = format!(") S 1 {pid} {pid} 0 -1 0 0 0 0 0 {cpu} 0 0 0 20 0 1 0 {start} 0 {pages} 0\n");
            fs::write(folder.join("stat"), [b"1 (", name, rest.as_bytes()].concat()).unwrap();
        }

        fn set_memory(&self, pid: u32, resident: u64, shared: u64) {
            let text = format!("9999 {resident} {shared} 1 0 1 0\n");
            fs::write(self.0.path().join(pid.to_string()).join("statm"), text).unwrap();
        }

        fn table(&self) -> ProcessTable {
            ProcessTable::new(self.0.path(), 4).unwrap()
        }
    }

    #[test]
    fn lists_every_process_by_number() {
        let proc = Proc::new();
        for pid in [70, 8, 1234] {
            proc.set(pid, b"node", 5, 0, 0);
        }
        fs::create_dir(proc.0.path().join("sys")).unwrap();
        fs::create_dir(proc.0.path().join("99")).unwrap();
        let mut processes = Vec::new();
        proc.table().refresh(&mut processes, None).unwrap();
        assert_eq!(processes.iter().map(|process| process.key.pid).collect::<Vec<_>>(), [8, 70, 1234]);
        assert_eq!(processes[0].uid, rustix::process::getuid().as_raw());
    }

    #[test]
    fn names_are_always_readable_and_follow_a_new_program() {
        let proc = Proc::new();
        proc.set(8, b"sh", 5, 0, 0);
        proc.set(9, b"bad\xff\x1b[31m", 5, 0, 0);
        let (mut table, mut processes) = (proc.table(), Vec::new());
        table.refresh(&mut processes, None).unwrap();
        assert_eq!(&*processes[1].name, "bad\u{fffd}\u{fffd}[31m");
        proc.set(8, b"node", 5, 0, 0);
        table.refresh(&mut processes, None).unwrap();
        assert_eq!(&*processes[0].name, "node");
    }

    #[test]
    fn processor_use_covers_the_time_since_the_last_look() {
        let ticks = clock_ticks_per_second();
        let proc = Proc::new();
        proc.set(8, b"node", 5, 1000, 0);
        let (mut table, mut processes) = (proc.table(), Vec::new());
        table.refresh(&mut processes, None).unwrap();
        assert_eq!(processes[0].cpu, 0.0);

        proc.set(8, b"node", 5, 1000 + ticks, 0);
        proc.set(9, b"new", 5, 5000, 0);
        table.refresh(&mut processes, Some(Duration::from_secs(2))).unwrap();
        assert_eq!((processes[0].cpu, processes[1].cpu), (50.0, 0.0));

        proc.set(8, b"node", 5, 1000 + 2 * ticks, 0);
        table.refresh(&mut processes, None).unwrap();
        assert_eq!(processes[0].cpu, 50.0, "too soon for a new rate");
        table.refresh(&mut processes, SECOND).unwrap();
        assert_eq!(processes[0].cpu, 100.0);

        proc.set(8, b"node", 5, 900_000, 0);
        table.refresh(&mut processes, SECOND).unwrap();
        assert_eq!(processes[0].cpu, 400.0, "never more than all cores");
        proc.set(8, b"node", 5, 3, 0);
        table.refresh(&mut processes, SECOND).unwrap();
        assert_eq!(processes[0].cpu, 0.0, "never negative");
    }

    #[test]
    fn a_number_that_was_used_again_is_another_process() {
        let proc = Proc::new();
        proc.set(8, b"node", 5, 1000, 0);
        let (mut table, mut processes) = (proc.table(), Vec::new());
        table.refresh(&mut processes, None).unwrap();
        proc.set(8, b"vite", 77, 9000, 0);
        table.refresh(&mut processes, SECOND).unwrap();
        assert_eq!(processes[0].key, ProcessKey { pid: 8, start_ticks: 77 });
        assert_eq!((&*processes[0].name, processes[0].cpu), ("vite", 0.0));

        fs::remove_dir_all(proc.0.path().join("8")).unwrap();
        table.refresh(&mut processes, SECOND).unwrap();
        assert_eq!(processes, []);
    }

    #[test]
    fn memory_is_read_again_only_after_a_noticeable_change() {
        let page = page_size() as u64;
        let step = NOTICEABLE / page;
        let proc = Proc::new();
        proc.set(8, b"node", 5, 0, 10 * step);
        proc.set_memory(8, 1000, 300);
        let (mut table, mut processes) = (proc.table(), Vec::new());
        table.refresh(&mut processes, None).unwrap();
        assert_eq!((processes[0].resident, processes[0].shared), (1000 * page, 300 * page));

        proc.set_memory(8, 2000, 400);
        proc.set(8, b"node", 5, 0, 11 * step);
        table.refresh(&mut processes, SECOND).unwrap();
        assert_eq!(processes[0].resident, 1000 * page, "1 MB more is not worth a look");
        proc.set(8, b"node", 5, 0, 9 * step - 1);
        table.refresh(&mut processes, SECOND).unwrap();
        assert_eq!((processes[0].resident, processes[0].shared), (2000 * page, 400 * page));
    }

    #[test]
    fn works_without_room_for_open_files() {
        let proc = Proc::new();
        for pid in 1..=5 {
            proc.set(pid, b"node", 5, 0, 0);
        }
        let (mut table, mut processes) = (proc.table(), Vec::new());
        table.most_open = 2;
        table.refresh(&mut processes, None).unwrap();
        assert_eq!(table.rows.iter().filter(|row| row.stat.is_some()).count(), 2);
        proc.set(5, b"last", 5, 0, 0);
        table.refresh(&mut processes, SECOND).unwrap();
        assert_eq!((processes.len(), &*processes[4].name), (5, "last"));
    }
}
