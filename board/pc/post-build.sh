#!/bin/sh
# The PC image's own post-build script, after board/common/post-build.sh. $1 is the target
# directory.
set -e
TARGET_DIR="$1"
MODINFO="${HOST_DIR:?post-build: HOST_DIR is not set}/sbin/modinfo"

# Updates: this image's files in a release have names of their own (docs/decisions.md D49), so
# that a PC and a computer with an image of its own never take each other's. Only the names in the
# release differ. The overlay is copied anew for every build, so each is changed once.
for t in "$TARGET_DIR"/usr/lib/sysupdate.d/*.transfer; do
	sed -i -E '/^\[Source\]$/,/^\[Target\]$/s/^MatchPattern=(sunday|powerwash)_/MatchPattern=\1-pc_/' "$t"
	if [ "$(grep -cE '^MatchPattern=(sunday|powerwash)-pc_@v' "$t")" -ne 1 ]; then
		echo "post-build: $t doesn't look for this image's updates" >&2
		exit 1
	fi
done

# Intel's Wi-Fi firmware: linux-firmware has up to 16 versions for a chip. The driver starts with
# the newest that it knows (iwl_request_firmware in iwl-drv.c), and that is the one the module
# names. Where that one is there, the others of the chip go. Where it isn't, they all stay.
FW="$TARGET_DIR/usr/lib/firmware"
IWL="$FW/intel/iwlwifi"
MODULE=$(find "$TARGET_DIR/usr/lib/modules" -name 'iwlwifi.ko*')
NAMED=$("$MODINFO" -F firmware "$MODULE" | sed -n 's/\.ucode$//p')
kept=0
for name in $NAMED; do
	[ -f "$IWL/$name.ucode" ] || continue
	kept=$((kept + 1))
	for other in "$IWL/${name%-*}"-*.ucode; do
		version=${other##*-}
		# Only a version in place of its own: "iwlwifi-Qu-b0-hr-b0" is no version of "iwlwifi-Qu"
		[ "$other" = "$IWL/${name%-*}-$version" ] || continue
		[ "$other" = "$IWL/$name.ucode" ] || rm -f -- "$other"
	done
done
if [ "$kept" -eq 0 ]; then
	echo "post-build: none of the firmware that $MODULE names is in $IWL" >&2
	exit 1
fi
# The kernel looks for them through links beside the folder.
find "$FW" -maxdepth 1 -name 'iwlwifi-*' -xtype l -delete
