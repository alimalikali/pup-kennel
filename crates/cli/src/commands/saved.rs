//! Changing what is saved.

use std::{
    fs,
    io::{self, BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
};

use kennel_core::{
    Project, detect,
    engine::FindError,
    import,
    store::{DraftProblem, StoreError},
    words::{duration, one_line},
};

use super::find;
use crate::{
    args::Changes,
    exit::{Exit, Failure},
    output::{
        page::{Page, Tone},
        table::{Table, text},
        text::folder,
    },
    wiring::Parts,
};

/// `kennel add [folder]`
pub fn add(parts: &Parts, folder: Option<PathBuf>, changes: Changes, page: &mut Page) -> Result<(), Failure> {
    let folder = real_folder(folder.unwrap_or_else(|| ".".into()))?;
    let mut draft = changes.apply_to(detect::suggest(&folder).draft);
    if draft.command.trim().is_empty() {
        draft.command = ask_for_command(&draft.name)?;
    }
    let project = parts.kennel()?.add(draft).map_err(|problem| match problem {
        StoreError::Draft(DraftProblem::NameTaken(_)) => {
            Failure::from(problem).with_next("To save this one, give it another name with --name")
        }
        problem => problem.into(),
    })?;
    page.line(format!("Saved {}", one_line(&project.name)));
    describe(&project, &parts.paths.home, page);
    page.line(format!("To start it, run: kennel start {}", project.id));
    Ok(())
}

/// `kennel edit <project>`
pub fn edit(
    parts: &Parts,
    typed: &str,
    folder: Option<PathBuf>,
    changes: Changes,
    page: &mut Page,
) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let project = find(&kennel, typed)?;
    if folder.is_none() && changes == Changes::default() {
        let problem = "Say what to change: --name, --folder, --command, --port or --auto-sleep";
        return Err(Failure::new(Exit::Usage, problem));
    }
    let id = project.id.clone();
    let mut draft = changes.apply_to(project.into());
    if let Some(folder) = folder {
        draft.dir = real_folder(folder)?;
    }
    let project = kennel.update(&id, draft)?;
    page.line(format!("Changed {}", one_line(&project.name)));
    describe(&project, &parts.paths.home, page);
    if parts.supervisor.units()?.iter().any(|unit| unit.project == id) {
        page.line("It runs now, so a new folder, command or port counts from its next start.");
    }
    Ok(())
}

/// `kennel remove <project>`
pub fn remove(parts: &Parts, typed: &str, page: &mut Page) -> Result<(), Failure> {
    let kennel = parts.kennel()?;
    let found = find(&kennel, typed)?;
    // The beginning of a name is enough for everything else. Here, the same command given twice would
    // remove `Shop` first and `Shop API` afterwards.
    let typed = one_line(typed).to_lowercase();
    if found.id.as_str() != typed && found.name.to_lowercase() != typed {
        return Err(FindError::Unknown { typed, suggestion: Some(found.name) }.into());
    }
    let project = kennel.remove(&found.id)?;
    let place = folder(&project.dir, &parts.paths.home);
    page.line(format!("Removed {}. Its folder {place} was not touched", one_line(&project.name)));
    Ok(())
}

/// `kennel import`
pub fn import(parts: &Parts, page: &mut Page) -> Result<(), Failure> {
    let (files, home) = (&parts.paths.portman, &parts.paths.home);
    let places: Vec<String> = files.iter().map(|file| folder(file, home)).collect();
    let Some(names) = import::portman_names(files)? else {
        let problem = format!("There are no names from pup-portman at {}", places.join(" or "));
        return Err(Failure::new(Exit::Failed, problem));
    };
    // The first one that exists was read.
    let file = files.iter().find(|file| file.exists()).map(|file| folder(file, home)).unwrap_or_default();
    let what = match parts.store.add_port_names(&names)? {
        0 => "No new port names".to_owned(),
        1 => "1 new port name".to_owned(),
        new => format!("{new} new port names"),
    };
    page.line(format!("{what} from {file}"));
    Ok(())
}

/// The folder as Linux knows it. The processes of a project report this one, not a link to it.
fn real_folder(typed: PathBuf) -> Result<PathBuf, Failure> {
    match fs::canonicalize(&typed) {
        Ok(real) if real.is_dir() => Ok(real),
        _ => Err(StoreError::from(DraftProblem::NoFolder(typed)).into()),
    }
}

/// Without a guess, only a person knows the command.
fn ask_for_command(name: &str) -> Result<String, Failure> {
    let missing =
        || Failure::from(StoreError::from(DraftProblem::NoCommand)).with_next("Give it with --command");
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(missing());
    }
    let _ = write!(io::stderr(), "Which command starts {}? ", one_line(name));
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line).map_err(|_| missing())?;
    if line.trim().is_empty() { Err(missing()) } else { Ok(line.trim().to_owned()) }
}

/// What is saved about a project now.
fn describe(project: &Project, home: &Path, page: &mut Page) {
    let mut table = Table::indented(2);
    let mut row = |what: &str, value: String| {
        table.row([text(what, Tone::Quiet), text(value, Tone::Plain)]);
    };
    row("Folder", folder(&project.dir, home));
    row("Command", one_line(&project.command));
    row("Port", project.port.map_or_else(|| "none".to_owned(), |port| port.to_string()));
    if let Some(minutes) = project.auto_sleep_minutes {
        let time = std::time::Duration::from_secs(u64::from(minutes.get()) * 60);
        row("Sleeps", format!("after {} without visitors", duration(time)));
    }
    table.write(page);
}
