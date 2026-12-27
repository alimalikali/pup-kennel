# Pup Kennel

See what your Linux laptop is running, and start, sleep and stop your projects in one click.

![The window with sample projects, their ports and buttons, and dev servers that were left running](docs/window.png)

- **Projects.** Save a folder, a command and a port once. Kennel reads them from `package.json` and similar files, so
  most of the time you only press Save. After that, Start, Open, Sleep, Restart and Stop are one click each, and an
  open row shows what the project prints.
- **Ports.** See which project or app holds each port. Type `3000` and press Enter to close it. When a port is taken,
  one button stops whoever holds it and starts yours.
- **Laptop.** One sentence says what matters now, such as "Memory is getting full: Chrome holds 6.3 of your 16 GB."
  Below it are processor, memory, disk, network, temperature and battery, and who uses the memory.
- **Sleep.** A sleeping project uses no processor time and keeps its port. It wakes when you open its page.
- **Leftovers.** Kennel finds dev servers that nobody uses any more, for example because a coding agent or a closed
  terminal left them running, and stops them in one click.
- **It learns.** Start a project in a terminal, and Kennel offers to save it with everything filled in.

Closing the window stops nothing, because systemd runs your projects. Kennel needs no root and no account, makes no
network calls and collects nothing.

## Install

You need Linux Mint 21, Ubuntu 22.04 or anything newer that is based on them, on a 64-bit Intel or AMD processor. With
the finished package, or one that you [built yourself](#build-it-yourself):

```bash
sudo apt install ./pup-kennel_0.1.0_amd64.deb
```

Open **Pup Kennel** from the menu, or type `kennel` in a terminal. `kennel doctor` checks whether your laptop has
everything that Kennel needs.

`sudo apt remove pup-kennel` removes it. Your saved projects stay in `~/.config/pup-kennel/projects.toml`, a text file
that you can also edit by hand.

## In a terminal

The `kennel` command does everything that the window does.

```console
$ kennel add ~/Dev/ledgerly      # fills in the name, the command and the port
$ kennel start ledgerly          # waits until it listens
$ kennel stop 3000               # closes a port, whoever holds it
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
| Memory of the window | 30 MB | 25 to 28 MB |
| Processor while it is open | 1% of one core | 0.3 to 0.5% |
| Looking at everything again, with 400 processes | 3 ms | 1 to 1.7 ms |
| Waking a project by a visit | 150 ms | 20 to 54 ms |
| Force stop, until the port is free | 100 ms | 5 to 36 ms |

Measured on a virtual machine with 4 cores and no graphics card. Two moments take longer. The first opening after you
log in can take half a second, because the window waits for the desktop's own settings service to start. And a visit in
the first quarter of a second after you put a project to sleep can take 0.3 seconds.

`tests/speed/run.sh` checks the first four limits, also on GitHub for every change, with more room for the slower
machines there.

## Build it yourself

```bash
sudo apt install build-essential libfontconfig-dev python3-venv
cargo test --workspace       # Rust from https://rustup.rs
packaging/build-deb.sh       # writes dist/pup-kennel_0.1.0_amd64.deb
```

| | |
| --- | --- |
| `tests/e2e/run.sh` | Tries the finished `kennel` command with real servers and systemd |
| `tests/vm/run.sh` | Runs a script, such as the one above, in a fresh Ubuntu 22.04, 24.04 or 26.04 |
| `tests/speed/run.sh` | Measures the finished window |
| `packaging/try-install.sh` | Installs and removes the package in a fresh Ubuntu |

[docs/DESIGN.md](docs/DESIGN.md) explains how the parts fit together and why they work the way they do.

## Licence

[MIT](LICENSE). The window is made with [Slint](https://slint.dev), under its royalty-free licence.
