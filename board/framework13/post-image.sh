#!/bin/sh
# Assemble the EFI system partition contents and build the GPT disk image.
# Runs from the Buildroot top directory with BINARIES_DIR set.

set -e

BOARD_DIR=$(dirname "$0")

# The systemd package installs a generic loader.conf and a "Buildroot" boot
# entry (root=/dev/sda2) that cannot boot Sunday. Replace them with Sunday's.
rm -f "$BINARIES_DIR/efi-part/loader/entries/buildroot.conf"
cp -rf "$BOARD_DIR/efi-part/loader/." "$BINARIES_DIR/efi-part/loader/"

support/scripts/genimage.sh -c "$BOARD_DIR/genimage.cfg"

# Compressed copy for moving the image to another machine to flash it. Most of
# sunday.img is the empty A/B root slot and padding, which compresses to almost
# nothing. balenaEtcher flashes .img.gz directly; gunzip ships with macOS.
gzip -9 -n -c "$BINARIES_DIR/sunday.img" > "$BINARIES_DIR/sunday.img.gz"
