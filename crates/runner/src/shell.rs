//! Which shell runs the commands.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use rustix::process::getuid;

/// Shells that take `-l`, `-i` and `-c` and understand `exec`.
const KNOWN: [&str; 6] = ["bash", "zsh", "fish", "sh", "dash", "ksh"];

/// The shell that is always there.
const PLAIN: &str = "/bin/sh";

/// The shell that runs this user's commands.
pub fn of_user() -> PathBuf {
    let users = fs::read("/etc/passwd").unwrap_or_default();
    let variable = env::var_os("SHELL").map(PathBuf::from);
    login_shell(&String::from_utf8_lossy(&users), getuid().as_raw(), variable.as_deref())
}

/// The shell a user logs in with, or `/bin/sh` when Kennel does not know how to talk to that one.
///
/// `users` is the text of `/etc/passwd`. `variable` is the value of `SHELL`, for users that are kept
/// somewhere else, such as on a company's server.
fn login_shell(users: &str, uid: u32, variable: Option<&Path>) -> PathBuf {
    let uid = uid.to_string();
    let line = users.lines().find(|line| line.split(':').nth(2) == Some(&uid));
    let saved = line.and_then(|line| line.split(':').nth(6)).filter(|shell| !shell.is_empty());
    let shell = saved.map(Path::new).or(variable).unwrap_or(Path::new(PLAIN));
    let known = shell.file_name().is_some_and(|name| KNOWN.iter().any(|known| name == *known));
    if known && shell.is_absolute() && shell.is_file() { shell.to_owned() } else { PLAIN.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USERS: &str = "root:x:0:0:root:/root:/bin/bash\n\
        # broken lines follow\n\n::::\nx:y\n\
        ali:x:1000:1000:Ali,,,:/home/ali:/bin/dash\n\
        nu:x:1001:1001::/home/nu:/bin/ls\n\
        gone:x:1002:1002::/home/gone:/opt/removed/bash\n\
        none:x:1003:1003::/home/none:\n";

    #[test]
    fn asks_the_user_database_first() {
        assert_eq!(login_shell(USERS, 1000, Some(Path::new("/bin/bash"))), Path::new("/bin/dash"));
    }

    #[test]
    fn asks_the_variable_for_users_from_elsewhere() {
        assert_eq!(login_shell(USERS, 4242, Some(Path::new("/bin/bash"))), Path::new("/bin/bash"));
        assert_eq!(login_shell(USERS, 1003, Some(Path::new("/bin/bash"))), Path::new("/bin/bash"));
        assert_eq!(login_shell("", 4242, None), Path::new("/bin/sh"));
    }

    #[test]
    fn uses_the_plain_shell_instead_of_an_unknown_or_missing_one() {
        assert_eq!(login_shell(USERS, 1001, Some(Path::new("/bin/bash"))), Path::new("/bin/sh"));
        assert_eq!(login_shell(USERS, 1002, None), Path::new("/bin/sh"));
        assert_eq!(login_shell("", 0, Some(Path::new("bash"))), Path::new("/bin/sh"));
    }
}
