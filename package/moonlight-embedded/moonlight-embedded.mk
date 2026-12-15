################################################################################
#
# moonlight-embedded
#
################################################################################

MOONLIGHT_EMBEDDED_VERSION = 2.7.1
MOONLIGHT_EMBEDDED_SITE = https://github.com/moonlight-stream/moonlight-embedded/releases/download/v$(MOONLIGHT_EMBEDDED_VERSION)
MOONLIGHT_EMBEDDED_SOURCE = moonlight-embedded-$(MOONLIGHT_EMBEDDED_VERSION).tar.xz
# The release's archive has its submodules in it, and no folder around them.
MOONLIGHT_EMBEDDED_STRIP_COMPONENTS = 0
MOONLIGHT_EMBEDDED_LICENSE = GPL-3.0+ (moonlight-embedded, moonlight-common-c), MIT (enet), LGPL-2.1+ (h264bitstream), Zlib (SDL_GameControllerDB)
MOONLIGHT_EMBEDDED_LICENSE_FILES = \
	LICENSE \
	third_party/moonlight-common-c/LICENSE.txt \
	third_party/moonlight-common-c/enet/LICENSE \
	third_party/h264bitstream/LICENSE \
	third_party/SDL_GameControllerDB/LICENSE
MOONLIGHT_EMBEDDED_DEPENDENCIES = \
	host-pkgconf \
	alsa-lib \
	avahi \
	expat \
	ffmpeg \
	libcurl \
	libevdev \
	openssl \
	opus \
	sdl2 \
	udev \
	util-linux

# SDL and FFmpeg only. X11 is where its VAAPI and VDPAU paths draw, and Sunday has none.
MOONLIGHT_EMBEDDED_CONF_OPTS = \
	-DENABLE_SDL=ON \
	-DENABLE_FFMPEG=ON \
	-DENABLE_X11=OFF \
	-DENABLE_CEC=OFF \
	-DENABLE_PULSE=OFF

$(eval $(cmake-package))
