//! Tables of names.
//!
//! The kernel cuts the names of processes after 15 bytes, so a few entries end early.

use std::borrow::Cow;

use crate::Agent;

/// What a program is, if its name alone tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    /// A terminal window, or a program that keeps shells alive without one.
    Terminal,
    /// An editor that can start programs.
    Editor,
    /// An AI coding tool.
    Agent(Agent),
    /// A web browser.
    Browser,
    /// The desktop and its helpers.
    Desktop,
    /// It keeps servers running that somebody gave it, and starts them again when they end.
    Keeper,
    /// It stands between what somebody typed and the server, such as `timeout`.
    Helper,
    /// A helper that starts several servers on purpose.
    Starter,
    /// A shell, which can be all sorts of things.
    Shell,
    /// It runs a script, and only that says what it is.
    Runtime,
}

/// Look a program up, in upper or lower case.
pub fn known(program: &str) -> Option<Known> {
    let program = &*lower(program);
    if is_runtime(program) {
        return Some(Known::Runtime);
    }
    Some(match program {
        "sh" | "bash" | "dash" | "zsh" | "fish" | "ksh" => Known::Shell,
        "npm" | "npx" | "pnpm" | "pnpx" | "yarn" | "bunx" | "corepack" | "turbo" | "nx" | "lerna"
        | "concurrently" | "npm-run-all" | "run-p" | "run-s" | "foreman" | "honcho" | "overmind"
        | "hivemind" => Known::Starter,
        "make" | "cargo" | "cargo-watch" | "watchexec" | "go" | "air" | "just" | "task" | "nodemon"
        | "timeout" | "env" | "nohup" | "dotenv" | "doppler" | "poetry" | "uv" | "pipenv" | "hatch"
        | "mix" | "esbuild" => Known::Helper,
        "claude" => Known::Agent(Agent::ClaudeCode),
        "codex" => Known::Agent(Agent::Codex),
        "gemini" => Known::Agent(Agent::GeminiCli),
        "cursor-agent" => Known::Agent(Agent::Cursor),
        "aider" | "opencode" | "copilot" => Known::Agent(Agent::Other),
        "gnome-terminal-"
        | "gnome-terminal-server"
        | "gnome-terminal"
        | "ptyxis"
        | "ptyxis-agent"
        | "kgx"
        | "konsole"
        | "yakuake"
        | "xfce4-terminal"
        | "mate-terminal"
        | "lxterminal"
        | "qterminal"
        | "deepin-terminal"
        | "tilix"
        | "terminator"
        | "guake"
        | "tilda"
        | "xterm"
        | "urxvt"
        | "rxvt"
        | "st"
        | "kitty"
        | "alacritty"
        | "wezterm-gui"
        | "wezterm-mux-ser"
        | "wezterm-mux-server"
        | "ghostty"
        | "foot"
        | "footclient"
        | "rio"
        | "warp-terminal"
        | "warp"
        | "blackbox"
        | "cool-retro-term"
        | "tabby"
        | "hyper"
        | "terminology"
        | "tmux"
        | "tmux: server"
        | "tmux: client"
        | "screen"
        | "zellij" => Known::Terminal,
        "code" | "code-insiders" | "codium" | "vscodium" | "code-server" | "cursor" | "windsurf" | "zed"
        | "zed-editor" | "idea" | "pycharm" | "webstorm" | "phpstorm" | "goland" | "clion" | "rider"
        | "rubymine" | "rustrover" | "datagrip" | "studio" | "subl" | "sublime_text" | "nvim" | "vim"
        | "vi" | "emacs" | "hx" | "helix" | "nano" | "micro" | "xed" | "gedit" | "gnome-text-edit"
        | "gnome-text-editor" | "kate" => Known::Editor,
        "chrome"
        | "google-chrome"
        | "google-chrome-stable"
        | "chromium"
        | "chromium-browse"
        | "chromium-browser"
        | "brave"
        | "brave-browser"
        | "firefox"
        | "firefox-bin"
        | "firefox-esr"
        | "geckomain"
        | "msedge"
        | "microsoft-edge"
        | "opera"
        | "vivaldi"
        | "vivaldi-bin"
        | "librewolf" => Known::Browser,
        _ if is_desktop(program) => Known::Desktop,
        _ if is_pm2(program) => Known::Keeper,
        _ => return None,
    })
}

