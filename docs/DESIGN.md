# Pup Kennel: design

Pup Kennel is a small Linux app that shows what a laptop is running, and starts, sleeps and stops a
developer's projects in one click. This file holds the decisions behind the code. When the code and this
file disagree, one of them has a bug.

## Promises

| Promise | Limit |
| --- | --- |
| The window opens at once, with real content | under 100 ms |
| It stays small | under 30 MB of memory |
| Looking at everything again is cheap | under 3 ms for a full refresh |
| It is quiet while open | under 1% of one core |
| A sleeping project wakes on a visit | under 150 ms |
| Forced stop frees the port | under 100 ms |
| No root, ever | Kennel shows the `sudo` command instead of asking for a password |
| No network calls, no telemetry | nothing leaves the laptop |
| Closing the app stops nothing | systemd runs the projects, not the window |

`tests/speed/run.sh` measures the first four with the finished window, also in CI.

## Parts

```text
crates/core     nouns, rules, saved projects, use cases. Knows nothing about Linux APIs
crates/probe    reads processes, ports and laptop numbers from the kernel      (implements core's Probe, VisitSensor)
crates/runner   starts, freezes, wakes and stops projects through systemd      (implements core's Supervisor, Terminator)
crates/cli      the `kennel` command, and `kennel watch`, the wake-up service
crates/app      the Slint window
```

Dependencies point to `core`. `probe` and `runner` do not know each other. `cli` and `app` put the parts
together and hold no rules of their own, so both behave the same.

There is no daemon. A project is a systemd user service. The only background process of Kennel is
`kennel watch`, and it exists only while a project sleeps or waits for automatic sleep.

No crate contains `unsafe` code of its own. System calls go through `rustix`.

## Running a project

**Unit.** `kennel-<id>.service` in `app-pupkennel.slice`, created as a transient unit over D-Bus. So its cgroup
folder is `/sys/fs/cgroup/user.slice/user-<uid>.slice/user@<uid>.service/app.slice/app-pupkennel.slice/kennel-<id>.service`.

