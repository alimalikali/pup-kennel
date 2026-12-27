//! The form that adds a project or changes one.

use std::{
    num::NonZeroU16,
    path::{Path, PathBuf},
};

use kennel_core::{Draft, Port, Project, ProjectId, Stray, detect::Suggestion, store::DraftProblem, words};

use super::state::Effect;
use crate::{
    messages::{Outcome, Request, Task},
    present::entries,
    ui::{Field, FormView},
};

/// Minutes without visitors that can be chosen.
const SLEEP_AFTER: [u16; 4] = [15, 30, 60, 120];
/// More commands than this are found faster by typing.
const MOST_COMMANDS: usize = 8;

/// What somebody is filling in.
#[derive(Debug, Default)]
pub struct Form {
    home: PathBuf,
    title: String,
    /// The project it changes. `None` for a new one.
    changes: Option<ProjectId>,
    /// Whether that project runs, so that a change has to wait.
    runs: bool,
    /// The folder as it is written in the form, and what that means.
    folder: String,
    dir: PathBuf,
    name: String,
    command: String,
    port: String,
    sleep_after: Option<NonZeroU16>,
    /// The minutes to choose from.
    choices: Vec<NonZeroU16>,
    /// Lines that somebody filled in, which a suggestion leaves alone.
    filled_in: Vec<Field>,
    /// Commands the folder offers.
    commands: Vec<String>,
    folder_note: &'static str,
    /// What is wrong, and with which line.
    problem: Option<(Option<Field>, String)>,
    asks_to_remove: bool,
    /// What it asked for and is waiting for.
    waits_for: Option<Task>,
    cursor: Field,
    cursor_moves: i32,
}

impl Form {
    /// An empty form.
    pub fn empty(home: &Path) -> Self {
        Self {
            home: home.to_owned(),
            title: "Add a project".to_owned(),
            choices: SLEEP_AFTER.into_iter().filter_map(NonZeroU16::new).collect(),
            ..Self::default()
        }
    }

    /// The form for a dev server that runs outside Kennel, with everything filled in.
    pub fn for_server(stray: &Stray, home: &Path) -> Self {
        Self {
            title: "Save as project".to_owned(),
            folder: entries::folder(&stray.dir, home),
            dir: stray.dir.clone(),
            name: words::one_line(&stray.name),
            command: words::one_line(&stray.command),
            port: stray.ports.first().map(Port::to_string).unwrap_or_default(),
            filled_in: vec![Field::Name, Field::Command, Field::Port],
            cursor: Field::Name,
            ..Self::empty(home)
        }
    }

    /// The form for a saved project.
    pub fn for_project(project: &Project, runs: bool, home: &Path) -> Self {
        let mut form = Self {
            title: format!("Edit {}", words::one_line(&project.name)),
            changes: Some(project.id.clone()),
            runs,
            folder: entries::folder(&project.dir, home),
            dir: project.dir.clone(),
            name: project.name.clone(),
            command: project.command.clone(),
            port: project.port.as_ref().map(Port::to_string).unwrap_or_default(),
            sleep_after: project.auto_sleep_minutes,
            filled_in: vec![Field::Name, Field::Command, Field::Port],
            cursor: Field::Name,
            ..Self::empty(home)
        };
        if let Some(minutes) = project.auto_sleep_minutes
            && !form.choices.contains(&minutes)
        {
            form.choices.push(minutes);
            form.choices.sort_unstable();
        }
        form
    }

    /// Somebody typed in a line.
    pub fn type_in(&mut self, field: Field, text: &str) -> Vec<Effect> {
        match field {
            Field::Folder => {
                text.clone_into(&mut self.folder);
                self.dir = self.meaning_of(text);
                self.folder_note = "";
            }
            Field::Name => text.clone_into(&mut self.name),
            Field::Command => text.clone_into(&mut self.command),
            Field::Port => text.clone_into(&mut self.port),
        }
        // An emptied line can be filled by a suggestion again.
        self.filled_in.retain(|other| *other != field);
        if !text.trim().is_empty() {
            self.filled_in.push(field);
        }
        if self.problem.as_ref().is_some_and(|(about, _)| about.is_none_or(|about| about == field)) {
            self.problem = None;
        }
        Vec::new()
    }

