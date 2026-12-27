#!/usr/bin/env bash
# Check what docs/DESIGN.md promises about speed and size, with the finished window.
#
#   tests/speed/run.sh <folder with pup-kennel> [name=limit ...]
#
# Needs cargo and an X11 screen, or `xvfb-run` in front. It takes about a minute, and longer the first time,
# because it builds what it measures with. The laptop should have nothing else to do meanwhile. The window
# opens a dozen times with an empty home folder, also beside one that is open already.
#
# On a slower machine, limits can be changed by their names, for example `drawn=200 look=6`.
set -euo pipefail

program=$(realpath "${1:?"the folder with pup-kennel"}")/pup-kennel
[ -x "$program" ] || { echo "There is no pup-kennel in $1" >&2; exit 2; }
declare -A limits=([drawn]=100 [memory]=30 [processor]=1 [look]=3 [rules]=0.7)
for change in "${@:2}"; do
  [ -n "${limits[${change%%=*}]-}" ] || { echo "There is no limit for $change" >&2; exit 2; }
  limits[${change%%=*}]=${change#*=}
done
cd "$(dirname "$0")/../.."
export LC_ALL=C

work=$(mktemp -d)
trap 'rm -rf -- "${work:?}"' EXIT
mkdir -m 700 "$work/home" "$work/run"

# The numbers are judged at the end, so here it doesn't matter when a test finds its own too high.
speed_test() { cargo test --quiet --locked --release "$@" -- --ignored --nocapture 2>&1 || true; }

look=$(KENNEL_SLOW=1 speed_test --package kennel-probe --test speed)
processes=$(sed -nE 's/.*"processes":([0-9]+).*/\1/p' <<<"$look")
looking=$(sed -nE 's/.*"warm_median_ms":([0-9.]+).*/\1/p' <<<"$look")
rules=$(speed_test --package kennel-core --lib speed)
# Rust writes `median 108.905µs`, and `median 1.2ms` when it is more.
sorting=$(awk '/^median/ { printf "%.2f", $2 ~ /[0-9]ms/ ? $2 : $2 / 1000 }' <<<"$rules")
if [ -z "$looking" ] || [ -z "$sorting" ]; then
  printf '%s\n' "$look" "$rules" "The speed tests did not say how long they took" >&2
  exit 1
fi

# The window finds the session of this user as always, but no projects and no other window. It has to be one of
# X11, because Wayland lets nobody look at the windows of others.
window=$(env --unset=WAYLAND_DISPLAY --unset=WAYLAND_SOCKET --unset=XDG_CONFIG_HOME --unset=XDG_STATE_HOME \
  XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}" \
  DBUS_SESSION_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:-unix:path=${XDG_RUNTIME_DIR-}/bus}" \
  cargo run --quiet --locked --release --package kennel-speed -- \
  env HOME="$work/home" XDG_RUNTIME_DIR="$work/run" "$program")
read -r drawn memory processor <<<"$window"

missed=0
# row <what> <name of the limit> <measured> <unit>
row() {
  local limit=${limits[$2]} verdict=ok
  if awk -v measured="$3" -v limit="$limit" 'BEGIN { exit (measured < limit) }'; then
    verdict="too much"
    missed=1
  fi
  printf '%-44s %9s %9s   %s\n' "$1" "$3 $4" "$limit $4" "$verdict"
}
printf '%-44s %9s %9s\n' "" measured limit
row "From the start until the window is drawn" drawn "$drawn" ms
row "Memory after 10 seconds" memory "$memory" MB
row "Processor while it is open" processor "$processor" %
row "Looking at $processes processes" look "$looking" ms
row "Sorting 450 processes into projects and apps" rules "$sorting" ms
exit $missed
