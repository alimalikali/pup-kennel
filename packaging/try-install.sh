#!/usr/bin/env bash
# Install a package in a fresh Ubuntu, start both programs, and remove it again.
#
#   packaging/try-install.sh <package> <jammy|noble|resolute>
#
# The fresh Ubuntu is a temporary folder that mmdebstrap fills and removes. Needs root and the network.
set -euo pipefail
package=$(realpath "${1:?"which package"}")
release=${2:?"which Ubuntu: jammy, noble or resolute"}

# The window loads most libraries by name when it opens, so a missing one shows up nowhere else.
libraries=$(dpkg-deb --fsys-tarfile "$package" | tar --extract --to-stdout ./usr/bin/pup-kennel |
  LC_ALL=C grep --text --only-matching 'lib[A-Za-z0-9_-]*\.so\.[0-9][0-9]*' | sort --unique | tr '\n' ' ')

# shellcheck disable=SC2016 # This is for the shell in the fresh Ubuntu.
inside='set -eu
apt-get install --yes --quiet --no-install-recommends /tmp/package.deb
kennel --version
pup-kennel --version
for library in $1; do
  ldconfig -p | grep -q "^[[:space:]]*$library " || { echo "The package does not bring $library" >&2; exit 1; }
done
echo "All libraries are there: $1"
apt-get purge --yes --quiet pup-kennel
left=$(find /etc /opt /usr /var -name "*kennel*")
[ -z "$left" ] || { echo "Left behind: $left" >&2; exit 1; }'

# shellcheck disable=SC2016 # mmdebstrap gives the folder to its hooks as $1.
package=$package inside=$inside libraries=$libraries mmdebstrap --quiet --variant=apt --components=main \
  --customize-hook='cp "$package" "$1/tmp/package.deb"' \
  --customize-hook='chroot "$1" sh -c "$inside" sh "$libraries"' \
  "$release" /dev/null http://archive.ubuntu.com/ubuntu
echo "$release: installed, started and removed"
