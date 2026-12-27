//! The environment that the user's shell gives to commands.
//!
//! A program started from the desktop does not know what the shell's startup files set up, such as the
//! folder of the Node.js version in use. So Kennel runs the shell once, as a terminal window would,
//! and asks it.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use kennel_core::paths::Paths;

use crate::{kept::Kept, login};

/// Names that never reach a project: what belongs to the shell or the service that ran before it, and
/// the marks that AI coding tools leave, which would make a server look like one of their commands.
pub const REMOVED: [&str; 14] = [
    "_",
    "SHLVL",
    "PWD",
    "OLDPWD",
    "INVOCATION_ID",
    "JOURNAL_STREAM",
    "NOTIFY_SOCKET",
    "MANAGERPID",
    "SYSTEMD_EXEC_PID",
    "CLAUDECODE",
    "CODEX_THREAD_ID",
    "CURSOR_AGENT",
    "GEMINI_CLI",
    "AI_AGENT",
];

/// What the shell gets from this program: who the user is, and how to reach their session. Names that
/// start with `LC_` or `XDG_` belong to it too.
const PASSED_ON: [&str; 8] = [
    "USER",
    "LOGNAME",
    "LANG",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSH_AUTH_SOCK",
];

/// Where programs are when no startup file says more.
const PLAIN_PATH: &str = "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// How long a shell may take to set itself up.
const LIMIT: Duration = Duration::from_secs(5);

/// What a project's command gets.
pub struct Environment {
    /// `NAME=value`.
    pub variables: Vec<String>,
    /// What went wrong, in words for the project's log, when the shell could not be asked.
    pub problem: Option<String>,
}

/// Asks a shell for its environment, and keeps the answers until the user logs out.
pub struct ShellQuestion {
    /// The shell.
    pub shell: PathBuf,
    /// The user's home folder.
    pub home: PathBuf,
    /// Where answers are kept.
    pub kept: PathBuf,
    /// How long the shell may take.
    pub limit: Duration,
}

impl ShellQuestion {
    /// A question for this user's shell.
    pub fn new(shell: PathBuf, paths: &Paths) -> Self {
        Self { shell, home: paths.home.clone(), kept: paths.runtime.join("env"), limit: LIMIT }
    }

    /// The environment for a command in this folder.
    ///
    /// `own` is the environment of this program. Only what describes the user and the session is
    /// passed on from it.
    pub fn ask(&self, dir: &Path, own: impl IntoIterator<Item = (OsString, OsString)>) -> Environment {
        let base = self.base(own);
        let kept = Kept::new(&self.kept, &self.shell, &self.home, dir, &base);
        if let Some(variables) = kept.read() {
            return Environment { variables, problem: None };
        }
        match login::environment(&self.shell, dir, &base, self.limit) {
            Ok(answer) => {
                let variables = usable(answer.split(|byte| *byte == 0));
                // When it can't be kept, the next start asks again.
                let _ = kept.write(&variables);
                Environment { variables, problem: None }
            }
            Err(problem) => Environment { variables: base, problem: Some(problem) },
        }
    }

    /// What the shell starts with.
    fn base(&self, own: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<String> {
        let passed_on = own.into_iter().filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            // The token is for one window of the program that got it.
            let session = name.starts_with("XDG_") && name != "XDG_ACTIVATION_TOKEN";
            let wanted = session || name.starts_with("LC_") || PASSED_ON.contains(&name.as_str());
            wanted.then(|| pair(&name, value))
        });
        let fixed = [pair("HOME", &self.home), pair("SHELL", &self.shell), PLAIN_PATH.into()];
        usable(passed_on.chain(fixed.map(OsString::from)).map(OsString::into_encoded_bytes))
    }
}

fn pair(name: &str, value: impl Into<OsString>) -> OsString {
    let mut variable = OsString::from(format!("{name}="));
    variable.push(value.into());
    variable
}