/// Whether the program runs code in a language, such as `node`, `python3.12` or `php8.3`.
fn is_runtime(program: &str) -> bool {
    let without_version =
        program.trim_end_matches(|character: char| character.is_ascii_digit() || character == '.');
    matches!(
        without_version,
        "node"
            | "nodejs"
            | "mainthread"
            | "node-mainthread"
            | "bun"
            | "deno"
            | "python"
            | "ruby"
            | "php"
            | "java"
            | "dotnet"
            | "beam.smp"
            | "perl"
    )
}

/// The daemon of `pm2` writes its version into its name: `PM2 v7.1.4: God Daemon`.
fn is_pm2(program: &str) -> bool {
    program.starts_with("pm2 v")
}

/// Whether the program belongs to the desktop itself. Apps are started by it, so they don't count.
fn is_desktop(program: &str) -> bool {
    const FAMILIES: [&str; 34] = [
        "at-spi",
        "budgie-",
        "cinnamon",
        "csd-",
        "dbus-",
        "dconf",
        "evolution-",
        "fcitx",
        "gdm",
        "gnome-keyring",
        "gnome-session",
        "gnome-shell",
        "goa-",
        "gsd-",
        "gvfs",
        "ibus-",
        "kded",
        "ksmserver",
        "kwin",
        "lxqt-",
        "lxsession",
        "mate-",
        "pipewire",
        "plasma",
        "polkit",
        "pulseaudio",
        "startplasma",
        "tracker-",
        "wireplumber",
        "xapp-",
        "xdg-",
        "xfce4-",
        "xfconf",
        "xfwm4",
    ];
    matches!(
        program,
        "systemd"
            | "(sd-pam)"
            | "xorg"
            | "xwayland"
            | "nemo-desktop"
            | "sway"
            | "hyprland"
            | "i3"
            | "openbox"
            | "muffin"
            | "marco"
            | "labwc"
            | "wayfire"
            | "niri"
            | "gjs"
    ) || FAMILIES.iter().any(|family| program.starts_with(family))
}

/// The name that people know an app by. Expects lower case.
pub fn app(program: &str) -> Option<&'static str> {
    Some(match program {
        "chrome" | "google-chrome" | "google-chrome-stable" => "Chrome",
        "chromium" | "chromium-browse" | "chromium-browser" => "Chromium",
        "brave" | "brave-browser" => "Brave",
        "firefox" | "firefox-bin" | "firefox-esr" | "geckomain" => "Firefox",
        "librewolf" => "LibreWolf",
        "msedge" | "microsoft-edge" => "Edge",
        "opera" => "Opera",
        "vivaldi" | "vivaldi-bin" => "Vivaldi",
        "code" | "code-insiders" | "code-server" => "VS Code",
        "codium" | "vscodium" => "VSCodium",
        "cursor" | "cursor-agent" => "Cursor",
        "windsurf" => "Windsurf",
        "zed" | "zed-editor" => "Zed",
        "idea" => "IntelliJ IDEA",
        "pycharm" => "PyCharm",
        "webstorm" => "WebStorm",
        "phpstorm" => "PhpStorm",
        "goland" => "GoLand",
        "clion" => "CLion",
        "rider" => "Rider",
        "rubymine" => "RubyMine",
        "rustrover" => "RustRover",
        "datagrip" => "DataGrip",
        "jetbrains-toolb" | "jetbrains-toolbox" => "JetBrains Toolbox",
        "studio" => "Android Studio",
        "subl" | "sublime_text" => "Sublime Text",
        "nvim" => "Neovim",
        "vim" | "vi" => "Vim",
        "emacs" => "Emacs",
        "hx" | "helix" => "Helix",
        "claude" => "Claude Code",
        "claude-desktop" => "Claude",
        "codex" => "Codex",
        "gemini" => "Gemini CLI",
        "slack" => "Slack",
        "discord" => "Discord",
        "spotify" => "Spotify",
        "telegram-deskto" | "telegram-desktop" | "telegram" => "Telegram",
        "signal-desktop" => "Signal",
        "zoom" => "Zoom",
        "teams" | "teams-for-linux" => "Teams",
        "thunderbird" | "thunderbird-bin" => "Thunderbird",
        "obsidian" => "Obsidian",
        "notion" | "notion-app" => "Notion",
        "postman" => "Postman",
        "insomnia" => "Insomnia",
        "dbeaver" => "DBeaver",
        "figma-linux" => "Figma",
        "vlc" => "VLC",
        "mpv" => "mpv",
        "gimp" => "GIMP",
        "blender" => "Blender",
        "obs" => "OBS",
        "steam" | "steamwebhelper" => "Steam",
        "libreoffice" | "soffice" | "oosplash" => "LibreOffice",
        "nemo" | "nautilus" | "thunar" => "Files",
        "xed" | "gedit" | "gnome-text-edit" | "gnome-text-editor" => "Text Editor",
        "xreader" | "evince" => "Document Viewer",
        "docker" | "dockerd" | "docker-compose" | "containerd-shim" => "Docker",
        "conmon" | "podman" => "Podman",
        "ollama" => "Ollama",
        "dropbox" => "Dropbox",
        "kennel" | "pup-kennel" => "Pup Kennel",
        _ if program.starts_with("qemu") => "Virtual machine",
        _ if is_pm2(program) => "PM2",
        _ => return None,
    })
}

