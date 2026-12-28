# sunday-ui

Sunday's own screens, written with [iced](https://iced.rs) 0.14 (decisions D7). On
the device it runs full screen under the Cage compositor.

It signs in to a compute-agent-server with a security key (decisions D24) and lists the
machines there. Its screens, with their place in the design:

| Screen | Code | Design |
|---|---|---|
| Sign in: the email, then the key | `src/panel.rs` | SignIn, `SignInServer.dc.html` |
| Home: sessions, Rebase and machines, and opening or ending a session, with pairing for a game and the choice of what to stream | `src/home.rs` | `Home.dc.html`, `HomeEmpty.dc.html`, `Sessions.dc.html`, `SessionPicker.dc.html`, Dialog; the pairing code is `code-pairing` |
| A terminal on a machine | `src/terminal.rs`, and `kit/src/terminal/` for the terminal itself | the `term-*` colours and `mono-body` |
| Wi-Fi: the networks, then a password | `src/networks.rs` | `Main.dc.html`, `WiFiJoin.dc.html` |
| The lock screen | `src/panel.rs` | none yet; made like SignIn |
| The time zone | `src/timezone.rs`, and `src/zones.rs` for which there are | none yet; made like the list of networks |
| The power menu | `src/power.rs` | none yet; made from ListRow and Dialog |
| Settings, Settings › Sound and About this device | `src/settings_page.rs`, `src/settings.rs` for what is kept, and `src/install.rs` for the disk to install on | Settings, AppearanceSetting, SoundSetting, Switch; Time zone and About are made like the rest |
| The top bar on all of them | `src/topbar.rs` | TopBar |

The Wi-Fi list opens by itself before sign-in when there is no network. Later, the
network item in the top bar opens it (decisions D26).

Left out until something backs them: a machine's Desktop button, and in Settings the theme
(decisions D36).

Controls are in `kit/src/widgets.rs` and take every size and colour from the design's
tokens. Use them for new screens, so that all of them look and behave alike.

## What other programs share

`kit/` is a library (`sunday-kit`) with what Sunday's programs have in common (decisions
D29). Rebase is built with it too, so it looks the same and needs no sign-in of its own.

| In `kit/src/` | |
|---|---|
| `style.rs`, `icons.rs`, `widgets.rs` | the look: the design's tokens, fonts and icons, and the controls |
| `server.rs`, `link.rs` | the server: its address, its machines, and the WebSocket to it |
| `account.rs` | who is signed in. Only Home signs in and writes this |
| `console.rs` | shows another virtual console |
| `terminal/` | a terminal on a machine, for any program: the emulator and the widget that shows it in the program's `Look`, opening one, and following it (see Terminals) |
| `environment.rs` | the environment variables that all of them need |
| `threads.rs` | what threads that wait need |

## How it fits together

Six threads do everything that waits. They send events to `src/model.rs`, which decides
what the screen shows. The screens only draw the model.

| Thread | What it does |
|---|---|
| `src/worker.rs` | Signs in: the server (`src/signin.rs`, `kit/src/server.rs`) and the key (`src/key.rs`) |
| `src/wifi.rs` | Talks to iwd over the system D-Bus: scans, joins, and answers iwd when it asks for a password |
| `src/sessions.rs` | Starts sessions and hears from them |
| `src/games.rs` | Pairs with Sunshine and asks what a machine offers to stream, with moonlight (`src/moonlight.rs`, decisions D38) |
| `src/guard.rs` | Talks to the guard (below) |
| `src/reporting.rs` | Registers the device with the server and turns reporting on and off, over `SUNDAY_RUN/sunday-reporting/home` (decisions D57) |

`src/join.rs` is the part of the model behind the Wi-Fi screens, `src/desk.rs` the part
behind sessions and the list of machines, and `src/lock.rs` the part behind the lock screen and
the power menu.

### The guard

`guard/` is `sunday-guard`, the one program here that runs as root (decisions D30). It keeps the
device locked, puts it to sleep and switches it off, and it reads the power button and the keys
for brightness and volume. The volume itself is Home's. Home tells it what the person wants, over `SUNDAY_RUN/sunday-guard/home`: `Ask`s
one way and `Say`s the other (`guard/src/lib.rs`), each a line of JSON. `guard/src/watch.rs`
decides, and its tests say how. Besides whether somebody is signed in, it keeps how soon the
device locks (`lock-after` in its state directory) and how soon it then sleeps by itself on battery
(`sleep-after`, decisions D56), which Settings chooses on the same page. For a powerwash
request, the diagnostics report and installing on the internal disk it has systemd start a unit and waits
for how it ends (`guard/src/units.rs`), because they need more than the guard may do. A report to
send ends up in Home's own directory, `SUNDAY_RUN/sunday-ui`, and Home sends it (`src/report.rs`).

Never run it on a build host: it would hold that computer's consoles, and could switch it off.

