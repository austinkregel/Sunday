################################################################################
#
# sunday-ui
#
################################################################################

SUNDAY_UI_VERSION = $(shell sed -n 's/^version = "\(.*\)"$$/\1/p' $(BR2_EXTERNAL_SUNDAY_PATH)/ui/Cargo.toml)
SUNDAY_UI_SITE = $(BR2_EXTERNAL_SUNDAY_PATH)/ui
SUNDAY_UI_SITE_METHOD = local
SUNDAY_UI_LICENSE = MIT, OFL-1.1 (fonts), Bitstream-Vera (DejaVu font)
SUNDAY_UI_LICENSE_FILES = LICENSE kit/fonts/OFL-Next.txt kit/fonts/OFL-Mono.txt kit/fonts/LICENSE-DejaVu.txt
SUNDAY_UI_DEPENDENCIES = host-pkgconf udev alsa-lib
# A development build tree on this machine is not part of the source
SUNDAY_UI_OVERRIDE_SRCDIR_RSYNC_EXCLUSIONS = --exclude=/target

# Home, and the guard, which is a package of its own in the same workspace
SUNDAY_UI_CARGO_BUILD_OPTS = --package sunday-ui --features sunday-ui/gpu --package sunday-guard
# Buildroot installs the package in the folder itself, Home. The guard is below.
SUNDAY_UI_CARGO_INSTALL_OPTS = --features gpu

# A local package is rsynced, not downloaded, so Buildroot's download-time
# vendoring (support/download/cargo-post-process) never runs for it. Do the same
# vendoring after the rsync: the build steps run cargo with --offline.
define SUNDAY_UI_VENDOR_CRATES
	mkdir -p $(@D)/.cargo $(BR_CARGO_HOME)
	cd $(@D) && $(HOST_MAKE_ENV) CARGO_HOME=$(BR_CARGO_HOME) \
		flock $(BR_CARGO_HOME)/.br-lock \
		cargo vendor --locked VENDOR > $(@D)/.cargo/config.toml
endef
SUNDAY_UI_POST_RSYNC_HOOKS += SUNDAY_UI_VENDOR_CRATES

# The server this image signs in to, if it names one (D33). It names somebody's own
# network, so it is a local file and not part of the source (ui/README.md). Without it,
# Home asks for the server the first time; release images have none.
SUNDAY_UI_SERVER_ENV = $(BR2_EXTERNAL_SUNDAY_PATH)/local/server.env

define SUNDAY_UI_CHECK_SERVER
	@[ ! -e $(SUNDAY_UI_SERVER_ENV) ] || grep -qs '^SUNDAY_SERVER_URL=https://.' $(SUNDAY_UI_SERVER_ENV) || { \
		echo "sunday-ui: $(SUNDAY_UI_SERVER_ENV) must have a line" >&2; \
		echo "sunday-ui: SUNDAY_SERVER_URL=https://<your compute-agent-server>" >&2; \
		echo "sunday-ui: or not be there, and the device asks" >&2; \
		exit 1; \
	}
endef
SUNDAY_UI_PRE_CONFIGURE_HOOKS += SUNDAY_UI_CHECK_SERVER
SUNDAY_UI_PRE_INSTALL_TARGET_HOOKS += SUNDAY_UI_CHECK_SERVER

# The target folder outlives a build: a file left from an earlier one goes.
define SUNDAY_UI_INSTALL_SERVER_ENV
	if [ -e $(SUNDAY_UI_SERVER_ENV) ]; then \
		$(INSTALL) -D -m 0644 $(SUNDAY_UI_SERVER_ENV) $(TARGET_DIR)/etc/sunday/server.env; \
	else \
		rm -f $(TARGET_DIR)/etc/sunday/server.env; \
	fi
endef
SUNDAY_UI_POST_INSTALL_TARGET_HOOKS += SUNDAY_UI_INSTALL_SERVER_ENV

# iwd answers only root and the groups wheel and netdev (its iwd-dbus.conf). udev gives the
# sound card to the group audio (systemd: rules.d/50-udev-default.rules).
define SUNDAY_UI_USERS
	sunday-ui -1 sunday-ui -1 * - - netdev,audio Sunday UI
endef

define SUNDAY_UI_INSTALL_GUARD
	$(INSTALL) -D -m 0755 $(@D)/target/$(RUSTC_TARGET_NAME)/$(if $(BR2_ENABLE_DEBUG),debug,release)/sunday-guard \
		$(TARGET_DIR)/usr/bin/sunday-guard
endef
SUNDAY_UI_POST_INSTALL_TARGET_HOOKS += SUNDAY_UI_INSTALL_GUARD

define SUNDAY_UI_INSTALL_PAM
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/sunday-ui.pam \
		$(TARGET_DIR)/usr/lib/pam.d/sunday-ui
endef
SUNDAY_UI_POST_INSTALL_TARGET_HOOKS += SUNDAY_UI_INSTALL_PAM

define SUNDAY_UI_INSTALL_INIT_SYSTEMD
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/sunday-ui.service \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-ui.service
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/sunday-guard.service \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-guard.service
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/sunday-guard.socket \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-guard.socket
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/50-sunday-ui.preset \
		$(TARGET_DIR)/usr/lib/systemd/system-preset/50-sunday-ui.preset
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/sunday-ui-stopped.service \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-ui-stopped.service
	$(INSTALL) -D -m 0755 $(SUNDAY_UI_PKGDIR)/sunday-ui-stopped \
		$(TARGET_DIR)/usr/lib/sunday/sunday-ui-stopped
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/sunday-session@.service \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-session@.service
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/sunday-session@.socket \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-session@.socket
	$(INSTALL) -D -m 0644 $(SUNDAY_UI_PKGDIR)/sunday-sessions.target \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-sessions.target
	$(INSTALL) -D -m 0755 $(SUNDAY_UI_PKGDIR)/sunday-session-over \
		$(TARGET_DIR)/usr/lib/sunday/sunday-session-over
endef

$(eval $(cargo-package))
