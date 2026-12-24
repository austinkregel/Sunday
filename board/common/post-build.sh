#!/bin/sh
# Buildroot post-build script (BR2_ROOTFS_POST_BUILD_SCRIPT) of every image. $1 is the target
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

# IMAGE_VERSION is the commit of Sunday the image is built from, as git describes it: the tag
# for a release, "v0.1.0-16-geb556ea" for a commit after it, with "-dirty" when files had
# uncommitted changes. Home shows it, and About (sunday-ui.service reads this file). No tag
# fails the build rather than naming the image by a bare commit.
if grep -q '^IMAGE_VERSION=' "$OS_RELEASE"; then
	echo "post-build: $OS_RELEASE already has IMAGE_VERSION; expected Buildroot's generated file without it" >&2
	exit 1
fi
SUNDAY_DIR=$(cd "$(dirname "$0")/../.." && pwd)
if ! IMAGE_VERSION=$(git -C "$SUNDAY_DIR" describe --tags --dirty); then
	echo "post-build: git can't describe $SUNDAY_DIR, so the image would have no version" >&2
	exit 1
fi
echo "IMAGE_VERSION=$IMAGE_VERSION" >> "$OS_RELEASE"

# kbd optional programs (enabled in external.mk): only setlogcons is used, by
# the powerwash wrapper. The set is read from kbd's own src/Makefile.am (the
# "if OPTIONAL_PROGS" block), so a program kbd adds to it is removed too.
# BUILD_DIR comes from Buildroot (package/Makefile.in, EXTRA_ENV).
KBD_BIN="$TARGET_DIR/usr/bin"
if [ ! -x "$KBD_BIN/setlogcons" ]; then
	echo "post-build: $KBD_BIN/setlogcons is missing; kbd must be built with --enable-optional-progs" >&2
	exit 1
fi
set -- "${BUILD_DIR:?post-build: BUILD_DIR is not set}"/kbd-*/src/Makefile.am
if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then
	echo "post-build: expected exactly one kbd src/Makefile.am in $BUILD_DIR, found: $*" >&2
	exit 1
fi
KBD_OPTIONAL=$(sed -n '/^if OPTIONAL_PROGS$/,/^endif$/p' "$1" | sed -e '1d' -e '$d' -e 's/PROGS +=//' -e 's/\\//g')
case " $(echo $KBD_OPTIONAL) " in
*" setlogcons "*) ;;
*)
	echo "post-build: setlogcons is not in kbd's optional programs in $1 (read: $KBD_OPTIONAL)" >&2
	exit 1
	;;
esac
for f in $KBD_OPTIONAL; do
	[ "$f" = setlogcons ] || rm -f -- "$KBD_BIN/$f"
done
