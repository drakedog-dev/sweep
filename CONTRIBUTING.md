# Contributing to Sweep

Thanks for helping. Bug reports, translations, ideas and pull requests are all welcome.

## Ground rules

Sweep changes real Windows systems, so every contribution follows the same four rules:

1. **Nothing happens without the user's click.** No silent changes, no background work the user did not turn on.
2. **Everything can be undone.** Files go to quarantine, registry keys are saved first, switches flip back.
3. **No telemetry, ever.** No analytics, no tracking, no new connection without a clear reason in the interface and in [PRIVACY.md](PRIVACY.md).
4. **Never touch what belongs to the user.** Documents, photos, passwords, licences and bookmarks are off limits.

## Getting started

You need [Rust](https://rustup.rs) (stable) and, on Windows, the Visual Studio Build Tools.

```powershell
git clone https://github.com/drakedog-dev/sweep
cd sweep
cargo run -p sweep-app -- --demo
```

`--demo` opens the window with a made-up PC: every page works and nothing real is touched. On Linux this is the only mode, and the quickest way to work on the interface (it needs `libfontconfig-dev`).

## Where things are

| Path | What lives there |
|---|---|
| `core/` | Everything Sweep knows and does, without an interface. Decisions are plain code that is tested on any system; calls to Windows live only in `core/src/win/` |
| `app/ui/` | The window, in [Slint](https://slint.dev): `main.slint` (menu, title bar, questions), `overview.slint`, `page.slint` (the frame of every other page), `theme.slint` (colours and letters) |
| `app/src/` | What fills the window: `state.rs` (what it knows and what a click does), `overview.rs`, `pages.rs`, `lists.rs`, `installed.rs`, `market.rs`, `watch.rs`; `glass.rs` and `relief.rs` draw the glass and the map |
| `app/src/pc/` | Everything the window asks the PC for, with the made-up PC next to it |
| `cli/` | `sweep-cli`: the core from the command line. It only looks and prints JSON |
| `installer/` | The Inno Setup script and the licences of all parts |
| `tools/` | Small scripts: icons, letters, pictures, and the tests that use the real window on Windows |

## Making a change

- **Words** stand next to each other in both languages, `w.t("Очистить", "Clean")`. Never add one without the other.
- **Icons** come from [Lucide](https://lucide.dev): add the name to `tools/icons.py` and run it.
- **Long work** never runs in the thread of the window. It gets a thread of its own and hands its result back with `later`.
- **Calls to Windows** need an answer in the made-up PC (`app/src/pc/`) and, in the core, go through `Registry` or `Host`, so that they can be tested anywhere.
- **Changelog:** add a line to the top section of [CHANGELOG.md](CHANGELOG.md). Release notes are made from it.

## Checks

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy -p sweep-app --all-targets -- -D warnings
cargo test
cargo test -p sweep-app
```

On Linux, `cargo clippy -p sweep-core --all-targets --features wincheck -- -D warnings` also checks the code for Windows.

GitHub Actions runs the same, and then uses the real window on a real Windows: it cleans, puts everything back, installs and removes programs with the mouse, and installs Sweep over version 1.0.31. The tests with `SWEEP_SYSTEM_TESTS=1` change real settings and restore them. Do not run them on your own PC unless you know what they do.

## Releases

A release is published by itself when `version` in `Cargo.toml` becomes a plain number such as `2.0.1` on `main`. The installer is built, tried on Windows and only then published, with notes from the changelog.

## Pull requests

- Keep each pull request to one topic.
- Say what changed and how you tested it; pictures help when the interface changes.
- By contributing you agree that your work is released under the [MIT licence](LICENSE).
