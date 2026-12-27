use crate::Process;

/// What several processes use together.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sums {
    pub cpu: f32,
    pub count: usize,
    private: u64,
    largest_shared: u64,
}

impl Sums {
    pub fn add(&mut self, process: &Process) {
        self.cpu += process.cpu;
        self.count += 1;
        self.private += process.private_memory();
        self.largest_shared = self.largest_shared.max(process.shared);
    }

    pub fn merge(&mut self, other: Self) {
        self.cpu += other.cpu;
        self.count += other.count;
        self.private += other.private;
        self.largest_shared = self.largest_shared.max(other.largest_shared);
    }

    /// Processes of one app mostly share the same pages, so the largest shared part counts once.
    pub fn memory(&self) -> u64 {
        self.private + self.largest_shared
    }
}

impl<'a> FromIterator<&'a Process> for Sums {
    fn from_iter<T: IntoIterator<Item = &'a Process>>(processes: T) -> Self {
        let mut sums = Self::default();
        processes.into_iter().for_each(|process| sums.add(process));
        sums
    }
}
