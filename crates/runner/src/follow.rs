//! Reads what a project prints while it prints it.

use std::{
    fs::File,
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    os::unix::fs::MetadataExt,
    path::PathBuf,
};

use kennel_core::{ProjectId, paths::Paths};

use crate::{
    log::{Logs, last_run},
    screen,
};

/// The most that is read at once. What is left comes with the next look.
const MOST: u64 = 4 * 1024 * 1024;
/// How many of the last bytes are remembered, to find the place again after the log was cut.
const REMEMBERED: usize = 1024;
/// A line without an end is shown when it is longer than this.
const LONGEST_LINE: usize = 256 * 1024;

/// Follows the log of a project, also when Kennel cuts it, when the project starts again, and when there
/// is no log yet.
#[derive(Debug)]
pub struct LogFollower {
    path: PathBuf,
    /// Tells a new file from the old one.
    file: Option<u64>,
    /// How much of the file was read.
    position: u64,
    /// The last bytes that were read.
    last: Vec<u8>,
    /// The beginning of a line whose end was not printed yet.
    unfinished: Vec<u8>,
}

impl LogFollower {
    /// Begin with the last lines of the last run. They come as `Supervisor::log_tail` gives them, except
    /// that a line whose end is missing comes when it is complete.
    pub fn new(paths: &Paths, project: &ProjectId, lines: usize) -> io::Result<(Self, Vec<String>)> {
        let path = Logs::at(&paths.logs).path(project);
        let mut follower = Self { path, file: None, position: 0, last: Vec::new(), unfinished: Vec::new() };
        let Some(mut log) = follower.open()? else { return Ok((follower, Vec::new())) };
        let (text, is_whole) = Logs::end_of(&mut log)?;
        follower.file = Some(log.metadata()?.ino());
        follower.position = log.stream_position()?;
        let text = follower.complete(text);
        Ok((follower, last_run(&text, is_whole, lines)))
    }

    /// The lines that were printed since the last call.
    pub fn new_lines(&mut self) -> io::Result<Vec<String>> {
        let Some(mut log) = self.open()? else {
            // Linux may give the next file the same number.
            self.file = None;
            return Ok(Vec::new());
        };
        let facts = log.metadata()?;
        if self.file.replace(facts.ino()) != Some(facts.ino()) {
            (self.position, self.last, self.unfinished) = (0, Vec::new(), Vec::new());
        } else if facts.len() < self.position {
            self.position = self.place_after_cut(&mut log)?;
        }
        if facts.len() == self.position {
            return Ok(Vec::new());
        }
        log.seek(SeekFrom::Start(self.position))?;
        let mut text = Vec::new();
        self.position += log.take(MOST).read_to_end(&mut text)? as u64;
        let text = self.complete(text);
        Ok(String::from_utf8_lossy(&text).lines().map(screen::shown).collect())
    }

