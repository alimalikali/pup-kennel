//! Which shell runs the commands.

use std::{env, fs, path::PathBuf};

use rustix::process::getuid;

/// Shells that take `-l`, `-i` and `-c` and understand `exec`.
const KNOWN: [&str; 6] = ["bash", "zsh", "fish", "sh", "dash", "ksh"];

/// The shell that is always there.
const PLAIN: &str = "/bin/sh";

/// The shell that this user chose, whether Kennel knows it or not.
pub fn of_user() -> PathBuf {
    let users = fs::read("/etc/passwd").unwrap_or_default();
    let variable = env::var_os("SHELL").map(PathBuf::from);
    login_shell(&String::from_utf8_lossy(&users), getuid().as_raw(), variable)
}

/// `users` is the text of `/etc/passwd`. `variable` is the value of `SHELL`, for users that are kept
/// somewhere else, such as on a company's server.
fn login_shell(users: &str, uid: u32, variable: Option<PathBuf>) -> PathBuf {
    let uid = uid.to_string();
    let line = users.lines().find(|line| line.split(':').nth(2) == Some(&uid));
    let saved = line.and_then(|line| line.split(':').nth(6)).filter(|shell| !shell.is_empty());
    saved.map(PathBuf::from).or(variable).unwrap_or_else(|| PLAIN.into())
}

/// This shell, or `/bin/sh` when it is missing or Kennel does not know how to talk to it.
pub fn usable(shell: PathBuf) -> PathBuf {
    let known = shell.file_name().is_some_and(|name| KNOWN.iter().any(|known| name == *known));
    if known && shell.is_absolute() && shell.is_file() { shell } else { PLAIN.into() }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const USERS: &str = "root:x:0:0:root:/root:/bin/bash\n\
        # broken lines follow\n\n::::\nx:y\n\
        ali:x:1000:1000:Ali,,,:/home/ali:/bin/dash\n\
        nu:x:1001:1001::/home/nu:/bin/ls\n\
        none:x:1003:1003::/home/none:\n";

    fn chosen(uid: u32, variable: Option<&str>) -> PathBuf {
        login_shell(USERS, uid, variable.map(PathBuf::from))
    }

    #[test]
    fn asks_the_user_database_first() {
        assert_eq!(chosen(1000, Some("/bin/bash")), Path::new("/bin/dash"));
        assert_eq!(chosen(1001, Some("/bin/bash")), Path::new("/bin/ls"));
    }

    #[test]
    fn asks_the_variable_for_users_from_elsewhere() {
        assert_eq!(chosen(4242, Some("/bin/bash")), Path::new("/bin/bash"));
        assert_eq!(chosen(1003, Some("/bin/bash")), Path::new("/bin/bash"));
        assert_eq!(chosen(4242, None), Path::new("/bin/sh"));
    }

    #[test]
    fn uses_the_plain_shell_instead_of_an_unknown_or_missing_one() {
        assert_eq!(usable("/bin/bash".into()), Path::new("/bin/bash"));
        for shell in ["/bin/ls", "/opt/removed/bash", "bash", ""] {
            assert_eq!(usable(shell.into()), Path::new("/bin/sh"), "{shell}");
        }
    }
}
