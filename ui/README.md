# sunday-ui

Sunday's own screens, written with [iced](https://iced.rs) 0.14 (decisions D7). On
the device it runs full screen under the Cage compositor.

It currently draws one screen: Home with no machines yet (the canvas artboard
`HomeEmpty.dc.html`). Its top bar shows a live clock and, when the device has a
battery, the battery level. The design's network item, Settings button and
"Tab Settings" footer are left out until there is Wi-Fi code and a Settings page
behind them.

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
| `SUNDAY_UI_SCALE` | yes | Logical-to-physical scale. `1.5` on the Framework 13's 2256×1504 panel gives the design's 1504×1003 artboards. |
| `RUST_LOG` | no | Log filter for env_logger, for example `info`. |
| `TZ` | no | Overrides `/etc/localtime` for the clock. The program stops if neither gives a time zone. |

The battery comes from `/sys/class/power_supply`. The item is left out when there is
no system battery. The program stops with a message on a second system battery,
an unreadable attribute, or a `status` other than Charging, Discharging,
Not charging or Full.

### On a build host

`tools/dev-display` starts a headless sway at the panel's size and serves it over VNC
on 127.0.0.1:5900. It prints the `WAYLAND_DISPLAY` to use:

```bash
tools/dev-display              # leave running; Ctrl+C stops it
cd ui && WAYLAND_DISPLAY=wayland-1 SUNDAY_UI_SCALE=1.5 RUST_LOG=info cargo run --features software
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
