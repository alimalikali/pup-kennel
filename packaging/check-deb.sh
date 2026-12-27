#!/usr/bin/env bash
# Look for mistakes in a package without installing it.
#
#   packaging/check-deb.sh <package>
#
# Needs lintian and desktop-file-utils, and downloads the lists of packages of each Ubuntu.
set -euo pipefail
package=${1:?"which package"}

# What changed is told with each release, and `kennel help` takes the place of a manual page.
lintian --fail-on error,warning --suppress-tags no-changelog,no-manual-page "$package"
desktop-file-validate "$(dirname "$0")/pup-kennel.desktop"

names=$(dpkg-deb --field "$package" Depends Recommends | sed 's/^[A-Z][a-z]*://; s/([^)]*)//g' | tr ',' ' ')
for release in jammy noble resolute; do
  list=http://archive.ubuntu.com/ubuntu/dists/$release/main/binary-amd64/Packages.xz
  known=$(curl --fail --silent --show-error --location --retry 3 "$list" | xz --decompress | sed -n 's/^Package: //p')
  for name in $names; do
    grep --quiet --line-regexp --fixed-strings "$name" <<< "$known" || {
      echo "$release has no package $name" >&2
      exit 1
    }
  done
  echo "$release has every package that this one needs"
done
