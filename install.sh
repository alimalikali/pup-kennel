#!/bin/sh
# Download the newest release of Pup Kennel, check it, and install it with apt.
#
#   curl -fsSL https://raw.githubusercontent.com/alimalikali/pup-kennel/main/install.sh | sh
#
# Only apt runs as root, and it asks for your password itself.
set -eu

fail() {
  echo "$1" >&2
  exit 1
}

# Everything is in a function, so that half a download does nothing.
main() {
  package=pup-kennel_amd64.deb
  from=${PUP_KENNEL_FROM:-https://github.com/alimalikali/pup-kennel/releases/latest/download}

  for tool in apt-get curl dpkg sha256sum; do
    command -v "$tool" > /dev/null || fail "This needs $tool. Pup Kennel runs on Ubuntu 22.04, Linux Mint 21 and newer."
  done
  [ "$(dpkg --print-architecture)" = amd64 ] || fail "Pup Kennel is only built for 64-bit Intel and AMD processors."

  folder=$(mktemp -d)
  trap 'rm -rf -- "$folder"' EXIT
  # apt reads the package as another user.
  chmod 755 "$folder"
  cd "$folder"

  echo "Downloading Pup Kennel"
  for file in "$package" SHA256SUMS; do
    curl --fail --silent --show-error --location --retry 3 --output "$file" "$from/$file" ||
      fail "The download did not work. See https://github.com/alimalikali/pup-kennel/releases"
  done
  grep "  $package\$" SHA256SUMS > expected || fail "The release does not say what its package should look like."
  sha256sum --check --quiet expected || fail "The package is damaged, so nothing was installed."

  if [ "${PUP_KENNEL_ONLY_CHECK:-}" ]; then
    echo "The package is fine"
  elif [ "$(id -u)" = 0 ]; then
    apt-get install --yes "$folder/$package"
  else
    # The script itself comes through the input, so the answers come from the terminal.
    sudo apt-get install --yes "$folder/$package"
  fi
}

main
