use super::{
    laptops::{self, LEDGERLY, NODE},
    look,
};
use crate::testing::FakeLinux;

const NPM: &str = "/home/ali/.nvm/versions/node/v22.11.0/lib/node_modules/npm/bin/npm-cli.js";

/// What Kennel shows as the command of a dev server that runs with these arguments in `cwd`.
fn command(exe: &str, args: &[&str], cwd: &str) -> String {
    let linux = FakeLinux::new();
    linux.process(3000, 900, "node").args(args).exe(exe).cwd(cwd);
    linux.listen(3000, 3000);
    look(&linux, &[]).strays.remove(0).command
}

#[test]
fn shows_what_somebody_typed() {
    let vite = "/home/ali/Dev/ledgerly/node_modules/vite/bin/vite.js";
    let next = "/home/ali/Dev/ledgerly/node_modules/.bin/next";
    let global = "/home/ali/.nvm/versions/node/v22.11.0/bin/nodemon";
    for (args, expected) in [
        (vec!["npm run dev"], "npm run dev"),
        (vec!["npm run dev --port 4000 -h"], "npm run dev -- --port 4000 -h"),
        (vec!["npm exec vite --port 4000"], "npx vite --port 4000"),
        (vec!["node", NPM, "run", "dev"], "npm run dev"),
        (vec!["node", "/usr/bin/npm", "start", "--", "-p", "4000"], "npm start -- -p 4000"),
        (vec!["node", "/usr/share/yarn/bin/yarn.js", "dev"], "yarn dev"),
        (vec!["node", "/home/ali/Dev/ledgerly/.yarn/releases/yarn-4.1.0.cjs", "dev"], "yarn dev"),
        (vec!["node", "/usr/lib/node_modules/corepack/dist/pnpm.js", "dev"], "pnpm dev"),
        (vec!["node", "/usr/lib/node_modules/pnpm/bin/pnpm.cjs", "-r", "dev"], "pnpm -r dev"),
        (vec!["node", next, "dev"], "npx next dev"),
        (vec!["node", vite, "--host"], "npx vite --host"),
        (vec!["node", "--inspect", next, "dev"], "node --inspect node_modules/.bin/next dev"),
        (vec!["node", global, "server.js"], "nodemon server.js"),
        (vec![NODE, "/home/ali/Dev/ledgerly/server.js"], "node server.js"),
        (vec!["node", "a b.js", "--filter=a&b", ""], "node 'a b.js' '--filter=a&b' ''"),
        (vec!["next-server (v15.1.0)"], "next-server (v15.1.0)"),
    ] {
        assert_eq!(command(NODE, &args, LEDGERLY), expected, "{args:?}");
    }
}

#[test]
fn python_programs_start_from_their_environment() {
    let python = "/usr/bin/python3.12";
    for (args, expected) in [
        (vec!["/usr/bin/python3", "manage.py", "runserver"], "python3 manage.py runserver"),
        (vec!["/home/ali/Dev/ledgerly/.venv/bin/python3", "app.py"], "./.venv/bin/python3 app.py"),
        (
            vec![
                "/home/ali/Dev/ledgerly/.venv/bin/python3",
                "/home/ali/Dev/ledgerly/.venv/bin/uvicorn",
                "main:app",
                "--reload",
            ],
            "./.venv/bin/uvicorn main:app --reload",
        ),
        (vec!["/x/venv/bin/python3", "/x/venv/bin/flask", "run"], "/x/venv/bin/flask run"),
        (vec!["/usr/bin/python3", "/home/ali/.local/bin/jupyter-lab"], "jupyter-lab"),
        (vec!["python3", "-m", "http.server", "3000"], "python3 -m http.server 3000"),
    ] {
        assert_eq!(command(python, &args, LEDGERLY), expected, "{args:?}");
    }
}

#[test]
fn a_command_from_a_folder_below_says_so() {
    let below = "/home/ali/Dev/ledgerly/my api";
    assert_eq!(command(NODE, &["node", "server.js"], below), "cd 'my api' && node server.js");
    let program = "/home/ali/Dev/ledgerly/my api/serve";
    assert_eq!(command(program, &[program], below), "cd 'my api' && ./serve", "a path is not a title");
}

#[test]
fn npm_runs_scripts_of_other_folders_without_saying_so() {
    for (text, folder, expected) in [
        ("vite", "/home/ali/Dev/ledgerly/web", "cd web && npm run dev"),
        ("cd web && vite", "/home/ali/Dev/ledgerly/web", "npm run dev"),
        ("vite", LEDGERLY, "npm run dev"),
    ] {
        let linux = FakeLinux::new();
        linux.process(3000, 900, "npm run dev").args(&["npm run dev"]).exe(NODE).cwd(LEDGERLY);
        laptops::script(&linux, 3001, 3000, text, folder);
        linux.process(3002, 3001, "node").args(&["node", "vite.js"]).exe(NODE).cwd(folder);
        linux.listen(3002, 5173);
        assert_eq!(look(&linux, &[]).strays.remove(0).command, expected, "{text} in {folder}");
    }
}

#[test]
fn a_shell_around_a_command_is_not_shown() {
    for (text, expected) in [
        ("next dev", "next dev"),
        ("PORT=4000 next dev", "PORT=4000 next dev"),
        ("npm run build && next start", "npx next start"),
        ("(npm run build; next start) > log 2>&1", "npx next start"),
    ] {
        let linux = FakeLinux::new();
        let bin = "/home/ali/Dev/ledgerly/node_modules/.bin/next";
        let args = ["/bin/bash", "-o", "pipefail", "-c", text];
        linux.process(3000, 900, "bash").args(&args).exe("/usr/bin/bash").cwd(LEDGERLY);
        linux.process(3001, 3000, "node").args(&["node", bin, "start"]).exe(NODE).cwd(LEDGERLY);
        linux.listen(3001, 3000);
        let stray = look(&linux, &[]).strays.remove(0);
        assert_eq!((stray.key.pid, stray.command.as_str()), (3000, expected), "{text}");
    }
}

#[test]
fn shells_are_told_apart_by_what_they_do() {
    for (args, is_part) in [
        (vec!["bash", "-lc", "npm start"], true),
        (vec!["bash", "-c", "-l", "npm start"], true),
        (vec!["bash", "--noprofile", "-eo", "pipefail", "./dev.sh"], true),
        (vec!["fish", "--command", "npm start"], true),
        (vec!["zsh", "./dev.sh"], true),
        (vec!["-bash"], false),
        (vec!["bash", "--login"], false),
        (vec!["zsh", "-i"], false),
        (vec!["bash", "--init-file", "/usr/share/code/shellIntegration-bash.sh"], false),
        (vec!["fish", "--init-command", "source /x.fish"], false),
        (vec!["bash", "-s"], false),
    ] {
        let linux = FakeLinux::new();
        let name = args[0].trim_start_matches('-').to_owned();
        linux.process(3000, 900, &name).args(&args).cwd(LEDGERLY);
        linux.process(3001, 3000, "node").args(&["node", "server.js"]).exe(NODE).cwd(LEDGERLY);
        linux.listen(3001, 3000);
        let top = look(&linux, &[]).strays[0].key.pid;
        assert_eq!(top, if is_part { 3000 } else { 3001 }, "{args:?}");
    }
}

#[test]
fn an_endless_command_is_cut() {
    let shown = command("/usr/bin/java", &["java", "-cp", &"é".repeat(4000)], LEDGERLY);
    assert_eq!(shown.chars().count(), 300);
    assert!(shown.starts_with("java -cp éé") && shown.ends_with("é…"));
}
