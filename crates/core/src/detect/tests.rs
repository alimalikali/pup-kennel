use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

use tempfile::TempDir;

use super::*;
use crate::Port;

/// A pretend home folder with these files in it.
fn home(files: &[(&str, &str)]) -> TempDir {
    let home = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = home.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    home
}

/// The root of a folder in the pretend home, without the home.
fn root(home: &TempDir, dir: &str) -> Option<String> {
    let root = project_root(&home.path().join(dir), home.path())?;
    Some(root.strip_prefix(home.path()).unwrap().to_str().unwrap().to_owned())
}

#[test]
fn the_nearest_folder_with_a_project_file_is_the_root() {
    let home = home(&[
        ("Dev/shop/.git/HEAD", ""),
        ("Dev/shop/web/package.json", "{}"),
        ("Dev/shop/web/src/pages/index.tsx", ""),
        ("Dev/shop/docs/guide/a.md", ""),
        ("Dev/notes/a.txt", ""),
        ("package.json", "{}"),
    ]);
    assert_eq!(root(&home, "Dev/shop/web/src/pages").as_deref(), Some("Dev/shop/web"));
    assert_eq!(root(&home, "Dev/shop/web").as_deref(), Some("Dev/shop/web"));
    assert_eq!(root(&home, "Dev/shop/docs/guide").as_deref(), Some("Dev/shop"));
    assert_eq!(
        root(&home, "Dev/shop/web/gone/deeper").as_deref(),
        Some("Dev/shop/web"),
        "a folder that is gone"
    );
    assert_eq!(root(&home, "Dev/notes"), None, "the home folder itself is never a project");
    assert_eq!(root(&home, ""), None);
    assert_eq!(project_root(Path::new("/"), home.path()), None);
    assert_eq!(project_root(home.path(), &home.path().join("Dev")), None);
}

#[test]
fn every_kind_of_project_file_marks_a_root() {
    for name in [
        "package.json Cargo.toml go.mod pyproject.toml requirements.txt manage.py composer.json Gemfile",
        "pom.xml build.gradle build.gradle.kts mix.exs deno.json deno.jsonc pubspec.yaml compose.yaml",
        "compose.yml docker-compose.yml docker-compose.yaml Makefile .git",
    ]
    .iter()
    .flat_map(|names| names.split(' '))
    {
        let file = format!("x/{name}");
        assert_eq!(root(&home(&[(file.as_str(), "")]), "x").as_deref(), Some("x"), "{name}");
    }
}

#[test]
fn folders_of_tools_are_not_projects() {
    let home = home(&[
        ("shop/package.json", "{}"),
        ("shop/node_modules/vite/package.json", "{}"),
        ("shop/.next/standalone/package.json", "{}"),
        ("shop/.claude/worktrees/fix-login/package.json", "{}"),
        ("shop/.claude/worktrees/fix-login/node_modules/vite/package.json", "{}"),
        (".nvm/versions/node/v24/lib/node_modules/npm/package.json", "{}"),
        (".local/share/tool/package.json", "{}"),
        (".cache/tool/package.json", "{}"),
        (".cursor/worktrees/shop/a1/package.json", "{}"),
    ]);
    assert_eq!(root(&home, "shop/node_modules/vite").as_deref(), Some("shop"));
    assert_eq!(root(&home, "shop/.next/standalone").as_deref(), Some("shop"));
    assert_eq!(root(&home, ".nvm/versions/node/v24/lib/node_modules/npm"), None);
    assert_eq!(root(&home, ".local/share/tool"), None);
    assert_eq!(root(&home, ".cache/tool"), None);
    let copy = "shop/.claude/worktrees/fix-login";
    assert_eq!(root(&home, copy).as_deref(), Some(copy), "a copy of the project that an AI tool works on");
    assert_eq!(root(&home, &format!("{copy}/node_modules/vite")).as_deref(), Some(copy));
    assert_eq!(root(&home, ".cursor/worktrees/shop/a1").as_deref(), Some(".cursor/worktrees/shop/a1"));
}

