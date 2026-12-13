################################################################################
#
# rebase
#
################################################################################

# The port of Rebase to Sunday is not published, so its source is whatever folder this
# link leads to (README.md). Once it is, this package can name a version and a hash.
REBASE_LOCAL = $(BR2_EXTERNAL_SUNDAY_PATH)/local/rebase
REBASE_VERSION = $(or $(shell sed -n 's/^version = "\(.*\)"$$/\1/p' $(REBASE_LOCAL)/Cargo.toml 2>/dev/null),missing)
REBASE_SITE = $(REBASE_LOCAL)
REBASE_SITE_METHOD = local
# The fonts and sunday-kit are part of the program too; sunday-ui has their licences
REBASE_LICENSE = MIT, UNLICENSED (sunday-kit), OFL-1.1 (fonts), Bitstream-Vera (DejaVu font)
REBASE_LICENSE_FILES = LICENSE
REBASE_DEPENDENCIES = host-pkgconf
REBASE_OVERRIDE_SRCDIR_RSYNC_EXCLUSIONS = --exclude=/target

REBASE_CARGO_BUILD_OPTS = --features gpu
REBASE_CARGO_INSTALL_OPTS = --features gpu

# Rebase finds sunday-kit by a path from its own folder, which the copy here isn't in. Then
# the same vendoring as for sunday-ui (sunday-ui.mk says why it is done here).
define REBASE_VENDOR_CRATES
	grep -q '^sunday-kit = { path = "[^"]*"' $(@D)/Cargo.toml || { \
		echo "rebase: $(REBASE_LOCAL)/Cargo.toml doesn't name sunday-kit as expected" >&2; \
		exit 1; \
	}
	$(SED) 's|^sunday-kit = { path = "[^"]*"|sunday-kit = { path = "$(BR2_EXTERNAL_SUNDAY_PATH)/ui/kit"|' $(@D)/Cargo.toml
	mkdir -p $(@D)/.cargo $(BR_CARGO_HOME)
	cd $(@D) && $(HOST_MAKE_ENV) CARGO_HOME=$(BR_CARGO_HOME) \
		flock $(BR_CARGO_HOME)/.br-lock \
		cargo vendor --locked VENDOR > $(@D)/.cargo/config.toml
endef
REBASE_POST_RSYNC_HOOKS += REBASE_VENDOR_CRATES

# Home offers Rebase. A build folder from before that has a configuration without it.
ifeq ($(BR2_PACKAGE_SUNDAY_UI)$(BR2_PACKAGE_REBASE)$(BR_BUILDING),yy)
$(error rebase: the configuration is out of date. Run the command with sunday_framework13_defconfig again (README.md))
endif

# Make reads this file for every target, also before anyone has made the link, so it is
# asked for only when the image has Rebase in it and something is built.
ifeq ($(BR2_PACKAGE_REBASE)$(BR_BUILDING),yy)
ifeq ($(wildcard $(REBASE_LOCAL)/Cargo.toml),)
$(error rebase: local/rebase must be a link to the folder native/ of Rebase's port (README.md))
endif
endif

$(eval $(cargo-package))
