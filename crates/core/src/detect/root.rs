use std::path::{Path, PathBuf};

/// A folder with one of these is the root of a project.
const MARKERS: [&str; 21] = [
    "package.json",
    ".git",
    "Cargo.toml",
    "go.mod",
    "pyproject.toml",
    "requirements.txt",
    "manage.py",
    "composer.json",
    "Gemfile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "mix.exs",
    "deno.json",
    "deno.jsonc",
    "pubspec.yaml",
    "compose.yaml",
    "compose.yml",
    "docker-compose.yml",
    "docker-compose.yaml",
    "Makefile",
];

/// The project folder that `dir` belongs to: the nearest folder at or above it that looks like the
/// root of a project, but never `home` itself or anything above it. `None` when there is none.
///
/// Folders of tools, such as `node_modules` and `~/.cache`, are not projects.
pub fn project_root(dir: &Path, home: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .map_while(|folder| Some((folder, folder.strip_prefix(home).ok()?)))
        .filter(|(_, below_home)| !below_home.as_os_str().is_empty() && !belongs_to_a_tool(below_home))
        .find(|(folder, _)| MARKERS.iter().any(|name| folder.join(name).exists()))
        .map(|(folder, _)| folder.to_owned())
}

/// Whether a folder is inside a hidden folder or among installed packages.
fn belongs_to_a_tool(below_home: &Path) -> bool {
    let mut belongs = false;
    for name in below_home.iter().map(|name| name.to_string_lossy()) {
        match &*name {
            // AI tools work on copies of a project, in places such as `.claude/worktrees/fix-login`.
            "worktrees" | ".worktrees" => belongs = false,
            "node_modules" | "snap" => belongs = true,
            name if name.starts_with('.') => belongs = true,
            _ => {}
        }
    }
    belongs
}
