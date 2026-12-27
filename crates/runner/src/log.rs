//! One log file per project, which systemd appends to while the project runs.

use std::{
    fs::{self, DirBuilder, File, OpenOptions, Permissions},
    io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use kennel_core::ProjectId;

use crate::screen;

/// A log is cut when it is longer than this.
const TOO_LONG: u64 = 10 * 1024 * 1024;
/// What is left of it then.
const KEPT: u64 = 1024 * 1024;
/// How much of the end is read to show the last lines.
const WINDOW: u64 = 256 * 1024;

/// What the first line of every run starts with. The time and the command follow.
const STARTED: &str = "== Started ";
/// The time in that line, with a zero for every digit.
const TIME: &str = "0000-00-00 00:00:00";

/// The folder with the log files.
#[derive(Clone, Debug)]
pub struct Logs {
    folder: PathBuf,
}

impl Logs {
    /// Use this folder. It is made when the first project starts.
    pub fn at(folder: &Path) -> Self {
        Self { folder: folder.to_owned() }
    }

    /// The log of a project.
    pub fn path(&self, project: &ProjectId) -> PathBuf {
        self.folder.join(format!("{project}.log"))
    }

    /// Get the log ready for a new run: cut it if it is long, and write a line that says what starts.
    pub fn begin(&self, project: &ProjectId, command: &str) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.folder)?;
        fs::set_permissions(&self.folder, Permissions::from_mode(0o700))?;
        self.trim(project)?;
        let command: String = command.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        self.append(project, &format!("{STARTED}{}: {command}", now()))
    }

    /// Add a line of Kennel's own.
    pub fn note(&self, project: &ProjectId, text: &str) -> io::Result<()> {
        self.append(project, &format!("== {text}"))
    }

    /// The last lines of the last run, oldest first, as a terminal would show them.
    pub fn tail(&self, project: &ProjectId, lines: usize) -> io::Result<Vec<String>> {
        let Some(mut log) = unless_missing(File::open(self.path(project)))? else { return Ok(Vec::new()) };
        let (text, is_whole) = Self::end_of(&mut log)?;
        Ok(last_run(&text, is_whole, lines))
    }

    /// Read the end of a log, and say whether that is all of it.
    pub fn end_of(log: &mut File) -> io::Result<(Vec<u8>, bool)> {
        let start = log.metadata()?.len().saturating_sub(WINDOW);
        log.seek(SeekFrom::Start(start))?;
        let mut window = Vec::new();
        log.take(WINDOW).read_to_end(&mut window)?;
        Ok((window, start == 0))
    }

    /// Cut a log that grew too long, also while the project writes to it.
    pub fn trim(&self, project: &ProjectId) -> io::Result<()> {
        let open = OpenOptions::new().read(true).write(true).open(self.path(project));
        let Some(log) = unless_missing(open)? else { return Ok(()) };
        // Two at once would each move what the other one moved already.
        if log.metadata()?.len() <= TOO_LONG || log.try_lock().is_err() {
            return Ok(());
        }
        let length = log.metadata()?.len();
        if length <= TOO_LONG { Ok(()) } else { move_end_to_start(&log, length - KEPT) }
    }

    /// Remove the log of a project.
    pub fn remove(&self, project: &ProjectId) -> io::Result<()> {
        unless_missing(fs::remove_file(self.path(project))).map(|_| ())
    }

    /// Add a line, on a line of its own even when the last run ended in the middle of one.
    fn append(&self, project: &ProjectId, line: &str) -> io::Result<()> {
        let open =
            OpenOptions::new().create(true).read(true).append(true).mode(0o600).open(self.path(project));
        let mut log = open?;
        log.set_permissions(Permissions::from_mode(0o600))?;
        let mut last = *b"\n";
        if let Some(end) = log.metadata()?.len().checked_sub(1) {
            log.read_exact_at(&mut last, end)?;
        }
        let line_break = if last == *b"\n" { "" } else { "\n" };
        log.write_all(format!("{line_break}{line}\n").as_bytes())
    }
}

