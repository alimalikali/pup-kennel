use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

use tempfile::TempDir;

use super::*;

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
