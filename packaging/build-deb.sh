#!/usr/bin/env bash
# Build both programs and pack them into pup-kennel_<version>_amd64.deb.
#
#   packaging/build-deb.sh [folder for the package, dist by default]
#
# Needs what packaging/build.sh needs, and dpkg-deb.
set -euo pipefail
umask 022
cd "$(dirname "$0")/.."

out=${1:-dist}
programs=target/x86_64-unknown-linux-gnu/release
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
package=pup-kennel_${version}_amd64.deb
# The time of the last change goes into the package, so the same sources give the same package.
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}
export SOURCE_DATE_EPOCH

packaging/build.sh

root=target/package/root
rm -rf target/package/root
doc=$root/usr/share/doc/pup-kennel
icons=$root/usr/share/icons/hicolor
mkdir -p "$out" $root/DEBIAN $doc

install -D -t $root/usr/bin $programs/kennel $programs/pup-kennel
install -D -m 644 -t $root/usr/share/applications packaging/pup-kennel.desktop

for icon in assets/icons/*.png; do
  [ -f "$icon" ] || { echo "Warning: there are no icons in assets/icons" >&2; break; }
  size=$(basename "$icon" .png)
  install -D -m 644 "$icon" "$icons/${size}x$size/apps/pup-kennel.png"
done
[ ! -f assets/pup-kennel.svg ] || install -D -m 644 -t $icons/scalable/apps assets/pup-kennel.svg

# Shells look for completions in these places.
completions() {
  if text=$($programs/kennel completions "$1") && [ -n "$text" ]; then
    install -D -m 644 <(printf '%s\n' "$text") "$root/usr/share/$2"
  else
    echo "Warning: kennel has no completions for $1 yet" >&2
  fi
}
completions bash bash-completion/completions/kennel
completions zsh zsh/vendor-completions/_kennel
completions fish fish/vendor_completions.d/kennel.fish

python3 packaging/notices.py $doc/THIRD-PARTY.txt
# In this format, a dot stands for an empty line.
licence=$(sed -n '5,$p' LICENSE | sed 's/^$/./; s/^/ /')
awk -v licence="$licence" '/^@licence@$/ { print licence; next } { print }' packaging/copyright > $doc/copyright

size=$(du --summarize --apparent-size --block-size=1024 $root/usr | cut -f 1)
sed "s/@version@/$version/; s/@size@/$size/" packaging/control > $root/DEBIAN/control

# Every dpkg can read xz, which is not true of the default on newer Ubuntus.
dpkg-deb --build --root-owner-group -Zxz $root "$out/$package"