/// The name of a service of the system, by its unit without the ending. Expects lower case.
pub fn service(unit: &str) -> Option<&'static str> {
    Some(match unit {
        "postgresql" | "postgres" => "PostgreSQL",
        "mysql" | "mysqld" => "MySQL",
        "mariadb" | "mariadbd" => "MariaDB",
        "redis" | "redis-server" => "Redis",
        "mongod" | "mongodb" => "MongoDB",
        "rabbitmq-server" => "RabbitMQ",
        "elasticsearch" => "Elasticsearch",
        "memcached" => "Memcached",
        "nginx" => "nginx",
        "apache2" | "httpd" => "Apache",
        "cups" | "cupsd" | "cups-browsed" => "Printing",
        "systemd-resolved" => "Linux DNS",
        "docker" | "dockerd" | "containerd" => "Docker",
        "ssh" | "sshd" => "SSH",
        "smbd" => "File sharing",
        "ollama" => "Ollama",
        _ => return None,
    })
}

/// Whether a service, by its unit without the ending, runs programs that people started by hand. Expects
/// lower case. Desktops run their apps in units called `app-<app>@<number>`.
pub fn is_for_apps(unit: &str) -> bool {
    let (name, instance) = unit.split_once('@').map_or((unit, false), |(name, _)| (name, true));
    (name.starts_with("app-") && instance)
        || ["dbus", "org."].iter().any(|start| name.starts_with(start))
        || name == "code-tunnel"
        || matches!(known(name), Some(Known::Terminal | Known::Editor | Known::Agent(_) | Known::Desktop))
}

/// Whether the laptop would stop working without this service.
pub fn is_vital(unit: &str) -> bool {
    unit.starts_with("systemd-")
        || unit.starts_with("dbus")
        || matches!(
            unit,
            "NetworkManager" | "wpa_supplicant" | "iwd" | "gdm" | "gdm3" | "lightdm" | "sddm" | "polkit"
        )
}

/// Lower case without a copy when it is lower case already, as nearly all names of programs are.
pub fn lower(name: &str) -> Cow<'_, str> {
    if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(name.to_ascii_lowercase())
    } else {
        Cow::Borrowed(name)
    }
}

/// The name of a program without what packagers add to it: `gimp` for `gimp-2.10`, `soffice` for
/// `soffice.bin` and `chrome` for `.chrome-wrapped`.
pub fn bare(program: &str) -> &str {
    let name = program.strip_prefix('.').unwrap_or(program);
    let name =
        ["-wrapped", ".bin", "-bin"].iter().fold(name, |name, end| name.strip_suffix(end).unwrap_or(name));
    let bare = name.trim_end_matches(|character: char| character.is_ascii_digit() || character == '.');
    let version = &name[bare.len()..];
    match bare.strip_suffix(['-', '_']) {
        Some(bare) if !version.is_empty() && !bare.is_empty() => bare,
        None if version.contains('.') && !bare.is_empty() => bare,
        _ if name.is_empty() => program,
        _ => name,
    }
}
