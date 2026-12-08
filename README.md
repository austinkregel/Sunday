# Sunday

A home thin-client OS. It connects to your network (with a Wi-Fi screen before
sign-in), lists your machines from
[compute-agent-server](https://github.com/austinkregel/compute-agent-server), and
opens a fullscreen terminal, desktop or game-streaming session to the one you pick.

This repo is a Buildroot external tree (`BR2_EXTERNAL`, name `SUNDAY`). Buildroot
itself is the `buildroot/` submodule, pinned to a release tag and never modified.

Read [docs/decisions.md](docs/decisions.md) first. It records what has been decided
and why, and it overrides anything else in the repo.

## Layout

| Path | What |
|---|---|
| `buildroot/` | Buildroot, a git submodule pinned to `2026.11` |
| `external.desc`, `Config.in`, `external.mk` | The files Buildroot requires for an external tree |
| `docs/decisions.md` | Decisions and research findings |
| `dl/` | Source downloads for this project only (gitignored) |
| `output/` | Build output (gitignored) |

## Getting the source

```bash
git submodule update --init --depth 1
```

There is no defconfig yet: the build configuration comes next, once the Framework 13's
hardware inventory is captured (see D2 in the decisions log).