    /// The folder that somebody means with this text.
    fn meaning_of(&self, text: &str) -> PathBuf {
        let text = text.trim();
        match text.strip_prefix('~') {
            Some("") => self.home.clone(),
            Some(rest) if rest.starts_with('/') => self.home.join(rest.trim_start_matches('/')),
            _ => PathBuf::from(text),
        }
    }

    /// Ask what the folder says about itself.
    pub fn look_into_folder(&mut self) -> Vec<Effect> {
        if self.dir.is_absolute() {
            vec![Effect::Ask(Request::Suggest(self.dir.clone()))]
        } else {
            Vec::new()
        }
    }

    /// Somebody picked a folder in the desktop's dialog.
    pub fn picked(&mut self, dir: PathBuf) -> Vec<Effect> {
        let folder = entries::folder(&dir, &self.home);
        self.type_in(Field::Folder, &folder);
        self.dir = dir;
        self.move_cursor(Field::Name);
        self.look_into_folder()
    }

    /// There is no dialog, so the path has to be typed.
    pub fn has_no_dialog(&mut self) -> Vec<Effect> {
        self.folder_note = "This desktop has no folder dialog. Type or paste the path";
        self.move_cursor(Field::Folder);
        Vec::new()
    }

    /// What the folder says about itself. Lines that somebody filled in stay as they are.
    pub fn suggested(&mut self, dir: &Path, suggestion: Suggestion) {
        if dir != self.dir {
            return;
        }
        let Suggestion { draft, other_commands } = suggestion;
        let is_free = |field: Field| !self.filled_in.contains(&field);
        if is_free(Field::Name) {
            self.name = words::one_line(&draft.name);
        }
        if is_free(Field::Command) {
            self.command = words::one_line(&draft.command);
        }
        if is_free(Field::Port) {
            self.port = draft.port.as_ref().map(Port::to_string).unwrap_or_default();
        }
        let commands = std::iter::once(draft.command).chain(other_commands);
        self.commands = commands.map(|command| words::one_line(&command)).filter(|c| !c.is_empty()).collect();
    }

    /// Commands to pick from, without the one that is there already.
    pub fn commands(&self) -> Vec<String> {
        let others = self.commands.iter().filter(|command| **command != self.command.trim());
        others.take(MOST_COMMANDS).cloned().collect()
    }

    /// The names of the choices for sleeping. The first one is never.
    pub fn sleep_choices(&self) -> Vec<String> {
        let name = |minutes: &NonZeroU16| match minutes.get() {
            60.. if minutes.get().is_multiple_of(60) => format!("{} h", minutes.get() / 60),
            minutes => format!("{minutes} min"),
        };
        std::iter::once("Never".to_owned()).chain(self.choices.iter().map(name)).collect()
    }

    pub fn choose_sleep(&mut self, index: usize) -> Vec<Effect> {
        self.sleep_after = index.checked_sub(1).and_then(|index| self.choices.get(index)).copied();
        Vec::new()
    }

    /// Somebody wants to save it.
    pub fn save(&mut self) -> Vec<Effect> {
        if self.waits_for.is_some() {
            return Vec::new();
        }
        self.asks_to_remove = false;
        if self.folder.trim().is_empty() {
            self.refuse(Some(Field::Folder), "Choose the folder of the project".to_owned());
            return Vec::new();
        }
        let port = match self.port.trim() {
            "" => None,
            text => match text.parse::<Port>() {
                Ok(port) => Some(port),
                Err(error) => {
                    self.refuse(Some(Field::Port), error.to_string());
                    return Vec::new();
                }
            },
        };
        let project = self.project(port);
        let draft = Draft {
            auto_sleep_minutes: project.auto_sleep_minutes.filter(|_| project.can_sleep()),
            ..Draft::from(project)
        };
        self.wait_for(match &self.changes {
            Some(id) => Task::Update(id.clone(), draft),
            None => Task::Add(draft),
        })
    }

    /// The project as it would be saved now.
    fn project(&self, port: Option<Port>) -> Project {
        Project {
            id: self.changes.clone().unwrap_or_else(|| ProjectId::from_name(&self.name)),
            name: self.name.trim().to_owned(),
            dir: self.dir.clone(),
            command: self.command.trim().to_owned(),
            port,
            auto_sleep_minutes: self.sleep_after,
        }
    }

