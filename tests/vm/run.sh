#!/usr/bin/env bash
# Run a script in a fresh Ubuntu virtual machine, as a normal user with a real systemd session.
#
#   tests/vm/run.sh <jammy|noble|resolute> <folder> <script in that folder> [arguments]
#
# The folder is copied to /opt/t in the machine, and the script runs there. Its output appears here, and its
# exit code becomes this script's exit code. The image is downloaded once and never changed: each run starts
# from the same clean machine. Two runs of the same release wait for each other.
#
# KENNEL_SLOW=1 is set for the script when there is no KVM, because everything then takes about ten times
# longer and limits on time make no sense.
set -euo pipefail

release=${1:?"which Ubuntu: jammy, noble or resolute"}
folder=$(realpath "${2:?"the folder to copy"}")
script=${3:?"the script to run"}
shift 3

case $release in
  jammy) version=22.04 ;;
  noble) version=24.04 ;;
  resolute) version=26.04 ;;
  *) echo "Unknown release: $release" >&2; exit 2 ;;
esac

cache=${KENNEL_VM_CACHE:-$HOME/.cache/pup-kennel/vm}
work=$cache/run-$release
mkdir -p "$work/seed"
exec 9>"$work/lock"
flock 9

image=$cache/$release.img
if [ ! -f "$image" ]; then
  url=https://cloud-images.ubuntu.com/minimal/releases/$release/release/ubuntu-$version-minimal-cloudimg-amd64.img
  echo "Downloading $url" >&2
  curl --fail --location --silent --show-error --output "$image.part" "$url"
  mv "$image.part" "$image"
fi

slow=1 accel=tcg,thread=multi cpu=max
if [ -w /dev/kvm ]; then slow=0 accel=kvm cpu=host; fi

arguments=
if [ $# -gt 0 ]; then arguments=$(printf ' %q' "$@"); fi
cat > "$work/inside.sh" <<INSIDE
#!/bin/bash
# Runs as root at the end of the first boot.
exec >/dev/ttyS0 2>&1
mkdir -p /opt/t /mnt/t
mount -o ro /dev/disk/by-label/tools /mnt/t
cp -r /mnt/t/. /opt/t/
chmod -R u+rwX,go+rX /opt/t
chown -R 1000:1000 /opt/t
fallocate -l 1G /swapfile && chmod 600 /swapfile && mkswap /swapfile >/dev/null && swapon /swapfile
# A session can know other folders than the program in a terminal. On GitHub's machines it does, so here too.
mkdir -p /etc/environment.d
echo XDG_CONFIG_HOME=/home/dev/elsewhere > /etc/environment.d/elsewhere.conf
loginctl enable-linger dev
for _ in \$(seq 120); do [ -S /run/user/1000/bus ] && break; sleep 0.5; done
echo KENNEL-VM-BEGIN
cd /opt/t
setpriv --reuid=1000 --regid=1000 --init-groups env -i HOME=/home/dev USER=dev LOGNAME=dev SHELL=/bin/bash \\
  LANG=C.UTF-8 PATH=/usr/local/bin:/usr/bin:/bin XDG_RUNTIME_DIR=/run/user/1000 KENNEL_SLOW=$slow \\
  bash ./$(printf %q "$script")$arguments
echo "KENNEL-VM-EXIT \$?"
poweroff -f
INSIDE

printf 'instance-id: kennel-%s\nlocal-hostname: kennel\n' "$(date +%s)" > "$work/seed/meta-data"
cat > "$work/seed/user-data" <<SEED
#cloud-config
users:
  - name: dev
    uid: 1000
    shell: /bin/bash
    lock_passwd: true
package_update: false
write_files:
  - path: /opt/inside.sh
    permissions: '0755'
    encoding: b64
    content: $(base64 -w0 "$work/inside.sh")
runcmd:
  - [bash, /opt/inside.sh]
SEED
genisoimage -quiet -output "$work/seed.iso" -volid cidata -joliet -rock "$work/seed/user-data" "$work/seed/meta-data"
genisoimage -quiet -output "$work/tools.iso" -volid tools -joliet -joliet-long -rock "$folder"

# Without a network card the images wait a long time for the network, so there is one that leads nowhere.
timeout "${KENNEL_VM_TIMEOUT:-900}" qemu-system-x86_64 \
  -machine q35 -accel "$accel" -cpu "$cpu" -m "${KENNEL_VM_MEMORY:-2048}" -smp "${KENNEL_VM_CORES:-2}" \
  -display none -no-reboot -serial "file:$work/console.log" \
  -drive "file=$image,if=virtio,format=qcow2,snapshot=on" \
  -drive "file=$work/seed.iso,if=virtio,format=raw,readonly=on" \
  -drive "file=$work/tools.iso,if=virtio,format=raw,readonly=on" \
  -nic user,model=virtio-net-pci,restrict=on || true

if ! grep -q KENNEL-VM-BEGIN "$work/console.log"; then
  echo "The machine did not get as far as the script. The end of its console:" >&2
  tail -40 "$work/console.log" >&2
  exit 1
fi
tr -d '\r' < "$work/console.log" | sed -n '/^KENNEL-VM-BEGIN/,/^KENNEL-VM-EXIT/p' | sed '/^KENNEL-VM-/d'
code=$(tr -d '\r' < "$work/console.log" | sed -n 's/^KENNEL-VM-EXIT \([0-9]*\)$/\1/p' | tail -1)
[ -n "$code" ] || { echo "The script did not finish in time" >&2; exit 1; }
exit "$code"