**Command.** The user's own shell runs it, as `$SHELL -c '<command>'`, so it means the same as in a terminal.
Aliases do not work, because the shell is not interactive. systemd must hand the command over as it is. It would
replace `$NAME`, so Kennel doubles every `$`, which systemd turns back into one. `%` needs nothing: systemd
leaves it alone in a unit that comes over D-Bus. (`ExecStartEx` with `no-env-expand` would be the direct way for
`$`, but systemd 249 can't read that back from its own files after `daemon-reload` and then loses the project.)

**Environment.** Node version managers live in the interactive startup files of the shell, and a program
started from the menu never sees those. So Kennel asks the user's shell once, in the project's folder, for its
environment, as an interactive login shell. bash would skip `.bashrc` then, which every terminal window reads. So
bash is a login shell first and becomes an interactive one that is no login shell, as after logging in and opening
a terminal window. Kennel keeps the answer in `$XDG_RUNTIME_DIR/pup-kennel/env/` (mode 0600, memory only, gone at
logout). The answer is thrown away when a startup file or a version file such as `.nvmrc` changes. If the shell
does not answer within 5 seconds, the project starts with the session's environment and its log says so. Marks
of AI tools and of Kennel itself never reach a project.

**Input.** A pipe that never ends. With `/dev/null`, Create React App, esbuild and Tailwind stop at once,
because they take the end of input as a goodbye.

**Output.** Appended to `~/.local/state/pup-kennel/logs/<id>.log`. Each start writes a line
`== Started 2026-12-27 05:48:12: npm run dev`. The file is cut to its last 1 MB when it is over 10 MB: at a
start, and once a minute by the watcher and by the window. Folders are 0700 and files 0600, because logs may hold
secrets.

**Port.** The saved port is what the project normally uses. Kennel does not pass it on. Before a start, Kennel
checks who holds that port, because many dev servers quietly take the next free one.

**Stop.** SIGTERM to every process of the unit, SIGKILL after 5 seconds, or after 20 seconds for containers.
Stopping the whole cgroup matters: killing only the process on the port left 4 of 5 processes of an
`npm run dev` behind. "Force stop" sends SIGKILL at once.

Containers run outside the unit and go on when the program that started them is forced to end. So a `docker` or
`docker compose` in the unit gets SIGTERM before all others and has up to 35 seconds to stop its containers, also
at a forced stop. Docker needs 10 seconds for each container that does not answer.

A browser or an editor that the project opened must go on, as it would after a stop in a terminal. Many tools open
the page themselves, and when no browser runs yet, a whole Firefox starts inside the unit. Before a project sleeps
or ends, Kennel moves such programs into a unit of their own. Browsers for tests stay and end with the project.

**States.**

| State | When |
| --- | --- |
| Off | no unit, and nothing runs in its folder |
| Starting | the unit runs, but nothing listens yet |
| Awake | something in the unit listens, or it has no saved port and ran for 3 seconds. The port of a debugger (9229 to 9240) does not count. When its command starts containers, the saved port counts too, whoever holds it, or only when Docker holds it if the project opens a port itself. A script can start containers without a word of it in the command, so Docker's hold on the saved port counts too, unless the project opens a port itself |
| Asleep | the unit's cgroup is frozen |
| Elsewhere | no unit, but a dev server runs in its folder with its port or its command |
| Failed | the last run ended with an error |
| Folder missing | the folder is gone |

## Sleep

Sleep freezes the unit's cgroup (`FreezeUnit`). The processes get no processor time and keep their port,
memory and open files. After a minute asleep, `memory.reclaim` moves the memory to swap, if there is enough
free swap.

A frozen server cannot answer, but the kernel still accepts connections for it. `kennel watch` notices within a
quarter of a second that a project fell asleep. From then on it looks every 50 ms and thaws the project when

- a connection waits in the listener's queue, or
- a connection that was already open when the project fell asleep receives at least 100 bytes at once, or holds
  that many unread bytes when the watcher looks for the first time. Browsers reuse open connections, and those
  never show up in the queue. The limit keeps out the live-reload pings of an open tab, which are 6 to 50 bytes.

A project must never sleep without a running watcher, because it would hang for everybody. So `sleep` starts the
watcher first, checks again after freezing, and wakes the project if there is none. Whatever ends the watcher
also wakes every sleeping project: systemd runs `kennel wake --all` after it, even when Linux killed it.

Automatic sleep is off until it is turned on per project. The project then sleeps after the chosen minutes with
no visitor connected and less than 2% processor use. That is measured by the minute, because Vite, `turbo` and
others work for a moment now and then while nobody uses them. Automatic sleep is only for a project that listens
on a port: nobody could visit another one, so nothing would wake it. While visitors can't be counted, every
project stays awake.

What a project is connected to inside itself, such as its own API or a database engine that it started, is no
visitor. Both ends of such a connection carry the number of the project's cgroup. Every connection counts while a
browser or an editor that the project opened runs in there too, and always for dev servers outside Kennel, which
may share their cgroup with a browser.

Projects that start containers can't sleep, also when a script starts them, because the containers run outside the
unit. Neither can a project that Kennel did not start, until it is restarted with Kennel.

## Ports

A listening socket carries the number of the cgroup that opened it, and that is the inode number of the unit's
folder. So the owner of a project's port is known without reading `/proc/<pid>/fd`.

**Closing a port** depends on the holder:

| Holder | What happens |
| --- | --- |
| A project that Kennel runs | the project is stopped |
| A dev server outside Kennel | the whole command that somebody typed is stopped |
| Another program of the user | Kennel says what ends with it and asks, then stops that program |
| A program of the system or of another user | nothing. Kennel shows the exact command, such as `sudo systemctl stop postgresql` |

The whole command is the holder, then its parents for as long as they are helpers of the same project (package
runners, `sh -c`, runtimes, `make` and the like) with a single child, and then every descendant of the topmost
one. What starts several servers on purpose, such as `turbo` or `concurrently`, may have more children, as long as
all of them work in the project. The whole command never includes an interactive shell, a terminal, an editor, an
AI tool, a browser that somebody looks at, `pm2` or anything of the desktop.

Each process gets SIGTERM and 2 seconds, then SIGKILL, through a pidfd that was checked against the start time.
Then Kennel waits up to 1 second for the port and reports who took it if it is taken again.

## Quitting an app

Quit sends SIGTERM only to the main process of an app, as closing its window would, so that it can save its work and end
its own helpers. After 5 seconds Kennel says that the app is still open and offers Force quit. It never forces by itself.
Force quit sends SIGKILL to every process of the app. "Linux and the rest" can't be quit, and neither can the app that
Kennel itself runs in, such as the terminal around `kennel quit terminal`.

## Questions before harm

The window asks before it does something that can lose work or break something, and says what that is. On a question with
a red button the keyboard starts on Cancel. It asks before

- an app is quit or forced to quit. For a terminal, an AI tool or containers it adds what ends inside,
- a project is forced to stop,
- a port is closed whose holder is no project and no dev server,
- a program that came with the system no longer starts at login.

Projects and dev servers can be started again, so stopping them needs no question.

## Programs that start at login

They come from `~/.config/autostart` and the `autostart` folders in `$XDG_CONFIG_DIRS`. Kennel writes only to the first
one. To switch off a program of the system it puts a changed copy there, which every desktop prefers to the original.
Entries that a desktop hides from people are not listed.

## Dev servers outside Kennel

A dev server is a listener of the user whose program is a language runtime or was built inside the project, and
whose folder belongs to a project under the home folder. The name comes from `package.json`, `Cargo.toml` or the
folder. The command is what somebody typed, so `npm run dev` and not `node …/next-server`.

It was **left running** when nobody who started it is there any more (no open terminal, editor, `tmux` or AI
tool among its ancestors), nobody is connected to it, and it runs for at least 2 minutes. What `pm2` or a
service of systemd runs was set up on purpose, so it is never called that. Who started a dev server comes
from the mark that AI tools leave in the environment (`CLAUDECODE`, `CODEX_THREAD_ID`, `CURSOR_AGENT`,
`GEMINI_CLI`, `AI_AGENT`). Kennel looks only for the names of these marks. It never keeps, shows or logs
anything else from another program's environment.

Every dev server outside Kennel can be saved as a project with everything filled in.

## The laptop

Processes are grouped by project, by dev server and by app. An app is the topmost process below the desktop, a
shell or an AI tool, with all its descendants. Everything of the system and the desktop is one group, "Linux and the rest".
Memory of a group is the private memory of its processes plus the largest shared part, so shared pages count
once.

One sentence says what matters. The first rule that fits wins:

| Mood | Rule | Sentence |
| --- | --- | --- |
| Strained | memory pressure of 10% or more, or less than 5% free | Memory is full: Chrome holds 9.2 of your 16 GB. |
| Strained | 95 °C or more | Your laptop is very hot, 96 °C. Chrome works the hardest. |
| Strained | less than 2% or 2 GB of disk free | Your disk is full. Only 1.4 GB is left. |
| Watch | memory 85% used or more | Memory is getting full: Chrome holds 6.3 of your 16 GB. |
| Watch | processor at 80% or more | Ledgerly keeps the processor busy: 6.1 of your 8 cores. |
| Watch | 85 °C or more | Your laptop is hot, 88 °C. Chrome works the hardest. |
| Watch | less than 5% of disk free | Your disk is nearly full. 18 GB is left. |
| Watch | battery at 15% or less, and discharging | Battery at 12%, about 25 min left. |
| Watch | dev servers left running hold 500 MB or more | 2 dev servers were left running. They hold 760 MB. |
| Calm | memory 60% used or more | All calm. Memory is the one to watch: Chrome holds 4.1 of your 16 GB. |
| Calm | otherwise | All calm. Chrome uses the most memory, 4.1 of your 16 GB. |

A new topic must come first in three looks in a row before the sentence changes, or in two when it is more
serious, so it does not flicker. When the old topic is over, the sentence changes at once.

While nobody looks at the window, a sentence about memory, heat, disk or battery that is not calm also appears as a message
on the desktop: once, and again when it gets worse or after half an hour. With the window hidden, Kennel looks every 30
seconds for that. This needs the app to run, so after closing the window it works only with the icon in the panel. A
switch on the page Laptop turns the messages off.

## Saved projects

`~/.config/pup-kennel/projects.toml`, readable and editable by hand:

```toml
version = 1

[[project]]
id = "ledgerly"
name = "Ledgerly"
dir = "/home/ali/Dev/ledgerly"
command = "npm run dev"
port = 3000
auto_sleep_minutes = 30

[port_names]
5432 = "database"

[settings]
tray_icon = false
warnings = true
```

Changes take a lock, read the file again, and replace it in one step. A file with a mistake is reported with its
line and never overwritten. `kennel import` reads the names saved by pup-portman into `port_names`.

## The window

Five pages: Overview, Projects, Ports, Apps and Laptop. Ctrl and 1 to 5 open them, and Ctrl+K goes to the search box,
which is on every page. Below a width of 900 the sidebar shows only icons. Only the page in view exists, so more pages
cost no memory. The icons are own lines on a grid of 24, drawn like the lines of the charts.

It opens 1120x780, or smaller when the screen has less room: 88 units are left for a panel and the title bar, and 32
beside it. It is never smaller than 680x450. So it fits into half of a screen of 1366 pixels, and above the panel on
full HD at twice the size. On Wayland the compositor says how much room there is.

With an icon in the panel, closing the window only hides it. Without one, or where the desktop has no place for it,
closing ends the app. The projects run on in both cases.

Opening it again, by the icon or from the menu, brings it to the workspace in view. Cinnamon leaves a window on its own
workspace and only marks it, so a window that is not in front after 250 ms closes and opens again, unless its folder
dialog is open. On Wayland no app can raise itself, so there it asks for attention.

The folder dialog is the desktop's own, through its portal. It hears which window it belongs to, so that it stays in
front of it. On Wayland a window would have to ask for its name first, and Slint can't do that.

Slint holds back the first window until the desktop's settings portal has answered, for half a second at most. A portal
that runs answers within a few milliseconds. The first opening after a login has to wait until it has started.

## Words

The window and the terminal use the same words, from `core::words` and the error types.

- Short, plain sentences in sentence case. Say what happened and what to do next. No blame, no apology.
- Awake, asleep and off are the states. Start, Open, Sleep, Wake, Restart and Stop are the actions, and an action
  keeps its name everywhere.
- Say "processor" and "memory", not CPU and RAM. Say "port 3000", not "TCP/3000".
- No jargon in front of people: not cgroup, unit, PID, daemon, SIGTERM or freeze. `kennel doctor` may use them.
