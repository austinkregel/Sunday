# Sunday

A thin-client OS for your home. It turns a laptop or PC into a way in to the machines you already
have: sign in with a touch of a security key, pick a machine, and you are in a fullscreen terminal
on it, or playing a game that it streams.

![Home: the open sessions, each with its key, and below them the machines with buttons for a terminal or a game](docs/images/home.png)

- **Terminals** on your machines, each on a key of its own. They go on when the network drops or the
  laptop sleeps.
- **Game streaming** from machines that run Sunshine, with PlayStation and Xbox controllers over
  Bluetooth.
- **Rebase**, an editor for the files on your machines, comes with it.
- **A security key instead of a password** signs you in, and unlocks the device.
- **It keeps itself up to date** with signed releases, and goes back to the version before if a new
  one doesn't start.

Your machines are the ones in your
[compute-agent-server](https://github.com/austinkregel/compute-agent-server), and you sign in with
[aut.hair](https://github.com/austinkregel/aut.hair). Sunday needs both.

| | |
|---|---|
| ![A terminal on a machine, over the whole screen](docs/images/terminal.png) A terminal, over the whole screen | ![Signing in: insert the security key, and touch it when it blinks](docs/images/signin.png) Signing in with a security key |
| ![Settings, Bluetooth: a paired gamepad, and Add a gamepad](docs/images/gamepads.png) Gamepads for streamed games | ![The list of Wi-Fi networks, with their signal](docs/images/wifi.png) Wi-Fi, before the first sign-in |

The pictures are of Sunday's own screens as they are in v0.4.7, some of them cropped, with made-up
machines and networks.

**Not there yet:** remote desktops, NVIDIA graphics, and starting with Secure Boot on.

## Installing

### What you need

- A computer that Sunday has an image for:

  | Computer | Image |
  |---|---|
  | Framework Laptop 13 with a 12th-gen Intel processor | `sunday-v….img.gz` |
  | Another PC with Intel graphics (2013 or later) or AMD graphics (processor from 2015 or later). This image hasn't been tried on a PC yet | `sunday-pc-v….img.gz` |

- A USB stick of 8 GB or more.
- A USB security key (FIDO2 or U2F), such as a YubiKey. One that is set to ask for its PIN every time
  doesn't work.
- A compute-agent-server, and aut.hair v1.9.0 or later. There, before the first sign-in:
  1. Add your key under Profile → Security Keys.
  2. As an administrator, trust compute-agent-server under Trusted Apps.

### Start it from a USB stick

1. Download the image from the [newest release](https://github.com/austinkregel/Sunday/releases/latest),
   and write it to the stick. **This erases the stick.**
   - **balenaEtcher** (Mac, Windows, Linux) takes the `.img.gz` as it is.
   - **On a Mac,** from the terminal:
     ```bash
     diskutil list                      # find the stick, e.g. /dev/disk4
     diskutil unmountDisk /dev/disk4
     gunzip -c sunday-v….img.gz | sudo dd of=/dev/rdisk4 bs=4m
     ```
   - **On Linux,** with the stick in place of `/dev/sdX`:
     ```bash
     gunzip -c sunday-v….img.gz | sudo dd of=/dev/sdX bs=4M conv=fsync status=progress
     ```
2. Turn off Secure Boot in the computer's firmware setup: Sunday's boot loader isn't signed.
3. Start the computer from the stick. Sunday asks for a network, then for your server, then for your
   email and a touch of your key.

### Install it on the computer

Settings › This device › Install on this computer copies Sunday from the stick to the internal disk,
NVMe or SATA. **It erases that whole disk:** type `install` to confirm. Then take out the stick and
restart (decisions D39).

## Using it

Every screen works with the keyboard alone, with Tab, the arrow keys, Enter and Esc, and with the
touchpad or a mouse.

| Keys | |
|---|---|
| Ctrl+Alt+F1 | Home |
| Ctrl+Alt+F2 to F11 | the open sessions |
| Super+L | lock |
| Ctrl+Shift+C, Ctrl+Shift+V | copy and paste in a terminal |
| Shift+Page Up, or the wheel | scroll back in a terminal |
| Ctrl+Alt+Shift+Q | end a game stream |

**Terminals.** Home asks which account to use on the machine, and the machine then asks for its
password. The machine's agent must offer login terminals (decisions D28). In a program that uses the
mouse itself, hold Shift to select text.

**Games.** A machine that runs Sunshine has a Game button. The first time, Sunday shows a PIN to enter in
Sunshine (decisions D38). Windows machines have games only, no terminals. Turn on Bluetooth and pair a
controller in Settings › This device › Bluetooth (D43, D45).

**Rebase** has a tile on Home. It has the files of your machines and terminals on them, in tabs. The
Home button at the right end of its bottom line leads back, and it stays as you left it. On Home,
Del on its tile closes it, and asks first if something isn't saved (decisions D29).

**Signing in** takes your email, asked once, and a touch of a security key, once a day (decisions D24).

**Locking and sleeping.** The button at the right end of the top bar, and the power button, open a menu
with Lock, Sleep, Restart and Power off. Sunday also locks after 15 seconds without use, before every
sleep, and when it starts. A touch of your key unlocks it, also without a network. On battery it
sleeps after 10 minutes without use. Settings › This device › Lock has both times (decisions D30, D36,
D56).

**The clock** shows UTC at first. Press it to choose your time zone by city or country.

### Settings

![Settings: network, appearance, account, and this device, with sound, Bluetooth, lock, time zone and updates](docs/images/settings.png)

**Updates.** Sunday looks for a newer release once a day, checks its signature, and writes it beside
the version that is running. It starts at the next restart. If it doesn't start three times, the
version before starts again. Settings › This device › Updates looks for one now, shows how far it is,
and restarts into it (decisions D41, D50).

**Reporting.** Once you have signed in, the device sends its battery, temperatures and use to your
compute-agent-server. An administrator of the server approves it first: the Reporting row shows the
check number to compare. The same row turns it off. It goes on after you sign out (decisions D57).

**Powerwash** erases everything stored on the device. Request it in Settings, or pick "Sunday:
Powerwash" in the boot menu. Early in the next start Sunday asks on the screen: type `powerwash` and
press Enter within 60 seconds. Anything else cancels it, so it can't be done without somebody at the
keyboard (decisions D15).

### If something is wrong

**A diagnostics report** has the device's logs and hardware. **Anyone who has it can read them.** In
Settings › This device › Diagnostics report:
- **Send report** sends it to your compute-agent-server, where admins read it under Reports (D51).
- **Save report** is for a Sunday that runs from a stick: it writes `sunday-report-<date>-<time>.txt` to
  the stick's `SUNDAY` partition (D19). Plug the stick into another computer to read it. If that
  computer says that the stick's other partitions can't be read, choose Ignore, never Initialize or
  Format.

**If Sunday's screen stops**, it says "SUNDAY STOPPED" with the end of its log. Press Enter to start it
again (decisions D27).

## Developing

This repo is a Buildroot external tree (`BR2_EXTERNAL`, name `SUNDAY`). Buildroot itself is the
`buildroot/` submodule, pinned to a release tag and never modified.

Read [docs/decisions.md](docs/decisions.md) first. It records what has been decided and why, and it
overrides anything else in the repo. [ui/README.md](ui/README.md) is about Sunday's own screens, and
how to run them on a build host.

### Layout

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
| `docs/images/` | The pictures on this page |
| `dl/` | Source downloads for this project only (gitignored) |
| `output/` | Build output (gitignored) |

### Building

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

### A development image

What `tools/configure` sets up without `release` has a console for maintenance: press Ctrl+Alt+F12
and log in as `root`, with no password (decisions D16). Ctrl+Alt+F1 goes back to Sunday. There,
`sunday-report` saves a report, `iwctl station wlan0 connect <SSID>` joins a network, and
`systemctl start factory-reset.target` requests a powerwash and restarts.

Write `output/images/sunday.img.gz` to a stick as [above](#start-it-from-a-usb-stick).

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

## Licence

Sunday's own files are under the MIT licence ([LICENSE](LICENSE)), and so are the sounds in
`board/common/rootfs-overlay/usr/share/sounds/chime/`. Others' files keep theirs:

| Files | Licence |
|---|---|
| `buildroot/` | GPL 2 or later, and nothing of it is in this repository |
| `patches/` | That of the program each patch is for (Cage: MIT, moonlight-embedded: GPL 3 or later) |
| `ui/kit/fonts/` | SIL Open Font License 1.1 and Bitstream Vera, beside the fonts |

An image also has many programs of others in it, such as the kernel, under licences of their own.
Whoever passes an image on has to offer the sources of those under the GPL;
`make -C output legal-info` collects them, with all the licences.
