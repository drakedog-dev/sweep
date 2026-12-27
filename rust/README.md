# Sweep in Rust

The next version of Sweep, written anew. It is being built next to Sweep 1.x and does not touch it: the data folder is
`%ProgramData%\Sweep Beta`, and nothing here is released yet.

| Path | What |
|---|---|
| `core/` | Everything Sweep does to a PC, without an interface. Decisions are plain code tested on any system; calls to Windows live only in `core/src/win/` |
| `app/` | The window: Slint, drawn by the processor. `src/glass.rs` makes the glass from the user's own wallpaper, `src/state.rs` holds what happens after a click, `src/pages.rs` what every page shows, `ui/` the look |
| `cli/` | The core from the command line. It only looks and prints JSON |
| `tools/look.py` | CI: opens the window on Windows, presses its buttons and takes pictures |
| `tools/icons.py` | Makes `app/src/icons.rs` from Lucide |
| `tools/compare.py` | Runs the scans of Sweep 1.x and of this core on one Windows PC and compares what they found |

Inside `core/src/`: `junk`, `drives`, `regclean`, `quarantine`, `history` (cleaning), `privacy`, `guard`, `services`, `startup`,
`tuning`, `boot` (Windows itself), `programs`, `uninstall/`, `apps`, `catalog`, `winget/` (programs), `pc`, `health` (the PC),
`settings`, `actions`, `automatic`, `release` (Sweep). `host.rs` is the door to services and scheduled tasks.

```bash
cargo test                                         # anywhere
cargo clippy -p sweep-core --features wincheck     # type-checks the Windows code on Linux and macOS
cargo run -p sweep-cli -- junk                     # Windows: what would be cleaned
cargo run -p sweep-app -- --demo                   # the window with a made-up PC, on any system
cargo run -p sweep-app -- --shots out --wall a.jpg # pictures of every page without a screen
```

Tests that change a real PC (and put it back) run only with `SWEEP_SYSTEM_TESTS=1`; CI sets it.
