################################################################################
#
# sof-firmware
#
################################################################################

SOF_FIRMWARE_VERSION = 2026.09.2
SOF_FIRMWARE_SITE = https://github.com/thesofproject/sof-bin/releases/download/v$(SOF_FIRMWARE_VERSION)
SOF_FIRMWARE_SOURCE = sof-bin-$(SOF_FIRMWARE_VERSION).tar.gz
SOF_FIRMWARE_LICENSE = BSD-3-Clause (Intel), NXP Semiconductors Software License Agreement (NXP)
SOF_FIRMWARE_LICENSE_FILES = LICENCE.Intel LICENCE.NXP Notice.NXP

# The folders the kernel looks in (sound/soc/sof/intel/pci-*.c). sof-ace-tplg is a link to
# sof-ipc4-tplg, from before the kernel's name for it.
define SOF_FIRMWARE_INSTALL_TARGET_CMDS
	mkdir -p $(TARGET_DIR)/lib/firmware/intel
	cp -a $(@D)/sof $(@D)/sof-tplg $(@D)/sof-ipc4 $(@D)/sof-ipc4-lib $(@D)/sof-ipc4-tplg \
		$(TARGET_DIR)/lib/firmware/intel/
endef

$(eval $(generic-package))