/// The last lines of the last run in the end of a log, as a terminal would show them.
pub fn last_run(text: &[u8], is_whole: bool, lines: usize) -> Vec<String> {
    let text = String::from_utf8_lossy(if is_whole { text } else { from_line_start(text) });
    let mut last_run = Vec::new();
    for line in text.lines() {
        if is_start(line) {
            last_run.clear();
        } else {
            last_run.push(line);
        }
    }
    let wanted = last_run.split_off(last_run.len().saturating_sub(lines));
    wanted.into_iter().map(screen::shown).collect()
}

/// Copy everything behind `from` to the start of the file and cut the rest off.
///
/// The project has the file open and writes at its end all the time, so the file must stay the same
/// one. Lines that arrive while we copy are copied too. Only what is written in the last moment,
/// between finding nothing new and cutting, gets lost.
fn move_end_to_start(log: &File, mut from: u64) -> io::Result<()> {
    let mut buffer = vec![0; 128 * 1024];
    let mut kept = 0;
    // A project that writes faster than we copy must not keep us here for ever.
    while kept < TOO_LONG / 2 {
        let read = log.read_at(&mut buffer, from)?;
        if read == 0 {
            break;
        }
        let new = buffer.get(..read).unwrap_or_default();
        let new = if kept == 0 { from_line_start(new) } else { new };
        log.write_all_at(new, kept)?;
        kept += new.len() as u64;
        from += read as u64;
    }
    log.set_len(kept)
}

/// The text from its first whole line on. When one line fills everything, from the first whole
/// character on.
fn from_line_start(text: &[u8]) -> &[u8] {
    let line =
        text.iter().position(|byte| *byte == b'\n').map(|end| end + 1).filter(|start| *start < text.len());
    let start = line.or_else(|| text.iter().position(|byte| byte & 0b1100_0000 != 0b1000_0000));
    start.and_then(|start| text.get(start..)).unwrap_or_default()
}

/// Whether a line is the first one of a run. A project may print something similar, but not this time.
fn is_start(line: &str) -> bool {
    line.strip_prefix(STARTED).and_then(|rest| rest.get(..TIME.len())).is_some_and(is_time)
}

/// Whether the text is a time, or the one that stands for an unknown time.
fn is_time(text: &str) -> bool {
    text.len() == TIME.len()
        && text.bytes().zip(TIME.bytes()).all(|(byte, model)| match model {
            b'0' => byte.is_ascii_digit() || byte == b'?',
            _ => byte == model,
        })
}

/// The local time. Asking `date` takes a millisecond, and spares a library that knows time zones.
fn now() -> String {
    let mut date = Command::new("date");
    date.arg("+%Y-%m-%d %H:%M:%S").env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null());
    let answer = date.output().ok().and_then(|output| String::from_utf8(output.stdout).ok());
    let time = answer.map(|text| text.trim_end().to_owned()).filter(|text| is_time(text));
    time.unwrap_or_else(|| TIME.replace('0', "?"))
}

