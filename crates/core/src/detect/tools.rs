//! The dev servers that Kennel knows.

use std::path::Path;

use super::settings;
use crate::Port;

/// A program that serves a project while somebody works on it.
pub(super) struct Tool {
    program: &'static str,
    /// The commands of the program that serve something, or [`ALONE`] or [`ANY`].
    commands: &'static [&'static str],
    /// The port when nobody chose another one, or 0 when there is no usual one.
    usual: u16,
    /// Where else than in the command a project can choose another port. The first one counts.
    choices: &'static [Choice],
}

enum Choice {
    /// `PORT=` in an environment file. Next.js and Vite don't look there.
    Environment,
    /// `port` in one part of a settings file, such as `server` in `vite.config.ts`.
    Settings(&'static str, &'static str),
    /// `angular.json`.
    Angular,
}
use Choice::{Angular, Environment, Settings};

/// The program without a command, such as `vite`.
const ALONE: &str = "";
/// The program with anything behind it, such as `uvicorn main:app`.
const ANY: &str = "*";

const VITE: &[Choice] = &[Settings("vite.config", "server")];

const TOOLS: &[Tool] = &[
    tool("next", &[ALONE, "dev", "start"], 3000, &[]),
    tool("vite", &[ALONE, "dev", "serve"], 5173, VITE),
    tool("vite", &["preview"], 4173, &[Settings("vite.config", "preview")]),
    tool("react-router", &["dev"], 5173, VITE),
    tool("remix", &["vite:dev"], 5173, VITE),
    tool("remix", &["dev"], 3000, &[Environment]),
    tool("vitepress", &["dev"], 5173, &[]),
    tool("astro", &["dev", "start", "preview"], 4321, &[Settings("astro.config", "server")]),
    tool("nuxt", NUXT, 3000, &[Environment, Settings("nuxt.config", "devServer")]),
    tool("nuxi", NUXT, 3000, &[Environment, Settings("nuxt.config", "devServer")]),
    tool("vinxi", &["dev", "start"], 3000, &[]),
    tool("react-scripts", &["start"], 3000, &[Environment]),
    tool("craco", &["start"], 3000, &[Environment]),
    tool("ng", &["serve", "s", "dev"], 4200, &[Angular]),
    tool("vue-cli-service", &["serve"], 8080, &[Settings("vue.config", "devServer")]),
    tool("webpack", &["serve", "s"], 8080, &[Settings("webpack.config", "devServer")]),
    tool("webpack-dev-server", &[ANY], 8080, &[Settings("webpack.config", "devServer")]),
    tool("parcel", &[ANY], 1234, &[]),
    tool("gatsby", &["develop"], 8000, &[]),
    tool("docusaurus", &["start", "serve"], 3000, &[]),
    tool("eleventy", &["--serve"], 8080, &[]),
    tool("storybook", &["dev"], 6006, &[]),
    tool("start-storybook", &[ANY], 6006, &[]),
    tool("expo", &["start"], 8081, &[]),
    tool("wrangler", &["dev"], 8787, &[]),
    tool("nest", &["start"], 3000, &[Environment]),
    tool("strapi", &["develop", "dev", "start"], 1337, &[Environment]),
    tool("json-server", &[ANY], 3000, &[]),
    tool("http-server", &[ANY], 8080, &[]),
    tool("live-server", &[ANY], 8080, &[]),
    tool("nodemon", &[ANY], 0, &[Environment]),
    tool("ts-node-dev", &[ANY], 0, &[Environment]),
    tool("tsx", &["watch"], 0, &[Environment]),
    tool("manage.py", &["runserver"], 8000, &[]),
    tool("uvicorn", &[ANY], 8000, &[]),
    tool("gunicorn", &[ANY], 8000, &[]),
    tool("fastapi", &["dev", "run"], 8000, &[]),
    tool("flask", &["run"], 5000, &[]),
    tool("streamlit", &["run"], 8501, &[]),
    tool("http.server", &[ANY], 8000, &[]),
    tool("mkdocs", &["serve"], 8000, &[]),
    tool("artisan", &["serve"], 8000, &[]),
    tool("rails", &["server", "s"], 3000, &[Environment]),
    tool("rackup", &[ANY], 9292, &[]),
    tool("jekyll", &["serve", "server", "s"], 4000, &[]),
    tool("mix", &["phx.server"], 4000, &[]),
    tool("hugo", &["server", "serve"], 1313, &[]),
    tool("trunk", &["serve"], 8080, &[]),
];
const NUXT: &[&str] = &[ALONE, "dev", "start", "preview"];

const fn tool(
    program: &'static str,
    commands: &'static [&'static str],
    usual: u16,
    choices: &'static [Choice],
) -> Tool {
    Tool { program, commands, usual, choices }
}

/// The dev server that a program call starts, if Kennel knows it.
pub(super) fn find(words: &[String]) -> Option<&'static Tool> {
    words.iter().enumerate().find_map(|(place, word)| {
        // `node_modules/.bin/vite`, `vite@latest` and `@11ty/eleventy`.
        let name = word.rsplit('/').next()?;
        let name = name.split('@').next()?;
        let behind = words.get(place + 1..)?;
        TOOLS.iter().find(|tool| tool.program == name && tool.serves(behind))
    })
}

impl Tool {
    fn serves(&self, behind: &[String]) -> bool {
        let can = |command: &str| self.commands.contains(&command);
        match behind.first() {
            Some(word) if !word.starts_with('-') => {
                can(word) || (can(ANY) && !matches!(word.as_str(), "build" | "watch"))
            }
            // Only options. Some programs want them before their command: `flask --app main run`.
            _ => can(ALONE) || can(ANY) || behind.iter().any(|word| can(word)),
        }
    }

    /// The port it takes in this folder when the command does not name one.
    pub(super) fn port(&self, dir: &Path) -> Option<Port> {
        let chosen = self.choices.iter().find_map(|choice| match choice {
            Environment => settings::environment_port(dir),
            Settings(file, part) => settings::script_port(dir, file, part),
            Angular => settings::angular_port(dir),
        });
        chosen.or_else(|| Port::try_from(self.usual).ok())
    }
}
