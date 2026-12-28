#!/usr/bin/env bash
# Try the real `kennel` command from the first project to the last, with real servers and systemd.
#
#   tests/e2e/run.sh <folder with kennel>
#
# Needs bash, python3, curl and a systemd session of this user. It takes a bit over 2 minutes, because a dev
# server counts as left running only after that time. Everything is saved in a temporary home folder, and
# everything that was started is stopped at the end, and nothing else. The projects are called e2e-…, because
# systemd is the one of the session.
#
# In a clean machine, with a folder that holds kennel, run.sh and server.py:
#
#   tests/vm/run.sh noble <folder> run.sh .
# The conditions are in single quotes and are read only when they are checked.
# shellcheck disable=SC2016,SC2034
set -uo pipefail

server=$(cd "$(dirname "$0")" && pwd)/server.py
PATH=$(realpath "${1:?"the folder with kennel"}"):$PATH
command -v kennel >/dev/null || { echo "There is no kennel in $1" >&2; exit 2; }
systemctl --user show-environment >/dev/null || { echo "This needs a systemd session of this user" >&2; exit 2; }
# The watcher is the same one, and this test ends it and wakes everybody.
others=$(systemctl --user list-units --plain --no-legend --state=active,activating,deactivating 'kennel-*.service' |
  cut -d ' ' -f 1 | paste -s -d ' ')
[ -z "$others" ] || { echo "Stop your own projects in Kennel first: $others" >&2; exit 2; }

# What a service runs was set up on purpose, so it never counts as left running. Machines for tests run this inside
# of a service. A terminal window has a scope of its own, and so has this.
[ -n "${E2E_SCOPE-}" ] || E2E_SCOPE=1 exec systemd-run --user --scope --quiet bash "$0" "$@"
unset E2E_SCOPE

work=$(mktemp -d)
export HOME=$work/home
unset XDG_CONFIG_HOME XDG_STATE_HOME PUP_PORTMAN_HOME NO_COLOR
mkdir -p "$HOME"
logs=$HOME/.local/state/pup-kennel/logs
watcher=pup-kennel-watch.service
nl=$'\n'
checks=0
failed=0
skipped=0
outsiders=()
# How many times longer something may take. An emulated machine needs seconds for what takes milliseconds elsewhere.
slowness=1
[ "${KENNEL_SLOW:-0}" = 0 ] || slowness=5

cleanup() {
  for unit in $(systemctl --user list-units --plain --no-legend 'kennel-e2e-*' | cut -d ' ' -f 1); do
    systemctl --user kill --signal=KILL "$unit"
    systemctl --user stop "$unit"
  done 2>/dev/null
  # What ended by force or by itself stays listed as failed until it is forgotten.
  systemctl --user reset-failed 'kennel-e2e-*' 2>/dev/null
  for pid in "${outsiders[@]}"; do kill -KILL "$pid" 2>/dev/null; done
  rm -rf -- "${work:?}"
}
trap cleanup EXIT

# Run kennel and keep what it says in $out and $err, its exit code in $code and its time in $ms.
k() { keep kennel "$@"; }

# The same, but Ctrl+C is pressed after some seconds. k_until_ctrl_c <seconds> <arguments for kennel>
k_until_ctrl_c() {
  local seconds=$1
  shift
  keep timeout --preserve-status --signal=INT "$seconds" kennel "$@"
}

keep() {
  local begin
  begin=$(now)
  "$@" >"$work/out" 2>"$work/err" </dev/null
  code=$?
  ms=$(($(now) - begin))
  out=$(<"$work/out")
  err=$(<"$work/err")
}

now() { echo $((${EPOCHREALTIME/[.,]/} / 1000)); }

# check <what should be true> <condition for bash>
check() {
  checks=$((checks + 1))
  if eval "$2"; then
    echo "ok    $1"
  else
    failed=$((failed + 1))
    echo "FAIL  $1"
    printf '      last: exit code %s, %s ms\n' "${code-}" "${ms-}"
    printf '%s\n' "${out-}" "${err-}" | head -20 | sed 's/^/      | /'
  fi
}

