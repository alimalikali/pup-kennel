# Pup Kennel

[![CI](https://github.com/alimalikali/pup-kennel/actions/workflows/ci.yml/badge.svg)](https://github.com/alimalikali/pup-kennel/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/alimalikali/pup-kennel)](https://github.com/alimalikali/pup-kennel/releases/latest)
[![MIT licence](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

See what your Linux laptop is running, and start, sleep and stop your projects in one click.

![The window with sample projects, their ports and buttons, and dev servers that were left running](docs/window.png)

- **Projects.** Save a folder, a command and a port once. Kennel reads them from `package.json` and similar files, so
  most of the time you only press Save. After that, Start, Open, Sleep, Restart and Stop are one click each, and an
  open row shows what the project prints.
- **Ports.** See which project or app holds each port. Type `3000` and press Enter to close it. When a port is taken,
  one button stops whoever holds it and starts yours. Ports that others in your network can open are marked.
- **Apps.** See what every open app uses, and quit it. An app that does not answer can be forced.
- **Laptop.** One sentence says what matters now, such as "Memory is getting full: Chrome holds 6.3 of your 16 GB."
  Below it are live charts of processor, memory, network and disk, then temperature, battery, and who uses the memory.
  When the laptop gets hot or runs short of something, a message tells you, also while the window is hidden in the panel.
- **Startup.** Choose which programs start when you log in.
- **No accidents.** Whatever can lose work or break something asks first, and says what would happen. What belongs to the
  system is never closed: Kennel shows the command instead.
- **Sleep.** A sleeping project uses no processor time and keeps its port. It wakes when you open its page.
- **Leftovers.** Kennel finds dev servers that nobody uses any more, for example because a coding agent or a closed
  terminal left them running, and stops them in one click.
- **It learns.** Start a project in a terminal, and Kennel offers to save it with everything filled in.

| Who holds which port | A question before work can get lost |
| --- | --- |
| ![The page Ports, with a button to close each one](docs/ports.png) | ![The question before Chrome is forced to quit](docs/apps.png) |

Closing the window stops nothing, because systemd runs your projects. Kennel needs no root and no account, makes no
network calls and collects nothing.

## Install

You need Linux Mint 21, Ubuntu 22.04 or anything newer that is based on them, on a 64-bit Intel or AMD processor.

**[Download the newest package](https://github.com/alimalikali/pup-kennel/releases/latest/download/pup-kennel_amd64.deb)**
and open it, or let a [short script](install.sh) download, check and install it:

```bash
curl -fsSL https://raw.githubusercontent.com/alimalikali/pup-kennel/main/install.sh | sh
```

Do the same again to update. Kennel never looks for updates by itself, because it makes no network calls. Or
[build it yourself](#build-it-yourself).

Open **Pup Kennel** from the menu, or type `kennel` in a terminal. `kennel doctor` checks whether your laptop has
everything that Kennel needs.

`sudo apt remove pup-kennel` removes it. Your saved projects stay in `~/.config/pup-kennel/projects.toml`, a text file
that you can also edit by hand.

## In a terminal

The `kennel` command looks after projects, ports and apps as the window does.

```console
$ kennel add ~/Dev/ledgerly      # fills in the name, the command and the port
$ kennel start ledgerly          # waits until it listens
$ kennel stop 3000               # closes a port, whoever holds it
$ kennel quit chrome             # asks an app to quit, without force
$ kennel list
Ledgerly         awake   port 3000  470 MB  for 2 h, npm run dev
Portfolio        asleep  port 5173    3 MB  wakes when you open localhost:5173
PayrollX server  off     port 8080          npm start
```

A project's name can be shortened, as in `kennel start led`. `list`, `ports`, `status` and `leftovers` take `--json`,
and exit codes are stable, so scripts can use it, too. [All commands](docs/CLI.md)

Names saved in [pup-portman](https://github.com/alimalikali/pup-portman) come along with `kennel import`.

## How sleep works

Linux can freeze a group of processes. A frozen dev server gets no processor time, but keeps its port, and after a
minute its memory can move to swap. While something sleeps, a small helper (4 MB) watches for visits and wakes the
project, so your browser waits only a moment longer. The helper ends when nothing sleeps any more.

Automatic sleep is off until you turn it on for a project. The project then falls asleep when nobody was connected to
it for as long as you chose, and it was not working either.

Projects that run in Docker can't sleep, because their containers run outside of Kennel.

## How fast it is

| | Limit | Measured |
| --- | --- | --- |
| Opening the window | 100 ms | 48 to 82 ms on Cinnamon |
| Memory of the window | 30 MB | 25 to 29 MB |
| Processor while it is open | 1% of one core | 0.3 to 0.8% |
| Looking at everything again, with 400 processes | 3 ms | 1 to 3 ms |
| Waking a project by a visit | 150 ms | 20 to 54 ms |
| Force stop, until the port is free | 100 ms | 5 to 36 ms |

Measured on a virtual machine with 4 cores and no graphics card, and on a laptop with 8 cores. Two moments take longer. The first opening after you
log in can take half a second, because the window waits for the desktop's own settings service to start. And a visit in
the first quarter of a second after you put a project to sleep can take 0.3 seconds.

`tests/speed/run.sh` checks the first four limits, also on GitHub for every change, with more room for the slower
machines there.

## Build it yourself

```bash
sudo apt install build-essential libfontconfig-dev python3-venv
cargo test --workspace       # Rust from https://rustup.rs
packaging/build-deb.sh       # writes dist/pup-kennel_0.2.0_amd64.deb
sudo apt install ./dist/pup-kennel_0.2.0_amd64.deb
```

| | |
| --- | --- |
| `tests/e2e/run.sh` | Tries the finished `kennel` command with real servers and systemd |
| `tests/vm/run.sh` | Runs a script, such as the one above, in a fresh Ubuntu 22.04, 24.04 or 26.04 |
| `tests/speed/run.sh` | Measures the finished window |
| `packaging/try-install.sh` | Installs and removes the package in a fresh Ubuntu |

[docs/DESIGN.md](docs/DESIGN.md) explains how the parts fit together and why they work the way they do.

## Take part

Found a bug, or miss something? [Open an issue](https://github.com/alimalikali/pup-kennel/issues/new/choose).
[CONTRIBUTING.md](CONTRIBUTING.md) says how to change the code, [SECURITY.md](SECURITY.md) how to report a security
problem, and [CHANGELOG.md](CHANGELOG.md) what is new.

## Licence

[MIT](LICENSE). The window is made with [Slint](https://slint.dev), under its royalty-free licence.