### Sounds

`src/cues.rs` says which of Chime's sounds goes with what, `src/model.rs` notices when, and
`src/sound.rs` plays them with ALSA's library (decisions D22 and D31). `src/volume.rs` is the
volume. Settings › Sound turns each family of sounds on or off (`Family` in `src/cues.rs`). Only the sounds for the battery and for a new session are played when Home's console, tty1,
isn't on the screen. On a build host that is always so.

### Sessions

A session is a program apart from Home, on a virtual console of its own (decisions D28).
The package's `sunday-session@` units start it, through a socket that Home connects to.

| Command | What it is |
|---|---|
| `sunday-ui` | Home, and the screens before it |
| `sunday-ui connect <console>` | a session from its start. Home has the screen until its terminal is open (`src/session/connect.rs`). For Rebase and a game, it stays to the end (`src/session/program.rs`) |
| `sunday-ui terminal` | its window, in a Cage that has taken that process over (`src/terminal.rs`) |

| In `src/session/` | |
|---|---|
| `mod.rs` | what Home and a session say to each other |
| `control.rs` | the session's end of that, and what the terminal's follower reports to Home |
| `connect.rs` | `sunday-ui connect`: opens the terminal with the kit, and starts Cage |
| `program.rs` | Rebase, or moonlight streaming a game, as a session: it runs Cage with the program inside, and speaks for it (decisions D29, D38). Which files aren't saved it hears from Rebase (`kit/src/unsaved.rs`) |

### Terminals

`kit/src/terminal/` knows nothing of Home or of sessions; a program with one terminal and a
program with several use it alike. `src/terminal.rs` shows one full screen.

| In `kit/src/terminal/` | |
|---|---|
| `mod.rs` | `start`: opens a terminal, or goes back to a known one, and follows it on a thread of its own, with what happens on a channel. `follow` is the second half of that, on the calling thread |
| `look.rs` | `Look`: the font, size, margin and colours that a terminal is shown and answers in. `Look::sunday` is the design's (`term-*`, `mono-body`) |
| `emulator.rs`, `keys.rs` | what the machine prints goes in as a grid (`alacritty_terminal`); what is typed and done with the mouse comes out as the machine expects it |
| `screen.rs`, `glyphs.rs`, `boxes.rs` | the widget. Only a focused one takes keys; a press of the mouse on it publishes `on_focus`; key presses that `reserved` calls the program's own are left alone. It can tell a menu where the right button was pressed |
| `find.rs` | looking for words in what was printed, the newest first |
| `open.rs` | `connect`: a new terminal, or the one asked for, else the last one left open by the account, else a new one (`Which`) |
| `kept.rs` | which terminals a program goes back to by itself, so that no other one takes them: those in Rebase's tabs |
| `remote.rs` | the terminal on the machine: following its output, and coming back to it after every interruption. It reports each `State` to a `Reports`, and that the terminal is gone for good |
| `trials.rs` | tests of `open.rs`, `remote.rs` and `start`, against a stand-in server |

iwd answers only root and members of the groups `wheel` and `netdev`, so the package
puts the user `sunday-ui` in `netdev`.

## Toolchain

`.tool-versions` pins Rust for asdf. With the asdf rust plugin installed,
`asdf install` in this folder installs it.

## Renderers

Build with exactly one renderer. The build fails with neither or both.

| Feature | Renderer | Used for |
|---|---|---|
| `gpu` | wgpu (Vulkan on the device) | the image |
| `software` | tiny-skia | development displays without a usable GPU |

The software renderer darkens panels with a shadow while they are on the screen: it draws the
shadow once more each time a part of the panel changes.

## Running

| Variable | Required | Meaning |
|---|---|---|
| `SUNDAY_SERVER_URL` | no | The compute-agent-server to sign in to: `https://` and a host, nothing after it. `http://` works for `localhost` only. Without it, Home asks for one and keeps it in `STATE_DIRECTORY/server` (decisions D33). |
| `STATE_DIRECTORY` | yes | Where the email and the session are kept. systemd sets it on the device. |
| `IMAGE_VERSION` | yes | The image's version, shown in Home's corner and in About. On the device, `sunday-ui.service` reads it from os-release, where the build wrote it (decisions D35). |
| `SUNDAY_UI_SCALE` | yes | Logical-to-physical scale. On the device `sunday-ui screen` works it out from the screen (decisions D47): `1.5` on the Framework 13's 2256×1504 panel gives the design's 1504×1003 artboards. |
| `SUNDAY_RUN` | yes | The directory with the sessions' sockets, `sunday-sessions/<console>`, and a directory `sunday-session-<console>` for each that runs. `/run` on the device. |
| `RUST_LOG` | no | Log filter for env_logger, for example `info`. |
| `TZ` | no | Overrides `/etc/localtime` for the clock, until a time zone is chosen. The program stops if neither gives one. |

