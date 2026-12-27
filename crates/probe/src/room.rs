//! Room for files that stay open.

use std::{
    os::fd::OwnedFd,
    thread::{self, JoinHandle},
};

use rustix::{
    io::fcntl_dupfd_cloexec,
    process::{Resource, getrlimit},
};

/// More is never needed, because laptops run fewer programs than half of this. Many allow only 1024.
const ENOUGH: u64 = 2048;

/// Gets room for many open files without a pause.
///
/// A program starts with room for 64 open files, and the kernel doubles it whenever it is full. In a program
/// with several threads each of these steps takes 10 to 30 ms, because the kernel waits until no core can
/// still use the old list of files. So a helper thread asks for all the room at once.
#[derive(Default)]
pub struct Room {
    looks: u8,
    helper: Option<JoinHandle<usize>>,
    /// How many files may stay open. 0 until there is room.
    pub files: usize,
}

impl Room {
    /// No file ever stays open.
    pub fn none() -> Self {
        // The helper is asked at the third look, and that one is over.
        Self { looks: u8::MAX, ..Self::default() }
    }

    /// Call this at the start of each look, with any open file. It never waits.
    pub fn prepare(&mut self, file: &OwnedFd) {
        self.looks = self.looks.saturating_add(1);
        // A command that looks once or twice does not need it, and could not end before the helper does.
        if self.looks == 3
            && let Ok(file) = file.try_clone()
        {
            self.helper = thread::Builder::new().name("room".into()).spawn(move || make(&file)).ok();
        }
        if let Some(helper) = self.helper.take_if(|helper| helper.is_finished()) {
            self.files = helper.join().unwrap_or(0);
        }
    }
}

/// Returns how many files may stay open: half of what is allowed, because the rest of the program needs some.
fn make(file: &OwnedFd) -> usize {
    let allowed = getrlimit(Resource::Nofile).current.unwrap_or(ENOUGH).min(ENOUGH);
    // A copy with the highest number needs all the room. It is closed again, but the room stays.
    match fcntl_dupfd_cloexec(file, allowed.saturating_sub(1) as i32) {
        Ok(_) => allowed as usize / 2,
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::File,
        time::{Duration, Instant},
    };

    use super::*;

    #[test]
    fn comes_after_some_looks() {
        let file = File::open("/dev/null").unwrap().into();
        let (mut room, start, mut looks) = (Room::default(), Instant::now(), 0);
        while room.files == 0 {
            assert!(start.elapsed() < Duration::from_secs(10), "no room after {looks} looks");
            room.prepare(&file);
            looks += 1;
            thread::sleep(Duration::from_millis(1));
        }
        assert!(looks > 2 && room.files >= 100, "{looks} looks, {} files", room.files);
    }

    #[test]
    fn is_never_asked_for_when_looks_are_rare() {
        let file = File::open("/dev/null").unwrap().into();
        let mut room = Room::none();
        for _ in 0..1000 {
            room.prepare(&file);
        }
        assert!(room.helper.is_none() && room.files == 0);
    }
}