# in_time <what should be quick> <milliseconds it took> <the limit>
# An emulated machine can't be that quick. There the time is shown, but neither judged nor counted.
in_time() {
  if [ $slowness -gt 1 ]; then
    skipped=$((skipped + 1))
    echo "skip  $1 ($2 ms): not judged, this machine is emulated"
  else
    check "$1 ($2 ms)" "[ $2 -lt $3 ]"
  fi
}

# Wait until a condition is true. eventually <seconds> <condition for bash>
eventually() {
  local end=$(($(now) + $1 * 1000))
  until eval "$2"; do
    [ "$(now)" -lt $end ] || return 1
    sleep 0.1
  done
}

free_port() { python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'; }
is_open() { python3 -c "import socket; socket.create_connection(('127.0.0.1', $1), 2)" 2>/dev/null; }
page() { curl --silent --max-time 10 "http://127.0.0.1:$1/${2-}"; }
state() { kennel list --json | field "next(p['state'] for p in answer['projects'] if p['id'] == '$1')"; }
field() { python3 -c "import json, sys; answer = json.load(sys.stdin); print($1)"; }
helpers() { pgrep -f -c "^sleep 9999.$1\$"; }

# A folder that looks like a project.
folder() {
  mkdir -p "$HOME/$1"
  printf '{"name": "%s", "scripts": {"dev": "true"}}\n' "$1" >"$HOME/$1/package.json"
  echo "$HOME/$1"
}

# save <name> <port> [habits]: save a project that runs the pretend server.
save() {
  local name=$1 port=$2
  shift 2
  k add "$(folder "$name")" --name "$name" --command "python3 $server $port $*" --port "$port"
}

# outside <folder> <command>: start something that outlives the shell it was typed in. Its number goes to $pid.
outside() {
  pid=$(cd "$1" && shift && setsid bash -c '"$@" >/dev/null 2>&1 </dev/null & echo $!' _ "$@")
  outsiders+=("$pid")
}

echo "$(kennel --version), $(systemctl --version | head -1), Linux $(uname -r)"

# These take two minutes until they count as left running, so they start first.
leftover=$(free_port)
outside "$(folder leftover)" python3 "$server" "$leftover" helpers
begin=$(now)

## Saving and starting
# Ubuntu and Linux Mint set up a home folder like this.
echo '[ -z "$BASH_VERSION" ] || . ~/.bashrc' >"$HOME/.profile"
echo 'case $- in *i*) export E2E_WORD=bashrc ;; esac' >"$HOME/.bashrc"
web=$(free_port)
k list
check "a first look says how to begin" '[[ $code = 0 && $out = *"kennel add"* ]]'
save e2e-web "$web" colours helpers
check "a project is saved" '[[ $code = 0 && $out = *"Saved e2e-web"* && $out = *"kennel start e2e-web"* ]]'
k add "$HOME/e2e-web" --name E2E-Web --command true
check "a name is given only once" '[[ $code = 2 && $err = *"already a project"* ]]'
check "it is off" '[ "$(state e2e-web)" = off ]'
k start e2e-web
check "it starts and says where it listens" '[[ $code = 0 && $out = "e2e-web listens on port $web: http://localhost:$web ("* ]]'
check "its page answers, with a variable from .bashrc" '[ "$(page $web)" = "hello from bashrc" ]'
k list
check "the list shows it awake" '[[ $code = 0 && $out = "e2e-web  awake  port $web"* ]]'
k start e2e
check "it does not start twice" '[[ $code = 1 && $err = *"already running"* ]]'
k logs e2e-web
check "its output has no colours and no old progress" '[[ $out = "ready in 12 ms${nl}building 100%"* ]]'
(sleep $slowness; page "$web" followed >/dev/null) &
k_until_ctrl_c $((2 * slowness)) logs --follow -n 0 e2e-web
check "its output can be followed until Ctrl+C" '[[ $code = 130 && $out = "visit to /followed" ]]'

## Sleeping
k sleep e2e-web
check "it falls asleep" '[[ $code = 0 && $(state e2e-web) = asleep ]]'
sleep 3
check "it stays asleep while nobody comes" '[ "$(state e2e-web)" = asleep ]'
begin_visit=$(now)
answer=$(page "$web")
visit=$(($(now) - begin_visit))
check "a visit wakes it" '[ "$answer" = "hello from bashrc" ] && [ "$(state e2e-web)" = awake ]'
in_time "that takes less than 150 ms" $visit 150
k sleep e2e-web
begin_visit=$(now)
answer=$(page "$web")
visit=$(($(now) - begin_visit))
check "a visit right after it fell asleep wakes it, too ($visit ms)" '[ "$answer" = "hello from bashrc" ]'
k sleep e2e-web
k start e2e-web
check "a start says that it is asleep" '[[ $code = 1 && $err = "\"e2e-web\" is asleep. To wake it, run: kennel wake e2e-web" ]]'
k watch
check "a second watcher leaves at once" '[ $code = 0 ] && [ $ms -lt 4000 ]'
k wake e2e-web
check "it wakes by hand" '[[ $code = 0 && $(state e2e-web) = awake ]]'
k edit e2e-web --port none
k sleep e2e-web
check "it says which page wakes it, also without a saved port" '[[ $code = 0 && $out = *"opens http://localhost:$web" ]]'
k edit e2e-web --port "$web"
k wake --all
check "everybody wakes" '[[ $code = 0 && $out = "e2e-web is awake" && $(state e2e-web) = awake ]]'
k wake --all
check "waking nobody is fine" '[ $code = 0 ]'
k sleep e2e-web
systemctl --user kill --signal=KILL "$watcher"
check "it wakes when its watcher is killed" 'eventually 10 "[ \$(state e2e-web) = awake ]"'
check "it answers after that" '[ "$(page $web)" = "hello from bashrc" ]'

## Opening
mkdir "$work/bin"
printf '#!/bin/sh\necho "$@" >"%s/opened"\n' "$work" >"$work/bin/xdg-open"
chmod +x "$work/bin/xdg-open"
k sleep e2e-web
PATH=$work/bin:$PATH k open e2e-web
check "opening wakes it and calls the browser" '[[ $code = 0 && $(<"$work/opened") = "http://localhost:$web" && $(state e2e-web) = awake ]]'

## Restarting and stopping
before=$(kennel list --json | field "answer['projects'][0]['since']")
sleep 1
k restart e2e-web
check "it restarts" '[[ $code = 0 && $(kennel list --json | field "answer[\"projects\"][0][\"since\"]") -gt $before && $(page $web) = hello* ]]'
check "it has its helpers" '[ "$(helpers $web)" = 2 ]'
k stop e2e-web
check "it stops with all its helpers" '[[ $code = 0 && $(helpers $web) = 0 ]] && ! is_open $web'
k stop e2e-web
check "it can't be stopped twice" '[[ $code = 1 && $err = *"is not running"* ]]'
k stop "$web"
check "a free port is not there" '[[ $code = 3 && $err = "Nothing is using port $web" ]]'

stubborn=$(free_port)
save e2e-stubborn "$stubborn" stubborn
k start e2e-stubborn
k stop e2e-stubborn --now
check "force ends a project that does not want to ($ms ms)" '[ $code = 0 ] && ! is_open $stubborn && [ $ms -lt 4000 ]'
k start e2e-stubborn
k stop ":$stubborn"
check "asking ends it, too, after 5 seconds ($ms ms)" '[ $code = 0 ] && ! is_open $stubborn && [ $ms -ge 4900 ] && [ $ms -lt $((5000 + 4000 * slowness)) ]'

k start e2e-web --no-wait
check "a start without waiting returns at once" '[[ $code = 0 && $out = "Started e2e-web" ]]'
eventually 20 "is_open $web"
k add "$(folder e2e-slow)" --name e2e-slow --command "sleep 60" --port "$(free_port)"
k_until_ctrl_c $((3 * slowness)) start e2e-slow
check "Ctrl+C ends only the wait for a start, and says so" '[[ $code = 130 && $err = *"run: kennel stop e2e-slow" && $(state e2e-slow) = starting ]]'
k stop e2e-slow
k stop e2e-web e2e-stubborn "$web" nobody
check "several are stopped, and each problem is said" '[[ $code = 1 && $out = "Stopped e2e-web" && $err = *"\"e2e-stubborn\" is not running"*"port $web"*"\"nobody\""* ]]'
(kennel start e2e-web; echo $?) >"$work/first" 2>&1 &
(kennel start e2e-web; echo $?) >"$work/second" 2>&1
wait $!
codes=$(tail -qn 1 "$work/first" "$work/second" | sort | tr -d '\n')
check "of two starts at once, one wins" '[[ $codes = 01 && $(helpers $web) = 2 ]]'
k stop "$web"
check "a port is closed with everything behind it" '[[ $code = 0 && $out = "Stopped e2e-web. Port $web is free" && $(helpers $web) = 0 ]]'

## A project that ends at once
k add "$(folder e2e-broken)" --name e2e-broken --command 'echo "no config found" >&2; exit 3'
k start e2e-broken
check "a project that ends at once says why" '[[ $code = 1 && $err = *"exit code 3"*"no config found"* ]]'
check "the list remembers it" '[ "$(state e2e-broken)" = failed ]'

## A port that somebody else has
outside "$(folder e2e-web)" python3 "$server" "$web" helpers
eventually 10 "is_open $web"
other=$pid
k start e2e-stubborn
save e2e-late "$web"
k start e2e-late
check "a taken port needs a decision" '[[ $code = 6 && $err = *"Port $web is taken by"*"kennel start e2e-late --take-port"* ]]'
k start e2e-late --take-port
check "taking it stops the other one, and names it" '[[ $code = 0 && $out = "Stopped e2e-web${nl}e2e-late listens on port $web"* ]] && ! kill -0 $other 2>/dev/null && [ "$(helpers $web)" = 0 ] && [ "$(state e2e-late)" = awake ]'
k stop e2e-late

## Dev servers that Kennel did not start
lab=$(free_port) neighbour=$(free_port)
outside "$(folder lab)" python3 "$server" "$lab" helpers
outside "$(folder neighbour)" python3 "$server" "$neighbour" helpers
eventually 10 "is_open $lab && is_open $neighbour"
k
check "a dev server outside Kennel is shown" '[[ $code = 0 && $out = *"Outside Kennel"*"lab "*"port $lab"* ]]'
k stop "$lab"
check "its port closes with all its helpers" '[ $code = 0 ] && ! is_open $lab && [ "$(helpers $lab)" = 0 ]'
check "its neighbour stays" 'is_open $neighbour && [ "$(helpers $neighbour)" = 2 ]'
k add "$HOME/neighbour" --name e2e-neighbour --command "python3 $server $neighbour" --port "$neighbour"
check "a saved one runs elsewhere" '[ "$(state e2e-neighbour)" = elsewhere ]'
k stop e2e-neighbour
check "it can be stopped by name" '[ $code = 0 ] && ! is_open $neighbour'

## Programs that are no dev servers
app=$(free_port)
outside / python3 "$server" "$app"
eventually 10 "is_open $app"
k stop "$app"
check "another program needs a decision" '[[ $code = 6 && $err = *"kennel stop $app --yes"* ]] && is_open $app'
k stop "$app" --yes
check "then it is stopped" '[ $code = 0 ] && ! is_open $app'
system=$(kennel ports --json | field "next((p['port'] for p in answer['ports'] if (p['stop_command'] or '').startswith('sudo ')), '')")
if [ -n "$system" ]; then
  k stop "$system" --yes
  check "a port of the system stays, and the command is shown" '[[ $code = 4 && $err = *"belongs to the system"*"sudo "* ]]'
else
  echo "      nothing of the system with a command to stop it listens here, so that was not tried"
fi

## Output
loud=$(free_port)
save e2e-loud "$loud" loud
k start e2e-loud
size=$(stat -c %s "$logs/e2e-loud.log")
k stop e2e-loud
sed -i 's/ loud"$/"/' "$HOME/.config/pup-kennel/projects.toml"
k start e2e-loud
check "a full log is cut" '[ $size -gt 11000000 ] && [ "$(stat -c %s "$logs/e2e-loud.log")" -lt 1100000 ]'
check "only this user can read it" '[ "$(stat -c %a "$logs" "$logs/e2e-loud.log" | tr "\n" " ")" = "700 600 " ]'

## Changing and removing
k edit e2e-loud --name e2e-quiet --port none --auto-sleep 45
check "a project is changed" '[[ $code = 0 && $out = *"none"*"45 min"* ]] && grep -q "auto_sleep_minutes = 45" "$HOME/.config/pup-kennel/projects.toml"'
k remove e2e-quiet
check "a project that runs is not removed" '[[ $code = 1 && $err = *"Stop \"e2e-quiet\" first"* ]]'
k stop e2e-quiet
k remove e2e-qui
check "removing wants the whole name" '[[ $code = 3 && $err = *"Did you mean \"e2e-quiet\""* ]]'
k remove e2e-quiet
check "a project is removed with its log" '[[ $code = 0 && ! -e $logs/e2e-loud.log && -d $HOME/e2e-loud ]]'

## The rest
mkdir -p "$HOME/.config/pup-portman"
echo "[{\"port\": $leftover, \"name\": \"e2e label\"}, {\"port\": 5432, \"name\": \"database\"}]" >"$HOME/.config/pup-portman/projects.json"
k import
check "names from pup-portman are taken over" '[[ $code = 0 && $out = "2 new port names from ~/.config/pup-portman/projects.json" ]]'
k ports
check "ports show them" '[[ $code = 0 && $out = *"$leftover  "*"(e2e label)"* ]]'
for command in list ports status leftovers; do
  k "$command" --json
  check "$command --json can be read" '[ $code = 0 ] && python3 -m json.tool "$work/out" >/dev/null'
done
k status
check "the laptop is shown" '[[ $code = 0 && $out = *"Processor "*"Memory "*"Who uses the memory"* ]]'
k doctor
check "the doctor finds what Kennel needs, and names nothing private" '[[ $code = 0 && $out != *missing* && $out != *e2e* && $out != *"$HOME"* ]]'
k nonsense
check "a wrong word is a wrong argument" '[ $code = 2 ]'
k start nobody
check "an unknown project is not there" '[[ $code = 3 && $err = *"no project called \"nobody\""* ]]'
k ports --json
kennel ports --json 2>"$work/err" | head -1 >/dev/null
check "a reader may stop early" '[[ ${PIPESTATUS[0]} = 0 && ! -s $work/err ]]'
best=9999
for _ in 1 2 3 4 5; do k list; best=$((ms < best ? ms : best)); done
in_time "the list takes less than 30 ms" $best 30

## Automatic sleep, and what was left running
k edit e2e-web --auto-sleep 1
k start e2e-web
check "a project falls asleep by itself after a minute" 'eventually $((75 + 5 * slowness)) "[ \$(state e2e-web) = asleep ]"'
sleep 2
check "a visit wakes it again" '[ "$(page $web)" = "hello from bashrc" ]'
k stop e2e-web
left=$(((begin + 125000 - $(now)) / 1000))
[ $left -le 0 ] || sleep $left
k leftovers
check "a dev server that nobody needs was left running" '[[ $code = 0 && $out = *"leftover "*"port $leftover"* ]]'
if [ "$(kennel leftovers --json | field 'len(answer["leftovers"])')" = 1 ]; then
  k leftovers --stop
  check "it is stopped with its helpers" '[[ $code = 0 && $out = "Stopped leftover. Port $leftover is free" && $(helpers $leftover) = 0 ]] && ! is_open $leftover'
  k leftovers
  check "nothing is left" '[ "$out" = "Nothing was left running." ]'
else
  skipped=$((skipped + 2))
  echo "skip  stopping what was left running: not everything of it belongs to this test"
fi
check "the watcher ends when nothing sleeps" 'eventually 30 "! systemctl --user is-active --quiet $watcher"'

echo "$((checks - failed)) of $checks checks passed, $skipped skipped"
[ $checks -gt 0 ] && [ $failed = 0 ]
