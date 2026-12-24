#!/bin/sh
# The Framework 13's own post-build script, after board/common/post-build.sh. $1 is the target
# directory.
set -e
TARGET_DIR="$1"

# i915 firmware: LINUX_FIRMWARE_I915 installs every GPU generation's blobs.
# Keep only what the driver requests on Alder Lake-P, primary and fallback
# (drivers/gpu/drm/i915/display/intel_dmc.c ADLP_DMC_*; gt/uc/intel_uc_fw.c
# ALDERLAKE_P guc/huc entries). A kept file that is missing fails the build.
I915_DIR="$TARGET_DIR/usr/lib/firmware/i915"
I915_KEEP="adlp_dmc.bin adlp_dmc_ver2_16.bin adlp_guc_70.bin adlp_guc_70.1.1.bin adlp_guc_69.0.3.bin tgl_huc.bin tgl_huc_7.9.3.bin"
for f in $I915_KEEP; do
	if [ ! -f "$I915_DIR/$f" ]; then
		echo "post-build: i915 firmware $f is missing from $I915_DIR" >&2
		exit 1
	fi
done
for p in "$I915_DIR"/*; do
	case " $I915_KEEP " in
	*" ${p##*/} "*) ;;
	*) rm -f -- "$p" ;;
	esac
done

# Bluetooth firmware: LINUX_FIRMWARE_IBT installs that of every Intel chip, 28 MB. btusb asks
# the AX210 (USB 8087:0032) which it is and loads ibt-0041-0041 (docs/decisions.md D43).
IBT_DIR="$TARGET_DIR/usr/lib/firmware/intel"
IBT_KEEP="ibt-0041-0041.sfi ibt-0041-0041.ddc"
for f in $IBT_KEEP; do
	if [ ! -f "$IBT_DIR/$f" ]; then
		echo "post-build: Bluetooth firmware $f is missing from $IBT_DIR" >&2
		exit 1
	fi
done
for p in "$IBT_DIR"/ibt-*; do
	case " $IBT_KEEP " in
	*" ${p##*/} "*) ;;
	*) rm -f -- "$p" ;;
	esac
done
