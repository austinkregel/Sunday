################################################################################
#
# compute-agent
#
################################################################################

# A release of the agent, never a commit. The agent updates itself to the newest release that is
# newer than the version linked in here, so a wrong one would replace it with an older agent
# (docs/decisions.md D57).
#
# To take another release: change this, run `make -C output compute-agent-source`, which stops and
# says which file has no hash, and put its sha256 (dl/compute-agent/) into compute-agent.hash.
COMPUTE_AGENT_RELEASE = 0.0.63
COMPUTE_AGENT_VERSION = $(COMPUTE_AGENT_RELEASE)
COMPUTE_AGENT_SITE = $(call github,austinkregel,compute-agent,v$(COMPUTE_AGENT_VERSION))
# The agent has no licence file yet. What it is built with is collected by tools/module-licences.
COMPUTE_AGENT_LICENSE = no licence stated (by the author of Sunday)

COMPUTE_AGENT_GOMOD = github.com/austinkregel/compute-agent
COMPUTE_AGENT_BUILD_TARGETS = cmd/agent
COMPUTE_AGENT_BIN_NAME = compute-agent
# Without the kiosk, as the agent's own releases for servers
COMPUTE_AGENT_GO_ENV = CGO_ENABLED=0
# Not COMPUTE_AGENT_VERSION: with a local source folder Buildroot calls that "custom".
COMPUTE_AGENT_LDFLAGS = -s -w \
	-X $(COMPUTE_AGENT_GOMOD)/pkg/version.Version=v$(COMPUTE_AGENT_RELEASE)

# A folder named by COMPUTE_AGENT_OVERRIDE_SRCDIR (local.mk) is rsynced, not downloaded, so
# Buildroot's vendoring at download time never runs for it.
ifneq ($(COMPUTE_AGENT_OVERRIDE_SRCDIR),)
define COMPUTE_AGENT_VENDOR_MODULES
	cd $(@D) && $(COMPUTE_AGENT_DL_ENV) $(GO_BIN) mod vendor -modcacherw
endef
COMPUTE_AGENT_PRE_CONFIGURE_HOOKS += COMPUTE_AGENT_VENDOR_MODULES
endif

# The image's copy. What runs is a copy of that on the data partition, where the agent can
# replace it (sunday-reporting).
define COMPUTE_AGENT_INSTALL_TARGET_CMDS
	$(INSTALL) -D -m 0755 $(@D)/bin/compute-agent $(TARGET_DIR)/usr/lib/compute-agent/compute-agent
	$(INSTALL) -D -m 0755 $(COMPUTE_AGENT_PKGDIR)/sunday-reporting $(TARGET_DIR)/usr/libexec/sunday-reporting
endef

define COMPUTE_AGENT_INSTALL_INIT_SYSTEMD
	$(INSTALL) -D -m 0644 $(COMPUTE_AGENT_PKGDIR)/compute-agent.service \
		$(TARGET_DIR)/usr/lib/systemd/system/compute-agent.service
	$(INSTALL) -D -m 0644 $(COMPUTE_AGENT_PKGDIR)/sunday-reporting.socket \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-reporting.socket
	$(INSTALL) -D -m 0644 $(COMPUTE_AGENT_PKGDIR)/sunday-reporting@.service \
		$(TARGET_DIR)/usr/lib/systemd/system/sunday-reporting@.service
	$(INSTALL) -D -m 0644 $(COMPUTE_AGENT_PKGDIR)/50-compute-agent.preset \
		$(TARGET_DIR)/usr/lib/systemd/system-preset/50-compute-agent.preset
endef

# A number of its own: one that Buildroot picks would move those of the users after it, sunday-ui's
# among them, and their files on the data partition stay as they are when Sunday updates.
define COMPUTE_AGENT_USERS
	compute-agent 900 compute-agent 900 * - - - Reports to the server
endef

$(eval $(golang-package))
