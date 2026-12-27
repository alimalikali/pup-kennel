//! Answers of the shell, kept until the user logs out. Asking takes up to seconds, reading a file does
//! not.

use std::{
    fs::{self, DirBuilder, File, Permissions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use rustix::process::getuid;

/// What shells read when they start, for every user.
const FOR_ALL: [&str; 7] = [
    "/etc/profile",
    "/etc/bash.bashrc",
    "/etc/zsh/zshenv",
    "/etc/zsh/zprofile",
    "/etc/zsh/zshrc",
    "/etc/fish/config.fish",
    "/etc/environment",
];

/// What shells read when they start, in the home folder, and where version managers write down which
/// version to use.
const IN_HOME: [&str; 23] = [
    ".profile",
    ".bash_profile",
    ".bash_login",
    ".bashrc",
    ".bash_aliases",
    ".zshenv",
    ".zprofile",
    ".zshrc",
    ".zlogin",
    ".config/zsh/.zshenv",
    ".config/zsh/.zprofile",
    ".config/zsh/.zshrc",
    ".config/zsh/.zlogin",
    ".config/fish/config.fish",
    ".config/fish/fish_variables",
    ".config/fish/conf.d",
    ".kshrc",
    ".nvm/alias/default",
    ".local/share/fnm/aliases/default",
    ".config/mise/config.toml",
    ".tool-versions",
    ".pyenv/version",
    ".rbenv/version",
];

/// What makes a folder's environment different from others.
const IN_PROJECT: [&str; 6] =
    [".nvmrc", ".node-version", ".tool-versions", ".python-version", ".envrc", "mise.toml"];

/// The place for the answer to one question.
pub struct Kept {
    folder: PathBuf,
    file: PathBuf,
}

impl Kept {
    /// The place for this shell, folder and starting environment. It is a new one when any of the
    /// files changes that a shell reads on its way.
    pub fn new(folder: &Path, shell: &Path, home: &Path, dir: &Path, base: &[String]) -> Self {
        let mut hasher = DefaultHasher::new();
        (shell, dir, base).hash(&mut hasher);
        let files = FOR_ALL.iter().map(PathBuf::from);
        let files = files.chain(IN_HOME.iter().map(|file| home.join(file)));
        for file in files.chain(IN_PROJECT.iter().map(|file| dir.join(file))) {
            let facts = fs::metadata(file).ok();
            facts
                .map(|facts| (facts.ino(), facts.size(), facts.ctime(), facts.ctime_nsec()))
                .hash(&mut hasher);
        }
        Self { folder: folder.to_owned(), file: folder.join(format!("{:016x}", hasher.finish())) }
    }

    /// The kept answer. `None` when there is none, or when somebody else could have written it.
    pub fn read(&self) -> Option<Vec<String>> {
        let mut file = File::open(&self.file).ok()?;
        let facts = file.metadata().ok()?;
        if facts.uid() != getuid().as_raw() || facts.mode() & 0o077 != 0 {
            return None;
        }
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        Some(text.strip_suffix('\0')?.split('\0').map(str::to_owned).collect())
    }

    /// Keep an answer where only this user can read it. It may hold passwords from startup files.
    pub fn write(&self, variables: &[String]) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.folder)?;
        fs::set_permissions(&self.folder, Permissions::from_mode(0o700))?;
        // Written under another name first, so that nobody reads half an answer. Only this user can
        // read such a file.
        let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
        for variable in variables {
            file.write_all(variable.as_bytes())?;
            file.write_all(b"\0")?;
        }
        file.persist(&self.file)?;
        Ok(())
    }
}
