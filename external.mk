include $(sort $(wildcard $(BR2_EXTERNAL_SUNDAY_PATH)/package/*/*.mk))

# kbd: build its optional programs for setlogcons, which the powerwash wrapper
# uses to keep kernel messages off its console (docs/decisions.md D15).
# post-build.sh keeps setlogcons and removes the rest. This file is included
# after Buildroot's package/*/*.mk (Makefile: include $(BR2_EXTERNAL_MKS)), and
# KBD_CONF_OPTS is expanded only when kbd's configure step runs.
KBD_CONF_OPTS += --enable-optional-progs
