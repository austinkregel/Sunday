#!/bin/sh
# Assemble the EFI system partition contents and build the GPT disk image.
# Runs from the Buildroot top directory with BINARIES_DIR set.

set -e

BOARD_DIR=$(dirname "$0")

# The systemd package installs a generic loader.conf and a "Buildroot" boot
# entry (root=/dev/sda2) that cannot boot Sunday. Replace them with Sunday's.
cp -rf "$BOARD_DIR/efi-part/loader/." "$BINARIES_DIR/efi-part/loader/"

# The root slot gets a new partition UUID with every build, and the boot entries name it
# (docs/decisions.md D39). The installer gives the internal disk UUIDs of its own.
ROOT_A_PARTUUID=$(cat /proc/sys/kernel/random/uuid)
"$BOARD_DIR/rootfs-overlay/usr/libexec/sunday-boot-entries" "$BINARIES_DIR/efi-part" "$ROOT_A_PARTUUID"
GENIMAGE_CFG="$BUILD_DIR/sunday-genimage.cfg"
sed "s/@ROOT_A_PARTUUID@/$ROOT_A_PARTUUID/" "$BOARD_DIR/genimage.cfg" > "$GENIMAGE_CFG"
if grep -q '@[A-Z_]*@' "$GENIMAGE_CFG"; then
	echo "post-image: $GENIMAGE_CFG still has a placeholder" >&2
	exit 1
fi

support/scripts/genimage.sh -c "$GENIMAGE_CFG"

# Compressed copy for moving the image to another machine to flash it. Most of
# sunday.img is the empty A/B root slot and padding, which compresses to almost
# nothing. balenaEtcher flashes .img.gz directly; gunzip ships with macOS.
gzip -9 -n -c "$BINARIES_DIR/sunday.img" > "$BINARIES_DIR/sunday.img.gz"
