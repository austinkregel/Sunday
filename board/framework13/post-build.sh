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