/// `None` when the file does not exist.
fn unless_missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, OpenOptions},
        io::Write,
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
    };

    use super::*;

    struct Desk {
        folder: tempfile::TempDir,
        logs: Logs,
        shop: ProjectId,
    }

    impl Desk {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let logs = Logs::at(&folder.path().join("state/logs"));
            Self { folder, logs, shop: "shop".parse().unwrap() }
        }

        /// Write to the log as the project does.
        fn print(&self, output: impl AsRef<[u8]>) {
            let mut log = OpenOptions::new().append(true).open(self.logs.path(&self.shop)).unwrap();
            log.write_all(output.as_ref()).unwrap();
        }

        fn begin(&self, command: &str) {
            self.logs.begin(&self.shop, command).unwrap();
        }

        fn tail(&self, lines: usize) -> Vec<String> {
            self.logs.tail(&self.shop, lines).unwrap()
        }

        fn text(&self) -> String {
            fs::read_to_string(self.logs.path(&self.shop)).unwrap()
        }
    }

    /// Whether the line is `== Started 2026-12-27 05:48:12: <command>` with the time of now.
    fn is_header(line: &str, command: &str) -> bool {
        let now = std::process::Command::new("date").arg("+%Y-%m-%d %H:").output().unwrap();
        let now = String::from_utf8(now.stdout).unwrap();
        line.starts_with(&format!("== Started {}", now.trim_end())) && line[30..] == format!(": {command}")
    }

    #[test]
    fn every_run_starts_with_a_line_that_says_when_and_what() {
        let desk = Desk::new();
        desk.begin("npm run dev");
        desk.print("no line break at the end");
        desk.begin("printf 'a\nb'");
        let text = desk.text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(is_header(lines[0], "npm run dev"), "{text}");
        assert_eq!(lines[1], "no line break at the end");
        assert!(is_header(lines[2], "printf 'a b'"), "{text}");
    }

    #[test]
    fn nobody_else_can_read_the_log() {
        let desk = Desk::new();
        desk.begin("npm run dev");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&desk.folder.path().join("state/logs")), 0o700);
        assert_eq!(mode(&desk.logs.path(&desk.shop)), 0o600);
        // A log that was open to others is closed at the next start.
        fs::set_permissions(desk.logs.path(&desk.shop), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(desk.folder.path().join("state/logs"), fs::Permissions::from_mode(0o755))
            .unwrap();
        desk.begin("npm run dev");
        assert_eq!(mode(&desk.folder.path().join("state/logs")), 0o700);
        assert_eq!(mode(&desk.logs.path(&desk.shop)), 0o600);
    }

    #[test]
    fn shows_only_the_last_run() {
        let desk = Desk::new();
        desk.begin("npm run dev");
        desk.print("old\n");
        desk.begin("npm run dev");
        assert_eq!(desk.tail(10), [""; 0]);
        desk.print("one\n\n\x1b[31mtwo\x1b[0m\r\n== Started the server\nthree");
        assert_eq!(desk.tail(10), ["one", "", "two", "== Started the server", "three"]);
        assert_eq!(desk.tail(2), ["== Started the server", "three"]);
        assert_eq!(desk.tail(0), [""; 0]);
    }

    #[test]
    fn a_line_of_our_own_is_shown() {
        let desk = Desk::new();
        desk.begin("npm run dev");
        desk.logs.note(&desk.shop, "The shell did not answer").unwrap();
        desk.print("one\n");
        assert_eq!(desk.tail(10), ["== The shell did not answer", "one"]);
    }

    #[test]
    fn output_that_is_not_text_does_not_break_the_tail() {
        let desk = Desk::new();
        desk.begin("cat /bin/ls");
        desk.print(b"\xff\xfe\x00ok\n\x80\x81\n");
        let tail = desk.tail(10);
        assert_eq!(tail.len(), 2);
        assert!(tail[0].ends_with("ok"), "{tail:?}");
    }

    #[test]
    fn there_may_be_no_log_yet() {
        let desk = Desk::new();
        assert_eq!(desk.tail(10), [""; 0]);
        desk.logs.trim(&desk.shop).unwrap();
        desk.logs.remove(&desk.shop).unwrap();
    }

    #[test]
    fn a_long_log_shows_whole_lines_from_its_end() {
        let desk = Desk::new();
        desk.begin("yes");
        for number in 0..40_000 {
            if number % 1000 == 0 {
                desk.print(numbered(number..number + 1000));
            }
        }
        let tail = desk.tail(usize::MAX);
        // 256 KB hold 18724 lines of 14 bytes, and the first one may be cut.
        assert!((18_000..=18_725).contains(&tail.len()), "{}", tail.len());
        assert!(tail.iter().all(|line| line.len() == 13), "{:?}", tail[0]);
        assert_eq!(tail[tail.len() - 1], "line 00039999");
    }

    #[test]
    fn one_endless_line_shows_its_end() {
        let desk = Desk::new();
        desk.begin("yes");
        desk.print("é".repeat(300_000));
        let tail = desk.tail(5);
        assert_eq!(tail.len(), 1);
        assert!(tail[0].len() > 200_000 && tail[0].chars().all(|character| character == 'é'));
    }

    fn numbered(numbers: std::ops::Range<usize>) -> String {
        numbers.map(|number| format!("line {number:08}\n")).collect::<Vec<_>>().concat()
    }

    /// Fill the log with numbered lines until it is longer than `size`.
    fn fill(desk: &Desk, size: u64) -> usize {
        let mut number = 0;
        while fs::metadata(desk.logs.path(&desk.shop)).unwrap().len() <= size {
            desk.print(numbered(number..number + 10_000));
            number += 10_000;
        }
        number
    }

    #[test]
    fn a_new_run_cuts_a_log_that_grew_too_long() {
        let desk = Desk::new();
        desk.begin("yes");
        let lines = fill(&desk, 10 * 1024 * 1024);
        desk.begin("npm run dev");
        let text = desk.text();
        assert!((1_000_000..=1_050_000).contains(&text.len()), "{}", text.len());
        let mut left = text.lines();
        let first: usize = left.next().unwrap().strip_prefix("line ").unwrap().parse().unwrap();
        for number in first + 1..lines {
            assert_eq!(left.next().unwrap(), format!("line {number:08}"));
        }
        assert!(is_header(left.next().unwrap(), "npm run dev"));
        assert_eq!(left.next(), None);
    }

    #[test]
    fn a_log_of_ten_megabytes_or_less_is_left_alone() {
        let desk = Desk::new();
        desk.begin("yes");
        fill(&desk, 9 * 1024 * 1024);
        let before = desk.text();
        desk.logs.trim(&desk.shop).unwrap();
        assert_eq!(before.len(), desk.text().len());
    }

    #[test]
    fn a_log_can_be_cut_while_the_project_writes() {
        let desk = Desk::new();
        desk.begin("yes");
        let start = fill(&desk, 10 * 1024 * 1024);
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                // One open file for the whole time, as a project has it.
                let mut log = OpenOptions::new().append(true).open(desk.logs.path(&desk.shop)).unwrap();
                for number in start..start + 2_000 {
                    log.write_all(format!("line {number:08}\n").as_bytes()).unwrap();
                    std::thread::sleep(std::time::Duration::from_micros(50));
                }
            });
            while !writer.is_finished() {
                desk.logs.trim(&desk.shop).unwrap();
            }
        });
        let text = desk.text();
        assert!(text.len() < 2 * 1024 * 1024, "{}", text.len());
        let numbers: Vec<usize> =
            text.lines().map(|line| line.strip_prefix("line ").unwrap().parse().unwrap()).collect();
        assert!(numbers.is_sorted_by(|a, b| a < b), "lines are doubled or out of order");
        assert_eq!(numbers.last(), Some(&(start + 1_999)));
        // At most the lines written in the moment of the cut are missing.
        let expected = start + 2_000 - numbers[0];
        assert!(numbers.len() + 500 >= expected, "{} of {expected}", numbers.len());
    }

    #[test]
    fn removes_the_log() {
        let desk = Desk::new();
        desk.begin("npm run dev");
        desk.logs.remove(&desk.shop).unwrap();
        assert!(!desk.logs.path(&desk.shop).exists());
    }

    #[test]
    fn says_so_when_the_log_can_not_be_written() {
        let desk = Desk::new();
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(desk.folder.path().join("state"))
            .unwrap();
        assert!(desk.logs.begin(&desk.shop, "npm run dev").is_err());
    }
}
