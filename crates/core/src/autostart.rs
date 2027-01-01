//! Programs that start when somebody logs in.
//!
//! Desktops read small files for that, from the folders of the system and from one of the person. A file of
//! the person replaces the one of the system with the same name, so nothing here ever needs root or changes a
//! file of the system.

use std::{
    collections::BTreeMap,
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

use crate::{
    store::{StoreError, disk},
    words::one_line,
};

const GROUP: &str = "[Desktop Entry]";
const SWITCH: &str = "X-GNOME-Autostart-enabled";

/// Where the files are, and which desktop this is.
#[derive(Clone, Debug)]
pub struct Autostart {
    /// The folder of the person, `~/.config/autostart`.
    pub own: PathBuf,
    /// The folders of the system, the most important one first.
    pub system: Vec<PathBuf>,
    /// The names of this desktop, as in `XDG_CURRENT_DESKTOP`.
    pub desktops: Vec<String>,
}

/// A program that starts at login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupProgram {
    /// The name of its file.
    pub id: String,
    /// A name for people.
    pub name: String,
    /// What it is for. Empty when its file does not say.
    pub about: String,
    /// Whether it starts at the next login.
    pub is_on: bool,
    /// It came with the system, so something may be missing without it.
    pub from_system: bool,
}

/// The switch did not move.
#[derive(Debug, thiserror::Error)]
pub enum AutostartError {
    /// The file is gone.
    #[error("{0} does not start at login any more")]
    Gone(String),
    /// The file could not be written.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Autostart {
    /// The usual places, from a source of variables such as the environment.
    pub fn resolve(home: &Path, variable: impl Fn(&str) -> Option<String>) -> Self {
        let text = |name: &str| variable(name).filter(|text| !text.is_empty());
        // The XDG rules say that a relative path must be ignored.
        let config = text("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
        let system = text("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".to_owned());
        let desktops = text("XDG_CURRENT_DESKTOP").unwrap_or_default();
        Self {
            own: config.unwrap_or_else(|| home.join(".config")).join("autostart"),
            system: system
                .split(':')
                .map(Path::new)
                .filter(|path| path.is_absolute())
                .map(|path| path.join("autostart"))
                .collect(),
            desktops: desktops.split(':').filter(|name| !name.is_empty()).map(str::to_owned).collect(),
        }
    }

    /// The programs of this desktop, by name. Parts of the desktop that hide themselves are left out.
    pub fn programs(&self) -> Vec<StartupProgram> {
        let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
        // The most important folder comes last, so that it wins.
        for folder in self.system.iter().rev().chain([&self.own]) {
            for file in fs::read_dir(folder).into_iter().flatten().flatten() {
                if let Ok(id) = file.file_name().into_string()
                    && is_entry(&id)
                {
                    files.insert(id, file.path());
                }
            }
        }
        let program = |(id, path): (String, PathBuf)| {
            let text = fs::read_to_string(path).ok()?;
            let is = |key: &str| value(&text, key).is_some_and(|value| value.eq_ignore_ascii_case("true"));
            if is("Hidden") || is("NoDisplay") || !self.is_for_this_desktop(&text) {
                return None;
            }
            Some(StartupProgram {
                name: one_line(value(&text, "Name").unwrap_or(id.trim_end_matches(".desktop"))),
                about: one_line(value(&text, "Comment").unwrap_or_default()),
                is_on: value(&text, SWITCH).is_none_or(|value| !value.eq_ignore_ascii_case("false")),
                from_system: self.system.iter().any(|folder| folder.join(&id).exists()),
                id,
            })
        };
        let mut programs: Vec<StartupProgram> = files.into_iter().filter_map(program).collect();
        programs.sort_by_key(|program| program.name.to_lowercase());
        programs
    }

    /// Let a program start at login, or not. Only the file of the person changes.
    pub fn switch(&self, id: &str, is_on: bool) -> Result<(), AutostartError> {
        let gone = || AutostartError::Gone(one_line(id.trim_end_matches(".desktop")));
        if !is_entry(id) {
            return Err(gone());
        }
        let own = self.own.join(id);
        let text = [&self.own].into_iter().chain(&self.system).find_map(|folder| {
            // Something that can't be read is not replaced by the file of the system below it.
            match fs::read_to_string(folder.join(id)) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                read => Some(read),
            }
        });
        let failed = |source| StoreError::File { path: own.clone(), source };
        let text = text.ok_or_else(gone)?.map_err(failed)?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.own).map_err(failed)?;
        Ok(disk::replace(&own, &with_switch(&text, is_on))?)
    }

    fn is_for_this_desktop(&self, text: &str) -> bool {
        let names_this = |key: &str| {
            let list = value(text, key)?;
            Some(list.split(';').any(|name| self.desktops.iter().any(|own| own == name.trim())))
        };
        names_this("OnlyShowIn").unwrap_or(true) && !names_this("NotShowIn").unwrap_or(false)
    }
}