#[test]
fn the_name_comes_from_the_project_files() {
    for (file, text, name) in [
        ("package.json", r#"{"name": "ledgerly"}"#, "ledgerly"),
        ("package.json", r#"{"name": "@acme/ledgerly"}"#, "ledgerly"),
        ("package.json", "\u{feff}{\"name\": \"ledgerly\"}", "ledgerly"),
        ("Cargo.toml", "[package]\nname = \"kennel\"", "kennel"),
        ("pyproject.toml", "[project]\nname = \"payroll\"", "payroll"),
        ("package.json", "{\"name\": \"a\\u001b[31mb\\nc\"}", "a [31mb c"),
        // Nothing useful in the file, so the folder's name counts.
        ("package.json", r#"{"name": "my-app"}"#, "folder"),
        ("package.json", r#"{"name": "vite_react_shadcn_ts"}"#, "folder"),
        ("package.json", r#"{"name": "@acme/web"}"#, "folder"),
        ("package.json", r#"{"name": 5}"#, "folder"),
        ("package.json", r#"{"name": "  "}"#, "folder"),
        ("package.json", r#"{"name": "led"#, "folder"),
        ("package.json", "[]", "folder"),
        ("Cargo.toml", "[workspace]", "folder"),
        ("Cargo.toml", "name = ", "folder"),
    ] {
        let home = home(&[(&format!("Dev/folder/{file}"), text)]);
        assert_eq!(project_name(&home.path().join("Dev/folder")), name, "{file}: {text}");
    }
}

#[test]
fn a_part_of_a_project_gets_the_name_of_the_whole_before_it() {
    let home = home(&[
        ("ledgerly/server/package.json", r#"{"name": "server"}"#),
        ("ledgerly/apps/web/package.json", "{}"),
        ("ledgerly/api/package.json", r#"{"name": "ledgerly-api"}"#),
    ]);
    assert_eq!(project_name(&home.path().join("ledgerly/server")), "ledgerly server");
    assert_eq!(project_name(&home.path().join("ledgerly/apps/web")), "ledgerly web");
    assert_eq!(project_name(&home.path().join("ledgerly/api")), "ledgerly-api");
    assert_eq!(project_name(&std::env::home_dir().unwrap().join("server")), "server");
}

#[test]
fn every_folder_has_a_short_name() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    assert_eq!(project_name(Path::new("/")), "project");
    assert_eq!(project_name(Path::new("/x/کام کی ایپ")), "کام کی ایپ");
    assert_eq!(project_name(Path::new("/x/a\u{1b}[2J\nb")), "a [2J b");
    assert_eq!(project_name(&Path::new("/x").join(OsStr::from_bytes(b"caf\xe9"))), "caf\u{fffd}");
    assert_eq!(project_name(&Path::new("/x").join("é".repeat(100))).chars().count(), 60);
}

#[test]
fn files_that_cannot_be_used_are_skipped() {
    let big = format!(r#"{{"name": "big", "x": "{}"}}"#, "x".repeat(5 << 20));
    let home = home(&[("big/package.json", &big), ("folder/package.json/a", ""), ("pipe/a", "")]);
    assert_eq!(project_name(&home.path().join("big")), "big");
    fs::rename(home.path().join("big"), home.path().join("huge")).unwrap();
    assert_eq!(project_name(&home.path().join("huge")), "huge");
    assert_eq!(project_name(&home.path().join("folder")), "folder");
    // Opening a pipe would wait for ever.
    let pipe = home.path().join("pipe/package.json");
    assert!(Command::new("mkfifo").arg(pipe).status().unwrap().success());
    assert_eq!(project_name(&home.path().join("pipe")), "pipe");
}

#[test]
fn a_folder_without_permission_is_no_trouble() {
    let home = home(&[("shut/package.json", r#"{"name": "inside"}"#)]);
    let shut = home.path().join("shut");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
    // The all-powerful user of a container may still look inside.
    let expected = if fs::read_dir(&shut).is_ok() { "inside" } else { "shut" };
    assert_eq!(project_name(&shut), expected);
    project_root(&shut, home.path());
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o700)).unwrap();
}

/// The port of a command in the folder `x` of a pretend home with these files.
fn port_in(files: &[(&str, &str)], command: &str) -> Option<u16> {
    let home = home(files);
    port_of(command, &home.path().join("x")).map(Port::get)
}

fn scripts(list: &[(&str, &str)]) -> String {
    let scripts: serde_json::Map<_, _> =
        list.iter().map(|(name, command)| ((*name).to_owned(), (*command).into())).collect();
    serde_json::json!({ "scripts": scripts }).to_string()
}

#[test]
fn a_port_in_the_command_counts_first() {
    for (command, port) in [
        ("next dev --port 4000", 4000),
        ("next dev --port=4000", 4000),
        ("next dev -p 4000", 4000),
        ("next dev -p4000", 4000),
        ("next dev -p \"4000\"", 4000),
        ("next dev -p ${PORT:-4000}", 4000),
        ("PORT=4000 npm start", 4000),
        ("cross-env NODE_ENV=dev PORT='4000' react-scripts start", 4000),
        ("cd api && gunicorn -b 0.0.0.0:8001 main:app", 8001),
        ("go run . --listen=:8001", 8001),
        ("php -S localhost:8001 -t public", 8001),
        ("python manage.py runserver 8001", 8001),
        ("python manage.py runserver 0.0.0.0:8001", 8001),
        ("python manage.py runserver 0:8001", 8001),
        ("python manage.py runserver [::]:8001", 8001),
        ("python3 -m http.server 9000", 9000),
        ("streamlit run app.py --server.port 8600", 8600),
        ("docker run --rm -p 8080:80 nginx", 8080),
        ("docker run -dp 127.0.0.1:8080:80 nginx", 8080),
        ("sh -c 'cd web; vite --port 4000'", 4000),
    ] {
        assert_eq!(port_in(&[], command), Some(port), "{command}");
    }
}

#[test]
fn numbers_that_are_no_port_are_left_alone() {
    for command in [
        "",
        "node server.js",
        "node --port",
        "node server.js --port abc",
        "node server.js --port 0",
        "node server.js --port 99999",
        "node server.js --workers 4",
        "node --inspect=127.0.0.1:9229 server.js",
        "npx browser-sync start --proxy localhost:4000",
        "DATABASE_URL=postgres://localhost:5432/x node server.js",
        "cargo run -p server",
        "npm run missing",
    ] {
        assert_eq!(port_in(&[], command), None, "{command}");
    }
}

#[test]
fn known_tools_have_a_usual_port() {
    for (command, port) in [
        ("next dev --turbopack", 3000),
        ("next", 3000),
        ("nuxt dev", 3000),
        ("react-scripts start", 3000),
        ("nest start --watch", 3000),
        ("bin/rails server", 3000),
        ("bundle exec rails s", 3000),
        ("remix dev", 3000),
        ("docusaurus start", 3000),
        ("vite", 5173),
        ("vite dev --host 0.0.0.0", 5173),
        ("npx vite@latest", 5173),
        ("./node_modules/.bin/vite", 5173),
        ("remix vite:dev", 5173),
        ("vite preview", 4173),
        ("vite build && vite preview", 4173),
        ("astro dev", 4321),
        ("ng serve", 4200),
        ("vue-cli-service serve", 8080),
        ("webpack-dev-server --hot", 8080),
        ("webpack serve", 8080),
        ("npx @11ty/eleventy --serve", 8080),
        ("gatsby develop", 8000),
        ("python manage.py runserver", 8000),
        (".venv/bin/python manage.py runserver", 8000),
        ("uvicorn main:app --reload", 8000),
        ("python -m uvicorn main:app", 8000),
        ("fastapi dev main.py", 8000),
        ("php artisan serve", 8000),
        ("python3 -m http.server", 8000),
        ("flask run", 5000),
        ("python -m flask --app main run --debug", 5000),
        ("expo start", 8081),
        ("storybook dev", 6006),
        ("hugo server -D", 1313),
        ("bundle exec jekyll serve", 4000),
        ("iex -S mix phx.server", 4000),
        ("wrangler dev", 8787),
        ("parcel src/index.html", 1234),
        ("concurrently 'node api.js' 'vite --host'", 5173),
        ("dotenv -e .env.local -- next dev", 3000),
    ] {
        assert_eq!(port_in(&[], command), Some(port), "{command}");
    }
    for command in ["next build", "vite build", "ng test", "hugo", "webpack", "gatsby build", "eleventy"] {
        assert_eq!(port_in(&[], command), None, "{command} does not serve anything");
    }
}

#[test]
fn scripts_are_followed() {
    let package = scripts(&[
        ("dev", "next dev -p 4000"),
        ("start", "npm run dev"),
        ("web", "cd web && npm run dev"),
        ("both", "concurrently \"npm run api\" \"npm:web\""),
        ("all", "run-p api dev:*"),
        ("dev:site", "astro dev"),
        ("api", "node api.js"),
        ("serve", "vue-cli-service serve"),
        ("loop", "npm run loop"),
        ("one", "npm run two"),
        ("two", "npm run three"),
        ("three", "npm run four"),
        ("four", "vite"),
    ]);
    let web = scripts(&[("dev", "vite --port 4100")]);
    let files = [("x/package.json", package.as_str()), ("x/web/package.json", web.as_str())];
    for (command, port) in [
        ("npm run dev", Some(4000)),
        ("npm start", Some(4000)),
        ("pnpm dev", Some(4000)),
        ("yarn dev", Some(4000)),
        ("yarn run dev", Some(4000)),
        ("bun run dev", Some(4000)),
        ("npm run dev -- --port 4001", Some(4001)),
        ("npm run web", Some(4100)),
        ("npm --prefix web run dev", Some(4100)),
        ("npm run dev --prefix web", Some(4100)),
        ("cd web && npm run dev", Some(4100)),
        ("npm run both", Some(4100)),
        ("npm run all", Some(4321)),
        ("npm run serve", Some(8080)),
        ("yarn vite", Some(5173)),
        ("npm run two", Some(5173)),
        ("npm run one", None),
        ("npm run loop", None),
    ] {
        assert_eq!(port_in(&files, command), port, "{command}");
    }
}

#[test]
fn a_port_in_the_environment_file_counts_for_tools_that_read_it() {
    let env = "# PORT=1\nSECRET=x\nEXPORT=2\nexport PORT = \"4000\" # web\nPORT=5000\n";
    for command in ["node server.js", "nodemon", "react-scripts start", "nest start", "cargo run"] {
        assert_eq!(port_in(&[("x/.env", env)], command), Some(4000), "{command}");
    }
    let files = [("x/.env", env), ("x/.env.development", "A=1"), ("x/.env.local", "PORT=4001")];
    assert_eq!(port_in(&files, "node server.js"), Some(4001));
    // Next.js and Vite take no port from there. It belongs to another program of the project.
    assert_eq!(port_in(&files, "next dev"), Some(3000));
    assert_eq!(port_in(&files, "vite"), Some(5173));
    assert_eq!(port_in(&[("x/.env", "PORT=none")], "node server.js"), None);
}

#[test]
fn a_port_in_the_settings_of_the_tool_counts() {
    let vite = "export default defineConfig({
        // server: { port: 1 },
        base: 'http://localhost//x', myserver: { port: 2 },
        server: { proxy: { '/api': { port: 3 } }, port: 4000, /* port: 5 */ },
        preview: { port: 4001 }
    })";
    for (files, command, port) in [
        ([("x/vite.config.ts", vite)], "vite", 4000),
        ([("x/vite.config.ts", vite)], "vite preview", 4001),
        ([("x/vite.config.ts", vite)], "next dev", 3000),
        ([("x/vite.config.mjs", "server: {\n port: 4000\n}")], "vite", 4000),
        ([("x/vite.config.js", "server: { port: Number(env.PORT) || 4000 }")], "vite", 5173),
        ([("x/vite.config.js", "server: { port: 40")], "vite", 5173),
        ([("x/nuxt.config.ts", "devServer: { port: 4000 }")], "nuxt dev", 4000),
        ([("x/astro.config.mjs", "server: { port: 4000 }")], "astro dev", 4000),
        ([("x/vue.config.js", "devServer: { port: 4000 }")], "vue-cli-service serve", 4000),
        (
            [(
                "x/angular.json",
                r#"{"projects": {"web": {"architect": {"serve": {"options": {"port": 4000}}}}}}"#,
            )],
            "ng serve",
            4000,
        ),
        ([("x/angular.json", r#"{"projects": {"web": {}}}"#)], "ng serve", 4200),
    ] {
        assert_eq!(port_in(&files, command), Some(port), "{command} with {files:?}");
    }
}

#[test]
fn a_compose_file_says_which_port_it_opens() {
    for (text, port) in [
        ("services:\n  web:\n    ports:\n      - \"8080:80\"\n", Some(8080)),
        ("services:\n  web:\n    ports:\n    - 127.0.0.1:8080:80 # web\n    - 9090:90\n", Some(8080)),
        ("services:\n  web:\n    ports:\n      - target: 80\n        published: \"8080\"\n", Some(8080)),
        ("services:\n  web:\n    ports: [\"8080:80/tcp\", \"81:81\"]\n", Some(8080)),
        ("services:\n  web:\n    ports:\n      - \"${WEB_PORT:-8080}:80\"\n", Some(8080)),
        ("services:\n  web:\n    ports:\n      - \"3000\"\n      - \"8080-8090:80-90\"\n", Some(8080)),
        ("services:\n  web:\n    ports:\n      - \"53:53/udp\"\n      - \"8080:80\"\n", Some(8080)),
        // The database is not what people open.
        (
            "services:\n  db:\n    ports:\n      - 5433:5432\n  web:\n    ports:\n      - 8080:80\n",
            Some(8080),
        ),
        ("services:\n  db:\n    ports:\n      - 5433:5432\n", Some(5433)),
        ("services:\n  web:\n    volumes:\n      - 80:80\n    expose:\n      - \"3000\"\n", None),
        ("services:\n  web:\n    ports:\n      - \"${WEB_PORT}:80\"\n", None),
        ("ports:", None),
        ("", None),
    ] {
        assert_eq!(port_in(&[("x/compose.yaml", text)], "docker compose up"), port, "{text}");
    }
    let web = "services:\n  web:\n    ports:\n      - 8080:80\n";
    assert_eq!(port_in(&[("x/docker-compose.yml", web)], "docker-compose up --build"), Some(8080));
    assert_eq!(port_in(&[("x/dev.yml", web)], "docker compose -f dev.yml up"), Some(8080));
    assert_eq!(port_in(&[("x/compose.yaml", web)], "docker compose up -d && vite"), Some(5173));
    assert_eq!(port_in(&[("x/compose.yaml", web)], "docker compose up -d && node server.js"), None);
    assert_eq!(port_in(&[("x/compose.yaml", web)], "node server.js"), None);
}

/// What Kennel suggests for the folder `x` of a pretend home with these files.
fn suggestion(files: &[(&str, &str)]) -> Suggestion {
    let home = home(files);
    suggest(&home.path().join("x"))
}

#[test]
fn a_suggestion_is_complete() {
    let package =
        r#"{"name": "@acme/ledgerly", "scripts": {"dev": "next dev -p 4000", "build": "next build"}}"#;
    let home = home(&[("x/package.json", package)]);
    let dir = home.path().join("x");
    let draft = Draft {
        name: "ledgerly".into(),
        dir: dir.clone(),
        command: "npm run dev".into(),
        port: Port::try_from(4000).ok(),
        auto_sleep_minutes: None,
    };
    assert_eq!(suggest(&dir), Suggestion { draft, other_commands: Vec::new() });
}

#[test]
fn a_folder_that_says_nothing_gets_only_a_name() {
    for files in [&[("x/notes.txt", "")][..], &[("x/package.json", "{broken")], &[("y/a", "")]] {
        let suggestion = suggestion(files);
        assert_eq!(suggestion.draft.name, "x");
        assert_eq!((suggestion.draft.command.as_str(), suggestion.draft.port), ("", None));
        assert_eq!(suggestion.other_commands, Vec::<String>::new());
    }
}

#[test]
fn scripts_come_in_a_useful_order() {
    let package = scripts(&[
        ("build", "vite build"),
        ("preview", "vite preview"),
        ("start", "node server.js"),
        ("dev", "vite"),
        ("start:dev", "vite --mode dev"),
        ("storybook", "storybook dev -p 6006"),
        ("everything", "run-p start storybook"),
        ("test", "vitest"),
        ("bad; rm -rf ~", "vite"),
        ("-g", "vite"),
    ]);
    let suggestion = suggestion(&[("x/package.json", &package)]);
    assert_eq!(suggestion.draft.command, "npm run dev");
    assert_eq!(
        suggestion.other_commands,
        ["npm run start:dev", "npm run start", "npm run preview", "npm run everything", "npm run storybook"]
    );
}

#[test]
fn the_package_manager_is_the_one_the_project_uses() {
    let package = scripts(&[("dev", "vite"), ("server", "nodemon api.js")]);
    let with_field = r#"{"packageManager": "pnpm@10.1.0+sha512.abc", "scripts": {"dev": "vite"}}"#;
    for (files, command) in [
        (vec![], "npm run dev"),
        (vec![("x/package-lock.json", "")], "npm run dev"),
        (vec![("x/pnpm-lock.yaml", "")], "pnpm dev"),
        (vec![("x/yarn.lock", "")], "yarn dev"),
        (vec![("x/bun.lock", "")], "bun run dev"),
        (vec![("x/bun.lockb", "")], "bun run dev"),
        (vec![("x/package.json", with_field), ("x/yarn.lock", "")], "pnpm dev"),
        // A part of a bigger project, whose lock file is further up.
        (vec![("pnpm-lock.yaml", ""), (".git/HEAD", "")], "pnpm dev"),
        (vec![("package.json", with_field), (".git/HEAD", "")], "pnpm dev"),
        (vec![("pnpm-lock.yaml", ""), ("x/.git/HEAD", "")], "npm run dev"),
    ] {
        let mut all = vec![("x/package.json", package.as_str())];
        all.extend(&files);
        assert_eq!(suggestion(&all).draft.command, command, "{files:?}");
    }
    // `pnpm server` is a command of pnpm itself, so other names need `run`.
    let pnpm = suggestion(&[("x/package.json", &package), ("x/pnpm-lock.yaml", "")]);
    assert_eq!(pnpm.other_commands, ["pnpm run server"]);
}

#[test]
fn every_kind_of_project_gets_its_command() {
    let compose = "services:\n  web:\n    ports:\n      - 8080:80\n";
    for (files, command, port) in [
        (vec![("compose.yaml", compose)], "docker compose up", Some(8080)),
        (vec![("manage.py", "")], "python3 manage.py runserver", Some(8000)),
        (
            vec![("manage.py", ""), (".venv/bin/python", "")],
            ".venv/bin/python manage.py runserver",
            Some(8000),
        ),
        (vec![("manage.py", ""), ("venv/bin/python", "")], "venv/bin/python manage.py runserver", Some(8000)),
        (
            vec![("requirements.txt", "# api\nfastapi[standard]>=0.1 # web\n"), ("main.py", "")],
            "python3 -m uvicorn main:app --reload",
            Some(8000),
        ),
        (
            vec![
                ("pyproject.toml", "[project]\ndependencies = [\"uvicorn\", \"FastAPI>=0.1\"]"),
                ("app.py", ""),
            ],
            "python3 -m uvicorn app:app --reload",
            Some(8000),
        ),
        (
            vec![("pyproject.toml", "[tool.poetry.dependencies]\nflask = \"^3\""), ("app.py", "")],
            "python3 -m flask --app app run --debug",
            Some(5000),
        ),
        (vec![("requirements.txt", "flask-login\n"), ("app.py", "")], "", None),
        (vec![("requirements.txt", "flask\n")], "", None),
        (
            vec![("artisan", ""), ("package.json", r#"{"scripts": {"dev": "vite"}}"#)],
            "php artisan serve",
            Some(8000),
        ),
        (vec![("bin/rails", ""), ("config.ru", "")], "bin/rails server", Some(3000)),
        (vec![("config.ru", "")], "bundle exec rackup", Some(9292)),
        (vec![("mix.exs", "{:phoenix, \"~> 1.8\"}")], "mix phx.server", Some(4000)),
        (vec![("mix.exs", "{:plug, \"~> 1.8\"}")], "", None),
        (vec![("deno.jsonc", "{\"tasks\": {\"dev\": \"vite\"}} // tasks")], "deno task dev", Some(5173)),
        (vec![("Cargo.toml", "[package]\nname = \"a\""), ("src/main.rs", "")], "cargo run", None),
        (vec![("Cargo.toml", "[package]\nname = \"a\"\n[[bin]]\nname = \"b\"")], "cargo run", None),
        (vec![("Cargo.toml", "[package]\nname = \"a\""), ("src/lib.rs", "")], "", None),
        (vec![("Cargo.toml", "[workspace]"), ("src/main.rs", "")], "", None),
        (vec![("go.mod", ""), ("main.go", ""), (".env", "PORT=8090")], "go run .", Some(8090)),
        (vec![("go.mod", "")], "", None),
        (vec![("hugo.toml", "")], "hugo server", Some(1313)),
        (vec![("_config.yml", "")], "bundle exec jekyll serve", Some(4000)),
        (vec![("Makefile", "dev := 1\nbuild:\n\tx\nrun: build\n\t./x")], "make run", None),
        (vec![("Makefile", ".PHONY: dev\ndev: build\n")], "make dev", None),
        (vec![("Makefile", "all:\n\techo dev: run:\n")], "", None),
    ] {
        let paths: Vec<String> = files.iter().map(|(name, _)| format!("x/{name}")).collect();
        let files: Vec<_> =
            paths.iter().map(String::as_str).zip(files.iter().map(|(_, text)| *text)).collect();
        let draft = suggestion(&files).draft;
        assert_eq!((draft.command.as_str(), draft.port.map(Port::get)), (command, port), "{files:?}");
    }
}

#[test]
fn containers_come_first_unless_a_script_starts_the_project() {
    let commands = |package: &str| {
        let Suggestion { draft, other_commands } =
            suggestion(&[("x/compose.yaml", ""), ("x/package.json", package), ("x/hugo.toml", "")]);
        [vec![draft.command], other_commands].concat()
    };
    let (containers, hugo) = ("docker compose up", "hugo server");
    assert_eq!(commands(&scripts(&[("dev", "node a.js")])), ["npm run dev", hugo, containers]);
    assert_eq!(commands(&scripts(&[("start", "ng serve")])), ["npm run start", hugo, containers]);
    assert_eq!(commands(&scripts(&[("start", "node a.js")])), [containers, "npm run start", hugo]);
    assert_eq!(commands("{}"), [containers, hugo]);
}
