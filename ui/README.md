# sunday-ui

Sunday's own screens, written with [iced](https://iced.rs) 0.14 (decisions D7). On
the device it runs full screen under the Cage compositor.

It signs in to a compute-agent-server with a security key (decisions D24) and lists the
machines there. Its screens, with their place in the design:

| Screen | Code | Design |
|---|---|---|
| Sign in: the email, then the key | `src/panel.rs` | SignIn, `SignInServer.dc.html` |
| Home: sessions and machines | `src/home.rs` | `Home.dc.html`, `HomeEmpty.dc.html` |
| The top bar on both | `src/topbar.rs` | TopBar |

Left out until something backs them: the network item, Settings, and a machine's
Terminal, Desktop and Game buttons.

Controls are in `src/widgets.rs` and take every size and colour from the design's
tokens. Use them for new screens, so that all of them look and behave alike.

## How it fits together

`src/worker.rs` is a thread that does everything that waits: the network
(`src/signin.rs`, `src/server.rs`) and the key (`src/key.rs`). It sends events to
`src/model.rs`, which decides what the screen shows. The screens only draw the model.

## Toolchain

`.tool-versions` pins Rust for asdf. With the asdf rust plugin installed,
`asdf install` in this folder installs it.

## Renderers

Build with exactly one renderer. The build fails with neither or both.

| Feature | Renderer | Used for |
|---|---|---|
| `gpu` | wgpu (Vulkan on the device) | the image |
| `software` | tiny-skia | development displays without a usable GPU |

## Running

| Variable | Required | Meaning |
|---|---|---|
| `SUNDAY_SERVER_URL` | yes | The compute-agent-server to sign in to: `https://` and a host, nothing after it. `http://` works for `localhost` only. |
| `STATE_DIRECTORY` | yes | Where the email and the session are kept. systemd sets it on the device. |
| `SUNDAY_UI_SCALE` | yes | Logical-to-physical scale. `1.5` on the Framework 13's 2256×1504 panel gives the design's 1504×1003 artboards. |
| `RUST_LOG` | no | Log filter for env_logger, for example `info`. |
| `TZ` | no | Overrides `/etc/localtime` for the clock. The program stops if neither gives a time zone. |

The battery comes from `/sys/class/power_supply`. The item is left out when there is
no system battery. The program stops with a message on a second system battery,
an unreadable attribute, or a `status` other than Charging, Discharging,
Not charging or Full.

### On a build host

Building needs libudev's development files (`libudev-dev` on Debian and Ubuntu). A key
plugged in to the build host works if udev lets your user open it.

`tools/dev-display` starts a headless sway at the panel's size and serves it over VNC
on 127.0.0.1:5900. It prints the `WAYLAND_DISPLAY` to use:

```bash
tools/dev-display              # leave running; Ctrl+C stops it
cd ui && mkdir -p target/state
WAYLAND_DISPLAY=wayland-1 SUNDAY_UI_SCALE=1.5 RUST_LOG=info STATE_DIRECTORY=$PWD/target/state \
    SUNDAY_SERVER_URL=https://machines.example.com cargo run --features software
```

Screenshot with `WAYLAND_DISPLAY=wayland-1 grim shot.png`.

## Tests

```bash
cargo test --features software
```

## Design data

`design/` holds the design system's tokens and icons, written by
`tools/import-design-system` (see `design/SOURCE`). Don't edit them by hand.
`build.rs` turns `design/tokens.json` into Rust constants (colours for both themes,
spacing, radii, sizes and type styles), and the build fails on any value it cannot read.

`fonts/` holds Atkinson Hyperlegible Next and Mono under the SIL Open Font License
(see `fonts/SOURCE`). They are compiled into the binary. If text asks for a family
and weight that isn't embedded, or for letter spacing, the program stops; the text
renderer would otherwise quietly substitute the nearest face or ignore the spacing.