/// The variables that a project may have. One that systemd does not take would make it refuse the
/// whole start, so names with other characters, values that are not text, and doubles are left out.
fn usable(variables: impl IntoIterator<Item: AsRef<[u8]>>) -> Vec<String> {
    let mut usable = BTreeMap::new();
    for variable in variables {
        let Ok(variable) = std::str::from_utf8(variable.as_ref()) else { continue };
        let Some((name, value)) = variable.split_once('=') else { continue };
        let good = name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            && !name.starts_with(|first: char| first.is_ascii_digit())
            && !name.is_empty();
        if good && !REMOVED.contains(&name) {
            usable.insert(name.to_owned(), value.to_owned());
        }
    }
    usable.into_iter().map(|(name, value)| format!("{name}={value}")).collect()
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, Permissions},
        os::unix::fs::PermissionsExt,
        process::Command,
        time::Instant,
    };

    use super::*;

    /// A home folder, a project folder and a question for one shell.
    struct Desk {
        root: tempfile::TempDir,
        question: ShellQuestion,
    }

    impl Desk {
        /// `None` when the shell is not installed here.
        fn with(shell: &str) -> Option<Self> {
            let shell = Path::new("/usr/bin").join(shell);
            if !shell.exists() {
                println!("skipped, because {} is not installed", shell.display());
                return None;
            }
            let root = tempfile::tempdir().unwrap();
            fs::create_dir_all(root.path().join("home/.config/fish")).unwrap();
            fs::create_dir(root.path().join("shop")).unwrap();
            let question = ShellQuestion {
                shell,
                home: root.path().join("home"),
                kept: root.path().join("run/env"),
                limit: Duration::from_secs(60),
            };
            Some(Self { root, question })
        }

        fn bash(startup: &str) -> Self {
            let desk = Self::with("bash").unwrap();
            desk.write(".bashrc", startup);
            desk
        }

        fn write(&self, file: &str, text: &str) {
            fs::write(self.question.home.join(file), text).unwrap();
        }

        fn read(&self, file: &str) -> String {
            fs::read_to_string(self.question.home.join(file)).unwrap_or_default()
        }

        fn dir(&self) -> PathBuf {
            self.root.path().join("shop")
        }

        fn ask(&self) -> Environment {
            let home = self.question.home.clone().into_os_string();
            let own = [("HOME", home), ("LANG", "C.UTF-8".into()), ("XDG_ACTIVATION_TOKEN", "once".into())];
            let own = own.into_iter().chain([("SECRET", "of kennel".into()), ("CLAUDECODE", "1".into())]);
            self.question.ask(&self.dir(), own.map(|(name, value)| (name.into(), value)))
        }

        /// Ask, and expect an answer from the shell.
        fn answer(&self) -> Vec<String> {
            let environment = self.ask();
            assert_eq!(environment.problem, None);
            environment.variables
        }
    }

    fn value<'v>(variables: &'v [String], name: &str) -> Option<&'v str> {
        variables.iter().find_map(|variable| variable.strip_prefix(name)?.strip_prefix('='))
    }

    /// Sets up what people set up, and prints things on the way.
    const SH_STARTUP: &str = r#"
        echo "Welcome back"; printf 'no line end'
        export FROM_SHELL='a  $HOME "b" %h'
        export LINES_TWO='one
two'
        export PATH="$HOME/bin:$PATH" HERE="$(pwd)" CLAUDECODE=1 INVOCATION_ID=1
        read -r _ _ _ _ _ session _ < /proc/$$/stat
        export OWN_SESSION=$((session == $$))
    "#;
    const FISH_STARTUP: &str = r#"
        echo "Welcome back"; printf 'no line end'
        set -x FROM_SHELL 'a  $HOME "b" %h'
        set -x LINES_TWO 'one