    /// `None` when the project never ran, or was removed.
    fn open(&self) -> io::Result<Option<File>> {
        match File::open(&self.path) {
            Ok(log) => Ok(Some(log)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Everything up to the last line end. The rest waits for its end.
    fn complete(&mut self, new: Vec<u8>) -> Vec<u8> {
        self.last.extend_from_slice(new.get(new.len().saturating_sub(REMEMBERED)..).unwrap_or_default());
        self.last.drain(..self.last.len().saturating_sub(REMEMBERED));
        let mut text = std::mem::take(&mut self.unfinished);
        text.extend(new);
        let end = text.iter().rposition(|byte| *byte == b'\n').map_or(0, |last| last + 1);
        if text.len() - end <= LONGEST_LINE {
            self.unfinished = text.split_off(end);
        }
        text
    }

    /// Where to go on in a log that lost its beginning: behind the bytes that were read last.
    fn place_after_cut(&self, log: &mut File) -> io::Result<u64> {
        let mut text = Vec::new();
        log.read_to_end(&mut text)?;
        let known = text.windows(self.last.len().max(1)).rposition(|part| part == self.last);
        Ok(known.map_or(text.len(), |start| start + self.last.len()) as u64)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, fs::OpenOptions, io::Write};

    use super::*;

    struct Desk {
        _folder: tempfile::TempDir,
        paths: Paths,
        logs: Logs,
        shop: ProjectId,
    }

    impl Desk {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let paths = Paths::resolve(|name| Some(folder.path().join(name))).unwrap();
            let logs = Logs::at(&paths.logs);
            Self { _folder: folder, paths, logs, shop: "shop".parse().unwrap() }
        }

        fn begin(&self) {
            self.logs.begin(&self.shop, "npm run dev").unwrap();
        }

        /// Write to the log as the project does.
        fn print(&self, output: &str) {
            let mut log = OpenOptions::new().append(true).open(self.logs.path(&self.shop)).unwrap();
            log.write_all(output.as_bytes()).unwrap();
        }

        fn follow(&self, lines: usize) -> (LogFollower, Vec<String>) {
            LogFollower::new(&self.paths, &self.shop, lines).unwrap()
        }
    }

    #[test]
    fn begins_with_the_last_lines_and_goes_on_without_a_gap() {
        let desk = Desk::new();
        desk.begin();
        desk.print("old\n");
        desk.begin();
        desk.print("one\ntwo\n\x1b[32mthree\x1b[0m\nfo");
        let (mut follower, lines) = desk.follow(2);
        assert_eq!(lines, ["two", "three"]);
        assert_eq!(follower.new_lines().unwrap(), [""; 0]);
        desk.print("ur\n10%\r100%\nfive");
        assert_eq!(follower.new_lines().unwrap(), ["four", "100%"]);
        desk.print("\n");
        assert_eq!(follower.new_lines().unwrap(), ["five"]);
    }

    #[test]
    fn shows_when_the_project_starts_again() {
        let desk = Desk::new();
        let (mut follower, lines) = desk.follow(10);
        assert_eq!((lines.len(), follower.new_lines().unwrap().len()), (0, 0), "it never ran");
        desk.begin();
        desk.print("one\n");
        let lines = follower.new_lines().unwrap();
        assert!(lines[0].starts_with("== Started ") && lines[0].ends_with(": npm run dev"), "{lines:?}");
        assert_eq!(lines[1..], ["one"]);
    }

    #[test]
    fn loses_and_repeats_nothing_when_the_log_is_cut() {
        let desk = Desk::new();
        desk.begin();
        let print = |numbers: std::ops::Range<u32>| {
            let lines: Vec<String> = numbers.map(|number| format!("line {number:050}\n")).collect();
            desk.print(&lines.concat());
        };
        let (mut follower, _) = desk.follow(0);
        print(0..200_000);
        let mut seen = Vec::new();
        while let Some(lines) = Some(follower.new_lines().unwrap()).filter(|lines| !lines.is_empty()) {
            seen.extend(lines);
        }
        // More arrives before the log is cut, and after that.
        print(200_000..200_100);
        desk.logs.trim(&desk.shop).unwrap();
        assert!(fs::metadata(desk.logs.path(&desk.shop)).unwrap().len() < 2 << 20, "it was cut");
        seen.extend(follower.new_lines().unwrap());
        print(200_100..200_200);
        seen.extend(follower.new_lines().unwrap());
        let wanted: Vec<String> = (0..200_200).map(|number| format!("line {number:050}")).collect();
        assert_eq!(seen.len(), wanted.len());
        assert_eq!(seen.iter().zip(&wanted).find(|(seen, wanted)| seen != wanted), None);
    }

    #[test]
    fn follows_a_new_log_after_the_old_one_was_removed() {
        let desk = Desk::new();
        desk.begin();
        desk.print("a long line that was printed before\n");
        let (mut follower, _) = desk.follow(10);
        desk.logs.remove(&desk.shop).unwrap();
        assert_eq!(follower.new_lines().unwrap(), [""; 0]);
        desk.begin();
        desk.print("new\n");
        assert_eq!(follower.new_lines().unwrap()[1..], ["new"]);
    }
}
