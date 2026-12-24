include $(sort $(wildcard $(BR2_EXTERNAL_SUNDAY_PATH)/package/*/*.mk))

# kbd: build its optional programs for setlogcons, which the powerwash wrapper
# uses to keep kernel messages off its console (docs/decisions.md D15).
# post-build.sh keeps setlogcons and removes the rest. This file is included
# after Buildroot's package/*/*.mk (Makefile: include $(BR2_EXTERNAL_MKS)), and
# KBD_CONF_OPTS is expanded only when kbd's configure step runs.
KBD_CONF_OPTS += --enable-optional-progs

# The PC image (docs/decisions.md D49) needs what Buildroot has no options for. As with kbd, these
# are expanded only when the packages are built.
ifeq ($(BR2_SUNDAY_PC),y)
# Vulkan for Intel's graphics of 2013 to 2015 (Haswell, Broadwell); Home draws with Vulkan
MESA3D_VULKAN_DRIVERS-y += intel_hasvk
# All of Intel's Wi-Fi (board/pc/post-build.sh takes the old versions out again); Qualcomm's in
# laptops of 2020; the speaker amplifiers of laptops with HD audio; wired network by Realtek, with
# its newest chips, and Broadcom; Wi-Fi and Bluetooth chips newer than Buildroot's options; and
# Creative's sound cards
LINUX_FIRMWARE_DIRS += intel/iwlwifi ath11k/QCA6390 cirrus ti rtl_nic tigon
LINUX_FIRMWARE_FILES += \
	mediatek/WIFI_MT7902_patch_mcu_1_1_hdr.bin \
	mediatek/WIFI_RAM_CODE_MT7902_1.bin \
	rtl_bt/rtl8922au_config.bin \
	rtl_bt/rtl8922au_fw.bin \
	ctefx.bin \
	ctspeq.bin
LINUX_FIRMWARE_ALL_LICENSE_FILES += \
	LICENSES/LICENCE.iwlwifi_firmware \
	LICENSES/LICENSE.cirrus \
	LICENSES/LICENCE.ti-tspa \
	LICENSES/LICENSE.QualcommAtheros_ath10k \
	LICENSES/LICENSE.r8169 \
	LICENSES/LICENCE.tigon \
	LICENSES/LICENCE.mediatek \
	LICENSES/LICENCE.rtlwifi_firmware.txt \
	LICENSES/LICENCE.ca0132
endif
