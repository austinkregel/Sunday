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
Toolkit choice is open (see Open questions).

**PROVEN:** Buildroot 2026.11 has cargo package infrastructure (`package/pkg-cargo.mk`)
and Rust 1.99.1.

## D8: Session model: one fullscreen session visible, several running, Ctrl+Alt+Fn to switch (2026-12-08)

This follows the ChromeOS/crouton model. The planned shape is: the launcher on one VT,
and each session in its own compositor instance on its own VT, switched with
Ctrl+Alt+F-keys.
**INFERRED, not yet tested:** Cage is the per-VT compositor (Buildroot has Cage 0.3.1,
seatd, foot), and Cage only allows VT switching when started with `-s`.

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

---

## Open questions

- **Rust GUI toolkit:** Slint (built-in Material style, can draw without a compositor,
  GPL/royalty-free/commercial licensing, terms not checked), iced (MIT, no Material
  style), or gtk4-rs. Displaying `on_rgba` frames at 60 fps at the panel's native
  resolution is a requirement on the choice.
- **Sign-in without a browser:** aut.hair (Laravel Passport **v11.10.6**, **PROVEN**
  via `composer.lock`) has no device-code grant and no WebAuthn; its only second factor
  is Fortify TOTP (**PROVEN** by searching the aut.hair repo). The candidates are:
  - a QR/pairing flow (recommended), built as a custom aut.hair endpoint or a Passport
    upgrade
  - a native password form (bypasses TOTP; not recommended)
  - FIDO2/YubiKey directly from Rust

  compute-agent-server checks bearer tokens against its own client ID as audience
  (`internal/ws/dashboard.go:258-266`), so it will likely need a change too.
- **Hardware inventory:** see D2.
