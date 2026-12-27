use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{detect, traits::Folders};

/// How long an answer counts.
const MEMORY: Duration = Duration::from_secs(30);
/// Most answers of each kind that are kept, whatever happens on the laptop.
const MOST: usize = 250;

/// Asks the folders themselves and remembers the answers for a while. Every look asks about the same few
/// folders, and an answer costs several files to read.
pub struct KnownFolders {
    home: PathBuf,
    now: Duration,
    roots: Answers<Option<PathBuf>>,
    names: Answers<String>,
}

impl KnownFolders {
    pub fn new(home: PathBuf) -> Self {
        Self { home, now: Duration::ZERO, roots: Answers::default(), names: Answers::default() }
    }

    /// Begin a look at this moment.
    pub fn forget_old(&mut self, now: Duration) {
        self.now = now;
        self.roots.forget_old(now);
        self.names.forget_old(now);
    }
}

impl Folders for KnownFolders {
    fn root_of(&self, dir: &Path) -> Option<PathBuf> {
        self.roots.get(dir, self.now, || detect::project_root(dir, &self.home))
    }

    fn name_of(&self, root: &Path) -> String {
        self.names.get(root, self.now, || detect::project_name(root))
    }

    /// Always asked anew. It is quick, and a folder that comes back should be seen at once.
    fn exists(&self, dir: &Path) -> bool {
        dir.is_dir()
    }
}

/// Answers to one kind of question, with the moment of each.
struct Answers<T>(RefCell<HashMap<PathBuf, (Duration, T)>>);

impl<T> Default for Answers<T> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

impl<T: Clone> Answers<T> {
    fn get(&self, path: &Path, now: Duration, ask: impl FnOnce() -> T) -> T {
        let known = self.0.borrow().get(path).map(|(_, answer)| answer.clone());
        known.unwrap_or_else(|| {
            let answer = ask();
            let mut answers = self.0.borrow_mut();
            if answers.len() < MOST {
                answers.insert(path.to_owned(), (now, answer.clone()));
            }
            answer
        })
    }

    fn forget_old(&mut self, now: Duration) {
        self.0.get_mut().retain(|_, (then, _)| now.saturating_sub(*then) < MEMORY);
    }
}