/// Whether this is the name of such a file, and not a path to somewhere else.
fn is_entry(id: &str) -> bool {
    id.ends_with(".desktop") && !id.contains('/')
}

/// The lines of the group that counts. Others are about the actions in a menu.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let is_group = |line: &&str| line.trim_start().starts_with('[');
    text.lines().skip_while(|line| line.trim() != GROUP).skip(1).take_while(move |line| !is_group(line))
}

fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    lines(text)
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, v)| v.trim())
}

/// The same text with the switch in this position. Everything else stays as it is.
fn with_switch(text: &str, is_on: bool) -> String {
    let mut changed = String::with_capacity(text.len() + SWITCH.len() + 8);
    let mut is_inside = false;
    for line in text.lines() {
        if line.trim_start().starts_with('[') {
            is_inside = line.trim() == GROUP;
        }
        if is_inside && line.split_once('=').is_some_and(|(name, _)| name.trim() == SWITCH) {
            continue;
        }
        changed.push_str(line);
        changed.push('\n');
        if line.trim() == GROUP {
            changed.extend([SWITCH, "=", if is_on { "true" } else { "false" }, "\n"]);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    struct Desk(#[expect(dead_code, reason = "the folder goes with it")] TempDir, Autostart);

    fn desk() -> Desk {
        let folder = TempDir::new().unwrap();
        let (own, system) = (folder.path().join("own/autostart"), folder.path().join("etc/autostart"));
        fs::create_dir_all(&system).unwrap();
        let desktops = vec!["X-Cinnamon".to_owned()];
        Desk(folder, Autostart { own, system: vec![system], desktops })
    }

    impl Desk {
        fn system(&self, id: &str, lines: &str) {
            fs::write(self.1.system[0].join(id), format!("{GROUP}\n{lines}\n")).unwrap();
        }

        fn names(&self) -> Vec<(String, bool)> {
            self.1.programs().into_iter().map(|program| (program.name, program.is_on)).collect()
        }
    }

    #[test]
    fn lists_what_starts_on_this_desktop_and_leaves_out_its_hidden_parts() {
        let desk = desk();
        desk.system("b.desktop", "Name=Updates\nComment=Looks for updates");
        desk.system("a.desktop", "Name=Applet\nX-GNOME-Autostart-enabled=false");
        desk.system("c.desktop", "Name=Keyring\nNoDisplay=true");
        desk.system("d.desktop", "Name=For GNOME\nOnlyShowIn=GNOME;");
        desk.system("e.desktop", "Name=Not here\nNotShowIn=KDE;X-Cinnamon;");
        desk.system("f.desktop", "Name=Gone\nHidden=true");
        desk.system("notes.txt", "Name=No program");
        assert_eq!(desk.names(), [("Applet".to_owned(), false), ("Updates".to_owned(), true)]);
        assert_eq!(desk.1.programs()[1].about, "Looks for updates");
    }

    #[test]
    fn the_switch_changes_only_the_file_of_the_person() {
        let desk = desk();
        desk.system("a.desktop", "Name=Applet\nExec=applet\n\n[Desktop Action x]\nName=Other");
        let before = fs::read_to_string(desk.1.system[0].join("a.desktop")).unwrap();
        desk.1.switch("a.desktop", false).unwrap();
        assert_eq!(desk.names(), [("Applet".to_owned(), false)]);
        assert!(desk.1.programs()[0].from_system);
        desk.1.switch("a.desktop", true).unwrap();
        assert_eq!(desk.names(), [("Applet".to_owned(), true)]);
        assert_eq!(fs::read_to_string(desk.1.system[0].join("a.desktop")).unwrap(), before);
        let own = fs::read_to_string(desk.1.own.join("a.desktop")).unwrap();
        assert_eq!(own.matches(SWITCH).count(), 1);
        assert!(own.contains("Exec=applet") && own.contains("[Desktop Action x]\nName=Other"));
    }

    #[test]
    fn a_name_is_never_a_way_to_another_file() {
        let desk = desk();
        for id in ["../secret.desktop", "/etc/passwd", "missing.desktop"] {
            assert!(matches!(desk.1.switch(id, false), Err(AutostartError::Gone(_))), "{id}");
        }
        assert!(!desk.1.own.exists());
    }

    #[test]
    fn follows_the_environment() {
        let autostart = Autostart::resolve(Path::new("/home/a"), |name| match name {
            "XDG_CONFIG_DIRS" => Some("/etc/xdg/mint:relative:/etc/xdg".into()),
            "XDG_CURRENT_DESKTOP" => Some("X-Cinnamon:GNOME".into()),
            _ => None,
        });
        assert_eq!(autostart.own, Path::new("/home/a/.config/autostart"));
        assert_eq!(autostart.system, ["/etc/xdg/mint/autostart", "/etc/xdg/autostart"].map(PathBuf::from));
        assert_eq!(autostart.desktops, ["X-Cinnamon", "GNOME"]);
    }
}
