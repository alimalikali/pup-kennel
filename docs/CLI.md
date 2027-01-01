# The `kennel` command

Everything the window can do, from a terminal. `<project>` is a project's name in any case, its id, or the
beginning of either when only one project fits. Only `kennel remove` wants the whole name.

| Command | What it does |
| --- | --- |
| `kennel` | The sentence of the moment, your projects, and dev servers that run outside Kennel |
| `kennel list` | Saved projects and what they are doing |
| `kennel ports` | Every port in use and who holds it |
| `kennel status` | The laptop: processor, memory, disk, network, temperature, battery, and who uses the memory |
| `kennel leftovers` | Dev servers that were left running. `--stop` stops them all |
| `kennel start <project>` | Start it and wait until it listens. Ctrl+C ends only the wait. `--no-wait` returns at once. `--take-port` stops whoever holds its port first |
| `kennel stop <project or port>` | Stop a project, or close a port: `kennel stop 3000`. A number is always a port. Takes several at once. `--now` forces it. `--yes` also stops a program that is not a dev server |
| `kennel quit <app>` | Quit an app that `kennel status` lists, such as a browser. It can still ask about unsaved work, and is never forced. `--now` ends it at once, and unsaved work is lost |
| `kennel restart <project>` | Stop it if it runs, and start it again |
| `kennel sleep <project>` | Put it to sleep. It wakes when somebody opens its page |
| `kennel wake <project>` | Wake it. `--all` wakes every project |
| `kennel open <project>` | Open it in the browser. Starts or wakes it first if needed |
| `kennel logs <project>` | The last lines it printed. `-n 200` shows more, `-f` keeps following |
| `kennel add [folder]` | Save a project. Fills in the name, command and port from the folder's files. `--name`, `--command`, `--port` and `--auto-sleep <minutes>` override them |
| `kennel edit <project>` | Change `--name`, `--folder`, `--command`, `--port <number or none>` or `--auto-sleep <minutes or off>` |
| `kennel remove <project>` | Remove it from Kennel. Its folder is not touched |
| `kennel import` | Take over the port names saved in pup-portman |
| `kennel window` | Open the window |
| `kennel doctor` | Check what Kennel needs from this laptop |
| `kennel completions <shell>` | Print tab completions for bash, zsh or fish |

`list`, `ports`, `status` and `leftovers` take `--json`.

## Exit codes

They are stable, and 0 to 5 mean the same as in pup-portman.

| Code | Meaning |
| --- | --- |
| 0 | It worked |
| 1 | It did not work. The reason is on standard error |
| 2 | Wrong arguments, or a beginning that fits more than one project |
| 3 | There is no such project, or nothing holds that port |
| 4 | The program belongs to the system or to another user |
| 5 | This laptop lacks something Kennel needs. `kennel doctor` says what |
| 6 | It needs a decision first: the port is taken (`--take-port`), or the program is not a dev server (`--yes`) |
| 130 | Stopped with Ctrl+C |

## JSON

Times are seconds since 1970, sizes are bytes, traffic is bytes per second. Processor use is in percent of one
core. Only `processor` at the top of `status` is in percent of all cores. Fields may be added later, but never
renamed or removed.

```jsonc
// kennel list --json
{ "projects": [ {
  "id": "ledgerly", "name": "Ledgerly", "folder": "/home/ali/Dev/ledgerly", "command": "npm run dev",
  "saved_port": 3000, "auto_sleep_minutes": null,
  "state": "awake",            // off, starting, awake, asleep, elsewhere, failed, folder-missing
  "detail": null,              // failed: why. elsewhere: who started it
  "ports": [3000], "url": "http://localhost:3000", "since": 1798332202,
  "memory": 492830720, "swap": 0, "processor": 2.0,
  "port_taken_by": null        // while it is off: who holds its saved port
} ] }

// kennel ports --json
{ "ports": [ {
  "port": 3000, "holder": "Ledgerly",
  "kind": "project",           // project, dev-server, app, system
  "project": "ledgerly", "reach": "this-laptop", // or network
  "label": null, "stop_command": null
} ] }

// kennel leftovers --json
{ "leftovers": [ {
  "name": "debate-lab", "folder": "/home/ali/Dev/debate-lab", "command": "npm run dev", "ports": [3001],
  "started_by": "Claude Code", // or null
  "since": 1798321402, "memory": 641728512, "processor": 4.0, "processes": 5
} ] }

// kennel status --json
{ "headline": {
    "mood": "calm",            // calm, watch, strained
    "topic": "memory",         // memory, processor, heat, disk, battery, left-running
    "text": "All calm. …" },
  "cores": 8, "processor": 18.0,
  "memory": { "used": 12026000000, "total": 17179869184 },
  "swap": { "used": 0, "total": 0 }, "disk": { "used": 0, "total": 0 },
  "disk_traffic": { "read": 0, "written": 0 }, "network": { "received": 0, "sent": 0 },
  "temperature": 58.0,         // or null, like everything in battery that the laptop doesn't say
  "battery": {
    "percent": 64,
    "state": "discharging",    // discharging, charging, idle
    "watts": 14.2, "seconds_left": 7800 },
  "groups": [ {
    "name": "Chrome",
    "kind": "app",             // project, dev-server, app, system
    "memory": 4402000000, "processor": 21.0, "processes": 34 } ] }
```