two'
        set -x PATH $HOME/bin $PATH; set -x HERE (pwd); set -x CLAUDECODE 1; set -x INVOCATION_ID 1
        set -x OWN_SESSION (test (string split ' ' < /proc/$fish_pid/stat)[6] = $fish_pid; and echo 1)
    "#;

    #[test]
    fn every_shell_answers_with_what_its_startup_files_set() {
        for (shell, file, startup) in [
            ("bash", ".bashrc", SH_STARTUP),
            ("zsh", ".zshrc", SH_STARTUP),
            ("fish", ".config/fish/config.fish", FISH_STARTUP),
            ("sh", ".profile", SH_STARTUP),
            ("dash", ".profile", SH_STARTUP),
            ("ksh", ".profile", SH_STARTUP),
        ] {
            let Some(desk) = Desk::with(shell) else { continue };
            desk.write(".bash_profile", "case $- in *i*) . ~/.bashrc;; esac");
            desk.write(file, startup);
            let variables = desk.answer();
            assert_eq!(value(&variables, "FROM_SHELL"), Some("a  $HOME \"b\" %h"), "{shell}");
            assert_eq!(value(&variables, "LINES_TWO"), Some("one\ntwo"), "{shell}");
            assert_eq!(value(&variables, "HERE"), desk.dir().to_str(), "{shell}");
            assert_eq!(value(&variables, "OWN_SESSION"), Some("1"), "{shell}");
            assert_eq!(value(&variables, "LANG"), Some("C.UTF-8"), "{shell}");
            assert_eq!(value(&variables, "SHELL"), desk.question.shell.to_str(), "{shell}");
            let path = value(&variables, "PATH").unwrap();
            let home = desk.question.home.to_str().unwrap();
            assert!(
                path.starts_with(&format!("{home}/bin:")) && path.contains("/usr/bin"),
                "{shell}: {path}"
            );
            for name in REMOVED.iter().chain(&["SECRET", "XDG_ACTIVATION_TOKEN"]) {
                assert_eq!(value(&variables, name), None, "{shell}");
            }
        }
    }

    #[test]
    fn bash_reads_bashrc_after_login_files_that_leave_it_out() {
        let desk = Desk::bash("export FROM_BASHRC=1 LAST=bashrc");
        // bash reads only one of these. Each one here goes before the ones that are there already.
        for file in [".profile", ".bash_login", ".bash_profile"] {
            desk.write(file, &format!("export FROM_LOGIN={file} LAST=login"));
            let variables = desk.answer();
            assert_eq!(value(&variables, "FROM_LOGIN"), Some(file));
            assert_eq!(value(&variables, "FROM_BASHRC"), Some("1"), "{file}");
            assert_eq!(value(&variables, "LAST"), Some("bashrc"), "{file}");
        }
    }

    /// The files that Debian and Ubuntu put into a new home folder read each other like this.
    #[test]
    fn bash_does_the_work_of_bashrc_once() {
        let desk = Desk::bash("case $- in *i*) ;; *) return;; esac\necho x >> ~/count\nexport FROM_BASHRC=1");
        desk.write(".profile", "if [ -n \"$BASH_VERSION\" ]; then . ~/.bashrc; fi\nexport FROM_PROFILE=1");
        let variables = desk.answer();
        assert_eq!(value(&variables, "FROM_PROFILE"), Some("1"));
        assert_eq!(value(&variables, "FROM_BASHRC"), Some("1"));
        assert_eq!(desk.read("count").lines().count(), 1);
    }

    #[test]
    fn bash_answers_when_an_interactive_login_goes_on_to_another_shell() {
        for other in ["zsh", "fish"] {
            let desk = Desk::bash("export FROM_BASHRC=1");
            desk.write(".bash_profile", &format!("export FROM_LOGIN=1\ncase $- in *i*) exec {other};; esac"));
            let variables = desk.answer();
            assert_eq!(value(&variables, "FROM_LOGIN"), Some("1"), "{other}");
            assert_eq!(value(&variables, "FROM_BASHRC"), Some("1"), "{other}");
        }
    }

    #[test]
    fn a_home_without_startup_files_is_fine() {
        for shell in ["bash", "zsh", "fish", "sh", "dash", "ksh"] {
            let Some(desk) = Desk::with(shell) else { continue };
            assert_eq!(value(&desk.answer(), "HOME"), desk.question.home.to_str(), "{shell}");
        }
    }

    #[test]
    fn a_trick_that_prints_every_command_does_not_confuse_the_answer() {
        let desk = Desk::bash("trap 'printf \"\\033]0;%s\\007\" \"$BASH_COMMAND\"' DEBUG\nexport A=1");
        let variables = desk.answer();
        assert_eq!(value(&variables, "A"), Some("1"));
        assert_eq!(value(&variables, "HOME"), desk.question.home.to_str());
        assert!(value(&variables, "PATH").is_some() && value(&variables, "SHELL").is_some());
    }

    #[test]
    fn leaves_out_what_systemd_does_not_take() {
        let desk = Desk::bash("export BAD=$'a\\xff' GOOD=1\nnvm() { true; }; export -f nvm");
        let variables = desk.answer();
        assert_eq!(value(&variables, "GOOD"), Some("1"));
        assert!(
            !variables
                .iter()
                .any(|variable| variable.starts_with("BAD") || variable.starts_with("BASH_FUNC"))
        );
    }

    /// The processes whose numbers a startup file wrote down, as far as they still run.
    fn running(desk: &Desk) -> Vec<String> {
        let pids = desk.read("pids");
        assert_ne!(pids, "");
        pids.lines()
            .filter(|pid| {
                let state = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
                !state.is_empty() && !state.contains(") Z ")
            })
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_shell_that_hangs_is_ended_with_everything_it_started() {
        let mut desk = Desk::bash(
            "echo $$ >> ~/pids\nsleep 1000 & echo $! >> ~/pids\n\
             setsid -f sh -c 'echo $$ >> ~/pids; exec sleep 1001'\n\
             setsid sh -c 'echo $$ >> ~/pids; exec sleep 1002'\n",
        );
        desk.question.limit = Duration::from_secs(1);
        let start = Instant::now();
        let environment = desk.ask();
        assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
        assert!(environment.problem.is_some());
        assert_eq!(value(&environment.variables, "HOME"), desk.question.home.to_str());
        assert!(value(&environment.variables, "PATH").is_some());
        assert_eq!(value(&environment.variables, "CLAUDECODE"), None);
        let left = running(&desk);
        // The one that made itself independent, as services do, is the only one that may stay.
        let _ = Command::new("kill").args(&left).status();
        assert!(left.len() <= 1, "{left:?}");
        // The next start asks again.
        desk.write(".bashrc", "export A=1");
        assert_eq!(value(&desk.answer(), "A"), Some("1"));
    }

    #[test]
    fn a_helper_that_keeps_running_does_not_hold_up_the_answer() {
        let desk = Desk::bash("sleep 1000 & echo $! >> ~/pids; export A=1");
        let start = Instant::now();
        let variables = desk.answer();
        assert!(start.elapsed() < Duration::from_secs(30));
        let left = running(&desk);
        let _ = Command::new("kill").args(&left).status();
        assert_eq!(value(&variables, "A"), Some("1"));
        assert_eq!(left.len(), 1, "a helper that the user wants was ended");
    }

    #[test]
    fn a_shell_that_does_not_answer_is_no_reason_to_wait() {
        for startup in ["exit 3", "exec > /dev/null", "exec yes"] {
            let desk = Desk::bash(startup);
            let start = Instant::now();
            assert!(desk.ask().problem.is_some(), "{startup}");
            assert!(start.elapsed() < Duration::from_secs(30), "{startup}");
        }
    }

    #[test]
    fn asks_again_only_when_something_changed() {
        let desk = Desk::bash("echo x >> ~/count\nexport A=$(cat ~/value)");
        let asked = || desk.read("count").lines().count();
        desk.write("value", "one");
        assert_eq!(value(&desk.answer(), "A"), Some("one"));
        desk.write("value", "two");
        assert_eq!(value(&desk.answer(), "A"), Some("one"));
        assert_eq!(asked(), 1);
        fs::write(desk.dir().join(".nvmrc"), "22").unwrap();
        assert_eq!(value(&desk.answer(), "A"), Some("two"));
        assert_eq!(asked(), 2);
        desk.write(".bashrc", "echo x >> ~/count\nexport A=$(cat ~/value)3");
        assert_eq!(value(&desk.answer(), "A"), Some("two3"));
        assert_eq!(value(&desk.answer(), "A"), Some("two3"));
        assert_eq!(asked(), 3);
    }

    #[test]
    fn a_kept_answer_is_private_and_only_trusted_when_it_is() {
        let desk = Desk::bash("echo x >> ~/count\nexport A=1");
        desk.answer();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&desk.question.kept), 0o700);
        let files: Vec<PathBuf> =
            fs::read_dir(&desk.question.kept).unwrap().map(|file| file.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        assert_eq!(mode(&files[0]), 0o600);
        // Somebody else could have written it.
        fs::set_permissions(&files[0], Permissions::from_mode(0o620)).unwrap();
        desk.answer();
        assert_eq!(desk.read("count").lines().count(), 2);
        // A broken file is replaced.
        fs::write(&files[0], "A=2").unwrap();
        assert_eq!(value(&desk.answer(), "A"), Some("1"));
        assert_eq!(desk.read("count").lines().count(), 3);
    }

    #[test]
    fn works_without_a_place_to_keep_answers() {
        let desk = Desk::bash("export A=1");
        fs::write(desk.root.path().join("run"), "a file, not a folder").unwrap();
        assert_eq!(value(&desk.answer(), "A"), Some("1"));
    }
}