    /// Somebody wants to remove the project. The first time it only asks whether that is meant.
    pub fn remove(&mut self) -> Vec<Effect> {
        match &self.changes {
            Some(id) if self.asks_to_remove && self.waits_for.is_none() => {
                let task = Task::Remove(id.clone());
                self.wait_for(task)
            }
            _ => {
                self.asks_to_remove = true;
                Vec::new()
            }
        }
    }

    /// Somebody thought better of removing it.
    pub fn keep(&mut self) -> Vec<Effect> {
        self.asks_to_remove = false;
        Vec::new()
    }

    fn wait_for(&mut self, task: Task) -> Vec<Effect> {
        self.problem = None;
        self.waits_for = Some(task.clone());
        vec![Effect::Ask(Request::Do(task))]
    }

    pub fn is_waiting_for(&self, task: &Task) -> bool {
        self.waits_for.as_ref() == Some(task)
    }

    /// What it waited for has ended. Returns whether the form is done.
    pub fn ended(&mut self, task: &Task, outcome: &Outcome) -> bool {
        self.waits_for = None;
        let Outcome::Failed { message, .. } = outcome else { return true };
        let field = match task {
            Task::Add(draft) | Task::Update(_, draft) => field_of(message, draft),
            _ => None,
        };
        self.asks_to_remove = false;
        self.refuse(field, message.clone());
        false
    }

    fn refuse(&mut self, field: Option<Field>, why: String) {
        self.problem = Some((field, why));
        if let Some(field) = field {
            self.move_cursor(field);
        }
    }

    fn move_cursor(&mut self, field: Field) {
        self.cursor = field;
        self.cursor_moves += 1;
    }

    /// What is written in a line.
    pub fn text(&self, field: Field) -> &str {
        match field {
            Field::Folder => &self.folder,
            Field::Name => &self.name,
            Field::Command => &self.command,
            Field::Port => &self.port,
        }
    }

    pub fn view(&self) -> FormView {
        let problem = |field: Option<Field>| match &self.problem {
            Some((about, text)) if *about == field => text.as_str().into(),
            _ => "".into(),
        };
        let chosen = self.choices.iter().position(|minutes| Some(*minutes) == self.sleep_after);
        let can_sleep = self.project(None).can_sleep();
        FormView {
            open: true,
            title: self.title.as_str().into(),
            tag: self.port.trim().parse().map_or_else(|_| "–".into(), |port: Port| port.to_string().into()),
            folder_note: self.folder_note.into(),
            folder_problem: problem(Some(Field::Folder)),
            name_problem: problem(Some(Field::Name)),
            command_problem: problem(Some(Field::Command)),
            port_problem: problem(Some(Field::Port)),
            problem: problem(None),
            sleep: chosen.and_then(|index| i32::try_from(index + 1).ok()).unwrap_or_default(),
            no_sleep: if can_sleep {
                ""
            } else {
                "Containers can't sleep, because they run outside of Kennel"
            }
            .into(),
            note: if self.runs { "Counts from the next start" } else { "" }.into(),
            can_remove: self.changes.is_some(),
            asks_to_remove: self.asks_to_remove,
            busy: self.waits_for.is_some(),
            cursor: self.cursor,
            cursor_moves: self.cursor_moves,
        }
    }
}

