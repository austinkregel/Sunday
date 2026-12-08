#!/bin/sh
# Buildroot post-build script (BR2_ROOTFS_POST_BUILD_SCRIPT). $1 is the target
# directory.
set -e
TARGET_DIR="$1"
OS_RELEASE="$TARGET_DIR/usr/lib/os-release"

# IMAGE_ID ties a factory-reset request (the FactoryResetRequest EFI variable
# records ID and IMAGE_ID) to Sunday rather than to any Buildroot-based OS
# (docs/decisions.md D15). Buildroot regenerates os-release on every build.
if grep -q '^IMAGE_ID=' "$OS_RELEASE"; then
	echo "post-build: $OS_RELEASE already has IMAGE_ID; expected Buildroot's generated file without it" >&2
	exit 1
fi
echo "IMAGE_ID=sunday" >> "$OS_RELEASE"
