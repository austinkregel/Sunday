################################################################################
#
# adwaita-cursors
#
################################################################################

ADWAITA_CURSORS_VERSION = 51.0
ADWAITA_CURSORS_SITE = https://download.gnome.org/sources/adwaita-icon-theme/51
ADWAITA_CURSORS_SOURCE = adwaita-icon-theme-$(ADWAITA_CURSORS_VERSION).tar.xz
ADWAITA_CURSORS_LICENSE = LGPL-3.0 or CC-BY-SA-3.0
ADWAITA_CURSORS_LICENSE_FILES = COPYING COPYING_LGPL COPYING_CCBYSA3

ADWAITA_CURSORS_ICONS = $(TARGET_DIR)/usr/share/icons

# Its own install needs GTK's icon cache tool. *.cur and *.ani are for Windows.
# left_ptr is the name Cage asks for (seat.h: DEFAULT_XCURSOR).
define ADWAITA_CURSORS_INSTALL_TARGET_CMDS
	mkdir -p $(ADWAITA_CURSORS_ICONS)/Adwaita/cursors
	find $(@D)/Adwaita/cursors -type f ! -name '*.cur' ! -name '*.ani' \
		-exec $(INSTALL) -m 0644 -t $(ADWAITA_CURSORS_ICONS)/Adwaita/cursors {} +
	ln -sf default $(ADWAITA_CURSORS_ICONS)/Adwaita/cursors/left_ptr
	$(INSTALL) -D -m 0644 $(ADWAITA_CURSORS_PKGDIR)/index.theme \
		$(ADWAITA_CURSORS_ICONS)/default/index.theme
endef

$(eval $(generic-package))
