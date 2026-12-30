# Decisions & Research Findings

This file records why Sunday is built the way it is, so settled questions are not
re-argued. When this file disagrees with any other doc, this file wins. Each finding
carries a confidence label:

- **PROVEN**: checked against code, the source tree or a command in the session that recorded it.
- **INFERRED**: reasoned from evidence but not checked directly.
- **SPECULATIVE**: a guess.

When a decision is reversed, keep the old entry and add the reversal underneath it.

---

## D1: Build on Buildroot, not openFyde (2026-12-08)

**Decision:** Sunday is a Buildroot image. The openFyde effort (`~/src/fyde-fork`) is not
continued as the base.

**Why:** openFyde powerwashes the device *after* a successful sign-in whenever its
extra password handshake does not complete (the cryptohome "passwordless owner" trap
documented in fyde-fork's `docs/chromeos-password-capture-options.md`). Living with
that has been too cumbersome.

**What we give up:** ChromeOS's built-in powerwash, Wi-Fi UI, sign-in screen, settings
sync and UI. Sunday rebuilds the parts it needs.

## D2: Target hardware is the Framework 13, 12th-gen Intel (Alder Lake) (2026-12-08)

There is one target device. Detailed hardware inventory (Wi-Fi, audio, Thunderbolt
parts) is still to be captured from `lspci -nnk` / `lsusb` on the device before
choosing firmware and kernel options. Until then, do not pick firmware by guesswork.

## D3: Buildroot is pinned as a git submodule at tag `2026.11` (2026-12-08)

- `buildroot/` → `https://gitlab.com/buildroot.org/buildroot.git`, tag `2026.11`,
  commit `fdd5941e9753447802dc5fdcd67da3fc31f86659`, shallow.
- **PROVEN:** the GitLab and GitHub mirrors agree on the tag commit (`git ls-remote`).
  The submodule tree matches the release tarball `buildroot-2026.11.tar.gz` except for
  the pre-generated manual files that only the tarball ships
  (`docs/manual/manual.{html,pdf,text}` and its assets).
- The Buildroot tree is never modified. Sunday's changes live in this external tree
  (`BR2_EXTERNAL`, name `SUNDAY`), and builds go to a separate output directory.

## D4: Kernel tracks the latest version Buildroot supports (2026-12-08)

Use `BR2_LINUX_KERNEL_LATEST_VERSION`, not a pinned LTS series.
**PROVEN:** in Buildroot 2026.11 that is Linux **7.3.7** (`buildroot/linux/Config.in:172`).
Consequence: bumping the Buildroot submodule bumps the kernel.

## D5: Download cache is per-project, not shared (2026-12-08)

Source downloads go in this repo's own `dl/` (gitignored), not in a cache shared with
other Buildroot trees.

## D6: Fresh defconfig, not derived from the earlier trial (2026-12-08)

The earlier trial `.config` (hostname "sunday", x86_64 alderlake, kernel 7.3.7, Mesa
iris, WebKitGTK, Qt6, Docker, X11) was deleted. Options are reselected from scratch,
adding only what a phase needs.

## D7: UI is a native Rust GUI; no WebKit or web views (2026-12-08)

The user requires a native Rust GUI. No WebKitGTK, WPE, Flutter UI, or web view of any
kind for Sunday's own UI. The look is lightweight and Material-like.

**Toolkit: iced (user decision, 2026-12-09)**, chosen on looks after comparing demos
of Slint, gtk4-rs and iced. What follows from it:
- iced has no Material style of its own. Sunday's look comes from the design system
  (D21) as a custom iced theme.
- iced opens its window through winit, so the launcher runs under a Wayland
  compositor like the sessions do (D8), not straight on the display. The renderer
  is wgpu, with tiny-skia as a software fallback. (Sources: iced's README and
  releases; latest release found is 0.14.0, December 2025.) INFERRED: iced has no
  compositor-less (DRM/KMS) backend; none was found.
- **PROVEN, Buildroot 2026.11 has the pieces:** Mesa with the Intel Vulkan driver
  (`BR2_PACKAGE_MESA3D_VULKAN_DRIVER_INTEL`) and the iris GL driver, GBM, EGL,
  `vulkan-loader`, `wayland`, `wayland-protocols`, `libxkbcommon`, `libinput`,
  `seatd`, `fontconfig` and Cage 0.3.1.
- **PROVEN:** iced 0.14.0 declares `rust-version = "1.88"` (its Cargo.toml);
  Buildroot's Rust is 1.99.1, which `ui/.tool-versions` pins for development too.
- **Not yet checked:** whether iced can show RustDesk's frames at 60 fps at
  2256×1504 (the requirement in Open questions).
- **The app (2026-12-09):** `ui/` is the `sunday-ui` crate (see `ui/README.md`). The
  device build uses the wgpu renderer only, with `WGPU_BACKEND=vulkan`; a GPU problem
  fails instead of falling back to software. tiny-skia is compiled only for
  development displays (`tools/dev-display`). It runs under Cage on tty1 (D23).

**PROVEN:** Buildroot 2026.11 has cargo package infrastructure (`package/pkg-cargo.mk`)
and Rust 1.99.1.

**Rebase is to come with Sunday (user decision, 2026-12-12):** the user's editor for the
same machines (`austinkregel/rebase`) is to be preinstalled and opened from Home. It is a
Tauri app with a web view today, so it is to be ported to native Rust rather than bring
WebKitGTK along. That comes after terminals (D28).

## D8: Session model: one fullscreen session visible, several running, Ctrl+Alt+Fn to switch (2026-12-08)

This follows the ChromeOS/crouton model. The planned shape is: the launcher on one VT,
and each session in its own compositor instance on its own VT, switched with
Ctrl+Alt+F-keys.
**INFERRED, not yet tested:** Cage is the per-VT compositor (Buildroot has Cage 0.3.1,
seatd, foot).
**PROVEN (Cage 0.3.1 source):** Cage allows VT switching only when started with `-s`
(`cage.c:249` usage text, `:278-279` sets `allow_vt_switch`). sunday-ui's Cage on tty1
is started with `-s` (D23).
**Built for terminals (2026-12-12):** D28.

## D9: Remote desktop: RustDesk is the base; Sunshine/Moonlight only for gaming (2026-12-08)

- **Desktop sessions on all hosts:** RustDesk.
- **Gaming:** Sunshine on the host, Moonlight on Sunday, for **Linux and Windows hosts
  only**. No one in the user's circle games on a Mac.
- **Hosts:** a Mac Studio M3; Windows **Home**, which has no built-in RDP server; Linux
  on **KDE**.

Findings behind this:
- **PROVEN** (github.com/rustdesk/rustdesk, read 2026-12-08):
  - The license is AGPL-3.0, so a Sunday client built on RustDesk code is AGPL.
  - Session logic is UI-independent behind the `InvokeUiSession` trait
    (`src/ui_session_interface.rs:1704`). It has two existing implementations: Sciter
    (`src/ui/remote.rs`, deprecated) and Flutter (`src/flutter.rs`). A Sunday UI would
    be a third.
  - Frames reach the UI via `on_rgba` (a CPU RGBA buffer) or `on_texture` (a GPU
    texture handle).
  - The host side includes `terminal_service.rs`, `port_forward.rs`, `wayland.rs`,
    `drm_capturer.rs` and `uinput.rs`. Only the file names were checked, not their
    behaviour.
- **Unresolved:** sources conflict on whether RustDesk's direct-IP access needs the
  paid Pro server. Test this on the LAN before depending on it.
- **From search results (not checked first-hand):**
  - Sunshine on macOS is labelled experimental, needs macOS 14.2+, and has no virtual
    gamepads. This doesn't matter, since there is no Mac gaming host.
  - KDE's KRdp is H.264-only, built on FreeRDP 3, and has open black-screen bugs.

## D10: Docs are kept in this file (2026-12-08)

Every decision and hardware finding goes here with its evidence, the same convention
as fyde-fork.

## D11: Disk layout: ESP, root A, root B (empty), data created at first boot (2026-12-08)

The GPT layout comes from `board/common/genimage.cfg`:

| Partition | Size | Contents |
|---|---|---|
| `esp` | 256M | systemd-boot, loader entries, the kernel (`sunday_VERSION.bzImage` since 2026-12-21, D40) |
| `sunday_root_a` | 512M | erofs root (lz4hc), read-only; named `sunday_VERSION` since 2026-12-21 (D41) |
| `_empty` | 512M | reserved root slot for later A/B updates (`systemd-sysupdate`) |
| `sunday-reports` | 256M | FAT32 labelled `SUNDAY`, Microsoft basic data; where `sunday-report` writes (D19, since 2026-12-15) |
| `sunday-data` | rest of the disk | ext4, created by `systemd-repart` on first boot, `FactoryReset=yes` |

The root slots use the Discoverable Partitions root-x86-64 type UUID
(`4f68bce3-…`). The data partition uses `Type=linux-generic` on purpose: a `var`-typed
partition would bring in systemd-gpt-auto's machine-ID-bound auto-mount rules.

**Root slot size, 512 MiB (user decision, 2026-12-08; was 2 GiB):**
- **PROVEN:** the Phase 0 `rootfs.erofs` is 101 MiB, about 116 MiB of its 203 MiB
  uncompressed contents is firmware, and most of that is the Wi-Fi superset (D14).
- **PROVEN, 2026-12-08:** after the Wi-Fi firmware trim and with wireless-regdb added,
  `rootfs.erofs` is 79,388,672 bytes (76 MiB), sha256 `f2d39a2e60ce…`. To check a
  flashed stick: `head -c 79388672 /dev/sda2 | sha256sum`.
- **Further trim available, not done:** `LINUX_FIRMWARE_I915` installs blobs for every
  i915 generation (SKL through Xe3). The device loaded only `adlp_dmc.bin`,
  `adlp_guc_70.bin` and `tgl_huc.bin`.
- That leaves about 5× headroom for Phase 1 (Mesa, Cage, the Rust UI, RustDesk, maybe
  Moonlight). **SPECULATIVE:** how much those add has not been measured. Check the erofs
  size against 512 MiB as each one lands.
- **Trade-off:** on the USB stick, a resize is just a re-flash. Once Sunday is installed
  on the NVMe, resizing a slot means repartitioning, which erases the data partition.

**On the NVMe (since 2026-12-21, D39), the root slots are 1 GiB each** (user decision). The
installer lays the disk out from `rootfs-overlay/usr/lib/sunday/install.repart.d/`, in the same
order and with the same names, and the data partition again comes from the first boot. The
stick's slots were 512 MiB until 2026-12-24, and are 1 GiB since, for the PC image (D49).

## D12: Boot chain: systemd-boot → EFI-stub kernel, no initramfs (2026-12-08; initramfs plan reversed, see below)

- **PROVEN:** Buildroot's systemd package installs `systemd-bootx64.efi` plus a generic
  `loader.conf` and a "Buildroot" entry with `root=/dev/sda2`
  (`buildroot/package/systemd/systemd.mk:645-652`). `post-image.sh` removes that entry
  and installs Sunday's own (`board/common/efi-part/loader/`).
- **PROVEN:** no Buildroot defconfig uses systemd-boot (searched `buildroot/configs/`),
  so there was no in-tree example to copy.
- **The initramfs** is built by dracut-ng 113 with Sunday's own
  `board/framework13/dracut.conf`. Buildroot's default config is for busybox init and
  does not switch into a full root (`buildroot/fs/cpio/Config.in` help).
  - It carries **no kernel modules**. Everything on the path to the root filesystem
    (NVMe, xHCI, usb-storage/UAS, erofs, ext4, vfat) is built in
    (`board/framework13/linux.fragment`).
  - i915 and iwlwifi are modules, loaded after switch-root, so their firmware comes from
    the root filesystem.
- **Root is found by partition label:** `root=PARTLABEL=sunday_root_a`. This entry has
  to change when A/B updates arrive.
  - **Since 2026-12-21 (D39), by partition UUID:** `root=PARTUUID=<uuid>`. Once Sunday is on the
    NVMe, the stick and the NVMe both have a `sunday_root_a`, and a label would name either.
    `post-image.sh` picks a new UUID for each build's root A and writes the entries with
    `rootfs-overlay/usr/libexec/sunday-boot-entries`; the installer writes the NVMe's with the same
    program. **PROVEN:** Linux 7.3.7 resolves `root=PARTUUID=` without an initramfs
    (`block/early-lookup.c`, `devt_from_partuuid`).

**Reversed 2026-12-08: there is no initramfs.** The dracut plan above failed on the
first build: `dracut[E]: Module 'dracut-systemd' cannot be found`.
- **PROVEN root cause:** Buildroot installs host dracut with `systemdsystemunitdir=""`
  (`buildroot/package/dracut/dracut.mk`). dracut-ng 113's Makefile (lines 279-281)
  responds with `rm -rf modules.d/*systemd*`, deleting every systemd module, including
  `systemd-repart`. So Buildroot 2026.11's dracut integration cannot build a systemd
  initramfs.
- **Rejected alternative:** overriding Buildroot's dracut install options from this
  tree. That patches Buildroot internals, and the systemd dracut modules have never been
  exercised under Buildroot.
- **What replaced it:** the kernel mounts the erofs root itself.
  - **PROVEN:** Linux 7.3.7 resolves `root=PARTLABEL=` without an initramfs
    (`block/early-lookup.c:248`). The boot entries add `rootwait`, because the USB disk
    enumerates after the kernel starts looking for root.
  - `systemd-repart` runs in the main system. **PROVEN:** Buildroot's systemd enables it
    there (`sysinit.target.wants/systemd-repart.service` in the target).
  - `BR2_PACKAGE_SYSTEMD_INITRD`, the cpio/dracut image and `board/framework13/dracut.conf`
    are removed. The config change required a clean rebuild.
- **PROVEN (first build failed on this):** `x86_64_defconfig` sets `CONFIG_UNWINDER_ORC`
  and `CONFIG_OBJTOOL`, so objtool fails with `gelf.h: No such file or directory`. It
  also sets `CONFIG_SYSTEM_TRUSTED_KEYRING`, whose `extract-cert` needs OpenSSL. The
  defconfig therefore sets `BR2_LINUX_KERNEL_NEEDS_HOST_LIBELF` and
  `BR2_LINUX_KERNEL_NEEDS_HOST_OPENSSL`, as `buildroot/linux/Config.in`'s help for both
  options describes.
- **PROVEN:** systemd's kernel-config fixups already enable EFIVAR_FS, cgroups, autofs
  and the rest (`systemd.mk:847-896`). iwd's fixups enable its crypto options
  (`package/iwd/iwd.mk`).

## D13: /var is the data partition, filled from Buildroot's factory copy (2026-12-08)

- **PROVEN:** with a read-only root, `BR2_INIT_SYSTEMD_VAR_FACTORY` moves the build-time
  `/var` to `/usr/share/factory/var`. It also writes tmpfiles `C!` rules that copy it back
  at boot, but only where files are missing
  (`buildroot/package/skeleton-init-systemd/skeleton-init-systemd.mk`). It normally
  mounts a tmpfs on `/var`.
- Sunday overrides that mount with `/etc/systemd/system/var.mount`, which mounts the
  data partition. Units in `/etc` take precedence over `/usr/lib`. After a powerwash,
  the factory rules re-populate the empty partition.
- **PROVEN:** on the running system, `systemd-repart` operates on the disk backing `/`
  and reads `repart.d` from it (systemd v262 `man/systemd-repart.xml:48-51`). So
  `repart.d` lives in the root filesystem. `mkfs.ext4` (e2fsprogs) is in the root
  filesystem for it.
- **Ordering:** `systemd-repart.service` uses `DefaultDependencies=no` and has no
  ordering against `/var` on the running system. Sunday's `var.mount` therefore has
  `Wants=`/`After=systemd-repart.service`. Without that, a powerwash boot could mount the
  old data partition before repart erases it.
- (Superseded: the original plan ran repart in an initramfs, operating on `/sysroot`'s
  disk; see D12's reversal.)

## D14: Wi-Fi firmware is a deliberate superset until `lspci` names the card (2026-12-08)

The user confirmed Intel graphics and Intel Bluetooth, but not the Wi-Fi part. Phase 0
ships both Intel Wi-Fi 6 sets: `IWLWIFI_22000` (AX200/AX201) and `IWLWIFI_6E`
(AX210/AX211). `pciutils` and `usbutils` are in the image so `lspci -nnk` / `lsusb` on
Sunday itself identifies the card. Then trim to the one set needed.

**Applied 2026-12-08:** `IWLWIFI_22000` was removed, which needed a clean rebuild.
`BR2_PACKAGE_WIRELESS_REGDB` was added. It installs `regulatory.db` and `.p7s` into
`/lib/firmware`. The kernel checks the signature with its built-in keys
(`CONFIG_CFG80211_USE_KERNEL_REGDB_KEYS=y`; `net/wireless/certs/` has `sforshee` and
`wens`). Without the database, cfg80211 logged `failed to load regulatory.db` and used
the world domain.

**Settled 2026-12-08 by the first hardware report (PROVEN):** the card is an Intel
**AX210** (`8086:2725`, subsystem `8086:0024`). iwlwifi loaded
`ty-a0-gf-a0-89.ucode` from the `IWLWIFI_6E` set. `IWLWIFI_22000` is not needed. The
AX210's Bluetooth half is USB `8087:0032`; its firmware came with D43.

Bluetooth and audio are not in Phase 0. They are added in the phase that needs them,
for example Bluetooth gamepads for Moonlight.

**Wi-Fi security (user decision, 2026-12-09): WPA2 and WPA3 are required; WPA (WPA1)
on its own is not.** What the fourth boot and the sources show for this image:
- **Kernel crypto (PROVEN):** iwd checks the kernel crypto it needs at start
  (`check_crypto`, `src/main.c:273-403`: HMAC-SHA1/MD5/SHA256, CMAC-AES, AES, DES and
  more) and logs every missing option. The fourth boot logged none.
- **WPA3-Personal (SAE), card side (PROVEN):** iwd's log lists the AX210's ciphers as
  `CCMP-128`, `BIP-CMAC-128`, GCMP and TKIP. iwd needs CCMP and BIP-CMAC (management
  frame protection) for SAE (`wiphy_can_connect_sae`, `src/wiphy.c:220-281`), and
  mac80211 advertises `NL80211_FEATURE_SAE` for every softMAC card, iwlwifi included
  (`net/mac80211/main.c:880`). iwd's driver-quirk table has no entry that disables
  SAE for iwlwifi (`src/wiphy.c:110-116`).
- **Not yet shown:** a WPA2 or WPA3 network actually joined from Sunday. No network
  has been joined on the device yet.
- **WPA1 is still possible:** iwd parses WPA1 (vendor) elements and can join a
  WPA1-only network (`src/scan.c:1230`, `1881`). iwd has no setting to turn that
  off; whether Sunday should refuse such networks is open (Open questions).
- **Enterprise (802.1X) is open:** only Enterprise methods that use MSCHAPv2 need
  `CONFIG_CRYPTO_MD4`, which the kernel lacks (iwd logs this at start). Personal
  (password) networks don't need it.

## D15: Powerwash uses systemd's built-in factory reset; no TPM, no encryption yet (2026-12-08)

- **PROVEN** (systemd v262 `docs/FACTORY_RESET.md`, `man/systemd-factory-reset.xml`):
  - `factory-reset.target` sets the `FactoryResetRequest` EFI variable and reboots.
  - The next boot's `systemd-repart` erases and re-creates every partition marked
    `FactoryReset=yes`.
  - The kernel command line `systemd.factory_reset=1` does the same without the extra
    reboot.
  - By default `factory-reset.target` also runs `systemd-tpm2-clear.service`, which makes
    the firmware ask for confirmation.
- **Phase 0 triggers:** the "Sunday: Powerwash" boot-menu entry, or
  `systemctl start factory-reset.target`. A UI button comes in Phase 1.
- **Defaults chosen in Phase 0, which the user may override** (the questions were asked
  but not answered):
  - **No encryption of `/var`, and no TPM clear on powerwash.** systemd is built without
    tpm2-tss. **PROVEN:** `systemd-tpm2-clear.service` is absent from the built target,
    and `factory-reset.target.wants/` contains only
    `systemd-factory-reset-request.service`. TPM-bound encryption is a separate later
    step.
- **BROKEN, found on hardware 2026-12-08:** the powerwash boot entry did not erase
  `/var`. A marker file survived, and a later boot's repart logged "No changes".
  - **PROVEN root cause:** systemd-repart ignores a factory-reset request, from the kernel
    command line or the EFI variable, unless it is running in an initrd:
    `if (!in_initrd()) return 0;`, "Never honour kernel command line factory reset
    request outside of the initrd" (`src/repart/repart.c:10958-10975`). Sunday has no
    initrd (D12's reversal), so it never resets. D15 cited the docs; this check was
    missed.
  - **PROVEN, rest of the flow:** the generator does not check for an initrd. It pulls
    `factory-reset-now.target` into `basic.target` when the mode is `on`
    (`src/factory-reset/factory-reset-generator.c`). That brings in
    `systemd-factory-reset-complete.service`, which deletes the EFI variable and marks
    the reset complete (`factory-reset-tool.c`, `verb_complete`). So the request is
    consumed even though nothing was erased.
    **INFERRED:** that is what happened on the powerwash boot. It can be confirmed from
    that boot's journal.
  - An explicit `--factory-reset=yes` on repart's own command line bypasses the check
    (`repart.c:10959`; the option is parsed at `repart.c:10444-10450`). After deleting,
    repart reloads the table and re-creates the partitions in the same run
    (`repart.c:11881-11888`).
- **Adversarial audit of the trigger (2026-12-08).**
  - **The claim tested:** "only the human user can trigger a powerwash; no other program
    can create, spoof or replay the trigger". Planned fix at the time: a
    `systemd-repart.service` wrapper that passes `--factory-reset=yes` when
    `systemd-factory-reset status` returns 10.
  - **Verdict: FALSIFIED.** The trigger is unauthenticated. Every path ends at the kernel
    command line, the `FactoryResetRequest` EFI variable, or the wrapper's environment.
    uid 0 or physical access controls all three.
  - **PROVEN:**
    - `FactoryResetRequest` is plain JSON. It is checked only for `osReleaseId` (and
      `IMAGE_ID`) matching os-release and for `bootId` differing from the current boot
      (`src/shared/factory-reset.c:57-95`). A forged or replayed value reported `on` with
      exit 10, in a namespace with a shadowed efivarfs.
    - Sunday's os-release is `ID=buildroot` with no `IMAGE_ID`, so any Buildroot OS on the
      machine matches.
    - `SYSTEMD_PROC_CMDLINE` in a process's environment replaces `/proc/cmdline`
      (`src/basic/proc-cmdline.c:146`). The shipped binary then reported `on` with exit
      10. The planned wrapper would therefore add a new input.
    - systemd-boot selects entries from the `LoaderEntryOneShot`, `LoaderEntryPreferred`
      and `LoaderEntryDefault` EFI variables (`src/boot/boot.c:1655-1662, 1885-1935`).
      Root could make *every* boot select the powerwash entry.
    - The boot-menu editor defaults to on (`boot.c:1602`), and Secure Boot is off.
    - `iwd` (network-facing) runs as root with `ProtectSystem=strict`, which leaves
      `/sys` writable, and has no `ProtectKernelTunables=`.
    - `CONFIG_KEXEC=y`.
    - Paths that held: non-root callers. systemd is built without polkit and logind,
      so PID1 D-Bus calls, reboots and block-device acquisition are root-only. The
      factory-reset Varlink socket is 0666 but read-only. The `disk` group has no members.
  - **The strongest true statement:** no program without root (or equivalent
    device/ESP/efivarfs access) can trigger it. Root can always destroy `/var`
    directly, so the defensible goal is that **no program can make the reset execute
    without a human confirming it physically**.
  - **Reviewer's hardening options** (none applied yet):
    - H1: a console confirmation at boot before repart wipes.
    - H2: `editor no`.
    - H3: block efivarfs for root services.
    - H4: harden the wrapper (clean environment, absolute paths, `RefuseManualStart`,
      exit codes 76 and 77 do not consume the request).
    - H5: `IMAGE_ID=sunday`.
    - H6: drop kexec / lockdown.
    - H7: Secure Boot with UKIs.
    - H8: remove the empty root password.
- **Decision (user, 2026-12-08): a powerwash executes only after a person confirms it
  at the console. Remote or unattended powerwash is not possible, by design.** Applied:
  - **Confirmation (H1).** `/usr/lib/sunday/sunday-repart` replaces
    `systemd-repart.service`'s `ExecStart`, through the drop-in
    `systemd-repart.service.d/50-sunday-powerwash.conf`.
    - It runs `systemd-factory-reset status --quiet`:
      - exit 0 or 11: plain `systemd-repart --dry-run=no`
      - exit 10 (`on`): ask on `/dev/tty1`
      - anything else: the unit fails
    - The person must type `powerwash` within 60 seconds, and only then does it run
      `systemd-repart --dry-run=no --factory-reset=yes`.
    - Input typed before the question appears is discarded. INT, QUIT and TSTP are
      ignored while it asks.
    - Any other answer, a timeout or closed input cancels: plain repart runs, then
      `systemd-factory-reset-complete.service` clears the request.
    - Repart runs before `basic.target`, so no user program or network service is
      running yet.
  - **Console: a virtual console of its own, tty63.**
    - **First hardware test (2026-12-08):** typing `powerwash` worked, but the question
      was never readable on tty1.
    - **PROVEN cause:** the kernel is built with `CONFIG_CONSOLE_LOGLEVEL_DEFAULT=7`, so
      every info message goes to tty1. Those are i915, iwlwifi, ACPI video, and the
      fbcon switch to `i915drmfb` (282x94). systemd's non-ephemeral status lines go
      there too, and they land in the same seconds as the question.
    - (Holding tty1 suppresses only the *ephemeral* status line,
      `src/core/manager.c:4954`.)
    - **Now:** the unit holds `/dev/tty63` (`StandardInput=tty`, `TTYReset=yes`,
      `TTYVTDisallocate=yes`). tty63 is the kernel's last VT
      (`MAX_NR_CONSOLES 63`), outside Ctrl+Alt+F1–F12.
    - Only when a reset is requested, the script runs `chvt 63`, clears the screen,
      shows the explanation, and switches back with `chvt 1` afterwards.
    - It reads in one-second steps. When `stty size` changes (the console moving to
      the i915 framebuffer), it redraws the question, discards anything half-typed,
      and says so.
    - Repart's own output still goes to the journal.
    - **Second hardware test (2026-12-08, tty63 build):** the question was readable,
      but a kernel line (`(udev-worker) (251) used greatest stack depth`, logged 6 s
      after the question appeared) was drawn over it.
    - **PROVEN cause:** the VT console draws kernel messages on the VT in *front*,
      `fg_console`, unless a kernel-message redirect is set
      (`drivers/tty/vt/vt.c:3455-3470`). So tty63 got every message at console level
      7. The line itself is `pr_info` from `CONFIG_DEBUG_STACK_USAGE`
      (`kernel/exit.c:867`), which is on in the arch default config
      (`arch/x86/configs/x86_64_defconfig:267`).
    - **Now (user decision):** before `chvt 63`, the script runs
      `setlogcons -C /dev/tty63 1`, the `TIOCL_SETKMSGREDIRECT` ioctl, so kernel
      messages go to tty1 at any level. Every exit path then runs
      `setlogcons -C /dev/tty63 0` (back to the default, the VT in front) and
      `chvt 1`. If the redirect fails, the script stops before asking, so nothing is
      erased and the request stays.
    - `setlogcons` is one of kbd's optional programs, which Buildroot does not
      build. `external.mk` adds `--enable-optional-progs` to `KBD_CONF_OPTS`.
      `post-build.sh` reads kbd's optional list from its `src/Makefile.am` and
      removes all but `setlogcons`; it fails the build if `setlogcons` is missing.
      util-linux `setterm` 2.41.5 has no redirect option.
    - The fragment also turns `CONFIG_DEBUG_STACK_USAGE` off: it is a debug option
      that slows process creation (`lib/Kconfig.debug`).
    - **Wording (user decision, 2026-12-08):** the question and every outcome line
      use the design system's PowerwashConsole copy (D21): a "SUNDAY POWERWASH"
      heading, "To erase now / To keep everything", and every refusal begins
      "Nothing was erased". Two deviations from that copy:
      - Its list "Wi-Fi networks, your sign-in and settings" is kept, but sign-in and
        settings storage do not exist yet in Phase 0. Re-check the list in Phase 1.
      - The repart-failed line drops "Sunday will ask again at the next start". That
        holds only for a request in the EFI variable, not for one made from the
        boot-menu entry, whose next normal boot does not ask.
    - **Tested (pty harness, fakes for repart, the factory-reset tool, chvt and
      setlogcons):** confirm; wrong word; bare Enter; timeout; type-ahead before the
      prompt; resize mid-typing; resize then answer; Ctrl+C then answer; repart
      exit 77 (unit fails); no request; and setlogcons failing (exit 1 with a log
      line, no chvt, no repart, nothing erased).
  - **Hardening (H4).**
    - `RefuseManualStart=yes`.
    - `UnsetEnvironment=` covers `SYSTEMD_PROC_CMDLINE`,
      `SYSTEMD_FACTORY_RESET_SUPPORTED`, `SYSTEMD_IN_INITRD`, `BASH_ENV`, `ENV`,
      `SHELLOPTS` and `BASHOPTS`.
    - `PATH=/usr/bin`, absolute paths, and `#!/bin/bash -p`.
    - A confirmed reset whose repart exits non-zero, including 76 and 77, fails the
      unit.
  - **Consume only on success.** `systemd-factory-reset-complete.service.d/50-sunday-after-repart.conf`
    sets `Requires=` and `After=systemd-repart.service`. A failed powerwash leaves
    the request pending, asks again next boot, and shows in `systemctl --failed`.
  - **Editor off (H2).** `editor no` in `loader.conf`. systemd-boot ignores an
    unparseable value and leaves the editor on, so the value was checked against
    `parse_boolean` (`src/boot/efi-string.c:425-444`). `#` comments are skipped
    (`efi-string.c:488`).
  - **`IMAGE_ID=sunday` (H5).** `board/common/post-build.sh` appends it to the
    os-release Buildroot generates, and fails if `IMAGE_ID` is already present.
  - **H3.** `iwd.service.d/50-sunday-no-efivars.conf`:
    `InaccessiblePaths=/sys/firmware/efi/efivars`. iwd already cannot open block
    devices (`DevicePolicy=closed`, only `/dev/rfkill` allowed), and `ProtectSystem=strict`
    makes the ESP mount read-only for it.
  - **Verified on the build host (PROVEN):**
    - **Wrapper logic,** with fake binaries: no request, pending, status error,
      confirmed, wrong word, bare Enter, closed input, timeout (silent console),
      `powerwash` typed before the prompt (discarded, then timeout), and confirmed
      with repart exit 77 or 1 (unit fails). Each took the intended branch.
    - **The tty63 version, through a real pseudo-terminal:**
      - confirmed, wrong word, bare Enter
      - silent timeout
      - typed ahead before the prompt (discarded)
      - `power`, then a resize, then `wash`: the redraw discarded `power`, so it
        cancelled
      - a resize, then the full answer: confirmed
      - Ctrl+C, then the answer: INT ignored, confirmed
      - confirmed with repart exit 77: the unit fails
      - no request: no VT switch at all

      `chvt 63` and `chvt 1` happened in the right order in each case.
    - **Image contents:** all files are in the image, identical to the sources, with
      the intended modes. `editor no` is on the ESP inside `sunday.img`. `IMAGE_ID=sunday`
      is in `/usr/lib/os-release`.
    - **The reviewer's forged-request test against the new image:** a request without
      `osReleaseImageId` now reports `unspecified`. One that copies `sunday` still
      reports `on`; the console confirmation is what stops that one.
  - **Not verifiable here:** the console question on the device, and the unit
    semantics under PID1 (environment scrubbing, `RefuseManualStart`, the `Requires=`
    chain, `InaccessiblePaths`).
  - **Still open:**
    - H6: kexec and lockdown.
    - H7: Secure Boot with UKIs.
    - H8: the empty root password, removed when Phase 1 replaces the console.
    - A root-set `LoaderEntryDefault` pointing at the powerwash entry would ask on
      every boot until cleared (`bootctl set-default ''`). It is a nuisance, not an
      erase.
    - Phase 1 rule: apps never run as root, and a UI "Powerwash" button only
      *requests* a reset.
  - **The Settings button (2026-12-15, D36).** Settings › Powerwash asks "Restart to
    powerwash?" (the design's PowerwashDialog). "Restart and ask" sends `Powerwash` to the
    guard (D30), the only program that may. The guard refuses while the device is locked or
    nobody is signed in. It has systemd start `systemd-factory-reset-request.service`, which
    sets `FactoryResetRequest`, and restarts through logind only once that unit has run and
    ended well. Otherwise Home says why, and nothing restarts. After the restart the console
    question above decides, as for every other request.
    - Not `factory-reset.target`: it *wants* the request and the reboot, so a request that
      failed would still restart, and then nothing would be asked.
    - **Not verifiable here:** the request on the device's firmware.
  - **H6 applied 2026-12-08: kexec is off** (`# CONFIG_KEXEC is not set`;
    `CONFIG_KEXEC_FILE` was already off). Both verified in the final kernel config.
  - **Decision (user, 2026-12-08): kernel lockdown WILL be enabled.** It is deferred
    only until Secure Boot (H7) is in place and confirmed working on the device.
    - Without Secure Boot, root can replace the kernel on the ESP, so lockdown alone
      buys little. Lockdown also requires signed kernel modules
      (`CONFIG_MODULE_SIG_FORCE` with a build-time key).
    - This is a commitment, not an option.
  Phase 0 has no user data worth protecting; revisit before daily use.

## D16: Phase 0 image is a development image (2026-12-08)

- **root has no password** (`BR2_TARGET_GENERIC_ROOT_PASSWD=""`), so the image can be
  inspected on the console. The console login was on tty1 until 2026-12-09; it is now
  on tty12 (Ctrl+Alt+F12; first tty2, moved to tty12 on 2026-12-12, D28), because tty1 is
  sunday-ui's (D23) and tty2 to tty11 are sessions. This must be removed before daily use; Phase 1's
  launcher replaces console login.
- **Known limit:** `/etc/machine-id` is an empty file on a read-only root. systemd
  therefore bind-mounts a **new random ID on every boot** and does not treat boots as
  first boots (systemd v262 `man/machine-id.xml:83-88, 142-148`). The ID is not stable
  until a persistent machine-ID scheme is chosen.

## D17: Verification is build + image inspection here, then boot on the hardware (2026-12-08)

There is no QEMU testing (user decision) and no sudo on the build host. The build host
can verify the build and the image's structure: partition table, ESP contents, erofs
contents, and the resolved config. Booting, display, Wi-Fi and powerwash are verified
by flashing to USB and booting the Framework. Phase 0 never writes to the internal NVMe.

**INFERRED, to confirm on the device:** Secure Boot must be off in the Framework's
firmware setup, because the systemd-boot binary is unsigned.

### Build-host verification of the Phase 0 image (2026-12-08), all PROVEN

- **Build:** clean build `BUILD EXIT=0`. Outputs: `sunday.img` (4.25 GiB),
  `rootfs.erofs` (93 MiB), `esp.vfat` (256 MiB).
  - **Updated after the root slots were resized to 512 MiB:** `sunday.img` is
    1,343,246,336 bytes (1.25 GiB). `rootfs.erofs` is 101 MiB, after BusyBox was
    replaced and `sunday-report` was added. The first 105,926,656 bytes of partition 2
    match `rootfs.erofs` byte for byte.
- **Config:** every line of the defconfig is present verbatim in the resolved `.config`,
  and every line of `linux.fragment` is present verbatim in the final kernel `.config`.
  Both were checked line by line with a script that reports misses.
- **GPT** (`sfdisk --dump`):
  - `esp`: ESP type, 1 MiB offset
  - `sunday_root_a` and `_empty`: root-x86-64 type, 512 MiB each (1,048,576 sectors)
- **ESP** (mtools):
  - `EFI/BOOT/bootx64.efi`, `bzImage`, `loader/loader.conf` (default `sunday.conf`), and
    the `sunday.conf` and `sunday-powerwash.conf` entries
  - Buildroot's `buildroot.conf` is absent.
  - The `bzImage` inside `sunday.img` has the same SHA-256 as the freshly built one.
- **erofs root:** the extracted image contains:
  - the repart definition, `var.mount`, networkd files, an empty `machine-id`, the
    factory `/var` and its tmpfiles rules
  - `mke2fs`, `iwctl`, `iwd`, `lspci`, `lsusb`
  - `systemd-factory-reset` and its generator, and `systemd-repart.service` enabled in
    `sysinit.target.wants`
  - the modules `i915`, `iwlwifi`, `iwlmvm`, `mac80211`, `cfg80211`
  - the Alder Lake-P i915 firmware (`adlp_dmc*`, `adlp_guc*`)
- **`factory-reset.target`** has `Wants=systemd-factory-reset-reboot.service`, so
  `systemctl start factory-reset.target` reboots into the reset.

Fixes made while verifying:
- **`iwctl` was missing.** Buildroot builds iwd's client only with readline
  (`package/iwd/iwd.mk:23-28`), so `BR2_PACKAGE_READLINE=y` was added.
- **`CONFIG_EFIVAR_FS` resolved to `=m`** despite systemd's fixup. The fragment now sets
  it `=y`, so the factory-reset EFI variable is readable without a module load.
- **The image has no free space after `_empty`.** The data partition relies on
  `systemd-repart` moving the backup GPT to the end of the larger USB stick.
  **INFERRED from source, not yet observed:** repart takes the usable end from libfdisk
  (`systemd-262.2/src/repart/repart.c:4185`). libfdisk relocates a backup GPT that is
  not at the device end whenever it opens the disk read-write
  (`util-linux-libs-2.41.5/libfdisk/src/gpt.c:1693-1706`). Confirm on hardware:
  `sunday-data` exists after the first boot.

### Still to verify on the Framework (user)

Run `sunday-report` (D19) after steps 2–4 and bring the file back; it captures the
output these checks need.

1. It boots from USB with Secure Boot off; the console shows on the panel. With D20:
   the kernel log shows microcode revision `0x43b`, `/proc/asound/cards` lists a
   card, and there is no "Cannot probe codecs".
2. `lsblk` shows `sunday-data` created; `findmnt /var` shows it mounted.
3. `lspci -nnk` and `lsusb` identify the Wi-Fi card, which settles D14.
4. `iwctl station wlan0 connect <SSID>`, then `networkctl` shows an address.
5. Powerwash:
   - create a marker file in `/var`
   - boot the Powerwash entry and type `powerwash` at the console question
   - confirm the marker is gone and `/var` is re-populated
   - also check that a wrong answer or a timeout cancels it

### First hardware boot (2026-12-08), from `sunday-report-20261208-172754.txt`

The image tested was the 512 MiB-slot build (rootfs.erofs sha256 `0ae8079e…`). The
hardware is a Framework "Laptop (12th Gen Intel Core)", product version A6, BIOS 03.19.

**PROVEN on the device:**
1. **Boot:** it boots from USB, and the kernel logs `Secure boot disabled`. The console
   moves from simpledrm to `i915drmfb`, at 282x94 characters.
2. **Data partition:** `systemd-repart` grew the stick's GPT and created `sda4`
   `sunday-data` (13.1G ext4) in one pass ("Applying changes to /dev/sda"). That settles
   the backup-GPT relocation question (D17 above). `/var` is `/dev/sda4`. No units
   failed.
3. **Graphics:** i915 loaded `adlp_dmc.bin`, `adlp_guc_70.bin` (70.49.4) and
   `tgl_huc.bin`, with GuC submission enabled and HuC authenticated.
4. **Wi-Fi:** see D14 for the card. iwd associated after one SAE retry (status 77,
   a group negotiation). networkd shows `wlan0` routable with a DHCP address.
5. **Internal disk untouched:** repart acted only on `/dev/sda`. `nvme0n1` holds the
   earlier ChromeOS-style layout (STATE, KERN-A/B, ROOT-A/B, …), and Sunday does not
   mount or write it.
6. **`sunday-report`** picked `/dev/sda1`, not `nvme0n1p12` (`EFI-SYSTEM`). The ESP was
   also auto-mounted at `/boot`.

**Not yet tested:** powerwash (item 5 of the list above).

**Warnings in the log, explained:**
- **`erofs (device sda2): failed to read inode meta block (nid: 3259520): -4`**
  - **PROVEN:** -4 is `-EINTR`. The metadata read waits on the page with
    `folio_wait_locked_killable` (`mm/filemap.c:2537`), which returns `-EINTR` only when
    the waiting task has a fatal signal. A failed device read returns `-EIO` instead
    (same function).
  - **PROVEN:** nid 3259520 is `/usr/share/keymaps/i386/qwerty/ruwin_ctrl-UTF-8.map.gz`
    (`dump.erofs --nid`), and `fsck.erofs` extracts the whole image cleanly.
  - **INFERRED:** the error is in the same second as the switch to `i915drmfb`.
    `90-vconsole.rules` restarts `systemd-vconsole-setup.service` on every new
    `vtcon`, which kills an instance that is mid-scan of the keymaps.
  - **Unchecked:** whether the stick's copy is byte-identical. Check with
    `head -c 105926656 /dev/sda2 | sha256sum`, which should print `0ae8079e…`.
- **`cfg80211: failed to load regulatory.db`:** wireless-regdb is not in the image.
  cfg80211 therefore uses the restrictive world regulatory domain.
- **`networkd: Could not set hostname: Access denied`:** networkd tries to apply the
  hostname from DHCP and is refused. **Applied:** both `.network` files set
  `UseHostname=no` under `[DHCPv4]` and `[DHCPv6]`, so the hostname stays `sunday`.
  `DHCP=yes` enables both, and the option exists in both sections
  (systemd v262 `man/systemd.network.xml`).
- **`snd_hda_intel: Cannot probe codecs, giving up`:** audio is not in Phase 0. The
  cause has not been investigated.
- **`x86/CPU: Running old microcode`** (revision 0x437): there is no microcode package.
  Early loading without an initramfs needs a decision.
- **Noise:** i8042 keylock and AUX, HPET disabled in PC10, BPF firewalling unsupported,
  `nf_conntrack_irc` deprecation, and dbus "failed to drop supplementary groups".

### Third hardware boot (2026-12-08), from `sunday-report-20261208-225716.txt`

The image tested was commit f6786fb. The kernel's `UTS_VERSION` on the device,
`#2 SMP PREEMPT_DYNAMIC Tue Dec  8 22:44:54 UTC 2026`, equals the build's
`include/generated/utsversion.h`. The report was taken on the powerwash boot itself
(`systemd.factory_reset=1` on the command line).

**PROVEN on the device:**
1. **Microcode (D20):** `microcode: Updated early from: 0x00000437`, current revision
   `0x0000043b`. "Running old microcode" is gone.
2. **i915 trim (D20):** DMC, GuC 70.49.4 and HuC load from the trimmed directory;
   HuC is authenticated.
3. **Powerwash, confirm path (D15):** the wrapper logged "asking for confirmation on
   /dev/tty63", then "powerwash confirmed at the console" 15 s later. `systemd-repart`
   removed partition 3 (`sunday-data`), re-created and re-formatted it (new ext4 UUID
   `1634a16f…`), and `/var` is the new filesystem. `journalctl --list-boots` shows only
   this boot, because the old journal was on the wiped partition. No units failed.
4. **Audio card:** `/proc/asound/cards` lists `HDA Intel PCH`, and "Cannot probe codecs"
   is gone.
5. Wi-Fi is `disconnected`, as expected: iwd's saved networks were on the wiped `/var`.

**Not right yet: the analog codec bound to the generic driver.**
- The log shows `snd_hda_codec_generic hdaudioC0D0: autoconfig for Generic`, not a
  Realtek chip name, although `CONFIG_SND_HDA_CODEC_ALC269=y` and the other Realtek
  drivers are built in.
- **PROVEN, how generic is chosen:** `snd_hda_codec_configure` falls back to
  `codec_bind_generic` only when no driver set `codec->preset` (`sound/hda/common/bind.c:343-350`).
  A driver whose probe fails also clears `preset` (`bind.c:148-152`), but driver core
  would then log "probe with driver … failed with error" for any error other than
  `-ENODEV`/`-ENXIO` (`drivers/base/dd.c:630-647`). No such line is in the log, and
  `alc269_probe` has no `-ENODEV` path.
- **PROVEN, link order is not the cause:** `sound/hda/Makefile` links `codecs/` before
  `controllers/`.
- **INFERRED:** no built-in codec driver's ID table matched this codec's vendor ID.
  Which codec it is cannot be read from this report. `sunday-report` now also prints
  `/proc/asound/card*/codec#*` (Vendor Id, Subsystem Id, pin configuration), which
  settles it.
- The PCI subsystem is `f111:0002`. The Framework entries in `alc269.c`'s quirk table
  are `f111:0001`, `0006`, `0009`, `000b`, `000c`, `000f`, `010f` and `0010`. That
  table selects fix-ups, not the driver, so it does not explain the binding.
- **Settled by the fourth boot (below):** the inference was right, and the search in
  the Realtek tables was the wrong place to look. The analog codec is not Realtek.

**Fourth hardware boot (2026-12-09, image `c733c19b…`, booted via the powerwash
entry).** From `sunday-report-20261209-015728.txt`:
- **Powerwash, end to end (PROVEN, journal):** the tty63 question was answered at
  01:57:06, systemd-repart removed and re-created `sunday-data` as ext4, and
  `systemd-factory-reset complete` left factory-reset mode. No unit failed. The
  previous boot's journal is gone, as expected: it lived on the erased `/var`.
- **Console font (PROVEN):** `showconsolefont` reports `16x32x256` on tty1 and
  `stty size` 47 rows × 141 columns, i.e. Terminus 16x32 (D21).
- **Stack-depth line gone (PROVEN):** no "greatest stack depth" message in the
  boot's warnings or full journal. Whether anything was drawn over the tty63
  question is only visible on the screen.
- **Audio codec identified (PROVEN, `/proc/asound/card0/codec#0` and sysfs):**
  vendor ID `0x111d7695` (IDT), subsystem `0xf1110002`, revision `0x100101`, bound
  as "IDT Generic". The kernel's driver for it is `sound/hda/codecs/sigmatel.c`
  (`HDA_CODEC_ID_MODEL(0x111d7695, "92HD95", MODEL_STAC92HD95)`, line 5108), and
  `CONFIG_SND_HDA_CODEC_SIGMATEL` was not set. The fragment now sets it `=y`. The
  driver has no Framework-specific fix-up (its 92HD95 quirk table has one HP entry).
  Pins from the BIOS: `0x0d` internal speaker, `0x0a` headphone jack, `0x0b` jack
  mic, `0x0e` internal mic. The second codec is the Alder Lake-P HDMI codec, bound
  correctly. No Realtek codec is present, so the Realtek codec driver was removed
  (user decision, 2026-12-09; `# CONFIG_SND_HDA_CODEC_REALTEK is not set`). In
  kernel #6, `vmlinux` has `sigmatel_driver`, its initcall and its ID table
  `snd_hda_id_sigmatel`, and no `alc269_probe`. `probe_stac92hd95` itself is static
  and inlined, so it has no symbol.
- **Report fix:** this systemd's `hostnamectl` rejects `--no-pager`; sunday-report
  now calls it without the flag.
- **Seen, not acted on:** iwd logs that `EAP_MSCHAPv2` is skipped because the
  kernel has no MD4 (`CONFIG_CRYPTO_MD4`); that only matters for enterprise
  (PEAP/TTLS-MSCHAPv2) Wi-Fi. dbus-daemon logs "Failed to drop supplementary groups:
  Operation not permitted" at start; it started and ran normally (INFERRED harmless,
  not traced).

**Tested by the user, not in the report:** the powerwash cancel path, and that the
tty63 question was readable. A kernel stack-depth line was still drawn over it (see
the Console notes above).

## D20: Phase 0 leftovers: microcode, i915 trim, audio codecs (2026-12-08)

**CPU microcode, built into the kernel.**
- **PROVEN, the device:** i7-1260P, CPU signature family 0x6 / model 0x9a /
  stepping 0x3, running revision `0x437` (kernel log, first and second reports).
- **PROVEN, the update:** Buildroot's `intel-microcode` 20260925 carries
  `06-9a-03` at revision `0x43b` (platform 0x80, dated 2025-10-12), read from the
  file header. Its release notes give 0x437 → 0x43a → 0x43b.
- **Why built in:** there is no initramfs. The early loader looks up a built-in
  firmware named `intel-ucode/%02x-%02x-%02x` before it looks at an initrd
  (`arch/x86/kernel/cpu/microcode/intel.c:708-740`).
- **The fragment** sets `CONFIG_EXTRA_FIRMWARE="intel-ucode/06-9a-03"` and
  `CONFIG_EXTRA_FIRMWARE_DIR="${BR_BINARIES_DIR}"`.
  - Buildroot passes `BR_BINARIES_DIR` to the kernel build (`linux/linux.mk:69`),
    uses the same `${BR_BINARIES_DIR}` form itself (`linux.mk:420`), and builds
    `intel-microcode` before the kernel (`linux.mk:77-80`).
  - A missing file fails the kernel build
    (`drivers/base/firmware_loader/builtin/Makefile`, "empty firmware").
- **The defconfig** enables `BR2_PACKAGE_INTEL_MICROCODE` without installing to the
  target, since late loading is not used.
- **PROVEN in the build:** the generated `.gen.S` includes
  `.../output/images/intel-ucode/06-9a-03`. The `.rodata` of `06-9a-03.gen.o` is
  byte-identical to Intel's file (225,280 bytes). The name is present in
  `vmlinux`.
- **Limit:** the kernel carries this one CPU signature. Another CPU boots normally
  but gets no update.
- **To confirm on the device:** the kernel log shows revision `0x43b` and no
  "Running old microcode".
- The package licence is proprietary (`INTEL_MICROCODE_REDISTRIBUTE = NO`).

**i915 firmware trimmed to Alder Lake-P.**
- `LINUX_FIRMWARE_I915` installs every generation: 130 entries, 28.3 MB.
- `post-build.sh` keeps the 7 files the driver requests on ADL-P, primary and
  fallback, and fails the build if one is missing:
  - `adlp_dmc.bin` and `adlp_dmc_ver2_16.bin` (`display/intel_dmc.c:149-152`)
  - `adlp_guc_70.bin`, `adlp_guc_70.1.1.bin` and `adlp_guc_69.0.3.bin`
  - `tgl_huc.bin` and `tgl_huc_7.9.3.bin` (`gt/uc/intel_uc_fw.c:93-117`)
- The device loaded the first of each pair (first report).
- All 7 are regular files; the directory's only symlinks belong to other
  generations. The image now holds exactly those 7 files, 2.3 MB.
- **Not done:** a similar Wi-Fi trim. The AX211 (`so-a0`) files and older ucode API
  versions are still in the image.

**Audio: codec drivers added.**
- **PROVEN root cause of `Cannot probe codecs, giving up`:** the controller found
  codecs (the message only prints when `bus->codec_mask` is non-zero,
  `sound/hda/controllers/intel.c:2420-2431`). But no codec driver existed:
  `SND_HDA_GENERIC`, `SND_HDA_CODEC_REALTEK` and `SND_HDA_CODEC_HDMI` were all unset.
  So `snd_hda_codec_configure` failed for every codec (`hda/common/bind.c:343-350`),
  and `azx_codec_configure` returned `-ENODEV` (`hda/common/controller.c:1245-1265`).
- **The fragment** now sets all three `=y`. Kconfig requires built-in codec drivers
  when `snd-hda-intel` is built in, which it is (`sound/hda/codecs/Kconfig`). The
  resolved config also has `CONFIG_SND_HDA_CODEC_ALC269=y` and
  `CONFIG_SND_HDA_CODEC_HDMI_INTEL=y`.
- This only gets the kernel to see the card. There is no sound userspace yet;
  that comes with Phase 1 (e.g. RustDesk audio).
- **To confirm on the device:** the error is gone, and `/proc/asound/cards` lists
  the card. `sunday-report` now prints it, along with `journalctl --list-boots` and
  the previous boot's repart and factory-reset-complete logs.
- **Device result (third boot, D17):** the card is listed and the error is gone, but
  the analog codec bound to `snd_hda_codec_generic`, not a Realtek driver. The
  fourth boot identified it as an IDT 92HD95; `CONFIG_SND_HDA_CODEC_SIGMATEL=y` is
  now in the fragment (D17).
  `sunday-report` now prints the codec dumps and the current boot's
  factory-reset-complete log as well.

**Result:** `rootfs.erofs` is 64,827,392 bytes (62 MiB), down from 76 MiB.

## D21: The UI design system (2026-12-08)

- **Where:** Sunday's design system is a Design System artifact,
  https://claude.ai/artifact/McQZtt46NJ92QmvnCCJYiV (private to the user). It is
  the reference Phase 1 builds from. The runtime UI is native Rust (D7), so its
  HTML previews are reference only, and its tokens are plain hex and px values that
  any toolkit can use.
- **Its main choices** (by a designer agent; scale and fonts accepted by the user,
  2026-12-08):
  - 1.5× scale, a logical screen of 1504×1003 px
  - **Dark** as the system default
  - Atkinson Hyperlegible Next and its Mono (SIL OFL 1.1; the image must ship the
    font files and licence)
  - status shown by shape and word as well as colour
  - all 147 contrast pairs pass in both themes
- **Decision (user, 2026-12-08): dark mode is a user-selectable option.** It is a
  Light/Dark setting covering every Sunday screen, including those before sign-in.
  It does not theme remote content.
- **Decisions (user, 2026-12-08), answering the designer's questions:**
  1. **Dark is the default, and it is configurable.** The user can change it.
  2. **Appearance is an explicit setting in Settings, "like every major OS".**
     - The user did not choose between per-device and per-account storage.
     - Sunday is single-user and settings sync is deferred, so it is stored per device
       for now. That storage choice is ours, not the user's.
  3. **No "Remove this device" action.** A powerwash does not revoke the device on
     the server, and no UI is added for that.
- **Decisions (user, 2026-12-08), on the designer's gaps:**
  - No "busy / in use by someone else" machine state.
  - The sign-in screens show the device's configured server address; it is not
    built into the software.
  - The top bar shows date and time before and after sign-in; "Show the date" and
    "24-hour time" are Appearance settings.
  - Battery-level icons, shown only when a battery is detected.
  - **Battery critical is 10% (2026-12-09).** The critical cue (`battery-caution`,
    D22) belongs to that step.
  - **Calls made on the user's request ("make some reasonable calls", 2026-12-09):**
    - **Battery low is 20%.** It pairs with critical at 10%. The icon steps follow, so
      icon, word and sound change together: half is 21–59%, low is 11–20%.
    - **At critical, warn; at 3%, shut down cleanly** after a 60 s on-screen countdown
      that plugging in cancels. Suspend keeps draining until the battery dies, and
      there is no hibernate (no swap). Work lives on the remote machines, so a clean
      shutdown loses nothing; an unclean power loss is the risk to `/var`.
    - **Server unreachable after 15 s of failed attempts**, so a server restart or a
      brief Wi-Fi blip does not trigger it. Retries back off 2, 4, 8 … s, capped at
      30 s; "Try now" and a Wi-Fi reconnect retry at once.
  - **Sign-in gets a "server unavailable" state (2026-12-09)**, separate from "No
    network": Wi-Fi works but the configured Sunday server cannot be reached.
  - Settings keeps the selected fill in the top bar; "Game streaming" and "Remote
    desktop" names and the "Restart to powerwash?" dialog stand as designed.
  - The powerwash console wording is applied (D15).
- **Console font (user decision, 2026-12-08): Terminus 16×32, built into the kernel.**
  - The default 8×16 gives 282×94 characters on the 2256×1504 panel, about 2 mm
    tall. Terminus 16×32 gives 141×47.
  - Hack was chosen first, then Cozette. Neither ships a console font the kernel
    accepts: Hack is TTF only, and Cozette's PSFs hold 6078 glyphs against the
    kernel's limit of 512 (`drivers/tty/vt/vt.c:4912`, `:4968`), with cells 13 or
    26 px wide for 6 or 12 px letters. Either would need a converter in the build.
    The user chose Terminus, which needs none.
  - **Applied:** the fragment sets `CONFIG_FONTS`, `CONFIG_FONT_8x16` and
    `CONFIG_FONT_TER16x32`, and both boot entries pass `fbcon=font:TER16x32`.
    fbcon looks the name up (`drivers/video/fbdev/core/fbcon.c:498`, `:1065`).
  - The kernel's own scoring would also pick it at this resolution (1999 against
    1994 for 8×16, `lib/fonts/fonts.c:373-413`), but the margin is small, so the
    boot entries name it.

## D18: No BusyBox; `/bin/sh` is bash (2026-12-08)

**Decision (user):** BusyBox is not used. `/bin/sh` is bash, for compatibility. The user
prefers zsh interactively, but zsh is not in the image unless asked for later as a
login shell.

- **PROVEN, why this needed doing:** Buildroot defaults `BR2_PACKAGE_BUSYBOX=y`, and the
  first Phase 0 image had it as `/bin/sh` plus 263 applet symlinks, with
  `/usr/bin/busybox` installed **setuid root**. Init was always systemd.
- **Replacements, all in the defconfig:**
  - shell: bash
  - basic commands: coreutils, findutils, grep, sed, gawk, less
  - system tools: procps-ng, kmod tools, iproute2, iputils
  - util-linux binaries: `agetty`, `login`, `sulogin` (systemd's emergency shell),
    `mount`, `nologin`, `kill`
- `BR2_SYSTEM_BIN_SH_BASH` depends on `BR2_PACKAGE_BUSYBOX_SHOW_OTHERS`
  (`buildroot/system/Config.in:407-410`), so that is set explicitly.
- Removing a package requires a clean rebuild, so `output/` was cleaned.

## D19: Diagnostics leave the device on the USB stick (2026-12-08; on its own partition since 2026-12-15)

(Since 2026-12-25, a report can also be sent to the person's server: D51.)

Sunday has no SSH and nothing that uploads, so command output cannot be sent from the
device. A FAT partition, which every OS reads, is the channel.

**Since 2026-12-15 (user decision): the `SUNDAY` partition, not the ESP.** The user reads the
reports on another computer and wanted the partition to mount there like a USB stick's.
- `board/common/genimage.cfg` makes `reports.vfat`: 256 MiB, FAT32 (`mkdosfs -F 32`),
  volume label `SUNDAY`, empty. Partition 4 is named `sunday-reports` and has the Microsoft
  basic data type (`EBD0A0A2-…`), which is what a USB stick's partition has. **PROVEN** (genimage
  20 here, 2026-12-15): `sfdisk -d` shows the type and name, `fatlabel` says `SUNDAY`, `file`
  says FAT (32 bit).
- **INFERRED, unchecked:** other computers mount a partition of that type by themselves; macOS
  doesn't mount one typed as EFI System, which is why the README had `diskutil mount` before.
- The size is the room the ESP had (about 250 MB), so as many reports fit as before.
- A powerwash doesn't touch it: only the data partition is `FactoryReset=yes`.
- Anyone who has the stick can read the reports, as they could on the ESP. They hold the logs.
- Settings › Diagnostics report starts it, through the guard (D30, D36). The guard has systemd
  start `sunday-report.service` (`rootfs-overlay/usr/lib/systemd/system/`), because the report
  mounts a partition and reads everything, which the guard may not. The unit ends a report that
  takes more than 5 minutes.
- What follows was written for the ESP; the way the partition is found is the same, by its name
  `sunday-reports` instead of `esp`, and it is mounted at `/run/sunday-report`.

**Before 2026-12-15:**
- **PROVEN:** `esp.vfat` is FAT16 with no volume label, so it appears as `NO NAME`.
- **INFERRED, unchecked:** macOS does not auto-mount partitions typed as EFI System. The
  README therefore mounts it explicitly with `diskutil mount`, which works whether or not
  macOS mounted it already.
- **The script states only what it did** (file name and partition). It says nothing
  about any particular host computer or workflow (user rule, 2026-12-08). How to read
  the file from other systems is in the README. `/usr/bin/sunday-report` (from the root filesystem overlay):

- **Finds the ESP on the disk holding `/`**, not by the `esp` label alone, because
  another disk in the machine (the internal NVMe) could carry the same label. It goes
  from `/`'s `MAJ:MIN` (`findmnt -r`) through `/sys/dev/block/` to the parent disk, then
  takes the partition there labelled `esp`. It stops with an error if there is none or
  more than one.
- Mounts it at `/run/sunday-report-esp` (the root is read-only), writes
  `sunday-report-<date>-<time>.txt`, syncs and unmounts.
- Records each command under a `===== command` header. A command that fails gets
  `(exit N)` and the report continues, because the failure is the diagnostic. Failing to
  find or mount the ESP aborts the script.
- **Collects everything in one run (user request, 2026-12-09)**, so no question needs
  a new version of the script. In order:
  - summary: kernel, command line, uptime, failed units, this boot's warnings
  - identity: os-release, machine ID, `hostnamectl`, `timedatectl`, `bootctl status`
    (Secure Boot state, loader variables), every file in `/sys/class/dmi/id`
  - hardware: `lscpu`, `/proc/cpuinfo`, `/proc/meminfo`, `lspci -vvnnk`, `lsusb`
    (plain, tree, verbose), input devices, `lsmod`, `udevadm info --export-db`
  - storage: `lsblk` with labels and UUIDs, `blkid`, `sfdisk -d` of the boot disk,
    `findmnt`, `df`, `free`
  - power: power-supply `uevent`s, backlight, thermal zones, hwmon temperatures
  - display and console: DRM connector status and modes, framebuffer name and size,
    vtconsole bindings, `fgconsole`, the console's (tty12; tty2 until 2026-12-12, D28) size, `showconsolefont -i`
  - graphics (added with D23): `/dev/dri`, DRM devices and their drivers, Vulkan ICD
    files, logind sessions and seat0, the sunday-ui user, the status and journal
    (this boot and the previous one) of `sunday-ui`, `systemd-logind` and the tty12 getty (tty2 until 2026-12-12, D28)
  - audio: `/proc/asound` (cards, devices, PCMs, codec dumps, ELD), the codecs'
    sysfs IDs and pin configs, `/dev/snd`, the installed Chime theme
  - network: `ip` links, addresses and routes, `networkctl status --all`,
    `resolvectl status`, rfkill, `iwctl` adapter, device, station and known-network
    lists (each under `timeout 10`, because `iwctl` waits forever when iwd is not
    running)
  - services: every unit, queued jobs, and the status of the Sunday-relevant units
  - powerwash and boot: `systemd-factory-reset status`, EFI variable names, the boot
    list, repart and factory-reset logs for this and the previous boot
  - logs: the full journal of this boot and of the previous boot
- Tools the image lacks are not called (`systemd-analyze`, `iw`, `loginctl`,
  `dmidecode`, ALSA utilities, `sensors`, `efibootmgr`); `/proc` and `/sys` give the
  same facts. The kernel has no TPM driver and no `/proc/config.gz`.
- **Size:** dominated by the two full journals. A Sunday boot is a few thousand lines.
  A previous boot that ran for days could be large; the ESP has about 250 MB free, and
  a write that runs out of space stops the script with an error.
- **Tested on the build host (2026-12-09):** the collection part, run without root into
  a scratch file, produced every section; reads that need root (console, efivars)
  were recorded with their exit status.
- **PROVEN on the build host:** `bash -n` passes. The ESP-detection part, run here,
  traced `/` (`259:3`) to `nvme0n1` and stopped with "no partition labelled esp", as
  expected on a disk without one. The `awk` match picks `/dev/sdb1` from the image's
  partition labels. Two bugs were found this way and fixed: `findmnt` pads `MAJ:MIN`
  with spaces unless `-r` is given, and a `while`/`&&` loop returns non-zero under
  `pipefail` when the last partition is not the ESP.
- **Not verifiable here:** the mount and write. That needs root and the device.

## D22: Notification sounds come from Chime, and nothing else (2026-12-08)

**Decision (user):** Chime is the only source of Sunday's audio notifications.
- **What Chime is (PROVEN, read from the artifact):** the user's own notification sound
  language, https://claude.ai/artifact/SeRucqtuwBwKwpRcdTTi5W (read at version
  `1793503273-3071`; the installed bundle is from `1796780199-4a39`, see below). It has 46 cues in nine families, all in A major. Timbre and
  register tell the family apart, and note count and rhythm tell cues within a family
  apart. A low, beating "fault signature" is used only for breakage. It also has
  loudness tiers and rules for overlapping cues.
- The cues are synthesized in the browser from note data (Web Audio). The page renders
  a Linux bundle: a freedesktop sound theme named `chime` (`index.theme` plus
  44.1 kHz 16-bit mono WAVs named after sound-naming-spec events, such as
  `battery-low`, `power-plug`, `device-added`, `network-connectivity-lost`).
- The page calls its cues "sketches, not final assets".
- **In the image (user decision, 2026-12-09):** the user rendered the Linux bundle
  and supplied it. It is installed unchanged as
  `rootfs-overlay/usr/share/sounds/chime/` (`index.theme` and 46 WAVs in `stereo/`,
  4.1 MB). **PROVEN:** every file is 16-bit PCM, mono, 44.1 kHz, with sizes matching
  their headers, and the overlay copy is identical to the upload (`diff -r`).
  - `index.theme` says `Inherits=freedesktop`; the freedesktop theme is not in the
    image, so an event Chime does not name has no sound.
  - The WAVs are rendered output. To change a cue, re-render from the Chime page and
    replace the files.
- **Pinned for later (user, 2026-12-09):** porting Chime's synthesis engine to Rust,
  so the cues are generated from the note data rather than shipped as WAVs.
- **Event → cue map (user approved, 2026-12-09).** Sunday's events are not in code
  yet; this list comes from the Phase 1 design and the current system.

  | Event | Cue |
  |---|---|
  | Charger connected / disconnected | `power-plug` / `power-unplug` |
  | Battery low / critical | `battery-low` / `battery-caution` |
  | USB device plugged in / removed | `device-added` / `device-removed` |
  | Wi-Fi connected / connection lost | `network-connectivity-established` / `-lost` |
  | Wi-Fi join failed (wrong password) | `dialog-error` |
  | Sunday server unreachable / back | `chime-sync-fail` / `chime-sync-done` |
  | Signed in / sign-in declined | `chime-success` / `dialog-error` |
  | Remote session connected | `chime-success` |
  | Remote session dropped unexpectedly | `chime-sync-fail` (a fault) |
  | Session ended normally, reconnecting, Ctrl+Alt+Fn switch | silent |
  | Bell in a terminal session | `bell-terminal` |
  | Update available (once A/B updates exist) | `chime-update-available` |
  | Powerwash requested in Settings | silent |

  - Wi-Fi uses Chime's service cues and the Sunday server its sync cues, so the two
    sound different.
  - No sound at boot or on the tty63 powerwash console: nothing that plays audio runs
    then.
  - Screen lock, Do Not Disturb and screenshots are not designed features; Chime has
    cues for them if they are added.
  - The design system gets a Sound section and a Settings › Sound page from this map.
- **Calls made on the user's request (2026-12-09):**
  - **During a fullscreen session, Sunday is silent except for battery low and
    critical.** The remote session shows its own disconnects and stalls; the battery
    is the one thing the person cannot see and must act on, so it also gets a small
    notice over the session, the only exception to "Sunday draws nothing over
    sessions". Sounds held during a session are not replayed later; their visuals wait
    on Home.
  - **Escape dismisses the battery-low notice (user decision, 2026-12-09)**, as well
    as its ✕. The 3% shutdown countdown cannot be dismissed. Whether the session gets
    that Escape too was open. Since 2026-12-14 it does (D30): each program draws the
    notice over itself, so the key can do both, and vim misses nothing.
  - **One cause, one fault sound.** A fault cue that is a consequence of a fault already
    sounded is suppressed (with Wi-Fi down: server unreachable, session dropped); the
    visuals still show. It is cause-based, not a time window, so two unrelated
    failures still give two sounds, as Chime's overlap rules require.
  - **A terminal bell from a session on another console is silent.** It has no visual
    (Chime rule 1), and the Prompt family is off by default.
- **Loudness tiers: found lost, fixed in Chime (2026-12-09).**
  - **Problem (PROVEN, measured here):** the first bundle's 46 WAVs all peaked at
    exactly −6.00 dBFS. Chime's renderer (`renderPCM`) applied the tier gain and then
    normalised the peak to −6 dBFS, which cancelled it, so a terminal bell was as loud
    as battery critical.
  - **Fix (user go-ahead):** made in Chime, the source of the tiers, not in Sunday's
    player. Chime version `1796780199-4a39` scales each desktop-bundle cue by
    `tier / 0.65` after that normalisation, so the loudest tier (the alarm) peaks at
    −6 dBFS and the rest sit below it by `20·log10(tier/0.65)` dB: tier 0.25 (terminal
    bell, badge) at −14.30 dBFS, up to tier 0.6 (battery critical, faults) at
    −6.70 dBFS. Chime's Voice PE export and live playback are unchanged.
  - **Installed (PROVEN, measured here):** the user re-rendered the Linux bundle and
    it replaces the first one. Every WAV is 16-bit PCM mono 44.1 kHz with the same
    sample count as before, and every peak is within 0.001 dB of what its tier
    predicts. Against the first bundle, each file equals the old one scaled by
    `tier/0.65`. The exception is the four cues with a noise click (`bell-terminal`,
    `chime-badge`, `complete`, `screen-capture`), whose noise is random on each render
    and so differs by a few percent. `index.theme` is unchanged.
  - Short-term loudness (LUFS) has not been measured; only peaks have.
- **The audio userspace:** decided 2026-12-14, D31.
- **Prerequisite:** the speaker codec (IDT 92HD95) bound to the generic HDA driver
  because its own driver was not built; it is enabled now (D17, fourth boot) and
  awaits a boot to confirm.

---

## D23: sunday-ui runs under Cage on tty1, with its seat from logind (2026-12-09)

**Seat: systemd-logind with a PAM session (user decision, 2026-12-09)**, chosen over
the seatd daemon and over libseat's builtin backend (which would run the UI as root).
- **PROVEN (Buildroot):** Cage needs libseat; with `BR2_PACKAGE_SYSTEMD_LOGIND`,
  seatd is built with `-Dlibseat-logind=systemd` and without its builtin backend
  (`package/seatd/seatd.mk`, `Config.in`).
- **PROVEN (systemd 262):** a service gets a logind session only through
  `pam_systemd`. PAM was already in the image: util-linux's `login` selects
  linux-pam, and systemd was already built with `-Dpam=enabled`
  (`package/systemd/systemd.mk:234-238`). Only logind itself was new.
- `sunday-ui.service` (package `package/sunday-ui/`) runs `cage -s -- sunday-ui` as
  the system user `sunday-ui` (no password, no login shell), with `PAMName=sunday-ui`
  and `TTYPath=/dev/tty1`. Its PAM stack (`/usr/lib/pam.d/sunday-ui`) is
  `pam_rootok` for `auth` (systemd calls `pam_setcred`, never `pam_authenticate`;
  the same arrangement as systemd's `systemd-run0` stack), then `pam_unix` and
  `pam_systemd`, which is required.
- **PROVEN (`src/login/pam_systemd.c`, systemd 262):** for a system user, a session
  with a tty and no type gets the class `user-light`; with `XDG_SESSION_TYPE=wayland`
  it stays `user`. The unit sets that type.
- The unit also sets `SUNDAY_UI_SCALE=1.5`, `WGPU_BACKEND=vulkan` and `RUST_LOG=info`.
  It does **not restart** by itself: the screen says that it stopped and offers to start
  it again (D27). The console login on tty12 still works (it was on tty2 until 2026-12-12, D28).
- **logind's other defaults are switched off** (`/etc/systemd/logind.conf.d/50-sunday.conf`)
  so nothing else changes: no on-demand gettys on other VTs (`NAutoVTs=0`,
  `ReserveVT=0`), and the power, reboot, suspend and hibernate keys and the lid switch
  were ignored, as they were with no handler. Since 2026-12-14 they are in use (D30).
- Buildroot's getty moves to tty2 (`BR2_TARGET_GENERIC_GETTY_PORT`; moved from tty2 to tty12 on 2026-12-12, D28); the unit
  conflicts with `getty@tty1.service`.
- **Graphics stack:** Mesa 26.2.8 with iris (Cage's wlroots draws with GLES) and the
  Intel Vulkan driver (wgpu), GBM, EGL, GLES, and the Vulkan loader. The Intel
  drivers need Mesa's precompiled-shader compiler, so the build now makes host LLVM,
  Clang and libclc, and the toolchain has C++ (Mesa needs it).
- **PROVEN (`strings` on the gpu build):** sunday-ui links only libc, libm and
  libgcc_s; it loads `libwayland-client.so.0`, `libxkbcommon.so.0` and
  `libvulkan.so.1` at run time. The package selects those. The binary also names
  libEGL, libX11 and libwayland-egl, for wgpu's GL backend, which
  `WGPU_BACKEND=vulkan` keeps from loading (INFERRED, from wgpu's backend selection).
- **PROVEN (build log):** the package builds with `cargo build --offline --locked
  --features gpu` from crates vendored after the rsync (a local package skips
  Buildroot's download-time vendoring). Buildroot's cargo environment sets
  `CARGO_PROFILE_RELEASE_LTO=false` (`package/pkg-cargo.mk`), so `ui/Cargo.toml`'s
  thin LTO applies to development builds only.
- **PROVEN (image, 2026-12-09):** EGL, GLES and Mesa's GBM backend link
  `libgallium-26.2.8.so` directly, which contains iris; there is no `dri/` folder.
  The Vulkan ICD file is named `intel_icd..json` (Mesa's meson.build builds the name
  from `host_machine.cpu()`, empty here); the loader reads every `.json` in
  `icd.d`, and the file points at `/usr/lib/libvulkan_intel.so`.
- **First boot on the hardware (2026-12-09, image `db1d1759…`):** Home appeared on
  tty1 with the battery at 33% and the clock in UTC (user report). Ctrl+Alt+F2 did
  nothing. **Cause:** the image had no XKB data (`/usr/share/X11/xkb`). Cage builds
  its keymap with `xkb_keymap_new_from_names`; when that fails it logs "Unable to
  configure keyboard: keymap does not exist" and adds no keyboard at all
  (cage 0.3.1 `seat.c:402-406`), so no key reached Cage or sunday-ui. INFERRED for
  that boot (its journal was not readable), PROVEN as a mechanism: with no data,
  libxkbcommon fails with "Couldn't find file rules/evdev".
  **Fix:** the sunday-ui package selects xkeyboard-config (2.38), installed where
  libxkbcommon looks (`DFLT_XKB_CONFIG_ROOT` is `/usr/share/X11/xkb`). PROVEN
  against the image's data (with the build host's libxkbcommon): the default keymap
  (evdev, pc105, us) compiles, and Ctrl+Alt+F1/F2/F3 give
  `XF86Switch_VT_1/2/3`, the keysyms Cage switches VTs on (`seat.c:265-269`).
- **The clock shows UTC** until a time zone is chosen: `/etc/localtime` is `Etc/UTC`
  (`BR2_TARGET_LOCALTIME`), and the clock says so. Pressing it asks for a city or a country
  (2026-12-14, not the user's choice yet). The zone is kept in the file `time-zone` of
  sunday-ui's state directory, so a powerwash forgets it. Sunday asks no service on the network
  where the device is. The log stays in UTC.
  **Correction (2026-12-30):** on the device no zone but UTC could be chosen: "failed to find time
  zone" (user report). Buildroot makes `/usr/share/zoneinfo/America` and the other folders links into
  `posix/`. jiff takes a link for a file and skips `posix`, so its search (`TimeZone::get`) found none
  of the 418 zones, PROVEN with the released image's data. The test used the build computer's data,
  which has no such links. The clock now reads the zone's file itself, from where the list of zones
  comes from (`zones::data`).

## D24: Sign-in is a touch on a security key, through aut.hair (2026-12-12)

**Decisions (user, 2026-12-11):** sign in to compute-agent-server with a hardware
security key. The key alone is enough: no PIN, so that older U2F-only keys work, and
no password. One touch a day. Sunday asks for the email once and remembers it. This
replaces the pairing code and the password form that were still candidates.

- **The server's part** is in aut.hair v1.9.0: people register keys in their profile,
  `GET /passkeys/login/options` and `POST /passkeys/login` sign them in, and an
  administrator can mark an app as trusted, which skips its consent page.
  compute-agent-server needed no change.
- **What Sunday does** (`ui/src/signin.rs`): the same requests a browser makes. It
  opens the server's `/auth/login`, follows it to the provider's login page, has the
  key sign the challenge, posts the answer, and follows the way back, which ends with
  the server's `session` cookie. It makes the checks a browser makes: HTTPS only
  (plain HTTP on `localhost`), and a page can only use keys registered for its own
  domain.
- **What is kept:** the email and the server's session cookie, in
  `/var/lib/sunday-ui/account.json` (mode 0600 in a 0700 directory). The session lasts
  24 hours, set by compute-agent-server. The provider's own cookies are thrown away
  after each sign-in, so the next one needs a touch again. A powerwash removes all of it.
- **The key** is driven by Firefox's `authenticator` crate (`ui/src/key.rs`), which
  speaks both FIDO2 and U2F over USB. A key whose owner set it to always ask for a PIN
  is refused with a message.
- **Access to the key:** udev marks FIDO devices (`60-fido-id.rules`), and its
  `uaccess` rule gives the user of the active seat session access to them. systemd
  installs that rule only when built with libacl, so the image now has
  `BR2_PACKAGE_ACL`. While another virtual terminal is showing, sunday-ui has no
  access.
- **The server's address** is in `local/server.env`, outside git, and is installed as
  `/etc/sunday/server.env`. Since D33 an image can leave it out, and the device asks.
- **Machines** come from `GET /api/status`, asked every 5 seconds. No WebSocket is
  needed until there are sessions to open.
- **Failures:** after 15 s without an answer the screen says which host can't be
  reached (D21), and retries go on at 2, 4, 8, 16 and then every 30 s. Anything that
  trying again can't fix stops with the reason and a button.
- **Different from the design system's SignIn page:** no PIN step and no pairing code;
  an email field; no device name, since a device has no name of its own yet. The
  connecting ring turns in 30 steps a second, each a drawing of its own (2026-12-12; until
  then it stood still, and the user took that for a screen that hangs). `title-lg` is drawn
  without its -0.01 em letter spacing, which the text renderer can't do.
- **"Use a different email" never has the focus unasked.** A YubiKey can also act as a
  keyboard that types a code and Enter when it is touched, which would press it.
- **PROVEN (2026-12-12), with a software key** in place of the USB one, against aut.hair
  v1.9.0 and compute-agent-server v0.2.0 in containers: sign-in, the session surviving
  a restart, an unregistered key, an app that isn't trusted, and a server outage.
- **Shown on the device (2026-12-12, user report):** signing in through aut.hair, and the
  list of machines.
- **Sunday's name:** it calls itself `Sunday/<version> (Linux <architecture>)` in the
  `User-Agent` of every request. aut.hair's list of sign-ins shows the system and the
  browser it recognises in that name. It knows "Linux" but not "Sunday", so it shows
  "Linux - Unknown" (PROVEN with aut.hair's own code, run locally). Showing "Sunday"
  needs a change in aut.hair.

## D25: The built-in touchpad needs its I²C chain in the kernel (2026-12-12)

The user found no working pointer on the device. No image so far could have had one.
- **PROVEN, from `sunday-report-20261209-015728.txt`:** the touchpad is `PIXA3854`
  (`PNP0C50`, HID over I²C). Its controllers are PCI `8086:51e8` and `51e9`, with no
  driver bound, and its pins belong to `INTC1055`. The list of input devices has no
  pointer, and the firmware has switched the PS/2 mouse port off.
- **The fragment now sets**, all built in: `X86_INTEL_LPSS`, `MFD_INTEL_LPSS_PCI`,
  `I2C_DESIGNWARE_CORE`, `I2C_DESIGNWARE_PLATFORM`, `PINCTRL_TIGERLAKE`, `I2C_HID_ACPI`
  and `HID_MULTITOUCH`. The PCI and ACPI IDs above are in those drivers' tables
  (`drivers/mfd/intel-lpss-pci.c`, `drivers/pinctrl/intel/pinctrl-tigerlake.c`).
- **Shown on the device (2026-12-12, user report):** the pointer moves and pressing the
  touchpad clicks. `sunday-report-20261212-035807.txt` shows a clickpad with libinput's
  "button-areas": a press in the bottom right corner is a right click, which no button
  takes.
- **Tapping clicks too (user decision, 2026-12-12).** libinput leaves tapping off unless
  the compositor turns it on (`tp_tap_default`, `src/evdev-mt-touchpad-tap.c`), and Cage
  has no setting for it. Two pull requests for it were closed (cage-kiosk/cage 188 and
  534), so Sunday patches Cage (`patches/cage/0001-*`). One finger is the left button, two
  the right one, three the middle one. Cage logs "Enabled tap-to-click on" with the name
  of the touchpad.
- **Pointer shapes:** the image had no pointer theme, so there was only Cage's arrow. The
  package `adwaita-cursors` installs the pointers of GNOME's Adwaita theme 51.0, without
  its icons, as the default theme. Buildroot's own `adwaita-icon-theme` needs GTK 3.
- **Pointer size:** 36 pixels, which is 24 at Sunday's scale of 1.5, from `XCURSOR_SIZE` in
  `sunday-ui.service`. Cage ignored that variable and drew its own arrow at 24 until
  sunday-ui took over, so it has a second patch (`patches/cage/0002-*`).
- **Checked on a build host (2026-12-12)** with the image's own Cage: the arrow, the hand
  over networks and buttons, the text pointer over the password field, both sizes, and
  joining a network with presses and releases sent at once, as a tap makes them.
- **Shown on the device (2026-12-12, user report):** tapping clicks, and the pointer takes
  its shapes.

## D26: Wi-Fi is chosen on Sunday's own screens, through iwd (2026-12-12)

Sign-in needs the network, so a device without one was stuck at a screen that could not
help. Sunday now has the design's Wi-Fi screens (`ui/src/networks.rs`).
- **When the list opens by itself:** before sign-in, with no network: at once if none of
  the networks in range is known, otherwise after 15 s, because iwd joins known ones by
  itself. It closes when a network comes. At any other time, the network item in the top
  bar opens it, and a "No network." banner offers it after 15 s offline.
- **iwd does the work.** `ui/src/wifi.rs` uses iwd's D-Bus API, and gives it the password
  when it asks. iwd keeps the password in `/var/lib/iwd`, so a powerwash removes it.
  sunday-ui itself saves and logs no password.
- **Rights:** iwd's D-Bus policy admits root and the groups `wheel` and `netdev`. The user
  `sunday-ui` is in `netdev`, which has no other use in the image.
- **Cable:** a connected network cable counts as a network. The top bar then says
  "Wired network".
- **A saved password that no longer works (PROVEN, iwd 3.12 `src/station.c`):** iwd asks
  again for a WPA2 network. For WPA3 it keeps using the saved password and never asks, so
  nothing on the screen could ever join that network. Sunday therefore asks for the
  password itself when a known network was refused, and has iwd forget the network before
  it joins with the new one. If that join fails too, the network stays forgotten, and
  choosing it asks for the password.
- **When the network returns** during an outage, sign-in and the machine list try again at
  once (D21).
- **Different from the design:**
  - A failed join says "Couldn't join Bramble. Check the password and try again." The
    design says the password is wrong, but iwd reports a wrong password and any other
    failed connection with the same error (`net.connman.iwd.Failed`).
  - "Other network…", for hidden networks, has a panel for the name, made like the one for
    the password. The design has none. It has no icon for a wired network and no scrollbar
    either: the wired item has only words, and the scrollbar is a thin line in the list's
    margin.
  - Enterprise and WEP networks are listed but can't be chosen, and say why.
- **Checked on a build host (2026-12-12)** against a stand-in iwd
  (`ui/examples/fake-iwd.rs`), with keyboard and mouse: joining, a wrong password, a hidden
  network, a known network, a known WPA3 network whose password changed, a list longer
  than the screen, no adapter, and no iwd.
- **Shown on the device (2026-12-12, `sunday-report-20261212-035807.txt`)**, with the real
  iwd: a join that the access point refused, then the password again, and a WPA3 network
  joined.
- **Not shown yet:** the Caps Lock line lit by a real keyboard, and on the device, a saved
  network whose password changed.

## D27: When sunday-ui ends, the screen says so and offers to start it again (2026-12-12)

sunday-ui doesn't restart by itself (D23), so when it ended, tty1 stayed empty, with
nothing to press. The user's requirement is that no dead end can be reached (2026-12-12).
- **`sunday-ui-stopped.service`** starts however sunday-ui ends (`OnFailure=` and
  `OnSuccess=`). It shows "SUNDAY STOPPED" on tty1 with the end of the log, and Enter
  starts sunday-ui again. Like the powerwash question (D15), it is plain console text, so
  it doesn't depend on the graphics that may have failed.
- **Why it asks** instead of restarting: a fault that comes back at once would otherwise
  loop, with nothing to read. Neither unit has a start limit, so asking again always works.
- **A damaged `account.json`** would stop every start. sunday-ui ends with status 65 for
  that (`DAMAGED`, `ui/src/account.rs`), and the screen then also offers to delete the
  file, by typing `forget`. Nothing is deleted without that.
- **How it knows:** Cage ends with its client's exit status, and the script asks
  `systemctl show`. systemd has `$MONITOR_*` variables for this, but leaves them out when
  one unit is both `OnFailure=` and `OnSuccess=` of another
  (`service_get_triggering_service`, systemd 262).
- **Where the log is:** logind moves Cage, and so sunday-ui, from the service into the
  scope of its session, so `journalctl -u sunday-ui` has nothing that they print (PROVEN,
  `sunday-report-20261212-035807.txt`). The service names its output `sunday-ui`
  (`SyslogIdentifier=`): use `journalctl -t sunday-ui`. The first image with this screen
  (`7a622db`) searched by the unit, and shows no useful log.
- **Checked on a build host (2026-12-12)** with the same script and units under a user's
  systemd 255 and a pseudo-terminal, with the program in a scope of its own: a crash, nine crashes in a row, Ctrl+C and Ctrl+Z, a
  wrong answer, a clean end, a damaged file kept and forgotten, and a start from elsewhere.
  Status 65 was checked with the image's own Cage.
- **Not shown yet:** the same on the device, on tty1 with logind's session.
- **What it doesn't cover:** a sunday-ui that hangs without ending. The console on tty12 (tty2 until
  2026-12-12, D28) is the way out of that.

## D28: Terminals: the machine's own login, through compute-agent-server, on F2 to F11 (2026-12-12)

The first kind of session. The user's decisions behind it:
- **Every session goes through compute-agent-server and its agents.** Connecting to a
  machine by SSH was rejected, because it would go around the server.
- **The machine's own `login` asks who is there.** The agent starts `login` for the account
  that Sunday names, so the password, PAM and the account's shell are the machine's
  business. `su` from the agent's account was rejected. The user confirmed that `login`
  works so on their Linux desktop, their server and their Mac.
- **Accounts without a password (2026-12-12).** On most of the user's systems root has none, so
  nobody can answer `login` there. Each machine's agent has a list of accounts that it opens
  with `login -f` instead (`shell.passwordless`, empty by default; compute-agent 0.0.58). The
  person's sign-in to the server is what protects those. It gives nobody more than they had:
  the agent's own shell, which the dashboard opens, is root's without a password already. The
  agent names the accounts in its `login` capability, and the picker says when no password
  will be asked for. compute-agent-server needed no change. PROVEN with Ubuntu's `login` in
  the sandbox and a locked root; not tried on a Mac, or with util-linux's `login`.
- **A terminal belongs to its machine.** It goes on while the server, the agent, the
  network or Sunday restart, and Sunday goes back to it.
- **The maintenance login moves to F12**, so that sessions have F2 to F11: ten, where the
  design has eleven.

**What it needs from the server and the agents:** login terminals and the `end` field of
`shell_attached`, which says how much of the output came before. Sunday uses it to leave old
questions from programs unanswered, such as which colours the screen has. Both are there
from compute-agent 0.0.57 and compute-agent-server 0.3.1 (released 2026-12-12). The versions
just before have the terminals but not that field, and Sunday doesn't connect without it.

**How a session runs:**
- systemd holds a socket for each console (`sunday-session@2.socket` to `@11`). Home
  connects to it, which starts `sunday-session@<n>.service`. Home and the session talk over
  that connection, in lines of JSON (`ui/src/session/mod.rs`). Either can end without the
  other: a new Home finds the sessions that run by their directories
  (`/run/sunday-session-<n>`).
- A session is one process with three programs in turn. `sunday-ui connect` opens the
  terminal, or finds the one left open, while Home is still on the screen. If that fails,
  Home says why and nothing switches. Then it switches to its console and becomes Cage,
  with `sunday-ui terminal` inside. Cage can't come first, because it waits for its console
  to be shown.
- **Why not from Home's own Cage:** a session that hangs or crashes would take Home along,
  and Ctrl+Alt+Fn is Cage's and logind's work already (D8).
- **`FlushPending=yes` on the sockets:** a session that ends before it takes the connection
  would otherwise be started for it again, for ever. The price is that a connection made
  while a session is ending is closed unheard, so Home waits until the old one is gone and
  tries up to three times (`ui/src/sessions.rs`).
- When a session ends with its console on the screen, `sunday-session-over` shows Home.
- **Switching consoles** is logind's `SwitchTo`. PROVEN (systemd 262, `logind-polkit.c`):
  without polkit, which the image doesn't have, any user may call it.

**The terminal itself** is `alacritty_terminal` 0.26, which reads what programs print and
keeps the grid, drawn by a widget of Sunday's (`ui/kit/src/terminal/`). Lines, blocks, braille
and prompt arrows are drawn in whole pixels, because no font fits a cell well enough.
Atkinson Hyperlegible Mono has no arrows, Greek, Cyrillic or symbols, so DejaVu Sans Mono
has those. **A machine can't read Sunday's clipboard**, but can write to it (OSC 52).

**What Sunday keeps:** the account used on each machine, in `account.json` with the email.
Never a password. A machine's row has "Account…" beside "Terminal" once there is one, to
change it before opening.

**A terminal that has ended is no answer (2026-12-12).** On the device, opening a terminal
waited 20 seconds and then said "the server doesn't answer". PROVEN in the sandbox, with the
same words and the same 20 seconds: the terminal had already ended when Sunday attached. The
server says so with `shell_closed`, forgets the terminal, and leaves the `shell_detach` that
follows unanswered; Sunday listened only for that answer. Now:
- One that was left open and has ended is passed over: Sunday takes the next one, or starts a
  new one. An agent keeps ended ones for an hour, and `login` ends by itself after 60 seconds
  without a password, so an attempt that fails leaves one behind.
- When a new one ends at once, Home shows the last line it printed.
- A terminal that was started for nothing is closed, also when the person cancels before the
  server has named it.

INFERRED, not seen: which of the first two it was on the user's machines.

**Where it differs from the design:** the picker asks for the account as well. It opens in
the middle of the screen. Over a session there are three notices the design doesn't have:
reconnecting, signed out, and ended.

**Checked on a build host (2026-12-12),** with the real server, agent and Ubuntu's `login`,
the image's own Cage, and stand-ins for systemd's sockets and logind: signing in, nano and
`top`, the mouse, copy and paste, scrolling back, box drawing at scale 1.5, the agent and the
server killed while output ran, Home ended and started while a session ran, a session killed
and taken up again, a login that timed out, and ending one from Home. The real units were
tried under a user's systemd 255, with the program replaced.

**Not shown yet:** any of it on the device, with logind, two Cages on one GPU and the wgpu
renderer; a Mac; and the user's own server.

**Left out:** a clipboard shared between sessions, and characters that neither font has, such as emoji and
Chinese.

## D29: Rebase is an app on Sunday, built with Sunday's own parts (2026-12-13)

User decisions: Rebase, their editor for the same machines, comes with Sunday and is opened
from Home. It is ported to Rust and iced in a branch of its own repository. Sunday owns
signing in.

**The shared library.** What both need is in `ui/kit` (`sunday-kit`): the look, the server's
address and WebSocket, and who is signed in. Rebase builds against it by its path.

**Rebase keeps its own look (user decision, 2026-12-14).** It has a design system, described
in its repository (`.claude/agents/rebase-ux-design-system.md`), and the port follows that
one, not Sunday's. From the kit it uses the keyboard's ring, in its own colour.

**Switching between Rebase and Home.** The user asked for a way. Rebase is one more session
(D28): Home starts it, it gets the next free console, and its tile is always the second, also
while it doesn't run. From Rebase, a Home button shows Home's console with logind's
`SwitchTo`, as Ctrl+Alt+F1 does, and Rebase stays as it is.

Unlike a terminal, Rebase knows nothing of sessions. `sunday-ui connect` stays as the parent
of its Cage, tells Home how it is, and ends it when Home says so (`ui/src/session/program.rs`).
So Rebase needs nothing of the protocol between Home and its sessions, and a crash of it is
still said on Home. If the parent ends, the kernel ends Cage too. The price is one more small
process while Rebase runs.

**Checked on a build host (2026-12-13),** with the image's own Cage, the real server and
agent, and stand-ins for systemd's sockets and logind: opening it, its Home button, going
back to it, closing it from Home, killing it, and killing its parent. Not yet on the device.

**In the image:** the package `rebase` builds the folder that `local/rebase` links to, because
the port isn't published. `sunday-ui` selects it, since Home offers it. The build stops if
the link is missing.

**Changes that aren't saved (2026-12-14).** Rebase changes files now, and closing it loses what
wasn't saved. It says which files those are, over a pipe that its parent hands it
(`ui/kit/src/unsaved.rs`), each time they are others. The parent passes it on to Home in its
report. Rebase's tile says how many there are, and closing it names them and offers to show
Rebase, where they can be saved. Home doesn't save them itself: that can fail, or something
else can have changed the file, and only Rebase can show that.

The power menu asks too, before it restarts the device or switches it off (D30). Nobody is
asked when Rebase crashes.

**Terminals in Rebase (2026-12-14).** They are the kit's (D28), in Rebase's tabs and look. The
user wanted them plain, as today's xterm. Decided while building it, not by the user:
- Closing a tab ends its terminal. Closing Rebase doesn't: it goes back to them when it starts.
- A terminal can only be followed from one place, and Home's Terminal goes to the last one that
  was left open. So that it doesn't take one of Rebase's, Rebase keeps a list of its own in the
  state directory (`kept-terminals.json`, `ui/kit/src/terminal/kept.rs`), and Home passes those
  over. If the list can't be read, Home says so and opens nothing.
- Rebase takes the account from its own list, else the one that Home used last there
  (`Access::login`). It doesn't write to Home's.

PROVEN on a build host with the real server, agent and Ubuntu's `login`: a password and a
passwordless account, the agent and the server killed while a program ran, Rebase ended and
started again, closing a tab ending what ran in it, and Home opening its own beside Rebase's.
Not yet on the device.

**Not decided:** where the library lives once Rebase's port is published. Rebase's repository
is public, and Sunday's has no remote, so nobody else could build the port as it is now.

## D30: The device can be locked, and sleeps and switches off from its own screens (2026-12-14)

**User decisions:** the security key unlocks. There is a locked state of its own, for when
somebody walks away from the device.

**What it does.** These are choices made while building it, not the user's:

| | |
|---|---|
| Locks | Lock in the power menu, Super+L anywhere, a time without use that Settings chooses (D36; 10 minutes until then), every sleep, and every start of a device that somebody is signed in on |
| Unlocks | a touch of a key that has signed in on this device, or signing in again |
| Sleeps | Sleep in the power menu, and closing the lid, also on the charger. With another screen connected, the lid does nothing. By itself on battery, when locked or with nobody signed in (D56) |
| The power button | opens the power menu on Home, from any session: Lock, Sleep, Restart, Power off. Pressed again, it closes it. Held, the firmware switches the device off |
| The screen goes dark | after 1 minute on the lock screen, or 10 with nobody signed in. Any key brings it back |
| An empty battery | switches the device off at 3% without the charger, after a countdown of 60 seconds (D21) |
| Volume keys | D31 |
| Brightness keys | 20 steps that look alike (`ui/guard/src/backlight.rs`). They never make the screen dark |

With files open that aren't saved, Restart and Power off ask first and name them (D29). On a
locked device they only say how many.

**What the lock is for.** It keeps out people who pass by. It doesn't protect against somebody
who starts other software on the device or takes its disk: that takes Secure Boot and an
encrypted data partition (D15).

**A guard that runs as root.** `sunday-guard` (`ui/guard/`) holds the consoles, sleeps, restarts
and switches off. Home runs as `sunday-ui`, which may do none of these.
- **PROVEN (linux 7.3.7, `vt_ioctl.c`):** `VT_LOCKSWITCH` makes every later switch of consoles
  fail, also logind's and the maintenance login's, until `VT_UNLOCKSWITCH`. Both need
  `CAP_SYS_TTY_CONFIG`.
- **PROVEN (systemd 262.2, logind):** without polkit, only the user root may ask logind to
  suspend, restart or switch off. That is why the guard is root, with no other right of root's
  than that one.
- While the device is locked, Home's console is on the screen and stays there. Sessions go on
  behind it. Home's lock screen shows nothing of them.
- Home tells the guard that the key was right, over a socket that only Home's user may use. Its
  sessions run as the same user. So a fault in one of Sunday's programs that lets a machine run
  code here could also unlock the device. Nothing that runs on the machines themselves can.
- **What it has systemd do (2026-12-15, D36):** a powerwash request and the diagnostics report
  need more than the guard may (EFI variables; mounting a partition and reading every log). So
  the guard asks systemd over D-Bus to start the unit, and waits for how its job ended
  (`ui/guard/src/units.rs`). It holds a reference to the unit while it waits, because systemd
  otherwise forgets a one-shot unit as soon as it has ended. Its job being "done" isn't enough: a
  unit whose conditions aren't met is "done" without having run, so the guard checks that too.
  **PROVEN** (systemd user manager here, 2026-12-15, with trial units): a unit that ran, one that
  failed, one whose condition was false, one that stays active, and one that doesn't exist each
  gave the right answer; without the reference, the first was reported as "not loaded".
  Root may start units without polkit, as it may ask logind (above).
- Two files say how things are: `owned` in `/var/lib/sunday-guard` while somebody is signed in,
  and `unlocked` in `/run/sunday-guard`. With the first and without the second it is locked. So
  neither a crash nor a restart unlocks anything. Home shows nothing before it has heard from the
  guard, and the maintenance login starts after the guard is ready.
- logind waits up to 5 seconds before a sleep for the guard, which locks and gives Home 2 seconds
  to draw the lock screen. So the first thing on the screen after a sleep is the lock.

**Unlocking needs no network.** After a sleep the Wi-Fi isn't back yet, so the server can't be
asked whether a signature is right. Sunday checks it itself. The server never hands out a key's
public half, but an ES256 signature that the server accepted leaves at most four keys that can
have made it. Sunday remembers those at sign-in (`keys` in `account.json`), makes a new random
challenge to unlock, and takes the signature if one of them fits (`ui/src/known.rs`). A stranger's
key knows nothing of the credential, so it can't even answer. Without a network it also can't
learn that the server has ended the session: the device unlocks, and asks for the key again once
the server has said so. A person who signed in before this existed has no keys remembered, and
unlocks once by signing in.

**Sleep in the kernel.** The firmware offers S3 and asks for s2idle (device log, 2026-12-09), so
that is what is used. The arch default config has neither `INTEL_IDLE` nor `INTEL_PMC_CORE`,
which the deep states of this processor and chipset need; both are in the fragment now.
`sunday-report` shows how long the chipset itself slept. If that stays at 0, the battery empties
quickly in a sleep. D58 has what kept it awake.

**The battery (the design's BatteryNotice and TopBar).** Home has it in the top bar and in a
banner. Over a session there is a notice at 20%, at 10%, and while the device is about to switch
off.
- At 3% without the charger, the guard counts 60 seconds and switches the device off. It is the
  guard's, not Home's, so it also happens when Home doesn't run. It writes the time to
  `/run/sunday-guard/power-off-at`, and every program counts down by that. Only the charger calls
  it off. If the device is still on a minute later, the countdown starts again.
- A session fills its console with one program of Sunday's, so the program draws the notice over
  itself. Nothing has to lie over the compositor, which the design had left open. A program that
  isn't Sunday's, as for the desktops and games to come, will need another way.
- The notice for "low" shows only as the battery falls that low, for 10 seconds. A program that
  starts later doesn't repeat it.
- **PROVEN (linux 7.3.7, `drivers/acpi/battery.c`):** while the battery isn't ready, as it can be
  right after a sleep, every value is `ENODEV`. So a failed reading is logged and tried again. It
  ended Home before.
- Left out: the fading in and out.

**Still to verify on the Framework:** all of the guard's work on the device itself. A build host
shows only the decisions (tests) and the screens (with `examples/fake-guard.rs`).

## D31: Home plays the sounds itself, with ALSA's library (2026-12-14)

**The question from D22** was what plays Chime's sounds. These are choices made while building it,
not the user's, who asked for volume keys.

- **`alsa-lib`, and no sound server.** Home is the only program that makes any sound, so there is
  nothing to mix. A remote desktop with sound (D9) will change that, and then something like
  PipeWire has to come. Home would go on as it is: PipeWire can be ALSA's default device.
- Home runs all the time, also behind a session, and it already knows the network, the server, the
  sessions and the battery. It plays the events of D22's table, each as the design's README says
  (`ui/src/cues.rs`). While a session is on the screen, only the battery is heard, and a session
  that has just been connected.
- **PROVEN (linux 7.3.7, `sound/hda/common/codec.c`, `__snd_hda_add_vmaster`):** the driver makes
  one "Master" control, and starts with it off and at zero and everything behind it at full. So
  "Master" is all that has to be set. Home sets it again before each sound, because the card can
  appear after Home.
- **The volume** goes in steps of 10% and starts at 50%, as the design has it. The device remembers
  it, and a powerwash forgets it. The steps are alsamixer's, which sound alike: half is 17 dB down
  on a card like this one. It is the device's volume, not only that of Sunday's own sounds.
- **The volume keys** work everywhere, also on a locked device: the guard reads them, as it does
  the others (D30), and tells Home. Home shows the volume for 2 seconds. Over a session nothing
  shows, because the design lets only the battery draw there.

**Checked on a build host** with a pretend card, through ALSA's library: what the control is set
to, and that what comes out is the sound's file, byte for byte.

**A switch for each family of sounds** is in Settings › Sound since D36. Prompt, the bell of a
terminal, is silent. Also left out: USB devices that come and go, since
nothing on the screen shows them, and sounds for locking and unlocking, which the table in D22
doesn't have.

**Still to verify on the Framework:** that anything is heard at all. The codec's own driver has
been in the kernel since D17's fourth boot, and nothing has played through it yet. Then whether 50%
is right.

## D32: Sunday's own files are under the MIT licence (2026-12-14)

**Decision (user):** MIT, unless Buildroot requires another.

It doesn't. Buildroot is under GPL 2 or later (`buildroot/COPYING`). That covers Buildroot itself,
which is a submodule here and never changed (D3), and not what is built with it. Patches have the
licence of the program they are for (`buildroot/docs/manual/legal-notice.adoc`); ours are for cage, which
is MIT too.

Passing on an image is another matter: it has programs under the GPL in it, and whoever passes
it on has to offer their sources. Buildroot's manual counts Buildroot itself and the files that
control the build among those.

## D33: The device asks for its server, unless the image names one (2026-12-15)

**Decision (user):** an image can still name the server, and then that one is used. Without one,
the device asks the first time it starts. Release images name none, so that one image serves
everybody.

- **Where it comes from** (`ui/kit/src/environment.rs`): `SUNDAY_SERVER_URL` if it is set, from
  `/etc/sunday/server.env`, which both units read only if it is there (`EnvironmentFile=-`).
  Otherwise the file `server` in the state directory, `/var/lib/sunday-ui/server`. A powerwash
  removes it with the rest of `/var`, and the device asks again.
- **The question** comes after the guard has said whether the device is locked, and before the
  email. The panel and its words follow the sign-in screen's (`ui/src/panel.rs`). The address may
  be typed without `https://`; Sunday adds it. Anything after the host is refused with a reason.
- **What counts as a server:** Sunday opens its `/auth/login` and expects to end up, after the
  redirects, on a page `/login` that answers 200. That is the first step of every sign-in
  (`signin::sign_in`), so a server that passes can at least begin one. Only then is the address
  kept. A server that can't be reached, or answers otherwise, is named with the reason, and the
  field is given back.
- **A kept address that can't be read** is asked for again, with a line that says so. The log has
  why.
- **Sessions and Rebase** read the same state directory (`StateDirectory=sunday-ui` in
  `sunday-session@.service`), so they use the same server.
- **The build** no longer stops without `local/server.env`. If the file is there it must still
  have the line `SUNDAY_SERVER_URL=https://…`. Without it, an earlier build's
  `/etc/sunday/server.env` is removed from the target folder.

The server isn't shown on the sign-in screen of the design system, which says the server is "set
when the device is provisioned". Asking on first start is that provisioning.

## D34: A release has no console login, and root is locked (2026-12-15)

**Decision (user):** the root console on F12 goes in releases only. Development images keep it.

- **How:** `tools/configure` adds `configs/release.fragment` to the board's configuration (D46; README.md,
  "A release image"). It turns off two options and nothing else; the merged configuration
  differs from the development one only in those (checked 2026-12-15):
  - `BR2_TARGET_GENERIC_GETTY` off: no login on tty12.
  - `BR2_TARGET_ENABLE_ROOT_LOGIN` off: root's password in `/etc/shadow` becomes `*`
    (`package/skeleton-init-common/skeleton-init-common.mk`), which nothing can log in with.
- **The trap, and what closes it:** systemd's own preset enables `getty@.service`, and that unit's
  default instance is tty1, which is Home's (D23). Buildroot clears the default only when it has
  a getty of its own (`package/systemd/systemd.mk`). Without one, the image would get a login on
  tty1, which `sunday-ui.service` conflicts with. The overlay's
  `usr/lib/systemd/system/getty@.service.d/00-sunday.conf` clears it in every image; Buildroot's
  drop-in sorts after it and names tty12 in development images. Checked with Buildroot's
  `systemctl --root … preset-all` on a copy of the built target:
  - unchanged, with the getty off: `getty@tty1` enabled;
  - with the drop-in, as a release: no getty;
  - with the drop-in, as development: `getty@tty12`, as before.
- **No other way to a shell:** systemd's getty generator adds logins only on kernel consoles that
  aren't virtual terminals (`src/getty-generator/getty-generator.c`), and Sunday's is tty1. The
  emergency and rescue shells go through `sulogin`, which refuses a locked root unless forced
  (`login-utils/sulogin.c` in util-linux 2.41.5). Forcing it takes the kernel command line, and
  the boot menu can't edit that (`editor no`, D15). Until Secure Boot (D15, H7), a person with
  the device can still boot something else.
- **What goes with it:** recovery on a release is the screen after sunday-ui ends (D27) and
  powerwash. `sunday-report` still asks for `getty@tty12.service`, which a release doesn't have.

## D35: GitHub builds the releases, with their licences and sources (2026-12-15)

**Decision (user):** GitHub builds a release and publishes its files with it. Our copy of
Rebase's editor stays private: its source isn't published, also not as part of a release.

- **When:** a tag `v…` runs `.github/workflows/release.yml`, which makes a draft release. A
  person publishes it. Nothing else runs it, pull requests included (user, 2026-12-15). One of
  GitHub's machines (4 cores, 15 GB)
  built every package but Rebase in 2 h 31 min, using 42 GB of disk (2026-12-14, a trial run
  on the branch `image-trial`); the job may take 5 h 55 min.
- **What is built:** this tree as tagged, with the release fragment (D34), Rebase's `main`, and
  the editor's `trial`, which the job reads with a read-only deploy key
  (`ICED_CODE_EDITOR_KEY`). `versions.txt` in the licences says which commits they were.
- **Checks before anything is kept:**
  - `tools/check-release` reads the root filesystem out of `rootfs.erofs`: root locked, no
    getty enabled, no `/etc/sunday/server.env`, no BusyBox, `/bin/sh` is bash, and its version
    is the tag. On the
    development image of 2026-12-14 it fails the first three, as it should.
  - `tools/check-not-shipped` hashes every Rust file git tracks in the editor and looks for the
    same contents in everything that is published, archives in archives included. It found
    one planted two archives deep, and none among the 108,475 files of the crate licences and
    the sources of bash, systemd and Linux. It reads everything as a stream: its first version
    unpacked each archive into memory, and GCC's source has a sparse test file that grows to
    gigabytes of zeros. The first run on GitHub lost its machine 48 s into this step, after the
    image had been built and checked in 2 h 27 min, Rebase included (run 49434250513,
    2026-12-15). GitHub's log doesn't say why; that version stopped with `MemoryError` on GCC's
    source when held to 6 GB here, and GCC's source comes at that point in the order. Read as a
    stream, GCC's source takes 0.3 GB.
- **What a release has**, each below GitHub's 2 GiB a file:
  - the image, `sunday-<tag>.img.gz`;
  - `-licences.tar.gz`: Buildroot's `legal-info` without the sources (manifests, licence
    files, the configuration), the licences of the Rust crates, the editor's licence, and
    `versions.txt`;
  - `-sources.tar` and `-host-sources.tar`: the sources Buildroot saved, about 1.2 GB and
    0.8 GB (measured on the development build);
  - `-source.tar.gz`: this tree and Buildroot as built. `legal-info` saves neither (it says so
    itself), and Buildroot's manual counts both among what has to be offered;
  - `SHA256SUMS`.
- **Rust crates:** `sunday-ui.mk` and `rebase.mk` vendor the crates, and `legal-info` doesn't
  look at them. `tools/crate-licences` copies each crate's licence files and lists every crate
  with the licence its `Cargo.toml` names. Of the 647 crates of the development build, 70 come
  without a file of their own (iced's crates among them): for those the list has only the
  licence's name.
- **The editor:** its program is MIT, and its licence is in the release. `legal-info` packs
  the folder `local/rebase` leads to, `native/`, and the editor isn't in it: Rebase reaches it
  by a path outside.
- **On a build host,** `legal-info` packs `native/target` too, which made Rebase's archive
  10 GB on 2026-12-15. The release job starts from fresh copies, which have no `target`.

- **The image's version.** `post-build.sh` writes `IMAGE_VERSION` into os-release: what
  `git describe --tags --dirty` says of this tree. That is the tag for a release, and
  `v0.1.0-16-geb556ea` for a development image built 16 commits after it, with `-dirty` for
  uncommitted changes. Without a tag the build fails. The release job fetches the whole history
  for it. `sunday-ui.service` reads os-release, and Home shows the version in the bottom-left
  corner while someone is signed in, as does About in Settings. Before this, About showed
  `ui/Cargo.toml`'s version, which nothing tied to the tag. (Added 2026-12-16.)

## D36: Settings (2026-12-15)

**Decisions (user, 2026-12-15):** everything that can be set lives in Settings, and where the
design has no row for it, one is made like the rest. Light and Dark come later. Settings come in
four steps.

- **Opened** from the Settings item in the top bar, after the date and time, once somebody has
  signed in and the device is open. While Settings show, the item has their fill. Settings close
  by themselves when the person signs out or another signs in.
- **Rows** (`ui/src/settings_page.rs`): Wi-Fi (opens the list of networks), Show the date and
  24-hour time (AppearanceSetting), and under This device: Sound, Lock, Time zone (opens the zone
  picker of D23), Diagnostics report, Powerwash, and About this device (version, name, hardware,
  licences). Wi-Fi isn't there
  without a Wi-Fi device.
- **Settings › Sound:** the volume, the same one as the keys (D31), and a switch and a Play button
  for Attention, Service and Feedback. Chime's System and Prompt families aren't there, because
  Sunday plays none of their sounds. Play plays the family's sound also while it is off, and at
  0% nothing.
- **Keyboard:** each group is one Tab stop and the arrow keys move between its rows, as the
  design says. A Close (or Back) button at the top is also a way out with the mouse, which the
  design doesn't have. Esc goes back one page, and from Settings to Home with the keyboard on
  the Settings item.
- **Kept** in the state directory, so a powerwash forgets them: `appearance` and `sounds`, lines
  of `name on` or `name off`. A setting that isn't written is as it starts (all on). A line that
  is neither, or a name Sunday doesn't know, stops Home, like a damaged `volume`.
- **Account (step 2):** who is signed in, and Sign out…, which asks first (focus on Cancel) and
  says how many sessions close. Signing out ends the sessions, forgets the server's session
  cookie on the device and asks for the same person's key; the email and the keys that unlock
  the device stay. "Use a different email" on that screen is the way to somebody else (user,
  2026-12-15). Sunday has no call that ends a session on the server, so the cookie stays valid
  there until it runs out; the device no longer has it.
- **Server (step 2):** which server the device signs in to. One the image names says so and
  can't be changed. One the device asked for (D33) has Change…: it signs out, ends the worker,
  and asks for the address with the old one in the field. The old one stays kept until another
  one answers, so a restart or a mistyped address leaves the device as it was.
- **Lock (step 3):** how long nobody uses the device before it locks: 5, 15 or 30 seconds, 1, 15
  or 30 minutes (user, 2026-12-15), and no "never". A new device, or one that had 10 minutes
  fixed, starts at **15 seconds** (user). The guard keeps the choice in its state directory
  (`lock-after`), so a powerwash forgets it, takes no other value (`LOCK_CHOICES` in
  `ui/guard/src/lib.rs`), and tells Home what it is when Home connects and at each change.
  Before anybody signs in the screen goes dark after 10 minutes, as before: the choice is the
  person's, and a short one would darken the sign-in screen too. An open device stays lit until
  it locks, also with 30 minutes.
- **Powerwash and the report (step 4):** both are asked of the guard, which has systemd run them
  (D30). Powerwash asks first with the design's PowerwashDialog (focus on Cancel; "Restart and
  ask" in the design's outlined danger style) and only *requests* one: the keyboard decides after
  the restart (D15). Save report writes one onto the `SUNDAY` partition (D19); the row says
  Saving… until the guard answers, then when it was saved, or why it wasn't. One report at a time.
- **A page scrolls** to the row that has the keyboard.
- **The version** About shows is the one in `ui/Cargo.toml`. Nothing checks yet that it is the
  release's tag.

## D37: Game streaming with moonlight-embedded, decoding on the CPU first (2026-12-15)

**User decisions (2026-12-15):** Moonlight comes after Settings, and moonlight-embedded is tried
first, to keep the image small. Of three ways to decode, the user chose to start with
moonlight-embedded as it is, decoding on the CPU, and to measure on the device before anything
else. Machines say themselves that they stream: compute-agent reports it, and nobody types an
address.

**Why the CPU.** PROVEN (moonlight-embedded at commit 9867661 and its release 2.7.1): its VAAPI
and VDPAU paths draw into an X11 window (`src/video/ffmpeg_vaapi.c` includes `va_x11.h` and
`X11/Xlib.h`; `CMakeLists.txt` builds them only with `XLIB_FOUND`). Sunday has no X11, so it
uses SDL (Wayland, under Cage) and FFmpeg's software decoders. Under SDL it asks for H.264 only,
unless told `-codec h265` (`platform_prefers_codec` in `src/platform.c`). The other two ways,
not taken yet:
- a patch of ours that decodes with VAAPI and hands the frames to SDL, which would also bring
  Intel's VAAPI driver into the image;
- moonlight-qt, which decodes on the GPU under Wayland but needs Qt 6.

**The package** (`package/moonlight-embedded/`): release 2.7.1, whose archive has its submodules
(moonlight-common-c with enet, h264bitstream, SDL_GameControllerDB) and no top folder. Built
with SDL and FFmpeg, without X11, CEC and PulseAudio. FFmpeg has only the `h264` and `hevc`
decoders and no programs. avahi is there for its client library, which libgamestream links to;
it would be used only to look for hosts, and Sunday always names the host. No avahi daemon.
FFmpeg's libavdevice, libavformat, libavfilter and libswresample are switched off
(`BR2_PACKAGE_FFMPEG_EXTRACONF`): Moonlight links only libavcodec and libavutil.
- **PROVEN (2026-12-15, build host):** it builds with `COMPILE_OPTIONS "SDL;ALSA"`. What it adds
  to the image, stripped as the image has it and before erofs compresses it, is 12.7 MB, 7.1 MB
  of it libavcodec. The root slot had 138 MB of 512 MB in use. The built `moonlight`, started
  with the image's own loader and libraries, prints its help.

**Where a machine streams from.** compute-agent's `sunshine` capability (compute-agent PR #9,
2026-12-15): on each telemetry tick the agent asks Sunshine for its `serverinfo` on
`127.0.0.1:47989` and reports `address` (the one the machine reaches its server from), `port`,
`hostname` and `gamestreamVersion`. The server passes capabilities through as they are.

**Shown on the device (2026-12-21, user reports):** a stream felt smooth, and its sound worked. The
mouse could only move inside a smaller box when the stream's size wasn't the screen's (D52).

**Still to do:** gamepads, a Settings group for the stream, and measuring CPU use and delay on the
device. Pairing and the Game session are D38.

## D38: Pairing with Sunshine, and the Game session (2026-12-15)

**User decisions (2026-12-15):** pairing belongs to each person, not to the device: somebody
else who signs in here pairs again. The stream starts at 1920x1080 and 60 frames a second, for
now. The address comes from compute-agent (D37), never typed.

**Two of moonlight-embedded's ways are worked around** (`ui/src/moonlight.rs`). PROVEN by
reading 2.7.1's source:
- The PIN that it makes comes from `random()`, which nothing in it seeds (`src/main.c:401`; no
  `srand` anywhere), so every device would show the same ones. Sunday makes the PIN from the
  kernel's randomness and passes it with `-pin`.
- `pair` ends with status 0 when pairing fails (`src/main.c:405-409`). Whether it worked is
  asked with `list` afterwards, which ends with an error unless the device is paired
  (`pair_check`, `src/main.c:231`). What it writes on its error output is shown as the reason.
- Nothing in it limits how long it waits for an answer (no timeout in `libgamestream/http.c`):
  `list` is given 15 seconds. Pairing isn't: it waits for a person, and Home stops it.

**Each person's keys** are in `moonlight/<hash>` in the state directory, where `<hash>` is the
first 16 bytes of the SHA-256 of their email, so the email isn't in the name. A powerwash forgets
them with the rest of `/var`. Keys of people who signed in here before stay until then. Which
machines a person's keys are paired with is in `paired.json` there, so Sunday knows when to pair.
If Sunshine has forgotten the device, `list` fails, and the picker offers "Pair again".

**Home** (`ui/src/games.rs`, a thread of its own). A machine whose agent reports `sunshine`
enabled has a Game button, and the picker (SessionPicker) has Game streaming as a kind, after
Terminal. Choosing it asks what the machine offers. If this person's keys aren't paired with it,
the picker shows the PIN in the design's `code-pairing` style and waits; closing the picker
stops pairing. A lock doesn't (D42). Then it lists the apps, and Open streams the chosen one. A machine without
terminals, as Windows machines are, has only that kind.

**The session** is like Rebase's (D29): `sunday-ui connect` stays as the parent of Cage, with
`moonlight stream -1080 -fps 60 -app <app> -keydir <keys> <address> -port <port>` inside
(`ui/src/session/program.rs`). Ending it from Home ends the stream. Moonlight isn't told to quit
the app on the machine. Its own key to end the stream is Ctrl+Alt+Shift+Q.

**Checked on a build host (2026-12-15),** in a network namespace of its own with the real server,
compute-agent 0.0.60, a stand-in for Sunshine's `serverinfo` and a stand-in for `moonlight`: the
Game button, the PIN, the list after the PIN was "typed", and the stream started with the
arguments above for the chosen app. The unit tests run the pairing and listing against stand-ins
that fail in each of the ways above. Not yet on the device, nor with the real moonlight and
Sunshine.

## D39: Installing Sunday on the NVMe (2026-12-21)

**User decisions (2026-12-21):** the installer erases the whole disk, with nothing kept beside
Sunday. Root slots are 1 GiB (D11). Updates will come from GitHub's releases, in a later change.

**Where:** Settings › This device › Install on this computer (`ui/src/install.rs`,
`ui/src/settings_page.rs`). The row says why there's nothing to do when the computer has no NVMe
disk, has more than one, or already runs Sunday from it. Otherwise it names the disk by its model
and size. A dialog says what is erased and asks for the word `install`, as the powerwash asks for
`powerwash` (D15). Only the person signed in, with the device unlocked, can start it. The guard
has systemd start `sunday-install.service`, one at a time (`ui/guard/src/watch.rs`), and shows
what `/run/sunday-install/why` says if it fails. Once it is done, the row says to take out the
stick and restart.

**What `rootfs-overlay/usr/libexec/sunday-install` does,** as root:
1. Finds the target: the only `nvme*n*` disk, which must not hold `/` and must have nothing
   mounted. Any other case stops with the reason.
2. `systemd-repart --empty=force --seed=random` with `install.repart.d/`: the ESP (256 MiB,
   vfat), root A (1 GiB, a block copy of the root Sunday runs from, `CopyBlocks=auto`, read-only),
   root B (1 GiB, labelled `_empty`, as systemd-sysupdate expects), and `sunday-reports`
   (256 MiB, Microsoft basic data). It formats `sunday-reports` itself as FAT32 named `SUNDAY`:
   repart takes a vfat label from `Label=` cut to 11 characters, which gave `SUNDAY-REPO`
   (`VolumeLabel=` is for LUKS only).
3. Copies the stick's ESP, without its `loader/random-seed`, and writes the boot entries with the
   new root A's PARTUUID (D12).
4. `bootctl install --variables=yes --random-seed=yes`, which puts the NVMe's boot loader first in
   the firmware's boot order (`bootctl(1)`; `insert_into_order` in `src/bootctl/bootctl-install.c`).

The data partition isn't made by the installer: the NVMe's first boot makes it from
`/usr/lib/repart.d/`, as the stick's first boot does (D13).

**`/var` comes from the disk Sunday runs from.** With Sunday on both, two partitions are named
`sunday-data`, and `/dev/disk/by-partlabel/sunday-data` names whichever udev saw last. `var.mount`
now mounts `/dev/disk/by-root-disk/sunday-data`, a link that
`rootfs-overlay/usr/lib/udev/rules.d/61-sunday-data.rules` makes only on the disk holding `/`.
PROVEN by reading systemd 262: after the initrd (or with none), udev's blkid marks the disk that
holds `/` with `ID_PART_GPT_AUTO_ROOT_DISK=1` (`src/udev/udev-builtin-blkid.c`, `find_gpt_root`;
NEWS for 258), and `60-persistent-storage.rules` copies a disk's `ID_*` onto its partitions.
`udevadm verify` accepts the rule. The build host's udev (systemd 255) doesn't set the property, so
it can only be seen on the device.

**Checked on the build host (2026-12-21):**
- The image's `systemd-repart`, run on an 8 GiB file with `install.repart.d/` and `rootfs.erofs`
  as the root to copy: four partitions in order, with new UUIDs; root A equal to `rootfs.erofs`
  block for block; the ESP vfat; `mkfs.vfat -F 32 -n SUNDAY` gives the label `SUNDAY`.
- `sunday.img`: the boot entries name root A's PARTUUID; root A equals `rootfs.erofs`.
- The Settings row, the dialog, and installing, failed and done, against a stand-in guard
  (`ui/examples/fake-guard.rs`, `installed` and `uninstalled`).

**First try on the device (2026-12-21, `sunday-report-20261221-201522.txt`): it failed twice,
and showed a worse fault.**
- The reason it gave: "the stick's ESP (/dev/sda1) can't be mounted". PROVEN from the journal:
  `sda1: Can't mount, would change RO state`. systemd's gpt-auto generator had mounted that ESP at
  `/boot`, read-write (an automount), and the kernel won't mount one file system read-only and
  read-write at once. `sunday-install` now mounts it read-write; it still only reads from it.
- Worse: the NVMe's root A had the stick's root's PARTUUID (`92f58b4f-…`), so `root=PARTUUID=`
  named either again. PROVEN in systemd 262: repart gives a partition it copies the UUID of the
  partition it copies from, unless one is configured (`src/repart/repart.c`,
  `context_open_copy_block_paths`: "When copying from an existing partition copy that partitions
  UUID if none is configured explicitly"), and `--seed=random` doesn't change that. The check on an
  image file above couldn't show it: a file has no partition UUID. `sunday-install` now copies
  `install.repart.d` to `/run/sunday-install/repart.d` and adds `UUID=` with a new UUID to root A.
  Checked with the image's repart on a file: root A gets exactly that UUID.
- Root A is now named `sunday_%A`, the version (D41). The stick's is named the same way
  (`genimage.cfg`).

**Still to check on the device:** that it installs and the NVMe starts Sunday; that
`/dev/disk/by-root-disk/sunday-data` names the NVMe's partition with the stick still in; and the
boot order afterwards.

**Not decided:** on an installed computer, `sunday-report` writes onto the NVMe's own `SUNDAY`
partition (D19), which can't be carried to another computer.

## D40: A release publishes a signed update (2026-12-21)

**User decisions (2026-12-21):** updates come from GitHub's releases (D39). I made the signing
key, with the user's go-ahead: Ed25519, "Sunday releases", fingerprint
`268310C5BEFFC6DF18C41AAEC8D9D81706AAF46B`, no passphrase, so that the workflow can use it
unattended. Its private half is the repository secret `RELEASE_SIGNING_KEY`, with one backup that
the user keeps; the image carries the public half
(`rootfs-overlay/usr/lib/systemd/import-pubring.pgp`). Losing the key means a new one and every
installed computer flashed again, since they trust only this one.

**What a release has besides the image** (`tools/update-files`, run by `release.yml`), in the shape
systemd-sysupdate reads (`sysupdate.d(5)`):
- `sunday_VERSION_UUID.root.xz`: `rootfs.erofs`, for the empty root slot. UUID is the partition
  UUID the slot gets (sysupdate's `@u`), picked for each release, so the boot entry can name it.
  xz because, PROVEN on the 2026-12-21 image, it makes 146 MB into 78 MB; gzip -9 gives 116 MB and
  zstd -19 92 MB.
- `sunday_VERSION.bzImage`: the kernel, for the ESP.
- `sunday_VERSION.conf` and `powerwash_VERSION.conf`: the boot entries.
- `SHA256SUMS` (binary mode, as the manual asks) and `SHA256SUMS.gpg`, its detached signature.

VERSION is the tag, which `check-release` has already found in the image's `IMAGE_VERSION`.

**Signing happens in the publish job,** on a runner that has only downloaded the build job's
files. The build job runs the build scripts of every package with sudo, so the key never goes
there. The job checks `SHA256SUMS` against the files first, then checks the signature against the
keyring in this tree, as a device will. `check-release` makes sure that the image carries that same
keyring and that `/etc/systemd` has none of its own, which updates would also trust. Rehearsed here
(2026-12-21) with the step's own script under `bash -eo pipefail`: it signs, and it fails without
the secret, when a file has changed since `SHA256SUMS`, and with another key.

**Boot entries carry the version (since 2026-12-21).** `sunday-boot-entries DIR ROOT_PARTUUID
VERSION` writes `sunday_VERSION.conf` and `powerwash_VERSION.conf`, which start
`/sunday_VERSION.bzImage`, for the stick (post-image.sh), the installer and the release. Two
versions' entries can then sit side by side. PROVEN by reading systemd-boot 262 (`src/boot/boot.c`,
`boot_entry_compare` and `config_find_entry`): entries with the same `sort-key` are ordered newest
version first, those without tries left go last, and `default sunday_*` in `loader.conf` takes the
first that matches and has tries left. `sunday-powerwash` sorts after `sunday`, and a powerwash's
entry never matches the default. A version has no `_`, which ends it in a name, and no `+`, which
starts boot counting's tries.

**Checked on the build host (2026-12-21)** with its own systemd-sysupdate (255), from a folder of
the files to folders standing in for the slot and the ESP: all four are one version; the root
unpacks to `rootfs.erofs` exactly, the kernel lands as it is, and the entry is installed as
`sunday_VERSION+3-0.conf`. The device's own sysupdate (262) is the next step, with the rest of the
updater.

**For the updater, found while reading:** the image's systemd has no curl (`HAVE_LIBCURL 0`) and
unpacks only gzip (`HAVE_XZ 0`), so the updater needs libcurl and xz in systemd, and `gpg`, which
`systemd-pull` runs to check the signature (`src/import/pull-common.c`, `verify_gpg`). sysupdate
never writes `loader.conf`, so a computer installed before this change keeps `default sunday.conf`
and has to be installed again. A release is found at `releases/latest/download/`, which is the
newest published release, never a draft; `systemd-pull` follows the redirect
(`src/shared/curl-util.c`, `CURLOPT_FOLLOWLOCATION`).

## D41: Installed computers update themselves (2026-12-21)

**User decision (2026-12-21):** the image should carry what it needs to update itself from now on,
so that a computer installed now doesn't have to be installed again for updates.

**What is in the image:**
- systemd's sysupdate, and its importd for `systemd-pull`, which downloads with libcurl and unpacks
  xz (`BR2_PACKAGE_SYSTEMD_SYSUPDATE`, `BR2_PACKAGE_SYSTEMD_IMPORTD`; PROVEN: systemd 262 builds
  `systemd-pull` only with importd, `src/import/meson.build`). gnupg2, whose `gpg` `systemd-pull`
  runs to check `SHA256SUMS.gpg`. importd installs systemd's own keyring at
  `/usr/lib/systemd/import-pubring.pgp`; Sunday's overlay replaces it, and `check-release` fails if
  it didn't.
- `/usr/lib/sysupdate.d/`: four transfers from
  `https://github.com/austinkregel/Sunday/releases/latest/download`, the newest published release
  (D40). `10-root` writes `sunday_VERSION_UUID.root.xz` into the root slot labelled `_empty`, names
  it `sunday_VERSION` and gives it that UUID; `20-kernel` and `30-powerwash` write the kernel and
  the powerwash entry into the ESP; `40-entry` writes the boot entry last, with 3 tries. Each keeps
  2 versions, and never removes the one running (`ProtectVersion=%A`).
- `systemd-sysupdate-update.timer` is enabled (`timers.target.wants`; systemd's presets don't).
  It doesn't restart the computer: the new version starts at the next restart.
- **Once a day (user decision, 2026-12-21:** upstream's every 2 hours is too often for an OS).
  `systemd-sysupdate-update.timer.d/50-sunday.conf` clears upstream's triggers (15 minutes after
  start, every 2 hours, Saturdays; an empty assignment resets them all, `systemd.timer(5)`) and
  sets `OnCalendar=daily` with up to a day's delay, fixed for each computer (`FixedRandomDelay=`),
  so each one checks at its own time of day. Upstream's `Persistent=yes` stays: a check missed while
  the computer was off runs once it starts. `systemd-analyze verify` (the build host's, 255)
  accepts the timer with the drop-in; when it fires on the device is still to see
  (`systemctl list-timers`). **Wrong until D53:** the missed check did not run at the start.
- **When a new version counts as good:** `boot-complete.target` requires `sunday-ui.service`
  (`boot-complete.target.d/50-sunday.conf`). Then `systemd-bless-boot` drops the entry's tries.
  A kernel or root that never gets that far uses up its 3 tries, and systemd-boot starts the
  version before (D40 on its ordering). A screen that starts and then fails still counts as good.
  Upstream's `systemd-boot-check-no-failures` was not used: any failed unit would count, such as an
  install that was refused.

**Root slots are named for their version** (`sunday_VERSION`), on the stick (`genimage.cfg`) and
from the installer (`Label=sunday_%A`), as sysupdate names the slots it writes. A slot whose name
doesn't fit `sunday_@v` isn't one of its versions. INFERRED from `sysupdate.d(5)` (only matching
partitions are versions; `_empty` marks a free one), not tried: with one root called
`sunday_root_a`, the first update would fill the empty slot and the second would find none it may
empty. A GPT name has 36
characters, so a version has at most 29 (`sunday-boot-entries` refuses longer ones).

**Every image updates, the stick too.** A development image's version is a commit after the newest
tag (`git describe`), so a published release replaces it only once a newer tag is published. Before
any release has update files, the update service fails each time it runs: `SHA256SUMS` isn't there.

**The read-only flag.** `ReadOnly=yes` on the root transfer does nothing in systemd 262: PROVEN
from `src/sysupdate/sysupdate-transfer.c` and `sysupdate-partition.c`, it is applied while the slot
has sysupdate's "pending" partition type, which has no read-only flag, and the install step sets
only the label and type. `PartitionFlags=0x1000000000000000` (bit 60, read-only) is applied
whatever the type. Seen in the rehearsal below: without it the slot had no flags, with it
`GUID:60`, as the installer's root A has.

**Checked on the build host (2026-12-21):**
- The image's repart with the installer's definitions names root A `sunday_VERSION` and gives it
  the added UUID.
- A rehearsal with the image's own `systemd-sysupdate` and `systemd-pull` (262), in a user and
  mount namespace, with the image's keyring where they look for it. A local web server stood in
  for GitHub and served `tools/update-files`' files and a `SHA256SUMS.gpg` made with the release
  key. The target was the disk image repart made, with the ESP's folders standing in.
  - First update: the signature was checked ("Good signature from Sunday releases"); the root went
    into the `_empty` slot, named `sunday_VERSION`, with the UUID from the file's name and
    `GUID:60`; it equals `rootfs.erofs`; the kernel, the powerwash entry and
    `sunday_VERSION+3-0.conf` were written, the entry naming that UUID.
  - A second, newer version: the older slot was emptied and written, and two versions remained,
    in the slots and in the ESP.
  - Not covered there: `ProtectVersion=%A` (the build host's os-release has no IMAGE_VERSION),
    the ESP found through `/boot`, GitHub's redirect, and boot counting. They need the device and
    a published release.

The row in Settings that looks for one now is D50.

## D42: A pairing isn't lost to the lock (2026-12-24)

**What happened (user, 2026-12-24):** the device locked itself after 15 seconds while its PIN was
being typed into Sunshine. The code was gone, and Sunshine took no other: it was "already in a
pairing attempt" with the device.

**Why.** PROVEN by reading the sources:
- Locking closed the picker, and closing the picker kills `moonlight pair` (D38).
- Sunshine since v2026.906 keeps a pairing it waits for, for 5 minutes, and refuses another with
  the same `uniqueid` ("A pairing session with this uniqueid already exists"; `src/nvhttp.cpp`,
  `insert_pair_session`). Closing the connection doesn't end it.
- moonlight-embedded always uses the same one, `0123456789ABCDEF`. It keeps one in
  `uniqueid.dat`, but compares what `fread` returns with 16 where it returns 1
  (`libgamestream/client.c:95`), so it never uses what it reads.

**What Sunday does now:**
- **While the PIN shows, the device doesn't lock itself,** for 5 minutes at most, which is how long
  Sunshine takes it. After that it locks as always. Home says so to the guard (`Ask::Pairing`,
  `PAIRS_WITHIN`). Super+L, Lock in the power menu and closing the lid lock it as before.
- **A lock doesn't stop a pairing.** The lock screen doesn't show the PIN. Unlocked, the picker is
  there again with the same one, or with what the machine offers if it was typed in meanwhile. If
  somebody else signs in to unlock the device, the pairing stops.
- **A pairing that is stopped is withdrawn from Sunshine** (`Moonlight::withdraw`), and so is any
  that is left when a new one begins, as after a restart in the middle of one. It is a request for
  `/pair` with the `uniqueid` and nothing else: Sunshine since v2026.906 gives up the pairing then.
  v2026.516 and v2025.924 answer that they don't understand it, and let a new pairing take the
  place of the old.
- Moonlight on other devices uses the same `uniqueid`. If two devices pair with one Sunshine at the
  same time, the second ends the first's attempt, where it was refused before.

**Checked on a build host:** the tests, with a stand-in for Sunshine that takes the requests. Not
yet with a real Sunshine, nor on the device.

## D43: Bluetooth, for gamepads only (2026-12-24)

**Decided:** Sunday has Bluetooth so that games streamed with Moonlight (D37) can be played with a
gamepad (user, 2026-12-24). Gamepads only for now. A wireless keyboard can type into everything,
also the lock screen, and needs a decision of its own. Headphones need a sound server, which
Sunday doesn't have (D31).

**What the image has:**
- **The adapter:** the AX210's Bluetooth half (USB `8087:0032`, D14) with `btusb`, and only its own
  firmware, `ibt-0041-0041`. `post-build.sh` removes that of the other Intel chips, 28 MB in all.
- **BlueZ 5.87** with only its input profiles: HID for classic Bluetooth and HOG for Low Energy. It
  hands what a gamepad sends to the kernel through UHID, its default, so the kernel's own HIDP
  isn't built.
- **Drivers,** over Bluetooth and USB, with rumble where the driver has it: PlayStation
  (`hid-playstation`: DualShock 4 and DualSense), Xbox (`hid-microsoft` over Bluetooth, for the
  models 1708, 1797 and 1914 among others; `xpad` over USB), Nintendo and Steam. systemd's
  udev rule gives a gamepad to whoever is at the screen (`ID_INPUT_JOYSTICK`), as Moonlight needs.
- **`/etc/bluetooth/main.conf`** is Sunday's: the adapter stays off until something turns it on
  (`AutoEnable=false`), and a gamepad that was paired with something else since must be forgotten
  here and paired again (`JustWorksRepairing=never`, also BlueZ's default).
- `sunday-report` has a Bluetooth section.

BlueZ keeps what is paired in `/var/lib/bluetooth`, so a pairing belongs to the device, not to a
person, and a powerwash forgets it.

**PROVEN (build host, 2026-12-24):** the image has the above, with every line of the kernel
fragment in effect, and its root filesystem is 164 MB, 6 MB more than before. Nothing of it has
run on the device yet. Settings turns the adapter on (D45).

## D44: A gamepad is use, and plays only what can be seen (2026-12-24)

**The lock.** The guard heard only keyboards and pointers (D30), so a device on which somebody
played with a gamepad would have locked after 15 seconds. It now reads gamepads too
(`ui/guard/src/input.rs`). A button is use, and so is a stick, trigger or D-pad that has gone an
eighth of its whole way since it last counted. A stick that nobody touches is never quite still,
and would otherwise keep a device open for as long as the gamepad is on. A stick held in one place
isn't use either.

**Behind the lock screen.** PROVEN by reading the sources: SDL 2.32.10 reads gamepads itself, and
ignores what they send only while its window doesn't have the keyboard focus
(`SDL_PrivateJoystickShouldIgnoreEvent`). Cage 0.3.1 says that it has a keyboard as long as it ever
had one (`update_capabilities`, `seat.c`), so the stream kept the focus while Home or the lock
screen was shown, and a gamepad would have gone on playing. Our patch
(`patches/cage/0003-…`) makes Cage say that there is no keyboard while its console isn't shown;
wlroots then takes the focus from the program inside, and gives it back afterwards. It holds for
every session, not only for games.

**Checked on a build host:** the guard's tests, and that the patched Cage compiles. **To verify on
the device:** that a game behind the lock screen hears nothing, that it hears the gamepad again
afterwards, and that the keyboard works in every kind of session after switching consoles.

**Corrected 2026-12-29: the keyboard could stay away.** On a device with v0.4.x nothing could be typed
into the password field of a second Wi-Fi network. The likely cause is this patch: somebody who left
Home's console without pressing a key there, by opening a session with the touchpad, came back to a
Home that took no key at all, until the next change of console. Cage's seat had no keyboard when Home
asked for it: Cage had made a single device the seat's keyboard, which libinput removes while another
console is shown, and wlroots 0.20.2 adds it again only with the next input event (`session_signal`,
`backend/libinput/backend.c`). wlroots then never tells the program that it has the focus
(`seat_client_create_keyboard`). `patches/cage/0005-…` makes the keyboard group the seat's keyboard,
which stays.

PROVEN on the build host, with the image's Cage without a screen, a signal in place of the change of
console, virtual keyboards, Home and a stand-in for iwd: without the patch the field took nothing, and
neither a click, Tab nor Esc brought the keyboard back; with it, the password could be typed in each of
the 8 ways tried. **To verify on the device:** the same with real consoles, and what D44 already asks.

## D45: Settings › Bluetooth (2026-12-24)

**What it does:**
- **A switch,** off on a new device. Home keeps it (`bluetooth` in its state directory) and sets the
  adapter accordingly each time BlueZ or the adapter comes back, because BlueZ forgets it. If the
  adapter can't be turned on, the page says why, and Home doesn't try again until asked to.
- **The paired gamepads,** with Connect or Disconnect, and Forget. A gamepad that is asleep doesn't
  hear Connect; its PS or Xbox button wakes it, and it connects by itself, because pairing makes it
  trusted. The list has everything that is paired, so that nothing is there that can't be forgotten.
- **Add a gamepad** looks for them only while that page is on the screen, and lists only what
  says it is a gamepad (BlueZ's icon `input-gaming`). Leaving the page stops a pairing. One that
  fails is removed from BlueZ, so that it starts afresh.
- **The device doesn't lock itself on that page,** for 5 minutes at most, as with Moonlight's PIN
  (D42, user 2026-12-24). Locked by hand, it stops looking, but a pairing that has begun goes on.

**Who may pair.** Home is BlueZ's agent, and agrees only to the gamepad that somebody at the screen
has just chosen, and only when BlueZ itself asks. It has no answer for a PIN or a code, so what
needs one can't be paired.

Home speaks to BlueZ over D-Bus on a thread of its own (`ui/src/bluetooth.rs`), as with iwd.
`ui/src/pads.rs` is the model's part.

**Checked on a build host:** the tests, against a stand-in for BlueZ (`ui/src/fake_bluez.rs`), and
how the pages look. **To verify on the device,** with a DualShock 4 and an Xbox controller: pairing,
connecting by itself after a restart and after sleep, playing over Moonlight, rumble and lag.

## D46: One base, and a part for each board (2026-12-24)

**Decided (user, 2026-12-24):** Sunday will also be built for x86-64 PCs in general, beside the
Framework 13. So what every image has is now apart from what one computer needs:
- `configs/common.fragment` and `board/common/`: the packages, the overlay, the disk layout, the
  boot entries, and the kernel options that any computer needs.
- `configs/<board>.fragment` and `board/<board>/`: the processor, firmware, and the kernel's
  drivers for that hardware.
- `configs/development.fragment` or `configs/release.fragment`: with or without a console login
  (D16, D34).

`tools/configure BOARD OUTPUT [release]` puts them together, in place of a defconfig: Buildroot's
can't include one another, and two whole ones would drift apart. It fails if an option is set
twice, or if one didn't take effect, which Buildroot itself passes over in silence.

**PROVEN (build host, 2026-12-24):** the Framework 13's Buildroot and kernel configurations are
the same as before, for a development image and for a release, but for the paths of moved files.
A development image built from the new layout has the same 4,982 files, modes and links as the one
before; only the version in `os-release` differs. Packages whose sources didn't change were not
built again for it.

## D47: Any screen, and any internal disk (2026-12-24)

For the image for PCs in general (D46), two things that were the Framework 13's are now worked out
on the computer. They're the same in every image.

**The scale** was 1.5 in the units. Now `sunday-ui screen` (`ui/src/screen.rs`) runs before Cage, for
Home and for each session, and writes `SUNDAY_UI_SCALE` and `XCURSOR_SIZE` for it:
- From the screen's EDID: the pixels per inch, over 134 for a computer's own panel and over 110 for
  a monitor, which is further away; in quarters, at least 1, and never so large that less than
  1280x720 is left. A television (900 mm wide or more), or a screen that doesn't say its size, goes
  by its height: 1 for 1080 lines, 2 for 2160.
- With several screens, the computer's own decides, or else the one with the smallest scale.
- It is worked out when Home or a session starts, not when a screen is plugged in later.
- Before it, `udevadm settle` waits for the graphics driver, for at most 30 seconds. Until that has
  loaded, the screen is the firmware's (simpledrm), and Cage would lose it when the driver comes.

**The installer** (D39) takes the computer's one internal disk, NVMe or SATA. A SATA disk is an `sd`
disk that has no USB bus on its path in /sys and isn't removable. With several it still refuses.
Home (`ui/src/install.rs`) and `sunday-install` have the same rule.

**PROVEN (build host, 2026-12-24):** the step before a unit's program, with the file read afterwards,
under systemd 255; the right scale for a real 27" 2560x1440 monitor; the installer's rule finds an
NVMe and a SATA disk. **To verify on the device:** the Framework 13 still gets 1.5 (its EDID's
size in millimetres is assumed to be the panel's 285x190), and starting on a console.

## D48: Which sound card plays (2026-12-24)

Home and Moonlight played on ALSA's first card, and Home set its `Master` (D31). In many computers
the first card is the graphics card's, which plays to screens only and has no volume. So
`ui/src/sound.rs` now looks, each time, for the first card with a `Master`, or else for the first
with any playback volume, and sets all of those. Cards on USB have no `Master`; that includes the
sound chips of many desktop boards. Moonlight gets the same card in `ALSA_CARD`.

**Not covered:** sound through HDMI or DisplayPort, and choosing the output in Settings.

**PROVEN (2026-12-24):** a desktop with both kinds: its graphics card comes first and has only HDMI
outputs, and its USB sound chip has `Speaker` and `Front Headphone`, and no `Master`
(`/proc/asound`). **To verify:** the Framework 13 still plays as before, and playing on such a USB
chip.

## D49: One image for PCs, with every driver in it (2026-12-24)

**Decided (user, 2026-12-24):** besides the Framework 13's, an image for PCs with Intel or AMD
graphics, from v0.4 on. NVIDIA comes later, as a step of its own.

**One image, not drivers downloaded for each computer.** Linux finds the hardware at every start
and loads only the drivers and firmware for it. A computer whose Wi-Fi needs a download couldn't
download it, a disk moved to another computer would start without a picture, and each combination
would need testing. If the image outgrows its slot, systemd-sysupdate's optional features could
carry a part of it.

- **Processor:** x86-64-v3, so Intel from Haswell (2013) and AMD from Excavator (2015) on, but not
  the Celerons, Pentiums and Atoms without AVX2. Both makers' microcode is built into the kernel.
- **Graphics:** i915 and xe with Mesa's iris, crocus and anv; amdgpu with radeonsi and radv, without
  LLVM. Home draws with Vulkan, so Haswell and Broadwell need `intel_hasvk`, which Buildroot has no
  option for (`BR2_SUNDAY_PC`, `external.mk`).
- **Wi-Fi, Bluetooth, wired network, touchpads, SATA:** `board/pc/linux.fragment`.
- **Sound:** HD audio with its codecs and speaker amplifiers, USB, and Sound Open Firmware for
  Intel's laptops (`package/sof-firmware`, the project's own signed release).
- **Not included:** NVIDIA graphics, laptops whose sound is on SoundWire, the microphones of AMD
  laptops, eMMC disks, webcams, Secure Boot.

**Firmware:** `board/pc/post-build.sh` keeps one version of Intel's Wi-Fi firmware for each chip:
the driver starts with the newest it knows, and the module names that one. All 1,001 files that the
modules name were looked for: what is still missing isn't published in linux-firmware, or is for
access points and embedded boards.

**Size (2026-12-24):** the root is 427 MB, in a slot of 1 GiB, and an update is about 200 MB to
download. The USB stick's slots are 1 GiB now too.

**Updates have names of their own:** `sunday-pc_VERSION…` and `powerwash-pc_VERSION.conf`. The
image's post-build script changes the names it looks for, and `tools/update-files` takes them from
the image, so the two can't differ. The Framework 13's keep theirs, and neither pattern matches the
other's files. A release has both boards' files under one signed `SHA256SUMS`, and there is none
unless both were built (`.github/workflows/release.yml`).

**Not tried on any PC yet.** Until it has been, a release calls it experimental.

## D50: Settings › Updates (2026-12-25)

**User decision (2026-12-25):** looking for an update now, from Settings, is a requirement from here
on. A release has no login for root (D34), so without it a person could only wait for the daily check.

**The row** (This device › Updates) says which version runs and when the last check was, and has
**Check now**. A check downloads what it finds, as the daily one does; it never restarts the device.
Once a newer version is there, the row's button is **Restart**, which asks first about work that
isn't saved, like every restart. It also shows checks that the timer began. If a check fails, it says
why; if a version didn't start in any of its 3 tries (D41), it says that this one came back.

**How it works:**
- **Starting it** takes root, so Home asks the guard (`Ask::Update`), which has systemd start
  `systemd-sysupdate-update.service`, the unit the timer starts. As for a report, the device must be
  open and somebody signed in. If it runs already, systemd leaves it at that.
- **How far it is** Home reads from systemd over D-Bus (`ui/src/updates.rs`): the unit's
  `ActiveState`, and its `StatusText`, which systemd-sysupdate keeps up to date ("Updating to 'v0.4.0'
  (37% complete)."). Anybody may read them.
- **How it ended** Home can't see for itself: the log, the ESP and the partition table are root's.
  `/usr/libexec/sunday-update-state` writes it to `/run/sunday-update/state`: after each check
  (`ExecStopPost=`, before the unit counts as ended), and once after each start. It takes the newest
  whole version from `systemd-sysupdate list --offline`, asks `pending` whether that is newer than the
  one running, and reads from the name of its boot entry whether tries are left. Why a check failed is
  the first error in the log of that run.

**Checked on a build host:** the tests, against a stand-in for systemd (`ui/src/fake_updater.rs`); the
script, with stand-ins for what it runs, for each of its answers. **To verify on the device:** a check
from the row, with and without a newer release; the first error being the useful one; the row after a
restart, and after a version that didn't start.

## D51: Sending a diagnostics report (2026-12-25)

**User decision (2026-12-25):** Sunday can send a report over the network. Getting one off an
installed computer took a USB stick and a root console, and a release has no login for root (D34).

**It goes to the person's compute-agent-server**, where Home is signed in already, so there is no
other address or key to set up. **Send report** is beside **Save report** in Settings › This device.
Nothing is sent unless somebody presses it. Saving onto the SUNDAY partition (D19) stays, for when
the network or the sign-in is what's broken.

**How it works:**
- Writing a report takes root, and the guard has no network. So Home asks the guard
  (`Ask::CollectReport`), which has systemd run `sunday-report collect`. The device must be open and
  somebody signed in, as for saving one.
- The script writes the file where only root can, gives it to Home, and moves it to
  `/run/sunday-ui/report.txt`. Root never opens a file in Home's own directory, where a link could
  lead it elsewhere.
- Home (`ui/src/report.rs`) deletes the file as it reads it, compresses it, and posts it to
  `/api/device-reports` with the session's cookie, on a thread of its own. The device can be locked
  and unlocked meanwhile.
- The server takes up to 32 MB and keeps the newest 30. Its admins read them on the dashboard's
  Reports page. The row says the name it gave the report.
- A server that is too old answers 404, and the row says so.

**Checked on a build host:** the tests; the script's `collect` in a namespace of its own, with
stand-ins for the slow commands; Home's client against the server's own routes, with reports of up
to 20 MB, one that is too large, and a session that is over. **To verify on the device:** the whole
way, and how large a real report is.

## D52: Cage lets a program capture the mouse (2026-12-28)

**The problem (user report, 2026-12-21):** in a stream the mouse could only move inside a smaller
box when the stream's size wasn't the screen's.

**Why.** Moonlight captures the mouse with SDL's relative mode and sends the machine only how far it
moved. On Wayland SDL needs two protocols for that, relative motion and pointer constraints. Cage
0.3.1 has only the first. So Cage's own hidden pointer went on moving, and once it was at the edge
of the screen no more motion came. It also kept a game from turning any further.

**The change:** `patches/cage/0004-…` adds pointer constraints. While a program has the pointer
locked, it stays where it is and only the motion is passed on. Confining it to an area works too,
which SDL also asks for. Every session runs under Cage, so every program can do this, but only while
the pointer is on its own window.

**PROVEN (2026-12-28, build host):** the image's own SDL in a headless Cage with a screen 1280
pixels wide. 5000 pixels of motion from the middle arrived as 639 before the patch, and as 5000 after
it. Releasing the pointer, confining it, and ending the program while it was locked work as well.
**To verify on the device:** the mouse in a stream, and that it is back to normal in Home after one.

## D53: The daily check runs, and nothing restarts by itself (2026-12-28)

**The problem (user report, 2026-12-28):** an installed laptop with v0.3.0 didn't update to v0.4.0.

**Why.** D41 gave each computer its own time of day with `RandomizedDelaySec=1d` and
`FixedRandomDelay=yes`. systemd adds that delay to the time of the start when a check was missed, so
every start began the wait again. A computer that was never on for that long never looked.
`systemd.timer(5)` describes just this and names `RandomizedOffsetSec=` (since systemd 258) for it.

**The change:** `RandomizedOffsetSec=1d` instead. The time of day is still each computer's own, and a
missed check runs at the start, after `network-online.target`, which waits up to 2 minutes for a
network. If there is none, that check fails, and the next one is a day later or from Settings.

**PROVEN (2026-12-28, build host):** the image's systemd 262 as a user's manager, with a stamp that
says the last check was 2 days before. With the old settings it started nothing and planned the
check for later; with the new ones it ran at once and planned the next.

**Also found:** `systemd-sysupdate-reboot.timer` was enabled in every image up to v0.4.0, because
systemd enables what no preset names. Between 4:10 and 4:40 at night it restarts a computer that is
on and has an update waiting, without asking about unsaved work, which D41 and D50 rule out.
`system-preset/50-sunday.preset` disables it, and `tools/check-release` looks for it.

**Computers with v0.3.0 or v0.4.0 keep the old timer until they are updated once:** on v0.4.0 with
Check now in Settings. v0.3.0 has no such button, and only updates if it stays on without a restart
for up to a day.

## D54: An Xbox controller keeps its pairing (2026-12-28)

**The problem (user report, 2026-12-25; diagnostics report, 2026-12-28, v0.4.0):** an Xbox controller
paired, and then connected and dropped again and again. In the report `bluetoothd` and the adapter
kept running. Every 2 seconds BlueZ logged `HID Information read failed` and `Read Report Reference
descriptor failed`, each with "unlikely error", and the kernel never got a gamepad.

**What that says.** PROVEN from BlueZ 5.87's source: "unlikely error" is also what BlueZ gives its
own requests when the link goes while they wait (`disconnect_cb` in `src/shared/att.c`,
`attrib/gattrib.c`). INFERRED: the link dropped before the gamepad had been read.

**Why (INFERRED):** the controller had thrown its half of the pairing away. Newer Xbox controllers use
Bluetooth Low Energy, and take a pairing for unfinished if the computer doesn't hand over its identity
key. PROVEN from the kernel's source: `build_pairing_cmd` in `net/bluetooth/smp.c` offers that key only
with privacy on, which BlueZ leaves off. The rest comes from others: a report with the same BlueZ, the
same log lines and the same 2 seconds, whose trace shows the controller answering "PIN or Key Missing"
(omacom/omarchy issue 21255), and the guide of the Xbox driver xpadneo, which gives the same cause.
Sunday's own report has no such trace.

**The change,** in `/etc/bluetooth/main.conf`:
- `Privacy = device`. A gamepad paired before has to be forgotten in Settings and paired again. The
  computer also uses changing addresses over Low Energy from now on. xpadneo's guide warns that some
  other devices may not pair with it. A DualShock 4 uses classic Bluetooth, which this isn't about.
- The guide's timing for these controllers: an interval of 8.75 to 11.25 ms instead of the kernel's 30
  to 50 ms, which makes them lag, and 2 s until a link counts as lost instead of 0.42 s. This applies to
  every Low Energy device, and Sunday only pairs gamepads (D43).

`JustWorksRepairing` stays `never`: a gamepad can't pair again without somebody choosing it.

`sunday-report` now has `bluetoothctl info` for each device, which says whether it is bonded.

**To verify on the device:** that an Xbox controller stays connected, comes back after it was off and
after a restart, and works in a stream; and that a DualShock 4 pairs as well.

## D55: A check starts an unfinished update again (2026-12-28)

**The problem (user report, 2026-12-28):** Check now failed with "Selected update 'v0.4.1' is already
acquired and partially installed. Vacuum it to try installing again."

**Why.** PROVEN from systemd 262's source (`context_acquire` in `src/sysupdate/sysupdate.c`): the
updater can't resume a download, and refuses to go on with a version of which an unfinished copy is on
the disk. Every later check failed the same way until a newer release came out, and Settings has no way
to clear the copy. What cut the first download off isn't known.

**The change:** `systemd-sysupdate-update.service` runs `systemd-sysupdate vacuum` before each check
(`ExecStartPre=`), the timer's and the one from Settings. That removes what is unfinished. It also
keeps at most the 2 versions that the transfers allow, which an update does anyway, and never removes
the one that runs. If it fails, the check fails and the row says why.

**PROVEN (2026-12-28, build host),** with v0.4.2's own updater, a disk image and a local web server:
- A download that was cut off gives the message above at the next check. With `vacuum` first, that
  check installs the version.
- When a newer release is out, the next check removes the unfinished copy by itself, as on v0.4.0.
- When the power goes after the root file system is in place and before the boot entry is, `vacuum`
  removes the entry that waits, and the check adds it again.
- An update that is whole and waits for a restart stays.

**To verify on the device:** a check after a download that was cut off.

## D56: It sleeps by itself on battery (2026-12-28)

**The problem:** a device that nobody closed the lid of stays awake on its battery. It locks and
goes dark, and nothing puts it to sleep.

**User decision (2026-12-28):** on battery, a locked device sleeps by itself after 10 minutes without
use, and Settings has the time. It stays awake on the charger, during an update and while pairing.

**Chosen while building it, not by the user:** it also sleeps with nobody signed in. An installation,
a report and a powerwash keep it awake too. The choices are 5, 10 and 30 minutes, and Never. The time
counts from the last use or from when it was unplugged, whichever is later, and waking is use. A sleep
that fails isn't tried again until the whole time has passed, and is logged. The lid and Sleep are as
before.

**How it works:**
- The guard decides (`ui/guard/src/watch.rs`). The choice is kept in `sleep-after` in its state
  directory (seconds, or `never`; without the file, 10 minutes), and said to Home like the time to
  lock after. A powerwash forgets it.
- **Use** is what the guard reads from the keyboard, touchpad and gamepads, a key that unlocks, and
  signing in or out. A lock that nobody asked for is not. So a device whose lock time is longer than
  its sleep time sleeps as soon as it has locked.
- **On battery** means that the battery last said it discharges. One that is "full" or "not charging"
  is on the charger. A device without a battery never sleeps by itself.
- **A pairing screen** holds it for as long as it holds off the lock, 5 minutes at most (D42), also
  behind the lock screen.
- **Before it sleeps** the guard reads the battery again, because the charger may have been plugged
  in, and asks systemd whether the unit of any of its jobs is at work (`ui/guard/src/units.rs`).
  Updates are also started by a timer, of which the guard hears nothing; the unit's state is the same
  whoever started it. It counts as at work in every state but `inactive`, `failed` and "active
  (exited)", which is how the powerwash request stays once it is made. While one is, the guard looks
  again after a minute. If systemd or the battery can't be asked, it stays awake, logs why, and
  tries after the whole time.
- A sleep inhibitor held by the updater was the other way. It would mean replacing systemd's
  `ExecStart=` to wrap it, it would cover the updater only, and the other jobs would still need this.
- Nothing is shown on Home when such a sleep fails; nobody asked for it.
- Between logind's word that it is about to sleep and that it is awake, the guard starts no sleep of
  its own. The clock that it counts with stands still while the device sleeps, so the time can run
  out on waking before the guard has heard that it woke.

**PROVEN (2026-12-28, build host, systemd 255):** a unit started by a timer, shaped like the
updater's (`ExecStartPre=`, the program, `ExecStopPost=`), was reported as running from the first of
these to the end of the last, and as not running before and after. A one-shot that stays "active
(exited)", and a unit that doesn't exist, were reported as not running. The guard's decisions have
tests.

**INFERRED:** the same on the device's systemd 262.2; and that the updater can't start between the
look and the sleep in practice, a gap of well under a second that nothing closes.

**To verify on the device:** that it sleeps after the time, locked and at the sign-in screen, and
wakes again; that it doesn't on the charger, nor during a check for updates that the timer started;
that unplugging starts the time; a touch of the security key on the lock screen after waking.

## D57: Reporting to the person's server (2026-12-28)

**User decision (2026-12-28):** Sunday runs a compute-agent that only reports: battery, temperatures
and use. It is on by default once somebody has signed in, it needs no typing, and it updates itself.
Each device has a key of its own (`docs/DEVICE-IDENTITY.md` in compute-agent).

**The agent** (`package/compute-agent/`) is built from the source of a release, without cgo.
- **Seed:** the image's copy is in `/usr/lib/compute-agent/`. What runs is a copy of it in
  `/var/lib/compute-agent/`, because the agent replaces its own file with newer releases. Before each
  start `sunday-reporting prepare` puts the image's copy there if there is none, if the one there
  can't say its version, or if the image's is newer. It never puts an older one there.
- **The version linked in has to be the release's tag**, or the agent would take an older release for
  a newer one. `tools/check-release` looks at it.
- **Configuration:** Sunday writes it before each start: only reporting, every 60 s on the charger and
  every 300 s on battery, a look for updates once a day.
- **It can do little:** a user of its own (number 900, so that the numbers of users with files on
  `/var` don't move), no capabilities, and a file system it can only read, but for its own folder and
  a private `/tmp`, where it unpacks updates. The unit starts only when reporting is on and the
  device is registered.

**Registering it.** After sign-in, and at a start with a session, Home (`ui/src/reporting.rs`) asks how
things stand. If the device isn't registered with this server, Home gets a pairing code with its
session (`POST /api/devices/codes`, scope `reporting`) and hands server and code over.
- **The hand-over** is a socket, `/run/sunday-reporting/home`, that only the user `sunday-ui` can open.
  systemd answers each connection with `sunday-reporting answer`, which runs as `compute-agent`, not
  as root. Home can say `status`, `on`, `off` and `pair`, and nothing else. The code is on no command
  line, in no file and in no log.
- **Root's part** is one line after that: if the answer ended with status 10, restart
  `compute-agent.service`. Nothing that Home says reaches it.
- **Why not the guard,** which does root's work for Home (D30): it would have to carry a secret, and this
  needs no root. **Why not a file in a folder** that a path unit watches: the code would be on the
  disk, and something with more rights would open files in a folder that Home can change.
- **A name and a key are new each time:** `sunday-` and 8 random digits. The server doesn't give a name
  out twice, so after a powerwash the old one would be refused. The old machine stays in the server's
  list until an administrator removes it.
- **Registered again by itself:** after a powerwash, on another server, and when the server doesn't know
  the device any more (it was removed there). Not when an administrator has **revoked** it: that is a
  no, and the row says so. Until a new server has said yes, the old registration stays.

**Settings › This device › Reporting** has the switch and says how it stands: off, setting up, waiting
for approval with the check number, on, or why not. The state is what the server last told the agent
(its `state.json`), so "on" means approved, not connected at this moment. Home looks every 5 seconds
while Settings show. Off stops the agent, also after a restart; Home keeps the choice in `reporting`.
A server that doesn't know pairing codes answers 404. Then the row says that the server has to be newer,
and Home tries again at the next start or sign-in, and sign-in goes on as always. After any other
failure too it waits for one of those, or for the switch.

**Signing out leaves it registered and reporting.** The key is the device's, not the person's, and
approving the device again at each sign-in would be a nuisance. The dialog says so, and that Settings
turns it off. After **Change server** the device reports to the old one until somebody signs in on the
new one. Home's list of machines leaves out those that only report: there is nothing to open on them.

**The report** (D51) has the agent's state and log, and never `identity.json`, which has the key.
**A release** has the licences of the Go modules in the agent (`tools/module-licences`). The agent
itself is under the MIT licence, from v0.0.63 on.

**PROVEN (2026-12-28, build host):**
- The package builds with Buildroot's Go into one static program that says `v0.0.63`, from a local copy
  of the agent's unfinished branch, and both boards' configurations take it.
- The units and the script as a user's units, with that agent and a stand-in server on this
  computer: register, wait, approved, off, on, revoked, removed and registered again; a used code;
  a damaged agent replaced. The code was in no file and no log. The user, the private `/tmp` and
  hiding the home folders could not be tried that way.
- This found that systemd refuses `reset-failed` for a unit that it doesn't have in memory, which
  kept the agent from starting the first time.
- The tests of `ui/src/reporting.rs`, which run the real script with stand-ins for the agent and systemd.
- `sunday-reporting` with the real agent and the real server, both from their branches, on this computer:
  register, the same check number on both sides, approved, metrics, no terminal, removed and noticed.
  Full access can't be given to a device that registered for reporting.
- The Framework image builds with the agent in it, and what `tools/check-release` says of the agent is
  all right.

**To verify on the device:** the whole way from Home; that the agent can read battery and
temperatures in its sandbox; an update of the agent by itself, which needs a newer release; and that
it goes on after sleep.

## D58: Parts that nothing uses power down, also in a sleep (2026-12-28)

**The problem (user report, 2026-12-28):** the battery empties at much the same rate whatever the
device does, and in a sleep too.

**What was wrong.** PROVEN from linux 7.3.7's source, both boards' kernel options and a report from a
Framework:

| | |
|---|---|
| No driver for the Thunderbolt controllers (`USB4`) | When the computer sleeps by idling, the kernel leaves a PCI device without a driver fully on (`pci_pm_suspend_noirq`). Both controllers were in D0 |
| `HOTPLUG_PCI_PCIE` off | The kernel then never lets a port that takes devices while running power down (`pci_bridge_d3_possible`). Those are the four Thunderbolt ports |
| `SND_HDA_POWER_SAVE_DEFAULT` was 0 | The sound chip never switched off |

INFERRED: this kept the processor and the chipset from their deepest sleep. What it cost was never
measured, because no sleep was logged before the change.

**The change,** for every board (`board/common/linux.fragment`): the driver, the ports' own hotplug
handling, and a sound chip that switches off after 10 seconds without sound.

**Thunderbolt devices get no access to memory.** PROVEN from `drivers/thunderbolt/tb.c`: when the
kernel manages the connections, a device's PCIe link is made only after somebody authorizes the device
(security level "user"), or never ("nopcie"). Only root can authorize, and nothing in Sunday does. On
older computers the controller's own firmware manages them, with the level that the computer's setup
chooses. The report shows the level. Screens and USB behind a Thunderbolt dock need no authorization.

**Measuring it.** `sunday-sleep-log`, which systemd runs before and after each sleep, writes to the
journal how long the sleep was, how much of it the chipset itself slept, and what the battery lost:
`journalctl -t sunday-sleep`. The report has that, what holds the chipset back, and the power state
of every PCI and USB device.

**Corrected 2026-12-29:** the log said far too little for sleeps over 72 minutes. It read
`last_hw_sleep`, and Intel's driver cuts that to 32 bits of microseconds (`pmc_core_is_s0ix_failed` in
linux 7.3.7), which start over every 4295 s. It now takes the difference of the chipset's own count,
`low_power_idle_system_residency_us`, from before to after. When that count is lower afterwards it has
started over, and the log says so. Without that count, which is Intel's, it still reads
`last_hw_sleep`: AMD's driver reports it in full, and for an Intel chipset the log gives no number for
a sleep of 4294 s or more.

**Measured on a Framework (v0.4.4, 2026-12-29):** in a sleep of 12,088 s without a charger, the
chipset itself slept 12,068 s (99.8%), and the battery lost 103 mAh, about 1% an hour.

**To verify on the device:** that the corrected log agrees with the chipset's count, that a sound's
start isn't cut off after silence, and that a USB-C screen still works.

## D59: A stream keeps its shape (2026-12-28)

**The problem (user report, 2026-12-28):** a game stream filled the width of the screen and was
stretched in height.

**Why.** PROVEN from moonlight-embedded 2.7.1's `src/sdl.c`: it draws each frame over the whole window,
whatever the shape of either. The stream is 1920x1080 (16:9, D37) and the Framework's screen is
2256x1504 (3:2), so the picture was 19% too tall.

**User decision (2026-12-28):** correct proportions on any screen. Streaming in the screen's own shape
was the other way; the person's computer has a harder time with a 3:2 resolution.

**The change** (`patches/moonlight-embedded/0001`): the picture has the largest size that fits with the
stream's own shape, in the middle, with black around it. SDL could do this itself
(`SDL_RenderSetLogicalSize`), but that also scales how far the mouse moves.

**Correction (2026-12-28).** v0.4.4 had only that, and the picture was still stretched on the device.
Moonlight asked for `SDL_WINDOW_FULLSCREEN` with a window of the stream's size. On Wayland SDL then
pretends that the screen has that size, and stretches the result over the real screen
(`FullscreenModeEmulation` in `SDL_waylandwindow.c`), so `sdl.c` saw a 16:9 window and left no bars.
The first test showed a window instead of the full screen, and so missed it. The patch now asks for
`SDL_WINDOW_FULLSCREEN_DESKTOP`, which is the screen's own size. Captured mouse movement isn't scaled in
either mode (`relative_pointer_handle_relative_motion`).

**PROVEN (2026-12-28, build host),** with `sdl.c` itself, full screen on Wayland (sway, a screen without
hardware), SDL 2.32.10 with OpenGL in software, a circle as the picture, and a picture taken of the
screen:

| Screen | Picture |
|---|---|
| 2256x1504, v0.4.4 | 2256x1504, the circle 633x751 |
| 2256x1504 | 2256x1269, the circle 633x634 |
| 1920x1080 | 1920x1080 |
| 3440x1440, v0.4.4 | 3440x1440, the circle 966x719 |
| 3440x1440 | 2560x1440, the circle 719x719 |
| 1200x1920 | 1200x675 |
| 1024x768 | 1024x576 |

**To verify on the device:** the same with a real stream, and that the bars stay black.

## Open questions

- **Rust GUI toolkit:** decided, iced (D7). Still to show: displaying `on_rgba` frames
  at 60 fps at the panel's native resolution.
- **Hardware inventory:** see D2 and D14.
- **Installing to the internal NVMe:** decided, it erases the whole disk (D39).
- **Persistent machine ID** (D16), **TPM-bound `/var` encryption** (D15), and **a
  confirmation step for powerwash** (D15).
- **Wi-Fi (D14):** does Sunday need Enterprise (802.1X) networks, or only Personal
  (password) ones? And should Sunday refuse WPA1-only networks, which iwd would
  otherwise join?