/// The line that a refusal is about.
fn field_of(message: &str, draft: &Draft) -> Option<Field> {
    let is = |problem: DraftProblem| message == problem.to_string();
    let detached = DraftProblem::Detached(String::new()).to_string();
    let detached = detached.split_once(',').map_or(detached.as_str(), |(_, reason)| reason);
    if is(DraftProblem::NoName)
        || is(DraftProblem::LongName)
        || is(DraftProblem::NameTaken(draft.name.clone()))
    {
        Some(Field::Name)
    } else if is(DraftProblem::NoCommand)
        || is(DraftProblem::BrokenCommand)
        || is(DraftProblem::Background)
        || message.ends_with(detached)
    {
        Some(Field::Command)
    } else if is(DraftProblem::NoFolder(draft.dir.clone())) {
        Some(Field::Folder)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use kennel_core::testing::{HOME, demo_overview, port, project};

    use super::*;

    fn dir(name: &str) -> PathBuf {
        Path::new(HOME).join("Dev").join(name)
    }

    fn suggestion(name: &str) -> Suggestion {
        Suggestion {
            draft: Draft {
                name: name.into(),
                dir: dir(name),
                command: "npm run dev".into(),
                port: Some(port(3000)),
                auto_sleep_minutes: None,
            },
            other_commands: vec!["npm start".into(), "npm run storybook".into()],
        }
    }

    fn texts(form: &Form) -> [&str; 4] {
        [Field::Folder, Field::Name, Field::Command, Field::Port].map(|field| form.text(field))
    }

    fn failed(message: &str) -> Outcome {
        Outcome::Failed { message: message.into(), last_lines: Vec::new(), offer: None }
    }

    #[test]
    fn a_picked_folder_fills_the_form() {
        let mut form = Form::empty(Path::new(HOME));
        assert_eq!(form.picked(dir("recipes")), [Effect::Ask(Request::Suggest(dir("recipes")))]);
        form.suggested(&dir("recipes"), suggestion("recipes"));
        assert_eq!(texts(&form), ["~/Dev/recipes", "recipes", "npm run dev", "3000"]);
        assert_eq!(form.commands(), ["npm start", "npm run storybook"]);
        assert_eq!(form.view().cursor, Field::Name);

        let draft = suggestion("recipes").draft;
        assert_eq!(form.save(), [Effect::Ask(Request::Do(Task::Add(draft.clone())))]);
        assert_eq!(form.save(), [], "it is saved once");
        assert!(form.view().busy && form.is_waiting_for(&Task::Add(draft.clone())));
        assert!(form.ended(&Task::Add(draft), &Outcome::Done(None)));
    }

    #[test]
    fn a_suggestion_leaves_alone_what_somebody_typed() {
        let mut form = Form::empty(Path::new(HOME));
        form.type_in(Field::Name, "My recipes");
        form.type_in(Field::Port, "4000");
        form.type_in(Field::Port, "");
        form.type_in(Field::Folder, "~/Dev/recipes");
        assert_eq!(form.look_into_folder(), [Effect::Ask(Request::Suggest(dir("recipes")))]);
        form.suggested(&dir("other"), suggestion("other"));
        assert_eq!(texts(&form), ["~/Dev/recipes", "My recipes", "", ""], "an answer for another folder");
        form.suggested(&dir("recipes"), suggestion("recipes"));
        assert_eq!(texts(&form), ["~/Dev/recipes", "My recipes", "npm run dev", "3000"]);
    }

    #[test]
    fn a_picked_command_makes_room_for_the_one_before() {
        let mut form = Form::empty(Path::new(HOME));
        form.picked(dir("recipes"));
        form.suggested(&dir("recipes"), suggestion("recipes"));
        form.type_in(Field::Command, "npm start");
        assert_eq!(form.commands(), ["npm run dev", "npm run storybook"]);
    }

    #[test]
    fn understands_paths_as_people_write_them() {
        let mut form = Form::empty(Path::new(HOME));
        assert_eq!(form.meaning_of(" ~/Dev/a "), dir("a"));
        assert_eq!(form.meaning_of("~"), Path::new(HOME));
        assert_eq!(form.meaning_of("/srv/a"), Path::new("/srv/a"));
        assert_eq!(form.meaning_of("~other/a"), Path::new("~other/a"));
        assert_eq!(form.look_into_folder(), [], "nothing is typed yet");
    }

    #[test]
    fn says_what_is_wrong_next_to_the_line() {
        let mut form = Form::empty(Path::new(HOME));
        assert_eq!(form.save(), []);
        assert_eq!(form.view().folder_problem, "Choose the folder of the project");
        form.type_in(Field::Folder, "~/Dev/recipes");
        assert_eq!(form.view().folder_problem, "");

        form.type_in(Field::Port, "70000");
        assert_eq!(form.save(), []);
        assert_eq!(form.view().port_problem, "A port is a number between 1 and 65535");
        assert_eq!(form.view().cursor, Field::Port);
        form.type_in(Field::Port, "");

        form.type_in(Field::Name, "Ledgerly");
        for (problem, field) in [
            (DraftProblem::NoName, Some(Field::Name)),
            (DraftProblem::LongName, Some(Field::Name)),
            (DraftProblem::NameTaken("Ledgerly".into()), Some(Field::Name)),
            (DraftProblem::NoCommand, Some(Field::Command)),
            (DraftProblem::BrokenCommand, Some(Field::Command)),
            (DraftProblem::Background, Some(Field::Command)),
            (DraftProblem::Detached("--detach".into()), Some(Field::Command)),
            (DraftProblem::NoFolder(dir("recipes")), Some(Field::Folder)),
        ] {
            let [Effect::Ask(Request::Do(task))] = &form.save()[..] else { panic!("{problem}") };
            assert!(!form.ended(task, &failed(&problem.to_string())));
            assert_eq!(form.problem, Some((field, problem.to_string())));
        }
        let [Effect::Ask(Request::Do(task))] = &form.save()[..] else { panic!() };
        form.ended(task, &failed("The disk is full"));
        assert_eq!(form.view().problem, "The disk is full");
    }

    #[test]
    fn saves_a_dev_server_with_everything_filled_in() {
        let stray = &demo_overview().strays[0];
        let mut form = Form::for_server(stray, Path::new(HOME));
        form.suggested(&stray.dir, suggestion("other"));
        assert_eq!(texts(&form), ["~/Dev/debate-lab", "debate-lab", "npm run dev", "3001"]);
        assert_eq!(form.view().title, "Save as project");
        assert!(!form.view().can_remove);
    }

    #[test]
    fn changes_a_project_and_asks_before_it_removes_one() {
        let project = Project { auto_sleep_minutes: NonZeroU16::new(45), ..project("Ledgerly", "x", 3000) };
        let mut form = Form::for_project(&project, true, Path::new(HOME));
        assert_eq!(form.view().title, "Edit Ledgerly");
        assert_eq!(form.view().note, "Counts from the next start");
        assert_eq!(form.sleep_choices(), ["Never", "15 min", "30 min", "45 min", "1 h", "2 h"]);
        assert_eq!(form.view().sleep, 3);
        form.choose_sleep(5);
        form.type_in(Field::Name, " Books ");
        let draft = Draft {
            name: "Books".into(),
            auto_sleep_minutes: NonZeroU16::new(120),
            ..project.clone().into()
        };
        assert_eq!(form.save(), [Effect::Ask(Request::Do(Task::Update(project.id.clone(), draft.clone())))]);
        form.ended(&Task::Update(project.id.clone(), draft), &failed("No"));

        assert_eq!(form.remove(), []);
        assert!(form.view().asks_to_remove);
        form.keep();
        assert_eq!(form.remove(), []);
        assert_eq!(form.remove(), [Effect::Ask(Request::Do(Task::Remove(project.id.clone())))]);
        assert_eq!(form.remove(), [], "it is removed once");
        assert!(!form.ended(&Task::Remove(project.id), &failed("\"Ledgerly\" still runs")));
        assert_eq!(form.view().problem, "\"Ledgerly\" still runs");
        assert!(!form.view().asks_to_remove);
    }

    #[test]
    fn containers_are_never_put_to_sleep() {
        let mut form = Form::empty(Path::new(HOME));
        form.type_in(Field::Folder, "/srv/shop");
        form.choose_sleep(1);
        assert_eq!(form.view().no_sleep, "");
        form.type_in(Field::Command, "docker compose up");
        assert_eq!(form.view().no_sleep, "Containers can't sleep, because they run outside of Kennel");
        let [Effect::Ask(Request::Do(Task::Add(draft)))] = &form.save()[..] else { panic!() };
        assert_eq!(draft.auto_sleep_minutes, None);
    }

    #[test]
    fn keeps_a_folder_whose_name_can_not_be_written() {
        let odd = Path::new(HOME).join("Dev/a\nb");
        let mut form = Form::empty(Path::new(HOME));
        assert_eq!(form.picked(odd.clone()), [Effect::Ask(Request::Suggest(odd))]);
        assert_eq!(form.text(Field::Folder), "~/Dev/a b");
    }
}