The battery comes from `/sys/class/power_supply` (`guard/src/battery.rs`). The item is left out
when there is no system battery. It is also left out while the battery can't be read, and the log
says why: a second system battery, a missing attribute, or a value that the kernel doesn't
document. Right after a sleep that passes by itself.

The notices about it are in `kit/src/battery.rs`, for every program that fills a console. The file
`SUNDAY_RUN/sunday-guard/power-off-at` says when the guard switches the device off.

### On a build host

Building needs the development files of libudev and ALSA (`libudev-dev` and `libasound2-dev` on
Debian and Ubuntu). A key
plugged in to the build host works if udev lets your user open it.

`tools/dev-display` starts a headless sway at the panel's size and serves it over VNC
on 127.0.0.1:5900. It prints the `WAYLAND_DISPLAY` to use:

```bash
tools/dev-display              # leave running; Ctrl+C stops it
cd ui && mkdir -p target/state target/run
WAYLAND_DISPLAY=wayland-1 SUNDAY_UI_SCALE=1.5 RUST_LOG=info STATE_DIRECTORY=$PWD/target/state \
    IMAGE_VERSION=$(git describe --tags --dirty) SUNDAY_RUN=$PWD/target/run SUNDAY_SERVER_URL=https://machines.example.com cargo run --features software
```

The program ends with status 65 if the saved sign-in (`account.json`) is damaged. On the
device, the screen then offers to delete it (decisions D27).

With an empty `SUNDAY_RUN`, opening a session says that it can't be started: that takes the
sockets and a logind that may switch consoles. Rebase is started as `rebase`, from the `PATH`.

Home shows nothing before it has heard from the guard. A stand-in remembers whether the device is
locked, and does nothing else (`examples/fake-guard.rs`; with `locked`, it starts locked). A
report it answers when told `saved`, `collected` or `unsaved`, an install when told `installed` or
`uninstalled`, and a powerwash it only prints:

```bash
SUNDAY_RUN=$PWD/target/run cargo run --features software --example fake-guard
```

Screenshot with `WAYLAND_DISPLAY=wayland-1 grim shot.png`.

The program uses the build host's own iwd if there is one. To try the Wi-Fi screens
without touching it, run the stand-in iwd on a bus of your own, and start the program
with `DBUS_SYSTEM_BUS_ADDRESS` set to the same address:

```bash
cargo run --features software --example fake-iwd -- unix:path=/path/to/bus
```

Every password is `correct horse`, and there is a hidden network named `Attic`. The
options are at the top of `examples/fake-iwd.rs`. The bus must let its users own names
and send to each other; `src/testing.rs` has a configuration that does. The program
counts a connected network cable as a network, so the Wi-Fi list opens by itself only
where there is none.

Settings › Bluetooth uses the build host's own BlueZ in the same way. The stand-in for that goes on
the same bus, beside the one for iwd. Its options are at the top of `examples/fake-bluez.rs`:

```bash
cargo run --features software --example fake-bluez -- unix:path=/path/to/bus
```

The Updates row in Settings follows systemd's updater on that bus too, and reads how it ended below
`SUNDAY_RUN`. Without a stand-in, on a bus of your own, the row says that systemd doesn't answer. The
one for it takes a word for each thing that happens, listed at the top of `examples/fake-updater.rs`:

```bash
SUNDAY_RUN=$PWD/target/run cargo run --features software --example fake-updater -- unix:path=/path/to/bus
```

The Reporting row needs `SUNDAY_RUN/sunday-reporting/home`, which there is no stand-in for: on a build
host it says that it doesn't work. The tests run the script behind it,
`package/compute-agent/sunday-reporting`, with a stand-in for the agent.

## Tests

```bash
cargo test --workspace --features software
```

They need `dbus-daemon`: each test of Wi-Fi, Bluetooth and updates starts one of its own, with
the stand-in iwd (`src/fake_iwd.rs`), BlueZ (`src/fake_bluez.rs`) or systemd
(`src/fake_updater.rs`) on it.

GitHub runs them for every pull request and for `main`, together with clippy, whose warnings
count as errors there, and a check that the version for the device compiles
(`.github/workflows/checks.yml`). It doesn't build the image.

## Design data

`kit/design/` holds the design system's tokens and icons, written by
`tools/import-design-system` (see `kit/design/SOURCE`). Don't edit them by hand.
`kit/build.rs` turns `kit/design/tokens.json` into Rust constants (colours for both themes,
spacing, radii, sizes and type styles), and the build fails on any value it cannot read.

`kit/fonts/` holds Atkinson Hyperlegible Next and Mono under the SIL Open Font License, and
DejaVu Sans Mono for the terminal (see `kit/fonts/SOURCE`). They are compiled into the binary. If text asks for a family
and weight that isn't embedded, or for letter spacing, the program stops; the text
renderer would otherwise quietly substitute the nearest face or ignore the spacing.
