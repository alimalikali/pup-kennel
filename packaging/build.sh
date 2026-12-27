#!/usr/bin/env bash
# Build the release programs so that they start on Ubuntu 22.04, Linux Mint 21 and everything newer.
#
#   packaging/build.sh [arguments for cargo build, such as -p kennel-cli]
#
# Without arguments it builds `kennel` and `pup-kennel`. The programs are in
# target/x86_64-unknown-linux-gnu/release/ afterwards.
#
# A program asks for the glibc of the machine that linked it, or a newer one. So this links with zig, which
# knows older versions, too. It is downloaded once into target/package/tools and needs Python with venv.
set -euo pipefail
cd "$(dirname "$0")/.."

# The programs are taken from here afterwards, so they have to be put here, also when somebody has set another
# folder for all their builds.
export CARGO_TARGET_DIR=target
oldest_glibc=2.35 # Ubuntu 22.04
target=x86_64-unknown-linux-gnu
tools=target/package/tools
[ $# -gt 0 ] || set -- -p kennel-cli -p kennel-app

if ! cmp --silent packaging/tools.txt $tools/installed.txt; then
  python3 -m venv --clear $tools
  $tools/bin/pip install --quiet --disable-pip-version-check --require-hashes --only-binary :all: \
    --requirement packaging/tools.txt
  cp packaging/tools.txt $tools/installed.txt
fi

PATH=$PWD/$tools/bin:$PATH cargo zigbuild --locked --release --target $target.$oldest_glibc "$@"

for program in target/$target/release/{kennel,pup-kennel}; do
  [ -f "$program" ] || continue
  newest=$(objdump -T "$program" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
  if [ "$(printf '%s\n' "$newest" "GLIBC_$oldest_glibc" | sort -V | tail -1)" != "GLIBC_$oldest_glibc" ]; then
    echo "$program needs $newest, but Ubuntu 22.04 has only GLIBC_$oldest_glibc" >&2
    exit 1
  fi
  echo "$program needs $newest or newer"
done
