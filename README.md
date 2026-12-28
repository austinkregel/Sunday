# Sunday

A home thin-client OS. It connects to your network (with a Wi-Fi screen before
sign-in), lists your machines from
[compute-agent-server](https://github.com/austinkregel/compute-agent-server), and
opens a fullscreen terminal, desktop or game-streaming session to the one you pick. Rebase,
an editor for the files on them, comes with it.

This repo is a Buildroot external tree (`BR2_EXTERNAL`, name `SUNDAY`). Buildroot
itself is the `buildroot/` submodule, pinned to a release tag and never modified.

Read [docs/decisions.md](docs/decisions.md) first. It records what has been decided
and why, and it overrides anything else in the repo.

## Layout

| Path | What |
|---|---|
| `buildroot/` | Buildroot, a git submodule pinned to `2026.11` |
| `external.desc`, `Config.in`, `external.mk` | The files Buildroot requires for an external tree; `external.mk` also builds kbd's optional programs for `setlogcons` |
| `configs/` | The build configuration in parts: `common.fragment`, one for each board, and `development.fragment` or `release.fragment` |
| `board/common/` | What every image has: kernel fragment, disk layout, boot entries, root filesystem overlay, post-build and post-image scripts |
| `board/framework13/` | What only the Framework 13 (12th-gen Intel) needs: its part of the kernel's configuration, and which firmware is kept |
| `board/pc/` | The same for PCs in general, with Intel or AMD graphics (decisions D49) |
| `tools/configure` | Sets up a build folder for a board (decisions D46) |
| `package/` | Buildroot packages of our own: `sunday-ui` with its guard, Rebase (an editor for your machines), the mouse pointers they use, moonlight-embedded for game streaming, and compute-agent, which reports to your server |
| `patches/` | Our patches to Buildroot's packages, and hashes of files they use, by package name |
| `ui/` | `sunday-ui`, Sunday's own screens in Rust and iced, and `sunday-guard`, which locks the device and switches it off (see [ui/README.md](ui/README.md)) |
| `tools/import-design-system` | Copies the design system's tokens and icons into `ui/kit/design/` |
| `tools/dev-display` | A headless Wayland display, viewed over VNC, for running `sunday-ui` on a build host |
| `tools/check-release`, `tools/check-not-shipped`, `tools/crate-licences`, `tools/module-licences`, `tools/update-files` | What the release workflow checks, collects and publishes (decisions D35, D40) |
| `local/server.env` | The address of your compute-agent-server, if the image names one (gitignored; you create it) |
| `local/rebase` | A link to the source of Rebase's port (gitignored; you create it) |
| `docs/decisions.md` | Decisions and research findings |
| `dl/` | Source downloads for this project only (gitignored) |
| `output/` | Build output (gitignored) |

## Building

An image can name the server it signs in to. Without that, the device asks for the server the
first time it starts, and keeps the answer (decisions D33). The address is kept out of git:

```bash
mkdir -p local
echo 'SUNDAY_SERVER_URL=https://machines.example.com' > local/server.env
```

Link to the folder `native/` of Rebase's port, which isn't published yet:

```bash
ln -s /path/to/rebase/native local/rebase
```

Rebase's `Cargo.toml` says where it expects our copy of its editor, on the branch `trial`:
`iced-code-editor`, in the folder that also has Rebase's. The build stops if it isn't there.

Then:

```bash
git submodule update --init --depth 1
tools/configure framework13 output
make -C output
```

For a PC of another kind, with Intel graphics from 2013 on or AMD graphics, use `pc` and a folder of
its own: `tools/configure pc output-pc`, then `make -C output-pc` (decisions D49).

Run the second command again after a change to `configs/` or a `Config.in`: the build folder
keeps the configuration it has.

The disk image is `output/images/sunday.img`. After changing only the address, run
`make -C output sunday-ui-reinstall all`. After a change to Rebase or
its editor, run `make -C output rebase-dirclean all`; after one to `ui/`,
`make -C output sunday-ui-dirclean rebase-dirclean all`. Not `-rebuild`: that keeps files in the
build folder that are gone from the source, and they get in the way.

To build with a compute-agent that isn't released yet, put its folder into `local.mk` in the build
folder: `COMPUTE_AGENT_OVERRIDE_SRCDIR = /path/to/compute-agent`. Taking another release of it:
`package/compute-agent/compute-agent.mk` says how.

### A release image

A release has no login on F12 and a locked root (decisions D34), and names no server, so the
device asks for one (D33). Build it in a folder of its own:

```bash
tools/configure framework13 output-release release
make -C output-release
```

`local/server.env` must not be there for a release: the image would name that server.

GitHub builds the releases (`.github/workflows/release.yml`, decisions D35). Pushing a tag `v…`
builds an image for each board, with Rebase's `main` and our editor's `trial`, checks them, and
makes a draft release with the images, the licences and the sources. Publishing the draft is up to
a person.

A release also has the update for computers Sunday is installed on, written by
`tools/update-files`, and `SHA256SUMS.gpg`, the checksums signed with the release key (decisions
D40). The key's private half is only in the repository's secret `RELEASE_SIGNING_KEY`, and in the
backup its keeper holds; the image carries the public half,
`board/common/rootfs-overlay/usr/lib/systemd/import-pubring.pgp`. Publishing a release makes
it the update: installed computers take the newest published one.

## Flashing and booting (Framework 13)

1. Write the image to a USB stick of 8 GB or more. This erases the stick.
   - **On a Mac:** copy `output/images/sunday.img.gz` (about 110 MB) over. Flash it
     with balenaEtcher, which reads `.img.gz` directly, or from the terminal:
     ```bash
     diskutil list                      # find the stick, e.g. /dev/disk4
     diskutil unmountDisk /dev/disk4
     gunzip -c sunday.img.gz | sudo dd of=/dev/rdisk4 bs=4m
     ```
   - **On Linux:** replace `/dev/sdX` with the stick:
     ```bash
     sudo dd if=output/images/sunday.img of=/dev/sdX bs=4M conv=fsync status=progress
     ```
2. Turn off Secure Boot in the Framework's firmware setup. The systemd-boot binary is
   not signed.
3. Boot from the USB stick. On the first boot, Sunday creates its data partition in the
   rest of the stick's free space.

On boot, tty1 shows Sunday's sign-in screen (`sunday-ui`, decisions D23). The Phase 0
image is a development image: press Ctrl+Alt+F12 for the console and log in as `root`
with no password (see decisions D16). Ctrl+Alt+F1 goes back to Sunday.

**A terminal** on one of your machines opens from Home, with the account to use there; the
machine then asks for its password. Each has a key of its own, Ctrl+Alt+F2 to F11
(decisions D28). Your server and the machine's agent must offer login terminals. Copy
with Ctrl+Shift+C, paste with Ctrl+Shift+V, and scroll back with the wheel or
Shift+Page Up. Shift and the mouse select text where a program uses the mouse itself.

**Rebase** has a tile on Home, next to Home's own. Opening it gives it the next free key, and
the Home button at the right end of its bottom line leads back, as Ctrl+Alt+F1 does; it stays
as you left it. It has the files of your machines and terminals on them, in tabs. On Home, Del
on its tile closes it, and asks first if something isn't saved (decisions D29).

**The clock** shows UTC at first. Press it to choose your time zone by city or country.

**Locking.** The button at the right end of the top bar, and the laptop's power button, open a
menu with Lock, Sleep, Restart and Power off. Super+L locks at once. Sunday also locks after 10
minutes without use, before every sleep, and when it starts. A touch on your security key
unlocks it, also without a network. While it is locked, no other console can be shown, the
maintenance login included (decisions D30).

**Signing in** takes your email, asked once, and a touch on a security key, once a day
(decisions D24). Before the first time, in [aut.hair](https://github.com/austinkregel/aut.hair)
v1.9.0 or later:
1. Add your key under Profile → Security Keys.
2. As an administrator, trust compute-agent-server under Trusted Apps.

**Powerwash** erases the data partition and re-creates it empty. Request it by picking
"Sunday: Powerwash" in the boot menu, or by running `systemctl start factory-reset.target`
(which reboots). Early in the next boot, Sunday asks on the screen: type `powerwash` and
press Enter within 60 seconds to erase. Anything else cancels the request. A powerwash
cannot run without someone at the keyboard (decisions D15).

**Installing on the computer:** Settings › This device › Install on this computer copies Sunday
from the USB stick onto the computer's internal disk, NVMe or SATA. It erases the whole disk first: type `install`
to confirm. Then take out the stick and restart (decisions D39).

**Updates** come from the newest published release on GitHub. Sunday looks once a day,
checks the release's signature, and writes the new version beside the one running. It starts at
the next restart. If it doesn't start three times, the version before starts again (decisions D41).
Settings › This device › Updates looks for one now, shows how far it is, and restarts into it
(decisions D50).

**Wi-Fi:** with no network to use, Sunday asks for one before sign-in. Later, choose the
network item in the top bar (decisions D26). On the console, the same is
`iwctl station wlan0 connect <SSID>`. networkd then picks up an address over DHCP.

**If Sunday's screen stops**, it says "SUNDAY STOPPED" with the end of its log. Press Enter
to start it again (decisions D27).

**Pointer:** tap or press the touchpad to click (decisions D25). Every screen also works
with Tab, the arrow keys, Enter and Esc.

**Gamepads:** Settings › This device › Bluetooth turns Bluetooth on and pairs PlayStation and Xbox
controllers, for games streamed with Moonlight (D43, D45).

**Getting diagnostics off the device:** Settings › This device › Diagnostics report ›
Save report (or `sunday-report` as root, on a development image). It writes
`sunday-report-<date>-<time>.txt` to the stick's `SUNDAY` partition (see decisions D19).
Plug the stick into another computer. `SUNDAY` is FAT32 with the partition type a USB
stick's has, so computers should mount it by themselves (not yet tried).
- Some computers say that the stick's other partitions can't be read. Choose Ignore,
  never Initialize or Format.
- Anyone who has the stick can read the reports. They hold the device's logs.

**Send report**, beside it, sends one to the compute-agent-server you are signed in to instead (D51).
The server must have `POST /api/device-reports`. Its admins read them under Reports on its dashboard.

**Reporting** (decisions D57): once you have signed in, the device sends its battery, temperatures and
use to your compute-agent-server. An administrator of the server approves it first: Settings › This
device › Reporting shows the check number to compare, and turns it off. It goes on after you sign out.

## Licence

Sunday's own files are under the MIT licence ([LICENSE](LICENSE)), and so are the sounds in
`board/common/rootfs-overlay/usr/share/sounds/chime/`. Others' files keep theirs:

| Files | Licence |
|---|---|
| `buildroot/` | GPL 2 or later, and nothing of it is in this repository |
| `patches/` | Our patches to Buildroot's packages, and hashes of files they use, by package name |
| `ui/kit/fonts/` | SIL Open Font License 1.1 and Bitstream Vera, beside the fonts |

An image also has many programs of others in it, such as the kernel, under licences of their own.
Whoever passes an image on has to offer the sources of those under the GPL;
`make -C output legal-info` collects them, with all the licences.
